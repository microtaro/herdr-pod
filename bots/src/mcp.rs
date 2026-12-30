//! Owner-initiated, short-lived checks of a saved stdio MCP server.
use super::*;
use std::io::Read;
use std::sync::mpsc;

fn command(b: &V, server: &V) -> Result<Command> {
    let program = server
        .field("command", 4096)
        .context("診断できるのはローカルの stdio サーバーです")?;
    ensure!(
        !server.get("url").is_some_and(V::is_string) && server["enabled"] != false,
        "接続方式・有効化を確認してください"
    );
    let mut cmd = platform::command(program);
    cmd.current_dir(b.s("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(args) = server.get("args") {
        for arg in args.as_array().context("args は配列です")? {
            cmd.arg(arg.as_str().context("引数は文字列です")?);
        }
    }
    for k in provider::API_KEYS {
        cmd.env_remove(k);
    }
    match &server["env"] {
        V::Object(vars) => {
            for (k, v) in vars {
                ensure!(
                    !k.is_empty() && !k.contains('='),
                    "環境変数名を確認してください"
                );
                cmd.env(k, v.as_str().context("環境変数は文字列です")?);
            }
        }
        V::Array(vars) => {
            for v in vars {
                let name = v.field("name", 512)?;
                ensure!(!name.contains('='), "環境変数名を確認してください");
                cmd.env(name, v["value"].as_str().context("環境変数は文字列です")?);
            }
        }
        V::Null => {}
        _ => bail!("env を確認してください"),
    }
    Ok(cmd)
}

// A pasted launch command is data. Never hand it to a shell or expand variables.
fn pasted(source: &str) -> Result<(String, V)> {
    let line = source.trim().replace("\\\r\n", "").replace("\\\n", "");
    ensure!(
        !line.starts_with(['{', '['])
            && !line.contains("://")
            && !line.contains(['\n', '\r', '\0']),
        "ローカルの起動コマンドを1行で指定してください"
    );
    let words = tokenize(&line)?;
    let mut env = vec![];
    let mut put = |s: &str| -> Result<()> {
        let (k, v) = s.split_once('=').context("環境変数には値が必要です")?;
        ensure!(
            k.bytes()
                .enumerate()
                .all(|(i, c)| c.is_ascii_alphabetic() || c == b'_' || i > 0 && c.is_ascii_digit()),
            "環境変数名を確認してください"
        );
        env.push(json!({"key":k,"value":v}));
        Ok(())
    };
    let mut tokens = words.iter().map(String::as_str).peekable();
    while let Some(s) = tokens.next_if(|s| s.contains('=')) {
        put(s)?;
    }
    let mut command = tokens.next().context("起動コマンドがありません")?;
    let mut named = None;
    if matches!(command, "claude" | "codex") && tokens.peek() == Some(&"mcp") {
        tokens.next();
        ensure!(tokens.next() == Some("add"), "mcp add だけを取り込めます");
        while let Some(token) = tokens.next() {
            match token {
                "--" => break,
                "--env" | "-e" => put(tokens.next().context("環境変数を確認してください")?)?,
                "--transport" | "-t" => ensure!(
                    tokens.next() == Some("stdio"),
                    "ローカル接続を指定してください"
                ),
                "--scope" | "-s" => {
                    tokens.next().context("範囲を確認してください")?;
                }
                x if !x.starts_with('-') && named.is_none() => named = Some(x.to_owned()),
                _ => bail!("接続名と -- に続く起動コマンドを指定してください"),
            }
        }
        ensure!(named.is_some(), "接続名がありません");
        command = tokens.next().context("サーバーのコマンドがありません")?;
    }
    let args: Vec<_> = tokens.collect();
    let name = named.unwrap_or_else(|| {
        let key = args
            .iter()
            .find(|s| !s.starts_with('-'))
            .copied()
            .unwrap_or(command);
        let clean = |s: &str| {
            s.split(['-', '_', '.'])
                .map(|part| {
                    part.chars()
                        .filter(char::is_ascii_alphanumeric)
                        .collect::<String>()
                        .to_ascii_lowercase()
                })
                .filter(|k| {
                    !matches!(
                        k.as_str(),
                        "" | "mcp"
                            | "server"
                            | "servers"
                            | "api"
                            | "www"
                            | "app"
                            | "com"
                            | "io"
                            | "dev"
                            | "ai"
                    )
                })
                .collect::<Vec<_>>()
                .join("-")
        };
        let n = if key.contains(['/', '\\']) && !key.starts_with('@') {
            let mut path: Vec<_> = key.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
            if let Some(i) = path.iter().position(|s| matches!(*s, "home" | "Users")) {
                path.drain(..(i + 2).min(path.len()));
            }
            path.iter()
                .rev()
                .enumerate()
                .filter_map(|(i, s)| {
                    let part = if i == 0 {
                        s.rsplit_once('.').map_or(*s, |(base, _)| base)
                    } else {
                        *s
                    };
                    (!matches!(
                        part,
                        "index" | "main" | "src" | "dist" | "build" | "bin" | "lib" | "out"
                    ))
                    .then(|| clean(part))
                })
                .find(|s| !s.is_empty())
                .unwrap_or_default()
        } else {
            let (scope, key) = key
                .trim_start_matches('@')
                .split_once('/')
                .unwrap_or(("", key));
            let plain = clean(key.split('@').next().unwrap_or(""));
            if plain.is_empty() {
                clean(scope)
            } else {
                plain
            }
        };
        if n.is_empty() {
            "tool".into()
        } else {
            cut(&n, 64)
        }
    });
    Ok((name, json!({"command":command,"args":args,"env":env})))
}
fn masked(s: &V, field: &str) -> V {
    let mut rows = vec![];
    if let Some(map) = s[field].as_object() {
        for key in map.keys() {
            rows.push(json!({"key":key,"configured":true}));
        }
    } else if let Some(values) = s[field].as_array() {
        for entry in values {
            rows.push(json!({"key":entry["name"],"configured":true}));
        }
    }
    V::Array(rows)
}

fn http(cfg: &V, old: &V) -> Result<V> {
    let url = cfg.field("url", 2048)?;
    let addr = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .context("http または https の URL を入力してください")?;
    ensure!(
        !addr.split(['/', '?', '#']).next().unwrap_or("").is_empty()
            && !addr.contains(['@', '\\', '#'])
            && !addr.contains(char::is_whitespace)
            && !addr.contains(char::is_control)
            && cfg["command"].is_null()
            && (cfg["transport"].is_null() || cfg["transport"] == "http"),
        "サーバー URL を確認してください"
    );
    let mut headers = json!({});
    let empty = vec![];
    let rows = if cfg["headers"].is_null() {
        &empty
    } else {
        cfg["headers"]
            .as_array()
            .context("ヘッダーを確認してください")?
    };
    ensure!(rows.len() <= 64, "ヘッダーが多すぎます");
    for row in rows {
        let key = row.field("key", 128)?.to_ascii_lowercase();
        ensure!(
            key.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
                && headers.get(&key).is_none(),
            "ヘッダーの名前または重複を確認してください"
        );
        let val = if row.yes("keep") && old["url"] == url {
            old["headers"][&key]
                .as_str()
                .context("ヘッダーを再入力してください")?
        } else {
            row.field("value", 4096)?
        };
        ensure!(
            !val.contains(char::is_control),
            "ヘッダーの値を確認してください"
        );
        headers[key] = json!(val);
    }
    Ok(json!({"url":url,"headers":headers,"type":"http"}))
}
// Translate only explicit, saved MCP settings on the local owner API.
// Compare the existing record before reusing a masked value.
pub fn input(db: &Store, op: &str, p: &mut V) -> Result<()> {
    if let Some(id) = p["callerSessionId"].as_str() {
        let c = db.chat(arguments::chat(db, id)?.as_str().unwrap_or(""))?;
        ensure!(!c.yes("closed"), "会話が終了しています");
        if p["bot"].is_null() {
            p["bot"] = c["bot"].clone();
        }
        if matches!(
            op,
            "bots.tools.add"
                | "bots.tools.update"
                | "bots.tools.remove"
                | "bots.tools.setHostMcpServers"
                | "bots.tools.connect"
        ) {
            ensure!(
                !db.has(
                    "SELECT 1 FROM messages WHERE chat=? AND purpose='look' AND delivery='running'",
                    params![c["id"]]
                )?,
                "見回り中は読み取り専用です"
            );
        }
        p["caller"] = c["id"].clone();
        p["botId"] = p["bot"].clone();
    }
    let b = db.bot(p.field("bot", 128)?)?;
    if !p["source"].is_null() {
        ensure!(
            op.ends_with(".add") && p["config"].is_null() && p["server"].is_null(),
            "接続の指定が重複しています"
        );
        let source = p.field("source", 4096)?.trim();
        let (name, mut cfg) = if source.starts_with("https://") || source.starts_with("http://") {
            let host = source.split('/').nth(2).unwrap_or("server");
            (
                host.replace(['.', ':'], "-"),
                json!({"url":source,"transport":"http","headers":[]}),
            )
        } else {
            pasted(source)?
        };
        cfg["name"] = json!(p["name"].as_str().unwrap_or(&name));
        p["config"] = cfg;
    }
    ensure!(
        p["scope"].is_null() || matches!(p.s("scope"), "all" | "remote"),
        "調べる範囲を確認してください"
    );
    if p["revision"].is_null() {
        p["revision"] = b["revision"].clone();
    }
    if op == "bots.tools.connect" && p["request"].is_null() {
        p["request"] = json!(uid());
    }
    if p["config"].is_null() {
        return Ok(());
    }
    ensure!(
        matches!(op, "bots.tools.add" | "bots.tools.update") && p["server"].is_null(),
        "接続の指定が重複しています"
    );
    let cfg = &p["config"];
    let name = cfg.field("name", 64)?.to_string();
    ensure!(
        name.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "接続名は英数字と - _ にしてください"
    );
    ensure!(
        p["name"].is_null() || p["name"] == name,
        "接続名が一致しません"
    );
    let previous: V = serde_json::from_str(b.s("tools"))?;
    let old = &previous[&name];
    if op.ends_with("update") {
        ensure!(
            old.is_object() && p["version"] == hash(&previous.to_string()),
            "接続が更新されました"
        );
    }
    if !cfg["url"].is_null() {
        let v = http(cfg, old)?;
        p["name"] = json!(name);
        p["server"] = v;
        return Ok(());
    }
    ensure!(
        cfg["url"].is_null()
            && cfg["args"]
                .as_array()
                .is_some_and(|a| a.len() <= 64 && a.iter().all(V::is_string)),
        "ローカルのコマンドと引数を確認してください"
    );
    let mut values = json!({});
    let rows = cfg["env"]
        .as_array()
        .context("環境変数を確認してください")?;
    ensure!(rows.len() <= 64, "環境変数が多すぎます");
    for row in rows {
        let k = row.field("key", 256)?;
        ensure!(
            values.get(k).is_none() && !k.contains(['=', '\0']),
            "環境変数名が重複または不正です"
        );
        values[k] = match (&row["keep"], &row["value"]) {
            (V::Bool(true), V::Null)
                if old["command"] == cfg["command"] && old["env"][k].is_string() =>
            {
                old["env"][k].clone()
            }
            (V::Null, V::String(v)) if !v.is_empty() && !v.contains('\0') => json!(v),
            _ => bail!("環境変数を再入力してください"),
        };
    }
    p["server"] = json!({"command":cfg.field("command",4096)?,"args":cfg["args"],"env":values});
    p["name"] = json!(name);
    Ok(())
}
pub fn check(db: &Store, p: &V, cancel: bool) -> Result<V> {
    let bot = db.bot(p.s("bot"))?;
    if cancel && p["botId"].is_string() && p["request"].is_null() {
        let prefix = format!("mcp/{}/", bot.s("id"));
        let count = db.exec(
            "DELETE FROM settings WHERE substr(name,1,length(?1))=?1",
            [prefix],
        )?;
        return Ok(json!({"canceled":true,"cancelled":true,"count":count}));
    }
    let request = p.field("request", 64)?;
    ensure!(
        request.bytes().all(|c| c.is_ascii_alphanumeric()),
        "診断番号が不正です"
    );
    let key = format!("mcp/{}/{}", bot.s("id"), request);
    if cancel {
        db.exec("DELETE FROM settings WHERE name=?", [&key])?;
        return Ok(json!({"canceled":true,"cancelled":true}));
    }
    ensure!(bot["revision"] == p["revision"], "設定を再読込してください");
    let config = resolve(db, &bot)?;
    let server = &config[p.field("name", 200)?];
    let mut cmd = command(&bot, server)?;
    db.exec(
        "INSERT INTO settings(name,value) VALUES(?,?)",
        params![key, now()],
    )?;
    let out = probe(db, &key, &mut cmd);
    if db.exec("DELETE FROM settings WHERE name=?", [&key])? == 1 {
        db.exec(
            "INSERT OR REPLACE INTO probes(bot,name,config,error,created) VALUES(?,?,?,?,?)",
            params![
                bot["id"],
                p["name"],
                hash(&server.to_string()),
                out.as_ref().err().map(|e| cut(&e.to_string(), 250)),
                now()
            ],
        )?;
        db.signal()?;
    }
    out
}
fn probe(db: &Store, key: &str, cmd: &mut Command) -> Result<V> {
    let (mut child, group) =
        platform::ProcessGroup::spawn(cmd).context("MCP の起動に失敗しました")?;
    let mut input = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        for line in BufReader::new(stdout.take(2_097_152))
            .lines()
            .map_while(Result::ok)
        {
            if let Ok(data) = serde_json::from_str::<V>(&line)
                && tx.send(data).is_err()
            {
                break;
            }
        }
    });
    let result = (|| {
        let start = Instant::now();
        let receive = |id: i64| -> Result<V> {
            while start.elapsed() < Duration::from_secs(12) {
                ensure!(
                    db.has("SELECT 1 FROM settings WHERE name=?", [key])?,
                    "診断を取り消しました"
                );
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(v) if v["id"] == id && v["method"].is_null() => {
                        ensure!(
                            v["result"].is_object(),
                            "MCP がエラーを返しました。接続設定と認証を確認してください"
                        );
                        return Ok(v);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => bail!("MCP の応答が途切れました"),
                    _ => (),
                }
            }
            bail!("MCP が12秒以内に応答しませんでした")
        };
        writeln!(
            input,
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"herdr-bots","version":"0.1.0"},"capabilities":{}}})
        )?;
        let hello = receive(1)?;
        let info = &hello["result"];
        let version = info.field("protocolVersion", 64)?;
        writeln!(
            input,
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )?;
        let mut tools = vec![];
        let mut more = false;
        if info["capabilities"]["tools"].is_object() {
            writeln!(
                input,
                "{}",
                json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}})
            )?;
            let response = receive(2)?;
            let list = response["result"]["tools"]
                .as_array()
                .context("ツール一覧の形式が不正です")?;
            for t in list.iter().take(100) {
                tools.push(cut(t.s("name"), 128));
            }
            more = list.len() > 100 || response["result"]["nextCursor"].is_string();
        }
        Ok(json!({"protocol":version,"tools":tools,"more":more,"ms":start.elapsed().as_millis()}))
    })();
    drop(input);
    // The temporary probe is its own process group, never the agent's.
    group.kill();
    let _ = child.wait();
    result
}

