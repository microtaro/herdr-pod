//! Exercise durable control decisions without starting hc or a provider.
use super::*;

pub(super) fn remove_worker_tables(db: &Store) -> Result<()> {
    super::item_cases::before_identity(db)?;
    for table in [
        "worker_handoffs",
        "run_bindings",
        "task_origins",
        "mutation_callers",
        "gate_timeouts",
        "approval_reasons",
    ] {
        db.exec(&format!("DROP TABLE {table}"), [])?;
    }
    Ok(())
}

const START: &str = "orchestration.workerStart";

fn launch(db: &Store, input: V) -> Result<V> {
    let p = arguments::owner(db, START, input)?;
    db.tx(true, || workers::start(db, &p, &mut Effects::default()))
}

fn worker(db: &Store, from: &V) -> Result<V> {
    launch(db, json!({"from":from,"spec":"調査","worktree":"current"}))
}

fn assignment(db: &Store, w: &V) -> Result<V> {
    db.one(
        "SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",
        params![w["dispatchId"]],
    )
}

#[test]
fn home_worker_linked_skills() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let root = db.root.join("project");
    let linked = root.join("nested");
    fs::create_dir_all(&linked)?;
    let spec = db.call(
        "project.save",
        &json!({"root":root,"revision":0,"members":[{"path":root}],
            "config":{"disabledSkills":{"hidden":true}}}),
    )?;
    db.call(
        "bot.controls",
        &json!({"bot":bot,"revision":db.bot(bot)?["revision"],
            "updates":{"projectId":spec["id"],"skillProjects":[linked]}}),
    )?;
    let b = db.bot(bot)?;
    let w = worker(db, &lab.a["chat"])?;
    let local = db.chat(w.s("chat"))?;
    let away = db.new_chat(&b, "別の作業先", "chat", &json!({"cwd":root}))?;
    let other = db.chat(worker(db, &json!(away))?.s("chat"))?;
    let peer = peer::change(
        db,
        "peer.accept",
        &json!({"kind":"worker","origin":"other","requestId":"check",
            "botId":bot,"chatSessionId":lab.a["chat"],"title":"調査","body":"確認"}),
        &mut Effects::default(),
    )?;
    let remote = db.chat(peer["observation"].s("worker"))?;
    assert_eq!(local["cwd"], b["home"]);
    assert_eq!(remote["cwd"], b["home"]);
    assert_eq!(other["cwd"], json!(root));
    // The subscription was empty at registration. A Worker can be the
    // first session to encounter new skills on disk.
    for (name, manual) in [("demo", false), ("hidden", false), ("named", true)] {
        let dir = linked.join(".agents/skills").join(name);
        fs::create_dir_all(&dir)?;
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: trigger-{name}\ndisable-model-invocation: {manual}\n---\nPRIVATE_BODY"),
        )?;
    }
    let link = catalog::linked_folder(db,&b).join("skills/demo");
    for chat in [&remote, &other] {
        catalog::refresh_links(db, &b, chat)?;
        assert!(!link.exists());
    }
    let list = |chat: &V| {
        context::linked_skills(db, &b, chat, &json!({"codeWork":"workers"}))
            .map(|(_, text)| text)
            .context("worker skill index")
    };
    let section = list(&local)?;
    assert!(section.contains("担当の仕事に当てはまる"));
    assert!(section.contains("trigger-demo") && section.contains("named"));
    assert!(section.contains("manualOnly") && section.contains("SKILL.md"));
    for omitted in ["trigger-named", "hidden", "PRIVATE_BODY", "スキル名を Worker"] {
        assert!(!section.contains(omitted));
    }
    catalog::refresh_links(db, &b, &local)?;
    assert_eq!(platform::link_target(&link)?, linked.join(".agents/skills/demo"));
    assert_eq!(list(&local)?, section);
    assert!(list(&other)?.is_empty() && list(&remote)?.is_empty());
    Ok(())
}

#[test]
fn home_worker_linked_skills_update() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let w = worker(db, &lab.a["chat"])?;
    db.exec("UPDATE chats SET session='live' WHERE id=?", params![w["chat"]])?;
    let c = db.chat(w.s("chat"))?;
    let message = db.one("SELECT * FROM messages WHERE id=?", params![w["message"]])?;
    let source = db.root.join("explicit");
    let folder = source.join(".claude/skills/example");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("SKILL.md"), "---\nname: example\ndescription: demo\n---\n")?;
    let project = db.call("project.register", &json!({"root":source}))?;
    let select = |ids: V| {
        db.call("bot.controls", &json!({"bot":bot,"revision":db.bot(bot)?["revision"],
            "updates":{"skillProjects":ids}}))
    };
    let turn = || -> Result<String> {
        let b = db.bot(bot)?;
        let mut p = context::Plan::begin(db, &c, "live", None)?;
        p.inputs(db, &b, &c, &message, &mut json!({}))?;
        let text = p.text();
        p.finish(db, &c, &message, false, None, &provider::Edits::default(), &b)?;
        Ok(text)
    };
    assert!(turn()?.is_empty());
    select(json!([project["project"]["id"]]))?;
    assert!(turn()?.contains("example"));
    assert!(turn()?.is_empty());
    select(json!([]))?;
    assert!(turn()?.contains("すべて解除"));
    assert!(turn()?.is_empty());
    Ok(())
}

#[test]
fn fresh_worker_inherits_only_matching_chat_effort() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    db.exec(
        "UPDATE bots SET agent='codex',model='demo',effort='high',permission='standard' WHERE id=?",
        params![lab.a["bot"]],
    )?;
    let bot = db.bot(lab.a.s("bot"))?;
    let from = db.new_chat(&bot, "個別", "chat", &V::Null)?;
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,'read')",
        [format!("chat.permission/{from}")],
    )?;
    for (parent, agent, model, effort, expected) in [
        (Some("low"), None, None, None, "low"),
        (Some("low"), Some("codex"), Some("demo"), None, "low"),
        (Some("low"), None, None, Some("medium"), "medium"),
        (Some("low"), None, Some("other"), None, ""),
        (Some("low"), Some("claude"), Some("demo"), None, ""),
        (Some(""), None, None, None, ""),
        (None, None, None, None, "high"),
    ] {
        db.exec("UPDATE chats SET agent_effort=? WHERE id=?", params![parent, from])?;
        let w = launch(db, json!({"from":from,"spec":"設定の確認","worktree":"current",
            "agent":agent,"model":model,"effort":effort}))?;
        let chat = db.chat(w.s("chat"))?;
        let facts: V = serde_json::from_str(assignment(db, &w)?.s("start_facts"))?;
        let receipt = &facts["options"]["launch"];
        assert_eq!(chat["agent_effort"], expected);
        assert_eq!(chat["model"], model.unwrap_or("demo"));
        assert_eq!(chat["agent"], agent.unwrap_or("codex"));
        assert_eq!(receipt["requested"]["effort"], json!(effort));
        assert_eq!(receipt["effective"]["effort"], json!((!expected.is_empty()).then_some(expected)));
        assert_eq!(provider::settings(&chat, &bot, &V::Null)["permission"], "read");
    }
    assert!(launch(db, json!({"from":from,"spec":"別ホスト","on":"remote"})).is_err());
    Ok(())
}

#[test]
fn explicit_worker_effort_requires_a_resolved_model() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let from = &lab.a["chat"];
    db.exec("UPDATE chats SET agent='codex',model='',agent_effort='low' WHERE id=?",
        params![from])?;
    let reject = |input: V| {
        let err = launch(db, input).unwrap_err();
        assert!(err.to_string().contains("推論量を指定するにはモデル"), "{err}");
    };
    reject(json!({"from":from,"spec":"モデルなし","effort":"medium"}));
    assert!(!db.has("SELECT 1 FROM runs", [])?);
    let first = worker(db, from)?;
    assert_eq!(first["launch"]["effective"]["effort"], "low");
    assert!(first["launch"]["effective"]["model"].is_null());
    db.exec("UPDATE chats SET model='demo' WHERE id=?", params![from])?;
    reject(json!({"from":from,"spec":"別の Agent","agent":"claude","effort":"medium"}));
    let d = assignment(db, &first)?;
    db.exec("UPDATE dispatches SET state='failed',ended=? WHERE id=?", params![now(), d["id"]])?;
    workers::process_failed(db, &db.chat(first.s("chat"))?, "start_failed")?;
    db.exec("UPDATE items SET state='planned' WHERE id=?", params![d["item"]])?;
    let retry = json!({"from":from,"task":d["item"],"retryOf":d["id"],"worktree":"current"});
    let mut explicit = retry.clone();
    explicit["effort"] = json!("high");
    reject(explicit);
    let next = launch(db, retry)?;
    assert!(next["launch"]["requested"]["effort"].is_null());
    assert_eq!(next["launch"]["effective"]["effort"], "low");
    assert!(next["launch"]["effective"]["model"].is_null());
    Ok(())
}

#[test]
fn worker_defaults_preserve_terminal_retry_and_proposal_choices() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let from = &lab.a["chat"];
    let terminal = db.new_chat(&db.bot(lab.a.s("bot"))?, "既存", "chat", &V::Null)?;
    db.exec("UPDATE chats SET agent='codex',model='demo',agent_effort='low' WHERE id=?",
        params![from])?;
    db.exec("UPDATE chats SET agent='codex',model='demo',agent_effort='medium' WHERE id=?",
        params![terminal])?;
    let w = launch(db, json!({"from":from,"spec":"既存端末","terminal":terminal}))?;
    assert_eq!(db.chat(w.s("chat"))?["agent_effort"], "medium");
    let d = assignment(db, &w)?;
    db.exec("UPDATE dispatches SET state='failed',ended=? WHERE id=?", params![now(), d["id"]])?;
    workers::process_failed(db, &db.chat(w.s("chat"))?, "start_failed")?;
    db.exec("UPDATE items SET state='planned' WHERE id=?", params![d["item"]])?;
    let retry = launch(db, json!({"from":from,"task":d["item"],"retryOf":d["id"],"worktree":"current"}))?;
    assert_eq!(db.chat(retry.s("chat"))?["agent_effort"], "medium");

    let mut fx = Effects::default();
    let item = lab.work("item.add", json!({"chat":from,"title":"作業"}), &mut fx)?;
    let p = json!({"item":item["item"],"title":"担当","body":"確認","worktree":"current"});
    let actor = db.chat(lab.a.s("chat"))?;
    let proposal = db.tx(true, || work::change(db, "worker.start", &p, Some(&actor), &mut fx))?;
    db.exec("UPDATE chats SET agent_effort='high' WHERE id=?", params![from])?;
    let approved = lab.work("worker.start", json!({"request":proposal["request"]}), &mut fx)?;
    assert_eq!(db.chat(approved.s("chat"))?["agent_effort"], "low");
    let item = lab.work("item.add", json!({"chat":from,"title":"次の作業"}), &mut fx)?;
    let explicit = lab.work("worker.start", json!({"item":item["item"],"title":"担当",
        "body":"確認","worktree":"current","effort":""}), &mut fx)?;
    assert_eq!(db.chat(explicit.s("chat"))?["agent_effort"], "");
    Ok(())
}

#[test]
fn launch_scope_and_rejection_are_atomic() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let from = &lab.a["chat"];
    for invalid in [
        json!({"spec":"依頼元なし"}),
        json!({"from":from,"spec":"不一致","chat":lab.b["chat"]}),
        json!({"from":from,"spec":"別ホスト","expectedRoot":"/not/the/store"}),
        json!({"from":from,"spec":"別環境","expectedEnvironment":"other"}),
        json!({"from":from,"spec":"呼出元なし","reuse":lab.b["chat"]}),
        json!({"from":from,"spec":"前後の空白","model":" model"}),
        json!({"from":from,"spec":"期限","timeoutMs":2147483647}),
        json!({"from":from,"spec":"親がない","parent":123}),
        json!({"from":from,"spec":"親が不正","parent":"bad"}),
        json!({"from":from,"spec":"依存が不正","deps":{}}),
        json!({"from":from,"spec":"依存が不正","deps":[-1]}),
        json!({"from":from,"spec":"作成者の置換","_creator":lab.b["chat"]}),
        json!({"from":from,"spec":"作成用の指定","worktree":"current","setup":"run"}),
        json!({"from":from,"spec":"重複","task":"11"}),
    ] {
        assert!(launch(db, invalid.clone()).is_err(), "{invalid}");
    }
    assert!(!db.has("SELECT 1 FROM runs", [])?);
    let w = worker(db, from)?;
    let d = assignment(db, &w)?;
    assert_eq!(d["parent"], *from);
    for op in [
        "workerStop",
        "workerShow",
        "workerAbandon",
        "workerRelease",
        "workerRetain",
    ] {
        assert!(
            arguments::owner(
                db,
                &format!("orchestration.{op}"),
                json!({"dispatch":d["id"],"on":"other"})
            )
            .is_err(),
            "{op}"
        );
    }
    assert_eq!(
        db.chat(w.s("chat"))?["cwd"],
        db.chat(lab.a.s("chat"))?["cwd"]
    );
    assert!(
        arguments::owner(
            db,
            "orchestration.workerDockStop",
            json!({"party":lab.b["chat"],"dispatch":d["id"]})
        )
        .is_err()
    );
    assert!(
        arguments::owner(
            db,
            "orchestration.workerDockResult",
            json!({"dispatch":d["id"]})
        )
        .is_err()
    );
    assert!(
        launch(
            db,
            json!({"from":lab.b["chat"],"task":d["item"],"retryOf":d["id"]})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn late_report_and_heartbeat_cannot_replace_a_result() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    let c = db.chat(w.s("chat"))?;
    db.exec(
        "UPDATE dispatches SET ready=? WHERE id=?",
        params![now(), w["dispatchId"]],
    )?;
    let d = assignment(db, &w)?;
    let payload = json!({"dispatchId":d.n("id").to_string(),"taskId":d.n("item").to_string(),"outcome":"failed"});
    let p = json!({"manual":true,"subject":"検算","body":"元の結論","payload":payload.to_string()});
    let send = |kind: &str, params: &V| {
        db.tx(true, || {
            lifecycle::record(
                db,
                &c,
                &assignment(db, &w)?,
                kind,
                params,
                &mut Effects::default(),
            )
        })
    };
    assert!(send("heartbeat", &json!({"payload":"{}"}))?.yes("ignored"));
    let first = send("worker_done", &p)?;
    assert!(first.yes("settled"));
    assert_eq!(send("worker_done", &p)?["message"], first["message"]);
    let mut conflicting = p.clone();
    conflicting["body"] = json!("置き換え");
    assert!(send("worker_done", &conflicting).is_err());
    assert!(send("heartbeat", &p)?.yes("suppressed"));
    let ended = assignment(db, &w)?;
    assert_eq!(ended["summary"], "元の結論");
    assert_eq!(
        db.one(
            "SELECT status FROM task_list WHERE id=?",
            params![d["item"]]
        )?["status"],
        "failed"
    );
    let key = dock::settlement(&ended)?;
    let ack = |rows: V, value: bool| {
        db.tx(true, || {
            local::change(
                db,
                "local.acks",
                &json!({"chat":d["parent"],
        "ack":value,"settlements":rows}),
                &mut Effects::default(),
            )
        })
    };
    let row = json!({"dispatchId":d.n("id").to_string(),"settlement":key});
    assert!(
        ack(
            json!([row,{"dispatchId":"1","settlement":"0","on":"other"}]),
            true
        )
        .is_err()
    );
    assert!(!assignment(db, &w)?.yes("acknowledged"));
    ack(json!([row]), true)?;
    assert!(assignment(db, &w)?.yes("acknowledged"));
    ack(json!([row]), false)?;
    assert!(!assignment(db, &w)?.yes("acknowledged"));
    Ok(())
}

#[test]
fn stopping_one_tree_honors_each_desktop_hold() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    let child = worker(db, &w["chat"])?;
    let keep = |value: &V, enabled: bool| -> Result<V> {
        let d = assignment(db, value)?;
        db.tx(true, || {
            dock::change(
                db,
                "worker.keep",
                &json!({"id":d["id"],"worker":d["worker"],
            "settled":d["settled"],"keep":enabled}),
                &mut Effects::default(),
            )
        })
    };
    keep(&child, true)?;
    keep(&w, true)?;
    let stop = || {
        db.tx(true, || {
            dock::stop_tree(db, w.s("chat"), &mut Effects::default())
        })
    };
    assert!(stop().is_err());
    assert!(assignment(db, &child)?["ended"].is_null());
    keep(&w, false)?;
    let children = stop()?;
    assert_eq!(children[0]["state"], "terminal_kept_open");
    assert!(assignment(db, &w)?["ended"].is_number());
    assert!(assignment(db, &child)?["ended"].is_null());
    Ok(())
}

