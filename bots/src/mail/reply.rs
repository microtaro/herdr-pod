//! Claim an answer in the same write as its delivery. A second reply never
//! replaces the first answer returned by a waiting Worker.
use super::*;

pub(crate) fn sender_active(db: &Store, m: &V) -> Result<bool> {
    if !m["mail_sender_dispatch"].is_number() {
        return Ok(true);
    }
    db.has("SELECT 1 FROM dispatches d JOIN chats c ON c.id=d.worker WHERE d.id=? AND d.worker=? AND c.item=d.item
        AND c.closed=0 AND d.ended IS NULL AND d.state IN ('running','waiting') AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id)",
        params![m["mail_sender_dispatch"],m["source"]])
}

pub(crate) fn return_dispatch(m: &V) -> &V {
    if m["mail_sender_dispatch"].is_number() {
        &m["mail_sender_dispatch"]
    } else {
        &m["mail_dispatch"]
    }
}

fn newer(db: &Store, c: &V, m: &V) -> Result<Option<V>> {
    let Some(next)=db.rows("SELECT n.id FROM messages n WHERE n.source=?2 AND n.id>?3
        AND (n.chat=?1 OR (?5='run:'||?7 AND n.mail_run=?7
            AND EXISTS(SELECT 1 FROM runs WHERE id=?7 AND chat=?1)))
        AND n.role IN ('peer','notice','report') AND coalesce(n.mail_type,'status')<>'heartbeat'
        AND n.mailbox IS ?5
        AND (coalesce(n.mail_thread,CAST(n.id AS TEXT))=coalesce(?4,CAST(?3 AS TEXT))
            OR ?5 LIKE 'dispatch:%'
            OR (n.mail_sender_dispatch=?6 AND NOT EXISTS(SELECT 1 FROM mail_requests WHERE message=?3)))
        AND NOT EXISTS(SELECT 1 FROM messages a WHERE a.reply_to=n.id AND a.role IN ('answer','failure'))
        ORDER BY n.id DESC LIMIT 1",params![c["id"],m["source"],m["id"],m["mail_thread"],m["mailbox"],m["mail_sender_dispatch"],m["mail_run"]])?.pop()
        else{return Ok(None)};
    let id = next.n("id");
    Ok(Some(
        json!({"code":"superseded_reply","recipient":m["source"],"messageId":id.to_string(),
        "message":format!("同じ相手から新しい連絡 #{id} が届いています。回答を見直してください。")}),
    ))
}
fn generation(db: &Store, c: &V, m: &V, q: &V) -> Result<Option<i64>> {
    if q.is_null() {
        return Ok(None);
    }
    if c["kind"] == "worker" {
        ensure!(db.has("SELECT 1 FROM dispatches d JOIN items i ON i.id=d.item
            WHERE d.worker=?1 AND d.item=?2 AND d.ended IS NULL AND d.state IN ('running','waiting')
            AND i.run IS ?3 AND (d.id=(SELECT json_extract(start_facts,'$.creatorDispatchId') FROM dispatches WHERE id=?4)
               OR ?5='dispatch:'||d.id)",params![c["id"],c["item"],m["mail_run"],q["dispatch"],m["mailbox"]])?,
            "consumer_fenced: 親の割当が変わりました");
        return Ok(None);
    }
    if m["mail_run"].is_null() {
        return Ok(None);
    }
    let run = db
        .one(
            "SELECT generation FROM runs WHERE id=? AND chat=?",
            params![m["mail_run"], c["id"]],
        )
        .context("consumer_fenced")?;
    Ok(Some(run.n("generation")))
}
fn can_continue(db: &Store, q: &V, generation: Option<i64>, closed: bool) -> Result<bool> {
    if generation.is_none() || !closed && !q["generation"].is_number() {
        return Ok(false);
    }
    let did = q.n("dispatch");
    db.has("SELECT 1 FROM dispatches d JOIN chats c ON c.id=d.worker WHERE d.id=?1 AND c.item=d.item
        AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id) AND c.closed=0
        AND d.id=(SELECT max(id) FROM dispatches WHERE item=d.item) AND d.start_issue IS NULL
        AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=d.id)
        AND NOT EXISTS(SELECT 1 FROM dispatches x WHERE x.retry_of=d.id OR x.follow_up_of=d.id)
        AND json_extract(d.start_facts,'$.closing') IS NULL
        AND ((?2=0 AND d.ended IS NULL AND d.state IN ('running','waiting'))
            OR d.state='reported' AND d.ended IS NOT NULL AND json_extract(d.report_data,'$.outcome')='succeeded')",
        params![did,closed])
}
pub(super) fn apply(db: &Store, c: &V, p: &V, fx: &mut Effects) -> Result<V> {
    rooms::verify_origin(db, p)?;
    ensure!(
        p["on"].is_null() && p["onClient"].is_null() && p["to"].is_null() && p["target"].is_null(),
        "request_mismatch: 返信には元の会話を使ってください"
    );
    db.ready(c)?;
    if let Some(actor) = p["_mailActor"].as_str() {
        ensure!(
            c.n("pid") > 0 && actor == hash(c.s("token")),
            "consumer_fenced"
        );
    }
    let mut m = db.one(
        "SELECT * FROM messages WHERE id=?1 AND (chat=?2 OR
         (consumed=1 AND mailbox='run:'||mail_run AND EXISTS(
            SELECT 1 FROM runs r WHERE r.id=messages.mail_run AND r.chat=?2)))",
        params![p["message"], c["id"]],
    )?;
    ensure!(
        p["run"].is_null() || p["run"] == m["mail_run"],
        "dispatch_run_mismatch: 別の Run の質問です"
    );
    ensure!(
        m["mail_type"] != "worker_done" && m["role"] != "report",
        "dispatch_inactive: 終了報告には返信できません"
    );
    ensure!(
        m["role"] == "peer"
            && (matches!(m.s("delivery"), "sent" | "queued" | "saved" | "running")
                || (m["delivery"] == "failed"
                    && m["outcome"] == ""
                    && db.has(
                        "SELECT 1 FROM mail_requests WHERE message=? AND target=? AND outcome=''",
                        params![m["id"], c["id"]]
                    )?))
            && m["purpose"] != "status",
        "invalid_argument: 返信できる依頼を選んでください"
    );
    let body = p.field("body", 32000)?;
    let q = db
        .rows(
            "SELECT * FROM worker_questions WHERE message=?",
            params![m["id"]],
        )?
        .pop()
        .unwrap_or_default();
    let generation = generation(db, c, &m, &q)?;
    let bot = db.has(
        "SELECT 1 FROM mail_requests WHERE message=?",
        params![m["id"]],
    )?;
    if bot {
        ensure!(
            m["mail_type"] != "status",
            "invalid_argument: 状況連絡には返信できません"
        );
    }
    if let Some(did) = m.s("mailbox").strip_prefix("dispatch:") {
        ensure!(db.has("SELECT 1 FROM dispatches d WHERE d.id=? AND coalesce(d.worker,d.recipient)=? AND d.ended IS NULL
            AND d.state IN ('running','waiting')",params![did,c["id"]])?,"consumer_fenced");
    } else if m.s("mailbox").starts_with("run:") {
        ensure!(
            db.has(
                "SELECT 1 FROM runs WHERE id=? AND chat=?",
                params![m["mail_run"], c["id"]]
            )?,
            "consumer_fenced"
        );
    }
    if q.is_null() && m["mail_sender_dispatch"].is_number() {
        ensure!(
            sender_active(db, &m)?,
            "dispatch_inactive: この Worker は終了しています"
        );
    }
    let mut result = json!({"answered":m["id"],"duplicate":false});
    if !matches!(m.s("outcome"), "" | "unanswered" | "dropped") {
        if c["room"].is_string() && bot {
            bail!("already_answered: グループの依頼には回答済みです");
        }
        let latest=db.rows("SELECT body FROM messages WHERE reply_to=? AND (role='answer' OR role='outgoing' AND purpose='peer-reply') ORDER BY id DESC LIMIT 1",params![m["id"]])?.pop();
        if latest.as_ref().is_some_and(|answer| answer["body"] == body) {
            result["duplicate"] = json!(true);
            return Ok(result);
        }
        let closed = m["outcome"] == "closed";
        if closed {
            ensure!(
                !p.yes("failed") && !q.is_null() && can_continue(db, &q, generation, true)?,
                "dispatch_inactive"
            );
            ensure!(
                db.exec(
                    "UPDATE messages SET outcome='answered' WHERE id=? AND outcome='closed'",
                    params![m["id"]]
                )? == 1,
                "answer_conflict"
            );
        } else {
            ensure!(
                m["outcome"] == "answered"
                    && !p.yes("failed")
                    && (bot && matches!(m.s("purpose"), "question" | "handoff")
                        || !q.is_null() && can_continue(db, &q, generation, false)?),
                "answer_conflict: すでに別の返答があります"
            );
        }
        if !q.is_null() {
            db.exec(
                "UPDATE dispatches SET release_at=NULL WHERE id=?",
                params![q["dispatch"]],
            )?;
        }
        rooms::follow_up(db, c, &m, body, fx)?;
    } else {
        // A local sender can still receive a correction after an unanswered
        // notice. The remote sender stops checking when status is final.
        if m["source"].is_null() {
            ensure!(
                peer::messages::received(db, c.s("id"), m.n("id"))?,
                "request_mismatch: 元の返信先を確認できません。返信は送信していません"
            );
            ensure!(
                m.s("outcome").is_empty()
                    && (m["delivery"] != "sent"
                        || db.has(
                            "SELECT 1 FROM request_watches WHERE request=? AND told=0",
                            [m.n("id")]
                        )?),
                "request_mismatch: この依頼は回答なしで終了しました。返信は送信していません"
            );
        }
        if !q.is_null() {
            ensure!(db.has("SELECT 1 FROM dispatches d JOIN chats h ON h.id=d.worker
                WHERE d.id=? AND d.worker=? AND d.item=h.item AND d.id=(SELECT max(id) FROM dispatches WHERE worker=h.id)",
                params![q["dispatch"],m["source"]])?,"dispatch_inactive");
        }
        if m["delivery"] == "failed" {
            db.exec(
                "UPDATE chats SET retry_message=NULL,retry_at=NULL WHERE id=? AND retry_message=?",
                params![c["id"], m["id"]],
            )?;
        }
        // A reply from inside the current turn must not invalidate its own process.
        db.exec("UPDATE messages SET delivery=CASE WHEN delivery='running' THEN delivery ELSE 'sent' END,consumed=1,
            finished=CASE WHEN delivery='running' THEN finished ELSE ? END WHERE id=?",params![now(),m["id"]])?;
        // A plain notification never auto-replies, but an explicit mailbox reply does.
        if m["purpose"] == "mention" && m["mail_type"].is_string() {
            m["purpose"] = json!("reply");
        }
        if bot && m["purpose"]=="handoff" && c["room"].is_null() && db.has(
            "SELECT 1 FROM mail_requests WHERE message=? AND target=? AND outcome='' AND paused_through=?",
            params![m["id"],c["id"],c["stopped"]])?{
            m["_resumeHandoff"]=json!(true);
        }
        rooms::answer(db, c, &m, body, p.yes("failed"), fx)?;
    }
    if let Some(w) = newer(db, c, &m)? {
        result["warnings"] = json!([w]);
    }
    Ok(result)
}

pub(crate) fn recorded(db: &Store, c: &V, m: &V, answer: i64) -> Result<()> {
    db.exec("UPDATE worker_questions SET first_answer=?1,generation=(SELECT generation FROM runs WHERE id=?2 AND chat=?3)
        WHERE message=?4 AND first_answer IS NULL",params![answer,m["mail_run"],c["id"],m["id"]])?;
    db.exec(
        "UPDATE mail_requests SET answered=coalesce(answered,?) WHERE message=?",
        params![answer, m["id"]],
    )?;
    db.exec(
        "UPDATE request_watches SET told=1,held=0 WHERE request=?",
        params![m["id"]],
    )?;
    if m["purpose"] == "question" {
        db.exec(
            "UPDATE messages SET outcome='answered' WHERE outcome='' AND id IN (
            SELECT l.child FROM request_children l JOIN mail_requests r ON r.message=l.child
            WHERE l.parent=? AND r.sender=r.recipient AND r.outcome='')",
            params![m["id"]],
        )?;
    }
    // Never alter the original reply text. The correction is presentation metadata.
    let mut seen = false;
    for notice in db.rows(
        "SELECT id,consumed FROM messages WHERE reply_to=? AND source=? AND chat=?
            AND mail_run IS ? AND mail_thread IS ? AND role='notice'
            AND purpose IN ('unanswered','dropped') ORDER BY id DESC LIMIT 1",
        params![
            m["id"],
            m["chat"],
            m["source"],
            m["mail_run"],
            m["mail_thread"]
        ],
    )? {
        seen |= notice.yes("consumed");
        db.exec("UPDATE messages SET consumed=1,delivery=CASE WHEN delivery IN ('queued','held') THEN 'saved' ELSE delivery END,
            purpose='superseded' WHERE id=?",params![notice["id"]])?;
    }
    if seen {
        db.exec(
            "UPDATE messages SET card=json_object('correction',1) WHERE id=?",
            [answer],
        )?;
    }
    Ok(())
}
