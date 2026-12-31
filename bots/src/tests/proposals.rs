use super::*;

fn at(db: &Store, method: &str, mut p: V) -> Result<V> {
    p["expectedEnvironment"] = json!(servers::identity(db)?);
    p["expectedRoot"] = json!(db.root);
    call_owner(db, method, p)
}

#[test]
fn proposal_cli_and_origin() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let actor = db.chat(lab.a.s("chat"))?;
    let args = |s: &str| {
        crate::proposals::flags(
            db,
            &actor,
            &s.split_whitespace().map(str::to_owned).collect::<Vec<_>>(),
        )
    };
    for bad in [
        "--template pr-review",
        "--offer --template missing",
        "--offer --name Joe",
        "--offer --purpose x",
        "--offer --name 統括 --purpose review --agent unknown",
        "--offer --template pr-review --on west --worktree z",
        "--offer --template pr-review --destination a",
    ] {
        assert!(args(bad).is_err(), "{bad}");
    }
    let p =
        args("--offer --template pr-review --name Nori --agent codex --model test --effort high")?;
    assert_eq!(p["launch"]["options"]["effort"], "high");
    assert!(!p.s("watches").is_empty() && !p.s("reports").is_empty());
    assert!(profile_cli::run(db, &["create".into(), "--offer".into()], None).is_err());
    let mut invalid = p.clone();
    for (key, value) in [
        ("phone", json!(true)),
        ("expectedRoot", json!("other")),
        ("expectedEnvironment", json!("other")),
        ("pairedDeviceId", json!("other")),
        ("destination", json!({})),
        ("launch", json!({"model":"  "})),
        ("agent", json!("pi")),
        ("agent", json!("bad")),
    ] {
        invalid[key] = value;
        assert!(
            call_owner(db, "bots.createOffer", invalid.clone()).is_err(),
            "{key}"
        );
        invalid = p.clone();
    }
    assert!(
        rpc::machines::prepare_incoming(db, &mut json!({"method":"bots.createOffer","params":p}))
            .is_err()
    );
    let remote = db.add(
        actor.s("id"),
        "owner",
        "代理",
        true,
        &json!({"purpose":"remote"}),
    )?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        [remote],
    )?;
    assert!(call_owner(db, "bots.createOffer", p.clone()).is_err());
    db.exec("DELETE FROM messages WHERE id=?", [remote])?;
    let made = call_owner(db, "bots.createOffer", p)?;
    assert!(made.yes("offered"));
    assert!(!db.has("SELECT 1 FROM bots WHERE name='Nori'", [])?);
    let proposal = db.call("snapshot", &lab.a)?["messages"][0]["card"]["botOffer"].clone();
    assert_eq!(proposal["offerId"], made["offerId"]);
    assert_eq!(proposal["effort"], "high");
    let room = lab.room()?;
    for (name, duplicate) in [("統括", true), ("New", false)] {
        let r = call_owner(
            db,
            "bots.createOffer",
            json!({"callerSessionId":room[0]["id"],"name":name,"purpose":"review"}),
        );
        if duplicate {
            assert_eq!(r?["offered"], false);
        } else {
            assert!(r.is_err());
        }
    }
    let bare = catalog::propose(db, &actor, &json!({"name":"Bare","purpose":"review"}))?;
    let data = db.call("snapshot", &lab.a)?;
    let last = data["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == bare["messageId"])
        .unwrap();
    assert!(last["card"]["botOffer"]["agent"].is_null());
    assert!(call_local(db, "bots.create", json!({}), Some("unknown")).is_err());
    Ok(())
}

