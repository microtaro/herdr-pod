//! The writer transaction is real. Leave the effects pending so no provider runs.
use super::*;

fn change(db: &Store, op: &str, p: V) -> Result<V> {
    db.tx(true, || mail::change(db, op, &p, &mut Effects::default()))
}
fn send(db: &Store, input: V) -> Result<V> {
    let mut args = arguments::owner(db, "orchestration.send", input)?;
    args["purpose"] = json!(if args["type"] == "question" {
        "question"
    } else {
        "status"
    });
    change(db, "local.mail", args)
}
fn worker(lab: &Lab) -> Result<V> {
    let db = &lab.db;
    let p = arguments::owner(
        db,
        "orchestration.workerStart",
        json!({"from":lab.a["chat"],"spec":"調査","worktree":"current"}),
    )?;
    let w = db.tx(true, || workers::start(db, &p, &mut Effects::default()))?;
    db.exec(
        "UPDATE messages SET delivery='sent',finished=? WHERE id=?",
        params![now(), w["message"]],
    )?;
    Ok(w)
}
#[test]
fn named_requests_deduplicate_in_turn_and_keep_later_answers() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let run = lab.post(&db.chat(lab.a.s("chat"))?, "相談")?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![run["id"]],
    )?;
    let p = json!({"from":a,"to":"BOT:東","subject":"予定","body":"時刻は","type":"question","chat":"new","manual":true});
    let first = send(db, p.clone())?;
    let second = send(db, p)?;
    assert!(second.yes("duplicate"));
    assert_eq!(second["message"], first["message"]);
    let mid = first.n("message");
    let r = db.one("SELECT * FROM mail_requests WHERE message=?", [mid])?;
    assert_eq!(r["recipient"], lab.b["bot"]);
    assert_ne!(r["target"], lab.b["chat"]);
    let answer = |actor: &V, body: &str| {
        change(
            db,
            "local.reply",
            json!({"chat":actor,"message":mid,"body":body}),
        )
    };
    assert!(answer(&lab.b["chat"], "他の会話").is_err());
    answer(&r["target"], "10時")?;
    assert!(answer(&r["target"], "10時")?.yes("duplicate"));
    answer(&r["target"], "10時半")?;
    let outcome = mail::outcome(db, &json!({"chat":a,"message":mid}))?;
    assert_eq!(outcome["answer"], "10時半");
    assert_eq!(outcome["mailIds"].as_array().unwrap().len(), 2);
    let mut out = db.one("SELECT * FROM messages WHERE id=?", params![r["outgoing"]])?;
    out["card"] = serde_json::from_str(out.s("card"))?;
    mail::cards::read(db, &mut out)?;
    assert_eq!(out["card"]["botRequest"]["answer"], "10時半");
    assert!(mail::outcome(db, &json!({"chat":lab.c["chat"],"message":mid})).is_err());
    Ok(())
}
#[test]
fn groups_share_thread_and_checks_respect_priority() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let sent = send(
        db,
        json!({"from":lab.a["chat"],"to":"@idle","subject":"時刻","manual":true}),
    )?;
    assert_eq!(sent["messages"].as_array().unwrap().len(), 2);
    assert_eq!(
        db.one(
            "SELECT count(DISTINCT mail_thread) AS n FROM messages WHERE role='peer'",
            []
        )?
        .n("n"),
        1
    );
    let q = send(
        db,
        json!({"from":lab.a["chat"],"to":"bot:東","subject":"急ぎ","manual":true,"priority":"urgent","type":"question"}),
    )?;
    let p = json!({"chat":lab.b["chat"],"peek":true,"format":true});
    let peek = change(db, "local.check", p)?;
    assert_eq!(peek["messages"][0]["id"], q["message"]);
    assert!(peek.s("formatted").contains("急ぎ"));
    let p = json!({"chat":lab.b["chat"],"types":"question"});
    assert_eq!(change(db, "local.check", p.clone())?.n("count"), 1);
    assert_eq!(change(db, "local.check", p)?.n("count"), 0);
    assert_eq!(
        mail::inbox(db, &json!({"chat":lab.b["chat"],"unread":true}), false)?.n("count"),
        1
    );
    Ok(())
}
#[test]
fn worker_question_receipt_and_resume_stay_with_first_answer() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let from = &w["chat"];
    let ask = |to: &V| {
        change(
            db,
            "local.mail",
            json!({"asking":true,"purpose":"question","body":"次は","options":"東,西","wait":false,"chat":from,"target":to,"manual":true}),
        )
    };
    assert!(ask(&lab.c["chat"]).is_err());
    let q = ask(&V::Null)?;
    assert!(q["next"].is_string());
    let mid = q.n("message");
    let a = &lab.a["chat"];
    let run = db.one("SELECT mail_run AS id FROM messages WHERE id=?", [mid])?;
    let take = change(
        db,
        "local.check",
        json!({"chat":a,"run":run["id"],"types":"question"}),
    )?;
    assert_eq!(take["messages"][0]["options"], json!(["東", "西"]));
    assert!(take["deliveryId"].is_string());
    let ack = json!({"chat":a,"run":run["id"],"ack":take["deliveryId"]});
    assert_eq!(change(db, "local.check", ack.clone())?.n("count"), 0);
    assert!(
        change(
            db,
            "local.check",
            json!({"chat":a,"run":run["id"],"ack":mid.to_string()})
        )
        .is_err()
    );
    for text in ["東", "西"] {
        change(
            db,
            "local.reply",
            json!({"chat":a,"message":mid,"body":text}),
        )?;
    }
    let mut resume = json!({"chat":from,"asking":true,"resume":mid,"wait":true,"timeoutMs":1});
    let result = mail::execute(db, "orchestration.ask", "local.mail", &mut resume)?;
    assert_eq!(result["answer"], "東");
    assert!(db.has(
        "SELECT 1 FROM messages WHERE reply_to=? AND body='西' AND consumed=0",
        [mid]
    )?);
    db.exec(
        "UPDATE runs SET generation=generation+1 WHERE id=?",
        params![run["id"]],
    )?;
    assert!(change(db, "local.check", ack).is_err());
    Ok(())
}
#[test]
fn passive_note_and_one_continuation_per_finished_dispatch() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let from = &w["chat"];
    let note = send(
        db,
        json!({"from":from,"to":lab.a["chat"],"type":"status","subject":"  作業  中  ","body":"開始\n済み"}),
    )?;
    assert_eq!(note["recorded"]["progressNote"], "作業 中: 開始 済み");
    assert_eq!(note["messages"], json!([]));
    let did = w.n("dispatchId");
    db.exec(
        "UPDATE dispatches SET state='reported',ended=?,kept=1,report_data=? WHERE id=?",
        params![now(), json!({"outcome":"succeeded"}), did],
    )?;
    let to = format!("dispatch:{did}");
    let p = json!({"from":lab.a["chat"],"to":to,"subject":"続きを調査","type":"dispatch","manual":true});
    let mut other = p.clone();
    other["from"] = lab.c["chat"].clone();
    assert!(send(db, other).is_err());
    let mut immediate = p.clone();
    immediate["delivery"] = json!("immediate");
    assert!(send(db, immediate).is_err());
    let next = send(db, p.clone())?;
    assert_eq!(next["delivery"], "follow_up");
    assert_eq!(next["followUpOf"], did.to_string());
    let more = send(db, p)?;
    assert!(more["delivery"].is_null());
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM dispatches WHERE follow_up_of=?",
            [did]
        )?
        .n("n"),
        1
    );
    Ok(())
}
#[test]
fn cli_read_modes_and_local_addresses() -> Result<()> {
    let parse = |cmd: &str, s: &str| {
        mail::cli::read(
            cmd,
            &s.split_whitespace().map(str::to_owned).collect::<Vec<_>>(),
        )
    };
    assert!(parse("ask", "--question x --resume 2").is_err());
    assert!(parse("ask", "--resume 2 --options a,b").is_err());
    assert!(parse("ask", "--resume 2")?.1.yes("wait"));
    assert!(parse("check", "--peek --unread").is_err());
    assert!(parse("check", "--wait --timeout-ms 1800001").is_err());
    assert!(
        parse("check", "--terminal c --peek --types question,status")?
            .1
            .yes("peek")
    );
    assert!(
        parse("inbox", "--pending-questions --limit 40")?
            .1
            .yes("pendingQuestions")
    );
    let lab = Lab::new()?;
    for args in [
        json!({"from":lab.a["chat"],"to":"bot:東","body":"本文"}),
        json!({"from":lab.a["chat"],"to":"task:1","subject":"件名"}),
        json!({"from":lab.a["chat"],"to":"bot:東","chat":"new","item":1,"subject":"件名"}),
        json!({"from":lab.a["chat"],"to":"bot:東","chat":"new","type":"status","subject":"件名"}),
    ] {
        assert!(send(&lab.db, args).is_err());
    }
    assert!(!lab.db.has("SELECT 1 FROM messages WHERE role='peer'", [])?);
    Ok(())
}

#[test]
fn interrupt_and_link_are_pinned_after_commit() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let incoming = send(
        db,
        json!({"from":lab.b["chat"],"to":"bot:統括","type":"question","manual":true,"subject":"調査は？"}),
    )?;
    let q = incoming.n("message");
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![w["message"]],
    )?;
    db.exec("UPDATE chats SET token='active',pid=94,session='worker-test',agent='codex' WHERE id=?",params![w["chat"]])?;
    db.exec("INSERT INTO queue_live_turns(message,generation,pid,thread,turn) VALUES(?,'mine',94,'worker-test','only')",params![w["message"]])?;
    db.exec("CREATE TRIGGER deny_link BEFORE UPDATE OF question_link ON dispatches BEGIN SELECT raise(ABORT,'could not link'); END",[])?;
    let op = json!({"chat":lab.a["chat"],"target":format!("dispatch:{}",w["dispatchId"]),"subject":"中断して確認","purpose":"status","interrupt":true,"forQuestion":q.to_string()});
    let mut fx = Effects::default();
    let mut result = db.tx(true, || mail::change(db, "local.mail", &op, &mut fx))?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='running'",
        params![w["message"]]
    )?);
    mail::after_send(db, &op, &mut result, &mut fx);
    assert_eq!(result["interrupt"], "stop requested");
    let current = db.chat(w.s("chat"))?;
    let running = db.one("SELECT * FROM messages WHERE id=? AND delivery='running'",params![w["message"]])?;
    assert_eq!(turns::interrupt(db,&current,&running)?, "stop requested");
    db.exec("UPDATE queue_live_turns SET state='confirmed' WHERE message=? AND state='pending'",params![w["message"]])?;
    assert_eq!(turns::interrupt(db,&current,&running)?, "stopped current turn");
    let mut unsupported=current;
    unsupported["agent"]=json!("agy");
    assert!(turns::interrupt(db,&unsupported,&running).is_err());
    assert_eq!(result["forQuestion"]["linked"], false);
    assert_eq!(result["warnings"][0]["code"], "question_link_failed");
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='queued'",
        params![result["message"]]
    )?);
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND mail_taker IS NULL",
        params![q]
    )?);
    db.exec("DROP TRIGGER deny_link", [])?;
    let mut next = op.clone();
    next["interrupt"] = json!(false);
    let mut receipt = db.tx(true, || mail::change(db, "local.mail", &next, &mut fx))?;
    mail::after_send(db, &next, &mut receipt, &mut fx);
    assert_eq!(receipt["forQuestion"]["linked"], true);
    let reply = change(
        db,
        "local.reply",
        json!({"chat":w["chat"],"message":result["message"],"body":"完了"}),
    )?;
    assert_eq!(reply["warnings"][0]["code"], "superseded_reply");
    assert_eq!(
        reply["warnings"][0]["messageId"],
        receipt.n("message").to_string()
    );
    Ok(())
}

#[test]
fn paused_and_completed_handoffs_are_distinct() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut fx = Effects::default();
    let request = |subject: &str| {
        send(db,json!({"from":lab.a["chat"],"to":"bot:東","type":"handoff","manual":true,"subject":subject})).map(|r|r.n("message"))
    };
    let first = request("回答済み")?;
    let read = request("受領済み")?;
    let pending = request("未受領")?;
    db.exec("UPDATE messages SET consumed=1 WHERE id=?", [read])?;
    db.exec(
        "INSERT INTO timings(message,started,finished) VALUES(?,10,11)",
        [first],
    )?;
    change(
        db,
        "local.reply",
        json!({"chat":lab.b["chat"],"message":first,"body":"承知"}),
    )?;
    let status = |id: i64| {
        db.one(
            "SELECT outcome,ended FROM mail_requests WHERE message=?",
            [id],
        )
    };
    mail::requests::reconcile(db, &mut fx)?;
    assert!(status(first)?["ended"].is_null());
    db.exec("UPDATE bots SET paused=1 WHERE id=?", params![lab.b["bot"]])?;
    mail::requests::reconcile(db, &mut fx)?;
    assert_eq!(status(read)?["outcome"], "");
    assert_eq!(status(pending)?["outcome"], "dropped");
    mail::requests::reconcile(db, &mut fx)?;
    assert_eq!(status(first)?["ended"], 11);
    db.exec("UPDATE timings SET finished=15 WHERE message=?", [first])?;
    db.exec("UPDATE bots SET paused=0 WHERE id=?", params![lab.b["bot"]])?;
    change(
        db,
        "local.reply",
        json!({"chat":lab.b["chat"],"message":pending,"body":"再開"}),
    )?;
    mail::requests::reconcile(db, &mut fx)?;
    assert_eq!(status(first)?["ended"], 11);
    assert_eq!(status(pending)?["outcome"], "answered");
    assert!(!db.has("SELECT 1 FROM messages WHERE reply_to=? AND role='answer' AND json_extract(card,'$.correction')=1",[pending])?);
    assert!(db.has("SELECT 1 FROM messages WHERE reply_to=? AND role='notice' AND purpose='superseded' AND consumed=1",[pending])?);
    Ok(())
}

#[test]
fn failed_handover_and_limit_leave_request_open() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let target = db.chat(lab.b.s("chat"))?;
    let mut fx = Effects::default();
    for (delivery, purpose) in [("queued", "not-started"), ("running", "failed-continues")] {
        let sent = send(
            db,
            json!({"from":lab.a["chat"],"to":"bot:東","type":"question","subject":"確認"}),
        )?;
        let id = sent.n("message");
        if delivery == "running" {
            db.exec("UPDATE messages SET delivery='running' WHERE id=?", [id])?;
            db.exec(
                "UPDATE chats SET retry_at=?,retry_message=? WHERE id=?",
                params![now() + 10_000, id, target["id"]],
            )?;
        }
        let message = db.one("SELECT * FROM messages WHERE id=?", [id])?;
        for _ in 0..2 {
            db.tx(true, || {
                turns::fail_delivery(
                    db,
                    &target,
                    &message,
                    delivery,
                    "Bearer not-public",
                    &mut fx,
                )
            })?;
        }
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND outcome='' AND error NOT LIKE '%not-public%'",
            [id]
        )?);
        assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE reply_to=? AND purpose=? AND body NOT LIKE '%not-public%'",params![id,purpose])?.n("n"),1);
    }
    Ok(())
}

#[test]
fn pending_ask_reader_and_immediate_delivery_scope() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let did = w.n("dispatchId");
    let request = change(
        db,
        "local.mail",
        json!({"chat":w["chat"],"purpose":"question","body":"対象は","asking":true,"manual":true}),
    )?;
    let q = request.n("message");
    let p = json!({"from":lab.a["chat"],"to":format!("dispatch:{did}"),"type":"dispatch","subject":"先に報告","delivery":"immediate"});
    assert!(send(db, p.clone()).is_err());
    db.exec(
        "INSERT INTO mail_waiters(id,chat,dispatch,types,expires) VALUES('w',?,?,?,?)",
        params![w["chat"], did, json!(["dispatch"]), now() + 5000],
    )?;
    let sent = send(db, p)?;
    assert_eq!(sent["warnings"][0]["code"], "pending_ask");
    assert_eq!(sent["warnings"][0]["questionId"], q.to_string());
    let message = db.one(
        "SELECT * FROM messages WHERE id=?",
        params![sent["message"]],
    )?;
    let c = db.chat(w.s("chat"))?;
    assert!(mail::wait::reserved(db, &c, &message)?);
    db.exec("DELETE FROM mail_waiters WHERE id='w'", [])?;
    assert!(!mail::wait::reserved(db, &c, &message)?);
    db.exec(
        "UPDATE runs SET chat=NULL WHERE id=(SELECT mail_run FROM messages WHERE id=?)",
        [q],
    )?;
    mail::requests::reconcile(db, &mut Effects::default())?;
    assert!(db.has("SELECT 1 FROM worker_questions q JOIN messages m ON m.id=q.message WHERE m.id=? AND q.told='no-reader' AND m.consumed=0 AND m.outcome=''",[q])?);
    let later = change(
        db,
        "local.mail",
        json!({"chat":w["chat"],"purpose":"question","body":"次の判断","asking":true,"manual":false}),
    )?;
    mail::requests::reconcile(db, &mut Effects::default())?;
    assert!(db.has("SELECT 1 FROM worker_questions q JOIN messages m ON m.id=q.message WHERE m.id=? AND q.told='no-reader' AND m.consumed=0 AND m.delivery='saved'",params![later["message"]])?);
    let run = db.one("SELECT mail_run AS id FROM messages WHERE id=?", [q])?;
    let no_owner = change(
        db,
        "local.check",
        json!({"chat":lab.a["chat"],"types":"question","peek":true}),
    )?;
    assert_eq!(no_owner["count"], 0);
    db.exec(
        "UPDATE runs SET chat=?,generation=generation+1 WHERE id=?",
        params![lab.b["chat"], run["id"]],
    )?;
    mail::requests::reconcile(db, &mut Effects::default())?;
    let inbox = change(
        db,
        "local.check",
        json!({"chat":lab.b["chat"],"run":run["id"],"peek":true}),
    )?;
    assert_eq!(inbox["count"], 2);
    assert!(
        change(
            db,
            "local.reply",
            json!({"chat":lab.a["chat"],"message":q,"body":"旧担当"})
        )
        .is_err()
    );
    change(
        db,
        "local.reply",
        json!({"chat":lab.b["chat"],"message":q,"body":"新担当"}),
    )?;
    Ok(())
}

