//! Local addresses, delivery and receipts. Waits run outside SQLite transactions.
use super::*;
pub(super) mod cards;
pub(super) mod cli;
pub(crate) mod creator;
pub(super) mod delivery;
pub(crate) mod later;
mod legacy;
pub(super) mod reply;
pub(super) mod requests;
mod routing;
pub(super) mod wait;
const TYPES: &[&str] = &[
    "status",
    "dispatch",
    "worker_done",
    "merge_ready",
    "escalation",
    "handoff",
    "decision_gate",
    "question",
    "heartbeat",
];

fn resolve(db: &Store, v: &str) -> Result<V> {
    if let Some(id) = v.strip_prefix("dispatch:") {
        let row = db.one(
            "SELECT coalesce(worker,recipient) AS id FROM dispatches WHERE id=?",
            [id.parse::<i64>()?],
        )?;
        ensure!(row["id"].is_string(), "宛先がまだ決まっていません");
        return Ok(row["id"].clone());
    }
    if let Some(id) = v.strip_prefix("run:") {
        return Ok(
            db.one("SELECT chat FROM runs WHERE id=?", [id.parse::<i64>()?])?["chat"].clone(),
        );
    }
    if let Some(name) = routing::name(v) {
        return routing::bot(db,name,false);
    }
    arguments::chat(db, v)
}
pub fn address(db: &Store, p: &mut V, field: &str) -> Result<()> {
    if let Some(v) = p[field].as_str() {
        let id = resolve(db, v)?;
        ensure!(
            p["chat"].is_null() || id == p["chat"],
            "宛先と会話が一致しません"
        );
        if let Some(r) = v.strip_prefix("run:") {
            let n = r.parse::<i64>()?;
            ensure!(p["run"].is_null() || p["run"] == n, "Run が一致しません");
            p["run"] = json!(n);
        }
        p["chat"] = id;
    }
    Ok(())
}
fn accepted_dispatch(db:&Store, key:&str) -> Result<Option<i64>> {
    Ok(db.rows("SELECT id FROM dispatches WHERE json_valid(start_facts)
        AND json_extract(start_facts,'$.requestId')=? ORDER BY id DESC LIMIT 1", [key])?.pop().map(|d| d.n("id")))
}
fn redact_run(op:&str,value:&mut V) {
    if matches!(op,"orchestration.runCreate"|"orchestration.runUse"|"orchestration.runShow"|"orchestration.runCurrent") {
        for key in ["run","current"] {
            if let Some(row)=value.get_mut(key).and_then(V::as_object_mut){
                for field in ["home_database","coordinator_pane_key","coordinator_orca_session_id","coordinator_orca_session_id_generation"]{
                    row.remove(field);
                }
            }
        }
    }
}
pub fn lookup(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db,p)?;
    let key = p.field("request", 256)?;
    let Some(mut row)=db.rows("SELECT request_id AS requestId,method,created AS createdAt,updated AS updatedAt,receipt
        FROM mutations WHERE request_id=?1 AND (?2 IS NULL OR EXISTS(
            SELECT 1 FROM mutation_callers c WHERE c.request=request_id AND c.caller=?2))",
        params![key,p["chat"]])?.pop() else {
        return Ok(json!({"requestId":key,"state":"absent","interpretation":"記録がありません。未実行かどうかは分かりません。"}));
    };
    if let Some(data) = row["receipt"].as_str() {
        let mut saved = serde_json::from_str(data).unwrap_or_default();
        redact_run(row.s("method"),&mut saved);
        row["receipt"]=saved;
        row["state"] = json!("completed");
        row["interpretation"] = json!("処理済みです。同じ依頼 ID で結果を取得できます。");
    } else {
        if row["method"] == "orchestration.workerStart" && let Some(d) = accepted_dispatch(db,key)? {
            row["dispatchId"] = json!(d.to_string());
            row["taskId"]=json!(db.one("SELECT item FROM dispatches WHERE id=?",[d])?.n("item").to_string());
            row["next"] = json!(format!("workerShow で委任 {d} の状態を確認してください"));
        }
        row["state"] = json!("pending");
        row["interpretation"] =
            json!("受付済みです。重複を避けるため新しい依頼 ID は使わないでください。");
    }
    Ok(row)
}
pub fn outcome(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db,p)?;
    ensure!(p["onClient"].is_null() || p["onClient"]==false,"別の端末の受信結果は取得できません");
    let public=!p["messageId"].is_null();
    if p.s("message").starts_with("msg_") {
        if public && !db.has("SELECT 1 FROM peer_questions q JOIN messages m ON m.id=q.post
            WHERE q.request=? AND m.purpose='remote-mail'", params![p["message"]])? {
            return Ok(json!({"outcome":null,"answer":null,"mailIds":[],"chatId":null}));
        }
        return peer::messages::outcome(db,p);
    }
    let mid = p.n("message");
    if public && !db.has("SELECT 1 FROM mail_requests WHERE message=?",[mid])? {
        return Ok(json!({"outcome":null,"answer":null,"mailIds":[],"chatId":null}));
    }
    let Some(mut request) = db
        .rows(
            "SELECT * FROM messages WHERE id=? AND role IN ('notice','peer')",
            [mid],
        )?
        .pop()
    else {
        let saved=db.rows("SELECT nullif(outcome,'') AS outcome FROM mail_requests WHERE message=?1 AND (?2 IS NULL OR source=?2 OR target=?2)",params![mid,p["chat"]])?
            .pop().unwrap_or_default();
        return Ok(json!({"outcome":saved["outcome"],"answer":null,"mailIds":[],"chatId":null}));
    };
    ensure!(
        p["chat"].is_null() || request["source"] == p["chat"] ||
            request["chat"] == p["chat"] && db.has("SELECT 1 FROM chat_messages WHERE id=?",[mid])?,
        "別の依頼です"
    );
    context::input::for_output(&mut request)?;
    let mut answers = db.rows(
        "SELECT * FROM messages WHERE reply_to=?1 AND chat=?2 AND role IN ('answer','failure')
         AND (mail_thread IS NULL OR mail_thread=coalesce(?3,CAST(?1 AS TEXT))) ORDER BY id",
        params![mid,request["source"],request["mail_thread"]],
    )?;
    for row in &mut answers {
        context::input::for_output(row)?;
    }
    let fold=db.has("SELECT 1 FROM mail_requests r JOIN messages m ON r.outgoing=m.id WHERE r.message=?
        AND m.card IS NOT NULL AND json_type(m.card,'$.botRequest')='object'",[mid])?;
    let ids=if fold{answers.iter().map(|a|a.n("id").to_string()).collect::<Vec<_>>()}else{vec![]};
    let answer=answers.iter().rev().find(|a|a["role"]=="answer");
    if public {
        let status=if request["outcome"]=="" {V::Null}else{request["outcome"].clone()};
        return Ok(json!({"outcome":status,"answer":answer.map(|m|&m["body"]),"mailIds":ids,
            "chatId":request["chat"],"delivered":true}));
    }
    // A waiting Worker resumes on the recorded first answer. Later replies
    // are separate mail, while a Bot card presents the latest actual reply.
    let first=db.rows("SELECT first_answer FROM worker_questions WHERE message=? AND first_answer IS NOT NULL",[mid])?.pop();
    let answer=first.as_ref().and_then(|q|answers.iter().find(|a|a["id"]==q["first_answer"]))
        .or(answer).or_else(||answers.last());
    Ok(json!({"outcome":request["outcome"],"answer":answer.map(|m|&m["body"]),"mailIds":ids,
        "chatId":request["chat"],"request":request,"answers":answers,"delivered":true}))
}
pub fn location(db: &Store, p: &V) -> Result<V> {
    let c = db.chat(p.s("chat"))?;
    let cid = c.s("id");
    if let Some(ids) = p["messageIds"].as_array() {
        for id in ids {
            ensure!(
                db.has(
                    "SELECT 1 FROM messages WHERE id=? AND (chat=? OR source=?)",
                    params![id, cid, cid]
                )?,
                "別の会話のメッセージです"
            );
        }
    }
    // A session is still a chat while its provider owns a live hc pane.
    // Only an explicit terminal handle (or a terminal worker) targets that pane.
    let loc = if let Some(h) = c["address"].as_str()
        && (p["address"] == h
            || (c["kind"] == "worker"
                && !p.s("address").starts_with("orca_session_id:")
                && !p["sessionId"].is_string()))
    {
        json!({"kind":"terminal","handle":h})
    } else {
        json!({"kind":"chat","sessionId":cid,"botId":c["bot"],"worktreeId":format!("folder:{}",c.s("bot"))})
    };
    Ok(
        json!({"chat":cid,"paneKey":cid,"location":loc,"address":format!("chat:{cid}"),"orcaSessionId":format!("orca_session_id:{cid}"),"terminal":c["address"],"parent":c["parent"],"title":c["title"],"cwd":c["cwd"],"item":c["item"],"bot":c["bot"]}),
    )
}
fn wait_inbox(db: &Store, remaining: Duration) -> Result<()> {
    if let Some(wake) = &db.mail_wake {
        // Notifications come from the committed revision. Recheck as a fallback
        // for a lost filesystem notification or an out-of-process database edit.
        if let Err(std::sync::mpsc::RecvTimeoutError::Disconnected) =
            wake.recv_timeout(remaining.min(Duration::from_secs(2)))
        {
            bail!("受信待ちの接続が閉じました");
        }
    } else {
        thread::sleep(remaining.min(Duration::from_millis(100)));
    }
    Ok(())
}

// Prune completed automatic receipts only. A missing retry may have been
// evicted, so replay requests never create new work.
fn reserve(db: &Store, op: &str, key: &str, digest: &str, generated: bool, caller: &V) -> Result<bool> {
    db.tx(true, || reserve_within(db,op,key,digest,generated,caller))
}

fn reserve_within(db:&Store,op:&str,key:&str,digest:&str,generated:bool,caller:&V)->Result<bool> {
    let stamp = now();
    let insert = || {
        let created=db.exec("INSERT OR IGNORE INTO mutations(request_id,method,params_hash,created,updated,generated) VALUES(?1,?2,?3,?4,?4,?5)",
            params![key,op,digest,stamp,generated])?==1;
        if created && op.starts_with("orchestration.") && caller.is_string() {
            db.exec("INSERT INTO mutation_callers(request,caller) VALUES(?,?)",params![key,caller])?;
        }
        Ok(created)
    };
    if generated {
        db.exec(
            "DELETE FROM mutations WHERE generated=1 AND receipt IS NOT NULL AND updated < ?",
            [stamp - 30_i64 * 86_400_000],
        )?;
        let count = db
            .one("SELECT count(*) AS n FROM mutations WHERE generated=1", [])?
            .n("n");
        if count >= 10_000 {
            let removed = db.exec(
                "DELETE FROM mutations WHERE rowid IN (
                SELECT rowid FROM mutations WHERE generated=1 AND receipt IS NOT NULL
                ORDER BY updated,rowid LIMIT ?)",
                [count - 10_000 + 64],
            )?;
            ensure!(
                count - (removed as i64) < 10_000,
                "未完了の依頼が多すぎます。受付記録を確認してください"
            );
        }
    }
    insert()
}

