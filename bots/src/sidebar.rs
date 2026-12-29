//! Sidebar commands are applied as one transaction across bots and rooms.
use super::*;

// Top-level rows can be interleaved. Older clients still use the separate
// position columns for their folder and conversation lists.
pub fn loose(db: &Store) -> Result<Vec<String>> {
    let stored = db.rows("SELECT value FROM settings WHERE name='sidebar.loose'", [])?;
    Ok(match stored.first() {
        Some(row) => serde_json::from_str(row.s("value"))?,
        None => vec![],
    })
}

fn save_loose(db: &Store, order: &[String]) -> Result<()> {
    let start = order
        .iter()
        .take_while(|k| k.starts_with("folder:"))
        .count();
    let keys = &order[start..];
    if !keys.iter().any(|k| k.starts_with("folder:")) {
        db.exec("DELETE FROM settings WHERE name='sidebar.loose'", [])?;
    } else {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('sidebar.loose',?)",
            [serde_json::to_string(keys)?],
        )?;
    }
    Ok(())
}

fn order_root(db: &Store, p: &V, entries: &[V], folders: bool) -> Result<()> {
    let saved = loose(db)?;
    if saved.is_empty() && p["rootBefore"].is_null() {
        return Ok(());
    }
    let mut keys = db.rows(
        "SELECT 'folder:'||name AS key FROM folders ORDER BY position,rowid",
        [],
    )?;
    keys.extend(db.rows(
        "SELECT 'bot:'||id AS key,position,created FROM bots WHERE archived=0 AND folder=''
         UNION ALL SELECT 'room:'||id AS key,position,created FROM rooms
         WHERE archived=0 AND folder='' AND main IS NULL ORDER BY position,created,key",
        [],
    )?);
    let moving = entries
        .iter()
        .map(|e| format!("{}:{}", e.s("kind"), e.s("id")))
        .collect::<Vec<_>>();
    let known = saved
        .iter()
        .enumerate()
        .map(|(i, k)| (k, i + 1))
        .collect::<std::collections::HashMap<_, _>>();
    let mut order = keys
        .iter()
        .map(|x| x.s("key").to_owned())
        .filter(|k| !moving.contains(k))
        .collect::<Vec<_>>();
    order.sort_by_key(|k| known.get(k).copied().unwrap_or(0));
    if folders || p.s("folder").is_empty() {
        let at = match p["rootBefore"].as_str() {
            Some("") => order.len(),
            Some(to) => order
                .iter()
                .position(|k| k == to)
                .context("移動先が変わりました")?,
            None if !p.s("before").is_empty() => order
                .iter()
                .position(|k| k.split_once(':').is_some_and(|(_, id)| id == p.s("before")))
                .unwrap_or(order.len()),
            None => order.len(),
        };
        order.splice(at..at, moving);
    }
    save_loose(db, &order)
}

pub fn folder(db: &Store, p: &V) -> Result<V> {
    let name = p.s("name").trim();
    let old = p.s("old");
    let mut orig = json!({"icon":"▰","color":""});
    if !old.is_empty() {
        orig = db.one("SELECT * FROM folders WHERE name=?", [old])?;
        if old != name {
            let mut layout = loose(db)?;
            if let Some(i) = layout.iter().position(|k| *k == format!("folder:{old}")) {
                if name.is_empty() {
                    layout.remove(i);
                } else {
                    layout[i] = format!("folder:{name}");
                }
                save_loose(db, &layout)?;
            }
            db.exec(
                "UPDATE bots SET folder=?,revision=revision+1 WHERE folder=?",
                params![name, old],
            )?;
            db.exec(
                "UPDATE rooms SET folder=? WHERE folder=?",
                params![name, old],
            )?;
        }
        if name.is_empty() {
            db.exec("DELETE FROM folders WHERE name=?", [old])?;
            return Ok(json!({"removed":true}));
        }
    }
    text(name, 150)?;
    let color = p["color"].as_str().unwrap_or(orig.s("color"));
    let icon = p["icon"].as_str().unwrap_or(orig.s("icon"));
    ensure!(
        color.is_empty()
            || (color.len() == 7
                && color.starts_with('#')
                && color[1..].bytes().all(|c| c.is_ascii_hexdigit())),
        "色を選んでください"
    );
    ensure!(
        !icon.is_empty()
            && ((icon.chars().count() <= 3 && !icon.contains(char::is_control))
                || files::valid_portrait(icon)),
        "アイコンを選んでください"
    );
    ensure!(
        !db.has(
            "SELECT 1 FROM folders WHERE name=? AND name<>?",
            [name, old]
        )?,
        "同じ名前のフォルダーがあります"
    );
    if old.is_empty() {
        db.exec(
            "INSERT INTO folders(name,color,icon) VALUES(?,?,?)",
            [name, color, icon],
        )?;
        // The context menu's "New folder" also moves the selection.
        // Keep both within the same transaction if an entry has gone stale.
        if !p["entries"].is_null() {
            apply(
                db,
                &json!({"action":"move","folder":name,"entries":p["entries"]}),
                &mut Effects::default(),
            )?;
        }
    } else {
        db.exec(
            "UPDATE folders SET name=?,color=?,icon=? WHERE name=?",
            [name, color, icon, old],
        )?;
    }
    Ok(json!({"name":name}))
}

