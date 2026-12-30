use super::*;
#[test]
#[cfg(unix)]
fn audit_worker_proposal_destination() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let make = |name: &str| -> Result<PathBuf> {
        let root = db.root.join(name);
        fs::create_dir(&root)?;
        let git = |args: &[&str]| -> Result<()> {
            let out = std::process::Command::new("/usr/bin/git")
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "user.name=audit",
                    "-c",
                    "user.email=audit@example.invalid",
                    "-c",
                    "commit.gpgSign=false",
                ])
                .args(args)
                .env_clear()
                .env("HOME", &db.root)
                .env("PATH", "/usr/bin:/bin")
                .current_dir(&root)
                .output()?;
            ensure!(
                out.status.success(),
                "git {}",
                String::from_utf8_lossy(&out.stderr)
            );
            Ok(())
        };
        git(&["init", "-q", "-b", "main"])?;
        fs::write(root.join("marker"), name)?;
        git(&["add", "marker"])?;
        git(&["commit", "-q", "-m", "fixture"])?;
        Ok(root)
    };
    let a = make("alpha")?;
    let b = make("beta")?;
    let bot = lab.a.s("bot");
    db.call(
        "bot.controls",
        &json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":{"projectId":a}}),
    )?;
    db.exec(
        "INSERT INTO settings(name,value) VALUES(?,'ask')",
        [format!("chat.permission/{}", lab.a.s("chat"))],
    )?;
    let mut actor = db.chat(lab.a.s("chat"))?;
    actor["origin"] = lab.post(&actor, "beta")?["id"].clone();
    actor["author"] = json!("owner");
    for approve in [false, true] {
        let mut fx = Effects::default();
        let task = lab.work(
            "item.add",
            json!({"chat":actor["id"],"title":"test"}),
            &mut fx,
        )?;
        let item = task.n("item");
        let args = json!({"item":item,"title":"test","body":"test","agent":"codex","worktree":"new-child","repo":b});
        let started = if approve {
            let proposal = db.tx(true, || {
                work::change(db, "worker.start", &args, Some(&actor), &mut fx)
            })?;
            assert!(!proposal.yes("auto"));
            let req = proposal.n("request");
            let saved = db.one(
                "SELECT project,placement_args FROM requests WHERE id=?",
                [req],
            )?;
            let options: V = serde_json::from_str(saved.s("placement_args"))?;
            println!(
                "proposal saved: project={} has_repo={}",
                Path::new(saved.s("project"))
                    .file_name()
                    .unwrap()
                    .to_string_lossy(),
                options.get("repo").is_some()
            );
            let row = db.one("SELECT revision FROM items WHERE id=?", [item])?;
            lab.work(
                "worker.start",
                json!({"item":item,"request":req,"revision":row["revision"]}),
                &mut fx,
            )?
        } else {
            lab.work("worker.start", args, &mut fx)?
        };
        assert_eq!(db.chat(started.s("chat"))?["permission_choice"], "ask");
        let rows = call_owner(
            db,
            "orchestration.sessionWorkers",
            json!({"session":actor["id"]}),
        )?;
        let row = &rows["workers"][0];
        assert_eq!(row["chatSessionId"], started["chat"]);
        let log = call_owner(
            db,
            "orchestration.workerTranscript",
            json!({"dispatch":row["dispatchId"]}),
        )?;
        assert_eq!(log["chatSessionId"], started["chat"]);
        assert!(log["chatTranscript"]["messages"].is_array());
        let cwd = PathBuf::from(db.chat(started.s("chat"))?.s("cwd"));
        let actual = fs::read_to_string(cwd.join("marker"))?;
        println!(
            "route={} requested=beta selected={actual}",
            if approve { "owner-approval" } else { "direct" }
        );
        assert_eq!(actual, "beta");
    }
    let closed_root = db.root.join("worktrees");
    assert!(workers::gone(
        db,
        closed_root.join("deleted").to_str().unwrap()
    ));
    assert!(!workers::gone(
        db,
        db.root
            .join("temporarily-offline/missing")
            .to_str()
            .unwrap()
    ));
    let g = make("gamma")?;
    for (root, name) in [(&a, "api"), (&b, "shared")] {
        let s = root.join(".agents/skills").join(name);
        fs::create_dir_all(&s)?;
        fs::write(
            s.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: Sample\n---\n"),
        )?;
    }
    db.call(
        "bot.controls",
        &json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":{"skillProjects":[a,b]}}),
    )?;
    let profile = db.profile(db.bot(bot)?)?;
    assert_eq!(profile["project"], json!(a));
    assert_eq!(profile["skillProjects"], json!([a, b]));
    assert!(
        Path::new(profile.s("home"))
            .join("skills/shared/SKILL.md")
            .is_file()
    );
    let state = call_owner(
        db,
        "bots.skillProjects.scan",
        json!({"botId":bot,"repoIds":[a,b]}),
    )?;
    assert_eq!(state["projects"][1]["skills"][0]["name"], "shared");
    db.call(
        "bot.controls",
        &json!({"bot":bot,"revision":profile["revision"],"updates":{"skillProjects":[a]}}),
    )?;
    assert!(
        !Path::new(profile.s("home"))
            .join("skills/shared/SKILL.md")
            .exists()
    );
    let change_root = |path: &Path| {
        db.call(
            "bot.controls",
            &json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":{"projectId":path}}),
        )
    };
    change_root(&b)?;
    let moved = db.profile(db.bot(bot)?)?;
    assert_eq!(moved["project"], json!(b));
    assert_eq!(moved["skillProjects"], json!([a]));
    assert!(
        Path::new(moved.s("home"))
            .join("skills/api/SKILL.md")
            .is_file()
    );
    assert!(
        db.call(
            "skill.link",
            &json!({"bot":bot,"name":"api","link":false,
        "revision":moved["revision"],"source":a.join(".agents/skills/api")})
        )
        .is_err()
    );
    let individual = |link| {
        db.call(
            "skill.link",
            &json!({"bot":bot,"revision":db.bot(bot)?["revision"],
            "link":link,"name":"shared","source":b.join(".agents/skills/shared")}),
        )
    };
    individual(true)?;
    assert!(change_root(&a).is_err());
    individual(false)?;
    change_root(&a)?;
    fs::write(a.join("rules.md"), "use project rule")?;
    let mut settings =
        json!({"root":a,"revision":0,"instructionsPath":"../beta/marker","members":[{"path":a}]});
    assert!(db.call("project.save", &settings).is_err());
    std::os::unix::fs::symlink(b.join("marker"), a.join("redirect"))?;
    settings["instructionsPath"] = json!("redirect");
    assert!(db.call("project.save", &settings).is_err());
    let data = db.call(
        "project.save",
        &json!({"root":a,"revision":0,"instructionsPath":"rules.md","members":[{"path":a},{"path":b},{"path":g}]}),
    )?;
    assert_eq!(data["members"][2]["name"], "gamma");
    let proposal = projects::proposal(
        db,
        &db.bot(bot)?,
        &actor,
        a.to_str().unwrap(),
        &json!({"worktree":"new-top-level","repo":"beta"}),
    )?;
    assert_eq!(proposal["repo"], json!(b));
    assert!(!proposal.yes("outside"));
    let task=db.call("project.task",&json!({"root":a,"revision":1,"bot":bot,"branch":"shared-audit","members":[{"path":a},{"path":b}]}))?;
    let folder = Path::new(task.s("path"));
    assert_eq!(fs::read_to_string(folder.join("beta/marker"))?, "beta");
    assert!(!folder.join("gamma").exists());
    assert_eq!(db.chat(task.s("chat"))?["cwd"], task["path"]);
    let original = db.bot(bot)?;
    let task_chat = task.s("chat");
    assert_eq!(db.chat(task_chat)?["kind"], "chat");
    for (agent, model, effort) in [
        ("codex", "gpt-6.2-astra", "low"),
        ("claude", "sonnet", "medium"),
        ("agy", "gemini-4-neon-high", ""),
    ] {
        db.call(
            "chat.configure",
            &json!({
                "chat":task_chat, "agent":agent, "model":model, "effort":effort,
                "expected":compose_expected(db,task_chat)?
            }),
        )?;
        let chat = db.chat(task_chat)?;
        let cfg = provider::settings(&chat, &db.bot(bot)?, &V::Null);
        assert_eq!(cfg["model"], model);
        assert_eq!(cfg["effort"], effort);
        assert_eq!(cfg["cwd"], task["path"]);
        assert_eq!(db.bot(bot)?, original);
    }
    let guide = projects::context(db, &db.bot(bot)?, &db.chat(task.s("chat"))?)?;
    assert!(guide.contains(folder.join("beta").to_str().unwrap()));
    assert!(!guide.contains(b.to_str().unwrap()));
    assert!(
        guide.contains("use project rule") && guide.contains("beta") && !guide.contains("gamma")
    );
    assert!(
        db.call(
            "project.task",
            &json!({"root":a,"revision":1,"branch":"bad","members":[{"path":b}]})
        )
        .is_err()
    );
    db.call(
        "project.save",
        &json!({"root":a,"revision":1,"members":[{"path":a},{"path":g}]}),
    )?;
    assert!(projects::check_proposal(db, &db.bot(bot)?, &actor, &proposal).is_err());
    assert!(folder.join("beta/marker").is_file());
    assert!(
        db.call(
            "project.task",
            &json!({"root":a,"revision":2,"branch":"orphan","members":[{"path":a},{"path":b}]})
        )
        .is_err()
    );
    let invalid_bot=db.call("project.task",&json!({"root":a,"revision":2,"bot":"invalid","branch":"orphan","members":[{"path":a},{"path":g}]}));
    assert!(invalid_bot.is_err());
    assert!(!db.has("SELECT 1 FROM task_folders WHERE branch='orphan'", [])?);
    for dir in [&a, &g] {
        assert!(workers::git(dir, &["rev-parse", "--verify", "refs/heads/orphan"]).is_err());
    }
    let ordinary = db.root.join("notes");
    fs::create_dir_all(&ordinary)?;
    let mut live =
        json!({"root":ordinary,"revision":0,"branch":"plain","members":[{"path":ordinary}]});
    assert!(db.call("project.task", &live).is_err());
    live["previewLive"] = json!(true);
    assert!(db.call("project.task", &live)?.yes("confirmLive"));
    live["members"][0]["live"] = json!(true);
    let plain = db.call("project.task", &live)?;
    fs::write(Path::new(plain.s("path")).join("notes/example"), "shared")?;
    assert_eq!(fs::read_to_string(ordinary.join("example"))?, "shared");
    Ok(())
}
#[test]
fn chat_deletion_schedule_and_offer() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let cid = db.call("chat.new", &json!({"bot":bot,"title":"another"}))?["chat"].clone();
    let offer = call_owner(
        db,
        "bots.createOffer",
        json!({"callerSessionId":cid,"name":"Haru","purpose":"review"}),
    )?;
    let info = json!({"name":"Haru","fromOffer":{"botId":bot,"offerId":offer["offerId"]}});
    let a = db.call("bot.save", &info)?;
    let b = db.call("bot.save", &info)?;
    assert_eq!(a["bot"], b["bot"]);
    let s = db.call("snapshot", &json!({"chat":cid}))?;
    assert_eq!(
        s["messages"][0]["card"]["botOffer"]["answer"]["chat"],
        a["chat"]
    );
    let id = schedule::save(
        db,
        &json!({"chat":cid,"title":"test","days":"daily","at":"09:00","prompt":"check"}),
    )?;
    let p = json!({"chat":cid,"bot":bot,"confirm":true});
    assert!(db.call("chat.close", &p).is_err());
    assert!(
        db.call("chat.batch-close", &json!({"chatIds":[cid]}))
            .is_err()
    );
    assert!(db.call("chat.delete", &p).is_err());
    db.exec("DELETE FROM schedules WHERE id=?", [id])?;
    db.call("chat.delete", &p)?;
    assert!(db.chat(cid.as_str().unwrap()).is_err());
    assert!(db.chat(a.s("chat")).is_ok());
    assert!(
        db.call(
            "chat.delete",
            &json!({"bot":bot,"chat":lab.a["chat"],"confirm":true})
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn proposal_answer_is_private_and_idempotent() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = db.chat(lab.a.s("chat"))?;
    let offer = catalog::propose(db, &chat, &json!({"name":"Hana","purpose":"review"}))?;
    let mut fx = Effects::default();
    let mut p =
        json!({"botId":"wrong","offerId":offer["offerId"],"sessionId":chat["id"],"text":"Dismiss"});
    assert!(catalog::answer(db, &p, &mut fx).is_err());
    p["botId"] = chat["bot"].clone();
    assert!(catalog::answer(db, &p, &mut fx)?.yes("sent"));
    assert!(catalog::answer(db, &p, &mut fx)?.yes("duplicate"));
    assert_eq!(fx.wake, vec![chat.s("id")]);
    assert!(db.has("SELECT 1 FROM messages WHERE chat=? AND body='Dismiss' AND purpose='offer-answer' AND delivery='queued' AND steer=0",[chat.s("id")])?);
    assert!(
        db.call("bot.save", &json!({"fromOffer":p,"name":"Hana"}))
            .is_err()
    );
    Ok(())
}

#[test]
fn project_automation_no_bot() -> Result<()> {
    let root = env::temp_dir().join(uid());
    let db = Store::open(&root)?;
    let params = json!({"workspace":root,"workspaceMode":"existing","agentId":"claude","name":"sample","dtstart":1,"prompt":"dry","rrule":"FREQ=DAILY;BYHOUR=9","enabled":false,"destination":{"selector":{"kind":"self"}}});
    let job = call_owner(&db, "automation.create", params)?;
    let s = db.call("snapshot", &json!({}))?;
    assert_eq!(s["bots"], json!([]));
    assert_eq!(s["chats"], json!([]));
    let row = db.one("SELECT * FROM schedules WHERE id=?", [job.n("job")])?;
    assert!(!row.yes("enabled"));
    let chat = jobs::destination(&db, &row, &db.chat(row.s("chat"))?)?;
    assert_eq!(db.chat(&chat)?["cwd"], json!(root));
    let set = |mode| {
        call_owner(
            &db,
            "automation.update",
            json!({
                "id":job.n("job").to_string(),
                "updates":{"reuseSession":true,"launchSetupPatch":{"choices":{"permissionMode":mode}}}
            }),
        )
    };
    let next = || -> Result<V> {
        let row = db.one("SELECT * FROM schedules WHERE id=?", [job.n("job")])?;
        let id = jobs::destination(&db, &row, &db.chat(row.s("chat"))?)?;
        db.chat(&id)
    };
    let mode = |chat: &V| -> Result<V> {
        Ok(provider::settings(chat, &db.bot(chat.s("bot"))?, &V::Null)["permission"].clone())
    };
    assert!(set("wrong").is_err());
    set("ask")?;
    let ask = next()?;
    assert_eq!(mode(&ask)?, "ask");
    db.exec(
        "INSERT INTO executions(job,chat,slot,created,prompt) VALUES(?,?,?,?,?)",
        params![job.n("job"), ask["id"], "test", now(), "test"],
    )?;
    assert_eq!(next()?["id"], ask["id"]);
    set("read")?;
    let read = next()?;
    assert_ne!(read["id"], ask["id"]);
    assert_eq!(mode(&read)?, "read");
    assert_eq!(mode(&ask)?, "ask");
    set("full-access")?;
    assert_eq!(mode(&next()?)?, "full-access");
    assert_eq!(mode(&db.chat(&chat)?)?, "standard");
    drop(db);
    fs::remove_dir_all(&root)?;
    Ok(())
}
#[test]
fn queue_and_chat_destination() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let cid = db.call("chat.new", &json!({"bot":bot,"title":"another"}))?["chat"].clone();
    let c = db.chat(cid.as_str().unwrap())?;
    let a = lab.post(&c, "a")?;
    let b = lab.post(&c, "b")?;
    db.call(
        "chat.queue",
        &json!({"chat":cid,"id":b["id"],"action":"up","expected":"b"}),
    )?;
    db.call(
        "chat.queue",
        &json!({"chat":cid,"id":b["id"],"action":"edit","expected":"b","body":"c"}),
    )?;
    let view = db.call("snapshot", &json!({"chat":cid}))?;
    assert_eq!(view["messages"][0]["body"], "c");
    for (m, s) in [(&a, "a"), (&b, "c")] {
        db.call(
            "chat.queue",
            &json!({"chat":cid,"id":m["id"],"action":"cancel","expected":s}),
        )?;
    }
    let item = lab.work(
        "item.add",
        json!({"chat":cid,"title":"check"}),
        &mut Effects::default(),
    )?;
    let args = json!({"item":item["item"]});
    assert_eq!(
        call_owner(db, "bots.items.chatOpenTarget", args.clone())?["sessionId"],
        cid
    );
    db.exec("UPDATE items SET state='done' WHERE id=?", [item.n("item")])?;
    db.call("chat.close", &json!({"chat":cid}))?;
    assert_eq!(
        call_owner(db, "bots.items.chatOpenTarget", args)?["sessionId"],
        lab.a["chat"]
    );
    Ok(())
}
#[test]
fn modes_defaults_and_http() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = db.call("bot.save", &json!({"name":"Test","agent":"codex"}))?;
    let id = bot.s("bot");
    let b = db.bot(id)?;
    assert_eq!(b["follow"], "inherit");
    let job = db.one(
        "SELECT s.* FROM schedules s JOIN look_policy l ON l.job=s.id WHERE l.bot=?",
        [id],
    )?;
    assert!(job.yes("enabled"));
    let t = now();
    assert!(look::due(db, &job, t)?.is_none());
    db.add(bot.s("chat"), "owner", "start", false, &json!({}))?;
    assert!(look::due(db, &job, t + 3 * 3600000)?.is_none());
    assert!((5..=100).any(|h| look::due(db, &job, t + h * 3600000).unwrap().is_some()));
    for mode in ["ask", "auto", "full-access", "ask"] {
        db.call(
            "bot.controls",
            &json!({"bot":id,"revision":db.bot(id)?["revision"],"updates":{"permission":mode}}),
        )?;
        let b = db.bot(id)?;
        assert_eq!(b["permission"], mode);
        assert_eq!(
            provider::settings(&db.chat(bot.s("chat"))?, &b, &json!({"purpose":"look"}))["permission"],
            "read"
        );
    }
    let config = json!({"name":"web","url":"https://example.invalid/mcp","transport":"http","headers":[{"key":"Authorization","value":"local-secret"}]});
    let res = call_owner(db, "bots.tools.add", json!({"botId":id,"config":config}))?;
    assert!(!res.to_string().contains("local-secret"));
    assert_eq!(
        mcp::info(db, &json!({"bot":id}), "bots.tools.list")?["problems"],
        json!([])
    );
    assert_eq!(
        mcp::resolve(db, &db.bot(id)?)?["web"]["headers"]["authorization"],
        "local-secret"
    );
    let cfg = json!({"botId":id,"name":"web"});
    let edit = call_owner(db, "bots.tools.details", cfg)?;
    assert!(!edit.to_string().contains("local-secret"));
    let mut updated = edit["server"].clone();
    updated["headers"][0]["keep"] = json!(true);
    call_owner(
        db,
        "bots.tools.update",
        json!({"botId":id,"name":"web","version":edit["version"],"config":updated}),
    )?;
    let mut host = json!({"project":db.root,"servers":{"docs":{"url":"https://docs.example.invalid/mcp","headers":[{"key":"X-Test","value":"scoped"}]}}});
    host["confirm"] = db.call("host.tools", &host)?["confirm"].clone();
    db.call("host.tools", &host)?;
    let mut viewer = db.bot(id)?;
    viewer["host_mcp"] = json!(true);
    assert!(mcp::resolve(db, &viewer)?["docs"].is_null());
    viewer["project"] = json!(db.root);
    assert!(mcp::resolve(db, &viewer)?["docs"]["url"].is_string());
    assert_eq!(
        mcp::resolve(db, &viewer)?["docs"]["headers"]["x-test"],
        "scoped"
    );
    Ok(())
}