#[test]
fn disconnected_ask_leaves_first_answer_unread_and_inbox_reports_dispatch() -> Result<()> {
    let mut lab = Lab::new()?;
    let w = worker(&lab)?;
    let db = &mut lab.db;
    let q = change(
        db,
        "local.mail",
        json!({"chat":w["chat"],"asking":true,"manual":true,"purpose":"question","body":"時刻は"}),
    )?;
    change(
        db,
        "local.reply",
        json!({"chat":lab.a["chat"],"message":q["message"],"body":"正午"}),
    )?;
    let (sender, reader) = std::sync::mpsc::sync_channel(1);
    drop(sender);
    db.mail_wake = Some(reader);
    let mut p =
        json!({"chat":w["chat"],"resume":q["message"],"asking":true,"wait":true,"timeoutMs":10});
    let cancelled = mail::execute(db, "orchestration.ask", "local.mail", &mut p)?;
    assert!(cancelled.yes("cancelled") && cancelled.yes("connectionLost"));
    assert!(cancelled["answer"].is_null() && !cancelled.yes("timedOut"));
    let personal = mail::inbox(db, &json!({"chat":w["chat"],"terminal":w["chat"]}), false)?;
    assert_eq!(
        personal["otherMailboxes"],
        json!([format!("dispatch:{}", w["dispatchId"])])
    );
    assert!(db.has(
        "SELECT 1 FROM messages WHERE reply_to=? AND role='answer' AND consumed=0",
        params![q["message"]]
    )?);
    db.mail_wake = None;
    assert_eq!(
        mail::execute(db, "orchestration.ask", "local.mail", &mut p)?["answer"],
        "正午"
    );
    assert!(db.has(
        "SELECT 1 FROM messages WHERE reply_to=? AND role='answer' AND consumed=1",
        params![q["message"]]
    )?);
    Ok(())
}
#[test]
fn refusal_cards_fence_destinations_and_suppress_item_duplicates() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let from = &lab.a["chat"];
    let to = &lab.b["chat"];
    let mut input = json!({"from":from,"to":"bot:東","subject":"朝".repeat(299)+"🙂","type":"question","manual":true,"requestId":"suspended"});
    db.exec("UPDATE bots SET paused=1 WHERE id=?", params![lab.b["bot"]])?;
    for _ in 0..2 {
        assert!(call_owner(db, "orchestration.send", input.clone()).is_err());
    }
    let cards=db.rows("SELECT json_extract(card,'$.botRequest.subject') AS subject FROM messages WHERE chat=? AND purpose='bot-refusal'",params![from])?;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].s("subject").encode_utf16().count(), 299);
    db.exec("UPDATE bots SET paused=0 WHERE id=?", params![lab.b["bot"]])?;
    input["chat"] = lab.c["chat"].clone();
    assert!(send(db, input.clone()).is_err());
    input["chat"] = V::Null;
    let item = call_owner(
        db,
        "bots.items.add",
        json!({"chat":to,"title":"件名","status":"planned"}),
    )?;
    input["item"] = item["itemId"].clone();
    let opener = lab.post(&db.chat(from.as_str().unwrap())?, "伝言")?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![opener["id"]],
    )?;
    let receipt = send(db, input.clone())?;
    assert!(send(db, input)?.yes("duplicate"));
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM events WHERE item=? AND kind='comment'",
            params![item["itemId"]]
        )?
        .n("n"),
        1
    );
    let actor =
        json!({"chat":to,"message":receipt["message"],"_mailActor":"revoked","body":"回答"});
    assert!(change(db, "local.reply", actor).is_err());
    Ok(())
}
#[test]
fn closed_worker_accepts_late_input_only_after_success() -> Result<()> {
    for (reported, allowed) in [("succeeded", true), ("failed", false)] {
        let lab = Lab::new()?;
        let w = worker(&lab)?;
        let db = &lab.db;
        let q = change(
            db,
            "local.mail",
            json!({"chat":w["chat"],"purpose":"question","asking":true,"manual":true,"body":"判断は"}),
        )?;
        db.exec(
            "UPDATE dispatches SET state='reported',ended=?,report_data=? WHERE id=?",
            params![now(), json!({"outcome":reported}), w["dispatchId"]],
        )?;
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND outcome='closed'",
            params![q["message"]]
        )?);
        let reply = change(
            db,
            "local.reply",
            json!({"chat":lab.a["chat"],"message":q["message"],"body":"補足"}),
        );
        assert_eq!(reply.is_ok(), allowed);
        assert_eq!(
            db.has(
                "SELECT 1 FROM messages WHERE reply_to=? AND role='answer' AND consumed=0",
                params![q["message"]]
            )?,
            allowed
        );
    }
    Ok(())
}

#[test]
fn group_workers_cannot_address_a_seat_and_own_run_is_not_a_bot_request() -> Result<()> {
    let lab = Lab::new()?;
    let w = worker(&lab)?;
    let db = &lab.db;
    let run = db
        .one(
            "SELECT i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",
            params![w["dispatchId"]],
        )?
        .take();
    let role = send(
        db,
        json!({"from":w["chat"],"to":format!("run:{}",run["run"]),"type":"question","subject":"調整役宛","manual":true}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND mailbox='run:'||?",
        params![role["message"], run["run"]]
    )?);
    assert!(!db.has(
        "SELECT 1 FROM mail_requests WHERE message=?",
        params![role["message"]]
    )?);
    let outside = send(
        db,
        json!({"from":lab.c["chat"],"to":format!("run:{}",run["run"]),"type":"question","subject":"室外から","manual":true}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND recipient=?",
        params![outside["message"], lab.a["bot"]]
    )?);
    let room = lab.room()?;
    let seat = room.iter().find(|s| s["bot"] == lab.a["bot"]).unwrap();
    db.exec(
        "UPDATE chats SET parent=? WHERE id=?",
        params![seat["id"], w["chat"]],
    )?;
    db.exec(
        "UPDATE dispatches SET parent=? WHERE id=?",
        params![seat["id"], w["dispatchId"]],
    )?;
    for target in [
        format!("orca_session_id:{}", seat.s("id")),
        "bot:西".to_string(),
    ] {
        let p = json!({"from":w["chat"],"to":target,"type":"question","subject":"席の代用","manual":true});
        assert!(send(db, p).is_err());
    }
    assert!(send(db,json!({"from":lab.b["chat"],"to":"bot:統括","chat":seat["id"],"type":"question","subject":"外部の席","manual":true})).is_err());
    Ok(())
}
#[test]
fn sibling_question_chain_and_status_window() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = &lab.b["chat"];
    let add = call_owner(
        db,
        "bots.items.add",
        json!({"chat":b,"title":"調査","status":"planned"}),
    )?;
    let q = send(
        db,
        json!({"from":a,"to":"bot:東","type":"question","subject":"確認","manual":true}),
    )?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![q["message"]],
    )?;
    let fwd = send(
        db,
        json!({"from":b,"to":"bot:東","chat":"new","type":"question","subject":"調べて","manual":true}),
    )?;
    assert!(db.has("SELECT 1 FROM mail_requests p JOIN mail_requests c ON p.root_key=c.root_key
        WHERE p.message=? AND c.message=? AND p.depth=1 AND c.depth=2 AND c.requesters=p.requesters",params![q["message"],fwd["message"]])?);
    let status =
        json!({"from":b,"to":"bot:統括","type":"status","subject":"確認中","item":add["itemId"]});
    assert!(
        send(db, status.clone())
            .unwrap_err()
            .to_string()
            .contains("bot_ask_waiting")
    );
    change(
        db,
        "local.reply",
        json!({"chat":b,"message":q["message"],"body":"確認済み"}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND outcome='answered'",
        params![fwd["message"]]
    )?);
    assert_eq!(send(db, status.clone())?["recipients"], 0);
    let handoff = send(
        db,
        json!({"from":a,"to":"bot:東","type":"handoff","subject":"依頼","manual":true}),
    )?;
    assert!(send(db, status.clone()).is_err());
    db.exec(
        "UPDATE messages SET created=created-86401000 WHERE id=?",
        params![handoff["message"]],
    )?;
    assert_eq!(send(db, status)?["recipients"], 0);
    Ok(())
}

fn child_worker(lab: &Lab, sender: &V) -> Result<V> {
    let db = &lab.db;
    let p = arguments::owner(
        db,
        "orchestration.workerStart",
        json!({"from":sender,"spec":"補助","worktree":"current"}),
    )?;
    let w = db.tx(true, || workers::start(db, &p, &mut Effects::default()))?;
    db.exec(
        "UPDATE messages SET delivery='sent',finished=? WHERE id=?",
        params![now(), w["message"]],
    )?;
    Ok(w)
}

#[test]
fn origin_fences_inbox_wait_resume_and_receipt_before_claim() -> Result<()> {
    let other = Lab::new()?;
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let q = change(
        db,
        "local.mail",
        json!({"chat":w["chat"],"asking":true,"body":"担当は","manual":true}),
    )?;
    change(
        db,
        "local.reply",
        json!({"chat":lab.a["chat"],"message":q["message"],"body":"元の回答"}),
    )?;
    let receipt = call_owner(
        db,
        "orchestration.send",
        json!({"from":lab.b["chat"],"to":"bot:統括","type":"question","subject":"受付","manual":true,"requestId":"display"}),
    )?;
    let count = || {
        db.one("SELECT (SELECT count(*) FROM mail_waiters) AS waiters,
        (SELECT count(*) FROM mutations) AS receipts,(SELECT count(*) FROM messages WHERE consumed=0) AS unread,
        (SELECT count(*) FROM mail_receipts) AS taken",[])
    };
    let before = count()?;
    for (key, value) in [
        ("expectedRoot", json!(other.db.root)),
        ("expectedEnvironment", json!(servers::identity(&other.db)?)),
    ] {
        let origin = json!({"expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
        for (op, mut args) in [
            ("orchestration.inbox", json!({"terminal":w["chat"]})),
            (
                "orchestration.check",
                json!({"terminal":w["chat"],"dispatch":w["dispatchId"],"wait":true,"timeoutMs":1}),
            ),
            (
                "orchestration.ask",
                json!({"from":w["chat"],"resume":q["message"],"timeoutMs":1}),
            ),
            ("orchestration.requestShow", json!({"request":"display"})),
            (
                "orchestration.reply",
                json!({"from":lab.a["chat"],"id":receipt["messageId"],"body":"別の保存先"}),
            ),
        ] {
            args.as_object_mut()
                .unwrap()
                .extend(origin.as_object().unwrap().clone());
            args[key] = value.clone();
            let error = call_owner(db, op, args).unwrap_err().to_string();
            assert!(error.contains("変更されました"), "{op} {error}");
            assert_eq!(count()?, before);
        }
    }
    let resume = call_owner(
        db,
        "orchestration.ask",
        json!({"from":w["chat"],"resume":q["message"],"timeoutMs":1,
        "expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?}),
    )?;
    assert_eq!(resume["answer"], "元の回答");
    Ok(())
}

#[test]
fn absent_coordinator_and_creator_mailboxes_do_not_interchange() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let creator = worker(&lab)?;
    let child = child_worker(&lab, &creator["chat"])?;
    let run = db
        .one(
            "SELECT i.run AS id FROM items i JOIN dispatches d ON d.item=i.id WHERE d.id=?",
            params![creator["dispatchId"]],
        )?
        .n("id");
    let plain = json!({"from":child["chat"],"type":"question","subject":"調整役宛","manual":true});
    let direct = send(db, plain.clone())?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND chat=? AND mailbox='run:'||?",
        params![direct["message"], lab.a["chat"], run]
    )?);
    let ask = change(
        db,
        "local.mail",
        json!({"chat":child["chat"],"asking":true,"purpose":"question","body":"親宛","manual":true}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND chat=? AND mailbox='dispatch:'||?",
        params![ask["message"], creator["chat"], creator["dispatchId"]]
    )?);
    db.exec("UPDATE runs SET chat=NULL WHERE id=?", [run])?;
    let mut explicit = plain;
    explicit["to"] = json!(format!("run:{run}"));
    let held = send(db, explicit)?;
    let q = change(
        db,
        "local.mail",
        json!({"chat":child["chat"],"asking":true,"target":format!("run:{run}"),"purpose":"question","body":"後任宛","manual":true}),
    )?;
    mail::requests::reconcile(db, &mut Effects::default())?;
    for id in [&held["message"], &q["message"]] {
        assert!(db.has("SELECT 1 FROM messages WHERE id=? AND mailbox='run:'||? AND consumed=0 AND delivery='saved'",params![id,run])?);
        assert!(
            change(
                db,
                "local.reply",
                json!({"chat":creator["chat"],"message":id,"body":"代理回答"})
            )
            .is_err()
        );
    }
    let creator_chat = db.chat(creator.s("chat"))?;
    let before = db.call("snapshot", &json!({"chat":creator["chat"]}))?;
    assert!(!before["pending"].to_string().contains("後任宛"));
    let search = queries::search(db, &json!({"chat":creator["chat"],"query":"後任宛"}))?;
    assert_eq!(search["hits"], json!([]));
    for actor in [&lab.a["chat"], &creator["chat"], &child["chat"]] {
        let page = mail::inbox(db, &json!({"chat":actor,"run":run}), false)?;
        assert!(!page["messages"].to_string().contains("後任宛"), "{page}");
    }
    let book = queries::book(db, &creator_chat, &json!({"tab":"mail"}))?;
    let history = queries::for_agent(db, &creator_chat, &json!({"op":"history"}))?;
    let mail = queries::for_agent(db, &creator_chat, &json!({"op":"mail"}))?;
    for page in [
        &before["messages"],
        &book["messages"],
        &history["rows"],
        &mail["rows"],
    ] {
        assert!(!page.to_string().contains("後任宛"), "{page}");
        assert!(
            page.as_array()
                .unwrap()
                .iter()
                .any(|m| m["id"] == ask["message"]),
            "{page}"
        );
    }
    let mut result = json!({});
    let question = q.n("message").to_string();
    db.tx(true, || {
        mail::question_link(
            db,
            creator.s("chat"),
            child.n("dispatchId"),
            Some(&question),
            &mut result,
        )
    })?;
    assert_eq!(result["forQuestion"]["linked"], false);
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND mail_taker IS NULL",
        params![q["message"]]
    )?);
    assert!(db.has(
        "SELECT 1 FROM dispatches WHERE id=? AND question_link IS NULL",
        params![child["dispatchId"]]
    )?);
    assert!(mail::outcome(db, &json!({"chat":creator["chat"],"message":q["message"]})).is_err());
    call_owner(
        db,
        "orchestration.runUse",
        json!({"from":lab.b["chat"],"id":run}),
    )?;
    let opened = Store::open(&db.root)?;
    let db = &opened;
    let page = change(
        db,
        "local.check",
        json!({"chat":lab.b["chat"],"run":run,"peek":true}),
    )?;
    assert_eq!(page["count"], 3);
    assert_eq!(page["messages"][2]["id"], q["message"]);
    let check = json!({"chat":lab.b["chat"],"run":run});
    assert_eq!(change(db, "local.check", check.clone())?["count"], 3);
    assert_eq!(change(db, "local.check", check)?["count"], 0);
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND mail_taker=?",
        params![q["message"], lab.b["chat"]]
    )?);
    change(
        db,
        "local.reply",
        json!({"chat":lab.b["chat"],"message":q["message"],"body":"引継ぎ後の回答"}),
    )?;
    assert_eq!(
        mail::outcome(db, &json!({"chat":child["chat"],"message":q["message"]}))?["answer"],
        "引継ぎ後の回答"
    );
    change(
        db,
        "local.reply",
        json!({"chat":creator["chat"],"message":ask["message"],"body":"直接回答"}),
    )?;
    assert!(
        change(
            db,
            "local.reply",
            json!({"chat":lab.a["chat"],"message":held["message"],"body":"旧担当"})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn worker_to_worker_answers_and_notices_follow_the_sender() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = worker(&lab)?;
    let b = child_worker(&lab, &a["chat"])?;
    let p = json!({"from":a["chat"],"to":format!("dispatch:{}",b["dispatchId"]),"subject":"Question","type":"question","manual":true});
    let q = send(db, p.clone())?;
    let history = mail::inbox(db, &json!({"chat":b["chat"]}), false)?;
    assert!(history["messages"][0]["question_status"].is_null());
    assert_eq!(
        mail::inbox(db, &json!({"pendingQuestions":true}), false)?["count"],
        0
    );
    let reply = |id: &V| {
        change(
            db,
            "local.reply",
            json!({"chat":b["chat"],"message":id,"body":"担当からの回答"}),
        )
    };
    let r = reply(&q["message"])?;
    assert_eq!(
        r["message"]["to_handle"],
        format!("dispatch:{}", a["dispatchId"])
    );
    let mut check =
        json!({"chat":a["chat"],"dispatch":a["dispatchId"],"peek":true,"types":"status"});
    let peek = change(db, "local.check", check.clone())?;
    assert_eq!(peek["messages"][0]["body"], "担当からの回答");
    assert_eq!(
        change(
            db,
            "local.check",
            json!({"chat":b["chat"],"dispatch":b["dispatchId"],"peek":true,"types":"status"})
        )?["count"],
        0
    );
    check["peek"] = json!(false);
    assert_eq!(change(db, "local.check", check.clone())?["count"], 1);
    assert_eq!(change(db, "local.check", check.clone())?["count"], 0);
    check["all"] = json!(true);
    assert_eq!(change(db, "local.check", check.clone())?["count"], 1);
    let silent = send(db, p.clone())?;
    db.exec(
        "UPDATE messages SET delivery='sent' WHERE id=?",
        params![silent["message"]],
    )?;
    let m = db.one(
        "SELECT * FROM messages WHERE id=?",
        params![silent["message"]],
    )?;
    mail::requests::after_turn(
        db,
        &db.chat(b.s("chat"))?,
        &m,
        "",
        true,
        &mut Effects::default(),
    )?;
    mail::requests::reconcile(db, &mut Effects::default())?;
    assert!(db.has("SELECT 1 FROM messages WHERE reply_to=? AND role='notice' AND chat=? AND mailbox='dispatch:'||?",params![silent["message"],a["chat"],a["dispatchId"]])?);
    let late = send(db, p)?;
    db.exec(
        "UPDATE dispatches SET state='reported',ended=? WHERE id=?",
        params![now(), a["dispatchId"]],
    )?;
    assert!(reply(&late["message"]).is_err());
    Ok(())
}

#[test]
fn run_checks_leave_personal_mail_for_the_ordinary_read() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let a = &lab.a["chat"];
    let run = db
        .one(
            "SELECT i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",
            params![w["dispatchId"]],
        )?
        .n("run");
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES('run/'||?,?)",
        params![a, run.to_string()],
    )?;
    let p = json!({"from":lab.b["chat"],"to":"bot:統括","subject":"本人宛","type":"question","manual":true});
    let direct = send(db, p.clone())?;
    for key in ["peek", "all", "wait"] {
        let mut check = json!({"chat":a,"timeoutMs":0});
        check[key] = json!(true);
        let page = mail::execute(db, "orchestration.check", "local.check", &mut check)?;
        assert_eq!(page["count"], 0, "{key}");
    }
    let q = send(
        db,
        json!({"from":w["chat"],"to":format!("run:{run}"),"type":"question","subject":"計画","manual":true}),
    )?;
    let take = change(db, "local.check", json!({"chat":a,"run":run}))?;
    assert_eq!(take["messages"][0]["id"], q["message"]);
    assert_eq!(
        change(
            db,
            "local.check",
            json!({"chat":a,"ack":take["deliveryId"]})
        )?["count"],
        0
    );
    assert_eq!(
        change(db, "local.check", json!({"chat":a}))?["messages"][0]["id"],
        direct["message"]
    );
    send(db, p)?;
    let mut check = json!({"chat":a,"wait":true,"run":"run_unbound","timeoutMs":1,"peek":true});
    let page = mail::execute(db, "orchestration.check", "local.check", &mut check)?;
    assert_eq!(page["count"], 1);
    Ok(())
}

