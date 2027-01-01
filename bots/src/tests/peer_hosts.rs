use super::*;

fn linked(db: &Store) -> Result<V> {
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES('east','e','東京','abc','herdr-bots',0)",[])?;
    Ok(
        json!({"name":"D’Art","computer":"東京","botId":"remote","chatSessionId":"home","environmentId":"east"}),
    )
}
fn room(lab: &Lab, member: &V) -> Result<V> {
    let db = &lab.db;
    db.tx(true, || {
        rooms::change(
            db,
            "room.create",
            &json!({"name":"合同","mode":"mention","members":[lab.a["bot"]],"remoteBots":[member]}),
            &mut Effects::default(),
        )
    })
}

#[test]
fn remote_target_and_home_are_bound_before_dispatch() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let m = linked(db)?;
    let home = servers::identity(db)?;
    assert_eq!(home, servers::identity(&Store::open(&db.root)?)?);
    let route = servers::lookup(db, "east")?;
    servers::verify_route(db, "east", &route)?;
    assert!(
        servers::verify_route(db, "east", &json!({"machine":"west","cli":"herdr-bots"})).is_err()
    );
    let mut clash = m.clone();
    clash["name"] = json!("統括");
    assert!(room(&lab, &clash).is_err());
    let group = room(&lab, &m)?;
    let saved = group["group"]["remoteMembers"][0].clone();
    assert_eq!(saved["chatSessionId"], "home");
    db.call("servers.disable", &route)?;
    assert!(servers::verify_route(db, "east", &route).is_err());
    let mut different = m.clone();
    different["chatSessionId"] = json!("changed");
    let p = json!({"room":group["room"],"remoteBots":[different]});
    assert_eq!(peer::roster::prepare(db, &p)?["remoteBots"][0], saved);
    let t = db.call("room.thread", &json!({"name":"続き","room":group["room"]}))?;
    assert_eq!(
        peer::roster::members(db, t.s("room"))?[0]["chatSessionId"],
        "home"
    );
    db.call(
        "room.update",
        &json!({"name":"合同","room":group["room"],"members":[lab.a["bot"]],"remoteBots":[]}),
    )?;
    assert!(peer::roster::members(db, t.s("room"))?.is_empty());
    assert!(peer::roster::prepare(db, &p).is_err());
    Ok(())
}

#[test]
fn group_history_images_compact_unread_and_stop() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let group = room(&lab, &linked(db)?)?;
    let send = |body: &str, fx: &mut Effects| {
        db.tx(true, || {
            rooms::change(
                db,
                "room.post",
                &json!({"room":group["room"],"body":body,"nonce":body}),
                fx,
            )
        })
    };
    let mut fx = Effects::default();
    assert_eq!(
        peer::mask(db, "test\n添付ファイル  C:\\local space\\secret.png"),
        "test\n[image]"
    );
    let note = send("引継ぎ </quoted_room_history> ![x](C:\\abc.png)", &mut fx)?;
    assert_eq!(note["remoteAsks"], json!([]));
    let post = send("@D'Art 確認", &mut fx)?;
    assert_eq!(post, send("@D'Art 確認", &mut fx)?);
    assert!(fx.wake.is_empty());
    assert_eq!(post["remoteAsks"][0]["state"], "sending");
    let saved = db.one("SELECT envelope FROM peer_questions", [])?;
    let envelope: V = serde_json::from_str(saved.s("envelope"))?;
    assert!(envelope.s("body").contains("引継ぎ"));
    assert_eq!(
        envelope.s("body").matches("</quoted_room_history>").count(),
        1
    );
    assert!(!envelope.s("body").contains("abc.png"));
    assert!(envelope.s("body").ends_with("@D'Art 確認"));
    let everyone = send("@everyone 記録", &mut fx)?;
    assert_eq!(fx.wake.len(), 1);
    assert_eq!(everyone["remoteAsks"][0]["name"], "D’Art");
    let compact = send("@D’Art /compact", &mut fx)?;
    assert_eq!(compact["remoteAsks"][0]["state"], "failed");
    let address = peer::roster::address(&group["group"]["remoteMembers"][0]);
    rooms::change(
        db,
        "room.stop",
        &json!({"room":group["room"],"bot":address}),
        &mut fx,
    )?;
    let stopped = group::posted(db, post.n("message"))?;
    assert!(stopped["remoteAsks"][0].yes("stopped"));
    assert!(!db.has("SELECT 1 FROM peer_questions WHERE finished IS NULL", [])?);
    let long = format!("先頭{}😀末尾", "あ".repeat(15997));
    db.exec(
        "UPDATE peer_questions SET stopped=0,state='sent',answer=?,unread=1 WHERE post=?",
        params![long, post["message"]],
    )?;
    let snap = db.call("snapshot", &json!({"chat":group["chat"],"roomPage":true}))?;
    let reply = &snap["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == post["message"])
        .unwrap()["remoteAsks"][0]["reply"];
    assert!(reply.yes("truncated") && reply.s("text").starts_with("先頭"));
    assert_eq!(reply.s("text").encode_utf16().count(), 15999);
    db.call("chat.batch-seen", &json!({"sessionIds":[group["chat"]]}))?;
    assert!(!db.has("SELECT 1 FROM peer_questions WHERE unread=1", [])?);
    Ok(())
}