#[test]
fn remote_receipts_and_recovery() -> Result<()> {
    let a = Lab::new()?;
    let b = Lab::new()?;
    let src = &a.db;
    let dst = &b.db;
    let proposal = call_owner(
        src,
        "bots.createOffer",
        json!({"name":"Next","purpose":"write","callerSessionId":a.a["chat"]}),
    )?;
    let offer = json!({"botId":a.a["bot"],"offerId":proposal["offerId"]});
    let answer = json!({"botId":a.a["bot"],"offerId":offer["offerId"],"sessionId":a.a["chat"],"text":"Dismiss"});
    assert!(catalog::answer(src, &answer, &mut Effects::default())?.yes("sent"));
    let create = json!({"name":"Next","agent":"codex","greet":false,"permission":"read"});
    let request =
        json!({"offer":offer,"destinationInstallationId":servers::identity(dst)?,"create":create});
    let reserve = |p| at(src, "bots.offer.reserve", p);
    let mut bad = request.clone();
    bad["destinationInstallationId"] = json!(servers::identity(src)?);
    assert!(reserve(bad).is_err());
    for key in ["teammate", "plugin", "phone", "callerSessionId", "shared"] {
        let mut bad = request.clone();
        bad[key] = json!("unknown");
        assert!(reserve(bad).is_err());
    }
    assert!(call_local(src, "bots.offer.reserve", request.clone(), Some("forged")).is_err());
    let mut illegal = request.clone();
    illegal["create"]["handOff"] = json!([]);
    assert!(reserve(illegal).is_err());
    let pending = reserve(request.clone())?;
    assert_eq!(pending, reserve(request.clone())?);
    let mut different = request.clone();
    different["create"]["name"] = json!("Other");
    assert!(reserve(different).is_err());
    assert!(
        src.call("bot.save", &json!({"name":"Next","fromOffer":offer}))
            .is_err()
    );
    let before = pending["reservation"].clone();
    assert_eq!(
        src.call("snapshot", &a.a)?["messages"][0]["card"]["botOffer"]["remote"],
        pending
    );
    assert!(at(dst, "bots.offer.lookup", before.clone())?.is_null());
    let rejected = at(dst, "bots.offer.abandon", before.clone())?;
    assert_eq!(rejected["result"]["state"], "abandoned");
    let delayed = json!({"reservation":before,"create":create});
    assert_eq!(at(dst, "bots.offer.create", delayed)?, rejected);
    assert!(at(src, "bots.offer.settle", rejected.clone())?.is_null());
    assert!(at(src, "bots.offer.settle", rejected.clone())?.is_null());
    let r = reserve(request.clone())?["reservation"].clone();
    assert_ne!(r, before);
    assert!(at(src, "bots.offer.settle", rejected).is_err());
    let mut bad = json!({"reservation":r,"create":create});
    bad["create"]["permission"] = json!("standard");
    assert!(at(dst, "bots.offer.create", bad).is_err());
    assert!(at(src, "bots.offer.lookup", r.clone()).is_err());
    let job = json!({"reservation":r,"create":create});
    let receipt = offers::simulated_create(dst, &job)?;
    assert_eq!(receipt["result"]["state"], "created");
    assert_eq!(at(dst, "bots.offer.create", job.clone())?, receipt);
    assert_eq!(at(dst, "bots.offer.abandon", r.clone())?, receipt);
    let reopen = Store::open(&dst.root)?;
    assert_eq!(at(&reopen, "bots.offer.lookup", r.clone())?, receipt);
    assert_eq!(
        reopen
            .one("SELECT count(*) n FROM bots WHERE name='Next'", [])?
            .n("n"),
        1
    );
    assert_eq!(
        reopen.bot(receipt["result"].s("botId"))?["permission"],
        "read"
    );
    let final_state = at(src, "bots.offer.settle", receipt.clone())?;
    assert_eq!(
        at(&Store::open(&src.root)?, "bots.offer.reservation", offer)?,
        final_state
    );
    let mut modified = receipt.clone();
    modified["result"]["botId"] = json!("other");
    assert!(at(src, "bots.offer.settle", modified).is_err());
    assert!(
        at(
            src,
            "bots.offer.settle",
            json!({"reservation":r,"result":{"state":"abandoned"}})
        )
        .is_err()
    );
    let mut deleted = receipt.clone();
    deleted["result"]["state"] = json!("deleted");
    at(src, "bots.offer.settle", deleted.clone())?;
    assert_eq!(at(src, "bots.offer.settle", receipt)?, deleted);
    assert_eq!(reserve(request)?, deleted);
    Ok(())
}

