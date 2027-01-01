//! No listeners or subprocesses. Observe the commit before running effects.
use super::*;
fn change(db: &Store, op: &str, p: &V) -> Result<V> {
    db.tx(true, || rooms::change(db, op, p, &mut Effects::default()))
}

#[test]
fn room_steer_replays_recorded_modes_without_rerunning() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let room = seats[0].s("room");
    let post = |body: &str| change(db, "room.post", &json!({
        "room":room,"members":[lab.a["bot"],lab.b["bot"]],"body":body,"nonce":body,"steer":true
    }));
    let first = post("最初")?;
    let second = post("追送")?;
    let seat = &seats[1];
    let chat = seat.s("id");
    db.exec("UPDATE chats SET token=id WHERE id=?", [chat])?;
    let writes = runtime::GroupWrites::new(db)?;
    let claim = || turns::claim(db, Some(&writes), chat, chat, &mut false, &mut None);
    let (c, _, active) = claim()?.unwrap();
    assert_eq!(active["root"], first["message"]);
    let next = db.one("SELECT * FROM messages WHERE root=? AND chat=?", params![second["message"],chat])?;
    assert_eq!(next["role"], "copy");
    assert!(turns::group_steer_ready(db, &c, &active, &next)?);
    assert!(!turns::group_steer_ready(db, &seats[0], &active, &next)?);
    db.tx(true, || {
        db.exec("UPDATE messages SET steer=2 WHERE id=?", [next.n("id")])?;
        group::record::admit_delivery(db, room, &next, true)
    })?;
    let opened = Store::open(&db.root)?;
    assert_eq!(group::record::delivery_mode(&opened, room, &active, true)?, Some(false));
    assert_eq!(group::record::delivery_mode(&opened, room, &next, false)?, Some(true));
    assert!(group::record::delivery_mode(&opened, "other", &next, true).is_err());
    for field in ["body", "operation", "chat", "root", "attachments", "compact"] {
        let mut changed = next.clone();
        changed[field] = json!("changed");
        assert!(group::record::delivery_mode(&opened, room, &changed, false).is_err(), "{field}");
    }
    let frame = json!({"error":{"code":"agent_session_operation_conflict","details":{"reason":"operationIdReused"}}});
    let fail = |m: &V, frame: &V| db.tx(true, || turns::group_steer_failure(db, &c, m, Some(frame)));
    let mut stale = next.clone();
    stale["operation"] = first["turns"][1]["operationId"].clone();
    fail(&stale, &frame)?;
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND steer=2", [next.n("id")])?);
    fail(&next, &frame)?;
    fail(&next, &V::Null)?;
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [active.n("id")])?;
    assert!(claim()?.is_none());
    let again = change(&opened, "room.post", &json!({"room":room,"nonce":"追送","body":"追送","steer":false}))?;
    assert_eq!(again["message"], second["message"]);
    assert_eq!(again["turns"][1]["status"], "failed");
    assert_eq!(again["turns"][1]["dispatchFailure"], "refused");
    assert_eq!(again["turns"][0]["status"], "queued");
    assert_eq!(again["turns"][1]["operationId"], next["operation"]);
    db.exec("UPDATE messages SET delivery='queued' WHERE id=?", [next.n("id")])?;
    assert!(claim()?.is_none());
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='failed'", [next.n("id")])?);
    db.exec("UPDATE receipts SET result='unreadable' WHERE msg=? AND key='group.delivery'", [next.n("id")])?;
    assert!(post("追送").is_err());
    Ok(())
}

#[test]
fn room_steer_missing_receipt_is_not_replayed_after_reopen() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seat = lab.room()?.remove(0);
    let chat = seat.s("id");
    let post = |body: &str| change(db, "room.post", &json!({
        "room":seat["room"],"members":[seat["bot"]],"body":body,"steer":true
    }));
    let first = post("先行")?;
    let pending = post("追送")?;
    let after = post("次の依頼")?;
    db.exec("UPDATE chats SET token=id WHERE id=?", [chat])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [first.n("message")])?;
    let msg = |post: &V| db.one("SELECT * FROM messages WHERE id=?", [post.n("message")]);
    let active = msg(&first)?;
    let next = msg(&pending)?;
    assert!(turns::group_steer_ready(db, &seat, &active, &next)?);
    db.exec("UPDATE chats SET stopped=? WHERE id=?", params![first["message"],chat])?;
    assert!(!turns::group_steer_ready(db, &seat, &active, &next)?);
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [first.n("message")])?;
    db.exec("UPDATE messages SET steer=2 WHERE id=?", [pending.n("message")])?;
    group::record::admit_delivery(db, seat.s("room"), &next, true)?;
    let reopened = Store::open(&db.root)?;
    let writes = runtime::GroupWrites::new(&reopened)?;
    let claim = || turns::claim(&reopened, Some(&writes), chat, chat, &mut false, &mut None);
    assert!(claim()?.is_none());
    assert_eq!(claim()?.unwrap().2["id"], after["message"]);
    let saved = group::posted(&reopened, pending.n("message"))?;
    assert_eq!(saved["turns"][0]["status"], "failed");
    assert_eq!(saved["turns"][0]["dispatchFailure"], "unconfirmed");
    assert_eq!(saved["turns"][0]["operationId"], next["operation"]);
    Ok(())
}

