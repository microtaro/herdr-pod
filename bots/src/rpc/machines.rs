//! Only desktop connections may use hc to reach another configured machine.
//! Keep payloads off argv and both runtime credentials on their own machine.
use super::*;
mod bridge;
pub(super) use bridge::accept;
pub(crate) use bridge::link;

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug)]
pub(super) struct GroupReplyLost(anyhow::Error);

impl std::fmt::Display for GroupReplyLost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#}", self.0)
    }
}

impl std::error::Error for GroupReplyLost {}

fn group_reply<T>(request: &V, result: Result<T>) -> Result<T> {
    if matches!(request.s("method"),"chat.sendChecked"|"chat.sendReferenced"|"chat.queue")
        || rooms::write_answers::tracks(request.s("method"), &request["params"]) {
        result.map_err(|error| anyhow!(GroupReplyLost(error)))
    } else {
        result
    }
}

// A sidebar, a conversation and a settings window often watch the same revision.
// Share only a concurrent wait. Reads and mutations always make their own calls.
type Listeners = std::collections::HashMap<String, Vec<(u64, Out)>>;
static WATCHES: std::sync::LazyLock<Mutex<Listeners>> = std::sync::LazyLock::new(Mutex::default);
fn join_watch(key: &str, job: &Job) -> Result<bool> {
    let mut waiting = WATCHES.lock().unwrap();
    if let Some(others) = waiting.get_mut(key) {
        if others.len() >= 128 {
            job.out
                .send(packet(job.id, Err(anyhow!("別ホストの監視数が多すぎます"))))?;
        } else {
            others.push((job.id, job.out.clone()));
        }
        return Ok(true);
    }
    waiting.insert(key.into(), Vec::new());
    Ok(false)
}
fn finish_watch(key: Option<&str>, result: &Result<V>) {
    let Some(key) = key else { return };
    let waiting = WATCHES.lock().unwrap().remove(key).unwrap_or_default();
    for (id, out) in waiting {
        let _ = out.send(packet(
            id,
            result.as_ref().cloned().map_err(|e| anyhow!("{e:#}")),
        ));
    }
}

use crate::local::notes_request;

