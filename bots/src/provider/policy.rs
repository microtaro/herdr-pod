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

pub(super) fn set_codex_mode(args: &mut V, mode: Option<&str>) -> Result<()> {
    if let Some(mode) = mode {
        ensure!(matches!(mode,"plan"|"default")
            && !args["collaborationMode"]["settings"].s("model").trim().is_empty(),
            "Codex の計画モードに必要なモデルを確認できません");
        args["collaborationMode"]["mode"] = json!(mode);
    }
    Ok(())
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
fn composer_plan_codex_preserves_policy_and_effort() -> Result<()> {
    let mut args=codex_turn("ask","known",&V::Null,"",&json!({"model":"known","effort":"medium"}));
    let mut wanted=args.clone();
    wanted["collaborationMode"]["mode"]=json!("plan");
    set_codex_mode(&mut args,Some("plan"))?;
    assert_eq!(args,wanted);
    set_codex_mode(&mut args,Some("default"))?;
    assert_eq!(args["collaborationMode"]["mode"],"default");
    assert!(set_codex_mode(&mut args,Some("full-access")).is_err());
    let mut empty=codex_turn("ask","",&V::Null,"",&V::Null);
    assert!(set_codex_mode(&mut empty,Some("plan")).is_err());
    Ok(())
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

// Report a denial only. The runtime RPC is also available to CLI clients
// and cannot attest that a request came from a person in this desktop.
pub(super) fn codex_denial(p:&V)->Option<(String,String)> {
    let action=&p["action"];
    if p["review"]["status"]!="denied" || !action.is_object() {
        return None;
    }
    static PRIVATE:std::sync::LazyLock<regex::Regex>=std::sync::LazyLock::new(||
        regex::Regex::new(r"(?i)token|password|passwd|secret|bearer|credential|authoriz|api[-_ ]?key|private[-_ ]?key|://|--|パスワード|トークン|秘密鍵").unwrap());
    let describe=|value:&str, fallback:&str|{
        let value=value.trim();
        if value.is_empty() || value.chars().any(char::is_control) || look::sensitive(value) || PRIVATE.is_match(value) {
            fallback.to_owned()
        } else {
            cut(value,320)
        }
    };
    let summary=match action.s("type") {
        "command"=>"コマンド".into(),
        "execve"=>"プログラムの実行".into(),
        "writeStdin"=>"端末への入力".into(),
        "applyPatch"=>format!("ファイルの変更（{}件）",action["files"].as_array().map_or(0,Vec::len)),
        "networkAccess"=>"ネットワークへの接続".into(),
        "mcpToolCall"=>"MCP ツール".into(),
        "requestPermissions"=>"権限の要求".into(),
        _=>"操作".into(),
    };
    let reason=describe(p["review"].s("rationale"),"");
    let mut notice=format!("Codex の自動審査が拒否しました。\n{summary}");
    if !reason.is_empty(){notice.push('\n');notice.push_str(&reason);}
    let key=if p.s("reviewId").trim().is_empty(){hash(&p.to_string())}else{hash(p.s("reviewId"))};
    Some((key,notice))
}

#[cfg(test)]
#[test]
fn codex_review_notice_only() {
    let mut p=json!({"reviewId":"a","action":{"type":"command","command":"report --token=abc123"},
        "review":{"status":"denied","rationale":"Authorization: Bearer sampletoken"}});
    let (id,text)=codex_denial(&p).unwrap();
    assert!(!text.contains("abc123") && !text.contains("sampletoken"));
    for flag in ["--token", "--password", "-H Authorization:", "access_token", "api key"] {
        p["action"]["command"]=json!(format!("report {flag} example-secret-value"));
        p["review"]["rationale"]=json!(format!("{flag} abc123"));
        let (_,notice)=codex_denial(&p).unwrap();
        assert!(!notice.contains("example-secret-value") && !notice.contains("abc123"));
    }
    p["action"]=json!({"type":"applyPatch","files":["private"]});
    let (same,text)=codex_denial(&p).unwrap();
    assert_eq!(same,id);
    assert!(text.contains("1件") && !text.contains("private"));
    p["review"]["status"]=json!("approved");
    assert!(codex_denial(&p).is_none());
}