#[test]
fn continuation_preserves_first_answer_and_immediate_uses_exact_dispatch() -> Result<()> {
    let lab = Lab::new()?;
    let w = worker(&lab)?;
    let db = &lab.db;
    let q = change(
        db,
        "local.mail",
        json!({"chat":w["chat"],"purpose":"question","asking":true,"manual":true,"body":"確認"}),
    )?;
    let did = w.n("dispatchId");
    db.exec(
        "UPDATE dispatches SET state='reported',ended=?,kept=1,report_data=? WHERE id=?",
        params![now(), json!({"outcome":"succeeded"}), did],
    )?;
    let reply = |body: &str| {
        change(
            db,
            "local.reply",
            json!({"chat":lab.a["chat"],"message":q["message"],"body":body}),
        )
    };
    let first = reply("最初")?;
    assert!(reply("最初")?.yes("duplicate"));
    assert!(db.has("SELECT 1 FROM messages m JOIN worker_questions q ON q.message=m.id WHERE m.id=? AND m.outcome='answered' AND q.first_answer=? AND q.generation IS NOT NULL",params![q["message"],first["message"]["localId"]])?);
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM messages WHERE reply_to=? AND role='answer' AND consumed=0",
            params![q["message"]]
        )?["n"],
        1
    );
    reply("追加")?;
    let mut resume = json!({"chat":w["chat"],"asking":true,"resume":q["message"],"timeoutMs":1});
    let answer = mail::execute(db, "orchestration.ask", "local.mail", &mut resume)?;
    assert_eq!(answer["status"], "answered");
    assert_eq!(answer["answer"], "最初");
    db.exec(
        "UPDATE messages SET delivery='sent' WHERE reply_to=? AND role='answer'",
        params![q["message"]],
    )?;
    let mut p = json!({"from":lab.a["chat"],"to":format!("dispatch:{did}"),"subject":"続き","type":"dispatch"});
    let next = send(db, p.clone())?;
    let second = next.s("dispatchId").parse::<i64>()?;
    assert_eq!(
        mail::execute(db, "orchestration.ask", "local.mail", &mut resume)?["answer"],
        "最初"
    );
    resume["chat"] = lab.b["chat"].clone();
    assert!(mail::execute(db, "orchestration.ask", "local.mail", &mut resume).is_err());
    db.exec(
        "INSERT INTO mail_waiters(id,chat,dispatch,types,expires) VALUES('follow',?,?,?,?)",
        params![w["chat"], second, json!(["dispatch"]), now() + 10000],
    )?;
    p["delivery"] = json!("immediate");
    let before = db.one("SELECT max(id) AS n FROM messages", [])?;
    assert!(send(db, p.clone()).is_err());
    assert_eq!(db.one("SELECT max(id) AS n FROM messages", [])?, before);
    assert!(db.has("SELECT 1 FROM mail_waiters WHERE id='follow'", [])?);
    p["to"] = json!(format!("dispatch:{second}"));
    let posted = send(db, p)?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND mailbox='dispatch:'||?",
        params![posted["message"], second]
    )?);
    Ok(())
}

#[test]
fn scoped_outcome_and_receipts_preserve_each_reply() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = &lab.b["chat"];
    let q = send(
        db,
        json!({"from":a,"to":"bot:東","type":"question","subject":"受付","manual":true}),
    )?;
    let mid = q.n("message");
    // The local writer commit is the recovery point if no client sees the first reply.
    let post = |key: &str, body: &str| -> Result<V> {
        db.tx(true,||{
            db.exec("INSERT INTO mutations(request_id,method,params_hash,created,updated,generated) VALUES(?,'orchestration.reply','digest',1,1,0)",[key])?;
            let p=json!({"chat":b,"message":mid,"body":body,"_mutation":key});
            let mut out=mail::change(db,"local.reply",&p,&mut Effects::default())?;
            mail::commit(db,&p,&mut out)?;
            Ok(out)
        })
    };
    let first = post("R1", "受領")?;
    let duplicate = post("R1-copy", "受領")?;
    let second = post("R2", "完了")?;
    assert!(duplicate.yes("duplicate"));
    assert_eq!(first["message"], duplicate["message"]);
    assert_ne!(first["message"], second["message"]);
    for (key, expected) in [("R1", &first), ("R1-copy", &duplicate), ("R2", &second)] {
        let page = call_owner(db, "orchestration.requestShow", json!({"request":key}))?;
        assert_eq!(page["receipt"]["message"], expected["message"]);
    }
    let reading = |id: i64| {
        call_owner(
            db,
            "bots.request.outcome",
            json!({"messageId":id.to_string(),"chat":a}),
        )
    };
    assert_eq!(reading(mid)?["answer"], "完了");
    for unknown in ["msg_missing", "unknown"] {
        assert_eq!(
            call_owner(db, "bots.request.outcome", json!({"messageId":unknown}))?,
            json!({"outcome":null,"answer":null,"mailIds":[],"chatId":null})
        );
    }
    assert!(call_owner(db, "bots.request.outcome", json!({"message":"msg_missing"})).is_err());
    assert_eq!(
        reading(first["message"].n("localId"))?,
        json!({"outcome":null,"answer":null,"mailIds":[],"chatId":null})
    );
    let failed = send(
        db,
        json!({"from":a,"to":"bot:東","type":"question","subject":"失敗","manual":true}),
    )?
    .n("message");
    change(
        db,
        "local.reply",
        json!({"chat":b,"message":failed,"failed":true,"body":"失敗理由"}),
    )?;
    assert_eq!(reading(failed)?["outcome"], "failed");
    assert!(reading(failed)?["answer"].is_null());
    let w = worker(&lab)?;
    let ask = change(
        db,
        "local.mail",
        json!({"chat":w["chat"],"purpose":"question","asking":true,"body":"外部","manual":true}),
    )?;
    assert_eq!(
        reading(ask.n("message"))?,
        json!({"outcome":null,"answer":null,"mailIds":[],"chatId":null})
    );
    db.exec(
        "DELETE FROM messages WHERE reply_to=? AND role='answer'",
        [mid],
    )?;
    db.exec("DELETE FROM messages WHERE id=?", [mid])?;
    assert_eq!(
        reading(mid)?,
        json!({"outcome":"answered","answer":null,"mailIds":[],"chatId":null})
    );
    Ok(())
}

#[test]
fn group_sends_keep_payload_and_incoming_question_separate() -> Result<()> {
    let lab = Lab::new()?;
    let room = lab.room()?;
    let db = &lab.db;
    let a = &room[0];
    let b = &room[1];
    let opener = lab.post(a, "発言")?;
    db.exec(
        "UPDATE messages SET delivery='running',operation=? WHERE id=?",
        params![uid(), opener["id"]],
    )?;
    let p = json!({"from":a["id"],"to":"bot:東","subject":"別件","type":"question","manual":true,"payload":"一"});
    let first = send(db, p.clone())?;
    assert!(send(db, p.clone())?.yes("duplicate"));
    let mut other = p;
    other["payload"] = json!("二");
    assert_ne!(send(db, other)?["message"], first["message"]);
    db.exec(
        "UPDATE messages SET delivery='running',operation=? WHERE id=?",
        params![uid(), first["message"]],
    )?;
    let separate = send(
        db,
        json!({"from":b["id"],"to":"bot:統括","subject":"引継ぎ","type":"handoff","manual":true}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND outcome=''",
        params![first["message"]]
    )?);
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND outcome=''",
        params![separate["message"]]
    )?);
    let reply = json!({"chat":b["id"],"message":first["message"],"body":"明示回答"});
    change(db, "local.reply", reply.clone())?;
    assert!(change(db, "local.reply", reply).is_err());
    let before = db.one("SELECT count(*) AS n FROM messages", [])?;
    for target in ["@worktree:/absent-worktree-here", "@all"] {
        assert!(send(db,json!({"from":a["id"],"to":target,"subject":"届かない","type":"question","manual":true})).is_err());
    }
    assert_eq!(db.one("SELECT count(*) AS n FROM messages", [])?, before);
    assert!(
        send(
            db,
            json!({"from":lab.a["chat"],"to":"@all","subject":"所属なし","manual":true})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn check_watches_questions_and_retires_only_matching_notices() -> Result<()> {
    for seen in [true, false] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let a = &lab.a["chat"];
        let b = &lab.b["chat"];
        let opener = lab.post(&db.chat(lab.b.s("chat"))?, "別件")?;
        db.exec(
            "UPDATE messages SET delivery='running' WHERE id=?",
            params![opener["id"]],
        )?;
        let q = send(
            db,
            json!({"from":a,"to":"bot:東","subject":"確認","type":"question"}),
        )?;
        let id = q.n("message");
        change(db, "local.check", json!({"chat":b,"peek":true}))?;
        assert!(!db.has("SELECT 1 FROM request_watches WHERE request=?", [id])?);
        change(db, "local.check", json!({"chat":b}))?;
        assert!(db.has(
            "SELECT 1 FROM request_watches WHERE request=? AND told=0",
            [id]
        )?);
        let reconcile = || mail::requests::reconcile(db, &mut Effects::default());
        reconcile()?;
        assert!(!db.has(
            "SELECT 1 FROM messages WHERE reply_to=? AND role='notice'",
            [id]
        )?);
        db.exec(
            "UPDATE messages SET delivery='sent' WHERE id=?",
            params![opener["id"]],
        )?;
        reconcile()?;
        reconcile()?;
        let notices = db.rows(
            "SELECT * FROM messages WHERE reply_to=? AND role='notice'",
            [id],
        )?;
        assert_eq!(notices.len(), 1);
        let notice = &notices[0];
        if seen {
            change(db, "local.check", json!({"chat":a}))?;
        }
        change(
            db,
            "local.reply",
            json!({"chat":b,"message":id,"body":"回答"}),
        )?;
        reconcile()?;
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND body=? AND purpose='superseded' AND consumed=1",
            params![notice["id"], notice["body"]]
        )?);
        assert_eq!(db.has("SELECT 1 FROM messages WHERE reply_to=? AND role='answer' AND json_extract(card,'$.correction')=1",[id])?,seen);
        assert_eq!(
            mail::outcome(db, &json!({"message":id}))?["outcome"],
            "answered"
        );
    }
    Ok(())
}

#[test]
fn soft_end_and_chat_stop_distinguish_forwarded_handoffs() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let b = &lab.b["chat"];
    let q = send(
        db,
        json!({"from":lab.a["chat"],"to":"bot:東","type":"question","subject":"転送元","manual":true}),
    )?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![q["message"]],
    )?;
    let forward = |to: &str| {
        send(
            db,
            json!({"from":b,"to":to,"chat":"new","type":"handoff","subject":"別の会話","manual":true}),
        )
    };
    let same = forward("bot:東")?;
    let other = forward("bot:西")?;
    let id = same.n("message");
    db.exec(
        "UPDATE messages SET delivery='sent' WHERE id IN (?,?)",
        params![id, q["message"]],
    )?;
    let m = db.one("SELECT * FROM messages WHERE id=?", [id])?;
    let mut fx = Effects::default();
    mail::requests::after_turn(db, &db.chat(m.s("chat"))?, &m, "", true, &mut fx)?;
    mail::requests::reconcile(db, &mut fx)?;
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND outcome=''",
        [id]
    )?);
    change(
        db,
        "local.reply",
        json!({"chat":b,"message":q["message"],"body":"親が回答"}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND outcome='answered'",
        [id]
    )?);
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND outcome=''",
        params![other["message"]]
    )?);
    for delivery in ["queued", "running"] {
        let work = send(
            db,
            json!({"from":lab.a["chat"],"to":"bot:西","type":"handoff","subject":"停止"}),
        )?;
        db.exec(
            "UPDATE messages SET delivery=? WHERE id=?",
            params![delivery, work["message"]],
        )?;
        rooms::stop(db, &db.chat(lab.c.s("chat"))?, &mut fx)?;
        mail::requests::reconcile(db, &mut fx)?;
        assert!(db.has(
            "SELECT 1 FROM mail_requests WHERE message=? AND outcome='failed'",
            params![work["message"]]
        )?);
    }
    Ok(())
}

#[test]
fn only_a_paused_read_handoff_can_resume_after_stopping() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let b = db.chat(lab.b.s("chat"))?;
    let send_to_b = |subject: &str| {
        send(
            db,
            json!({"from":lab.a["chat"],"to":"bot:東","type":"handoff","subject":subject}),
        )
        .map(|x| x.n("message"))
    };
    let staged = send_to_b("再開")?;
    let unread = send_to_b("未読")?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        [staged],
    )?;
    let mut fx = Effects::default();
    rooms::pause(db, &b, &mut fx)?;
    db.exec("UPDATE bots SET paused=1 WHERE id=?", params![lab.b["bot"]])?;
    mail::requests::reconcile(db, &mut fx)?;
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND outcome='dropped'",
        [unread]
    )?);
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND outcome='' AND paused_through IS NOT NULL",
        [staged]
    )?);
    let answer = |id: i64| {
        change(
            db,
            "local.reply",
            json!({"chat":b["id"],"message":id,"body":"再開後"}),
        )
    };
    assert!(answer(staged).is_err());
    db.exec("UPDATE bots SET paused=0 WHERE id=?", params![lab.b["bot"]])?;
    assert_eq!(answer(staged)?["message"]["body"], "再開後");
    let stopped = send_to_b("会話停止")?;
    rooms::stop(db, &db.chat(lab.b.s("chat"))?, &mut fx)?;
    assert!(answer(stopped).is_err());
    assert!(db.has(
        "SELECT 1 FROM mail_requests WHERE message=? AND outcome='failed'",
        [stopped]
    )?);
    Ok(())
}

