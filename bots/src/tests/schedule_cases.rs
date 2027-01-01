use super::*;

// Exercise the owner boundary but leave all queued work inside the temp store.
#[test]
fn authoring_scope_and_prechecks() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seat = lab
        .room()?
        .into_iter()
        .find(|c| c["bot"] == lab.a["bot"])
        .unwrap();
    let mut p = json!({"name":"    ","agentId":seat["agent"],"prompt":"点検\n原文",
        "rrule":"FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;BYHOUR=9;BYMINUTE=0","dtstart":1,
        "timezone":"UTC","enabled":false,"creationKey":"first",
        "bot":{"botId":lab.a["bot"],"runsIn":"chat","resultsTo":"chat","chat":{"sessionId":seat["id"]}},
        "callerSessionId":lab.b["chat"],"precheck":{"command":"  skip  "}});
    let create = |p: &V| call_owner(db, "automation.create", p.clone());
    assert!(create(&p).is_err());
    p["callerSessionId"] = lab.a["chat"].clone();
    let saved = create(&p)?;
    assert_eq!(saved["automation"]["name"], "Untitled automation");
    assert_eq!(saved["automation"]["prompt"], p["prompt"]);
    assert_eq!(saved["automation"]["workspaceId"], V::Null);
    assert_eq!(
        saved["automation"]["precheck"],
        json!({"command":"skip","timeoutSeconds":60})
    );
    assert!(create(&p)?.yes("duplicate"));
    let id = saved.n("job");
    assert_eq!(
        db.rows(
            "SELECT 1 FROM messages WHERE chat=? AND json_extract(card,'$.automationSaved.id')=?",
            params![lab.a["chat"], id]
        )?
        .len(),
        1
    );
    let version = db
        .one("SELECT version FROM schedules WHERE id=?", [id])?
        .n("version");
    let update = |caller: &V, patch: V| {
        call_owner(
            db,
            "automation.update",
            json!({"id":id,"expectedVersion":version,"callerSessionId":caller,"updates":patch}),
        )
    };
    assert!(
        update(
            &lab.b["chat"],
            json!({"bot":{"botId":lab.b["bot"],"runsIn":"new","resultsTo":"owner"}})
        )
        .is_err()
    );
    for patch in [
        json!({"precheck":{"timeoutSeconds":601}}),
        json!({"precheck":{"timeoutSeconds":0}}),
        json!({"launchSetupPatch":{"arguments":{"kind":"value","value":"--model unsafe"}}}),
        json!({"on":[{"kind":"webhook"}]}),
    ] {
        assert!(update(&lab.a["chat"], patch).is_err());
    }
    let edited = update(&lab.a["chat"], json!({"precheck":{"timeoutSeconds":600}}))?;
    assert_eq!(
        edited["automation"]["precheck"],
        json!({"command":"skip","timeoutSeconds":600})
    );
    assert!(update(&lab.a["chat"], json!({"enabled":true})).is_err());
    assert!(
        call_owner(
            db,
            "automation.delete",
            json!({"id":id,"expectedRoot":"not-the-source"})
        )
        .is_err()
    );
    assert!(db.has("SELECT 1 FROM schedules WHERE id=?", [id])?);
    Ok(())
}

fn due(db: &Store, chat: &V, title: &str, at: i64) -> Result<i64> {
    let rule = format!("{} * * * *", (at / 60000) % 60);
    let j = call_owner(
        db,
        "automation.create",
        json!({"chat":chat,"title":title,"prompt":"点検",
        "days":"cron","at":rule,"dtstart":1,"timezone":"UTC","enabled":true,"missedRunGraceMinutes":720}),
    )?;
    db.exec(
        "UPDATE schedules SET next_run=?,wake_at=? WHERE id=?",
        params![at, at, j["job"]],
    )?;
    Ok(j.n("job"))
}
fn tick(db: &Store) -> Result<()> {
    db.tx(true, || schedule::tick(db, &mut Effects::default()))
}

#[test]
fn isolated_due_rows_and_recovery() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let at = (now() / 60000 - 10) * 60000;
    let bad = due(db, &lab.a["chat"], "破損", at)?;
    db.exec("UPDATE schedules SET at='invalid' WHERE id=?", [bad])?;
    let good = due(db, &lab.a["chat"], "通常", at)?;
    tick(db)?;
    let second = Store::open(&db.root)?;
    tick(&second)?;
    assert_eq!(
        db.rows(
            "SELECT id FROM executions WHERE job=? AND status='skipped_unavailable'",
            [bad]
        )?
        .len(),
        1
    );
    let runs = db.rows("SELECT * FROM executions WHERE job=?", [good])?;
    assert_eq!(runs.len(), 1);
    let mid = runs[0].n("message");
    schedule::recover_schedule(db, now())?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='queued'",
        [mid]
    )?);
    call_owner(
        &second,
        "automation.update",
        json!({"id":good,"updates":{"enabled":false}}),
    )?;
    let paused = db.one("SELECT * FROM schedules WHERE id=?", [good])?;
    assert!(paused["next_run"].is_null());
    assert!(schedule::shown(&paused, now())? > at);
    schedule::recover_schedule(db, now())?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='failed'",
        [mid]
    )?);
    call_owner(db, "automation.delete", json!({"id":good}))?;
    assert!(!db.has("SELECT 1 FROM executions WHERE job=?", [good])?);
    assert!(db.has("SELECT 1 FROM messages WHERE id=?", [mid])?);
    Ok(())
}

#[test]
fn only_retry_confirmed_transport_failure() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let at = (now() / 60000 - 10) * 60000;
    let job = due(db, &lab.a["chat"], "点検", at)?;
    tick(db)?;
    let mid = db
        .one("SELECT message FROM executions WHERE job=?", [job])?
        .n("message");
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [mid])?;
    db.exec(
        "UPDATE executions SET created=? WHERE message=?",
        params![now() - 130000, mid],
    )?;
    db.exec(
        "INSERT OR REPLACE INTO timings(message,dispatch_failure) VALUES(?,'unconfirmed')",
        [mid],
    )?;
    tick(db)?;
    assert_eq!(
        db.rows("SELECT id FROM executions WHERE job=?", [job])?
            .len(),
        1
    );
    db.exec(
        "UPDATE timings SET dispatch_failure='transport' WHERE message=?",
        [mid],
    )?;
    tick(db)?;
    tick(db)?;
    assert_eq!(
        db.rows(
            "SELECT id FROM executions WHERE job=? AND scheduled_for=?",
            params![job, at]
        )?
        .len(),
        2
    );
    Ok(())
}

#[test]
fn retained_rules_are_not_new_rules() -> Result<()> {
    for (days, at) in [
        ("cron", "0xF 9 * * MON"),
        ("rrule", "RRULE:FREQ=DAILY;BYHOUR=9;BYMINUTE=15"),
    ] {
        let old = json!({"enabled":true,"days":days,"at":at,"timezone":"UTC","dtstart":1});
        assert!(schedule::validate_schedule(&old).is_err());
        assert!(schedule::next_at(&old, 1)?.is_some());
    }
    Ok(())
}

#[test]
fn repeated_hour_and_sparse_cron() -> Result<()> {
    let at = 1_730_611_800_000_i64; // first 01:30 on a Sunday with two 01:30s
    let next = |days: &str, expr: &str| {
        schedule::next_at(
            &json!({"days":days,"at":expr,"dtstart":1,
        "timezone":"America/New_York","enabled":true}),
            at,
        )
    };
    assert_eq!(
        next("rrule", "FREQ=HOURLY;BYMINUTE=30")?,
        Some(at + 3600000)
    );
    assert_eq!(next("cron", "30 1 * * *")?, Some(at + 25 * 3600000));
    assert_eq!(
        next("cron", "*/30 1 * * *")?,
        Some(at + 24 * 3600000 + 1800000)
    );
    assert_eq!(next("cron", "*/30 0-6 * * *")?, Some(at + 1800000));
    let validate = |days: &str, at: &str| {
        schedule::validate_schedule(&json!({"days":days,"at":at,"timezone":"UTC"}))
    };
    for good in [
        "*/30 0-6 * * *",
        "5 6 31 FEB MON",
        "0 9 * JAN SAT-SUN",
        "0 9 29 FEB *",
    ] {
        validate("cron", good)?;
    }
    for bad in [
        "*/100 * * * *",
        "0 9 31 FEB *",
        "0 0 * * */8",
        "0 0 0 * * *",
        "1,,3 2 * * *",
    ] {
        assert!(validate("cron", bad).is_err());
    }
    validate(
        "rrule",
        "FREQ=WEEKLY;BYDAY=MO,MO;INTERVAL=1;BYSECOND=0;WKST=SU;",
    )?;
    assert!(validate("rrule", "FREQ=DAILY;BYHOUR=3;BYHOUR=4").is_err());
    let old =
        json!({"enabled":true,"days":"rrule","at":"FREQ=DAILY;BYHOUR=3;BYHOUR=4","timezone":"UTC"});
    assert_eq!(schedule::next_at(&old, 1)?, Some(4 * 3600000));
    Ok(())
}

#[test]
fn precheck_flags_and_saved_timeout() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut create = json!({"chat":lab.a["chat"],"title":"時刻","prompt":"確認","days":"daily","at":"09:00","enabled":false});
    let flags = |op: &str, p: &mut V, values: &[&str]| {
        jobs::precheck_flags(
            op,
            p,
            &values.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
    };
    for bad in ["", "0", "-1", "600.5", "601"] {
        assert!(
            flags(
                "automation.create",
                &mut create.clone(),
                &["--precheck-timeout", bad]
            )
            .is_err()
        );
    }
    flags(
        "automation.create",
        &mut create,
        &["--precheck", "echo first", "--precheck-timeout=75"],
    )?;
    let id = call_owner(db, "automation.create", create)?.n("job");
    let edit = |args: &[&str]| -> Result<V> {
        let mut p = json!({"id":id});
        flags("automation.update", &mut p, args)?;
        Ok(call_owner(db, "automation.update", p)?["automation"]["precheck"].take())
    };
    assert_eq!(
        edit(&["--precheck", "  echo second "])?,
        json!({"command":"echo second","timeoutSeconds":75})
    );
    assert_eq!(
        edit(&["--precheck-timeout=42"])?,
        json!({"command":"echo second","timeoutSeconds":42})
    );
    assert_eq!(edit(&["--precheck="])?, V::Null);
    assert!(edit(&["--precheck-timeout", "42"]).is_err());
    Ok(())
}

#[test]
fn delete_withdraws_queued_turn_and_keeps_claim_guard() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let job = due(db, &lab.a["chat"], "取消", (now() / 60000 - 10) * 60000)?;
    tick(db)?;
    let mid = db
        .one("SELECT message FROM executions WHERE job=?", [job])?
        .n("message");
    let remove = || call_owner(db, "automation.delete", json!({"id":job}));
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    assert!(remove().is_err());
    db.exec("UPDATE messages SET delivery='queued' WHERE id=?", [mid])?;
    assert!(remove()?.yes("removed"));
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='canceled'",
        [mid]
    )?);
    assert!(!db.has("SELECT 1 FROM executions WHERE job=?", [job])?);
    assert!(
        call_owner(db, "automation.show", json!({"id":job}))
            .unwrap_err()
            .to_string()
            .contains("automation_not_found")
    );
    Ok(())
}

#[test]
fn default_chat_look_guard_and_manual_supersession() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = db.bot(lab.a.s("bot"))?;
    let chat = db.new_chat(&bot, "保守", "chat", &json!({}))?;
    let create = |default: bool| {
        call_owner(
            db,
            "automation.create",
            json!({"callerSessionId":chat,"runsInDefault":default,
        "name":"反復","prompt":"確認","agentId":bot["agent"],"dtstart":1,"enabled":false,
        "bot":{"botId":bot["id"],"runsIn":"new","resultsTo":"owner"},"rrule":"0 * * * *"}),
        )
    };
    let mid = db.add(
        &chat,
        "automation",
        "見回り",
        true,
        &json!({"purpose":"look"}),
    )?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    assert!(create(true).is_err());
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [mid])?;
    let auto = create(true)?["automation"].take();
    assert_eq!(auto["bot"]["chat"]["sessionId"], chat);
    assert!(auto["bot"]["chat"].yes("homeIfGone"));
    assert!(create(false)?["automation"]["bot"]["chat"].is_null());
    let job = due(db, &lab.a["chat"], "回復", (now() / 60000 - 10) * 60000)?;
    tick(db)?;
    let mid = db
        .one("SELECT message FROM executions WHERE job=?", [job])?
        .n("message");
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [mid])?;
    db.exec(
        "UPDATE executions SET created=? WHERE message=?",
        params![now() - 130000, mid],
    )?;
    db.exec(
        "INSERT OR REPLACE INTO timings(message,dispatch_failure) VALUES(?,'transport')",
        [mid],
    )?;
    db.tx(true, || {
        schedule::change(db, "job.run", &json!({"job":job}), &mut Effects::default())
    })?;
    tick(db)?;
    assert_eq!(
        db.rows(
            "SELECT id FROM executions WHERE job=? AND slot IS NOT NULL",
            [job]
        )?
        .len(),
        1
    );
    Ok(())
}

