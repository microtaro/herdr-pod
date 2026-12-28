//! Test-only transport. Each public command crosses the Windows GPUI view.
//! Private homes, CLI and executable paths are fixed by the test harness.
//! The window receives each result before we release it to the assertions.
use super::*;
use std::{
    io::{self, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use uuid::Uuid;

const ARG_LIMIT: usize = if cfg!(windows) { 12_000 } else { 50_000 };

pub fn public(op: &str) -> bool {
    matches!(
        op.split('.').next(),
        Some("bots" | "orchestration" | "automation")
    )
}
fn private(path: &Path) {
    let meta = path.symlink_metadata().unwrap();
    #[cfg(windows)]
    assert!(
        meta.is_dir()
            && !meta.is_symlink()
            && path.is_absolute()
            && path
                .canonicalize()
                .unwrap()
                .starts_with(env::temp_dir().canonicalize().unwrap())
    );
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    #[cfg(unix)]
    assert!(
        path.canonicalize().unwrap() == path
            && meta.is_dir()
            && meta.mode() & 0o077 == 0
            && meta.uid() == unsafe { libc::geteuid() }
    );
}
fn job(path: &Path, key: &str, ext: &str) -> PathBuf {
    assert!(key.len() == 32 && key.bytes().all(|c| c.is_ascii_hexdigit()));
    path.join(format!("{key}.{ext}"))
}
fn write(path: &Path, key: &str, ext: &str, value: &V) {
    let tmp = job(path, key, "part");
    fs::write(&tmp, value.to_string()).unwrap();
    fs::rename(tmp, job(path, key, ext)).unwrap();
}
fn wait(path: &Path, op: &str, raw: &str) {
    assert!(public(op));
    let key = Uuid::new_v4().simple().to_string();
    let params: V = if raw == "-" {
        serde_json::from_reader(io::stdin()).unwrap()
    } else {
        serde_json::from_str(raw).unwrap()
    };
    let queue = path.join("queue");
    fs::create_dir_all(&queue).unwrap();
    write(
        &queue,
        &key,
        "in",
        &json!({"key":key,"op":op,"params":params,"home":env::current_dir().unwrap(),"session":env::var("HC_SESSION").ok()}),
    );
    let result = job(path, &key, "done");
    let start = Instant::now();
    while !result.is_file() {
        assert!(
            start.elapsed().as_secs() < 23,
            "Windows did not return {op}"
        );
        thread::sleep(Duration::from_millis(5));
    }
    let data: V = serde_json::from_slice(&fs::read(result).unwrap()).unwrap();
    println!("{}", data["result"]);
    if !data["ok"].as_bool().unwrap() {
        std::process::exit(1);
    }
}
fn receive(path: &Path, last: &str) {
    if !last.is_empty() {
        let receipt: V = serde_json::from_str(last).unwrap();
        let key = text(&receipt["key"]);
        let path_out = job(path, key, "out");
        let actual: V = serde_json::from_slice(&fs::read(&path_out).unwrap()).unwrap();
        assert_eq!(actual["op"], receipt["op"]);
        assert_eq!(actual["ok"], receipt["ok"]);
        if let Some(value) = receipt.get("result") {
            assert_eq!(actual["result"], *value);
        }
        fs::rename(&path_out, job(path, key, "done")).unwrap();
    }
    let queue = path.join("queue");
    fs::create_dir_all(&queue).unwrap();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) && !path.join("stop").exists() {
        let mut jobs = vec![];
        for entry in fs::read_dir(&queue).unwrap().flatten() {
            let file = entry.path();
            if file.extension().is_none_or(|s| s != "in") {
                continue;
            }
            let key = file.file_stem().unwrap().to_str().unwrap();
            let claimed = job(path, key, "running");
            // On Windows two concurrent renames can both open the same source
            // before it moves. Keep the claim outside the queue for this run.
            // Deleting a lock while another reader opens it can return error 5.
            match fs::File::create_new(job(path, key, "claim")) {
                Ok(_) => fs::rename(&file, &claimed).unwrap(),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("claim {key}: {e}"),
            }
            let mut op: V = serde_json::from_slice(&fs::read(claimed).unwrap()).unwrap();
            if op["params"].to_string().len() > ARG_LIMIT {
                op.as_object_mut().unwrap().remove("params");
            }
            jobs.push(op);
            break;
        }
        if let Some(j) = jobs.pop() {
            println!("{j}");
            return;
        }
        thread::sleep(Duration::from_millis(8));
    }
    println!("{}", json!({"stop":path.join("stop").exists()}));
}
fn invoke(path: &Path, raw: &str) {
    let env: V = serde_json::from_str(raw).unwrap();
    let key = text(&env["key"]);
    let file = job(path, key, "running");
    let actual: V = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let op = text(&actual["op"]);
    assert!(public(op));
    assert_eq!(env["op"], op);
    if let Some(value) = env.get("params") {
        assert_eq!(*value, actual["params"]);
    }
    let cmd_home = Path::new(text(&actual["home"]));
    assert_eq!(
        cmd_home.parent().unwrap().canonicalize().unwrap(),
        env::temp_dir().canonicalize().unwrap()
    );
    assert!(
        cmd_home
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("herdr-cli-")
    );
    private(cmd_home);
    let mut cmd = Command::new(CLI);
    cmd.current_dir(cmd_home)
        .env_clear()
        .env("HOME", cmd_home)
        .env("HERDR_APP_HOME", cmd_home)
        .env("HERDR_BOTS_HOME", cmd_home.join("data"))
        .env("PATH", cmd_home.join("bin"))
        .env("LANG", "C.UTF-8")
        .env("TZ", "UTC")
        .env("SHELL", "/bin/bash")
        .env("XDG_RUNTIME_DIR", cmd_home.join("run"))
        .env("XDG_STATE_HOME", cmd_home.join("state"))
        .env("XDG_CONFIG_HOME", cmd_home.join("config"));
    #[cfg(windows)]
    windows_env(&mut cmd, cmd_home, actual["session"].is_string());
    if let Some(session) = actual["session"].as_str() {
        assert!(session.starts_with("test-bots-"));
        cmd.env("HC_SESSION", session);
    }
    let mut child = cmd
        .arg(op)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(actual["params"].to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let value: V = serde_json::from_slice(&output.stdout).unwrap();
    let mut result = json!({"key":key,"op":op,"ok":output.status.success(),"fields":actual["params"].as_object().map(|p|p.keys().collect::<Vec<_>>()),"result":value});
    write(path, key, "out", &result);
    fs::remove_file(file).unwrap();
    if result.to_string().len() > ARG_LIMIT {
        result.as_object_mut().unwrap().remove("result");
    }
    println!("{result}");
}
pub fn handle(args: &[String]) -> bool {
    if !args.first().is_some_and(|v| v.starts_with("--app-")) {
        return false;
    }
    let path = Path::new(&args[1]);
    private(path);
    match args[0].as_str() {
        "--app-wait" => wait(path, &args[2], &args[3]),
        "--app-next" => receive(path, &args[2]),
        "--app-go" => invoke(path, &args[2]),
        _ => panic!("invalid test option"),
    }
    true
}
