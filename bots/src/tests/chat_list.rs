use super::*;

#[test]
fn chat_list_search_tabs_and_addresses() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let home = lab.a.s("chat");
    let call = |op, p| call_owner(db, op, p);
    let args = json!({"botId":bot});
    let hidden = call("bots.session.start", args.clone())?["chat"].clone();
    db.call(
        "chat.tab",
        &json!({"chat":hidden,"bot":bot,"visible":false}),
    )?;
    let first = call("bots.session.start", json!({"botId":bot,"background":true}))?["chat"].clone();
    assert_ne!(hidden, first);
    assert!(db.chat(first.as_str().unwrap())?.yes("tab_hidden"));
    let second = call("bots.session.start", args.clone())?;
    assert_eq!(second["sessionId"], first);
    assert_eq!(second["reused"], true);
    assert!(!db.chat(first.as_str().unwrap())?.yes("tab_hidden"));
    let set = |title| call("bots.session.start", json!({"botId":bot,"title":title}));
    let phrase = set("red blue")?["chat"].clone();
    let words = set("red and blue")?["chat"].clone();
    let search = |query| {
        call(
            "bots.chats.search",
            json!({"query":query,"botId":bot,"limit":1}),
        )
    };
    let result = search("Red Blue")?;
    assert_eq!(result["matches"][0]["chatId"], phrase);
    assert_eq!(result["more"], 1);
    assert!(search("").is_err());
    let id = words.as_str().unwrap();
    db.add(id, "owner", "old-content", false, &V::Null)?;
    db.add(id, "agent", "reply", false, &V::Null)?;
    // The last preview remains visible. Older text needs the opted-in index.
    assert_eq!(search("reply")?["matches"][0]["chatId"], words);
    assert_eq!(search("old-content")?["matches"], json!([]));
    let raw = call("search", json!({"bot":bot,"query":"old-content"}))?;
    assert_eq!(raw["matches"][0]["chatId"], words);
    assert_eq!(raw["hits"][0]["chat"], words);
    let denied = call(
        "bots.chats.search",
        json!({"botId":bot,"person":"other","query":"old-content"}),
    )?;
    assert_eq!(denied["hits"], json!([]));
    assert_eq!(denied["chats"], json!([]));
    let disabled = call(
        "bots.chats.search",
        json!({"botId":bot,"searchBody":false,"query":"old-content"}),
    )?;
    assert_eq!(disabled["matches"], json!([]));
    for op in [
        "bots.session.start",
        "bots.chatTree",
        "bots.chats.search",
        "chat.tab",
        "chat.delete",
        "bots.chat.reset",
    ] {
        assert!(call(op,json!({"bot":bot,"chat":first,"expectedRoot":"/a-different-root","visible":false,"confirm":true,"query":"red"})).is_err(),"{op}");
    }
    assert!(
        call(
            "bots.chat.reset",
            json!({"botId":bot,"callerSessionId":words})
        )
        .is_err()
    );
    assert_eq!(
        call("bots.chats.unseen", json!({"chat":words}))?["unseen"],
        json!({})
    );
    db.call("chat.tab", &json!({"chat":first,"visible":false}))?;
    let no = call(
        "bots.chats.adoptContinuedHome",
        json!({"replacedSessionId":home,"nextSessionId":first,"botId":bot}),
    )?;
    assert_eq!(no["adopted"], false);
    let close = call(
        "bots.chats.close",
        json!({"chatIds":[home,first,first],"botId":bot}),
    )?;
    for (row, expected) in
        close["chats"]
            .as_array()
            .unwrap()
            .iter()
            .zip(["refused", "closed", "already-closed"])
    {
        assert_eq!(row["status"], expected);
    }
    assert!(
        call(
            "bots.chats.close",
            json!({"chatIds":vec![home;101],"botId":bot})
        )
        .is_err()
    );
    let remove = json!({"bot":bot,"chat":phrase,"confirm":true,"ifPresent":true});
    assert_eq!(db.call("chat.delete", &remove)?["deleted"], phrase);
    assert_eq!(db.call("chat.delete", &remove)?["missing"], true);
    assert!(db.chat(home).is_ok());
    Ok(())
}

