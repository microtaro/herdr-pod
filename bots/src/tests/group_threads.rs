use super::*;

fn thread_room(lab: &Lab) -> Result<V> {
    lab.db.call("room.create", &json!({"name":"班","mode":"mention","members":[lab.a["bot"],lab.b["bot"]]}))
}

fn owner_posts(db: &Store, chat: &str, start: i64, end: i64) -> Result<()> {
    for seq in start..=end {
        db.exec("INSERT INTO messages(chat,role,body,created,delivery,sequence) VALUES(?,'owner','投稿',?,'saved',?)",
            params![chat, now(), seq])?;
    }
    Ok(())
}

fn large_replies(db: &Store, room: &str, chat: &str, count: i64) -> Result<()> {
    db.tx(true, || {
        let reply = "返".repeat(4000);
        for seq in 1..=count {
            let report = db.add(chat, "report", "非公開分だけにある報告", false, &V::Null)?;
            db.exec("UPDATE messages SET sequence=?,operation=? WHERE id=?", params![seq,uid(),report])?;
            db.add(chat, "agent", &reply, false, &json!({"reply_to":report}))?;
            db.exec("INSERT INTO room_replies(message,room,anchor,completed) VALUES(?,?,?,?)", params![report,room,count+1,now()])?;
        }
        owner_posts(db, chat, count + 1, count + 40)
    })
}

#[test]
fn group_threads_append_with_fresh_seats_and_rename_without_a_revision_change() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = thread_room(&lab)?;
    let parent = group.s("room");
    let first = call_owner(db, "bots.groups.newThread", json!({"groupId":parent,"openTab":false}))?;
    let second = call_owner(db, "bots.groups.newThread", json!({"groupId":parent,"openTab":true}))?;
    assert!(first.s("threadId").starts_with("bot-group-thread-"));
    assert!(second.s("threadId").starts_with("bot-group-thread-"));
    assert!(first.get("open").is_none());
    assert_eq!(second["open"]["chat"], second["chat"]);
    let seats = rooms::members(db, parent)?;
    for child in [&first, &second] {
        let members = rooms::members(db, child.s("threadId"))?;
        assert_eq!(members.len(), seats.len());
        assert!(members.iter().zip(&seats).all(|(a, b)| a["bot"] == b["bot"] && a["id"] != b["id"]));
    }
    // The saved order still appends the second thread if the clock went back.
    db.exec("UPDATE rooms SET created=0 WHERE id=?", [second.s("threadId")])?;
    let second_id = second.s("threadId");
    let rename = |title| call_owner(db, "bots.groups.renameThread", json!({"groupId":parent,"threadId":second_id,"title":title}));
    let renamed = rename(" \n新しい\t 議題　 ".to_owned())?;
    assert_eq!(renamed["group"]["threads"][0]["id"], first["threadId"]);
    assert_eq!(renamed["group"]["threads"][1]["title"], "新しい 議題");
    assert_eq!(renamed["group"]["revision"], 1);
    assert!(rooms::members(db, second_id)?.iter().all(|member| member["title"] == "新しい 議題"));
    assert!(rename(format!("{}末尾", " ".repeat(320))).is_err());
    assert!(rename("\0".to_owned()).is_err());
    assert_eq!(rename(format!("{}🐋", "あ".repeat(79)))?["group"]["threads"][1]["title"], "あ".repeat(79));
    assert_eq!(rename("あ".repeat(80))?["group"]["threads"][1]["title"], "あ".repeat(80));
    let other = thread_room(&lab)?;
    assert!(call_owner(db, "bots.groups.renameThread", json!({"groupId":other["room"],"threadId":second_id,"title":"別の班"})).is_err());
    let before = group::profile(db, parent)?;
    for wrong in [json!({"groupId":second_id,"title":"対象は親が必要"}),
        json!({"groupId":second_id,"threadId":12,"title":"対象は親が必要"}),
        json!({"groupId":parent,"threadId":12,"title":"対象は文字列が必要"}),
        json!({"groupId":parent,"title":"対象が必要"})] {
        assert!(call_owner(db, "bots.groups.renameThread", wrong).is_err());
    }
    assert!(call_owner(db, "bots.groups.newThread", json!({"groupId":second_id})).is_err());
    assert!(call_owner(db, "bots.groups.newThread", json!({"groupId":parent,"threadId":second_id})).is_err());
    assert_eq!(group::profile(db, parent)?, before);
    db.exec("CREATE TRIGGER refuse_tab BEFORE INSERT ON settings WHEN NEW.name='ui.open'
        BEGIN SELECT RAISE(FAIL, '表示要求を拒否'); END", [])?;
    let saved = call_owner(db, "bots.groups.newThread", json!({"groupId":parent,"openTab":true}))?;
    assert!(saved.get("open").is_none());
    assert!(saved["warnings"][0].as_str().unwrap().contains("タブを開けませんでした"));
    assert_eq!(rooms::members(db, saved.s("threadId"))?.len(), seats.len());
    Ok(())
}

