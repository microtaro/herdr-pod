use super::*;
mod chat_list;
mod compose;
mod group_edit;
mod group_homes;
mod group_threads;
mod group_turns;
mod room;
mod item_cases;
mod look_cases;
mod skill_links;
mod mail_cases;
mod notes;
mod profile;
mod project_cases;
mod proposals;
mod queue;
mod restart;
mod schedule_cases;
mod tool_cases;
mod turn_context;
mod worker_control;

#[test]
fn portrait_files_leave_mod_drafts_intact() -> Result<()> {
    let lab = Lab::new()?;
    let home = lab.db.root.join("app");
    let folder = home.join("mods/bots");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("mod.json"), "{}")?;
    let data = fs::read(assets(false).join("faces/A1.webp"))?;
    let input = json!({"home":home});
    let name = files::store_portrait(&input, &data)?;
    let old = name.strip_prefix('.').context("watched asset")?;
    let dir = files::portraits(&input)?;
    fs::write(dir.join(old), &data)?;
    for key in [&name[..], old] {
        assert!(files::valid_portrait(key));
        assert_eq!(files::verify(&dir.join(key))?, data);
        let b = lab
            .db
            .call("bot.save", &json!({"name":key,"portrait":key}))?;
        assert_eq!(lab.db.call("profile", &b)?["portrait"], key);
        lab.db
            .call("folder.save", &json!({"name":key,"icon":key}))?;
        assert!(
            lab.db.call("snapshot", &json!({}))?["folderStyles"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["name"] == key && f["icon"] == key)
        );
    }
    assert_eq!(files::store_portrait(&input, &data)?, name);
    assert!(!files::valid_portrait(&format!(".{name}")));
    assert!(!files::valid_portrait(&format!("../{old}")));
    fs::write(
        dir.join(&name),
        fs::read(assets(false).join("faces/B1.webp"))?,
    )?;
    assert!(files::verify(&dir.join(&name)).is_err());
    assert!(files::store_portrait(&input, &data).is_err());
    Ok(())
}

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
    let status = json!({"target":"東","body":"進捗","purpose":"status"});
    assert!(rooms::handoff(db, &a, &msg, &status, &mut fx).is_err());
    let job = lab
        .work(
            "item.add",
            json!({"chat":a["id"],"title":"次の作業"}),
            &mut fx,
        )?
        .n("item");
    let receipt = rooms::handoff(db, &a, &msg, &status, &mut fx)?;
    assert_eq!(receipt["recorded"]["item"], job);
    assert_eq!(receipt["recipients"], 0);
    assert!(!db.has(
        "SELECT 1 FROM messages WHERE chat=? AND body='進捗'",
        params![b["id"]]
    )?);
    assert!(db.has(
        "SELECT 1 FROM events WHERE item=? AND kind='comment' AND body LIKE '%進捗'",
        [job]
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
    for snooze in [0, 60_000] {
        let mut fx = Effects::default();
        let id = lab.work(
            "item.add",
            json!({"chat":lab.a["chat"],"title":format!("待機 {snooze}")}),
            &mut fx,
        )?.n("item");
        lab.work(
            "item.set",
            json!({"item":id,"state":"waiting","reason":"回答待ち"}),
            &mut fx,
        )?;
        let started = db.one(
            "SELECT created FROM events WHERE item=? AND kind='state' ORDER BY id DESC LIMIT 1",
            [id],
        )?.n("created");
        let due = started + 3 * 86_400_000;
        let ready = due + snooze;
        if snooze > 0 {
            db.exec("UPDATE items SET snoozed=? WHERE id=?", params![ready, id])?;
        }
        schedule::tick(db, &mut fx)?;
        assert!(fx.wake.is_empty());
        let check = |ms: i64, expected: bool, count: i64| -> Result<()> {
            let mut fx = Effects::default();
            db.tx(true, || schedule::waiting_items(db, ms, &mut fx))?;
            if expected {
                assert_eq!(fx.wake, vec![lab.a.s("chat")]);
            } else {
                assert!(fx.wake.is_empty());
            }
            let row = db.one(
                "SELECT (SELECT count(*) FROM events WHERE item=?1 AND kind='comment' AND actor='waiting-check-back') AS notes,
                 (SELECT count(*) FROM messages WHERE item=?1 AND purpose='checkback') AS reminders, checked FROM items WHERE id=?1",
                [id],
            )?;
            assert_eq!(row.n("notes"), count);
            assert_eq!(row.n("reminders"), count);
            assert_eq!(row.n("checked"), if count == 0 { 0 } else { ready });
            Ok(())
        };
        check(due - 1, false, 0)?;
        if snooze > 0 {
            check(due, false, 0)?;
            check(ready - 1, false, 0)?;
        }
        check(ready, true, 1)?;
        check(ready, false, 1)?;
        check(ready + 1, false, 1)?;
        check(ready + 86_400_000, false, 1)?;
    }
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
    assert_eq!(db.call("profile", &b)?["skills"], json!([]));
    assert_eq!(db.call("skills", &b)?["skills"][0]["linked"], true);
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
    assert_eq!(line["serves"], json!({"id":"request-1","text":"検算"}));
    assert!(line["turns"][0].yes("mailbox"));
    assert!(!line.to_string().contains("内部の数値"));
    let (display, _) = group::pages::desktop(db, seat, &V::Null)?;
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
    assert!(line.yes("mailFollowUp"));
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
        assert_eq!(
            group::posted(db, root)?["turns"][0]["workerDispatchIds"],
            json!([child.n("dispatchId").to_string()])
        );
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [root])?;
        if stopped {
            rooms::change(db, "room.stop", &json!({"room":seat["room"]}), &mut fx)?;
        }
        let d = db.one(
            "SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",
            [child.n("dispatchId")],
        )?;
        let payload = json!({"taskId":d.n("item").to_string(),"dispatchId":d.n("id").to_string(),"outcome":"succeeded"});
        lifecycle::record(
            db,
            &worker,
            &d,
            "worker_done",
            &json!({"payload":payload.to_string(),"body":"非公開の計算","subject":"結果"}),
            &mut fx,
        )?;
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
        assert_eq!(page["messages"][1]["id"], "later");
        assert!(page["messages"][2].get("mailFollowUp").is_none());
        assert_eq!(page["messages"][2]["sequence"], 4);
        assert_eq!(page["messages"][2]["id"], line["id"]);
        assert_eq!(page["messages"][2]["text"], "");
        assert_eq!(visible[1]["body"], "次の投稿");
        assert_eq!(
            page["messages"][2]["serves"]["id"],
            if stopped {
                line["id"].clone()
            } else {
                json!("check")
            }
        );
        assert_eq!(
            page["messages"][2]["turns"][0]["reply"],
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
fn late_post_after_newer() -> Result<()> {
    for outcome in ["success", "quiet", "failure"] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let seats = lab.room()?;
        let seat = &seats[0];
        let mut fx = Effects::default();
        let send = |member: &V, nonce: &str, fx: &mut Effects| -> Result<V> {
            let receipt = rooms::change(
                db,
                "room.post",
                &json!({"room":seat["room"],"nonce":nonce,
                "body":nonce,"members":[member["bot"]]}),
                fx,
            )?;
            db.one("SELECT * FROM messages WHERE id=?", [receipt.n("message")])
        };
        let first = send(seat, "最初", &mut fx)?;
        db.exec(
            "UPDATE messages SET delivery='running' WHERE id=?",
            [first.n("id")],
        )?;
        send(&seats[1], "途中", &mut fx)?;
        match outcome {
            "success" => {
                db.add(
                    seat.s("id"),
                    "agent",
                    "返答",
                    false,
                    &json!({"reply_to":first["id"],"root":first["root"]}),
                )?;
                rooms::finish(db, seat, &first, "返答", &mut fx)?;
            }
            "quiet" => rooms::finish(db, seat, &first, "", &mut fx)?,
            _ => turns::fail_delivery(db, seat, &first, "running", "失敗", &mut fx)?,
        }
        let p = json!({"room":seat["room"]});
        let page = group::read(db, &p, false)?;
        let posts = page["messages"].as_array().unwrap();
        assert_eq!(
            posts.len(),
            if outcome == "quiet" { 2 } else { 3 },
            "{page}"
        );
        assert_eq!(posts[0]["id"], "最初");
        assert_eq!(posts[1]["id"], "途中");
        if outcome == "quiet" {
            continue;
        }
        assert!(posts[0]["turns"][0].yes("openerKeepsTurn"));
        assert!(posts[0]["turns"][0]["reply"].is_null());
        assert_eq!(posts[2]["serves"], json!({"id":"最初","text":"最初"}));
        assert_eq!(posts[2]["id"], format!("reply:{}", first.s("operation")));
        assert!(posts[2].yes("answersPerson"));
        assert!(posts[2]["turns"][0].yes("mailbox"));
        assert_eq!(posts[2]["turns"][0]["operationId"], first["operation"]);
        if outcome == "failure" {
            assert_eq!(posts[2]["turns"][0]["error"], "失敗");
            continue;
        }
        let lines = group::context::history(db, &seats[2], i64::MAX)?;
        assert_eq!(
            lines.iter().map(|l| l.s("text")).collect::<Vec<_>>(),
            ["最初", "途中", "返答"]
        );
        for k in 0..39 {
            send(&seats[1], &format!("確認{k}"), &mut fx)?;
        }
        let snap = |before: V| {
            db.call(
                "snapshot",
                &json!({"roomPage":true,"chat":seat["id"],"before":before}),
            )
        };
        let top = snap(V::Null)?;
        assert_eq!(top["messages"][0]["body"], "返答");
        assert_eq!(top["messages"][0]["sourceQuote"], json!({"id": first["id"], "text":"最初"}));
        let earlier = snap(top["messages"][0]["olderThan"].clone())?;
        assert_eq!(earlier["messages"].as_array().unwrap().len(), 2);
        assert_eq!(earlier["messages"][1]["body"], "途中");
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

#[test]
fn browse_is_relative_to_this_bot_without_links_or_binary_preview() -> Result<()> {
    let lab = Lab::new()?;
    let bot = lab.db.bot(lab.a.s("bot"))?;
    let home = Path::new(bot.s("home"));
    let inspect = |parts: &[&str]| {
        lab.db
            .call("home.browse", &json!({"bot":bot["id"],"parts":parts}))
    };
    assert!(
        inspect(&[])?["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == "memory" && e["directory"] == true)
    );
    fs::write(home.join("memory").join("note.md"), "設計図")?;
    assert_eq!(inspect(&["memory", "note.md"])?["text"], "設計図");
    for parts in [
        &[".."][..],
        &["memory/note.md"],
        &[".claude"],
        &[r"..\private"],
        &["C:"],
        &["bot.json:alt"],
    ] {
        assert!(inspect(parts).is_err());
    }
    fs::write(home.join("binary"), [0, 1, 0])?;
    assert!(inspect(&["binary"]).is_err());
    fs::write(home.join("big"), vec![b'x'; 128 * 1024 + 1])?;
    assert!(inspect(&["big"]).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(lab.db.bot(lab.b.s("bot"))?.s("home"), home.join("linked"))?;
        assert!(inspect(&["linked", "MEMORY.md"]).is_err());
    }
    Ok(())
}

#[test]
fn edit_profile_preserves_hash_checks_and_per_chat_effort() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let old = db.call("profile", &json!({"bot":id,"toolSummary":true}))?;
    let mut save = json!({"bot":id,"name":"統括","role":old["role"],"memory":old["memory"],
      "agent":"codex","model":"demo","effort":"ultra","permission":"read","revision":old["revision"],
      "roleHash":old["roleHash"],"memoryHash":old["memoryHash"],
      "editorUpdates":{"muted":true,"notifications":{"needsPermission":true,"taskComplete":false,"couldNotFinish":true},"itemsStale":7,"tidyUp":{"on":false,"every":"night","at":"03:00"}}});
    save["codeWork"] = json!("self");
    save["questions"] = json!("chat");
    let mut rejected = save.clone();
    rejected["editorUpdates"]["permission"] = json!("bypass");
    assert!(db.call("bot.save", &rejected).is_err());
    rejected = save.clone();
    rejected["editorUpdates"]["notifications"]["taskComplete"] = json!("false");
    assert!(db.call("bot.save", &rejected).is_err());
    rejected = save.clone();
    rejected["memoryHash"] = json!("stale");
    assert!(db.call("bot.save", &rejected).is_err());
    assert!(!db.bot(id)?.yes("muted"));
    db.call("bot.save", &save)?;
    let b = db.call("profile", &json!({"bot":id,"toolSummary":true}))?;
    assert!(b.yes("muted"));
    assert_eq!(b["codeWork"], "self");
    assert_eq!(b["questions"], "chat");
    assert_eq!(b.n("stale_days"), 7);
    assert_eq!(b["maintenance"]["tidyUp"]["setting"]["on"], false);
    let snapshot = db.call("snapshot", &json!({"rail":true}))?;
    for chat in snapshot["chats"].as_array().unwrap() {
        let newest = db.rows(
            "SELECT created FROM messages WHERE id=? AND chat=?",
            params![chat["latest"], chat["id"]],
        )?;
        assert_eq!(
            chat["latest_at"],
            newest.first().unwrap_or(&V::Null)["created"]
        );
    }
    let row = snapshot["bots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    assert_eq!(
        serde_json::from_str::<V>(row.s("notification_prefs"))?,
        save["editorUpdates"]["notifications"]
    );
    save["editorUpdates"]["muted"] = json!(false);
    assert!(db.call("bot.save", &save).is_err());
    assert!(db.bot(id)?.yes("muted"));
    let chat = db.chat(lab.a.s("chat"))?;
    assert_eq!(provider::settings(&chat, &b, &V::Null)["effort"], "ultra");
    for other in [
        json!({"agent":"codex","model":"other"}),
        json!({"agent":"claude","model":"demo"}),
    ] {
        assert_eq!(provider::settings(&other, &b, &V::Null)["effort"], "");
    }
    let added = db.call(
        "chat.new",
        &json!({"bot":id,"title":"Draft","agent":"codex","model":"demo","effort":"low"}),
    )?;
    let c = db.chat(added.s("chat"))?;
    assert_eq!(provider::settings(&c, &b, &V::Null)["effort"], "low");
    Ok(())
}

#[test]
fn schedule_editor_keeps_target_and_rearms_on_time_change() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let saved = call_owner(
        db,
        "automation.create",
        json!({
            "chat":lab.a["chat"],"title":"起床","prompt":"点検","days":"weekdays","at":"09:00",
            "timezone":"UTC","enabled":false,"missedRunGraceMinutes":720,
            "bot":{"botId":lab.a["bot"],"runsIn":"new","resultsTo":"owner"}
        }),
    )?;
    let get = || db.one("SELECT * FROM schedules WHERE id=?", [saved.n("job")]);
    let old = get()?;
    assert!(!old.yes("enabled"));
    assert_eq!(old.n("grace"), 720);
    let edit = |row: &V, patch: V| {
        call_owner(
            db,
            "automation.update",
            json!({
                "id":row["id"],"expectedVersion":row["version"],"updates":patch
            }),
        )
    };
    edit(
        &old,
        json!({"title":"朝の点検","enabled":true,"at":"10:00"}),
    )?;
    let active = get()?;
    assert_eq!(active["chat"], old["chat"]);
    assert_eq!(active.n("next_run") % 86400000, 36000000);
    assert!(edit(&old, json!({"title":"古い下書き"})).is_err());
    edit(&active, json!({"at":"14:00","missedRunGraceMinutes":60}))?;
    let later = get()?;
    assert_eq!(later.n("next_run") % 86400000, 50400000);
    assert_eq!(later.n("grace"), 60);
    assert_eq!(later["title"], "朝の点検");
    assert_eq!(
        serde_json::from_str::<V>(later.s("definition"))?["bot"]["runsIn"],
        "new"
    );
    edit(&later, json!({"enabled":false}))?;
    assert!(get()?["next_run"].is_null());
    Ok(())
}

#[test]
fn individual_note_saves_are_immediate_and_reject_stale_tabs() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let b = db.call("bot.save", &json!({"name":"Editor","role":"Keep"}))?;
    let p = db.call("profile", &b)?;
    let mut line = json!({"bot":b["bot"],"file":"MEMORY.md","expected":p["memoryHash"],
        "action":"add","text":"Review only","name":"unrelated","role":"unused"});
    let added = db.call("note.save", &line)?;
    assert_eq!(added["facts"][0]["text"], "Review only");
    assert!(db.call("note.save", &line).is_err());
    let after = db.call("profile", &b)?;
    assert_eq!(after["name"], "Editor");
    assert_eq!(after["role"], p["role"]);
    assert_eq!(after["memory"], added["body"]);
    assert_eq!(after["memoryHash"], added["hash"]);
    assert_eq!(after["revision"], p["revision"]);
    line["expected"] = added["hash"].clone();
    line["action"] = json!("edit");
    line["fact"] = added["facts"][0]["text"].clone();
    line["line"] = added["facts"][0]["line"].clone();
    line["text"] = json!("Revised");
    let edited = db.call("note.save", &line)?;
    assert_eq!(edited["facts"][0]["text"], "Revised");
    let log = memorylog::history(db, b.s("bot"))?;
    let id = log["rows"][0].s("id").parse::<i64>()?;
    let undo=db.call("note.save",&json!({"bot":b["bot"],"file":"MEMORY.md","action":"undo","id":id,"expected":edited["hash"]}))?;
    assert_eq!(undo["facts"][0]["text"], "Review only");
    let mut raw = json!({"bot":b["bot"],"file":"SOUL.md","expected":p["roleHash"],"action":"replace","body":"Changed"});
    assert_eq!(db.call("note.save", &raw)?["body"], "Changed");
    assert!(db.call("note.save", &raw).is_err());
    raw["file"] = json!("../SOUL.md");
    assert!(db.call("note.save", &raw).is_err());
    assert_eq!(db.call("profile", &b)?["memory"], undo["body"]);
    Ok(())
}

#[test]
fn settings_drafts_keep_dates_sources_and_templates() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let original = "# Facts\r\n- 2026-12-01 alpha · from: room\r\n";
    let draft = db.call(
        "memory.draft",
        &json!({"action":"add","body":original,"text":"beta"}),
    )?;
    assert!(
        draft
            .s("body")
            .ends_with("- 2026-12-01 alpha · from: room\r\n")
    );
    assert_eq!(draft["facts"][0]["text"], "beta");
    assert!(
        db.call(
            "memory.draft",
            &json!({"action":"add","body":draft["body"],"text":"beta"})
        )
        .is_err()
    );
    let change = db.call(
        "memory.draft",
        &json!({"action":"edit","body":draft["body"],"line":2,"fact":"alpha","text":"gamma"}),
    )?;
    assert!(change.s("body").contains("2026-12-01 gamma · from: room"));
    let gone = db.call(
        "memory.draft",
        &json!({"action":"forget","body":change["body"],"fact":"gamma"}),
    )?;
    assert_eq!(gone["facts"].as_array().unwrap().len(), 1);
    let template = db.call("template.parts", &json!({"id":"support"}))?;
    assert_eq!(template["skills"], json!(["issue-triage"]));
    assert_eq!(template["jobs"][0]["days"], "cron");
    assert!(
        db.call("template.parts", &json!({"id":"../template"}))
            .is_err()
    );
    Ok(())
}

