use super::*;

#[test]
fn compose_scope_index_and_attachments() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let mut p = json!({"expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,
        "chat":chat,"botId":lab.a["bot"]});
    let own = db.add(chat, "owner", " 日本語 ÄBC  äbc ", false, &V::Null)?;
    db.add(lab.b.s("chat"), "owner", " 別の会話 äbc ", false, &V::Null)?;
    let agent = db.add(chat, "agent", "別の ÄBC ", false, &V::Null)?;
    db.add(chat, "automation", "自動実行", false, &V::Null)?;
    let find = |p: &V| call_owner(db, "chat.index", p.clone());
    assert_eq!(
        find(&p)?["entries"],
        json!([{"id":own,"text":" 日本語 ÄBC  äbc "}])
    );
    p["query"] = json!(" äbc ");
    assert_eq!(
        find(&p)?["entries"],
        json!([{"id":agent,"count":1},{"id":own,"count":2}])
    );
    p["before"] = json!(agent);
    assert_eq!(find(&p)?["entries"], json!([{"id":own,"count":2}]));
    let page = call_owner(db, "chat.earlier", p.clone())?;
    assert_eq!(page["messages"][0]["id"], own);
    assert_eq!(page["messages"].as_array().unwrap().len(), 1);
    for field in [
        "botId",
        "expectedRoot",
        "expectedEnvironment",
        "chat",
        "viewerChat",
    ] {
        let mut wrong = p.clone();
        wrong[field] = json!("another");
        assert!(find(&wrong).is_err());
        assert!(db.call("chat.earlier", &wrong).is_err());
        assert!(db.call("chat.prepareAttachment", &wrong).is_err());
    }
    let selected = db.chat(chat)?;
    p["expectedChat"] = json!({"agent":selected["agent"], "session":selected["session"],
        "launch":selected["launch"], "cwd":selected["cwd"]});
    assert!(find(&p).is_ok());
    for field in ["agent", "session", "launch", "cwd"] {
        let mut changed = p.clone();
        changed["expectedChat"][field] = json!("changed");
        assert!(find(&changed).is_err());
        assert!(db.call("chat.prepareAttachment", &changed).is_err());
    }
    let path = db.root.join("元.png");
    fs::write(&path, b"\x89PNG\r\n\x1a\noriginal")?;
    p["path"] = json!(path);
    let saved = call_owner(db, "chat.prepareAttachment", p.clone())?;
    assert_ne!(saved["path"], p["path"]);
    fs::remove_file(&path)?;
    p["path"] = saved["path"].clone();
    assert_eq!(call_owner(db, "chat.prepareAttachment", p.clone())?, saved);
    fs::write(saved.s("path"), b"\x89PNG\r\n\x1a\nsubstitute")?;
    assert!(db.call("chat.prepareAttachment", &p).is_err());
    assert!(files::preserve(db, &json!({"attachments":[saved["path"]]})).is_err());
    p["text"] = json!("メモ\n".repeat(10000));
    let paste = db.call("chat.prepareAttachment", &p)?;
    assert_eq!(fs::read_to_string(paste.s("path"))?, p.s("text"));
    p["text"] = json!("猫");
    p["total"] = json!(7);
    assert!(db.call("chat.prepareAttachment", &p).is_err());
    p["_pasteClient"] = json!("client-one");
    let part = db.call("chat.prepareAttachment", &p)?;
    assert_eq!(part["offset"], 3);
    assert!(part["path"].is_null());
    p["ticket"] = part["ticket"].clone();
    p["text"] = json!("🐋");
    p["offset"] = json!(1);
    assert!(db.call("chat.prepareAttachment", &p).is_err());
    p["offset"] = json!(3);
    let mut other = p.clone();
    other["_pasteClient"] = json!("client-two");
    assert!(db.call("chat.prepareAttachment", &other).is_err());
    other["_pasteClient"] = p["_pasteClient"].clone();
    other["botId"] = lab.b["bot"].clone();
    other["chat"] = lab.b["chat"].clone();
    assert!(db.call("chat.prepareAttachment", &other).is_err());
    let complete = db.call("chat.prepareAttachment", &p)?;
    assert_eq!(fs::read_to_string(complete.s("path"))?, "猫🐋");
    assert!(db.call("chat.prepareAttachment", &p).is_err());
    p["ticket"] = V::Null;
    p["offset"] = json!(0);
    p["total"] = json!(16 * 1024 * 1024);
    let fragment = db.call("chat.prepareAttachment", &p)?;
    store::composer::expire_pastes(Some("client-one"));
    p["ticket"] = fragment["ticket"].clone();
    p["offset"] = fragment["offset"].clone();
    assert!(db.call("chat.prepareAttachment", &p).is_err());
    p["total"] = json!(16 * 1024 * 1024 + 1);
    p["ticket"] = V::Null;
    p["offset"] = json!(0);
    assert!(db.call("chat.prepareAttachment", &p).is_err());
    Ok(())
}

