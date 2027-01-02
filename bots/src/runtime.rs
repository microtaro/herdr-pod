use super::*;
use std::fs::File;
use std::sync::{Mutex, Condvar, atomic::{AtomicBool, Ordering}};

pub(super) struct GroupWrites {
    path: PathBuf,
    database: (u64, u64),
    stopping: AtomicBool,
    waiting: Mutex<usize>,
    shutdown: Condvar,
}

impl GroupWrites {
    pub(super) fn new(db: &Store) -> Result<Self> {
        let path = db.root.join("bots.sqlite");
        let database = db.database.context("保存先を確認できません")?;
        ensure!(platform::file_identity(&path)? == database, "保存先が変更されました");
        Ok(Self {
            database, path, stopping: AtomicBool::new(false),
            waiting: Mutex::new(0), shutdown: Condvar::new(),
        })
    }

    pub(super) fn stop(&self) {
        let _guard = self.waiting.lock().unwrap();
        self.stopping.store(true, Ordering::Release);
        self.shutdown.notify_all();
    }

    pub(crate) fn wait_for_recovery(&self,seconds:u64)->bool{
        let guard=self.waiting.lock().unwrap();
        let _result=self.shutdown.wait_timeout_while(guard,Duration::from_secs(seconds),
            |_| !self.stopping.load(Ordering::Acquire)).unwrap();
        self.owns_database()
    }
    pub(super) fn waiting(&self) -> usize {
        *self.waiting.lock().unwrap()
    }

    pub(super) fn matches(&self, database: Option<(u64, u64)>) -> bool {
        database == Some(self.database) && self.owns_database()
    }

    pub(super) fn owns_database(&self) -> bool {
        !self.stopping.load(Ordering::Acquire) && platform::file_identity(&self.path).is_ok_and(|id| id == self.database)
    }

    pub(super) fn retry<T>(&self, db: &Store, write: impl FnMut() -> Result<T>) -> Result<T> {
        // Host workers must be interruptible during shutdown, including while
        // recovery holds a launch lock. Count these waits in the idle lease.
        self.retry_with_timeout(db, Duration::ZERO, (50,30_000), write)
    }

    pub(super) fn begin_turn(&self, db: &Store) -> Result<()> {
        // As in Orca's orchestration-connection, let SQLite arbitrate briefly
        // before backing off. Separate serve processes can wake together after
        // a long write. Only BEGIN waits here, never a provider callback.
        self.retry_with_timeout(db, Duration::from_secs(5), (50,30_000), || {
            Ok(db.conn.execute_batch("BEGIN IMMEDIATE")?)
        })
    }

    fn retry_with_timeout<T>(&self, db: &Store, busy: Duration, delays:(u64,u64), mut write: impl FnMut() -> Result<T>) -> Result<T> {
        ensure!(db.database == Some(self.database), "グループの保存先が変わりました");
        let timeout: i64 = db.conn.pragma_query_value(None, "busy_timeout", |r| r.get(0))?;
        let timeout = Duration::from_millis(u64::try_from(timeout)?);
        db.conn.busy_timeout(busy)?;
        let result = (|| {
            let (mut delay,max_delay) = delays;
            loop {
                ensure!(self.owns_database(), "グループの保存先が閉じられました");
                match write() {
                    Err(error) if error.downcast_ref::<rusqlite::Error>().is_some_and(|err| {
                        use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
                        matches!(err.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked))
                    }) && db.conn.is_autocommit() => {
                        let mut waiting = self.waiting.lock().unwrap();
                        *waiting += 1;
                        let (mut waiting, _) = self.shutdown.wait_timeout_while(
                            waiting, Duration::from_millis(delay),
                            |_| !self.stopping.load(Ordering::Acquire)
                        ).unwrap();
                        *waiting -= 1;
                        delay = (delay * 2).min(max_delay);
                    }
                    result => return result,
                }
            }
        })();
        db.conn.busy_timeout(timeout)?;
        result
    }
}

pub(super) fn group_write<T>(db: &Store, writes: Option<&GroupWrites>, mut write: impl FnMut() -> Result<T>) -> Result<T> {
    if let Some(writes) = writes { writes.retry(db, write) } else { write() }
}

pub(super) fn delivery_transaction<T>(db: &Store, writes: Option<&GroupWrites>, fx: &mut Effects,
    mut write: impl FnMut(&mut Effects) -> Result<T>) -> Result<T> {
    let (value, mut accepted) = group_write(db, writes, || {
        let mut stage = Effects::default();
        let value = db.tx(true, || write(&mut stage))?;
        Ok((value, stage))
    })?;
    fx.wake.append(&mut accepted.wake);
    fx.stop.append(&mut accepted.stop);
    fx.launch.append(&mut accepted.launch);
    Ok(value)
}

