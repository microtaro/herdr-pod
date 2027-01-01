use super::*;

pub(super) fn before_identity(db: &Store) -> Result<()> {
    db.conn.execute_batch(
        "DROP VIEW item_activity_rows; DROP VIEW item_link_activity;
        DROP TRIGGER item_new_identity; DROP TABLE item_identity; DROP TABLE item_actions;
        DROP INDEX item_dispatch_retry; DROP INDEX item_history_by_kind;",
    )?;
    let (_, view) = include_str!("../../v48.sql")
        .split_once("CREATE VIEW")
        .unwrap();
    db.conn.execute_batch(&format!("CREATE VIEW{view}"))?;
    Ok(())
}

#[test]
fn migration_keeps_numbers_events_and_stable_uids() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let p = json!({"chat":lab.a["chat"],"title":"原稿"});
    let id = db.call("item.add", &p)?.n("item");
    let events = db.rows("SELECT * FROM events WHERE item=?", [id])?;
    before_identity(db)?;
    db.conn.pragma_update(None, "user_version", 66)?;
    let migrated = Store::open(&db.root)?;
    let first = items::receipt(&migrated, id)?;
    assert!(first.s("uid").starts_with("i_"));
    assert_eq!(first.n("number"), id);
    assert_eq!(
        migrated.rows("SELECT * FROM events WHERE item=?", [id])?,
        events
    );
    let second = migrated.call("item.add", &p)?.n("item");
    let again = Store::open(&db.root)?;
    assert_eq!(items::receipt(&again, id)?["uid"], first["uid"]);
    assert_ne!(items::receipt(&again, second)?["uid"], first["uid"]);
    assert!(!again.has("PRAGMA foreign_key_check", [])?);
    Ok(())
}

fn apply(db: &Store, op: &str, p: V) -> Result<V> {
    let mut a = arguments::owner(db, op, p)?;
    a["operation"] = json!(op);
    db.tx(true, || items::write(db, &a, &mut Effects::default()))
}

#[test]
fn stale_host_owner_and_batch_checks_precede_commit() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let add = || {
        apply(
            db,
            "bots.items.add",
            json!({"chat":lab.a["chat"],"title":"原稿"}),
        )
    };
    let a = add()?;
    let b = add()?;
    let uid = &a["uid"];
    let id = a.n("item");
    assert!(
        apply(
            db,
            "bots.items.set",
            json!({"item":uid,"expectedEnvironment":"elsewhere","title":"X"})
        )
        .is_err()
    );
    assert!(
        apply(
            db,
            "bots.items.set",
            json!({"item":uid,"expectedRoot":"/elsewhere","title":"X"})
        )
        .is_err()
    );
    assert!(
        apply(
            db,
            "bots.items.set",
            json!({"item":uid,"callerSessionId":lab.b["chat"],"title":"X"})
        )
        .is_err()
    );
    assert!(
        apply(
            db,
            "bots.items.set",
            json!({"item":uid,"caller":lab.a["chat"],"title":"X"})
        )
        .is_err()
    );
    let v = db
        .one("SELECT revision FROM items WHERE id=?", [id])?
        .n("revision");
    let p = json!({"botId":lab.a["bot"],"items":[{"item":uid,"revision":v},{"item":b["uid"],"revision":v+10}],"status":"working"});
    assert!(apply(db, "bots.items.owner.status", p).is_err());
    assert!(!db.has(
        "SELECT 1 FROM items WHERE state!='planned' OR title!='原稿'",
        []
    )?);
    let new = apply(
        db,
        "bots.items.set",
        json!({"item":uid,"title":"改稿","expectedVersion":v}),
    )?;
    assert_eq!(new["uid"], *uid);
    assert!(
        apply(
            db,
            "bots.items.set",
            json!({"item":uid,"title":"競合","expectedVersion":v})
        )
        .is_err()
    );
    let snap = db.call("snapshot", &json!({"item":id,"itemHistoryLimit":1}))?;
    assert_eq!(snap["earlierItemEvents"], true);
    assert_eq!(snap["events"].as_array().unwrap().len(), 1);
    assert_eq!(snap["events"][0]["item"], id);
    Ok(())
}

#[test]
fn reassigned_uid_paused_mail_and_close_guard() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"原稿","links":["https://www.github.com/a/b/pull/123"]}),
    )?;
    let uid = &a["uid"];
    let id = a.n("item");
    assert!(apply(db, "bots.items.done", json!({"item":uid})).is_err());
    assert!(db.has(
        "SELECT 1 FROM item_activity_rows WHERE id=? AND open_work=1 AND state='planned'",
        [id]
    )?);
    db.exec("UPDATE bots SET paused=1 WHERE id=?", params![lab.b["bot"]])?;
    let reassigned = apply(
        db,
        "bots.items.owner.reassign",
        json!({"item":uid,"botId":lab.a["bot"],"to":"東"}),
    )?;
    assert_eq!(&reassigned["uid"], uid);
    assert!(db.has(
        "SELECT 1 FROM messages WHERE purpose='reassign' AND item=? AND delivery='held'",
        [id]
    )?);
    assert!(
        apply(
            db,
            "bots.items.owner.reassign",
            json!({"item":uid,"botId":lab.a["bot"],"to":"owner"})
        )
        .is_err()
    );
    for key in ["term_demo", "CTX_123", "Orca_SESSION_id:abc", "dispatch:1"] {
        assert!(
            arguments::owner(
                db,
                "bots.items.owner.reassign",
                json!({"item":uid,"to":key})
            )
            .is_err()
        );
    }
    for key in [
        "term_demo",
        "orca_session_id:abc",
        "terminal:other",
        "structworker_demo",
    ] {
        assert!(apply(db, "bots.items.link", json!({"item":uid,"refs":[key]})).is_err());
    }
    assert!(
        apply(
            db,
            "bots.items.link",
            json!({"item":uid,"refs":["file:term_demo"]})
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn cli_preserves_question_order_and_rejects_bad_ask() -> Result<()> {
    let parse =
        |s: &str| items::cli::parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>());
    let (_, args) = parse(
        "set --id 23 --expected-version 1 --status needs-you --ask 質問 --option A|補足 --option B --recommended 2 --multi --ask 確認 --comment 文脈",
    )?;
    let q = &args["ask"]["questions"];
    assert_eq!(q[0]["options"][0]["detail"], "補足");
    assert_eq!(q[0]["recommended"], 1);
    assert_eq!(q[0]["multi"], true);
    assert_eq!(q[1]["prompt"], "確認");
    assert!(args.s("comment").starts_with("文脈"));
    assert!(parse("set --id 23 --multi --ask 不正").is_err());
    assert!(parse("set --id 23 --ask 質問 --option A --recommended 0").is_err());
    assert!(
        parse(&format!(
            "set --id 23 --ask 質問 --comment {}",
            "あ".repeat(7999)
        ))
        .is_err()
    );
    assert_eq!(
        parse("list --status in-progress,waiting")?.1["statuses"],
        json!(["working", "waiting"])
    );
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"原稿"}),
    )?;
    assert!(apply(db,"bots.items.set",json!({"item":a["uid"],"status":"needs_you","ask":{"questions":[{"prompt":"質問","options":[{"label":"A","detail":1}]}]}})).is_err());
    Ok(())
}

#[test]
fn retiring_a_bot_keeps_read_only_history_without_a_live_owner() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"進行中","links":["file:plan.txt"]}),
    )?;
    let b = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"完了"}),
    )?;
    apply(db, "bots.items.done", json!({"item":b["uid"]}))?;
    let waiting = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"待機"}),
    )?;
    apply(
        db,
        "bots.items.set",
        json!({"item":waiting["uid"],"status":"waiting","note":"確認中"}),
    )?;
    db.exec(
        "UPDATE events SET created=1000 WHERE item=? AND kind='state'",
        params![waiting["item"]],
    )?;
    let mut p = json!({"bot":lab.a["bot"]});
    p["confirm"] = db.call("bots.delete", &p)?["confirm"].clone();
    assert!(db.has(
        "SELECT 1 FROM items WHERE id=? AND state='planned'",
        [a.n("item")]
    )?);
    db.call("bots.delete", &p)?;
    let reopened = Store::open(&db.root)?;
    let closed = items::receipt(&reopened, waiting.n("item"))?;
    assert_eq!(closed["uid"], waiting["uid"]);
    assert_eq!(closed["closedAt"], closed["updatedAt"]);
    assert!(closed.n("closedAt") > 1000);
    assert!(db.has("SELECT 1 FROM item_activity_rows WHERE uid=? AND retired_bot=? AND state='canceled' AND reason='Bot deleted' AND bot IS NULL AND revision>1",params![a["uid"],lab.a["bot"]])?);
    assert!(db.has(
        "SELECT 1 FROM item_activity_rows WHERE uid=? AND state='done'",
        params![b["uid"]]
    )?);
    assert!(db.has("SELECT 1 FROM events WHERE item=?", [a.n("item")])?);
    assert!(!db.has("SELECT 1 FROM links WHERE item=?", [a.n("item")])?);
    assert!(
        apply(
            db,
            "bots.items.set",
            json!({"item":a["item"],"status":"working"})
        )
        .is_err()
    );
    assert!(
        db.call("item.set", &json!({"item":a["item"],"state":"working"}))
            .is_err()
    );
    assert_eq!(db.call("snapshot", &json!({}))?["items"], json!([]));
    assert!(!db.has("PRAGMA foreign_key_check", [])?);
    Ok(())
}

