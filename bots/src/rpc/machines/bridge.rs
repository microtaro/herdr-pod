// A local WSL link is bootstrapped over the registered hc route. Only the
// machine-request capability crosses the boundary, never the desktop token.
use super::*;
use std::collections::HashMap;

fn capability(token: &str) -> String {
    store::hash(&format!("pod-machine-v1:{token}"))
}

pub(crate) fn link(db: &Store) -> Result<V> {
    ensure!(cfg!(target_os = "linux"), "WSL 専用です");
    let info = start(db)?;
    Ok(
        json!({"environment":servers::identity(db)?,"port":info["port"],"identity":info["identity"],"key":capability(info.s("token"))}),
    )
}

fn read_line(input: &mut BufReader<TcpStream>, limit: usize) -> Result<String> {
    let mut line = String::new();
    input.take(limit as u64 + 1).read_line(&mut line)?;
    ensure!(
        line.len() <= limit && line.ends_with('\n'),
        "接続が切れたか、応答が長すぎます"
    );
    line.pop();
    Ok(line)
}

pub(in crate::rpc) fn accept(
    server: &Server,
    mut input: BufReader<TcpStream>,
    mut stream: TcpStream,
    key: &str,
) -> Result<()> {
    ensure!(key == capability(&server.token), "接続を確認できません");
    struct Lease<'a>(&'a AtomicUsize);
    impl Drop for Lease<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::Relaxed);
        }
    }
    let writes = &server.group_delivery.flights.writes;
    {
        let _clients = server.clients.lock().unwrap();
        ensure!(writes.owns_database(), "保存先が閉じられました");
        server.active.fetch_add(1, Ordering::Relaxed);
    }
    let _lease = Lease(&server.active);
    let root = server.routes.lock().unwrap().root.clone();
    let db = Store::open_owned(&root, writes)?;
    input
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(25)))?;
    writeln!(stream, "ready")?;
    loop {
        let line = read_line(&mut input, LIMIT)?;
        ensure!(writes.owns_database(), "保存先が閉じられました");
        if line == "ping" {
            writeln!(stream, "pong")?;
            continue;
        }
        let frame = serde_json::from_str(&line)?;
        let response =
            receive_frame(&db, frame).unwrap_or_else(|e| json!({"error":format!("{e:#}")}));
        ensure!(
            db.conn.is_autocommit(),
            "処理が完了していません。履歴を確認してください"
        );
        let bytes = response.to_string();
        if bytes.len() >= LIMIT {
            writeln!(stream, "{}", json!({"error":"応答が8 MiBを超えました"}))?;
        } else {
            writeln!(stream, "{bytes}")?;
        }
    }
}

struct Channel(BufReader<TcpStream>);
impl Channel {
    fn connect(info: &V) -> Result<Self> {
        let mut s = TcpStream::connect_timeout(
            &(LOOPBACK, u16::try_from(info.n("port"))?).into(),
            Duration::from_secs(1),
        )?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        s.set_write_timeout(Some(Duration::from_secs(8)))?;
        let mut reader = BufReader::new(s.try_clone()?);
        let identity = read_line(&mut reader, 64)?;
        ensure!(
            identity.len() == 32 && identity == info.s("identity") && info.s("key").len() == 64,
            "別の接続先です"
        );
        writeln!(s, "{}", info.s("key"))?;
        ensure!(read_line(&mut reader, 64)? == "ready", "認証できません");
        reader
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(120)))?;
        Ok(Self(reader))
    }

    fn probe(&mut self) -> Result<()> {
        self.0
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(2)))?;
        writeln!(self.0.get_mut(), "ping")?;
        ensure!(read_line(&mut self.0, 64)? == "pong", "応答が不正です");
        self.0
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(120)))?;
        Ok(())
    }

    fn send(&mut self, request: &V) -> Result<V> {
        let timeout=match request.s("method"){
            "agentSession.restartLaunchSettled"=>330,
            "agentSession.restartContinue"|"agentSession.continueInterrupted"=>900,
            _=>120
        };
        self.0.get_ref().set_read_timeout(Some(Duration::from_secs(timeout)))?;
        let line = request.to_string();
        ensure!(line.len() < LIMIT, "依頼が8 MiBを超えました");
        writeln!(self.0.get_mut(), "{line}")?;
        let line = read_line(&mut self.0, LIMIT)
            .context("送信後に切断されました。再送前に履歴を確認してください")?;
        Ok(serde_json::from_str(&line)?)
    }
}