#[test]
fn group_write_retries_sqlite_contention_without_repeating_committed_effects() -> Result<()> {
    let root = env::temp_dir().join(format!("herdr-group-write-{}", uid()));
    let result = (|| {
        let db = Store::open(&root)?;
        let blocker = Store::open(&root)?;
        let writes = GroupWrites::new(&db)?;
        blocker.conn.execute_batch("BEGIN IMMEDIATE")?;
        let mut attempts = 0;
        let start = std::time::Instant::now();
        writes.retry(&db, || {
            attempts += 1;
            if attempts == 2 { blocker.conn.execute_batch("COMMIT")?; }
            db.tx(true, || Ok(()))
        })?;
        assert_eq!(attempts, 2);
        assert!(start.elapsed() >= Duration::from_millis(50));
        assert_eq!(db.conn.pragma_query_value(None, "busy_timeout", |r| r.get::<_, i64>(0))?, 8000);

        let mut effects = Effects::default();
        let mut writes_run = 0;
        delivery_transaction(&db, Some(&writes), &mut effects, |pending| {
            writes_run += 1;
            pending.wake.push("turn".to_owned());
            db.exec("INSERT INTO settings(name,value) VALUES('group.test','done')", [])?;
            if writes_run == 1 {
                return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY), None).into());
            }
            Ok(())
        })?;
        assert_eq!(effects.wake, ["turn"]);
        assert_eq!(writes_run, 2);
        assert!(db.has("SELECT 1 FROM settings WHERE name='group.test'", [])?);

        // A late BUSY returned by a callback must roll back the write without
        // re-entering code that can consume an already accepted response.
        let mut callbacks = 0;
        let late = db.delivery_tx(Some(&writes), || -> Result<()> {
            callbacks += 1;
            assert_eq!(db.conn.pragma_query_value(None, "busy_timeout", |r| r.get::<_, i64>(0))?, 8000);
            db.exec("INSERT INTO settings(name,value) VALUES('group.late','one')", [])?;
            Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY), None
            ).into())
        });
        assert!(late.is_err());
        assert_eq!(callbacks, 1);
        assert!(db.conn.is_autocommit());
        assert!(!db.has("SELECT 1 FROM settings WHERE name='group.late'", [])?);

        writes.stop();
        assert!(writes.retry(&db, || -> Result<()> { panic!("must stop before writing") }).is_err());
        Ok(())
    })();
    fs::remove_dir_all(root)?;
    result
}

pub fn hc(args: &[&str]) -> Result<V> {
    let out = Command::new("hc")
        .args(args)
        .arg("--json")
        .output()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => anyhow!("hc がありません"),
            _ => anyhow!("hc を起動できませんでした　{error}"),
        })?;
    if !out.status.success() {
        let error = String::from_utf8_lossy(&out.stderr);
        if let Ok(r) = serde_json::from_str::<V>(&error)
            && matches!(r["error"].s("kind"), "not_found" | "finished")
        {
            return Ok(V::Null);
        }
        bail!("hc {} {}", args[0], cut(&error, 500))
    }
    if out.stdout.is_empty() {
        return Ok(json!({}));
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}
pub fn doctor(db: &Store) -> Result<V> {
    let info = hc(&["server", "status"])?;
    let mut paths = json!({});
    for command in ["hc", "git"]
        .into_iter()
        .chain(agents::ALL.iter().map(|a| agents::launch(a).0))
    {
        paths[command] = json!(platform::program(command));
    }
    Ok(
        json!({"paths":paths,"version":info["version"],"pid":info["pid"],"root":db.root,"runtime":"Rust"}),
    )
}
pub(super) fn owned_terminal(c: &V) -> Result<Option<V>> {
    if c.s("address").is_empty() || c.s("token").is_empty() {
        return Ok(None);
    }
    let term = hc(&["get", c.s("address")])?;
    if term.is_null() {return Ok(None);}
    let ours=term["labels"]["bots_chat"]==c["id"] && term["labels"]["bots_run"]==c["token"];
    if matches!(c.s("kind"),"home"|"chat") {
        ensure!(ours && matches!(term.s("state"),"live"|"finished"),
            "agent_session_ownership_unknown: 端末の世代を確認できません");
    }
    Ok(ours.then_some(term))
}
pub(super) fn live_terminal(c: &V) -> Result<Option<V>> {
    Ok(owned_terminal(c)?.filter(|t| t["state"] == "live"))
}
pub fn terminal(c: &V) -> Result<bool> {
    Ok(live_terminal(c)?.is_some())
}

// Cargo atomically replaces the executable. An idle server can persist in hc
// across this change. Re-enter the same command only at a turn boundary.
#[cfg(unix)]
fn replaced(pid: u32) -> Option<PathBuf> {
    let link = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let path = PathBuf::from(link.to_str()?.strip_suffix(" (deleted)")?);
    (path.is_file() && !path.is_symlink() && path == executable().ok()?).then_some(path)
}
// Windows holds the executable open until the terminal exits.
#[cfg(windows)]
pub fn reload_if_replaced(_: impl FnOnce()) -> Result<()> {
    Ok(())
}
#[cfg(unix)]
pub fn reload_if_replaced(close: impl FnOnce()) -> Result<()> {
    use std::os::unix::process::CommandExt;
    if let Some(path) = replaced(std::process::id()) {
        close();
        let e = Command::new(path).args(env::args_os().skip(1)).exec();
        return Err(e).context("更新した実行ファイルを開けませんでした");
    }
    Ok(())
}
pub fn lock(db: &Store, k: &str) -> Result<File> {
    lock_path(&db.root, k)
}
pub fn lock_path(root: &Path, k: &str) -> Result<File> {
    let f = launch_file(root, k)?;
    f.lock().context("起動用ファイルをロックできませんでした")?;
    Ok(f)
}
pub(crate) fn launch_file(root: &Path, k: &str) -> Result<File> {
    let f = fs::OpenOptions::new()
        .create(true)
        // Windows byte-range locks require read or write access, not append-only.
        .read(true)
        .write(true)
        .truncate(false)
        .open(root.join(format!("launch-{k}.lock")))?;
    Ok(f)
}

// The caller holds the writer transaction. Never wait on an in-flight launch
// that may itself need the writer lock. Verify the exact lease, not an address.
pub(super) fn stop_before_close(db: &Store, c: &V) -> Result<()> {
    confirm_close(db,c,false)
}

