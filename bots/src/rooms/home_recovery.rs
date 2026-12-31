//! A legacy group gets the same hidden home as a new group. Its seats still
//! belong to their bots and retain their conversations and terminal leases.
use super::*;
use std::io::Read;

const RESERVED: &str = "room.homeReservation/";
const MARKER: &str = ".pod-group-home";
const LEGACY: &str = "SELECT id,name,revision FROM rooms
    WHERE main IS NULL AND archived=0 AND (home IS NULL OR home='')";

fn reservation_key(id: &str) -> String {
    format!("{RESERVED}{id}")
}

fn missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

fn marker_matches(path: &Path, expected: &str) -> Result<bool> {
    let marker = path.join(MARKER);
    match marker.symlink_metadata() {
        Ok(info) if !info.is_file() => return Ok(false),
        Err(error) if missing(&error) => return Ok(false),
        result => {
            result?;
        }
    }
    let marker = match platform::read_regular(&marker, true) {
        Ok(file) => file,
        Err(error) if error.downcast_ref::<io::Error>().is_some_and(missing) => return Ok(false),
        Err(error) => return Err(error).context("予約したグループホームを確認できません"),
    };
    let mut proof = Vec::new();
    marker
        .take(expected.len() as u64 + 1)
        .read_to_end(&mut proof)?;
    Ok(proof == expected.as_bytes())
}

fn reserved_home(db: &Store, key: &str) -> Result<Option<PathBuf>> {
    let Some(row) = db
        .rows("SELECT value FROM settings WHERE name=?", [key])?
        .pop()
    else {
        return Ok(None);
    };
    let Ok(record) = serde_json::from_str::<V>(row.s("value")) else {
        return Ok(None);
    };
    let path = Path::new(record.s("path"));
    let token = record.s("token");
    if token.len() != 32
        || path.parent() != Some(db.root.join("bots").as_path())
        || db.has(
            "SELECT 1 FROM bots WHERE home=?1 UNION ALL SELECT 1 FROM rooms WHERE home=?1",
            params![path],
        )?
    {
        return Ok(None);
    }
    match path.symlink_metadata() {
        Ok(info) if !info.is_dir() => return Ok(None),
        Err(error) if missing(&error) => return Ok(None),
        result => {
            result?;
        }
    }
    match path.resolved() {
        Ok(target) if target != path => return Ok(None),
        Err(error) if missing(&error) => return Ok(None),
        result => {
            result?;
        }
    }
    Ok(marker_matches(path, &format!("{key}\n{token}"))?.then(|| path.to_path_buf()))
}

fn current_legacy(db: &Store, expected: &V) -> Result<Option<V>> {
    let current = db
        .rows(&format!("{LEGACY} AND id=?"), [expected.s("id")])?
        .pop();
    if let Some(room) = &current {
        ensure!(
            room["revision"] == expected["revision"],
            "ホームの復旧中にグループが変更されました"
        );
    }
    Ok(current)
}

