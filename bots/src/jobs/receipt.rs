//! Project the immutable execution record, including its settings at dispatch time.
use super::*;

pub(super) fn run(row: &V, preview: bool) -> V {
    let spec: V = serde_json::from_str(row.s("spec")).unwrap_or_default();
    let def = definition(&spec).unwrap_or_default();
    let mut run = row.clone();
    let created = row.n("created");
    let status = match row.s("status") {
        "queued" | "held" => "pending",
        "running" if row["started"].is_null() => "dispatching",
        "running" => "dispatched",
        "canceled" | "stopped" | "failed" => "dispatch_failed",
        "sent" | "saved" => "completed",
        original => original,
    };
    run["status"] = json!(status);
    if row["status"] == "canceled" {
        run["error"] = json!("完了を確認する前に取り消しました");
    }
    run["id"] = json!(row.n("id").to_string());
    run["automationId"] = json!(row.n("job").to_string());
    run["title"] = json!(spec["title"].as_str().unwrap_or(row.s("job_title")));
    run["trigger"] = json!(if row["slot"].is_null() {
        "manual"
    } else if spec["days"] == "event" {
        "event"
    } else {
        "scheduled"
    });
    run["scheduledFor"] = json!(row["scheduled_for"].as_i64().unwrap_or(created));
    run["createdAt"] = json!(created);
    run["startedAt"] = row["started"].clone();
    run["dispatchedAt"] = row["started"].clone();
    run["workspaceId"] = if def["workspaceMode"] == "new_per_run" {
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
        "usage",
        "outputSnapshot",
    ] {
        run[field] = V::Null;
    }
    if let Some(value) = row["result"].as_str() {
        let clipped = cut(value, if preview { 1000 } else { 16000 });
        run["outputSnapshot"] = json!({"format":"plain_text","content":clipped,"truncated":clipped!=value,"capturedAt":row["finished"].as_i64().unwrap_or(created)});
    }
    if row.yes("waiting") {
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
    for k in ["spec", "job_title", "workspace_path", "precheck"] {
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