// Settings include saved credentials. Only a keyed, process-local token may leave the host.
// Keep the server's display name out so a rename preserves the last check.
fn settings_revision(server: &V) -> V {
    use hmac::{Hmac, KeyInit, Mac};
    type Signer = Hmac<sha2_11::Sha256>;
    static RUN: std::sync::LazyLock<(String, Signer)> = std::sync::LazyLock::new(|| {
        let mut key = [0u8; 32];
        for chunk in key.chunks_exact_mut(16) {
            chunk.copy_from_slice(Uuid::new_v4().as_bytes());
        }
        (
            Uuid::new_v4().to_string(),
            Signer::new_from_slice(&key).unwrap(),
        )
    });
    let mut settings = server.clone();
    if let Some(obj) = settings.as_object_mut() {
        obj.remove("name");
    }
    let mut signer = RUN.1.clone();
    signer.update(settings.to_string().as_bytes());
    let digest = signer
        .finalize()
        .into_bytes()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    json!({"hostRun":RUN.0, "digest":digest})
}

#[test]
fn private_revision() {
    let token = |name: &str, value: &str| {
        settings_revision(&json!({"name":name,"headers":{"Authorization":value}}))
    };
    let a = token("a", "confidential");
    assert_eq!(a, token("b", "confidential"));
    assert_ne!(a["digest"], token("a", "changed")["digest"]);
    assert_eq!(a.s("digest").len(), 64);
    assert!(!a.to_string().contains("confidential"));
}

