use super::*;

fn image(path: &Path, size: u64) -> Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(b"\x89PNG\r\n\x1a\n")?;
    file.set_len(size)?;
    Ok(())
}

#[test]
fn group_images_admit_local_import_and_committed_store_only_on_paired_host() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let room = lab.room()?[0].s("room").to_owned();
    db.exec("UPDATE rooms SET mode='mention' WHERE id=?", [&room])?;
    let original = db.root.join("original.png");
    image(&original, 512)?;
    let post = |path: &Path| db.call("room.post", &json!({"room":room,"body":"画像","attachments":[path,path]}));
    assert!(files::check_paired_group_images(db, &json!({"images":[original]})).is_err());
    let saved = post(&original)?;
    assert_eq!(saved["images"].as_array().unwrap().len(), 2);
    assert_eq!(saved["images"][0]["path"], saved["images"][1]["path"]);
    let stored = Path::new(saved["images"][0].s("path"));
    assert_eq!(fs::read_dir(stored.parent().unwrap())?.count(), 1);
    files::check_paired_group_images(db, &json!({"images":[stored]}))?;
    post(stored)?;
    let pending = stored.with_file_name("uploading.png");
    image(&pending, 512)?;
    assert!(post(&pending).is_err());
    let fake = stored.with_file_name(format!("{}.png", "0".repeat(64)));
    image(&fake, 512)?;
    assert!(post(&fake).is_err());
    fs::remove_file(stored)?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&original, stored)?;
        assert!(post(stored).is_err());
        fs::remove_file(stored)?;
    }
    assert!(post(stored).is_err());
    Ok(())
}

#[test]
fn group_images_charge_each_occurrence_at_group_limits() -> Result<()> {
    const MIB: u64 = 1024 * 1024;
    let lab = Lab::new()?;
    let db = &lab.db;
    let room = db.call("room.create", &json!({"name":"容量","mode":"mention","members":[lab.a["bot"]]}))?;
    let send = |images: V| call_owner(db, "bots.groups.send", json!({
        "groupId":room["room"],"revision":1,"messageId":Uuid::new_v4().to_string(),"text":"画像","images":images
    }));
    let large = db.root.join("large.png");
    let small = db.root.join("small.png");
    let folder = db.root.join("attachments");
    image(&large, 33*MIB)?;
    assert!(send(json!([large,large])).unwrap_err().to_string().contains("合計64 MiB"));
    image(&small, 31*MIB+1)?;
    assert!(send(json!([large,small])).unwrap_err().to_string().contains("合計64 MiB"));
    assert!(!folder.exists());
    let first = send(json!([large]))?;
    let original = Path::new(first["message"]["images"][0].s("path"));
    assert_eq!(files::verify_group(db, original)?.len() as u64, 33*MIB);
    assert!(files::verify(original).is_err());
    assert!(files::preserve(db, &json!({"attachments":[original]})).is_err());
    image(&large, 32*MIB)?;
    let pair = send(json!([large,large]))?;
    let images = pair["message"]["images"].as_array().unwrap();
    assert_eq!(images.len(), 2);
    assert_eq!(images[0], images[1]);
    assert_eq!(images[0]["bytes"], 32*MIB);
    assert_eq!(fs::read_dir(&folder)?.count(), 2);
    image(&large, 50*MIB+1)?;
    assert!(send(json!([large])).unwrap_err().to_string().contains("50 MiB"));
    assert_eq!(fs::read_dir(&folder)?.count(), 2);
    image(&large, 50*MIB)?;
    image(&small, 14*MIB)?;
    let accepted = send(json!([small,large]))?;
    let images = &accepted["message"]["images"];
    assert_eq!(images[0]["bytes"], 14*MIB);
    assert_eq!(files::verify_group(db, Path::new(images[1].s("path")))?.len() as u64, 50*MIB);
    image(&small, 512)?;
    assert!(send(json!(vec![&small;21])).is_err());
    assert_eq!(fs::read_dir(&folder)?.count(), 4);
    assert_eq!(send(json!(vec![&small;20]))?["message"]["images"].as_array().unwrap().len(), 20);
    assert_eq!(fs::read_dir(&folder)?.count(), 5);
    assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE role='owner'", [])?.n("n"), 4);
    Ok(())
}

