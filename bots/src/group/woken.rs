//! H088. bot-group-woken-reply.ts and bot-group-turn-operation.ts.
//! Only a trusted member completion can continue an earlier room operation.
use super::*;

pub(crate) struct Step {
    pub id: i64,
    pub operation: Option<String>,
    pub origin: Option<i64>,
    pub internal: bool,
    pub takeover: bool,
}

fn continued(
    mut before: i64,
    mut origin: Option<i64>,
    mut lookup: impl FnMut(i64, Option<i64>) -> Result<Option<Step>>,
) -> Result<Option<(String, bool)>> {
    let mut recorded = true;
    loop {
        let Some(step) = lookup(before, origin)? else {
            return Ok(None);
        };
        if step.id >= before || origin.is_some_and(|target| target != step.id) {
            return Ok(None);
        }
        recorded &= origin.is_some() && !step.takeover;
        if let Some(operation) = step.operation {
            return Ok(Some((operation, recorded)));
        }
        if !step.internal {
            return Ok(None);
        }
        before = step.id;
        origin = step.origin;
    }
}

fn operation(end: &V, seat: &V, served: &V) -> Option<String> {
    let session = end.s("sessionId");
    let item = end.s("itemId");
    if session.is_empty()
        || item.is_empty()
        || !end.yes("completed")
        || !end.yes("memberOpened")
        || !end["operation"].is_null()
        || end.s("text").trim().is_empty()
        || silence::silent(end.s("text"))
        || !seat.yes("current")
        || seat.yes("closed")
        || seat["id"] != session
        || served["chat"] != session
        || end.s("room").is_empty()
        || seat["room"] != end["room"]
        || served["room"] != end["room"]
        || end.s("group").is_empty()
        || seat["group"] != end["group"]
        || served.s("operation").is_empty()
        || served.n("root") <= seat.n("stopped")
    {
        return None;
    }
    Some(format!("woken:{session}:{item}"))
}

#[test]
fn member_completion_never_crosses_a_private_turn() -> Result<()> {
    let end = json!({"itemId":"turn-3","sessionId":"seat","memberOpened":true,"completed":true,
        "text":"answer","room":"thread","group":"group"});
    let seat = json!({"current":true,"id":"seat","group":"group","room":"thread","stopped":2});
    let served = json!({"chat":"seat","room":"thread","operation":"original","root":3});
    assert_eq!(
        operation(&end, &seat, &served).as_deref(),
        Some("woken:seat:turn-3")
    );
    for (key, value) in [
        ("completed", json!(false)),
        ("memberOpened", json!(false)),
        ("operation", json!("sent")),
        ("text", json!(" ")),
        ("room", json!("other")),
        ("group", json!("other")),
    ] {
        let mut row = end.clone();
        row[key] = value;
        assert!(operation(&row, &seat, &served).is_none());
    }
    for (key, value) in [
        ("current", json!(false)),
        ("closed", json!(true)),
        ("id", json!("new")),
        ("stopped", json!(3)),
    ] {
        let mut row = seat.clone();
        row[key] = value;
        assert!(operation(&end, &row, &served).is_none());
    }
    let lookup = |before, origin: Option<i64>| {
        let id = origin.unwrap_or(before - 1);
        Ok((id > 0).then(|| Step {
            id,
            origin: None,
            operation: match id {
                1 => Some("original".into()),
                4 => Some("later".into()),
                _ => None,
            },
            internal: id == 2,
            takeover: false,
        }))
    };
    assert_eq!(
        continued(5, Some(1), lookup)?,
        Some(("original".into(), true))
    );
    assert_eq!(continued(5, None, lookup)?, Some(("later".into(), false)));
    assert_eq!(
        continued(3, None, lookup)?,
        Some(("original".into(), false))
    );
    assert_eq!(continued(4, None, lookup)?, None);
    assert_eq!(continued(5, Some(5), lookup)?, None);
    assert_eq!(continued(5, Some(0), lookup)?, None);
    Ok(())
}

