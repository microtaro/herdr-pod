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

fn save_loose(db: &Store, order: &[String], keep_rows: bool) -> Result<()> {
    let start = order
        .iter()
        .take_while(|k| k.starts_with("folder:"))
        .count();
    let keys = &order[start..];
    if keys.is_empty() || (!keep_rows && !keys.iter().any(|k| k.starts_with("folder:"))) {
        db.exec("DELETE FROM settings WHERE name='sidebar.loose'", [])?;
    } else {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('sidebar.loose',?)",
            [serde_json::to_string(keys)?],
        )?;
    }
    Ok(())
}

fn root_ranked(db: &Store) -> Result<Vec<V>> {
    db.rows(
        "SELECT 'bot:'||b.id AS key,b.created,0 AS kind_order,b.rowid AS input_order,
         coalesce((SELECT CAST(value AS INTEGER) FROM settings WHERE name='sidebar.rank/bot/'||b.id),nullif(b.position,0),-1) AS rank
         FROM bots b WHERE b.archived=0 AND b.folder='' AND b.id NOT LIKE 'project:%'
         AND EXISTS(SELECT 1 FROM chats c WHERE c.bot=b.id AND c.room IS NULL AND c.kind='home' AND c.closed=0)
         UNION ALL SELECT 'room:'||r.id AS key,r.created,1 AS kind_order,r.rowid AS input_order,
         coalesce((SELECT CAST(value AS INTEGER) FROM settings WHERE name='sidebar.rank/room/'||r.id),nullif(r.position,0),-1) AS rank
         FROM rooms r WHERE r.archived=0 AND r.folder='' AND r.main IS NULL
         AND EXISTS(SELECT 1 FROM chats c JOIN bots b ON b.id=c.bot WHERE c.room=r.id AND c.closed=0 AND b.archived=0)
         ORDER BY rank,created DESC,kind_order,input_order",
        [],
    )
}

fn entry_key(row: &V) -> String {
    format!("{}:{}", row.s("kind"), row.s("id"))
}

fn placement_index(order: &[String], p: &V) -> Result<usize> {
    if p["rootRelative"].is_object() {
        let relative = &p["rootRelative"];
        let key = entry_key(relative);
        return Ok(order
            .iter()
            .position(|row| row == &key)
            .context("移動先が変わりました")?
            + usize::from(relative.yes("after")));
    }
    Ok(match p["rootBefore"].as_str() {
        Some("") => order.len(),
        Some(to) => order
            .iter()
            .position(|key| key == to)
            .context("移動先が変わりました")?,
        None if !p.s("before").is_empty() => order
            .iter()
            .position(|key| {
                key.split_once(':')
                    .is_some_and(|(_, id)| id == p.s("before"))
            })
            .unwrap_or(order.len()),
        None => order.len(),
    })
}

fn order_root(db: &Store, p: &V, entries: &[V], folders: bool) -> Result<()> {
    let saved = loose(db)?;
    if saved.is_empty()
        && p["rootBefore"].is_null()
        && p["rootRelative"].is_null()
        && p["visibleRoot"].is_null()
    {
        return Ok(());
    }
    let mut keys = db.rows(
        "SELECT 'folder:'||name AS key FROM folders ORDER BY position,rowid",
        [],
    )?;
    keys.extend(root_ranked(db)?);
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
    if let Some(visible) = p["visibleRoot"].as_array() {
        let allowed = order
            .iter()
            .map(String::as_str)
            .collect::<std::collections::HashSet<_>>();
        let mut seen = std::collections::HashSet::new();
        let shown = visible
            .iter()
            .filter_map(V::as_str)
            .filter(|key| allowed.contains(key) && seen.insert(*key))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        order.retain(|key| !seen.contains(key.as_str()));
        order.splice(..0, shown);
    }
    if folders || p.s("folder").is_empty() {
        let at = placement_index(&order, p)?;
        order.splice(at..at, moving);
    }
    let keep_rows = (p["rootBefore"].is_string()
        || p["rootRelative"].is_object()
        || p["visibleRoot"].is_array())
        && p.yes("layoutOnly")
        || !saved.is_empty() && !saved.iter().any(|key| key.starts_with("folder:"));
    save_loose(db, &order, keep_rows)
}

pub fn member_orders(db: &Store) -> Result<V> {
    let mut result = json!({});
    for row in db.rows(
        "SELECT substr(name,17) AS folder,value FROM settings WHERE name LIKE 'sidebar.members/%'",
        [],
    )? {
        result[row.s("folder")] = serde_json::from_str(row.s("value"))?;
    }
    Ok(result)
}

