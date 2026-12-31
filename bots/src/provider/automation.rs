// Claude's result can precede the end of tools started by this automation.
// Never count a task just because it is running in the same conversation.
use super::*;
use std::collections::{HashMap, HashSet};

const MAX_TASKS: usize = 4096;
const LIMIT_MS: i64 = 30 * 60 * 1000;

#[derive(Default)]
pub(crate) struct Tasks {
    settled: bool,
    calls: HashSet<String>,
    running: HashMap<String, (String, bool)>,
    ended: HashSet<(String, String)>,
}

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.encode_utf16().count() <= 512
}

impl Tasks {
    pub(super) fn pending(&self) -> bool {
        !self.running.is_empty()
    }

    pub(crate) fn check(awake_ms: i64) -> Result<()> {
        ensure!(
            awake_ms < LIMIT_MS,
            "自動化の背景作業が30分以内に完了しなかったため結果を送信しませんでした"
        );
        Ok(())
    }

    pub(super) fn observe(&mut self, frame: &V, session: &str) -> Result<()> {
        if session.is_empty() || frame.get("session_id").is_some() && frame["session_id"] != session
        {
            return Ok(());
        }
        if frame["type"] == "result" {
            self.settled = true;
        }
        if frame["type"] == "assistant" && !self.settled {
            for part in frame["message"]["content"].as_array().into_iter().flatten() {
                if part["type"] == "tool_use" && identifier(part.s("id")) {
                    self.calls.insert(part.s("id").to_owned());
                    ensure!(
                        self.calls.len() <= MAX_TASKS,
                        "自動化のツール呼び出しが多すぎます"
                    );
                }
            }
            return Ok(());
        }
        if frame["type"] != "system" {
            return Ok(());
        }
        let id = frame.s("task_id");
        if !identifier(id) {
            return Ok(());
        }
        let call = frame["tool_use_id"]
            .as_str()
            .filter(|id| identifier(id))
            .or_else(|| {
                frame["patch"]["tool_use_id"]
                    .as_str()
                    .filter(|id| identifier(id))
            })
            .unwrap_or("");
        if frame["subtype"] == "task_started"
            && (frame.yes("ambient") || frame.yes("skip_transcript"))
        {
            if self.calls.contains(call) {
                self.ended.insert((id.into(), call.into()));
                ensure!(
                    self.running.len() + self.ended.len() <= MAX_TASKS,
                    "自動化の背景作業が多すぎます"
                );
            }
            return Ok(());
        }
        let subtype = frame.s("subtype");
        let state = if subtype == "task_updated" {
            frame["patch"].s("status")
        } else {
            frame.s("status")
        };
        let finished = matches!(state, "completed" | "failed" | "killed" | "stopped");
        if subtype == "task_notification" || subtype == "task_updated" && finished {
            if let Some((owner, needs_notification)) = self.running.get(id) {
                if !call.is_empty() && owner != call {
                    return Ok(());
                }
                if *needs_notification && subtype != "task_notification" {
                    return Ok(());
                }
                self.ended.insert((id.into(), owner.clone()));
                self.running.remove(id);
            } else if self.calls.contains(call) {
                self.ended.insert((id.into(), call.into()));
            }
        } else if (subtype == "task_started"
            || subtype == "task_updated" && matches!(state, "running" | "pending" | "paused"))
            && self.calls.contains(call)
            && !self.ended.contains(&(id.into(), call.into()))
        {
            let info = if subtype == "task_updated" {
                &frame["patch"]
            } else {
                frame
            };
            let agent = matches!(
                info.s("task_type"),
                "local_agent" | "local_subagent" | "subagent" | "teammate"
            );
            let notification = agent && info.yes("is_backgrounded")
                || self
                    .running
                    .get(id)
                    .is_some_and(|(owner, wait)| owner == call && *wait);
            self.running.insert(id.into(), (call.into(), notification));
        }
        ensure!(
            self.running.len() + self.ended.len() <= MAX_TASKS,
            "自動化の背景作業が多すぎます"
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn claude_task_lifetime() -> Result<()> {
    let mut tasks = Tasks::default();
    let start =
        json!({"type":"system","subtype":"task_started","task_id":"A","tool_use_id":"call"});
    let end = json!({"type":"system","subtype":"task_notification","task_id":"A","status":"completed","tool_use_id":"call"});
    tasks.observe(&start, "sid")?;
    assert!(!tasks.pending());
    tasks.observe(
        &json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"call"}]}}),
        "sid",
    )?;
    tasks.observe(&start, "sid")?;
    tasks.observe(&json!({"type":"result","result":"done"}), "sid")?;
    let mut stale = end.clone();
    stale["session_id"] = json!("other");
    tasks.observe(&stale, "sid")?;
    stale["session_id"] = json!("sid");
    stale["tool_use_id"] = json!("unrelated");
    tasks.observe(&stale, "sid")?;
    assert!(tasks.pending());
    tasks.observe(&json!({"type":"system","subtype":"task_updated","task_id":"A","patch":{"tool_use_id":"other","status":"completed"}}), "sid")?;
    assert!(tasks.pending());
    Tasks::check(LIMIT_MS - 1)?;
    assert!(Tasks::check(LIMIT_MS).is_err());
    tasks.observe(
        &json!({"type":"system","subtype":"task_notification","task_id":"A"}),
        "sid",
    )?;
    tasks.observe(&start, "sid")?;
    assert!(!tasks.pending());
    tasks.observe(&json!({"type":"system","subtype":"task_started","tool_use_id":"call","task_id":"B","ambient":true}), "sid")?;
    tasks.observe(
        &json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"new"}]}}),
        "sid",
    )?;
    tasks.observe(
        &json!({"type":"system","subtype":"task_started","tool_use_id":"new","task_id":"C"}),
        "sid",
    )?;
    tasks.observe(&json!({"type":"system","subtype":"task_updated","task_id":"B","patch":{"tool_use_id":"call","status":"running"}}),"sid")?;
    assert!(!tasks.pending());
    tasks.observe(&json!({"type":"system","subtype":"task_started","task_id":"D","tool_use_id":"call","task_type":"local_agent","is_backgrounded":true}),"sid")?;
    tasks.observe(&json!({"type":"system","subtype":"task_updated","task_id":"D","tool_use_id":"call","patch":{"status":"completed"}}),"sid")?;
    assert!(tasks.pending());
    tasks.observe(&json!({"type":"system","subtype":"task_notification","task_id":"D","tool_use_id":"","patch":{"tool_use_id":"other"}}),"sid")?;
    assert!(tasks.pending());
    tasks.observe(
        &json!({"type":"system","subtype":"task_notification","task_id":"D","tool_use_id":"call"}),
        "sid",
    )?;
    assert!(!tasks.pending());
    Ok(())
}