#[test]
fn staged_agent_is_bound_to_owner_and_applied_only_on_send() -> Result<()> {
    for home in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let bot = lab.a.s("bot");
        let id = if home {
            lab.a["chat"].clone()
        } else {
            db.call("chat.new", &json!({"bot":bot,"title":"side"}))?["chat"].clone()
        };
        let chat = id.as_str().unwrap();
        let mut p = json!({"chat":id,"agent":"claude","model":"","effort":"","expected":compose_expected(db,chat)?,
            "expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,"expectedTarget":null});
        p["shared"] = json!(true);
        assert!(db.call("chat.stageAgent", &p).is_err());
        p["shared"] = V::Null;
        let staged = db.call("chat.stageAgent", &p)?["staged"].clone();
        assert!(staged.is_string() && db.call("chat.stageAgent", &p).is_err());
        assert_eq!(db.chat(chat)?["agent"], "codex");
        assert_eq!(db.bot(bot)?["agent"], "codex");
        assert!(!db.has(
            "SELECT 1 FROM messages WHERE chat=? AND purpose='provider-switch'",
            [chat]
        )?);
        let reopened = Store::open(&db.root)?;
        let snapshot = reopened.call("snapshot", &json!({"chat":chat}))?;
        assert!(
            snapshot["chats"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["id"] == chat && c["staged_target"] == staged)
        );
        p["agent"] = json!("codex");
        p["expectedTarget"] = staged.clone();
        assert!(reopened.call("chat.stageAgent", &p)?["staged"].is_null());
        p["agent"] = json!("claude");
        p["expectedTarget"] = V::Null;
        let staged = db.call("chat.stageAgent", &p)?["staged"].clone();
        let c = db.chat(chat)?;
        let mut message = json!({"chat":chat,"botId":bot,"body":"hi","nonce":"send-once","stagedTarget":null,
            "expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,
            "expectedChat":{"session":c["session"],"launch":c["launch"],"cwd":c["cwd"],"agent":c["agent"]}});
        assert!(db.call("chat.sendChecked", &message).is_err());
        message["stagedTarget"] = staged;
        db.call("chat.sendChecked", &message)?;
        assert_eq!(db.chat(chat)?["agent"], "claude");
        assert_eq!(db.bot(bot)?["agent"], if home { "claude" } else { "codex" });
        assert!(!db.has(
            "SELECT 1 FROM settings WHERE name='chat.target/'||?",
            [chat]
        )?);
        if !home {
            assert!(db.has(
                "SELECT 1 FROM messages WHERE chat=? AND purpose='provider-switch'",
                [chat]
            )?);
        }
    }
    Ok(())
}

#[test]
fn memory_receipts_are_private_to_the_written_turn() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let b = db.bot(lab.a.s("bot"))?;
    let c = db.chat(lab.a.s("chat"))?;
    let home = Path::new(b.s("home"));
    let before = "- A\n";
    db.update_note(&b, "MEMORY.md", before)?;
    let m = lab.post(&c, "remember")?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        [m.n("id")],
    )?;
    db.exec(
        "INSERT INTO timings(message,started) VALUES(?,?)",
        params![m["id"], now()],
    )?;
    let window = memorylog::Window::start(db, &b, &c, &m)?;
    let mut edits = provider::Edits::default();
    edits.codex(home,&json!({"type":"fileChange","status":"completed",
        "changes":[{"path":"MEMORY.md","diff":"@@ -1 +1,3 @@\n-- A\n+- NEW\n+- token=hide_me\n+# index"},
        {"path":"memory/work.md"},{"path":"outside.md"}]}));
    memorylog::witness(db, m.n("id"), &b, &edits)?;
    atomic(&home.join("MEMORY.md"), "- NEW\n- token=hide_me\n# index\n")?;
    atomic(&home.join("memory/work.md"), "example")?;
    window.settle_turn(db, Some(before), &edits)?;
    let snapshot = db.call("snapshot", &lab.a)?;
    let note = &snapshot["messages"][0]["memoryUpdate"];
    assert_eq!(note["botId"], b["id"]);
    assert!(note["added"].to_string().contains("NEW"));
    // A raw file edit may not silently forget facts. The guard restores A.
    assert_eq!(note["removed"], json!([]));
    let open = memorylog::Window::start(db, &b, &c, &m)?;
    let prior = context::read_memory(home).unwrap();
    let forgotten = memory::change_as(
        db,
        "memory.forget",
        &json!({"bot":b["id"],"callerSessionId":c["id"],"fact":"A"}),
        None,
    )?;
    assert!(forgotten.yes("forgot"));
    open.settle_turn(db, Some(&prior), &provider::Edits::default())?;
    let after = db.call("snapshot", &lab.a)?;
    assert!(
        after["messages"][0]["memoryUpdate"]["removed"]
            .to_string()
            .contains("- A")
    );
    assert_eq!(note["notes"], json!(["work.md"]));
    assert!(note.yes("otherChanges"));
    assert!(!note.to_string().contains("hide_me") && !note.to_string().contains("digest"));
    for page in [
        json!({"chat":c["id"]}),
        json!({"chat":c["id"],"before":m.n("id")+1,"limit":1}),
    ] {
        let full = call_local(db, "snapshot", page.clone(), None)?;
        assert!(full["messages"][0]["memoryUpdate"].is_object());
        for who in [
            "shareViewer",
            "shared",
            "teammate",
            "plugin",
            "viewerChat",
            "workerItem",
            "pairedDeviceId",
        ] {
            let mut restricted = page.clone();
            restricted[who] = json!(true);
            let shared = db.call("snapshot", &restricted)?;
            assert!(shared["messages"][0]["memoryUpdate"].is_null(), "{who}");
            let mut frame = json!({"method":"snapshot","params":page});
            frame[who] = json!(true);
            assert!(store::offers::frame_owner(&frame).is_err());
        }
        let other = db.chat(lab.b.s("chat"))?;
        let token = arguments::session_claim(&other).unwrap_or_else(|| "worker.token".into());
        for claim in [token.as_str(), "worker.token"] {
            assert!(call_local(db, "snapshot", page.clone(), Some(claim)).is_err());
            let frame = json!({"method":"snapshot","params":page,"localCaller":claim});
            assert!(store::offers::frame_owner(&frame).is_err());
        }
    }
    db.exec("DELETE FROM revisions WHERE bot=?", params![b["id"]])?;
    assert_eq!(
        db.call("snapshot", &lab.a)?["messages"][0]["memoryUpdate"]["added"],
        json!([])
    );
    Ok(())
}

