//! Claude -p has a single writer. Only the owner of a fresh, personal turn can
//! change its mode. An inconclusive switch aborts the turn before submitting text.
use super::*;
mod ladder;

const FULL: &str = "bypassPermissions";
const ASK: &str = "default";
const AUTO: &str = "auto";
const PLAN: &str = "plan";

// reply.js places a quoted block before the author's text. Never interpret
// anything in the quoted lines as a mode selection.
fn reply_parts(text: &str) -> (&str, &str) {
    let Some((header, rest)) = text.split_once('\n') else {
        return ("", text);
    };
    let header = header.trim_end_matches('\r');
    if header != "> Replying to my earlier message:"
        && !(header.starts_with("> Replying to the earlier message from ") && header.ends_with(':'))
    {
        return ("", text);
    }
    let mut body = rest;
    while body.starts_with('>') {
        let Some((_, next)) = body.split_once('\n') else {
            return ("", text);
        };
        body = next;
    }
    if body.len() < rest.len()
        && let Some(prompt) = body
            .strip_prefix('\n')
            .or_else(|| body.strip_prefix("\r\n"))
    {
        return (&text[..text.len() - prompt.len()], prompt);
    }
    ("", text)
}

pub(crate) fn command<'a>(agent: &str, text: &'a str) -> Option<(&'static str,&'a str)> {
    let (_, text) = reply_parts(text);
    let token = text.split(char::is_whitespace).next()?;
    let mode = if token.eq_ignore_ascii_case("/plan") {
        PLAN
    } else if agent=="codex" && token.eq_ignore_ascii_case("/default") {
        ASK
    } else {
        return None;
    };
    let mut tail = &text[token.len()..];
    // After a line break, discard blank lines only. The first line of
    // the actual prompt may contain significant indentation.
    let mut multiline = false;
    while let Some((line,next))=tail.split_once('\n') {
        if !line.trim().is_empty() { break; }
        multiline = true;
        tail = next;
    }
    Some((mode,if multiline { tail } else { tail.trim_start() }))
}

pub(crate) fn plan_text(text: &str) -> Option<&str> {
    command("claude",text).map(|(_,text)|text).filter(|prompt| !prompt.trim().is_empty())
}

pub(crate) fn check_edit(agent: &str, text: &str) -> Result<()> {
    ensure!(
        command(agent,text).is_none(),
        "送信待ちの本文で計画モードは変更できません。新しく送信してください"
    );
    Ok(())
}

pub(crate) fn prompt_message(m: &V) -> Option<V> {
    let body = m.s("body");
    let (mode,text) = command(m.s("interaction_agent"),body)?;
    if m["interaction_mode"] != mode || text.trim().is_empty() { return None; }
    let (quote, _) = reply_parts(body);
    let mut prompt = m.clone();
    prompt["body"] = json!(format!("{quote}{text}"));
    Some(prompt)
}

#[derive(Default)]
pub(super) struct State {
    facts: ladder::Facts,
    explicit_full: bool,
    live_unconfirmed: bool,
    reported_ask: bool,
    reported_plan: bool,
    observed: bool,
    root_seen: bool,
    interaction: Option<&'static str>,
    applied: Option<&'static str>,
}

impl State {
    // Only the first root init proves a launch refusal. A later status
    // reports the current mode, not whether the CLI accepted its launch.
    pub(super) fn root_init(&mut self, frame: &V, permission: &str) -> bool {
        if !frame["parent_tool_use_id"].is_null() {
            return false;
        }
        let first = !self.root_seen;
        self.root_seen = true;
        self.report(frame);
        let mode = frame.s("permissionMode");
        if first && self.facts.bypass.is_none() && permission == "full-access"
            && self.interaction != Some(PLAN) && mode != PLAN && !mode.is_empty() {
            self.facts.bypass = Some(mode == FULL);
        }
        self.facts.bypass == Some(false) && self.owed()
    }

    pub(super) fn report(&mut self, frame: &V) {
        if !frame["parent_tool_use_id"].is_null() {
            return;
        }
        self.observed = true;
        if let Some(mode) = frame["permissionMode"].as_str().filter(|m| !m.is_empty()) {
            self.reported_ask = matches!(mode, ASK | "ask");
            self.reported_plan = mode == PLAN;
        }
        if frame["model"].is_string() {
            self.facts.model = frame["model"].clone();
        }
        if frame["fastMode"].is_boolean() {
            self.facts.fast = frame["fastMode"].clone();
        }
    }