#[test]
fn mixed_group_remote_and_local() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES('east','e','東京','abc','herdr-bots',0)",[])?;
    let remote = json!({"name":"東 開発","computer":"東京","botId":"r","chatSessionId":"home","environmentId":"east"});
    let g = change(
        db,
        "room.create",
        &json!({"name":"合同","members":[lab.a["bot"],lab.b["bot"]],"remoteBots":[remote]}),
    )?;
    let room = g.s("room");
    let post = json!({"room":room,"nonce":"one","revision":1,"body":" @everyone 確認 "});
    let first = change(db, "room.post", &post)?;
    assert_eq!(first["remoteAsks"].as_array().unwrap().len(), 1);
    assert_eq!(first["turns"].as_array().unwrap().len(), 2);
    let next = change(
        db,
        "room.post",
        &json!({"room":room,"nonce":"two","body":"@東 開発 確認"}),
    )?;
    assert_eq!(next["turns"], json!([]));
    assert_ne!(
        first["remoteAsks"][0]["requestId"],
        next["remoteAsks"][0]["requestId"]
    );
    let envelope: V = serde_json::from_str(
        db.one(
            "SELECT envelope FROM peer_questions WHERE post=?",
            params![next["message"]],
        )?
        .s("envelope"),
    )?;
    assert!(envelope.yes("homeOnceClosed") && envelope.s("body").contains("@everyone"));
    let address = peer::roster::address(&remote);
    db.exec(
        "UPDATE peer_questions SET state='failed',error='refused',finished=1 WHERE post=?",
        params![next["message"]],
    )?;
    change(
        db,
        "room.stop",
        &json!({"room":room,"revision":1,"bot":address}),
    )?;
    assert!(db.has("SELECT 1 FROM peer_questions WHERE post=? AND stopped=1 AND error='refused' AND finished=1",
        params![next["message"]])?);
    assert_eq!(change(db, "room.post", &post)?["message"], first["message"]);
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM peer_questions WHERE stopped=1",
            []
        )?
        .n("n"),
        2
    );
    db.exec(
        "UPDATE peer_questions SET answer='到着',finished=?,state='sent' WHERE post=?",
        params![now(), first["message"]],
    )?;
    assert_eq!(
        group::posted(db, first.n("message"))?["remoteAsks"][0]["reply"]["text"],
        "到着"
    );
    Ok(())
}

#[test]
fn room_remote_mask_keeps_instructions_and_urls() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES('east','e','東京','abc','herdr-bots',0)",[])?;
    let remote = ["Alpha", "Beta"].map(|name|json!({"name":name,"computer":"東京","botId":name,
        "chatSessionId":format!("home-{name}"),"environmentId":"east"}));
    let g = change(db, "room.create", &json!({"name":"合同","members":[lab.a["bot"],lab.b["bot"]],"remoteBots":remote}))?;
    let room = g.s("room");
    let path = db.root.join("only.png");
    fs::write(&path, b"\x89PNG\r\n\x1a\n_")?;
    let words = r#"https://example.test 外部へ出さず確認 /Users/Alice Smith/agent-session-attachments/00000000-0000-0000-0000-000000000000/photo.png
