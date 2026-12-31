use super::*;

fn setting(db: &Store, bot: &str) -> Result<V> {
    db.one("SELECT * FROM look_policy WHERE bot=?", [bot])
}

#[test]
fn watch_settings_and_relay() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let default = json!({"on":true,"every":"every-4h","weekdaysOnly":true,"focus":""});
    assert_eq!(look::policy(&setting(db, bot)?), default);
    let policy = |p: V| call_owner(db, "bots.lookAround.set", p);
    let set = policy(
        json!({"callerSessionId":lab.a["chat"],"on":false,"every":"twice-daily","focus":"  朝  "}),
    )?;
    assert_eq!(set["change"], "Look around turned off");
    assert_eq!(set["policy"]["focus"], "朝");
    assert!(set["policy"]["since"].is_null());
    let on = policy(json!({"botId":bot,"on":true}))?;
    let at = on["policy"].n("since");
    assert!(at > 0);
    assert_eq!(
        policy(json!({"botId":bot,"on":true}))?["change"],
        "Look around unchanged"
    );
    assert!(policy(json!({"botId":bot,"every":"once"})).is_err());
    assert!(policy(json!({"botId":bot,"focus":"🌱".repeat(251)})).is_err());
    let reopened = Store::open(&db.root)?;
    assert_eq!(
        look::policy(&setting(&reopened, bot)?),
        json!({"on":true,"every":"twice-daily","weekdaysOnly":true,"focus":"朝","since":at})
    );
    let args = |a: &[&str]| {
        look::cli::flags(
            db,
            &a.iter().map(|x| x.to_string()).collect::<Vec<_>>(),
            false,
        )
    };
    for invalid in [&["--on", "--off"], &["--every-day", "--weekdays-only"]] {
        assert!(args(invalid).is_err());
    }
    assert_eq!(args(&["--bot", bot, "--focus", "--off"])?["focus"], "");
    assert_eq!(args(&["--focus", ""])?["focus"], "");
    let env = servers::identity(db)?;
    let mut frame = json!({"method":"bots.lookAround.set","destination":env,"params":{"expectedEnvironment":env,"expectedRoot":db.root,"botId":bot,"callerSessionId":lab.b["chat"]}});
    rpc::machines::prepare_incoming(db, &mut frame)?;
    assert!(frame["params"]["callerSessionId"].is_null());
    for method in [
        "bots.lookAround.lookNow",
        "bots.suggestions.dismiss",
        "bots.suggestions.start",
        "bots.upNext.seen",
        "bots.upNext.unseen",
    ] {
        frame["method"] = json!(method);
        rpc::machines::prepare_incoming(db, &mut frame)?;
        for key in [
            "expectedRoot",
            "expectedEnvironment",
            "callerSessionId",
            "botToken",
            "teammate",
            "agent",
            "phone",
            "shared",
            "plugin",
        ] {
            let mut other = frame.clone();
            other["params"][key] = json!("other");
            assert!(
                rpc::machines::prepare_incoming(db, &mut other).is_err(),
                "{method} {key}"
            );
            assert!(
                call_owner(db, method, other["params"].take()).is_err(),
                "{method} {key}"
            );
        }
    }
    frame["method"] = json!("bots.suggest");
    assert!(rpc::machines::prepare_incoming(db, &mut frame).is_err());
    Ok(())
}