    fn owed(&self) -> bool {
        self.explicit_full && self.observed && !self.reported_plan && self.interaction != Some(PLAN)
            && (self.facts.owed(self.applied,Instant::now())
                || self.facts.bypass == Some(false) && self.applied == Some(AUTO) && self.reported_ask)
    }

    fn apply(
        &mut self,
        wanted: &'static str,
        mut exchange: impl FnMut(&[&str]) -> Result<Vec<V>>,
    ) -> Result<()> {
        if wanted == PLAN {
            let previous = self.interaction.replace(PLAN);
            let result = exchange(&[PLAN]).and_then(|answers| {
                ensure!(
                    answers.len() == 1 && accepted(&answers[0]),
                    "Claude が計画モードへの切替を確認しませんでした"
                );
                Ok(())
            });
            if result.is_err() {
                self.interaction = previous;
            } else {
                self.applied = Some(PLAN);
            }
            return result;
        }
        self.applied = Some(self.facts.apply(wanted, exchange, Instant::now)?);
        self.reported_ask = false;
        self.reported_plan = false;
        self.interaction = Some(ASK);
        Ok(())
    }
}

fn bypass_refused(reply: &V) -> bool {
    matches!(
        reply.s("errorCode"),
        "bypass_disabled" | "bypass_restricted" | "bypass_not_launched"
    ) || [
        "bypassPermissions because it is disabled by settings",
        "bypassPermissions not supported in restricted mode",
        "session was not launched with --dangerously-skip",
    ]
    .iter()
    .any(|text| reply.s("error").contains(text))
}
fn accepted(reply: &V) -> bool {
    reply["subtype"] == "success" && reply["error"].is_null()
}

fn personal(c: &V, m: &V) -> bool {
    matches!(c.s("agent"), "claude"|"codex")
        && matches!(c.s("kind"), "home" | "chat")
        && c["room"].is_null()
        && !c.yes("githubScoped")
        && m["role"] == "owner"
        && m["source"].is_null()
        && m["item"].is_null()
        && matches!(m.s("purpose"), "" | "retry" | "continuation")
        && !context::command(m)
}

fn only_permission_changed(old: &V, new: &V, c: &V, m: &V) -> bool {
    if c["agent"] != "claude" || !personal(c, m)
        || m["purpose"] == "continuation"
        || c["permission_choice"] != "full-access"
        || new["permission"] != "full-access"
        || !matches!(
            old.s("permission"),
            "ask" | "accept-edits" | "auto" | "standard"
        )
        || old["agent"] != "claude"
        || c.s("session").is_empty()
        || old["localCaller"].is_null()
        || !matches!(old.s("launchArgs"), "" | "[]")
    {
        return false;
    }
    let mut expected = old.clone();
    expected["permission"] = new["permission"].clone();
    expected == *new
}

pub(crate) fn validate(c: &V, m: &V, settings: &V) -> Result<()> {
    if !m["interaction_mode"].is_null() {
        ensure!(
            personal(c, m)
                && c.s("agent")==m["interaction_agent"].as_str().unwrap_or("claude")
                && (c["agent"]!="codex" || !settings.s("model").trim().is_empty())
                && (m["interaction_permission"].is_null() || m["interaction_permission"]==settings["permission"])
                && settings["permission"] != "read"
                && matches!(settings.s("launchArgs"), "" | "[]")
                && matches!(m.s("interaction_mode"), PLAN | ASK),
            "計画モードの会話または権限が変わりました。実行条件を確認してください"
        );
    }
    Ok(())
}

fn answer(ids: &[String], replies: &mut [V], packet: &V) {
    let reply = &packet["response"];
    if packet["type"] == "control_response"
        && let Some(index) = ids.iter().position(|id| reply["request_id"] == id.as_str())
        && replies[index].is_null()
    {
        replies[index] = reply.clone();
    }
}

