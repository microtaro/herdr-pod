//! Per-host opt-in and lifecycle. A search reader and the optional reconciliation
//! thread share the same lease until both close. Clear/policy changes wait for it.
use super::*;
use rusqlite::OpenFlags;
use std::sync::{Arc, LazyLock, mpsc};

mod index;
mod plan;
mod query;
mod sources;
#[cfg(test)]
mod tests;

const AGENTS: [&str; 3] = ["codex", "claude", "agy"];
const DATABASE: &str = "session-search.sqlite";

pub(crate) fn call(db: &Store, op: &str, p: &V) -> Result<V> {
    request(&db.root.join("ai-vault"), platform::home, op, p)
}

// Cheap negative check for chat title searches. The actual read always
// rechecks the stored consent under the index lease.
pub(crate) fn enabled(db: &Store) -> bool {
    let dir = db.root.join("ai-vault");
    platform::directory_identity(&dir).is_ok()
        && platform::read_regular(&dir.join("search.json"), true)
            .ok()
            .and_then(|file| serde_json::from_reader::<_, V>(file).ok())
            .is_some_and(|s| s["enabled"] == true && days(&s).is_ok())
}

fn unavailable(reason: &str) -> V {
    json!({"kind":"unavailable","reason":reason})
}

fn idle(enabled: bool, days: Option<i64>) -> V {
    json!({"enabled":enabled, "historyDays":days, "supportedAgents":AGENTS,
        "phase":if enabled {"indexing"} else {"idle"}, "filesIndexed":0, "filesDue":0,
        "filesFailed":0, "degradedRoots":[], "lastReconcileAt":null,
        "lastSweepCompletedAt":null, "generation":0})
}

fn days(p: &V) -> Result<Option<i64>> {
    if p["historyDays"].is_null() {
        return Ok(None);
    }
    ensure!(
        (1..=3650).contains(&p.n("historyDays")),
        "invalid_argument: historyDays"
    );
    Ok(Some(p.n("historyDays")))
}

fn request(dir: &Path, home: impl FnOnce() -> Result<PathBuf>, op: &str, p: &V) -> Result<V> {
    with_budget(dir, home, op, p, Duration::from_secs(5))
}

fn with_budget(
    dir: &Path,
    home: impl FnOnce() -> Result<PathBuf>,
    op: &str,
    p: &V,
    budget: Duration,
) -> Result<V> {
    let search = op == "aiVault.searchSessions";
    let set = op == "aiVault.setSearchEnabled";
    let clear = op == "aiVault.clearSearchIndex";
    ensure!(
        set || clear || search || op == "aiVault.searchStatus",
        "invalid_argument"
    );
    if set {
        ensure!(p["enabled"].is_boolean(), "invalid_argument: enabled");
        days(p)?;
    }
    let disabled = |retention| {
        if search {
            unavailable("disabled")
        } else {
            idle(false, retention)
        }
    };
    let settings = dir.join("search.json");
    if !dir.try_exists()? {
        if !set {
            return Ok(disabled(None));
        }
        match platform::private_dir(dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => (),
        }
    }
    platform::directory_identity(dir)?;
    let gate = dir.join("search.lock");
    let writer = dir.join("writer.lock");
    let file = dir.join(DATABASE);
    if set || clear {
        for lock in [&gate, &writer] {
            match platform::private_file(lock, false) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
                _ => (),
            }
        }
    } else if !gate.try_exists()? {
        return Ok(disabled(None));
    }
    let lease = Arc::new(platform::read_regular(&gate, true)?);
    if set || clear {
        lease.lock()?;
    } else {
        lease.lock_shared()?;
    }
    let old: V = if settings.try_exists()? {
        serde_json::from_reader(platform::read_regular(&settings, true)?)?
    } else {
        V::Null
    };
    let mut history = days(&old)?;
    let mut enabled = old["enabled"] == true;
    if set {
        enabled = p["enabled"] == true;
        if p.get("historyDays").is_some() {
            history = days(p)?;
        }
        let tmp = dir.join(uid());
        let mut out = platform::private_file(&tmp, false)?;
        serde_json::to_writer(&out, &json!({"enabled":enabled,"historyDays":history}))?;
        out.flush()?;
        out.sync_all()?;
        drop(out);
        fs::rename(&tmp, &settings)?;
    }
    if clear {
        for suffix in ["-journal", "-wal", "-shm", ""] {
            let path = dir.join(format!("{DATABASE}{suffix}"));
            if path.try_exists()? {
                platform::file_identity(&path)?;
                fs::remove_file(path)?;
            }
        }
    }
    if !enabled {
        return Ok(disabled(history));
    }
    // Never resolve a transcript directory or open the index until consent is recorded.
    let cutoff = history
        .map(|days| now() - days * 86_400_000)
        .unwrap_or(i64::MIN);
    let fresh = p["freshness"] == "wait-until-current";
    let start = Instant::now();
    let wait = if fresh {
        budget
    } else {
        Duration::from_millis(250)
    };
    let writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(writer)
        .ok();
    let mut complete = false;
    let mut running = false;
    let selected = writer.filter(|lock| {
        loop {
            match lock.try_lock() {
                Ok(()) => break true,
                Err(std::fs::TryLockError::WouldBlock) if fresh && start.elapsed() < wait => {
                    thread::sleep(
                        Duration::from_millis(20).min(wait.saturating_sub(start.elapsed())),
                    )
                }
                Err(_) => break false,
            }
        }
    });
    if let Some(lock) = selected
        && let Some(conn) = writable(&file)?
    {
        let host = home()?;
        let hold = lease.clone();
        let (send, recv) = mpsc::channel();
        thread::Builder::new()
            .name("session-search".into())
            .spawn(move || {
                let result = index::reconcile(&conn, &host, cutoff, start + budget);
                drop(conn);
                drop(lock);
                drop(hold);
                let _ = send.send(result);
            })?;
        match recv.recv_timeout(wait.saturating_sub(start.elapsed())) {
            Ok(Err(ref err)) if read_only(err) => (),
            Ok(outcome) => complete = outcome?,
            Err(mpsc::RecvTimeoutError::Timeout) => running = true,
            Err(_) => bail!("会話の索引を更新できませんでした"),
        }
    }
    if !file.try_exists()? {
        return Ok(if search {
            unavailable("not-ready")
        } else {
            idle(true, history)
        });
    }
    let conn = open(&file, false)?;
    let tx = conn.unchecked_transaction()?;
    let result = if search {
        query::page(&tx, p, cutoff, fresh && !complete)?
    } else {
        index::status(&tx, history, cutoff, running)?
    };
    tx.commit()?;
    Ok(result)
}