https://other.test 読み取りのみ C:\Users\Carol Smith\agent-session-attachments\abc\other.png [Image](orca-image:abc)
参照先は `C:\Users\Carol Smith\agent-session-attachments\abc\other.png`
保存先：C:\Users\Carol Smith\agent-session-attachments\abc\other.png
UUIDは `D:\Users\Carol Smith\agent-session-attachments\12345678-1234-1234-1234-123456789abc\other.png`
https://example.test/docs/attachments/readme.md 外部転送禁止 "C:\Users\Carol Smith\agent-session-attachments\abc\other.png"
https://example.test/docs/attachments/readme.md[Image](orca-image:abc) 転送しない
http://example.test/docs/attachments/readme.md 原文維持 `/Users/Alice Smith/attachments/other.png`"#;
    let first = change(db, "room.post", &json!({"room":room,"body":format!("@Alpha 履歴 {words}"),"attachments":[path]}))?;
    db.exec("UPDATE peer_questions SET answer=?,finished=?,state='sent' WHERE post=?",
        params![format!("回答 {words}"),now(),first["message"]])?;
    let second = change(db, "room.post", &json!({"room":room,"body":format!("@Beta 本文 {words}"),"attachments":[path]}))?;
    let saved = Store::open(&db.root)?.one("SELECT envelope FROM peer_questions WHERE post=?",params![second["message"]])?;
    let envelope: V = serde_json::from_str(saved.s("envelope"))?;
    let body = envelope.s("body");
    for prefix in ["履歴","回答","本文"] {
        assert!(body.contains(&format!("{prefix} https://example.test 外部へ出さず確認 [image]")),"{body}");
    }
    for expected in [
        "https://other.test 読み取りのみ [image]",
        "参照先は `[image]`",
        "保存先：[image]",
        "UUIDは `[image]`",
        "https://example.test/docs/attachments/readme.md 外部転送禁止",
        "https://example.test/docs/attachments/readme.md[image] 転送しない",
        "http://example.test/docs/attachments/readme.md 原文維持 `[image]`",
    ] {
        assert_eq!(body.matches(expected).count(),3,"{expected}: {body}");
    }
    assert!(body.contains("添付画像1枚は送信されません"));
    for leaked in ["C:", "D:", "Users", "Alice", "Carol", "Smith", "orca-image", "photo.png",
        "other.png", "only.png", "agent-session-attachments", "images", "00000000-", "12345678-"] {
        assert!(!saved.s("envelope").contains(leaked),"{leaked}: {body}");
    }
    Ok(())
}

#[test]
fn group_images_retry_discard() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let path = db.root.join("source-test.png");
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(2 * 1024 * 1024 + 7, 0);
    fs::write(&path, &bytes)?;
    let mut p = json!({"room":seats[0]["room"],"sessionId":seats[0]["id"],"revision":1,
        "expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,"nonce":Uuid::new_v4().to_string(),"attachments":[path]});
    let upload = |p: &V, stop: bool| {
        files::group_upload::transfer(p, |part| {
            assert!(!part.to_string().contains("source-test.png"));
            ensure!(!stop || part.n("part") != 1, "interrupted");
            db.call("room.upload", &part)
        })
    };
    let count =
        || -> Result<i64> { Ok(db.one("SELECT count(*) AS n FROM room_uploads", [])?.n("n")) };
    assert!(upload(&p, true).is_err());
    assert_eq!(count()?, 1);
    db.call("room.releaseImages", &p)?;
    assert_eq!(count()?, 0);
    let mut wrong = p.clone();
    wrong["sessionId"] = seats[1]["id"].clone();
    assert!(upload(&wrong, false).is_err());
    wrong = p.clone();
    wrong["expectedEnvironment"] = json!("other");
    assert!(upload(&wrong, false).is_err());
    assert!(upload(&p, true).is_err());
    db.exec("UPDATE room_uploads SET created=0", [])?;
    files::group_upload::expire(db)?;
    assert_eq!(count()?, 0);
    let saved = upload(&p, false)?;
    assert_eq!(saved, upload(&p, false)?);
    assert_eq!(count()?, 2);
    p["attachments"] = saved["attachments"].clone();
    p["groupUpload"] = json!(true);
    p["_pairedGroupImages"] = json!(true);
    let stored = PathBuf::from(p["attachments"][0].as_str().unwrap());
    p["members"] = json!(["retired"]);
    assert!(change(db, "room.post", &p).is_err());
    assert!(!stored.exists());
    assert_eq!(count()?, 2);
    fs::write(&stored, &bytes)?;
    assert!(change(db, "room.post", &p).is_err());
    assert_eq!(fs::read(&stored)?, bytes);
    fs::remove_file(&stored)?;
    p["members"] = V::Null;
    p["body"] = json!("@東 読んでください");
    let posted = change(db, "room.post", &p)?;
    assert_eq!(count()?, 0);
    assert_eq!(fs::read(p["attachments"][0].as_str().unwrap())?, bytes);
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM room_attachments WHERE post=?",
            params![posted["message"]]
        )?
        .n("n"),
        3
    );
    assert_eq!(change(db, "room.post", &p)?["message"], posted["message"]);
    Ok(())
}

