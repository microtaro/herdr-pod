//! Real stdio protocols. Each connection has one writer, one reader and at most one active turn.
use super::*;
mod claude_memory;
mod droid;
mod edits;
use base64::Engine;
pub use edits::Edits;
use std::{
    process::{Child, ChildStdin},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
};
pub const API_KEYS: [&str; 4] = [
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
];
pub fn validate(a: &str) -> Result<()> {
    ensure!(agents::ALL.contains(&a), "未対応の Agent です");
    Ok(())
}

pub struct Live {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<V>,
    seq: u64,
    agent: String,
    pub session: String,
    pub context: Option<context::Cache>,
    pub edits: Edits,
    pub compacted: bool,
    pub agy_instructions: bool,
    config: V,
    pub idle: u64,
    pub limit: Option<i64>,
    compact_available: Option<bool>,
}
#[derive(PartialEq, Eq)]
pub enum Approval {
    Deny,
    Once,
    Session,
}
pub trait Sink {
    fn selected_model(&mut self, _model: &str) {}
    fn codex_usage(&mut self, _p: &V, _thread: &str, _turn: &str) {}
    fn claude_usage(&mut self, _frame: &V, _session: &str) {}
    fn submitting(&mut self) -> Result<()> {
        Ok(())
    }
    fn accepted(&mut self) -> Result<()> {
        Ok(())
    }
    fn refused(&mut self, _transient: bool) -> Result<()> {
        Ok(())
    }
    fn edited(&mut self, _edits: &Edits) -> Result<()> {
        Ok(())
    }
    fn scoped(&mut self, description: &str) -> Result<Approval> {
        Ok(if self.approve(description)? {
            Approval::Once
        } else {
            Approval::Deny
        })
    }
    fn tick(&mut self) -> Result<()>;
    fn event(&mut self, kind: &str, body: &str) -> Result<()>;
    fn approve(&mut self, description: &str) -> Result<bool>;
    fn answer_written(&mut self, _ok: bool) {}
    fn ask(&mut self, _questions: &V) -> Result<Option<Vec<String>>> {
        Ok(None)
    }
    fn follow(&mut self) -> Result<Option<(i64, String)>>;
    fn steered(&mut self, id: i64, ok: bool, prior: &str) -> Result<bool>;
}
impl Drop for Live {
    fn drop(&mut self) {
        self.stdin.take();
        for _ in 0..25 {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
pub fn background(msg: &V) -> bool {
    matches!(msg.s("purpose"), "tidy" | "look")
}
pub fn permits(agent: &str, mode: &str) -> bool {
    match mode {
        "standard" => true,
        "read" => agents::readable(agent),
        "ask" | "auto" | "full-access" => matches!(agent, "codex" | "claude"),
        "accept-edits" => agent == "claude",
        _ => false,
    }
}
#[test]
fn project_cases_codex_policy() {
    assert_eq!(
        codex_policy("ask"),
        json!({"sandbox":"read-only","approvalPolicy":"on-request","approvalsReviewer":"user"})
    );
    assert_eq!(codex_policy("auto")["approvalsReviewer"], "auto_review");
    assert_eq!(codex_policy("full-access")["sandbox"], "danger-full-access");
    assert_eq!(codex_policy("read")["approvalPolicy"], "never");
}
fn codex_policy(mode: &str) -> V {
    match mode {
        "ask" => {
            json!({"sandbox":"read-only","approvalPolicy":"on-request","approvalsReviewer":"user"})
        }
        "auto" => {
            json!({"sandbox":"workspace-write","approvalPolicy":"on-request","approvalsReviewer":"auto_review"})
        }
        "full-access" => json!({"sandbox":"danger-full-access","approvalPolicy":"never"}),
        "read" => json!({"sandbox":"read-only","approvalPolicy":"never"}),
        _ => {
            json!({"sandbox":"workspace-write","approvalPolicy":"on-request","approvalsReviewer":"user"})
        }
    }
}
pub fn settings(c: &V, b: &V, msg: &V) -> V {
    let quiet = background(msg);
    // A chat can ask for stricter access. Never weaken a bot policy or an
    // unattended maintenance turn, even if the bot policy changed later.
    let permission = match (b.s("permission"), c.s("permission_choice")) {
        _ if quiet => "read",
        // A project-only automation has no user bot policy. Its explicit
        // launch mode belongs to this run, never to another job on the same host.
        ("standard", mode)
            if c["kind"] == "auto"
                && b.s("id").starts_with("project:")
                && permits(c.s("agent"), mode) =>
        {
            mode
        }
        ("read", _) | (_, "read") => "read",
        ("ask", _) | (_, "ask") => "ask",
        ("full-access", mode @ ("standard" | "auto" | "accept-edits")) => mode,
        (default, _) => default,
    };
    let inherited = if c["agent"] == b["agent"] && c["model"] == b["model"] {
        b.s("effort")
    } else {
        ""
    };
    let tier =
        if quiet || c["agent"] != "codex" || !matches!(c.s("kind"), "home" | "chat" | "group") {
            &V::Null
        } else if c["kind"] == "home" || (c["kind"] == "group" && c["agent_effort"].is_null()) {
            if c["agent"] == b["agent"] && c["model"] == b["model"] {
                &b["service_tier"]
            } else {
                &V::Null
            }
        } else {
            &c["service_tier"]
        };
    json!({"agent":c["agent"],"bot":c["bot"],"cwd":c["cwd"],"model":c["model"],"serviceTier":tier,"effort":c["agent_effort"].as_str().unwrap_or(inherited),
 "launchArgs": if quiet {"[]"} else { c.s("launch_arguments") },
 "permission":permission,"toolsEpoch":if permission=="read"{V::Null}else{b["tool_epoch"].clone()},"tools":if permission=="read"{"{}"}else{b.s("tools")},"quiet":quiet,"look":msg["purpose"]=="look"})
}
impl Live {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    pub fn reusable(&mut self, c: &V, config: &V) -> bool {
        self.config == *config
            && c.s("session") == self.session
            && self.child.try_wait().is_ok_and(|s| s.is_none())
    }
    pub fn open(
        config: V,
        session: &str,
        idle: i64,
        sink: &mut impl Sink,
        launch: Option<(&str, &Path)>,
    ) -> Result<Self> {
        let a = config.s("agent");
        validate(a)?;
        let mut cmd = agents::command(a, config["permission"] == "read")?;
        let mut pi_file = String::new();
        // Use each CLI's existing login, without inheriting per-request API credentials.
        for k in API_KEYS {
            cmd.env_remove(k);
        }
        cmd.env_remove(arguments::SESSION_ENV);
        if let Some(claim) = config["localCaller"].as_str() {
            cmd.env(arguments::SESSION_ENV, claim);
            if let Some(home) = config["callerHome"].as_str() {
                cmd.env("HERDR_BOTS_HOME", home);
            }
        }
        let cwd = config.s("cwd");
        let model = config.s("model");
        let mode = config.s("permission");
        ensure!(permits(a, mode), "この Agent に指定の権限を引き継げません");
        let effort = config.s("effort");
        let mut tools: V = if mode == "read" {
            json!({})
        } else {
            serde_json::from_str(config.s("tools"))?
        };
        for (_, tool) in tools.as_object_mut().context("MCP の形式")?.iter_mut() {
            if let Some(data) = tool.as_object_mut()
                && data.get("enabled") == Some(&V::Bool(true))
            {
                data.remove("enabled");
            }
            if tool["url"].is_string() && a == "codex" {
                let data = tool.as_object_mut().unwrap();
                data.remove("type");
                if let Some(headers) = data.remove("headers") {
                    data.insert("http_headers".into(), headers);
                }
            }
            if agents::acp(a) && tool["env"].is_object() {
                tool["env"] = json!(
                    tool["env"]
                        .as_object()
                        .unwrap()
                        .iter()
                        .map(|(k, v)| json!({"name":k,"value":v}))
                        .collect::<Vec<_>>()
                );
            }
        }
        tools
            .as_object_mut()
            .unwrap()
            .retain(|_, v| v["enabled"] != false);
        match a {
            "pi" => {
                ensure!(
                    tools == json!({}),
                    "Pi の RPC は会話別の MCP 設定を受け付けません"
                );
                if mode == "read" {
                    cmd.args(["--no-tools", "--no-session", "--no-extensions"]);
                } else {
                    let root = Path::new(config.field("sessionRoot", 4096)?);
                    ensure!(!root.is_symlink(), "会話の保存先がリンクです");
                    fs::create_dir_all(root)?;
                    pi_file = if session.is_empty() {
                        uid()
                    } else {
                        session.to_string()
                    };
                    ensure!(
                        pi_file.len() == 32 && pi_file.bytes().all(|c| c.is_ascii_hexdigit()),
                        "Pi のセッションIDを確認してください"
                    );
                    let file = root.join(format!("{pi_file}.jsonl"));
                    ensure!(!file.is_symlink(), "会話ファイルがリンクです");
                    cmd.arg("--session").arg(file);
                }
                if !model.is_empty() {
                    cmd.args(["--model", model]);
                }
            }
            "claude" => {
                if let Some((rules, folder)) = launch {
                    // Do not expose the bot's memory in argv. The opening turn's
                    // private mailbox owns this file until the prompt is consumed.
                    let path = folder.join("preamble.txt");
                    let mut file = fs::OpenOptions::new();
                    file.write(true).create_new(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::OpenOptionsExt;
                        file.mode(0o600);
                    }
                    file.open(&path)?.write_all(rules.as_bytes())?;
                    cmd.arg("--append-system-prompt-file").arg(path);
                }
                if config["bot"].is_string() {
                    claude_memory::configure(&mut cmd, Path::new(cwd));
                }
                cmd.args([
                    "-p",
                    "--input-format",
                    "stream-json",
                    "--output-format",
                    "stream-json",
                    "--verbose",
                    "--include-partial-messages",
                    "--replay-user-messages",
                    "--permission-prompt-tool",
                    "stdio",
                ]);
                if !session.is_empty() {
                    cmd.args(["--resume", session]);
                }
                if !model.is_empty() {
                    cmd.args(["--model", model]);
                }
                if !effort.is_empty() {
                    cmd.args(["--effort", effort]);
                }
                if let Some(flag) = match mode {
                    "ask" => Some("default"),
                    "auto" => Some("auto"),
                    "accept-edits" => Some("acceptEdits"),
                    "full-access" => Some("bypassPermissions"),
                    _ => None,
                } {
                    cmd.args(["--permission-mode", flag]);
                }
                if mode == "read" {
                    cmd.args([
                        "--tools",
                        if config.yes("look") {
                            "Read,Glob,Grep"
                        } else {
                            ""
                        },
                        "--strict-mcp-config",
                        "--disable-slash-commands",
                    ]);
                }
                if mode != "read" && tools != json!({}) {
                    cmd.arg("--mcp-config")
                        .arg(json!({"mcpServers":tools}).to_string());
                }
            }
            _ => {}
        }
        if !config.s("launchArgs").is_empty() {
            let argv = serde_json::from_str::<Vec<String>>(config.s("launchArgs"))?;
            cmd.args(argv);
        }
        let mut child = cmd
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("{a} の起動に失敗しました"))?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if line.contains("Error:") || line.contains("error:") {
                    eprintln!("{}", cut(&line, 350))
                }
            }
        });
        let (tx, rx) = mpsc::sync_channel(512);
        thread::spawn(move || {
            for l in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(event) = serde_json::from_str::<V>(&l)
                    && tx.send(event).is_err()
                {
                    break;
                }
            }
        });
        let mut client = Self {
            stdin: child.stdin.take(),
            child,
            agent: a.into(),
            session: session.into(),
            context: None,
            edits: Edits::default(),
            compacted: false,
            agy_instructions: false,
            seq: 0,
            rx,
            config: config.clone(),
            idle: idle as u64,
            limit: None,
            compact_available: None,
        };
        if a == "codex" {
            client.call(
                "initialize",
                json!({"clientInfo":{"name":"herdr_bots","title":"Herdr Bots","version":"0.1.0"},"capabilities":{"experimentalApi":config["fork"].is_object()}}),
                sink,
            )?;
            client.write(json!({"method":"initialized"}))?;
            let mut p = codex_policy(mode);
            p["cwd"] = json!(cwd);
            // Codex needs these again when rebuilding the context on resume.
            if let Some((rules, _)) = launch {
                p["developerInstructions"] = json!(rules);
            }
            if !model.is_empty() {
                p["model"] = json!(model)
            }
            if tools != json!({}) {
                p["config"] = json!({"mcp_servers":tools})
            }
            if mode == "read" {
                p["config"] = json!({"mcp_servers":{},"web_search":"disabled"})
            }
            let method = if session.is_empty() && config["fork"].is_object() {
                let point = &config["fork"];
                p["threadId"] = point["threadId"].clone();
                for key in ["lastTurnId", "beforeTurnId"] {
                    if point[key].is_string() {
                        p[key] = point[key].clone();
                    }
                }
                p["excludeTurns"] = json!(true);
                p["threadSource"] = json!("user");
                client.config.as_object_mut().unwrap().remove("fork");
                "thread/fork"
            } else if session.is_empty() {
                "thread/start"
            } else {
                p["threadId"] = json!(session);
                "thread/resume"
            };
            let r = client.call(method, p, sink)?;
            client.session = r["thread"].field("id", 300)?.to_owned();
            sink.selected_model(r.s("model"));
        } else if a == "pi" {
            client.session = pi_file;
        } else if agents::acp(a) {
            let capabilities=client.call("initialize", json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"herdr-bots","version":"0.1.0"}}), sink)?;
            let mut servers = vec![];
            for (name, value) in tools.as_object().context("MCP の形式")? {
                let mut s = value.clone();
                ensure!(s.is_object(), "MCP の形式");
                s["name"] = json!(name);
                servers.push(s);
            }
            let mut p = json!({"cwd":cwd,"mcpServers":servers});
            if session.is_empty() || capabilities["agentCapabilities"]["loadSession"] == false {
                // Antigravity persists this with the session. Never append again on load.
                if a == "agy"
                    && let Some((rules, _)) = launch
                    && capabilities["agentCapabilities"]["_meta"]["antigravity"]["systemPrompt"]["append"]
                        == true
                {
                    p["_meta"] = json!({"antigravity":{"systemPrompt":{"append":rules}}});
                    client.agy_instructions = true;
                }
                client.session = client
                    .call("session/new", p, sink)?
                    .field("sessionId", 300)?
                    .to_owned();
            } else {
                p["sessionId"] = json!(session);
                client.call("session/load", p, sink)?;
            }
            if !model.is_empty() {
                client.call(
                    "session/set_model",
                    json!({"sessionId":client.session,"modelId":model}),
                    sink,
                )?;
            }
        }
        if !client.session.is_empty() {
            sink.event("session", &client.session)?;
        }
        Ok(client)
    }
    fn write(&mut self, v: V) -> Result<()> {
        let w = self.stdin.as_mut().context("接続が終了しました")?;
        writeln!(w, "{v}")?;
        w.flush()?;
        Ok(())
    }
    fn write_answer(&mut self, frame: V, sink: &mut impl Sink) -> Result<()> {
        let result = self.write(frame);
        sink.answer_written(result.is_ok());
        result
    }
    fn request(&mut self, method: &str, params: V) -> Result<u64> {
        self.seq += 1;
        self.write(json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params}))?;
        Ok(self.seq)
    }
    fn next(&mut self, sink: &mut impl Sink) -> Result<Option<V>> {
        sink.tick()?;
        let v = match self.rx.recv_timeout(Duration::from_millis(80)) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(_) => bail!(
                "{} の接続が終了しました。端末を確認してください。",
                self.agent
            ),
        };
        if v["method"] == "session/update"
            && v["params"]["update"]["sessionUpdate"] == "available_commands_update"
            && let Some(list) = v["params"]["update"]["availableCommands"].as_array()
        {
            self.compact_available = Some(list.iter().any(|c| c["name"] == "compact"));
        }
        if let Some(at) = limit::observe(&v) {
            self.limit = Some(at.max(self.limit.unwrap_or(0)));
        }
        if self.agent == "pi" && v["type"] == "extension_ui_request" {
            self.pi_dialog(&v, sink)?;
            return Ok(None);
        }
        if !v["id"].is_null() && !v["method"].is_null() || v["type"] == "control_request" {
            self.respond(&v, sink)?;
            return Ok(None);
        }
        Ok(Some(v))
    }
    fn call(&mut self, m: &str, p: V, sink: &mut impl Sink) -> Result<V> {
        let id = self.request(m, p)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(120) {
            if let Some(v) = self.next(sink)?
                && v["id"] == id
            {
                if m == "turn/start" && !v["error"].is_null() {
                    sink.refused(false)?;
                }
                return response(v);
            }
        }
        bail!("{m} が時間内に応答しませんでした")
    }
    fn pi_dialog(&mut self, v: &V, sink: &mut impl Sink) -> Result<()> {
        let mut response = json!({"id":v["id"],"type":"extension_ui_response","cancelled":true});
        if self.config["permission"] != "read" {
            match v.s("method") {
                "confirm" => {
                    let ok = sink.approve(&format!("{}\n{}", v.s("title"), v.s("message")))?;
                    response["confirmed"] = json!(ok);
                    response["cancelled"] = json!(false);
                }
                "input" | "editor" | "select" => {
                    let opts = v["options"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|o| json!({"label":o}))
                        .collect::<Vec<_>>();
                    let qs = json!([{"question":v.s("title"),"options":opts,"isSecret":v.yes("password")}]);
                    if let Some(values) = sink.ask(&qs)?
                        && let Some(value) = values.first()
                    {
                        response["value"] = json!(value);
                        response["cancelled"] = json!(false);
                    }
                }
                _ => return Ok(()),
            }
        }
        self.write_answer(response, sink)
    }
    fn respond(&mut self, v: &V, sink: &mut impl Sink) -> Result<()> {
        let inputs = &v["params"];
        let ask = |s: &mut dyn Sink, description: &str| -> Result<bool> {
            if self.config["permission"] == "read" {
                Ok(false)
            } else {
                s.approve(description)
            }
        };
        if self.agent == "claude" {
            let req = &v["request"];
            if req["subtype"] == "can_use_tool" && req["tool_name"] == "AskUserQuestion" {
                let mut input = req["input"].clone();
                let answers = if self.config["quiet"] == true {
                    None
                } else {
                    sink.ask(&input["questions"])?
                };
                let result = if let Some(values) = answers {
                    let mut map = json!({});
                    for (q, a) in input["questions"].as_array().unwrap().iter().zip(values) {
                        map[q.s("question")] = json!(a);
                    }
                    input["answers"] = map;
                    json!({"behavior":"allow","updatedInput":input})
                } else {
                    json!({"behavior":"deny","message":"回答を見送りました"})
                };
                return self.write_answer(json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":result}}),sink);
            }
            let rules = req["permission_suggestions"].as_array().filter(|list| {
                !list.is_empty()
                    && list.iter().all(|s| {
                        s["type"] == "addRules"
                            && s["behavior"] == "allow"
                            && s["rules"].as_array().is_some_and(|r| !r.is_empty())
                    })
            }).map(|list| V::Array(list.iter().map(|s|json!({"type":"addRules","behavior":"allow","destination":"session","rules":s["rules"]})).collect()));
            let description = format!("{}\n{}", req.s("tool_name"), req["input"]);
            let decision =
                if req["subtype"] != "can_use_tool" || self.config["permission"] == "read" {
                    Approval::Deny
                } else if let Some(limited) = &rules {
                    sink.scoped(&format!(
                        "{description}\nセッション中の許可に含める規則\n{limited}"
                    ))?
                } else if sink.approve(&description)? {
                    Approval::Once
                } else {
                    Approval::Deny
                };
            let mut answer = match decision {
                Approval::Deny => json!({"behavior":"deny","message":"許可されませんでした"}),
                _ => json!({"behavior":"allow","updatedInput":req["input"]}),
            };
            if decision == Approval::Session
                && let Some(rules) = rules
            {
                answer["updatedPermissions"] = rules;
            }
            return self.write(json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":answer}}));
        }
        let value = match v.s("method") {
            "item/tool/requestUserInput" => {
                let mut answers = json!({});
                if self.config["quiet"] != true
                    && let Some(values) = sink.ask(&inputs["questions"])?
                {
                    for (q, a) in inputs["questions"].as_array().unwrap().iter().zip(values) {
                        answers[q.s("id")] = json!({"answers":[a]});
                    }
                }
                json!({"answers":answers})
            }
            "applyPatchApproval"|"execCommandApproval"=>{
                let ok=ask(sink,&format!("{}\n{}",v.s("method"),inputs))?;
                json!({"decision":if ok{"approved"}else{"denied"}})
            }
            "item/permissions/requestApproval" => {
                let ok = ask(sink, &format!("この応答の間だけ権限を許可しますか\n{}", inputs))?;
                json!({"scope":"turn","permissions":if ok{inputs["permissions"].clone()}else{json!({})}})
            }
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                let description=format!("{}\n{}",v.s("method"),inputs);
                let available=inputs["availableDecisions"].as_array();
                let offered=|name:&str|available.is_none_or(|a|a.iter().any(|d|d==name));
                let choice=if self.config["permission"]=="read"||!offered("accept"){Approval::Deny}
                    else if available.is_some()&&offered("acceptForSession"){sink.scoped(&description)?}
                    else if sink.approve(&description)?{Approval::Once}else{Approval::Deny};
                json!({"decision":match choice{Approval::Deny if offered("decline")=>"decline",Approval::Deny=>"cancel",Approval::Once=>"accept",Approval::Session=>"acceptForSession"}})
            }
            "session/request_permission" => {
                let ok = ask(sink, &format!("{}\n{}", inputs["toolCall"].s("title"), inputs["toolCall"]))?;
                let opt = inputs["options"].as_array().and_then(|opts| opts.iter().find(|o| o["kind"] == if ok { "allow_once" } else { "reject_once" }));
                if let Some(o) = opt { json!({"outcome":{"outcome":"selected","optionId":o["optionId"]}}) } else { json!({"outcome":{"outcome":"cancelled"}}) }
            }
            _ => return self.write(json!({"jsonrpc":"2.0","id":v["id"],"error":{"code":-32601,"message":"Not supported by Bots"}})),
        };
        self.write_answer(json!({"jsonrpc":"2.0","id":v["id"],"result":value}), sink)
    }
    pub fn compact(&mut self, note: &str, sink: &mut impl Sink) -> Result<String> {
        let agent = self.agent.as_str();
        ensure!(
            note.is_empty()
                || matches!(
                    agent,
                    "claude"
                        | "pi"
                        | "omp"
                        | "qwen-code"
                        | "kimi"
                        | "copilot"
                        | "codebuddy"
                        | "hermes"
                ),
            "この Agent の /compact は追加の指示を受け付けません"
        );
        let done = "会話のコンテキストを要約しました。";
        self.limit = None;
        match agent {
            "droid" => {
                droid::compact(&self.session, &self.config, sink)?;
                Ok(done.into())
            }
            "codex" => {
                let request =
                    self.request("thread/compact/start", json!({"threadId":self.session}))?;
                let mut accepted = false;
                let mut turn = None;
                let mut completed = false;
                let start = Instant::now();
                while !(completed && accepted) {
                    ensure!(
                        start.elapsed() < Duration::from_secs(600),
                        "Codex の要約完了を確認できません"
                    );
                    let Some(v) = self.next(sink)? else {
                        continue;
                    };
                    if v["id"] == request {
                        response(v)?;
                        accepted = true;
                        continue;
                    }
                    let p = &v["params"];
                    if p["threadId"] != self.session {
                        continue;
                    }
                    match v.s("method") {
                        "turn/started" => turn = Some(p["turn"]["id"].clone()),
                        "turn/completed"
                            if turn.as_ref().is_none_or(|id| p["turn"]["id"] == *id) =>
                        {
                            ensure!(
                                p["turn"]["status"] == "completed",
                                "Codex の要約失敗 {} {}",
                                p["turn"].s("status"),
                                p["turn"]["error"].s("message")
                            );
                            completed = true;
                        }
                        "error" if !p.yes("willRetry") => {
                            bail!("Codex {}", p["error"].s("message"))
                        }
                        _ => {}
                    }
                }
                Ok(done.into())
            }
            "pi" => {
                let id = uid();
                let mut command = json!({"type":"compact","id":id});
                if !note.is_empty() {
                    command["customInstructions"] = json!(note);
                }
                self.write(command)?;
                loop {
                    if let Some(v) = self.next(sink)?
                        && v["type"] == "response"
                        && v["id"] == id
                    {
                        ensure!(v.yes("success"), "Pi {}", v.s("error"));
                        return Ok(done.into());
                    }
                }
            }
            "claude" | "agy" | "omp" | "grok" | "opencode" | "opencode2" | "qwen-code" | "muse"
            | "mimo-code" | "kimi" | "kilo" | "copilot" | "hermes" | "codebuddy" | "goose"
            | "devin" => {
                ensure!(
                    agent != "claude" || self.config["permission"] != "read",
                    "この読み取り専用セッションではコマンドは無効です"
                );
                ensure!(
                    !matches!(agent, "agy" | "muse") || self.compact_available != Some(false),
                    "この Agent では /compact は使えません"
                );
                let command = if matches!(agent, "qwen-code" | "hermes") {
                    "/compress"
                } else {
                    "/compact"
                };
                let input = if note.is_empty() {
                    command.into()
                } else {
                    format!("{command} {note}")
                };
                self.run_inner(&input, &[], sink, true)
            }
            _ => bail!("この Agent では /compact は使えません"),
        }
    }
    pub fn run(&mut self, body: &str, images: &[String], sink: &mut impl Sink) -> Result<String> {
        self.run_inner(body, images, sink, false)
    }
    fn run_inner(
        &mut self,
        body: &str,
        images: &[String],
        sink: &mut impl Sink,
        compact: bool,
    ) -> Result<String> {
        self.limit = None;
        self.edits = Edits::default();
        self.compacted = false;
        let cwd = PathBuf::from(self.config.s("cwd"));
        let (agent, sid) = (self.agent.clone(), self.session.clone());
        let mut parts = vec![json!({"type":"text","text":body})];
        if agent == "codex" {
            parts[0]["text_elements"] = json!([]);
        }
        for path in images {
            let path = Path::new(path);
            let ext = path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            let mime = match ext.as_str() {
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                "gif" => "image/gif",
                _ => continue,
            };
            let data = files::verify(path)?;
            if agent == "codex" {
                parts.push(json!({"type":"localImage","path":path}));
                continue;
            }
            let data = base64::engine::general_purpose::STANDARD.encode(data);
            parts.push(if agent != "claude" {
                json!({"type":"image","mimeType":mime,"data":data})
            } else {
                json!({"type":"image","source":{"type":"base64","media_type":mime,"data":data}})
            });
        }
        let mut turn = String::new();
        let mut request = 0;
        sink.submitting()?;
        match agent.as_str() {
            "codex" => {
                let mut p = json!({"threadId":sid,"input":parts});
                if !self.config.s("effort").is_empty() {
                    p["effort"] = self.config["effort"].clone()
                }
                if self.config["serviceTier"].is_string() {
                    // A per-turn selection must not stick to the underlying thread.
                    p["serviceTierForTurn"] = self.config["serviceTier"].clone();
                }
                let result = self.call("turn/start", p, sink)?;
                turn = result["turn"].field("id", 300)?.to_owned();
                sink.accepted()?;
                sink.event(
                    "checkpoint",
                    &json!({"threadId":sid,"turn":turn}).to_string(),
                )?;
            }
            "pi" => {
                self.write(json!({"type":"prompt","id":uid(),"message":body,"images":&parts[1..]}))?
            }
            _ if agents::acp(&agent) => {
                request = self.request("session/prompt", json!({"sessionId":sid,"prompt":parts}))?
            }
            _ => self.write(json!({"type":"user","message":{"role":"user","content":parts}}))?,
        }
        let mut stream = String::new();
        let mut answer = String::new();
        let mut boundary = false;
        let mut steer = None;
        let mut replay: Option<(String, i64, Instant)> = None;
        let mut claude_ready = false;
        let started = Instant::now();
        loop {
            ensure!(
                !compact || started.elapsed() < Duration::from_secs(600),
                "{agent} の要約完了を確認できません"
            );
            if agent == "codex"
                && !compact
                && steer.is_none()
                && let Some((mid, body)) = sink.follow()?
            {
                steer = Some((self.request("turn/steer", json!({"threadId":sid,"expectedTurnId":turn,"input":[{"type":"text","text":body,"text_elements":[]}]}))?, mid));
            }
            if agent == "claude"
                && !compact
                && claude_ready
                && replay.is_none()
                && let Some((mid, body)) = sink.follow()?
            {
                let uuid = Uuid::new_v4().to_string();
                self.write(json!({"type":"user","uuid":uuid,"message":{"role":"user","content":[{"type":"text","text":body}]}}))?;
                replay = Some((uuid, mid, Instant::now()));
            }
            if let Some((_, _, sent)) = &replay {
                ensure!(
                    sent.elapsed() < Duration::from_secs(90),
                    "Claude の追記の受領を確認できません"
                );
            }
            let Some(v) = self.next(sink)? else { continue };
            if agent == "claude"
                && v["type"] == "system"
                && v["subtype"] == "init"
                && v["session_id"].is_string()
            {
                sink.selected_model(v.s("model"));
            }
            if (agent == "claude"
                && (v["type"] == "system" && v["subtype"] == "init"
                    || matches!(v.s("type"), "assistant" | "stream_event")
                    || v["type"] == "result" && v["is_error"] != true))
                || (agent == "pi"
                    && (matches!(
                        v.s("type"),
                        "agent_start"
                            | "message_start"
                            | "message_update"
                            | "message_end"
                            | "tool_execution_start"
                    ) || v["type"] == "response"
                        && v["command"] == "prompt"
                        && v["success"] == true))
                || (agents::acp(&agent)
                    && (v["method"] == "session/update" && v["params"]["sessionId"] == sid
                        || v["id"] == request && v["result"].is_object() && v["error"].is_null()))
            {
                sink.accepted()?;
            }
            if agent == "claude" {
                self.edits.claude(&cwd, &v);
                self.edits.publish(sink)?;
                self.compacted |= v["type"] == "system" && v["subtype"] == "compact_boundary";
                claude_ready |= matches!(v.s("type"), "assistant" | "stream_event");
                if let Some((uuid, id, _)) = &replay
                    && v["type"] == "user"
                    && v.s("uuid") == uuid
                {
                    let prior = if answer.is_empty() { &stream } else { &answer };
                    if sink.steered(*id, true, prior)? {
                        answer.clear();
                        stream.clear();
                    }
                    replay = None;
                    continue;
                }
            }
            if let Some((rid, mid)) = steer
                && v["id"] == rid
            {
                let prior = if answer.is_empty() {
                    stream.as_str()
                } else {
                    answer.as_str()
                };
                if sink.steered(mid, v["error"].is_null(), prior)? {
                    answer.clear();
                    stream.clear();
                }
                steer = None;
                continue;
            }
            let p = &v["params"];
            if agent == "pi" {
                self.edits.pi(&cwd, &v);
                self.edits.publish(sink)?;
                self.compacted |= v["type"] == "auto_compaction_end" && !v.yes("aborted");
            }
            let mut delta = "";
            match agent.as_str() {
                "pi" => match v.s("type") {
                    "response" if v["success"] == false => bail!("Pi {}", v.s("error")),
                    "message_update" if v["assistantMessageEvent"]["type"] == "text_delta" => {
                        delta = v["assistantMessageEvent"].s("delta")
                    }
                    "tool_execution_start" => sink.event("tool", v.s("toolName"))?,
                    "message_end" if v["message"]["role"] == "assistant" => {
                        let msg = &v["message"];
                        ensure!(
                            !matches!(msg.s("stopReason"), "error" | "aborted"),
                            "Pi {}",
                            msg.s("errorMessage")
                        );
                        answer = msg["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|p| p["type"] == "text")
                            .map(|p| p.s("text"))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    "agent_settled" => break,
                    _ => {}
                },
                _ if agents::acp(&agent) => {
                    if v["id"] == request {
                        let r = response(v)?;
                        ensure!(
                            r["stopReason"] == "end_turn"
                                || !compact && r["stopReason"] == "max_tokens",
                            "{agent} の停止理由 {}",
                            r["stopReason"]
                        );
                        break;
                    }
                    if v["method"] != "session/update" || p["sessionId"] != sid {
                        continue;
                    }
                    let update = &p["update"];
                    self.edits.acp(&cwd, update);
                    self.edits.publish(sink)?;
                    self.compacted |= update["_meta"]["dev.muse"]["compaction"].is_object()
                        && update["status"] == "completed";
                    if compact
                        && agent == "muse"
                        && matches!(update.s("sessionUpdate"), "tool_call" | "tool_call_update")
                        && update["_meta"]["dev.muse"]["compaction"].is_object()
                    {
                        ensure!(update["status"] != "failed", "Muse の要約に失敗しました");
                        boundary |= update["status"] == "completed";
                        continue;
                    }
                    match update.s("sessionUpdate") {
                        "agent_message_chunk" => delta = update["content"].s("text"),
                        "tool_call" => sink.event("tool", update.s("title"))?,
                        _ => {}
                    }
                }
                "codex" => {
                    if v["method"] == "thread/tokenUsage/updated" {
                        sink.codex_usage(p, &sid, &turn);
                    }
                    if p["threadId"] != sid {
                        continue;
                    }
                    if p["turnId"].is_string() && p["turnId"] != turn {
                        continue;
                    }
                    let item = &p["item"];
                    match v.s("method") {
                        "thread/compacted" => self.compacted = true,
                        "item/completed" if item["type"] == "contextCompaction" => {
                            self.compacted = true
                        }
                        "item/completed" if item["type"] == "fileChange" && p["turnId"] == turn => {
                            self.edits.codex(&cwd, item);
                            self.edits.publish(sink)?;
                        }
                        "item/agentMessage/delta" => delta = p.s("delta"),
                        "item/started" if item["type"] == "agentMessage" => stream.clear(),
                        "item/completed" if item["type"] == "agentMessage" => {
                            answer = item.s("text").to_owned();
                        }
                        "item/started"
                            if matches!(
                                item.s("type"),
                                "commandExecution" | "fileChange" | "mcpToolCall" | "webSearch"
                            ) =>
                        {
                            sink.event("tool", item["command"].as_str().unwrap_or(item.s("type")))?
                        }
                        "turn/completed" if p["turn"]["id"] == turn => {
                            ensure!(
                                p["turn"]["status"] == "completed",
                                "Codex {} {}",
                                p["turn"].s("status"),
                                p["turn"]["error"].s("message")
                            );
                            break;
                        }
                        _ => {}
                    }
                }
                _ => match v.s("type") {
                    "system" if v["subtype"] == "init" => {
                        self.session = v.field("session_id", 300)?.to_owned();
                        sink.event("session", &self.session)?;
                    }
                    "system" if v["subtype"] == "compact_boundary" => boundary = true,
                    "stream_event" => delta = v["event"]["delta"].s("text"),
                    "assistant" => {
                        if let Some(parts) = v["message"]["content"].as_array() {
                            for part in parts {
                                if part["type"] == "tool_use" {
                                    sink.event("tool", part.s("name"))?;
                                }
                                if part["type"] == "text" {
                                    answer = part.s("text").to_owned();
                                }
                            }
                        }
                    }
                    "result" => {
                        ensure!(
                            !v.yes("is_error"),
                            "Claude {} {}",
                            v.s("result"),
                            if v["errors"].is_null() {
                                String::new()
                            } else {
                                v["errors"].to_string()
                            }
                        );
                        if replay.is_some() {
                            continue;
                        }
                        sink.claude_usage(&v, &self.session);
                        if !v.s("result").is_empty() {
                            answer = v.s("result").to_owned()
                        }
                        break;
                    }
                    _ => {}
                },
            }
            if !delta.is_empty() {
                stream.push_str(delta);
                if !compact {
                    sink.event("stream", &stream)?;
                }
            }
        }
        if let Some((_, id)) = steer {
            sink.steered(id, false, "")?;
        }
        if answer.is_empty() {
            answer = stream;
        }
        if compact && agents::acp(&agent) {
            return compaction_status(&agent, &answer, boundary);
        }
        if compact && answer.trim().is_empty() {
            ensure!(
                agent != "claude" || boundary,
                "Claude がコンテキストの要約結果を返しませんでした"
            );
            return Ok("会話のコンテキストを要約しました。".into());
        }
        ensure!(
            !answer.trim().is_empty(),
            "{} の最終回答が空です。実行済みの操作を確認してください。",
            agent
        );
        Ok(answer)
    }
}
// Some ACP providers finish an ordinary turn even when the command
// was refused or skipped. Never surface that as a confirmed summary.
fn compaction_status(agent: &str, reply: &str, boundary: bool) -> Result<String> {
    let reply = reply.trim();
    let skipped = "要約する内容がありませんでした。";
    let done = "会話のコンテキストを要約しました。";
    match agent {
        "muse" if reply == "Nothing to compact." => return Ok(skipped.into()),
        "agy" | "muse" if !reply.is_empty() && !boundary => {
            bail!("{agent} で要約の実行を確認できません")
        }
        "omp" => {
            let line = reply.to_ascii_lowercase();
            if line.contains("compaction failed")
                || line.contains("does not take focus instructions")
            {
                if line.contains("nothing to compact") || line.contains("already compacted") {
                    return Ok(skipped.into());
                }
                bail!("OMP の要約に失敗しました")
            }
            if let Some(n) = regex::Regex::new(r"^Compaction complete\. Tokens: (\d+) -> (\d+) ")?
                .captures(reply)
            {
                return Ok(format!("{done} {} → {} トークン", &n[1], &n[2]));
            }
        }
        "hermes" => {
            if [
                "No changes from compression",
                "Compression refused",
                "Nothing to compress",
                "Preview",
            ]
            .iter()
            .any(|s| reply.starts_with(s))
            {
                return Ok(skipped.into());
            }
            let line = reply
                .strip_prefix("❌ ")
                .or_else(|| reply.strip_prefix("⚠️ "))
                .unwrap_or(reply);
            ensure!(
                !line.starts_with("Compression aborted") && !line.starts_with("Compression failed"),
                "Hermes の要約に失敗しました"
            );
        }
        _ => (),
    }
    Ok(done.into())
}
fn response(v: V) -> Result<V> {
    if !v["error"].is_null() {
        bail!("{} {}", v["error"]["code"], v["error"].s("message"));
    }
    Ok(v["result"].clone())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Probe {
        session: String,
        stream: bool,
    }
    impl Sink for Probe {
        fn tick(&mut self) -> Result<()> {
            Ok(())
        }
        fn event(&mut self, k: &str, s: &str) -> Result<()> {
            if k == "session" {
                self.session = s.into()
            }
            if k == "stream" {
                self.stream = true
            }
            Ok(())
        }
        fn approve(&mut self, _: &str) -> Result<bool> {
            Ok(false)
        }
        fn follow(&mut self) -> Result<Option<(i64, String)>> {
            Ok(None)
        }
        fn steered(&mut self, _: i64, _: bool, _: &str) -> Result<bool> {
            Ok(false)
        }
    }
    #[test]
    #[ignore = "実サービスのログインと利用枠を使用"]
    fn live() -> Result<()> {
        let agent = env::var("LIVE_PROVIDER")?;
        let root = env::temp_dir().join(uid());
        fs::create_dir(&root)?;
        let mut sink = Probe::default();
        let config = json!({"cwd":root,"agent":agent,"permission":"standard","tools":"{}",
                            "effort":env::var("LIVE_EFFORT").unwrap_or_default(),"model":env::var("LIVE_MODEL").unwrap_or_default()});
        let mut start = Instant::now();
        let mut live = Live::open(config.clone(), "", 30, &mut sink, None)?;
        for input in [
            "動作試験です。ツールを使わず「ツバメ609」とだけ答えてください。",
            "今答えた合言葉だけ、もう一度答えてください。ツール不要。",
        ] {
            sink.stream = false;
            let answer = live.run(input, &[], &mut sink)?;
            println!(
                "{agent} {} {:.2}s stream={} match={}",
                live.pid(),
                start.elapsed().as_secs_f32(),
                sink.stream,
                answer.trim() == "ツバメ609"
            );
            ensure!(
                answer.trim() == "ツバメ609" && !sink.session.is_empty(),
                "回答が一致しません"
            );
            start = Instant::now();
        }
        drop(live);
        let mut resumed = Live::open(config, &sink.session.clone(), 30, &mut sink, None)?;
        let answer = resumed.run(
            "先ほどの合言葉だけ答えてください。ツール不要。",
            &[],
            &mut sink,
        )?;
        println!(
            "{agent} {} resumed={}",
            resumed.pid(),
            answer.trim() == "ツバメ609"
        );
        ensure!(answer.trim() == "ツバメ609", "再開失敗");
        drop(resumed);
        // A Windows CLI helper may still have its working directory open
        // for a moment after the session process has exited.
        #[cfg(windows)]
        for _ in 0..40 {
            match fs::remove_dir_all(&root) {
                Ok(()) => return Ok(()),
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 145)) => {
                    thread::sleep(Duration::from_millis(75))
                }
                Err(e) => return Err(e.into()),
            }
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
