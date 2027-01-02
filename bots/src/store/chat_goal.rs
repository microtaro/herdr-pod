// Only observe events the current provider already emits. A goal report conveys
// state, never permission to use a host API or invoke a same-named skill.
use super::*;

#[derive(Default)]
pub(crate) struct Capture {
    grok: bool,
    session: String,
    agent: String,
    builtin: Option<bool>,
    change: Option<V>,
    usage: Option<V>,
    claude_input: Option<(String, i64)>,
}

fn unique_goal(list: &V) -> Option<&V> {
    let mut rows = list.as_array()?.iter().filter(|v| v["name"] == "goal");
    let row = rows.next()?;
    rows.next().is_none().then_some(row)
}

fn codex(params: &V, cleared: bool) -> Option<V> {
    if cleared {
        return Some(V::Null);
    }
    let goal = &params["goal"];
    if !["createdAt", "updatedAt", "timeUsedSeconds", "tokensUsed"]
        .iter()
        .all(|k| goal[*k].is_number())
        || !(goal["tokenBudget"].is_null() || goal["tokenBudget"].is_number())
        || !matches!(
            goal.s("status"),
            "active" | "paused" | "blocked" | "complete" | "budgetLimited" | "usageLimited"
        )
    {
        return None;
    }
    report(
        goal.s("objective"),
        goal.s("status"),
        goal.n("timeUsedSeconds"),
    )
}

fn report(text: &str, status: &str, seconds: i64) -> Option<V> {
    let text = text.trim();
    (!text.is_empty() && text.len() <= 32000).then(
        || json!({"objective":text,"status":status,"seconds":seconds.max(0),"reported":now()}),
    )
}

fn claude(v: &V) -> Option<V> {
    let msg = &v["message"];
    if v["type"] != "assistant"
        || !v["parent_tool_use_id"].is_null()
        || msg["model"] != "<synthetic>"
    {
        return None;
    }
    let text = msg["content"]
        .as_array()?
        .iter()
        .filter(|p| p["type"] == "text")
        .map(|p| p.s("text"))
        .collect::<String>();
    let text = text.trim();
    if text.starts_with("Goal cleared") || text.starts_with("No goal set") {
        return Some(V::Null);
    }
    if let Some(content) = text.strip_prefix("Goal set: ") {
        return report(content, "active", 0);
    }
    let (content, suffix) = text
        .strip_prefix("Goal active: ")?
        .strip_suffix(')')?
        .rsplit_once(" (")?;
    if suffix != "not yet evaluated" {
        let count = suffix
            .strip_suffix(" turns")
            .or_else(|| suffix.strip_suffix(" turn"))?;
        count.parse::<u64>().ok()?;
    }
    report(content, "active", 0)
}

fn acp(agent: &str, u: &V) -> Option<V> {
    match (agent, u.s("sessionUpdate")) {
        ("opencode" | "opencode2", "session_info_update") => {
            let goal = u["_meta"].get("opencode/goal")?;
            if goal.is_null() {
                return Some(V::Null);
            }
            if goal.s("id").is_empty()
                || !matches!(goal.s("status"), "active" | "paused" | "complete")
            {
                return None;
            }
            report(goal.s("objective"), goal.s("status"), 0)
        }
        ("grok", "goal_updated") if u["goal_id"].is_string() && u["objective"].is_string() => {
            let status = match u.s("status") {
                "cleared" => return Some(V::Null),
                "active" | "complete" | "blocked" => u.s("status"),
                "user_paused" | "back_off_paused" | "no_progress_paused" | "infra_paused"
                | "doom_loop_paused" => "paused",
                "budget_limited" => "budgetLimited",
                _ => return None,
            };
            if u.s("goal_id").is_empty()
                || ["tokens_used", "elapsed_ms", "token_budget"]
                    .iter()
                    .any(|k| !u[*k].is_null() && !u[*k].is_u64())
            {
                return None;
            }
            let mut goal = report(u.s("objective"), status, u.n("elapsed_ms") / 1000)?;
            goal["id"] = json!(hash(u.s("goal_id")));
            Some(goal)
        }
        _ => None,
    }
}

fn check_reason(objective: &str, v: &V) -> Option<String> {
    if !v["parent_tool_use_id"].is_null()
        || !(v["isMeta"] == true
            || v["isSynthetic"] == true
            || v["isCompactSummary"] == true
            || v["origin"]["kind"] == "task-notification")
    {
        return None;
    }
    let parts = v["message"]["content"].as_array()?;
    if parts.len() != 1 || parts[0]["type"] != "text" {
        return None;
    }
    let text = parts[0].s("text");
    let reason = if let Some(check) =
        text.strip_prefix(&format!("Goal check-in: «{objective}» is still active"))
    {
        check
            .strip_prefix(", and ")
            .or_else(|| check.strip_prefix(". "))?
            .lines()
            .next()?
    } else {
        let feedback = text.strip_prefix(&format!("Stop hook feedback:\n[{objective}]: "))?;
        if feedback.contains("\n[") {
            return None;
        }
        feedback
    };
    (!reason.trim().is_empty()).then(|| cut(reason.trim(), 4000))
}

