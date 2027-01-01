use super::*;

pub(super) fn mode_request(db:&Store, chat:&str, version:i64, args:V) -> Result<V> {
    let c = db.chat(chat)?;
    let mut input = origin(db,chat)?;
    for key in ["model","agent_effort","service_tier","permission_choice"] {
        input["expectedChat"][key] = c[key].clone();
    }
    input["expectedChat"]["interactionVersion"]=json!(version);
    input.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
    Ok(input)
}

#[test]
fn composer_plan_choice_is_not_a_message_and_survives_reopen() -> Result<()> {
    for agent in ["codex","claude"] {
        let lab = Lab::new()?;
        let db=&lab.db;
        let chat=lab.a.s("chat");
        db.exec("UPDATE bots SET agent=?,permission='ask' WHERE id=?",params![agent,lab.a["bot"]])?;
        db.exec("UPDATE chats SET agent=?,model='known' WHERE id=?",params![agent,chat])?;
        let snap=|db:&Store|->Result<V>{ Ok(db.call("snapshot",&json!({"chat":chat}))?["composerMode"].clone()) };
        let count=||db.one("SELECT count(*) n FROM messages WHERE chat=?",[chat]);
        let before=count()?;
        let initial=snap(db)?;
        assert!(initial.yes("enabled"));
        assert_eq!(initial["mode"],"default");
        let pick=mode_request(db,chat,0,json!({"mode":"plan"}))?;
        let from_other=pick.clone();
        let selected=db.call("chat.setInteractionMode",&pick)?;
        assert_eq!(selected["version"],1);
        assert_eq!(selected["mode"],"plan");
        let other=Store::open(&db.root)?;
        assert_eq!(snap(&other)?,selected);
        assert!(other.call("chat.setInteractionMode",&from_other).is_err());
        let same=db.call("chat.setInteractionMode",&mode_request(db,chat,1,json!({"mode":"plan"}))?)?;
        assert_eq!(same["mode"],"plan");
        assert_eq!(same["version"],2);
        assert_eq!(count()?,before);
        let post=|version,body:&str,nonce:&str| -> Result<V> {
            request(db,"chat.sendChecked",chat,mode_request(db,chat,version,
                json!({"body":body,"nonce":nonce,"stagedTarget":null,"steer":true}))?)
        };
        for invalid in ["/plan","/plan /compact","/PLAN   "] {
            assert!(post(2,invalid,"invalid").is_err());
        }
        assert!(post(1,"以前の画面","stale").is_err());
        assert!(send(db,chat,"古いクライアント","stale").is_err());
        assert_eq!(count()?,before);
        assert_eq!(snap(db)?,same);
        let text="/PLAN\r\n  \r\n    計画\n  詳細";
        let first=post(2,text,"prefixed")?;
        assert!(post(2,text,"prefixed")?.yes("replayed"));
        let next=post(2,"次の入力","inherit")?;
        let after=db.call("chat.setInteractionMode",&mode_request(db,chat,2,json!({"mode":"default"}))?)?;
        assert_eq!(after["mode"],"default");
        let replay=post(2,text,"prefixed")?;
        assert!(replay.yes("replayed"));
        assert_eq!(replay["message"],first["message"]);
        assert_eq!(post(2,"次の入力","inherit")?["message"],next["message"]);
        assert!(post(2,"別の入力","inherit").is_err());
        assert!(post(3,"次の入力","inherit").is_err());
        assert!(post(2,"未着","missing").unwrap_err().to_string().contains("interactionVersionChanged"));
        for (key,value) in [("targetSelection",json!({"agent":agent})),("attachments",json!(["other"])),
            ("references",json!([{}])),("pluginId",json!("other"))] {
            let mut wrong=mode_request(db,chat,2,json!({"body":text,"nonce":"prefixed"}))?;
            wrong[key]=value;
            assert!(request(db,"chat.sendChecked",chat,wrong).is_err());
        }
        assert_eq!(snap(&other)?,after);
        let message=|result:&V|db.one("SELECT * FROM messages WHERE id=?",params![result["message"]]);
        let original=message(&first)?;
        assert_eq!(original["body"],text);
        let prompt=provider::claude_mode::prompt_message(&original).unwrap();
        assert_eq!(prompt["body"],"    計画\n  詳細");
        let c=db.chat(chat)?;
        let b=db.bot(c.s("bot"))?;
        let settings=provider::settings(&c,&b,&V::Null);
        provider::claude_mode::validate(&c,&prompt,&settings)?;
        let queued=message(&next)?;
        assert_eq!(queued["interaction_mode"],"plan");
        assert_eq!(queued["interaction_agent"],agent);
        assert_eq!(queued["steer"],0);
        provider::claude_mode::validate(&c,&queued,&settings)?;
        let mut changed=settings.clone();
        changed["permission"]=json!("full-access");
        assert!(provider::claude_mode::validate(&c,&queued,&changed).is_err());
        assert!(message(&post(3,"通常","ordinary")?)?["interaction_mode"].is_null());
        if agent=="codex" {
            let row=message(&post(3,"/default 通常","explicit")?)?;
            assert_eq!(row["interaction_mode"],"default");
            assert_eq!(provider::claude_mode::prompt_message(&row).unwrap()["body"],"通常");
        }
    }
    Ok(())
}

#[test]
fn composer_plan_home_pending_switch_and_blocked_retry() -> Result<()> {
    for (agent,model) in [("agy","neon-high"),("claude","sonnet")] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let chat=lab.a.s("chat");
        let bot=lab.a.s("bot");
        db.exec("UPDATE chats SET session='codex-origin',model='known' WHERE id=?",[chat])?;
        db.call("chat.configure",&json!({"chat":chat,"permission":"ask","expected":compose_expected(db,chat)?}))?;
        db.call("chat.setInteractionMode",&mode_request(db,chat,0,json!({"mode":"plan"}))?)?;
        let input=|body:&str|mode_request(db,chat,1,json!({"body":body,"nonce":body,"stagedTarget":null,"steer":true}));
        let post=|p|request(db,"chat.sendChecked",chat,p);
        let message=|r:&V|db.one("SELECT * FROM messages WHERE id=?",params![r["message"]]);
        let previous=input("前の依頼")?;
        let earlier=message(&post(previous.clone())?)?;
        let stale=input("旧画面")?;
        db.call("bot.controls",&json!({"bot":bot,"revision":db.bot(bot)?["revision"],
            "updates":{"agent":agent,"launch":{"model":model}}}))?;
        let mut c=db.chat(chat)?;
        let b=db.bot(bot)?;
        assert_eq!(c["agent"],"codex");
        assert!(c["switch_permission"].is_string());
        assert!(post(stale).is_err());
        assert!(post(previous)?.yes("replayed"));
        for command in ["/plan 例","/default 例","/compact 例"] {
            assert!(post(input(command)?).is_err());
        }
        assert_eq!(earlier["interaction_mode"],"plan");
        assert!(earlier["home_target"].is_null());
        assert!(chats::follow_home_agent(db,&mut c,&b,&earlier,||panic!())?.is_none());
        let after=message(&post(input("切替後の依頼")?)?)?;
        assert!(after["interaction_mode"].is_null());
        assert_eq!(after["home_target"],agent);
        assert_eq!(after["steer"],0);
        let incompatible=agent=="agy" || platform::program(agents::launch(agent).0).is_none();
        let error=chats::follow_home_agent(db,&mut c,&b,&after,||assert!(!incompatible))?;
        assert_eq!(error.is_some(),incompatible);
        if incompatible {
            assert_eq!(db.chat(chat)?["plan_mode"],"plan");
            assert!(db.has("SELECT 1 FROM settings WHERE name='chat.blockedSwitch/'||?",[chat])?);
            let retry=message(&post(input("もう一度")?)?)?;
            assert_eq!(retry["home_target"],agent);
            assert!(chats::follow_home_agent(db,&mut c,&b,&retry,||panic!())?.is_some());
            assert_eq!(db.chat(chat)?["session"],"codex-origin");
            db.exec("DELETE FROM settings WHERE name='chat.blockedSwitch/'||?",[chat])?;
            assert!(chats::follow_home_agent(db,&mut c,&b,&retry,||panic!())?.is_some());
        } else {
            assert_eq!(c["agent"],agent);
            assert!(c["plan_mode"].is_null());
            assert_eq!(c["plan_version"],2);
        }
    }
    Ok(())
}

