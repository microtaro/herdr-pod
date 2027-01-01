//! Local-only commands. No remote operation accepts an arbitrary path to read.
use super::*;
use regex::Regex;
use std::{io::Read, sync::LazyLock};
pub(crate) mod work;

const MAX: u64 = 512 * 1024;
const LEFT_OUT: &str = "[line left out: it looked like it held a secret]";

fn refusal(path: &Path) -> Option<&'static str> {
    static NEVER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^(\.env.*|auth\.json|(openclaw|clawdbot|moltbot)\.json|config\.ya?ml|auth-profiles.*|.*\.(pem|key|p12|keychain|keychain-db|sqlite|db|db-wal|db-shm)|.*(secret|token|credential|password).*)$"
    ).unwrap()
    });
    let name = path.to_str()?;
    for part in name.split(['/', '\\']) {
        if matches!(
            part.trim_end_matches([' ', '.'])
                .to_ascii_lowercase()
                .as_str(),
            "credentials"
                | "devices"
                | "identity"
                | "sessions"
                | "vault"
                | "mcp-tokens"
                | "logs"
                | "sandboxes"
                | "codex-home"
                | ".git"
                | "node_modules"
        ) {
            return Some("鍵・認証情報・履歴の保存場所です");
        }
        if NEVER.is_match(part.trim_end_matches([' ', '.'])) {
            return Some("鍵や認証情報を含む可能性があります");
        }
    }
    None
}

fn checked_path(path: &Path) -> Result<PathBuf> {
    let requested = env::current_dir()?.join(path);
    let actual = requested.resolved()?;
    ensure!(
        requested.to_str().is_some() && actual.to_str().is_some(),
        "パスを確認してください"
    );
    if let Some(why) = refusal(&requested).or_else(|| refusal(&actual)) {
        bail!("読み取りません。{why}");
    }
    ensure!(
        requested == actual,
        "リンクや親ディレクトリを経由しない場所を選んでください"
    );
    Ok(actual)
}

fn read_bytes(file: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX,
        "512 KiB 以下の資料を選んでください"
    );
    Ok(bytes)
}

fn redact(bytes: &[u8]) -> String {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(passwords?|passwd|passcodes?|pins?|api[ _-]?keys?|secrets?|tokens?|private[ _-]?keys?|cookies?|credentials?|authorization).*?(:|=|\bis\b)\s*\S|\bbearer\s+\S|://[^\s/@]+:[^\s/@]+@|(?:npm_|hf_|gl(?:pat|dt|rt|cbt|ft|agent|soat|ptt|oas|imt)-|[sr]k_live_|whsec_|xai-|gsk_|pypi-AgE|ghr_|lin_api_|ntn_|ASIA|GOCSPX-|ya29\.|SG\.|r8_|do[opr]_v1_)[\w/+.-]{16,}"
    ).unwrap()
    });
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let secrets = sharing::secret_lines(text);
    let mut count = 0;
    let lines = text
        .split('\n')
        .enumerate()
        .map(|(i, line)| {
            if secrets.contains(&(i + 1)) || NAMED.is_match(line) {
                count += 1;
                LEFT_OUT
            } else {
                line
            }
        })
        .collect::<Vec<_>>();
    let mut out = lines.join("\n");
    if count > 0 {
        out.push_str(&format!("\n({count} 行を除外しました。印は {LEFT_OUT})"));
    }
    out
}

fn read_for_import(name: &str) -> Result<String> {
    if name == "-" {
        return Ok(redact(&read_bytes(io::stdin().lock())?));
    }
    let path = checked_path(Path::new(name))?;
    if path.is_dir() {
        let mut entries = Vec::new();
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            let mut label = entry
                .file_name()
                .to_string_lossy()
                .replace(['\n', '\r'], " ");
            if entry.file_type()?.is_dir() {
                label.push('/');
            }
            if let Err(reason) = checked_path(&entry.path()) {
                label.push_str(&format!(" （除外　{reason}）"));
            }
            entries.push(label);
        }
        entries.sort();
        Ok(entries.join("\n"))
    } else {
        Ok(redact(&read_bytes(platform::read_regular(&path, true)?)?))
    }
}