fn folder_members(db: &Store, p: &V, moved: &[V]) -> Result<()> {
    let folder = p.s("folder");
    let mut order = db
        .rows(
            "SELECT 'bot:'||id AS key,position,created FROM bots WHERE archived=0 AND folder=?1
         UNION ALL SELECT 'room:'||id AS key,position,created FROM rooms
         WHERE archived=0 AND main IS NULL AND folder=?1 ORDER BY position,created,key",
            [folder],
        )?
        .into_iter()
        .map(|row| row.s("key").to_owned())
        .collect::<Vec<_>>();
    let setting = format!("sidebar.members/{folder}");
    if let Some(saved) = db
        .rows("SELECT value FROM settings WHERE name=?", [&setting])?
        .first()
    {
        let saved: Vec<String> = serde_json::from_str(saved.s("value"))?;
        order.sort_by_key(|key| saved.iter().position(|x| x == key).map_or(0, |pos| pos + 1));
    }
    let moving = moved
        .iter()
        .map(|row| format!("{}:{}", row.s("kind"), row.s("id")))
        .collect::<Vec<_>>();
    order.retain(|key| !moving.contains(key));
    if let Some(shown) = p["visible"].as_array() {
        let visible = shown
            .iter()
            .filter_map(V::as_str)
            .filter(|key| order.iter().any(|x| x == key))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let visible_set = visible.iter().collect::<std::collections::HashSet<_>>();
        ensure!(
            visible_set.len() == visible.len(),
            "並び順に対象が重複しています"
        );
        order.retain(|key| !visible_set.contains(key));
        order.splice(..0, visible);
    }
    let at = if p["relative"].is_object() {
        let target = format!("{}:{}", p["relative"].s("kind"), p["relative"].s("id"));
        order
            .iter()
            .position(|key| *key == target)
            .context("移動先が変わりました")?
            + usize::from(p["relative"].yes("after"))
    } else {
        order.len()
    };
    order.splice(at..at, moving);
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
        params![setting, serde_json::to_string(&order)?],
    )?;
    Ok(())
}

pub fn verify_origin(db: &Store, p: &V) -> Result<()> {
    if let Some(environment) = p["expectedEnvironment"].as_str() {
        ensure!(
            environment == servers::identity(db)?,
            "接続先が変更されました。もう一度開いてください"
        );
    }
    if let Some(root) = p["expectedRoot"].as_str() {
        ensure!(
            Path::new(root) == db.root,
            "保存先が変更されました。もう一度開いてください"
        );
    }
    Ok(())
}

fn check_folder_id(db: &Store, name: &str, expected: &V) -> Result<()> {
    if !expected.is_null() {
        let saved = db.one("SELECT (SELECT value FROM settings WHERE name='folder.id/'||?1) AS id FROM folders WHERE name=?1", [name])?;
        ensure!(&saved["id"] == expected, "フォルダーが変更されました。もう一度開いてください");
    }
    Ok(())
}

