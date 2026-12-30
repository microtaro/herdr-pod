//! Orca bot-agents.ts and */*-acp-launch-spec.ts. Never run a command supplied
//! by a bot profile. Preserve local CLI logins and normal approval defaults.
use super::*;

pub const ALL: &[&str] = &[
    "claude",
    "codex",
    "agy",
    "grok",
    "opencode",
    "omp",
    "pi",
    "cursor",
    "hermes",
    "copilot",
    "opencode2",
    "kimi",
    "kiro",
    "aug",
    "goose",
    "kilo",
    "mimo-code",
    "gemini",
    "droid",
    "qwen-code",
    "cline",
    "devin",
    "codebuddy",
    "muse",
    "dsh",
    "qoder-cn",
];
// Antigravity stays third in the catalog, but follows Pi when choosing a default.
pub fn priority(a: &str) -> usize {
    let index = |id| ALL.iter().position(|&k| k == id).unwrap_or(ALL.len());
    if a == "agy" {
        index("pi") * 2 + 1
    } else {
        index(a) * 2
    }
}
pub fn acp(a: &str) -> bool {
    !matches!(a, "codex" | "claude" | "pi") && ALL.contains(&a)
}
pub fn launch(a: &str) -> (&str, &'static [&'static str]) {
    match a {
        "codex" => ("codex", &["app-server"]),
        "claude" => ("claude", &[]),
        "pi" => ("pi", &["--mode", "rpc"]),
        "grok" => ("grok", &["agent", "stdio"]),
        "cursor" => ("cursor-agent", &["--disable-auto-update", "acp"]),
        "kiro" => (
            "kiro-cli",
            &["acp", "--agent-engine", "v3", "--auth-method", "cli"],
        ),
        "aug" => ("auggie", &["--acp"]),
        "mimo-code" => ("mimo", &["acp"]),
        "gemini" => ("gemini", &["--acp", "--approval-mode", "default"]),
        "droid" => ("droid", &["exec", "--output-format", "acp"]),
        "qwen-code" => ("qwen", &["--acp"]),
        "devin" => ("devin", &["acp", "--process-model", "in-process"]),
        "dsh" => ("dsh", &["--profile", "acp"]),
        "qoder-cn" => ("qoderclicn", &["--acp"]),
        "cline" | "codebuddy" | "copilot" => (a, &["--acp"]),
        _ => (a, &["acp"]),
    }
}
pub fn readable(a: &str) -> bool {
    cfg!(windows)
        || matches!(a, "codex" | "claude")
        || (cfg!(target_os = "linux") && Path::new("/usr/bin/bwrap").is_file())
}
pub fn command(a: &str, read: bool) -> Result<Command> {
    provider::validate(a)?;
    let (program, args) = launch(a);
    let mut cmd = if read && !matches!(a, "codex" | "claude") {
        // The ACP flag for terminal restrictions alone does not prevent file
        // writes. Also restrict the child at the operating system level.
        ensure!(
            readable(a),
            "この実行環境ではこの Agent を読み取り専用で実行できません"
        );
        #[cfg(windows)]
        {
            let mut c = Command::new(executable()?);
            c.args(["read-agent", a]);
            c
        }
        #[cfg(unix)]
        {
            let mut c = Command::new("/usr/bin/bwrap");
            c.args([
                "--die-with-parent",
                "--ro-bind",
                "/",
                "/",
                "--unshare-pid",
                "--proc",
                "/proc",
                "--dev",
                "/dev",
                "--tmpfs",
                "/var/tmp",
                "--setenv",
                "TMPDIR",
                "/var/tmp",
                "--unsetenv",
                "WSL_INTEROP",
            ]);
            let home = PathBuf::from(env::var_os("HOME").context("HOME")?);
            for dir in [
                ".gemini",
                ".config/antigravity",
                ".cache",
                ".pi",
                ".hermes",
                ".config/opencode",
                ".local/share/opencode",
            ] {
                let path = home.join(dir);
                if path.is_dir() && !path.is_symlink() {
                    c.arg("--overlay-src")
                        .arg(&path)
                        .arg("--tmp-overlay")
                        .arg(&path);
                }
            }
            c.args(["--", program]);
            c
        }
    } else {
        platform::command(program)
    };
    cmd.args(args);
    if a == "agy" && read {
        #[cfg(windows)]
        cmd.arg("--sandbox");
        cmd.args([
            "--include-default-customizations=false",
            "--disable-telemetry",
        ]);
    }
    if a == "omp" {
        cmd.env("PI_NO_PTY", "1");
    }
    Ok(cmd)
}