pub fn import_selection(source: &mut V) -> Result<()> {
    if !source["files"].is_null() {
        let files = source["files"]
            .as_array()
            .context("追加資料の一覧を確認してください")?;
        ensure!(
            files.len() <= 50 && (source["app"] == "export" || files.is_empty()),
            "追加資料は書き出しから50件まで指定できます"
        );
    }
    let mut paths = Vec::new();
    for value in
        std::iter::once(&source["path"]).chain(source["files"].as_array().into_iter().flatten())
    {
        let raw = value.as_str().context("取り込み元を確認してください")?;
        ensure!(
            Path::new(raw).is_absolute() && raw.encode_utf16().count() <= 1024,
            "実行先の絶対パスを指定してください"
        );
        let path = checked_path(Path::new(raw))?;
        ensure!(
            path.is_dir() || path.is_file(),
            "資料またはフォルダーを指定してください"
        );
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    ensure!(paths.len() <= 51, "追加できる資料は50件までです");
    if let Some(index) = paths.iter().position(|p| p.is_dir()) {
        paths[..=index].rotate_right(1);
    }
    source["path"] = json!(paths.remove(0));
    if source["app"] == "export" {
        source["files"] = json!(paths);
    }
    Ok(())
}

fn parse(args: &[String], names: &[&str]) -> Result<V> {
    let mut flags = json!({});
    let mut args = args.iter();
    while let Some(key) = args.next() {
        let key = key
            .strip_prefix("--")
            .context("オプションは -- で指定してください")?;
        ensure!(
            (names.contains(&key) || key == "json") && flags.get(key).is_none(),
            "オプションを確認してください　--{key}"
        );
        flags[key] = if matches!(key, "all-bots" | "json") {
            json!(true)
        } else {
            let value = args.next().context("オプションの値がありません")?.trim();
            ensure!(
                !value.is_empty() && !value.starts_with("--"),
                "値を指定してください　--{key}"
            );
            json!(value)
        };
    }
    Ok(flags)
}

pub(crate) fn resolve_bot(db: &Store, key: &str) -> Result<V> {
    let rows = db.rows("SELECT id,name FROM bots WHERE id NOT LIKE 'project:%'", [])?;
    if let Some(row) = rows.iter().find(|r| r["id"] == key) {
        return Ok(row["id"].clone());
    }
    let matches = rows
        .iter()
        .filter(|r| r.s("name").to_lowercase() == key.to_lowercase())
        .collect::<Vec<_>>();
    ensure!(
        matches.len() == 1,
        "ボットの名前または ID を確認してください"
    );
    Ok(matches[0]["id"].clone())
}

pub(super) fn caller(db: &Store, claim: &str) -> Result<V> {
    let (id, _) = claim.split_once('.').context("会話を確認してください")?;
    let chat = db.chat(id)?;
    ensure!(
        arguments::session_claim(&chat).as_deref() == Some(claim)
            && matches!(chat.s("kind"), "home" | "chat")
            && chat["room"].is_null(),
        "ボット本人の個別の会話で実行してください"
    );
    db.ready(&chat)?;
    ensure!(
        chat.n("pid") > 0 && runtime::terminal(&chat)?,
        "実行中の会話から操作してください"
    );
    Ok(chat)
}

pub(super) fn publish(db: &Store, claim: &str, kind: &str, record: &V) -> Result<V> {
    let actor = caller(db, claim)?;
    let mut result = db.tx(true, || local::record_import(db, &actor, kind, record))?;
    if let Err(error) = db.signal() {
        result["warnings"] = json!([format!(
            "取り込みカードは記録しました。更新を通知できませんでした。{error:#}"
        )]);
    }
    Ok(result)
}

pub fn read_command(args: &[String]) -> Result<V> {
    let flags = parse(args, &["path"])?;
    let out = read_for_import(flags.field("path", 4096)?)?;
    if flags.yes("json") {
        return Ok(json!({"text":out}));
    }
    println!("{out}");
    Ok(V::Null)
}

pub fn forget_in_turn(claim: &str, db: &Store, target: Option<&V>, fact: &str) -> Result<V> {
    let chat = caller(db, claim)?;
    ensure!(
        target.is_none_or(|id| id == &chat["bot"]),
        "自分以外の記憶は変更できません"
    );
    turns::submit(
        Path::new("current"),
        &json!({"op":"memory.forget", "fact":fact}).to_string(),
    )
}

pub fn run(db: &Store, args: &[String], claim: Option<&str>) -> Result<V> {
    let command = args
        .first()
        .context("ボットの操作を指定してください")?
        .as_str();
    let sub = args.get(1).map(String::as_str);
    match (command, sub) {
        ("work" | "asks", _) => work::run(db, args, claim),
        ("look-around", Some("set"))=>look::cli::run(db,&args[2..],claim,false),
        ("suggest",_)=>look::cli::run(db,&args[1..],claim,true),
        ("create", _) => {
            let token=claim.context("ボットの会話で --offer を指定してください")?;
            let actor=caller(db,token)?;
            let p=proposals::flags(db,&actor,&args[1..])?;
            let out=proposals::publish(db,&p,Some(token))?;
            if p.yes("json"){return Ok(out)}
            println!("{}",out.s("message"));
            Ok(V::Null)
        }
        ("list", _) => {
            let flags=parse(&args[1..],&[])?;
            let mut params=json!({"allComputers":true});
            if let Some(token)=claim {
                let source=caller(db,token)?;
                params["callerSessionId"]=source["id"].clone();
                if !source.s("address").is_empty() {params["terminalHandle"]=source["address"].clone();}
            }
            let value=call_owner(db,"bots.roster",params)?;
            if flags.yes("json"){return Ok(value);}
            for bot in value["bots"].as_array().into_iter().flatten(){
                let on=bot["server"].s("on");
                let host=if on.is_empty(){String::new()}else{format!("  --on {on}")};
                println!("{}  {}  {}{host}",bot.s("name"),bot.s("id"),bot.s("agent"));
            }
            for host in value["unreachable"].as_array().into_iter().flatten(){
                println!("{}  接続できません", host.s("name"));
            }
            Ok(V::Null)
        }
        ("connectors", _) => {
            let token=claim.context("ボットの会話から操作してください")?;
            let mut p=parse(&args[1..], &["offer","workspace"])?;
            let op=if p["offer"].is_string(){
                ensure!(p["offer"]=="github","--offer github を指定してください");
                p["source"]=p["offer"].clone();
                "bots.connector.offer"
            }else{
                ensure!(p.s("workspace").is_empty(),"--workspace は --offer と一緒に指定してください");
                "bots.connectors"
            };
            let json=p.yes("json");
            let result=call_local(db,op,p,Some(token))?;
            if json {return Ok(result);}
            if op=="bots.connector.offer" {
                println!("{}",result.s("message"));
            } else {
                let gh=&result["services"][0];
                let login=if !gh.yes("enabled") {"連携オフ"} else {match gh.s("gh") {
                    "signed-in"=>"サインイン済み","signed-out"=>"未サインイン",
                    "missing"=>"未導入",_=>"不明",
                }};
                println!("所有者の gh　{login}");
                println!("ボットの GitHub 受信　{}",if gh.yes("wakes") {"有効"} else {"無効"});
                for place in result["places"].as_array().into_iter().flatten() {
                    println!("{}　{}",place.s("source"),place.s("name"));
                }
            }
            Ok(V::Null)
        }
        ("reply", _) => {
            let token=claim.context("GitHub の会話から操作してください")?;
            let mut args=args[1..].iter();
            let mut p=json!({});
            let mut notes=vec![];
            let parts=Regex::new(r"(?s)^(.+?):([0-9]+):(.+)$")?;
            while let Some(flag)=args.next() {
                match flag.as_str() {
                    "--json"=>{},
                    "--text" if p["text"].is_null()=>p["text"]=json!(args.next().context("返信を指定してください")?),
                    "--note"=>{
                        let note=args.next().context("path:line:text を指定してください")?;
                        ensure!(notes.len()<30,"行のコメントは30件までです");
                        let m=parts.captures(note).context("path:line:text を指定してください")?;
                        notes.push(json!({"path":&m[1],"line":m[2].parse::<u64>()?,"body":&m[3]}));
                    }
                    _=>bail!("--text、--note を確認してください"),
                }
            }
            if !notes.is_empty(){p["review"]=json!({"comments":notes});}
            call_local(db,"connector.reply",p,Some(token))
        }
        ("tools", _) => tools_command(db,&args[1..],claim),
        ("item", _) => items::cli::run(db, &args[1..], claim),
        ("chats" | "new-chat", _) => chat_command(db, args, claim),
        ("import", Some("sources")) => {
            let flags = parse(&args[2..], &[])?;
            let out = call_owner(db, "bots.import.sources", json!({}))?;
            if flags.yes("json") {
                return Ok(out);
            }
            for group in out["sources"]
                .as_array()
                .context("取り込み元を確認してください")?
            {
                println!("{} ({})", group.s("app"), group.s("home"));
                for bot in group["bots"].as_array().into_iter().flatten() {
                    let found = bot["importedAs"]["name"]
                        .as_str()
                        .map(|n| format!("　取込済み {n}"))
                        .unwrap_or_default();
                    println!(
                        "  {}　{}　{}{found}",
                        bot.s("name"),
                        bot.s("agent"),
                        bot.s("path")
                    );
                }
            }
            if out["sources"] == json!([]) {
                println!("取り込み元がありません。");
            }
            Ok(V::Null)
        }
        ("import", Some(kind @ ("plan" | "done"))) => {
            let flags = parse(&args[2..], &["file"])?;
            let token = claim.context("ボット本人の個別の会話で実行してください")?;
            caller(db, token)?;
            let path = checked_path(Path::new(flags.field("file", 4096)?))?;
            let bytes = read_bytes(platform::read_regular(&path, true)?)?;
            let card: V = serde_json::from_slice(&bytes)
                .context("--file に有効な JSON を指定してください")?;
            publish(db, token, kind, &card)
        }
        ("memory", Some("forget")) => {
            let flags = parse(&args[2..], &["fact", "bot"])?;
            let mut params = json!({"fact":flags.field("fact", 6000)?});
            let target = flags["bot"]
                .as_str()
                .map(|name| resolve_bot(db, name))
                .transpose()?;
            let result = if let Some(claim) = claim {
                forget_in_turn(claim, db, target.as_ref(), params.s("fact"))?
            } else {
                params["botId"] = target.context("--bot でボットを選んでください")?;
                call_owner(db, "bots.memory.forget", params)?
            };
            ensure!(
                result.yes("forgot") || result["result"].yes("forgot"),
                "MEMORY.md に一致する記憶がありません"
            );
            Ok(result)
        }
        ("set", _) => {
            let flags = parse(
                &args[1..],
                &[
                    "bot",
                    "agent",
                    "model",
                    "effort",
                    "code-work",
                    "questions",
                    "all-bots",
                ],
            )?;
            let mut work = json!({});
            let mut setup = json!({});
            for (field, name) in [("code-work", "codeWork"), ("questions", "questions")] {
                if let Some(value) = flags.get(field) {
                    work[name] = if value == "default" {
                        V::Null
                    } else {
                        value.clone()
                    };
                }
            }
            for key in ["agent", "model", "effort"] {
                if let Some(value) = flags.get(key) {
                    setup[key] = if key != "agent" && value == "default" {
                        V::Null
                    } else {
                        value.clone()
                    };
                }
            }
            ensure!(
                (work == json!({})) != (setup == json!({})),
                "仕事と質問の設定は Agent の設定と分けて指定してください"
            );
            if let Some(claim) = claim {
                ensure!(
                    !flags.yes("all-bots") && setup == json!({}),
                    "Agent とホスト全体の設定は本人が選んでください"
                );
                let chat = caller(db, claim)?;
                if let Some(name) = flags["bot"].as_str() {
                    ensure!(
                        resolve_bot(db, name)? == chat["bot"],
                        "自分以外の設定は変更できません"
                    );
                }
                catalog::validate_choices(&work)?;
                work["op"] = json!("bot.set");
                return turns::submit(Path::new("current"), &work.to_string());
            }
            if flags.yes("all-bots") {
                ensure!(
                    flags["bot"].is_null()
                        && setup == json!({})
                        && work.as_object().unwrap().values().all(|v| !v.is_null()),
                    "--all-bots は個別指定や default と併用できません"
                );
                return call_owner(db, "mods.workDefaults", work);
            }
            let bot = resolve_bot(db, flags.field("bot", 256)?)?;
            let updates = if work != json!({}) {
                work
            } else {
                json!({"setupEdit":setup})
            };
            let current = db.bot(bot.as_str().context("担当のボットを確認してください")?)?;
            let selected = &updates["setupEdit"];
            if selected.is_object() {
                let name = selected["agent"].as_str().unwrap_or_else(|| current.s("agent"));
                let agent = if name == "antigravity" { "agy" } else { name };
                provider::validate(agent)?;
                let model_changed = selected["model"].is_string() && selected["model"] != current["model"];
                let effort_changed = selected["effort"].is_string() && selected["effort"] != current["effort"];
                let switched = current["agent"] != agent;
                let needs_list = model_changed || effort_changed
                    || switched && (selected["model"].is_string() || selected["effort"].is_string())
                    || selected.get("model") == Some(&V::Null) && !current.s("model").is_empty()
                        && selected["effort"].is_string();
                if needs_list {
                    let list = models::list(db, &json!({"bot":bot,"agent":agent}))?;
                    ensure!(list["source"] == "cli", "実行先のモデル一覧を取得できません");
                }
            }
            call_owner(
                db,
                "bots.update",
                json!({"botId":bot,"updates":updates,
                "expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,"expectedVersion":current["revision"]}),
            )
        }
        _ => bail!("bot import、bot set、bot memory forget のいずれかを指定してください"),
    }
}

fn chat_command(db: &Store, args: &[String], claim: Option<&str>) -> Result<V> {
    let (method, first) = match (args[0].as_str(), args.get(1).map(String::as_str)) {
        ("new-chat", _) => ("bots.chat.reset", 1),
        (_, Some("open")) => ("bots.chats.open", 2),
        (_, Some("close")) => ("bots.chats.close", 2),
        _ => ("bots.chats", 1),
    };
    let mut iter = args[first..].iter();
    let mut ids = Vec::new();
    let mut p = json!({});
    if let Some(token) = claim {
        let actor = caller(db, token)?;
        p["callerSessionId"] = actor["id"].clone();
        p["botId"] = actor["bot"].clone();
    }
    while let Some(key) = iter.next() {
        match key.as_str() {
            "--json" => (),
            "--all" if method == "bots.chats" => p["all"] = json!(true),
            "--focus" if method == "bots.chats.open" => p["focus"] = json!(true),
            "--bot" => {
                let bot = resolve_bot(db, iter.next().context("--bot に名前または ID が必要です")?)?;
                ensure!(p["botId"].is_null() || p["botId"] == bot, "別の担当は指定できません");
                p["botId"] = bot;
            }
            flag if (flag=="--chat" || !flag.starts_with('-')) && matches!(method, "bots.chats.open" | "bots.chats.close") => {
                let id = if flag=="--chat" {iter.next().context("--chat に会話 ID が必要です")?}else{key};
                ensure!(!id.starts_with('-')&&!id.trim().is_empty(), "会話 ID を指定してください");
                ids.push(if method == "bots.chats.close" { json!(id) } else { arguments::chat(db,id)? });
            }
            _ => bail!("オプションを確認してください　{key}"),
        }
    }
    match method {
        "bots.chats" => p["excludeWorkers"] = json!(true),
        "bots.chats.open" => {
            ensure!(ids.len() == 1, "--chat で会話を1つ選んでください");
            p["chatId"] = ids.remove(0);
        }
        "bots.chats.close" => {
            ensure!((1..=100).contains(&ids.len()), "--chat で会話を1〜100件選んでください");
            p["chatIds"] = json!(ids);
            p["reportRefused"] = json!(true);
        }
        _ => ensure!(p["botId"].is_string(), "--bot でボットを選んでください"),
    }
    let mut result = call_owner(db, method, p)?;
    if method == "bots.chat.reset" {
        result["notice"] = json!("以前のホームはチャット履歴に残ります。");
    }
    if method == "bots.chats.close" && result["chats"].as_array().is_some_and(|a| a.iter().any(|r| r["status"] == "refused")) {
        println!("{result}");
        std::process::exit(1);
    }
    Ok(result)
}

fn tools_command(db:&Store,args:&[String],claim:Option<&str>)->Result<V>{
    let mut iter=args.iter().peekable();
    let operation=if iter.peek().is_some_and(|v|!v.starts_with('-')){iter.next().unwrap().as_str()}else{"list"};
    ensure!(matches!(operation,"list"|"add"|"rm"|"connect"),"bot tools [add|rm|connect] を指定してください");
    let mut p=json!({});
    let mut machine=false;
    let mut positional=None;
    while let Some(word)=iter.next(){
        match word.as_str(){
            "--json"=>machine=true,
            "--bot" | "--name" | "--source"=>{
                let key=match word.as_str(){"--bot"=>"botId","--name"=>"name",_=>"source"};
                ensure!(p[key].is_null() && (key=="botId" || key=="name" && operation!="list" || key=="source" && operation=="add"),
                    "ツールのオプションを確認してください");
                let arg=iter.next().context("オプションの値を指定してください")?;
                p[key]=if key=="botId" {resolve_bot(db,arg)?} else {json!(arg)};
            }
            _ if !word.starts_with('-') && positional.is_none() && operation!="list"=>positional=Some(word),
            _=>bail!("ツールの指定を確認してください"),
        }
    }
    if let Some(value)=positional{
        let field=if operation=="add"{"source"}else{"name"};
        ensure!(p[field].is_null(),"同じ項目が重複しています");
        p[field]=json!(value);
    }
    if let Some(token)=claim {
        let chat=caller(db,token)?;
        ensure!(p["botId"].is_null() || p["botId"]==chat["bot"],"他のボットを指定できません");
        p["botId"]=chat["bot"].clone();
    }
    ensure!(p["botId"].is_string(),"--bot でボットを選択してください");
    let call=|method:&str,params:V|call_local(db,method,params,claim);
    if operation=="add"{
        ensure!(p["source"].is_string(),"URL またはコマンドを指定してください");
        let added=call("bots.tools.add",p)?;
        if machine{return Ok(added)}
        println!("追加しました　{}",added["tool"].s("name"));
        if added["tool"].yes("remote"){println!("リモート接続の認証と設定はボットの「ツール」で確認してください。");}
        return Ok(V::Null);
    }
    if operation=="connect" {
        let name=p.field("name",200)?;
        ensure!(claim.is_none(),"接続の認証は所有者が操作してください");
        let list=call("bots.tools.list",p.clone())?;
        if list["own"].as_array().is_some_and(|rows|rows.iter().any(|row|row["name"]==name && row.yes("codexLogin"))) {
            use std::io::IsTerminal;
            ensure!(!machine && io::stdout().is_terminal(),"サインインには所有者の対話端末を使ってください");
            p["revision"]=list["revision"].clone();
            p["_probeClient"]=json!(uid());
            p["login"]=json!(true);
            let attempt=call("bots.tools.connect",p.clone())?;
            println!("この実行先のブラウザで認可ページを開いてください。\n{}",attempt.s("authorizationUrl"));
            p["attemptId"]=attempt["attemptId"].clone();
            for _ in 0..300 {
                thread::sleep(Duration::from_secs(2));
                let answer=call("bots.tools.loginStatus",p.clone())?;
                if answer["status"]=="done" {println!("接続しました");return Ok(V::Null);}
                ensure!(answer["status"]=="pending","認証を確認できませんでした");
            }
            bail!("サインインの時間を超えました");
        }
        return call("bots.tools.connect",p);
    }
    let mut list=call("bots.tools.list",p.clone())?;
    if operation=="rm" {
        let name=p.field("name",200)?.to_owned();
        let contains=|key:&str|list[key].as_array().is_some_and(|rows|rows.iter().any(|row|row["name"]==name));
        if !contains("own") {
            if contains("inherited"){bail!("not_found: 継承した接続は元の設定で変更してください");}
            bail!("not_found: bot tools で接続の一覧を確認してください");
        }
        p["revision"]=list["revision"].clone();
        return call("bots.tools.remove",p);
    }
    p["revision"]=list["revision"].clone();
    let checked=call("bots.tools.problems",p)?;
    ensure!(checked["revision"]==list["revision"],"確認中に接続が変更されました");
    list["problems"]=checked["problems"].clone();
    if machine{return Ok(list)}
    for (key,label) in [("own","専用"),("inherited","継承")] {
        for row in list[key].as_array().into_iter().flatten() {
            println!("{}　{}　{}　{}", label,row.s("name"),row.s("detail"),list["problems"][row.s("name")].s("detail"));
        }
    }
    if list["hostMcpServers"]==false {println!("共通 MCP はオフです");}
    Ok(V::Null)
}
