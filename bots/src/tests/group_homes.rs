use super::*;

fn old_group(db: &Store, bot: &V, name: &str) -> Result<V> {
    let group = db.call(
        "room.create",
        &json!({"name":name,"members":[bot],"mode":"mention"}),
    )?;
    db.exec("UPDATE rooms SET home=NULL WHERE id=?", [group.s("room")])?;
    Ok(group)
}

fn home(db: &Store, room: &V) -> Result<V> {
    db.one(
        "SELECT id,home,revision FROM rooms WHERE id=?",
        [room.s("room")],
    )
}

#[test]
fn restores_only_missing_homes_and_preserves_legacy_room_data() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = db.call(
        "room.create",
        &json!({"name":"House","members":[lab.a["bot"]],"mode":"mention"}),
    )?;
    let title = db.call("room.thread", &json!({"room":group["room"],"name":"議題"}))?;
    let blank = db.call(
        "room.thread",
        &json!({"room":group["room"],"name":"新規","autoTitle":true}),
    )?;
    let archived = old_group(db, &lab.b["bot"], "Archived")?;
    let current = db.call(
        "room.create",
        &json!({"name":"Current","members":[lab.b["bot"]]}),
    )?;
    let preserved_home = home(db, &title)?["home"].clone();
    fs::write(
        Path::new(preserved_home.as_str().unwrap()).join("user.txt"),
        "user data",
    )?;
    db.exec(
        "UPDATE rooms SET home='' WHERE id IN (?1,?2)",
        params![group["room"], blank["room"]],
    )?;
    db.exec(
        "UPDATE rooms SET archived=1 WHERE id=?",
        [archived.s("room")],
    )?;
    db.call(
        "chat.rename",
        &json!({"chat":title["chat"],"title":"自分で付けた名前"}),
    )?;
    let message = db.add(title.s("chat"), "owner", "以前の投稿", false, &V::Null)?;
    let previous_message = db.one("SELECT * FROM messages WHERE id=?", [message])?;
    let previous_seat = db.chat(title.s("chat"))?;
    let archive_before = home(db, &archived)?;
    let current_before = home(db, &current)?;
    let revision = home(db, &group)?.n("revision");

    let mut errors = vec![];
    assert!(rooms::home_recovery::restore(db, || true, &mut errors)?);
    assert!(errors.is_empty(), "{errors:?}");
    let restored = home(db, &group)?;
    assert!(Path::new(restored.s("home")).is_dir());
    assert_ne!(restored["home"], preserved_home);
    assert_eq!(restored["revision"], revision + 1);
    assert_eq!(home(db, &blank)?["home"], restored["home"]);
    assert_eq!(home(db, &blank)?["revision"], restored["revision"]);
    assert_eq!(home(db, &title)?["home"], preserved_home);
    assert_eq!(
        fs::read_to_string(Path::new(preserved_home.as_str().unwrap()).join("user.txt"))?,
        "user data"
    );
    assert_eq!(home(db, &archived)?, archive_before);
    assert_eq!(home(db, &current)?, current_before);
    assert_eq!(db.chat(title.s("chat"))?, previous_seat);
    assert_eq!(
        db.one("SELECT * FROM messages WHERE id=?", [message])?,
        previous_message
    );
    assert!(!rooms::home_recovery::restore(db, || true, &mut errors)?);
    assert_eq!(home(db, &group)?, restored);
    Ok(())
}

#[test]
fn interrupted_group_home_is_reserved_then_reused_after_reopen() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = old_group(db, &lab.a["bot"], "Reserved")?;
    let key = format!("room.homeReservation/{}", group.s("room"));
    let reserved = || db.has("SELECT 1 FROM settings WHERE name=?", [&key]);
    let before = home(db, &group)?;
    let mut errors = vec![];
    assert!(!rooms::home_recovery::restore(
        db,
        || !reserved().unwrap(),
        &mut errors
    )?);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(home(db, &group)?, before);
    let setting = db.one("SELECT value FROM settings WHERE name=?", [&key])?;
    let record: V = serde_json::from_str(setting.s("value"))?;
    let path = Path::new(record.s("path"));
    fs::write(path.join("preserved.txt"), "handwritten")?;

    let reader = Store::context_reader(db.root.clone(), Duration::from_secs(1))?;
    assert!(!rooms::home_recovery::restore(
        &reader,
        || true,
        &mut errors
    )?);
    assert_eq!(home(&reader, &group)?, before);
    drop(reader);
    let reopened = Store::open(&db.root)?;
    assert!(rooms::home_recovery::restore(
        &reopened,
        || true,
        &mut errors
    )?);
    assert_eq!(home(&reopened, &group)?["home"], record["path"]);
    assert_eq!(
        fs::read_to_string(path.join("preserved.txt"))?,
        "handwritten"
    );
    assert!(!reserved()?);
    assert!(errors.is_empty(), "{errors:?}");
    Ok(())
}

