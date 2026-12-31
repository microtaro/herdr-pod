//! Learn a managed refusal only from an unsuccessful launch before the first
//! protocol frame. The decision is for a later launch, never a prompt retry.
use super::*;
use std::sync::{LazyLock, Mutex};

const TTL: Duration = Duration::from_secs(300);
const NOTICE: &str = "Your organization's Claude Code managed settings disabled this bot's dedicated MCP tools. Do not try to use them or substitute another connection.";
static BLOCKED: Mutex<Vec<(Key, Instant)>> = Mutex::new(Vec::new());
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    file: PathBuf,
    cwd: PathBuf,
    version: SystemTime,
    account: PathBuf,
}
fn key(cmd: &Command, cwd: &Path) -> Option<Key> {
    let executable = Path::new(cmd.get_program());
    let file = if executable.is_absolute() {
        executable.to_owned()
    } else {
        platform::program("claude")?
    };
    if !file.is_absolute() {
        return None;
    }
    let file = file.resolved().ok()?;
    let version = file.metadata().ok()?.modified().ok()?;
    let account = cmd
        .get_envs()
        .find(|(k, _)| *k == "CLAUDE_CONFIG_DIR")
        .map(|(_, value)| value.map(|v| v.to_owned()))
        .unwrap_or_else(|| env::var_os("CLAUDE_CONFIG_DIR"))
        .filter(|p| !p.is_empty())
        .map(|p| cwd.join(p))
        .or_else(|| platform::home().ok().map(|p| p.join(".claude")))?;
    Some(Key {
        file,
        version,
        account,
        cwd: cwd.to_owned(),
    })
}
fn refusal(line: &str) -> bool {
    if line.len() > 4096 || !line.contains("--mcp-config") {
        return false;
    }
    static REPORT: LazyLock<regex::Regex> = LazyLock::new(|| {
        let item = r"(?:--[a-z][a-z0-9-]*|[A-Z][A-Z0-9_]+|[a-z]+ \([a-z ]+\))";
        regex::Regex::new(&format!(r"^(?:(?:Error|error): )?((?:{item}, )*{item}) (?:is|are) disabled by your organization's managed settings \(disableSideloadFlags\)\.?$")).unwrap()
    });
    REPORT
        .captures(line.trim())
        .is_some_and(|m| m[1].split(", ").any(|flag| flag == "--mcp-config"))
}

pub(super) struct Attempt(Key, Receiver<bool>, Receiver<()>);
impl Attempt {
    pub(super) fn exited(self, failed: bool) {
        // Require EOF before any valid frame, including a mode response that
        // never passes through Live::next. An unread or stalled pipe is ambiguous.
        if failed
            && self.1.recv_timeout(Duration::from_millis(100)) == Ok(true)
            && matches!(
                self.2.recv_timeout(Duration::from_millis(100)),
                Err(RecvTimeoutError::Disconnected)
            )
        {
            let mut cache = BLOCKED.lock().unwrap_or_else(|p| p.into_inner());
            cache.retain(|(k, _)| *k != self.0);
            if cache.len() >= 32 {
                cache.remove(0);
            }
            cache.push((self.0, Instant::now() + TTL));
        }
    }
}

