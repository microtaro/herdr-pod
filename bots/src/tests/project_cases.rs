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
        catalog::linked_folder(db,&profile)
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
        !catalog::linked_folder(db,&profile)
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
        catalog::linked_folder(db,&moved)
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
    db.conn.execute_batch("CREATE TEMP TRIGGER fail_dismiss BEFORE INSERT ON messages WHEN NEW.purpose='offer-answer'
        BEGIN SELECT RAISE(ABORT,'full'); END")?;
    assert!(!catalog::answer(db,&p,&mut fx)?.yes("sent"));
    assert!(fx.wake.is_empty());
    db.conn.execute_batch("DROP TRIGGER fail_dismiss")?;
    assert!(catalog::answer(db, &p, &mut fx)?.yes("sent"));
    assert!(catalog::answer(db, &p, &mut fx)?.yes("duplicate"));
    assert_eq!(fx.wake, vec![chat.s("id")]);
    assert!(db.has("SELECT 1 FROM messages WHERE chat=? AND body='Dismiss' AND purpose='offer-answer' AND delivery='queued' AND steer=0",[chat.s("id")])?);
    assert!(
        db.call("bot.save", &json!({"fromOffer":p,"name":"Hana"}))
            .is_err()
    );
    let snapshot=db.call("snapshot",&lab.a)?;
    let card=&snapshot["messages"][0]["card"]["botOffer"];
    assert!(card.yes("dismissed") && card["answer"].is_null());
    let create=json!({"fromOffer":{"botId":chat["bot"],"offerId":offer["offerId"]},
        "name":"Hana","shared":false,"agent":"codex"});
    let first=db.call("bot.save",&create)?;
    assert_eq!(db.call("bot.save",&create)?["bot"],first["bot"]);
    assert!(catalog::answer(db,&p,&mut fx).is_err());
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

#[test]
fn project_admission_and_environment() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let create = |name: &str| {
        db.call(
            "project.create",
            &json!({"parent":db.root,"name":name,"kind":"folder"}),
        )
    };
    for name in ["", "..", "one/two", "one\\two"] {
        assert!(create(name).is_err());
    }
    let first = create("workspace")?;
    let root = first["project"].s("root");
    let again = create("workspace")?;
    assert!(again.yes("existing"));
    assert_eq!(first["project"]["id"], again["project"]["id"]);
    let project = &again["project"];
    assert!(
        db.call(
            "project.remove",
            &json!({"root":root,"revision":1,"expectedEnvironment":"elsewhere"})
        )
        .is_err()
    );
    let bot = lab.a.s("bot");
    let bind = |updates: V| {
        db.call(
            "bot.controls",
            &json!({"bot":bot,"updates":updates,"revision":db.bot(bot)?["revision"]}),
        )
    };
    bind(json!({"projectId":root}))?;
    assert!(
        db.call("project.remove", &json!({"root":root,"revision":1}))
            .is_err()
    );
    let edit = |revision: i64, mut p: V| {
        p["root"] = json!(root);
        p["revision"] = json!(revision);
        db.call("project.environment", &p)
    };
    assert!(edit(1, json!({"action":"write","changes":{"PATH":"/bad"}})).is_err());
    assert!(
        edit(
            1,
            json!({"action":"write","changes":{"HERDR_BOTS_HOME":"/bad"}})
        )
        .is_err()
    );
    assert!(
        call_local(
            db,
            "project.environment",
            json!({"root":root,"revision":1,"action":"list"}),
            Some("session")
        )
        .is_err()
    );
    let v = edit(
        1,
        json!({"action":"write","changes":{"ALPHA":"ordinary-private-1","BETA":"old"}}),
    )?;
    assert_eq!(v["project"]["revision"], 2);
    assert!(!v["project"].to_string().contains("ordinary-private-1"));
    assert!(
        !db.call("project.list", &json!({}))?
            .to_string()
            .contains("ordinary-private-1")
    );
    assert!(edit(1, json!({"action":"write","changes":{"BETA":"stale"}})).is_err());
    edit(2, json!({"action":"write","changes":{"BETA":"new"}}))?;
    let v = edit(
        3,
        json!({"action":"undo","expected":{"ALPHA":"ordinary-private-1","BETA":"old"},"changes":{"ALPHA":null,"BETA":null}}),
    )?;
    assert_eq!(v["envVars"], json!({"BETA":"new"}));
    edit(4, json!({"action":"declare","name":"DEMO"}))?;
    assert!(edit(5, json!({"action":"declare","name":"DEMO"})).is_err());
    assert!(edit(5, json!({"action":"bind","name":"DEMO","hostEnv":" "})).is_err());
    let missing = format!("TEST_MISSING_{}", uid());
    let report = edit(
        5,
        json!({"action":"bind","name":"DEMO","hostEnv":format!("  {missing}  ")}),
    )?;
    assert_eq!(report["secrets"][0]["hostEnv"], missing);
    assert_eq!(report["secrets"][0]["status"], "resolution-failed");
    assert!(!report.yes("ready"));
    assert!(bind(json!({"projectSecretGrants":["UNDECLARED"]})).is_err());
    let granted = bind(json!({"projectSecretGrants":["DEMO"]}))?;
    assert_eq!(granted["projectSecretGrants"], json!(["DEMO"]));
    let home = db.chat(lab.a.s("chat"))?;
    let plan = projects::environment::session(db, &db.bot(bot)?, &home)?;
    assert_eq!(plan["set"], json!({"BETA":"new"}));
    let mut command = std::process::Command::new("unused");
    command.env("DEMO", "private").env(&missing, "private");
    projects::environment::apply_session(&mut command, &plan);
    for key in ["DEMO", missing.as_str()] {
        assert!(command.get_envs().any(|(k, v)| k == key && v.is_none()));
    }
    assert!(
        command
            .get_envs()
            .any(|(k, v)| k == "BETA" && v.is_some_and(|s| s == "new"))
    );
    let reopened = Store::open(&db.root)?;
    let settings = reopened.call(
        "project.environment",
        &json!({"root":root,"revision":6,"action":"list"}),
    )?;
    assert_eq!(settings["envVars"], json!({"BETA":"new"}));
    assert_eq!(settings["secrets"], report["secrets"]);
    drop(reopened);
    let save = db.call(
        "project.save",
        &json!({"root":root,"members":project["members"],"name":"changed","revision":6,"icon":"A"}),
    )?;
    assert_eq!(save["id"], project["id"]);
    assert_eq!(save["members"][0]["id"], project["members"][0]["id"]);
    assert_eq!(
        edit(7, json!({"action":"list"}))?["envVars"],
        json!({"BETA":"new"})
    );
    edit(7, json!({"action":"remove","name":"DEMO"}))?;
    assert_eq!(db.profile(db.bot(bot)?)?["projectSecretGrants"], json!([]));
    bind(json!({"projectId":null}))?;
    db.call("project.remove", &json!({"root":root,"revision":8}))?;
    assert!(Path::new(root).is_dir());
    let fresh = db.call("project.register", &json!({"root":root}))?;
    assert_ne!(fresh["project"]["id"], project["id"]);
    assert_eq!(
        projects::registered_path(db, fresh["project"].s("id"))?,
        Some(PathBuf::from(root))
    );
    let stale = json!({"root":root,"revision":1,"expectedProject":project["id"]});
    assert!(db.call("project.remove", &stale).is_err());
    assert!(edit(1, json!({"action":"list","expectedProject":project["id"]})).is_err());
    assert!(
        db.call(
            "bot.controls",
            &json!({"bot":bot,"revision":db.bot(bot)?["revision"],
        "updates":{"projectId":root},"expectedProject":project["id"]})
        )
        .is_err()
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn project_folder_selection_and_includes() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("group");
    let first = root.join("alpha");
    let second = root.join("beta");
    for path in [&first, &second] {
        fs::create_dir_all(path)?;
        workers::git(path, &["init", "-q"])?;
        workers::git(
            path,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-m",
                "initial",
            ],
        )?;
    }
    fs::write(
        second.join("orca.yaml"),
        "worktree:\n  include:\n    - inside.txt\n    - escape.txt\n    - ../outside\n    - .git/HEAD\n",
    )?;
    fs::write(db.root.join("outside"), "not included")?;
    fs::create_dir(root.join("notes"))?;
    fs::write(root.join("notes/live.txt"), "shared")?;
    std::os::unix::fs::symlink(db.root.join("outside"), root.join("root-link"))?;
    fs::write(second.join("inside.txt"), "inside")?;
    std::os::unix::fs::symlink(db.root.join("outside"), second.join("escape.txt"))?;
    let scan = db.call("project.inspect", &json!({"root":root}))?;
    assert_eq!(scan["nested"], json!([first, second]));
    let registered = db.call(
        "project.register",
        &json!({"root":root,"nested":[first,second,first]}),
    )?;
    assert_eq!(
        registered["project"]["members"].as_array().unwrap().len(),
        3
    );
    let create = |members: V| {
        db.call(
            "project.task",
            &json!({"root":root,"revision":1,"branch":"selected","members":members}),
        )
    };
    for members in [
        json!([]),
        json!([{"path":first}]),
        json!([{"path":root,"live":true}]),
        json!([{"path":root,"live":true},{"path":second},{"path":second}]),
    ] {
        assert!(create(members).is_err());
    }
    let task = create(json!([{"path":root,"live":true},{"path":second}]))?;
    let workspace = Path::new(task.s("path"));
    assert!(!workspace.join("alpha").exists());
    assert!(!workspace.join("group").exists());
    assert!(!workspace.join("outside").exists());
    assert!(!workspace.join("root-link").exists());
    assert_eq!(task["linkedRootEntries"], json!(["notes/live.txt"]));
    fs::write(workspace.join("notes/live.txt"), "updated")?;
    assert_eq!(fs::read_to_string(root.join("notes/live.txt"))?, "updated");
    assert!(!workspace.join("beta/escape.txt").exists());
    assert_eq!(
        fs::read_to_string(workspace.join("beta/inside.txt"))?,
        "inside"
    );
    assert!(workspace.join(".pod-task-folder.json").is_file());
    assert!(task["members"][0]["commit"].is_string());
    fs::write(
        second.join("orca.yaml"),
        "worktree:\n  other:\n    include:\n      - inside.txt\n",
    )?;
    let another = |branch: &str| {
        db.call("project.task",&json!({"root":root,"revision":1,"branch":branch,"members":[{"path":root,"live":true},{"path":second}]}))
    };
    let task = another("include")?;
    assert!(!Path::new(task.s("path")).join("beta/inside.txt").exists());
    let orphans = || -> Result<usize> { Ok(fs::read_dir(db.root.join("tasks"))?.count()) };
    let before = orphans()?;
    let fail = second.join(".git/hooks/post-checkout");
    fs::create_dir_all(fail.parent().unwrap())?;
    fs::write(&fail, "#!/bin/sh\nexit 1\n")?;
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&fail, fs::Permissions::from_mode(0o700))?;
    workers::git(
        &second,
        &[
            "config",
            "core.hooksPath",
            fail.parent().unwrap().to_str().unwrap(),
        ],
    )?;
    assert!(another("failed-checkout").is_err());
    fs::remove_file(fail)?;
    assert_eq!(orphans()?, before);
    assert!(
        workers::git(
            &second,
            &["rev-parse", "--verify", "refs/heads/failed-checkout"]
        )
        .is_err()
    );
    db.conn.execute_batch("CREATE TEMP TABLE invalid_task(key INTEGER PRIMARY KEY);
        CREATE TEMP TABLE task_commit(key INTEGER REFERENCES invalid_task(key) DEFERRABLE INITIALLY DEFERRED);
        CREATE TEMP TRIGGER reject_commit AFTER INSERT ON task_folders BEGIN INSERT INTO task_commit VALUES(1); END;")?;
    let failed = another("failed-commit").unwrap_err();
    assert!(failed.to_string().contains("FOREIGN KEY"), "{failed:#}");
    db.conn.execute_batch("DROP TRIGGER reject_commit")?;
    assert_eq!(orphans()?, before);
    assert!(!db.has(
        "SELECT 1 FROM task_folders WHERE branch='failed-commit'",
        []
    )?);
    assert!(
        workers::git(
            &second,
            &["rev-parse", "--verify", "refs/heads/failed-commit"]
        )
        .is_err()
    );
    assert!(workers::git(&second, &["rev-parse", "--verify", "refs/heads/selected"]).is_ok());
    assert!(create(json!([{"path":root,"live":true},{"path":second}])).is_err());
    let docs = root.join("docs");
    let nested = docs.join("excluded");
    fs::create_dir_all(&nested)?;
    workers::git(&nested, &["init", "-q"])?;
    let spec=db.call("project.save",&json!({"root":root,"revision":1,"members":[{"path":root},{"path":first},{"path":docs},{"path":nested}]}))?;
    let error=db.call("project.task",&json!({"root":root,"revision":spec["revision"],"branch":"overlap","members":[{"path":root,"live":true},{"path":first},{"path":docs,"live":true}]})).unwrap_err();
    assert!(error.to_string().contains("excluded"));
    assert_eq!(orphans()?, before);
    Ok(())
}