#[test]
fn group_threads_title_first_normal_post_with_one_line_or_image_name() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = thread_room(&lab)?;
    let thread = || call_owner(db, "bots.groups.newThread", json!({"groupId":group["room"]}));
    let read = |room: &V| db.one("SELECT * FROM rooms WHERE id=?", [room.s("threadId")]);
    let one = thread()?;
    db.tx(true, || rooms::change(db, "room.post",
        &json!({"room":one["threadId"],"body":"/compact","members":[lab.a["bot"]]}),
        &mut Effects::default()))?;
    assert!(read(&one)?.yes("untitled"));
    db.call("room.post", &json!({"room":one["threadId"],"body":"論点\n　\t決定事項"}))?;
    db.call("room.post", &json!({"room":one["threadId"],"body":"次の投稿"}))?;
    assert_eq!(read(&one)?["name"], "論点 決定事項");
    let image = db.root.join("調査.webp");
    fs::copy(assets(false).join("faces/A1.webp"), &image)?;
    let two = thread()?;
    let post = json!({"room":two["threadId"],"body":format!("添付ファイル  {}", image.display()),"attachments":[image],
        "expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,"nonce":"image-first"});
    let original = read(&two)?;
    let seats = rooms::members(db, two.s("threadId"))?;
    let attached_before = fs::read_dir(db.root.join("attachments")).map_or(0, |files| files.count());
    for (key, expected) in [("expectedEnvironment","接続先が変更"), ("expectedRoot","保存先が変更")] {
        let mut wrong = post.clone();
        wrong[key] = json!("別の保存先");
        assert!(db.call("room.post", &wrong).unwrap_err().to_string().contains(expected));
        assert_eq!(read(&two)?, original);
        assert_eq!(rooms::members(db, two.s("threadId"))?, seats);
        assert!(!db.has("SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat WHERE c.room=?", [two.s("threadId")])?);
        assert_eq!(fs::read_dir(db.root.join("attachments")).map_or(0, |files| files.count()), attached_before);
    }
    db.call("room.post", &post)?;
    assert_eq!(read(&two)?["name"], "調査.webp");
    let mut wrong_retry = post;
    wrong_retry["expectedRoot"] = json!("別の保存先");
    assert!(db.call("room.post", &wrong_retry).unwrap_err().to_string().contains("保存先が変更"));
    let three = thread()?;
    db.call("room.post", &json!({"room":three["threadId"],"body":"[Image #1] [Image #2]","attachments":[image,image]}))?;
    assert_eq!(read(&three)?["name"], "2 images");
    Ok(())
}

#[test]
fn group_threads_earlier_page_uses_only_the_bound_room_and_current_seat() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = thread_room(&lab)?;
    let child = call_owner(db, "bots.groups.newThread", json!({"groupId":group["room"]}))?;
    for seq in 1..=45 {
        db.exec("INSERT INTO messages(chat,role,body,created,delivery,sequence) VALUES(?,'owner',?,?,'saved',?)",
            params![child["chat"], format!("投稿{seq}"), now(), seq])?;
    }
    let latest = db.call("snapshot", &json!({"chat":child["chat"],"roomPage":true}))?;
    let first = &latest["messages"][0];
    assert_eq!(first["roomSequence"], 6);
    let args = json!({"roomEarlier":true,"before":first["olderThan"],"room":child["threadId"],"chat":child["chat"],
        "expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root});
    let previous = db.call("snapshot", &args)?;
    assert_eq!(previous["before"], -6);
    assert_eq!(previous["messages"].as_array().unwrap().len(), 5);
    assert_eq!(previous["messages"][4]["roomSequence"], 5);
    assert!(previous.get("approvals").is_none());
    for (key, value) in [("room", group["room"].clone()), ("chat", group["chat"].clone()),
        ("expectedRoot", json!("別の保存先")), ("expectedEnvironment", json!("別の実行先"))] {
        let mut invalid = args.clone();
        invalid[key] = value;
        assert!(db.call("snapshot", &invalid).is_err());
    }
    db.exec("UPDATE chats SET closed=1 WHERE id=?", [child.s("chat")])?;
    assert!(db.call("snapshot", &args).is_err());
    Ok(())
}

#[test]
fn group_threads_reply_cursor_reads_multiple_batches_for_retained_history() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = thread_room(&lab)?;
    let rid = group.s("room");
    let chat = group.s("chat");
    for seq in 1..=41 {
        let report = db.add(chat, "report", "非公開の報告", false, &V::Null)?;
        db.exec("UPDATE messages SET sequence=?,operation=? WHERE id=?", params![seq, uid(), report])?;
        db.add(chat, "agent", "公開の応答", false, &json!({"reply_to":report}))?;
        db.exec("INSERT INTO room_replies(message,room,anchor,completed) VALUES(?,?,42,?)", params![report,rid,now()])?;
    }
    for seq in 42..=86 {
        db.exec("INSERT INTO messages(chat,role,body,created,delivery,sequence) VALUES(?,'owner','投稿',?,'saved',?)",
            params![chat,now(),seq])?;
    }
    let args = json!({"chat":chat,"roomPage":true,"roomReplies":{"room":rid,"root":db.root,"environment":servers::identity(db)?,
        "revision":1,"after":0,"start":1,"last":85}});
    let data = db.call("snapshot", &args)?;
    let messages = data["messages"].as_array().unwrap();
    assert_eq!(messages.iter().filter(|row| row.yes("retainedRoomReply")).count(), 41);
    assert!(messages.iter().filter(|row| row.yes("retainedRoomReply")).all(|row| row["roomSequence"] == 42 && row["body"] == "公開の応答"));
    assert_eq!(messages.iter().find(|row| row.yes("roomPage")).unwrap()["roomReplyCursor"], 41);
    let mut wrong = args.clone();
    wrong["roomReplies"]["environment"] = json!("別の実行先");
    assert_eq!(db.call("snapshot", &wrong)?["messages"].as_array().unwrap().len(), 40);
    let mut current = args;
    current["roomReplies"]["after"] = json!(41);
    assert_eq!(db.call("snapshot", &current)?["messages"].as_array().unwrap().len(), 40);
    Ok(())
}

#[test]
fn group_threads_large_replies_continue_for_recent_and_earlier_pages() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = thread_room(&lab)?;
    let rid = group.s("room");
    let chat = group.s("chat");
    large_replies(db, rid, chat, 800)?;
    for earlier in [false, true] {
        if earlier { owner_posts(db, chat, 841, 880)?; }
        let binding = json!({"chat":chat,"room":rid,"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
        let mut args = binding.clone();
        args["roomPage"] = json!(true);
        if earlier {
            args["roomEarlier"] = json!(true);
            args["before"] = json!(-841);
        }
        let mut page = db.call("snapshot", &args)?;
        let mut replies = std::collections::HashSet::new();
        let mut frames = 0;
        loop {
            let encoded = serde_json::to_vec(&page)?;
            assert!(encoded.len() < 8 * 1024 * 1024);
            assert!(!String::from_utf8(encoded)?.contains("非公開分だけにある報告"));
            for row in page["messages"].as_array().unwrap().iter().filter(|row| row["role"] == "agent") {
                assert_eq!(row["roomSequence"], 801);
                assert!(replies.insert(row.s("turnId").to_owned()));
            }
            frames += 1;
            if page["roomReplyNext"].is_null() { break; }
            assert!(frames < 64);
            args = binding.clone();
            args["roomReplyPage"] = page["roomReplyNext"].clone();
            page = db.call("snapshot", &args)?;
        }
        assert!(frames > 2);
        assert_eq!(replies.len(), 800);
    }
    Ok(())
}

#[test]
fn group_threads_closed_snapshot_preserves_membership_without_paginating_old_replies() -> Result<()> {
    for delete in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let group = thread_room(&lab)?;
        let room = group.s("room");
        let chat = group.s("chat");
        large_replies(db, room, chat, 50)?;
        let current = db.call("snapshot", &json!({"chat":chat,"roomPage":true}))?;
        assert!(current["roomReplyNext"].is_object());
        if delete {
            db.call("room.delete", &json!({"room":room}))?;
        } else {
            db.call("room.update", &json!({"room":room,"name":"班","mode":"mention","members":[lab.b["bot"]],"revision":1}))?;
        }
        let closed = db.call("snapshot", &json!({"chat":chat,"roomPage":true}))?;
        assert_eq!(closed["messages"], json!([]));
        assert!(closed["roomReplyNext"].is_null());
        assert!(closed["chats"].as_array().unwrap().iter().any(|seat| seat["id"] == chat && seat.yes("closed")));
        assert_eq!(closed["rooms"].as_array().unwrap().iter().any(|row| row["id"] == room), !delete);
        assert!(db.call("snapshot", &json!({"chat":chat,"room":room,"roomReplyPage":current["roomReplyNext"]})).is_err());
        assert!(db.call("snapshot", &json!({"chat":chat}))?["messages"].as_array().is_some_and(|rows| !rows.is_empty()));
        if !delete {
            let seat = rooms::members(db, room)?.remove(0);
            let current = db.call("snapshot", &json!({"chat":seat["id"],"roomPage":true}))?;
            assert!(current["roomReplyNext"].is_object());
        }
    }
    Ok(())
}

#[test]
fn group_threads_late_reply_points_to_the_public_bot_answer_across_multiple_pages() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let room = seats[0].s("room");
    let leader = &seats[1];
    let other = &seats[2];
    let mut fx = Effects::default();
    let initial = rooms::change(db, "room.post", &json!({"room":room,"body":"調査","nonce":"question",
        "members":[seats[0]["bot"],leader["bot"]]}), &mut fx)?;
    let root = initial.n("message");
    let copy = db.one("SELECT * FROM messages WHERE root=? AND role='copy' AND chat=?", params![root,leader["id"]])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [copy.n("id")])?;
    let question = "@西 確認してください";
    let public = db.add(leader.s("id"), "agent", question, false, &json!({"root":root,"reply_to":copy["id"]}))?;
    rooms::finish(db, leader, &copy, question, &mut fx)?;
    let mention = db.one("SELECT * FROM messages WHERE chat=? AND reply_to=? AND purpose='mention'", params![other["id"],copy["id"]])?;
    assert_eq!(group::posted(db, mention.n("id"))?["serves"]["from"]["operationId"], copy["operation"]);
    owner_posts(db, seats[0].s("id"), 3, 84)?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mention.n("id")])?;
    let answer = db.add(other.s("id"), "agent", "確認済み", false, &json!({"root":root,"reply_to":mention["id"]}))?;
    rooms::finish(db, other, &mention, "確認済み", &mut fx)?;
    owner_posts(db, seats[0].s("id"), 86, 124)?;
    let snapshot = |before| db.call("snapshot", &json!({"chat":seats[0]["id"],"roomPage":true,"before":before}));
    let mut page = snapshot(0)?;
    assert_eq!(page["messages"][0]["id"], answer);
    assert_eq!(page["messages"][0]["sourceQuote"], json!({"id":public,"name":"東","text":question}));
    let mut pages = 0;
    loop {
        if page["messages"].as_array().unwrap().iter().any(|row| row["id"] == public) { break; }
        let before = page["messages"][0].n("olderThan");
        assert!(before < 0 && pages < 4);
        page = snapshot(before)?;
        pages += 1;
    }
    assert_eq!(pages, 3);

    let different = thread_room(&lab)?;
    let different_post = rooms::change(db, "room.post", &json!({"room":different["room"],"body":"別室","members":[lab.a["bot"]]}), &mut fx)?;
    let different_turn = db.one("SELECT * FROM messages WHERE id=?", [different_post.n("message")])?;
    db.add(different.s("chat"), "agent", "別室の本文", false, &json!({"reply_to":different_turn["id"]}))?;
    db.exec("UPDATE room_turns SET serves=json_set(serves,'$.from.operationId',?) WHERE message=?",
        params![different_turn["operation"],mention["id"]])?;
    let bad = snapshot(0)?;
    assert!(bad["messages"][0]["sourceQuote"].is_null());
    assert!(!bad["messages"].to_string().contains("別室の本文"));
    Ok(())
}

#[test]
fn thread_labels_follow_the_public_room_and_do_not_quote_owner_comments() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let room = thread_room(&lab)?;
    let thread = db.call("room.thread", &json!({"room":room["room"],"name":"次の出荷"}))?;
    let seat = db.chat(thread.s("chat"))?;
    let cid = seat.s("id");
    let names = group::context::names(db, thread.s("room"))?;
    assert_eq!(names["group_name"], "班");
    assert_eq!(names["source_name"], "次の出荷");
    let item = db.call("item.add", &json!({"chat":cid,"title":"確認"}))?;
    let notice = |expected:&str| -> Result<()> {
        let mid = db.add(cid,"item","提出予定を更新",true,&json!({"item":item["item"],"purpose":"item"}))?;
        let m = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
        let fields = context::input::fields(&m);
        assert_eq!(fields["memorySource"], format!("Item update in {expected}"));
        assert!(fields["quoted"].is_null());
        Ok(())
    };
    notice("次の出荷")?;
    db.exec("UPDATE rooms SET untitled=1 WHERE id=?", [thread.s("room")])?;
    notice("班")?;
    assert_eq!(group::context::names(db,thread.s("room"))?["source_name"], "班");
    Ok(())
}