#[test]
fn group_image_requests_distinguish_non_images_and_empty_attachments() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let room = db.call("room.create", &json!({"name":"入力","mode":"mention","members":[lab.a["bot"]]}))?;
    let note = db.root.join("note.txt");
    fs::write(&note, "text")?;
    let post = |images: V| call_owner(db, "bots.groups.send", json!({
        "groupId":room["room"],"revision":1,"messageId":Uuid::new_v4().to_string(),"text":"本文","images":images
    }));
    assert!(post(json!([note])).is_err());
    assert!(!db.has("SELECT 1 FROM messages WHERE role='owner'", [])?);
    let owner = |attachments: V| call_owner(db, "room.post",
        json!({"room":room["room"],"body":format!("資料 {}", note.display()),"attachments":attachments}));
    assert_eq!(owner(json!([note]))?["images"], json!([]));
    #[cfg(unix)] {
        let folder = db.root.join("attachments");
        let other = db.root.join("other");
        fs::create_dir_all(&other)?;
        std::os::unix::fs::symlink(other, folder)?;
        let png = db.root.join("local.png");
        image(&png, 100)?;
        assert!(post(json!([png])).is_err());
        assert!(owner(json!([png])).is_err());
        owner(json!([]))?;
        post(json!([]))?;
    }
    Ok(())
}

#[test]
fn detached_group_replies_advance_past_missing_and_cross_room_turns() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let room = seats[0].s("room");
    let chat = seats[0].s("id");
    let other = db.call("room.create", &json!({"name":"他室","members":[lab.a["bot"],lab.b["bot"]]}))?;
    let foreign = rooms::members(db, other.s("room"))?.remove(0);
    let append = |seat: &str, sequence: i64, operation: Option<String>| -> Result<i64> {
        let m = db.add(seat, "report", "非公開の報告", false, &V::Null)?;
        db.exec("UPDATE messages SET sequence=?,operation=? WHERE id=?", params![sequence,operation,m])?;
        db.exec("INSERT INTO room_replies(message,room,anchor,completed) VALUES(?,?,100,?)", params![m,room,now()])?;
        Ok(m)
    };
    append(foreign.s("id"), 1, Some(uid()))?;
    for sequence in 1..40 { append(chat, sequence, None)?; }
    let last = append(chat, 40, Some(uid()))?;
    db.add(chat, "agent", "読める返信", false, &json!({"reply_to":last}))?;
    let mut range = json!({"first":100,"last":100,"throughId":41});
    let page = |range: &V| group::read(db, &json!({"room":room,"includeReplies":true,"replyRange":range}), false);
    let before = page(&range)?;
    assert_eq!(before["replies"], json!([]));
    assert_eq!(before["nextReply"], json!({"anchor":100,"id":40}));
    range["after"] = before["nextReply"].clone();
    let after = page(&range)?;
    assert_eq!(after["replies"][0]["turn"].s("reply"), "読める返信");
    assert!(after["nextReply"].is_null());
    Ok(())
}