fn check_relay(frame: &V) -> Result<()> {
    let op=frame.s("method");
    if session_cli::method(op) || place_navigation::method(op) {
        offers::owner(frame)?;
        offers::owner(&frame["params"])?;
        if session_cli::changes(op) || place_navigation::changes(op) {
            frame["params"].field("expectedRoot",LIMIT)?;
            ensure!(frame.field("destination",128)?==frame["params"].field("expectedEnvironment",128)?,
                "操作先が登録と一致しません");
        }
    }
    ensure!(frame["method"] != "orchestration.workerTranscript", "Worker のログは実行したコンピューターで確認してください");
    ensure!(!matches!(frame.s("method"),"bots.suggest"|"local.suggest"),"提案は見回りの実行先だけで保存できます");
    if look::owner_action(frame.s("method")) || matches!(frame.s("method"),"bots.lookAround.set"|"local.policy"){
        offers::owner(frame)?;
        let mut params=frame["params"].clone();
        if matches!(frame.s("method"),"bots.lookAround.set"|"local.policy") && let Some(p)=params.as_object_mut(){
            p.remove("callerSessionId");
        }
        offers::owner(&params)?;
        params.field("expectedRoot",LIMIT)?;
        ensure!(frame["destination"]==params.field("expectedEnvironment",128)?,"見回りの実行先を確認してください");
    }
    ensure!(frame["method"] != "chat.prepareAttachment", "添付は手元の実行先で操作してください");
    let method = frame.s("method");
    offers::frame_owner(frame)?;
    if restart::method(method) || prompts::method(method) || matches!(method,"approval.answer"|"bots.sendRunAgain"|"local.again"|"project.host") {
        let p=&frame["params"];
        offers::owner(frame)?;
        offers::owner(p)?;
        p.field("expectedRoot",LIMIT)?;
        ensure!(frame["destination"]==p.field("expectedEnvironment",128)?,"操作する実行先を確認してください");
    }
    if matches!(method,"chat.visual"|"chat.sendAttachment"|"chat.uploadAttachment"|"chat.cancelAttachment") {
        offers::owner(frame)?;
        offers::owner(&frame["params"])?;
        ensure!(frame["destination"]==frame["params"].field("expectedEnvironment",128)?,
            "登録された添付の送信先を選び直してください");
    }
    if matches!(method, "room.sendImages"|"room.upload"|"room.releaseImages") {
        let p=&frame["params"];
        p.field("expectedRoot",4096)?;
        ensure!(frame["destination"]==p.field("expectedEnvironment",128)? &&
            ["caller","callerSessionId","localCaller","viewerChat","botToken","agent"].iter().all(|k|p[*k].is_null()),
            "登録済みのグループの実行先を選んでください");
    }
    ensure!(!matches!(method,"bots.createOffer"|"offer.create"|"sidebar.saveView"),"提案元のホストで操作してください");
    if offers::restricted(method) || method=="bots.offer.checkRuntime" || method=="bots.agentChoices" && frame["params"].yes("podOffer") {
        offers::owner(frame)?;
        offers::owner(&frame["params"])?;
        frame["params"].field("expectedRoot",LIMIT)?;
        ensure!(frame["destination"]==frame["params"].field("expectedEnvironment",128)?,
            "登録済みの提案先を確認してください");
    }
    if matches!(method,"chat.stageAgent"|"chat.configure"|"chat.setInteractionMode"|"bots.offer.answer"|"offer.answer") {
        offers::owner(frame)?;
        offers::owner_fields(&frame["params"])?;
        frame["params"].field("expectedRoot",LIMIT)?;
        ensure!(frame["destination"]==frame["params"].field("expectedEnvironment",128)?,
            "会話の実行先を確認してください");
    }
    if method=="host.tools" {
        let p=&frame["params"];
        p.field("expectedRoot",LIMIT)?;
        let env=p.field("expectedEnvironment",128)?;
        ensure!((frame["destination"].is_null() || frame["destination"]==env) &&
            ["caller","callerSessionId","localCaller","viewerChat","botToken"].iter().all(|k|p[*k].is_null()),
            "共通接続の実行先を確認してください");
    }
    if method.starts_with("bots.tools.") || method=="bots.skillProjects.scan" {
        let p=&frame["params"];
        ensure!(!p.yes("login") && !matches!(method,"bots.tools.loginStatus"|"bots.tools.cancelLogin"),
            "サインインは実行先の所有者が操作してください");
        ensure!(p["expectedRoot"].is_string() && p["expectedEnvironment"].is_string()
            && (frame["destination"].is_null() || frame["destination"]==p["expectedEnvironment"])
            && (p["botId"].is_string() || p["bot"].is_string())
            && ["caller","callerSessionId","localCaller","viewerChat","botToken"].iter().all(|k| p[*k].is_null()),
            "接続先と対象のボットを指定してください");
    }
    ensure!(!matches!(method,"local.tools"|"tools.check"|"tools.cancel"),"接続先のツール設定から操作してください");
    ensure!(!(method=="bots.roster" && frame["params"].yes("allComputers")) &&
        !(matches!(method,"orchestration.send"|"local.mail"|"orchestration.ask"|"orchestration.workerStart"|"local.worker") &&
          (!frame["params"]["on"].is_null() || !frame["params"]["onClient"].is_null())),
        "別のホストへの再転送はできません");
    if matches!(method,"orchestration.send"|"local.mail"|"orchestration.ask") {
        ensure!(["files","images","attachments","uploads"].iter().all(|k| {
            let field=&frame["params"][*k];
            field.is_null() || field.as_array().is_some_and(Vec::is_empty)
        }),"別の実行先のファイルは連絡に添付できません");
    }
    if matches!(method,"chat.queue"|"stop"|"message.retry"|"limit.schedule"|"limit.cancel") {
        let p=&frame["params"];
        p.field("expectedEnvironment",128)?;
        p.field("expectedRoot",LIMIT)?;
        let scoped=p["botId"].is_string() && (p["expectedChat"].is_object() ||
            method=="stop" && p["workerTurn"].is_object());
        ensure!((scoped || p["botId"].is_null() && matches!(method,"message.retry"|"limit.schedule"|"limit.cancel"))
            && (frame["destination"].is_null() || frame["destination"]==p["expectedEnvironment"])
            && ["callerSessionId","caller","viewerChat","botToken","localCaller"].iter().all(|key|p[*key].is_null()),
            "送信待ちの会話と実行先を確認してください");
    }
    let params=&frame["params"];
    let ordinary = method.starts_with("peer.") && (params["kind"]=="mail" || params["mailRecipient"].is_object()
        || params.s("requestId").starts_with("msg_") || params.yes("publicRoster"));
    if ordinary || params["kind"]=="placedWorker" || matches!(method,"peer.mailPull"|"peer.mailAck") {
        offers::owner(frame)?;
        offers::owner(params)?;
        frame.field("destination",128)?;
        ensure!(params["expectedEnvironment"].is_null() || frame["destination"]==params["expectedEnvironment"],
            "配信先の実行先を確認してください");
    }
    if matches!(method,"peer.mailPull"|"peer.mailAck") {
        params.field("expectedRoot",4096)?;
        ensure!(frame["destination"]==params.field("expectedEnvironment",128)?,
            "配信先の実行先を確認してください");
    }
    ensure!(!matches!(method,"bots.connectors" | "bots.connector.offer" | "connector.reply"),
        "この実行先の会話から操作してください");
    if connectors::protected(method) {
        connectors::check_caller(frame)?;
        connectors::check_caller(params)?;
    }
    if connectors::protected(method) && method!="bots.connectors.inventory" {
        params.field("expectedRoot",LIMIT)?;
        params.field("expectedEnvironment",128)?;
        ensure!(frame["destination"].is_null() || frame["destination"]==params["expectedEnvironment"],
            "連携の実行先を確認してください");
    }
    if method=="profile" && params.yes("requesterRoutes")
        || matches!(method,"bots.request.outcome"|"bots.offer.answer"|"offer.answer"|"bots.github.users"|"bots.github.link") {
        for fields in [frame,params] {
            ensure!((fields["agent"].is_null() || fields["agent"]==false) &&
                ["callerSessionId","caller","viewerChat","botToken","localCaller","shared","teammate","plugin"].iter()
                    .all(|key|fields[*key].is_null()),"別の実行先では所有者だけが操作できます");
        }
    }
    if matches!(method,"bots.offer.answer"|"offer.answer"){
        let p = &frame["params"];
        p.field("expectedEnvironment",128)?;
        p.field("expectedRoot",LIMIT)?;
        ensure!(frame["destination"].is_null() || frame["destination"] == p["expectedEnvironment"],
            "提案元を確認してください");
    }
    ensure!(method!="local.items","仕事の内部操作は実行先の本人に限ります");
    if method.starts_with("bots.items.") || method.starts_with("item.") {
        let p=&frame["params"];
        p.field("expectedEnvironment",128)?;
        p.field("expectedRoot",LIMIT)?;
        ensure!((frame["destination"].is_null() || frame["destination"]==p["expectedEnvironment"]) &&
            ["callerSessionId","caller","viewerChat","botToken","workerItem","localCaller","operation"]
                .iter().all(|k|p[*k].is_null()),"仕事の実行先と送信元を確認してください");
    }
    if method.starts_with("automation.") || method.starts_with("job.") || matches!(method,"bots.sendRunAgain"|"local.again") {
        frame["params"].field("expectedEnvironment",128)?;
        frame["params"].field("expectedRoot",LIMIT)?;
    }
    ensure!(!matches!(method, "bots.chats.close"|"chat.batch-close"|"chat.close"|"chat.reset"|"local.reset"),
        "会話の閉鎖はボットのある端末で操作してください");
    if method == "chat.reopen" {
        let p = &frame["params"];
        p.field("expectedEnvironment",128)?;
        p.field("expectedRoot",LIMIT)?;
        p.field("bot",128)?;
        p.field("chat",128)?;
        ensure!(p["callerSessionId"].is_null() && p["viewerChat"].is_null() && p["botToken"].is_null()
            && (frame["destination"].is_null() || frame["destination"] == p["expectedEnvironment"]),
            "履歴の実行先を確認してください");
    }
    if method == "search" {
        let p = &frame["params"];
        p.field("expectedEnvironment",128)?;
        p.field("expectedRoot",LIMIT)?;
        ensure!(p["callerSessionId"].is_null() && p["viewerChat"].is_null() && p["botToken"].is_null()
            && !p.yes("chatSearch") && p["sidebarBotIds"].is_array(),
            "検索対象のボットを確認してください");
    }
    if matches!(method, "bots.chats.open"|"bots.chats.search"|"bots.chats"|"bots.chatTree"|"bots.chat.reset") {
        let p = &frame["params"];
        ensure!(p["callerSessionId"].is_null() && p["viewerChat"].is_null() && p["botToken"].is_null()
            && (p["bot"].is_string() || p["botId"].is_string()), "操作先のボットを指定してください");
        if method == "bots.chat.reset" {
            p.field("chat",128)?;
            p.field("expectedRoot",LIMIT)?;
            p.field("expectedEnvironment",128)?;
        }
    }
    if notes_request(method) {
        let p = &frame["params"];
        p.field("expectedEnvironment",128)?;
        p.field("expectedRoot",LIMIT)?;
        ensure!(p["bot"].is_string() || p["botId"].is_string(), "対象のボットを指定してください");
        ensure!(p["bot"].is_null() || p["botId"].is_null() || p["bot"] == p["botId"], "別のボットが指定されています");
    }
    ensure!(
        frame["localCaller"].is_null()
            && !matches!(method, "bots.import.plan" | "bots.import.done" | "local.plan"
                | "local.done" | "bots.asks" | "local.forget"),
        "この操作は実行先の本人の会話に限ります"
    );
    ensure!(
        method != "import.selection" &&
        !(matches!(method, "bot.save" | "bots.create") && frame["params"]["importFrom"]["app"] == "export"),
        "書き出した資料は手元のコンピュータで取り込んでください"
    );
    Ok(())
}

#[derive(Clone)]
pub(super) struct Probes {
    id:String,
    waiting:Arc<Mutex<Option<std::collections::BTreeMap<String,V>>>>,
}
impl Probes {
    pub(super) fn new()->Self {Self{id:uid(), waiting:Arc::new(Mutex::new(Some(Default::default())))}}
    fn bind(&self,p:&mut V)->Result<Option<String>>{
        let frame=&mut p["request"];
        if !matches!(frame.s("method"),"bots.tools.connect"|"bots.tools.problems"|"bots.tools.cancelProblems"){
            return Ok(None);
        }
        let method=frame.s("method").to_owned();
        let params=frame["params"].as_object_mut().context("診断対象を確認してください")?;
        params.remove("_probeActor");
        params.insert("_probeClient".into(),json!(self.id));
        let mut waiting=self.waiting.lock().unwrap();
        let rows=waiting.as_mut().context("診断の接続が閉じられました")?;
        if method=="bots.tools.cancelProblems"{return Ok(None);}
        let id=uid();
        let mut cancel=p.clone();
        cancel["request"]["method"]=json!("bots.tools.cancelProblems");
        let params=&mut cancel["request"]["params"];
        let target=params["botId"].as_str().or_else(||params["bot"].as_str()).context("対象を確認してください")?;
        *params=json!({"expectedEnvironment":params["expectedEnvironment"],"expectedRoot":params["expectedRoot"],
            "botId":target,"_probeClient":self.id});
        rows.insert(id.clone(),cancel);
        Ok(Some(id))
    }
    pub(super) fn close(&self){
        let pending=self.waiting.lock().unwrap().take().unwrap_or_default();
        if pending.is_empty(){return;}
        thread::spawn(move ||{
            for mut p in pending.into_values(){
                if check_request_target(&mut p).is_ok(){let _=exec_request(&p);}
            }
        });
    }
}