#[test]
fn composer_plan_home_stopped_card_rechecks_reservation() -> Result<()> {
    for operation in ["send","resume"] {
        for (agent,model) in [("agy","neon-high"),("claude","sonnet")] {
            let lab=Lab::new()?;
            let db=&lab.db;
            let chat=lab.a.s("chat");
            let bot=lab.a.s("bot");
            db.exec("UPDATE chats SET session='codex-origin',model='known' WHERE id=?",[chat])?;
            db.call("chat.configure",&json!({"chat":chat,"permission":"ask","expected":compose_expected(db,chat)?}))?;
            db.call("chat.setInteractionMode",&mode_request(db,chat,0,json!({"mode":"plan"}))?)?;
            let post=|body:&str|request(db,"chat.sendChecked",chat,mode_request(db,chat,1,
                json!({"body":body,"nonce":body,"delivery":"queue-if-active"}))?);
            let first=post("実行中")?;
            db.exec("UPDATE chats SET token='q' WHERE id=?",[chat])?;
            db.exec("UPDATE messages SET delivery='running' WHERE id=?",params![first["message"]])?;
            db.call("bot.controls",&json!({"bot":bot,"revision":db.bot(bot)?["revision"],
                "updates":{"agent":agent,"launch":{"model":model}}}))?;
            let next=post("交代後の依頼")?;
            assert_eq!(next["admission"],"queued");
            let queue=view(db,chat)?;
            assert_eq!(queue["turn"],first["message"]);
            assert_eq!(queue["turnInteractionMode"],"plan");
            assert!(request(db,"stop",chat,json!({"runningMessage":first["message"],
                "stopFence":queue["stopFence"],"operationId":"stop"}))?.yes("cancelled"));
            let stopped=view(db,chat)?;
            assert!(stopped["turnInteractionMode"].is_null());
            assert_eq!(stopped["cards"][0]["id"],next["message"]);
            assert!(stopped["cards"][0].yes("returned"));
            let command=if operation=="send" {
                json!({"action":"send","id":next["message"],"fingerprint":next["fingerprint"],"operationId":"again"})
            } else { json!({"action":"resume","operationId":"again"}) };
            action(db,chat,command.clone())?;
            assert!(action(db,chat,command)?.yes("replayed"));
            let rows=db.rows("SELECT * FROM messages WHERE chat=? AND delivery='queued'",[chat])?;
            assert_eq!(rows.len(),1);
            let m=&rows[0];
            assert_eq!(m["id"],next["message"]);
            assert_eq!(m["purpose"],"retry");
            assert_eq!(m["home_target"],agent);
            assert!(m["interaction_mode"].is_null());
            assert_eq!(m["steer"],0);
            let mut c=db.chat(chat)?;
            let b=db.bot(bot)?;
            let mut changed=b.clone();
            changed["agent"]=json!("codex");
            assert!(chats::follow_home_agent(db,&mut c,&changed,m,||panic!())?.is_some());
            let incompatible=agent=="agy" || platform::program(agents::launch(agent).0).is_none();
            let result=chats::follow_home_agent(db,&mut c,&b,m,||assert!(!incompatible))?;
            if incompatible {
                assert!(result.is_some());
                assert!(db.has("SELECT 1 FROM settings WHERE name='chat.blockedSwitch/'||?",[chat])?);
                assert_eq!(db.chat(chat)?["session"],"codex-origin");
                db.exec("DELETE FROM settings WHERE name='chat.blockedSwitch/'||?",[chat])?;
                assert!(chats::follow_home_agent(db,&mut c,&b,m,||panic!())?.is_some());
            } else {
                assert!(result.is_none());
                assert_eq!(c["agent"],"claude");
                assert!(c["plan_mode"].is_null());
            }
        }
    }
    Ok(())
}

#[test]
fn composer_plan_turn_mode_survives_exit_until_next_turn() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let chat=lab.a.s("chat");
    db.exec("UPDATE bots SET permission='ask' WHERE id=?",[lab.a.s("bot")])?;
    db.exec("UPDATE chats SET model='known',token='q' WHERE id=?",[chat])?;
    db.call("chat.setInteractionMode",&mode_request(db,chat,0,json!({"mode":"plan"}))?)?;
    let post=|version,body:&str|request(db,"chat.sendChecked",chat,
        mode_request(db,chat,version,json!({"body":body,"nonce":body}))?);
    let check=|m:&V,mode:V| -> Result<()> {
        let queue=view(db,chat)?;
        assert_eq!(queue["turn"],m["message"]);
        assert_eq!(queue["turnInteractionMode"],mode);
        Ok(())
    };
    let run=|m:&V|db.exec("UPDATE messages SET delivery='running' WHERE id=?",params![m["message"]]);
    let end=|m:&V|db.exec("UPDATE messages SET delivery='sent' WHERE id=?",params![m["message"]]);
    let first=post(1,"計画")?;
    run(&first)?;
    db.call("chat.setInteractionMode",&mode_request(db,chat,1,json!({"mode":"default"}))?)?;
    check(&first,json!("plan"))?;
    let explicit=post(2,"/default 次の通常文")?;
    let ordinary=post(2,"通常文")?;
    check(&first,json!("plan"))?;
    end(&first)?;
    run(&explicit)?;
    check(&explicit,json!("default"))?;
    end(&explicit)?;
    run(&ordinary)?;
    check(&ordinary,V::Null)?;
    Ok(())
}

#[test]
fn composer_plan_same_agent_destination_is_explicit() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let chat=lab.a.s("chat");
    db.exec("UPDATE bots SET permission='ask' WHERE id=?",[lab.a.s("bot")])?;
    db.exec("UPDATE chats SET model='known' WHERE id=?",[chat])?;
    db.call("chat.setInteractionMode",&mode_request(db,chat,0,json!({"mode":"plan"}))?)?;
    let c=db.chat(chat)?;
    let raw=mode_request(db,chat,1,json!({"targetSelection":{"agent":"codex"},"body":"戻る"}))?;
    let p=store::interaction::input(db,&c,&raw,"chat.sendChecked")?.unwrap();
    crate::queue::check_interaction_mode(db,&c,"chat.sendChecked",&p)?;
    let mut invalid=p.clone();
    invalid["targetSelection"]["permissionMode"]=json!("full-access");
    assert!(crate::queue::check_interaction_mode(db,&c,"chat.sendChecked",&invalid).is_err());
    invalid["targetSelection"]=json!({"agent":"claude"});
    assert!(crate::queue::check_interaction_mode(db,&c,"chat.sendChecked",&invalid).is_err());
    // Model the queue without requiring installed Agents in the unit fixture.
    let previous=json!({"targetAgent":"claude","body":"別の担当"});
    for input in [&previous,&p] {
        let id=db.add(chat,"owner",input.s("body"),true,input)?;
        crate::queue::record(db,&c,input,id)?;
    }
    let row=db.one("SELECT q.agent,q.explicit,m.interaction_mode,m.interaction_model,m.steer
        FROM messages m JOIN queue_cards q ON q.message=m.id WHERE m.chat=? AND m.body='戻る'",[chat])?;
    assert_eq!(row["agent"],"codex");
    assert!(row.yes("explicit"));
    assert_eq!(row["interaction_mode"],"plan");
    assert_eq!(row["interaction_model"],"known");
    assert_eq!(row["steer"],0);
    assert!(!view(db,chat)?.yes("batch"));
    Ok(())
}

#[test]
fn composer_plan_alternative_checks_live_prompt_before_admission() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let chat=lab.a.s("chat");
    db.exec("UPDATE bots SET permission='ask' WHERE id=?",[lab.a.s("bot")])?;
    db.exec("UPDATE chats SET model='known',token='q' WHERE id=?",[chat])?;
    let first=send(db,chat,"作業","first")?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",params![first["message"]])?;
    db.call("chat.setInteractionMode",&mode_request(db,chat,0,json!({"mode":"plan"}))?)?;
    for (id,created,generation) in [("expired",now()-700_000,"q"),("previous",now(),"old"),("live",now(),"q")] {
        db.exec("INSERT INTO approvals(id,chat,message,description,created) VALUES(?,?,?,'確認',?)",
            params![id,chat,first["message"],created])?;
        db.exec("INSERT INTO prompt_receipts(prompt,generation) VALUES(?,?)",params![id,generation])?;
        let answer=json!({"id":id,"chat":chat,"allow":false,"kind":"approval","alternative":"別の指示",
            "expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,
            "expectedChat":chat,"expectedMessage":first["message"],"expectedCreated":created,"expectedRevision":1});
        if id!="live" {
            assert!(db.test_approval(&answer).is_err());
            db.exec("UPDATE approvals SET state='expired' WHERE id=?",[id])?;
            continue;
        }
        for (key,value) in [("alternative",json!("/plan 変更")),("expectedEnvironment",json!("other")),
            ("expectedMessage",json!(-1)),("expectedRoot",json!("/other")),("pluginId",json!("other"))] {
            let mut invalid=answer.clone();
            invalid[key]=value;
            assert!(db.test_approval(&invalid).is_err());
            assert!(db.has("SELECT 1 FROM approvals WHERE id=? AND state='open'",[id])?);
        }
        let receipt=db.test_approval(&answer)?;
        assert_eq!(receipt["decision"],"deny");
        assert_eq!(db.test_approval(&answer)?,receipt);
    }
    let messages=db.rows("SELECT * FROM messages WHERE chat=? AND role='owner' AND body='別の指示'",[chat])?;
    assert_eq!(messages.len(),1);
    assert_eq!(messages[0]["interaction_mode"],"plan");
    assert_eq!(messages[0]["steer"],0);
    Ok(())
}

#[test]
fn composer_plan_withdrawal_replays_without_reselecting_mode() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let chat=lab.a.s("chat");
    db.exec("UPDATE bots SET permission='ask' WHERE id=?",[lab.a.s("bot")])?;
    db.exec("UPDATE chats SET model='known' WHERE id=?",[chat])?;
    db.call("chat.setInteractionMode",&mode_request(db,chat,0,json!({"mode":"plan"}))?)?;
    let p=mode_request(db,chat,1,json!({"body":"取り消す","nonce":"withdrawn"}))?;
    let first=request(db,"chat.sendChecked",chat,p.clone())?;
    action(db,chat,json!({"action":"cancel","id":first["message"],
        "fingerprint":first["fingerprint"],"operationId":"cancel-test"}))?;
    db.call("chat.setInteractionMode",&mode_request(db,chat,1,json!({"mode":"default"}))?)?;
    let receipt=request(db,"chat.sendChecked",chat,p.clone())?;
    assert_eq!(receipt["message"],first["message"]);
    assert_eq!(receipt["outcome"],"withdrawn");
    let mut other=p;
    other["body"]=json!("別の指示");
    assert!(request(db,"chat.sendChecked",chat,other).is_err());
    assert!(!db.has("SELECT 1 FROM messages WHERE nonce='withdrawn'",[])?);
    assert_eq!(db.chat(chat)?["plan_mode"],"default");
    Ok(())
}

