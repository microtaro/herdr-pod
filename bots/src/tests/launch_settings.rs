use super::*;

fn profile_launch(db: &Store, bot: &str, updates: V) -> Result<V> {
    db.call(
        "bot.controls",
        &json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":updates}),
    )
}

fn expected_launch(db: &Store, id: &str) -> Result<V> {
    let mut expected = compose_expected(db, id)?;
    let chat = db.chat(id)?;
    if !chat["service_tier"].is_null() {
        expected["serviceTier"] = chat["service_tier"].clone();
    }
    Ok(expected)
}

#[test]
fn reserved_home_edits_and_commands_preserve_target_and_record_first_input() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let home = lab.a.s("chat");
    db.exec("UPDATE chats SET session='codex-origin' WHERE id=?", [home])?;
    db.add(home, "owner", "Earlier history", false, &V::Null)?;
    profile_launch(
        db,
        bot,
        json!({"agent":"claude","launch":{"model":"sonnet","options":{"effort":"medium"}}}),
    )?;
    let pending = db.one(
        "SELECT value FROM settings WHERE name='chat.switch/'||?",
        [home],
    )?;
    db.call(
        "chat.configure",
        &json!({"chat":home,"expected":compose_expected(db, home)?,
        "agent":"codex","effort":"high","adoptModel":false}),
    )?;
    assert_eq!(db.bot(bot)?["agent"], "claude");
    assert_eq!(db.bot(bot)?["effort"], "medium");
    assert_eq!(db.chat(home)?["agent_effort"], "high");
    assert_eq!(
        db.one(
            "SELECT value FROM settings WHERE name='chat.switch/'||?",
            [home]
        )?,
        pending
    );
    let enqueue = |body| -> Result<V> {
        let receipt = db.tx(true, || {
            rooms::change(
                db,
                "chat.send",
                &json!({"chat":home,"body":body}),
                &mut Effects::default(),
            )
        })?;
        db.one(
            "SELECT * FROM messages WHERE id=?",
            [receipt["message"].as_i64().unwrap()],
        )
    };
    let compact = enqueue("/compact notes")?;
    let mut chat = db.chat(home)?;
    let b = db.bot(bot)?;
    assert!(
        chats::follow_home_agent(db, &mut chat, &b, &compact, || panic!(
            "command must keep the provider"
        ))?
        .is_none()
    );
    assert_eq!(db.chat(home)?["session"], "codex-origin");
    let ordinary = enqueue("First on Claude")?;
    let available = platform::program(agents::launch("claude").0).is_some();
    let released = std::cell::Cell::new(false);
    let error = chats::follow_home_agent(db, &mut chat, &b, &ordinary, || released.set(true))?;
    assert_eq!(released.get(), available);
    if available {
        assert!(error.is_none());
        let handoff = db.one(
            "SELECT value FROM settings WHERE name='chat.provider/'||?",
            [home],
        )?;
        let handoff: V = serde_json::from_str(handoff.s("value"))?;
        assert_eq!(handoff["firstMessage"], ordinary["id"]);
        assert!(handoff.n("divider") > ordinary.n("id"));
    } else {
        assert!(error.is_some());
        assert_eq!(db.chat(home)?["session"], "codex-origin");
    }
    Ok(())
}

#[test]
fn provider_switch_checks_chat_bot_and_approval_support_before_releasing() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let created = db.call(
        "bot.save",
        &json!({"name":"Claude","agent":"claude","permission":"accept-edits"}),
    )?;
    let chat = created.s("chat");
    let bot = created.s("bot");
    db.exec(
        "UPDATE chats SET session='claude-origin' WHERE id=?",
        [chat],
    )?;
    db.call(
        "chat.configure",
        &json!({"chat":chat,"permission":"ask","expected":compose_expected(db, chat)?}),
    )?;
    let before = db.chat(chat)?;
    let before_bot = db.bot(bot)?;
    let switch = |to| {
        db.call("chat.configure", &json!({"chat":chat,"expected":compose_expected(db, chat)?,"agent":to,"model":"","effort":""}))
    };
    assert!(switch("codex").is_err());
    assert_eq!(db.bot(bot)?, before_bot);
    assert_eq!(db.chat(chat)?, before);
    let home = lab.a.s("chat");
    let own = lab.a.s("bot");
    assert!(profile_launch(db, own, json!({"agent":"pi","launch":null})).is_err());
    assert_eq!(db.chat(home)?["agent"], "codex");
    let mut seat = lab
        .room()?
        .into_iter()
        .find(|seat| seat["bot"] == own)
        .unwrap();
    let mut target = db.bot(own)?;
    target["agent"] = json!("pi");
    assert!(chats::follow_group_member(db, &mut seat, &target).is_err());
    assert_eq!(db.chat(seat.s("id"))?["agent"], "codex");
    db.exec(
        "UPDATE chats SET session='codex-original' WHERE id=?",
        [home],
    )?;
    profile_launch(db, own, json!({"agent":"pi","launch":null}))?;
    let mut c = db.chat(home)?;
    let old = db.add(home, "owner", "New", true, &V::Null)?;
    assert!(
        chats::follow_home_agent(
            db,
            &mut c,
            &db.bot(own)?,
            &db.one("SELECT * FROM messages WHERE id=?", [old])?,
            || panic!("unsafe switch released the old CLI")
        )?
        .is_some()
    );
    assert_eq!(db.chat(home)?["session"], "codex-original");
    Ok(())
}