#[test]
fn project_work_generations_and_forget() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let parent = lab.a.s("chat");
    let bot = lab.a.s("bot");
    let post = lab.post(&db.chat(parent)?, "request")?;
    let item = lab
        .work(
            "item.add",
            json!({"chat":parent,"title":"Task"}),
            &mut Effects::default(),
        )?
        .n("item");
    let worker = db.new_chat(
        &db.bot(bot)?,
        "worker",
        "worker",
        &json!({"parent":parent,"item":item}),
    )?;
    let dispatch = |state: &str, stamp: i64| -> Result<i64> {
        db.exec(
            "INSERT INTO dispatches(item,worker,parent,origin,state,created)
            VALUES(?,?,?,?,?,?)",
            params![item, worker, parent, post["id"], state, stamp],
        )?;
        Ok(db.conn.last_insert_rowid())
    };
    let first = dispatch("reported", 1000)?;
    let last = dispatch("running", 2000)?;
    db.exec("UPDATE dispatches SET pull_request=?,branch='old' WHERE id=?",params![
        json!({"repo":"example/project","branch":"old","number":52,"state":"draft","draft":true}),first])?;
    assert_eq!(
        chats::related_pull_requests(db, &db.chat(parent)?, 8)?[0]["number"],
        52
    );
    assert!(chats::related_pull_requests(db, &db.chat(lab.b.s("chat"))?, 8)?.is_empty());
    assert!(chats::related_pull_requests(db, &db.chat(parent)?, 0)?.is_empty());
    db.exec(
        "UPDATE dispatches SET pull_request=NULL WHERE id=?",
        [first],
    )?;
    let list =
        |active: bool| call_owner(db, "bots.work.list", json!({"botId":bot,"active":active}));
    let work = list(false)?;
    assert_eq!(work["items"][0]["id"], last.to_string());
    assert!(work["items"][0].yes("current"));
    assert!(!work["items"][1].yes("current"));
    assert_eq!(work["items"][1]["id"], first.to_string());
    assert_eq!(list(true)?["items"].as_array().unwrap().len(), 1);
    db.exec("UPDATE dispatches SET state='stopped' WHERE id=?", [last])?;
    for _ in 0..2 {
        let rows = list(false)?;
        assert_eq!(rows["items"].as_array().unwrap().len(), 1);
        assert!(!rows["items"][0].yes("current"));
    }
    assert!(
        call_owner(
            db,
            "bots.work.list",
            json!({"callerSessionId":parent,"botId":lab.b["bot"]})
        )
        .is_err()
    );
    assert!(!call_owner(db, "bots.work.forget", json!({}))?.yes("forgotten"));
    let forget = || call_owner(db, "bots.work.forget", json!({"callerSessionId":parent}));
    assert!(forget()?.yes("forgotten"));
    assert!(!forget()?.yes("forgotten"));
    assert_eq!(list(false)?["items"], json!([]));
    assert!(db.has(
        "SELECT 1 FROM dispatches WHERE state='reported' AND id=?",
        [first]
    )?);
    let reopened = Store::open(&db.root)?;
    assert_eq!(chats::work(&reopened, bot, false)?["items"], json!([]));
    Ok(())
}