#[test]
fn wait_retry_claim_and_retirement() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let saved = call_owner(
        db,
        "automation.create",
        json!({
            "name":"一度だけ","prompt":"点検","agentId":db.bot(lab.a.s("bot"))?["agent"],
            "rrule":"FREQ=DAILY;BYHOUR=0;BYMINUTE=0","dtstart":253370764800000_i64,
            "bot":{"botId":lab.a["bot"],"runsIn":"chat","resultsTo":"chat"},
            "once":{"by":now()+60000}
        }),
    )?;
    let job = saved.n("job");
    let due_at = now() - 1000;
    db.exec(
        "UPDATE schedules SET deadline=? WHERE id=?",
        params![due_at, job],
    )?;
    tick(db)?;
    let runs = || db.rows("SELECT * FROM executions WHERE job=? ORDER BY id", [job]);
    assert!(schedule::claimed_waits(db)?.contains(&job));
    assert!(
        call_owner(
            db,
            "automation.delete",
            json!({"id":job,"expectedUnclaimed":true})
        )
        .is_err()
    );
    schedule::recover_schedule(db, now() + 86400000)?;
    for (attempt, minutes) in [2_i64, 5, 15, 30, 60].into_iter().enumerate() {
        let prior = runs()?;
        assert_eq!(prior.len(), attempt + 1);
        let run = prior.last().unwrap();
        let mid = run.n("message");
        assert_eq!(run["scheduled_for"], due_at);
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND delivery='queued'",
            [mid]
        )?);
        db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [mid])?;
        db.exec(
            "INSERT OR REPLACE INTO timings(message,dispatch_failure) VALUES(?,'transport')",
            [mid],
        )?;
        assert_eq!(schedule::claimed_waits(db)?.contains(&job), attempt == 4);
        tick(db)?;
        assert_eq!(runs()?.len(), attempt + 1);
        // Advance the simulated age of every attempt, preserving the order
        // whose latest timestamp the scheduler checks for the next retry.
        db.exec(
            "UPDATE executions SET created=created-? WHERE job=?",
            params![minutes * 60000, job],
        )?;
        tick(db)?;
    }
    assert!(!db.has("SELECT 1 FROM schedules WHERE id=?", [job])?);
    assert_eq!(runs()?.len(), 5);
    Ok(())
}

#[test]
fn stale_patch_rebases_only_before_target_change() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let second = Store::open(&db.root)?;
    let owner = db.bot(lab.a.s("bot"))?;
    let id = call_owner(
        db,
        "automation.create",
        json!({
            "name":"初期","agentId":owner["agent"],"prompt":"元の依頼","enabled":false,
            "rrule":"FREQ=DAILY;BYHOUR=9","dtstart":1,
            "bot":{"botId":owner["id"],"runsIn":"chat","resultsTo":"chat"}
        }),
    )?
    .n("job");
    let pending = || {
        arguments::owner(
            db,
            "automation.update",
            json!({"id":id,"updates":{"prompt":"変更後の依頼"}}),
        )
    };
    let write = |p: &V| db.tx(true, || jobs::save(db, p));
    let rename = pending()?;
    call_owner(
        &second,
        "automation.update",
        json!({"id":id,"updates":{"name":"別窓からの変更"}}),
    )?;
    let merged = write(&rename)?;
    assert_eq!(merged["automation"]["name"], "別窓からの変更");
    assert_eq!(merged["automation"]["prompt"], "変更後の依頼");
    let edit = |patch: V| {
        call_owner(
            &second,
            "automation.update",
            json!({"id":id,"updates":patch}),
        )
    };
    let changes = |patch: V| -> Result<()> {
        let old = arguments::owner(
            db,
            "automation.update",
            json!({"id":id,"updates":{"prompt":"古い条件での依頼"}}),
        )?;
        edit(patch)?;
        assert!(
            write(&old)
                .unwrap_err()
                .to_string()
                .contains("automation_changed")
        );
        assert_eq!(
            db.one("SELECT prompt FROM schedules WHERE id=?", [id])?["prompt"],
            "変更後の依頼"
        );
        Ok(())
    };
    changes(json!({"days":"event","at":"event.x"}))?;
    changes(json!({"at":"event.y"}))?;
    let same = pending()?;
    edit(json!({"rrule":"0 11 * * *"}))?;
    assert_eq!(write(&same)?["automation"]["localEvent"], "event.y");
    changes(json!({"days":"event","at":"event.z"}))?;
    edit(json!({"rrule":"0 12 * * *"}))?;
    let removed = pending()?;
    // Simulate a second client clearing just the combined event.
    second.exec("UPDATE schedules SET definition=json_remove(definition,'$.localEvent'),version=version+1 WHERE id=?",[id])?;
    assert!(
        write(&removed)
            .unwrap_err()
            .to_string()
            .contains("automation_changed")
    );
    let conflict = pending()?;
    call_owner(
        &second,
        "automation.update",
        json!({"id":id,"updates":{
            "bot":{"botId":owner["id"],"runsIn":"new","resultsTo":"chat"}
        }}),
    )?;
    assert!(
        write(&conflict)
            .unwrap_err()
            .to_string()
            .contains("automation_changed")
    );
    Ok(())
}

#[test]
fn overlapping_queued_occurrences_do_not_multiply() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let at = (now() / 60000 - 10) * 60000;
    let id = due(db, &lab.a["chat"], "混雑", at)?;
    let queue = |slot: &str| -> Result<i64> {
        let mid = db.add(
            lab.a.s("chat"),
            "automation",
            "点検",
            true,
            &json!({"purpose":"normal"}),
        )?;
        db.exec("INSERT INTO executions(job,chat,message,slot,created,prompt,spec,scheduled_for) VALUES(?,?,?,?,?,'点検','{}',?)",
            params![id,lab.a["chat"],mid,slot,now(),at-3600000])?;
        Ok(mid)
    };
    let starting = queue("at-a")?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        [starting],
    )?;
    let held = queue("at-b")?;
    tick(db)?;
    let skipped = || {
        db.rows(
            "SELECT * FROM executions WHERE job=? AND status='skipped_unavailable'",
            [id],
        )
    };
    assert_eq!(skipped()?.len(), 1);
    let row = skipped()?.pop().unwrap();
    let spec: V = serde_json::from_str(row.s("spec"))?;
    assert_eq!(spec["errorCode"], "earlierRunQueued");
    let reopened = Store::open(&db.root)?;
    for _ in 0..2 {
        schedule::recover_schedule(&reopened, now())?;
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND delivery='queued'",
            [held]
        )?);
    }
    let next = db
        .one("SELECT next_run FROM schedules WHERE id=?", [id])?
        .n("next_run");
    schedule::recover_schedule(&reopened, next)?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='failed'",
        [held]
    )?);
    tick(db)?;
    assert_eq!(skipped()?.len(), 1);
    assert!(
        db.one("SELECT next_run FROM schedules WHERE id=?", [id])?
            .n("next_run")
            > now()
    );
    Ok(())
}

fn bot_job(lab: &Lab, runs: &str) -> Result<V> {
    let b = lab.db.bot(lab.a.s("bot"))?;
    Ok(
        json!({"name":"日課","agentId":b["agent"],"rrule":"0 9 * * *","dtstart":1,
        "enabled":false,"prompt":"照合","bot":{"botId":b["id"],"runsIn":runs,"resultsTo":"chat"}}),
    )
}
fn manual(db: &Store, job: i64) -> Result<V> {
    db.tx(true, || {
        schedule::change(db, "job.run", &json!({"job":job}), &mut Effects::default())
    })
}
fn related_item(lab: &Lab, run: Option<i64>) -> Result<i64> {
    Ok(lab
        .work(
            "item.add",
            json!({"chat":lab.a["chat"],"title":"点検する仕事","run":run}),
            &mut Effects::default(),
        )?
        .n("item"))
}
fn inspect_related(db: &Store, job: i64, item: i64, cid: &str) -> Result<()> {
    for enabled in [true, false, true] {
        let saved = call_owner(
            db,
            "automation.update",
            json!({"id":job,"updates":{"enabled":enabled,"title":"項目あり"}}),
        )?;
        assert_eq!(saved["automation"].yes("enabled"), enabled);
        assert!(db.has("SELECT 1 FROM schedules s JOIN items i ON i.id=s.item WHERE s.id=?1 AND i.id=?2 AND i.chat=?3 AND s.chat=?3",params![job,item,cid])?);
    }
    let at = (now() / 60000 - 10) * 60000;
    db.exec(
        "UPDATE schedules SET at=?,timezone='UTC' WHERE id=?",
        params![format!("{} * * * *", (at / 60000) % 60), job],
    )?;
    db.exec(
        "UPDATE schedules SET next_run=?1,wake_at=?1 WHERE id=?2",
        params![at, job],
    )?;
    tick(db)?;
    assert!(db.has("SELECT 1 FROM executions e JOIN messages m ON e.message=m.id
        WHERE e.job=?1 AND m.chat=?2 AND e.chat=?2 AND m.item=?3 AND e.slot IS NOT NULL AND m.delivery='queued'",params![job,cid,item])?);
    assert_eq!(manual(db, job)?["chat"], cid);
    assert!(!db.has(
        "SELECT 1 FROM executions e JOIN messages m ON e.message=m.id
        WHERE e.job=?1 AND (m.chat!=?2 OR e.chat!=?2 OR m.item IS NOT ?3)",
        params![job, cid, item]
    )?);
    Ok(())
}
#[test]
fn explicit_targets_and_home_handover() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let b = db.bot(lab.a.s("bot"))?;
    let old = lab.a.s("chat");
    let normal = db.new_chat(&b, "調査", "chat", &V::Null)?;
    let group = lab
        .room()?
        .into_iter()
        .find(|r| r["bot"] == b["id"])
        .unwrap();
    let create = |p: V| call_owner(db, "automation.create", p);
    for chat in [normal.as_str(), group.s("id")] {
        let mut p = bot_job(&lab, "chat")?;
        p["bot"]["chat"] = json!({"sessionId":chat});
        p["reuseSession"] = json!(true);
        assert!(create(p.clone()).is_err());
        for reuse in [V::Null, json!(false)] {
            p["reuseSession"] = reuse;
            let id = create(p.clone())?.n("job");
            let run = manual(db, id)?;
            assert_eq!(run["chat"], chat);
            let e = db.one("SELECT * FROM executions WHERE id=?", [run.n("execution")])?;
            let spec: V = serde_json::from_str(e.s("spec"))?;
            let def: V = serde_json::from_str(spec.s("definition"))?;
            let chosen = db.chat(chat)?;
            assert!(db.has(
                "SELECT 1 FROM messages WHERE id=? AND chat=?",
                params![e["message"], chat]
            )?);
            if chosen["cwd"] == db.chat(old)?["cwd"] {
                assert_eq!(
                    jobs::precheck_session(db, &def, &chosen)?.as_deref(),
                    Some(chat)
                );
            }
            assert!(jobs::precheck_session(db, &def, &db.chat(old)?)?.is_none());
        }
    }
    let mut p = bot_job(&lab, "chat")?;
    p["reuseSession"] = json!(false);
    let item = related_item(&lab, None)?;
    let pinned = related_item(&lab, None)?;
    p["item"] = json!(item);
    let follow = create(p.clone())?.n("job");
    p["item"] = json!(pinned);
    p["bot"]["chat"] = json!({"sessionId":old});
    let fixed = create(p)?.n("job");
    let mut default = bot_job(&lab, "new")?;
    default["runsInDefault"] = json!(true);
    default["callerSessionId"] = json!(old);
    let fresh = create(default)?.n("job");
    for job in [follow, fixed] {
        assert_eq!(manual(db, job)?["chat"], old);
    }
    let mut fx = Effects::default();
    let result = db.tx(true, || chats::reset(db, &lab.a, &mut fx))?;
    let next = result.s("chat");
    let reopened = Store::open(&db.root)?;
    for (job, chat) in [(follow, next), (fixed, old)] {
        let saved = call_owner(&reopened, "automation.show", json!({"id":job}))?;
        assert_eq!(saved["job"]["chat"], chat);
        assert!(db.has(
            "SELECT 1 FROM executions e JOIN messages m ON e.message=m.id
            WHERE e.job=?1 AND m.chat=?2 AND e.chat=?2 AND m.delivery='queued'",
            params![job, chat]
        )?);
        let queued=reopened.one("SELECT message FROM executions WHERE job=? ORDER BY id LIMIT 1",[job])?.n("message");
        assert!(jobs::dispatch::valid(&reopened,&reopened.chat(chat)?,queued)?,"job={job} chat={chat}");
        if chat!=old{
            reopened.add(old,"agent","古い結果",false,&json!({"reply_to":queued}))?;
            let result=jobs::query(&reopened,"automation.runs",&json!({"job":job}))?;
            assert!(!result.to_string().contains("古い結果"));
        }
        assert_eq!(manual(&reopened, job)?["chat"], chat);
    }
    inspect_related(&reopened, follow, item, next)?;
    inspect_related(&reopened, fixed, pinned, old)?;
    let saved = call_owner(db, "automation.show", json!({"id":fresh}))?;
    let def: V = serde_json::from_str(saved["job"].s("definition"))?;
    assert!(def["bot"]["chat"].is_null());
    assert_eq!(def["bot"]["runsIn"], "new");
    assert_eq!(saved["automation"]["bot"]["chat"]["sessionId"], next);
    let run = manual(db, fresh)?;
    assert_eq!(db.chat(run.s("chat"))?["kind"], "auto");
    Ok(())
}

#[test]
fn inherited_and_pinned_launch_after_agent_change() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut p = bot_job(&lab, "new")?;
    let old = p.s("agentId").to_owned();
    let other = if old == "codex" { "claude" } else { "codex" };
    let follow = call_owner(db, "automation.create", p.clone())?.n("job");
    let setup = json!({"agent":old,"launch":{"options":{"reasoningEffort":"medium","untouched":1}},"retained":true});
    p["bot"]["agentSetup"] = setup.clone();
    let pinned = call_owner(db, "automation.create", p.clone())?.n("job");
    p["bot"]["agentSetup"]["launch"]["options"]["permissionMode"] = json!("full");
    assert!(call_owner(db, "automation.create", p).is_err());
    db.exec(
        "UPDATE bots SET agent=? WHERE id=?",
        params![other, lab.a["bot"]],
    )?;
    db.exec(
        "UPDATE chats SET agent=? WHERE id=?",
        params![other, lab.a["chat"]],
    )?;
    for (id, agent) in [(follow, other), (pinned, old.as_str())] {
        let show = || call_owner(db, "automation.show", json!({"id":id}));
        assert_eq!(show()?["automation"]["agentId"], agent);
        for change in [
            json!({"title":"変更"}),
            json!({"enabled":true}),
            json!({"enabled":false}),
        ] {
            call_owner(db, "automation.update", json!({"id":id,"updates":change}))?;
            let saved = show()?;
            assert_eq!(saved["automation"]["agentId"], agent);
            if id == pinned {
                assert_eq!(saved["automation"]["bot"]["agentSetup"], setup);
            } else {
                assert!(saved["automation"]["bot"]["agentSetup"].is_null());
            }
        }
        let execution = manual(db, id)?;
        let chat = db.chat(execution.s("chat"))?;
        assert_eq!(chat["agent"], agent);
        if id == pinned {
            assert_eq!(chat["agent_effort"], "medium");
        }
    }
    assert!(
        call_owner(
            db,
            "automation.update",
            json!({"id":follow,"updates":{"agentId":old}})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn start_requirements_local_event_and_resend() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut p = bot_job(&lab, "chat")?;
    p["dtstart"] = json!(253370764800000_i64);
    assert!(call_owner(db, "automation.create", p.clone()).is_err());
    p["once"] = json!({});
    assert!(call_owner(db, "automation.create", p).is_err());
    let mut p = json!({"title":"イベント","days":"event","at":"check.done","prompt":"報告","enabled":true,
        "bot":{"botId":lab.a["bot"],"runsIn":"chat","resultsTo":"chat"},"creationKey":"local-event"});
    let saved = call_owner(db, "automation.create", p.clone())?;
    let id = saved.n("job");
    assert!(call_owner(db, "automation.create", p.clone())?.yes("duplicate"));
    let emit = |key: &str| {
        db.tx(true, || {
            schedule::change(
                db,
                "event.emit",
                &json!({"event":"check.done","key":key,"body":"ok"}),
                &mut Effects::default(),
            )
        })
    };
    let wait = expired_wait(&lab)?;
    let inconsistent = expired_wait(&lab)?;
    let saved_wait = db.one("SELECT * FROM schedules WHERE id=?", [wait])?;
    for payload in [
        json!({"days":"event","at":"check.done"}),
        json!({"days":"once","at":"2032-01-02 18:00"}),
    ] {
        assert!(
            call_owner(
                db,
                "automation.update",
                json!({"id":wait,"updates":payload})
            )
            .is_err()
        );
        assert_eq!(
            db.one("SELECT * FROM schedules WHERE id=?", [wait])?,
            saved_wait
        );
    }
    db.exec(
        "UPDATE schedules SET days='event',at='check.done' WHERE id=?",
        [inconsistent],
    )?;
    // The ordinary event job alone receives both distinct keys.
    assert_eq!(emit("a")?.n("queued"), 1);
    let update =
        |updates: V| call_owner(db, "automation.update", json!({"id":id,"updates":updates}));
    update(json!({"title":"変更"}))?;
    assert_eq!(emit("b")?.n("queued"), 1);
    let reopened = Store::open(&db.root)?;
    tick(&reopened)?;
    tick(&reopened)?;
    for job in [wait, inconsistent] {
        let rows = reopened.rows(
            "SELECT slot,scheduled_for FROM executions WHERE job=?",
            [job],
        )?;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].s("slot").starts_with("once-"));
        assert_eq!(
            rows[0]["scheduled_for"],
            reopened.one("SELECT deadline FROM schedules WHERE id=?", [job])?["deadline"]
        );
    }
    let both = update(json!({"rrule":"15 8 * * *","dtstart":now()}))?;
    assert_eq!(both["automation"]["localEvent"], "check.done");
    assert_eq!(both["automation"]["rrule"], "15 8 * * *");
    assert_eq!(emit("c")?.n("queued"), 1);
    assert_eq!(emit("c")?.n("queued"), 0);
    assert_eq!(
        db.rows(
            "SELECT 1 FROM executions WHERE job=? AND slot LIKE 'event-%'",
            [id]
        )?
        .len(),
        3
    );
    p["days"] = json!("once");
    p["at"] = json!("2032-01-02 18:00");
    p["creationKey"] = json!("legacy");
    let once = call_owner(db, "automation.create", p.clone())?;
    assert!(call_owner(db, "automation.create", p.clone())?.yes("duplicate"));
    p["creationKey"] = json!("second");
    assert_ne!(call_owner(db, "automation.create", p)?["job"], once["job"]);
    Ok(())
}

