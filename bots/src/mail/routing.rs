//! Resolve recipients against the writer's view of the local assignments.
use super::*;

pub(super) fn name(address: &str) -> Option<&str> {
    address
        .split_once(':')
        .filter(|(prefix, _)| prefix.eq_ignore_ascii_case("bot"))
        .map(|(_, v)| v)
}
pub(super) fn bot(db: &Store, name: &str, hints: bool) -> Result<V> {
    let select = "SELECT c.id,c.bot,b.name FROM chats c JOIN bots b ON b.id=c.bot
                 WHERE c.kind='home' AND c.closed=0 AND b.archived=0";
    let rows = db.rows(select, [])?;
    let lower = name.to_lowercase();
    if let Some(row) = rows.iter().find(|row| row["bot"] == name) {
        return Ok(row["id"].clone());
    }
    let mut matches = rows
        .iter()
        .filter(|row| row.s("name").to_lowercase() == lower);
    if let Some(first) = matches.next() {
        ensure!(
            matches.next().is_none(),
            "bot_not_found: 同名の Bot が複数あります。ID を指定してください"
        );
        return Ok(first["id"].clone());
    }
    if hints {
        let known = servers::roster::known(db).unwrap_or_default();
        let servers = known
            .iter()
            .filter(|b| b["id"] == name || b.s("name").to_lowercase() == lower)
            .map(|b| format!("--on {} --to bot:{}", b["server"].s("on"), b.s("name")))
            .collect::<Vec<_>>();
        if !servers.is_empty() {
            bail!(
                "bot_not_found: 前回取得した別の実行先の候補です。{}",
                servers.join("、")
            );
        }
    }
    let names = rows
        .iter()
        .take(12)
        .map(|r| r.s("name"))
        .collect::<Vec<_>>();
    bail!(
        "bot_not_found: この実行先の Bot を確認してください。{}",
        names.join("、")
    )
}

pub(super) fn check_target(
    db: &Store,
    from: &V,
    to: &V,
    is_request: bool,
    kind: &str,
) -> Result<()> {
    if to["room"].is_string() {
        ensure!(
            rooms::active_group_room(db, to.s("room"))?
                && (from["room"] == to["room"]
                    || from["room"].is_null()
                        && matches!(from.s("kind"), "home" | "chat")
                        && to["bot"] == from["bot"]
                        && !context::github_chat(db, from.s("id"))?),
            "bot_chat_not_found: この会話からグループの席は指定できません"
        );
    }
    if !is_request {
        return Ok(());
    }
    ensure!(
        matches!(kind, "status" | "question" | "handoff"),
        "invalid_argument: Bot には question、handoff、status を使ってください"
    );
    if from["kind"] == "worker" {
        ensure!(kind != "handoff", "Worker は Bot に引き継げません");
        let group=db.has("WITH RECURSIVE chain(id,parent,room,kind) AS (
            SELECT id,parent,room,kind FROM chats WHERE id=? UNION SELECT c.id,c.parent,c.room,c.kind
            FROM chats c JOIN chain d ON c.id=d.parent WHERE d.kind='worker')
            SELECT 1 FROM chain WHERE room IS NOT NULL",[from.s("id")])?;
        ensure!(!group, "グループの Worker から Bot に依頼できません");
    }
    Ok(())
}

