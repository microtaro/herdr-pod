use super::*;

fn invoke(db: &Store, args: &[&str]) -> Result<V> {
    profile_cli::run(
        db,
        &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        None,
    )
}

#[test]
fn work_and_asks_cli_scope() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let list = invoke(db, &["work", "list", "--bot", "統括", "--json"])?;
    assert_eq!(list["botName"], "統括");
    assert_eq!(list["items"], json!([]));
    assert!(invoke(db, &["work", "list"]).is_err());
    assert!(invoke(db, &["work", "forget", "--bot", "統括"]).is_err());
    assert!(invoke(db, &["asks", "--json"]).is_err());
    Ok(())
}

#[test]
fn profile_creation_is_remembered_per_target_and_device() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let source = json!({"name":"ＰＲ係", "agent":"codex", "profileCreate":true, "greet":false,
        "clientWriteId":uid(),"clientDeviceId":uid(),"expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root});
    let result = db.call("bot.save", &source)?;
    let mut second = source.clone();
    second["name"] = json!("二重作成しない");
    assert_eq!(db.call("bot.save", &second)?, result);
    assert!(!db.has("SELECT 1 FROM bots WHERE name='二重作成しない'", [])?);
    let mut question = source.clone();
    question["method"] = json!("bot.save");
    let lookup = db.call("clientWrite.answer", &question)?;
    assert_eq!(lookup["result"], result);
    question["clientDeviceId"] = json!(uid());
    assert_eq!(
        db.call("clientWrite.answer", &question)?["writeStatus"],
        "unknown"
    );
    let mut rejected = source.clone();
    rejected["clientWriteId"] = json!(uid());
    rejected["name"] = json!(" ｐｒ係 ");
    assert!(db.call("bot.save", &rejected).is_err());
    rejected["method"] = json!("bot.save");
    assert_eq!(
        db.call("clientWrite.answer", &rejected)?["writeStatus"],
        "refused"
    );
    second["expectedRoot"] = json!("other root");
    assert!(db.call("bot.save", &second).is_err());
    assert!(
        db.call(
            "bot.save",
            &json!({"name":"あ".repeat(65),"profileCreate":true,"greet":false})
        )
        .is_err()
    );
    assert!(
        db.call(
            "bot.save",
            &json!({"name":"  ","profileCreate":true,"greet":false})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn profile_template_name_seed_and_rename_preserve_home() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let made = db.call(
        "bot.save",
        &json!({"name":"PR レビュー 2", "profileCreate":true,"greet":false,
        "templateNameShown":"PR レビュー","fromTemplate":{"id":"pr-review","skills":[]},
        "seed":{"purpose":"edited role","templateId":"pr-review"}}),
    )?;
    let before = db.call("profile", &made)?;
    let dir = Path::new(before.s("home"));
    assert!(dir.ends_with("pull-request-review-2"));
    assert!(dir.join("import/shared-setup.json").is_file());
    assert!(!dir.join("skills/pr-review-checklist").exists());
    assert!(before.s("role").contains("edited role"));
    assert!(!before.s("role").contains("- 報告先"));
    assert_eq!(before["members"], json!([]));
    assert_eq!(before["stale_days"], 5);
    let mut control = json!({"bot":made["bot"],"revision":before["revision"],
        "updates":{"name":"New profile", "face":"D1", "color":"#b3dbf4", "outfit":"", "portrait":"", "emoji":""}});
    let result = db.call("bot.controls", &control)?;
    assert_eq!(result["name"], "New profile");
    assert_eq!(result["avatarRevision"], before.n("avatar_revision") + 1);
    assert!(db.call("bot.controls", &control).is_err());
    control["revision"] = result["revision"].clone();
    control["updates"] = json!({"name":"東"});
    assert!(db.call("bot.controls", &control).is_err());
    control["updates"] = json!({"name":"different"});
    control["expectedEnvironment"] = json!("wrong");
    assert!(db.call("bot.controls", &control).is_err());
    let after = db.call("profile", &made)?;
    assert_eq!(after["home"], before["home"]);
    assert_eq!(after["role"], before["role"]);
    assert_eq!(after["name"], "New profile");
    Ok(())
}

#[test]
fn profile_members_use_workspace_and_owner_revision() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let edit = |updates: V| {
        db.call(
            "bot.controls",
            &json!({"bot":id,"revision":db.bot(id)?["revision"],"updates":updates}),
        )
    };
    db.exec("INSERT INTO github_accounts VALUES('5','test',NULL)", [])?;
    for repo in ["1", "2"] {
        db.exec("INSERT INTO github_routes(owner,repo_id,repo,bot,handle,members,created,since)
                 VALUES('5',?1,'user/repo'||?1,?2,'x',?3,'0','0')",
            params![repo, id, json!([{"userId":"1","login":"someone"}]).to_string()])?;
    }
    let before = db.rows("SELECT * FROM github_routes ORDER BY id", [])?;
    let member = json!({"id":"1","source":"github","workspaceId":"1"});
    assert_eq!(edit(json!({"addMembers":[member]}))?["members"], json!([member]));
    assert_eq!(edit(json!({"removeMembers":[member]}))?["members"], json!([]));
    let old = db.bot(id)?["revision"].clone();
    let one = json!({"id":"1","source":"slack","workspaceId":"one"});
    let two = json!({"id":"1","source":"slack","workspaceId":"two"});
    assert_eq!(
        edit(json!({"addMembers":[one,two,one]}))?["members"],
        json!([one, two])
    );
    assert!(db.call("bot.controls", &json!({"bot":id,"revision":old,"updates":{"removeMembers":[one,two]}})).is_err());
    assert_eq!(edit(json!({"removeMember":one}))?["members"], json!([two]));
    assert_eq!(edit(json!({"removeMembers":[two]}))?["members"], json!([]));
    assert_eq!(db.rows("SELECT * FROM github_routes ORDER BY id", [])?, before);
    let many = (0..201)
        .map(|id| json!({"source":"slack","workspaceId":"w","id":id.to_string()}))
        .collect::<Vec<_>>();
    assert!(edit(json!({"addMembers":many})).is_err());
    assert_eq!(db.profile(db.bot(id)?)?["members"], json!([]));
    assert!(
        call_local(
            db,
            "bots.update",
            json!({"botId":id,"updates":{"addMembers":[one]}}),
            Some("other")
        )
        .is_err()
    );
    assert!(
        call_local(
            db,
            "bot.controls",
            json!({"bot":id,"updates":{"permission":"full-access"}}),
            Some("other")
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn profile_import_keeps_reply_in_file_and_freezes_only_chosen_items() -> Result<()> {
    import_chosen_items(false)
}

#[test]
fn composer_plan_import_after_exit() -> Result<()> {
    import_chosen_items(true)
}

fn import_chosen_items(versioned:bool) -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let dir = db.root.join("exports");
    fs::create_dir(&dir)?;
    let file = dir.join("extra.txt");
    fs::write(&file, "hello")?;
    let made = db.call("bot.save",&json!({"name":"imported","profileCreate":true,"greet":false,
        "importFrom":{"app":"export","path":file,"name":"original","files":[dir,file],"reply":"  old answer  "}}))?;
    let bot = db.bot(made.s("bot"))?;
    let prefs: V = serde_json::from_str(bot.s("preferences"))?;
    assert_eq!(prefs["importedFrom"]["path"], json!(dir));
    assert_eq!(prefs["importedFrom"]["files"], json!([file]));
    assert_eq!(prefs["importedFrom"]["reply"], true);
    assert!(!bot.s("preferences").contains("old answer"));
    let manifest: V = serde_json::from_slice(&fs::read(
        Path::new(bot.s("home")).join("import/selection.json"),
    )?)?;
    assert_eq!(manifest, prefs["importedFrom"]);
    assert!(
        db.call(
            "bot.save",
            &json!({"name":"invalid","profileCreate":true,
        "importFrom":{"app":"export","path":file,"name":"old","files":"not a list"}})
        )
        .is_err()
    );
    assert_eq!(
        fs::read_to_string(Path::new(bot.s("home")).join("import/old-bot-reply.md"))?,
        "old answer\n"
    );
    let plan = json!({"app":"export","name":"old","items":[{"group":"comes","what":"A","why":"use"},
        {"group":"changed","what":"B","why":"check"},{"group":"stays","what":"C","why":"private"}]});
    assert!(
        call_owner(
            db,
            "bots.import.plan",
            json!({"callerSessionId":made["chat"],"plan":plan})
        )
        .is_err()
    );
    db.exec(
        "UPDATE chats SET token='actor' WHERE id=?",
        [made.s("chat")],
    )?;
    let actor = db.chat(made.s("chat"))?;
    let card = db.tx(true, || local::record_import(db, &actor, "plan", &plan))?;
    db.exec("UPDATE chats SET token=NULL WHERE id=?", [made.s("chat")])?;
    let mut send = json!({"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?,
        "chat":made["chat"],"importPlan":card["messageId"],"selected":[2],
        "body":"選択した項目を取り込んでください。次の項目は除外してください。\nB"});
    let mut fx = Effects::default();
    assert!(
        db.tx(true, || rooms::change(
            db,
            "chat.sendChecked",
            &send,
            &mut fx
        ))
        .is_err()
    );
    send["selected"] = json!([0]);
    send["chat"] = lab.a["chat"].clone();
    assert!(
        db.tx(true, || rooms::change(
            db,
            "chat.sendChecked",
            &send,
            &mut fx
        ))
        .is_err()
    );
    send["chat"] = made["chat"].clone();
    if versioned {
        let chat=made.s("chat");
        db.exec("UPDATE bots SET agent='codex',permission='ask' WHERE id=?",[made.s("bot")])?;
        db.exec("UPDATE chats SET agent='codex',model='known' WHERE id=?",[chat])?;
        let origin=|version,args| super::queue::mode_request(db,chat,version,args);
        let submit=|p:&V| db.tx(true,||rooms::change(db,"chat.sendChecked",p,&mut Effects::default()));
        send["nonce"]=json!("import-test");
        db.call("chat.setInteractionMode",&origin(0,json!({"mode":"plan"}))?)?;
        assert!(submit(&origin(1,send.clone())?).is_err());
        db.call("chat.setInteractionMode",&origin(1,json!({"mode":"default"}))?)?;
        assert!(submit(&origin(1,send.clone())?).is_err());
        send=origin(2,send)?;
        for (key,value) in [("selected",json!([1])),("botId",lab.a["bot"].clone()),("body",json!("変更"))] {
            let mut invalid=send.clone();
            invalid[key]=value;
            assert!(submit(&invalid).is_err());
        }
    }
    db.tx(true, || {
        rooms::change(db, "chat.sendChecked", &send, &mut fx)
    })?;
    assert!(
        db.tx(true, || rooms::change(
            db,
            "chat.sendChecked",
            &send,
            &mut fx
        ))
        .is_err()
    );
    let row = db.one(
        "SELECT card FROM messages WHERE id=?",
        params![card["messageId"]],
    )?;
    let stored: V = serde_json::from_str(row.s("card"))?;
    assert_eq!(stored["botImportPlan"]["selected"], json!([0]));
    Ok(())
}

#[test]
fn profile_kickoff_rejects_modified_and_concurrent_retries() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    let prompt = "saved setup";
    let mid = db.add(cid, "setup", prompt, true, &json!({"purpose":"greeting"}))?;
    db.exec(
        "INSERT INTO settings(name,value) VALUES(?,?)",
        params![
            format!("bot.kickoff/{cid}"),
            hash(&json!([cid, prompt]).to_string())
        ],
    )?;
    db.exec(
        "UPDATE messages SET delivery='failed', body='changed' WHERE id=?",
        [mid],
    )?;
    let mut fx = Effects::default();
    assert!(!chats::retry_kickoff(db, cid, true, &mut fx)?);
    db.exec(
        "UPDATE messages SET body=? WHERE id=?",
        params![prompt, mid],
    )?;
    assert!(chats::retry_kickoff(db, cid, false, &mut fx)?);
    assert!(!chats::retry_kickoff(db, cid, true, &mut fx)?);
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [mid])?;
    assert!(!chats::retry_kickoff(db, cid, false, &mut fx)?);
    assert!(chats::retry_kickoff(db, cid, true, &mut fx)?);
    assert_eq!(fx.wake.len(), 2);
    Ok(())
}

#[test]
fn profile_cli_local_flags_read_and_forget() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let p = db.root.join("notes.txt");
    fs::write(&p, "normal\npassword=hidden\nhello\n")?;
    let text =
        profile_cli::read_command(&["--path".into(), p.display().to_string(), "--json".into()])?;
    assert!(text.s("text").contains("normal"));
    assert!(text.s("text").contains("1 行を除外"));
    assert!(!text.s("text").contains("hidden"));
    let refused = db.root.join("auth.json");
    fs::write(&refused, "{}")?;
    assert!(profile_cli::read_command(&["--path".into(), refused.display().to_string()]).is_err());
    fs::write(&p, vec![0; 512 * 1024 + 1])?;
    assert!(profile_cli::read_command(&["--path".into(), p.display().to_string()]).is_err());
    assert!(
        invoke(
            db,
            &[
                "set",
                "--bot",
                "東",
                "--model",
                "default",
                "--questions",
                "chat"
            ]
        )
        .is_err()
    );
    assert!(invoke(db, &["set", "--all-bots", "--code-work", "default"]).is_err());
    assert!(invoke(db, &["set", "--bot", "東", "--agent", "unsupported"]).is_err());
    invoke(db, &["set", "--all-bots", "--code-work", "self"])?;
    invoke(db, &["set", "--bot", "東", "--questions", "chat"])?;
    let choices = catalog::work_choices(db, &db.bot(lab.b.s("bot"))?)?;
    assert_eq!(choices["questions"], "chat");
    assert_eq!(choices["codeWork"], "self");
    assert!(invoke(db, &["memory", "forget", "--bot", "東", "--fact", "absent"]).is_err());
    let bot = db.call(
        "bot.save",
        &json!({"name":"Recall","memory":"- near\n- away\n"}),
    )?;
    invoke(
        db,
        &["memory", "forget", "--bot", "RECALL", "--fact", "near"],
    )?;
    assert_eq!(db.call("profile", &bot)?["memory"], "- away\n");
    assert!(invoke(db, &["import", "plan", "--file", "empty"]).is_err());
    Ok(())
}

#[test]
fn profile_delete_requires_same_destination_and_retains_files() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut p = json!({"bot":lab.b["bot"],"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    let preview = db.call("bots.delete", &p)?;
    let home = Path::new(preview.s("home"));
    assert_eq!(preview["deleteFolder"], false);
    assert!(
        preview["draftChats"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == lab.b["chat"])
    );
    p["confirm"] = preview["confirm"].clone();
    p["expectedEnvironment"] = json!("other");
    assert!(db.call("bots.delete", &p).is_err());
    p["expectedEnvironment"] = json!(servers::identity(db)?);
    let done = db.call("bots.delete", &p)?;
    assert_eq!(done["retainedFolder"], preview["home"]);
    assert!(home.join("SOUL.md").is_file() && home.join("MEMORY.md").is_file());
    assert!(db.bot(lab.b.s("bot")).is_err());
    Ok(())
}

#[test]
fn profile_cards_count_utf16_and_keep_owner_selection_private() -> Result<()> {
    let mut payload = json!({"app":" export ","name":"旧担当","selected":[0],"botId":"wrong",
        "items":[{"group":"comes","what":"あ".repeat(120),"why":" 確認 ","extra":"unused"}]});
    let card = local::import_card("plan", &payload, "owner")?;
    let plan = &card["botImportPlan"];
    assert_eq!(plan["app"], "export");
    assert_eq!(plan["botId"], "owner");
    assert_eq!(plan["items"][0]["why"], "確認");
    assert!(plan.get("selected").is_none() && plan["items"][0].get("extra").is_none());
    payload["items"][0]["what"] = json!("😀".repeat(61));
    assert!(local::import_card("plan", &payload, "owner").is_err());
    let summary = json!({"app":"export","name":"担当","created":[{"kind":"memory","what":"あ".repeat(80)}],
        "stayed":[" 設定 "],"paused":3});
    let card = local::import_card("done", &summary, "owner")?;
    assert_eq!(card["botImportDone"]["stayed"], json!(["設定"]));
    Ok(())
}

#[test]
fn profile_manual_portrait_is_not_a_generated_mascot() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let dir = db.root.join("mods/bots");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("mod.json"), "{}")?;
    let made = db.call(
        "bot.save",
        &json!({"name":"portrait","face":"A1","greet":false,"profileCreate":true}),
    )?;
    let id = &made["bot"];
    let rev = catalog::picture(db, &made)?;
    let mut save = json!({"home":db.root,"bot":id,
        "png":"iVBORw0KGgoAAAANSUhEUgAAAgAAAAIAAQAAAADcA+lXAAAANklEQVR42u3BAQEAAACCIP+vbkhAAQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB8G4IAAAFjdVCkAAAAAElFTkSuQmCC",
        "pictureRevision":rev["avatarRevision"]});
    assert!(db.call("local.avatar", &save).is_err());
    save["expectedAvatarEpoch"] = rev["avatarEpoch"].clone();
    db.call("local.avatar", &save)?;
    let mut update = json!({"botId":id,"updates":{"avatarColor":"#abcdef","lookAtRevision":rev["avatarRevision"],
        "lookAtEpoch":rev["avatarEpoch"]}});
    call_owner(db, "bots.update", update.clone())?;
    let mascot = catalog::picture(db, &made)?;
    assert_eq!(mascot["avatar"], "mascot:A1");
    save["pictureRevision"] = V::Null;
    save["expectedAvatarEpoch"] = V::Null;
    let manual = db.call("local.avatar", &save)?;
    update["updates"]["lookAtRevision"] = mascot["avatarRevision"].clone();
    assert!(call_owner(db, "bots.update", update).is_err());
    assert_eq!(catalog::picture(db, &made)?["portrait"], manual["portrait"]);
    Ok(())
}