fn compose_expected(db: &Store, id: &str) -> Result<V> {
    let c = db.chat(id)?;
    let b = db.bot(c.s("bot"))?;
    Ok(
        json!({"bot":b["id"],"revision":b["revision"],"agent":c["agent"],"model":c["model"],
        "effort":c["agent_effort"],"permission":c["permission_choice"]}),
    )
}

#[test]
fn codex_speed_is_opt_in_and_scoped_to_the_selected_model_and_thread() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let home = lab.a.s("chat");
    let bot = lab.a.s("bot");
    let read = |id: &str, purpose: &str| -> Result<V> {
        Ok(provider::settings(&db.chat(id)?, &db.bot(bot)?, &json!({"purpose":purpose}))["serviceTier"].clone())
    };
    assert!(read(home, "message")?.is_null());
    let update = json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":{"agent":"codex",
        "launch":{"model":"astra","options":{"effort":"high","serviceTier":"priority"}}}});
    db.call("bot.controls", &update)?;
    assert_eq!(read(home, "message")?, "priority");
    assert!(read(home, "tidy")?.is_null());
    let side = db.call(
        "chat.new",
        &json!({"bot":bot,"agent":"codex","title":"Side"}),
    )?;
    let id = side.s("chat");
    assert!(read(id, "message")?.is_null());
    let mut setup = json!({"chat":id,"expected":compose_expected(db,id)?,"agent":"codex","model":"astra","effort":"low","serviceTier":"other"});
    assert!(db.call("chat.configure", &setup).is_err());
    setup["serviceTier"] = json!("priority");
    let mut result = db.call("chat.configure", &setup)?;
    assert_eq!(read(id, "message")?, "priority");
    result.as_object_mut().unwrap().remove("chat");
    setup["expected"] = result;
    setup["serviceTier"] = json!("default");
    db.call("chat.configure", &setup)?;
    assert!(db.call("chat.configure", &setup).is_err());
    assert_eq!(read(id, "message")?, "default");
    assert_eq!(read(home, "message")?, "priority");
    db.call("chat.configure",&json!({"chat":home,"expected":compose_expected(db,home)?,"agent":"codex","model":"other","effort":"low"}))?;
    assert!(read(home, "message")?.is_null());
    Ok(())
}

