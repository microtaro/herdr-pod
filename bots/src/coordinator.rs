//! Run registered tasks on distinct hc terminals. A run never takes over a user's shell.
//! Keep this loop separate from the owner's optional calendar and stop it with the run.
use super::*;
mod exits;

fn active(db: &Store) -> Result<Option<V>> {
    if !db.features()?.bots {
        return Ok(None);
    }
    Ok(db
        .rows("SELECT * FROM scheduled_plans ORDER BY id LIMIT 1", [])?
        .pop())
}

pub fn ensure_running(db: &Store) -> Result<()> {
    let _lock = runtime::lock(db, "coordinator")?;
    if active(db)?.is_none() {
        return Ok(());
    }
    let path = db.root.join("coordinator");
    if let Ok(s) = fs::read_to_string(&path)
        && let Some((key, addr)) = s.split_once(' ')
    {
        let t = runtime::hc(&["get", addr])?;
        if t["state"] == "live" && t["labels"]["bots_coordinator"] == key {
            return Ok(());
        }
    }
    let key = uid();
    let root = db.root.to_str().context("保存先を確認してください")?;
    let exe = executable()?;
    let address = runtime::hc(&[
        "run",
        "--bg",
        "--no-parent",
        "--cwd",
        root,
        "--label",
        &format!("bots_coordinator={key}"),
        "--",
        exe.to_str().unwrap(),
        "coordinate",
        root,
        &key,
    ])?;
    atomic(&path, &format!("{key} {}", address.field("address", 100)?))
}

struct Drift {
    base: String,
    behind: i64,
    recent: String,
}
fn drift(dir: &str) -> Option<Drift> {
    let root = Path::new(dir);
    if !root.join(".git").exists() {
        return None;
    }
    // Use only locally available remote-tracking refs. No network access.
    let git = |args: &[&str]| workers::git(root, args).ok();
    // One local Git invocation even in an untracked repository on Windows.
    let refs = git(&[
        "for-each-ref",
        "--format=%(refname)%09%(HEAD)%09%(symref:short)%09%(upstream:short)%09.",
        "refs/remotes/origin/HEAD",
        "refs/heads",
    ])?;
    let mut base = None;
    for line in refs.lines() {
        let mut fields = line.split('\t');
        let (name, head, target, upstream) = (
            fields.next()?,
            fields.next()?,
            fields.next()?,
            fields.next()?,
        );
        if name == "refs/remotes/origin/HEAD" && !target.is_empty() {
            base = Some(target);
            break;
        }
        if head == "*" && !upstream.is_empty() {
            base = Some(upstream);
        }
    }
    let base = base?.to_owned();
    if base.starts_with('-') || !base.contains('/') {
        return None;
    }
    let range = format!("HEAD..{base}");
    let behind = git(&["rev-list", "--count", &range])?.parse().ok()?;
    if behind <= 0 {
        return None;
    }
    let recent = git(&["log", "-5", "--format=%s", &range]).unwrap_or_default();
    Some(Drift {
        base,
        behind,
        recent,
    })
}
fn allow_stale(line: &str) -> bool {
    let trim = |c| matches!(c, ' ' | '\t');
    line.trim_matches(trim)
        .split_once(':')
        .is_some_and(|(key, value)| {
            key.eq_ignore_ascii_case("allow-stale-base")
                && value.trim_start_matches(trim).eq_ignore_ascii_case("true")
        })
}

fn settle(db: &Store, run: i64, fx: &mut Effects) -> Result<()> {
    // Only the outermost worker's final answer can complete a task. A prompt, a
    // partial response, a nested handoff or a pending owner decision cannot.
    for row in db.rows("SELECT i.id,d.state,d.summary,d.failure_count,d.process_failed FROM items i JOIN dispatches d ON d.id=(
        SELECT max(id) FROM dispatches WHERE item=i.id AND parent=i.chat AND worker IS NOT NULL)
        WHERE i.run=?1 AND i.state='working' AND d.state IN ('reported','failed','stopped','abandoned')
        AND NOT EXISTS (SELECT 1 FROM gates WHERE run=?1 AND answer IS NULL AND (task IS NULL OR task=i.id))
        AND NOT EXISTS (SELECT 1 FROM questions WHERE item=i.id AND answer IS NULL AND canceled=0)
        AND NOT EXISTS (SELECT 1 FROM requests WHERE item=i.id AND state='open')
        AND NOT EXISTS (SELECT 1 FROM links WHERE item=i.id AND state='open')
        AND NOT EXISTS (SELECT 1 FROM messages m JOIN chats c ON m.chat=c.id WHERE
            ((c.kind='worker' AND c.item=i.id) OR (m.item=i.id AND m.role='peer' AND m.outcome=''))
            AND m.delivery IN ('running','queued','held'))",[run])?{
        let ok=row["state"]=="reported";
        if ok && silence::text(row.s("summary")).trim().is_empty(){continue}
        let status=if ok {"completed"} else if row.yes("process_failed") && !workers::circuit_broken(&row) {"ready"} else {"failed"};
        runs::progress(db,&json!({"item":row["id"],"status":status,"result":row["summary"]}),fx)?;
    }
    // Finish unrelated work, then give control back to the owner. The next
    // explicit start has a new invocation and can pick up the ready task.
    db.exec("UPDATE runs SET state='paused' WHERE id=?1 AND state='active' AND EXISTS (
        SELECT 1 FROM scheduled_plans r JOIN dispatches d ON d.closed_in=r.invocation
        JOIN task_list t ON t.dispatchId=d.id AND t.run=r.id AND t.status='ready'
        WHERE r.id=?1 AND NOT EXISTS (
          SELECT 1 FROM task_list other WHERE other.run=r.id AND other.status IN ('ready','dispatched')
          AND NOT EXISTS (SELECT 1 FROM dispatches x WHERE x.id=other.dispatchId AND x.closed_in=r.invocation)))",[run])?;
    // Nothing can unblock a dependency on a failed task. Preserve it for review.
    if db.has(
        "SELECT 1 FROM task_list WHERE run=?1 AND status='failed'
        AND NOT EXISTS(SELECT 1 FROM task_list WHERE run=?1 AND status IN ('ready','dispatched'))
        AND NOT EXISTS(SELECT 1 FROM gates WHERE run=?1 AND answer IS NULL)",
        [run],
    )? {
        db.exec(
            "UPDATE runs SET state='paused',coordinator='failed' WHERE id=? AND state='active'",
            [run],
        )?;
    }
    Ok(())
}

