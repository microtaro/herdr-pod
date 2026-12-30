//! Resolve ownership, placement and retry preferences before launching an hc
//! terminal. A timeout is for launch readiness, never the model's answer.
use super::*;
pub(crate) mod rest;

const START_TIMEOUT_MS: i64 = 60_000;

fn timeout(p: &V) -> Result<i64> {
    if p["timeoutMs"].is_null() {
        return Ok(START_TIMEOUT_MS);
    }
    let n = p["timeoutMs"]
        .as_i64()
        .context("起動待ちはミリ秒で指定してください")?;
    ensure!(n <= i32::MAX as i64 - 50_000, "起動待ち時間が長すぎます");
    Ok(if n > 0 { n } else { START_TIMEOUT_MS })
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
                params![now() + START_TIMEOUT_MS, c["id"], m["item"]],
            )? == 1,
        "委任先が変わりました。最新の Worker を確認してください"
    );
    Ok(())
}
pub fn start(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    timeout(p)?;
    if p["from"].is_null() && p["spec"].is_null() && p["task"].is_null() {
        return work::change(db, "worker.start", p, None, fx);
    }
    let caller = db.chat(p.field("chat", 128)?)?;
    db.ready(&caller)?;
    let mut args = p.clone();
    args["workerTask"] = json!(true);
    let mut created = false;
    let mut run = p["run"].as_i64();
    let mut owner = caller.clone();
    if caller["kind"] == "worker" {
        let creator=db.one("SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.worker=? AND d.state='running' ORDER BY d.id DESC LIMIT 1",[caller.s("id")])?;
        ensure!(
            creator.n("depth") < max_depth(db)?
                && (run.is_none() || creator["run"] == run.unwrap()),
            "親の計画か Worker の階層を確認してください"
        );
        run = creator["run"].as_i64();
        args["parent"] = creator["item"].clone();
        while owner["kind"] == "worker" {
            owner = db.chat(owner.s("parent"))?;
        }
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
        let input = json!({"chat":owner["id"],"run":rid,"spec":p["spec"],"title":p["title"],"description":p["body"],"parent":args["parent"],"deps":p["deps"],"displayName":p["taskDisplayName"],"workerTask":true});
        args["item"] = work::change(db, "item.add", &input, None, fx)?["item"].clone();
    } else {
        let task = db.one("SELECT * FROM task_list WHERE id=?", [args.n("item")])?;
        ensure!(run.is_none() || p["run"] == task["run"], "計画が違います");
        run = task["run"].as_i64();
        ensure!(
            p["deps"].is_null() && p["parent"].is_null(),
            "既存タスクの依存関係は変更できません"
        );
        ensure!(
            task["status"] == "ready"
                || !p["retryOf"].is_null()
                || (task["run"].is_null() && task["status"] == "dispatched"),
            "この仕事は開始できません"
        );
    }
    if let Some(prior) = p["retryOf"].as_i64() {
        let prev=db.one("SELECT d.*,c.agent,c.agent_effort,c.model FROM dispatches d JOIN chats c ON c.id=d.worker WHERE d.id=? AND d.item=? AND d.parent=? AND d.state IN ('failed','stopped','abandoned','quota')",params![prior,args["item"],caller["id"]]).context("この仕事で失敗または停止した Worker を選んでください")?;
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
        if args["agent"].is_null() {
            args["agent"] = prev["agent"].clone();
        }
        if args["agent"] == prev["agent"] && args["model"].is_null() && args["effort"].is_null() {
            args["model"] = prev["model"].clone();
            args["effort"] = prev["agent_effort"].clone();
        }
        if args["worktree"].is_null() {
            args["worktree"] = json!(format!("id:{}", prev.s("worker")));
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
            [
                "worktree",
                "agent",
                "model",
                "effort",
                "repo",
                "baseBranch",
                "retryOf"
            ]
            .iter()
            .all(|k| p[k].is_null()),
            "既存端末には起動設定を指定できません"
        );
        args["reuse"] = id;
        args["worktree"] = json!("current");
    }
    if args["worktree"].is_null() {
        args["worktree"] = json!("current");
    }
    let mut out = work::change(db, "worker.start", &args, None, fx)?;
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
          AND worker=?2 AND state='failed' AND process_failed=0 AND explicit_message IS NULL",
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
        json!({(DEPTH):depth(&raw[DEPTH]).unwrap_or(4),(RELEASE):raw[RELEASE].as_bool().unwrap_or(true)}),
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
        let mut settings = preferences(db)?;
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
    ensure!(
        models::valid_effort(input.s("agent"), p.s("effort")),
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
    let origin = items::worker_origin(db, p, parent.s("bot"))?;
    let origin_id = origin.as_ref().map(|(id, _)| *id);
    let permission = provider::settings(parent, bot, &V::Null)["permission"].clone();
    ensure!(
        provider::permits(input.s("agent"), permission.as_str().unwrap_or("")),
        "委任元の権限を維持できる Agent を選んでください"
    );
    let (cwd, branch) = placement(db, parent, input, p)?;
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
    if permission != bot["permission"] {
        let existing = provider::settings(&db.chat(&cid)?, bot, &V::Null);
        if existing["permission"] != "read"
            && (existing["permission"] != "ask" || permission == "read")
        {
            db.exec(
                "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
                params![format!("chat.permission/{cid}"), permission],
            )?;
        }
    }
    if !p["effort"].is_null() {
        db.exec(
            "UPDATE chats SET agent_effort=? WHERE id=?",
            params![p["effort"], cid],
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
    db.exec("INSERT INTO dispatches(item,worker,parent,origin,created,state,worktree,branch,base_branch,placement,retry_of,origin_item,question_link,deadline,setup,label,comment,depth,brief,recipient) VALUES(?,?,?,?,?,'running',?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![id,cid,parent["id"],input["origin"],started,cwd,branch,p["baseBranch"],p["worktree"].as_str().unwrap_or("new-child"),p["retryOf"],origin_id,V::Null,started+timeout,p["setup"],title,p["comment"],depth,body,cid])?;
    let did = db.last();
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
    let repo = p["repo"].as_str().unwrap_or(input.s("project"));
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
    db.exec(
        "UPDATE dispatches SET start_facts=? WHERE id=?",
        params![
            json!({"reused":p["reuse"].is_string(),"setup":setup["state"],"options":options}),
            did
        ],
    )?;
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
pub(crate) const UNCONFIRMED: &str =
    "Worker が依頼を受け取ったか不明です。二重実行を避けるため、再送せず委任先を確認してください。";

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
            || d["state"] != "running"
            || now() >= d.n("deadline")
            || Instant::now() >= bound
        {
            if d["ready"].is_null() && d["state"] == "running" {
                // The provider write was attempted. Only a positive submission
                // receipt may settle it, even after our RPC stops waiting.
                db.exec(
                    "UPDATE dispatches SET start_issue='unconfirmed',start_facts=json_set(start_facts,'$.unknown',1)
                     WHERE id=?1 AND worker=?2 AND ready IS NULL AND state='running'
                     AND EXISTS(SELECT 1 FROM messages m JOIN timings t ON m.id=t.message
                     WHERE m.chat=?2 AND m.item=dispatches.item AND m.purpose='worker'
                     AND m.delivery='running' AND t.dispatch_failure='unconfirmed')",
                    params![did, id],
                )?;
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
            return Ok(());
        }
        thread::sleep(
            Duration::from_millis(delay).min(bound.saturating_duration_since(Instant::now())),
        );
        delay = (delay + 4).min(70);
    }
}