#[test]
fn group_question_acknowledges_only_the_current_turn() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let seat = &seats[0];
    let id = db.add(seat.s("id"), "owner", "質問して", false, &V::Null)?;
    let op = uid();
    db.exec("UPDATE messages SET operation=?, delivery='running' WHERE id=?", params![op,id])?;
    let insert = |name: &str, age: i64| db.exec("INSERT INTO approvals(id,chat,message,description,created,questions)
        VALUES(?,?,?,'質問',?,'[{\"question\":\"どれ？\"}]')", params![name,seat["id"],id,now()-age]);
    insert("current", 0)?;
    insert("expired", 601_000)?;
    let params = |approval: &str, room: &V, message: i64| -> Result<V> {
        Ok(json!({"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,"id":approval,
            "allow":true,"answers":["これ"],"groupAnswer":{"room":room,"chat":seat["id"],"message":message}}))
    };
    for wrong in [params("current", &seat["room"], id + 1)?, params("current", &json!("other"), id)?,
        params("expired", &seat["room"], id)?] {
        assert!(db.call("approval.answer", &wrong).is_err());
    }
    let right = params("current", &seat["room"], id)?;
    assert_eq!(db.call("approval.answer", &right)?["groupAnswer"]["operationId"], op);
    assert!(db.call("approval.answer", &right).is_err());
    insert("later", 0)?;
    db.exec("INSERT INTO room_questions(prompt,chat,message,operation,questions) VALUES('next',?,?,?,'[]')",params![seat["id"],id,op])?;
    let skip=|request:V|db.call("agentSession.skipAsyncQuestions",&request);
    for incorrect in [json!({"sessionId":seat["id"]}),json!({"sessionId":seat["id"],"itemId":"old"}),
                      json!({"sessionId":seats[1]["id"],"itemId":"next"})]{
        assert!(!skip(incorrect)?.yes("changed"));
    }
    let current=json!({"sessionId":seat["id"],"itemId":"next","message":id,"promptKey":"next"});
    assert!(skip(current.clone())?.yes("changed"));
    assert!(!skip(current)?.yes("changed"));
    assert!(Store::open(&db.root)?.has("SELECT 1 FROM prompt_skips WHERE chat=? AND through=?",params![seat["id"],id])?);
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [id])?;
    assert!(db.call("approval.answer", &params("later", &seat["room"], id)?).is_err());
    Ok(())
}

#[test]
fn group_checkback_question_requires_the_current_wait_and_seat() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let seat = &seats[0];
    let mut effects = Effects::default();
    let item = lab.work("item.add", json!({"chat":seat["id"],"title":"待機"}), &mut effects)?.n("item");
    lab.work("item.set", json!({"item":item,"state":"waiting","reason":"確認待ち"}), &mut effects)?;
    db.exec("UPDATE events SET created=1 WHERE item=?", [item])?;
    db.tx(true, || schedule::tick(db, &mut effects))?;
    let m = db.one("SELECT * FROM messages WHERE purpose='checkback' AND item=?", [item])?;
    assert_eq!(m["chat"], seat["id"]);
    assert!(m["operation"].is_null());
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [m.n("id")])?;
    db.exec("INSERT INTO approvals(id,chat,message,description,created,questions)
        VALUES('wait',?,?,'質問',?,'[{}]')", params![seat["id"],m["id"],now()])?;
    let answer = || call_owner(db, "approval.answer", json!({"id":"wait","allow":true,"answers":["確認"]}));
    db.exec("UPDATE items SET chat=? WHERE id=?", params![seats[1]["id"],item])?;
    assert!(answer().is_err());
    db.exec("UPDATE items SET chat=?,checked=0 WHERE id=?", params![seat["id"],item])?;
    assert!(answer().is_err());
    db.exec("UPDATE items SET checked=? WHERE id=?", params![m.n("created")+1,item])?;
    assert!(answer().is_err());
    db.exec("UPDATE items SET checked=?,state='working' WHERE id=?", params![m["created"],item])?;
    assert!(answer().is_err());
    db.exec("UPDATE items SET state='waiting' WHERE id=?", [item])?;
    db.exec("UPDATE approvals SET created=? WHERE id='wait'", [now()-601_000])?;
    assert!(answer().is_err());
    db.exec("UPDATE approvals SET created=? WHERE id='wait'", [now()])?;
    assert_eq!(answer()?["groupAnswer"]["operationId"], format!("checkback:{}",m["id"]));
    assert!(!db.has("SELECT 1 FROM executions WHERE message=?", [m.n("id")])?);
    Ok(())
}