#[test]
fn a_changed_group_defers_promotion_and_replaced_reservation_is_not_adopted() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = old_group(db, &lab.a["bot"], "First")?;
    let next = old_group(db, &lab.b["bot"], "Next")?;
    let key = format!("room.homeReservation/{}", group.s("room"));
    let concurrent = Store::open(&db.root)?;
    let edited = std::cell::Cell::new(false);
    let owns = || {
        if db.conn.is_autocommit()
            && !edited.get()
            && db
                .has("SELECT 1 FROM settings WHERE name=?", [&key])
                .unwrap()
        {
            concurrent
                .exec(
                    "UPDATE rooms SET name='New name',revision=revision+1 WHERE id=?",
                    [group.s("room")],
                )
                .unwrap();
            edited.set(true);
        }
        true
    };
    let mut errors = vec![];
    assert!(rooms::home_recovery::restore(db, owns, &mut errors)?);
    assert!(edited.get());
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("グループが変更されました"));
    let blank = home(db, &group)?;
    assert!(blank["home"].is_null());
    assert!(home(db, &next)?["home"].is_string());

    let setting = db.one("SELECT value FROM settings WHERE name=?", [&key])?;
    let record: V = serde_json::from_str(setting.s("value"))?;
    let original = Path::new(record.s("path"));
    let parked = original.with_extension("parked");
    fs::rename(original, &parked)?;
    fs::create_dir(original)?;
    fs::write(original.join("user.txt"), "keep me")?;
    errors.clear();
    assert!(rooms::home_recovery::restore(db, || true, &mut errors)?);
    assert!(errors.is_empty(), "{errors:?}");
    let restored = home(db, &group)?;
    assert_ne!(restored["home"], record["path"]);
    assert_eq!(restored["revision"], blank.n("revision") + 1);
    assert_eq!(fs::read_to_string(original.join("user.txt"))?, "keep me");
    assert!(parked.is_dir());
    Ok(())
}

#[cfg(unix)]
#[test]
fn temporarily_unreadable_reservation_stays_registered() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = old_group(db, &lab.a["bot"], "Reservation")?;
    let key = format!("room.homeReservation/{}", group.s("room"));
    let registered = || db.one("SELECT value FROM settings WHERE name=?", [&key]);
    let mut errors = vec![];
    assert!(!rooms::home_recovery::restore(
        db,
        || registered().is_err(),
        &mut errors
    )?);
    let entry = registered()?;
    let reservation: V = serde_json::from_str(entry.s("value"))?;
    let path = Path::new(reservation.s("path"));
    let marker = path.join(".pod-group-home");
    let permissions = fs::metadata(&marker)?.permissions();
    fs::set_permissions(&marker, fs::Permissions::from_mode(0))?;
    // Privileged test runners can read mode 000. A temporarily invalid link
    // count exercises the same safe read failure on those runners.
    let link = db.root.join("extra-reservation-link");
    if fs::File::open(&marker).is_ok() {
        fs::hard_link(&marker, &link)?;
    }
    fs::write(path.join("kept.txt"), "user data")?;
    let count = || fs::read_dir(db.root.join("bots")).unwrap().count();
    let before = count();
    let room_before = home(db, &group)?;
    assert!(!rooms::home_recovery::restore(db, || true, &mut errors)?);
    assert_eq!(errors.len(), 1);
    assert_eq!(count(), before);
    assert_eq!(registered()?, entry);
    assert_eq!(home(db, &group)?, room_before);
    assert_eq!(fs::read_to_string(path.join("kept.txt"))?, "user data");
    fs::set_permissions(&marker, permissions)?;
    if link.exists() {
        fs::remove_file(link)?;
    }
    errors.clear();
    assert!(rooms::home_recovery::restore(db, || true, &mut errors)?);
    assert!(errors.is_empty());
    assert_eq!(home(db, &group)?["home"], reservation["path"]);
    assert_eq!(count(), before);
    Ok(())
}