#[test]
fn home_picks_sync_group_seats_but_only_profile_edits_reach_side_chats() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let home = lab.a.s("chat");
    let apply = |model: &str, effort: &str| {
        db.call(
            "bot.controls",
            &json!({"bot":bot,"revision":db.bot(bot)?["revision"],
        "updates":{"agent":"codex","launch":{"model":model,"options":{"effort":effort}}}}),
        )
    };
    apply("first", "high")?;
    let side = db.call(
        "chat.new",
        &json!({"bot":bot,"agent":"codex","title":"sub"}),
    )?;
    let different = db.call(
        "chat.new",
        &json!({"bot":bot,"agent":"claude","title":"separate","model":"opus"}),
    )?;
    let seats = lab.room()?;
    let seat = seats.iter().find(|s| s["bot"] == bot).unwrap();
    let pick = |chat: &str, model: &str| {
        db.call(
            "chat.configure",
            &json!({"chat":chat,"expected":compose_expected(db,chat)?,
        "agent":"codex","model":model,"effort":"low"}),
        )
    };
    pick(side.s("chat"), "second")?;
    let inherited = db.call(
        "chat.new",
        &json!({"bot":bot,"title":"Inherited","inheritLaunch":true}),
    )?;
    let other = seats.iter().find(|s| s["bot"] != bot).unwrap();
    let before = db.chat(other.s("id"))?;
    let settings = |id: &str| -> Result<V> {
        Ok(provider::settings(&db.chat(id)?, &db.bot(bot)?, &V::Null))
    };
    let id = seat.s("id");
    pick(home, "from-composer")?;
    assert_eq!(settings(id)?["model"], "from-composer");
    assert_eq!(settings(id)?["effort"], "low");
    assert!(db.chat(id)?["agent_effort"].is_null());
    let room = seat.s("room");
    db.call(
        "chat.configure",
        &json!({"chat":id,"expected":compose_expected(db,id)?,"room":room,
            "groupRevision":db.one("SELECT revision FROM rooms WHERE id=?", [room])?["revision"],
            "model":"seat-only","effort":"medium","serviceTier":"priority"}),
    )?;
    pick(home, "from-composer")?;
    assert_eq!(settings(id)?["effort"], "medium");
    for effort in ["high", ""] {
        db.call(
            "chat.configure",
            &json!({"chat":home,"expected":compose_expected(db,home)?,"effort":effort}),
        )?;
        let current = settings(id)?;
        assert_eq!(current["model"], "seat-only");
        assert_eq!(current["effort"], effort);
        assert_eq!(current["serviceTier"], "priority");
    }
    pick(home, "new-model")?;
    assert_eq!(settings(id)?["model"], "new-model");
    assert_eq!(settings(id)?["effort"], "low");
    assert!(settings(id)?["serviceTier"].is_null());
    assert_eq!(db.chat(other.s("id"))?["model"], before["model"]);
    assert_eq!(db.chat(other.s("id"))?["agent_effort"], before["agent_effort"]);
    assert_eq!(db.chat(side.s("chat"))?["model"], "second");
    assert_eq!(settings(inherited.s("chat"))?["model"], "first");
    assert_eq!(settings(inherited.s("chat"))?["effort"], "high");
    apply("from-settings", "medium")?;
    let mut member = db.chat(seat.s("id"))?;
    chats::follow_group_member(db, &mut member, &db.bot(bot)?)?;
    assert_eq!(member["model"], "from-settings");
    assert_eq!(db.chat(side.s("chat"))?["model"], "from-settings");
    assert_eq!(db.chat(different.s("chat"))?["model"], "opus");
    apply("from-settings", "high")?;
    assert_eq!(db.chat(side.s("chat"))?["agent_effort"], "high");
    assert!(
        db.call(
            "mods.setEnabled",
            &json!({"feature":"bots","enabled":false,"emptyOnly":true})
        )
        .is_err()
    );
    assert!(db.features()?.bots);
    Ok(())
}

#[test]
fn composer_updates_are_scoped_to_chat_and_keep_bot_safety_limits() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot_id = lab.a.s("bot");
    let home = lab.a.s("chat");
    let other = db.call(
        "chat.new",
        &json!({"bot":bot_id,"agent":"codex","title":"Test"}),
    )?;
    let side = other.s("chat");
    let first = json!({"chat":home,"expected":compose_expected(db,home)?,"agent":"codex","model":"First","effort":"high"});
    db.call("chat.configure", &first)?;
    assert!(db.call("chat.configure", &first).is_err());
    db.call("chat.configure",&json!({"chat":side,"expected":compose_expected(db,side)?,"agent":"codex","model":"Second","effort":"low"}))?;
    db.call(
        "chat.configure",
        &json!({"chat":home,"expected":compose_expected(db,home)?,"permission":"ask"}),
    )?;
    let current = db.bot(bot_id)?;
    assert_eq!(current["model"], "First");
    assert_eq!(current["effort"], "high");
    assert_eq!(current["permission"], "standard");
    let settings = |id| {
        Ok::<_, anyhow::Error>(provider::settings(
            &db.chat(id)?,
            &db.bot(bot_id)?,
            &V::Null,
        ))
    };
    assert_eq!(settings(home)?["permission"], "ask");
    assert_eq!(settings(side)?["permission"], "standard");
    assert_eq!(settings(side)?["model"], "Second");
    assert_eq!(settings(side)?["effort"], "low");
    let silent = provider::settings(&db.chat(home)?, &current, &json!({"purpose":"tidy"}));
    assert_eq!(silent["permission"], "read");
    assert_eq!(silent["tools"], "{}");
    let save = |permission| -> Result<V> {
        let p = db.call("profile", &json!({"bot":bot_id}))?;
        db.call("bot.save",&json!({"bot":bot_id,"name":"統括","role":p["role"],"memory":p["memory"],
            "agent":"codex","model":"First","effort":"high","permission":permission,"revision":p["revision"],
            "roleHash":p["roleHash"],"memoryHash":p["memoryHash"]}))
    };
    save("standard")?;
    assert_eq!(settings(home)?["permission"], "ask");
    save("read")?;
    assert!(db.chat(home)?["permission_choice"].is_null());
    for id in [home, side] {
        assert_eq!(settings(id)?["permission"], "read");
        for choice in ["full-access", "standard", "ask"] {
            assert!(
                db.call(
                    "chat.configure",
                    &json!({"chat":id,"expected":compose_expected(db,id)?,"permission":choice})
                )
                .is_err()
            );
        }
    }
    Ok(())
}

#[test]
fn composer_never_changes_a_pending_turn_or_non_owner_chat() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("chat");
    let update = |key| -> Result<V> {
        db.call(
            "chat.configure",
            &json!({"chat":key,"expected":compose_expected(db,key)?,"permission":"read"}),
        )
    };
    let seat = &lab.room()?[0];
    assert!(update(seat.s("id")).is_err());
    let current = compose_expected(db, id)?;
    assert!(
        db.call(
            "chat.configure",
            &json!({"chat":id,"expected":current,"agent":"codex","model":"--arg","effort":"high"})
        )
        .is_err()
    );
    db.add(id, "owner", "draft", true, &V::Null)?;
    assert!(update(id).is_err());
    assert_eq!(compose_expected(db, id)?, current);
    Ok(())
}

#[test]
fn individual_bot_controls_do_not_save_unrelated_drafts_or_replace_worker_choices() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let mut group = lab.room()?.into_iter().find(|c| c.s("bot") == id).unwrap();
    let original = db.profile(db.bot(id)?)?;
    let apply = |b: &V, changes: V| {
        db.call(
            "bot.controls",
            &json!({"bot":id,"revision":b["revision"],"updates":changes}),
        )
    };
    assert!(apply(&original, json!({"role":"not allowed"})).is_err());
    assert!(apply(&original, json!({"permission":"unknown"})).is_err());
    let before = db.new_chat(
        &original,
        "Separate",
        "worker",
        &json!({"parent":lab.a["chat"],"agent":"codex","model":"private","effort":"low"}),
    )?;
    let mut ack = apply(
        &original,
        json!({"agent":"codex","launch":{"model":"picked","options":{"effort":"high"}}}),
    )?;
    assert!(apply(&original, json!({"paused":true})).is_err());
    ack = apply(&ack, json!({"permission":"ask"}))?;
    ack = apply(
        &ack,
        json!({"notifications":{"taskComplete":false},"muted":true,"itemsStale":7}),
    )?;
    let after = db.profile(db.bot(id)?)?;
    assert_eq!(after["model"], "picked");
    assert_eq!(after["permission"], "ask");
    assert!(after.yes("muted"));
    assert_eq!(after["stale_days"], 7);
    for key in [
        "name",
        "roleHash",
        "memoryHash",
        "tools",
        "project",
        "portrait",
    ] {
        assert_eq!(after[key], original[key]);
    }
    chats::follow_group_member(db, &mut group, &after)?;
    assert_eq!(db.chat(group.s("id"))?["model"], "picked");
    assert_eq!(
        provider::settings(&group, &after, &V::Null)["effort"],
        "high"
    );
    let mut separate = db.chat(&before)?;
    chats::follow_group_member(db, &mut separate, &after)?;
    assert_eq!(separate["model"], "private");
    assert_eq!(db.chat(lab.a.s("chat"))?["model"], "picked");
    ack = apply(&ack, json!({"permission":"read","paused":true}))?;
    assert!(db.bot(id)?.yes("paused"));
    apply(&ack, json!({"paused":false}))?;
    assert_eq!(db.bot(id)?["permission"], "read");
    Ok(())
}