#[test]
fn profile_relay_excludes_local_identity_and_card_writes() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let bot = lab.a.s("bot");
    let frame = |v| rpc::machines::inspect_profile_frame(db, v);
    let before = db.bot(bot)?;
    for name in ["bot.save", "bots.create", "import.selection"] {
        let args = json!({"name":"remote","importFrom":{"app":"export","path":db.root,"name":"copy"}});
        assert!(frame(json!({"method":name,"params":args})).is_err());
    }
    for name in [
        "bot.controls",
        "bot.save",
        "bots.delete",
        "mods.workDefaults",
        "bots.work.list",
    ] {
        assert!(frame(json!({"method":name,"localCaller":"local","params":{"bot":bot}})).is_err());
    }
    for name in [
        "bots.import.plan",
        "bots.import.done",
        "local.plan",
        "local.done",
        "bots.asks",
        "local.forget",
    ] {
        let args = json!({"bot":bot,"callerSessionId":chat,"chat":chat,"body":"unverified"});
        assert!(frame(json!({"method":name,"params":args})).is_err());
        if name != "local.forget" {
            assert!(call_owner(db, name, args).is_err());
        }
    }
    assert!(frame(json!({"method":"bots.work.list","params":{"callerSessionId":chat}})).is_err());
    assert_eq!(
        frame(json!({"method":"bots.work.forget","params":{"callerSessionId":chat}}))?["result"]["forgotten"],
        false
    );
    assert_eq!(db.bot(bot)?, before);
    db.exec("INSERT INTO workspaces(chat,folder,goal,created) VALUES(?,'folder','goal',2)", [chat])?;
    let mut management = json!({"bot":bot,"chat":chat,"expectedRoot":db.root,
        "expectedEnvironment":servers::identity(db)?});
    assert!(frame(json!({"method":"bots.work.forget","params":management})).is_err());
    management["expectedWork"] = json!({"folder":"folder","created":1});
    assert!(call_owner(db, "bots.work.forget", management.clone()).is_err());
    assert!(db.has("SELECT 1 FROM workspaces WHERE chat=?", [chat])?);
    management["expectedWork"]["created"] = json!(2);
    assert_eq!(call_owner(db, "bots.work.forget", management)?["forgotten"], true);
    assert!(!db.has("SELECT 1 FROM workspaces WHERE chat=?", [chat])?);
    assert!(!db.has("SELECT 1 FROM messages WHERE role='import'", [])?);
    db.exec("UPDATE chats SET token='session-a' WHERE id=?", [chat])?;
    db.exec(
        "UPDATE chats SET token='session-b' WHERE id=?",
        [lab.b.s("chat")],
    )?;
    assert!(
        call_owner(
            db,
            "bots.asks",
            json!({"callerSessionId":chat,"botToken":"session-b"})
        )
        .is_err()
    );
    let actor = db.chat(chat)?;
    let record =
        json!({"app":"export","name":"name","items":[{"group":"comes","why":"Y","what":"W"}]});
    db.exec("UPDATE chats SET token='replacement' WHERE id=?", [chat])?;
    assert!(local::record_import(db, &actor, "plan", &record).is_err());
    let fresh = db.chat(chat)?;
    db.exec(
        "INSERT INTO settings(name,value) VALUES('mods/off/bots','1')",
        [],
    )?;
    assert_eq!(
        call_owner(db, "bots.list", json!({}))?["botsEnabled"],
        false
    );
    assert!(db.call("import.sources", &json!({})).is_err());
    assert!(call_owner(db, "bots.import.sources", json!({})).is_err());
    assert!(local::record_import(db, &fresh, "plan", &record).is_err());
    assert!(!db.has("SELECT 1 FROM messages WHERE role='import'", [])?);
    Ok(())
}