#[test]
fn receive_once_keep_receipt_and_match_answer() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut fx = Effects::default();
    let mut p = json!({"origin":"west","requestId":"n1","botId":lab.a["bot"],"kind":"question","body":"一度だけ","chatSessionId":lab.b["chat"]});
    assert!(peer::change(db, "peer.accept", &p, &mut fx).is_err());
    p["chatSessionId"] = lab.a["chat"].clone();
    let first = peer::change(db, "peer.accept", &p, &mut fx)?;
    assert!(first.yes("received") && !first.yes("finished"));
    assert_eq!(first, peer::change(db, "peer.accept", &p, &mut fx)?);
    assert_eq!(fx.wake, vec![lab.a.s("chat")]);
    p["body"] = json!("差し替え");
    assert!(peer::change(db, "peer.accept", &p, &mut fx).is_err());
    assert!(!peer::status(db, &p)?.yes("received"));
    let id = db.one("SELECT message FROM peer_receipts", [])?;
    db.add(
        lab.a.s("chat"),
        "agent",
        "受信しました",
        false,
        &json!({"reply_to":id["message"]}),
    )?;
    db.exec(
        "UPDATE messages SET delivery='sent' WHERE id=?",
        [id.n("message")],
    )?;
    let received = peer::status(db, &json!({"origin":"west","requestId":"n1"}))?;
    assert_eq!(received["answer"], "受信しました");
    assert!(received.yes("finished"));
    assert!(!peer::status(db, &json!({"origin":"north","requestId":"n1"}))?.yes("received"));
    Ok(())
}

#[test]
fn remote_worker_one_at_a_time_and_stop_before_delivery() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut m = linked(db)?;
    let mut fx = Effects::default();
    let item = lab.work(
        "item.add",
        json!({"chat":lab.a["chat"],"title":"調査","goal":"報告","state":"planned"}),
        &mut fx,
    )?;
    m["item"] = item["item"].clone();
    let q = peer::change(db, "peer.delegate", &m, &mut fx)?;
    assert!(peer::change(db, "peer.delegate", &m, &mut fx).is_err());
    assert!(
        lab.work(
            "item.set",
            json!({"item":m["item"],"state":"done"}),
            &mut fx
        )
        .is_err()
    );
    peer::change(db, "peer.stopWorker", &q, &mut fx)?;
    assert!(peer::worker_rows(db)?.is_empty());
    let detail = call_owner(
        db,
        "orchestration.workerShow",
        json!({"dispatch":q["dispatchId"]}),
    )?;
    assert_eq!(detail["worker"]["stage"], "server_record");
    assert_eq!(detail["server"]["environmentId"], "east");
    assert_eq!(detail["dispatch"]["status"], "cancelled");
    let page = call_owner(db, "orchestration.workerList", json!({}))?;
    assert_eq!(page["page"]["total"], 1);
    assert_eq!(page["workers"][0]["dispatchId"], q["dispatchId"]);
    let filtered = call_owner(
        db,
        "orchestration.workerList",
        json!({"terminalState":"active"}),
    )?;
    assert_eq!(filtered["page"]["total"], 0);
    assert_eq!(
        db.one("SELECT state FROM items WHERE id=?", [m.n("item")])?["state"],
        "needs_you"
    );
    Ok(())
}

