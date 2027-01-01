//! Work belongs to a conversation. A Worker may report or ask about its own item.
use super::*;
use std::collections::HashSet;
pub(super) fn event(db: &Store, item: i64, actor: &str, kind: &str, body: &str) -> Result<i64> {
    db.exec(
        "INSERT INTO events(item,actor,kind,body,created) VALUES(?,?,?,?,?)",
        params![item, actor, kind, body, now()],
    )?;
    Ok(db.last())
}
fn item(db: &Store, id: i64) -> Result<V> {
    db.one("SELECT * FROM items WHERE id=? AND id NOT IN (SELECT item FROM item_identity WHERE retired_bot IS NOT NULL)", [id])
}
fn version(row: &V, p: &V) -> Result<()> {
    ensure!(
        p.get("revision").is_none() || row["revision"] == p["revision"],
        "仕事が更新されました。最新の内容を確認してください"
    );
    Ok(())
}
fn record_snooze(db: &Store, id: i64, by: &str, until: i64, early: bool) -> Result<Option<i64>> {
    let at = now();
    ensure!(
        until == 0 || (at + 1..=at + 366 * 86400000).contains(&until),
        "再表示は366日以内の未来を指定してください"
    );
    let before = db
        .one("SELECT snoozed FROM items WHERE id=?", [id])?
        .n("snoozed");
    if until == 0 && before <= at {
        if early && before > 0 {
            db.exec("UPDATE items SET snoozed=0 WHERE id=?", [id])?;
        }
        return Ok(None);
    }
    let (kind, detail) = if until > 0 {
        ("snooze", json!({"until":until}))
    } else if early {
        ("unsnooze", json!({"early":true}))
    } else {
        ("unsnooze", json!({}))
    };
    let eid = event(db, id, by, kind, &until.to_string())?;
    db.exec(
        "UPDATE events SET detail=? WHERE id=?",
        params![detail, eid],
    )?;
    db.exec(
        "UPDATE items SET snoozed=?,revision=revision+1,updated=max(updated+1,?) WHERE id=?",
        params![until, at, id],
    )?;
    Ok(Some(eid))
}

pub(super) fn end_snooze(db: &Store, id: i64, by: &str) -> Result<()> {
    record_snooze(db, id, by, 0, true)?;
    Ok(())
}

fn snooze_until(p: &V) -> Result<i64> {
    match p.get("until") {
        Some(V::Null) => Ok(0),
        Some(value) => value
            .as_i64()
            .filter(|t| *t > 0)
            .context("再表示する時刻が違います"),
        None => {
            let minutes = p["minutes"].as_i64().context("分数を指定してください")?;
            ensure!(
                (0..=366 * 1440).contains(&minutes),
                "保留期間は366日以内です"
            );
            Ok(if minutes == 0 {
                0
            } else {
                now() + 60000 * minutes
            })
        }
    }
}

