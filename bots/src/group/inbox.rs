//! Mail that wakes a room member. The mailbox keeps the private body. The
//! other participants only see the notice, the public response and its author.
use super::*;

fn own(db: &Store, seat: &V, mid: i64, kind: &str, subject: &str) -> Result<()> {
    let lines = context::history(db, seat, mid)?;
    let sequence = db
        .one(
            "SELECT last+1 AS n FROM room_last_sequence WHERE room=?",
            [seat.s("room")],
        )?
        .n("n");
    db.exec(
        "UPDATE messages SET root=id,operation=?,sequence=? WHERE id=? AND chat=?",
        params![uid(), sequence, mid, seat["id"]],
    )?;
    context::reserve(db, mid, &lines)?;
    db.exec(
        "UPDATE room_turns SET mail_kind=?,subject=? WHERE message=?",
        params![kind, subject, mid],
    )?;
    if matches!(kind, "fromChat" | "fromReports" | "fromItems") {
        let room = context::names(db, seat.s("room"))?;
        let (source, mut input) = if kind == "fromItems" {
            // An item can contain the owner's own comment. Label its origin
            // without marking all of its text as quoted from another agent.
            ("Item update", json!({}))
        } else {
            let row = db.one("SELECT body FROM messages WHERE id=? AND chat=?", params![mid,seat["id"]])?;
            let label = if kind == "fromChat" {"Member's other chat"} else {"Late report"};
            (label, crate::context::input::quoted(row.s("body")))
        };
        input["memorySource"] = json!(memorylog::cleaned(&format!("{source} in {}", room.s("source_name"))));
        crate::context::input::save(db, seat.s("id"), mid, &input)?;
    }
    Ok(())
}

pub(crate) fn item(db: &Store, chat: &str, mid: i64, p: &V) -> Result<()> {
    let seat = db.chat(chat)?;
    let item_mail = matches!(p.s("purpose"), "item" | "reassign");
    if !item_mail && seat["room"].is_null() {
        return Ok(());
    }
    let row = db.one("SELECT id,title FROM items WHERE id=?", [p.n("item")])?;
    let title = row
        .s("title")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let change = p["change"].as_str().unwrap_or("updated it");
    let who = p["actorName"].as_str().unwrap_or("Your owner");
    let subject = format!("{who} {change} (item {} \"{title}\")", row.n("id"));
    if item_mail {
        db.exec(
            "UPDATE messages SET mail_subject=?, mail_type='status' WHERE chat=? AND id=?",
            params![subject, chat, mid],
        )?;
    }
    if seat["room"].is_null() {
        return Ok(());
    }
    own(db, &seat, mid, "fromItems", &subject)
}

pub(crate) fn peer(db: &Store, source: &V, seat: &V, mid: i64, op: &V) -> Result<()> {
    if seat["room"].is_null() || op.yes("manual") {
        return Ok(());
    }
    if source["id"] != seat["id"] && source["bot"] == seat["bot"] && source["room"] != seat["room"]
    {
        return own(db, seat, mid, "fromChat", op.s("subject"));
    }
    if db.has("SELECT 1 FROM room_lines WHERE id=?", [mid])? {
        context::reserve(db, mid, &context::history(db, seat, mid)?)?;
        quotes::reserve(db, mid, None)?;
    }
    Ok(())
}

pub(crate) fn report(db: &Store, parent: &str, dispatch: i64, mid: i64) -> Result<()> {
    let seat = db.chat(parent)?;
    let Some(room) = seat["room"].as_str() else {
        return Ok(());
    };
    // Only the issuing seat (or a retry of its dispatch) owns this operation.
    // A provider's private worker prompt has a different root.
    let Some(row) = db
        .rows(
            "WITH RECURSIVE chain(id,origin,retry) AS (
            SELECT id,origin,retry_of FROM dispatches WHERE id=?1 AND parent=?2
            UNION
            SELECT d.id,d.origin,d.retry_of FROM dispatches d JOIN chain c ON c.retry=d.id
             WHERE d.parent=?2
         )
         SELECT post.id, max(r.stopped,s.stopped) AS stopped FROM chain
         JOIN messages m ON m.id=chain.origin AND m.chat=?2 AND m.operation IS NOT NULL
         JOIN chats s ON s.id=m.chat JOIN rooms r ON s.room=r.id AND r.archived=0
         JOIN room_lines post ON post.id=m.root JOIN chats c ON c.id=post.chat AND c.room=?3
         ORDER BY chain.id DESC LIMIT 1",
            params![dispatch, parent, room],
        )?
        .pop()
    else {
        return Ok(());
    };
    if row.n("id") <= row.n("stopped") {
        return own(db, &seat, mid, "fromReports", "");
    }
    let lines = context::history(db, &seat, mid)?;
    db.exec(
        "UPDATE messages SET root=?,operation=? WHERE id=? AND chat=?",
        params![row["id"], uid(), mid, parent],
    )?;
    context::reserve(db, mid, &lines)?;
    quotes::reserve(db, mid, None)
}

// A private request may wait behind another turn. Check both seats against the
// same public root again at dequeue and at the provider boundary.
pub(crate) fn active(db: &Store, seat: &V, m: &V) -> Result<bool> {
    if seat["room"].is_null() || !m["operation"].is_string() {
        return Ok(true);
    }
    let room = seat.s("room");
    let recipient = db.chat(seat.s("id"))?;
    if recipient["room"] != room
        || !rooms::active_group_room(db, room)?
        || !rooms::active(db, &recipient, m.n("root"))?
    {
        return Ok(false);
    }
    if !matches!(m.s("role"), "peer" | "notice" | "answer")
        || m["root"] == m["id"]
        || m["source"].is_null()
    {
        return Ok(true);
    }
    db.has(
        "SELECT 1 FROM chats src JOIN messages post ON post.id=?1 AND post.sequence IS NOT NULL
        JOIN chats root ON root.id=post.chat AND root.room=src.room
        WHERE src.id=?2 AND src.room=?3 AND src.closed=0 AND src.stopped<?1",
        params![m["root"], m["source"], room],
    )
}

pub(crate) fn instruction(db: &Store, seat: &V, m: &V) -> Result<Option<V>> {
    if !matches!(m.s("role"), "peer" | "notice" | "answer")
        || m["root"] == m["id"]
        || !m["operation"].is_string()
    {
        return Ok(None);
    }
    Ok(db
        .rows(
            "SELECT p.id,p.body,p.attachments,p.sequence,c.id AS seat FROM messages p
        JOIN chats root ON p.chat=root.id JOIN chats c ON c.room=root.room AND c.closed=0
        WHERE p.id=? AND p.sequence IS NOT NULL AND p.role='owner' AND c.id=? AND c.room=?",
            params![m["root"], seat["id"], seat["room"]],
        )?
        .pop())
}
