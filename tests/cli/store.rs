//! File layout, SQLite, CLI validation and local MCP. No hc on PATH.
use super::*;
use rusqlite::types::ValueRef;
#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(windows)]
use std::os::windows::fs::symlink_file as symlink;
cases!(store:
    mcp_owner_check_and_cancel,
    home_independence_and_memory,
    reopen_db,
    misrouted_and_duplicate_answers,
    replaced_question_refuses_old_answer,
    concurrency_and_cancel,
    new_assignee,
    group_target_and_boundary,
    schedule_at_most_once,
    armed_schedule_and_missed_window,
    named_zone_edits,
    duplicate_request,
    invalid_question_rolls_back,
    personal_item_and_reassignment,
    folder_move_and_delete,
    preview_reads_only_two_notes,
    read_marks_monotonic_and_group_specific,
    migration,
    hourly_and_daily_do_not_interfere,
    all_template_packages,
    invalid_cron,
);

fn pair(t: &Lab) -> [V; 2] {
    [
        t.call(
            "bot.save",
            json!({"name":"開発","role":"実装","memory":"前回"}),
        ),
        t.call("bot.save", json!({"name":"調査","agent":"claude"})),
    ]
}

fn add(t: &Lab, chat: &V) -> V {
    t.call(
        "item.add",
        json!({"chat":chat,"title":"テスト","goal":"全件合格"}),
    )["item"]
        .take()
}