#[test]
fn forwarded_questions_settle_on_silent_turn_and_check() -> Result<()> {
    for check in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let b = &lab.b["chat"];
        let parent=send(db,json!({"from":lab.a["chat"],"to":"bot:東","type":"question","subject":"転送元","manual":true}))?.n("message");
        db.exec(
            "UPDATE messages SET delivery='running' WHERE id=?",
            [parent],
        )?;
        let child = send(
            db,
            json!({"from":b,"to":"bot:西","type":"question","subject":"調査先","manual":true}),
        )?
        .n("message");
        assert!(db.has(
            "SELECT 1 FROM request_children WHERE child=? AND parent=?",
            [child, parent]
        )?);
        let mut fx = Effects::default();
        let silent = |id: i64, fx: &mut Effects| -> Result<()> {
            db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [id])?;
            let m = db.one("SELECT * FROM messages WHERE id=?", [id])?;
            mail::requests::after_turn(db, &db.chat(m.s("chat"))?, &m, "", true, fx)
        };
        silent(parent, &mut fx)?;
        mail::requests::reconcile(db, &mut fx)?;
        assert!(db.has(
            "SELECT 1 FROM request_watches WHERE request=? AND told=0",
            [parent]
        )?);
        if check {
            assert_eq!(
                change(db, "local.check", json!({"chat":lab.c["chat"]}))?["count"],
                1
            );
        } else {
            silent(child, &mut fx)?;
        }
        mail::requests::reconcile(db, &mut fx)?;
        let reopened = Store::open(&db.root)?;
        let db = &reopened;
        mail::requests::reconcile(db, &mut fx)?;
        assert_eq!(
            mail::outcome(db, &json!({"message":child}))?["outcome"],
            "unanswered"
        );
        assert_eq!(
            mail::outcome(db, &json!({"message":parent}))?["outcome"],
            ""
        );
        let notices=db.rows("SELECT * FROM messages WHERE role='notice' AND purpose='unanswered' AND chat=? AND reply_to=?",params![b,child])?;
        assert_eq!(notices.len(), 1);
        db.exec(
            "UPDATE messages SET delivery='sent' WHERE id=?",
            params![notices[0]["id"]],
        )?;
        mail::requests::reconcile(db, &mut fx)?;
        assert_eq!(
            mail::outcome(db, &json!({"message":parent}))?["outcome"],
            "unanswered"
        );
        change(
            db,
            "local.reply",
            json!({"chat":b,"message":parent,"body":"親から回答"}),
        )?;
        assert_eq!(
            mail::outcome(db, &json!({"message":parent}))?["answer"],
            "親から回答"
        );
    }
    Ok(())
}

#[test]
fn resume_closed_dispatch_after_continuation_checks_identity_first() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let q = change(
        db,
        "local.mail",
        json!({"chat":w["chat"],"purpose":"question","asking":true,"manual":true,"body":"未回答"}),
    )?;
    let did = w.n("dispatchId");
    db.exec(
        "UPDATE dispatches SET state='reported',ended=?,kept=1,report_data=? WHERE id=?",
        params![now(), json!({"outcome":"succeeded"}), did],
    )?;
    let count = db.one("SELECT count(*) AS n FROM messages", [])?;
    assert!(
        send(
            db,
            json!({"from":w["chat"],"to":"@all","subject":"終了後","manual":true})
        )
        .is_err()
    );
    assert_eq!(db.one("SELECT count(*) AS n FROM messages", [])?, count);
    let next = send(
        db,
        json!({"from":lab.a["chat"],"to":format!("dispatch:{did}"),"subject":"続き","type":"dispatch"}),
    )?;
    assert_ne!(next["dispatchId"], did.to_string());
    let before = db.one("SELECT count(*) AS n FROM messages", [])?;
    for (actor, generation, reason) in [
        (&w["chat"], V::Null, "dispatch_inactive"),
        (&lab.c["chat"], V::Null, "question_not_found"),
        (&w["chat"], json!("expired"), "consumer_fenced"),
    ] {
        let mut resume = json!({"chat":actor,"asking":true,"resume":q["message"],"timeoutMs":1,"_checkGeneration":generation});
        let e = mail::execute(db, "orchestration.ask", "local.mail", &mut resume)
            .unwrap_err()
            .to_string();
        assert!(e.contains(reason), "{reason} {e}");
    }
    assert_eq!(db.one("SELECT count(*) AS n FROM messages", [])?, before);
    assert!(!db.has("SELECT 1 FROM mail_waiters", [])?);
    Ok(())
}

#[test]
fn newer_warning_requires_the_same_mailbox() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let run = db
        .one(
            "SELECT i.run FROM dispatches d JOIN items i ON d.item=i.id WHERE d.id=?",
            params![w["dispatchId"]],
        )?
        .n("run");
    let run_box = format!("run:{run}");
    let alias = format!("orca_session_id:{}", lab.a.s("chat"));
    let post = |to: &str, subject: &str| -> Result<i64> {
        Ok(send(db,json!({"from":w["chat"],"to":to,"type":"question","manual":true,"threadId":"同じ","subject":subject}))?.n("message"))
    };
    let reply = |id| {
        change(
            db,
            "local.reply",
            json!({"chat":lab.a["chat"],"message":id,"body":"回答"}),
        )
    };
    let one = post(&run_box, "計画")?;
    let two = post(&alias, "起動元宛")?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND mailbox=? AND mail_run=?",
        params![two, run_box, run]
    )?);
    let peek = change(
        db,
        "local.check",
        json!({"chat":lab.a["chat"],"run":run,"peek":true}),
    )?;
    assert_eq!(peek["messages"][0]["id"], one);
    assert_eq!(peek["messages"][1]["id"], two);
    assert_eq!(reply(one)?["warnings"][0]["messageId"], two.to_string());
    let older = post(&run_box, "次回")?;
    post(&run_box, "確認")?;
    let newer = post(&run_box, "最新")?;
    let personal = send(
        db,
        json!({"from":lab.c["chat"],"to":"bot:統括","type":"question","manual":true,"threadId":"同じ","subject":"個人宛の続き"}),
    )?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND mailbox IS NULL",
        params![personal["message"]]
    )?);
    let result = reply(older)?;
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(result["warnings"][0]["messageId"], newer.to_string());
    Ok(())
}

#[test]
fn links_require_a_registered_question_and_current_recipient_at_commit() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let w = worker(&lab)?;
    let y = worker(&lab)?;
    let run = db
        .one(
            "SELECT i.run FROM dispatches d JOIN items i ON d.item=i.id WHERE d.id=?",
            params![w["dispatchId"]],
        )?
        .n("run");
    let plain=send(db,json!({"from":w["chat"],"to":format!("run:{run}"),"type":"question","subject":"伝言","manual":true}))?.n("message");
    let q=change(db,"local.mail",json!({"chat":w["chat"],"purpose":"question","asking":true,"manual":true,"body":"回答を希望"}))?.n("message");
    for (phase, id) in [
        ("plain", plain),
        ("different", q),
        ("taken", q),
        ("right", q),
    ] {
        let op = json!({"chat":a,"target":format!("dispatch:{}",y["dispatchId"]),"subject":"確認","purpose":"status","type":"dispatch","manual":true,"forQuestion":id.to_string()});
        let mut fx = Effects::default();
        let mut result = db.tx(true, || mail::change(db, "local.mail", &op, &mut fx))?;
        if phase == "different" {
            db.exec(
                "UPDATE runs SET chat=? WHERE id=?",
                params![lab.b["chat"], run],
            )?;
        }
        if phase == "taken" {
            db.exec(
                "UPDATE messages SET mail_taker=? WHERE id=?",
                params![lab.b["chat"], q],
            )?;
        }
        mail::after_send(db, &op, &mut result, &mut fx);
        assert_eq!(
            result["forQuestion"]["linked"],
            phase == "right",
            "{phase} {result}"
        );
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND chat=?",
            params![result["message"], y["chat"]]
        )?);
        if phase != "right" {
            assert!(result["forQuestion"]["why"].is_string());
            assert!(db.has(
                "SELECT 1 FROM dispatches WHERE id=? AND question_link IS NULL",
                params![y["dispatchId"]]
            )?);
            assert_eq!(
                db.one("SELECT mail_taker FROM messages WHERE id=?", [id])?["mail_taker"],
                if phase == "taken" {
                    lab.b["chat"].clone()
                } else {
                    V::Null
                }
            );
        }
        if phase == "different" {
            db.exec("UPDATE runs SET chat=? WHERE id=?", params![a, run])?;
        }
        if phase == "taken" {
            db.exec("UPDATE messages SET mail_taker=NULL WHERE id=?", [q])?;
        }
    }
    assert!(db.has(
        "SELECT 1 FROM dispatches WHERE id=? AND question_link=?",
        params![y["dispatchId"], q]
    )?);
    Ok(())
}

#[test]
fn forwarded_idle_handoff_and_held_question_release_only_the_asker() -> Result<()> {
    for held in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let b = &lab.b["chat"];
        let q=send(db,json!({"from":lab.a["chat"],"to":"bot:東","type":"question","subject":"お願い","manual":true}))?.n("message");
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [q])?;
        let (recipient, kind) = if held {
            ("bot:西", "question")
        } else {
            ("bot:東", "handoff")
        };
        let child=send(db,json!({"from":b,"to":recipient,"chat":"new","type":kind,"subject":"確認","manual":true}))?.n("message");
        assert!(db.has(
            "SELECT 1 FROM request_children WHERE parent=? AND child=?",
            [q, child]
        )?);
        let mut fx = Effects::default();
        let silent = |db: &Store, id: i64, fx: &mut Effects| -> Result<()> {
            db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [id])?;
            let m = db.one("SELECT * FROM messages WHERE id=?", [id])?;
            mail::requests::after_turn(db, &db.chat(m.s("chat"))?, &m, "", true, fx)?;
            mail::requests::reconcile(db, fx)
        };
        let still_waiting = |db: &Store| -> Result<()> {
            assert!(db.has("SELECT 1 FROM messages WHERE id=? AND outcome='' ", [q])?);
            assert!(!db.has(
                "SELECT 1 FROM messages WHERE role='notice' AND reply_to=?",
                [q]
            )?);
            Ok(())
        };
        silent(db, q, &mut fx)?;
        still_waiting(db)?;
        let opened = Store::open(&db.root)?;
        let db = &opened;
        mail::requests::reconcile(db, &mut fx)?;
        still_waiting(db)?;
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [child])?;
        mail::requests::reconcile(db, &mut fx)?;
        still_waiting(db)?;
        if held {
            db.exec("INSERT INTO approvals(id,chat,message,created) SELECT 'decision',chat,id,? FROM messages WHERE id=?",[now(),child])?;
        }
        silent(db, child, &mut fx)?;
        if held {
            still_waiting(db)?;
            let n=db.one("SELECT id FROM messages WHERE role='notice' AND reply_to=? AND purpose='awaiting_owner' AND chat=?",params![child,b])?.n("id");
            db.exec("UPDATE messages SET delivery='running' WHERE id=?", [n])?;
            mail::requests::reconcile(db, &mut fx)?;
            still_waiting(db)?;
            silent(db, n, &mut fx)?;
        }
        let again = Store::open(&db.root)?;
        let db = &again;
        mail::requests::reconcile(db, &mut fx)?;
        assert_eq!(
            mail::outcome(db, &json!({"message":q}))?["outcome"],
            "unanswered"
        );
        assert_eq!(mail::outcome(db, &json!({"message":child}))?["outcome"], "");
        assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE reply_to=? AND role='notice' AND purpose='unanswered' AND chat=?",params![q,lab.a["chat"]])?["n"],1);
        change(
            db,
            "local.reply",
            json!({"chat":b,"message":q,"body":"後から回答"}),
        )?;
        assert_eq!(
            mail::outcome(db, &json!({"message":q}))?["answer"],
            "後から回答"
        );
    }
    Ok(())
}

fn assignment_details(db: &Store, w: &V) -> Result<V> {
    db.one(
        "SELECT d.id,d.item,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",
        params![w["dispatchId"]],
    )
}
#[test]
fn detached_run_mail_keeps_worker_transcript_cursor_stable() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let creator = worker(&lab)?;
    let child = child_worker(&lab, &creator["chat"])?;
    let d = assignment_details(db, &child)?;
    let run = d.n("run");
    db.exec("UPDATE runs SET chat=NULL WHERE id=?", [run])?;
    let msg = call_owner(
        db,
        "orchestration.send",
        json!({"from":child["chat"],"to":format!("run:{run}"),"type":"question","subject":"後任への連絡","manual":true}),
    )?;
    let request = json!({"worker":child["chat"],"dispatch":d["id"],"source":"transcript"});
    let read = |db: &Store| -> Result<V> {
        let output = call_owner(db, "orchestration.workerRead", request.clone())?;
        let transcript = call_owner(db, "orchestration.workerTranscript", request.clone())?;
        let history = db.call("snapshot", &json!({"chat":child["chat"]}))?;
        for rows in [
            &output["transcript"]["messages"],
            &transcript["chatTranscript"]["messages"],
            &history["messages"],
        ] {
            assert_eq!(
                rows.to_string().matches("後任への連絡").count(),
                1,
                "{rows}"
            );
        }
        Ok(output["cursor"].clone())
    };
    let cursor = read(db)?;
    assert!(cursor.is_string());
    call_owner(
        db,
        "orchestration.runUse",
        json!({"from":lab.b["chat"],"id":run}),
    )?;
    let opened = Store::open(&db.root)?;
    let db = &opened;
    assert_eq!(read(db)?, cursor);
    let mut again = request;
    again["cursor"] = cursor;
    assert_eq!(
        call_owner(db, "orchestration.workerRead", again)?["transcript"]["messages"],
        json!([])
    );
    let page = change(db, "local.check", json!({"chat":lab.b["chat"],"run":run}))?;
    assert_eq!(page["count"], 1);
    let id = page["messages"][0].n("id");
    assert_eq!(msg["messageId"], id.to_string());
    change(
        db,
        "local.reply",
        json!({"chat":lab.b["chat"],"message":id,"body":"受領"}),
    )?;
    Ok(())
}

fn lifecycle_input(w: &V, d: &V, kind: &str) -> V {
    let payload = json!({"dispatchId":d.n("id").to_string(),"taskId":d.n("item").to_string(),"question":"続行しますか"});
    json!({"from":w["chat"],"type":kind,"subject":"確認","payload":payload.to_string(),"manual":true,"threadId":"同じ"})
}

#[test]
fn worker_decision_gate_targets_coordinator_even_for_a_helper() -> Result<()> {
    for explicit in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let creator = worker(&lab)?;
        let w = if explicit {
            child_worker(&lab, &creator["chat"])?
        } else {
            creator
        };
        let d = assignment_details(db, &w)?;
        let mut input = lifecycle_input(&w, &d, "decision_gate");
        let to = format!("run:{}", d["run"]);
        if explicit {
            input["to"] = json!(to);
        }
        let no_gate = |input: V| -> Result<()> {
            let count = db.one("SELECT count(*) AS n FROM messages", [])?;
            assert!(call_owner(db, "orchestration.send", input).is_err());
            assert_eq!(count, db.one("SELECT count(*) AS n FROM messages", [])?);
            assert!(!db.has("SELECT 1 FROM gates", [])?);
            Ok(())
        };
        for (key, value) in [("dispatchId", "0"), ("taskId", "0"), ("question", "")] {
            let mut bad = input.clone();
            let mut p: V = serde_json::from_str(bad.s("payload"))?;
            p[key] = json!(value);
            bad["payload"] = json!(p.to_string());
            no_gate(bad)?;
        }
        let mut bad = input.clone();
        bad["to"] = json!("run:999999");
        no_gate(bad)?;
        db.exec(
            "UPDATE items SET state='done' WHERE id=?",
            params![d["item"]],
        )?;
        no_gate(input.clone())?;
        db.exec(
            "UPDATE items SET state='working' WHERE id=?",
            params![d["item"]],
        )?;
        let result = call_owner(db, "orchestration.send", input.clone())?;
        assert_eq!(result["message"]["to_handle"], to);
        assert!(db.has(
            "SELECT 1 FROM gates WHERE run=? AND requester=? AND task=? AND body='続行しますか'",
            params![d["run"], d["id"], d["item"]]
        )?);
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND chat=? AND mailbox=? AND mail_sender_dispatch=?",
            params![result["messageId"], lab.a["chat"], to, d["id"]]
        )?);
        db.exec(
            "UPDATE dispatches SET state='failed',ended=? WHERE id=?",
            params![now(), d["id"]],
        )?;
        assert!(call_owner(db, "orchestration.send", input).is_err());
        assert_eq!(db.one("SELECT count(*) AS n FROM gates", [])?["n"], 1);
    }
    Ok(())
}