fn local_wsl(row: &V, p: &V) -> bool {
    let Some(distro) = row
        .s("target")
        .strip_prefix("wsl.exe -d ")
        .and_then(|v| v.strip_suffix(" -e sh -c"))
    else {
        return false;
    };
    !distro.starts_with('-')
        && !distro.is_empty()
        && distro.len() <= 255
        && distro
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && row.yes("via")
        && !row.yes("temporary")
        && row["state"] == "connected"
        && row["name"] == p["machine"]
        && !row.s("id").is_empty()
        && (p["core"].is_null() || p["core"] == row["id"])
}

#[derive(Default)]
struct Route {
    checked: Option<Instant>,
    core: String,
    distro: String,
    idle: Vec<Channel>,
    info: Option<V>,
    failed: Option<Instant>,
}
impl Route {
    fn checkout(&mut self, p: &V) -> Option<Channel> {
        if self
            .checked
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            let machines = runtime::hc(&["machine", "ls"]).ok()?;
            let row = machines["machines"]
                .as_array()?
                .iter()
                .find(|r| local_wsl(r, p));
            let core = row.map(|r| r.s("id")).unwrap_or_default();
            let distro = row
                .and_then(|r| r.s("target").split_whitespace().nth(2))
                .unwrap_or_default();
            if self.core != core || self.distro != distro {
                *self = Self {
                    core: core.into(),
                    distro: distro.into(),
                    ..Self::default()
                };
            }
            self.checked = Some(Instant::now());
        }
        if self.core.is_empty()
            || self
                .failed
                .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        {
            return None;
        }
        while let Some(mut channel) = self.idle.pop() {
            if channel.probe().is_ok() {
                return Some(channel);
            }
        }
        if let Some(info) = &self.info
            && let Ok(channel) = Channel::connect(info)
        {
            return Some(channel);
        }
        self.failed = Some(Instant::now());
        let out = Command::new("hc")
            .args([
                "exec",
                "--on",
                &self.core,
                "--timeout",
                "10",
                p.s("cli"),
                "machine-id",
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let expected: V = serde_json::from_slice(&out.stdout).ok()?;
        let id = expected.field("environment", 128).ok()?;
        if let Some(dest) = p["request"]["destination"].as_str()
            && dest != id
        {
            return None;
        }
        // hc terminates descendants of exec. Launch through the exact WSL
        // distribution reported by hc, then verify both see the same Pod.
        let out = Command::new("wsl.exe")
            .args([
                "-d",
                &self.distro,
                "--cd",
                "~",
                "-e",
                "/usr/bin/timeout",
                "10",
                "/bin/sh",
                "-lc",
                r#"exec "$@""#,
                "pod",
                p.s("cli"),
                "machine-link",
            ])
            .stdin(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let info: V = serde_json::from_slice(&out.stdout).ok()?;
        if info["environment"] != id {
            return None;
        }
        let mut connected = Channel::connect(&info);
        for delay in [50, 100, 200, 400] {
            if connected.is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(delay));
            connected = Channel::connect(&info);
        }
        let channel = connected.ok()?;
        self.info = Some(info);
        self.failed = None;
        Some(channel)
    }
}

type Routes = HashMap<String, Arc<Mutex<Route>>>;
static ROUTES: std::sync::LazyLock<Mutex<Routes>> = std::sync::LazyLock::new(Mutex::default);

// Nothing has been submitted until checkout succeeds. From send onwards even
// an ambiguous transport failure must go back to the caller without a retry.
pub(super) fn try_call(p: &V) -> Option<Result<V>> {
    if !p.s("cli").starts_with('/') {
        return None;
    }
    let key = json!([p["machine"], p["core"], p["cli"]]).to_string();
    let route = {
        let mut all = ROUTES.lock().ok()?;
        if all.len() >= 16 && !all.contains_key(&key) {
            all.retain(|_, r| Arc::strong_count(r) > 1);
        }
        all.entry(key).or_default().clone()
    };
    let (mut channel, core) = {
        let mut r = route.lock().ok()?;
        (r.checkout(p)?, r.core.clone())
    };
    let mut body = match channel.send(&p["request"]) {
        Ok(v) => v,
        Err(e) => return Some(group_reply(&p["request"], Err(e))),
    };
    if let Ok(mut r) = route.lock()
        && r.core == core
        && r.idle.len() < 4
    {
        r.idle.push(channel)
    }
    Some(if let Some(message) = body["error"].as_str() {
        Err(anyhow!("{}", cut(message, 1200)))
    } else {
        group_reply(&p["request"], body.get_mut("result")
            .map(V::take)
            .context("別ホストからの応答が不正です"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_connected_local_wsl_route_matches() {
        let p = json!({"machine":"ubuntu","core":"id"});
        let row = json!({"name":"ubuntu","id":"id","via":true,"state":"connected","target":"wsl.exe -d Ubuntu-24.04 -e sh -c"});
        assert!(local_wsl(&row, &p));
        for (k, v) in [
            ("id", json!("other")),
            ("name", json!("old")),
            ("via", json!(false)),
            ("state", json!("offline")),
            ("temporary", json!(true)),
            ("target", json!("ssh host")),
            ("target", json!("wsl.exe -d Ubuntu -u root -e sh -c")),
        ] {
            let mut r = row.clone();
            r[k] = v;
            assert!(!local_wsl(&r, &p));
        }
    }

    #[test]
    fn lost_reply_does_not_repeat_a_mutation() -> Result<()> {
        let listener = TcpListener::bind((LOOPBACK, 0))?;
        let channel = Channel(BufReader::new(TcpStream::connect(listener.local_addr()?)?));
        let (mut remote, _) = listener.accept()?;
        let params = json!({"machine":"test","core":"core","cli":"/test/herdr-bots","request":{"method":"chat.send","params":{"body":"one"}}});
        let key = json!(["test", "core", "/test/herdr-bots"]).to_string();
        let route = Route {
            checked: Some(Instant::now()),
            core: "core".into(),
            idle: vec![channel],
            ..Route::default()
        };
        ROUTES
            .lock()
            .unwrap()
            .insert(key.clone(), Arc::new(Mutex::new(route)));
        let peer = thread::spawn(move || -> Result<V> {
            let mut lines = BufReader::new(remote.try_clone()?);
            assert_eq!(read_line(&mut lines, 20)?, "ping");
            writeln!(remote, "pong")?;
            Ok(serde_json::from_str(&read_line(&mut lines, 1024)?)?)
        });
        assert!(try_call(&params).unwrap().is_err());
        assert_eq!(peer.join().unwrap()?, params["request"]);
        let r = ROUTES.lock().unwrap().remove(&key).unwrap();
        assert!(r.lock().unwrap().idle.is_empty());
        Ok(())
    }

    #[test]
    fn watch_does_not_block_a_read_and_idle_channels_are_reused() -> Result<()> {
        let listener = TcpListener::bind((LOOPBACK, 0))?;
        let socket = || -> Result<_> {
            let client = TcpStream::connect(listener.local_addr()?)?;
            client.set_read_timeout(Some(Duration::from_secs(3)))?;
            let (server, _) = listener.accept()?;
            server.set_read_timeout(Some(Duration::from_secs(3)))?;
            Ok((Channel(BufReader::new(client)), BufReader::new(server)))
        };
        let (read, mut reader) = socket()?;
        let (watch, mut watcher) = socket()?;
        let mut p = json!({"machine":"watch-test","core":"one","cli":"/a/herdr-bots","request":{"method":"machine.watch"}});
        let key = json!([p["machine"], p["core"], p["cli"]]).to_string();
        let route = Route {
            checked: Some(Instant::now()),
            core: "one".into(),
            idle: vec![read, watch],
            ..Route::default()
        };
        ROUTES
            .lock()
            .unwrap()
            .insert(key.clone(), Arc::new(Mutex::new(route)));
        let receive = |reader: &mut BufReader<TcpStream>| -> Result<V> {
            assert_eq!(read_line(reader, 20)?, "ping");
            writeln!(reader.get_mut(), "pong")?;
            Ok(serde_json::from_str(&read_line(reader, 1024)?)?)
        };
        let wait = p.clone();
        let waiting = thread::spawn(move || try_call(&wait).unwrap());
        assert_eq!(receive(&mut watcher)?, p["request"]);
        p["request"]["method"] = json!("snapshot");
        for n in 0..3 {
            let read = p.clone();
            let task = thread::spawn(move || try_call(&read).unwrap());
            assert_eq!(receive(&mut reader)?, p["request"]);
            writeln!(reader.get_mut(), "{}", json!({"result":n}))?;
            assert_eq!(task.join().unwrap()?, n);
        }
        writeln!(watcher.get_mut(), "{}", json!({"result":"changed"}))?;
        assert_eq!(waiting.join().unwrap()?, "changed");
        let route = ROUTES.lock().unwrap().remove(&key).unwrap();
        assert_eq!(route.lock().unwrap().idle.len(), 2);
        Ok(())
    }
}