#[test]
fn list_uses_owner_view_and_omits_unavailable_counts() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let list = |p| call_owner(db, "bots.list", p);
    assert!(list(json!({"shared":true})).is_err());
    let empty = catalog::listing(db, &json!({}), &json!("absent"))?;
    for key in ["waits", "needsYou", "pairedServerAskBotIds", "webhooks"] {
        assert!(empty.get(key).is_none());
    }
    let owner = json!({"expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,
        "view":{"sortBy":"name","hidePausedBots":true,"workerDisplay":{"status":false,"timestamp":42}}});
    db.call("sidebar.saveView", &owner)?;
    assert!(db.call("sidebar.saveView", &json!({"view":{}})).is_err());
    db.call("folder.save", &json!({"name":"Docs"}))?;
    db.exec(
        "UPDATE bots SET folder='Docs' WHERE id=?",
        params![lab.a["bot"]],
    )?;
    let result = list(json!({}))?;
    let view = &result["botSidebarView"];
    assert_eq!(view["sortBy"], "name");
    assert_eq!(view["hidePausedBots"], true);
    assert_eq!(view["workerDisplay"]["timestamp"], true);
    assert_eq!(view["workerDisplay"]["status"], false);
    assert_eq!(
        result["botSidebarFolders"]["folders"][0]["keys"][0],
        format!("bot:{}", lab.a.s("bot"))
    );
    assert!(result["bots"][0]["itemActivityMarks"].is_object());
    assert!(result.get("webhooks").is_none());
    assert!(result["waits"].is_object());
    assert_eq!(result["threadReplies"], false);
    let mine = list(json!({"viewerChat":lab.a["chat"]}))?;
    assert_eq!(mine["bots"].as_array().unwrap().len(), 1);
    assert!(mine.get("botSidebarFolders").is_none());
    Ok(())
}

#[test]
fn proposal_frames_and_selected_registration() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let actor = db.chat(lab.a.s("chat"))?;
    let mut p = json!({"name":"A","purpose":"review","callerSessionId":actor["id"]});
    let prepared = crate::proposals::prepare(db, &actor, &p)?;
    p["expectedEnvironment"] = json!("other");
    assert!(crate::proposals::append(db, &actor, &p, &prepared).is_err());
    for key in [
        "teammate",
        "pairedDeviceId",
        "phone",
        "pluginId",
        "teammateId",
        "workerItem",
        "viewerChat",
    ] {
        for method in [
            "bots.create",
            "bot.save",
            "bots.createOffer",
            "offer.create",
            "machine.callChecked",
            "machine.call",
        ] {
            let mut frame =
                json!({"method":method,"params":{"fromOffer":{"botId":"a","offerId":"b"}}});
            frame[key] = json!(true);
            assert!(offers::frame_owner(&frame).is_err(), "{key} {method}");
            if !matches!(method, "offer.create" | "bots.createOffer") {
                frame[key] = V::Null;
                frame["params"][key] = json!(true);
                assert!(offers::frame_owner(&frame).is_err(), "{key} {method}");
            }
        }
    }
    assert!(!db.has("SELECT 1 FROM messages WHERE purpose='bot-offer'", [])?);
    db.exec("INSERT INTO pod_servers(id,machine,core,name,cli,created) VALUES('B','box','first','Lab','cli',1)",[])?;
    let bindings = crate::proposals::bindings(db)?;
    let selected = json!([{"environmentId":"B","core":"first","binding":bindings["B"],"runtime":{"kind":"listener","id":"same"}}]);
    let routes = crate::proposals::verify_routes(db, &selected)?;
    let runtime = &routes[0]["offerRuntime"];
    crate::proposals::runtime_matches(runtime, runtime)?;
    assert!(
        crate::proposals::runtime_matches(runtime, &json!({"kind":"listener","id":"replacement"}))
            .is_err()
    );
    assert!(crate::proposals::runtime_matches(runtime, &json!({"kind":"direct"})).is_err());
    assert!(crate::proposals::runtime_matches(&V::Null, &V::Null).is_err());
    db.exec("UPDATE pod_servers SET core='second' WHERE id='B'", [])?;
    assert!(crate::proposals::verify_routes(db, &selected).is_err());
    let reserve =
        json!({"expectedOfferRoutes":selected,"offer":{"botId":actor["bot"],"offerId":"absent"}});
    assert!(
        call_local(db, "bots.offer.reserve", reserve, None)
            .unwrap_err()
            .to_string()
            .contains("登録先")
    );
    Ok(())
}