#[test]
fn report_mailboxes_keep_status_escalation_and_newer_warning_together() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let w = worker(&lab)?;
    let d = assignment_details(db, &w)?;
    let run = d.n("run");
    let to = format!("run:{run}");
    let post = |input: V| call_owner(db, "orchestration.send", input);
    let q = post(
        json!({"from":w["chat"],"to":to,"type":"question","subject":"いかがですか","threadId":"同じ","manual":true}),
    )?;
    let progress =
        post(json!({"from":w["chat"],"type":"status","subject":"進捗のみ","manual":true}))?;
    assert_eq!(progress["recipients"], 0);
    let mut ids = vec![q["messageId"].clone()];
    for kind in ["escalation", "status", "heartbeat"] {
        let mut input = lifecycle_input(&w, &d, kind);
        input["requestId"] = json!(format!("report-{kind}"));
        let report = post(input.clone())?;
        assert_eq!(report["message"]["to_handle"], to, "{report}");
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND chat=? AND mailbox=? AND mail_sender_dispatch=?",
            params![report["messageId"], a, to, d["id"]]
        )?);
        let saved = call_owner(
            db,
            "orchestration.requestShow",
            json!({"request":input["requestId"]}),
        )?;
        assert_eq!(saved["receipt"]["message"], report["message"]);
        ids.push(report["messageId"].clone());
    }
    let personal = post(
        json!({"from":lab.c["chat"],"to":"bot:統括","type":"question","threadId":"同じ","subject":"別件","manual":true}),
    )?;
    assert_ne!(personal["message"]["to_handle"], to);
    let check = |mode: &str| -> Result<Vec<V>> {
        let mut p = json!({"terminal":a,"run":run});
        p[mode] = json!(true);
        let page = call_owner(db, "orchestration.check", p)?;
        Ok(page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].clone())
            .collect())
    };
    assert_eq!(check("peek")?, ids);
    assert_eq!(check("all")?, ids.iter().rev().cloned().collect::<Vec<_>>());
    let reply = change(
        db,
        "local.reply",
        json!({"chat":a,"message":q["messageId"],"body":"了解"}),
    )?;
    assert_eq!(reply["warnings"][0]["messageId"], ids[2]);
    let child = child_worker(&lab, &w["chat"])?;
    let assignment = assignment_details(db, &child)?;
    for kind in ["status", "escalation", "heartbeat"] {
        let sent = post(lifecycle_input(&child, &assignment, kind))?;
        assert_eq!(
            sent["message"]["to_handle"],
            format!("dispatch:{}", d["id"]),
            "{sent}"
        );
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND chat=? AND mail_sender_dispatch=?",
            params![sent["messageId"], w["chat"], assignment["id"]]
        )?);
    }
    let mut run_escalation = lifecycle_input(&child, &assignment, "escalation");
    run_escalation["to"] = json!(to);
    assert_eq!(post(run_escalation)?["message"]["to_handle"], to);
    Ok(())
}

#[test]
fn takeover_keeps_personal_mail_and_run_history_separate() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = &lab.b["chat"];
    let w = worker(&lab)?;
    let d = assignment_details(db, &w)?;
    let run = d.n("run");
    let ask = |to: String| {
        call_owner(
            db,
            "orchestration.send",
            json!({"from":w["chat"],"to":to,"type":"question","manual":true,"subject":"相談","threadId":"同じ"}),
        )
    };
    let q = ask(format!("run:{run}"))?;
    let s = call_owner(db, "orchestration.send", lifecycle_input(&w, &d, "status"))?;
    let personal = call_owner(
        db,
        "orchestration.send",
        json!({"from":lab.c["chat"],"to":"bot:統括","type":"question","threadId":"同じ","subject":"個人宛","manual":true}),
    )?;
    let page = call_owner(
        db,
        "orchestration.check",
        json!({"terminal":a,"run":run,"types":"status"}),
    )?;
    assert_eq!(page["count"], 1);
    assert_eq!(page["messages"][0]["id"], s["messageId"]);
    assert!(page["deliveryId"].is_string());
    let second = child_worker(&lab, b)?;
    let other = assignment_details(db, &second)?;
    assert_ne!(other["run"], run);
    let unrelated = call_owner(
        db,
        "orchestration.send",
        lifecycle_input(&second, &other, "status"),
    )?;
    call_owner(db, "orchestration.runUse", json!({"from":b,"id":run}))?;
    let opened = Store::open(&db.root)?;
    let db = &opened;
    for chat in [a, b] {
        assert!(
            change(
                db,
                "local.check",
                json!({"chat":chat,"run":run,"ack":page["deliveryId"]})
            )
            .is_err()
        );
    }
    assert!(change(db, "local.check", json!({"chat":a,"run":run,"all":true})).is_err());
    let ids = |run: &V, mode: &str| -> Result<Vec<V>> {
        let mut input = json!({"terminal":b,"run":run});
        input[mode] = json!(true);
        let read = call_owner(db, "orchestration.check", input)?;
        Ok(read["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].clone())
            .collect())
    };
    assert_eq!(ids(&d["run"], "peek")?, vec![q["messageId"].clone()]);
    assert_eq!(
        ids(&d["run"], "all")?,
        vec![s["messageId"].clone(), q["messageId"].clone()]
    );
    assert_eq!(
        ids(&other["run"], "peek")?,
        vec![unrelated["messageId"].clone()]
    );
    assert!(db.has(
        "SELECT 1 FROM messages WHERE chat=? AND id=? AND consumed=1",
        params![a, s["messageId"]]
    )?);
    assert!(db.has(
        "SELECT 1 FROM messages WHERE chat=? AND id=? AND mailbox IS NULL AND consumed=0",
        params![a, personal["messageId"]]
    )?);
    call_owner(
        db,
        "orchestration.send",
        lifecycle_input(&w, &d, "heartbeat"),
    )?;
    let reply = |chat: &V, msg: &V| {
        change(
            db,
            "local.reply",
            json!({"chat":chat,"message":msg["messageId"],"body":"続行"}),
        )
    };
    assert!(reply(a, &q).is_err());
    assert!(reply(b, &personal).is_err());
    assert_eq!(reply(b, &q)?["warnings"][0]["messageId"], s["messageId"]);
    reply(a, &personal)?;
    Ok(())
}

#[test]
fn run_peek_and_take_limit_by_priority_then_order_by_id() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let run = assignment_details(db, &w)?.n("run");
    let post = |priority: &str| -> Result<i64> {
        Ok(send(db,json!({"from":w["chat"],"to":format!("run:{run}"),"type":"question","manual":true,"subject":priority,"priority":priority}))?.n("message"))
    };
    let normal = post("normal")?;
    let urgent = post("urgent")?;
    let read = |args: V| {
        let mut p = json!({"chat":lab.a["chat"],"run":run});
        p.as_object_mut()
            .unwrap()
            .extend(args.as_object().unwrap().clone());
        change(db, "local.check", p)
    };
    let ids = |page: &V| {
        page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m.n("id"))
            .collect::<Vec<_>>()
    };
    let one = read(json!({"peek":true,"limit":1}))?;
    assert!(one.yes("hasMore"));
    assert_eq!(ids(&one), vec![urgent]);
    assert_eq!(
        ids(&read(json!({"peek":true,"limit":2}))?),
        vec![normal, urgent]
    );
    assert_eq!(ids(&read(json!({"all":true}))?), vec![urgent, normal]);
    let taken = read(json!({"limit":2}))?;
    assert_eq!(ids(&taken), vec![normal, urgent]);
    let receipt = db.one(
        "SELECT message_ids FROM mail_receipts WHERE id=?",
        params![taken["deliveryId"]],
    )?;
    assert_eq!(
        serde_json::from_str::<V>(receipt.s("message_ids"))?,
        json!([normal, urgent])
    );
    assert_eq!(read(json!({"peek":true}))?["count"], 0);
    assert_eq!(ids(&read(json!({"all":true}))?), vec![urgent, normal]);
    Ok(())
}

#[test]
fn binding_does_not_redeliver_read_questions_and_inherits_unread_alias_mail() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = &lab.b["chat"];
    let w = worker(&lab)?;
    let run = assignment_details(db, &w)?.n("run");
    let mailbox = format!("run:{run}");
    let post = |to: &str| {
        call_owner(
            db,
            "orchestration.send",
            json!({"from":w["chat"],"to":to,"manual":true,"type":"question","subject":"再確認","threadId":"同じ"}),
        )
    };
    let read = post(&mailbox)?;
    let take = call_owner(
        db,
        "orchestration.check",
        json!({"terminal":a,"run":run,"types":"question"}),
    )?;
    assert_eq!(take["messages"][0]["id"], read["messageId"]);
    let unread = post(&format!("orca_session_id:{}", lab.a.s("chat")))?;
    assert_eq!(unread["message"]["to_handle"], mailbox);
    call_owner(db, "orchestration.runUse", json!({"from":b,"id":run}))?;
    let db = &Store::open(&db.root)?;
    let check = |mode: &str| -> Result<Vec<V>> {
        let mut input = json!({"terminal":b,"run":run});
        if !mode.is_empty() {
            input[mode] = json!(true);
        }
        let page = call_owner(db, "orchestration.check", input)?;
        Ok(page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].clone())
            .collect())
    };
    assert_eq!(check("peek")?, vec![unread["messageId"].clone()]);
    assert_eq!(check("")?, vec![unread["messageId"].clone()]);
    assert!(check("")?.is_empty());
    assert_eq!(
        check("all")?,
        vec![unread["messageId"].clone(), read["messageId"].clone()]
    );
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND chat=? AND consumed=1",
        params![read["messageId"], a]
    )?);
    let reply = |chat: &V, m: &V| {
        change(
            db,
            "local.reply",
            json!({"chat":chat,"message":m["messageId"],"body":"了解"}),
        )
    };
    assert!(reply(a, &read).is_err());
    assert!(reply(a, &unread).is_err());
    assert!(reply(&lab.c["chat"], &read).is_err());
    assert_eq!(
        reply(b, &read)?["warnings"][0]["messageId"],
        unread["messageId"]
    );
    reply(b, &unread)?;
    for msg in [&read, &unread] {
        assert!(db.has(
            "SELECT 1 FROM messages WHERE role='answer' AND reply_to=? AND source=? AND chat=?",
            params![msg["messageId"], b, w["chat"]]
        )?);
    }
    Ok(())
}

#[test]
fn only_home_replacement_reopens_a_taken_worker_ask() -> Result<()> {
    for replace in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let a = lab.a.s("chat");
        let w = worker(&lab)?;
        let run = assignment_details(db, &w)?.n("run");
        let plain = send(
            db,
            json!({"from":w["chat"],"to":format!("run:{run}"),"subject":"通常","type":"question","manual":true}),
        )?;
        let ask = change(
            db,
            "local.mail",
            json!({"chat":w["chat"],"asking":true,"manual":true,"purpose":"question","body":"専用"}),
        )?;
        let page = change(db, "local.check", json!({"chat":a,"run":run}))?;
        assert_eq!(page["count"], 2);
        assert!(db.has(
            "SELECT 1 FROM request_watches WHERE request=? AND told=0",
            params![ask["message"]]
        )?);
        let next = if replace {
            call_owner(db, "bots.chat.reset", json!({"chat":a}))?["sessionId"].clone()
        } else {
            let next = db.new_chat(&db.bot(lab.a.s("bot"))?, "後任", "chat", &V::Null)?;
            call_owner(db, "orchestration.runUse", json!({"from":next,"id":run}))?;
            json!(next)
        };
        let db = &Store::open(&db.root)?;
        let page = change(
            db,
            "local.check",
            json!({"chat":next,"run":run,"peek":true}),
        )?;
        assert_eq!(page["count"], if replace { 1 } else { 0 });
        if replace {
            assert_eq!(page["messages"][0]["id"], ask["message"]);
            assert!(!db.has(
                "SELECT 1 FROM request_watches WHERE request=?",
                params![ask["message"]]
            )?);
        }
        assert_eq!(
            change(db, "local.check", json!({"chat":next,"run":run,"all":true}))?["count"],
            2
        );
        for q in [&ask, &plain] {
            assert!(
                change(
                    db,
                    "local.reply",
                    json!({"chat":a,"message":q["message"],"body":"旧"})
                )
                .is_err()
            );
            change(
                db,
                "local.reply",
                json!({"chat":next,"message":q["message"],"body":"新"}),
            )?;
        }
        assert!(db.has("SELECT 1 FROM worker_questions q JOIN runs r ON r.generation=q.generation WHERE q.message=? AND r.id=? AND q.first_answer IS NOT NULL",params![ask["message"],run])?);
    }
    Ok(())
}

#[test]
fn empty_inbox_points_to_read_run_history_and_only_active_dispatches() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = &lab.b["chat"];
    let w = worker(&lab)?;
    let d = assignment_details(db, &w)?;
    let run = d.n("run");
    call_owner(db, "orchestration.send", lifecycle_input(&w, &d, "status"))?;
    let take = call_owner(db, "orchestration.check", json!({"terminal":a,"run":run}))?;
    assert_eq!(take["count"], 1);
    let other = child_worker(&lab, &lab.c["chat"])?;
    let other = assignment_details(db, &other)?;
    call_owner(db, "orchestration.runUse", json!({"from":b,"id":run}))?;
    let db = &Store::open(&db.root)?;
    let inbox = |chat: &V, scope: &V, pending: bool| {
        call_owner(
            db,
            "orchestration.inbox",
            json!({"terminal":chat,"run":scope,"pendingQuestions":pending}),
        )
    };
    assert_eq!(
        inbox(b, &V::Null, false)?["otherMailboxes"],
        json!([format!("run:{run}")])
    );
    assert!(inbox(a, &V::Null, false)?["otherMailboxes"].is_null());
    assert!(inbox(b, &other["run"], false)?["otherMailboxes"].is_null());
    assert!(inbox(b, &V::Null, true)?["otherMailboxes"].is_null());
    let to = format!("dispatch:{}", d["id"]);
    send(
        db,
        json!({"from":b,"to":to,"type":"status","manual":true,"subject":"個別確認"}),
    )?;
    assert_eq!(
        inbox(&w["chat"], &V::Null, false)?["otherMailboxes"],
        json!([to])
    );
    db.exec(
        "UPDATE dispatches SET state='stopped',ended=? WHERE id=?",
        params![now(), d["id"]],
    )?;
    assert!(inbox(&w["chat"], &V::Null, false)?["otherMailboxes"].is_null());
    Ok(())
}

#[test]
fn unread_worker_failure_follows_only_its_run_once() -> Result<()> {
    for replace in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let a = &lab.a["chat"];
        let b = &lab.b["chat"];
        let w = worker(&lab)?;
        let d = assignment_details(db, &w)?;
        let run = d.n("run");
        let current = db.chat(w.s("chat"))?;
        let m = db.one("SELECT * FROM messages WHERE id=?", params![w["message"]])?;
        db.exec(
            "UPDATE dispatches SET ready=? WHERE id=?",
            params![now(), d["id"]],
        )?;
        db.tx(true, || {
            work::report(
                db,
                &current,
                &m,
                "処理できません",
                true,
                &mut Effects::default(),
            )
        })?;
        let notice = db.one(
            "SELECT id,chat,mailbox,mail_run FROM messages WHERE source=? AND role='failure'",
            params![w["chat"]],
        )?;
        assert_eq!(notice["chat"], *a);
        assert_eq!(notice["mailbox"], format!("run:{run}"));
        assert_eq!(notice["mail_run"], run);
        let personal = db.add(
            lab.a.s("chat"),
            "failure",
            "別の失敗",
            false,
            &json!({"source":lab.c["chat"],"item":d["item"]}),
        )?;
        let next = db.tx(true, || {
            let mut fx = Effects::default();
            if replace {
                Ok(chats::reset(db, &lab.a, &mut fx)?["chat"].clone())
            } else {
                runs::change(
                    db,
                    "local.bind",
                    &json!({"from":b,"chat":b,"run":run}),
                    &mut fx,
                )?;
                Ok(b.clone())
            }
        })?;
        let db = &Store::open(&db.root)?;
        let take = || change(db, "local.check", json!({"chat":next,"run":run}));
        let page = take()?;
        assert_eq!(page["count"], 1);
        assert_eq!(page["messages"][0]["id"], notice["id"]);
        assert_eq!(take()?["count"], 0);
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND chat=? AND mailbox IS NULL",
            params![personal, a]
        )?);
    }
    Ok(())
}

#[test]
fn restored_mail_failed_spawn_notifies_once()->Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let cid=lab.b.s("chat");
    let sent=send(db,json!({"from":lab.a["chat"],"to":"bot:東","type":"question","subject":"起動確認"}))?;
    let mid=sent.n("message");
    db.exec("INSERT INTO settings(name,value) VALUES('chat.idle/'||?,'before')",[cid])?;
    assert!(crate::restart::wake_mail(db,cid,false)?);
    db.exec("UPDATE chats SET token='current',address=NULL WHERE id=?",[cid])?;
    let writes=runtime::GroupWrites::new(db)?;
    let fail=|token:&str,unknown:bool|runtime::wake_failed(db,cid,"spawn failed",Some(&writes),&mut Effects::default(),
        &json!(token),Some(&json!({"unknown":unknown})));
    fail("old",false)?;
    fail("current",true)?;
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='queued'",[mid])?);
    fail("current",false)?;
    fail("current",false)?;
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='failed'",[mid])?);
    assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE reply_to=? AND purpose='not-started'",[mid])?.n("n"),1);
    Ok(())
}