fn write_requests(
    steps: &[&str],
    mut current: impl FnMut() -> Result<()>,
    mut write: impl FnMut(V) -> Result<()>,
) -> Result<Vec<String>> {
    let mut ids = Vec::with_capacity(steps.len());
    for mode in steps {
        let id = uid();
        current()?;
        write(json!({"type":"control_request","request_id":id,
            "request":{"subtype":"set_permission_mode","mode":mode}}))?;
        ids.push(id);
    }
    Ok(ids)
}

impl Live {
    /// Write before the approval. Its acknowledgement is not confirmation
    /// that the process left Plan: re-establish the mode on the next input.
    pub(super) fn leave_approved_plan(&mut self, sink: &mut impl Sink,
        permission: Option<&mut live_permission::Pick>) -> Result<()> {
        if self.claude_mode.interaction != Some(PLAN) { return Ok(()); }
        let latest = sink.running_permission(self.pid(), &self.session)?;
        if latest.is_none() {
            sink.before_start()?;
        }
        self.claude_mode.reported_plan = false;
        self.claude_mode.interaction = Some(ASK);
        if let Some(pick) = permission
            && let Some(mode) = latest.as_deref()
            && mode != self.config.s("permission")
            && matches!(mode, "ask" | "accept-edits" | "auto" | "full-access")
        {
            self.poll_permission(pick, sink);
            if pick.pending() { return Ok(()); }
        }
        // Reacquire on the next send unless a tracked pick confirms the switch.
        self.claude_mode.live_unconfirmed = true;
        let mode = match latest.as_deref().unwrap_or_else(||self.config.s("permission")) {
            "accept-edits" if self.config["permission"] == "accept-edits" => "acceptEdits",
            "auto" if self.config["permission"] == "auto" => AUTO,
            _ => ASK,
        };
        self.write(json!({"type":"control_request","request_id":uid(),
            "request":{"subtype":"set_permission_mode","mode":mode}}))
    }

    pub(super) fn compatible(&self, c: &V, m: &V, config: &V) -> bool {
        if self.claude_mode.live_unconfirmed { return false; }
        if self.claude_mode.interaction == Some(PLAN)
            && m["interaction_mode"] != PLAN
            && (m["interaction_mode"] != ASK
                || config["permission"] == "standard"
                || config["permission"] == "full-access" && c["permission_choice"] != "full-access")
        {
            return false;
        }
        self.config == *config || only_permission_changed(&self.config, config, c, m)
    }

    pub(crate) fn prepare_claude(
        &mut self,
        c: &V,
        m: &V,
        permission: &str,
        sink: &mut impl Sink,
    ) -> Result<()> {
        self.claude_mode.explicit_full = personal(c,m) && permission == "full-access"
            && c["permission_choice"] == "full-access" && m["purpose"] != "continuation"
            && matches!(self.config.s("launchArgs"), "" | "[]");
        if !self.claude_mode.observed {
            self.claude_mode.facts.model = self.config["model"].clone();
            self.claude_mode.facts.fast = self.config["fastMode"].clone();
        }
        let wanted = if m["interaction_mode"] == PLAN {
            PLAN
        } else if self.config["permission"] != permission || self.claude_mode.owed()
            || self.claude_mode.interaction == Some(PLAN)
        {
            match permission {
                "full-access" if c["permission_choice"] == "full-access" => FULL,
                "ask" => ASK,
                "accept-edits" => "acceptEdits",
                "auto" => AUTO,
                _ => bail!("Claude の権限を確認してください"),
            }
        } else {
            return Ok(());
        };
        ensure!(
            self.agent == "claude"
                && personal(c, m)
                && permission != "read"
                && self.config["permission"] != "read",
            "Claude の権限を確認してください"
        );
        let mut state = std::mem::take(&mut self.claude_mode);
        let result = state.apply(wanted, |steps| self.switch_modes(steps, sink));
        self.claude_mode = state;
        result?;
        self.config["permission"] = json!(permission);
        Ok(())
    }

    // Both initial reports and steers retain the owner's explicit selection.
    pub(super) fn settle_fallback(&mut self, sink: &mut impl Sink) -> Result<bool> {
        if !self.claude_mode.owed() {
            return Ok(true);
        }
        let mut state = std::mem::take(&mut self.claude_mode);
        let outcome = state.apply(FULL, |steps| self.switch_modes_inner(steps, sink, true));
        self.claude_mode = state;
        if let Err(error) = outcome {
            self.claude_mode.applied = None;
            eprintln!("Claude の権限の代替を確認できませんでした。{error}");
            return Ok(false);
        }
        sink.event("claudePermission", self.applied().s("permission"))?;
        Ok(!self.deferred.iter().any(|v| v["type"]=="result"))
    }