#[test]
fn profile_home_retry_checks_receipt_and_target() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("chat");
    let prompt = catalog::kickoff(&json!({}));
    let setup = db.add(id, "setup", &prompt, true, &json!({"purpose":"greeting"}))?;
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [setup])?;
    let mut p = json!({"bot":lab.a["bot"],"expectedChat":lab.b["chat"],"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    assert!(db.call("local.home", &p).is_err());
    p["expectedChat"] = lab.a["chat"].clone();
    p["expectedRoot"] = json!("elsewhere");
    assert!(db.call("local.home", &p).is_err());
    assert!(db.call("local.kickoff", &p).is_err());
    assert!(db.call("home.browse", &p).is_err());
    assert!(db.call("skills", &p).is_err());
    assert_eq!(chats::retry_candidate(db, id, false)?, Some(setup));
    let owner = db.add(id, "owner", "later", true, &V::Null)?;
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [owner])?;
    assert_eq!(chats::retry_candidate(db, id, true)?, None);
    db.exec(
        "INSERT INTO timings(message,started,dispatch_failure) VALUES(?,1,'unconfirmed')",
        [owner],
    )?;
    assert_eq!(chats::retry_candidate(db, id, true)?, None);
    db.exec(
        "UPDATE timings SET dispatch_failure='refused' WHERE message=?",
        [owner],
    )?;
    assert_eq!(chats::retry_candidate(db, id, false)?, None);
    assert_eq!(chats::retry_candidate(db, id, true)?, Some(setup));
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [owner])?;
    assert_eq!(chats::retry_candidate(db, id, true)?, None);
    Ok(())
}

