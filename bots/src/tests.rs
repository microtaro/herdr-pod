use super::*;

// Isolate storage and examine pending terminal actions without starting a subscription client.
struct Lab {
    db: Store,
    a: V,
    b: V,
    c: V,
}
impl Lab {
    fn new() -> Result<Self> {
        let db = Store::open(&env::temp_dir().join(format!("herdr-test-{}", uid())))?;
        let a = db.call("bot.save", &json!({"name":"統括"}))?;
        let b = db.call("bot.save", &json!({"name":"東"}))?;
        let c = db.call("bot.save", &json!({"name":"西"}))?;
        Ok(Self { db, a, b, c })
    }
    fn room(&self) -> Result<Vec<V>> {
        let room = self.db.call(
            "room.create",
            &json!({"name":"チーム","members":[self.a["bot"],self.b["bot"],self.c["bot"]]}),
        )?;
        rooms::members(&self.db, room.s("room"))
    }
    fn post(&self, c: &V, body: &str) -> Result<V> {
        let mid = self.db.add(c.s("id"), "owner", body, true, &V::Null)?;
        self.db.one("SELECT * FROM messages WHERE id=?", [mid])
    }
    fn work(&self, op: &str, p: V, fx: &mut Effects) -> Result<V> {
        self.db
            .tx(true, || work::change(&self.db, op, &p, None, fx))
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            self.db.conn = Connection::open_in_memory().unwrap();
        }
        let _ = fs::remove_dir_all(&self.db.root);
    }
}
#[test]
fn peer_roots_are_independent() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let team = lab.room()?;
    let mut fx = Effects::default();
    let leader = &team[0];
    let east = &team[1];
    let west = &team[2];
    let one = lab.post(leader, "案件A")?;
    let two = lab.post(leader, "案件B")?;
    let ask = |m: &V, name: &str| -> Result<V> {
        let req = rooms::handoff(
            db,
            leader,
            m,
            &json!({"target":name,"body":"数量を報告"}),
            &mut Effects::default(),
        )?;
        db.one("SELECT * FROM messages WHERE id=?", [req.n("message")])
    };
    let x = ask(&one, "東")?;
    let y = ask(&one, "西")?;
    let z = ask(&two, "東")?;
    assert_eq!(ask(&one, "東")?, x);
    assert!(ask(&one, lab.a.s("chat")).is_err());
    let mut deep = one.clone();
    deep["depth"] = json!(4);
    assert_eq!(ask(&deep, "東")?, x);
    rooms::finish(db, east, &x, "36", &mut fx)?;
    assert!(fx.wake.is_empty());
    rooms::finish(db, east, &z, "18", &mut fx)?;
    assert_eq!(fx.wake, vec![leader.s("id")]);
    assert!(db.has("SELECT 1 FROM messages WHERE role='answer' AND body='36' AND delivery='held' AND root=? AND reply_to=?", params![one["id"], x["id"]])?);
    rooms::change(db, "stop", &json!({"chat":west["id"]}), &mut fx)?;
    let replies = db.rows("SELECT * FROM messages WHERE root=? AND role IN ('answer','failure') AND delivery='queued' ORDER BY id", [one.n("id")])?;
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[1]["reply_to"], y["id"]);
    rooms::answer(db, west, &y, "遅れた返信", false, &mut fx)?;
    assert!(!db.has("SELECT 1 FROM messages WHERE body='遅れた返信'", [])?);
    Ok(())
}
#[test]
fn mentions_and_thread_boundaries() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let team = lab.room()?;
    let mut fx = Effects::default();
    let msg = lab.post(&team[0], "調査")?;
    rooms::finish(
        db,
        &team[0],
        &msg,
        "@東 お願いします。@東\n> @西\n`@西`\n“@西” @everyone\n\n~~~\n@西\n~~~",
        &mut fx,
    )?;
    assert_eq!(fx.wake, vec![team[1].s("id")]);
    let r = db.call(
        "room.thread",
        &json!({"room":team[0]["room"],"name":"別案件"}),
    )?;
    assert_eq!(rooms::members(db, r.s("room"))?.len(), 3);
    assert!(
        db.call("snapshot", &json!({"chat":r["chat"]}))?["messages"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    rooms::change(db, "room.stop", &json!({"room":team[0]["room"]}), &mut fx)?;
    assert!(
        rooms::handoff(
            db,
            &team[0],
            &msg,
            &json!({"target":"西","body":"遅延"}),
            &mut fx
        )
        .is_err()
    );
    assert!(db.has(
        "SELECT 1 FROM rooms WHERE main=? AND id=?",
        params![team[0]["room"], r["room"]]
    )?);
    Ok(())
}
#[test]
fn ownership_is_enforced() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut fx = Effects::default();
    let a = db.chat(lab.a.s("chat"))?;
    let b = db.chat(lab.b.s("chat"))?;
    let id = lab
        .work("item.add", json!({"chat":a["id"],"title":"確認"}), &mut fx)?
        .n("item");
    let done = json!({"item":id,"state":"done"});
    assert!(work::change(db, "item.set", &done, Some(&b), &mut fx).is_err());
    lab.work("item.assign", json!({"item":id,"bot":null}), &mut fx)?;
    assert!(work::change(db, "item.set", &done, Some(&a), &mut fx).is_err());
    let msg = lab.post(&a, "資料")?;
    let p = rooms::handoff(
        db,
        &a,
        &msg,
        &json!({"target":"東","body":"進捗","purpose":"status"}),
        &mut fx,
    )?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND chat=? AND delivery='saved'",
        params![p["message"], b["id"]]
    )?);
    Ok(())
}
#[test]
fn dependencies_pause_gate_and_pr_guard() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut fx = Effects::default();
    let run = lab
        .work(
            "run.create",
            json!({"chat":lab.a["chat"],"title":"調整"}),
            &mut fx,
        )?
        .n("run");
    let a = lab
        .work(
            "item.add",
            json!({"run":run,"chat":lab.b["chat"],"title":"検査"}),
            &mut fx,
        )?
        .n("item");
    let b = lab
        .work(
            "item.add",
            json!({"run":run,"chat":lab.c["chat"],"title":"報告","deps":[a]}),
            &mut fx,
        )?
        .n("item");
    let gate = lab.work(
        "gate.create",
        json!({"run":run,"body":"進めていい？"}),
        &mut fx,
    )?;
    lab.work("run.start", json!({"run":run}), &mut fx)?;
    assert!(fx.wake.is_empty());
    assert!(lab.work("item.send", json!({"item":b}), &mut fx).is_err());
    lab.work(
        "gate.resolve",
        json!({"gate":gate["gate"],"answer":"承認"}),
        &mut fx,
    )?;
    assert_eq!(fx.wake, vec![lab.b.s("chat")]);
    fx.wake.clear();
    lab.work(
        "item.link",
        json!({"item":a,"name":"PR","target":"https://example.org/a/b/pull/1"}),
        &mut fx,
    )?;
    assert!(
        lab.work("item.set", json!({"item":a,"state":"done"}), &mut fx)
            .is_err()
    );
    lab.work(
        "item.linkState",
        json!({"item":a,"link":1,"state":"merged"}),
        &mut fx,
    )?;
    lab.work("run.stop", json!({"run":run}), &mut fx)?;
    lab.work("item.set", json!({"item":a,"state":"done"}), &mut fx)?;
    assert!(fx.wake.is_empty());
    lab.work("run.resume", json!({"run":run}), &mut fx)?;
    assert_eq!(fx.wake, vec![lab.c.s("chat")]);
    lab.work("item.set", json!({"item":b,"state":"done"}), &mut fx)?;
    assert!(db.has("SELECT 1 FROM runs WHERE id=? AND state='done'", [run])?);
    assert_eq!(
        db.rows("SELECT * FROM dispatches WHERE state='done'", [])?
            .len(),
        2
    );
    Ok(())
}
#[test]
fn stale_wait_checks_once() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut fx = Effects::default();
    let id = lab
        .work(
            "item.add",
            json!({"chat":lab.a["chat"],"title":"待機"}),
            &mut fx,
        )?
        .n("item");
    lab.work(
        "item.set",
        json!({"item":id,"state":"waiting","reason":"回答待ち"}),
        &mut fx,
    )?;
    schedule::tick(db, &mut fx)?;
    assert!(fx.wake.is_empty());
    db.exec(
        "UPDATE events SET created=created-3*86400000 WHERE item=?",
        [id],
    )?;
    schedule::tick(db, &mut fx)?;
    assert!(fx.wake.is_empty());
    db.exec(
        "UPDATE events SET created=created-2*86400000 WHERE item=?",
        [id],
    )?;
    db.exec(
        "UPDATE items SET snoozed=? WHERE id=?",
        params![now() - 1, id],
    )?;
    schedule::tick(db, &mut fx)?;
    assert!(fx.wake.is_empty());
    db.exec("UPDATE items SET snoozed=0 WHERE id=?", [id])?;
    schedule::tick(db, &mut fx)?;
    schedule::tick(db, &mut fx)?;
    assert_eq!(fx.wake, vec![lab.a.s("chat")]);
    Ok(())
}
#[test]
fn profile_layout_and_foreign_keys() -> Result<()> {
    let l = Lab::new()?;
    assert!(l.db.has("SELECT 1 FROM pragma_foreign_keys WHERE foreign_keys=1", [])?);
    let tree = json!({"options":{"old":{"kind":"switch","default":false}},"children":[{"id":"sidebar","children":[{"id":"sidebar-lists","type":"column","children":[{"id":"spaces"},{"id":"agents"}]}]}]});
    let out = layout::with_bots(tree.clone())?;
    assert_eq!(out["options"]["old"], tree["options"]["old"]);
    assert_eq!(out["options"].as_object().unwrap().len(), 2);
    let switch = &out["options"]["pod_show_mods"];
    assert_eq!(switch["kind"], "switch");
    assert_eq!(switch["default"], true);
    assert_eq!(switch["set"]["off"]["bots-list"]["hidden"], true);
    assert_eq!(switch["set"]["on"]["bots-list"]["hidden"], false);
    assert_eq!(
        out["children"][0]["children"][0]["children"][1]["children"],
        tree["children"][0]["children"][0]["children"]
    );
    assert!(layout::with_bots(out).is_err());
    Ok(())
}
#[test]
fn images_are_stable_and_tamper_evident() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let src = db.root.join("test.webp");
    let data = fs::read(Path::new(BASE).join("mods/bots/faces/A1.webp"))?;
    fs::write(&src, &data)?;
    let args = json!({"attachments":[src]});
    let a = files::preserve(db, &args)?;
    assert_eq!(files::preserve(db, &args)?, a);
    let dst = Path::new(a["attachments"][0].as_str().unwrap());
    fs::remove_file(&src)?;
    assert_eq!(files::verify(dst)?, data);
    fs::write(dst, b"wrong")?;
    assert!(files::verify(dst).is_err());
    Ok(())
}
#[test]
fn explicit_skills_and_unlinking() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let path = db.root.join("project");
    let skill = path.join(".agents/skills/sample");
    fs::create_dir_all(&skill)?;
    fs::write(skill.join("SKILL.md"), "# Example")?;
    let b = db.call("bot.save", &json!({"name":"Skill test","project":path}))?;
    let option = db.call("skills", &b)?["skills"][0].clone();
    let mut p = json!({"name":option["name"],"source":option["source"],"bot":b["bot"],"revision":1,"link":true});
    db.call("skill.link", &p)?;
    assert_eq!(db.call("profile", &b)?["skills"], json!(["sample"]));
    assert!(db.call("skill.link", &p).is_err());
    p["revision"] = json!(2);
    p["link"] = json!(false);
    db.call("skill.link", &p)?;
    assert!(skill.join("SKILL.md").is_file());
    assert_eq!(db.call("profile", &b)?["skills"], json!([]));
    Ok(())
}
#[test]
fn disable_and_resume_preserve_jobs_and_per_bot_state() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let j = db.call(
        "job.add",
        &json!({"chat":lab.a["chat"],"days":"event","title":"報告","at":"report","prompt":"確認"}),
    )?;
    db.call("job.toggle", &j)?;
    db.call("bot.toggle", &json!({"bot":lab.b["bot"],"field":"paused"}))?;
    for feature in ["automations", "bots"] {
        let set = |enabled: bool| {
            db.call(
                "mods.setEnabled",
                &json!({"feature":feature,"enabled":enabled}),
            )
        };
        set(false)?;
        let second = Store::open(&db.root)?;
        assert_eq!(second.features()?.json()[feature], false);
        assert!(second.call("job.run", &j).is_err());
        assert_eq!(
            second.call(
                "event.emit",
                &json!({"event":"report","body":"test","key":feature})
            )?["queued"],
            0
        );
        let mut fx = Effects::default();
        schedule::tick(&second, &mut fx)?;
        assert!(fx.wake.is_empty());
        set(true)?;
        assert!(second.bot(lab.b.s("bot"))?.yes("paused"));
        assert!(second.has("SELECT 1 FROM schedules WHERE enabled=1", [])?);
        assert!(!second.has("SELECT 1 FROM executions", [])?);
    }
    let mut fx = Effects::default();
    schedule::change(db, "job.run", &j, &mut fx)?;
    assert_eq!(fx.wake, vec![lab.a.s("chat")]);
    Ok(())
}
#[test]
fn events_cancel_and_replay() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let j = db.call("job.add", &json!({"chat":lab.a["chat"],"days":"event","title":"日報","at":"test.finish","prompt":"確認"}))?;
    db.call("job.toggle", &j)?;
    let emit = || {
        schedule::change(
            db,
            "event.emit",
            &json!({"event":"test.finish","key":"abcd","body":"完了"}),
            &mut Effects::default(),
        )
    };
    assert_eq!(emit()?["queued"], 1);
    assert_eq!(emit()?["queued"], 0);
    let run = db.one("SELECT * FROM executions", [])?;
    db.call("job.cancel", &json!({"job":j["job"],"execution":run["id"]}))?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='canceled'",
        [run.n("message")]
    )?);
    db.call("job.remove", &j)?;
    let k = db.call("job.add", &json!({"chat":lab.a["chat"],"days":"event","title":"週報","at":"test.finish","prompt":"集計"}))?;
    assert_ne!(j, k);
    Ok(())
}
#[test]
fn tidy_rejects_conflicting_memory() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let b = db.profile(db.bot(lab.a.s("bot"))?)?;
    let mut m = lab.post(&db.chat(lab.a.s("chat"))?, "記憶を整理")?;
    m["purpose"] = json!("tidy");
    schedule::prompt(db, &b, &m)?;
    db.update_note(&b, "MEMORY.md", "人が更新")?;
    schedule::propose(db, &b, &m, "整理案")?;
    assert!(db.call("suggestion.accept", &json!({"id":1})).is_err());
    assert_eq!(db.call("profile", &lab.a)?["memory"], "人が更新");
    db.call("suggestion.dismiss", &json!({"id":1}))?;
    Ok(())
}