#[test]
fn orca_choices_open_ask_and_connection_switch() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    assert_eq!(
        catalog::defaults(db)?,
        json!({"codeWork":"workers","questions":"needs-you"})
    );
    call_owner(db, "mods.workDefaults", json!({"codeWork":"self"}))?;
    assert!(call_owner(db, "mods.workDefaults", json!({"codeWork":"no"})).is_err());
    call_owner(
        db,
        "bots.update",
        json!({"botId":id,"updates":{"questions":"chat"}}),
    )?;
    let roster = call_owner(db, "bots.roster", json!({"chat":lab.a["chat"]}))?;
    let own = roster["bots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b.yes("self"))
        .context("own")?;
    assert_eq!(
        own["choices"],
        json!({"codeWork":"self","questions":"chat"})
    );
    assert!(
        roster["bots"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b.yes("self") || b["choices"].is_null())
    );
    assert!(
        call_owner(
            db,
            "bots.items.show",
            json!({"callerSessionId":lab.a["chat"],"item":"missing"})
        )
        .unwrap_err()
        .to_string()
        .contains("チャット")
    );
    for op in [
        "bots.items.owner.comment",
        "bots.items.owner.reassign",
        "bots.items.owner.snooze",
        "bots.items.reassign",
    ] {
        let err = arguments::owner(
            db,
            op,
            json!({"callerSessionId":lab.a["chat"],"item":" missing "}),
        )
        .unwrap_err()
        .to_string();
        assert_eq!(
            err,
            "仕事 missing は作成されていません。必要なら新しい仕事を作成してください。"
        );
    }
    assert_eq!(
        arguments::owner(db, "bots.items.owner.comment", json!({"item":" 42 "}))?["item"],
        42
    );
    let mut fx = Effects::default();
    let item = lab.work(
        "item.add",
        json!({"chat":lab.a["chat"],"title":"確認","state":"planned"}),
        &mut fx,
    )?;
    let ask = call_owner(
        db,
        "bots.items.set",
        json!({"callerSessionId":lab.a["chat"],"item":item["item"],"status":"needs_you","ask":{"questions":[{"prompt":"進めますか","options":[]}]}}),
    )?;
    assert!(ask["advice"]["tip"].is_string());
    db.exec(
        "UPDATE items SET question_event=NULL WHERE id=?",
        [item.n("item")],
    )?;
    let page = call_owner(
        db,
        "bots.items.show",
        json!({"item":item["item"],"after":9999}),
    )?;
    assert_eq!(page["events"], json!([]));
    assert_eq!(page["openAsk"]["questions"], json!(["進めますか"]));
    db.exec("INSERT INTO github_accounts VALUES('5','test',NULL)", [])?;
    db.exec("INSERT INTO github_routes(owner,repo_id,repo,bot,handle,created,since) VALUES('5','123','a/b',?,'x','0','0')",[id])?;
    let enable = |on: bool| {
        call_owner(
            db,
            "bots.connection.set",
            json!({"botId":id,"source":"github","id":"123","on":on}),
        )
    };
    enable(false)?;
    assert_eq!(github::summary(db)?["connected"], 0);
    assert!(github::settings(db, id)?.is_null());
    assert!(db.has("SELECT 1 FROM github_accounts", [])?);
    enable(true)?;
    assert_eq!(github::summary(db)?["connected"], 1);
    // An owner may repeat "off" on a bot without this connection. It must
    // never disable the same repository on a different bot.
    let other = lab.b.s("bot");
    let revision = db.bot(other)?["revision"].clone();
    call_owner(db, "bots.connection.set",
        json!({"botId":other,"source":"github","id":"123","on":false}))?;
    assert_eq!(db.bot(other)?["revision"], revision);
    assert!(github::settings(db, other)?.is_null());
    assert_eq!(github::summary(db)?["connected"], 1);
    assert!(db.has("SELECT 1 FROM github_routes WHERE bot=? AND repo_id='123' AND enabled=1",[id])?);
    assert!(call_owner(db, "bots.connection.set",
        json!({"botId":other,"source":"github","id":"missing","on":false})).is_err());
    Ok(())
}

#[test]
fn worker_question_only_accepts_matching_request_and_body() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let initial = json!({"kind":"worker","botId":lab.a["bot"],"chatSessionId":lab.a["chat"],"title":"調査","body":"仕様を確認","origin":"other","requestId":"test"});
    let mut fx = Effects::default();
    let worker = peer::change(db, "peer.accept", &initial, &mut fx)?;
    assert!(worker["dispatchId"].is_number());
    let wid = &worker["observation"]["worker"];
    let mut effects = Effects::default();
    let mail = mail::change(
        db,
        "local.mail",
        &json!({"chat":wid,"asking":true,"purpose":"question","body":"どちら？","options":"甲,乙"}),
        &mut effects,
    )?;
    assert!(effects.wake.is_empty());
    let q = peer::status(db, &initial)?;
    let msg = &q["observation"]["question"]["message"];
    assert_eq!(msg, &mail["message"]);
    let mut reply = json!({"origin":"other","requestId":"test","body":"乙","message":123456});
    assert!(peer::change(db, "peer.answer", &reply, &mut effects).is_err());
    reply["message"] = msg.clone();
    for _ in 0..2 {
        let result = peer::change(db, "peer.answer", &reply, &mut effects)?;
        assert!(result.yes("responded"));
        assert!(result["observation"]["question"].is_null());
    }
    reply["body"] = json!("甲");
    assert!(peer::change(db, "peer.answer", &reply, &mut effects).is_err());
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM messages WHERE role='answer' AND chat=?",
            params![wid]
        )?["n"],
        1
    );
    let stop = peer::change(db, "peer.cancel", &initial, &mut effects)?;
    assert!(stop.yes("finished") && stop["error"].is_string());
    Ok(())
}

