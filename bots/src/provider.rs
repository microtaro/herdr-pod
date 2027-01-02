//! Real stdio protocols. Each connection has one writer, one reader and at most one active turn.
use super::*;
pub(crate) mod automation;
mod claude_memory;
mod codex_goal;
mod claude_tools;
pub(crate) mod claude_mode;
mod droid;
mod edits;
mod forms;
mod late;
mod policy;
mod prose;
mod requests;
pub(crate) mod skills;
pub(crate) mod turn_interrupt;
mod live_permission;
use base64::Engine;
pub use edits::Edits;
use std::{
    process::{Child, ChildStdin},
    sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError, TrySendError},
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

#[derive(Debug)]
pub(crate) struct AutoUnavailable;
impl std::fmt::Display for AutoUnavailable {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.write_str("Auto 権限を使えません") }
}
impl std::error::Error for AutoUnavailable {}

pub struct Live {
    claude_launch: Option<claude_tools::Attempt>,
    _pi_extension: Option<mcp::launch::PiExtension>,
    #[cfg(any(windows,test))]
    tool_relay: Option<mcp::relay::Relay>,
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<V>,
    seq: u64,
    agent: String,
    pub session: String,
    pub(crate) transcript_path: Option<PathBuf>,
    pub context: Option<context::Cache>,
    pub edits: Edits,
    pub compacted: bool,
    pub agy_instructions: bool,
    pub(crate) roots_refused: bool,
    pub(crate) offline: files::Offline,
    config: V,
    claude_mode: claude_mode::State,
    group_work: Option<automation::GroupWork>,
    late: Option<late::Late>,
    answered_request: bool,
    /// When the owner last settled a card.
    decided: Option<Instant>,
    cancel_queued: bool,
    ended: bool,
    deferred: std::collections::VecDeque<V>,
    pub(crate) codex_additional: bool,
    sent_soul: Option<(String, V)>,
    codex_models: Vec<V>,
    codex_options: V,
    codex_tier: String,
    pub idle: u64,
    pub limit: Option<i64>,
    pub(crate) goal: store::chat_goal::Capture,
    /// Turns that Codex opens by itself for that goal.
    own: codex_goal::Goal,
    compact_available: Option<bool>,
}
#[derive(PartialEq, Eq)]
pub enum Approval {
    Deny,
    Once,
    Session,
}
/// Runs while a card is open. False means that the CLI took its request back.
pub type Waiting<'a> = dyn FnMut(&mut dyn Sink) -> Result<bool> + 'a;