#[test]
fn watch_schedule_and_retry() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let c = db.chat(lab.a.s("chat"))?;
    let job = db.one(
        "SELECT * FROM schedules WHERE id=?",
        [setting(db, bot)?.n("job")],
    )?;
    let slot = schedule::deadline("2030-01-09 12:00", "")?;
    let min = 60_000;
    let arm = slot - 4 * 60 * min;
    assert_eq!(look::due(db, &job, arm)?, None);
    assert!(setting(db, bot)?["armed_at"].is_null());
    lab.post(&c, "最初の会話")?;
    assert_eq!(look::due(db, &job, arm)?, None);
    assert_eq!(setting(db, bot)?["armed_at"], arm);
    let due = slot + schedule::bucket(bot, 20) * min;
    assert_eq!(look::due(db, &job, due - 1)?, None);
    assert_eq!(look::due(db, &job, due)?, Some(slot));
    let run = look::start(
        db,
        &c,
        &setting(db, bot)?,
        Some(slot),
        &mut Effects::default(),
    )?;
    let mid = run.n("message");
    assert_eq!(look::due(db, &job, due)?, None);
    db.exec(
        "UPDATE messages SET created=?,delivery='running' WHERE id=?",
        params![due, mid],
    )?;
    assert!(look::may_send(db, &c, mid, due)?);
    db.exec(
        "UPDATE messages SET finished=?,delivery='failed' WHERE id=?",
        params![due + min, mid],
    )?;
    db.exec(
        "INSERT INTO timings(message,background_pause) VALUES(?,'sleep')",
        [mid],
    )?;
    assert!(look::state(db, &setting(db, bot)?, due + 6 * min)?.yes("dueNow"));
    assert_eq!(look::due(db, &job, due + 6 * min)?, None);
    assert_eq!(look::due(db, &job, due + 16 * min)?, Some(slot));
    db.exec(
        "UPDATE timings SET background_pause='limit',limited_until=? WHERE message=?",
        params![due + 10 * min, mid],
    )?;
    let state = look::state(db, &setting(db, bot)?, due + 6 * min)?;
    assert!(!state.yes("dueNow"));
    assert_eq!(state["nextAt"], due + 16 * min);
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [mid])?;
    db.exec(
        "UPDATE timings SET background_pause=NULL,limited_until=NULL WHERE message=?",
        [mid],
    )?;
    assert_eq!(look::due(db, &job, due + 30 * min)?, None);
    assert_eq!(
        look::due(db, &job, slot + 9 * 60 * min)?,
        Some(slot + 8 * 60 * min)
    );
    Ok(())
}

#[test]
fn watch_live_sender_and_deferral() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let start = || {
        schedule::local_change(
            db,
            "local.look",
            &json!({"bot":bot}),
            &mut Effects::default(),
        )
    };
    let run = start()?;
    assert!(start().is_err());
    let mid = run.n("message");
    db.exec(
        "UPDATE chats SET token=? WHERE id=?",
        params![uid(), lab.a["chat"]],
    )?;
    let c = db.chat(lab.a.s("chat"))?;
    assert!(setting(db, bot)?.n("armed_at") > 0);
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    assert!(look::may_send(db, &c, mid, now())?);
    assert!(!look::may_send(db, &db.chat(lab.b.s("chat"))?, mid, now())?);
    assert!(check_background(db, "orchestration.reply", run.s("sessionId")).is_err());
    db.exec(
        "UPDATE look_policy SET policy=json_set(policy,'$.focus','変更') WHERE bot=?",
        [bot],
    )?;
    assert!(!look::may_send(db, &c, mid, now())?);
    assert!(look::defer(db, mid)?);
    assert!(look::source(db, run.s("sessionId")).is_err());
    assert!(check_background(db, "orchestration.reply", run.s("sessionId")).is_err());
    assert!(look::summary(db, bot)?["state"]["lastSessionId"].is_null());
    let next = start()?;
    let mid = next.n("message");
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    let claim = look::cli::claim(db, &c, mid)?;
    let args = [
        "--title",
        "題",
        "--why",
        "今必要",
        "--ask",
        "確認して",
        "--json",
    ]
    .map(String::from);
    let submit = |key: &str| look::cli::run(db, &args, Some(key), true);
    assert!(submit(&claim).is_err());
    let rpc = |id: &str, owner: &str| {
        call_owner(
            db,
            "bots.suggest",
            json!({"callerSessionId":id,"botId":owner,"title":"候補","why":"必要","ask":"原文"}),
        )
    };
    assert!(rpc(next.s("sessionId"), bot).is_err());
    db.exec(
        "UPDATE look_runs SET sent=? WHERE message=?",
        params![now(), mid],
    )?;
    assert!(rpc(c.s("id"), bot).is_err());
    assert!(rpc(run.s("sessionId"), bot).is_err());
    assert!(rpc(next.s("sessionId"), lab.b.s("bot")).is_err());
    assert!(rpc(next.s("sessionId"), bot).is_ok());
    assert!(submit(&format!("{claim}0")).is_err());
    assert_eq!(submit(&claim)?["suggestion"]["title"], "題");
    assert!(submit(&claim).is_err());
    db.exec(
        "UPDATE messages SET delivery='sent',finished=? WHERE id=?",
        params![now(), mid],
    )?;
    assert!(look::source(db, next.s("sessionId")).is_err());
    assert!(submit(&claim).is_err());
    assert!(rpc(next.s("sessionId"), bot).is_err());
    assert!(!look::defer(db, mid)?);
    Ok(())
}

