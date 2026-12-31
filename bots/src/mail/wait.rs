//! A short-lived entry lets a concurrent send see who is actually waiting
//! across CLI and desktop processes. A crashed process cannot hold it forever.
use super::*;
pub(super) struct Wait<'a> {
    db: &'a Store,
    id: String,
    until: i64,
}
impl Drop for Wait<'_> {
    fn drop(&mut self) {
        let _ = self
            .db
            .exec("DELETE FROM mail_waiters WHERE id=?", [&self.id]);
    }
}
impl<'a> Wait<'a> {
    pub(super) fn new(
        db: &'a Store,
        p: &V,
        scope: &V,
        question: Option<i64>,
        deadline: Duration,
    ) -> Result<Self> {
        validate(db,p)?;
        let waiter = Self {
            db,
            id: uid(),
            until: now() + deadline.as_millis() as i64,
        };
        let chat = db.chat(p.s("chat"))?;
        let token = chat["token"].as_str().map(hash);
        let types = p
            .s("types")
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>();
        db.exec("DELETE FROM mail_waiters WHERE expires<=?", [now()])?;
        db.exec("INSERT INTO mail_waiters(id,chat,dispatch,question,token,types,expires) VALUES(?,?,?,?,?,?,?)",
            params![waiter.id,chat["id"],scope["dispatch"],question,token,types,waiter.until.min(now()+5000)])?;
        Ok(waiter)
    }
    pub(super) fn renew(&self) -> Result<()> {
        self.db.exec(
            "UPDATE mail_waiters SET expires=? WHERE id=?",
            params![self.until.min(now() + 5000), self.id],
        )?;
        Ok(())
    }
}
pub(crate) fn listening(
    db: &Store,
    chat: &V,
    dispatch: Option<i64>,
    question: Option<i64>,
    kind: &str,
) -> Result<bool> {
    let token = chat["token"].as_str().map(hash);
    db.has("SELECT 1 FROM mail_waiters WHERE chat=?1 AND dispatch IS ?2 AND question IS ?3 AND token IS ?4 AND expires>?5
        AND (types='[]' OR ?6 IN (SELECT value FROM json_each(types)))",
        params![chat["id"],dispatch,question,token,now(),kind])
}
pub(super) fn validate(db: &Store, p: &V) -> Result<()> {
    rooms::verify_origin(db,p)?;
    if let Some(generation) = p["_checkGeneration"].as_str() {
        let c = db.chat(p.s("chat")).context("consumer_fenced")?;
        ensure!(
            c.n("pid") > 0
                && !c.s("token").is_empty()
                && generation == hash(c.s("token"))
                && db.ready(&c).is_ok(),
            "consumer_fenced: 待機中に会話の接続が変わりました"
        );
    }
    Ok(())
}
pub(super) fn cancelled(out: &mut V) {
    out["cancelled"] = json!(true);
    out["connectionLost"] = json!(true);
    out["timedOut"] = json!(false);
}

pub(crate) fn reserved(db: &Store, c: &V, m: &V) -> Result<bool> {
    if matches!(m.s("role"), "answer" | "notice")
        && m["reply_to"].is_number()
        && listening(db, c, None, Some(m.n("reply_to")), "status")?
    {
        return Ok(true);
    }
    if let Some(did) = m
        .s("mailbox")
        .strip_prefix("dispatch:")
        .and_then(|d| d.parse().ok())
    {
        return listening(db, c, Some(did), None, m.s("mail_type"));
    }
    if m["mailbox"].is_null() && m["mail_type"].is_string() {
        let dispatch = db
            .rows(
                "SELECT d.id FROM dispatches d JOIN items i ON d.item=i.id
            WHERE d.worker=?1 AND d.item=?2 AND d.ended IS NULL AND (?3 IS NULL OR i.run=?3)
            ORDER BY d.id DESC LIMIT 1",
                params![c["id"], c["item"], m["mail_run"]],
            )?
            .pop();
        if let Some(d) = dispatch {
            return listening(db, c, Some(d.n("id")), None, m.s("mail_type"));
        }
    }
    Ok(false)
}

// Notifications are hints. Polling them immediately before a read is safe:
// this transaction still queries the authoritative mailbox.
pub(super) fn disconnected(db: &Store) -> bool {
    db.mail_wake.as_ref().is_some_and(|channel| {
        matches!(
            channel.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        )
    })
}
