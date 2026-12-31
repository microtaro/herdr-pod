use super::*;

fn remote(bot: &str, name: &str) -> V {
    json!({"environmentId":"ubuntu","botId":bot,"name":name,"computer":"Ubuntu","chatSessionId":format!("home-{bot}")})
}

fn registered(db: &Store) -> Result<()> {
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES('ubuntu','ubuntu','Ubuntu','unit','herdr-bots',0)", [])?;
    Ok(())
}

fn with_roster(db: &Store, action: &str, p: &V) -> Result<V> {
    db.tx(true, || rooms::change(db, action, p, &mut Effects::default()))
}

#[test]
fn group_edit_name_validation_uses_trimmed_utf16_and_checks_local_bots() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut args = json!({"name":format!(" \u{feff}{} \u{feff}", "🌍".repeat(32)),"members":[lab.a["bot"]]});
    assert_eq!(db.call("room.create", &args)?["group"]["name"], "🌍".repeat(32));
    for name in ["🌍".repeat(33), "前\n後".into(), "\u{85}前".into(), " \t ".into()] {
        args["name"] = json!(name);
        assert!(db.call("room.create", &args).is_err());
    }
    args["name"] = json!("班");
    for members in [json!([]), json!([lab.a["bot"],lab.a["bot"]]), json!(["gone"]), json!(["project:x"])] {
        args["members"] = members;
        assert!(db.call("room.create", &args).is_err());
    }
    db.exec("UPDATE bots SET archived=1 WHERE id=?", [lab.a.s("bot")])?;
    args["members"] = json!([lab.a["bot"]]);
    assert!(db.call("room.create", &args).is_err());
    assert_eq!(db.one("SELECT count(*) AS n FROM rooms", [])?.n("n"), 1);
    Ok(())
}

#[test]
fn group_edit_enforces_independent_local_and_remote_roster_limits() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    registered(db)?;
    let mut members = vec![lab.a["bot"].clone()];
    for i in 1..=32 {
        members.push(db.call("bot.save", &json!({"name":format!("Win {i}")}))?["bot"].clone());
    }
    let roster: Vec<V> = (0..32).map(|i| remote(&format!("r{i}"), &format!("Ubuntu {i}"))).collect();
    let mut args = json!({"name":"混成","members":members[..32],"remoteBots":roster[..31]});
    let created = with_roster(db, "room.create", &args)?;
    assert_eq!(created["group"]["members"].as_array().unwrap().len(), 32);
    assert_eq!(created["group"]["remoteMembers"].as_array().unwrap().len(), 31);
    args["members"] = json!(members);
    assert!(with_roster(db, "room.create", &args).unwrap_err().to_string().contains("32体"));
    args["members"] = json!(members[..32]);
    args["remoteBots"] = json!(roster);
    assert!(with_roster(db, "room.create", &args).unwrap_err().to_string().contains("31体"));
    Ok(())
}

#[test]
fn group_edit_preserves_existing_namesakes_and_rejects_new_collisions() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    registered(db)?;
    let remote = remote("existing", "D’Art");
    let room = with_roster(db, "room.create", &json!({"name":"班","members":[lab.a["bot"]],"remoteBots":[remote]}))?;
    let room = room.s("room");
    db.exec("UPDATE bots SET name='D''Art' WHERE id=?", [lab.a.s("bot")])?;
    let old = peer::roster::members(db, room)?;
    let mut args = json!({"room":room,"name":"合同","members":[lab.a["bot"],lab.b["bot"]]});
    db.call("room.update", &args)?;
    assert_eq!(peer::roster::members(db, room)?, old);
    let mut joining = remote.clone();
    joining["botId"] = json!("new");
    args["remoteBots"] = json!([remote, joining]);
    assert!(with_roster(db, "room.update", &args).unwrap_err().to_string().contains("同じ名前"));
    args["remoteBots"][1] = remote;
    assert!(with_roster(db, "room.update", &args).unwrap_err().to_string().contains("2回"));
    args["remoteBots"] = json!([]);
    db.call("room.update", &args)?;
    assert!(peer::roster::members(db, room)?.is_empty());
    Ok(())
}