#[test]
fn compatibility_keeps_waiting_rows_and_maps_only_older_readers() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"進行中"}),
    )?;
    apply(
        db,
        "bots.items.set",
        json!({"item":a["uid"],"status":"waiting","note":"資料待ち"}),
    )?;
    let id = a.n("item");
    work::event(db, id, "automation-ended", "wait_ended", "自動化終了")?;
    let old = json!({"clientKind":"mobile","item":id,"statuses":["working"]});
    let list = items::list(db, "bots.items.list", &old, &lab.a["bot"])?;
    assert_eq!(list["items"][0]["status"], "working");
    assert_eq!(list["counts"]["working"], 1);
    assert!(list["counts"]["waiting"].is_null());
    let show = items::show(db, "bots.items.show", &old, &lab.a["bot"])?;
    assert!(
        show["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["kind"] != "wait_ended")
    );
    assert_eq!(show["item"]["status"], "working");
    let show = items::show(
        db,
        "bots.items.show",
        &json!({"item":id,"clientKind":"mobile","clientCapabilities":["bots.item-waiting.v1","items.wait-ended.v1"]}),
        &lab.a["bot"],
    )?;
    assert_eq!(show["item"]["status"], "waiting");
    assert!(
        show["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "wait_ended")
    );
    Ok(())
}

#[test]
fn item_links_are_confined_and_comment_retries_keep_original_bytes() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let home = PathBuf::from(db.bot(lab.a.s("bot"))?.s("home"));
    let file = home.join("draft.txt");
    fs::write(&file, "本文")?;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"原稿","links":["file:draft.txt","file:../outside"]}),
    )?;
    let id = a.n("item");
    let links = db.rows("SELECT id FROM links WHERE item=? ORDER BY id", [id])?;
    let mut p = json!({"uid":a["uid"],"bot":lab.a["bot"],"link":links[0]["id"]});
    assert_eq!(db.call("item.file", &p)?["text"], "本文");
    p["link"] = links[1]["id"].clone();
    assert!(db.call("item.file", &p).is_err());
    let post = json!({"item":a["uid"],"requestId":"once","body":"","plain":true,"files":[file]});
    let mut paired = post.clone();
    paired["_pairedItemFiles"] = json!(true);
    assert!(apply(db, "bots.items.owner.comment", paired).is_err());
    let saved = apply(db, "bots.items.owner.comment", post.clone())?;
    fs::write(&file, "更新")?;
    let again = apply(db, "bots.items.owner.comment", post)?;
    assert_eq!(saved["eventId"], again["eventId"]);
    let body = db.one(
        "SELECT body FROM events WHERE item=? AND kind='comment'",
        [id],
    )?;
    assert_eq!(fs::read_to_string(body.s("body").trim())?, "本文");
    apply(
        db,
        "bots.items.owner.reassign",
        json!({"item":id,"to":"東","planOnly":true}),
    )?;
    p["bot"] = lab.b["bot"].clone();
    assert!(db.call("item.file", &p).is_err());
    p["link"] = links[0]["id"].clone();
    assert_eq!(db.call("item.file", &p)?["text"], "更新");
    Ok(())
}

#[test]
fn quota_wait_requires_every_active_link_and_preserves_manual_wait() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"原稿","status":"working"}),
    )?;
    let id = a.n("item");
    for (i, worker) in [lab.b.s("chat"), lab.c.s("chat")].iter().enumerate() {
        let own = apply(
            db,
            "bots.items.add",
            json!({"chat":worker,"title":"子作業"}),
        )?;
        db.exec(
            "INSERT INTO dispatches(item,parent,worker,created,state) VALUES(?,?,?,?,?)",
            params![
                own["item"],
                lab.a["chat"],
                worker,
                now(),
                if i == 0 { "quota" } else { "running" }
            ],
        )?;
        let did = db.last();
        db.exec(
            "UPDATE chats SET retry_at=? WHERE id=?",
            params![now() + 3600000 * (2 - i as i64), worker],
        )?;
        apply(
            db,
            "bots.items.link",
            json!({"item":id,"refs":[format!("dispatch:{did}")]}),
        )?;
    }
    items::usage_waits(db, None)?;
    assert!(db.has("SELECT 1 FROM items WHERE id=? AND state='working'", [id])?);
    db.exec("UPDATE dispatches SET state='quota'", [])?;
    items::usage_waits(db, None)?;
    let auto = lab.c.s("chat");
    let check = |suffix: &str| {
        db.has(
            "SELECT 1 FROM items WHERE id=? AND state='waiting' AND reason LIKE ?",
            params![id, format!("Worker の利用上限（{suffix} %")],
        )
    };
    assert!(check("解除予定")?);
    let mid = db.add(auto, "owner", "テスト", false, &json!({}))?;
    db.exec(
        "UPDATE chats SET retry_message=? WHERE id=?",
        params![mid, auto],
    )?;
    db.exec(
        "INSERT INTO continuations(chat,message,due,requested) VALUES(?,?,?,?)",
        params![auto, mid, now() + 600000, now()],
    )?;
    items::usage_waits(db, None)?;
    assert!(check("再開予定")?);
    db.exec("DELETE FROM continuations WHERE chat=?", [auto])?;
    items::usage_waits(db, None)?;
    assert!(check("解除予定")?);
    db.exec(
        "UPDATE chats SET retry_at=? WHERE id=?",
        params![now() - 1, auto],
    )?;
    items::usage_waits(db, None)?;
    assert!(db.has("SELECT 1 FROM items WHERE id=? AND state='working'", [id])?);
    db.exec(
        "UPDATE chats SET retry_at=? WHERE id=?",
        params![now() + 3600000, auto],
    )?;
    items::usage_waits(db, None)?;
    assert!(check("解除予定")?);
    db.exec(
        "UPDATE dispatches SET state='running' WHERE worker=?",
        params![lab.c["chat"]],
    )?;
    items::usage_waits(db, None)?;
    assert!(db.has(
        "SELECT 1 FROM items WHERE id=? AND state='working' AND reason=''",
        [id]
    )?);
    apply(
        db,
        "bots.items.set",
        json!({"item":id,"status":"waiting","note":"資料"}),
    )?;
    db.exec("UPDATE dispatches SET state='quota'", [])?;
    items::usage_waits(db, None)?;
    assert!(db.has(
        "SELECT 1 FROM items WHERE id=? AND state='waiting' AND reason='資料'",
        [id]
    )?);
    Ok(())
}

#[test]
fn pr_refresh_deduplicates_limits_and_rechecks_the_entire_snapshot() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut refs = (1..=12)
        .map(|n| format!("pr:a/repo#{n}"))
        .collect::<Vec<_>>();
    refs.insert(1, "pr:A/REPO#1".to_string());
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"修正","links":refs}),
    )?;
    let id = a.n("item");
    let p = json!({"uid":a["uid"],"item":id,"bot":lab.a["bot"],"revision":1});
    assert!(items::pr::refresh(db, &p).is_err());
    let mut attempts = vec![];
    let r = items::pr::refresh_with(db, &p, |repo, n| {
        assert_eq!(repo, "a/repo");
        attempts.push(n);
        if n == 2 {
            bail!("照会失敗")
        }
        Ok("closed".to_string())
    })?;
    assert_eq!(attempts, (1..=10).collect::<Vec<_>>());
    assert_eq!(r["changed"], 10);
    assert_eq!(r["checked"], 9);
    assert!(db.has(
        "SELECT 1 FROM links WHERE target='pr:a/repo#2' AND state='open'",
        []
    )?);
    let result = items::pr::refresh_with(db, &p, |_, n| {
        if n == 2 {
            db.exec("INSERT INTO links(item,name,target,kind,state) VALUES(?,'追加','pr:a/b#2','pr','open')",[id])?;
        }
        Ok("merged".to_string())
    });
    assert!(result.unwrap_err().to_string().contains("item_changed"));
    assert!(!db.has("SELECT 1 FROM links WHERE state='merged'", [])?);
    Ok(())
}