pub trait Sink {
    fn skill_refs(&self, _steer:Option<i64>) -> Result<V> { Ok(V::Null) }
    fn interaction_mode(&self) -> Option<&str> { None }
    fn tool_approval(&mut self, _description: &str, _scoped: bool, _plan: bool,
        _waiting: &mut Waiting<'_>) -> Result<Approval> { Ok(Approval::Deny) }
    fn group_task_origin(&self) -> Option<(i64,String)> { None }
    /// Wakes the conversation when Claude speaks while nobody is waiting for it.
    fn idle_notify(&self) -> Option<String> { None }
    /// The message whose background work may answer later in this conversation.
    fn late_turn(&self) -> Option<i64> { None }
    fn late_reply(&mut self, _origin: Option<i64>, _frame: &V) -> Result<()> { Ok(()) }
    /// The same for an answer that was stopped. Only its first words exist.
    fn late_words(&mut self, _origin: Option<i64>) -> Result<()> { Ok(()) }
    fn wait_for_background(&self) -> bool { false }
    fn watch_background(&mut self, _active: bool) {}
    fn check_background(&self) -> Result<()> { Ok(()) }
    fn before_start(&mut self) -> Result<()> {
        Ok(())
    }
    fn image_data(&self, path: &Path) -> Result<Vec<u8>> {
        files::verify(path)
    }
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
    fn tick(&mut self) -> Result<()>;
    fn event(&mut self, kind: &str, body: &str) -> Result<()>;
    fn answer_written(&mut self, _ok: bool) {}
    fn rejection_feedback(&mut self)->Option<String>{None}
    fn ask(&mut self, _questions: &V, _waiting: &mut Waiting<'_>) -> Result<Option<Vec<V>>> {
        Ok(None)
    }
    fn running_permission(&self, _pid: u32, _session: &str) -> Result<Option<String>> { Ok(None) }
    fn permission_result(&mut self, _pid: u32, _session: &str, _selected: &str, _applied: bool, _deferred: bool) -> Result<bool> { Ok(false) }
    fn interrupt_requested(&self, _turn:&str) -> Result<bool> { Ok(false) }
    fn interrupt_result(&mut self, _turn:&str, _state:&str, _detail:&str) -> Result<()> { Ok(()) }
    fn interrupted(&self) -> bool { false }
    /// Keeps the pause of a goal for a plan turn until the goal goes on again,
    /// even if this process ends before that.
    fn goal_held(&mut self, _held: bool) -> Result<()> { Ok(()) }
    fn follow(&mut self) -> Result<Option<(i64, String)>>;
    fn steered(&mut self, id: i64, ok: bool, prior: &str) -> Result<bool>;
    fn codex_steered(&mut self, id: i64, frame: Option<&V>, _turn: &str, prior: &str) -> Result<bool> {
        self.steered(id, frame.is_some_and(|v| v["error"].is_null()), prior)
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        #[cfg(any(windows,test))]
        self.tool_relay.take();
        self.stdin.take();
        for _ in 0..25 {
            if let Ok(Some(status)) = self.child.try_wait() {
                if let Some(attempt)=self.claude_launch.take() {attempt.exited(!status.success());}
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
pub(super) fn permits_switch(from: &str, to: &str, mode: &str) -> bool {
    permits(to, mode)
        && !(from != to
            && !matches!(from, "pi" | "aug")
            && matches!(to, "pi" | "aug")
            && !matches!(mode, "read" | "full-access"))
}
pub(super) fn permission_rank(mode: &str) -> usize {
    match mode {
        "read" => 0,
        "ask" => 1,
        "standard" => 2,
        "accept-edits" => 3,
        "auto" => 4,
        "full-access" => 5,
        _ => usize::MAX,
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
pub(super) fn codex_policy(mode: &str) -> V {
    match mode {
        "ask" => {
            json!({"sandbox":"read-only","approvalPolicy":"on-request","approvalsReviewer":"user"})
        }
        "auto" => {
            json!({"sandbox":"workspace-write","approvalPolicy":"on-request","approvalsReviewer":"auto_review"})
        }
        "full-access" => json!({"sandbox":"danger-full-access","approvalPolicy":"never"}),
        "read" => json!({"sandbox":"read-only","approvalPolicy":"never"}),
        "own" => json!({}),
        "standard" => json!({"sandbox":"workspace-write","approvalPolicy":"on-request","approvalsReviewer":"user"}),
        _ => codex_policy("ask"),
    }
}
pub(super) fn permission<'a>(c: &'a V, b: &'a V, msg: &V) -> &'a str {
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
        (policy, mode) if c["kind"] == "worker" && permits(c.s("agent"),mode)
            && permission_rank(mode) < permission_rank(policy) => mode,
        ("full-access", mode @ ("standard" | "auto" | "accept-edits")) => mode,
        (default, _) => default,
    };
    let ceiling = c.s("switch_permission");
    if c["agent"] != b["agent"] && permission_rank(ceiling) < permission_rank(permission) {
        ceiling
    } else {
        permission
    }
}
pub fn settings(c: &V, b: &V, msg: &V) -> V {
    let quiet = background(msg);
    let permission = permission(c, b, msg);
    let model = if quiet {
        if c["agent"] == b["agent"] {
            b.s("model")
        } else {
            ""
        }
    } else {
        c.s("model")
    };
    let inherited = if c["agent"] == b["agent"] && b["model"] == model {
        b.s("effort")
    } else {
        ""
    };
    let tier =
        if quiet || c["agent"] != "codex" || !matches!(c.s("kind"), "home" | "chat" | "group") {
            &V::Null
        } else if c["kind"] == "home" {
            if c["service_tier"].is_string() {
                &c["service_tier"]
            } else if c["agent"] == b["agent"] && c["model"] == b["model"] {
                &b["service_tier"]
            } else {
                &c["service_tier"]
            }
        } else if c["kind"] == "group" && c["agent_effort"].is_null() {
            if c["agent"] == b["agent"] && c["model"] == b["model"] {
                &b["service_tier"]
            } else {
                &V::Null
            }
        } else {
            &c["service_tier"]
        };
    let effort = if quiet {
        inherited
    } else {
        c["agent_effort"].as_str().unwrap_or(inherited)
    };
    json!({"agent":c["agent"],"bot":c["bot"],"cwd":c["cwd"],"model":model,"serviceTier":tier,"effort":effort,
 "launchArgs": if quiet {"[]"} else { c.s("launch_arguments") },
 "permission":permission,"toolsEpoch":if permission=="read"{V::Null}else{b["tool_epoch"].clone()},"tools":if permission=="read"{"{}"}else{b.s("tools")},"quiet":quiet,"look":msg["purpose"]=="look"})
}
// Retry only a failed process creation. A live child, handshake, timeout or
// provider reply must never cause an automatic replay of the prompt.
fn spawn_attempts<T>(
    mut before: impl FnMut() -> Result<()>,
    mut spawn: impl FnMut() -> io::Result<T>,
    mut wait: impl FnMut(Duration),
) -> Result<T> {
    let start = Instant::now();
    let mut first = None;
    for attempt in 0..5 {
        if attempt > 0 {
            wait(Duration::from_millis(100 << (attempt - 1)));
        }
        before()?;
        if start.elapsed() >= Duration::from_secs(600) {
            break;
        }
        match spawn() {
            Ok(child) => return Ok(child),
            Err(e) => {
                let retry = matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted);
                #[cfg(unix)]
                let retry = retry || matches!(e.raw_os_error(), Some(libc::EMFILE | libc::ENFILE));
                first.get_or_insert(e);
                if !retry { break; }
            }
        }
    }
    Err(first.unwrap_or_else(|| io::ErrorKind::TimedOut.into()).into())
}

#[test]
fn queue_spawn_attempts() -> Result<()> {
    let mut waits = Vec::new();
    let mut calls = 0;
    let retry = || -> io::Result<()> {
        calls += 1;
        Err(io::Error::new(io::ErrorKind::WouldBlock, calls.to_string()))
    };
    let err = spawn_attempts(|| Ok(()), retry, |d| waits.push(d.as_millis())).unwrap_err();
    assert_eq!(err.to_string(), "1");
    assert_eq!(calls, 5);
    assert_eq!(waits, [100, 200, 400, 800]);
    for kind in [io::ErrorKind::TimedOut, io::ErrorKind::PermissionDenied, io::ErrorKind::NotFound] {
        assert!(spawn_attempts::<()>(|| Ok(()), || Err(kind.into()), |_| panic!()).is_err());
    }
    let mut alive = true;
    let mut started = 0;
    let result = spawn_attempts::<()>(
        || { ensure!(std::mem::take(&mut alive), "stopped"); Ok(()) },
        || { started += 1; Err(io::ErrorKind::Interrupted.into()) },
        |_| (),
    );
    assert_eq!(result.unwrap_err().to_string(), "stopped");
    assert_eq!(started, 1);
    Ok(())
}

// A continuation has already crossed the write boundary when Claude reports
// its session. Do not let output from an unverified session claim the receipt.
pub(crate) fn claude_admission(v:&V,expected:Option<&str>,verified:&mut bool)->Result<bool>{
    let init=v["type"]=="system" && v["subtype"]=="init";
    let accepted=init || matches!(v.s("type"),"assistant"|"stream_event") ||
        v["type"]=="result" && v["is_error"]!=true;
    if let Some(session)=expected {
        if init || v["session_id"].is_string(){
            ensure!(!session.is_empty() && v["session_id"]==session,"続行先のセッションが変わりました");
        }
        if init {*verified=true;}
        ensure!(!accepted || *verified,"Claude の続行先を確認できません");
    }
    Ok(accepted)
}

impl Live {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    pub fn reusable(&mut self, c: &V, m: &V, config: &V) -> bool {
        self.group_work.is_none() && self.compatible(c, m, config)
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
        ensure!(!config.yes("look") || matches!(a, "claude" | "codex"),
            "unsupported: 見回りは Claude または Codex を指定してください");
        let mut cmd = agents::command(a, config["permission"] == "read")?;
        let mut pi_file = String::new();
        let mut pi_extension = None;
        // Use each CLI's existing login, without inheriting per-request API credentials.
        for k in API_KEYS {
            cmd.env_remove(k);
        }
        projects::environment::apply_session(&mut cmd, &config["projectEnv"]);
        cmd.env_remove(arguments::SESSION_ENV);
        if let Some(claim) = config["localCaller"].as_str().or_else(||config["githubDraft"].as_str()) {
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
        mcp::for_provider(&config,&mut tools)?;
        let policy=claude_tools::Policy::new(&cmd,&config,&mut tools);
        #[cfg(any(windows,test))]
        let tool_relay = if policy.off {None} else {mcp::relay::start(&config, &mut tools, &mut cmd)?};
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

        }
        tools
            .as_object_mut()
            .unwrap()
            .retain(|_, v| v["enabled"] != false);
        match a {
            "pi" => {
                cmd.env_remove("HERDR_POD_PI_SERVERS");
                if mode == "read" {
                    cmd.args(["--no-tools", "--no-mcp", "--no-session", "--no-extensions"]);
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
                    pi_extension=mcp::launch::pi_extension(root,&tools,&mut cmd)?;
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
                    let mut file=file.open(&path)?;
                    file.write_all(rules.as_bytes())?;
                    policy.append(&mut file)?;
                    cmd.arg("--append-system-prompt-file").arg(path);
                } else {
                    policy.standalone(&mut cmd);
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
                if config.yes("startInPlan") {
                    ensure!(mode != "read", "読み取り専用で計画モードは使えません");
                    cmd.args(["--permission-mode", "plan"]);
                } else if let Some(flag) = match mode {
                    "ask" => Some("default"),
                    "auto" => Some("auto"),
                    "accept-edits" => Some("acceptEdits"),
                    "full-access" => {
                        cmd.arg("--dangerously-skip-permissions");
                        None
                    },
                    _ => None,
                } {
                    cmd.args(["--permission-mode", flag]);
                }
                if mode == "read" {
                    if config.yes("quiet") {
                        cmd.arg("--no-session-persistence");
                        cmd.args(["--settings", r#"{"disableAllHooks":true}"#]);
                    }
                    if config.yes("look") {
                        // Only the built-in look tools, with no user MCP servers or shell.
                        let token=config.field("lookCaller",256)?;
                        cmd.env(arguments::SESSION_ENV,token).env("HERDR_BOTS_HOME",config.field("callerHome",32768)?);
                        cmd.arg("--mcp-config").arg(json!({"mcpServers":{"pod_look":
                            {"command":executable()?,"args":["look-suggest-mcp"]}}}).to_string());
                        cmd.args(["--allowedTools","mcp__pod_look__suggest","mcp__pod_look__connector_act","mcp__pod_look__query"]);
                    }
                    cmd.args([
                        "--tools",
                        if config.yes("look") {
                            "Read,Glob,Grep,LS,TodoWrite,ToolSearch"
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
        skills::command(&mut cmd,a,&config);
        visuals::environment(&mut cmd, &config["chatVisuals"]);
        cmd.current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = spawn_attempts(|| sink.before_start(), || cmd.spawn(), thread::sleep)
            .with_context(|| format!("{a} の起動に失敗しました"))?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let private_tools = policy.off || tools != json!({});
        let mut report = policy.report;
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                claude_tools::Policy::inspect(&mut report,&line);
                if !private_tools && (line.contains("Error:") || line.contains("error:")) {
                    eprintln!("{}", cut(&line, 350))
                }
            }
        });
        let (tx, rx) = mpsc::sync_channel(512);
        let mut first_frame=policy.first_frame;
        let idle_notify=matches!(a,"claude"|"codex").then(||sink.idle_notify()).flatten();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(l)=line else {
                    // A broken stream cannot prove a refusal at startup.
                    if let Some(signal)=first_frame.take() {let _=signal.send(());}
                    break;
                };
                if let Ok(event) = serde_json::from_str::<V>(&l) {
                    if let Some(signal)=first_frame.take() {let _=signal.send(());}
                    let notify=idle_notify.as_ref().filter(|_|late::wakes(&event)||codex_goal::wakes(&event));
                    match tx.try_send(event) {
                        Ok(())=>{}
                        Err(TrySendError::Disconnected(_))=>break,
                        // Nobody reads between turns. A full queue would stop
                        // the CLI, and the work in its background with it.
                        Err(TrySendError::Full(event))=>{
                            if let Some(token)=&idle_notify {wakeup::notify(token);}
                            if tx.send(event).is_err() {break;}
                        }
                    }
                    if let Some(token)=notify {wakeup::notify(token);}
                }
            }
            // Work that was still expected can no longer answer.
            drop(tx);
            if let Some(token)=&idle_notify {wakeup::notify(token);}
        });
        let mut client = Self {
            claude_launch:policy.attempt,
            _pi_extension:pi_extension,
            #[cfg(any(windows,test))]
            tool_relay,
            stdin: child.stdin.take(),
            child,
            agent: a.into(),
            session: session.into(),
            transcript_path: None,
            context: None,
            edits: Edits::default(),
            compacted: false,
            agy_instructions: false,
            roots_refused: false,
            offline: Default::default(),
            seq: 0,
            rx,
            config: config.clone(),
            claude_mode: Default::default(),
            group_work: None,
            late: None,
            answered_request: false,
            decided: None,
            cancel_queued: false,
            ended: false,
            deferred: Default::default(),
            codex_additional: false,
            sent_soul: None,
            codex_models: Vec::new(),
            codex_options: V::Null,
            codex_tier: String::new(),
            idle: idle as u64,
            limit: None,
            goal: Default::default(),
            own: Default::default(),
            compact_available: None,
        };
        if a == "claude" && config.yes("startInPlan") {
            client.config.as_object_mut().unwrap().remove("startInPlan");
        }
        // Launch-only settings must not invalidate a reusable child.
        if let Some(keys)=client.config.as_object_mut() {
            for key in ["pauseGoal","goalHeld","linkedFolder","ownSkillFolders","skillArgs","skillEnv"] { keys.remove(key); }
        }
        if a == "codex" {
            let init = client.call(
                "initialize",
                // A normal connection may later receive a Plan turn. Codex
                // negotiates its collaboration options only at initialization.
                json!({"clientInfo":{"name":"herdr_bots","title":"Herdr Bots","version":"0.1.0"},"capabilities":{"experimentalApi":true}}),
                sink,
            )?;
            client.codex_additional = context::codex::supported(init.s("userAgent"));
            client.write(json!({"method":"initialized"}))?;
            if let Some(folder)=config["linkedFolder"].as_str() {
                client.roots_refused = !client.set_skill_roots(Path::new(folder),sink)?;
            }
            let mut p = if config["loginServer"].is_string() {
                json!({"ephemeral":true,"sandbox":"read-only","approvalPolicy":"never"})
            } else {codex_policy(mode)};
            p["cwd"] = json!(cwd);
            // Codex needs these again when rebuilding the context on resume.
            if let Some((rules, _)) = launch {
                p["developerInstructions"] = json!(rules);
            }
            if !model.is_empty() {
                p["model"] = json!(model)
            }
            if mode == "read" || tools != json!({}) {
                let effective = client.call("config/read", json!({"cwd":cwd}), sink)?;
                p["config"] = if let Some(name)=config["loginServer"].as_str() {
                    mcp::launch::codex_login(name,&tools,&effective)?
                } else if mode == "read" {
                    mcp::launch::codex_read_only(&effective,config.yes("look"))?
                } else {
                    mcp::launch::codex_tools(&tools, &effective, &config)?
                };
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
            client.own.held=config.yes("goalHeld");
            if method=="thread/resume" {
                if config.yes("pauseGoal") {
                    client.hold_goal(false,sink)?;
                    sink.goal_held(false)?;
                } else if sink.interaction_mode()==Some("plan") {client.hold_goal(true,sink)?;}
            }
            let r = client.call(method, p, sink)?;
            client.session = r["thread"].field("id", 300)?.to_owned();
            if method=="thread/resume" {ensure!(client.session==session,"続行先のセッションが変わりました");}
            client.transcript_path = r["thread"]["path"].as_str().map(PathBuf::from);
            sink.selected_model(r.s("model"));
            let mut previous=client.config.as_object_mut().and_then(|values|values.remove("previousCodex")).unwrap_or_default();
            // A cleared input is distinct from resuming a turn that never had
            // an override. Do not revive the previous (possibly clamped) value.
            if effort.is_empty() && !previous.s("requestedEffort").is_empty() {
                previous["effort"] = V::Null;
            }
            client.codex_options=policy::codex_report(&r,&previous);
            client.codex_tier = r.s("serviceTier").to_owned();
            if !effort.is_empty() || config["serviceTier"].is_string() || client.codex_options["effort"].is_string() {
                // Discover on the same initialized CLI and cwd as this session.
                // Older servers may lack model/list. Its absence is not a turn failure.
                client.codex_models = client.codex_catalog(sink)?;
                if client.codex_models.is_empty() {
                    client.codex_models = models::cached_codex_rows();
                }
            }
        } else if a == "pi" {
            if !pi_file.is_empty() {
                client.transcript_path = Some(Path::new(config.s("sessionRoot")).join(format!("{pi_file}.jsonl")));
            }
            client.session = pi_file;
        } else if agents::acp(a) {
            let capabilities=client.call("initialize", json!({"protocolVersion":1,"clientCapabilities":forms::capabilities(a,&config),"clientInfo":{"name":"herdr-bots","version":"0.1.0"}}), sink)?;
            if a == "grok" { client.goal.initialized(&capabilities); }
            let servers=mcp::launch::acp_servers(a,&tools,&cmd,Path::new(cwd))?;
            let mut p = json!({"cwd":cwd,"mcpServers":servers});
            if session.is_empty() || capabilities["agentCapabilities"]["loadSession"] == false {
                ensure!(!config.yes("requireSession"),"この Agent では以前の会話を再開できません");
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
            ensure!(!config.yes("requireSession") || client.session==session,"続行先のセッションが変わりました");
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
        sink.check_background()?;
        let result = self.write(frame);
        sink.answer_written(result.is_ok());
        result
    }
    fn request(&mut self, method: &str, params: V) -> Result<u64> {
        self.seq += 1;
        self.write(json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params}))?;
        Ok(self.seq)
    }
    fn codex_catalog(&mut self, sink: &mut impl Sink) -> Result<Vec<V>> {
        let end = Instant::now() + Duration::from_secs(3);
        let mut rows = Vec::new();
        let mut cursor = V::Null;
        while Instant::now() < end && rows.len() < 1024 {
            let mut params = json!({"limit":100,"includeHidden":false});
            if cursor.is_string() {
                params["cursor"] = cursor.clone();
            }
            let request = self.request("model/list", params)?;
            let page = loop {
                if Instant::now() >= end {
                    return Ok(models::codex_rows(&json!(rows)));
                }
                if let Some(packet) = self.next(sink)?
                    && packet["id"] == request
                {
                    break packet;
                }
            };
            if let Some(entries) = page["result"]["data"].as_array() {
                rows.extend(entries.iter().take(1024 - rows.len()).cloned());
            }
            let next = page["result"]["nextCursor"].clone();
            if !next.is_string() || next == cursor {
                break;
            }
            cursor = next;
        }
        Ok(models::codex_rows(&json!(rows)))
    }
    fn next(&mut self, sink: &mut impl Sink) -> Result<Option<V>> {
        self.next_for_turn(sink, None)
    }
    fn next_for_turn(&mut self, sink: &mut impl Sink, permission: Option<&mut live_permission::Pick>) -> Result<Option<V>> {
        sink.tick()?;
        let v = match self.deferred.pop_front().map(Ok).unwrap_or_else(|| self.rx.recv_timeout(Duration::from_millis(80))) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(_) => bail!(
                "{} の接続が終了しました。端末を確認してください。",
                self.agent
            ),
        };
        self.claude_launch=None;
        if let Some(late)=&mut self.late {late.observe(&v,&self.session);}
        sink.check_background()?;
        self.goal.observe(&self.agent, &self.session, &v);
        if self.agent == "codex" {self.own.observe(&self.session, &v);}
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
            self.respond(&v, sink, permission)?;
            self.answered_request = true;
            return Ok(None);
        }
        Ok(Some(v))
    }
    pub(crate) fn call(&mut self, m: &str, p: V, sink: &mut impl Sink) -> Result<V> {
        self.call_within(Duration::from_secs(120), m, p, sink)
    }
    fn call_within(&mut self, limit: Duration, m: &str, p: V, sink: &mut impl Sink) -> Result<V> {
        let id = self.request(m, p)?;
        let start = Instant::now();
        // An input joins the turn that a goal has already opened. What came
        // before the receipt is part of that turn.
        let joins = m == "turn/start" && self.goal_runs();
        let mut early = Vec::new();
        while start.elapsed() < limit {
            let Some(v) = self.next(sink)? else { continue };
            if joins && v["id"] != id {
                early.push(v);
            } else if v["id"] == id {
                for frame in early.into_iter().rev() {
                    self.deferred.push_front(frame);
                }
                if m == "turn/start" && !v["error"].is_null() {
                    sink.refused(false)?;
                }
                if m=="thread/start" && self.config["permission"]=="auto" &&
                    v["error"]["data"]["reason"]=="autoPermissionUnavailable" {
                    self.stdin.take();
                    let _=self.child.kill();
                    if self.child.wait().is_ok(){return Err(AutoUnavailable.into())}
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
                    let Some(choice) = self.decide(v, sink, &format!("{}\n{}", v.s("title"), v.s("message")), false, false, None)?
                        else { return Ok(()) };
                    let ok = choice != Approval::Deny;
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
                    let Some(answers) = self.question(v, sink, &qs)? else { return Ok(()) };
                    if let Some(values) = answers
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
    fn respond(&mut self, v: &V, sink: &mut impl Sink,
        mut permission: Option<&mut live_permission::Pick>) -> Result<()> {
        let inputs = &v["params"];
        let readonly = self.config["permission"] == "read";
        if self.agent == "claude" {
            let req = &v["request"];
            if req["subtype"] == "can_use_tool" && req["tool_name"] == "AskUserQuestion" {
                let mut input = req["input"].clone();
                let answers = if self.config["quiet"] == true {
                    None
                } else {
                    let Some(answers) = self.question(v, sink, &input["questions"])? else { return Ok(()) };
                    answers
                };
                let result = if let Some(values) = answers {
                    let mut map = json!({});
                    for (q, a) in input["questions"].as_array().unwrap().iter().zip(values) {
                        if !a.is_null() && a!=json!([]){map[q.s("question")] = a;}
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
            let plan = req["tool_name"]=="ExitPlanMode"
                && !req["input"].s("plan").trim().is_empty()
                && sink.interaction_mode()==Some("plan");
            let description = if plan { requests::plan_text(&req["input"]) }
                else { format!("{}\n{}", req.s("tool_name"), req["input"]) };
            let decision =
                if req["subtype"] != "can_use_tool" || readonly {
                    Approval::Deny
                } else {
                    let detail=match &rules {
                        Some(rules)=>format!("{description}\nセッション中の許可に含める規則\n{rules}"),
                        None=>description.clone()
                    };
                    let Some(choice) = self.decide(v, sink, &detail, rules.is_some(), plan, permission.as_deref_mut())?
                        else { return Ok(()) };
                    choice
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
            if decision==Approval::Deny && let Some(feedback)=sink.rejection_feedback(){
                answer["message"]=json!(feedback);
            }
            if plan && decision!=Approval::Deny {
                self.leave_approved_plan(sink, permission)?;
            }
            return self.write_answer(json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":answer}}),sink);
        }
        let value = match v.s("method") {
            "item/tool/requestUserInput" if readonly => {
                return self.write(json!({"jsonrpc":"2.0","id":v["id"],"error":{"code":-32601,
                    "message":"読み取り専用の実行では入力を要求できません"}}));
            }
            "mcpServer/elicitation/request" if readonly || !inputs["turnId"].is_string() =>
                json!({"action":"decline","content":null,"_meta":null}),
            "mcpServer/elicitation/request" if forms::tool_call(inputs) => {
                let Some(choice)=self.decide(v,sink,&forms::tool_text(inputs),forms::keeps_for_session(inputs),false,None)?
                    else {return Ok(())};
                forms::tool_reply(choice)
            }
            "mcpServer/elicitation/request" => match self.fill_form(v, sink)? {
                forms::Reply::Withdrawn => return Ok(()),
                forms::Reply::Unsupported => json!({"action":"decline","content":null,"_meta":null}),
                forms::Reply::Given(mut reply) => {
                    reply["_meta"] = V::Null;
                    reply
                }
            },
            "elicitation/create" if forms::offered(&self.agent, &self.config) && inputs["sessionId"] == self.session.as_str() =>
                match self.fill_form(v, sink)? {
                    // ACP still expects one reply to a request it has cancelled.
                    forms::Reply::Withdrawn => return self.write(json!({"jsonrpc":"2.0","id":v["id"],"result":{"action":"cancel"}})),
                    // agy then asks in plain words.
                    forms::Reply::Unsupported => return self.write(json!({"jsonrpc":"2.0","id":v["id"],
                        "error":{"code":-32602,"message":"Unsupported ACP elicitation form"}})),
                    forms::Reply::Given(reply) => reply,
                },
            "item/tool/requestUserInput" => {
                let mut answers = json!({});
                let values = if self.config["quiet"] == true { None } else {
                    let Some(values) = self.question(v, sink, &inputs["questions"])? else { return Ok(()) };
                    values
                };
                if let Some(values) = values {
                    for (q, a) in inputs["questions"].as_array().unwrap().iter().zip(values) {
                        answers[q.s("id")] = json!({"answers":if a.is_array(){a}else if a.is_null(){json!([])}else{json!([a])}});
                    }
                }
                json!({"answers":answers})
            }
            "applyPatchApproval"|"execCommandApproval"=>{
                let Some(ok)=self.allowed(v,sink,&format!("{}\n{}",v.s("method"),inputs))? else {return Ok(())};
                json!({"decision":if ok{"approved"}else{"denied"}})
            }
            "item/permissions/requestApproval" => {
                let Some(ok) = self.allowed(v, sink, &format!("この応答の間だけ権限を許可しますか\n{}", inputs))? else { return Ok(()) };
                json!({"scope":"turn","permissions":if ok{inputs["permissions"].clone()}else{json!({})}})
            }
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                let description=format!("{}\n{}",v.s("method"),inputs);
                let available=inputs["availableDecisions"].as_array();
                let offered=|name:&str|available.is_none_or(|a|a.iter().any(|d|d==name));
                let choice=if readonly||!offered("accept"){Approval::Deny} else {
                    let scoped=available.is_some()&&offered("acceptForSession");
                    let Some(choice)=self.decide(v,sink,&description,scoped,false,None)? else {return Ok(())};
                    choice
                };
                json!({"decision":match choice{Approval::Deny if offered("decline")=>"decline",Approval::Deny=>"cancel",Approval::Once=>"accept",Approval::Session=>"acceptForSession"}})
            }
            "session/request_permission" if !readonly && self.config["quiet"] != true
                && let Some(questions) = forms::interaction(&self.agent, inputs) => {
                let chosen = self.question(v, sink, &questions)?.flatten()
                    .and_then(|answers| forms::chosen(&questions, &answers));
                match chosen {
                    Some(id) => json!({"outcome":{"outcome":"selected","optionId":id}}),
                    None => json!({"outcome":{"outcome":"cancelled"}}),
                }
            }
            "session/request_permission" => {
                let Some(ok) = self.allowed(v, sink, &format!("{}\n{}", inputs["toolCall"].s("title"), inputs["toolCall"]))? else {
                    // ACP still expects one reply to a request it has cancelled.
                    return self.write(json!({"jsonrpc":"2.0","id":v["id"],"result":{"outcome":{"outcome":"cancelled"}}}));
                };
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
                self.run_inner(&input, &[], sink, true, false, None)
            }
            _ => bail!("この Agent では /compact は使えません"),
        }
    }
    pub fn run(
        &mut self,
        body: &str,
        images: &[String],
        sink: &mut impl Sink,
        additional: Option<context::codex::Additional>,
    ) -> Result<String> {
        let answer=self.run_inner(body, images, sink, false, false, additional);
        self.release_goal(sink);
        answer
    }
    fn run_inner(
        &mut self,
        body: &str,
        images: &[String],
        sink: &mut impl Sink,
        compact: bool,
        woken: bool,
        additional: Option<context::codex::Additional>,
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
            let data = sink.image_data(path)?;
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
        if !compact && agent == "codex" {
            self.append_skills(body,&sink.skill_refs(None)?,&mut parts,sink)?;
        }
        let mut turn = String::new();
        let mut request = 0;
        let input = Uuid::new_v4().to_string();
        if agent == "claude" && let Some(id) = sink.late_turn() {
            self.late.get_or_insert_default().begin(id, if woken { "" } else { &input });
        }
        self.answered_request = false;
        self.ended = false;
        if !woken { sink.submitting()?; }
        match agent.as_str() {
            "codex" if woken => {
                turn = self.goal_turn().context("Codex の続きの応答がありません")?;
                self.own.reading(&turn, None);
                sink.event("checkpoint", &json!({"threadId":sid,"turn":turn}).to_string())?;
            }
            _ if woken => {}
            "codex" => {
                if self.goal_runs() && sink.interaction_mode()==Some("plan") {self.hold_goal(true,sink)?;}
                let configured_model = self.config.s("model");
                let row=policy::codex_row(&self.codex_models,configured_model,&self.codex_options);
                let mut p=policy::codex_turn(self.config.s("permission"),configured_model,row,self.config.s("effort"),&self.codex_options);
                policy::set_codex_mode(&mut p,sink.interaction_mode())?;
                let applied=json!({"model":p["model"],"effort":p["effort"],
                    "requestedEffort":self.config["effort"]});
                p["threadId"]=json!(sid);
                p["input"]=json!(parts);
                if let Some(tier) = self.config["serviceTier"].as_str() {
                    // A per-turn selection must not stick to the underlying thread.
                    p["serviceTierForTurn"] = json!(models::codex_tier(
                        &self.codex_models,
                        row,
                        tier,
                        &self.codex_tier
                    ));
                }
                let update = match additional {
                    Some(a) => a.attach(&mut p, self.sent_soul.as_ref(), now())?,
                    None => None,
                };
                let result = self.call("turn/start", p, sink)?;
                if update.is_some() {
                    self.sent_soul = update;
                }
                self.codex_options=applied;
                turn = result["turn"].field("id", 300)?.to_owned();
                self.own.reading(&turn, sink.late_turn());
                sink.accepted()?;
                sink.event("appliedCodex",&self.codex_options.to_string())?;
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
            _ => self.write(json!({"type":"user","uuid":input,"message":{"role":"user","content":parts}}))?,
        }
        let mut denials = std::collections::HashSet::new();
        let mut prose = prose::Prose::default();
        let mut message_id = V::Null;
        let mut boundary = false;
        let mut steer = None;
        let mut interrupt: Option<(u64,Instant)> = None;
        let mut interrupt_check = Instant::now();
        let mut permission = live_permission::Pick::new(self.config.s("permission"));
        let mut permission_check = None::<Instant>;
        let mut claude_interrupt: Option<(String, Instant)> = None;
        let mut interrupted = false;
        let mut terminal = None;
        let mut replay: Option<(String, i64, Instant)> = None;
        let mut claude_ready = false;
        // The process already proved its session before it could be woken.
        let mut claude_verified=woken;
        let mut speaking=false;
        // Codex drops the answer it is writing when a steer arrives.
        let mut writing=false;
        let mut finished=prose::Prose::default();
        let mut withdrawn=false;
        let mut other_ended=false;
        let mut requeued:Option<Instant>=None;
        let mut group_tasks = (agent == "claude" && !compact && sink.group_task_origin().is_some())
            .then(automation::Tasks::default);
        let mut tasks = (agent == "claude" && !compact && sink.wait_for_background())
            .then(automation::Tasks::chain);
        let mut wait: Option<automation::Wait> = None;
        let started = Instant::now();
        loop {
            if let (Some(wait), Some(tasks)) = (&wait, &tasks) {
                sink.check_background()?;
                if wait.over(tasks) { break; }
            }
            ensure!(
                !compact || started.elapsed() < Duration::from_secs(600),
                "{agent} の要約完了を確認できません"
            );
            if let Some((_, sent)) = interrupt {
                ensure!(sent.elapsed() < Duration::from_secs(10), "cancelUnconfirmed: 中断の応答を確認できません");
            } else if agent=="codex" && !compact && steer.is_none()
                && interrupt_check.elapsed()>=Duration::from_millis(75) {
                interrupt_check=Instant::now();
                if sink.interrupt_requested(&turn)? {
                    self.pause_goal()?;
                    let rid=self.request("turn/interrupt",json!({"threadId":sid,"turnId":turn}))?;
                    interrupt=Some((rid,Instant::now()));
                }
            }
            if let Some((_, sent)) = &claude_interrupt {
                ensure!(interrupted || sent.elapsed() < Duration::from_secs(3), "cancelUnconfirmed: Claude の中断を確認できません");
                // A withdrawn input has no result to wait for.
                if withdrawn && sent.elapsed() >= Duration::from_secs(5) {
                    let origin = self.late.as_mut().and_then(late::Late::take_origin);
                    sink.late_words(origin)?;
                    sink.interrupt_result(&turn, "confirmed", "")?;
                    bail!("本人が応答を中断しました");
                }
            } else if let Some(since) = requeued {
                ensure!(!overdue(Instant::now(), since, self.decided), "cancelUnconfirmed: Claude の中断を確認できません");
            } else if agent == "claude" && claude_ready && !compact && replay.is_none()
                && interrupt_check.elapsed() >= Duration::from_millis(75) {
                interrupt_check = Instant::now();
                if sink.interrupt_requested(&turn)? {
                    let id = uid();
                    // It would also drop the reports of other work that wait.
                    let withdraw = self.cancel_queued && self.late.as_ref().is_some_and(late::Late::unread);
                    self.write(turn_interrupt::claude_request(&id,withdraw))?;
                    claude_interrupt = Some((id, Instant::now()));
                }
            }
            if !compact && interrupt.is_none() && claude_interrupt.is_none()
                && (agent == "codex" || agent == "claude" && !self.session.is_empty())
                && permission_check.is_none_or(|t| t.elapsed() >= Duration::from_millis(75))
            {
                permission_check = Some(Instant::now());
                self.poll_permission(&mut permission, sink);
            }
            if agent == "codex"
                && !compact
                && interrupt.is_none()
                && steer.is_none()
                && !(woken && writing)
                && let Some((mid, body)) = sink.follow()?
            {
                let Ok(rows) = sink.skill_refs(Some(mid)) else {
                    // The queued pick disappeared. Let its own turn report the
                    // failure without interrupting the ongoing response.
                    sink.steered(mid,false,"")?;
                    continue;
                };
                let mut input = vec![json!({"type":"text","text":body,"text_elements":[]})];
                self.append_skills(&body,&rows,&mut input,sink)?;
                steer = Some((self.request("turn/steer", json!({"threadId":sid,"expectedTurnId":turn,"input":input}))?, mid));
            }
            if agent == "claude"
                && !compact
                && claude_ready
                && wait.is_none()
                && !permission.uncertain
                && claude_interrupt.is_none()
                && requeued.is_none()
                && self.deferred.is_empty()
                && replay.is_none()
                && let Some((mid, body)) = sink.follow()?
            {
                if !self.settle_fallback(sink)? {
                    sink.steered(mid, false, "")?;
                    continue;
                }
                let uuid = Uuid::new_v4().to_string();
                self.write(json!({"type":"user","uuid":uuid,"message":{"role":"user","content":[{"type":"text","text":body}]}}))?;
                replay = Some((uuid, mid, Instant::now()));
            }
            if let Some((_, _, sent)) = &replay {
                // The CLI reads nothing while a card waits for its owner.
                ensure!(!overdue(Instant::now(), *sent, self.decided), "Claude の追記の受領を確認できません");
            }
            let Some(mut v) = self.next_for_turn(sink, (!compact && claude_interrupt.is_none())
                .then_some(&mut permission))? else {
                // A subagent can ask for permission while the lead is at rest.
                // Its answer ends this turn. The lead speaks in a later one.
                if woken && agent == "claude" && !speaking && self.answered_request { return Ok(String::new()); }
                continue
            };
            speaking |= matches!(v.s("type"), "assistant" | "stream_event" | "result")
                && !v["parent_tool_use_id"].is_string();
            if let Some(action) = permission.observe(&v) {
                self.finish_permission(&mut permission, action, sink);
                // A superseding pick may have been committed while the reply
                // was in transit. Re-read before considering a queued steer.
                permission_check = None;
                continue;
            }
            // The end of another answer does not end this one.
            let stray = agent == "claude" && v["type"] == "result" && (late::placeholder(&v)
                || !woken && self.late.as_ref().is_some_and(|late| late.foreign(&v)));
            if stray {
                other_ended = true;
            } else if matches!(v.s("type"), "assistant" | "stream_event") && !v["parent_tool_use_id"].is_string() {
                other_ended = false;
            }
            if requeued.is_some() && v["type"] == "user" && v["uuid"] == input {
                // The stopped input begins now. Stop it for good.
                requeued = None;
            }
            // Claude may send result before the interrupt reply. Drain both
            // for this turn before reusing its process for a queued message.
            if let Some((id, _)) = &claude_interrupt {
                let (mut over, mut queued) = (false, false);
                if !interrupted && let Some(reply) = turn_interrupt::claude_response(&v, id, &turn) {
                    interrupted = reply.yes("cancelled");
                    if interrupted {
                        withdrawn = turn_interrupt::claude_withdrew(&v, &input);
                        over = withdrawn && other_ended;
                        queued = other_ended && turn_interrupt::claude_still_queued(&v, &input);
                    } else {
                        sink.interrupt_result(&turn, "rejected", reply["refusal"].s("detail"))?;
                        claude_interrupt = None;
                    }
                    if !over && !queued {
                        let Some(result) = terminal.take() else { continue };
                        v = result;
                    }
                } else if v["type"] == "result" && !interrupted && !stray {
                    terminal = Some(v);
                    continue;
                }
                let other = stray && !late::placeholder(&v);
                if interrupted && other {
                    // An answer that ended before Stop reached it is kept.
                    let origin = self.late.as_mut().and_then(late::Late::take_origin);
                    if v.yes("is_error") { sink.late_words(origin)?; } else { sink.late_reply(origin, &v)?; }
                }
                if interrupted && !withdrawn && (queued || other) {
                    prose.clone_from(&finished);
                    claude_interrupt = None;
                    interrupted = false;
                    requeued = Some(Instant::now());
                    continue;
                }
                if interrupted && (over || v["type"] == "result" && (!stray || withdrawn)) {
                    ensure!(v["session_id"].is_null() || v["session_id"] == self.session,
                        "Claude の中断対象が変わりました");
                    // An input taken back unread has no words of its own.
                    if withdrawn {
                        let origin = self.late.as_mut().and_then(late::Late::take_origin);
                        sink.late_words(origin)?;
                    }
                    sink.interrupt_result(&turn, "confirmed", "")?;
                    bail!("本人が応答を中断しました");
                }
            }
            let claude_accepted=agent=="claude" && claude_admission(
                &v,self.config.yes("requireSession").then_some(sid.as_str()),&mut claude_verified)?;
            if agent=="claude" && v["type"]=="system" && v["subtype"]=="init" && v["parent_tool_use_id"].is_null() {
                let session=v.field("session_id",300)?;
                let same_session = self.session.is_empty() || self.session == session;
                sink.event("session",session)?;
                self.session=session.to_owned();
                // A later report can omit the list without taking it back.
                self.cancel_queued |= v["capabilities"].as_array()
                    .is_some_and(|list|list.iter().any(|name|name==turn_interrupt::CANCEL_QUEUED));
                let settle = self.claude_mode.root_init(&v, self.config.s("permission"));
                sink.selected_model(v.s("model"));
                if settle && same_session && !compact && claude_interrupt.is_none() && replay.is_none() {
                    // The initial prompt is already on the wire. Drain any
                    // foreground events before consuming a queued follow-up.
                    self.settle_fallback(sink)?;
                }
            }
            if agent=="claude" && v["type"]=="system" && v["subtype"]=="status"
                && (v["session_id"].is_null() || v["session_id"]==self.session) {
                self.claude_mode.report(&v);
            }
            if claude_accepted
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
                if let Some(wait) = &mut wait && let Some(tasks) = &mut tasks {
                    wait.observe(tasks, &v, &self.session)?;
                } else if let Some(tasks) = &mut tasks && !stray {
                    tasks.observe(&v, &self.session)?;
                }
                if let Some(tasks) = &mut group_tasks && !stray {
                    tasks.observe_group(&v, &self.session)?;
                }
                self.edits.claude(&cwd, &v);
                self.edits.publish(sink)?;
                self.compacted |= v["type"] == "system" && v["subtype"] == "compact_boundary";
                if !claude_ready && matches!(v.s("type"), "assistant" | "stream_event") {
                    claude_ready=true;
                    // The stdio protocol has no turn ID. Each invocation
                    // owns one local ID until its terminal result.
                    turn = uid();
                    sink.event("claudeReady", &turn)?;
                }
                if let Some((uuid, id, _)) = &replay
                    && v["type"] == "user"
                    && v.s("uuid") == uuid
                {
                    prose.settle(sink)?;
                    if sink.steered(*id, true, prose.as_str())? {
                        prose = prose::Prose::default();
                        finished = prose::Prose::default();
                    }
                    replay = None;
                    continue;
                }
            }
            if let Some((rid,_))=interrupt && v["id"]==rid {
                if !v["error"].is_null() {
                    sink.interrupt_result(&turn,"rejected",v["error"].s("message"))?;
                    interrupt=None;
                }
                // The RPC reply only acknowledges receipt. Wait for turn/completed.
                continue;
            }
            if let Some((rid, mid)) = steer
                && v["id"] == rid
            {
                prose.settle(sink)?;
                if sink.codex_steered(mid, Some(&v), &turn, &prose.full())? {
                    prose = prose::Prose::default();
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
                    "tool_execution_start" => {
                        prose.keep(sink)?;
                        sink.event("tool", v.s("toolName"))?
                    }
                    "message_end" if v["message"]["role"] == "assistant" => {
                        let msg = &v["message"];
                        ensure!(
                            !matches!(msg.s("stopReason"), "error" | "aborted"),
                            "Pi {}",
                            msg.s("errorMessage")
                        );
                        let said = msg["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|p| p["type"] == "text")
                            .map(|p| p.s("text"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        prose.whole(&said, sink)?;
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
                        "agent_message_chunk" => {
                            let id = &update["messageId"];
                            if id.is_string() && message_id.is_string() && *id != message_id {
                                prose.begin(sink)?;
                            }
                            message_id = id.clone();
                            delta = update["content"].s("text")
                        }
                        "tool_call" => {
                            prose.keep(sink)?;
                            sink.event("tool", update.s("title"))?
                        }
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
                    if v["method"] == "thread/tokenUsage/updated" { self.goal.codex_usage(p); }
                    let item = &p["item"];
                    writing = codex_goal::writing(writing, v.s("method"), item);
                    match v.s("method") {
                        "item/autoApprovalReview/completed" if p["turnId"]==turn && !compact => {
                            if let Some((id,notice))=policy::codex_denial(p)
                                && denials.len()<64 && denials.insert(id) {
                                sink.event("reviewDenied",&notice)?;
                            }
                        }
                        "thread/compacted" => self.compacted = true,
                        "item/completed" if item["type"] == "contextCompaction" => {
                            self.compacted = true
                        }
                        "item/completed" if item["type"] == "fileChange" && p["turnId"] == turn => {
                            self.edits.codex(&cwd, item);
                            self.edits.publish(sink)?;
                        }
                        // A question asked without waiting. It has no delta, and its
                        // phase is that of a final answer.
                        "item/started" | "item/completed"
                            if item["type"] == "agentMessage" && item["delivery"] == "async" =>
                        {
                            if v["method"] == "item/completed" {
                                prose.ask(item, sink)?;
                            }
                        }
                        // R399. The plan of Plan mode is no agentMessage.
                        "item/agentMessage/delta" | "item/plan/delta" => delta = p.s("delta"),
                        "item/started" if matches!(item.s("type"), "agentMessage" | "plan") => prose.begin(sink)?,
                        "item/completed" if item["type"] == "plan" => prose.plan(item.s("text"), sink)?,
                        "item/completed" if item["type"] == "agentMessage" => {
                            prose.whole(item.s("text"), sink)?;
                        }
                        "item/started"
                            if matches!(
                                item.s("type"),
                                "commandExecution" | "fileChange" | "mcpToolCall" | "webSearch"
                            ) =>
                        {
                            prose.keep(sink)?;
                            sink.event("tool", item["command"].as_str().unwrap_or(item.s("type")))?
                        }
                        "turn/completed" if p["turn"]["id"] == turn => {
                            self.own.ended(self.goal.pursuing());
                            if interrupt.is_some() && p["turn"]["status"]=="interrupted" {
                                // The turn may have set a goal after the first pause.
                                self.pause_goal()?;
                                sink.interrupt_result(&turn,"confirmed","")?;
                                bail!("本人が応答を中断しました");
                            }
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
                    "system" if v["subtype"]=="model_refusal_fallback"=>{
                        if let Some(fallback)=policy::claude_fallback(&v,self.config.s("model")){
                            sink.event("modelFallback",&fallback.to_string())?;
                            self.config["model"]=fallback["model"].clone();
                            self.claude_mode.report(&fallback);
                        }
                    }
                    "system" if v["subtype"] == "compact_boundary" => boundary = true,
                    "stream_event" if !v["parent_tool_use_id"].is_string() => delta = v["event"]["delta"].s("text"),
                    "assistant" => {
                        // A subagent's words belong to its own report.
                        let own = !v["parent_tool_use_id"].is_string();
                        if let Some(parts) = v["message"]["content"].as_array() {
                            for part in parts {
                                if part["type"] == "tool_use" {
                                    if own { prose.keep(sink)?; }
                                    sink.event("tool", part.s("name"))?;
                                }
                                // The failed result repeats the words of an API error.
                                if own && part["type"] == "text" && !v["error"].is_string() {
                                    prose.whole(part.s("text"), sink)?;
                                }
                            }
                        }
                    }
                    "result" if wait.is_some() => {
                        if late::placeholder(&v) { continue; }
                        // The answer of a wake turn. The last one is the result
                        // of the run, unless other work of this chat woke it.
                        let origin = self.late.as_mut().and_then(late::Late::take_origin);
                        if origin.is_some() && origin != sink.late_turn() {
                            sink.late_reply(origin, &v)?;
                            prose.clone_from(&finished);
                            continue;
                        }
                        ensure!(!v.yes("is_error"), "Claude {}", v.s("result"));
                        sink.claude_usage(&v, &self.session);
                        prose.answer(v.s("result"), sink)?;
                        if prose.as_str().trim().is_empty() {
                            prose.clone_from(&finished);
                        }
                        prose.keep(sink)?;
                        sink.event("answered", "")?;
                        finished.clone_from(&prose);
                        continue;
                    }
                    "result" => {
                        if late::placeholder(&v) { continue; }
                        if !woken && let Some(late)=&mut self.late && late.foreign(&v) {
                            // Background work answered just before this input
                            // was read. Our own answer is still to come.
                            let origin=late.take_origin();
                            // Stop can end that answer before its receipt.
                            if claude_interrupt.is_none() || !v.yes("is_error") {sink.late_reply(origin,&v)?;}
                            else {sink.late_words(origin)?;}
                            prose.clone_from(&finished);
                            continue;
                        }
                        self.ended = true;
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
                            // Our answer is complete, but a follow-up is on its way.
                            prose.answer(v.s("result"), sink)?;
                            sink.event("answered", "")?;
                            finished.clone_from(&prose);
                            continue;
                        }
                        if let Some(tasks)=group_tasks.take().filter(automation::Tasks::pending)
                            && let Some((origin,operation))=sink.group_task_origin() {
                            self.group_work=Some(automation::GroupWork::new(tasks,origin,operation));
                        }
                        sink.claude_usage(&v, &self.session);
                        prose.answer(v.s("result"), sink)?;
                        if tasks.as_ref().is_some_and(automation::Tasks::pending) {
                            // "Started" is not the result. Work of this run is
                            // still open, and Claude answers again when it ends.
                            sink.watch_background(true);
                            wait = Some(automation::Wait::default());
                            prose.keep(sink)?;
                            sink.event("answered", "")?;
                            finished.clone_from(&prose);
                            continue;
                        }
                        break;
                    }
                    _ => {}
                },
            }
            if !delta.is_empty() {
                prose.push(delta, sink)?;
                if !compact {
                    sink.event("stream", prose.as_str())?;
                }
            }
        }
        if let Some((_, id)) = steer {
            sink.codex_steered(id, None, &turn, "")?;
        }
        if wait.is_some() { sink.watch_background(false); }
        let answer = prose.full();
        if woken { return Ok(answer); }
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
/// Claude has 90 seconds to take an input, counted from the last card that its
/// owner settled.
fn overdue(now: Instant, sent: Instant, decided: Option<Instant>) -> bool {
    now.saturating_duration_since(decided.unwrap_or(sent).max(sent)) >= Duration::from_secs(90)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_card_does_not_use_up_the_time_for_an_input() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let now = at(3600);
        assert!(!overdue(now, at(3520), None));
        assert!(overdue(now, at(3509), None));
        assert!(!overdue(now, start, Some(at(3520))));
        assert!(overdue(now, start, Some(at(3509))));
        // An older card changes nothing.
        assert!(!overdue(now, at(3520), Some(start)));
    }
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
            let answer = live.run(input, &[], &mut sink, None)?;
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
            None,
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