    fn switch_modes(&mut self, steps: &[&str], sink: &mut impl Sink) -> Result<Vec<V>> {
        self.switch_modes_inner(steps, sink, false)
    }

    fn switch_modes_inner(&mut self, steps: &[&str], sink: &mut impl Sink, live: bool) -> Result<Vec<V>> {
        let ids = write_requests(steps, || sink.before_start(), |packet| self.write(packet))?;
        let mut replies = vec![V::Null; ids.len()];
        let start = Instant::now();
        while replies.iter().any(V::is_null) && start.elapsed() < Duration::from_secs(10) {
            match self.rx.recv_timeout(Duration::from_millis(250)) {
                Ok(packet) => {
                    // Session hooks can run before the first permission response.
                    // A notification cannot acknowledge the request or start a turn.
                    if packet["type"] == "system"
                        && matches!(packet.s("subtype"), "status" | "hook_started" | "hook_response" | "hook_progress")
                    {
                        sink.before_start()?;
                        continue;
                    }
                    // Work in the background keeps talking while the owner's
                    // next message first changes the permission.
                    if !live && self.late.is_some() && packet["type"] != "control_response" {
                        sink.before_start()?;
                        self.deferred.push_back(packet);
                        continue;
                    }
                    if live && packet["type"] != "control_response" {
                        // Preserve stream events in order. A permission card or
                        // terminal frame must be processed before another send.
                        let stop = matches!(packet.s("type"), "control_request"|"result");
                        self.deferred.push_back(packet);
                        if stop { break; }
                        continue;
                    }
                    ensure!(
                        packet["type"] == "control_response",
                        "Claude の権限変更中に別の応答がありました"
                    );
                    answer(&ids, &mut replies, &packet);
                }
                Err(RecvTimeoutError::Timeout) => sink.before_start()?,
                Err(_) => bail!("Claude の権限変更中に接続が終了しました"),
            }
        }
        sink.before_start()?;
        Ok(replies)
    }

    // The same writer that sends user messages also handles live mode changes.
    // Do not drain stdout here: tool requests, interrupts and results stay in order.
    pub(super) fn poll_permission(&mut self, pick: &mut live_permission::Pick, sink: &mut (impl Sink + ?Sized)) {
        let selected = match sink.running_permission(self.pid(), &self.session) {
            Ok(Some(mode)) => mode,
            Ok(None) => return,
            Err(e) => {
                eprintln!("実行中の権限を確認できませんでした。{e}");
                return;
            }
        };
        let plan = self.claude_mode.reported_plan || self.claude_mode.interaction == Some(PLAN);
        let Some(action) = pick.select(&self.agent, self.config.s("permission"), &selected,
            plan, Instant::now(), uid) else { return };
        if let live_permission::Action::Send(frame) = action {
            self.claude_mode.explicit_full = false;
            self.claude_mode.live_unconfirmed = true;
            if selected == "full-access" && self.claude_mode.facts.bypass == Some(false) {
                pick.abandon();
                self.finish_permission(pick, live_permission::Action::Deferred, sink);
                return;
            }
            // Refresh before the write as a newer pick may have raced this read.
            if sink.running_permission(self.pid(), &self.session).ok().flatten().as_ref() != Some(&selected) {
                pick.abandon();
                return;
            }
            if let Err(e) = self.write(frame) {
                eprintln!("Claude に権限を送信できませんでした。{e}");
                pick.abandon();
                self.finish_permission(pick, live_permission::Action::Deferred, sink);
            }
        } else {
            self.finish_permission(pick, action, sink);
        }
    }