#[test]
fn group_composer_targets_one_member_in_one_room_and_follows_later_bot_changes() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let seat = &seats[0];
    let room = seat.s("room");
    let id = seat.s("id");
    let revision = db.one("SELECT revision FROM rooms WHERE id=?", [room])?["revision"].clone();
    let t = db.call("room.thread", &json!({"room":room,"name":"子"}))?;
    let sibling = db.chat(t.s("chat"))?;
    let other = db.chat(seats[1].s("id"))?;
    let original = db.bot(seat.s("bot"))?;
    let mut req = json!({"chat":id,"expected":compose_expected(db,id)?,"room":room,"groupRevision":revision,
        "agent":seat["agent"],"model":"local","effort":""});
    for (key, bad) in [
        ("room", t["room"].clone()),
        ("groupRevision", json!(-1)),
        ("agent", json!("agy")),
    ] {
        let mut stale = req.clone();
        stale[key] = bad;
        assert!(db.call("chat.configure", &stale).is_err());
    }
    db.call("chat.configure", &req)?;
    req["expected"] = compose_expected(db, id)?;
    req["permission"] = json!("read");
    let mut changed_model = req.clone();
    changed_model["model"] = json!("another");
    assert!(db.call("chat.configure", &changed_model).is_err());
    db.call("chat.configure", &req)?;
    assert!(db.call("chat.configure", &req).is_err());
    let mut current = db.chat(id)?;
    chats::follow_group_member(db, &mut current, &original)?;
    assert_eq!(current["model"], "local");
    assert_eq!(
        provider::settings(&current, &original, &V::Null)["permission"],
        "read"
    );
    assert_eq!(db.chat(sibling.s("id"))?, sibling);
    assert_eq!(db.chat(other.s("id"))?, other);
    assert_eq!(db.bot(seat.s("bot"))?, original);
    db.call("bot.controls",&json!({"bot":seat["bot"],"revision":original["revision"],"updates":{"agent":"codex","launch":{"model":"new-default","options":{"effort":"low"}}}}))?;
    let changed = db.bot(seat.s("bot"))?;
    current = db.chat(id)?;
    chats::follow_group_member(db, &mut current, &changed)?;
    assert_eq!(current["model"], "new-default");
    assert_eq!(
        provider::settings(&current, &changed, &V::Null)["effort"],
        "low"
    );
    Ok(())
}

#[test]
fn folder_between_root_rows_has_a_stable_slot_and_validates_its_target() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    db.call("folder.save", &json!({"name":"Office"}))?;
    let moved = json!([{"kind":"folder","id":"Office"}]);
    let to = format!("bot:{}", lab.b.s("bot"));
    db.call(
        "sidebar.apply",
        &json!({"action":"order","entries":moved,"rootBefore":to}),
    )?;
    let saved = db.call("snapshot", &json!({}))?["sidebarLoose"].clone();
    let at = saved
        .as_array()
        .unwrap()
        .iter()
        .position(|k| k == "folder:Office")
        .unwrap();
    assert!(at > 0);
    assert_eq!(saved[at + 1], to);
    assert!(
        db.call(
            "sidebar.apply",
            &json!({"action":"order","entries":moved,"rootBefore":"bot:missing"})
        )
        .is_err()
    );
    assert_eq!(db.call("snapshot", &json!({}))?["sidebarLoose"], saved);
    db.call("folder.save", &json!({"old":"Office","name":"Team"}))?;
    assert_eq!(sidebar::loose(db)?[at], "folder:Team");
    let group = lab.room()?;
    db.call(
        "sidebar.apply",
        &json!({"action":"move","entries":[{"kind":"room","id":group[0]["room"]}],"folder":"Team"}),
    )?;
    assert_eq!(sidebar::loose(db)?[at], "folder:Team");
    db.call("folder.save", &json!({"old":"Team","name":""}))?;
    assert!(sidebar::loose(db)?.is_empty());
    Ok(())
}

#[test]
fn new_folder_moves_whole_group_and_rejects_a_stale_selection_atomically() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let root = seats[0].s("room");
    let thread = db.call("room.thread", &json!({"room":root,"name":"topic"}))?;
    let entries =
        json!([{"kind":"room","id":root,"folder":""},{"kind":"bot","id":lab.a["bot"],"folder":""}]);
    let photo = format!("{}.webp", "a".repeat(64));
    db.call(
        "folder.save",
        &json!({"name":"work","icon":photo,"entries":entries}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM folders WHERE name='work' AND icon=?",
        [photo]
    )?);
    assert!(db.has(
        "SELECT 1 FROM rooms WHERE id=? AND folder='work'",
        [thread.s("room")]
    )?);
    assert!(
        db.call("folder.save", &json!({"name":"stale","entries":entries}))
            .is_err()
    );
    assert!(!db.has("SELECT 1 FROM folders WHERE name='stale'", [])?);
    assert!(
        db.call("folder.save", &json!({"name":"bad","icon":"../photo.png"}))
            .is_err()
    );
    db.call("folder.save", &json!({"old":"work","name":""}))?;
    assert_eq!(db.bot(lab.a.s("bot"))?["folder"], "");
    assert!(db.has("SELECT 1 FROM rooms WHERE main=? AND folder=''", [root])?);
    Ok(())
}

#[test]
fn blank_bot_chat_exposes_only_the_first_description_on_request() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = db.bot(lab.a.s("bot"))?;
    let chat = db.new_chat(&bot, "New", "chat", &json!({}))?;
    let file = Path::new(bot.s("home")).join("SOUL.md");
    atomic(&file, &homes::starter("Before"))?;
    assert!(db.call("snapshot", &json!({"chat":chat,"persona":true}))?["persona"].is_null());
    atomic(
        &file,
        "# Bot\r\n\r\n試験担当。\r\n読みます。\r\n\r\n## 後続\r\n別の指示",
    )?;
    let snapshot = |show| db.call("snapshot", &json!({"chat":chat,"persona":show}));
    assert!(snapshot(false)?["persona"].is_null());
    assert_eq!(snapshot(true)?["persona"]["text"], "試験担当。 読みます。");
    db.add(&chat, "owner", "hello", false, &V::Null)?;
    assert!(snapshot(true)?["persona"].is_null());
    Ok(())
}

#[test]
fn decisions_belong_to_the_visible_post_and_the_original_seat() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let first = seats[0].s("id");
    let second = seats[1].s("id");
    let post = rooms::change(
        db,
        "room.post",
        &json!({"room":seats[0]["room"],"members":[seats[0]["bot"],seats[1]["bot"]],"body":"確認"}),
        &mut Effects::default(),
    )?;
    let visible = post.n("message");
    let copy = db
        .one(
            "SELECT id FROM messages WHERE role='copy' AND reply_to=?",
            [visible],
        )?
        .n("id");
    let command = "item/commandExecution/requestApproval\n{\"command\":\"example-secret\"}";
    let home = lab.a.s("chat");
    let id = db.add(home, "owner", "別の依頼", false, &V::Null)?;
    for (key, chat, message) in [
        ("one", first, visible),
        ("two", second, copy),
        ("other", home, id),
    ] {
        db.exec(
            "INSERT INTO approvals(id,chat,message,description,created,session_option) VALUES(?,?,?,?,?,1)",
            params![key,chat,message,command,now()],
        )?;
    }
    for (approval, chat) in [("one", first), ("other", first)] {
        assert!(
            db.call(
                "approval.answer",
                &json!({
                    "id":approval, "chat":chat, "allow":false, "alternative":"誤送信しない"
                })
            )
            .is_err()
        );
    }
    assert_eq!(
        db.one("SELECT count(*) AS n FROM approvals WHERE state='open'", [])?
            .n("n"),
        3
    );
    db.call("approval.answer", &json!({"id":"one","allow":false}))?;
    db.call(
        "approval.answer",
        &json!({"id":"two","allow":true,"forSession":true}),
    )?;
    db.call("approval.answer", &json!({"id":"other","allow":true}))?;
    let page = db.call("snapshot", &json!({"chat":first,"roomPage":true}))?;
    let seen = page["messages"][0]["decisions"]
        .as_array()
        .context("decisions")?;
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0]["chat"], first);
    assert_eq!(seen[0]["state"], "denied");
    assert_eq!(seen[1]["chat"], second);
    assert!(seen[1].yes("session") && seen[1].yes("command"));
    assert!(!page["messages"].to_string().contains("example-secret"));
    let own = db.call("snapshot", &json!({"chat":home}))?;
    assert_eq!(own["messages"][0]["decisions"].as_array().unwrap().len(), 1);
    assert_eq!(own["messages"][0]["decisions"][0]["state"], "allowed");
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM messages WHERE body='誤送信しない'",
            []
        )?
        .n("n"),
        0
    );
    Ok(())
}

#[test]
fn project_selection_is_an_independent_update_and_clears_prior_grants() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let old = db.bot(id)?;
    let path = db.root.join("demo");
    fs::create_dir_all(&path)?;
    db.exec(
        "UPDATE bots SET preferences=? WHERE id=?",
        params![json!({"projectSecretGrants":["old"]}), id],
    )?;
    let apply = |v: &V, path: V| {
        db.call(
            "bot.controls",
            &json!({"bot":id,"revision":v["revision"],"updates":{"projectId":path}}),
        )
    };
    assert!(apply(&old, json!(path.join("missing"))).is_err());
    let linked = apply(&old, json!(path))?;
    assert_eq!(linked["project"], json!(path.resolved()?));
    assert!(!linked.yes("delegate"));
    let updated = db.bot(id)?;
    assert_eq!(updated["name"], old["name"]);
    assert_eq!(
        serde_json::from_str::<V>(updated.s("preferences"))?["projectSecretGrants"],
        json!([])
    );
    assert!(apply(&old, V::Null).is_err());
    let detached = apply(&linked, V::Null)?;
    assert_eq!(detached["project"], "");
    Ok(())
}