pub(super) fn dispatch(
    mut job: Job,
    active: Arc<AtomicUsize>,
    routes: Arc<Mutex<Store>>,
    probes:Probes,
) -> Result<()> {
    if job.local_caller.is_some() {
        job.out.send(packet(job.id, Err(anyhow!("別ホストの操作は端末の所有者に限ります"))))?;
        return Ok(());
    }
    // A manually selected machine has no registered destination. Validate
    // its requested scope here, but leave the real frame unbound until the
    // machine-id probe verifies the environment, database and capabilities.
    let request=&job.params["request"];
    let method=request.s("method");
    let tentative;
    let inspect=if request["destination"].is_null() && job.method=="machine.callChecked"
        && (look::owner_action(method) || matches!(method,"bots.lookAround.set"|"local.policy")) {
        let mut frame=request.clone();
        frame["destination"]=request["params"]["expectedEnvironment"].clone();
        tentative=frame;
        &tentative
    }else{request};
    if let Err(error) = check_relay(inspect) {
        job.out.send(packet(job.id, Err(error)))?;
        return Ok(());
    }
    let request = &job.params["request"];
    let personal = match request.s("method") {
        "chat.sendAttachment" => match files::chat_upload::register(&request["params"]) {
            Ok(file) => Some(file),
            Err(e) => {
                job.out.send(packet(job.id, Err(e)))?;
                return Ok(());
            }
        },
        "chat.cancelAttachment" => {
            let result=files::chat_upload::interrupt(&request["params"]).map(|_|json!({"cancelled":true}));
            job.out.send(packet(job.id,result))?;
            return Ok(());
        }
        _=>None
    };
    let upload = match request.s("method") {
        "room.sendImages" => match files::group_upload::register(&request["params"]) {
            Ok(upload) => Some(upload),
            Err(error) => {
                job.out.send(packet(job.id, Err(error)))?;
                return Ok(());
            }
        },
        "room.releaseImages" => {
            files::group_upload::interrupt(&request["params"]);
            None
        }
        _ => None,
    };
    let key = (job.params["request"]["method"] == "machine.watch")
        .then(|| store::hash(&job.params.to_string()));
    if let Some(key) = &key
        && join_watch(key, &job)?
    {
        return Ok(());
    }
    // A slow machine must not occupy any of the local SQLite worker pool.
    if ACTIVE.fetch_add(1, Ordering::Relaxed) >= 24 {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
        let result = Err(anyhow!("別ホストへの処理が混み合っています"));
        finish_watch(key.as_deref(), &result);
        job.out.send(packet(job.id, result))?;
        return Ok(());
    }
    active.fetch_add(1, Ordering::Relaxed);
    thread::spawn(move || {
        let result = (|| {
            // Route by the core id recorded during pairing, never an id supplied by a client.
            job.params["core"] = V::Null;
            // Every scoped request must use a checked route, including calls from
            // older clients that still use machine.call. Never downgrade a partial scope.
            let request=&job.params["request"];
            let method=request.s("method");
            let params=&request["params"];
            let checked = params.get("expectedEnvironment").is_some() || params.get("expectedRoot").is_some()
                || method.starts_with("project.")
                || matches!(method, "chat.sendChecked" | "chat.sendReferenced" | "chat.sendGoal" | "chat.useForkRun" | "chat.fork"
                    | "chat.take" | "bots.github.send" | "bots.update")
                || method=="clientWrite.answer" && params["method"]=="bot.save";
            if job.method == "machine.callChecked" {
                ensure!(checked, "接続先と保存先を指定してください");
            }
            let tracked = rooms::write_answers::tracks(
                job.params["request"].s("method"), &job.params["request"]["params"],
            );
            let mut offer_peers=Vec::new();
            let mut observer=None;
            if tracked || !job.params["request"]["destination"].is_null() {
                let db = routes
                    .lock()
                    .map_err(|_| anyhow!("サーバーの登録を確認できません"))?;
                if let Some(id) = job.params["request"]["destination"].as_str() {
                    if let Some(selected)=job.params.get("expectedOfferRoutes") {
                        offer_peers=proposals::verify_routes(&db,selected)?;
                        ensure!(selected.as_array().unwrap().iter().any(|s|s["environmentId"]==id),
                            "提案先の登録を選び直してください");
                    }
                    let core = servers::verify_route(&db, id, &job.params)?;
                    if method=="snapshot" && !checked && !params.yes("shareViewer") && params["viewerChat"].is_null() {
                        observer=peer::room_mail::observe(&db,id)?;
                    }
                    let values=&job.params["request"]["params"];
                    if values.get("attachmentRuntime").is_some() {
                        let binding=hash(&servers::lookup(&db,id)?.to_string());
                        ensure!(values["attachmentBinding"]==binding,"添付先の登録が変更されました");
                    }
                    job.params["core"] = json!(core);
                }
                if tracked {
                    let identity = json!([servers::identity(&db)?, db.root, scope()?]);
                    job.params["request"]["params"]["_groupWriteScope"] = json!(hash(&identity.to_string()));
                }
            }
            if checked {
                check_offer_peers(&offer_peers,job.params["request"]["destination"].as_str())?;
                check_request_target(&mut job.params)?;
                let method=job.params["request"].s("method");
                if (offers::restricted(method) || matches!(method,"bots.agentChoices"|"chat.stageAgent"|"chat.configure"|"chat.setInteractionMode"|"project.host"))
                    && let Some(id)=job.params["request"]["destination"].as_str() {
                    let db=routes.lock().map_err(|_|anyhow!("サーバーの登録を確認できません"))?;
                    ensure!(job.params["core"]==servers::verify_route(&db,id,&job.params)?,"実行先が変わりました");
                }
                if let Some(file) = personal {
                    ensure!(job.method=="machine.callChecked","登録済みの添付先を選び直してください");
                    let mut frame=job.params.clone();
                    frame["request"]["method"]=json!("chat.uploadAttachment");
                    let binding=job.params["request"]["params"].field("attachmentBinding",64)?;
                    return file.send(|part|{
                        {
                            let db=routes.lock().map_err(|_|anyhow!("登録先を確認できません"))?;
                            let id=part.s("expectedEnvironment");
                            let current=servers::lookup(&db,id)?;
                            ensure!(hash(&current.to_string())==binding && frame["core"]==current["core"],
                                "転送中に添付の送信先が変更されました");
                        }
                        frame["request"]["params"]=part;
                        forward(&frame)
                    });
                }
                if let Some(upload) = upload {
                    ensure!(job.method=="machine.callChecked","登録済みの実行先を開き直してください");
                    let mut frame=job.params.clone();
                    frame["request"]["method"]=json!("room.upload");
                    return files::group_upload::send_registered(upload, |part|{
                        {
                            let db=routes.lock().map_err(|_|anyhow!("サーバーの登録を確認できません"))?;
                            let current=servers::verify_route(&db,part.s("expectedEnvironment"),&frame)?;
                            ensure!(frame["core"]==current,"送信先の登録が変わりました");
                        }
                        frame["request"]["params"]=part;
                        exec_request(&frame)
                    });
                }
                if let Some(selected)=job.params.get("expectedOfferRoutes") {
                    let db=routes.lock().map_err(|_|anyhow!("サーバーの登録を確認できません"))?;
                    proposals::verify_routes(&db,selected)?;
                }
                // A cached Agent read only needs the machine-id check. Do not
                // request new provider discovery or forward this local probe.
                if job.params["request"]["method"]=="bots.offer.checkRuntime" {
                    ensure!(job.params["request"]["expectedOfferRuntime"].is_object() &&
                        job.params["expectedOfferRoutes"].is_array(),"提案の接続先を確認してください");
                    return Ok(json!(true));
                }
                // A cached WSL bridge can outlive a manual alias or a change of root.
                let probe=probes.bind(&mut job.params)?;
                let result=exec_request(&job.params);
                if let Some(id)=probe && let Some(rows)=probes.waiting.lock().unwrap().as_mut(){rows.remove(&id);}
                return result;
            }
            if let Some(request)=observer {
                job.params["request"]["params"]["roomObserver"]=request.clone();
                let mut result=forward(&job.params)?;
                // Only the registered relay may act on arrival hints. Do not
                // expose the control field to the renderer or trust its body.
                if let Some(news)=result.as_object_mut().and_then(|v|v.remove("roomArrivals")){
                    let db=routes.lock().map_err(|_|anyhow!("サーバーの登録を確認できません"))?;
                    match peer::room_mail::arrived(&db,&request,&news) {
                        Ok(true)=>db.signal()?,
                        Ok(false)=>{},
                        Err(error)=>eprintln!("続報の受信を保留しました {error:#}"),
                    }
                }
                return Ok(result);
            }
            forward(&job.params)
        })();
        finish_watch(key.as_deref(), &result);
        let _ = job.out.send(packet(job.id, result));
        active.fetch_sub(1, Ordering::Relaxed);
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    });
    Ok(())
}