#[test]
fn current_dock_ages_without_stopping_and_limits_handoffs() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let parent = &lab.a["chat"];
    let w = worker(db, parent)?;
    let other = worker(db, &lab.b["chat"])?;
    let read = || dock::snapshot(db, &json!({"chat":parent,"currentOnly":true}));
    assert_eq!(read()?["elsewhere"], json!([]));
    let mid = db.add(
        lab.b.s("chat"),
        "peer",
        "依頼",
        false,
        &json!({"source":parent,"purpose":"handoff"}),
    )?;
    db.exec("UPDATE messages SET mail_type='handoff' WHERE id=?", [mid])?;
    mail::record_handoff(db, mid, false)?;
    assert_eq!(read()?["elsewhere"], json!([]));
    mail::record_handoff(db, mid, true)?;
    assert_eq!(read()?["elsewhere"][0]["sessionId"], lab.b["chat"]);
    db.exec("DELETE FROM worker_handoffs WHERE message=?", [mid])?;
    assert_eq!(read()?["elsewhere"], json!([]));
    db.exec(
        "UPDATE dispatches SET start_issue='unconfirmed',created=? WHERE id=?",
        params![now() - 3590000, w["dispatchId"]],
    )?;
    assert!(read()?["nextExpiry"].is_number());
    db.exec(
        "UPDATE dispatches SET created=? WHERE id=?",
        params![now() - 3600001, w["dispatchId"]],
    )?;
    assert_eq!(read()?["identities"], json!([]));
    assert_eq!(
        dock::snapshot(db, &json!({"chat":parent}))?["dispatches"][0]["worker"],
        w["chat"]
    );
    assert!(assignment(db, &w)?["ended"].is_null());
    assert!(assignment(db, &other)?["ended"].is_null());
    Ok(())
}

#[test]
fn wrapped_capability_is_denial_only_and_answer_is_bound_to_the_prompt() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    let at = now();
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![w["message"]],
    )?;
    db.exec(
        "INSERT INTO approvals(id,chat,message,description,created,session_option)
        VALUES('worker-test',?,?,?,?,1)",
        params![
            w["chat"],
            w["message"],
            "run dcap_0123456789AB\\nCDEFGHIJKLMNOPQRST",
            at
        ],
    )?;
    let snapshot = db.call("snapshot", &json!({"chat":lab.a["chat"]}))?;
    let request = &snapshot["approvals"][0];
    assert!(request.yes("personOnly"));
    assert!(!request.yes("session_option"));
    assert!(!request.s("description").contains("CDEFGHIJ"));
    let answer = |allow: bool, created: i64| {
        db.test_approval(&json!({"id":"worker-test","allow":allow,
        "expectedParent":lab.a["chat"],"expectedChat":w["chat"],"expectedCreated":created,"expectedMessage":w["message"]}))
    };
    assert!(answer(true, at).is_err());
    assert!(answer(false, at + 1).is_err());
    answer(false, at)?;
    assert!(answer(true, at).is_err());
    Ok(())
}

#[test]
fn cli_launch_and_report_are_scoped_to_the_caller() -> Result<()> {
    let flags = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let (op, params, keep) = worker_cli::parse(
        "worker-start",
        &flags("--from chat --spec 依頼 --item 8 --timeout-ms 100 --keep-open"),
    )?;
    assert_eq!(op, START);
    assert_eq!(params["origin"], "bot-item:8");
    assert_eq!(params["timeoutMs"], 100);
    assert!(keep);
    assert!(worker_cli::parse("worker-start", &flags("--timeout-ms 0")).is_err());
    assert!(worker_cli::parse("worker-start", &flags("--task 1 --task 2")).is_err());
    assert!(worker_cli::parse("worker-done", &["--body".into(), "  ".into()]).is_err());
    let (_, report, _) = worker_cli::parse(
        "send",
        &flags("--type worker_done --dispatch 42 --task 7 --outcome succeeded --body 完了"),
    )?;
    assert!(report.yes("waitForLifecycleSettlement"));
    assert_eq!(
        serde_json::from_str::<V>(report.s("payload"))?,
        json!({"taskId":"7","dispatchId":"42","outcome":"succeeded"})
    );
    let lab = Lab::new()?;
    for op in [
        "orchestration.workerDockStop",
        "orchestration.approvalAnswer",
        "approval.answer",
        "worker.keep",
        "worker.start",
        "gate.resolve",
        "run.use",
        "local.run-stop",
        "local.task",
        "local.mail",
        "orchestration.coordinatorStart",
        "orchestration.coordinatorStop",
        "item.set",
        "peer.stopWorker",
        "orchestration.reset",
    ] {
        assert!(
            call_local(&lab.db, op, json!({}), Some("not.an.owner"))
                .unwrap_err()
                .to_string()
                .contains("所有者"),
            "{op}"
        );
    }
    let c = lab.a.s("chat");
    let nonworker = call_owner(
        &lab.db,
        "orchestration.workerAutoClose",
        json!({"sessionId":c}),
    )?;
    assert_eq!(nonworker["worker"], false);
    assert!(nonworker["autoClose"].is_null());
    Ok(())
}

#[test]
fn run_creator_generation_gate_timeout_and_receipt_scope() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = &lab.b["chat"];
    let create = call_owner(
        db,
        "orchestration.runCreate",
        json!({"objective":"確認","from":a,"requestId":"launch-plan"}),
    )?;
    let rid = &create["run"]["localId"];
    let binding = db.one(
        "SELECT pane,generation FROM run_bindings WHERE run=?",
        params![rid],
    )?;
    assert_eq!(binding["pane"], *a);
    assert_eq!(binding["generation"], 1);
    assert!(create["run"].get("coordinator_pane_key").is_none());
    assert_eq!(create["run"]["consumer_generation"], 1);
    let receipt = |who: &V| {
        call_owner(
            db,
            "orchestration.requestShow",
            json!({"request":"launch-plan","from":who}),
        )
    };
    assert_eq!(receipt(a)?["state"], "completed");
    assert_eq!(receipt(b)?["state"], "absent");
    let add = |who: &V| {
        call_owner(
            db,
            "orchestration.taskCreate",
            json!({"spec":"作業","from":who,"run":rid}),
        )
    };
    let task = add(a)?;
    let id = task.n("item");
    assert_eq!(task["task"]["created_by_pane_key"], *a);
    assert_eq!(task["task"]["created_by_run_generation"], 1);
    let request = || {
        call_owner(
            db,
            "orchestration.gateCreate",
            json!({"task":id,"question":"続行しますか","from":a}),
        )
    };
    let gate = request()?.n("gateId");
    let timeout = |g| {
        lab.work(
            "gate.timeout",
            json!({"gate":g,"run":rid}),
            &mut Effects::default(),
        )
    };
    assert_eq!(timeout(gate)?["gate"]["status"], "timeout");
    let answer = |g| {
        call_owner(
            db,
            "orchestration.gateResolve",
            json!({"id":g,"resolution":"はい","from":a}),
        )
    };
    assert!(answer(gate).is_err());
    let timed = call_owner(
        db,
        "orchestration.gateList",
        json!({"run":rid,"status":"timeout"}),
    )?;
    assert_eq!(timed["count"], 1);
    assert!(timed["gates"][0]["resolution"].is_null());
    let second = request()?.n("gateId");
    answer(second)?;
    assert_eq!(timeout(second)?["gate"]["answer"], "はい");
    let next = call_owner(db, "orchestration.runUse", json!({"id":rid,"from":b}))?;
    assert_eq!(next["previousCoordinator"], *a);
    assert!(add(a).is_err());
    assert_eq!(add(b)?["task"]["created_by_run_generation"], 2);
    let list = call_owner(db, "orchestration.taskList", json!({"run":rid}))?;
    assert_eq!(list["tasks"][0]["created_by_pane_key"], *a);
    assert_eq!(list["tasks"][1]["created_by_pane_key"], *b);
    let legacy = call_owner(
        db,
        "orchestration.taskList",
        json!({"run":"run_legacy_local"}),
    )?;
    assert!(legacy.yes("legacyReadOnly"));
    assert_eq!(legacy["count"], 0);
    Ok(())
}

#[test]
fn coordinator_permission_is_opt_in_once_and_has_a_reason() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![w["message"]],
    )?;
    db.exec(
        "INSERT INTO approvals(id,chat,message,description,created,session_option)
        VALUES('opt-in',?,?,?,?,1)",
        params![w["chat"], w["message"], "調査", now()],
    )?;
    let answer = |chat: &V, reason: &str, session: bool| {
        db.test_approval(&json!({"id":"opt-in","allow":true,
        "chat":chat,"_coordinatorAgent":true,"dispatch":w["dispatchId"],"reason":reason,"forSession":session}))
    };
    assert!(answer(&lab.a["chat"], "調査用", false).is_err());
    assert!(
        workers::set_preferences(
            db,
            &json!({"expectedRoot":"/different","orchestrationCoordinatorApprovalsEnabled":true})
        )
        .is_err()
    );
    workers::set_preferences(
        db,
        &json!({"orchestrationCoordinatorApprovalsEnabled":true}),
    )?;
    assert!(answer(&lab.b["chat"], "調査用", false).is_err());
    assert!(answer(&lab.a["chat"], "調査用", true).is_err());
    assert!(answer(&lab.a["chat"], "  ", false).is_err());
    let result = answer(&lab.a["chat"], "調査用", false)?;
    let sent = db.one(
        "SELECT m.body,m.chat FROM messages m JOIN approval_reasons r ON m.id=r.message
        WHERE r.approval='opt-in' AND m.id=?",
        params![result["reasonMessageId"]],
    )?;
    assert_eq!(sent["body"], "調査用");
    assert_eq!(sent["chat"], w["chat"]);
    Ok(())
}

#[test]
fn migration_keeps_existing_calls_and_only_backfills_direct_handoffs() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = &lab.b["chat"];
    let old = call_owner(
        db,
        "orchestration.runCreate",
        json!({"from":a,"objective":"移行","requestId":"old-plan"}),
    )?;
    let rid = &old["run"]["localId"];
    let mut last = 0;
    for target in [a, b, b] {
        last = db.add(
            target.as_str().unwrap(),
            "peer",
            "旧依頼",
            false,
            &json!({"source":a,"purpose":"handoff"}),
        )?;
        db.exec("UPDATE messages SET mail_type='handoff' WHERE id=?", [last])?;
    }
    remove_worker_tables(db)?;
    db.conn.pragma_update(None, "user_version", 65)?;
    let next = Store::open(&db.root)?;
    assert!(!next.has("PRAGMA foreign_key_check", [])?);
    let links = next.rows("SELECT * FROM worker_handoffs", [])?;
    assert_eq!(links.len(), 1);
    assert_eq!(links[0]["target"], *b);
    assert_eq!(links[0]["message"], last);
    assert_eq!(
        call_owner(&next, "orchestration.runShow", json!({"id":rid}))?["run"]["objective"],
        "移行"
    );
    assert_eq!(
        mail::lookup(&next, &json!({"request":"old-plan"}))?["state"],
        "completed"
    );
    assert_eq!(
        mail::lookup(&next, &json!({"request":"old-plan","chat":b}))?["state"],
        "absent"
    );
    Ok(())
}

#[test]
fn helper_settles_only_its_own_task_and_reports_to_the_active_creator() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let lead = &lab.a["chat"];
    let w = worker(db, lead)?;
    let parent = assignment(db, &w)?;
    let fake = call_owner(
        db,
        "orchestration.taskCreate",
        json!({
            "spec":"親が同じだけの別の仕事","from":lead,"run":parent["run"],"parent":parent["item"]
        }),
    )?;
    assert!(launch(db, json!({"from":w["chat"],"task":fake["item"]})).is_err());
    let child = worker(db, &w["chat"])?;
    let d = assignment(db, &child)?;
    assert_ne!(d["item"], parent["item"]);
    assert_eq!(mail::delivery::receiver(db, &d)?, w.s("chat"));
    let payload = json!({"dispatchId":d.n("id").to_string(),"taskId":d.n("item").to_string(),"outcome":"succeeded"});
    let answer=db.tx(true,||lifecycle::record(db,&db.chat(child.s("chat"))?,&d,"worker_done",
        &json!({"manual":true,"subject":"補助","body":"確認した範囲","payload":payload.to_string()}),&mut Effects::default()))?;
    assert_eq!(answer["recipients"][0], w["chat"]);
    let status = |task: &V| {
        db.one(
            "SELECT status FROM task_list WHERE id=?",
            params![task["item"]],
        )
    };
    assert_eq!(status(&d)?["status"], "completed");
    assert_eq!(status(&parent)?["status"], "dispatched");
    db.exec(
        "UPDATE dispatches SET state='failed',ended=? WHERE id=?",
        params![now(), parent["id"]],
    )?;
    assert_eq!(mail::delivery::receiver(db, &d)?, lab.a.s("chat"));
    Ok(())
}

fn status(db: &Store, item: &V) -> Result<V> {
    Ok(db.one("SELECT status FROM task_list WHERE id=?", params![item])?["status"].clone())
}
fn create_task(db: &Store, from: &V, run: &V) -> Result<V> {
    Ok(call_owner(
        db,
        "orchestration.taskCreate",
        json!({"spec":"未着手","from":from,"run":run}),
    )?["item"]
        .clone())
}

#[test]
fn transferred_worker_authority_results_and_dependencies() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = json!(db.new_chat(&db.bot(lab.a.s("bot"))?, "次の担当", "chat", &json!({}))?);
    let first = worker(db, a)?;
    let run = assignment(db, &first)?["run"].clone();
    let todo = create_task(db, a, &run)?;
    let blocked = create_task(db, a, &run)?;
    db.exec(
        "INSERT INTO deps(item,requires) VALUES(?,?)",
        params![blocked, first["taskId"]],
    )?;
    db.exec(
        "UPDATE items SET task_phase='pending' WHERE id=?",
        params![blocked],
    )?;
    let mut work = vec![first];
    for _ in 0..4 {
        work.push(worker(db, a)?);
    }
    let pre = arguments::owner(db, START, json!({"from":a,"task":todo}))?;
    call_owner(db, "orchestration.runUse", json!({"id":run,"from":b}))?;
    let db = &Store::open(&db.root)?;
    assert!(launch(db, json!({"from":a,"task":todo})).is_err());
    assert!(
        db.tx(true, || workers::start(db, &pre, &mut Effects::default()))
            .is_err()
    );
    launch(db, json!({"from":b,"task":todo}))?;
    for (i, w) in work.iter().enumerate() {
        let d = assignment(db, w)?;
        assert_eq!(d["parent"], b);
        let c = db.chat(w.s("chat"))?;
        let mut fx = Effects::default();
        let expected=db.tx(true,||{
            Ok(match i {
                0|1=>{
                    let outcome=if i==0 {"succeeded"} else {"failed"};
                    let payload=json!({"dispatchId":d.n("id").to_string(),"taskId":d.n("item").to_string(),"outcome":outcome});
                    let out=lifecycle::record(db,&c,&d,"worker_done",&json!({"manual":true,"subject":"報告","body":"原文","payload":payload.to_string()}),&mut fx)?;
                    assert_eq!(out["recipients"][0],b);
                    if i==0 {"completed"}else{"failed"}
                }
                2=>{
                    let m=db.one("SELECT * FROM messages WHERE id=?",params![w["message"]])?;
                    work::report(db,&c,&m,"拒否",true,&mut fx)?;
                    "failed"
                }
                3=>{
                    dock::change(db,"worker.abandon",&json!({"chat":b,"id":d["id"],"worker":c["id"],"settled":d["settled"]}),&mut fx)?;
                    "blocked"
                }
                _=>{
                    dock::stop_tree(db,w.s("chat"),&mut fx)?;
                    "blocked"
                }
            })
        })?;
        assert_eq!(status(db, &d["item"])?, expected, "{i}");
        assert_eq!(
            db.one(
                "SELECT pane FROM task_origins WHERE item=?",
                params![d["item"]]
            )?["pane"],
            *a
        );
    }
    assert_eq!(status(db, &blocked)?, "ready");
    Ok(())
}

