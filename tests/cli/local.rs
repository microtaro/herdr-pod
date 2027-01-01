//! Owner commands over stdin with a private database and an empty PATH.
use super::*;

cases!(local:
    checked_chat_destinations,
    home_mail_and_plans,
    dated_fact_compatibility,
    memory_interleaved,
    undo_tidy_keep_new,
    home_folder_reservation,
    former_group_seat,
    recorded_status_and_sleeping_caller,
    generated_mutation_receipts,
    reset_scopes_and_stale_preview,
    group_operation_isolated,
    group_serve_contention,
    group_serve_running_contention,
    group_machine_images_and_idle_shutdown,
    launch_queries_require_current_listener,
    group_delivery_and_membership,
    permanent_deletion_and_group_children,
    facts_crlf_conflicts_and_undo,
    owner_tasks_without_bots,
    paging_and_automation_replay,
    rerun_occurrence,
    mail_targeting_and_consumption,
    orchestration_mail_flags_and_reopened_card,
    mail_receipts_and_filters,
    profile_versions_and_template_selection,
    proposal_runtime_restart,
    proposal_machine_runtime,
    proposal_machine_isolation,
    subscription_and_tools,
    look_and_start,
    suggested_card_age_and_recall,
    profile_source_session_and_viewer,
    task_order_and_decision_replay,
    coordinator_capacity_and_pause,
    items_and_scope,
    session_kickoff_and_group_settings,
    two_sibling_answers_keep_questions,
    package_and_avatar,
    selected_package_no_implicit_skills_or_live_jobs,
    abandon_context_never_stops_neighbor,
    activity_visible_cursor_and_new_events,
    archive_roundtrip,
    orca_arguments,
    owner_batch_versions,
    item_edits_and_questions,
    item_attachment_and_explicit_delivery,
    item_answer_subset,
    item_snooze_and_reassign,
    item_filters_and_cursors,
    bounded_package_drafts,
    reviewed_documents,
    import_cards_and_home_rotation,
    bulk_folders,
    transfer_rollback,
);

fn pair(t: &Lab) -> [V; 2] {
    ["主", "東"].map(|name| t.create_bot(json!({"takingOver":true,"name":name})))
}

fn checked_chat_destinations(t: &Lab) {
    // Enter through the owner RPC used by the confirmation button.
    let bot = t.call("bot.save", json!({"name":"分岐元"}));
    let source = text(&bot["chat"]);
    let db = t.db();
    let runs = [1, 2].map(|n| {
        db.execute("INSERT INTO runs(chat,title,created) VALUES(?,'進行中',?)",rusqlite::params![source,n]).unwrap();
        let run = db.last_insert_rowid();
        db.execute("INSERT INTO gates(run,body,created) VALUES(?,'未回答',1)",[run]).unwrap();
        run.to_string()
    });
    db.execute("INSERT INTO messages(chat,role,body,created,delivery) VALUES(?,'agent','回答',1,'saved')",[source]).unwrap();
    let snapshot = t.chat(&bot["chat"]);
    let fork = t.call("chat.fork", json!({"chat":source,"id":db.last_insert_rowid(),
        "expectedEnvironment":snapshot["environmentId"],"expectedRoot":snapshot["root"]}));
    assert_eq!(fork["activeRuns"],json!([runs[1],runs[0]]));
    let owner = |id: &str| db.query_row("SELECT chat FROM runs WHERE id=?", [id], |r| r.get::<_,String>(0)).unwrap();
    let request = json!({"id":runs[0],"source":source,"chat":fork["chat"],
        "expectedEnvironment":snapshot["environmentId"],"expectedRoot":snapshot["root"]});
    for key in ["expectedEnvironment","expectedRoot","source","chat"] {
        let mut wrong = request.clone();
        wrong[key] = json!("other");
        t.reject("chat.useForkRun",wrong);
        assert_eq!(owner(&runs[0]),source);
    }
    let result = t.call("chat.useForkRun",request.clone());
    assert_eq!(result["previousCoordinator"],source);
    assert_eq!(owner(&runs[0]),text(&fork["chat"]));
    assert_eq!(owner(&runs[1]),source);
    t.reject("chat.useForkRun",request);
    t.check_db();
    #[cfg(unix)]
    checked_manual_machine(t);
}

#[cfg(unix)]
fn checked_manual_machine(t: &Lab) {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    let a = Lab::new("local");
    let b = Lab::new("local");
    let bot = a.call("bot.save",json!({"name":"表示中"}));
    let other = b.call("bot.save",json!({"name":"同名の別ホスト"}));
    let duplicate = b.call("chat.new",json!({"bot":other["bot"],"title":"別の会話"}));
    let id = text(&bot["chat"]);
    b.db().execute("UPDATE chats SET id=? WHERE id=?",[id,text(&duplicate["chat"])]).unwrap();
    // Simulate a second installation with identical Bot and chat IDs.
    let bid = text(&bot["bot"]);
    let manifest = path(&b.profile(&other["bot"])["home"]).join("bot.json");
    let mut record: V = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    record["id"] = bot["bot"].clone();
    fs::write(&manifest,record.to_string()).unwrap();
    let db = b.db();
    db.execute_batch("BEGIN; PRAGMA defer_foreign_keys=ON").unwrap();
    for field in ["bots SET id","chats SET bot","look_policy SET bot","revisions SET bot"] {
        db.execute(&format!("UPDATE {field}=?"),[bid]).unwrap();
    }
    db.execute_batch("COMMIT").unwrap();
    let policy = |lab: &Lab| lab.db().query_row(
        "SELECT json_extract(p.policy,'$.focus'),s.prompt FROM look_policy p JOIN schedules s ON s.id=p.job WHERE p.bot=?",
        [bid],|r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap();
    let initial = (policy(&a), policy(&b));
    let image = t.root.join("private.png");
    fs::write(&image,b"\x89PNG\r\n\x1a\n").unwrap();
    let hc = t.root.join("bin/hc");
    let route = t.root.join("route");
    for (core,lab) in [("a",&a),("b",&b)] {
        fs::write(t.root.join(format!("db-{core}")),format!("{}\n",lab.home.display())).unwrap();
        fs::write(t.root.join(format!("old-{core}")),json!({"environment":lab.snapshot()["environmentId"]}).to_string()).unwrap();
    }
    // Only hc is simulated. The real desktop relay, machine-request, store and
    // wake path use the test executable. An old machine-id only reports its ID.
    fs::write(&hc,r#"#!/bin/sh
set -eu
read -r alias version < "$HOME/route"
case "$1" in
  machine) printf '{"machines":[{"name":"demo","state":"connected","id":"%s"}]}\n' "$alias";;
  run) printf '%s\n' "$HERDR_BOTS_HOME" >> "$HOME/launches"; printf '{"address":"t1"}\n';;
  get) printf 'null\n';;
  exec)
    core="$3"
    if [ "$core" = demo ]; then core="$alias"; fi
    read -r HERDR_BOTS_HOME < "$HOME/db-$core"
    export HERDR_BOTS_HOME
    if [ "$4" = -i ]; then
      /bin/cat > "$HOME/wire-$core"
      exec "$7" "$8" < "$HOME/wire-$core"
    fi
    [ "$7" = machine-id ]
    if [ "$version" = old ]; then exec /bin/cat "$HOME/old-$core"; fi
    if [ "$version" = swap ]; then printf 'b new\n' > "$HOME/route"; fi
    exec "$6" "$7";;
  *) exit 1;;