#[test]
fn composer_plan_approval_only_changes_its_current_choice() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let chat=lab.a.s("chat");
    db.exec("UPDATE bots SET agent='claude',permission='ask' WHERE id=?",[lab.a.s("bot")])?;
    db.exec("UPDATE chats SET agent='claude',token='q' WHERE id=?",[chat])?;
    let select=|version| db.call("chat.setInteractionMode",&mode_request(db,chat,version,json!({"mode":"plan"}))?);
    select(0)?;
    let next=request(db,"chat.sendChecked",chat,mode_request(db,chat,1,json!({"body":"確認","nonce":"approval"}))?)?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",params![next["message"]])?;
    let prompt=|key:&str,version:Option<i64>,generation:&str| -> Result<()> {
        db.exec("INSERT INTO approvals(id,chat,message,description,created,plan_version) VALUES(?,?,?,'計画',?,?)",
            params![key,chat,next["message"],now(),version])?;
        db.exec("INSERT INTO prompt_receipts(prompt,generation) VALUES(?,?)",params![key,generation])?;
        Ok(())
    };
    let answer=|key:&str,allow:bool| db.call("approval.answer",&json!({"id":key,"allow":allow}));
    prompt("tool",None,"q")?;
    answer("tool",true)?;
    assert_eq!(db.chat(chat)?["plan_version"],1);
    prompt("expired",Some(1),"old")?;
    assert!(answer("expired",true).is_err());
    db.exec("UPDATE approvals SET state='expired' WHERE id='expired'",[])?;
    prompt("deny",Some(1),"q")?;
    answer("deny",false)?;
    assert_eq!(db.chat(chat)?["plan_mode"],"plan");
    assert_eq!(db.chat(chat)?["plan_version"],1);
    prompt("allow",Some(1),"q")?;
    answer("allow",true)?;
    assert_eq!(db.chat(chat)?["plan_mode"],"default");
    assert_eq!(db.chat(chat)?["plan_version"],2);
    assert_eq!(view(db,chat)?["turnInteractionMode"],"plan");
    assert!(answer("allow",false).is_err());
    select(2)?;
    prompt("old",Some(1),"q")?;
    select(3)?;
    answer("old",true)?;
    assert_eq!(db.chat(chat)?["plan_mode"],"plan");
    assert_eq!(db.chat(chat)?["plan_version"],4);
    Ok(())
}

#[test]
fn composer_plan_guards_and_failed_write() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let chat=lab.a.s("chat");
    db.exec("UPDATE bots SET agent='codex',permission='ask' WHERE id=?",[lab.a.s("bot")])?;
    db.exec("UPDATE chats SET agent='codex',model='' WHERE id=?",[chat])?;
    let set=|input:&V| db.call("chat.setInteractionMode",input);
    let choice=|v,mode:&str|mode_request(db,chat,v,json!({"mode":mode}));
    assert!(set(&choice(0,"plan")?).is_err());
    db.exec("UPDATE chats SET model='known' WHERE id=?",[chat])?;
    let plan=choice(0,"plan")?;
    for (key,value) in [("expectedRoot",json!("/wrong")),("expectedEnvironment",json!("wrong")),
        ("botId",lab.b["bot"].clone()),("viewerChat",json!("other")),("mode",json!("full-access")),
        ("attachments",json!(["other"])),("firstMessage",json!(true)),("targetSelection",json!({"agent":"claude"}))] {
        let mut wrong=plan.clone();
        wrong[key]=value;
        assert!(set(&wrong).is_err());
    }
    for key in ["session","model","launch","permission_choice","effectivePermission","botRevision","interactionVersion"] {
        let mut wrong=plan.clone();
        wrong["expectedChat"].as_object_mut().unwrap().remove(key);
        assert!(set(&wrong).is_err());
    }
    assert!(store::offers::frame_owner(&json!({"method":"chat.setInteractionMode","params":plan,"pluginId":"bot"})).is_err());
    db.exec("INSERT INTO settings(name,value) VALUES('chat.target/'||?,'{}')",[chat])?;
    assert!(set(&plan).is_err());
    db.exec("DELETE FROM settings WHERE name='chat.target/'||?",[chat])?;
    db.exec("CREATE TEMP TRIGGER reject_mode BEFORE UPDATE OF plan_mode ON chats BEGIN SELECT RAISE(ABORT,'blocked'); END",[])?;
    assert!(set(&plan).is_err());
    assert_eq!(db.chat(chat)?["plan_version"],0);
    db.exec("DROP TRIGGER reject_mode",[])?;
    assert_eq!(set(&plan)?["version"],1);
    db.exec("UPDATE bots SET permission='read' WHERE id=?",[lab.a.s("bot")])?;
    let current=db.call("snapshot",&json!({"chat":chat}))?;
    assert!(current["composerMode"].yes("canExit"));
    assert!(!current["composerMode"].yes("enabled"));
    assert!(set(&choice(1,"plan")?).is_err());
    assert!(request(db,"chat.sendChecked",chat,mode_request(db,chat,1,json!({"body":"読取","nonce":"bad"}))?).is_err());
    assert_eq!(set(&choice(1,"default")?)?["mode"],"default");
    db.exec("UPDATE chats SET agent='claude' WHERE id=?",[chat])?;
    assert_eq!(db.chat(chat)?["plan_version"],3);
    assert!(db.chat(chat)?["plan_mode"].is_null());
    Ok(())
}

fn origin(db: &Store, chat: &str) -> Result<V> {
    let c = db.chat(chat)?;
    let bot = db.bot(c.s("bot"))?;
    Ok(
        json!({"chat":chat,"expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root,"botId":c["bot"],
        "expectedChat":{"session":c["session"],"launch":c["launch"],"cwd":c["cwd"],"agent":c["agent"],
            "botRevision":bot["revision"],"effectivePermission":provider::settings(&c,&bot,&V::Null)["permission"]}}),
    )
}
fn request(db: &Store, op: &str, chat: &str, p: V) -> Result<V> {
    let mut input = origin(db, chat)?;
    input
        .as_object_mut()
        .unwrap()
        .extend(p.as_object().unwrap().clone());
    db.tx(true, || {
        rooms::change(db, op, &input, &mut Effects::default())
    })
}
fn send(db: &Store, chat: &str, text: &str, nonce: &str) -> Result<V> {
    request(
        db,
        "chat.sendChecked",
        chat,
        json!({"body":text,"nonce":nonce,"delivery":"queue-if-active"}),
    )
}
fn view(db: &Store, chat: &str) -> Result<V> {
    Ok(db.call("snapshot", &json!({"chat":chat,"limit":1}))?["queue"].clone())
}
fn action(db: &Store, chat: &str, arg: V) -> Result<V> {
    request(db, "chat.queue", chat, arg)
}

#[test]
fn queue_edit_reopen_and_conflict() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    db.exec("UPDATE chats SET token='q' WHERE id=?", [chat])?;
    let a = send(db, chat, "first", "one")?;
    assert_eq!(a["admission"], "immediate");
    let b = send(db, chat, "second", "two")?;
    assert_eq!(b["admission"], "queued");
    assert_eq!(
        send(db, chat, "本文は待ち行列から取得", "two")?["message"],
        b["message"]
    );
    assert_eq!(send(db, chat, "first", "one")?["message"], a["message"]);
    assert!(send(db, chat, "changed", "one").is_err());
    let id = a["message"].clone();
    let mut hold = json!({"id":id,"action":"holdEdit","editor":"window","editId":"1","fingerprint":a["fingerprint"]});
    let first = action(db, chat, hold.clone())?;
    assert_eq!(first["status"], "held");
    let other = Store::open(&db.root)?;
    assert_eq!(
        action(&other, chat, hold.clone())?["expires"],
        first["expires"]
    );
    assert!(view(&other, chat)?["cards"][0].yes("editing"));
    assert!(turns::claim(db, None, chat, "q", &mut false, &mut None)?.is_none());
    let mut foreign = hold.clone();
    foreign["expectedRoot"] = json!("foreign");
    assert!(action(&other, chat, foreign).is_err());
    let mut wrong = hold.clone();
    wrong["action"] = json!("releaseEdit");
    wrong["editor"] = json!("other");
    action(db, chat, wrong)?;
    assert!(view(&other, chat)?["cards"][0].yes("editing"));
    hold["action"] = json!("renewEdit");
    assert_eq!(action(db, chat, hold.clone())?["status"], "held");
    db.exec("UPDATE queue_edits SET expires=0", [])?;
    assert_eq!(action(db, chat, hold.clone())?["status"], "expired");
    hold["action"] = json!("holdEdit");
    action(db, chat, hold.clone())?;
    let mut rival = hold.clone();
    rival["editor"] = json!("rival");
    action(&other, chat, rival.clone())?;
    let mut free = hold.clone();
    free["action"] = json!("releaseEdit");
    action(db, chat, free)?;
    assert!(view(&other, chat)?["cards"][0].yes("editing"));
    action(db, chat, hold.clone())?;
    let mut too_long = hold.clone();
    too_long["action"] = json!("edit");
    too_long["body"] = json!("あ".repeat(10667));
    assert!(action(db, chat, too_long).is_err());
    rival["action"] = json!("edit");
    rival["body"] = json!("edited");
    let old = action(db, chat, json!({"action":"status","nonce":"one"}))?;
    assert_eq!(old["status"], "queued");
    assert_eq!(action(&other, chat, rival.clone())?["status"], "updated");
    assert!(
        action(
            db,
            chat,
            json!({"id":old["message"],"action":"cancel",
        "fingerprint":old["fingerprint"],"operationId":"stale-cancel"})
        )
        .unwrap_err()
        .to_string()
        .contains("更新")
    );
    assert_eq!(action(&other, chat, rival)?["status"], "unchanged");
    hold["action"] = json!("edit");
    hold["body"] = json!("unsaved");
    assert_eq!(action(db, chat, hold)?["status"], "changed");
    let updated = view(db, chat)?;
    assert_eq!(updated["cards"][0]["body"], "edited");
    assert!(!updated["cards"][0].yes("editing"));
    let cancel = json!({"id":id,"fingerprint":updated["cards"][0]["fingerprint"],"action":"cancel","operationId":"drop"});
    assert!(action(db, chat, cancel.clone())?.yes("deleted"));
    assert!(action(&other, chat, cancel.clone())?.yes("replayed"));
    assert_eq!(send(db, chat, "first", "one")?["outcome"], "withdrawn");
    let mut gone = cancel;
    gone["operationId"] = json!("other");
    assert_eq!(action(&other, chat, gone)?["disposition"], "withdrawn");
    let queued = action(&other, chat, json!({"action":"status","nonce":"two"}))?;
    assert_eq!(queued["status"], "queued");
    assert_eq!(
        turns::claim(db, None, chat, "q", &mut false, &mut None)?
            .unwrap()
            .2["id"],
        b["message"]
    );
    let cancel = action(
        &other,
        chat,
        json!({"id":queued["message"],"action":"cancel",
        "fingerprint":queued["fingerprint"],"operationId":"late-cancel"}),
    )?;
    assert_eq!(cancel["disposition"], "dispatched");
    assert_eq!(cancel["deleted"], false);
    Ok(())
}