mod peer_hosts;
mod launch_settings;

#[test]
fn home_and_side_and_group_model_picks_across_agents() -> Result<()> {
    for (agent, home_model, home_effort, local_model, local_effort) in [
        ("codex", "gpt-6.3-astra", "medium", "gpt-6.2-astra", "low"),
        ("claude", "opus", "high", "sonnet", "medium"),
        ("agy", "gemini-4-neon-high", "", "gemini-4-neon-low", ""),
    ] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let bot = lab.a.s("bot");
        let home = lab.a.s("chat");
        let pick = |id: &str, model: &str, effort: &str| -> Result<()> {
            let mut request = json!({"chat":id,"expected":compose_expected(db,id)?,"agent":agent,"model":model,"effort":effort});
            let chat = db.chat(id)?;
            if let Some(room) = chat["room"].as_str() {
                request["room"] = json!(room);
                request["groupRevision"] =
                    db.one("SELECT revision FROM rooms WHERE id=?", [room])?["revision"].clone();
            }
            db.call("chat.configure", &request)?;
            let cfg = provider::settings(&db.chat(id)?, &db.bot(bot)?, &V::Null);
            assert_eq!(cfg["agent"], agent);
            assert_eq!(cfg["model"], model);
            assert_eq!(cfg["effort"], effort);
            Ok(())
        };
        pick(home, home_model, home_effort)?;
        let side = db.call("chat.new", &json!({"bot":bot,"agent":agent,"title":"Side"}))?;
        let seats = lab.room()?;
        let seat = seats.iter().find(|s| s["bot"] == bot).unwrap();
        pick(side.s("chat"), local_model, local_effort)?;
        pick(seat.s("id"), local_model, local_effort)?;
        assert_eq!(db.bot(bot)?["model"], home_model);
        assert_eq!(db.bot(bot)?["effort"], home_effort);
        assert_eq!(db.chat(home)?["model"], home_model);
        assert_eq!(db.chat(side.s("chat"))?["model"], local_model);
    }
    Ok(())
}

#[test]
fn sidebar_batch_pause_stops_only_selected_bots_and_resumes_waiting_messages() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut current = Vec::new();
    let mut waiting = Vec::new();
    for bot in [&lab.a, &lab.b, &lab.c] {
        let chat = db.chat(bot.s("chat"))?;
        let message = lab.post(&chat, "current")?;
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [message.n("id")])?;
        current.push(message.n("id"));
        waiting.push(lab.post(&chat, "next")?.n("id"));
    }
    let apply = |action: &str| -> Result<Effects> {
        let mut fx = Effects::default();
        let request = json!({"action":action, "entries":[
            {"kind":"bot","id":lab.a["bot"]},{"kind":"bot","id":lab.b["bot"]}]});
        db.tx(true, || sidebar::apply(db, &request, &mut fx))?;
        Ok(fx)
    };
    let state = |id| db.one("SELECT delivery,manual_stop FROM messages WHERE id=?", [id]);
    apply("pause")?;
    for id in &current[..2] {
        let row = state(*id)?;
        assert_eq!(row["delivery"], "failed");
        assert!(row.yes("manual_stop"));
    }
    assert_eq!(state(current[2])?["delivery"], "running");
    for id in waiting {
        assert_eq!(state(id)?["delivery"], "queued");
    }
    let mut wake = apply("resume")?.wake;
    wake.sort();
    let mut expected = vec![lab.a.s("chat"), lab.b.s("chat")];
    expected.sort();
    assert_eq!(wake, expected);
    Ok(())
}

#[test]
fn sidebar_ranks_keep_explicit_zero_and_reject_a_stale_position() -> Result<()> {
    let lab = Lab::new()?;
    let id = lab.a.s("bot");
    let payload = |rank, expected| json!({
        "action":"rank", "entries":[{"kind":"bot","id":id,"rank":rank,"expected":expected}],
    });
    let mut wrong = payload(0, V::Null);
    wrong["expectedEnvironment"] = json!("other");
    assert!(lab.db.call("sidebar.apply", &wrong).is_err());
    wrong["expectedEnvironment"] = V::Null;
    wrong["expectedRoot"] = json!("/different");
    assert!(lab.db.call("sidebar.apply", &wrong).is_err());
    lab.db.call("sidebar.apply", &payload(0, V::Null))?;
    assert_eq!(lab.db.call("sidebar.apply", &payload(0, V::Null))?["affected"], 0);
    assert!(lab.db.call("sidebar.apply", &payload(1, V::Null)).is_err());
    let db = Store::open(&lab.db.root)?;
    let bot = |snapshot: &V| -> V {
        snapshot["bots"].as_array().unwrap().iter()
            .find(|row| row["id"] == id).unwrap().clone()
    };
    let snapshot = db.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(bot(&snapshot)["position"], 0);
    assert_eq!(bot(&snapshot)["sidebarRank"], 0);
    db.call("sidebar.apply", &payload(1, json!(0)))?;
    assert_eq!(bot(&db.call("snapshot", &json!({"rail":true}))?)["sidebarRank"], 1);
    Ok(())
}

#[test]
fn sidebar_folder_membership_keeps_ranks_and_rolls_back_a_stale_target() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    db.call("folder.save", &json!({"name":"Test"}))?;
    let payload = |bot: &V, relative: V| json!({
        "action":"move", "layoutOnly":true, "folder":"Test",
        "entries":[{"kind":"bot","id":bot["bot"],"folder":""}],
        "relative":relative,
    });
    db.call("sidebar.apply", &payload(&lab.a, V::Null))?;
    let stale = payload(&lab.b, json!({"kind":"bot","id":"missing"}));
    assert!(db.call("sidebar.apply", &stale).is_err());
    assert_eq!(db.bot(lab.b.s("bot"))?["folder"], "");
    db.call("sidebar.apply", &payload(&lab.b, json!({"kind":"bot","id":lab.a["bot"]})))?;
    let snapshot = db.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(snapshot["sidebarMembers"]["Test"], json!([
        format!("bot:{}", lab.b.s("bot")), format!("bot:{}", lab.a.s("bot")),
    ]));
    assert!(snapshot["bots"].as_array().unwrap().iter().all(|bot|
        bot["position"] == 0 && bot["sidebarRank"].is_null()
    ));
    Ok(())
}

#[test]
fn sidebar_message_search_checks_the_exact_post_before_navigation() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let other = lab.b.s("chat");
    let group = lab.room()?.remove(0);
    for chat in [lab.a.s("chat"), group.s("id")] {
        db.exec(
            "INSERT INTO messages(chat,role,body,created,delivery) VALUES(?,'owner','older post',400,'saved')",
            [chat],
        )?;
        db.exec(
            "INSERT INTO messages(chat,role,body,created,delivery) VALUES(?,'owner','exact post',500,'queued')",
            [chat],
        )?;
        let id = db.one("SELECT max(id) AS id FROM messages WHERE chat=?", [chat])?.n("id");
        let check = |chat: &str, created: i64| {
            db.call("snapshot", &json!({
                "chat":chat,"rail":true,"expectedRoot":db.root,"searchHit":{"id":id,"created":created}
            }))
        };
        assert_eq!(check(chat, 500)?["verifiedSearchHit"], id);
        assert!(check(other, 500).is_err());
        assert!(check(chat, 400).is_err());
        db.exec("DELETE FROM messages WHERE id=?", [id])?;
        assert!(check(chat, 500).is_err());
        assert!(db.has("SELECT 1 FROM messages WHERE chat=? AND created=400", [chat])?);
    }
    Ok(())
}

#[test]
fn scoped_window_seen_rejects_a_replaced_root() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("chat");
    let seen = db.chat(id)?.n("seen");
    let rejected = json!({"chat":id,"seen":seen+1,"expectedRoot":db.root.join("different")});
    assert!(db.call("chat.seen", &rejected).is_err());
    assert_eq!(db.chat(id)?.n("seen"), seen);
    let accepted = json!({"chat":id,"seen":seen+1,"expectedRoot":db.root});
    db.call("chat.seen", &accepted)?;
    assert_eq!(db.chat(id)?.n("seen"), seen+1);
    Ok(())
}

#[test]
fn sidebar_snapshot_distinguishes_live_idle_and_undated_workers() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let side = db.call("chat.new", &json!({"bot":lab.a["bot"],"title":"Side"}))?;
    let parent = side.s("chat");
    let worker = lab.b.s("chat");
    let check = |active, pending, ended| -> Result<()> {
        for rail in [true, false] {
            let snapshot = db.call("snapshot", &json!({"rail":rail}))?;
            let chat = snapshot["chats"]
                .as_array()
                .unwrap()
                .iter()
                .find(|chat| chat["id"] == parent)
                .unwrap();
            assert_eq!(chat["sidebarWorkerLive"], active);
            assert_eq!(chat["sidebarWorkerPending"], pending);
            assert_eq!(chat["sidebarWorkerEnded"], ended);
            if rail {
                assert_eq!(snapshot["dispatches"], json!([]));
            }
        }
        Ok(())
    };
    check(0, 0, -1)?;
    let item = lab.work(
        "item.add",
        json!({"chat":parent,"title":"Test"}),
        &mut Effects::default(),
    )?.n("item");
    db.exec(
        "INSERT INTO dispatches(id,item,parent,worker,state,created) VALUES(1,?,?,?,'running',1)",
        params![item, parent, worker],
    )?;
    check(1, 1, -1)?;
    let message = db.add(worker, "owner", "Test", false, &V::Null)?;
    db.exec(
        "INSERT INTO worker_rest(dispatch,message) VALUES(1,?)",
        [message],
    )?;
    check(0, 1, -1)?;
    db.exec("UPDATE dispatches SET state='done' WHERE id=1", [])?;
    check(0, 0, 0)?;
    db.exec("UPDATE dispatches SET ended=123 WHERE id=1", [])?;
    check(0, 0, 123)?;
    Ok(())
}

