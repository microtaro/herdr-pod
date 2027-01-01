//! Wire rows for the public orchestration commands. The SQL primary keys
//! stay numeric inside the scheduler. Client IDs and stored JSON are strings.
use super::*;
#[path = "fleet.rs"]
mod fleet;
fn id(v: &V) -> V {
    match v.as_i64() {
        Some(i) => json!(i.to_string()),
        None => v.clone(),
    }
}
fn run_id(d: &V) -> V {
    if d["run"].is_null() {
        json!("run_legacy_local")
    } else {
        id(&d["run"])
    }
}
fn time(v: &V) -> Result<V> {
    match v.as_i64() {
        Some(ms) => Ok(json!(iso(ms)?)),
        None => Ok(v.clone()),
    }
}
fn run(db:&Store,row: &mut V) -> Result<()> {
    if !row.is_object() {
        return Ok(());
    }
    if matches!(row.s("id"), "run_legacy_local" | "run_unbound") {
        let legacy = row["id"] == "run_legacy_local";
        let at = time(&row["created"])?;
        *row = json!({"id":row["id"],"objective":if legacy{"Legacy orchestration state (inspect only)"}else{"Mail from terminals in no Run"},
          "coordinator_handle":null,"consumer_generation":0,"legacy":if legacy{1}else{0},"created_at":at,"updated_at":at});
        return Ok(());
    }
    row["localId"] = row["id"].clone();
    row["id"] = id(&row["id"]);
    row["objective"] = row["title"].clone();
    let binding=db.rows("SELECT * FROM run_bindings WHERE run=? AND generation=? AND pane=?",
        params![row["localId"],row["generation"],row["chat"]])?.pop().unwrap_or_default();
    row["coordinator_handle"] = binding["handle"].clone();
    row["coordinator_process_incarnation"]=binding["incarnation"].clone();
    row["consumer_generation"] = row["generation"].clone();
    row["legacy"] = json!(0);
    row["created_at"] = time(&row["created"])?;
    row["updated_at"] = if row["updated_at"].is_null() {
        row["created_at"].clone()
    } else {
        time(&row["updated_at"])?
    };
    Ok(())
}
fn gate(row: &mut V) -> Result<()> {
    row["localId"] = row["id"].clone();
    row["id"] = id(&row["id"]);
    row["run_id"] = run_id(row);
    row["task_id"] = if row["task"].is_null() {
        json!("")
    } else {
        id(&row["task"])
    };
    row["question"] = row["body"].clone();
    if row["options"].is_array() {
        row["options"] = json!(row["options"].to_string());
    }
    let expired=row["status"]=="timeout";
    if expired { row["answer"]=V::Null; }
    row["resolution"] = row["answer"].clone();
    row["status"] = json!(if expired {
        "timeout"
    } else if row["answer"].is_null() {
        "pending"
    } else {
        "resolved"
    });
    row["created_at"] = time(&row["created"])?;
    row["resolved_at"] = time(&row["resolved"])?;
    Ok(())
}
fn task(db: &Store, row: &mut V) -> Result<()> {
    let key = row.n("id");
    row["localId"] = json!(key);
    row["id"] = id(&row["id"]);
    row["run_id"] = run_id(row);
    if row["spec"].is_null() {
        row["spec"] = row["description"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| row["goal"].as_str())
            .filter(|s| !s.is_empty())
            .map_or_else(|| row["title"].clone(), |s| json!(s));
    }
    row["parent_id"] = id(&row["parent_task"]);
    row["task_title"] = row["title"].clone();
    let origin=db.rows("SELECT * FROM task_origins WHERE item=?",[key])?.pop().unwrap_or_default();
    row["created_by_terminal_handle"]=origin["handle"].clone();
    row["created_by_pane_key"]=origin["pane"].clone();
    row["created_by_process_incarnation"]=origin["incarnation"].clone();
    row["created_by_run_generation"]=origin["generation"].clone();
    let events = db.one(
        "SELECT min(created) AS first FROM events WHERE item=?",
        [key],
    )?;
    row["created_at"] = time(if events["first"].is_null() {
        &row["updated"]
    } else {
        &events["first"]
    })?;
    row["completed_at"] = if matches!(row.s("status"), "completed" | "failed" | "cancelled") {
        time(&row["updated"])?
    } else {
        V::Null
    };
    if row["status"] == "dispatched" {
        row["dispatch_id"] = id(&row["dispatchId"]);
        row["assignee_handle"] = row["worker"].clone();
    }
    let deps = if let Some(deps) = row["deps"].as_array() {
        deps.iter().map(id).collect::<Vec<_>>()
    } else {
        db.rows(
            "SELECT requires FROM deps WHERE item=? ORDER BY requires",
            [key],
        )?
        .iter()
        .map(|r| id(&r["requires"]))
        .collect()
    };
    row["deps"] = json!(json!(deps).to_string());
    Ok(())
}