#[test]
fn select_and_cancel_a_plan() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let owner = &lab.a["chat"];
    let mut fx = Effects::default();
    let plan = db.call("run.create", &json!({"chat":owner,"title":"計画１"}))?;
    let b = db.call("run.create", &json!({"chat":owner,"title":"計画２"}))?;
    assert_eq!(
        db.call("run.current", &json!({"chat":owner}))?["current"]["id"],
        b["run"]
    );
    assert!(
        db.call("run.use", &json!({"chat":lab.b["chat"],"run":plan["run"]}))
            .is_err()
    );
    assert_eq!(
        db.call("run.use", &json!({"chat":owner,"run":plan["run"]}))?["current"]["id"],
        plan["run"]
    );
    let p = lab.work(
        "item.add",
        json!({"chat":lab.b["chat"],"title":"確認","run":plan["run"]}),
        &mut fx,
    )?;
    lab.work("run.start", plan.clone(), &mut fx)?;
    let q = lab.work(
        "gate.create",
        json!({"run":plan["run"],"body":"保留"}),
        &mut fx,
    )?;
    lab.work("run.cancel", plan.clone(), &mut fx)?;
    assert!(!db.has(
        "SELECT 1 FROM messages WHERE item=? AND delivery IN ('queued','running')",
        [p.n("item")]
    )?);
    assert!(db.has(
        "SELECT 1 FROM items WHERE id=? AND state='canceled'",
        [p.n("item")]
    )?);
    assert!(db.has(
        "SELECT 1 FROM gates WHERE id=? AND answer IS NOT NULL",
        [q.n("gate")]
    )?);
    assert!(db.call("run.resume", &plan).is_err());
    assert!(db.call("run.use", &json!({"chat":owner,"run":null}))?["current"].is_null());
    Ok(())
}