#[test]
fn item_read_only_and_replace_question_rollback() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let p = json!({"chat":lab.a["chat"],"title":"確認"});
    db.conn.pragma_update(None, "query_only", true)?;
    let error = db.call("item.add", &p).unwrap_err();
    assert!(error.to_string().contains("items_read_only"));
    db.conn.pragma_update(None, "query_only", false)?;
    let a = apply(db, "bots.items.add", p)?;
    let id = a.n("item");
    let ask = |label: &str| {
        apply(
            db,
            "bots.items.set",
            json!({"item":a["uid"],"status":"needs_you","callerSessionId":lab.a["chat"],
        "ask":{"questions":[{"prompt":label,"options":[]},{"prompt":"価格","options":[]},{"prompt":"宛先","options":[]}]}}),
        )
    };
    ask("納期")?;
    let first =
        db.one("SELECT question_event FROM items WHERE id=?", [id])?["question_event"].take();
    ask("発送日")?;
    let fail = apply(
        db,
        "bots.items.owner.comment",
        json!({"item":a["uid"],"questionId":first,"text":"旧回答"}),
    );
    assert!(fail.unwrap_err().to_string().contains("item_changed"));
    let q = db.rows("SELECT * FROM questions WHERE canceled=0 ORDER BY id", [])?;
    assert_eq!(q.len(), 3);
    let stale = db.call(
        "item.answer",
        &json!({"item":id,"uid":a["uid"],"questionId":first,"answers":{}}),
    );
    assert!(stale.unwrap_err().to_string().contains("item_changed"));
    let mut p = json!({"item":id,"uid":a["uid"],"questionId":q[0]["event_id"],"answers":{},"skipIds":[q[1]["id"]],"requestId":"one-answer"});
    for (i, row) in q.iter().enumerate() {
        p["answers"][row.n("id").to_string()] = json!(if i == 0 { "明日" } else { "" });
    }
    let submit = || {
        db.tx(true, || {
            work::change(db, "item.answer", &p, None, &mut Effects::default())
        })
    };
    let done = submit()?;
    assert_eq!(submit()?["eventId"], done["eventId"]);
    let grouped = db.one(
        "SELECT count(*) AS n FROM item_actions WHERE 'e'||first_event=?",
        params![done["eventId"]],
    )?;
    assert_eq!(grouped["n"], 2);
    assert!(db.has(
        "SELECT 1 FROM questions WHERE prompt='発送日' AND answer='明日'",
        []
    )?);
    assert!(db.has(
        "SELECT 1 FROM questions WHERE id=? AND canceled=1",
        params![q[1]["id"]]
    )?);
    assert!(db.has(
        "SELECT 1 FROM questions WHERE id=? AND canceled=0 AND answer IS NULL",
        params![q[2]["id"]]
    )?);
    Ok(())
}

#[test]
fn wait_reminders_honor_the_current_wait_snooze_and_automation() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"追跡","links":["pr:a/b#1"]}),
    )?;
    let id = a.n("item");
    let wait = |reason: &str| {
        apply(
            db,
            "bots.items.set",
            json!({"item":id,"callerSessionId":lab.a["chat"],"status":"waiting","note":reason}),
        )
    };
    wait("依頼先の回答")?;
    let after = now() + 3 * 86400000 + 1000;
    let tick = |ms| -> Result<usize> {
        let mut effects = Effects::default();
        db.tx(true, || schedule::waiting_items(db, ms, &mut effects))?;
        Ok(effects.wake.len())
    };
    assert_eq!(tick(after - 60000)?, 0);
    db.exec(
        "UPDATE bots SET paused=1,stale_days=14 WHERE id=?",
        params![lab.a["bot"]],
    )?;
    assert_eq!(tick(after)?, 0);
    db.exec("UPDATE bots SET paused=0 WHERE id=?", params![lab.a["bot"]])?;
    db.exec(
        "UPDATE items SET snoozed=? WHERE id=?",
        params![after + 1000, id],
    )?;
    assert_eq!(tick(after)?, 0);
    let before = items::receipt(db, id)?["lastActivityAt"].take();
    assert_eq!(tick(after + 1000)?, 1);
    assert_eq!(tick(after + 5000)?, 0);
    assert_eq!(items::receipt(db, id)?["lastActivityAt"], before);
    wait("確認中")?;
    db.exec("INSERT INTO schedules(chat,title,prompt,at,days,enabled) VALUES(?,'再確認','確認','09:00','once',1)",params![lab.a["chat"]])?;
    let job = db.last();
    apply(
        db,
        "bots.items.link",
        json!({"item":id,"refs":[format!("automation:{job}")]}),
    )?;
    assert_eq!(tick(after + 5000)?, 0);
    let mut fx = Effects::default();
    db.tx(true, || {
        schedule::change(db, "job.remove", &json!({"job":job}), &mut fx)
    })?;
    assert!(fx.wake.is_empty());
    assert!(db.has(
        "SELECT 1 FROM events WHERE item=? AND kind='wait_ended'",
        [id]
    )?);
    assert_eq!(tick(after + 5000)?, 1);
    assert_eq!(tick(after + 7000)?, 0);
    wait("Worker の利用上限")?;
    let actor = |who:&str| db.exec("UPDATE events SET actor=? WHERE id=(SELECT max(id) FROM events WHERE item=? AND kind='state')",params![who,id]);
    actor("usage-limit")?;
    assert_eq!(tick(after+20_000)?,0);
    let worker=db.new_chat(&db.bot(lab.a.s("bot"))?,"担当","worker",&json!({}))?;
    actor(&worker)?;
    assert_eq!(tick(after+20_000)?,0);
    actor("owner")?;
    assert_eq!(tick(after+20_000)?,1);
    Ok(())
}

#[test]
fn mobile_clears_only_single_live_question_and_marks_are_monotonic() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = &lab.a["bot"];
    let a = apply(
        db,
        "bots.items.add",
        json!({"callerSessionId":lab.a["chat"],"title":"確認"}),
    )?;
    let id = a.n("item");
    let uid = a.s("uid");
    let post = |mark: V| {
        apply(
            db,
            "bots.items.owner.mark",
            json!({"clientKind":"mobile","botId":bot,"marks":{(uid):mark}}),
        )
    };
    assert!(post(json!({"cleared":1})).is_err());
    apply(
        db,
        "bots.items.set",
        json!({"item":uid,"callerSessionId":lab.a["chat"],"status":"needs_you","comment":"どちらにしますか"}),
    )?;
    let e = db
        .one("SELECT max(id) AS n FROM events WHERE item=?", [id])?
        .n("n");
    assert!(e > 1);
    assert!(post(json!({"cleared":e+1})).is_err());
    assert!(post(json!({"cleared":e,"seen":e})).is_err());
    assert!(
        apply(
            db,
            "bots.items.owner.mark",
            json!({"clientKind":"mobile","botId":bot,"item":uid,"cleared":true})
        )
        .is_err()
    );
    // Even an empty prune request or explicit null is not a single mobile clear.
    let saved = || -> Result<_> {
        Ok((
            items::marks::read(db, bot)?,
            db.rows("SELECT * FROM item_cursors WHERE bot=?", params![bot])?,
            db.one("SELECT * FROM items WHERE id=?", [id])?,
        ))
    };
    let before = saved()?;
    for (field, value) in [
        ("prune", json!([])),
        ("prune", json!([uid])),
        ("prune", V::Null),
        ("clearedThrough", V::Null),
        ("clearedThrough", json!(format!("e{e}"))),
    ] {
        let request = json!({"clientKind":"mobile","botId":bot,
            "marks":{(uid):{"cleared":e}},(field):value});
        let err = apply(db, "bots.items.owner.mark", request).unwrap_err();
        assert!(err.to_string().contains("一件だけ消去"), "{field}: {err}");
        assert_eq!(saved()?, before, "{field}");
    }
    assert_eq!(post(json!({"cleared":e}))?["marks"][uid]["cleared"], e);
    assert_eq!(post(json!({"cleared":e-1}))?["marks"][uid]["cleared"], e);
    let mark = |value: V| {
        apply(
            db,
            "bots.items.owner.mark",
            json!({"botId":bot,"marks":{(uid):value}}),
        )
    };
    let update = apply(
        db,
        "bots.items.comment",
        json!({"item":uid,"callerSessionId":lab.a["chat"],"text":"補足"}),
    )?;
    assert_eq!(update["advice"]["codes"], json!(["still_asks"]));
    let latest = db
        .one("SELECT max(id) AS n FROM events WHERE item=?", [id])?
        .n("n");
    mark(json!({"unread":latest}))?;
    assert_eq!(mark(json!({"seen":e}))?["marks"][uid]["unread"], latest);
    assert_eq!(mark(json!({"seen":0}))?["marks"][uid]["unread"], latest);
    let out = apply(
        db,
        "bots.items.owner.mark",
        json!({"botId":bot,"marks":{},"prune":["i_00000000000000000000000000000000"],"clearedThrough":latest+20}),
    )?;
    assert_eq!(out["pruneUnverified"], true);
    assert_eq!(out["clearedThrough"], format!("e{latest}"));
    assert!(mark(V::Null)?["marks"][uid].is_null());
    assert!(!db.has("SELECT 1 FROM item_marks WHERE item=?", [id])?);
    mark(json!({"seen":e}))?;
    assert_eq!(mark(json!({"cleared":latest}))?["marks"][uid]["seen"], e);
    apply(
        db,
        "bots.items.owner.mark",
        json!({"item":id,"expectedBot":bot,"event":latest,"unread":true}),
    )?;
    assert!(db.has("SELECT 1 FROM items i JOIN item_marks m ON i.id=m.item WHERE i.id=? AND i.cleared_event=? AND m.cleared=? AND m.unread=0",params![id,latest,latest])?);
    let opened = |n| {
        apply(
            db,
            "bots.items.owner.opened",
            json!({"botId":bot,"seenEventId":format!("e{n}")}),
        )
    };
    assert_eq!(opened(latest + 1)?["seenEventId"], latest);
    assert_eq!(opened(1)?["seenEventId"], latest);
    Ok(())
}

