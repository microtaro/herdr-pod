//! A provider gets only its loopback URL and an independent, short-lived
//! bearer for each server. Neither the caller nor an upstream response can
//! supply another destination. Credentials never enter a command line.
use super::*;
use std::{
    collections::BTreeMap,
    net::{TcpListener, TcpStream},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

#[cfg(windows)]
mod winhttp;

type Reply<T> = std::result::Result<T, u16>;
type Fields = BTreeMap<String, String>;
const MAX_BODY: usize = 16 * 1024 * 1024;
const MAX_HEAD: usize = 64 * 1024;

struct Route {
    dedicated: bool,
    auth: String,
    url: String,
    headers: Fields,
}

struct Grant {
    path: PathBuf,
    identity: (u64, u64),
    bot: String,
    chat: String,
    token: String,
    epoch: i64,
    home: String,
    own_stamp: String,
    revoked: AtomicBool,
}
impl Grant {
    fn valid(&self, dedicated: bool) -> bool {
        let verify = || -> Result<bool> {
            if self.revoked.load(Ordering::Acquire)
                || platform::file_identity(&self.path)? != self.identity
            {
                return Ok(false);
            }
            // A replacement database, closed chat, changed terminal or stale
            // launch generation cannot use a grant, even while a POST uploads.
            let conn = Connection::open_with_flags(
                &self.path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            conn.busy_timeout(Duration::from_millis(250))?;
            let ok: bool = conn.query_row(
                "SELECT EXISTS(
                SELECT 1 FROM bots b JOIN chats c ON c.bot=b.id
                WHERE b.id=? AND c.id=? AND c.token=? AND c.closed=0
                AND ((?4 AND b.home=?5 AND COALESCE((SELECT value FROM settings
                    WHERE name='mcp-own/'||b.id),'')=?6)
                    OR (NOT ?4 AND b.tool_epoch=?7 AND b.host_mcp=1))
                AND b.archived=0 AND b.paused=0
                AND NOT EXISTS(SELECT 1 FROM settings WHERE name='mods/off/bots'))",
                params![
                    self.bot,
                    self.chat,
                    self.token,
                    dedicated,
                    self.home,
                    self.own_stamp,
                    self.epoch
                ],
                |r| r.get(0),
            )?;
            Ok(ok
                && platform::file_identity(&self.path)? == self.identity
                && !self.revoked.load(Ordering::Acquire))
        };
        verify().unwrap_or(false)
    }
}

struct State {
    host: String,
    routes: BTreeMap<String, Route>,
    grant: Grant,
}

pub(crate) struct Relay {
    state: Arc<State>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Relay {
    fn drop(&mut self) {
        self.state.grant.revoked.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn destination(url: &str) -> Result<(String, u16, String, bool)> {
    let origin = validation::origin(url)?;
    let (scheme, authority) = origin.split_once("://").unwrap();
    let (host, port) = authority.rsplit_once(':').unwrap();
    let secure = scheme == "https";
    let valid = host.starts_with('[')
        || host
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|v| v.is_ascii_alphanumeric() || v == b'-'));
    ensure!(
        valid && port != "0" && (secure || matches!(host, "localhost" | "127.0.0.1" | "[::1]")),
        "ヘッダー付き接続には HTTPS またはループバックを指定してください"
    );
    let address = url.split_once("://").unwrap().1;
    let mut path = &address[address.find(['/', '?', '#']).unwrap_or(address.len())..];
    path = path.split('#').next().unwrap_or("");
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    ensure!(!path.starts_with("//"), "接続先のパスを確認してください");
    Ok((host.to_owned(), port.parse()?, path, secure))
}

pub(super) fn validate(server: &V) -> Result<()> {
    route(server).map(|_| ())
}

fn route(server: &V) -> Result<Route> {
    validation::server(server)?;
    let url = tool_url(server)?.to_owned();
    destination(&url)?;
    let mut headers = Fields::new();
    for (key, value) in server["headers"]
        .as_object()
        .context("保存済みのヘッダーがありません")?
    {
        let name = key.to_ascii_lowercase();
        ensure!(
            !name.starts_with("proxy-")
                && !matches!(
                    name.as_str(),
                    "host"
                        | "connection"
                        | "content-length"
                        | "transfer-encoding"
                        | "expect"
                        | "upgrade"
                        | "te"
                        | "trailer"
                        | "accept-encoding"
                        | "keep-alive"
                        | "origin"
                        | "forwarded"
                        | "x-forwarded-host"
                ),
            "通信経路を変更するヘッダーは使用できません"
        );
        let value = value.as_str().context("ヘッダーの値を確認してください")?;
        ensure!(
            value.is_ascii() && !value.contains(char::is_control),
            "ヘッダーには表示可能な ASCII 文字を使ってください"
        );
        headers.insert(name, value.to_owned());
    }
    ensure!(!headers.is_empty(), "保存済みのヘッダーがありません");
    Ok(Route {
        dedicated: false,
        auth: format!("Bearer {}", uid()),
        url,
        headers,
    })
}

pub(crate) fn start(config: &V, tools: &mut V, cmd: &mut Command) -> Result<Option<Relay>> {
    let info = &config["toolRelay"];
    let Some(names) = info["names"].as_array() else {
        return Ok(None);
    };
    ensure!(
        config["permission"] != "read",
        "読み取り専用でツールは使えません"
    );
    let path = Path::new(info.field("root", 32768)?).join("bots.sqlite");
    let identity = platform::file_identity(&path)?;
    ensure!(json!(identity) == info["database"], "保存先が変わりました");
    let grant = Grant {
        path,
        identity,
        bot: config.field("bot", 128)?.into(),
        chat: info.field("chat", 128)?.into(),
        token: info.field("token", 512)?.into(),
        epoch: config.n("toolsEpoch"),
        home: info.field("home", 32768)?.into(),
        own_stamp: info.s("ownStamp").into(),
        revoked: AtomicBool::new(false),
    };
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let host = listener.local_addr()?.to_string();
    let mut routes = BTreeMap::new();
    for name in names {
        let server = &mut tools[name.as_str().context("ツール名を確認してください")?];
        let mut target = route(server)?;
        target.dedicated = info["dedicated"]
            .as_array()
            .is_some_and(|v| v.contains(name));
        ensure!(
            grant.valid(target.dedicated),
            "ツールの利用条件が変わりました"
        );
        let path = format!("/mcp/{}", uid());
        let auth = if config["agent"] == "claude" {
            let env = format!("HERDR_POD_MCP_{}", uid());
            cmd.env(&env, &target.auth[7..]);
            format!("Bearer ${{{env}}}")
        } else {
            target.auth.clone()
        };
        *server = json!({"type":"http","url":format!("http://{host}{path}"),"headers":{"authorization":auth}});
        routes.insert(path, target);
    }
    let mut bypass = vec![
        "127.0.0.1".to_owned(),
        "localhost".to_owned(),
        "::1".to_owned(),
    ];
    for key in ["NO_PROXY", "no_proxy"] {
        let value = cmd
            .get_envs()
            .find(|(name, _)| *name == key)
            .map(|(_, v)| v.map(std::ffi::OsStr::to_owned))
            .unwrap_or_else(|| env::var_os(key));
        if let Some(v) = value.and_then(|v| v.into_string().ok()) {
            bypass.push(v);
        }
    }
    cmd.env("NO_PROXY", bypass.join(","))
        .env("no_proxy", bypass.join(","));
    let state = Arc::new(State {
        host,
        routes,
        grant,
    });
    let active = state.clone();
    let handle = thread::Builder::new().spawn(move || {
        static PENDING: AtomicUsize = AtomicUsize::new(0);
        struct Pending;
        impl Drop for Pending {
            fn drop(&mut self) {
                PENDING.fetch_sub(1, Ordering::AcqRel);
            }
        }
        while !active.grant.revoked.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let pending = Pending;
                    if PENDING.fetch_add(1, Ordering::AcqRel) >= 128 {
                        let _ = stream.set_write_timeout(Some(Duration::from_millis(20)));
                        reject(&mut stream, 429);
                        continue;
                    }
                    let current = active.clone();
                    let _ = thread::Builder::new().spawn(move || {
                        let _pending = pending;
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                        if let Err(code) = current.receive(&mut stream) {
                            reject(&mut stream, code);
                        }
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(25))
                }
                Err(_) => break,
            }
        }
    })?;
    Ok(Some(Relay {
        state,
        thread: Some(handle),
    }))
}

