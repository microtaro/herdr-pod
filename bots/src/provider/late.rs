//! A Claude turn that no input asked for. Work left in the background wakes
//! the lead, which then answers on its own. Orca gives that answer a turn:
//! wakeClaudeTaskNotification, createClaudeTurnOpener, ClaudeUnansweredResults.
//! A late answer must be delivered once and must never answer a later input.
use super::*;
use std::{collections::HashMap, sync::mpsc::TryRecvError};

const MAX_CALLS: usize = 4096;
const MAX_HELD: usize = 64;

/// The turn that launched the finished work. Two different turns can share one
/// answer, which then belongs to neither.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
enum Origin {
    #[default]
    None,
    One(i64),
    Mixed,
}
struct Task {
    origin: i64,
    background: bool,
}
#[derive(Default)]
pub(super) struct Late {
    turn: i64,
    input: String,
    echoed: bool,
    calls: HashMap<String, i64>,
    tasks: HashMap<String, Task>,
    origin: Origin,
    held: Vec<V>,
}
#[derive(PartialEq, Debug)]
enum Idle {
    Skip,
    Hold,
    Open,
}

fn root(frame: &V) -> bool {
    !frame["parent_tool_use_id"].is_string()
}
fn notified(frame: &V) -> bool {
    matches!(frame["origin"].s("kind"), "peer" | "task-notification")
}
/// Claude closes a notification that it already answered with an empty result.
pub(super) fn placeholder(frame: &V) -> bool {
    frame["type"] == "result"
        && notified(frame)
        && frame["num_turns"] == 0
        && !frame.yes("is_error")
        && frame.s("result").is_empty()
}
/// Only these frames need attention while the conversation is at rest.
pub(super) fn wakes(frame: &V) -> bool {
    match frame.s("type") {
        "control_request" | "result" => true,
        "assistant" => root(frame),
        "stream_event" => root(frame) && frame["event"]["type"] == "message_start",
        "system" => matches!(
            frame.s("subtype"),
            "task_notification" | "background_tasks_changed"
        ),
        _ => false,
    }
}