#[test]
fn model_catalog_gateway_and_legacy_profile_updates() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let p = db.profile(db.bot(bot)?)?;
    models::remember(
        Path::new(p.s("home")),
        "codex",
        &[json!({"id":"listed","label":"Display Name","efforts":["high"]})],
    );
    let edit = |model: &str, permission: &str| -> Result<V> {
        let current = db.profile(db.bot(bot)?)?;
        db.call("bot.save", &json!({"bot":bot,"agent":"codex","name":"Renamed","model":model,
            "permission":permission,"revision":current["revision"],"role":current["role"],
            "memory":current["memory"],"roleHash":current["roleHash"],"memoryHash":current["memoryHash"]}))
    };
    let new_chat = |model| db.call("chat.new", &json!({"bot":bot,"title":"Test","model":model}));
    for rejected in ["unlisted", "Display Name", "default"] {
        assert!(edit(rejected, "standard").is_err());
        assert!(new_chat(rejected).is_err());
    }
    assert!(
        edit("Display Name", "standard")
            .unwrap_err()
            .to_string()
            .contains("listed")
    );
    edit("listed", "standard")?;
    new_chat("listed")?;
    edit("", "standard")?;
    db.exec("UPDATE bots SET model='default' WHERE id=?", [bot])?;
    edit("default", "read")?;
    assert_eq!(db.bot(bot)?["model"], "default");
    assert_eq!(db.bot(bot)?["permission"], "read");
    for bad in [
        json!({"setupEdit":{"model":"default"}}),
        json!({"setupEdit":{"agent":"antigravity","model":"example-high","effort":"high"}}),
    ] {
        assert!(arguments::owner(db, "bots.update", json!({"botId":bot,"updates":bad})).is_err());
    }
    Ok(())
}

