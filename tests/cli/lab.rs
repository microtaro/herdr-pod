//! One private home per case. Only hc cases see Git, hc and the test providers.
use super::*;
#[cfg(unix)]
use std::os::unix::fs::symlink;

fn private_dir(path: &Path) {
    let dir = &mut fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(dir, 0o700);
    dir.create(path).unwrap();
}

#[cfg(windows)]
pub fn windows_env(cmd: &mut Command, root: &Path, hc: bool) {
    let bin = root.join("bin");
    let system = PathBuf::from(env::var_os("SystemRoot").unwrap());
    let mut paths = vec![bin.clone(), system.join("System32")];
    for name in ["git.exe", "hc.exe"] {
        if name == "hc.exe" && !hc {
            continue;
        }
        let dir = env::split_paths(&env::var_os("PATH").unwrap())
            .find(|p| p.join(name).is_file())
            .unwrap_or_else(|| panic!("{name} is required"));
        paths.push(dir);
    }
    // Windows hc rebuilds PATH for terminal processes. Pin only the offline
    // provider directory in this disposable session, and verify it on startup.
    // The Windows hc pipe name includes USERNAME, including inside hc terminals.
    cmd.env(
        "USERNAME",
        env::var_os("USERNAME").expect("Windows account name"),
    )
    .env("SystemRoot", &system)
    .env("COMSPEC", system.join("System32/cmd.exe"))
    .env("USERPROFILE", root)
    .env("APPDATA", root.join("config"))
    .env("LOCALAPPDATA", root.join("state"))
    .env("TMP", root)
    .env("TEMP", root)
    .env("HERDR_BOTS_BIN", bin)
    .env("PATH", env::join_paths(paths).unwrap());
}
use rusqlite::Connection;
use std::{
    cell::RefCell,
    io::{self, Read, Write},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub const CLI: &str = env!("CARGO_BIN_EXE_herdr-bots");
pub const BASE: &str = env!("CARGO_MANIFEST_DIR");

pub struct Lab {
    pub root: PathBuf,
    pub repo: PathBuf,
    pub home: PathBuf,
    session: Option<String>,
    runtime: std::cell::OnceCell<RefCell<rpc::Client>>,
    stdin: bool,
}

impl Lab {
    pub fn new(suite: &str) -> Self {
        let id = Uuid::new_v4().simple().to_string();
        let root = env::temp_dir().join(format!("herdr-cli-{}", &id[..12]));
        private_dir(&root);
        let mut lab = Self {
            repo: root.join("project"),
            home: root.join("data"),
            root,
            session: None,
            runtime: Default::default(),
            stdin: suite == "local",
        };
        for name in ["data", "bin", "run", "state", "config"] {
            private_dir(&lab.root.join(name));
        }
        if suite == "hc" {
            let bin = lab.root.join("bin");
            // Cargo can replace the test runner while this suite is still running.
            // Keep a single executable per test home, including across hc restarts.
            lab.fixture();
            for name in fixture::PROVIDERS {
                #[cfg(unix)]
                symlink("fixture", bin.join(name)).unwrap();
                #[cfg(windows)]
                fs::hard_link(bin.join("fixture.exe"), bin.join(format!("{name}.exe"))).unwrap();
            }
            // Do not inherit any login directory, provider token or fallback provider on PATH.
            #[cfg(unix)]
            for name in ["hc", "git", "bash", "sh", "which", "date", "env"] {
                let path = env::split_paths(&env::var_os("PATH").unwrap())
                    .map(|p| p.join(name))
                    .find(|p| p.is_file())
                    .unwrap_or_else(|| panic!("{name} is required"));
                symlink(path, bin.join(name)).unwrap();
            }
            lab.session = Some(format!("test-bots-{}", &id[..10]));
            lab.run("hc", &["server", "start"]);
            #[cfg(windows)]
            {
                let parent: V =
                    serde_json::from_str(&lab.run("hc", &["server", "status", "--json"])).unwrap();
                let nested: V =
                    serde_json::from_str(&lab.run("hc", &["exec", "--", CLI, "doctor"])).unwrap();
                assert!(parent["pid"].is_number());
                assert_eq!(
                    nested["pid"], parent["pid"],
                    "nested hc must reach the test server"
                );
                assert_eq!(nested["root"], json!(lab.home));
                for &name in fixture::PROVIDERS {
                    assert_eq!(
                        nested["paths"][name],
                        json!(bin.join(format!("{name}.exe"))),
                        "unexpected provider: {name}"
                    );
                }
            }
            #[cfg(unix)]
            for name in ["codex", "claude", "agy"] {
                assert_eq!(
                    lab.run("hc", &["exec", "--", "which", name]).trim(),
                    bin.join(name).to_str().unwrap()
                );
            }
            lab.run("git", &["init", "-q", lab.repo.to_str().unwrap()]);
            lab.run(
                "git",
                &[
                    "-C",
                    lab.repo.to_str().unwrap(),
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "commit",
                    "--allow-empty",
                    "-m",
                    "initial",
                ],
            );
        }
        lab
    }
    pub fn fixture(&self) -> std::path::PathBuf {
        let file = self
            .root
            .join("bin/fixture")
            .with_extension(env::consts::EXE_EXTENSION);
        fs::copy(env::current_exe().unwrap(), &file).unwrap();
        file
    }
    pub fn db(&self) -> Connection {
        let db = Connection::open(self.home.join("bots.sqlite")).unwrap();
        db.busy_timeout(Duration::from_secs(5)).unwrap();
        db
    }
    pub fn check_db(&self) {
        let db = self.db();
        assert!(
            !db.prepare("PRAGMA foreign_key_check")
                .unwrap()
                .exists([])
                .unwrap()
        );
        assert_eq!(
            db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "ok"
        );
    }
    pub(super) fn command(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .current_dir(&self.root)
            .env("HOME", &self.root)
            // Windows hc restores the signed-in USERPROFILE for terminals.
            .env("CLAUDE_CONFIG_DIR", self.root.join(".claude"))
            .env("HERDR_BOTS_HOME", &self.home)
            .env("HERDR_APP_HOME", &self.root)
            .env("PATH", self.root.join("bin"))
            .env("LANG", "C.UTF-8")
            .env("TZ", "UTC")
            .env("SHELL", "/bin/bash")
            .env("XDG_RUNTIME_DIR", self.root.join("run"))
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("XDG_CONFIG_HOME", self.root.join("config"));
        #[cfg(windows)]
        windows_env(&mut cmd, &self.root, self.session.is_some());
        if let Some(session) = &self.session {
            cmd.env("HC_SESSION", session);
        }
        cmd
    }
    fn output(&self, program: &str, args: &[&str]) -> io::Result<(ExitStatus, Vec<u8>)> {
        Process(self.command(program).args(args).spawn()?).output(25)
    }
    #[track_caller]
    pub fn run(&self, program: &str, args: &[&str]) -> String {
        let (status, buf) = self.output(program, args).unwrap();
        let out = String::from_utf8(buf).unwrap();
        assert!(
            status.success(),
            "{program} {args:?} exited with {status}: {out}"
        );
        out
    }
    pub fn restart_runtime(&self) {
        let mut connection = self.runtime.get().unwrap().borrow_mut();
        connection.crash();
        *connection = rpc::Client::new(self);
    }
    pub fn begin(&self, op: &str, p: V) -> Pending<'_> {
        if env::args().any(|s| s == "--runtime") {
            let client = self
                .runtime
                .get_or_init(|| RefCell::new(rpc::Client::new(self)));
            let id = client.borrow_mut().send(op, p);
            return Pending::Rpc(client, id);
        }
        let mut cmd = if let Some(inbox) =
            env::var_os("HERDR_BOTS_TEST_DESKTOP").filter(|_| desktop::public(op))
        {
            let mut via = self.command(env::current_exe().unwrap().to_str().unwrap());
            #[cfg(windows)]
            via.env("TMP", env::temp_dir()).env("TEMP", env::temp_dir());
            via.arg("--app-wait").arg(inbox);
            via
        } else {
            self.command(CLI)
        };
        let use_stdin =
            self.stdin || p.to_string().len() > if cfg!(windows) { 14000 } else { 65536 };
        cmd.arg(op);
        if use_stdin {
            cmd.arg("-").stdin(Stdio::piped());
        } else {
            cmd.arg(p.to_string());
        }
        let mut pending = Process(cmd.spawn().unwrap_or_else(|e| panic!("{op}: {e}")));
        if use_stdin {
            pending
                .0
                .stdin
                .take()
                .unwrap()
                .write_all(p.to_string().as_bytes())
                .unwrap();
        }
        Pending::Cli(pending)
    }
    #[track_caller]
    // Native mod calls in the same scenario use the numeric/item keys and
    // string bot handles. Verify the public object before extracting its ID.
    pub fn create_bot(&self, p: V) -> V {
        let mut result = self.call("bots.create", p);
        assert!(result["bot"]["id"].is_string());
        assert_eq!(result["botId"], result["bot"]["id"]);
        assert_eq!(result["chat"], result["bot"]["homeSessionId"]);
        result["bot"] = result["botId"].clone();
        result
    }
    pub fn call(&self, op: &str, p: V) -> V {
        let (ok, data) = self.begin(op, p).finish(25);
        assert!(ok, "{op}: {data}");
        let failed = data["errors"].as_array().is_some_and(|a| !a.is_empty());
        if self.session.is_some() {
            assert!(!failed, "{op}: {data}");
        }
        data
    }
    #[track_caller]
    pub fn reject(&self, op: &str, p: V) -> String {
        let (ok, data) = self.begin(op, p).finish(15);
        assert!(!ok && data["error"].is_string(), "{op} should fail: {data}");
        text(&data["error"]).to_owned()
    }
    pub fn snapshot(&self) -> V {
        self.call("snapshot", json!({}))
    }
    pub fn chat(&self, id: &V) -> V {
        self.call("snapshot", json!({"chat":id}))
    }
    pub fn profile(&self, bot: &V) -> V {
        self.call("profile", json!({"bot":bot}))
    }
    pub fn send(&self, cid: &V, body: &str) {
        self.call("chat.send", json!({"chat":cid,"body":body}));
    }
    pub fn item(&self, id: &V) -> V {
        find(&self.snapshot()["items"], "id", id).clone()
    }
    pub fn questions(&self, id: &V) -> Vec<V> {
        rows(&self.snapshot()["questions"])
            .iter()
            .filter(|q| q["item"] == *id)
            .cloned()
            .collect()
    }
    pub fn clean(&self, op: &str, p: V) -> V {
        let preview = self.call(op, p.clone());
        assert!(preview.get("applied").is_none());
        let result = self.call(op, merge(p, json!({"confirm":preview["confirm"]})));
        assert_eq!(result["applied"], true);
        self.check_db();
        result
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        drop(self.runtime.take());
        if self.session.is_some() {
            let result = self.output("hc", &["server", "stop"]);
            if !result.is_ok_and(|(status, _)| status.success()) {
                eprintln!("hc server stop failed in {:?}", self.root);
                if !thread::panicking() {
                    panic!("failed to stop test hc");
                }
            }
        }
        // After hc exits, ConPTY may still hold a provider executable briefly.
        #[cfg(windows)]
        for _ in 0..20 {
            if fs::remove_dir_all(&self.root).is_ok() || !self.root.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(75));
        }
        if let Err(e) = fs::remove_dir_all(&self.root) {
            eprintln!("cleanup {:?}: {e}", self.root);
        }
    }
}

