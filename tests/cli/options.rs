//! Optional arguments of the upstream RPCs, through the public Rust entry point.
use super::*;

cases!(local: worker_snapshot_pages, declared_project_skills,removed_work_history,legacy_mail_receipts,cancel_running_automation, item_mail_history, run_pages_and_mail, item_pages, item_transitions, group_images, creation_sources, session_filters);

pub(super) fn creation_sources(t: &Lab) {
    let source = t.root.join("previous");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("notes.md"), "引き継ぎ").unwrap();
    let a=t.call("bots.create",json!({"name":"資料","importFrom":{"name":"旧担当","path":source,"agent":"claude","app":"export","files":["notes.md"],"reply":" ここにだけ保管\n"},"projectId":source,"avatar":"mascot:A1","avatarColor":"#2277aa","avatarOutfit":"artist"}));
    let bot = &a["bot"];
    assert_eq!(bot["agent"], "claude");
    assert_eq!(bot["avatarColor"], "#2277aa");
    assert_eq!(bot["avatarOutfit"], "artist");
    assert_eq!(bot["importedFrom"]["name"], "旧担当");
    assert!(!bot.to_string().contains("ここにだけ保管"));
    let profile = t.profile(&a["botId"]);
    assert_eq!(profile["project"], json!(source));
    let file = Path::new(text(&profile["home"])).join("import/old-bot-reply.md");
    assert_eq!(fs::read_to_string(file).unwrap(), "ここにだけ保管\n");
    let greeting = |c: &V| {
        t.db()
            .query_row(
                "select body from messages where chat=? and purpose='greeting'",
                [text(c)],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    let s = greeting(&a["chat"]);
    assert!(s.contains("import/old-bot-reply.md") && !s.contains("ここにだけ保管"));
    let b =
        t.create_bot(json!({"name":"次の担当","handOff":[{"id":a["chat"],"name":"資料の照合"}]}));
    assert!(greeting(&b["chat"]).contains("資料の照合"));
    let c=t.create_bot(json!({"name":"比較","seed":{"purpose":"見積書を比較","does":"数量の照合","reports":"依頼主","watches":"対象品目","automations":["月曜朝"]}}));
    let p = t.profile(&c["bot"]);
    for term in ["見積書を比較", "数量の照合", "依頼主", "対象品目", "月曜朝"]
    {
        assert!(text(&p["role"]).contains(term));
    }
    assert!(
        rows(&t.snapshot()["jobs"])
            .iter()
            .all(|j| j["kind"] == "look" && j["enabled"] == 1)
    );
    let m=t.create_bot(json!({"name":"レビュー係 2","templateNameShown":"レビュー係","fromTemplate":{"id":"pr-review","skills":[]},"takingOver":true}));
    let profile = t.profile(&m["bot"]);
    assert!(text(&profile["role"]).contains("レビュー"));
    let setup: V = serde_json::from_slice(
        &fs::read(Path::new(text(&profile["home"])).join("import/shared-setup.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(setup["connectors"], json!(["github"]));
    assert_eq!(setup["eventsSuggested"][0]["source"], "github");
    for bad in [
        json!({"app":"export","path":source}),
        json!({"app":"export","path":source,"name":"旧担当","reply":"x".repeat(200001)}),
    ] {
        t.reject("bots.create", json!({"name":"無効","importFrom":bad}));
    }
}
fn session_filters(t: &Lab) {
    let a = t.create_bot(json!({"name":"担当","takingOver":true}));
    let b = &a["bot"];
    let c = &a["chat"];
    let roster = t.call(
        "bots.roster",
        json!({"callerTerminalHandle":c,"withoutChats":true,"allComputers":false}),
    );
    assert!(roster["bots"][0]["chats"].is_null());
    assert_eq!(
        t.call("bots.work.list", json!({"callerSessionId":c}))["botName"],
        "担当"
    );
    let outsider = bot(t, "別担当");
    t.reject(
        "bots.work.list",
        json!({"callerSessionId":c,"botId":outsider["bot"]}),
    );
    let req = json!({"botId":b,"newChatId":"new-thread","title":"並行"});
    let id = t.call("bots.session.start", req.clone())["sessionId"].take();
    t.send(&id, "先行メッセージ");
    let second = t.call("bots.session.start", req)["sessionId"].take();
    assert_ne!(second, id);
    t.reject(
        "bots.chats.close",
        json!({"chatIds":[id],"callerSessionId":c}),
    );
    t.call(
        "bots.chatTree",
        json!({"chatId":id,"botId":b,"finishedAfter":{"at":1700000000000i64,"key":"1"}}),
    );
    t.call(
        "bots.chats",
        json!({"callerSessionId":c,"excludeWorkers":true,"all":true}),
    );
    t.call(
        "bots.chats.search",
        json!({"botId":b,"person":"owner","query":"並行"}),
    );
    t.call(
        "bots.chats.open",
        json!({"bot":"担当","chatId":id,"callerSessionId":c}),
    );
    t.call(
        "bots.chats.close",
        json!({"chatIds":[second],"callerSessionId":c}),
    );
    assert_eq!(
        t.db()
            .query_row(
                "select closed from chats where id=?",
                [text(&second)],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}

fn bot(t: &Lab, name: &str) -> V {
    t.create_bot(json!({"name":name,"takingOver":true}))
}
fn picture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("mods/bots/faces/A1.webp")
}
pub(super) fn group_images(t: &Lab) {
    let a = bot(t, "東");
    let b = bot(t, "西");
    let group = t.call(
        "bots.groups.create",
        json!({"name":"調整","botIds":[a["bot"],b["bot"]],"openTab":true}),
    )["room"]
        .take();
    let thread = t.call(
        "bots.groups.newThread",
        json!({"groupId":group,"openTab":true}),
    )["threadId"]
        .take();
    let mut ids = vec![];
    for (n, msg) in ["確認", "次"].iter().enumerate() {
        let r=t.call("bots.groups.send",json!({"groupId":group,"threadId":thread,"text":msg,"revision":1,"images":[picture()],"messageId":format!("a8383b44-c10e-4539-9ecc-2f8a3c24c25{n}")}));
        ids.push(r["sequence"].clone());
    }
    let page = t.call(
        "bots.groups.read",
        json!({"groupId":group,"threadId":thread,"beforeSequence":ids[1]}),
    );
    assert_eq!(rows(&page["messages"]).len(), 1);
    assert_eq!(page["messages"][0]["sequence"], ids[0]);
    assert!(!rows(&page["messages"][0]["images"]).is_empty());
}
fn item_pages(t: &Lab) {
    let a = bot(t, "主");
    let c = &a["chat"];
    let b = &a["bot"];
    let add = |name: &str| {
        t.call("bots.items.add",json!({"callerSessionId":c,"title":name,"doneMeans":"原票照合","status":"working","retryRequest":name}))["uid"].take()
    };
    let one = add("原票");
    let two = add("予定");
    let three = add("差分");
    let link = "file:output/result.md";
    t.call(
        "bots.items.link",
        json!({"callerSessionId":c,"retryRequest":"link","item":one,"refs":[link]}),
    );
    let r=t.call("bots.items.list",json!({"callerSessionId":c,"all":true,"chat":format!("chat:{}",text(c)),"link":link,"statuses":["working","planned"],"everyone":true}));
    assert_eq!(rows(&r["items"]).len(), 1);
    assert_eq!(r["items"][0]["uid"], one);
    assert_eq!(r["items"][0]["doneMeans"], "原票照合");
    t.call("bots.items.cancel",json!({"callerSessionId":c,"retryRequest":"cancel","item":two,"force":true,"reason":"重複"}));
    t.call("bots.items.done",json!({"callerSessionId":c,"retryRequest":"done","item":three,"force":true,"reason":"検証","note":"一致"}));
    let list = "bots.items.owner.list";
    let short = t.call(
        list,
        json!({"botId":b,"chatId":c,"person":null,"uids":[two],"summary":true}),
    );
    assert_eq!(rows(&short["items"]).len(), 1);
    assert_eq!(short["counts"]["working"], 1);
    assert_eq!(short["counts"]["done"], 1);
    let no = t.call(list, json!({"botId":b,"person":"other-account"}));
    assert!(rows(&no["items"]).is_empty());
    let first = t.call(list, json!({"botId":b,"everyone":true,"closedLimit":1}));
    assert_eq!(rows(&first["items"]).len(), 2);
    let rest = t.call(
        list,
        json!({"botId":b,"closedOnly":true,"closedCursor":first["nextClosedCursor"]}),
    );
    assert_eq!(rows(&rest["items"]).len(), 1);
    assert_eq!(rest["items"][0]["uid"], two);
    let needs = t.call(list, json!({"botId":b,"needsYouOnly":true}));
    assert!(rows(&needs["items"]).is_empty());
    assert_eq!(needs["counts"], json!({}));
    let event = t.call(
        "bots.items.show",
        json!({"item":one,"callerSessionId":c,"botId":b}),
    )["item"]["othersLastEventId"]
        .take();
    let marked = t.call(
        "bots.items.owner.mark",
        json!({"botId":b,"marks":{(text(&one)):{"seen":1}}}),
    );
    assert_eq!(marked["marks"][text(&one)]["seen"], 1);
    t.call(
        "bots.items.owner.opened",
        json!({"botId":b,"seenEventId":event}),
    );
    let pruned = t.call(
        "bots.items.owner.mark",
        json!({"botId":b,"marks":{},"prune":[one]}),
    );
    assert!(pruned["marks"][text(&one)].is_null());
}
pub(super) fn item_transitions(t: &Lab) {
    let a = bot(t, "東");
    let b = bot(t, "西");
    let c = &a["chat"];
    let id = &a["bot"];
    let out = t.call(
        "bots.items.add",
        json!({"title":"引継ぎ","callerSessionId":c,"forBot":"bot:西"}),
    )["uid"]
        .take();
    let show = |item: &V| t.call("bots.items.owner.show", json!({"item":item}));
    let first = show(&out);
    assert_eq!(first["item"]["ownerBotId"], b["bot"]);
    let ver = &first["item"]["version"];
    t.call("bots.items.reassign",json!({"callerSessionId":b["chat"],"retryRequest":"back","item":out,"to":"bot:東","chat":c,"expectedVersion":ver,"note":"原本の確認"}));
    assert_eq!(show(&out)["item"]["ownerBotId"], *id);
    let req = |n: i32| format!("33333333-1234-4234-8111-00000000000{n}");
    let skill = t.root.join("SKILL.md");
    fs::write(&skill, "# 見積").unwrap();
    t.call("bots.items.set",json!({"item":out,"callerSessionId":c,"retryRequest":"one","comment":"変更点","files":[picture()],"force":false,"status":"working"}));
    t.call("bots.items.comment",json!({"item":out,"callerSessionId":c,"retryRequest":"two","text":"原票","files":[picture(),skill]}));
    t.call("bots.items.set",json!({"item":out,"callerSessionId":c,"status":"needs_you","ask":{"questions":[{"prompt":"金額","options":[]},{"prompt":"備考","options":[]}]}}));
    let ask = show(&out);
    let q = &ask["item"]["questionId"];
    let reply = json!({"botId":id,"item":out,"questionId":q,"requestId":req(1),"text":"金額 → 37","images":[picture()],"skills":[{"name":"review","path":skill}],"skipped":[1]});
    t.call("bots.items.owner.comment", reply.clone());
    t.call("bots.items.owner.comment", reply);
    let events = show(&out);
    let all = rows(&events["events"]);
    let pivot = &all[2]["eventId"];
    let newest = t.call(
        "bots.items.owner.show",
        json!({"item":out,"botId":id,"newest":true,"before":pivot}),
    );
    assert_eq!(rows(&newest["events"]), &all[..2]);
    let later = t.call(
        "bots.items.owner.show",
        json!({"item":out,"botId":id,"after":pivot}),
    );
    assert_eq!(rows(&later["events"]), &all[3..]);
    t.call("bots.items.owner.status",json!({"botId":id,"requestId":req(2),"items":[out],"status":"waiting","note":"一次資料待ち","comment":"確認中"}));
    let fact = show(&out);
    t.call("bots.items.owner.snooze",json!({"requestId":req(3),"botId":id,"items":[{"item":out,"othersLastEventId":fact["item"]["othersLastEventId"]}],"until":(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64+600000)}));
    t.call("bots.items.owner.reassign",json!({"requestId":req(4),"botId":id,"item":out,"assignee":{"kind":"owner"},"note":"代行する"}));
    assert_eq!(show(&out)["item"]["assignee"]["kind"], "owner");
}

fn item_mail_history(t: &Lab) {
    let a = bot(t, "Aoi");
    let b = bot(t, "Beni");
    let item = t.call(
        "bots.items.add",
        json!({"callerSessionId":a["chat"],"title":"引継ぎ"}),
    )["uid"]
        .take();
    let comment = json!({"botId":a["bot"],"item":item,"text":"追記","plain":true,"requestId":"6843e2c4-d9dc-42b6-b226-b50864cc9992"});
    t.call("bots.items.owner.comment", comment.clone());
    t.call("bots.items.owner.comment", comment);
    t.call("bots.items.reassign",json!({"callerSessionId":a["chat"],"item":item,"to":"bot:Beni","note":"照合","retryRequest":"assign"}));
    t.call("bots.items.owner.reassign",json!({"botId":b["bot"],"item":item,"assignee":{"kind":"owner"},"note":"受取","requestId":"6843e2c4-d9dc-42b6-b226-b50864cc9993"}));
    let all = t.call("orchestration.inbox", json!({"limit":8}));
    assert_eq!(all["count"], 2, "{all}");
    for (m, (c, subject)) in rows(&all["messages"]).iter().zip([
        (&b["chat"], "Aoi reassigned it to you"),
        (&a["chat"], "Your owner commented"),
    ]) {
        assert_eq!(m["from_handle"], "orca:items");
        assert_eq!(m["to_handle"], format!("orca_session_id:{}", text(c)));
        assert!(text(&m["subject"]).starts_with(subject), "{m}");
        let payload: V = serde_json::from_str(text(&m["payload"])).unwrap();
        let reference = &payload["botItems"][0];
        assert_eq!(reference["uid"], item);
        assert!(text(&reference["eventId"]).starts_with('e'));
        assert!(text(&m["body"]).contains(text(&reference["eventId"])));
        if c == &a["chat"] {
            assert_eq!(payload["ownerSourced"], true);
            assert_eq!(reference["kind"], "commented");
            assert_eq!(payload["itemOwner"]["botId"], a["bot"]);
            assert!(text(&m["body"]).contains("<<<\n追記\n>>>"));
        } else {
            assert!(payload.get("ownerSourced").is_none());
            assert_eq!(reference["kind"], "reassigned");
            assert_eq!(payload["itemOwner"]["botId"], b["bot"]);
        }
        let mine = t.call("orchestration.inbox", json!({"terminal":c}));
        assert_eq!(mine["count"], 1);
        assert_eq!(mine["messages"][0]["id"], m["id"]);
    }
    t.call("automation.create",json!({"chat":a["chat"],"title":"点検","prompt":"確認","days":"weekdays","at":"08:30","enabled":false}));
    let task = t.call(
        "bots.items.add",
        json!({"callerSessionId":a["chat"],"title":"確認"}),
    )["uid"]
        .take();
    t.call("bots.items.owner.status",json!({"botId":a["bot"],"items":[task],"status":"waiting","note":"確認待ち","requestId":"a13c9705-1050-4891-b898-d8a1dc304045"}));
    let latest = t.call("orchestration.inbox", json!({"terminal":a["chat"]}));
    assert_eq!(latest["count"], 2, "{latest}");
    assert!(text(&latest["messages"][0]["subject"]).contains("moved it to Waiting"));
    let message = &latest["messages"][0];
    assert!(text(&message["body"]).contains("確認待ち"));
    assert!(text(&message["body"]).contains("待ちの条件"));
    let payload: V = serde_json::from_str(text(&message["payload"])).unwrap();
    assert_eq!(payload["botItems"][0]["kind"], "status");
}

fn run_pages_and_mail(t: &Lab) {
    let a = bot(t, "連絡係");
    let b = bot(t, "集計係");
    let from = &a["chat"];
    let to = &b["chat"];
    let make = |what: &str| {
        t.call(
            "orchestration.runCreate",
            json!({"from":from,"objective":what}),
        )["run"]["id"]
            .take()
    };
    let run = make("集計");
    let other = make("再集計");
    let first = t.call("orchestration.runList", json!({"limit":1}));
    assert_eq!(first["runs"][0]["id"], other);
    assert!(first["nextCursor"].is_string());
    let next = t.call(
        "orchestration.runList",
        json!({"limit":1,"cursor":first["nextCursor"]}),
    );
    assert_eq!(next["runs"][0]["id"], run);
    t.call(
        "orchestration.runUse",
        json!({"id":run,"from":from,"takeoverLegacy":false}),
    );
    let removed = t.call(
        "orchestration.runShow",
        json!({"from":from,"id":run,"removed":true,"cursor":"500"}),
    );
    assert_eq!(rows(&removed["removedWork"]["items"]).len(), 0);
    let ask = t.call(
        "orchestration.ask",
        json!({"from":from,"to":to,"run":run,"question":"進捗は？","wait":false,"manual":true}),
    );
    let id = &ask["message"];
    let mid = id
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| id.to_string());
    for op in ["orchestration.partyLocation", "orchestration.partyOpen"] {
        let row = t.call(op, json!({"address":to,"messageIds":[mid]}));
        assert_eq!(row["chat"], *to);
    }
    t.reject(
        "orchestration.check",
        json!({"terminal":to,"run":run,"peek":true}),
    );
    let unread = t.call(
        "orchestration.check",
        json!({"terminal":to,"unread":true,"inject":true}),
    );
    assert!(text(&unread["formatted"]).contains("進捗"));
    assert_eq!(
        t.call("orchestration.check", json!({"terminal":to,"unread":true}))["count"],
        0
    );
    assert_eq!(
        t.call("orchestration.check", json!({"terminal":to,"all":true}))["count"],
        1
    );
    t.reject(
        "orchestration.reply",
        json!({"from":to,"run":other,"id":mid,"body":"別件"}),
    );
    t.call(
        "orchestration.reply",
        json!({"from":to,"run":run,"id":mid,"body":"未着"}),
    );
    let item = t.call(
        "bots.items.add",
        json!({"callerSessionId":to,"title":"明細"}),
    )["uid"]
        .take();
    let mut detail=json!({"from":from,"to":to,"subject":"明細","body":"添付を確認","item":item,"files":[picture()],"run":run,"delivery":"queue","waitForLifecycleSettlement":true,"devMode":false});
    t.reject("orchestration.send",detail.clone());
    detail["type"]=json!("question");
    t.reject("orchestration.send",detail.clone());
    detail["to"]=json!("bot:集計係");
    let sent=t.call("orchestration.send",detail);
    assert_eq!(sent["message"]["subject"], "明細");
    let inbox = t.call("orchestration.inbox", json!({"run":run,"terminal":to}));
    assert_eq!(rows(&inbox["messages"]).len(), 2);
    assert_eq!(inbox["count"], 2);
    let single = t.call(
        "orchestration.inbox",
        json!({"run":run,"terminal":to,"limit":1}),
    );
    assert_eq!(single["count"], 1);
    assert_eq!(rows(&single["messages"]).len(), 1);
    let other_inbox = t.call("orchestration.inbox", json!({"run":other,"terminal":to}));
    assert!(rows(&other_inbox["messages"]).is_empty());
    assert_eq!(other_inbox["count"], 0);
}

fn declared_project_skills(t: &Lab) {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    let a = bot(t, "技能");
    let home = path(&t.profile(&a["bot"])["home"]).to_owned();
    let p = t.root.join("folder");
    let declare = |root: &std::path::Path, name: &str| {
        let path = root.join(name);
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: >-\n  価格の\n  計算\n---\n本文"),
        )
        .unwrap();
    };
    declare(&p.join(".agents/skills"), "sum");
    declare(&p.join(".claude/skills"), "other");
    let indirect = p.join(".agents/skills/link");
    fs::create_dir_all(&indirect).unwrap();
    symlink(
        p.join(".claude/skills/other/SKILL.md"),
        indirect.join("SKILL.md"),
    )
    .unwrap();
    declare(&home.join("skills"), "own");
    // A new profile links both agent directories to the common one.
    #[cfg(unix)]
    fs::remove_file(home.join(".claude/skills")).unwrap();
    #[cfg(windows)]
    fs::remove_dir(home.join(".claude/skills")).unwrap();
    declare(&home.join(".claude/skills"), "helper");
    let scan = || {
        t.call(
            "bots.skillProjects.scan",
            json!({"botId":a["bot"],"repoIds":[p,"missing"]}),
        )
    };
    let view = scan();
    let project = &view["projects"][0];
    assert_eq!(project["skillsDir"], json!(p.join(".agents/skills")));
    assert_eq!(rows(&project["skills"]).len(), 1);
    assert_eq!(project["skills"][0]["name"], "sum");
    assert_eq!(project["skills"][0]["description"], "価格の 計算");
    assert_eq!(view["projects"][1]["status"], "missing");
    assert_eq!(view["own"]["skills"][0]["loadedBy"], json!(["agents"]));
    assert_eq!(view["own"]["agentOnly"][0]["loadedBy"], json!(["claude"]));
    fs::remove_file(p.join(".agents/skills/sum/SKILL.md")).unwrap();
    assert_eq!(scan()["projects"][0]["skills"][0]["name"], "other");
}
fn removed_work_history(t: &Lab) {
    let a = bot(t, "履歴");
    let c = &a["chat"];
    let r = t.call(
        "orchestration.runCreate",
        json!({"from":c,"objective":"履歴"}),
    )["run"]["id"]
        .take();
    let show = |p: V| {
        t.call("orchestration.runShow", merge(json!({"from":c,"id":r}), p))["removedWork"].take()
    };
    let before = show(json!({}));
    assert_eq!(before["coverage"], "complete");
    assert_eq!(before["tasks"], 0);
    assert!(before.get("entries").is_none());
    let db = t.db();
    db.execute("INSERT INTO items(bot,chat,title,goal,state,updated,run) VALUES(?,?,'休止','確認','canceled',1000,?)",rusqlite::params![text(&a["bot"]),text(c),text(&r)]).unwrap();
    let item = db.last_insert_rowid();
    assert_eq!(show(json!({"removed":true}))["tasks"], 0);
    db.execute("DELETE FROM items WHERE id=?", [item]).unwrap();
    let removed = show(json!({"removed":true}));
    assert_eq!(removed["tasks"], 1);
    let entry = &removed["entries"][0];
    assert_eq!(entry["kind"], "task");
    assert_eq!(entry["id"], item.to_string());
    assert_eq!(entry["title"], "休止");
    assert_eq!(entry["status"], "failed");
    db.execute("WITH RECURSIVE steps(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM steps WHERE n<200) INSERT INTO removed_work(run,kind,entity,record) SELECT ?,'task',n,'{}' FROM steps",[text(&r)]).unwrap();
    let first = show(json!({"removed":true}));
    assert_eq!(first["page"]["hasMore"], true);
    assert_eq!(rows(&first["entries"]).len(), 200);
    let last = show(json!({"cursor":first["page"]["nextCursor"]}));
    assert_eq!(last["page"]["hasMore"], false);
    assert_eq!(rows(&last["entries"]).len(), 1);
    t.reject(
        "orchestration.runShow",
        json!({"from":c,"id":r,"cursor":"-1"}),
    );
}
fn legacy_mail_receipts(t: &Lab) {
    let a = bot(t, "送信");
    let b = bot(t, "受信");
    let mailbox =
        json!({"terminal":b["chat"],"compatibilityCliCommand":"orca-dev","types":"status"});
    let check = |p: V| t.call("orchestration.check", merge(mailbox.clone(), p));
    let send = |s: &str| {
        t.call("orchestration.send",json!({"from":a["chat"],"to":b["chat"],"subject":"報告","body":s,"type":"status","manual":true}))["messageId"].take()
    };
    let x = send("1");
    let y = send("2");
    assert_eq!(
        check(json!({"peek":true}))["legacyCompatibility"]["readOnly"],
        true
    );
    let first = check(json!({}));
    let ids = &first["legacyCompatibility"]["ackMessageIds"];
    assert_eq!(ids, &json!([x, y]));
    assert_eq!(check(json!({}))["legacyCompatibility"]["recovery"], true);
    for invalid in [
        json!([y, x]),
        json!([]),
        json!({"messageIds":[x],"types":["question"]}),
        json!([123]),
    ] {
        t.reject(
            "orchestration.check",
            merge(
                mailbox.clone(),
                json!({"compatibilityAck":invalid.to_string()}),
            ),
        );
    }
    let ack = json!({"compatibilityAck":json!({"messageIds":ids,"types":["status"]}).to_string()});
    t.reject(
        "orchestration.check",
        merge(ack.clone(), json!({"terminal":a["chat"]})),
    );
    assert_eq!(check(ack.clone())["duplicate"], false);
    let z = send("3");
    assert_eq!(check(ack)["duplicate"], true);
    assert_eq!(check(json!({}))["messages"][0]["id"], z);
    assert_eq!(
        check(json!({"compatibilityAck":json!([z]).to_string()}))["legacyCompatibility"]["acknowledged"],
        true
    );
    assert_eq!(check(json!({}))["count"], 0);
}
fn cancel_running_automation(t: &Lab) {
    let a = bot(t, "朝当番");
    let job = t.call(
        "automation.create",
        json!({"chat":a["chat"],"title":"朝","days":"daily","at":"09:00","prompt":"報告"}),
    )["job"]
        .take();
    t.call("automation.runNow", json!({"job":job}));
    let db = t.db();
    assert_eq!(db.execute("UPDATE messages SET delivery='running' WHERE id=(SELECT message FROM executions WHERE id=1)",[]).unwrap(),1);
    let args = json!({"automationId":job.to_string(),"runId":"1"});
    t.reject("automation.cancelRun", args.clone());
    assert_eq!(
        db.execute("UPDATE executions SET ack_at=created WHERE id=1", [])
            .unwrap(),
        1
    );
    t.reject(
        "automation.cancelRun",
        json!({"automationId":(job.as_i64().unwrap()+1).to_string(),"runId":"1"}),
    );
    for _ in 0..2 {
        let out = t.call("automation.cancelRun", args.clone());
        assert_eq!(out["run"]["status"], "dispatch_failed", "{out}");
        assert_eq!(out["run"]["errorCode"], "runCancelled");
        assert_eq!(out["run"]["dispatchedAt"], out["run"]["launchedAt"]);
        assert_eq!(db.query_row("SELECT delivery FROM messages WHERE id=(SELECT message FROM executions WHERE id=1)",[],|r|r.get::<_,String>(0)).unwrap(),"running");
    }
}

fn worker_snapshot_pages(t: &Lab) {
    let a = bot(t, "一覧");
    let parent = text(&a["chat"]);
    let bot = text(&a["bot"]);
    let created = t.call(
        "bots.items.add",
        json!({"callerSessionId":parent,"title":"集計"}),
    );
    let number = num(&created["itemId"]);
    let db = t.db();
    let spawn = || {
        let w = t.call("bots.session.start", json!({"botId":bot,"title":"担当"}))["chat"].take();
        db.execute(
            "UPDATE chats SET kind='worker',item=?,parent=? WHERE id=?",
            rusqlite::params![number, parent, text(&w)],
        )
        .unwrap();
        db.execute(
            "INSERT INTO dispatches(item,worker,parent,created,state) VALUES(?,?,?,125,'running')",
            rusqlite::params![number, text(&w), parent],
        )
        .unwrap();
        db.last_insert_rowid()
    };
    let first = spawn();
    let second = spawn();
    let third = spawn();
    let list = |p: V| t.call("orchestration.workerList", merge(json!({"limit":1}), p));
    let all = list(json!({}));
    let pinned = list(json!({"terminalState":"active"}));
    assert_eq!(pinned["page"]["total"], 3);
    assert_eq!(pinned["workers"][0]["dispatchId"], third.to_string());
    let cursor = &pinned["page"]["nextCursor"];
    let next = |cursor: &V| list(json!({"terminalState":"active","cursor":cursor}));
    db.execute(
        "UPDATE dispatches SET state='reported',ended=145 WHERE id=?",
        [second],
    )
    .unwrap();
    let newer = spawn();
    let after = next(cursor);
    assert_eq!(after["workers"][0]["dispatchId"], second.to_string());
    assert_eq!(after["workers"][0]["terminalState"], "released");
    assert_eq!(after["counts"]["active"], 3);
    let last = next(&after["page"]["nextCursor"]);
    assert_eq!(last["workers"][0]["dispatchId"], first.to_string());
    assert_eq!(last["page"]["hasMore"], false);
    assert_eq!(
        list(json!({}))["workers"][0]["dispatchId"],
        newer.to_string()
    );
    assert_eq!(
        list(json!({"cursor":all["page"]["nextCursor"]}))["page"]["total"],
        3
    );
    assert_eq!(
        list(json!({"cursor":third.to_string()}))["workers"][0]["dispatchId"],
        second.to_string()
    );
    t.reject(
        "orchestration.workerList",
        json!({"terminalState":"released","cursor":cursor}),
    );
    t.reject("orchestration.workerList", json!({"cursor":"bad"}));
    db.execute("DELETE FROM worker_pages", []).unwrap();
    t.reject(
        "orchestration.workerList",
        json!({"terminalState":"active","cursor":cursor}),
    );
}