#[test]
fn room_changed_seats_and_archived_details() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let room = seats[0].s("room");
    assert!(
        seats
            .iter()
            .all(|s| s.s("id").starts_with("bot-group-member-"))
    );
    let thread = db.call("room.thread", &json!({"room":room,"name":"子"}))?;
    let sub = thread.s("room");
    let post = json!({"room":room,"body":"@統括 確認","nonce":"first","groupId":room});
    let first = change(db, "room.post", &post)?;
    let read = json!({"room":room,"operationId":first["turns"][0]["operationId"],"groupId":room});
    let actor = db.one("SELECT id,chat FROM messages WHERE operation=?",params![read["operationId"]])?;
    crate::context::input::save(db,actor.s("chat"),actor.n("id"),&json!({"origin":"internal-only"}))?;
    let current = group::read(db, &read, true)?;
    assert!(!current["messages"].as_array().unwrap().is_empty());
    assert!(!current.to_string().contains("hostInput"));
    let second = change(
        db,
        "room.post",
        &json!({"room":sub,"threadId":sub,"groupId":room,"body":"@東 子"}),
    )?;
    assert!(second.n("sequence") > first.n("sequence"));
    let mut wrong = post.clone();
    wrong["threadId"] = json!(sub);
    assert!(change(db, "room.post", &wrong).is_err());
    assert!(
        change(
            db,
            "room.post",
            &json!({"room":room,"members":[lab.b["bot"]],"body":"@不明 確認"})
        )
        .is_err()
    );
    let edit =
        json!({"room":room,"name":"チーム","members":[lab.b["bot"],lab.c["bot"]],"revision":1});
    change(db, "room.update", &edit)?;
    assert!(change(db, "room.update", &edit).is_err());
    assert_eq!(
        db.one("SELECT mode FROM rooms WHERE id=?", [room])?["mode"],
        "mention"
    );
    assert!(change(db, "stop", &json!({"chat":seats[0]["id"]})).is_err());
    let frozen = group::read(db, &read, true)?;
    assert!(!frozen.to_string().contains("hostInput"));
    assert!(!frozen["items"].as_array().unwrap().is_empty());
    db.exec(
        "UPDATE messages SET body='退席後' WHERE id=?",
        params![first["message"]],
    )?;
    assert_eq!(group::read(db, &read, true)?["items"], frozen["items"]);
    assert!(group::posted(db, first.n("message"))?["turns"][0].yes("revoked"));
    Ok(())
}

#[test]
fn paused_member_stop_receipts_and_resume() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let room = seats[0].s("room");
    db.exec("UPDATE bots SET paused=1 WHERE id=?", params![lab.a["bot"]])?;
    let sent = change(
        db,
        "room.post",
        &json!({"room":room,"body":"@everyone 確認"}),
    )?;
    assert_eq!(sent["turns"][0]["status"], "failed");
    change(db, "room.post", &json!({"room":room,"body":"@東 /compact"}))?;
    let mut stop =
        json!({"room":room,"bot":seats[1]["bot"],"sessionId":seats[2]["id"],"revision":1});
    assert!(change(db, "room.stop", &stop).is_err());
    stop["sessionId"] = seats[1]["id"].clone();
    let result = change(db, "room.stop", &stop)?;
    let receipt = &result["results"][0]["value"];
    assert_eq!(receipt["returned"].as_array().unwrap().len(), 1);
    assert_eq!(receipt["withdrawn"].as_array().unwrap().len(), 1);
    assert!(change(db, "room.stop", &stop).is_err());
    let c = &seats[2];
    let m = db.one(
        "SELECT * FROM messages WHERE chat=? AND operation IS NOT NULL",
        [c.s("id")],
    )?;
    db.exec(
        "UPDATE messages SET delivery='sent',finished=? WHERE id=?",
        params![now(), m["id"]],
    )?;
    db.add(
        c.s("id"),
        "agent",
        "確認済み",
        false,
        &json!({"root":m["root"],"reply_to":m["id"]}),
    )?;
    for _ in 0..2 {
        db.tx(true, || group::record::recover(db, &mut Effects::default()))?;
    }
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM room_completions WHERE chat=? AND settled=1",
            [c.s("id")]
        )?
        .n("n"),
        1
    );
    assert_eq!(group::record::merged("one two", "two"), "one two");
    assert_eq!(group::record::merged("once", "one"), "once\n\none");
    Ok(())
}