#[test]
fn rejected_reservation_removes_only_the_new_empty_home() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = old_group(db, &lab.a["bot"], "Reservation")?;
    let old_path = PathBuf::from(group["group"].s("home"));
    fs::write(old_path.join("kept.txt"), "user data")?;
    let count = || fs::read_dir(db.root.join("bots")).unwrap().count();
    let before = count();
    db.conn.execute_batch(
        "CREATE TRIGGER reject_reservation BEFORE INSERT ON settings
        WHEN new.name LIKE 'room.homeReservation/%'
        BEGIN SELECT RAISE(ABORT,'fixture refuses reservation'); END;",
    )?;
    let room_before = home(db, &group)?;
    for _ in 0..2 {
        let mut errors = vec![];
        assert!(!rooms::home_recovery::restore(db, || true, &mut errors)?);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("fixture refuses reservation"));
        assert_eq!(home(db, &group)?, room_before);
        assert_eq!(count(), before);
        assert_eq!(fs::read_to_string(old_path.join("kept.txt"))?, "user data");
    }
    db.conn.execute_batch("DROP TRIGGER reject_reservation;")?;
    let mut errors = vec![];
    assert!(rooms::home_recovery::restore(db, || true, &mut errors)?);
    assert!(errors.is_empty());
    assert_eq!(count(), before + 1);
    assert_ne!(home(db, &group)?["home"], group["group"]["home"]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn promotion_wakes_a_post_admitted_after_the_startup_snapshot_once() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = db.call(
        "room.create",
        &json!({"name":"旧室","members":[lab.a["bot"],lab.b["bot"],lab.c["bot"]],"mode":"all"}),
    )?;
    let child = db.call("room.thread", &json!({"room":group["room"],"name":"子室"}))?;
    let other = db.call(
        "room.create",
        &json!({"name":"別室","members":[lab.a["bot"]]}),
    )?;
    db.exec("UPDATE rooms SET home=NULL WHERE id=?", [group.s("room")])?;
    db.conn.execute_batch(
        "CREATE TRIGGER reject_promotion BEFORE UPDATE OF home ON rooms
         WHEN old.home IS NULL BEGIN SELECT RAISE(ABORT,'promotion rejected'); END;",
    )?;
    let snapshot = runtime::pending(db)?;
    assert!(snapshot.is_empty());
    let chat = child.s("chat");
    let posted = db.call(
        "room.post",
        &json!({"room":child["room"],"body":"復旧中の新着"}),
    )?;
    let id = posted.n("message");
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND chat=? AND delivery='queued' AND error=''",
        params![id, chat],
    )?);
    assert!(db.chat(chat)?["token"].is_null());
    db.exec("UPDATE bots SET paused=1 WHERE id=?", [lab.b.s("bot")])?;
    db.exec(
        "UPDATE chats SET closed=1 WHERE room=? AND bot=?",
        params![child["room"], lab.c["bot"]],
    )?;

    // A new live turn in a healthy group is outside the startup crash snapshot.
    let live = db.add(other.s("chat"), "owner", "実行中", true, &V::Null)?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [live])?;
    let token = uid();
    let listener = wakeup::Listener::new(&token);
    assert!(!listener.take_notification()?);
    db.exec("UPDATE chats SET token=? WHERE id=?", params![token, chat])?;
    let writes = turns::bind_seat(db, chat, &token, "fixture")?;
    let claim = || turns::claim(db, writes.as_ref(), chat, &token, &mut false, &mut None);

    let failed = runtime::recover_pending(db, snapshot.clone())?;
    assert!(
        failed["errors"].to_string().contains("promotion rejected"),
        "{failed}"
    );
    assert_eq!(failed["woken"], 0);
    assert!(!listener.take_notification()?);
    assert!(claim()?.is_none());

    db.conn.execute_batch("DROP TRIGGER reject_promotion")?;
    let restored = runtime::recover_pending(db, snapshot)?;
    assert_eq!(restored["errors"], json!([]), "{restored}");
    assert_eq!(restored["woken"], 1);
    assert_eq!(restored["interrupted"], 0);
    assert!(listener.take_notification()?);
    assert!(!listener.take_notification()?);
    let message = claim()?.context("復旧中の投稿がありません")?.2;
    assert_eq!(message["id"], id);
    assert_eq!(message["body"], "復旧中の新着");
    assert!(claim()?.is_none());
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='running'",
        [live]
    )?);
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM messages m JOIN chats c ON c.id=m.chat
         WHERE c.room=? AND c.id<>? AND c.token IS NULL AND m.delivery='queued'",
            params![child["room"], chat],
        )?["n"],
        2
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn recovery_does_not_resume_seats_after_its_database_is_replaced() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = old_group(db, &lab.a["bot"], "Recovery")?;
    let chat = group.s("chat");
    let revision = home(db, &group)?.n("revision");
    let queued = db.add(chat, "owner", "queued", true, &V::Null)?;
    let held = db.add(chat, "answer", "held", false, &json!({"reply_to":queued}))?;
    db.exec("UPDATE messages SET delivery='held' WHERE id=?", [held])?;
    let root = &db.root;
    let alternate = root.with_extension("alternate");
    let parked = root.with_extension("parked");
    fs::create_dir(&alternate)?;
    db.exec("VACUUM INTO ?", params![alternate.join("bots.sqlite")])?;
    let writes = runtime::GroupWrites::new(db)?;
    thread::scope(|scope| -> Result<()> {
        let lock = runtime::lock(db, chat)?;
        let stalled = runtime::pending(db)?;
        let worker = scope.spawn(move || {
            let opened = Store::open(root)?;
            runtime::recover_owned(&opened, stalled, &writes)
        });
        let wait = Instant::now() + Duration::from_secs(5);
        while home(db, &group)?["home"].is_null() {
            ensure!(
                Instant::now() < wait,
                "recovery did not reach the seat lock"
            );
            thread::sleep(Duration::from_millis(5));
        }
        fs::rename(root, &parked)?;
        if let Err(error) = fs::rename(&alternate, root) {
            fs::rename(&parked, root)?;
            return Err(error.into());
        }
        drop(lock);
        let recovered = worker.join();
        fs::rename(root, &alternate)?;
        fs::rename(&parked, root)?;
        let error = recovered.unwrap().unwrap_err();
        assert!(error.to_string().contains("保存先が閉じられました"));
        Ok(())
    })?;
    let state =
        |store: &Store, id| store.one("SELECT delivery,error FROM messages WHERE id=?", [id]);
    let replaced = Store::open(&alternate)?;
    assert_eq!(home(db, &group)?.n("revision"), revision + 1);
    assert_eq!(home(&replaced, &group)?.n("revision"), revision);
    assert!(home(&replaced, &group)?["home"].is_null());
    assert_eq!(state(db, queued)?["delivery"], "queued");
    assert_eq!(state(db, held)?["delivery"], "held");
    assert_eq!(state(db, queued)?, state(&replaced, queued)?);
    assert_eq!(state(db, held)?, state(&replaced, held)?);
    assert!(db.chat(chat)?["address"].is_null());
    assert!(replaced.chat(chat)?["address"].is_null());
    drop(replaced);
    fs::remove_dir_all(alternate)?;
    Ok(())
}

