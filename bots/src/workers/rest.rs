//! A finished chat turn is not a worker completion. Remember the last turn
//! durably until a new instruction, a deliberate wait or a single escalation.
use super::*;

const QUIET_MS: i64 = 1_500;

pub(crate) fn watch(db: &Store, d: &V, m: &V) -> Result<()> {
    if !matches!(d.s("state"), "running" | "waiting") {
        return Ok(());
    }
    db.exec(
        "INSERT INTO worker_rest(dispatch,message,due)
       VALUES(?,?,?) ON CONFLICT(dispatch) DO UPDATE
       SET message=excluded.message,due=excluded.due
       WHERE worker_rest.message<excluded.message",
        params![d["id"], m["id"], now() + QUIET_MS],
    )?;
    Ok(())
}

/// The worker ended its turn, but work that it launched can still wake it.
pub(crate) fn hold(db: &Store, id: &str, until: i64) -> Result<()> {
    db.exec(
        "UPDATE worker_rest SET due=?1 WHERE due<?1 AND dispatch IN
         (SELECT id FROM dispatches WHERE worker=?2 AND ended IS NULL)",
        params![until, id],
    )?;
    Ok(())
}

/// Its terminal is gone, so no background work can answer any more.
pub(crate) fn hurry(db: &Store, id: &str, fx: &mut Effects) -> Result<()> {
    let at = now();
    db.exec(
        "UPDATE worker_rest SET due=?1 WHERE due>?1 AND dispatch IN
         (SELECT id FROM dispatches WHERE worker=?2 AND ended IS NULL)",
        params![at, id],
    )?;
    due(db, Some(id), at, fx)
}

pub(crate) fn deadline(db: &Store, id: &str) -> Result<Option<i64>> {
    Ok(db
        .rows(
            "SELECT w.due FROM worker_rest w JOIN dispatches d ON d.id=w.dispatch
        WHERE d.worker=? AND d.ended IS NULL AND w.due IS NOT NULL
          AND json_extract(d.start_facts,'$.closing') IS NULL ORDER BY w.due LIMIT 1",
            [id],
        )?
        .first()
        .and_then(|r| r["due"].as_i64()))
}

fn preview(text: &str) -> String {
    let redacted = dock::redact(text, &mut vec![], false);
    let text = redacted.trim();
    let mut len = 0;
    for (i, ch) in text.char_indices().rev() {
        len += ch.len_utf16();
        if len > 2000 {
            return format!("…{}", &text[i + ch.len_utf8()..]);
        }
    }
    text.to_owned()
}

/// The due marker, escalation and its wake-up belong to the same transaction.
/// Do not wake the parent on behalf of a later turn or disclose private mail.
pub(crate) fn due(db: &Store, worker: Option<&str>, at: i64, fx: &mut Effects) -> Result<()> {
    let rows = db.rows(
        "SELECT w.dispatch AS id,w.message,d.parent,d.worker,d.item,d.state,d.ended,i.run,
        m.root,m.delivery,c.closed,c.stopped,c.title,d.explicit_message,
        json_extract(d.start_facts,'$.closing') IS NOT NULL AS closing
        FROM worker_rest w JOIN dispatches d ON d.id=w.dispatch
        JOIN items i ON i.id=d.item JOIN messages m ON m.id=w.message AND m.chat=d.worker
        JOIN chats c ON c.id=d.worker
        WHERE w.due<=?1 AND (?2 IS NULL OR d.worker=?2)",
        params![at, worker],
    )?;
    for d in rows {
        let mid = d.n("message");
        let cid = d.s("worker");
        if db.exec(
            "UPDATE worker_rest SET due=NULL WHERE dispatch=? AND message=? AND due IS NOT NULL",
            params![d["id"], mid],
        )? != 1
        {
            continue;
        }
        if d["state"] != "running"
            || d["ended"].is_number()
            || d["delivery"] != "sent"
            || d.yes("closing")
            || d.yes("closed")
            || d.yes("stopped")
            || d.n("explicit_message") >= mid
        {
            continue;
        }
        if db.has("SELECT 1 FROM messages WHERE chat=?1 AND
                (delivery IN ('queued','running','held') OR (id>?2 AND delivery='sent' AND role NOT IN ('agent','progress','tool','outgoing','woken')))
            UNION ALL SELECT 1 FROM dispatches WHERE parent=?1 AND ended IS NULL AND state IN ('running','waiting')
            UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'
            UNION ALL SELECT 1 FROM questions WHERE origin=?1 AND answer IS NULL AND canceled=0
            UNION ALL SELECT 1 FROM requests WHERE chat=?1 AND state='open'
            UNION ALL SELECT 1 FROM gates WHERE requester=?3 AND responded IS NULL
            UNION ALL SELECT 1 FROM messages WHERE source=?1 AND role='peer' AND purpose='question' AND outcome='' AND delivery IN ('running','queued','sent','saved')",
            params![cid,mid,d["id"]])? {continue}
        let parent = mail::delivery::receiver(db, &d)?;
        if !db.has("SELECT 1 FROM chats WHERE id=? AND closed=0", [&parent])? {
            continue;
        }
        let output=db.rows("SELECT body FROM messages WHERE chat=? AND reply_to=? AND role='agent' ORDER BY id DESC LIMIT 1",
            params![cid,mid])?.pop().map(|v| preview(v.s("body"))).unwrap_or_default();
        let mut body = format!(
            "Worker「{}」は仕事 #{} の完了報告 (worker_done) を送らずに応答を終えました。委任は継続中です。作業状況を確認し、続ける場合は同じ Worker に指示してください。",
            d.s("title"),
            d.n("item")
        );
        if !output.is_empty() {
            body.push_str("\n最後の出力\n");
            body.push_str(&output)
        }
        let payload = json!({"dispatchId":d.n("id").to_string(),"taskId":d.n("item").to_string(),
          "handle":format!("orca_session_id:{cid}"),"stopReason":"finished"});
        let notice=db.add(&parent,"notice",&body,true,&json!({"source":cid,"root":d["root"],"reply_to":mid,"item":d["item"],"purpose":"worker_stopped"}))?;
        db.exec("UPDATE messages SET mail_type='escalation',mail_priority='high',mail_subject='Worker stopped without reporting',
          mail_run=?,mail_dispatch=?,mail_payload=? WHERE id=?",params![d["run"],d["id"],payload.to_string(),notice])?;
        group::inbox::report(db, &parent, d.n("id"), notice)?;
        fx.wake.push(parent);
    }
    Ok(())
}