pub(super) fn progress(
    db: &Store,
    worker: &V,
    receiver: &V,
    address: &str,
    p: &V,
) -> Result<Option<V>> {
    if worker["state"] != "running"
        || !worker["ended"].is_null()
        || !p["threadId"].is_null()
        || !p["item"].is_null()
        || address.starts_with('@')
        || name(address).is_some()
        || !p["targets"].is_null()
    {
        return Ok(None);
    }
    let to = resolve(db, address)?;
    if to != *receiver
        && to != worker["parent"]
        && !db.has(
            "SELECT 1 FROM runs WHERE id=? AND chat=?",
            params![worker["run"], to],
        )?
    {
        return Ok(None);
    }
    if let Some(dispatch) = address.strip_prefix("dispatch:") {
        if !db.has("SELECT 1 FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=? AND i.run IS ? AND d.worker=?",
            params![dispatch,worker["run"],worker["parent"]])? || (p.yes("interrupt")&&db.has("SELECT 1 FROM dispatches WHERE id=? AND ended IS NULL",[dispatch])?) {
            return Ok(None);
        }
    }
    let clean = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let subject = clean(p.s("subject"));
    let body = clean(p.s("body"));
    let mut note = if body.is_empty() || subject == body {
        subject
    } else if subject.is_empty() {
        body
    } else {
        format!("{subject}: {body}")
    };
    ensure!(!note.is_empty(), "進捗を記入してください");
    if note.encode_utf16().count() > 500 {
        note = format!("{}…", units(&note, 499));
    }
    let at = now();
    ensure!(db.exec("UPDATE dispatches SET progress_note=?,progress_updated=? WHERE id=? AND state='running' AND ended IS NULL",
        params![note,at,worker["id"]])?==1,"dispatch_inactive");
    Ok(Some(
        json!({"recorded":{"taskId":worker.n("item").to_string(),"dispatchId":worker.n("id").to_string(),
        "progressNote":note,"progressUpdatedAt":response::iso(at)?},"messages":[],"recipients":0,
        "next":"進捗を保存しました。担当に回答を求めるときは question を使ってください。"}),
    ))
}

pub(super) fn units(s: &str, n: usize) -> String {
    let mut len = 0;
    s.chars()
        .take_while(|c| {
            len += c.len_utf16();
            len <= n
        })
        .collect()
}

// BEGIN IMMEDIATE serializes the dispatch claim and the first message. A second
// sender sees the successor row instead of starting a second copy of the task.
pub(super) fn dispatch(
    db: &Store,
    from: &V,
    p: &V,
    id: i64,
    run: &mut V,
    kind: &str,
    fx: &mut Effects,
) -> Result<(i64, Option<V>)> {
    route(db,from,p,id,run,kind,None,fx)
}

// A Run transfer may change the leader without rewriting an ended worker's
// parent. Only an independently verified question can supply this authority.
pub(super) fn answer_dispatch(
    db:&Store, from:&V, p:&V, proof:&later::recovery::Plan, fx:&mut Effects,
)->Result<(i64,i64)> {
    let mut run=json!(proof.run);
    let (next,launched)=route(db,from,p,proof.latest,&mut run,"dispatch",Some(proof),fx)?;
    let opener=launched.context("dispatch_inactive")?.s("messageId").parse::<i64>()?;
    Ok((next,opener))
}