#[test]
fn package_preview_does_not_transfer_private_state() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = db.call("bot.save", &json!({"name":"受付","role":"依頼を記録","memory":"private-only","agent":"agy","model":"private-name","tools":"{}"}))?;
    let prepared = db.call("share.prepare", &bot)?;
    assert_eq!(prepared["manifest"]["agentHint"], "antigravity");
    let send = json!({"bot":bot["bot"],"check":prepared["check"]});
    let saved = db.call("share.export", &send)?;
    let folder = Path::new(saved.s("folder"));
    assert!(!folder.join("MEMORY.md").exists());
    let file = fs::read_to_string(folder.join("dev.orca.bot-sharing/bot.json"))?;
    assert!(!file.contains("private") && !file.contains("/tmp/"));
    fs::write(folder.join("MEMORY.md"), "never import this")?;
    let preview = db.call("import.preview", &saved)?;
    assert_eq!(preview["role"], "依頼を記録");
    assert_eq!(preview["name"], "受付");
    assert!(preview.get("memory").is_none());
    db.update_note(&db.bot(bot.s("bot"))?, "SOUL.md", "変更済み")?;
    assert!(db.call("share.export", &send).is_err());
    Ok(())
}

#[test]
fn unique_default_names() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    for expected in ["New bot", "New bot 2"] {
        let id = db.call("bot.save", &json!({"name":""}))?;
        assert_eq!(db.bot(id.s("bot"))?["name"], expected);
    }
    assert!(db.call("bot.save", &json!({"name":"abc\nxyz"})).is_err());
    Ok(())
}