#[test]
fn group_edit_receipt_remembers_acceptance_refusal_and_repeated_create_for_the_right_caller() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = json!({"method":"room.create","clientWriteId":"one","clientDeviceId":"desktop"});
    let mut create = json!({"name":"班","members":[lab.a["bot"]],"clientWriteId":"one","clientDeviceId":"desktop"});
    assert_eq!(db.call("clientWrite.answer", &id)?["writeStatus"], "unknown");
    let first = db.call("room.create", &create)?;
    assert_eq!(first["writeStatus"], "accepted");
    assert_eq!(db.call("clientWrite.answer", &id)?, first);
    let other = Store::open(&db.root)?;
    assert_eq!(other.call("clientWrite.answer", &id)?, first);
    let other_host = Lab::new()?;
    assert_eq!(other_host.db.call("clientWrite.answer", &id)?["writeStatus"], "unknown");
    let mut other_device = id.clone();
    other_device["clientDeviceId"] = json!("other-desktop");
    assert_eq!(db.call("clientWrite.answer", &other_device)?["writeStatus"], "unknown");
    let second = db.call("room.create", &create)?;
    assert_ne!(second["result"]["room"], first["result"]["room"]);
    assert_eq!(db.call("clientWrite.answer", &id)?, second);
    create["members"] = json!([]);
    let refusal = db.call("room.create", &create)?;
    assert_eq!(refusal["writeStatus"], "refused");
    assert_eq!(db.call("clientWrite.answer", &id)?, refusal);
    assert_eq!(db.one("SELECT count(*) AS n FROM rooms", [])?.n("n"), 2);
    Ok(())
}

#[test]
fn group_edit_preserves_manual_seat_names_until_save_then_uses_thread_or_group_title() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let team = db.call("room.create", &json!({"name":"班","members":[lab.a["bot"],lab.b["bot"]]}))?;
    let group = team.s("room");
    let unnamed = call_owner(db, "bots.groups.newThread", json!({"groupId":group}))?;
    let named = db.call("room.thread", &json!({"room":group,"name":"議題"}))?;
    let seat = unnamed.s("chat");
    db.call("chat.rename", &json!({"chat":seat,"title":"手動名"}))?;
    assert_eq!(Store::open(&db.root)?.chat(seat)?["title"], "手動名");
    db.call("chat.rename", &json!({"chat":named["chat"],"title":"手動名"}))?;
    let args = json!({"room":group,"name":"別の班","members":[lab.a["bot"],lab.b["bot"]]});
    db.call("room.update", &args)?;
    assert_eq!(db.chat(seat)?["title"], "別の班");
    assert_eq!(db.chat(named.s("chat"))?["title"], "議題");
    db.exec(&format!("CREATE TRIGGER fixture_fail_title BEFORE UPDATE OF title ON chats WHEN OLD.id='{seat}' BEGIN SELECT RAISE(ABORT,'fixture'); END"), [])?;
    let changes = db.call("room.update", &json!({"room":group,"name":"最終","members":[lab.a["bot"],lab.b["bot"]]}))?;
    assert_eq!(changes["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(db.chat(seat)?["title"], "別の班");
    assert_eq!(db.chat(team.s("chat"))?["title"], "最終");
    db.call("room.update", &json!({"room":group,"name":"最終","members":[lab.b["bot"]]}))?;
    assert!(db.call("chat.rename", &json!({"chat":seat,"title":"退室済み"})).is_err());
    assert!(db.call("stop", &json!({"chat":seat})).is_err());
    assert!(db.call("snapshot", &json!({"chat":seat})).is_ok());
    Ok(())
}

#[test]
fn group_edit_v64_migration_preserves_group_state() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let team = db.call("room.create", &json!({"name":"既存","folder":"Team","members":[lab.a["bot"],lab.b["bot"]]}))?;
    let group_id = team.s("room");
    let thread = db.call("room.thread", &json!({"room":group_id,"name":"議題"}))?;
    let before = db.call("snapshot", &json!({"chat":team["chat"]}))?;
    super::worker_control::remove_worker_tables(db)?;
    db.exec("DROP TABLE group_write_answers", [])?;
    db.conn.pragma_update(None, "user_version", 64)?;
    let migrated = Store::open(&db.root)?;
    let after = migrated.call("snapshot", &json!({"chat":team["chat"]}))?;
    for key in ["bots","rooms","chats","folders","environmentId"] {
        assert_eq!(after[key], before[key], "{key}");
    }
    assert_eq!(migrated.chat(thread.s("chat"))?["title"], "議題");
    let version: u32 = migrated.conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    assert_eq!(version, 67);
    assert_eq!(migrated.one("SELECT count(*) n FROM group_write_answers", [])?.n("n"), 0);
    let legacy_name = "A".repeat(70);
    migrated.exec("UPDATE rooms SET name=? WHERE id=?", params![legacy_name,group_id])?;
    let saved = migrated.call("room.update", &json!({"room":group_id,"name":legacy_name,"members":[lab.a["bot"]]}))?;
    assert_eq!(saved["group"]["name"], legacy_name);
    Ok(())
}

