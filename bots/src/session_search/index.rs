//! Replacement, deletion, progress and generation changes commit together.
//! File state survives an interrupted pass. A failed read keeps its previous commit.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch("
      PRAGMA synchronous=NORMAL;
      BEGIN IMMEDIATE;
      CREATE TABLE IF NOT EXISTS state(
        incarnation TEXT NOT NULL, generation INTEGER NOT NULL DEFAULT 0,
        reconciled INTEGER, completed INTEGER, due INTEGER DEFAULT 0, degraded TEXT DEFAULT '[]');
      INSERT INTO state(incarnation) SELECT lower(hex(randomblob(16))) WHERE NOT EXISTS(SELECT 1 FROM state);
      CREATE TABLE IF NOT EXISTS populated(root TEXT PRIMARY KEY);
      CREATE TABLE IF NOT EXISTS files(
        id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, agent TEXT NOT NULL,
        modified INTEGER NOT NULL, size INTEGER NOT NULL, failed INTEGER NOT NULL DEFAULT 0,
        session TEXT, title TEXT, hint TEXT, cwd TEXT, branch TEXT, updated INTEGER, resume TEXT,
        count INTEGER DEFAULT 0, digest TEXT);
      CREATE INDEX IF NOT EXISTS files_latest ON files(updated DESC,id);
      CREATE TABLE IF NOT EXISTS messages(
        id INTEGER PRIMARY KEY, file INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
        role TEXT NOT NULL CHECK(role IN ('user','assistant')), stamp INTEGER, body TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS messages_file ON messages(file);
      CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5(
        user_text,assistant_text,identifiers,content='',contentless_delete=1,tokenize=\"unicode61 tokenchars '_.-/+'\");
      CREATE TRIGGER IF NOT EXISTS drop_words AFTER DELETE ON messages BEGIN
        DELETE FROM words WHERE rowid=old.id;
      END;
      COMMIT;")?;
    Ok(())
}

pub(super) fn reconcile(
    db: &Connection,
    home: &Path,
    cutoff: i64,
    deadline: Instant,
) -> Result<bool> {
    let (mut files, mut degraded) = sources::discover(home)?;
    let previous = db
        .prepare("SELECT root FROM populated")?
        .query_map([], |r| r.get::<_, String>(0).map(PathBuf::from))?
        .collect::<rusqlite::Result<_>>()?;
    let mut proof = sources::Retirement::new(home, &files, previous);
    let mut known = db
        .prepare("SELECT path,modified,size,failed,session,hint FROM files")?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ),
            ))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    let mut retry = Vec::new();
    files.retain(|f| f.modified >= cutoff);
    let mut due = Vec::new();
    for f in files {
        let Some(path) = f.path.to_str() else {
            continue;
        };
        match known.remove(path) {
            Some((_, _, true, _, _)) => retry.push(f),
            Some((modified, size, false, id, hint))
                if (modified, size) == (f.modified, f.size as i64)
                    && id.as_deref().and_then(|id| f.hint(id)) == hint.as_deref() =>
            {
                ()
            }
            _ => due.push(f),
        }
    }
    due.extend(retry);
    let tx = db.unchecked_transaction()?;
    let mut removed = 0;
    tx.execute("DELETE FROM populated", [])?;
    for root in &proof.populated {
        tx.execute("INSERT INTO populated VALUES(?)", [root.to_string_lossy()])?;
    }
    for (path, (modified, _, _, _, _)) in known {
        // An unreadable directory or an incomplete enumeration is not proof of deletion.
        if modified < cutoff || proof.gone(Path::new(&path), &mut degraded) {
            removed += tx.execute("DELETE FROM files WHERE path=?", [path])?;
        }
    }
    tx.execute(
        "UPDATE state SET generation=generation+?, due=?, degraded=?, reconciled=?",
        rusqlite::params![
            removed > 0,
            due.len() as i64,
            serde_json::to_string(&degraded)?,
            now()
        ],
    )?;
    tx.commit()?;
    for src in due {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        let result = sources::read(db, &src);
        let tx = db.unchecked_transaction()?;
        let path = src.path.to_str().context("invalid path")?;
        match result {
            Ok(session) => {
                tx.execute("DELETE FROM files WHERE path=?", [path])?;
                tx.execute(
                    "INSERT INTO files(path,agent,modified,size,hint) VALUES(?,?,?,?,?)",
                    rusqlite::params![
                        path,
                        src.agent,
                        src.modified,
                        src.size as i64,
                        session.as_ref().and_then(|s| src.hint(&s.id))
                    ],
                )?;
                if let Some(s) = session {
                    store(&tx, tx.last_insert_rowid(), s)?;
                }
                tx.execute("UPDATE state SET generation=generation+1", [])?;
            }
            Err(_) => {
                tx.execute(
                    "INSERT INTO files(path,agent,modified,size,failed) VALUES(?,?,?,?,1)
                    ON CONFLICT(path) DO UPDATE SET failed=1",
                    rusqlite::params![path, src.agent, src.modified, src.size as i64],
                )?;
            }
        }
        tx.execute("UPDATE state SET due=due-1", [])?;
        tx.commit()?;
    }
    db.execute("UPDATE state SET completed=?", [now()])?;
    Ok(true)
}