#[test]
fn effort_only_keeps_bot_model_implicit_and_fast_survives_profile_save() -> Result<()> {
    for default in [None, Some("declared")] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let id = lab.a.s("bot");
        let home = lab.a.s("chat");
        profile_launch(db, id, json!({"launch":{"model":"fixed"}}))?;
        let bot = db.bot(id)?;
        if let Some(model) = default {
            models::remember(
                Path::new(bot.s("home")),
                "codex",
                &[json!({"id":model,"isDefault":true,"efforts":["high","xhigh"]})],
            );
        }
        profile_launch(db, id, json!({"launch":null}))?;
        let model = default.unwrap_or("fixed");
        assert_eq!(db.chat(home)?["model"], model);
        let before = db.bot(id)?;
        let configured = db.call("chat.configure", &json!({"chat":home,"expected":expected_launch(db, home)?,
            "agent":"codex","model":model,"effort":"high","serviceTier":"priority","adoptModel":false}))?;
        assert_eq!(configured["botLaunch"]["model"], "");
        assert_eq!(configured["botLaunch"]["effort"], "");
        assert!(configured["botLaunch"]["serviceTier"].is_null());
        assert_eq!(configured["serviceTier"], "priority");
        assert_eq!(db.bot(id)?, before);
        let reopened = Store::open(&db.root)?;
        let home_cfg = provider::settings(&reopened.chat(home)?, &reopened.bot(id)?, &V::Null);
        assert_eq!(home_cfg["effort"], "high");
        assert_eq!(home_cfg["serviceTier"], "priority");
        db.call(
            "chat.configure",
            &json!({"chat":home,"expected":expected_launch(db, home)?,
            "agent":"codex","effort":"xhigh","adoptModel":false}),
        )?;
        let b = db.profile(db.bot(id)?)?;
        db.call("bot.save",&json!({"bot":id,"agent":b["agent"],"name":"New name","model":b["model"],"effort":b["effort"],
            "permission":b["permission"],"serviceTier":configured["botLaunch"]["serviceTier"],
            "revision":b["revision"],"role":b["role"],"memory":b["memory"],"roleHash":b["roleHash"],"memoryHash":b["memoryHash"]}))?;
        let home_cfg = provider::settings(&db.chat(home)?, &db.bot(id)?, &V::Null);
        assert_eq!(home_cfg["effort"], "xhigh");
        assert_eq!(home_cfg["serviceTier"], "priority");
        let new_chat = db.call(
            "chat.new",
            &json!({"bot":id,"title":"New","inheritLaunch":true}),
        )?;
        let new_cfg = provider::settings(&db.chat(new_chat.s("chat"))?, &db.bot(id)?, &V::Null);
        assert_eq!(new_cfg["model"], "");
        assert_eq!(new_cfg["effort"], "");
        assert!(new_cfg["serviceTier"].is_null());
        db.call("chat.configure", &json!({"chat":home,"expected":expected_launch(db, home)?,
            "agent":"codex","model":model,"effort":"high","serviceTier":"priority","adoptModel":true}))?;
        assert_eq!(db.bot(id)?["model"], model);
        assert_eq!(db.bot(id)?["service_tier"], "priority");
        assert!(db.chat(home)?["service_tier"].is_null());
        db.call(
            "chat.configure",
            &json!({"chat":home,"expected":expected_launch(db, home)?,
            "agent":"codex","model":model,"effort":"xhigh","adoptModel":false}),
        )?;
        assert_eq!(db.bot(id)?["effort"], "xhigh");
        assert_eq!(db.bot(id)?["service_tier"], "priority");
        db.call("chat.configure", &json!({"chat":home,"expected":expected_launch(db, home)?,
            "agent":"codex","model":model,"effort":"xhigh","serviceTier":"default","adoptModel":false}))?;
        assert_eq!(db.bot(id)?["service_tier"], "default");
    }
    Ok(())
}

#[test]
fn profile_launch_only_replaces_home_speed_when_the_model_or_speed_changes() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let home = lab.a.s("chat");
    let profile = |launch| profile_launch(db, id, json!({"launch":launch}));
    let runtime =
        || -> Result<V> { Ok(provider::settings(&db.chat(home)?, &db.bot(id)?, &V::Null)) };
    profile(json!({"model":"fixed"}))?;
    profile(V::Null)?;
    assert_eq!(db.chat(home)?["model"], "fixed");
    db.call(
        "chat.configure",
        &json!({"chat":home,"expected":expected_launch(db, home)?,
        "agent":"codex","effort":"low","serviceTier":"priority","adoptModel":false}),
    )?;
    profile(json!({"options":{"effort":"high"}}))?;
    assert_eq!(runtime()?["effort"], "high");
    assert_eq!(runtime()?["serviceTier"], "priority");
    assert!(db.bot(id)?["service_tier"].is_null());
    // Pinning the ID that the home already uses leaves its speed alone.
    profile(json!({"model":"fixed","options":{"effort":"high"}}))?;
    assert_eq!(runtime()?["serviceTier"], "priority");
    profile(json!({"model":"changed","options":{"effort":"high"}}))?;
    assert_eq!(runtime()?["model"], "changed");
    assert!(runtime()?["serviceTier"].is_null());

    profile(V::Null)?;
    assert_eq!(runtime()?["model"], "changed");
    profile(json!({"options":{"serviceTier":"priority"}}))?;
    assert_eq!(runtime()?["serviceTier"], "priority");
    profile(V::Null)?;
    assert!(runtime()?["serviceTier"].is_null());
    Ok(())
}