fn mcp_owner_check_and_cancel(t: &Lab) {
    let exe = t.fixture();
    let tools = json!({
        "stdio":{"command":exe,"args":["--fixture-mcp"]},
        "stall":{"command":exe,"args":["--fixture-stall"]},
        "unsupported":{"url":"http://localhost:1"}
    });
    let b = t.call("bot.save", json!({"name":"MCP","tools":tools.to_string()}));
    for op in ["bots.tools.context", "bots.tools.list"] {
        t.call(op, json!({"callerSessionId":b["chat"]}));
    }
    assert_eq!(
        t.call(
            "bots.tools.connect",
            json!({"callerSessionId":b["chat"],"name":"stdio"})
        )["tools"],
        json!(["sample"])
    );
    let p = t.profile(&b["bot"]);
    let args = json!({"bot":b["bot"],"revision":p["revision"],"request":"example123"});
    let server = |name: &str| merge(args.clone(), json!({"name":name}));
    let connected = t.call("bots.tools.connect", server("stdio"));
    assert_eq!(connected["tools"], json!(["sample"]));
    assert_eq!(connected.get("authorizationUrl"), Some(&V::Null));
    t.reject("tools.check", server("unsupported"));
    t.reject("tools.check", merge(server("stdio"), json!({"revision":0})));
    let proc = t.begin("tools.check", server("stall"));
    let db = t.db();
    let active = || {
        db.prepare("SELECT 1 FROM settings WHERE name LIKE 'mcp/%'")
            .unwrap()
            .exists([])
            .unwrap()
    };
    until(|| active().then_some(()));
    t.call("bots.tools.cancelProblems", args);
    let (ok, r) = proc.finish(2);
    assert!(!ok && text(&r["error"]).contains("取り消し"));
    assert!(!active());
    let bot = &b["bot"];
    assert_eq!(
        t.call("bots.tools.connect", json!({"botId":bot,"name":"stdio"}))["tools"],
        json!(["sample"])
    );
    let proc = t.begin("bots.tools.connect", json!({"botId":bot,"name":"stall"}));
    until(|| active().then_some(()));
    assert_eq!(
        t.call(
            "bots.tools.cancelProblems",
            json!({"callerSessionId":b["chat"]})
        )["count"],
        1
    );
    assert!(!proc.finish(2).0);
    let cfg = json!({"name":"example","command":exe,"args":["--fixture-mcp"],"env":[{"key":"DEMO","value":"sample"}]});
    t.call("bots.tools.add", json!({"botId":bot,"config":cfg}));
    let detail = || {
        t.call(
            "bots.tools.details",
            json!({"callerSessionId":b["chat"],"name":"example"}),
        )
    };
    let v = detail()["version"].take();
    let mut update = cfg.clone();
    update["env"] = json!([{"key":"DEMO","keep":true},{"key":"MORE","value":"2"}]);
    let req = json!({"callerSessionId":b["chat"],"botId":bot,"name":"example","version":v,"config":update});
    t.call("bots.tools.update", req.clone());
    t.reject("bots.tools.update", req);
    assert_eq!(
        detail()["server"]["env"],
        json!([{"key":"DEMO","configured":true},{"key":"MORE","configured":true}])
    );
    assert!(!detail().to_string().contains("sample"));
    let saved: V = serde_json::from_str(t.profile(bot)["tools"].as_str().unwrap()).unwrap();
    assert_eq!(saved["example"]["env"]["DEMO"], "sample");
    let stale = detail()["version"].take();
    let paste = json!({"callerSessionId":b["chat"],"name":"inspect","source":"codex mcp add inspect --env TOKEN=hidden -- demo 'spaced arg'"});
    let added = t.call("bots.tools.add", paste.clone());
    assert_eq!(added["tool"]["name"], "inspect");
    assert!(!added.to_string().contains("hidden"));
    assert_eq!(
        t.call("bots.tools.details", json!({"botId":bot,"name":"inspect"}))["server"]["args"],
        json!(["spaced arg"])
    );
    let remote = t.call(
        "bots.tools.problems",
        json!({"botId":bot,"callerSessionId":b["chat"],"scope":"remote"}),
    );
    let urls = rows(&remote["servers"]);
    let url = urls.iter().find(|v| v["name"] == "unsupported").unwrap();
    assert_eq!(url["kind"], "remote");
    assert_eq!(url["detail"], "localhost:1");
    assert!(remote["problems"]["unsupported"].is_null());
    assert!(remote["problems"]["stall"].is_null());
    t.reject(
        "bots.tools.update",
        json!({"botId":bot,"name":"example","version":stale,"config":cfg}),
    );
    t.reject(
        "bots.tools.add",
        json!({"botId":bot,"source":"echo $SECRET | demo"}),
    );
    t.call("bots.tools.remove", json!({"botId":bot,"name":"inspect"}));
    t.call(
        "bots.tools.remove",
        json!({"callerSessionId":b["chat"],"name":"example"}),
    );
    t.reject("bots.tools.details", json!({"botId":bot,"name":"example"}));
    let r = t.call(
        "bots.tools.setHostMcpServers",
        json!({"botId":bot,"callerSessionId":b["chat"],"enabled":true}),
    );
    assert_eq!(r["hostMcpServers"], true);
    let mut summary = t.call("profile", json!({"bot":bot,"toolSummary":true}));
    assert!(summary.get("tools").is_none());
    assert_eq!(rows(&summary["toolState"]["own"]).len(), 3);
    summary["bot"] = bot.clone();
    summary["name"] = json!("接続を維持");
    t.call("bot.save", summary);
    let all = t.begin("bots.tools.problems", json!({"botId":bot}));
    until(|| active().then_some(()));
    t.call("bots.tools.cancelProblems", json!({"botId":bot}));
    assert!(!all.finish(3).0);
    t.call("bots.tools.remove", json!({"botId":bot,"name":"stall"}));
    let tested = t.call("bots.tools.problems", json!({"botId":bot}));
    assert_eq!(tested["checked"], 1);
    assert_eq!(tested["problems"]["stdio"], V::Null);
    assert!(tested["problems"]["unsupported"].is_null());
}