#[test]
fn planned_by_agent_stays_pending() -> Result<()> {
    let lab = Lab::new()?;
    let c = lab.db.chat(lab.a.s("chat"))?;
    let mut fx = Effects::default();
    let add = |state: &str, fx: &mut Effects| {
        work::change(
            &lab.db,
            "item.add",
            &json!({"chat":c["id"],"title":"保留の依頼","state":state}),
            Some(&c),
            fx,
        )
    };
    let r = add("planned", &mut fx)?;
    assert!(lab.db.has(
        "SELECT 1 FROM items WHERE id=? AND state='planned'",
        [r.n("item")]
    )?);
    assert!(fx.wake.is_empty());
    assert!(add("done", &mut fx).is_err());
    Ok(())
}

#[test]
fn mailbox_history_is_bound_to_its_turn_and_cutoff() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = db.chat(lab.a.s("chat"))?;
    let b = db.chat(lab.b.s("chat"))?;
    let c = db.chat(lab.c.s("chat"))?;
    let peer = db.call(
        "orchestration.ask",
        &json!({"chat":a["id"],"target":b["id"],"manual":true,"body":"限定の質問"}),
    )?;
    let req = json!({"op":"mail","root":peer["root"],"chat":a["id"]});
    assert_eq!(
        queries::for_agent(db, &a, &req)?["rows"][0]["body"],
        "限定の質問"
    );
    assert_eq!(
        queries::for_agent(db, &b, &req)?["rows"][0]["body"],
        "限定の質問"
    );
    assert_eq!(queries::for_agent(db, &c, &req)?["rows"], json!([]));
    db.call("bots.work.forget", &lab.a)?;
    let new = db.chat(a.s("id"))?;
    assert_eq!(queries::for_agent(db, &new, &req)?["rows"], json!([]));
    let history = json!({"op":"history","query":"質問"});
    assert_eq!(queries::for_agent(db, &c, &history)?["rows"], json!([]));
    assert_eq!(
        queries::for_agent(db, &b, &history)?["rows"][0]["id"],
        peer["message"]
    );
    Ok(())
}