fn route(
    db:&Store,from:&V,p:&V,id:i64,run:&mut V,kind:&str,proof:Option<&later::recovery::Plan>,fx:&mut Effects,
)->Result<(i64,Option<V>)> {
    let mut d = if p["delivery"] == "immediate" {
        exact(db, id)?
    } else {
        latest(db, id)?
    };
    let did = d.n("id");
    ensure!(run.is_null() || *run == d["run"], "dispatch_run_mismatch");
    *run = d["run"].clone();
    let worker = d.s("worker");
    if let Some(plan)=proof {
        ensure!(plan.latest==did && plan.worker==worker && d["run"]==plan.run
            && (if plan.older_sender {from["id"]==d["parent"] && from["kind"]=="worker"}
                else {from["id"]==plan.leader && from["kind"]!="worker"})
            && db.has("SELECT 1 FROM runs r JOIN run_bindings b ON b.run=r.id AND b.pane=r.chat AND b.generation=r.generation
                WHERE r.id=? AND r.chat=? AND r.generation=? AND r.state IN ('draft','active')",
                params![plan.run,plan.leader,plan.generation])?,"consumer_fenced");
    }
    ensure!(!worker.is_empty() && (p["_mailActor"].is_null() || d["parent"]==from["id"] ||
        db.has("SELECT 1 FROM runs WHERE id=? AND chat=?",params![run,from["id"]])?
        || db.has("SELECT 1 FROM dispatches mine JOIN items i ON mine.item=i.id WHERE mine.worker=? AND i.run=? AND mine.ended IS NULL",params![from["id"],run])?),
        "dispatch_run_mismatch: この Worker の担当者を確認してください");
    ensure!(
        !dock::closing::pending(db, worker)? && d["start_issue"] != "unconfirmed",
        "recipient_unreachable"
    );
    let active = d["ended"].is_null() && matches!(d.s("state"), "running" | "waiting");
    let item = &p["item"];
    if !item.is_null() {
        ensure!(
            p["files"].is_null() && p["images"].is_null() && p["attachments"].is_null(),
            "Worker の続きにファイルは添付できません"
        );
        ensure!(db.has("SELECT 1 FROM items WHERE id=? AND bot=? AND state NOT IN ('done','canceled')",params![item,from["bot"]])? &&
            (!active || d["origin_item"]==*item) && !db.has("WITH RECURSIVE chain(id) AS (
                SELECT ?1 UNION SELECT coalesce(x.follow_up_of,x.retry_of) FROM dispatches x JOIN chain c ON x.id=c.id
                WHERE coalesce(x.follow_up_of,x.retry_of) IS NOT NULL)
                SELECT 1 FROM dispatches WHERE id IN chain AND origin_item IS NOT NULL AND origin_item<>?2",params![did,item])?,
            "別の仕事を担当しています");
    }
    if active {
        return Ok((did, None));
    }
    ensure!(
        p["delivery"] != "immediate",
        "recipient_unreachable: 終了した Worker です"
    );
    ensure!(
        matches!(kind, "status" | "dispatch" | "handoff")
            && !p.yes("asking")
            && d["ended"].is_number()
            && (d["parent"] == from["id"] || proof.is_some())
            && !workers::circuit_broken(&d)
            && !db.has("SELECT 1 FROM peer_receipts WHERE dispatch=?", [did])?,
        "dispatch_inactive: この委任は終了しました"
    );
    let chat = db.chat(worker)?;
    ensure!(chat["bot"]==from["bot"] && chat["kind"]=="worker" && chat["item"]==d["item"]
        && chat["parent"]==d["parent"] && Path::new(chat.s("cwd")).is_dir()
        && !db.has("SELECT 1 FROM dispatches WHERE worker=?1 AND id>?2
             UNION ALL SELECT 1 FROM messages WHERE chat=?1 AND delivery IN ('queued','running','held')
             UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'",params![worker,did])?,
        "recipient_busy: 委任先の状態を確認してください");
    let bot = db.bot(from.s("bot"))?;
    let facts: V = serde_json::from_str(d.s("start_facts")).unwrap_or_default();
    ensure!(
        facts["permission"].is_string()
            && provider::permission_rank(provider::settings(&chat, &bot, &V::Null).s("permission"))
                <= provider::permission_rank(facts.s("permission")),
        "以前の委任の権限を確認してください"
    );
    ensure!(
        chat["cwd"] == d["worktree"]
            && (facts["boundProject"].is_null()
                || projects::worker_project(db, &bot, &chat)?.as_deref()
                    == facts["boundProject"].as_str()),
        "委任した作業先が変わりました"
    );
    if from["kind"]=="worker" {
        let start=json!({"run":run,"worktree":"current"});
        let creator=workers::helpers::creator(db,from,&start)?;
        workers::helpers::follow(db,&creator,&d)?;
        if p["_mailActor"].is_string() || proof.is_some_and(|p|p.older_sender) {
            workers::helpers::automatic(db,from,&start)?;
            ensure!(item.is_null(),"補助 Worker の作業は現在の計画で続けてください");
        }
    } else if p["_mailActor"].is_string() {
        worker_cli::automatic_message(db, from)?;
    }
    if chat.yes("closed") {
        ensure!(
            chat["token"].is_null() && chat["address"].is_null(),
            "以前の端末を確認してください"
        );
        db.exec(
            "UPDATE chats SET closed=0,tab_hidden=0 WHERE id=?",
            [worker],
        )?;
    }
    let mut args = json!({"from":from["id"],"run":run,"spec":p["body"].as_str().filter(|s|!s.trim().is_empty()).unwrap_or(p.s("subject")),
        "taskTitle":cut(p.s("subject"),60),"worktree":"current","agent":chat["agent"]});
    if !item.is_null() {
        args["origin"] = json!(format!("bot-item:{item}"));
    }
    let mut args = arguments::owner(db, "orchestration.workerStart", args)?;
    args["reuse"] = json!(worker);
    let mut result = workers::start(db, &args, fx)?;
    let next = result.n("dispatchId");
    ensure!(db.exec("UPDATE dispatches SET follow_up_of=?,kept=?,start_facts=json_set(start_facts,'$.keepReason',?,'$.actsFor',json(?)),
        branch=?,repository=?,parent_workspace=? WHERE id=? AND worker=?",
        params![did,d["kept"],facts["keepReason"],creator::continuation(&d),d["branch"],d["repository"],d["parent_workspace"],next,worker])?==1,"続きの担当を確認してください");
    if chat.yes("closed") && !chat.s("session").is_empty() {
        dock::carry_transcript(db, &chat, did, next)?;
    }
    db.exec(
        "UPDATE dispatches SET release_at=NULL,kept=0 WHERE id=?",
        [did],
    )?;
    result["followUpOf"] = json!(did.to_string());
    result["delivery"] = json!("follow_up");
    result["keepOpen"] = d["kept"].take();
    result["runId"] = run.clone();
    result["dispatchId"] = json!(next.to_string());
    result["messageId"] = json!(result.n("message").to_string());
    result.as_object_mut().unwrap().remove("message");
    Ok((next, Some(result)))
}

pub(super) fn pending(db: &Store, worker: &V, did: i64) -> Result<Vec<V>> {
    if worker["parent"].is_string()
        && db.has(
            "SELECT 1 FROM dispatches WHERE id=? AND worker=?",
            params![did, worker["parent"]],
        )?
    {
        return Ok(vec![]);
    }
    let mut warnings = vec![];
    for q in db.rows("SELECT m.id FROM worker_questions q JOIN messages m ON m.id=q.message WHERE q.dispatch=? AND m.outcome='' ORDER BY m.id",[did])? {
        let id=q.n("id");
        warnings.push(json!({"code":"pending_ask","recipient":format!("dispatch:{did}"),"questionId":id.to_string(),
            "message":format!("質問 #{id} は未回答です。orchestration reply --id {id} --body 本文 で回答してください。")}));
    }
    Ok(warnings)
}

fn exact(db: &Store, id: i64) -> Result<V> {
    db.one(
        "SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=?",
        [id],
    )
    .context("dispatch_not_found")
}

fn latest(db: &Store, id: i64) -> Result<V> {
    db.one(
        "WITH RECURSIVE chain(id) AS (
        SELECT id FROM dispatches WHERE id=? UNION SELECT d.id FROM dispatches d JOIN chain x
        ON d.follow_up_of=x.id OR d.retry_of=x.id)
        SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item
        WHERE d.id IN chain ORDER BY d.id DESC LIMIT 1",
        [id],
    )
    .context("dispatch_not_found")
}

// hc get can block. Probe without holding the writer lock, then the writer
// checks the listener again and compares the complete local terminal identity.
pub(super) fn probe(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    let did = p
        .s("target")
        .strip_prefix("dispatch:")
        .context("直接配信先には dispatch:ID が必要です")?
        .parse()?;
    let d = exact(db, did)?;
    if !d["ended"].is_null() || d["state"] != "running" || !d["worker"].is_string() {
        return Ok(V::Null);
    }
    let c = db.chat(d.s("worker"))?;
    let kind = p["type"].as_str().unwrap_or("status");
    if wait::listening(db, &c, Some(d.n("id")), None, kind)?
        || !runtime::terminal(&c).unwrap_or(false)
    {
        return Ok(V::Null);
    }
    Ok(json!([d["id"], c["id"], c["address"], hash(c.s("token"))]))
}