#[test]
fn project_space_transfer_rollback() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let folder = db.root.with_extension("space");
    fs::create_dir(&folder)?;
    let result = (|| -> Result<()> {
        let original = db.new_chat(
            &db.bot(lab.a.s("bot"))?,
            "old",
            "chat",
            &json!({"cwd":folder}),
        )?;
        let first = original.as_str();
        db.exec(
            "INSERT INTO workspaces(chat,folder,goal,created,space) VALUES(?,?,'',100,'space1')",
            params![first, folder],
        )?;
        let body = json!({"bot":lab.b["bot"],"folder":folder,"space":"space1","body":"do this",
            "from":first,"fromStamp":100,
            "takeOver":{"workspace":{"name":"Space","id":"space1"},"agents":["codex"]}});
        let take = |args: &V| {
            db.tx(true, || {
                rooms::change(db, "chat.take", args, &mut Effects::default())
            })
        };
        let mut stale = body.clone();
        stale["fromStamp"] = json!(99);
        assert!(take(&stale).is_err());
        stale = body.clone();
        stale["takeOver"]["workspace"]["id"] = json!("changed");
        assert!(take(&stale).is_err());
        let queued = db.add(first, "owner", "unfinished", true, &V::Null)?;
        assert!(take(&body).is_err());
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [queued])?;
        let moved = take(&body)?;
        let recipient = moved.s("chat");
        assert!(db.has(
            "SELECT 1 FROM takeover_notes WHERE message=? AND has_goal=1",
            [moved.n("handoff")]
        )?);
        workspace::settle(db, &moved, false)?;
        assert!(!db.has("SELECT 1 FROM chats WHERE id=?", [recipient])?);
        assert!(db.has(
            "SELECT 1 FROM workspaces WHERE chat=? AND space='space1' AND created=100",
            [first]
        )?);
        let accepted = take(&body)?;
        workspace::settle(db, &accepted, true)?;
        workspace::settle(db, &moved, false)?;
        assert!(db.has(
            "SELECT 1 FROM workspaces WHERE chat=? AND previous IS NULL",
            [accepted.s("chat")]
        )?);
        Ok(())
    })();
    fs::remove_dir(folder)?;
    result
}

#[test]
fn project_mcp_scoped_switches() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("folder");
    fs::create_dir(&root)?;
    let registered = db.call("project.register", &json!({"root":root}))?;
    let project = &registered["project"];
    let bot = lab.a.s("bot");
    db.exec(
        "UPDATE bots SET project=?,host_mcp=1 WHERE id=?",
        params![root, bot],
    )?;
    let mut host = json!({"project":root,"servers":{"docs":{"url":"https://example.invalid/v1","headers":[{"key":"Authorization","value":"project-marker"}]}}});
    host["confirm"] = db.call("host.tools", &host)?["confirm"].clone();
    db.call("host.tools", &host)?;
    let before = db.bot(bot)?.n("tool_epoch");
    let mut request = json!({"action":"list","root":root,"revision":project["revision"],"expectedProject":project["id"]});
    let list = db.call("project.mcp", &request)?;
    assert!(!list.to_string().contains("project-marker"));
    assert_eq!(list["servers"][0]["detail"], "example.invalid");
    assert_eq!(list["affected"][0]["id"], bot);
    request["version"] = list["version"].clone();
    request["action"] = json!("switch");
    request["name"] = json!("docs");
    request["enabled"] = json!(false);
    let updated = db.call("project.mcp", &request)?;
    assert_eq!(updated["servers"][0]["enabled"], false);
    assert_eq!(db.bot(bot)?.n("tool_epoch"), before + 1);
    assert!(db.call("project.mcp", &request).is_err());
    assert_eq!(mcp::resolve(db, &db.bot(bot)?)?["docs"]["enabled"], false);
    assert!(mcp::resolve(db, &db.bot(lab.b.s("bot"))?)?["docs"].is_null());
    assert!(call_local(db, "project.mcp", request, Some("session")).is_err());
    Ok(())
}

#[cfg(unix)]
fn project_fixture_git(repo: &Path) -> Result<()> {
    workers::git(repo, &["init", "-q"])?;
    workers::git(
        repo,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "--allow-empty",
            "-m",
            "start",
        ],
    )?;
    Ok(())
}

#[test]
fn project_skill_filter_survives_relink() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let root = db.root.join("workspace");
    let source = db.root.join("source");
    fs::create_dir(&root)?;
    let skill = source.join(".agents/skills/data");
    fs::create_dir_all(&skill)?;
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: data\ndescription: sample\n---\n",
    )?;
    let spec = db.call(
        "project.save",
        &json!({"root":root,"members":[{"path":root}],"revision":0,
        "config":{"disabledSkills":{"data":true}}}),
    )?;
    let update = |updates: V| {
        db.call(
            "bot.controls",
            &json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":updates}),
        )
    };
    let linked = catalog::linked_folder(db,&db.bot(bot)?).join("skills/data/SKILL.md");
    update(json!({"skillProjects":[source]}))?;
    assert!(linked.is_file());
    update(json!({"projectId":spec["id"]}))?;
    assert!(!linked.is_file());
    assert!(call_owner(db, "bots.skillProjects.scan", json!({"botId":bot})).is_err());
    let scan = call_owner(
        db,
        "bots.skillProjects.scan",
        json!({"botId":bot,"projects":[]}),
    )?;
    assert_eq!(scan["projects"][0]["folder"], json!(root));
    assert_eq!(scan["projects"][1]["folder"], json!(source));
    assert_eq!(scan["projects"][1]["skills"], json!([]));
    update(json!({"projectId":null}))?;
    assert!(linked.is_file());
    #[cfg(unix)]
    {
        let root = db.root.join("parent");
        let nested = root.join("nested");
        fs::create_dir_all(&nested)?;
        for repo in [&root, &nested] {
            project_fixture_git(repo)?;
        }
        let skill = nested.join(".agents/skills/inside");
        fs::create_dir_all(&skill)?;
        fs::write(
            skill.join("SKILL.md"),
            "---\nname: inside\ndescription: nested-only\n---\n",
        )?;
        let spec = db.call(
            "project.save",
            &json!({"root":root,"revision":0,"members":[{"path":root},{"path":nested}]}),
        )?;
        update(json!({"projectId":spec["id"],"skillProjects":[nested]}))?;
        let current = db.bot(bot)?;
        let home = Path::new(current.s("home"));
        let personal = home.join("skills/manual");
        fs::create_dir_all(&personal)?;
        fs::write(
            personal.join("SKILL.md"),
            "---\nname: manual\ndescription: local-sample\n---\n",
        )?;
        let index = |chat: &str| {
            context::skills(db, &current, &db.chat(chat)?, home, "codex")
                .context("missing skill index")
        };
        let task = |name: &str, members: V| {
            db.call(
                "project.task",
                &json!({"root":root,"revision":1,"bot":bot,"branch":name,"members":members}),
            )
        };
        let one = task("root-only", json!([{"path":root}]))?;
        let both = task("include-nested", json!([{"path":root},{"path":nested}]))?;
        assert!(index(lab.a.s("chat"))?.contains("nested-only"));
        assert!(!index(one.s("chat"))?.contains("nested-only"));
        assert!(index(both.s("chat"))?.contains("nested-only"));
        assert!(index(one.s("chat"))?.contains("local-sample"));
        assert!(catalog::linked_folder(db,&current).join("skills/inside/SKILL.md").is_file());
        fs::create_dir_all(root.join(".agents/skills"))?;
        std::os::unix::fs::symlink(&skill, root.join(".agents/skills/alias"))?;
        assert!(!index(one.s("chat"))?.contains("nested-only"));
        assert!(index(both.s("chat"))?.contains("nested-only"));
    }
    Ok(())
}