pub fn folder(db: &Store, p: &V) -> Result<V> {
    verify_origin(db, p)?;
    let name = p.s("name").trim();
    let old = p.s("old");
    if let Some(before) = p.get("expectedFolders") {
        let known = before.as_array().context("フォルダーの一覧を確認してください")?;
        let current = db.rows("SELECT name FROM folders",[])?;
        ensure!(known.len() == current.len() && current.iter().all(|f|known.contains(&f["name"])),
            "フォルダーの一覧が変更されました。もう一度開いてください");
    }
    let mut orig = json!({"icon":"▰","color":""});
    if !old.is_empty() {
        orig = db.one("SELECT * FROM folders WHERE name=?", [old])?;
        check_folder_id(db, old, &p["expectedFolderId"])?;
        if let Some(style) = p.get("expectedStyle") {
            ensure!(style["icon"] == orig["icon"] && style["color"] == orig["color"],
                "アイコンが変更されました。もう一度開いてください");
        }
        if name.is_empty() && let Some(members) = p.get("expectedMembers") {
            let prior = members.as_array().context("元の所属を確認してください")?;
            for member in db.rows("SELECT 'bot:'||id AS key FROM bots WHERE folder=?1 AND archived=0
                UNION ALL SELECT 'room:'||id AS key FROM rooms WHERE folder=?1 AND archived=0 AND main IS NULL", [old])? {
                ensure!(prior.contains(&member["key"]), "フォルダーに新しいメンバーがいます。もう一度開いてください");
            }
        }
        if old != name {
            if name.is_empty() {
                db.exec("DELETE FROM settings WHERE name='folder.id/'||?",[old])?;
                db.exec(
                    "DELETE FROM settings WHERE name='sidebar.members/'||?",
                    [old],
                )?;
            } else {
                db.exec("UPDATE settings SET name='folder.id/'||? WHERE name='folder.id/'||?",[name,old])?;
                db.exec(
                    "UPDATE settings SET name='sidebar.members/'||? WHERE name='sidebar.members/'||?",
                    [name, old],
                )?;
            }
            let mut layout = loose(db)?;
            if let Some(i) = layout.iter().position(|k| *k == format!("folder:{old}")) {
                if name.is_empty() {
                    layout.remove(i);
                } else {
                    layout[i] = format!("folder:{name}");
                }
                let last_folder =
                    name.is_empty() && !db.has("SELECT 1 FROM folders WHERE name<>?", [old])?;
                save_loose(db, &layout, p.yes("layoutOnly") || last_folder)?;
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
            if !db.has("SELECT 1 FROM folders", [])? {
                finish_root_layout(db)?;
            }
            return Ok(json!({"removed":true}));
        }
    }
    if p.yes("folderDialog") && old != name {
        text(name, 220)?;
        ensure!(name.encode_utf16().count() <= 55, "フォルダー名は55文字以内です");
        let normalized = name.to_lowercase();
        ensure!(!matches!(normalized.as_str(),"no folder"|"フォルダーなし") &&
            !db.rows("SELECT name FROM folders WHERE name<>?",[old])?
                .iter().any(|r|r.s("name").trim().to_lowercase()==normalized), "同じ名前のフォルダーがあります");
    } else {
        text(name, 220)?;
    }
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
            "INSERT INTO folders(name,color,icon,position) VALUES(?,?,?,CASE WHEN ? THEN (SELECT coalesce(min(position),1)-1 FROM folders) ELSE 0 END)",
            params![name, color, icon, p.yes("folderDialog")],
        )?;
        // The context menu's "New folder" also moves the selection.
        // Keep both within the same transaction if an entry has gone stale.
        if !p["entries"].is_null() {
            apply(
                db,
                &json!({"action":"move","folder":name,"entries":p["entries"],"layoutOnly":p.yes("layoutOnly")}),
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

pub fn current_rank(db: &Store, kind: &str, id: &str, legacy: i64) -> Result<Option<i64>> {
    let key = format!("sidebar.rank/{kind}/{id}");
    Ok(db
        .rows(
            "SELECT CAST(value AS INTEGER) AS rank FROM settings WHERE name=?",
            [&key],
        )?
        .first()
        .map(|row| row.n("rank"))
        .or_else(|| (legacy > 0).then_some(legacy)))
}

// The legacy position column retains older ordering, including the order of folder members.
pub fn set_rank(db: &Store, kind: &str, id: &str, rank: i64) -> Result<()> {
    ensure!(rank >= 0, "表示順を確認してください");
    let key = format!("sidebar.rank/{kind}/{id}");
    db.exec(
        "INSERT INTO settings(name,value) VALUES(?,?) ON CONFLICT(name)
         DO UPDATE SET value=excluded.value WHERE settings.value<>excluded.value",
        params![key, rank.to_string()],
    )?;
    Ok(())
}

pub fn update_loose_ranks(db: &Store) -> Result<()> {
    let layout = loose(db)?;
    if layout.is_empty() {
        return Ok(());
    }
    let placed = layout
        .iter()
        .map(String::as_str)
        .collect::<std::collections::HashSet<_>>();
    let ranked = root_ranked(db)?;
    let mut next = ranked
        .iter()
        .filter(|row| row.n("rank") >= 0 || placed.contains(row.s("key")))
        .map(|row| row.s("key"));
    let mut ordered = Vec::new();
    for key in &layout {
        if key.starts_with("folder:") {
            ordered.push(key.clone());
        } else if let Some(row) = next.next() {
            ordered.push(row.to_owned());
        }
    }
    ordered.extend(next.map(str::to_owned));
    if ordered != layout {
        save_loose(db, &ordered, true)?;
    }
    Ok(())
}

fn finish_root_layout(db: &Store) -> Result<()> {
    let saved = loose(db)?;
    if saved.is_empty() {
        return Ok(());
    }
    let rows = root_ranked(db)?;
    let active = rows
        .iter()
        .map(|row| row.s("key"))
        .collect::<std::collections::HashSet<_>>();
    let placed = saved
        .iter()
        .map(String::as_str)
        .collect::<std::collections::HashSet<_>>();
    let missing = rows
        .iter()
        .map(|row| row.s("key"))
        .filter(|key| !placed.contains(key));
    let existing = saved
        .iter()
        .map(String::as_str)
        .filter(|key| active.contains(key));
    for (index, key) in missing.chain(existing).enumerate() {
        if let Some((kind, id)) = key.split_once(':') {
            set_rank(db, kind, id, index as i64)?;
        }
    }
    db.exec("DELETE FROM settings WHERE name='sidebar.loose'", [])?;
    Ok(())
}

fn rank(db: &Store, p: &V) -> Result<V> {
    let entries = p["entries"].as_array().context("対象を選択してください")?;
    let [entry] = entries.as_slice() else {
        bail!("並べ替える対象を1件選択してください")
    };
    let id = entry.field("id", 150)?;
    let kind = entry.s("kind");
    let table = match kind {
        "bot" => "bots",
        "room" => "rooms",
        _ => bail!("対象の種類が不明です"),
    };
    let current = db.one(
        &format!("SELECT position FROM {table} WHERE id=? AND archived=0"),
        [id],
    )?;
    let previous = current_rank(db, kind, id, current.n("position"))?;
    let rank = entry["rank"]
        .as_i64()
        .filter(|value| *value >= 0)
        .context("整数の並び順を指定してください")?;
    if previous == Some(rank) {
        return Ok(json!({"affected":0}));
    }
    ensure!(
        entry.get("expected") == Some(&json!(previous)),
        "並び順が変わりました。もう一度移動してください"
    );
    set_rank(db, kind, id, rank)?;
    update_loose_ranks(db)?;
    Ok(json!({"affected":1}))
}

pub fn apply(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    verify_origin(db, p)?;
    let action = p.s("action");
    if action == "rank" {
        return rank(db, p);
    }
    let folder = p.s("folder");
    if action == "move" && !folder.is_empty() {
        check_folder_id(db,folder,&p["expectedFolderId"])?;
        ensure!(
            db.has("SELECT 1 FROM folders WHERE name=?", [folder])?,
            "移動先がありません"
        );
    }
    let selected = p["entries"].as_array().context("対象を選択してください")?;
    ensure!(!selected.is_empty(), "対象を選択してください");
    if action == "order" && selected[0]["kind"] == "folder" {
        check_folder_id(db,selected[0].s("id"),&p["expectedFolderId"])?;
    }
    let mut seen = std::collections::HashSet::new();
    for e in selected {
        let id = e.field("id", if e["kind"] == "folder" { 220 } else { 150 })?;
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
    if p["folderTarget"].is_object() {
        let target = p["folderTarget"].field("id", 220)?;
        ensure!(
            db.has("SELECT 1 FROM folders WHERE name=?", [target])?
                && !seen.contains(&("folder", target)),
            "移動先が変わりました"
        );
    }
    if let Some(relative) = p["rootRelative"].as_object() {
        let kind = relative.get("kind").and_then(V::as_str).unwrap_or("");
        let id = p["rootRelative"].field("id", 220)?;
        let exists = match kind {
            "folder" => db.has("SELECT 1 FROM folders WHERE name=?", [id])?,
            "bot" | "room" => root_ranked(db)?
                .iter()
                .any(|row| row.s("key") == format!("{kind}:{id}")),
            _ => false,
        };
        ensure!(
            exists && !seen.contains(&(kind, id)),
            "移動先が変わりました"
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
    if p.yes("layoutOnly") && matches!(action, "move" | "order") {
        if let Some(folders) = p["visibleFolders"].as_array() {
            for entry in folders {
                let name = entry.field("folder", 220)?;
                if name != folder && db.has("SELECT 1 FROM folders WHERE name=?", [name])? {
                    folder_members(db, entry, &[])?;
                }
            }
        }
    }
    if action == "move" && p.yes("layoutOnly") {
        order_root(db, p, selected, false)?;
        if !folder.is_empty() {
            folder_members(db, p, selected)?;
        }
    } else if matches!(action, "order" | "move") {
        let folders = selected[0]["kind"] == "folder";
        let before = p.s("before");
        let mut order=db.rows(if folders{"SELECT name AS id,'folder' AS kind FROM folders ORDER BY position,rowid"}else{
            "SELECT id,'bot' AS kind,position,created FROM bots WHERE archived=0 UNION ALL SELECT id,'room' AS kind,position,created FROM rooms WHERE archived=0 ORDER BY position,created,id"
        },[])?;
        ensure!(
            selected.iter().all(|x| (x["kind"] == "folder") == folders),
            "移動する対象を確認してください"
        );
        let folders_only = folders && p["folderTarget"].is_object() && p["rootRelative"].is_null();
        if !folders_only {
            order_root(db, p, selected, folders)?;
        }
        order.retain(|r| !seen.contains(&(r.s("kind"), r.s("id"))));
        let at = if folders_only {
            order
                .iter()
                .position(|row| row["id"] == p["folderTarget"]["id"])
                .context("移動先が変わりました")?
                + usize::from(p["folderTarget"].yes("after"))
        } else if before.is_empty() {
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
        if folders_only {
            let mut layout = loose(db)?;
            let slot_count = layout
                .iter()
                .filter(|key| key.starts_with("folder:"))
                .count();
            let mut folders = order.iter().skip(order.len().saturating_sub(slot_count));
            for key in layout.iter_mut().filter(|key| key.starts_with("folder:")) {
                if let Some(folder) = folders.next() {
                    *key = format!("folder:{}", folder.s("id"));
                }
            }
            save_loose(db, &layout, true)?;
        }
    }
    if !matches!(action, "read" | "unread" | "order") {
        for e in selected.iter().filter(|e| e["kind"] == "bot") {
            manifest(&db.bot(e.s("id"))?)?;
        }
    }
    Ok(json!({"affected":affected}))
}

// The host mirrors display options for its owner. No window or host paths.
fn normalized_view(input:&V)->V {
    let mut view=json!({
        "sortBy":"manual","hidePausedBots":false,"hideSleepingBots":false,
        "hideSharedBots":false,"hidePoppedOutBots":false,"hideSleepingWorkers":false,
        "workerDisplay":{"projectBadge":false,"projectName":false,"agentIcon":true,"timestamp":true,"status":true}
    });
    if matches!(input.s("sortBy"),"manual"|"name"|"smart"|"recent") {
        view["sortBy"]=input["sortBy"].clone();
    }
    for k in ["hidePausedBots","hideSleepingBots","hideSharedBots","hidePoppedOutBots","hideSleepingWorkers"] {
        view[k]=json!(input[k]==true);
    }
    for k in ["projectBadge","projectName","agentIcon","timestamp","status"] {
        if input["workerDisplay"][k].is_boolean() {view["workerDisplay"][k]=input["workerDisplay"][k].clone();}
    }
    view
}

pub(super) fn display(db:&Store)->Result<V> {
    let row=db.one("SELECT (SELECT value FROM settings WHERE name='sidebar.view') AS config",[])?;
    Ok(normalized_view(&serde_json::from_str(row.s("config")).unwrap_or_default()))
}
pub(super) fn save_view(db:&Store,p:&V)->Result<V> {
    rooms::verify_origin(db,p)?;
    offers::owner(p)?;
    p.field("expectedEnvironment",128)?;
    p.field("expectedRoot",4096)?;
    ensure!(p["view"].is_object(),"サイドバーの表示を確認してください");
    let view=normalized_view(&p["view"]);
    db.exec("INSERT INTO settings(name,value) VALUES('sidebar.view',?)
        ON CONFLICT(name) DO UPDATE SET value=excluded.value WHERE settings.value<>excluded.value",params![view])?;
    Ok(view)
}

pub(super) fn folder_mirror(db:&Store)->Result<Vec<V>> {
    let mut folders=db.rows("SELECT coalesce(s.value,f.name) AS id,f.name,f.color,f.icon,f.position AS sidebarOrder
        FROM folders f LEFT JOIN settings s ON s.name='folder.id/'||f.name
        WHERE trim(f.name)!='' ORDER BY f.position,f.rowid LIMIT 100",[])?;
    let order=member_orders(db)?;
    let mut room=2000;
    for folder in &mut folders {
        let mut members=db.rows("SELECT 'bot:'||id AS key,position,created FROM bots WHERE archived=0 AND folder=?1
            UNION ALL SELECT 'room:'||id AS key,position,created FROM rooms WHERE archived=0 AND folder=?1 AND main IS NULL
            ORDER BY position,created DESC LIMIT ?2",params![folder["name"],room])?;
        if let Some(keys)=order[folder.s("name")].as_array() {
            members.sort_by_key(|m|keys.iter().position(|k|*k==m["key"]).unwrap_or(usize::MAX));
        }
        room-=members.len();
        folder["folded"]=json!(false);
        folder["keys"]=json!(members.iter().map(|m|&m["key"]).collect::<Vec<_>>());
        let icon=folder.s("icon");
        folder["icon"]=if icon.starts_with("data:") || icon.len()>32 {
            json!({"type":"letters","text":folder.s("name").chars().take(2).collect::<String>()})
        } else if icon.chars().any(|c|!c.is_alphanumeric()) {
            json!({"type":"emoji","emoji":icon})
        } else {json!({"type":"letters","text":icon})};
    }
    Ok(folders)
}
