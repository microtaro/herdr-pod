//! Per-item marks are event positions. A stale read cannot restore a cleared
//! card, nor erase a newer explicit unread from another open view.
use super::*;

pub(crate) fn cursor(db: &Store, bot: &V, seen: i64, cleared: i64) -> Result<V> {
    db.exec("INSERT INTO item_cursors(bot,seen,cleared) VALUES(?,?,?)
        ON CONFLICT(bot) DO UPDATE SET seen=max(seen,excluded.seen),cleared=max(cleared,excluded.cleared)",params![bot,seen,cleared])?;
    db.one(
        "SELECT seen,cleared FROM item_cursors WHERE bot=?",
        params![bot],
    )
}

fn position(mark: &V, key: &str) -> i64 {
    mark[key]
        .as_i64()
        .filter(|x| (1..=9_007_199_254_740_991).contains(x))
        .unwrap_or(0)
}
fn store(db: &Store, bot: &V, id: i64, seen: i64, cleared: i64, unread: i64) -> Result<()> {
    db.exec(
        "DELETE FROM item_marks WHERE bot=? AND item=?",
        params![bot, id],
    )?;
    if seen > 0 || cleared > 0 || unread > 0 {
        db.exec(
            "INSERT INTO item_marks(bot,item,seen,cleared,unread) VALUES(?,?,?,?,?)",
            params![bot, id, seen, cleared, unread],
        )?;
    }
    Ok(())
}
pub(crate) fn read(db: &Store, bot: &V) -> Result<V> {
    let mut marks = json!({});
    for row in db.rows(
        "SELECT * FROM item_marks WHERE bot=? ORDER BY rowid",
        params![bot],
    )? {
        let id = row.n("item").to_string();
        for k in ["seen", "cleared", "unread"] {
            if row.n(k) > 0 {
                marks[&id][k] = row[k].clone();
            }
        }
    }
    Ok(marks)
}
pub(crate) fn write(db: &Store, p: &V) -> Result<V> {
    let bot = &p["bot"];
    db.bot(p.s("bot"))?;
    let writes = p["marks"].as_object().context("印を指定してください")?;
    let prune = p["prune"].as_array().map(Vec::as_slice).unwrap_or_default();
    ensure!(
        writes.len() <= 500 && prune.len() <= 500,
        "仕事の印は500件までです"
    );
    let top=db.one("SELECT coalesce(max(e.id),0) AS id FROM events e JOIN items i ON e.item=i.id WHERE i.bot=? AND i.personal=0",params![bot])?.n("id");
    let clear = p.n("clearedThrough").min(top);
    let saved = cursor(db, bot, 0, clear)?;
    if clear > 0 {
        db.exec("UPDATE items SET cleared_event=max(cleared_event,coalesce((SELECT max(e.id) FROM events e WHERE e.item=items.id AND e.id<=?),0)) WHERE bot=? AND personal=0",params![clear,bot])?;
    }
    let at = saved.n("seen").max(saved.n("cleared"));
    for key in prune {
        let key = key.as_str().context("仕事の番号が違います")?;
        if writes.contains_key(key) {
            continue;
        }
        let id = key.parse::<i64>()?;
        let fact=db.rows("SELECT m.*,i.state,i.snoozed,(SELECT coalesce(max(id),0) FROM events WHERE item=i.id AND actor!='owner') AS other FROM item_marks m LEFT JOIN items i ON i.id=m.item AND i.bot=m.bot WHERE m.bot=? AND m.item=?",params![bot,id])?.pop().unwrap_or_default();
        if fact.is_null() {
            continue;
        }
        if fact["state"] != "needs_you" {
            store(db, bot, id, 0, 0, 0)?;
            continue;
        }
        let unread = if fact.n("snoozed") > now() || fact.n("other") > fact.n("unread") {
            0
        } else {
            fact.n("unread")
        };
        let seen = if unread == 0 && fact.n("cleared") == 0 && fact.n("seen") <= at {
            0
        } else {
            fact.n("seen")
        };
        store(db, bot, id, seen, fact.n("cleared"), unread)?;
    }
    let mut incoming = Vec::new();
    for (key, mark) in writes {
        ensure!(
            mark.is_object() || mark.is_null(),
            "印の種類を確認してください"
        );
        let id = key.parse::<i64>()?;
        ensure!(
            db.has(
                "SELECT 1 FROM items WHERE id=? AND bot=? AND personal=0",
                params![id, bot]
            )?,
            "担当が違います"
        );
        let before = db
            .rows(
                "SELECT * FROM item_marks WHERE item=? AND bot=?",
                params![id, bot],
            )?
            .pop()
            .unwrap_or_default();
        let s = position(mark, "seen");
        let c = position(mark, "cleared");
        let u = position(mark, "unread");
        let observed = s.max(c).max(u);
        if observed == 0 {
            store(db, bot, id, 0, 0, 0)?;
            db.exec("UPDATE items SET cleared_event=0 WHERE id=?", [id])?;
            continue;
        }
        incoming.push(id);
        let seen = s.max(before.n("seen"));
        let seen = if s != 0 || seen > at { seen } else { 0 };
        let cleared = c.max(before.n("cleared"));
        let unread = if before.n("unread") > observed {
            before.n("unread")
        } else {
            u
        };
        let unread = if unread > cleared { unread } else { 0 };
        store(db, bot, id, seen, cleared, unread)?;
        db.exec("UPDATE items SET seen=CASE WHEN ?>0 THEN 0 WHEN ?>=(SELECT coalesce(max(id),0) FROM events WHERE item=? AND actor!='owner') THEN updated ELSE seen END,cleared_event=max(cleared_event,?) WHERE id=?",params![unread,seen,id,cleared,id])?;
    }
    db.exec("DELETE FROM item_marks WHERE rowid IN (SELECT rowid FROM item_marks WHERE bot=? ORDER BY (item IN (SELECT value FROM json_each(?))) DESC,(cleared>0) DESC,(unread>0) DESC,rowid DESC LIMIT -1 OFFSET 500)",params![bot,json!(incoming)])?;
    let mut out = json!({"marks":{},"count":writes.len()});
    out["marks"] = read(db, bot)?;
    if !p["clearedThrough"].is_null() {
        out["clearedThrough"] = json!(format!("e{}", saved.n("cleared")));
    }
    Ok(out)
}