// W102. This claim belongs to the same writer transaction as the new task,
// dispatch and initial receipt. A failed launch cannot leave a bare reservation.
pub(crate) fn reserve_start(db:&Store,p:&V)->Result<()> {
    let Some(digest)=p["_startReservation"]["digest"].as_str() else {return Ok(())};
    let method="orchestration.workerStart";
    let key=p.field("_mutation",256)?;
    ensure!(!db.conn.is_autocommit(),"委任の登録処理を確認してください");
    if !reserve_within(db,method,key,digest,p["_startReservation"].yes("generated"),&p["chat"])? {
        ensure!(db.has("SELECT 1 FROM mutations WHERE request_id=? AND method=? AND params_hash=?",
            params![key,method,digest])?, "request_mismatch: 依頼 ID を別の処理には使えません");
        bail!("operation_unknown: 受付済みです。再送せず依頼の状態を確認してください");
    }
    Ok(())
}

// Separate a pure inbox read and a dispatch preview from a change. These
// methods share the durable request contract at both local transports.
fn durable(op: &str, p: &V) -> bool {
    match op {
        "orchestration.check" => {
            p["ack"].is_string() || !(p.yes("peek") || p.yes("all") || p["unread"] == false)
        }
        "orchestration.dispatch" => !p.yes("dryRun"),
        "orchestration.runCreate"
        | "orchestration.runUse"
        | "orchestration.taskCreate"
        | "orchestration.taskUpdate"
        | "orchestration.gateCreate"
        | "orchestration.gateResolve"
        | "orchestration.send"
        | "orchestration.reply"
        | "orchestration.ask"
        | "orchestration.workerStart"
        | "orchestration.workerStop"
        | "orchestration.workerDockStop"
        | "orchestration.workerDockAcknowledge"
        | "orchestration.workerRelease"
        | "orchestration.workerRetain"
        | "orchestration.workerAbandon"
        | "orchestration.approvalAnswer"
        | "orchestration.reset" => true,
        _ => false,
    }
}

pub(crate) fn commit(db: &Store, p: &V, out: &mut V) -> Result<()> {
    if let Some(key) = p["_mutation"].as_str() {
        out["requestId"] = json!(key);
        if db.has(
            "SELECT 1 FROM mutations WHERE request_id=? AND method GLOB 'orchestration.*'",
            [key],
        )? {
            out["mutation"] = json!({"requestId":key,"replayed":false});
        }
        ensure!(
            db.exec(
                "UPDATE mutations SET receipt=?,updated=? WHERE request_id=? AND receipt IS NULL",
                params![*out, now(), key]
            )? == 1,
            "処理の受付を確認してください"
        );
    }
    Ok(())
}

pub(crate) fn waiting(p: &V, out: &V) -> bool {
    p.yes("wait") && !out.yes("cancelled") && out["messages"] == json!([]) && !out["legacyCompatibility"].yes("acknowledged")
}

fn invoke(db: &Store, action: &str, p: &V) -> Result<V> {
    if action=="local.reply" && let Some(result)=peer::messages::reply(db,p)? { return Ok(result); }
    if action=="local.mail" && (!p["on"].is_null() || !p["onClient"].is_null()){
        return peer::messages::send(db,p);
    }
    if action == "local.reset" {
        return cleanup::apply(db, "orchestration.reset", p);
    }
    if action == "local.check" {
        let start = Instant::now();
        let timeout = timeout(p, 30_000);
        let mut check=p.clone();
        check.as_object_mut().unwrap().remove("_mailScope");
        let waiter=if p.yes("wait") && !p["chat"].is_null() {
            let scope=delivery::scope(db,p,&p["chat"])?;
            check["_mailScope"]=scope.clone();
            if !p.yes("peek") && !p.yes("all") && p["unread"]!=false && scope["dispatch"].is_i64(){
                Some(wait::Wait::new(db,p,&scope,None,timeout)?)
            }else{None}
        } else {None};
        loop {
            let mut out = db.call(action, &check)?;
            if !waiting(p, &out) {
                return Ok(out);
            }
            if start.elapsed() >= timeout {
                out["timedOut"] = json!(true);
                commit(db, p, &mut out)?;
                return Ok(out);
            }
            if let Some(w)=&waiter{w.renew()?;}
            if wait_inbox(db, timeout.saturating_sub(start.elapsed())).is_err() {
                wait::cancelled(&mut out);
                commit(db,p,&mut out)?;
                return Ok(out);
            }
        }
    }
    if action=="local.mail" && p["delivery"]=="immediate" {
        ensure!(!p.yes("interrupt") && p["item"].is_null() && !p.yes("manual")
            && !matches!(p.s("type"),"worker_done"|"heartbeat"|"escalation"|"decision_gate"),
            "配信方法を確認してください");
        let mut exact=p.clone();
        exact["_mailProbe"]=routing::probe(db,p)?;
        return db.call(action,&exact);
    }
    db.call(action,p)
}