#[test]
fn watch_suggestions_age_order_and_owner() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let mid = db.add(
        lab.a.s("chat"),
        "automation",
        "探す",
        true,
        &json!({"purpose":"look"}),
    )?;
    let add = |name: &str, url: &str| {
        look::propose(
            db,
            bot,
            mid,
            &json!({"title":name,"link":url,"why":"必要","ask":"原文"}),
        )
    };
    let a = add("題名", "https://www.example.org:443/A/B/pull/17/files?q=x")?.n("id");
    assert!(add("別", "http://EXAMPLE.org/a/b/pull/17#t").is_err());
    for invalid in [
        "https://host:bad/path",
        "https://host:65536",
        "https://x/?%74oken=a",
        "https://us:ps@host/page",
        "file:///tmp",
    ] {
        assert!(add("別", invalid).is_err());
    }
    assert!(add("日本語AKIAABCDEFGHIJKLMNOPの値", "https://host/x").is_err());
    let b = add("次", "https://host/2")?.n("id");
    for alt in [
        "https://host/x/../2",
        "https://host/x/%2e%2E/2",
        "https://host/./2",
    ] {
        assert!(add("別名", alt).is_err());
    }
    for n in 3..=5 {
        add(&format!("題{n}"), &format!("https://host/{n}"))?;
    }
    assert!(add("題6", "https://host/6").is_err());
    call_owner(db, "bots.upNext.seen", json!({"botId":bot,"through":a}))?;
    assert_eq!(look::unseen(db, &json!({"bot":bot}))?["unseen"][bot], 4);
    let start = |src: i64| {
        call_owner(
            db,
            "bots.suggestions.start",
            json!({"botId":bot,"suggestionId":a.to_string(),"expectedSource":src}),
        )
    };
    db.exec(
        "UPDATE suggestions SET created=created-4*86400000 WHERE id=?",
        [a],
    )?;
    assert!(!db.has("SELECT 1 FROM active_suggestions WHERE id=?", [a])?);
    assert!(
        call_owner(
            db,
            "bots.suggestions.start",
            json!({"botId":bot,"suggestionId":a.to_string(),"expectedHome":lab.b["chat"]})
        )
        .is_err()
    );
    assert_eq!(
        db.one("SELECT state FROM suggestions WHERE id=?", [a])?["state"],
        "open"
    );
    assert!(start(mid + 1).is_err());
    assert_eq!(start(mid)?["ask"], "原文");
    assert!(
        start(mid)
            .unwrap_err()
            .to_string()
            .contains("already_started")
    );
    call_owner(
        db,
        "bots.suggestions.dismiss",
        json!({"botId":bot,"suggestionId":b.to_string()}),
    )?;
    let reopened = Store::open(&db.root)?;
    assert!(reopened.has("SELECT 1 FROM look_dismissals WHERE bot=?", [bot])?);
    assert_eq!(
        look::unseen(&reopened, &json!({"bot":bot}))?["unseen"][bot],
        3
    );
    Ok(())
}