#[test]
fn queue_order_and_atomic_batch() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let a = send(db, chat, "原文一", "a")?;
    let b = send(db, chat, "原文二", "b")?;
    let c = send(db, chat, "原文三", "c")?;
    let old = view(db, chat)?;
    let ids = json!([c["message"], a["message"], b["message"]]);
    let order = json!({"action":"move","id":c["message"],"beforeMessageId":a["message"],
        "fingerprint":c["fingerprint"],"version":old["version"]});
    assert_eq!(action(db, chat, order.clone())?["status"], "moved");
    assert_eq!(action(db, chat, order)?["status"], "stale");
    let state = view(db, chat)?;
    assert_eq!(state["cards"][0]["body"], "原文三");
    assert_eq!(state["cards"][1]["body"], "原文一");
    assert_eq!(state["cards"][2]["body"], "原文二");
    let mut batch =
        json!({"action":"sendAll","ids":ids,"version":old["version"],"operationId":"three"});
    assert!(action(db, chat, batch.clone()).is_err());
    batch["version"] = state["version"].clone();
    let mut bad = batch.clone();
    bad["ids"] = json!([a["message"], c["message"], b["message"]]);
    assert!(action(db, chat, bad).is_err());
    let mut hold = json!({"id":b["message"],"action":"holdEdit","editor":"window","editId":"1","fingerprint":b["fingerprint"]});
    action(db, chat, hold.clone())?;
    assert!(!view(db, chat)?.yes("batch"));
    assert!(action(db, chat, batch.clone()).is_err());
    hold["action"] = json!("releaseEdit");
    action(db, chat, hold)?;
    batch["version"] = view(db, chat)?["version"].clone();
    let sent = action(db, chat, batch.clone())?;
    assert_eq!(sent["submissionId"], "three");
    assert!(action(db, chat, batch.clone())?.yes("replayed"));
    assert_eq!(send(db, chat, "原文三", "c")?["combined"], sent["message"]);
    let q = view(db, chat)?;
    assert_eq!(q["cards"].as_array().unwrap().len(), 1);
    assert_eq!(
        q["cards"][0]["body"],
        "Queued 1\n\n原文三\n\n---\n\nQueued 2\n\n原文一\n\n---\n\nQueued 3\n\n原文二"
    );
    assert!(action(db, lab.b.s("chat"), batch).is_err());
    assert!(!db.has("PRAGMA foreign_key_check", [])?);
    Ok(())
}

#[test]
fn queue_stop_resume_and_rights() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    db.exec(
        "UPDATE bots SET permission='read' WHERE id=?",
        [lab.a.s("bot")],
    )?;
    db.exec(
        "UPDATE chats SET token='q',agent='codex',pid=9 WHERE id=?",
        [chat],
    )?;
    let a = send(db, chat, "開始", "a")?;
    let mut m = turns::claim(db, None, chat, "q", &mut false, &mut None)?
        .unwrap()
        .2;
    m["delivery"] = json!("running");
    let b = send(db, chat, "保留する", "b")?;
    let state = view(db, chat)?;
    assert_eq!(state["turn"], a["message"]);
    let stop =
        json!({"runningMessage":a["message"],"stopFence":state["stopFence"],"operationId":"stop"});
    let c = send(db, chat, "待機", "c")?;
    assert!(request(db, "stop", chat, stop.clone()).is_err());
    let hold = json!({"action":"hold","id":b["message"],"fingerprint":b["fingerprint"]});
    action(db, chat, hold)?;
    let mut stop = stop;
    stop["stopFence"] = view(db, chat)?["stopFence"].clone();
    assert!(request(db, "stop", chat, stop.clone())?.yes("cancelled"));
    assert!(request(db, "stop", chat, stop)?.yes("replayed"));
    let paused = view(db, chat)?;
    assert_eq!(paused["pause"], "stopped");
    assert_eq!(paused["cards"].as_array().unwrap().len(), 2);
    assert!(paused["cards"][0].yes("held"));
    db.exec(
        "UPDATE chats SET retry_message=?,retry_at=? WHERE id=?",
        params![a["message"], now() + 60000, chat],
    )?;
    let resume = json!({"action":"resume","operationId":"resume"});
    assert!(action(db, chat, resume.clone()).is_err());
    db.exec(
        "UPDATE chats SET retry_message=NULL,retry_at=NULL,token='q2' WHERE id=?",
        [chat],
    )?;
    db.exec(
        "UPDATE bots SET permission='full-access' WHERE id=?",
        [lab.a.s("bot")],
    )?;
    assert!(action(db, chat, resume.clone()).is_err());
    db.exec(
        "UPDATE bots SET permission='read' WHERE id=?",
        [lab.a.s("bot")],
    )?;
    assert!(action(db, chat, resume.clone())?.yes("resumed"));
    assert!(view(db, chat)?["cards"][0].yes("held"));
    assert_eq!(
        turns::claim(db, None, chat, "q2", &mut false, &mut None)?
            .unwrap()
            .2["id"],
        c["message"]
    );
    crate::queue::pause(db, &db.chat(chat)?, "failed")?;
    let replay = action(db, chat, resume)?;
    assert!(replay.yes("replayed") && !replay.yes("resumed"));
    assert_eq!(view(db, chat)?["pause"], "failed");
    let late = send(db, chat, "失敗してから待機", "late")?;
    assert_eq!(late["admission"], "queued");
    assert!(db.has(
        "SELECT 1 FROM queue_cards WHERE message=? AND paused='failed'",
        [late.n("message")]
    )?);
    Ok(())
}

#[test]
fn queue_limits_and_stale_images() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let request_only = json!({"body":"次","queueOnly":true});
    assert_eq!(
        request(db, "chat.sendChecked", chat, request_only)?["outcome"],
        "immediate"
    );
    let big = "あ".repeat(270000);
    assert!(crate::queue::capacity(db, chat, false, 0, &big, &V::Null, &V::Null).is_err());
    crate::queue::capacity(db, chat, true, 0, &big, &V::Null, &V::Null)?;
    assert!(crate::queue::capacity(db, chat, true, 0, &"\n".repeat(530000), &V::Null, &V::Null).is_err());
    let image = db.root.join("x.png");
    fs::write(&image, b"\x89PNG\r\n\x1a\noriginal")?;
    let a = request(
        db,
        "chat.sendChecked",
        chat,
        json!({"body":"一","attachments":[image],"nonce":"image-a"}),
    )?;
    send(db, chat, "二", "image-b")?;
    let before = view(db, chat)?;
    let mut lease = json!({"id":a["message"],"action":"holdEdit","editor":"desktop","editId":"a","fingerprint":a["fingerprint"]});
    assert_eq!(action(db, chat, lease.clone())?["status"], "held");
    fs::remove_file(before["cards"][0]["attachments"][0].as_str().unwrap())?;
    lease["action"] = json!("edit");
    lease["body"] = json!("修正");
    assert!(action(db, chat, lease.clone()).is_err());
    lease["action"] = json!("releaseEdit");
    action(db, chat, lease)?;
    assert!(
        action(
            db,
            chat,
            json!({"id":a["message"],"action":"edit","body":"修正","fingerprint":a["fingerprint"]})
        )
        .is_err()
    );
    assert!(
        action(
            db,
            chat,
            json!({"action":"sendAll","version":before["version"],"operationId":"batch",
        "ids":[a["message"],before["cards"][1]["id"]]})
        )
        .is_err()
    );
    assert_eq!(view(db, chat)?, before);
    Ok(())
}

