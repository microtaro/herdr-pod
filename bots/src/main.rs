//! Native host for the Bots mod. One hc terminal owns a chat and its live provider.
use anyhow::{Context, Result, anyhow, bail, ensure};
use rusqlite::{Connection, Params, types::ValueRef};
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
// Bind a JSON string as plain SQL text, without JSON quotes.
fn bind(v: V) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    match v {
        V::Null => Sql::Null,
        V::Bool(b) => Sql::Integer(b as i64),
        V::Number(n) => n
            .as_i64()
            .map(Sql::Integer)
            .unwrap_or_else(|| Sql::Real(n.as_f64().unwrap())),
        V::String(s) => Sql::Text(s),
        other => Sql::Text(other.to_string()),
    }
}
macro_rules! params { ($($arg:expr),+ $(,)?)=>{rusqlite::params_from_iter([$(bind(json!($arg))),+])}; }
mod agents;
mod archive;
mod arguments;
mod catalog;
mod chats;
mod cleanup;
mod connectors;
mod context;
mod coordinator;
mod dock;
mod features;
mod files;
mod github;
mod group;
mod homes;
mod items;
mod jobs;
mod lan;
mod layout;
mod lifecycle;
mod limit;
mod local;
mod look;
mod mail;
mod mcp;
mod memory;
mod memorylog;
mod mentions;
mod models;
mod package;
mod peer;
mod platform;
mod projects;
mod provider;
mod queries;
mod response;
mod rooms;
mod rpc;
mod runs;
mod runtime;
mod schedule;
mod servers;
mod setup;
mod sharing;
mod sidebar;
mod silence;
mod store;
mod task_text;
#[cfg(test)]
mod tests;
mod tidy;
mod turns;
#[cfg_attr(windows, path = "wakeup_windows.rs")]
mod wakeup;
mod work;
mod workers;
mod workspace;
use platform::Resolved;
use store::*;

