//! Only an explicit Stop before hand-off proves that a direct send is unwritten.
//! An interrupted turn is quoted history, never an automatic retry.
use super::*;

const BUDGET: usize = 256 * 1024;
const INTERRUPTED: &str = "\n\n[Request interrupted by user]\n\n";

pub fn register(db: &Store, chat: &str, mid: i64) -> Result<()> {
    db.exec("INSERT INTO interrupted_inputs(message,chat)
        SELECT id,chat FROM messages WHERE id=?1 AND chat=?2 AND role='owner'
        AND source IS NULL AND body<>'' AND substr(body,1,1)<>'/'
        AND NOT EXISTS (SELECT 1 FROM messages WHERE chat=?2 AND id<>?1 AND delivery IN ('running','queued','held'))",
        params![mid,chat])?;
    Ok(())
}
pub fn withdraw(db: &Store, chat: &str) -> Result<()> {
    db.exec(
        "UPDATE interrupted_inputs SET stopped=1 WHERE chat=?1 AND stopped=0
        AND message IN (SELECT id FROM messages WHERE chat=?1 AND delivery IN ('running','queued')
        AND role='owner' AND steer<>2 AND body<>'' AND substr(body,1,1)<>'/')",
        [chat],
    )?;
    Ok(())
}
pub fn forget(db: &Store, mid: i64) -> Result<()> {
    db.exec("DELETE FROM interrupted_inputs WHERE message=?", [mid])?;
    Ok(())
}
pub struct History {
    pub text: String,
    after: i64,
    through: i64,
    count: usize,
}
fn bytes(s: &str) -> usize {
    // The wire contract counts the JSON string including escapes and quotes.
    json!(s).to_string().len()
}
pub fn prepare(db: &Store, c: &V, m: &V) -> Result<Option<History>> {
    if !personal_text(c, m) {
        return Ok(None);
    }
    let after = c.n("launch");
    let mut query = db.conn.prepare(
        "SELECT i.message,m.body FROM interrupted_inputs i
        JOIN messages m ON m.id=i.message WHERE i.chat=? AND i.stopped=1 AND i.carried_by IS NULL
        AND i.message>? AND i.message<? AND m.manual_stop=1 AND m.delivery='failed'
        ORDER BY i.message DESC",
    )?;
    let mut rows = query.query(params![c["id"], after, m["id"]])?;
    let mut room = BUDGET.saturating_sub(bytes(m.s("body")));
    let framing = bytes(INTERRUPTED);
    let minimum = bytes("x");
    let mut parts = vec![];
    let mut through = 0;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        let words: String = row.get(1)?;
        let cost = bytes(&words) + framing;
        if cost + minimum > BUDGET {
            continue;
        }
        if cost <= room {
            room -= cost;
            parts.push(format!("{words}{INTERRUPTED}"));
            if through == 0 {
                through = row.get(0)?;
            }
        } else if parts.is_empty() {
            return Ok(None);
        }
        // Older entries omitted for space may not arrive after newer ones.
        count += 1;
    }
    if parts.is_empty() {
        return Ok(None);
    }
    parts.reverse();
    Ok(Some(History {
        text: parts.concat(),
        after,
        through,
        count,
    }))
}
impl History {
    pub fn claim(&self, db: &Store, c: &V, mid: i64) -> Result<()> {
        let n = db.exec(
            "UPDATE interrupted_inputs SET carried_by=? WHERE chat=? AND stopped=1
            AND carried_by IS NULL AND message>? AND message<=?
            AND EXISTS(SELECT 1 FROM chats WHERE id=?2 AND coalesce(launch,0)=?3)",
            params![mid, c["id"], self.after, self.through],
        )?;
        ensure!(n == self.count, "停止した発言が変更されました");
        Ok(())
    }
    pub fn refused(&self, db: &Store, mid: i64) -> Result<()> {
        db.exec(
            "UPDATE interrupted_inputs SET carried_by=NULL WHERE carried_by=?",
            [mid],
        )?;
        Ok(())
    }
}