#[test]
fn group_question_legacy_and_scheduled_answers_check_the_live_seat() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let seat = &seats[0];
    let job = db.call("job.add", &json!({"chat":seat["id"],"title":"質問","prompt":"選択","days":"daily","at":"03:00"}))?;
    let mut fx = Effects::default();
    let run = db.tx(true, || schedule::change(db, "job.run", &job, &mut fx))?;
    assert_eq!(run["chat"], seat["id"]);
    let msg = db.one("SELECT m.* FROM messages m JOIN executions e ON e.message=m.id WHERE e.id=?", params![run["execution"]])?;
    assert!(msg["operation"].is_null());
    let mid = msg.n("id");
    let ordinary = db.add(seat.s("id"), "owner", "通常の質問", true, &V::Null)?;
    let open = |id: &str, message: i64, age: i64| -> Result<()> {
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [message])?;
        db.exec("INSERT INTO approvals(id,chat,message,description,created,questions) VALUES(?,?,?,'質問',?,'[{}]')",
            params![id,seat["id"],message,now()-age])?;
        Ok(())
    };
    let legacy = |id: &str, allow: bool| json!({"id":id,"allow":allow,"answers":["答え"]});
    let scoped = |id: &str, allow: bool| -> Result<V> {
        let mut p = legacy(id, allow);
        p["groupAnswer"] = json!({"room":seat["room"],"chat":seat["id"],"message":mid});
        p["expectedEnvironment"] = json!(servers::identity(db)?);
        p["expectedRoot"] = json!(db.root);
        Ok(p)
    };
    for (id, allow) in [("回答",true), ("見送り",false)] {
        open(id, mid, 0)?;
        let mut wrong = scoped(id, allow)?;
        wrong["expectedEnvironment"] = json!("different");
        assert!(call_owner(db, "approval.answer", wrong).is_err());
        let result = call_owner(db, "approval.answer", scoped(id, allow)?)?;
        assert_eq!(result["groupAnswer"]["operationId"], format!("execution:{}", run["execution"]));
        assert_eq!(result["decision"], if allow { "allow" } else { "deny" });
        assert!(call_owner(db, "approval.answer", legacy(id, allow)).is_err());
    }
    open("期限切れ", mid, 601_000)?;
    assert!(call_owner(db, "approval.answer", legacy("期限切れ",true)).is_err());
    open("予定取消", mid, 0)?;
    db.exec("UPDATE executions SET status='canceled' WHERE message=?", [mid])?;
    assert!(call_owner(db, "approval.answer", legacy("予定取消",false)).is_err());
    open("操作なし", ordinary, 0)?;
    assert!(call_owner(db, "approval.answer", legacy("操作なし",true)).is_err());
    db.exec("UPDATE messages SET operation='ordinary' WHERE id=?", [ordinary])?;
    let result = call_owner(db, "approval.answer", legacy("操作なし",true))?;
    assert_eq!(result["groupAnswer"]["operationId"], "ordinary");
    open("停止", ordinary, 0)?;
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [ordinary])?;
    assert!(call_owner(db, "approval.answer", legacy("停止",false)).is_err());
    db.exec("INSERT INTO approvals(id,chat,message,description,created) VALUES('command',?,?,'許可',?)",
        params![seat["id"],ordinary,now()])?;
    call_owner(db,"approval.answer",json!({"id":"command","allow":false}))?;
    Ok(())
}

#[test]
fn group_preview_reports_utf16_truncation_for_inline_and_detached_replies() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seat = &lab.room()?[0];
    let chat = seat.s("id");
    let mut cases: Vec<(String, bool)> = (4000..=4004).map(|n| ("a".repeat(n), n > 4000)).collect();
    cases.extend([
        ("あ".repeat(4001), true),
        (format!("{}🐋","a".repeat(3999)), true),
        (format!("{}🐋","a".repeat(3998)), false),
        (format!("{}…","a".repeat(3999)), false),
    ]);
    let mut seq = 0;
    let mut expected = vec![];
    for detached in [false, true] {
        for (answer, expanded) in &cases {
            seq += 1;
            let msg = db.add(chat, if detached { "report" } else { "owner" }, "質問", false, &V::Null)?;
            let op = uid();
            db.exec("UPDATE messages SET sequence=?,operation=? WHERE id=?", params![seq,op,msg])?;
            let reply = db.add(chat, "agent", answer, false, &json!({"reply_to":msg}))?;
            if detached {
                db.exec("INSERT INTO room_replies(message,room,anchor,completed) VALUES(?,?,?,?)",
                    params![msg,seat["room"],seq,now()])?;
            }
            expected.push((reply,op,answer,expanded));
        }
    }
    let (rows, _) = group::pages::desktop(db, seat, &json!({}))?;
    for (id, op, answer, expanded) in expected {
        let row = rows.iter().find(|r| r.n("id") == id).context("応答がありません")?;
        assert_eq!(row.yes("expandable"), *expanded, "row {id}");
        let head = group::pages::head(answer, 4000);
        assert_eq!(row["body"], if *expanded { format!("{head}…") } else { head.to_owned() });
        let full = call_owner(db,"bots.groups.turnRows",json!({"groupId":seat["room"],"operationId":op}))?;
        let item = full["items"].as_array().unwrap().iter().find(|item| item["itemId"] == format!("message-{id}")).unwrap();
        assert_eq!(item["body"]["blocks"][0]["text"].as_str(), Some(answer.as_str()));
    }
    Ok(())
}