#[test]
fn public_question_binds_the_current_prompt_to_one_answer_operation() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let seat = &seats[1];
    let room = seat.s("room");
    let post = change(db, "room.post", &json!({"room":room,"body":"@東 質問"}))?;
    let mid = post.n("message");
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    let m = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
    let ask = |seat: &V| {
        group::questions::ask(
            db,
            seat,
            &m,
            &json!({"question":"色は？","options":["赤","青"]}),
        )
    };
    assert!(ask(&seats[0]).is_err());
    let question = ask(seat)?;
    assert!(ask(seat).is_err());
    db.exec(
        "UPDATE messages SET delivery='sent',finished=? WHERE id=?",
        params![now(), mid],
    )?;
    let data = db.call("snapshot", &json!({"chat":seats[0]["id"],"roomPage":true}))?;
    assert_eq!(
        data["groupQuestions"][0]["promptKey"],
        question["promptKey"]
    );
    let mut p = json!({"room":room,"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,
        "answerQuestion":question,"nonce":Uuid::new_v4().to_string(),"body":"@西 青","revision":1});
    assert!(change(db, "room.post", &p).is_err());
    p["body"] = json!("@東 青");
    let answer = change(db, "room.post", &p)?;
    assert_eq!(change(db, "room.post", &p)?["message"], answer["message"]);
    assert!(db.has(
        "SELECT 1 FROM room_questions WHERE answered=? AND answer_operation=?",
        params![answer["message"], answer["turns"][0]["operationId"]]
    )?);
    assert!(group::questions::waiting(db, room)?.is_empty());
    p["nonce"] = json!(Uuid::new_v4().to_string());
    assert!(change(db, "room.post", &p).is_err());
    Ok(())
}

#[test]
fn retired_sender_cannot_deliver_queued_group_mail() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let sender = &seats[0];
    let receiver = &seats[1];
    let room = sender.s("room");
    let root = change(
        db,
        "room.post",
        &json!({"room":room,"body":"@統括 元の依頼"}),
    )?
    .n("message");
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [root])?;
    let m = db.one("SELECT * FROM messages WHERE id=?", [root])?;
    let receipt = rooms::handoff(
        db,
        sender,
        &m,
        &json!({"target":"東","body":"個別の質問","purpose":"question"}),
        &mut Effects::default(),
    )?;
    let pending = db.one(
        "SELECT * FROM messages WHERE id=?",
        params![receipt["message"]],
    )?;
    assert!(group::inbox::active(db, receiver, &pending)?);
    assert_eq!(
        group::inbox::instruction(db, receiver, &pending)?.unwrap()["body"],
        "@統括 元の依頼"
    );
    db.exec(
        "UPDATE chats SET stopped=? WHERE id=?",
        params![root, sender["id"]],
    )?;
    assert!(!group::inbox::active(db, receiver, &pending)?);
    db.exec(
        "UPDATE chats SET stopped=0,closed=1 WHERE id=?",
        params![sender["id"]],
    )?;
    assert!(!group::inbox::active(db, receiver, &pending)?);
    Ok(())
}

#[test]
fn group_permissions_roll_back_home_and_seats_together() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let folders = || -> Result<_> { Ok(fs::read_dir(db.root.join("bots"))?.count()) };
    let before = folders()?;
    db.conn.execute_batch("CREATE TRIGGER refuse_room_home BEFORE UPDATE OF home ON rooms BEGIN SELECT RAISE(ABORT,'refused'); END;")?;
    assert!(lab.room().is_err());
    assert_eq!(before, folders()?);
    assert!(!db.has("SELECT 1 FROM room_seat_modes", [])?);
    db.conn.execute_batch("DROP TRIGGER refuse_room_home")?;
    let seats = lab.room()?;
    for seat in seats {
        let mode = db.one("SELECT * FROM room_seat_modes WHERE chat=?", [seat.s("id")])?;
        assert_eq!(mode["agent"], seat["agent"]);
        assert_eq!(
            mode["permission"],
            provider::settings(&seat, &db.bot(seat.s("bot"))?, &V::Null)["permission"]
        );
    }
    Ok(())
}