#[test]
fn compose_checked_rewind_and_queue() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let opener = db.add(chat, "owner", "開始", false, &V::Null)?;
    let steer = db.add(chat, "owner", "追記", false, &V::Null)?;
    db.exec(
        "INSERT INTO turn_inputs VALUES(?,?,'steer')",
        params![opener, steer],
    )?;
    let mut p = json!({"chat":chat,"botId":lab.a["bot"],"id":steer,"last":steer,
        "expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    assert!(db.call("chat.rewindCheck", &p).is_err());
    assert!(db.call("chat.rewind", &p).is_err());
    p["id"] = json!(opener);
    let check = db.call("chat.rewindCheck", &p)?;
    assert_eq!(check["restoreFiles"], false);
    p["expectedEpoch"] = check["epoch"].clone();
    db.exec("UPDATE chats SET session='new-session' WHERE id=?", [chat])?;
    assert!(db.call("chat.rewind", &p).is_err());
    p["expectedEpoch"] = V::Null;
    p["expectedEpoch"] = db.call("chat.rewindCheck", &p)?["epoch"].clone();
    assert_eq!(db.call("chat.rewind", &p)?["draft"], "開始");
    let first = db.add(chat, "owner", "one", true, &V::Null)?;
    let second = db.add(chat, "owner", "two", true, &V::Null)?;
    let mut q = json!({"chat":chat,"id":second,"expected":"two","head":true,"action":"send",
        "expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    let queue = |q: &V| {
        db.tx(true, || {
            rooms::change(db, "chat.queue", q, &mut Effects::default())
        })
    };
    assert!(queue(&q).is_err());
    q["id"] = json!(first);
    q["expected"] = json!("one");
    let mut wrong = q.clone();
    wrong["expectedRoot"] = json!("/elsewhere");
    assert!(queue(&wrong).is_err());
    wrong = q.clone();
    wrong["botId"] = lab.b["bot"].clone();
    assert!(queue(&wrong).is_err());
    queue(&q)?;
    assert_eq!(
        db.one("SELECT steer FROM messages WHERE id=?", [first])?["steer"],
        3
    );
    Ok(())
}

#[test]
fn compose_rechecks_picked_conversations() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let host = servers::identity(db)?;
    let mut p = json!({"chat":chat,"botId":lab.a["bot"],"body":"test","steer":true,
        "expectedRoot":db.root,"expectedEnvironment":host,"forceSteer":true,
        "references":[{"host":host,"bot":lab.b["bot"],"chat":lab.b["chat"]}]});
    let send = |p: &V| {
        db.tx(true, || {
            rooms::change(db, "chat.sendReferenced", p, &mut Effects::default())
        })
    };
    for (field, value) in [
        ("bot", lab.a["bot"].clone()),
        ("chat", lab.a["chat"].clone()),
        ("host", json!("moved")),
    ] {
        let mut wrong = p.clone();
        wrong["references"][0][field] = value;
        assert!(send(&wrong).is_err());
    }
    let selected = db.chat(chat)?;
    p["expectedChat"] = json!({"agent":selected["agent"], "session":selected["session"],
        "launch":selected["launch"], "cwd":selected["cwd"], "model":selected["model"],
        "agent_effort":selected["agent_effort"], "service_tier":selected["service_tier"],
        "permission_choice":selected["permission_choice"]});
    for k in ["model", "agent_effort", "service_tier", "permission_choice"] {
        let mut stale = p.clone();
        stale["expectedChat"][k] = json!("changed");
        assert!(send(&stale).is_err());
    }
    let sent = send(&p)?;
    assert_eq!(
        db.one(
            "SELECT steer FROM messages WHERE id=?",
            params![sent["message"]]
        )?["steer"],
        3
    );
    db.exec(
        "UPDATE chats SET closed=1 WHERE id=?",
        params![lab.b["chat"]],
    )?;
    assert!(send(&p).is_err());
    p["references"][0]["chat"] = lab.a["chat"].clone();
    p["references"][0]["bot"] = lab.a["bot"].clone();
    assert!(send(&p).is_err());
    Ok(())
}

#[test]
fn compose_goals_are_bound_to_advertised_commands() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("chat");
    db.exec(
        "UPDATE chats SET agent='agy',session='session',pid=72 WHERE id=?",
        [id],
    )?;
    let state = || store::chat_goal::read(db, &db.chat(id)?);
    let mut capture = store::chat_goal::Capture::default();
    let command =
        json!({"name":"goal","description":"Run until the specified goal is completely finished."});
    let available = |commands: V| json!({"method":"session/update","params":{"sessionId":"session","update":{"sessionUpdate":"available_commands_update","availableCommands":commands}}});
    for commands in [
        json!([{"name":"goal"}]),
        json!([command, command]),
        json!([]),
    ] {
        capture.observe("agy", "session", &available(commands));
        capture.save(db, id, 72)?;
        assert!(!state()?.yes("builtin"));
    }
    capture.observe("agy", "session", &available(json!([command])));
    capture.save(db, id, 72)?;
    assert!(state()?.yes("builtin"));
    let mut params = json!({"chat":id,"botId":lab.a["bot"],"expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,
        "goalScope":state()?["live"],"body":"/goal 目標","attachments":[]});
    let send = |p: &V| {
        db.tx(true, || {
            rooms::change(db, "chat.sendGoal", p, &mut Effects::default())
        })
    };
    params["attachments"] = json!(["not-an-attachment"]);
    assert!(send(&params).is_err());
    params["attachments"] = json!([]);
    let recorded = send(&params)?;
    assert_eq!(
        db.one(
            "SELECT body FROM messages WHERE id=?",
            params![recorded["message"]]
        )?["body"],
        "/goal 目標"
    );
    db.exec("UPDATE chats SET pid=73 WHERE id=?", [id])?;
    assert!(!state()?.yes("builtin"));
    assert!(send(&params).is_err());
    db.exec("UPDATE chats SET agent='grok' WHERE id=?", [id])?;
    for meta in [
        json!({"availableCommands":[{"name":"goal"}]}),
        json!({"grokShell":false,"availableCommands":[{"name":"goal"}]}),
        json!({"grokShell":true,"availableCommands":[{"name":"goal"}, {"name":4}]}),
        json!({"grokShell":true,"availableCommands":[{"name":"skill"}]}),
    ] {
        capture.initialized(&json!({"_meta":meta}));
        capture.observe("grok", "session", &available(json!([{"name":"goal"}])));
        capture.save(db, id, 73)?;
        assert!(!state()?.yes("builtin"));
    }
    capture.initialized(&json!({"_meta":{"grokShell":true,"availableCommands":[{"name":"goal"}]}}));
    for tag in ["path", "scope", "workflowSource"] {
        capture.observe(
            "grok",
            "session",
            &available(json!([{"name":"goal","_meta":{(tag):"user"}}])),
        );
        capture.save(db, id, 73)?;
        assert!(!state()?.yes("builtin"));
    }
    capture.observe(
        "grok",
        "session",
        &available(json!([{"name":"goal","_meta":{"path":"user"}}])),
    );
    capture.save(db, id, 73)?;
    assert!(!state()?.yes("builtin"));
    capture.observe("grok", "session", &available(json!([{"name":"goal"}])));
    capture.observe("grok","session",&json!({"method":"session/update","params":{"sessionId":"session","update":{"sessionUpdate":"goal_updated","goal_id":"a","objective":"確認","elapsed_ms":5023,"status":"user_paused"}}}));
    capture.save(db, id, 73)?;
    let snapshot = state()?;
    assert_eq!(snapshot["goal"]["status"], "paused");
    assert_eq!(snapshot["goal"]["seconds"], 5);
    params["body"] = json!("/goal resume");
    params["goalScope"] = snapshot["live"].clone();
    params["goalAction"] = json!("resume");
    assert!(send(&params).is_err());
    params["expectedGoal"] = snapshot["goal"].clone();
    let action = send(&params)?;
    let m = db.one(
        "SELECT * FROM messages WHERE id=?",
        params![action["message"]],
    )?;
    assert!(store::chat_goal::guarded(&m));
    assert_eq!(m["steer"], 0);
    let c = db.chat(id)?;
    store::chat_goal::verify_delivery(db, &c, &m, 73, &capture)?;
    assert!(store::chat_goal::verify_delivery(db, &c, &m, 74, &capture).is_err());
    let mut edited = m.clone();
    edited["body"] = json!("/goal clear");
    assert!(store::chat_goal::verify_delivery(db, &c, &edited, 73, &capture).is_err());
    let mut manual = m.clone();
    manual["nonce"] = json!("typed");
    assert!(!store::chat_goal::guarded(&manual));
    for op in ["edit", "send", "up"] {
        let edit = json!({"id":m["id"],"action":op,"body":"changed","expected":m["body"],"chat":id,"botId":lab.a["bot"]});
        assert!(rooms::change(db, "chat.queue", &edit, &mut Effects::default()).is_err());
    }
    capture.observe("grok", "session", &available(json!([])));
    assert!(store::chat_goal::verify_delivery(db, &c, &m, 73, &capture).is_err());
    capture.observe("grok", "session", &available(json!([{"name":"goal"}])));
    capture.observe("grok","session",&json!({"method":"session/update","params":{"sessionId":"session","update":{"sessionUpdate":"goal_updated","goal_id":"b","objective":"確認","elapsed_ms":5023,"status":"user_paused"}}}));
    assert!(store::chat_goal::verify_delivery(db, &c, &m, 73, &capture).is_err());
    capture.save(db, id, 73)?;
    assert!(store::chat_goal::verify_delivery(db, &c, &m, 73, &capture).is_err());
    store::chat_goal::verify_delivery(db, &c, &manual, 73, &capture)?;
    assert!(send(&params).is_err());
    db.exec("UPDATE chats SET agent='codex' WHERE id=?", [id])?;
    assert!(state()?.is_null());
    let update = json!({"method":"thread/goal/updated","params":{"threadId":"session","goal":{"objective":"作業","status":"usageLimited","tokensUsed":2,"timeUsedSeconds":11,"createdAt":1,"updatedAt":2}}});
    capture.observe("codex", "session", &update);
    capture.codex_usage(&json!({"threadId":"session","tokenUsage":{"modelContextWindow":4000,"last":{"totalTokens":1000},"total":{"totalTokens":7000}}}));
    capture.observe(
        "codex",
        "session",
        &json!({"method":"thread/goal/cleared","params":{"threadId":"other"}}),
    );
    capture.save(db, id, 73)?;
    assert_eq!(state()?["goal"]["status"], "usageLimited");
    assert_eq!(state()?["usage"], json!({"used":1000,"window":4000}));
    assert!(!state()?.yes("builtin"));
    assert!(send(&params).is_err());
    capture.observe(
        "codex",
        "session",
        &json!({"method":"thread/goal/cleared","params":{"threadId":"session"}}),
    );
    capture.save(db, id, 73)?;
    assert!(state()?["goal"].is_null());
    db.exec("UPDATE chats SET agent='claude' WHERE id=?", [id])?;
    let mut fake = json!({"type":"assistant","session_id":"session","message":{"model":"claude","content":[{"type":"text","text":"Goal set: 仕事"}]}});
    capture.observe("claude", "session", &fake);
    capture.save(db, id, 73)?;
    assert!(state()?.is_null());
    fake["message"]["model"] = json!("<synthetic>");
    capture.observe("claude", "session", &fake);
    capture.save(db, id, 73)?;
    capture.observe("claude","session",&json!({"session_id":"session","type":"user","message":{"content":[{"type":"text","text":"Stop hook feedback:\n[仕事]: 別の発言"}]}}));
    capture.observe("claude","session",&json!({"session_id":"session","type":"user","isMeta":true,"message":{"content":[{"type":"text","text":"Stop hook feedback:\n[仕事]: 再確認"}]}}));
    capture.observe("claude","session",&json!({"session_id":"session","type":"assistant","message":{"model":"model","usage":{"input_tokens":2,"cache_creation_input_tokens":3,"cache_read_input_tokens":5,"output_tokens":120}}}));
    capture.observe("claude","session",&json!({"session_id":"session","type":"result","modelUsage":{"model":{"contextWindow":5000}}}));
    capture.save(db, id, 73)?;
    assert_eq!(state()?["goal"]["objective"], "仕事");
    assert_eq!(state()?["goal"]["checks"], 1);
    assert_eq!(state()?["goal"]["lastCheck"], "再確認");
    assert_eq!(state()?["usage"], json!({"used":10,"window":5000}));
    assert!(!state()?.yes("builtin"));
    Ok(())
}

