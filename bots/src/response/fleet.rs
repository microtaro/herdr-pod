//! A finished task and an exited terminal are independent facts. Treat an
//! unreachable host or another occupant at the same address as unverified.
use super::*;

pub(super) fn termination(d: &V) -> V {
    if d["state"] == "failed" {
        match d.s("exit_reason") {
            "operator_close" | "exited" | "signaled" => return d["exit_reason"].clone(),
            "killed" => return json!("signaled"),
            _ => {}
        }
    }
    match d.s("state") {
        "stopped" | "canceled" => json!("operator_close"),
        "failed" | "abandoned" | "quota" => json!("unknown"),
        _ => V::Null,
    }
}
pub(super) fn status(d: &V) -> &'static str {
    if workers::circuit_broken(d) {
        return "circuit_broken";
    }
    match dock::worker_state(d) {
        "failed" | "stopped" | "abandoned" => "failed",
        "succeeded" => "completed",
        "starting" | "start_unknown" => "pending",
        _ if d["ended"].is_null() => "dispatched",
        _ => "completed",
    }
}
pub(super) fn resource(db: &Store, d: &V, terminal: &str) -> Result<V> {
    if d["worker"].is_null() {
        return Ok(V::Null);
    }
    // The chat is addressable for transcript reads even after hc exits.
    let handle = d["address"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("orca_session_id:{}", d.s("worker")));
    let key = id(&d["id"]);
    let released = terminal == "released";
    let saved = archive(db, d)?;
    Ok(json!({
        "id":d["worker"],"ownershipState":if released{"released"}else{"owned"},
        "releaseState":if released{"released"}else if d.yes("kept"){"retained"}else{"not_requested"},"retainedReason":if !released&&d.yes("kept"){Some("user_kept")}else{None},
        "terminalHandle":handle,"worktreeId":d["worktree"],"endpointId":null,"endpointIncarnation":null,
        "originDispatchId":key,"ownerDispatchId":key,"priorOwnerDispatchIds":[],
        "releaseRequestedAt":null,"releaseCompletedAt":if released{time(&d["ended"])?}else{V::Null},
        "releaseError":null,"recoveryAttemptCount":0,"lastRecoveryAt":null,
        "autoReleaseAt":time(&d["release_at"])?,
        "archive":{"source":saved["source"],"status":saved["status"]}
    }))
}
fn liveness(d: &V, terminal: &str, observation: &str) -> V {
    if d["worker"].is_null() && status(d) != "dispatched" {
        json!({"verdict":"unverifiable","reason":"unsupervised_settled"})
    } else if terminal == "released" {
        json!({"verdict":"exited","source":"resource_release"})
    } else if dock::worker_state(d) == "stopped" {
        json!({"verdict":"exited","source":"worker_stop"})
    } else {
        match observation {
            "live" => json!({"verdict":"live","source":"execution_host","observedAt":now()}),
            "exited" => json!({"verdict":"exited","source":"execution_host"}),
            "unavailable" => json!({"verdict":"unverifiable","reason":"host_unavailable"}),
            _ => json!({"verdict":"unverifiable","reason":"missing_status"}),
        }
    }
}
fn next_action(d: &V, terminal: &str, verdict: &str, pending: bool) -> V {
    let (action, command) = match terminal {
        "released" => ("none", ""),
        _ if d["release_at"].is_number() => ("none", ""),
        "reclaimable" => ("release", "worker-release"),
        _ if !d["ended"].is_null() && d["worker"].is_string() && !d.yes("kept") => {
            ("release", "worker-release")
        }
        _ if !d["ended"].is_null() => ("none", ""),
        _ if pending => ("inspect", "worker-show"),
        _ if verdict == "exited" => ("recover", "worker-read"),
        _ => ("none", ""),
    };
    let argv = if command.is_empty() {
        json!([])
    } else {
        json!(["orchestration", command, "--dispatch", id(&d["id"])])
    };
    json!({"kind":action,"argv":argv})
}
pub(super) fn projection(d: &V, terminal: &str, observation: &str, r: &V) -> Result<V> {
    let state = if d["worker"].is_null() {
        "unsupervised"
    } else {
        dock::worker_state(d)
    };
    let key = id(&d["id"]);
    let live = liveness(d, terminal, observation);
    let fresh = live["verdict"] == "live";
    let outcome = match state {
        "stopped" | "succeeded" | "failed" => state,
        "abandoned" => "failed",
        "unsupervised" if status(d) == "completed" => "succeeded",
        "unsupervised" if status(d) == "failed" => "failed",
        _ => "in_progress",
    };
    let mut categories = vec![];
    let input = d.yes("pending_input");
    let approval = d.yes("pending_approval");
    if input {
        categories.push("input");
    }
    if approval {
        categories.push("approval");
    }
    if outcome == "failed" {
        categories.push("failure");
    }
    if state == "abandoned" || termination(d) == "operator_close" {
        categories.push("interruption");
    }
    if live["verdict"] == "unverifiable" && live["reason"] != "unsupervised_settled" {
        categories.push("unverifiable");
    }
    let requires_action = !categories.is_empty();
    if d["parent_task"].is_null() && outcome == "succeeded" {
        categories.push("root_completion");
    }
    let activity = if !fresh {
        "unknown"
    } else if input || approval || d["state"] == "waiting" {
        "waiting"
    } else if !d["ended"].is_null() {
        "done"
    } else {
        "working"
    };
    let projected_resource = if r.is_null() {
        json!({"state":"absent","reason":if state=="unsupervised"{"unsupervised"}else{"not_materialized"}})
    } else {
        json!({"state":r["ownershipState"],"id":r["id"],"ownerDispatchId":r["ownerDispatchId"],
            "releaseState":r["releaseState"],"terminalState":terminal})
    };
    let folder = d["worktree"]
        .as_str()
        .or_else(|| d["cwd"].as_str())
        .filter(|p| !p.is_empty());
    let mut v = json!({
        "id":key,"dispatchId":key,"taskId":id(&d["item"]),"runId":run_id(d),"role":"worker",
        "parent":if d["parent_task"].is_null(){V::Null}else{json!({"taskId":id(&d["parent_task"])})},
        "provider":if d["agent"].is_null(){V::Null}else{json!({"id":if d["agent"]=="agy"{"antigravity"}else{d.s("agent")},"model":d["model"]})},
        "host":{"kind":"local","id":"local"},"workspace":folder.map(|f|json!({"id":f,"kind":"folder_or_worktree"})),
        "stage":{"worker":state,"dispatch":status(d),"detail":d["progress_note"],"activity":activity},
        "outcome":outcome,"liveness":live,
        "evidence":{"durable":true,"liveStatus":if fresh{"fresh"}else{"unavailable"},
            "lastObservedAt":if fresh{&live["observedAt"]}else{&d["last_heartbeat"]}},
        "resource":projected_resource,
        "nextAction":next_action(d,terminal,live.s("verdict"),input||approval),
        "attention":{"categories":categories,"requiresAction":requires_action}
    });
    if d["release_at"].is_number() {
        v["autoReleaseAt"] = time(&d["release_at"])?;
    }
    Ok(v)
}
pub(super) fn list(db: &Store, out: &mut V) -> Result<()> {
    let Some(rows) = out["workers"].as_array_mut() else {
        return Ok(());
    };
    let observed = rows
        .iter()
        .any(|r| r["address"].is_string())
        .then(|| runtime::hc(&["ls"]));
    for row in rows {
        if row["server"].is_object() {
            continue;
        }
        let d = dispatch(db, &json!({"id":row["dispatchId"]}))?;
        let terminal = row.s("terminalState");
        let observed_status = match &observed {
            Some(Ok(page))
                if !d.s("address").is_empty()
                    && !d.s("token").is_empty()
                    && page["terminals"].as_array().into_iter().flatten().any(|t| {
                        t["address"] == d["address"]
                            && t["state"] == "live"
                            && t["labels"]["bots_chat"] == d["worker"]
                            && t["labels"]["bots_run"] == d["token"]
                    }) =>
            {
                "live"
            }
            Some(Err(_)) => "unavailable",
            _ => "missing",
        };
        let res = resource(db, &d, terminal)?;
        let view = projection(&d, terminal, observed_status, &res)?;
        row["resource"] = res;
        row["projection"] = view;
        row["dispatchId"] = id(&d["id"]);
        row["taskId"] = id(&d["item"]);
        row["runId"] = run_id(&d);
        row["workerState"] = row["projection"]["stage"]["worker"].clone();
        row["dispatchStatus"] = json!(status(&d));
        row["agentTerminalHandle"] = if d["worker"].is_null() {
            d["recipient"].clone()
        } else {
            row["resource"]["terminalHandle"].clone()
        };
        row["coordinatedFrom"] = V::Null;
    }
    Ok(())
}
