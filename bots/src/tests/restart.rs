use super::*;
use crate::restart;

fn interrupted(lab: &Lab, chat: &str, confirmed: bool, waiting: bool) -> Result<i64> {
    let db = &lab.db;
    db.exec(
        "UPDATE chats SET token='old',pid=4294967295,session='original' WHERE id=?",
        [chat],
    )?;
    let c = db.chat(chat)?;
    let m = lab.post(&c, "以前の依頼を二度実行しない")?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![m["id"]],
    )?;
    restart::ownership::bind_turn(db, &c, &m, u32::MAX, &V::Null)?;
    restart::ownership::accepted(db, &c, m.n("id"))?;
    // Simulate the supervisor probe. Never signal or inspect another process.
    db.exec(
        "UPDATE provider_turns SET released=1,exited=? WHERE message=?",
        params![confirmed.then_some(1), m["id"]],
    )?;
    if waiting {
        db.exec(
            "INSERT INTO approvals(id,chat,message,description,created) VALUES(?,?,?,'確認',?)",
            params![uid(), chat, m["id"], now()],
        )?;
    }
    db.tx(true, || {
        runtime::interrupted(db, &c, None, &mut Effects::default())
    })?;
    Ok(m.n("id"))
}

#[test]
fn marker_generation_and_delivery() -> Result<()> {
    let lab = Lab::new()?;
    let cid = lab.a.s("chat");
    let id = interrupted(&lab, cid, true, false)?;
    let db = &Store::open(&lab.db.root)?;
    let offer = db.call("agentSession.restartResumable", &json!({}))?["sessions"][0].clone();
    assert_eq!(offer["turnItemId"], id.to_string());
    assert_eq!(offer["latestPrompt"], "以前の依頼を二度実行しない");
    assert_eq!(offer["exitUnproven"], false);
    let select = json!({"sessionIds":[cid],"markers":{(cid):offer["marker"]}});
    assert!(
        call_local(
            db,
            "agentSession.restartContinue",
            select.clone(),
            Some("agent")
        )
        .is_err()
    );
    assert!(
        db.call(
            "agentSession.restartContinue",
            &json!({"expectedEnvironment":"other"})
        )
        .is_err()
    );
    assert!(
        db.call("agentSession.restartContinue", &json!({"plugin":"x"}))
            .is_err()
    );
    assert_eq!(
        db.call("agentSession.restartResume", &json!({}))?,
        json!({"results":[]})
    );
    let mismatch = json!({"sessionId":cid,"turnItemId":"not-current"});
    assert_eq!(
        db.call("agentSession.continueInterrupted", &mismatch)?["skipped"],
        json!([cid])
    );
    let first = db.tx(true, || restart::reserve(db, &select, None))?;
    assert_eq!(first.len(), 1);
    assert!(
        db.tx(true, || restart::reserve(db, &select, None))?
            .is_empty()
    );
    assert_eq!(
        db.call("agentSession.restartContinue", &select)?["skipped"],
        json!([cid])
    );
    let mid = db.tx(true, || restart::enqueue(db, &first[0]))?;
    assert!(db.tx(true, || restart::enqueue(db, &first[0])).is_err());
    let m = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
    assert_eq!(m["purpose"], "continuation");
    assert_ne!(m["body"], offer["latestPrompt"]);
    db.exec("UPDATE chats SET token='next' WHERE id=?", [cid])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    let c = db.chat(cid)?;
    restart::submit(db, &c, &m)?;
    assert!(restart::submit(db, &c, &m).is_err());
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [mid])?;
    let failed = db.call("agentSession.restartResumable", &json!({}))?["failed"][0].clone();
    assert_eq!(failed["outcome"], "unconfirmed");
    assert_eq!(failed["retryable"], false);
    assert_eq!(failed["latestPrompt"], offer["latestPrompt"]);
    assert!(
        db.call("message.retry", &json!({"id":mid,"chat":cid}))
            .is_err()
    );
    assert_eq!(
        db.call("agentSession.restartResumableDismiss", &select)?["dismissed"],
        1
    );
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='failed'",
        [id]
    )?);
    Ok(())
}
#[test]
fn automatic_limits_and_replacement() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    interrupted(&lab, cid, true, false)?;
    interrupted(&lab, lab.b.s("chat"), false, false)?;
    interrupted(&lab, lab.c.s("chat"), true, true)?;
    let candidates = restart::snapshot(db)?;
    assert_eq!(candidates["sessions"].as_array().unwrap().len(), 3);
    let take = || db.tx(true, || restart::reserve(db, &V::Null, Some(0)));
    assert!(take()?.is_empty());
    db.call("agentSession.resumeWorkOnRestart", &json!({"enabled":true}))?;
    for i in 1..=3 {
        db.exec(
            "INSERT INTO restart_automatic VALUES(?,?,?)",
            params![format!("prior-{i}"), cid, now()],
        )?;
    }
    assert!(take()?.is_empty());
    db.exec("UPDATE restart_automatic SET acquired=0", [])?;
    assert_eq!(take()?[0]["chat"], cid);
    db.exec("UPDATE restart_offers SET taken=0", [])?;
    assert!(take()?.is_empty());
    db.exec("UPDATE chats SET session='different' WHERE id=?", [cid])?;
    assert_eq!(
        db.call("agentSession.restartResumable", &json!({}))?["sessions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(!db.has("SELECT 1 FROM restart_offers WHERE chat=?", [cid])?);
    db.exec("UPDATE restart_offers SET revision=2", [])?;
    db.call("agentSession.restartResumableDismiss", &json!({}))?;
    assert_eq!(
        db.one("SELECT count(*) AS n FROM restart_offers", [])?
            .n("n"),
        2
    );
    Ok(())
}

#[test]
fn questions_receipts_and_files() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    let msg = lab.post(&db.chat(cid)?, "質問")?;
    db.exec("UPDATE chats SET token='current' WHERE id=?", [cid])?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![msg["id"]],
    )?;
    let questions = prompts::questions(
        &json!([
            {"id":"first","question":"種類","options":[{"label":"青"},{"label":"赤"}],"isOther":true},
            {"id":"second","question":"数量","options":[{"id":"a","label":"一"},{"id":"b","label":"二"}],"multiSelect":true},
            {"id":"third","question":"備考","skippable":true}
        ]),
        "codex",
    )?;
    let file = db.root.join("回答.txt");
    fs::write(&file, "test")?;
    db.exec("INSERT INTO approvals(id,chat,message,questions,description,created) VALUES('pending',?,?,?,'質問',?)",
        params![cid,msg["id"],questions,now()])?;
    db.exec(
        "INSERT INTO prompt_receipts(prompt,generation) VALUES('pending','current')",
        [],
    )?;
    let request = json!({"sessionId":cid,"expectedRevision":1,"itemId":"pending","answers":[
        {"questionId":"second","optionIds":["a","b"]},{"questionId":"third","optionIds":[]},
        {"questionId":"first","optionIds":["o1"],"attachments":[file]}
    ]});
    let send = |p: &V| db.call("agentSession.respondToQuestion", p);
    for (key, value) in [
        ("questionId", json!("second")),
        ("optionIds", json!(["o3"])),
        ("optionIds", json!(["o1", "o2"])),
        ("attachments", json!(["relative"])),
        ("attachments", json!([file, file])),
        ("other", json!("自由文")),
    ] {
        let mut invalid = request.clone();
        invalid["answers"][2][key] = value;
        assert!(send(&invalid).is_err(), "{invalid}");
    }
    let mut invalid = request.clone();
    invalid["answers"][0]["other"] = json!("自由文");
    assert!(send(&invalid).is_err());
    db.exec("UPDATE chats SET token='other' WHERE id=?", [cid])?;
    assert!(
        send(&request)
            .unwrap_err()
            .to_string()
            .contains("promptOwnerEnded")
    );
    db.exec("UPDATE chats SET token='current' WHERE id=?", [cid])?;
    let receipt = send(&request)?;
    fs::remove_file(&file)?;
    assert_eq!(send(&request)?, receipt);
    let row = db.one("SELECT response FROM approvals WHERE id='pending'", [])?;
    let response: V = serde_json::from_str(row.s("response"))?;
    assert_eq!(
        response,
        json!([
            format!("青\n\nAttached file: {}", json!(file)),
            ["一", "二"],
            null
        ])
    );
    let mut stale = request.clone();
    stale["expectedRevision"] = json!(0);
    stale["answers"][0]["optionIds"] = json!(["b"]);
    assert!(
        send(&stale)
            .unwrap_err()
            .to_string()
            .contains("promptMoved")
    );
    let text = json!([{"id":"x","freeTextQuestionId":"x","skippable":true}]);
    assert!(
        prompts::answers(
            &text,
            &json!({"answers":[{"questionId":"x","optionIds":[]}]})
        )
        .is_err()
    );
    assert!(
        prompts::answers(
            &text,
            &json!({"answers":[{"questionId":"x","optionIds":[],"other":"語".repeat(21846)}]})
        )
        .is_err()
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn missing_database_target() -> Result<()> {
    let root = env::temp_dir().join(uid());
    fs::create_dir_all(&root)?;
    let original = root.join("lost");
    std::os::unix::fs::symlink(&original, root.join("bots.sqlite"))?;
    assert!(Store::open(&root).is_err());
    assert!(!original.exists());
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn automatic_cut_and_reopen() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let started = now();
    let writes = runtime::GroupWrites::new(db)?;
    let cid = lab.a.s("chat");
    interrupted(&lab, cid, true, false)?;
    let begin = restart::begin(db)?;
    restart::automatic(db, &writes, started, &begin)?;
    let next = Store::open(&db.root)?;
    next.call("agentSession.resumeWorkOnRestart", &json!({"enabled":true}))?;
    assert!(
        next.tx(true, || restart::reserve(&next, &V::Null, Some(started)))?
            .is_empty()
    );
    assert_eq!(
        next.call(
            "agentSession.restartLaunchSettled",
            &json!({"until":"taken"})
        )?["sessions"],
        json!([])
    );
    assert_eq!(
        next.call("agentSession.restartLaunchSettled", &json!({}))?["continuedSessionIds"],
        json!([])
    );
    assert_eq!(restart::snapshot(&next)?["sessions"][0]["sessionId"], cid);
    let second = lab.b.s("chat");
    interrupted(&lab, second, true, false)?;
    next.conn.execute_batch("CREATE TEMP TRIGGER block_auto BEFORE INSERT ON restart_automatic BEGIN SELECT RAISE(ABORT,'blocked'); END;")?;
    let begin = restart::begin(&next)?;
    assert!(restart::automatic(&next, &writes, started, &begin).is_err());
    next.conn.execute_batch("DROP TRIGGER block_auto")?;
    assert!(
        next.tx(true, || restart::reserve(&next, &V::Null, Some(started)))?
            .is_empty()
    );
    assert_eq!(
        next.tx(true, || restart::reserve(&next, &V::Null, None))?
            .len(),
        2
    );
    let third = lab.c.s("chat");
    interrupted(&lab, third, true, false)?;
    assert_eq!(
        next.tx(true, || restart::reserve(&next, &V::Null, Some(started)))?[0]["chat"],
        third
    );
    Ok(())
}

#[test]
fn steered_session_and_refusal() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    let mid = interrupted(&lab, cid, true, false)?;
    let steer = db.add(cid, "owner", "最後の追記", false, &V::Null)?;
    db.exec(
        "UPDATE messages SET delivery='sent',steer=1,reply_to=? WHERE id=?",
        params![mid, steer],
    )?;
    db.exec(
        "INSERT INTO turn_inputs VALUES(?,?,'steer')",
        params![mid, steer],
    )?;
    assert_eq!(
        restart::snapshot(db)?["sessions"][0]["latestPrompt"],
        "最後の追記"
    );
    let selected = json!({"sessionIds":[cid]});
    let first = db.tx(true, || restart::reserve(db, &selected, None))?;
    let next = db.tx(true, || restart::enqueue(db, &first[0]))?;
    db.exec("UPDATE chats SET token='next' WHERE id=?", [cid])?;
    let c = db.chat(cid)?;
    assert!(restart::check_session(db, &c, "another").is_err());
    restart::check_session(db, &c, "original")?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [next])?;
    let req = db.one("SELECT * FROM messages WHERE id=?", [next])?;
    restart::submit(db, &c, &req)?;
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [next])?;
    db.exec(
        "INSERT INTO timings(message,dispatch_failure) VALUES(?,'refused')",
        [next],
    )?;
    db.exec(
        "UPDATE restart_attempts SET writer='next' WHERE message=?",
        [next],
    )?;
    let db = &Store::open(&db.root)?;
    assert_eq!(db.chat(cid)?["session"], "original");
    let failed = db.call("agentSession.restartResumable", &json!({}))?;
    assert_eq!(failed["failed"][0]["outcome"], "refused");
    assert_eq!(failed["failed"][0]["retryable"], true);
    assert!(
        db.tx(true, || restart::reserve(db, &V::Null, None))?
            .is_empty()
    );
    assert_eq!(
        db.tx(true, || restart::reserve(db, &selected, None))?.len(),
        1
    );
    db.exec("UPDATE restart_offers SET revision=2 WHERE chat=?", [cid])?;
    interrupted(&lab, cid, true, false)?;
    assert_eq!(
        db.one(
            "SELECT message FROM restart_offers WHERE revision=2 AND chat=?",
            [cid]
        )?["message"],
        mid
    );
    Ok(())
}