#[test]
fn group_edit_origin_and_alias_receipts_preserve_owner_scope() -> Result<()> {
    let lab = Lab::new()?;
    let other = Lab::new()?;
    let db = &lab.db;
    let env = servers::identity(db)?;
    assert!(other.db.call("room.create", &json!({"name":"迷子","members":[other.a["bot"]],"expectedEnvironment":env})).is_err());
    assert!(db.call("room.create", &json!({"name":"迷子","members":[lab.a["bot"]],"expectedEnvironment":env,"expectedRoot":other.db.root})).is_err());
    assert!(db.call("snapshot", &json!({"expectedEnvironment":env,"expectedRoot":other.db.root})).is_err());
    let input = json!({"name":"班","botIds":[lab.a["bot"]],"clientWriteId":"one"});
    let a = call_owner(db, "bots.groups.create", input.clone())?;
    assert_eq!(a["group"]["name"], "班");
    let lookup = json!({"method":"bots.groups.create","clientWriteId":"one"});
    assert_eq!(call_owner(db, "clientWrite.answer", lookup.clone())?, a);
    let copy = Lab::new()?;
    let directory = copy.db.root.join("copy");
    fs::create_dir(&directory)?;
    db.exec("VACUUM INTO ?", [directory.join("bots.sqlite").to_string_lossy().as_ref()])?;
    let duplicate = Store::open(&directory)?;
    assert_eq!(servers::identity(&duplicate)?, env);
    assert!(call_owner(&duplicate, "clientWrite.answer", lookup.clone()).is_err());
    let b = call_owner(db, "bots.groups.create", input.clone())?;
    assert_ne!(a["room"], b["room"]);
    assert_eq!(call_owner(db, "clientWrite.answer", lookup.clone())?, b);
    let mut wrong_device = lookup.clone();
    wrong_device["clientDeviceId"] = json!("other");
    assert!(call_owner(db, "clientWrite.answer", wrong_device).is_err());
    let mut invalid = input;
    invalid["botIds"] = json!([]);
    let refusal = call_owner(db, "bots.groups.create", invalid).unwrap_err().to_string();
    assert_eq!(call_owner(db, "clientWrite.answer", lookup).unwrap_err().to_string(), refusal);
    Ok(())
}

#[test]
fn group_edit_publication_failure_reports_a_committed_group() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let revision = db.root.join("updates/revision");
    fs::remove_file(&revision)?;
    fs::create_dir(&revision)?;
    let team = db.call("room.create", &json!({"name":"班","members":[lab.a["bot"]]}))?;
    assert!(team["errors"].as_array().is_some_and(|warnings| !warnings.is_empty()));
    assert_eq!(db.one("SELECT count(*) AS n FROM rooms", [])?.n("n"), 1);
    let edit = db.call("room.update", &json!({"room":team["room"],"name":"改名","members":[lab.a["bot"]]}))?;
    assert_eq!(edit["group"]["revision"], team["group"].n("revision") + 1);
    assert!(edit["errors"].as_array().is_some_and(|warnings| !warnings.is_empty()));
    let tracked = db.call("room.create", &json!({"name":"受付","members":[lab.a["bot"]],
        "clientWriteId":"request","clientDeviceId":"test"}))?;
    assert_eq!(tracked["writeStatus"], "accepted");
    assert!(tracked["result"]["errors"].as_array().is_some_and(|warnings| !warnings.is_empty()));
    let answer = db.call("clientWrite.answer", &json!({"method":"room.create","clientWriteId":"request","clientDeviceId":"test"}))?;
    assert_eq!(answer["result"]["chat"], tracked["result"]["chat"]);
    assert_eq!(answer["result"]["errors"], tracked["result"]["errors"]);
    assert_eq!(db.one("SELECT count(*) AS n FROM rooms", [])?.n("n"), 2);
    Ok(())
}