#[test]
fn queue_limit_guard_and_capacity() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    for bot in [&lab.a, &lab.b, &lab.c] {
        let chat = bot.s("chat");
        let id = send(db, chat, "上限", chat)?.n("message");
        db.exec(
            "UPDATE messages SET delivery='failed',finished=42,error='rate_limit' WHERE id=?",
            [id],
        )?;
        db.exec(
            "UPDATE chats SET retry_message=?,retry_at=? WHERE id=?",
            params![id, now() + 120_000, chat],
        )?;
        let mut p = origin(db, chat)?;
        p["id"] = json!(id);
        let mut wrong = p.clone();
        wrong["expectedEnvironment"] = json!("wrong");
        assert!(db.call("limit.schedule", &wrong).is_err());
        assert!(db.call("limit.schedule", &p)?["due"].is_number());
        assert!(db.call("limit.schedule", &p).is_err());
        assert!(db.call("limit.cancel", &wrong).is_err());
    }
    db.exec("UPDATE continuations SET due=message", [])?;
    let mut effects = Effects::default();
    db.tx(true, || limit::tick(db, &mut effects))?;
    assert_eq!(effects.wake.len(), 2);
    assert_eq!(
        db.one("SELECT count(*) AS n FROM continuations", [])?
            .n("n"),
        1
    );
    let remaining = lab.c.s("chat");
    assert!(view(db, remaining)?.yes("scheduled"));
    db.exec("UPDATE chats SET session='another' WHERE id=?", [remaining])?;
    db.tx(true, || limit::tick(db, &mut effects))?;
    assert_eq!(effects.wake.len(), 2);
    assert!(!db.has("SELECT 1 FROM queue_continuations", [])?);
    assert!(db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='failed' AND error LIKE '%取り消しました%'",[remaining])?);
    assert!(!db.has("PRAGMA foreign_key_check", [])?);
    Ok(())
}
#[test]
fn queue_manual_steer_fences_and_permissions() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    db.exec(
        "UPDATE bots SET permission='read' WHERE id=?",
        [lab.a.s("bot")],
    )?;
    db.exec(
        "UPDATE chats SET token='q',agent='codex',pid=9 WHERE id=?",
        [chat],
    )?;
    let first = send(db, chat, "稼働中", "a")?;
    turns::claim(db, None, chat, "q", &mut false, &mut None)?.unwrap();
    let b = send(db, chat, "二", "b")?;
    let c = send(db, chat, "三", "c")?;
    assert!(!view(db, chat)?.yes("batch"));
    db.exec("UPDATE chats SET session='thread' WHERE id=?", [chat])?;
    db.exec("INSERT INTO queue_live_turns(message,generation,pid,thread,turn) VALUES(?,'g',9,'thread','t')", [first.n("message")])?;
    let old = view(db, chat)?;
    assert!(old.yes("batch"));
    let wrong = json!({"action":"sendAll","ids":[b["message"],c["message"]],"turn":first["message"],"generation":"g","liveTurnId":"previous","version":old["version"],"operationId":"wrong-turn"});
    assert!(action(db, chat, wrong).is_err());
    let mut send_c = json!({"action":"send","id":c["message"],"fingerprint":c["fingerprint"],
        "turn":first["message"],"version":old["version"],"operationId":"move-send"});
    send_c["head"] = json!(true);
    assert!(action(db, chat, send_c.clone()).is_err());
    send_c["head"] = json!(false);
    assert_eq!(action(db, chat, send_c.clone())?["status"], "accepted");
    let steering = view(db, chat)?;
    assert_eq!(steering["leading"], c["message"]);
    assert_eq!(steering["cards"][0]["steer"], 3);
    assert!(!steering["cards"][1].yes("sendable"));
    assert!(action(db, chat, send_c.clone())?.yes("replayed"));
    db.exec(
        "UPDATE messages SET delivery='sent' WHERE id IN (?,?)",
        params![first["message"], c["message"]],
    )?;
    db.exec("INSERT INTO approvals(id,chat,message,description,created,questions) VALUES('waiting',?,?,'質問',?,'[{}]')",
        params![chat,c["message"],now()])?;
    assert!(action(db, chat, send_c.clone())?.yes("replayed"));
    send_c["operationId"] = json!("again");
    assert!(
        action(db, chat, send_c.clone())
            .unwrap_err()
            .to_string()
            .contains("質問")
    );
    db.exec(
        "UPDATE approvals SET state='expired' WHERE id='waiting'",
        [],
    )?;
    assert_eq!(action(db, chat, send_c)?["status"], "dispatched");
    db.exec(
        "UPDATE bots SET permission='full-access' WHERE id=?",
        [lab.a.s("bot")],
    )?;
    assert!(turns::claim(db, None, chat, "q", &mut false, &mut None)?.is_none());
    assert_eq!(view(db, chat)?["pause"], "permission");
    assert!(action(db, chat, json!({"action":"resume","operationId":"wrong"})).is_err());
    db.exec(
        "UPDATE bots SET permission='read' WHERE id=?",
        [lab.a.s("bot")],
    )?;
    assert!(action(db, chat, json!({"action":"resume","operationId":"allowed"}))?.yes("resumed"));
    assert_eq!(
        turns::claim(db, None, chat, "q", &mut false, &mut None)?
            .unwrap()
            .2["id"],
        b["message"]
    );
    Ok(())
}

#[test]
fn queue_home_transfer_and_agent_groups() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let previous = lab.a.s("chat");
    let initial = send(db, previous, "順序と受付", "transfer")?;
    let lease = json!({"action":"holdEdit","id":initial["message"],"editor":"one","editId":"edit","fingerprint":initial["fingerprint"]});
    action(db, previous, lease.clone())?;
    let next = db.tx(true, || chats::reset(db, &lab.a, &mut Effects::default()))?;
    let chat = next.s("chat");
    let state = view(db, chat)?;
    assert_eq!(state["pause"], "clear");
    assert!(!state["cards"][0].yes("editing"));
    assert_eq!(
        send(db, previous, "順序と受付", "transfer")?["destination"],
        chat
    );
    assert_eq!(action(db, previous, lease)?["status"], "gone");
    assert!(action(db, chat, json!({"action":"resume","operationId":"res"}))?.yes("resumed"));
    assert!(
        request(
            db,
            "chat.sendChecked",
            chat,
            json!({"targetSelection":{"agent":"unknown"},"body":"拒否"})
        )
        .is_err()
    );
    assert!(request(db,"chat.sendChecked",chat,json!({"targetSelection":{"agent":"codex","permissionMode":"full-access"},"body":"拒否"})).is_err());
    let c = db.chat(chat)?;
    let other = if c["agent"] == "codex" {
        "claude"
    } else {
        "codex"
    };
    let mut ids = vec![initial.n("message")];
    // Storage-level fixture. CLI availability is checked with the isolated
    // fake agent executables in queue_interrupt_switch.
    for (body, agent) in [
        ("A", Some(other)),
        ("B", None),
        ("戻る", Some(c.s("agent"))),
    ] {
        let p = json!({"body":body,"targetAgent":agent});
        let id = db.add(chat, "owner", body, true, &p)?;
        crate::queue::record(db, &c, &p, id)?;
        ids.push(id);
    }
    let s = view(db, chat)?;
    assert!(s.yes("batch"));
    let result = action(
        db,
        chat,
        json!({"action":"sendAll","ids":ids,"operationId":"groups","version":s["version"]}),
    )?;
    assert_eq!(result["messages"].as_array().unwrap().len(), 3);
    let merged = view(db, chat)?;
    assert_eq!(merged["cards"][0]["body"], "順序と受付");
    assert_eq!(merged["cards"][1]["agent"], other);
    assert_eq!(
        merged["cards"][1]["body"],
        "Queued 1\n\nA\n\n---\n\nQueued 2\n\nB"
    );
    assert_eq!(merged["cards"][1]["nonce"], "batch/groups:split:1");
    assert_eq!(merged["cards"][2]["agent"], c["agent"]);
    assert_eq!(merged["cards"][2]["body"], "戻る");
    assert_eq!(merged["cards"][1]["paused"], "split");
    assert_eq!(merged["cards"][2]["paused"], "split");
    let first = merged["cards"][0].n("id");
    let second = merged["cards"][1].n("id");
    let live = Store::open(&db.root)?;
    live.exec(
        "UPDATE queue_cards SET paused='agent' WHERE message=?",
        [first],
    )?;
    live.exec("UPDATE chats SET token='queue' WHERE id=?", [chat])?;
    for _ in 0..2 {
        assert!(turns::claim(&live, None, chat, "queue", &mut false, &mut None)?.is_none());
    }
    live.exec(
        "UPDATE queue_cards SET paused=NULL WHERE message=?",
        [first],
    )?;
    let (_, _, m) = turns::claim(&live, None, chat, "queue", &mut false, &mut None)?.unwrap();
    assert_eq!(m.n("id"), first);
    crate::queue::accepted(&live, &c, &m)?;
    assert!(live.has(
        "SELECT 1 FROM queue_cards WHERE message=? AND paused IS NULL",
        [second]
    )?);
    assert_eq!(view(&live, chat)?["cards"][1]["paused"], "split");
    Ok(())
}