impl Late {
    pub(super) fn begin(&mut self, turn: i64, input: &str) {
        self.turn = turn;
        self.input = input.to_owned();
        self.echoed = false;
        self.held.clear();
    }
    pub(super) fn pending(&self) -> bool {
        self.tasks.values().any(|task| task.background)
    }
    pub(super) fn take_origin(&mut self) -> Option<i64> {
        match std::mem::take(&mut self.origin) {
            Origin::One(id) => Some(id),
            _ => None,
        }
    }
    fn answers(&self, frame: &V) -> bool {
        !self.input.is_empty()
            && (frame["user_message_uuid"] == self.input
                || frame["user_message_uuids"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|id| *id == self.input)))
    }
    /// Claude has not begun to read the input of this turn.
    pub(super) fn unread(&self) -> bool {
        !self.input.is_empty() && !self.echoed
    }
    /// Claude names the inputs a result answers. An echo before the result
    /// proves the same when the result carries only its notification.
    pub(super) fn foreign(&self, frame: &V) -> bool {
        notified(frame)
            && !self.echoed
            && frame["user_message_uuid"].is_null()
            && frame["user_message_uuids"]
                .as_array()
                .is_none_or(Vec::is_empty)
    }
    pub(super) fn observe(&mut self, frame: &V, session: &str) {
        if !root(frame) || frame["session_id"].is_string() && frame["session_id"] != session {
            return;
        }
        match frame.s("type") {
            "assistant" => {
                for part in frame["message"]["content"].as_array().into_iter().flatten() {
                    if part["type"] == "tool_use" && !part.s("id").is_empty() {
                        if self.calls.len() >= MAX_CALLS {
                            self.calls.clear();
                        }
                        self.calls.insert(part.s("id").to_owned(), self.turn);
                    }
                }
            }
            "user" => {
                if !self.input.is_empty() && frame["uuid"] == self.input {
                    self.echoed = true;
                } else if self.echoed && notified(frame) {
                    // Claude folded the notification into this answer.
                    self.origin = Origin::None;
                }
            }
            // A foreground tool cannot outlive the turn that waited for it.
            "result" => {
                self.tasks.retain(|_, task| task.background);
                if self.answers(frame) {
                    // Any later result without an input is no longer ours.
                    self.echoed = false;
                }
            }
            "system" => self.task(frame),
            _ => {}
        }
    }
    fn task(&mut self, frame: &V) {
        let id = frame.s("task_id");
        match frame.s("subtype") {
            "background_tasks_changed" => {
                // The provider's own list of background work. Anything it
                // dropped cannot wake the lead. It never names foreground tools.
                if let Some(list) = frame["tasks"].as_array() {
                    self.tasks.retain(|id, task| {
                        let listed = list.iter().any(|row| row["task_id"] == **id);
                        task.background |= listed;
                        listed || !task.background
                    });
                }
            }
            "task_started" if !id.is_empty() && !frame.yes("ambient") && !frame.yes("skip_transcript") => {
                if let Some(&origin) = self.calls.get(frame.s("tool_use_id"))
                    && self.tasks.len() < MAX_CALLS
                {
                    let background = frame["is_backgrounded"] != false;
                    self.tasks.insert(id.to_owned(), Task { origin, background });
                }
            }
            "task_updated" => {
                if let Some(task) = self.tasks.get_mut(id)
                    && frame["patch"]["is_backgrounded"] == true
                {
                    task.background = true;
                }
            }
            "task_notification" => {
                // Work launched by a subagent reports to that subagent.
                let launched = self.calls.get(frame.s("tool_use_id")).copied();
                let task = self.tasks.remove(id);
                if let Some(origin) = launched.or(task.as_ref().map(|task| task.origin))
                    && task.is_none_or(|task| task.background)
                {
                    self.origin = match self.origin {
                        Origin::None => Origin::One(origin),
                        Origin::One(other) if other == origin => Origin::One(origin),
                        _ => Origin::Mixed,
                    };
                }
            }
            _ => {}
        }
    }
    /// Open on the first output instead of the notification. A stopped task
    /// notifies without an answer, which would leave an empty turn running.
    fn idle(&mut self, frame: &V, session: &str) -> Idle {
        if frame["type"] == "control_request" {
            return Idle::Open;
        }
        if !root(frame) || frame["session_id"].is_string() && frame["session_id"] != session {
            return Idle::Skip;
        }
        match frame.s("type") {
            "assistant" | "stream_event" => Idle::Open,
            "result" if placeholder(frame) => {
                self.held.clear();
                Idle::Skip
            }
            "result" if frame.yes("is_error") || !frame.s("result").trim().is_empty() => Idle::Open,
            "rate_limit_event" => Idle::Hold,
            "system" => match frame.s("subtype") {
                "init" => {
                    self.held.clear();
                    Idle::Hold
                }
                "status" | "compact_boundary" | "model_refusal_fallback" => Idle::Hold,
                _ => Idle::Skip,
            },
            _ => Idle::Skip,
        }
    }
}

