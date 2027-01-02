//! R398. Orca 1.4.329 codex-goal-turn, codex-structured-goal-stop and
//! codex-turn-request. With an active goal, Codex opens the next turn by itself
//! within milliseconds. Nobody sent an input for it, so it is read like an
//! answer that Claude gives after its background work.
use super::*;

/// Codex goes on at once. A goal that stays silent for longer waits for
/// something else, and its process need not be kept for it.
const LULL: Duration = Duration::from_secs(60);
/// The turn is over, and its owner waits for the result.
const SETTLE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Goal {
    /// The turn that Codex opened by itself and that nobody has read yet.
    opened: Option<String>,
    /// The turn that Codex works on, whoever opened it.
    running: Option<String>,
    /// The goal is paused only for the plan turn of its owner.
    pub(super) held: bool,
    /// The last turn we read, and when it ended.
    last: String,
    rest: Option<Instant>,
    /// The message that set the goal. Its further turns belong to it.
    origin: Option<i64>,
    objective: String,
    /// The message of the turn being read.
    asked: Option<i64>,
}

impl Goal {
    pub(super) fn observe(&mut self, session: &str, frame: &V) {
        let p = &frame["params"];
        if p["threadId"] != session {
            return;
        }
        match frame.s("method") {
            "turn/started" => self.running = p["turn"]["id"].as_str().map(str::to_owned),
            "turn/completed" if p["turn"]["id"].as_str() == self.running.as_deref() => self.running = None,
            _ => {}
        }
    }
    pub(super) fn reading(&mut self, turn: &str, asked: Option<i64>) {
        turn.clone_into(&mut self.last);
        self.asked = asked;
        self.rest = None;
    }
    pub(super) fn ended(&mut self, objective: Option<&str>) {
        self.rest = Some(Instant::now());
        if let (Some(objective), Some(asked)) = (objective, self.asked)
            && self.objective != objective
        {
            objective.clone_into(&mut self.objective);
            self.origin = Some(asked);
        }
    }
}

/// Only these frames need attention while the conversation is at rest.
pub(super) fn wakes(frame: &V) -> bool {
    frame["method"] == "turn/started"
}

/// Orca 1.4.329 codex-answer-writing. An answer is being written from its start
/// until the next step. Commentary ends with its own text.
pub(super) fn writing(now: bool, method: &str, item: &V) -> bool {
    let kind = item.s("type");
    let started = method == "item/started";
    if item["delivery"] == "async" || matches!(kind, "" | "userMessage" | "subAgentActivity")
        || !started && !(method == "item/completed" && kind == "agentMessage" && item["phase"] == "commentary")
    {
        return now;
    }
    started && matches!(kind, "agentMessage" | "plan")
}