#[test]
fn delivered_reply_after_delete_is_routed_once() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    for react in [true, false] {
        let mut p = bot_job(&lab, "new")?;
        p["bot"]["letBotReact"] = json!(react);
        let id = call_owner(db, "automation.create", p)?.n("job");
        let run = manual(db, id)?;
        let chat = db.chat(run.s("chat"))?;
        let mid = db
            .one(
                "SELECT message FROM executions WHERE id=?",
                [run.n("execution")],
            )?
            .n("message");
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
        db.exec(
            "UPDATE executions SET ack_at=? WHERE message=?",
            params![now(), mid],
        )?;
        let msg = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
        call_owner(db, "automation.delete", json!({"id":id}))?;
        assert!(!db.has("SELECT 1 FROM executions WHERE job=?", [id])?);
        let second = Store::open(&db.root)?;
        for _ in 0..2 {
            second.tx(true, || {
                jobs::results(&second, &chat, &msg, "完全な結果", &mut Effects::default())
            })?;
        }
        let results = db.rows(
            "SELECT * FROM messages WHERE purpose='automation-result' AND source=?",
            [chat.s("id")],
        )?;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["chat"], lab.a["chat"]);
        assert_eq!(results[0]["body"], "完全な結果");
        assert_eq!(results[0]["delivery"] == "queued", react);
        assert!(!db.has(
            "SELECT 1 FROM settings WHERE name='schedule.result/'||?",
            [mid]
        )?);
    }
    Ok(())
}

fn expired_wait(lab: &Lab) -> Result<i64> {
    let db = &lab.db;
    let mut p = bot_job(lab, "chat")?;
    p["once"] = json!({"by":now()+60000});
    p["enabled"] = json!(true);
    p["dtstart"] = json!(253370764800000_i64);
    let id = call_owner(db, "automation.create", p)?.n("job");
    db.exec(
        "UPDATE schedules SET deadline=? WHERE id=?",
        params![now() - 1000, id],
    )?;
    Ok(id)
}
#[test]
fn wait_refusal_then_precheck_skip_can_recover() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = expired_wait(&lab)?;
    let runs = || db.rows("SELECT * FROM executions WHERE job=? ORDER BY id", [id]);
    db.exec("UPDATE schedules SET definition=json_set(definition,'$.bot.resultsTo','thread') WHERE id=?",[id])?;
    tick(db)?;
    tick(db)?;
    assert_eq!(runs()?.len(), 1);
    assert_eq!(runs()?[0]["status"], "skipped_unavailable");
    assert!(!schedule::claimed_waits(db)?.contains(&id));
    db.exec(
        "UPDATE schedules SET definition=json_set(definition,'$.bot.resultsTo','chat') WHERE id=?",
        [id],
    )?;
    tick(db)?;
    let first = runs()?;
    assert_eq!(first.len(), 2);
    db.exec(
        "UPDATE executions SET status='skipped_precheck' WHERE id=?",
        [first[1].n("id")],
    )?;
    db.exec(
        "UPDATE messages SET delivery='sent' WHERE id=?",
        [first[1].n("message")],
    )?;
    tick(db)?;
    tick(db)?;
    let second = runs()?;
    assert_eq!(second.len(), 3);
    assert_ne!(first[1]["slot"], second[2]["slot"]);
    assert_eq!(first[1]["scheduled_for"], second[2]["scheduled_for"]);
    assert!(schedule::claimed_waits(db)?.contains(&id));
    Ok(())
}
#[test]
fn manual_dispatch_blocks_deadline_and_retirement() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = expired_wait(&lab)?;
    let run = manual(db, id)?;
    let scheduled = || {
        db.rows(
            "SELECT * FROM executions WHERE job=? AND slot IS NOT NULL",
            [id],
        )
    };
    let mid = db
        .one(
            "SELECT message FROM executions WHERE id=?",
            [run.n("execution")],
        )?
        .n("message");
    for state in ["queued", "running"] {
        db.exec(
            "UPDATE messages SET delivery=? WHERE id=?",
            params![state, mid],
        )?;
        tick(db)?;
        assert!(scheduled()?.is_empty());
    }
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [mid])?;
    tick(db)?;
    let active = scheduled()?;
    assert_eq!(active.len(), 1);
    manual(db, id)?;
    db.exec(
        "UPDATE messages SET delivery='sent' WHERE id=?",
        [active[0].n("message")],
    )?;
    tick(db)?;
    assert!(db.has("SELECT 1 FROM schedules WHERE id=?", [id])?);
    db.exec("UPDATE messages SET delivery='sent' WHERE id IN (SELECT message FROM executions WHERE job=?)",[id])?;
    tick(db)?;
    assert!(!db.has("SELECT 1 FROM schedules WHERE id=?", [id])?);
    assert_eq!(scheduled()?.len(), 1);
    Ok(())
}
#[test]
fn legacy_once_isolated_and_grace_persisted() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = call_owner(
        db,
        "automation.create",
        json!({"title":"破損","chat":lab.a["chat"],"prompt":"調査",
        "enabled":true,"days":"once","at":"2032-02-29 10:20"}),
    )?
    .n("job");
    db.exec("UPDATE schedules SET at='bad' WHERE id=?", [id])?;
    let good = due(db, &lab.a["chat"], "稼働", (now() / 60000 - 10) * 60000)?;
    call_owner(
        db,
        "automation.update",
        json!({"id":good,"updates":{"missedRunGraceMinutes":525601}}),
    )?;
    tick(db)?;
    tick(db)?;
    assert_eq!(
        db.rows(
            "SELECT 1 FROM executions WHERE job=? AND status='skipped_unavailable'",
            [id]
        )?
        .len(),
        1
    );
    assert_eq!(
        db.rows(
            "SELECT 1 FROM executions WHERE job=? AND status IS NULL",
            [good]
        )?
        .len(),
        1
    );
    assert_eq!(
        db.one("SELECT grace FROM schedules WHERE id=?", [good])?
            .n("grace"),
        525601
    );
    Ok(())
}