fn discard_unregistered(
    db: &Store,
    path: &Path,
    identity: (u64, u64),
    key: &str,
    proof: &str,
) -> Result<()> {
    if path.resolved().ok().as_deref() != Some(path)
        || platform::directory_identity(path).ok() != Some(identity)
        || db.has("SELECT 1 FROM settings WHERE name=?1 AND CASE WHEN json_valid(value) THEN json_extract(value,'$.path') END=?2
                  UNION ALL SELECT 1 FROM rooms WHERE home=?2 UNION ALL SELECT 1 FROM bots WHERE home=?2", params![key, path])?
    {
        return Ok(());
    }
    let mut entries = fs::read_dir(path)?;
    if let Some(entry) = entries.next().transpose()? {
        if entry.file_name() != MARKER || entries.next().is_some() || !marker_matches(path, proof)?
        {
            return Ok(());
        }
        if platform::directory_identity(path)? != identity {
            return Ok(());
        }
        fs::remove_file(entry.path())?;
    }
    // The directory can only be removed while empty. Never remove its tree.
    if platform::directory_identity(path)? == identity {
        fs::remove_dir(path)?;
    }
    Ok(())
}

fn reserve(db: &Store, expected: &V, is_current: &impl Fn() -> bool) -> Result<bool> {
    let mut created = None;
    let result = db.tx(true, || {
        if !is_current() {
            return Ok(false);
        }
        let Some(room) = current_legacy(db, expected)? else {
            return Ok(false);
        };
        let key = reservation_key(room.s("id"));
        if reserved_home(db, &key)?.is_none() {
            let path = homes::reserve(db, room.s("name"), true)?;
            let token = uid();
            let proof = format!("{key}\n{token}");
            let identity = platform::directory_identity(&path)?;
            created = Some((path.clone(), identity, key.clone(), proof.clone()));
            // A path alone cannot prove that a directory was reserved by Pod.
            // A missing or replaced directory never becomes the group's home.
            platform::private_file(&path.join(MARKER), false)?.write_all(proof.as_bytes())?;
            db.exec(
                "INSERT INTO settings(name,value) VALUES(?,?)
                ON CONFLICT(name) DO UPDATE SET value=excluded.value",
                params![key, json!({"path":path,"token":token}).to_string()],
            )?;
        }
        Ok(true)
    });
    result.or_else(|error| {
        if let Some((path, identity, key, proof)) = created
            && let Err(cleanup) = db.tx(true, || {
                discard_unregistered(db, &path, identity, &key, &proof)
            })
        {
            return Err(error.context(format!(
                "作成途中のグループホームを片付けられませんでした。{cleanup:#}"
            )));
        }
        Err(error)
    })
}

fn promote(db: &Store, expected: &V, is_current: &impl Fn() -> bool) -> Result<Option<Vec<V>>> {
    db.tx(true, || {
        if !is_current() || current_legacy(db, expected)?.is_none() {
            return Ok(None);
        }
        let id = expected.s("id");
        let key = reservation_key(id);
        let home = reserved_home(db, &key)?.context("予約したグループホームが見つかりません")?;
        ensure!(
            db.exec(
                "UPDATE rooms SET home=?,revision=revision+1
            WHERE id=? AND revision=? AND (home IS NULL OR home='')",
                params![home, id, expected["revision"]]
            )? == 1,
            "ホームの復旧中にグループが変更されました"
        );
        db.exec(
            "UPDATE rooms SET home=coalesce(nullif(home,''),?1),revision=revision+1
            WHERE main=?2 AND archived=0",
            params![home, id],
        )?;
        db.exec("DELETE FROM settings WHERE name=?", [&key])?;
        // Take this cut in the same commit as promotion. A post that already
        // deferred its wake is visible here. A later writer sees the new home.
        // Only wake queued work, never run crash recovery on fresh turns.
        let queued = db.rows(
            "SELECT c.id FROM rooms r JOIN chats c ON c.room=r.id
             WHERE (r.id=?1 OR r.main=?1) AND r.archived=0 AND c.closed=0 AND c.kind='group'
             AND EXISTS(SELECT 1 FROM messages m WHERE m.chat=c.id AND m.delivery='queued')",
            [id],
        )?;
        ensure!(is_current(), "グループの保存先が閉じられました");
        Ok(Some(queued))
    })
}

#[cfg(test)]
pub(crate) fn restore(
    db: &Store,
    is_current: impl Fn() -> bool,
    errors: &mut Vec<String>,
) -> Result<bool> {
    restore_pending(db, is_current, errors, &mut Effects::default())
}

pub(crate) fn restore_pending(
    db: &Store,
    is_current: impl Fn() -> bool,
    errors: &mut Vec<String>,
    fx: &mut Effects,
) -> Result<bool> {
    if !is_current() || db.conn.is_readonly(rusqlite::MAIN_DB)? {
        return Ok(false);
    }
    let mut changed = false;
    for room in db.rows(&format!("{LEGACY} ORDER BY created,rowid"), [])? {
        if !is_current() {
            break;
        }
        let result = reserve(db, &room, &is_current).and_then(|reserved| {
            if reserved && is_current() {
                promote(db, &room, &is_current)
            } else {
                Ok(None)
            }
        });
        match result {
            Ok(Some(queued)) => {
                changed = true;
                fx.wake
                    .extend(queued.into_iter().map(|c| c.s("id").to_owned()));
            }
            Ok(None) => (),
            Err(error) => errors.push(format!(
                "グループ「{}」のホームを復旧できませんでした。{error:#}",
                room.s("name")
            )),
        }
    }
    Ok(changed)
}

/// Only current seats in an active group with a home can resume group mail.
/// Other types of chats retain the ordinary recovery path.
pub(crate) fn can_resume(db: &Store, chat: &V) -> Result<bool> {
    if chat["kind"] != "group" {
        return Ok(true);
    }
    if chat.yes("closed") {
        return Ok(false);
    }
    db.has(
        "SELECT 1 FROM rooms r JOIN rooms g ON g.id=coalesce(r.main,r.id)
        JOIN bots b ON b.id=?2 AND b.archived=0
        WHERE r.id=?1 AND r.archived=0 AND g.archived=0 AND nullif(g.home,'') IS NOT NULL",
        params![chat["room"], chat["bot"]],
    )
}

pub(crate) fn waiting(db: &Store, chat: &V) -> Result<bool> {
    Ok(chat["kind"] == "group"
        && db.has(
            "SELECT 1 FROM rooms r JOIN rooms g ON g.id=coalesce(r.main,r.id)
         WHERE r.id=? AND r.archived=0 AND g.archived=0 AND (g.home IS NULL OR g.home='')",
            params![chat["room"]],
        )?)
}