impl Live {
    pub(crate) fn goal_runs(&self) -> bool {
        self.goal.pursuing().is_some()
    }
    /// The goal may still open a turn of its own.
    pub(super) fn goal_open(&self) -> bool {
        self.goal_runs() && self.own.rest.is_some_and(|at| at.elapsed() < LULL)
    }
    /// Read what arrived since the last turn. Some means that Codex has opened a
    /// turn for its goal. Without a goal nothing is read here.
    pub(super) fn goal_output(&mut self) -> Option<Option<i64>> {
        let mut kept = Vec::new();
        while self.goal_runs() && self.own.opened.is_none() {
            let frame = match self.deferred.pop_front() {
                Some(frame) => frame,
                None => match self.rx.try_recv() {
                    Ok(frame) => frame,
                    Err(_) => break,
                },
            };
            if let Some(at) = limit::observe(&frame) {
                self.limit = Some(at.max(self.limit.unwrap_or(0)));
            }
            self.goal.observe(&self.agent, &self.session, &frame);
            self.own.observe(&self.session, &frame);
            let p = &frame["params"];
            if !frame["id"].is_null() && !frame["method"].is_null() {
                // A request needs its answer. The next turn gives it.
                kept.push(frame);
            } else if frame["method"] == "turn/started"
                && p["threadId"] == self.session.as_str()
                && let Some(id) = p["turn"]["id"].as_str().filter(|id| *id != self.own.last)
            {
                self.own.opened = Some(id.to_owned());
            }
        }
        for frame in kept.into_iter().rev() {
            self.deferred.push_front(frame);
        }
        self.own.opened.is_some().then_some(self.own.origin)
    }
    pub(super) fn goal_turn(&mut self) -> Option<String> {
        self.own.opened.take()
    }
    /// An interrupt ends only the turn. The goal would open the next one, so it
    /// is paused first, as Codex's own clients do for its owner.
    pub(super) fn pause_goal(&mut self) -> Result<()> {
        if self.goal_runs() {
            let session = self.session.clone();
            self.request("thread/goal/set", json!({"threadId":session,"status":"paused","origin":"user"}))?;
        }
        Ok(())
    }
    fn set_goal(&mut self, status: &str, limit: Duration, sink: &mut impl Sink) -> Result<()> {
        let session = self.session.clone();
        let mut state = self.call_within(limit, "thread/goal/set", json!({"threadId":session,"status":status,"origin":"user"}), sink)?;
        // Its notification comes after the receipt.
        state["threadId"] = json!(session);
        self.goal.observe(&self.agent, &session, &json!({"method":"thread/goal/updated","params":state}));
        Ok(())
    }
    /// Codex 0.180.0 opens a turn for an active goal within milliseconds of a
    /// resume and of the end of each turn. Plan mode does not reach a turn that
    /// is already open. So the goal is paused before its owner's stop or plan
    /// mode has to count. For a plan, it goes on afterwards.
    pub(super) fn hold_goal(&mut self, plan: bool, sink: &mut impl Sink) -> Result<()> {
        let session = self.session.clone();
        // An older Codex knows no goals.
        let Ok(state) = self.call("thread/goal/get", json!({"threadId":session}), sink) else {
            return Ok(());
        };
        if state["goal"]["status"] != "active" {
            return Ok(());
        }
        if plan {
            sink.goal_held(true)?;
            self.own.held = true;
        }
        self.set_goal("paused", Duration::from_secs(120), sink)?;
        if let Some(turn) = self.own.running.clone() {
            // It has only just begun. The input must not join it.
            self.request("turn/interrupt", json!({"threadId":session,"turnId":turn}))?;
            let since = Instant::now();
            while self.own.running.as_ref() == Some(&turn) {
                ensure!(since.elapsed() < Duration::from_secs(10), "Codex の目標の作業を止められません");
                self.next(sink)?;
            }
        }
        self.own.opened = None;
        Ok(())
    }
    fn settle(&mut self, stays: bool, sink: &mut impl Sink) -> Result<()> {
        let session = self.session.clone();
        // It may have been completed or cleared in the meantime.
        if !stays && self.call_within(SETTLE, "thread/goal/get", json!({"threadId":session}), sink)?["goal"]["status"] == "paused" {
            self.set_goal("active", SETTLE, sink)?;
            // Codex may open its turn before the receipt.
            if let Some(turn) = self.own.running.clone().filter(|turn| *turn != self.own.last) {
                self.own.opened = Some(turn);
            }
        }
        sink.goal_held(false)
    }
    /// The plan turn is over, whether it gave a plan or failed. In Plan mode the
    /// goal opens no turn of its own. After an interrupt it stays paused, as it
    /// does in any turn.
    pub(super) fn release_goal(&mut self, sink: &mut impl Sink) {
        if !self.own.held {
            return;
        }
        let stays = sink.interrupted();
        match self.settle(stays, sink) {
            Ok(()) => self.own.held = false,
            // The next turn tries again, in this process or in a new one.
            Err(error) => eprintln!("Codex の目標を再開できませんでした。{error:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_belongs_to_the_message_that_set_it() {
        let mut goal = Goal::default();
        goal.reading("a", Some(3));
        goal.ended(Some("5 まで数える"));
        assert_eq!((goal.origin, goal.last.as_str(), goal.rest.is_some()), (Some(3), "a", true));
        // A question on the way does not take the goal over. A new goal does.
        goal.reading("b", Some(7));
        assert!(goal.rest.is_none());
        goal.ended(Some("5 まで数える"));
        assert_eq!(goal.origin, Some(3));
        goal.reading("c", None);
        goal.ended(Some("別の目標"));
        assert_eq!(goal.origin, Some(3));
        goal.reading("d", Some(9));
        goal.ended(Some("次の目標"));
        assert_eq!(goal.origin, Some(9));
    }

    #[test]
    fn an_answer_is_written_until_the_next_step() {
        let item = |kind: &str, phase: &str| json!({"type":kind,"phase":phase});
        assert!(writing(false, "item/started", &item("agentMessage", "final_answer")));
        assert!(writing(true, "item/completed", &item("agentMessage", "final_answer")));
        assert!(!writing(true, "item/completed", &item("agentMessage", "commentary")));
        assert!(!writing(true, "item/started", &item("commandExecution", "")));
        assert!(writing(true, "item/started", &item("userMessage", "")));
        assert!(!writing(false, "item/started", &json!({"type":"agentMessage","delivery":"async"})));
        assert!(writing(true, "item/started", &item("subAgentActivity", "")));
    }
}