fn home_independence_and_memory(t: &Lab) {
    let [a, b] = pair(t);
    let view = t.call("bots.list", json!({}))["botSidebarView"].take();
    assert_eq!(view["hidePoppedOutBots"], false);
    assert_eq!(view["hideSharedBots"], false);
    assert_eq!(view["workerDisplay"]["projectBadge"], false);
    assert_eq!(view["workerDisplay"]["timestamp"], true);
    let list = t.call("bots.chats", json!({"botId":a["bot"]}));
    assert_eq!(list["chats"][0]["homeOf"], "owner");
    let mut p = t.profile(&a["bot"]);
    let root = path(&p["home"]).to_owned();
    assert_eq!(root.parent().unwrap(), t.home.join("bots"));
    for f in [
        "SOUL.md",
        "MEMORY.md",
        "memory",
        "AGENTS.md",
        "CLAUDE.md",
        "skills",
        "bot.json",
        ".agents/skills",
        ".claude/skills",
    ] {
        assert!(root.join(f).exists(), "{f}");
    }
    assert_eq!(
        fs::read_to_string(root.join("CLAUDE.md")).unwrap(),
        "@AGENTS.md\n"
    );
    p = merge(
        p,
        json!({"bot":a["bot"],"name":"開発2","memory":"新しい記憶"}),
    );
    t.call("bot.save", p.clone());
    t.reject("bot.save", p);
    let refreshed = t.profile(&a["bot"]);
    assert_eq!(refreshed["home"], json!(root));
    assert_eq!(
        t.call(
            "history",
            json!({"id":refreshed["history"][0]["id"],"bot":a["bot"]})
        )["body"],
        "前回"
    );
    let other = t.profile(&b["bot"]);
    assert!(text(&other["memory"]).starts_with("# Memory\n\nOne line per fact"));
    assert_eq!(other["facts"], json!([]));
    assert!(!text(&other["memory"]).contains("前回"));
    fs::write(root.join("SOUL.md"), "外部からの変更").unwrap();
    t.reject("bot.save", merge(refreshed, json!({"bot":a["bot"]})));
}

fn reopen_db(t: &Lab) {
    let [a, _] = pair(t);
    add(t, &a["chat"]);
    let second = t.db();
    let mut stmt = second.prepare("SELECT * FROM items").unwrap();
    let names = stmt
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut cursor = stmt.query([]).unwrap();
    let mut sql = vec![];
    while let Some(row) = cursor.next().unwrap() {
        let mut item = json!({});
        for (idx, key) in names.iter().enumerate() {
            item[key] = match row.get_ref(idx).unwrap() {
                ValueRef::Text(s) => json!(std::str::from_utf8(s).unwrap()),
                ValueRef::Integer(n) => json!(n),
                ValueRef::Null => V::Null,
                v => panic!("unexpected column {key}: {v:?}"),
            };
        }
        sql.push(item);
    }
    let mut snapshot = t.snapshot()["items"].take();
    assert_eq!(snapshot[0]["stale_days"], 5);
    assert_eq!(snapshot[0]["open_work"], 0);
    assert!(snapshot[0]["last_active"].as_i64().is_some());
    for row in snapshot.as_array_mut().unwrap() {
        for derived in ["stale_days", "open_work", "last_active", "unseen"] {
            row.as_object_mut().unwrap().remove(derived);
        }
    }
    assert_eq!(V::Array(sql), snapshot);
    t.check_db();
}

fn misrouted_and_duplicate_answers(t: &Lab) {
    let [a, b] = pair(t);
    let first = add(t, &a["chat"]);
    let second = add(t, &b["chat"]);
    for n in [&first, &second] {
        t.call(
            "item.ask",
            json!({"item":n,"questions":[{"prompt":"選択","options":["1","2"]},{"prompt":"理由"}]}),
        );
    }
    let mut answers = json!({});
    for q in t.questions(&first) {
        answers[q["id"].to_string()] = json!("1");
    }
    t.reject("item.answer", json!({"item":second,"answers":answers}));
    t.reject("item.answer", json!({"item":first,"answers":{"1":"2"}}));
    t.call("item.comment", json!({"item":first,"body":"1"}));
    assert_eq!(t.questions(&first).len(), 2);
    let request = json!({"item":first,"answers":answers});
    t.call("item.answer", request.clone());
    t.reject("item.answer", request);
    assert_eq!(rows(&t.chat(&a["chat"])["messages"]).len(), 1);
    assert_eq!(rows(&t.chat(&b["chat"])["messages"]).len(), 0);
    assert_eq!(t.item(&second)["state"], "needs_you");
    assert_eq!(t.item(&first)["state"], "working");
}