#[test]
fn project_owner_guards_and_grants() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let make = |name: &str| -> Result<V> {
        let root = db.root.join(name);
        fs::create_dir(&root)?;
        let spec = db.call("project.register", &json!({"root":root}))?;
        db.call(
            "project.environment",
            &json!({"action":"declare","name":"DEMO","root":root,"revision":1}),
        )?;
        Ok(spec["project"].clone())
    };
    let a = make("left")?;
    let b = make("right")?;
    let origin = servers::identity(db)?;
    let created = db.call(
        "bot.save",
        &json!({"name":"assigned","projectId":a["id"],"project":a["root"],
        "expectedProject":a["id"],"profileCreate":true,"greet":false}),
    )?;
    assert_eq!(db.bot(created.s("bot"))?["project_id"], a["id"]);
    assert_eq!(
        catalog::listing(db, &json!({}), &created["bot"])?["bots"][0]["projectId"],
        a["id"]
    );
    let update = |changes: V| {
        call_owner(
            db,
            "bots.update",
            json!({"botId":id,"expectedVersion":db.bot(id)?["revision"],"expectedRoot":db.root,"expectedEnvironment":origin,"updates":changes}),
        )
    };
    update(json!({"projectId":a["id"],"project":a["root"]}))?;
    assert_eq!(db.bot(id)?["project_id"], a["id"]);
    let epoch = db.bot(id)?["tool_epoch"].clone();
    update(json!({"projectSecretGrants":["DEMO"]}))?;
    update(json!({"projectId":a["id"]}))?;
    assert_eq!(db.bot(id)?["tool_epoch"], epoch);
    let old = db.bot(id)?;
    assert_eq!(
        db.profile(old.clone())?["projectSecretGrants"],
        json!(["DEMO"])
    );
    let other = Lab::new()?;
    let duplicate = other.db.root.join("same-id");
    fs::create_dir(&duplicate)?;
    other.db.exec(
        "INSERT INTO bots(id,name,home,face,color,folder,project,agent,model,created)
        VALUES(?,'other',?,'A1','#b3dbf4','','','codex','',1)",
        params![id, duplicate],
    )?;
    let before = other.db.bot(id)?;
    other.db.new_chat(&before, "other", "home", &V::Null)?;
    for updates in [
        json!({"name":"wrong"}),
        json!({"project":b["root"]}),
        json!({"permissionMode":"ask"}),
    ] {
        assert!(
            call_owner(
                &other.db,
                "bots.update",
                json!({"botId":id,"expectedEnvironment":origin,"updates":updates})
            )
            .is_err()
        );
        assert!(
            call_owner(
                &other.db,
                "bots.update",
                json!({"botId":id,"expectedRoot":db.root,"updates":updates})
            )
            .is_err()
        );
    }
    assert!(!duplicate.join("SOUL.md").exists());
    for (key, bad) in [
        ("expectedEnvironment", json!(servers::identity(&other.db)?)),
        ("expectedRoot", json!(other.db.root)),
        ("expectedVersion", json!(old.n("revision") - 1)),
        ("expectedProject", a["id"].clone()),
        ("expectedProject", json!(123)),
    ] {
        let mut args = json!({"botId":id,"updates":{"project":b["root"],"name":"rejected","permissionMode":"ask"}});
        args[key] = bad;
        assert!(call_owner(db, "bots.update", args).is_err());
    }
    for bad in [
        json!({"projectId":b["id"],"project":a["root"]}),
        json!({"projectId":false}),
        json!({"project":[]}),
        json!({"expectedVersion":old["revision"]}),
        json!({"expectedProject":a["id"]}),
        json!({"projectId":null,"project":b["root"]}),
    ] {
        assert!(update(bad).is_err());
    }
    assert_eq!(Store::open(&db.root)?.bot(id)?, old);
    assert_eq!(Store::open(&other.db.root)?.bot(id)?, before);
    update(json!({"project":b["root"]}))?;
    let moved = Store::open(&db.root)?.bot(id)?;
    assert_eq!(moved["project_id"], b["id"]);
    assert_eq!(moved.n("tool_epoch"), old.n("tool_epoch") + 1);
    assert_eq!(db.profile(moved)?["projectSecretGrants"], json!([]));
    let grant = || {
        owner_params(
            db,
            "bots.update",
            json!({"botId":id,"updates":{"projectSecretGrants":[" DEMO "],"name":"unexpected"}}),
        )
    };
    let change = |revision: i64, action: &str| {
        db.call(
            "project.environment",
            &json!({"root":b["root"],
        "expectedProject":b["id"],"revision":revision,"action":action,"name":"DEMO"}),
        )
    };
    let before = db.bot(id)?;
    let args = grant()?;
    change(2, "remove")?;
    assert!(db.call("bots.update", &args).is_err());
    assert_eq!(db.bot(id)?, before);
    change(3, "declare")?;
    assert!(db.call("bots.update", &args).is_err());
    assert_eq!(db.bot(id)?, before);
    assert!(update(json!({"projectSecretGrants":[" DEMO ","DEMO"]})).is_err());
    update(json!({"projectSecretGrants":[" DEMO "]}))?;
    assert_eq!(
        db.profile(db.bot(id)?)?["projectSecretGrants"],
        json!(["DEMO"])
    );
    // Existing profiles may still carry a padded name.
    db.exec("UPDATE bots SET preferences=json_set(preferences,'$.projectSecretGrants',json(?)) WHERE id=?",
        params![json!([" DEMO "]),id])?;
    change(4, "remove")?;
    change(5, "declare")?;
    let loaded = Store::open(&db.root)?;
    assert_eq!(
        loaded.profile(loaded.bot(id)?)?["projectSecretGrants"],
        json!([])
    );
    update(json!({"projectSecretGrants":["DEMO"]}))?;
    update(json!({"projectId":null}))?;
    assert_eq!(db.profile(db.bot(id)?)?["projectSecretGrants"], json!([]));
    assert!(db.bot(id)?["project_id"].is_null());
    call_owner(
        db,
        "bots.update",
        json!({"botId":id,"updates":{"name":"legacy"}}),
    )?;
    assert_eq!(db.bot(id)?["name"], "legacy");
    Ok(())
}