// The conversation and list only receive a display value, never headers, env,
// URL user info or the value of credential flags. Keep the editor independent.
fn tool_detail(server: &V) -> String {
    fn safe(value: &str) -> String {
        if look::sensitive(value)
            || value.contains("://")
                && (value.contains('@') || value.contains('?') || value.contains('#'))
        {
            return "[redacted]".into();
        }
        value.to_owned()
    }
    if let Some(url) = server["url"].as_str() {
        let url = url.split(['?', '#']).next().unwrap_or("");
        let Some((scheme, location)) = url.split_once("://") else {
            return "[redacted]".into();
        };
        let location = location.rsplit('@').next().unwrap_or("");
        return safe(&format!("{scheme}://{location}"));
    }
    let mut parts = vec![safe(server.s("command"))];
    let mut previous = "";
    for arg in server["args"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(V::as_str)
    {
        let (flag, prefix, value) = if arg.starts_with("-H") && arg.contains(':') {
            ("-H", "-H", &arg[2..])
        } else if arg.starts_with('-')
            && let Some((flag, value)) = arg.split_once('=')
        {
            (flag, &arg[..=flag.len()], value)
        } else {
            (previous, "", arg)
        };
        let lower = flag.to_ascii_lowercase();
        let masked = if matches!(flag, "--header" | "-H") {
            if let Some((key, _)) = value.split_once(':') {
                format!("{prefix}{}: [redacted]", safe(key))
            } else {
                format!("{prefix}[redacted]")
            }
        } else if flag == "-p"
            || flag.starts_with('-')
                && [
                    "password",
                    "passwd",
                    "key",
                    "secret",
                    "token",
                    "session",
                    "auth",
                    "cookie",
                    "credential",
                    "signature",
                    "bearer",
                    "access",
                ]
                .iter()
                .any(|word| lower.contains(word))
        {
            format!("{prefix}[redacted]")
        } else {
            safe(arg)
        };
        parts.push(masked);
        previous = arg;
    }
    parts.join(" ")
}
#[test]
fn no_argument_values() {
    let launch = json!({"command":"bin","args":["one","--api-key=hidden","-HSecret: hidden","--header","Authorization: hidden","--password","hidden","https://name:hidden@example.test/x","--user","u"]});
    let shown = tool_detail(&launch);
    assert!(!shown.contains("hidden"));
    assert!(shown.starts_with("bin one --api-key=[redacted]"));
    assert_eq!(
        tool_detail(&json!({"url":"https://name:hidden@example.test/path?key=hidden"})),
        "https://example.test/path"
    );
}

pub fn info(db: &Store, p: &V, op: &str) -> Result<V> {
    let b = db.bot(p.s("bot"))?;
    let cfg = resolve(db, &b)?;
    let own: V = serde_json::from_str(b.s("tools"))?;
    let public = p["botId"].is_string();
    let mut owned = vec![];
    let mut inherited = vec![];
    let mut servers = vec![];
    let mut problems = vec![];
    for (name, s) in cfg.as_object().context("MCP 設定が不正です")? {
        let remote = s["url"].is_string();
        let detail = tool_detail(s);
        let row = json!({"name":name,"enabled":s["enabled"]!=false,"program":s["command"],"detail":detail,"remote":remote,"kind":if remote{"remote"}else{"stdio"}});
        let mut summary = row.clone();
        // The local host health card is intentionally compact.
        summary["detail"] = if remote {
            json!(
                detail
                    .split_once("://")
                    .map(|(_, rest)| rest.split('/').next().unwrap_or(""))
                    .unwrap_or("")
            )
        } else {
            s["command"].clone()
        };
        servers.push(summary);
        if own.get(name).is_some() {
            let mut row = row;
            row["revision"] = settings_revision(s);
            owned.push(row);
        } else {
            inherited.push(row);
        }
        if public && own.get(name).is_none() || p["scope"] == "remote" && s["url"].is_null() {
            continue;
        }
        if !remote
            && s["enabled"] != false
            && let Err(err) = command(&b, s)
        {
            problems.push(json!({"name":name,"problem":err.to_string()}));
        }
        if let Some(last)=db.rows("SELECT error,created FROM probes WHERE bot=? AND name=? AND config=? AND error IS NOT NULL",params![b["id"],name,hash(&s.to_string())])?.pop(){problems.push(json!({"name":name,"problem":last["error"],"created":last["created"]}));}
    }
    let mut out = json!({"bot":b["id"],"revision":b["revision"],"servers":servers,"problems":problems,"own":owned,"inherited":inherited,"hostMcpServers":b.yes("host_mcp"),"hostMcpWorkspaceKey":format!("folder:{}",if b.s("project").is_empty(){b.s("id")}else{b.s("project")}),"agent":b["agent"],"cwd":b["home"],"folder":b["home"],"platform":if cfg!(windows) {"win32"} else {"linux"}});
    if public && op.ends_with(".problems") {
        let mut map = json!({});
        for problem in problems {
            map[problem.s("name")] = json!({"kind":"failed","detail":problem["problem"]});
        }
        out["problems"] = map;
    }
    if op.ends_with("details") {
        let name = p.field("name", 200)?;
        let s = own.get(name).context("この Bot の設定がありません")?;
        out["server"] = if s["url"].is_string() {
            json!({"name":name,"url":s["url"],"transport":"http","headers":masked(s,"headers")})
        } else {
            json!({"name":name,"command":s["command"],"args":s["args"].as_array().cloned().unwrap_or_default(),"env":masked(s,"env")})
        };
        out["version"] = json!(hash(&own.to_string()));
    }
    Ok(out)
}
pub fn change(db: &Store, p: &V) -> Result<V> {
    let b = db.bot(p.s("bot"))?;
    ensure!(p["revision"] == b["revision"], "設定が更新されました");
    let mut cfg: V = serde_json::from_str(b.s("tools"))?;
    let servers = cfg.as_object_mut().context("設定を確認してください")?;
    let op = p.s("operation");
    if op.ends_with("setHostMcpServers") {
        ensure!(
            p["enabled"].is_boolean(),
            "ホスト設定のオンまたはオフを指定してください"
        );
        db.exec(
            "UPDATE bots SET host_mcp=?,revision=revision+1,tool_epoch=tool_epoch+1 WHERE id=?",
            params![p["enabled"], b["id"]],
        )?;
        store::manifest(&db.bot(b.s("id"))?)?;
        return info(db, p, "list");
    } else {
        let key = p.field("name", 200)?;
        ensure!(
            servers.contains_key(key) != op.ends_with("add"),
            "接続名または既存の設定を確認してください"
        );
        if op.ends_with("remove") {
            servers.remove(key);
        } else {
            servers.insert(key.to_owned(), p["server"].clone());
        }
    }
    for (name, s) in servers {
        ensure!(
            !name.is_empty()
                && name.len() <= 200
                && !name.contains(char::is_control)
                && s.is_object(),
            "接続の設定を確認してください"
        );
        if s["enabled"] != false && !s["url"].is_string() {
            command(&b, s)?;
        }
    }
    let data = cfg.to_string();
    ensure!(data.len() <= 8192, "設定が大きすぎます");
    db.exec(
        "UPDATE bots SET tools=?,revision=revision+1,tool_epoch=tool_epoch+1 WHERE id=?",
        params![data, b["id"]],
    )?;
    store::manifest(&db.bot(b.s("id"))?)?;
    let mut result = info(db, p, "list")?;
    if op.ends_with(".remove") {
        result["removed"] = p["name"].clone();
    } else {
        result["tool"] = result["own"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == p["name"])
            .context("保存した接続がありません")?
            .clone();
        if op.ends_with(".add")
            && let Some(c) = p["caller"].as_str()
        {
            db.add(
                c,
                "system",
                &format!("{} にツール {} を追加しました", b.s("name"), p.s("name")),
                false,
                &json!({"purpose":"tool-added"}),
            )?;
        }
    }
    Ok(result)
}

pub fn host(db: &Store) -> Result<V> {
    scoped(db, "host.mcp")
}
fn scoped(db: &Store, key: &str) -> Result<V> {
    let data = db
        .rows("SELECT value FROM settings WHERE name=?", [key])?
        .pop();
    let value = match data {
        None => json!({}),
        Some(row) => serde_json::from_str(row.s("value"))?,
    };
    ensure!(value.is_object(), "ホストの接続一覧を確認してください");
    Ok(value)
}
pub fn host_update(db: &Store, p: &V) -> Result<V> {
    let servers = p["servers"]
        .as_object()
        .context("servers で接続一覧を指定してください")?;
    ensure!(p["servers"].to_string().len() <= 8192, "設定が大きすぎます");
    let mut normalized = p["servers"].clone();
    for (key, s) in servers {
        text(key, 200)?;
        if s["url"].is_string() {
            normalized[key] = http(s, &V::Null)?;
        } else {
            command(&json!({"home":db.root}), s)?;
        }
    }
    let root = if p.s("project").is_empty() {
        String::new()
    } else {
        Path::new(p.field("project", 4096)?)
            .resolved()?
            .to_string_lossy()
            .into_owned()
    };
    let key = if root.is_empty() {
        "host.mcp".to_owned()
    } else {
        format!("host.mcp/{root}")
    };
    let prev = scoped(db, &key)?;
    let affected = db.rows(
        "SELECT id,name FROM bots WHERE host_mcp=1 AND (?1='' OR project=?1) ORDER BY id",
        [&root],
    )?;
    let check = hash(&json!([key, prev, servers, affected]).to_string());
    if p["confirm"].is_null() {
        return Ok(
            json!({"confirm":check,"affected":affected,"names":servers.keys().collect::<Vec<_>>()}),
        );
    }
    ensure!(
        p["confirm"] == check,
        "設定が変わりました。もう一度確認してください"
    );
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
        params![key, normalized],
    )?;
    Ok(json!({"saved":true,"affected":affected}))
}
pub fn shared(db: &Store, b: &V) -> Result<V> {
    let mut values = host(db)?;
    if !b.s("project").is_empty() {
        let extra = scoped(db, &format!("host.mcp/{}", b.s("project")))?;
        values
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
    }
    Ok(values)
}
pub fn resolve(db: &Store, b: &V) -> Result<V> {
    let mut cfg = if b.yes("host_mcp") {
        shared(db, b)?
    } else {
        json!({})
    };
    let own: V = serde_json::from_str(b.s("tools"))?;
    cfg.as_object_mut()
        .unwrap()
        .extend(own.as_object().context("設定を確認してください")?.clone());
    Ok(cfg)
}

