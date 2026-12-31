//! Owner-initiated, short-lived checks of a saved stdio MCP server.
use super::*;
mod checks;
pub(crate) mod codex_login;
mod credentials;
pub(crate) mod launch;
#[cfg(any(windows,test))]
pub(crate) mod relay;
mod validation;
use std::io::Read;
use std::sync::mpsc;

fn executable(server: &V) -> Result<&str> {
    let program = server.field("command",4096)?;
    ensure!(program == program.trim() && !program.contains(['\r','\n'])
        && program.encode_utf16().count() <= 1024, "実行ファイルを一つ指定してください");
    if let Some(args) = server.get("args") {
        ensure!(args.as_array().is_some_and(|a| a.len()<=64 && a.iter().all(|s|
            s.as_str().is_some_and(|s| !s.contains('\0') && s.encode_utf16().count()<=4096))),
            "引数は64件までです");
    }
    Ok(program)
}

fn tool_url(cfg:&V) -> Result<&str> {
    let url=cfg.field("url",8192)?;
    let (scheme,addr)=url.split_once("://").context("HTTP または HTTPS の URL を確認してください")?;
    ensure!((scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        && url.encode_utf16().count() <= 2048 && !addr.contains(['\\','\0'])
        && !addr.contains(char::is_control) && !addr.contains(char::is_whitespace)
        && cfg["command"].is_null() && (cfg["transport"].is_null() || cfg["transport"]=="http"),
        "サーバー URL を確認してください");
    let authority=addr.split(['/','?','#']).next().unwrap_or("");
    let location=if let Some((user,rest))=authority.rsplit_once('@') {
        ensure!(user.is_empty() || user==":","認証情報を URL に含めないでください");
        rest
    }else{authority};
    let (host,port)=if location.starts_with('[') {
        let (ipv6,other)=location.split_once(']').context("IPv6 の URL を確認してください")?;
        ipv6[1..].parse::<std::net::Ipv6Addr>().context("IPv6 の URL を確認してください")?;
        ensure!(other.is_empty() || other.starts_with(':'),"ポート番号を確認してください");
        (ipv6,other.strip_prefix(':'))
    }else{
        ensure!(!location.contains(['[',']','<','>','|','^','%']),"サーバー名を確認してください");
        location.split_once(':').map_or((location,None),|(host,port)|(host,Some(port)))
    };
    ensure!(!host.is_empty() && port.is_none_or(|p|p.is_empty() || p.bytes().all(|b|b.is_ascii_digit()) && p.parse::<u16>().is_ok()),
        "サーバー名とポート番号を確認してください");
    let domain=host.strip_suffix('.').unwrap_or(host);
    if domain.rsplit('.').next().is_some_and(|n| !n.is_empty() &&
        (n.bytes().all(|v| v.is_ascii_digit()) || n.strip_prefix("0x").or_else(||n.strip_prefix("0X"))
            .is_some_and(|n|n.bytes().all(|v|v.is_ascii_hexdigit())))) {
        // Numeric suffixes are IPv4, including the abbreviated and radix forms.
        let parts:Vec<_>=domain.split('.').collect();
        ensure!(parts.len()<=4,"IPv4 の URL を確認してください");
        for (index,part) in parts.iter().enumerate() {
            let (digits,base)=if let Some(rest)=part.strip_prefix("0x").or_else(||part.strip_prefix("0X")) {
                (if rest.is_empty() {"0"} else {rest},16)
            } else if part.len()>1 && part.starts_with('0') { (&part[1..],8) } else { (*part,10) };
            let value=u64::from_str_radix(digits,base).context("IPv4 の URL を確認してください")?;
            let bits=if index+1==parts.len() {8*(4-index)} else {8};
            ensure!(value<(1u64<<bits),"IPv4 の URL を確認してください");
        }
    }
    Ok(url)
}

fn command(b: &V, server: &V) -> Result<Command> {
    let program = executable(server)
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
            && !line.contains(['\n', '\r', '\0']),
        "ローカルの起動コマンドを1行で指定してください"
    );
    let words = tokenize(&line)?;
    if words.len()>3 && matches!(words[0].as_str(),"claude"|"codex") && words[1]=="mcp" && words[2]=="add"
        && !words.iter().any(|s|s=="--") && words.iter().any(|s|s.contains("://")) {
        let mut tokens=words[3..].iter();
        let mut name=None;
        let mut url=None;
        let mut headers=Vec::new();
        while let Some(token)=tokens.next(){
            match token.as_str(){
                "-t"|"--transport"=>ensure!(tokens.next().map(String::as_str)==Some("http"), "HTTP を指定してください"),
                "--scope"|"-s"=>{tokens.next().context("範囲を指定してください")?;},
                "--header"|"-H"=>{
                    let (key,value)=tokens.next().and_then(|s|s.split_once(':')).context("ヘッダーを確認してください")?;
                    headers.push(json!({"key":key.trim(),"value":value.trim()}));
                }
                "--url"=>{ensure!(url.is_none(),"URL は1件までです");url=Some(tokens.next().context("URL を指定してください")?);},
                _ if !token.starts_with('-') && name.is_none()=> name=Some(token.clone()),
                _ if !token.starts_with('-') && url.is_none()=> url=Some(token),
                _=>bail!("インポートする MCP 追加行を確認してください"),
            }
        }
        return Ok((name.context("名前を指定してください")?,json!({"url":url.context("URL を指定してください")?,"transport":"http","headers":headers})));
    }
    ensure!(!words.first().is_some_and(|s|s.contains("://")),"コマンドの形式を確認してください");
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
            .skip_while(|s| matches!(**s, "-y" | "--yes" | "--quiet" | "-q"))
            .next()
            .filter(|s| !s.starts_with('-') && !s.contains([':', '=']) && !look::sensitive(s))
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
    validation::transport_fields(cfg)?;
    let url = tool_url(cfg)?;
    let headers = validation::secrets(cfg, old, true)?;
    let mut result=json!({"url":url,"headers":headers,"type":"http"});
    if let Some(enabled)=cfg.get("enabled"){result["enabled"]=enabled.clone();}
    validation::server(&result)?;
    Ok(result)
}

