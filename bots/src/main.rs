//! Native host for the Bots mod. One hc terminal owns a chat and its live provider.
use anyhow::{Context, Result, anyhow, bail, ensure};
use rusqlite::{Connection, Params, types::ValueRef};
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
// Bind a JSON string as plain SQL text, without JSON quotes.
fn bind(v: V) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    match v {
        V::Null => Sql::Null,
        V::Bool(b) => Sql::Integer(b as i64),
        V::Number(n) => n
            .as_i64()
            .map(Sql::Integer)
            .unwrap_or_else(|| Sql::Real(n.as_f64().unwrap())),
        V::String(s) => Sql::Text(s),
        other => Sql::Text(other.to_string()),
    }
}
macro_rules! params { ($($arg:expr),+ $(,)?)=>{rusqlite::params_from_iter([$(bind(json!($arg))),+])}; }
mod agents;
mod archive;
mod arguments;
mod asked;
mod catalog;
mod chats;
mod checkpoint;
mod cleanup;
mod clipboard;
mod connectors;
mod context;
mod coordinator;
mod dock;
mod features;
mod files;
mod github;
mod group;
mod guides;
mod homes;
mod items;
mod jobs;
mod lan;
mod layout;
mod lifecycle;
mod limit;
mod local;
mod look;
mod mail;
mod mcp;
mod memory;
mod memory_files;
mod memorylog;
mod mentions;
mod models;
mod package;
mod peer;
mod places_cli;
mod place_navigation;
mod session_cli;
mod session_search;
mod platform;
mod profile_cli;
mod operations_cli;
mod proposals;
mod prompts;
mod projects;
mod provider;
mod queries;
mod queue;
mod response;
mod restart;
mod rooms;
mod rpc;
mod runs;
mod runtime;
mod schedule;
mod servers;
mod setup;
mod sharing;
mod sidebar;
mod silence;
mod store;
mod task_text;
#[cfg(test)]
mod tests;
mod tidy;
mod turns;
mod visuals;
#[cfg_attr(windows, path = "wakeup_windows.rs")]
mod wakeup;
mod work;
mod work_intro;
mod worker_cli;
mod workers;
mod workspace;
use platform::Resolved;
use store::*;