#[test]
fn activity_and_preview_across_history_boundary() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let old = call_owner(db, "automation.create", bot_job(&lab, "chat")?)?.n("job");
    let id = call_owner(db, "automation.create", bot_job(&lab, "chat")?)?.n("job");
    let cid = lab.a.s("chat");
    let add = |job: i64, status: &str| -> Result<i64> {
        let mid = db.add(cid, "automation", "点検", true, &V::Null)?;
        db.exec(
            "UPDATE messages SET delivery=?,finished=78 WHERE id=?",
            params![status, mid],
        )?;
        db.exec(
            "INSERT INTO executions(job,chat,message,created,prompt,spec) VALUES(?,?,?,?,?,'{}')",
            params![job, cid, mid, now(), "点検"],
        )?;
        Ok(mid)
    };
    add(old, "failed")?;
    add(id, "queued")?;
    db.tx(true, || {
        for _ in 0..101 {
            add(id, "sent")?;
        }
        Ok(())
    })?;
    let activity = chats::activity(db, lab.a.s("bot"))?;
    let row = activity["automations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["automation"]["id"] == old.to_string())
        .unwrap();
    assert_eq!(row["lastRun"], json!({"at":78,"status":"dispatch_failed"}));
    assert!(row["latestRunId"].is_null() && !row.yes("failing"));
    assert!(
        activity["inProgress"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["automationId"] == id.to_string())
    );
    let snapshot = db.call("snapshot", &json!({}))?;
    assert!(
        snapshot["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == id && r.yes("running") && r["latestStatus"] == "sent")
    );
    let mid = add(id, "sent")?;
    db.add(
        cid,
        "agent",
        &"答".repeat(8200),
        false,
        &json!({"reply_to":mid}),
    )?;
    let preview = |cursor: &V, omit: bool| {
        call_owner(
            db,
            "automation.runs",
            json!({"id":id,"preview":true,"omitOutput":omit,"limit":1000,"cursor":cursor}),
        )
    };
    let full = preview(&V::Null, false)?;
    assert_eq!(
        full["runs"][0]["outputSnapshot"]
            .s("content")
            .chars()
            .count(),
        8000
    );
    assert!(preview(&V::Null, true)?["runs"][0]["outputSnapshot"].is_null());
    let big = json!({"stdout":"大".repeat(22000)});
    db.exec("UPDATE executions SET precheck=? WHERE job=? AND id IN (SELECT id FROM executions ORDER BY id DESC LIMIT 5)",params![big,id])?;
    let first = preview(&V::Null, false)?;
    assert!(first.yes("hasMore"));
    assert!(serde_json::to_vec(&first)?.len() <= 512 * 1024);
    let mut page = first;
    let ids = |r: &V| {
        r["executions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e.n("id"))
            .collect::<Vec<_>>()
    };
    let mut got = ids(&page);
    while page.yes("hasMore") {
        let next = preview(&page["nextCursor"], false)?;
        assert!(serde_json::to_vec(&next)?.len() <= 512 * 1024);
        let entries = ids(&next);
        assert!(!entries.is_empty() && entries[0] < *got.last().unwrap());
        got.extend(entries);
        page = next;
    }
    assert!(page["nextCursor"].is_null());
    assert_eq!(got, ids(&full));
    db.exec(
        "UPDATE executions SET precheck=? WHERE message=?",
        params![json!({"stdout":"大".repeat(200000)}), mid],
    )?;
    assert!(preview(&V::Null, true).is_err());
    Ok(())
}

#[test]
fn adopted_home_keeps_delivery_scope_and_permissions() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let old = lab.a.s("chat");
    let bot = db.bot(lab.a.s("bot"))?;
    db.exec(
        "INSERT INTO settings(name,value) VALUES('chat.permission/'||?,'read')",
        [old],
    )?;
    let next = db.new_chat(&bot, "候補", "chat", &V::Null)?;
    let mut p = bot_job(&lab, "chat")?;
    let item = related_item(&lab, None)?;
    let pinned = related_item(&lab, None)?;
    p["item"] = json!(item);
    let follow = call_owner(db, "automation.create", p.clone())?.n("job");
    p["item"] = json!(pinned);
    p["bot"]["chat"] = json!({"sessionId":old});
    let fixed = call_owner(db, "automation.create", p)?.n("job");
    let mut from_home = bot_job(&lab, "new")?;
    from_home["runsInDefault"] = json!(true);
    from_home["callerSessionId"] = json!(old);
    let compat = call_owner(db, "automation.create", from_home)?;
    for job in [fixed, follow] {
        manual(db, job)?;
    }
    let adopt = |chat: &str| {
        db.tx(true, || {
            local::change(
                db,
                "local.adopt",
                &json!({"chat":old,"bot":bot["id"],"next":chat}),
                &mut Effects::default(),
            )
        })
    };
    assert!(adopt(lab.b.s("chat")).is_err());
    assert!(adopt(&next)?.yes("adopted"));
    for (job,cid) in [(fixed,old),(follow,next.as_str())] {
        let reopened=Store::open(&db.root)?;
        let queued=reopened.one("SELECT message FROM executions WHERE job=? ORDER BY id LIMIT 1",[job])?.n("message");
        assert!(jobs::dispatch::valid(&reopened,&reopened.chat(cid)?,queued)?);
    }
    // inspect_related edits the schedule, invalidating its earlier launches.
    inspect_related(db, follow, item, &next)?;
    inspect_related(db, fixed, pinned, old)?;
    assert!(
        call_owner(
            db,
            "automation.update",
            json!({"id":compat["job"],"updates":{"bot":compat["automation"]["bot"]}})
        )
        .is_err()
    );
    for (job, cid) in [(fixed, old), (follow, next.as_str())] {
        let actual = provider::settings(&db.chat(cid)?, &bot, &V::Null);
        assert_eq!(actual["permission"], "read");
        assert!(db.has("SELECT 1 FROM executions e JOIN messages m ON m.id=e.message WHERE e.job=?1 AND e.chat=?2 AND m.chat=?2 AND m.delivery='queued'",params![job,cid])?);
        let queued=db.one("SELECT message FROM executions WHERE job=? ORDER BY id LIMIT 1",[job])?.n("message");
        assert!(!jobs::dispatch::valid(db,&db.chat(cid)?,queued)?);
        assert_eq!(manual(db, job)?["chat"], cid);
    }
    Ok(())
}

#[test]
fn recovery_before_and_after_spread_reuses_only_live_entry() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let at = (now() / 60000 - 10) * 60000;
    let job = due(db, &lab.a["chat"], "分散", at)?;
    tick(db)?;
    let mid = db
        .one("SELECT message FROM executions WHERE job=?", [job])?
        .n("message");
    let pending = || {
        db.has(
            "SELECT 1 FROM messages WHERE id=? AND delivery='queued'",
            [mid],
        )
    };
    db.exec(
        "UPDATE schedules SET next_run=?,wake_at=? WHERE id=?",
        params![at, at + 180000, job],
    )?;
    for ms in [at, at + 180000] {
        schedule::recover_schedule(db, ms)?;
        assert!(pending()?);
    }
    tick(db)?;
    assert!(pending()?);
    assert_eq!(
        db.rows("SELECT 1 FROM executions WHERE job=?", [job])?
            .len(),
        1
    );
    assert!(
        db.one("SELECT next_run FROM schedules WHERE id=?", [job])?
            .n("next_run")
            > now()
    );
    db.exec("UPDATE schedules SET grace=1 WHERE id=?", [job])?;
    schedule::recover_schedule(db, now())?;
    assert!(!pending()?);
    let gone = due(db, &lab.a["chat"], "消失", at)?;
    tick(db)?;
    db.exec("DELETE FROM schedules WHERE id=?", [gone])?;
    schedule::recover_schedule(db, now())?;
    assert!(db.has(
        "SELECT 1 FROM executions WHERE job=? AND status='dispatch_failed'",
        [gone]
    )?);
    Ok(())
}

#[test]
fn shared_item_and_pinned_plan_block_home_change() -> Result<()> {
    for plan in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let old = lab.a.s("chat");
        let run = if plan {
            Some(
                db.call("run.create", &json!({"chat":old,"title":"計画"}))?
                    .n("run"),
            )
        } else {
            None
        };
        let item = related_item(&lab, run)?;
        let mut p = bot_job(&lab, "chat")?;
        p["item"] = json!(item);
        if !plan {
            call_owner(db, "automation.create", p.clone())?;
        }
        p["bot"]["chat"] = json!({"sessionId":old});
        let fixed = call_owner(db, "automation.create", p)?.n("job");
        assert!(
            db.tx(true, || chats::reset(db, &lab.a, &mut Effects::default()))
                .is_err()
        );
        assert_eq!(db.chat(old)?["kind"], "home");
        assert!(db.has("SELECT 1 FROM schedules s JOIN items i ON i.id=s.item WHERE s.id=?1 AND i.id=?2 AND s.chat=?3 AND i.chat=?3",params![fixed,item,old])?);
        assert_eq!(manual(db, fixed)?["chat"], old);
    }
    Ok(())
}

#[test]
fn queue_automation_admission() -> Result<()> {
    for canceled in [true,false] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let id=call_owner(db,"automation.create",bot_job(&lab,"new")?)?.n("job");
        let run=manual(db,id)?;
        let chat=db.chat(run.s("chat"))?;
        let execution=run.n("execution");
        let msg=db.one("SELECT m.* FROM messages m JOIN executions e ON e.message=m.id WHERE e.id=?",[execution])?;
        db.exec("UPDATE messages SET delivery='running' WHERE id=?",[msg.n("id")])?;
        if canceled {
            db.exec("UPDATE executions SET status='canceled',canceled_at=? WHERE id=?",params![now(),execution])?;
        }
        assert_eq!(jobs::precheck(db,&chat,&msg,None)?,!canceled);
        let history=jobs::query(db,"automation.runs",&json!({"execution":execution}))?;
        if canceled {
            assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='canceled'",[msg.n("id")])?);
            assert!(history["run"]["admission"].is_null());
            assert!(history["run"]["dispatchedAt"].is_null());
        } else {
            assert_eq!(history["run"]["admission"],json!({"chat":chat["id"],"message":msg["id"],
                "fingerprint":crate::queue::fingerprint(chat.s("id"),msg.s("body"),&json!([]))}));
            let mid=msg.n("id");
            db.exec("UPDATE messages SET delivery='failed',finished=? WHERE id=?",params![now(),mid])?;
            db.exec("INSERT INTO timings(message,dispatch_failure) VALUES(?,'refused')",[mid])?;
            db.exec("UPDATE executions SET status='dispatch_failed' WHERE id=?",[execution])?;
            let reopened=Store::open(&db.root)?;
            let card=||schedule::run_card(&reopened,chat.s("id"),mid);
            assert!(card()?.unwrap().yes("notStarted"));
            assert!(jobs::query(&reopened,"automation.runs",&json!({"execution":execution}))?["run"].yes("notStarted"));
            let retry=json!({"execution":execution,"chat":chat["id"],"bot":chat["bot"]});
            reopened.exec("UPDATE executions SET spec=json_set(spec,'$.agentAcceptedAt',1) WHERE id=?",[execution])?;
            assert!(!card()?.unwrap().yes("notStarted"));
            assert!(schedule::claim_again(&reopened,&retry).is_err());
            reopened.exec("UPDATE executions SET spec=json_remove(spec,'$.agentAcceptedAt') WHERE id=?",[execution])?;
            reopened.exec("UPDATE timings SET dispatch_failure='unconfirmed' WHERE message=?",[mid])?;
            assert!(schedule::claim_again(&reopened,&retry).is_err());
            reopened.exec("UPDATE timings SET dispatch_failure='refused' WHERE message=?",[mid])?;
            schedule::claim_again(&reopened,&retry)?;
            assert!(schedule::claim_again(&reopened,&retry).is_err());
        }
    }
    Ok(())
}

#[test]
fn delivery_cli_events_and_waits() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let run=|args:&[&str]|jobs::cli::run(db,&args.iter().map(|s|s.to_string()).collect::<Vec<_>>(),None);
    let owner=lab.a.s("bot");
    db.exec("INSERT INTO github_accounts(user_id,login) VALUES('101','Ann')",[])?;
    db.exec("INSERT INTO github_routes(owner,repo_id,repo,bot,handle,created,since) VALUES('101','12','Org/Repo',?,'a','','')",[owner])?;
    assert_eq!(run(&["trigger-options","--source","github"])?["events"].as_array().unwrap().len(),21);
    for args in [
        vec!["create","--bot",owner,"--name","a","--prompt","b","--once"],
        vec!["create","--bot",owner,"--name","a","--prompt","b","--on","github.comment","--trigger","daily"],
        vec!["create","--bot",owner,"--name","a","--prompt","b","--on","github.comment from=me"],
        vec!["create","--bot",owner,"--name","a","--prompt","b","--on","github.pr_opened except=me"],
        vec!["create","--bot",owner,"--name","a","--prompt","b","--on","github.workflow_finished run=2 in=org/repo","--once"],
        vec!["watch-pr","--bot",owner,"--pr","org/repo#2","--for","0m"],
        vec!["watch-pr","--bot",owner,"--pr","other/repo#2"],
        vec!["watch-pr","--bot",owner,"--pr","org/repo#2","--for","1h","--by","2099-08-01"],
    ]{assert!(run(&args).is_err(),"{args:?}");}
    assert!(schedule::deadline("2027-02-29","UTC").is_err());
    assert_eq!(schedule::deadline("2028-02-29","UTC")?,schedule::deadline("2028-02-29T09:00:00+09:00","UTC")?);
    let prs=run(&["create","--bot",owner,"--name","pr","--prompt","PR","--on","github.pr_opened in=org/repo"])?;
    let pr_id=prs.n("job").to_string();
    for (i,(args,expected)) in [("",0),(" from=101",0),(" from=me",1),(" from=me except=101",0),("",0)].iter().enumerate() {
        run(&["edit","--id",&pr_id,"--on",&format!("github.pr_opened in=org/repo{args}")])?;
        let event=json!({"_eventBot":owner,"_placeId":"github:101:12","_owner":true,"_actorId":"101",
            "event":"github.pr_opened","key":format!("pr:{i}"),"body":"PR","subject":format!("org/repo#{i}"),"occurredAt":now()});
        let result=db.tx(true,||schedule::events::emit(db,&event,&mut Effects::default(),true))?;
        assert_eq!(result.n("queued"),*expected,"{args}");
    }
    // An existing rule cannot follow an owner change until the second bot
    // has its own enrollment for the same repository.
    assert!(run(&["edit","--id",&pr_id,"--bot",lab.b.s("bot")]).is_err());
    let save=run(&["watch-pr","--bot",owner,"--pr","https://github.com/Org/Repo/pull/42","--for","1h30m"])?;
    let job=save.n("job");
    assert_eq!(save["automation"]["on"].as_array().unwrap().len(),7);
    assert_eq!(save["automation"]["bot"]["runsIn"],"chat");
    assert!(save["automation"]["once"].n("by")>now()+5_000_000);
    let mut event=json!({"_eventBot":owner,"_placeId":"github:101:12","_owner":true,
        "_actorId":"101","_eventRepo":"Org/Repo","event":"github.comment","key":"comment:2","body":"New text",
        "subject":"org/repo#42","occurredAt":now(),"automationId":job});
    let emit=|e:&V|db.tx(true,||schedule::events::emit(db,e,&mut Effects::default(),true));
    for (key,value) in [("_eventBot",lab.b["bot"].clone()),("_placeId",json!("github:101:13")),("triggerId",json!("stale")),("subject",json!("org/repo#41")),("occurredAt",json!(1))]{
        let mut other=event.clone();other[key]=value;
        assert_eq!(emit(&other)?["queued"],0);
    }
    assert!(call_local(db,"event.emit",event.clone(),Some("invalid")).is_err());
    assert_eq!(emit(&event)?["queued"],1);
    let first=db.one("SELECT e.*,m.body FROM executions e JOIN messages m ON m.id=e.message WHERE e.job=?",[job])?;
    assert_eq!(first["scheduled_for"],event["occurredAt"]);
    assert!(first.s("body").contains("New text"));
    event["key"]=json!("comment:3");
    assert_eq!(emit(&event)?["queued"],0);
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?",[first.n("message")])?;
    db.exec("INSERT INTO timings(message,dispatch_failure) VALUES(?,'transport')",[first.n("message")])?;
    db.exec("UPDATE executions SET created=? WHERE id=?",params![now()-121_000,first["id"]])?;
    assert_eq!(emit(&event)?["queued"],0);
    let id=job.to_string();
    let move_to_b=||run(&["edit","--id",&id,"--bot",lab.b.s("bot")]);
    assert!(move_to_b().is_err());
    db.exec("INSERT INTO github_routes(owner,repo_id,repo,bot,handle,created,since) VALUES('101','12','Org/Repo',?,'b','','')",[lab.b.s("bot")])?;
    assert!(move_to_b().is_err());
    let moved=run(&["edit","--id",&pr_id,"--bot",lab.b.s("bot"),"--on","github.pr_opened in=org/repo from=me"])?;
    assert_eq!(moved["automation"]["bot"]["botId"],lab.b["bot"]);
    let old_key=json!({"_eventBot":lab.b["bot"],"_placeId":"github:101:12","_owner":true,"_actorId":"101",
        "event":"github.pr_opened","key":"pr:2","body":"second bot","subject":"org/repo#2","occurredAt":now()});
    assert_eq!(emit(&old_key)?["queued"],1);
    assert_eq!(emit(&old_key)?["queued"],0);
    tick(db)?;
    let reopened=Store::open(&db.root)?;
    let history=jobs::query(&reopened,"automation.runs",&json!({"job":prs["job"],"callerSessionId":lab.b["chat"]}))?;
    assert_eq!(history["runs"].as_array().unwrap().len(),1);
    assert_eq!(history["runs"][0]["event"]["text"],"second bot");
    assert!(!reopened.has("SELECT 1 FROM messages m JOIN chats c ON m.chat=c.id WHERE c.bot=? AND m.body LIKE '%New text%'", [lab.b.s("bot")])?);
    assert!(jobs::query(&reopened,"automation.runs",&json!({"job":job,"callerSessionId":lab.b["chat"]})).is_err());
    let runs=run(&["runs","--id",&job.to_string()])?;
    assert_eq!(runs["runs"].as_array().unwrap().len(),2);
    for row in runs["runs"].as_array().unwrap(){
        assert_eq!(row["trigger"],"event");
        assert_eq!(row["scheduledFor"],event["occurredAt"]);
        assert_eq!(row["event"]["key"],"comment:2");
    }
    let event_card=schedule::run_card(db,first.s("chat"),first.n("message"))?.unwrap();
    assert_eq!(event_card["wait"]["kind"],"event");
    assert_eq!(event_card["wait"]["at"],event["occurredAt"]);
    let replay=manual(db,job)?;
    let card=schedule::run_card(db,replay.s("chat"),replay["run"].n("message"))?.unwrap();
    assert!(card.yes("replayed") && card["wait"].is_null());
    let once=run(&["create","--bot",owner,"--once","--name","watch","--prompt","report","--on","github.comment subject=org/repo#8"])?;
    let row=db.one("SELECT created_at,deadline FROM schedules WHERE id=?",[once.n("job")])?;
    assert_eq!(row.n("deadline")-row.n("created_at"),7*86_400_000);
    db.exec("UPDATE schedules SET deadline=1 WHERE id=?",[once.n("job")])?;
    tick(db)?;
    assert!(db.one("SELECT prompt FROM executions WHERE job=?",[once.n("job")])?.s("prompt").contains("7日"));
    Ok(())
}

