//! The terminal supervisor belongs to hc, and may survive a desktop restart.
//! Only adjudicate its provider child when that exact seat has disappeared.
use super::*;

pub(crate) fn host(db: &Store) -> Result<String> {
    let machine = if cfg!(windows) {
        env::var("COMPUTERNAME").unwrap_or_default()
    } else {
        fs::read_to_string("/etc/machine-id")
            .or_else(|_| fs::read_to_string("/proc/sys/kernel/hostname"))
            .unwrap_or_default()
    };
    Ok(store::hash(&format!(
        "{:?}|{}|{}|{:?}",
        env::consts::OS,
        machine,
        servers::identity(db)?,
        db.root
    )))
}

#[cfg(target_os = "linux")]
fn identify(pid: u32) -> io::Result<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let fields = stat.rsplit_once(") ").ok_or(io::ErrorKind::InvalidData)?.1;
    let start = fields
        .split_whitespace()
        .nth(19)
        .ok_or(io::ErrorKind::InvalidData)?;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    Ok(format!("{}:{start}", boot.trim()))
}

#[cfg(not(target_os = "linux"))]
fn identify(_: u32) -> io::Result<String> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn bind_turn(db: &Store, c: &V, m: &V, pid: u32, settings: &V) -> Result<()> {
    let row = db.chat(c.s("id"))?;
    ensure!(
        row["token"] == c["token"] && row.n("pid") == i64::from(pid),
        "プロセスの所有者が変わりました"
    );
    let applied = json!({"agent":settings["agent"],"permission":settings["permission"],"model":settings["model"],"effort":settings["effort"],"serviceTier":settings["serviceTier"]});
    db.exec("INSERT OR REPLACE INTO provider_turns(message,chat,generation,host,pid,started,session,guard,settings)
        VALUES(?,?,?,?,?,?,?,?,?)",params![m["id"],c["id"],c["token"],host(db)?,pid,identify(pid).ok(),row.s("session"),guard(db,&row)?,applied])?;
    Ok(())
}

pub(crate) fn session(db: &Store, c: &V, mid: i64) -> Result<()> {
    let row = db.chat(c.s("id"))?;
    db.exec("UPDATE provider_turns SET session=?,guard=? WHERE message=? AND generation=? AND released IS NULL",
        params![row["session"],guard(db,&row)?,mid,c["token"]])?;
    Ok(())
}

pub(crate) fn accepted(db: &Store, c: &V, mid: i64) -> Result<()> {
    db.exec("UPDATE provider_turns SET accepted=? WHERE message=? AND generation=? AND released IS NULL",params![now(),mid,c["token"]])?;
    db.exec(
        "UPDATE restart_attempts SET admitted=? WHERE message=? AND chat=?",
        params![now(), mid, c["id"]],
    )?;
    // An accepted independent turn supersedes the offer. A failed launch
    // alone must never withdraw it.
    db.exec(
        "DELETE FROM restart_offers WHERE chat=? AND message<>? AND revision=1",
        params![c["id"], mid],
    )?;
    Ok(())
}

fn matches_lease(db: &Store, row: &V) -> Result<bool> {
    db.has("SELECT 1 FROM provider_turns p JOIN chats c ON c.id=p.chat JOIN messages m ON m.id=p.message
        WHERE p.message=? AND p.generation=? AND p.pid=? AND p.started IS ? AND p.host=? AND p.released IS NULL
        AND c.token=p.generation AND c.pid=p.pid AND m.chat=c.id AND (m.delivery='running'
          OR EXISTS(SELECT 1 FROM settings s WHERE s.name='chat.work/'||c.id AND s.value=c.token))",
        params![row["message"],row["generation"],row["pid"],row["started"],row["host"]])
}

#[cfg(target_os = "linux")]
fn stop(db: &Store, row: &V) -> Result<bool> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let pid = u32::try_from(row.n("pid"))?;
    ensure!(
        pid > 1 && pid != std::process::id(),
        "プロセスを確認してください"
    );
    // A PID can be recycled between probing and signalling. A pidfd stays
    // bound to the old process even if the numeric PID is subsequently reused.
    let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if raw < 0 {
        return Ok(io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw as i32) };
    let dead = || {
        let mut status = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        unsafe { libc::poll(&mut status, 1, 0) > 0 && (status.revents & libc::POLLIN) != 0 }
    };
    for (sig, polls) in [(libc::SIGTERM, 24), (libc::SIGKILL, 4)] {
        if dead() {
            return Ok(true);
        }
        ensure!(matches_lease(db, row)?, "プロセスの所有者が変わりました");
        let Ok(current) = identify(pid) else {
            return Ok(dead());
        };
        let Some(start) = row["started"].as_str() else {
            return Ok(false);
        };
        if current != start {
            return Ok(true);
        }
        let sent = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd.as_raw_fd(),
                sig,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
        if sent < 0 {
            return Ok(dead());
        }
        for _ in 0..polls {
            if dead() {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(dead())
}

#[cfg(not(target_os = "linux"))]
fn stop(_: &Store, _: &V) -> Result<bool> {
    // Never signal a saved Windows PID. Loss of the native transport
    // permits releasing this writer, but does not prove its exit.
    Ok(false)
}

pub(crate) fn resolve(db: &Store, c: &V) -> Result<()> {
    if c["token"].is_null() || !matches!(c.s("kind"), "home" | "chat") {
        return Ok(());
    }
    let mut rows = db.rows(
        "SELECT p.* FROM provider_turns p JOIN messages m ON m.id=p.message
        WHERE p.chat=? AND p.released IS NULL AND m.delivery='running'",
        [c.s("id")],
    )?;
    if rows.is_empty()
        && let Some(row) = working(db, c)?
        && matches_lease(db, &row)?
    {
        rows.push(row);
    }
    let Some(row) = rows.first() else {
        return Ok(());
    };
    ensure!(
        rows.len() == 1
            && row["host"] == host(db)?
            && row["generation"] == c["token"]
            && matches_lease(db, row)?,
        "agent_session_ownership_unknown: 前の実行先の所有者を確認できません"
    );
    let exited = stop(db, row)?;
    ensure!(db.exec("UPDATE provider_turns SET released=?1,exited=CASE WHEN ?2 THEN ?1 END
        WHERE message=?3 AND generation=?4 AND released IS NULL AND EXISTS(
        SELECT 1 FROM chats c WHERE c.id=provider_turns.chat AND c.pid=provider_turns.pid AND c.token=?4)",
        params![now(),exited,row["message"],row["generation"]])?==1,"プロセスの所有者が変わりました");
    // The work that it left in the background ended with the same process.
    if let Some(open) = working(db, c)? {
        db.exec("UPDATE provider_turns SET released=?1,exited=CASE WHEN ?2 THEN ?1 END
            WHERE message=?3 AND generation=?4 AND released IS NULL",
            params![now(),exited,open["message"],row["generation"]])?;
    }
    Ok(())
}

/// Work left in the background outlives the turn that launched it. Keep that
/// fact with the exact terminal generation, because only the process knows it.
pub(crate) fn note_background(db: &Store, id: &str, token: &str, open: bool) -> Result<()> {
    if open {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value)
            SELECT 'chat.work/'||id,token FROM chats WHERE id=? AND token=? AND kind IN ('home','chat')",
            params![id, token],
        )?;
    } else {
        db.exec(
            "DELETE FROM settings WHERE name='chat.work/'||? AND value=?",
            params![id, token],
        )?;
    }
    Ok(())
}

/// The newest turn of a process whose background work was still open. Mail or
/// an automation that it answered since then does not own that work.
fn working(db: &Store, c: &V) -> Result<Option<V>> {
    Ok(db
        .rows(
            "SELECT p.* FROM provider_turns p JOIN messages m ON m.id=p.message
        WHERE p.chat=?1 AND p.generation=?2 AND p.accepted IS NOT NULL AND m.delivery='sent' AND m.role IN ('owner','woken')
          AND EXISTS(SELECT 1 FROM settings WHERE name='chat.work/'||?1 AND value=?2)
        ORDER BY p.accepted DESC,p.message DESC LIMIT 1",
            params![c["id"], c["token"]],
        )?
        .pop())
}

/// The terminal is gone, and with it work that still owed an answer. Orca
/// anchors the offer on the newest turn: structuredAgentSessionWorkingAtStop.
pub(crate) fn capture_background(db: &Store, c: &V) -> Result<()> {
    let Some(turn) = working(db, c)? else {
        return Ok(());
    };
    db.exec(
        "UPDATE settings SET value='lost/'||value WHERE name='chat.work/'||? AND value=?",
        params![c["id"], c["token"]],
    )?;
    // The settings may have changed since this turn ended. The offer continues
    // the session as it is now, so it is bound to the current ones.
    db.exec(
        "UPDATE provider_turns SET guard=? WHERE message=?",
        params![guard(db, c)?, turn["message"]],
    )?;
    offer(db, c, &db.one("SELECT * FROM messages WHERE id=?", [turn.n("message")])?, true)
}

/// This process closes its own provider to load an updated executable.
pub(crate) fn close_background(db: &Store, id: &str, token: &str) -> Result<()> {
    note_background(db, id, token, true)?;
    let c = db.chat(id)?;
    if c["token"] != token {
        return Ok(());
    }
    if let Some(turn) = working(db, &c)? {
        db.exec(
            "UPDATE provider_turns SET released=?1,exited=?1 WHERE message=?2 AND generation=?3 AND released IS NULL",
            params![now(), turn["message"], token],
        )?;
    }
    capture_background(db, &c)?;
    db.exec("UPDATE chats SET pid=NULL WHERE id=? AND token=?", params![id, token])?;
    Ok(())
}

pub(crate) fn capture(db: &Store, c: &V, m: &V) -> Result<()> {
    offer(db, c, m, false)
}
fn offer(db: &Store, c: &V, m: &V, background: bool) -> Result<()> {
    if !matches!(c.s("kind"), "chat" | "home")
        || !c["room"].is_null()
        || c.s("session").is_empty()
        || !matches!(m.s("role"), "owner" | "woken")
        || m.yes("manual_stop")
        || m.n("id") <= c.n("stopped")
        || m["item"].is_number()
        || !matches!(m.s("purpose"), "" | "retry" | "continuation" | "woken")
        || store::chat_goal::guarded(m)
    {
        return Ok(());
    }
    db.exec("INSERT OR REPLACE INTO restart_offers(chat,message,marker,recorded,uncertain,waiting)
        SELECT p.chat,p.message,?,?,p.exited IS NULL,EXISTS(SELECT 1 FROM approvals a WHERE a.message=p.message AND a.state='open')
        FROM provider_turns p WHERE p.message=? AND p.chat=? AND p.generation=? AND p.accepted IS NOT NULL
        AND p.session=? AND p.guard=? AND p.host=? AND p.released IS NOT NULL AND NOT EXISTS (SELECT 1 FROM restart_offers newer WHERE newer.chat=p.chat AND newer.revision<>1) AND NOT EXISTS
        (SELECT 1 FROM provider_turns other JOIN messages o ON o.id=other.message WHERE other.chat=p.chat AND other.message<>p.message
            AND other.accepted>=p.accepted AND (NOT ? OR o.role IN ('owner','woken')))",
        params![uid(),now(),m["id"],c["id"],c["token"],c["session"],guard(db,c)?,host(db)?,background])?;
    Ok(())
}