#[test]
fn memory_ops_move_exact_lines_and_reject_stale_input() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let b = db.bot(bot)?;
    let original =
        "# Memory\n固定の行\n- 2026-01-01 A\n- 2026-02-01 A\n- 2026-02-02 B\n- 2026-02-03 C\n";
    db.update_note(&b, "MEMORY.md", original)?;
    let snapshot = tidy::snapshot(original);
    let plan = json!([
        {"op":"merge","lines":[snapshot[1]["ref"],snapshot[2]["ref"]],"keep":snapshot[2]["ref"]},
        {"op":"retire","line":snapshot[3]["ref"],"reason":"done"},
        {"op":"demote","lines":[snapshot[0]["ref"]],"topic":"固定"},
        {"op":"demote","lines":[snapshot[3]["ref"]],"topic":"../unsafe"},
        {"op":"demote","lines":[snapshot[4]["ref"]],"topic":"notes"}
    ]);
    let mid = db.add(lab.a.s("chat"), "automation", "整理", false, &V::Null)?;
    let run = || tidy::apply(db, bot, mid, &hash(original), &plan.to_string());
    assert!(run()?);
    let last = tidy::view(db, bot)?["last"].take();
    assert_eq!(last["summary"]["skipped"].as_array().unwrap().len(), 3);
    assert!(
        last.s("body")
            .contains("固定の行\n- 2026-02-01 A\n- 2026-02-02 B")
    );
    for (name, value) in [
        ("archive", "- 2026-01-01 A\n"),
        ("notes", "- 2026-02-03 C\n"),
    ] {
        assert_eq!(
            fs::read_to_string(Path::new(b.s("home")).join(format!("memory/{name}.md")))?,
            value
        );
    }
    assert!(run().is_err());
    db.call("bots.tidyUp.undo", &json!({"bot":bot,"id":last["rowId"]}))?;
    assert_eq!(db.profile(db.bot(bot)?)?["memory"], original);
    Ok(())
}

#[test]
fn displayed_next_run_matches_scheduler() -> Result<()> {
    let before = 1709164680000_i64;
    for (tz, days, at, start, expected) in [
        ("UTC", "once", "2024-02-29 00:03", before, 1709164980000_i64),
        ("UTC", "cron", "3 0 29 2 *", before, 1709164980000),
        ("Asia/Tokyo", "daily", "09:00", before, 1709164800000),
        // A fixed 02:30 on the spring-forward Sunday shifts to 03:30.
        (
            "America/New_York",
            "daily",
            "02:30",
            1710053880000,
            1710055800000,
        ),
    ] {
        let job = json!({"enabled":true,"at":at,"timezone":tz,"days":days});
        assert_eq!(schedule::next_at(&job, start)?, Some(expected));
        if days == "once" {
            assert!(schedule::slot(&job, expected)?.is_some());
        }
    }
    Ok(())
}