#[test]
fn compose_rewind_keeps_verified_images() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let path = db.root.join("写真.png");
    fs::write(&path, b"\x89PNG\r\n\x1a\noriginal")?;
    let preserved = files::preserve(db, &json!({"attachments":[path]}))?;
    let image = preserved["attachments"][0].as_str().unwrap();
    let body = format!("元の文\n添付ファイル  {image}");
    let id = db.add(chat, "owner", &body, false, &preserved)?;
    let mut params = json!({"chat":chat,"botId":lab.a["bot"],"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,
        "id":id,"last":id});
    assert!(db.call("chat.rewindCheck", &params).is_err());
    assert!(db.call("chat.rewind", &params).is_err());
    params["returnAttachments"] = json!(true);
    let info = db.call("chat.rewindCheck", &params)?;
    assert_eq!(info["draft"], "元の文");
    assert_eq!(info["draftFiles"], preserved["attachments"]);
    params["expectedEpoch"] = info["epoch"].clone();
    params["restoreFiles"] = json!(true);
    assert!(db.call("chat.rewind", &params).is_err());
    params["restoreFiles"] = json!(false);
    fs::write(image, b"\x89PNG\r\n\x1a\nchanged")?;
    assert!(db.call("chat.rewind", &params).is_err());
    fs::write(image, b"\x89PNG\r\n\x1a\noriginal")?;
    let done = db.call("chat.rewind", &params)?;
    assert_eq!(done["draft"], "元の文");
    assert_eq!(done["draftFiles"], preserved["attachments"]);
    assert_eq!(
        db.one("SELECT chat FROM messages WHERE id=?", [id])?["chat"],
        done["archive"]
    );
    Ok(())
}

