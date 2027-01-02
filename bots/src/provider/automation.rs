// Claude's result can precede the end of tools started by this automation.
// Never count a task just because it is running in the same conversation.
use super::*;
use std::collections::{HashMap, HashSet};

const MAX_TASKS: usize = 4096;
const LIMIT_MS: i64 = 30 * 60 * 1000;

#[derive(Default)]
pub(crate) struct Tasks {
    /// The turns that answer for finished work can start more of it.
    chain: bool,
    settled: bool,
    calls: HashSet<String>,
    running: HashMap<String, (String, bool)>,
    ended: HashSet<(String, String)>,
}

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.encode_utf16().count() <= 512
}

impl Tasks {
    pub(super) fn chain() -> Self {
        Self { chain: true, ..Self::default() }
    }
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

    // A room reply can become visible to other members. Require a positive
    // match for both the tool and its session, even if a task id is known.
    pub(super) fn observe_group(&mut self, frame: &V, session: &str) -> Result<()> {
        if session.is_empty()
            || frame["session_id"] != session
            || !frame["parent_tool_use_id"].is_null()
        {
            return Ok(());
        }
        if frame["type"] == "system" {
            if !identifier(frame.s("tool_use_id"))
                || !matches!(frame.s("subtype"), "task_started" | "task_notification")
            {
                return Ok(());
            }
        }
        self.observe(frame, session)
    }