#[test]
fn group_edit_title_rollback_leaves_the_entire_roster_and_rooms_unchanged() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    registered(db)?;
    let group = with_roster(db, "room.create", &json!({"name":"前","members":[lab.a["bot"],lab.b["bot"]],
        "remoteBots":[remote("c","Ubuntu")]}))?;
    let room = group.s("room");
    db.call("room.thread", &json!({"room":room,"name":"議題"}))?;
    let before = |db: &Store| -> Result<V> {
        Ok(json!({"rooms":db.rows("SELECT * FROM rooms ORDER BY id",[])?,
            "chats":db.rows("SELECT id, title, room, closed, seat FROM chats ORDER BY id",[])?,
            "seats":db.rows("SELECT * FROM peer_seats ORDER BY room, seat",[])?}))
    };
    let old = before(db)?;
    let seat = group.s("chat");
    db.exec(&format!("CREATE TRIGGER fixture_abort_group BEFORE UPDATE OF title ON chats WHEN OLD.id='{seat}' BEGIN SELECT RAISE(ROLLBACK,'fixture'); END"), [])?;
    let err = db.call("room.update", &json!({"room":room,"name":"後","members":[lab.a["bot"],lab.c["bot"]],"remoteBots":[]})).unwrap_err();
    assert!(format!("{err:#}").contains("保存が取り消されました"));
    assert_eq!(before(&Store::open(&db.root)?)?, old);
    Ok(())
}

#[test]
fn group_edit_disabled_hosts_and_nonroot_rosters_leave_groups_unchanged() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    registered(db)?;
    let group = with_roster(db, "room.create", &json!({"name":"前","members":[lab.a["bot"],lab.b["bot"]],
        "remoteBots":[remote("c","Ubuntu")]}))?;
    let thread = db.call("room.thread", &json!({"room":group["room"],"name":"議題"}))?;
    let extra = json!({"room":group["room"],"name":"重複","members":[lab.a["bot"]],
        "remoteBots":[remote("c","Ubuntu")]});
    assert!(db.call("room.create", &extra).is_err());
    assert!(call_owner(db, "bots.groups.create", json!({"groupId":group["room"],"name":"重複",
        "botIds":[lab.a["bot"]],"remoteBots":[remote("c","Ubuntu")]})).is_err());
    assert!(db.call("room.update", &json!({"room":thread["room"],"name":"誤り","members":[lab.a["bot"]]})).is_err());
    assert!(call_owner(db, "bots.groups.update", json!({"groupId":group["room"],"threadId":thread["room"],
        "revision":1,"botIds":[lab.a["bot"]]})).is_err());
    db.exec("INSERT INTO settings(name,value) VALUES('mods/off/bots','true')", [])?;
    assert!(db.call("room.create", &json!({"name":"無効","members":[lab.a["bot"]]})).is_err());
    assert!(db.call("room.update", &json!({"room":group["room"],"name":"無効","members":[lab.a["bot"]]})).is_err());
    assert_eq!(members_and_revision(db, thread.s("room"))?, (2,1));
    db.exec("DELETE FROM settings WHERE name='mods/off/bots'", [])?;
    db.call("room.update", &json!({"room":group["room"],"name":"後","members":[lab.a["bot"]],"remoteBots":[]}))?;
    assert_eq!(members_and_revision(db, group.s("room"))?, (1,2));
    assert_eq!(members_and_revision(db, thread.s("room"))?, (1,2));
    Ok(())
}

fn members_and_revision(db: &Store, room: &str) -> Result<(usize, i64)> {
    Ok((rooms::members(db, room)?.len(), db.one("SELECT revision FROM rooms WHERE id=?", [room])?.n("revision")))
}

