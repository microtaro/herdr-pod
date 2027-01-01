//! Orca 1.4.329 ai-vault/scanners/{codex,claude,antigravity}.
use super::*;

fn field<'a>(row: &'a V, key: &str) -> Option<&'a str> {
    row[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn timestamp(conn: &Connection, value: &V) -> Option<i64> {
    if let Some(n) = value.as_f64() {
        let ms = if n > 1e12 { n } else { n * 1000.0 };
        return (ms > 0.0 && ms <= 8.64e15).then_some(ms as i64);
    }
    let s = value.as_str()?;
    let t = super::super::iso_ms(conn, s).ok()?;
    // iso_ms rounds up a --since cutoff. Recorded times truncate like Date.
    let extra = s.split_once('.').is_some_and(|(_, tail)| {
        tail.bytes()
            .take_while(u8::is_ascii_digit)
            .skip(3)
            .any(|n| n != b'0')
    });
    Some(t - i64::from(extra))
}

pub(super) fn title(text: &str) -> String {
    let mut s = String::new();
    for word in text.split_whitespace() {
        if !s.is_empty() {
            s.push(' ');
        }
        s.extend(word.chars().take(97));
        if s.encode_utf16().count() > 96 {
            while s.encode_utf16().count() > 93 {
                s.pop();
            }
            s.push_str("...");
            break;
        }
    }
    s
}

fn user_text(mut s: &str) -> Option<String> {
    s = s.trim();
    // context::Plan::render puts the entire current state, memory, skills,
    // quoted room history and protocol before the actual speaker's turn.
    if s.starts_with("今回の状態 ") || s.starts_with("この会話の相手は GitHub の依頼者です。")
    {
        let (_, turn) = s.rsplit_once("\n今回の発言者 ")?;
        s = turn.split_once('\n')?.1.trim();
    }
    if let Some(command) = s.strip_prefix("<user_shell_command>\n<command>\n") {
        return Some(format!(
            "!{}",
            command.split_once("\n</command>\n<result>")?.0
        ));
    }
    if [
        "# AGENTS.md instructions",
        "<INSTRUCTIONS>",
        "<environment_context>",
        "<user_shell_command>",
        "<codex_internal_context",
        "<current_datetime",
        "<goal_context",
        "<system-reminder",
        "<task-notification",
        "<teammate-message",
        "<agent-message",
        "<cross-session-message",
        "<local-command-",
        "<bash-",
        "<command-",
        "<mcp-",
        "<user-prompt-submit-hook",
        "<ide_opened_file>",
        "<ide_selection>",
        "<terminal name=",
        "<browser tabGroupId=",
        "<browser_instruction>",
        "<turn_aborted>",
        "<subagent_notification>",
        "<skill>",
        "<pod-first-run>",
        "あなたは Herdr Pod の ",
        "[Request interrupted",
        "This session is being continued from a previous conversation",
    ]
    .iter()
    .any(|prefix| s.starts_with(prefix))
    {
        return None;
    }
    for (opening, closing) in [
        ("<orca_context>", "</orca_context>"),
        ("<orca-first-run>", "</orca-first-run>"),
    ] {
        if s.starts_with(opening) {
            s = s.split_once(closing)?.1.trim();
        }
    }
    if s.starts_with(['#', '<']) {
        s = ["\n## My request:\n", "\n## My request for Codex:\n"]
            .iter()
            .filter_map(|marker| s.rsplit_once(marker).map(|(_, text)| text.trim()))
            .filter(|text| !text.is_empty())
            .min_by_key(|text| text.len())
            .unwrap_or(s);
    }
    (!s.is_empty()).then(|| s.to_owned())
}

// Explicitly allow text blocks only. Never recurse into results, tool calls,
// attachments, analysis, or request blobs that also contain a "text" member.
fn body(role: &str, content: &V) -> String {
    let mut result = String::new();
    for item in content
        .as_array()
        .map_or(std::slice::from_ref(content), Vec::as_slice)
    {
        let text = match field(item, "type") {
            Some("input_text" | "output_text" | "text") => field(item, "text"),
            None => item.as_str().or_else(|| field(item, "text")),
            _ => None,
        };
        let Some(text) = text else { continue };
        let cleaned;
        let part = if role == "user" {
            let Some(request) = user_text(text) else {
                continue;
            };
            cleaned = request;
            &cleaned
        } else {
            text.trim()
        };
        if !part.is_empty() {
            if !result.is_empty() {
                result.push('\n');
            }
            result.push_str(part);
        }
    }
    result
}

#[derive(Default)]
pub(super) struct Parser {
    id: Option<String>,
    cwd: Option<String>,
    branch: Option<String>,
    title: Option<String>,
    generated: Option<String>,
    updated: Option<i64>,
    seen_meta: bool,
    paginated: bool,
    ignore: bool,
    matched_bucket: bool,
    messages: Vec<Message>,
    bytes: usize,
}

impl Parser {
    pub(super) fn push(&mut self, db: &Connection, src: &Source, row: &V) -> Result<()> {
        if self.ignore {
            return Ok(());
        }
        let time = timestamp(
            db,
            if src.agent == "agy" {
                &row["created_at"]
            } else {
                &row["timestamp"]
            },
        );
        self.updated = self.updated.max(time);
        let kind = field(row, "type").unwrap_or_default();
        let (role, text) = match src.agent {
            "codex" => {
                let p = &row["payload"];
                match (kind, field(p, "type")) {
                    ("session_meta", _) if !self.seen_meta => {
                        self.seen_meta = true;
                        let source = &p["source"];
                        let thread = field(p, "thread_source").or_else(|| field(p, "threadSource"));
                        self.ignore = thread != Some("user")
                            && (source == "internal"
                                || source.get("internal").is_some()
                                || matches!(
                                    thread,
                                    Some("guardian_review" | "memory_consolidation")
                                )
                                || source["subagent"]
                                    .as_object()
                                    .is_some_and(|s| !s.contains_key("thread_spawn")));
                        self.paginated = p["history_mode"] == "paginated";
                        self.id = field(p, "id").map(str::to_owned);
                        self.cwd = field(p, "cwd").map(str::to_owned);
                        self.branch = field(&p["git"], "branch").map(str::to_owned);
                        self.title = ["title", "thread_name", "threadName"]
                            .iter()
                            .find_map(|k| field(p, k))
                            .map(title);
                        return Ok(());
                    }
                    ("turn_context", _) | ("event_msg", Some("thread_settings_applied")) => {
                        if kind == "event_msg"
                            && !p["thread_id"].is_null()
                            && p["thread_id"].as_str() != self.id.as_deref()
                        {
                            return Ok(());
                        }
                        let settings = if kind == "turn_context" {
                            p
                        } else {
                            &p["thread_settings"]
                        };
                        if let Some(cwd) = field(settings, "cwd") {
                            self.cwd = Some(cwd.to_owned());
                        }
                        return Ok(());
                    }
                    ("response_item", Some("message")) if !self.paginated => {
                        let role = match field(p, "role") {
                            Some("user") => "user",
                            Some("assistant") => "assistant",
                            _ => return Ok(()),
                        };
                        (role, body(role, &p["content"]))
                    }
                    ("event_msg", Some("item_completed")) if self.paginated => {
                        let item = &p["item"];
                        let role = match field(item, "type") {
                            Some("UserMessage" | "user_message") => "user",
                            Some("AgentMessage" | "agent_message") => "assistant",
                            _ => return Ok(()),
                        };
                        (role, body(role, &item["content"]))
                    }
                    ("event_msg", Some("user_message" | "agent_message")) => {
                        let role = if p["type"] == "user_message" {
                            "user"
                        } else {
                            "assistant"
                        };
                        (role, body(role, &p["message"]))
                    }
                    _ => return Ok(()),
                }
            }
            "claude" => {
                if let Some(id) = field(row, "sessionId") {
                    self.id = Some(id.to_owned());
                }
                if !self.matched_bucket
                    && let Some(cwd) = field(row, "cwd")
                {
                    let encoded = cwd
                        .trim_end_matches(['/', '\\'])
                        .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
                    self.matched_bucket = src
                        .path
                        .parent()
                        .is_some_and(|p| p.ends_with(&encoded) && !encoded.is_empty());
                    if self.matched_bucket || self.cwd.is_none() {
                        self.cwd = Some(cwd.to_owned());
                    }
                }
                if (time.is_none() || self.updated == time)
                    && let Some(branch) = field(row, "gitBranch")
                {
                    self.branch = Some(branch.to_owned());
                }
                let role = match kind {
                    "custom-title" => {
                        self.title = field(row, "customTitle").map(title);
                        return Ok(());
                    }
                    "ai-title" => {
                        self.generated = field(row, "aiTitle").map(title);
                        return Ok(());
                    }
                    "user" => "user",
                    "assistant" => "assistant",
                    _ => return Ok(()),
                };
                let m = &row["message"];
                if row["isMeta"] == true
                    || m["model"] == "<synthetic>"
                    || field(m, "role").is_some_and(|r| r != role)
                {
                    return Ok(());
                }
                (role, body(role, &m["content"]))
            }
            "agy" => {
                let Some(content) = field(row, "content") else {
                    return Ok(());
                };
                match (field(row, "source"), kind) {
                    (Some("USER_EXPLICIT" | "USER"), "USER_INPUT" | "REQUEST") => {
                        let request = content
                            .split_once("<USER_REQUEST>")
                            .map(|(_, s)| s.rsplit_once("</USER_REQUEST>").map_or(s, |(s, _)| s))
                            .unwrap_or(content);
                        ("user", user_text(request).unwrap_or_default())
                    }
                    (Some("MODEL"), "PLANNER_RESPONSE")
                        if !content.starts_with("The following is a <SYSTEM_MESSAGE>") =>
                    {
                        ("assistant", content.to_owned())
                    }
                    _ => return Ok(()),
                }
            }
            _ => return Ok(()),
        };
        if !text.is_empty() {
            self.bytes += text.len();
            ensure!(
                self.bytes <= 32 * 1024 * 1024 && self.messages.len() < MAX_ENTRIES,
                "履歴の本文量の上限を超えました"
            );
            self.messages.push(Message {
                role,
                text,
                timestamp: time,
            });
        }
        Ok(())
    }

    pub(super) fn finish(self, src: &Source) -> Option<Session> {
        if self.ignore {
            return None;
        }
        let mut users = self.messages.iter().filter(|m| m.role == "user");
        let first = users.next();
        if self.messages.len() <= 6
            && users.next().is_none()
            && first.is_some_and(|m| {
                m.text
                    .starts_with("Name this chat from the user's first request.")
                    || m.text
                        .starts_with("Clean up text someone dictated by voice.")
            })
        {
            return None;
        }
        let mut cwd = self.cwd;
        let mut native = true;
        let id = if src.agent == "agy" {
            let brain = src.path.ancestors().find(|p| p.ends_with("brain"))?;
            native = brain.parent()?.ends_with("antigravity-cli");
            let id = src
                .path
                .strip_prefix(brain)
                .ok()?
                .iter()
                .next()?
                .to_str()?
                .to_owned();
            cwd = src.metadata.workspaces.get(&id).cloned().flatten();
            id
        } else if let Some(id) = self.id {
            id
        } else {
            let stem = src.path.file_stem()?.to_str()?;
            stem.get(stem.len().saturating_sub(36)..)
                .filter(|s| uuid::Uuid::parse_str(s).is_ok())
                .unwrap_or(stem)
                .to_owned()
        };
        let explicit = src
            .metadata
            .titles
            .get(&id)
            .cloned()
            .or(self.title)
            .or(self.generated);
        if id.is_empty() || id.len() > 512 || (self.messages.is_empty() && explicit.is_none()) {
            return None;
        }
        let title = explicit
            .or_else(|| first.map(|m| title(&m.text)))
            .unwrap_or_else(|| format!("{} {id}", src.agent));
        // A resume hint is display data, never a shell script. Only use safe
        // provider IDs, and never interpolate a transcript's untrusted cwd.
        let resume = (native
            && !id.starts_with('-')
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
        .then(|| {
            let invoke = match src.agent {
                "codex" => "codex resume",
                "claude" => "claude --resume",
                _ => "agy --conversation",
            };
            format!("{invoke} {id}")
        });
        Some(Session {
            id,
            title,
            cwd,
            branch: self.branch,
            updated: self.updated.unwrap_or(src.modified),
            messages: self.messages,
            resume,
        })
    }
}