fn source_config(source: &str, explicit: Option<&str>) -> Result<V> {
    let source=source.trim();
    let (name,mut cfg)=if source.split_once("://").is_some_and(|(scheme,_)|matches!(scheme.to_ascii_lowercase().as_str(),"http"|"https")) {
        let url=json!({"url":source,"transport":"http","headers":[]});
        let origin=validation::origin(source)?;
        let host=origin.split_once("://").unwrap().1.rsplit_once(':').unwrap().0;
        let candidate=host.split(['.','[',']',':']).find(|part| !matches!(*part,""|"www"|"api"|"mcp"|"server"))
            .map(|name|name.chars().filter(|c|c.is_ascii_alphanumeric() || matches!(*c,'-'|'_')).take(64).collect::<String>())
            .filter(|name|!name.is_empty()).unwrap_or_else(||"tool".into());
        (candidate,url)
    }else{pasted(source)?};
    cfg["name"]=json!(explicit.unwrap_or(&name));
    Ok(cfg)
}

fn guard_caller(db:&Store, op:&str, p:&V)->Result<()> {
    rooms::verify_origin(db,p)?;
    ensure!(db.features()?.bots,"この実行先の Bots はオフです");
    if let Some(cid)=p["caller"].as_str() {
        let c=db.chat(cid)?;
        ensure!(!matches!(op,"bots.tools.setHostMcpServers"|"bots.tools.loginStatus"|"bots.tools.cancelLogin") && !p.yes("login"),
            "所有者の画面から操作してください");
        ensure!(!c.yes("closed") && c["bot"]==p["bot"],"呼び出した会話とボットが一致しません");
        ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND purpose='tidy' AND delivery='running'",[cid])?,
            "記憶整理中は操作できません");
        if !matches!(op,"bots.tools.list"|"bots.tools.details"|"bots.tools.context"|"bots.tools.cancelProblems") {
            ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND purpose='look' AND delivery='running'",[cid])?,
                "見回り中は読み取り専用です");
        }
    }
    Ok(())
}

pub fn input(db: &Store, op: &str, p: &mut V) -> Result<()> {
    ensure!(p.get("caller").is_none() && p["on"].is_null() && p["onClient"].is_null(),
        "この実行先の会話を指定してください");
    if let Some(id)=p.get("callerSessionId").filter(|id| !id.is_null()) {
        let chat=arguments::chat(db,id.as_str().context("会話を指定してください")?)?;
        let c=db.chat(chat.as_str().unwrap_or(""))?;
        if p["bot"].is_null() { p["bot"]=c["bot"].clone(); }
        p["caller"]=c["id"].clone();
        p["botId"]=p["bot"].clone();
    }
    guard_caller(db,op,p)?;
    let b=db.bot(p.field("bot",128)?)?;
    ensure!(!b.yes("archived"),"このボットは削除されています");
    if !p["source"].is_null() {
        ensure!(matches!(op,"bots.tools.add"|"bots.tools.context") && p["config"].is_null() && p["server"].is_null(),
            "接続の指定が重複しています");
        p["config"]=source_config(p.field("source",524288)?,p["name"].as_str())?;
    }
    ensure!(p["scope"].is_null() || matches!(p.s("scope"), "all" | "remote"),"調べる範囲を確認してください");
    if op=="bots.tools.update" && !p["server"].is_null() && p["version"].is_null() {
        ensure!(!p["botId"].is_string() && p["revision"].is_number(),"接続の版を指定してください");
    }
    if p["revision"].is_null() {p["revision"]=b["revision"].clone();}
    if !p["_probeActor"].is_null() && op=="bots.tools.problems" {p["scope"]=json!("remote");}
    if op=="bots.tools.connect" && p["request"].is_null() {p["request"]=json!(uid());}
    if p["config"].is_null() {return Ok(())}
    ensure!(matches!(op,"bots.tools.add"|"bots.tools.update"|"bots.tools.context") && p["server"].is_null(),
        "接続の指定が重複しています");
    let cfg=&p["config"];
    validation::transport_fields(cfg)?;
    ensure!(cfg.get("credential").is_none() && cfg.get("headerNames").is_none(),
        "資格情報の参照を直接指定できません");
    let name=cfg.field("name",64)?.to_owned();
    validation::name(&name)?;
    ensure!(op.ends_with("update") || p["name"].is_null() || p["name"]==name,"接続名が一致しません");
    let key=p["name"].as_str().unwrap_or(&name).to_owned();
    let previous:V=serde_json::from_str(b.s("tools"))?;
    let old=if op.ends_with("update") {
        ensure!(previous[&key].is_object() && p["version"]==credentials::version(db,&b,&previous)?,"接続が更新されました");
        credentials::read(db,&b,&previous[&key]).unwrap_or(V::Null)
    }else{V::Null};
    let mut server=if !cfg["url"].is_null(){
        ensure!(cfg["env"].is_null() && cfg["args"].is_null(),"URL にはヘッダーを指定してください");
        http(cfg,&old)?
    }else{
        ensure!(cfg["args"].is_array() && cfg["headers"].is_null() && cfg["transport"].is_null(),
            "ローカルのコマンドと引数を確認してください");
        json!({"command":executable(cfg)?,"args":cfg["args"],"env":validation::secrets(cfg,&old,false)?})
    };
    merge_extras(&mut server,cfg);
    validation::server(&server)?;
    p["server"]=server;
    p["name"]=json!(key);
    Ok(())
}