const BASE: &str = env!("CARGO_MANIFEST_DIR");
fn assets(templates: bool) -> PathBuf {
    // A staged runtime keeps its images and templates next to the executable.
    // Cargo builds use the checkout, including the offline test suite.
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
        && dir.join("mod.json").is_file()
    {
        return if templates {
            dir.join("templates")
        } else {
            dir.to_owned()
        };
    }
    Path::new(BASE).join(if templates {
        "bots/templates"
    } else {
        "mods/bots"
    })
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn uid() -> String {
    Uuid::new_v4().simple().to_string()
}
trait Field {
    fn s(&self, key: &str) -> &str;
    fn n(&self, key: &str) -> i64;
    fn yes(&self, key: &str) -> bool;
    fn field(&self, key: &str, max: usize) -> Result<&str>;
}
impl Field for V {
    fn s(&self, k: &str) -> &str {
        self[k].as_str().unwrap_or("")
    }
    fn n(&self, k: &str) -> i64 {
        self[k].as_i64().unwrap_or(0)
    }
    fn yes(&self, k: &str) -> bool {
        self[k] == true || self[k] == 1
    }
    fn field(&self, k: &str, max: usize) -> Result<&str> {
        text(self.s(k), max)
    }
}
fn text(s: &str, max: usize) -> Result<&str> {
    ensure!(
        !s.trim().is_empty() && s.len() <= max && !s.contains('\0'),
        "入力を確認してください（1～{max} バイト）。"
    );
    Ok(s)
}
fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn atomic(path: &Path, s: &str) -> Result<()> {
    let tmp = path.with_file_name(format!(".{}", uid()));
    fs::write(&tmp, s)?;
    fs::rename(tmp, path)?;
    Ok(())
}
// In WSL a previous live chat can outlast an atomic cargo rebuild.
fn executable() -> Result<PathBuf> {
    let path = env::current_exe()?;
    if path.is_file() {
        return Ok(path);
    }
    let path = PathBuf::from(
        path.to_str()
            .and_then(|s| s.strip_suffix(" (deleted)"))
            .context("実行ファイルの場所を確認してください")?,
    );
    ensure!(
        path.is_file(),
        "実行ファイルが変更されました。端末を再起動してください"
    );
    Ok(path)
}
fn run() -> Result<V> {
    // On Windows files inherit the user's profile ACL.
    #[cfg(unix)]
    unsafe {
        libc::umask(0o077);
    }
    let args = env::args().collect::<Vec<_>>();
    let op = args.get(1).context("操作名が必要です")?.as_str();
    if matches!(op,"search"|"bots.chats.search"|"bot") || session_cli::method(op) || place_navigation::method(op) {
        ensure!(env::var_os(arguments::SESSION_ENV).is_none() || env::var(arguments::SESSION_ENV).is_ok(),"会話を確認してください");
    }
    if env::var(arguments::SESSION_ENV).is_ok_and(|token|token.starts_with("look:")){
        ensure!(op=="look-suggest-mcp" || op=="bot" && args.get(2).is_some_and(|v|v=="suggest"),"見回り中は候補の提案だけができます");
    }
    if env::var(arguments::SESSION_ENV).is_ok_and(|token|token.starts_with("github-reply:")) {
        ensure!(op=="bot" && args.get(2).is_some_and(|arg|arg=="reply")
            || op=="connector.reply" && args.len()==3 && args[2]!="--request"
            || matches!(op,"--version"|"-V"),
            "GitHub からの依頼ではこのターンの返信下書きだけを保存できます");
    }
    #[cfg(windows)]
    if op == "read-agent" {
        return platform::read_agent(&args[2..]);
    }
    if matches!(op, "--version" | "-V") {
        println!("Herdr Pod {}", env!("CARGO_PKG_VERSION"));
        return Ok(V::Null);
    }
    if op == "skills" && matches!(args.get(2).map(String::as_str), Some("list" | "get" | "show" | "installed" | "install" | "update")) {
        return guides::run(&args[2..]);
    }
    #[cfg(target_os = "linux")]
    if op == "windows-connect" {
        return servers::connect_windows(&args);
    }
    #[cfg(windows)]
    if op == "pick-project-folders" {
        ensure!(env::var_os(arguments::SESSION_ENV).is_none() && args.len() == 2,
            "端末の所有者が操作してください");
        return Ok(json!({"paths":projects::folder_picker::pick()?}));
    }
    if op == "clipboard-paste" {
        return clipboard::run(&args[2..]);
    }
    if op == "config" {
        layout::config()?;
        return Ok(V::Null);
    }
    if op == "layout" {
        return layout::with_bots(serde_json::from_reader(io::stdin())?);
    }
    if op == "bot" && args.get(2).is_some_and(|s| s == "import")
        && args.get(3).is_some_and(|s| s == "read")
    {
        return profile_cli::read_command(&args[4..]);
    }
    if op == "act" {
        let path = Path::new(args.get(2).context("受付先がありません")?);
        let body = args.get(3).context("JSON が必要です")?;
        if body == "-" {
            use std::io::Read;
            let mut json = String::new();
            io::stdin().take(32003).read_to_string(&mut json)?;
            return turns::submit(path, json.trim_end());
        }
        return turns::submit(path, body);
    }
    let root = if matches!(op, "serve" | "timer" | "coordinate") {
        PathBuf::from(args.get(2).context("保存先がありません")?)
    } else {
        match env::var_os("HERDR_BOTS_HOME") {
            Some(path) => PathBuf::from(path),
            None => platform::home()?.join(".herdr-bots"),
        }
    };
    let db = Store::open(&root)?;
    if op=="look-suggest-mcp" {
        let token=env::var(arguments::SESSION_ENV)?;
        ensure!(token.starts_with("look:"),"見回りの実行元を確認してください");
        return look::cli::serve(&db,&token);
    }
    if op=="search" && session_cli::is_command(&args[2..]) {
        return session_cli::run(&db,&args[2..],env::var(arguments::SESSION_ENV).ok().as_deref());
    }
    ensure!(!session_cli::changes(op),"検索の有効化と消去は Mods 設定で行ってください");
    if matches!(op, "repo" | "worktree" | "workspace") {
        return places_cli::run(&db, &args[1..], env::var(arguments::SESSION_ENV).ok().as_deref());
    }
    if op=="automations"{return jobs::cli::run(&db,&args[2..],env::var(arguments::SESSION_ENV).ok().as_deref())}
    if op == "bot" {
        return profile_cli::run(&db, &args[2..], env::var(arguments::SESSION_ENV).ok().as_deref());
    }
    let command = if op == "orchestration" { &args[2..] } else { &args[1..] };
    if op == "orchestration" || matches!(op,"worker-start"|"heartbeat"|"worker-done") {
        ensure!(env::var_os(arguments::SESSION_ENV).is_none() || env::var(arguments::SESSION_ENV).is_ok(),"会話を確認してください");
    }
    if let Some(name @ ("worker-start" | "heartbeat" | "worker-done" | "send" | "reply" | "ask" | "inbox" | "check")) = command.first().map(String::as_str)
        && (!matches!(name,"send"|"reply"|"ask"|"inbox"|"check") || op == "orchestration") {
        let receipt = worker_cli::run(&db,name,&command[1..],env::var(arguments::SESSION_ENV).ok().as_deref())?;
        if name == "worker-start" && !matches!(receipt["state"].as_str(),Some("ready"|"approval_required"|"sending")) {
            println!("{receipt}");
            std::process::exit(1);
        }
        return Ok(receipt);
    }
    if op=="orchestration" {
        let out=operations_cli::run(&db,&args[2..],env::var(arguments::SESSION_ENV).ok().as_deref())?;
        if operations_cli::failed(&args[2],&out) {
            println!("{out}");
            std::process::exit(1);
        }
        return Ok(out);
    }
    if op == "machine-id" {
        return Ok(json!({"environment":servers::identity(&db)?,"root":db.root,"sessionSearch":true,"checkedChat":true,"groupUploads":true,"chatUploads":1,"checkedNotes":true,"checkedSchedules":true,"checkedConnectors":true,"offerRuntime":rpc::active_offer_runtime(&db),"offerProtocol":1,"switchProtocol":1,"interactionProtocol":1}));
    }
    if matches!(op, "machine-link" | "machine-request" | "runtime" | "runtime-listen") {
        ensure!(env::var_os(arguments::SESSION_ENV).is_none(), "端末の所有者が操作してください");
    }
    if op == "machine-link" {
        return rpc::machines::link(&db);
    }
    if op == "machine-request" {
        return rpc::machines::receive(&db);
    }
    if op == "runtime" {
        return rpc::start(&db);
    }
    if op == "runtime-listen" {
        rpc::listen(db, args.get(2).is_some_and(|arg| arg == "--hc-exec"))?;
        return Ok(V::Null);
    }
    if op == "serve" {
        turns::serve(
            &db,
            args.get(3).context("chat")?,
            args.get(4).context("token")?,
        )?;
        return Ok(V::Null);
    }
    if op == "coordinate" {
        coordinator::serve(&db, args.get(3).context("token")?)?;
        return Ok(V::Null);
    }
    if op == "timer" {
        schedule::timer(&db, args.get(3).context("token")?)?;
        return Ok(V::Null);
    }
    if op == "request.path" {
        let id = uid();
        return Ok(json!({"id":id,"path":db.root.join(format!("request-{id}.json"))}));
    }
    let mut p: V = match args.get(2).map(String::as_str) {
        Some("--request") => {
            let id = args.get(3).context("引数がありません")?;
            ensure!(
                id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
                "受付番号が不正です"
            );
            let path = db.root.join(format!("request-{id}.json"));
            let file = platform::read_regular(&path, true)?;
            let result = serde_json::from_reader(std::io::Read::take(file, 8 * 1024 * 1024 + 1));
            fs::remove_file(path)?;
            result?
        }
        None => json!({}),
        Some("-") => serde_json::from_reader(io::stdin())?,
        Some(s) => serde_json::from_str(s)?,
    };
    if matches!(op,"automation.create"|"automation.update") {
        let offset = if args.get(2).is_some_and(|v| v == "--request") {4} else {3};
        if let Some(flags) = args.get(offset..) {
            jobs::precheck_flags(op, &mut p, flags)?;
        }
    }
    if args.get(3).is_some_and(|v| v == "--stream") {
        let p = owner_params(&db, op, p)?;
        ensure!(
            matches!(
                op,
                "orchestration.workerApprovalsSubscribe" | "orchestration.workerDockSubscribe"
            ),
            "購読する操作を指定してください"
        );
        return queries::stream(&db, op, p);
    }
    ensure!(!offers::restricted(op) && !matches!(op,"bots.offer.answer"|"offer.answer"),"提案にはアプリから本人が回答してください");
    let claim = env::var(arguments::SESSION_ENV).ok();
    if let Some(params)=p.as_object_mut(){
        params.remove("_probeClient");
        params.remove("_probeActor");
    }
    call_local(&db, op, p, claim.as_deref())
}

// Bind a validated conversation to its own Bot before resolving owner-side
// aliases. Neither the request body nor a list of Bot IDs can change the actor.
fn bind_chat_actor(db: &Store, actor: &V, p: &mut V) -> Result<()> {
    ensure!(p.is_null() || p.is_object(), "引数を確認してください");
    ensure!((p["callerSessionId"].is_null() || arguments::chat(db,p.s("callerSessionId"))? == actor["id"])
        && (p["viewerChat"].is_null() || p["viewerChat"] == actor["id"])
        && (p["botId"].is_null() || p["botId"] == actor["bot"])
        && (p["bot"].is_null() || p["bot"] == actor["bot"])
        && ["botIds","sidebarBotIds"].iter().all(|k|
            p[*k].is_null() || p[*k].as_array().is_some_and(|ids|ids.iter().all(|id|id == &actor["bot"]))),
        "別のボットの会話は操作できません");
    p["callerSessionId"] = actor["id"].clone();
    p["viewerChat"] = actor["id"].clone();
    p["bot"] = actor["bot"].clone();
    Ok(())
}

fn check_background(db:&Store,op:&str,id:&str)->Result<()>{
    let raw=id.strip_prefix("orca_session_id:").or_else(||id.strip_prefix("chat:")).unwrap_or(id);
    let rows=db.rows("SELECT m.purpose FROM messages m JOIN chats c ON c.id=m.chat
        WHERE (c.id=?1 OR c.address=?1 OR c.session=?1) AND m.delivery='running' AND m.purpose IN ('look','tidy')
        UNION SELECT 'look' FROM look_runs WHERE session=?1
        UNION SELECT 'look' FROM look_past WHERE session=?1",[raw])?;
    for row in rows{
        ensure!(row["purpose"]=="look" && matches!(op,"bots.suggest"|"bots.tools.list"|"bots.tools.context"|"bots.skillProjects.scan"
            |"orchestration.check"|"orchestration.runList"|"orchestration.runShow"|"orchestration.runCurrent"|"orchestration.taskList"
            |"orchestration.workerList"|"orchestration.workerShow"|"orchestration.dispatchShow"|"orchestration.brief"
            |"orchestration.gateList"|"orchestration.callerShow"|"orchestration.sessionAddress"|"orchestration.partyLocation"),
            "見回り・記憶整理中の会話ではこの操作はできません");
    }
    Ok(())
}

fn call_local(db: &Store, op: &str, mut p: V, claim: Option<&str>) -> Result<V> {
    if session_cli::method(op) {return session_cli::invoke(db,op,&p,claim);}
    if place_navigation::method(op) {return place_navigation::owner(db,op,&p,claim);}
    if matches!(op, "orchestration.send" | "orchestration.ask" | "local.mail") {
        ensure!(p["_mailActor"].is_null() && p["_mentionMessage"].is_null(),
            "会話の認証情報は指定できません");
    }
    // A live caller can go straight to the session method. Check the supplied
    // session as well as the authenticated one before any routing or rewriting.
    if let Some(id)=p["callerSessionId"].as_str(){check_background(db,op,id)?;}
    if let Some(id)=p["orchestrationCompatibilityEvidence"]["agentSessionId"].as_str(){check_background(db,op,id)?;}
    if claim.is_some(){
        ensure!(!look::owner_action(op) && !matches!(op,"local.suggest"|"bots.suggest"),
            "見回りの操作は本人または見回り専用の実行元に限ります");
    }
    if restart::method(op) || prompts::method(op) || matches!(op,"approval.answer"|"chat.setInteractionMode"|"chat.configure"|"chat.stageAgent"|"bots.sendRunAgain"|"local.again") {
        ensure!(claim.is_none(),"この操作は所有者が行ってください");
        offers::owner_fields(&p)?;
    }
    if op=="bots.groups.list" {
        ensure!(p["teammate"].is_null() && p["shared"].is_null(),"グループを閲覧する権限がありません");
    }
    if let Some(routes)=p.get("expectedOfferRoutes") {
        ensure!(claim.is_none() && offers::restricted(op),"提案の確認は本人が操作してください");
        offers::owner(&p)?;
        let selected=proposals::verify_routes(db,routes)?;
        rpc::machines::check_offer_peers(&selected,None)?;
        proposals::verify_routes(db,routes)?;
        p.as_object_mut().unwrap().remove("expectedOfferRoutes");
    }
    if op=="snapshot" {
        ensure!(claim.is_none(),"会話全体の表示は本人だけが行えます");
    }
    if matches!(op,"bots.create"|"bot.save") && !p["fromOffer"].is_null(){
        offers::creation_owner(&p)?;
    }
    if matches!(op,"bots.createOffer"|"offer.create"){return proposals::publish(db,&p,claim);}
    if offers::restricted(op) || matches!(op,"bots.offer.answer"|"offer.answer") {
        ensure!(claim.is_none(),"提案への回答は本人だけが行えます");
        offers::owner(&p)?;
    }
    if claim.is_some(){
        ensure!(!matches!(op,"bots.create") && !(op=="bot.save" && (p["bot"].is_null() || !p["fromOffer"].is_null())),
            "ボットの作成は本人が行います。--offer で提案してください");
    }
    if matches!(op,"bots.connectors"|"bots.connector.offer"|"connector.reply") {
        return connectors::conversation(db,op,&p,claim.context("ボット本人の会話から操作してください")?);
    }
    if connectors::protected(op) {
        ensure!(claim.is_none(), "連携の設定と投稿は所有者が操作してください");
        connectors::owner(db,&p)?;
    }
    if claim.is_none() && op=="bots.tools.setHostMcpServers" && p["callerSessionId"].is_string(){
        // This transport is the local owner. A supplied selector must still
        // match the explicit Bot and an open, non-maintenance conversation.
        let id=arguments::chat(db,p.s("callerSessionId"))?;
        let c=db.chat(id.as_str().context("会話を確認してください")?)?;
        ensure!(!c.yes("closed") && c["bot"]==p["botId"] && p["_probeActor"].is_null(),
            "対象のボットと会話を確認してください");
        check_background(db,op,c.s("id"))?;
        p.as_object_mut().unwrap().remove("callerSessionId");
    }
    if let Some(token) = claim {
        ensure!(op!="skill.link","スキルの変更は所有者が操作してください");
        if let Some((id,_))=token.split_once('.') {check_background(db,op,id)?;}
        if matches!(op,"bot.save"|"bot.controls"|"bots.create"|"bots.update") {
            for input in [&p,&p["updates"],&p["config"]] {
                ensure!(["host_mcp","hostMcpServers","tools","skillProjects","manageSkills"].iter()
                    .all(|field|input.get(*field).is_none()),"接続先とスキルの権限は所有者が設定してください");
            }
        }
        ensure!(!matches!(op,"local.tools"|"tools.check"|"tools.cancel"|"bots.tools.setHostMcpServers"|"bots.tools.connect"|"bots.tools.loginStatus"|"bots.tools.cancelLogin"|
            "bots.tools.signIn.start"|"bots.tools.signIn.finish"|"bots.tools.signIn.cancel"|"bots.tools.finishSignIn"),
            "接続の許可と認証は所有者が操作してください");
        if op.starts_with("bots.tools.") || matches!(op,"profile"|"bots.skillProjects.scan") {
            bind_chat_actor(db, &profile_cli::caller(db,token)?, &mut p)?;
            if op=="profile" { p["toolSummary"]=json!(true); }
            else {p["_probeActor"]=json!(hash(token));}
        }
        ensure!(op!="profile" || !p.yes("requesterRoutes"),"依頼者は所有者の設定から確認してください");
        ensure!(!matches!(op,"bots.offer.answer"|"offer.answer"|"bots.github.users"|"bots.github.link") && !op.starts_with("servers.") && !op.starts_with("peer.") && !op.starts_with("lan."),
            "接続先、別の実行先と LAN の操作は所有者が行ってください");
        // worker_cli authenticates the live caller. peer::messages checks the
        // current owner's explicit selection before probing and again on commit.
        ensure!(!matches!(op,"orchestration.send"|"orchestration.ask"|"local.mail")
            || p["onClient"].is_null() && p["on"].is_null()
            || op=="orchestration.send" && (p["on"].is_null() != p["onClient"].is_null())
                && matches!(p.s("type"),"question"|"handoff")
                && p.s("to").starts_with("bot:") && p["chat"].is_null(),
            "別の実行先への送信は所有者が操作してください");
        if matches!(op,"orchestration.reply"|"local.reply"|"bots.request.outcome"|"orchestration.inbox"|"local.check"){
            ensure!(op!="local.check","受信には orchestration check を使ってください");
            let chat=token.split_once('.').context("会話を確認してください")?.0;
            let actor=db.chat(chat)?;
            ensure!(arguments::session_claim(&actor).as_deref()==Some(token) && actor.n("pid")>0 && runtime::terminal(&actor)? &&
                ["from","chat","callerSessionId","viewerChat"].iter().all(|key|p[*key].is_null() || arguments::chat(db,p.s(key)).ok().as_ref()==Some(&actor["id"])),
                "実行中の会話だけで操作してください");
            ensure!(p.is_object(),"会話を確認してください");
            p["chat"]=actor["id"].clone();
            if op=="orchestration.inbox" && p["terminal"].is_null() {p["terminal"]=actor["id"].clone();}
            if op.ends_with("reply"){
                p["_noPeerReply"]=json!(true);
                p["_mailActor"]=json!(hash(actor.s("token")));
            }
        }
        worker_cli::authorize(db,op,&mut p,token)?;
        ensure!(op!="local.items" && !op.starts_with("bots.items.owner."),"仕事の所有者が操作してください");
        if op.starts_with("bots.items.") {
            let id=token.split_once('.').context("会話を確認してください")?.0;
            let actor=db.chat(id)?;
            ensure!(arguments::session_claim(&actor).as_deref()==Some(token) && actor.n("pid")>0 && runtime::terminal(&actor)?,
                "実行中の会話から操作してください");
            db.ready(&actor)?;
            ensure!(p.is_null()||p.is_object(),"引数を確認してください");
            ensure!(p["callerSessionId"].is_null()||arguments::chat(db,p.s("callerSessionId"))?==actor["id"],"別の会話からは操作できません");
            ensure!(p["viewerChat"].is_null()||p["viewerChat"]==actor["id"],"別の会話からは操作できません");
            ensure!(p["bot"].is_null() && (p["revision"].is_null() || p["expectedVersion"]==p["revision"]),"担当と版を確認してください");
            if op.ends_with(".reassign") {ensure!(p["to"].is_string() && p["assignee"].is_null(),"引き継ぎ先を指定してください");}
            if actor["kind"]=="worker" {ensure!(matches!(op,"bots.items.list"|"bots.items.show"),"Worker は担当の仕事だけを閲覧できます");}
            p["callerSessionId"]=actor["id"].clone();
        }
        // The owner composer, its tabs and read receipts have no agent
        // equivalent. This includes both aliases and the underlying writes.
        ensure!(!op.starts_with("room.") && (!op.starts_with("bots.groups.") || op=="bots.groups.list")
            && !(matches!(op,"local.rename"|"order") && (p["room"].is_string() || p["kind"]=="room")), "グループの操作は所有者が行ってください");
        ensure!(!op.starts_with("chat.") && !matches!(op,
            "sidebar.saveView" | "bots.session.start" | "local.session" | "bots.chats.seen" |
            "room.post" | "bots.groups.send" | "room.thread" | "bots.groups.newThread" |
            "message.retry" | "focus.claim"), "会話の送信と表示の変更は所有者が操作してください");
        if matches!(op,"bots.list"|"bots.chats"|"bots.chats.own"|"bots.chats.open"|"bots.chats.search"|"bots.chatTree"|"search"|"bots.chat.reset") {
            bind_chat_actor(db, &profile_cli::caller(db,token)?, &mut p)?;
        }
        ensure!(!matches!(op,"local.again"|"bots.sendRunAgain"|"event.emit"),"自動実行の再送とイベントは所有者が操作してください");
        ensure!(!op.starts_with("job."),"自動化の操作は automation から行ってください");
        if op.starts_with("automation.") {
            let id=token.split_once('.').context("会話を確認してください")?.0;
            let caller=db.chat(id)?;
            ensure!(arguments::session_claim(&caller).as_deref()==Some(token) && caller.n("pid")>0 && runtime::terminal(&caller)?,
                "本人の会話から操作してください");
            ensure!(p.is_null() || p.is_object(),"引数を確認してください");
            ensure!(p["callerSessionId"].is_null() || arguments::chat(db,p.s("callerSessionId"))?==caller["id"],"別の会話からは操作できません");
            ensure!(p.get("precheck").is_none() && p["updates"].get("precheck").is_none(),"事前チェックは本人が設定してください");
            jobs::cli::authorize(db,op,&mut p,&caller)?;
            p["callerSessionId"]=json!(format!("orca_session_id:{id}"));
        }
        ensure!(!matches!(op, "note.save" | "note.read" | "memory.draft" | "memory.edit" | "memory.undo"
            | "history" | "bots.memory.edit" | "bots.memory.history" | "bots.memory.undo"
            | "suggestion.accept" | "suggestion.dismiss" | "tidy.undo" | "bots.tidyUp.undo" | "bots.tidyUp.now" | "local.tidy"),
            "記憶の操作は本人が設定から行ってください");
        if matches!(op, "bots.work.list" | "bots.work.forget" | "bots.asks" | "local.policy" | "bots.lookAround.set") {
            let caller = profile_cli::caller(db, token)?;
            ensure!(
                (p["callerSessionId"].is_null() || arguments::chat(db,p.s("callerSessionId"))? == caller["id"])
                && (p["chat"].is_null() || p["chat"] == caller["id"])
                && (p["bot"].is_null() || p["bot"] == caller["bot"])
                && (p["botId"].is_null() || p["botId"] == caller["bot"]),
                "別の会話の仕事は操作できません"
            );
            ensure!(p.is_null() || p.is_object(), "引数を確認してください");
            if op == "bots.asks" {
                ensure!(p["botToken"].is_null() || p["botToken"] == caller["token"], "本人の会話で照会してください");
                p["botToken"] = caller["token"].clone();
                p["bot"] = caller["bot"].clone();
            }
            p["callerSessionId"] = json!(format!("orca_session_id:{}", caller.s("id")));
        }
        if matches!(op, "bots.import.plan" | "bots.import.done" | "bots.memory.forget") {
            let chat = profile_cli::caller(db, token)?;
            ensure!(arguments::chat(db, p.s("callerSessionId"))? == chat["id"]
                && (p["botId"].is_null() || p["botId"] == chat["bot"])
                && (p["bot"].is_null() || p["bot"] == chat["bot"]),
                "本人の会話とボットを指定してください");
            if op == "bots.memory.forget" {
                return profile_cli::forget_in_turn(token, db, Some(&chat["bot"]), p.field("fact", 6000)?);
            }
            rooms::verify_origin(db,&p)?;
            let kind = op.trim_start_matches("bots.import.");
            return profile_cli::publish(db, token, kind, &p[kind]);
        }
        ensure!(!matches!(op, "memory.forget" | "local.avatar" | "machine.call" | "machine.callChecked" | "local.forget"
            | "bots.kickoff.retry" | "local.kickoff" | "local.home" | "bots.chat.open" | "local.plan" | "local.done" | "bots.create" | "bots.update" | "bots.delete" | "bots.avatar.upload"
            | "bot.save" | "bot.controls" | "bot.toggle" | "mods.workDefaults" | "mods.workIntro" | "mods.follow" | "mods.permissionDefaults" | "mods.setEnabled"),
            "ボットの設定は本人が変更してください");
    }
    if claim.is_some() {
        ensure!(!op.starts_with("project.") && !matches!(op,"bots.takeOver"|"chat.take"|"host.tools")
            && !(matches!(op,"bot.controls"|"bots.update") && ["projectId","projectSecretGrants"].iter().any(|k| p["updates"].get(*k).is_some())),
            "プロジェクトの管理は本人が操作してください");
    }
    ensure!(!matches!(op,"local.adopt"|"bots.chats.adoptContinuedHome"
        | "bots.chats.close" | "local.reset") || claim.is_none(),
        "会話の管理は本人が操作してください");
    if let Some(params) = p.as_object_mut() {
        params.remove("_groupWriteScope");
    }
    if arguments::session_method(op).is_some() && claim.is_some() {
        ensure!(
            p.is_object() || p.is_null(),
            "引数には JSON オブジェクトを指定してください"
        );
        let p = arguments::local(db, op, p, claim)?;
        let result = db.call(op, &p)?;
        return response::present(db, op, &p, result);
    }
    if let Some((chat, _)) = claim.and_then(|s| s.split_once('.'))
        && matches!(op, "orchestration.workerStart" | "bots.items.set")
    {
        // Use only the live actor authenticated above. Bind before waiting for readiness.
        let opener = if op == "orchestration.workerStart" {
            p["_delegationMessage"].as_i64()
        } else {
            db.rows("SELECT id FROM messages WHERE chat=? AND delivery='running' LIMIT 2", [chat])
                .ok().filter(|rows| rows.len()==1).map(|rows| rows[0].n("id"))
        };
        let mut out = call_owner(db, op, p.clone())?;
        if let Some(mid) = opener {
            work_intro::tip(db, chat, mid, op, &p, &mut out);
        }
        return Ok(out);
    }
    call_owner(db, op, p)
}

// Both transports must apply the same argument checks, mutations and reply shaping.
fn owner_params(db: &Store, op: &str, p: V) -> Result<V> {
    if look::owner_action(op){offers::owner(&p)?;}
    if matches!(op,"bots.suggest"|"local.suggest"|"bots.lookAround.set"|"local.policy"){
        rooms::verify_origin(db,&p)?;
        ensure!(["shared","shareViewer","teammate","teammateId","plugin","phone","pairedDeviceId","botToken","localCaller"]
            .iter().all(|k|p[*k].is_null()),"本人のコンピューターで操作してください");
    }
    if op=="bots.groups.list" {
        ensure!(p["teammate"].is_null() && p["shared"].is_null(),"グループを閲覧する権限がありません");
    }
    if op.starts_with("room.") || op.starts_with("bots.groups.") && op!="bots.groups.list" {
        ensure!(["callerSessionId","botToken","teammate","shared","localCaller"].iter().all(|key|p[*key].is_null()),
            "グループの操作は所有者が行ってください");
    }
    if let Some(id)=p["callerSessionId"].as_str(){
        check_background(db,op,id)?;
        ensure!(op!="skill.link","スキルの変更は所有者が操作してください");
    }
    ensure!(
        p.is_object() || p.is_null(),
        "引数には JSON オブジェクトを指定してください"
    );
    if op.starts_with("bots.memory.") {
        ensure!(
            p["bot"].is_string() || p["botId"].is_string()
                || op == "bots.memory.forget" && p["callerSessionId"].is_string(),
            "記憶を操作するボットを指定してください"
        );
    }
    let method = if op == "local.policy" { "bots.lookAround.set" } else { op };
    arguments::owner(db, method, p)
}

fn call_owner(db: &Store, op: &str, p: V) -> Result<V> {
    if session_cli::method(op) {return session_cli::invoke(db,op,&p,None);}
    if place_navigation::method(op) {return place_navigation::owner(db,op,&p,None);}
    if op == "chat.useForkRun" {
        let chat = p.field("chat", 128)?;
        let args = json!({"id":p.field("id", 20)?,"from":format!("orca_session_id:{chat}"),
            "forkSource":p.field("source", 128)?,"expectedEnvironment":p["expectedEnvironment"],
            "expectedRoot":p["expectedRoot"]});
        let method = "orchestration.runUse";
        let args = owner_params(db, method, args)?;
        rooms::verify_fork_run(db, &args)?;
        let result = db.call(method, &args)?;
        return response::present(db, method, &args, result);
    }
    if let Some(result) = peer::remote_operation(db, op, &p) {
        return result;
    }
    let p = owner_params(db, op, p)?;
    // The owner CLI and Windows machine-request have no listener of their own.
    // The saved result may still be from a prior launch while a writer is busy.
    if op == "agentSession.restartLaunchSettled" && db.group_delivery.is_none() {
        return rpc::machines::query_launch(db, p);
    }
    let result = db.call(op, &p)?;
    response::present(db, op, &p, result)
}
fn main() {
    match run() {
        Ok(v) => {
            if !v.is_null() {
                println!("{v}")
            }
        }
        Err(e) => {
            println!("{}", json!({"error":format!("{e:#}")}));
            std::process::exit(1)
        }
    }
}