#[test]
fn sidebar_explicit_order_apis_share_ranks_with_legacy_rows_and_reopen() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let seats = lab.room()?;
    let room = seats[0].s("room");
    db.exec("UPDATE bots SET position=4 WHERE id=?", [bot])?;
    let lookup = |db: &Store, id: &str| -> Result<V> { catalog::record(db, &json!(id)) };
    let owner_call = |method, args| db.call(method, &arguments::owner(db, method, args)?);
    let assert_room = |db: &Store, expected| -> Result<()> {
        let read = |op, args| db.call(op, &arguments::owner(db, op, args)?);
        let one = read("bots.groups.read", json!({"groupId":room}))?;
        assert_eq!(one["room"]["position"], expected);
        assert_eq!(one["group"]["position"], expected);
        let all = read("bots.groups.list", json!({}))?;
        for key in ["rooms", "groups"] {
            let row = all[key].as_array().unwrap().iter().find(|row| row["id"] == room).unwrap();
            assert_eq!(row["position"], expected);
        }
        Ok(())
    };
    assert_eq!(lookup(db, bot)?["sidebarOrder"], 4);
    db.call("sidebar.apply", &json!({
        "action":"rank","entries":[{"kind":"bot","id":bot,"rank":0,"expected":4}]
    }))?;
    assert_eq!(lookup(db, bot)?["sidebarOrder"], 0);
    for rank in [8, 0] {
        owner_call("bots.update", json!({"botId":bot,"updates":{"sidebarOrder":rank}}))?;
        assert_eq!(lookup(db, bot)?["sidebarOrder"], rank);
    }
    owner_call("bots.update", json!({"botId":bot,"updates":{"muted":true}}))?;
    assert_eq!(lookup(db, bot)?["sidebarOrder"], 0);
    assert_eq!(db.bot(bot)?["position"], 4);

    db.call("sidebar.apply", &json!({
        "action":"rank","entries":[{"kind":"room","id":room,"rank":0,"expected":null}]
    }))?;
    assert_room(db, 0)?;
    owner_call("bots.groups.reorder", json!({"kind":"room","ids":[room]}))?;
    assert_room(db, 1)?;
    for rank in [0, 8] {
        owner_call("bots.groups.reorder", json!({"groupId":room,"sidebarOrder":rank}))?;
        assert_room(db, rank)?;
    }
    db.call("order", &json!({"kind":"bot","ids":[lab.b["bot"],lab.a["bot"]]}))?;
    assert_eq!(lookup(db, bot)?["sidebarOrder"], 2);
    assert!(db.call("order", &json!({
        "kind":"bot","ids":[lab.b["bot"],lab.a["bot"]],
        "expectedRanks":{(lab.b.s("bot")):1,(lab.a.s("bot")):0}
    })).is_err());
    let reopened = Store::open(&db.root)?;
    assert_eq!(lookup(&reopened, bot)?["sidebarOrder"], 2);
    assert_room(&reopened, 8)?;
    assert_eq!(reopened.one("SELECT position FROM rooms WHERE id=?", [room])?["position"], 0);
    let snapshot = reopened.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(snapshot["rooms"][0]["sidebarRank"], 8);
    Ok(())
}

#[test]
fn sidebar_positional_folder_and_root_moves_follow_effective_order_and_survive_reopen() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = lab.a.s("bot");
    let b = lab.b.s("bot");
    db.exec("UPDATE bots SET created=10 WHERE id=?", [a])?;
    db.exec("UPDATE bots SET created=20 WHERE id=?", [b])?;
    db.exec("UPDATE bots SET archived=1 WHERE id=?", [lab.c.s("bot")])?;
    db.call("folder.save", &json!({"name":"F"}))?;
    let a_key = format!("bot:{a}");
    let b_key = format!("bot:{b}");
    db.call("sidebar.apply", &json!({
        "action":"order","layoutOnly":true,"entries":[{"kind":"folder","id":"F"}],
        "rootBefore":a_key
    }))?;
    assert_eq!(sidebar::loose(db)?, [b_key.clone(), "folder:F".into(), a_key.clone()]);
    db.call("sidebar.apply", &json!({
        "action":"move","layoutOnly":true,"entries":[{"kind":"bot","id":a,"folder":""}],"folder":"F"
    }))?;
    let unfile = json!({
        "action":"move","layoutOnly":true,"entries":[{"kind":"bot","id":a,"folder":"F"}],
        "folder":"","rootBefore":b_key,"visibleRoot":["folder:F",b_key],
    });
    db.call("sidebar.apply", &unfile)?;
    let reopened = Store::open(&db.root)?;
    assert_eq!(sidebar::loose(&reopened)?, [a_key, b_key]);
    assert_eq!(reopened.bot(a)?["folder"], "");
    let scope = reopened.call("snapshot", &json!({"rail":true}))?;
    let other = Lab::new()?;
    assert!(other.db.call("sidebar.apply", &json!({
        "action":"order","layoutOnly":true,"entries":[{"kind":"folder","id":"F"}],
        "rootBefore":"","expectedEnvironment":scope["environmentId"]
    })).is_err());
    assert!(sidebar::loose(&other.db)?.is_empty());
    Ok(())
}

#[test]
fn sidebar_root_ranks_adopt_new_rows_and_release_slots_with_last_folder() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = lab.a.s("bot");
    let b = lab.b.s("bot");
    let c = lab.c.s("bot");
    db.exec("UPDATE bots SET archived=1 WHERE id=?", [c])?;
    db.call("folder.save", &json!({"name":"F"}))?;
    db.call("sidebar.apply", &json!({
        "action":"move","layoutOnly":true,"folder":"F","entries":[{"kind":"bot","id":a,"folder":""}]
    }))?;
    db.call("sidebar.apply", &json!({
        "action":"move","layoutOnly":true,"entries":[{"kind":"bot","id":a,"folder":"F"}],
        "rootRelative":{"kind":"bot","id":b,"after":false}
    }))?;
    assert_eq!(sidebar::loose(db)?, [format!("bot:{a}"), format!("bot:{b}")]);
    db.exec("UPDATE bots SET archived=0 WHERE id=?", [c])?;
    let rank = |id, rank| db.call("sidebar.apply", &json!({
        "action":"rank","entries":[{"kind":"bot","id":id,"expected":null,"rank":rank}]
    }));
    rank(a, 0)?;
    rank(c, 1)?;
    rank(b, 2)?;
    let snapshot = db.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(snapshot["sidebarLoose"], json!([format!("bot:{a}"), format!("bot:{c}"), format!("bot:{b}")]));
    let seats = lab.room()?;
    let g = seats[0].s("room");
    db.call("sidebar.apply", &json!({
        "action":"rank","entries":[{"kind":"room","id":g,"expected":null,"rank":3}]
    }))?;
    db.call("sidebar.apply", &json!({
        "action":"rank","entries":[{"kind":"room","id":g,"expected":3,"rank":1}]
    }))?;
    db.call("sidebar.apply", &json!({
        "action":"rank","entries":[{"kind":"bot","id":c,"expected":1,"rank":3}]
    }))?;
    assert_eq!(sidebar::loose(db)?, [format!("bot:{a}"), format!("room:{g}"), format!("bot:{b}"), format!("bot:{c}")]);
    db.call("folder.save", &json!({"old":"F","name":"","layoutOnly":true}))?;
    assert!(sidebar::loose(db)?.is_empty());
    assert_eq!(sidebar::current_rank(db, "room", g, 0)?, Some(1));
    assert_eq!(sidebar::current_rank(db, "bot", b, 0)?, Some(2));
    Ok(())
}

#[test]
fn sidebar_positional_anchor_and_old_folder_order_use_current_membership() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = lab.a.s("bot");
    let b = lab.b.s("bot");
    let c = lab.c.s("bot");
    db.call("folder.save", &json!({"name":"F"}))?;
    db.call("folder.save", &json!({"name":"H"}))?;
    db.exec("UPDATE bots SET created=10,folder='F' WHERE id=?", [a])?;
    db.exec("UPDATE bots SET created=20,folder='F' WHERE id=?", [b])?;
    db.call("sidebar.apply", &json!({
        "action":"move","layoutOnly":true,"folder":"F","entries":[{"kind":"bot","id":c,"folder":""}]
    }))?;
    assert_eq!(sidebar::member_orders(db)?["F"], json!([format!("bot:{a}"), format!("bot:{b}"), format!("bot:{c}")]));
    db.call("sidebar.apply", &json!({
        "action":"move","layoutOnly":true,"folder":"H","entries":[{"kind":"bot","id":b,"folder":"F"}]
    }))?;
    let saved = sidebar::loose(db)?;
    assert!(db.call("sidebar.apply", &json!({
        "action":"move","layoutOnly":true,"folder":"","entries":[{"kind":"bot","id":a,"folder":"F"}],
        "rootRelative":{"kind":"bot","id":b,"after":true}
    })).is_err());
    assert_eq!(db.bot(a)?["folder"], "F");
    assert_eq!(sidebar::loose(db)?, saved);
    let stale_folder = json!({
        "action":"order","layoutOnly":true,"entries":[{"kind":"folder","id":"H"}],
        "folderTarget":{"id":"missing","after":true}
    });
    assert!(db.call("sidebar.apply", &stale_folder).is_err());
    assert_eq!(db.call("snapshot", &json!({"rail":true}))?["folders"], json!(["F","H"]));
    db.call("sidebar.apply", &json!({
        "action":"order","layoutOnly":true,"entries":[{"kind":"folder","id":"H"}],
        "folderTarget":{"id":"F","after":false}
    }))?;
    assert_eq!(db.call("snapshot", &json!({"rail":true}))?["folders"], json!(["H","F"]));
    Ok(())
}