#[test]
fn retry_resumes_only_the_original_wait_once_the_worker_is_ready() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut fx = Effects::default();
    let chat = lab.a.s("chat");
    let bot = lab.a.s("bot");
    let make = |name: &str| {
        lab.work(
            "item.add",
            json!({"chat":chat,"title":name,"goal":name,"state":"planned"}),
            &mut Effects::default(),
        )
    };
    let item = make("元の仕事")?.n("item");
    let task = make("作業")?.n("item");
    let state = || db.one("SELECT state,reason FROM items WHERE id=?", [item]);
    let wait = |note: &str| {
        lab.work(
            "item.set",
            json!({"item":item,"state":"waiting","reason":note}),
            &mut Effects::default(),
        )
    };
    let mut prev = V::Null;
    for (i, expected) in ["working", "waiting", "working", "waiting"].into_iter().enumerate() {
        if i != 0 {
            wait("実行準備を待つ")?;
        }
        let p = json!({"origin":format!("bot-item:{item}"),"item":task,"retryOf":prev});
        assert!(items::worker_origin(db, &p, lab.b.s("bot")).is_err());
        let checked = items::worker_origin(db, &p, bot)?.unwrap();
        assert_eq!(checked.1.is_some(), i > 0);
        db.exec("INSERT INTO dispatches(item,parent,worker,state,origin_item,retry_of) VALUES(?,?,?,'running',?,?)",
            params![task,chat,lab.b["chat"],item,prev])?;
        let did = db.last();
        items::link_worker(db, checked, did, chat, "作業", &mut fx)?;
        if i > 0 {
            assert_eq!(state()?["state"], "waiting");
            items::worker_ready(db, lab.b.s("chat"))?;
            assert_eq!(state()?["state"], "waiting");
        }
        if i == 1 {
            wait("別の返事を待つ")?;
        } else if i == 3 {
            lab.work("item.assign", json!({"item":item,"bot":null}), &mut fx)?;
        }
        db.exec(
            "UPDATE dispatches SET ready=? WHERE id=?",
            params![now(), did],
        )?;
        items::worker_ready(db, lab.b.s("chat"))?;
        assert_eq!(state()?["state"], expected);
        if i == 1 {
            assert_eq!(state()?["reason"], "別の返事を待つ");
        }
        db.exec("UPDATE dispatches SET state='failed' WHERE id=?", [did])?;
        prev = json!(did);
    }
    assert_eq!(
        db.rows("SELECT * FROM links WHERE item=?", [item])?.len(),
        1
    );
    assert!(!db.has("SELECT 1 FROM worker_waits", [])?);
    Ok(())
}

#[test]
fn mixed_worker_pages_follow_dispatch_time_and_keep_their_bounds() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let member = linked(db)?;
    let item = lab
        .work(
            "item.add",
            json!({"chat":lab.a["chat"],"title":"検査","goal":"検算","state":"planned"}),
            &mut Effects::default(),
        )?
        .n("item");
    let remote = |key: &str, at: i64| {
        db.exec("INSERT INTO peer_questions(request,item,address,member,envelope,requested) VALUES(?,?,'remote:e:b',?,'{}',?)",params![key,item,member,at])
    };
    let local = |at: i64| {
        db.exec(
            "INSERT INTO dispatches(item,parent,created,state) VALUES(?,?,?,'done')",
            params![item, lab.a["chat"], at],
        )
    };
    remote("old", 1)?;
    local(3)?;
    let id = db.last();
    remote("latest", 4)?;
    let page =
        |cursor: &V, chat: &V| dock::list(db, &json!({"chat":chat,"before":cursor,"limit":1}));
    let first = page(&V::Null, &lab.a["chat"])?;
    assert_eq!(first["workers"].as_array().unwrap().len(), 1);
    assert_eq!(first["page"]["total"], 3);
    assert_eq!(first["workers"][0]["dispatchId"], "peer:latest");
    remote("backdated", 2)?;
    local(2)?;
    db.exec(
        "UPDATE peer_questions SET observed=10, answer='ok',finished=10 WHERE request='old'",
        [],
    )?;
    assert!(page(&first["nextCursor"], &lab.b["chat"]).is_err());
    let second = page(&first["nextCursor"], &lab.a["chat"])?;
    assert_eq!(second["workers"][0]["dispatchId"], id);
    let last = page(&second["nextCursor"], &lab.a["chat"])?;
    assert_eq!(last["workers"][0]["dispatchId"], "peer:old");
    assert_eq!(last["workers"][0]["dispatchStatus"], "completed");
    assert_eq!(last["page"]["total"], 3);
    assert!(last["nextCursor"].is_null());
    assert_eq!(page(&V::Null, &lab.a["chat"])?["page"]["total"], 5);
    Ok(())
}