// The owner explicitly requested a refresh. Do not hold a SQLite transaction
// while waiting for processes. One cancel key covers all children of a check.
pub fn problems(db: &Store, p: &V) -> Result<V> {
    let b = db.bot(p.field("bot", 128)?)?;
    ensure!(p["revision"] == b["revision"], "設定が更新されました");
    let cfg: V = serde_json::from_str(b.s("tools"))?;
    let targets = cfg
        .as_object()
        .context("設定を確認してください")?
        .iter()
        .filter(|(_, s)| s["enabled"] != false && s["url"].is_null() && p["scope"] != "remote")
        .collect::<Vec<_>>();
    if targets.is_empty() {
        return info(db, p, "bots.tools.problems");
    }
    let request = p["request"].as_str().map_or_else(uid, String::from);
    ensure!(
        !request.is_empty()
            && request.len() <= 64
            && request.bytes().all(|c| c.is_ascii_alphanumeric()),
        "診断番号が不正です"
    );
    let key = format!("mcp/{}/{request}", b.s("id"));
    db.exec(
        "INSERT INTO settings(name,value) VALUES(?,?)",
        params![key, now()],
    )?;
    let active = || -> Result<()> {
        ensure!(
            db.has("SELECT 1 FROM settings WHERE name=?", [&key])?,
            "診断を取り消しました"
        );
        ensure!(
            db.bot(b.s("id"))?["revision"] == b["revision"],
            "診断中に設定が変わりました"
        );
        Ok(())
    };
    let check = || -> Result<V> {
        let mut checked = 0;
        for group in targets.chunks(4) {
            active()?;
            let results = thread::scope(|scope| {
                let mut workers = vec![];
                for &(name, server) in group {
                    let (root, bot, key) = (&db.root, &b, &key);
                    workers.push((
                        name,
                        server,
                        scope.spawn(move || -> Result<()> {
                            let conn = Store::open(root)?;
                            let mut cmd = command(bot, server)?;
                            probe(&conn, key, &mut cmd).map(|_| ())
                        }),
                    ));
                }
                workers
                    .into_iter()
                    .map(|(name, server, w)| {
                        let result = w
                            .join()
                            .map_err(|_| anyhow!("診断に失敗しました"))
                            .and_then(|r| r);
                        (
                            name,
                            hash(&server.to_string()),
                            result.err().map(|e| cut(&format!("{e:#}"), 250)),
                        )
                    })
                    .collect::<Vec<_>>()
            });
            db.tx(true,||{
                active()?;
                for (name,version,problem) in results{
                    db.exec("INSERT OR REPLACE INTO probes(bot,name,config,error,created) VALUES(?,?,?,?,?)",params![b["id"],name,version,problem,now()])?;
                    checked+=1;
                }
                Ok(())
            })?;
        }
        db.signal()?;
        let mut out = info(db, p, "bots.tools.problems")?;
        out["checked"] = json!(checked);
        Ok(out)
    };
    let result = check();
    db.exec("DELETE FROM settings WHERE name=?", [key])?;
    result
}

