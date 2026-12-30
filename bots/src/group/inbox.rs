//! Mail that wakes a room member. The mailbox keeps the private body. The
//! other participants only see the notice, the public response and its author.
use super::*;

fn own(db: &Store, seat: &V, mid: i64, kind: &str, subject: &str) -> Result<()> {
    let lines = context::history(db, seat, mid)?;
    let sequence = db
        .one(
            "SELECT coalesce(max(sequence),0)+1 AS n FROM room_order WHERE room=?",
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