#[test]
fn profile_skill_failure_restores_links_and_scan_order() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let project = db.root.join("workspace");
    fs::create_dir(&project)?;
    let root = db.root.join("old-source");
    let replacement = db.root.join("new-source");
    for src in [&root, &replacement] {
        let folder = src.join(".agents/skills/example");
        fs::create_dir_all(&folder)?;
        fs::write(
            folder.join("SKILL.md"),
            "---\nname: example\ndescription: sample\n---\n",
        )?;
    }
    let change = |source: &Path| {
        db.call(
            "bot.controls",
            &json!({"bot":bot,"revision":db.bot(bot)?["revision"],
        "updates":{"skillProjects":[source]}}),
        )
    };
    db.exec(
        "UPDATE bots SET project=? WHERE id=?",
        params![project, bot],
    )?;
    change(&root)?;
    let dir = Path::new(db.bot(bot)?.s("home")).join("skills");
    let link = catalog::linked_folder(db,&db.bot(bot)?).join("skills/example");
    let saved = platform::link_target(&link)?;
    fs::create_dir(dir.join("private"))?;
    fs::write(dir.join("private/SKILL.md"), "unchanged")?;
    let scan = call_owner(
        db,
        "bots.skillProjects.scan",
        json!({"botId":bot,"repoIds":[root,project,root]}),
    )?;
    assert_eq!(scan["projects"][0]["folder"], json!(project));
    assert_eq!(scan["projects"].as_array().unwrap().len(), 2);
    // A transaction failure while retiring a pre-separation link restores both roots.
    let legacy=dir.join("example");
    platform::symlink(&saved,&legacy)?;
    db.exec("INSERT INTO bot_skill_links VALUES(?, 'example', ?)",params![bot,saved])?;
    db.conn.execute_batch("CREATE TEMP TRIGGER reject_skill BEFORE DELETE ON bot_skill_links BEGIN SELECT RAISE(ABORT,'cancel'); END;")?;
    assert!(change(&replacement).is_err());
    assert_eq!(platform::link_target(&link)?, saved);
    assert_eq!(platform::link_target(&legacy)?, saved);
    assert_eq!(db.call("profile", &lab.a)?["skillProjects"], json!([root]));
    assert_eq!(
        fs::read_to_string(dir.join("private/SKILL.md"))?,
        "unchanged"
    );
    Ok(())
}