    pub(super) fn observe(&mut self, frame: &V, session: &str) -> Result<()> {
        if session.is_empty() || frame.get("session_id").is_some() && frame["session_id"] != session
        {
            return Ok(());
        }
        if frame["type"] == "result" {
            self.settled = !self.chain;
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

/// How long Claude may take to speak after its work ended. A task that was
/// stopped can end without an answer. CLAUDE_CHILD_WAKE_LEASE_MS in Orca.
const WAKE: Duration = Duration::from_secs(60);

/// After its first answer, a run lasts until the work it started has ended and
/// Claude has answered for it. resolveRunBackgroundWork in Orca.
#[derive(Default)]
pub(super) struct Wait {
    owed: Option<Instant>,
    speaking: Option<Instant>,
}

impl Wait {
    pub(super) fn over(&self, tasks: &Tasks) -> bool {
        !tasks.pending() && self.speaking.is_none() && self.owed.is_none_or(|at| at.elapsed() >= WAKE)
    }
    pub(super) fn observe(&mut self, tasks: &mut Tasks, frame: &V, session: &str) -> Result<()> {
        let open = tasks.running.len();
        tasks.observe(frame, session)?;
        if tasks.running.len() < open {
            self.owed = Some(Instant::now());
        }
        if frame["parent_tool_use_id"].is_string() {
            return Ok(());
        }
        match frame.s("type") {
            "assistant" | "stream_event" => {
                self.speaking.get_or_insert_with(Instant::now);
            }
            "result" => {
                // Work that ended during an answer is owed another one.
                let began = self.speaking.take();
                if late::placeholder(frame) || began.is_none_or(|at| self.owed.is_some_and(|owed| owed <= at)) {
                    self.owed = None;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn run_lasts_until_its_work_is_answered() -> Result<()> {
    let call = |id: &str| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id}]}});
    let start = |id: &str| json!({"type":"system","subtype":"task_started","task_id":id,"tool_use_id":id});
    let end = |id: &str| json!({"type":"system","subtype":"task_notification","task_id":id,"tool_use_id":id,"status":"completed"});
    let result = json!({"type":"result","result":"済み","origin":{"kind":"task-notification"},"num_turns":1});
    let mut tasks = Tasks::chain();
    for frame in [call("A"), start("A"), json!({"type":"result","result":"始めました"})] {
        tasks.observe(&frame, "s")?;
    }
    let mut wait = Wait::default();
    assert!(!wait.over(&tasks));
    wait.observe(&mut tasks, &end("A"), "s")?;
    assert!(!tasks.pending() && !wait.over(&tasks));
    // The answer for A starts B, which ends while Claude is still speaking.
    for frame in [call("B"), start("B"), end("B")] {
        wait.observe(&mut tasks, &frame, "s")?;
    }
    wait.observe(&mut tasks, &result, "s")?;
    assert!(!wait.over(&tasks));
    let mut folded = result.clone();
    folded["num_turns"] = json!(0);
    folded["result"] = json!("");
    wait.observe(&mut tasks, &folded, "s")?;
    assert!(wait.over(&tasks));
    // A stopped task can end without an answer.
    for frame in [call("C"), json!({"type":"result","result":"次"}), start("C")] {
        wait.observe(&mut tasks, &frame, "s")?;
    }
    wait.observe(&mut tasks, &end("C"), "s")?;
    assert!(!wait.over(&tasks));
    wait.owed = Instant::now().checked_sub(WAKE);
    assert!(wait.over(&tasks));
    Ok(())
}

/// Only a notification about a tool call actually opened by this member
/// may arm an unsolicited continuation after the foreground result.
pub(super) struct GroupWork {
    tasks: Tasks,
    origin: i64,
    operation: String,
    opened: Option<i64>,
}

impl GroupWork {
    pub(super) fn new(tasks: Tasks, origin: i64, operation: String) -> Self {
        Self {
            tasks,
            origin,
            operation,
            opened: None,
        }
    }
    pub(super) fn answering(&self) -> bool {
        // bot-group-turn-operation.ts gives an announced answer ten minutes.
        self.opened.is_some_and(|at| now() - at < 10 * 60_000)
    }
    fn read(&mut self, packet: &V, session: &str) -> Result<Option<V>> {
        if session.is_empty()
            || packet["session_id"] != session
            || !packet["parent_tool_use_id"].is_null()
        {
            return Ok(None);
        }
        if packet["type"] == "system" && packet["subtype"] == "task_notification" {
            let current = self.tasks.running.contains_key(packet.s("task_id"));
            self.tasks.observe_group(packet, session)?;
            if current
                && !self.tasks.running.contains_key(packet.s("task_id"))
                && packet["status"] == "completed"
            {
                self.opened = Some(now());
            }
        }
        // Claude replays the subagent's report and its own tool results before
        // it answers. Only another input takes the answer away.
        if packet["type"] == "user"
            && packet.yes("isReplay")
            && !matches!(packet["origin"].s("kind"), "peer" | "task-notification")
        {
            self.opened = None;
        }
        if packet["type"] != "result" {
            return Ok(None);
        }
        let Some(started) = self.opened.take() else {
            return Ok(None);
        };
        let item = packet.s("uuid");
        let text = packet.s("result");
        if packet.yes("is_error")
            || !identifier(item)
            || text.trim().is_empty()
            || silence::silent(text)
            || !matches!(packet.s("subtype"), "" | "success")
        {
            return Ok(None);
        }
        Ok(Some(
            json!({"origin":self.origin,"originOperation":self.operation,
            "memberOpened":true,"completed":true,"started":started,"ended":now(),
            "itemId":item,"text":cut(text,100_000)}),
        ))
    }
}

impl Live {
    pub(crate) fn group_completion(&mut self) -> Result<Option<V>> {
        let Some(work) = self.group_work.as_mut() else {
            return Ok(None);
        };
        loop {
            let frame = match self.rx.try_recv() {
                Ok(frame) => frame,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    // Nothing can answer any more. Let the seat rest.
                    self.group_work = None;
                    return Ok(None);
                }
            };
            if let Some(late) = &mut self.late {
                late.observe(&frame, &self.session);
            }
            if frame["type"] == "control_request" {
                // No running group turn can show this request to its owner.
                // Refuse it, so that the work can still end with an answer.
                let refusal = json!({"type":"control_response","response":{"subtype":"success",
                    "request_id":frame["request_id"],"response":{"behavior":"deny",
                    "message":"グループの裏の作業からは新しい許可を確認できません"}}});
                let input = self.stdin.as_mut().context("接続が終了しました")?;
                if writeln!(input, "{refusal}").and_then(|()| input.flush()).is_err() {
                    self.group_work = None;
                    return Ok(None);
                }
                continue;
            }
            if let Some(reply) = work.read(&frame, &self.session)? {
                if !work.tasks.pending() {
                    self.group_work = None;
                }
                return Ok(Some(reply));
            }
        }
        if !work.tasks.pending() && work.opened.is_none() {
            self.group_work = None;
        }
        Ok(None)
    }
}

#[test]
fn group_task_notification_requires_tool_and_session() -> Result<()> {
    let mut tasks = Tasks::default();
    tasks.observe_group(&json!({"type":"assistant","session_id":"s","message":{"content":[{"type":"tool_use","id":"owned"}]}}),"s")?;
    let mut start =
        json!({"type":"system","subtype":"task_started","tool_use_id":"owned","task_id":"A"});
    tasks.observe_group(&start, "s")?;
    assert!(!tasks.pending());
    start["session_id"] = json!("s");
    tasks.observe_group(&start, "s")?;
    assert!(tasks.pending());
    let mut work = GroupWork::new(tasks, 77, "op".into());
    let mut notice = json!({"type":"system","subtype":"task_notification","task_id":"A",
        "session_id":"other","status":"completed","tool_use_id":"owned"});
    let result = json!({"type":"result","session_id":"s","uuid":"done","result":"complete"});
    work.read(&notice, "s")?;
    assert!(work.read(&result, "s")?.is_none());
    notice["session_id"] = json!("s");
    notice.as_object_mut().unwrap().remove("tool_use_id");
    work.read(&notice, "s")?;
    assert!(work.read(&result, "s")?.is_none());
    notice["tool_use_id"] = json!("other");
    work.read(&notice, "s")?;
    assert!(work.read(&result, "s")?.is_none());
    notice["tool_use_id"] = json!("owned");
    work.read(&notice, "s")?;
    let completed = work.read(&result, "s")?.unwrap();
    assert_eq!(completed["origin"], 77);
    assert_eq!(completed["originOperation"], "op");
    assert!(work.read(&result, "s")?.is_none());
    Ok(())
}