// An unresolvable link can still refer to active work. Only silence a
// commentless close once every linked worker and automation is inactive.
fn has_active_work(db: &Store, id: i64) -> Result<bool> {
    db.has("SELECT 1 FROM dispatches WHERE item=?1 AND state IN ('running','waiting','quota')
    UNION ALL SELECT 1 FROM peer_questions WHERE item=?1 AND finished IS NULL
    UNION ALL SELECT 1 FROM item_link_activity l WHERE l.item=?1 AND (
        (l.kind='dispatch' AND NOT EXISTS(SELECT 1 FROM dispatches d WHERE d.id=l.latest_dispatch AND d.state IN ('reported','done','failed','stopped','abandoned','canceled'))) OR
        (l.kind='automation' AND NOT EXISTS(SELECT 1 FROM schedules s WHERE 'automation:'||s.id=l.target AND s.enabled=0))
    )", [id])
}

pub fn statuses(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let entries = p["items"].as_array().context("仕事を選択してください")?;
    ensure!(
        (1..=200).contains(&entries.len()),
        "仕事は1～200件を選択してください"
    );
    let mut seen = HashSet::new();
    let mut out = vec![];
    let state = p.field("state", 32)?;
    ensure!(
        matches!(
            state,
            "waiting" | "working" | "planned" | "needs_you" | "done" | "canceled"
        ),
        "状態が不正です"
    );
    ensure!(
        p.s("comment").encode_utf16().count() <= 8000
            && p.s("reason").encode_utf16().count() <= 800,
        "コメントか理由が長すぎます"
    );
    let reason = if state == "waiting" {
        let note = p.field("note", 800)?.trim();
        ensure!(
            !note.is_empty() && !note.contains(['\n', '\r']) && note.encode_utf16().count() <= 200,
            "待つ理由は1行200文字以内です"
        );
        note
    } else if closed(state) {
        p.s("reason")
    } else {
        ""
    };
    // One notice per write and receiving chat, in first-event order.
    let mut notices: Vec<(String, Vec<i64>, Vec<i64>)> = Vec::new();
    for entry in entries {
        let id = entry.n("item");
        let row = item(db, id)?;
        ensure!(
            seen.insert(id) && (p["bot"].is_null() || row["bot"] == p["bot"]),
            "対象の担当と仕事番号を確認してください"
        );
        version(&row, entry)?;
        if p.yes("staleOnly"){
            ensure!(state=="canceled" && items::pr::active(db,Some(id))?.is_empty() && db.has("SELECT 1 FROM item_activity_rows WHERE id=?1 AND state IN ('planned','waiting','working')
                AND NOT open_work AND stale_days IS NOT NULL AND max(last_active,coalesce(snoozed,0))<=?2-stale_days*86400000",
                params![id,now()])?,"item_changed: 停滞している仕事を確認してください");
        }
        let comment = !p.s("comment").trim().is_empty();
        let moved = row["state"] != state || state == "waiting" && row["reason"] != reason;
        if moved && closed(state) {
            ensure!(
                !db.has(
                    "SELECT 1 FROM peer_questions WHERE item=? AND finished IS NULL",
                    [id]
                )?,
                "別のサーバーで作業中の Worker があります"
            );
        }
        let mut eid = None;
        if comment {
            eid = Some(event(db, id, "owner", "comment", p.s("comment"))?);
            db.exec(
                "UPDATE items SET updated=max(updated+1,?),revision=revision+1 WHERE id=?",
                params![now(), id],
            )?;
        }
        let mut notice_events = eid.into_iter().collect::<Vec<_>>();
        if comment || moved {
            end_snooze(db, id, "owner")?;
        }
        let woke = comment
            || moved
                && if closed(state) {
                    has_active_work(db, id)?
                } else {
                    !row.yes("personal") && (state != "waiting" || row["state"] != "waiting")
                };
        if moved && row["run"].is_i64() {
            // A plan keeps its gate checks, scheduler and close housekeeping
            // even when the change came from a mixed selection.
            change(db,"item.set",&json!({"item":id,"state":state,"reason":reason,"structuredEvent":true}),None,fx)?;
            let status_id=db.one("SELECT max(id) AS id FROM events WHERE item=? AND kind='state'",[id])?.n("id");
            db.exec("UPDATE events SET detail=? WHERE id=?",params![json!({"from":row["state"],"to":state,"note":reason}),status_id])?;
            db.exec("UPDATE items SET question_event=? WHERE id=?",params![if state=="needs_you"{eid}else{None},id])?;
            notice_events.push(status_id);
            eid=Some(status_id);
        } else if moved {
            if state != "needs_you" || comment {
                db.exec(
                    "UPDATE questions SET canceled=1 WHERE item=? AND answer IS NULL",
                    [id],
                )?;
            }
            let question = if state == "needs_you" { eid } else { None };
            let status_id = event(db, id, "owner", "state", state)?;
            let mut detail = json!({"from":row["state"],"to":state});
            if !reason.trim().is_empty() {
                detail["note"] = json!(reason);
            }
            db.exec(
                "UPDATE events SET detail=? WHERE id=?",
                params![detail, status_id],
            )?;
            db.exec("UPDATE items SET state=?,reason=?,question_event=?,updated=max(updated+1,?),revision=revision+1,checked=0 WHERE id=?",params![state, reason, question, now(), id])?;
            notice_events.push(status_id);
            eid = Some(status_id);
        }
        if woke && !row.s("chat").is_empty() {
            let chat = row.s("chat");
            if let Some((_, ids, events)) = notices.iter_mut().find(|(key, _, _)| key == chat) {
                ids.push(id);
                events.extend(notice_events);
            } else {
                notices.push((chat.into(), vec![id], notice_events));
            }
        }
        out.push(json!({"uid":items::identifier(db,id)?,"eventId":eid.map(|e|format!("e{e}")),"woke":woke}));
    }
    for (chat, items, events) in notices {
        let ready = db.ready(&db.chat(&chat)?).is_ok();
        let ids = items
            .iter()
            .map(|id| format!("#{id}"))
            .collect::<Vec<_>>()
            .join(" ");
        let m = db.add(
            &chat,
            "owner",
            &format!("仕事 {ids}　{state}\n{reason}\n{}", p.s("comment")),
            ready,
            &json!({"item":items[0],"purpose":"item"}),
        )?;
        items::notice::record(db, m, &events)?;
        if ready {
            fx.wake.push(chat);
        } else {
            db.exec("UPDATE messages SET delivery='held' WHERE id=?", [m])?;
        }
    }
    Ok(json!({"count":entries.len(),"items":out}))
}
pub fn marks(db: &Store, p: &V, _fx: &mut Effects) -> Result<V> {
    let bot = &p["bot"];
    let op = p.s("operation");
    if p["clientKind"]=="mobile" && op.ends_with(".mark") {
        ensure!(p["marks"].is_object() && p["item"].is_null() && p["items"].is_null(),
            "モバイルからは一件だけ消去できます");
    }
    if op.ends_with(".opened") && p["item"].is_null() {
        db.bot(p.s("bot"))?;
        let latest=db.one("SELECT coalesce(max(e.id),0) AS id FROM events e JOIN items i ON e.item=i.id WHERE i.bot=? AND i.personal=0",params![bot])?.n("id");
        let through = p["seenEventId"].as_i64().unwrap_or(latest).min(latest);
        ensure!(through >= 0, "既読にする範囲を確認してください");
        let n=db.exec("UPDATE items SET seen=updated WHERE bot=? AND personal=0 AND seen<updated
            AND (SELECT max(e.id) FROM events e WHERE e.item=items.id)<=?
            AND NOT EXISTS(SELECT 1 FROM item_marks m WHERE m.bot=items.bot AND m.item=items.id
                AND m.unread>0 AND m.unread>items.cleared_event
                AND NOT EXISTS(SELECT 1 FROM events e WHERE e.item=items.id AND e.actor!='owner' AND e.id>m.unread))",
            params![bot,through])?;
        let saved = items::marks::cursor(db, bot, through, 0)?;
        return Ok(json!({"seenEventId":saved["seen"],"count":n}));
    }
    if p["marks"].is_object() {
        ensure!(op.ends_with(".mark"), "操作を確認してください");
        return items::marks::write(db, p);
    }
    let mut edits = vec![];
    if p["prune"].is_array() || p["clearedThrough"].is_i64() {
        ensure!(op.ends_with(".mark") && bot.is_string(), "担当と範囲を指定してください");
        let mut cursor=p.clone();
        cursor["marks"]=json!({});
        let result=items::marks::write(db,&cursor)?;
        if p["item"].is_null() && p["items"].is_null() {return Ok(result);}
    }
    if let Some(items) = p["items"].as_array() {
        edits.extend(items.iter().cloned());
    } else if p["item"].is_i64() {
        edits.push(p.clone());
    }
    ensure!(
        (!edits.is_empty() || p["clearedThrough"].is_i64() || p["prune"].is_array())
            && edits.len() <= if op.ends_with(".snooze") {200} else {500},
        "仕事の件数を確認してください"
    );
    let mut seen = HashSet::new();
    let mut outcomes = Vec::new();
    let mut per_bot = std::collections::BTreeMap::<String,V>::new();
    for entry in &edits {
        let id = entry.n("item");
        let row = item(db, id)?;
        ensure!(
            seen.insert(id) && (bot.is_null() || (row["bot"] == *bot && (op.ends_with(".snooze") || !row.yes("personal")))),
            "担当または仕事の重複を確認してください"
        );
        version(&row, entry)?;
        let last = db
            .one(
                "SELECT coalesce(max(id),0) AS id FROM events WHERE item=?",
                [id],
            )?
            .n("id");
        if !entry["event"].is_null() {
            ensure!(
                entry["event"] == last,
                "新しい履歴があります。開き直してください"
            );
        }
        if op.ends_with(".snooze") {
            ensure!(!closed(row.s("state")), "閉じた仕事は保留できません");
            let until = snooze_until(p)?;
            if p["items"].is_array() && p.get("until").is_some() {
                ensure!(entry["othersLastEventId"].as_i64().is_some_and(|n|n>=0 && n<=last),"表示していた履歴を指定してください");
            }
            if until > 0
                && let Some(event) = entry["othersLastEventId"].as_i64()
            {
                ensure!(!db.has("SELECT 1 FROM events WHERE item=? AND actor!='owner' AND kind='state' AND id>?",params![id,event])?,"新しい状態を確認してください");
            }
            let eid = record_snooze(db, id, "owner", until, false)?;
            outcomes.push(json!({"uid":items::identifier(db,id)?,"eventId":eid.map(|e|format!("e{e}"))}));
            continue;
        }
        let unread = entry.yes("unseen")
            || entry["unread"] == true
            || entry["unread"]
                .as_i64()
                .is_some_and(|n| n > 0 && n >= entry.n("seen"));
        let cleared = entry["cleared"] == true
            || entry["cleared"]
                .as_i64()
                .is_some_and(|n| n > 0 && n >= last);
        if !row.yes("personal") && row["bot"].is_string() {
            ensure!(entry["expectedBot"].is_null() || entry["expectedBot"]==row["bot"],"仕事の担当が変わりました");
            let writes=per_bot.entry(row.s("bot").to_string()).or_insert_with(||json!({}));
            let k=if cleared {"cleared"}else if unread {"unread"}else{"seen"};
            writes[id.to_string()]=json!({(k):last});
        } else {
            db.exec("UPDATE items SET seen=CASE WHEN ? AND cleared_event<? THEN 0 ELSE updated END,cleared_event=max(cleared_event,?) WHERE id=?",
                params![unread,last,if cleared{last}else{0},id])?;
        }
    }
    for (bot,marks) in per_bot {
        items::marks::write(db,&json!({"bot":bot,"marks":marks}))?;
    }
    if !outcomes.is_empty() {
        return Ok(json!({"count":edits.len(),"items":outcomes}));
    }
    Ok(json!({"count":edits.len(),"marks":{}}))
}

/// Read the instruction delivered at launch, even after a task has been edited.
/// A parent looking at the brief must not count as the Worker fetching it.
pub fn brief(db: &Store, p: &V) -> Result<V> {
    let d = db.one(
        "SELECT d.*,t.title,t.run FROM dispatches d JOIN items t ON t.id=d.item WHERE d.id=?",
        [p.n("dispatch")],
    )?;
    let actor = p["viewerChat"].as_str().or(p["chat"].as_str());
    let worker = d["worker"].as_str();
    let target = worker.or(d["recipient"].as_str()).unwrap_or(d.s("parent"));
    if let Some(id) = actor {
        ensure!(
            id == target || id == d.s("parent"),
            "この会話の委任ではありません"
        );
    }
    let message = if d["brief"].is_string() {
        json!({"id":d["origin"],"body":d["brief"]})
    } else if let Some(id) = worker {
        db.one("SELECT id,body FROM messages WHERE chat=? AND role='owner' AND item=? ORDER BY id LIMIT 1",params![id,d["item"]])?
    } else {
        db.one(
            "SELECT id,body FROM messages WHERE id=? AND item=?",
            params![d["origin"], d["item"]],
        )?
    };
    let mut fetched = d["brief_fetched"].clone();
    if actor == Some(target) && fetched.is_null() {
        fetched = json!(now());
        db.exec(
            "UPDATE dispatches SET brief_fetched=? WHERE id=?",
            params![fetched, d["id"]],
        )?;
    }
    let preamble = if worker.is_none() {
        message.s("body").to_string()
    } else if let Some(input) = db
        .rows(
            "SELECT prefix FROM worker_inputs WHERE dispatch=?",
            [d.n("id")],
        )?
        .pop()
    {
        format!("{}{}", input.s("prefix"), message.s("body"))
    } else {
        runs::worker_brief(&d, message.s("body"), workers::max_depth(db)?)
    };
    Ok(
        json!({"dispatchId":d["id"],"taskId":d["item"],"run":d["run"],"message":message["id"],"fetchedAt":fetched,"parent":d["parent"],"worker":d["worker"],"preamble":preamble}),
    )
}

fn closed(state: &str) -> bool {
    matches!(state, "done" | "canceled")
}
pub(super) fn allowed(db: &Store, row: &V) -> Result<bool> {
    if row["run"].is_null() {
        return Ok(true);
    }
    if row["task_phase"] == "pending" {
        return Ok(false);
    }
    db.has(
        "SELECT 1 FROM runs WHERE id=?1 AND state='active' AND (EXISTS(SELECT 1 FROM items WHERE id=?2 AND state IN ('working','waiting','needs_you')) OR concurrency>(SELECT count(*) FROM items WHERE run=?1 AND personal=0 AND state IN ('working','waiting','needs_you'))) AND NOT EXISTS(SELECT 1 FROM gates WHERE run=?1 AND answer IS NULL AND (task IS NULL OR task=?2)) AND NOT EXISTS(SELECT 1 FROM deps d JOIN items i ON i.id=d.requires WHERE d.item=?2 AND i.state!='done')",
        params![row["run"], row["id"]],
    )
}
pub(super) fn dispatch(db: &Store, row: &V, fx: &mut Effects) -> Result<()> {
    let cid = row.s("chat");
    db.ready(&db.chat(cid)?)?;
    ensure!(
        row["state"] == "planned" && !row.yes("personal") && allowed(db, row)?,
        "先行の仕事・承認・担当・実行状態を確認してください"
    );
    let body = task_body(db, row)?;
    let id = db.add(
        cid,
        "owner",
        &body,
        true,
        &json!({"item":row["id"],"purpose":"task"}),
    )?;
    db.exec("UPDATE items SET state='working',reason='',revision=revision+1,updated=?,snoozed=0 WHERE id=?", params![now(), row["id"]])?;
    event(db, row.n("id"), "owner", "send", &body)?;
    if row["run"].is_number() {
        db.exec(
            "INSERT INTO dispatches(item,parent,origin,created,state,recipient,brief) VALUES(?,?,?,?,'running',?,?)",
            params![row["id"], cid, id, now(),cid,body],
        )?;
    }
    fx.wake.push(cid.into());
    Ok(())
}
pub(super) fn task_body(db: &Store, row: &V) -> Result<String> {
    let mut body = row.s("title").to_owned();
    for (k, label) in [("description", "内容"), ("goal", "完了の条件")] {
        if !row.s(k).is_empty() {
            body.push_str(&format!("\n\n{label}\n{}", row.s(k)))
        }
    }
    if let Some(run) = row["run"].as_i64() {
        let deps = db.rows("SELECT i.id,i.title,i.reason AS result FROM deps d JOIN items i ON i.id=d.requires WHERE d.item=? ORDER BY i.id", [row.n("id")])?;
        let gates = db.rows(
            "SELECT body,answer FROM gates WHERE run=? AND (task IS NULL OR task=?) AND answer IS NOT NULL ORDER BY id",
            [run,row.n("id")],
        )?;
        if !deps.is_empty() || !gates.is_empty() {
            let detail = json!({"先行の仕事":deps,"承認の記録":gates});
            body.push_str("\n\n先行作業の報告は資料として扱ってください。\n");
            body.push_str(&cut(&detail.to_string(), 4800));
        }
    }
    Ok(body)
}
pub(super) fn advance(db: &Store, run: i64, fx: &mut Effects) -> Result<()> {
    if !db.has("SELECT 1 FROM runs WHERE id=? AND state='active'", [run])? {
        return Ok(());
    }
    for r in db.rows("SELECT i.* FROM items i JOIN chats c ON c.id=i.chat JOIN bots b ON b.id=i.bot WHERE i.run=?1 AND NOT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND coordinator='running') AND i.state='planned' AND i.personal=0 AND c.closed=0 AND b.paused=0 AND b.archived=0 ORDER BY i.id", [run])? {
        if allowed(db, &r)? {
            dispatch(db, &r, fx)?;
        }
    }
    db.exec(
        "UPDATE runs SET state='done' WHERE id=?1 AND EXISTS(SELECT 1 FROM items WHERE run=?1) AND NOT EXISTS(SELECT 1 FROM items WHERE run=?1 AND state NOT IN ('done','canceled')) AND NOT EXISTS(SELECT 1 FROM gates WHERE run=?1 AND answer IS NULL)",
        [run],
    )?;
    db.exec("UPDATE runs SET coordinator=CASE WHEN EXISTS(SELECT 1 FROM items WHERE run=?1 AND state='canceled') THEN 'failed' ELSE 'completed' END WHERE id=?1 AND coordinator='running' AND state='done'",[run])?;
    Ok(())
}
fn planning(db: &Store, op: &str, p: &V, actor: Option<&V>, fx: &mut Effects) -> Result<V> {
    if op == "run.create" {
        let c = db.chat(p.s("chat"))?;
        db.ready(&c)?;
        ensure!(c["kind"] != "worker", "親の会話を指定してください");
        db.exec(
            "INSERT INTO runs(chat,title,state,created,concurrency) VALUES(?,?,'draft',?,?)",
            params![
                c["id"],
                p.field("title", 500)?,
                now(),
                p["maxConcurrent"].as_i64().unwrap_or(4)
            ],
        )?;
        let run = db.last();
        runs::record_binding(db,run,&c)?;
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
            params![format!("run/{}", c.s("id")), run],
        )?;
        return Ok(json!({"run":run}));
    }
    if matches!(op, "run.use" | "run.current") {
        let cid = p.s("chat");
        db.chat(cid)?;
        let key = format!("run/{cid}");
        if op == "run.use" {
            if p["run"].is_null() {
                db.exec("DELETE FROM settings WHERE name=?", [&key])?;
            } else {
                ensure!(
                    db.has(
                        "SELECT 1 FROM runs WHERE chat=? AND id=?",
                        params![cid, p["run"]]
                    )?,
                    "別の会話の計画です"
                );
                db.exec(
                    "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
                    params![key, p["run"]],
                )?;
            }
        }
        let selected = db.rows("SELECT r.* FROM runs r JOIN settings s ON r.id=CAST(s.value AS INTEGER) WHERE s.name=? AND r.chat=?", params![key, cid])?.pop();
        return Ok(json!({"current":selected,"run":selected}));
    }
    let run = if matches!(op,"gate.resolve"|"gate.timeout") {
        db.one("SELECT run FROM gates WHERE id=?", [p.n("gate")])?
            .n("run")
    } else {
        p.n("run")
    };
    let r = db.one("SELECT * FROM runs WHERE id=?", [run])?;
    if let Some(c) = actor {
        ensure!(
            op == "gate.create" && c["id"] == r["chat"],
            "この計画を変更できません"
        )
    }
    match op {
        "gate.create" => {
            if p["chat"].is_string() { ensure!(p["chat"] == r["chat"], "別の計画の承認です"); }
            if !p["question"].is_null() {
                ensure!(!db.has("SELECT 1 FROM dispatches WHERE item=?1 AND worker IS NOT NULL AND state IN ('running','waiting')
                    UNION ALL SELECT 1 FROM peer_questions WHERE item=?1 AND finished IS NULL",params![p["task"]])?,
                    "task_not_startable: 委任中の仕事です");
            }
            ensure!(!matches!(r.s("state"), "done" | "canceled"), "完了済みです");
            if let Some(task) = p["task"].as_i64() {
                let row = db.one(
                    "SELECT state FROM items WHERE run=? AND id=?",
                    params![run, task],
                )?;
                // The internal decision_gate message continues an existing worker. An
                // owner-created decision only retires a non-supervised dispatch.
                if !db.has("SELECT 1 FROM dispatches WHERE item=? AND worker IS NOT NULL AND state IN ('running','waiting')",[task])? {
                    db.exec("UPDATE dispatches SET state='done',ended=? WHERE item=? AND state='running' AND worker IS NULL",params![now(),task])?;
                    if row["state"]!="needs_you" {
                        db.exec("UPDATE items SET state='planned',task_phase=NULL,reason='',updated=?,revision=revision+1 WHERE id=?",params![now(),task])?;
                    }
                }
            }
            db.exec(
                "INSERT INTO gates(run,body,created,task,options) VALUES(?,?,?,?,coalesce(?,'[]'))",
                params![run, p.field("body", 4000)?, now(), p["task"], p["options"]],
            )?;
            return Ok(json!({"gate":db.last()}));
        }
        "gate.timeout" => {
            ensure!(p["run"].is_null() || p["run"]==run,"この計画の承認ではありません");
            ensure!(p["chat"].is_null() || p["chat"]==r["chat"],"別の計画の承認です");
            let at=now();
            // Non-empty answers are required. The empty marker closes the
            // pending view without manufacturing an answer.
            if db.exec("UPDATE gates SET answer='',resolved=? WHERE id=? AND answer IS NULL",
                params![at,p["gate"]])?==1 {
                db.exec("INSERT INTO gate_timeouts(gate,expired) VALUES(?,?)",params![p["gate"],at])?;
                db.exec("UPDATE items SET state='waiting',reason='承認期限が切れました',updated=?,revision=revision+1
                    WHERE id=(SELECT task FROM gates WHERE id=?) AND state='planned'",
                    params![at,p["gate"]])?;
            }
            let gate=db.one("SELECT *,CASE WHEN EXISTS(SELECT 1 FROM gate_timeouts t WHERE t.gate=g.id)
                THEN 'timeout' ELSE 'resolved' END AS status FROM gates g WHERE id=?",params![p["gate"]])?;
            return Ok(json!({"run":run,"gate":gate}));
        }
        "gate.resolve" => {
            ensure!(p["chat"].is_null() || p["chat"] == r["chat"], "別の計画の承認です");
            let body = p.field("answer", 6000)?;
            ensure!(
                p["run"].is_null() || p["run"] == run,
                "この計画の承認ではありません"
            );
            let changed = db.exec(
                "UPDATE gates SET answer=?,resolved=? WHERE id=? AND answer IS NULL",
                params![body, now(), p["gate"]],
            )?;
            if changed == 0 {
                let mut gate=db.one("SELECT *,body AS question,answer AS resolution,'resolved' AS status FROM gates WHERE id=?",[p.n("gate")])?;
                ensure!(
                    gate["answer"] == body,
                    "answer_conflict: この承認にはすでに別の回答があります"
                );
                gate["options"] = serde_json::from_str(gate.s("options"))?;
                return Ok(json!({"run":run,"gate":gate}));
            }
            if p.yes("hold") {
                db.exec("UPDATE runs SET state='paused' WHERE id=?", [run])?;
            }
        }
        "run.cancel" => {
            ensure!(
                !matches!(r.s("state"), "done" | "canceled"),
                "終了済みの計画です"
            );
            db.exec("UPDATE runs SET state='canceled',coordinator=CASE WHEN coordinator IS NOT NULL THEN 'failed' END WHERE id=?", [run])?;
            db.exec(
                "UPDATE gates SET answer='計画の中止' WHERE run=? AND answer IS NULL",
                [run],
            )?;
            let items = db.rows(
                "SELECT id FROM items WHERE run=? AND state NOT IN ('done','canceled')",
                [run],
            )?;
            for item in items {
                let id = item.n("id");
                let requests = db.rows("SELECT id FROM messages WHERE item=? AND delivery IN ('queued','running','held')", [id])?;
                for req in requests {
                    db.exec("UPDATE messages SET delivery='canceled',outcome='stopped',finished=?,error='計画の中止' WHERE id=?", params![now(), req["id"]])?;
                    db.exec(
                        "UPDATE approvals SET state='expired' WHERE message=? AND state='open'",
                        [req.n("id")],
                    )?;
                    db.exec("DELETE FROM streams WHERE message=?", [req.n("id")])?;
                }
                db.exec("UPDATE dispatches SET state='canceled',ended=? WHERE item=? AND state IN ('running','waiting')", params![now(), id])?;
                change(
                    db,
                    "item.set",
                    &json!({"item":id,"state":"canceled","reason":"計画の中止"}),
                    None,
                    fx,
                )?;
            }
        }
        "run.stop" | "run.resume" | "run.start" => {
            if let Some(n) = p["maxConcurrent"].as_i64() {
                ensure!((1..=64).contains(&n), "同時に進める仕事は1～64件です");
                db.exec("UPDATE runs SET concurrency=? WHERE id=?", params![n, run])?;
            }
            ensure!(!matches!(r.s("state"), "done" | "canceled"), "完了済みです");
            if op == "run.resume" && !r["coordinator"].is_null() {
                ensure!(!db.has("SELECT 1 FROM runs WHERE id!=? AND coordinator='running' AND state='active'",[run])?,"すでに計画が実行中です");
                db.exec("UPDATE runs SET coordinator='running' WHERE id=?", [run])?;
                if r["state"] != "active" || r["coordinator"] != "running" {
                    runs::record_start(
                        db,
                        &[run],
                        r.s("spec"),
                        r.s("chat"),
                        r["poll_ms"].as_i64().unwrap_or(2000),
                        true,
                    )?;
                }
            }
            db.exec(
                "UPDATE runs SET state=? WHERE id=?",
                params![if op == "run.stop" { "paused" } else { "active" }, run],
            )?;
        }
        _ => bail!("計画の操作が不正です"),
    }
    lifecycle::resume(db, run, fx)?;
    advance(db, run, fx)?;
    if op == "gate.resolve" {
        let mut gate=db.one("SELECT *,body AS question,answer AS resolution,'resolved' AS status FROM gates WHERE id=?",[p.n("gate")])?;
        gate["options"] = serde_json::from_str(gate.s("options"))?;
        return Ok(json!({"run":run,"gate":gate}));
    }
    Ok(json!({"run":run}))
}
fn create(db: &Store, p: &V, actor: Option<&V>, fx: &mut Effects) -> Result<V> {
    let personal = actor.is_none() && p.yes("personal");
    let c = if personal && p.s("chat").is_empty() {
        V::Null
    } else {
        db.chat(p.s("chat"))?
    };
    let title = p.field("title", 1000)?;
    ensure!(p["expectedRoot"].is_null() || title.encode_utf16().count()<=200,"仕事のタイトルは200文字以内です");
    ensure!(
        c["kind"] != "worker" && !c.yes("closed"),
        "親の会話を指定してください"
    );
    ensure!(
        p.s("goal").encode_utf16().count() <= 2000
            && p.s("description").encode_utf16().count() <= 20000,
        "仕事の内容を短くしてください"
    );
    let run = p["run"].as_i64();
    if let Some(r) = run {
        let plan = db.one(
            "SELECT * FROM runs WHERE id=? AND state NOT IN ('done','canceled')",
            [r],
        )?;
        ensure!(
            actor.is_none() || (plan["chat"] == c["id"] && !p.yes("workerTask") && p["_creator"].is_null()),
            "別の会話の計画です"
        );
    }
    ensure!(
        p["state"].is_null()
            || p["state"] == "planned"
            || (p["state"] == "working" && actor.is_some() && run.is_none()),
        "作成時の状態は予定、担当が着手する場合は進行中を指定してください"
    );
    let state = if actor.is_some() && run.is_none() && p["state"] != "planned" {
        "working"
    } else {
        "planned"
    };
    work_intro::before_item(db);
    db.exec("INSERT INTO items(bot,chat,title,goal,description,state,updated,run,personal) VALUES(?,?,?,?,?,?,?,?,?)", params![c["bot"], c["id"], title, p.s("goal"), p.s("description"), state, now(), run, personal])?;
    let id = db.last();
    if run.is_some() {
        let creator = if p.yes("workerTask") && p["_creator"].is_string() {
            db.chat(p.s("_creator"))?
        } else { c.clone() };
        runs::record_creator(db,id,&creator)?;
    }
    if let Some(parent) = p["parent"].as_i64() {
        ensure!(
            parent < id && run.is_some() && item(db, parent)?["run"] == p["run"],
            "同じ計画の親タスクを指定してください"
        );
    }
    db.exec(
        "UPDATE items SET parent_task=?,display_name=?,spec=? WHERE id=?",
        params![p["parent"], p.s("displayName"), p["spec"], id],
    )?;
    if let Some(deps) = p["deps"].as_array() {
        for dep in deps {
            let dep = dep.as_i64().context("先行の仕事番号が不正です")?;
            ensure!(
                dep < id && run.is_some() && item(db, dep)?["run"] == p["run"],
                "同じ計画内の先行の仕事を選んでください"
            );
            db.exec("INSERT INTO deps VALUES(?,?)", params![id, dep])?;
        }
    }
    event(db, id, actor.map_or("owner", |a| a.s("id")), "add", title)?;
    if let Some(actor) = actor {
        db.add(
            c.s("id"),
            "item",
            title,
            false,
            &json!({"item":id,"reply_to":actor["origin"]}),
        )?;
    }
    if let Some(run) = run
        && !p.yes("workerTask")
    {
        if !personal {
            runs::join_scheduler(db, run)?;
        }
        advance(db, run, fx)?;
    }
    Ok(json!({"item":id}))
}
// Injected assignments are stored as owner messages, but never grant
// automatic approval. Re-read the origin both before and after proposing.
fn permits_auto(db:&Store,chat:&V,origin:&V)->Result<bool>{
    db.has("SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat JOIN bots b ON c.bot=b.id
        WHERE m.id=? AND m.chat=? AND c.kind IN ('home','chat') AND b.delegate=1
        AND m.role IN ('owner','copy','automation') AND m.purpose IS NOT 'task'
        AND m.delivery IN ('running','sent') AND c.cwd IN (b.home,b.project)
        AND NOT EXISTS(SELECT 1 FROM workspaces WHERE chat=c.id)",params![origin,chat])
}

pub(super) fn worker(
    db: &Store,
    op: &str,
    p: &V,
    actor: Option<&V>,
    fx: &mut Effects,
    retry_effort: Option<String>,
) -> Result<V> {
    rooms::verify_origin(db,p)?;
    let req = if let Some(id) = p["request"].as_i64() {
        ensure!(actor.is_none(), "提案の承認は所有者だけができます");
        let r = db.one("SELECT * FROM requests WHERE id=? AND state='open'", [id])?;
        ensure!(
            p.get("item").is_none() || r["item"] == p["item"],
            "指定した仕事の提案ではありません"
        );
        r
    } else {
        V::Null
    };
    let args = if req.is_null() { p } else { &req };
    let id = args.n("item");
    let row = item(db, id)?;
    version(&row, p)?;
    if op == "worker.decline" && req.is_object() {
        ensure!(p["expectedParent"].is_null() || p["expectedParent"]==req["chat"],
            "委任の提案元が変更されました");
        db.exec(
            "UPDATE requests SET state='declined' WHERE id=?",
            [req.n("id")],
        )?;
        event(db, id, "owner", "decline", args.s("title"))?;
        let cid = req.s("chat");
        if db.has(
            "SELECT 1 FROM dispatches WHERE worker=? AND state='waiting'",
            [cid],
        )? {
            db.add(
                cid,
                "owner",
                "追加の Worker の起動は見送られました。現在の範囲で結果を報告してください。",
                true,
                &json!({"item":id,"purpose":"decision"}),
            )?;
            fx.wake.push(cid.to_owned());
        }
        return Ok(json!({}));
    }
    if req.is_object() && op=="worker.start" {
        let saved:V=serde_json::from_str(req.s("placement_args"))?;
        if saved["remoteWorker"].is_object() {
            return peer::launch::approve(db,p,&req,&row,&saved["remoteWorker"]);
        }
    }
    let parent = if let Some(c) = actor {
        db.chat(c.s("id"))?
    } else if req.is_object() {
        db.chat(req.s("chat"))?
    } else if p.yes("workerTask") {
        db.chat(p.s("chat"))?
    } else {
        db.chat(row.s("chat"))?
    };
    ensure!(p["expectedParent"].is_null() || p["expectedParent"] == parent["id"],
        "委任元の会話が変更されました");
    let nested = parent["kind"] == "worker";
    if !nested && row["run"].is_number() && (p.yes("directStart") || req.is_object()) {
        ensure!(db.has("SELECT 1 FROM runs WHERE id=? AND chat=?",params![row["run"],parent["id"]])?,
            "この計画の調整役から起動してください");
    }
    ensure!(
        op == "worker.start"
            && !db.has(
                "SELECT 1 FROM peer_questions WHERE item=? AND finished IS NULL",
                [id]
            )?
            && !row.yes("personal")
            && !closed(row.s("state"))
            && (if actor.is_none() && p.yes("workerTask") || nested {
                // A directly launched dispatch can be in a draft run even
                // when this particular task is already active. Recheck
                // ownership, gates and dependencies on proposal and approval.
                db.has(
                    "SELECT 1 FROM task_list t LEFT JOIN runs r ON r.id=t.run
                     WHERE t.id=? AND t.status IN ('ready','dispatched')
                     AND (r.id IS NULL OR r.state IN ('draft','active'))",
                    [id],
                )?
            } else {
                allowed(db, &row)?
            }),
        "担当と仕事の状態を確認してください"
    );
    if nested && (actor.is_some() || req.is_object()) {
        ensure!(
            parent["bot"] == row["bot"] && parent["item"] == id,
            "親の Worker の担当外です"
        );
        workers::child_depth(db, &parent)?;
    }
    db.ready(&parent)?;
    let bot = db.bot(row.s("bot"))?;
    let workspace = db
        .rows(
            "SELECT folder FROM workspaces WHERE chat=?",
            [parent.s("id")],
        )?
        .pop();
    let inherited: V = if req.is_object() {
        serde_json::from_str(req.s("placement_args"))?
    } else {
        json!({})
    };
    if req.is_object() {
        // Approval selects an existing proposal. Never merge in a second destination.
        for key in [
            "repo",
            "worktree",
            "name",
            "baseBranch",
            "reuse",
            "setup",
            "agent",
            "model",
            "effort",
        ] {
            ensure!(
                p[key].is_null(),
                "承認時に起動条件は変更できません。提案を作り直してください"
            );
        }
        projects::check_proposal(db, &bot, &parent, &inherited)?;
    }
    let placement = p["worktree"].as_str().or(inherited["worktree"].as_str());
    let local_default = placement.is_none()
        && bot.s("project").is_empty()
        && workspace.is_none()
        && p["repo"].is_null();
    let project = if placement == Some("current") || local_default {
        parent.s("cwd")
    } else {
        workspace.as_ref().map(|w| w.s("folder")).unwrap_or(
            if nested
                && !bot.s("project").is_empty()
                && Path::new(parent.s("cwd")).join(".git").exists()
            {
                parent.s("cwd")
            } else {
                bot.s("project")
            },
        )
    };
    let title = args.field("title", 400)?;
    let body = args.field("body", if p.yes("directStart") && (p["spec"].is_string() || row["spec"]==args["body"]) {
        worker_cli::SPEC_LIMIT
    } else {32_000})?;
    let agent = args["agent"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(parent.s("agent"));
    provider::validate(agent)?;
    ensure!(p["on"].is_null() && p["onClient"].is_null(),
        "remote_owner_actions_unsupported: 実行中のホストで操作してください");
    let fresh = p["retryOf"].is_null() && p["terminal"].is_null() && p["reuse"].is_null();
    let model = args["model"]
        .as_str()
        .unwrap_or(if fresh && agent == parent.s("agent") {
            parent.s("model")
        } else {
            ""
        });
    ensure!(
        models::valid_model(model),
        "モデル名を確認してください"
    );
    // Structured workers can retain a chat or retry default without a model.
    // A caller's explicit effort, however, must have a model to apply to.
    let requested = if req.is_object() { &inherited } else { p };
    ensure!(
        !model.is_empty() || requested["effort"].is_null() || requested["effort"] == "",
        "推論量を指定するにはモデルを選んでください"
    );
    // Keep the proposal's defaults stable across approval, separate from
    // explicit choices in the launch receipt. Empty means the CLI default.
    let default_effort = if req.is_object() {
        inherited.s("defaultEffort").to_owned()
    } else if let Some(effort) = retry_effort {
        effort
    } else if fresh && !nested && agent == parent.s("agent") && model == parent.s("model") {
        provider::settings(&parent, &bot, &V::Null).s("effort").to_owned()
    } else {
        String::new()
    };
    if let Some(c) = actor {
        ensure!(
            nested || c["id"] == row["chat"],
            "この会話の仕事ではありません"
        );
        // Nested proposals are confirmed by the owner just like any proposal
        // that originated outside the bot's own home or project.
        let mut requested = p.clone();
        if local_default {
            requested["worktree"] = json!("current");
        }
        let mut saved = projects::proposal(db, &bot, &parent, project, &requested)?;
        saved["defaultEffort"] = json!(default_effort);
        let auto = saved["outside"] != true
            && !nested
            && workspace.is_none()
            && bot.yes("delegate")
            && (c["cwd"] == bot["home"] || c["cwd"] == bot["project"])
            && matches!(c.s("author"), "owner" | "copy" | "automation")
            && permits_auto(db,&c["id"],&c["origin"])?;
        db.exec("INSERT INTO requests(item,chat,title,body,project,created,auto,origin,agent,model) VALUES(?,?,?,?,?,?,?,?,?,?)", params![id, c["id"], title, body, project, now(), auto, c["origin"], agent, model])?;
        let rid = db.last();
        db.exec(
            "UPDATE requests SET placement_args=? WHERE id=?",
            params![saved, rid],
        )?;
        event(db, id, c.s("id"), "request", title)?;
        db.add(
            c.s("id"),
            "item",
            &format!("Worker の提案　{title}"),
            false,
            &json!({"item":id}),
        )?;
        if auto {
            fx.launch.push(rid)
        }
        return Ok(json!({"request":rid,"auto":auto}));
    }
    if !req.is_null() {
        ensure!(
            req["project"] == project && (nested || req["chat"] == row["chat"]),
            "提案後に担当かプロジェクトが変わりました"
        );
        if p.yes("auto") {
            ensure!(req.yes("auto") && bot.yes("delegate")
                && permits_auto(db,&req["chat"],&req["origin"])?,
                "委任元が変わりました。所有者の承認が必要です");
        }
        db.exec(
            "UPDATE requests SET state='accepted' WHERE id=?",
            [req.n("id")],
        )?;
    }
    let mut options = p.clone();
    if req.is_object() {
        for (k, v) in inherited
            .as_object()
            .context("Worker の提案を確認してください")?
        {
            options[k] = v.clone();
        }
    }
    let mut input = json!({"item":id,"agent":agent,"model":model,"title":title,"body":body,"origin":req["origin"],"project":project});
    if parent["room"].is_string() && input["origin"].is_null() && p.yes("workerTask")
        && let Some(turn)=db.rows("SELECT id FROM messages WHERE chat=? AND delivery='running' AND operation IS NOT NULL ORDER BY id LIMIT 1",
            [parent.s("id")])?.pop() {
        input["origin"]=turn["id"].clone();
    }
    if local_default
        || input["project"] == "" && options["worktree"].is_null() && options["repo"].is_null()
    {
        options["worktree"] = json!("current");
    }
    input["defaultEffort"] = json!(default_effort);
    input["options"] = options;
    workers::launch(db, &parent, &bot, &input, fx)
}
fn ask(db: &Store, p: &V, pending: &[V], origin: &str, by: &str) -> Result<()> {
    let id = p.n("item");
    ensure!(
        pending.iter().all(|q| q["origin"] == origin),
        "別の会話の質問に先に回答してください"
    );
    if !pending.is_empty() {
        db.exec(
            "UPDATE questions SET canceled=1 WHERE item=? AND answer IS NULL",
            [id],
        )?;
        event(db, id, by, "note", "未回答の質問を置き換えました")?;
    }
    let qs = p["questions"].as_array().context("質問がありません")?;
    ensure!((1..=5).contains(&qs.len()), "質問は1～5件です");
    for q in qs {
        let prompt = q.field("prompt", 2000)?;
        let mut options = vec![];
        if let Some(v) = q.get("options") {
            for s in v.as_array().context("選択肢は配列で指定してください")? {
                options.push(text(s.as_str().unwrap_or(""), 600)?);
            }
        }
        let mut unique = HashSet::new();
        ensure!(
            options.len() <= 8
                && options.iter().all(|v| unique.insert(v))
                && (q["recommended"].is_null()
                    || (1..=options.len() as i64).contains(&q.n("recommended"))),
            "選択肢と推奨番号を確認してください"
        );
        db.exec(
            "INSERT INTO questions(item,origin,prompt,options,recommended) VALUES(?,?,?,?,?)",
            params![id, origin, prompt, options, q["recommended"]],
        )?;
        event(db, id, by, "ask", prompt)?;
    }
    Ok(())
}
fn answer(db: &Store, row: &V, p: &V, qs: &[V], fx: &mut Effects) -> Result<()> {
    let id = row.n("id");
    let first = qs.first().context("質問は回答済みです")?;
    let answers = p["answers"].as_object().context("回答がありません")?;
    ensure!(
        answers.len() == qs.len(),
        "質問が更新されたか未回答の項目があります"
    );
    let mut body = format!("仕事 #{id}「{}」への回答", row.s("title"));
    let origin = first.s("origin");
    db.ready(&db.chat(origin)?)?;
    for q in qs {
        let key = q.n("id");
        let a = p["answers"].field(&key.to_string(), 6000)?;
        ensure!(q["origin"] == origin, "質問の会話が一致しません");
        db.exec(
            "UPDATE questions SET answer=?,answered=? WHERE id=?",
            params![a, now(), key],
        )?;
        body.push_str(&format!("\n\n質問 {key}　{}\n回答　{a}", q.s("prompt")));
        event(db, id, "owner", "answer", a)?;
    }
    db.add(
        origin,
        "owner",
        &body,
        true,
        &json!({"item":id,"question":first["id"]}),
    )?;
    fx.wake.push(origin.into());
    Ok(())
}
fn guard(db: &Store, id: i64, done: bool) -> Result<()> {
    ensure!(
        !db.has(
            "SELECT 1 FROM peer_questions WHERE item=? AND finished IS NULL",
            [id]
        )?,
        "別のサーバーで作業中の Worker があります"
    );
    ensure!(!db.has("SELECT 1 FROM chats c JOIN messages m ON c.id=m.chat WHERE c.kind='worker' AND c.item=? AND m.delivery IN ('running','queued','held')", [id])?, "作業中の Worker があります");
    if done {
        ensure!(!db.has("SELECT 1 FROM messages WHERE item=? AND role='peer' AND outcome='' AND delivery IN ('queued','running')", [id])?, "担当への依頼が残っています");
        ensure!(
            !db.has("SELECT 1 FROM links WHERE item=? AND state='open'", [id])?,
            "未完了のプルリクエストがあります"
        );
        ensure!(
            !db.has("SELECT 1 FROM requests WHERE item=? AND state='open'", [id])?,
            "未処理の Worker 提案があります"
        );
    }
    Ok(())
}
pub fn change(db: &Store, op: &str, p: &V, actor: Option<&V>, fx: &mut Effects) -> Result<V> {
    // A retained Worker chat still has an item number after settlement.
    // Check the author and assignment in this write, not at turn admission.
    if let Some(c) = actor.filter(|c| c["kind"]=="worker") {
        ensure!(c["item"] == p["item"] && db.has(
            "SELECT 1 FROM chats c JOIN messages m ON m.chat=c.id
                JOIN dispatches d ON d.worker=c.id AND d.item=c.item AND d.parent=c.parent
              WHERE c.id=?1 AND c.kind='worker' AND c.closed=0 AND c.bot=?2 AND c.token IS ?3
                AND c.item=?4 AND m.id=?5 AND m.delivery='running'
                AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id)
                AND d.ended IS NULL AND d.state IN ('running','waiting')
                AND json_extract(d.start_facts,'$.closing') IS NULL
                AND m.id>=coalesce((SELECT message FROM worker_inputs WHERE dispatch=d.id),0)",
            params![c["id"],c["bot"],c["token"],c["item"],c["origin"]])?,
            "この仕事の委任は終了したか担当が変わりました");
    }
    if op.starts_with("run.") || op.starts_with("gate.") {
        return planning(db, op, p, actor, fx);
    }
    if op.starts_with("worker.") {
        return worker(db, op, p, actor, fx, None);
    }
    if op == "item.add" {
        return create(db, p, actor, fx);
    }
    let id = p.n("item");
    let row = item(db, id)?;
    ensure!(p["uid"].is_null() || p["uid"] == items::identifier(db,id)?, "item_changed: 仕事が変わりました");
    if op == "item.answer" && actor.is_none() {
        if let Some(key)=p["requestId"].as_str()
            && let Some(done)=db.rows("SELECT id FROM events WHERE item=? AND actor='owner' AND request_key=?",params![id,key])?.pop() {
            return Ok(json!({"item":id, "eventId":format!("e{}",done.n("id"))}));
        }
        if let Some(event)=p.get("questionId") {
            ensure!(!closed(row.s("state")), "item_closed: 仕事は終了しています");
            ensure!(event.is_i64() && db.has("SELECT 1 FROM questions WHERE item=? AND event_id=? AND canceled=0 AND answer IS NULL",
                params![id,event])?, "item_changed: 質問が変わりました。新しい質問を確認してください");
        }
    }
    version(&row, p)?;
    let cid = row.s("chat");
    let by = actor.map_or("owner", |c| c.s("id"));
    if let Some(c) = actor {
        ensure!(
            c["bot"] == row["bot"] && (by == cid || c.n("item") == id),
            "この会話の仕事ではありません"
        );
        ensure!(
            matches!(
                op,
                "item.set" | "item.ask" | "item.comment" | "item.link" | "item.assign"
            ),
            "担当からはこの操作を行えません"
        );
        if c["kind"] == "worker" {
            ensure!(
                op != "item.assign" && !(op == "item.set" && closed(p.s("state"))),
                "完了と担当の変更は親が判断します"
            )
        }
    }
    let mut state = row.s("state");
    let mut reason = row.s("reason");
    let mut snooze = row.n("snoozed");
    ensure!(
        !row.yes("personal")
            || actor.is_none()
                && !matches!(op, "item.send" | "item.ask")
                && !(op == "item.comment" && p.yes("send")),
        "自分が担当しています。ボットに割り当ててください"
    );
    ensure!(
        !closed(state) || actor.is_none() && matches!(op, "item.set" | "item.seen" | "task.status"),
        "クローズ済みの仕事です"
    );
    let qs = db.rows(
        "SELECT * FROM questions WHERE item=? AND answer IS NULL AND canceled=0 ORDER BY id",
        [id],
    )?;
    ensure!(if p.yes("structuredEvent") { p.s("reason").encode_utf16().count()<=8000 }
        else {p.s("reason").len()<=4000}, "理由が長すぎます");
    match op {
        "item.seen" => {
            let mut seen=p.clone();
            seen["operation"]=json!("bots.items.owner.mark");
            return marks(db,&seen,fx);
        }
        "item.send" => {
            dispatch(db, &row, fx)?;
            return Ok(json!({"item":id}));
        }
        "item.ask" => {
            ensure!(row["state"]!="planned" || allowed(db,&row)?, "先行の仕事・承認を確認してください");
            ask(db, p, &qs, actor.map_or(cid, |_| by), by)?;
            state = "needs_you";
            reason = p.s("reason");
            snooze = 0;
        }
        "item.answer" => {
            if qs.first().is_some_and(|q| q["event_id"].is_i64()) {
                let after=db.one("SELECT coalesce(max(id),0) AS id FROM events",[])?.n("id");
                let answer=items::answers::form(db, &row, p, &qs, fx)?;
                items::record_action(db,after)?;
                return Ok(answer);
            }
            answer(db, &row, p, &qs, fx)?;
            state = "working";
            reason = "";
            snooze = 0;
        }
        "item.set" | "task.status" => {
            state = p.s("state");
            reason = p.s("reason");
            if !p.yes("structuredEvent") || closed(state) || state == "needs_you" {
                if !p.yes("structuredEvent") {
                    end_snooze(db, id, by)?;
                }
                snooze = 0;
            }
            ensure!(
                matches!(
                    state,
                    "planned" | "working" | "waiting" | "needs_you" | "done" | "canceled"
                ),
                "状態が不正です"
            );
            ensure!(
                qs.is_empty() || matches!(state, "needs_you" | "canceled"),
                "先に質問に回答してください"
            );
            // task.status carries an excerpt of the plan result, not
            // the input from an item's waiting dialog.
            if op=="item.set" && state == "waiting" {
                reason=reason.trim();
                ensure!(!reason.is_empty() && !reason.contains(['\n','\r']) && reason.encode_utf16().count()<=200,
                    "待つ理由は1行200文字以内です");
            }
            if op == "item.set" && row["run"].is_i64() && !matches!(state,"canceled"|"planned") &&
                (row["state"]=="planned" || closed(row.s("state")))
            {
                ensure!(allowed(db, &row)?, "先行の仕事・承認を確認してください")
            }
            if closed(state) {
                ensure!(!db.has("SELECT 1 FROM peer_questions WHERE item=? AND finished IS NULL",[id])?,
                    "別のサーバーで作業中の Worker があります");
                if actor.is_some() && state == "done" {
                    ensure!(
                        !db.has(
                            "SELECT 1 FROM schedules WHERE item=? AND enabled=1 AND days='once'",
                            [id]
                        )?,
                        "実行待ちの予定があります"
                    );
                }
                if !(actor.is_none() && p.yes("force") && p.yes("structuredEvent") && !reason.trim().is_empty()) {
                    guard(db,id,state=="done" && !(actor.is_none() && p.yes("force") && !reason.is_empty()))?;
                }
                if state == "canceled" {
                    db.exec(
                        "UPDATE questions SET canceled=1 WHERE item=? AND answer IS NULL",
                        [id],
                    )?;
                }
            }
            let eid = event(db, id, by, "state", state)?;
            if closed(state) && !closed(row.s("state")) {
                if !row.yes("personal") {
                    db.exec("INSERT INTO journal(event,bot,title,item,state,created) VALUES(?,?,?,?,?,?)", params![eid, row["bot"], row["title"], id, state, now()])?;
                }
                db.exec(
                    "UPDATE requests SET state='canceled' WHERE item=? AND state='open'",
                    [id],
                )?;
                db.exec("UPDATE schedules SET enabled=0 WHERE item=?", [id])?;
                db.exec("UPDATE dispatches SET state=?,ended=?,summary=? WHERE item=? AND state='running' AND worker IS NULL", params![state, now(), reason, id])?;
            }
            if !reason.is_empty() && !p.yes("structuredEvent") {
                event(db, id, by, "note", reason)?;
            }
        }
        "item.edit" => {
            let title = p.field("title", 1000)?;
            ensure!(
                (p["uid"].is_null() || title.encode_utf16().count()<=200)
                    && p.s("goal").encode_utf16().count() <= 2000 && p.s("description").encode_utf16().count() <= 20000,
                "内容が長すぎます"
            );
            db.exec(
                "UPDATE items SET title=?,goal=?,description=? WHERE id=?",
                params![title, p.s("goal"), p.s("description"), id],
            )?;
            event(db, id, by, "edit", title)?;
        }
        "item.link" => {
            let name = p.field("name", 300)?;
            let target = p.field("target", 2048)?;
            let https = target
                .get(..8).filter(|scheme|scheme.eq_ignore_ascii_case("https://")).map(|_|&target[8..])
                .and_then(|s| s.split(['/', '?', '#']).next())
                .is_some_and(|host| {
                    !host.is_empty()
                        && !host.contains(['@', '\\'])
                        && !target.contains(char::is_whitespace)
                });
            ensure!(
                https || Path::new(target).is_absolute(),
                "HTTPS の URL または ファイルの絶対パスを指定してください"
            );
            let (kind, reference) = items::parse_link(target)?;
            // Plans also support manually tracked reviews on private hosts.
            // Keep the actual URL. Only GitHub PR references are refreshed.
            let manual=kind=="url" && row["run"].is_i64() && regex::Regex::new(
                r"(?i)^https://[^/?#]+/[^/?#]+/[^/?#]+/pull/[1-9][0-9]*(?:[/?#].*)?$"
            )?.is_match(target);
            ensure!(!db.has("SELECT 1 FROM links WHERE item=? AND kind=? AND target=?",
                params![id,kind,reference])?, "すでに登録されている資料です");
            ensure!(db.one("SELECT count(*) AS n FROM links WHERE item=?", [id])?.n("n") < 1000,
                "資料は1000件までです");
            db.exec(
                "INSERT INTO links(item,name,target,kind,state) VALUES(?,?,?,?,?)",
                params![id, name, reference, kind, if kind == "pr" || manual { "open" } else { "" }],
            )?;
            event(db, id, by, "link", name)?;
        }
        "item.linkState" => {
            ensure!(
                matches!(p.s("state"), "open" | "closed" | "merged"),
                "リンクの状態が不正です"
            );
            ensure!(
                db.exec(
                    "UPDATE links SET state=? WHERE item=? AND id=? AND state<>''",
                    params![p["state"], id, p["link"]]
                )? > 0,
                "対象がありません"
            );
            event(db, id, by, "link", p.s("state"))?;
        }
        "item.comment" => {
            let body = p.field("body", 16000)?;
            event(db, id, by, "comment", body)?;
            if actor.is_none() && p.yes("send") {
                db.ready(&db.chat(cid)?)?;
                db.add(
                    cid,
                    "owner",
                    &format!("仕事 #{id} へのコメント\n{body}"),
                    true,
                    &json!({"item":id}),
                )?;
                fx.wake.push(cid.into());
            }
        }
        "item.snooze" => {
            let eid = record_snooze(db, id, by, snooze_until(p)?, false)?;
            return Ok(json!({"item":id,"eventId":eid.map(|e|format!("e{e}"))}));
        }
        "item.assign" => {
            if actor.is_some() && !p.s("bot").is_empty() {
                ensure!(
                    rooms::destinations(db, &db.chat(cid)?)?
                        .iter()
                        .any(|v| v["bot"] == p["bot"]),
                    "宛先の担当を選んでください"
                );
            }
            if actor.is_some() {
                // In turn operations chat is the authenticated source, never
                // the destination. Resolve the selected bot's current home.
                let args=json!({"bot":p["bot"],"note":p["note"]});
                return items::assign::reassign(db,&row,&args,by,fx);
            }
            return items::assign::reassign(db, &row, p, by, fx);
        }
        _ => bail!("仕事の操作を確認してください"),
    }
    db.exec("UPDATE items SET state=?,reason=?,snoozed=?,updated=?,revision=revision+1,checked=0 WHERE id=?", params![state, reason, snooze, now(), id])?;
    if let Some(r) = row["run"].as_i64() {
        if !closed(state) && closed(row.s("state")) {
            db.exec(
                "UPDATE runs SET state='paused' WHERE id=? AND state='done'",
                [r],
            )?;
        }
        advance(db, r, fx)?;
    }
    Ok(json!({"item":id}))
}
pub fn report(
    db: &Store,
    c: &V,
    m: &V,
    result: &str,
    failed: bool,
    fx: &mut Effects,
) -> Result<()> {
    let id = c.n("item");
    let cid = c.s("id");
    if dock::closing::pending(db,cid)? || workers::settled_direct(db,c)? {return Ok(());}
    let current = db.one(
        "SELECT parent,id,item,ready,state,explicit_message,(SELECT run FROM items WHERE id=dispatches.item) AS run
         FROM dispatches WHERE worker=? AND item=? ORDER BY id DESC LIMIT 1",
        params![cid, id],
    )?;
    let receiver = mail::delivery::receiver(db, &current)?;
    let parent = receiver.as_str();
    // The provider can emit a trailing text response after a structured
    // completion. It must not overwrite the accepted result of that dispatch.
    if db.has(
        "SELECT 1 FROM dispatches WHERE worker=? AND explicit_message>=?",
        params![cid, m["id"]],
    )? {
        return Ok(());
    }
    let issue = if failed
        && current["ready"].is_null()
        && m["purpose"] == "worker"
        && current["state"] == "running"
    {
        db.rows(
            "SELECT dispatch_failure FROM timings WHERE message=?",
            [m.n("id")],
        )?
        .pop()
        .and_then(|v| v["dispatch_failure"].as_str().map(str::to_owned))
    } else {
        None
    };
    let unknown = issue.as_deref() == Some("unconfirmed");
    let summary = if unknown {
        format!("{}\n{}", workers::UNCONFIRMED, cut(result, 8600))
    } else {
        cut(result, 9000)
    };
    let pending = !failed && db.has(
        "SELECT 1 FROM questions WHERE origin=?1 AND answer IS NULL AND canceled=0
         UNION ALL SELECT 1 FROM requests WHERE chat=?1 AND state='open'
         UNION ALL SELECT 1 FROM gates g JOIN dispatches d ON g.requester=d.id WHERE d.worker=?1 AND g.responded IS NULL AND NOT EXISTS(SELECT 1 FROM gate_timeouts x WHERE x.gate=g.id)
         UNION ALL SELECT 1 FROM messages q WHERE q.source=?1 AND q.role='peer' AND q.purpose='question' AND q.outcome=''
           AND q.id>?2 AND q.delivery IN ('queued','running','sent','saved')
         UNION ALL SELECT 1 FROM messages WHERE chat=?1 AND role IN ('answer','failure') AND id>?2 AND delivery IN ('queued','held')",
        params![cid,m["id"]],
    )?;
    // Only an explicit completion can settle a successful dispatch.
    // A quiet end grants an opportunity to continue on the same worker.
    if !failed && !pending && m["role"] != "outgoing" {
        return workers::rest::watch(db, &current, m);
    }
    db.exec(
        "DELETE FROM worker_rest WHERE dispatch=?",
        [current.n("id")],
    )?;
    let quota = failed
        && !unknown
        && (limit::is_limit(result) || db.chat(cid)?["retry_message"] == m["id"]);
    let state = if unknown {
        "waiting"
    } else if quota {
        "quota"
    } else if failed {
        "failed"
    } else if pending {
        "waiting"
    } else {
        "reported"
    };
    db.exec(
        "UPDATE dispatches SET state=?,start_issue=?,ended=?,summary=?,settled=settled+1,acknowledged=0,release_at=CASE WHEN kept=0 THEN ? END WHERE id=?",
        params![state, issue, if pending || unknown { None } else { Some(now()) }, summary, if pending || issue.is_some() || !workers::auto_release(db)? { None } else { Some(now() + dock::GRACE_MS) }, current["id"]],
    )?;
    if unknown {
        workers::mark_unconfirmed(db,current.n("id"))?;
    }
    if failed && !unknown && !quota && current["ready"].is_null() && m["purpose"]=="worker" {
        // Do not overwrite a human decision or a sibling's assignment.
        db.exec("UPDATE items SET state=CASE WHEN run IS NOT NULL AND EXISTS(
                SELECT 1 FROM dispatches d WHERE d.id=?4 AND d.item=items.id
                AND (EXISTS(SELECT 1 FROM runs r WHERE r.id=items.run AND r.chat=d.parent)
                    OR EXISTS(SELECT 1 FROM task_origins o WHERE o.item=d.item AND o.pane=d.parent
                        AND json_extract(d.start_facts,'$.creatorDispatchId') IS NOT NULL))
                AND json_extract(d.start_facts,'$.directStart')=1) THEN 'canceled' ELSE 'waiting' END,
            reason=?1,revision=revision+1,updated=?2 WHERE id=?3 AND state='working' AND NOT EXISTS(SELECT 1 FROM dispatches d
                WHERE d.item=items.id AND d.ended IS NULL AND d.state IN ('running','waiting'))
            AND NOT EXISTS(SELECT 1 FROM questions WHERE item=?3 AND answer IS NULL AND canceled=0)",
            params![workers::START_FAILED,now(),id,current["id"]])?;
    }
    if !pending && !quota && !unknown {
        mail::delivery::hand_back(
            db,
            cid,
            m["purpose"] == "worker_done" && m["role"] == "outgoing",
            fx,
        )?;
    }
    items::usage_waits(db, Some(current.n("id")))?;
    event(
        db,
        id,
        cid,
        if failed { "failure" } else { "report" },
        &summary,
    )?;
    if pending
        || m["role"] == "outgoing"
        || m["role"] == "peer"
        || silence::silent(result)
        || closed(item(db, id)?.s("state"))
    {
        return Ok(());
    }
    if db.has(
        "SELECT 1 FROM messages WHERE reply_to=? AND chat=? AND role IN ('peer','notice')",
        params![m["id"], parent],
    )? {
        return Ok(());
    }
    let body = format!(
        "Worker「{}」{}\n{}",
        c.s("title"),
        if failed {
            "でエラー"
        } else {
            "からの報告"
        },
        summary
    );
    let notice = db.add(
        parent,
        if failed { "failure" } else { "report" },
        &body,
        true,
        &json!({"source":cid,"root":m["root"],"reply_to":m["id"],"item":id}),
    )?;
    if let Some(mailbox) = mail::delivery::report_mailbox(db, &current, false)? {
        db.exec("UPDATE messages SET mail_run=?1,mailbox=?2,mail_dispatch=?3,
            mail_sender_dispatch=?3,mail_type='worker_done' WHERE id=?4",
            params![current["run"],mailbox,current["id"],notice])?;
    }
    group::inbox::report(db, parent, current.n("id"), notice)?;
    fx.wake.push(parent.into());
    Ok(())
}