#[test]
fn folder_changes_reject_stale_edits() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let add = |name: &str| db.call("folder.save", &json!({"name":name, "folderDialog":true}));
    add("older")?;
    let label = "長".repeat(55);
    add(&label)?;
    assert!(add(&"長".repeat(56)).is_err());
    assert!(add("OLDER").is_err());
    let snapshot = db.call("snapshot", &json!({}))?;
    assert_eq!(snapshot["folders"][0], label);
    let style = &snapshot["folderStyles"][0];
    let id = &style["folderId"];
    let edit =
        json!({"name":label,"old":label,"expectedFolderId":id,"expectedStyle":style,"icon":"X"});
    db.call("folder.save", &edit)?;
    assert!(db.call("folder.save", &edit).is_err());
    let entry = json!({"entries":[{"id":lab.a["bot"],"kind":"bot"}],"folder":label,"action":"move","expectedFolderId":id,"layoutOnly":true});
    db.call("sidebar.apply", &entry)?;
    let remove = json!({"old":label,"name":"","expectedFolderId":id,"expectedMembers":[]});
    assert!(db.call("folder.save", &remove).is_err());
    db.call("folder.save", &json!({"old":label,"name":""}))?;
    add(&label)?;
    assert!(db.call("folder.save", &remove).is_err());
    assert!(db.call("sidebar.apply", &entry).is_err());
    assert_eq!(db.bot(lab.a.s("bot"))?["folder"], "");
    Ok(())
}

