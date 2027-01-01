//! Read models for long histories. Cursors are exclusive, newest first.
use super::*;
pub(crate) mod approvals;
fn limit(p: &V) -> i64 {
    p["limit"].as_i64().unwrap_or(50).clamp(1, 200)
}
fn before(p: &V) -> i64 {
    p["before"]
        .as_i64()
        .filter(|id| *id > 0)
        .unwrap_or(i64::MAX)
}
fn page(key: &str, mut rows: Vec<V>, p: &V) -> V {
    let more = rows.len() > limit(p) as usize;
    rows.truncate(limit(p) as usize);
    let next = rows.last().filter(|_| more).map(|r| r["id"].clone());
    json!({(key):rows,"next":next})
}
pub fn search(db: &Store, p: &V) -> Result<V> {
    let q = p["query"].as_str().context("検索語を確認してください")?;
    if p.yes("chatSearch") {
        ensure!((1..=200).contains(&q.trim().encode_utf16().count()), "検索語は1〜200文字で指定してください");
        ensure!(p["limit"].is_null() || p["limit"].as_i64().is_some_and(|n| (1..=100).contains(&n)), "件数は1〜100で指定してください");
    }
    if q.trim().is_empty() || (!p["person"].is_null() && !matches!(p.s("person"),"owner"|"me")) {
        return Ok(json!({"hits":[],"matches":[],"chats":[],"more":0}));
    }
    let viewer = viewer_bot(db, p)?;
    if p.yes("chatSearch") {
        // This method returns chat blocks, never raw history or transcript excerpts.
        rooms::verify_origin(db,p)?;
        ensure!(db.features()?.bots,"この実行先の Bots はオフです");
        ensure!(viewer.is_string() && db.has("SELECT 1 FROM bots WHERE id=? AND archived=0",params![viewer])?,
            "bot_not_found");
        if ["shared","shareViewer","teammate","teammateId","phone","plugin","pluginId","pairedDeviceId","agentId","botToken","localCaller","workerItem","caller","orchestrationCaller","orchestrationCompatibilityEvidence"]
            .iter().any(|key| !p[*key].is_null() && p[*key]!=false) {
            return Ok(json!({"hits":[],"matches":[],"chats":[],"more":0}));
        }
        if let Some(id) = p["viewerChat"].as_str() {
            let actor=db.chat(id)?;
            ensure!(!actor.yes("closed") && matches!(actor.s("kind"),"home"|"chat") && actor["room"].is_null(),
                "本人の会話で操作してください");
        }
        let mut result=json!({"hits":[]});
        chats::search(db,p,&viewer,&mut result)?;
        return Ok(result);
    }
    let sidebar = if let Some(ids) = p.get("sidebarBotIds") {
        rooms::verify_origin(db,p)?;
        ensure!(ids.as_array().is_some_and(|rows| rows.iter().all(V::is_string)), "検索対象のボットを確認してください");
        Some(ids.to_string())
    } else { None };
    let mut result=page("hits",db.rows("SELECT m.id,m.chat,c.title,b.name,m.created,c.room,substr(m.body,max(1,instr(lower(m.body),lower(?1))-14),90) AS excerpt FROM chat_messages m JOIN chats c ON c.id=m.chat JOIN bots b ON b.id=c.bot WHERE b.archived=0 AND m.role NOT IN ('copy','tool') AND instr(lower(m.body),lower(?1))>0 AND m.id<?2 AND (?3 IS NULL OR c.bot=?3) AND (?4 IS NULL OR c.id=?4 OR c.room=?4) AND (?6 IS NULL OR c.bot IN (SELECT value FROM json_each(?6))) ORDER BY m.id DESC LIMIT ?5",params![q,before(p),viewer,p["chat"],limit(p)+1,sidebar])?,p);
    if sidebar.is_some() { return Ok(result); }
    chats::search(db, p, &viewer, &mut result)?;
    Ok(result)
}
pub(super) fn verify_search_hit(db: &Store, p: &V) -> Result<Option<i64>> {
    let hit = &p["searchHit"];
    if hit.is_null() {
        return Ok(None);
    }
    let id = hit["id"].as_i64().filter(|id| *id > 0).context("発言 ID を確認してください")?;
    let created = hit["created"].as_i64().context("発言の作成時刻を確認してください")?;
    ensure!(
        db.has(
            "SELECT 1 FROM chat_messages m JOIN chats c ON c.id=m.chat JOIN bots b ON b.id=c.bot
             LEFT JOIN rooms r ON r.id=c.room
             WHERE m.id=? AND m.created=? AND m.chat=? AND m.role NOT IN ('copy','tool')
               AND b.archived=0 AND b.id NOT LIKE 'project:%' AND (c.room IS NULL OR r.archived=0)",
            params![id, created, p.field("chat", 400)?],
        )?,
        "検索結果の発言は開けません。",
    );
    Ok(Some(id))
}
fn viewer_bot(db: &Store, p: &V) -> Result<V> {
    if let Some(id) = p["viewerChat"].as_str() {
        let c = db.chat(id)?;
        ensure!(
            p["bot"].is_null() || p["bot"] == c["bot"],
            "別の担当の記録です"
        );
        return Ok(c["bot"].clone());
    }
    Ok(p["bot"].clone())
}
pub(super) fn chats(db: &Store, op: &str, p: &V) -> Result<V> {
    let b = viewer_bot(db, p)?;
    if op == "bots.chatTree" && !p["person"].is_null() && !matches!(p.s("person"), "owner" | "me") {
        return Ok(json!({"chats":[],"byBot":{},"othersWork":{},"workspaceChats":{},"workspaceTasks":{}}));
    }
    let who = p["viewerChat"].as_str().or(p["chat"].as_str());
    if op == "bots.roster"
        && let Some(cid) = who
    {
        let entries = rooms::destinations(db, &db.chat(cid)?)?.into_iter().map(|r| json!({"chat":r["id"],"bot":r["bot"],"name":r["name"],"title":r["title"],"kind":r["kind"]})).collect::<Vec<_>>();
        let mut result = catalog::listing(db, p, &V::Null)?;
        if let Some(bots) = result["bots"].as_array_mut() {
            let c = db.chat(cid)?;
            for bot in bots {
                if bot["id"] == c["bot"] {
                    bot["self"] = json!(true);
                    if c["kind"] != "worker" {
                        bot["choices"] = catalog::work_choices(db, &db.bot(c.s("bot"))?)?;
                    }
                    if bot["chats"].is_object() {
                        bot["chats"]["current"] =
                            json!({"home":c["kind"]=="home","title":c["title"]});
                    }
                }
            }
        }
        result["roster"] = json!(entries);
        return Ok(result);
    }
    let own = op == "bots.chats.own";
    let mut rows = db.rows(
        "SELECT c.id,c.bot,c.title,c.kind,c.parent,c.item,c.room,c.agent,c.model,c.closed,c.created,c.seen,b.name,(c.kind IN ('home','chat') AND c.closed=0 AND c.tab_hidden=0) AS tab,
        (SELECT max(id) FROM messages WHERE chat=c.id) AS latest,
        (SELECT count(*) FROM chat_messages WHERE chat=c.id AND id>c.seen AND role IN ('agent','peer','report','answer','failure')) AS unread,
        EXISTS(SELECT 1 FROM messages WHERE chat=c.id AND delivery='running') AS running,
        EXISTS(SELECT 1 FROM messages WHERE chat=c.id AND delivery='queued') AS queued,
        EXISTS(SELECT 1 FROM continuations WHERE chat=c.id) AS usageLimitContinue
        FROM chats c JOIN bots b ON b.id=c.bot WHERE (?1 IS NULL OR c.bot=?1) AND (?2 OR (c.closed=0 AND b.archived=0)) AND (?3 IS NULL OR c.id=?3 OR c.parent=?3)
        ORDER BY latest DESC,c.created DESC",
        params![
            b,
            p.yes("closed")||p.yes("all"),
            if let Some(cid) = p["viewerChat"].as_str()
                && db.chat(cid)?["kind"] == "worker"
            {
                Some(cid)
            } else {
                None
            }
        ],
    )?;
    if op == "search.tree" {
        let selected = p["selected"]
            .as_array()
            .context("検索結果を指定してください")?;
        rows.retain(|row| selected.contains(&row["id"]));
    }
    if p.yes("excludeWorkers") {
        rows.retain(|r| r["kind"] != "worker");
    }
    if let Some(ids) = p["botIds"].as_array() {
        ensure!(ids.len() <= 500, "担当が多すぎます");
        rows.retain(|r| ids.contains(&r["bot"]));
    }
    // The collapsed Bot row counts side conversations only. Home,
    // automations and dispatched workers have their own indicators.
    if own && p["bot"].is_null() {
        let mut chats = json!({});
        for row in &rows {
            if !matches!(row.s("kind"), "chat" | "group") || row.yes("closed") {
                continue;
            }
            let bucket = chats
                .as_object_mut()
                .unwrap()
                .entry(row.s("bot"))
                .or_insert_with(|| json!([]));
            bucket
                .as_array_mut()
                .unwrap()
                .push(json!({"paneKey":row["id"],"title":row["title"]}));
        }
        return Ok(json!({"chats":chats,"othersWork":{}}));
    }
    for row in &mut rows {
        let id = row.s("id");
        let details=db.one("SELECT coalesce((SELECT max(coalesce(finished,created)) FROM messages WHERE chat=?1),?2) AS lastActivityAt,
            (SELECT substr(body,1,200) FROM chat_messages WHERE chat=?1 AND role IN ('owner','peer','automation') ORDER BY id DESC LIMIT 1) AS lastAsked,
            (SELECT substr(body,1,200) FROM messages WHERE chat=?1 AND role='agent' ORDER BY id DESC LIMIT 1) AS lastSaid,
            (SELECT substr(body,1,200) FROM chat_messages WHERE chat=?1 AND role IN ('agent','owner','peer','automation') ORDER BY id DESC LIMIT 1) AS preview,
            (SELECT max(finished) FROM messages WHERE chat=?1 AND delivery IN ('sent','failed')) AS ended,
            EXISTS(SELECT 1 FROM approvals WHERE chat=?1 AND state='open') AS waiting",params![id,row["created"]])?;
        for field in ["lastActivityAt", "lastAsked", "lastSaid", "preview"] {
            if field != "preview" || details[field].is_string() {
                row[field] = details[field].clone();
            }
        }
        row["chatId"] = row["id"].clone();
        row["sessionId"] = row["id"].clone();
        row["home"] = json!(row["kind"] == "home");
        if row["kind"] == "home" && op == "bots.chats" {
            row["homeOf"] = json!("owner");
        }
        row["self"] = json!(who == row["id"].as_str());
        row["closed"] = json!(row.yes("closed"));
        row["lastActiveAt"] = row["lastActivityAt"].clone();
        row["tab"] = json!(row.yes("tab"));
        row["live"] = json!(if details.yes("waiting") {
            "needs-you"
        } else if row.yes("running") {
            "replying"
        } else {
            "idle"
        });
        if details.n("ended") > 0 {
            row["turnDone"] = json!({"paneKey":row["id"],"at":details["ended"]});
        }
    }
    if matches!(op, "bots.chatTree" | "search.tree") || own {
        let mut nodes = rows;
        let mut dispatches = std::collections::HashMap::<String, Vec<V>>::new();
        for d in db.rows("SELECT d.id,d.item,d.state,d.worker,d.parent,d.created,d.ended,d.branch,coalesce(nullif(d.label,''),w.title,i.title,'') AS title,w.address,EXISTS(SELECT 1 FROM approvals WHERE chat=w.id AND state='open') AS approving
            FROM dispatches d JOIN chats c ON c.id=d.parent JOIN items i ON i.id=d.item LEFT JOIN chats w ON w.id=d.worker WHERE ?1 IS NULL OR c.bot=?1 ORDER BY d.id DESC",params![b])?{
            dispatches.entry(d.s("parent").to_owned()).or_default().push(d);
        }
        let mut children = std::collections::HashMap::<String, Vec<V>>::new();
        for c in &nodes {
            if let Some(id) = c["parent"].as_str() {
                children
                    .entry(id.to_owned())
                    .or_default()
                    .push(c["id"].clone());
            }
        }
        for c in &mut nodes {
            c["origin"] = json!(match c.s("kind") {
                "home" => "home",
                "auto" => "automation",
                _ => "side",
            });
            c["children"] = json!(children.remove(c.s("id")).unwrap_or_default());
            if c["kind"] == "auto" {
                let run=db.rows("SELECT e.job,s.title,m.delivery FROM executions e JOIN messages m ON m.id=e.message
                    JOIN schedules s ON s.id=e.job WHERE e.chat=? ORDER BY e.id DESC LIMIT 1",[c.s("id")])?.pop();
                if let Some(run)=run {
                    c["originName"]=run["title"].clone();
                    if run["delivery"] == "sent" && c["live"] == "idle" && !c.yes("queued") {
                        c["foldableRunOf"]=run["job"].clone();
                    }
                }
            }
            let children = dispatches.remove(c.s("id")).unwrap_or_default();
            chats::workers(c, p, children)?;
            if c.n("runningTotal") > 0 { c.as_object_mut().unwrap().remove("foldableRunOf"); }
        }
        if let Some(parent) = p["chat"].as_str() {
            ensure!(
                nodes.iter().any(|c| c["id"] == parent),
                "対象の会話が見つかりません"
            );
            nodes.retain(|c| c["id"] == parent || c["parent"] == parent);
        }
        let mut by_bot = json!({});
        for node in &nodes {
            let key = node.s("bot");
            if by_bot[key].is_null() {
                by_bot[key] = json!([]);
            }
            by_bot[key].as_array_mut().unwrap().push(node.clone());
        }
        let mut spaces = json!({});
        let mut tasks = json!({});
        for c in &nodes {
            if c["kind"] == "worker" {
                let cwd = db.chat(c.s("id"))?["cwd"].clone();
                if let Some(dir) = cwd.as_str() {
                    spaces[dir] = c["chatId"].clone();
                    if !c["item"].is_null() {
                        tasks[dir] = c["item"].clone();
                    }
                }
            }
        }
        return Ok(
            json!({"chats":nodes,"byBot":by_bot,"othersWork":{},"workspaceChats":spaces,"workspaceChatsByHost":{"local":spaces},"workspaceTasks":tasks}),
        );
    }
    let name = if let Some(id) = b.as_str() {
        db.bot(id)?["name"].clone()
    } else {
        V::Null
    };
    rows.sort_by_cached_key(|c| std::cmp::Reverse(c.n("lastActivityAt")));
    Ok(json!({"chats":rows,"bot":name}))
}
pub fn read(db: &Store, op: &str, p: &V) -> Option<Result<V>> {
    if !(op.starts_with("orchestration.")
        || op.starts_with("bots.")
        || op.starts_with("automation."))
    {
        return None;
    }
    let opening = op == "bots.chats.open";
    let before = db.conn.total_changes();
    let snapshot = op == "orchestration.workerList" && !p["terminalState"].is_null();
    let mut out = db.tx(opening || snapshot, || query(db, op, p));
    if op == "orchestration.workerRead" {
        // A second read inside the original SQLite snapshot cannot see a
        // concurrent replacement while hc was serving the terminal.
        out = out.and_then(|view| dock::check_output(db, view));
    }
    // Never hold a SQLite snapshot while waiting for another computer.
    if op=="bots.roster" && p.yes("allComputers") {
        out=out.and_then(|mut view|{
            rooms::verify_origin(db,p)?;
            servers::roster::append(db,&mut view)?;
            Ok(view)
        });
    }
    if opening
        && db.conn.total_changes() != before
        && out.is_ok()
        && let Err(err) = db.signal()
    {
        return Some(Err(err));
    }
    Some(out)
}
pub fn activity(db: &Store, p: &V) -> Result<V> {
    let bot = viewer_bot(db, p)?;
    let latest = p.yes("latest");
    let events = db.rows("SELECT e.*,i.title,i.bot,i.chat,i.state,i.seen,i.updated,i.personal,i.revision,i.cleared_event
        FROM events e JOIN items i ON i.id=e.item
        WHERE e.id<?1 AND i.id NOT IN (SELECT item FROM item_identity WHERE retired_bot IS NOT NULL)
        AND (?2 IS NULL OR (i.bot=?2 AND i.personal=0))
        AND (?3=0 OR (e.id>i.cleared_event AND i.snoozed<=?4
            AND e.id=(SELECT max(last.id) FROM events last WHERE last.item=i.id)))
        ORDER BY e.id DESC LIMIT ?5",params![before(p),bot,latest,now(),limit(p)+1])?;
    let mut result = page("events", events, p);
    if let Some(id) = bot.as_str()
        && (!p.yes("latest") || p["operation"] == "bots.activity" || p.yes("includeActivity"))
    {
        result["activity"] = chats::activity(db, id)?;
    }
    Ok(result)
}
pub(super) fn active_runs(db: &Store, cid: &str) -> Result<V> {
    let runs = db.rows(
        "SELECT r.* FROM runs r WHERE r.chat=? AND (
           EXISTS(SELECT 1 FROM items i JOIN dispatches d ON d.item=i.id
                  WHERE i.run=r.id AND d.state IN ('running','waiting'))
           OR EXISTS(SELECT 1 FROM items WHERE run=r.id AND state NOT IN ('done','canceled'))
           OR EXISTS(SELECT 1 FROM gates WHERE run=r.id AND answer IS NULL)
           OR EXISTS(SELECT 1 FROM messages m WHERE m.mail_run=r.id AND
             ((m.chat=r.chat AND m.consumed=0 AND m.role IN ('peer','notice','failure','answer','report'))
              OR (m.purpose='question' AND m.outcome='' AND m.delivery NOT IN ('failed','canceled'))))
           OR EXISTS(SELECT 1 FROM questions q JOIN items i ON i.id=q.item
                     WHERE i.run=r.id AND q.canceled=0 AND q.answer IS NULL)
           OR EXISTS(SELECT 1 FROM requests q JOIN items i ON i.id=q.item
                     WHERE i.run=r.id AND q.state='open')
           OR EXISTS(SELECT 1 FROM peer_questions q JOIN items i ON i.id=q.item
                     WHERE i.run=r.id AND q.finished IS NULL)
         ) ORDER BY r.id DESC",
        [cid],
    )?;
    Ok(json!({"runIds":runs.iter().map(|r|r.n("id").to_string()).collect::<Vec<_>>(),"runs":runs,"cliCommand":"herdr-bots"}))
}

fn query(db: &Store, op: &str, p: &V) -> Result<V> {
    let bot = viewer_bot(db, p)?;
    let cid = p.s("chat");
    Ok(match op {
        "automation.list" | "automation.runs" | "automation.show" => jobs::query(db, op, p)?,
        "bots.agentChoices" => {
            rooms::verify_origin(db,p)?;
            if p.yes("podOffer") {
                offers::owner(p)?;
                p.field("expectedEnvironment",128)?;
                p.field("expectedRoot",32768)?;
                proposals::choices(db,&p["proposedName"])?
            } else {catalog::choices(db,p)?}
        },
        "bots.list" | "bots.roster" => {
            rooms::verify_origin(db,p)?;
            ensure!(["teammate","teammateId","shared","shareViewer","plugin","phone"].iter().all(|k|p[*k].is_null()),
                "ボット一覧の権限を確認してください");
            if op == "bots.roster" && (p["chat"].is_string() || p["viewerChat"].is_string()) {
                chats(db, op, p)?
            } else {
                catalog::listing(db, p, &bot)?
            }
        }
        "bots.avatar.read" => catalog::picture(db, p)?,
        "bots.chats.open" => {
            let mut c=db.one("SELECT c.id AS chat,c.id AS sessionId,c.id AS chatId,c.bot,c.title,c.kind,c.room,b.name FROM chats c JOIN bots b ON b.id=c.bot WHERE c.id=?1 AND c.closed=0 AND b.archived=0 AND (?2 IS NULL OR c.bot=?2)",params![cid,bot])?;
            c["opensRoom"] = json!(c["room"].is_string());
            if p["chatId"].is_string() {
                c["botId"] = c["bot"].clone();
                c["bot"] = c["name"].clone();
            }
            // Publishing a tab and asking the owner window to focus it are separate.
            db.exec(
                "UPDATE chats SET tab_hidden=0 WHERE id=? AND tab_hidden!=0",
                [cid],
            )?;
            db.exec("DELETE FROM settings WHERE name='chat.background/'||?",[cid])?;
            c["focused"] = json!(false);
            if p.yes("focus") {
                c["focusRequested"] = json!(true);
                c["open"] = chats::offer_open(db, cid)?;
            }
            c
        }
        "bots.chats" | "bots.chatTree" | "bots.chats.own" => chats(db, op, p)?,
        "bots.groups.list" => group::listing(db, &bot)?,
        "bots.groups.read" | "bots.groups.turnRows" => {
            group::read(db, p, op.ends_with("turnRows"))?
        }
        "bots.activity" => {
            let mut query = p.clone();
            query["includeActivity"] = json!(true);
            activity(db, &query)?
        }
        "bots.asks" => {
            p.field("botToken", 128)?;
            chats::asks(db, p.s("bot"))?
        }
        "bots.items.list" | "bots.items.owner.list" => items::list(db, op, p, &bot)?,
        "orchestration.taskList" => runs::tasks(db, p)?,
        "bots.items.show" | "bots.items.owner.show" => items::show(db, op, p, &bot)?,
        "bots.items.chatOpenTarget" => {
            rooms::verify_origin(db, p)?;
            let row = db.one(
                "SELECT chat,bot FROM items WHERE id=?1 AND (?2 IS NULL OR bot=?2 AND personal=0)",
                params![p["item"], bot],
            )?;
            let answer = p.get("answerForBot").is_some();
            if answer
                && (row["bot"] != p["answerForBot"] || db.chat(row.s("chat"))?["room"].is_string())
            {
                return Ok(json!({}));
            }
            let target=db.rows("SELECT id FROM chats WHERE bot=?1 AND closed=0 AND kind!='auto' AND (?4=0 OR room IS NULL AND kind IN ('chat','home')) AND (item=?2 OR id=?3 OR kind='home') ORDER BY CASE WHEN item=?2 AND kind='chat' THEN 0 WHEN id=?3 THEN 1 WHEN kind='home' THEN 2 ELSE 3 END,created DESC LIMIT 1",params![row["bot"],p["item"],row["chat"],answer])?.pop();
            match target {
                None => json!({}),
                Some(c) if answer => json!({"answerSessionId":c["id"]}),
                Some(c) => json!({"sessionId":c["id"]}),
            }
        }
        "bots.work.list" => chats::work(db, p.field("bot", 128)?,p.yes("active") || p["mode"]=="active")?,
        "bots.memory.history" => memorylog::history(db, p.s("bot"))?,
        "bots.upNext.unseen" => look::unseen(db, p)?,
        "bots.tidyUp.get" => tidy::public_view(db, p.s("bot"))?,
        "bots.tools.list" | "bots.tools.details" | "bots.tools.context" | "bots.tools.problems" => {
            mcp::info(db, p, op)?
        }
        "bots.skillProjects.scan" => files::projects(db, p)?,
        "orchestration.runShow" => runs::show(db, p)?,
        "orchestration.sessionActiveRuns" => active_runs(db, cid)?,
        "orchestration.runList" => runs::list(db, p)?,
        "orchestration.gateList" => runs::gates(db, p)?,
        "orchestration.dispatchShow" => runs::dispatch_info(db, p)?,
        "orchestration.sessionWorkers" => {
            let id = arguments::chat(db, p.field("session", 300)?)?;
            let mut workers=db.rows("SELECT CAST(d.id AS TEXT) dispatchId,CAST(d.item AS TEXT) taskId,CAST(coalesce(i.run,'') AS TEXT) runId,i.title,c.agent,d.worker AS chatSessionId,d.worktree AS worktreeId,d.state,d.created AS startedAt,d.ended AS settledAt,substr(d.summary,1,280) summary,d.progress_note progressNote,d.parent_workspace AS parentWorkspace,c.address,c.token IS NOT NULL AS running,c.closed,d.start_issue AS startIssue FROM dispatches d JOIN items i ON d.item=i.id LEFT JOIN chats c ON d.worker=c.id WHERE d.parent=?1 AND (d.ended IS NULL OR d.id IN (SELECT id FROM dispatches WHERE parent=?1 AND ended IS NOT NULL ORDER BY id DESC LIMIT 50)) ORDER BY d.id DESC",params![id])?;
            for w in &mut workers {
                w["host"] = json!("local");
                w["paneKey"] = w["chatSessionId"].clone();
                w["liveness"] = json!(if w["settledAt"].is_number() || w.yes("closed") {
                    "exited"
                } else if w.yes("running") && w["address"].is_string() {
                    match runtime::owned_terminal(&db.chat(w.s("chatSessionId"))?) {
                        Ok(Some(t)) if t["state"]=="live"=>"live",
                        Ok(_) => "exited",
                        Err(_) => "unverifiable",
                    }
                } else {
                    "unverifiable"
                });
                w["state"] = json!(match w.s("state") {
                    "reported" | "done" => "completed",
                    "running" | "waiting" if w["liveness"]=="exited" => "stopped",
                    "running" | "waiting" if w["liveness"]=="live" && w["startIssue"]!="unconfirmed" => "working",
                    "running" | "waiting" => "unverifiable",
                    "failed" => "failed",
                    _ => "stopped",
                });
                w.as_object_mut().unwrap().remove("running");
            }
            json!({"workers":workers,"workerNotices":true})
        }
        "orchestration.workerTranscript" => dock::transcript(db, p)?,
        "orchestration.workerList" => dock::list(db, p)?,
        "orchestration.workerDockRead" => dock::snapshot(db, p)?,
        "orchestration.workerAutoClose" => dock::auto_close(db, p)?,
        "orchestration.workerShow" if p["worker"].is_null() && p["dispatch"].is_number() => {
            runs::dispatch_info(db, &json!({"id":p["dispatch"]}))?
        }
        "orchestration.workerRead" | "orchestration.workerShow" => {
            dock::read(db, p, op.ends_with("Read"))?
        }
        "orchestration.workerApprovals" => {
            let mut rows=db.rows("SELECT a.* FROM approvals a JOIN chats c ON c.id=a.chat WHERE a.state='open'
                AND (?1 IS NULL OR c.parent=?1 OR c.id=?1) ORDER BY a.created DESC,a.id DESC",params![p["chat"]])?;
            for row in &mut rows { approvals::sanitize(row); }
            json!({"approvals":rows})
        }
        "orchestration.requestShow" => mail::lookup(db, p)?,
        "bots.request.outcome" => mail::outcome(db, p)?,
        "orchestration.inbox" => mail::inbox(db, p, false)?,
        "orchestration.callerShow" if cid.is_empty() => json!({"caller":null,"terminal":false}),
        "orchestration.partyLocation" | "orchestration.sessionAddress" => mail::location(db, p)?,
        "orchestration.callerShow" | "orchestration.brief" => {
            let mut out = mail::location(db, p)?;
            if op.ends_with("callerShow") {
                out["caller"] = json!({"orcaSessionId":out["orcaSessionId"],"live":!db.chat(cid)?.yes("closed")});
                out["terminal"] = json!(false);
            } else {
                out["roster"] = chats(db, "bots.roster", p)?["roster"].take();
                let mut unread = p.clone();
                unread["unread"] = json!(true);
                out["mail"] = mail::inbox(db, &unread, false)?["messages"].take();
                out["active"]=json!(db.rows("SELECT id,title,state FROM items WHERE chat=? AND state NOT IN ('done','canceled')",[cid])?);
            }
            out
        }
        _ => bail!("操作を確認してください {op}"),
    })
}
pub fn agents(db: &Store) -> Result<V> {
    let mut agents = vec![];
    for &agent in agents::ALL {
        let (program, _) = agents::launch(agent);
        let path = platform::program(program);
        let models = db
            .rows(
                "SELECT DISTINCT model FROM chats WHERE agent=? AND model!='' ORDER BY model",
                [agent],
            )?
            .into_iter()
            .map(|m| m["model"].clone())
            .collect::<Vec<_>>();
        agents.push(json!({"agent":agent,"installed":path.is_some(),"path":path,"models":models,"readOnly":agents::readable(agent),"command":program,"protocol":if agents::acp(agent){"acp"}else{agent}}));
    }
    let available = agents
        .iter()
        .filter(|a| a.yes("installed"))
        .collect::<Vec<_>>();
    let unavailable = agents
        .iter()
        .filter(|a| !a.yes("installed"))
        .map(|a| json!({"agent":a["agent"],"reason":"実行環境の PATH にありません"}))
        .collect::<Vec<_>>();
    let default = available
        .iter()
        .min_by_key(|a| agents::priority(a.s("agent")))
        .map(|a| &a["agent"]);
    Ok(
        json!({"default":default,"defaultAgent":default,"agents":agents,"newChatAgents":available,"unavailable":unavailable}),
    )
}
// Register separately from reading. A runtime subscription stays idle until an
// update, cancellation or deadline. The standalone CLI retains its cursor API.
pub fn register(db: &Store, op: &str, p: &V) -> Result<(String, &'static str)> {
    let id = p["subscription"].as_str().map_or_else(uid, String::from);

    let channel = if op.contains("Dock") {
        "orchestration.workerDockRead"
    } else {
        "orchestration.workerApprovals"
    };
    let scope = p.s("chat");
    db.exec("DELETE FROM subscriptions WHERE expires<=?", [now()])?;
    if p["subscription"].is_string() {
        ensure!(
            db.exec(
                "UPDATE subscriptions SET expires=? WHERE id=? AND channel=? AND scope=?",
                params![now() + 120000, id, channel, scope]
            )? == 1,
            "購読が終了しました"
        );
    } else {
        db.exec(
            "INSERT INTO subscriptions VALUES(?,?,?,?)",
            params![id, channel, scope, now() + 120000],
        )?;
    }
    Ok((id, channel))
}

pub fn observation(db: &Store, id: &str, channel: &str, p: &V) -> Result<V> {
    if !db.has("SELECT 1 FROM subscriptions WHERE id=?", [id])? {
        return Ok(json!({"ended":true,"frames":[{"type":"end"}]}));
    }
    let mut data = db.tx(false, || {
        let mut view = query(db, channel, p)?;
        if channel.ends_with("Approvals") {
            view["entries"] = approvals::entries(db, p)?;
        }
        Ok(view)
    })?;
    // A clock sample lets the UI display elapsed time, but ticking does not
    // change a worker. Preserve it in the response only.
    let clock = data.as_object_mut().and_then(|m| m.remove("hostNow"));
    let cursor = hash(&data.to_string());
    if let Some(clock) = clock {
        data["hostNow"] = clock;
    }
    let changed = cursor != p["cursor"];
    let frames = if !changed {
        vec![]
    } else if channel.ends_with("Approvals") {
        approvals::frames(&data["entries"].take())
    } else {
        vec![data.clone()]
    };
    Ok(
        json!({"subscription":id,"subscriptionId":id,"cursor":cursor,"changed":changed,"data":data,"frames":frames}),
    )
}

pub fn subscribe(db: &Store, op: &str, p: &V) -> Result<V> {
    if op.ends_with("Unsubscribe") {
        let removed = db.exec(
            "DELETE FROM subscriptions WHERE id=?",
            [p.s("subscription")],
        )?;
        return Ok(json!({"ended":removed>0,"unsubscribed":true}));
    }
    let (id, channel) = register(db, op, p)?;
    let start = Instant::now();
    let wait = Duration::from_millis(p.n("waitMs").clamp(0, 30000) as u64);
    loop {
        let view = observation(db, &id, channel, p)?;
        if view.yes("ended") || view.yes("changed") || start.elapsed() >= wait {
            return Ok(view);
        }
        thread::sleep(Duration::from_millis(100))
    }
}

pub fn book(db: &Store, c: &V, book: &V) -> Result<V> {
    let id = c.s("id");
    let b = c.s("bot");
    let args = json!({"bot":b,"chat":id,"before":book["before"],"limit":20,"all":true});
    let mut result = match book.s("tab") {
        "memory" => {
            let profile = db.profile(db.bot(b)?)?;
            let tidy = tidy::public_view(db, b)?;
            let mut revisions = memorylog::history(db, b)?;
            if let Some(rows) = revisions["rows"].as_array_mut() {
                rows.truncate(100)
            }
            json!({"facts":profile["facts"],"memoryHash":profile["memoryHash"],"history":profile["history"],"tidy":tidy["last"],"tidyUp":tidy["tidyUp"],"changes":revisions["rows"]})
        }
        "mail" => {
            let mut mail = page("messages",db.rows("SELECT m.*,
                (SELECT body FROM messages a WHERE a.reply_to=m.id AND a.role IN ('answer','failure') ORDER BY a.id DESC LIMIT 1) AS answer
                FROM chat_messages m WHERE (m.chat=?1 OR m.source=?1) AND m.role IN ('notice','peer','handoff','report')
                AND m.id<?2 ORDER BY m.id DESC LIMIT 21",params![id,before(book)])?,&args);
            for row in mail["messages"].as_array_mut().into_iter().flatten() {
                context::input::for_output(row)?;
            }
            mail["roster"] = chats(db, "bots.roster", &args)?["roster"].clone();
            mail
        }
        "jobs" => query(
            db,
            "automation.runs",
            &json!({"job":book["job"],"before":book["before"],"limit":20}),
        )?,
        "workers" => query(
            db,
            "orchestration.workerDockRead",
            &json!({"chat":c["parent"].as_str().unwrap_or(id),"before":book["before"],"limit":20,"all":true}),
        )?,
        "manage" => {
            json!({"work":query(db,"bots.work.list",&args)?,"agents":agents(db)?["agents"],"kickoff":chats::retry_candidate(db,id,true)?.is_some()})
        }
        _ => bail!("画面を確認してください"),
    };
    result["tab"] = book["tab"].clone();
    result["before"] = book["before"].clone();
    Ok(result)
}

/// The mailbox binds the caller to the live turn. It never accepts a chat ID from the model.
pub fn for_agent(db: &Store, c: &V, p: &V) -> Result<V> {
    let id = c.s("id");
    let cursor = before(p);
    let boundary = c.n("launch");
    let rows=match p.s("op"){
        "mail"=>db.rows("SELECT m.id,m.root,m.role,m.source,m.chat,m.outcome,m.delivery,substr(m.body,1,5000) AS body,
            (SELECT substr(a.body,1,5000) FROM messages a WHERE a.reply_to=m.id AND a.role IN ('answer','failure') LIMIT 1) AS answer
            FROM chat_messages m WHERE (m.chat=?1 OR m.source=?1) AND m.role IN ('peer','notice','report')
            AND (?2 IS NULL OR m.root=?2 OR m.id=?2) AND m.id<?3 AND m.id>?4 ORDER BY m.id DESC LIMIT 12",
            params![id,p["root"],cursor,boundary.max(c.n("work_since"))])?,
        "work"=>db.rows("SELECT id,title,goal,state,reason,run FROM items WHERE personal=0 AND (chat=?1 OR id=?2) AND (?3 IS NULL OR id=?3) AND id<?4 ORDER BY id DESC LIMIT 12",params![id,c["item"],p["item"],cursor])?,
        "history"=>db.rows("SELECT id,role,root,substr(body,1,3000) AS body FROM chat_messages WHERE chat=? AND id<? AND id>? AND role IN ('agent','owner','automation','peer','outgoing','answer','report') AND instr(lower(body),lower(?))>0 ORDER BY id DESC LIMIT 12",params![id,cursor,boundary,p.s("query")])?,
        _=>bail!("閲覧できない記録です")
    };
    let next = rows.last().map(|m| &m["id"]);
    let mut result = json!({"rows":rows,"before":next});
    // Only an explicitly requested item that passed this chat's filter may
    // supply activity. Keep the unfiltered overview small and omit host state.
    if p["op"] == "work"
        && !p["item"].is_null()
        && let Some(row) = rows.first()
    {
        let after = match &p["after"] {
            V::String(k) => json!(k.strip_prefix('e').unwrap_or(k).parse::<i64>()?),
            n => n.clone(),
        };
        let detail = items::show(
            db,
            "bots.items.show",
            &json!({"item":row["id"],"after":after,"limit":p["limit"]}),
            &V::Null,
        )?;
        for key in [
            "uid",
            "number",
            "version",
            "title",
            "description",
            "doneMeans",
            "status",
            "assignee",
            "wait",
            "question",
            "links",
            "lastEventId",
            "closeNote",
        ] {
            result["item"][key] = detail["item"][key].clone();
        }
        result["events"]=V::Array(detail["events"].as_array().unwrap().iter().map(|e|
            json!({"eventId":e["eventId"],"actor":e["actor"],"at":e["at"],"kind":e["kind"],"data":e["data"]})
        ).collect());
        result["nextCursor"] = detail["nextCursor"].clone();
        result["openAsk"] = detail["openAsk"].clone();
    }
    Ok(result)
}

// Optional newline-delimited stream for an hc client. The desktop uses the
// same snapshots via a cursor so it can close a tab without an open pipe.
pub fn stream(db: &Store, op: &str, mut p: V) -> Result<V> {
    let mut stdout = io::stdout().lock();
    p["waitMs"] = json!(30000);
    let run = (|| -> Result<()> {
        loop {
            let result = subscribe(db, op, &p)?;
            if !result["subscription"].is_null() {
                p["subscription"] = result["subscription"].clone();
            }
            for frame in result["frames"].as_array().into_iter().flatten() {
                writeln!(stdout, "{frame}")?;
            }
            stdout.flush()?;
            if result.yes("ended") {
                return Ok(());
            }
            p["cursor"] = result["cursor"].clone();
        }
    })();
    if let Some(id) = p["subscription"].as_str() {
        db.exec(
            "DELETE FROM subscriptions WHERE id=? AND scope=?",
            params![id, p["chat"]],
        )?;
    }
    drop(stdout);
    run?;
    Ok(V::Null)
}