// The receipt and mail are durable. Never turn a failed link or stop into
// an error that asks the caller to send the original message again.
pub(crate) fn after_send(db:&Store,p:&V,result:&mut V,fx:&mut Effects) {
    if let (Some(question),Some(did))=(p["forQuestion"].as_str(),fx.link_dispatch.take()) {
            let linked=db.tx(true,||{
                if db.has("SELECT 1 FROM peer_receipts WHERE dispatch=?",[did])?{
                    result["forQuestion"]=json!({"question":question,"linked":false,"why":"別の実行先の Worker です"});
                    return Ok(());
                }
                question_link(db,p.s("chat"),did,Some(question),result)
            });
            if linked.is_err(){
                result["forQuestion"]=json!({"question":question,"linked":false,"why":"質問への関連付けに失敗しました"});
                if !result["warnings"].is_array(){result["warnings"]=json!([]);}
                result["warnings"].as_array_mut().unwrap().push(json!({"code":"question_link_failed","message":"送信済みですが、質問に関連付けられませんでした"}));
            }

    }
    if let Some((did,mid))=fx.mail_interrupt.take() {
        let stopped=db.tx(true,||{
            let old=db.one("SELECT m.* FROM messages m JOIN dispatches d ON d.worker=m.chat
                WHERE d.id=? AND d.ended IS NULL AND d.state='running' AND m.id=?",params![did,mid])?;
            if old["delivery"]=="failed" && old["error"]=="新しい依頼でこの応答を中断しました" && old.yes("manual_stop") {
                return Ok("stopped current turn");
            }
            turns::interrupt(db,&db.chat(old.s("chat"))?,&old)
        });
        if let Ok(status)=stopped {
            result["interrupt"]=json!(status);
        }
    }
}
pub fn execute(db: &Store, op: &str, action: &str, p: &mut V) -> Result<V> {
    if matches!(action,"local.mail"|"local.reply"|"local.check"){
        wait::validate(db,p)?;
    }
    legacy::validate(p)?;
    p.as_object_mut().unwrap().remove("_mutation");
    p.as_object_mut().unwrap().remove("_startReservation");
    if p.yes("asking") && !p["resume"].is_null() {
        ensure!(
            p["question"].is_null() && p["body"].is_null(),
            "question と resume は同時に指定できません"
        );
        ensure!(p["options"].is_null(),"再開時に選択肢は変更できません");
        let q=db.one("SELECT m.id AS message FROM messages m JOIN chats c ON c.id=m.source
            WHERE m.id=?1 AND m.role='peer' AND m.purpose='question' AND m.source=?2 AND (?3 IS NULL OR m.mail_run=?3)
            AND (c.kind<>'worker' OR EXISTS(SELECT 1 FROM worker_questions q JOIN dispatches d ON d.id=q.dispatch
                WHERE q.message=m.id AND d.worker=c.id))",
            params![p["resume"],p["chat"],p["run"]]).context("question_not_found")?;
        return wait_answer(db, p, q);
    }
    let durable = durable(op, p);
    if action == "local.check" && !durable {
        ensure!(
            p["retryRequest"].is_null(),
            "読み取りだけの操作に再試行番号はありません"
        );
        return invoke(db, action, p);
    }
    let supplied = p["requestId"]
        .as_str()
        .or_else(|| p["retryRequest"].as_str());
    let generated = supplied.is_none();
    let retry_only = p["retryRequest"].is_string();
    if retry_only && let Some(id) = p["requestId"].as_str() {
        ensure!(id == p.s("retryRequest"), "再試行の依頼 ID が一致しません");
    }
    let key = supplied
        .map(str::to_owned)
        .or_else(|| durable.then(|| Uuid::new_v4().to_string()));
    // Bound the number of files. The same worker request joins an in-flight
    // operation even across CLI processes. Never hold this lock while waiting
    // for an answer to a question or for the inbox to change.
    let _guard = if let Some(key) = &key
        && durable
        && response::snapshot(op)
    {
        Some(runtime::lock(
            db,
            &format!("request-{}", &store::hash(key)[..2]),
        )?)
    } else {
        None
    };
    let mut resuming = false;
    if let Some(key) = key.as_deref() {
        text(key, 256)?;
        let mut payload = p.clone();
        for k in ["requestId", "retryRequest", "wait", "timeoutMs"] {
            payload.as_object_mut().unwrap().remove(k);
        }
        let explicit = payload.as_object_mut().unwrap().remove("_explicitSettlement");
        let previous_digest = store::hash(&payload.to_string());
        // The host supplies a transient revision when an older caller has
        // none. Keep it out of the replay identity, but fence pending writes.
        if explicit==Some(json!(false)) { payload.as_object_mut().unwrap().remove("settled"); }
        if op == "orchestration.workerStart" && !p["timeoutMs"].is_null() {
            payload["timeoutMs"] = p["timeoutMs"].clone();
        }
        let digest = store::hash(&payload.to_string());
        // Worker starts claim their key inside the dispatch transaction. The
        // request lock still protects completed-receipt replay while hc starts.
        let deferred=op=="orchestration.workerStart" && action=="local.worker";
        let existing=if retry_only {
            true
        } else if deferred {
            p["_startReservation"]=json!({"digest":digest,"generated":generated});
            db.has("SELECT 1 FROM mutations WHERE request_id=?",[key])?
        } else {
            !reserve(db,op,key,&digest,generated,&p["chat"])?
        };
        if existing {
            let data = db
                .rows("SELECT * FROM mutations WHERE request_id=?", [key])?
                .pop()
                .context("再試行の受付記録がないため実行しません")?;
            ensure!(
                data["method"] == op && (data["params_hash"] == digest ||
                    (explicit.is_some() && data["params_hash"] == previous_digest) ||
                    (op == "orchestration.workerStart" && data["params_hash"] == previous_digest
                    && data["receipt"].as_str().and_then(|raw|serde_json::from_str::<V>(raw).ok())
                        .is_some_and(|saved| saved["timeoutMs"] == p["timeoutMs"]))),
                "request_mismatch: 依頼 ID を別の処理には使えません"
            );
            if data["receipt"].is_null()
                && matches!(
                    op,
                    "orchestration.workerStop" | "orchestration.workerDockStop" | "orchestration.workerRelease"
                )
            {
                if op=="orchestration.workerStop" && explicit==Some(json!(false)) &&
                    db.has("SELECT 1 FROM dispatches WHERE id=? AND ended IS NULL AND
                        EXISTS(SELECT 1 FROM messages WHERE chat=dispatches.worker AND created>?)",
                        params![p["id"],data["created"]])? {
                    bail!("operation_unknown: 停止依頼の後に新しい操作があります。Worker の状態を確認してください");
                }
                // These two handlers repeat safely. A start without a receipt
                // stays unknown because it could already own a live worker.
                resuming = true;
            } else {
                if op == "orchestration.workerStart" && data["receipt"].is_null() {
                    if let Some(id)=accepted_dispatch(db,key)? {
                        bail!("operation_unknown: 受付済みです。再送せず workerShow で委任 {id} の状態を確認してください");
                    }
                    bail!("operation_unknown: 受付済みです。再送せず requestShow で依頼 {key} を確認してください");
                }
                let receipt = data["receipt"]
                    .as_str()
                    .context("受付済みです。requestShow で確認してください")?;
                let mut saved: V = serde_json::from_str(receipt)?;
                redact_run(op,&mut saved);
                if op.starts_with("orchestration.") && saved.is_object() {
                    saved["mutation"] = json!({"requestId":key,"replayed":true});
                    if response::snapshot(op) && !data.yes("presented") {
                        response::receipt(db, op, p, &mut saved)?;
                    }
                }
                return if p.yes("asking") && (p.yes("wait") || p["question"].is_string()) {
                    wait_answer(db, p, saved)
                } else {
                    Ok(saved)
                };
            }
        }
        p["_mutation"] = json!(key);
    }
    let mut result = invoke(db, action, p);
    if action=="local.mail" && let Err(error)=&result {
        if let Err(err)=cards::refused(db,p,error){eprintln!("依頼の拒否を記録できませんでした。{err}");}
    }
    if let Some(key) = key {
        match &mut result {
            Ok(out) => {
                let pending=out.as_object_mut().and_then(|m|m.remove("_closePending"))==Some(json!(true));
                let presented = response::snapshot(op) && out["mutation"].is_object();
                if presented {
                    response::receipt(db, op, p, out)?;
                }
                if pending {return result;}
                db.exec(
                    "UPDATE mutations SET receipt=?,updated=?,presented=? WHERE request_id=?",
                    params![*out, now(), presented, key],
                )?;
            }
            Err(_) if resuming || p["_startReservation"].is_object() => {}
            Err(_) => {
                db.exec(
                    "DELETE FROM mutations WHERE request_id=? AND receipt IS NULL AND NOT EXISTS(SELECT 1 FROM settings WHERE name=?)",
                    params![key,format!("worker.close/{}",store::hash(&key))],
                )?;
            }
        }
    }
    let out = result?;
    if p.yes("asking") && (p["question"].is_string() || p.yes("wait")) {
        return wait_answer(db, p, out);
    }
    Ok(out)
}
fn timeout(p: &V, default: i64) -> Duration {
    Duration::from_millis(
        p["timeoutMs"]
            .as_i64()
            .unwrap_or(default)
            .clamp(0, 1_800_000) as u64,
    )
}
fn wait_answer(db: &Store, p: &V, mut out: V) -> Result<V> {
    let start = Instant::now();
    let question=out.n("message");
    let worker=db.rows("SELECT d.ended,q.dispatch FROM worker_questions q JOIN dispatches d ON d.id=q.dispatch WHERE q.message=?",[question])?.pop();
    let wait = (p["wait"] != false || !p["resume"].is_null() || worker.as_ref().is_some_and(|w|w["ended"].is_number()))
        && !p.yes("manual")
        && out["errors"].is_null();
    let deadline = timeout(p, 600_000);
    out["timedOut"] = json!(false);
    out["cancelled"] = json!(false);
    out["connectionLost"] = json!(false);
    out["threadId"] = json!(out.n("message").to_string());
    let legacy =
        p["compatibilityCliCommand"].is_string() || p["compatibilityWindowsCommand"].is_string();
    if let Some(cmd) = p["compatibilityWindowsCommand"].as_str()
        && p["resume"].is_null()
    {
        let id = out.n("message").to_string();
        out["messageId"] = json!(id);
        out["answer"] = V::Null;
        out["timeoutMs"] = json!(deadline.as_millis());
        out["legacyCompatibility"] = json!({"resumeRequired":true,"resumeCommand":format!("{cmd} orchestration ask --resume {id}")});
        return Ok(out);
    }
    if legacy {
        out["legacyCompatibility"] = json!({"replayed":!p["resume"].is_null(),"ackMessageIds":[]});
    }
    if wait {
        out["timeoutMs"] = json!(deadline.as_millis())
    }
    let waiter=if wait && worker.is_some(){
        Some(wait::Wait::new(db,p,&V::Null,Some(question),deadline)?)
    }else{None};
    loop {
        if wait && wait::disconnected(db){
            wait::cancelled(&mut out);
            out["answer"]=V::Null;
            out["messageId"]=json!(question.to_string());
            out["pending"]=json!(true);
            return Ok(out);
        }
        wait::validate(db,p)?;
        let r = outcome(db, &json!({"message":out["message"],"chat":p["chat"],
            "expectedRoot":p["expectedRoot"],"expectedEnvironment":p["expectedEnvironment"]}))?;
        ensure!(r["request"].is_object(),"dispatch_inactive: 質問がなくなりました");
        ensure!(
            r.s("outcome") != "closed",
            "dispatch_inactive: Worker の委任が終了し質問が閉じられました"
        );
        if let Some(w)=&worker {
            ensure!(db.has("SELECT 1 FROM worker_questions q JOIN dispatches d ON d.id=q.dispatch JOIN chats c ON d.worker=c.id
                WHERE d.id=? AND d.worker=? AND q.message=? AND (q.first_answer IS NOT NULL OR
                d.item=c.item AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id))",params![w["dispatch"],p["chat"],question])?,"consumer_fenced");
        }
        out["answer"] = r["answer"].clone();
        out["messageId"] = json!(out.n("message").to_string());
        out["status"] = if r.s("outcome").is_empty() {
            json!("pending")
        } else {
            r["outcome"].clone()
        };
        if let Some(answer) = r["answers"].as_array().and_then(|answers| answers.first()) {
            out["answerMessageId"] = json!(answer.n("id").to_string());
            if worker.is_some(){out["answer"]=answer["body"].clone();}
            // A waiting worker has taken its answer. A chat-to-chat question
            // continues to deliver the reply to the bot's own conversation.
            // A late answer already handed to a continuation belongs to
            // that inbox. Resuming the old ask may read it, never consume it.
            let handed_off=worker.as_ref().is_some_and(|w|w["dispatch"]!=answer["mail_dispatch"]);
            if legacy && !handed_off && answer["role"] == "answer" {
                out["legacyCompatibility"] = json!({"replayed":!p["resume"].is_null(),"answerAcknowledgement":{"questionId":out["messageId"],"answerMessageId":out["answerMessageId"]}});
            } else if wait && !handed_off
                && worker.is_some()
                && answer["role"] == "answer"
            {
                db.tx(true,||{
                    wait::validate(db,p)?;
                    ensure!(db.exec("UPDATE messages SET consumed=1,delivery=CASE WHEN delivery IN ('queued','held') THEN 'saved' ELSE delivery END,
                        finished=coalesce(finished,?) WHERE id=? AND chat=? AND EXISTS(
                        SELECT 1 FROM worker_questions q JOIN dispatches d ON d.id=q.dispatch WHERE q.message=?
                        AND q.first_answer=messages.id AND d.worker=messages.chat AND q.dispatch=messages.mail_dispatch)",
                        params![now(),answer["id"],p["chat"],question])?==1,"consumer_fenced");
                    Ok(())
                })?;
            }
        }
        if wait && worker.is_some() && !matches!(out.s("status"),"answered"|"failed") {
            let notice=db.tx(true,||{
                wait::validate(db,p)?;
                let notice=db.rows("SELECT id,body,purpose FROM messages WHERE chat=? AND reply_to=? AND role='notice'
                    AND purpose IN ('unanswered','awaiting_owner','no-reader') AND consumed=0 ORDER BY id LIMIT 1",
                    params![p["chat"],question])?.pop();
                if let Some(m)=&notice{
                    db.exec("UPDATE messages SET consumed=1,delivery='saved',finished=? WHERE id=? AND consumed=0",params![now(),m["id"]])?;
                    db.exec("UPDATE worker_questions SET told=? WHERE message=?",params![m["purpose"],question])?;
                }
                Ok(notice)
            })?;
            if let Some(notice)=notice{
                out["notice"]=notice["body"].clone();
                out["told"]=notice["purpose"].clone();
                out["pending"]=json!(true);
                break;
            }
            if out["status"]=="unanswered"{out["status"]=json!("pending");}
        }
        out["pending"] = json!(out["status"] == "pending");
        if out["status"] != "pending" || !wait {
            break;
        }
        if start.elapsed() >= deadline {
            out["timedOut"] = json!(true);
            break;
        }
        if let Some(w)=&waiter{w.renew()?;}
        if wait_inbox(db, deadline.saturating_sub(start.elapsed())).is_err(){
            wait::cancelled(&mut out);
            break;
        }
    }
    Ok(out)
}

pub fn inbox(db: &Store, p: &V, check: bool) -> Result<V> {
    rooms::verify_origin(db,p)?;
    let peek = p.yes("peek");
    let all = p.yes("all") || (p["unread"] == false || !check && !p.yes("unread")) && !peek;
    ensure!(
        [p.yes("unread"), peek, all]
            .into_iter()
            .filter(|x| *x)
            .count()
            <= 1,
        "未読、確認のみ、全件は同時に選べません"
    );
    ensure!(
        p["run"].is_null() || p["dispatch"].is_null(),
        "Run か Dispatch の片方を指定してください"
    );
    let unbound = p["run"] == "run_unbound";
    let old=p["run"]=="run_legacy_local";
    if check && old && !(all||peek){bail!("legacy_read_only: peek または all で確認してください");}
    if old || unbound {ensure!(db.has("SELECT 1 FROM mailbox_runs WHERE id=?",params![p["run"]])?,"run_not_found");}
    if !unbound && !old && !p["run"].is_null() {
        ensure!(db.has("SELECT 1 FROM runs WHERE id=?",params![p["run"]])?,"run_not_found: 計画の番号を確認してください");
    }
    let mut chat = p["chat"].clone();
    if !p["dispatch"].is_null() {
        let d = resolve(db, &format!("dispatch:{}", p.n("dispatch")))?;
        ensure!(chat.is_null() || chat == d, "別の Worker の受信箱です");
        chat = d;
    }
    if let Some(c) = chat.as_str() {
        db.chat(c)?;
    } else {
        ensure!(!check, "受信者を指定してください");
    }
    let types = p
        .s("types")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    ensure!(
        types.iter().all(|t| TYPES.contains(t)),
        "種類を確認してください"
    );
    let mut scope = if check && !unbound {
        delivery::scope(db, p, &chat)?
    } else {
        V::Null
    };
    if let Some(prior)=p.get("_mailScope"){ensure!(*prior==scope,"consumer_fenced: 待機中に担当が変わりました");}
    ensure!(p["ack"].is_null() || !scope.is_null() && !all && !peek,"受領番号は現在の担当の受信時にだけ使えます");
    let compatibility = check && legacy::check(p);
    if compatibility && !unbound && scope.is_null() {
        // Old clients can still acknowledge retained mail after settlement.
        scope=db.rows("SELECT d.id AS dispatch,i.run,d.id AS generation FROM dispatches d JOIN items i ON i.id=d.item WHERE d.worker=? ORDER BY d.id DESC LIMIT 1",params![chat])?.pop().unwrap_or_default();
    }
    if compatibility
        && (!p["compatibilityQuestionAck"].is_null() || !p["compatibilityAck"].is_null())
    {
        return legacy::acknowledge(db, p, &chat, &scope);
    }
    if check && p.yes("wait") && wait::disconnected(db) {
        let mut cancelled=json!({"messages":[],"count":0,"hasMore":false});
        wait::cancelled(&mut cancelled);
        return Ok(cancelled);
    }
    let take = check && !peek && !all && !compatibility;
    let batch = !scope.is_null() && take;
    if batch && scope["dispatch"].is_number() {
        db.exec("UPDATE messages SET mailbox='dispatch:'||?1,mail_run=coalesce(mail_run,?2),mail_dispatch=coalesce(mail_dispatch,?1)
            WHERE chat=?3 AND consumed=0 AND mailbox IS NULL AND role IN ('peer','answer','notice','failure','report')
            AND (mail_run IS NULL OR mail_run=?2)",params![scope["dispatch"],scope["run"],chat])?;
    }
    if batch && !p["ack"].is_null() && !p.yes("wait") {
        let mut out = json!({"messages":[],"count":0,"hasMore":false});
        delivery::receipt(db, p, &chat, &scope, take, &mut out)?;
        return Ok(out);
    }
    let pending = p.yes("pendingQuestions");
    let requested = p["limit"]
        .as_i64()
        .unwrap_or(if chat.is_null() && !pending { 20 } else { 100 });
    let lim = if check {
        requested.clamp(1, if batch { delivery::LIMIT } else { 100 })
    } else if requested < 0 {
        i64::MAX - 1
    } else {
        requested.min(i64::MAX - 1)
    };
    let before = p["before"].as_i64().unwrap_or(i64::MAX);
    let ascending = check && !all;
    let run_box = check && scope["run"].is_number() && scope["dispatch"].is_null();
    let order = if ascending { "CASE mail_priority WHEN 'urgent' THEN 0 WHEN 'high' THEN 1 ELSE 2 END,id ASC" } else { "id DESC" };
    let mailbox=if check && scope["dispatch"].is_number(){
        Some(format!("dispatch:{}",scope["dispatch"]))
    }else if run_box{
        Some(format!("run:{}",scope["run"]))
    }else if p.s("terminal").starts_with("run:")||p.s("terminal").starts_with("dispatch:"){
        Some(p.s("terminal").to_owned())
    }else{None};
    // Read messages stay in the original transcript. Only the current
    // coordinator can look across chats for the same Run's history.
    let history = all && (run_box || !check && p.s("terminal").starts_with("run:"));
    let personal=!check && p["terminal"].is_string() && mailbox.is_none();
    let include_direct=check && (scope["dispatch"].is_number() || scope.is_null() || take && p["run"].is_null() && p["ack"].is_null() && !p.yes("wait"));
    let direct_only=check && scope.is_null() && !old && !compatibility;
    // Item notifications belong to the recipient's direct mailbox. A check can
    // read the notice, but it must not cancel the separate owner chat turn.
    let mut rows=db.rows(&format!("SELECT *,coalesce(mail_type,CASE WHEN purpose='question' THEN 'question' WHEN role='report' THEN 'worker_done' ELSE 'status' END) AS type,coalesce(mail_priority,'normal') AS priority,mail_thread AS threadId,mail_subject AS subject,mail_payload AS payload,mail_run AS runId,mail_dispatch AS dispatchId FROM messages
        WHERE (role IN ('peer','notice','failure','answer','report') OR (role IN ('owner','item','handoff') AND purpose IN ('item','reassign') AND (mail_payload IS NOT NULL OR ?8))) AND purpose NOT IN ('bot-offer','offer-answer','bot-created','schedule') AND (?1 IS NULL
          OR (chat=?1 AND EXISTS(SELECT 1 FROM chat_messages cm WHERE cm.id=messages.id))
          OR (?15 AND consumed=1 AND mailbox=?9 AND mailbox='run:'||mail_run
              AND EXISTS(SELECT 1 FROM runs r WHERE r.id=messages.mail_run AND r.chat=?1)))
        AND id<?2 AND (consumed=0 OR ?3)
        AND (?4 IS NULL OR (?4='run_unbound' AND mail_run IS NULL) OR (?4='run_legacy_local' AND mailbox='run:run_legacy_local') OR mail_run=?4 OR item IN (SELECT id FROM items WHERE run=?4))
        AND (?5=0 OR (role='peer' AND purpose='question' AND outcome='' AND EXISTS(SELECT 1 FROM worker_questions q WHERE q.message=messages.id)))
        AND (?6='[]' OR type IN (SELECT value FROM json_each(?6)))
        AND (?9 IS NULL OR mailbox=?9 OR ?10 AND mailbox IS NULL AND (?11 IS NULL OR mail_run IS NULL OR mail_run=?11))
        AND (?12=0 OR mailbox IS NULL OR ?10 AND mailbox='run:run_legacy_local')
        AND (?13=0 OR NOT EXISTS(SELECT 1 FROM mail_waiters w WHERE w.question=messages.reply_to AND w.chat=messages.chat AND w.expires>?14))
        ORDER BY {order} LIMIT ?7"),
        params![chat,before,all||pending,p["run"],pending,types,lim+1,!check,mailbox,include_direct,scope["run"],personal||direct_only,take,now(),history])?;
    if take && rows.iter().any(|m|m["mailbox"]=="run:run_legacy_local"){
        bail!("legacy_read_only: peek または all で確認してください");
    }
    let more = rows.len() > lim as usize;
    rows.truncate(lim as usize);
    // Priority selects the batch. The Run receives it in chronological order.
    if run_box && ascending {
        rows.sort_unstable_by_key(|m| m.n("id"));
    }
    for m in &mut rows {
        context::input::for_output(m)?;
        m["options"] = serde_json::from_str(m.s("mail_options")).unwrap_or(V::Null);
        if !m["mail_body"].is_null() {
            m["body"] = m["mail_body"].clone();
        }
        m["unread"] = json!(!m.yes("consumed"));
        if !check {
            m["read"] = m["consumed"].clone();
            if let Some(q)=db.rows("SELECT told FROM worker_questions WHERE message=?",[m.n("id")])?.pop() {
                m["question_status"] = json!(match m.s("outcome") {
                    "" => "pending",
                    "answered" => "answered",
                    _ => "closed",
                });
                m["question_told"] = q["told"].clone();
            }
        }
        if take {
            db.exec("UPDATE messages SET consumed=1,delivery=CASE WHEN delivery='queued' AND purpose NOT IN ('item','reassign') THEN 'saved' ELSE delivery END WHERE id=?", [m.n("id")])?;
            if m["role"]=="peer" && m["purpose"]=="question" && m["outcome"]=="" {
                if db.has("SELECT 1 FROM mail_requests WHERE message=?1 UNION ALL SELECT 1 FROM worker_questions WHERE message=?1",[m.n("id")])?{
                    requests::watch(db,m)?;
                }
            }
        }
    }
    let next = rows.last().filter(|_| more).map(|r| r.n("id"));
    let mut result = json!({"messages":rows,"next":next,"count":rows.len(),"hasMore":more});
    delivery::receipt(db, p, &chat, &scope, take, &mut result)?;
    if personal && rows.is_empty() && !pending {
        // Ownership is current even when all of the mail was read in an
        // earlier coordinator's chat. Retired dispatches no longer qualify.
        let locations=db.rows("SELECT 'run:'||r.id AS mailbox,0 AS kind,r.id AS number
            FROM runs r JOIN chats c ON c.id=r.chat
            WHERE r.chat=?1 AND c.closed=0 AND (?2 IS NULL OR r.id=?2)
            AND EXISTS(SELECT 1 FROM messages WHERE mailbox='run:'||r.id AND mail_run=r.id)
            UNION ALL SELECT 'dispatch:'||d.id,1,d.id FROM dispatches d JOIN chats c ON c.id=?1
            WHERE (d.worker=?1 OR d.worker IS NULL AND d.recipient=?1) AND c.closed=0
            AND d.ended IS NULL AND d.state IN ('running','waiting')
            AND EXISTS(SELECT 1 FROM messages WHERE mailbox='dispatch:'||d.id AND (?2 IS NULL OR mail_run=?2))
            ORDER BY kind,number",params![chat,p["run"]])?;
        if !locations.is_empty(){result["otherMailboxes"]=json!(locations.iter().map(|m|m.s("mailbox")).collect::<Vec<_>>());}
    }
    if compatibility {
        legacy::page(db, &chat, &scope, peek || all, &mut result)?;
    }
    if p.yes("format") || p.yes("inject") {
        result["formatted"] = json!(
            rows.iter()
                .map(|m| format!("#{} [{}] {}", m.n("id"), m.s("type"), m.s("body")))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    Ok(result)
}
fn group(db:&Store,c:&V,p:&V,to:&str,warnings:&mut Vec<V>)->Result<Vec<V>>{
    ensure!(!p.yes("asking"),"質問先は1人ずつ選んでください");
    let scope=to.split_once(':').filter(|(k,_)|k.eq_ignore_ascii_case("@worktree")).map(|(_,v)|v);
    ensure!(scope.is_some() || p["run"].is_number() || (p.yes("owner") && to=="@idle" && c["room"].is_null()),
        "invalid_argument: 一斉送信には参加中の Run が必要です");
    if scope.is_none() && p["run"].is_number() {
        ensure!(db.has("SELECT 1 FROM runs WHERE id=?1 AND chat=?2
            UNION ALL SELECT 1 FROM dispatches d JOIN items i ON i.id=d.item
            WHERE i.run=?1 AND coalesce(d.worker,d.recipient)=?2 AND d.ended IS NULL
              AND d.state IN ('running','waiting')",params![p["run"],c["id"]])?,
            "invalid_argument: 一斉送信には参加中の Run が必要です");
    }
    let group=to.to_ascii_lowercase();
    let agent=match &group[1..]{"mimo"=>"mimo-code","antigravity"=>"agy",v=>v};
    let rows=if scope.is_some() || c["room"].is_string(){
        let mut candidates=Vec::new();
        for entry in rooms::destinations(db,c)?{
            let d=db.chat(entry.s("id"))?;
            if let Some(worktree)=scope {
                if worktree.is_empty() || (d["cwd"]!=worktree && format!("folder:{}",d.s("bot"))!=worktree) {continue;}
            }else if !db.has("SELECT 1 FROM runs WHERE id=?1 AND chat=?2 UNION SELECT 1 FROM dispatches d JOIN items i ON i.id=d.item
                WHERE i.run=?1 AND coalesce(d.worker,d.recipient)=?2 AND d.ended IS NULL
                AND d.state IN ('running','waiting')",params![p["run"],d["id"]])?{continue;}
            candidates.push(d);
        }
        candidates
    }else if p["run"].is_number(){
        db.rows("SELECT c.* FROM chats c WHERE c.room IS NULL AND (c.id IN (SELECT chat FROM runs WHERE id=?1)
            OR c.id IN (SELECT coalesce(d.worker,d.recipient) FROM dispatches d JOIN items i ON i.id=d.item
                WHERE i.run=?1 AND d.ended IS NULL AND d.state IN ('running','waiting')))",params![p["run"]])?
    }else{
        // An unbound sender must not broadcast into someone else's bound Run.
        db.rows("SELECT c.* FROM chats c WHERE c.kind='home' AND c.closed=0
            AND NOT EXISTS(SELECT 1 FROM settings s JOIN runs r ON CAST(s.value AS INTEGER)=r.id
               WHERE s.name='run/'||c.id AND r.chat=c.id)
            AND NOT EXISTS(SELECT 1 FROM dispatches d WHERE d.ended IS NULL AND coalesce(d.worker,d.recipient)=c.id)",[])?
    };
    let mut chats=vec![];
    if group=="@all" && p["run"].is_number(){
        for remote in db.rows("SELECT q.request FROM peer_questions q JOIN items i ON i.id=q.item
            WHERE i.run=? AND q.finished IS NULL AND q.stopped=0",params![p["run"]])?{
            warnings.push(json!({"code":"recipient_unreachable","recipient":format!("peer:{}",remote.s("request")),
                "message":"別の実行先の Worker には一斉送信できません"}));
        }
    }
    for d in rows {
        if d["id"]==c["id"] || chats.contains(&d["id"]){continue;}
        if group!="@all" && scope.is_none() && d["agent"]!=agent && !(group=="@idle" &&
            !db.has("SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued','held')",[d.s("id")])?) {continue;}
        if db.ready(&d).is_err() || d["kind"]=="worker" && !db.has("SELECT 1 FROM dispatches WHERE worker=? AND ended IS NULL",[d.s("id")])? {
            warnings.push(json!({"code":"recipient_unreachable","recipient":d["id"],"message":"この宛先は停止中です"}));
            continue;
        }
        chats.push(d["id"].clone());
    }
    ensure!(!chats.is_empty(),"recipient_unreachable: 到達できる宛先がありません");
    Ok(chats)
}
/// The caller has already sent the message or started the worker. A missing
/// link is a separate outcome. A send is already committed before linking.
pub fn question_link(
    db: &Store,
    caller: &str,
    dispatch: i64,
    question: Option<&str>,
    result: &mut V,
) -> Result<()> {
    let Some(id) = question.map(str::trim) else {
        if let Some(row)=db.rows("SELECT m.id,b.name FROM linkable_questions m LEFT JOIN chats c ON c.id=m.source LEFT JOIN bots b ON b.id=c.bot WHERE m.mail_taker=? AND m.outcome='' ORDER BY m.id DESC LIMIT 1",[caller])?.first(){
            result["openQuestion"]=json!(format!("{} からの質問 #{} が未回答です。この質問のための Worker なら forQuestion に {} を指定できます。",row.s("name"),row.n("id"),row.n("id")));
        }
        return Ok(());
    };
    let question=db.rows("SELECT m.id,m.mail_taker,m.consumed,m.outcome,
        (m.chat=?2 AND (m.mailbox IS NULL OR EXISTS(
            SELECT 1 FROM runs r JOIN chats c ON c.id=r.chat WHERE r.chat=?2 AND c.closed=0
            AND r.id=m.mail_run AND m.mailbox='run:'||r.id
            UNION ALL
            SELECT 1 FROM dispatches d JOIN chats c ON c.id=coalesce(d.worker,d.recipient)
            WHERE c.id=?2 AND c.closed=0 AND m.mailbox='dispatch:'||d.id
            AND d.ended IS NULL AND d.state IN ('running','waiting')
            AND (d.worker IS NULL OR c.item=d.item)
        ))) AS addressed
        FROM linkable_questions m WHERE m.id=?1",params![id,caller])?.pop().unwrap_or_default();
    let target=db.rows("SELECT d.question_link,d.state,d.parent,d.ended, (q.id IS NOT NULL AND q.outcome='') AS previous_open FROM dispatches d LEFT JOIN messages q ON q.id=d.question_link WHERE d.id=?",[dispatch])?.pop().unwrap_or_default();
    let reason = if question.is_null() {
        Some("この質問は見つかりません")
    } else if !question.s("outcome").is_empty() {
        Some("この質問はすでに終了しました")
    } else if !question["mail_taker"].is_null() && question["mail_taker"] != caller {
        Some("すでに別の担当が受け取っています")
    } else if question["mail_taker"].is_null() && question.yes("consumed") {
        Some("受け取った担当の記録がありません")
    } else if !question.yes("addressed") && question["mail_taker"] != caller {
        Some("自分宛ての質問ではありません")
    } else if target["parent"]!=caller {
        Some("この Worker の委任元ではありません")
    } else if !target["ended"].is_null() || !matches!(target.s("state"), "running" | "waiting") {
        Some("この Worker はすでに終了しています")
    } else if target["question_link"] != question["id"] && target.yes("previous_open") {
        Some("別の未回答の質問を担当しています")
    } else {
        None
    };
    result["forQuestion"] = if let Some(why) = reason {
        json!({"question":id,"linked":false,"why":why})
    } else {
        db.exec(
            "UPDATE messages SET mail_taker=? WHERE id=? AND mail_taker IS NULL",
            params![caller, question["id"]],
        )?;
        db.exec(
            "UPDATE dispatches SET question_link=? WHERE id=?",
            params![question["id"], dispatch],
        )?;
        json!({"question":id,"linked":true})
    };
    Ok(())
}
pub(super) fn record_handoff(db:&Store,message:i64,delegation:bool)->Result<()> {
    if delegation {
        db.exec("INSERT INTO worker_handoffs(source,target,message,sent)
            SELECT m.source,m.chat,m.id,m.created FROM messages m
            JOIN chats s ON s.id=m.source JOIN chats t ON t.id=m.chat
            WHERE m.id=? AND m.mail_type='handoff' AND m.source<>m.chat AND s.room IS NULL AND t.room IS NULL
            ON CONFLICT(source,target) DO UPDATE SET message=excluded.message,sent=excluded.sent
            WHERE (excluded.sent,excluded.message)>(worker_handoffs.sent,worker_handoffs.message)",[message])?;
    }
    Ok(())
}
fn send(db: &Store, c: &V, p: &V, fx: &mut Effects) -> Result<V> {
    rooms::verify_origin(db,p)?;
    ensure!(db.features()?.bots,"bots_disabled");
    db.ready(c)?;
    let cid = c.s("id");
    if let Some(token)=p["_mailActor"].as_str().or_else(||p["_checkGeneration"].as_str()){
        ensure!(token==hash(c.s("token")) && c.n("pid")>0,"consumer_fenced");
    }
    let asking = p.yes("asking");
    ensure!(!asking || p["resume"].is_null() && p["to"].as_str().is_none_or(|t|!t.starts_with('@')) && p["threadId"].is_null(),
        "質問先は1人ずつ指定してください");
    let kind = if asking || p["type"].is_null() && p["destinationChat"]=="new" && p.yes("manual") {
        "question"
    } else {
        p["type"].as_str().unwrap_or("status")
    };
    let lifecycle = matches!(
        kind,
        "worker_done" | "heartbeat" | "escalation" | "decision_gate"
    );
    ensure!(
        TYPES.contains(&kind) && matches!(p.s("priority"), "" | "normal" | "urgent" | "high"),
        "連絡の種類や重要度を確認してください"
    );
    let priority = p["priority"].as_str().unwrap_or("normal");
    ensure!(
        p["on"].is_null() && p["onClient"].is_null(),
        "別の端末への配信には対応していません"
    );
    let worker=db.rows("SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.worker=? ORDER BY d.id DESC LIMIT 1",[cid])?.pop().unwrap_or_default();
    let receiver = if worker.is_null() {
        V::Null
    } else {
        json!(delivery::receiver(db, &worker)?)
    };
    let mut run = p["run"].clone();
    let mut target = p["target"].clone();
    let implicit_status = kind=="status" && !worker.is_null() && target.is_null() && p["targets"].is_null();
    if let Some(id) = target.as_str().and_then(|a| a.strip_prefix("run:")) {
        let id = id.parse::<i64>()?;
        ensure!(run.is_null() || run == id, "Run が一致しません");
        run = json!(id);
    }
    ensure!(!p.s("target").starts_with("task:"),"invalid_argument: task は宛先にできません");
    ensure!(c["kind"]!="worker" || worker["worker"]==c["id"] && worker["item"]==c["item"] && worker["parent"]==c["parent"],"dispatch_inactive");
    if !worker.is_null() {
        ensure!(
            run.is_null() || run == worker["run"],
            "dispatch_run_mismatch: 別の Run の Worker です"
        );
        run = worker["run"].clone();
        if asking {
            ensure!(
                p["targets"].is_null() && p["item"].is_null(),
                "この Worker の委任元か計画の担当に質問してください"
            );
        }
        if asking && !target.is_null() {
            let raw=target.as_str().context("宛先を確認してください")?;
            ensure!(!raw.starts_with('@') && routing::name(raw).is_none(),"dispatch_run_mismatch");
            let mut to = resolve(db,raw).context("dispatch_run_mismatch")?;
            if raw.starts_with("run:") && to.is_null(){to=worker["parent"].clone();}
            if let Some(did)=raw.strip_prefix("dispatch:"){
                ensure!(to==receiver && db.has("SELECT 1 FROM dispatches d JOIN items i ON d.item=i.id
                    WHERE d.id=? AND d.worker=? AND d.ended IS NULL AND i.run IS ?",params![did,to,run])?,"dispatch_run_mismatch");
            }
            ensure!(
                to == receiver || raw.starts_with("run:") || db.has("SELECT 1 FROM runs WHERE id=? AND chat=?", params![run, to])?,
                "dispatch_run_mismatch: この Worker の委任元か計画の担当に質問してください"
            );
            if !raw.starts_with("run:") {
                routing::check_target(db,c,&db.chat(to.as_str().unwrap_or(""))?,false,kind)?;
            }
            if !raw.starts_with("run:") {
                target=if to!=receiver && run.is_number(){json!(format!("run:{run}"))}else{to};
            }
        }
        if target.is_null() && asking && run.is_number()
            && !db.has("SELECT 1 FROM dispatches creator JOIN items i ON creator.item=i.id JOIN dispatches child ON child.id=?1
                WHERE creator.worker=?2 AND creator.ended IS NULL AND creator.state IN ('running','waiting')
                AND i.run=?3 AND creator.id=coalesce(json_extract(child.start_facts,'$.creatorDispatchId'),creator.id)
                UNION SELECT 1 FROM peer_receipts WHERE dispatch=?1",params![worker["id"],receiver,run])? {
            target=json!(format!("run:{run}"));
        } else if target.is_null() && !asking && !matches!(kind,"worker_done"|"heartbeat"|"escalation"|"status") && run.is_number() {
            target=json!(format!("run:{run}"));
        } else if target.is_null() || target == c["parent"] || matches!(kind, "heartbeat" | "worker_done")
        {
            target = receiver.clone();
        }
    }
    if run.is_null() && worker.is_null() && (target.is_null() || p.s("target").starts_with('@')) && p["targets"].is_null() {
        run=db.rows("SELECT r.id FROM settings s JOIN runs r ON s.name='run/'||r.chat AND CAST(s.value AS INTEGER)=r.id WHERE r.chat=?",[cid])?.pop().unwrap_or_default()["id"].clone();
    }
    if !run.is_null() {
        let coordinator = db.one("SELECT chat FROM runs WHERE id=?", params![run]).context("run_not_found")?;
        let member=coordinator["chat"]==cid || !worker.is_null() || db.has(
            "SELECT 1 FROM items i JOIN dispatches d ON i.id=d.item WHERE d.recipient=? AND i.run=? AND d.ended IS NULL",
            params![cid,run])?;
        if !member {
            ensure!(!asking && p.s("to").starts_with("run:") && p["run"].is_null(),"この Run には参加していません");
            let owner=db.chat(coordinator.s("chat"))?;
            ensure!(matches!(owner.s("kind"),"home"|"chat"|"auto") && owner["room"].is_null(),
                "この Run の調整役には直接送れません");
            routing::check_target(db,c,&owner,true,kind)?;
            target=owner["id"].clone();
        }
        if target.is_null() {
            target = coordinator["chat"].clone();
        }
    }
    if lifecycle {
        ensure!(!p.s("target").starts_with('@'),"状態の報告は一斉送信できません");
        ensure!(
            !worker.is_null()
                && (matches!(worker.s("state"), "running" | "waiting") || matches!(kind, "heartbeat" | "worker_done"))
                && (target == receiver || matches!(kind,"decision_gate"|"escalation")
                    && (target==format!("run:{run}") || kind=="escalation" && target.as_str().is_some_and(|s|s.starts_with("dispatch:"))))
                && !p.s("to").starts_with('@')
                && p["targets"].is_null(),
            "実行中の Worker から親へ報告してください"
        );
        ensure!(
            p["forQuestion"].is_null()
                && !p.yes("interrupt")
                && p.s("delivery") != "immediate"
                && p["item"].is_null(),
            "Worker の報告先を確認してください"
        );
        let receipt=lifecycle::record(db, c, &worker, kind, p, fx)?;
        if kind=="worker_done" {
            later::recovery::restore(db,None,Some(cid),None,fx)?;
        }
        return Ok(receipt);
    }
    let immediate = p["delivery"] == "immediate";
    ensure!(
        matches!(p.s("delivery"), "" | "queue" | "immediate")
            && !(immediate && (p.yes("interrupt") || !p["item"].is_null() || p.yes("manual"))),
        "配信方法を確認してください"
    );
    let mut dispatch = target
        .as_str()
        .and_then(|s| s.strip_prefix("dispatch:"))
        .map(str::parse::<i64>)
        .transpose()?;
    if p.yes("interrupt") || immediate || p["forQuestion"].is_string() {
        ensure!(
            dispatch.is_some() && !lifecycle,
            "直接配信先には dispatch:ID が必要です"
        );
    }
    if !p["forQuestion"].is_null() {
        p.field("forQuestion", 256)?;
        ensure!(
            dispatch.is_some() && p["targets"].is_null(),
            "Worker を1人指定してください"
        );
    }
    if kind=="status" && !worker.is_null() && !immediate && p["forQuestion"].is_null() {
        if let Some(raw)=p["to"].as_str().filter(|v|!v.starts_with('@')&&!v.starts_with("run:")&&!v.starts_with("dispatch:")&&routing::name(v).is_none()) {
            routing::check_target(db,c,&db.chat(resolve(db,raw)?.as_str().unwrap_or(""))?,false,kind)?;
        }
        if let Some(result)=routing::progress(db,&worker,&receiver,target.as_str().unwrap_or(""),p)? {return Ok(result);}
    }
    // A status which wasn't absorbed into progress is real mail.
    // Implicit reporting follows a helper's original creator dispatch.
    let status_mailbox = if implicit_status {
        delivery::report_mailbox(db,&worker,false)?
    } else {None};
    if let Some(address)=status_mailbox.as_deref().filter(|s|s.starts_with("run:")) {
        target=json!(address);
    }
    let mut warnings=Vec::new();
    if let Some(did)=dispatch {
        ensure!(p["targets"].is_null() && p["destinationChat"].is_null(),"派遣先を1人指定してください");
        let (latest,started)=routing::dispatch(db,c,p,did,&mut run,kind,fx)?;
        if let Some(started)=started {
            if p["forQuestion"].is_string(){fx.link_dispatch=Some(latest);}
            return Ok(started);
        }
        target=json!(format!("dispatch:{latest}"));
        dispatch=Some(latest);
        warnings=routing::pending(db,&worker,latest)?;
    }
    let address = target.as_str().unwrap_or("");
    let to_bot = routing::name(address).is_some();
    let sender=creator::source(db,&worker)?;
    let own_chat=|d:&V|!to_bot && c["kind"]=="worker" &&
        (d["id"]==c["parent"] || creator::own_chat(&sender,d,false));
    ensure!(!address.starts_with('@') || !(lifecycle || asking),"一斉送信は通常のメールだけです");
    ensure!(p["destinationChat"]!="new" || matches!(kind,"question"|"handoff") && c["room"].is_null(),
        "invalid_argument: 新規会話には質問か引継ぎを指定してください");
    ensure!(!to_bot || p["type"].is_string() || asking || p.yes("manual") && p["destinationChat"]=="new",
        "invalid_argument: Bot には question、handoff、status を指定してください");
    ensure!(to_bot || ["files","images","attachments","uploads"].iter().all(|k|p[*k].is_null() || p[*k]==json!([])),
        "invalid_argument: 添付は bot:名前 と item で送信してください");
    let bot_home = routing::name(address).map(|name|routing::bot(db,name,!p.yes("_pairedMail")&&p["destinationChat"].is_null()&&p["item"].is_null())).transpose()?;
    if let Some(home)=&bot_home {
        let home=db.chat(home.as_str().unwrap_or(""))?;
        routing::check_target(db,c,&home,true,kind)?;
        db.ready(&home).context("bot_paused")?;
    }
    ensure!(
        p["destinationChat"].is_null() || to_bot,
        "Bot の会話を指定してください"
    );
    let options = p
        .s("options")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let worker_question = asking && !worker.is_null();
    ensure!(!worker_question || worker["ended"].is_null() || worker["state"]=="reported" && !c.yes("closed"),
        "dispatch_inactive: この Worker は質問できません");
    // The initiating computer owns questions for a delegated Worker.
    let relay = worker_question
        && target == receiver
        && db.has(
            "SELECT 1 FROM peer_receipts WHERE dispatch=?",
            params![worker["id"]],
        )?;
    let payload = if worker_question {
        json!({"taskId":worker.n("item").to_string(),"dispatchId":worker.n("id").to_string(),"question":p["body"],"options":options})
    } else {
        p["payload"].clone()
    };
    let mail_subject = if worker_question {
        json!("Question")
    } else {
        p["subject"].clone()
    };
    let subject = p.s("subject");
    if !p["body"].is_null() {ensure!(p["body"].is_string(),"本文を確認してください");}
    let mut body = if p["subject"].is_string() {
        text(subject, 1000)?;
        if p.s("body").is_empty() {
            subject.to_owned()
        } else {
            format!("{subject}\n{}", p.s("body"))
        }
    } else {
        p.field("body", 32000)?.to_owned()
    };
    if !options.is_empty() {
        body.push_str(&format!("\n選択肢　{}", options.join(" / ")));
    }
    let dests = if address.starts_with('@') {
        ensure!(p["item"].is_null() && p["targets"].is_null(),"グループの宛先を確認してください");
        group(db, c, &json!({"run":run,"asking":asking,
            "owner":(p.yes("manual") || p["senderPaneKey"]==cid) && p["_mailActor"].is_null()
                && p["_checkGeneration"].is_null() && !p.yes("_pairedMail")}), address,&mut warnings)?
    } else {
        p["targets"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| vec![target.clone()])
    };
    ensure!(
        !dests.is_empty() && dests.len() <= 32,
        "宛先を1～32件指定してください"
    );
    if p["type"] == "status"
        && !asking
        && !p.yes("manual")
        && p["messageId"].is_null()
        && p["targets"].is_null()
        && dispatch.is_none()
        && !address.starts_with('@')
        && !address.starts_with("run:")
        && c["room"].is_null()
        && matches!(c.s("kind"), "chat" | "home" | "worker")
    {
        let mut peer = db.chat(resolve(db, address)?.as_str().context("宛先がありません")?)?;
        if peer["kind"]!="worker" && !own_chat(&peer){
            routing::check_target(db,c,&peer,true,kind)?;
        }
        if let Some(selected)=p["destinationChat"].as_str().filter(|v|*v!="home"){
            let d=db.chat(arguments::chat(db,selected).context("bot_chat_not_found")?.as_str().unwrap_or(""))?;
            ensure!(peer["bot"]==d["bot"],"bot_chat_not_found");
            routing::check_target(db,c,&d,true,kind)?;
            peer=d;
        }
        if peer["room"].is_null() && matches!(peer.s("kind"), "chat" | "home") && !own_chat(&peer) {
            db.ready(&peer)?;
            ensure!(c["id"] != peer["id"], "自分には送信できません");
            ensure!(
                p["item"].is_null() || to_bot,
                "仕事を指定した進捗の宛先は bot:名前 で指定してください"
            );
            ensure!(
                ["files", "images", "attachments"]
                    .iter()
                    .all(|k| p[*k].is_null() || p[*k] == json!([])),
                "進捗にファイルは添付できません。仕事にコメントを追加してください"
            );
            let note = if !subject.is_empty() && !p.s("body").trim().is_empty() {
                format!("{subject}\n\n{}", p.s("body"))
            } else {
                body
            };
            return items::status_note(db, c, &peer, &p["item"], &note);
        }
    }
    if p["destinationChat"]=="new" && let Some(home)=&bot_home {
        let dest=db.chat(home.as_str().unwrap_or(""))?;
        if let Some(result)=cards::duplicate(db,&cards::prepare(db,c,&dest,&worker,p,kind)?)?{
            return Ok(result);
        }
    }
    let mut direct = None;
    let mut attachments = V::Null;
    ensure!(p["item"].is_null() || p["destinationChat"].is_null(),"--item と --chat は併用できません");
    if !p["item"].is_null() && dispatch.is_none() {
        // Sending to an item also records a comment in its history. Check
        // the sender's assignment here. The target owns the addressed item.
        if c["kind"]=="worker" {
            ensure!(worker["item"]==c["item"]
                && worker["ended"].is_null() && matches!(worker.s("state"),"running"|"waiting"),
                "この仕事の委任は終了したか担当が変わりました");
        }
        let item = db.one(
            "SELECT * FROM items WHERE id=? AND state NOT IN ('done','canceled')",
            params![p["item"]],
        )?;
        let home=db.chat(resolve(db,address)?.as_str().context("宛先を確認してください")?)?;
        let mut d = db.chat(item.s("chat"))?;
        ensure!(dests.len()==1 && item["bot"]==home["bot"] && d["bot"]==item["bot"] && !item.yes("personal"),
            "仕事の宛先が異なります");
        if let Some(room)=c["room"].as_str(){
            d=rooms::members(db,room)?.into_iter().find(|member|member["bot"]==item["bot"]).context("同室のメンバーを選んでください")?;
        } else if (d.yes("closed") || !matches!(d.s("kind"),"home"|"chat"|"auto")) && to_bot { d=home; }
        routing::check_target(db,c,&d,true,kind)?;
        ensure!(c["id"]!=d["id"],"自分には送信できません");
        db.ready(&d)?;
        ensure!(matches!(d.s("kind"),"home"|"chat"|"auto"|"group"),"bot_chat_not_found");
        ensure!(
            p["destinationChat"].is_null() || p["destinationChat"] == d["id"],
            "仕事とは別の会話です"
        );
        if !asking && matches!(kind,"question"|"handoff") &&
            let Some(duplicate)=cards::duplicate(db,&cards::prepare(db,c,&d,&worker,p,kind)?)? {
            return Ok(duplicate);
        }
        let (_, detail) = items::mail_comment(db, p, item.n("id"), cid, &body)?;
        body = detail.s("text").to_owned();
        attachments = detail["images"].clone();
        direct = Some(d);
    } else {
        ensure!(
            ["files","attachments","images","uploads"].iter().all(|k|p[*k].is_null() || p[*k].as_array().is_some_and(Vec::is_empty)),
            "ファイルを添付するときは仕事を指定してください"
        );
        if to_bot {
            let home = db.chat(resolve(db, address)?.as_str().unwrap())?;
            let d = if let Some(room) = c["room"].as_str() {
                let member = rooms::members(db, room)?
                    .into_iter()
                    .find(|member| member["bot"] == home["bot"])
                    .context("グループの参加者を指定してください")?;
                ensure!(
                    p["destinationChat"].is_null() || p["destinationChat"] == member["id"],
                    "このグループの宛先を指定してください"
                );
                member
            } else {
                match p.s("destinationChat") {
                    "" | "home" => home.clone(),
                    "new" => db.chat(&db.new_chat(
                        &db.bot(home.s("bot"))?,
                        &cut(&body, 70),
                        "chat",
                        &V::Null,
                    )?)?,
                    v => db.chat(arguments::chat(db,v).context("bot_chat_not_found")?.as_str().unwrap_or(""))? ,
                }
            };
            ensure!(
                d["bot"] == home["bot"]
                    && (matches!(d.s("kind"), "home" | "chat" | "auto")
                        || d["room"].is_string()
                            && (d["room"] == c["room"] || d["bot"] == c["bot"])),
                "bot_chat_not_found: 送信先の Bot と会話が一致しません"
            );
            direct = Some(d);
        } else if (p["to"].is_string() || dispatch.is_some()
            || address.starts_with("run:") || worker_question
            || !worker.is_null() && target == receiver)
            && !address.starts_with('@')
        {
            let resolved=resolve(db,address)?;
            let chat=resolved.as_str().or_else(||address.starts_with("run:").then(||worker["parent"].as_str()).flatten()).context("run_not_found")?;
            direct = Some(db.chat(chat)?);
        }
    }
    let bot_request=direct.as_ref().is_some_and(|d| d["kind"]!="worker" && dispatch.is_none() && !worker_question
        && !own_chat(d) && !(c["kind"]=="worker" && address.starts_with("run:")));
    if bot_request && p["to"].is_string() && !asking && !(p.yes("manual") && p["destinationChat"]=="new") {
        ensure!(p["type"].is_string(),"invalid_argument: Bot には question、handoff、status を指定してください");
    }
    if let Some(d)=&direct {
        ensure!(!bot_request || c["room"].is_null() || c["room"]==d["room"],
            "bot_chat_not_found: グループの相手は同じ部屋から選んでください");
        if !(worker_question && (p["to"].is_null() || p.s("to").starts_with("run:"))) && !address.starts_with("run:"){
            routing::check_target(db,c,d,bot_request,kind)?;
        }
    }
    let meta=if bot_request && matches!(kind,"question"|"handoff") && !asking {
        let meta=cards::prepare(db,c,direct.as_ref().unwrap(),&worker,p,kind)?;
        if let Some(result)=cards::duplicate(db,&meta)?{return Ok(result);}
        meta
    }else{V::Null};
    // Check the live state before recording mail. An immediate refusal
    // creates no messages. Pin an interrupt to this exact running message.
    let interrupt = if immediate || p.yes("interrupt") {
        let did = dispatch.context("Worker の依頼番号を確認してください")?;
        let worker=db.one("SELECT d.state,d.worker,c.address,c.closed,c.token,c.retry_at FROM dispatches d JOIN chats c ON d.worker=c.id WHERE d.id=?",[did])?;
        ensure!(
            direct.as_ref().is_some_and(|d| d["id"] == worker["worker"])
                && dests.len() == 1
                && !p.yes("manual"),
            "Worker を1人指定してください"
        );
        let dest = worker.s("worker");
        ensure!(
            worker["state"] == "running" && !worker.yes("closed"),
            "recipient_unreachable　対象の依頼は終了しています"
        );
        if immediate {
            if wait::listening(db,&db.chat(dest)?,Some(did),None,kind)? {None} else {
            ensure!(
                !worker.s("address").is_empty() && !worker.s("token").is_empty()
                && p.get("_mailProbe").is_none_or(|snapshot|*snapshot==json!([did,dest,worker["address"],hash(worker.s("token"))])) ,
                "recipient_unreachable　接続されていません"
            );
            ensure!(worker.n("retry_at")<=now()&&!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued','held')",[dest])?&&
                !db.has("SELECT 1 FROM approvals WHERE chat=? AND state='open'",[dest])?,"recipient_busy　応答を待ってください");
            None
            }
        } else if let Some(old) = db
            .rows(
                "SELECT * FROM messages WHERE chat=? AND delivery='running'",
                [dest],
            )?
            .pop()
        {
            // Turn::valid fences the old CLI, including a late result or
            // approval. The hc session and its dispatch remain live.
            fx.mail_interrupt=Some((did,old.n("id")));
            Some("not available for this agent (delivered as normal mail)")
        } else if db.has("SELECT 1 FROM messages m WHERE m.chat=?1 AND m.manual_stop=1 AND m.delivery='failed'
            AND m.error='新しい依頼でこの応答を中断しました' AND EXISTS(
            SELECT 1 FROM messages n WHERE n.id>m.id AND n.chat=m.chat AND n.delivery='queued' AND n.mail_dispatch=?2)
            AND NOT EXISTS(SELECT 1 FROM timings t JOIN messages newer ON t.message=newer.id WHERE newer.chat=m.chat AND newer.id>m.id)",
            params![dest,did])? {
            Some("stop requested")
        } else {
            Some("not available for this agent (delivered as normal mail)")
        }
    } else {
        None
    };
    let id = db.add(
        cid,
        "outgoing",
        &body,
        false,
        &json!({"nonce":p["nonce"],"purpose":p["purpose"],"item":p["item"]}),
    )?;
    let m = db.one("SELECT * FROM messages WHERE id=?", [id])?;
    let mut sent = vec![];
    let mut recipients = std::collections::HashSet::new();
    // While no coordinator owns the Run, keep the unread envelope with
    // its sender. A Worker parent is not a substitute for a Run inbox.
    let no_reader=(worker_question || address.starts_with("run:")) && !relay && run.is_number()
        && db.has("SELECT 1 FROM runs r LEFT JOIN chats c ON c.id=r.chat
           WHERE r.id=? AND (c.id IS NULL OR c.closed=1) AND NOT EXISTS(
             SELECT 1 FROM dispatches d JOIN items i ON i.id=d.item
              WHERE d.worker=? AND d.ended IS NULL AND i.run=r.id)",params![run,target])?;
    let common_thread=address.starts_with('@').then(uid);
    for dest in dests {
        let mut data = p.clone();
        let to = dest.as_str().unwrap_or(dest.s("chat"));
        data["target"] = json!(to.trim_start_matches("chat:"));
        data["body"] = if dest["body"].is_string() {
            dest["body"].clone()
        } else {
            json!(body)
        };
        if kind=="question" {
            data["purpose"]=json!("question");
        } else if kind=="status" && (common_thread.is_some() || dispatch.is_some() || address.starts_with("run:")
            || direct.as_ref().is_some_and(|d|d["kind"]=="worker") || !worker.is_null() && !bot_request) {
            data["purpose"]=json!("mention");
        } else if kind == "status" && bot_request {
            data["purpose"] = json!("status");
        } else if p["purpose"] == "status"
            && (to_bot
                || dispatch.is_some()
                || matches!(
                    kind,
                    "handoff" | "dispatch" | "decision_gate" | "escalation"
                ))
        {
            data["purpose"] = json!(if kind == "handoff" {
                "handoff"
            } else {
                "mention"
            });
        }
        let mut no_wake = Effects::default();
        let listening=if let (Some(did),Some(dest))=(dispatch,&direct) {
            wait::listening(db,dest,Some(did),None,kind)?
        }else{false};
        let effects = if relay || p.yes("manual") || listening {
            &mut no_wake
        } else {
            &mut *fx
        };
        let out = if no_reader {
            let msg=db.add(cid,"peer",data.field("body",32000)?,false,
                &json!({"root":m["root"],"source":cid,"reply_to":id,"depth":1,"purpose":data["purpose"]}))?;
            json!({"message":msg})
        } else if common_thread.is_some() {
            rooms::deliver(db,c,&m,&data,&db.chat(to)?,effects)?
        } else if let Some(ref d) = direct {
            ensure!(d["id"] != c["id"], "自分には送信できません");
            rooms::deliver(db, c, &m, &data, d, effects)?
        } else {
            rooms::handoff(db, c, &m, &data, effects)?
        };
        let mid = out.n("message");
        if let Some(d)=&direct {cards::store(db,c,d,id,mid,&meta)?;}
        let dest = db.one("SELECT chat FROM messages WHERE id=?", [mid])?;
        ensure!(
            recipients.insert(if no_reader {format!("run:{run}")} else {dest.s("chat").to_owned()}),
            "同じ宛先が複数あります"
        );
        let thread = p["threadId"]
            .as_str().or(common_thread.as_deref())
            .map_or_else(|| mid.to_string(), str::to_owned);
        db.exec("UPDATE messages SET mail_type=?,mail_priority=?,mail_subject=?,mail_payload=?,mail_body=?,mail_thread=?,mail_options=?,mail_run=?,mail_dispatch=?,steer=?,delivery=CASE WHEN ? THEN 'saved' ELSE delivery END,attachments=coalesce(?,attachments) WHERE id=?",params![kind,priority,mail_subject,payload,if p["targets"].is_null(){&p["body"]}else{&V::Null},thread,options,run,if worker_question{worker["id"].as_i64()}else{dispatch.or(worker["id"].as_i64())},false,relay||p.yes("manual"),attachments,mid])?;
        let mailbox=if let Some(did)=dispatch{Some(format!("dispatch:{did}"))}
            else if common_thread.is_some() && run.is_number(){
                if db.has("SELECT 1 FROM runs WHERE id=? AND chat=?",params![run,dest["chat"]])?{Some(format!("run:{run}"))}
                else{db.rows("SELECT d.id FROM dispatches d JOIN items i ON i.id=d.item
                    WHERE i.run=? AND (d.worker=? OR d.worker IS NULL AND d.recipient=?2) AND d.ended IS NULL ORDER BY d.id DESC LIMIT 1",
                    params![run,dest["chat"]])?.pop().map(|d|format!("dispatch:{}",d["id"]))}
            }
            else if address.starts_with("run:") {Some(address.to_string())}
            else if implicit_status {status_mailbox.clone()}
            // Ordinary Worker mail to its own creator names the Run when
            // that same chat coordinates it. Bot requests stay personal.
            else if !bot_request && !worker.is_null() && run.is_number()
                && (dest["chat"]==worker["parent"] || dest["chat"]==sender["session"])
                && db.has("SELECT 1 FROM runs WHERE id=? AND chat=?",params![run,dest["chat"]])? {
                Some(format!("run:{run}"))
            }
            else if worker_question && run.is_number() {
                if no_reader || db.has("SELECT 1 FROM runs WHERE id=? AND chat=?",params![run,dest["chat"]])? {Some(format!("run:{run}"))}
                else {db.rows("SELECT id FROM dispatches WHERE worker=? AND ended IS NULL ORDER BY id DESC LIMIT 1",params![dest["chat"]])?.pop().map(|d|format!("dispatch:{}",d["id"]))}
            }else{None};
        db.exec("UPDATE messages SET mailbox=?,mail_sender_dispatch=?,mail_ask=? WHERE id=?",params![mailbox,worker["id"],asking,mid])?;
        if worker_question {
            db.exec("INSERT INTO worker_questions(message,dispatch) VALUES(?,?)",params![mid,worker["id"]])?;
        }
        if kind == "handoff" {
            record_handoff(db,mid,p["delegation"]!=false && p["targets"].is_null() && !address.starts_with('@'))?;
        }
        sent.push(mid);
    }
    let mut result =
        json!({"root":id,"message":sent[0],"messages":sent,"recipients":recipients,"runId":run});
    if asking {
        result["messageId"] = json!(sent[0].to_string());
        result["threadId"] = result["messageId"].clone();
        result["pending"] = json!(true);
        if worker_question && p["wait"]==false && worker["ended"].is_null(){
            result["next"]=json!("このターンを終了してください。回答が届くと同じ Worker に届きます。");
        }
        result["answer"] = V::Null;
        for key in ["timedOut", "cancelled", "connectionLost"] {
            result[key] = json!(false)
        }
    }
    if bot_request {
        for message in &sent {
            match db.one("SELECT c.* FROM chats c JOIN messages m ON m.chat=c.id WHERE m.id=?",[*message]) {
                Ok(c) if matches!(c.s("kind"),"chat"|"home") && queue::limit_held(&c) => {
                    result["next"]=json!("前の処理が使用量の上限に達したため、この依頼はまだ始まっていません。");
                }
                Err(_) => warnings.push(json!({"code":"hold_unknown","message":"受付先の使用量による保留を確認できませんでした"})),
                _=>{}
            }
        }
    }
    if dispatch.is_some() && p["forQuestion"].is_string(){
        fx.link_dispatch=dispatch;
    }
    if !warnings.is_empty(){result["warnings"]=json!(warnings);}
    if let Some(status) = interrupt {
        result["interrupt"] = json!(status);
    }
    Ok(result)
}
pub fn change(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    if op == "local.check" {
        if let Some(generation) = p["_checkGeneration"].as_str() {
            // Waiters wake in a new transaction. A replacement may own the chat by then.
            let c = db.chat(p.s("chat"))?;
            db.ready(&c)?;
            ensure!(
                c.n("pid") > 0 && !c.s("token").is_empty() && generation == hash(c.s("token")),
                "待機中に会話の接続が変わりました"
            );
        }
        return inbox(db, p, true);
    }
    let cid = p.s("chat");
    let c = db.chat(cid)?;
    match op {
        "local.open" => {
            location(db, p)?;
            if c.yes("closed") && c["kind"] == "worker" {
                ensure!(db.has("SELECT 1 FROM dispatches WHERE worker=? AND state IN ('reported','failed','stopped','quota')",[cid])?,"終了した Worker を確認してください");
                ensure!(Path::new(c.s("cwd")).is_dir() && c["address"].is_null() && c["token"].is_null(),
                    "作業場所または既存の端末を確認してください");
                db.exec("UPDATE chats SET closed=0,tab_hidden=0 WHERE id=?", [cid])?;
                db.exec(
                    "UPDATE dispatches SET kept=1,release_at=NULL,start_facts=json_set(coalesce(start_facts,'{}'),'$.keepReason','user_kept')
                        WHERE worker=?1 AND id=(SELECT max(id) FROM dispatches WHERE worker=?1)",
                    [cid],
                )?;
                db.ready(&db.chat(cid)?)?;
                fx.wake.push(cid.into());
            }
            location(db,p)
        }
        "local.mail" => send(db, &c, p, fx),
        "local.reply" => {
            let mut out=reply::apply(db,&c,p,fx)?;
            // The exact reply and warning belong to this receipt, even if
            // another answer commits before the caller reads its response.
            response::receipt(db,"orchestration.reply",p,&mut out)?;
            Ok(out)
        },
        _ => bail!("連絡先を確認してください"),
    }
}