#[test]
fn caller_scope_latest_attempt_and_close_force() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"callerSessionId":lab.a["chat"],"title":"確認"}),
    )?;
    let id = a.n("item");
    let other = apply(
        db,
        "bots.items.add",
        json!({"callerSessionId":lab.b["chat"],"title":"資料"}),
    )?;
    let listed = call_owner(
        db,
        "bots.items.list",
        json!({"callerSessionId":lab.a["chat"],"botId":lab.b["bot"],"here":false}),
    )?;
    assert_eq!(listed["items"][0]["uid"], other["uid"]);
    let list = call_owner(
        db,
        "bots.items.list",
        json!({"callerSessionId":lab.a["chat"],"here":true,"chat":lab.b["chat"]}),
    )?;
    assert_eq!(list["items"][0]["uid"], a["uid"]);
    let uid = &a["uid"];
    let wrong = |target: &str| {
        apply(
            db,
            "bots.items.link",
            json!({"callerSessionId":lab.c["chat"],"item":uid,"refs":[target]}),
        )
    };
    assert!(wrong("dispatch:4").is_err());
    let child = other.n("item");
    db.exec(
        "INSERT INTO dispatches(item,parent,worker,created,state) VALUES(?,?,?,?,'failed')",
        params![child, lab.b["chat"], lab.c["chat"], now()],
    )?;
    let d = db.last();
    let link = |n| {
        apply(
            db,
            "bots.items.link",
            json!({"callerSessionId":lab.b["chat"],"item":uid,"refs":[format!("dispatch:{n}")]}),
        )
    };
    link(d)?;
    assert!(db.has("SELECT 1 FROM items WHERE id=? AND state='planned'", [id])?);
    db.exec("INSERT INTO dispatches(item,parent,worker,created,state,retry_of) VALUES(?,?,?,?,'running',?)",
        params![child,lab.b["chat"],lab.c["chat"],now(),d])?;
    let retry = db.last();
    assert_eq!(link(retry)?["unchanged"], true);
    let view = items::receipt(db, id)?;
    assert_eq!(view["links"][0]["latest"], retry.to_string());
    assert_eq!(view["hasActiveWork"], true);
    assert!(
        apply(
            db,
            "bots.items.done",
            json!({"item":uid,"callerSessionId":lab.a["chat"]})
        )
        .is_err()
    );
    assert!(
        apply(
            db,
            "bots.items.cancel",
            json!({"item":uid,"callerSessionId":lab.a["chat"],"reason":"不要"})
        )
        .is_err()
    );
    assert!(
        apply(
            db,
            "bots.items.done",
            json!({"item":uid,"callerSessionId":lab.a["chat"],"force":true})
        )
        .is_err()
    );
    apply(
        db,
        "bots.items.done",
        json!({"item":uid,"callerSessionId":lab.a["chat"],"force":true,"note":"別で完了"}),
    )?;
    assert!(wrong("file:foo").is_err());
    assert!(
        apply(
            db,
            "bots.items.set",
            json!({"item":uid,"status":"waiting","note":"不可"})
        )
        .is_err()
    );
    apply(
        db,
        "bots.items.set",
        json!({"item":uid,"status":"working","comment":"再確認","title":"第二稿"}),
    )?;
    let show = items::show(
        db,
        "bots.items.owner.show",
        &json!({"item":id,"newest":true,"eventsOnly":true}),
        &V::Null,
    )?;
    assert!(show.get("item").is_none());
    let events = show["events"].as_array().unwrap();
    let tail = &events[events.len() - 3..];
    assert_eq!(tail[0]["kind"], "status");
    assert_eq!(tail[1]["kind"], "edited");
    assert!(tail.iter().all(|e| e["action"] == tail[0]["eventNumber"]));
    Ok(())
}

#[test]
fn desktop_link_form_classifies_https_and_checks_uid() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"計画"}),
    )?;
    let mut p = json!({"item":a["item"],"name":"レビュー","target":"https://github.com/a/b/pull/11","uid":"i_wrong"});
    assert!(db.call("item.link", &p).is_err());
    p["uid"] = a["uid"].clone();
    db.call("item.link", &p)?;
    assert!(db.call("item.link", &p).is_err());
    p["target"] = json!("https://example.com/pull/5");
    db.call("item.link", &p)?;
    let rows = db.rows(
        "SELECT kind,target,state FROM links WHERE item=? ORDER BY id",
        params![a["item"]],
    )?;
    assert_eq!(
        rows[0],
        json!({"kind":"pr","target":"pr:a/b#11","state":"open"})
    );
    assert_eq!(rows[1]["kind"], "url");
    assert_eq!(rows[1]["state"], "");
    Ok(())
}

#[test]
fn only_current_delivery_supplies_origin_and_owner_assignment_keeps_uid_visible() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    db.exec(
        "INSERT INTO github_accounts(user_id,login) VALUES('12','test')",
        [],
    )?;
    db.exec("INSERT INTO github_routes(owner,repo_id,repo,bot,handle,created,since) VALUES('12','45','g/r',?,'bot','','')",params![lab.a["bot"]])?;
    let route = db.last();
    let m = db.add(cid, "owner", "issue", true, &json!({"purpose":"github"}))?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [m])?;
    db.exec("INSERT INTO github_inbox(route,origin,number,kind,author_id,author,url,body,state,created,marker,chat,message)
        VALUES(?,'post',4,'issue','1','a','https://github.com/g/r/issues/4#issuecomment-3','test','running',1,'mark',?,?)",params![route,cid,m])?;
    let add = |links: V| {
        apply(
            db,
            "bots.items.add",
            json!({"callerSessionId":cid,"title":"確認","links":links}),
        )
    };
    let a = add(json!([]))?;
    let uid = &a["uid"];
    let n = |item: &V| {
        db.one(
            "SELECT count(*) AS n FROM links WHERE item=?",
            params![item["item"]],
        )
        .map(|r| r.n("n"))
    };
    assert_eq!(n(&a)?, 1);
    assert_eq!(
        n(&add(json!(["https://github.com/g/r/issues/4?test=1"]))?)?,
        1
    );
    db.exec("UPDATE messages SET delivery='done' WHERE id=?", [m])?;
    assert_eq!(n(&add(json!([]))?)?, 0);
    apply(
        db,
        "bots.items.owner.reassign",
        json!({"item":uid,"botId":lab.a["bot"],"to":"owner"}),
    )?;
    let named = call_owner(
        db,
        "bots.items.owner.list",
        json!({"botId":lab.a["bot"],"uids":[uid]}),
    )?;
    assert_eq!(named["items"][0]["uid"], *uid);
    let shown = call_owner(
        db,
        "bots.items.owner.show",
        json!({"item":uid,"botId":lab.a["bot"]}),
    )?;
    assert_eq!(shown["item"]["assignee"]["kind"], "owner");
    assert_eq!(shown["item"]["chatId"], cid);
    Ok(())
}