#[test]
fn group_edit_members_only_does_not_recreate_old_folders_or_sidebar_ranks() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    for (operation, folder_after) in ["rename", "move", "delete"].into_iter().zip(["G","",""]) {
        let team = db.call("room.create", &json!({"name":"班","folder":"F","members":[lab.a["bot"]]}))?;
        let room = team.s("room");
        if operation == "rename" {
            db.exec("UPDATE folders SET name='G' WHERE name='F'", [])?;
            db.exec("UPDATE rooms SET folder='G' WHERE id=?", [room])?;
        } else {
            db.exec("UPDATE rooms SET folder='' WHERE id=?", [room])?;
            db.exec("DELETE FROM folders WHERE name='F'", [])?;
        }
        let rank = format!("sidebar.rank/room/{room}");
        db.exec("INSERT INTO settings(name,value) VALUES(?,'17')", [&rank])?;
        call_owner(db, "bots.groups.update", json!({"groupId":room,"revision":team["group"]["revision"],
            "botIds":[lab.a["bot"],lab.b["bot"]]}))?;
        assert_eq!(db.one("SELECT folder FROM rooms WHERE id=?", [room])?["folder"], folder_after);
        assert_eq!(db.one("SELECT value FROM settings WHERE name=?", [&rank])?["value"], "17");
        assert!(!db.has("SELECT 1 FROM folders WHERE name='F'", [])?);
    }
    Ok(())
}

#[test]
fn group_edit_receipts_keep_scopes_and_the_latest_started_attempt() -> Result<()> {
    use rooms::write_answers::{INTERNAL, answer, create};
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut a = json!({"name":"班","members":[lab.a["bot"]],"method":INTERNAL,"clientWriteId":"one",
        "clientDeviceId":"desktop","_groupWriteScope":"a".repeat(64)});
    let mut b = a.clone();
    b["_groupWriteScope"] = json!("b".repeat(64));
    let first = create(db, INTERNAL, &a, |first| {
        assert_eq!(answer(db, &a)?["writeStatus"], "pending");
        let b_result = db.call(INTERNAL, &b)?;
        assert_eq!(answer(db, &b)?, b_result);
        assert_eq!(answer(db, &a)?["writeStatus"], "pending");
        let last = db.call(INTERNAL, &a)?;
        assert_eq!(last["writeStatus"], "accepted");
        // Simulate the first write finishing after the repeated submission.
        // Both writes run, but the old completion cannot overwrite the answer.
        let result = json!({"chat":"first","group":{"id":"old"}});
        db.tx(true, || first.accept(db, &result))?;
        first.finish(db, &json!({"chat":"first","group":{"id":"old"},"errors":["late warning"]}))?;
        assert_eq!(answer(db, &a)?, last);
        Ok(last)
    })?;
    assert_eq!(first["writeStatus"], "accepted");
    a["clientDeviceId"] = json!("other");
    assert_eq!(answer(db, &a)?["writeStatus"], "unknown");
    assert_eq!(db.one("SELECT count(*) AS n FROM rooms", [])?.n("n"), 2);
    Ok(())
}

#[test]
fn group_edit_thread_saves_update_current_names_across_rooms_and_leave_old_seats() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = db.call("room.create", &json!({"name":"班","members":[lab.a["bot"],lab.b["bot"]],"mode":"mention"}))?;
    let rid = group.s("room");
    let one = call_owner(db, "bots.groups.newThread", json!({"groupId":rid}))?;
    let old_id = one.s("chat");
    db.call("chat.rename", &json!({"chat":old_id,"title":"過去名"}))?;
    db.call("room.update", &json!({"room":rid,"name":"班","members":[lab.b["bot"]],"mode":"mention"}))?;
    db.call("room.update", &json!({"room":rid,"name":"班","members":[lab.a["bot"],lab.b["bot"]],"mode":"mention"}))?;
    let first = rooms::members(db, one.s("room"))?[0].s("id").to_owned();
    assert_ne!(first, old_id);
    db.call("chat.rename", &json!({"chat":first,"title":"手動名"}))?;
    let two = call_owner(db, "bots.groups.newThread", json!({"groupId":rid}))?;
    assert_eq!(db.chat(&first)?["title"], "班");
    db.call("chat.rename", &json!({"chat":first,"title":"手動名"}))?;
    call_owner(db, "bots.groups.renameThread", json!({"groupId":rid,"threadId":two["room"],"name":"議題"}))?;
    assert_eq!(db.chat(two.s("chat"))?["title"], "議題");
    assert_eq!(db.chat(&first)?["title"], "班");
    db.call("chat.rename", &json!({"chat":two["chat"],"title":"手動名"}))?;
    db.call("room.post", &json!({"room":one["room"],"body":"最初の投稿"}))?;
    assert_eq!(db.chat(&first)?["title"], "最初の投稿");
    assert_eq!(db.chat(two.s("chat"))?["title"], "議題");
    assert_eq!(db.chat(old_id)?["title"], "過去名");
    Ok(())
}