fn ready(db: &Store, r: &V) -> Result<Vec<V>> {
    db.rows("SELECT t.*, COALESCE(r.worktree,c.cwd) AS target_dir,
            r.concurrency-(SELECT count(*) FROM task_list WHERE run IN
                (SELECT id FROM scheduled_plans WHERE invocation=?1) AND status='dispatched') AS slots
        FROM task_list t JOIN chats c ON c.id=t.chat JOIN bots b ON b.id=t.bot JOIN scheduled_plans r ON r.id=t.run
        WHERE r.invocation=?1 AND r.worktree IS ?2
        AND t.status='ready' AND t.personal=0 AND c.closed=0 AND b.paused=0 AND b.archived=0
        AND NOT EXISTS (SELECT 1 FROM dispatches d WHERE d.id=t.dispatchId AND d.closed_in=r.invocation)
        AND slots>0 ORDER BY t.id",params![r["invocation"],r["worktree"]])
}

// Only unattached Bot terminals are available. An owner's conversation or an
// existing dispatch is not a free shell, even when it isn't currently typing.
fn candidates(db: &Store, r: &V) -> Result<Vec<V>> {
    db.rows(
        "SELECT c.id,c.bot,c.cwd,c.token,c.address FROM chats c
        WHERE c.kind='chat' AND c.id<>?1 AND c.closed=0 AND c.stopped=0
        AND c.token IS NOT NULL AND c.address IS NOT NULL AND c.session IS NULL
        AND EXISTS(SELECT 1 FROM items i JOIN chats p ON p.id=i.chat
            WHERE i.run IN (SELECT id FROM scheduled_plans WHERE invocation=?2)
            AND i.bot=c.bot AND c.cwd=COALESCE(?3,p.cwd))
        AND NOT EXISTS(SELECT 1 FROM messages WHERE chat=c.id)
        AND NOT EXISTS(SELECT 1 FROM items WHERE chat=c.id)
        AND NOT EXISTS(SELECT 1 FROM workspaces WHERE chat=c.id)
        AND NOT EXISTS(SELECT 1 FROM dispatches WHERE worker=c.id)
        AND NOT EXISTS(SELECT 1 FROM runs WHERE chat=c.id)
        ORDER BY c.created,c.id",
        params![r["chat"], r["invocation"], r["worktree"]],
    )
}

fn tick(db: &Store, r: &V, fx: &mut Effects) -> Result<()> {
    let (reports, tasks) = db.tx(true, || {
        let mut reports = Effects::default();
        for plan in db.rows(
            "SELECT id FROM scheduled_plans WHERE invocation=? AND worktree IS ? ORDER BY id",
            params![r["invocation"], r["worktree"]],
        )? {
            settle(db, plan.n("id"), &mut reports)?;
        }
        Ok((reports, ready(db, r)?))
    })?;
    *fx = reports;
    if tasks.is_empty() {
        return Ok(());
    }
    // Neither hc nor Git should hold the writer lock. If discovery fails, wait
    // for the next tick instead of inferring that a new terminal is needed.
    let fits = |t: &V, c: &V| t["bot"] == c["bot"] && t["target_dir"] == c["cwd"];
    let mut free = vec![];
    for c in candidates(db, r)? {
        if tasks.iter().any(|t| fits(t, &c)) {
            match runtime::terminal(&c) {
                Ok(true) => free.push(c),
                Ok(false) => (),
                Err(e) => {
                    eprintln!("{e}");
                    return Ok(());
                }
            }
        }
    }
    let base = r["worktree"].as_str().and_then(drift);
    let mut launches = db.tx(true, || {
        let mut launches = Effects::default();
        if !free.is_empty() {
            let current = candidates(db, r)?;
            free.retain(|c| current.contains(c));
            if free.is_empty() {
                return Ok(launches);
            }
        }
        dispatch(db, r, base.as_ref(), free, &mut launches)?;
        Ok(launches)
    })?;
    fx.wake.append(&mut launches.wake);
    fx.stop.append(&mut launches.stop);
    fx.launch.append(&mut launches.launch);
    Ok(())
}

fn dispatch(
    db: &Store,
    r: &V,
    base: Option<&Drift>,
    mut free: Vec<V>,
    fx: &mut Effects,
) -> Result<()> {
    let tasks = ready(db, r)?;
    let mut slots = tasks.first().map_or(0, |t| t.n("slots"));
    let create = free.is_empty();
    for mut task in tasks {
        let target = free
            .iter()
            .position(|c| task["bot"] == c["bot"] && task["target_dir"] == c["cwd"]);
        if !create && target.is_none() {
            continue;
        }
        let mut allow = false;
        let description = task
            .s("description")
            .lines()
            .filter(|line| {
                if !allow && allow_stale(line) {
                    allow = true;
                    false
                } else {
                    true
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        task["description"] = json!(description);
        if allow && allow_stale(task.s("title")) {
            task["title"] = json!(cut(description.lines().next().unwrap_or("Worker"), 100));
        }
        let mut body = work::task_body(db, &task)?;
        if let Some(d) = base {
            let warn = format!(
                "作業場所が {} より {} コミット遅れています。",
                d.base, d.behind
            );
            if d.behind > 20 && !allow {
                let msg = format!("{warn} 更新後に再確認します。");
                if task["reason"] != msg {
                    db.exec(
                        "UPDATE items SET reason=?,updated=? WHERE id=?",
                        params![msg, now(), task["id"]],
                    )?;
                    work::event(db, task.n("id"), "owner", "note", &msg)?;
                }
                continue;
            }
            body.push_str(&format!(
                "\n\n{warn} 次のコミット名は資料です。\n{}",
                cut(&d.recent, 800)
            ));
        }
        let title = if task.s("display_name").is_empty() {
            cut(task.s("title"), 40)
        } else {
            cut(task.s("display_name"), 100)
        };
        let place = r["worktree"].as_str().unwrap_or("current");
        let reuse = target.map(|i| free.remove(i)["id"].take());
        work::change(
            db,
            "worker.start",
            &json!({"chat":task["chat"],"item":task["id"],"workerTask":true,"worktree":place,"title":title,"body":body,"reuse":reuse}),
            None,
            fx,
        )?;
        slots -= 1;
        if slots == 0 || free.is_empty() {
            break;
        }
    }
    Ok(())
}

pub fn serve(db: &Store, token: &str) -> Result<()> {
    let path = db.root.join("coordinator");
    let marker = format!("{token} {}", env::var("HC_TERMINAL_ID")?);
    let mut events = None;
    loop {
        runtime::reload_if_replaced(|| {
            events.take();
        })?;
        let r = {
            let _lock = runtime::lock(db, "coordinator")?;
            if fs::read_to_string(&path).ok().as_ref() != Some(&marker) {
                break;
            }
            let Some(r) = active(db)? else {
                fs::remove_file(&path)?;
                break;
            };
            r
        };
        let before = db.conn.total_changes();
        if let Err(e) = exits::observe(db, r.s("invocation"), &mut events) {
            eprintln!("{e}");
            events = None;
        }
        let mut fx = Effects::default();
        if let Err(e) = tick(db, &r, &mut fx) {
            db.tx(true, || {
                for plan in db.rows(
                    "SELECT id,chat FROM scheduled_plans WHERE invocation=?",
                    params![r["invocation"]],
                )? {
                    db.exec(
                        "UPDATE runs SET state='paused',coordinator='failed' WHERE id=?",
                        [plan.n("id")],
                    )?;
                    db.add(
                        plan.s("chat"),
                        "notice",
                        &format!("計画を停止しました。{e}"),
                        false,
                        &json!({}),
                    )?;
                }
                Ok(())
            })?;
        }
        if db.conn.total_changes() != before {
            db.signal()?;
            db.journal()?;
        }
        for err in runtime::flush(db, fx) {
            eprintln!("{err}");
        }
        let pause = Duration::from_millis(r.n("poll_ms").max(1) as u64);
        let started = Instant::now();
        while started.elapsed() < pause
            && db.has(
                "SELECT 1 FROM scheduled_plans WHERE invocation=?",
                [r.s("invocation")],
            )?
        {
            thread::sleep(
                pause
                    .saturating_sub(started.elapsed())
                    .min(Duration::from_millis(500)),
            );
        }
    }
    Ok(())
}