const BASE: &str = env!("CARGO_MANIFEST_DIR");
fn assets(templates: bool) -> PathBuf {
    // A staged runtime keeps its images and templates next to the executable.
    // Cargo builds use the checkout, including the offline test suite.
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
        && dir.join("mod.json").is_file()
    {
        return if templates {
            dir.join("templates")
        } else {
            dir.to_owned()
        };
    }
    Path::new(BASE).join(if templates {
        "bots/templates"
    } else {
        "mods/bots"
    })
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn uid() -> String {
    Uuid::new_v4().simple().to_string()
}
trait Field {
    fn s(&self, key: &str) -> &str;
    fn n(&self, key: &str) -> i64;
    fn yes(&self, key: &str) -> bool;
    fn field(&self, key: &str, max: usize) -> Result<&str>;
}
impl Field for V {
    fn s(&self, k: &str) -> &str {
        self[k].as_str().unwrap_or("")
    }
    fn n(&self, k: &str) -> i64 {
        self[k].as_i64().unwrap_or(0)
    }
    fn yes(&self, k: &str) -> bool {
        self[k] == true || self[k] == 1
    }
    fn field(&self, k: &str, max: usize) -> Result<&str> {
        text(self.s(k), max)
    }
}
fn text(s: &str, max: usize) -> Result<&str> {
    ensure!(
        !s.trim().is_empty() && s.len() <= max && !s.contains('\0'),
        "入力を確認してください（1～{max} バイト）。"
    );
    Ok(s)
}
fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn atomic(path: &Path, s: &str) -> Result<()> {
    let tmp = path.with_file_name(format!(".{}", uid()));
    fs::write(&tmp, s)?;
    fs::rename(tmp, path)?;
    Ok(())
}
// In WSL a previous live chat can outlast an atomic cargo rebuild.
fn executable() -> Result<PathBuf> {
    let path = env::current_exe()?;
    if path.is_file() {
        return Ok(path);
    }
    let path = PathBuf::from(
        path.to_str()
            .and_then(|s| s.strip_suffix(" (deleted)"))
            .context("実行ファイルの場所を確認してください")?,
    );
    ensure!(
        path.is_file(),
        "実行ファイルが変更されました。端末を再起動してください"
    );
    Ok(path)
}
fn run() -> Result<V> {
    // On Windows files inherit the user's profile ACL.
    #[cfg(unix)]
    unsafe {
        libc::umask(0o077);
    }
    let args = env::args().collect::<Vec<_>>();
    let op = args.get(1).context("操作名が必要です")?.as_str();
    #[cfg(windows)]
    if op == "read-agent" {
        return platform::read_agent(&args[2..]);
    }
    if matches!(op, "--version" | "-V") {
        println!("Herdr Pod {}", env!("CARGO_PKG_VERSION"));
        return Ok(V::Null);
    }
    #[cfg(target_os = "linux")]
    if op == "windows-connect" {
        return servers::connect_windows(&args);
    }
    if op == "config" {
        layout::config()?;
        return Ok(V::Null);
    }
    if op == "layout" {
        return layout::with_bots(serde_json::from_reader(io::stdin())?);
    }
    if op == "act" {
        let path = Path::new(args.get(2).context("受付先がありません")?);
        let body = args.get(3).context("JSON が必要です")?;
        if body == "-" {
            use std::io::Read;
            let mut json = String::new();
            io::stdin().take(32003).read_to_string(&mut json)?;
            return turns::submit(path, json.trim_end());
        }
        return turns::submit(path, body);
    }
    let root = if matches!(op, "serve" | "timer" | "coordinate") {
        PathBuf::from(args.get(2).context("保存先がありません")?)
    } else {
        match env::var_os("HERDR_BOTS_HOME") {
            Some(path) => PathBuf::from(path),
            None => platform::home()?.join(".herdr-bots"),
        }
    };
    let db = Store::open(&root)?;
    if op == "machine-id" {
        return Ok(json!({"environment":servers::identity(&db)?}));
    }
    if op == "machine-link" {
        return rpc::machines::link(&db);
    }
    if op == "machine-request" {
        return rpc::machines::receive(&db);
    }
    if op == "runtime" {
        return rpc::start(&db);
    }
    if op == "runtime-listen" {
        rpc::listen(db)?;
        return Ok(V::Null);
    }
    if op == "serve" {
        turns::serve(
            &db,
            args.get(3).context("chat")?,
            args.get(4).context("token")?,
        )?;
        return Ok(V::Null);
    }
    if op == "coordinate" {
        coordinator::serve(&db, args.get(3).context("token")?)?;
        return Ok(V::Null);
    }
    if op == "timer" {
        schedule::timer(&db, args.get(3).context("token")?)?;
        return Ok(V::Null);
    }
    if op == "request.path" {
        let id = uid();
        return Ok(json!({"id":id,"path":db.root.join(format!("request-{id}.json"))}));
    }
    let p: V = match args.get(2).map(String::as_str) {
        Some("--request") => {
            let id = args.get(3).context("引数がありません")?;
            ensure!(
                id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
                "受付番号が不正です"
            );
            let path = db.root.join(format!("request-{id}.json"));
            let file = platform::read_regular(&path, true)?;
            let result = serde_json::from_reader(std::io::Read::take(file, 8 * 1024 * 1024 + 1));
            fs::remove_file(path)?;
            result?
        }
        None => json!({}),
        Some("-") => serde_json::from_reader(io::stdin())?,
        Some(s) => serde_json::from_str(s)?,
    };
    if args.get(3).is_some_and(|v| v == "--stream") {
        let p = owner_params(&db, op, p)?;
        ensure!(
            matches!(
                op,
                "orchestration.workerApprovalsSubscribe" | "orchestration.workerDockSubscribe"
            ),
            "購読する操作を指定してください"
        );
        return queries::stream(&db, op, p);
    }
    let claim = env::var(arguments::SESSION_ENV).ok();
    call_local(&db, op, p, claim.as_deref())
}

fn call_local(db: &Store, op: &str, p: V, claim: Option<&str>) -> Result<V> {
    if arguments::session_method(op).is_some() && claim.is_some() {
        ensure!(
            p.is_object() || p.is_null(),
            "引数には JSON オブジェクトを指定してください"
        );
        let p = arguments::local(db, op, p, claim)?;
        let result = db.call(op, &p)?;
        return response::present(db, op, &p, result);
    }
    call_owner(db, op, p)
}

// Both transports must apply the same argument checks, mutations and reply shaping.
fn owner_params(db: &Store, op: &str, p: V) -> Result<V> {
    ensure!(
        p.is_object() || p.is_null(),
        "引数には JSON オブジェクトを指定してください"
    );
    arguments::owner(db, op, p)
}

fn call_owner(db: &Store, op: &str, p: V) -> Result<V> {
    if let Some(result) = peer::remote_operation(db, op, &p) {
        return result;
    }
    let p = owner_params(db, op, p)?;
    let result = db.call(op, &p)?;
    response::present(db, op, &p, result)
}
fn main() {
    match run() {
        Ok(v) => {
            if !v.is_null() {
                println!("{v}")
            }
        }
        Err(e) => {
            println!("{}", json!({"error":format!("{e:#}")}));
            std::process::exit(1)
        }
    }
}