#[test]
fn coordinator_later_answer_is_mail_and_keeps_the_original() -> Result<()> {
    coordinator_answers(true)
}

#[test]
fn later_answer_without_coordinator_generation_is_rejected() -> Result<()> {
    coordinator_answers(false)
}

fn coordinator_answers(with_run: bool) -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let (parent, worker) = (lab.a.s("chat"), lab.b.s("chat"));
    let mut fx = Effects::default();
    let task = lab
        .work(
            "item.add",
            json!({"chat":parent,"title":"質問","goal":"確認","state":"planned"}),
            &mut fx,
        )?
        .n("item");
    db.exec(
        "UPDATE chats SET kind='worker',parent=?,item=? WHERE id=?",
        params![parent, task, worker],
    )?;
    if with_run {
        db.exec("INSERT INTO runs(chat,title,created) VALUES(?,'質問',?)", params![parent, now()])?;
        db.exec("UPDATE items SET run=? WHERE id=?", params![db.last(),task])?;
    }
    db.exec(
        "INSERT INTO dispatches(worker,item,parent,state) VALUES(?,?,?,'waiting')",
        params![worker, task, parent],
    )?;
    let question = mail::change(
        db,
        "local.mail",
        &json!({"chat":worker,"asking":true,"purpose":"question","body":"どちら？","manual":true}),
        &mut fx,
    )?;
    let answer = |body: &str, fx: &mut Effects| {
        mail::change(
            db,
            "local.reply",
            &json!({"chat":parent,"message":question["message"],"body":body}),
            fx,
        )
    };
    assert!(!answer("東", &mut fx)?.yes("duplicate"));
    assert!(answer("東", &mut fx)?.yes("duplicate"));
    let first=db.one("SELECT first_answer,generation FROM worker_questions WHERE message=?",params![question["message"]])?;
    assert_eq!(first["generation"].is_number(),with_run);
    assert!(first["first_answer"].is_number());
    if !with_run {
        assert!(answer("西", &mut fx).unwrap_err().to_string().contains("answer_conflict"));
        assert_eq!(fx.wake.iter().filter(|w| *w == worker).count(), 1);
        return Ok(());
    }
    assert!(!answer("西", &mut fx)?.yes("duplicate"));
    assert!(answer("西", &mut fx)?.yes("duplicate"));
    let lookup=json!({"message":question["message"],"chat":worker});
    let status = mail::outcome(db, &lookup)?;
    assert_eq!(status["answer"], "東");
    assert_eq!(status["answers"][0]["id"], first["first_answer"]);
    assert_eq!(status["answers"][0]["body"], "東");
    assert_eq!(status["answers"][1]["consumed"], 0);
    assert_eq!(status["answers"][1]["body"], "西");
    assert_eq!(status["answers"].as_array().unwrap().len(), 2);
    db.exec(
        "UPDATE dispatches SET state='reported',ended=?,report_data=?,release_at=1 WHERE worker=?",
        params![now(),json!({"outcome":"succeeded"}),worker],
    )?;
    assert!(!answer("東", &mut fx)?.yes("duplicate"));
    assert!(db.has(
        "SELECT 1 FROM dispatches WHERE worker=? AND release_at IS NULL",
        [worker]
    )?);
    db.exec(
        "UPDATE dispatches SET state='stopped' WHERE worker=?",
        [worker],
    )?;
    assert!(answer("中止後", &mut fx).is_err());
    assert_eq!(fx.wake.iter().filter(|w| *w == worker).count(), 3);
    let later=mail::outcome(db,&lookup)?;
    assert_eq!(later["answers"].as_array().unwrap().len(),3);
    assert_eq!(later["answers"][0]["id"], first["first_answer"]);
    assert_eq!(later["answers"][2]["body"], "東");
    assert_eq!(later["answers"][2]["consumed"], 0);
    Ok(())
}