#[test]
fn antigravity_variants_share_the_model_pick_scope() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let created = db.call(
        "bot.save",
        &json!({"name":"Antigravity","agent":"agy","model":"neon-low"}),
    )?;
    let id = created.s("bot");
    let home = created.s("chat");
    let directory = db.bot(id)?;
    models::remember(
        Path::new(directory.s("home")),
        "agy",
        &[json!({"id":"neon-low"}), json!({"id":"neon-high"})],
    );
    let set = |chat: &str, model: &str| -> Result<V> {
        let row = db.chat(chat)?;
        let mut p = json!({"chat":chat,"expected":expected_launch(db, chat)?,
            "agent":"agy","model":model,"effort":"","adoptModel":true});
        if let Some(room) = row["room"].as_str() {
            p["room"] = json!(room);
            p["groupRevision"] =
                db.one("SELECT revision FROM rooms WHERE id=?", [room])?["revision"].clone();
        }
        db.call("chat.configure", &p)
    };
    set(home, "neon-high")?;
    let reopened = Store::open(&db.root)?;
    assert_eq!(reopened.bot(id)?["model"], "neon-high");
    assert_eq!(reopened.chat(home)?["model"], "neon-high");
    let side = db.call(
        "chat.new",
        &json!({"bot":id,"title":"Side","inheritLaunch":true}),
    )?;
    let side = side.s("chat");
    assert_eq!(db.chat(side)?["model"], "neon-high");
    set(side, "neon-low")?;
    let room = db.call(
        "room.create",
        &json!({"name":"Test","members":[id,lab.a["bot"]]}),
    )?;
    let seat = rooms::members(db, room.s("room"))?
        .into_iter()
        .find(|c| c["bot"] == id)
        .unwrap();
    set(seat.s("id"), "neon-low")?;
    assert_eq!(db.bot(id)?["model"], "neon-high");
    assert_eq!(db.chat(side)?["model"], "neon-low");
    assert_eq!(db.chat(seat.s("id"))?["model"], "neon-low");
    db.exec("UPDATE chats SET session='agy-origin' WHERE id=?", [home])?;
    let switched = profile_launch(
        db,
        id,
        json!({"agent":"codex","launch":{"model":"new-codex"}}),
    )?;
    assert!(serde_json::from_str::<V>(switched["look"].s("policy"))?.yes("on"));
    let job = db.one("SELECT j.* FROM look_policy l JOIN schedules j ON j.id=l.job WHERE l.bot=?", [id])?;
    assert_eq!(db.chat(home)?["agent"], "agy");
    assert!(look::due(db, &job, now())?.is_none());
    assert!(call_owner(db, "local.look", json!({"bot":id})).is_err());
    assert!(!db.has("SELECT 1 FROM messages WHERE chat=? AND purpose='look'", [home])?);
    set(home, "neon-low")?;
    assert_eq!(db.bot(id)?["agent"], "codex");
    assert_eq!(db.bot(id)?["model"], "new-codex");
    assert_eq!(db.chat(home)?["model"], "neon-low");
    assert!(db.has(
        "SELECT 1 FROM settings WHERE name='chat.switch/'||?",
        [home]
    )?);
    Ok(())
}

#[test]
fn launch_edits_preserve_missing_values_and_drop_explicit_clears() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let save = |updates: V| -> Result<V> {
        let request = arguments::owner(db, "bots.update", json!({"botId":id,"updates":updates}))?;
        db.call("bots.update", &request)?;
        db.bot(id)
    };
    let b = save(json!({"launch":{"model":"astra","options":{"effort":"high","fastMode":true}}}))?;
    assert_eq!(b["model"], "astra");
    assert_eq!(b["effort"], "high");
    assert_eq!(b["service_tier"], "fast");

    let b = save(json!({"setupEdit":{"effort":null}}))?;
    assert_eq!(b["model"], "astra");
    assert_eq!(b["effort"], "");
    assert_eq!(b["service_tier"], "fast");

    let b = save(json!({"setupEdit":{"model":null,"effort":"low"}}))?;
    assert_eq!(b["model"], "");
    assert_eq!(b["effort"], "low");
    assert!(b["service_tier"].is_null());
    let b = save(json!({"setupEdit":{"model":null}}))?;
    assert_eq!(b["effort"], "");
    assert!(serde_json::from_str::<V>(b.s("preferences"))?["launch"].is_null());

    for invalid in [
        json!({"launch":{"model":"default"}}),
        json!({"launch":{"options":{"model":"foreign"}}}),
        json!({"launch":{"model":"astra","options":{"effort":"DEFAULT"}}}),
        json!({"setupEdit":{"model":true}}),
    ] {
        assert!(save(invalid).is_err());
        assert_eq!(db.bot(id)?["revision"], b["revision"]);
    }
    Ok(())
}