#[test]
fn held_owner_and_mail() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    interrupted(&lab, cid, true, false)?;
    let owner = db.add(cid, "owner", "保留", true, &V::Null)?;
    db.exec(
        "INSERT OR REPLACE INTO queue_cards(message,paused) VALUES(?,'restart')",
        [owner],
    )?;
    db.add(cid, "peer", "連絡", true, &V::Null)?;
    assert!(!restart::wake_mail(db, cid, false)?);
    assert!(db.has("SELECT 1 FROM restart_offers WHERE chat=?", [cid])?);
    db.exec("DELETE FROM restart_offers WHERE chat=?", [cid])?;
    assert!(!restart::wake_mail(db, cid, false)?);
    db.exec("INSERT INTO settings VALUES('chat.idle/'||?,'old')", [cid])?;
    assert!(!restart::wake_mail(db, cid, true)?);
    assert!(restart::wake_mail(db, cid, false)?);
    Ok(())
}

#[test]
fn structured_prompt_and_actor() -> Result<()> {
    for method in [
        "agentSession.restartContinue",
        "agentSession.respondToQuestion",
        "approval.answer",
        "bots.sendRunAgain",
    ] {
        for field in [
            "plugin",
            "teammate",
            "shared",
            "localCaller",
            "agentId",
            "orchestrationCaller",
            "orchestrationCompatibilityEvidence",
        ] {
            let outer = json!({"method":method,(field):"x","params":{}});
            let inner = json!({"method":method,"params":{(field):"x"}});
            assert!(offers::frame_owner(&outer).is_err());
            assert!(offers::frame_owner(&inner).is_err());
        }
    }
    assert!(
        offers::frame_owner(&json!({"method":"orchestration.approvalAnswer","localCaller":"x"}))
            .is_ok()
    );
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    let msg = lab.post(&db.chat(cid)?, "判断")?;
    let q = json!([{"id":"q","freeTextQuestionId":"q","question":"選ぶ","options":[{"id":"o","label":"青 (Recommended)"}]}]);
    db.exec("INSERT INTO approvals(id,chat,message,questions,description,created) VALUES('q',?,?,?,'質問',?)",params![cid,msg["id"],q,now()])?;
    db.exec(
        "INSERT INTO approvals(id,chat,message,description,created) VALUES('a',?,?,'承認',?)",
        params![cid, msg["id"], now()],
    )?;
    let invalid = json!({"itemId":"a","optionId":"x","sessionId":cid,"expectedRevision":2});
    assert!(
        db.call("agentSession.respondToApproval", &invalid)
            .unwrap_err()
            .to_string()
            .contains("promptMoved")
    );
    let send = |p: &V| db.call("agentSession.respondToQuestion", p);
    let mut p = json!({"itemId":"q","expectedRevision":1,"sessionId":cid,"answers":["青"]});
    assert!(send(&p).is_err());
    let path = db.root.join("回答.txt");
    p["answers"] =
        json!([{"questionId":"q","optionIds":[],"attachments":[path],"other":"x".repeat(65536)}]);
    assert!(send(&p).unwrap_err().to_string().contains("optionRejected"));
    fs::write(&path, "ok")?;
    assert_eq!(
        prompts::answers(
            &q,
            &json!({"answers":[{"questionId":"q","optionIds":["o"],"attachments":[path]}]})
        )?,
        json!([format!("青\n\nAttached file: {}", json!(path))])
    );
    for (label, shown) in [
        ("青(recommended)", "青"),
        ("青  (Recommended) ", "青"),
        ("(Recommended)", "(Recommended)"),
    ] {
        let mut variants = q.clone();
        variants[0]["options"][0]["label"] = json!(label);
        assert_eq!(
            prompts::answers(
                &variants,
                &json!({"answers":[{"questionId":"q","optionIds":["o"],"attachments":[path]}]})
            )?,
            json!([format!("{shown}\n\nAttached file: {}", json!(path))])
        );
    }
    p["answers"] = V::Null;
    p["optionId"] = json!("o");
    let original = send(&p)?;
    p["optionId"] = V::Null;
    p["answers"] = json!([{"questionId":"q","optionIds":["o"],"attachments":[]}]);
    assert_eq!(send(&p)?, original);
    Ok(())
}