pub fn check(db: &Store, p: &V, cancel: bool) -> Result<V> {
    let bot = db.bot(p.s("bot"))?;
    if cancel {return checks::cancel(db,&bot,p);}
    let key=checks::key(&bot,p,p.field("request",64)?)?;
    ensure!(bot["revision"] == p["revision"], "設定を再読込してください");
    let config = resolve(db, &bot)?;
    let server = &config[p.field("name", 200)?];
    ensure!(!server["url"].is_string(), "URL のサインインは未対応です。保存済みヘッダーを確認してください");
    let mut cmd = command(&bot, server)?;
    db.exec(
        "INSERT INTO settings(name,value) VALUES(?,?)",
        params![key, now()],
    )?;
    let out = probe(db, &key, &mut cmd);
    db.tx(true,|| {
        ensure!(db.exec("DELETE FROM settings WHERE name=?", [&key])? == 1,"診断を取り消しました");
        let current=db.bot(bot.s("id"))?;
        if current["revision"]!=bot["revision"] || current["tool_epoch"]!=bot["tool_epoch"] {
            return Ok(false);
        }
        db.exec(
            "INSERT OR REPLACE INTO probes(bot,name,config,error,created) VALUES(?,?,?,?,?)",
            params![
                bot["id"],
                p["name"],
                hash(&server.to_string()),
                out.as_ref().err().map(|e| cut(&validation::scrub(server,&e.to_string()), 250)),
                now()
            ],
        )?;
        Ok(true)
    }).and_then(|valid| {ensure!(valid,"診断中に設定が変わりました");Ok(())})?;
    db.signal()?;
    let mut response=out?;
    response["protocol"]=json!(validation::scrub(server,response.s("protocol")));
    if let Some(tools)=response["tools"].as_array_mut(){
        for value in tools { *value=json!(validation::scrub(server,value.as_str().unwrap_or_default())); }
    }
    response["revision"]=bot["revision"].clone();
    Ok(response)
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
                    checks::active(db,key)?,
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
        let (authority, path) = location.split_once('/').map_or((location,""),|(host,_)|(host,&location[host.len()..]));
        let host = authority.rsplit('@').next().unwrap_or("");
        let address=format!("{scheme}://{host}{path}");
        return if look::sensitive(&address) { "[redacted]".into() } else { address };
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
fn queue_tool_limits() -> Result<()> {
    let url = format!("https://x/{}", "あ".repeat(2038));
    assert_eq!(tool_url(&json!({"url":url}))?, url);
    for invalid in [format!("{url}x"),"https://a:b@host/path".into(),"ftp://host".into(),
        "http://:443/path".into(),"https://[::1]:65536".into(),"https://999.999.999.999/".into(),
        "https://host.9".into(), "https://127.0.0.256/".into(), "http://0xfffffffff/".into()] {
        assert!(http(&json!({"url":invalid}), &V::Null).is_err());
        assert!(tool_url(&json!({"url":invalid})).is_err());
    }
    for good in ["https://192.0.2.1/","https://[::1]/a@b","http://127.0.0.1:80/","http://127.1/"] {
        assert_eq!(tool_url(&http(&json!({"url":good}), &V::Null)?)?,good);
    }
    let http = json!({"url":"http://localhost/path@v1","headers":{"key":"secret"}});
    assert!(tool_url(&http).is_ok());
    assert_eq!(masked(&http,"headers"),json!([{"key":"key","configured":true}]));
    let mut server=json!({"command":"あ".repeat(1024),"args":vec!["x";64],"env":{"TOKEN":"secret"}});
    assert!(executable(&server).is_ok());
    assert_eq!(masked(&server,"env"),json!([{"key":"TOKEN","configured":true}]));
    server["args"]=json!(vec!["x";65]);
    assert!(executable(&server).is_err());
    server["args"]=json!([]);
    for invalid in ["x".repeat(1025)," x".into(),"x ".into(),"x\ny".into()] {
        server["command"]=json!(invalid);
        assert!(executable(&server).is_err());
    }
    Ok(())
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

pub(crate) fn parse_owned(db: &Store, text: &str) -> Result<V> {
    let values: V=serde_json::from_str(text).context("MCP の設定を確認してください")?;
    let rows=values.as_object().context("MCP の設定を確認してください")?;
    ensure!(!db.has("SELECT 1 FROM json_each(?) GROUP BY key HAVING count(*)>1",[text])?,
        "サーバー名が重複しています");
    let mut ids=std::collections::BTreeSet::new();
    for (name,server) in rows {
        ensure!(!name.is_empty() && name.len()<=200 && !name.contains(char::is_control),
            "MCP の設定名を確認してください");
        validation::server(server)?;
        if let Some(id)=server.get("credential") {
            ensure!(server["headers"].is_null() && ids.insert(id.as_str().context("資格情報を確認してください")?),
                "資格情報が重複しています");
        }
    }
    Ok(values)
}

pub fn info(db: &Store, p: &V, op: &str) -> Result<V> {
    let b=db.bot(p.s("bot"))?;
    let own=parse_owned(db,b.s("tools"))?;
    let mut cfg=own.clone();
    let public=p["botId"].is_string();
    let mut problems=vec![];
    let owners=validation::owner_servers(db,&b);
    let owner_error=owners.is_err();
    let (owners,disabled)=owners.unwrap_or_default();
    let inherited=owners.difference(&disabled).map(|name|json!({"name":name,"agentOwned":true})).collect::<Vec<_>>();
    let mut servers=vec![];
    let mut owned=vec![];
    let mut shared_rows=vec![];
    let mut shared_error=V::Null;
    match shared(db, &b) {
        Ok(host)=>{
            for (name,server) in host.as_object().unwrap() {
                shared_rows.push(json!({"name":name,"enabled":server["enabled"]!=false}));
                if b.yes("host_mcp") && cfg.get(name).is_none(){ cfg[name]=server.clone(); }
            }
        }
        Err(error)=>shared_error=json!(error.to_string()),
    }
    for (name, s) in cfg.as_object().unwrap() {
        let remote=s["url"].is_string();
        let own_server=own.get(name).is_some();
        let detail=validation::scrub(s,&tool_detail(s));
        let program=if remote { V::Null } else {
            json!(validation::scrub(s,&tool_detail(&json!({"command":s["command"]}))))
        };
        let mut row=json!({"name":name,"enabled":s["enabled"]!=false,"program":program,"detail":detail,
            "remote":remote,"kind":if remote{"remote"}else{"stdio"}});
        if remote && s.s("url").strip_prefix("https://backend.composio.dev/tool_router/")
            .and_then(|url|url.strip_suffix("/mcp")).is_some_and(|id|!id.is_empty() &&
            id.bytes().all(|c| c.is_ascii_alphanumeric()||matches!(c,b'-'|b'_'))) {
            row["managed"]=json!(true);
            row["detail"]=json!("Composio");
        }
        let mut summary=row.clone();
        summary["detail"]=if remote {
            json!(detail.split_once("://").map(|(_,rest)|rest.split('/').next().unwrap_or("")).unwrap_or(""))
        }else{program};
        servers.push(summary);
        let lost=own_server && (unprotected_headers(s) ||
            s["credential"].is_string() && credentials::read(db,&b,s).is_err());
        if own_server {
            row["codexLogin"]=json!(codex_login::supported(s,b.s("agent")));
            row["revision"]=settings_revision(s);
            row["needsHeaders"]=json!(lost);
            owned.push(row);
        }
        // The local owner CLI also reports a previous explicit check of a shared
        // connection. Bot-scoped and remote diagnostics only inspect dedicated rows.
        if p["scope"]=="remote" && (!remote || !own_server) || public && !own_server {continue;}
        if own_server && (owners.contains(name) || owner_error) {
            problems.push(json!({"name":name,"problem":if owner_error{"Agent の MCP 設定を確認できません"}else{"Agent に同名の設定があります。ボットの接続名を変更してください"}}));
        }
        if lost {
            problems.push(json!({"name":name,"kind":"sign-in","problem":"保存済みヘッダーを開けません。再入力してください。"}));
        }else if own_server && !remote && s["enabled"]!=false && let Err(err)=command(&b,s) {
            problems.push(json!({"name":name,"problem":validation::scrub(s,&err.to_string())}));
        }
        if let Some(last)=db.rows("SELECT error,created FROM probes WHERE bot=? AND name=? AND config=? AND error IS NOT NULL",
            params![b["id"],name,hash(&s.to_string())])?.pop(){
            problems.push(json!({"name":name,"problem":validation::scrub(s,last.s("error")),"created":last["created"]}));
        }
    }
    let mut out=json!({"bot":b["id"],"revision":b["revision"],"servers":servers,"problems":problems,"own":owned,
        "inherited":inherited,"reservedNames":owners,"ownerError":owner_error,"hostMcpServers":b.yes("host_mcp"),"hostServers":shared_rows,"hostError":shared_error,
        "agent":b["agent"],"project":b["project"],"cwd":b["home"],"folder":b["home"],"platform":if cfg!(windows){"win32"}else{"linux"}});
    if !b.s("project").is_empty(){out["hostMcpWorkspaceKey"]=json!(format!("folder:{}",b.s("project")));}
    if public && op.ends_with(".problems") {
        let mut map=json!({});
        for problem in problems {
            map[problem.s("name")]=json!({"kind":problem["kind"].as_str().unwrap_or("failed"),"detail":problem["problem"]});
        }
        out["problems"]=map;
    }
    if op.ends_with(".context") && p["source"].is_string(){out["draft"]=p["config"].clone();}
    if op.ends_with("details") {
        let name=p.field("name",200)?;
        let s=own.get(name).context("この Bot の設定がありません")?;
        out["server"]=if s["url"].is_string(){
            let headers=if s["credential"].is_string(){
                json!(s["headerNames"].as_array().into_iter().flatten().map(|key|json!({"key":key,"configured":true})).collect::<Vec<_>>())
            }else{masked(s,"headers")};
            json!({"name":name,"url":tool_url(s)?,"transport":"http","headers":headers})
        }else{
            json!({"name":name,"command":executable(s)?,"args":s["args"].as_array().cloned().unwrap_or_default(),"env":masked(s,"env")})
        };
        out["version"]=json!(credentials::version(db,&b,&own)?);
    }
    Ok(out)
}

pub(crate) fn check_owner_names(db: &Store, bot: &V, cfg: &V, old: &V) -> Result<()> {
    let changed = cfg.as_object().context("接続一覧を確認してください")?.iter()
        .filter(|(name,server)| old[*name] != **server).map(|(name,_)| name).collect::<Vec<_>>();
    if !changed.is_empty() {
        let owners = validation::owner_names(db,bot)
            .map_err(|_|anyhow!("Agent の設定を確認できません"))?;
        ensure!(changed.iter().all(|name| !owners.contains(*name)), "所有者の MCP サーバーと同じ名前です");
    }
    Ok(())
}

// Only the transport parser may supply launch fields or credential references.
fn merge_extras(server:&mut V, from:&V) {
    for (key,value) in from.as_object().into_iter().flatten() {
        if !matches!(key.as_str(),"name"|"command"|"env"|"args"|"url"|"transport"|"type"|"headers"|"credential"|"headerNames")
            && server.get(key).is_none() {
            server[key]=value.clone();
        }
    }
}

pub fn change(db: &Store, p: &V) -> Result<V> {
    let op=p.s("operation");
    guard_caller(db,op,p)?;
    let b=db.bot(p.s("bot"))?;
    ensure!(!b.yes("archived") && p["revision"]==b["revision"],"設定が更新されました");
    homes::check(&b)?;
    let mut cfg=parse_owned(db,b.s("tools"))?;
    if op=="bots.tools.setHostMcpServers" {
        ensure!(p["enabled"].is_boolean(),"ホスト設定のオンまたはオフを指定してください");
        if p.yes("enabled")!=b.yes("host_mcp") {
            if p.yes("enabled"){shared(db,&b)?;}
            db.exec("UPDATE bots SET host_mcp=?,revision=revision+1,tool_epoch=tool_epoch+1 WHERE id=?",
                params![p["enabled"],b["id"]])?;
            store::manifest(&db.bot(b.s("id"))?)?;
        }
        return info(db,p,"list");
    }
    ensure!(matches!(op,"bots.tools.add"|"bots.tools.update"|"bots.tools.remove"),"ツールの操作を確認してください");
    let key=p.field("name",200)?;
    let previous=cfg.get(key).cloned().unwrap_or_default();
    let updating=op.ends_with(".update");
    let removing=op.ends_with(".remove");
    let name=if updating {p["config"]["name"].as_str().unwrap_or(key)}else{key};
    if updating {
        ensure!(previous.is_object(),"このボットの接続がありません");
        if p["botId"].is_string() || !p["version"].is_null() || !p["config"].is_null(){
            ensure!(p["version"]==credentials::version(db,&b,&cfg)?,"接続が更新されました");
        }
    }
    if removing {
        if previous.is_null() && !p["botId"].is_string() {bail!("このボットの接続がありません");}
        cfg.as_object_mut().unwrap().remove(key);
    }else{
        if p["botId"].is_string() || p["config"].is_object(){ validation::name(name)?; }
        ensure!(updating && key==name || cfg.get(name).is_none(),"このボットに同名の接続があります");
        ensure!(!validation::owner_names(db,&b).map_err(|_|anyhow!("Agent の設定を確認できません"))?.contains(name),
            "所有者の MCP サーバーと同じ名前です");
        let mut server=p["server"].clone();
        validation::server(&server)?;
        ensure!(server.get("credential").is_none() && server.get("headerNames").is_none(),
            "資格情報の参照を直接指定できません");
        merge_extras(&mut server,&previous);
        #[cfg(any(windows,test))]
        if server["headers"].as_object().is_some_and(|v|!v.is_empty()) {relay::validate(&server)?;}
        credentials::save(db,&b,&previous,&mut server)?;
        if updating {cfg.as_object_mut().unwrap().remove(key);}
        cfg[name]=server;
    }
    let data=cfg.to_string();
    ensure!(data.len()<=4*1024*1024,"設定が大きすぎます");
    if data!=b.s("tools") || (!removing && cfg[name]["credential"].is_string()) {
        ensure!(db.exec("UPDATE bots SET tools=?,revision=revision+1,tool_epoch=tool_epoch+1 WHERE id=? AND revision=?",
            params![data,b["id"],b["revision"]])?==1,"設定が更新されました");
        credentials::discard(db,&b,&previous,&cfg[name])?;
        db.exec("INSERT OR REPLACE INTO settings VALUES(?,?)",params![format!("mcp-own/{}",b.s("id")),uid()])?;
        store::manifest(&db.bot(b.s("id"))?)?;
    }
    let mut result=info(db,p,"list")?;
    if removing {result["removed"]=json!(name);}
    else {
        result["tool"]=result["own"].as_array().unwrap().iter().find(|row|row["name"]==name)
            .context("保存した接続がありません")?.clone();
        if op.ends_with(".add") && let Some(c)=p["caller"].as_str() {
            let id=db.add(c,"system",&format!("{} にツール {} を追加しました",b.s("name"),name),
                false,&json!({"purpose":"tool-added"}))?;
            let card=json!({"toolAdded":{"bot":b["id"],"name":name,"detail":result["tool"]["detail"],
                "remote":result["tool"]["remote"],"created":now()}});
            db.exec("UPDATE messages SET card=? WHERE id=?",params![card,id])?;
        }
    }
    Ok(result)
}

pub(super) fn forget(db:&Store,bot:&V)->Result<()>{
    credentials::forget(db,bot)?;
    db.exec("DELETE FROM settings WHERE name IN (?,?)",params![format!("mcp-own/{}",bot.s("id")),format!("skills/entry/{}",bot.s("id"))])?;
    let waiters=format!("mcp/{}/",bot.s("id"));
    let copies=format!("skills/copies/{}",hash(&json!([bot["home"],bot["id"]]).to_string()));
    db.exec("DELETE FROM settings WHERE substr(name,1,length(?1))=?1 OR name=?2",params![waiters,copies])?;
    Ok(())
}

fn scoped(db: &Store, key: &str) -> Result<V> {
    let data = db
        .rows("SELECT value FROM settings WHERE name=?", [key])?
        .pop();
    let value = match data {
        None => json!({}),
        Some(row) => serde_json::from_str(row.s("value"))?,
    };
    for s in value.as_object().context("ホストの接続一覧を確認してください")?.values() {
        validation::server(s)?;
    }
    Ok(value)
}
fn project_key(db: &Store, root: &str) -> Result<Option<String>> {
    let spec = projects::get(db,root)?;
    Ok(if let Some(id) = spec["id"].as_str() {
        Some(format!("host.mcp.project/{id}"))
    } else if projects::removed(db,root)? {
        // A path-only key predates the removed registration. Its owner cannot be proven.
        None
    } else {
        Some(format!("host.mcp/{root}"))
    })
}
fn host_scope(db:&Store,key:&str)->Result<V> {
    Ok(json!({"home":db.root,"id":format!("host/{}/{}",servers::identity(db)?,key)}))
}

pub fn host_update(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db,p)?;
    let servers = p["servers"]
        .as_object()
        .context("servers で接続一覧を指定してください")?;
    ensure!(p["servers"].to_string().len() <= 8192, "設定が大きすぎます");
    let mut normalized = p["servers"].clone();
    for (key, s) in servers {
        text(key, 200)?;
        ensure!(!key.contains(char::is_control) && s.get("credential").is_none() && s.get("headerNames").is_none(),
            "共通接続の設定を確認してください");
        if s["url"].is_string() {
            normalized[key] = http(s, &V::Null)?;
        } else {
            validation::server(s)?;
        }
        #[cfg(any(windows,test))]
        if unprotected_headers(&normalized[key]) {relay::validate(&normalized[key])?;}
        #[cfg(not(any(windows,test)))]
        ensure!(!unprotected_headers(&normalized[key]),"この実行先では OS の鍵保管庫を利用できないため、ヘッダーを保存できません");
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
        project_key(db, &root)?.context("プロジェクトを再登録してから接続を設定してください")?
    };
    // Even a malformed old definition must be replaceable after confirmation.
    let previous=db.rows("SELECT value FROM settings WHERE name=?",[&key])?.pop().unwrap_or_default();
    let prev:V=serde_json::from_str(previous.s("value")).unwrap_or_default();
    let affected = db.rows(
        "SELECT id,name FROM bots WHERE host_mcp=1 AND (?1='' OR project=?1) ORDER BY id",
        [&root],
    )?;
    let check = hash(&json!([servers::identity(db)?, db.root,db.database,key,previous,servers,affected]).to_string());
    if p["confirm"].is_null() {
        return Ok(
            json!({"confirm":check,"affected":affected,"names":servers.keys().collect::<Vec<_>>()}),
        );
    }
    ensure!(
        p["confirm"] == check,
        "設定が変わりました。もう一度確認してください"
    );
    let scope=host_scope(db,&key)?;
    credentials::forget(db,&scope)?;
    for entry in normalized.as_object_mut().unwrap().values_mut(){
        credentials::save(db,&scope,&V::Null,entry)?;
    }
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
        params![key, normalized],
    )?;
    if normalized!=prev {
        db.exec("UPDATE bots SET tool_epoch=tool_epoch+1 WHERE host_mcp=1 AND (?1='' OR project=?1)",[&root])?;
    }
    Ok(json!({"saved":true,"affected":affected}))
}
// A project switch can only toggle an existing project-specific definition.
// Host-wide defaults, individual Bot overrides and credentials stay private.
pub fn project_servers(db: &Store, p: &V) -> Result<V> {
    let root=p.field("root",4096)?;
    let spec=projects::get(db,root)?;
    ensure!(spec.n("revision")>0 && spec["revision"]==p["revision"]
        && spec["id"]==p["expectedProject"] && Path::new(root).resolved()?==Path::new(root),
        "プロジェクトを読み直してください");
    let key=project_key(db,root)?.context("プロジェクトを読み直してください")?;
    let mut servers=scoped(db,&key)?;
    let affected=db.rows("SELECT id,name FROM bots WHERE host_mcp=1 AND project=? ORDER BY id",[root])?;
    let token=|cfg:&V|hash(&json!([key,spec["id"],cfg,affected]).to_string());
    if p["action"]=="switch" {
        let name=p.field("name",200)?;
        let enabled=p["enabled"].as_bool().context("オンまたはオフを指定してください")?;
        ensure!(p["version"]==token(&servers) && servers[name].is_object(),
            "サーバーまたは利用者が変わりました。読み直してください");
        if (servers[name]["enabled"]!=false)!=enabled {
            servers[name]["enabled"]=json!(enabled);
            db.exec("UPDATE settings SET value=? WHERE name=?",params![servers,key])?;
            db.exec("UPDATE bots SET tool_epoch=tool_epoch+1 WHERE host_mcp=1 AND project=?",[root])?;
        }
    } else {
        ensure!(p["action"]=="list","MCP の操作を確認してください");
    }
    let rows:Vec<_>=servers.as_object().unwrap().iter().map(|(name,config)|{
        let detail=if config["url"].is_string(){
            let safe=tool_detail(config);
            safe.split_once("://").and_then(|(_,location)|location.split('/').next())
                .unwrap_or("[redacted]").to_string()
        }else{
            tool_detail(&json!({"command":config["command"]}))
        };
        json!({"name":name,"detail":detail,"enabled":config["enabled"]!=false})
    }).collect();
    Ok(json!({"servers":rows,"version":token(&servers),"affected":affected}))
}
fn scoped_runtime(db:&Store,key:&str)->Result<V>{
    let mut servers=scoped(db,key)?;
    for entry in servers.as_object_mut().unwrap().values_mut(){
        ensure!(!unprotected_headers(entry),"未保護の共通接続を再設定してください");
        if entry["credential"].is_string(){
            *entry=credentials::read(db,&host_scope(db,key)?,entry)
                .map_err(|_|anyhow!("共通接続のヘッダーを再設定してください"))?;
        }
    }
    Ok(servers)
}
pub fn shared(db: &Store, b: &V) -> Result<V> {
    let mut values = scoped_runtime(db,"host.mcp")?;
    if !b.s("project").is_empty() && let Some(key) = project_key(db, b.s("project"))? {
        let extra = scoped_runtime(db, &key)?;
        values
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
    }
    Ok(values)
}
pub fn for_chat(db: &Store, b: &V, c: &V) -> Result<V> {
    ensure!(b["id"]==c["bot"],"ツールを使うボットを確認してください");
    let root = if !b.yes("host_mcp") {None} else if c["kind"] == "worker" { projects::worker_project(db,b,c)? } else { projects::chat_project(db,b,c)? };
    let mut scope = b.clone();
    let latest = db.bot(b.s("id"))?;
    ensure!(latest["tool_epoch"] == b["tool_epoch"] && latest["host_mcp"] == b["host_mcp"]
        && latest["tools"] == b["tools"], "MCP の設定が変わりました。再試行してください");
    if root.as_deref()!=Some(b.s("project")) || b["project"]!=latest["project"]
        || latest["project_id"] != projects::get(db, b.s("project"))?["id"] {
        scope["project"] = V::Null;
    }
    let resolved = resolve(db,&scope)?;
    let latest=db.bot(b.s("id"))?;
    ensure!(latest["tool_epoch"] == b["tool_epoch"] && latest["host_mcp"] == b["host_mcp"]
        && latest["tools"] == b["tools"] && latest["project"] == b["project"],
        "起動中に MCP の設定が変わりました。再試行してください");
    Ok(resolved)
}