#[test]
fn bot_launch_propagates_only_to_home_conversations_and_keeps_cli_handle() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let home = lab.a.s("chat");
    let save = |model: &str, tier: &str| {
        db.call(
            "bot.controls",
            &json!({"bot":bot,"revision":db.bot(bot)?["revision"],
            "updates":{"launch":{"model":model,"options":{"effort":"high","serviceTier":tier}}}}),
        )
    };
    save("before", "priority")?;
    db.exec("UPDATE chats SET session='codex-origin' WHERE id=?", [home])?;
    let on_home = db.call(
        "chat.new",
        &json!({"bot":bot,"title":"Home chat","inheritLaunch":true}),
    )?;
    let on_project = db.new_chat(
        &db.bot(bot)?,
        "Project",
        "chat",
        &json!({
            "cwd": lab.db.root, "model":"project-model", "effort":"low"
        }),
    )?;
    let runtime =
        |id: &str| -> Result<V> { Ok(provider::settings(&db.chat(id)?, &db.bot(bot)?, &V::Null)) };
    assert_eq!(runtime(on_home.s("chat"))?["serviceTier"], "priority");
    save("after", "default")?;
    assert_eq!(db.chat(home)?["session"], "codex-origin");
    assert_eq!(runtime(home)?["model"], "after");
    assert_eq!(runtime(on_home.s("chat"))?["model"], "after");
    assert_eq!(runtime(on_home.s("chat"))?["serviceTier"], "default");
    assert_eq!(runtime(&on_project)?["model"], "project-model");
    assert_eq!(runtime(&on_project)?["effort"], "low");
    assert!(runtime(&on_project)?["serviceTier"].is_null());
    Ok(())
}

#[test]
fn home_provider_switch_preserves_earlier_requests_and_refuses_incompatible_mode() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let home = lab.a.s("chat");
    db.exec("UPDATE chats SET session='codex-origin' WHERE id=?", [home])?;
    db.call(
        "chat.configure",
        &json!({"chat":home,"expected":compose_expected(db, home)?,"permission":"ask"}),
    )?;
    let old = db.add(home, "owner", "Earlier", true, &V::Null)?;
    db.call(
        "bot.controls",
        &json!({"bot":bot,"revision":db.bot(bot)?["revision"],
        "updates":{"agent":"agy","launch":{"model":"neon-high"}}}),
    )?;
    assert_eq!(db.bot(bot)?["agent"], "agy");
    let mut chat = db.chat(home)?;
    assert_eq!(chat["agent"], "codex");
    assert_eq!(chat["session"], "codex-origin");
    let release = || panic!("the active provider must remain intact");
    assert!(
        chats::follow_home_agent(
            db,
            &mut chat,
            &db.bot(bot)?,
            &db.one("SELECT * FROM messages WHERE id=?", [old])?,
            release
        )?
        .is_none()
    );
    let later = db.add(home, "owner", "Later", true, &V::Null)?;
    assert!(
        chats::follow_home_agent(
            db,
            &mut chat,
            &db.bot(bot)?,
            &db.one("SELECT * FROM messages WHERE id=?", [later])?,
            release
        )?
        .is_some()
    );
    assert_eq!(db.chat(home)?["session"], "codex-origin");
    assert!(!db.has(
        "SELECT 1 FROM settings WHERE name='chat.switch/'||?",
        [home]
    )?);
    let reopened=Store::open(&db.root)?;
    let another=reopened.add(home,"owner","second independent request",true,&V::Null)?;
    let mut active=reopened.chat(home)?;
    assert!(chats::follow_home_agent(&reopened,&mut active,&reopened.bot(bot)?,
        &reopened.one("SELECT * FROM messages WHERE id=?",[another])?,release)?.is_some());
    assert_eq!(reopened.chat(home)?["session"],"codex-origin");
    assert_eq!(reopened.chat(home)?["permission_choice"],"ask");
    assert!(reopened.has("SELECT 1 FROM settings WHERE name='chat.blockedSwitch/'||?",[home])?);
    Ok(())
}