#[test]
fn watch_history_restores_displaced_sleep() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let c = db.chat(lab.a.s("chat"))?;
    let policy = setting(db, bot)?;
    let start = || look::start(db, &c, &policy, None, &mut Effects::default());
    let mut asleep = String::new();
    for i in 0..50 {
        let r = start()?;
        let mid = r.n("message");
        db.exec(
            "UPDATE messages SET delivery='sent',finished=? WHERE id=?",
            params![now(), mid],
        )?;
        if i == 15 {
            asleep = r.s("sessionId").to_owned();
            db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [mid])?;
            db.exec(
                "INSERT INTO timings(message,background_pause) VALUES(?,'sleep')",
                [mid],
            )?;
        }
    }
    let latest = start()?;
    let mid = latest.n("message");
    look::step(db, mid, "Read private/path")?;
    assert_eq!(
        look::summary(db, bot)?["state"]["steps"],
        json!(["ファイルを読む"])
    );
    let count = || db.one("SELECT count(*) AS n FROM look_runs WHERE bot=?", [bot]);
    assert_eq!(count()?["n"], 50);
    assert!(db.has("SELECT 1 FROM look_past WHERE session=?", [&asleep])?);
    assert!(look::defer(db, mid)?);
    assert_eq!(count()?["n"], 50);
    assert!(db.has("SELECT 1 FROM look_runs WHERE session=?", [&asleep])?);
    assert!(!db.has("SELECT 1 FROM look_past WHERE session=?", [&asleep])?);
    assert!(db.has(
        "SELECT 1 FROM look_past WHERE session=?",
        [latest.s("sessionId")]
    )?);
    let prior = look::summary(db, bot)?["state"]["lastSessionId"].clone();
    for _ in 0..2 {
        let now = start()?;
        let canceled = db.tx(true, || {
            crate::queue::change(
                db,
                &json!({"action":"cancel","chat":c["id"],"id":now["message"]}),
                &mut Effects::default(),
            )
        })?;
        assert_eq!(canceled["deleted"], true);
        assert!(db.has(
            "SELECT 1 FROM look_past WHERE session=?",
            [now.s("sessionId")]
        )?);
        assert_eq!(count()?["n"], 50);
        assert!(db.has("SELECT 1 FROM look_runs WHERE session=?", [&asleep])?);
    }
    let db2 = Store::open(&db.root)?;
    assert_eq!(look::summary(&db2, bot)?["state"]["lastSessionId"], prior);
    Ok(())
}

#[test]
fn watch_unstarted_and_other_bot_activity() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.b.s("bot");
    let chat = lab.b.s("chat");
    let mut fx = Effects::default();
    db.exec("UPDATE chats SET token='live' WHERE id=?", [chat])?;
    let c = db.chat(chat)?;
    let start = || look::start(db, &c, &setting(db, bot)?, None, &mut Effects::default());
    let run = start()?;
    let mid = run.n("message");
    let state = || -> Result<V> {
        let s = db.call("snapshot", &json!({"chat":lab.a["chat"]}))?;
        Ok(s["lookPolicies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["bot"] == bot)
            .unwrap()["state"]
            .clone())
    };
    assert_eq!(state()?["runSessionId"], run["sessionId"]);
    look::launch_failed(db, chat, "other", mid, "failed", &mut fx)?;
    assert!(look::busy(db, bot)?);
    db.exec("UPDATE chats SET address='bound' WHERE id=?", [chat])?;
    look::launch_failed(db, chat, "live", mid, "failed", &mut fx)?;
    assert!(look::busy(db, bot)?);
    db.exec("UPDATE chats SET address=NULL WHERE id=?", [chat])?;
    db.tx(true, || {
        look::launch_failed(db, chat, "live", mid, "failed", &mut fx)
    })?;
    assert_eq!(
        look::summary(db, bot)?["state"]["failure"]["code"],
        "lookCouldNotStart"
    );
    assert!(!look::busy(db, bot)?);
    let resumed = start()?;
    assert_eq!(state()?["runSessionId"], resumed["sessionId"]);
    look::launch_failed(db, chat, "live", mid, "failed", &mut fx)?;
    assert_eq!(state()?["runSessionId"], resumed["sessionId"]);
    Ok(())
}