#[test]
fn plan_selection_checks_gate_dependency_pause_capacity_and_rolls_back() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut fx = Effects::default();
    let bot = &lab.a["bot"];
    let chat = &lab.a["chat"];
    let r = lab
        .work("run.create", json!({"chat":chat,"title":"工程"}), &mut fx)?
        .n("run");
    let plain = lab
        .work("item.add", json!({"chat":chat,"title":"通常"}), &mut fx)?
        .n("item");
    let a = lab
        .work(
            "item.add",
            json!({"run":r,"chat":chat,"title":"確認"}),
            &mut fx,
        )?
        .n("item");
    let b = lab
        .work(
            "item.add",
            json!({"run":r,"chat":chat,"title":"報告","deps":[a]}),
            &mut fx,
        )?
        .n("item");
    let g = lab.work("gate.create", json!({"run":r,"body":"承認"}), &mut fx)?;
    let status = |target, state: &str, note: &str| {
        apply(
            db,
            "bots.items.owner.status",
            json!({"items":[{"item":plain},{"item":target}],"botId":bot,"status":state,"note":note}),
        )
    };
    let saved = || {
        db.one("SELECT (SELECT sum(revision) FROM items) AS revisions,(SELECT count(*) FROM events) AS events,
        (SELECT count(*) FROM messages) AS queue,(SELECT count(*) FROM dispatches) AS dispatches",[])
    };
    let before = saved()?;
    assert!(status(a, "working", "").is_err());
    lab.work("run.start", json!({"run":r}), &mut fx)?;
    for state in ["working", "done", "waiting", "needs_you"] {
        assert!(status(a, state, "承認中").is_err());
        assert!(status(b, state, "承認中").is_err());
        assert_eq!(saved()?, before);
    }
    lab.work("run.stop", json!({"run":r}), &mut fx)?;
    assert!(status(a, "working", "").is_err());
    lab.work(
        "gate.resolve",
        json!({"gate":g["gate"],"answer":"承認"}),
        &mut fx,
    )?;
    assert!(status(a, "working", "").is_err());
    lab.work("run.resume", json!({"run":r}), &mut fx)?;
    assert!(db.has("SELECT 1 FROM items WHERE id=? AND state='working'", [a])?);
    assert!(status(b, "working", "").is_err());
    db.exec("UPDATE runs SET concurrency=1 WHERE id=?", [r])?;
    db.exec("DELETE FROM deps WHERE item=?", [b])?;
    assert!(status(b, "working", "").is_err());
    for msg in ["  ", "改\n行", &"𠮷".repeat(101)] {
        assert!(status(a, "waiting", msg).is_err());
        assert!(
            lab.work(
                "item.set",
                json!({"item":a,"state":"waiting","reason":msg}),
                &mut fx
            )
            .is_err()
        );
    }
    status(a, "waiting", &"𠮷".repeat(100))?;
    status(a, "done", "")?;
    assert!(db.has("SELECT 1 FROM journal WHERE item=? AND state='done'", [a])?);
    assert!(db.has("SELECT 1 FROM items WHERE id=? AND state='working'", [b])?);
    db.exec("INSERT INTO schedules(chat,item,title,prompt,at,days,enabled) VALUES(?,?,'指示','確認','09:00','once',1)",params![chat,b])?;
    status(b, "canceled", "")?;
    assert!(!db.has("SELECT 1 FROM schedules WHERE item=? AND enabled=1", [b])?);
    Ok(())
}

#[test]
fn actor_handoff_filters_group_and_invalidates_only_undelivered_assignments() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let room = db.call(
        "room.create",
        &json!({"name":"係","members":[lab.a["bot"],lab.b["bot"]]}),
    )?;
    let team = rooms::members(db, room.s("room"))?;
    let actor = &team.iter().find(|x| x["bot"] == lab.a["bot"]).unwrap()["id"];
    let run = lab
        .work(
            "run.create",
            json!({"chat":lab.c["chat"],"title":"別の会話"}),
            &mut Effects::default(),
        )?
        .n("run");
    let make = |to: &str| {
        apply(
            db,
            "bots.items.add",
            json!({"callerSessionId":actor,"forBot":to,"title":"確認"}),
        )
    };
    assert!(make("西").is_err());
    assert!(
        apply(
            db,
            "bots.items.add",
            json!({"callerSessionId":actor,"run":run,"title":"別件"})
        )
        .is_err()
    );
    let own = apply(
        db,
        "bots.items.add",
        json!({"callerSessionId":actor,"title":"確認"}),
    )?;
    for source in [actor, &lab.a["chat"]] {
        assert!(
            apply(
                db,
                "bots.items.reassign",
                json!({"callerSessionId":source,"item":own["uid"],"to":"西"})
            )
            .is_err()
        );
    }
    let turn = |dest: &V| {
        db.tx(true, || {
            work::change(
                db,
                "item.assign",
                &json!({"item":own["item"],"bot":dest,"chat":actor}),
                Some(&db.chat(actor.as_str().unwrap())?),
                &mut Effects::default(),
            )
        })
    };
    assert!(turn(&lab.c["bot"]).is_err());
    turn(&lab.b["bot"])?;
    assert!(db.has("SELECT 1 FROM messages WHERE item=? AND chat=? AND purpose='reassign' AND delivery='queued'",params![own["item"],lab.b["chat"]])?);
    apply(
        db,
        "bots.items.owner.reassign",
        json!({"botId":lab.b["bot"],"item":own["uid"],"to":"owner"}),
    )?;
    assert!(db.has("SELECT 1 FROM messages WHERE item=? AND purpose='reassign' AND consumed=1 AND delivery='canceled'",params![own["item"]])?);
    let a = make("東")?;
    let id = a.n("item");
    let n = db
        .one(
            "SELECT id FROM messages WHERE item=? AND delivery='queued' AND purpose='item-handoff'",
            [id],
        )?
        .n("id");
    db.exec("UPDATE messages SET purpose='' WHERE id=?", [n])?;
    let unrelated = db.add(lab.b.s("chat"), "owner", "別件", true, &json!({"item":id}))?;
    apply(
        db,
        "bots.items.owner.reassign",
        json!({"botId":lab.b["bot"],"item":id,"to":"西"}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='canceled'",
        [n]
    )?);
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='queued'",
        [unrelated]
    )?);
    db.exec(
        "UPDATE messages SET delivery='sent' WHERE item=? AND purpose='reassign'",
        [id],
    )?;
    apply(
        db,
        "bots.items.owner.reassign",
        json!({"botId":lab.c["bot"],"item":id,"to":"owner"}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE item=? AND purpose='reassign' AND delivery='sent'",
        [id]
    )?);
    Ok(())
}

#[test]
fn paired_item_frame_requires_local_scope_and_an_already_saved_image() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"確認"}),
    )?;
    let host = servers::identity(db)?;
    let frame = |method: &str, p: &V| {
        let mut request = json!({"method":method,"destination":host,"params":p});
        rpc::machines::prepare_incoming(db, &mut request)?;
        apply(db, method, request["params"].take())
    };
    let path = db.root.join("画像.png");
    fs::write(&path, b"\x89PNG\r\n\x1a\nimage")?;
    let mut p = json!({"expectedRoot":db.root,"expectedEnvironment":host,"botId":lab.a["bot"],"item":a["uid"],"files":[path],"body":"添付"});
    let op = "bots.items.owner.comment";
    assert!(frame(op, &p).is_err());
    p["files"] = files::preserve(db, &json!({"attachments":[path]}))?["attachments"].clone();
    let mut fake = p.clone();
    fake["operation"] = json!(op);
    fake["item"] = a["item"].clone();
    assert!(frame("local.items", &fake).is_err());
    for key in [
        "expectedEnvironment",
        "expectedRoot",
        "callerSessionId",
        "caller",
        "viewerChat",
        "botToken",
    ] {
        let mut fake = p.clone();
        fake[key] = json!("unexpected");
        assert!(frame(op, &fake).is_err());
    }
    assert!(!db.has("SELECT 1 FROM events WHERE kind='comment'", [])?);
    frame(op, &p)?;
    assert!(db.has(
        "SELECT 1 FROM events WHERE kind='comment' AND json_array_length(detail,'$.images')=1",
        []
    )?);
    Ok(())
}