#[test]
fn explicit_run_and_automatic_delegation_require_authority() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let before = || {
        db.one("SELECT (SELECT count(*) FROM items) items,(SELECT count(*) FROM dispatches) dispatches,
        (SELECT count(*) FROM runs) runs,(SELECT count(*) FROM chats) chats,(SELECT count(*) FROM messages) messages",[])
    };
    let invalid = |from: &V| -> Result<()> {
        let prior = before()?;
        for bad in ["missing", "run_legacy_local"] {
            assert!(launch(db, json!({"from":from,"run":bad,"spec":"不可"})).is_err());
        }
        assert_eq!(prior, before()?);
        Ok(())
    };
    invalid(a)?;
    let w = worker(db, a)?;
    invalid(a)?;
    invalid(&w["chat"])?;
    let d = assignment(db, &w)?;
    let other = create_task(db, a, &d["run"])?;
    db.exec("UPDATE items SET run=NULL WHERE id=?", params![other])?;
    let prior = before()?;
    for dry in [true, false] {
        for from in [a, &lab.b["chat"]] {
            let p = json!({"from":from,"chat":from,"item":other,"target":lab.c["chat"],"dryRun":dry,"inject":true});
            assert!(
                db.tx(true, || runs::change(
                    db,
                    "local.dispatch",
                    &p,
                    &mut Effects::default()
                ))
                .is_err()
            );
        }
    }
    assert_eq!(before()?, prior);
    db.exec(
        "UPDATE bots SET delegate=1 WHERE id=?",
        params![lab.a["bot"]],
    )?;
    db.exec("UPDATE chats SET token='active' WHERE id=?", params![a])?;
    let c = db.chat(lab.a.s("chat"))?;
    let mid = db.add(c.s("id"), "owner", "開始", true, &V::Null)?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    assert_eq!(worker_cli::automatic_message(db, &c)?, mid);
    for (role, purpose) in [("peer", "question"), ("owner", "task")] {
        db.exec(
            "UPDATE messages SET role=?,purpose=? WHERE id=?",
            params![role, purpose, mid],
        )?;
        assert!(worker_cli::automatic_message(db, &c).is_err());
    }
    db.exec(
        "UPDATE messages SET role='owner',purpose='' WHERE id=?",
        [mid],
    )?;
    db.exec(
        "INSERT INTO workspaces(chat,folder,goal,created,space) VALUES(?,?,?,?,?)",
        params![a, c["cwd"], "引継ぎ", now(), "sample"],
    )?;
    assert!(worker_cli::automatic_message(db, &c).is_err());
    Ok(())
}

#[test]
fn retry_counts_are_local_to_the_chain() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    for retry in [true, false] {
        let previous = worker(db, a)?;
        let d = assignment(db, &previous)?;
        let fail = |w: &V| -> Result<()> {
            db.exec(
                "UPDATE dispatches SET state='failed',ended=? WHERE id=?",
                params![now(), w["dispatchId"]],
            )?;
            workers::process_failed(db, &db.chat(w.s("chat"))?, "start_failed")?;
            db.exec(
                "UPDATE items SET state='planned' WHERE id=?",
                params![w["taskId"]],
            )?;
            Ok(())
        };
        fail(&previous)?;
        assert_eq!(assignment(db, &previous)?["failure_count"], 1);
        let mut p = json!({"from":a,"task":d["item"],"worktree":"current"});
        if retry {
            p["retryOf"] = d["id"].clone();
        }
        let next = launch(db, p)?;
        assert_eq!(
            assignment(db, &next)?["failure_count"],
            if retry { 1 } else { 0 }
        );
        fail(&next)?;
        assert_eq!(
            assignment(db, &next)?["failure_count"],
            if retry { 2 } else { 1 }
        );
    }
    Ok(())
}

#[test]
fn setup_failure_and_unknown_launch_preserve_evidence() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    for accepted_first in [false, true] {
        let mut w = worker(db, &lab.a["chat"])?;
        let cid = w.s("chat").to_owned();
        let mid = w.n("message");
        let accept = || -> Result<()> {
            db.exec(
                "UPDATE dispatches SET ready=? WHERE worker=?",
                params![now(), cid],
            )?;
            setup::notify_failure(db, &cid, mid)
        };
        if accepted_first {
            db.tx(true, accept)?;
        }
        db.tx(true, || {
            db.exec(
                "INSERT INTO workspace_setup(chat,root,script,receipt) VALUES(?,'root','',?)",
                params![cid, json!({"state":"failed"})],
            )?;
            setup::notify_failure(db, &cid, mid)
        })?;
        if !accepted_first {
            w["timeoutMs"] = json!(1);
            workers::readiness(db, &mut w)?;
            assert_eq!(w["failedStage"], "setup");
            db.tx(true, accept)?;
        }
        db.tx(true, || setup::notify_failure(db, &cid, mid))?;
        assert_eq!(db.one("SELECT count(*) AS n FROM messages WHERE source=? AND purpose='status' AND body LIKE '%初期化%'",[&cid])?["n"],1);
        workers::readiness(db, &mut w)?;
        assert_eq!(w["state"], "ready");
    }
    let mut w = worker(db, &lab.a["chat"])?;
    db.exec(
        "UPDATE chats SET token='live' WHERE id=?",
        params![w["chat"]],
    )?;
    db.tx(true, || workers::uncertain_launch(db, w.s("chat"), "old"))?;
    assert!(!workers::launch_unknown(db, w.s("chat"))?);
    db.tx(true, || workers::uncertain_launch(db, w.s("chat"), "live"))?;
    let db = &Store::open(&db.root)?;
    workers::readiness(db, &mut w)?;
    assert_eq!(w["state"], "outcome_unknown");
    assert_eq!(w["failedStage"], "agent_starting");
    assert_eq!(status(db, &w["taskId"])?, "blocked");
    Ok(())
}

#[test]
fn context_dispatch_release_without_terminal_or_injection() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = &lab.b["chat"];
    let run = assignment(db, &worker(db, a)?)?["run"].clone();
    let neighbor = db.add(lab.b.s("chat"), "owner", "別作業", true, &V::Null)?;
    for inject in [true, false] {
        for stop in [true, false] {
            let item = create_task(db, a, &run)?;
            let out = db.tx(true, || {
                runs::change(
                    db,
                    "local.dispatch",
                    &json!({"chat":a,"item":item,"target":b,"inject":inject}),
                    &mut Effects::default(),
                )
            })?;
            let d = &out["dispatch"];
            assert_eq!(d["origin"].is_number(), inject);
            db.exec(
                "INSERT INTO questions(item,origin,prompt,options) VALUES(?,?,'質問','[]')",
                params![item, b],
            )?;
            let change = |chat: &V| {
                db.tx(true, || {
                    let p = json!({"chat":chat,"id":d["id"],"settled":d["settled"]});
                    if stop {
                        dock::stop_context(db, &p)
                    } else {
                        dock::change(db, "worker.abandon", &p, &mut Effects::default())
                    }
                })
            };
            assert!(change(b).is_err());
            let result = change(a)?;
            assert!(result.yes(if stop { "stopped" } else { "abandoned" }));
            assert_eq!(status(db, &item)?, "blocked");
            assert!(!db.has(
                "SELECT 1 FROM questions WHERE item=? AND canceled=0",
                params![item]
            )?);
            assert!(db.has(
                "SELECT 1 FROM messages WHERE id=? AND delivery='queued'",
                [neighbor]
            )?);
            if !stop {
                assert!(change(a)?.yes("alreadySettled"));
            }
        }
    }
    let item = create_task(db, a, &run)?;
    let out = db.tx(true, || {
        runs::change(
            db,
            "local.dispatch",
            &json!({"chat":a,"item":item,"target":b}),
            &mut Effects::default(),
        )
    })?;
    db.exec(
        "UPDATE dispatches SET state='canceled',ended=? WHERE id=?",
        params![now(), out["dispatch"]["id"]],
    )?;
    db.exec(
        "UPDATE items SET state='canceled' WHERE id=?",
        params![item],
    )?;
    let next = launch(
        db,
        json!({"from":a,"task":item,"retryOf":out["dispatch"]["id"],"worktree":"current"}),
    )?;
    assert_eq!(assignment(db, &next)?["retry_of"], out["dispatch"]["id"]);
    Ok(())
}

#[test]
fn gate_expiry_does_not_create_an_owner_reply() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    let d = assignment(db, &w)?;
    let gate = || -> Result<i64> {
        db.exec(
            "INSERT INTO gates(run,task,body,created,requester) VALUES(?,?,'判断',?,?)",
            params![d["run"], d["item"], now(), d["id"]],
        )?;
        Ok(db.last())
    };
    let first = gate()?;
    let second = gate()?;
    lab.work(
        "gate.timeout",
        json!({"gate":first,"run":d["run"]}),
        &mut Effects::default(),
    )?;
    db.exec(
        "UPDATE runs SET state='paused' WHERE id=?",
        params![d["run"]],
    )?;
    db.exec(
        "UPDATE gates SET answer='承認',resolved=? WHERE id=?",
        params![now(), second],
    )?;
    let resume = || {
        db.tx(true, || {
            lifecycle::resume(db, d.n("run"), &mut Effects::default())
        })
    };
    resume()?;
    assert!(!db.has("SELECT 1 FROM messages WHERE purpose='gate'", [])?);
    db.exec(
        "UPDATE runs SET state='active' WHERE id=?",
        params![d["run"]],
    )?;
    resume()?;
    resume()?;
    let replies = db.rows("SELECT body FROM messages WHERE purpose='gate'", [])?;
    assert_eq!(replies.len(), 1);
    assert!(replies[0].s("body").contains("承認"));
    assert!(db.has(
        "SELECT 1 FROM gates WHERE id=? AND responded IS NULL",
        [first]
    )?);
    Ok(())
}

fn queue_close(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<()> {
    db.tx(true, || {
        let result = if op == "worker.release" {
            dock::change(db, op, p, fx)?
        } else {
            local::change(db, op, p, fx)?
        };
        dock::closing::save(db, op, p, fx, &result)?;
        Ok(())
    })
}
fn complete_close(
    db: &Store,
    op: &str,
    p: &V,
    call: impl FnMut(&[&str]) -> Result<V>,
) -> Result<V> {
    let mut fx = Effects::default();
    let mut result = db
        .tx(true, || dock::closing::restore(db, op, p, &mut fx))?
        .context("停止記録がありません")?;
    dock::closing::complete(db, op, p, &mut result, &mut fx, call)?;
    Ok(result)
}
fn fake_terminal(db: &Store, w: &V, handle: &str) -> Result<()> {
    db.exec(
        "UPDATE chats SET token=?,address=? WHERE id=?",
        params![format!("gen-{handle}"), handle, w["chat"]],
    )?;
    Ok(())
}
fn prepare_close(db: &Store, w: &V, method: &str, key: &str) -> Result<V> {
    let d = assignment(db, w)?;
    db.exec("INSERT INTO mutations(request_id,method,params_hash,created,updated) VALUES(?,?,'mock',?,?)",
        params![key,method,now(),now()])?;
    let mut p = arguments::owner(
        db,
        method,
        json!({"party":d["parent"],"dispatch":d["id"],"worker":w["chat"],
        "id":d["id"],"expectedParent":d["parent"],"settled":d["settled"],"requestId":key,
        "expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?}),
    )?;
    p["_mutation"] = json!(key);
    Ok(p)
}

#[test]
fn worker_stop_recovers_each_target_after_commit_or_lost_reply() -> Result<()> {
    for lose_child in [true, false] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let root = worker(db, &lab.a["chat"])?;
        let child = worker(db, &root["chat"])?;
        fake_terminal(db, &root, "parent")?;
        fake_terminal(db, &child, "child")?;
        let op = "local.dockStop";
        let p = prepare_close(db, &root, "orchestration.workerDockStop", "stop-tree")?;
        queue_close(db, op, &p, &mut Effects::default())?;
        let db = &Store::open(&db.root)?;
        assert!(assignment(db, &root)?["ended"].is_null());
        assert!(assignment(db, &child)?["ended"].is_null());
        assert!(db.has(
            "SELECT 1 FROM mutations WHERE request_id='stop-tree' AND receipt IS NULL",
            []
        )?);
        let mut killed = Vec::new();
        let first = complete_close(db, op, &p, |args| {
            let handle = args[1];
            if args[0] == "kill" {
                killed.push(handle.to_owned());
                if (handle == "child") == lose_child {
                    bail!("切断");
                }
                return Ok(V::Null);
            }
            if killed.iter().any(|h| h == handle) {
                return Ok(V::Null);
            }
            let w = if handle == "child" { &child } else { &root };
            Ok(
                json!({"state":"live","labels":{"bots_chat":w["chat"],"bots_run":format!("gen-{handle}")}}),
            )
        })?;
        assert_eq!(killed, vec!["child", "parent"]);
        assert_eq!(first["children"][0]["stopped"], !lose_child);
        assert_eq!(first["stopped"], lose_child);
        let failed = if lose_child { &child } else { &root };
        let closed = if lose_child { &root } else { &child };
        assert_eq!(dock::worker_state(&assignment(db, failed)?), "stop_unknown");
        assert!(assignment(db, failed)?["ended"].is_null());
        assert!(db.chat(failed.s("chat"))?["address"].is_string());
        assert!(assignment(db, closed)?["ended"].is_number());
        assert!(db.chat(closed.s("chat"))?["address"].is_null());
        assert!(db.has(
            "SELECT 1 FROM mutations WHERE request_id='stop-tree' AND receipt IS NULL",
            []
        )?);
        let db = &Store::open(&db.root)?;
        let mut checks = 0;
        let second = complete_close(db, op, &p, |args| {
            checks += 1;
            assert_eq!(args, ["get", if lose_child { "child" } else { "parent" }]);
            Ok(V::Null)
        })?;
        assert_eq!(checks, 1);
        assert!(second.yes("stopped") && second["children"][0].yes("stopped"));
        assert!(db.has(
            "SELECT 1 FROM mutations WHERE request_id='stop-tree' AND receipt IS NOT NULL",
            []
        )?);
        assert!(db.chat(failed.s("chat"))?["address"].is_null());
        assert!(!dock::closing::pending(db, failed.s("chat"))?);
    }
    Ok(())
}

#[test]
fn worker_stop_rechecks_launch_identity_and_durable_request() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    let d = assignment(db, &w)?;
    db.exec(
        "UPDATE chats SET token='new' WHERE id=?",
        params![w["chat"]],
    )?;
    let op = "orchestration.workerDockStop";
    let request = json!({"party":d["parent"],"expectedParent":d["parent"],"dispatch":d["id"],
        "worker":w["chat"],"id":d["id"],"settled":d["settled"],"requestId":"late-stop",
        "expectedEnvironment":servers::identity(db)?,"expectedRoot":db.root});
    let unknown = call_owner(db, op, request.clone())?;
    assert_eq!(unknown["state"], "stop_unknown");
    assert_eq!(unknown["stopped"], false);
    assert!(db.has(
        "SELECT 1 FROM mutations WHERE request_id='late-stop' AND receipt IS NULL",
        []
    )?);
    assert!(db.ready(&db.chat(w.s("chat"))?).is_err());
    let mut p = arguments::owner(db, op, request.clone())?;
    p["_mutation"] = json!("late-stop");
    db.exec(
        "UPDATE chats SET address='late',token='changed' WHERE id=?",
        params![w["chat"]],
    )?;
    let wrong = complete_close(db, "local.dockStop", &p, |_| panic!("別世代"))?;
    assert!(!wrong.yes("stopped"));
    db.exec(
        "UPDATE chats SET token='new' WHERE id=?",
        params![w["chat"]],
    )?;
    let wrong = complete_close(db, "local.dockStop", &p, |args| {
        assert_eq!(args, ["get", "late"]);
        Ok(json!({"state":"live","labels":{"bots_chat":"other","bots_run":"new"}}))
    })?;
    assert!(!wrong.yes("stopped"));
    let mut killed = false;
    let stopped = complete_close(db, "local.dockStop", &p, |args| {
        assert_eq!(args[1], "late");
        if args[0] == "kill" {
            killed = true;
        }
        if killed {
            return Ok(V::Null);
        }
        Ok(json!({"state":"live","labels":{"bots_chat":w["chat"],"bots_run":"new"}}))
    })?;
    assert!(killed && stopped.yes("stopped"));
    let replay = call_owner(db, op, request)?;
    assert!(replay.yes("stopped") && replay["mutation"].yes("replayed"));
    Ok(())
}

#[test]
fn worker_release_keeps_lease_and_restarts_countdown() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    fake_terminal(db, &w, "retained")?;
    let cid = w.s("chat");
    db.exec(
        "UPDATE dispatches SET state='reported',ended=?,kept=1 WHERE worker=?",
        params![now() - 3 * dock::GRACE_MS, cid],
    )?;
    let keep = |value: bool| {
        db.tx(true, || {
            dock::change(
                db,
                "worker.keep",
                &json!({"id":w["dispatchId"],"worker":cid,
        "settled":0,"keep":value}),
                &mut Effects::default(),
            )
        })
    };
    keep(false)?;
    assert!(dock::deadline(db, cid)?.is_none());
    db.exec("UPDATE messages SET delivery='sent' WHERE chat=?", [cid])?;
    keep(true)?;
    let before = now();
    keep(false)?;
    let after = now();
    let due = dock::deadline(db, cid)?.unwrap();
    assert!((before + dock::GRACE_MS..=after + dock::GRACE_MS).contains(&due));
    assert!(!dock::expire(db, cid, "gen-retained")?);
    assert_eq!(dock::deadline(&Store::open(&db.root)?, cid)?, Some(due));
    keep(true)?;
    assert!(dock::deadline(db, cid)?.is_none());
    keep(false)?;
    let op = "worker.release";
    let p = prepare_close(db, &w, "orchestration.workerRelease", "release")?;
    queue_close(db, op, &p, &mut Effects::default())?;
    assert!(dock::deadline(db, cid)?.is_none());
    let unknown = complete_close(db, op, &p, |_| bail!("切断"))?;
    assert_eq!(unknown["state"], "release_unknown");
    assert_eq!(db.chat(cid)?["address"], "retained");
    assert_eq!(db.chat(cid)?["token"], "gen-retained");
    db.exec("UPDATE dispatches SET kept=1 WHERE worker=?", [cid])?;
    assert!(!complete_close(db, op, &p, |_| panic!("保持中"))?.yes("released"));
    db.exec("UPDATE dispatches SET kept=0 WHERE worker=?", [cid])?;
    db.exec("UPDATE messages SET delivery='running' WHERE chat=?", [cid])?;
    assert!(!complete_close(db, op, &p, |_| panic!("実行中"))?.yes("released"));
    db.exec("UPDATE messages SET delivery='sent' WHERE chat=?", [cid])?;
    assert!(complete_close(db, op, &p, |_| Ok(V::Null))?.yes("released"));
    assert!(db.chat(cid)?["address"].is_null());
    Ok(())
}