// The journal entry is durable before publishing. A lost reply, re-open or
// delivery retry uses the same key and cannot post another line.
pub(crate) fn remember(db: &Store, seat: &V, end: &V) -> Result<String> {
    let id = seat.field("id", 128)?;
    let item = end.field("itemId", 512)?;
    ensure!(
        seat["kind"] == "group"
            && end["origin"].is_number()
            && !end.s("originOperation").is_empty()
            && !seat.yes("closed"),
        "応答元の席を確認できません"
    );
    let mut record = end.clone();
    record["sessionId"] = json!(id);
    record["room"] = seat["room"].clone();
    record["group"] = db.one(
        "SELECT coalesce(main,id) AS room FROM rooms WHERE id=?",
        [seat.s("room")],
    )?["room"]
        .clone();
    let key = format!("group.woken/{id}:{item}");
    db.exec(
        "INSERT OR IGNORE INTO settings(name,value) VALUES(?,?)",
        params![key, record.to_string()],
    )?;
    Ok(key)
}

fn target(db: &Store, end: &V) -> Result<Option<(V, V, String)>> {
    let id = end.s("sessionId");
    let Some(seat) = db
        .rows(
            "SELECT c.id,c.room,c.closed,max(c.stopped,r.stopped) AS stopped,
        g.id AS 'group',1 AS current FROM chats c JOIN rooms r ON r.id=c.room
        JOIN rooms g ON g.id=coalesce(r.main,r.id)
        WHERE c.id=? AND c.kind='group' AND c.closed=0 AND g.archived=0 AND r.archived=0",
            [id],
        )?
        .pop()
    else {
        return Ok(None);
    };
    let served = continued(i64::MAX, end["origin"].as_i64(), |before, origin| {
        let row = db
            .rows(
                "SELECT m.id,m.role,m.purpose,m.operation,m.reply_to,t.continued_by
            FROM messages m LEFT JOIN room_turns t ON t.message=m.id
            WHERE m.chat=?1 AND m.id<?2 AND (?3 IS NULL OR m.id=?3) AND m.delivery='sent'
            ORDER BY m.id DESC LIMIT 1",
                params![id, before, origin],
            )?
            .pop();
        Ok(row.map(|r| Step {
            id: r.n("id"),
            operation: r["operation"].as_str().map(str::to_owned),
            origin: r["reply_to"].as_i64(),
            internal: r["purpose"] == "woken",
            takeover: r["continued_by"].is_string(),
        }))
    })?;
    let Some((origin, _)) = served else {
        return Ok(None);
    };
    if origin != end["originOperation"] {
        return Ok(None);
    }
    let Some(request)=db.rows("SELECT m.*,c.room FROM messages m
        JOIN chats c ON c.id=m.chat JOIN room_turns t ON t.message=m.id
        JOIN messages root ON root.id=m.root JOIN chats owner ON owner.id=root.chat AND owner.room=c.room
        WHERE m.operation=? AND m.chat=? AND root.sequence IS NOT NULL
        AND (m.role IN ('owner','copy') OR m.purpose='mention')
        AND m.delivery='sent' AND m.manual_stop=0 AND m.error='' AND json_valid(m.at_turn)",
        params![origin,id])?.pop() else {return Ok(None)};
    let Some(op) = operation(end, &seat, &request) else {
        return Ok(None);
    };
    Ok(Some((db.chat(id)?, request, op)))
}