#[test]
fn sidebar_snapshot_keeps_remote_worker_state_and_completion() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let side = db.call("chat.new", &json!({"bot":lab.a["bot"],"title":"Remote"}))?;
    let parent = side.s("chat");
    let worker = lab.b.s("chat");
    let item = lab.work(
        "item.add",
        json!({"chat":parent,"title":"Test"}),
        &mut Effects::default(),
    )?.n("item");
    db.exec(
        "INSERT INTO dispatches(id,item,parent,worker,state,created) VALUES(1,?,?,?,'running',1)",
        params![item, parent, worker],
    )?;
    db.exec(
        "INSERT INTO peer_receipts(origin,request,payload,chat,dispatch) VALUES('east','task','{}',?,1)",
        [parent],
    )?;
    db.exec(
        "INSERT INTO peer_questions(request,item,address,member,envelope) VALUES('task',?,'remote:e:a','{}','{}')",
        [item],
    )?;
    let status = || peer::status(db, &json!({"origin":"east","requestId":"task"}));
    let check = |idle, reachable| -> Result<()> {
        let reply = status()?;
        assert_eq!(reply["finished"], false);
        assert_eq!(reply["observation"]["state"], "running");
        assert_eq!(reply["observation"]["idle"], idle);
        db.exec(
            "UPDATE peer_questions SET observation=?,reachable=? WHERE request='task'",
            params![reply["observation"], reachable],
        )?;
        for rail in [true, false] {
            let screen = db.call("snapshot", &json!({"rail":rail}))?;
            assert_eq!(screen["peerWorkers"][0]["item"], item);
            assert_eq!(screen["peerWorkers"][0]["observation"]["idle"], idle);
            assert_eq!(screen["peerWorkers"][0]["reachable"], reachable);
            assert_eq!(screen["sidebarPeerEnds"], json!([]));
        }
        Ok(())
    };

    check(false, 1)?;
    let message = db.add(worker, "owner", "Test", false, &V::Null)?;
    db.exec("INSERT INTO worker_rest(dispatch,message) VALUES(1,?)", [message])?;
    check(true, 1)?;
    db.exec("DELETE FROM worker_rest WHERE dispatch=1", [])?;
    check(false, 1)?;
    check(false, 0)?;
    let at = 3 * 86_400_000;
    db.exec("UPDATE peer_questions SET finished=?,state='done' WHERE request='task'", [at])?;
    db.exec(
        "INSERT INTO peer_questions(request,item,address,member,envelope,finished) VALUES('old',?,'remote:e:a','{}','{}',?)",
        params![item, at - 1000],
    )?;
    for rail in [true, false] {
        let screen = db.call("snapshot", &json!({"rail":rail}))?;
        assert_eq!(screen["peerWorkers"], json!([]));
        assert_eq!(screen["sidebarPeerEnds"], json!([{"chat":parent,"at":at}]));
    }
    Ok(())
}

#[test]
fn sidebar_root_placement_replays_a_move_even_if_host_ranks_already_match() -> Result<()> {
    for kind in ["bot", "room"] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let a = lab.a.s("bot");
        let second = if kind == "room" {
            db.call("room.create", &json!({"name":"B","members":[a,lab.b["bot"]]}))?.s("room").to_owned()
        } else {
            lab.b.s("bot").to_owned()
        };
        db.exec("UPDATE bots SET created=10 WHERE id=?", [a])?;
        db.exec("UPDATE bots SET created=20 WHERE id=?", [lab.b.s("bot")])?;
        db.exec("UPDATE bots SET archived=1 WHERE id=?", [lab.c.s("bot")])?;
        if kind == "room" {
            db.exec("UPDATE bots SET archived=1 WHERE id=?", [lab.b.s("bot")])?;
            db.exec("UPDATE rooms SET created=20 WHERE id=?", [&second])?;
        }
        db.call("folder.save", &json!({"name":"F"}))?;
        db.call("sidebar.apply", &json!({
            "action":"move","layoutOnly":true,"folder":"F","entries":[{"kind":"bot","id":a,"folder":""}]
        }))?;
        db.call("sidebar.apply", &json!({
            "action":"move","layoutOnly":true,"entries":[{"kind":"bot","id":a,"folder":"F"}],
            "rootRelative":{"kind":kind,"id":second,"after":false}
        }))?;
        let a_key = format!("bot:{a}");
        let b_key = format!("{kind}:{second}");
        assert_eq!(db.call("snapshot", &json!({"rail":true}))?["sidebarLoose"], json!([a_key,b_key]));
        assert_eq!(sidebar::current_rank(db, kind, &second, 0)?, None);
        assert_eq!(sidebar::current_rank(db, "bot", a, 0)?, None);
        db.call("sidebar.apply", &json!({
            "action":"move","layoutOnly":true,"entries":[{"kind":kind,"id":second,"folder":""}],
            "rootRelative":{"kind":"bot","id":a,"after":false}
        }))?;
        let reopened = Store::open(&db.root)?;
        let saved = reopened.call("snapshot", &json!({"rail":true}))?;
        assert_eq!(saved["folders"], json!(["F"]));
        assert_eq!(saved["sidebarLoose"], json!([b_key,a_key]));
        assert_eq!(sidebar::current_rank(&reopened, kind, &second, 0)?, None);
    }
    Ok(())
}

#[test]
fn sidebar_folder_heading_position_saves_visible_member_order_only_at_its_origin() -> Result<()> {
    let lab = Lab::new()?;
    let other = Lab::new()?;
    let db = &lab.db;
    let a = lab.a.s("bot");
    let b = lab.b.s("bot");
    let c = lab.c.s("bot");
    db.call("folder.save", &json!({"name":"F"}))?;
    other.db.call("folder.save", &json!({"name":"F"}))?;
    for id in [b, a] {
        db.call("sidebar.apply", &json!({
            "action":"move","layoutOnly":true,"folder":"F","entries":[{"kind":"bot","id":id,"folder":""}]
        }))?;
    }
    let a_key = format!("bot:{a}");
    let b_key = format!("bot:{b}");
    let c_key = format!("bot:{c}");
    assert_eq!(sidebar::member_orders(db)?["F"], json!([b_key,a_key]));
    let origin = db.call("snapshot", &json!({"rail":true}))?;
    let order = json!({
        "action":"order","layoutOnly":true,"entries":[{"kind":"folder","id":"F"}],
        "expectedEnvironment":origin["environmentId"],"expectedRoot":origin["root"],
        "rootRelative":{"kind":"bot","id":c,"after":true},
        "visibleRoot":["folder:F",c_key],
        "visibleFolders":[{"folder":"F","visible":[a_key,b_key]}],
    });
    assert!(other.db.call("sidebar.apply", &order).is_err());
    db.call("sidebar.apply", &order)?;
    let reopened = Store::open(&db.root)?;
    let saved = reopened.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(saved["sidebarLoose"], json!([c_key,"folder:F"]));
    assert_eq!(saved["sidebarMembers"]["F"], json!([a_key,b_key]));
    reopened.call("sidebar.apply", &json!({
        "action":"move","layoutOnly":true,"folder":"F",
        "entries":[{"kind":"bot","id":b,"folder":"F"}],
        "relative":{"kind":"bot","id":a,"after":false},
        "visible":[a_key,b_key],"visibleRoot":["folder:F",c_key],
        "visibleFolders":[{"folder":"F","visible":[a_key,b_key]}],
    }))?;
    let updated = reopened.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(updated["sidebarLoose"], json!([c_key]));
    assert_eq!(updated["sidebarMembers"]["F"], json!([b_key,a_key]));
    assert!(sidebar::loose(&other.db)?.is_empty());
    assert_eq!(sidebar::member_orders(&other.db)?, json!({}));
    Ok(())
}

#[test]
fn sidebar_name_drop_keeps_leading_pinned_folder_position_after_reopen() -> Result<()> {
    let lab = Lab::new()?;
    let other = Lab::new()?;
    let db = &lab.db;
    let a = lab.a.s("bot");
    let b = lab.b.s("bot");
    db.exec("UPDATE bots SET archived=1 WHERE id=?", [lab.c.s("bot")])?;
    db.call("folder.save", &json!({"name":"F"}))?;
    other.db.call("folder.save", &json!({
        "name":"F","layoutOnly":true,"entries":[{"kind":"bot","id":other.a["bot"],"folder":""}]
    }))?;
    let a_key = format!("bot:{a}");
    let b_key = format!("bot:{b}");
    let origin = db.call("snapshot", &json!({"rail":true}))?;
    let foreign = other.db.call("snapshot", &json!({"rail":true}))?;
    let order = json!({
        "action":"move","layoutOnly":true,"entries":[{"kind":"bot","id":b,"folder":""}],
        "expectedEnvironment":origin["environmentId"],"expectedRoot":origin["root"],
        "rootRelative":{"kind":"bot","id":a,"after":false},
        "visibleRoot":["folder:F",a_key,b_key],
        "visibleFolders":[{"folder":"F","visible":[]}],
    });
    assert!(other.db.call("sidebar.apply", &order).is_err());
    db.call("sidebar.apply", &order)?;
    let opened = Store::open(&db.root)?;
    let snapshot = opened.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(snapshot["folders"], json!(["F"]));
    assert_eq!(snapshot["sidebarLoose"], json!([b_key,a_key]));
    assert_eq!(snapshot["sidebarMembers"]["F"], json!([]));
    let after = other.db.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(after["sidebarLoose"], foreign["sidebarLoose"]);
    assert_eq!(after["sidebarMembers"], foreign["sidebarMembers"]);
    assert_eq!(other.db.bot(other.a.s("bot"))?["folder"], "F");
    Ok(())
}

#[test]
fn sidebar_relative_move_and_folder_membership_keep_selected_pin_positions() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = lab.a.s("bot");
    let b = lab.b.s("bot");
    let c = lab.c.s("bot");
    let a_key = format!("bot:{a}");
    let b_key = format!("bot:{b}");
    let c_key = format!("bot:{c}");
    db.call("folder.save", &json!({"name":"F"}))?;
    db.call("sidebar.apply", &json!({
        "action":"move","layoutOnly":true,"entries":[{"kind":"bot","id":a,"folder":""}],
        "rootRelative":{"kind":"bot","id":b,"after":true},
        "visibleRoot":["folder:F",a_key,b_key,c_key],
        "visibleFolders":[{"folder":"F","visible":[]}]
    }))?;
    let reopened = Store::open(&db.root)?;
    let placed = reopened.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(placed["folders"], json!(["F"]));
    assert_eq!(placed["sidebarLoose"], json!([b_key,a_key,c_key]));
    assert_eq!(reopened.bot(c)?["folder"], "");
    reopened.call("sidebar.apply", &json!({
        "action":"move","layoutOnly":true,"folder":"F",
        "entries":[{"kind":"bot","id":c,"folder":""},{"kind":"bot","id":a,"folder":""}]
    }))?;
    let filed = reopened.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(filed["sidebarMembers"]["F"], json!([c_key,a_key]));
    assert_eq!(reopened.bot(a)?["folder"], "F");
    assert_eq!(reopened.bot(c)?["folder"], "F");
    Ok(())
}