#[test]
fn active_worker_is_visible_beyond_global_snapshot_limit() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    let other = worker(db, &lab.b["chat"])?;
    db.exec(
        "UPDATE dispatches SET ended=?,state='reported',release_at=? WHERE worker=?",
        params![now(), now() + dock::GRACE_MS, w["chat"]],
    )?;
    db.exec(
        "WITH RECURSIVE nums(i) AS(VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i<205)
        INSERT INTO dispatches(item,worker,parent,state,created,ended)
        SELECT ?1,?2,?3,'reported',?4,?4 FROM nums",
        params![other["taskId"], other["chat"], lab.b["chat"], now()],
    )?;
    let snap = db.call("snapshot", &json!({"chat":w["chat"]}))?;
    assert!(
        snap["dispatches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == w["dispatchId"] && d["release_at"].is_number())
    );
    let book = dock::snapshot(db, &json!({"chat":lab.b["chat"],"all":true}))?;
    assert_eq!(book["dispatches"].as_array().unwrap().len(), 50);
    let next = dock::snapshot(
        db,
        &json!({"chat":lab.b["chat"],"all":true,"before":book["next"]}),
    )?;
    assert!(next["dispatches"][0].n("id") < book.n("next"));
    Ok(())
}

#[test]
fn public_run_views_and_replays_hide_private_bindings() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let create = json!({"from":a,"objective":"公開列","requestId":"columns"});
    let initial = call_owner(db, "orchestration.runCreate", create.clone())?;
    let run = &initial["run"]["id"];
    db.exec("UPDATE mutations SET receipt=json_set(receipt,'$.run.coordinator_pane_key','hidden','$.run.coordinator_orca_session_id','hidden') WHERE request_id='columns'",[])?;
    for (method, data) in [
        ("runCreate", create),
        ("requestShow", json!({"from":a,"request":"columns"})),
        ("runShow", json!({"id":run})),
        ("runList", json!({"from":a})),
        ("runCurrent", json!({"from":a})),
        ("runUse", json!({"from":a,"id":run})),
    ] {
        let view = call_owner(db, &format!("orchestration.{method}"), data)?;
        for name in ["coordinator_pane_key", "coordinator_orca_session_id"] {
            assert!(!view.to_string().contains(name), "{method} {name}");
        }
        assert!(
            view.to_string().contains("consumer_generation"),
            "{method} {view}"
        );
    }
    Ok(())
}

fn running_worker(db: &Store, from: &V) -> Result<V> {
    let w = worker(db, from)?;
    fake_terminal(db, &w, "pane")?;
    db.exec(
        "UPDATE dispatches SET ready=? WHERE id=?",
        params![now(), w["dispatchId"]],
    )?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![w["message"]],
    )?;
    Ok(w)
}

#[test]
fn stopping_worker_fences_turn_and_exit_failures() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = running_worker(db, &lab.a["chat"])?;
    let d = assignment(db, &w)?;
    let c = db.chat(w.s("chat"))?;
    let m = db.one("SELECT * FROM messages WHERE id=?", params![w["message"]])?;
    let op = "local.dockStop";
    let p = prepare_close(db, &w, "orchestration.workerDockStop", "active-stop")?;
    let mut fx = Effects::default();
    queue_close(db, op, &p, &mut fx)?;
    assert_eq!(status(db, &d["item"])?, "blocked");
    let abandon = |db: &Store| {
        db.tx(true, || {
            dock::change(db, "worker.abandon", &p, &mut Effects::default())
        })
    };
    assert!(abandon(db).is_err());
    drop(fx);
    let db = &Store::open(&db.root)?;
    let mut effects = Effects::default();
    db.tx(true, || {
        turns::fail_delivery(db, &c, &m, "running", "停止中の通知", &mut effects)?;
        work::report(db, &c, &m, "通常出力", false, &mut effects)?;
        assert_eq!(
            runtime::interrupted(
                db,
                &c,
                Some(&json!({"state":"finished","reason":"killed"})),
                &mut effects
            )?,
            0
        );
        workers::process_failed(db, &c, "start_failed")
    })?;
    assert!(effects.wake.is_empty());
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='running'",
        params![w["message"]]
    )?);
    assert!(!db.has(
        "SELECT 1 FROM messages WHERE source=? AND role='failure'",
        params![c["id"]]
    )?);
    let live = assignment(db, &w)?;
    assert_eq!(live["settled"], d["settled"]);
    assert!(live["ended"].is_null());
    assert_eq!(live["failure_count"], 0);
    assert_eq!(db.chat(w.s("chat"))?["address"], c["address"]);
    let out = complete_close(db, op, &p, |args| {
        assert_eq!(args, ["get", "pane"]);
        Ok(V::Null)
    })?;
    assert!(out.yes("stopped"));
    assert_eq!(assignment(db, &w)?["state"], "stopped");
    Ok(())
}

#[test]
fn stranded_stop_revokes_approval_and_permits_only_abandon() -> Result<()> {
    for lost_reply in [true, false] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let w = running_worker(db, &lab.a["chat"])?;
        let d = assignment(db, &w)?;
        let p = prepare_close(db, &w, "orchestration.workerDockStop", "abandon-stop")?;
        let op = "local.dockStop";
        db.exec(
            "INSERT INTO approvals(id,chat,message,description,created) VALUES('held',?,?,?,?)",
            params![w["chat"], w["message"], "承認", now()],
        )?;
        db.exec(
            "INSERT INTO questions(item,origin,prompt,options) VALUES(?,?,'質問','[]')",
            params![d["item"], w["chat"]],
        )?;
        db.exec("INSERT INTO gates(run,task,body,created,requester,answer) VALUES(?,?,'判断',?,?,'回答')",
            params![d["run"],d["item"],now(),d["id"]])?;
        queue_close(db, op, &p, &mut Effects::default())?;
        if lost_reply {
            assert!(!complete_close(db, op, &p, |_| bail!("接続が切れました"))?.yes("stopped"));
        }
        let db = &Store::open(&db.root)?;
        let cid = w.s("chat");
        assert!(db.has(
            "SELECT 1 FROM approvals WHERE id='held' AND state='expired'",
            []
        )?);
        assert!(
            db.test_approval(&json!({"id":"held","allow":true}))
                .is_err()
        );
        assert!(db.has(
            "SELECT 1 FROM questions WHERE origin=? AND canceled=1",
            [cid]
        )?);
        assert_eq!(status(db, &d["item"])?, "blocked");
        db.tx(true, || {
            lifecycle::resume(db, d.n("run"), &mut Effects::default())
        })?;
        assert!(!db.has("SELECT 1 FROM gates WHERE responded IS NOT NULL", [])?);
        for method in ["stop", "chat.close"] {
            assert!(db.call(method, &json!({"chat":cid})).is_err());
        }
        assert_eq!(db.chat(cid)?["address"], "pane");
        let ab = call_owner(
            db,
            "orchestration.workerAbandon",
            json!({"dispatch":d["id"],"from":d["parent"]}),
        )?;
        assert!(ab.yes("abandoned"));
        let row = assignment(db, &w)?;
        assert_eq!(row["state"], "abandoned");
        assert!(!dock::closing::pending(db, cid)?);
        if lost_reply {
            assert!(row.s("start_facts").contains("接続が切れました"));
        }
        assert_eq!(db.chat(cid)?["kind"], "chat");
        assert!(!complete_close(db, op, &p, |_| panic!("放棄後の端末照会"))?.yes("stopped"));
        assert_eq!(db.chat(cid)?["address"], "pane");
    }
    Ok(())
}

#[test]
fn generic_worker_controls_respect_owner_holds_and_scope() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = worker(db, &lab.a["chat"])?;
    let child = worker(db, &root["chat"])?;
    let keep = |w: &V, keep: bool| {
        db.tx(true, || {
            dock::change(
                db,
                "worker.keep",
                &json!({"id":w["dispatchId"],"worker":w["chat"],"keep":keep,"settled":0}),
                &mut Effects::default(),
            )
        })
    };
    keep(&child, true)?;
    keep(&root, true)?;
    assert!(
        call_local(
            db,
            "stop",
            json!({"chat":lab.b["chat"]}),
            Some("agent.token")
        )
        .is_err()
    );
    let base = json!({"chat":root["chat"]});
    assert!(db.call("stop", &base).is_err());
    assert!(
        db.call("chat.close", &json!({"chat":child["chat"]}))
            .is_err()
    );
    assert_eq!(status(db, &root["taskId"])?, "dispatched");
    keep(&root, false)?;
    for (field, value) in [
        ("expectedEnvironment", json!("another")),
        ("expectedRoot", json!("/other")),
        ("expectedParent", lab.b["chat"].clone()),
        ("settled", json!(99)),
    ] {
        let mut p = base.clone();
        p[field] = value;
        assert!(db.call("stop", &p).is_err());
    }
    let out = db.call("stop", &base)?;
    assert!(out.yes("stopped"));
    assert_eq!(out["children"][0]["state"], "terminal_kept_open");
    assert_eq!(assignment(db, &root)?["state"], "stopped");
    assert!(assignment(db, &child)?["ended"].is_null());
    assert_eq!(status(db, &child["taskId"])?, "dispatched");
    Ok(())
}

#[test]
fn worker_proposal_rechecks_the_original_message_before_automatic_start() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    db.exec(
        "UPDATE bots SET delegate=1 WHERE id=?",
        params![lab.a["bot"]],
    )?;
    for purpose in ["task", ""] {
        let mut actor = db.chat(lab.a.s("chat"))?;
        let mid = db.add(
            actor.s("id"),
            "owner",
            "調査",
            true,
            &json!({"purpose":purpose}),
        )?;
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
        actor["origin"] = json!(mid);
        actor["author"] = json!("owner");
        let mut fx = Effects::default();
        let item = lab.work("item.add", json!({"chat":a,"title":"自分の作業"}), &mut fx)?;
        let p = json!({"item":item["item"],"title":"担当","body":"確認","worktree":"current"});
        let proposed = db.tx(true, || {
            work::change(db, "worker.start", &p, Some(&actor), &mut fx)
        })?;
        assert_eq!(proposed["auto"], purpose.is_empty());
        assert_eq!(fx.launch.is_empty(), !purpose.is_empty());
        db.exec(
            "UPDATE messages SET delivery='sent',purpose='task' WHERE id=?",
            [mid],
        )?;
        let rid = &proposed["request"];
        assert!(
            lab.work("worker.start", json!({"request":rid,"auto":true}), &mut fx)
                .is_err()
        );
        assert!(db.has(
            "SELECT 1 FROM requests WHERE id=? AND state='open'",
            params![rid]
        )?);
        let accepted = lab.work("worker.start", json!({"request":rid}), &mut fx)?;
        assert_eq!(assignment(db, &accepted)?["parent"], *a);
    }
    Ok(())
}

fn finish_report(db: &Store, w: &V, outcome: &str) -> Result<V> {
    let d = assignment(db, w)?;
    let payload = json!({"taskId":d.n("item").to_string(),"dispatchId":d.n("id").to_string(),"outcome":outcome});
    let p = json!({"manual":true,"subject":"結果","body":"原文","payload":payload.to_string()});
    db.tx(true, || {
        lifecycle::record(
            db,
            &db.chat(w.s("chat"))?,
            &d,
            "worker_done",
            &p,
            &mut Effects::default(),
        )
    })
}

#[test]
fn current_coordinator_retries_prior_and_context_dispatches() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let b = json!(db.new_chat(&db.bot(lab.a.s("bot"))?, "引継ぎ", "chat", &json!({}))?);
    let w = worker(db, a)?;
    let d = assignment(db, &w)?;
    db.exec(
        "UPDATE dispatches SET failure_count=1 WHERE id=?",
        params![d["id"]],
    )?;
    finish_report(db, &w, "failed")?;
    call_owner(db, "orchestration.runUse", json!({"id":d["run"],"from":b}))?;
    let retry = |from: &V, item: &V, dispatch: &V| {
        launch(
            db,
            json!({"from":from,"task":item,"retryOf":dispatch,"worktree":"current"}),
        )
    };
    assert!(retry(a, &d["item"], &d["id"]).is_err());
    let next = retry(&b, &d["item"], &d["id"])?;
    assert_eq!(assignment(db, &w)?["parent"], *a);
    let second = assignment(db, &next)?;
    assert_eq!(second["parent"], b);
    assert_eq!(second["retry_of"], d["id"]);
    assert_eq!(second["failure_count"], 1);
    assert!(retry(&b, &d["item"], &d["id"]).is_err());
    for op in ["orchestration.workerAbandon", "orchestration.workerStop"] {
        let item = create_task(db, &b, &d["run"])?;
        let context = call_owner(
            db,
            "orchestration.dispatch",
            json!({"from":b,"task":item,"to":lab.c["chat"],"run":d["run"]}),
        )?;
        let did = &context["dispatch"]["id"];
        call_owner(db, op, json!({"from":b,"dispatch":did}))?;
        assert_eq!(status(db, &item)?, "blocked");
        let next = retry(&b, &item, did)?;
        assert_eq!(
            assignment(db, &next)?.n("retry_of").to_string(),
            did.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| did.to_string())
        );
        assert!(retry(&b, &item, did).is_err());
    }
    Ok(())
}