#[test]
fn group_edit_removing_last_remote_seat_allows_local_namesakes() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    registered(db)?;
    db.exec("UPDATE bots SET name='D''Art' WHERE id=?", [lab.a.s("bot")])?;
    db.exec("UPDATE bots SET name='D’Art' WHERE id=?", [lab.b.s("bot")])?;
    let team = with_roster(db, "room.create", &json!({"name":"混成","members":[lab.a["bot"]],
        "remoteBots":[remote("c","Ubuntu")]}))?;
    let rid = team.s("room");
    let thread = db.call("room.thread", &json!({"room":rid,"name":"議題"}))?;
    let mut edit = json!({"room":rid,"name":"混成","members":[lab.a["bot"],lab.b["bot"]]});
    assert!(db.call("room.update", &edit).unwrap_err().to_string().contains("同じ名前"));
    edit["remoteBots"] = json!([]);
    db.call("room.update", &edit)?;
    assert!(peer::roster::members(db, rid)?.is_empty());
    assert!(peer::roster::members(db, thread.s("room"))?.is_empty());
    assert_eq!(members_and_revision(db, rid)?, (2,2));
    Ok(())
}

#[test]
fn group_edit_inventory_carries_the_same_origin_as_snapshot() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let snap = db.call("snapshot", &json!({}))?;
    let settings = db.call("bots.connectors.inventory", &json!({}))?;
    for key in ["root", "environmentId", "groupBindingProtocol"] {
        assert!(!settings[key].is_null(), "{key}");
        assert_eq!(settings[key], snap[key], "{key}");
    }
    assert_eq!(settings["bots"][0]["id"], snap["bots"][0]["id"]);
    assert!(settings["bots"].as_array().unwrap().iter().any(|bot| {
        bot["id"] == lab.a["bot"] && bot["homeSession"] == lab.a["chat"]
    }));
    Ok(())
}

#[test]
fn group_edit_delete_checks_the_source_before_preview_archive_and_confirmation() -> Result<()> {
    let main = Lab::new()?;
    let db = &main.db;
    let team = db.call("room.create", &json!({"name":"班","members":[main.a["bot"],main.b["bot"]]}))?;
    let room = team.s("room");
    let env = servers::identity(db)?;
    let expected = json!({"room":room,"expectedEnvironment":env,"expectedRoot":db.root});
    let preview = db.call("bots.groups.delete", &expected)?;
    let target = Lab::new()?;
    let copy = target.db.root.join("copy");
    fs::create_dir(&copy)?;
    db.exec("VACUUM INTO ?", [copy.join("bots.sqlite").to_string_lossy().as_ref()])?;
    // Copy the notification value too, so the deletion token proves origin,
    // independently of the UI's optional expectedEnvironment/expectedRoot.
    fs::create_dir(copy.join("updates"))?;
    fs::copy(db.root.join("updates/revision"), copy.join("updates/revision"))?;
    let other = Store::open(&copy)?;
    assert_eq!(servers::identity(&other)?, env);
    assert!(other.call("room.delete", &expected).is_err());
    assert!(other.call("bots.groups.delete", &expected).is_err());
    let mut confirm = expected.clone();
    confirm["confirm"] = preview["confirm"].clone();
    assert!(other.call("bots.groups.delete", &confirm).is_err());
    assert!(other.call("bots.groups.delete", &json!({"room":room,"confirm":preview["confirm"]})).is_err());
    for store in [db, &other] {
        assert_eq!(members_and_revision(store, room)?, (2, 1));
        let row = store.one("SELECT * FROM rooms WHERE id=?", [room])?;
        assert!(!row.yes("archived"));
        assert!(!row.s("home").is_empty());
    }
    db.call("bots.groups.delete", &confirm)?;
    assert!(!db.has("SELECT 1 FROM rooms WHERE id=?", [room])?);
    assert_eq!(members_and_revision(&other, room)?, (2, 1));
    Ok(())
}