fn reject(stream: &mut TcpStream, status: u16) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status} Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
}

struct Incoming<'a> {
    route: &'a Route,
    method: String,
    headers: Fields,
    length: usize,
}
impl State {
    fn authorize(&self, head: &str) -> Reply<Incoming<'_>> {
        let mut lines = head.split("\r\n");
        let mut request = lines.next().ok_or(400u16)?.split(' ');
        let method = request.next().ok_or(400u16)?;
        let path = request.next().ok_or(400u16)?;
        if request.next() != Some("HTTP/1.1") || request.next().is_some() {
            return Err(400);
        }
        let mut headers = Fields::new();
        for row in lines {
            if row.is_empty() {
                break;
            }
            let (name, value) = row.split_once(':').ok_or(400u16)?;
            if name.is_empty()
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || value.contains(char::is_control)
                || headers
                    .insert(name.to_ascii_lowercase(), value.trim().into())
                    .is_some()
            {
                return Err(400);
            }
        }
        if headers.get("host") != Some(&self.host) || headers.contains_key("origin") {
            return Err(403);
        }
        let route = self.routes.get(path).ok_or(404u16)?;
        if !matches!(method, "POST" | "GET" | "DELETE") {
            return Err(405);
        }
        let auth = headers.get("authorization").ok_or(401u16)?;
        if auth != &route.auth {
            return Err(if self.routes.values().any(|t| &t.auth == auth) {
                404
            } else {
                401
            });
        }
        if headers.contains_key("transfer-encoding") || headers.contains_key("expect") {
            return Err(400);
        }
        let length = headers
            .get("content-length")
            .map(|v| v.parse::<usize>())
            .transpose()
            .map_err(|_| 400u16)?
            .unwrap_or(0);
        if length > MAX_BODY {
            return Err(413);
        }
        if method != "POST" && length > 0 {
            return Err(400);
        }
        headers.retain(|k, _| {
            matches!(
                k.as_str(),
                "accept"
                    | "content-type"
                    | "mcp-session-id"
                    | "mcp-protocol-version"
                    | "last-event-id"
            )
        });
        headers.extend(route.headers.clone());
        Ok(Incoming {
            route,
            method: method.into(),
            headers,
            length,
        })
    }

    fn receive(&self, stream: &mut TcpStream) -> Reply<()> {
        let start = Instant::now();
        let read = |s: &mut TcpStream, buf: &mut [u8]| -> Reply<usize> {
            let left = Duration::from_secs(10)
                .checked_sub(start.elapsed())
                .ok_or(408u16)?;
            s.set_read_timeout(Some(left)).map_err(|_| 408u16)?;
            match s.read(buf) {
                Ok(0) => Err(400),
                Ok(n) => Ok(n),
                Err(_) => Err(408),
            }
        };
        let mut buf = [0; 8192];
        let mut bytes = Vec::new();
        let end = loop {
            let n = read(stream, &mut buf)?;
            let from = bytes.len().saturating_sub(3);
            bytes.extend_from_slice(&buf[..n]);
            if let Some(i) = bytes[from..].windows(4).position(|v| v == b"\r\n\r\n") {
                break from + i + 4;
            }
            if bytes.len() > MAX_HEAD {
                return Err(431);
            }
        };
        if end > MAX_HEAD {
            return Err(431);
        }
        let request = self.authorize(std::str::from_utf8(&bytes[..end]).map_err(|_| 400u16)?)?;
        if !self.grant.valid(request.route.dedicated) {
            return Err(404);
        }
        let _slot = Permit::take(&self.grant.bot, &request.method)?;
        let mut body = bytes.split_off(end);
        if body.len() > request.length {
            return Err(400);
        }
        while body.len() < request.length {
            let need = (request.length - body.len()).min(buf.len());
            let n = read(stream, &mut buf[..need])?;
            body.extend_from_slice(&buf[..n]);
        }
        #[cfg(windows)]
        {
            winhttp::forward(&self.grant, &request, &body, stream)
        }
        #[cfg(not(windows))]
        {
            let _ = (&request.route, &request.headers);
            Err(502)
        }
    }
}