// Dedicated and shared credentials have separate scopes. A missing Bot
// credential must never resolve to a similarly named shared connection.
pub(crate) fn launch_settings(db:&Store,b:&V,c:&V,settings:&mut V)->Result<()> {
    let mut tools=for_chat(db,b,c)?;
    let own=parse_owned(db,b.s("tools"))?;
    let mut current_agent=b.clone();
    if c["agent"].is_string(){current_agent["agent"]=c["agent"].clone();}
    match validation::owner_names(db,&current_agent){
        Ok(owners)=>tools.as_object_mut().unwrap().retain(|name,_| !owners.contains(name)),
        Err(_)=>{
            eprintln!("Agent の設定を読めないため、追加の MCP 接続を省きました");
            tools=json!({});
        }
    }
    let mut protected=vec![];
    let mut dedicated=vec![];
    for (name,server) in tools.as_object_mut().unwrap() {
        *server=validation::runtime(server)?;
        if server["enabled"]!=false && unprotected_headers(server) {
            protected.push(name.clone());
            if own.get(name).is_some(){ dedicated.push(name.clone()); }
        }
    }
    if !protected.is_empty() {
        ensure!(cfg!(any(windows,test)), "この実行先では保存済みの接続を使用できません");
        let own_stamp=db.rows("SELECT value FROM settings WHERE name=?", [format!("mcp-own/{}",b.s("id"))])?.pop().unwrap_or_default();
        ensure!(db.bot(b.s("id"))?["tool_epoch"]==b["tool_epoch"],"接続設定が変更されました");
        settings["toolRelay"]=json!({"names":protected,"dedicated":dedicated,"root":db.root,"database":db.database,
            "chat":c["id"],"token":c["token"],"home":b["home"],"ownStamp":own_stamp.s("value")});
    }
    settings["tools"]=json!(tools.to_string());
    if matches!(c.s("agent"),"codex"|"claude") && tools!=json!({}) {
        settings["ownTools"]=json!(own.as_object().unwrap().keys().collect::<Vec<_>>());
        if c["agent"]=="codex" {settings["toolSession"]=c["id"].clone();}
    }
    Ok(())
}