#[test]
fn delivery_fold_replay_and_authority() -> Result<()>{
    let lab=Lab::new()?;
    let db=&lab.db;
    let p=json!({"title":"更新","prompt":"原文","days":"event","at":"build.done","enabled":true,
        "bot":{"botId":lab.a["bot"],"runsIn":"chat","resultsTo":"chat"}});
    let job=call_owner(db,"automation.create",p)?.n("job");
    let at=now()+5;
    let event=|n:i64|db.tx(true,||schedule::change(db,"event.emit",&json!({"event":"build.done","subject":"issue#1","key":n.to_string(),"body":format!("data {n}"),"occurredAt":at+n}),&mut Effects::default()));
    assert_eq!(event(0)?["queued"],1);
    for n in 1..=53 {assert_eq!(event(n)?["folded"],1);}
    assert_eq!(event(30)?["folded"],0);
    let prior=call_owner(db,"automation.runs",json!({"job":job}))?;
    let first=&prior["runs"][0];
    assert_eq!(first["eventKeys"].as_array().unwrap().len(),50);
    assert_eq!(first["occurrenceCount"],54);
    assert_eq!(first["event"]["text"],"data 53");
    let run=manual(db,job)?;
    assert_eq!(run["run"]["trigger"],"manual");
    assert_eq!(run["run"]["event"]["text"],"data 53");
    let mid=run["run"].n("message");
    let card=schedule::run_card(db,run.s("chat"),mid)?.unwrap();
    assert!(card.yes("replayed"));
    assert_eq!(card["instructionLength"],2);
    let actor=db.chat(lab.b.s("chat"))?;
    assert!(jobs::cli::authorize(db,"automation.runNow",&mut json!({"id":job}),&actor).is_err());
    assert!(call_local(db,"bots.sendRunAgain",json!({}),Some("invalid")).is_err());
    call_owner(db,"automation.update",json!({"id":job,"updates":{"title":"変更"}}))?;
    let chat=db.chat(run.s("chat"))?;
    assert!(!jobs::dispatch::valid(db,&chat,mid)?);
    let detail=call_owner(db,"automation.runs",json!({"job":job,"execution":run["execution"]}))?;
    assert_eq!(detail["run"]["errorCode"],"automationChanged");
    assert_eq!(detail["run"]["status"],"skipped_unavailable");
    assert!(call_owner(db,"automation.runs",json!({"job":job,"expectedRoot":"/other"})).is_err());
    Ok(())
}

#[test]
fn delivery_receipt_results_and_limits() -> Result<()>{
    let lab=Lab::new()?;
    let db=&lab.db;
    let mut p=bot_job(&lab,"new")?;
    p["precheck"]=json!({"command":"exit 2"});
    p["bot"]["letBotReact"]=json!(true);
    let id=call_owner(db,"automation.create",p)?.n("job");
    let run=manual(db,id)?;
    let mid=run["run"].n("message");
    let chat=db.chat(run.s("chat"))?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",[mid])?;
    let m=db.one("SELECT * FROM messages WHERE id=?",[mid])?;
    assert!(jobs::precheck(db,&chat,&m,None)?);
    for _ in 0..2{
        db.tx(true,||jobs::results(db,&chat,&m,"NO_REPLY\n公開部分\nNO_REPLY",&mut Effects::default()))?;
    }
    let posts=db.rows("SELECT body FROM messages WHERE reply_to=? AND purpose='automation-result'",[mid])?;
    assert_eq!(posts.len(),1);
    assert_eq!(posts[0].s("body").trim(),"公開部分");
    db.exec("UPDATE messages SET body='別の本文' WHERE id=?",[mid])?;
    assert!(!jobs::dispatch::valid(db,&chat,mid)?);
    let row=db.one("SELECT status FROM executions WHERE message=?",[mid])?;
    assert_eq!(row["status"],"dispatch_failed");
    for i in 0..110 {
        let message=db.add(chat.s("id"),"notice","項目",false,&json!({}))?;
        db.exec("INSERT INTO executions(job,message,chat,created,status,spec) VALUES(?,?,?,?,?,'{}')",
            params![id,message,chat["id"],now()+i,if i>=95{"skipped_precheck"}else{"completed"}])?;
    }
    jobs::dispatch::prune(db,id)?;
    assert_eq!(db.rows("SELECT 1 FROM executions WHERE job=?",[id])?.len(),100);
    assert_eq!(db.rows("SELECT 1 FROM executions WHERE job=? AND status='skipped_precheck'",[id])?.len(),10);
    Ok(())
}

#[test]
fn delivery_reseed_recovery_and_preview() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let start=(now()/60_000-18)*60_000;
    let id=due(db,&lab.a["chat"],"再開",start)?;
    db.exec("UPDATE schedules SET next_run=next_run+60000 WHERE id=?",[id])?;
    let at=now();
    schedule::recover_schedule(db,at)?;
    let recovered=db.one("SELECT next_run,updated_at FROM schedules WHERE id=?",[id])?;
    assert!(recovered.n("next_run")>at);
    assert_eq!(recovered.n("next_run")%3_600_000,start%3_600_000);
    assert_eq!(recovered["updated_at"],at);
    tick(db)?;
    assert!(!db.has("SELECT 1 FROM executions WHERE job=?",[id])?);
    let mut p=bot_job(&lab,"chat")?;
    p["createdBy"]=json!({"pluginKey":"key","name":"test","endedAt":now()});
    let saved=call_owner(db,"automation.create",p)?;
    assert_eq!(saved["automation"]["createdBy"]["name"],"test");
    let job=saved.n("job");
    let first=manual(db,job)?;
    let second=manual(db,job)?;
    let before=db.last();
    call_owner(db,"automation.update",json!({"id":job,"updates":{"prompt":"変更後"}}))?;
    schedule::recover_schedule(db,now())?;
    for run in [first,second]{
        assert_eq!(db.one("SELECT status FROM executions WHERE id=?",params![run["execution"]])?["status"],"dispatch_failed");
    }
    assert_eq!(db.rows("SELECT 1 FROM messages WHERE id>? AND role='notice' AND body LIKE '予定を再開できませんでした%'",
        [before])?.len(),1);
    let run=manual(db,job)?;
    let mid=run["run"].n("message");
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?",[mid])?;
    let long="確認😀".repeat(4000);
    db.add(run.s("chat"),"agent",&long,false,&json!({"reply_to":mid}))?;
    for preview in [true,false] {
        let receipt=call_owner(db,"automation.runs",json!({"job":job,"execution":run["execution"],"preview":preview}))?;
        let output=&receipt["run"]["outputSnapshot"];
        assert_eq!(output.yes("truncated"),preview);
        assert_eq!(output.s("content").encode_utf16().count(),if preview{8000}else{16000});
        assert!(receipt["run"]["workspaceAvailable"].is_boolean());
    }
    let body=format!("ghp_123456789\n```txt\n{}","あい😀".repeat(1800));
    let posted=jobs::dispatch::post_body(&body);
    assert!(posted.len()<=8192 && posted.starts_with("[非表示]") && posted.contains("\n```\n"));
    assert_eq!(jobs::dispatch::post_body("あい"),"あい");
    Ok(())
}

#[test]
fn delivery_github_posted_receipt_and_filters() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let bot=lab.a.s("bot");
    let chat=lab.a.s("chat");
    db.exec("INSERT INTO github_accounts(user_id,login) VALUES('101','Ann')",[])?;
    db.exec("INSERT INTO github_routes(owner,repo_id,repo,bot,handle,created,since,members)
        VALUES('101','12','Org/Repo',?,'a','','',?)",params![bot,json!([{"login":"123","userId":"7"}])])?;
    let route=db.last();
    let mut p=bot_job(&lab,"chat")?;
    p["enabled"]=json!(true);
    p["dtstart"]=json!(253370764800000_i64);
    p["on"]=json!([{"id":"rule","event":"comment","source":"github","in":["org/repo"],"exceptFrom":["@123"]}]);
    let saved=call_owner(db,"automation.create",p)?;
    let job=saved.n("job");
    assert_eq!(saved["automation"]["on"][0]["exceptFrom"],json!(["7"]));
    let m=db.add(chat,"owner","github",false,&json!({"purpose":"github"}))?;
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?",[m])?;
    db.add(chat,"agent","返信",false,&json!({"reply_to":m}))?;
    db.exec("INSERT INTO github_inbox(route,origin,number,kind,author_id,author,url,body,state,created,marker,chat,message)
        VALUES(?,'comment:21',2,'comment','101','Ann','url','body','posted',?,'marker',?,?)",params![route,now(),chat,m])?;
    let mut event=json!({"_eventBot":bot,"_placeId":"github:101:12","_owner":false,
        "_actorId":"7","_eventRepo":"Org/Repo","_eventUrl":"url","event":"github.comment",
        "key":"12:comment:comment:21","body":"New text","occurredAt":now(),"automationId":job});
    let emit=|e:&V|db.tx(true,||schedule::events::emit(db,e,&mut Effects::default(),true));
    assert_eq!(emit(&event)?["queued"],0);
    assert!(!db.has("SELECT 1 FROM executions WHERE job=?",[job])?);
    event["_actorId"]=json!("101");
    event["_owner"]=json!(true);
    for _ in 0..2 {assert_eq!(emit(&event)?["queued"],0);}
    let runs=call_owner(db,"automation.runs",json!({"job":job}))?;
    assert_eq!(runs["runs"].as_array().unwrap().len(),1);
    let run=&runs["runs"][0];
    assert!(run.yes("handledInTurn"));
    assert_eq!(run["event"]["asker"],"owner");
    assert_eq!(run["sessionId"],chat);
    assert_eq!(run["status"],"completed");
    db.exec("UPDATE github_routes SET enabled=0 WHERE id=?",[route])?;
    let shown=call_owner(db,"automation.show",json!({"id":job}))?;
    assert_eq!(shown["automation"]["wontFire"]["connected"],false);
    Ok(())
}

#[test]
fn delivery_resend_after_wait_retirement() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let job=expired_wait(&lab)?;
    tick(db)?;
    let e=db.one("SELECT e.*,m.body FROM executions e JOIN messages m ON m.id=e.message WHERE e.job=?",[job])?;
    db.exec("UPDATE messages SET delivery='failed',finished=? WHERE id=?",params![now(),e["message"]])?;
    db.exec("INSERT INTO timings(message,dispatch_failure) VALUES(?,'refused')",params![e["message"]])?;
    db.exec("UPDATE executions SET status='dispatch_failed' WHERE id=?",params![e["id"]])?;
    tick(db)?;
    assert!(!db.has("SELECT 1 FROM schedules WHERE id=?",[job])?);
    let p=json!({"execution":e["id"],"chat":e["chat"],"bot":lab.a["bot"]});
    let card=schedule::run_card(db,e.s("chat"),e.n("message"))?.unwrap();
    assert_eq!(card["wait"]["kind"],"deadline");
    assert_eq!(card["wait"]["at"],e["scheduled_for"]);
    assert!(call_owner(db,"bots.sendRunAgain",json!({"sessionId":e["chat"],"runId":e["id"]})).is_err());
    db.exec("UPDATE messages SET body='別の本文' WHERE id=?",params![e["message"]])?;
    assert!(schedule::claim_again(db,&p).is_err());
    db.exec("UPDATE messages SET body=? WHERE id=?",params![e["body"],e["message"]])?;
    schedule::claim_again(db,&p)?;
    db.tx(true,||schedule::local_change(db,"local.again",&p,&mut Effects::default()))?;
    schedule::recover_schedule(db,now())?;
    assert!(jobs::dispatch::valid(db,&db.chat(e.s("chat"))?,e.n("message"))?);
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='queued' AND body=?",params![e["message"],e["body"]])?);
    assert!(schedule::claim_again(db,&p).is_err());
    Ok(())
}