#[test]
fn automation_input_trigger_follows_request_without_owner_rights() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = lab.a.s("chat");
    let opening = db.add(chat,"automation","確認",true,&json!({"purpose":"normal"}))?;
    let event = json!({"source":"github","event":"comment","actor":"A","actorId":"private-actor-42","place":"private-repo-42"});
    let input = context::input::automation(&json!({"sentEvent":event,"instruction":"確認"}),"確認");
    context::input::save(db,chat,opening,&input)?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [opening])?;
    let sent = send(db, json!({"from":chat,"to":"BOT:東","subject":"予定","body":"時刻は","type":"question","chat":"new","manual":true}))?;
    let row = db.one("SELECT m.*,r.requesters FROM messages m JOIN mail_requests r ON r.message=m.id WHERE m.id=?", [sent.n("message")])?;
    assert_eq!(context::input::request_trigger(&row),event);
    assert_eq!(serde_json::from_str::<V>(row.s("requesters"))?,json!(["unknown"]));
    assert!(!context::input::personal(&row));
    assert_eq!(memorylog::turn_source(db,row.n("id"),memorylog::origin(db,&row)?)?, "another agent");

    let mid = row.n("id");
    let receiver = row.s("chat");
    let hidden = |out: &V| {
        let value = out.to_string();
        for key in ["hostInput","requestTrigger","private-actor-42","private-repo-42"] {
            assert!(!value.contains(key), "internal field escaped: {key}");
        }
    };
    let request = |out: &V| -> V {
        hidden(out);
        out["messages"].as_array().unwrap().iter().find(|m| m["id"] == mid).unwrap().clone()
    };
    let peek = json!({"chat":receiver,"peek":true});
    let first = change(db, "local.check", peek.clone())?;
    assert!(request(&first)["card"].is_null());
    assert!(request(&first).yes("unread"));
    // SQL rows return JSON text. A transcript decodes the same visible card.
    let original = json!({"correction":1,"details":{"text":"保持"}});
    db.exec("UPDATE messages SET card=json_patch(card,?) WHERE id=?",params![original,mid])?;
    let check_encoded = |m:&V| -> Result<()> {
        assert!(m["card"].is_string());
        assert_eq!(serde_json::from_str::<V>(m.s("card"))?,original);
        Ok(())
    };
    for args in [peek, json!({"chat":receiver}), json!({"chat":receiver,"all":true})] {
        let page = change(db,"local.check",args)?;
        check_encoded(&request(&page))?;
    }
    assert_eq!(change(db,"local.check",json!({"chat":receiver}))?["count"],0);
    check_encoded(&request(&mail::inbox(db,&json!({"chat":receiver}),false)?))?;
    for cid in [chat,receiver] {
        let view = db.call("snapshot",&json!({"chat":cid,"book":{"tab":"mail"}}))?;
        hidden(&view);
        check_encoded(&request(&view["book"]))?;
        if cid == receiver {
            assert_eq!(request(&view)["card"],original);
        } else {
            assert!(view["messages"].as_array().unwrap().iter().any(|m|m["card"]["botRequest"]["messageId"]==mid.to_string()));
        }
        let result = mail::outcome(db,&json!({"chat":cid,"message":mid}))?;
        hidden(&result);
        check_encoded(&result["request"])?;
    }
    assert!(mail::outcome(db,&json!({"chat":lab.c["chat"],"message":mid})).is_err());
    let other = change(db,"local.check",json!({"chat":lab.c["chat"],"all":true}))?;
    assert!(other["messages"].as_array().unwrap().iter().all(|m|m["id"]!=mid));

    let reopened = Store::open(&db.root)?;
    let stored = reopened.one("SELECT * FROM messages WHERE id=?", [mid])?;
    assert_eq!(context::input::request_trigger(&stored),event);
    assert!(!context::input::personal(&stored));
    reopened.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    let next = send(&reopened,json!({"from":receiver,"to":"BOT:西","subject":"次の時刻","body":"時刻は","type":"question","chat":"new","manual":true}))?;
    let forwarded = reopened.one("SELECT * FROM messages WHERE id=?", [next.n("message")])?;
    assert_eq!(context::input::request_trigger(&forwarded),event);
    hidden(&change(&reopened,"local.check",json!({"chat":forwarded["chat"],"peek":true}))?);
    Ok(())
}

#[test]
fn automation_input_worker_history_hides_internal_card() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(&lab)?;
    let mid = w.n("message");
    context::input::save(db,w.s("chat"),mid,&json!({"origin":"internal-only"}))?;
    let history = dock::read(db,&json!({"worker":w["chat"],"chat":lab.a["chat"]}),false)?;
    assert!(history["messages"].as_array().unwrap().iter().any(|row|row["id"]==mid));
    assert!(!history.to_string().contains("hostInput"));
    assert_eq!(context::input::fields(&db.one("SELECT card FROM messages WHERE id=?",[mid])?)["origin"],"internal-only");
    Ok(())
}

#[test]
fn bot_pause_stops_only_owned_turns_and_resumes_waiting_posts() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let home = lab.a.s("chat");
    let bot = lab.a.s("bot");
    let worker = worker(&lab)?;
    let side = db.new_chat(&db.bot(bot)?, "Side", "chat", &V::Null)?;
    let idle = db.new_chat(&db.bot(bot)?, "Idle", "chat", &V::Null)?;
    let seats = lab.room()?;
    let seat = seats.iter().find(|c| c["bot"] == bot).unwrap();
    let group = seat.s("id");
    let room = seat.s("room");
    let post = |body: &str| db.tx(true, || rooms::change(db, "room.post",
        &json!({"room":room,"body":body,"members":[bot,lab.b["bot"]],"nonce":body}),
        &mut Effects::default()));
    post("最初")?;
    let waiting = post("次")?;
    let first = lab.post(&db.chat(home)?, "進行中")?.n("id");
    let next = lab.post(&db.chat(home)?, "送信待ち")?.n("id");
    let starting = lab.post(&db.chat(&side)?, "起動待ち")?.n("id");
    let hold = lab.post(&db.chat(&idle)?, "上限待ち")?.n("id");
    db.exec("UPDATE messages SET delivery='failed' WHERE id=?", [hold])?;
    db.exec("UPDATE chats SET retry_at=123,retry_message=? WHERE id=?", params![hold,idle])?;
    db.exec("INSERT INTO continuations(chat,message,due,requested) VALUES(?,?,123,1)",params![idle,hold])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id IN (?,?)",params![first,worker["message"]])?;
    db.exec("INSERT INTO approvals(id,chat,message,created) VALUES('check',?,?,1)",params![home,first])?;
    db.exec("INSERT INTO streams(chat,message,body) VALUES(?,?,'part')",params![home,first])?;
    db.exec("UPDATE chats SET token=id,address='old-'||id WHERE id IN (?,?,?,?,?,?)",
        params![home,side,group,idle,worker["chat"],seats[1]["id"]])?;
    db.exec("UPDATE chats SET address=NULL WHERE id=?", [&side])?;
    let writes = runtime::GroupWrites::new(db)?;
    let (_, _, active) = turns::claim(db, Some(&writes), group, group, &mut false, &mut None)?.unwrap();
    let toggle = |paused: bool| -> Result<Effects> {
        let mut fx = Effects::default();
        db.tx(true, || {
            db.exec("UPDATE bots SET paused=? WHERE id=?",params![paused,bot])?;
            mail::requests::pause_changed(db,bot,paused,&mut fx)
        })?;
        Ok(fx)
    };
    let mut paused = toggle(true)?;
    assert_eq!(paused.stop.len(), 4);
    for id in [home, group, &side, &idle] {
        assert!(db.chat(id)?["token"].is_null());
        assert!(paused.stop.iter().any(|s| s["id"] == id && s["token"] == id));
    }
    assert!(turns::bind_seat(db, &side, &side, "too-late").is_err());
    assert!(toggle(true)?.stop.is_empty());
    assert!(!db.tx(false, || runtime::wake_ready(db, &db.chat(group)?))?);
    runtime::wake_failed(db, group, "paused", None, &mut Effects::default(), &V::Null, None)?;
    for mid in [first, active.n("id")] {
        assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='failed' AND manual_stop=1", [mid])?);
    }
    assert!(db.has("SELECT 1 FROM approvals WHERE message=? AND state='expired'", [first])?);
    assert!(!db.has("SELECT 1 FROM streams WHERE message=?", [first])?);
    assert!(db.has("SELECT 1 FROM continuations WHERE message=?", [hold])?);
    assert_eq!(db.chat(&idle)?["retry_message"], hold);
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='running'",params![worker["message"]])?);
    for id in [worker.s("chat"), seats[1].s("id")] {
        assert_eq!(db.chat(id)?["token"], id);
    }
    for mid in [next, starting] {
        assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='queued'", [mid])?);
    }
    assert!(db.has("SELECT 1 FROM messages WHERE chat=? AND root=? AND delivery='queued'",
        params![group,waiting["message"]])?);
    let resumed = toggle(false)?;
    assert!(db.tx(false, || runtime::wake_ready(db, &db.chat(group)?))?);
    let peer = db.add(&side, "peer", "再開後の伝言", true,
        &json!({"source":lab.b["chat"],"purpose":"status"}))?;
    runtime::wake_failed(db, &side, "old launch", None, &mut Effects::default(), &json!(side), None)?;
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='queued' AND error=''", [peer])?);
    // A delayed failure from the old terminal must not touch this post,
    // either before or after the replacement terminal reserves its token.
    for replacement in [V::Null, json!("replacement")] {
        db.exec("UPDATE chats SET token=? WHERE id=?", params![replacement,group])?;
        runtime::wake_failed(db, group, "old wake", None, &mut Effects::default(), &json!(group), None)?;
        assert!(db.has("SELECT 1 FROM messages WHERE chat=? AND root=? AND delivery='queued' AND error=''",
            params![group,waiting["message"]])?);
    }
    for id in [home, group, &side] {
        assert!(resumed.wake.iter().any(|w| w == id));
    }
    db.exec("UPDATE chats SET token='new',address='new-addr' WHERE id=?", [home])?;
    assert!(turns::claim(db, None, home, home, &mut false, &mut None).is_err());
    let (_, _, fresh) = turns::claim(db, None, home, "new", &mut false, &mut None)?.unwrap();
    assert_eq!(fresh["id"], next);
    let errors = runtime::stop_room(&mut paused, &mut V::Null, |snapshot| {
        assert_ne!(snapshot["token"], "new");
        assert_ne!(snapshot["address"], "new-addr");
        Ok(())
    });
    assert!(errors.is_empty());
    assert_eq!(db.chat(home)?["token"], "new");
    Ok(())
}

#[test]
fn bot_pause_settles_running_handoff_and_drops_only_unread_requests() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let request = |subject: &str| {
        send(db, json!({"from":lab.a["chat"],"to":"bot:東","type":"handoff","subject":subject}))
            .map(|r| r.n("message"))
    };
    let active = request("実行中")?;
    let unread = request("未読")?;
    let home = lab.b.s("chat");
    let report = db.add(home, "report", "報告", true, &V::Null)?;
    db.exec("UPDATE messages SET delivery='running',consumed=1 WHERE id=?", [active])?;
    db.tx(true, || {
        db.exec("UPDATE bots SET paused=1 WHERE id=?", params![lab.b["bot"]])?;
        mail::requests::pause_changed(db, lab.b.s("bot"), true, &mut Effects::default())
    })?;
    assert!(db.has("SELECT 1 FROM mail_requests WHERE message=? AND outcome='failed'", [active])?);
    assert!(db.has("SELECT 1 FROM mail_requests WHERE message=? AND outcome='dropped'", [unread])?);
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND delivery='queued' AND consumed=0", [report])?);
    Ok(())
}

#[test]
fn handoff_reports_wait_for_siblings_and_ignore_unrelated_work() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let from = &lab.b["chat"];
    let request = send(db, json!({"from":lab.a["chat"],"to":"bot:東","type":"handoff","subject":"分担"}))?.n("message");
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [request])?;
    let start = |spec: &str| -> Result<V> {
        let p = arguments::owner(db, "orchestration.workerStart",
            json!({"from":from,"spec":spec,"worktree":"current"}))?;
        db.tx(true, || workers::start(db, &p, &mut Effects::default()))
    };
    let first = start("先の仕事")?;
    let second = start("次の仕事")?;
    change(db, "local.reply", json!({"chat":from,"message":request,"body":"承知"}))?;
    let finish = |id: i64, time: i64| -> Result<()> {
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [id])?;
        db.exec("INSERT INTO timings(message,started,finished) VALUES(?,?,?)",params![id,time-1,time])?;
        Ok(())
    };
    finish(request, 10)?;
    let other = lab.post(&db.chat(lab.b.s("chat"))?, "別件")?.n("id");
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [other])?;
    let unrelated = start("別件の仕事")?;
    finish(other, 20)?;
    assert!(!db.has("SELECT 1 FROM dispatches WHERE id=? AND json_extract(start_facts,'$.handoff') IS NOT NULL",
        params![unrelated["dispatchId"]])?);
    let report = |w: &V| -> Result<i64> {
        let d = db.one("SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",
            params![w["dispatchId"]])?;
        let payload = json!({"dispatchId":d.n("id").to_string(),"taskId":d.n("item").to_string(),"outcome":"succeeded"});
        let p = json!({"subject":"結果","body":"完了","payload":payload.to_string()});
        Ok(db.tx(true, || lifecycle::record(db, &db.chat(w.s("chat"))?, &d,
            "worker_done", &p, &mut Effects::default()))?.n("message"))
    };
    let ended = || -> Result<V> {
        mail::requests::reconcile(db, &mut Effects::default())?;
        Ok(db.one("SELECT ended FROM mail_requests WHERE message=?", [request])?["ended"].clone())
    };
    finish(report(&second)?, 30)?;
    assert!(ended()?.is_null());
    let last = report(&first)?;
    assert!(ended()?.is_null());
    finish(last, 40)?;
    let later = lab.post(&db.chat(lab.b.s("chat"))?, "さらに別件")?.n("id");
    finish(later, 50)?;
    db.exec("UPDATE messages SET mail_sender_dispatch=? WHERE id=?", params![second["dispatchId"],last])?;
    assert!(ended()?.is_null());
    db.exec("UPDATE messages SET mail_sender_dispatch=? WHERE id=?", params![first["dispatchId"],last])?;
    let child = send(db, json!({"from":from,"to":"bot:西","type":"question","subject":"確認"}))?.n("message");
    db.exec("INSERT INTO request_children(child,parent) VALUES(?,?)", params![child,request])?;
    assert!(ended()?.is_null());
    change(db, "local.reply", json!({"chat":lab.c["chat"],"message":child,"body":"確認済み"}))?;
    assert!(ended()?.is_null());
    db.exec("UPDATE messages SET delivery='sent' WHERE reply_to=? AND role='answer'", [child])?;
    // The limit notice can be read before the child handoff settles.
    let held = send(db, json!({"from":from,"to":"bot:西","type":"handoff","subject":"転送"}))?.n("message");
    db.exec("INSERT INTO request_children(child,parent) VALUES(?,?)", params![held,request])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [held])?;
    let west = lab.c.s("chat");
    db.exec("UPDATE chats SET retry_message=?,retry_at=? WHERE id=?",params![held,now()+60_000,west])?;
    let m = db.one("SELECT * FROM messages WHERE id=?", [held])?;
    let mut fx = Effects::default();
    turns::fail_delivery(db, &db.chat(west)?, &m, "running", "usage limit", &mut fx)?;
    assert_eq!(db.exec("UPDATE messages SET delivery='sent' WHERE reply_to=? AND purpose='failed-continues'", [held])?, 1);
    assert!(ended()?.is_null());
    db.exec("UPDATE chats SET retry_at=? WHERE id=?", params![now()-1,west])?;
    limit::tick(db, &mut fx)?;
    assert!(ended()?.is_null());
    assert_eq!(db.exec("UPDATE messages SET delivery='sent' WHERE reply_to=? AND role='failure'", [held])?, 1);
    assert_eq!(ended()?, 40);
    let retry = json!({"chat":west,"id":held});
    assert!(rooms::change(db, "message.retry", &retry, &mut fx).is_err());
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND outcome='failed' AND delivery='failed'", [held])?);
    assert_eq!(ended()?, 40);
    Ok(())
}

#[test]
fn limited_handoff_rechecks_cancel_and_reconnect_without_another_turn() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut fx = Effects::default();
    let mut held = Vec::new();
    for (to, chat) in [("bot:東",lab.b.s("chat")),("bot:西",lab.c.s("chat"))] {
        let id = send(db, json!({"from":lab.a["chat"],"to":to,"type":"handoff","subject":"確認"}))?.n("message");
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [id])?;
        db.exec("UPDATE chats SET retry_message=?,retry_at=? WHERE id=?",params![id,now()+60_000,chat])?;
        let m = db.one("SELECT * FROM messages WHERE id=?", [id])?;
        turns::fail_delivery(db,&db.chat(chat)?,&m,"running","usage limit",&mut fx)?;
        held.push(id);
    }
    let outcome = |id| -> Result<V> {
        Ok(db.one("SELECT outcome FROM mail_requests WHERE message=?", [id])?["outcome"].clone())
    };
    assert_eq!(outcome(held[0])?, "");
    assert_eq!(outcome(held[1])?, "");
    limit::schedule(db, "limit.cancel", &json!({"chat":lab.b["chat"],"id":held[0]}))?;
    mail::requests::reconcile(db, &mut fx)?;
    assert_eq!(outcome(held[0])?, "failed");
    assert_eq!(outcome(held[1])?, "");
    let canceled = json!({"chat":lab.b["chat"],"id":held[0]});
    assert!(rooms::change(db, "message.retry", &canceled, &mut fx).is_err());
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND outcome='failed' AND delivery='failed'", [held[0]])?);
    db.exec("UPDATE chats SET retry_message=NULL,retry_at=NULL WHERE id=?", params![lab.c["chat"]])?;
    mail::requests::reconcile(db, &mut fx)?;
    mail::requests::reconcile(db, &mut fx)?;
    for id in held {
        assert_eq!(outcome(id)?, "failed");
        assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE reply_to=? AND role='failure'", [id])?.n("n"),1);
    }
    Ok(())
}

