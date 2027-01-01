//! Claude -p has a single writer. Only the owner of a fresh, personal turn can
//! change its mode. An inconclusive switch aborts the turn before submitting text.
use super::*;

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
    bypass: Option<bool>,
    auto_disabled: bool,
    interaction: Option<&'static str>,
    applied: Option<&'static str>,
}

impl State {
    pub(super) fn init(&mut self, frame: &V, permission: &str) {
        if self.bypass.is_none()
            && permission == "full-access"
            && self.interaction != Some(PLAN)
            && frame["parent_tool_use_id"].is_null()
            && let Some(mode) = frame["permissionMode"].as_str()
            && !matches!(mode, "" | PLAN)
        {
            self.bypass = Some(mode == FULL);
        }
    }

    fn steps(&self) -> Vec<&'static str> {
        if self.bypass == Some(true) {
            return vec![FULL];
        }
        let mut modes = vec![ASK];
        if !self.auto_disabled {
            modes.push(AUTO);
        }
        if self.bypass.is_none() {
            modes.push(FULL);
        }
        modes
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
        let modes = if wanted == FULL {
            self.steps()
        } else {
            vec![wanted]
        };
        let replies = exchange(&modes)?;
        let mut applied = None;
        let mut unknown = false;
        for (index, &mode) in modes.iter().enumerate() {
            let Some(reply) = replies.get(index) else {
                unknown = true;
                continue;
            };
            if accepted(reply) {
                if mode == FULL {
                    self.bypass = Some(true);
                }
                if mode == AUTO {
                    self.auto_disabled = false;
                }
                applied = Some(mode);
                unknown = false;
            } else if reply["subtype"] == "error" && mode == FULL && bypass_refused(reply) {
                self.bypass = Some(false);
            } else if reply["subtype"] == "error" && mode == AUTO && wanted == FULL {
                self.auto_disabled = reply["errorCode"] == "auto_mode_settings"
                    || reply.s("error").contains("auto mode disabled by settings");
            } else {
                unknown = true;
            }
        }
        ensure!(
            !unknown,
            "Claude の権限の適用結果が不明なため送信を中止しました"
        );
        if modes == [FULL] && self.bypass == Some(false) {
            // It changed its settings since accepting Full access. Each write
            // below repeats the turn and policy checks, including this retry.
            return self.apply(FULL, exchange);
        }
        self.applied = Some(applied.context("Claude が権限の変更を拒否しました")?);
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
    pub(super) fn leave_approved_plan(&mut self, sink: &mut impl Sink) -> Result<()> {
        if self.claude_mode.interaction==Some(PLAN) {
            sink.before_start()?;
            // Keep prompting for individual tools if the actual build
            // permission is inherited or broader than an explicit Ask.
            let mode = match self.config.s("permission") {
                "accept-edits"=>"acceptEdits",
                "auto"=>AUTO,
                _=>ASK,
            };
            let _ = self.write(json!({"type":"control_request","request_id":uid(),
                "request":{"subtype":"set_permission_mode","mode":mode}}));
        }
        Ok(())
    }

    pub(super) fn compatible(&self, c: &V, m: &V, config: &V) -> bool {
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
        let wanted = if m["interaction_mode"] == PLAN {
            PLAN
        } else if self.config["permission"] != permission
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

    fn switch_modes(&mut self, steps: &[&str], sink: &mut impl Sink) -> Result<Vec<V>> {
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
        assert_eq!(state.steps(), vec![ASK]);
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
        assert_eq!(state.bypass, Some(false));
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
        assert_eq!(state.bypass, Some(false));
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