#[test]
fn delivery_cli_links_pins_and_edit_ownership() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let run=|args:&[&str]|jobs::cli::run(db,&args.iter().map(|s|s.to_string()).collect::<Vec<_>>(),None);
    let owner=lab.a.s("bot");
    let item=related_item(&lab,None)?;
    let saved=run(&["create","--bot",owner,"--item",&item.to_string(),"--trigger","weekdays","--disabled",
        "--prompt","点検","--name","A","--timezone","UTC"])?;
    assert_eq!(saved["automation"]["timezoneExplicit"],true);
    let job=saved.n("job");
    let id=job.to_string();
    assert!(db.has("SELECT 1 FROM links WHERE item=? AND kind='automation' AND target='automation:'||?",params![item,job])?);
    for args in [
        vec!["edit","--id",&id,"--enabled","--disabled"],
        vec!["edit","--id",&id,"--disabled=false"],
        vec!["edit","--id",&id,"--trigger","none"],
        vec!["edit","--id",&id,"--on","none","--on","github.comment"],
        vec!["edit","--id",&id,"--agent","bot","--model","x"],
        vec!["edit","--id",&id,"--runs-in","chat","--agent","codex"],
    ]{assert!(run(&args).is_err(),"{args:?}");}
    let pin=run(&["edit","--id",&id,"--agent","codex"])?;
    assert_eq!(pin["automation"]["bot"]["agentSetup"]["agent"],"codex");
    let before=pin.n("version");
    jobs::follow_agent(db,owner,"claude");
    assert_eq!(run(&["show","--id",&id])?["job"]["version"],before);
    let follow=run(&["edit","--id",&id,"--agent","bot"])?;
    assert_eq!(follow["automation"]["bot"]["agentSetup"],V::Null);
    jobs::follow_agent(db,owner,"claude");
    let row=db.one("SELECT version,json_extract(definition,'$.agentId') agent FROM schedules WHERE id=?",[job])?;
    assert_eq!(row["agent"],"claude");
    jobs::follow_agent(db,owner,"claude");
    assert_eq!(run(&["show","--id",&id])?["job"]["version"],row["version"]);
    assert!(jobs::query(db,"automation.runs",&json!({"job":job,"callerSessionId":lab.b["chat"]})).is_err());
    assert!(jobs::query(db,"automation.runs",&json!({"job":job,"callerSessionId":lab.a["chat"],"expectedVersion":before})).is_err());
    assert!(jobs::query(db,"automation.runs",&json!({"job":job,"callerSessionId":lab.a["chat"],"expectedVersion":row["version"]})).is_ok());
    let both=run(&["edit","--id",&id,"--trigger","daily","--on","github.comment","--on","github.comment"])?;
    assert_eq!(both["automation"]["on"].as_array().unwrap().len(),1);
    let only=run(&["edit","--id",&id,"--trigger","none"])?;
    assert_eq!(only["automation"]["dtstart"],253370764800000_i64);
    assert!(run(&["edit","--id",&id,"--on","none"]).is_err());
    let timed=run(&["edit","--id",&id,"--trigger","daily","--on","none"])?;
    assert!(timed["automation"]["on"].is_null());
    assert!(timed["automation"].n("dtstart")<253370764800000_i64);
    let cid=db.new_chat(&db.bot(owner)?,"消えた担当","chat",&json!({}))?;
    db.exec("UPDATE chats SET kind='group',bot=NULL,former_bot='lost',closed=1 WHERE id=?",[&cid])?;
    db.exec("UPDATE schedules SET chat=?,definition=json_set(definition,'$.bot.botId','lost') WHERE id=?",params![cid,job])?;
    assert!(run(&["edit","--id",&id,"--prompt","更新"]).is_err());
    assert_eq!(run(&["edit","--id",&id,"--name","別名"])?["automation"]["name"],"別名");
    Ok(())
}

#[test]
fn delivery_only_supersedes_tracked_unseen_limited_sessions() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let job=call_owner(db,"automation.create",bot_job(&lab,"new")?)?.n("job");
    let terminal=|at:i64,limited:bool,failed:bool|->Result<V>{
        let row=manual(db,job)?;
        let e=db.one("SELECT * FROM executions WHERE id=?",params![row["execution"]])?;
        db.exec("UPDATE messages SET finished=?,delivery=? WHERE id=?",params![at,if failed{"failed"}else{"sent"},e["message"]])?;
        db.exec("UPDATE executions SET scheduled_for=? WHERE id=?",params![at,e["id"]])?;
        if limited {db.exec("UPDATE chats SET retry_message=? WHERE id=?",params![e["message"],e["chat"]])?;}
        Ok(e)
    };
    let mut tracker=jobs::limited::Tracker::default();
    let mut fx=Effects::default();
    let ancient=terminal(10,true,true)?;
    tracker.observe(db,20,&mut fx)?;
    let first=terminal(30,true,true)?;
    let user=terminal(40,true,true)?;
    let failure=terminal(50,false,true)?;
    let removed=terminal(55,true,true)?;
    tracker.observe(db,60,&mut fx)?;
    db.exec("UPDATE chats SET seen=1 WHERE id=?",params![user["chat"]])?;
    db.exec("DELETE FROM settings WHERE name='chat.background/'||?",params![removed["chat"]])?;
    let success=terminal(70,false,false)?;
    db.exec("UPDATE executions SET scheduled_for=30 WHERE id=?",params![success["id"]])?;
    tracker.observe(db,80,&mut fx)?;
    assert!(!db.chat(first.s("chat"))?.yes("closed"));
    let replay=terminal(90,false,false)?;
    db.exec("UPDATE executions SET scheduled_for=30,rerun_of=? WHERE id=?",params![first["id"],replay["id"]])?;
    tracker.observe(db,100,&mut fx)?;
    assert!(db.chat(first.s("chat"))?.yes("closed"));
    terminal(110,false,false)?;
    tracker.observe(db,120,&mut fx)?;
    for run in [user,failure,removed,ancient,success,replay] {
        assert!(!db.chat(run.s("chat"))?.yes("closed"));
    }
    Ok(())
}

#[test]
fn delivery_delete_prechecking_wait_and_bot_rollback() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let job=expired_wait(&lab)?;
    db.exec("UPDATE schedules SET definition=json_set(definition,'$.precheck',json_object('command','true')) WHERE id=?",[job])?;
    tick(db)?;
    let e=db.one("SELECT * FROM executions WHERE job=?",[job])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",params![e["message"]])?;
    let p=json!({"id":job});
    assert!(call_owner(db,"automation.delete",p)?.yes("removed"));
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='canceled'",params![e["message"]])?);
    assert!(!jobs::dispatch::valid(db,&db.chat(e.s("chat"))?,e.n("message"))?);
    let first=call_owner(db,"automation.create",bot_job(&lab,"new")?)?.n("job");
    let second=call_owner(db,"automation.create",bot_job(&lab,"new")?)?.n("job");
    let mut del=json!({"bot":lab.a["bot"]});
    del["confirm"]=db.call("bots.delete",&del)?["confirm"].clone();
    db.conn.execute_batch(&format!("CREATE TEMP TRIGGER test_order BEFORE DELETE ON schedules
        WHEN old.id={second} AND NOT EXISTS (SELECT 1 FROM schedules WHERE id={first})
        BEGIN SELECT RAISE(ABORT,'interrupted'); END;"))?;
    let result=db.call("bots.delete",&del);
    assert!(format!("{:#}",result.unwrap_err()).contains("interrupted"));
    assert_eq!(db.rows("SELECT id FROM schedules WHERE id IN (?,?)",params![first,second])?.len(),2);
    assert!(db.bot(lab.a.s("bot")).is_ok());
    db.conn.execute_batch("DROP TRIGGER test_order")?;
    del["confirm"]=db.call("bots.delete",&json!({"bot":lab.a["bot"]}))?["confirm"].clone();
    db.call("bots.delete",&del)?;
    assert!(!db.has("SELECT id FROM schedules WHERE id IN (?,?)",params![first,second])?);
    Ok(())
}

#[test]
fn delivery_pause_before_folder_and_lost_result_target() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let mut p=bot_job(&lab,"new")?;
    p["bot"]["resultsTo"]=json!("owner");
    let job=call_owner(db,"automation.create",p)?.n("job");
    let row=db.one("SELECT * FROM schedules WHERE id=?",[job])?;
    let old=db.chat(lab.a.s("chat"))?;
    db.exec("UPDATE chats SET cwd=? WHERE id=?",params![db.root.join("unavailable"),old["id"]])?;
    db.exec("UPDATE bots SET paused=1 WHERE id=?",params![lab.a["bot"]])?;
    assert_eq!(jobs::dispatch::target_failure(db,&row)?,Some("botPaused"));
    assert!(manual(db,job).is_err());
    db.exec("UPDATE bots SET paused=0 WHERE id=?",params![lab.a["bot"]])?;
    assert_eq!(jobs::dispatch::target_failure(db,&row)?,Some("botFolderMissing"));
    db.exec("UPDATE chats SET cwd=? WHERE id=?",params![old["cwd"],old["id"]])?;
    let run=manual(db,job)?;
    let mid=run["run"].n("message");
    let chat=db.chat(run.s("chat"))?;
    let m=db.one("SELECT * FROM messages WHERE id=?",[mid])?;
    let long="長文😀".repeat(16000);
    db.exec("UPDATE chats SET closed=1 WHERE id=?",params![old["id"]])?;
    db.tx(true,||jobs::results(db,&chat,&m,&long,&mut Effects::default()))?;
    let data=jobs::query(db,"automation.runs",&json!({"job":job,"execution":run["execution"]}))?;
    assert_eq!(data["run"]["status"],"dispatch_failed");
    assert_eq!(data["run"]["errorCode"],"resultUnavailable");
    assert_eq!(data["run"]["outputSnapshot"]["content"],long);
    assert!(!db.has("SELECT 1 FROM messages WHERE reply_to=? AND purpose='automation-result'",[mid])?);
    // Scheduled housekeeping has no normal automation snapshot.
    let tidy=db.add(chat.s("id"),"automation","整理",true,&json!({"purpose":"tidy"}))?;
    db.exec("INSERT INTO executions(job,chat,message,created) VALUES(?,?,?,?)",params![job,chat["id"],tidy,now()])?;
    assert!(jobs::dispatch::valid(db,&chat,tidy)?);
    Ok(())
}

#[test]
fn delivery_waits_for_admission_across_new_chats() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let job=call_owner(db,"automation.create",bot_job(&lab,"new")?)?.n("job");
    let first=manual(db,job)?;
    let second=manual(db,job)?;
    let mid=first["run"].n("message");
    let next=second["run"].n("message");
    assert_ne!(first["chat"],second["chat"]);
    assert!(!jobs::dispatch::earlier_delivery(db,mid)?);
    assert!(jobs::dispatch::earlier_delivery(db,next)?);
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",[mid])?;
    assert!(jobs::dispatch::earlier_delivery(db,next)?);
    let m=db.one("SELECT * FROM messages WHERE id=?",[mid])?;
    assert!(jobs::precheck(db,&db.chat(first.s("chat"))?,&m,None)?);
    assert!(!jobs::dispatch::earlier_delivery(db,next)?);
    let mut timed=bot_job(&lab,"new")?;
    let on=json!([{"source":"github","event":"review","id":"retained"}]);
    timed["on"]=on.clone();
    assert!(call_owner(db,"automation.create",timed).is_err());
    db.exec("UPDATE schedules SET definition=json_set(definition,'$.on',json(?)) WHERE id=?",params![on,job])?;
    let update=|rule:V|call_owner(db,"automation.update",json!({"id":job,"updates":{"on":rule}}));
    assert!(update(on).is_ok());
    assert!(update(json!([{"source":"github","event":"review","id":"other"}])).is_err());
    Ok(())
}

