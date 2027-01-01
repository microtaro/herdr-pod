//! L08-02/07/08. Read only local agent histories. Caller supplies the enabled
//! host's home, applies retention using modified, and publishes complete reads.
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde_json::{Value as V, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::Arc,
    time::UNIX_EPOCH,
};

mod records;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone)]
pub(super) struct Source {
    pub path: PathBuf,
    pub agent: &'static str,
    pub modified: i64,
    pub size: u64,
    parts: Vec<PathBuf>,
    metadata: Arc<Metadata>,
}

#[derive(Debug)]
pub(super) struct Session {
    pub id: String,
    pub title: String,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub updated: i64,
    pub messages: Vec<Message>,
    pub resume: Option<String>,
}

#[derive(Debug)]
pub(super) struct Message {
    pub role: &'static str,
    pub text: String,
    pub timestamp: Option<i64>,
}

#[derive(Debug, Default)]
struct Metadata {
    titles: HashMap<String, String>,
    workspaces: HashMap<String, Option<String>>,
}

const MAX_RECORD: u64 = 10 * 1024 * 1024;
const MAX_HISTORY: u64 = 256 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;

fn real(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(meta) & 0x400 != 0 {
        return false;
    }
    !meta.is_symlink()
}

fn check_parents(path: &Path) -> Result<()> {
    for dir in path
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
    {
        let meta = dir.symlink_metadata()?;
        ensure!(meta.is_dir() && real(&meta), "履歴の親にリンクがあります");
    }
    Ok(())
}

fn stamp(meta: &fs::Metadata) -> Result<i64> {
    Ok(meta.modified()?.duration_since(UNIX_EPOCH)?.as_millis() as i64)
}

// The JSONL record budget must apply before allocation, including to a
// malformed, unterminated final line. Never publish the prefix of a failed read.
fn lines(path: &Path, limit: u64, mut consume: impl FnMut(&V) -> Result<()>) -> Result<(u64, i64)> {
    check_parents(path)?;
    let file = crate::platform::read_regular(path, true)?;
    let meta = file.metadata()?;
    let size = meta.len();
    ensure!(size <= limit, "履歴の容量制限を超えました");
    let mut reader = BufReader::new((&file).take(size));
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let count = (&mut reader)
            .take(MAX_RECORD + 1)
            .read_until(b'\n', &mut buf)?;
        if count == 0 {
            break;
        }
        ensure!(count as u64 <= MAX_RECORD, "履歴の1行が大きすぎます");
        if buf.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let row: V = serde_json::from_slice(&buf).context("履歴の行を読み取れません")?;
        consume(&row)?;
    }
    let after = file.metadata()?;
    ensure!(
        reader.get_ref().limit() == 0
            && size == after.len()
            && meta.modified()? == after.modified()?,
        "読み取り中に履歴が変わりました"
    );
    Ok((size, stamp(&meta)?))
}

fn metadata(agent: &str, dir: &Path) -> Metadata {
    let mut data = Metadata::default();
    let codex = agent == "codex";
    let path = dir.join(if codex {
        "session_index.jsonl"
    } else {
        "history.jsonl"
    });
    // Optional name/location hints. Never take a prompt from the shared history.
    let result = lines(&path, 32 * 1024 * 1024, |row| {
        if codex {
            if let (Some(id), Some(title)) = (row["id"].as_str(), row["thread_name"].as_str())
                && !title.trim().is_empty()
                && data.titles.len() < MAX_ENTRIES
            {
                data.titles.insert(id.to_owned(), records::title(title));
            }
        } else if let (Some(id), Some(cwd)) =
            (row["conversationId"].as_str(), row["workspace"].as_str())
            && !cwd.trim().is_empty()
            && cwd.len() <= 4096
            && data.workspaces.len() < MAX_ENTRIES
        {
            let entry = data
                .workspaces
                .entry(id.to_owned())
                .or_insert_with(|| Some(cwd.trim().to_owned()));
            if entry.as_deref() != Some(cwd.trim()) {
                *entry = None;
            }
        }
        Ok(())
    });
    if result.is_ok() {
        data
    } else {
        Metadata::default()
    }
}

#[derive(Default)]
struct Scan {
    files: Vec<Source>,
    degraded: Vec<V>,
    entries: usize,
}

impl Scan {
    fn issue(&mut self, root: &Path, reason: &str) {
        if self.degraded.len() < 64 {
            self.degraded
                .push(json!({"root":root.to_string_lossy(),"reason":reason}));
        }
    }