#[test]
fn profile_template_offer_and_invalid_export_inputs() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let c = db.chat(lab.a.s("chat"))?;
    let offer = catalog::propose(
        db,
        &c,
        &json!({"name":"Proposed","purpose":"original","templateId":"pr-review"}),
    )?;
    let create = json!({"profileCreate":true,"name":"Edited","greet":false,
        "fromOffer":{"botId":lab.a["bot"],"offerId":offer["offerId"]},
        "seed":{"purpose":"new","watches":"inside","templateId":"pr-review"},
        "fromTemplate":{"id":"pr-review","skills":[]}});
    let made = db.call("bot.save", &create)?;
    assert_eq!(db.call("bot.save", &create)?["bot"], made["bot"]);
    let profile = db.call("profile", &made)?;
    assert!(profile.s("role").contains("inside"));
    let dir = Path::new(profile.s("home"));
    assert!(dir.join("import/shared-setup.json").is_file());
    assert!(!dir.join("skills/pr-review-checklist").exists());
    let listed = call_owner(db, "bots.list", json!({"bot":made["bot"]}))?;
    assert!(
        listed["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["id"] == made["bot"] && b["templateId"] == "pr-review")
    );
    let folder = db.root.join("exports");
    fs::create_dir(&folder)?;
    let file = folder.join("notes.md");
    fs::write(&file, "notes")?;
    assert_eq!(
        db.call("import.selection", &json!({"path":file,"files":[folder]}))?["path"],
        json!(folder)
    );
    for source in [
        json!({"path":folder,"app":"export","name":"old","files":false}),
        json!({"path":folder,"app":"hermes","name":"old","files":[file]}),
    ] {
        assert!(
            call_owner(
                db,
                "bots.create",
                json!({"name":"bad","importFrom":source,"takingOver":true})
            )
            .is_err()
        );
    }
    Ok(())
}