#[test]
fn home_handover_keeps_questions_and_restrictive_permissions() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let old = lab.a.s("chat");
    let item = lab
        .work(
            "item.add",
            json!({"chat":old,"title":"納期"}),
            &mut Effects::default(),
        )?
        .n("item");
    db.exec(
        "INSERT INTO questions(item,origin,prompt,options) VALUES(?,?,'いつ','[]')",
        params![item, old],
    )?;
    db.exec(
        "INSERT INTO settings(name,value) VALUES('chat.permission/'||?,'read')",
        [old],
    )?;
    let next = call_owner(db, "bots.chat.reset", json!({"chat":old}))?;
    let new = next.s("sessionId");
    assert_ne!(new, old);
    assert_eq!(db.chat(new)?["permission_choice"], "read");
    assert!(db.chat(old)?.yes("tab_hidden"));
    let side = call_owner(db, "bots.session.start", json!({"botId":bot}))?;
    let target = side.s("sessionId");
    let adopted = call_owner(
        db,
        "bots.chats.adoptContinuedHome",
        json!({"botId":bot,"replacedSessionId":new,"nextSessionId":target}),
    )?;
    assert_eq!(adopted["adopted"], true);
    assert!(db.has("SELECT 1 FROM questions q JOIN items i ON q.item=i.id WHERE q.item=?1 AND q.origin=?2 AND i.chat=?2 AND q.canceled=0 AND q.answer IS NULL",params![item,target])?);
    assert_eq!(db.chat(target)?["permission_choice"], "read");
    assert!(call_owner(db, "bots.chats.open", json!({"callerSessionId":target})).is_err());
    assert!(
        call_owner(
            db,
            "bots.chats.open",
            json!({"callerSessionId":target,"botId":lab.b["bot"],"chatId":lab.b["chat"]})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn task_first_message_is_scoped_and_idempotent() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let first = call_owner(
        db,
        "bots.session.start",
        json!({"botId":bot,"firstMessage":true}),
    )?;
    let mut p = json!({"chat":first["sessionId"],"botId":lab.b["bot"],"firstMessage":true,
        "body":" 試験\n","nonce":"first","attachments":[],"expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root});
    let send = |p: &V| {
        db.tx(true, || {
            rooms::change(db, "chat.sendChecked", p, &mut Effects::default())
        })
    };
    assert!(send(&p).is_err());
    p["botId"] = json!(bot);
    p["expectedRevision"] = first["startRevision"].clone();
    p["expectedAgent"] = first["startAgent"].clone();
    p["expectedPermission"] = first["startPermission"].clone();
    for key in ["expectedRevision", "expectedAgent", "expectedPermission"] {
        let mut stale = p.clone();
        stale[key] = json!("stale");
        assert!(send(&stale).is_err());
    }
    let received = send(&p)?;
    assert_eq!(send(&p)?["message"], received["message"]);
    p["body"] = json!("別の内容");
    assert!(send(&p).is_err());
    p["nonce"] = json!("second");
    assert!(send(&p).is_err());
    assert_eq!(
        db.one(
            "SELECT body FROM messages WHERE id=?",
            params![received["message"]]
        )?["body"],
        " 試験\n"
    );
    Ok(())
}

#[test]
fn home_guard_keeps_pending_permissions_and_raw_input() -> Result<()> {
    for name in ["chat.switch", "chat.blockedSwitch"] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let old = lab.a.s("chat");
        let bot = lab.a.s("bot");
        db.exec(
            "UPDATE bots SET agent='claude',permission='standard' WHERE id=?",
            [bot],
        )?;
        db.exec("UPDATE chats SET agent='codex' WHERE id=?", [old])?;
        db.exec(
            "INSERT INTO settings(name,value) VALUES(?,?)",
            params![
                format!("{name}/{old}"),
                json!({"permission":"read"}).to_string()
            ],
        )?;
        let msg = db.add(old, "owner", "\t/compact", true, &V::Null)?;
        let rotate = || {
            db.tx(true, || {
                chats::reset(db, &json!({"chat":old,"bot":bot}), &mut Effects::default())
            })
        };
        for prefix in ["\t", "\n", "　"] {
            db.exec(
                "UPDATE messages SET body=? WHERE id=?",
                params![format!("{prefix}/compact"), msg],
            )?;
            assert!(rotate().is_err());
            assert_eq!(db.chat(old)?["kind"], "home");
        }
        let input = "\t原文　\n";
        db.exec(
            "UPDATE messages SET body=?, delivery='held',steer=1 WHERE id=?",
            params![input, msg],
        )?;
        let moved = rotate()?;
        let again = Store::open(&db.root)?;
        let home = again.chat(moved.s("chat"))?;
        assert_eq!(
            provider::settings(&home, &again.bot(bot)?, &V::Null)["permission"],
            "read"
        );
        assert!(again.has("SELECT 1 FROM messages WHERE id=? AND chat=? AND delivery='held' AND body=? AND steer=0",params![msg,home["id"],input])?);
    }
    Ok(())
}

#[test]
fn home_stop_failure_keeps_history_and_lease() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let old = lab.a.s("chat");
    let bot = lab.a.s("bot");
    let side = db.new_chat(&db.bot(bot)?, "保護", "chat", &V::Null)?;
    db.exec(
        "UPDATE chats SET token='unverified',pid=1234 WHERE bot=?",
        [bot],
    )?;
    let mid = db.add(old, "owner", "履歴", false, &V::Null)?;
    assert!(call_owner(db, "bots.chat.reset", json!({"bot":bot,"chat":old})).is_err());
    assert!(
        call_owner(
            db,
            "bots.chats.adoptContinuedHome",
            json!({"bot":bot,"chat":old,"next":side})
        )
        .is_err()
    );
    assert!(
        db.call(
            "chat.delete",
            &json!({"bot":bot,"chat":side,"confirm":true})
        )
        .is_err()
    );
    assert!(call_owner(db, "bots.chats.close", json!({"chat":side})).is_err());
    let again = Store::open(&db.root)?;
    for id in [old, &side] {
        let saved = again.chat(id)?;
        assert!(!saved.yes("closed") && !saved.yes("tab_hidden"));
        assert_eq!(saved["token"], "unverified");
        assert_eq!(saved.n("pid"), 1234);
    }
    assert_eq!(again.chat(old)?["kind"], "home");
    assert_eq!(again.chat(&side)?["kind"], "chat");
    assert!(again.has(
        "SELECT 1 FROM messages WHERE chat=? AND id=?",
        params![old, mid]
    )?);
    assert!(!again.has(
        "SELECT 1 FROM settings WHERE name='chat.deleted/'||?",
        [&side]
    )?);
    db.exec("UPDATE chats SET token=NULL,pid=NULL WHERE bot=?", [bot])?;
    let lock = runtime::lock(db, old)?;
    assert!(call_owner(db, "bots.chat.reset", json!({"bot":bot,"chat":old})).is_err());
    drop(lock);
    assert!(call_owner(db, "bots.chat.reset", json!({"bot":bot,"chat":old})).is_ok());
    Ok(())
}

#[test]
fn home_continuation_keeps_bot_defaults_and_receipts() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let old = lab.a.s("chat");
    let bot = lab.a.s("bot");
    let mid = db.add(old, "agent", "前の返答", false, &V::Null)?;
    let request = json!({"botId":bot,"chat":old,"expectedRevision":db.bot(bot)?["revision"],
        "expectedLast":mid,"continueHome":true,"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    let next = call_owner(db, "bots.chats.adoptContinuedHome", request.clone())?;
    assert_eq!(next["adopted"], true);
    assert!(call_owner(db, "bots.chats.adoptContinuedHome", request).is_err());
    assert!(db.has(
        "SELECT 1 FROM messages WHERE chat=? AND body='前の返答'",
        [next.s("chat")]
    )?);
    let side = db.new_chat(&db.bot(bot)?, "別設定", "chat", &V::Null)?;
    db.exec(
        "UPDATE chats SET model='test-side',agent_effort='low' WHERE id=?",
        [&side],
    )?;
    db.exec(
        "INSERT INTO settings(name,value) VALUES('chat.speed/'||?,'fast')",
        [&side],
    )?;
    let before = db.bot(bot)?;
    call_owner(
        db,
        "bots.chats.adoptContinuedHome",
        json!({"bot":bot,"chat":next["chat"],"next":side}),
    )?;
    let again = Store::open(&db.root)?;
    let after = again.bot(bot)?;
    for key in ["agent", "model", "effort", "service_tier"] {
        assert_eq!(before[key], after[key]);
    }
    let home = again.chat(&side)?;
    assert_eq!(home["kind"], "home");
    assert_eq!(home["model"], "test-side");
    assert_eq!(home["agent_effort"], "low");
    assert_eq!(home["service_tier"], "fast");
    assert!(again.chat(next.s("chat"))?.yes("tab_hidden"));
    Ok(())
}

#[test]
fn chat_background_and_batch_close_stay_scoped() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let start = |bg| {
        call_owner(
            db,
            "bots.session.start",
            json!({"botId":bot,"background":bg}),
        )
    };
    let front = start(false)?;
    let back = start(true)?;
    assert_ne!(front["chat"], back["chat"]);
    assert_eq!(start(true)?["chat"], back["chat"]);
    let again = Store::open(&db.root)?;
    assert!(!again.chat(front.s("chat"))?.yes("tab_hidden"));
    assert!(again.chat(back.s("chat"))?.yes("tab_hidden"));
    let other = db.new_chat(&db.bot(lab.b.s("bot"))?, "他", "chat", &V::Null)?;
    let waiting = db.new_chat(&db.bot(bot)?, "再開", "chat", &V::Null)?;
    let mid = db.add(&waiting, "owner", "再開予約", false, &V::Null)?;
    db.exec(
        "INSERT INTO continuations(chat,message,due,requested) VALUES(?,?,1,1)",
        params![waiting, mid],
    )?;
    assert!(
        call_owner(
            db,
            "bots.chats.close",
            json!({"chatIds":[front["chat"],other]})
        )
        .is_err()
    );
    let result = call_owner(
        db,
        "bots.chats.close",
        json!({"botId":bot,"callerSessionId":back["chat"],"chatIds":["missing",other,waiting,back["chat"],front["chat"],front["chat"]]}),
    )?;
    let states = result["chats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.s("status"))
        .collect::<Vec<_>>();
    assert_eq!(
        states,
        [
            "refused",
            "refused",
            "refused",
            "refused",
            "closed",
            "already-closed"
        ]
    );
    assert!(!again.chat(&other)?.yes("closed"));
    assert!(again.has("SELECT 1 FROM continuations WHERE chat=?", [&waiting])?);
    assert_eq!(
        call_owner(db, "bots.chats.close", json!({"chat":front["chat"]}))?["chats"][0]["status"],
        "already-closed"
    );
    assert!(
        db.call(
            "chat.tab",
            &json!({"bot":bot,"chat":front["chat"],"visible":true,"ifPresent":true})
        )?
        .yes("missing")
    );
    assert!(
        call_owner(
            db,
            "bots.chats.search",
            json!({"botId":lab.b["bot"],"callerSessionId":back["chat"],"query":"他"})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn task_thread_revision_and_focus_are_guarded() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let parent = lab.room()?[0]["room"].clone();
    let revision = db
        .one("SELECT revision FROM rooms WHERE id=?", params![parent])?
        .n("revision");
    let create = |rev| {
        call_owner(
            db,
            "bots.groups.newThread",
            json!({"groupId":parent,"revision":rev,"openTab":false}),
        )
    };
    assert!(create(revision + 1).is_err());
    assert!(!db.has("SELECT 1 FROM rooms WHERE main=?", params![parent])?);
    let thread = create(revision)?;
    assert_eq!(thread["group"]["revision"], revision);
    assert!(thread["chat"].is_string());
    assert!(!db.has("SELECT 1 FROM settings WHERE name='ui.open'", [])?);
    db.exec(
        "UPDATE rooms SET revision=revision+1 WHERE coalesce(main,id)=?",
        params![parent],
    )?;
    let send = json!({"groupId":parent,"revision":revision,"threadId":thread["threadId"],"messageId":Uuid::new_v4().to_string(),"text":"元の文"});
    assert!(call_owner(db, "bots.groups.send", send).is_err());
    assert!(!db.has("SELECT 1 FROM messages WHERE body='元の文'", [])?);
    assert!(!db.has("SELECT 1 FROM settings WHERE name='ui.open'", [])?);
    Ok(())
}

#[test]
fn chat_folder_identity_survives_legacy_and_implicit_creation() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    db.exec("INSERT INTO folders(name) VALUES('ＡＢ')", [])?;
    db.exec("DELETE FROM settings WHERE name='folder.id/ＡＢ'", [])?;
    let again = Store::open(&db.root)?;
    let first = again.one("SELECT value FROM settings WHERE name='folder.id/ＡＢ'", [])?;
    assert!(
        db.call(
            "folder.save",
            &json!({"name":"ab","folderDialog":true,"expectedFolders":[]})
        )
        .is_err()
    );
    db.call(
        "folder.save",
        &json!({"name":"","old":"ＡＢ","expectedFolderId":first["value"]}),
    )?;
    db.exec("INSERT INTO folders(name) VALUES('ＡＢ')", [])?;
    let second = again.one("SELECT value FROM settings WHERE name='folder.id/ＡＢ'", [])?;
    assert_ne!(first, second);
    assert!(
        db.call(
            "folder.save",
            &json!({"name":"ＡＢ","old":"ＡＢ","expectedFolderId":first["value"],"icon":"X"})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn home_unread_only_retires_failed_requests() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let old = lab.a.s("chat");
    let sender = lab.b.s("chat");
    let root = db.add(sender, "owner", "依頼", false, &V::Null)?;
    let mail = json!({"root":root,"source":sender,"purpose":"question","reply_to":root});
    let held = db.add(old, "peer", "保留", false, &mail)?;
    let failed = db.add(old, "peer", "不達", false, &mail)?;
    db.exec("UPDATE messages SET delivery='held' WHERE id=?", [held])?;
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [failed])?;
    let mut fx = Effects::default();
    let result = db.tx(true, || {
        chats::reset(db, &json!({"bot":lab.a["bot"],"chat":old}), &mut fx)
    })?;
    let again = Store::open(&db.root)?;
    assert!(again.has("SELECT 1 FROM messages WHERE chat=? AND id=? AND outcome='' AND consumed=0 AND delivery='held'",params![result["chat"],held])?);
    assert!(again.has(
        "SELECT 1 FROM messages WHERE chat=? AND id=? AND outcome='failed' AND consumed=1",
        params![old, failed]
    )?);
    assert!(again.has(
        "SELECT 1 FROM messages WHERE chat=? AND role='failure' AND reply_to=?",
        params![sender, failed]
    )?);
    Ok(())
}

#[test]
fn chat_worker_hits_are_limited_per_group_seat() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = db.bot(lab.a.s("bot"))?;
    let parent = lab.room()?;
    let second = db.call(
        "room.create",
        &json!({"name":"別チーム","members":[lab.a["bot"],lab.b["bot"]]}),
    )?;
    for (seats, count) in [(parent, 9), (rooms::members(db, second.s("room"))?, 5)] {
        let seat = seats.iter().find(|s| s["bot"] == bot["id"]).unwrap();
        for n in 0..count {
            let worker = db.new_chat(
                &bot,
                &format!("対象語 {n}"),
                "worker",
                &json!({"parent":seat["id"]}),
            )?;
            let item = lab.work(
                "item.add",
                json!({"chat":lab.a["chat"],"title":format!("確認 {n}")}),
                &mut Effects::default(),
            )?;
            db.exec("INSERT INTO dispatches(worker,parent,item,state,created,ended) VALUES(?,?,?,'reported',1,2)",params![worker,seat["id"],item["item"]])?;
        }
    }
    let result = call_owner(
        db,
        "bots.chats.search",
        json!({"botId":bot["id"],"query":"対象語"}),
    )?;
    assert_eq!(result["matches"][0]["chatId"], lab.a["chat"]);
    let keys = result["matches"][0]["workerKeys"].as_array().unwrap();
    assert_eq!(keys.len(), 13);
    for worker in result["chats"][0]["workers"].as_array().unwrap() {
        assert!(keys.contains(&worker["dispatchKey"]));
        assert!(worker.s("dispatchKey").parse::<i64>().is_ok());
    }
    Ok(())
}

#[test]
fn chat_search_relay_and_missing_home_are_scoped() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let old = lab.a.s("chat");
    for method in [
        "bots.chat.reset",
        "bots.chats.open",
        "bots.chats.search",
        "chat.batch-close",
        "chat.close",
        "bots.chats.close",
        "search",
    ] {
        assert!(rpc::machines::inspect_profile_frame(db,json!({"method":method,"params":{"botId":bot,"chat":old,"callerSessionId":old,"query":"照会"}})).is_err());
    }
    for chat in [lab.b.s("chat"), lab.c.s("chat")] {
        db.add(chat, "owner", "照会対象", false, &V::Null)?;
    }
    let results = db.call("search",&json!({"query":"照会","expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,"sidebarBotIds":[lab.b["bot"]]}))?;
    assert_eq!(results["hits"].as_array().unwrap().len(), 1);
    assert_eq!(results["hits"][0]["chat"], lab.b["chat"]);
    db.exec(
        "UPDATE chats SET kind='chat',tab_hidden=1 WHERE id=?",
        [old],
    )?;
    assert!(
        call_owner(
            db,
            "bots.chat.open",
            json!({"botId":bot,"expectedChat":old})
        )
        .is_err()
    );
    db.exec("UPDATE bots SET paused=1 WHERE id=?", [bot])?;
    assert!(call_owner(db, "bots.chat.open", json!({"botId":bot})).is_err());
    db.exec("UPDATE bots SET paused=0 WHERE id=?", [bot])?;
    let next = call_owner(db, "bots.chat.open", json!({"botId":bot}))?;
    let again = Store::open(&db.root)?;
    assert_ne!(next["chat"], old);
    assert_eq!(
        call_owner(&again, "bots.chat.open", json!({"botId":bot}))?["chat"],
        next["chat"]
    );
    Ok(())
}

#[test]
fn chat_owner_writes_reject_agent_and_worker_claims() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let home = lab.a.s("chat");
    let owner = db.bot(lab.a.s("bot"))?;
    let worker = db.new_chat(&owner, "作業中", "worker", &json!({"parent":home}))?;
    db.exec(
        "UPDATE chats SET token='one-generation' WHERE bot=?",
        [owner.s("id")],
    )?;
    let actor = db.chat(home)?;
    let other = lab.b.s("bot");
    let created = call_local(
        db,
        "bots.session.start",
        json!({"botId":other,"firstMessage":true}),
        None,
    )?;
    let target = created.s("chat");
    let args = json!({"chat":target,"bot":other,"botId":other,"body":"所有者の原文","firstMessage":true,
        "expectedRevision":created["startRevision"],"expectedAgent":created["startAgent"],"expectedPermission":created["startPermission"],
        "nonce":"claim-trial","attachments":[],"visible":false,"sessionIds":[target],"seen":27,
        "expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    let before = db.chat(target)?;
    let count = db.one("SELECT count(*) AS n FROM chats", [])?;
    for claim in [
        arguments::session_claim(&actor).unwrap(),
        arguments::session_claim(&db.chat(&worker)?).unwrap(),
        "invalid".to_owned(),
    ] {
        for op in [
            "bots.session.start",
            "local.session",
            "chat.sendChecked",
            "chat.send",
            "chat.tab",
            "chat.new",
            "chat.reopen",
            "bots.chats.seen",
            "chat.seen",
            "chat.batch-seen",
            "chat.unseen",
            "bots.groups.newThread",
            "room.thread",
            "bots.groups.send",
            "room.post",
        ] {
            assert!(
                call_local(db, op, args.clone(), Some(&claim)).is_err(),
                "{op}"
            );
        }
        assert!(
            call_local(
                db,
                "bots.chats.own",
                json!({"botIds":[other]}),
                Some(&claim)
            )
            .is_err()
        );
    }
    let again = Store::open(&db.root)?;
    assert_eq!(again.chat(target)?, before);
    assert_eq!(again.one("SELECT count(*) AS n FROM chats", [])?, count);
    assert!(!again.has("SELECT 1 FROM messages WHERE chat=?", [target])?);
    assert!(!again.has("SELECT 1 FROM settings WHERE name='ui.open'", [])?);
    for mut wrong in [
        json!({"botIds":[other]}),
        json!({"botId":other}),
        json!({"bot":other}),
        json!({"viewerChat":target}),
        json!({"callerSessionId":target}),
        json!({"sidebarBotIds":[other]}),
    ] {
        assert!(bind_chat_actor(db, &actor, &mut wrong).is_err());
    }
    let mut own = json!({"botIds":[actor["bot"]]});
    bind_chat_actor(db, &actor, &mut own)?;
    let result = call_owner(db, "bots.chats.own", own)?;
    let rows = result["rows"].as_array().unwrap();
    assert!(!rows.is_empty() && rows.iter().all(|r| r["bot"] == actor["bot"]));
    call_local(
        db,
        "chat.tab",
        json!({"chat":target,"bot":other,"visible":false}),
        None,
    )?;
    assert!(again.chat(target)?.yes("tab_hidden"));
    Ok(())
}

#[test]
fn chat_reopen_is_idempotent_and_clears_background() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let start = |db: &Store| {
        call_owner(
            db,
            "bots.session.start",
            json!({"botId":bot,"background":true}),
        )
    };
    let side = start(db)?;
    let id = side.s("chat");
    let old = db.chat(id)?;
    let request = json!({"chat":id,"bot":bot,"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,
        "expectedKind":"chat","expectedCreated":old["created"]});
    let marker = |db: &Store| {
        db.has(
            "SELECT 1 FROM settings WHERE name='chat.background/'||?",
            [id],
        )
    };
    assert!(marker(db)? && old.yes("tab_hidden"));
    call_owner(db, "bots.chats.close", json!({"botId":bot,"chatIds":[id]}))?;
    assert!(!marker(db)? && db.chat(id)?.yes("closed"));
    for key in [
        "bot",
        "chat",
        "expectedRoot",
        "expectedEnvironment",
        "expectedCreated",
        "expectedKind",
    ] {
        let mut stale = request.clone();
        stale[key] = json!("wrong");
        assert!(call_local(db, "chat.reopen", stale, None).is_err(), "{key}");
        assert!(db.chat(id)?.yes("closed"));
    }
    db.exec(
        "INSERT INTO settings(name,value) VALUES('chat.background/'||?,'1')",
        [id],
    )?;
    let another = Store::open(&db.root)?;
    assert_eq!(
        call_local(db, "chat.reopen", request.clone(), None)?["reopened"],
        true
    );
    assert!(!marker(&another)?);
    assert_eq!(
        call_local(&another, "chat.reopen", request.clone(), None)?["reopened"],
        false
    );
    db.exec(
        "INSERT INTO settings(name,value) VALUES('chat.background/'||?,'1')",
        [id],
    )?;
    let back = start(&another)?;
    assert_ne!(back["chat"], id);
    assert!(another.chat(back.s("chat"))?.yes("tab_hidden"));
    assert!(!another.chat(id)?.yes("closed") && !another.chat(id)?.yes("tab_hidden"));
    db.call("chat.close", &json!({"bot":bot,"chat":id}))?;
    db.call("chat.close", &json!({"bot":bot,"chat":id}))?;
    assert!(!marker(&another)? && another.chat(id)?.yes("closed"));
    assert!(call_local(&another, "chat.reopen", request, None)?.yes("reopened"));
    assert_eq!(start(db)?["chat"], back["chat"]);
    Ok(())
}

#[test]
fn chat_manual_adoption_rechecks_version_and_agent() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let old = lab.a.s("chat");
    let bot = lab.a.s("bot");
    let side = db.new_chat(&db.bot(bot)?, "続ける会話", "chat", &V::Null)?;
    let pending = db.add(old, "owner", "待機中の原文", true, &V::Null)?;
    db.exec("UPDATE messages SET delivery='held' WHERE id=?", [pending])?;
    let mut request = json!({"botId":bot,"chat":old,"next":side,"expectedRevision":db.bot(bot)?["revision"],
        "expectedAgent":db.chat(&side)?["agent"],"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    let another = Store::open(&db.root)?;
    let adopt = |p: V| call_owner(db, "bots.chats.adoptContinuedHome", p);
    another.exec("UPDATE bots SET revision=revision+1,agent='claude',model='other-agent',effort='high' WHERE id=?",[bot])?;
    let changed = another.bot(bot)?;
    assert!(adopt(request.clone()).is_err());
    assert_eq!(db.bot(bot)?, changed);
    request["expectedRevision"] = changed["revision"].clone();
    another.exec("UPDATE chats SET agent='claude' WHERE id=?", [&side])?;
    assert!(adopt(request.clone()).is_err());
    assert_eq!(db.bot(bot)?, changed);
    assert_eq!(db.chat(old)?["kind"], "home");
    assert!(!db.chat(old)?.yes("tab_hidden"));
    assert_eq!(db.chat(&side)?["kind"], "chat");
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND chat=? AND body='待機中の原文' AND delivery='held'",
        params![pending, old]
    )?);
    request["expectedAgent"] = json!("claude");
    assert!(adopt(request.clone())?.yes("adopted"));
    assert!(adopt(request).is_err());
    assert_eq!(another.chat(&side)?["kind"], "home");
    assert_eq!(another.bot(bot)?["model"], "other-agent");
    assert!(another.has(
        "SELECT 1 FROM messages WHERE id=? AND chat=? AND delivery='held'",
        params![pending, side]
    )?);
    Ok(())
}