#[test]
fn background_group_is_atomic_and_ordered() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let before = fs::read_dir(db.root.join("bots"))?.count();
    let member = db.bot(lab.b.s("bot"))?;
    let file = Path::new(member.s("home")).join("bot.json");
    let original = fs::read(&file)?;
    fs::write(&file, br#"{"id":"other"}"#)?;
    let error = lab.room().unwrap_err().to_string();
    assert!(error.contains("別の Bot"),"{error}");
    assert!(!db.has("SELECT 1 FROM rooms", [])?);
    assert!(!db.has("SELECT 1 FROM chats WHERE kind='group'", [])?);
    assert_eq!(fs::read_dir(db.root.join("bots"))?.count(), before);
    fs::write(&file, original)?;
    let group = db.call("room.create", &json!({"name":"順序","members":[lab.b["bot"],lab.a["bot"]]}))?;
    let room = db.one("SELECT mode,revision,home_agent FROM rooms WHERE id=?", [group.s("room")])?;
    assert_eq!(room["mode"],lab.b["bot"]);
    assert_eq!(room["revision"],1);
    assert_eq!(room["home_agent"],member["agent"]);
    let seats = rooms::members(db,group.s("room"))?;
    assert_eq!(seats[0]["bot"],lab.b["bot"]);
    assert_ne!(seats[0]["id"],seats[1]["id"]);
    for seat in seats {
        let id=seat.s("id");
        Uuid::parse_str(id.strip_prefix("bot-group-member-").unwrap())?;
        let chat=db.chat(id)?;
        assert!(chat["pid"].is_null() && chat["session"].is_null() && !chat.yes("closed"));
        assert!(!db.has("SELECT 1 FROM messages WHERE chat=?", [id])?);
    }
    Ok(())
}