fn publish(db: &Store, end: &V) -> Result<Option<i64>> {
    let Some((seat, source, op)) = target(db, end)? else {
        return Ok(None);
    };
    if let Some(row) = db
        .rows(
            "SELECT id FROM messages WHERE operation=? AND chat=? AND root=? AND purpose='woken'",
            params![op, seat["id"], source["root"]],
        )?
        .pop()
    {
        return Ok(Some(row.n("id")));
    }
    let at = end.n("ended").max(1);
    let body = silence::text(end.s("text"));
    if body.trim().is_empty() {
        return Ok(None);
    }
    db.exec("INSERT INTO messages(chat,role,body,created,delivery,reply_to,root,depth,purpose,finished,at_turn)
        VALUES(?,'woken','',?,'sent',?,?,?,'woken',?,?)",
        params![seat["id"],at,source["id"],source["root"],source["depth"],at,source["at_turn"]])?;
    let mid = db.last();
    db.exec(
        "UPDATE messages SET operation=? WHERE id=?",
        params![op, mid],
    )?;
    db.exec(
        "INSERT INTO room_turns(message,reply) VALUES(?,?)",
        params![mid, context::tail(body)],
    )?;
    db.exec(
        "INSERT INTO timings(message,started,finished,reused) VALUES(?,?,?,1)",
        params![mid, end.n("started").clamp(1, at), at],
    )?;
    quotes::reserve(db, mid, None)?;
    let answer = db.add(
        seat.s("id"),
        "agent",
        body,
        false,
        &json!({"reply_to":mid,"root":source["root"]}),
    )?;
    db.exec(
        "UPDATE messages SET at_turn=?,created=? WHERE id=?",
        params![source["at_turn"], at, answer],
    )?;
    let turn = db.one(
        "SELECT * FROM messages WHERE id=? AND sequence IS NOT NULL",
        [mid],
    )?;
    pages::complete(db, &seat, &turn)?;
    Ok(Some(mid))
}

pub(crate) fn settle(
    db: &Store,
    key: &str,
    writes: Option<&runtime::GroupWrites>,
    fx: &mut Effects,
) -> Result<()> {
    let Some(record) = db
        .rows("SELECT value FROM settings WHERE name=?", [key])?
        .pop()
    else {
        return Ok(());
    };
    let end: V = serde_json::from_str(record.s("value"))?;
    let current = || {
        db.has(
            "SELECT 1 FROM settings WHERE name=? AND value=?",
            params![key, record["value"]],
        )
    };
    let room = end.s("room");
    if rooms::home_recovery::waiting(db, &json!({"kind":"group","room":room}))? {
        return Ok(());
    }
    let published = runtime::delivery_transaction(db, writes, fx, |_| {
        if !current()? {
            return Ok(None);
        }
        publish(db, &end)
    })?;
    if published.is_some() {
        db.signal_room(Some(room))?;
    }
    // A handoff runs after publication. If it fails, the next pass finds
    // the line and retries only its still-uncommitted handoffs.
    runtime::delivery_transaction(db, writes, fx, |stage| {
        if !current()? {
            return Ok(());
        }
        if let Some(mid) = published
            && let Some((seat, _, op)) = target(db, &end)?
            && let Some(m) = db
                .rows(
                    "SELECT * FROM messages WHERE id=? AND operation=? AND chat=?",
                    params![mid, op, seat["id"]],
                )?
                .pop()
        {
            let reply = db.one(
                "SELECT body FROM messages WHERE reply_to=? AND chat=? AND role='agent'",
                params![mid, seat["id"]],
            )?;
            rooms::finish_public(db, &seat, &m, reply.s("body"), stage)?;
        }
        db.exec(
            "DELETE FROM settings WHERE name=? AND value=?",
            params![key, record["value"]],
        )?;
        Ok(())
    })?;
    Ok(())
}

pub(crate) fn restore(
    db: &Store,
    writes: Option<&runtime::GroupWrites>,
    fx: &mut Effects,
) -> Result<bool> {
    let mut pending = false;
    for row in db.rows(
        "SELECT name FROM settings WHERE name GLOB 'group.woken/*' ORDER BY rowid",
        [],
    )? {
        if let Err(error) = settle(db, row.s("name"), writes, fx) {
            pending = true;
            eprintln!("グループの継続応答を保存できませんでした。{error}");
        }
    }
    Ok(pending)
}