#[test]
fn independent_room_mentions_and_notifications() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let a = &seats[0];
    let topic = db.call("room.thread", &json!({"room":a["room"],"name":"別の話"}))?;
    let base = db.call("snapshot", &json!({"chat":topic["chat"]}))?;
    let msg = lab.post(a, "内容")?;
    let mut fx = Effects::default();
    for _ in 0..2 {
        rooms::finish(db, a, &msg, "@東 @西 @東 両方から報告してください", &mut fx)?;
    }
    assert_eq!(fx.wake, vec![seats[1].s("id"), seats[2].s("id")]);
    assert_eq!(
        db.one(
            "SELECT count(*) n FROM messages WHERE reply_to=? AND purpose='mention'",
            [msg.n("id")]
        )?
        .n("n"),
        2
    );
    let paused = lab.post(a, "待機")?;
    db.exec("UPDATE bots SET paused=1 WHERE id=?", [seats[1].s("bot")])?;
    rooms::finish(db, a, &paused, "@東 待機して", &mut fx)?;
    db.exec("UPDATE bots SET paused=0 WHERE id=?", [seats[1].s("bot")])?;
    rooms::finish(db, a, &paused, "@東 待機して", &mut fx)?;
    assert_eq!(fx.wake.len(), 2);
    let direct = lab.post(a, "個別")?;
    rooms::handoff(
        db,
        a,
        &direct,
        &json!({"target":"東","body":"個別連絡"}),
        &mut fx,
    )?;
    rooms::finish(db, a, &direct, "@東 個別にお願いしました", &mut fx)?;
    assert_eq!(fx.wake.len(), 3);
    db.signal_room(a["room"].as_str())?;
    let p = json!({"chat":topic["chat"],"since":base["revision"]});
    let other = db.call("snapshot", &p)?;
    assert_eq!(other["changedRooms"], json!([a["room"]]));
    assert!(other.get("messages").is_none() && other.get("bots").is_none());
    db.signal_room(topic["room"].as_str())?;
    db.signal_room(a["room"].as_str())?;
    let both = db.call("snapshot", &p)?;
    assert_eq!(both["changedRooms"].as_array().unwrap().len(), 2);
    assert_eq!(both["messages"], json!([]));
    let current = db.call(
        "snapshot",
        &json!({"chat":a["id"],"since":other["revision"]}),
    )?;
    assert!(
        current["messages"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
    );
    db.signal()?;
    let global = db.call("snapshot", &p)?;
    assert!(global.get("changedRooms").is_none() && global["bots"].is_array());
    Ok(())
}

#[test]
fn only_desktop_changes_worker_depth_and_release() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let c = lab.a.s("chat");
    let depth = |n: i64| json!({"nestedWorkerMaxDepth":n});
    assert!(db.call("worker.settings", &depth(6)).is_err());
    for invalid in [
        depth(0),
        depth(-1),
        depth(9_007_199_254_740_992),
        json!({"nestedWorkerMaxDepth":1.5}),
    ] {
        assert!(workers::set_preferences(db, &invalid).is_err());
    }
    assert_eq!(workers::max_depth(db)?, 4);
    assert!(workers::auto_release(db)?);
    let child = workers::start(
        db,
        &json!({"from":c,"chat":c,"title":"委任","body":"確認","spec":"確認","worktree":"current"}),
        &mut Effects::default(),
    )?;
    let id = child.s("chat");
    let worker = db.chat(id)?;
    let key = json!({"worker":id,"id":child["dispatchId"]});
    workers::set_preferences(db, &depth(1))?;
    assert!(workers::child_depth(db, &worker).is_err());
    db.exec("UPDATE dispatches SET depth=4 WHERE worker=?", [id])?;
    workers::set_preferences(db, &depth(4))?;
    assert!(workers::child_depth(db, &worker).is_err());
    workers::set_preferences(db, &depth(6))?;
    assert_eq!(workers::child_depth(db, &worker)?, 5);
    db.exec(
        "UPDATE dispatches SET ended=100,release_at=200,kept=0 WHERE worker=?",
        [id],
    )?;
    assert_eq!(dock::deadline(db, id)?, Some(200));
    workers::set_preferences(db, &json!({"orchestrationWorkerAutoReleaseEnabled":false}))?;
    assert_eq!(dock::deadline(db, id)?, None);
    assert_eq!(dock::auto_close(db, &key)?["autoClose"], V::Null);
    assert!(!dock::expire(db, id, worker.s("token"))?);
    let next = Store::open(&db.root)?;
    assert_eq!(workers::max_depth(&next)?, 6);
    assert!(!workers::auto_release(&next)?);
    workers::set_preferences(
        &next,
        &json!({"orchestrationWorkerAutoReleaseEnabled":true}),
    )?;
    assert_eq!(dock::deadline(db, id)?, Some(200));
    assert_eq!(
        db.call("snapshot", &json!({}))?["workerSettings"]["nestedWorkerMaxDepth"],
        6
    );
    Ok(())
}