    pub(super) fn finish_permission(&mut self, pick: &mut live_permission::Pick,
        action: live_permission::Action, sink: &mut (impl Sink + ?Sized)) {
        use live_permission::Action;
        let applied = action == Action::Applied;
        if self.agent == "claude" && applied && self.claude_mode.live_unconfirmed {
            let mode = match pick.selected.as_str() {
                "ask" => ASK,
                "full-access" => FULL,
                "auto" => AUTO,
                "accept-edits" => "acceptEdits",
                _ => return,
            };
            self.claude_mode.live_unconfirmed = false;
            self.claude_mode.applied = Some(mode);
            self.claude_mode.reported_ask = mode == ASK;
            if mode == FULL { self.claude_mode.facts.bypass = Some(true); }
            self.config["permission"] = json!(pick.selected);
        } else if action == Action::Refused {
            eprintln!("Claude の設定で権限の変更を拒否されました。");
            if pick.selected == "full-access" { self.claude_mode.facts.bypass = Some(false); }
        }
        let recorded = sink.permission_result(self.pid(), &self.session, &pick.selected, applied,
            action == Action::Deferred).unwrap_or_else(|error| {
                eprintln!("実行中の権限の結果を記録できませんでした。{error}");
                false
            });
        if applied && self.agent == "claude" && !recorded {
            // The process may have switched, but its mode no longer matches
            // the owner snapshot. Never steer or reuse it under that snapshot.
            self.claude_mode.live_unconfirmed = true;
            pick.uncertain = true;
        }
    }