#[test]
fn sidebar_relative_moves_cross_the_original_slot_of_a_pinned_folder() -> Result<()> {
    for after in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let a = lab.a.s("bot");
        let b = lab.b.s("bot");
        let a_key = format!("bot:{a}");
        let b_key = format!("bot:{b}");
        db.exec("UPDATE bots SET created=20 WHERE id=?", [a])?;
        db.exec("UPDATE bots SET created=10 WHERE id=?", [b])?;
        db.exec("UPDATE bots SET archived=1 WHERE id=?", [lab.c.s("bot")])?;
        db.call("folder.save", &json!({"name":"F"}))?;
        db.call("sidebar.apply", &json!({
            "action":"order","layoutOnly":true,"entries":[{"kind":"folder","id":"F"}],
            "rootRelative":{"kind":"bot","id":b,"after":false}
        }))?;
        assert_eq!(sidebar::loose(db)?, [a_key.clone(), "folder:F".to_owned(), b_key.clone()]);
        let (moving, target) = if after { (b, a) } else { (a, b) };
        db.call("sidebar.apply", &json!({
            "action":"move","layoutOnly":true,"entries":[{"kind":"bot","id":moving,"folder":""}],
            "rootRelative":{"kind":"bot","id":target,"after":after}
        }))?;
        let reopened = Store::open(&db.root)?;
        let saved = reopened.call("snapshot", &json!({"rail":true}))?;
        let expected = if after { json!([a_key,b_key,"folder:F"]) } else { json!([a_key,b_key]) };
        assert_eq!(saved["sidebarLoose"], expected);
        assert_eq!(saved["folders"], json!(["F"]));
        assert_eq!(reopened.bot(a)?["folder"], "");
        assert_eq!(reopened.bot(b)?["folder"], "");
    }
    Ok(())
}

#[test]
fn sidebar_folder_heading_crosses_the_original_position_of_a_pinned_folder() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = lab.a.s("bot");
    let b = lab.b.s("bot");
    let c = lab.c.s("bot");
    for (name, id) in [("F", b), ("H", c)] {
        db.call("folder.save", &json!({
            "name":name,"layoutOnly":true,"entries":[{"kind":"bot","id":id,"folder":""}]
        }))?;
    }
    let initial = db.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(initial["folders"], json!(["F","H"]));
    assert_eq!(initial["sidebarLoose"], json!([]));
    db.call("sidebar.apply", &json!({
        "action":"order","layoutOnly":true,"entries":[{"kind":"folder","id":"F"}],
        "before":"","rootRelative":{"kind":"bot","id":a,"after":false}
    }))?;

    let reopened = Store::open(&db.root)?;
    let saved = reopened.call("snapshot", &json!({"rail":true}))?;
    assert_eq!(saved["folders"], json!(["H","F"]));
    assert_eq!(saved["sidebarLoose"], json!([format!("bot:{a}")]));
    assert_eq!(saved["sidebarMembers"], initial["sidebarMembers"]);
    assert_eq!(reopened.bot(b)?["folder"], "F");
    assert_eq!(reopened.bot(c)?["folder"], "H");
    Ok(())
}

#[test]
fn sidebar_folder_heading_keeps_hidden_unsaved_rows_in_the_manual_order() -> Result<()> {
    for previously_placed in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let a = lab.a.s("bot");
        let b = lab.b.s("bot");
        db.exec("UPDATE bots SET created=10 WHERE id=?", [a])?;
        db.exec("UPDATE bots SET created=20,paused=1 WHERE id=?", [b])?;
        db.exec("UPDATE bots SET archived=1 WHERE id=?", [lab.c.s("bot")])?;
        db.call("folder.save", &json!({"name":"F"}))?;

        let a_key = format!("bot:{a}");
        let b_key = format!("bot:{b}");
        if previously_placed {
            db.call("sidebar.apply", &json!({
                "action":"move","layoutOnly":true,"entries":[{"kind":"bot","id":b,"folder":""}],
                "rootRelative":{"kind":"bot","id":a,"after":false}
            }))?;
            assert_eq!(sidebar::loose(db)?, [b_key.clone(), a_key.clone()]);
        } else {
            assert!(sidebar::loose(db)?.is_empty());
        }

        db.call("sidebar.apply", &json!({
            "action":"order","layoutOnly":true,"entries":[{"kind":"folder","id":"F"}],
            "rootRelative":{"kind":"bot","id":a,"after":false}
        }))?;
        let reopened = Store::open(&db.root)?;
        let saved = reopened.call("snapshot", &json!({"rail":true}))?;
        assert_eq!(saved["sidebarLoose"], json!([b_key,"folder:F",a_key]));
        assert_eq!(saved["folders"], json!(["F"]));
        assert!(reopened.bot(b)?.yes("paused"));
    }
    Ok(())
}

#[test]
fn work_intro_card_merge_and_scope() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    lab.work("item.add", json!({"chat":lab.a["chat"],"title":"継続中"}), &mut Effects::default())?;
    assert_eq!(db.call("snapshot",&json!({}))?["workIntro"],json!([]));
    // An existing database at upgrade time has no decision yet.
    db.exec("DELETE FROM settings WHERE name='botWorkIntro'",[])?;
    assert_eq!(db.call("bots.list",&json!({}))?["workIntro"],"card");
    assert!(db.call("snapshot",&json!({"shareViewer":true}))?.get("workIntro").is_none());
    for p in [
        json!({"workIntro":["bogus"]}),json!({"workIntro":null}),
        json!({"workIntro":["questions"],"callerSessionId":lab.a["chat"]}),
        json!({"workIntro":["questions"],"expectedEnvironment":"wrong"}),
        json!({"workIntro":["questions"],"teammate":true}),
    ] {
        assert!(call_owner(db,"mods.workIntro",p).is_err());
    }
    assert!(call_local(db,"mods.workIntro",json!({"workIntro":["codeWork"]}),Some("fake.token")).is_err());
    let second = Store::open(&db.root)?;
    let update = |db:&Store, v:V| call_owner(db,"mods.workIntro",json!({"workIntro":v}));
    assert_eq!(update(db,json!(["questions"]))?,json!({"workIntro":["questions"]}));
    assert_eq!(update(&second,json!("card"))?["workIntro"],json!(["questions"]));
    assert_eq!(update(&second,json!(["codeWork"]))?["workIntro"],json!(["questions","codeWork"]));
    assert_eq!(db.call("snapshot",&json!({}))?["workIntro"],json!(["questions","codeWork"]));
    db.exec("INSERT INTO settings VALUES('mods/off/bots','true')",[])?;
    assert!(update(db,json!([])).is_err());
    assert!(db.call("snapshot",&json!({}))?.get("workIntro").is_none());
    Ok(())
}

#[test]
fn work_intro_chosen_defaults_and_lan() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    db.exec("INSERT INTO lan_contacts(id,public,name,address,enabled) VALUES('c','key','A','host',1)",[])?;
    db.exec("INSERT INTO lan_shares(contact,bot,recipient) VALUES('c',?,'r')",params![lab.a["bot"]])?;
    db.exec("UPDATE bots SET preferences='{\"questions\":\"needs-you\"}' WHERE id=?",params![lab.a["bot"]])?;
    call_owner(db,"mods.workDefaults",json!({"codeWork":"workers"}))?;
    let list = || db.call("bots.list",&json!({}));
    assert_eq!(list()?["workIntro"],json!(["codeWork"]));
    db.exec("DELETE FROM lan_shares",[])?;
    assert_eq!(list()?["workIntro"],json!(["codeWork","questions"]));
    Ok(())
}

#[test]
fn work_intro_successful_owner_turn_only() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let begin = |role:&str| -> Result<i64> {
        db.exec("UPDATE messages SET delivery='sent' WHERE chat=? AND delivery='running'",[chat])?;
        let mid = db.add(chat,role,"進めて",true,&V::Null)?;
        db.exec("UPDATE messages SET delivery='running' WHERE id=?",[mid])?;
        Ok(mid)
    };
    let worker = |mid:i64, state:&str| {
        let mut out = json!({"state":state,"next":"続き"});
        work_intro::tip(db,chat,mid,"orchestration.workerStart",&V::Null,&mut out);
        out
    };
    let ask = |mid:i64, text:&str| {
        let mut out = json!({"eventId":"e1"});
        work_intro::tip(db,chat,mid,"bots.items.set",&json!({"status":"needs_you","comment":text}),&mut out);
        out
    };
    assert_eq!(worker(begin("automation")?,"ready")["next"],"続き");
    let mid = begin("owner")?;
    db.exec("INSERT INTO lan_contacts(id,public,name,address,enabled) VALUES('c','key','A','host',1)",[])?;
    db.exec("INSERT INTO lan_mail(contact,id,incoming,reply,body,state,created,chat) VALUES('c','m',1,'','依頼','read',1,?)",[chat])?;
    assert!(ask(mid,"進めますか？")["intro"].is_null());
    db.exec("DELETE FROM lan_mail",[])?;
    assert_eq!(worker(mid,"outcome_unknown")["next"],"続き");
    assert!(ask(mid,"確認中 https://example.com/?a")["intro"].is_null());
    assert!(worker(mid,"ready").s("next").starts_with("続き "));
    assert!(ask(mid,"進めますか？")["intro"].is_null());
    let next = begin("owner")?;
    assert_eq!(worker(next,"ready")["next"],"続き");
    assert!(ask(next,"進めますか？").s("intro").contains("bot-settings:questions"));
    assert!(ask(begin("owner")?,"進めますか？")["intro"].is_null());
    assert_eq!(db.call("bots.list",&json!({}))?["workIntro"],json!(["codeWork","questions"]));
    Ok(())
}