type Limits = BTreeMap<(String, String), usize>;
static COUNTS: LazyLock<Mutex<Limits>> = LazyLock::new(Default::default);
struct Permit((String, String));
impl Permit {
    fn take(bot: &str, method: &str) -> Reply<Self> {
        let (per_bot, total) = match method {
            "GET" => (16, 256),
            "POST" => (64, 512),
            "DELETE" => (8, 64),
            _ => return Err(405),
        };
        let key = (bot.to_owned(), method.to_owned());
        let mut counts = COUNTS.lock().map_err(|_| 429u16)?;
        if counts.get(&key).copied().unwrap_or_default() >= per_bot
            || counts
                .iter()
                .filter(|((_, m), _)| m == method)
                .map(|(_, count)| count)
                .sum::<usize>()
                >= total
        {
            return Err(429);
        }
        *counts.entry(key.clone()).or_default() += 1;
        Ok(Self(key))
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        if let Ok(mut counts) = COUNTS.lock()
            && let Some(count) = counts.get_mut(&self.0)
        {
            *count -= 1;
            if *count == 0 {
                counts.remove(&self.0);
            }
        }
    }
}

fn redirect(original: &str, status: u16, location: &str, hops: usize) -> Reply<String> {
    if !matches!(status, 307 | 308) || hops >= 5 || location.starts_with("//") {
        return Err(502);
    }
    let origin = validation::origin(original).map_err(|_| 502u16)?;
    let next = if location.starts_with('/') {
        format!("{origin}{location}")
    } else {
        location.into()
    };
    if validation::origin(&next).ok() != Some(origin) || destination(&next).is_err() {
        return Err(502);
    }
    Ok(next)
}
fn response_status(code: u16) -> u16 {
    if code == 401 { 403 } else { code }
}