    fn entries(&mut self, dir: &Path) -> Result<Vec<PathBuf>> {
        let meta = match dir.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        ensure!(
            real(&meta) && meta.is_dir(),
            "履歴の保存先を確認してください"
        );
        check_parents(dir)?;
        let mut out = Vec::new();
        for entry in dir.read_dir()? {
            self.entries += 1;
            ensure!(
                self.entries <= MAX_ENTRIES,
                "履歴の探索件数の上限を超えました"
            );
            let path = entry?.path();
            if path.to_str().is_some() && real(&path.symlink_metadata()?) {
                out.push(path);
            }
        }
        Ok(out)
    }

    fn add(
        &mut self,
        agent: &'static str,
        parts: Vec<PathBuf>,
        metadata: &Arc<Metadata>,
    ) -> Result<()> {
        let mut size = 0u64;
        let mut modified = 0;
        for path in &parts {
            let meta = path.symlink_metadata()?;
            ensure!(real(&meta) && meta.is_file(), "通常ファイル以外の履歴です");
            modified = modified.max(stamp(&meta)?);
            size = size.saturating_add(meta.len());
        }
        self.files.push(Source {
            path: parts[0].clone(),
            agent,
            modified,
            size,
            parts,
            metadata: Arc::clone(metadata),
        });
        Ok(())
    }

    fn transcripts(
        &mut self,
        agent: &'static str,
        dir: &Path,
        depth: u8,
        metadata: &Arc<Metadata>,
    ) -> Result<()> {
        for path in self.entries(dir)? {
            let name = path.file_name().unwrap().to_string_lossy();
            let meta = path.symlink_metadata()?;
            if meta.is_dir() && depth != 0 {
                if let Err(e) = self.transcripts(agent, &path, depth - 1, metadata) {
                    self.issue(&path, &e.to_string());
                }
            } else if meta.is_file() {
                if dir.ends_with("archived_sessions") && !name.starts_with("rollout-") {
                    continue;
                }
                if name.ends_with(".jsonl") {
                    self.add(agent, vec![path], metadata)?;
                } else if agent == "codex"
                    && name.starts_with("rollout-")
                    && name.ends_with(".jsonl.zst")
                {
                    self.issue(dir, "圧縮した Codex 履歴には未対応です");
                }
            }
        }
        Ok(())
    }

    fn agy(&mut self, dir: &Path, metadata: &Arc<Metadata>) -> Result<()> {
        let logs = dir.join(".system_generated/logs");
        let files = self.entries(&logs)?;
        for name in ["transcript_full.jsonl", "transcript.jsonl"] {
            let path = logs.join(name);
            if files.contains(&path) {
                return self.add("agy", vec![path], metadata);
            }
        }
        for kind in ["transcript_full", "transcript"] {
            let mut parts = self.entries(&logs.join("chunks").join(kind))?;
            parts.retain(|p| p.extension().is_some_and(|e| e == "jsonl"));
            if !parts.is_empty() {
                parts.sort_by_cached_key(|p| {
                    let name = p.file_stem().unwrap().to_string_lossy();
                    let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
                    (
                        prefix.to_owned(),
                        name[prefix.len()..].parse::<u64>().ok(),
                        name.into_owned(),
                    )
                });
                return self.add("agy", parts, metadata);
            }
        }
        Ok(())
    }
}

pub(super) fn discover(home: &Path) -> Result<(Vec<Source>, Vec<V>)> {
    ensure!(
        home.is_absolute(),
        "履歴のホームは絶対パスで指定してください"
    );
    let mut scan = Scan::default();
    let codex = home.join(".codex");
    let names = Arc::new(metadata("codex", &codex));
    for (agent, root, depth, data) in [
        ("codex", codex.join("sessions"), 3, names.clone()),
        ("codex", codex.join("archived_sessions"), 0, names),
        ("claude", home.join(".claude/projects"), 1, Arc::default()),
    ] {
        if let Err(e) = scan.transcripts(agent, &root, depth, &data) {
            scan.issue(&root, &e.to_string());
        }
    }
    // A flat archive may still have a live copy. Discovery visits live first.
    let mut seen = HashSet::new();
    scan.files.retain(|s| {
        s.agent != "codex"
            || !s
                .path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("rollout-")
            || seen.insert(s.path.file_name().unwrap().to_owned())
    });
    for origin in ["antigravity-cli", "antigravity-ide", "antigravity"] {
        let dir = home.join(".gemini").join(origin);
        let root = dir.join("brain");
        match scan.entries(&root) {
            Err(e) => scan.issue(&root, &e.to_string()),
            Ok(dirs) => {
                let data = Arc::new(metadata("agy", &dir));
                for conv in dirs {
                    if conv.is_dir()
                        && let Err(e) = scan.agy(&conv, &data)
                    {
                        scan.issue(&root, &e.to_string());
                    }
                }
            }
        }
    }
    scan.files.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok((scan.files, scan.degraded))
}

