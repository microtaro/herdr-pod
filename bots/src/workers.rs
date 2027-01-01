//! Resolve ownership, placement and retry preferences before launching an hc
//! terminal. A timeout is for launch readiness, never the model's answer.
use super::*;
pub(crate) mod helpers;
pub(crate) mod rest;

const START_TIMEOUT_MS: i64 = 60_000;
const BACKGROUND_TIMEOUT_MS: i64 = 600_000;

fn timeout(p: &V) -> Result<i64> {
    if p["timeoutMs"].is_null() {
        return Ok(START_TIMEOUT_MS);
    }
    let n = p["timeoutMs"]
        .as_i64()
        .context("起動待ちはミリ秒で指定してください")?;
    ensure!(n <= i32::MAX as i64 - 50_000, "起動待ち時間が長すぎます");
    Ok(if n>0 {n} else {START_TIMEOUT_MS})
}

// A resend keeps the message and dispatch IDs. The startup timeout belongs to
// one launch attempt, including the time spent waiting for hc to start it.
pub fn retry_launch(db: &Store, c: &V, m: &V) -> Result<()> {
    if c["kind"] != "worker" || m["purpose"] != "worker" {
        return Ok(());
    }
    ensure!(
        c["item"] == m["item"]
            && db.exec(
                "UPDATE dispatches SET deadline=?1, ready=NULL,start_issue=NULL,
                 start_facts=json_remove(start_facts,'$.terminal','$.unknown','$.options.runtime')
                 WHERE worker=?2 AND item=?3 AND id=(SELECT max(id) FROM dispatches WHERE worker=?2)
                   AND NOT EXISTS (SELECT 1 FROM dispatches next WHERE next.retry_of=dispatches.id)",
                params![now() + BACKGROUND_TIMEOUT_MS, c["id"], m["item"]],
            )? == 1,
        "委任先が変わりました。最新の Worker を確認してください"
    );
    db.exec("UPDATE items SET state='working',reason='',revision=revision+1,updated=? WHERE id=? AND state IN ('waiting','canceled') AND reason IN (?,?)
        AND NOT EXISTS(SELECT 1 FROM questions WHERE item=items.id AND answer IS NULL AND canceled=0)",
        params![now(),c["item"], UNCONFIRMED,START_FAILED])?;
    Ok(())
}
// A follow-up in a retained chat is not a new assignment. Pod's older
// proposal workflow intentionally reuses the assignment for later reports.
pub(super) fn settled_direct(db: &Store, c: &V) -> Result<bool> {
    db.has("SELECT 1 FROM dispatches WHERE worker=?1 AND item=?2
            AND id=(SELECT max(id) FROM dispatches WHERE worker=?1)
            AND ended IS NOT NULL AND explicit_message IS NOT NULL
            AND json_extract(start_facts,'$.directStart')=1",
        params![c["id"],c["item"]])
}