#[test]
fn parent_turn_set_checks_legacy_wait_close_force_and_question_move() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let actor = db.chat(lab.a.s("chat"))?;
    let a = apply(
        db,
        "bots.items.add",
        json!({"callerSessionId":actor["id"],"title":"確認"}),
    )?;
    let id = a.n("item");
    let turn = |mut p: V| {
        p["item"] = json!(id);
        db.tx(true, || {
            items::from_turn(db, &p, &actor, &mut Effects::default())
        })
    };
    assert!(turn(json!({"state":"waiting","reason":"x".repeat(201)})).is_err());
    turn(json!({"state":"waiting","reason":"依頼済み"}))?;
    turn(json!({"state":"needs_you"}))?;
    let snap = || db.call("snapshot", &json!({"item":id}));
    let first = snap()?["items"][0]["question_move"].as_i64().unwrap();
    assert!(turn(json!({"state":"waiting","reason":"資料待ち"})).is_err());
    db.tx(true, || {
        work::change(
            db,
            "item.ask",
            &json!({"item":id,"questions":[{"prompt":"どうしますか"}]}),
            Some(&actor),
            &mut Effects::default(),
        )
    })?;
    assert!(snap()?["items"][0].n("question_move") > first);
    assert!(snap()?["items"][0]["question_event"].is_null());
    db.exec("UPDATE questions SET canceled=1 WHERE item=?", [id])?;
    turn(json!({"state":"working"}))?;
    assert!(turn(json!({"state":"canceled"})).is_err());
    assert!(turn(json!({"state":"done","reason":"完了"})).is_err());
    db.exec("INSERT INTO schedules(chat,title,prompt,at,days,enabled) VALUES(?,'再確認','確認','09:00','once',1)",params![lab.a["chat"]])?;
    apply(
        db,
        "bots.items.link",
        json!({"item":id,"refs":[format!("automation:{}",db.last())]}),
    )?;
    assert!(turn(json!({"state":"done","note":"完了"})).is_err());
    turn(json!({"state":"done","force":true,"reason":"残りは別の依頼へ"}))?;
    Ok(())
}

#[test]
fn notices_target_only_the_other_chat_and_keep_link_classification() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let home = &lab.a["chat"];
    let side = db.call("chat.new", &json!({"bot":lab.a["bot"],"title":"別の会話"}))?;
    let a = apply(
        db,
        "bots.items.add",
        json!({"callerSessionId":home,"title":"確認"}),
    )?;
    let id = a.n("item");
    let send = |mut p: V| {
        p["callerSessionId"] = side["chat"].clone();
        p["item"] = json!(id);
        apply(db, "bots.items.set", p)
    };
    let count = || -> Result<i64> {
        Ok(db.one("SELECT count(*) AS n FROM messages WHERE item=? AND purpose='item' AND chat=? AND mail_subject IS NOT NULL",params![id,home])?.n("n"))
    };
    assert!(send(json!({"comment":" ","title":"失敗"})).is_err());
    assert!(db.has(
        "SELECT 1 FROM items WHERE id=? AND title='確認' AND revision=1",
        [id]
    )?);
    apply(
        db,
        "bots.items.set",
        json!({"callerSessionId":home,"item":id,"title":"新しい題名"}),
    )?;
    assert_eq!(count()?, 0);
    send(json!({"title":"編集","status":"waiting","note":"回答待ち"}))?;
    assert_eq!(count()?, 1);
    send(json!({"status":"waiting","note":"再確認待ち"}))?;
    assert_eq!(count()?, 1);
    let links = json!({"callerSessionId":side["chat"],"item":id,"refs":["file:structworker_demo","file:https://example.test/test","HTTPS://example.test/a"]});
    apply(db, "bots.items.link", links.clone())?;
    apply(db, "bots.items.link", links)?;
    assert_eq!(count()?, 2);
    let view = items::receipt(db, id)?;
    for (kind, path) in [
        ("file", "structworker_demo"),
        ("file", "https://example.test/test"),
        ("url", "HTTPS://example.test/a"),
    ] {
        assert!(
            view["links"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["kind"] == kind && v["ref"] == path),
            "{view}"
        );
    }
    Ok(())
}

#[test]
fn batch_200_mobile_500_and_remote_stale_guards() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = &lab.a["bot"];
    db.exec(
        "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<501)
        INSERT INTO items(bot,chat,title,goal,description,state,updated,personal)
        SELECT ?,?,'項目'||x,'','','needs_you',?,0 FROM n",
        params![bot, lab.a["chat"], now()],
    )?;
    db.exec("INSERT INTO events(item,actor,kind,body,created) SELECT id,chat,'state',state,updated FROM items",[])?;
    db.exec("INSERT INTO item_marks(bot,item,seen,cleared,unread) SELECT bot,id,0,1,0 FROM items ORDER BY id LIMIT 500",[])?;
    let ids=db.rows("SELECT i.id,i.uid,e.id AS event FROM item_activity_rows i JOIN events e ON e.item=i.id ORDER BY i.id",[])?;
    let mobile = |i: usize| {
        apply(
            db,
            "bots.items.owner.mark",
            json!({"clientKind":"mobile","botId":bot,"marks":{(ids[i].s("uid")):{"cleared":ids[i]["event"]}}}),
        )
    };
    assert!(mobile(500).is_err());
    mobile(1)?;
    db.exec(
        "UPDATE items SET state='done' WHERE id=?",
        params![ids[0]["id"]],
    )?;
    mobile(500)?;
    assert_eq!(
        db.one("SELECT count(*) AS n FROM item_marks", [])?.n("n"),
        500
    );
    let status = |n: usize| {
        apply(
            db,
            "bots.items.owner.status",
            json!({"botId":bot,"items":ids[1..=n].iter().map(|i|json!({"item":i["uid"]})).collect::<Vec<_>>(),"status":"canceled"}),
        )
    };
    assert!(status(201).is_err());
    assert!(!db.has("SELECT 1 FROM items WHERE state='canceled'", [])?);
    status(200)?;
    assert_eq!(
        db.one("SELECT count(*) AS n FROM items WHERE state='canceled'", [])?
            .n("n"),
        200
    );
    let id = ids[500].n("id");
    db.exec("UPDATE items SET state='working' WHERE id=?", [id])?;
    db.exec("INSERT INTO peer_questions(request,item,address,member,envelope) VALUES('job',?,'server','A','{}')",[id])?;
    assert!(db.has(
        "SELECT 1 FROM item_activity_rows WHERE id=? AND open_work=1",
        [id]
    )?);
    assert_eq!(items::receipt(db, id)?["hasActiveWork"], true);
    db.exec("UPDATE peer_questions SET reachable=0 WHERE item=?", [id])?;
    assert_eq!(items::receipt(db, id)?["hasActiveWork"], true);
    db.exec(
        "UPDATE peer_questions SET finished=? WHERE item=?",
        params![now(), id],
    )?;
    assert_eq!(items::receipt(db, id)?["hasActiveWork"], false);
    Ok(())
}

#[test]
fn retiring_a_bot_preserves_owner_assignments_in_the_live_list() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let personal = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"本人担当"}),
    )?;
    apply(
        db,
        "bots.items.owner.reassign",
        json!({"item":personal["uid"],"to":"owner"}),
    )?;

    let mut p = json!({"bot":lab.a["bot"]});
    p["confirm"] = db.call("bots.delete", &p)?["confirm"].clone();
    db.call("bots.delete", &p)?;
    let reopened = Store::open(&db.root)?;
    assert!(reopened.has("SELECT 1 FROM item_activity_rows WHERE uid=? AND personal=1 AND state='planned' AND bot IS NULL AND retired_bot IS NULL",params![personal["uid"]])?);
    let live = reopened.call("snapshot", &json!({}))?;
    assert_eq!(live["items"].as_array().unwrap().len(), 1);
    assert_eq!(live["items"][0]["uid"], personal["uid"]);
    assert!(!reopened.has("PRAGMA foreign_key_check", [])?);
    Ok(())
}