#[test]
fn seven_starts_and_receipt_order() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = db.bot(lab.a.s("bot"))?;
    let writes = runtime::GroupWrites::new(db)?;
    let mut held = Vec::new();
    for _ in 0..6 {
        held.push(restart::slot(db)?.unwrap());
    }
    assert!(restart::slot(db)?.is_none());
    drop(held);
    for n in 0..7 {
        let cid = db.new_chat(&bot, &format!("会話 {n}"), "chat", &V::Null)?;
        interrupted(&lab, &cid, true, false)?;
    }
    let expected = restart::snapshot(db)?["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.s("sessionId").to_owned())
        .collect::<Vec<_>>();
    let generation = restart::begin(db)?;
    db.call("agentSession.resumeWorkOnRestart", &json!({"enabled":true}))?;
    let p = json!({"generation":generation,"markers":null});
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let wake = |store: &Store, chat: &str, _: &runtime::GroupWrites| -> Result<()> {
        let index = expected.iter().position(|s| s == chat).unwrap();
        let taken = store.call(
            "agentSession.restartLaunchSettled",
            &json!({"until":"taken"}),
        )?;
        assert_eq!(taken["sessions"].as_array().unwrap().len(), 7);
        let refused = index == 3;
        store.tx(true,||{
            if !refused {
                let mid=store.one("SELECT message FROM restart_attempts WHERE chat=?",[chat])?.n("message");
                // Fake the provider handover. The first two receipts arrive
                // after all seven terminal launches, in reverse prompt order.
                store.exec("INSERT INTO provider_turns(message,chat,generation,host,pid,session,guard,settings)
                    VALUES(?,?,'fake','local',1,'original','guard','{}')",params![mid,chat])?;
                if index==5{
                    store.exec("UPDATE messages SET delivery='failed',finished=95,error='明示拒否' WHERE id=?",[mid])?;
                    store.exec("INSERT INTO timings(message,dispatch_failure) VALUES(?,'refused')",[mid])?;
                } else if index>1 {store.exec("UPDATE restart_attempts SET admitted=? WHERE message=?",params![100-index as i64,mid])?;}
            }
            if calls.fetch_add(1,std::sync::atomic::Ordering::SeqCst)==6 {
                store.exec("UPDATE restart_attempts SET admitted=CASE WHEN chat=?1 THEN 102 ELSE 101 END WHERE chat IN (?1,?2)",params![expected[0],expected[1]])?;
            }
            Ok(())
        })?;
        ensure!(!refused, "起動拒否");
        Ok(())
    };
    let out = restart::run_with(db, &p, Some(0), &writes, &wake)?;
    let resumed = out["resumed"].as_array().unwrap();
    let continued = out["continued"].as_array().unwrap();
    assert_eq!(
        resumed.iter().map(|r| r.s("sessionId")).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(resumed[3]["outcome"], "refused");
    assert_eq!(continued.len(), 7);
    assert_eq!(continued[0]["sessionId"], expected[6]);
    assert_eq!(continued[1]["sessionId"], expected[5]);
    assert_eq!(continued[1]["outcome"], "refused");
    assert_eq!(continued[2]["sessionId"], expected[4]);
    assert_eq!(continued[5]["sessionId"], expected[0]);
    assert_eq!(continued[6]["outcome"], "refused");
    Ok(())
}

#[test]
fn expired_queue_before_submission() -> Result<()> {
    let lab = Lab::new()?;
    let cid = lab.a.s("chat");
    let db = &lab.db;
    interrupted(&lab, cid, true, false)?;
    let selected = json!({"sessionIds":[cid]});
    let first = db.tx(true, || restart::reserve(db, &selected, None))?;
    let mid = db.tx(true, || restart::enqueue(db, &first[0]))?;
    db.exec(
        "UPDATE restart_offers SET taken=? WHERE chat=?",
        params![now() - 600001, cid],
    )?;
    let db = &Store::open(&db.root)?;
    let rows = db.call("agentSession.restartResumable", &json!({}))?;
    assert_eq!(rows["sessions"][0]["marker"], first[0]["marker"]);
    assert_eq!(rows["failed"], json!([]));
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='canceled'",
        [mid]
    )?);
    let second = db.tx(true, || restart::reserve(db, &selected, None))?;
    assert_ne!(second[0]["reserved"], first[0]["reserved"]);
    assert!(
        restart::verify(
            db,
            &db.chat(cid)?,
            &db.one("SELECT * FROM messages WHERE id=?", [mid])?
        )
        .is_err()
    );
    let fresh = db.tx(true, || restart::enqueue(db, &second[0]))?;
    db.exec(
        "UPDATE restart_attempts SET submitted=? WHERE message=?",
        params![now(), fresh],
    )?;
    db.exec("UPDATE restart_offers SET taken=0 WHERE chat=?", [cid])?;
    assert_eq!(
        db.call("agentSession.restartResumable", &json!({}))?["failed"][0]["retryable"],
        false
    );
    assert!(
        db.tx(true, || restart::reserve(db, &selected, None))?
            .is_empty()
    );
    Ok(())
}