pub(super) fn present(db: &Store, op: &str, p: &V, out: &mut V) -> Result<()> {
    match op {
        "orchestration.send"
        | "orchestration.reply"
        | "orchestration.check"
        | "orchestration.inbox" => mailbox(db, op, out)?,
        "orchestration.requestShow" => {
            let method = out.s("method").to_owned();
            if out["receipt"].is_object() {
                mailbox(db, &method, &mut out["receipt"])?;
            }
            for key in ["createdAt", "updatedAt"] {
                if out[key].is_number() {
                    out[key] = time(&out[key])?;
                }
            }
        }
        "orchestration.runCreate" => {
            let key = out.n("run");
            out["run"] = db.one("SELECT * FROM runs WHERE id=?", [key])?;
            run(db,&mut out["run"])?;
            out["runId"] = out["run"]["id"].clone();
        }
        "orchestration.runList" => {
            for row in out["runs"].as_array_mut().into_iter().flatten() {
                run(db,row)?;
            }
        }
        "orchestration.runUse" | "orchestration.runCurrent" | "orchestration.runShow" => {
            run(db,&mut out["run"])?;
            if op.ends_with("Current") && out["run"].is_object()
                && db.has("SELECT 1 FROM dispatches d JOIN items i ON d.item=i.id
                    WHERE i.run=? AND d.worker IS NOT NULL AND d.ended IS NULL",params![out["run"]["localId"]])? {
                out["next"]=json!("進行中の Worker の状態と報告を workerList で確認できます。");
            }
        }
        "orchestration.coordinatorStart" | "orchestration.coordinatorStop" => {
            if out["runId"].is_null() {
                out["runId"] = out["run"].clone();
            }
            out["runId"] = id(&out["runId"]);
            if op.ends_with("Stop") {
                out["stopped"] = json!(true);
            } else {
                out["status"] = json!("running");
            }
        }
        "orchestration.reset" => {
            if out.yes("applied") {
                out["reset"] = out["scope"].clone();
            }
        }
        "orchestration.gateCreate" | "orchestration.gateResolve" => {
            if out["gate"].is_number() {
                out["gate"] = db.one("SELECT * FROM gates WHERE id=?", [out.n("gate")])?;
            }
            gate(&mut out["gate"])?;
            out["gateId"] = out["gate"]["localId"].clone();
        }
        "orchestration.gateList" => {
            out["runId"] = id(&out["runId"]);
            for g in out["gates"].as_array_mut().into_iter().flatten() {
                gate(g)?;
            }
        }
        "orchestration.taskCreate" | "orchestration.taskUpdate" => {
            task(db, &mut out["task"])?;
            if out["dispatchId"].is_number() {
                out["dispatchId"] = id(&out["dispatchId"]);
            }
            if out["progressUpdatedAt"].is_number() {
                out["progressUpdatedAt"] = time(&out["progressUpdatedAt"])?;
            }
        }
        "orchestration.taskList" => {
            out["runId"] = id(&out["runId"]);
            for row in out["tasks"].as_array_mut().into_iter().flatten() {
                task(db, row)?;
            }
        }
        "orchestration.brief" if !p["dispatch"].is_null() => {
            out["dispatchId"] = id(&out["dispatchId"]);
            out["taskId"] = id(&out["taskId"]);
            out["fetchedAt"] = time(&out["fetchedAt"])?;
        }
        "orchestration.workerDockResult" => *out = dock::report(db, p, out.take())?,
        "orchestration.dispatchShow" if out["dispatch"].is_object() => {
            for (key, source) in [("dispatchedAt", "created"), ("completedAt", "ended")] {
                if out["dispatch"][source].is_number() {
                    out["dispatch"][key] = time(&out["dispatch"][source])?;
                }
            }
        }
        "orchestration.workerShow" => {
            show(db, p, out)?;
            dock::redact_output(out);
        }
        "orchestration.workerTranscript" => dock::redact_output(out),
        "orchestration.workerRead" => {
            let d = dispatch(db, &json!({"id":p["dispatch"],"worker":p["worker"]}))?;
            ensure!(d["id"] == out["worker"]["dispatchId"] && d["parent"] == out["parent"],
                "Worker の委任が変わりました。もう一度取得してください");
            let terminal = out.s("terminalState");
            let resource = fleet::resource(db, &d, terminal)?;
            let observed = match out["status"].s("liveness") {
                "unverifiable" => "unavailable",
                "missing" if d["address"].is_string() => "identity_changed",
                state => state,
            };
            out["projection"] = fleet::projection(&d, terminal, observed, &resource)?;
            dock::redact_output(out);
        }
        "orchestration.workerList" => {
            fleet::list(db, out)?;
        }
        "orchestration.workerStart" if out["state"]=="approval_required"
            || out.s("dispatchId").starts_with("peer:") => {}
        "orchestration.workerStart" => {
            let d = dispatch(db, &json!({"id":out["dispatchId"]}))?;
            out["keepOpenByDefault"] = json!(out.yes("keepOpen"));
            out["runId"] = id(&d["run"]);
            if out["run"].is_object() {
                out["run"]["id"] = out["runId"].clone();
            }
            for (field, key) in [("dispatchId", "localDispatchId"), ("taskId", "localTaskId")] {
                out[key] = out[field].clone();
                out[field] = id(&out[key]);
            }
            out["effects"] = json!(start_effects(&d, out["state"] == "ready"));
            out["stage"] = json!(match out.s("state") {
                "ready" if d["ended"].is_number() => "settled",
                "ready" => "input_accepted",
                "starting" => "agent_starting",
                _ if out["failedStage"].is_string() => out.s("failedStage"),
                _ => "settled",
            });
            out["residualResources"] = if matches!(out.s("state"), "failed" | "outcome_unknown") {
                residual(&d)
            } else {
                json!([])
            };
            if out["stage"] == "settled"
                && matches!(dock::worker_state(&d), "succeeded" | "failed")
                && d.n("explicit_message") > 0
            {
                out["state"] = json!("ready");
                out["workerOutcome"] = json!(dock::worker_state(&d));
            } else if out["state"] == "ready" {
                out["next"] = json!("完了時に委任元の会話へ報告が届きます。");
            } else if out["state"] == "outcome_unknown" {
                out["next"] =
                    json!("受領が不明です。再送せず workerShow で状態と実行結果を確認してください。作業を続けない場合は workerAbandon で委任を解除できます。");
            } else if out["state"] == "starting" {
                out["next"] = json!("起動待ちです。再送せず workerShow で状態を確認してください。");
            } else if out["state"]=="failed" {
                out["next"]=json!("workerShow で失敗した段階と作業場所を確認し、同じ仕事には retryOf を指定してください。");
                if out["lastError"].is_null() { out["lastError"]=d["summary"].clone(); }
                if out["failedStage"].is_null() {
                    out["failedStage"]=json!(if matches!(out["setup"].s("state"),"failed"|"spawn_failed") {"setup"} else {"agent_starting"});
                }
            }
        }
        "orchestration.workerAbandon"
        | "orchestration.workerStop"
        | "orchestration.workerDockStop"
        | "orchestration.workerRelease"
        | "orchestration.workerRetain" => lifecycle(db, op, p, out)?,
        _ => (),
    }
    Ok(())
}