pub(super) fn read(conn: &Connection, src: &Source) -> Result<Option<Session>> {
    ensure!(src.size <= MAX_HISTORY, "履歴の容量制限を超えました");
    let mut state = records::Parser::default();
    let mut total = 0;
    let mut modified = 0;
    for path in &src.parts {
        let (len, time) = lines(path, src.size - total, |row| state.push(conn, src, row))?;
        total += len;
        modified = modified.max(time);
    }
    ensure!(
        total == src.size && modified == src.modified,
        "探索後に履歴が変わりました"
    );
    Ok(state.finish(src))
}

impl Source {
    pub(super) fn hint(&self, id: &str) -> Option<&str> {
        if self.agent == "agy" {
            self.metadata.workspaces.get(id).and_then(Option::as_deref)
        } else {
            self.metadata.titles.get(id).map(String::as_str)
        }
    }
}

// A scan can find no transcripts during an unmount. Retire individual paths
// only when an actual directory listing proves the missing component.
#[derive(Default)]
pub(super) struct Retirement {
    listings: HashMap<PathBuf, Listing>,
    pub populated: HashSet<PathBuf>,
    roots: Vec<PathBuf>,
    previous: HashSet<PathBuf>,
    live: HashSet<std::ffi::OsString>,
}

enum Listing {
    Missing,
    Unreadable,
    Names(HashSet<std::ffi::OsString>),
}

impl Retirement {
    pub fn new(home: &Path, files: &[Source], previous: HashSet<PathBuf>) -> Self {
        let roots = [
            ".codex/sessions",
            ".codex/archived_sessions",
            ".claude/projects",
            ".gemini/antigravity-cli/brain",
            ".gemini/antigravity-ide/brain",
            ".gemini/antigravity/brain",
        ]
        .map(|name| home.join(name))
        .to_vec();
        let mut proof = Self {
            roots,
            previous,
            ..Self::default()
        };
        for f in files {
            if let Some(root) = proof.root(&f.path) {
                if root.ends_with("sessions")
                    && let Some(name) = f.path.file_name()
                {
                    proof.live.insert(name.to_owned());
                }
                proof.populated.insert(root);
            }
        }
        proof
    }

    fn root(&self, path: &Path) -> Option<PathBuf> {
        self.roots
            .iter()
            .find(|root| path.starts_with(root))
            .cloned()
    }

    fn listing(&mut self, path: &Path) -> &Listing {
        self.listings.entry(path.to_owned()).or_insert_with(|| {
            let meta = match path.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Listing::Missing,
                Ok(m) => m,
                Err(_) => return Listing::Unreadable,
            };
            if !real(&meta) || !meta.is_dir() || check_parents(path).is_err() {
                return Listing::Unreadable;
            }
            let Ok(entries) = path.read_dir() else {
                return Listing::Unreadable;
            };
            let mut names = HashSet::new();
            for entry in entries {
                let Ok(item) = entry else {
                    return Listing::Unreadable;
                };
                if names.len() >= MAX_ENTRIES {
                    return Listing::Unreadable;
                }
                names.insert(item.file_name());
            }
            Listing::Names(names)
        })
    }

    pub fn gone(&mut self, path: &Path, degraded: &mut Vec<V>) -> bool {
        let Some(root) = self.root(path) else {
            return false;
        };
        let archive = root.ends_with("archived_sessions");
        let boundary = if archive {
            root.parent().unwrap()
        } else {
            &root
        };
        let mut child = path;
        while let Some(dir) = child.parent().filter(|dir| dir.starts_with(boundary)) {
            match self.listing(dir) {
                Listing::Missing => child = dir,
                Listing::Unreadable => break,
                Listing::Names(names) => {
                    if names.contains(child.file_name().unwrap()) {
                        // A newly live transcript supersedes its still-present archive.
                        return archive
                            && child == path
                            && self.live.contains(child.file_name().unwrap());
                    }
                    if archive
                        && dir == boundary
                        && !names.contains(std::ffi::OsStr::new("sessions"))
                    {
                        break;
                    }
                    if (dir == root || dir == boundary)
                        && self.previous.contains(&root)
                        && !self.populated.contains(&root)
                    {
                        break;
                    }
                    return true;
                }
            }
        }
        if degraded.len() < 64
            && !degraded
                .iter()
                .any(|item| item["root"].as_str() == root.to_str())
        {
            degraded.push(
                json!({"root":root,"reason":"履歴の保存先が空になったか、一覧を取得できません。"}),
            );
        }
        false
    }
}