#[test]
fn claude_mismatch_and_lost_reply() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    db.exec("UPDATE chats SET agent='claude' WHERE id=?", [cid])?;
    let mid = interrupted(&lab, cid, true, false)?;
    let writes = runtime::GroupWrites::new(db)?;
    let run = restart::run_with(
        db,
        &json!({"sessionIds":[cid]}),
        None,
        &writes,
        &|store, chat, _| {
            let next = store
                .one("SELECT message FROM restart_attempts WHERE chat=?", [chat])?
                .n("message");
            store.exec("UPDATE chats SET token='writer' WHERE id=?", [chat])?;
            store.exec("UPDATE messages SET delivery='running' WHERE id=?", [next])?;
            let c = store.chat(chat)?;
            restart::submit(
                store,
                &c,
                &store.one("SELECT * FROM messages WHERE id=?", [next])?,
            )?;
            let mut verified = false;
            let frame = json!({"type":"system","subtype":"init","session_id":"other"});
            if provider::claude_admission(&frame, Some(c.s("session")), &mut verified)? {
                restart::ownership::accepted(store, &c, next)?;
            }
            bail!("送信後の応答不明")
        },
    )?;
    assert_eq!(run["resumed"][0]["outcome"], "unconfirmed");
    assert_eq!(run["continued"][0]["outcome"], "unconfirmed");
    let reopened = Store::open(&db.root)?;
    assert_eq!(reopened.chat(cid)?["session"], "original");
    let offer = reopened.call("agentSession.restartResumable", &json!({}))?;
    assert_eq!(offer["failed"][0]["turnItemId"], mid.to_string());
    assert_eq!(
        offer["failed"][0]["latestPrompt"],
        "以前の依頼を二度実行しない"
    );
    assert_eq!(offer["failed"][0]["retryable"], false);
    let mut verified = false;
    assert!(
        provider::claude_admission(
            &json!({"type":"assistant"}),
            Some("original"),
            &mut verified
        )
        .is_err()
    );
    assert!(provider::claude_admission(
        &json!({"type":"system","subtype":"init","session_id":"original"}),
        Some("original"),
        &mut verified
    )?);
    Ok(())
}