fn replaced_question_refuses_old_answer(t: &Lab) {
    let [a, _] = pair(t);
    let n = add(t, &a["chat"]);
    let ask = |prompt: &str| {
        t.call(
            "item.ask",
            json!({"item":n,"questions":[{"prompt":prompt}]}),
        )
    };
    ask("最初");
    let old = t.questions(&n)[0]["id"].to_string();
    ask("最新");
    t.reject(
        "item.answer",
        json!({"item":n,"answers":{(old):"先ほどの回答"}}),
    );
    let q = t.questions(&n);
    assert_eq!(q.len(), 1);
    assert_eq!(q[0]["prompt"], "最新");
}

fn concurrency_and_cancel(t: &Lab) {
    let [a, _] = pair(t);
    let item = add(t, &a["chat"]);
    t.call(
        "item.set",
        json!({"item":item,"state":"waiting","reason":"CI","revision":1}),
    );
    t.reject("item.set", json!({"item":item,"state":"done","revision":1}));
    t.call("item.snooze", json!({"item":item,"minutes":60}));
    assert!(
        num(&t.item(&item)["snoozed"])
            > std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64
    );
    t.call(
        "item.ask",
        json!({"item":item,"questions":[{"prompt":"確認"}]}),
    );
    t.reject("item.set", json!({"item":item,"state":"done"}));
    t.call("item.set", json!({"item":item,"state":"canceled"}));
    t.reject("item.answer", json!({"item":item,"answers":{"1":"B"}}));
}

fn new_assignee(t: &Lab) {
    let [a, b] = pair(t);
    let n = add(t, &a["chat"]);
    t.call("item.assign", json!({"item":n,"bot":b["bot"]}));
    assert_eq!(t.item(&n)["chat"], b["chat"]);
}