fn dispatch(db: &Store, p: &V) -> Result<V> {
    db.one("SELECT d.*,i.run,i.parent_task,c.cwd,c.address,c.title,c.agent,c.model,c.closed,c.token,
      (EXISTS(SELECT 1 FROM questions WHERE origin=d.worker AND answer IS NULL AND canceled=0)
        OR EXISTS(SELECT 1 FROM messages WHERE mail_dispatch=d.id AND role='peer' AND purpose='question' AND outcome='')) AS pending_input,
      (EXISTS(SELECT 1 FROM approvals WHERE chat=d.worker AND state='open')
        OR EXISTS(SELECT 1 FROM gates WHERE task=i.id AND answer IS NULL)) AS pending_approval,
      coalesce(json_extract(d.start_facts,'$.creatorDispatchId'),
          (SELECT id FROM dispatches creator WHERE creator.worker=d.parent AND creator.id<d.id ORDER BY id DESC LIMIT 1)) AS creator
      FROM dispatches d JOIN items i ON i.id=d.item LEFT JOIN chats c ON c.id=d.worker WHERE (?1 IS NULL OR d.id=?1) AND (?2 IS NULL OR d.worker=?2) ORDER BY d.id DESC LIMIT 1",
      params![p["id"],p["worker"]])
}
fn residual(d: &V) -> V {
    // The durable stage retains resources created by this attempt, including
    // its original terminal after delivery. Never take ownership of a reused pane.
    let effects = start_effects(d, false);
    if effects.is_empty() && !d.s("branch").is_empty() && d["worktree"].is_string() {
        return json!([{"kind":"worktree","path":d["worktree"],"branch":d["branch"]}]);
    }
    V::Array(
        effects
            .into_iter()
            .filter(|e| {
                e.s("action").starts_with("created") || e["action"] == "reused_agent_terminal"
            })
            .collect(),
    )
}
fn archive(db: &Store, d: &V) -> Result<V> {
    if d["worker"].is_string() && dock::has_archive(db, d)? {
        return Ok(json!({"source":"transcript","status":"captured"}));
    }
    Ok(V::Null)
}
fn lifecycle(db: &Store, op: &str, p: &V, out: &mut V) -> Result<()> {
    let d = dispatch(db, p)?;
    let state = dock::worker_state(&d);
    out["dispatchId"] = id(&d["id"]);
    out["state"] = json!(state);
    if out["processAction"].is_null() {
        out["processAction"] = json!("none");
    }
    if op.ends_with("Abandon") {
        let prior = out.yes("alreadySettled");
        out["alreadySettled"] = json!(prior);
        out["stale"] = json!(
            out.yes("stale")
                || db.has(
                    "SELECT 1 FROM dispatches WHERE item=? AND id>?",
                    params![d["item"], d["id"]]
                )?
        );
        out["warning"] = json!(if state != "abandoned" {
            "この委任は終了しています。端末とプロセスはそのままです。"
        } else if d["worker"].is_null() {
            "委任を解除しました。相手の端末は停止しません。"
        } else {
            "委任を解除しました。端末やエージェントが動き続ける場合があります。"
        });
        out["residualResources"] = residual(&d);
        if d["address"].is_string() && state == "abandoned" {
            out["agentTerminalHandle"] = d["address"].clone();
        }
    } else if op.ends_with("Stop") {
        if out["alreadySettled"].is_null() {
            out["alreadySettled"] = json!(false);
        }
        if out["errors"].is_array() {
            out["stopped"] = json!(false);
            out["state"] = json!("stop_unknown");
            out["processAction"] = json!("none");
            out["lastError"] = out["errors"][0].clone();
        }
    } else {
        if op.ends_with("Release") && out["errors"].is_array() {
            out["released"] = json!(false);
        }
        out["archive"] = if d["ended"].is_null() {
            V::Null
        } else {
            archive(db, &d)?
        };
        if op.ends_with("Retain") {
            out["reason"] = json!("user_requested");
        }
        out["state"] = json!(if op.ends_with("Retain") {
            "retained"
        } else if out.yes("alreadyReleased") {
            "already_released"
        } else if out["errors"].is_array() {
            "release_unknown"
        } else {
            "released"
        });
    }
    Ok(())
}
// Reconstruct only confirmed effects. The live chat's address can change
// after an hc restart. Never substitute a new terminal for the launch handle.
fn start_effects(d: &V, accepted: bool) -> Vec<V> {
    let Some(facts) = serde_json::from_str::<V>(d.s("start_facts")).ok() else {
        return vec![];
    };
    let mut effects = vec![];
    if d["worktree"].is_string() {
        let mut worktree = json!({"kind":"worktree","id":d["worktree"],"path":d["worktree"],"action":if d.s("branch").is_empty(){"reused"}else{"created"}});
        if !d.s("branch").is_empty() {
            worktree["branch"] = d["branch"].clone();
        }
        effects.push(worktree);
    }
    if let Some(setup) = facts["setup"].as_str() {
        effects.push(json!({"kind":"setup","action":setup,"state":setup}));
    }
    if let Some(handle) = facts["terminal"].as_str() {
        effects.push(json!({"kind":"terminal","role":"agent","action":if facts.yes("reused"){"reused"}else{"created"},"id":handle,"handle":handle,"sessionId":d["worker"],"surface":"background"}));
        // Late observation makes a worker ready without inventing a
        // dispatch_input receipt in the already returned launch effects.
        if accepted && facts.n("unknown") == 0 {
            effects.push(
                json!({"kind":"dispatch_input","role":"agent","id":handle,"state":"accepted"}),
            );
        }
    }
    effects
}
fn show(db: &Store, p: &V, out: &mut V) -> Result<()> {
    let before = dispatch(db,p)?;
    ensure!(before["worker"].is_null() ||
        (before["id"] == out["dispatchId"] && before["parent"] == out["parent"]),
        "Worker の委任が変わりました。もう一度取得してください");
    let observed = if before["worker"].is_null() {
        Ok(None)
    } else {
        runtime::live_terminal(&db.chat(before.s("worker"))?)
    };
    // Observation can outlive a move, restart or new assignment.
    let d = dispatch(db,p)?;
    ensure!(["id","worker","parent","token","address","item"].iter().all(|k| before[k]==d[k]),
        "Worker の接続が変わりました。もう一度取得してください");
    let context = d["worker"].is_null();
    let created = time(&d["created"])?;
    let completed = time(&d["ended"])?;
    let state = if context {
        "unsupervised"
    } else {
        dock::worker_state(&d)
    };
    let failed = matches!(d.s("state"), "failed" | "abandoned" | "quota");
    let facts = serde_json::from_str::<V>(d.s("start_facts")).unwrap_or_default();
    let failure = if matches!(state,"stop_unknown"|"release_unknown") {
        facts["closeError"].clone()
    } else if state=="abandoned" && facts["closeError"].is_string() {
        json!(format!("{}　{}",facts.s("closeError"),d.s("summary")))
    } else if state == "start_unknown" && d["state"] == "running" {
        json!(workers::UNCONFIRMED)
    } else if failed || state == "start_unknown" {
        d["summary"].clone()
    } else {
        V::Null
    };
    let status = fleet::status(&d);
    let assignee = if context {
        d["recipient"].clone()
    } else {
        d["address"].clone()
    };
    let term_status = match &observed {
        Ok(Some(_)) => "live",
        Ok(None) if !assignee.is_null() => "identity_changed",
        Ok(None) => "missing",
        Err(_) => "unavailable",
    };
    let exact = term_status == "live";
    let mut terminal = observed.ok().flatten().unwrap_or_default();
    if let Some(t) = terminal.as_object_mut() {
        t.remove("labels");
        t.remove("env");
        t.remove("command");
    }
    out["terminal"] = terminal;
    out["observation"] = json!({"status":term_status,"exactWorker":exact,"addressable":exact});
    out["dispatch"] = json!({"id":id(&d["id"]),"runId":run_id(&d),"taskId":id(&d["item"]),"task_id":id(&d["item"]),
        "contractVersion":1,"assigneeHandle":assignee,"assigneePaneKey":d["address"],"processIncarnation":null,
        "capabilityRevokedAt":completed,"retryOfDispatchId":id(&d["retry_of"]),"creatorDispatchId":id(&d["creator"]),"followUpOf":id(&d["follow_up_of"]),
        "hostScope":{"kind":"local","hostId":"local"},"status":status,"failureCount":d.n("failure_count"),"lastFailure":failure,"terminationReason":fleet::termination(&d),
        "depth":d["depth"],"dispatchedAt":created,"completedAt":completed,"createdAt":created,
        "lastHeartbeatAt":time(&d["last_heartbeat"])?,"progressNote":d["progress_note"],"progressUpdatedAt":time(&d["progress_updated"])?});
    let mut worker = if context {
        json!({})
    } else {
        out["worker"].take()
    };
    let setup = out["setup"]["state"].as_str().unwrap_or("not_applicable");
    let stage = if context {
        "context_only"
    } else if state == "stop_unknown" {
        "stop_requested"
    } else if state == "start_unknown" {
        "dispatch_input"
    } else if state == "starting" {
        "agent_starting"
    } else if completed.is_string() {
        "settled"
    } else if d["ready"].is_number() {
        "input_accepted"
    } else if exact {
        "ready"
    } else {
        "starting"
    };
    let options = if context {
        json!({})
    } else if facts["options"].is_object() {
        facts["options"].clone()
    } else {
        json!({"name":d["title"],"agent":d["agent"],"model":d["model"]})
    };
    let mut fields = json!({"dispatchId":id(&d["id"]),"runtimeEpoch":null,"state":state,"stage":stage,"worktreeId":d["worktree"],
        "agentTerminalHandle":assignee,"setupState":setup,"effects":start_effects(&d,d["ready"].is_number()),"residualResources":residual(&d),
        "startOptions":options,
        "lastError":failure,"createdAt":created,"updatedAt":time(&json!(d.n("ended").max(d.n("progress_updated")).max(d.n("created"))))?});
    worker
        .as_object_mut()
        .context("Worker の情報がありません")?
        .append(fields.as_object_mut().unwrap());
    out["worker"] = worker;
    out["terminalResource"] = fleet::resource(db, &d, out.s("terminalState"))?;
    out["projection"] = if context {
        V::Null
    } else {
        fleet::projection(
            &d,
            out.s("terminalState"),
            term_status,
            &out["terminalResource"],
        )?
    };
    out["autoReleaseAt"] = time(&d["release_at"])?;
    out["coordinatedFrom"] = V::Null;
    out["handedOnTo"] = V::Null;
    Ok(())
}