impl Live {
    /// Read what arrived since the last turn. Some means that Claude is
    /// answering by itself, with the message that launched the work if known.
    pub(crate) fn late_output(&mut self) -> Option<Option<i64>> {
        if self.agent == "codex" {
            return self.goal_output();
        }
        let late = self.late.as_mut()?;
        loop {
            let frame = match self.deferred.pop_front() {
                Some(frame) => frame,
                None => match self.rx.try_recv() {
                    Ok(frame) => frame,
                    Err(TryRecvError::Empty) => return None,
                    Err(TryRecvError::Disconnected) => {
                        late.tasks.clear();
                        return None;
                    }
                },
            };
            late.observe(&frame, &self.session);
            if root(&frame) && frame["type"] == "system" && frame["subtype"] == "status" {
                self.claude_mode.report(&frame);
            }
            match late.idle(&frame, &self.session) {
                Idle::Skip => self.goal.observe(&self.agent, &self.session, &frame),
                Idle::Hold => {
                    if late.held.len() >= MAX_HELD {
                        late.held.remove(0);
                    }
                    late.held.push(frame);
                }
                Idle::Open => {
                    // A turn that fails before it reads this must not keep a
                    // process that would open the same turn again.
                    self.ended = false;
                    self.deferred.push_front(frame);
                    for frame in late.held.drain(..).rev() {
                        self.deferred.push_front(frame);
                    }
                    return Some(late.take_origin());
                }
            }
        }
    }
    /// Claude can still be woken by work it left running. A group reads idle
    /// output only for the operation that group_completion follows.
    pub(crate) fn background_open(&self, group: bool) -> bool {
        if self.agent == "codex" {
            return !group && self.goal_open();
        }
        let pending = self.late.as_ref().is_some_and(Late::pending);
        if group {
            self.group_work.as_ref().is_some_and(|work| pending || work.answering())
        } else {
            pending
        }
    }
    /// The owner rewound the conversation. This process remembers the
    /// discarded turns, so it may neither answer nor go on with their work.
    pub(crate) fn discarded(&self, session: &str) -> bool {
        (self.late.is_some() || self.goal_runs()) && self.session != session
    }
    /// The last answer failed, but the process is ready for the next one.
    pub(crate) fn survives(&mut self) -> bool {
        self.ended && self.child.try_wait().is_ok_and(|status| status.is_none())
    }
    /// Carry out the turn that late_output found. Nothing is sent.
    pub(crate) fn run_late(&mut self, sink: &mut impl Sink) -> Result<String> {
        self.run_inner("", &[], sink, false, true, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lead(mut frame: V) -> V {
        frame["session_id"] = json!("s");
        frame
    }
    fn call(id: &str) -> V {
        lead(json!({"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"tool_use","id":id,"name":"Agent"}]}}))
    }
    fn started(task: &str, call: &str) -> V {
        lead(json!({"type":"system","subtype":"task_started","task_id":task,"tool_use_id":call,"task_type":"local_agent","is_backgrounded":true}))
    }
    fn ended(task: &str, call: &str, status: &str) -> V {
        lead(json!({"type":"system","subtype":"task_notification","task_id":task,"tool_use_id":call,"status":status}))
    }
    fn launched(turn: i64) -> Late {
        let mut late = Late::default();
        late.begin(turn, "mine");
        for frame in [call("call"), started("A", "call")] {
            late.observe(&frame, "s");
        }
        late
    }

    // ClaudeBackgroundTaskRows wakes for any end of work that the lead started.
    #[test]
    fn every_ending_of_lead_work_keeps_its_origin() {
        for status in ["completed", "failed", "stopped", "killed"] {
            let mut late = launched(7);
            assert!(late.pending());
            late.observe(&ended("A", "call", status), "s");
            assert!(!late.pending());
            assert_eq!(late.take_origin(), Some(7));
            assert_eq!(late.take_origin(), None);
        }
        // The call id can be missing from the notification.
        let mut late = launched(7);
        late.observe(&ended("A", "", "completed"), "s");
        assert_eq!(late.take_origin(), Some(7));
    }

    #[test]
    fn only_an_unread_input_is_withdrawn() {
        let mut late = launched(7);
        assert!(late.unread());
        late.observe(&lead(json!({"type":"user","parent_tool_use_id":null,"uuid":"mine"})), "s");
        assert!(!late.unread());
        // Nobody sent the input of a late answer.
        late.begin(8, "");
        assert!(!late.unread());
    }

    #[test]
    fn child_and_other_sessions_do_not_wake_the_lead() {
        let mut late = launched(7);
        let mut other = ended("A", "call", "completed");
        other["session_id"] = json!("other");
        late.observe(&other, "s");
        assert!(late.pending());
        // A shell started by the subagent reports to the subagent.
        late.observe(&started("shell", "inside"), "s");
        late.observe(&ended("shell", "inside", "completed"), "s");
        assert_eq!(late.take_origin(), None);
        assert!(late.pending());
        let mut child = lead(json!({"type":"assistant","message":{"content":[{"type":"text","text":"child"}]}}));
        child["parent_tool_use_id"] = json!("call");
        assert!(!wakes(&child));
        assert_eq!(late.idle(&child, "s"), Idle::Skip);
    }

    // soleOrigin in claude-unanswered-results.ts.
    #[test]
    fn work_from_two_turns_has_no_single_origin() {
        let mut late = launched(7);
        late.begin(8, "next");
        for frame in [call("second"), started("B", "second")] {
            late.observe(&frame, "s");
        }
        late.observe(&ended("A", "call", "completed"), "s");
        late.observe(&ended("B", "second", "completed"), "s");
        assert_eq!(late.take_origin(), None);
    }

    #[test]
    fn foreground_work_and_unlisted_work_do_not_hold_the_process() {
        let mut late = launched(7);
        late.observe(&call("shell"), "s");
        let mut shell = started("B", "shell");
        shell["is_backgrounded"] = json!(false);
        late.observe(&shell, "s");
        // A foreground tool's notification is part of its own turn.
        late.observe(&ended("B", "shell", "completed"), "s");
        assert_eq!(late.take_origin(), None);
        late.observe(&shell, "s");
        late.observe(&lead(json!({"type":"result","result":"done"})), "s");
        assert_eq!(late.tasks.len(), 1);
        late.observe(&lead(json!({"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"A"}]})), "s");
        assert!(late.pending());
        late.observe(&lead(json!({"type":"system","subtype":"background_tasks_changed","tasks":[]})), "s");
        assert!(!late.pending());
    }

    #[test]
    fn a_result_is_matched_to_the_input_it_answers() {
        let mut late = launched(7);
        late.begin(8, "mine");
        let origin = json!({"kind":"task-notification","runId":"r"});
        let own = lead(json!({"type":"result","result":"7","user_message_uuid":"mine","user_message_uuids":["mine"]}));
        assert!(!late.foreign(&own));
        assert!(!late.foreign(&lead(json!({"type":"result","result":"older CLI"}))));
        for kind in ["peer", "task-notification"] {
            assert!(late.foreign(&lead(json!({"type":"result","result":"3","origin":{"kind":kind}}))));
        }
        // An input folded into the answer is named by the same result.
        let mut both = own.clone();
        both["origin"] = origin.clone();
        assert!(!late.foreign(&both));
        // The echo proves consumption even when an older result omits the ids.
        late.observe(&ended("A", "call", "completed"), "s");
        late.observe(&lead(json!({"type":"user","uuid":"mine","isReplay":true})), "s");
        assert!(!late.foreign(&lead(json!({"type":"result","result":"both","origin":origin}))));
        late.observe(&lead(json!({"type":"user","uuid":"note","isReplay":true,"origin":{"kind":"task-notification"}})), "s");
        assert_eq!(late.take_origin(), None);
    }

    #[test]
    fn only_real_output_opens_a_turn() {
        let mut late = launched(7);
        for frame in [
            ended("A", "call", "stopped"),
            lead(json!({"type":"user","uuid":"x","isReplay":true,"origin":{"kind":"peer"}})),
            lead(json!({"type":"result","num_turns":0,"result":"","origin":{"kind":"task-notification"}})),
            lead(json!({"type":"result","result":""})),
            lead(json!({"type":"command_lifecycle"})),
        ] {
            assert_eq!(late.idle(&frame, "s"), Idle::Skip, "{frame}");
        }
        assert_eq!(late.idle(&lead(json!({"type":"system","subtype":"init"})), "s"), Idle::Hold);
        for frame in [
            lead(json!({"type":"stream_event","event":{"type":"message_start"}})),
            lead(json!({"type":"assistant","message":{"content":[]}})),
            lead(json!({"type":"result","result":"3","origin":{"kind":"peer"}})),
            lead(json!({"type":"result","result":"","is_error":true})),
            json!({"type":"control_request","request_id":"ask"}),
        ] {
            assert_eq!(late.idle(&frame, "s"), Idle::Open, "{frame}");
            assert!(wakes(&frame));
        }
    }

    #[test]
    fn the_background_list_never_names_foreground_tools() {
        let mut late = Late::default();
        late.begin(1, "one");
        for id in ["front", "back"] {
            late.observe(&call(id), "s");
        }
        late.observe(&lead(json!({"type":"system","subtype":"task_started","task_id":"f","tool_use_id":"front","is_backgrounded":false})), "s");
        late.observe(&started("b", "back"), "s");
        late.observe(&lead(json!({"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"b"}]})), "s");
        late.observe(&lead(json!({"type":"system","subtype":"task_notification","task_id":"f","tool_use_id":"front","status":"completed"})), "s");
        assert_eq!(late.take_origin(), None);
        assert!(late.pending());
        late.observe(&lead(json!({"type":"system","subtype":"background_tasks_changed","tasks":[]})), "s");
        assert!(!late.pending());
    }

    #[test]
    fn a_late_answer_after_our_own_is_foreign_again() {
        let mut late = Late::default();
        late.begin(1, "one");
        late.observe(&lead(json!({"type":"user","uuid":"one","isReplay":true})), "s");
        let other = lead(json!({"type":"result","result":"late","num_turns":1,"origin":{"kind":"peer"}}));
        assert!(!late.foreign(&other));
        late.observe(&lead(json!({"type":"result","result":"own","num_turns":1,"user_message_uuid":"one"})), "s");
        assert!(late.foreign(&other));
    }
}
