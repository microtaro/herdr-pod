//! Claude answered by itself after its background work ended. The answer gets
//! its own turn, linked to the message that launched the work. No input is
//! recorded, because nobody sent one.
use super::*;

pub(super) const ROLE: &str = "woken";
/// How long a worker may stay silent before its parent hears about it, counted
/// from the end of its background work. Orca has no such value. It keeps the
/// worker waiting while work runs. The length follows CLAUDE_CHILD_WAKE_LEASE_MS.
pub(super) const LEASE_MS: i64 = 60_000;

fn insert(db: &Store, c: &V, origin: Option<i64>, delivery: &str) -> Result<i64> {
    let source = match origin {
        Some(id) => db
            .rows(
                "SELECT id,root,item,depth FROM messages WHERE id=? AND chat=?",
                params![id, c["id"]],
            )?
            .pop(),
        None => None,
    }
    .unwrap_or_default();
    db.exec(
        "INSERT INTO messages(chat,role,body,created,delivery,item,reply_to,root,depth,purpose)
         VALUES(?,?,'',?,?,?,?,?,?,?)",
        params![c["id"], ROLE, now(), delivery, source["item"], source["id"], source["root"], source.n("depth"), ROLE],
    )?;
    let id = db.last();
    if source["root"].is_null() {
        db.exec("UPDATE messages SET root=id WHERE id=?", [id])?;
    }
    Ok(id)
}

/// Open the turn before reading its output, so that Stop, permission requests
/// and a crash all find a running turn. It waits behind no queued input.
pub(super) fn open(
    db: &Store,
    writes: Option<&runtime::GroupWrites>,
    id: &str,
    token: &str,
    session: &str,
    origin: Option<i64>,
) -> Result<Option<(V, V, V)>> {
    db.delivery_tx(writes, || {
        let c = db.chat(id)?;
        ensure!(c["token"] == token && !c.yes("closed"), "この会話は終了しました");
        // The conversation was rewound in the meantime.
        if c.s("session") != session {
            return Ok(None);
        }
        if c["kind"] == "worker" {
            if dock::closing::pending(db, id)? {
                return Ok(None);
            }
            db.exec("DELETE FROM worker_rest WHERE dispatch IN (SELECT id FROM dispatches WHERE worker=?)", [id])?;
        }
        let b = db.bot(c.s("bot"))?;
        let mid = insert(db, &c, origin, "running")?;
        if matches!(c.s("kind"), "home" | "chat") {
            db.exec("DELETE FROM settings WHERE name='chat.idle/'||?", [id])?;
        }
        Ok(Some((c, b, db.one("SELECT * FROM messages WHERE id=?", [mid])?)))
    })
}

/// A late answer that arrived while another input was already on its way.
fn record(db: &Store, c: &V, origin: Option<i64>, frame: &V) -> Result<Option<i64>> {
    let text = frame.s("result");
    let failed = frame.yes("is_error");
    let visible = silence::text(text);
    if !failed && visible.trim().is_empty() {
        return Ok(None);
    }
    let mid = insert(db, c, origin, if failed { "failed" } else { "sent" })?;
    db.exec(
        "UPDATE messages SET finished=created,error=? WHERE id=?",
        params![if failed { format!("Claude {}", cut(text, 2000)) } else { String::new() }, mid],
    )?;
    if !failed {
        let turn = db.one("SELECT root,item FROM messages WHERE id=?", [mid])?;
        db.add(
            c.s("id"),
            "agent",
            &cut(visible, 30_000),
            false,
            &json!({"reply_to":mid,"item":turn["item"],"root":turn["root"]}),
        )?;
    }
    Ok(Some(mid))
}

/// Some stops leave the stop fence of the conversation where it is: a pause of
/// its bot, and the stop of a single turn of a finished worker.
pub(crate) fn goal_fence(db: &Store, c: &V) -> Result<()> {
    if c["agent"] == "codex" && c["kind"] != "group" {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value)
             SELECT 'chat.goal-stop/'||?1,coalesce(max(id),0) FROM messages WHERE chat=?1",
            [c.s("id")],
        )?;
    }
    Ok(())
}
/// The goal was paused only for a plan turn, and its process ended before the
/// goal went on.
pub(super) fn goal_held(db: &Store, c: &V) -> Result<bool> {
    Ok(c["agent"] == "codex" && db.has("SELECT 1 FROM settings WHERE name='chat.goal-held/'||?", [c.s("id")])?)
}
/// The owner stopped this conversation, and nothing has run in it since. The
/// process is gone, but Codex may still have a goal. It must not go on by itself.
pub(crate) fn goal_stopped(db: &Store, c: &V, message: i64) -> Result<bool> {
    if c["agent"] != "codex" || c["kind"] == "group" || !c["room"].is_null() || c.s("session").is_empty() {
        return Ok(false);
    }
    let paused = db
        .rows("SELECT CAST(value AS INTEGER) AS at FROM settings WHERE name='chat.goal-stop/'||?", [c.s("id")])?
        .pop()
        .map_or(0, |row| row.n("at"));
    let fence = c.n("stopped").max(paused);
    Ok(fence > 0
        && !db.has(
            "SELECT 1 FROM messages WHERE chat=? AND id>? AND id<? AND delivery='sent' AND purpose NOT IN ('look','tidy')",
            params![c["id"], fence, message],
        )?)
}

impl Turn<'_> {
    /// Codex opened this turn for its goal. An input can join it.
    pub(super) fn goal_turn(&self) -> bool {
        self.m["role"] == ROLE && self.c["agent"] == "codex" && self.c["room"].is_null()
    }
    /// The message that this turn answers.
    pub(super) fn asked(&self) -> Result<V> {
        let origin = if self.goal_turn() {
            self.db.rows("SELECT * FROM messages WHERE id=?", [self.m.n("reply_to")])?.pop()
        } else {
            None
        };
        Ok(origin.unwrap_or_else(|| self.m.clone()))
    }
    pub(super) fn record_late(&mut self, origin: Option<i64>, frame: &V) -> Result<()> {
        self.db.delivery_tx(self.writes, || {
            self.valid()?;
            // The words so far were the late answer, not this turn's.
            self.db.exec("DELETE FROM streams WHERE chat=?", [self.c.s("id")])?;
            let late = if self.c["kind"] == "group" {
                None
            } else {
                record(self.db, &self.c, origin, frame)?
            };
            self.hand_over(late, Some(frame.s("result")))
        })?;
        self.db.signal_room(self.c["room"].as_str())
    }
}