#[test]
fn project_registration_replacement_and_session() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let root = db.root.join("shared");
    fs::create_dir(&root)?;
    let legacy = json!({"name":"legacy","root":root,"revision":1,"members":[{"path":root,"git":false,"name":"shared"}]});
    db.exec(
        "INSERT INTO pod_projects(root,revision,data) VALUES(?,1,?)",
        params![root, legacy],
    )?;
    let reopened = Store::open(&db.root)?;
    let spec = projects::get(&reopened, root.to_str().unwrap())?;
    assert!(spec["id"].is_string() && spec["members"][0]["id"].is_string());
    assert_eq!(
        projects::get(&Store::open(&db.root)?, root.to_str().unwrap())?,
        spec
    );
    let assign = |project: V| {
        db.call(
            "bot.controls",
            &json!({"bot":id,"revision":db.bot(id)?["revision"],"updates":{"projectId":project}}),
        )
    };
    assign(spec["id"].clone())?;
    db.exec("UPDATE bots SET host_mcp=1 WHERE id=?", [id])?;
    let task=db.call("project.task",&json!({"root":root,"revision":1,"bot":id,"branch":"before","members":[{"path":root,"live":true}]}))?;
    let old_chat = db.chat(task.s("chat"))?;
    let direct = db.chat(&db.new_chat(&db.bot(id)?, "direct", "chat", &json!({"cwd":root}))?)?;
    assert_eq!(
        projects::chat_project(db, &db.bot(id)?, &direct)?.as_deref(),
        root.to_str()
    );
    assert_eq!(db.call("project.list", &json!({}))?[0]["taskCount"], 1);
    let host = |path: V, server: &str| -> Result<()> {
        let mut cfg =
            json!({"project":path,"servers":{"docs":{"url":format!("https://{server}.invalid/")}}});
        cfg["confirm"] = db.call("host.tools", &cfg)?["confirm"].clone();
        db.call("host.tools", &cfg)?;
        Ok(())
    };
    host(V::Null, "common")?;
    host(json!(root), "before")?;
    let tools = |c: &V| mcp::for_chat(db, &db.bot(id)?, c);
    assert_eq!(tools(&old_chat)?["docs"]["url"], "https://before.invalid/");
    assign(V::Null)?;
    assert_eq!(tools(&old_chat)?["docs"]["url"], "https://common.invalid/");
    assert!(
        db.call(
            "project.remove",
            &json!({"root":root,"revision":1,"expectedTaskCount":0})
        )
        .is_err()
    );
    db.call(
        "project.remove",
        &json!({"root":root,"revision":1,"expectedTaskCount":1}),
    )?;
    // A Space can still refer to this path after its project was removed.
    db.exec(
        "INSERT INTO settings(name,value) VALUES(?,?)",
        params![
            format!("host.mcp/{}", root.display()),
            json!({"docs":{"url":"https://obsolete.invalid/"}})
        ],
    )?;
    assign(json!(root))?;
    assert_eq!(
        tools(&db.chat(lab.a.s("chat"))?)?["docs"]["url"],
        "https://common.invalid/"
    );
    assert!(host(json!(root), "denied").is_err());
    let counts = || {
        db.one("SELECT (SELECT count(*) FROM task_folders) AS folders,(SELECT count(*) FROM chats) AS chats",[])
    };
    let before = counts()?;
    let disk_before = fs::read_dir(db.root.join("tasks"))?.count();
    let blocked = db
        .call(
            "project.task",
            &json!({"root":root,"revision":0,"bot":id,"branch":"orphan",
        "members":[{"path":root,"live":true}]}),
        )
        .unwrap_err();
    assert!(blocked.to_string().contains("再登録"));
    assert_eq!(counts()?, before);
    assert_eq!(fs::read_dir(db.root.join("tasks"))?.count(), disk_before);
    #[cfg(unix)]
    {
        project_fixture_git(&root)?;
        let blocked = db
            .call(
                "project.task",
                &json!({"root":root,"revision":0,"bot":id,
            "branch":"orphan","members":[{"path":root}]}),
            )
            .unwrap_err();
        assert!(blocked.to_string().contains("再登録"));
        assert_eq!(counts()?, before);
        assert_eq!(fs::read_dir(db.root.join("tasks"))?.count(), disk_before);
        assert!(workers::git(&root, &["rev-parse", "--verify", "refs/heads/orphan"]).is_err());
    }
    let fresh = db.root.join("first-use");
    fs::create_dir(&fresh)?;
    assign(json!(fresh))?;
    host(json!(fresh), "fresh")?;
    assert_eq!(
        tools(&db.chat(lab.a.s("chat"))?)?["docs"]["url"],
        "https://fresh.invalid/"
    );
    let valid = db.call(
        "project.task",
        &json!({"root":fresh,"revision":0,"bot":id,"branch":"first",
        "members":[{"path":fresh,"live":true}]}),
    )?;
    assert_eq!(
        projects::chat_project(db, &db.bot(id)?, &db.chat(valid.s("chat"))?)?.as_deref(),
        fresh.to_str()
    );
    assign(V::Null)?;
    let replacement = db.call("project.register", &json!({"root":root}))?["project"].clone();
    assert_ne!(replacement["id"], spec["id"]);
    assert_eq!(replacement["revision"], 1);
    assert!(
        db.call("project.remove", &json!({"root":root,"revision":1}))
            .is_err()
    );
    assert!(db.call("project.save", &legacy).is_err());
    assert!(
        db.call(
            "project.environment",
            &json!({"root":root,"revision":1,"action":"write","changes":{"A":"B"}})
        )
        .is_err()
    );
    assign(replacement["id"].clone())?;
    let owner = db.chat(lab.a.s("chat"))?;
    assert_eq!(tools(&owner)?["docs"]["url"], "https://common.invalid/");
    host(json!(root), "after")?;
    assert_eq!(tools(&owner)?["docs"]["url"], "https://after.invalid/");
    assert_eq!(tools(&direct)?["docs"]["url"], "https://common.invalid/");
    assert_eq!(projects::chat_project(db, &db.bot(id)?, &direct)?, None);
    let new_direct = db.chat(&db.new_chat(&db.bot(id)?, "new", "chat", &json!({"cwd":root}))?)?;
    assert_eq!(tools(&new_direct)?["docs"]["url"], "https://after.invalid/");
    for kind in ["chat", "worker"] {
        let mut c = old_chat.clone();
        c["kind"] = json!(kind);
        assert_eq!(tools(&c)?["docs"]["url"], "https://common.invalid/");
        assert!(projects::context(db, &db.bot(id)?, &c)?.is_empty());
    }
    assert!(
        db.call(
            "chat.new",
            &json!({"bot":id,"task":task["id"],"title":"old"})
        )
        .is_err()
    );
    let list = db.call("project.list", &json!({}))?;
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|v| v["tasks"] == json!([]))
    );
    assert!(
        Path::new(task.s("path"))
            .join(".pod-task-folder.json")
            .is_file()
    );
    Ok(())
}

#[test]
fn project_other_environment_and_concurrent_undo() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("config");
    fs::create_dir(&root)?;
    let spec = db.call("project.register", &json!({"root":root}))?["project"].clone();
    let edit = |rev: i64, mut args: V| {
        args["root"] = json!(root);
        args["expectedProject"] = spec["id"].clone();
        args["revision"] = json!(rev);
        db.call("project.environment", &args)
    };
    edit(1, json!({"action":"declare","name":"DEMO"}))?;
    edit(
        2,
        json!({"action":"bind","name":"DEMO","hostEnv":"TEST_PRIVATE_BINDING"}),
    )?;
    edit(
        3,
        json!({"action":"write","changes":{"ONE":"one","TWO":"two"}}),
    )?;
    edit(4, json!({"action":"write","changes":{"TWO":"new"}}))?;
    let out = edit(
        4,
        json!({"action":"undo","expected":{"ONE":"one","TWO":"two"},"changes":{"ONE":null,"TWO":null}}),
    )?;
    assert_eq!(out["envVars"], json!({"TWO":"new"}));
    let plan =
        projects::environment::session(db, &db.bot(lab.b.s("bot"))?, &db.chat(lab.b.s("chat"))?)?;
    assert_eq!(plan["remove"], json!(["TEST_PRIVATE_BINDING"]));
    assert_eq!(plan["set"], json!({}));
    Ok(())
}

#[test]
fn project_standalone_and_empty_members() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("legacy");
    fs::create_dir(&root)?;
    db.exec(
        "INSERT INTO pod_projects(root,revision,data) VALUES(?,1,?)",
        params![
            root,
            json!({"root":root,"revision":1,"name":"Legacy","members":[]})
        ],
    )?;
    let other = Store::open(&db.root)?;
    let folders = other.call("project.list", &json!({}))?;
    assert_eq!(folders[0]["members"][0]["path"], json!(root));
    assert!(folders[0]["members"][0]["id"].is_string());
    let create = json!({"kind":"standalone","id":"my-record","displayName":"  Team  ","shortCode":"tp","members":[
        {"id":"a","displayName":"A","repoId":"one","kind":"git"},
        {"id":"b","displayName":"B","repoId":" one ","kind":"folder"},
        {"id":"c","displayName":"C","repoId":"two","kind":"git"}
    ]});
    let args = json!({"kind":"standalone"});
    let result = call_owner(db, "project.create", create.clone())?;
    assert_eq!(result["project"]["sourceRepoIds"], json!(["one", "two"]));
    assert_eq!(result["project"]["displayName"], "Team");
    assert_eq!(result["project"]["shortCode"], "TP");
    assert!(call_owner(db, "project.create", create.clone()).is_err());
    assert!(
        call_owner(
            db,
            "project.create",
            json!({"kind":"standalone","displayName":" "})
        )
        .is_err()
    );
    assert!(call_local(db, "project.create", create, Some("session")).is_err());
    assert_eq!(db.call("project.list", &json!({}))?, folders);
    assert_eq!(
        Store::open(&db.root)?.call("project.list", &args)?,
        json!([result["project"]])
    );
    assert!(
        call_owner(
            db,
            "project.remove",
            json!({"kind":"standalone","projectId":folders[0]["id"]})
        )
        .is_err()
    );
    let remove = json!({"kind":"standalone","projectId":"my-record"});
    assert!(call_owner(db, "project.remove", remove.clone())?.yes("removed"));
    assert!(!call_owner(db, "project.remove", remove)?.yes("removed"));
    assert_eq!(
        Store::open(&db.root)?.call("project.list", &args)?,
        json!([])
    );
    assert_eq!(db.call("project.list", &json!({}))?, folders);
    Ok(())
}