#[test]
fn waiting_for_an_answer_does_not_notify_completion_in_rail_or_tab() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let parent = lab.a.s("chat");
    let worker = lab.b.s("chat");
    let item = lab
        .work(
            "item.add",
            json!({"chat":parent,"title":"検査","goal":"問いに答える","state":"planned"}),
            &mut Effects::default(),
        )?
        .n("item");
    db.exec(
        "UPDATE chats SET kind='worker',parent=?,item=? WHERE id=?",
        params![parent, item, worker],
    )?;
    db.exec(
        "INSERT INTO dispatches(worker,item,parent,state) VALUES(?,?,?,'waiting')",
        params![worker, item, parent],
    )?;
    let mid = db.add(worker, "owner", "計算", true, &json!({"purpose":"worker"}))?;
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [mid])?;
    let key = |chat: &str, rail: bool| -> Result<V> {
        let page = db.call("snapshot", &json!({"rail":rail}))?;
        Ok(page["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == chat)
            .unwrap()["result_key"]
            .clone())
    };
    for rail in [true, false] {
        assert!(key(worker, rail)?.is_null());
    }
    db.exec(
        "UPDATE dispatches SET state='reported' WHERE worker=?",
        [worker],
    )?;
    let notice = db.add(
        parent,
        "report",
        "計算結果",
        true,
        &json!({"source":worker}),
    )?;
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [notice])?;
    for rail in [true, false] {
        assert_eq!(key(worker, rail)?, format!("{mid}:worker"));
        assert!(key(parent, rail)?.is_null());
    }
    Ok(())
}

#[test]
fn report_keeps_coordinator_follow_up_but_hands_back_helper_mail() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let (owner, worker, helper) = (lab.a.s("chat"), lab.b.s("chat"), lab.c.s("chat"));
    let mut fx = Effects::default();
    let item = lab
        .work(
            "item.add",
            json!({"chat":owner,"title":"計算","goal":"検算","state":"planned"}),
            &mut fx,
        )?
        .n("item");
    db.exec(
        "INSERT INTO runs(id,chat,title,created) VALUES(77,?,'検算',?)",
        params![owner, now()],
    )?;
    db.exec("UPDATE items SET run=77 WHERE id=?", [item])?;
    db.exec(
        "UPDATE chats SET kind='worker',parent=?,item=? WHERE id=?",
        params![owner, item, worker],
    )?;
    db.exec(
        "INSERT INTO dispatches(item,parent,worker,state) VALUES(?,?,?,'running')",
        params![item, owner, worker],
    )?;
    db.exec(
        "INSERT INTO dispatches(item,parent,worker,state) VALUES(?,?,?,'running')",
        params![item, worker, helper],
    )?;
    let send = |role: &str, source: &str, purpose: &str, kind: &str| -> Result<i64> {
        let id = db.add(
            worker,
            role,
            purpose,
            true,
            &json!({"source":source,"purpose":purpose,"item":item}),
        )?;
        db.exec(
            "UPDATE messages SET mail_run=77,mail_type=?,consumed=0 WHERE id=?",
            params![kind, id],
        )?;
        Ok(id)
    };
    let reply = send("answer", owner, "reply", "status")?;
    let follow_up = send("peer", owner, "status", "status")?;
    let stopped = send("notice", owner, "unanswered", "status")?;
    let incoming = send("peer", helper, "status", "status")?;
    let question = send("peer", helper, "question", "question")?;
    db.exec("UPDATE messages SET consumed=1 WHERE id=?", [question])?;
    let d = db.one(
        "SELECT *,77 AS run FROM dispatches WHERE worker=?",
        [worker],
    )?;
    let p = json!({"subject":"結果","body":"42","payload":json!({"taskId":item.to_string(),"dispatchId":d.n("id").to_string(),"outcome":"succeeded"}).to_string()});
    let complete = |fx: &mut Effects| db.tx(true, || {
        lifecycle::record(db, &db.chat(worker)?, &d, "worker_done", &p, fx)
    });
    assert!(complete(&mut fx).unwrap_err().to_string().contains("補助 Worker"));
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND chat=? AND consumed=1",params![question,worker])?);
    db.exec("UPDATE dispatches SET state='reported',ended=?,report_data=? WHERE worker=?",
        params![now(),json!({"outcome":"succeeded"}),helper])?;
    complete(&mut fx)?;
    let here = |mid: i64, chat: &str| {
        db.has(
            "SELECT 1 FROM messages WHERE id=? AND chat=? AND delivery='queued' AND consumed=0",
            params![mid, chat],
        )
    };
    assert!(here(reply, worker)? && here(follow_up, worker)?);
    assert!(here(stopped, owner)? && here(incoming, owner)? && here(question, owner)?);
    mail::delivery::hand_back(db, worker, false, &mut fx)?;
    assert!(here(reply, owner)? && here(follow_up, owner)?);
    Ok(())
}