#[test]
fn profile_delete_reports_notification_failure_after_commit() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let chat = lab.a.s("chat");
    db.exec("UPDATE chats SET address='fixture',token='fixture' WHERE id=?", [chat])?;
    fs::create_dir(db.root.join(format!("launch-{chat}.lock")))?;
    let mut params = json!({"bot":id});
    params["confirm"] = db.call("bots.delete", &params)?["confirm"].clone();
    let rev = db.root.join("updates/revision");
    if rev.is_file() {
        fs::remove_file(&rev)?;
    }
    fs::create_dir(&rev)?;
    assert!(db.call("bots.delete", &params).is_err());
    assert_eq!(db.bot(id)?["id"], id);
    params["confirm"] = db.call("bots.delete", &json!({"bot":id}))?["confirm"].clone();
    let deleted = db.call("bots.delete", &params)?;
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["errors"].as_array().unwrap().len(), 1);
    assert!(
        deleted["warnings"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    );
    assert!(db.bot(id).is_err());
    Ok(())
}

#[test]
fn profile_home_retry_uses_history_across_tool_pages() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let second = Store::open(&db.root)?;
    let prompt = catalog::kickoff(&json!({}));
    for (bot, tools) in [(&lab.a, 39), (&lab.b, 40)] {
        let cid = bot.s("chat");
        let mid = db.add(cid, "setup", &prompt, true, &json!({"purpose":"greeting"}))?;
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [mid])?;
        for _ in 0..tools {
            db.add(cid, "tool", "progress", false, &json!({"reply_to":mid}))?;
        }
        let page = db.call("snapshot", &json!({"chat":cid}))?;
        let rows = page["messages"].as_array().unwrap();
        assert_eq!(rows.len(), 40);
        assert_eq!(rows.iter().any(|m| m["id"] == mid), tools == 39);
        let p = json!({"bot":bot["bot"], "expectedChat":cid});
        let mut effects = Effects::default();
        let mut visit = |store: &Store| store.tx(true, || chats::home(store, &p, &mut effects));
        assert!(visit(db)?.yes("retried"));
        assert!(!visit(&second)?.yes("retried"));
        db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [mid])?;
        assert!(!visit(&second)?.yes("retried"));
        assert_eq!(effects.wake.len(), 1);
        assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE chat=? AND role='setup'", [cid])?.n("n"), 1);
    }
    Ok(())
}