#[test]
fn restore_provider_handle_only_before_new_provider_starts() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let c = db.call("chat.new", &json!({"bot":bot,"title":"Continue"}))?;
    let id = c.s("chat");
    db.exec(
        "UPDATE chats SET session='codex-original',launch_arguments='[\"--old\"]' WHERE id=?",
        [id],
    )?;
    let set =
        |agent| -> Result<V> {
            db.call("chat.configure", &json!({
            "chat":id,"expected":compose_expected(db, id)?,"agent":agent,"model":"","effort":""
        }))
        };
    set("claude")?;
    assert!(db.chat(id)?["session"].is_null());
    assert_eq!(db.chat(id)?["launch_arguments"], "[]");
    assert_eq!(
        db.one(
            "SELECT count(*) AS total FROM messages WHERE chat=? AND purpose='provider-switch'",
            [id]
        )?["total"],
        1
    );
    set("codex")?;
    assert_eq!(db.chat(id)?["session"], "codex-original");

    set("claude")?;
    db.exec("UPDATE chats SET session='claude-created' WHERE id=?", [id])?;
    set("codex")?;
    assert!(db.chat(id)?["session"].is_null());
    Ok(())
}

#[test]
fn busy_chat_permission_is_local() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let home = lab.a.s("chat");
    let seats = lab.room()?;
    let seat = seats.iter().find(|v| v["bot"] == lab.a["bot"]).unwrap().s("id");
    let peer = lab.b.s("chat");
    let other = db.chat(peer)?["permission_choice"].clone();
    for (id, state) in [(home, "running"), (seat, "queued")] {
        if id == seat {
            db.exec("UPDATE chats SET model='still-in-use' WHERE id=?", [seat])?;
        }
        let c = db.chat(id)?;
        let mid = db.add(id, "owner", "処理を維持", true, &V::Null)?;
        db.exec("UPDATE messages SET delivery=? WHERE id=?", params![state, mid])?;
        let mut pick = json!({"chat":id, "permission":"ask", "expected":compose_expected(db,id)?});
        if id == seat {
            pick["room"] = c["room"].clone();
            pick["groupRevision"] = db.one("SELECT revision FROM rooms WHERE id=?", [c.s("room")])?["revision"].clone();
        }
        for (key, value) in [("agent", c["agent"].clone()), ("callerSessionId", json!("agent")),
                             ("permission", json!("full-access"))] {
            let mut mixed = pick.clone();
            mixed[key] = value;
            assert!(db.call("chat.configure", &mixed).is_err(), "{key}");
        }
        db.call("chat.configure", &pick)?;
        assert_eq!(db.chat(id)?["permission_choice"], "ask");
        assert_eq!(db.chat(id)?["model"], c["model"]);
        assert_eq!(db.chat(peer)?["permission_choice"], other);
        assert!(db.call("chat.configure", &pick).is_err());
        pick["expected"] = compose_expected(db, id)?;
        pick["permission"] = V::Null;
        db.call("chat.configure", &pick)?;
        assert_eq!(db.chat(id)?["permission_choice"], c["permission_choice"]);
        assert_eq!(db.one("SELECT delivery FROM messages WHERE id=?", [mid])?["delivery"], state);
    }
    Ok(())
}