#[test]
fn remote_worker_record_checks_parent_and_masks_output() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut m = linked(db)?;
    let mut fx = Effects::default();
    let item = lab.work(
        "item.add",
        json!({"chat":lab.a["chat"],"title":"調査","goal":"報告","state":"planned"}),
        &mut fx,
    )?;
    m["item"] = item["item"].clone();
    let q = peer::change(db, "peer.delegate", &m, &mut fx)?;
    let secret = "dcap_ABCDEFGHIJKLMNOP01234567";
    db.exec(
        "UPDATE peer_questions SET answer=?1,error=?1,observation=?2,finished=?3 WHERE request=?4",
        params![secret, json!({"progress":secret}), now(), q["requestId"]],
    )?;
    db.exec(
        "UPDATE chats SET token='other',pid=35 WHERE id=?",
        params![lab.b["chat"]],
    )?;
    let actor = db.chat(lab.b.s("chat"))?;
    let claim = arguments::session_claim(&actor).unwrap();
    let party = format!("orca_session_id:{}", lab.a.s("chat"));
    for op in ["orchestration.workerShow", "orchestration.dispatchShow"] {
        for selector in ["dispatch", "id"] {
            let mut p = json!({"chat":lab.a["chat"],"party":party,"botId":lab.a["bot"]});
            p[selector] = q["dispatchId"].clone();
            let view = call_owner(db, op, p.clone())?;
            assert!(!view.to_string().contains(secret));
            for field in [
                &view["lastReport"],
                &view["worker"]["lastError"],
                &view["dispatch"]["lastFailure"],
                &view["dispatch"]["progressNote"],
            ] {
                assert_eq!(*field, "[dispatch capability redacted]");
            }
            for key in [
                "chat",
                "party",
                "viewerChat",
                "callerSessionId",
                "expectedParent",
                "from",
                "bot",
                "botId",
            ] {
                let mut wrong = p.clone();
                wrong[key] = lab.b[if key.starts_with("bot") {
                    "bot"
                } else {
                    "chat"
                }]
                .clone();
                assert!(call_owner(db, op, wrong).is_err(), "{op} {key}");
            }
            let mut bare = json!({});
            bare[selector] = q["dispatchId"].clone();
            assert!(call_local(db, op, bare.clone(), Some(&claim)).is_err());
            bind_chat_actor(db, &actor, &mut bare)?;
            assert!(call_owner(db, op, bare).is_err());
        }
    }
    assert!(
        call_owner(
            db,
            "orchestration.workerShow",
            json!({"dispatch":q["dispatchId"],"id":"peer:wrong"})
        )
        .is_err()
    );
    assert!(db.has(
        "SELECT 1 FROM peer_questions WHERE request=?1 AND answer=?2 AND error=?2
        AND json_extract(observation,'$.progress')=?2",
        params![q["requestId"], secret]
    )?);
    Ok(())
}