    pub(crate) fn applied(&self) -> V {
        let mut settings = json!({"agent":self.config["agent"],"model":self.config["model"],
            "effort":self.config["effort"],"serviceTier":self.config["serviceTier"],
            "permission":self.config["permission"]});
        if let Some(mode) = self.claude_mode.applied {
            settings["permission"] = json!(match mode {
                FULL => "full-access",
                AUTO => "auto",
                "acceptEdits" => "accept-edits",
                PLAN => PLAN,
                _ => "ask",
            });
        }
        settings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> V {
        json!({"subtype":"success"})
    }
    fn denied() -> V {
        json!({"subtype":"error","errorCode":"bypass_not_launched"})
    }

    #[test]
    fn claude_mode_explicit_owner_and_unchanged_process() {
        let chat = json!({"kind":"home","agent":"claude","session":"existing","permission_choice":"full-access"});
        let owner = json!({"role":"owner","body":"hello"});
        let old = json!({"permission":"ask","agent":"claude","localCaller":"one","cwd":"project"});
        let mut new = old.clone();
        new["permission"] = json!("full-access");
        assert!(only_permission_changed(&old, &new, &chat, &owner));
        for (field, value) in [
            ("session", json!("")),
            ("permission_choice", V::Null),
            ("agent", json!("codex")),
            ("kind", json!("group")),
            ("githubScoped", json!(true)),
        ] {
            let mut other = chat.clone();
            other[field] = value;
            assert!(!only_permission_changed(&old, &new, &other, &owner));
        }
        for message in [
            json!({"role":"peer"}),
            json!({"role":"owner","body":"/compact"}),
            json!({"role":"automation"}),
            json!({"role":"owner","source":"other"}),
        ] {
            assert!(!only_permission_changed(&old, &new, &chat, &message));
        }
        let mut read = old.clone();
        read["permission"] = json!("read");
        assert!(!only_permission_changed(&read, &new, &chat, &owner));
        for field in [
            "localCaller",
            "cwd",
            "tools",
            "model",
            "agent",
            "permission",
        ] {
            let mut other = new.clone();
            other[field] = json!("other");
            assert!(!only_permission_changed(&old, &other, &chat, &owner));
        }
    }

    #[test]
    fn root_refusal_requires_first_init_and_explicit_selection() {
        let mut state = State {explicit_full:true, ..Default::default()};
        let root = json!({"permissionMode":"default"});
        assert!(!state.root_init(&json!({"permissionMode":"default","parent_tool_use_id":"child"}),"full-access"));
        assert!(state.root_init(&root,"full-access"));
        state.apply(FULL, |steps| {
            assert_eq!(steps, [ASK,AUTO]);
            Ok(vec![ok(),ok()])
        }).unwrap();
        assert!(!state.root_init(&json!({"permissionMode":"auto"}),"full-access"));
        assert!(state.root_init(&root,"full-access"));
        for first in [json!({}), json!({"permissionMode":"plan"}), json!({"permissionMode":FULL})] {
            let mut s = State {explicit_full:true, ..Default::default()};
            assert!(!s.root_init(&first,"full-access"));
            assert!(!s.root_init(&root,"full-access"));
        }
        assert!(!State::default().root_init(&root,"full-access"));
    }

    #[test]
    fn claude_current_report_during_steer() {
        let mut state = State {explicit_full:true, ..Default::default()};
        assert!(state.root_init(&json!({"permissionMode":"default"}),"full-access"));
        state.report(&json!({"permissionMode":"plan"}));
        assert!(!state.owed());
        state.report(&json!({"permissionMode":"default"}));
        assert!(state.owed());
        state.apply(FULL, |_| Ok(vec![ok(),ok()])).unwrap();
        assert!(!state.owed());
        state.report(&json!({"permissionMode":"plan"}));
        assert!(!state.owed());
        state.report(&json!({"permissionMode":"default"}));
        assert!(state.owed());
        state.explicit_full=false;
        assert!(!state.owed());
    }

    #[test]
    fn claude_mode_ladder_in_wire_order() -> Result<()> {
        let mut state = State::default();
        state.apply(FULL, |modes| {
            assert_eq!(modes, [ASK, AUTO, FULL]);
            let ids = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
            let mut replies = vec![V::Null; 3];
            for (id, mut reply) in [
                ("other", ok()),
                ("c", denied()),
                ("b", ok()),
                ("c", ok()),
                ("a", ok()),
            ] {
                reply["request_id"] = json!(id);
                answer(
                    &ids,
                    &mut replies,
                    &json!({"type":"control_response","response":reply}),
                );
            }
            Ok(replies)
        })?;
        assert_eq!(state.applied, Some(AUTO));
        state.apply(FULL, |modes| {
            assert_eq!(modes, [ASK, AUTO]);
            Ok(vec![
                ok(),
                json!({"subtype":"error","errorCode":"auto_mode_settings"}),
            ])
        })?;
        assert_eq!(state.applied, Some(ASK));
        assert_eq!(state.facts.steps(FULL,Instant::now()), vec![ASK]);
        Ok(())
    }

    #[test]
    fn claude_mode_unknown_after_success_and_after_newer_choice() -> Result<()> {
        let mut state = State::default();
        assert!(
            state
                .apply(FULL, |_| Ok(vec![ok(), V::Null, denied()]))
                .is_err()
        );
        assert_eq!(state.applied, None);
        assert_eq!(state.facts.bypass, Some(false));
        let mut state = State::default();
        state.apply(FULL, |_| Ok(vec![V::Null, V::Null, ok()]))?;
        assert_eq!(state.applied, Some(FULL));
        let mut sent = vec![];
        let mut current = true;
        let result = state.apply(FULL, |steps| {
            write_requests(
                steps,
                || {
                    ensure!(current, "owner changed before write");
                    Ok(())
                },
                |packet| {
                    sent.push(packet);
                    Ok(())
                },
            )?;
            current = false;
            Ok(vec![denied()])
        });
        assert!(result.is_err());
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["type"], "control_request");
        assert!(sent[0]["request_id"].is_string());
        assert_eq!(
            sent[0]["request"],
            json!({"subtype":"set_permission_mode","mode":FULL})
        );
        assert_eq!(state.facts.bypass, Some(false));
        Ok(())
    }

    #[test]
    fn claude_mode_plan_failure_restores_absent_and_previous() -> Result<()> {
        for previous in [None, Some(ASK), Some(PLAN)] {
            let mut state = State {
                interaction: previous,
                applied: previous,
                ..Default::default()
            };
            for reply in [
                V::Null,
                denied(),
                json!({"subtype":"success","error":"conflict"}),
            ] {
                assert!(
                    state
                        .apply(PLAN, |steps| {
                            assert_eq!(steps, [PLAN]);
                            Ok(vec![reply.clone()])
                        })
                        .is_err()
                );
                assert_eq!(state.interaction, previous);
                assert_eq!(state.applied, previous);
            }
            assert!(state.apply(PLAN, |_| bail!("closed")).is_err());
            assert_eq!(state.interaction, previous);
            state.apply(PLAN, |_| Ok(vec![ok()]))?;
            assert_eq!(state.interaction, Some(PLAN));
            state.apply(ASK, |steps| {
                assert_eq!(steps, [ASK]);
                Ok(vec![ok()])
            })?;
            assert_eq!(state.interaction, Some(ASK));
        }
        Ok(())
    }
}
