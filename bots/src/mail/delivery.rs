//! A Run and a Dispatch have separate mailboxes. A normal read commits the
//! batch in the transaction that removes the corresponding queued chat turns.
use super::*;

pub(super) const LIMIT: i64 = 50;

pub(super) fn scope(db: &Store, p: &V, chat: &V) -> Result<V> {
    if p["run"]=="run_unbound"{return Ok(V::Null);}
    let mut scope = V::Null;
    if p["run"].is_null() && let Some(ack)=p["ack"].as_str()
        && let Some(row)=db.rows("SELECT mr.dispatch,mr.run,mr.generation FROM mail_receipts mr JOIN dispatches d ON d.id=mr.dispatch
            JOIN chats c ON c.id=d.worker WHERE mr.id=?1 AND mr.chat=?2 AND d.worker=?2 AND c.closed=0 AND c.item=d.item
            AND d.id=(SELECT max(id) FROM dispatches WHERE worker=?2)
            AND (?3 IS NULL OR d.id=?3) AND (d.ended IS NULL OR d.kept=1) AND d.id=mr.generation",
            params![ack,chat,p["dispatch"]])?.pop(){return Ok(row);}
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
pub(crate) enum Transfer {
    Binding,
    Home,
    Parent { continues_worker: bool },
}

pub(crate) fn transfer(
    db: &Store,
    run: i64,
    old: &str,
    next: &str,
    reason: Transfer,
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
    // A coordinator inherits only the Run mailbox, never personal mail
    // tagged with the sender's Run. A retiring parent also returns reports
    // delivered to its own dispatch.
    // On a worker's own report its coordinator's unread follow-up still belongs
    // to that worker. Synthetic notices about unanswered questions don't.
    let parent = matches!(reason, Transfer::Parent { .. });
    let continues = matches!(reason, Transfer::Parent { continues_worker: true });
    let reopen = matches!(reason, Transfer::Home);
    let inbox=db.rows("SELECT id,delivery,consumed FROM messages WHERE chat=?1 AND
        ((mailbox='run:'||?2 AND mail_run=?2)
         OR (role='report' AND mailbox IS NULL AND mail_run=?2
             AND (item IS NULL OR item IN (SELECT id FROM items WHERE run=?2)))
         OR (?5 AND (mail_run=?2 OR (mail_run IS NULL AND item IN (SELECT id FROM items WHERE run=?2)))))
        AND NOT (coalesce(mailbox,'') LIKE 'dispatch:%' AND role IN ('answer','failure','notice')
            AND EXISTS(SELECT 1 FROM messages original WHERE original.id=messages.reply_to
                AND original.mail_sender_dispatch IS NOT NULL AND original.source=?1))
        AND role IN ('report','failure','notice','peer','answer') AND (
        (role='peer' AND purpose='question' AND outcome='' AND (consumed=0 OR ?5 OR
            (?6 AND mail_taker=?1 AND EXISTS(SELECT 1 FROM worker_questions q WHERE q.message=messages.id
                AND q.first_answer IS NULL AND q.told IS NULL)))) OR
        (consumed=0 AND coalesce(mail_type,CASE WHEN role IN ('report','failure') THEN 'worker_done' WHEN role='notice' THEN 'status' END)
            IN ('worker_done','escalation','status')))
        AND NOT (?3 AND source IS ?4 AND coalesce(mail_type,'status')='status'
                 AND role IN ('peer','answer','notice')
                 AND coalesce(purpose,'') NOT IN ('unanswered','awaiting_owner','question'))
        AND delivery NOT IN ('failed','canceled') ORDER BY id",params![old,run,continues,next,parent,reopen])?;
    if inbox.is_empty() {
        return Ok(());
    }
    let live = db.ready(&db.chat(next)?).is_ok();
    let mut wake = false;
    for message in inbox {
        // A reopened ask is watched again only once its successor takes it.
        if message.yes("consumed") {
            db.exec("DELETE FROM request_watches WHERE request=?",params![message["id"]])?;
        }
        let delivery = if message["delivery"] == "saved" {
            "saved"
        } else if live {
            wake = true;
            "queued"
        } else {
            "held"
        };
        db.exec("UPDATE messages SET chat=?1,consumed=0,mail_taker=NULL,mail_run=?2,delivery=?3,finished=NULL,mailbox='run:'||?2 WHERE id=?4",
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
        transfer(db, row.n("id"), old, row.s("chat"), Transfer::Parent { continues_worker }, fx)?;
    }
    Ok(())
}

// Keep a helper's creator visible as provenance in the task history. Once
// its dispatch settles, new reports and questions go to the run coordinator.
pub(crate) fn receiver(db: &Store, dispatch: &V) -> Result<String> {
    let parent = dispatch.s("parent");
    let owner=db.rows("SELECT r.chat FROM items i JOIN runs r ON r.id=i.run
        JOIN dispatches child ON child.item=i.id AND child.id=?3
        WHERE i.id=?1 AND r.chat<>?2
        AND EXISTS(SELECT 1 FROM dispatches d JOIN items x ON x.id=d.item WHERE d.worker=?2 AND x.run=r.id)
        AND NOT EXISTS(SELECT 1 FROM dispatches d JOIN items x ON x.id=d.item JOIN chats c ON c.id=d.worker
            WHERE d.worker=?2 AND x.run=r.id AND d.state IN ('running','waiting') AND d.ended IS NULL
            AND c.kind='worker' AND c.closed=0 AND c.item=x.id
            AND d.id=coalesce(json_extract(child.start_facts,'$.creatorDispatchId'),d.id))",
        params![dispatch["item"],parent,dispatch["id"]])?;
    Ok(owner.first().map_or(parent, |r| r.s("chat")).to_owned())
}

// The chat used for delivery is not the mailbox address. A helper reports to
// the original creator dispatch while it can receive mail, then to the Run.
// A decision always belongs to the Run. Peer tasks have a separate relay.
pub(crate) fn report_mailbox(db: &Store, d: &V, force_run: bool) -> Result<Option<String>> {
    let Some(run)=d["run"].as_i64() else { return Ok(None) };
    if !force_run {
        if db.has("SELECT 1 FROM peer_receipts WHERE dispatch=?",params![d["id"]])? {
            return Ok(None);
        }
        if let Some(creator)=db.rows("SELECT parent.id FROM dispatches parent
            JOIN dispatches child ON child.id=?1 AND child.parent=parent.worker
            JOIN items i ON i.id=parent.item JOIN chats c ON c.id=parent.worker
            WHERE i.run=?2 AND c.kind='worker' AND c.closed=0 AND c.item=i.id
            AND parent.ended IS NULL AND parent.state IN ('running','waiting')
            AND parent.id=coalesce(json_extract(child.start_facts,'$.creatorDispatchId'),parent.id)
            ORDER BY parent.id DESC LIMIT 1",params![d["id"],run])?.first(){
            return Ok(Some(format!("dispatch:{}",creator["id"])));
        }
    }
    Ok(Some(format!("run:{run}")))
}
