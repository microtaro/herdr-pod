use super::*;

#[test]
fn local_spec_and_remote_selectors() -> Result<()> {
    let flags = |s: &str| {
        worker_cli::parse(
            "worker-start",
            &s.split_whitespace().map(str::to_owned).collect::<Vec<_>>(),
        )
    };
    for bad in [
        "--on west --spec text",
        "--on west --worktree current",
        "--on west --worktree new-child",
        "--on west --worktree new-top-level --repo /tmp",
        "--on west --worktree id:abc --repo id:def",
        "--environment west --spec text",
        "--spec-file - --spec text",
        "--task 1 --spec-file -",
    ] {
        assert!(flags(bad).is_err(), "{bad}");
    }
    let path = env::temp_dir().join(format!("spec-{}", uid()));
    fs::write(&path, [0xff, 0xfe, b'A', 0, b'\n', 0])?;
    let (_, value, _) = flags(&format!(
        "--environment local --spec-file {} --json",
        path.display()
    ))?;
    fs::remove_file(path)?;
    assert_eq!(value, json!({"spec":"A\n"}));
    let (_, remote, _) =
        flags("--on west --worktree new-child --repo id:b --agent codex --spec text")?;
    assert_eq!(remote["on"], "west");
    Ok(())
}

#[test]
fn remote_proposal_admission_and_report() -> Result<()> {
    let root = env::temp_dir().join(format!("remote-start-{}", uid()));
    let db = Store::open(&root.join("origin"))?;
    let dest = Store::open(&root.join("target"))?;
    let a = db.call("bot.save", &json!({"name":"調整"}))?;
    let b = dest.call("bot.save", &json!({"name":"実行"}))?;
    let target = servers::identity(&dest)?;
    db.exec("INSERT INTO pod_servers(id,machine,core,name,cli,created) VALUES(?,'west','w','西','herdr-bots',0)",[&target])?;
    let host = servers::lookup(&db, &target)?;
    db.exec("UPDATE bots SET delegate=1 WHERE id=?", params![a["bot"]])?;
    db.exec(
        "UPDATE chats SET token='live' WHERE id=?",
        params![a["chat"]],
    )?;
    let message = db.add(a.s("chat"), "owner", "調査", false, &V::Null)?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        [message],
    )?;
    let text = format!("調査\n{}\n", "長い依頼の原文".repeat(3900));
    let p = json!({"from":a["chat"],"spec":text,"on":"西","worktree":format!("id:{}",b.s("bot")),
        "agent":"codex","requestId":"once","_delegationMessage":message});
    let start = |input: V| call_owner(&db, "orchestration.workerStart", input);
    let proposal = start(p.clone())?;
    assert_eq!(proposal["state"], "approval_required");
    assert!(start(p.clone())?["mutation"].yes("replayed"));
    let mut changed = p.clone();
    changed["on"] = json!("another");
    assert!(start(changed).is_err());
    assert!(!db.has(
        "SELECT 1 FROM peer_questions UNION ALL SELECT 1 FROM dispatches",
        []
    )?);
    let approve = |opts: V| {
        db.tx(true, || {
            work::change(&db, "worker.start", &opts, None, &mut Effects::default())
        })
    };
    assert!(approve(json!({"request":proposal["request"],"auto":true})).is_err());
    let action = json!({"request":proposal["request"],"expectedParent":a["chat"]});
    db.exec("UPDATE pod_servers SET core='other'", [])?;
    assert!(approve(action.clone()).is_err());
    db.exec("UPDATE pod_servers SET core='w'", [])?;
    let admitted = approve(action.clone())?;
    assert!(approve(action).is_err());
    let q = delivery::claim(&db)?.unwrap();
    assert!(q["started"].is_null());
    let catalog = dest.call("peer.roster", &json!({"includeWithoutHome":true}))?;
    let mut older = catalog.clone();
    older["workerPlacement"] = V::Null;
    assert!(bind_home(&db, &q, &host, &older).is_err());
    let request = bind_home(&db, &q, &host, &catalog)?;
    let accept = |payload: &V| {
        dest.tx(true, || {
            delivery::accept(&dest, payload, &mut Effects::default())
        })
    };
    let mut wrong = request.clone();
    wrong["expectedRoot"] = json!("/another");
    assert!(accept(&wrong).is_err());
    let receipt = accept(&request)?;
    assert_eq!(receipt, accept(&request)?);
    assert_eq!(
        dest.one("SELECT body FROM messages WHERE purpose='worker'", [])?["body"],
        text
    );
    assert_eq!(
        dest.one("SELECT count(*) AS n FROM dispatches", [])?.n("n"),
        1
    );
    delivery::settle(&db, &q, Err(anyhow!("reply lost")))?;
    let reopened = Store::open(&db.root)?;
    reopened.exec("UPDATE peer_questions SET due=0", [])?;
    let probe = delivery::claim(&reopened)?.unwrap();
    assert!(probe["started"].is_number());
    dest.exec(
        "UPDATE dispatches SET state='reported',summary='完了',ended=? WHERE id=?",
        params![now(), receipt["dispatchId"]],
    )?;
    delivery::settle(&reopened, &probe, delivery::status(&dest, &request))?;
    let shown = call_owner(
        &reopened,
        "orchestration.workerShow",
        json!({"dispatch":admitted["dispatchId"],"from":a["chat"]}),
    )?;
    assert_eq!(shown["lastReport"], "完了");
    assert_eq!(shown["dispatch"]["runId"], proposal["runId"]);
    assert!(delivery::claim(&reopened)?.is_none());
    let list = || {
        profile_cli::run(
            &reopened,
            &["work", "list", "--bot", "調整", "--json"].map(String::from),
            None,
        )
    };
    let mut page = operations_cli::run(
        &reopened,
        &["worker-list", "--json"].map(String::from),
        None,
    )?;
    assert_eq!(page["workers"][0]["dispatchId"], admitted["dispatchId"]);
    assert_eq!(page["page"]["limit"], 100);
    peer::observations::observe_with(&reopened, &mut page, |_, p| {
        peer::worker_observations(&dest, &p)
    })?;
    assert_eq!(page["hostErrors"], json!([]));
    assert_eq!(page["workers"][0]["observation"]["state"], "reported");
    peer::observations::observe_with(&reopened, &mut page, |_, _| bail!("offline"))?;
    assert_eq!(page["hostErrors"][0]["error"], "offline");
    assert_eq!(page["workers"][0]["dispatchId"], admitted["dispatchId"]);
    let work = list()?;
    assert_eq!(work["items"][0]["dispatchId"], admitted["dispatchId"]);
    assert_eq!(work["items"][0]["state"], "completed");
    assert_eq!(work["items"][0]["server"], "西");
    assert!(
        call_owner(
            &reopened,
            "bots.work.forget",
            json!({"callerSessionId":a["chat"]})
        )?
        .yes("forgotten")
    );
    assert_eq!(list()?["items"], json!([]));

    // The owner can reserve a direct start. Stop before waking any runtime.
    let mut owner = p.clone();
    owner.as_object_mut().unwrap().remove("_delegationMessage");
    owner["requestId"] = json!("owner");
    let mut owner = arguments::owner(&db, "orchestration.workerStart", owner)?;
    owner["_mutation"] = json!("owner");
    owner["_startReservation"] = json!({"digest":"test"});
    let direct = db.tx(true, || {
        mail::reserve_start(&db, &owner)?;
        let mut out = workers::start(&db, &owner, &mut Effects::default())?;
        mail::commit(&db, &owner, &mut out)?;
        Ok(out)
    })?;
    assert_eq!(direct["state"], "sending");
    assert!(direct.s("dispatchId").starts_with("peer:"));
    assert_eq!(
        mail::lookup(&db, &json!({"request":"owner","chat":a["chat"]}))?["receipt"],
        direct
    );
    drop((db, reopened, dest));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn review_reproposed_task_retains_spec() -> Result<()> {
    let root = env::temp_dir().join(format!("remote-reuse-{}", uid()));
    let db = Store::open(&root)?;
    let a = db.call("bot.save", &json!({"name":"調整"}))?;
    db.exec("INSERT INTO pod_servers(id,machine,core,name,cli,created) VALUES('west','west','w','西','herdr-bots',0)",[])?;
    db.exec("UPDATE bots SET delegate=1 WHERE id=?", params![a["bot"]])?;
    db.exec(
        "UPDATE chats SET token='live' WHERE id=?",
        params![a["chat"]],
    )?;
    let message = db.add(a.s("chat"), "owner", "調査", false, &V::Null)?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        [message],
    )?;
    let spec = format!("調査\n{}\n最後の条件", "長文".repeat(11000));
    let mut p = json!({"from":a["chat"],"spec":spec,"on":"西","worktree":"id:remote",
        "agent":"codex","requestId":"first","_delegationMessage":message});
    let proposal = call_owner(&db, "orchestration.workerStart", p.clone())?;
    db.tx(true, || {
        work::change(
            &db,
            "worker.decline",
            &json!({"request":proposal["request"]}),
            None,
            &mut Effects::default(),
        )
    })?;
    p.as_object_mut().unwrap().remove("spec");
    p["task"] = proposal["taskId"].clone();
    p["requestId"] = json!("again");
    let next = call_owner(&db, "orchestration.workerStart", p)?;
    let accepted = db.tx(true, || {
        work::change(
            &db,
            "worker.start",
            &json!({"request":next["request"]}),
            None,
            &mut Effects::default(),
        )
    })?;
    let q = delivery::claim(&db)?.unwrap();
    let envelope: V = serde_json::from_str(q.s("envelope"))?;
    assert_eq!(q["item"], accepted["item"]);
    assert_eq!(q.n("item").to_string(), proposal.s("taskId"));
    assert!(envelope["body"] == spec, "saved worker spec was truncated");
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn review_remote_repo_rejects_home_takeover() -> Result<()> {
    let root = env::temp_dir().join(format!("remote-home-{}", uid()));
    let db = Store::open(&root.join("pod"))?;
    let a = db.call("bot.save", &json!({"name":"実行"}))?;
    let folder = root.join("other");
    fs::create_dir_all(&folder)?;
    db.exec(
        "UPDATE bots SET project=? WHERE id=?",
        params![root.join("project"), a["bot"]],
    )?;
    db.tx(true, || {
        rooms::change(
            &db,
            "chat.take",
            &json!({"bot":a["bot"],"folder":folder,"home":true}),
            &mut Effects::default(),
        )
    })?;
    for place in ["new-child", "new-top-level"] {
        let req = json!({"kind":"placedWorker","requestId":uid(),"origin":"west","botId":a["bot"],
            "chatSessionId":a["chat"],"expectedRoot":db.root,"expectedEnvironment":servers::identity(&db)?,
            "options":{"agent":"codex","worktree":place,"repo":format!("id:{}",a.s("bot"))},
            "body":"調査","title":"調査"});
        let err = db
            .tx(true, || {
                delivery::accept(&db, &req, &mut Effects::default())
            })
            .unwrap_err();
        assert!(err.to_string().contains("別の作業場所"), "{err}");
    }
    assert!(!db.has(
        "SELECT 1 FROM dispatches UNION ALL SELECT 1 FROM peer_receipts",
        []
    )?);
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}
