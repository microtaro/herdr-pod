use super::*;

pub(super) fn codex_report(report: &V, previous: &V) -> V {
    let mut options = json!({"model":report["model"],"effort":report["reasoningEffort"]});
    if !previous.s("model").is_empty() {
        options["model"] = previous["model"].clone();
    }
    // null is an explicit clear, not a request to restore a reported value.
    if previous.get("effort").is_some() {
        options["effort"] = previous["effort"].clone();
    }
    options
}
pub(super) fn codex_row<'a>(catalog: &'a [V], configured: &str, previous: &V) -> &'a V {
    let model = if configured.is_empty() {
        previous.s("model")
    } else {
        configured
    };
    catalog
        .iter()
        .find(|row| row["id"] == model)
        .unwrap_or(&V::Null)
}

// Approval settings are restated for a new turn. An unchanged Auto sandbox
// was acquired at thread start, with any managed roots and network policy.
// Never reconstruct it from directory names or unknown Windows defaults.
pub(super) fn codex_turn(mode: &str, model: &str, row: &V, chosen: &str, previous: &V) -> V {
    let mut args = json!({});
    if mode != "own" {
        let policy = codex_policy(mode);
        args["approvalPolicy"] = policy["approvalPolicy"].clone();
        if policy["approvalsReviewer"].is_string() {
            args["approvalsReviewer"] = policy["approvalsReviewer"].clone();
        }
        match policy.s("sandbox") {
            "read-only" => args["sandboxPolicy"] = json!({"type":"readOnly"}),
            "danger-full-access" => args["sandboxPolicy"] = json!({"type":"dangerFullAccess"}),
            _ => {}
        }
    }
    let model = if model.is_empty() {
        previous.s("model")
    } else {
        model
    };
    let effort = if !chosen.is_empty() {
        models::codex_effort(row, chosen)
    } else {
        previous["effort"]
            .as_str()
            .filter(|s| !s.is_empty())
            .and_then(|effort| {
                if effort == "none" || previous.s("model").is_empty() || previous["model"] == model
                {
                    return Some(effort);
                }
                let Some(levels) = row["efforts"].as_array().filter(|a| !a.is_empty()) else {
                    return Some(effort);
                };
                if levels.iter().any(|level| level == effort) {
                    Some(effort)
                } else {
                    row["defaultEffort"]
                        .as_str()
                        .filter(|value| levels.iter().any(|level| level == *value))
                }
            })
    };
    if !model.is_empty() {
        args["model"] = json!(model);
        args["collaborationMode"] = json!({"mode":"default","settings":{"model":model,"reasoning_effort":effort,"developer_instructions":null}});
    }
    if let Some(effort) = effort {
        args["effort"] = json!(effort);
    }
    args
}

pub(super) fn claude_fallback(frame: &V, chosen: &str) -> Option<V> {
    if frame["type"] != "system"
        || frame["subtype"] != "model_refusal_fallback"
        || frame["scope"] == "local"
        || frame["parent_tool_use_id"].is_string()
    {
        return None;
    }
    let reported = frame.field("original_model", 300).ok()?;
    let applied = frame.field("fallback_model", 300).ok()?;
    if applied == chosen || applied.starts_with('-') || applied.contains(char::is_control) {
        return None;
    }
    Some(json!({"replaced":if chosen.is_empty(){reported}else{chosen},"model":applied}))
}

#[test]
fn permissions_and_effective_effort() {
    let catalog = [
        json!({"id":"a","efforts":["low"]}),
        json!({"id":"b","efforts":["high"]}),
    ];
    let report = json!({"model":"a","reasoningEffort":"low"});
    let options = codex_report(&report, &V::Null);
    let row = codex_row(&catalog, "b", &options);
    assert_eq!(row["id"], "b");
    for explicit in ["low", ""] {
        let sent = codex_turn("ask", "b", row, explicit, &options);
        assert!(sent.get("effort").is_none());
        let next = codex_report(&report, &json!({"model":"b","effort":sent["effort"]}));
        assert_eq!(next["model"], "b");
        assert!(
            codex_turn("ask", "", row, "", &next)
                .get("effort")
                .is_none()
        );
    }
    let row = json!({"efforts":["low","medium"],"defaultEffort":"medium"});
    let previous = json!({"model":"a","effort":"high"});
    let ask = codex_turn("ask", "b", &row, "", &previous);
    assert_eq!(ask["sandboxPolicy"]["type"], "readOnly");
    assert_eq!(ask["approvalsReviewer"], "user");
    assert_eq!(ask["effort"], "medium");
    assert_eq!(
        codex_turn("auto", "b", &row, "", &previous)["approvalsReviewer"],
        "auto_review"
    );
    assert_eq!(
        codex_turn("full-access", "b", &row, "", &previous)["sandboxPolicy"]["type"],
        "dangerFullAccess"
    );
    assert_eq!(
        codex_turn("own", "a", &row, "", &previous)["effort"],
        "high"
    );
    assert!(
        codex_turn("own", "a", &row, "", &previous)
            .get("approvalPolicy")
            .is_none()
    );
    let clear = codex_turn("read", "b", &json!({"efforts":["high"]}), "low", &previous);
    assert_eq!(clear["approvalPolicy"], "never");
    assert!(clear.get("effort").is_none());
    assert_eq!(
        clear["collaborationMode"]["settings"]["reasoning_effort"],
        V::Null
    );
    let mut v = json!({"type":"system","subtype":"model_refusal_fallback","scope":"session","original_model":"x","fallback_model":"y"});
    assert_eq!(claude_fallback(&v, "alias").unwrap()["replaced"], "alias");
    assert!(claude_fallback(&v, "y").is_none());
    v["scope"] = json!("local");
    assert!(claude_fallback(&v, "alias").is_none());
}