#[test]
fn compose_rejects_changed_inherited_permission() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let bot = lab.a.s("bot");
    db.exec("UPDATE bots SET permission='read' WHERE id=?", [bot])?;
    let c = db.chat(chat)?;
    assert!(c["permission_choice"].is_null());
    let mut p = json!({"chat":chat,"botId":bot,"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,
        "body":"投稿","expectedChat":{"session":c["session"],"launch":c["launch"],"cwd":c["cwd"],"agent":c["agent"],
        "permission_choice":null,"effectivePermission":"read","botRevision":db.bot(bot)?["revision"]}});
    let send =
        |kind: &str, p: &V| db.tx(true, || rooms::change(db, kind, p, &mut Effects::default()));
    let first = send("chat.sendChecked", &p)?;
    let mut queued = p.clone();
    queued["id"] = first["message"].clone();
    queued["expected"] = p["body"].clone();
    queued["body"] = json!("変更");
    queued["action"] = json!("edit");
    p["references"] = json!([{"host":p["expectedEnvironment"],"bot":lab.b["bot"]}]);
    db.exec("UPDATE bots SET permission='full-access' WHERE id=?", [bot])?;
    assert!(send("chat.sendChecked", &p).is_err());
    assert!(send("chat.sendReferenced", &p).is_err());
    assert!(send("chat.queue", &queued).is_err());
    p["text"] = json!("公開しない");
    assert!(db.call("chat.prepareAttachment", &p).is_err());
    assert!(db.call("chat.index", &p).is_err());
    assert_eq!(
        db.one(
            "SELECT body,count(*) AS total FROM messages WHERE chat=?",
            [chat]
        )?,
        json!({"total":1,"body":"投稿"})
    );
    db.exec(
        "UPDATE bots SET permission='read',revision=revision+1 WHERE id=?",
        [bot],
    )?;
    assert!(send("chat.sendChecked", &p).is_err());
    p["expectedChat"]["botRevision"] = db.bot(bot)?["revision"].clone();
    send("chat.sendReferenced", &p)?;
    Ok(())
}