#[test]
fn delivery_owner_switch_isolates_fold_and_inflight_rerun() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let job=call_owner(db,"automation.create",json!({"title":"毎回","prompt":"今日","days":"event",
        "at":"build.done","enabled":true,"timezone":"UTC","missedRunGraceMinutes":3000,"bot":{"botId":lab.a["bot"],"runsIn":"chat","resultsTo":"chat"}}))?.n("job");
    // Resolve "today" against the most recent occurrence, even if an older
    // one is received last. Keep one run queued during the ownership change.
    let midnight=now()/86_400_000*86_400_000;
    db.exec("UPDATE schedules SET created_at=? WHERE id=?",params![midnight-120_000,job])?;
    let emit=|key:&str,subject:&str,body:&str,at:i64|db.tx(true,||schedule::change(db,"event.emit",
        &json!({"event":"build.done","subject":subject,"key":key,"body":body,"occurredAt":at}),&mut Effects::default()));
    assert_eq!(emit("first","one","A one",midnight-60_000)?["queued"],1);
    assert_eq!(emit("next","one","A two",midnight+60_000)?["folded"],1);
    assert_eq!(emit("late","one","A late",midnight-1)?["folded"],1);
    let first=db.one("SELECT * FROM executions WHERE job=?",[job])?;
    let source=first.n("id");
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?",params![first["message"]])?;
    let replay=|id:i64|db.tx(true,||schedule::change(db,"job.rerun",&json!({"job":job,"execution":id}),&mut Effects::default()));
    let run=replay(source)?;
    assert_eq!(replay(source)?["execution"],run["execution"]);
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?",params![run["run"]["message"]])?;
    let twice=replay(run.n("execution"))?;
    for r in [&run,&twice] {
        assert_eq!(r["run"]["scheduledFor"],midnight+60_000);
        assert_eq!(r["run"]["scheduledTimezone"],first["scheduled_zone"]);
        assert_eq!(r["run"]["rerun"]["originalRunId"],source.to_string());
        let m=db.one("SELECT body FROM messages WHERE id=?",params![r["run"]["message"]])?;
        assert!(m.s("body").contains("A two") && m.s("body").matches("T00:01:00").count()>=2);
    }
    assert_eq!(emit("shared","other","A private",now())?["queued"],1);
    db.exec("UPDATE executions SET ack_at=? WHERE id=(SELECT max(id) FROM executions WHERE job=?)",params![now(),job])?;
    let before=db.one("SELECT * FROM executions WHERE job=? ORDER BY id DESC LIMIT 1",[job])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",params![before["message"]])?;
    call_owner(db,"automation.update",json!({"id":job,"updates":{"bot":{"botId":lab.b["bot"],"runsIn":"chat","resultsTo":"chat"}}}))?;
    assert!(replay(source).is_err());
    let caller=format!("orca_session_id:{}",lab.b.s("chat"));
    for (op,id) in [("job.rerun",source),("job.cancel",twice.n("execution"))] {
        assert!(db.tx(true,||schedule::change(db,op,&json!({"job":job,"execution":id,"callerSessionId":caller}),&mut Effects::default())).is_err());
    }
    assert_eq!(emit("shared","other","B only",now())?["queued"],1);
    assert_eq!(emit("new","other","B latest",now()+1)?["folded"],1);
    let reopened=Store::open(&db.root)?;
    assert_eq!(before,reopened.one("SELECT * FROM executions WHERE id=?",params![before["id"]])?);
    let list=jobs::query(&reopened,"automation.list",&json!({"bot":lab.b["bot"],"callerSessionId":caller}))?;
    let item=list["items"].as_array().unwrap().iter().find(|i|i["automationId"]==job.to_string()).unwrap();
    assert_eq!(item["usageSummary"]["unavailableRuns"],1);
    assert_eq!(item["usageSummary"]["knownRuns"],0);
    let visible=jobs::query(&reopened,"automation.runs",&json!({"job":job,"callerSessionId":caller}))?;
    assert_eq!(visible["runs"].as_array().unwrap().len(),1);
    assert_eq!(visible["runs"][0]["event"]["text"],"B latest");
    assert!(!visible.to_string().contains("A private"));
    assert!(jobs::query(&reopened,"automation.runs",&json!({"job":job,"execution":twice["execution"],"callerSessionId":caller})).is_err());
    Ok(())
}

#[test]
fn delivery_cli_partial_pin_uses_same_agent_choices() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let owner=lab.a.s("bot");
    db.exec("UPDATE bots SET agent='codex',model='demo',effort='high' WHERE id=?",[owner])?;
    db.exec("UPDATE chats SET agent='codex' WHERE bot=?",[owner])?;
    let run=|args:&[&str]|jobs::cli::run(db,&args.iter().map(|s|s.to_string()).collect::<Vec<_>>(),None);
    let job=run(&["create","--bot",owner,"--trigger","daily","--disabled","--name","朝","--prompt","確認","--runs-in","new"])?.n("job");
    let id=job.to_string();
    for (option,value,model,effort) in [
        ("--effort","medium","demo","medium"),("--model","next","next","medium"),
        ("--agent","bot","demo","high"),("--model","next","next","high"),
        ("--agent","bot","demo","high"),("--agent","codex","demo","high"),
        ("--agent","claude","","")
    ] {
        let saved=run(&["edit","--id",&id,option,value])?;
        let setup=&saved["automation"]["bot"]["agentSetup"];
        assert_eq!(*setup,run(&["show","--id",&id])?["automation"]["bot"]["agentSetup"]);
        if value=="bot" {assert!(setup.is_null())}
        else {
            assert_eq!(setup["launch"].s("model"),model);
            assert_eq!(setup["launch"]["options"].s("effort"),effort);
            assert!(setup["launch"]["permissionMode"].is_null());
        }
        let chat=db.chat(manual(db,job)?.s("chat"))?;
        assert_eq!(chat.s("model"),model);
        assert_eq!(chat.s("agent_effort"),effort);
    }
    Ok(())
}

#[test]
fn delivery_wait_removal_distinguishes_retry_and_acceptance() -> Result<()> {
    for action in ["queued","precheck","accepted","repeat"] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let mut p=bot_job(&lab,"chat")?;
        p["enabled"]=json!(true);
        p["callerSessionId"]=lab.a["chat"].clone();
        if action!="repeat" {
            p["once"]=json!({"by":now()+60_000});
            p["dtstart"]=json!(253370764800000_i64);
        }
        let job=call_owner(db,"automation.create",p)?.n("job");
        let item=related_item(&lab,None)?;
        call_owner(db,"bots.items.link",json!({"item":item,"botId":lab.a["bot"],"refs":[format!("automation:{job}")]}))?;
        if action!="repeat" {
            let manual=manual(db,job)?;
            let card=schedule::run_card(db,manual.s("chat"),manual["run"].n("message"))?.unwrap();
            assert!(card["wait"].is_null() && !card.yes("replayed"));
            assert!(!schedule::claimed_waits(db)?.contains(&job));
            db.exec("UPDATE messages SET delivery='sent' WHERE id=?",params![manual["run"]["message"]])?;
            db.exec("UPDATE schedules SET deadline=? WHERE id=?",params![now()-1,job])?;
            if action=="precheck" {
                db.exec("UPDATE schedules SET definition=json_set(definition,'$.precheck',json_object('command','true')) WHERE id=?",[job])?;
            }
            tick(db)?;
            let first=db.one("SELECT * FROM executions WHERE job=? AND slot IS NOT NULL",[job])?;
            if action=="accepted" {
                db.exec("UPDATE messages SET delivery='sent' WHERE id=?",params![first["message"]])?;
                db.exec("UPDATE executions SET ack_at=? WHERE id=?",params![now(),first["id"]])?;
            } else {
                db.exec("UPDATE messages SET delivery='failed' WHERE id=?",params![first["message"]])?;
                db.exec("INSERT INTO timings(message,dispatch_failure) VALUES(?,'transport')",params![first["message"]])?;
                db.exec("UPDATE executions SET created=? WHERE id=?",params![now()-121_000,first["id"]])?;
                tick(db)?;
                let next=db.one("SELECT message FROM executions WHERE job=? AND slot LIKE '%-retry-1'",[job])?;
                if action=="precheck" {
                    db.exec("UPDATE messages SET delivery='running' WHERE id=?",params![next["message"]])?;
                }
            }
        }
        assert!(call_owner(db,"automation.delete",json!({"id":job}))?.yes("removed"));
        let history=db.rows("SELECT json_extract(detail,'$.ending.kind') AS ending FROM events WHERE item=? AND kind='wait_ended'",[item])?;
        if action=="repeat" {
            assert!(history.is_empty());
            continue;
        }
        assert_eq!(history.len(),1);
        let accepted=action=="accepted";
        assert_eq!(history[0]["ending"],if accepted{"deadline"}else{"cancelled"});
        let read=item_wait_history(db,item,&lab.a["bot"])?;
        assert_eq!(read.len(),1);
        assert_eq!(read[0]["id"],job.to_string());
        assert_eq!(read[0]["name"],"日課");
        assert_eq!(read[0]["ending"]["kind"],history[0]["ending"]);
        assert!(read[0]["ending"]["at"].is_number());
        if !accepted {
            assert!(read[0]["runId"].is_null() && read[0]["chatId"].is_null());
        }
        let saved=db.one("SELECT json_extract(card,'$.automationSaved.wait.ending') AS ending FROM messages
            WHERE json_extract(card,'$.automationSaved.id')=?",[job])?;
        assert_eq!(saved["ending"],if accepted{"ended"}else{"cancelled"});
        let notices=db.rows("SELECT id FROM messages WHERE role='notice' AND body LIKE '待機を取り消しました%'",[])?;
        assert_eq!(notices.len(),usize::from(!accepted));
    }
    Ok(())
}

fn item_wait_history(db: &Store, item: i64, bot: &V) -> Result<Vec<V>> {
    let reopened = Store::open(&db.root)?;
    let show = call_owner(&reopened, "bots.items.show", json!({"item":item,"botId":bot}))?;
    Ok(show["events"].as_array().unwrap().iter().filter(|e| e["kind"]=="wait_ended")
        .map(|e| e["data"].clone()).collect())
}