// A retry may keep the message number and the same hc terminal. Bind
// confirmation to this delivery as well, without sending its token back.
pub(super) fn running_turn(db: &Store, c: &V) -> Result<V> {
    let turn=db.rows("SELECT m.id,t.started FROM messages m JOIN timings t ON t.message=m.id
        WHERE m.chat=? AND m.delivery='running' AND t.finished IS NULL AND t.started IS NOT NULL
        ORDER BY m.id DESC LIMIT 1",params![c["id"]])?.pop();
    let Some(turn)=turn else {return Ok(V::Null)};
    if c["kind"]!="worker" || !c["token"].is_string() || c.yes("closed") {
        return Ok(V::Null);
    }
    let stamp=store::hash(&json!([c["id"],c["token"],c["address"],c["launch"],c["session"],
        c["item"],c["parent"],turn["id"],turn["started"]]).to_string());
    Ok(json!({"chat":c["id"],"message":turn["id"],"generation":stamp}))
}

pub fn start(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    timeout(p)?;
    rooms::verify_origin(db, p)?;
    if p["from"].is_null() && p["spec"].is_null() && p["task"].is_null() {
        return work::change(db, "worker.start", p, None, fx);
    }
    let caller = db.chat(p.field("chat", 128)?)?;
    db.ready(&caller)?;
    ensure!(p["run"].is_null() || p["run"].is_i64(), "run_not_found");
    if caller["kind"]=="worker" && !p["_helperTurn"].is_null() {
        ensure!(helpers::automatic(db,&caller,p)?==p["_helperTurn"],"consumer_fenced: 補助 Worker の依頼元が変わりました");
    } else if let Some(mid)=p["_delegationMessage"].as_i64() {
        ensure!(worker_cli::automatic_message(db,&caller)?==mid, "委任元の発言が変わりました");
    }
    let mut args = p.clone();
    args["workerTask"] = json!(true);
    let mut created = false;
    let mut run = p["run"].as_i64();
    let mut owner = caller.clone();
    if caller["kind"] == "worker" {
        let creator=helpers::creator(db,&caller,p)?;
        run=creator["run"].as_i64();
        args["_creatorDispatch"]=creator["id"].clone();
        if args["parent"].is_null() && p["item"].is_null() {
            args["parent"]=creator["item"].clone();
        }
        owner=db.chat(creator.s("coordinator"))?;
    }
    if p["spec"].is_string() {
        if run.is_none() {
            run=db.rows("SELECT r.id FROM settings s JOIN runs r ON r.id=CAST(s.value AS INTEGER) WHERE s.name=? AND r.chat=? AND r.state NOT IN ('done','canceled')",params![format!("run/{}",owner.s("id")),owner["id"]])?.first().map(|r|r.n("id"));
        }
        let rid = if let Some(rid) = run {
            ensure!(
                db.has(
                    "SELECT 1 FROM runs WHERE id=? AND chat=?",
                    params![rid, owner["id"]]
                )?,
                "別の会話の計画です"
            );
            rid
        } else {
            ensure!(caller["kind"] != "worker" && p["parent"].is_null()
                && p["deps"].as_array().is_none_or(Vec::is_empty),
                "task_not_found: 対象の仕事がある計画を選んでください");
            created = true;
            work::change(
                db,
                "run.create",
                &json!({"chat":owner["id"],"title":args["title"]}),
                None,
                fx,
            )?
            .n("run")
        };
        run = Some(rid);
        // The display field is bounded separately. Keep the full assignment in spec and the worker input.
        let description=task_text::utf16_prefix(p.s("body"),20_000);
        let input = json!({"chat":owner["id"],"_creator":caller["id"],"run":rid,"spec":p["spec"],"title":p["title"],"description":description,"parent":args["parent"],"deps":p["deps"],"displayName":p["taskDisplayName"],"workerTask":true});
        args["item"] = work::change(db, "item.add", &input, None, fx)?["item"].clone();
        ensure!(db.has("SELECT 1 FROM task_list WHERE id=? AND status='ready'", params![args["item"]])?,
            "task_not_startable: 先行タスクの完了を待ってください");
    } else {
        let task = db.one("SELECT * FROM task_list WHERE id=?", [args.n("item")])?;
        ensure!(run.is_none() || run == task["run"].as_i64(), "計画が違います");
        ensure!(task["bot"] == caller["bot"] && (caller["kind"] == "worker"
            || (task["run"].is_null() && caller["id"] == task["chat"])
            || db.has("SELECT 1 FROM runs WHERE id=? AND chat=?", params![task["run"],caller["id"]])?),
            "委任元の会話が変更されました");
        run = task["run"].as_i64();
        ensure!(
            p["deps"].is_null() && p["parent"].is_null(),
            "既存タスクの依存関係は変更できません"
        );
        ensure!(
            (task["status"] == "ready"
                || (p["retryOf"].is_i64() && matches!(task.s("status"), "failed" | "blocked")))
                && !db.has("SELECT 1 FROM gates WHERE run=? AND answer IS NULL AND (task IS NULL OR task=?)",
                    params![task["run"],task["id"]])?
                && !db.has("SELECT 1 FROM dispatches WHERE item=? AND state IN ('running','waiting')",
                    params![task["id"]])?,
            "この仕事は開始できません"
        );
    }
    if !p["on"].is_null() {
        return peer::launch::start(db,&caller,&args,created);
    }
    let mut warning = None;
    let mut retry_effort = None;
    if let Some(prior) = p["retryOf"].as_i64() {
        let prev=db.one("SELECT d.*,c.agent,c.agent_effort,c.model,c.cwd FROM dispatches d LEFT JOIN chats c ON c.id=d.worker WHERE d.id=?1 AND d.item=?2
          AND (d.parent=?3 OR (EXISTS(SELECT 1 FROM items i JOIN runs r ON r.id=i.run
              WHERE i.id=d.item AND r.chat=?3)
              AND (d.depth=1 OR (json_extract(d.start_facts,'$.directStart')=1 AND EXISTS(
                  SELECT 1 FROM dispatches creator WHERE creator.id=json_extract(d.start_facts,'$.creatorDispatchId')
                    AND creator.item<>d.item)))))
          AND d.id=(SELECT max(id) FROM dispatches WHERE item=d.item) AND d.ended IS NOT NULL
          AND (d.state IN ('failed','stopped','abandoned') OR (d.worker IS NULL AND d.state='canceled'))",params![prior,args["item"],caller["id"]]).context("この仕事で失敗または停止した Worker を選んでください")?;
        ensure!(
            !circuit_broken(&prev),
            "この仕事は端末の失敗が3回続いたため停止しました"
        );
        ensure!(
            !db.has(
                "SELECT 1 FROM dispatches WHERE retry_of=? AND state IN ('running','waiting')",
                [prior]
            )?,
            "再試行中です"
        );
        if p["terminal"].is_null() {
            let facts: V = serde_json::from_str(prev.s("start_facts")).unwrap_or_default();
            let launch = &facts["options"]["launch"]["effective"];
            let agent = match launch["agent"].as_str().unwrap_or(prev.s("agent")) {
                "antigravity" => "agy",
                other => other,
            };
            if args["agent"].is_null() && !agent.is_empty() {
                args["agent"] = json!(agent);
            }
            if args["agent"] == agent && args["model"].is_null() && args["effort"].is_null() {
                let (model,effort) = if launch.is_object() {
                    (&launch["model"], &launch["effort"])
                } else {
                    (&prev["model"], &prev["agent_effort"])
                };
                if models::valid_model(model.as_str().unwrap_or(""))
                    && models::valid_effort(agent, effort.as_str().unwrap_or("")) {
                    // An explicitly empty selection must not turn into the parent's new model.
                    args["model"] = json!(model.as_str().unwrap_or(""));
                    retry_effort = Some(effort.as_str().unwrap_or("").to_owned());
                } else {
                    warning = Some("前回のモデルまたは推論量を利用できないため、既定の設定を使います");
                }
            }
            if args["worktree"].is_null() {
                ensure!(prev["worker"].is_string() && prev["worktree"].is_string()
                    && prev["cwd"] == prev["worktree"], "前回の作業先を確認できません。作業先を指定してください");
                args["worktree"] = json!(format!("id:{}", prev.s("worker")));
                args["cwd"] = prev["worktree"].clone();
            }
        }
        db.exec(
            "UPDATE items SET state='planned' WHERE id=? AND state IN ('canceled','waiting')",
            params![args["item"]],
        )?;
        db.exec(
            "DELETE FROM continuations WHERE chat=?",
            params![prev["worker"]],
        )?;
    }
    if !p["forQuestion"].is_null() {
        p.field("forQuestion", 256)?;
    }
    if p["terminal"].is_string() {
        let id = arguments::chat(db, p.s("terminal"))?;
        let target = db.chat(id.as_str().unwrap_or(""))?;
        ensure!(target["kind"]=="chat" && target["bot"]==caller["bot"] && id!=caller["id"]&&!target.yes("closed") && !db.has("SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued','held')",params![id])?,"待機中の同じ担当の会話を選んでください");
        ensure!(
            !context::github_chat(db, target.s("id"))?,
            "GitHub の会話を Worker に変更できません"
        );
        ensure!(
            [
                "worktree",
                "agent",
                "model",
                "effort",
                "repo",
                "baseBranch",
                "name",
                "setup"
            ]
            .iter()
            .all(|k| p[k].is_null()),
            "既存端末には起動設定を指定できません"
        );
        ensure!(!db.has("SELECT 1 FROM dispatches WHERE worker=? AND (ended IS NULL OR kept=1)",
            params![id])? && !db.has("SELECT 1 FROM approvals WHERE chat=? AND state='open'", params![id])?,
            "この会話は別の委任または確認に使われています");
        args["agent"] = target["agent"].clone();
        args["model"] = target["model"].clone();
        args["reuse"] = id;
        args["worktree"] = json!("current");
    }
    if args["worktree"].is_null() {
        args["worktree"] = json!("current");
    }
    if !matches!(args.s("worktree"), "new-child" | "new-top-level") {
        ensure!(p["setup"].is_null() && p["setupSource"].is_null(),
            "初期化は新しい作業場所を作るときだけ指定できます");
    }
    args["directStart"] = json!(true);
    let mut out = work::worker(db, "worker.start", &args, None, fx, retry_effort)?;
    if let Some(warning) = warning {
        out["warnings"] = json!([warning]);
    }
    let did = out.n("dispatchId");
    mail::question_link(db, caller.s("id"), did, p["forQuestion"].as_str(), &mut out)?;
    if let Some(rid) = run {
        let r = db.one("SELECT title FROM runs WHERE id=?", [rid])?;
        out["run"] = json!({"id":rid,"objective":r["title"],"created":created});
    }
    Ok(out)
}
pub(super) const FAILURE_LIMIT: i64 = 3;

pub(super) fn circuit_broken(d: &V) -> bool {
    d["state"] == "failed" && d.yes("process_failed") && d.n("failure_count") >= FAILURE_LIMIT
}

pub(super) fn process_failed(db: &Store, c: &V, reason: &str) -> Result<()> {
    // An exit notice for an old attempt must not invalidate a newer worker
    // or a report already accepted from the same worker.
    db.exec(
        "UPDATE dispatches SET process_failed=1, failure_count=failure_count+1,exit_reason=?3,
            closed_in=CASE WHEN ?3='operator_close' THEN
              (SELECT r.invocation FROM scheduled_plans r JOIN items i ON i.run=r.id WHERE i.id=?1)
            END
        WHERE id=(SELECT max(id) FROM dispatches WHERE item=?1)
          AND worker=?2 AND state='failed' AND process_failed=0 AND explicit_message IS NULL
          AND json_extract(start_facts,'$.closing') IS NULL",
        params![c["item"], c["id"], reason],
    )?;
    Ok(())
}

pub(super) const CLOSED: &str = "利用者が Worker の会話を閉じました。利用者から再開の依頼があるまで、この仕事の Worker を起動し直さないでください。";

pub(super) fn operator_close(db: &Store, c: &V, fx: &mut Effects) -> Result<()> {
    if let Some(m) = db
        .rows(
            "SELECT m.* FROM messages m JOIN dispatches d ON d.worker=m.chat AND d.item=m.item
        WHERE m.chat=? AND m.purpose='worker' AND d.state IN ('running','waiting')
        ORDER BY m.id DESC LIMIT 1",
            [c.s("id")],
        )?
        .pop()
    {
        work::report(db, c, &m, CLOSED, true, fx)?;
        process_failed(db, c, "operator_close")?;
        // Settle even a manually started task with no scheduler polling it.
        if let Some(task)=db.rows("SELECT t.id,d.failure_count,d.state,d.process_failed FROM task_list t
            JOIN dispatches d ON d.id=t.dispatchId WHERE d.worker=? AND d.exit_reason='operator_close'
            AND t.status='dispatched' AND NOT EXISTS(SELECT 1 FROM dispatches sibling
              WHERE sibling.item=t.id AND sibling.state IN ('running','waiting'))",[c.s("id")])?.pop(){
            let status=if circuit_broken(&task){"failed"}else{"ready"};
            runs::progress(db,&json!({"item":task["id"],"status":status,"result":CLOSED}),fx)?;
        }
    }
    Ok(())
}

// Only a missing direct child of this host's reachable worktree directory
// is known to be gone. A disconnected or inaccessible mount is inconclusive.
pub fn gone(db: &Store, cwd: &str) -> bool {
    let path = Path::new(cwd);
    let parent = db.root.join("worktrees");
    path.parent() == Some(&parent) && parent.is_dir() && matches!(path.try_exists(), Ok(false))
}
pub(super) fn git(project: &Path, args: &[&str]) -> Result<String> {
    let v = Command::new("git")
        .arg("-C")
        .arg(project)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()?;
    ensure!(
        v.status.success(),
        "Git　{}",
        cut(&String::from_utf8_lossy(&v.stderr), 400)
    );
    Ok(String::from_utf8(v.stdout)?.trim().to_owned())
}
pub(super) fn repo_path(db: &Store, bot: &str, default: &str, selector: &str) -> Result<PathBuf> {
    let id = selector.strip_prefix("id:").unwrap_or(selector);
    ensure!(!id.is_empty(), "リポジトリを指定してください");
    let dir = if id == bot {
        PathBuf::from(default)
    } else if Path::new(id).is_absolute() {
        PathBuf::from(id)
    } else if let Some(member) = projects::member(db, default, id)? {
        PathBuf::from(member.s("path"))
    } else {
        PathBuf::from(
            db.one("SELECT project FROM bots WHERE id=?1 OR name=?1", [id])?
                .s("project"),
        )
    };
    ensure!(
        dir.is_absolute() && dir.is_dir(),
        "指定したリポジトリが見つかりません"
    );
    dir.resolved().context("リポジトリを確認してください")
}
pub fn placement(db: &Store, parent: &V, input: &V, p: &V) -> Result<(PathBuf, String)> {
    let place = p["worktree"].as_str().unwrap_or("new-child");
    if let Some(c) = p["reuse"].as_str() {
        return Ok((PathBuf::from(db.chat(c)?.s("cwd")), String::new()));
    }
    if !matches!(place, "new-child" | "new-top-level") {
        ensure!(
            p["baseBranch"].is_null() && p["name"].is_null() && p["repo"].is_null(),
            "ブランチとリポジトリの指定には新しい作業場所を選んでください"
        );
        let dir = if place == "current" {
            PathBuf::from(parent.s("cwd"))
        } else {
            let selector = place.strip_prefix("id:").unwrap_or(place);
            let candidate=db.one("SELECT cwd FROM chats WHERE bot=?1 AND (id=?2 OR cwd=?2) UNION SELECT folder FROM workspaces w JOIN chats c ON c.id=w.chat WHERE c.bot=?1 AND w.space=?2 UNION SELECT project FROM bots WHERE id=?1 AND project=?2 AND project!=''",params![parent["bot"],selector])?;
            PathBuf::from(candidate.s("cwd"))
        };
        if let Some(expected) = p["cwd"].as_str() {
            ensure!(
                dir.resolved()? == Path::new(expected),
                "承認した作業先が変わりました"
            );
        }
        ensure!(dir.is_dir(), "元の作業場所が見つかりません");
        return Ok((dir.resolved()?, String::new()));
    }
    let project = if !p["repo"].is_null() {
        repo_path(
            db,
            parent.s("bot"),
            input.s("project"),
            p.field("repo", 4096)?,
        )?
    } else {
        PathBuf::from(
            input
                .field("project", 4096)
                .context("プロジェクトを選んでください")?,
        )
    };
    ensure!(
        project.is_absolute() && project.is_dir(),
        "リポジトリを確認してください"
    );
    let linked = if p["baseBranch"].is_null() && !input.s("project").is_empty() {
        projects::member(
            db,
            input.s("project"),
            project.to_str().context("作業先が不正です")?,
        )?
        .unwrap_or_default()
    } else {
        V::Null
    };
    let base = p["baseBranch"]
        .as_str()
        .or_else(|| linked["startRef"].as_str().filter(|s| !s.is_empty()))
        .unwrap_or("HEAD");
    ensure!(
        !base.starts_with('-') && !base.contains(['\0', '\n', '\r']),
        "開始ブランチが違います"
    );
    let hash = git(
        &project,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{base}^{{commit}}"),
        ],
    )?;
    let key = &uid()[..12];
    let branch = if let Some(name) = p["name"].as_str() {
        ensure!(
            !name.starts_with('-') && !name.starts_with('@') && name.len() <= 200,
            "ブランチ名が違います"
        );
        git(&project, &["check-ref-format", "--branch", name])?
    } else {
        format!("bots/{key}")
    };
    let cwd = db.root.join("worktrees").join(key);
    fs::create_dir_all(cwd.parent().unwrap())?;
    git(
        &project,
        &[
            "worktree",
            "add",
            "-b",
            &branch,
            cwd.to_str().context("worktree の場所を確認してください")?,
            &hash,
        ],
    )?;
    Ok((cwd, branch))
}
const DEPTH: &str = "nestedWorkerMaxDepth";
const RELEASE: &str = "orchestrationWorkerAutoReleaseEnabled";
pub(super) const APPROVALS: &str = "orchestrationCoordinatorApprovalsEnabled";

fn depth(value: &V) -> Option<i64> {
    value
        .as_i64()
        .filter(|n| (1..=9_007_199_254_740_991).contains(n))
}
pub fn preferences(db: &Store) -> Result<V> {
    let stored = db.rows(
        "SELECT value FROM settings WHERE name='worker.preferences'",
        [],
    )?;
    let raw = stored
        .first()
        .and_then(|v| serde_json::from_str::<V>(v.s("value")).ok())
        .unwrap_or_default();
    Ok(
        json!({(DEPTH):depth(&raw[DEPTH]).unwrap_or(4),
            (RELEASE):raw[RELEASE].as_bool().unwrap_or(true),
            (APPROVALS):raw[APPROVALS].as_bool().unwrap_or(false)}),
    )
}
pub fn max_depth(db: &Store) -> Result<i64> {
    Ok(preferences(db)?.n(DEPTH))
}
pub fn auto_release(db: &Store) -> Result<bool> {
    Ok(preferences(db)?.yes(RELEASE))
}

// Only the desktop RPC handles this method. Neither act nor CLI dispatch can raise the limit.
pub fn set_preferences(db: &Store, p: &V) -> Result<V> {
    let (out, tokens) = db.tx(true, || {
        rooms::verify_origin(db,p)?;
        let mut settings = preferences(db)?;
        if let Some(value)=p.get(APPROVALS) {
            ensure!(value.is_boolean(),"調整役の承認設定を確認してください");
            settings[APPROVALS]=value.clone();
        }
        let mut tokens = vec![];
        if let Some(value) = p.get(DEPTH) {
            settings[DEPTH] = json!(depth(value).context("階層は1以上の整数で指定してください")?);
        }
        if let Some(value) = p.get(RELEASE) {
            let enable = value.as_bool().context("自動終了の設定が不正です")?;
            if settings[RELEASE] != enable {
                settings[RELEASE] = json!(enable);
                tokens = db.rows("SELECT c.token FROM chats c JOIN dispatches d ON c.id=d.worker WHERE c.closed=0 AND c.stopped=0 AND c.token IS NOT NULL AND d.release_at IS NOT NULL AND d.kept=0", [])?;
                db.exec("UPDATE dock_revision SET value=value+1 WHERE id=1", [])?;
            }
        }
        db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES('worker.preferences',?)", [settings.to_string()])?;
        Ok((settings,tokens))
    })?;
    db.signal()?;
    for token in tokens {
        wakeup::notify(token.s("token"));
    }
    Ok(out)
}

// A handoff can be requested by an active worker and approved after it reported.
// A failed, abandoned or replaced worker must not start descendants.
pub fn child_depth(db: &Store, parent: &V) -> Result<i64> {
    if parent["kind"] != "worker" {
        return Ok(1);
    }
    let active = db.one(
        "SELECT state,depth FROM dispatches WHERE worker=? ORDER BY id DESC LIMIT 1",
        [parent.s("id")],
    )?;
    ensure!(
        matches!(active.s("state"), "running" | "waiting" | "reported") && !parent.yes("closed"),
        "親の Worker が停止しました"
    );
    let limit = max_depth(db)?;
    ensure!(
        active.n("depth") < limit,
        "Worker は{limit}階層までです。この端末で作業を完了してください"
    );
    Ok(active.n("depth") + 1)
}
// Keep the requested launch separate from the settings actually selected
// for this chat. A later edit, retry or reuse must not rewrite its history.
fn start_options(p: &V, chat: &V, bot: &V, timeout: i64, created: bool) -> V {
    let string = |v: &V| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let agent = |v: &V| {
        if v == "agy" {
            Some("antigravity".to_owned())
        } else {
            string(v)
        }
    };
    let chosen = provider::settings(chat, bot, &V::Null);
    let requested = json!({"agent":agent(&p["agent"]),"model":string(&p["model"]),"effort":string(&p["effort"])});
    let effective = json!({"agent":agent(&chat["agent"]),"model":string(&chosen["model"]),"effort":string(&chosen["effort"])});
    let explicit = string(&p["setup"]);
    json!({
        "worktree":p["worktree"].as_str().unwrap_or("new-child"),
        "mode":{"mode":"structured","preferred":"structured","reason":"chat_lineage","detail":"Bot の会話から起動した Worker は専用の会話で作業します。"},
        "resolvedWorktreeId":if created {V::Null} else {chat["cwd"].clone()},
        "name":string(&p["name"]),"repo":string(&p["repo"]),"baseBranch":string(&p["baseBranch"]),
        "terminal":string(&p["terminal"]),"agent":effective["agent"],"launch":{"requested":requested,"effective":effective},
        "timeoutMs":timeout,
        "setup":if created {explicit.as_deref().unwrap_or("run")} else {"not_applicable"},
        "setupSource":if !created {"existing_worktree"} else if explicit.is_some() {"explicit_request"} else {"orchestration_default"}
    })
}
pub fn launch(db: &Store, parent: &V, bot: &V, input: &V, fx: &mut Effects) -> Result<V> {
    let p = &input["options"];
    let id = input.n("item");
    let title = p["displayName"].as_str().unwrap_or(input.s("title"));
    text(title, 400)?;
    let timeout = timeout(p)?;
    let effort = if p["effort"].is_null() && p["reuse"].is_null() {
        &input["defaultEffort"]
    } else {
        &p["effort"]
    };
    ensure!(
        effort.is_null() || effort.as_str().is_some_and(|e| models::valid_effort(input.s("agent"), e)),
        "推論量を確認してください"
    );
    ensure!(
        bot["permission"] != "read" || agents::readable(input.s("agent")),
        "この Agent には読み取り専用の実行方法がありません"
    );
    ensure!(
        matches!(p.s("setup"), "" | "skip" | "inherit" | "run"),
        "初期設定の方法を確認してください"
    );
    let depth = child_depth(db, parent)?;
    let creator = if parent["kind"] == "worker" {
        if !p["_helperTurn"].is_null() {
            // A direct start created a new task since admission. Fence the
            // original turn again without treating the new task as a retry.
            let mut request=p.clone();
            if p["spec"].is_string() {request["item"]=V::Null;}
            ensure!(helpers::automatic(db,parent,&request)?==p["_helperTurn"],
                "consumer_fenced: 補助 Worker の依頼元が変わりました");
        }
        let d = db.one("SELECT id FROM dispatches WHERE worker=? ORDER BY id DESC LIMIT 1",
            [parent.s("id")])?;
        ensure!(p["_creatorDispatch"].is_null() || p["_creatorDispatch"] == d["id"],
            "補助 Worker の依頼元が変更されました");
        d["id"].clone()
    } else { V::Null };
    let origin = items::worker_origin(db, p, parent.s("bot"))?;
    let origin_id = origin.as_ref().map(|(id, _)| *id);
    let permission = provider::settings(parent, bot, &V::Null)["permission"].clone();
    ensure!(
        provider::permits_switch(parent.s("agent"), input.s("agent"), permission.as_str().unwrap_or("")),
        "委任元の権限を維持できる Agent を選んでください"
    );
    if let Some(reuse) = p["reuse"].as_str() {
        ensure!(
            !context::github_chat(db, reuse)?,
            "GitHub の会話を Worker に変更できません"
        );
    }
    // Only consume a destination after the live helper ticket was checked again.
    let target = if creator.is_number() { &p["_helperTurn"]["target"] } else { &V::Null };
    let resolved;
    let p = if target["base"].is_string() {
        let mut options = p.clone();
        options["repo"] = target["repo"].clone();
        options["baseBranch"] = target["base"].clone();
        resolved = options;
        &resolved
    } else { p };
    let (cwd, branch) = if let Some(path) = target["cwd"].as_str() {
        (PathBuf::from(path), String::new())
    } else {
        placement(db, parent, input, p)?
    };
    let cid = if let Some(c) = p["reuse"].as_str() {
        db.exec(
            "UPDATE chats SET kind='worker',parent=?,item=?,
               launch=CASE WHEN kind='worker' THEN launch ELSE (SELECT coalesce(max(id),0) FROM messages) END,
               session=CASE WHEN kind='worker' THEN session END WHERE id=?",
            params![parent["id"], id, c],
        )?;
        c.to_owned()
    } else {
        db.new_chat(bot,title,"worker",&json!({"cwd":cwd,"parent":parent["id"],"item":id,"agent":input["agent"],"model":input["model"]}))?
    };
    // Freeze the parent's effective ceiling. Later changes to the bot or a
    // reused chat must not grant more access than the original delegation.
    let existing = provider::settings(&db.chat(&cid)?, bot, &V::Null);
    let ceiling = if provider::permission_rank(existing.s("permission"))
        < provider::permission_rank(permission.as_str().unwrap_or("")) {
        existing["permission"].clone()
    } else {
        permission
    };
    db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
        params![format!("chat.permission/{cid}"), ceiling])?;
    ensure!(provider::permission_rank(provider::settings(&db.chat(&cid)?,bot,&V::Null).s("permission"))
        <= provider::permission_rank(ceiling.as_str().unwrap_or("")), "親の権限を維持できません");
    if !effort.is_null() {
        db.exec(
            "UPDATE chats SET agent_effort=? WHERE id=?",
            params![effort, cid],
        )?;
    }
    let body = input.s("body");
    let mid = db.add(
        &cid,
        "owner",
        body,
        true,
        &json!({"item":id,"purpose":"worker"}),
    )?;
    let started = now();
    let readiness_deadline = started + if p.n("timeoutMs")<=0 { BACKGROUND_TIMEOUT_MS } else { timeout };
    db.exec("INSERT INTO dispatches(item,worker,parent,origin,created,state,worktree,branch,base_branch,placement,retry_of,origin_item,question_link,deadline,setup,label,comment,depth,brief,recipient) VALUES(?,?,?,?,?,'running',?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![id,cid,parent["id"],input["origin"],started,cwd,branch,p["baseBranch"],p["worktree"].as_str().unwrap_or("new-child"),p["retryOf"],origin_id,V::Null,readiness_deadline,p["setup"],title,p["comment"],depth,body,cid])?;
    let did = db.last();
    // The older scheduler accumulates failures across reassignments. A
    // direct launch only inherits the count of an explicit retry.
    if p.yes("directStart") {
        db.exec("UPDATE dispatches SET failure_count=coalesce((SELECT failure_count FROM dispatches WHERE id=?),0) WHERE id=?",
            params![p["retryOf"],did])?;
    }
    let task=db.one("SELECT d.id,d.item,d.worker,d.parent,d.depth,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",[did])?;
    let prefix = runs::worker_brief(&task, "", max_depth(db)?);
    let name = if parent["kind"] == "worker" {
        parent.s("title")
    } else {
        bot.s("name")
    };
    let sender = json!({"kind":"agent","senders":[{
        "party":{"orcaSessionId":parent["id"],"terminalHandle":null,"address":format!("orca_session_id:{}", parent.s("id"))},
        "name":name,"relation":"coordinator","agent":if parent["agent"]=="agy"{"antigravity"}else{parent.s("agent")},
        "bot":parent["kind"]!="worker"}],
        "orchestration":{"message":"task","runId":task["run"].as_i64().map(|v|v.to_string()),"taskId":id.to_string(),"dispatchId":did.to_string()}});
    db.exec(
        "INSERT INTO worker_inputs(message,dispatch,sender,prefix) VALUES(?,?,?,?)",
        params![mid, did, sender, prefix],
    )?;
    let ancestor = if p["worktree"].as_str().unwrap_or("new-child") == "new-child" {
        Some(parent.s("cwd"))
    } else {
        None
    };
    let repo = target["repo"].as_str().or(p["repo"].as_str()).unwrap_or(input.s("project"));
    db.exec(
        "UPDATE dispatches SET parent_workspace=?, repository=? WHERE id=?",
        params![ancestor, repo, did],
    )?;
    let setup = if !branch.is_empty() {
        setup::plan(db, &cid, &cwd, &p["setup"], None)?
    } else {
        setup::receipt(db, &cid)?
    };
    let options = start_options(p, &db.chat(&cid)?, bot, timeout, !branch.is_empty());
    let default_project = input.s("project");
    let prior = if let Some(retry) = p["retryOf"].as_i64() {
        db.rows(
            "SELECT c.id FROM dispatches d JOIN chats c ON c.id=d.worker
             WHERE d.id=? AND d.item=? AND c.bot=? AND d.worktree=?",
            params![retry, id, bot["id"], cwd],
        )?
        .pop()
    } else {
        None
    };
    let mut checkout_source = target["repo"].clone();
    let bound_project = if let Some(root) = target["scope"]["root"].as_str() {
        Some(PathBuf::from(root))
    } else if let Some(prior) = prior {
        projects::worker_project(db, bot, &db.chat(prior.s("id"))?)?.map(PathBuf::from)
    } else if !branch.is_empty() {
        let actual = if p["repo"].is_null() {
            PathBuf::from(default_project)
        } else {
            repo_path(db, parent.s("bot"), default_project, repo)?
        };
        checkout_source = json!(&actual);
        if !default_project.is_empty()
            && (actual == Path::new(default_project)
                || projects::member(db, default_project, actual.to_str().unwrap_or(""))?.is_some())
        {
            Some(PathBuf::from(default_project))
        } else {
            Some(actual)
        }
    } else {
        let mut scope = parent.clone();
        scope["cwd"] = json!(cwd);
        if parent["kind"] == "worker" && scope["cwd"] == parent["cwd"] {
            projects::worker_project(db, bot, parent)?.map(PathBuf::from)
        } else {
            projects::chat_project(db, bot, &scope)?.map(PathBuf::from)
        }
    };
    let registration = bound_project.as_deref().and_then(Path::to_str)
        .map(|root| projects::get(db, root)).transpose()?.unwrap_or_default();
    // Only the handoff being processed can own a fresh dispatch. A retry
    // belongs to its previous attempt even if a different turn is active.
    let handoff = if let Some(prior) = p["retryOf"].as_i64() {
        db.one("SELECT coalesce(json_extract(start_facts,'$.handoff'),origin) AS id
            FROM dispatches WHERE id=? AND item=?", params![prior,id])?["id"].clone()
    } else if input["origin"].is_number() {
        input["origin"].clone()
    } else if p.yes("directStart") && parent["room"].is_null() {
        db.one("SELECT CASE WHEN count(*)=1 AND m.role='peer' AND m.purpose='handoff'
            AND NOT EXISTS(SELECT 1 FROM turn_inputs t WHERE t.opener=m.id AND t.kind='steer')
            THEN m.id END AS id FROM messages m WHERE m.chat=? AND m.delivery='running'",
            params![parent["id"]])?["id"].clone()
    } else {
        V::Null
    };
    let mut facts = json!({"reused":p["reuse"].is_string(),"creatorDispatchId":creator,"permission":ceiling,"directStart":p.yes("directStart"),"requestId":p["_mutation"],"setup":setup["state"],"options":options,"boundProject":bound_project,"boundProjectId":registration["id"]});
    let previous = if p["reuse"].is_string() {
        db.one("SELECT max(id) AS id FROM dispatches WHERE worker=? AND id<?",params![cid,did])?["id"].clone()
    } else { p["retryOf"].clone() };
    if !branch.is_empty() {
        // Keep a named --repo in the receipt, and its resolved checkout for later helpers.
        facts["helperRepository"] = checkout_source;
    }
    facts["helperScope"] = helpers::catalog::remember(db, &registration, &cwd, parent.s("cwd"), &creator, &previous)?;
    facts["actsFor"]=mail::creator::for_start(db,parent,&creator)?;
    if p.yes("directStart") {
        facts["admission"]=json!({"state":"starting","stage":"accepted","dispatchId":did,"taskId":id});
    }
    if handoff.is_number() && db.has("SELECT 1 FROM mail_requests r JOIN messages h ON h.id=r.message
        WHERE r.message=? AND r.target=? AND h.chat=r.target AND h.purpose='handoff' AND h.consumed=1
        AND r.outcome IN ('','answered','posted') AND r.ended IS NULL", params![handoff,parent["id"]])? {
        facts["handoff"] = handoff;
    }
    db.exec("UPDATE dispatches SET start_facts=? WHERE id=?", params![facts, did])?;
    if let Some(origin) = origin {
        items::link_worker(db, origin, did, parent.s("id"), title, fx)?;
    }
    work::event(
        db,
        id,
        if p.yes("auto") {
            parent.s("id")
        } else {
            "owner"
        },
        "worker",
        &format!("{title}\n{}", cwd.display()),
    )?;
    db.exec("UPDATE items SET state=CASE WHEN state='needs_you' THEN state ELSE 'working' END,reason=CASE WHEN state='needs_you' THEN reason ELSE '' END,snoozed=0,revision=revision+1,updated=? WHERE id=?",params![now(),id])?;
    fx.wake.push(cid.clone());
    Ok(
        json!({"chat":cid,"worker":cid,"dispatchId":did,"taskId":id,"message":mid,"setup":setup,"state":"starting","worktree":{"id":cid,"path":cwd,"branch":branch},"mode":options["mode"],"launch":options["launch"],"keepOpen":false,"timeoutMs":timeout}),
    )
}
pub(crate) const START_FAILED:&str = "Worker が依頼を受け取る前に起動に失敗しました。";
pub(crate) const UNCONFIRMED: &str =
    "Worker が依頼を受け取ったか不明です。二重実行を避けるため、再送せず委任先を確認してください。";

pub(crate) fn mark_unconfirmed(db: &Store, did: i64) -> Result<()> {
    db.exec("UPDATE items SET state='waiting',reason=?1,revision=revision+1,updated=?2
        WHERE state='working' AND id=(SELECT item FROM dispatches WHERE id=?3)
        AND NOT EXISTS(SELECT 1 FROM dispatches d WHERE d.item=items.id AND d.id<>?3
            AND d.state IN ('running','waiting') AND d.ended IS NULL)",
        params![UNCONFIRMED,now(),did])?;
    Ok(())
}

// A final report can prove completion before the provider acknowledges
// input. A late acknowledgment must not reopen the task or its dependents.
pub(super) fn accept(db:&Store,c:&V,mid:i64)->Result<bool>{
    let d=db.one("SELECT d.* FROM dispatches d JOIN worker_inputs i ON d.id=i.dispatch
        WHERE i.message=?1 AND d.worker=?2 AND d.item=?3 AND json_extract(d.start_facts,'$.closing') IS NULL
        AND d.id=(SELECT max(id) FROM dispatches WHERE worker=?2)",params![mid,c["id"],c["item"]])?;
    helpers::accept_custody(db,c,&d)?;
    if d["ended"].is_number() && d["explicit_message"].is_number(){
        db.exec("UPDATE dispatches SET ready=coalesce(ready,?),start_facts=json_remove(start_facts,'$.launchUnknown')
            WHERE id=?",params![now(),d["id"]])?;
        return Ok(false);
    }
    ensure!(db.exec("UPDATE dispatches SET ready=?,start_issue=NULL,start_facts=json_remove(start_facts,'$.launchUnknown')
        WHERE id=? AND state='running' AND ended IS NULL AND ready IS NULL",
        params![now(),d["id"]])?==1,"Worker の起動状態が変わりました");
    if d["start_issue"]=="unconfirmed" {
        db.exec("UPDATE items SET state='working',reason='',revision=revision+1,updated=? WHERE id=?
            AND state='waiting' AND reason=? AND NOT EXISTS(SELECT 1 FROM questions WHERE item=items.id
                AND answer IS NULL AND canceled=0)",params![now(),c["item"],UNCONFIRMED])?;
    }
    Ok(true)
}

pub(super) fn launch_unknown(db:&Store,cid:&str)->Result<bool>{
    Ok(db.has("SELECT 1 FROM dispatches WHERE worker=? AND ready IS NULL AND ended IS NULL
        AND json_extract(start_facts,'$.launchUnknown')=1",[cid])?)
}

pub(super) fn uncertain_launch(db:&Store,cid:&str,token:&str)->Result<()> {
    if db.exec("UPDATE dispatches SET start_issue='unconfirmed',
        start_facts=json_set(coalesce(start_facts,'{}'),'$.launchUnknown',1,'$.unknown',1)
        WHERE worker=?1 AND ready IS NULL AND ended IS NULL AND state='running'
        AND EXISTS(SELECT 1 FROM chats WHERE id=?1 AND token=?2 AND address IS NULL)
        AND json_extract(start_facts,'$.launchUnknown') IS NULL AND json_extract(start_facts,'$.closing') IS NULL",params![cid,token])?==1 {
        let d=db.one("SELECT id FROM dispatches WHERE worker=? AND ended IS NULL ORDER BY id DESC LIMIT 1",[cid])?;
        mark_unconfirmed(db,d.n("id"))?;
    }
    Ok(())
}

pub fn readiness(db: &Store, result: &mut V) -> Result<()> {
    let did = result.n("dispatchId");
    let id = result.s("chat").to_owned();
    // The timeout covers setup and the first submission, not generation.
    // A write outstanding at the deadline is observed in the background.
    let bound = Instant::now() + Duration::from_millis(result.n("timeoutMs").max(1) as u64);
    let mut delay = 12;
    loop {
        let mut d=db.one("SELECT d.state,d.deadline,d.ready,d.start_issue,d.summary,c.address FROM dispatches d JOIN chats c ON c.id=d.worker WHERE d.id=? AND c.id=?",params![did,id])?;
        if d["ready"].is_number()
            || d["start_issue"] == "unconfirmed"
            || d["state"] != "running"
            || now() >= d.n("deadline")
            || Instant::now() >= bound
        {
            if d["ready"].is_null() && d["state"] == "running" {
                // The provider write was attempted. Only a positive submission
                // receipt may settle it, even after our RPC stops waiting.
                db.tx(true, || {
                if db.exec(
                    "UPDATE dispatches SET start_issue='unconfirmed',start_facts=json_set(start_facts,'$.unknown',1)
                     WHERE id=?1 AND worker=?2 AND ready IS NULL AND state='running'
                     AND json_extract(start_facts,'$.closing') IS NULL
                     AND EXISTS(SELECT 1 FROM messages m JOIN timings t ON m.id=t.message
                     WHERE m.chat=?2 AND m.item=dispatches.item AND m.purpose='worker'
                     AND m.delivery='running' AND t.dispatch_failure='unconfirmed')",
                    params![did, id],
                )? == 1 {
                    mark_unconfirmed(db,did)?;
                }
                Ok(())
                })?;
                d=db.one("SELECT d.state,d.deadline,d.ready,d.start_issue,d.summary,c.address FROM dispatches d JOIN chats c ON c.id=d.worker WHERE d.id=? AND c.id=?",params![did,id])?;
            }
            result["state"] = if d["ready"].is_number() {
                json!("ready")
            } else if matches!(d.s("state"), "waiting" | "running")
                && d["start_issue"] == "unconfirmed"
            {
                json!("outcome_unknown")
            } else if d["state"] != "running" {
                d["state"].clone()
            } else {
                json!("starting")
            };
            if d["start_issue"].is_string() {
                result["failedStage"] = json!(if d["start_issue"] == "transport" {
                    "agent_starting"
                } else {
                    "dispatch_input"
                });
                result["lastError"] = if d["state"] == "running" {
                    json!(UNCONFIRMED)
                } else {
                    d["summary"].clone()
                };
            }
            result["terminal"] = d["address"].clone();
            result["setup"] = setup::receipt(db, &id)?;
            if d["ready"].is_null() && matches!(result["setup"].s("state"),"failed"|"spawn_failed") {
                result["failedStage"]=json!("setup");
            } else if launch_unknown(db,&id)? {
                result["failedStage"]=json!("agent_starting");
            }
            return Ok(());
        }
        thread::sleep(
            Duration::from_millis(delay).min(bound.saturating_duration_since(Instant::now())),
        );
        delay = (delay + 4).min(70);
    }
}