#[test]
fn detached_group_replies_skip_bad_profiles_and_resume_at_the_byte_boundary() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seat = &lab.room()?[0];
    let room = seat.s("room");
    let chat = seat.s("id");
    let append = |seq: i64, profile: Option<String>, answer: &str| -> Result<i64> {
        let m = db.add(chat,"report","非公開の報告",false,&V::Null)?;
        db.exec("UPDATE messages SET sequence=?, operation=?,at_turn=coalesce(?,at_turn) WHERE id=?",
            params![seq,uid(),profile,m])?;
        db.add(chat,"agent",answer,false,&json!({"reply_to":m}))?;
        db.exec("INSERT INTO room_replies(message,room,anchor,completed) VALUES(?,?,100,?)",params![m,room,now()])?;
        Ok(m)
    };
    for (i, raw) in ["{}", "{", "null", "[]", r#"{"id":"a","name":"b","agent":"invalid"}"#].iter().enumerate() {
        append(1+i as i64,Some((*raw).to_owned()),"非公開の返答")?;
    }
    let large = |key: &str| {
        let mut actor = json!({"id":"a","name":"b","agent":"codex"});
        actor[key] = json!("x".repeat(525_000));
        Some(actor.to_string())
    };
    let reduced = append(6,large("portrait"),"補助情報削減")?;
    append(7,large("name"),"過大な行")?;
    let a = append(8,None,"一番目")?;
    let b = append(9,None,"二番目")?;
    for mid in [a,b] {
        db.exec("UPDATE messages SET error=? WHERE id=?",params!["e".repeat(300_000),mid])?;
    }
    let last_bad = append(10,Some("{".into()),"非公開の返答")?;
    let read = |range: V| group::read(db,&json!({"room":room,"includeReplies":true,"replyRange":range}),false);
    for profile in ["{", "{}", r#"{"id":"a","name":"b","agent":"invalid"}"#] {
        db.exec("UPDATE messages SET at_turn=?1 WHERE id=?2 OR reply_to=?2", params![profile,last_bad])?;
        let base = group::read(db, &json!({"room":room,"includeReplies":true}), false)?;
        assert_eq!(base["group"]["latest"]["text"], "二番目");
        assert!(!base.to_string().contains("非公開"));
        let (rows, _) = group::pages::desktop(db, seat, &json!({}))?;
        assert!(!json!(rows).to_string().contains("非公開"));
        for after_id in [V::Null,json!(0)] {
            let mut range = json!({"first":100,"last":100,"throughId":10,"afterId":after_id});
            let first = read(range.clone())?;
            assert_eq!(first["group"]["latest"]["text"], "二番目");
            assert!(!first.to_string().contains("非公開"));
            assert_eq!(first["replies"].as_array().unwrap().len(),2);
            assert_eq!(first["replies"][0]["turn"]["id"],reduced);
            assert!(first["replies"][0]["turn"]["avatar"].is_null());
            assert_eq!(first["replies"][1]["turn"]["id"],a);
            assert_eq!(first["nextReply"],json!({"anchor":100,"id":8}));
            range["after"] = first["nextReply"].clone();
            let last = read(range)?;
            assert_eq!(last["group"]["latest"]["text"], "二番目");
            assert!(!last.to_string().contains("非公開"));
            assert_eq!(last["replies"].as_array().unwrap().len(),1);
            assert_eq!(last["replies"][0]["turn"]["id"],b);
            assert!(last["nextReply"].is_null());
        }
    }
    db.conn.execute_batch("DROP TABLE room_replies")?;
    assert!(read(json!({"first":100,"last":100,"throughId":10})).is_err());
    Ok(())
}