#[test]
fn watch_failure_streak_across_reactivation_and_sleep() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let c = db.chat(lab.a.s("chat"))?;
    let on = |on: bool| {
        schedule::local_change(
            db,
            "local.policy",
            &json!({"bot":bot,"on":on}),
            &mut Effects::default(),
        )
    };
    let attempt = |status: &str| {
        db.tx(true, || {
            let r = look::start(db, &c, &setting(db, bot)?, None, &mut Effects::default())?;
            let mid = r.n("message");
            db.exec(
                "UPDATE look_runs SET sent=? WHERE message=?",
                params![now(), mid],
            )?;
            look::commit_opening(db, mid)?;
            if status == "success" {
                db.exec(
                    "UPDATE messages SET delivery='sent',finished=? WHERE id=?",
                    params![now(), mid],
                )?;
                return Ok(());
            }
            if matches!(status, "sleep" | "limit") {
                db.exec(
                    "INSERT INTO timings(message,background_pause) VALUES(?,?)",
                    params![mid, status],
                )?;
            }
            let m = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
            turns::fail_delivery(db, &c, &m, "queued", status, &mut Effects::default())
        })
    };
    attempt("failed")?;
    attempt("success")?;
    for _ in 0..9 {
        attempt("failed")?;
    }
    on(false)?;
    on(true)?;
    attempt("limit")?;
    for _ in 0..41 {
        attempt("sleep")?;
    }
    assert_eq!(look::streak(db, bot, i64::MAX)?, (9, true));
    assert!(look::policy(&setting(db, bot)?).yes("on"));
    attempt("failed")?;
    assert!(!look::policy(&setting(db, bot)?).yes("on"));
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM messages WHERE purpose='look-off'",
            []
        )?["n"],
        1
    );
    Ok(())
}

#[test]
fn watch_tidy_seen_is_separate_and_uses_visible_ids() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let source = db.add(
        lab.a.s("chat"),
        "automation",
        "確認",
        false,
        &json!({"purpose":"look"}),
    )?;
    let id = look::propose(
        db,
        bot,
        source,
        &json!({"title":"提案","why":"必要","ask":"確認"}),
    )?
    .n("id");
    let tidy = |bot: &str| -> Result<i64> {
        db.exec(
            "INSERT INTO suggestions(bot,body,created,kind,base) VALUES(?,'記憶',?,'tidy','x')",
            params![bot, now()],
        )?;
        Ok(db.last())
    };
    let other = tidy(lab.b.s("bot"))?;
    let first = tidy(bot)?;
    let next = tidy(bot)?;
    let seen = |i: i64| db.has("SELECT 1 FROM suggestions WHERE id=? AND seen=1", [i]);
    call_owner(
        db,
        "bots.upNext.seen",
        json!({"botId":bot,"kind":"tidy","through":first}),
    )?;
    assert!(!seen(id)? && seen(first)? && !seen(next)? && !seen(other)?);
    call_owner(db, "bots.upNext.seen", json!({"botId":bot,"through":next}))?;
    let saved = Store::open(&db.root)?;
    assert!(seen(id)? && seen(first)? && !seen(next)? && !seen(other)?);
    assert_eq!(
        saved.one(
            "SELECT count(*) AS n FROM active_suggestions WHERE seen=0",
            []
        )?["n"],
        2
    );
    Ok(())
}

#[test]
fn watch_switch_initializes_only_missing_settings() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let b = db.call("bot.save", &json!({"name":"切替","agent":"agy"}))?;
    let bot = b.s("bot");
    assert!(!db.has("SELECT 1 FROM look_policy WHERE bot=?", [bot])?);
    let switch = |agent: &str| {
        let current = db.profile(db.bot(bot)?)?;
        db.call("bot.save",&json!({"bot":bot,"agent":agent,"name":"切替","revision":current["revision"],"memoryHash":current["memoryHash"],"roleHash":current["roleHash"],"memory":current["memory"],"role":current["role"]}))
    };
    switch("codex")?;
    let p = setting(db, bot)?;
    assert!(look::policy(&p).yes("on"));
    let c = db.chat(b.s("chat"))?;
    db.add(c.s("id"), "owner", "会話", false, &V::Null)?;
    let job = db.one("SELECT * FROM schedules WHERE id=?", [p.n("job")])?;
    look::due(db, &job, now())?;
    assert!(setting(db, bot)?.n("armed_at") > 0);
    call_owner(db, "bots.lookAround.set", json!({"bot":bot,"on":false}))?;
    switch("agy")?;
    switch("codex")?;
    assert!(!look::policy(&setting(db, bot)?).yes("on"));
    Ok(())
}