esac
"#).unwrap();
    fs::set_permissions(&hc,fs::Permissions::from_mode(0o700)).unwrap();
    let mut relay = rpc::Client::new(t);
    let mut call = |op: &str, method: &str, params: V| {
        let seq = relay.send(op,json!({"machine":"demo","cli":CLI,"request":{"method":method,"params":params}}));
        relay.finish(seq,15)
    };
    fs::write(&route,"a new\n").unwrap();
    let (ok, view) = call("machine.call","snapshot",json!({"chat":id}));
    assert!(ok,"{view}");
    assert_eq!(view["environmentId"],a.snapshot()["environmentId"]);
    let wire = t.root.join("wire-a");
    fs::remove_file(&wire).unwrap();
    let launches = t.root.join("launches");
    let request = json!({"chat":id,"body":"> Replying to my earlier message:\n> 元の文\n\n原稿",
        "expectedEnvironment":view["environmentId"],"expectedRoot":view["root"],"attachments":[image]});
    let count = |lab:&Lab| lab.db().query_row("SELECT count(*) FROM messages WHERE chat=? AND role='owner'",[id],|r| r.get::<_,i64>(0)).unwrap();
    for (mode,reason) in [("b old\n","更新"),("b new\n","変更"),("a old\n","更新")] {
        fs::write(&route,mode).unwrap();
        let (ok,err) = call("machine.callChecked","chat.sendChecked",request.clone());
        assert!(!ok && text(&err["error"]).contains(reason),"{err}");
        assert!(!wire.exists() && !t.root.join("wire-b").exists() && !launches.exists());
        for lab in [&a,&b] {
            assert_eq!(count(lab),0);
            assert!(!lab.home.join("attachments").exists());
        }
    }
    for method in ["project.environment","project.save","chat.take","bots.github.send","bots.update","note.save","bots.memory.save","history","note.read","bots.memory.undo","bots.memory.forget","bots.memory.edit","bots.tidyUp.now","bots.tidyUp.undo","bots.lookAround.lookNow","bots.lookAround.set","local.policy","bots.upNext.seen","bots.suggestions.dismiss","bots.suggestions.start","suggestion.accept"] {
        let data=json!({"bot":bot["bot"],"expectedEnvironment":view["environmentId"],"expectedRoot":view["root"],"body":"private","focus":"private","changes":{"DEMO":"private"}});
        for mode in ["b new\n","a old\n"] {
            fs::write(&route,mode).unwrap();
            assert!(!call("machine.callChecked",method,data.clone()).0);
            assert!(!wire.exists() && !t.root.join("wire-b").exists());
        }
        fs::write(&route,"a new\n").unwrap();
        let mut wrong=data;
        wrong["expectedRoot"]=json!("other");
        assert!(!call("machine.call",method,wrong).0);
        assert!(!wire.exists() && !t.root.join("wire-b").exists());
    }
    fs::write(&route,"b new\n").unwrap();
    for method in ["local.policy","bots.lookAround.set"] {
        assert!(!call("machine.call",method,json!({"bot":bid,"focus":"private"})).0);
        assert!(!wire.exists() && !t.root.join("wire-b").exists());
    }
    assert_eq!((policy(&a),policy(&b)),initial);
    fs::write(&route,"a new\n").unwrap();
    for method in ["local.policy","bots.lookAround.set"] {
        let (ok,reply) = call("machine.callChecked",method,json!({"bot":bid,"focus":method,
            "expectedEnvironment":view["environmentId"],"expectedRoot":view["root"]}));
        assert!(ok,"{reply}");
        assert_eq!(policy(&a),(method.to_owned(),format!("記録を確認 {method}")));
        assert_eq!(policy(&b),initial.1);
        assert!(!t.root.join("wire-b").exists());
        fs::remove_file(&wire).unwrap();
    }
    let memory = json!({"bot":bot["bot"],"expectedEnvironment":view["environmentId"],"expectedRoot":view["root"],"file":"MEMORY.md"});
    let (ok, doc)=call("machine.callChecked","note.read",memory.clone());
    assert!(ok && doc["id"]==bot["bot"] && doc["body"].is_string(),"{doc}");
    fs::remove_file(&wire).unwrap();
    let (ok, _)=call("machine.call","bots.memory.forget",json!({"callerSessionId":id,"fact":"x","expectedEnvironment":view["environmentId"],"expectedRoot":view["root"]}));
    assert!(!ok && !wire.exists());
    let (ok, _)=call("machine.callChecked","bots.memory.forget",merge(memory,json!({"callerSessionId":"absent-at-destination","fact":"testMissing"})));
    assert!(ok);
    fs::remove_file(&wire).unwrap();
    fs::write(&route,"a swap\n").unwrap();
    let (ok, rows)=call("machine.callChecked","project.list",json!({"expectedEnvironment":view["environmentId"],"expectedRoot":view["root"]}));
    assert!(ok && rows.is_array(),"{rows}");
    assert!(!t.root.join("wire-b").exists());
    let project_frame:V=serde_json::from_slice(&fs::read(&wire).unwrap()).unwrap();
    assert_eq!(project_frame["destination"],view["environmentId"]);
    fs::remove_file(&wire).unwrap();
    fs::write(&route,"a swap\n").unwrap();
    let (ok, sent) = call("machine.callChecked","chat.sendChecked",request);
    assert!(ok && sent["message"].is_number(),"{sent}");
    let frame:V = serde_json::from_slice(&fs::read(&wire).unwrap()).unwrap();
    assert_eq!(frame["destination"],view["environmentId"]);
    assert_eq!(frame["method"],"chat.sendChecked");
    assert_eq!(fs::read_to_string(&route).unwrap(),"b new\n");
    assert!(!t.root.join("wire-b").exists());
    assert!(a.home.join("attachments").is_dir());
    assert_eq!((count(&a),count(&b)),(1,0));
    assert_eq!(fs::read_to_string(&launches).unwrap(),format!("{}\n",a.home.display()));
    fs::write(&route,"a new\n").unwrap();
    let (ok, sent) = call("machine.call","chat.send",json!({"chat":id,"body":"従来の依頼"}));
    assert!(ok && sent["message"].is_number(),"{sent}");
    assert_eq!((count(&a),count(&b)),(2,0));
    let scope=json!({"botId":bid,"expectedEnvironment":view["environmentId"],"expectedRoot":view["root"]});
    let (ok,run)=call("machine.callChecked","bots.lookAround.lookNow",scope.clone());
    assert!(ok && run["started"]==true,"{run}");
    let db=a.db();
    db.execute("UPDATE messages SET delivery='running' WHERE id=?",[num(&run["message"])]).unwrap();
    db.execute("UPDATE look_runs SET sent=1 WHERE message=?",[num(&run["message"])]).unwrap();
    let suggest=|title:&str|a.call("bots.suggest",json!({"callerSessionId":run["sessionId"],"title":title,"why":"確認","ask":title}));
    let first=suggest("甲");
    let second=suggest("乙");
    let (ok,state)=call("machine.callChecked","bots.upNext.seen",scope.clone());
    assert!(ok && state["count"]==2,"{state}");
    for (method,row) in [("bots.suggestions.start",first),("bots.suggestions.dismiss",second)] {
        let (ok,r)=call("machine.callChecked",method,merge(scope.clone(),json!({"suggestionId":row["suggestion"]["id"],"expectedHome":id})));
        assert!(ok,"{r}");
        if method=="bots.suggestions.start"{assert_eq!(r["ask"],"甲");}
    }
    assert_eq!(b.db().query_row("SELECT count(*) FROM suggestions",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert!(!t.root.join("wire-b").exists());
    // Wait for the machine-request listener to release its own private descriptor.
    let until = Instant::now() + Duration::from_secs(25);
    while fs::read_dir(a.home.join(".runtime")).unwrap().next().is_some() {
        assert!(Instant::now() < until,"machine-request listener did not exit");
        thread::sleep(Duration::from_millis(100));
    }
}

fn recorded_status_and_sleeping_caller(t: &Lab) {
    let [a, b] = pair(t);
    let from = format!("orca_session_id:{}", text(&a["chat"]));
    let to = format!("orca_session_id:{}", text(&b["chat"]));
    t.reject("orchestration.check", json!({"terminal":from,"peek":true}));
    t.reject(
        "orchestration.ask",
        json!({"from":from,"to":to,"question":"依頼","wait":false}),
    );
    let op = "orchestration.send";
    let note = json!({"from":from,"to":to,"type":"status","subject":"進捗","body":"原文保持"});
    t.reject(op, note.clone());
    let add = |title: &str| {
        t.call(
            "bots.items.add",
            json!({"chat":a["chat"],"title":title,"status":"planned"}),
        )["itemId"]
            .clone()
    };
    let id = add("一つ目");
    let posted = t.call(op, note.clone());
    assert_eq!(posted["messages"], json!([]));
    assert_eq!(posted["recorded"]["item"], id);
    assert_eq!(posted["recipients"], 0);
    let mut retry = note.clone();
    retry["retryRequest"] = posted["mutation"]["requestId"].clone();
    assert_eq!(t.call(op, retry)["mutation"]["replayed"], true);
    add("二つ目");
    t.reject(op, note.clone());
    let mut explicit = note;
    explicit["to"] = json!("bot:東");
    explicit["item"] = id.clone();
    explicit["body"] = json!("次の段階");
    assert_eq!(t.call(op, explicit.clone())["recorded"]["item"], id);
    explicit["files"] = json!(["未送信"]);
    t.reject(op, explicit);
    let db = t.db();
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM events WHERE item=? AND kind='comment' AND actor='bot-status'",
            [num(&id)],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM messages WHERE chat=? AND role IN ('peer','notice')",
            [text(&b["chat"])],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

fn generated_mutation_receipts(t: &Lab) {
    let [a, _] = pair(t);
    let c = &a["chat"];
    let created = t.call("orchestration.runCreate", json!({"chat":c,"title":"計画"}));
    let run = created["run"]["localId"].clone();
    let key = &created["mutation"]["requestId"];
    assert!(key.as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(created["mutation"]["replayed"], false);
    let retry = t.call(
        "orchestration.runCreate",
        json!({"chat":c,"title":"計画","retryRequest":key}),
    );
    assert_eq!(retry["mutation"], json!({"requestId":key,"replayed":true}));
    assert_eq!(retry["run"]["localId"], run);
    t.reject(
        "orchestration.runCreate",
        json!({"chat":c,"title":"変更","requestId":key}),
    );
    let receipt = t.call("orchestration.requestShow", json!({"request":key}));
    assert_eq!(receipt["state"], "completed");
    assert_eq!(receipt["receipt"]["mutation"], created["mutation"]);

    // Only auto-issued completed receipts age out. A missing retry never
    // starts another run, even after the original result has expired.
    let db = t.db();
    db.execute(
        "UPDATE mutations SET updated=0 WHERE request_id=?",
        [text(key)],
    )
    .unwrap();
    db.execute_batch("INSERT INTO mutations VALUES ('provided','test','',0,0,'{}',0,0),
        ('in-flight','test','',0,0,NULL,1,0);
        WITH RECURSIVE ids(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM ids WHERE i < 9999)
        INSERT INTO mutations SELECT 'old-'||i,'test','',0,strftime('%s','now')*1000,'{}',1,0 FROM ids;").unwrap();
    t.call(
        "orchestration.runCreate",
        json!({"chat":c,"title":"次の計画"}),
    );
    assert_eq!(
        t.call("orchestration.requestShow", json!({"request":key}))["state"],
        "absent"
    );
    t.reject(
        "orchestration.runCreate",
        json!({"chat":c,"title":"計画","retryRequest":key}),
    );
    let count = |q: &str| db.query_row(q, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(
        count("SELECT count(*) FROM mutations WHERE request_id IN ('provided','in-flight')"),
        2
    );
    assert_eq!(
        count("SELECT count(*) FROM mutations WHERE generated=1"),
        9937
    );
    assert_eq!(count("SELECT count(*) FROM runs"), 2);
}

// Fixture for preview and monotonic-id tests. Real card writes need a live caller.
fn saved_import(t:&Lab,chat:&V,body:&str) -> i64 {
    let db=t.db();
    db.execute("INSERT INTO messages(chat,role,body,created,delivery,purpose) VALUES(?,'import',?,1,'saved','done')",
        [text(chat),body]).unwrap();
    db.last_insert_rowid()
}

fn reset_scopes_and_stale_preview(t: &Lab) {
    let [a, b] = pair(t);
    let c = &a["chat"];
    let op = "orchestration.reset";
    let run = t.call("orchestration.runCreate", json!({"chat":c,"title":"計画"}))["run"]["localId"]
        .take();
    let task = t.call(
        "orchestration.taskCreate",
        json!({"chat":c,"title":"計画内","run":run}),
    )["item"]
        .take();
    let regular = t.call("bots.items.add", json!({"chat":c,"title":"通常"}))["itemId"].take();
    t.reject("bots.import.plan",json!({"chat":c,"body":"通常メッセージ"}));
    saved_import(t,c,"通常メッセージ");
    t.call(
        "orchestration.send",
        json!({"chat":c,"target":b["chat"],"body":"連絡"}),
    );
    let old = t.call(op, json!({"messages":true}));
    t.reject("bots.import.done", json!({"chat":c,"body":"取り込み"}));
    saved_import(t,c,"取り込み");
    // Use a real owner mutation to invalidate the preview revision.
    t.call("orchestration.gateCreate", json!({"run":run,"body":"判断"}));
    t.reject(op, json!({"messages":true,"confirm":old["confirm"]}));
    assert_eq!(t.clean(op, json!({"messages":true}))["messages"], 2);
    let db = t.db();
    assert_eq!(
        db.query_row("select count(*) from messages", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        rows(&t.call("orchestration.runShow", json!({"run":run}))["tasks"]).len(),
        1
    );
    let cleared = t.clean(op, json!({"tasks":true}));
    assert_eq!(cleared["items"], 1);
    assert_eq!(
        cleared["removed"],
        json!({"runs":1,"runIds":[run.to_string()],"tasks":1,"dispatches":0,"workers":0,"possiblyRunning":0})
    );
    let after = t.call(
        "orchestration.runShow",
        json!({"id":run.to_string(),"removed":true}),
    );
    assert_eq!(after["removedWork"]["tasks"], 1);
    assert_eq!(after["removedWork"]["entries"][0]["title"], "計画内");
    assert_eq!(after["removedWork"]["entries"][0]["deps"], json!([]));
    let ids = db
        .prepare("select id from items")
        .unwrap()
        .query_map([], |r| r.get::<_, i64>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    assert_eq!(ids, [num(&regular)]);
    assert_eq!(
        t.call("orchestration.runShow", json!({"run":run}))["gates"],
        json!([])
    );
    t.clean(op, json!({"all":true}));
    let after = t.call("orchestration.runList", json!({}));
    assert_eq!(rows(&after["runs"]).len(), 1);
    assert_eq!(after["runs"][0]["id"], "run_legacy_local");
    assert_eq!(after["runs"][0]["legacy"], 1);
    assert_eq!(
        t.call("bots.items.show", json!({"item":regular}))["item"]["title"],
        "通常"
    );
    assert_ne!(task, regular);
    assert_eq!(rows(&t.call("bots.list", json!({}))["bots"]).len(), 2);
}

fn group_operation_isolated(t: &Lab) {
    let [a, b] = pair(t);
    let bots = json!([a["bot"], b["bot"]]);
    let room = t.call("bots.groups.create", json!({"name":"定例","members":bots}))["room"].take();
    let thread = t.call(
        "bots.groups.newThread",
        json!({"room":room,"name":"別議題"}),
    )["room"]
        .take();
    let send = |body: &str, nonce: &str| {
        t.call(
            "bots.groups.send",
            json!({"room":room,"members":bots,"body":body,"nonce":nonce}),
        )
    };
    // Hold one recipient's launch lock. An RPC post must already be readable
    // and the other recipient must progress while this one is still waiting.
    let held = env::args().any(|s| s == "--runtime").then(|| {
        let chat: String = t
            .db()
            .query_row(
                "SELECT id FROM chats WHERE room=? ORDER BY seat,rowid LIMIT 1",
                [text(&room)],
                |r| r.get(0),
            )
            .unwrap();
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(t.home.join(format!("launch-{chat}.lock")))
            .unwrap();
        lock.lock().unwrap();
        (chat, lock)
    });
    let first = send("一件目", "group-a")["messageId"].take();
    let op = "bots.groups.turnRows";
    let read = || t.call(op, json!({"room":room,"operationId":"group-a"}))["items"].take();
    if let Some((chat, lock)) = held {
        let items = until(|| {
            let items = read();
            rows(&items)
                .iter()
                .any(|m| m["chat"] != chat && !text(&m["error"]).is_empty())
                .then_some(items)
        });
        assert_eq!(find(&items, "chat", &json!(chat))["error"], "");
        drop(lock);
    }
    send("二件目", "group-b");
    // The fixture deliberately lacks hc. Compare both lookup keys only
    // after the independently delivered turns have recorded that failure.
    let items = until(|| {
        let items = read();
        rows(&items)
            .iter()
            .all(|m| !text(&m["error"]).is_empty())
            .then_some(items)
    });
    assert_eq!(rows(&items).len(), 2);
    for m in rows(&items) {
        assert_eq!(m["root"], first);
        assert_eq!(m["body"]["blocks"][0]["text"], "一件目");
    }
    assert_eq!(
        t.call(op, json!({"room":room,"operationId":first}))["items"],
        items
    );
    assert_eq!(
        t.call(op, json!({"room":thread,"root":first}))["items"],
        json!([])
    );
}

fn permanent_deletion_and_group_children(t: &Lab) {
    let [a, b] = pair(t);
    let bots = json!([a["bot"], b["bot"]]);
    let room = t.call("bots.groups.create", json!({"name":"調査","members":bots}))["room"].take();
    let thread = t.call("bots.groups.newThread", json!({"room":room,"name":"子"}))["room"].take();
    t.call(
        "bots.groups.renameThread",
        json!({"room":thread,"name":"別件"}),
    );
    let args = json!({"room":room});
    assert_eq!(
        rows(&t.call("bots.groups.read", args.clone())["threads"]).len(),
        1
    );
    t.call(
        "bots.groups.send",
        json!({"room":room,"members":bots,"body":"処理"}),
    );
    t.reject("bots.groups.delete", args.clone());
    t.call("bots.groups.stop", args.clone());
    assert!(rows(&t.call("bots.groups.turnRows", args.clone())["messages"]).len() >= 2);
    assert_eq!(
        t.clean("bots.groups.delete", json!({"groupId":room}))["groups"],
        2
    );
    assert_eq!(t.call("bots.groups.list", json!({}))["rooms"], json!([]));
    t.call("bots.memory.edit", json!({"bot":a["bot"],"text":"記録"}));
    t.call("bots.lookAround.set", json!({"bot":a["bot"],"on":true}));
    t.call("bots.items.add", json!({"chat":a["chat"],"title":"保留"}));
    t.call(
        "orchestration.send",
        json!({"chat":a["chat"],"target":b["bot"],"body":"資料"}),
    );
    t.call(
        "orchestration.send",
        json!({"chat":b["chat"],"target":a["bot"],"body":"受領"}),
    );
    let mid: i64 = t
        .db()
        .query_row("select max(id) from messages", [], |r| r.get(0))
        .unwrap();
    let result = t.clean("bots.delete", json!({"botId":a["bot"],"deleteFolder":true}));
    assert!(path(&result["backup"]).join("MEMORY.md").is_file());
    assert_eq!(rows(&t.call("bots.list", json!({}))["bots"]).len(), 1);
    assert!(saved_import(t,&b["chat"],"新規") > mid);
}

fn facts_crlf_conflicts_and_undo(t: &Lab) {
    let [a, _] = pair(t);
    let bot = &a["bot"];
    let old = merge(t.profile(bot), json!({"bot":bot,"memory":"書き換え"}));
    for change in [
        json!({"project":t.root.join("project").join("elsewhere")}),
        json!({"expectedEnvironment":"wrong"}),
        json!({"memoryHash":null}),
        json!({"projectSecretGrants":["secret"]}),
        json!({"expectedVersion":-1}),
        json!({"botToken":"invalid"}),
    ] {
        t.reject("bots.update", merge(old.clone(), change));
    }
    let source = "# 記録\r\n- 2026-12-01 判断 · from: 相談\r\n```\r\n- code\r\n```\r\n| ---- |\r\n";
    t.call(
        "bots.update",
        merge(t.profile(bot), json!({"bot":bot,"memory":source})),
    );
    let doc = t.profile(bot);
    t.reject("bots.update", old);
    assert_eq!(doc["memory"], source);
    assert_eq!(rows(&doc["facts"]).len(), 1);
    let fact = &doc["facts"][0];
    assert_eq!(fact["source"], "相談");
    let rev = t.call(
        "bots.memory.edit",
        json!({"bot":bot,"fact":"判断","text":"決定","line":fact["line"]}),
    )["revision"]
        .take();
    assert_eq!(t.profile(bot)["memory"], source.replace("判断", "決定"));
    assert_eq!(
        t.call("bots.memory.edit", json!({"bot":bot,"text":"決定"}))["alreadyInMemory"],
        true
    );
    t.reject(
        "bots.memory.forget",
        json!({"bot":bot,"fact":"決定","memoryHash":doc["memoryHash"]}),
    );
    t.call("bots.memory.undo", json!({"bot":bot,"id":rev}));
    assert_eq!(t.profile(bot)["memory"], source);
    t.call(
        "bots.memory.forget",
        json!({"callerSessionId":a["chat"],"fact":"判断"}),
    );
    assert!(!text(&t.profile(bot)["memory"]).contains("判断"));
    assert!(rows(&t.call("bots.memory.history", json!({"bot":bot}))["history"]).len() > 2);
    t.db().execute("INSERT INTO suggestions(bot,body,created,state,kind,base) VALUES(?, '整理済み',1,'open','tidy',?)",
       [text(bot),text(&t.profile(bot)["memoryHash"])]).unwrap();
    let rev = t.call("suggestion.accept", json!({"id":1}))["revision"].take();
    assert_eq!(
        t.call("bots.tidyUp.get", json!({"bot":bot}))["last"]["revision"],
        rev
    );
    t.call("bots.tidyUp.undo", json!({"bot":bot,"id":rev}));
    assert!(text(&t.profile(bot)["memory"]).contains("code"));
}

fn owner_tasks_without_bots(t: &Lab) {
    for b in pair(t) {
        t.clean("bots.delete", json!({"bot":b["bot"]}));
    }
    let i = t.call("bots.items.add", json!({"title":"自分用","personal":true}))["itemId"].take();
    t.call("bots.items.owner.comment", json!({"item":i,"body":"記録"}));
    t.call(
        "bots.items.owner.status",
        json!({"items":[i.to_string()],"status":"working"}),
    );
    t.call("bots.items.owner.snooze", json!({"item":i,"minutes":1}));
    t.call("bots.items.owner.mark", json!({"item":i,"unseen":true}));
    t.call("bots.items.owner.opened", json!({"item":i}));
    assert_eq!(
        t.call("bots.items.owner.list", json!({"personal":true}))["items"][0]["id"],
        i
    );
    assert!(num(&t.call("bots.items.owner.show", json!({"item":i}))["item"]["seen"]) > 0);
    let b = t.create_bot(json!({"takingOver":true,"name":"新担当"}));
    t.call(
        "bots.items.owner.reassign",
        json!({"item":i,"bot":b["bot"],"planOnly":true}),
    );
    assert_eq!(
        t.call("bots.items.list", json!({"bot":b["bot"]}))["items"][0]["title"],
        "自分用"
    );
    t.call(
        "bots.items.done",
        json!({"item":i.to_string(),"reason":"終わり"}),
    );
    t.check_db();
}

fn rerun_occurrence(t: &Lab) {
    let [a, _] = pair(t);
    let c = &a["chat"];
    let job=t.call("automation.create",json!({"chat":c,"title":"以前","days":"daily","at":"09:00","prompt":"昨日","timezone":"Asia/Tokyo"}))["job"].take();
    let start = t.call("automation.runNow", json!({"job":job}));
    let first = &start["run"];
    let source = first["id"].as_str().unwrap();
    let retry = json!({"automationId":job.to_string(),"runId":source});
    t.reject("automation.rerun", retry.clone());
    // This offline fixture has no consumer. A queued job can be withdrawn by
    // Pod, but there is no started run for automation.cancelRun to cancel.
    let cancel = |id: &V| {
        let key = json!({"automationId":job.to_string(),"runId":id});
        t.reject("automation.cancelRun", key.clone());
        t.call(
            "job.cancel",
            json!({"job":job,"execution":text(id).parse::<i64>().unwrap()}),
        );
        t.call("automation.cancelRun", key)
    };
    let canceled = cancel(&first["id"]);
    assert_eq!(canceled["run"]["usage"]["status"], "unavailable");
    assert_eq!(
        canceled["run"]["usage"]["provider"],
        t.profile(&a["bot"])["agent"]
    );
    assert_eq!(
        canceled["run"]["usage"]["unavailableReason"],
        "run_not_finished"
    );
    assert!(canceled["run"]["usage"]["totalTokens"].is_null());
    t.call("automation.update",json!({"job":job,"chat":c,"title":"今","days":"daily","at":"09:00","prompt":"今日","timezone":"UTC"}));
    let next = t.call("automation.rerun", retry.clone())["run"].take();
    assert_eq!(next["title"], "今 run 2", "{next}");
    assert_eq!(next["scheduledTimezone"], "Asia/Tokyo");
    assert_eq!(next["scheduledFor"], first["scheduledFor"]);
    assert_eq!(next["trigger"], "manual");
    let msg = || {
        t.db()
            .query_row(
                "SELECT body FROM messages WHERE role='automation' ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    let body = msg();
    assert!(
        body.starts_with("今日\n\n[Pod")
            && body.contains("Asia/Tokyo")
            && body.contains("対象時刻"),
        "{body}"
    );
    assert_eq!(
        t.call("automation.rerun", retry.clone())["run"]["id"],
        next["id"]
    );
    cancel(&next["id"]);
    t.call("automation.update",json!({"job":job,"chat":c,"title":"次","days":"daily","at":"09:00","prompt":"/task run","timezone":"UTC"}));
    let third = t.call(
        "automation.rerun",
        json!({"automationId":job.to_string(),"runId":next["id"]}),
    )["run"]
        .take();
    assert_eq!(third["runNumber"], 3);
    assert_eq!(third["scheduledTimezone"], "Asia/Tokyo");
    assert_eq!(third["scheduledFor"], first["scheduledFor"]);
    assert_eq!(
        third["rerun"],
        json!({"sourceRunId":next["id"],"originalRunId":source})
    );
    assert_eq!(msg(), "/task run");
    assert_eq!(
        t.call("automation.rerun", retry.clone())["run"]["id"],
        third["id"]
    );
    cancel(&third["id"]);
    t.call("automation.delete", json!({"id":job.to_string()}));
    t.reject("automation.rerun", retry);
    t.check_db();
}
fn paging_and_automation_replay(t: &Lab) {
    let [a, _] = pair(t);
    let c = &a["chat"];
    let job = t.call(
        "automation.create",
        json!({
            "chat":c,"title":"朝","days":"weekdays","at":"09:00","prompt":"古い依頼",
            "bot":{"botId":a["bot"],"runsIn":"chat","resultsTo":"chat"}
        }),
    )["job"]
        .take();
    let args = json!({"job":job});
    t.call("automation.runNow", args.clone());
    t.reject(
        "automation.cancelRun",
        json!({"automationId":job.to_string(),"runId":"1","expectedOwner":{"selector":{"kind":"self"}}}),
    );
    t.call("job.cancel", json!({"job":job,"execution":1}));
    t.call(
        "automation.update",
        json!({
            "job":job,"chat":c,"title":"新","days":"daily","at":"09:00","prompt":"別の依頼"
        }),
    );
    t.call(
        "automation.rerun",
        json!({"job":job,"execution":1,"expectedOwner":{"selector":{"kind":"self"}}}),
    );
    assert_eq!(
        t.call("automation.show", args.clone())["executions"][0]["prompt"],
        "別の依頼"
    );
    let db = t.db();
    db.execute(
        "UPDATE messages SET delivery='failed' WHERE delivery='queued'",
        [],
    )
    .unwrap();
    let runs = t.call("automation.runs", args.clone());
    assert_eq!(rows(&runs["executions"]).len(), 2);
    for e in rows(&runs["executions"]) {
        assert_eq!(
            serde_json::from_str::<V>(text(&e["spec"])).unwrap()["title"],
            if e["id"] == 1 { "朝" } else { "新" }
        );
    }
    let again = json!({"execution":2,"chat":c});
    // A failed row alone does not establish that delivery never started.
    t.reject("bots.sendRunAgain", again.clone());
    let msg = &runs["executions"][0]["message"];
    db.execute(
        "INSERT OR REPLACE INTO timings(message,dispatch_failure) VALUES(?,'unconfirmed')",
        [num(msg)],
    )
    .unwrap();
    t.reject("bots.sendRunAgain", again.clone());
    db.execute(
        "UPDATE timings SET dispatch_failure='transport' WHERE message=?",
        [num(msg)],
    )
    .unwrap();
    t.reject("message.retry", json!({"id":msg,"chat":c}));
    t.reject(
        "bots.sendRunAgain",
        json!({"execution":2,"chat":c,"botId":"other"}),
    );
    // Even if the destination refuses, the claim survives a new CLI invocation.
    db.execute("UPDATE chats SET closed=1 WHERE id=?", [text(c)])
        .unwrap();
    t.reject("bots.sendRunAgain", again.clone());
    db.execute("UPDATE chats SET closed=0 WHERE id=?", [text(c)])
        .unwrap();
    let claimed = t.call("automation.runs", args.clone());
    assert_eq!(claimed["executions"][0]["runCard"]["resent"], 1);
    t.reject("bots.sendRunAgain", again);
    db.execute("WITH RECURSIVE nums(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM nums WHERE x<250)
        INSERT INTO messages(chat,role,body,created,delivery) SELECT ?,'owner','単語'||x,1,'saved' FROM nums",[text(c)]).unwrap();
    db.execute(
        "INSERT INTO executions(job,chat,message,created,prompt)
        SELECT ?,chat,id,1,body FROM messages WHERE role='owner'",
        [num(&job)],
    )
    .unwrap();
    for (op, key, mut query, count) in [
        ("bots.chats.search", "hits", json!({"query":"単語"}), 250),
        ("automation.runs", "executions", args.clone(), 252),
    ] {
        let mut ids = vec![];
        let mut cursor = V::Null;
        loop {
            query["before"] = cursor;
            let mut page = t.call(op, query.clone());
            ids.extend(rows(&page[key]).iter().map(|v| num(&v["id"])));
            cursor = page["next"].take();
            if cursor.is_null() || cursor == 0 {
                break;
            }
            assert!(ids.len() < count, "invalid next page for {op}");
        }
        assert_eq!(ids.len(), count);
        assert!(ids.windows(2).all(|p| p[0] > p[1]));
    }
    t.call("automation.delete", args);
    assert_eq!(t.call("automation.list", json!({}))["jobs"], json!([]));
}

fn mail_targeting_and_consumption(t: &Lab) {
    let [x, y] = pair(t);
    let (a, b) = (&x["chat"], &y["chat"]);
    let recipient = json!({"chat":b});
    let address = t.call("orchestration.sessionAddress", recipient.clone())["address"].take();
    assert_eq!(
        t.call("orchestration.callerShow", recipient.clone())["chat"],
        *b
    );
    assert_eq!(
        t.call("orchestration.partyLocation", json!({"chat":a}))["bot"],
        x["bot"]
    );
    let message = t.call(
        "orchestration.ask",
        json!({"requestId":"check-mail","manual":true,"chat":a,"target":address,"body":"確認"}),
    )["message"]
        .take();
    assert_eq!(
        t.call("orchestration.brief", recipient.clone())["mail"][0]["id"],
        message
    );
    assert_eq!(
        t.call("orchestration.check", json!({"terminal":b,"peek":true}))["messages"][0]["body"],
        "確認"
    );
    t.call("orchestration.check", recipient.clone());
    let history = t.call("orchestration.inbox", json!({"terminal":b}));
    assert_eq!(history["messages"][0]["id"], message.to_string());
    assert_eq!(history["messages"][0]["sequence"], message);
    assert_eq!(history["messages"][0]["run_id"], "run_unbound");
    let unbound = t.call("orchestration.runShow", json!({"id":"run_unbound"}));
    assert_eq!(unbound["run"]["consumer_generation"], 0);
    assert_eq!(
        t.call("orchestration.runList", json!({}))["runs"][0],
        unbound["run"]
    );
    t.reject("orchestration.runUse", json!({"from":b,"id":"run_unbound"}));
    assert_eq!(
        history["messages"][0]["delivery_contract"],
        "current_delivery"
    );
    assert_eq!(history["messages"][0]["read"], 1);
    assert_eq!(
        t.call("orchestration.check", json!({"terminal":b,"peek":true}))["count"],
        0
    );
    assert_eq!(
        t.call("orchestration.inbox", json!({"terminal":b,"limit":0}))["count"],
        0
    );
    let reply = |chat: &V, body: &str| json!({"chat":chat,"body":body,"message":message});
    t.reject("orchestration.reply", reply(a, "別人"));
    t.call("orchestration.reply", reply(b, "返答"));
    assert_eq!(
        t.call("bots.request.outcome", json!({"chat":a,"message":message}))["answer"],
        "返答"
    );
    assert_eq!(
        t.call("orchestration.requestShow", json!({"request":"check-mail"}))["receipt"]["message"],
        message
    );
    t.reject("orchestration.reply", reply(b, "重複"));
}

fn subscription_and_tools(t: &Lab) {
    let [a, b] = pair(t);
    let c = &a["chat"];
    let sub = "orchestration.workerApprovalsSubscribe";
    let token = t.call(sub, json!({"chat":c}));
    let args = json!({"chat":c,"cursor":token["cursor"],"subscription":token["subscription"]});
    assert_eq!(t.call(sub, args.clone())["changed"], false);
    let pending = t.begin(sub, merge(args, json!({"waitMs":3000})));
    thread::sleep(std::time::Duration::from_millis(50));
    t.db()
        .execute(
            "insert into approvals(id,chat,description,created) values('test',?,'確認',1)",
            [text(c)],
        )
        .unwrap();
    let (ok, event) = pending.finish(4);
    assert!(ok, "{event}");
    assert_eq!(event["changed"], true);
    assert_eq!(event["data"]["approvals"][0]["description"], "確認");
    let dock = t.call("orchestration.workerDockSubscribe", json!({"chat":c}));
    use std::io::{BufRead, BufReader};
    let live_args = json!({"chat":c,"subscription":token["subscription"]});
    #[cfg(windows)]
    let mut live = t
        .command(CLI)
        .args([sub, &live_args.to_string(), "--stream"])
        .spawn()
        .unwrap();
    #[cfg(unix)]
    let mut live = t
        .command("/usr/bin/timeout")
        .args(["15", CLI, sub, &live_args.to_string(), "--stream"])
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(live.stdout.take().unwrap()).lines();
    let mut frame = || serde_json::from_str::<V>(&reader.next().unwrap().unwrap()).unwrap();
    assert_eq!(frame()["type"], "begin");
    assert_eq!(frame()["type"], "complete");
    for sid in [&token["subscription"], &dock["subscription"]] {
        assert_eq!(
            t.call(
                "orchestration.workerApprovalsUnsubscribe",
                json!({"subscription":sid})
            )["ended"],
            true
        );
    }
    assert_eq!(frame()["type"], "end");
    assert!(live.wait().unwrap().success());
    let bot = &a["bot"];
    let params = json!({"bot":bot,"name":"接続"});
    let with = |opt: V| merge(params.clone(), opt);
    let mut rev = t.call("bots.tools.context", params.clone())["revision"].take();
    for op in ["bots.tools.add", "bots.tools.update"] {
        rev = t.call(
            op,
            with(json!({"revision":rev,"server":{"command":"test"}})),
        )["revision"]
            .take();
    }
    assert_eq!(
        t.call("bots.tools.details", params.clone())["server"]["command"],
        "test"
    );
    t.reject("bots.tools.remove", with(json!({"revision":1})));
    rev = t.call("bots.tools.remove", with(json!({"revision":rev})))["revision"].take();
    assert_eq!(
        t.call("bots.tools.list", params.clone())["servers"],
        json!([])
    );
    let enable = "bots.tools.setHostMcpServers";
    t.reject(enable, with(json!({"servers":{"不明":{}},"revision":rev})));
    let config = json!({"有効":{"command":"abc"}});
    let preview = t.call("host.tools", json!({"servers":config}));
    t.call(
        "host.tools",
        json!({"servers":config,"confirm":preview["confirm"]}),
    );
    assert_eq!(
        t.call("bots.tools.list", params.clone())["servers"],
        json!([])
    );
    let granted = t.call(enable, with(json!({"enabled":true,"revision":rev})));
    assert_eq!(granted["servers"][0]["name"], "有効");
    let change = t.call("host.tools", json!({"servers":{}}));
    t.call(enable, json!({"bot":b["bot"],"revision":1,"enabled":true}));
    t.reject(
        "host.tools",
        json!({"servers":{},"confirm":change["confirm"]}),
    );
    t.reject(
        "bots.tools.connect",
        json!({"bot":bot,"revision":granted["revision"],"name":"有効","request":"abc"}),
    );
    assert!(!rows(&t.call("bots.tools.problems", params.clone())["problemRows"]).is_empty());
    t.call(
        enable,
        with(json!({"enabled":false,"revision":granted["revision"]})),
    );
    assert_eq!(t.call("bots.tools.problems", params)["problems"], json!({}));
}

fn fake_look_seat(t:&Lab){
    fs::hard_link(t.fixture(),t.root.join("bin/hc").with_extension(env::consts::EXE_EXTENSION)).unwrap();
}

fn look_and_start(t: &Lab) {
    let [a, _] = pair(t);
    let bot = &a["bot"];
    #[cfg(unix)] {
        // The local fixture has an empty PATH until the simulated hc is installed.
        let failed=t.call("bots.lookAround.lookNow",json!({"bot":bot}));
        assert_eq!(failed["started"],false,"{failed}");
        assert!(failed["errors"].as_array().is_some_and(|v|!v.is_empty()));
        assert_eq!(t.db().query_row("SELECT delivery FROM current_looks WHERE message=?",[num(&failed["message"])],|r|r.get::<_,String>(0)).unwrap(),"failed");
    }
    fake_look_seat(t);
    let j = t.call(
        "bots.lookAround.set",
        json!({
            "botId":bot,"on":true,"every":"twice-daily","weekdaysOnly":true,"focus":"期限"
        }),
    );
    assert_eq!(
        t.call("automation.show", json!({"job":j["job"]}))["job"]["at"],
        "0 8,13 * * 1-5"
    );
    let run=t.call("bots.lookAround.lookNow", json!({"bot":bot}));
    assert_eq!(run["started"],true);
    let mid = run["message"].clone();
    let db = t.db();
    db.execute(
        "UPDATE messages SET delivery='running' WHERE id=?",
        [num(&mid)],
    )
    .unwrap();
    let suggestion = |ask: &str| json!({"callerSessionId":run["sessionId"],"title":format!("案 {ask}"),"ask":ask,"why":"理由","link":format!("https://example.org/records/{}",ask)});
    t.reject("bots.suggest",suggestion("送信前"));
    db.execute("UPDATE look_runs SET sent=1 WHERE message=?",[num(&mid)]).unwrap();
    let mut wrong=suggestion("通常の会話");
    wrong["callerSessionId"]=a["chat"].clone();
    t.reject("bots.suggest",wrong);
    for k in 0..5 {
        t.call("bots.suggest", suggestion(&format!("確認{k}")));
    }
    t.reject("bots.suggest", suggestion("超過"));
    let unseen = || t.call("bots.upNext.unseen", json!({}))["bots"][0]["unseen"].take();
    assert_eq!(unseen(), 5);
    t.call("bots.upNext.seen", json!({"bot":bot,"through":3}));
    assert_eq!(unseen(), 2);
    t.call("bots.upNext.seen", json!({"botId":bot}));
    t.call(
        "bots.suggestions.dismiss",
        json!({"botId":bot,"suggestionId":"1"}),
    );
    db.execute(
        "UPDATE messages SET delivery='sent' WHERE id=?",
        [num(&mid)],
    )
    .unwrap();
    t.reject("bots.suggestions.start", json!({"id":2}));
    let start = json!({"bot":bot,"id":2,"send":true});
    let draft = t.call("bots.suggestions.start", start.clone());
    assert_eq!(draft, json!({"ask":"確認1"}));
    t.reject("bots.suggestions.start", start);
    assert_eq!(
        db.query_row("SELECT count(*) FROM items WHERE bot=?", [text(bot)], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    t.call("bots.tidyUp.now", json!({"bot":bot}));
    t.reject("bots.tidyUp.now", json!({"bot":bot}));
}

fn profile_source_session_and_viewer(t: &Lab) {
    let [a, _] = pair(t);
    let bot = &a["bot"];
    let source = t.root.join(".openclaw/workspace");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("SOUL.md"), "テスト").unwrap();
    let f = t.call("import.preview", json!({"review":true,"folder":source}));
    let b = t.create_bot(merge(f, json!({"name":"新規","importFolder":source})));
    let list = t.call("bots.import.sources", json!({}));
    assert!(
        rows(&list["sources"]).iter().any(|s| rows(&s["bots"])
            .iter()
            .any(|b| b["importedAs"]["botId"] == b["imported"][0]["bot"]
                && b["importedAs"].is_object()))
    );
    assert_eq!(
        t.call("bots.chat.open", json!({"bot":b["bot"]}))["chat"],
        b["chat"]
    );
    let choices = t.call("bots.agentChoices", json!({}));
    assert_eq!(choices["agents"], json!([]));
    assert!(choices.get("defaultAgent").is_none());
    assert_eq!(choices["unavailable"].as_object().unwrap().len(), 28);
    assert_eq!(choices["unavailable"]["antigravity"], "not-installed");
    assert_eq!(choices["unavailable"]["codex"], "not-installed");
    for name in [
        json!(null),
        json!(" "),
        json!("f\nr"),
        json!("🦀".repeat(33)),
    ] {
        t.reject("bots.agentChoices", json!({"proposedName":name}));
    }
    assert_eq!(choices["newChatAgents"], json!([]));
    assert_eq!(
        rows(&t.call("bots.roster", json!({"callerSessionId":a["chat"]}))["roster"]).len(),
        2
    );
    let roster = t.call("bots.roster", json!({"callerSessionId":a["chat"]}));
    assert!(
        rows(&roster["bots"])
            .iter()
            .filter(|r| r["id"] == *bot)
            .any(|r| r["specialty"].is_null())
    );
    let c = t.call("bots.session.start", json!({"bot":bot,"title":"つづき"}))["chat"].take();
    let adopt = "bots.chats.adoptContinuedHome";
    let swap = |next: &V| {
        t.call(
            adopt,
            json!({"botId":bot,"replacedSessionId":a["chat"],"nextSessionId":next}),
        )
    };
    assert_eq!(swap(&a["chat"]), json!({"adopted":false}));
    assert_eq!(swap(&b["chat"]), json!({"adopted":false}));
    assert_eq!(swap(&c), json!({"adopted":true}));
    assert_eq!(swap(&c), json!({"adopted":false}));
    assert_eq!(t.call("bots.chat.open", json!({"bot":bot}))["chat"], c);
    assert_eq!(t.call("bots.chats.open", json!({"chat":c}))["kind"], "home");
    t.reject(adopt, json!({"chat":c,"next":b["chat"]}));
    let tree = t.call("bots.chatTree", json!({"viewerChat":c}));
    assert_eq!(find(&tree["chats"], "id", &c)["tab"], true);
    t.reject("chat.tab", json!({"chat":c,"visible":false}));
    let side = &a["chat"];
    let tab = || {
        let tree = t.call("bots.chatTree", json!({"botId":bot}));
        let row = find(&tree["chats"], "id", side);
        assert_eq!(row["closed"], false);
        row["tab"].clone()
    };
    // The adopted Home replaces its predecessor's tab, keeping the old history available.
    assert_eq!(tab(), false);
    assert_eq!(t.call("bots.chats.open",json!({"chat":side}))["chat"], *side);
    assert_eq!(tab(), true);
    t.call("chat.tab", json!({"chat":side,"visible":false}));
    assert_eq!(tab(), false);
    assert_eq!(
        t.call("bots.chats.open", json!({"chat":side}))["focused"],
        false
    );
    assert_eq!(tab(), true);
    assert!(rows(&tree["chats"]).iter().all(|chat| chat["bot"] == *bot));
    assert_eq!(
        rows(&t.call("bots.chats.own", json!({"bot":bot}))["rows"]).len(),
        2
    );
    let own = t.call("bots.chats", json!({"viewerChat":c}));
    assert_eq!(rows(&own["chats"]).len(), 2);
    for id in [&c, &a["chat"]] {
        find(&own["chats"], "id", id);
    }
    t.reject("bots.chats", json!({"bot":b["bot"],"viewerChat":c}));
    t.call(
        "bots.takeOver",
        json!({"bot":bot,"home":true,"folder":t.root,"body":"調査"}),
    );
    let work = || t.call("bots.work.list", json!({"bot":bot}))["workspaces"].take();
    assert_eq!(work()[0]["folder"], json!(t.root));
    t.db()
        .execute(
            "UPDATE messages SET delivery='sent' WHERE delivery='queued'",
            [],
        )
        .unwrap();
    t.call("bots.work.forget", json!({"callerSessionId":c}));
    assert_eq!(work(), json!([]));
    let scan = t.call(
        "bots.skillProjects.scan",
        json!({"bot":bot,"projects":[source]}),
    );
    assert_eq!(rows(&scan["projects"]).len(), 1);
}

fn task_order_and_decision_replay(t: &Lab) {
    let [a, _] = pair(t);
    let run = t.call(
        "orchestration.runCreate",
        json!({"objective":"検証","from":a["chat"]}),
    )["run"]["localId"]
        .take();
    let add = |s: &str, deps: V| {
        t.call(
            "orchestration.taskCreate",
            json!({"run":run,"spec":s,"deps":deps.to_string()}),
        )["item"]
            .take()
    };
    let first = add("# **東** の [資料](./east.md) \n 集計", json!([]));
    let second = add("西", json!([]));
    let stem = "合計".repeat(79);
    let third = add(
        &format!("{stem}🌸の値"),
        json!([first.to_string(), second.to_string()]),
    );
    let all = || t.call("orchestration.taskList", json!({"run":run,"brief":true}))["tasks"].take();
    let tasks = all();
    assert_eq!(tasks[0]["title"], "東 の 資料");
    assert_eq!(tasks[0]["display_name"], "東 の 資料");
    assert_eq!(tasks[0]["spec_truncated"], false);
    assert_eq!(tasks[2]["spec"], format!("{stem}…"));
    assert_eq!(tasks[2]["spec_truncated"], true);
    assert_eq!(tasks[2]["status"], "pending");
    assert_eq!(
        t.call(
            "orchestration.taskList",
            json!({"run":run.to_string(),"status":"pending","ready":true})
        )["count"],
        2
    );
    let ask = |question: &str| {
        t.call(
            "orchestration.gateCreate",
            json!({"task":third,"question":question,"options":"[\"はい\",\"いいえ\"]"}),
        )["gateId"]
            .take()
    };
    let respond = |id: &V| json!({"id":id,"resolution":"はい"});
    let g = ask("端数を丸めるか");
    let h = ask("税込か");
    let answer = t.call("orchestration.gateResolve", respond(&g));
    // Submitting the same answer as a fresh request gets a new receipt.
    // Neither that submission nor an explicit retry can change the decision.
    let fresh = t.call("orchestration.gateResolve", respond(&g));
    let mut expected = answer.clone();
    assert_ne!(fresh["requestId"], answer["requestId"]);
    expected["requestId"] = fresh["requestId"].clone();
    expected["mutation"]["requestId"] = fresh["requestId"].clone();
    assert_eq!(fresh, expected);
    let mut replay = respond(&g);
    replay["retryRequest"] = answer["mutation"]["requestId"].clone();
    let mut saved = answer.clone();
    saved["mutation"]["replayed"] = json!(true);
    assert_eq!(t.call("orchestration.gateResolve", replay), saved);
    t.reject(
        "orchestration.gateResolve",
        json!({"id":g,"resolution":"いいえ"}),
    );
    assert_eq!(all()[2]["status"], "blocked");
    t.call("orchestration.gateResolve", respond(&h));
    assert_eq!(all()[2]["status"], "pending");
    let change = |id: &V, state: &str| {
        t.call(
            "orchestration.taskUpdate",
            json!({"run":run,"id":id,"status":state}),
        )
    };
    change(&first, "completed");
    change(&second, "failed");
    assert_eq!(all()[2]["status"], "pending");
    change(&second, "ready");
    change(&second, "completed");
    assert_eq!(all()[2]["status"], "ready");
    t.reject(
        "orchestration.taskUpdate",
        json!({"run":run,"id":third,"status":"dispatched"}),
    );
    change(&third, "pending");
    assert_eq!(all()[2]["status"], "pending");
    change(&third, "blocked");
    for result in ["確".repeat(201), "第一行\n第二行".to_owned(), "詳細".repeat(700)] {
        let updated=t.call("orchestration.taskUpdate",json!({"run":run,"id":third,"status":"blocked","result":result}));
        assert_eq!(updated["task"]["result"],result);
        let saved=t.call("orchestration.taskList",json!({"run":run}));
        assert_eq!(saved["tasks"][2]["result"],result);
    }
    let r = ask("続行");
    t.call("orchestration.gateResolve", respond(&r));
    assert_eq!(all()[2]["status"], "ready");
    t.call("orchestration.taskUpdate",json!({"run":run,"id":third,"status":"completed","result":"{\"provenance\":\"turn_failure\",\"value\":100}"}));
    assert_eq!(
        change(&third, "completed")["task"]["result"],
        "{\"provenance\":\"task_update\",\"value\":100}"
    );
}

fn coordinator_capacity_and_pause(t: &Lab) {
    let [a, b] = pair(t);
    let c = &a["chat"];
    let run = t.call(
        "orchestration.runCreate",
        json!({"chat":c,"title":"同時実行","maxConcurrent":1}),
    )["run"]["localId"]
        .take();
    let args = json!({"run":run});
    let show = || t.call("orchestration.runShow", args.clone());
    let active = |id: &V| {
        t.call("orchestration.sessionActiveRuns", json!({"sessionId":id}))["runIds"].take()
    };
    assert_eq!(active(c), json!([]));
    t.call("orchestration.runUse", json!({"chat":c,"run":run}));
    assert_eq!(
        t.call("orchestration.runCurrent", json!({"chat":c}))["current"]["id"],
        run
    );
    let [x, y] = [c, &b["chat"]].map(|id| {
        t.call(
            "orchestration.taskCreate",
            json!({"chat":id,"title":"作業","run":run}),
        )["item"]
            .take()
    });
    t.call(
        "orchestration.taskUpdate",
        json!({"item":x,"title":"先行作業","description":"動作確認"}),
    );
    // The coordinator has work before a scheduler starts. The assignee
    // on its own does not own a run binding.
    assert_eq!(active(c), json!([run.to_string()]));
    assert_eq!(active(&b["chat"]), json!([]));
    let gate = t.call(
        "orchestration.gateCreate",
        json!({"run":run,"body":"進めるか"}),
    )["gateId"]
        .take();
    assert_eq!(
        t.call("orchestration.gateList", args.clone())["gates"][0]["localId"],
        gate
    );
    assert_eq!(
        t.call("orchestration.gateList", json!({"run":run.to_string()}))["gates"][0]["localId"],
        gate
    );
    t.call("orchestration.coordinatorStart", args.clone());
    assert_eq!(
        t.call("orchestration.sessionActiveRuns", json!({"chat":c}))["runs"][0]["id"],
        run
    );
    assert_eq!(show()["dispatches"], json!([]));
    t.call(
        "orchestration.gateResolve",
        json!({"gate":gate,"answer":"了承"}),
    );
    let working = t.call(
        "orchestration.taskList",
        json!({"run":run,"state":"working"}),
    );
    assert_eq!(rows(&working["items"]).len(), 1);
    let d = &show()["dispatches"][0];
    assert_eq!(
        t.call("orchestration.dispatchShow", json!({"id":d["id"]}))["item"],
        x
    );
    t.call("orchestration.coordinatorStop", args.clone());
    t.db()
        .execute(
            "update messages set delivery='sent' where item=?",
            [num(&x)],
        )
        .unwrap();
    t.call("bots.items.done", json!({"item":x,"reason":"確認済み"}));
    let next_state = || t.call("bots.items.show", json!({"item":y}))["item"]["state"].take();
    assert_eq!(next_state(), "planned");
    t.call("orchestration.coordinatorStart", args.clone());
    assert_eq!(next_state(), "working");
    t.call(
        "orchestration.coordinatorStop",
        json!({"run":run,"cancel":true}),
    );
    assert_eq!(show()["run"]["state"], "canceled");
    assert_eq!(active(c), json!([]));
    t.check_db();
}

fn items_and_scope(t: &Lab) {
    let [a, b] = pair(t);
    let i = t.call("bots.items.add", json!({"chat":a["chat"],"title":"依頼"}))["itemId"].take();
    t.call(
        "bots.items.comment",
        json!({"item":i.to_string(),"text":"追記"}),
    );
    t.call(
        "bots.items.link",
        json!({"item":i.to_string(),"refs":["/tmp"]}),
    );
    t.call(
        "bots.items.reassign",
        json!({"item":i,"bot":b["bot"],"planOnly":true}),
    );
    t.reject("orchestration.dispatch", json!({"item":i}));
    t.call("item.send", json!({"item":i}));
    assert_eq!(
        t.call("bots.items.show", json!({"item":i}))["item"]["state"],
        "working"
    );
    t.db()
        .execute(
            "UPDATE messages SET delivery='sent' WHERE item=?",
            [num(&i)],
        )
        .unwrap();
    t.call(
        "bots.items.set",
        json!({"item":i.to_string(),"status":"waiting","reason":"確認中"}),
    );
    t.reject("bots.asks", json!({}));
    t.db()
        .execute(
            "UPDATE chats SET token='test-token' WHERE bot=? AND kind='home'",
            [text(&b["bot"])],
        )
        .unwrap();
    assert_eq!(
        t.call("bots.asks", json!({"botToken":"test-token"}))["questions"],
        json!([])
    );
    t.call(
        "bots.update",
        json!({"botToken":"test-token","botId":b["bot"],"updates":{"name":"確認者"}}),
    );
    t.db()
        .execute("UPDATE chats SET token=NULL WHERE token='test-token'", [])
        .unwrap();
    t.reject("bots.asks", json!({"botToken":"test-token"}));
    assert!(rows(&t.call("bots.activity", json!({"botId":b["bot"]}))["events"]).len() > 3);
    t.call(
        "bots.items.cancel",
        json!({"item":i.to_string(),"reason":"中止"}),
    );
    assert_eq!(
        t.call("bots.items.owner.show", json!({"item":i}))["links"][0]["target"],
        "/tmp"
    );
    t.reject("bots.items.show", json!({"item":i,"viewerChat":a["chat"]}));
    t.check_db();
}

fn session_kickoff_and_group_settings(t: &Lab) {
    assert_eq!(t.call("bots.templates.suggest", json!({}))["ok"], false);
    let [a, b] = pair(t);
    let new = t.create_bot(json!({"greet":true,"name":"始める"}));
    let db = t.db();
    db.execute(
        "update messages set delivery='failed' where chat=?",
        [text(&new["chat"])],
    )
    .unwrap();
    let own = json!({"botId":new["bot"],"chat":"new","takeOver":{"workspace":{"id":new["bot"],"name":"本人の作業場所"},"agents":["Codex"]}});
    let receipt = t.call("bots.takeOver", own.clone());
    assert_eq!(receipt["chat"], receipt["sessionId"]);
    let stored: (String, i64) = db
        .query_row(
            "SELECT agents,has_goal FROM takeover_notes WHERE message=?",
            [receipt["handoff"].as_i64().unwrap()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, (json!(["Codex"]).to_string(), 0));
    let mut other = own;
    other["folder"] = json!(t.home);
    t.reject("bots.takeOver", other);
    let kickoff = json!({"bot":new["bot"]});
    assert_eq!(
        t.call("bots.kickoff.retry", kickoff.clone())["retried"],
        true
    );
    assert_eq!(
        t.call("bots.kickoff.retry", kickoff.clone())["retried"],
        false
    );
    db.execute(
        "UPDATE messages SET delivery='sent' WHERE chat=?",
        [text(&new["chat"])],
    )
    .unwrap();
    let open = t.call("bots.chat.open", kickoff.clone());
    assert!(open["retried"].is_null());
    assert_eq!(
        t.call("bots.kickoff.retry", kickoff.clone())["retried"],
        true
    );
    assert_eq!(
        t.call("bots.kickoff.retry", json!({"botId":a["bot"]}))["retried"],
        false
    );
    let other = t.call("chat.new", json!({"bot":a["bot"],"title":"別件"}))["chat"].take();
    t.call("bots.chats.close", json!({"chat":other}));
    assert!(
        db.query_row("select closed from chats where id=?", [text(&other)], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
    t.call("bots.chats.seen", json!({"chat":a["chat"],"seen":0}));
    t.call("bots.chats.unseen", json!({"chat":a["chat"]}));
    t.call("bots.chat.reset", json!({"botId":a["bot"]}));
    let members = json!([a["bot"], b["bot"]]);
    let room = t.call(
        "bots.groups.create",
        json!({"name":"検査","members":members}),
    )["room"]
        .take();
    t.call(
        "bots.groups.update",
        json!({"room":room,"name":"検査2","members":members,"mode":"all"}),
    );
    t.call("bots.groups.reorder", json!({"kind":"room","ids":[room]}));
    let info = t.call("bots.groups.read", json!({"room":room}));
    assert_eq!(info["room"]["mode"], "all");
    assert_eq!(info["room"]["position"], 1);
}

fn two_sibling_answers_keep_questions(t: &Lab) {
    let [a, b] = pair(t);
    let third = t.create_bot(json!({"takingOver":true,"name":"西"}));
    let response = t.call(
        "orchestration.ask",
        json!({
            "chat":a["chat"],"body":"件数","manual":true,
            "targets":[{"chat":third["chat"],"body":"西の数"},{"chat":b["chat"],"body":"東の数"}]
        }),
    );
    let [first, second] = rows(&response["messages"]) else {
        panic!("{response}");
    };
    t.call(
        "orchestration.reply",
        json!({"message":second,"chat":b["chat"],"body":"14"}),
    );
    let db = t.db();
    let deliveries = db
        .prepare("select delivery from messages where reply_to=? and role='answer'")
        .unwrap()
        .query_map([num(second)], |r| r.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    assert_eq!(deliveries, ["held"]);
    t.call(
        "orchestration.reply",
        json!({"message":first,"chat":third["chat"],"body":"8"}),
    );
    let queued: i64 = db
        .query_row(
            "select count(*) from messages where delivery='queued' and role='answer' and root=?",
            [num(&response["root"])],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(queued, 2);
    for (msg, body) in [(first, "8"), (second, "14")] {
        assert_eq!(
            t.call("bots.request.outcome", json!({"message":msg}))["answer"],
            body
        );
    }
    t.reject(
        "orchestration.ask",
        json!({
            "chat":a["chat"],"body":"重複","targets":[third["chat"],third["chat"]],"manual":true
        }),
    );
}

fn package_and_avatar(t: &Lab) {
    let [a, _] = pair(t);
    let bot = &a["bot"];
    let dir = t.root.join("mods/bots");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.json"), "{}").unwrap();
    let image = Path::new(BASE).join("mods/bots/faces/A1.webp");
    let upload = t.call("bots.avatar.upload", json!({"home":t.root,"path":image}));
    let file = dir.join("portraits").join(text(&upload["portrait"]));
    assert_eq!(fs::read(image).unwrap(), fs::read(file).unwrap());
    let face = t.call("bots.avatar.read", json!({"bot":bot}));
    assert!(
        "A1 B1 D1 E1 F1 G1 H1 H2 I1 J1 K2 L2 M1 N1 O1 P3 Q1 R3 T1"
            .split_whitespace()
            .any(|id| face["face"] == id)
    );
    assert_eq!(
        t.call("bots.avatar.read", json!({"bot":bot}))["face"],
        face["face"]
    );
    let p = t.call("bots.share.prepare", json!({"bot":bot}));
    assert_eq!(
        t.call("bots.share.review", json!({"bot":bot}))["check"],
        p["check"]
    );
    let out = t.call("share.export", json!({"bot":bot,"check":p["check"]}));
    assert_eq!(
        t.call("bots.share.review", json!({"shareId":out["shareId"]}))["name"],
        "主"
    );
    t.reject("bots.share.review", json!({"shareId":"../escape"}));
    let role = json!({"botId":bot,"candidateId":p["candidateId"],"part":"soul"});
    t.call("bots.share.view", role.clone());
    assert_eq!(t.call("bots.share.view", out)["name"], "主");
    let rev = t.call("bots.avatar.read", json!({"botId":bot}));
    t.reject("bots.avatar.upload",json!({"botId":bot,"png":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aMf8AAAAASUVORK5CYII="}));
    // A 512 x 512 monochrome PNG at the minimum upload size.
    let input = json!({"botId":bot,"png":"iVBORw0KGgoAAAANSUhEUgAAAgAAAAIAAQAAAADcA+lXAAAANklEQVR42u3BAQEAAACCIP+vbkhAAQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB8G4IAAAFjdVCkAAAAAElFTkSuQmCC","expectedAvatarEpoch":rev["avatarEpoch"],"expectedAvatarRevision":rev["avatarRevision"]});
    let r = t.call("bots.avatar.upload", input.clone());
    t.reject("bots.avatar.upload", input);
    assert_eq!(
        t.call("bots.avatar.read", json!({"botId":bot}))["portrait"],
        r["portrait"]
    );
    t.reject("bots.share.view", role);
    t.reject("bots.avatar.upload", json!({"botId":bot,"png":"PQ=="}));
    t.reject("share.export", json!({"bot":bot,"check":"changed"}));
}

fn selected_package_no_implicit_skills_or_live_jobs(t: &Lab) {
    let [a, _] = pair(t);
    let bot = &a["bot"];
    let p = t.profile(bot);
    let home = path(&p["home"]);
    let skill = "skills/weekly/SKILL.md";
    let md = home.join(skill);
    fs::create_dir(md.parent().unwrap()).unwrap();
    fs::write(&md, "# 週報").unwrap();
    fs::write(home.join("memory/east.md"), "対象の拠点").unwrap();
    let job = t.call(
        "automation.create",
        json!({
            "chat":a["chat"],"title":"週報","prompt":"確認",
            "days":"weekdays","at":"08:30","enabled":true
        }),
    )["job"]
        .take();
    let args = json!({"bot":bot,"include":["skill/weekly","memory/east",format!("job/{job}")]});
    // A directory backup may include a local skill without frontmatter.
    // It is not a publishable archive.
    t.reject("bots.share.prepare", args.clone());
    let out = t.call("share.prepare", args.clone());
    let checked = merge(args.clone(), json!({"check":out["check"]}));
    let view = t.call(
        "bots.share.view",
        merge(checked.clone(), json!({"part":"skill/weekly"})),
    );
    assert_eq!(view["contents"], json!({(skill):"# 週報"}));
    assert_eq!(view["files"][0]["path"], skill);
    assert_eq!(view["files"][0]["text"], "# 週報");
    t.reject(
        "bots.share.view",
        merge(args, json!({"part":"skill/../history"})),
    );
    fs::write(&md, "変化").unwrap();
    t.reject("share.export", checked.clone());
    fs::write(&md, "# 週報").unwrap();
    let folder = t.call("share.export", checked)["folder"].take();
    let f = t.call("bots.share.review", json!({"folder":folder}));
    let new = t.create_bot(json!({
        "name":"コピー","importFolder":folder,"importHash":f["importHash"],"includeParts":true
    }));
    let imported = t.profile(&new["bot"]);
    let h = path(&imported["home"]);
    let notes: V =
        serde_json::from_slice(&fs::read(h.join("import/shared-setup.json")).unwrap()).unwrap();
    assert_eq!(notes["schedulesOff"], json!(["週報"]));
    assert!(notes["sharedBy"].is_null());
    assert_eq!(fs::read_to_string(h.join(skill)).unwrap(), "# 週報");
    assert_eq!(
        fs::read_to_string(h.join("memory/east.md")).unwrap(),
        "対象の拠点"
    );
    let jobs = |bot: &V| t.call("automation.list", json!({"bot":bot}))["jobs"].take();
    assert_eq!(jobs(&new["bot"])[0]["enabled"], 0);
    let plain =
        t.create_bot(json!({"name":"空","importFolder":folder,"importHash":f["importHash"]}));
    assert_eq!(t.profile(&plain["bot"])["skills"], json!([]));
    assert_eq!(jobs(&plain["bot"]), json!([]));
    let swapped = path(&folder).join(skill);
    fs::remove_file(&swapped).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(md, swapped).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(md, swapped).unwrap();
    t.reject("import.preview", json!({"review":true,"folder":folder}));
}

fn abandon_context_never_stops_neighbor(t: &Lab) {
    let [a, _] = pair(t);
    let c = &a["chat"];
    let run = t.call("orchestration.runCreate", json!({"chat":c,"title":"並行"}))["run"]["localId"]
        .take();
    for title in ["解除", "維持"] {
        t.call(
            "orchestration.taskCreate",
            json!({"chat":c,"title":title,"run":run}),
        );
    }
    t.call("orchestration.coordinatorStart", json!({"run":run}));
    let d = &t.call("orchestration.runShow", json!({"run":run}))["dispatches"][0];
    let key = json!({"id":d["id"],"settled":d["settled"]});
    assert_eq!(
        t.call("orchestration.workerAbandon", key.clone())["abandoned"],
        true
    );
    assert_eq!(
        t.call("orchestration.workerAbandon", key)["alreadySettled"],
        true
    );
    let db = t.db();
    let states = |sql: &str| {
        db.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        states("SELECT delivery FROM messages ORDER BY id"),
        ["canceled", "queued"]
    );
    assert_eq!(
        states("SELECT state FROM items ORDER BY id"),
        ["waiting", "working"]
    );
    t.check_db();
}

fn activity_visible_cursor_and_new_events(t: &Lab) {
    let [x, y] = pair(t);
    let bot = &x["bot"];
    let add = |chat: &V, title: &str| {
        t.call("bots.items.add", json!({"chat":chat,"title":title}))["itemId"].take()
    };
    let [a, b] = ["見積り", "依頼"].map(|title| add(&x["chat"], title));
    let other = add(&y["chat"], "他人");
    let visible = || t.call("bots.activity", json!({"bot":bot,"latest":true}))["events"].take();
    let events = visible();
    let [event, earlier] = rows(&events) else {
        panic!("{events}");
    };
    assert_eq!(event["item"], b);
    assert_eq!(earlier["item"], a);
    t.call(
        "bots.items.owner.opened",
        json!({"botId":bot,"seenEventId":earlier["id"].to_string()}),
    );
    let seen = rows(&visible())
        .iter()
        .map(|e| num(&e["seen"]) >= num(&e["updated"]))
        .collect::<Vec<_>>();
    assert_eq!(seen, [false, true]);
    let mark = "bots.items.owner.mark";
    let marks = |id: &V| {
        json!({"botId":bot,"marks":{
            (b.to_string()):{"cleared":event["id"]},(id.to_string()):{"unread":earlier["id"]}
        }})
    };
    t.reject(mark, marks(&other));
    assert_eq!(rows(&visible()).len(), 2);
    t.call(mark, marks(&a));
    let ids = || {
        rows(&visible())
            .iter()
            .map(|e| num(&e["item"]))
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(), [num(&a)]);
    t.call(
        "bots.items.owner.comment",
        json!({"item":b.to_string(),"text":"追加"}),
    );
    assert_eq!(visible()[0]["body"], "追加");
    let last_seen = visible()[0]["id"].to_string();
    t.reject(
        mark,
        json!({"items":[{"item":a},{"item":b,"event":event["id"]}]}),
    );
    assert_eq!(visible()[1]["seen"], 0);
    t.call(
        "bots.items.owner.snooze",
        json!({"items":[{"item":a},{"item":b}],"minutes":10}),
    );
    assert_eq!(visible(), json!([]));
    assert!(rows(&t.call("bots.activity", json!({"bot":bot}))["events"]).len() > 2);
    t.call("bots.items.owner.snooze", json!({"botId":bot,"items":[{"item":b.to_string(),"othersLastEventId":last_seen}],"until":null}));
    assert_eq!(ids(), [num(&b)]);
    t.call(
        mark,
        json!({"botId":bot,"marks":{},"clearedThrough":visible()[0]["id"].to_string()}),
    );
    assert_eq!(visible(), json!([]));
    t.call(
        "bots.items.owner.comment",
        json!({"item":b,"body":"再表示"}),
    );
    assert_eq!(visible()[0]["body"], "再表示");
}

fn archive_roundtrip(t: &Lab) {
    #[cfg(unix)]
    use std::os::unix::fs::{PermissionsExt, symlink};
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    let [a, _] = pair(t);
    let home = t.profile(&a["bot"]);
    let dir = path(&home["home"]).join("skills/weekly");
    fs::create_dir_all(dir.join("scripts")).unwrap();
    let markdown = "---\r\nname: weekly\r\ndescription: 集計\r\n---\r\n本文";
    fs::write(dir.join("SKILL.md"), markdown).unwrap();
    let cmd = dir.join("scripts/run.sh");
    fs::write(&cmd, "#!/bin/sh\necho ok\n").unwrap();
    #[cfg(unix)]
    fs::set_permissions(&cmd, fs::Permissions::from_mode(0o700)).unwrap();
    let data = [255, 0, 9, 12];
    let asset = dir.join("表.bin");
    fs::write(&asset, data).unwrap();
    let p = json!({"bot":a["bot"],"include":["skill/weekly"]});
    let draft = t.call("bots.share.prepare", p.clone());
    let export = merge(p.clone(), json!({"check":draft["check"]}));
    fs::write(&asset, [1, 0]).unwrap();
    t.reject("share.export", export.clone());
    fs::write(&asset, data).unwrap();
    let x = t.call("share.export", export);
    assert!(x["archive"].is_string(), "{x}");
    let review = t.call("bots.share.review", json!({"folder":x["archive"]}));
    assert!(
        rows(&review["review"]["files"])
            .iter()
            .all(|f| f["text"].is_string() && !text(&f["path"]).ends_with(".bin"))
    );
    assert!(review["review"]["leftOut"].to_string().contains("表.bin"));
    let dest=t.create_bot(json!({"name":"取込","importFolder":x["archive"],"importHash":review["importHash"],"includeParts":true}));
    let copied = path(&t.profile(&dest["bot"])["home"]).join("skills/weekly");
    assert_eq!(fs::read(copied.join("表.bin")).unwrap(), data);
    assert_eq!(
        fs::read_to_string(copied.join("SKILL.md")).unwrap(),
        markdown
    );
    assert_eq!(
        fs::read(copied.join("scripts/run.sh")).unwrap(),
        fs::read(&cmd).unwrap()
    );
    #[cfg(unix)]
    assert_eq!(
        fs::metadata(copied.join("scripts/run.sh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let archive = path(&x["archive"]);
    let mut bytes = fs::read(archive).unwrap();
    bytes.truncate(bytes.len() - 15);
    fs::write(archive, bytes).unwrap();
    t.reject("bots.share.review", json!({"folder":archive}));
    symlink(&asset, dir.join("scripts/leak")).unwrap();
    t.reject("bots.share.prepare", p);
}

fn bulk_folders(t: &Lab) {
    let [a, b] = pair(t);
    let p = json!([{"kind":"bot","id":b["bot"]},{"kind":"bot","id":a["bot"]}]);
    t.call(
        "folder.save",
        json!({"name":"調査","color":"#334455","icon":"●"}),
    );
    t.reject(
        "folder.save",
        json!({"old":"調査","name":"新","color":"bad"}),
    );
    t.call(
        "sidebar.apply",
        json!({"action":"move","entries":p,"folder":"調査"}),
    );
    let s = t.snapshot();
    assert_eq!(s["bots"][0]["id"], b["bot"]);
    let mut stale = p.clone();
    stale[1]["revision"] = json!(33);
    t.reject("sidebar.apply", json!({"action":"pause","entries":stale}));
    assert_eq!(t.snapshot()["bots"][0]["paused"], 0);
    for action in ["pause", "mute", "read", "unread", "resume", "unmute"] {
        t.call("sidebar.apply", json!({"action":action,"entries":p}));
        for bot in rows(&t.snapshot()["bots"]) {
            let key = match action {
                "pause" | "resume" => "paused",
                "mute" | "unmute" => "muted",
                _ => "folder",
            };
            assert_eq!(
                bot[key],
                match action {
                    "pause" | "mute" => json!(1),
                    "resume" | "unmute" => json!(0),
                    _ => json!("調査"),
                }
            );
        }
    }
}

fn transfer_rollback(t: &Lab) {
    let [a, b] = pair(t);
    fs::create_dir(&t.repo).unwrap();
    let chat = t.call(
        "bots.takeOver",
        json!({"bot":a["bot"],"folder":t.repo,"body":"旧"}),
    )["chat"]
        .take();
    t.db()
        .execute(
            "UPDATE messages SET delivery='sent' WHERE chat=?",
            [text(&chat)],
        )
        .unwrap();
    let s = t.snapshot();
    let w = &s["workspaces"][0];
    let e=t.reject("bots.takeOver",json!({"bot":b["bot"],"folder":t.repo,"space":"sp1","from":chat,"fromStamp":w["created"],"body":"新"}));
    assert!(e.contains("取り消し"), "{e}");
    let after = t.snapshot();
    assert_eq!(after["workspaces"], s["workspaces"]);
    assert_eq!(rows(&s["chats"]).len(), rows(&after["chats"]).len());
    assert_eq!(find(&after["chats"], "id", &chat)["closed"], 0);
}

fn owner_batch_versions(t: &Lab) {
    let [a, b] = pair(t);
    let add = |c: &V, title: &str| {
        t.call("bots.items.add", json!({"callerSessionId":c,"title":title}))["itemId"].to_string()
    };
    let x = add(&a["chat"], "確認");
    let y = add(&a["chat"], "実施");
    let z = add(&b["chat"], "別担当");
    let show =
        || t.call("bots.items.owner.show", json!({"botId":a["bot"],"item":x}))["item"].take();
    t.reject(
        "bots.items.link",
        json!({"item":x,"refs":["/tmp/test","terminal:123"]}),
    );
    assert_eq!(
        t.call("bots.items.show", json!({"item":x}))["links"],
        json!([])
    );
    t.call(
        "bots.items.owner.reassign",
        json!({"botId":a["bot"],"item":y,"assignee":{"kind":"owner"}}),
    );
    assert_eq!(
        t.call("bots.items.show", json!({"item":y}))["item"]["personal"],
        1
    );
    t.call("bots.items.reassign", json!({"item":y,"to":"owner"}));
    t.call(
        "bots.items.reassign",
        json!({"item":y,"to":"bot:主","planOnly":true}),
    );
    let before = show();
    for items in [
        json!([x, z]),
        json!([x, x]),
        json!([x,{"item":y.parse::<i64>().unwrap(),"revision":9999}]),
    ] {
        t.reject(
            "bots.items.owner.status",
            json!({"botId":a["bot"],"items":items,"status":"waiting","note":"確認中"}),
        );
        assert_eq!(show(), before);
    }
    t.call(
        "bots.items.owner.status",
        json!({"botId":a["bot"],"items":[x,y],"status":"waiting","note":"確認中"}),
    );
    assert_eq!(show()["state"], "waiting");
    assert_eq!(
        t.call("bots.items.show", json!({"item":y}))["item"]["state"],
        "waiting"
    );
}

fn orca_arguments(t: &Lab) {
    let [a, b] = pair(t);
    let bot = &a["bot"];
    let c = &a["chat"];
    for op in [
        "bots.activity",
        "bots.chatTree",
        "bots.chats",
        "bots.items.owner.list",
        "bots.memory.history",
        "bots.tidyUp.get",
        "bots.work.list",
        "bots.tools.list",
        "bots.tools.context",
        "bots.tools.problems",
        "bots.share.prepare",
    ] {
        t.call(op, json!({"botId":bot}));
    }
    t.call("bots.chats.search", json!({"botId":bot,"query":"主"}));
    let rev = t.call("bots.memory.edit", json!({"botId":bot,"text":"試し書き"}))["revision"].take();
    t.call(
        "bots.memory.undo",
        json!({"botId":bot,"id":rev.to_string()}),
    );
    t.call("orchestration.sessionActiveRuns", json!({"sessionId":c}));
    t.reject("bots.update", json!({}));
    t.reject("bots.update", json!({"bot":bot,"botId":b["bot"]}));
    t.reject("bots.create", json!({"botId":bot}));
    t.call(
        "bots.update",
        json!({"botId":bot,"updates":{"name":"新担当","avatarColor":"#225577"}}),
    );
    assert_eq!(t.profile(bot)["name"], "新担当");
    assert_eq!(
        t.call("bots.avatar.read", json!({"botId":bot}))["color"],
        "#225577"
    );
    assert_eq!(t.call("bots.chat.open", json!({"botId":bot}))["chat"], *c);
    assert_eq!(
        t.call("bots.chats.own", json!({"botIds":[bot]}))["chats"],
        json!({})
    );
    let other = t.call("chat.new", json!({"bot":bot,"title":"個別"}))["chat"].take();
    t.call("bots.chats.seen", json!({"sessionIds":[other,c]}));
    t.reject("bots.chats.close", json!({"chatIds":[other,b["chat"]]}));
    t.call("bots.chats.open", json!({"chatId":other,"botId":bot}));
    let mixed = t.call(
        "bots.chats.close",
        json!({"bot":bot,"chatIds":["unknown",other,b["chat"]]}),
    );
    assert_eq!(mixed["chats"][0]["status"],"refused");
    assert_eq!(mixed["chats"][1]["status"],"closed");
    assert_eq!(mixed["chats"][2]["status"],"refused");
    assert_eq!(t.call("bots.chats.close", json!({"chat":other}))["chats"][0]["status"],"already-closed");
    t.reject("bots.chats.open", json!({"chatId":other,"botId":bot}));
    let room = t.call(
        "bots.groups.create",
        json!({"name":"連携","botIds":[bot,b["bot"]]}),
    )["room"]
        .take();
    t.call(
        "bots.groups.reorder",
        json!({"groupId":room,"sidebarOrder":8}),
    );
    assert_eq!(
        t.call("bots.groups.read", json!({"groupId":room}))["room"]["position"],
        8
    );
    let thread = t.call("bots.groups.newThread", json!({"groupId":room}))["room"].take();
    t.call(
        "bots.groups.renameThread",
        json!({"groupId":room,"threadId":thread,"title":"検討"}),
    );
    t.call(
        "bots.groups.update",
        json!({"groupId":room,"revision":1,"name":"合同"}),
    );
    t.reject(
        "bots.groups.update",
        json!({"groupId":room,"revision":1,"name":"古い版"}),
    );
    for bad in [
        json!(["missing"]),
        json!([bot, "missing"]),
        json!([bot, bot]),
        json!("invalid"),
    ] {
        t.reject("bots.groups.send",json!({"groupId":room,"revision":2,"members":bad,"messageId":"eaf46db7-c504-454a-b7be-44702eabe955","text":"@everyone 誤送信"}));
    }
    t.reject(
        "bots.groups.send",
        json!({"groupId":room,"revision":1,"messageId":"eaf46db7-c504-454a-b7be-44702eabe955","text":"@東 確認"}),
    );
    t.call(
        "bots.groups.send",
        json!({"groupId":room,"revision":2,"messageId":"eaf46db7-c504-454a-b7be-44702eabe955","text":"@東 確認"}),
    );
    t.reject(
        "bots.groups.stop",
        json!({"groupId":room,"botId":"missing"}),
    );
    t.call("bots.groups.stop", json!({"groupId":room,"botId":bot}));
    t.call("bots.groups.stop", json!({"groupId":room}));
    t.reject("bots.groups.stop", json!({"groupId":"missing"}));
    let id=t.call("automation.create",json!({"callerSessionId":c,"agentId":"claude","dtstart":1736121600000_i64,"name":"毎週","prompt":"予定","rrule":"FREQ=WEEKLY;BYDAY=MO;BYHOUR=9;BYMINUTE=0"}))["job"].take();
    t.call(
        "automation.update",
        json!({"id":id.to_string(),"updates":{"name":"週一"}}),
    );
    assert_eq!(
        t.call("automation.show", json!({"id":id.to_string()}))["job"]["title"],
        "週一"
    );
    t.call(
        "automation.runs",
        json!({"automationId":id.to_string(),"expectedOwner":{"selector":{"kind":"self"}}}),
    );
    t.call("automation.delete", json!({"id":id.to_string()}));
    t.reject("automation.delete", json!({"id":id}));
    let run = t.call(
        "orchestration.runCreate",
        json!({"from":c,"objective":"目的"}),
    )["run"]["localId"]
        .take();
    let task = t.call(
        "orchestration.taskCreate",
        json!({"taskTitle":"手順","run":run.to_string(),"spec":"順番を決める"}),
    )["item"]
        .take();
    t.call(
        "orchestration.taskUpdate",
        json!({"id":task,"run":run,"title":"調査"}),
    );
    t.call("orchestration.runShow", json!({"id":run.to_string()}));
    t.call(
        "orchestration.taskUpdate",
        json!({"run":run.to_string(),"id":task.to_string(),"note":"作業のメモ"}),
    );
    t.call(
        "orchestration.runUse",
        json!({"id":run.to_string(),"from":c}),
    );
    t.call("orchestration.runCurrent", json!({"from":c}));
    t.call("orchestration.taskList", json!({"run":run.to_string()}));
    let gate = t.call(
        "orchestration.gateCreate",
        json!({"task":task.to_string(),"run":run.to_string(),"question":"開始しますか"}),
    )["gateId"]
        .take();
    t.call(
        "orchestration.gateResolve",
        json!({"id":gate.to_string(),"resolution":"はい","run":run.to_string()}),
    );
    let addr = t.call(
        "orchestration.sessionAddress",
        json!({"sessionId":b["chat"]}),
    )["address"]
        .take();
    t.call("orchestration.partyLocation", json!({"address":addr}));
    t.call(
        "orchestration.send",
        json!({"from":c,"to":addr,"type":"question","subject":"調査","body":"本日の予定"}),
    );
    t.call("bots.items.list", json!({"botId":bot}));
    t.call("bots.skillProjects.scan", json!({"botId":bot,"repoIds":[]}));
    t.reject(
        "bots.import.plan",
        json!({"callerSessionId":c,"plan":{"app":"OpenClaw","name":"移行","items":[{"group":"comes","what":"役割","why":"設定を継続"}]}}),
    );
    t.reject("bots.import.done",json!({"callerSessionId":c,"done":{"app":"OpenClaw","name":"移行","created":[],"stayed":[],"paused":0}}));
    t.call(
        "orchestration.ask",
        json!({"from":c,"to":addr,"question":"結果は？","manual":true}),
    );
}

fn item_snooze_and_reassign(t: &Lab) {
    let [a, b] = pair(t);
    let bot = &a["bot"];
    let chat = &a["chat"];
    let id=t.call("bots.items.add",json!({"title":"計算書","callerSessionId":chat,"links":["file:./data/../input.txt","file:~/output"]}))["uid"].take();
    let show = || t.call("bots.items.owner.show", json!({"item":id}));
    let before = show();
    let until = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 600000;
    let snooze = || json!({"botId":bot,"items":[{"item":id,"othersLastEventId":before["item"]["othersLastEventId"]}],"until":until});
    t.call(
        "bots.items.set",
        json!({"item":id,"callerSessionId":chat,"title":"領収書"}),
    );
    t.call("bots.items.owner.snooze", snooze());
    t.call(
        "bots.items.set",
        json!({"item":id,"callerSessionId":chat,"status":"waiting","note":"書類待ち"}),
    );
    assert_eq!(show()["item"]["snoozedUntil"], until);
    t.reject("bots.items.owner.snooze", snooze());
    let take = || {
        t.call(
            "bots.items.owner.reassign",
            json!({"botId":bot,"item":id,"assignee":{"kind":"owner"}}),
        )
    };
    take();
    assert_eq!(take()["unchanged"], true);
    assert_eq!(show()["item"]["snoozedUntil"], until);
    let held=show();
    for (op,mut input) in [
        ("bots.items.set",json!({"title":"書換え"})),
        ("bots.items.done",json!({})),
        ("bots.items.cancel",json!({"reason":"理由"})),
        ("bots.items.reassign",json!({"to":b["bot"]})),
    ] {
        input["item"]=id.clone();
        input["callerSessionId"]=chat.clone();
        t.reject(op,input);
        assert_eq!(show(),held);
    }
    t.call("bots.items.owner.reassign",json!({"botId":bot,"item":id,"assignee":{"kind":"bot","botId":b["bot"]},"note":"  引き継ぎ  "}));
    let after = show();
    assert!(after["item"]["snoozedUntil"].is_null());
    assert_eq!(after["item"]["status"], "waiting");
    let events = rows(&after["events"]);
    assert_eq!(events[events.len() - 2]["data"]["early"], true);
    assert_eq!(events.last().unwrap()["data"]["note"], "引き継ぎ");
    let home = t.profile(bot)["home"].take();
    let links = rows(&after["links"]);
    assert!(
        links
            .iter()
            .any(|l| l["target"] == json!(path(&home).join("input.txt")))
    );
    assert!(links.iter().any(|l| l["target"] == "~/output"));
    t.call("bots.items.set",json!({"callerSessionId":b["chat"],"item":id,"title":"引受済"}));
    assert_eq!(show()["item"]["title"],"引受済");
    let cancel = t.call(
        "bots.items.owner.status",
        json!({"botId":b["bot"],"items":[id],"status":"canceled","reason":"保留終了"}),
    );
    assert_eq!(cancel["items"][0]["woke"], false);
    t.reject(
        "bots.items.set",
        json!({"item":id,"callerSessionId":b["chat"],"status":"planned"}),
    );
    t.check_db();
}

fn item_answer_subset(t: &Lab) {
    let [a, _] = pair(t);
    let c = &a["chat"];
    let id = t.call(
        "bots.items.add",
        json!({"title":"確認","callerSessionId":c}),
    )["itemId"]
        .take();
    let show = || t.call("bots.items.owner.show", json!({"item":id,"botId":a["bot"]}));
    t.call(
        "bots.items.set",
        json!({"item":id,"callerSessionId":c,"status":"needs_you","ask":{"questions":[
        {"prompt":"**金額**","options":[{"label":"37"},{"label":"46"}]},
        {"prompt":"宛先","multi":true,"options":[{"label":"東"},{"label":"西"}]},
        {"prompt":"備考","options":[]}]}}),
    );
    let asked = show();
    let ids: Vec<String> = rows(&asked["questions"])
        .iter()
        .map(|q| q["id"].to_string())
        .collect();
    let first = json!({"item":id,"revision":asked["item"]["version"],"answers":{(ids[0].clone()):"", (ids[1].clone()):"東, 西", (ids[2].clone()):""}});
    t.call("item.answer", first.clone());
    t.reject("item.answer", first);
    let part = show();
    assert_eq!(part["item"]["status"], "working");
    assert_eq!(part["item"]["questionId"], asked["item"]["questionId"]);
    assert_eq!(part["questions"][1]["answer"], "東, 西");
    assert!(part["questions"][0]["answer"].is_null());
    assert!(part["questions"][2]["answer"].is_null());
    t.call("item.answer",json!({"item":id,"revision":part["item"]["version"],"skipRest":true,"answers":{(ids[0].clone()):"46",(ids[2].clone()):""}}));
    let result = show();
    assert!(result["item"]["questionId"].is_null());
    assert_eq!(result["questions"][0]["answer"], "46");
    assert_eq!(result["questions"][2]["canceled"], 1);
    let last = &rows(&result["events"]).last().unwrap()["data"];
    assert_eq!(last["text"], "金額 → 46");
    assert_eq!(last["skipped"], json!(["備考"]));
    assert_eq!(last["answeredText"], "**金額**\n宛先\n備考");
    t.check_db();
}

fn item_attachment_and_explicit_delivery(t: &Lab) {
    let a = t.create_bot(json!({"takingOver":true,"name":"確認役"}));
    let item = t.call(
        "item.add",
        json!({"chat":a["chat"],"title":"添付の確認","state":"planned"}),
    )["item"]
        .take();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("mods/bots/faces/A1.webp");
    let op = "bots.items.owner.comment";
    let db = t.db();
    let count = |sql: &str| {
        db.query_row(sql, [num(&item)], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let comments = "SELECT count(*) FROM events WHERE item=? AND kind='comment'";
    let messages = "SELECT count(*) FROM messages WHERE item=? AND role='owner'";
    t.reject(
        op,
        json!({"item":item,"body":"","files":[t.home.join("missing.png")],"plain":true}),
    );
    assert_eq!(count(comments), 0);
    t.call(
        op,
        json!({"item":item,"body":"","files":[file],"plain":true}),
    );
    assert_eq!(count(comments), 1);
    assert_eq!(count(messages), 0);
    let saved: String = db
        .query_row(
            "SELECT json_extract(detail,'$.images[0]') FROM events WHERE item=? AND kind='comment'",
            [num(&item)],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fs::read(saved).unwrap(), fs::read(&file).unwrap());
    let send = json!({"item":item,"text":"会話にも送る","files":[file],"plain":true,"requestId":"comment-1"});
    let receipt = t.call(op, send.clone());
    assert_eq!(t.call(op, send)["eventId"], receipt["eventId"]);
    assert_eq!(count(comments), 2);
    assert_eq!(count(messages), 1);
    assert_eq!(
        count(
            "SELECT count(*) FROM messages WHERE item=? AND body LIKE '%会話にも送る' AND json_array_length(attachments)=1"
        ),
        1
    );
}

fn item_edits_and_questions(t: &Lab) {
    let [a, b] = pair(t);
    let c = &a["chat"];
    let id=t.call("bots.items.add",json!({"title":"初稿","callerSessionId":c,"links":["file:src/lib.rs","dispatch:42","file:src/lib.rs"]}))["uid"].take();
    let show = || t.call("bots.items.owner.show", json!({"botId":a["bot"],"item":id}));
    assert_eq!(rows(&show()["links"]).len(), 2);
    t.call(
        "bots.items.link",
        json!({"item":id,"callerSessionId":c,"refs":["file:src/new.rs"],"check":true}),
    );
    let first = show();
    assert_eq!(rows(&first["links"]).len(), 2);
    let edit = json!({"item":id,"callerSessionId":c,"expectedVersion":first["item"]["version"],"description":"説明","title":"第二稿","doneMeans":"検証済み"});
    t.call("bots.items.set", edit.clone());
    let second = show();
    assert_eq!(second["item"]["title"], "第二稿");
    assert_eq!(second["item"]["doneMeans"], "検証済み");
    assert_eq!(second["item"]["status"], "planned");
    t.reject("bots.items.set", edit);
    t.reject(
        "bots.items.set",
        json!({"item":id,"callerSessionId":b["chat"],"title":"別担当"}),
    );
    t.reject(
        "bots.items.set",
        json!({"item":id,"status":"waiting","note":"a\nb"}),
    );
    t.reject("bots.items.done", json!({"item":id,"force":true}));
    assert_eq!(
        t.call("bots.items.set", json!({"item":id,"title":"第二稿"}))["unchanged"],
        true
    );
    assert_eq!(show(), second);
    t.call("bots.items.set",json!({"item":id,"callerSessionId":c,"description":"","status":"needs_you","ask":{"context":"資料","questions":[{"prompt":"候補","multi":true,"options":[{"label":"A","detail":"早い"},{"label":"B"}],"recommended":0}]}}));
    let asked = show();
    let q = &asked["item"]["questionId"];
    assert!(q.is_string());
    assert_eq!(asked["questions"][0]["recommended"], 1);
    assert_eq!(asked["questions"][0]["multi"], 1);
    assert_eq!(asked["item"]["description"], V::Null);
    t.reject(
        "bots.items.set",
        json!({"item":id,"status":"waiting","note":"返信待ち"}),
    );
    let p = json!({"item":id,"botId":a["bot"],"requestId":"q1","text":"補足","plain":true});
    let posted = t.call("bots.items.owner.comment", p.clone());
    assert_eq!(
        t.call("bots.items.owner.comment", p)["eventId"],
        posted["eventId"]
    );
    assert_eq!(show()["item"]["status"], "needs_you");
    t.reject(
        "bots.items.owner.comment",
        json!({"item":id,"text":"古い回答","questionId":"e9999"}),
    );
    t.call(
        "bots.items.owner.comment",
        json!({"item":id,"text":"A、B","questionId":q}),
    );
    assert_eq!(show()["questions"][0]["answer"], "A、B");
    assert_eq!(show()["item"]["status"], "working");
    t.call(
        "bots.items.done",
        json!({"item":id,"callerSessionId":c,"note":"終了"}),
    );
    t.reject("bots.items.set", json!({"item":id,"title":"閉じたまま"}));
    t.call(
        "bots.items.set",
        json!({"item":id,"title":"再開","status":"planned","doneMeans":""}),
    );
    assert_eq!(show()["item"]["title"], "再開");
    assert_eq!(show()["item"]["doneMeans"], V::Null);
    t.check_db();
}
fn item_filters_and_cursors(t: &Lab) {
    let [a, _] = pair(t);
    let add = |title| {
        t.call(
            "bots.items.add",
            json!({"callerSessionId":a["chat"],"title":title}),
        )["uid"]
            .take()
    };
    let one = add("初回");
    let two = add("2回目");
    let three = add("3回目");
    t.call("bots.items.cancel", json!({"item":three,"reason":"不要"}));
    let page = t.call(
        "bots.items.list",
        json!({"callerSessionId":a["chat"],"here":true,"limit":1}),
    );
    assert_eq!(page["items"][0]["uid"], two);
    assert_eq!(page["counts"]["canceled"], 1);
    let next = t.call(
        "bots.items.list",
        json!({"botId":a["bot"],"cursor":page["nextCursor"]}),
    );
    assert_eq!(next["items"][0]["uid"], one);
    let closed = t.call(
        "bots.items.owner.list",
        json!({"botId":a["bot"],"closedOnly":true,"chatIds":[a["chat"]],"closedLimit":1}),
    );
    // Only a subsequent page can omit the open items.
    assert_eq!(closed["items"][2]["uid"], three);
    assert_eq!(rows(&closed["items"]).len(), 3);
    t.call("bots.items.comment", json!({"item":one,"text":"追記"}));
    let part = t.call("bots.items.show", json!({"item":one,"limit":1}));
    let rest = t.call(
        "bots.items.show",
        json!({"item":one,"after":part["nextCursor"]}),
    );
    assert_eq!(rest["events"][0]["body"], "追記");
    t.reject("bots.items.list", json!({"botId":a["bot"],"cursor":"bad"}));
    t.reject(
        "bots.items.owner.snooze",
        json!({"botId":a["bot"],"items":[{"item":one,"othersLastEventId":"e1"}],"until":1}),
    );
}

fn group_delivery_and_membership(t: &Lab) {
    let [a, b] = pair(t);
    let owner = &a["bot"];
    let other = &b["bot"];
    let create = |ids: V| json!({"name":"現場","botIds":ids});
    t.reject("bots.groups.create", create(json!([owner, owner])));
    let g = t.call("bots.groups.create", create(json!([owner])));
    let room = &g["room"];
    assert_eq!(g["group"]["replyMode"], json!({"kind":"bot","botId":owner}));
    let create = t.call("bots.groups.newThread", json!({"groupId":room}));
    let thread = &create["threadId"];
    let r = || {
        t.call(
            "bots.groups.read",
            json!({"groupId":room,"threadId":thread,"includeReplies":true}),
        )
    };
    t.call(
        "bots.groups.update",
        json!({"groupId":room,"revision":1,"botIds":[owner,other],"replyMode":{"kind":"all"}}),
    );
    assert_eq!(r()["room"]["revision"], 2);
    let id = "a8383b44-c10e-4539-9ecc-2f8a3c24c250";
    let input = json!({"groupId":room,"threadId":thread,"messageId":id,"text":"論点\n決定事項","revision":2,"followUps":"steer"});
    for invalid in [
        "east",
        "a8383b44c10e45399ecc2f8a3c24c250",
        "a8383b44-c10e-9539-9ecc-2f8a3c24c250",
        "a8383b44-c10e-4539-cecc-2f8a3c24c250",
    ] {
        let mut bad = input.clone();
        bad["messageId"] = json!(invalid);
        assert!(t.reject("bots.groups.send", bad).contains("UUID"));
    }
    for (key, value) in [
        ("images", json!(false)),
        ("images", json!(vec!["a"; 21])),
        ("followUps", json!(1)),
        ("text", V::Null),
    ] {
        let mut bad = input.clone();
        bad[key] = value;
        t.reject("bots.groups.send", bad);
    }
    let send = || t.call("bots.groups.send", input.clone());
    let first = send();
    assert_eq!(first["sequence"], 1);
    assert_eq!(rows(&first["turns"]).len(), 2);
    assert_eq!(r()["room"]["name"], "論点 決定事項");
    let old = &first["turns"][0]["sessionId"];
    let name = &first["turns"][0]["botName"];
    t.call(
        "bots.update",
        json!({"botId":owner,"updates":{"name":"新しい名前"}}),
    );
    assert_eq!(r()["messages"][0]["turns"][0]["botName"], *name);
    let op = &first["turns"][0]["operationId"];
    let detail = t.call(
        "bots.groups.turnRows",
        json!({"groupId":room,"threadId":thread,"operationId":op}),
    );
    assert_eq!(rows(&detail["items"]).len(), 1);
    assert_eq!(detail["items"][0]["steer"], 1);
    assert_eq!(detail["items"][0]["body"]["role"], "user");
    assert!(detail["items"][0]["body"]["blocks"][0]["text"].is_string());
    assert_eq!(
        t.call(
            "bots.groups.turnRows",
            json!({"groupId":room,"operationId":op})
        )["items"],
        json!([])
    );
    let db = t.db();
    let mid = num(&first["messageId"]);
    db.execute("INSERT INTO messages(chat,role,body,created,delivery,root,reply_to) SELECT chat,'agent','返信',created+1,'saved',root,id FROM messages WHERE id=?",[mid]).unwrap();
    // A reply on a person's post stays on that turn. Only independent
    // follow-ups to a mail wake advance the detached reply cursor.
    let ordinary = r();
    assert_eq!(ordinary["messages"][0]["turns"][0]["reply"], "返信");
    let cursor = ordinary["replyCursor"].clone();
    assert_eq!(cursor, 0);
    let replies=t.call("bots.groups.read",json!({"groupId":room,"threadId":thread,"includeReplies":true,"replyRange":{"first":1,"last":1,"throughId":cursor}}));
    assert_eq!(replies["replies"], json!([]));
    t.call(
        "bots.groups.stop",
        json!({"groupId":room,"threadId":thread}),
    );
    assert_eq!(send()["messageId"], first["messageId"]);
    assert_eq!(rows(&r()["messages"]).len(), 1);
    let mut changed = input.clone();
    changed["text"] = json!("別の内容");
    t.reject("bots.groups.send", changed);
    let rev = r()["room"]["revision"].take();
    t.call(
        "bots.groups.update",
        json!({"groupId":room,"revision":rev,"botIds":[other]}),
    );
    assert_eq!(rows(&r()["members"]).len(), 1);
    t.call("bots.groups.update",json!({"groupId":room,"revision":num(&rev)+1,"botIds":[owner,other],"replyMode":{"kind":"mentions"}}));
    assert_ne!(r()["members"][0]["id"], *old);
    assert_eq!(r()["messages"][0]["turns"][0]["revoked"], true);
    t.check_db();
}

fn mail_receipts_and_filters(t: &Lab) {
    let [a, b] = pair(t);
    let ca = &a["chat"];
    let cb = &b["chat"];
    assert!(t.call("orchestration.callerShow", json!({}))["caller"].is_null());
    assert!(
        t.call(
            "bots.request.outcome",
            json!({"messageId":"missing","onClient":false})
        )["answer"]
            .is_null()
    );
    let address =
        t.call("orchestration.sessionAddress", json!({"sessionId":cb}))["orcaSessionId"].take();
    let request = json!({"request":"mail-1"});
    assert_eq!(
        t.call("orchestration.requestShow", request.clone())["state"],
        "absent"
    );
    let p = json!({"from":ca,"to":address,"question":"色は？","options":"赤, 青","wait":false,"manual":true,"requestId":"mail-1"});
    let id = t.call("orchestration.ask", p.clone())["message"].take();
    assert_eq!(t.call("orchestration.ask", p)["message"], id);
    assert_eq!(
        t.call("orchestration.requestShow", request)["receipt"]["message"],
        id
    );
    t.reject(
        "orchestration.send",
        json!({"from":ca,"to":address,"subject":"変更","requestId":"mail-1"}),
    );
    t.reject(
        "orchestration.send",
        json!({"from":ca,"to":address,"subject":"不可","interrupt":true}),
    );
    t.reject(
        "orchestration.ask",
        json!({"from":ca,"to":"@all","question":"全員","wait":false}),
    );
    t.reject(
        "orchestration.check",
        json!({"terminal":cb,"peek":true,"all":true}),
    );
    t.reject(
        "orchestration.check",
        json!({"terminal":cb,"types":"wrong"}),
    );
    t.reject(
        "orchestration.send",
        json!({"from":ca,"to":cb,"senderPaneKey":cb,"subject":"他人の端末"}),
    );
    t.reject(
        "orchestration.check",
        json!({"terminal":cb,"terminalPaneKey":ca,"peek":true}),
    );
    let r=t.call("orchestration.send",json!({"from":ca,"senderPaneKey":ca,"to":"@idle","subject":"進展","priority":"high","threadId":"mail","payload":"詳細"}));
    let status = t.call(
        "orchestration.check",
        json!({"terminal":cb,"terminalPaneKey":cb,"types":"status,heartbeat","peek":true,"format":true}),
    );
    assert_eq!(status["count"], 1);
    assert_eq!(status["messages"][0]["priority"], "high");
    assert_eq!(status["messages"][0]["threadId"], "mail");
    assert_eq!(status["messages"][0]["id"], r["message"]["id"]);
    assert!(status["formatted"].as_str().unwrap().contains("進展"));
    t.reject(
        "orchestration.check",
        json!({"terminal":cb,"ack":id.to_string()}),
    );
    let msg = t.call(
        "orchestration.check",
        json!({"terminal":cb,"types":"question"}),
    );
    assert_eq!(msg["messages"][0]["options"], json!(["赤", "青"]));
    assert_eq!(
        t.call("orchestration.inbox", json!({"pendingQuestions":true}))["count"],
        0
    );
    assert_eq!(
        t.call(
            "orchestration.check",
            json!({"terminal":cb,"types":"question","wait":true,"timeoutMs":1})
        )["timedOut"],
        true
    );
    assert_eq!(
        t.call(
            "orchestration.ask",
            json!({"from":ca,"resume":id.to_string(),"timeoutMs":1})
        )["timedOut"],
        true
    );
    t.reject(
        "orchestration.ask",
        json!({"from":cb,"resume":id.to_string(),"wait":false}),
    );
    let reply = json!({"from":cb,"id":id.to_string(),"body":"青"});
    t.call("orchestration.reply", reply.clone());
    assert_eq!(t.call("orchestration.reply", reply)["duplicate"], true);
    assert_eq!(
        t.call(
            "orchestration.ask",
            json!({"from":ca,"resume":id.to_string(),"timeoutMs":1})
        )["answer"],
        "青"
    );
    let side = t.call(
        "orchestration.send",
        json!({"from":ca,"to":"bot:東","chat":"new","subject":"別件","manual":true}),
    );
    assert_ne!(side["recipientIds"][0], *cb);
    t.reject(
        "orchestration.partyLocation",
        json!({"address":address,"messageIds":[side["messageId"]]}),
    );
    t.reject(
        "orchestration.send",
        json!({"from":ca,"to":"bot:東","chat":ca,"subject":"別件","manual":true}),
    );
}

fn suggested_card_age_and_recall(t: &Lab) {
    fake_look_seat(t);
    let [b, _] = pair(t);
    let bot = &b["bot"];
    let c = &b["chat"];
    t.call(
        "bots.lookAround.set",
        json!({"callerSessionId":c,"on":true,"focus":"予定"}),
    );
    let db = t.db();
    let run = || {
        db.execute(
            "UPDATE messages SET delivery='sent' WHERE purpose='look'",
            [],
        )
        .unwrap();
        let run = t.call("bots.lookAround.lookNow", json!({"botId":bot}));
        assert_eq!(run["started"],true);
        let id=run["message"].clone();
        db.execute("UPDATE look_runs SET sent=1 WHERE message=?",[num(&id)]).unwrap();
        db.execute(
            "UPDATE messages SET delivery='running' WHERE id=?",
            [num(&id)],
        )
        .unwrap();
    };
    let suggest =
        |title: &str, ask: &str| {
            let session:String=db.query_row("SELECT session FROM current_looks WHERE delivery='running' AND bot=?",[text(bot)],|r|r.get(0)).unwrap();
            json!({"callerSessionId":session,"title":title,"ask":ask,"why":"理由"})
        };
    run();
    let id = t.call("bots.suggest", suggest("Check   logs", "ログの確認"))["id"].take();
    t.reject("bots.suggest", suggest("check logs", "同じ案"));
    t.reject("bots.suggest", suggest("認証", "password=TEST-TEST"));
    let seen = || t.call("bots.upNext.unseen", json!({}))["unseen"][text(bot)].take();
    assert_eq!(seen(), 1);
    t.call("bots.upNext.seen", json!({"botId":bot}));
    run();
    assert_eq!(
        t.call("bots.suggest", suggest("CHECK LOGS", "確認を続ける"))["id"],
        id
    );
    assert!(seen().is_null());
    assert_eq!(
        t.call(
            "bots.suggestions.start",
            json!({"botId":bot,"suggestionId":id.to_string()})
        )["ask"],
        "確認を続ける"
    );
    run();
    t.reject("bots.suggest", suggest("CHECK LOGS", "再び"));
    let id = t.call("bots.suggest", suggest("送信", "報告"))["id"].take();
    t.call(
        "bots.suggestions.dismiss",
        json!({"botId":bot,"suggestionId":id.to_string()}),
    );
    run();
    t.reject("bots.suggest", suggest("送信", "再び"));
    let id = t.call("bots.suggest", suggest("期限", "古い"))["id"].take();
    db.execute("UPDATE suggestions SET created=1 WHERE id=?", [num(&id)])
        .unwrap();
    assert!(seen().is_null());
    // Reading does not change open to replaced. Saving another suggestion does.
    t.call("bots.suggest", suggest("次の候補", "確認"));
    t.reject(
        "bots.suggestions.start",
        json!({"botId":bot,"suggestionId":id.to_string()}),
    );
    t.call("bots.upNext.seen", json!({"botId":bot}));
    assert!(seen().is_null());
}

fn proposal_machine_runtime(t: &Lab) {
    use std::process::Stdio;
    let probe = |lab: &Lab| {
        let info: V = serde_json::from_str(&lab.run(CLI, &["machine-id"])).unwrap();
        info["offerRuntime"].clone()
    };
    let relay = |lab: &Lab, method: &str, expected: Option<&V>| {
        let mut child = Process(
            lab.command(CLI).arg("machine-request").stdin(Stdio::piped()).spawn().unwrap(),
        );
        let mut frame = json!({"method":method,"params":{"watchOfferRuntime":true}});
        if let Some(expected) = expected {
            frame["expectedOfferRuntime"] = expected.clone();
        }
        serde_json::to_writer(child.0.stdin.take().unwrap(), &frame).unwrap();
        let (ok, value) = child.finish(15);
        if !ok {
            assert!(value["error"].as_str().unwrap().contains("offer_runtime_changed"));
            return None;
        }
        Some(value["result"]["offerRuntime"].clone())
    };
    let direct = json!({"kind":"direct"});
    assert!(probe(t) == direct);
    assert!(relay(t, "snapshot", None).unwrap() == direct);
    assert!(probe(t) == direct);
    assert!(relay(t, "machine.watch", Some(&direct)).unwrap() == direct);
    let stale = json!({"kind":"listener","id":"stale"});
    assert!(relay(t, "snapshot", Some(&stale)).is_none());
    #[cfg(unix)]
    {
        use std::time::{Duration, Instant};
        // An independently started listener must still use its actual generation.
        let other = Lab::new("local");
        let (ok, info) = Process(other.command(CLI).arg("runtime").spawn().unwrap()).finish(15);
        assert!(ok);
        let runtime = &info["offerRuntime"];
        assert!(runtime["kind"] == "listener" && runtime["id"].is_string());
        assert!(probe(&other) == *runtime);
        assert!(relay(&other, "machine.watch", Some(runtime)).unwrap() == *runtime);
        assert!(relay(&other, "snapshot", Some(runtime)).unwrap() == *runtime);
        assert!(relay(&other, "snapshot", Some(&direct)).is_none());
        assert!(relay(t, "snapshot", Some(runtime)).is_none());
        let until = Instant::now() + Duration::from_secs(25);
        for lab in [t, &other] {
            while fs::read_dir(lab.home.join(".runtime")).unwrap().next().is_some() {
                assert!(Instant::now() < until, "listener did not exit");
                thread::sleep(Duration::from_millis(100));
            }
            assert!(probe(lab) == direct);
        }
    }
}

fn proposal_machine_isolation(t: &Lab) {
    use std::{process::Stdio, time::{Duration, Instant}};
    let bot = t.call("bot.save", json!({"name":"Nagi"}));
    let chat = &bot["chat"];
    let view = t.chat(chat);
    let sub = "orchestration.workerApprovalsSubscribe";
    let cursor = t.call(sub, json!({"chat":chat}))["cursor"].clone();
    let db = t.db();
    let subscriptions = || db.query_row(
        "SELECT count(*) FROM subscriptions WHERE scope=?", [text(chat)], |r| r.get::<_,i64>(0)
    ).unwrap();
    let relay = |method: &str, params: V| {
        let mut child = Process(t.command(CLI).arg("machine-request").stdin(Stdio::piped()).spawn().unwrap());
        let frame = json!({"destination":view["environmentId"],"method":method,"params":params});
        serde_json::to_writer(child.0.stdin.take().unwrap(), &frame).unwrap();
        child
    };
    let private = || {
        let dir = t.home.join(".runtime");
        assert!(!dir.exists() || fs::read_dir(dir).unwrap().next().is_none(),
            "an exec-scoped child was published to other requests");
    };
    let n = subscriptions();
    let mut pending = relay(sub, json!({"chat":chat,"cursor":cursor,"waitMs":20000}));
    let deadline = Instant::now() + Duration::from_secs(10);
    while subscriptions() == n {
        assert!(pending.0.try_wait().unwrap().is_none() && Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    private();
    let watch = relay("machine.watch", json!({"watchOfferRuntime":true,"since":view["revision"]}));
    let requests = [true, false].map(|rail| relay("snapshot", json!({"chat":chat,"rail":rail})));
    for request in requests {
        let (ok, reply) = request.finish(10);
        assert!(ok && reply["result"]["offerRuntime"] == json!({"kind":"direct"}));
        assert!(reply["result"]["environmentId"] == view["environmentId"]);
        private();
    }
    t.call("chat.new", json!({"bot":bot["bot"],"title":"通知"}));
    let (ok, reply) = watch.finish(10);
    assert!(ok && reply["result"]["offerRuntime"] == json!({"kind":"direct"}));
    private();
    assert!(pending.0.try_wait().unwrap().is_none());
    db.execute("INSERT INTO approvals(id,chat,description,created) VALUES('waiting',?,'確認',1)",
        [text(chat)]).unwrap();
    let (ok, reply) = pending.finish(10);
    assert!(ok && reply["result"]["changed"] == true);
    assert!(reply["result"]["data"]["approvals"][0]["id"] == "waiting");
}

fn proposal_runtime_restart(t:&Lab) {
    // Only the isolated peer restarts. Neither client installs a real hc route.
    let other=Lab::new("local");
    let mut local=rpc::Client::new(t);
    let mut peer=rpc::Client::new(&other);
    let read=|client:&mut rpc::Client|{
        let id=client.send("snapshot",json!({}));
        let (ok,v)=client.finish(id,15);
        assert!(ok,"{v}");
        assert_eq!(v["offerRuntime"]["kind"],"listener");
        assert!(v["offerRuntime"]["id"].is_string());
        v
    };
    let source=read(&mut local);
    let before=read(&mut peer);
    assert_eq!(read(&mut peer)["offerRuntime"],before["offerRuntime"]);
    peer.crash();
    let mut replacement=rpc::Client::new(&other);
    let after=read(&mut replacement);
    assert_eq!(before["environmentId"],after["environmentId"]);
    assert_eq!(before["root"],after["root"]);
    assert_ne!(before["offerRuntime"],after["offerRuntime"]);
    assert_eq!(read(&mut local)["offerRuntime"],source["offerRuntime"]);
}

fn profile_versions_and_template_selection(t: &Lab) {
    let [a, _] = pair(t);
    let src = &a["bot"];
    let mut p = json!({"name":"新しい役割","fromTemplate":{"id":"pr-review","skills":[]},"fromOffer":{"botId":src,"offerId":"new-role"},"launch":{"model":"local-a","options":{"effort":"high"}},"permissionMode":"ask","avatar":"mascot:A1","takingOver":true});
    t.reject("bots.create",p.clone());
    let offer=t.call("bots.createOffer",json!({"callerSessionId":a["chat"],"name":"新しい役割","purpose":"レビュー"}));
    assert!(offer["offerId"].is_string());
    p["fromOffer"]["offerId"]=offer["offerId"].clone();
    let b = t.create_bot(p.clone());
    let bot = &b["bot"];
    assert_eq!(t.create_bot(p)["bot"], *bot);
    let profile = t.profile(bot);
    assert_eq!(profile["model"], "local-a");
    assert_eq!(profile["effort"], "high");
    assert_eq!(profile["permission"], "ask");
    assert_eq!(profile["skills"], json!([]));
    assert!(text(&profile["role"]).contains("レビュー"));
    assert_eq!(
        t.call("bots.agentChoices", json!({"proposedName":"新しい役割"}))["offer"]["nameTaken"],
        true
    );
    let picture = || t.call("bots.avatar.read", json!({"botId":bot}));
    let before = picture();
    let skill = t.root.join("project").join(".claude/skills/review");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: review\ndescription: 確認する\n---\nルール",
    )
    .unwrap();
    t.call("bots.update",json!({"botId":bot,"updates":{"setupEdit":{"agent":"claude","model":"local-b","effort":"medium"},"skillProjects":[t.root.join("project")],"notifications":{"taskComplete":true,"needsPermission":true,"couldNotFinish":true},"itemsStale":"never","sidebarOrder":1,"lookAround":{"on":true,"every":"mornings"},"tidyUp":{"at":"02:30","on":true,"every":"week"}}}));
    let profile = t.profile(bot);
    assert_eq!(profile["skills"], json!([]));
    assert_eq!(profile["skillProjects"], json!([t.root.join("project")]));
    assert_eq!(profile["agent"], "claude");
    assert_eq!(profile["model"], "local-b");
    assert_eq!(picture()["avatarRevision"], before["avatarRevision"]);
    assert_eq!(
        t.call(
            "bots.avatar.read",
            json!({"botId":bot,"catalogRevision":0,"catalogEpoch":before["avatarEpoch"]})
        )["revision"],
        0
    );
    let update = json!({"botId":bot,"updates":{"skillProjects":[],"avatar":"🐧","lookAtRevision":0,"lookAtEpoch":before["avatarEpoch"]}});
    t.call("bots.update", update.clone());
    assert_eq!(picture()["avatar"], "🐧");
    t.reject("bots.update", update);
    assert_eq!(t.profile(bot)["skills"], json!([]));
    let l = t.call("bots.list", json!({"bot":bot}));
    assert_eq!(l["bots"][0]["itemsStale"], "never");
    assert_eq!(l["bots"][0]["tidyUp"]["at"], "02:30");
    let p = json!({"botId":bot,"agent":"claude"});
    let empty = t.call("bots.session.start", p.clone());
    assert_eq!(
        t.call("bots.session.start", p.clone())["sessionId"],
        empty["chat"]
    );
    t.call("chat.tab", json!({"chat":empty["chat"],"visible":false}));
    assert_ne!(t.call("bots.session.start", p)["sessionId"], empty["chat"]);
    let export = t.call(
        "bots.share.prepare",
        json!({"botId":bot,"eventSuggestions":[],"tools":[],"outsideSkills":[]}),
    );
    let package = json!({"bot":bot,"candidateId":export["candidateId"],"include":export["include"],"check":export["check"],"purpose":export["manifest"]["purpose"],"setupNote":export["manifest"]["setupNote"],"outsideSkills":[]});
    t.reject(
        "share.export",
        merge(package.clone(), json!({"purpose":"未確認の変更"})),
    );
    let saved = t.call("share.export", package);
    let review = t.call("bots.share.review", json!({"shareId":saved["shareId"]}));
    let agreed = t.call(
        "bots.share.review",
        json!({"shareId":saved["shareId"],"versionId":review["versionId"]}),
    );
    assert_eq!(agreed["versionId"], review["versionId"]);
    let copy = t.create_bot(
        json!({"name":"コピー","fromShare":{"reviewId":review["reviewId"],"toolIds":[]}}),
    );
    assert_eq!(t.profile(&copy["bot"])["role"], profile["role"]);
    t.reject(
        "bots.share.review",
        json!({"shareId":saved["shareId"],"versionId":"old"}),
    );
}

fn reviewed_documents(t: &Lab) {
    use sha2::{Digest, Sha256};
    let [a, _] = pair(t);
    let bot = &a["bot"];
    let home = path(&t.profile(bot)["home"]).to_path_buf();
    let skill = home.join("skills/weekly");
    fs::create_dir_all(skill.join("scripts")).unwrap();
    fs::write(skill.join("scripts/run.sh"), "echo hi").unwrap();
    fs::write(skill.join("AGENTS.md"), "設定").unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\r\nname: weekly\r\ndescription: 照合\r\nallowed-tools: Read\r\n---\r\n内容",
    )
    .unwrap();
    let help = skill.join("help.md");
    fs::write(&help, "手順\r\n").unwrap();
    fs::write(home.join("memory/east.md"), "集計").unwrap();
    let job=t.call("automation.create",json!({"chat":a["chat"],"title":"日報","prompt":"集計","days":"daily","at":"09:00","enabled":true}));
    let draft = || {
        t.call("bots.share.prepare",json!({"botId":bot,"memory":["east"],"skills":["weekly"],"schedules":[job["job"].to_string()],"localOnly":true}))
    };
    let write = |d: &V| json!({"bot":bot,"candidateId":d["candidateId"],"include":d["include"],"check":d["check"]});
    let first = draft();
    fs::write(&help, "修正\r\n").unwrap();
    t.reject("share.export", write(&first));
    let d = draft();
    let data = &d["contents"];
    assert_eq!(data["skills/weekly/help.md"], "修正\n");
    assert!(!text(&data["skills/weekly/SKILL.md"]).contains("allowed-tools"));
    let omitted = &d["candidate"]["notIncluded"];
    for name in [
        "scripts/run.sh in weekly",
        "AGENTS.md in weekly",
        "allowed-tools in weekly",
    ] {
        assert!(rows(omitted).contains(&json!(name)), "{omitted}");
    }
    let out = t.call("share.export", write(&d));
    let bytes = fs::read(path(&out["archive"])).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        d["candidate"]["archiveSha256"]
    );
    let review = t.call(
        "bots.share.review",
        json!({"folder":out["archive"],"shared":true}),
    );
    let b=t.create_bot(json!({"name":"引継","takingOver":true,"fromShare":{"reviewId":review["reviewId"],"toolIds":[]}}));
    let new_home = path(&t.profile(&b["bot"])["home"]).to_path_buf();
    for f in rows(&review["review"]["files"]) {
        let k = text(&f["path"]);
        let v = &f["text"];
        assert_eq!(fs::read_to_string(new_home.join(k)).unwrap(), *v);
    }
    assert!(!new_home.join("skills/weekly/scripts/run.sh").exists());
    assert!(!new_home.join("skills/weekly/AGENTS.md").exists());
    assert_eq!(
        t.call("automation.list", json!({"bot":b["bot"]}))["jobs"][0]["enabled"],
        0
    );
    let note: String = t
        .db()
        .query_row(
            "SELECT body FROM messages WHERE chat=? AND purpose='plan'",
            [text(&b["chat"])],
            |r| r.get(0),
        )
        .unwrap();
    for key in ["記憶「east」", "スキル「weekly」", "予定「日報」（オフ）"] {
        assert!(note.contains(key), "{note}");
    }
}
fn bounded_package_drafts(t: &Lab) {
    let [a, b] = pair(t);
    let bot = &a["bot"];
    let profile = t.profile(bot);
    let home = path(&profile["home"]);
    let seed = t.call("bots.share.prepare", json!({"botId":bot,"localOnly":true}));
    assert_eq!(seed["candidate"]["bot"]["purpose"], "");
    let description = "🌱".repeat(101);
    fs::write(
        home.join("SOUL.md"),
        format!("# 新担当\n## 担当\n{description}\n## 詳細\n非表示"),
    )
    .unwrap();
    let roster = t.call("bots.roster", json!({"callerSessionId":a["chat"]}));
    assert_eq!(
        rows(&roster["bots"])
            .iter()
            .find(|r| r["id"] == *bot)
            .unwrap()["specialty"],
        description
    );
    let draft = t.call("bots.share.prepare", json!({"botId":bot,"localOnly":true}));
    assert_eq!(draft["candidate"]["bot"]["purpose"], "🌱".repeat(100));
    let blank = t.call(
        "bots.share.prepare",
        json!({"botId":bot,"purpose":"","localOnly":true}),
    );
    assert_eq!(blank["candidate"]["bot"]["purpose"], "");
    let skill = home.join("skills/first");
    fs::create_dir(&skill).unwrap();
    let md = skill.join("SKILL.md");
    let body = "---\nname: first\ndescription: enabled\n---\n確認する";
    fs::write(&md, body).unwrap();
    fs::write(home.join("memory/east.md"), "対象の拠点").unwrap();
    let job = t.call(
        "automation.create",
        json!({"chat":a["chat"],"title":"調査","prompt":"記録","days":"daily","at":"06:00"}),
    )["job"]
        .take();
    let params = json!({"botId":bot,"purpose":"点検","setupNote":" 最初に読む ","skillsSession":"abc","localOnly":true});
    let draft = t.call("bots.share.prepare", params.clone());
    let candidate = &draft["candidate"];
    assert_eq!(candidate["bot"]["setupNote"], "最初に読む");
    assert_eq!(candidate["bot"]["purpose"], "点検");
    assert_eq!(candidate["bot"]["skills"][0]["name"], "first");
    assert_eq!(candidate["bot"]["memory"], json!([]));
    assert_eq!(
        candidate["automationIds"]["schedules"],
        json!([job.to_string()])
    );
    assert_eq!(candidate["fileCount"], 3);
    let view = json!({"botId":bot,"candidateId":candidate["candidateId"],"part":"skill:first"});
    fs::write(&md, format!("{body}\nhello")).unwrap();
    let f = t.call("bots.share.view", view.clone());
    assert_eq!(f["files"][0]["text"], body);
    assert_eq!(f["files"][0]["path"], "SKILL.md");
    t.reject(
        "bots.share.view",
        merge(view.clone(), json!({"botId":b["bot"]})),
    );
    let preview = t.call(
        "bots.share.view",
        merge(view.clone(), json!({"part":"memory:east"})),
    );
    assert_eq!(preview["files"][0]["text"], "対象の拠点");
    let second = t.call(
        "bots.share.prepare",
        merge(
            params.clone(),
            json!({"reuseSkills":true,"skills":[],"memory":["east"],"schedules":[]}),
        ),
    );
    t.reject("bots.share.view", view);
    assert_eq!(second["manifest"]["skills"], json!([]));
    assert_eq!(second["manifest"]["memory"][0]["topic"], "east");
    assert_eq!(second["manifest"]["schedules"], json!([]));
    t.call("share.export",json!({"bot":bot,"purpose":"点検","setupNote":"最初に読む","include":second["include"],"check":second["check"]}));
    let restored = t.call("bots.share.prepare", merge(params, json!({"last":true})));
    assert_eq!(restored["include"], second["include"]);
    assert_eq!(restored["last"]["setupNote"], "最初に読む");
    t.db()
        .execute("UPDATE package_candidates SET created=0", [])
        .unwrap();
    t.reject(
        "bots.share.view",
        json!({"botId":bot,"candidateId":restored["candidateId"],"part":"soul"}),
    );
}
fn import_cards_and_home_rotation(t: &Lab) {
    let [a, b] = pair(t);
    let bot = &a["bot"];
    let old = &a["chat"];
    let param = json!({"callerSessionId":old,"plan":{"app":"OpenClaw","name":"旧版","items":[{"group":"comes","what":"役割","why":"現在の担当"},{"group":"changed","what":"予定","to":"休止","why":"二重起動を防ぐ"}]}});
    t.reject("bots.import.plan",param);
    t.reject("bots.import.done",json!({"callerSessionId":old,"done":{"app":"OpenClaw","name":"旧版","created":[{"kind":"soul","what":"役割"}],"stayed":["ログ"],"paused":2}}));
    assert_eq!(t.call("snapshot", json!({"chat":old}))["messages"], json!([]));
    saved_import(t,old,"二重起動を防ぐ");
    t.reject(
        "bots.chat.reset",
        json!({"botId":bot,"callerSessionId":b["chat"]}),
    );
    let home = t.call(
        "bots.chat.reset",
        json!({"botId":bot,"callerSessionId":old}),
    );
    assert_ne!(home["sessionId"], *old);
    assert_eq!(
        t.call("bots.chat.open", json!({"botId":bot}))["sessionId"],
        home["sessionId"]
    );
    let found = t.call(
        "bots.chats.search",
        json!({"botId":bot,"query":"二重起動","limit":1}),
    );
    // A saved import is a Pod history card, not an indexed provider message.
    assert_eq!(found["matches"], json!([]));
    let raw = t.call("search", json!({"bot":bot,"query":"二重起動","limit":1}));
    assert_eq!(raw["hits"][0]["chat"], *old);
    assert_eq!(raw["matches"][0]["chatId"], *old);
    let focus = |chat: &V| {
        t.call(
            "bots.chats.open",
            json!({"chatId":chat,"botId":bot,"focus":true}),
        )["open"]
            .take()
    };
    let first = focus(old);
    let second = focus(&home["chat"]);
    assert_eq!(t.snapshot()["open"], second);
    assert_eq!(t.call("focus.claim", first)["claimed"], false);
    assert_eq!(t.call("focus.claim", second)["claimed"], true);
    assert!(t.snapshot()["open"].is_null());
    let titled = t.call(
        "bots.chats.search",
        json!({"botId":bot,"query":"以前のホーム"}),
    );
    assert_eq!(titled["chats"][0]["kind"], "chat");
    assert!(rows(&t.call("snapshot", json!({"chat":home["chat"]}))["messages"]).is_empty());
}

fn undo_tidy_keep_new(t: &Lab) {
    let b = t.call(
        "bot.save",
        json!({"name":"整理","memory":"- orange\n- apple\n"}),
    );
    let bot = &b["bot"];
    t.db().execute("INSERT INTO suggestions(bot,body,created,state,kind,base) VALUES(?, '- apple',1,'open','tidy',?)",[text(bot),text(&t.profile(bot)["memoryHash"])]).unwrap();
    let rev = t.call("suggestion.accept", json!({"id":1}))["revision"].take();
    t.call("bots.memory.edit", json!({"botId":bot,"text":"grape"}));
    let op = "bots.tidyUp.undo";
    t.reject(op, json!({"botId":bot,"rowId":(num(&rev)+1).to_string()}));
    let undo = || t.call(op, json!({"botId":bot,"rowId":rev.to_string()}));
    assert_eq!(undo()["undone"], true);
    let again = undo();
    assert_eq!(again["undone"], false);
    assert_eq!(again["tidyUp"]["last"]["state"], "undone");
    let profile = t.profile(bot);
    for s in ["orange", "grape", "apple"] {
        assert!(text(&profile["memory"]).contains(s));
    }
    assert_eq!(rows(&profile["facts"]).len(), 3);
}
fn memory_interleaved(t: &Lab) {
    // The recorded change is reapplied to the saved lines, without writing
    // the temporary blank lines used to construct an owner's quick addition.
    let head = t.call("bot.save", json!({"name":"見出し","memory":"# Memo"}))["bot"].take();
    let row = t.call("bots.memory.edit", json!({"botId":head,"text":"保管する"}));
    let file = t.profile(&head);
    assert!(text(&file["memory"]).starts_with("# Memo\n- "));
    assert!(text(&file["memory"]).ends_with(" 保管する"));
    t.call(
        "bots.memory.undo",
        json!({"botId":head,"id":row["revision"].to_string()}),
    );
    assert_eq!(t.profile(&head)["memory"], "# Memo");
    let prior = "  * 2025-09-11 — old · from: note\r\n- apple\r\n- apple\r\n- pear";
    let saved = t.call("bot.save", json!({"name":"原文","memory":prior}))["bot"].take();
    let forget = |s: &str| t.call("bots.memory.forget", json!({"botId":saved,"fact":s}));
    assert_eq!(forget("apple\npear")["forgot"], false);
    assert_eq!(t.profile(&saved)["memory"], prior);
    t.call(
        "bots.memory.edit",
        json!({"botId":saved,"fact":"old","text":"変更"}),
    );
    assert_eq!(t.profile(&saved)["memory"], prior.replace("— old", "変更"));
    assert_eq!(forget("pear")["forgot"], true);
    assert!(text(&t.profile(&saved)["memory"]).ends_with("apple"));
    assert_eq!(forget("apple")["forgot"], true);
    assert_eq!(
        t.profile(&saved)["memory"],
        "  * 2025-09-11 変更 · from: note"
    );
    let b=t.call("bot.save",json!({"name":"記憶","memory":"# Memory\n\nOne line per fact, newest first. Longer notes go in memory/<topic>.md.\n"}));
    let bot = &b["bot"];
    let add = |s: &str| t.call("bots.memory.edit", json!({"botId":bot,"text":s}));
    let undo = |id: &V| t.call("bots.memory.undo", json!({"botId":bot,"id":id.to_string()}));
    let read = || t.call("bots.memory.history", json!({"botId":bot}))["rows"].take();
    let rev = add("orange")["revision"].take();
    add("grape");
    assert_eq!(undo(&rev)["undone"], true);
    assert_eq!(undo(&rev)["undone"], false);
    let entries = read();
    assert_eq!(entries[0]["by"]["kind"], "undo");
    assert_eq!(entries[0]["by"]["of"], rev.to_string());
    assert!(text(&entries[0]["change"]["removed"][0]["after"]).ends_with("grape"));
    assert_eq!(t.profile(bot)["facts"][0]["text"], "grape");
    let edit = t.call(
        "bots.memory.edit",
        json!({"botId":bot,"fact":"grape","text":"pear"}),
    )["revision"]
        .take();
    t.call(
        "bots.memory.edit",
        json!({"botId":bot,"fact":"pear","text":"peach"}),
    );
    assert_eq!(undo(&edit)["undone"], false);
    assert_eq!(t.profile(bot)["facts"][0]["text"], "peach");
    add("one \n two · from: local");
    assert_eq!(add("one  two - from: local")["alreadyInMemory"], true);
    assert_eq!(t.profile(bot)["facts"][0]["source"], V::Null);
    t.call(
        "bots.memory.forget",
        json!({"botId":bot,"fact":"- one two - from: local"}),
    );
    assert_eq!(rows(&t.profile(bot)["facts"]).len(), 1);
    let hidden = add("password=example-private-value")["revision"].take();
    assert_eq!(read()[0]["undoable"], false);
    assert!(!read().to_string().contains("example-private-value"));
    t.reject(
        "bots.memory.undo",
        json!({"botId":bot,"id":hidden.to_string()}),
    );
    let mut profile = t.profile(bot);
    profile["memory"] = json!("# Memo\r\n```sh\r\n- x");
    profile["bot"] = bot.clone();
    t.call("bot.save", profile);
    add("above");
    assert_eq!(t.profile(bot)["facts"][0]["text"], "above");
    assert!(text(&t.profile(bot)["memory"]).ends_with("```sh\r\n- x"));
}
fn home_folder_reservation(t: &Lab) {
    let [a, b] = pair(t);
    let profile = t.profile(&a["bot"]);
    let dir = path(&profile["home"]);
    assert_eq!(dir.file_name().unwrap(), "bot");
    assert_eq!(
        path(&t.profile(&b["bot"])["home"]).file_name().unwrap(),
        "bot-2"
    );
    let manifest = dir.join("bot.json");
    let state = fs::read_to_string(&manifest).unwrap();
    let record: V = serde_json::from_str(&state).unwrap();
    assert_eq!(record["members"], json!([]));
    assert_eq!(record["id"], a["bot"]);
    assert!(record.get("home").is_none() && record.get("tools").is_none());
    fs::write(&manifest, json!({"id":b["bot"]}).to_string()).unwrap();
    t.reject(
        "bots.update",
        json!({"botId":a["bot"],"updates":{"name":"変更"}}),
    );
    assert_eq!(
        serde_json::from_str::<V>(&fs::read_to_string(&manifest).unwrap()).unwrap()["id"],
        b["bot"]
    );
    fs::write(&manifest, state).unwrap();
    let c = t.create_bot(json!({"name":"Café ２","takingOver":true}));
    let dir = t.profile(&c["bot"])["home"].take();
    assert_eq!(path(&dir).file_name().unwrap(), "cafe-2");
    t.call(
        "bots.update",
        json!({"botId":c["bot"],"updates":{"name":"変更"}}),
    );
    assert_eq!(t.profile(&c["bot"])["home"], dir);
}

fn former_group_seat(t: &Lab) {
    let [a, b] = pair(t);
    let root = t.profile(&a["bot"])["home"].take();
    let group = t.call(
        "bots.groups.create",
        json!({"name":"退席","botIds":[a["bot"],b["bot"]]}),
    )["group"]
        .take();
    let id = &group["id"];
    let msg = t.call(
        "bots.groups.send",
        json!({"groupId":id,"text":"@everyone 依頼","messageId":"eaf46db7-c504-454a-b7be-44702eabe956","revision":1}),
    );
    t.call("bots.groups.stop", json!({"groupId":id}));
    let remove = t.call(
        "bots.delete",
        json!({"botId":a["bot"],"deleteFolder":false}),
    );
    t.reject(
        "bots.delete",
        json!({"botId":a["bot"],"deleteFolder":true,"confirm":remove["confirm"]}),
    );
    let applied = t.clean(
        "bots.delete",
        json!({"botId":a["bot"],"deleteFolder":false}),
    );
    assert_eq!(applied["deleted"], true);
    assert_eq!(applied["retainedFolder"], root);
    assert!(path(&root).join("MEMORY.md").is_file());
    let read = t.call("bots.groups.read", json!({"groupId":id}));
    assert_eq!(read["group"]["replyMode"]["kind"], "mentions");
    assert_eq!(read["group"]["revision"], 3);
    assert_eq!(read["group"]["members"][0]["stoppedThroughSequence"], 1);
    assert_eq!(rows(&read["group"]["members"]).len(), 1);
    assert_eq!(
        read["messages"][0]["id"],
        "eaf46db7-c504-454a-b7be-44702eabe956"
    );
    assert_eq!(read["messages"][0]["turns"][0]["botId"], a["bot"]);
    assert_eq!(read["messages"][0]["turns"][0]["botName"], "主");
    assert_eq!(read["messages"][0]["turns"][0]["revoked"], true);
    assert_eq!(read["messages"][0]["text"], "@everyone 依頼");
    assert_eq!(read["messages"][0]["sequence"], msg["sequence"]);
    t.clean("bots.groups.delete", json!({"groupId":id}));
    assert_eq!(t.call("bots.groups.list", json!({}))["groups"], json!([]));
}

fn home_mail_and_plans(t: &Lab) {
    let [a, b] = pair(t);
    let (sender, old) = (&a["chat"], &b["chat"]);
    let side = t.call(
        "bots.session.start",
        json!({"bot":b["bot"],"title":"継続先"}),
    )["chat"]
        .take();
    let plan = t.call(
        "orchestration.runCreate",
        json!({"from":old,"objective":"親を継続"}),
    )["run"]["localId"]
        .take();
    let task = t.call(
        "orchestration.taskCreate",
        json!({"run":plan,"spec":"明細の確認"}),
    )["item"]
        .take();
    let send = |kind: &str, tag: &str| {
        let p = json!({"from":sender,"to":old,"manual":true,"requestId":tag,"wait":false});
        if kind == "question" {
            t.call("orchestration.ask", merge(p, json!({"question":tag})))["message"].take()
        } else {
            let m = t.call(
                "orchestration.send",
                merge(p, json!({"type":"handoff","subject":tag,"body":tag})),
            );
            json!(text(&m["message"]["id"]).parse::<i64>().unwrap())
        }
    };
    let mut msgs = vec![send("question", "ask-read"), send("handoff", "work-read")];
    t.call("orchestration.check", json!({"chat":old}));
    msgs.extend([send("question", "ask-new"), send("handoff", "work-new")]);
    t.call(
        "bots.chats.adoptContinuedHome",
        json!({"botId":b["bot"],"replacedSessionId":old,"nextSessionId":side}),
    );
    let binding = || {
        t.db()
            .query_row(
                "SELECT chat,generation FROM runs WHERE id=?",
                [num(&plan)],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .unwrap()
    };
    assert_eq!(binding().0, text(&side));
    let generation = binding().1;
    let next = t.call(
        "bots.chat.reset",
        json!({"botId":b["bot"],"callerSessionId":side}),
    )["sessionId"]
        .take();
    assert_eq!(binding(), (text(&next).to_string(), generation + 1));
    let chat: String = t
        .db()
        .query_row("SELECT chat FROM items WHERE id=?", [num(&task)], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(chat, text(&next));
    let inbox = |c: &V| t.call("orchestration.inbox", json!({"terminal":c}))["messages"].take();
    let after = inbox(&next);
    for (n, id) in msgs.iter().enumerate() {
        let key = json!(id.to_string());
        let mail = find(&after, "id", &key);
        assert_eq!(mail["read"], i64::from(n < 2));
        for c in [old, &side] {
            assert!(!rows(&inbox(c)).iter().any(|x| x["id"] == key));
        }
    }
    let reply = json!({"chat":next,"message":msgs[0],"body":"回答"});
    t.reject(
        "orchestration.reply",
        merge(reply.clone(), json!({"chat":old})),
    );
    t.call("orchestration.reply", reply.clone());
    t.call("orchestration.reply", reply);
    assert_eq!(
        t.db()
            .query_row(
                "SELECT count(*) FROM messages WHERE role='answer' AND reply_to=?",
                [num(&msgs[0])],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}

fn dated_fact_compatibility(t: &Lab) {
    let id = t.call(
        "bot.save",
        json!({"name":"日程","memory":"- 2026-12-26：朝 · from: 測定\n- 2026-12-27：午前中\n"}),
    )["bot"]
        .take();
    let profile = t.profile(&id);
    assert_eq!(profile["facts"][0]["date"], "2026-12-26");
    assert_eq!(profile["facts"][0]["text"], "朝");
    t.call(
        "bots.memory.edit",
        json!({"botId":id,"fact":"2026-12-27：午前中","text":"2026-12-27：午後"}),
    );
    t.call(
        "bots.memory.edit",
        json!({"botId":id,"fact":"朝","text":"夜"}),
    );
    let result = t.profile(&id);
    assert_eq!(
        result["memory"],
        "- 2026-12-26 夜 · from: 測定\n- 2026-12-27：午後\n"
    );
    t.reject(
        "bots.memory.edit",
        json!({"botId":id,"fact":"2026-12-25：午後","text":"置換"}),
    );
    // An old editor may only replace the exact dated words it received.
    for fact in [
        "2026-12-26：夜",
        "2026-12-26 夜",
        "2026-12-27:午後",
        "2026-12-27： 午後",
    ] {
        t.reject(
            "bots.memory.edit",
            json!({"botId":id,"fact":fact,"text":"置換"}),
        );
    }
    assert_eq!(t.profile(&id)["memory"], result["memory"]);
    let duplicate = t.call(
        "bot.save",
        json!({
            "name":"同じ日付","memory":"- 2026-12-27 午後\n- 2026-12-27：午後\n"
        }),
    )["bot"]
        .take();
    t.call(
        "bots.memory.edit",
        json!({"botId":duplicate,"fact":"2026-12-27：午後","text":"2026-12-27：夕方"}),
    );
    // Orca 1.4.324 applies a set of changed facts. The first line still
    // states 午後, so no removal is recorded. The new fact is anchored
    // after that line because the second line matched the legacy key.
    assert_eq!(
        t.profile(&duplicate)["memory"],
        "- 2026-12-27 午後\n- 2026-12-27：夕方\n- 2026-12-27：午後\n"
    );
}

// Exercise both serve entry points with the offline provider directly. No hc
// terminal or signed-in provider is needed in the disposable local profile.
fn group_serve_contention(t: &Lab) {
    use std::{io::Write, process::Stdio, time::Duration};
    let bot = t.call("bot.save", json!({"name":"配信先","agent":"codex"}));
    let chats = ["既存", "新規"].map(|name| {
        t.call("room.create", json!({"name":name,"members":[bot["bot"]]}))["chat"].take()
    });
    let db = t.db();
    let fixture = t.fixture();
    #[cfg(unix)]
    std::os::unix::fs::symlink(fixture, t.root.join("bin/codex")).unwrap();
    #[cfg(windows)]
    fs::hard_link(fixture, t.root.join("bin/codex.exe")).unwrap();
    let tokens = chats.each_ref().map(|id| {
        let token = uuid::Uuid::new_v4().simple().to_string();
        db.execute("UPDATE chats SET token=? WHERE id=?", [token.as_str(),text(id)]).unwrap();
        token
    });
    let serve = |i: usize| Process(t.command(CLI).arg("serve").arg(&t.home)
        .arg(text(&chats[i])).arg(&tokens[i]).env("HC_TERMINAL_ID",format!("term{i}"))
        .stdin(Stdio::piped()).spawn().unwrap());
    let mut live = serve(0);
    until(|| db.query_row("SELECT address='term0' FROM chats WHERE id=?", [text(&chats[0])],
        |row| row.get::<_,Option<bool>>(0)).unwrap().filter(|v| *v));
    thread::sleep(Duration::from_millis(150));
    db.execute_batch("BEGIN IMMEDIATE; CREATE TABLE test_claims(id INTEGER);
        CREATE TRIGGER test_claim AFTER UPDATE OF delivery ON messages WHEN new.delivery='running'
        BEGIN INSERT INTO test_claims VALUES(new.id); END;").unwrap();
    for id in &chats {
        db.execute("INSERT INTO messages(chat,role,body,created,delivery,sequence,operation)
                    VALUES(?,'owner','受信確認',123,'queued',1,lower(hex(randomblob(16))))",[text(id)]).unwrap();
        db.execute("UPDATE messages SET root=id WHERE id=?", [db.last_insert_rowid()]).unwrap();
    }
    let mut fresh = serve(1);
    live.0.stdin.as_mut().unwrap().write_all(b"bots-wake\n").unwrap();
    thread::sleep(Duration::from_millis(8600));
    db.execute_batch("COMMIT").unwrap();
    for worker in [&mut live, &mut fresh] {
        assert!(worker.0.try_wait().unwrap().is_none());
    }
    let count = |sql: &str| db.query_row(sql, [], |r|r.get::<_,i64>(0)).unwrap();
    until(|| (count("SELECT count(*) FROM messages WHERE role='owner' AND delivery='sent'")==2).then_some(()));
    assert_eq!(count("SELECT count(*) FROM messages WHERE role='agent'"),2);
    assert_eq!(count("SELECT count(*) FROM test_claims"),2);
    assert_eq!(count("SELECT count(DISTINCT id) FROM test_claims"),2);
    assert_eq!(count("SELECT count(*) FROM chats WHERE address IN ('term0','term1')"),2);
    drop(live.0.stdin.take());
    drop(fresh.0.stdin.take());
    assert!(until(|| live.0.try_wait().unwrap()).success());
    assert!(until(|| fresh.0.try_wait().unwrap()).success());
}

fn group_serve_running_contention(t: &Lab) {
    use std::{process::Stdio, time::Duration};
    let bot = t.call("bot.save", json!({"name":"書込競合","agent":"codex"}));
    let db = t.db();
    let fixture = t.fixture();
    #[cfg(unix)]
    std::os::unix::fs::symlink(fixture, t.root.join("bin/codex")).unwrap();
    #[cfg(windows)]
    fs::hard_link(fixture, t.root.join("bin/codex.exe")).unwrap();
    let mut workers = vec![];
    for (index, gate) in ["open", "open", "send"].iter().enumerate() {
        let name = format!("seat{index}");
        let chat = t.call("room.create", json!({"name":name,"members":[bot["bot"]]}))["chat"].take();
        let token = uuid::Uuid::new_v4().simple().to_string();
        db.execute("UPDATE chats SET token=? WHERE id=?", [token.as_str(),text(&chat)]).unwrap();
        db.execute("INSERT INTO messages(chat,role,body,created,delivery,sequence,operation)
            VALUES(?,'owner','受信確認',123,'queued',1,lower(hex(randomblob(16))))", [text(&chat)]).unwrap();
        db.execute("UPDATE messages SET root=id WHERE id=?", [db.last_insert_rowid()]).unwrap();
        let trace = t.root.join(&name);
        let hold = trace.with_extension(gate);
        fs::write(&hold, "").unwrap();
        let child = Process(t.command(CLI).arg("serve").arg(&t.home)
            .arg(text(&chat)).arg(token).env("HC_TERMINAL_ID",&name)
            .env("POD_TEST_GROUP_PROBE",&trace).stdin(Stdio::piped()).spawn().unwrap());
        until(|| fs::read_to_string(&trace).ok().filter(|s| s.lines().last()==Some(*gate)));
        workers.push((child, trace, hold, chat));
    }
    let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_,i64>(0)).unwrap();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(count("SELECT count(*) FROM messages WHERE delivery='running'"), 3);
    for (_, _, hold, _) in &workers { fs::remove_file(hold).unwrap(); }
    until(|| fs::read_to_string(&workers[2].1).ok().filter(|s| s.ends_with("reply\n")));
    thread::sleep(Duration::from_millis(8600));
    // The writer commits a stop on seat 1 before the delayed session event
    // can be saved. The other two continue from opposite sides of turn/start.
    assert_eq!(db.execute("UPDATE messages SET delivery='failed',manual_stop=1
        WHERE chat=? AND delivery='running'", [text(&workers[1].3)]).unwrap(), 1);
    db.execute_batch("COMMIT").unwrap();
    let commit = std::time::Instant::now();
    let mut previous = V::Null;
    let mut at_deadline = None;
    loop {
        let elapsed = commit.elapsed();
        let seats = workers.iter().enumerate().map(|(index, (_, trace, _, chat))| {
            db.query_row("SELECT m.delivery,m.error,m.manual_stop,c.session IS NOT NULL,
                t.pid IS NOT NULL,t.finished IS NOT NULL,
                (SELECT count(*) FROM messages WHERE chat=c.id AND role='agent')
                FROM messages m JOIN chats c ON c.id=m.chat LEFT JOIN timings t ON t.message=m.id
                WHERE m.chat=? AND m.role='owner'", [text(chat)], |r| Ok(json!({
                    "seat":index,"delivery":r.get::<_,String>(0)?,"error":r.get::<_,Option<String>>(1)?,
                    "manualStop":r.get::<_,bool>(2)?,"session":r.get::<_,bool>(3)?,
                    "pidSaved":r.get::<_,bool>(4)?,"finished":r.get::<_,bool>(5)?,"answers":r.get::<_,i64>(6)?,
                    "trace":fs::read_to_string(trace).unwrap().lines().collect::<Vec<_>>()
                }))).unwrap()
        }).collect::<Vec<_>>();
        let snapshot = V::Array(seats);
        let checkpoint = at_deadline.is_none() && elapsed >= Duration::from_secs(10);
        let complete = snapshot[0]["delivery"] == "sent" && snapshot[2]["delivery"] == "sent";
        // Keep the original deadline visible, even when this run finished
        // sooner. At 12.75 s a new collision can postpone a write to 25.55 s.
        if checkpoint || previous != snapshot {
            let event = if checkpoint { "10s" } else { "change" };
            println!("RESULT group_serve_running_contention {event} commit+{}ms {snapshot}", elapsed.as_millis());
        }
        previous = snapshot;
        if checkpoint { at_deadline = Some(complete); }
        if at_deadline.is_some() && complete { break; }
        assert!(elapsed < Duration::from_secs(48), "writer still blocked at {elapsed:?}: {previous}");
        thread::sleep(Duration::from_millis(50));
    }
    for (index, (child, trace, _, chat)) in workers.iter_mut().enumerate() {
        drop(child.0.stdin.take());
        assert!(until(|| child.0.try_wait().unwrap()).success());
        let expected = if index == 1 { "launch\nopen\n" } else { "launch\nopen\nsend\nreply\n" };
        assert_eq!(fs::read_to_string(trace).unwrap(), expected);
        let replies = db.query_row("SELECT count(*) FROM messages WHERE chat=? AND role='agent'",
            [text(chat)], |r| r.get::<_,i64>(0)).unwrap();
        assert_eq!(replies, if index == 1 { 0 } else { 1 });
    }
    // The later observations diagnose delayed progress, without silently
    // changing the original pass criterion.
    assert_eq!(at_deadline, Some(true), "continued seats took over 10s after COMMIT");
}

fn launch_queries_require_current_listener(t: &Lab) {
    use std::{process::Stdio, time::{Duration, Instant}};
    const METHOD: &str = "agentSession.restartLaunchSettled";
    let scope: V = serde_json::from_str(&t.run(CLI, &["machine-id"])).unwrap();
    let db = t.db();
    let lock = || {
        db.execute("INSERT OR REPLACE INTO settings(name,value) VALUES('resume.settled',?)",
            [json!({"generation":"previous","taken":[{"sessionId":"previous"}]}).to_string()]).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
    };
    let direct = || Process(t.command(CLI).args([METHOD, r#"{"until":"taken"}"#]).spawn().unwrap());
    let machine = || {
        let mut child = Process(t.command(CLI).arg("machine-request").stdin(Stdio::piped()).spawn().unwrap());
        let frame = json!({"destination":scope["environment"], "method":METHOD, "params":{
            "expectedEnvironment":scope["environment"], "expectedRoot":scope["root"], "until":"taken"}});
        serde_json::to_writer(child.0.stdin.take().unwrap(), &frame).unwrap();
        child
    };
    // A private, unregistered listener can answer its own client. A direct
    // invocation cannot guess which launch is current from the database.
    lock();
    let mut client = rpc::Client::new(t);
    let query = client.send(METHOD, json!({"until":"taken"}));
    let rejected = |request: Process| {
        let (ok, reply) = request.finish(10);
        assert!(!ok && text(&reply["error"]).contains("今回の復旧"), "{reply}");
    };
    rejected(direct());
    if cfg!(windows) { rejected(machine()); }
    db.execute_batch("COMMIT").unwrap();
    assert_eq!(client.finish(query, 10), (true, json!({"sessions":[]})));
    rejected(direct());
    client.crash();

    // With a registered listener both transports must wait for its launch.
    lock();
    let (ok, info) = Process(t.command(CLI).arg("runtime").spawn().unwrap()).finish(15);
    assert!(ok && info["pid"].is_number());
    let mut owner = direct();
    let mut relay = machine();
    thread::sleep(Duration::from_millis(250));
    assert!(owner.0.try_wait().unwrap().is_none());
    assert!(relay.0.try_wait().unwrap().is_none());
    db.execute_batch("COMMIT").unwrap();
    assert_eq!(owner.finish(10), (true, json!({"sessions":[]})));
    let (ok, response) = relay.finish(10);
    assert!(ok && response["result"] == json!({"sessions":[]}), "{response}");
    assert_eq!(direct().finish(10), (true, json!({"sessions":[]})));
    let deadline = Instant::now() + Duration::from_secs(25);
    while fs::read_dir(t.home.join(".runtime")).unwrap().next().is_some() {
        assert!(Instant::now() < deadline, "listener did not exit");
        thread::sleep(Duration::from_millis(100));
    }
}

fn group_machine_images_and_idle_shutdown(t: &Lab) {
    use std::{process::Stdio,time::{Duration,Instant}};
    let bot = t.call("bot.save", json!({"name":"受信先"}));
    let room = t.call("room.create",json!({"name":"画像","mode":"mention","members":[bot["bot"]]}));
    let snapshot = t.snapshot();
    let image = t.root.join("test.png");
    fs::write(&image,b"\x89PNG\r\n\x1a\n").unwrap();
    let stored = t.call("room.post",json!({"room":room["room"],"body":"保存","attachments":[image]}))["images"][0]["path"].take();
    let relay = |method:&str,params:V| {
        let mut child = Process(t.command(CLI).arg("machine-request").stdin(Stdio::piped()).spawn().unwrap());
        let frame=json!({"destination":snapshot["environmentId"],"method":method,"params":params});
        serde_json::to_writer(child.0.stdin.take().unwrap(),&frame).unwrap();
        child.finish(10).1
    };
    let post = json!({"groupId":room["room"],"text":"再送","messageId":uuid::Uuid::new_v4().to_string(),
        "revision":1,"images":[stored]});
    let send = |p: V| relay("bots.groups.send",p);
    let db = t.db();
    let count = |sql: &str| db.query_row(sql,[],|r| r.get::<_,i64>(0)).unwrap();
    for bad in [image.clone(),t.home.join("attachments/uploading.png")] {
        fs::write(&bad,b"\x89PNG\r\n\x1a\n").unwrap();
        assert!(send(merge(post.clone(),json!({"images":[bad],"_pairedGroupImages":false})))["error"].is_string());
        assert!(relay("room.post",json!({"room":room["room"],"body":"拒否","attachments":[bad]}))["error"].is_string());
    }
    assert_eq!(count("SELECT count(*) FROM messages WHERE role='owner'"),1);
    let first = send(post.clone());
    assert!(first["result"]["messageId"].is_number(),"{first}");
    fs::remove_file(path(&stored)).unwrap();
    let replay = send(post.clone());
    assert_eq!(replay["result"]["messageId"],first["result"]["messageId"]);
    for changed in [json!({"text":"変更"}),json!({"images":[]}),json!({"messageId":uuid::Uuid::new_v4().to_string()})] {
        assert!(send(merge(post.clone(),changed))["error"].is_string());
    }
    assert_eq!(count("SELECT count(*) FROM messages WHERE role='owner'"),2);
    assert_eq!(count("SELECT count(*) FROM messages WHERE delivery='queued'"),0);
    // A disconnected listener must be able to retire during a recovery retry.
    // The owner's durable input is still queued when another writer holds SQLite.
    db.execute("INSERT INTO messages(chat,role,body,created,delivery) VALUES(?,'owner','待機',1,'queued')",
        [text(&room["chat"])]).unwrap();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let mut client = rpc::Client::new(t);
    client.send("runtime.recovery", json!({}));
    let mut child = client.disconnect();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.0.try_wait().unwrap() { break status; }
        assert!(start.elapsed() < Duration::from_secs(25),"listener stuck in group delivery");
        thread::sleep(Duration::from_millis(125));
    };
    assert!(status.success() && start.elapsed() >= Duration::from_secs(15));
    db.execute_batch("COMMIT").unwrap();
    assert_eq!(count("SELECT count(*) FROM messages WHERE delivery='queued'"),1);
    assert_eq!(count("SELECT count(*) FROM chats WHERE token IS NOT NULL"),0);
    #[cfg(unix)] {
        let dir = t.home.join(".runtime");
        let deadline = Instant::now()+Duration::from_secs(5);
        while fs::read_dir(&dir).unwrap().next().is_some() {
            assert!(Instant::now()<deadline);
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn orchestration_mail_flags_and_reopened_card(t:&Lab){
    let [a,b]=pair(t);
    let (source,recipient)=(text(&a["chat"]),text(&b["chat"]));
    let cli=|args:&[&str]|->V{serde_json::from_str(&t.run(CLI,args)).unwrap()};
    let count=||t.db().query_row("SELECT count(*) FROM messages",[],|r|r.get::<_,i64>(0)).unwrap();
    let before=count();
    let (ok,rejected)=Process(t.command(CLI).args(["orchestration","send","--from",source,"--to","@idle","--subject","確認","--json"]).spawn().unwrap()).finish(15);
    assert!(!ok && rejected.to_string().contains("Run"),"{rejected}");
    assert_eq!(count(),before);
    fs::write(t.root.join("mail-body.txt"),"改行を\n保持").unwrap();
    let item=t.call("bots.items.add",json!({"chat":source,"title":"進捗","status":"planned"}))["itemId"].clone();
    let note=cli(&["orchestration","send","--from",source,"--to","BOT:東","--type","status","--subject","経過","--body-file","mail-body.txt","--item",&item.to_string(),"--json"]);
    assert_eq!(note["recorded"]["item"],item);
    assert_eq!(note["recipients"],0);
    let q=t.call("orchestration.send",json!({"from":source,"to":"bot:東","type":"question","manual":true,"subject":"件名","body":"調べてください"}));
    let id=text(&q["messageId"]);
    let read=cli(&["orchestration","check","--terminal",recipient,"--types","question","--peek"]);
    assert_eq!(read["messages"][0]["id"],id);
    let history=cli(&["orchestration","inbox","--terminal",recipient,"--limit","1"]);
    assert_eq!(history["messages"][0]["unread"],true);
    let reply=cli(&["orchestration","reply","--from",recipient,"--id",id,"--body-file","mail-body.txt","--request-id","receive"]);
    assert_eq!(reply["message"]["body"],"改行を\n保持");
    let data=t.chat(&a["chat"]);
    let card=rows(&data["messages"]).iter().find(|m|m["card"]["botRequest"]["messageId"]==id).expect("missing request");
    assert_eq!(card["card"]["botRequest"]["chatId"],recipient);
    assert_eq!(card["card"]["botRequest"]["answer"],"改行を\n保持");
    assert_eq!(card["card"]["botRequest"]["outcome"],"answered");
    let second=cli(&["orchestration","reply","--from",recipient,"--id",id,"--body","完了","--request-id","done"]);
    assert_ne!(reply["message"]["id"],second["message"]["id"]);
    let retry=cli(&["orchestration","reply","--from",recipient,"--id",id,"--body-file","mail-body.txt","--retry-request","receive"]);
    assert_eq!(retry["message"],reply["message"]);
    assert_eq!(retry["mutation"]["replayed"],true);
    let receipt=t.call("orchestration.requestShow",json!({"request":"receive"}));
    assert_eq!(receipt["receipt"]["message"],reply["message"]);
    let latest=t.call("bots.request.outcome",json!({"messageId":id,"chat":source}));
    assert_eq!(latest["answer"],"完了");
    assert_eq!(rows(&latest["mailIds"]).len(),2);
}