#[cfg(unix)]
#[test]
fn project_host_local_setup_and_portable_declarations() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("initial");
    let next = db.root.join("other");
    let base = db.root.join("selections");
    let duplicate = db.root.join("duplicate");
    for dir in [&root, &next, &base, &duplicate] {
        fs::create_dir(dir)?;
    }
    let original = db.call("project.register", &json!({"root":root}))?["project"].clone();
    let original_stored = projects::get(db, original.s("root"))?;
    let second = db.call("project.register", &json!({"root":duplicate}))?["project"].clone();
    let host = |project: &V, mut params: V| -> Result<V> {
        params["expectedRoot"] = json!(db.root);
        params["expectedEnvironment"] = json!(servers::identity(db)?);
        params["root"] = project["root"].clone();
        params["expectedProject"] = project["id"].clone();
        params["revision"] = project["revision"].clone();
        db.call("project.host", &params)
    };
    let setup = json!({"action":"setup","path":next,"kind":"git","worktreeBasePath":base});
    assert!(host(&original,setup.clone()).is_err());
    project_fixture_git(&next)?;
    for (key,value) in [("phone",json!(true)),("kind",json!("folder")),("kind",json!("bogus")),
        ("worktreeBasePath",json!(next)),("worktreeBasePath",json!(base.join("missing")))] {
        let mut invalid = setup.clone();
        invalid[key] = value;
        assert!(host(&original,invalid).is_err());
    }
    assert_eq!(projects::get(db,original.s("root"))?, original_stored);
    let moved = host(&original,setup.clone())?;
    assert_eq!(moved["id"],original["id"]);
    assert_ne!(moved["members"][0]["id"],original["members"][0]["id"]);
    assert_eq!(moved["root"],json!(next));
    assert!(moved["members"][0].yes("git") && root.is_dir());
    assert!(host(&original,setup).is_err());
    assert!(db.call("project.task",&json!({"root":root,"revision":0,"branch":"old","members":[{"path":root}]})).is_err());
    let saved = db.call("project.save",&json!({"root":next,"revision":2,"expectedProject":moved["id"],
        "members":moved["members"],"name":"sample"}))?;
    assert_eq!(saved["worktreeBasePath"],json!(base));
    let task = json!({"root":next,"revision":3,"expectedProject":moved["id"],"branch":"test-host","members":[{"path":next}]});
    fs::rename(&base,db.root.join("stored"))?;
    fs::create_dir(&base)?;
    assert!(db.call("project.task",&task).is_err());
    fs::remove_dir(&base)?;
    fs::rename(db.root.join("stored"),&base)?;
    let folder=db.call("project.task",&task)?;
    assert_eq!(Path::new(folder.s("path")).parent(),Some(base.as_path()));
    assert!(host(&saved,json!({"action":"setup","path":root,"kind":"folder","worktreeBasePath":""})).is_err());
    let shared=uid();
    let link=json!({"action":"link","peerEnvironment":uid(),"peerProject":uid(),"sharedProjectId":shared});
    let linked=host(&saved,link.clone())?;
    assert!(host(&second,link.clone()).is_err());
    let mut sync=link.clone();
    sync["action"]=json!("sync");
    sync["config"]=json!({"secretDeclarations":{"DEMO":{"required":true,"stage":"runtime"}}});
    for key in ["peerEnvironment","peerProject","sharedProjectId","callerSessionId"] {
        let mut invalid=sync.clone();
        invalid[key]=json!(uid());
        assert!(host(&linked,invalid).is_err());
    }
    for key in ["envVars","bindings","disabledSkills","projectSecretGrants"] {
        let mut invalid=sync.clone();
        invalid["config"][key]=json!({"OTHER":"ignored"});
        assert!(host(&linked,invalid).is_err());
    }
    let applied=host(&linked,sync.clone())?;
    assert_eq!(applied["config"],sync["config"]);
    assert!(host(&linked,sync.clone()).is_err());
    let bind=db.call("project.environment",&json!({"root":next,"revision":applied["revision"],
        "action":"bind","name":"DEMO","hostEnv":"ONLY_HERE"}))?["project"].clone();
    sync["previous"]=sync["config"]["secretDeclarations"]["DEMO"].clone();
    sync["config"]["secretDeclarations"]=json!({});
    sync["removed"]=json!("DEMO");
    assert!(host(&bind,sync.clone()).is_err());
    assert_eq!(projects::get(db,bind.s("root"))?["config"]["bindings"]["DEMO"],"ONLY_HERE");
    let unbound=db.call("project.environment",&json!({"root":next,"revision":bind["revision"],
        "action":"unbind","name":"DEMO"}))?["project"].clone();
    let removed=host(&unbound,sync.clone())?;
    assert!(removed["config"]["secretDeclarations"]["DEMO"].is_null());
    let mut unlink=link;
    unlink["action"]=json!("unlink");
    let unlinked=host(&removed,unlink)?;
    assert!(host(&unlinked,sync).is_err());
    let reopened=Store::open(&db.root)?.call("project.list",&json!({}))?;
    let selected=reopened.as_array().unwrap().iter().find(|x|x["id"]==original["id"]).unwrap();
    assert_eq!(selected["worktreeBasePath"],json!(base));
    assert_eq!(selected["taskCount"],1);
    assert!(selected["sharedProjectId"].is_null());
    Ok(())
}