#[test]
fn watch_embedded_credentials_and_unicode_links() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let run = || db.add(lab.a.s("chat"), "automation", "探す", true, &json!({"purpose":"look"}));
    let first = run()?;
    let add = |mid: i64, name: &str, url: &str, ask: &str| {
        look::propose(db, bot, mid, &json!({"title":name,"link":url,"why":"必要","ask":ask}))
    };
    assert!(add(first, "認証", "https://host/x", "例user:pass@example.invalid").is_err());
    assert!(!db.has("SELECT 1 FROM suggestions WHERE source=?", [first])?);
    for (action, path, other) in [
        ("start", "文", "%E6%96%87"),
        ("dismiss", "%E5%AD%97", "字"),
    ] {
        let url = format!("https://host/{path}");
        let alt = format!("https://HOST/{other}#more");
        let id = add(first, action, &url, "確認")?.n("id");
        assert!(add(first, "別題", &alt, "確認").is_err());
        call_owner(db, &format!("bots.suggestions.{action}"),
            json!({"botId":bot,"suggestionId":id.to_string()}))?;
        assert!(add(run()?, "別の題", &alt, "確認").is_err());
    }
    Ok(())
}

#[test]
fn watch_ipv6_link_equivalence() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let run = || db.add(lab.a.s("chat"), "automation", "探す", true, &json!({"purpose":"look"}));
    let add = |mid: i64, title: &str, link: &str| {
        look::propose(db, bot, mid, &json!({"title":title,"link":link,"why":"必要","ask":"確認"}))
    };
    let first = run()?;
    for bad in ["https://[2001:::1]/a", "https://[::1]:65536/a", "https://[::1]bad/a"] {
        assert!(add(first, "不正", bad).is_err());
    }
    for (action, link, alt) in [
        ("start", "https://[2001:0DB8:0:0:0:0:0:1]:443/a", "https://[2001:db8::1]/a"),
        ("dismiss", "https://[::1]/a", "https://[0:0:0:0:0:0:0:1]/a"),
    ] {
        let id = add(first, action, link)?.n("id");
        assert_eq!(db.one("SELECT link FROM suggestions WHERE id=?", [id])?["link"], link);
        assert!(add(first, "別の題名", alt).is_err());
        call_owner(db, &format!("bots.suggestions.{action}"),
            json!({"botId":bot,"suggestionId":id.to_string()}))?;
        assert!(add(run()?, "別の題名", alt).is_err());
    }
    add(first, "別ホスト", "https://[2001:db8::2]/a")?;
    add(first, "別パス", "https://[::1]/b")?;
    Ok(())
}