#[test]
fn paired_device_cannot_modify_remote_roster_or_relay_paths() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let origin = servers::identity(db)?;
    assert!(call_owner(db, "bots.groups.list", json!({"teammate":true})).is_err());
    let frame = |method: &str| json!({"method":method,"destination":origin,"params":{"expectedRoot":db.root,"expectedEnvironment":origin}});
    for method in [
        "room.create",
        "room.update",
        "bots.groups.create",
        "bots.groups.update",
    ] {
        let mut request = frame(method);
        request["params"]["remoteBots"] = json!([]);
        assert!(rpc::machines::prepare_incoming(db, &mut request).is_err());
    }
    let mut post = frame("room.post");
    post["params"]["teammate"] = json!(true);
    assert!(rpc::machines::prepare_incoming(db, &mut post).is_err());
    assert!(rpc::machines::prepare_incoming(db, &mut frame("room.sendImages")).is_err());
    let mut outcome = frame("bots.request.outcome");
    outcome["params"]["agent"] = json!("codex");
    assert!(rpc::machines::prepare_incoming(db, &mut outcome).is_err());
    Ok(())
}

#[test]
fn room_remote_owner_and_command_targets() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let c = db.chat(lab.a.s("chat"))?;
    let to = db.chat(lab.b.s("chat"))?;
    for (purpose, joined, expected) in [
        ("", false, "owner"),
        ("remote", false, "unknown"),
        ("", true, "unknown"),
    ] {
        let id = db.add(
            c.s("id"),
            "owner",
            "原文",
            true,
            &json!({"purpose":purpose}),
        )?;
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [id])?;
        if joined {
            let mid = db.add(
                c.s("id"),
                "owner",
                "質問",
                false,
                &json!({"purpose":"remote"}),
            )?;
            db.exec(
                "INSERT INTO turn_inputs VALUES(?,?,'steer')",
                params![id, mid],
            )?;
        }
        let m = db.one("SELECT * FROM messages WHERE id=?", [id])?;
        let r = rooms::deliver(
            db,
            &c,
            &m,
            &json!({"purpose":"question","body":"担当へ"}),
            &to,
            &mut Effects::default(),
        )?;
        assert_eq!(
            db.one(
                "SELECT requesters FROM mail_requests WHERE message=?",
                params![r["message"]]
            )?["requesters"],
            json!([expected]).to_string()
        );
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [id])?;
    }
    let seats = lab.room()?;
    let room = seats[0].s("room");
    db.exec("UPDATE rooms SET mode='all' WHERE id=?", [room])?;
    for body in ["/compact", "@西 /compact @統括", "@東\t, /compact"] {
        let line = change(
            db,
            "room.post",
            &json!({"room":room,"members":[lab.b["bot"]],"body":body}),
        )?;
        assert_eq!(line["turns"].as_array().unwrap().len(), 1);
        assert_eq!(line["turns"][0]["sessionId"], seats[1]["id"]);
        let saved = db.one("SELECT body,compact FROM messages WHERE id=?",params![line["message"]])?;
        assert_eq!(saved.s("body"), body);
        assert!(!saved["compact"].is_null());
    }
    for body in ["/help", "/goal X"] {
        assert!(change(db, "room.post", &json!({"room":room,"body":body})).is_err());
    }
    for body in [", /compact", "@東\n    /compact", "/tmp/file"] {
        let line = change(db, "room.post", &json!({"room":room,"body":body}))?;
        assert!(
            db.one(
                "SELECT compact FROM messages WHERE id=?",
                params![line["message"]]
            )?["compact"]
                .is_null()
        );
    }
    let path = db.root.join("only.png");
    fs::write(&path, b"\x89PNG\r\n\x1a\n_")?;
    for n in 1..=2 {
        let saved = change(
            db,
            "room.post",
            &json!({"room":room,"body":format!("[Image #{n}] @不明 本文"),"attachments":[path]}),
        );
        if n == 1 {
            assert!(saved.is_err());
        } else {
            saved?;
        }
    }
    Ok(())
}