pub(super) fn store(db: &Connection, id: i64, s: sources::Session) -> Result<()> {
    let mut insert =
        db.prepare_cached("INSERT INTO messages(file,role,stamp,body) VALUES(?,?,?,?)")?;
    let mut tokens = db.prepare_cached(
        "INSERT INTO words(rowid,user_text,assistant_text,identifiers) VALUES(?,?,?,?)",
    )?;
    let mut count = 0;
    let mut digest = String::new();
    for m in s.messages {
        if !matches!(m.role, "user" | "assistant") {
            continue;
        }
        insert.execute(rusqlite::params![id, m.role, m.timestamp, m.text])?;
        let body = plan::tokenize(&m.text);
        let (user, assistant) = if m.role == "user" {
            (body.as_str(), "")
        } else {
            ("", body.as_str())
        };
        tokens.execute(rusqlite::params![
            db.last_insert_rowid(),
            user,
            assistant,
            plan::pieces(&m.text, 4000).join(" ")
        ])?;
        if count < 8 {
            digest = format!(
                "{:x}",
                Sha256::new()
                    .chain_update(digest)
                    .chain_update([0])
                    .chain_update(m.role)
                    .chain_update([0])
                    .chain_update(m.text)
                    .finalize()
            );
        }
        count += 1;
    }
    db.execute("UPDATE files SET session=?,title=?,cwd=?,branch=?,updated=?,resume=?,count=?,digest=? WHERE id=?",
        rusqlite::params![s.id,s.title,s.cwd,s.branch,s.updated,s.resume,count,
            (2..8).contains(&count).then_some(digest),id])?;
    Ok(())
}

pub(super) fn status(
    db: &Connection,
    history: Option<i64>,
    cutoff: i64,
    running: bool,
) -> Result<V> {
    let mut value = idle(true, history);
    let (generation, reconciled, completed, due, degraded): (
        i64,
        Option<i64>,
        Option<i64>,
        i64,
        String,
    ) = db.query_row(
        "SELECT generation,reconciled,completed,due,degraded FROM state",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let roots: Vec<V> = serde_json::from_str(&degraded)?;
    let (indexed,failed,messages):(i64,i64,i64)=db.query_row(
        "SELECT count(session),coalesce(sum(failed),0),coalesce(sum(count),0) FROM files WHERE modified>=?",
        [cutoff],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    let mut sessions = json!({});
    let mut counts=db.prepare("SELECT agent,count(DISTINCT session) FROM files WHERE modified>=? AND session IS NOT NULL GROUP BY agent")?;
    let mut rows = counts.query([cutoff])?;
    while let Some(row) = rows.next()? {
        sessions[row.get::<_, String>(0)?] = json!(row.get::<_, i64>(1)?);
    }
    value["phase"] = json!(if running || due > 0 || completed.is_none() {
        "indexing"
    } else if failed > 0 || !roots.is_empty() {
        "degraded"
    } else {
        "current"
    });
    value["filesIndexed"] = json!(indexed);
    value["filesDue"] = json!(due);
    value["filesFailed"] = json!(failed);
    value["messagesIndexed"] = json!(messages);
    value["sessionsByAgent"] = sessions;
    value["generation"] = json!(generation);
    value["lastReconcileAt"] = json!(reconciled);
    value["lastSweepCompletedAt"] = json!(completed);
    value["degradedRoots"] = json!(roots);
    Ok(value)
}