#[test]
fn profile_skill_scan_keeps_registered_selection_and_rejects_alias_add() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("repository");
    let folder = root.join(".agents/skills/sample");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("SKILL.md"), "---\nname: sample\ndescription: test\n---\n")?;
    let spec = db.call("project.register", &json!({"root":root}))?["project"].clone();
    let id = &spec["id"];
    let bot = db.call("bot.save", &json!({"name":"scan","profileCreate":true,
        "project":root,"projectId":id,"expectedProject":id,"greet":false}))?;
    let edit = |list: V| db.call("bot.controls", &json!({"bot":bot["bot"],
        "revision":db.bot(bot.s("bot"))?["revision"],"updates":{"skillProjects":list}}));
    let scan = || call_owner(db,"bots.skillProjects.scan",
        json!({"botId":bot["bot"],"repoIds":[id,root]}));
    let link = catalog::linked_folder(db,&db.bot(bot.s("bot"))?).join("skills/sample");
    assert_eq!(scan()?["projects"].as_array().unwrap().len(), 1);
    // A registered Project supplies its members before explicit selection.
    assert_eq!(link.resolved()?,folder);
    assert!(!Path::new(db.bot(bot.s("bot"))?.s("home")).join("skills/sample").exists());
    edit(json!([id]))?;
    let rows = scan()?;
    assert_eq!(rows["projects"].as_array().unwrap().len(), 1);
    let selected = &rows["projects"][0];
    assert_eq!(&selected["repoId"], id);
    assert!(selected["repoIds"].as_array().unwrap().contains(&json!(root)));
    assert_eq!(db.call("profile", &bot)?["skillProjects"], json!([id]));
    assert!(link.exists());
    assert!(edit(json!([id,root])).is_err());
    assert!(edit(json!([id,id])).is_err());
    assert_eq!(db.call("profile", &bot)?["skillProjects"], json!([id]));
    edit(json!([]))?;
    // Still provided by the bound Project, even without an explicit selection.
    assert!(link.exists());
    assert_eq!(db.call("profile", &bot)?["skillProjects"], json!([]));
    assert_eq!(db.bot(bot.s("bot"))?["project_id"], spec["id"]);
    assert!(folder.join("SKILL.md").is_file());
    Ok(())
}