#[test]
fn group_status_and_mail_roots() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let members = lab.room()?;
    let (seat, east, west) = (&members[0], &members[1], &members[2]);
    let mut fx = Effects::default();
    let post = rooms::change(
        db,
        "room.post",
        &json!({"room":seat["room"],"members":[seat["bot"]],"body":"検算","nonce":"request-1"}),
        &mut fx,
    )?;
    let root = post.n("message");
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [root])?;
    let origin = db.one("SELECT * FROM messages WHERE id=?", [root])?;
    fx.wake.clear();
    let status = json!({"target":"東","body":"内部の数値","purpose":"status"});
    let receipt = rooms::handoff(db, seat, &origin, &status, &mut fx)?;
    assert!(rooms::handoff(db, seat, &origin, &status, &mut fx)?.yes("duplicate"));
    rooms::finish(db, seat, &origin, "@東 通知しました", &mut fx)?;
    assert_eq!(fx.wake, vec![east.s("id")]);
    let turn = group::posted(db, root)?["turns"][0].clone();
    assert_eq!(turn["mailed"], json!([east["bot"]]));
    assert_eq!(turn["handedOff"], json!([]));
    let line = group::posted(db, receipt.n("message"))?;
    assert_eq!(line["text"], "統括 told 東");
    assert!(line["requester"].yes("told"));
    assert_eq!(line["rootRequestId"], "request-1");
    assert!(line["turns"][0].yes("mailbox"));
    assert!(!line.to_string().contains("内部の数値"));
    let display = group::pages::desktop(db, seat, &V::Null)?;
    let notice = &display[1]["roomLine"];
    assert!(notice["requester"].yes("told"));
    assert_eq!(notice["requester"]["name"], "統括");
    assert_eq!(notice["turns"][0]["botName"], "東");

    let to_west = format!("bot:{}", west.s("bot"));
    let send = json!({"chat":seat["id"],"target":to_west,"to":to_west,"purpose":"status","type":"status","body":"内部の連絡"});
    let sent = mail::change(db, "local.mail", &send, &mut fx)?;
    let line = group::posted(db, sent.n("message"))?;
    assert_eq!(line["text"], "統括 told 西");
    assert_eq!(line["turns"][0]["sessionId"], west["id"]);
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [root])?;
    assert!(mail::change(db, "local.mail", &send, &mut fx).is_err());

    let private = db.chat(lab.a.s("chat"))?;
    let from_home = lab.post(&private, "ホーム内")?;
    let sent = rooms::deliver(
        db,
        &private,
        &from_home,
        &json!({"body":"個別の本文","subject":"題名","purpose":"status"}),
        seat,
        &mut fx,
    )?;
    let line = group::posted(db, sent.n("message"))?;
    assert!(line.yes("fromChat"));
    assert_eq!(
        line["text"],
        "統括 followed up from another of its chats: 題名"
    );
    assert!(line.get("rootRequestId").is_none());
    let item = lab
        .work(
            "item.add",
            json!({"chat":seat["id"],"title":"照合"}),
            &mut fx,
        )?
        .n("item");
    let mid = db.add(
        seat.s("id"),
        "owner",
        "個別の質問への回答",
        true,
        &json!({"item":item,"purpose":"item","change":"commented"}),
    )?;
    let item_line = group::posted(db, mid)?;
    assert!(item_line.yes("fromItems") && item_line.yes("mailFollowUp"));
    assert_eq!(item_line["author"]["id"], seat["bot"]);
    assert!(!item_line.to_string().contains("個別の質問"));
    let msg = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
    rooms::finish(db, seat, &msg, "@東 よろしく", &mut fx)?;
    let child = db.one(
        "SELECT * FROM messages WHERE reply_to=? AND purpose='mention'",
        [mid],
    )?;
    assert_eq!(
        group::posted(db, child.n("id"))?["rootRequestId"],
        item_line["id"]
    );
    assert!(group::context::original(db, east, &child)?.is_none());
    let history = group::context::history(db, west, i64::MAX)?;
    assert!(!json!(history).to_string().contains("個別"));
    Ok(())
}