#[test]
fn group_claim_waits_for_the_parent_home_and_consumes_each_seat_once() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let room = db.call("room.create", &json!({"name":"移行","members":[lab.a["bot"]]}))?;
    let child = db.call("room.thread", &json!({"room":room["room"],"name":"子室"}))?;
    let chats = [room.s("chat"), child.s("chat")];
    db.exec("UPDATE rooms SET home=NULL WHERE id=?", [room.s("room")])?;
    let writes = runtime::GroupWrites::new(db)?;
    let claim = |id: &str| turns::claim(db,Some(&writes),id,id,&mut false,&mut None);
    for id in chats {
        db.exec("UPDATE chats SET token=id WHERE id=?", [id])?;
        db.add(id, "owner", "保留", true, &V::Null)?;
        assert!(claim(id)?.is_none());
        assert!(db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='queued'", [id])?);
    }
    assert!(rooms::home_recovery::restore(db, || true, &mut vec![])?);
    for id in chats {
        let (_,_,message) = claim(id)?.context("復旧後の投稿がありません")?;
        assert_eq!(message["body"], "保留");
        assert!(claim(id)?.is_none());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn group_database_identity_keeps_sqlite_locks_visible_to_another_process() -> Result<()> {
    use std::os::fd::AsRawFd;
    const PROBE: &str = "POD_TEST_LOCK_OWNER";
    if let Some(root) = env::var_os(PROBE) {
        let file = fs::File::open(Path::new(&root).join("bots.sqlite"))?;
        // SQLite's Unix shared lock covers the 510 bytes after the pending and
        // reserved bytes. F_GETLK observes another process without modifying it.
        let mut lock: libc::flock = unsafe { std::mem::zeroed() };
        lock.l_type = libc::F_WRLCK as _;
        lock.l_whence = libc::SEEK_SET as _;
        lock.l_start = 0x40000002;
        lock.l_len = 510;
        // SAFETY: the open file and writable flock outlive this synchronous call.
        let status = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) };
        assert_eq!(status, 0);
        assert_ne!(lock.l_type, libc::F_UNLCK as libc::c_short);
        assert_eq!(lock.l_pid, unsafe { libc::getppid() });
        return Ok(());
    }
    let lab = Lab::new()?;
    let db = &lab.db;
    db.tx(true, || {
        let writes = runtime::GroupWrites::new(db)?;
        assert!(writes.owns_database());
        let status = Command::new(env::current_exe()?)
            .args(["--exact","tests::group_turns::group_database_identity_keeps_sqlite_locks_visible_to_another_process","--test-threads=1"])
            .env(PROBE, &db.root)
            .status()?;
        assert!(status.success());
        Ok(())
    })?;
    let alias = db.root.join("linked");
    std::os::unix::fs::symlink(db.root.join("bots.sqlite"), &alias)?;
    assert!(platform::file_identity(&alias).is_err());
    Ok(())
}

#[test]
fn stopped_group_post_cannot_launch_from_an_old_reservation() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seats = lab.room()?;
    let seat = &seats[0];
    let chat = seat.s("id");
    let pending = db.add(chat,"owner","停止予定",true,&V::Null)?;
    let writes = runtime::GroupWrites::new(db)?;
    let worker = Store::open_owned(&db.root,&writes)?;
    db.conn.execute_batch("BEGIN IMMEDIATE")?;
    thread::scope(|scope| -> Result<()> {
        let guard = &writes;
        let blocked = scope.spawn(move || runtime::deliver_group(&worker,chat.to_owned(),guard));
        let timeout = Instant::now() + Duration::from_secs(3);
        while writes.waiting() == 0 && Instant::now() < timeout {
            thread::sleep(Duration::from_millis(5));
        }
        let waited = writes.waiting();
        let result = rooms::change(db,"room.stop",&json!({"room":seat["room"]}),&mut Effects::default());
        db.conn.execute_batch("COMMIT")?;
        result?;
        blocked.join().unwrap();
        assert_eq!(waited, 1);
        Ok(())
    })?;
    assert!(db.chat(chat)?["token"].is_null());
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='failed' AND manual_stop=1", [pending])?);
    let next = db.add(chat,"owner","次の依頼",true,&V::Null)?;
    let token = uid();
    db.exec("UPDATE chats SET token=? WHERE id=?", params![token,chat])?;
    let current = turns::bind_seat(db,chat,&token,"test")?;
    let claim = || turns::claim(db,current.as_ref(),chat,&token,&mut false,&mut None);
    assert_eq!(claim()?.unwrap().2["id"], next);
    assert!(claim()?.is_none());
    assert!(turns::bind_seat(db,chat,"obsolete","bad").is_err());
    assert_eq!(db.chat(chat)?["address"], "test");
    Ok(())
}