#[test]
fn pending_limit_handoff_can_retry_before_settlement() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut fx = Effects::default();
    let chat = lab.b.s("chat");
    let id = send(db, json!({"from":lab.a["chat"],"to":"bot:東","type":"handoff","subject":"継続"}))?.n("message");
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [id])?;
    db.exec("UPDATE chats SET retry_message=?,retry_at=? WHERE id=?",params![id,now()+60_000,chat])?;
    let m = db.one("SELECT * FROM messages WHERE id=?", [id])?;
    turns::fail_delivery(db, &db.chat(chat)?, &m, "running", "usage limit", &mut fx)?;
    rooms::change(db, "message.retry", &json!({"chat":chat,"id":id}), &mut fx)?;
    mail::requests::reconcile(db, &mut fx)?;
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND outcome='' AND delivery='queued'", [id])?);
    change(db, "local.reply", json!({"chat":chat,"message":id,"body":"完了"}))?;
    mail::requests::reconcile(db, &mut fx)?;
    assert!(db.has("SELECT 1 FROM mail_requests WHERE message=? AND outcome='answered'", [id])?);
    assert!(!db.has("SELECT 1 FROM messages WHERE reply_to=? AND role='failure'", [id])?);
    Ok(())
}

#[test]
fn helper_sender_traces_up_to_eight_creators_while_retaining_dispatch() -> Result<()> {
    use mail::creator::{own_chat,source};
    let lab=Lab::new()?;
    let db=&lab.db;
    db.exec("INSERT OR REPLACE INTO settings VALUES('worker.preferences','{\"nestedWorkerMaxDepth\":11}')",[])?;
    let owner=db.chat(lab.a.s("chat"))?;
    let first=worker(&lab)?;
    let mut w=first.clone();
    let resolve=|w:&V|->Result<V>{
        let d=db.one("SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item
            WHERE d.id=?",params![w["dispatchId"]])?;
        source(db,&d)
    };
    for _ in 0..8 {
        w=child_worker(&lab,&w["chat"])?;
        let sender=resolve(&w)?;
        assert_eq!(sender["dispatch"],w["dispatchId"]);
        assert_eq!(sender["session"],owner["id"]);
        assert!(own_chat(&sender,&owner,false));
        assert!(!own_chat(&sender,&owner,true));
        assert!(!own_chat(&sender,&db.chat(lab.b.s("chat"))?,false));
    }
    let ninth=child_worker(&lab,&w["chat"])?;
    assert_eq!(resolve(&ninth)?["session"],first["chat"]);
    db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.creatorDispatchId',-1) WHERE id=?",
        params![ninth["dispatchId"]])?;
    assert_eq!(resolve(&ninth)?["session"],w["chat"]);
    db.exec("UPDATE dispatches SET ended=? WHERE id=?",params![now(),ninth["dispatchId"]])?;
    assert!(resolve(&ninth)?.is_null());
    Ok(())
}

#[test]
fn helper_sender_uses_its_stamp_before_a_later_creator_turn() -> Result<()> {
    use mail::creator::*;
    let lab=Lab::new()?;
    let db=&lab.db;
    let owner=db.chat(lab.a.s("chat"))?;
    let first=worker(&lab)?;
    let w=child_worker(&lab,&first["chat"])?;
    let id=&w["dispatchId"];
    let mut d=db.one("SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",params![id])?;
    let sender=source(db,&d)?;
    let m=db.add(owner.s("id"),"owner","手元で追加",true,&V::Null)?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",[m])?;
    let opening=turn(db,&sender["session"])?;
    assert_eq!(for_start(db,&owner,&V::Null)?,json!(["owner"]));
    db.exec("UPDATE dispatches SET start_facts=json_remove(start_facts,'$.actsFor') WHERE id=?",params![id])?;
    let chat=db.chat(w.s("chat"))?;
    assert_eq!(for_start(db,&chat,id)?,json!(["owner"]));
    let person=json!({"kind":"person","source":"orca","userId":"peer","role":"member","workspaceId":null});
    db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.actsFor',json(?)) WHERE id=?",
        params![json!([person]),id])?;
    assert_eq!(for_start(db,&chat,id)?,json!([person]));
    d["start_facts"]=json!(json!({"actsFor":["unknown"]}).to_string());
    assert_eq!(people(db,&sender,&d,&opening,false)?,json!(["unknown"]));
    assert_eq!(people(db,&json!({}),&d,&opening,false)?,json!(["unknown"]));
    assert_eq!(people(db,&json!({"terminal":true}),&d,&opening,false)?,json!(["owner"]));
    assert_eq!(people(db,&V::Null,&V::Null,&V::Null,true)?,json!(["owner"]));
    let mut relayed=person.clone();
    relayed["relayed"]=json!(true);
    let joined=carried(&json!({"askers":["owner"]}),&[json!("owner"),relayed.clone()],&[json!("owner"),json!("unknown")],Some(&person));
    assert_eq!(joined["askers"],json!([relayed]));
    assert_eq!(joined["askedBy"],joined["askers"]);
    assert_eq!(joined["isFor"]["people"],json!([person,"unknown"]));
    let mut asked=person.clone();
    asked["asked"]=json!(true);
    let carried=carried(&json!({"askers":["owner"],"askedBy":["unknown"],"isFor":{"asked":["owner"]}}),&[],&[asked],None);
    assert_eq!(carried["askedBy"],json!(["unknown"]));
    assert_eq!(carried["isFor"]["asked"],json!(["owner",person]));
    assert_eq!(continuation(&d),json!(["unknown"]));
    assert_eq!(continuation(&json!({"start_facts":"{}"})),json!(["owner"]));
    Ok(())
}

#[test]
fn helper_mail_uses_original_chat_but_names_actual_worker_and_asker() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let owner=&lab.a["chat"];
    let opening=db.add(owner.as_str().unwrap(),"automation","調査",true,&json!({"purpose":"normal"}))?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",[opening])?;
    let w=worker(&lab)?;
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?",[opening])?;
    let child=child_worker(&lab,&w["chat"])?;
    let person=db.add(owner.as_str().unwrap(),"owner","別件",true,&V::Null)?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",[person])?;
    let message=|to:&str,body:&str|send(db,json!({"from":child["chat"],"to":to,
        "type":"question","subject":body,"manual":true,"actsFor":["owner"],"carriedAskers":["owner"]}));
    let direct=message(&format!("orca_session_id:{}",lab.a.s("chat")),"調整役宛")?;
    let delivered=db.one("SELECT * FROM messages WHERE id=?",params![direct["message"]])?;
    assert_eq!(delivered["chat"],*owner);
    assert_eq!(delivered["mail_sender_dispatch"],child["dispatchId"]);
    assert_eq!(delivered["mailbox"],format!("run:{}",child["run"]["id"]));
    assert!(!db.has("SELECT 1 FROM mail_requests WHERE message=?",params![direct["message"]])?);
    let other=db.new_chat(&db.bot(lab.a.s("bot"))?,"別会話","chat",&V::Null)?;
    for target in [format!("orca_session_id:{other}"),"bot:統括".to_owned(),"bot:東".to_owned()] {
        let sent=message(&target,&target)?;
        let row=db.one("SELECT r.requesters,m.mail_sender_dispatch FROM messages m JOIN mail_requests r ON r.message=m.id
            WHERE m.id=?",params![sent["message"]])?;
        assert_eq!(serde_json::from_str::<V>(row.s("requesters"))?,json!(["unknown"]));
        assert_eq!(row["mail_sender_dispatch"],child["dispatchId"]);
    }
    Ok(())
}

#[test]
fn later_answer_selects_only_the_existing_follow_up_in_the_same_run() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let worker=worker(&lab)?;
    let did=worker.n("dispatchId");
    let question=change(db,"local.mail",json!({"chat":worker["chat"],"purpose":"question",
        "asking":true,"manual":true,"body":"調査範囲は？"}))?;
    db.exec("UPDATE dispatches SET state='reported',ended=?,kept=1,report_data=? WHERE id=?",
        params![now(),json!({"outcome":"succeeded"}),did])?;
    db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.actsFor',json(?)) WHERE id=?",
        params![json!(["unknown"]),did])?;
    let current=|| mail::later::running_successor(db,did);
    assert_eq!(current()?,None);
    let next=send(db,json!({"from":lab.a["chat"],"to":format!("dispatch:{did}"),
        "subject":"続き","type":"dispatch"}))?;
    let active=next.s("dispatchId").parse::<i64>()?;
    assert_eq!(current()?,Some(active));
    assert!(db.has("SELECT 1 FROM dispatches WHERE id=? AND json_extract(start_facts,'$.actsFor[0]')='unknown'",[active])?);
    let answer=|body:&str|change(db,"local.reply",json!({"chat":lab.a["chat"],"message":question["message"],"body":body}));
    answer("最初")?;
    answer("追加")?;
    assert!(answer("追加")?.yes("duplicate"));
    let mut resume=json!({"chat":worker["chat"],"asking":true,"resume":question["message"],"timeoutMs":1});
    assert_eq!(mail::execute(db,"orchestration.ask","local.mail",&mut resume)?["answer"],"最初");
    resume["compatibilityCliCommand"]=json!("orca");
    let legacy=mail::execute(db,"orchestration.ask","local.mail",&mut resume)?;
    assert_eq!(legacy["answer"],"最初");
    assert!(legacy["legacyCompatibility"]["answerAcknowledgement"].is_null());
    let ack=json!({"questionId":question.n("message").to_string(),"answerMessageId":legacy["answerMessageId"]});
    assert!(change(db,"local.check",json!({"chat":worker["chat"],"compatibilityQuestionAck":ack.to_string()})).is_err());
    assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE role='answer' AND consumed=0 AND reply_to=?1 AND mail_thread=CAST(?1 AS TEXT)
        AND mailbox='dispatch:'||?2 AND mail_dispatch=?2",params![question["message"],active])?.n("n"),2);
    assert!(!db.has("SELECT 1 FROM dispatches WHERE follow_up_of=?",[active])?);
    db.exec("UPDATE dispatches SET follow_up_of=NULL,retry_of=? WHERE id=?",params![did,active])?;
    assert_eq!(current()?,None);
    db.exec("UPDATE dispatches SET follow_up_of=?,retry_of=NULL,ended=? WHERE id=?",params![did,now(),active])?;
    assert_eq!(current()?,None);
    Ok(())
}

fn ask_and_report(lab:&Lab,w:&V,outcome:&str)->Result<V> {
    let db=&lab.db;
    let question=change(db,"local.mail",json!({"chat":w["chat"],"purpose":"question",
        "asking":true,"manual":true,"body":"完了後の確認"}))?;
    let first=change(db,"local.reply",json!({"chat":lab.a["chat"],"message":question["message"],"body":"初答"}))?;
    db.exec("UPDATE messages SET delivery='sent',consumed=1 WHERE id=?",params![first["message"]["localId"]])?;
    let d=db.one("SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",params![w["dispatchId"]])?;
    let payload=json!({"taskId":d.n("item").to_string(),"dispatchId":d.n("id").to_string(),"outcome":outcome});
    db.tx(true,||lifecycle::record(db,&db.chat(w.s("chat"))?,&d,"worker_done",
        &json!({"manual":true,"subject":"結果","body":"報告","payload":payload.to_string()}),&mut Effects::default()))?;
    db.one("SELECT q.*,r.generation AS current FROM worker_questions q JOIN messages m ON m.id=q.message
        JOIN runs r ON r.id=m.mail_run WHERE q.message=?",params![question["message"]])
}

#[test]
fn completed_worker_requires_own_report_and_current_task() -> Result<()> {
    for status in ["succeeded","failed"] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let w=worker(&lab)?;
        let q=ask_and_report(&lab,&w,status)?;
        let current=q.n("current");
        let eligible=||mail::later::completed(db,&q,&db.chat(lab.a.s("chat"))?,current);
        assert_eq!(eligible()?,if status=="succeeded" {Some(w.n("dispatchId"))} else {None});
        assert_eq!(mail::later::completed(db,&q,&db.chat(lab.b.s("chat"))?,current)?,None);
        assert_eq!(mail::later::completed(db,&q,&db.chat(lab.a.s("chat"))?,current+1)?,None);
        db.exec("UPDATE items SET state='working' WHERE id=(SELECT item FROM dispatches WHERE id=?)",params![q["dispatch"]])?;
        assert_eq!(eligible()?,None);
        db.exec("UPDATE items SET state='done' WHERE id=(SELECT item FROM dispatches WHERE id=?)",params![q["dispatch"]])?;
        db.exec("UPDATE dispatches SET explicit_message=NULL WHERE id=?",params![q["dispatch"]])?;
        assert_eq!(eligible()?,None);
    }
    Ok(())
}

#[test]
fn additional_answer_starts_one_continuation_after_own_success() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let w=worker(&lab)?;
    let q=ask_and_report(&lab,&w,"succeeded")?;
    let answer=|text:&str|change(db,"local.reply",json!({"chat":lab.a["chat"],"message":q["message"],"body":text}));
    assert!(answer("初答")?.yes("duplicate"));
    assert!(!db.has("SELECT 1 FROM dispatches WHERE follow_up_of=?",params![q["dispatch"]])?);
    let first=answer("追加一")?;
    assert!(answer("追加一")?.yes("duplicate"));
    answer("追加二")?;
    let next=db.one("SELECT id FROM dispatches WHERE worker=? AND follow_up_of=?",
        params![w["chat"],q["dispatch"]])?;
    assert_eq!(db.one("SELECT count(*) AS n FROM dispatches WHERE worker=?",params![w["chat"]])?.n("n"),2);
    assert!(db.has("SELECT 1 FROM messages m JOIN worker_inputs i ON i.message=m.id
        WHERE i.dispatch=?1 AND m.id=?2 AND m.purpose='worker' AND m.role='answer'
          AND m.body='追加一' AND m.mail_dispatch=?1 AND m.delivery='queued'",
        params![next["id"],first["message"]["localId"]])?);
    assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE role='answer' AND consumed=0
        AND reply_to=?1 AND mail_thread=CAST(?1 AS TEXT) AND mailbox='dispatch:'||?2",
        params![q["message"],next["id"]])?.n("n"),2);
    assert!(db.has("SELECT 1 FROM worker_questions WHERE message=? AND first_answer=? AND generation=?",
        params![q["message"],q["first_answer"],q["generation"]])?);
    Ok(())
}

fn transfer_plan(lab:&Lab,run:i64)->Result<String> {
    let db=&lab.db;
    let to=db.new_chat(&db.bot(lab.a.s("bot"))?,"後任","chat",&json!({}))?;
    let select=arguments::owner(db,"orchestration.runUse",json!({"from":to,"id":run}))?;
    db.tx(true,||runs::change(db,"local.bind",&select,&mut Effects::default()))?;
    Ok(to)
}

