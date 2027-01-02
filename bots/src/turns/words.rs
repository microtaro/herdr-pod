//! Words an agent said before its answer. They are saved with their own role,
//! so that everything that looks for the answer of a turn still finds one row.
use super::*;

pub(crate) const ROLE: &str = "progress";

/// A plan, or a question asked without waiting. These never fold.
const STANDING: &str = "asked";

fn save(db: &Store, chat: &str, m: &V, words: &str, purpose: &str) -> Result<Option<i64>> {
    let words = cut(silence::text(words), 30_000);
    if words.trim().is_empty() || provider::background(m) {
        return Ok(None);
    }
    db.add(chat, ROLE, &words, false,
        &json!({"root":m["root"],"reply_to":m["id"],"item":m["item"],"purpose":purpose})).map(Some)
}

/// A turn that ends without an answer keeps the words already on the screen.
/// `chat` ends everything there, `message` ends one turn.
pub(crate) fn settle(db: &Store, chat: Option<&str>, message: Option<i64>) -> Result<()> {
    for row in db.rows("SELECT m.*,s.chat AS seat,s.body AS words FROM streams s JOIN messages m ON m.id=s.message
        WHERE (?1 IS NULL OR s.chat=?1) AND (?2 IS NULL OR s.message=?2)", params![chat, message])? {
        save(db, row.s("seat"), &row, row.s("words"), "")?;
    }
    db.exec("DELETE FROM streams WHERE (?1 IS NULL OR chat=?1) AND (?2 IS NULL OR message=?2)", params![chat, message])?;
    Ok(())
}

/// The pieces of one turn so far.
#[derive(Default)]
pub(super) struct Words {
    /// The piece being written. The saved copy can be a moment older.
    pub live: String,
    pub unpainted: bool,
    rows: Vec<i64>,
}

/// The last piece turned out to be the answer, which now has a row of its own
/// at the end. There it counts as unread and follows the last work. Call this
/// after the answer was added, so that no row number is reused.
/// The same goes for the plans and questions that the answer repeats.
pub(super) fn replaced(db: &Store, turn: i64, answer: &str) -> Result<()> {
    let answer = cut(silence::text(answer), 30_000);
    let whole = format!("\n\n{answer}\n\n");
    let mut questions = vec![];
    for row in db.rows("SELECT id,chat,body,purpose FROM messages WHERE reply_to=?1 AND role=?2
        AND (purpose=?3 OR id=(SELECT max(id) FROM messages WHERE reply_to=?1 AND role=?2 AND purpose<>?3)) ORDER BY id",
        params![turn, ROLE, STANDING])? {
        if answer != row.s("body") && !whole.contains(&format!("\n\n{}\n\n", row.s("body").trim())) {
            continue;
        }
        questions.extend(asked::open(db, row.s("chat"))?.into_iter().filter(|q| q["message"] == row["id"]));
        db.exec("DELETE FROM messages WHERE id=?", [row.n("id")])?;
    }
    asked::carry(db, turn, &questions)
}

impl Words {
    /// What came before belongs to an answer that is already complete.
    pub fn answered(&mut self) {
        self.rows.clear();
    }
}

impl Turn<'_> {
    pub(super) fn said(&mut self, words: &str) -> Result<()> {
        self.db.exec("DELETE FROM streams WHERE message=?", [self.m.n("id")])?;
        if let Some(row) = save(self.db, self.c.s("id"), &self.m, words, "")? {
            self.words.rows.push(row);
        }
        self.words.live.clear();
        self.words.unpainted = false;
        Ok(())
    }
    pub(super) fn stands(&mut self, kind: &str, body: &str) -> Result<()> {
        let data = if kind == "asked" { serde_json::from_str(body)? } else { V::Null };
        let words = data["text"].as_str().unwrap_or(body);
        if kind == "stands" {
            self.db.exec("DELETE FROM streams WHERE message=?", [self.m.n("id")])?;
            self.words.live.clear();
            self.words.unpainted = false;
        }
        if let Some(row) = save(self.db, self.c.s("id"), &self.m, words, STANDING)? {
            self.words.rows.push(row);
            if data["questions"].is_array() {
                asked::record(self.db, &self.c, row, &data["questions"])?;
            }
        }
        Ok(())
    }
    /// The turn failed. Save the words that the last repaint left out.
    pub(super) fn cut_short(&mut self) -> Result<()> {
        if self.words.live.trim().is_empty() {
            return Ok(());
        }
        let words = std::mem::take(&mut self.words.live);
        self.db.delivery_tx(self.writes, || {
            // Stopping the whole conversation has settled the words already.
            if self.valid().is_ok() {
                self.db.exec("INSERT OR REPLACE INTO streams VALUES(?,?,?)",
                    params![self.c["id"], self.m["id"], cut(&words, 30_000)])?;
            }
            Ok(())
        })
    }
    /// Claude was finishing another answer while this turn was open. The words
    /// move to the turn of that answer, or stand alone when it is unknown.
    pub(super) fn hand_over(&mut self, owner: Option<i64>, answer: Option<&str>) -> Result<()> {
        self.words.live.clear();
        self.words.unpainted = false;
        for id in self.words.rows.drain(..) {
            self.db.exec("UPDATE messages SET reply_to=?1,root=coalesce((SELECT root FROM messages WHERE id=?1),id),
                item=(SELECT item FROM messages WHERE id=?1) WHERE id=?2", params![owner, id])?;
        }
        match (owner, answer) {
            (Some(owner), Some(answer)) => replaced(self.db, owner, answer),
            _ => Ok(()),
        }
    }
    /// That other answer was stopped, so its words are all there is of it.
    pub(super) fn foreign_words(&mut self, origin: Option<i64>) -> Result<()> {
        self.db.delivery_tx(self.writes, || {
            self.valid()?;
            let words = std::mem::take(&mut self.words.live);
            self.said(&words)?;
            self.hand_over(origin, None)
        })
    }
}