#[test]
fn watch_local_connector_is_bound_to_sent_look() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let bot=lab.a.s("bot");
    let chat=db.new_chat(&db.bot(bot)?,"GitHub","chat",&json!({}))?;
    let msg=db.add(&chat,"owner","private",false,&json!({}))?;
    db.exec("INSERT INTO github_accounts(user_id,login) VALUES('11','owner')",[])?;
    for (id,owner) in [("20",bot),("21",lab.b.s("bot"))] {
        db.exec("INSERT INTO github_routes(owner,bot,repo_id,repo,handle,created,since)
            VALUES('11',?1,?2,'org/r'||?2,'t','x','y')",params![owner,id])?;
    }
    db.exec("INSERT INTO github_inbox(route,origin,number,kind,author_id,author,url,body,created,marker,state,chat,message)
        SELECT id,'c',14,'issue','11','owner','private-url','private-body',1,'marker','running',?1,?2
        FROM github_routes WHERE repo_id='20'",params![chat,msg])?;
    let id=db.one("SELECT id FROM github_inbox WHERE marker='marker'",[])?.n("id");
    let run=schedule::local_change(db,"local.look",&json!({"bot":bot}),&mut Effects::default())?;
    let mid=run.n("message");
    db.exec("UPDATE chats SET token=? WHERE id=?",params![uid(),lab.a["chat"]])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",[mid])?;
    let claim=look::cli::claim(db,&db.chat(lab.a.s("chat"))?,mid)?;
    let call=|claim:&str,p:V|look::cli::response(db,claim,&json!({"id":1,"method":"tools/call","params":{"name":"connector_act","arguments":p}}))["result"].clone();
    let read=json!({"source":"github","verb":"read","ref":"20","args":{"id":id}});
    let denied=|p:V|assert_eq!(call(&claim,p)["isError"],true);
    denied(read.clone());
    db.exec("UPDATE look_runs SET sent=? WHERE message=?",params![now(),mid])?;
    let query=|token:&str,cmd:&str|look::cli::response(db,token,&json!({"id":2,"method":"tools/call",
        "params":{"name":"query","arguments":{"command":cmd}}}))["result"].clone();
    let reads="herdr-bots bot item list && herdr-bots bot work list && herdr-bots bot chats && herdr-bots bot connectors";
    let result=query(&claim,reads);
    assert_eq!(result["isError"],false);
    let output=result["content"][0].s("text");
    assert_eq!(serde_json::from_str::<V>(output)?["results"].as_array().unwrap().len(),4);
    assert!(!output.contains("private-body") && !output.contains("org/r21"));
    for invalid in [format!("{reads} && herdr-bots bot chats open"),format!("{reads} && git branch topic")] {
        let response=query(&claim,&invalid);
        assert_eq!(response["isError"],true);
        assert!(!response.to_string().contains("org/r20"));
    }
    assert_eq!(query("tidy:other",reads)["isError"],true);
    let list=look::cli::response(db,&claim,&json!({"id":1,"method":"tools/list"}));
    assert!(list["result"]["tools"].as_array().unwrap().iter().any(|t|t["name"]=="connector_act"));
    for request in [json!({"verb":"places","source":"github"}),json!({"verb":"capabilities","source":"github"}),
        json!({"verb":"check","source":"github","ref":"20","args":{"join":false}}),
        json!({"verb":"find","source":"github","ref":"20"}),read.clone()] {
        let response=call(&claim,request.clone());
        assert_eq!(response["isError"],false,"{request}");
        let body=response["content"][0].s("text");
        assert!(!body.contains("private") && !body.contains("org/r21") && !body.contains("author_id"));
        if request["verb"]=="read"{assert_eq!(serde_json::from_str::<V>(body)?["number"],14);}
    }
    for request in [json!({"verb":"check","source":"github","ref":"20","args":{"join":true}}),
        json!({"verb":"read","source":"github","ref":"20","args":{"id":id,"download":false}}),
        json!({"verb":"read","source":"github","ref":"20","args":{"id":id,"download":null}}),
        json!({"verb":"find","source":"github","ref":"21"}),
        json!({"verb":"post","source":"github","ref":"20"}),
        json!({"verb":"places","source":"github","bot":lab.b["bot"]})] {denied(request);}
    assert_eq!(call("tidy:other",read.clone())["isError"],true);
    db.exec("UPDATE github_inbox SET author_id='22'",[])?;
    denied(read.clone());
    db.exec("UPDATE github_inbox SET author_id='11'",[])?;
    db.exec("UPDATE github_routes SET enabled=0",[])?;
    denied(read.clone());
    db.exec("UPDATE github_routes SET enabled=1",[])?;
    db.exec("UPDATE messages SET delivery='done' WHERE id=?",[mid])?;
    denied(read);
    assert_eq!(query(&claim,reads)["isError"],true);
    Ok(())
}