pub fn apply(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let action = p.s("action");
    let folder = p.s("folder");
    if action == "move" && !folder.is_empty() {
        ensure!(
            db.has("SELECT 1 FROM folders WHERE name=?", [folder])?,
            "移動先がありません"
        );
    }
    let selected = p["entries"].as_array().context("対象を選択してください")?;
    ensure!(!selected.is_empty(), "対象を選択してください");
    let mut seen = std::collections::HashSet::new();
    for e in selected {
        let id = e.field("id", 150)?;
        let kind = e.s("kind");
        ensure!(seen.insert((kind, id)), "対象が重複しています");
        if kind == "folder" {
            ensure!(
                action == "order" && db.has("SELECT 1 FROM folders WHERE name=?", [id])?,
                "フォルダーを確認してください"
            );
            continue;
        }
        let table = match kind {
            "bot" => "bots",
            "room" => "rooms",
            _ => bail!("対象の種類が不明です"),
        };
        let current = db.one(
            &format!("SELECT * FROM {table} WHERE id=? AND archived=0"),
            [id],
        )?;
        ensure!(
            e["revision"].is_null() || current["revision"] == e["revision"],
            "設定が変更されました。再度選択してください"
        );
        ensure!(
            e["folder"].is_null() || current["folder"] == e["folder"],
            "移動済みです。再度選択してください"
        );
    }
    let mut affected = 0;
    for e in selected {
        let id = e.s("id");
        let bot = e["kind"] == "bot";
        let table = if bot { "bots" } else { "rooms" };
        let rev = if bot { ",revision=revision+1" } else { "" };
        match action {
            "pause" | "resume" if !bot => continue,
            "pause" | "resume" | "mute" | "unmute" => {
                let f = if matches!(action, "pause" | "resume") {
                    "paused"
                } else {
                    "muted"
                };
                let on = matches!(action, "pause" | "mute");
                affected += db.exec(
                    &format!("UPDATE {table} SET {f}=?{rev} WHERE id=? AND {f}<>?"),
                    params![on, id, on],
                )?;
                if action == "resume" {
                    for row in db.rows("SELECT DISTINCT c.id FROM chats c JOIN messages m ON c.id=m.chat WHERE c.bot=? AND m.delivery='queued' AND c.closed=0",[id])?{fx.wake.push(row.s("id").into());}
                }
            }
            "read" | "unread" => {
                let filter = if bot {
                    "bot=? AND room IS NULL"
                } else {
                    "room=?"
                };
                let target = if action == "read" {
                    "max(seen,coalesce((SELECT max(id) FROM messages WHERE chat=chats.id),0))"
                } else {
                    "coalesce((SELECT max(id)-1 FROM messages WHERE chat=chats.id AND role IN ('agent','answer','peer','report','failure')),seen)"
                };
                affected += db.exec(
                    &format!("UPDATE chats SET seen={target} WHERE {filter}"),
                    [id],
                )?;
            }
            "move" => {
                affected += db.exec(
                    &format!("UPDATE {table} SET folder=?{rev} WHERE id=? AND folder<>?"),
                    params![folder, id, folder],
                )?;
                if !bot {
                    db.exec(
                        "UPDATE rooms SET folder=? WHERE main=?",
                        params![folder, id],
                    )?;
                }
            }
            "order" => {}
            _ => bail!("操作を選んでください"),
        }
    }
    if matches!(action, "order" | "move") {
        let folders = selected[0]["kind"] == "folder";
        let before = p.s("before");
        let mut order=db.rows(if folders{"SELECT name AS id,'folder' AS kind FROM folders ORDER BY position,rowid"}else{
            "SELECT id,'bot' AS kind,position,created FROM bots WHERE archived=0 UNION ALL SELECT id,'room' AS kind,position,created FROM rooms WHERE archived=0 ORDER BY position,created,id"
        },[])?;
        ensure!(
            selected.iter().all(|x| (x["kind"] == "folder") == folders),
            "移動する対象を確認してください"
        );
        order_root(db, p, selected, folders)?;
        order.retain(|r| !seen.contains(&(r.s("kind"), r.s("id"))));
        let at = if before.is_empty() {
            order.len()
        } else {
            order
                .iter()
                .position(|r| r["id"] == before)
                .context("移動先が変わりました")?
        };
        order.splice(at..at, selected.iter().cloned());
        for (pos, r) in order.iter().enumerate() {
            let sql = match r.s("kind") {
                "folder" => "UPDATE folders SET position=? WHERE name=?",
                "room" => "UPDATE rooms SET position=? WHERE id=?",
                _ => "UPDATE bots SET position=? WHERE id=?",
            };
            db.exec(sql, params![pos + 1, r["id"]])?;
        }
    }
    if !matches!(action, "read" | "unread" | "order") {
        for e in selected.iter().filter(|e| e["kind"] == "bot") {
            manifest(&db.bot(e.s("id"))?)?;
        }
    }
    Ok(json!({"affected":affected}))
}