#[test]
fn group_dispatch_returns_to_its_turn_even_after_stop() -> Result<()> {
    for stopped in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let seats = lab.room()?;
        let seat = &seats[0];
        let mut fx = Effects::default();
        let root = rooms::change(
            db,
            "room.post",
            &json!({"room":seat["room"],"members":[seat["bot"]],"body":"検算","nonce":"check"}),
            &mut fx,
        )?
        .n("message");
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [root])?;
        let child = workers::start(
            db,
            &json!({"from":seat["id"],"chat":seat["id"],"title":"検算","body":"確認","spec":"確認","worktree":"current"}),
            &mut fx,
        )?;
        let worker = db.chat(child.s("chat"))?;
        let msg = db.one("SELECT * FROM messages WHERE id=?", [child.n("message")])?;
        assert_eq!(
            group::posted(db, root)?["turns"][0]["workerDispatchIds"],
            json!([child.n("dispatchId").to_string()])
        );
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [root])?;
        if stopped {
            rooms::change(db, "room.stop", &json!({"room":seat["room"]}), &mut fx)?;
        }
        work::report(db, &worker, &msg, "非公開の計算", false, &mut fx)?;
        let report = db.one(
            "SELECT * FROM messages WHERE role='report' AND chat=?",
            [seat.s("id")],
        )?;
        let line = group::posted(db, report.n("id"))?;
        assert_eq!(line.yes("fromReports"), stopped);
        assert!(line.yes("mailFollowUp"));
        assert_eq!(line["sequence"], 2);
        assert_eq!(line["turns"][0]["sessionId"], seat["id"]);
        assert!(!line.to_string().contains("非公開の計算"));
        if stopped {
            assert!(line.get("rootRequestId").is_none());
            assert_eq!(report["id"], report["root"]);
        } else {
            assert_eq!(line["rootRequestId"], "check");
            assert_eq!(line["rootSequence"], 1);
        }
        let post =
            json!({"room":seat["room"],"members":[seat["bot"]],"body":"次の投稿","nonce":"later"});
        rooms::change(db, "room.post", &post, &mut fx)?;
        let full = format!("{}🐋終", "あ".repeat(3999));
        let agent = db.add(
            seat.s("id"),
            "agent",
            &full,
            false,
            &json!({"reply_to":report["id"],"root":report["root"]}),
        )?;
        rooms::finish(db, seat, &report, &full, &mut fx)?;
        rooms::finish(db, seat, &report, &full, &mut fx)?;
        let screen = db.call("snapshot", &json!({"chat":seat["id"],"roomPage":true}))?;
        let visible = screen["messages"].as_array().unwrap();
        assert_eq!(visible.len(), 4);
        assert!(!json!(visible).to_string().contains("非公開の計算"));
        let end = visible.last().unwrap();
        assert_eq!(end["id"], agent);
        assert!(end.yes("expandable"));
        assert_eq!(end["body"], format!("{}…", "あ".repeat(3999)));
        let journal = group::read(
            db,
            &json!({"room":seat["room"],"operationId":end["turnId"]}),
            true,
        )?;
        assert_eq!(journal["items"][1]["body"]["blocks"][0]["text"], full);
        let page = group::read(
            db,
            &json!({"room":seat["room"],"includeReplies":true}),
            false,
        )?;
        assert_eq!(page["replyCursor"], 1);
        assert!(page["messages"][1].get("mailFollowUp").is_none());
        assert_eq!(
            page["messages"][1]["turns"][0]["reply"],
            format!("{}…", "あ".repeat(3999))
        );
        let read = |range: V| {
            group::read(
                db,
                &json!({"room":seat["room"],"includeReplies":true,"replyRange":range}),
                false,
            )
        };
        let range = json!({"first":1,"last":2,"throughId":1});
        assert_eq!(read(range.clone())?["replies"], json!([]));
        let range = json!({"first":3,"last":3,"throughId":1});
        let reply = read(range)?["replies"][0].clone();
        assert_eq!(reply["order"]["after"], 3);
        assert_eq!(reply["turn"]["reply"], full);
        assert!(reply["turn"].get("handedOff").is_none());
        assert_eq!(
            read(json!({"first":1,"last":2,"throughId":1,"afterId":0}))?["replies"],
            json!([reply])
        );
    }
    Ok(())
}

#[test]
fn group_pages_fit_the_orca_byte_budget() -> Result<()> {
    // The three cases from bot-group-page-budget.test.ts, including the same
    // byte counts and the newest oversize post that must never be skipped.
    for (count, chars, kept) in [(40, 100_000, 3), (2, 400_000, 1), (41, 4, 40)] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let seat = lab.room()?.remove(0);
        for n in 1..=count {
            let size = if count == 2 && n == 1 { 5 } else { chars };
            // The oversize case is a stored legacy post. A new send accepts
            // at most 100,000 UTF-16 units even when the page can hold more.
            db.exec(
                "INSERT INTO messages(chat,role,body,created,delivery,sequence)
                    VALUES(?,'owner',?,?,'saved',?)",
                params![seat["id"], "字".repeat(size), now(), n],
            )?;
        }
        let mut seen = vec![];
        let mut p = json!({"room":seat["room"]});
        loop {
            let page = group::read(db, &p, false)?;
            let rows = page["messages"].as_array().unwrap();
            if seen.is_empty() {
                assert_eq!(rows.len(), kept);
            }
            if rows.len() > 1 {
                assert!(serde_json::to_vec(rows)?.len() <= 1024 * 1024);
            }
            seen.extend(rows.iter().rev().map(|m| m.n("sequence")));
            if !page.yes("hasEarlier") {
                break;
            }
            assert!(!rows.is_empty());
            p["before"] = page["next"].clone();
        }
        assert_eq!(seen, (1..=count).rev().collect::<Vec<_>>());
        let screen = db.call("snapshot", &json!({"chat":seat["id"],"roomPage":true}))?;
        assert_eq!(screen["messages"].as_array().unwrap().len(), kept);
        assert!(screen["messages"][0]["olderThan"].is_number());
        let previous = db.call(
            "snapshot",
            &json!({"chat":seat["id"],"roomPage":true,"before":screen["messages"][0]["olderThan"]}),
        )?;
        assert!(!previous["messages"].as_array().unwrap().is_empty());
        assert!(
            previous["messages"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()
                .n("id")
                < screen["messages"][0].n("id")
        );
    }
    Ok(())
}
