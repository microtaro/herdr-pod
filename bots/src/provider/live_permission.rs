//! U075/U076/R274. Orca 1.4.329 structured-agent-session-live-permission,
//! structured-agent-session-permission-notice, claude-kept-permission and
//! claude-kept-agent-query. State belongs to one active turn and never survives it.
use super::*;

#[derive(Debug, PartialEq)]
pub(super) enum Action {
    Send(V),
    Applied,
    Deferred,
    Refused,
}

pub(super) struct Pick {
    pub selected: String,
    pending: Option<(String, Instant)>,
    plan: bool,
    // An unanswered write makes the previous running mode unreliable.
    pub uncertain: bool,
}

impl Pick {
    pub fn new(initial: &str) -> Self {
        Self {
            selected: initial.into(),
            pending: None,
            plan: false,
            uncertain: false,
        }
    }

    pub fn select(
        &mut self,
        agent: &str,
        running: &str,
        selected: &str,
        in_plan: bool,
        at: Instant,
        next_id: impl FnOnce() -> String,
    ) -> Option<Action> {
        if self.selected == selected && !(self.plan && !in_plan) {
            return self.expire(at);
        }
        self.selected = selected.into();
        self.pending = None;
        self.plan = false;
        if running == selected && !self.uncertain {
            return Some(Action::Applied);
        }
        // Pod read-only sessions have a different tool set and launch flags.
        if agent != "claude" || running == "read" || selected == "read" {
            return Some(Action::Deferred);
        }
        let mode = match selected {
            "ask" => "default",
            "accept-edits" => "acceptEdits",
            "auto" => "auto",
            "full-access" => "bypassPermissions",
            _ => return Some(Action::Deferred),
        };
        if in_plan {
            self.plan = true;
            return Some(Action::Deferred);
        }
        let id = next_id();
        self.pending = Some((id.clone(), at));
        self.uncertain = true;
        Some(Action::Send(json!({
            "type":"control_request","request_id":id,
            "request":{"subtype":"set_permission_mode","mode":mode}
        })))
    }

    // While the owner is deciding a tool approval, the same writer cannot
    // drain queued replies. Give it the response window once reading resumes.
    pub fn waiting_for_owner(&mut self, now: Instant) {
        if let Some((_, sent)) = &mut self.pending {
            *sent = now;
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn abandon(&mut self) {
        self.pending = None;
    }

    fn expire(&mut self, at: Instant) -> Option<Action> {
        if self
            .pending
            .as_ref()
            .is_some_and(|(_, sent)| at.saturating_duration_since(*sent) >= Duration::from_secs(10))
        {
            self.pending = None;
            return Some(Action::Deferred);
        }
        None
    }

    pub fn observe(&mut self, frame: &V) -> Option<Action> {
        let (id, _) = self.pending.as_ref()?;
        let reply = &frame["response"];
        if frame["type"] != "control_response" || reply["request_id"] != id.as_str() {
            return None;
        }
        self.pending = None;
        if reply["subtype"] == "success" && reply["error"].is_null() {
            self.uncertain = false;
            return Some(Action::Applied);
        }
        let detail = reply.s("error");
        let policy = match self.selected.as_str() {
            "full-access" => {
                matches!(
                    reply.s("errorCode"),
                    "bypass_disabled" | "bypass_restricted"
                ) || detail.contains("bypassPermissions because it is disabled by settings")
                    || detail.contains("bypassPermissions not supported in restricted mode")
            }
            "auto" => {
                reply["errorCode"] == "auto_mode_settings"
                    || detail.contains("auto mode disabled by settings")
            }
            _ => false,
        };
        Some(if policy {
            Action::Refused
        } else {
            Action::Deferred
        })
    }
}

#[test]
fn running_permission_changes() {
    use Action::*;
    let now = Instant::now();
    let later = now + Duration::from_secs(10);
    let mut p = Pick::new("standard");
    let reply = |id: &str, status: &str, code: &str| {
        json!({
            "type":"control_response","response":{"request_id":id,"subtype":status,"errorCode":code}
        })
    };
    let send = |id: &str, mode: &str| {
        Some(Send(json!({
            "type":"control_request","request_id":id,
            "request":{"subtype":"set_permission_mode","mode":mode}
        })))
    };
    assert_eq!(
        p.select("codex", "standard", "ask", false, now, || panic!()),
        Some(Deferred)
    );
    assert_eq!(
        p.select("codex", "standard", "ask", false, now, || panic!()),
        None
    );
    assert_eq!(
        p.select("codex", "standard", "standard", false, now, || panic!()),
        Some(Applied)
    );
    assert_eq!(
        p.select("claude", "standard", "ask", true, now, || panic!()),
        Some(Deferred)
    );
    assert_eq!(
        p.select("claude", "standard", "ask", false, now, || "a".into()),
        send("a", "default")
    );
    assert_eq!(
        p.select("claude", "standard", "full-access", false, now, || "b"
            .into()),
        send("b", "bypassPermissions")
    );
    assert_eq!(p.observe(&reply("a", "success", "")), None);
    assert_eq!(p.observe(&json!({"type":"result"})), None);
    assert_eq!(
        p.observe(&reply("b", "error", "bypass_not_launched")),
        Some(Deferred)
    );
    assert!(p.uncertain);
    assert_eq!(
        p.select("claude", "standard", "accept-edits", false, now, || "c"
            .into()),
        send("c", "acceptEdits")
    );
    assert_eq!(p.observe(&reply("c", "success", "")), Some(Applied));
    assert!(!p.uncertain);
    assert_eq!(p.observe(&reply("c", "error", "")), None);
    assert_eq!(
        p.select("claude", "accept-edits", "auto", false, now, || "d".into()),
        send("d", "auto")
    );
    assert_eq!(
        p.observe(&reply("d", "error", "auto_mode_settings")),
        Some(Refused)
    );
    assert_eq!(
        p.select("claude", "accept-edits", "ask", false, now, || "e".into()),
        send("e", "default")
    );
    assert_eq!(
        p.select("claude", "accept-edits", "ask", false, later, || panic!()),
        Some(Deferred)
    );
    assert_eq!(p.observe(&reply("e", "success", "")), None);
    assert_eq!(
        p.select(
            "claude",
            "accept-edits",
            "standard",
            false,
            later,
            || panic!()
        ),
        Some(Deferred)
    );
    assert_eq!(
        p.select("claude", "accept-edits", "read", false, later, || panic!()),
        Some(Deferred)
    );
    assert_eq!(
        p.select("claude", "read", "ask", false, later, || panic!()),
        Some(Deferred)
    );
    let mut fresh = Pick::new("ask");
    assert_eq!(
        fresh.select("claude", "ask", "full-access", false, now, || "f".into()),
        send("f", "bypassPermissions")
    );
    assert_eq!(
        fresh.select("claude", "ask", "ask", false, now, || "g".into()),
        send("g", "default")
    );
    assert_eq!(fresh.observe(&reply("f", "success", "")), None);
    fresh.waiting_for_owner(later);
    assert_eq!(
        fresh.select("claude", "ask", "ask", false, later, || panic!()),
        None
    );
    assert_eq!(fresh.observe(&reply("g", "success", "")), Some(Applied));
}