#[test]
fn permission_defaults_and_individual_picks() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let home = lab.a.s("chat");
    let global = |patch: V| -> Result<V> {
        let mut p = patch;
        p["expectedEnvironment"] = json!(servers::identity(db)?);
        p["expectedRoot"] = json!(db.root);
        if p.get("expected").is_none() {
            p["expected"] = store::home_permissions::defaults(db)?;
        }
        db.call("mods.permissionDefaults", &p)
    };
    let mode = |id:&str| -> Result<V> {
        let c = db.chat(id)?;
        Ok(provider::settings(&c, &db.bot(c.s("bot"))?, &V::Null)["permission"].clone())
    };
    let entries = || -> Result<V> {
        Ok(catalog::record(db,&lab.a["bot"])?["homePermissionFollowed"].clone())
    };
    let configure = |mode: V| db.call("chat.configure",&json!({
        "chat":home,"permission":mode,"expected":compose_expected(db,home)?
    }));
    let initial = store::home_permissions::defaults(db)?;
    assert!(global(json!({"agentPermissionDefault":"full-access"})).is_err());
    assert!(global(json!({"agentPermissionOverrides":{"codex":"auto"}})).is_err());
    global(json!({"agentPermissionDefault":"ask"}))?;
    assert!(global(json!({"agentPermissionDefault":"own","expected":initial})).is_err());
    assert_eq!(mode(home)?, "ask");
    let seats = lab.room()?;
    let seat = seats.iter().find(|v|v["bot"]==bot).unwrap().s("id");
    assert_eq!(mode(seat)?, "ask");
    assert_eq!(entries()?[seat], "ask");
    configure(json!("ask"))?;
    global(json!({"agentPermissionOverrides":{"codex":"own"}}))?;
    assert_eq!(entries()?[home], "picked");
    assert_eq!(mode(home)?, "ask");
    assert_eq!(mode(seat)?, "standard");
    db.tx(true,||store::home_permissions::follow_all(db))?;
    assert_eq!(entries()?[home], "picked");
    configure(V::Null)?;
    assert_eq!(entries()?[home], "own");
    assert_eq!(mode(home)?, "standard");
    global(json!({"agentPermissionDefault":null,"nativeChatPermissionMode":"ask"}))?;
    assert_eq!(mode(home)?, "ask");
    assert_eq!(mode(seat)?, "ask");
    db.exec("UPDATE chats SET closed=1 WHERE id=?", [seat])?;
    profile_launch(db,bot,json!({"permission":"ask"}))?;
    global(json!({"nativeChatPermissionMode":"own"}))?;
    assert_eq!(mode(home)?, "ask");
    profile_launch(db,bot,json!({"permission":null}))?;
    assert!(entries()?[seat].is_null());
    assert_eq!(mode(home)?, "standard");
    assert_eq!(mode(seat)?, "ask");
    global(json!({"agentPermissionDefault":"ask","agentPermissionOverrides":{}}))?;
    let replacement = db.call("local.reset", &json!({"chat":home,"bot":bot}))?;
    let new_home = replacement.s("chat");
    assert_eq!(entries()?[new_home], "ask");
    let adopted = db.new_chat(&db.bot(bot)?, "採用先", "chat", &V::Null)?;
    db.call("local.adopt", &json!({"chat":new_home,"bot":bot,"next":adopted}))?;
    global(json!({"agentPermissionDefault":"own"}))?;
    assert_eq!(mode(&adopted)?, "standard");
    db.call("chat.configure",&json!({"chat":adopted,"permission":"ask","expected":compose_expected(db,&adopted)?}))?;
    let again = db.call("local.reset", &json!({"chat":adopted,"bot":bot}))?;
    assert_eq!(entries()?[again.s("chat")], "picked");
    assert_eq!(mode(again.s("chat"))?, "ask");
    Ok(())
}

#[test]
fn stricter_agent_default_applies_before_first_use() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    db.call("mods.permissionDefaults", &json!({
        "expectedEnvironment":servers::identity(db)?, "expectedRoot":db.root,
        "expected":store::home_permissions::defaults(db)?,
        "agentPermissionOverrides":{"claude":"ask"},
    }))?;
    let first = lab.a.s("chat");
    let second = lab.b.s("chat");
    db.call("chat.configure",&json!({
        "chat":second, "permission":"standard", "expected":compose_expected(db,second)?
    }))?;
    for b in [&lab.a, &lab.b] {
        profile_launch(db, b.s("bot"), json!({"agent":"claude","launch":null}))?;
        assert_eq!(db.chat(b.s("chat"))?["agent"],"claude");
        let id=seats.iter().find(|s|s["bot"]==b["bot"]).unwrap().s("id");
        let mut seat = db.chat(id)?;
        assert_eq!(seat["agent"], "codex");
        db.tx(true,||chats::follow_group_member(db,&mut seat,&db.bot(b.s("bot"))?))?;
        assert_eq!(seat["agent"],"claude");
        assert_eq!(seat["permission_choice"],"ask");
    }
    let snapshot = db.call("snapshot",&json!({"chat":first}))?;
    let chat = |id:&str| snapshot["chats"].as_array().unwrap().iter().find(|c|c["id"]==id).unwrap();
    assert_eq!(chat(first)["permission_choice"], "ask");
    assert_eq!(chat(first)["permission_follow"], "ask");
    assert_eq!(chat(second)["permission_choice"], "standard");
    assert_eq!(chat(second)["permission_follow"], "picked");
    profile_launch(db, lab.a.s("bot"), json!({"agent":"codex","launch":null}))?;
    assert_eq!(db.chat(first)?["permission_choice"], "ask");
    db.tx(true,||store::home_permissions::follow_all(db))?;
    assert_eq!(db.chat(first)?["permission_choice"], "ask");
    db.call("chat.configure",&json!({
        "chat":first, "permission":null, "expected":compose_expected(db,first)?
    }))?;
    assert!(db.chat(first)?["permission_choice"].is_null());
    Ok(())
}