pub enum Pending<'a> {
    Cli(Process),
    Rpc(&'a RefCell<rpc::Client>, u64),
}
impl Pending<'_> {
    #[track_caller]
    pub fn finish(self, seconds: u64) -> (bool, V) {
        match self {
            Self::Cli(p) => p.finish(seconds),
            Self::Rpc(c, id) => c.borrow_mut().finish(id, seconds),
        }
    }
}
pub struct Process(pub Child);
impl Process {
    fn output(mut self, seconds: u64) -> io::Result<(ExitStatus, Vec<u8>)> {
        let mut output = self.0.stdout.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut buf = Vec::new();
            let result = output.read_to_end(&mut buf).map(|_| buf);
            let _ = tx.send(result);
        });
        let deadline = Instant::now() + Duration::from_secs(seconds);
        let status = loop {
            if let Some(status) = self.0.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("CLI timed out after {seconds}s"),
                ));
            }
            thread::sleep(Duration::from_millis(2));
        };
        let buf = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "CLI stdout remained open"))??;
        Ok((status, buf))
    }
    #[track_caller]
    pub fn finish(self, seconds: u64) -> (bool, V) {
        let (status, buf) = self.output(seconds).unwrap();
        let value = serde_json::from_slice(&buf)
            .unwrap_or_else(|e| panic!("{status}: {e} {:?}", String::from_utf8_lossy(&buf)));
        (status.success(), value)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub fn rows(v: &V) -> &[V] {
    v.as_array()
        .unwrap_or_else(|| panic!("expected array: {v}"))
}

pub fn text(v: &V) -> &str {
    v.as_str().unwrap_or_else(|| panic!("expected string: {v}"))
}

pub fn num(v: &V) -> i64 {
    v.as_i64()
        .unwrap_or_else(|| panic!("expected integer: {v}"))
}

pub fn path(v: &V) -> &Path {
    Path::new(text(v))
}

pub fn find<'a>(arr: &'a V, key: &str, id: &V) -> &'a V {
    rows(arr)
        .iter()
        .find(|r| r[key] == *id)
        .unwrap_or_else(|| panic!("{key}={id} missing in {arr}"))
}

pub fn merge(mut p: V, extra: V) -> V {
    p.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    p
}

pub fn hour(offset: u64) -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    format!("{:02}:{:02}", (secs / 3600 + offset) % 24, secs / 60 % 60)
}

#[track_caller]
pub fn until<T>(mut f: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for CLI state"
        );
        thread::sleep(Duration::from_millis(50));
    }
}