#[test]
fn report_before_late_acceptance_settles_only_its_unconfirmed_task() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let from = &lab.a["chat"];
    for outcome in ["succeeded", "failed", "held"] {
        let w = worker(db, from)?;
        let d = assignment(db, &w)?;
        let target = create_task(db, from, &d["run"])?;
        db.exec(
            "INSERT INTO deps(item,requires) VALUES(?,?)",
            params![target, d["item"]],
        )?;
        db.exec(
            "UPDATE items SET task_phase='pending' WHERE id=?",
            params![target],
        )?;
        db.exec(
            "UPDATE dispatches SET start_issue='unconfirmed' WHERE id=?",
            params![d["id"]],
        )?;
        workers::mark_unconfirmed(db, d.n("id"))?;
        assert_eq!(status(db, &d["item"])?, "blocked");
        if outcome == "held" {
            db.exec(
                "UPDATE items SET reason='本人が保留' WHERE id=?",
                params![d["item"]],
            )?;
            assert!(finish_report(db, &w, "succeeded").is_err());
            assert!(assignment(db, &w)?["ended"].is_null());
            assert!(!db.has(
                "SELECT 1 FROM messages WHERE mail_dispatch=? AND mail_type='worker_done'",
                params![d["id"]]
            )?);
            continue;
        }
        let answer = finish_report(db, &w, outcome)?;
        assert!(answer.yes("settled"));
        assert!(!db.tx(true,||workers::accept(db,&db.chat(w.s("chat"))?,w.n("message")))?);
        assert!(assignment(db,&w)?["ready"].is_number());
        assert_eq!(
            answer["message"],
            finish_report(db, &w, outcome)?["message"]
        );
        assert_eq!(
            status(db, &d["item"])?,
            if outcome == "failed" {
                "failed"
            } else {
                "completed"
            }
        );
        assert_eq!(
            status(db, &target)?,
            if outcome == "failed" {
                "pending"
            } else {
                "ready"
            }
        );
        assert_eq!(
            assignment(db, &w)?["state"],
            if outcome == "failed" {
                "failed"
            } else {
                "reported"
            }
        );
        assert!(assignment(db, &w)?["start_issue"].is_null());
    }
    Ok(())
}

#[test]
fn settled_direct_chat_keeps_the_original_receipt() -> Result<()> {
    for outcome in ["failed", "succeeded"] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let from = &lab.a["chat"];
        let w = running_worker(db, from)?;
        let cid = w.s("chat");
        let d = assignment(db, &w)?;
        let target = create_task(db, from, &d["run"])?;
        db.exec(
            "INSERT INTO deps(item,requires) VALUES(?,?)",
            params![target, d["item"]],
        )?;
        db.exec(
            "UPDATE items SET task_phase='pending' WHERE id=?",
            params![target],
        )?;
        let receipt = finish_report(db, &w, outcome)?;
        db.exec(
            "UPDATE messages SET delivery='sent' WHERE id=?",
            params![w["message"]],
        )?;
        let mut fx = Effects::default();
        let key = assignment(db, &w)?;
        let p = json!({"chat":from,"worker":cid,"id":d["id"],"settled":key["settled"],"ack":true,"keep":true});
        dock::change(db, "worker.keep", &p, &mut fx)?;
        dock::change(db, "worker.ack", &p, &mut fx)?;
        let read = |db: &Store| {
            call_owner(
                db,
                "orchestration.workerDockResult",
                json!({"party":from,"dispatch":d["id"]}),
            )
        };
        let before = read(db)?;
        assert_eq!(before["body"], "原文");
        assert_eq!(before["outcome"], outcome);
        assert!(before.yes("acknowledged"));
        let follow = db.tx(true, || {
            rooms::change(
                db,
                "chat.send",
                &json!({"chat":cid,"body":"別の発言"}),
                &mut fx,
            )
        })?;
        let (c, _, m) = turns::claim(db, None, cid, "gen-pane", &mut false, &mut None)?
            .context("追記が届きません")?;
        assert_eq!(m["id"], follow["message"]);
        assert_eq!(read(db)?, before);
        if outcome == "failed" {
            db.tx(true, || {
                turns::fail_delivery(db, &c, &m, "running", "後続の失敗", &mut fx)
            })?;
        } else {
            db.exec(
                "UPDATE messages SET delivery='sent' WHERE id=?",
                params![m["id"]],
            )?;
            db.tx(true, || {
                work::report(db, &c, &m, "後続の応答", false, &mut fx)
            })?;
        }
        let reopened = Store::open(&db.root)?;
        let db = &reopened;
        assert_eq!(read(db)?, before);
        assert_eq!(
            status(db, &target)?,
            if outcome == "failed" {
                "pending"
            } else {
                "ready"
            }
        );
        assert_eq!(
            status(db, &d["item"])?,
            if outcome == "failed" {
                "failed"
            } else {
                "completed"
            }
        );
        assert!(workers::rest::deadline(db, cid)?.is_none());
        let dup = finish_report(db, &w, outcome)?;
        assert!(dup.yes("duplicate"));
        assert_eq!(dup["message"], receipt["message"]);
        assert!(
            finish_report(
                db,
                &w,
                if outcome == "failed" {
                    "succeeded"
                } else {
                    "failed"
                }
            )
            .is_err()
        );
        assert_eq!(read(db)?, before);
    }
    Ok(())
}

#[test]
fn coordinator_retries_a_helpers_dedicated_task_after_parent_exit() -> Result<()> {
    for transferred in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let a = &lab.a["chat"];
        let b = json!(db.new_chat(&db.bot(lab.a.s("bot"))?, "引継ぎ", "chat", &json!({}))?);
        let p = worker(db, a)?;
        let parent = assignment(db, &p)?;
        let h = worker(db, &p["chat"])?;
        let helper = assignment(db, &h)?;
        assert_ne!(parent["item"], helper["item"]);
        assert_eq!(helper.n("depth"), 2);
        db.exec(
            "UPDATE dispatches SET failure_count=1 WHERE id=?",
            params![helper["id"]],
        )?;
        assert_eq!(finish_report(db, &h, "failed")?["recipients"][0], p["chat"]);
        let prior = assignment(db, &h)?;
        let retry = |from: &V, run: &V| {
            launch(
                db,
                json!({"from":from,"run":run,"task":helper["item"],"retryOf":helper["id"],"worktree":"current"}),
            )
        };
        let sibling = worker(db, a)?;
        assert!(retry(&sibling["chat"], &helper["run"]).is_err());
        finish_report(db, &sibling, "succeeded")?;
        let owner = if transferred {
            call_owner(
                db,
                "orchestration.workerAbandon",
                json!({"from":a,"dispatch":parent["id"]}),
            )?;
            call_owner(
                db,
                "orchestration.runUse",
                json!({"from":b,"id":helper["run"]}),
            )?;
            assert!(retry(a, &helper["run"]).is_err());
            &b
        } else {
            finish_report(db, &p, "succeeded")?;
            a
        };
        assert!(retry(&p["chat"], &helper["run"]).is_err());
        assert!(retry(owner, &json!(helper.n("run") + 1)).is_err());
        let next = retry(owner, &helper["run"])?;
        assert!(retry(owner, &helper["run"]).is_err());
        let reopened = Store::open(&db.root)?;
        assert_eq!(assignment(&reopened, &h)?, prior);
        let now = assignment(&reopened, &next)?;
        assert_eq!(now["retry_of"], helper["id"]);
        assert_eq!(now["failure_count"], 1);
        assert_eq!(now["parent"], *owner);
        assert_eq!(now["depth"], 1);
        assert_eq!(
            finish_report(&reopened, &next, "failed")?["recipients"][0],
            *owner
        );
        assert!(retry(owner, &helper["run"]).is_err());
    }
    Ok(())
}

#[test]
fn stop_cancels_the_pending_no_report_notice() -> Result<()> {
    for case in ["normal", "kept", "unknown", "interrupted"] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let w = running_worker(db, &lab.a["chat"])?;
        let d = assignment(db, &w)?;
        let cid = w.s("chat");
        let c = db.chat(cid)?;
        db.exec(
            "UPDATE messages SET delivery='sent' WHERE id=?",
            params![w["message"]],
        )?;
        let m = db.one("SELECT * FROM messages WHERE id=?", params![w["message"]])?;
        db.add(
            cid,
            "agent",
            "最後の出力",
            false,
            &json!({"reply_to":m["id"]}),
        )?;
        db.tx(true, || {
            work::report(db, &c, &m, "最後の出力", false, &mut Effects::default())
        })?;
        let due = workers::rest::deadline(db, cid)?.unwrap();
        let op = "local.dockStop";
        let p = prepare_close(db, &w, "orchestration.workerDockStop", "stop-before-notice")?;
        let notify = matches!(case, "normal" | "kept");
        if case == "kept" {
            dock::change(
                db,
                "worker.keep",
                &json!({"worker":cid,"id":d["id"],"settled":d["settled"],"keep":true}),
                &mut Effects::default(),
            )?;
            assert!(queue_close(db, op, &p, &mut Effects::default()).is_err());
            assert_eq!(workers::rest::deadline(db, cid)?, Some(due));
        } else if !notify {
            queue_close(db, op, &p, &mut Effects::default())?;
            assert!(!db.has(
                "SELECT 1 FROM worker_rest WHERE dispatch=?",
                params![d["id"]]
            )?);
            if case == "unknown" {
                assert!(!complete_close(db, op, &p, |_| bail!("切断"))?.yes("stopped"));
            }
            // An older process left a due marker with the stop already recorded.
            db.exec(
                "INSERT INTO worker_rest(dispatch,message,due) VALUES(?,?,?)",
                params![d["id"], m["id"], due],
            )?;
            assert!(workers::rest::deadline(db, cid)?.is_none());
        }
        let mut fx = Effects::default();
        if case != "interrupted" {
            db.tx(true, || workers::rest::due(db, Some(cid), due, &mut fx))?;
        }
        let db = &Store::open(&db.root)?;
        db.tx(true, || workers::rest::due(db, None, due + 5000, &mut fx))?;
        if !notify {
            assert!(!complete_close(db, op, &p, |_| bail!("切断"))?.yes("stopped"));
            db.tx(true, || {
                workers::rest::due(db, Some(cid), due + 10000, &mut fx)
            })?;
        }
        assert_eq!(
            db.rows(
                "SELECT id FROM messages WHERE purpose='worker_stopped' AND mail_dispatch=?",
                params![d["id"]]
            )?
            .len(),
            usize::from(notify),
            "{case}"
        );
        assert_eq!(fx.wake.len(), usize::from(notify), "{case}");
        if notify {
            assert_eq!(fx.wake[0], lab.a.s("chat"));
        }
    }
    Ok(())
}

fn propose_helper(db: &Store, w: &V) -> Result<V> {
    let mut actor = db.chat(w.s("chat"))?;
    actor["author"] = json!("owner");
    actor["origin"] = w["message"].clone();
    let p =
        json!({"item":actor["item"],"title":"追加調査","body":"確認して報告","worktree":"current"});
    let out = db.tx(true, || {
        work::change(
            db,
            "worker.start",
            &p,
            Some(&actor),
            &mut Effects::default(),
        )
    })?;
    assert_eq!(out["auto"], false);
    Ok(out["request"].clone())
}

#[test]
fn abandon_revokes_only_the_departing_workers_proposal() -> Result<()> {
    for mode in ["direct", "unknown"] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let a = &lab.a["chat"];
        let p = running_worker(db, a)?;
        let d = assignment(db, &p)?;
        let req = propose_helper(db, &p)?;
        db.exec(
            "UPDATE messages SET delivery='sent' WHERE id=?",
            params![p["message"]],
        )?;
        let m = db.one("SELECT * FROM messages WHERE id=?", params![p["message"]])?;
        db.tx(true, || {
            work::report(
                db,
                &db.chat(p.s("chat"))?,
                &m,
                "提案を確認してください",
                false,
                &mut Effects::default(),
            )
        })?;
        assert_eq!(assignment(db, &p)?["state"], "waiting");
        if mode == "unknown" {
            let ticket = prepare_close(db, &p, "orchestration.workerDockStop", "abandon-request")?;
            let op = "local.dockStop";
            queue_close(db, op, &ticket, &mut Effects::default())?;
            assert!(!complete_close(db, op, &ticket, |_| bail!("切断"))?.yes("stopped"));
        }
        call_owner(
            db,
            "orchestration.workerAbandon",
            json!({"from":a,"dispatch":d["id"]}),
        )?;
        let db = &Store::open(&db.root)?;
        assert!(db.has(
            "SELECT 1 FROM requests WHERE id=? AND state='declined'",
            params![req]
        )?);
        assert!(
            db.tx(true, || work::change(
                db,
                "worker.start",
                &json!({"request":req}),
                None,
                &mut Effects::default()
            ))
            .is_err()
        );
        assert_eq!(db.chat(p.s("chat"))?["address"], "pane");
        assert_eq!(status(db, &d["item"])?, "blocked");
        let next = launch(
            db,
            json!({"from":a,"task":d["item"],"retryOf":d["id"],"worktree":"current"}),
        )?;
        let outcome = if mode == "direct" {
            "succeeded"
        } else {
            "failed"
        };
        assert_eq!(finish_report(db, &next, outcome)?["recipients"][0], *a);
        assert_eq!(
            status(db, &d["item"])?,
            if mode == "direct" {
                "completed"
            } else {
                "failed"
            }
        );
    }
    Ok(())
}

#[test]
fn shared_helper_abandon_preserves_parent_decisions_and_scope() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let a = &lab.a["chat"];
    let p = running_worker(db, a)?;
    let parent = assignment(db, &p)?;
    let accepted = propose_helper(db, &p)?;
    let h = lab.work(
        "worker.start",
        json!({"request":accepted}),
        &mut Effects::default(),
    )?;
    let helper = assignment(db, &h)?;
    assert_eq!(helper["item"], parent["item"]);
    let untouched = propose_helper(db, &p)?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![h["message"]],
    )?;
    let expired = propose_helper(db, &h)?;
    call_owner(
        db,
        "orchestration.workerAbandon",
        json!({"from":p["chat"],"dispatch":helper["id"]}),
    )?;
    let db = &Store::open(&db.root)?;
    for (id, state) in [
        (&accepted, "accepted"),
        (&untouched, "open"),
        (&expired, "declined"),
    ] {
        assert!(db.has(
            "SELECT 1 FROM requests WHERE id=? AND state=?",
            params![id, state]
        )?);
    }
    assert_eq!(status(db, &parent["item"])?, "dispatched");
    assert_eq!(assignment(db, &p)?, parent);
    let retry = || {
        launch(
            db,
            json!({"from":a,"task":helper["item"],"retryOf":helper["id"],"worktree":"current"}),
        )
    };
    assert!(retry().is_err());
    assert!(finish_report(db, &p, "succeeded").is_err());
    call_owner(
        db,
        "orchestration.workerAbandon",
        json!({"from":a,"dispatch":parent["id"]}),
    )?;
    assert_eq!(status(db, &parent["item"])?, "blocked");
    assert!(retry().is_err());
    Ok(())
}

fn retained_worker(db: &Store, lead: &V) -> Result<V> {
    let w = running_worker(db, lead)?;
    finish_report(db, &w, "failed")?;
    db.exec(
        "UPDATE messages SET delivery='sent' WHERE id=?",
        params![w["message"]],
    )?;
    let d = assignment(db, &w)?;
    dock::change(
        db,
        "worker.ack",
        &json!({"id":d["id"],"worker":d["worker"],"settled":d["settled"],"ack":true}),
        &mut Effects::default(),
    )?;
    Ok(w)
}
fn follow_up(db: &Store, w: &V) -> Result<Option<(V, V, V)>> {
    db.tx(true, || {
        rooms::change(
            db,
            "chat.send",
            &json!({"chat":w["chat"],"body":"報告後の確認"}),
            &mut Effects::default(),
        )
    })?;
    turns::claim(db, None, w.s("chat"), "gen-pane", &mut false, &mut None)
}

