//! R394. Orca 1.4.329 claude-structured-inbound-control awaitClaudePromptAnswer,
//! codex-shared-server-requests and acp-incoming-requests. A card waits for its
//! owner without a deadline. It closes early only when the CLI takes the
//! request back or ends.
use super::*;

/// Frames kept while the owner decides. The turn reads them in order later.
const MAX_WAITING: usize = 4096;

/// The CLI no longer waits for the answer to this request.
fn withdraws(agent: &str, frame: &V, request: &V) -> bool {
    match agent {
        "claude" => {
            frame["type"] == "control_cancel_request"
                && request["request_id"].is_string()
                && frame["request_id"] == request["request_id"]
        }
        "codex" => {
            frame["method"] == "serverRequest/resolved"
                && !request["id"].is_null()
                && frame["params"]["requestId"] == request["id"]
        }
        _ => {
            frame["method"] == "$/cancel_request"
                && !request["id"].is_null()
                && frame["params"]["requestId"] == request["id"]
        }
    }
}

impl Live {
    /// False once the CLI has withdrawn the request. An ended CLI is an error,
    /// so that the turn fails instead of waiting for an answer nobody reads.
    pub(super) fn still_asked(&mut self, request: &V) -> Result<bool> {
        if let Some(i) = self
            .deferred
            .iter()
            .position(|v| withdraws(&self.agent, v, request))
        {
            self.deferred.remove(i);
            return Ok(false);
        }
        while self.deferred.len() < MAX_WAITING {
            match self.rx.try_recv() {
                Ok(v) if withdraws(&self.agent, &v, request) => return Ok(false),
                Ok(v) => self.deferred.push_back(v),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => bail!(
                    "{} の接続が終了しました。端末を確認してください。",
                    self.agent
                ),
            }
        }
        Ok(true)
    }

    /// None means that the request was withdrawn and must not be answered.
    pub(super) fn decide(
        &mut self,
        request: &V,
        sink: &mut impl Sink,
        text: &str,
        scoped: bool,
        plan: bool,
        mut permission: Option<&mut live_permission::Pick>,
    ) -> Result<Option<Approval>> {
        if !self.still_asked(request)? {
            return Ok(None);
        }
        let mut asked = true;
        let choice = sink.tool_approval(text, scoped, plan, &mut |current| {
            if let Some(pick) = permission.as_deref_mut() {
                pick.waiting_for_owner(Instant::now());
                self.poll_permission(pick, current);
            }
            asked = asked && self.still_asked(request)?;
            Ok(asked)
        });
        self.decided = Some(Instant::now());
        let choice = choice?;
        Ok(asked.then_some(choice))
    }
    pub(super) fn allowed(
        &mut self,
        request: &V,
        sink: &mut impl Sink,
        text: &str,
    ) -> Result<Option<bool>> {
        if self.config["permission"] == "read" {
            return Ok(Some(false));
        }
        let choice = self.decide(request, sink, text, false, false, None)?;
        Ok(choice.map(|choice| choice != Approval::Deny))
    }
    pub(super) fn question(
        &mut self,
        request: &V,
        sink: &mut impl Sink,
        questions: &V,
    ) -> Result<Option<Option<Vec<V>>>> {
        if !self.still_asked(request)? {
            return Ok(None);
        }
        let mut asked = true;
        let answers = sink.ask(questions, &mut |_| {
            asked = asked && self.still_asked(request)?;
            Ok(asked)
        });
        self.decided = Some(Instant::now());
        let answers = answers?;
        Ok(asked.then_some(answers))
    }
}

/// Show the plan with its own line breaks. Anything Claude asks for beside the
/// plan stays visible, as the owner approves that too.
pub(super) fn plan_text(input: &V) -> String {
    let mut rest = input.clone();
    if let Some(fields) = rest.as_object_mut() {
        fields.remove("plan");
    }
    let plan = format!("ExitPlanMode\n{}", input.s("plan"));
    if rest == json!({}) {
        plan
    } else {
        format!("{plan}\n\n{rest}")
    }
}

#[test]
fn withdrawn_requests_match_their_own_id() {
    let claude = json!({"type":"control_request","request_id":"a","request":{}});
    assert!(withdraws("claude", &json!({"type":"control_cancel_request","request_id":"a"}), &claude));
    assert!(!withdraws("claude", &json!({"type":"control_cancel_request","request_id":"b"}), &claude));
    assert!(!withdraws("claude", &json!({"type":"control_cancel_request"}), &json!({"id":1})));
    let codex = json!({"id":7,"method":"item/commandExecution/requestApproval"});
    let resolved = |id: V| json!({"method":"serverRequest/resolved","params":{"threadId":"t","requestId":id}});
    assert!(withdraws("codex", &resolved(json!(7)), &codex));
    assert!(!withdraws("codex", &resolved(json!("7")), &codex));
    let acp = json!({"id":"x","method":"session/request_permission"});
    assert!(withdraws("agy", &json!({"method":"$/cancel_request","params":{"requestId":"x"}}), &acp));
    assert!(!withdraws("agy", &resolved(json!("x")), &acp));
}

#[test]
fn plan_keeps_lines_and_other_requests() {
    assert_eq!(plan_text(&json!({"plan":"# 案\n- 一"})), "ExitPlanMode\n# 案\n- 一");
    let text = plan_text(&json!({"plan":"案","allowedPrompts":[{"tool":"Bash","prompt":"run tests"}]}));
    assert!(text.starts_with("ExitPlanMode\n案\n\n{") && text.contains("run tests"), "{text}");
}