#[test]
fn cli_cannot_write_through_a_retained_personal_bot_id() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let item = apply(
        db,
        "bots.items.add",
        json!({"callerSessionId":lab.a["chat"],"title":"本人の原稿"}),
    )?;
    let uid = item.s("uid");
    apply(
        db,
        "bots.items.owner.reassign",
        json!({"item":uid,"botId":lab.a["bot"],"to":"owner"}),
    )?;
    let read = || {
        db.one(
            "SELECT i.*, (SELECT count(*) FROM messages) AS sent,
        (SELECT count(*) FROM events) AS events FROM items i WHERE i.id=?",
            [item.n("item")],
        )
    };
    let saved = read()?;
    assert_eq!(saved["bot"], lab.a["bot"]);
    assert_eq!(saved["chat"], lab.a["chat"]);
    assert!(saved.yes("personal"));
    // Parse exactly the agent's flags, then supply its session in the same
    // slot filled by call_local after authenticating a live terminal.
    let submit = |input: &str, actor: &V| {
        let (method, mut args) = items::cli::parse(
            &input
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )?;
        args["callerSessionId"] = actor["chat"].clone();
        apply(db, &method, args)
    };
    for op in [
        "set --title 上書き",
        "done",
        "cancel --reason 中止",
        "reassign --to 東",
        "comment --text 補足",
        "link --ref file:資料",
    ] {
        let error = submit(&format!("{op} --id {uid}"), &lab.a).unwrap_err();
        assert!(error.to_string().contains("not_owner"), "{op}: {error:#}");
        assert_eq!(read()?, saved);
    }
    apply(
        db,
        "bots.items.owner.reassign",
        json!({"item":uid,"botId":lab.a["bot"],"to":"東"}),
    )?;
    submit(&format!("set --id {uid} --title 引受済"), &lab.b)?;
    assert_eq!(read()?["title"], "引受済");
    assert!(submit(&format!("done --id {uid}"), &lab.a).is_err());
    Ok(())
}

#[test]
fn normal_parent_close_preserves_direct_schedule_pending_ask_and_successor() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let actor = db.chat(lab.a.s("chat"))?;
    let chat = &actor["id"];
    let mut fx = Effects::default();
    let run = lab
        .work("run.create", json!({"chat":chat,"title":"計画"}), &mut fx)?
        .n("run");
    let id = lab
        .work(
            "item.add",
            json!({"run":run,"chat":chat,"title":"確認"}),
            &mut fx,
        )?
        .n("item");
    let next = lab
        .work(
            "item.add",
            json!({"run":run,"chat":lab.b["chat"],"title":"報告","deps":[id]}),
            &mut fx,
        )?
        .n("item");
    lab.work("run.start", json!({"run":run}), &mut fx)?;
    let ask = |id: i64| {
        db.tx(true, || {
            work::change(
                db,
                "item.ask",
                &json!({"item":id,"questions":[{"prompt":"進めますか"}]}),
                Some(&actor),
                &mut Effects::default(),
            )
        })
    };
    let finish = |id: i64, force: bool| {
        let mut p = json!({"item":id,"state":"done"});
        if force {
            p["force"] = json!(true);
            p["reason"] = json!("別途対応");
        }
        db.tx(true, || {
            items::from_turn(db, &p, &actor, &mut Effects::default())
        })
    };
    let unchanged = || {
        db.one("SELECT i.revision,i.state,(SELECT count(*) FROM dispatches) AS assignments,
        (SELECT count(*) FROM events) AS events,(SELECT count(*) FROM messages) AS messages FROM items i WHERE i.id=?",[id])
    };
    db.exec("INSERT INTO schedules(chat,item,title,prompt,at,days,enabled) VALUES(?,?,'予定','確認','09:00','once',1)",params![chat,id])?;
    let job = db.last();
    let before = unchanged()?;
    assert!(finish(id, false).is_err());
    assert_eq!(unchanged()?, before);
    assert!(db.has("SELECT 1 FROM schedules WHERE id=? AND enabled=1", [job])?);
    db.exec("UPDATE schedules SET enabled=0 WHERE id=?", [job])?;
    ask(id)?;
    let q = db
        .one("SELECT id FROM questions WHERE item=?", [id])?
        .n("id");
    let pending = unchanged()?;
    assert!(finish(id, false).is_err());
    assert_eq!(unchanged()?, pending);
    assert!(db.has(
        "SELECT 1 FROM questions WHERE id=? AND canceled=0 AND answer IS NULL",
        [q]
    )?);
    assert!(!db.has("SELECT 1 FROM dispatches WHERE item=?", [next])?);
    lab.work(
        "item.answer",
        json!({"item":id,"answers":{(q.to_string()):"進める"}}),
        &mut fx,
    )?;
    finish(id, false)?;
    assert!(db.has("SELECT 1 FROM dispatches WHERE item=?", [next])?);
    assert!(db.has(
        "SELECT 1 FROM questions WHERE id=? AND canceled=0 AND answer='進める'",
        [q]
    )?);
    let forced = lab
        .work("item.add", json!({"chat":chat,"title":"別件"}), &mut fx)?
        .n("item");
    ask(forced)?;
    db.exec("INSERT INTO schedules(chat,item,title,prompt,at,days,enabled) VALUES(?,?,'別件','確認','09:00','once',1)",params![chat,forced])?;
    finish(forced, true)?;
    assert!(db.has(
        "SELECT 1 FROM questions WHERE item=? AND canceled=1",
        [forced]
    )?);
    assert!(db.has(
        "SELECT 1 FROM schedules WHERE item=? AND enabled=0",
        [forced]
    )?);
    Ok(())
}

#[test]
fn activity_prune_keeps_read_and_list_visit_preserves_manual_unread() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = &lab.a["bot"];
    let a = apply(
        db,
        "bots.items.add",
        json!({"callerSessionId":lab.a["chat"],"title":"確認"}),
    )?;
    let id = a.n("item");
    let uid = a.s("uid");
    apply(
        db,
        "bots.items.set",
        json!({"callerSessionId":lab.a["chat"],"item":uid,"status":"needs_you"}),
    )?;
    let last = db
        .one("SELECT max(id) AS n FROM events WHERE item=?", [id])?
        .n("n");
    let opened = || {
        apply(
            db,
            "bots.items.owner.opened",
            json!({"botId":bot,"seenEventId":last}),
        )
    };
    let mark = |m: V| {
        apply(
            db,
            "bots.items.owner.mark",
            json!({"botId":bot,"marks":{(uid):m}}),
        )
    };
    mark(json!({"seen":last-1}))?;
    opened()?;
    let pruned = apply(
        db,
        "bots.items.owner.mark",
        json!({"botId":bot,"marks":{},"prune":[uid]}),
    )?;
    assert_eq!(pruned["marks"][uid]["seen"], last - 1);
    assert!(mark(json!({"unread":last}))?["marks"][uid]["seen"].is_null());
    apply(
        db,
        "bots.items.owner.mark",
        json!({"item":id,"expectedBot":bot,"event":last,"unread":true}),
    )?;
    opened()?;
    let reopened = Store::open(&db.root)?;
    let read = |db: &Store| queries::activity(db, &json!({"bot":bot,"latest":true}));
    let activity = read(&reopened)?;
    let row = &activity["events"][0];
    assert_eq!(row["item"], id);
    assert!(row.n("seen") < row.n("updated"));
    assert_eq!(items::marks::read(&reopened, bot)?[uid]["unread"], last);
    apply(
        &reopened,
        "bots.items.owner.mark",
        json!({"item":id,"expectedBot":bot,"event":last}),
    )?;
    let after = read(&reopened)?;
    assert_eq!(after["events"][0]["seen"], after["events"][0]["updated"]);
    Ok(())
}