pub(crate) fn validate(p: &V) -> Result<()> {
    let machine = p.field("machine", 128)?;
    let exe = p.field("cli", 2048)?;
    ensure!(
        servers::valid_name(machine),
        "hc のマシン名を確認してください"
    );
    ensure!(
        exe == "herdr-bots"
            || exe == "herdr-bots.exe"
            || (exe.starts_with('/') && exe.ends_with("/herdr-bots"))
            || (exe.as_bytes().get(1..3) == Some(b":\\") && exe.ends_with("\\herdr-bots.exe")),
        "実行先の herdr-bots を指定してください"
    );
    ensure!(
        !exe.contains(char::is_control),
        "実行先のパスを確認してください"
    );
    Ok(())
}

// The caller session is local to the initiating conversation. Only the
// selected client address travels in this identity check and its submission.
fn hc_transport(p: &V) -> Command {
    let mut cmd = Command::new("hc");
    let r = &p["request"];
    let address = match r.s("method") {
        "peer.identity" => &r["params"]["mailRecipient"],
        "peer.accept" => &r["params"]["address"],
        _ => return cmd,
    };
    if address["pair"]["client"].is_string()
        && address["pair"]["client"] == r["destination"]
        && address.s("target").starts_with("bot:")
    {
        cmd.env_remove(arguments::SESSION_ENV);
    }
    cmd
}

fn machine_identity(p:&V)->Result<V>{
    let probe = hc_transport(p)
        .args(["exec", "--on", p.field("core", 180)?, "--timeout", "10", p.s("cli"), "machine-id"])
        .stdin(Stdio::null())
        .output().context("hc の接続先を確認できません")?;
    ensure!(probe.status.success(), "接続先の Pod を確認できません");
    let target: V = serde_json::from_slice(&probe.stdout).context("接続先の Pod を確認できません")?;
    Ok(target)
}

// A reservation is written at the source, but its selected destination can
// have restarted too. These reads run outside the registry mutex and SQL writes.
pub(crate) fn check_offer_peers(peers:&[V],destination:Option<&str>)->Result<()> {
    for peer in peers {
        if destination==peer["environmentId"].as_str(){continue}
        validate(peer)?;
        let active=machine_identity(peer)?;
        ensure!(active["environment"]==peer["environmentId"],"提案先の接続が変更されました");
        proposals::runtime_matches(&peer["offerRuntime"],&active["offerRuntime"])?;
    }
    Ok(())
}

// Do not pass any message, path or attachment to hc until the selected Pod
// has identified itself. Pin both calls to the same core, even for hosts.js.
fn check_request_target(p: &mut V) -> Result<()> {
    validate(p)?;
    if p["request"]["method"]=="project.host" || session_cli::changes(p["request"].s("method")) {
        ensure!(p["request"]["destination"].is_string() && p["core"].is_string()
            && servers::project_routes()?.iter().any(|m|m["core"]==p["core"] && m["machine"]==p["machine"]),
            "登録済みの Windows または WSL の直接接続を選んでください");
    }
    if p["core"].is_null() {
        p["core"] = json!(servers::manual_core(p.s("machine"))?);
    }
    let request = &p["request"];
    let params = &request["params"];
    let expected = params.field("expectedEnvironment", 128)?;
    let root = params.field("expectedRoot", LIMIT)?;
    ensure!(request["destination"].is_null() || request["destination"] == expected,
        "接続先が変更されました。もう一度開いてください");
    let target=machine_identity(p)?;
    if session_cli::method(request.s("method")) {
        ensure!(target.yes("sessionSearch"), "no-service: 接続先の Pod は履歴検索に未対応です");
    }
    if request["method"]=="chat.setInteractionMode"
        || params["expectedChat"].get("interactionVersion").is_some() {
        ensure!(target["interactionProtocol"]==1,"計画モードを確認できる Pod に更新してください");
    }
    let runtime=if request["method"]=="chat.sendAttachment" || params.get("attachmentRuntime").is_some(){
        Some(files::chat_upload::target(params,&target)?)
    }else if let Some(routes)=p.get("expectedOfferRoutes"){
        let selected=routes.as_array().and_then(|rows|rows.iter().find(|row|row["environmentId"]==expected))
            .context("提案先の登録を確認してください")?;
        proposals::runtime_matches(&selected["runtime"],&target["offerRuntime"])?;
        Some(selected["runtime"].clone())
    }else{None};
    if request.s("method").starts_with("automation.") || request.s("method").starts_with("job.") || matches!(request.s("method"),"bots.sendRunAgain"|"local.again") {
        ensure!(target["checkedSchedules"] == true, "実行先の Pod を更新してから予定を開いてください");
    }
    ensure!(!(notes_request(request.s("method")) || look::owner_action(request.s("method"))) || target["checkedNotes"] == true,
        "実行先の Pod を更新してから記憶を開いてください");
    ensure!(!matches!(request.s("method"),"room.sendImages"|"room.upload") || target.yes("groupUploads"),
        "画像を送るには接続先の Pod を更新してください");
    ensure!(!connectors::protected(request.s("method")) || request["method"]=="bots.connectors.inventory" ||
        target.yes("checkedConnectors"), "実行先の Pod を更新してから連携を開いてください");
    if request["method"]=="chat.stageAgent" || !params["stagedTarget"].is_null() {
        ensure!(target["switchProtocol"]==1,"切替先の Pod を更新してください");
    }
    if offers::restricted(request.s("method")) || request["method"]=="bots.agentChoices" && params.yes("podOffer"){
        ensure!(target["offerProtocol"]==1,"作成先の Pod を更新してください");
    }
    ensure!(target["checkedChat"] == true,
        "接続先の Pod を更新してから開き直してください");
    ensure!(target["environment"] == expected && target["root"] == root,
        "接続先または保存先が変更されました。もう一度開いてください");
    p["request"]["destination"] = json!(expected);
    if let Some(runtime)=runtime{p["request"]["expectedOfferRuntime"]=runtime;}
    Ok(())
}

pub(crate) fn send_checked(target:&V,method:&str,params:V)->Result<V>{
    let mut p=json!({"machine":target["machine"],"core":target["core"],"cli":target["cli"],
        "request":{"method":method,"params":params,"destination":target["environmentId"]}});
    check_request_target(&mut p)?;
    exec_request(&p)
}