#[derive(Default)]
pub(super) struct Policy {
    pub(super) off: bool,
    announce: bool,
    pub(super) attempt: Option<Attempt>,
    pub(super) report: Option<mpsc::Sender<bool>>,
    pub(super) first_frame: Option<mpsc::Sender<()>>,
}
impl Policy {
    pub(super) fn new(cmd: &Command, config: &V, tools: &mut V) -> Self {
        if config["agent"] != "claude" || config["permission"] == "read" || tools == &json!({}) {
            return Self::default();
        }
        let Some(k) = key(cmd, Path::new(config.s("cwd"))) else {
            return Self::default();
        };
        Self::check(k, config, tools, Instant::now())
    }
    fn check(key: Key, config: &V, tools: &mut V, now: Instant) -> Self {
        let mut cache = BLOCKED.lock().unwrap_or_else(|p| p.into_inner());
        cache.retain(|(_, until)| *until > now);
        if cache.iter().any(|(k, _)| k == &key) {
            let announce = config["ownTools"].as_array().is_some_and(|names| {
                names
                    .iter()
                    .filter_map(V::as_str)
                    .any(|name| tools.get(name).is_some())
            });
            *tools = json!({});
            return Self {
                off: true,
                announce,
                ..Self::default()
            };
        }
        let (tx, rx) = mpsc::channel();
        let (signal, frame) = mpsc::channel();
        Self {
            attempt: Some(Attempt(key, rx, frame)),
            first_frame: Some(signal),
            report: Some(tx),
            ..Self::default()
        }
    }
    pub(super) fn append(&self, file: &mut impl Write) -> io::Result<()> {
        if self.announce {
            write!(file, "\n\n{NOTICE}")?;
        }
        Ok(())
    }
    // No private prompt exists for a worker without project instructions.
    // Only this fixed, public policy notice may go in the argument list.
    pub(super) fn standalone(&self, cmd: &mut Command) {
        if self.announce {
            cmd.args(["--append-system-prompt", NOTICE]);
        }
    }
    pub(super) fn inspect(report: &mut Option<mpsc::Sender<bool>>, line: &str) {
        if report.is_some()
            && refusal(line)
            && let Some(tx) = report.take()
        {
            let _ = tx.send(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn managed_launch_is_account_scoped() {
        let msg = "Error: --plugin-dir, --mcp-config, plugins (initialize request) are disabled by your organization's managed settings (disableSideloadFlags)";
        assert!(refusal(msg));
        for s in [
            msg.replace("--mcp-config", "--mcp-config-extra"),
            msg.replace("disableSideloadFlags", "other"),
            format!("prompt {msg}"),
            "unknown option '--mcp-config'".into(),
        ] {
            assert!(!refusal(&s));
        }
        let key = Key {
            file: "claude".into(),
            cwd: "home".into(),
            version: UNIX_EPOCH,
            account: Uuid::new_v4().to_string().into(),
        };
        let tools = json!({"mine":{},"host":{}});
        let cfg = json!({"ownTools":["mine"]});
        let check = |k: Key, t: &mut V, now| Policy::check(k, &cfg, t, now);
        for (failed, answered) in [(false, false), (true, true), (true, false)] {
            let mut first = check(key.clone(), &mut tools.clone(), Instant::now());
            assert!(!first.off);
            Policy::inspect(&mut first.report, msg);
            if answered {
                first.first_frame.as_ref().unwrap().send(()).unwrap();
            }
            drop(first.first_frame);
            first.attempt.unwrap().exited(failed);
        }
        let mut omitted = tools.clone();
        let second = check(key.clone(), &mut omitted, Instant::now());
        assert!(second.off && second.attempt.is_none());
        assert_eq!(omitted, json!({}));
        let mut rules = b"existing".to_vec();
        second.append(&mut rules).unwrap();
        assert_eq!(rules, format!("existing\n\n{NOTICE}").as_bytes());
        let shared = check(key.clone(), &mut json!({"host":{}}), Instant::now());
        let mut rules = b"existing".to_vec();
        shared.append(&mut rules).unwrap();
        assert!(shared.off && rules == b"existing");
        for (policy, count) in [(&second, 2), (&shared, 0)] {
            let mut cmd = Command::new("claude");
            policy.standalone(&mut cmd);
            assert_eq!(cmd.get_args().count(), count);
            if count > 0 {
                assert_eq!(cmd.get_args().last().unwrap(), NOTICE);
            }
        }
        for different in [
            Key {
                cwd: "another".into(),
                ..key.clone()
            },
            Key {
                account: "other".into(),
                ..key.clone()
            },
            Key {
                version: SystemTime::now(),
                ..key.clone()
            },
        ] {
            assert!(!check(different, &mut tools.clone(), Instant::now()).off);
        }
        assert!(!check(key, &mut tools.clone(), Instant::now() + TTL).off);
    }
}
