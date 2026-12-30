use super::*;
use std::fs::File;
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
    Ok(
        (term["labels"]["bots_chat"] == c["id"] && term["labels"]["bots_run"] == c["token"])
            .then_some(term),
    )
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
    let f = fs::OpenOptions::new()
        .create(true)
        // Windows byte-range locks require read or write access, not append-only.
        .read(true)
        .write(true)
        .truncate(false)
        .open(root.join(format!("launch-{k}.lock")))?;
    f.lock().context("起動用ファイルをロックできませんでした")?;
    Ok(f)
}
pub(super) fn interrupted(
    db: &Store,
    chat: &V,
    terminal: Option<&V>,
    fx: &mut Effects,
) -> Result<usize> {
    let id = chat.s("id");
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
        turns::fail_delivery(db, chat, msg, msg.s("delivery"), detail, fx)?;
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
fn wake(db: &Store, id: &str, fx: &mut Effects, queued_only: bool) -> Result<()> {
    let c = db.chat(id)?;
    let _lock = lock(db, c.s("id"))?;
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
    db.ready(&c)?;
    // The existing listener is bound to this exact hc generation, not a
    // reusable terminal address. Only signal, never send command text here.
    if queued_only
        && !c.s("token").is_empty()
        && !c.s("address").is_empty()
        && wakeup::notify(c.s("token"))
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
            && db.exec("UPDATE chats SET token=NULL,address=NULL,pid=NULL WHERE id=?1 AND token=?2 AND NOT EXISTS(SELECT 1 FROM messages WHERE chat=?1 AND delivery='running')",params![id,c["token"]])?==1;
        // A second post can arrive while hc has allocated a terminal but
        // the listener has not bound its wake socket yet.
        if !legacy && t["labels"]["bots_reload"] == "1" {
            if wakeup::notify(c.s("token")) {
                return Ok(());
            }
            for _ in 0..10 {
                std::thread::sleep(std::time::Duration::from_millis(15));
                if wakeup::notify(c.s("token"))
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
        if !wakeup::notify(c.s("token")) {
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
            wake(db, id, fx, false)?;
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
    db.tx(true, || {
        ensure!(
            db.chat(id)?["token"] == c["token"],
            "起動中に会話が変更されました"
        );
        db.ready(&db.chat(id)?)?;
        interrupted(db, &c, observed.as_ref(), fx)?;
        db.exec("UPDATE chats SET token=? WHERE id=?", params![token, id])?;
        Ok(())
    })?;
    let output = match cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child.wait_with_output()?,
        Err(e) => {
            // OS launch failed. A transport error after hc was started is
            // ambiguous and must not automatically repeat the task.
            if c["kind"] == "worker" {
                db.tx(true,||{
                    if db.chat(id)?["token"]==token {
                        for m in db.rows("SELECT * FROM messages WHERE chat=? AND delivery='queued' AND purpose='worker'", [id])? {
                            turns::fail_delivery(db,&c,&m,"queued",&e.to_string(),fx)?;
                            workers::process_failed(db,&c,"start_failed")?;
                        }
                    }
                    Ok(())
                })?;
            }
            return Err(e.into());
        }
    };
    ensure!(
        output.status.success(),
        "{}",
        cut(&String::from_utf8_lossy(&output.stderr), 500)
    );
    let response: V = serde_json::from_slice(&output.stdout)?;
    let address = response.field("address", 100)?;
    db.tx(true,||{
        if db.exec("UPDATE chats SET address=? WHERE id=? AND token=?",params![address,id,token])?==1 && c["kind"]=="worker" {
            db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.terminal',?)
                WHERE worker=? AND start_facts IS NOT NULL AND json_extract(start_facts,'$.terminal') IS NULL
                AND id=(SELECT max(id) FROM dispatches WHERE worker=? AND start_facts IS NOT NULL)",
                params![address,id,id])?;
        }
        Ok(())
    })?;
    db.signal_room(c["room"].as_str())
}
pub fn stop(db: &Store, c: &V) -> Result<()> {
    let _lock = lock(db, c.s("id"))?;
    if terminal(c)? {
        hc(&["kill", c.s("address")])?;
    }
    Ok(())
}
pub fn flush(db: &Store, fx: Effects) -> Vec<String> {
    flush_inner(db, fx, false)
}

// A turn runs inside hc, outside the desktop listener. Do not serialize
// independent mentions behind a slow launch or wake a canceled reservation.
pub fn flush_room(db: &Store, mut fx: Effects) -> Vec<String> {
    if fx.wake.len() < 2 || !fx.stop.is_empty() || !fx.launch.is_empty() {
        return flush_inner(db, fx, true);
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
        let failed = flush_inner(store, fx, true);
        errors.lock().unwrap().extend(failed);
    };
    thread::scope(|scope| {
        let root = &db.root;
        for _ in 1..count {
            let _ = thread::Builder::new().spawn_scoped(scope, || {
                if let Ok(other) = Store::open(root) {
                    run(&other)
                }
            });
        }
        run(db);
    });
    errors.into_inner().unwrap()
}

pub fn deliver_group(db: &Store, id: String) {
    let fx = Effects {
        wake: vec![id],
        ..Default::default()
    };
    // flush_inner records failures on the queued messages and signals the UI.
    flush_inner(db, fx, true);
}

fn flush_inner(db: &Store, fx: Effects, queued_only: bool) -> Vec<String> {
    let mut errors = vec![];
    for c in fx.stop {
        if let Err(e) = stop(db, &c) {
            errors.push(e.to_string());
        }
    }
    let mut ids = fx.wake;
    for req in fx.launch {
        match db.call("worker.start", &json!({"request":req,"auto":true})) {
            Ok(v) => {
                if let Some(es) = v["errors"].as_array() {
                    errors.extend(es.iter().map(|e| e.to_string()))
                }
            }
            Err(e) => {
                let _ = db.exec("UPDATE requests SET auto=0 WHERE id=?", [req]);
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
            if let Err(e) = wake(db, &id, &mut extra, queued_only) {
                let error = e.to_string();
                let result = db.tx(true, || {
                    let chat = db.chat(&id)?;
                    db.exec(
                        "UPDATE messages SET error=? WHERE chat=? AND delivery='queued'",
                        params![error, id],
                    )?;
                    // Disconnected peers must not leave another chat waiting forever.
                    for msg in db.rows(
                        "SELECT * FROM messages WHERE chat=? AND role='peer' AND delivery='queued'",
                        [&id],
                    )? {
                        turns::fail_delivery(db, &chat, &msg, "queued", &error, &mut extra)?;
                    }
                    Ok(())
                });
                if let Err(e) = result {
                    errors.push(e.to_string());
                }
                errors.push(error);
            }
        }
        ids.append(&mut extra.wake);
    }
    if !errors.is_empty() {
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
        "SELECT c.* FROM chats c JOIN bots b ON b.id=c.bot
        WHERE c.address IS NOT NULL OR (c.closed=0 AND b.paused=0 AND b.archived=0 AND EXISTS(
        SELECT 1 FROM messages m WHERE c.id=m.chat AND m.delivery IN ('running','queued')))",
        [],
    )
}
pub fn recover_pending(db: &Store, stalled: Vec<V>) -> Result<V> {
    let mut fx = Effects::default();
    let mut lost = 0;
    let mut disconnected = 0;
    let mut errors = vec![];
    if let Err(e) = db.journal() {
        errors.push(e.to_string());
    }
    for c in stalled {
        let id = c.s("id");
        let _lock = lock(db, id)?;
        let Some(current) = db.rows("SELECT * FROM chats WHERE id=?", [id])?.pop() else {
            continue;
        };
        if c["token"] != current["token"] {
            continue;
        }
        match owned_terminal(&current) {
            Ok(Some(t)) if t["state"] == "live" => (),
            Ok(observed) => {
                if current["address"].is_string() {
                    disconnected += 1;
                }
                lost += db.tx(true, || {
                    interrupted(db, &current, observed.as_ref(), &mut fx)
                })?;
            }
            Err(e) => {
                errors.push(e.to_string());
                continue;
            }
        }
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
    db.tx(true, || {
        for row in db.rows(
            "SELECT m.id,m.chat FROM messages m JOIN messages p ON m.reply_to=p.id WHERE m.delivery='held' AND NOT EXISTS(SELECT 1 FROM messages q WHERE q.source=p.source AND q.reply_to=p.reply_to AND q.role='peer' AND q.outcome='' AND q.purpose!='mention' AND q.delivery IN ('running','queued','saved'))",
            [],
        )? {
            db.exec("UPDATE messages SET delivery='queued' WHERE id=?", [row.n("id")])?;
            fx.wake.push(row.s("chat").into());
        }
        workers::rest::due(db,None,now(),&mut fx)?;
        mail::requests::reconcile(db,&mut fx)
    })?;
    let count = fx.wake.len();
    errors.extend(flush_room(db, fx));
    if let Err(e) = coordinator::ensure_running(db) {
        errors.push(e.to_string());
    }
    if schedule::state(db).is_object()
        && schedule::needed(db)?
        && let Err(e) = schedule::set_timer(db, true)
    {
        errors.push(e.to_string());
    }
    if count > 0 || lost > 0 || disconnected > 0 {
        db.signal()?;
    }
    Ok(json!({"woken":count,"interrupted":lost,"disconnected":disconnected,"errors":errors}))
}