pub(crate) fn for_provider(config:&V,tools:&mut V)->Result<()>{
    let entries=tools.as_object_mut().context("MCP の形式")?;
    entries.retain(|_,server|server["enabled"]!=false);
    for (name,server) in entries{
        *server=validation::runtime(server)?;
        ensure!(!unprotected_headers(server) || (cfg!(any(windows,test)) &&
            config["toolRelay"]["names"].as_array().is_some_and(|rows|rows.iter().any(|row|row==name.as_str()))),
            "保護された接続の経路がありません");
    }
    Ok(())
}

fn unprotected_headers(server:&V) -> bool {
    server["headers"].as_object().is_some_and(|v| !v.is_empty())
}

pub fn resolve(db: &Store, b: &V) -> Result<V> {
    let mut cfg = if b.yes("host_mcp") {
        shared(db,b).unwrap_or_else(|_| {
            eprintln!("この実行先の MCP 設定が読めないため、共通サーバーを使用しません");
            json!({})
        })
    } else {json!({})};
    let own=parse_owned(db,b.s("tools"))?;
    for (name,server) in own.as_object().unwrap(){
        cfg.as_object_mut().unwrap().remove(name);
        if unprotected_headers(server) {
            eprintln!("保護されていない接続を省きました。ボットのツール設定でヘッダーを再入力してください。");
            continue;
        }
        match credentials::read(db,b,server){
            Ok(expanded)=>cfg[name]=expanded,
            Err(_)=>eprintln!("保存済みのヘッダーを開けない接続を省きました。ボットのツール設定で再入力してください。"),
        }
    }
    Ok(cfg)
}

