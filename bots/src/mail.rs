//! Local addresses, delivery and receipts. Waits run outside SQLite transactions.
use super::*;
pub(super) mod delivery;
mod legacy;
pub(super) mod requests;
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
    if let Some(name) = v.strip_prefix("bot:") {
        let rows=db.rows("SELECT c.id FROM chats c JOIN bots b ON c.bot=b.id WHERE c.kind='home' AND b.archived=0 AND (b.id=?1 OR b.name=?1 COLLATE NOCASE)",[name])?;
        ensure!(rows.len() == 1, "宛先の Bot を1人指定してください");
        return Ok(rows[0]["id"].clone());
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
pub fn lookup(db: &Store, p: &V) -> Result<V> {
    let key = p.field("request", 256)?;
    let Some(mut row)=db.rows("SELECT request_id AS requestId,method,created AS createdAt,updated AS updatedAt,receipt FROM mutations WHERE request_id=?",[key])?.pop() else {
        return Ok(json!({"requestId":key,"state":"absent","interpretation":"記録がありません。未実行かどうかは分かりません。"}));
    };
    if let Some(data) = row["receipt"].as_str() {
        row["receipt"] = serde_json::from_str(data)?;
        row["state"] = json!("completed");
        row["interpretation"] = json!("処理済みです。同じ依頼 ID で結果を取得できます。");
    } else {
        row["state"] = json!("pending");
        row["interpretation"] =
            json!("受付済みです。重複を避けるため新しい依頼 ID は使わないでください。");
    }
    Ok(row)
}
pub fn outcome(db: &Store, p: &V) -> Result<V> {
    let mid = p.n("message");
    let Some(request) = db
        .rows(
            "SELECT * FROM messages WHERE id=? AND role IN ('notice','peer')",
            [mid],
        )?
        .pop()
    else {
        return Ok(json!({"outcome":null,"answer":null,"mailIds":[],"chatId":null}));
    };
    ensure!(
        p["chat"].is_null() || request["source"] == p["chat"] || request["chat"] == p["chat"],
        "別の依頼です"
    );
    let answers = db.rows(
        "SELECT * FROM messages WHERE reply_to=? AND role IN ('answer','failure') ORDER BY id",
        [mid],
    )?;
    Ok(
        json!({"outcome":request["outcome"],"answer":answers.first().map(|m|&m["body"]),"mailIds":answers.iter().map(|a|a.n("id").to_string()).collect::<Vec<_>>(),"chatId":request["chat"],"request":request,"answers":answers}),
    )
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
fn reserve(db: &Store, op: &str, key: &str, digest: &str, generated: bool) -> Result<bool> {
    let stamp = now();
    let insert = || {
        db.exec("INSERT OR IGNORE INTO mutations(request_id,method,params_hash,created,updated,generated) VALUES(?1,?2,?3,?4,?4,?5)",
        params![key,op,digest,stamp,generated]).map(|n| n == 1)
    };
    if !generated {
        return insert();
    }
    db.tx(true, || {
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
        insert()
    })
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
    p.yes("wait") && out["messages"] == json!([]) && !out["legacyCompatibility"].yes("acknowledged")
}

fn invoke(db: &Store, action: &str, p: &V) -> Result<V> {
    if action == "local.reset" {
        return cleanup::apply(db, "orchestration.reset", p);
    }
    if action == "local.check" {
        let start = Instant::now();
        let timeout = timeout(p, 30_000);
        loop {
            let mut out = db.call(action, p)?;
            if !waiting(p, &out) {
                return Ok(out);
            }
            if start.elapsed() >= timeout {
                out["timedOut"] = json!(true);
                commit(db, p, &mut out)?;
                return Ok(out);
            }
            wait_inbox(db, timeout.saturating_sub(start.elapsed()))?;
        }
    }
    db.call(action, p)
}
pub fn execute(db: &Store, op: &str, action: &str, p: &mut V) -> Result<V> {
    legacy::validate(p)?;
    p.as_object_mut().unwrap().remove("_mutation");
    if p.yes("asking") && !p["resume"].is_null() {
        ensure!(
            p["question"].is_null() && p["body"].is_null(),
            "question と resume は同時に指定できません"
        );
        let q=db.one("SELECT id AS message FROM messages WHERE id=? AND role='peer' AND purpose='question' AND source=? AND (?3 IS NULL OR mail_run=?3)",params![p["resume"],p["chat"],p["run"]])?;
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
        let digest = store::hash(&payload.to_string());
        if retry_only || !reserve(db, op, key, &digest, generated)? {
            let data = db
                .rows("SELECT * FROM mutations WHERE request_id=?", [key])?
                .pop()
                .context("再試行の受付記録がないため実行しません")?;
            ensure!(
                data["method"] == op && data["params_hash"] == digest,
                "依頼 ID を別の処理には使えません"
            );
            if data["receipt"].is_null()
                && matches!(
                    op,
                    "orchestration.workerStop" | "orchestration.workerRelease"
                )
            {
                // These two handlers repeat safely. A start without a receipt
                // stays unknown because it could already own a live worker.
                resuming = true;
            } else {
                let receipt = data["receipt"]
                    .as_str()
                    .context("受付済みです。requestShow で確認してください")?;
                let mut saved: V = serde_json::from_str(receipt)?;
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
    if let Some(key) = key {
        match &mut result {
            Ok(out) => {
                let presented = response::snapshot(op) && out["mutation"].is_object();
                if presented {
                    response::receipt(db, op, p, out)?;
                }
                db.exec(
                    "UPDATE mutations SET receipt=?,updated=?,presented=? WHERE request_id=?",
                    params![*out, now(), presented, key],
                )?;
            }
            Err(_) if resuming => {}
            Err(_) => {
                db.exec(
                    "DELETE FROM mutations WHERE request_id=? AND receipt IS NULL",
                    [key],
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
    let wait = (p["wait"] != false || !p["resume"].is_null())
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
    loop {
        let r = outcome(db, &json!({"message":out["message"],"chat":p["chat"]}))?;
        ensure!(
            r.s("outcome") != "closed",
            "Worker の委任が終了し質問が閉じられました"
        );
        out["answer"] = r["answer"].clone();
        out["messageId"] = json!(out.n("message").to_string());
        out["status"] = if r.s("outcome").is_empty() {
            json!("pending")
        } else {
            r["outcome"].clone()
        };
        if let Some(answer) = r["answers"].as_array().and_then(|answers| answers.first()) {
            out["answerMessageId"] = json!(answer.n("id").to_string());
            // A waiting worker has taken its answer. A chat-to-chat question
            // continues to deliver the reply to the bot's own conversation.
            if legacy && answer["role"] == "answer" {
                out["legacyCompatibility"] = json!({"replayed":!p["resume"].is_null(),"answerAcknowledgement":{"questionId":out["messageId"],"answerMessageId":out["answerMessageId"]}});
            } else if wait
                && r["request"]["mail_dispatch"].is_number()
                && answer["role"] == "answer"
            {
                db.exec("UPDATE messages SET consumed=1,delivery=CASE WHEN delivery='queued' THEN 'saved' ELSE delivery END WHERE id=? AND chat=?",params![answer["id"],p["chat"]])?;
            }
        }
        out["pending"] = json!(out["status"] == "pending");
        if out["status"] != "pending" || !wait {
            break;
        }
        if start.elapsed() >= deadline {
            out["timedOut"] = json!(true);
            break;
        }
        wait_inbox(db, deadline.saturating_sub(start.elapsed()))?;
    }
    Ok(out)
}

pub fn inbox(db: &Store, p: &V, check: bool) -> Result<V> {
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
    let unbound = check && p["run"] == "run_unbound";
    if !unbound && !p["run"].is_null() {
        db.one("SELECT id FROM runs WHERE id=?", params![p["run"]])?;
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
    let take = check && !peek && !all && !compatibility;
    let batch = !scope.is_null() && take;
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
        requested.clamp(1, if batch { delivery::LIMIT } else { 1000 })
    } else if requested < 0 {
        i64::MAX - 1
    } else {
        requested.min(i64::MAX - 1)
    };
    let before = p["before"].as_i64().unwrap_or(i64::MAX);
    let ascending = check && !all;
    let order = if ascending { "ASC" } else { "DESC" };
    // Item notifications belong to the recipient's direct mailbox. A check can
    // read the notice, but it must not cancel the separate owner chat turn.
    let mut rows=db.rows(&format!("SELECT *,coalesce(mail_type,CASE WHEN purpose='question' THEN 'question' WHEN role='report' THEN 'worker_done' ELSE 'status' END) AS type,coalesce(mail_priority,'normal') AS priority,mail_thread AS threadId,mail_subject AS subject,mail_payload AS payload,mail_run AS runId,mail_dispatch AS dispatchId FROM messages
        WHERE (role IN ('peer','notice','failure','answer','report') OR (role IN ('owner','item','handoff') AND purpose IN ('item','reassign') AND (mail_payload IS NOT NULL OR ?8))) AND purpose NOT IN ('bot-offer','offer-answer','bot-created','schedule') AND (?1 IS NULL OR chat=?1) AND id<?2 AND (consumed=0 OR ?3)
        AND (?4 IS NULL OR (?4='run_unbound' AND mail_run IS NULL) OR mail_run=?4 OR item IN (SELECT id FROM items WHERE run=?4))
        AND (?5=0 OR (role='peer' AND purpose='question' AND outcome='' AND mail_dispatch IS NOT NULL AND mail_subject='Question'))
        AND (?6='[]' OR type IN (SELECT value FROM json_each(?6))) ORDER BY id {order} LIMIT ?7"),
        params![chat,before,all||pending,p["run"],pending,types,lim+1,!check])?;
    let more = rows.len() > lim as usize;
    rows.truncate(lim as usize);
    for m in &mut rows {
        m["options"] = serde_json::from_str(m.s("mail_options")).unwrap_or(V::Null);
        if !m["mail_body"].is_null() {
            m["body"] = m["mail_body"].clone();
        }
        m["unread"] = json!(!m.yes("consumed"));
        if !check {
            m["read"] = m["consumed"].clone();
            if m["type"] == "question"
                && m["mail_subject"] == "Question"
                && m["mail_dispatch"].is_number()
            {
                m["question_status"] = json!(match m.s("outcome") {
                    "" => "pending",
                    "answered" => "answered",
                    _ => "closed",
                });
                m["question_told"] = V::Null;
            }
        }
        if take {
            db.exec("UPDATE messages SET consumed=1,delivery=CASE WHEN delivery='queued' AND purpose NOT IN ('item','reassign') THEN 'saved' ELSE delivery END WHERE id=?", [m.n("id")])?;
        }
    }
    let next = rows.last().filter(|_| more).map(|r| r.n("id"));
    let mut result = json!({"messages":rows,"next":next,"count":rows.len(),"hasMore":more});
    delivery::receipt(db, p, &chat, &scope, take, &mut result)?;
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
fn group(db: &Store, c: &V, p: &V, to: &str) -> Result<Vec<V>> {
    ensure!(!p.yes("asking"), "質問先は1人ずつ選んでください");
    let scope = to.strip_prefix("@worktree:");
    let group = to.to_ascii_lowercase();
    let agent = match &group[1..] {
        "mimo" => "mimo-code",
        s => s,
    };
    let mut chats = vec![];
    for row in rooms::destinations(db, c)? {
        let d = db.chat(row.s("id"))?;
        if scope.is_none() && !p["run"].is_null()&&!db.has("SELECT 1 FROM runs r WHERE r.id=?1 AND (r.chat=?2 OR EXISTS(SELECT 1 FROM dispatches d JOIN items i ON i.id=d.item WHERE i.run=r.id AND coalesce(d.worker,d.recipient)=?2))",params![p["run"],d["id"]])?{continue;}
        if group == "@all"
            || scope == Some(d.s("cwd"))
            || d["agent"] == agent
            || (group == "@idle"
                && !db.has(
                    "SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued')",
                    [d.s("id")],
                )?)
        {
            chats.push(d["id"].clone());
        }
    }
    Ok(chats)
}
/// The caller has already sent the message or started the worker. A missing
/// link is a separate outcome. Both writes run in the same local transaction.
pub fn question_link(
    db: &Store,
    caller: &str,
    dispatch: i64,
    question: Option<&str>,
    result: &mut V,
) -> Result<()> {
    let Some(id) = question.map(str::trim) else {
        if let Some(row)=db.rows("SELECT m.id,b.name FROM messages m LEFT JOIN chats c ON c.id=m.source LEFT JOIN bots b ON b.id=c.bot WHERE m.mail_taker=? AND m.role='peer' AND m.purpose='question' AND m.outcome='' ORDER BY m.id DESC LIMIT 1",[caller])?.first(){
            result["openQuestion"]=json!(format!("{} からの質問 #{} が未回答です。この質問のための Worker なら forQuestion に {} を指定できます。",row.s("name"),row.n("id"),row.n("id")));
        }
        return Ok(());
    };
    let question=db.rows("SELECT id,chat,mail_taker,consumed FROM messages WHERE id=? AND purpose='question' AND role='peer'",[id])?.pop().unwrap_or_default();
    let target=db.rows("SELECT d.question_link,d.state, (q.id IS NOT NULL AND q.outcome='') AS previous_open FROM dispatches d LEFT JOIN messages q ON q.id=d.question_link WHERE d.id=?",[dispatch])?.pop().unwrap_or_default();
    let reason = if question.is_null() {
        Some("この質問は見つかりません")
    } else if !question["mail_taker"].is_null() && question["mail_taker"] != caller {
        Some("すでに別の担当が受け取っています")
    } else if question["mail_taker"].is_null() && question.yes("consumed") {
        Some("受け取った担当の記録がありません")
    } else if question["chat"] != caller && question["mail_taker"] != caller {
        Some("自分宛ての質問ではありません")
    } else if !matches!(target.s("state"), "running" | "waiting") {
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
fn send(db: &Store, c: &V, p: &V, fx: &mut Effects) -> Result<V> {
    db.ready(c)?;
    let cid = c.s("id");
    let asking = p.yes("asking");
    let kind = if asking {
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
    if let Some(id) = target.as_str().and_then(|a| a.strip_prefix("run:")) {
        let id = id.parse::<i64>()?;
        ensure!(run.is_null() || run == id, "Run が一致しません");
        run = json!(id);
    }
    if !worker.is_null() {
        ensure!(
            run.is_null() || run == worker["run"],
            "別の Run の Worker です"
        );
        run = worker["run"].clone();
        if asking {
            ensure!(
                p["targets"].is_null() && p["item"].is_null(),
                "この Worker の委任元か計画の担当に質問してください"
            );
        }
        if asking && !target.is_null() {
            let to = resolve(db, target.as_str().context("宛先を確認してください")?)?;
            ensure!(
                to == c["parent"]
                    || db.has("SELECT 1 FROM runs WHERE id=? AND chat=?", params![run, to])?,
                "この Worker の委任元か計画の担当に質問してください"
            );
        }
        if target.is_null() || target == c["parent"] || matches!(kind, "heartbeat" | "worker_done")
        {
            target = receiver.clone();
        }
    }
    if !run.is_null() {
        let coordinator = db.one("SELECT chat FROM runs WHERE id=?", params![run])?;
        ensure!(coordinator["chat"]==cid||!worker.is_null()||db.has("SELECT 1 FROM items i JOIN dispatches d ON i.id=d.item WHERE d.recipient=? AND i.run=?",params![cid,run])?,"この Run には参加していません");
        if target.is_null() {
            target = coordinator["chat"].clone();
        }
    }
    if lifecycle {
        ensure!(
            !worker.is_null()
                && matches!(worker.s("state"), "running" | "waiting")
                && target == receiver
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
        return lifecycle::record(db, c, &worker, kind, p, fx);
    }
    let immediate = p["delivery"] == "immediate";
    ensure!(
        matches!(p.s("delivery"), "" | "queue" | "immediate")
            && !(immediate && (p.yes("interrupt") || !p["item"].is_null())),
        "配信方法を確認してください"
    );
    let dispatch = target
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
    let address = target.as_str().unwrap_or("");
    let to_bot = address.starts_with("bot:");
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
        group(db, c, &json!({"run":run,"asking":asking}), address)?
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
        && matches!(c.s("kind"), "chat" | "home")
    {
        let peer = db.chat(resolve(db, address)?.as_str().context("宛先がありません")?)?;
        if peer["room"].is_null() && matches!(peer.s("kind"), "chat" | "home") {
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
    let mut direct = None;
    let mut attachments = V::Null;
    if !p["item"].is_null() {
        let item = db.one(
            "SELECT * FROM items WHERE id=? AND state NOT IN ('done','canceled')",
            params![p["item"]],
        )?;
        let d = db.chat(item.s("chat"))?;
        ensure!(
            dests.len() == 1
                && d["bot"] == db.chat(resolve(db, address)?.as_str().unwrap())?["bot"],
            "仕事の宛先が異なります"
        );
        ensure!(
            p["destinationChat"].is_null() || p["destinationChat"] == d["id"],
            "仕事とは別の会話です"
        );
        let (_, detail) = items::comment(db, p, item.n("id"), cid, &body)?;
        body = detail.s("text").to_owned();
        attachments = detail["images"].clone();
        direct = Some(d);
    } else {
        ensure!(
            p["files"].as_array().is_none_or(Vec::is_empty),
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
                    v => db.chat(resolve(db, v)?.as_str().unwrap())?,
                }
            };
            ensure!(
                d["bot"] == home["bot"]
                    && (matches!(d.s("kind"), "home" | "chat" | "auto")
                        || d["room"].is_string()
                            && (d["room"] == c["room"] || d["bot"] == c["bot"])),
                "送信先の Bot と会話が一致しません"
            );
            direct = Some(d);
        } else if (p["to"].is_string()
            || worker_question
            || !worker.is_null() && target == receiver)
            && !address.starts_with('@')
        {
            direct = Some(db.chat(resolve(db, address)?.as_str().unwrap())?);
        }
    }
    // Check the live state before recording mail. An immediate refusal
    // creates no messages. Stopping the current turn and inserting its
    // successor belong to the same transaction.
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
            ensure!(
                !worker.s("address").is_empty() && !worker.s("token").is_empty(),
                "recipient_unreachable　接続されていません"
            );
            ensure!(worker.n("retry_at")<=now()&&!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued','held')",[dest])?&&
                !db.has("SELECT 1 FROM approvals WHERE chat=? AND state='open'",[dest])?,"recipient_busy　応答を待ってください");
            None
        } else if let Some(old) = db
            .rows(
                "SELECT * FROM messages WHERE chat=? AND delivery='running'",
                [dest],
            )?
            .pop()
        {
            // Turn::valid fences the old CLI, including a late result or
            // approval. The hc session and its dispatch remain live.
            turns::interrupt(db, &db.chat(dest)?, &old, fx)?;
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
    for dest in dests {
        let mut data = p.clone();
        let to = dest.as_str().unwrap_or(dest.s("chat"));
        data["target"] = json!(to.trim_start_matches("chat:"));
        data["body"] = if dest["body"].is_string() {
            dest["body"].clone()
        } else {
            json!(body)
        };
        if kind == "status" && direct.as_ref().is_some_and(|d| d["room"].is_string()) {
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
        let effects = if relay || p.yes("manual") {
            &mut no_wake
        } else {
            &mut *fx
        };
        let out = if let Some(ref d) = direct {
            ensure!(d["id"] != c["id"], "自分には送信できません");
            rooms::deliver(db, c, &m, &data, d, effects)?
        } else {
            rooms::handoff(db, c, &m, &data, effects)?
        };
        let mid = out.n("message");
        let dest = db.one("SELECT chat FROM messages WHERE id=?", [mid])?;
        ensure!(
            recipients.insert(dest.s("chat").to_owned()),
            "同じ宛先が複数あります"
        );
        let thread = p["threadId"]
            .as_str()
            .map_or_else(|| mid.to_string(), str::to_owned);
        db.exec("UPDATE messages SET mail_type=?,mail_priority=?,mail_subject=?,mail_payload=?,mail_body=?,mail_thread=?,mail_options=?,mail_run=?,mail_dispatch=?,steer=?,delivery=CASE WHEN ? THEN 'saved' ELSE delivery END,attachments=coalesce(?,attachments) WHERE id=?",params![kind,priority,mail_subject,payload,if p["targets"].is_null(){&p["body"]}else{&V::Null},thread,options,run,if worker_question{worker["id"].as_i64()}else{dispatch.or(worker["id"].as_i64())},false,relay||p.yes("manual"),attachments,mid])?;
        sent.push(mid);
    }
    let mut result =
        json!({"root":id,"message":sent[0],"messages":sent,"recipients":recipients,"runId":run});
    if asking {
        result["messageId"] = json!(sent[0].to_string());
        result["threadId"] = result["messageId"].clone();
        result["pending"] = json!(true);
        result["answer"] = V::Null;
        for key in ["timedOut", "cancelled", "connectionLost"] {
            result[key] = json!(false)
        }
    }
    if let (Some(did), Some(q)) = (dispatch, p["forQuestion"].as_str()) {
        question_link(db, cid, did, Some(q), &mut result)?;
    }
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
            let out = location(db, p)?;
            if c.yes("closed") && c["kind"] == "worker" {
                ensure!(db.has("SELECT 1 FROM dispatches WHERE worker=? AND state IN ('reported','failed','stopped','quota')",[cid])?,"終了した Worker を確認してください");
                db.exec("UPDATE chats SET closed=0 WHERE id=?", [cid])?;
                db.exec(
                    "UPDATE dispatches SET kept=1,release_at=NULL WHERE worker=?",
                    [cid],
                )?;
                db.ready(&db.chat(cid)?)?;
                fx.wake.push(cid.into());
            }
            Ok(out)
        }
        "local.mail" => send(db, &c, p, fx),
        "local.reply" => {
            let m=db.one("SELECT * FROM messages WHERE id=? AND role='peer' AND chat=? AND delivery IN ('queued','sent','saved')",params![p["message"],cid])?;
            ensure!(
                p["run"].is_null() || p["run"] == m["mail_run"],
                "別の Run の質問です"
            );
            let body = p.field("body", 32000)?;
            if !matches!(m.s("outcome"), "" | "unanswered") {
                let latest = db.rows(
                    "SELECT body FROM messages WHERE reply_to=? AND role='answer' ORDER BY id DESC LIMIT 1",
                    params![m["id"]],
                )?.pop().context("すでに終了しています")?;
                if latest["body"] == body {
                    return Ok(json!({"answered":m["id"],"duplicate":true}));
                }
                // Only the local coordinator can send a second answer. Helper
                // replies and replayed peer receipts must remain idempotent.
                ensure!(
                    c["kind"] != "worker"
                        && m["purpose"] == "question"
                        && m["outcome"] == "answered"
                        && !p.yes("failed")
                        && db.has(
                            "SELECT 1 FROM dispatches d JOIN items i ON d.item=i.id
                         WHERE d.id=? AND d.worker=? AND d.parent=?
                         AND d.state IN ('running','waiting','reported')
                         AND i.state NOT IN ('done','canceled')
                         AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=d.id)",
                            params![m["mail_dispatch"], m["source"], cid]
                        )?,
                    "すでに別の返答があります"
                );
                db.exec(
                    "UPDATE dispatches SET release_at=NULL WHERE id=?",
                    params![m["mail_dispatch"]],
                )?;
                rooms::follow_up(db, &c, &m, body, fx)?;
                return Ok(json!({"answered":m["id"],"duplicate":false}));
            }
            db.exec(
                "UPDATE messages SET delivery='sent',consumed=1,finished=? WHERE id=?",
                params![now(), m["id"]],
            )?;
            rooms::answer(db, &c, &m, body, p.yes("failed"), fx)?;
            Ok(json!({"answered":m["id"],"duplicate":false}))
        }
        _ => bail!("連絡先を確認してください"),
    }
}