#[test]
fn group_edit_new_thread_uses_parent_roster_and_archived_children_remain_history() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let team = db.call("room.create", &json!({"name":"班","mode":"mention","members":[lab.a["bot"],lab.b["bot"]]}))?;
    let room = team.s("room");
    let env = servers::identity(db)?;
    for args in [json!({"botIds":[lab.a["bot"],lab.c["bot"]],"groupId":room}),
        json!({"groupId":room,"expectedEnvironment":"changed"}),
        json!({"groupId":room,"expectedEnvironment":env,"expectedRoot":"/another"})] {
        assert!(call_owner(db, "bots.groups.newThread", args).is_err());
    }
    db.exec("INSERT INTO settings(name,value) VALUES('mods/off/bots','true')", [])?;
    assert!(call_owner(db, "bots.groups.newThread", json!({"groupId":room})).is_err());
    db.exec("DELETE FROM settings WHERE name='mods/off/bots'", [])?;
    let one = call_owner(db, "bots.groups.newThread", json!({"groupId":room,"botIds":[lab.a["bot"],lab.b["bot"]]}))?;
    let two = call_owner(db, "bots.groups.newThread", json!({"groupId":room}))?;
    for id in [room,one.s("room"),two.s("room")] {
        assert_eq!(members_and_revision(db, id)?, (2, 1));
    }
    db.call("room.post", &json!({"room":one["room"],"body":"保管する履歴"}))?;
    db.call("room.delete", &json!({"room":room,"expectedEnvironment":env,"expectedRoot":db.root}))?;
    for id in [room,one.s("room"),two.s("room")] {
        assert!(!rooms::active_group_room(db,id)?);
        assert!(rooms::members(db,id)?.is_empty());
    }
    assert!(db.call("chat.rename", &json!({"chat":one["chat"],"title":"旧席"})).is_err());
    assert!(db.call("stop", &json!({"chat":one["chat"]})).is_err());
    let history = db.call("snapshot", &json!({"chat":one["chat"]}))?;
    assert!(history["messages"].as_array().unwrap().iter().any(|row| row["body"] == "保管する履歴"));
    // A legacy database can still have an unclosed child of an archived root.
    db.exec("UPDATE rooms SET archived=0 WHERE id=?", [one.s("room")])?;
    db.exec("UPDATE chats SET closed=0 WHERE id=?", [one.s("chat")])?;
    assert!(db.call("chat.rename", &json!({"chat":one["chat"],"title":"旧席"})).is_err());
    assert!(db.call("stop", &json!({"chat":one["chat"]})).is_err());
    assert!(db.has("SELECT 1 FROM rooms WHERE id=? AND home IS NOT NULL", [room])?);
    Ok(())
}

#[test]
fn group_edit_close_reports_stop_and_notification_failures_separately() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    for op in ["room.delete", "bots.groups.delete"] {
        let group = db.call("room.create", &json!({"name":"班","members":[lab.a["bot"]]}))?;
        let child = db.call("room.thread", &json!({"room":group["room"],"name":"議題"}))?;
        let chat = child.s("chat");
        // Force the stop attempt to fail before reaching the terminal service.
        db.exec("UPDATE chats SET address='fixture',token='fixture' WHERE id=?", [chat])?;
        fs::create_dir(db.root.join(format!("launch-{chat}.lock")))?;
        let signal = db.root.join("updates/revision");
        fs::remove_file(&signal)?;
        fs::create_dir(&signal)?;
        let mut args = json!({"room":group["room"]});
        if op == "bots.groups.delete" {
            args["confirm"] = db.call(op, &args)?["confirm"].clone();
        }
        let result = db.call(op, &args)?;
        assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
        assert!(result["warnings"][0].as_str().unwrap().contains("更新を通知できません"));
        assert_eq!(result["errors"].as_array().unwrap().len(), 1);
        assert!(!rooms::active_group_room(db, group.s("room"))?);
        assert!(!rooms::active_group_room(db, child.s("room"))?);
        fs::remove_dir(signal)?;
    }
    Ok(())
}