impl Route {
    fn protected_values(&self) -> impl Iterator<Item = &str> {
        let token = self
            .headers
            .get("authorization")
            .and_then(|auth| auth.trim().split_once(' '))
            .map(|(_, token)| token.trim());
        self.headers
            .iter()
            .filter(|(key, _)| {
                !matches!(
                    key.as_str(),
                    "content-type" | "accept" | "mcp-protocol-version"
                )
            })
            .map(|(_, value)| value.trim())
            .chain(token)
            .filter(|s| !s.is_empty())
    }
    fn longest(&self) -> usize {
        self.protected_values().map(str::len).max().unwrap_or(0)
    }
    fn reflected(&self, data: &[u8]) -> bool {
        self.protected_values()
            .any(|s| data.windows(s.len()).any(|w| w == s.as_bytes()))
    }
}

#[test]
fn fixed_routes_and_permits() -> Result<()> {
    let a = route(
        &json!({"url":"https://example.invalid/mcp","headers":{"Authorization":"Bearer upstream-secret"}}),
    )?;
    let b = route(&json!({"url":"https://other.invalid/mcp","headers":{"X-Key":"second-value"}}))?;
    assert_ne!(a.auth, b.auth);
    assert_eq!(a.longest(), 22);
    assert!(a.reflected(b"echo: Bearer upstream-secret"));
    assert!(a.reflected(b"echo: upstream-secret"));
    assert!(
        route(&json!({"url":"https://example.invalid/mcp","headers":{"X-Key":" abc "}}))?
            .reflected(b"echo: abc")
    );
    assert!(!a.reflected(b"unrelated data"));
    let auth = a.auth.clone();
    let state = State {
        host: "127.0.0.1:4111".into(),
        routes: BTreeMap::from([("/mcp/a".into(), a), ("/mcp/b".into(), b)]),
        grant: Grant {
            path: "".into(),
            identity: (0, 0),
            bot: "b".into(),
            chat: "c".into(),
            token: "t".into(),
            epoch: 1,
            home: String::new(),
            own_stamp: String::new(),
            revoked: false.into(),
        },
    };
    let head = format!(
        "POST /mcp/a HTTP/1.1\r\nHost: 127.0.0.1:4111\r\nAuthorization: {auth}\r\nCookie: malicious\r\nMcp-Session-Id: unknown\r\nContent-Length: 7\r\n\r\n"
    );
    let incoming = state.authorize(&head).unwrap();
    assert_eq!(incoming.headers["mcp-session-id"], "unknown");
    assert_eq!(incoming.headers["authorization"], "Bearer upstream-secret");
    assert_eq!(incoming.route.url, "https://example.invalid/mcp");
    assert!(!incoming.headers.contains_key("cookie"));
    for (before, after, status) in [
        ("/mcp/a", "/mcp/b", 404),
        ("/mcp/a", "/mcp/a?redirect=elsewhere", 404),
        ("POST", "PUT", 405),
        ("Host:", "Origin: https://web.invalid\r\nHost:", 403),
        ("127.0.0.1", "localhost", 403),
        ("Authorization:", "X:", 401),
        ("Cookie:", "Host:", 400),
        ("Length: 7", "Length: 16777217", 413),
        ("Length: 7", "Length: 7\r\nTransfer-Encoding: chunked", 400),
    ] {
        assert_eq!(
            state.authorize(&head.replace(before, after)).err(),
            Some(status)
        );
    }
    for key in [
        "Host",
        "proxy-authorization",
        "Content-Length",
        "Connection",
        "Transfer-Encoding",
    ] {
        assert!(route(&json!({"url":"https://example.invalid/","headers":{(key):"x"}})).is_err());
    }
    assert!(route(&json!({"url":"http://example.invalid/","headers":{"x":"v"}})).is_err());
    for target in [
        "https://other.invalid/",
        "http://example.invalid/",
        "//other.invalid/",
        "https://example.invalid:444/",
        "/\\other.invalid/",
    ] {
        assert_eq!(redirect(&incoming.route.url, 307, target, 0), Err(502));
    }
    assert!(redirect(&incoming.route.url, 307, "/x", 4).is_ok());
    assert!(redirect(&incoming.route.url, 308, "https://example.invalid:443/x", 0).is_ok());
    assert!(redirect(&incoming.route.url, 308, "/x", 5).is_err());
    assert!(redirect(&incoming.route.url, 302, "/x", 0).is_err());
    assert_eq!(response_status(401), 403);
    let state = Arc::new(state);
    let relay = Relay {
        state: state.clone(),
        thread: None,
    };
    assert!(!state.grant.revoked.load(Ordering::Acquire));
    drop(relay);
    assert!(state.grant.revoked.load(Ordering::Acquire));
    for (verb, limit) in [("GET", 16), ("POST", 64), ("DELETE", 8)] {
        let slots = (0..limit)
            .map(|_| Permit::take("test1", verb).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(Permit::take("test1", verb).err(), Some(429));
        assert!(Permit::take("test2", verb).is_ok());
        drop(slots);
        assert!(Permit::take("test1", verb).is_ok());
    }
    Ok(())
}

#[test]
fn relay_rechecks_session_database_and_revocation() -> Result<()> {
    let root = env::temp_dir().join(format!("herdr-test-{}", uid()));
    {
        let db = Store::open(&root)?;
        let a = db.call("bot.save", &json!({"name":"保護対象"}))?;
        let b = db.call("bot.save", &json!({"name":"他のボット"}))?;
        let token = uid();
        db.exec(
            "UPDATE chats SET token=? WHERE id=?",
            params![token, a["chat"]],
        )?;
        db.exec("UPDATE bots SET host_mcp=1 WHERE id=?", [a.s("bot")])?;
        let mut grant = Grant {
            path: root.join("bots.sqlite"),
            identity: db.database.unwrap(),
            bot: a.s("bot").into(),
            chat: a.s("chat").into(),
            token,
            epoch: db.bot(a.s("bot"))?.n("tool_epoch"),
            home: db.bot(a.s("bot"))?.s("home").into(),
            own_stamp: String::new(),
            revoked: false.into(),
        };
        assert!(grant.valid(false));
        grant.bot = b.s("bot").into();
        assert!(!grant.valid(false));
        grant.bot = a.s("bot").into();
        grant.identity.1 ^= 1;
        assert!(!grant.valid(false));
        grant.identity = db.database.unwrap();
        grant.revoked.store(true, Ordering::Release);
        assert!(!grant.valid(false));
        grant.revoked.store(false, Ordering::Release);
        db.exec(
            "UPDATE bots SET tool_epoch=tool_epoch+1 WHERE id=?",
            [a.s("bot")],
        )?;
        assert!(!grant.valid(false));
        assert!(grant.valid(true));
        db.exec("UPDATE bots SET host_mcp=0 WHERE id=?", [a.s("bot")])?;
        grant.epoch += 1;
        assert!(!grant.valid(false));
        assert!(grant.valid(true));
        db.exec(
            "INSERT INTO settings VALUES(?,?)",
            params![format!("mcp-own/{}", a.s("bot")), uid()],
        )?;
        assert!(!grant.valid(true));
        db.exec("UPDATE bots SET host_mcp=1 WHERE id=?", [a.s("bot")])?;
        assert!(grant.valid(false));
        db.exec(
            "UPDATE chats SET token=? WHERE id=?",
            params![uid(), a["chat"]],
        )?;
        assert!(!grant.valid(false));
    }
    fs::remove_dir_all(root)?;
    Ok(())
}