#[test]
fn room_wake_and_stop_failures_are_scoped() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let c = &seats[0];
    let room = c.s("room");
    let post = change(
        db,
        "room.post",
        &json!({"room":room,"body":"@everyone 原文"}),
    )?;
    let p = json!({"chat":c["id"],"message":post["message"],"room":room,"revision":1,
                 "bot":c["bot"],"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    rooms::resume_target(db, &p)?;
    for key in [
        "expectedRoot",
        "expectedEnvironment",
        "room",
        "revision",
        "chat",
        "message",
        "bot",
    ] {
        let mut stale = p.clone();
        stale[key] = json!("other");
        assert!(change(db, "wake", &stale).is_err(), "{key}");
    }
    assert!(change(db, "wake", &json!({"chat":c["id"]})).is_err());
    let mut fx = Effects::default();
    let mut result = db.tx(true, || {
        rooms::change(db, "room.stop", &json!({"room":room,"revision":1}), &mut fx)
    })?;
    let mut attempts = 0;
    let errors = runtime::stop_room(&mut fx, &mut result, |seat| {
        attempts += 1;
        ensure!(seat["id"] != seats[1]["id"], "終了失敗");
        Ok(())
    });
    assert_eq!((errors.len(), attempts), (1, 3));
    assert_eq!(result["results"][1]["ok"], false);
    assert_eq!(result["results"][0]["ok"], true);
    assert!(rooms::resume_target(db, &p).is_err());
    let mut stale = p.clone();
    stale["revision"] = json!(2);
    assert!(rooms::resume_target(db, &stale).is_err());
    change(
        db,
        "room.post",
        &json!({"room":room,"body":"@統括 /compact"}),
    )?;
    fs::rename(db.root.join("updates"), db.root.join("updates-saved"))?;
    fs::write(db.root.join("updates"), b"blocked")?;
    let stopped = db.call(
        "room.stop",
        &json!({"room":room,"revision":2,"bot":c["bot"],"sessionId":c["id"]}),
    )?;
    assert_eq!(
        stopped["results"][0]["value"]["withdrawn"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(stopped["errors"].to_string().contains("更新を通知"));
    Ok(())
}

#[test]
fn room_discard_while_verifying_target() -> Result<()> {
    use files::group_upload::{interrupt, register, send_registered};
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let path = db.root.join("before-probe.png");
    fs::write(&path, b"\x89PNG\r\n\x1a\n_")?;
    let mut p = json!({"room":seats[0]["room"],"sessionId":seats[0]["id"],"revision":1,
        "expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,
        "attempt":Uuid::new_v4().to_string(),"nonce":Uuid::new_v4().to_string(),"attachments":[path]});
    // The original identity probe is pending. The release probe fails, so
    // no release reaches the receiving database before the first probe returns.
    let waiting = register(&p)?;
    assert!(register(&p).is_err());
    interrupt(&p);
    let mut sent = 0;
    let result = send_registered(waiting, |part| {
        sent += 1;
        db.call("room.upload", &part)
    });
    assert!(result.unwrap_err().to_string().contains("取り消し"));
    assert_eq!(sent, 0);
    assert!(!db.has("SELECT 1 FROM room_uploads", [])?);
    assert!(!db.has("SELECT 1 FROM room_upload_attempts", [])?);
    assert!(!db.has("SELECT 1 FROM messages WHERE nonce=?", params![p["nonce"]])?);

    let old = p.clone();
    p["attempt"] = json!(Uuid::new_v4().to_string());
    let retry = register(&p)?;
    interrupt(&old);
    let mut late = V::Null;
    let saved = send_registered(retry, |part| {
        assert_eq!(part["attempt"], p["attempt"]);
        late = part.clone();
        db.call("room.upload", &part)
    })?;
    db.call("room.releaseImages", &old)?;
    late["attempt"] = old["attempt"].clone();
    assert!(db.call("room.upload", &late).is_err());
    p["attachments"] = saved["attachments"].clone();
    p["groupUpload"] = json!(true);
    p["_pairedGroupImages"] = json!(true);
    p["body"] = json!("@統括 確認");
    change(db, "room.post", &p)?;
    assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE nonce=?", params![p["nonce"]])?.n("n"), 1);
    Ok(())
}

#[test]
fn room_upload_cancellation_fences_late_parts() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let path = db.root.join("test.png");
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(2 * 1024 * 1024 + 9, 0);
    fs::write(&path, bytes)?;
    let mut p = json!({"room":seats[0]["room"],"sessionId":seats[0]["id"],"revision":1,
        "expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,
        "attempt":Uuid::new_v4().to_string(),"nonce":Uuid::new_v4().to_string(),"attachments":[path]});
    let mut count = 0;
    let mut late = V::Null;
    assert!(
        files::group_upload::transfer(&p, |part| {
            let r = db.call("room.upload", &part)?;
            if part["part"].is_number() {
                count += 1;
                late = part.clone();
                files::group_upload::interrupt(&p);
                db.call("room.releaseImages", &p)?;
            }
            Ok(r)
        })
        .is_err()
    );
    assert_eq!(count, 1);
    assert!(Store::open(&db.root)?.call("room.upload", &late).is_err());
    assert!(!db.has("SELECT 1 FROM room_uploads", [])?);
    let old = p.clone();
    p["attempt"] = json!(Uuid::new_v4().to_string());
    assert!(
        files::group_upload::transfer(&p, |part| {
            if part["part"] == 1 {
                db.exec(
                    "INSERT INTO settings(name,value) VALUES('mods/off/bots','1')",
                    [],
                )?;
            }
            db.call("room.upload", &part)
        })
        .is_err()
    );
    db.call("room.releaseImages", &p)?;
    assert!(!db.has("SELECT 1 FROM room_uploads", [])?);
    db.exec("DELETE FROM settings WHERE name='mods/off/bots'", [])?;
    p["attempt"] = json!(Uuid::new_v4().to_string());
    let saved = files::group_upload::transfer(&p, |part| db.call("room.upload", &part))?;
    db.call("room.releaseImages", &old)?;
    assert!(db.call("room.upload", &late).is_err());
    let mut post = p.clone();
    post["attachments"] = saved["attachments"].clone();
    post["groupUpload"] = json!(true);
    post["_pairedGroupImages"] = json!(true);
    post["body"] = json!("@統括 確認");
    change(db, "room.post", &post)?;
    fs::remove_file(path)?;
    assert_eq!(
        files::group_upload::transfer(&p, |part| db.call("room.upload", &part))?,
        saved
    );
    Ok(())
}

#[test]
fn woken_group_completion_survives_a_failed_save() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let seat = &seats[0];
    let room = seat.s("room");
    let post=change(db,"room.post",&json!({"room":room,"members":[seat["bot"]],"body":"元の依頼"}))?;
    let mid=post["turns"][0].n("id");
    db.exec("UPDATE messages SET delivery='sent',finished=? WHERE id=?",params![now(),mid])?;
    let source = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
    let end=json!({"origin":mid,"originOperation":source["operation"],"memberOpened":true,
        "itemId":"done","completed":true,"text":"終了 @東 確認","started":87,"ended":320});
    let key = group::woken::remember(db,&db.chat(seat.s("id"))?,&end)?;
    db.conn.execute_batch("CREATE TRIGGER fail_wake BEFORE UPDATE OF operation ON messages
        WHEN new.purpose='woken' BEGIN SELECT RAISE(ABORT,'write failed'); END;")?;
    let mut fx=Effects::default();
    assert!(group::woken::settle(db,&key,None,&mut fx).is_err());
    assert!(db.has("SELECT 1 FROM settings WHERE name=?",[&key])?);
    assert!(!db.has("SELECT 1 FROM messages WHERE purpose='woken'",[])?);
    db.conn.execute_batch("DROP TRIGGER fail_wake;
        CREATE TRIGGER fail_handoff BEFORE INSERT ON messages
        WHEN new.purpose='mention' BEGIN SELECT RAISE(ABORT,'handoff failed'); END;")?;
    assert!(group::woken::settle(db,&key,None,&mut fx).is_err());
    assert!(fx.wake.is_empty());
    let one=db.one("SELECT id,root FROM messages WHERE purpose='woken'",[])?;
    assert_eq!(one["root"],source["root"]);
    let row=group::posted(db,one.n("id"))?;
    assert_eq!(row["id"],format!("woken:{}:done",seat.s("id")));
    assert_eq!(row["text"],"");
    assert_eq!(row["turns"][0]["reply"],end["text"]);
    assert_eq!(row["turns"][0]["durationMs"],233);
    assert_eq!(row["turns"][0]["mailbox"],true);
    assert_eq!(row["turns"][0]["outcome"],"success");
    assert_eq!(group::profile(db,room)?["latest"]["text"],end["text"]);
    db.conn.execute_batch("DROP TRIGGER fail_handoff")?;
    group::record::recover(db,&mut fx)?;
    assert_eq!(fx.wake,[seats[1].s("id")]);
    assert!(!db.has("SELECT 1 FROM settings WHERE name=?",[&key])?);
    group::woken::remember(db,&db.chat(seat.s("id"))?,&end)?;
    group::record::recover(db,&mut fx)?;
    assert_eq!(fx.wake.len(),1);
    assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE purpose='woken'",[])?.n("n"),1);
    for (key,val) in [("text",json!("NO_REPLY")),("originOperation",json!("lost")),("origin",json!(0))] {
        let mut invalid=end.clone();
        invalid["itemId"]=json!(key);
        invalid[key]=val;
        group::woken::remember(db,&db.chat(seat.s("id"))?,&invalid)?;
    }
    group::record::recover(db,&mut fx)?;
    let mut other=end.clone();
    other["itemId"]=json!("stopped");
    group::woken::remember(db,&db.chat(seat.s("id"))?,&other)?;
    db.exec("UPDATE chats SET stopped=? WHERE id=?",params![source["root"],seat["id"]])?;
    group::record::recover(db,&mut fx)?;
    assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE purpose='woken'",[])?.n("n"),1);
    Ok(())
}