pub(super) fn close_worker(db:&Store,c:&V)->Result<()>{
    ensure!(c["kind"]=="worker" && !dock::closing::pending(db,c.s("id"))?,"停止または解放を再確認してください");
    let d=db.one("SELECT * FROM dispatches WHERE worker=? ORDER BY id DESC LIMIT 1",[c.s("id")])?;
    ensure!(!dock::user_kept(&d) && d["parent"]==c["parent"] && d["item"]==c["item"],
        "担当の保持と委任元を確認してください");
    confirm_close(db,c,true)
}

fn confirm_close(db:&Store,c:&V,worker:bool)->Result<()>{
    let id = c.s("id");
    let lock = launch_file(&db.root, id)?;
    lock.try_lock().map_err(|_| anyhow!("端末の起動中です。しばらくしてからやり直してください"))?;
    let guard = || -> Result<()> {
        let row = db.chat(id)?;
        ensure!(["token","pid","address","stopped"].iter().all(|k| row[*k] == c[*k])
            && (worker || !db.has("SELECT 1 FROM messages WHERE chat=?1 AND delivery='running'
                UNION ALL SELECT 1 FROM continuations WHERE chat=?1
                UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'", [id])?),
            "処理中または再開待ちの会話です");
        Ok(())
    };
    guard()?;
    if c["token"].is_null() && c["pid"].is_null() && c["address"].is_null() {
        return Ok(());
    }
    ensure!(!c.s("token").is_empty() && !c.s("address").is_empty(), "端末の停止を確認できません");
    let term = hc(&["get", c.s("address")])?;
    if !term.is_null() {
        ensure!(term["labels"]["bots_chat"] == c["id"] && term["labels"]["bots_run"] == c["token"],
            "端末の所有者または起動世代が変わりました");
        match term.s("state") {
            "live" => {
                hc(&["kill", c.s("address")])?;
                let after=hc(&["get",c.s("address")])?;
                ensure!(after.is_null() || (after["state"]=="finished" && after["labels"]["bots_chat"]==c["id"]
                    && after["labels"]["bots_run"]==c["token"]), "端末の停止を確認できません");
            }
            "finished" => (),
            _ => bail!("端末の停止を確認できません"),
        }
    }
    guard()
}
pub(super) fn interrupted(
    db: &Store,
    chat: &V,
    terminal: Option<&V>,
    fx: &mut Effects,
) -> Result<usize> {
    let id = chat.s("id");
    if db.chat(id)?["token"]!=chat["token"] || chat["kind"]=="worker" && dock::closing::pending(db,id)? {
        // A lost kill reply is reconciled by the stop request, not an exit.
        return Ok(0);
    }
    let exited = chat["kind"] == "worker" && terminal.is_some_and(|t| t["state"] == "finished");
    let cause = match terminal.map(|t| t.s("reason")) {
        Some("killed") => "killed",
        Some("exited") => "exited",
        Some("signaled") => "signaled",
        _ => "unknown",
    };
    let detail = match cause {
        "killed" => {
            "端末の終了を検知しました（hc による強制終了、操作した人は不明）。再送前に作業結果を確認してください"
        }
        "exited" => "端末の終了を検知しました（プロセス終了）。再送前に作業結果を確認してください",
        _ => "端末の終了を検知しました。再送前に作業結果を確認してください",
    };
    let jobs = db.rows(
        "SELECT * FROM messages WHERE chat=?1 AND (delivery='running' OR
           (?2 AND delivery='queued' AND purpose='worker' AND EXISTS(
             SELECT 1 FROM dispatches WHERE worker=?1 AND state='running' AND ready IS NULL)))",
        params![id, exited],
    )?;
    for msg in &jobs {
        restart::ownership::capture(db,chat,msg)?;
        turns::fail_delivery(db, chat, msg, msg.s("delivery"), detail, fx)?;
    }
    if matches!(chat.s("kind"),"home"|"chat") && chat["token"].is_string() {
        // A steer request may have left the socket just before the terminal
        // disappeared. A missing reply does not justify running it again.
        let unknown=db.exec("UPDATE messages SET delivery='failed',steer=0,finished=?,
            error='受領を確認できません。実行結果を確認してください。'
            WHERE chat=? AND role='owner' AND delivery='queued' AND steer=2",params![now(),id])?;
        if !jobs.is_empty() || unknown>0 {queue::pause(db,chat,"lost")?;}
        // A lost request of the owner has its own offer. Mail or an automation
        // does not stand for the work that the owner's turn left open.
        if !jobs.iter().any(|m| matches!(m.s("role"),"owner"|"woken")) {
            restart::ownership::capture_background(db,chat)?;
        }
    }
    if chat["kind"]=="worker" && jobs.is_empty() {
        // Nothing is left that could still wake it. Tell the parent now.
        workers::rest::hurry(db,id,fx)?;
    }
    if !jobs.is_empty() && exited {
        workers::process_failed(db, chat, cause)?;
    }
    db.exec(
        "UPDATE chats SET pid=NULL,token=NULL,address=NULL WHERE id=? AND token IS ?",
        params![id, chat["token"]],
    )?;
    Ok(jobs.len())
}
// Read pause and readiness from the same snapshot. A pause cancels the
// wake itself, so a subsequent Resume cannot turn it into a delivery failure.
pub(super) fn wake_ready(db: &Store, chat: &V) -> Result<bool> {
    if matches!(chat.s("kind"), "home" | "chat" | "group") && db.bot(chat.s("bot"))?.yes("paused") {
        return Ok(false);
    }
    db.ready(chat)?;
    Ok(true)
}

fn wake(db: &Store, id: &str, fx: &mut Effects, queued_only: bool, writes: Option<&GroupWrites>, resume: Option<&V>, startup:Option<&V>, generation: &mut Option<V>) -> Result<()> {
    ensure!(writes.is_none_or(GroupWrites::owns_database), "グループの保存先が閉じられました");
    let c = db.chat(id)?;
    let group = (writes.is_none() && c["kind"] == "group")
        .then(|| GroupWrites::new(db)).transpose()?;
    let writes = writes.or(group.as_ref());
    let check = || -> Result<()> {
        ensure!(writes.is_none_or(GroupWrites::owns_database), "グループの保存先が閉じられました");
        Ok(())
    };
    let current_request=||->Result<()>{
        check()?;
        if let Some(p)=resume {rooms::resume_target(db,p)?;}
        Ok(())
    };
    let notify = |token: &str| -> Result<bool> {
        current_request()?;
        Ok(wakeup::notify(token))
    };
    let _lock = lock(db, c.s("id"))?;
    current_request()?;
    // A stop, a different wake or a closed group can overtake a queued delivery.
    if queued_only
        && !db.has(
            "SELECT 1 FROM messages WHERE chat=? AND delivery='queued'",
            [id],
        )?
    {
        return Ok(());
    }
    let c = db.chat(id)?;
    let can_wake=|row:&V|->Result<bool>{
        if let Some(check)=startup {
            if check["token"]!=row["token"] || check["address"]!=row["address"] {return Ok(false)}
            return restart::wake_mail(db,id,check.yes("unknown"));
        }
        Ok(true)
    };
    if !can_wake(&c)? || rooms::home_recovery::waiting(db, &c)? || workers::launch_unknown(db,id)? { return Ok(()); }
    *generation = Some(c["token"].clone());
    if !db.tx(false, || wake_ready(db, &c))? { return Ok(()); }
    // The existing listener is bound to this exact hc generation, not a
    // reusable terminal address. Only signal, never send command text here.
    if queued_only
        && !c.s("token").is_empty()
        && !c.s("address").is_empty()
        && notify(c.s("token"))?
    {
        return Ok(());
    }
    let observed = owned_terminal(&c)?;
    if let Some(t) = observed.as_ref().filter(|t| t["state"] == "live") {
        // Older releases lack the turn-boundary reload. Fence only the
        // verified idle generation. A running job always retains its lease.
        #[cfg(windows)]
        let legacy = false;
        #[cfg(windows)]
        let _ = t;
        #[cfg(unix)]
        let legacy=t["labels"]["bots_reload"]!="1"
            && u32::try_from(t.n("pid")).ok().and_then(replaced).is_some()
            && group_write(db, writes, || db.exec("UPDATE chats SET token=NULL,address=NULL,pid=NULL WHERE id=?1 AND token=?2 AND NOT EXISTS(SELECT 1 FROM messages WHERE chat=?1 AND delivery='running')",params![id,c["token"]]))?==1;
        // A second post can arrive while hc has allocated a terminal but
        // the listener has not bound its wake socket yet.
        if !legacy && t["labels"]["bots_reload"] == "1" {
            if notify(c.s("token"))? {
                return Ok(());
            }
            for _ in 0..10 {
                std::thread::sleep(std::time::Duration::from_millis(15));
                if notify(c.s("token"))?
                    || (queued_only
                        && !db.has(
                            "SELECT 1 FROM messages WHERE chat=? AND delivery='queued'",
                            [id],
                        )?)
                {
                    return Ok(());
                }
            }
        }
        if !notify(c.s("token"))? {
            current_request()?;
            let sent = hc(&["send", c.s("address"), "bots-wake"]);
            if !legacy {
                ensure!(!sent?.is_null(), "端末が終了しました");
            }
        }
        if !legacy {
            return Ok(());
        }
    }
    let c = db.chat(id)?;
    let token = uid();
    let mut cmd = Command::new("hc");
    cmd.args([
        "run",
        "--bg",
        "--json",
        "--cwd",
        c.s("cwd"),
        "--label",
        &format!("bots_chat={id}"),
        "--label",
        "bots_reload=1",
        "--label",
        &format!("bots_run={token}"),
        "--label",
        &format!("bots_id={}", c.s("bot")),
    ]);
    if let Some(id) = c["parent"].as_str() {
        let mut parent = db.chat(id)?;
        if !terminal(&parent)? {
            wake(db, id, fx, false, writes,None,None,&mut None)?;
            parent = db.chat(id)?;
            ensure!(terminal(&parent)?, "親の端末を開けません");
        }
        cmd.args([
            "--parent",
            parent.s("address"),
            "--no-notify",
            "--outlive-parent",
        ]);
    } else {
        cmd.arg("--no-parent");
    }
    cmd.arg("--")
        .arg(executable()?)
        .arg("serve")
        .arg(&db.root)
        .args([id, &token]);
    restart::ownership::resolve(db,&c)?;
    let reserved = delivery_transaction(db, writes, fx, |attempt| {
        current_request()?;
        let current = db.chat(id)?;
        if !can_wake(&current)? || rooms::home_recovery::waiting(db, &current)?
            || (queued_only && !db.has(
                "SELECT 1 FROM messages WHERE chat=? AND delivery='queued'", [id],
            )?)
        {
            return Ok(false);
        }
        if current["token"] != c["token"] || !wake_ready(db, &current)? {
            return Ok(false);
        }
        interrupted(db, &c, observed.as_ref(), attempt)?;
        if resume.is_some() && current_request().is_err(){return Ok(false);}
        db.exec("UPDATE chats SET token=? WHERE id=?", params![token, id])?;
        if current["kind"]=="worker" {
            // The host can be lost after spawn and before the address is saved.
            db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.answerAllocated',1)
                WHERE worker=? AND ended IS NULL AND ready IS NULL
                  AND json_extract(start_facts,'$.answerQuestion') IS NOT NULL",[id])?;
        }
        db.exec("UPDATE restart_attempts SET writer=?1 WHERE chat=?2 AND writer IS NULL AND submitted IS NULL
            AND EXISTS(SELECT 1 FROM restart_offers o WHERE o.chat=?2 AND o.reserved=restart_attempts.reservation)",params![token,id])?;
        check()?;
        Ok(true)
    })?;
    if !reserved { return Ok(()); }
    *generation = Some(json!(token));
    current_request()?;
    let opening=if c["kind"]=="home"{
        db.rows("SELECT message FROM current_looks WHERE chat=? AND delivery='queued' AND sent IS NULL",[id])?
            .pop().map(|r|r.n("message"))
    }else{None};
    let output = match cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child.wait_with_output(),
        Err(e) => {
            if let Some(mid)=opening{
                delivery_transaction(db,writes,fx,|attempt| look::launch_failed(db,id,&token,mid,&e.to_string(),attempt))?;
            }
            if let Some(check)=startup {
                wake_failed(db,id,&e.to_string(),writes,fx,&json!(token),Some(check))?;
            }
            // OS launch failed. A transport error after hc was started is
            // ambiguous and must not automatically repeat the task.
            if c["kind"] == "worker" {
                delivery_transaction(db, writes, fx, |attempt| {
                    if db.chat(id)?["token"]==token && !dock::closing::pending(db,id)? {
                        for m in db.rows("SELECT * FROM messages WHERE chat=? AND delivery='queued' AND purpose='worker'", [id])? {
                            turns::fail_delivery(db,&c,&m,"queued",&e.to_string(),attempt)?;
                            workers::process_failed(db,&c,"start_failed")?;
                        }
                    }
                    Ok(())
                })?;
            }
            return Err(e.into());
        }
    };
    let address = (|| -> Result<String> {
        let output=output?;
        ensure!(output.status.success(),"{}",cut(&String::from_utf8_lossy(&output.stderr),500));
        let response:V=serde_json::from_slice(&output.stdout)?;
        Ok(response.field("address",100)?.to_owned())
    })();
    let address = match address {
        Ok(address) => address,
        Err(e) => {
            if let Some(mid)=opening{
                delivery_transaction(db,writes,fx,|attempt| look::launch_failed(db,id,&token,mid,&e.to_string(),attempt))?;
            }
            if c["kind"]=="worker" {
                delivery_transaction(db,writes,fx,|_| workers::uncertain_launch(db,id,&token))?;
            }
            return Err(e);
        }
    };
    delivery_transaction(db, writes, fx, |_| {
        if db.exec("UPDATE chats SET address=? WHERE id=? AND token=?",params![address,id,token])?==1 && c["kind"]=="worker" {
            db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.terminal',?)
                WHERE worker=? AND start_facts IS NOT NULL AND json_extract(start_facts,'$.terminal') IS NULL
                AND id=(SELECT max(id) FROM dispatches WHERE worker=? AND start_facts IS NOT NULL)",
                params![address,id,id])?;
        }
        Ok(())
    })?;
    check()?;
    db.signal_room(c["room"].as_str())
}
fn stop_owned(db: &Store, c: &V, writes: Option<&GroupWrites>) -> Result<()> {
    let _lock = lock(db, c.s("id"))?;
    ensure!(writes.is_none_or(GroupWrites::owns_database), "保存先が閉じられました");
    if terminal(c)? {
        ensure!(writes.is_none_or(GroupWrites::owns_database), "保存先が閉じられました");
        hc(&["kill", c.s("address")])?;
        if c["kind"] == "worker" {
            // The address may have been reassigned. Never kill a second process.
            ensure!(live_terminal(c)?.is_none(), "stop_unknown: Worker の終了を確認できません");
        } else if matches!(c.s("kind"), "chat"|"home"|"group") {
            ensure!(live_terminal(c)?.is_none(), "cancelUnconfirmed: 端末の終了を確認できません");
        }
    }
    Ok(())
}
pub(crate) fn restart_wake(db:&Store,id:&str,writes:&GroupWrites)->Result<()> {
    wake(db,id,&mut Effects::default(),true,Some(writes),None,None,&mut None)
}
pub(crate) fn resume_room(db:&Store, p:&V, fx:&mut Effects)->Result<()> {
    wake(db,p.s("chat"),fx,false,None,Some(p),None,&mut None)
}

pub(crate) fn stop_room(fx:&mut Effects, result:&mut V,mut cancel:impl FnMut(&V)->Result<()>)->Vec<String>{
    let mut errors=vec![];
    for seat in fx.stop.drain(..){
        if let Err(error)=cancel(&seat){
            let reason=format!("{} の停止を確認できません。{error:#}",seat.s("id"));
            if let Some(receipt)=result["results"].as_array_mut().and_then(|rows|
                rows.iter_mut().find(|row|row["sessionId"]==seat["id"])){
                receipt["ok"]=json!(false);
                receipt["stopped"]=json!(false);
                receipt["error"]=json!(&reason);
            }
            errors.push(reason);
        }
    }
    errors
}
pub(crate) fn flush_stop(db:&Store,mut fx:Effects,result:&mut V)->Vec<String>{
    let writes=GroupWrites::new(db);
    let mut errors=stop_room(&mut fx,result,|c|{
        let guard=writes.as_ref().map_err(|e|anyhow!("{e:#}"))?;
        stop_owned(db,c,Some(guard))
    });
    errors.extend(flush(db,fx));
    errors
}

pub fn flush(db: &Store, fx: Effects) -> Vec<String> {
    flush_inner(db, fx, false, None)
}

// A turn runs inside hc, outside the desktop listener. Do not serialize
// independent mentions behind a slow launch or wake a canceled reservation.
pub fn flush_room(db: &Store, fx: Effects) -> Vec<String> {
    if fx.wake.is_empty() { return flush_inner(db, fx, true, None); }
    let writes = match GroupWrites::new(db) {
        Ok(writes) => writes,
        Err(error) => return vec![error.to_string()],
    };
    flush_room_owned(db, fx, &writes)
}

fn flush_room_owned(db: &Store, mut fx: Effects, writes: &GroupWrites) -> Vec<String> {
    if !writes.owns_database() { return vec!["保存先が閉じられました".into()]; }
    if fx.wake.len() < 2 || !fx.stop.is_empty() || !fx.launch.is_empty() {
        return flush_inner(db, fx, true, Some(writes));
    }
    let mut unique = std::collections::HashSet::new();
    fx.wake.retain(|id| unique.insert(id.clone()));
    let count = fx.wake.len();
    let jobs = std::sync::Mutex::new(fx.wake.into_iter());
    let errors = std::sync::Mutex::new(Vec::new());
    let run = |store: &Store| loop {
        let Some(id) = jobs.lock().unwrap().next() else {
            break;
        };
        let fx = Effects {
            wake: vec![id],
            ..Default::default()
        };
        let failed = flush_inner(store, fx, true, Some(writes));
        errors.lock().unwrap().extend(failed);
    };
    thread::scope(|scope| {
        let root = &db.root;
        for _ in 1..count {
            let _ = thread::Builder::new().spawn_scoped(scope, || {
                if let Ok(other) = Store::open_owned(root, writes) {
                    run(&other)
                }
            });
        }
        run(db);
    });
    errors.into_inner().unwrap()
}

pub(super) fn deliver_group(db: &Store, id: String, writes: &GroupWrites) {
    let fx = Effects {
        wake: vec![id],
        ..Default::default()
    };
    // flush_inner records failures on the queued messages and signals the UI.
    flush_inner(db, fx, true, Some(writes));
}

// Only a proven failed spawn reaches this path for restored mail. Once
// hc has started, a lost reply is not proof that delivery never began.
pub(super) fn wake_failed(db:&Store,id:&str,error:&str,writes:Option<&GroupWrites>,fx:&mut Effects,generation:&V,startup:Option<&V>)->Result<()> {
    delivery_transaction(db,writes,fx,|attempt|{
        let chat=db.chat(id)?;
        if chat["kind"]=="worker" && dock::closing::pending(db,id)? {return Ok(())}
        // Even a spawn or terminal error can arrive after Pause and Resume.
        // Inspect the generation in the transaction that would fail the queue.
        if chat["token"] != *generation { return Ok(()); }
        if matches!(chat.s("kind"), "home" | "chat" | "group") && db.bot(chat.s("bot"))?.yes("paused") {
            return Ok(());
        }
        if let Some(check)=startup {
            if check.yes("unknown") || chat["address"].is_string() ||
                !matches!(chat.s("kind"),"home"|"chat") || db.ready(&chat).is_err() ||
                !restart::wake_mail(db,id,false)? {return Ok(())}
        } else {
            db.exec("UPDATE messages SET error=? WHERE chat=? AND delivery='queued'",params![error,id])?;
        }
        for msg in db.rows(
            "SELECT * FROM messages WHERE chat=? AND delivery='queued'
            AND (role='peer' OR (operation IS NOT NULL AND EXISTS(
            SELECT 1 FROM chats s WHERE s.id=messages.chat AND s.kind='group')))",[id])? {
            turns::fail_delivery(db,&chat,&msg,"queued",error,attempt)?;
        }
        Ok(())
    })
}
fn flush_inner(db: &Store, fx: Effects, queued_only: bool, writes: Option<&GroupWrites>) -> Vec<String> {
    flush_effects(db, fx, queued_only, writes, None)
}
// A bot's proposed delegation is only an actual start after the launch receipt.
pub(super) fn flush_turn(db: &Store, fx: Effects, launch: &mut V) -> Vec<String> {
    flush_effects(db, fx, false, None, Some(launch))
}
fn flush_effects(db: &Store, fx: Effects, queued_only: bool, writes: Option<&GroupWrites>, mut launch: Option<&mut V>) -> Vec<String> {
    let mut errors = vec![];
    for c in fx.stop {
        if let Err(e) = stop_owned(db, &c, writes) {
            errors.push(e.to_string());
        }
    }
    let mut ids = fx.wake;
    for req in fx.launch {
        if !writes.is_none_or(GroupWrites::owns_database) {
            errors.push("保存先が閉じられました".into());
            return errors;
        }
        match db.call("worker.start", &json!({"request":req,"auto":true})) {
            Ok(v) => {
                if let Some(es) = v["errors"].as_array() {
                    errors.extend(es.iter().map(|e| e.to_string()))
                }
                if let Some(receipt) = launch.as_deref_mut() {
                    *receipt = v;
                }
            }
            Err(e) => {
                let _ = group_write(db, writes, || db.exec("UPDATE requests SET auto=0 WHERE id=?", [req]));
                errors.push(e.to_string())
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut extra = Effects::default();
    while !ids.is_empty() {
        for id in ids.drain(..) {
            if !seen.insert(id.clone()) {
                continue;
            }
            let mut generation = None;
            if let Err(e) = wake(db, &id, &mut extra, queued_only, writes,None,None,&mut generation) {
                let error = e.to_string();
                if let Some(token) = generation
                    && let Err(e) = wake_failed(db,&id,&error,writes,&mut extra,&token,None)
                {
                    errors.push(e.to_string());
                }
                errors.push(error);
            }
        }
        ids.append(&mut extra.wake);
    }
    if !errors.is_empty() && writes.is_none_or(GroupWrites::owns_database) {
        let _ = db.signal();
    }
    errors
}
// A failed message stays failed. Only the coordinator can create a new
// dispatch after a confirmed worker exit.
pub fn recover(db: &Store) -> Result<V> {
    recover_pending(db, pending(db)?)
}
pub fn pending(db: &Store) -> Result<Vec<V>> {
    db.rows(
        "SELECT c.*,(SELECT max(q.id) FROM messages q WHERE q.chat=c.id AND q.delivery='queued') AS queue_through
        FROM chats c JOIN bots b ON b.id=c.bot
        WHERE c.address IS NOT NULL OR (c.closed=0 AND (b.paused=0 OR c.kind='worker') AND b.archived=0 AND EXISTS(
        SELECT 1 FROM messages m WHERE c.id=m.chat AND m.delivery IN ('running','queued')))",
        [],
    )
}
pub fn recover_pending(db: &Store, stalled: Vec<V>) -> Result<V> {
    recover_owned(db, stalled, &GroupWrites::new(db)?)
}
pub(crate) fn retry_groups(db:&Store,writes:&GroupWrites) {
    let mut delay=30;
    while writes.wait_for_recovery(delay) {
        let mut fx=Effects::default();
        let pending=group::record::restore(db,writes,&mut fx).unwrap_or_else(|error|{
            eprintln!("グループの返信を復元できませんでした。{error:#}");
            true
        });
        for warning in flush_room_owned(db,fx,writes) {eprintln!("{warning}");}
        if !pending {break;}
        delay=(delay*2).min(300);
    }
}
pub(super) fn recover_owned(db: &Store, stalled: Vec<V>, writes: &GroupWrites) -> Result<V> {
    recover_generation(db,stalled,writes,now(),restart::begin(db)?)
}
pub(super) fn recover_generation(db:&Store,stalled:Vec<V>,writes:&GroupWrites,started:i64,generation:String)->Result<V>{
    struct Finish<'a>(&'a Store,&'a str);
    impl Drop for Finish<'_> {
        fn drop(&mut self){
            if let Err(error)=restart::abandon(self.0,self.1){eprintln!("起動時の復旧記録を確定できませんでした。{error}");}
        }
    }
    // Only an unfinished generation is changed, including early return and unwind.
    let _finish=Finish(db,&generation);
    let mut recovered=std::collections::HashSet::new();
    let mut fx = Effects::default();
    let mut lost = 0;
    let mut disconnected = 0;
    let mut errors = vec![];
    match rooms::home_recovery::restore_pending(db, || writes.owns_database(), &mut errors, &mut fx) {
        Ok(true) if writes.owns_database() => {
            if let Err(error) = db.signal() {
                errors.push(error.to_string());
            }
        }
        Err(error) => errors.push(error.to_string()),
        _ => (),
    }
    ensure!(writes.owns_database(), "保存先が閉じられました");
    if let Err(e) = db.journal() {
        errors.push(e.to_string());
    }
    delivery_transaction(db,Some(writes),&mut fx,|_|{
        ensure!(writes.owns_database(),"保存先が変更されました");
        files::group_upload::expire(db)?;
        files::chat_upload::expire(db)?;
        if let Err(error) = store::home_permissions::follow_all(db) {
            eprintln!("既定の権限を同期できませんでした。{error}");
        }
        schedule::recover_schedule(db,now())
    })?;
    // hc lookups are independent. Recheck negative results under the launch
    // lock, since the terminal may have appeared during the probe.
    for chunk in stalled.chunks(4) {
      let live=thread::scope(|scope| {
        let tests=chunk.iter().map(|c| {
            (!c.s("address").is_empty() && !c.s("token").is_empty()).then(||
                thread::Builder::new().spawn_scoped(scope,move || terminal(c).unwrap_or(false)).ok()).flatten()
        }).collect::<Vec<_>>();
        tests.into_iter().map(|h|h.is_some_and(|h|h.join().unwrap_or(false))).collect::<Vec<_>>()
      });
      for (c,live) in chunk.iter().zip(live) {
        let id = c.s("id");
        if matches!(c.s("kind"),"chat"|"home") && c.n("queue_through")>0 {
            // Only a transient SQLite lock is retried. Stop and database
            // replacement break this wait before any terminal can be woken.
            if let Err(error)=writes.retry_with_timeout(db,Duration::ZERO,(10_000,300_000),
                || queue::verify_recovery(db,id)) {
                ensure!(writes.owns_database(),"保存先が閉じられました");
                errors.push(format!("復旧できない会話があります。{error:#}"));
                continue;
            }
        }
        let _lock = lock(db, id)?;
        ensure!(writes.owns_database(), "保存先が閉じられました");
        let Some(current) = db.rows("SELECT * FROM chats WHERE id=?", [id])?.pop() else {
            continue;
        };
        if c["token"] != current["token"] || workers::launch_unknown(db,id)? || dock::closing::pending(db,id)? {
            continue;
        }
        if !current.yes("closed") && !rooms::home_recovery::can_resume(db, &current)? {
            continue;
        }
        let same_live=live && c["address"]==current["address"];
        if !same_live {match owned_terminal(&current) {
            Ok(Some(t)) if t["state"] == "live" => (),
            Ok(observed) => {
                if current["address"].is_string() {
                    disconnected += 1;
                }
                if let Err(e)=restart::ownership::resolve(db,&current) {
                    errors.push(e.to_string());
                    continue;
                }
                let count = delivery_transaction(db, Some(writes), &mut fx, |stage| {
                    ensure!(writes.owns_database(), "保存先が閉じられました");
                    let fresh=db.chat(id)?;
                    ensure!(fresh["token"]==current["token"],"再起動中に所有者が変わりました");
                    let count = interrupted(db, &fresh, observed.as_ref(), stage)?;
                    if count==0 && current["token"].is_string() {
                        queue::restart(db,&current,c.n("queue_through"))?;
                    }
                    ensure!(writes.owns_database(), "保存先が閉じられました");
                    Ok(count)
                })?;
                lost+=count;
                if count>0 {recovered.insert(id.to_owned());}
            }
            Err(e) => {
                errors.push(e.to_string());
                continue;
            }
        }}
        if !current.yes("closed")
            && db.ready(&current).is_ok()
            && db.has(
                "SELECT 1 FROM messages WHERE chat=? AND delivery='queued'",
                [id],
            )?
        {
            fx.wake.push(id.into());
        }
    }
    }
    if let Err(error)=restart::automatic(db,writes,started,&generation) {
        errors.push(format!("中断した会話を自動再開できません。{error:#}"));
    }
    let retry_groups=match group::record::restore(db,writes,&mut fx) {
        Ok(pending)=>pending,
        Err(error)=>{
            errors.push(format!("グループの返信を復元できませんでした。{error:#}"));
            true
        }
    };
    delivery_transaction(db, Some(writes), &mut fx, |fx| {
        ensure!(writes.owns_database(), "保存先が閉じられました");
        for row in db.rows(
            "SELECT m.id,m.chat,c.kind,c.room,c.closed,c.bot FROM messages m
             JOIN messages p ON m.reply_to=p.id JOIN chats c ON m.chat=c.id
             WHERE m.delivery='held' AND NOT EXISTS(SELECT 1 FROM messages q
                WHERE q.source=p.source AND q.reply_to=p.reply_to AND q.role='peer' AND q.outcome=''
                  AND q.purpose!='mention' AND q.delivery IN ('running','queued','saved'))",
            [],
        )? {
            if rooms::home_recovery::can_resume(db, &row)? {
                db.exec("UPDATE messages SET delivery='queued' WHERE id=?", [row.n("id")])?;
                fx.wake.push(row.s("chat").into());
            }
        }
        mail::later::recovery::restore(db,None,None,Some(&generation),fx)?;
        workers::rest::due(db,None,now(),fx)?;
        mail::requests::reconcile(db,fx)?;
        ensure!(writes.owns_database(), "保存先が閉じられました");
        Ok(())
    })?;
    // A seat can appear in the startup snapshot, the promotion commit and
    // the held-mail release. It needs just one wake after all three.
    let mut seen = std::collections::HashSet::new();
    let mut wakes = Vec::with_capacity(fx.wake.len());
    let mut startup=std::collections::HashMap::new();
    for id in fx.wake.drain(..) {
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(chat) = db.rows("SELECT * FROM chats WHERE id=? AND kind='group'", [&id])?.pop()
            && (!rooms::home_recovery::can_resume(db, &chat)? || db.ready(&chat).is_err())
        {
            continue;
        }
        let unknown=!errors.is_empty() || recovered.contains(&id);
        if let Some(mut check)=db.rows("SELECT token,address FROM chats WHERE id=? AND kind IN ('home','chat')",[&id])?.pop() {
            if !restart::wake_mail(db,&id,unknown)? {continue;}
            check["unknown"]=json!(unknown);
            startup.insert(id.clone(),check);
        }
        wakes.push(id);
    }
    fx.wake = wakes;
    let count = fx.wake.len();
    // Personal mail must still be eligible under the launch lock. Preserve
    // the generation observed when the startup decision was made.
    let mut normal=vec![];
    for id in fx.wake.drain(..){
        if let Some(check)=startup.get(&id) {
            let mut extra=Effects::default();
            if let Err(e)=wake(db,&id,&mut extra,true,Some(writes),None,Some(check),&mut None){errors.push(e.to_string());}
            normal.extend(extra.wake);
        }else{normal.push(id);}
    }
    fx.wake=normal;
    errors.extend(flush_room_owned(db, fx, writes));
    ensure!(writes.owns_database(), "保存先が閉じられました");
    if let Err(e) = coordinator::ensure_running(db) {
        errors.push(e.to_string());
    }
    if writes.owns_database() && schedule::state(db).is_object()
        && schedule::needed(db)?
        && let Err(e) = schedule::set_timer(db, true)
    {
        errors.push(e.to_string());
    }
    if writes.owns_database() && (count > 0 || lost > 0 || disconnected > 0) {
        db.signal()?;
    }
    let mut result=json!({"woken":count,"interrupted":lost,"disconnected":disconnected,"errors":errors});
    if retry_groups {result["retryGroups"]=json!(true);}
    Ok(result)
}