#[test]
fn profile_same_agent_scoped_edit_requires_catalog() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let bot = db.bot(id)?;
    let dir = Path::new(bot.s("home"));
    let update = |choice: V| call_owner(db, "bots.update", json!({"botId":id,
        "expectedVersion":db.bot(id)?["revision"],"expectedRoot":db.root,
        "expectedEnvironment":servers::identity(db)?, "updates":{"setupEdit":choice}}));
    let choice = json!({"model":"listed"});
    assert!(update(choice.clone()).is_err());
    models::remember(dir,"codex",&[json!({"id":"listed","efforts":["medium"]})]);
    assert!(update(json!({"model":"unlisted"})).is_err());
    assert_eq!(db.bot(id)?["revision"], bot["revision"]);
    update(choice.clone())?;
    let saved = db.bot(id)?;
    assert_eq!(saved["model"], "listed");
    assert!(update(json!({"effort":"high"})).is_err());
    models::remember(dir,"codex",&[]);
    assert!(update(json!({"effort":"medium"})).is_err());
    update(choice)?;
    assert_eq!(db.bot(id)?["revision"], saved["revision"]);
    update(json!({"model":null}))?;
    let reopened = Store::open(&db.root)?.bot(id)?;
    assert_eq!(reopened["model"], "");
    assert_eq!(reopened["permission"], bot["permission"]);
    Ok(())
}

#[test]
fn work_switches_follow_defaults_after_reset() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = &lab.a["bot"];
    let read = || db.call("profile", &json!({"bot": id}));
    let before = read()?;
    call_owner(db, "mods.workDefaults", json!({"codeWork":"self", "questions":"chat"}))?;
    let edit = |updates: V| {
        let profile = read()?;
        db.call("bot.controls", &json!({"bot":id,"revision":profile["revision"],"updates":updates}))
    };
    edit(json!({"codeWork":"workers"}))?;
    edit(json!({"questions":"needs-you"}))?;
    let explicit = read()?;
    assert_eq!(explicit["codeWork"], "workers");
    assert_eq!(explicit["questions"], "needs-you");
    assert_eq!(explicit["workDefaults"]["codeWork"], "self");
    assert_eq!(explicit["delegate"], before["delegate"]);
    assert!(edit(json!({"questions":"wrong"})).is_err());
    edit(json!({"codeWork":null}))?;
    assert!(read()?["codeWork"].is_null());
    assert_eq!(catalog::work_choices(db, &db.bot(lab.a.s("bot"))?)?,
        json!({"codeWork":"self", "questions":"needs-you"}));
    edit(json!({"questions":null}))?;
    let inherited = read()?;
    assert!(inherited["questions"].is_null());
    assert_eq!(catalog::work_choices(db, &db.bot(lab.a.s("bot"))?)?, inherited["workDefaults"]);
    assert_eq!(inherited["delegate"], before["delegate"]);
    Ok(())
}
