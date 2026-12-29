//! A Run and a Dispatch have separate mailboxes. A normal read commits the
//! batch in the transaction that removes the corresponding queued chat turns.
use super::*;

pub(super) const LIMIT: i64 = 50;

pub(super) fn scope(db: &Store, p: &V, chat: &V) -> Result<V> {
    let mut scope = V::Null;
    if p["dispatch"].is_null() {
        if p["run"].is_number() {
            scope = db
                .one(
                    "SELECT id AS run,generation FROM runs WHERE id=? AND chat=?",
                    params![p["run"], chat],
                )
                .context("この会話が担当する計画ではありません")?;
        } else {
            scope=db.rows("SELECT r.id AS run,r.generation FROM settings s JOIN runs r ON s.name='run/'||r.chat AND CAST(s.value AS INTEGER)=r.id WHERE r.chat=?",params![chat])?.pop().unwrap_or_default();
        }
    }
    if scope.is_null() {
        let dispatch=db.rows("SELECT d.id AS dispatch,i.run,d.id AS generation FROM dispatches d JOIN items i ON i.id=d.item WHERE (d.worker=?1 OR (d.worker IS NULL AND d.recipient=?1)) AND d.state IN ('running','waiting') ORDER BY d.id DESC LIMIT 1",params![chat])?.pop().unwrap_or_default();
        ensure!(
            p["dispatch"].is_null() || p["dispatch"] == dispatch["dispatch"],
            "この会話の現在の委任ではありません"
        );
        scope = dispatch;
    }
    if !p["ack"].is_null() {
        let id = p.field("ack", 128)?;
        ensure!(!scope.is_null() && db.has("SELECT 1 FROM mail_receipts WHERE id=? AND chat=? AND run IS ? AND dispatch IS ? AND generation=?",params![id,chat,scope["run"],scope["dispatch"],scope["generation"]])?,"この受信箱の受領番号が必要です。メッセージ番号は使えません");
    }
    Ok(scope)
}

pub(super) fn receipt(
    db: &Store,
    p: &V,
    chat: &V,
    scope: &V,
    take: bool,
    result: &mut V,
) -> Result<()> {
    if scope.is_null() {
        return Ok(());
    }
    result["runId"] = scope["run"].clone();
    if !scope["dispatch"].is_null() {
        result["dispatchId"] = scope["dispatch"].clone();
    }
    result["acknowledged"] = p["ack"].clone();
    if !take {
        return Ok(());
    }
    for key in ["replayed", "cancelled", "timedOut", "connectionLost"] {
        result[key] = json!(false)
    }
    result["deliveryId"] = V::Null;
    let messages = result["messages"].as_array().unwrap();
    if !messages.is_empty() {
        let delivery = format!("delivery_{}", uid());
        let ids = messages.iter().map(|m| m.n("id")).collect::<Vec<_>>();
        db.exec("INSERT INTO mail_receipts(id,chat,run,dispatch,generation,message_ids,acknowledged) VALUES(?,?,?,?,?,?,?)",params![delivery,chat,scope["run"],scope["dispatch"],scope["generation"],ids,now()])?;
        result["deliveryId"] = json!(delivery);
        result["deliveryAcknowledged"] = json!(true);
    } else if !p["ack"].is_null() && !p.yes("wait") {
        result["next"] =
            json!("すでに受領済みです。新しい連絡を読むには ack を外して確認してください。");
    }
    Ok(())
}

// The mailbox (recipient) owns pending requests. A taken question can still
// need an answer. Progress and completion reports only move when unread.
pub(crate) fn transfer(
    db: &Store,
    run: i64,
    old: &str,
    next: &str,
    continues_worker: bool,
    fx: &mut Effects,
) -> Result<()> {
    if old == next || next.is_empty() {
        return Ok(());
    }
    // Invalidate old delivery tokens even if the home change already moved all mail.
    db.exec(
        "DELETE FROM mail_receipts WHERE chat=? AND run=?",
        params![old, run],
    )?;
    // On a worker's own report its coordinator's unread follow-up still belongs
    // to that worker. Synthetic notices about unanswered questions don't.
    let inbox=db.rows("SELECT id,delivery FROM messages WHERE chat=?1 AND
        (mail_run=?2 OR (mail_run IS NULL AND item IN (SELECT id FROM items WHERE run=?2)))
        AND role IN ('report','failure','notice','peer','answer') AND (
        (role='peer' AND purpose='question' AND outcome='') OR
        (consumed=0 AND coalesce(mail_type,CASE WHEN role IN ('report','failure') THEN 'worker_done' WHEN role='notice' THEN 'status' END)
            IN ('worker_done','escalation','status')))
        AND NOT (?3 AND source IS ?4 AND coalesce(mail_type,'status')='status'
                 AND role IN ('peer','answer','notice')
                 AND coalesce(purpose,'') NOT IN ('unanswered','awaiting_owner','question'))
        AND delivery NOT IN ('failed','canceled') ORDER BY id",params![old,run,continues_worker,next])?;
    if inbox.is_empty() {
        return Ok(());
    }
    let live = db.ready(&db.chat(next)?).is_ok();
    let mut wake = false;
    for message in inbox {
        let delivery = if message["delivery"] == "saved" {
            "saved"
        } else if live {
            wake = true;
            "queued"
        } else {
            "held"
        };
        db.exec("UPDATE messages SET chat=?,consumed=0,mail_taker=NULL,mail_run=?,delivery=?,finished=NULL WHERE id=?",
            params![next,run,delivery,message["id"]])?;
    }
    if wake {
        fx.wake.push(next.to_owned())
    }
    Ok(())
}

pub(crate) fn hand_back(
    db: &Store,
    old: &str,
    continues_worker: bool,
    fx: &mut Effects,
) -> Result<()> {
    let runs = db.rows(
        "SELECT DISTINCT r.id,r.chat FROM dispatches d JOIN items i ON d.item=i.id
        JOIN runs r ON r.id=i.run WHERE d.parent=?1 AND r.chat<>?1 AND d.worker IS NOT NULL",
        [old],
    )?;
    for row in runs {
        transfer(db, row.n("id"), old, row.s("chat"), continues_worker, fx)?;
    }
    Ok(())
}

// Keep a helper's creator visible as provenance in the task history. Once
// its dispatch settles, new reports and questions go to the run coordinator.
pub(crate) fn receiver(db: &Store, dispatch: &V) -> Result<String> {
    let parent = dispatch.s("parent");
    let owner=db.rows("SELECT r.chat FROM items i JOIN runs r ON r.id=i.run
        WHERE i.id=?1 AND r.chat<>?2
        AND EXISTS(SELECT 1 FROM dispatches d JOIN items x ON x.id=d.item WHERE d.worker=?2 AND x.run=r.id)
        AND NOT EXISTS(SELECT 1 FROM dispatches d JOIN items x ON x.id=d.item WHERE d.worker=?2 AND x.run=r.id AND d.state IN ('running','waiting'))",
        params![dispatch["item"],parent])?;
    Ok(owner.first().map_or(parent, |r| r.s("chat")).to_owned())
}