#[test]
fn launch_taken_and_remaining() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = lab.a.s("chat");
    let b = lab.b.s("chat");
    let c = lab.c.s("chat");
    let start = now();
    for id in [a, b, c] {
        interrupted(&lab, id, true, id == b)?;
    }
    db.call("agentSession.resumeWorkOnRestart", &json!({"enabled":true}))?;
    let writes = runtime::GroupWrites::new(db)?;
    let generation = restart::begin(db)?;
    let result = restart::automatic_with(db, &writes, start, &generation, &|store, chat, _| {
        if chat == a {
            let next = store
                .one("SELECT message FROM restart_attempts WHERE chat=?", [chat])?
                .n("message");
            store.exec(
                "UPDATE restart_attempts SET submitted=? WHERE message=?",
                params![now(), next],
            )?;
            restart::ownership::accepted(store, &store.chat(chat)?, next)?;
            bail!("受付後に切断")
        }
        ensure!(chat == c, "回答待ちを起動しました");
        bail!("起動拒否")
    })?;
    let reopened = Store::open(&db.root)?;
    let launch = |p: V| reopened.call("agentSession.restartLaunchSettled", &p);
    let taken = launch(json!({"until":"taken"}))?;
    assert_eq!(taken["sessions"].as_array().unwrap().len(), 2);
    let settled = launch(json!({}))?;
    assert_eq!(settled["continuedSessionIds"], json!([a]));
    for state in [&result, &settled] {
        assert_eq!(state["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(state["sessions"][0]["sessionId"], b);
        assert_eq!(state["failed"][0]["sessionId"], c);
        assert_eq!(state["failed"][0]["outcome"], "refused");
    }
    let manual = reopened.call("agentSession.restartContinue", &json!({"sessionIds":[]}))?;
    assert_eq!(manual["sessions"], settled["sessions"]);
    assert_eq!(manual["failed"], settled["failed"]);
    let next = restart::begin(&reopened)?;
    restart::abandon(&reopened, &generation)?;
    assert!(reopened.has(
        "SELECT 1 FROM settings WHERE name='resume.settled' AND json_extract(value,'$.pending')=1",
        []
    )?);
    let waiting = Store::open(&db.root)?;
    thread::scope(|scope| -> Result<()> {
        let subscriber =
            scope.spawn(move || waiting.call("agentSession.restartLaunchSettled", &json!({})));
        writes.stop();
        assert!(runtime::recover_generation(&reopened, vec![], &writes, now(), next).is_err());
        let fresh = subscriber.join().unwrap()?;
        assert_eq!(fresh["continuedSessionIds"], json!([]));
        assert_eq!(fresh["launchFailed"], true);
        Ok(())
    })
}

#[test]
fn claude_denial_replays_without_another_turn() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    db.exec("UPDATE chats SET agent='claude' WHERE id=?", [cid])?;
    let mid = lab.post(&db.chat(cid)?, "確認")?.n("id");
    let created = now();
    db.exec(
        "INSERT INTO approvals(id,chat,message,description,created) VALUES('deny',?,?,'確認',?)",
        params![cid, mid, created],
    )?;
    let mut payload = json!({"id":"deny","kind":"approval","allow":false,"feedback":"先に確認してください",
        "expectedRevision":1,"expectedChat":cid,"expectedMessage":mid,"expectedCreated":created});
    let result = db.call("approval.answer", &payload)?;
    let reopened = Store::open(&db.root)?;
    assert_eq!(reopened.call("approval.answer", &payload)?, result);
    payload["feedback"] = json!("別の補足");
    assert!(reopened.call("approval.answer", &payload).is_err());
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM messages WHERE role='owner' AND chat=?",
            [cid]
        )?
        .n("n"),
        1
    );
    Ok(())
}