pub(crate) fn tokenize(line: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = None;
    let mut rest = line.chars();
    let mut active = false;
    while let Some(c) = rest.next() {
        if quoted.is_none() && c.is_whitespace() {
            if active {
                words.push(std::mem::take(&mut word));
                active = false;
            }
            continue;
        }
        active = true;
        if quoted == Some(c) {
            quoted = None;
        } else if quoted.is_none() && matches!(c, '\'' | '"') {
            quoted = Some(c);
        } else if c == '\\' && quoted != Some('\'') && !cfg!(windows) {
            word.push(rest.next().context("エスケープが途中で終わっています")?);
        } else {
            ensure!(
                !(quoted.is_none() && "|&;<>()*?".contains(c)
                    || quoted != Some('\'') && "$`".contains(c)),
                "シェル展開は使えません"
            );
            word.push(c);
        }
    }
    ensure!(quoted.is_none(), "引用符が閉じていません");
    if active {
        words.push(word);
    }
    Ok(words)
}

#[cfg(all(test, windows))]
#[test]
fn pasted_windows_paths_are_literal() -> Result<()> {
    let (_, cfg) = pasted(
        r#"codex mcp add demo -- "C:\Program Files\実験\tool.exe" \\host\share\file C:\a\b"#,
    )?;
    assert_eq!(cfg["command"], r"C:\Program Files\実験\tool.exe");
    assert_eq!(cfg["args"], json!([r"\\host\share\file", r"C:\a\b"]));
    Ok(())
}