#[test]
fn former_worker_cannot_change_an_active_retry() -> Result<()> {
    for retry_first in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let lead = &lab.a["chat"];
        let w = retained_worker(db, lead)?;
        let d = assignment(db, &w)?;
        let item = &d["item"];
        let retry = || {
            launch(
                db,
                json!({"from":lead,"task":item,"worktree":"current","retryOf":d["id"]}),
            )
        };
        let next;
        if retry_first {
            next = retry()?;
            assert!(follow_up(db, &w)?.is_none());
        } else {
            let (mut c, _, m) = follow_up(db, &w)?.context("追記がありません")?;
            next = retry()?;
            c["origin"] = m["id"].clone();
            c["author"] = m["role"].clone();
            let read = || db.one("SELECT * FROM items WHERE id=?", params![item]);
            let before = read()?;
            assert_eq!(before["state"], "working");
            for (op, mut args) in [
                ("item.ask", json!({"questions":[{"prompt":"確認しますか"}]})),
                ("item.set", json!({"state":"waiting","reason":"応答を待つ"})),
                (
                    "item.link",
                    json!({"name":"添付","target":"https://example.org/document"}),
                ),
                ("item.comment", json!({"body":"追記を記録"})),
                (
                    "worker.start",
                    json!({"title":"補助","body":"確認","worktree":"current"}),
                ),
            ] {
                args["item"] = item.clone();
                let err = db
                    .tx(true, || {
                        work::change(db, op, &args, Some(&c), &mut Effects::default())
                    })
                    .unwrap_err();
                assert!(err.to_string().contains("委任は終了"), "{op} {err}");
            }
            let mail =
                json!({"chat":w["chat"],"item":item,"body":"旧担当からの追記","manual":true});
            assert!(
                db.tx(true, || mail::change(
                    db,
                    "local.mail",
                    &mail,
                    &mut Effects::default()
                ))
                .is_err()
            );
            assert_eq!(read()?, before);
            assert!(!db.has("SELECT 1 FROM questions WHERE item=?1 UNION ALL SELECT 1 FROM requests WHERE item=?1 UNION ALL SELECT 1 FROM links WHERE item=?1",params![item])?);
            db.exec(
                "UPDATE messages SET delivery='sent' WHERE id=?",
                params![m["id"]],
            )?;
            db.tx(true, || {
                work::report(db, &c, &m, "通常の返答", false, &mut Effects::default())
            })?;
            assert_eq!(read()?, before);
        }
        let db = &Store::open(&db.root)?;
        assert_eq!(
            finish_report(db, &next, "succeeded")?["recipients"][0],
            *lead
        );
        assert_eq!(status(db, item)?, "completed");
        let prior = call_owner(
            db,
            "orchestration.workerDockResult",
            json!({"party":lead,"dispatch":d["id"]}),
        )?;
        assert_eq!(prior["body"], "原文");
        assert_eq!(prior["outcome"], "failed");
        assert!(prior.yes("acknowledged"));
        assert_eq!(assignment(db, &w)?["report_data"], d["report_data"]);
    }
    Ok(())
}

#[test]
fn live_parent_and_helper_can_write_only_during_their_own_turns() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let p = running_worker(db, &lab.a["chat"])?;
    let req = propose_helper(db, &p)?;
    let h = lab.work(
        "worker.start",
        json!({"request":req}),
        &mut Effects::default(),
    )?;
    fake_terminal(db, &h, "helper")?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![h["message"]],
    )?;
    for (w, other) in [(&p, &h), (&h, &p)] {
        let mut actor = db.chat(w.s("chat"))?;
        actor["origin"] = w["message"].clone();
        let post = |c: &V| {
            db.tx(true, || {
                work::change(
                    db,
                    "item.comment",
                    &json!({"item":p["taskId"],"body":"担当からのコメント"}),
                    Some(c),
                    &mut Effects::default(),
                )
            })
        };
        post(&actor)?;
        let mut stale = actor.clone();
        stale["token"] = json!("different");
        assert!(post(&stale).is_err());
        stale = actor.clone();
        stale["origin"] = other["message"].clone();
        assert!(post(&stale).is_err());
        db.exec(
            "UPDATE messages SET delivery='sent' WHERE id=?",
            params![w["message"]],
        )?;
        assert!(post(&actor).is_err());
    }
    assert_eq!(
        db.rows(
            "SELECT * FROM events WHERE item=? AND kind='comment'",
            params![p["taskId"]]
        )?
        .len(),
        2
    );
    Ok(())
}

#[test]
fn stop_settled_worker_follow_up_fences_delivery_and_terminal() -> Result<()> {
    for kept in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let from = &lab.a["chat"];
        let w = retained_worker(db, from)?;
        let cid = w.s("chat");
        let key = assignment(db, &w)?;
        dock::change(
            db,
            "worker.keep",
            &json!({"id":key["id"],"worker":cid,"settled":key["settled"],"keep":kept}),
            &mut Effects::default(),
        )?;
        let (_, _, m) = follow_up(db, &w)?.context("追記がありません")?;
        let next = launch(
            db,
            json!({"from":from,"task":key["item"],"worktree":"current","retryOf":key["id"]}),
        )?;
        let after = assignment(db, &next)?;
        db.exec(
            "INSERT INTO timings(message,started) VALUES(?,?)",
            params![m["id"], now()],
        )?;
        db.exec("INSERT INTO approvals(id,chat,message,description,created) VALUES('stop-turn',?,?,?,?)",params![cid,m["id"],"確認",now()])?;
        let stop = || -> Result<V> {
            let snap = db.call("snapshot", &json!({"chat":cid}))?;
            let turn = &snap["workerTurn"];
            assert_eq!(turn["message"], m["id"]);
            Ok(
                json!({"expectedEnvironment":snap["environmentId"],"expectedRoot":snap["root"],"chat":cid,"botId":lab.a["bot"],"expectedParent":from,"dispatch":key["id"],"settled":key["settled"],"runningMessage":m["id"],"workerTurn":turn}),
            )
        };
        let p = stop()?;
        for (k, v) in [
            ("expectedEnvironment", json!("other")),
            ("expectedRoot", json!("/other")),
            ("chat", next["chat"].clone()),
            ("dispatch", next["dispatchId"].clone()),
            ("expectedParent", lab.b["chat"].clone()),
            ("settled", json!(1234)),
            ("runningMessage", w["message"].clone()),
            ("botId", lab.c["bot"].clone()),
        ] {
            let mut stale = p.clone();
            stale[k] = v;
            assert!(db.call("stop", &stale).is_err(), "{k}");
        }
        db.exec("UPDATE chats SET token='new-generation' WHERE id=?", [cid])?;
        assert!(db.call("stop", &p).is_err());
        let p = stop()?;
        db.exec(
            "UPDATE timings SET started=started+1 WHERE message=?",
            params![m["id"]],
        )?;
        assert!(db.call("stop", &p).is_err());
        // Codex may still have a goal, and the next process must not take it up.
        db.exec("UPDATE chats SET agent='codex',session='kept' WHERE id=?", [cid])?;
        assert!(!turns::late::goal_stopped(db, &db.chat(cid)?, i64::MAX)?);
        let p = stop()?;
        assert!(call_local(db, "stop", p.clone(), Some("agent.token")).is_err());
        let result = db.call("stop", &p)?;
        assert!(result.yes("stopped"));
        assert!(turns::late::goal_stopped(db, &db.chat(cid)?, i64::MAX)?);
        assert_eq!(result["message"], m["id"]);
        assert!(db.call("stop", &p).is_err());
        let db = &Store::open(&db.root)?;
        let c = db.chat(cid)?;
        assert_eq!(c["token"], "new-generation");
        assert_eq!(c["address"], "pane");
        assert!(db.has(
            "SELECT 1 FROM messages WHERE id=? AND delivery='failed' AND manual_stop=1",
            params![m["id"]]
        )?);
        assert!(db.has(
            "SELECT 1 FROM approvals WHERE id='stop-turn' AND state='expired'",
            []
        )?);
        let old = assignment(db, &w)?;
        for k in [
            "state",
            "settled",
            "ended",
            "explicit_message",
            "summary",
            "acknowledged",
            "report_data",
        ] {
            assert_eq!(old[k], key[k], "{k}");
        }
        assert_eq!(old.yes("kept"), kept);
        assert_eq!(old["release_at"].is_null(), kept);
        assert_eq!(assignment(db, &next)?, after);
        assert_eq!(status(db, &key["item"])?, "dispatched");
        finish_report(db, &next, "succeeded")?;
        assert_eq!(status(db, &key["item"])?, "completed");
    }
    Ok(())
}

#[test]
fn worker_item_mail_checks_sender_separately_from_recipient() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = running_worker(db, &lab.a["chat"])?;
    let receiver = lab.work(
        "item.add",
        json!({"chat":lab.b["chat"],"title":"別の担当の仕事"}),
        &mut Effects::default(),
    )?;
    let send = |to: &str| {
        db.tx(true,||mail::change(db,"local.mail",&json!({
        "chat":w["chat"],"target":to,"item":receiver["item"],"type":"status","purpose":"mention","body":"確認した範囲","manual":true
    }),&mut Effects::default()))
    };
    assert!(send("bot:西").is_err());
    let sent = send("bot:東")?;
    assert_eq!(sent["recipients"][0], lab.b["chat"]);
    finish_report(db, &w, "failed")?;
    assert!(send("bot:東").is_err());
    assert_eq!(
        db.rows(
            "SELECT id FROM events WHERE item=? AND kind='comment'",
            params![receiver["item"]]
        )?
        .len(),
        1
    );
    Ok(())
}

#[test]
fn rejected_follow_ups_rearm_only_the_idle_owned_terminal() -> Result<()> {
    for mode in ["idle", "kept", "transferred", "closing"] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let lead = &lab.a["chat"];
        let w = retained_worker(db, lead)?;
        let cid = w.s("chat");
        let d = assignment(db, &w)?;
        dock::change(
            db,
            "worker.keep",
            &json!({"id":d["id"],"worker":cid,"settled":d["settled"],"keep":mode=="kept"}),
            &mut Effects::default(),
        )?;
        let (c, _, m) = follow_up(db, &w)?.context("追記がありません")?;
        let next = launch(
            db,
            json!({"from":lead,"task":d["item"],"worktree":"current","retryOf":d["id"]}),
        )?;
        for body in ["次の追記", "最後の追記"] {
            db.tx(true, || {
                rooms::change(
                    db,
                    "chat.send",
                    &json!({"chat":cid,"body":body}),
                    &mut Effects::default(),
                )
            })?;
        }
        db.tx(true, || {
            turns::cancel_turn(db, &c, &m, "停止", &mut Effects::default())?;
            dock::rest(db, &c)
        })?;
        let claim = || turns::claim(db, None, cid, "gen-pane", &mut false, &mut None);
        assert!(claim()?.is_none());
        assert!(db.has("SELECT 1 FROM messages WHERE chat=? AND body='最後の追記' AND delivery='queued'",[cid])?);
        assert!(assignment(db, &w)?["release_at"].is_null());
        if mode == "transferred" {
            db.exec("UPDATE chats SET parent=? WHERE id=?", params![lab.b["chat"],cid])?;
        }
        if mode == "closing" {
            db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.closing',json('{}')) WHERE worker=?",[cid])?;
        }
        let before = now();
        assert!(claim()?.is_none());
        let after = now();
        let db = &Store::open(&db.root)?;
        let old = assignment(db, &w)?;
        assert_eq!(old["report_data"], d["report_data"]);
        assert!(old.yes("acknowledged"));
        assert!(db.has("SELECT 1 FROM messages WHERE chat=? AND body='最後の追記' AND delivery=?",
            params![cid,if mode=="closing" {"queued"} else {"failed"}])?);
        if mode == "idle" {
            let due = old.n("release_at");
            assert!((before + dock::GRACE_MS..=after + dock::GRACE_MS).contains(&due));
            assert_eq!(dock::deadline(db, cid)?, Some(due));
        } else {
            assert!(old["release_at"].is_null(), "{mode}");
        }
        finish_report(db, &next, "succeeded")?;
        assert_eq!(status(db, &d["item"])?, "completed");
    }
    Ok(())
}

fn pi_worker(lab: &Lab) -> Result<V> {
    let db = &lab.db;
    db.exec(
        "UPDATE bots SET agent='pi',permission='standard' WHERE id=?",
        params![lab.a["bot"]],
    )?;
    db.exec(
        "UPDATE chats SET agent='pi' WHERE id=?",
        params![lab.a["chat"]],
    )?;
    launch(
        db,
        json!({"from":lab.a["chat"],"agent":"pi","spec":"調査","worktree":"current"}),
    )
}

fn record_pi(db: &Store, w: &V, mid: i64) -> Result<PathBuf> {
    let session = uid();
    let path = db.root.join("pi").join(format!("{session}.jsonl"));
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, b"{}\n")?;
    db.exec(
        "UPDATE chats SET token='lease',pid=27,session=? WHERE id=?",
        params![session, w["chat"]],
    )?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    let c = db.chat(w.s("chat"))?;
    db.tx(true, || {
        dock::record_transcript(db, &c, mid, 27, &session, Some(&path))
    })?;
    Ok(path)
}

#[test]
fn worker_transcript_is_local_and_owned() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = pi_worker(&lab)?;
    let op = "orchestration.workerTranscript";
    let p = json!({"dispatch":w["dispatchId"]});
    let read = |db: &Store| call_owner(db, op, p.clone());
    assert!(read(db)?["transcript"].is_null());
    let path = record_pi(db, &w, w.n("message"))?;
    let c = db.chat(w.s("chat"))?;
    dock::record_transcript(db, &c, w.n("message"), 28, c.s("session"), None)?;
    let expected = json!({"agent":"pi","path":path});
    assert_eq!(read(db)?["transcript"], expected);
    let mut frame = json!({"method":op,"params":p,"destination":servers::identity(db)?});
    assert!(rpc::machines::prepare_incoming(db, &mut frame).is_err());
    frame["phone"] = json!(true);
    assert!(offers::frame_owner(&frame).is_err());
    assert!(call_local(db, op, p.clone(), Some("foreign.token")).is_err());
    for (k, v) in [
        ("callerSessionId", &lab.a["chat"]),
        ("expectedEnvironment", &lab.b["bot"]),
        ("party", &lab.b["chat"]),
        ("chat", &lab.b["chat"]),
        ("botId", &lab.b["bot"]),
        ("worker", &lab.b["chat"]),
    ] {
        let mut wrong = p.clone();
        wrong[k] = v.clone();
        assert!(call_owner(db, op, wrong).is_err(), "{k}");
    }
    assert_eq!(
        call_owner(db, op, json!({"dispatch":"peer:1","worker":w["chat"]}))?,
        json!({"transcript":null})
    );
    db.exec(
        "UPDATE chats SET token=NULL,pid=NULL,closed=1 WHERE id=?",
        params![w["chat"]],
    )?;
    let reopened = Store::open(&db.root)?;
    let before = reopened.conn.total_changes();
    assert_eq!(read(&reopened)?["transcript"], expected);
    assert_eq!(reopened.conn.total_changes(), before);
    assert!(
        !call_owner(&reopened, "orchestration.workerRead", p.clone())?
            .to_string()
            .contains(path.to_str().unwrap())
    );
    drop(reopened);
    let key = format!("worker.transcript/{}", w.s("chat"));
    let record = db.one("SELECT value FROM settings WHERE name=?", [&key])?;
    for field in [
        "host", "parent", "session", "bot", "worker", "dispatch", "agent", "path",
    ] {
        let mut bad: V = serde_json::from_str(record.s("value"))?;
        bad[field] = json!("other");
        db.exec(
            "UPDATE settings SET value=? WHERE name=?",
            params![bad, key],
        )?;
        assert!(read(db)?["transcript"].is_null(), "{field}");
    }
    db.exec(
        "UPDATE settings SET value=? WHERE name=?",
        params![record["value"], key],
    )?;
    let other = db.root.join("another");
    fs::rename(&path, &other)?;
    assert!(read(db)?["transcript"].is_null());
    fs::hard_link(&other, &path)?;
    assert!(read(db)?["transcript"].is_null());
    #[cfg(unix)]
    {
        fs::remove_file(&path)?;
        platform::symlink(&other, &path)?;
        assert!(read(db)?["transcript"].is_null());
        fs::remove_file(&path)?;
        fs::rename(&other, &path)?;
        fs::rename(db.root.join("pi"), db.root.join("elsewhere"))?;
        platform::symlink(db.root.join("elsewhere"), db.root.join("pi"))?;
        assert!(read(db)?["transcript"].is_null());
    }
    Ok(())
}

#[test]
fn worker_transcript_tracks_followup() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = pi_worker(&lab)?;
    let first = record_pi(db, &w, w.n("message"))?;
    let op = "orchestration.workerTranscript";
    let read = |id: i64| call_owner(db, op, json!({"dispatch":id.to_string()}));
    let did = w.n("dispatchId");
    assert_eq!(read(did)?["transcript"]["path"], json!(first));
    let d = continue_worker(&lab, &w, false)?;
    assert!(read(did)?["transcript"].is_null());
    let second = record_pi(db, &w, d.n("message"))?;
    assert_ne!(first, second);
    for id in [did, d.n("id")] {
        assert_eq!(read(id)?["transcript"], json!({"agent":"pi","path":second}));
    }
    db.exec(
        "UPDATE chats SET session='new' WHERE id=?",
        params![w["chat"]],
    )?;
    assert!(read(did)?["transcript"].is_null());
    Ok(())
}