#[test]
fn project_host_owner_frames_and_arguments() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("frame");
    fs::create_dir(&root)?;
    let spec = db.call("project.register",&json!({"root":root}))?["project"].clone();
    let environment=servers::identity(db)?;
    let args=json!({"expectedEnvironment":environment,"expectedRoot":db.root,"root":root,
        "revision":1,"expectedProject":spec["id"],"members":spec["members"]});
    let stored=projects::get(db,spec.s("root"))?;
    for method in ["project.host","project.environment","project.save","project.remove","servers.projectRoutes"] {
        let mut p=args.clone();
        if method=="project.host" {
            p["action"]=json!("setup");
            p["kind"]=json!("folder");
            p["path"]=json!(root);
            p["worktreeBasePath"]=json!("");
        } else if method=="project.environment" {
            p["action"]=json!("declare");
            p["name"]=json!("DEMO");
        }
        let clean=json!({"method":method,"destination":environment,"params":p});
        offers::frame_owner(&clean)?;
        if method.starts_with("project.") {
            rpc::machines::prepare_incoming(db,&mut clean.clone())?;
        }
        for key in ["phone","teammate","shareViewer","callerSessionId","pluginId","localCaller"] {
            for (outer,inner) in [(true,false),(false,true),(true,true)] {
                let mut denied=clean.clone();
                if outer {denied[key]=json!(true);}
                if inner {denied["params"][key]=json!(true);}
                assert!(offers::frame_owner(&denied).is_err(),"{method} {key}");
                assert!(rpc::machines::prepare_incoming(db,&mut denied).is_err(),"{method} {key}");
                if inner {
                    let error=db.call(method,&denied["params"]).unwrap_err();
                    assert!(error.to_string().contains("所有者"),"{method} {error}");
                }
            }
        }
        assert_eq!(projects::get(db,spec.s("root"))?,stored);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn project_host_kind_and_base_during_git_probe() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let root=db.root.join("from-folder");
    let base=db.root.join("task-place");
    let backup=db.root.join("retained");
    fs::create_dir(&root)?;
    fs::create_dir(&base)?;
    let project=db.call("project.register",&json!({"root":root}))?["project"].clone();
    let member=&project["members"][0]["id"];
    let bot=lab.a.s("bot");
    db.call("bot.controls",&json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":{"skillProjects":[member]}}))?;
    let setup=json!({"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,
        "root":root,"revision":1,"expectedProject":project["id"],"action":"setup","kind":"git","path":root,"worktreeBasePath":base});
    let save=json!({"root":root,"revision":1,"expectedProject":project["id"],"members":project["members"],"name":"renamed"});
    fs::create_dir(root.join(".git"))?;
    assert!(db.call("project.host",&setup).is_err());
    assert!(db.call("project.save",&save).is_err());
    fs::remove_dir(root.join(".git"))?;
    project_fixture_git(&root)?;
    assert!(db.call("project.save",&save).is_err());
    let changed=db.call("project.host",&setup)?;
    assert_eq!(changed["members"][0]["id"],*member);
    let reopened=Store::open(&db.root)?;
    let scan=files::projects(&reopened,&json!({"bot":bot,"projectsOnly":true}))?;
    assert_eq!(scan["projects"][0]["folder"],json!(root));
    assert_eq!(scan["projects"][0]["repoId"],*member);
    let task=json!({"root":root,"expectedProject":project["id"],"revision":2,"branch":"probe-guard"});
    for replace in [false,true] {
        let mut called=false;
        let mut pending=None;
        let result=projects::task_with_base(db,&task,&mut pending,|src,_,_,_|{
            let commit=workers::git(src,&["rev-parse","--verify","HEAD"])?;
            fs::rename(&base,&backup)?;
            if replace {fs::create_dir(&base)?;}
            called=true;
            Ok(commit)
        });
        assert!(called && result.is_err() && pending.is_none());
        assert_eq!(base.exists(),replace);
        if replace {fs::remove_dir(&base)?;}
        fs::rename(&backup,&base)?;
        assert_eq!(fs::read_dir(&base)?.count(),0);
        assert!(!db.has("SELECT 1 FROM task_folders",[])?);
        assert!(workers::git(&root,&["rev-parse","--verify","refs/heads/probe-guard"]).is_err());
    }
    Ok(())
}

#[test]
fn project_host_deletion_survives_reopen_and_reverse_sync() -> Result<()> {
    let one=Lab::new()?;
    let two=Lab::new()?;
    let a=&one.db;
    let b=&two.db;
    let create=|db:&Store| -> Result<V> {
        let root=db.root.join("team");
        fs::create_dir(&root)?;
        Ok(db.call("project.register",&json!({"root":root}))?["project"].clone())
    };
    let x=create(a)?;
    let y=create(b)?;
    let host=|db:&Store,row:&V,other:&Store,peer:&V,mut change:V| -> Result<V> {
        change["expectedRoot"]=json!(db.root);
        change["expectedEnvironment"]=json!(servers::identity(db)?);
        change["root"]=row["root"].clone();
        change["expectedProject"]=row["id"].clone();
        change["revision"]=row["revision"].clone();
        change["sharedProjectId"]=x["id"].clone();
        change["peerEnvironment"]=json!(servers::identity(other)?);
        change["peerProject"]=peer["id"].clone();
        db.call("project.host",&change)
    };
    let edit=|db:&Store,row:&V,action:&str,name:&str| -> Result<V> {
        Ok(db.call("project.environment",&json!({"action":action,"root":row["root"],
            "revision":row["revision"],"expectedProject":row["id"],"name":name,"hostEnv":"LOCAL_REFERENCE"}))?["project"].clone())
    };
    let left=host(a,&x,b,&y,json!({"action":"link"}))?;
    let right=host(b,&y,a,&x,json!({"action":"link"}))?;
    let left=edit(a,&left,"declare","X")?;
    let sync=|row:&V|json!({"action":"sync","config":{"secretDeclarations":row["config"]["secretDeclarations"]},
        "declarationIds":row["declarationIds"]});
    let right=host(b,&right,a,&x,sync(&left))?;
    let right=edit(b,&right,"bind","X")?;
    let deleted=edit(a,&left,"remove","X")?;
    let renamed=a.call("project.save",&json!({"root":deleted["root"],"expectedProject":deleted["id"],
        "revision":deleted["revision"],"members":deleted["members"],"name":"renamed"}))?;
    let left=Store::open(&a.root)?.call("project.list",&json!({}))?[0].clone();
    assert_eq!(left["revision"],renamed["revision"]);
    let removal=&left["removedDeclarations"]["X"];
    assert_eq!(removal["targets"][servers::identity(b)?.as_str()],y["id"]);
    let retry=json!({"action":"sync","config":{"secretDeclarations":{}},
        "removedDeclarations":{"X":{"id":removal["id"],"previous":removal["previous"]}}});
    assert!(host(b,&right,a,&x,retry.clone()).is_err());
    let right=edit(b,&right,"declare","Y")?;
    let before=projects::get(a,left.s("root"))?;
    assert!(host(a,&left,b,&y,sync(&right)).is_err());
    assert_eq!(projects::get(a,left.s("root"))?,before);
    assert!(before["config"]["secretDeclarations"]["X"].is_null());
    let right=edit(b,&right,"unbind","X")?;
    let cleaned=host(b,&right,a,&x,retry.clone())?;
    assert!(cleaned["config"]["secretDeclarations"]["X"].is_null());
    assert!(cleaned["config"]["secretDeclarations"]["Y"].is_object());
    let received=host(a,&left,b,&y,sync(&cleaned))?;
    assert!(received["config"]["secretDeclarations"]["Y"].is_object());
    let next=edit(b,&cleaned,"declare","X")?;
    assert_ne!(next["declarationIds"]["X"],removal["id"]);
    assert!(host(b,&next,a,&x,retry).is_err());
    assert_eq!(projects::get(b,next.s("root"))?["declarationIds"]["X"],next["declarationIds"]["X"]);
    Ok(())
}

#[test]
fn project_host_three_way_deletion_and_new_generation() -> Result<()> {
    let one = Lab::new()?;
    let two = Lab::new()?;
    let three = Lab::new()?;
    let (a,b,c)=(&one.db,&two.db,&three.db);
    let project=|db:&Store| projects::get(db,db.root.join("team").to_str().unwrap());
    for db in [a,b,c] {
        let dir = db.root.join("team");
        fs::create_dir(&dir)?;
        db.call("project.register",&json!({"root":dir}))?;
    }
    let shared=project(a)?["id"].clone();
    let write=|db:&Store,other:&Store,mut change:V| -> Result<V> {
        let row=project(db)?;
        change["expectedRoot"]=json!(db.root);
        change["expectedEnvironment"]=json!(servers::identity(db)?);
        change["root"]=row["root"].clone();
        change["expectedProject"]=row["id"].clone();
        change["revision"]=row["revision"].clone();
        change["sharedProjectId"]=shared.clone();
        change["peerEnvironment"]=json!(servers::identity(other)?);
        change["peerProject"]=project(other)?["id"].clone();
        db.call("project.host",&change)
    };
    let edit=|db:&Store,action:&str,name:&str| -> Result<V> {
        let row=project(db)?;
        Ok(db.call("project.environment",&json!({"action":action,"root":row["root"],
            "revision":row["revision"],"expectedProject":row["id"],"name":name,"hostEnv":"ONLY_HERE"}))?["project"].clone())
    };
    let sync=|row:&V|json!({"action":"sync","config":{"secretDeclarations":row["config"]["secretDeclarations"]},
        "declarationIds":row["declarationIds"]});
    let connections=[(a,b),(b,a),(a,c),(c,a),(b,c),(c,b)];
    for (dst,src) in connections {write(dst,src,json!({"action":"link"}))?;}
    let original=edit(a,"declare","X")?;
    let generation=&original["declarationIds"]["X"];
    for db in [b,c] {write(db,a,sync(&original))?;}
    let deleted=edit(a,"remove","X")?;
    let removal=&deleted["removedDeclarations"]["X"];
    let retry=json!({"action":"sync","config":{"secretDeclarations":{}},
        "removedDeclarations":{"X":{"id":removal["id"],"previous":removal["previous"]}}});
    write(b,a,retry.clone())?;
    let saved=project(b)?;
    b.call("project.save",&json!({"root":saved["root"],"revision":saved["revision"],
        "expectedProject":saved["id"],"name":"renamed","members":saved["members"]}))?;
    let reopened=Store::open(&b.root)?;
    let recipient=project(&reopened)?;
    assert_eq!(recipient["retiredDeclarationIds"]["X"],json!([generation]));
    assert!(recipient["removedDeclarations"]["X"].is_null());
    let stale=edit(c,"declare","Y")?;
    for db in [a,&reopened] {
        let before=project(db)?;
        assert!(write(db,c,sync(&stale)).is_err());
        assert_eq!(project(db)?,before);
        assert!(before["config"]["secretDeclarations"]["X"].is_null());
    }
    write(c,a,retry.clone())?;
    assert!(project(c)?["config"]["secretDeclarations"]["Y"].is_object());
    for (dst,src) in connections {write(dst,src,json!({"action":"unlink"}))?;}
    for db in [a,b,c] {
        let row=project(db)?;
        assert!(row["projectPeers"].is_null() && row["removedDeclarations"]["X"].is_null());
    }
    let new=edit(c,"declare","X")?;
    let next=&new["declarationIds"]["X"];
    assert_ne!(next,generation);
    for (dst,src) in connections {write(dst,src,json!({"action":"link"}))?;}
    for db in [a,b] {
        assert!(write(db,c,sync(&original)).is_err());
        let accepted=write(db,c,sync(&new))?;
        assert_eq!(accepted["declarationIds"]["X"],*next);
        assert_eq!(accepted["retiredDeclarationIds"]["X"],json!([generation]));
    }
    assert!(write(b,a,retry.clone()).is_err());
    edit(b,"bind","X")?;
    assert!(write(b,a,retry).is_err());
    assert_eq!(project(b)?["config"]["bindings"]["X"],"ONLY_HERE");
    let again=edit(b,"remove","X")?;
    assert_eq!(again["retiredDeclarationIds"]["X"],json!([generation,next]));
    assert!(write(b,c,sync(&original)).is_err());
    assert!(write(b,c,sync(&new)).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn project_host_secondary_kind_keeps_skill_and_other_git_settings() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let root=db.root.join("first");
    let second=db.root.join("second");
    let third=db.root.join("third");
    fs::create_dir(&second)?;
    let git_member=|path:&Path,remote:&str| -> Result<V> {
        fs::create_dir(path)?;
        project_fixture_git(path)?;
        workers::git(path,&["remote","add",remote,path.to_str().unwrap()])?;
        let branch=workers::git(path,&["symbolic-ref","HEAD"])?;
        Ok(json!({"path":path,"defaultRemote":remote,"baseBranch":branch}))
    };
    let first=git_member(&root,"source")?;
    let last=git_member(&third,"origin")?;
    let row=db.call("project.save",&json!({"root":root,"revision":0,
        "members":[first,{"path":second},last]}))?;
    let member=&row["members"][1]["id"];
    let bot=lab.a.s("bot");
    db.call("bot.controls",&json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":{"skillProjects":[member]}}))?;
    let mut change=json!({"action":"memberKind","kind":"git","memberId":member,"memberPath":second,
        "root":root,"expectedProject":row["id"],"revision":1,
        "expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    let before=projects::get(db,row.s("root"))?;
    fs::create_dir(second.join(".git"))?;
    assert!(db.call("project.host",&change).is_err());
    fs::remove_dir(second.join(".git"))?;
    project_fixture_git(&second)?;
    for (key,value) in [("memberId",row["members"][0]["id"].clone()),
        ("memberPath",json!(third)),("kind",json!("folder"))] {
        let mut invalid=change.clone();
        invalid[key]=value;
        assert!(db.call("project.host",&invalid).is_err());
    }
    assert_eq!(projects::get(db,row.s("root"))?,before);
    let upgraded=db.call("project.host",&change)?;
    assert!(upgraded["members"][1].yes("git"));
    assert_eq!(upgraded["members"][1]["id"],*member);
    assert!(db.call("project.host",&change).is_err());
    change["revision"]=upgraded["revision"].clone();
    assert!(db.call("project.host",&change).is_err());
    db.call("project.save",&json!({"root":root,"revision":upgraded["revision"],"expectedProject":row["id"],
        "name":"renamed","members":upgraded["members"]}))?;
    let reopened=Store::open(&db.root)?;
    let stored=projects::get(&reopened,row.s("root"))?;
    assert_eq!(stored["name"],"renamed");
    for index in [0,2] {assert_eq!(stored["members"][index],row["members"][index]);}
    let scan=files::projects(&reopened,&json!({"bot":bot,"projectsOnly":true}))?;
    assert_eq!(scan["projects"][0]["repoId"],*member);
    assert_eq!(scan["projects"][0]["folder"],json!(second));
    Ok(())
}

#[cfg(unix)]
#[test]
fn project_discovery_uses_parent_rules_and_breadth_first_depth() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("research");
    let repo = |name: &str| fs::create_dir_all(root.join(name).join(".git"));
    for name in [
        "zeta", "root-linked", ".top", "build", "node_modules", "vendor", "dist", ".hg",
        "a/alpha", "a/alpha/submodule", "a/keep", "a/drop", "a/.hidden", "a/build",
        "a/team/demo", "a/team/work", "a/team/generated/g1", "a/team/other/g2",
        "a/team/deeper/deeper/lost", "a/data7", "a/dataX", "a/日", "a/!exact", "a/#test",
        "a/Space ", "a/Space", "nested/maybe/also", "nested/also", "zeta/child"
    ] {
        repo(name)?;
    }
    fs::write(root.join(".gitignore"), "\u{feff}/root-linked\n/a/d*   \n!a/dataX\n!a/data7\n/a/**/generated\n/a/team/demo/\n/nested/**/also\n")?;
    fs::write(root.join("a/.gitignore"), "!keep\n!dataX\ndata[[:digit:]]\n???\n\\!exact\n\\#test\nSpace\\ \n")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("a"), root.join("link"))?;
    let scan = db.call("project.inspect", &json!({"root":root}))?;
    let expected = [".top","root-linked","zeta","a/alpha","a/dataX","a/keep","a/Space","a/team/work","a/team/other/g2"]
        .map(|name| root.join(name));
    assert_eq!(scan["nested"],json!(expected));
    assert_eq!(scan["truncated"],false);
    let registered=db.call("project.register", &json!({"root":root,"nested":scan["nested"]}))?;
    let members=registered["project"]["members"].as_array().unwrap();
    assert_eq!(members.len(),expected.len()+1);
    assert_eq!(members[1]["path"],json!(root.join(".top")));
    assert_eq!(members[1]["name"],"top");
    Ok(())
}

#[test]
fn project_discovery_caps_the_nearest_hundred_and_accepts_the_selection() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("many");
    for n in 0..101 {
        fs::create_dir_all(root.join(format!("r{n:03}/.git")))?;
    }
    fs::create_dir_all(root.join("a/inside/.git"))?;
    let scan = db.call("project.inspect", &json!({"root":root}))?;
    let children = scan["nested"].as_array().unwrap();
    assert_eq!(children.len(),100);
    assert_eq!(children[99],json!(root.join("r099")));
    assert_eq!(scan["truncated"],true);
    let saved = db.call("project.register", &json!({"root":root,"nested":children}))?;
    assert_eq!(saved["project"]["members"].as_array().unwrap().len(),101);
    Ok(())
}

#[test]
fn multiple_local_folders() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("batch");
    let plain = root.join("plain");
    let a = root.join("A");
    let b = root.join("別の場所");
    let last = root.join("last");
    let nested = plain.join("inside");
    for repo in [&a,&b,&last,&nested] {
        fs::create_dir_all(repo)?;
        workers::git(repo, &["init","-q"])?;
    }
    let add = |folders:V| -> Result<V> {
        let all=folders.as_array().unwrap();
        let mut first=V::Null;
        let mut skipped=0;
        for (index,folder) in all.iter().enumerate() {
            let mut result=db.call("project.addFolder",&json!({"folder":folder,
                "index":index,"total":all.len(),"skipped":skipped,
                "expectedRoot":db.root, "expectedEnvironment":servers::identity(db)?}))?;
            if !result["first"].is_null() {
                assert!(first.is_null());
                first=result["first"].take();
            }
            if result["status"]!="next" {
                result["first"]=first;
                return Ok(result);
            }
            skipped=result.n("skipped");
        }
        bail!("一括登録が終了していません")
    };
    let skipped=add(json!([{"root":plain},{"root":root}]))?;
    assert_eq!(skipped["status"],"unsettled");
    assert_eq!(skipped["skipped"],2);
    assert!(skipped["first"].is_null());
    assert!(add(json!([{"root":plain}])).is_err());
    assert!(db.call("project.addFolder",&json!({"expectedRoot":"changed",
        "index":0,"total":2,"folder":{"root":a}})).is_err());
    assert!(db.call("project.addFolder",&json!({"agent":true,
        "index":0,"total":2,"folder":{"root":a}})).is_err());
    let selected=add(json!([{"root":a},{"root":plain},{"root":b}]))?;
    assert_eq!(selected["status"],"completed");
    assert_eq!(selected["first"]["project"]["root"],json!(a));
    assert_eq!(selected["first"]["existing"],false);
    assert_eq!(selected["skipped"],1);
    assert_eq!(selected["completed"],2);
    let partial=add(json!([{"root":b},{"root":a,"expectedProject":"changed"},{"root":last}]))?;
    assert_eq!(partial["first"]["project"]["root"],json!(b));
    assert_eq!(partial["first"]["existing"],true);
    assert_eq!(partial["completed"],1);
    assert!(partial["failure"].is_string());
    let failed=add(json!([{"root":root.join("missing")},{"root":last}]))?;
    assert_eq!(failed["status"],"unsettled");
    assert!(failed["failure"].is_string());
    let reopened=Store::open(&db.root)?;
    for repo in [&a,&b] {
        assert_eq!(projects::get(&reopened,repo.to_str().unwrap())?["revision"],1);
    }
    for excluded in [&plain,&nested,&last] {
        assert_eq!(projects::get(&reopened,excluded.to_str().unwrap())?["revision"],0);
    }
    Ok(())
}
