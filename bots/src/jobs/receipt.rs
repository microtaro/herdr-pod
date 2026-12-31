//! Project the immutable execution record, including its settings at dispatch time.
use super::*;

#[test]
fn refused_start() {
    for (phase, known, retry) in [
        ("", false, false),
        ("transport", true, true),
        ("refused", true, false),
    ] {
        let data = run(
            &json!({"status":"failed","dispatch_failure":phase,"error":"provider_write_failed"}),
            false,
        );
        assert_eq!(data.yes("notStarted"), known);
        assert_eq!(data.yes("retryableStartFailure"), retry);
        assert!(data.get("dispatch_failure").is_none());
    }
}
pub(super) fn status(state: &str, accepted: bool) -> &str {
    match state {
        "queued" if accepted => "dispatched",
        "queued" | "held" => "pending",
        "running" if !accepted => "dispatching",
        "running" => "dispatched",
        "canceled" | "stopped" | "failed" => "dispatch_failed",
        "sent" | "saved" => "completed",
        original => original,
    }
}
pub(super) fn run(row: &V, preview: bool) -> V {
    let spec: V = serde_json::from_str(row.s("spec")).unwrap_or_default();
    let def = definition(&spec).unwrap_or_default();
    let mut run = row.clone();
    let created = row.n("created");
    let status = status(row.s("status"), row["ack_at"].is_number());
    run["status"] = json!(status);
    for key in ["errorCode","occurrenceCount","lastOccurrenceAt","event","eventKeys","requestedBy","handledInTurn","outputUnavailableReason"]{
        if !spec[key].is_null(){run[key]=spec[key].clone();}
    }
    if status == "dispatch_failed"
        && row["status"] != "canceled"
        && matches!(row.s("dispatch_failure"), "transport" | "refused")
    {
        run["notStarted"] = json!(true);
        if row["dispatch_failure"] == "transport" {
            run["retryableStartFailure"] = json!(true);
        }
    }
    if row["status"] == "canceled" {
        run["error"] = json!("完了を確認する前に取り消しました");
        run["errorCode"] = json!("runCancelled");
        // A late chat reply still belongs to that chat. It cannot complete the
        // cancelled run or be exposed as the result of its completion watch.
        for key in ["outcome", "result", "result_id"] {
            run[key] = V::Null;
        }
        run["delivery"] = json!("canceled");
        if row["canceled_at"].is_number() {
            run["finished"] = row["canceled_at"].clone();
        }
    }
    run["id"] = json!(row.n("id").to_string());
    run["automationId"] = json!(row.n("job").to_string());
    let title = spec["title"].as_str().unwrap_or(row.s("job_title"));
    run["title"] = if let Some(n) = row["run_number"].as_i64() {
        run["runNumber"] = json!(n);
        json!(format!("{title} run {n}"))
    } else {
        json!(title)
    };
    run["runContext"] = def["runContext"].clone();
    run["sourceContext"] = def["sourceContext"].clone();
    run["workspaceDisplayName"] = def["workspaceDisplayName"].clone();
    if let Some(zone) = row["scheduled_zone"].as_str() {
        run["scheduledTimezone"] = json!(zone);
    }
    if let Some(source) = row["rerun_of"].as_i64() {
        let root = row["rerun_root"].as_i64().unwrap_or(source);
        run["rerun"] = json!({"sourceRunId":source.to_string(),"originalRunId":root.to_string()});
    }
    run["trigger"] = json!(if row["slot"].is_null() {
        "manual"
    } else if spec["event"].is_object() || spec["days"] == "event" {
        "event"
    } else {
        "scheduled"
    });
    run["scheduledFor"] = json!(row["scheduled_for"].as_i64().unwrap_or(created));
    run["createdAt"] = json!(created);
    run["startedAt"] = row["started"].clone();
    run["dispatchedAt"] = row["ack_at"].clone();
    if row["admitted_fingerprint"].is_string() {
        run["admission"]=json!({"chat":row["chat"],"message":row["message"],"fingerprint":row["admitted_fingerprint"]});
    }
    if row["ack_at"].is_number() {
        run["launchedAt"] = row["ack_at"].clone();
    }
    run["usage"] = usage::report(row, status);
    run["agentId"] = row["usage_agent"].clone();
    run["workspaceId"] = if spec.yes("handledInTurn"){spec["handledWorkspace"].clone()}
    else if def["workspaceMode"] == "new_per_run" {
        row["workspace_path"].clone()
    } else {
        def["workspaceId"].clone()
    };
    run["sessionKind"] = json!("chat");
    run["sessionId"] = row["chat"].clone();
    run["chatSessionId"] = row["chat"].clone();
    for field in [
        "terminalPaneKey",
        "terminalPtyId",
        "terminalSessionId",
        "outputSnapshot",
    ] {
        run[field] = V::Null;
    }
    if spec["outputUnavailableReason"]=="shared" || spec.yes("silent"){
        if spec.yes("silent"){run["silent"]=json!(true);}
        run["result"]=V::Null;run["result_id"]=V::Null;
    }else if let Some(value)=run["result"].as_str(){
        run["result"]=json!(silence::text(value));
    }
    if let Some(value) = run["result"].as_str() {
        let clipped = if preview {
            task_text::utf16_prefix(value, 8000).to_owned()
        } else { cut(value, 16000) };
        run["outputSnapshot"] = json!({"format":"plain_text","content":clipped,"truncated":clipped!=value,"capturedAt":row["finished"].as_i64().unwrap_or(created)});
    }
    if row.yes("waiting") && row["status"] != "canceled" {
        run["waiting"] =
            json!({"on":"permission","since":row["started"].as_i64().unwrap_or(created)});
    } else {
        run.as_object_mut().unwrap().remove("waiting");
    }
    if let Some(p) = run["precheckResult"].as_object_mut() {
        let ended = row["finished"].as_i64().unwrap_or(created);
        let duration = p.get("durationMs").and_then(V::as_i64).unwrap_or(0);
        for (k, v) in [
            ("stdoutTruncated", json!(false)),
            ("stderrTruncated", json!(false)),
            ("error", V::Null),
            ("command", json!(def["precheck"].s("command"))),
            ("startedAt", json!(ended - duration)),
            ("completedAt", json!(ended)),
        ] {
            p.entry(k).or_insert(v);
        }
    }
    let obj = run.as_object_mut().unwrap();
    for k in [
        "run_number",
        "rerun_root",
        "scheduled_zone",
        "dispatch_failure",
        "usage_record",
        "usage_agent",
        "ack_at",
        "admitted_fingerprint",
        "canceled_at",
        "spec",
        "job_title",
        "workspace_path",
        "precheck",
    ] {
        obj.remove(k);
    }
    if preview {
        for k in ["prompt", "result", "error"] {
            if let Some(s) = run[k].as_str() {
                run[k] = json!(cut(s, 1000));
            }
        }
    }
    run
}