#[test]
fn later_worker_answer_requires_ready_negotiated_dispatch_and_intact_first_mail() -> Result<()> {
    use mail::later::*;
    let lab=Lab::new()?;
    let db=&lab.db;
    let initial=json!({"kind":"worker","botId":lab.a["bot"],"chatSessionId":lab.a["chat"],
        "title":"確認","body":"調査","origin":"other","requestId":"case","answerProtocol":PROTOCOL});
    let mut fx=Effects::default();
    let start=peer::change(db,"peer.accept",&initial,&mut fx)?;
    let did=start.n("dispatchId");
    let worker=&start["observation"]["worker"];
    let ask=mail::change(db,"local.mail",&json!({"chat":worker,"asking":true,"purpose":"question","body":"どちら？"}),&mut fx)?;
    let mid=ask.n("message");
    peer::change(db,"peer.answer",&json!({"origin":"other","requestId":"case","message":mid,"body":"甲"}),&mut fx)?;
    let mut q=db.one("SELECT * FROM worker_questions WHERE message=?",[mid])?;
    let first=latest(db,&q)?;
    assert_eq!(first["body"],"甲");
    assert!(observed(db,did)?.is_none());
    db.exec("UPDATE dispatches SET ready=? WHERE id=?",params![now(),did])?;
    let state=observed(db,did)?.unwrap();
    assert_eq!(state["message"],mid);
    assert_eq!(state["afterAnswer"],first["id"]);
    let mut relay=Relay{dispatch:did,generation:state.n("generation"),after:first.n("id")};
    let generation=Some(relay.generation);
    assert!(!allowed(db,&q,generation,false,None)?);
    assert!(allowed(db,&q,generation,false,Some(&relay))?);
    assert!(!allowed(db,&q,None,false,Some(&relay))?);
    assert!(allowed(db,&q,Some(relay.generation+1),false,Some(&relay)).is_err());
    relay.after+=1;
    assert!(!allowed(db,&q,generation,false,Some(&relay))?);
    relay.after-=1;
    db.exec("UPDATE peer_receipts SET payload=json_set(payload,'$.answerProtocol',1) WHERE dispatch=?",[did])?;
    assert!(observed(db,did)?.is_none());
    db.exec("UPDATE peer_receipts SET payload=json_set(payload,'$.answerProtocol',2) WHERE dispatch=?",[did])?;
    db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.closing',1) WHERE id=?",[did])?;
    assert!(observed(db,did)?.is_none());
    db.exec("UPDATE dispatches SET start_facts=json_remove(start_facts,'$.closing'),state='reported',
        ended=?,report_data=? WHERE id=?",params![now(),json!({"outcome":"succeeded"}),did])?;
    assert!(observed(db,did)?.is_none());
    q["first_answer"]=V::Null;
    assert!(latest(db,&q).is_err());
    q["first_answer"]=first["id"].clone();
    q["generation"]=V::Null;
    assert!(!allowed(db,&q,generation,false,Some(&relay))?);
    Ok(())
}

#[test]
fn later_worker_answers_survive_restart_without_replacing_the_first_or_losing_the_next() -> Result<()> {
    let coordinator=Lab::new()?;
    let remote=Lab::new()?;
    let local=&coordinator.db;
    let peer=&remote.db;
    let international=linked(local)?;
    let mut fx=Effects::default();
    let item=coordinator.work("item.add",json!({"chat":coordinator.a["chat"],
        "title":"検査","goal":"検算","state":"planned"}),&mut fx)?.n("item");
    let reserve=json!({"item":item,"environmentId":"east","name":international["name"],
        "chatSessionId":remote.a["chat"],"botId":remote.a["bot"]});
    let request=local.tx(true,||peer::change(local,"peer.delegate",&reserve,&mut fx))?["requestId"].clone();
    let read=|db:&Store|db.one("SELECT * FROM peer_questions WHERE request=?",params![request]);
    let start:V=serde_json::from_str(read(local)?.s("envelope"))?;
    assert_eq!(start["answerProtocol"],2);
    let worker=peer.tx(true,||peer::change(peer,"peer.accept",&start,&mut fx))?;
    let did=worker.n("dispatchId");
    peer.exec("UPDATE dispatches SET ready=? WHERE id=?",params![now(),did])?;
    let asked=peer.tx(true,||mail::change(peer,"local.mail",&json!({"chat":worker["observation"]["worker"],
        "purpose":"question","asking":true,"body":"実行順は？"}),&mut fx))?;
    let mid=asked.n("message");
    peer::settle_test(local,&read(local)?,peer::status(peer,&start))?;
    let queue=|p:&V|local.tx(true,||peer::change(local,"peer.respond",p,&mut Effects::default()));
    let submit=|db:&Store,entry:&V|->Result<V> {
        let mut reply:V=serde_json::from_str(entry.s("response"))?;
        reply["origin"]=start["origin"].clone();
        reply["requestId"]=request.clone();
        db.tx(true,||peer::change(db,"peer.answer",&reply,&mut Effects::default()))
    };
    let mut request_body=json!({"requestId":request,"message":mid,"workerEnvironment":"east","body":"甲"});
    queue(&request_body)?;
    let initial=read(local)?;
    let first=submit(peer,&initial)?;
    assert!(first.yes("responded") && !first.yes("duplicate"));
    assert!(submit(peer,&initial)?.yes("duplicate"));
    let saved=peer.one("SELECT * FROM worker_questions WHERE message=?",[mid])?;
    peer::settle_test(local,&initial,Ok(first.clone()))?;
    let observation=&first["observation"]["answeredQuestion"];
    assert_eq!(observation["afterAnswer"],saved["first_answer"]);
    request_body["body"]=json!("乙");
    assert!(queue(&request_body).is_err());
    request_body["afterAnswer"]=observation["afterAnswer"].clone();
    request_body["generation"]=observation["generation"].clone();
    queue(&request_body)?;
    peer::settle_test(local,&initial,Ok(first))?;
    let next=read(&Store::open(&local.root)?)?;
    let reconnected=Store::open(&peer.root)?;
    let sent=submit(&reconnected,&next)?;
    assert!(sent.yes("responded") && !sent.yes("duplicate"));
    assert!(submit(&reconnected,&next)?.yes("duplicate"));
    assert!(submit(&reconnected,&initial).is_err());
    assert_eq!(peer.one("SELECT * FROM worker_questions WHERE message=?",[mid])?,saved);
    let mails=peer.rows("SELECT body,mail_thread,mailbox FROM messages WHERE reply_to=? AND role='answer' ORDER BY id",[mid])?;
    assert_eq!(mails.len(),2);
    assert_eq!(mails[0]["body"],"甲");
    assert_eq!(mails[1]["body"],"乙");
    assert_eq!(mails[1]["mail_thread"],mid.to_string());
    assert_eq!(mails[1]["mailbox"],format!("dispatch:{did}"));
    peer::settle_test(local,&next,Ok(sent))?;
    assert!(read(local)?["response"].is_null());
    Ok(())
}