pub(crate) fn recent_worktrees(target:&V, method:&str, mut params:V,deadline:Option<Instant>)->Result<V>{
    ensure!(matches!(method, "worktree.ps"|"worktree.list") && params.as_object()
        .is_some_and(|p|p.keys().all(|k|matches!(k.as_str(),"limit"|"repo"))),"作業場所の一覧だけを指定してください");
    validate(target)?;
    if let Some(until)=deadline {
        // The recent list sends only a count. The execution host checks
        // destination before reading the catalog. Do not start a second hc.
        ensure!(method=="worktree.ps" && params.get("repo").is_none() && Instant::now()<until,
            "最近の作業場所の照会期限を過ぎました");
        let request=json!({"method":method,"params":params,"destination":target.field("environmentId",128)?});
        let mut cmd=hc_transport(target);
        cmd.args(["exec","--on",target.field("core",180)?,"-i","--timeout","1",target.s("cli"),"machine-request"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let (mut child,group)=platform::ProcessGroup::spawn(&mut cmd)?;
        let mut stdout=child.stdout.take().unwrap();
        let mut input=child.stdin.take().unwrap();
        let mut bytes=Vec::new();
        let status=thread::scope(|scope|->Result<_>{
            scope.spawn(||->io::Result<()>{
                let n=stdout.by_ref().take((LIMIT+1) as u64).read_to_end(&mut bytes)?;
                if n>LIMIT {io::copy(&mut stdout,&mut io::sink())?;}
                Ok(())
            });
            let written=serde_json::to_writer(&mut input,&request);
            drop(input);
            loop {
                match child.try_wait(){
                    Ok(Some(status))=>{written?;return Ok(status)}
                    Ok(None) if written.is_ok() && Instant::now()<until=>thread::sleep(Duration::from_millis(5)),
                    _=>{
                        group.kill();
                        let _=child.wait();
                        bail!("最近の作業場所を期限内に確認できませんでした");
                    }
                }
            }
        })?;
        ensure!(bytes.len()<=LIMIT,"作業場所の一覧が大きすぎます");
        return exec_response(&json!({"request":request,"machine":target["machine"]}),status.success(),&bytes,&[])
    }
    let found=machine_identity(target)?;
    ensure!(found["environment"]==target["environmentId"],"接続先が登録時と異なります");
    params["expectedEnvironment"]=found["environment"].clone();
    params["expectedRoot"]=found["root"].clone();
    servers::send(target,method,params)
}

pub(crate) fn search(target:&V,method:&str,mut params:V)->Result<V>{
    ensure!(matches!(method,"aiVault.searchSessions"|"aiVault.searchStatus"),"検索だけを指定してください");
    validate(target)?;
    let found=machine_identity(target)?;
    ensure!(found["environment"]==target["environmentId"],"接続先が登録時と異なります");
    if !found.yes("sessionSearch") {
        return Ok(if method=="aiVault.searchStatus" {
            json!({"enabled":false,"phase":"closed","reason":"no-service","supportedAgents":[]})
        } else {json!({"kind":"unavailable","reason":"no-service"})});
    }
    params["expectedEnvironment"]=found["environment"].clone();
    params["expectedRoot"]=found["root"].clone();
    servers::send(target,method,params)
}

// Probe without the mail body. The caller must re-read its reservations
// after this blocking call, before submitting any still-current entries.
pub(crate) fn probe_mail(target:&V,method:&str,route:&V)->Result<impl FnOnce(V)->Result<V> + use<>> {
    ensure!(matches!(method,"peer.accept"|"peer.status"|"peer.mailPull"|"peer.mailAck"),"連絡の種類を確認してください");
    let mut p=json!({"machine":target["machine"],"core":target["core"],"cli":target["cli"],
        "request":{"method":method,"destination":target["environmentId"],"params":{
            "expectedEnvironment":route["expectedEnvironment"],"expectedRoot":route["expectedRoot"]}}});
    if method == "peer.accept" && route["address"]["pair"].is_object() {
        p["request"]["params"]["address"] = route["address"].clone();
    }
    check_request_target(&mut p)?;
    Ok(move |params:V| {
        if let Some(address) = p["request"]["params"].get("address") {
            ensure!(params["address"] == *address, "指名した端末が変更されました");
        }
        ensure!(["expectedEnvironment","expectedRoot"].iter().all(|k|params[*k]==p["request"]["params"][*k]),
            "連絡の宛先が変更されました");
        p["request"]["params"]=params;
        exec_request(&p)
    })
}

// A rejected probe or a withdrawn reservation has sent no question body.
// Once exec_request starts, transport errors may instead mean an unknown result.
pub(crate) fn send_peer_checked(target:&V,params:V,active:impl FnOnce()->Result<bool>)->Result<V>{
    let mut p=json!({"machine":target["machine"],"core":target["core"],"cli":target["cli"],
        "request":{"method":"peer.accept","params":params,"destination":target["environmentId"]}});
    if let Err(error)=check_request_target(&mut p) {
        return Ok(json!({"rejected":format!("接続先を確認できません。{error}")}));
    }
    if !active()? {return Ok(json!({"rejected":"送信先が変更されたか停止しました"}));}
    exec_request(&p)
}

pub(crate) fn forward(p: &V) -> Result<V> {
    validate(p)?;
    if cfg!(windows)
        && !matches!(p["request"].s("method"),"peer.identity"|"peer.roster")
        && let Some(result) = bridge::try_call(p)
    {
        return result;
    }
    exec_request(p)
}

fn exec_request(p: &V) -> Result<V> {
    let machine = p.s("machine");
    let exe = p.s("cli");
    let child = hc_transport(p)
        .args([
            "exec",
            "--on",
            p["core"].as_str().unwrap_or(machine),
            "-i",
            "--timeout",
            match p["request"].s("method") {
                "agentSession.restartLaunchSettled" => "330",
                "agentSession.restartContinue"|"agentSession.continueInterrupted" => "900",
                "peer.identity" if p["request"]["params"]["mailRecipient"].is_object() => "30",
                "chat.uploadAttachment" if p["request"]["params"]["itemUid"].is_string() => "30",
                "peer.identity"|"bots.agentChoices" => "15",
                "peer.accept" if p["request"]["params"]["kind"]=="mail" => "15",
                "peer.mailPull" => "35",
                "peer.mailAck" => "15",
                "peer.roster" if p["request"]["params"].yes("publicRoster") => "4",
                "peer.workerObservations" => "8",
                _ => "120",
            },
            exe,
            "machine-request",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    // After a successful spawn the request may reach the peer even if
    // writing the request or reading its response subsequently fails.
    let mut child = match child {
        Ok(child) => child,
        Err(e) if p["request"]["method"]=="peer.accept" && matches!(p["request"]["params"].s("kind"),"mail"|"placedWorker") =>
            return Ok(json!({"rejected":format!("連絡を送信していません。hc exec を開始できません。{e}"),"notSent":true})),
        Err(e) => return Err(e).context("hc exec を開始できません"),
    };
    let write = serde_json::to_writer(child.stdin.take().unwrap(), &p["request"]);
    let out = group_reply(&p["request"], child.wait_with_output().map_err(Into::into))?;
    write.context("別ホストへ要求を送信できません")?;
    exec_response(p, out.status.success(), &out.stdout, &out.stderr)
}
pub(crate) fn exec_response(p:&V, success:bool, stdout:&[u8], stderr:&[u8]) -> Result<V> {
    let machine = p.s("machine");
    if !success {
        // machine-request reports a rejected request on stdout and exits 1.
        // Keep that distinct from hc failing to reach the machine.
        if let Ok(body) = serde_json::from_slice::<V>(stdout)
            && let Some(message) = body["error"].as_str()
        {
            bail!("{}", cut(message, 1200))
        }
        return group_reply(&p["request"], Err(anyhow!(
            "{} に接続できません。{}",
            machine,
            cut(&String::from_utf8_lossy(stderr), 400)
        )));
    }
    let mut body: V = group_reply(&p["request"],
        serde_json::from_slice(stdout).context("別ホストの応答を読めません"))?;
    if let Some(message) = body["error"].as_str() {
        bail!("{message}")
    }
    group_reply(&p["request"], body.get_mut("result").map(V::take).context("別ホストからの応答が不正です"))
}

pub(crate) fn receive(db: &Store) -> Result<V> {
    let _lifetime = ExecLifetime;
    let frame: V = serde_json::from_reader(io::stdin().take(LIMIT as u64 + 1))?;
    receive_frame(db, frame)
}

pub(crate) fn prepare_incoming(db:&Store,frame:&mut V)->Result<()> {
    check_relay(frame)?;
    let incoming = frame.s("method").to_owned();
    let method = incoming.as_str();
    if connectors::protected(method) && method!="bots.connectors.inventory" {
        ensure!(frame["destination"]==frame["params"]["expectedEnvironment"],"連携の実行先を確認してください");
        rooms::verify_origin(db,&frame["params"])?;
    }
    if look::owner_action(method) || matches!(method,"bots.lookAround.set"|"local.policy"){
        rooms::verify_origin(db,&frame["params"])?;
        if let Some(p)=frame["params"].as_object_mut(){p.remove("callerSessionId");}
    }
    if method=="peer.accept" && frame["params"]["kind"]=="question" {
        frame["params"].field("expectedEnvironment",128)?;
        frame["params"].field("expectedRoot",LIMIT)?;
        rooms::verify_origin(db,&frame["params"])?;
    }
    ensure!(!matches!(method,"chat.sendAttachment"|"chat.cancelAttachment"),
        "別のコンピューターから手元のファイルは取り込めません");
    ensure!(method!="room.sendImages","ほかのコンピューターの画像は取り込めません");
    if method.starts_with("bots.groups.") || method.starts_with("room.") {
        rooms::verify_origin(db,&frame["params"])?;
        for fields in [&*frame,&frame["params"]] {
            ensure!((fields["agent"].is_null() || fields["agent"]==false) &&
                ["agentId","callerSessionId","caller","viewerChat","botToken","localCaller","shared","teammate","plugin"].iter()
                .all(|key|fields[*key].is_null()),"グループの操作は所有者が行ってください");
        }
        if matches!(method,"room.create"|"room.update"|"bots.groups.create"|"bots.groups.update") {
            ensure!(frame["params"].get("remoteBots").is_none(),
                "別の実行先のメンバーはグループのあるコンピューターで設定してください");
        }
    }
    if method=="bots.request.outcome" {
        ensure!(frame["agentId"].is_null() && frame["params"]["agentId"].is_null(),
            "別の実行先では本人が問い合わせてください");
    }
    if frame.s("method").starts_with("bots.tools.") || matches!(frame.s("method"),"bots.skillProjects.scan"|"host.tools") {
        rooms::verify_origin(db,&frame["params"])?;
    }
    if matches!(frame.s("method"),"orchestration.send"|"orchestration.ask"|"local.mail") {
        ensure!(frame["params"].is_object(),"送信内容を確認してください");
        frame["params"]["_pairedMail"]=json!(true);
    }
    if matches!(frame.s("method"),"chat.queue"|"stop"|"message.retry"|"limit.schedule"|"limit.cancel") {
        let p=&frame["params"];
        rooms::verify_origin(db,p)?;
        let chat=db.chat(p.field("chat",128)?)?;
        if matches!(chat.s("kind"),"home"|"chat") && chat["room"].is_null() {
            ensure!(p["botId"]==chat["bot"] && p["expectedChat"].is_object() &&
                p["expectedChat"]["botRevision"].is_i64() && p["expectedChat"]["effectivePermission"].is_string(),
                "実行先の会話と権限を確認してください");
        }
    }
    if matches!(frame.s("method"),"orchestration.reply"|"local.reply") {
        ensure!(frame["params"].is_object(),"返信を確認してください");
        frame["params"]["_noPeerReply"]=json!(true);
    }
    let method=frame.s("method");
    if method.starts_with("bots.items.") || method.starts_with("item.") {
        rooms::verify_origin(db,&frame["params"])?;
        frame["params"]["_pairedItemFiles"]=json!(true);
    }
    Ok(())
}
fn connect_listener(info:&V)->Result<(TcpStream,BufReader<TcpStream>)>{
    let mut socket = TcpStream::connect((LOOPBACK, u16::try_from(info.n("port"))?))?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(15)))?;
    let mut input = BufReader::new(socket.try_clone()?);
    let mut line = String::new();
    (&mut input).take(128).read_line(&mut line)?;
    ensure!(line.trim_end() == info.s("identity"), "接続先が違います");
    writeln!(socket, "{}", info.s("token"))?;
    line.clear();
    (&mut input).take(4096).read_line(&mut line)?;
    let hello: V = serde_json::from_str(&line)?;
    ensure!(
        hello.yes("ready") && hello["pid"] == info["pid"],
        "接続に失敗しました"
    );
    Ok((socket,input))
}

fn receive_frame(db: &Store, mut frame: V) -> Result<V> {
    let method_name = frame.field("method", 160)?.to_owned();
    let method = method_name.as_str();
    prepare_incoming(db,&mut frame)?;
    ensure!(
        !matches!(method, "machine.call" | "machine.callChecked") && !method.starts_with("servers."),
        "再転送はできません"
    );
    if !frame["destination"].is_null() && frame["destination"] != servers::identity(db)? {
        if method == "peer.accept" {
            return Ok(json!({"result":{"rejected":"接続先が登録時と異なります"}}));
        }
        bail!("接続先が登録時と異なります");
    }
    if method.starts_with("automation.") || method.starts_with("job.") || matches!(method,"bots.sendRunAgain"|"local.again") {
        let p=&mut frame["params"];
        rooms::verify_origin(db,p)?;
        if let Some(params)=p.as_object_mut(){
            for key in ["callerSessionId","caller","botToken"]{params.remove(key);}
        }
    }
    if notes_request(method) {
        let p = &mut frame["params"];
        rooms::verify_origin(db, p)?;
        let args = p.as_object_mut().context("対象のボットを指定してください")?;
        for k in ["callerSessionId","botToken","viewerChat","chatId","caller","ownerWords","chat"] {
            args.remove(k);
        }
        if p["bot"].is_null() { p["bot"] = p["botId"].clone(); }
    }
    if matches!(method, "bots.work.list" | "bots.work.forget") {
        let p = &mut frame["params"];
        rooms::verify_origin(db,p)?;
        if let Some(params)=p.as_object_mut() {
            for key in ["callerSessionId","botToken","viewerChat","chatId"] { params.remove(key); }
        }
        if method=="bots.work.forget" && p["chat"].is_null() {
            return Ok(json!({"result":{"forgotten":false}}));
        }
        ensure!(p["botId"].is_string() || p["bot"].is_string(),"対象のボットを指定してください");
        if method=="bots.work.forget" {
            ensure!(p["expectedEnvironment"].is_string() && p["expectedRoot"].is_string()
                && p["expectedWork"]["folder"].is_string() && p["expectedWork"]["created"].is_i64(),
                "実行先と解除する引継ぎを確認してください");
        }
    }
    if method.starts_with("peer.") {
        ensure!(
            matches!(
                method,
                "peer.identity"
                    | "peer.roster"
                    | "peer.accept"
                    | "peer.mailPull"
                    | "peer.mailAck"
                    | "peer.status"
                    | "peer.workerObservations"
                    | "peer.cancel"
                    | "peer.answer"
            ),
            "この操作は手元のホストで実行してください"
        );
        if method != "peer.identity" {
            ensure!(
                !frame["destination"].is_null(),
                "接続先が指定されていません"
            );
        }
        let p = &frame["params"];
        if method=="peer.workerObservations" {
            return Ok(json!({"result":peer::worker_observations(db,p)?}));
        }
        if matches!(method,"peer.mailPull"|"peer.mailAck") {
            return Ok(json!({"result":peer::relay::receive(db,method,p)?}));
        }
        let result = match call_owner(db, method, p.clone()) {
            Ok(v) => v,
            Err(e) if method == "peer.answer" => json!({"responseError":cut(&e.to_string(),1000)}),
            Err(e) if method == "peer.accept" => {
                let receipt = peer::status(db, p)?;
                if receipt.yes("received") {
                    receipt
                } else {
                    json!({"rejected":cut(&e.to_string(),1200)})
                }
            }
            Err(e) => return Err(e),
        };
        return Ok(json!({"result":result}));
    }
    ensure!(
        !method.starts_with("lan."),
        "LAN の依頼は実行先の本人が操作してください"
    );
    if matches!(method, "room.post" | "bots.groups.send") {
        ensure!(frame["params"].is_object(), "グループの投稿を確認してください");
        frame["params"]["_pairedGroupImages"] = json!(true);
    }
    let watching_runtime=method=="machine.watch" && frame["params"].yes("watchOfferRuntime");
    // Authenticated revision watches keep an existing Linux listener alive
    // instead of letting an idle timeout invalidate a selection every 15 s.
    // The local WSL bridge already holds that listener's lease.
    let mut generation=offer_runtime();
    let tracked=rooms::write_answers::tracks(method,&frame["params"]);
    let _pin=if generation.is_null() && (watching_runtime || frame.get("expectedOfferRuntime").is_some()){
        if let Some(info) = listener(db, false)? {
            generation=info["offerRuntime"].clone();
            if watching_runtime || tracked { Some(connect_listener(&info)?) } else { None }
        } else {
            // A watch only reads the on-disk revision. It must never own a
            // listener that could vanish underneath a concurrent snapshot.
            generation=direct_runtime();
            None
        }
    }else{None};
    if let Some(expected)=frame.get("expectedOfferRuntime")
        && (cfg!(windows) || tracked || !generation.is_null()) {
        proposals::runtime_matches(expected,&generation)?;
    }
    if method == "machine.watch" {
        let _navigation = frame["params"].yes("navigationWindow").then(||place_navigation::listening(db).ok());
        let since = frame["params"].s("since");
        let dir = db.root.join("updates");
        let mut watch = changes::Watch::new(&dir);
        let started = Instant::now();
        loop {
            let revision = store::changes::Changes::read(&dir).revision();
            if frame["params"]["since"].is_null()
                || revision != since
                || started.elapsed() >= Duration::from_secs(5)
            {
                if watching_runtime {
                    return Ok(json!({"result":{"revision":revision,"offerRuntime":generation}}));
                }
                return Ok(json!({"result":revision}));
            }
            watch.wait();
        }
    }
    // Owner group writes keep the receipt beside the room, across hc calls
    // and listener lifetimes. They have no listener-owned subscriptions.
    if rooms::write_answers::tracks(method, &frame["params"]) {
        return Ok(json!({"result":call_owner(db, method, frame["params"].clone())?}));
    }
    // hc on Windows closes the entire exec job after this command exits.
    // A listener launched here would die with the job and leave a stale rendezvous.
    if cfg!(windows) || method.starts_with("bots.tools.") {
        let result = match method {
            "runtime.recovery" => runtime::recover_pending(db, runtime::pending(db)?)?,
            "worker.settings" => workers::set_preferences(db, &frame["params"])?,
            _ => call_owner(db, method, frame["params"].clone())?,
        };
        return Ok(json!({"result":result}));
    }
    // Use the same owner checks, recovery and response shaping as the local UI.
    let info = start(db)?;
    if let Some(expected)=frame.get("expectedOfferRuntime"){
        proposals::runtime_matches(expected,&info["offerRuntime"])?;
    }
    request_listener(&info, frame)
}

pub(crate) fn query_launch(db: &Store, mut params: V) -> Result<V> {
    rooms::verify_origin(db, &params)?;
    offers::owner(&params)?;
    params["expectedEnvironment"] = json!(servers::identity(db)?);
    params["expectedRoot"] = json!(db.root);
    let info = listener(db, false)?.context("今回の復旧を確認できません。実行先で Bots を開いてください")?;
    let reply = request_listener(&info, json!({
        "method":"agentSession.restartLaunchSettled", "params":params
    }))?;
    if let Some(error) = reply["error"].as_str() {
        bail!("{error}");
    }
    reply.get("result").cloned().context("復旧の応答を確認できません")
}

fn request_listener(info: &V, mut frame: V) -> Result<V> {
    let (mut socket,mut input)=connect_listener(info)?;
    let mut line=String::new();
    frame["id"] = json!(1);
    frame["stream"] = json!(false);
    writeln!(socket, "{frame}")?;
    loop {
        line.clear();
        ensure!(
            (&mut input).take(LIMIT as u64 + 1).read_line(&mut line)? > 0,
            "応答前に切断されました"
        );
        let v: V = serde_json::from_str(&line)?;
        if v["id"] == 1 {
            return Ok(v);
        }
        if v.s("event") == "ping" {
            writeln!(socket, "pong")?;
        }
    }
}

#[cfg(test)]
pub(crate) fn inspect_profile_frame(db:&Store, frame:V)-> Result<V> {
    receive_frame(db,frame)
}

#[test]
fn profile_session_relay_rejected_before_dispatch() -> Result<()> {
    let path=env::temp_dir().join(uid());
    let routes=Arc::new(Mutex::new(Store::open(&path)?));
    let active=Arc::new(AtomicUsize::new(0));
    for method in ["machine.call","machine.callChecked"] {
        let (out,rx)=std::sync::mpsc::sync_channel(1);
        let job=Job{id:1,local_caller:Some("session".into()),method:method.into(),
            params:json!({"request":{"method":"bot.controls"}}),out};
        dispatch(job,active.clone(),routes.clone(),Probes::new())?;
        assert_eq!(active.load(Ordering::Relaxed),0);
        assert!(rx.try_recv()?.contains("所有者"));
    }
    drop(routes);
    fs::remove_dir_all(path)?;
    Ok(())
}

#[test]
fn peer_hosts_identical_waits_share_once_per_revision() -> Result<()> {
    let (out, rx) = std::sync::mpsc::sync_channel(2);
    let mut job = Job {
        id: 1,
        local_caller: None,
        method: "machine.call".into(),
        params: json!({}),
        out,
    };
    let key = uid();
    assert!(!join_watch(&key, &job)?);
    job.id = 2;
    assert!(join_watch(&key, &job)?);
    finish_watch(Some(&key), &Ok(json!("revision")));
    let v: V = serde_json::from_str(&rx.try_recv()?)?;
    assert_eq!(v, json!({"id":2,"result":"revision"}));
    assert!(!join_watch(&key, &job)?);
    finish_watch(Some(&key), &Err(anyhow!("offline")));
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn group_edit_machine_transport_marks_unreadable_replies_for_lookup() -> Result<()> {
    let tracked = json!({"method":"room.create","params":{"clientWriteId":"write"}});
    let plain = json!({"method":"room.create","params":{}});
    for error in [io::ErrorKind::UnexpectedEof, io::ErrorKind::TimedOut, io::ErrorKind::InvalidData] {
        let marked = group_reply::<V>(&tracked, Err(io::Error::from(error).into()));
        let body: V = serde_json::from_str(&packet(1, marked))?;
        assert_eq!(body["errorCode"], "remote_runtime_unavailable");
        let unmarked = group_reply::<V>(&plain, Err(io::Error::from(error).into()));
        let body: V = serde_json::from_str(&packet(1, unmarked))?;
        assert!(body["errorCode"].is_null());
    }
    Ok(())
}

#[test]
fn chat_reopen_relay_preserves_owner_and_destination() -> Result<()> {
    let mut frame = json!({"method":"chat.reopen","destination":"host-b","params":{"chat":"same-id",
        "bot":"bot","expectedEnvironment":"host-b","expectedRoot":"/pod","expectedCreated":12,"expectedKind":"chat"}});
    check_relay(&frame)?;
    for method in ["chat.close", "chat.batch-close", "bots.chats.close"] {
        frame["method"] = json!(method);
        assert!(check_relay(&frame).is_err());
    }
    frame["method"] = json!("chat.reopen");
    for key in ["expectedEnvironment","expectedRoot","bot","chat"] {
        let mut missing = frame.clone();
        missing["params"][key] = V::Null;
        assert!(check_relay(&missing).is_err());
    }
    frame["params"]["callerSessionId"] = json!("same-id");
    assert!(check_relay(&frame).is_err());
    frame["params"]["callerSessionId"] = V::Null;
    frame["destination"] = json!("host-a");
    assert!(check_relay(&frame).is_err());
    Ok(())
}

#[test]
fn host_relay_owner_and_destination() -> Result<()> {
    for method in ["peer.accept","peer.status","peer.mailPull","peer.mailAck"] {
        let frame=json!({"method":method,"destination":"west","params":{"requestId":"msg_0123456789ab",
            "expectedEnvironment":"west","expectedRoot":"/west"}});
        check_relay(&frame)?;
        for name in ["phone","agentId","shareViewer","pairedDeviceId","pluginId","teammateId"] {
            let mut outer=frame.clone();
            outer[name]=json!(true);
            assert!(check_relay(&outer).is_err());
            let mut inner=frame.clone();
            inner["params"][name]=json!(true);
            assert!(check_relay(&inner).is_err());
        }
    }
    let owner = json!({"method":"bots.offer.answer","agent":false,"destination":"b",
        "params":{"expectedEnvironment":"b","expectedRoot":"/b","sessionId":"home"}});
    check_relay(&owner)?;
    for key in ["agent","callerSessionId","botToken","localCaller","shared","plugin"] {
        let mut frame=owner.clone();
        frame["params"][key]=json!(true);
        assert!(check_relay(&frame).is_err());
    }
    let mut changed=owner.clone();
    changed["destination"]=json!("c");
    assert!(check_relay(&changed).is_err());
    check_relay(&json!({"method":"orchestration.send","params":{"files":[]}}))?;
    check_relay(&json!({"method":"bots.request.outcome","params":{"message":"1"}}))?;
    for frame in [
        json!({"method":"orchestration.send","params":{"files":["a"]}}),
        json!({"method":"local.mail","params":{"images":["b"]}}),
        json!({"method":"orchestration.ask","params":{"attachments":["c"]}}),
        json!({"method":"bots.request.outcome","agent":true,"params":{"message":"1"}}),
        json!({"method":"bots.request.outcome","params":{"callerSessionId":"agent"}}),
        json!({"method":"profile","agent":true,"params":{"requesterRoutes":true}}),
        json!({"method":"bots.roster","params":{"allComputers":true}}),
        json!({"method":"orchestration.send","params":{"on":"next"}}),
        json!({"method":"orchestration.send","params":{"onClient":"next"}}),
        json!({"method":"peer.identity","params":{"mailRecipient":{}}}),
        json!({"method":"peer.accept","destination":"b","params":{"kind":"mail","shared":"other"}}),
        json!({"method":"peer.status","destination":"b","params":{"requestId":"msg_012345678901","expectedEnvironment":"c"}}),
    ] {assert!(check_relay(&frame).is_err());}
    Ok(())
}

#[test]
fn queue_machine_route() -> Result<()> {
    for method in ["chat.sendChecked","chat.sendReferenced","chat.queue"] {
        let p=json!({"machine":"test","request":{"method":method}});
        let response=|ok,raw:&[u8]|->Result<V>{Ok(serde_json::from_str(&packet(9,exec_response(&p,ok,raw,b"")))? )};
        for ok in [true,false] {
            assert_eq!(response(ok,b"{")?["errorCode"],"remote_runtime_unavailable");
            assert_eq!(response(ok,b"")?["errorCode"],"remote_runtime_unavailable");
            let denied=response(ok,br#"{"error":"denied"}"#)?;
            assert_eq!(denied["error"],"denied");
            assert!(denied["errorCode"].is_null());
        }
        assert_eq!(response(true,br#"{"result":{"message":1}}"#)?["result"]["message"],1);
    }
    for method in ["chat.queue","stop","message.retry","limit.schedule","limit.cancel"] {
        let mut frame=json!({"method":method,"destination":"h1","params":{"botId":"same","expectedChat":{},
            "expectedRoot":"/h1","expectedEnvironment":"h1"}});
        check_relay(&frame)?;
        frame["params"]["expectedEnvironment"]=json!("h2");
        assert!(check_relay(&frame).is_err());
        frame["params"]["expectedEnvironment"]=json!("h1");
        frame["params"]["callerSessionId"]=json!("foreign");
        assert!(check_relay(&frame).is_err());
        frame["params"]["callerSessionId"]=V::Null;
        frame["params"]["expectedRoot"]=V::Null;
        assert!(check_relay(&frame).is_err());
    }
    check_relay(&json!({"method":"stop","params":{"botId":"w","workerTurn":{},"expectedRoot":"/h","expectedEnvironment":"h"}}))?;
    Ok(())
}


#[test]
fn tool_route_scopes_follow_connection() -> Result<()> {
    let one=Probes::new();
    let two=Probes::new();
    let mut p=json!({"request":{"method":"bots.tools.problems","destination":"A","params":{
        "botId":"b","expectedEnvironment":"A","expectedRoot":"root","_probeClient":"forged","_probeActor":"who"}}});
    check_relay(&p["request"])?;
    one.bind(&mut p)?;
    let first=p["request"]["params"]["_probeClient"].clone();
    assert_ne!(first,"forged");
    assert!(p["request"]["params"]["_probeActor"].is_null());
    two.bind(&mut p)?;
    assert_ne!(p["request"]["params"]["_probeClient"],first);
    p["request"]["method"]=json!("bots.tools.cancelProblems");
    one.bind(&mut p)?;
    assert_eq!(p["request"]["params"]["_probeClient"],first);
    let first_ended=one.waiting.lock().unwrap().take().unwrap();
    assert_eq!(first_ended.values().next().unwrap()["request"]["params"]["_probeClient"],first);
    assert!(one.bind(&mut p).is_err());
    assert_eq!(two.waiting.lock().unwrap().take().unwrap().len(),1);
    p["request"]["method"]=json!("host.tools");
    check_relay(&p["request"])?;
    p["request"]["destination"]=json!("B");
    assert!(check_relay(&p["request"]).is_err());
    assert!(check_relay(&json!({"method":"host.tools","params":{}})).is_err());
    Ok(())
}


#[test]
fn connector_owner_boundary() -> Result<()> {
    for method in ["bots.connection.set","bots.github.reply","bots.github.state","bots.connectors.list","bots.links.unlink"] {
        let frame=json!({"method":method,"destination":"first","params":{"expectedRoot":"/work","expectedEnvironment":"first"}});
        check_relay(&frame)?;
        let mut manual=frame.clone();
        manual.as_object_mut().unwrap().remove("destination");
        check_relay(&manual)?;
        for key in ["expectedRoot","expectedEnvironment"] {
            let mut incomplete=manual.clone();
            incomplete["params"].as_object_mut().unwrap().remove(key);
            assert!(check_relay(&incomplete).is_err());
        }
        let mut invalid=frame.clone();
        invalid["destination"]=json!("second");
        assert!(check_relay(&invalid).is_err());
        for key in ["callerSessionId","agent","botToken","shared","plugin","teammate","agentId","phone","pairedDeviceId","shareViewer"] {
            invalid=frame.clone();
            invalid["params"][key]=json!("other");
            assert!(check_relay(&invalid).is_err());
        }
    }
    for name in ["bots.connectors","bots.connector.offer","connector.reply"] {
        assert!(check_relay(&json!({"method":name})).is_err());
    }
    Ok(())
}