fn group_target_and_boundary(t: &Lab) {
    let [a, b] = pair(t);
    let room = t.call(
        "room.create",
        json!({"name":"設計","members":[a["bot"],b["bot"]]}),
    )["room"]
        .take();
    t.call("room.post", json!({"room":room,"body":"@開発 調べて"}));
    let db = t.db();
    let seats = db
        .prepare("SELECT id FROM chats WHERE room=? ORDER BY rowid")
        .unwrap()
        .query_map([text(&room)], |r| r.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    assert_eq!(
        db.query_row("SELECT chat FROM messages", [], |r| r.get::<_, String>(0))
            .unwrap(),
        seats[0]
    );
    t.call(
        "room.post",
        json!({"room":room,"body":"@everyone 参加してください"}),
    );
    let s = t.chat(&json!(seats[1]));
    assert_eq!(
        rows(&rows(&s["messages"]).last().unwrap()["copies"]).len(),
        1
    );
}

fn named_zone_edits(t: &Lab) {
    let [a, _] = pair(t);
    let paused=t.call("automation.create",json!({"callerSessionId":a["chat"],"creationKey":"pause-test","name":"停止中","prompt":"点検","agentId":"codex","rrule":"FREQ=DAILY;BYHOUR=9;BYMINUTE=0","timezone":"Asia/Tokyo","timezoneExplicit":true,"dtstart":4102444800000i64,"enabled":false}));
    let record = &paused["automation"];
    assert_eq!(record["creationKey"], "pause-test");
    assert_eq!(record.get("runContext"), Some(&V::Null));
    assert_eq!(record.get("sourceContext"), Some(&V::Null));
    assert_eq!(record["enabled"], false);
    assert_eq!(record["nextRunAt"], 4102444800000i64);
    assert_eq!(t.db().query_row("SELECT count(*) FROM schedules WHERE creation_key='pause-test' AND enabled=0 AND wake_at IS NULL",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    let job=t.call("automation.create",json!({"callerSessionId":a["chat"],"name":"日本の朝","prompt":"点検","agentId":"codex","rrule":"freq=daily;byhour=9;byminute=0","timezone":"Asia/Tokyo","timezoneExplicit":true,"dtstart":1}));
    assert_eq!(job["automation"]["rrule"], "FREQ=DAILY;BYHOUR=9;BYMINUTE=0");
    let id = &job["job"];
    let saved = t.call(
        "automation.update",
        json!({"id":id,"updates":{"name":"点検","timezone":"UTC"}}),
    );
    assert_eq!(saved["automation"]["timezone"], "Asia/Tokyo");
    assert_eq!(
        saved["automation"]["nextRunAt"],
        job["automation"]["nextRunAt"]
    );
    let utc = t.call(
        "automation.update",
        json!({"id":id,"updates":{"timezone":"UTC","timezoneExplicit":true}}),
    );
    assert_eq!(utc["automation"]["timezone"], "UTC");
    assert_eq!(num(&utc["automation"]["nextRunAt"]) % 86400000, 9 * 3600000);
    t.reject(
        "automation.update",
        json!({"id":id,"updates":{"timezone":"Unknown/Place","timezoneExplicit":true}}),
    );
    t.check_db();
}

fn armed_schedule_and_missed_window(t: &Lab) {
    let [a, _] = pair(t);
    let input = json!({"callerSessionId":a["chat"],"name":"毎時","prompt":"点検","agentId":"codex","rrule":"FREQ=HOURLY;BYMINUTE=30","dtstart":1,"timezone":"UTC"});
    let id = t.call("automation.create", input)["job"].take();
    let get = || t.call("automation.show", json!({"id":id}))["job"].take();
    let j = get();
    assert_eq!(j["enabled"], 1);
    assert_eq!(j["grace"], 720);
    let at = j["next_run"].as_i64().unwrap();
    let wake = j["wake_at"].as_i64().unwrap();
    assert_eq!((at / 60000) % 60, 30);
    assert!((at..at + 180000).contains(&wake));
    t.call(
        "automation.update",
        json!({"id":id,"updates":{"name":"定例確認"}}),
    );
    assert_eq!(get()["wake_at"], wake);
    t.call(
        "automation.update",
        json!({"id":id,"updates":{"rrule":"FREQ=HOURLY;BYMINUTE=15"}}),
    );
    assert_ne!(get()["next_run"], at);
    t.call(
        "automation.update",
        json!({"id":id,"updates":{"enabled":false}}),
    );
    assert!(get()["next_run"].is_null());
    t.call(
        "automation.update",
        json!({"id":id,"updates":{"enabled":true,"missedRunGraceMinutes":1}}),
    );
    // Schedule the last occurrence well outside the grace window.
    let past = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 60
        - 20;
    let rule = format!("FREQ=HOURLY;BYMINUTE={}", past % 60);
    t.call(
        "automation.update",
        json!({"id":id,"updates":{"rrule":rule}}),
    );
    t.db()
        .execute(
            "UPDATE schedules SET next_run=?1,wake_at=?1+180000 WHERE id=?2",
            rusqlite::params![past as i64 * 60000, id.as_i64().unwrap()],
        )
        .unwrap();
    for _ in 0..2 {
        t.call("tick", json!({}));
    }
    let runs = t.call("automation.show", json!({"id":id}))["runs"].take();
    assert_eq!(rows(&runs).len(), 1);
    assert_eq!(runs[0]["status"], "skipped_missed");
    assert_eq!(runs[0]["scheduledFor"], past * 60000);
    assert!(get()["next_run"].as_i64().unwrap() > (past as i64 + 20) * 60000);
}
fn schedule_at_most_once(t: &Lab) {
    let [a, _] = pair(t);
    let j = t.call(
        "job.add",
        json!({"chat":a["chat"],"title":"毎分","prompt":"一覧","at":"* * * * *","days":"cron"}),
    );
    let tick = || t.call("tick", json!({}));
    tick();
    assert_eq!(t.snapshot()["executions"], json!([]));
    t.call("job.toggle", j);
    // Simulate the first minute boundary without sleeping until it arrives.
    t.db()
        .execute(
            "UPDATE schedules SET next_run=unixepoch()/60*60000,wake_at=unixepoch()/60*60000",
            [],
        )
        .unwrap();
    tick();
    let first = t.snapshot()["executions"][0].take();
    tick();
    let runs = t.snapshot()["executions"].take();
    assert_eq!(
        rows(&runs)
            .iter()
            .filter(|r| r["slot"] == first["slot"])
            .count(),
        1
    );
    t.call("bot.toggle", json!({"bot":a["bot"],"field":"paused"}));
    tick();
    assert_eq!(t.snapshot()["executions"], runs);
}

fn duplicate_request(t: &Lab) {
    let [a, _] = pair(t);
    let msg = json!({"chat":a["chat"],"body":"Hello","nonce":"request"});
    t.call("chat.send", msg.clone());
    assert!(t.reject("chat.send", msg).contains("UNIQUE"));
    assert_eq!(rows(&t.chat(&a["chat"])["messages"]).len(), 1);
}

fn invalid_question_rolls_back(t: &Lab) {
    let [a, _] = pair(t);
    let n = add(t, &a["chat"]);
    t.reject("item.ask",json!({"item":n,"questions":[{"prompt":"正しい"},{"prompt":"不正","options":["A"],"recommended":2}]}));
    assert!(t.questions(&n).is_empty());
    assert_eq!(t.item(&n)["revision"], 1);
}

fn personal_item_and_reassignment(t: &Lab) {
    let [a, b] = pair(t);
    let n = add(t, &a["chat"]);
    t.call(
        "item.set",
        json!({"item":n,"state":"waiting","reason":"CI"}),
    );
    t.call(
        "item.link",
        json!({"item":n,"name":"変更","target":t.root.join("file")}),
    );
    t.call("item.snooze", json!({"item":n,"minutes":15}));
    let before = t.item(&n);
    t.call("item.assign", json!({"item":n,"bot":null}));
    assert_eq!(t.chat(&a["chat"])["messages"], json!([]));
    t.reject(
        "item.ask",
        json!({"item":n,"questions":[{"prompt":"質問"}]}),
    );
    t.call("item.assign", json!({"item":n,"bot":b["bot"]}));
    let after = t.item(&n);
    assert_eq!(after["snoozed"], 0);
    for k in ["state", "reason"] {
        assert_eq!(after[k], before[k]);
    }
    assert_eq!(after["personal"], 0);
    let s = t.call("snapshot", json!({"item":n,"chat":b["chat"]}));
    assert_eq!(s["links"][0]["target"], json!(t.root.join("file")));
    assert_eq!(rows(&s["messages"]).len(), 1);
}

fn folder_move_and_delete(t: &Lab) {
    let [a, b] = pair(t);
    let group = t.call(
        "room.create",
        json!({"name":"連絡","members":[a["bot"],b["bot"]],"folder":"共有"}),
    );
    t.call(
        "bot.save",
        merge(
            t.profile(&a["bot"]),
            json!({"bot":a["bot"],"folder":"共有"}),
        ),
    );
    for (old, new) in [("共有", "作業"), ("作業", "")] {
        t.call("folder.save", json!({"old":old,"name":new}));
        let s = t.snapshot();
        assert_eq!(s["rooms"][0]["folder"], new);
        assert_eq!(s["rooms"][0]["id"], group["room"]);
        assert_eq!(t.profile(&a["bot"])["folder"], new);
        assert_eq!(rows(&s["bots"]).len(), 2);
    }
}

fn preview_reads_only_two_notes(t: &Lab) {
    let dir = t.root.join("source");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("SOUL.md"), "役割").unwrap();
    fs::write(dir.join("config.json"), "private").unwrap();
    assert_eq!(
        t.call("import.preview", json!({"folder":dir})),
        json!({"role":"役割"})
    );
    symlink(dir.join("config.json"), dir.join("MEMORY.md")).unwrap();
    t.reject("import.preview", json!({"folder":dir}));
}

fn read_marks_monotonic_and_group_specific(t: &Lab) {
    let [a, b] = pair(t);
    let r = t.call(
        "room.create",
        json!({"name":"全員","members":[a["bot"],b["bot"]]}),
    );
    let db = t.db();
    let note = |chat: &str| {
        db.execute("INSERT INTO messages(chat,role,body,created,delivery) VALUES(?,'agent','確認',1,'saved')",[chat]).unwrap()
    };
    note(text(&a["chat"]));
    let mut stmt = db.prepare("SELECT id FROM chats WHERE room=?").unwrap();
    for row in stmt
        .query_map([text(&r["room"])], |r| r.get::<_, String>(0))
        .unwrap()
    {
        note(&row.unwrap());
    }
    t.call(
        "chat.seen",
        json!({"chat":r["chat"],"seen":db.last_insert_rowid()}),
    );
    t.call("chat.seen", json!({"chat":r["chat"],"seen":1}));
    assert_eq!(
        rows(&t.snapshot()["chats"])
            .iter()
            .map(|c| num(&c["unread"]))
            .sum::<i64>(),
        1
    );
}

fn migration(t: &Lab) {
    let db = t.db();
    db.execute_batch(include_str!("../../bots/schema.sql"))
        .unwrap();
    db.execute_batch("INSERT INTO bots(id,name,home,face,color,folder,project,agent,model,created) VALUES('orig','old','/tmp/old','A1','#b3dbf4','','','codex','',1);
        INSERT INTO chats(id,bot,title,kind,cwd,agent,model,created) VALUES('thread','orig','旧会話','home','/tmp/old','codex','',1);
        PRAGMA user_version=1;
        INSERT INTO rooms VALUES('one','old',1);").unwrap();
    drop(db);
    let s = t.snapshot();
    assert_eq!(s["rooms"][0]["name"], "old");
    assert_eq!(s["chats"][0]["bot"], "orig");
    assert_eq!(
        t.db()
            .execute("UPDATE bots SET agent='agy' WHERE id='orig'", [])
            .unwrap(),
        1
    );
    t.check_db();
}

fn hourly_and_daily_do_not_interfere(t: &Lab) {
    let [a, _] = pair(t);
    // A migrated schedule last checked four minutes ago. Both schedules are
    // now due, including the full possible 180-second spread.
    let utc = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 60
        - 3;
    let at = format!("{:02}:{:02}", utc / 60 % 24, utc % 60);
    for days in ["hourly", "daily"] {
        let job = t.call(
            "job.add",
            json!({"chat":a["chat"],"title":"確認","prompt":"報告","days":days,"at":at,"catchup":true}),
        );
        t.call("job.toggle", job);
    }
    t.db()
        .execute(
            "UPDATE schedules SET checked=?,next_run=NULL,wake_at=NULL",
            [(utc as i64 - 1) * 60000],
        )
        .unwrap();
    for _ in 0..2 {
        t.call("tick", json!({}));
    }
    assert_eq!(rows(&t.snapshot()["executions"]).len(), 2);
}

fn all_template_packages(t: &Lab) {
    let packages: V =
        serde_json::from_str(include_str!("../../bots/templates/packages.json")).unwrap();
    let catalog = include_str!("../../mods/bots/catalog.js");
    assert_eq!(packages.as_object().unwrap().len(), 24);
    for (key, payload) in packages.as_object().unwrap() {
        assert!(catalog.contains(&format!("\"id\": \"{key}\"")));
        let role = t.call("template.parts", json!({"id":key}))["role"].clone();
        assert!(text(&role).contains("## Never"));
        let b = t.call("bot.save", json!({"name":key,"template":key,"role":role}));
        let p = t.profile(&b["bot"]);
        let setup: V = serde_json::from_slice(
            &fs::read(path(&p["home"]).join("import/shared-setup.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(setup, payload["setup"]);
        let mut skills = rows(&payload["skills"])
            .iter()
            .map(text)
            .collect::<Vec<_>>();
        skills.sort();
        assert_eq!(p["skills"], json!(skills));
        for skill in skills {
            let file = path(&p["home"])
                .join(".agents/skills")
                .join(skill)
                .join("SKILL.md");
            assert!(
                fs::read_to_string(file)
                    .unwrap()
                    .contains(&format!("name: {skill}"))
            );
        }
    }
    let s = t.snapshot();
    let template_jobs: Vec<_> = rows(&s["jobs"])
        .iter()
        .filter(|j| j["kind"] != "look")
        .collect();
    assert_eq!(template_jobs.len(), 16);
    assert!(template_jobs.iter().all(|job| job["enabled"] == 0));
}

fn invalid_cron(t: &Lab) {
    let [a, _] = pair(t);
    for spec in ["0 24 * * *", "*/0 * * * *", "0 17-9 * * 1-5", "* *"] {
        t.reject(
            "job.add",
            json!({"chat":a["chat"],"title":"確認","prompt":"確認","days":"cron","at":spec}),
        );
    }
}
