//! Worker commands use the same durable mutations as the desktop.
//! No host selection or implicit retry may change where an assignment runs.
use super::*;

const START: &str = "orchestration.workerStart";
const SEND: &str = "orchestration.send";

pub(super) fn automatic_message(db:&Store,c:&V)->Result<i64>{
    let rows=db.rows("SELECT m.id FROM messages m JOIN chats c ON c.id=m.chat
        JOIN bots b ON b.id=c.bot WHERE c.id=? AND c.token=? AND c.kind IN ('home','chat')
        AND b.delegate=1 AND c.cwd IN (b.home,b.project) AND m.delivery='running'
        AND m.role IN ('owner','copy','automation') AND m.purpose IS NOT 'task'
        AND NOT EXISTS(SELECT 1 FROM workspaces WHERE chat=c.id)
        AND NOT EXISTS(SELECT 1 FROM messages other WHERE other.chat=c.id
            AND other.delivery='running' AND other.id<>m.id)",params![c["id"],c["token"]])?;
    ensure!(rows.len()==1 && provider::settings(c,&db.bot(c.s("bot"))?,&V::Null)["permission"]!="read",
        "自動委任できません。会話内で提案して所有者の承認を受けてください");
    Ok(rows[0].n("id"))
}

pub(super) fn bind_helper(db:&Store, caller:&V, p:&mut V)->Result<()> {
    let ticket=workers::helpers::automatic(db,caller,p)?;
    p["_delegationMessage"]=ticket["message"].clone();
    p["_helperTurn"]=ticket;
    Ok(())
}

pub(super) fn authorize(db: &Store, op: &str, p: &mut V, claim: &str) -> Result<()> {
    // A peer dispatchShow returns the same record as workerShow.
    if matches!(op, "orchestration.workerRead" | "orchestration.workerShow")
        || op == "orchestration.dispatchShow"
            && (p.s("dispatch").starts_with("peer:") || p.s("id").starts_with("peer:"))
    {
        let id = claim.split_once('.').context("会話を確認してください")?.0;
        let actor = db.chat(id)?;
        ensure!(arguments::session_claim(&actor).as_deref()==Some(claim)
            && actor["bot"].is_string() && actor.n("pid")>0, "実行中の会話から操作してください");
        db.ready(&actor)?;
        bind_chat_actor(db, &actor, p)?;
        ensure!(arguments::worker_parent(db,p)?.as_ref()==Some(&actor["id"]),
            "別の会話の Worker です");
        p["chat"] = actor["id"].clone();
        ensure!(runtime::terminal(&actor)?, "実行中の会話から操作してください");
        return Ok(());
    }
    if op == "orchestration.approvalAnswer" && p["dispatch"].is_string() && p["reason"].is_string()
    {
        let caller = profile_cli::caller(db, claim)?;
        ensure!(
            matches!(p.s("decision"), "allow" | "deny")
                && p["answers"].is_null()
                && p["alternative"].is_null()
                && !p.yes("forSession"),
            "セッション中の許可や質問への回答は所有者が行ってください"
        );
        p.field("reason", 4000)?;
        for key in ["from", "chat", "callerSessionId"] {
            ensure!(
                p[key].is_null() || arguments::chat(db, p.s(key))? == caller["id"],
                "別の会話からは操作できません"
            );
        }
        p["from"] = caller["id"].clone();
        p["chat"] = caller["id"].clone();
        p["_coordinatorAgent"] = json!(true);
        return Ok(());
    }
    ensure!(
        !["worker.", "item.", "run.", "gate."]
            .iter()
            .any(|prefix| op.starts_with(prefix))
            && !matches!(
                op,
                "stop"
                    | "approval.answer"
                    | "orchestration.approvalAnswer"
                    | "local.run"
                    | "local.run-stop"
                    | "local.mail"
                    | "local.open"
                    | "local.task"
                    | "orchestration.coordinatorStart"
                    | "orchestration.coordinatorStop"
                    | "orchestration.partyOpen"
                    | "local.worker"
                    | "local.acks"
                    | "local.dockStop"
                    | "local.workerStop"
                    | "local.bind"
                    | "local.progress"
                    | "local.dispatch"
                    | "orchestration.workerDockStop"
                    | "orchestration.workerDockAcknowledge"
                    | "orchestration.workerKeepOpen"
                    | "orchestration.workerTranscript"
                    | "orchestration.workerRetain"
                    | "orchestration.workerRelease"
                    | "orchestration.workerStop"
                    | "orchestration.workerAbandon"
                    | "orchestration.reset"
                    | "peer.stopWorker"
                    | "peer.delegate"
                    | "peer.accept"
                    | "peer.respond"
            ),
        "この操作は所有者が行ってください"
    );
    if !matches!(
        op,
        START
            | SEND
            | "orchestration.requestShow"
            | "orchestration.taskUpdate"
            | "orchestration.runCreate"
            | "orchestration.runUse"
            | "orchestration.gateCreate"
            | "orchestration.gateResolve"
            | "orchestration.taskCreate"
            | "orchestration.dispatch"
    ) {
        return Ok(());
    }
    ensure!(p.is_null() || p.is_object(), "引数を確認してください");
    let (id, _) = claim.split_once('.').context("会話を確認してください")?;
    let caller = db.chat(id)?;
    ensure!(
        arguments::session_claim(&caller).as_deref() == Some(claim)
            && caller.n("pid") > 0
            && runtime::terminal(&caller)?,
        "実行中の会話から操作してください"
    );
    db.ready(&caller)?;
    for field in [
        "from",
        "callerTerminalHandle",
        "senderPaneKey",
        "callerSessionId",
    ] {
        ensure!(
            p[field].is_null() || arguments::chat(db, p.s(field))? == id,
            "別の会話からは操作できません"
        );
    }
    if op == SEND {
        ensure!(["files","attachments","images"].iter().all(|key|p[*key].is_null()),
            "添付は所有者が選択してください");
        p["_mailActor"]=json!(hash(caller.s("token")));
    }
    if op == "orchestration.runUse" {
        let run = p.get("id").unwrap_or(&p["run"]);
        ensure!(
            db.has("SELECT 1 FROM runs WHERE id=? AND chat=?", params![run, id])?,
            "計画の引継ぎは本人が操作してください"
        );
    }
    if op == "orchestration.dispatch" {
        ensure!(
            !p.yes("delegate"),
            "Worker の起動は会話から提案してください"
        );
    }
    if op == START && caller["kind"]=="worker" {
        bind_helper(db,&caller,p)?;
    } else if op == START {
        p["_delegationMessage"]=json!(automatic_message(db,&caller)?);
        let bot = db.bot(caller.s("bot"))?;
        ensure!(
            bot.yes("delegate")
                && matches!(caller.s("kind"), "home" | "chat")
                && (caller["cwd"] == bot["home"] || caller["cwd"] == bot["project"])
                && (p["on"].is_string() || matches!(p.s("worktree"), "" | "current") && p["repo"].is_null())
                && ["terminal", "cwd", "retryOf"]
                    .iter()
                    .all(|key| p[key].is_null()),
            "Worker の起動を会話内の操作から提案して所有者の承認を受けてください"
        );
    }
    if caller["kind"] == "worker" {
        ensure!(
            op == SEND || op == START
                || op == "orchestration.requestShow"
                || op == "orchestration.taskUpdate"
                    && p["note"].is_string()
                    && p["status"].is_null(),
            "調整役から操作してください"
        );
    }
    p["from"] = json!(id);
    Ok(())
}

pub(super) fn parse(command: &str, args: &[String]) -> Result<(&'static str, V, bool)> {
    if matches!(command, "ask" | "inbox" | "check") {
        return mail::cli::read(command, args);
    }
    let launch = command == "worker-start";
    let mut p = json!({});
    let mut keep = false;
    let mut flags = args.iter();
    while let Some(flag) = flags.next() {
        let name = flag
            .strip_prefix("--")
            .context("オプションを確認してください")?;
        if (launch || matches!(command,"send"|"reply")) && matches!(name,"json"|"full") {continue;}
        if command=="send" && name=="interrupt" {
            ensure!(p["interrupt"].is_null(),"--interrupt が重複しています");
            p["interrupt"]=json!(true);
            continue;
        }
        if command=="reply" {
            ensure!(matches!(name,"from"|"id"|"body"|"body-file"|"run"|"request-id"|"retry-request"),
                "返信は元の相手に送ります。宛先や --on は指定できません");
        }
        if launch && name == "keep-open" {
            keep = true;
            continue;
        }
        let value = flags.next().context("オプションに値が必要です")?;
        ensure!(
            !value.trim().is_empty() && !value.starts_with("--"),
            "空のオプションは利用できません"
        );
        let field = match name {
            "from" | "request-id" | "retry-request" => match name {
                "request-id" => "requestId",
                "retry-request" => "retryRequest",
                _ => "from",
            },
            "run" | "task" | "spec" | "parent" | "deps" | "agent" | "model" | "effort" | "worktree"
            | "terminal" | "repo" | "name" | "setup" | "comment"
                if launch =>
            {
                name
            }
            "spec-file" if launch => "specFile",
            "on" | "environment" if launch => name,
            "task-title" if launch => "taskTitle",
            "display-name" if launch => "displayName",
            "item" if launch => "origin",
            "for" if launch => "forQuestion",
            "base-branch" if launch => "baseBranch",
            "timeout-ms" if launch => "timeoutMs",
            "retry-of" if launch => "retryOf",
            "id"|"run" if command=="reply"=>name,
            "on" | "to" | "chat" | "item" | "priority" | "run" | "delivery" if command=="send"=>name,
            "for" if command=="send"=>"forQuestion",
            "dispatch-id" if command=="send"=>"dispatch",
            "task-id" if command=="send"=>"task",
            "body-file" if matches!(command,"send"|"reply")=>"bodyFile",
            "on-client" if command=="send"=>"onClient",
            "thread-id" if command=="send"=>"threadId",
            "file" if command=="send"=>{
                if p["files"].is_null(){p["files"]=json!([]);}
                p["files"].as_array_mut().unwrap().push(json!(value));
                continue;
            }
            "type" | "subject" | "body" | "payload" | "outcome" | "dispatch" | "task"
                if !launch =>
            {
                name
            }
            _ => bail!("この操作で使えないオプションです　{flag}"),
        };
        ensure!(p[field].is_null(), "オプションが重複しています　{flag}");
        p[field] = match field {
            "origin" => json!(format!("bot-item:{value}")),
            "timeoutMs" => {
                let n = value.parse::<i64>()?;
                ensure!(
                    n > 0 && n <= i32::MAX as i64 - 50_000,
                    "起動待ち時間は正の整数で指定してください"
                );
                json!(n)
            }
            _ => json!(value),
        };
    }
    if launch {
        ensure!(p["environment"].is_null() || p["environment"]=="local",
            "コマンドは --environment local、別ホストの Worker は --on で指定してください");
        p.as_object_mut().unwrap().remove("environment");
        if !p["on"].is_null() {
            ensure!(!keep,"別ホストでの保持は実行先で指定してください");
            peer::launch::validate(&p)?;
        }
        if let Some(path)=p["specFile"].as_str() {
            ensure!(p["task"].is_null() && p["spec"].is_null(), "--spec-file と --task、--spec は併用できません");
            p["spec"]=json!(read_spec(path)?);
            p.as_object_mut().unwrap().remove("specFile");
        }
        return Ok((START, p, keep));
    }
    if !p["bodyFile"].is_null() {
        ensure!(p["body"].is_null(), "--body と --body-file は併用できません");
        p["body"] = json!(mail::cli::body(p.s("bodyFile"))?);
        p.as_object_mut().unwrap().remove("bodyFile");
    }
    if command=="reply" {
        p.field("id",128)?;
        p.field("body",32000)?;
        return Ok(("orchestration.reply",p,false));
    }
    if command=="send" && (!p["on"].is_null() || !p["onClient"].is_null()) {
        p.field("to",256)?;
        peer::messages::check_fields(&p)?;
        ensure!(p["outcome"].is_null(),"別ホストへの完了報告はできません");
        return Ok((SEND,p,false));
    }
    if command=="send" && !matches!(p.s("type"),"worker_done"|"heartbeat") {
        p.field("subject",1000)?;
        ensure!(["outcome","task","dispatch"].iter().all(|key|p[*key].is_null()),
            "完了と進捗の報告だけで派遣の番号を指定できます");
        if let Some(raw)=p["payload"].as_str() {serde_json::from_str::<V>(raw)?;}
        if p["files"].is_array(){
            ensure!(p["item"].is_string() && p.s("to").split_once(':').is_some_and(|(prefix,_)|prefix.eq_ignore_ascii_case("bot")),
                "ファイルは --to bot:名前 と --item を指定して添付してください");
        }
        if let Some(files)=p["files"].as_array_mut() {
            for file in files {
                *file=json!(std::path::absolute(file.as_str().context("ファイル名を確認してください")?)?);
            }
        }
        ensure!(p["destinationChat"].is_null() && (p["chat"]!="new" || matches!(p.s("type"),"question"|"handoff")),
            "--chat new には --type question または handoff を指定してください");
        return Ok((SEND,p,false));
    }
    ensure!(["chat","item","files","forQuestion","interrupt","delivery"].iter().all(|key|p[*key].is_null()),
        "報告の配信方法を確認してください");
    let kind = match command {
        "heartbeat" => "heartbeat",
        "worker-done" => "worker_done",
        _ if p["type"] == "heartbeat" => "heartbeat",
        _ if p["type"] == "worker_done" => "worker_done",
        _ => bail!("heartbeat または worker_done を指定してください"),
    };
    ensure!(
        p["type"].is_null() || p["type"] == kind,
        "報告の種類が一致しません"
    );
    p["type"] = json!(kind);
    let mut payload: V = if let Some(value) = p["payload"].as_str() {
        serde_json::from_str(value)?
    } else {
        json!({})
    };
    ensure!(payload.is_object(), "報告には JSON オブジェクトが必要です");
    for (key, field) in [
        ("dispatch", "dispatchId"),
        ("task", "taskId"),
        ("outcome", "outcome"),
    ] {
        if !p[key].is_null() {
            ensure!(
                payload[field].is_null() || payload[field] == p[key],
                "報告の内容が一致しません"
            );
            payload[field] = p[key].take();
        }
    }
    if kind == "worker_done" {
        p.field("body", 32000)?;
        p["waitForLifecycleSettlement"] = json!(true);
    } else {
        ensure!(
            payload["outcome"].is_null(),
            "経過報告に完了状態は指定できません"
        );
    }
    if p["subject"].is_null() {
        p["subject"] = json!(kind);
    }
    p["payload"] = json!(payload.to_string());
    Ok((SEND, p, false))
}

fn verify_report(db: &Store, p: &V, result: &V) -> Result<bool> {
    let payload: V = serde_json::from_str(p.s("payload"))?;
    let d = db
        .rows(
            "SELECT d.*,i.run,i.result,t.status FROM dispatches d JOIN items i ON i.id=d.item
        JOIN task_list t ON t.id=i.id WHERE d.id=? AND d.item=? AND d.ended IS NOT NULL",
            params![payload["dispatchId"], payload["taskId"]],
        )?
        .pop();
    let Some(d) = d else { return Ok(false) };
    let report: V = serde_json::from_str(d.s("report_data")).unwrap_or_default();
    let task: V = serde_json::from_str(d.s("result")).unwrap_or_default();
    let failed = payload["outcome"] == "failed";
    let facts:V=serde_json::from_str(d.s("start_facts")).unwrap_or_default();
    let task_matches=if d["run"].is_null() || !facts.yes("directStart") {
        result.yes("settled")
    } else {
        d["status"] == if failed { "failed" } else { "completed" } && task==report
    };
    Ok(task_matches
        && d["worker"] == arguments::chat(db, p.s("from"))?
        && d["state"] == if failed { "failed" } else { "reported" }
        && (report["messageId"] == result["message"]
            || report["messageId"].to_string() == result["messageId"])
        && report["body"] == p["body"]
        && report["outcome"] == payload["outcome"]
        && report["subject"] == p["subject"])
}

pub(super) fn run(db: &Store, command: &str, args: &[String], claim: Option<&str>) -> Result<V> {
    ensure!(claim.is_none() || !args.iter().any(|arg| matches!(&**arg,"--body-file"|"--file")),
        "会話からの送信では所有者のファイルを指定できません");
    ensure!(claim.is_none() || !args.windows(2).any(|pair| pair[0]=="--spec-file" && pair[1]!="-"),
        "会話から依頼文を渡すには --spec-file - と標準入力を使ってください");
    let (op, mut p, keep) = parse(command, args)?;
    if matches!(command,"ask"|"inbox"|"check") {
        return call_local(db,op,p,claim);
    }
    if p["from"].is_null()
        && let Some((id, _)) = claim.and_then(|s| s.split_once('.'))
    {
        p["from"] = json!(id);
    }
    p.field("from", 300)?;
    ensure!(!keep || claim.is_none(), "保持は所有者が指定してください");
    let replay = p["retryRequest"].is_string();
    let key = p["requestId"]
        .as_str()
        .or(p["retryRequest"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    p["requestId"] = json!(key);
    let done = p["type"] == "worker_done";
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut delay = Duration::from_secs(1);
    let mut receipt = loop {
        match call_local(db, op, p.clone(), claim) {
            Ok(result) => break result,
            Err(error) => {
                let busy = error
                    .downcast_ref::<rusqlite::Error>()
                    .and_then(|e| e.sqlite_error_code())
                    .is_some_and(|code| {
                        matches!(
                            code,
                            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                        )
                    });
                let timeout = error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::TimedOut);
                if replay || !(busy || timeout) {
                    return Err(error);
                }
                // The CLI talks to this store directly. Never look for a matching
                // numeric dispatch or request in a different store.
                let mut lookup = json!({"request":key,"from":p["from"]});
                mail::address(db, &mut lookup, "from")?;
                let saved = mail::lookup(db, &lookup)?;
                if saved["requestId"] == key && saved["method"] == op {
                    if saved["state"] == "completed"
                        && saved["receipt"]["mutation"]["requestId"] == key
                    {
                        // Replay through normal validation to check the input hash.
                        let mut check = p.clone();
                        check["retryRequest"] = json!(key);
                        break call_local(db, op, check, claim)?;
                    }
                    if saved["state"] == "pending" {
                        bail!(
                            "operation_unknown: 依頼 {key} を再送せず requestShow を確認してください。{}",
                            saved.s("next")
                        );
                    }
                }
                if !done || timeout || Instant::now() + delay >= deadline {
                    return Err(
                        error.context(format!("依頼 {key} を requestShow で確認してください"))
                    );
                }
                thread::sleep(delay);
                if Instant::now() >= deadline {
                    return Err(error);
                }
                delay = (delay * 2).min(Duration::from_secs(15));
            }
        }
    };
    if done {
        ensure!(
            verify_report(db, &p, &receipt).unwrap_or(false),
            "operation_unknown: 完了を確認できません。別の報告を送らず、委任を照会して --retry-request {key} で同じ報告を確認してください"
        );
    }
    if op == START && receipt["state"] == "ready" && (keep || receipt.yes("keepOpenByDefault")) {
        let retain = json!({"dispatch":receipt["dispatchId"],"requestId":format!("keep/{key}")});
        match call_local(db, "orchestration.workerRetain", retain, claim) {
            Ok(_) => receipt["keepOpen"] = json!(true),
            Err(err) if keep => bail!(
                "not_kept_open: 起動済みです。委任 {} の保持に失敗しました。{err}",
                receipt.s("dispatchId")
            ),
            Err(_) => {}
        }
    }
    Ok(receipt)
}

// Same transport budget as the inline spec. Decode the caller's bytes before
// calculating the durable request hash. File paths never cross a host boundary.
pub(crate) const SPEC_LIMIT: usize = 20_000 * 64 - 4 * 16_384;

pub(super) fn read_spec(path: &str) -> Result<String> {
    if path == "-" {
        use std::io::IsTerminal;
        ensure!(!std::io::stdin().is_terminal(),"--spec-file - には標準入力で依頼文を渡してください");
        return decode_spec(std::io::stdin().lock());
    }
    ensure!(fs::metadata(path)?.is_file(), "通常のファイルを指定してください");
    decode_spec(fs::File::open(path)?)
}

fn decode_spec(reader: impl std::io::Read) -> Result<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    reader.take((SPEC_LIMIT * 2 + 3) as u64).read_to_end(&mut bytes)?;
    ensure!(!bytes.starts_with(&[0xff,0xfe,0,0]) && !bytes.starts_with(&[0,0,0xfe,0xff]),
        "UTF-32 の依頼文は UTF-8 で保存してください");
    let spec = if bytes.starts_with(&[0xff,0xfe]) || bytes.starts_with(&[0xfe,0xff]) {
        ensure!(bytes.len()%2==0, "UTF-16 の依頼文を確認してください");
        let units = bytes[2..].chunks_exact(2).map(|b| {
            if bytes[0]==0xff { u16::from_le_bytes([b[0],b[1]]) }
            else { u16::from_be_bytes([b[0],b[1]]) }
        }).collect::<Vec<_>>();
        String::from_utf16(&units)?
    } else {
        String::from_utf8(bytes.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(&bytes).to_vec())?
    };
    text(&spec, SPEC_LIMIT)?;
    Ok(spec)
}