impl Capture {
    fn bind(&mut self, agent: &str, id: &str) {
        if self.session != id || self.agent != agent {
            self.session = id.to_owned();
            self.agent = agent.to_owned();
            self.change = None;
            self.builtin = None;
            self.usage = None;
            self.claude_input = None;
        }
    }
    fn context(&mut self, agent: &str, id: &str, used: i64, window: i64) {
        if id.is_empty() || id.len() > 300 || used <= 0 {
            return;
        }
        self.bind(agent, id);
        self.usage = Some(if window > 0 {
            json!({"used":used,"window":window})
        } else {
            V::Null
        });
    }
    /// What Codex is working towards by itself right now.
    pub(crate) fn pursuing(&self) -> Option<&str> {
        let goal = self.change.as_ref()?;
        (self.agent == "codex" && goal["status"] == "active").then(|| goal.s("objective"))
    }
    // Called only after the open thread and turn have been checked.
    pub(crate) fn codex_usage(&mut self, p: &V) {
        let usage = &p["tokenUsage"];
        self.context(
            "codex",
            p.s("threadId"),
            usage["last"].n("totalTokens"),
            usage.n("modelContextWindow"),
        );
    }
    fn claude_state(&mut self, session: &str, v: &V) {
        if session.is_empty() || v["session_id"] != session || !v["parent_tool_use_id"].is_null() {
            return;
        }
        match v.s("type") {
            "assistant" if v["message"]["model"] != "<synthetic>" => {
                let usage = &v["message"]["usage"];
                let used = [
                    "input_tokens",
                    "cache_creation_input_tokens",
                    "cache_read_input_tokens",
                ]
                .iter()
                .fold(0i64, |n, k| n.saturating_add(usage.n(k).max(0)));
                if used > 0 {
                    self.bind("claude", session);
                    self.claude_input = Some((v["message"].s("model").to_owned(), used));
                    self.usage = Some(V::Null);
                }
            }
            "result" if self.session == session => {
                if let Some((model, used)) = self.claude_input.take() {
                    let size = v["modelUsage"][model.as_str()].n("contextWindow");
                    self.context("claude", session, used, size);
                }
            }
            "system" if v["subtype"] == "compact_boundary" => {
                self.bind("claude", session);
                self.claude_input = None;
                self.usage = Some(V::Null);
            }
            "user" if self.session == session && self.agent == "claude" => {
                if let Some(goal) = self.change.as_mut().filter(|g| g.is_object())
                    && let Some(reason) = check_reason(goal.s("objective"), v)
                {
                    goal["checks"] = json!(goal.n("checks").saturating_add(1));
                    goal["lastCheck"] = json!(reason);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn initialized(&mut self, init: &V) {
        let meta = &init["_meta"];
        self.grok = meta["grokShell"] == true
            && meta["availableCommands"].as_array().is_some_and(|items| {
                items.iter().all(|v| v["name"].is_string())
                    && items.iter().any(|v| v["name"] == "goal")
            });
    }
    pub(crate) fn observe(&mut self, agent: &str, session: &str, v: &V) {
        let p = &v["params"];
        let u = &p["update"];
        if agent == "claude" {
            self.claude_state(session, v);
        }
        if matches!(agent, "agy" | "grok" | "opencode" | "opencode2")
            && v["method"] == "session/update"
            && p["sessionId"] == session
            && u["sessionUpdate"] == "usage_update"
            && p["_meta"]["isReplay"] != true
        {
            self.context(agent, session, u.n("used"), u.n("size"));
        }
        let (id, change) = match agent {
            "codex" if matches!(v.s("method"), "thread/goal/updated" | "thread/goal/cleared") => (
                p.s("threadId"),
                codex(p, v["method"] == "thread/goal/cleared"),
            ),
            "claude" if v["type"] == "assistant" => (v.s("session_id"), claude(v)),
            "agy" | "grok" | "opencode" | "opencode2"
                if v["method"] == "session/update" && p["_meta"]["isReplay"] != true =>
            {
                (p.s("sessionId"), acp(agent, u))
            }
            _ => return,
        };
        if id.is_empty() || id.len() > 300 || (!session.is_empty() && session != id) {
            return;
        }
        let commands =
            matches!(agent, "agy" | "grok") && u["sessionUpdate"] == "available_commands_update";
        if change.is_none() && !commands {
            return;
        }
        self.bind(agent, id);
        if commands {
            self.builtin = Some(unique_goal(&u["availableCommands"]).is_some_and(|cmd| {
                match agent {
                    "agy" => {
                        cmd["description"] == "Run until the specified goal is completely finished."
                    }
                    "grok" => {
                        self.grok
                            && ["path", "scope", "workflowSource"]
                                .iter()
                                .all(|key| cmd["_meta"].get(*key).is_none())
                    }
                    _ => false,
                }
            }));
        }
        if let Some(change) = change {
            self.change = Some(change);
        }
    }
    pub(crate) fn save(&self, db: &Store, id: &str, pid: u32) -> Result<()> {
        if self.session.is_empty() {
            return Ok(());
        }
        let c = db.chat(id)?;
        if c["agent"] != self.agent
            || c["pid"] != pid
            || c["session"] != self.session
            || !matches!(c.s("kind"), "home" | "chat")
            || !c["room"].is_null()
            || context::github_chat(db, id)?
        {
            return Ok(());
        }
        let prior = read(db, &c)?;
        let current = self.change.as_ref().unwrap_or(&prior["goal"]);
        let usage = self.usage.as_ref().unwrap_or(&prior["usage"]);
        let live = if self.builtin == Some(true) {
            Some(live(db, &c)?)
        } else {
            None
        };
        let data = json!({"chat":id,"agent":c["agent"],"scope":scope(&c),"live":live,"usage":usage,"model":c["model"],
            "builtin":self.builtin==Some(true),"goal":current});
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('chat.goal/'||?,?)",
            params![id, data.to_string()],
        )?;
        Ok(())
    }
}
fn scope(c: &V) -> String {
    hash(
        &json!([
            c["id"],
            c["bot"],
            c["cwd"],
            c["session"],
            c["launch"],
            c["agent"]
        ])
        .to_string(),
    )
}
fn live(db: &Store, c: &V) -> Result<String> {
    let bot = db.bot(c.s("bot"))?;
    let settings = provider::settings(c, &bot, &V::Null);
    Ok(hash(
        &json!([scope(c), c["pid"], c["token"], settings]).to_string(),
    ))
}
// A home switch belongs to the next independent message. A goal action
// must never detach the running session or consume the pending switch.
pub(crate) fn switching_home(c: &V) -> bool {
    c["kind"] == "home" && (!c["switch_permission"].is_null() || !c["pending_agent"].is_null())
}

pub(crate) fn read(db: &Store, c: &V) -> Result<V> {
    let Some(row) = db
        .rows(
            "SELECT value FROM settings WHERE name='chat.goal/'||?",
            [c.s("id")],
        )?
        .pop()
    else {
        return Ok(V::Null);
    };
    let mut data = serde_json::from_str::<V>(row.s("value")).unwrap_or_default();
    if c.s("session").is_empty() || data["scope"] != scope(c) {
        return Ok(V::Null);
    }
    if data["model"] != c["model"] {
        data["usage"] = V::Null;
    }
    if switching_home(c)
        || !data.yes("builtin")
        || c.n("pid") < 1
        || !matches!(c.s("agent"), "agy" | "grok")
        || data["live"] != live(db, c)?
    {
        data["builtin"] = json!(false);
    }
    Ok(data)
}

pub(crate) fn receipt(db: &Store, c: &V, p: &V) -> Result<String> {
    let state = read(db, c)?;
    let objective = p.s("body").strip_prefix("/goal ").unwrap_or("").trim();
    ensure!(
        state.yes("builtin")
            && state["live"] == p["goalScope"]
            && c["bot"] == p["botId"]
            && matches!(c.s("kind"), "home" | "chat")
            && !context::github_chat(db, c.s("id"))?
            && !p.yes("firstMessage")
            && p["importPlan"].is_null()
            && !objective.is_empty()
            && p["attachments"].as_array().is_some_and(Vec::is_empty),
        "目標の入力先を確認できません。会話を開き直してください"
    );
    if !p["goalAction"].is_null() {
        let goal = &state["goal"];
        ensure!(
            p["goalAction"] == objective
                && p["expectedGoal"] == *goal
                && goal.is_object()
                && goal["status"] != "complete"
                && (objective == "clear"
                    || objective == "resume"
                        && c["agent"] == "grok"
                        && matches!(goal.s("status"), "paused" | "blocked" | "usageLimited")),
            "目標の状態が変わりました"
        );
    }
    Ok(format!(
        "goal/{}/{}",
        stamp(&state, p.s("body")),
        p["nonce"].as_str().map(str::to_owned).unwrap_or_else(uid)
    ))
}

// Pin a provider action to both the selected live session and its reported goal.
// Normal typed messages, including slash text, retain their original nonce.
fn stamp(state: &V, body: &str) -> String {
    hash(&json!([state["live"], state["goal"], body]).to_string())
}
pub(crate) fn guarded(message: &V) -> bool {
    message["role"] == "owner" && message.s("nonce").starts_with("goal/")
}
pub(crate) fn verify_delivery(db: &Store, c: &V, m: &V, pid: u32, capture: &Capture) -> Result<()> {
    if !guarded(m) {
        return Ok(());
    }
    let state = read(db, c)?;
    ensure!(
        c["id"] == m["chat"]
            && c["pid"] == pid
            && state.yes("builtin")
            && c["session"] == capture.session
            && c["agent"] == capture.agent
            && capture.builtin == Some(true)
            && capture.change.as_ref().is_none_or(|g| g == &state["goal"])
            && !context::github_chat(db, c.s("id"))?
            && context::person_command(c, m)
            && m["attachments"] == "[]"
            && m.s("nonce")
                .starts_with(&format!("goal/{}/", stamp(&state, m.s("body")))),
        "実行先、組込機能または目標が変わりました。操作を選び直してください"
    );
    Ok(())
}