#[test]
fn queue_restart_and_unconfirmed_receipt() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    db.exec("UPDATE chats SET token='q' WHERE id=?", [chat])?;
    let a = send(db, chat, "先頭", "a")?;
    let b = send(db, chat, "割込", "b")?;
    let c = send(db, chat, "待機", "c")?;
    let cut = runtime::pending(db)?
        .into_iter()
        .find(|row| row["id"] == chat)
        .unwrap();
    let d = send(db, chat, "新規", "d")?;
    crate::queue::restart(db, &cut, cut.n("queue_through"))?;
    assert_eq!(view(db, chat)?["cards"][1]["paused"], "restart");
    assert!(view(db, chat)?["cards"][3]["paused"].is_null());
    assert!(
        action(
            db,
            chat,
            json!({"action":"resume","operationId":"continue"})
        )?
        .yes("resumed")
    );
    let lookup = |nonce: &str| action(db, chat, json!({"action":"status","nonce":nonce}));
    assert_eq!(lookup("none")?["status"], "missing");
    assert_eq!(lookup("a")?["status"], "queued");
    turns::claim(db, None, chat, "q", &mut false, &mut None)?.unwrap();
    assert_eq!(lookup("a")?["status"], "pending");
    db.exec(
        "UPDATE queue_cards SET phase='accepted' WHERE message=?",
        params![a["message"]],
    )?;
    assert_eq!(lookup("a")?["status"], "accepted");
    db.exec(
        "UPDATE messages SET steer=2 WHERE id=?",
        params![b["message"]],
    )?;
    db.tx(true, || {
        runtime::interrupted(db, &cut, None, &mut Effects::default())
    })?;
    assert_eq!(lookup("b")?["status"], "unknown");
    let q = view(db, chat)?;
    assert_eq!(q["pause"], "lost");
    assert_eq!(q["cards"][0]["id"], c["message"]);
    assert_eq!(q["cards"][1]["id"], d["message"]);
    assert!(!db.has("SELECT 1 FROM messages WHERE steer=2", [])?);
    crate::queue::verify_recovery(db, chat)?;
    db.exec(
        "UPDATE messages SET attachments='{}' WHERE id=?",
        params![c["message"]],
    )?;
    assert!(crate::queue::verify_recovery(db, chat).is_err());
    Ok(())
}

#[test]
fn queue_relay_lost_reply() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let root = db.root.join("other");
    fs::create_dir(&root)?;
    db.conn.execute(
        "VACUUM INTO ?1",
        [root.join("bots.sqlite").to_string_lossy().as_ref()],
    )?;
    let other = Store::open(&root)?;
    other.exec("UPDATE pod_identity SET id=?", [uid()])?;
    assert_eq!(other.chat(chat)?["bot"], lab.a["bot"]);
    let mut post = origin(db, chat)?;
    post["nonce"] = json!("relay");
    post["body"] = json!("一度のみ");
    let mut frame = json!({"method":"chat.sendChecked","params":post,"destination":post["expectedEnvironment"]});
    rpc::machines::prepare_incoming(db, &mut frame)?;
    let call = |db: &Store, p: &V| {
        db.tx(true, || {
            rooms::change(db, "chat.sendChecked", p, &mut Effects::default())
        })
    };
    let out = call(db, &frame["params"])?;
    let lost = rpc::machines::exec_response(&json!({"request":frame}), true, b"{", b"");
    assert!(lost.is_err());
    assert_eq!(
        action(db, chat, json!({"action":"status","nonce":"relay"}))?["message"],
        out["message"]
    );
    assert!(call(&other, &post).is_err());
    assert!(call(db, &post)?.yes("replayed"));
    assert!(db.has(
        "SELECT 1 FROM messages WHERE nonce='relay' GROUP BY nonce HAVING count(*)=1",
        []
    )?);
    assert!(!other.has("SELECT 1 FROM messages WHERE nonce='relay'", [])?);
    let receipt = action(db, chat, json!({"action":"status","nonce":"relay"}))?;
    assert_eq!(receipt["status"], "queued");
    assert!(
        action(
            db,
            chat,
            json!({"action":"cancel","operationId":"withdraw-relay",
        "id":receipt["message"],"fingerprint":receipt["fingerprint"]})
        )?
        .yes("deleted")
    );
    let reopened = Store::open(&db.root)?;
    assert_eq!(call(&reopened, &post)?["outcome"], "withdrawn");
    post["nonce"] = json!("fresh");
    assert!(call(&other, &post).is_err());
    let after = call(&reopened, &post)?;
    assert!(!after.yes("replayed"));
    assert!(call(&reopened, &post)?.yes("replayed"));
    let saved = Store::open(&db.root)?;
    assert_eq!(
        action(&saved, chat, json!({"action":"status","nonce":"relay"}))?["status"],
        "withdrawn"
    );
    assert_eq!(
        action(&saved, chat, json!({"action":"status","nonce":"fresh"}))?["message"],
        after["message"]
    );
    assert!(saved.has("SELECT 1 FROM messages WHERE chat=? AND body='一度のみ' AND delivery='queued' GROUP BY chat HAVING count(*)=1",[chat])?);
    assert!(!other.has(
        "SELECT 1 FROM messages WHERE nonce IN ('relay','fresh')",
        []
    )?);
    Ok(())
}

#[test]
fn queue_transferred_receipts() -> Result<()> {
    for batch in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let previous = lab.a.s("chat");
        let a = send(db, previous, "移す", "move")?;
        let next = db.tx(true, || chats::reset(db, &lab.a, &mut Effects::default()))?;
        let chat = next.s("chat");
        let lookup = json!({"action":"status","nonce":"move"});
        assert_eq!(action(db, previous, lookup.clone())?["destination"], chat);
        if batch {
            let b = send(db, chat, "後続", "addition")?;
            action(
                db,
                chat,
                json!({"action":"sendAll","operationId":"combine","version":view(db,chat)?["version"],"ids":[a["message"],b["message"]]}),
            )?;
        } else {
            let s = view(db, chat)?;
            action(
                db,
                chat,
                json!({"action":"cancel","id":a["message"],"fingerprint":s["cards"][0]["fingerprint"]}),
            )?;
        }
        let again = Store::open(&db.root)?;
        for target in [previous, chat] {
            let status = action(&again, target, lookup.clone())?;
            assert_eq!(status["status"], "withdrawn");
            assert_eq!(status["combined"].is_number(), batch);
            assert_eq!(
                send(&again, target, "移す", "move")?["outcome"],
                "withdrawn"
            );
        }
        assert_eq!(action(db, lab.b.s("chat"), lookup)?["status"], "missing");
        assert!(send(db, lab.b.s("chat"), "移す", "move").is_err());
    }
    Ok(())
}

#[test]
fn queue_pending_and_recovered_retry() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let a = send(db, chat, "保留", "one")?;
    let mark = |op: &str| {
        action(
            db,
            chat,
            json!({"action":op,"id":a["message"],"fingerprint":a["fingerprint"],"operationId":op}),
        )
    };
    let state = view(db, chat)?;
    assert_eq!(mark("queue")?["status"], "unchanged");
    assert_eq!(view(db, chat)?, state);
    mark("hold")?;
    let state = view(db, chat)?;
    let mut p = origin(db, chat)?;
    p["body"] = json!("確認だけ");
    p["queueOnly"] = json!(true);
    let mut fx = Effects::default();
    let r = db.tx(true, || rooms::change(db, "chat.sendChecked", &p, &mut fx))?;
    assert_eq!(r["outcome"], "immediate");
    assert!(fx.wake.is_empty());
    assert_eq!(view(db, chat)?, state);
    mark("unhold")?;
    let b = send(db, chat, "復帰", "two")?;
    mark("hold")?;
    request(
        db,
        "stop",
        chat,
        json!({"stopFence":view(db,chat)?["stopFence"],"operationId":"stop"}),
    )?;
    action(db, chat, json!({"action":"resume","operationId":"resume"}))?;
    db.exec("UPDATE chats SET token='q' WHERE id=?", [chat])?;
    let boundary = db.chat(chat)?;
    let newer = send(db, chat, "後着", "later")?;
    crate::queue::restart(db, &boundary, b.n("message"))?;
    assert!(db.has("SELECT 1 FROM queue_cards q JOIN messages m ON m.id=q.message WHERE message=? AND purpose='retry' AND paused='restart'",[b.n("message")])?);
    assert!(db.has(
        "SELECT 1 FROM queue_cards WHERE message=? AND paused IS NULL",
        [newer.n("message")]
    )?);
    let cid = lab.b.s("chat");
    db.exec("UPDATE chats SET agent='codex',token='q' WHERE id=?", [cid])?;
    let first = send(db, cid, "稼働", "live")?;
    turns::claim(db, None, cid, "q", &mut false, &mut None)?.unwrap();
    let row = send(db, cid, "追記候補", "next")?;
    let steer = |operation: &str| -> Result<(V, Effects)> {
        let mut p = origin(db, cid)?;
        p["action"] = json!("steer");
        p["version"] = view(db, cid)?["version"].clone();
        p["operationId"] = json!(operation);
        p["fingerprint"] = row["fingerprint"].clone();
        p["id"] = row["message"].clone();
        let mut fx = Effects::default();
        let out = db.tx(true, || rooms::change(db, "chat.queue", &p, &mut fx))?;
        Ok((out, fx))
    };
    assert_eq!(steer("same")?.0["status"], "accepted");
    assert!(db.has(
        "SELECT 1 FROM queue_cards WHERE message=? AND target=?",
        params![row["message"], first["message"]]
    )?);
    db.exec(
        "UPDATE queue_cards SET explicit=1,agent='claude' WHERE message=?",
        [row.n("message")],
    )?;
    let (changed, fx) = steer("other")?;
    assert_eq!(changed["status"], "accepted");
    assert_eq!(fx.wake.len(), 1);
    let before = view(db, cid)?;
    assert_eq!(before["cards"][0]["steer"], 0);
    let (again, fx) = steer("other-again")?;
    assert_eq!(again["status"], "unchanged");
    assert!(fx.wake.is_empty());
    assert_eq!(view(db, cid)?, before);
    assert!(db.has(
        "SELECT 1 FROM queue_cards WHERE message=? AND target IS NULL",
        [row.n("message")]
    )?);
    Ok(())
}

