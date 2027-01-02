//! R397. Orca 1.4.329 codex-async-question-input and
//! journal-async-question-index. Codex asks without waiting for the answer. The
//! owner's next message in that conversation answers it, whatever it says.
use super::*;

/// Group questions keep their operation here. These have none.
const KIND: &str = "codex";

pub(crate) fn record(db: &Store, c: &V, row: i64, questions: &V) -> Result<()> {
    if matches!(c.s("kind"), "home" | "chat") && c["room"].is_null() && !c.yes("githubScoped") {
        db.exec(
            "INSERT INTO room_questions(prompt,chat,message,operation,questions) VALUES(?,?,?,?,?)",
            params![format!("question-{}", uid()), c["id"], row, KIND, questions],
        )?;
    }
    Ok(())
}

/// What still waits for the owner in a personal conversation.
pub(crate) fn open(db: &Store, chat: &str) -> Result<Vec<V>> {
    db.rows(
        "SELECT q.prompt AS id,q.prompt AS promptKey,q.chat,q.message,q.questions,m.created
         FROM room_questions q JOIN messages m ON m.id=q.message AND m.chat=q.chat JOIN chats c ON c.id=q.chat
         WHERE q.chat=? AND q.operation=? AND q.answered IS NULL AND c.closed=0 AND c.room IS NULL
         AND q.message>coalesce((SELECT through FROM prompt_skips WHERE chat=q.chat),0)
         AND NOT EXISTS(SELECT 1 FROM messages o LEFT JOIN timings t ON t.message=o.id
             WHERE o.chat=q.chat AND o.role='owner' AND o.id<>m.reply_to AND o.source IS NULL AND o.compact IS NULL AND o.delivery IN ('running','sent')
             AND (o.steer=1 AND o.finished>=m.created OR t.started>=m.created))
         ORDER BY q.message",
        params![chat, KIND],
    )
}

/// The questions of a turn move to the row of its answer.
pub(crate) fn carry(db: &Store, turn: i64, open: &[V]) -> Result<()> {
    if open.is_empty() {
        return Ok(());
    }
    let mut all = vec![];
    for row in open {
        all.extend(serde_json::from_str::<Vec<V>>(row.s("questions"))?);
    }
    db.exec(
        "INSERT INTO room_questions(prompt,chat,message,operation,questions)
         SELECT ?,chat,id,?,? FROM messages WHERE id=(SELECT max(id) FROM messages WHERE reply_to=? AND role='agent')",
        params![open[0]["id"], KIND, json!(all), turn],
    )?;
    Ok(())
}