#[test]
fn worker_read_requires_its_own_output() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    let read = |source: &str| {
        call_owner(
            db,
            "orchestration.workerRead",
            json!({"dispatch":w["dispatchId"],"source":source}),
        )
    };
    db.exec(
        "UPDATE dispatches SET state='failed',ended=? WHERE id=?",
        params![now(), w["dispatchId"]],
    )?;
    assert!(read("auto").is_err());
    db.add(w.s("chat"), "agent", "保存済み", false, &V::Null)?;
    let view = read("auto")?;
    assert_eq!(view["source"], "transcript");
    assert_eq!(view["archived"], true);
    assert_eq!(view["messages"][0]["body"], "保存済み");
    assert!(read("terminal").is_err());
    db.exec("UPDATE dispatches SET state='reported',start_facts=json_set(start_facts,'$.closing',json('{}')) WHERE id=?",params![w["dispatchId"]])?;
    assert_eq!(read("transcript")?["archived"], true);
    db.exec("DELETE FROM messages WHERE chat=?", params![w["chat"]])?;
    assert!(read("auto").is_err());
    Ok(())
}

fn continue_worker(lab: &Lab, w: &V, closed: bool) -> Result<V> {
    let db = &lab.db;
    let did = w.n("dispatchId");
    db.exec(
        "UPDATE messages SET delivery='sent',finished=? WHERE id=?",
        params![now(), w["message"]],
    )?;
    db.exec(
        "UPDATE chats SET pid=NULL,token=NULL,closed=? WHERE id=?",
        params![closed, w["chat"]],
    )?;
    db.exec(
        "UPDATE dispatches SET state='reported',ended=?,kept=1,report_data=? WHERE id=?",
        params![now(), json!({"outcome":"succeeded"}), did],
    )?;
    let mut args = arguments::owner(
        db,
        "orchestration.send",
        json!({"from":lab.a["chat"],"to":format!("dispatch:{did}"),
        "subject":"続きを調査","type":"dispatch","manual":true}),
    )?;
    args["purpose"] = json!("status");
    let next = db.tx(true, || {
        mail::change(db, "local.mail", &args, &mut Effects::default())
    })?;
    assert_eq!(next["delivery"], "follow_up");
    let d = db.one(
        "SELECT d.id,i.message FROM dispatches d JOIN worker_inputs i ON i.dispatch=d.id
        WHERE d.worker=? AND d.follow_up_of=?",
        params![w["chat"], did],
    )?;
    Ok(d)
}

#[test]
fn worker_output_checks_all_parent_identifiers() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = worker(db, &lab.a["chat"])?;
    let party = format!("orca_session_id:{}", lab.a.s("chat"));
    let other = format!("orca_session_id:{}", lab.b.s("chat"));
    for op in [
        "orchestration.workerRead",
        "orchestration.workerTranscript",
        "orchestration.workerShow",
    ] {
        for selector in [
            json!({"dispatch":w.n("dispatchId").to_string()}),
            json!({"worker":w["chat"]}),
        ] {
            let mut p = selector;
            p["chat"] = lab.a["chat"].clone();
            p["party"] = json!(party);
            call_owner(db, op, p.clone())?;
            for (key, value) in [
                ("chat", lab.b["chat"].clone()),
                ("party", json!(other)),
                ("botId", lab.b["bot"].clone()),
            ] {
                let mut wrong = p.clone();
                wrong[key] = value;
                assert!(call_owner(db, op, wrong).is_err(), "{op} {key}");
            }
        }
    }
    db.exec(
        "UPDATE chats SET token='owner-b',pid=35 WHERE id=?",
        params![lab.b["chat"]],
    )?;
    let actor = db.chat(lab.b.s("chat"))?;
    let claim = arguments::session_claim(&actor).unwrap();
    for op in ["orchestration.workerRead", "orchestration.workerShow"] {
        let mut p = json!({"dispatch":w["dispatchId"]});
        let mut bound = p.clone();
        bind_chat_actor(db, &actor, &mut bound)?;
        assert!(call_owner(db, op, bound).is_err());
        assert!(call_local(db, op, p.clone(), Some(&claim)).is_err());
        p["party"] = json!(party);
        assert!(call_local(db, op, p, Some(&claim)).is_err());
    }
    Ok(())
}

#[test]
fn worker_output_starts_at_assignment_and_keeps_followups() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = db.new_chat(&db.bot(lab.a.s("bot"))?, "転用する会話", "chat", &V::Null)?;
    let old = db.add(&chat, "owner", "委任前の相談", false, &V::Null)?;
    db.add(&chat, "agent", "委任前の回答", false, &V::Null)?;
    let w = launch(
        db,
        json!({"from":lab.a["chat"],"terminal":chat,"spec":"今回の依頼"}),
    )?;
    assert_eq!(w["chat"], chat);
    db.exec(
        "INSERT INTO streams(chat,message,body) VALUES(?,?,'委任前の下書き')",
        params![chat, old],
    )?;
    let p = json!({"dispatch":w["dispatchId"]});
    let op = "orchestration.workerRead";
    let first = call_owner(db, op, p.clone())?;
    assert_eq!(first["transcript"]["returnedMessageCount"], 1);
    assert_eq!(first["messages"][0]["id"], w["message"]);
    assert!(!first.to_string().contains("委任前"));
    db.exec("UPDATE messages SET body='委任前の訂正' WHERE id=?", [old])?;
    let again = json!({"dispatch":w["dispatchId"],"cursor":first["cursor"]});
    assert_eq!(
        call_owner(db, op, again.clone())?["transcript"]["messages"],
        json!([])
    );
    let d = continue_worker(&lab, &w, false)?;
    let reopened = Store::open(&db.root)?;
    for id in [&w["dispatchId"], &d["id"]] {
        for method in [
            op,
            "orchestration.workerTranscript",
            "orchestration.workerShow",
        ] {
            let view = call_owner(&reopened, method, json!({"dispatch":id}))?;
            let text = view.to_string();
            assert!(!text.contains("委任前"), "{method}");
            assert!(
                text.contains("今回の依頼") && text.contains("続きを調査"),
                "{method}"
            );
        }
    }
    let newer = call_owner(&reopened, op, again)?;
    assert_eq!(newer["messages"][0]["id"], d["message"]);
    assert!(!newer.to_string().contains("委任前"));
    assert!(call_owner(
        &reopened,
        "orchestration.workerShow",
        json!({"id":w["dispatchId"],"worker":w["chat"]}),
    )
    .is_err());
    Ok(())
}

#[test]
fn worker_output_masks_every_response_field() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let secret = "dcap_ABCDEFGHIJKLMNOP01234567";
    let w = launch(
        db,
        json!({"from":lab.a["chat"],"spec":format!("確認 {secret}"),"worktree":"current"}),
    )?;
    db.exec(
        "UPDATE dispatches SET report_data=?,progress_note=? WHERE id=?",
        params![
            json!({"body":secret,"notes":[{"nested":secret}],"raw":format!("続き\n{secret}")}),
            secret,
            w["dispatchId"]
        ],
    )?;
    db.exec(
        "INSERT INTO streams(chat,message,body) VALUES(?,?,?)",
        params![w["chat"], w["message"], secret],
    )?;
    db.exec(
        "UPDATE worker_inputs SET sender=json_set(sender,'$.senders[0].name',?) WHERE message=?",
        params![secret, w["message"]],
    )?;
    for method in [
        "orchestration.workerRead",
        "orchestration.workerTranscript",
        "orchestration.workerShow",
    ] {
        let view = call_owner(db, method, json!({"dispatch":w["dispatchId"]}))?;
        assert!(!view.to_string().contains(secret), "{method}");
        assert!(
            view.to_string().contains("[dispatch capability redacted]"),
            "{method}"
        );
        if method == "orchestration.workerRead" {
            for field in [
                &view["projection"]["stage"]["detail"],
                &view["stream"]["body"],
                &view["report"]["notes"][0]["nested"],
            ] {
                assert_eq!(*field, "[dispatch capability redacted]");
            }
        }
    }
    assert!(db.has("SELECT 1 FROM dispatches d JOIN streams s ON s.chat=d.worker
        JOIN messages m ON m.id=s.message WHERE d.id=?1 AND instr(m.body,?2)>0 AND instr(d.brief,?2)>0
        AND d.progress_note=?2 AND json_extract(d.report_data,'$.body')=?2 AND s.body=?2",
        params![w["dispatchId"],secret])?);
    Ok(())
}

#[test]
fn worker_transcript_reopens_only_same_session() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let w = pi_worker(&lab)?;
    let path = record_pi(db, &w, w.n("message"))?;
    let d = continue_worker(&lab, &w, true)?;
    let read = |id: &V| call_owner(db, "orchestration.workerTranscript", json!({"dispatch":id}));
    let expected = json!({"agent":"pi","path":path});
    assert_eq!(read(&w["dispatchId"])?["transcript"], expected);
    assert_eq!(read(&d["id"])?["transcript"], expected);
    db.exec(
        "UPDATE chats SET token='resumed',pid=28 WHERE id=?",
        params![w["chat"]],
    )?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        params![d["message"]],
    )?;
    let c = db.chat(w.s("chat"))?;
    dock::record_transcript(db, &c, d.n("message"), 28, c.s("session"), None)?;
    assert_eq!(read(&d["id"])?["transcript"], expected);
    db.exec(
        "UPDATE chats SET session='fresh' WHERE id=?",
        params![w["chat"]],
    )?;
    assert!(read(&d["id"])?["transcript"].is_null());
    assert!(read(&w["dispatchId"])?["transcript"].is_null());
    Ok(())
}

#[test]
fn worker_archive_uses_only_assigned_history() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let chat = db.new_chat(&db.bot(lab.a.s("bot"))?, "転用", "chat", &V::Null)?;
    db.add(&chat, "agent", "委任前の応答", false, &V::Null)?;
    let w = launch(
        db,
        json!({"from":lab.a["chat"],"terminal":chat,"spec":"今回の調査"}),
    )?;
    db.exec(
        "UPDATE dispatches SET state='reported',ended=? WHERE id=?",
        params![now(), w["dispatchId"]],
    )?;
    let check = |captured: bool| -> Result<()> {
        let p = json!({"dispatch":w["dispatchId"]});
        let show = call_owner(db, "orchestration.workerShow", p)?;
        let list = call_owner(db, "orchestration.workerList", json!({}))?;
        let expected = if captured { json!("captured") } else { V::Null };
        assert_eq!(show["terminalResource"]["archive"]["status"], expected);
        assert_eq!(
            list["workers"][0]["resource"]["archive"]["status"],
            expected
        );
        for method in ["orchestration.workerRelease", "orchestration.workerRetain"] {
            // Inspect the presentation of the receipt without closing or
            // reopening a real terminal.
            let receipt = response::present(db, method, &json!({"id":w["dispatchId"]}), json!({}))?;
            assert_eq!(receipt["archive"]["status"], expected);
        }
        Ok(())
    };
    check(false)?;
    db.add(&chat, "agent", "Worker の応答", false, &V::Null)?;
    check(true)?;
    let next = continue_worker(&lab, &w, false)?;
    let follow = call_owner(
        db,
        "orchestration.workerShow",
        json!({"dispatch":next["id"]}),
    )?;
    assert_eq!(follow["terminalResource"]["archive"]["status"], "captured");
    // Missing ownership evidence must not fall back to the whole chat.
    db.exec(
        "DELETE FROM worker_inputs WHERE message=?",
        params![w["message"]],
    )?;
    let follow = call_owner(
        db,
        "orchestration.workerShow",
        json!({"dispatch":next["id"]}),
    )?;
    assert!(follow["terminalResource"]["archive"]["status"].is_null());
    Ok(())
}

#[test]
fn codex_worker_report_provenance() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let parent = db.chat(lab.a.s("chat"))?;
    let w = worker(db, &parent["id"])?;
    let c = db.chat(w.s("chat"))?;
    db.exec("UPDATE dispatches SET ready=? WHERE id=?", params![now(), w["dispatchId"]])?;
    let d = assignment(db, &w)?;
    let payload = json!({"dispatchId":d.n("id").to_string(),"taskId":d.n("item").to_string(),"outcome":"succeeded"});
    let p = json!({"subject":"検算\n結果","body":"報告の全文","payload":payload.to_string()});
    let receipt = db.tx(true, || {
        lifecycle::record(db, &c, &d, "worker_done", &p, &mut Effects::default())
    })?;
    let m = db.one("SELECT * FROM messages WHERE id=?", params![receipt["message"]])?;
    let mut a = context::codex::Additional::default();
    let line = a.worker(db, &parent, &m)?.context("完了報告")?;
    assert!(line.contains("検算 結果") && !line.contains("報告の全文"));
    let mut turn = json!({"threadId":"parent"});
    a.attach(&mut turn, None, 0)?;
    let mail = &turn["additionalContext"][format!("orca_mail_{}_01", m.n("id"))];
    assert_eq!(mail["kind"], "untrusted");
    assert!(mail.s("value").contains("検算\n結果\n報告の全文"));
    assert!(turn["additionalContext"]["orca_soul"].is_null());
    let mut owned_payload = payload.clone();
    owned_payload["ownerSourced"] = json!(true);
    for (key, value) in [
        ("purpose", json!("question")),
        ("body", json!("差し替え")),
        ("source", lab.b["chat"].clone()),
        ("reply_to", V::Null),
        ("mail_payload", json!(owned_payload.to_string())),
    ] {
        let mut other = m.clone();
        other[key] = value;
        let mut a = context::codex::Additional::default();
        assert!(a.worker(db, &parent, &other)?.is_none(), "{key}");
    }
    Ok(())
}

#[test]
fn codex_related_reports_and_exact_read() -> Result<()> {
    use context::codex::Additional;
    let lab = Lab::new()?;
    let db = &lab.db;
    let parent = db.chat(lab.a.s("chat"))?;
    let root = lab.post(&parent, "二人に依頼")?;
    let report = |body: &str, outcome: &str| -> Result<V> {
        let w = worker(db, &parent["id"])?;
        let c = db.chat(w.s("chat"))?;
        db.exec("UPDATE dispatches SET ready=? WHERE id=?", params![now(), w["dispatchId"]])?;
        let d = assignment(db, &w)?;
        let payload = json!({"dispatchId":d.n("id").to_string(),"taskId":d.n("item").to_string(),"outcome":outcome});
        let p = json!({"subject":"検算","body":body,"payload":payload.to_string()});
        let receipt = db.tx(true, || {
            lifecycle::record(db, &c, &d, "worker_done", &p, &mut Effects::default())
        })?;
        db.exec("UPDATE messages SET root=? WHERE id=?", params![root["id"],receipt["message"]])?;
        db.one("SELECT * FROM messages WHERE id=?", params![receipt["message"]])
    };
    let first = report(&format!("{}前の報告", "甲".repeat(6000)), "succeeded")?;
    let second = report("後の報告", "failed")?;
    let other = db.add(parent.s("id"), "answer", "通常の回答", false,
        &json!({"root":root["id"],"source":lab.b["chat"]}))?;
    let mut a = Additional::default();
    let line = a.worker(db, &parent, &second)?.context("現在の報告")?;
    assert!(line.contains("reportId") && !line.contains("後の報告"));
    let mut ctx = json!({
        "同じ依頼の報告":db.rows("SELECT id,role,substr(body,1,4000) AS body FROM messages WHERE chat=? AND root=? AND id IN (?,?) ORDER BY id",
            params![parent["id"],root["id"],first["id"],other])?,
        "仕事の経緯":db.rows("SELECT id,kind,substr(body,1,1500) AS body FROM events WHERE item=? AND kind='report'", params![first["item"]])?
    });
    assert!(ctx["仕事の経緯"].as_array().is_some_and(|e| !e.is_empty()));
    a.history(db, &parent, &mut ctx)?;
    assert!(!ctx.to_string().contains('甲'));
    assert_eq!(ctx["同じ依頼の報告"][1]["body"], "通常の回答");
    assert!(ctx["同じ依頼の報告"][0].s("body").contains("reportId"));
    let mut turn = json!({"threadId":"parent"});
    a.attach(&mut turn, None, 0)?;
    assert_eq!(turn["additionalContext"].as_object().unwrap().len(), 1);
    assert!(!turn.to_string().contains('甲'));
    let entry = &turn["additionalContext"][format!("orca_mail_{}_01", second.n("id"))];
    assert_eq!(entry["kind"], "untrusted");
    assert!(entry.s("value").contains(second.s("body")));
    call_owner(db, "orchestration.runCreate",
        json!({"objective":"次の計画","from":parent["id"],"requestId":"different-run"}))?;
    let id = first.n("id");
    let read = Additional::read(db, &parent, id)?;
    assert_eq!(read["messages"][0]["id"], id);
    assert_eq!(read["messages"][0]["body"], first["body"]);
    assert!(Additional::read(db, &parent, other).is_err());
    assert!(Additional::read(db, &db.chat(lab.b.s("chat"))?, id).is_err());
    let mut reset = parent.clone();
    reset["launch"] = json!(id);
    assert!(Additional::read(db, &reset, id).is_err());
    Ok(())
}