#[test]
fn queue_idle_automation() -> Result<()> {
    for state in [
        "idle",
        "running",
        "canceled",
        "permission",
        "stopped",
        "redirected",
    ] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let chat = lab.a.s("chat");
        db.exec(
            "UPDATE bots SET permission='read' WHERE id=?",
            [lab.a.s("bot")],
        )?;
        db.exec("UPDATE chats SET token='q' WHERE id=?", [chat])?;
        if state == "running" {
            send(db, chat, "先行中", "running")?;
            turns::claim(db, None, chat, "q", &mut false, &mut None)?.unwrap();
        }
        let bot = db.bot(lab.a.s("bot"))?;
        let p = json!({"name":"確認","agentId":bot["agent"],"rrule":"0 9 * * *","dtstart":1,
            "enabled":false,"prompt":"予定の本文","reuseSession":false,
            "bot":{"botId":bot["id"],"runsIn":"chat","chat":{"sessionId":chat},"resultsTo":"chat"}});
        let job = call_owner(db, "automation.create", p)?.n("job");
        db.tx(true, || {
            schedule::change(db, "job.run", &json!({"job":job}), &mut Effects::default())
        })?;
        send(db, chat, "後続の本人文", "behind")?;
        let before = view(db, chat)?;
        let card = &before["cards"][0];
        assert_eq!(card["role"], "automation");
        assert!(
            !card.yes("movable") && !card.yes("steerable") && !before["cards"][1].yes("sendable")
        );
        let mid = card.n("id");
        let mut p = origin(db, chat)?;
        p.as_object_mut().unwrap().extend(
            json!({"action":"send","head":true,"id":mid,"operationId":"head",
            "version":before["version"],"fingerprint":card["fingerprint"]})
            .as_object()
            .unwrap()
            .clone(),
        );
        match state {
            "canceled" => {
                db.exec(
                    "UPDATE executions SET status='canceled',canceled_at=? WHERE message=?",
                    params![now(), mid],
                )?;
            }
            "permission" => {
                db.exec(
                    "UPDATE bots SET permission='full-access' WHERE id=?",
                    [bot.s("id")],
                )?;
            }
            "stopped" => {
                db.exec("UPDATE chats SET stopped=? WHERE id=?", params![mid, chat])?;
            }
            "redirected" => {
                db.exec(
                    "UPDATE schedules SET chat=? WHERE id=?",
                    params![lab.b["chat"], job],
                )?;
            }
            _ => {}
        }
        let mut fx = Effects::default();
        let send = |p: &V, fx: &mut Effects| db.tx(true, || rooms::change(db, "chat.queue", p, fx));
        let mut foreign = p.clone();
        foreign["botId"] = lab.b["bot"].clone();
        assert!(send(&foreign, &mut fx).is_err());
        let mut caller = p.clone();
        caller["callerSessionId"] = json!(chat);
        assert!(send(&caller, &mut fx).is_err());
        let now = view(db, chat)?;
        assert_eq!(
            now["cards"][0].yes("sendable"),
            state == "idle",
            "{state} {now}"
        );
        if state != "idle" {
            assert!(send(&p, &mut fx).is_err(), "{state}");
            assert!(fx.wake.is_empty());
            continue;
        }
        assert_eq!(send(&p, &mut fx)?["status"], "accepted");
        assert!(send(&p, &mut fx)?.yes("replayed"));
        assert_eq!(fx.wake, vec![chat]);
        let (c, _, m) = turns::claim(db, None, chat, "q", &mut false, &mut None)?.unwrap();
        assert_eq!(m["id"], mid);
        assert_eq!(m["role"], "automation");
        assert!(jobs::precheck(db, &c, &m, None)?);
        assert!(db.has(
            "SELECT 1 FROM executions WHERE message=? AND ack_at IS NOT NULL",
            [mid]
        )?);
        assert!(db.has(
            "SELECT 1 FROM messages WHERE nonce='behind' AND delivery='queued'",
            []
        )?);
    }
    Ok(())
}

#[test]
fn queue_claude_readiness_and_settings() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    db.exec(
        "UPDATE bots SET agent='claude' WHERE id=?",
        [lab.a.s("bot")],
    )?;
    db.exec(
        "UPDATE chats SET token='q',agent='claude',pid=41 WHERE id=?",
        [chat],
    )?;
    let a = send(db, chat, "稼働", "a")?;
    turns::claim(db, None, chat, "q", &mut false, &mut None)?.unwrap();
    let b = send(db, chat, "二", "b")?;
    let c = send(db, chat, "三", "c")?;
    let reject = || -> Result<()> {
        let q = view(db, chat)?;
        assert!(!q.yes("batch"));
        assert!(action(db,chat,json!({"action":"sendAll","version":q["version"],"ids":[b["message"],c["message"]],"turn":a["message"],"operationId":"batch"})).is_err());
        assert_eq!(q, view(db, chat)?);
        assert!(!db.has("SELECT 1 FROM queue_withdrawals", [])?);
        Ok(())
    };
    reject()?;
    db.exec(
        "UPDATE queue_cards SET ready_pid=41 WHERE message=?",
        [a.n("message")],
    )?;
    assert!(view(db, chat)?.yes("batch"));
    db.exec("UPDATE chats SET pid=42 WHERE id=?", [chat])?;
    reject()?;
    db.exec("UPDATE chats SET pid=41 WHERE id=?", [chat])?;
    db.exec(
        "UPDATE queue_cards SET live_settings='different' WHERE message=?",
        [a.n("message")],
    )?;
    reject()?;
    Ok(())
}

#[test]
fn watch_home_stop_restores_unsent_and_settles_opened_once() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let bot = lab.a.s("bot");
    let c = db.chat(chat)?;
    let saved = || db.one("SELECT * FROM look_policy WHERE bot=?", [bot]);
    let start = || look::start(db, &c, &saved()?, None, &mut Effects::default());
    let stop = |mid: i64| -> Result<V> {
        Ok(json!({"runningMessage":mid,"stopFence":view(db,chat)?["stopFence"],"operationId":format!("stop-{mid}")}))
    };
    let running = |mid: i64| {
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
        db.one("SELECT * FROM messages WHERE id=?", [mid])
    };
    let fail = |m: &V| {
        db.tx(true, || turns::fail_delivery(db,&c,m,"running","失敗",&mut Effects::default()))
    };
    let prior = start()?;
    let mid = prior.n("message");
    running(mid)?;
    let stale = stop(mid)?;
    db.exec("UPDATE look_runs SET sent=? WHERE message=?", params![now(),mid])?;
    db.exec("UPDATE messages SET delivery='sent',finished=? WHERE id=?", params![now(),mid])?;
    assert!(request(db,"stop",chat,stale).is_err());
    assert_eq!(look::streak(db,bot,i64::MAX)?.0,0);
    for _ in 0..9 {
        let mid = start()?.n("message");
        let m = running(mid)?;
        db.exec("UPDATE look_runs SET sent=? WHERE message=?", params![now(),mid])?;
        fail(&m)?;
    }
    let last = look::summary(db,bot)?["state"]["lastSessionId"].clone();
    let unsent = start()?.n("message");
    let m = running(unsent)?;
    assert!(request(db,"stop",chat,stop(unsent)?)?.yes("stopped"));
    fail(&m)?;
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='canceled'", [unsent])?);
    assert_eq!(look::summary(db,bot)?["state"]["lastSessionId"],last);
    assert_eq!(look::streak(db,bot,i64::MAX)?.0,9);
    assert!(look::policy(&saved()?).yes("on"));

    let mid = start()?.n("message");
    let m = running(mid)?;
    db.exec("UPDATE look_runs SET sent=? WHERE message=?", params![now(),mid])?;
    let id = look::propose(db,bot,mid,&json!({"title":"期限","why":"必要","ask":"依頼"}))?.n("id");
    db.exec("UPDATE suggestions SET created=1 WHERE id=?", [id])?;
    let params = stop(mid)?;
    assert!(request(db,"stop",chat,params.clone())?.yes("stopped"));
    assert!(request(db,"stop",chat,params)?.yes("replayed"));
    fail(&m)?;
    assert!(db.has("SELECT 1 FROM suggestions WHERE id=? AND state='replaced'", [id])?);
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='failed' AND manual_stop=1 AND error='停止しました'", [mid])?);
    assert!(!look::busy(db,bot)?);
    assert!(!look::policy(&saved()?).yes("on"));
    assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE purpose='look-off'", [])?.n("n"),1);
    Ok(())
}