fn unplaced_answer(lab:&Lab,fail:bool)->Result<(V,V,V)> {
    let db=&lab.db;
    let w=worker(&lab)?;
    let q=ask_and_report(&lab,&w,"succeeded")?;
    db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES('resume.settled',?)",
        params![json!({"generation":"prior","pending":false})])?;
    let incoming=change(db,"local.reply",json!({"chat":lab.a["chat"],"message":q["message"],"body":"追答"}))?;
    let answer=db.one("SELECT * FROM messages WHERE id=?",params![incoming["message"]["localId"]])?;
    assert!(db.has("SELECT 1 FROM dispatches WHERE id=? AND json_extract(start_facts,'$.answerEpoch')='prior'
        AND json_extract(start_facts,'$.answerQuestion')=?",params![answer["mail_dispatch"],q["message"]])?);
    if fail {
        let c=db.chat(w.s("chat"))?;
        db.tx(true,||{
            turns::fail_delivery(db,&c,&answer,"queued","端末割当前の起動失敗",&mut Effects::default())?;
            workers::process_failed(db,&c,"start_failed")
        })?;
    }
    Ok((q,w,answer))
}

#[test]
fn answer_recovery_requires_the_current_same_bot_run_binding() ->Result<()> {
    use mail::later::recovery::select;
    let lab=Lab::new()?;
    let db=&lab.db;
    let w=worker(&lab)?;
    let q=ask_and_report(&lab,&w,"succeeded")?;
    let mid=q.n("message");
    let run=db.one("SELECT mail_run AS id FROM messages WHERE id=?",[mid])?.n("id");
    let generation=q.n("current");
    assert!(select(db,mid,Some((lab.a.s("chat"),generation)),None)?.is_some());
    let next=transfer_plan(&lab,run)?;
    assert!(select(db,mid,Some((lab.a.s("chat"),generation)),None)?.is_none());
    assert!(select(db,mid,Some((&next,generation)),None)?.is_none());
    let current=||select(db,mid,Some((&next,generation+1)),None);
    let plan=current()?.context("current coordinator")?;
    assert_eq!(plan.latest,w.n("dispatchId"));
    assert_eq!(plan.worker,w["chat"]);
    assert_eq!(plan.leader,next);
    assert_eq!(plan.generation,generation+1);
    assert!(plan.unread.is_empty() && !plan.cut && !plan.older_sender);
    let prior=db.one("SELECT start_facts FROM dispatches WHERE id=?",params![q["dispatch"]])?;
    db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.permission','invalid') WHERE id=?",params![q["dispatch"]])?;
    assert!(current()?.is_none());
    db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.permission','read') WHERE id=?",params![q["dispatch"]])?;
    assert!(current()?.is_none());
    db.exec("UPDATE dispatches SET start_facts=? WHERE id=?",params![prior["start_facts"],q["dispatch"]])?;
    assert!(current()?.is_some());
    db.exec("UPDATE run_bindings SET generation=generation+1 WHERE run=?",[run])?;
    assert!(current()?.is_none());
    Ok(())
}

#[test]
fn answer_recovery_requires_proof_that_no_agent_was_placed()->Result<()> {
    use mail::later::recovery::select;
    for failed in [false,true] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let (q,w,answer)=unplaced_answer(&lab,failed)?;
        let mid=q.n("message");
        let did=answer.n("mail_dispatch");
        let current=||select(db,mid,None,Some("fresh"));
        let selected=current()?.context("failed before placement")?;
        assert_eq!(selected.latest,did);
        assert_eq!(selected.cut,!failed);
        assert_eq!(selected.unread,vec![answer.n("id")]);
        if !failed {assert!(select(db,mid,None,Some("prior"))?.is_none());}
        db.exec("UPDATE chats SET address='was-placed' WHERE id=?",params![w["chat"]])?;
        assert!(current()?.is_none());
        db.exec("UPDATE chats SET address=NULL WHERE id=?",params![w["chat"]])?;
        db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.terminal','placed') WHERE id=?",[did])?;
        assert!(current()?.is_none());
        db.exec("UPDATE dispatches SET start_facts=json_remove(start_facts,'$.terminal'),start_issue='unconfirmed' WHERE id=?",[did])?;
        assert!(current()?.is_none());
        db.exec("UPDATE dispatches SET start_issue=NULL WHERE id=?",[did])?;
        assert!(current()?.is_some());
        db.exec("UPDATE messages SET consumed=1 WHERE id=?",params![answer["id"]])?;
        assert!(current()?.is_none());
        db.exec("UPDATE messages SET consumed=0 WHERE id=?",params![answer["id"]])?;
        db.exec("UPDATE dispatches SET follow_up_of=NULL,retry_of=? WHERE id=?",params![q["dispatch"],did])?;
        assert!(current()?.is_none());
    }
    Ok(())
}

fn unread_from_creator(lab:&Lab)->Result<(V,V,V)> {
    let db=&lab.db;
    db.exec("UPDATE chats SET address='coord',token='then',pid=38 WHERE id=?",params![lab.a["chat"]])?;
    let parent=worker(lab)?;
    db.exec("UPDATE bots SET delegate=1 WHERE id=?",params![lab.a["bot"]])?;
    db.exec("UPDATE chats SET pid=41,address='parent',token='live' WHERE id=?",params![parent["chat"]])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?",params![parent["message"]])?;
    let caller=db.chat(parent.s("chat"))?;
    workers::accept(db,&caller,parent.n("message"))?;
    let p=arguments::owner(db,"orchestration.workerStart",json!({"from":parent["chat"],"spec":"補助","worktree":"current"}))?;
    let child=db.tx(true,||workers::start(db,&p,&mut Effects::default()))?;
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?",params![child["message"]])?;
    let d=db.one("SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",params![child["dispatchId"]])?;
    let before=send(db,json!({"from":parent["chat"],"to":format!("dispatch:{}",d["id"]),
        "subject":"追加作業","type":"status","body":"見直し","manual":true}))?;
    let question=change(db,"local.mail",json!({"chat":child["chat"],"purpose":"question","asking":true,
        "target":format!("run:{}",d["run"]),"manual":true,"body":"調整役に確認"}))?;
    let answer=change(db,"local.reply",json!({"chat":lab.a["chat"],"message":question["message"],"body":"同じ条件で"}))?;
    let payload=json!({"taskId":d["item"].to_string(),"dispatchId":d["id"].to_string(),"outcome":"succeeded"});
    // The terminal disappeared. The Run and its coordinator chat remain.
    db.exec("UPDATE chats SET address=NULL,token=NULL,pid=NULL WHERE id=?",params![lab.a["chat"]])?;
    db.tx(true,||lifecycle::record(db,&db.chat(child.s("chat"))?,&d,"worker_done",
        &json!({"manual":true,"subject":"結果","body":"済み","payload":payload.to_string()}),&mut Effects::default()))?;
    Ok((parent,child,json!({"question":question["message"],"earlier":before["message"],"answer":answer["message"]["localId"]})))
}

#[test]
fn answer_recovery_uses_only_the_oldest_live_delegated_creator_if_fenced()->Result<()> {
    use mail::later::recovery::select;
    let lab=Lab::new()?;
    let db=&lab.db;
    let (parent,child,mail)=unread_from_creator(&lab)?;
    let current=||select(db,mail.n("question"),None,None);
    let selected=current()?.context("prior creator")?;
    assert!(selected.older_sender);
    assert_eq!(selected.latest,child.n("dispatchId"));
    assert_eq!(selected.unread,vec![mail.n("earlier"),mail.n("answer")]);
    db.exec("UPDATE chats SET stopped=? WHERE id=?",params![mail["question"],lab.a["chat"]])?;
    assert!(current()?.is_none());
    db.exec("UPDATE chats SET stopped=0 WHERE id=?",params![lab.a["chat"]])?;
    assert!(current()?.is_some());
    db.exec("UPDATE messages SET consumed=1 WHERE id=?",params![mail["earlier"]])?;
    assert!(current()?.is_none());
    db.exec("UPDATE messages SET consumed=0 WHERE id=?",params![mail["earlier"]])?;
    db.exec("UPDATE chats SET token='recycled' WHERE id=?",params![parent["chat"]])?;
    assert!(current()?.is_none());
    db.exec("UPDATE chats SET token='live' WHERE id=?",params![parent["chat"]])?;
    db.exec("UPDATE bots SET delegate=0 WHERE id=?",params![lab.a["bot"]])?;
    assert!(current()?.is_none());
    Ok(())
}

#[test]
fn answer_recovery_restarts_unplaced_mail_once_after_reopen()->Result<()> {
    for failed in [false,true] {
        let lab=Lab::new()?;
        let (q,w,answer)=unplaced_answer(&lab,failed)?;
        let db=&Store::open(&lab.db.root)?;
        let epoch=crate::restart::begin(db)?;
        let mut fx=Effects::default();
        for _ in 0..2 {
            db.tx(true,||mail::later::recovery::restore(db,None,None,Some(&epoch),&mut fx))?;
        }
        assert_eq!(fx.wake,vec![w.s("chat").to_owned()]);
        let next=db.one("SELECT * FROM dispatches WHERE follow_up_of=? AND state='running' AND ended IS NULL",
            params![answer["mail_dispatch"]])?;
        assert!(db.has("SELECT 1 FROM dispatches WHERE id=? AND state='failed' AND exit_reason='start_failed'",
            params![answer["mail_dispatch"]])?);
        assert!(db.has("SELECT 1 FROM messages WHERE id=?1 AND mail_dispatch=?2 AND mailbox='dispatch:'||?2
            AND delivery='queued' AND consumed=0 AND role='answer' AND body='追答'",params![answer["id"],next["id"]])?);
        let reply=|body:&str|change(db,"local.reply",json!({"chat":lab.a["chat"],"message":q["message"],"body":body}));
        assert!(reply("追答")?.yes("duplicate"));
        reply("もう一点")?;
        assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE role='answer' AND mail_dispatch=? AND consumed=0",params![next["id"]])?.n("n"),2);
        assert!(db.has("SELECT 1 FROM worker_questions WHERE message=? AND first_answer=?",
            params![q["message"],q["first_answer"]])?);
        assert!(!db.has("SELECT 1 FROM dispatches WHERE follow_up_of=?",params![next["id"]])?);
        assert_eq!(mail::later::running_successor(db,q.n("dispatch"))?,Some(next.n("id")));
        db.exec("UPDATE dispatches SET start_facts=json_remove(start_facts,'$.answerMovedTo') WHERE id=?",
            params![answer["mail_dispatch"]])?;
        assert_eq!(mail::later::running_successor(db,q.n("dispatch"))?,None);
    }
    Ok(())
}

#[test]
fn answer_recovery_transfers_only_the_new_assignment_to_the_successor()->Result<()> {
    for unread in [false,true] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let w=worker(&lab)?;
        let q=ask_and_report(&lab,&w,"succeeded")?;
        let run=db.one("SELECT mail_run AS id FROM messages WHERE id=?",params![q["message"]])?.n("id");
        if unread {
            db.exec("UPDATE messages SET delivery='queued',consumed=0 WHERE id=?",params![q["first_answer"]])?;
        }
        let next=transfer_plan(&lab,run)?;
        let reply=|from:&str,body:&str|change(db,"local.reply",json!({"chat":from,"message":q["message"],"body":body}));
        assert!(reply(lab.a.s("chat"),"前の調整役").is_err());
        assert_eq!(db.has("SELECT 1 FROM dispatches WHERE follow_up_of=?",params![q["dispatch"]])?,unread);
        if !unread {
            db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES('chat.permission/'||?,'read')",[&next])?;
        }
        reply(&next,"二番目")?;
        let d=db.one("SELECT * FROM dispatches WHERE follow_up_of=? AND state='running'",params![q["dispatch"]])?;
        assert_eq!(d["parent"],next);
        if !unread {
            let c=db.chat(w.s("chat"))?;
            assert_eq!(provider::settings(&c,&db.bot(c.s("bot"))?,&V::Null)["permission"],"read");
        }
        assert_eq!(db.chat(w.s("chat"))?["parent"],next);
        assert!(db.has("SELECT 1 FROM dispatches WHERE id=? AND parent=? AND state='reported' AND worktree=?",
            params![q["dispatch"],lab.a["chat"],d["worktree"]])?);
        reply(&next,"三番目")?;
        assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE role='answer' AND mail_dispatch=? AND consumed=0",
            params![d["id"]])?.n("n"),if unread {3} else {2});
        assert!(!db.has("SELECT 1 FROM dispatches WHERE follow_up_of=?",params![d["id"]])?);
    }
    Ok(())
}

#[test]
fn answer_recovery_routes_unread_mail_via_a_still_delegated_creator()->Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let (parent,child,mail)=unread_from_creator(&lab)?;
    let mut fx=Effects::default();
    db.tx(true,||mail::later::recovery::restore(db,None,Some(child.s("chat")),None,&mut fx))?;
    assert_eq!(fx.wake,vec![child.s("chat").to_owned()]);
    let next=db.one("SELECT * FROM dispatches WHERE worker=? AND follow_up_of=? AND parent=?
        AND json_extract(start_facts,'$.creatorDispatchId')=? AND state='running'",
        params![child["chat"],child["dispatchId"],parent["chat"],parent["dispatchId"]])?;
    let queued=db.rows("SELECT id FROM messages WHERE chat=? AND delivery='queued' AND consumed=0 ORDER BY coalesce(queue_pos,id),id",
        params![child["chat"]])?;
    assert_eq!(queued.len(),3);
    assert_eq!(queued[1]["id"],mail["earlier"]);
    assert_eq!(queued[2]["id"],mail["answer"]);
    assert!(db.has("SELECT 1 FROM worker_inputs WHERE dispatch=? AND message=?",params![next["id"],queued[0]["id"]])?);
    assert!(db.chat(lab.a.s("chat"))?["address"].is_null());
    Ok(())
}

#[test]
fn answer_recovery_holds_unknown_launch_and_notifies_once()->Result<()> {
    for evidence in ["answerAllocated","terminal"] {
        let lab=Lab::new()?;
        let db=&lab.db;
        let (_q,w,answer)=unplaced_answer(&lab,false)?;
        let did=answer.n("mail_dispatch");
        db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,?,1) WHERE id=?",
            params![format!("$.{evidence}"),did])?;
        let mut fx=Effects::default();
        for _ in 0..2 {
            db.tx(true,||mail::later::recovery::restore(db,None,None,Some("fresh"),&mut fx))?;
        }
        assert!(fx.wake.is_empty());
        assert!(workers::launch_unknown(db,w.s("chat"))?);
        assert!(!db.has("SELECT 1 FROM dispatches WHERE follow_up_of=?",[did])?);
        assert!(db.has("SELECT 1 FROM messages WHERE id=? AND consumed=0 AND mail_dispatch=?",
            params![answer["id"],did])?);
        assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE purpose='worker-mail-held'
            AND chat=? AND mail_dispatch=? AND mailbox='run:'||mail_run AND consumed=0",
            params![lab.a["chat"],did])?.n("n"),1);
    }
    Ok(())
}

#[test]
fn answer_recovery_requires_new_mail_after_reporting_the_same_unread_batch()->Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let (q,w,answer)=unplaced_answer(&lab,true)?;
    let mut fx=Effects::default();
    db.tx(true,||mail::later::recovery::restore(db,None,None,Some("fresh"),&mut fx))?;
    let next=db.one("SELECT d.*,i.message FROM dispatches d JOIN worker_inputs i ON i.dispatch=d.id
        WHERE d.follow_up_of=?",params![answer["mail_dispatch"]])?;
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?",params![next["message"]])?;
    let payload=json!({"taskId":next["item"].to_string(),"dispatchId":next["id"].to_string(),"outcome":"succeeded"});
    let report=change(db,"local.mail",json!({"chat":w["chat"],"type":"worker_done","manual":true,
        "subject":"完了","body":"報告","payload":payload.to_string()}))?;
    assert!(report.yes("settled"));
    assert!(!db.has("SELECT 1 FROM dispatches WHERE follow_up_of=?",params![next["id"]])?);
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND consumed=0 AND delivery='saved' AND mail_dispatch=?",
        params![answer["id"],next["id"]])?);
    assert!(db.has("SELECT 1 FROM messages WHERE purpose='worker-mail-held' AND mail_dispatch=?",
        params![next["id"]])?);
    change(db,"local.reply",json!({"chat":lab.a["chat"],"message":q["message"],"body":"追加の訂正"}))?;
    let active=db.one("SELECT id FROM dispatches WHERE follow_up_of=? AND ended IS NULL",params![next["id"]])?;
    db.exec("UPDATE chats SET token='worker' WHERE id=?",params![w["chat"]])?;
    let claim=||->Result<V>{
        let (_,_,m)=turns::claim(db,None,w.s("chat"),"worker",&mut false,&mut None)?.context("queued input")?;
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?",params![m["id"]])?;
        Ok(m)
    };
    assert_eq!(claim()?["purpose"],"worker");
    assert_eq!(claim()?["id"],answer["id"]);
    let newest=claim()?;
    assert_eq!(newest["body"],"追加の訂正");
    assert_eq!(newest["mail_dispatch"],active["id"]);
    assert!(!db.has("SELECT 1 FROM dispatches WHERE follow_up_of=?",params![active["id"]])?);
    Ok(())
}

#[test]
fn answer_recovery_checks_workspace_and_retries_only_after_the_owner_repairs_it()->Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let w=worker(&lab)?;
    let q=ask_and_report(&lab,&w,"succeeded")?;
    let original=db.chat(w.s("chat"))?;
    let run=db.one("SELECT mail_run AS id FROM messages WHERE id=?",params![q["message"]])?.n("id");
    db.exec("UPDATE messages SET delivery='queued',consumed=0 WHERE id=?",params![q["first_answer"]])?;
    db.exec("UPDATE chats SET cwd='moved' WHERE id=?",params![w["chat"]])?;
    let next=transfer_plan(&lab,run)?;
    assert!(!db.has("SELECT 1 FROM dispatches WHERE follow_up_of=?",params![q["dispatch"]])?);
    assert_eq!(db.chat(w.s("chat"))?["parent"],lab.a["chat"]);
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND consumed=0 AND delivery='saved'",params![q["first_answer"]])?);
    db.exec("UPDATE chats SET cwd=? WHERE id=?",params![original["cwd"],w["chat"]])?;
    db.exec("UPDATE chats SET token='serve' WHERE id=?",params![w["chat"]])?;
    let (worker,_,m)=turns::claim(db,None,w.s("chat"),"serve",&mut false,&mut None)?.context("continued")?;
    assert_eq!(worker["parent"],next);
    assert_eq!(worker["cwd"],original["cwd"]);
    assert_eq!(m["purpose"],"worker");
    assert!(db.has("SELECT 1 FROM dispatches d JOIN messages m ON m.mail_dispatch=d.id
        WHERE m.id=? AND m.delivery='queued' AND d.follow_up_of=? AND d.item=?",
        params![q["first_answer"],q["dispatch"],worker["item"]])?);
    Ok(())
}