fn message(m: &V) -> Result<V> {
    let addr = |key: &str| format!("orca_session_id:{}", m.s(key));
    let sender = if matches!(m.s("purpose"), "item" | "reassign") {
        "orca:items".to_owned()
    } else {
        addr("source")
    };
    let kind = if m["mail_type"].is_string() {
        m.s("mail_type")
    } else if m["purpose"] == "question" {
        "question"
    } else if m["role"] == "report" {
        "worker_done"
    } else {
        "status"
    };
    // Pod delivers to chats, without a terminal pointer. Message rows have a
    // durable, monotonically increasing local sequence.
    let run = if m["mail_run"].is_null() {
        json!("run_unbound")
    } else {
        id(&m["mail_run"])
    };
    let mut view = json!({"id":id(&m["id"]),"localId":m["id"],"run_id":run,"from_handle":sender,"to_handle":if m["mailbox"].is_string(){m.s("mailbox").to_owned()}else{addr("chat")},
        "sequence":m["id"],"delivery_contract":"current_delivery","sender_pane_key":null,
        "whole_offer_operation_id":null,"pointer_enter_pending":0,"pointer_pty_id":null,"pointer_process_incarnation":null,
        "subject":m.s("mail_subject"),"body":m["mail_body"].as_str().unwrap_or(m.s("body")),
        "type":kind,"priority":m["mail_priority"].as_str().unwrap_or("normal"),
        "thread_id":m["mail_thread"],"threadId":m["mail_thread"],"payload":m["mail_payload"],
        "created_at":time(&m["created"])?,"delivered_at":time(&m["finished"])?});
    if let Some(reply)=m["reply_to"].as_i64().filter(|_|matches!(m.s("role"),"answer"|"failure"|"notice") || m["purpose"]=="peer-reply"){
        view["reply_to"]=json!(reply.to_string());
        view["replyTo"]=view["reply_to"].clone();
    }
    if m["card"].as_str().and_then(|s|serde_json::from_str::<V>(s).ok()).is_some_and(|c|c.yes("correction")){
        view["correction"]=json!(true);
    }
    for key in [
        "options",
        "read",
        "unread",
        "dispatchId",
        "runId",
        "question_status",
        "question_told",
        "source",
        "chat",
        "role",
        "purpose",
        "outcome",
        "delivery",
    ] {
        if let Some(x) = m.get(key) {
            view[key] = x.clone();
        }
    }
    Ok(view)
}
fn mailbox(db: &Store, op: &str, out: &mut V) -> Result<()> {
    match op {
        "orchestration.check"|"orchestration.inbox"=>{
            for m in out["messages"].as_array_mut().into_iter().flatten(){*m=message(m)?;}
        }
        "orchestration.reply" if !out["message"].is_object()=>{
            if let Some(row)=db.rows("SELECT * FROM messages WHERE reply_to=? AND (role IN ('answer','failure') OR role='outgoing' AND purpose='peer-reply') ORDER BY id DESC LIMIT 1",params![out["answered"]])?.pop(){
                out["message"]=message(&row)?;
            }
        }
        "orchestration.send" if out["message"].is_number()=>{
            let mut list=vec![];
            let ids=out["messages"].as_array().cloned().unwrap_or_else(||vec![out["message"].clone()]);
            for key in &ids{
                let row=db.one("SELECT * FROM messages WHERE id=?",params![key])?;
                list.push(message(&row)?);
            }
            out["messageIds"]=json!(ids);
            out["messageId"]=id(&out["message"]);
            out["message"]=list.first().cloned().unwrap_or_default();
            out["messages"]=json!(list);
            if out["recipients"].is_array(){
                out["recipientIds"]=out["recipients"].take();
                out["recipients"]=json!(list.len());
            }
        }
        _=>()
    }
    Ok(())
}