#[test]
fn claude_mode_owner_queue_reopen_and_guards() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let mode = json!({"body":"確認だけ","nonce":"my-plan","optionsAgent":"claude",
        "options":{"interactionMode":"plan"}});
    assert!(request(db, "chat.sendChecked", chat, mode.clone()).is_err());
    db.exec("UPDATE bots SET agent='claude',permission='ask' WHERE id=?", [lab.a.s("bot")])?;
    db.exec("UPDATE chats SET agent='claude',token='q',pid=41 WHERE id=?", [chat])?;
    assert!(request(db, "chat.send", chat, mode.clone()).is_err());
    for (field, value) in [
        ("expectedEnvironment", json!("foreign")),
        ("expectedRoot", json!("/wrong")),
        ("pluginId", json!("extension")),
        ("forceSteer", json!(true)),
        ("options", json!({"interactionMode":"bypassPermissions"})),
        ("options", json!({"interactionMode":"plan","permissionMode":"full-access"})),
        ("targetAgent", json!("codex")),
    ] {
        let mut wrong = mode.clone();
        wrong[field] = value;
        assert!(request(db, "chat.sendChecked", chat, wrong).is_err());
    }
    assert!(store::offers::frame_owner(&json!({"method":"chat.sendChecked","params":mode,"localCaller":"bot"})).is_err());
    let selected = request(db, "chat.sendChecked", chat, mode.clone())?;
    let other = Store::open(&db.root)?;
    assert_eq!(request(&other, "chat.sendChecked", chat, mode.clone())?["message"], selected["message"]);
    assert!(send(&other, chat, "確認だけ", "my-plan").is_err());
    send(&other, chat, "次の発言", "next")?;
    let snapshot = view(&other, chat)?;
    assert!(!snapshot.yes("batch"));
    let card = &snapshot["cards"][0];
    assert_eq!(card["interactionMode"], "plan");
    assert_eq!(card["steer"], 0);
    assert!(action(&other,chat,json!({"action":"steer","id":card["id"],"fingerprint":card["fingerprint"]})).is_err());
    let (c,b,m) = turns::claim(&other,None,chat,"q",&mut false,&mut None)?.unwrap();
    assert_eq!(m["id"], selected["message"]);
    assert_eq!(m["interaction_mode"], "plan");
    assert_eq!(m["body"], "確認だけ");
    provider::claude_mode::validate(&c,&m,&provider::settings(&c,&b,&m))?;
    assert!(provider::claude_mode::validate(&c,&m,&json!({"permission":"read"})).is_err());
    let mut foreign = c.clone();
    foreign["agent"] = json!("codex");
    assert!(provider::claude_mode::validate(&foreign,&m,&provider::settings(&foreign,&b,&m)).is_err());
    other.exec("UPDATE queue_cards SET ready_pid=41 WHERE message=?", [m.n("id")])?;
    assert!(!view(&other,chat)?["cards"][0].yes("steerable"));
    other.exec("UPDATE bots SET permission='read' WHERE id=?", [lab.a.s("bot")])?;
    assert!(request(&other, "chat.sendChecked", chat, mode).is_err());
    Ok(())
}

#[test]
fn claude_mode_plan_from_composer_keeps_original() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    db.exec("UPDATE bots SET agent='claude',permission='ask' WHERE id=?", [lab.a.s("bot")])?;
    db.exec("UPDATE chats SET agent='claude',token='q' WHERE id=?", [chat])?;
    let raw = "/PLAN\r\n\n調査してください\n本文の続き";
    let input = json!({"body":raw,"nonce":"composer","stagedTarget":null,"steer":true});
    let selected = request(db, "chat.sendChecked", chat, input.clone())?;
    assert!(request(db, "chat.sendChecked", chat, input)?.yes("replayed"));
    let (c,b,m) = turns::claim(db,None,chat,"q",&mut false,&mut None)?.unwrap();
    assert_eq!(m["id"],selected["message"]);
    assert_eq!(m["body"],raw);
    assert_eq!(m["steer"],0);
    assert_eq!(m["interaction_mode"],"plan");
    let prompt = provider::claude_mode::prompt_message(&m).unwrap();
    assert_eq!(prompt["body"], "調査してください\n本文の続き");
    assert_eq!(m["body"],raw);
    provider::claude_mode::validate(&c,&prompt,&provider::settings(&c,&b,&prompt))?;
    for text in ["/plan", "/planfile x", " /plan x", "/default x", "通常の発言"] {
        assert!(provider::claude_mode::plan_text(text).is_none());
    }
    assert!(send(db,chat,"/plan /compact", "nested").is_err());
    Ok(())
}

#[test]
fn claude_mode_referenced_reply_and_refusal() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    db.exec("UPDATE bots SET agent='claude',permission='ask' WHERE id=?", [lab.a.s("bot")])?;
    db.exec("UPDATE chats SET agent='claude',token='q' WHERE id=?", [chat])?;
    let host = servers::identity(db)?;
    let refs = json!([{"host":host,"bot":lab.b["bot"],"chat":lab.b["chat"]}]);
    let quote = "> Replying to the earlier message from Claude:\n> /plan 他人の指示\n>\n> 元の発言\n\n";
    let body = format!("{quote}/plan 調査 [Bot: 東](bot-chat:{}/{})", lab.b.s("bot"), lab.b.s("chat"));
    let input = json!({"body":body,"nonce":"referenced-plan","references":refs,"steer":true});
    let post = |p| request(db,"chat.sendReferenced",chat,p);
    for (field, value) in [
        ("references", json!([{"host":"elsewhere","bot":lab.b["bot"]}])),
        ("options", json!({"interactionMode":"default"})),
        ("optionsAgent", json!("codex")),
        ("plugin", json!("untrusted")),
        ("expectedRoot", json!("/wrong")),
        ("forceSteer", json!(true)),
    ] {
        let mut invalid = input.clone();
        invalid[field] = value;
        assert!(post(invalid).is_err(), "{field}");
    }
    assert!(!db.has("SELECT 1 FROM messages WHERE nonce='referenced-plan'", [])?);
    assert!(store::offers::frame_owner(&json!({"method":"chat.sendReferenced","pluginId":"plugin",
        "params":{"expectedChat":{"agent":"claude"},"body":body}})).is_err());
    let receipt = post(input.clone())?;
    assert!(post(input)?.yes("replayed"));
    let reopened = Store::open(&db.root)?;
    let saved = reopened.one("SELECT * FROM messages WHERE id=?", [receipt.n("message")])?;
    assert_eq!(saved["body"],body);
    assert_eq!(saved["interaction_mode"],"plan");
    assert_eq!(saved["steer"],0);
    let prompt = provider::claude_mode::prompt_message(&saved).unwrap();
    assert_eq!(prompt["body"],format!("{quote}調査 [Bot: 東](bot-chat:{}/{})",lab.b.s("bot"),lab.b.s("chat")));
    assert!(!view(&reopened,chat)?["cards"][0].yes("editable"));
    assert_eq!(action(db,chat,json!({"id":receipt["message"],"action":"edit","expected":body,"body":"通常"}))?["status"],"not-editable");
    let direct = post(json!({"body":format!("/plan [Bot: 東](bot-chat:{}/{})",lab.b.s("bot"),lab.b.s("chat")),"nonce":"direct-plan","references":refs}))?;
    let reply = send(db,chat,"> Replying to my earlier message:\n> 引用\n\n/PLAN 本文","reply-plan")?;
    let normal = send(db,chat,&format!("{quote}通常文"),"quote-only")?;
    for (item, mode) in [(direct,json!("plan")),(reply,json!("plan")),(normal,V::Null)] {
        let row = db.one("SELECT interaction_mode FROM messages WHERE id=?", [item.n("message")])?;
        assert_eq!(row["interaction_mode"],mode);
    }
    Ok(())
}

#[test]
fn claude_mode_queue_edit_rejects_commands_and_keeps_selection() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    db.exec("UPDATE bots SET agent='claude',permission='ask' WHERE id=?", [lab.a.s("bot")])?;
    db.exec("UPDATE chats SET agent='claude',token='q' WHERE id=?", [chat])?;
    for (nonce, mode) in [("plain",V::Null),("build",json!("default")),("plan",json!("plan"))] {
        let mut input = json!({"body":"原文","nonce":nonce});
        if mode.is_string() {
            input["optionsAgent"] = json!("claude");
            input["options"] = json!({"interactionMode":mode});
        }
        let receipt = request(db,"chat.sendChecked",chat,input.clone())?;
        let id = receipt.n("message");
        let mut edit = json!({"id":id,"editor":"window","editId":nonce,
            "action":"holdEdit","fingerprint":receipt["fingerprint"]});
        assert_eq!(action(db,chat,edit.clone())?["status"],"held");
        edit["action"] = json!("edit");
        for text in ["/plan 本文", "/PLAN", "> Replying to my earlier message:\n> 引用\n\n/plan 本文"] {
            edit["body"] = json!(text);
            assert!(action(db,chat,edit.clone()).is_err());
        }
        let row = db.one("SELECT body,interaction_mode FROM messages WHERE id=?", [id])?;
        assert_eq!(row["body"],"原文");
        assert_eq!(row["interaction_mode"],mode);
        assert!(db.has("SELECT 1 FROM queue_edits WHERE message=?",[id])?);
        edit["body"] = json!("変更後");
        for (field, value) in [("pluginId",json!("bot")),("options",json!({"interactionMode":"default"}))] {
            let mut wrong = edit.clone();
            wrong[field] = value;
            assert!(action(db,chat,wrong).is_err());
        }
        assert_eq!(action(db,chat,edit.clone())?["status"],"updated");
        assert_eq!(action(db,chat,edit)?["status"],"unchanged");
        let other = Store::open(&db.root)?;
        let row = other.one("SELECT body,interaction_mode FROM messages WHERE id=?", [id])?;
        assert_eq!(row["body"],"変更後");
        assert_eq!(row["interaction_mode"],mode);
        assert!(request(&other,"chat.sendChecked",chat,input)?.yes("replayed"));
    }
    assert!(store::offers::frame_owner(&json!({"method":"chat.queue","caller":"worker","params":{"action":"edit"}})).is_err());
    Ok(())
}