#[test]
fn helper_scope_requires_live_local_worker_and_latest_assignment() -> Result<()> {
    use workers::helpers::{automatic,creator};
    let lab=Lab::new()?;
    let db=&lab.db;
    let parent=running_worker(db,&lab.a["chat"])?;
    let p=assignment(db,&parent)?;
    let chat=db.chat(parent.s("chat"))?;
    let spec=json!({"spec":"調査","run":p["run"]});
    db.exec("UPDATE bots SET delegate=0 WHERE id=?",params![chat["bot"]])?;
    db.exec("UPDATE chats SET pid=41 WHERE id=?",params![chat["id"]])?;
    let caller=db.chat(chat.s("id"))?;
    assert!(automatic(db,&caller,&spec).is_err());
    db.exec("UPDATE bots SET delegate=1 WHERE id=?",params![chat["bot"]])?;
    let ticket=automatic(db,&caller,&spec)?;
    assert_eq!(ticket["dispatch"],p["id"]);
    assert_eq!(ticket["message"],parent["message"]);
    assert!(!ticket.to_string().contains(caller.s("token")));
    for req in [
        json!({"on":"elsewhere"}),json!({"terminal":"another"}),json!({"onClient":"x"}),
        json!({"worktree":"new-child"}),json!({"repo":"other"}),json!({"origin":"bot-item:999"}),
        json!({"run":p.n("run")+1}),json!({"retryOf":1}),json!({"task":p["item"]}),
    ] {
        assert!(automatic(db,&caller,&req).is_err(),"{req}");
    }
    let child=worker(db,&parent["chat"])?;
    let task=assignment(db,&child)?;
    assert_eq!(creator(db,&caller,&json!({"task":task["item"]}))?["id"],p["id"]);
    db.exec("UPDATE dispatches SET start_facts=json_remove(start_facts,'$.creatorDispatchId') WHERE id=?",params![task["id"]])?;
    assert!(creator(db,&caller,&json!({"task":task["item"]})).is_err());
    db.exec("INSERT OR REPLACE INTO settings VALUES('worker.preferences','{\"nestedWorkerMaxDepth\":1}')",[])?;
    assert!(automatic(db,&caller,&spec).is_err());
    db.exec("DELETE FROM settings WHERE name='worker.preferences'",[])?;
    db.exec("UPDATE chats SET token='new' WHERE id=?",params![chat["id"]])?;
    assert!(automatic(db,&caller,&spec).is_err());
    assert_ne!(ticket,automatic(db,&db.chat(chat.s("id"))?,&spec)?);
    db.exec("UPDATE dispatches SET ended=? WHERE id=?",params![now(),p["id"]])?;
    assert!(creator(db,&caller,&spec).is_err());
    Ok(())
}

#[test]
fn helper_follow_requires_a_same_run_handover_without_cycles() -> Result<()> {
    use workers::helpers::follow;
    let lab=Lab::new()?;
    let db=&lab.db;
    let parent=worker(db,&lab.a["chat"])?;
    let p=assignment(db,&parent)?;
    let child=worker(db,&parent["chat"])?;
    let h=assignment(db,&child)?;
    follow(db,&p,&h)?;
    let mut other=p.clone();
    other["run"]=json!(1234567);
    assert!(follow(db,&other,&h).is_err());
    other=p.clone();
    other["id"]=json!(1234567);
    other["retry_of"]=p["id"].clone();
    assert!(follow(db,&other,&h).is_err());
    db.exec("UPDATE dispatches SET ended=? WHERE id IN (?,?)",params![now(),p["id"],h["id"]])?;
    other["follow_up_of"]=p["id"].clone();
    follow(db,&other,&h)?;
    other["follow_up_of"]=V::Null;
    other["start_facts"]=json!(json!({"previousCustodian":p["id"]}).to_string());
    follow(db,&other,&h)?;
    let mut next=h.clone();
    next["id"]=json!(7654321);
    next["follow_up_of"]=h["id"].clone();
    follow(db,&other,&next)?;
    db.exec("UPDATE dispatches SET follow_up_of=id WHERE id=?",params![h["id"]])?;
    assert!(follow(db,&other,&next).is_err());
    Ok(())
}

#[test]
fn helper_receipt_rolls_back_with_task_and_dispatch() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let w=worker(db,&lab.a["chat"])?;
    let id=&w["chat"];
    let request="helper-atomic";
    let mut p=arguments::owner(db,START,json!({"from":id,"spec":"調査","worktree":"current"}))?;
    p["_startReservation"]=json!({"generated":true,"digest":"unique"});
    p["_mutation"]=json!(request);
    let lookup=||mail::lookup(db,&json!({"request":request,"chat":id}));
    let create=|abort:bool|db.tx(true,||{
        mail::reserve_start(db,&p)?;
        assert_eq!(lookup()?["state"],"pending");
        let mut out=workers::start(db,&p,&mut Effects::default())?;
        assert_eq!(lookup()?["dispatchId"],out["dispatchId"].to_string());
        mail::commit(db,&p,&mut out)?;
        if abort {bail!("rollback");}
        Ok(out)
    });
    assert!(create(true).is_err());
    assert_eq!(lookup()?["state"],"absent");
    assert_eq!(db.one("SELECT count(*) AS n FROM dispatches",[])?.n("n"),1);
    let saved=create(false)?;
    let db2=Store::open(&db.root)?;
    let receipt=mail::lookup(&db2,&json!({"request":request,"chat":id}))?;
    assert_eq!(receipt["receipt"]["taskId"],saved["taskId"]);
    assert_eq!(receipt["receipt"]["dispatchId"],saved["dispatchId"]);
    assert_eq!(receipt["receipt"]["state"],"starting");
    assert_eq!(mail::lookup(&db2,&json!({"request":request,"chat":lab.b["chat"]}))?["state"],"absent");
    for (digest,reason) in [("unique","operation_unknown"),("different","request_mismatch")] {
        let mut change=p.clone();
        change["_startReservation"]["digest"]=json!(digest);
        let error=db.tx(true,||mail::reserve_start(db,&change)).unwrap_err();
        assert!(error.to_string().contains(reason),"{error}");
    }
    Ok(())
}

#[test]
fn helper_admission_binds_the_authenticated_turn_until_commit() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let parent=running_worker(db,&lab.a["chat"])?;
    let d=assignment(db,&parent)?;
    db.exec("UPDATE bots SET delegate=1 WHERE id=?",params![lab.a["bot"]])?;
    db.exec("UPDATE chats SET pid=10 WHERE id=?",params![parent["chat"]])?;
    let caller=db.chat(parent.s("chat"))?;
    let (_,mut raw,_)=worker_cli::parse("worker-start",&[
        "--spec".into(),"確認".into(),"--run".into(),d["run"].to_string()])?;
    raw["from"]=caller["id"].clone();
    assert!(worker_cli::authorize(db,START,&mut raw.clone(),"incorrect.invalid").is_err());
    worker_cli::bind_helper(db,&caller,&mut raw)?;
    let mut p=arguments::owner(db,START,raw)?;
    p["_mutation"]=json!("launch-test");
    p["_startReservation"]=json!({"digest":"test","generated":false});
    let launch=|payload:&V| db.tx(true,|| {
        let mut fx=Effects::default();
        let mut receipt=local::change(db,"local.worker",payload,&mut fx)?;
        mail::commit(db,payload,&mut receipt)?;
        assert_eq!(fx.wake,vec![receipt.s("chat").to_owned()]);
        Ok(receipt)
    });
    db.exec("UPDATE chats SET token='replacement' WHERE id=?",params![caller["id"]])?;
    assert!(launch(&p).is_err());
    assert!(!db.has("SELECT 1 FROM mutations WHERE request_id='launch-test'",[])?);
    db.exec("UPDATE chats SET token=? WHERE id=?",params![caller["token"],caller["id"]])?;
    let sent=launch(&p)?;
    assert_eq!(sent["run"]["id"],d["run"]);
    assert!(launch(&p).unwrap_err().to_string().contains("operation_unknown"));
    let child=assignment(db,&sent)?;
    let facts:V=serde_json::from_str(child.s("start_facts"))?;
    assert_eq!(child["parent"],caller["id"]);
    assert_eq!(child["worktree"],caller["cwd"]);
    assert_eq!(child.n("depth"),d.n("depth")+1);
    assert_eq!(facts["creatorDispatchId"],d["id"]);
    assert_eq!(facts["requestId"],"launch-test");
    assert_eq!(facts["admission"],json!({"state":"starting","stage":"accepted",
        "taskId":child["item"],"dispatchId":child["id"]}));
    assert_eq!(db.one("SELECT parent_task FROM items WHERE id=?",params![child["item"]])?["parent_task"],d["item"]);
    assert!(provider::permission_rank(facts.s("permission"))<=provider::permission_rank(
        provider::settings(&caller,&db.bot(caller.s("bot"))?,&V::Null).s("permission")));
    Ok(())
}

#[test]
fn helper_custody_requires_the_same_live_process() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let started=running_worker(db,&lab.a["chat"])?;
    let mut chat=db.chat(started.s("chat"))?;
    chat["pid"]=json!(7);
    let first=assignment(db,&started)?;
    workers::helpers::accept_custody(db,&chat,&first)?;
    db.exec("UPDATE dispatches SET ended=? WHERE id=?",params![now(),first["id"]])?;
    db.exec("INSERT INTO dispatches(item,worker,parent,created,state,start_facts)
        VALUES(?,?,?,?,'running',?)",params![first["item"],chat["id"],chat["parent"],now(),json!({"reused":true})])?;
    let second=json!({"id":db.last()});
    let record=|c:&V|->Result<V>{
        workers::helpers::accept_custody(db,c,&second)?;
        Ok(db.one("SELECT json_extract(start_facts,'$.previousCustodian') AS holder FROM dispatches WHERE id=?",
            params![second["id"]])?["holder"].clone())
    };
    assert_eq!(record(&chat)?,first["id"]);
    chat["pid"]=json!(8);
    assert_eq!(record(&chat)?,V::Null);
    chat["pid"]=json!(7);
    chat["token"]=json!("other");
    assert_eq!(record(&chat)?,V::Null);
    Ok(())
}

#[test]
#[cfg(unix)]
fn helper_placement_keeps_selected_members_and_git_base() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let project = db.root.join("project");
    let repo = project.join("selected");
    let other = project.join("excluded");
    let task = db.root.join("selection");
    let existing = task.join("selected");
    for dir in [&repo, &other, &task] { fs::create_dir_all(dir)?; }
    let git = |args: &[&str]| workers::git(&repo,args);
    git(&["init","-q","-b","main"])?;
    let commit = || git(&["-c","user.name=test","-c","user.email=test@example.invalid",
        "-c","core.hooksPath=/dev/null","-c","commit.gpgSign=false","commit","--allow-empty","-m","test"]);
    commit()?;
    let main = git(&["rev-parse","HEAD"])?;
    git(&["checkout","-qb","topic"])?;
    commit()?;
    git(&["worktree","add","-b","selected",existing.to_str().unwrap(),"HEAD"])?;
    let selected = json!({"id":"selected","projectId":"project","name":"selected","git":true,"path":repo});
    let excluded = json!({"id":"other","projectId":"project","name":"other","git":false,"path":other});
    let project_data = json!({"id":"project","root":project,"revision":1,"members":[selected,excluded]});
    db.exec("INSERT INTO pod_projects(root,revision,data) VALUES(?,1,?)",params![project,project_data])?;
    db.exec("INSERT INTO task_folders(id,root,path,branch,members,created) VALUES('selection',?,?,'selected',?,?)",
        params![project,task,json!([selected]),now()])?;
    db.exec("UPDATE bots SET project=?,delegate=1 WHERE id=?", params![project,lab.a["bot"]])?;
    db.exec("UPDATE chats SET cwd=? WHERE id=?",params![task,lab.a["chat"]])?;
    let parent = running_worker(db,&lab.a["chat"])?;
    db.exec("UPDATE chats SET pid=41 WHERE id=?", params![parent["chat"]])?;
    let caller = db.chat(parent.s("chat"))?;
    let prepare = |source:&V,options:&[&str]| -> Result<V> {
        let args: Vec<_> = ["--spec","inspect"].into_iter().chain(options.iter().copied()).map(str::to_owned).collect();
        let (_,mut p,_) = worker_cli::parse("worker-start",&args)?;
        p["from"] = source["id"].clone();
        worker_cli::bind_helper(db,source,&mut p)?;
        arguments::owner(db,START,p)
    };
    let send = |p:&V| db.tx(true,||workers::start(db,p,&mut Effects::default()));
    let choices = workers::helpers::catalog::choices(db,&db.bot(lab.a.s("bot"))?,&caller)?;
    assert_eq!(choices,json!([{"name":"selected","git":true,"id":"selected"}]));
    for req in [vec!["--worktree","other"],vec!["--worktree",repo.to_str().unwrap()],
        vec!["--worktree","new-child"],vec!["--worktree","new-child","--repo",other.to_str().unwrap()],
        vec!["--worktree","new-child","--repo",db.root.to_str().unwrap()]] {
        assert!(prepare(&caller,&req).is_err(),"{req:?}");
    }
    let placed = send(&prepare(&caller,&["--worktree","id:selected"])?)?;
    assert_eq!(placed["worktree"]["path"],json!(existing));
    let new = prepare(&caller,&["--worktree","new-child","--repo","selected"])?;
    let mut forged = new.clone();
    forged["_helperTurn"]["target"]["repo"] = json!(other);
    assert!(send(&forged).is_err());
    assert!(!db.root.join("worktrees").exists() || fs::read_dir(db.root.join("worktrees"))?.count()==0);
    let child = send(&new)?;
    let dispatch = assignment(db,&child)?;
    let child_path = Path::new(dispatch.s("worktree"));
    assert_eq!(dispatch["repository"],json!(repo));
    assert_eq!(dispatch["parent_workspace"],json!(task));
    assert_eq!(dispatch["base_branch"],"main");
    assert_eq!(workers::git(child_path,&["rev-parse","HEAD"])?,main);
    let reused = send(&prepare(&caller,&["--worktree",&format!("id:{}",child.s("chat"))])?)?;
    assert_eq!(reused["worktree"]["path"],json!(child_path));
    fake_terminal(db,&child,"child")?;
    db.exec("UPDATE chats SET pid=42 WHERE id=?", params![child["chat"]])?;
    db.exec("UPDATE dispatches SET ready=? WHERE id=?", params![now(),child["dispatchId"]])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", params![child["message"]])?;
    let next = db.chat(child.s("chat"))?;
    assert!(prepare(&next,&["--worktree","id:other"]).is_err());
    let top = send(&prepare(&next,&["--worktree","new-top-level"])?)?;
    let top_dispatch = assignment(db,&top)?;
    assert!(top_dispatch["parent_workspace"].is_null());
    assert_eq!(top_dispatch["repository"],json!(repo));
    let owner = launch(db,json!({"from":lab.a["chat"],"spec":"owner","worktree":"new-child","repo":"selected"}))?;
    assert_eq!(assignment(db,&owner)?["repository"],"selected");
    fake_terminal(db,&owner,"direct")?;
    db.exec("UPDATE chats SET pid=43 WHERE id=?", params![owner["chat"]])?;
    db.exec("UPDATE dispatches SET ready=? WHERE id=?", params![now(),owner["dispatchId"]])?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", params![owner["message"]])?;
    let direct = db.chat(owner.s("chat"))?;
    assert!(prepare(&direct,&["--worktree","id:other"]).is_err());
    let nested = send(&prepare(&direct,&["--worktree","new-child"])?)?;
    assert_eq!(assignment(db,&nested)?["repository"],json!(repo));
    let count = || db.one("SELECT count(*) AS n FROM dispatches",[]);
    let before = count()?;
    db.exec("UPDATE task_folders SET members=?",params![json!([selected,excluded])])?;
    assert!(send(&new).is_err());
    assert!(prepare(&next,&["--worktree","id:other"]).is_err());
    db.exec("UPDATE task_folders SET members=?",params![json!([selected])])?;
    db.exec("UPDATE pod_projects SET revision=2,data=json_set(data,'$.revision',2)",[])?;
    assert!(send(&new).is_err());
    assert_eq!(before,count()?);
    Ok(())
}