#[test]
fn mobile_clear_reclaims_only_stale_marks_at_capacity() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = &lab.a["bot"];
    db.exec(
        "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<503)
        INSERT INTO items(bot,chat,title,goal,description,state,updated,personal)
        SELECT ?,?,'項目'||x,'','','needs_you',?,0 FROM n",
        params![bot, lab.a["chat"], now()],
    )?;
    db.exec("INSERT INTO events(item,actor,kind,body,created) SELECT id,chat,'state',state,updated FROM items",[])?;
    db.exec("INSERT INTO item_marks(bot,item,seen,cleared,unread) SELECT bot,id,0,1,0 FROM items ORDER BY id LIMIT 500",[])?;
    let ids=db.rows("SELECT i.id,i.uid,e.id AS event FROM item_activity_rows i JOIN events e ON e.item=i.id ORDER BY i.id",[])?;
    let mobile = |i: usize| {
        apply(
            db,
            "bots.items.owner.mark",
            json!({"clientKind":"mobile","botId":bot,
        "marks":{(ids[i].s("uid")):{"cleared":ids[i]["event"]}}}),
        )
    };
    for n in 0..3 {
        let id = ids[n].n("id");
        db.exec(
            "UPDATE item_marks SET cleared=0,unread=? WHERE item=?",
            params![ids[n]["event"], id],
        )?;
        assert!(mobile(500 + n).is_err());
        match n {
            0 => {
                db.exec(
                    "UPDATE items SET snoozed=? WHERE id=?",
                    params![now() + 60000, id],
                )?;
            }
            1 => {
                apply(
                    db,
                    "bots.items.comment",
                    json!({"callerSessionId":lab.a["chat"],"item":id,"text":"追記"}),
                )?;
            }
            _ => {
                apply(
                    db,
                    "bots.items.owner.reassign",
                    json!({"botId":bot,"item":id,"to":"東"}),
                )?;
            }
        }
        let out = mobile(500 + n)?;
        let marks = out["marks"].as_object().unwrap();
        assert_eq!(marks.len(), 500);
        assert!(!marks.contains_key(ids[n].s("uid")));
        assert!(marks.contains_key(ids[500 + n].s("uid")));
        assert_eq!(marks[ids[100].s("uid")]["cleared"], 1);
    }
    Ok(())
}

#[test]
fn quota_wait_counts_live_recipient_without_a_worker_session() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = apply(
        db,
        "bots.items.add",
        json!({"chat":lab.a["chat"],"title":"監督","status":"working"}),
    )?;
    let id = a.n("item");
    let c = &lab.c["chat"];
    let child = apply(db, "bots.items.add", json!({"chat":c,"title":"子作業"}))?.n("item");
    db.exec(
        "INSERT INTO dispatches(item,parent,worker,created,state) VALUES(?,?,?,?,'quota')",
        params![child, lab.a["chat"], c, now()],
    )?;
    let quota = db.last();
    db.exec(
        "UPDATE chats SET retry_at=? WHERE id=?",
        params![now() + 60000, c],
    )?;
    db.exec(
        "INSERT INTO dispatches(item,parent,recipient,created,state) VALUES(?,?,?,?,'running')",
        params![child, lab.a["chat"], lab.b["chat"], now()],
    )?;
    let other = db.last();
    apply(
        db,
        "bots.items.link",
        json!({"item":id,"refs":[format!("dispatch:{quota}"),format!("dispatch:{other}")]}),
    )?;
    let check = |state: &str| -> Result<()> {
        items::usage_waits(db, None)?;
        assert_eq!(items::receipt(db, id)?["state"], state);
        Ok(())
    };
    check("working")?;
    db.exec(
        "UPDATE dispatches SET state='done',ended=? WHERE id=?",
        params![now(), other],
    )?;
    check("waiting")?;
    assert_eq!(items::receipt(db, id)?["links"][1]["state"], "completed");
    db.exec(
        "UPDATE chats SET retry_at=? WHERE id=?",
        params![now() - 1, c],
    )?;
    check("working")?;
    Ok(())
}

#[test]
fn wait_and_look_isolate_busy_queues_and_active_pr_watches() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let make = |b:&V| -> Result<i64> {
        let x=apply(db,"bots.items.add",json!({"chat":b["chat"],"title":"応答待ち","links":["pr:a/b#1"]}))?;
        apply(db,"bots.items.set",json!({"item":x["item"],"callerSessionId":b["chat"],"status":"waiting","note":"確認中"}))?;
        Ok(x.n("item"))
    };
    let stuck=make(&lab.a)?;
    let ready=make(&lab.b)?;
    let watched=make(&lab.c)?;
    let on=["pr_conflicted","pr_merged","pr_closed","review","review_comment","comment","ci_finished"]
        .map(|event|json!({"event":event,"source":"github","subject":"A/B#1"}));
    let spec=json!({"on":on,"bot":{"botId":lab.c["bot"]}});
    let at=schedule::deadline("2030-01-09 12:20","")?.max(now()+4*86400000);
    db.exec("INSERT INTO schedules(chat,title,prompt,at,days,enabled,deadline,definition,kind) VALUES(?,'PR','状態','09:00','event',1,?,?,'normal')",params![lab.c["chat"],at+900_001,spec])?;
    let watch=db.last();
    for _ in 0..20 {
        db.add(lab.a.s("chat"),"owner",&"x".repeat(40960),true,&V::Null)?;
    }
    let slot=schedule::deadline("2030-01-09 12:20","")?;
    db.exec("UPDATE look_policy SET armed_at=?",[slot-5*3_600_000])?;
    let run=|clock:i64|->Result<Vec<String>>{
        let mut fx=Effects::default();
        db.tx(true,||{
            for b in [&lab.a,&lab.b] {
                let job=db.one("SELECT * FROM schedules WHERE id=(SELECT job FROM look_policy WHERE bot=?)",params![b["bot"]])?;
                schedule::tick_legacy(db,&job,clock,&mut fx)?;
            }
            schedule::waiting_tick(db,at+clock-slot,&mut fx)
        })?;
        Ok(fx.wake)
    };
    let count=|id:i64|->Result<i64>{Ok(db.one("SELECT count(*) AS n FROM events WHERE item=? AND actor='waiting-check-back'",[id])?.n("n"))};
    assert_eq!(run(slot)?,vec![lab.b.s("chat"),lab.b.s("chat")]);
    assert_eq!((count(stuck)?,count(ready)?,count(watched)?),(0,1,0));
    assert!(!look::busy(db,lab.a.s("bot"))?);
    assert!(look::busy(db,lab.b.s("bot"))?);
    db.exec("UPDATE schedules SET enabled=0 WHERE id=?",[watch])?;
    db.exec("UPDATE messages SET delivery='sent' WHERE chat=? AND role='owner'",params![lab.a["chat"]])?;
    assert_eq!(run(slot+60_000)?,vec![lab.a.s("chat")]);
    assert!(run(slot+899_999)?.is_empty());
    assert_eq!(run(slot+900_000)?.len(),2);
    assert_eq!((count(stuck)?,count(ready)?,count(watched)?),(1,1,1));
    assert!(run(slot+1800_000)?.is_empty());
    Ok(())
}

#[test]
fn paired_item_comment_pins_skills_and_uploads()->Result<()>{
    let lab=Lab::new()?;
    let db=&lab.db;
    let home=PathBuf::from(db.bot(lab.a.s("bot"))?.s("home"));
    let skill=home.join("skills").join("proof");
    fs::create_dir(&skill)?;
    fs::write(skill.join("SKILL.md"),"# proof")?;
    let item=apply(db,"bots.items.add",json!({"chat":lab.a["chat"],"title":"原稿"}))?;
    let id=item.n("item");
    let choices=items::skills::choices(db,id)?;
    let chosen=choices["entries"].as_array().unwrap().iter().find(|entry|entry["name"]=="proof").unwrap();
    let local=home.join("readme 2.txt");
    fs::write(&local,"メモ")?;
    let p=json!({"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,
        "itemUid":item["uid"],"botId":lab.a["bot"],"chat":lab.a["chat"],"attempt":Uuid::new_v4().to_string(),"path":local});
    let uploaded=files::chat_upload::register(&p)?.send(|part|db.call("chat.uploadAttachment",&part))?;
    let op="bots.items.owner.comment";
    let post=json!({"item":item["uid"],"botId":lab.a["bot"],"expectedItemChat":lab.a["chat"],"requestId":"one",
        "text":format!("{}proof を使う",choices.s("prefix")),"plain":true,"_pairedItemFiles":true,"itemUploads":true,
        "files":[uploaded["path"]],"skills":[chosen,chosen]});
    for (key,value) in [("expectedItemChat",json!("changed")),("files",json!([local])),("skills",json!([{"name":"proof","path":"not here"}]))]{
        let mut bad=post.clone();bad[key]=value;
        assert!(apply(db,op,bad).is_err(),"{key}");
    }
    let saved=apply(db,op,post.clone())?;
    assert!(saved["eventId"].is_string());
    let event=db.one("SELECT detail FROM events WHERE item=? AND request_key='one'",[id])?;
    let payload:V=serde_json::from_str(event.s("detail"))?;
    assert_eq!(payload["skills"],json!([chosen]));
    assert!(payload.s("text").contains(uploaded.s("path")));
    fs::remove_file(skill.join("SKILL.md"))?;
    assert_eq!(saved["eventId"],apply(db,op,post)?["eventId"]);
    Ok(())
}