#[test]
fn clear_stale_stage_then_send() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("chat");
    let c = db.chat(id)?;
    let mut request = json!({"chat":id,"agent":"claude","model":"","effort":"","expected":compose_expected(db,id)?,
        "expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,"expectedTarget":null});
    let target = db.call("chat.stageAgent", &request)?["staged"].clone();
    let other = Store::open(&db.root)?;
    other.exec(
        "UPDATE bots SET revision=revision+1 WHERE id=?",
        params![c["bot"]],
    )?;
    other.exec(
        "INSERT INTO settings(name,value) VALUES('chat.switch/'||?,?)",
        params![id, json!({"permission":"read"})],
    )?;
    let mut send = json!({"chat":id,"botId":c["bot"],"body":"hi","nonce":"stale-send","stagedTarget":target,
        "expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,
        "expectedChat":{"session":c["session"],"launch":c["launch"],"cwd":c["cwd"],"agent":c["agent"]}});
    assert!(db.call("chat.sendChecked", &send).is_err());
    let snap = other.call("snapshot", &json!({"chat":id}))?;
    let saved = &snap["chats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap()["staged_target"];
    assert_eq!(saved, &target);
    request["expected"] = compose_expected(db, id)?;
    request["agent"] = c["agent"].clone();
    assert!(other.call("chat.stageAgent", &request).is_err());
    request["expectedTarget"] = saved.clone();
    assert!(other.call("chat.stageAgent", &request)?["staged"].is_null());
    assert_eq!(db.chat(id)?["switch_permission"], "read");
    send["stagedTarget"] = V::Null;
    db.call("chat.sendChecked", &send)?;
    assert_eq!(db.chat(id)?["agent"], c["agent"]);
    Ok(())
}

#[test]
fn simultaneous_offer_failure_and_later_retry() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let actor = db.chat(lab.a.s("chat"))?;
    let card = catalog::propose(db, &actor, &json!({"name":"Later","purpose":"review"}))?;
    let p = json!({"name":"Later","agent":"codex","fromOffer":{"botId":actor["bot"],"offerId":card["offerId"]}});
    let waiting = offers::flight(db, &p)?;
    let mut bad = p.clone();
    bad["name"] = json!("東");
    // Two overlapping requests observe the same failure even if the second
    // supplied a valid name. Only a fresh request may try again.
    let failed = db.call("bot.save", &bad).unwrap_err();
    let same = waiting
        .run(|| panic!("duplicate ran"), |_| Ok(()))
        .unwrap_err();
    assert_eq!(failed.to_string(), same.to_string());
    assert!(!db.has("SELECT 1 FROM bots WHERE name='Later'", [])?);
    let mut p = p;
    p["greet"] = json!(true);
    let mut fx = Effects::default();
    let second = offers::flight(db, &p)?;
    let bot =
        offers::flight(db, &p)?.run(|| offers::save_without_wake(db, &p, &mut fx), |_| Ok(()))?;
    assert_eq!(fx.wake, vec![bot.s("chat")]);
    assert_eq!(second.run(|| panic!("duplicate ran"), |_| Ok(()))?, bot);
    assert_eq!(db.call("bot.save", &p)?["bot"], bot["bot"]);
    assert_eq!(
        db.one(
            "SELECT COUNT(*) AS total FROM messages WHERE chat=? AND purpose='greeting'",
            [bot.s("chat")]
        )?
        .n("total"),
        1
    );
    assert_eq!(
        db.one(
            "SELECT COUNT(*) AS count FROM messages WHERE chat=? AND purpose='bot-created'",
            [actor.s("id")]
        )?
        .n("count"),
        1
    );
    Ok(())
}