#[test]
fn delivery_item_wait_preserves_occurrence_and_chat_after_removal() -> Result<()> {
    for (event,automatic) in [(true,false),(true,true),(false,false),(false,true)] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let bot=&lab.a["bot"];
        let mut p=bot_job(&lab,"chat")?;
        p["enabled"]=json!(true);
        p["callerSessionId"]=lab.a["chat"].clone();
        p["once"]=json!({"by":now()+60_000});
        p["dtstart"]=json!(253370764800000_i64);
        db.exec("INSERT INTO github_accounts(user_id,login) VALUES('101','Ann')",[])?;
        db.exec("INSERT INTO github_routes(owner,repo_id,repo,bot,handle,created,since)
            VALUES('101','12','Org/Repo',?,'a','','')",params![bot])?;
        p["on"]=json!([{"id":"rule","event":"comment","source":"github","subject":"org/repo#42",
            "textContains":"private","from":["101"]}]);
        let job=call_owner(db,"automation.create",p)?.n("job");
        let item=related_item(&lab,None)?;
        call_owner(db,"bots.items.link",json!({"item":item,"botId":bot,"refs":[format!("automation:{job}")]}))?;
        let at=now()-120_000;
        db.exec("UPDATE schedules SET created_at=? WHERE id=?",params![at-30_000,job])?;
        call_owner(db,"automation.update",json!({"id":job,"callerSessionId":lab.a["chat"],"updates":{"title":"更新後の名前"}}))?;
        let updated=db.one("SELECT created,json_extract(card,'$.automationSaved.wait.madeAt') AS stamp
            FROM messages WHERE json_extract(card,'$.automationSaved.id')=? ORDER BY id DESC LIMIT 1",[job])?;
        assert_eq!(updated["created"],updated["stamp"]);
        assert!(updated.n("stamp")>at);
        if event {
            let input=json!({"_eventBot":bot,"_placeId":"github:101:12","_owner":true,"_actorId":"101",
                "_eventRepo":"Org/Repo","event":"github.comment","key":"comment:2","body":"private notification",
                "subject":"org/repo#42","occurredAt":at,"automationId":job});
            let result=db.tx(true,||schedule::events::emit(db,&input,&mut Effects::default(),true))?;
            assert_eq!(result["queued"],1);
        } else {
            db.exec("UPDATE schedules SET deadline=? WHERE id=?",params![at,job])?;
            tick(db)?;
        }
        let run=db.one("SELECT id,message,chat FROM executions WHERE job=? AND slot IS NOT NULL",[job])?;
        db.exec("UPDATE executions SET ack_at=? WHERE id=?",params![now(),run["id"]])?;
        db.exec("UPDATE messages SET delivery=? WHERE id=?",params![if automatic{"sent"}else{"running"},run["message"]])?;
        if automatic {
            tick(db)?;
        } else {
            assert!(call_owner(db,"automation.delete",json!({"id":job}))?.yes("removed"));
        }
        tick(db)?;
        assert!(!db.has("SELECT 1 FROM schedules WHERE id=?",[job])?);
        assert_eq!(db.has("SELECT 1 FROM executions WHERE job=?",[job])?,automatic);
        let history=item_wait_history(db,item,bot)?;
        assert_eq!(history.len(),1);
        let entry=&history[0];
        assert_eq!(entry["id"],job.to_string());
        assert_eq!(entry["name"],"更新後の名前");
        assert_eq!(entry["on"],json!([{"event":"comment","source":"github","subject":"org/repo#42"}]));
        assert_eq!(entry["chatId"],run["chat"]);
        assert_eq!(entry["runId"],run.n("id").to_string());
        assert!(!entry.to_string().contains("private"));
        let ending=if event { json!({"kind":"event","at":at,"event":{"source":"github","event":"comment"}}) }
            else { json!({"kind":"deadline","at":at}) };
        assert_eq!(entry["ending"],ending);
        assert!(db.has("SELECT 1 FROM messages WHERE json_extract(card,'$.automationSaved.id')=?
            AND json_extract(card,'$.automationSaved.wait.at')=?",params![job,at])?);
    }
    Ok(())
}

#[test]
fn delivery_item_wait_exhaustion_does_not_report_a_launch() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let job=expired_wait(&lab)?;
    let item=related_item(&lab,None)?;
    call_owner(db,"bots.items.link",json!({"item":item,"botId":lab.a["bot"],"refs":[format!("automation:{job}")]}))?;
    for n in 1..=5 {
        tick(db)?;
        let attempts=db.rows("SELECT id,message FROM executions WHERE job=? ORDER BY id DESC",[job])?;
        assert_eq!(attempts.len(),n);
        let at=now()-31*60_000;
        db.exec("UPDATE executions SET status='dispatch_failed',created=?,ack_at=? WHERE id=?",
            params![at,at,attempts[0]["id"]])?;
        db.exec("UPDATE messages SET delivery='failed' WHERE id=?",params![attempts[0]["message"]])?;
        db.exec("INSERT INTO timings(message,dispatch_failure) VALUES(?,'transport')",params![attempts[0]["message"]])?;
    }
    tick(db)?;
    assert!(!db.has("SELECT 1 FROM schedules WHERE id=?",[job])?);
    assert_eq!(db.rows("SELECT id FROM executions WHERE job=?",[job])?.len(),5);
    assert!(item_wait_history(db,item,&lab.a["bot"])?.is_empty());
    assert!(!db.has("SELECT 1 FROM messages WHERE role='notice' AND body LIKE '待機を取り消しました%'",[])?);
    Ok(())
}

#[test]
fn handover_keeps_source_edits_invalid()->Result<()> {
    for changed_permission in [false,true] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let old=lab.a.s("chat");
        let job=call_owner(db,"automation.create",bot_job(&lab,"chat")?)?.n("job");
        let run=manual(db,job)?;
        let mid=db.one("SELECT message FROM executions WHERE id=?",[run.n("execution")])?.n("message");
        if changed_permission {
            db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES('chat.permission/'||?,'read')",[old])?;
        } else {
            db.exec("UPDATE messages SET body='変更した依頼' WHERE id=?",[mid])?;
        }
        let next=db.tx(true,||chats::reset(db,&lab.a,&mut Effects::default()))?;
        let reopened=Store::open(&db.root)?;
        assert!(!jobs::dispatch::valid(&reopened,&reopened.chat(next.s("chat"))?,mid)?);
    }
    Ok(())
}

#[test]
fn automation_input_survives_fold_reopen_and_prune() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let p = json!({"title":"更新","prompt":"確認 🙂 /plan","days":"event","at":"build.done","enabled":true,
        "bot":{"botId":lab.a["bot"],"runsIn":"chat","resultsTo":"chat"}});
    let job = call_owner(db, "automation.create", p)?.n("job");
    let event = |key: &str| {
        db.tx(true, || schedule::change(db, "event.emit", &json!({
            "event":"build.done","key":key,"body":format!("from {key} /compact now"),
            "subject":"sample","_eventActor":"偽名","_actorId":"偽ID"
        }), &mut Effects::default()))
    };
    assert_eq!(event("one")?["queued"], 1);
    assert_eq!(event("two")?["folded"], 1);
    let opened = Store::open(&db.root)?;
    let row = opened.one("SELECT m.* FROM messages m JOIN executions e ON e.message=m.id AND e.chat=m.chat WHERE e.job=?", [job])?;
    let source = context::input::fields(&row);
    assert_eq!(source["triggeredBy"], json!({"source":"local","event":"build.done"}));
    assert_eq!(source["memorySource"], "local");
    let card = schedule::run_card(&opened, row.s("chat"), row.n("id"))?.unwrap();
    assert_eq!(source["instructionsLength"], card["instructionLength"]);
    assert_eq!(card["event"]["text"], "from one /compact now");
    let words = context::input::words("agy", &row, row.s("body"));
    assert!(words.starts_with("確認 🙂 /plan\n\n"));
    assert!(words.contains("from one /\u{200b}compact now"));
    assert_eq!(context::input::words("claude",&row,row.s("body")),row.s("body"));
    let mut chat = opened.chat(row.s("chat"))?;
    chat["agent"] = json!("agy");
    let mut plan = context::Plan::default();
    let rendered = plan.render(&chat, &row, json!({}), "履歴 /history\n", "automation", &words);
    assert!(rendered.contains("履歴 /\u{200b}history\n"));
    assert!(rendered.ends_with(&words));
    let key = crate::queue::fingerprint(row.s("chat"), row.s("body"), &json!([]));
    assert!(context::input::save(&opened,lab.b.s("chat"),row.n("id"),&source).is_err());
    opened.exec("UPDATE messages SET delivery='sent' WHERE id=?", [row.n("id")])?;
    opened.exec("DELETE FROM executions WHERE message=?", [row.n("id")])?;
    let stored = opened.one("SELECT * FROM messages WHERE id=?", [row.n("id")])?;
    assert_eq!(stored["body"], row["body"]);
    assert_eq!(context::input::fields(&stored), source);
    assert_eq!(crate::queue::fingerprint(stored.s("chat"),stored.s("body"),&json!([])),key);
    assert_eq!(memorylog::turn_source(&opened, stored.n("id"), memorylog::origin(&opened,&stored)?)?, "local");
    Ok(())
}

#[test]
fn wait_edit_boundary_and_retry() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let job = call_owner(db, "automation.create", bot_job(&lab, "chat")?)?.n("job");
    db.exec("UPDATE schedules SET created_at=1 WHERE id=?", [job])?;
    let mid = db.add(lab.a.s("chat"), "automation", "以前の予定", true, &json!({"purpose":"normal"}))?;
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [mid])?;
    db.exec("INSERT INTO timings(message,dispatch_failure) VALUES(?,'transport')", [mid])?;
    db.exec("INSERT INTO executions(job,chat,message,slot,created,prompt,spec,scheduled_for)
        VALUES(?,?,?,'at-1',1,'以前の予定','{}',1)", params![job,lab.a["chat"],mid])?;
    let before = now();
    let saved = call_owner(db, "automation.update", json!({"id":job,"updates":{
        "enabled":true,"dtstart":253370764800000_i64,"once":{"by":before+60000,"since":1}
    }}))?;
    let since = saved["automation"]["once"].n("since");
    assert!((before..=now()).contains(&since));
    assert_eq!(saved["automation"]["createdAt"], 1);
    tick(db)?;
    assert_eq!(db.rows("SELECT id FROM executions WHERE job=?", [job])?.len(), 1);
    // The last scheduled slot was at the boundary, but started after it.
    db.exec("UPDATE executions SET scheduled_for=?,created=? WHERE message=?", params![since,since+1,mid])?;
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [mid])?;
    assert!(!schedule::claimed_waits(db)?.contains(&job));
    let next = call_owner(db, "automation.update", json!({"id":job,"updates":{
        "once":{"by":since+120000,"since":since+10000},
        "bot":{"botId":lab.b["bot"],"runsIn":"chat","resultsTo":"chat"}
    }}))?;
    assert_eq!(next["automation"]["once"]["since"], since);
    assert_eq!(next["automation"]["nextRunAt"], since+120000);
    tick(db)?;
    assert!(db.has("SELECT 1 FROM schedules WHERE id=?", [job])?);
    db.exec("UPDATE executions SET scheduled_for=? WHERE message=?", params![since+1,mid])?;
    assert!(schedule::claimed_waits(db)?.contains(&job));
    Ok(())
}

#[test]
fn wait_edit_cli_timezone() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let run = |args:&[&str]| jobs::cli::run(db,&args.iter().map(|s|s.to_string()).collect::<Vec<_>>(),None);
    let saved = run(&["create","--bot",lab.a.s("bot"),"--trigger","daily","--timezone","Asia/Tokyo",
        "--name","点検","--prompt","報告","--disabled"])?;
    let id = &saved.n("job").to_string();
    let future = response::iso(now()+5*86_400_000)?;
    let wall = future.trim_end_matches('Z');
    let utc = schedule::deadline(wall,"UTC")?;
    assert!(run(&["edit","--id",id,"--by",wall]).is_err());
    let wait = run(&["edit","--id",id,"--trigger","none","--once","--by",wall])?;
    assert_eq!(wait["automation"]["once"]["by"], utc-9*3_600_000);
    assert_eq!(wait["automation"]["bot"]["runsIn"], saved["automation"]["bot"]["runsIn"]);
    let edit = run(&["edit","--id",id,"--once","--by",&format!("{wall}-02:00")])?;
    assert_eq!(edit["automation"]["once"]["by"], utc+2*3_600_000);
    assert_eq!(edit["automation"]["once"]["since"], wait["automation"]["once"]["since"]);
    let edit = run(&["edit","--id",id,"--once","--by",wall,"--timezone","UTC"])?;
    assert_eq!(edit["automation"]["once"]["by"], utc);
    assert!(run(&["edit","--id",id,"--once","--by","2020-01-01"]).is_err());
    let mut p = bot_job(&lab,"chat")?;
    p["dtstart"] = json!(253370764800000_i64);
    p["once"] = json!({"by":utc,"since":1});
    let direct = call_owner(db,"automation.create",p)?;
    assert!(direct["automation"]["once"].get("since").is_none());
    let edit = call_owner(db,"automation.update",json!({"id":direct["job"],"updates":{"once":{"by":utc+1,"since":1}}}))?;
    assert!(edit["automation"]["once"].get("since").is_none());
    Ok(())
}

#[test]
fn wait_edit_event_history() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let owner = lab.a.s("bot");
    db.exec("INSERT INTO github_accounts(user_id,login) VALUES('101','Ann')",[])?;
    db.exec("INSERT INTO github_routes(owner,repo_id,repo,bot,handle,created,since) VALUES('101','12','Org/Repo',?,'a','','')",[owner])?;
    let run = |args:&[&str]| jobs::cli::run(db,&args.iter().map(|s|s.to_string()).collect::<Vec<_>>(),None);
    let job = run(&["create","--bot",owner,"--name","監視","--prompt","報告","--on","github.comment subject=org/repo#42"])?.n("job");
    let emit = |key:&str| db.tx(true,||schedule::events::emit(db,&json!({
        "_eventBot":owner,"_placeId":"github:101:12","_owner":true,"_actorId":"101","_eventRepo":"Org/Repo",
        "event":"github.comment","key":key,"body":"New text","subject":"org/repo#42","occurredAt":now(),"automationId":job
    }),&mut Effects::default(),true));
    assert_eq!(emit("comment:1")?["queued"],1);
    db.exec("UPDATE schedules SET created_at=1 WHERE id=?",[job])?;
    let saved = run(&["edit","--id",&job.to_string(),"--once"])?;
    let since = saved["automation"]["once"].n("since");
    assert!(since > 1);
    assert_eq!(saved["automation"]["nextRunAt"],since+7*86_400_000);
    db.exec("UPDATE executions SET created=?,scheduled_for=? WHERE job=?",params![since,since+1,job])?;
    assert!(!schedule::claimed_waits(db)?.contains(&job));
    assert_eq!(emit("comment:2")?["queued"],1);
    db.exec("UPDATE executions SET created=?,scheduled_for=? WHERE id=(SELECT max(id) FROM executions WHERE job=?)",
        params![since+1,since,job])?;
    assert!(schedule::claimed_waits(db)?.contains(&job));
    assert_eq!(emit("comment:3")?["queued"],0);
    Ok(())
}

#[test]
fn wait_edit_launch_and_retirement_include_all_runs() -> Result<()> {
    for old_schedule in [true, false] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let id = expired_wait(&lab)?;
        let run = manual(db, id)?;
        let mid = db.one("SELECT message FROM executions WHERE id=?", [run.n("execution")])?.n("message");
        if old_schedule {
            // The old slot is outside the wait, the deadline is inside it.
            db.exec("UPDATE schedules SET definition=json_set(definition,'$.once.since',deadline-1)
                WHERE id=?", [id])?;
            db.exec("UPDATE executions SET slot='at-1',scheduled_for=1 WHERE message=?", [mid])?;
        }
        let deadlines = || db.rows("SELECT message FROM executions WHERE job=? AND slot LIKE 'once-%'", [id]);
        for state in ["held", "queued", "running"] {
            db.exec("UPDATE messages SET delivery=? WHERE id=?", params![state,mid])?;
            tick(db)?;
            assert!(deadlines()?.is_empty(), "old_schedule={old_schedule}, {state}");
            assert!(!schedule::claimed_waits(db)?.contains(&id));
        }
        // Receipt frees the launch lane but the chat is still working.
        db.exec("UPDATE executions SET ack_at=? WHERE message=?", params![now(),mid])?;
        tick(db)?;
        let launched = deadlines()?;
        assert_eq!(launched.len(), 1);
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [launched[0].n("message")])?;
        tick(db)?;
        assert!(db.has("SELECT 1 FROM schedules WHERE id=?", [id])?);
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [mid])?;
        tick(db)?;
        assert!(!db.has("SELECT 1 FROM schedules WHERE id=?", [id])?);
        assert_eq!(deadlines()?.len(), 1);
    }
    Ok(())
}
