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
        "SELECT m.*,i.uid FROM item_marks m JOIN item_identity i ON i.item=m.item WHERE m.bot=? ORDER BY m.rowid",
        params![bot],
    )? {
        let id = row.s("uid");
        for k in ["seen", "cleared", "unread"] {
            if row.n(k) > 0 {
                marks[id][k] = row[k].clone();
            }
        }
    }
    Ok(marks)
}
// Pruning consults the current row, never the device's read cursor.
// Another open panel may still need the explicit read with its older cursor.
// A null list checks every existing mark except the incoming mobile write.
fn prune_saved(db: &Store, bot: &V, ids: &V, except: i64) -> Result<()> {
    let at = now();
    let marks=db.rows("SELECT m.*,i.state,i.snoozed,
        (SELECT coalesce(max(e.id),0) FROM events e WHERE e.item=i.id AND e.actor!='owner') AS other
        FROM item_marks m LEFT JOIN items i ON i.id=m.item AND i.bot=m.bot AND i.personal=0
        WHERE m.bot=?1 AND m.item!=?2 AND (?3 IS NULL OR m.item IN (SELECT value FROM json_each(?3)))",
        params![bot,except,ids])?;
    for m in marks {
        let id = m.n("item");
        if m["state"] != "needs_you" {
            store(db, bot, id, 0, 0, 0)?;
        } else if m.n("unread") > 0 && (m.n("snoozed") > at || m.n("other") > m.n("unread")) {
            if m.n("seen") == 0 && m.n("cleared") == 0 {
                store(db, bot, id, 0, 0, 0)?;
            } else {
                db.exec(
                    "UPDATE item_marks SET unread=0 WHERE bot=? AND item=?",
                    params![bot, id],
                )?;
            }
            db.exec("UPDATE items SET seen=updated WHERE id=?1 AND ?2<=max(?3,coalesce((SELECT seen FROM item_cursors WHERE bot=?4),0))",
                params![id,m["other"],m["seen"],bot])?;
        }
    }
    Ok(())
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
    let mobile = p["clientKind"] == "mobile";
    if mobile {
        ensure!(
            writes.len() == 1 && p.get("prune").is_none() && p.get("clearedThrough").is_none(),
            "モバイルからは一件だけ消去できます"
        );
        let (key, mark) = writes.iter().next().unwrap();
        let id = resolve(db, key)?;
        let through = position(mark, "cleared");
        ensure!(through>0 && mark.as_object().is_some_and(|m|m.len()==1)
            && db.has("SELECT 1 FROM items WHERE id=?1 AND bot=?2 AND personal=0 AND state='needs_you'
                AND ?3<=(SELECT max(id) FROM events WHERE item=?1 AND actor!='owner')",params![id,bot,through])?,
            "item_changed: 消去する仕事を確認してください");
        if db.has(
            "SELECT 1 FROM item_marks WHERE bot=?1 AND item!=?2 LIMIT 1 OFFSET 499",
            params![bot, id],
        )? {
            prune_saved(db, bot, &V::Null, id)?;
        }
        ensure!(
            !db.has(
                "SELECT 1 FROM item_marks WHERE bot=?1 AND item!=?2 LIMIT 1 OFFSET 499",
                params![bot, id]
            )?,
            "既存の印を保持できません"
        );
    }
    let mut unverified = false;
    let top=db.one("SELECT coalesce(max(e.id),0) AS id FROM events e JOIN items i ON e.item=i.id WHERE i.bot=? AND i.personal=0",params![bot])?.n("id");
    let clear = p.n("clearedThrough").min(top);
    let saved = cursor(db, bot, 0, clear)?;
    if clear > 0 {
        db.exec("UPDATE items SET cleared_event=max(cleared_event,coalesce((SELECT max(e.id) FROM events e WHERE e.item=items.id AND e.id<=?),0)) WHERE bot=? AND personal=0",params![clear,bot])?;
    }
    let at = if mobile { 0 } else { saved.n("seen") };
    let mut pruned = Vec::new();
    for key in prune {
        let key = key.as_str().context("仕事の番号が違います")?;
        if writes.contains_key(key) {
            continue;
        }
        let Ok(id) = resolve(db, key) else {
            unverified = true;
            continue;
        };
        pruned.push(id);
    }
    if !pruned.is_empty() {
        prune_saved(db, bot, &json!(pruned), 0)?;
    }
    let mut incoming = Vec::new();
    for (key, mark) in writes {
        ensure!(
            mark.is_object() || mark.is_null(),
            "印の種類を確認してください"
        );
        let id = resolve(db, key)?;
        ensure!(
            db.has(
                "SELECT 1 FROM items WHERE id=? AND bot=? AND personal=0",
                params![id, bot]
            )?,
            "担当が違います"
        );
        if mark.is_null() {
            store(db, bot, id, 0, 0, 0)?;
            db.exec("UPDATE items SET seen=CASE WHEN (SELECT coalesce(max(id),0) FROM events WHERE item=?1 AND actor!='owner')<=?2 THEN updated ELSE 0 END,
                cleared_event=coalesce((SELECT max(id) FROM events WHERE item=?1 AND id<=?3),0) WHERE id=?1",params![id,at,saved["cleared"]])?;
            continue;
        }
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
        let unread = if unread > cleared.max(saved.n("cleared")) {
            unread
        } else {
            0
        };
        store(db, bot, id, seen, cleared, unread)?;
        db.exec("UPDATE items SET seen=CASE WHEN ?>0 THEN 0 WHEN ?>=(SELECT coalesce(max(id),0) FROM events WHERE item=? AND actor!='owner') THEN updated ELSE seen END,cleared_event=max(cleared_event,?) WHERE id=?",params![unread,seen,id,cleared,id])?;
    }
    db.exec("DELETE FROM item_marks WHERE rowid IN (SELECT rowid FROM item_marks WHERE bot=? ORDER BY (item IN (SELECT value FROM json_each(?))) DESC,(cleared>0) DESC,(unread>0) DESC,rowid DESC LIMIT -1 OFFSET 500)",params![bot,json!(incoming)])?;
    let mut out = json!({"marks":{},"count":writes.len()});
    out["marks"] = read(db, bot)?;
    if unverified {
        out["pruneUnverified"] = json!(true);
    }
    if !p["clearedThrough"].is_null() {
        out["clearedThrough"] = json!(format!("e{}", saved.n("cleared")));
    }
    Ok(out)
}