#[test]
fn compose_goal_cannot_consume_a_pending_home_switch() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let home = lab.a.s("chat");
    let bot = lab.a.s("bot");
    db.exec(
        "UPDATE bots SET agent='grok',permission='standard',model='',effort='' WHERE id=?",
        [bot],
    )?;
    db.exec("UPDATE chats SET agent='grok',session='session',pid=73,token='goal-turn',model='' WHERE id=?", [home])?;
    let mut capture = store::chat_goal::Capture::default();
    capture.initialized(&json!({"_meta":{"grokShell":true,"availableCommands":[{"name":"goal"}]}}));
    capture.observe("grok","session",&json!({"method":"session/update","params":{"sessionId":"session","update":{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"goal"}]}}}));
    capture.observe("grok","session",&json!({"method":"session/update","params":{"sessionId":"session","update":{"sessionUpdate":"goal_updated","goal_id":"a","objective":"確認","status":"user_paused"}}}));
    capture.save(db, home, 73)?;
    let status = store::chat_goal::read(db, &db.chat(home)?)?;
    assert!(status.yes("builtin"));
    let p = json!({"chat":home,"botId":bot,"expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,
        "goalScope":status["live"],"body":"/goal clear","goalAction":"clear","expectedGoal":status["goal"],"attachments":[]});
    let send = |op: &str, data: &V| {
        db.tx(true, || {
            rooms::change(db, op, data, &mut Effects::default())
        })
    };
    let queued = send("chat.sendGoal", &p)?;
    db.call(
        "bot.controls",
        &json!({"bot":bot,"revision":db.bot(bot)?["revision"],
         "updates":{"agent":"codex","launch":{"model":""}}}),
    )?;
    let waiting = db.chat(home)?;
    assert!(store::chat_goal::switching_home(&waiting));
    assert!(!store::chat_goal::read(db, &waiting)?.yes("builtin"));
    let pending = || {
        db.one(
            "SELECT value FROM settings WHERE name='chat.switch/'||?",
            [home],
        )
    };
    let original = pending()?;
    let count = || db.one("SELECT count(*) AS n FROM messages WHERE chat=?", [home]);
    let history = count()?;
    assert!(send("chat.sendGoal", &p).is_err());
    let mut new_goal = p.clone();
    new_goal["goalAction"] = V::Null;
    new_goal["body"] = json!("/goal 新しい作業");
    assert!(send("chat.sendGoal", &new_goal).is_err());
    let claim = || turns::claim(db, None, home, "goal-turn", &mut false, &mut None);
    assert!(claim()?.is_none());
    let failed = db.one(
        "SELECT delivery,error FROM messages WHERE id=?",
        params![queued["message"]],
    )?;
    assert_eq!(failed["delivery"], "failed");
    assert!(failed.s("error").contains("切替待ち"));
    assert_eq!(pending()?, original);
    assert_eq!(count()?, history);
    let after = db.chat(home)?;
    for k in [
        "agent",
        "session",
        "pid",
        "token",
        "launch",
        "switch_permission",
    ] {
        assert_eq!(after[k], waiting[k]);
    }
    // A hand-written slash prompt still follows the ordinary path. No process is started.
    let post = send(
        "chat.sendChecked",
        &json!({"chat":home,"botId":bot,"body":"/goal clear",
        "expectedEnvironment":p["expectedEnvironment"],"expectedRoot":db.root,"attachments":[]}),
    )?;
    let taken = claim()?;
    if platform::program(agents::launch("codex").0).is_some() {
        let (chat, _, message) = taken.context("ordinary send did not switch")?;
        assert_eq!(chat["agent"], "codex");
        assert!(chat["switch_permission"].is_null());
        assert_eq!(message["id"], post["message"]);
        assert!(!store::chat_goal::guarded(&message));
        assert_eq!(count()?.n("n"), history.n("n") + 2);
    } else {
        assert!(taken.is_none());
        assert_eq!(db.chat(home)?["session"], "session");
    }
    let settled = count()?;
    assert!(claim()?.is_none());
    assert_eq!(count()?, settled);
    Ok(())
}