fn read_only(error: &anyhow::Error) -> bool {
    use rusqlite::ErrorCode::{CannotOpen, PermissionDenied, ReadOnly};
    matches!(
        error
            .downcast_ref::<rusqlite::Error>()
            .and_then(|e| e.sqlite_error_code()),
        Some(ReadOnly | PermissionDenied | CannotOpen)
    )
}

fn writable(file: &Path) -> Result<Option<Connection>> {
    if !file.try_exists()? {
        platform::private_file(file, false)?;
    }
    let conn = match open(file, true) {
        Err(ref err) if read_only(err) => return Ok(None),
        result => result?,
    };
    if conn.is_readonly(rusqlite::MAIN_DB)? {
        return Ok(None);
    }
    match index::init(&conn) {
        Err(ref err) if read_only(err) => Ok(None),
        result => result.map(|_| Some(conn)),
    }
}

fn open(path: &Path, write: bool) -> Result<Connection> {
    platform::file_identity(path)?;
    let mode = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let db = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.busy_timeout(Duration::from_millis(1000))?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY;")?;
    Ok(db)
}

// Parse whole seconds separately. SQLite rounds a fractional second to the
// nearest millisecond, whereas an inclusive lower bound must round upwards.
pub(crate) fn iso_ms(db: &Connection, value: &str) -> Result<i64> {
    static ISO: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"^([0-9]{4}-[0-9]{2}-[0-9]{2}T(?:[01][0-9]|2[0-3]):[0-5][0-9](?::[0-5][0-9])?)(?:\.([0-9]+))?(Z|[+-][0-9]{2}:?[0-5][0-9])$").unwrap()
    });
    let c = ISO
        .captures(value)
        .context("invalid_argument: ISO timestamp")?;
    let mut zone = c[3].to_string();
    if zone.len() == 5 {
        zone.insert(3, ':');
    }
    let timestamp = format!("{}{}", &c[1], zone);
    let seconds: Option<i64> = db
        .prepare_cached(
            "SELECT CASE WHEN date(substr(?1,1,10),'+0 days')=substr(?1,1,10) THEN unixepoch(?1) END",
        )?
        .query_row([timestamp], |r| r.get(0))?;
    let fraction = c.get(2).map_or("", |m| m.as_str());
    let mut ms = 0;
    for (i, b) in fraction.bytes().take(3).enumerate() {
        ms += i64::from(b - b'0') * [100, 10, 1][i];
    }
    if fraction.bytes().skip(3).any(|b| b != b'0') {
        ms += 1;
    }
    Ok(seconds.context("invalid_argument: ISO timestamp")? * 1000 + ms)
}