#[test]
fn pending_room_answer_has_a_public_question_and_a_completed_report_anchor() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seat = &lab.room()?[0];
    let chat = seat.s("id");
    let post = rooms::change(db,"room.post",&json!({"room":seat["room"],"members":[seat["bot"]],
        "body":"次の[結果](https://example.org)を確認","nonce":"next"}),&mut Effects::default())?;
    let id = post.n("message");
    let mail = db.add(chat, "report", "非公開の報告", false, &V::Null)?;
    db.exec("UPDATE messages SET sequence=2,operation=? WHERE id=?", params![uid(),mail])?;
    group::context::reserve(db,mail,&[])?;
    db.exec("UPDATE room_turns SET serves=? WHERE message=?", params![json!({"id":"prior"}),mail])?;
    let answer = db.add(chat,"agent","公開した結果",false,&json!({"reply_to":mail}))?;
    db.exec("INSERT INTO room_replies(message,room,anchor,completed) VALUES(?,?,2,?)",
        params![mail,seat["room"],now()])?;
    let (rows, _) = group::pages::desktop(db, seat, &json!({}))?;
    let question = rows.iter().find(|r|r["id"]==id).unwrap();
    assert_eq!(question["roomStatus"][0]["sessionId"], chat);
    assert_eq!(question["roomStatus"][0]["pending"], true, "{question}");
    assert_eq!(question["roomQuestion"]["text"], "次の結果を確認");
    assert_eq!(question["roomQuestion"]["id"], id);
    assert!(question["roomQuestion"]["post"].is_string());
    let published = rows.iter().find(|r|r["id"]==answer).unwrap();
    assert_eq!(published["roomReportFor"], "prior");
    assert!(published.get("report_source").is_none());
    assert!(question.get("roomReportFor").is_none());
    Ok(())
}

#[test]
fn moved_mail_report_uses_the_displayed_root_without_a_saved_reference() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let seat = &lab.room()?[0];
    let chat = seat.s("id");
    let mail = db.add(chat, "report", "非公開の連絡", false, &V::Null)?;
    db.exec("UPDATE messages SET sequence=1,operation=? WHERE id=?", params![uid(),mail])?;
    group::context::reserve(db,mail,&[])?;
    db.exec("UPDATE room_turns SET mail_kind='fromReports' WHERE message=?", [mail])?;
    rooms::change(db,"room.post",&json!({"room":seat["room"],"members":[seat["bot"]],
        "body":"次の質問","nonce":"queued"}),&mut Effects::default())?;
    let response = db.add(chat,"agent","前の依頼への返信",false,&json!({"reply_to":mail}))?;
    let request = db.one("SELECT * FROM messages WHERE id=?", [mail])?;
    group::pages::complete(db, seat, &request)?;
    assert!(db.has("SELECT 1 FROM room_turns WHERE message=? AND serves IS NULL",[mail])?);
    let (rows, _) = group::pages::desktop(db, seat, &json!({}))?;
    let public = rows.iter().find(|r|r["id"]==response).context("公開した報告")?;
    assert!(public["roomReportFor"].is_string(), "{public}");
    assert_eq!(public["roomReportFor"], public["serves"]["id"]);
    assert!(!public.to_string().contains("非公開の連絡"));
    Ok(())
}