// The owner explicitly requested a refresh. Do not hold a SQLite transaction
// while waiting for processes. One cancel key covers all children of a check.
pub fn problems(db: &Store, p: &V) -> Result<V> {
    let b = db.bot(p.field("bot", 128)?)?;
    ensure!(p["revision"] == b["revision"], "設定が更新されました");
    let cfg=parse_owned(db,b.s("tools"))?;
    let Ok(owners)=validation::owner_names(db,&b) else {return info(db,p,"bots.tools.problems")};
    let targets = cfg
        .as_object()
        .context("設定を確認してください")?
        .iter()
        .filter(|(name, s)| s["enabled"] != false && s["url"].is_null() && p["scope"] != "remote" && !owners.contains(*name))
        .collect::<Vec<_>>();
    if targets.is_empty() {
        return info(db, p, "bots.tools.problems");
    }
    let wait=checks::Wait::begin(db,&b,p)?;
    let key=&wait.token;
    let active = || -> Result<()> {
        ensure!(
            checks::active(db,key)?,
            "診断を取り消しました"
        );
        ensure!(
            db.has("SELECT 1 FROM bots WHERE id=? AND revision=? AND tool_epoch=?",params![b["id"],b["revision"],b["tool_epoch"]])?,
            "診断中に設定が変わりました"
        );
        Ok(())
    };
    let check = || -> Result<V> {
        if !wait.leader {
            wait.follow(db)?;
            let mut out=info(db,p,"bots.tools.problems")?;
            ensure!(out["revision"]==b["revision"],"診断中に設定が変わりました");
            out["checked"]=json!(targets.len());
            return Ok(out);
        }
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
                            result.err().map(|e| cut(&validation::scrub(server,&format!("{e:#}")), 250)),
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
        ensure!(out["revision"]==b["revision"],"診断中に設定が変わりました");
        out["checked"] = json!(checked);
        Ok(out)
    };
    let result = check();
    wait.finish(db,result.is_ok())?;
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