#[test]
fn composer_plan_restart_captures_choice_only_on_admission() -> Result<()> {
    for before in ["default","plan"] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let cid=lab.a.s("chat");
        db.exec("UPDATE bots SET agent='claude',permission='ask' WHERE id=?",[lab.a.s("bot")])?;
        db.exec("UPDATE chats SET agent='claude' WHERE id=?",[cid])?;
        let id=interrupted(&lab,cid,true,false)?;
        let later=if before=="plan" {"default"} else {"plan"};
        db.exec("UPDATE messages SET interaction_mode=? WHERE id=?",params![later,id])?;
        let offer=db.call("agentSession.restartResumable",&json!({}))?["sessions"][0].clone();
        let select=json!({"sessionIds":[cid],"markers":{(cid):offer["marker"]}});
        let first=db.tx(true,||restart::reserve(db,&select,None))?;
        db.exec("UPDATE chats SET plan_mode=?,plan_version=1 WHERE id=?",params![before,cid])?;
        let mid=db.tx(true,||restart::enqueue(db,&first[0]))?;
        db.exec("UPDATE chats SET plan_mode=?,plan_version=2 WHERE id=?",params![later,cid])?;
        let m=db.one("SELECT * FROM messages WHERE id=?",[mid])?;
        assert_eq!(m["interaction_mode"].as_str().unwrap_or("default"),before);
        let c=db.chat(cid)?;
        let settings=provider::settings(&c,&db.bot(c.s("bot"))?,&m);
        provider::claude_mode::validate(&c,&m,&settings)?;
        restart::verify(db,&c,&m)?;
    }
    Ok(())
}

#[test]
fn claude_mode_continuation_preserves_plan() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    db.exec("UPDATE bots SET agent='claude',permission='ask' WHERE id=?", [lab.a.s("bot")])?;
    db.exec("UPDATE chats SET agent='claude' WHERE id=?", [cid])?;
    let id = interrupted(&lab, cid, true, false)?;
    db.exec("UPDATE messages SET interaction_mode='plan' WHERE id=?", [id])?;
    let offer = db.call("agentSession.restartResumable", &json!({}))?["sessions"][0].clone();
    let select = json!({"sessionIds":[cid],"markers":{(cid):offer["marker"]}});
    let first = db.tx(true, || restart::reserve(db, &select, None))?;
    let mid = db.tx(true, || restart::enqueue(db, &first[0]))?;
    let reopened = Store::open(&db.root)?;
    let m = reopened.one("SELECT * FROM messages WHERE id=?", [mid])?;
    assert_eq!(m["purpose"], "continuation");
    assert_eq!(m["interaction_mode"], "plan");
    let c = reopened.chat(cid)?;
    let b = reopened.bot(c.s("bot"))?;
    provider::claude_mode::validate(&c,&m,&provider::settings(&c,&b,&m))?;
    Ok(())
}
