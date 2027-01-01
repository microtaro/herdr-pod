//! Windows Antigravity reads real directories. Existing links or unrelated
//! directories belong to the user. Only copies matching our ledger are retired.
use super::*;
use rusqlite::OptionalExtension;
use std::{io::Read, sync::mpsc};

fn eligible_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with([' ', '.'])
        && !name.contains(['/', '\\', ':', '\0'])
        && !name.contains(char::is_control)
}

// Before the ledger accepts a pending entry only this writer knows what it
// created. Never recursively delete a partial copy or follow a replaced path.
type Identity = (u64, u64);
struct Stage {
    directories: Vec<(PathBuf, Identity)>,
    written: Vec<(PathBuf, Identity, usize, [u8; 32])>,
    recorded: bool,
}
impl Stage {
    fn new(folder: &Path) -> Result<Self> {
        ensure!(dir(folder), "同期先を確認してください");
        Ok(Self {
            directories: vec![(folder.to_owned(), platform::directory_identity(folder)?)],
            written: Vec::new(),
            recorded: false,
        })
    }
    fn matches(&self) -> bool {
        self.directories
            .iter()
            .all(|(path, id)| dir(path) && platform::directory_identity(path).ok() == Some(*id))
    }
    fn mkdir(&mut self, path: &Path) -> Result<()> {
        fs::create_dir(path)?;
        self.directories
            .push((path.to_owned(), platform::directory_identity(path)?));
        Ok(())
    }
    fn write(
        &mut self,
        path: &Path,
        data: &[u8],
        mut write: impl FnMut(&mut fs::File, &[u8]) -> io::Result<usize>,
    ) -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        let id = platform::file_identity(path)?;
        let mut len = 0;
        let result = (|| -> Result<()> {
            while len < data.len() {
                let count = write(&mut file, &data[len..])?;
                ensure!(
                    count > 0 && count <= data.len() - len,
                    "書き出しに失敗しました"
                );
                len += count;
            }
            Ok(())
        })();
        self.written.push((
            path.to_owned(),
            id,
            len,
            Sha256::digest(&data[..len]).into(),
        ));
        result
    }
    fn cleanup(&self) -> Result<()> {
        ensure!(self.matches(), "一時フォルダーが変わりました");
        for (path, id, len, digest) in &self.written {
            ensure!(
                platform::file_identity(path)? == *id,
                "一時ファイルが変わりました"
            );
            let mut contents = Vec::new();
            platform::read_regular(path, true)?
                .take((*len + 1) as u64)
                .read_to_end(&mut contents)?;
            ensure!(
                contents.len() == *len && Sha256::digest(&contents)[..] == digest[..],
                "一時ファイルが変わりました"
            );
        }
        ensure!(self.matches(), "一時フォルダーが変わりました");
        for (path, id, _, _) in &self.written {
            ensure!(
                platform::file_identity(path)? == *id,
                "一時ファイルが変わりました"
            );
            fs::remove_file(path)?;
        }
        for (path, id) in self.directories.iter().skip(1).rev() {
            ensure!(
                dir(path) && platform::directory_identity(path)? == *id,
                "一時フォルダーが変わりました"
            );
            fs::remove_dir(path)?;
        }
        Ok(())
    }
    fn prepare(source: &Path, stage: &Path, expected: &str) -> Result<Self> {
        let mut tree = Tree {
            stage: Some(Self::new(
                stage.parent().context("同期先を確認してください")?,
            )?),
            ..Default::default()
        };
        tree.visit(source, Some(stage), 0, false)?;
        let copy = format!("{:x}", tree.digest.finalize());
        let guard = tree.stage.unwrap();
        ensure!(
            copy == expected
                && guard.matches()
                && pristine(stage, expected)?
                && pristine(source, expected)?,
            "コピー元や退避先が変わりました"
        );
        Ok(guard)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if !self.recorded && self.cleanup().is_err() {
            eprintln!("変更された一時コピーを残しました。");
        }
    }
}

#[derive(Default)]
struct Tree {
    stage: Option<Stage>,
    digest: Sha256,
    entries: usize,
    files: usize,
    bytes: u64,
}
impl Tree {
    fn visit(
        &mut self,
        source: &Path,
        target: Option<&Path>,
        depth: usize,
        metadata_only: bool,
    ) -> Result<()> {
        ensure!(depth <= 16 && dir(source), "コピー元が変わりました");
        if let Some(dst) = target {
            self.stage
                .as_mut()
                .context("一時コピーを確認してください")?
                .mkdir(dst)?;
        }
        let mut entries = Vec::new();
        for e in fs::read_dir(source)? {
            self.entries += 1;
            ensure!(self.entries <= 2048, "スキルの項目が多すぎます");
            entries.push(e?.path());
        }
        entries.sort();
        for path in entries {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("ファイル名を確認してください")?;
            ensure!(
                !name.contains(['/', '\\', ':']) && !name.ends_with([' ', '.']),
                "ファイル名を確認してください"
            );
            let dst = target.map(|v| v.join(name));
            let m = path.symlink_metadata()?;
            ensure!(
                !m.is_symlink() && path.resolved()? == path,
                "リンクはコピーできません"
            );
            self.digest.update([depth as u8, m.is_dir() as u8]);
            self.digest.update((name.len() as u64).to_le_bytes());
            self.digest.update(name);
            if m.is_dir() {
                self.visit(&path, dst.as_deref(), depth + 1, metadata_only)?;
            } else {
                self.files += 1;
                ensure!(
                    m.is_file()
                        && (metadata_only
                            || (m.len() <= 4 * 1024 * 1024
                                && self.files <= 512
                                && self.bytes + m.len() <= 32 * 1024 * 1024)),
                    "コピー容量を確認してください"
                );
                self.bytes = self.bytes.saturating_add(m.len());
                self.digest.update(m.len().to_le_bytes());
                if metadata_only {
                    self.digest.update(
                        m.modified()?
                            .duration_since(UNIX_EPOCH)?
                            .as_nanos()
                            .to_le_bytes(),
                    );
                    continue;
                }
                let mut data = Vec::new();
                platform::read_regular(&path, true)?
                    .take(m.len() + 1)
                    .read_to_end(&mut data)?;
                ensure!(
                    data.len() as u64 == m.len() && path.resolved()? == path,
                    "コピー中に変更がありました"
                );
                self.digest.update(&data);
                if let Some(dst) = dst {
                    ensure!(dir(dst.parent().unwrap()), "コピー先を確認してください");
                    self.stage
                        .as_mut()
                        .context("一時コピーを確認してください")?
                        .write(&dst, &data, |file, bytes| file.write(bytes))?;
                }
            }
        }
        Ok(())
    }
    fn scan(path: &Path, metadata_only: bool) -> Result<String> {
        let mut tree = Tree::default();
        tree.visit(path, None, 0, metadata_only)?;
        Ok(format!("{:x}", tree.digest.finalize()))
    }
}

fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}
fn pristine(path: &Path, digest: &str) -> Result<bool> {
    Ok(present(path)? && dir(path) && Tree::scan(path, false)? == digest)
}
fn retire(path: &Path, digest: &str) -> Result<()> {
    ensure!(
        pristine(path, digest)?,
        "退避した内容が変わりました。上書きできません"
    );
    fs::remove_dir_all(path)?;
    Ok(())
}
fn ledger_key(bot: &V) -> String {
    format!(
        "skills/copies/{}",
        hash(&json!([bot["home"], bot["id"]]).to_string())
    )
}
fn load(conn: &Connection, bot: &V) -> Result<V> {
    let record = conn
        .query_row(
            "SELECT value FROM settings WHERE name=?",
            [ledger_key(bot)],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let Some(raw) = record else {
        return Ok(json!({"entries":{}}));
    };
    let data: V = serde_json::from_str(&raw)?;
    let digest = |s: &str| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit());
    ensure!(
        data["preserved"].is_null() || data["preserved"].is_object(),
        "退避記録を確認してください"
    );
    let valid = data["entries"].as_object().is_some_and(|m| {
        m.iter()
            .all(|(name, d)| eligible_name(name) && d.as_str().is_some_and(digest))
    });
    ensure!(valid, "スキルの管理記録を確認してください");
    ensure!(
        data["deferred"].is_null() || data["deferred"].is_object(),
        "保留記録を確認してください"
    );
    let pending = data.get("pending").filter(|v| !v.is_null());
    let mut seen = std::collections::BTreeSet::new();
    for (key, row) in data["deferred"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, v)| (name.as_str(), v))
        .chain(pending.map(|row| (row.s("name"), row)))
    {
        ensure!(
            key == row.s("name") && seen.insert(key),
            "保留中のスキルが重複しています"
        );
        ensure!(
            eligible_name(row.s("name"))
                && row.s("id").len() == 32
                && row.s("id").bytes().all(|c| c.is_ascii_hexdigit())
                && (row["next"].is_null() || row["next"].as_str().is_some_and(digest))
                && (!row["next"].is_null() || data["entries"][row.s("name")].is_string()),
            "スキルの復元記録を確認してください"
        );
    }
    Ok(data)
}
fn save(conn: &Connection, bot: &V, data: &V) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
        params![ledger_key(bot), data],
    )?;
    Ok(())
}

fn recover_one(folder: &Path, data: &mut V) -> Result<()> {
    if data["pending"].is_null() {
        return Ok(());
    }
    ensure!(dir(folder), "同期先を確認してください");
    let pending = data["pending"].clone();
    let id = pending.s("id");
    let name = pending.s("name").to_owned();
    let destination = folder.join(&name);
    let backup = folder.join(format!(".pod-old-{id}"));
    let stage = folder.join(format!(".pod-stage-{id}"));
    let previous = data["entries"][&name].as_str().unwrap_or("").to_owned();
    let parent = platform::directory_identity(folder)?;
    let unchanged = || dir(folder) && platform::directory_identity(folder).ok() == Some(parent);
    let next = pending.s("next").to_owned();
    let published = if next.is_empty() {
        !present(&destination)?
    } else {
        pristine(&destination, &next)?
    };
    if present(&backup)? {
        ensure!(
            !previous.is_empty() && dir(&backup) && unchanged(),
            "退避分の場所を確認してください"
        );
        if !present(&destination)? && !next.is_empty() {
            // The user may have edited the only surviving copy after the interruption.
            ensure!(
                unchanged() && !present(&destination)?,
                "復元先が変わりました"
            );
            fs::rename(&backup, &destination)?;
        } else if pristine(&backup, &previous)? {
            ensure!(unchanged(), "退避先が変わりました");
            retire(&backup, &previous)?;
        } else if !present(&destination)? {
            ensure!(unchanged(), "復元先が変わりました");
            fs::rename(&backup, &destination)?;
        } else {
            // Keep the actual modified backup, even when the new copy is intact.
            data["preserved"][id] = json!({"name":name,"digest":previous});
        }
    }
    if present(&stage)? {
        ensure!(
            !next.is_empty() && unchanged(),
            "退避先の状態を確認してください"
        );
        ensure!(
            pending["stageIdentity"] == json!(platform::directory_identity(&stage)?),
            "一時フォルダーが変わりました"
        );
        retire(&stage, &next)?;
    }
    if published {
        if next.is_empty() {
            data["entries"].as_object_mut().unwrap().remove(&name);
        } else {
            data["entries"][&name] = json!(next);
        }
    }
    Ok(())
}

fn recover(conn: &Connection, bot: &V, folder: &Path, data: &mut V) -> Result<()> {
    if data["pending"].is_null() {
        return Ok(());
    }
    let pending = data["pending"].clone();
    let name = pending.s("name");
    if recover_one(folder, data).is_err() {
        ensure!(dir(folder), "同期先が変わりました");
        data["deferred"][name] = pending.clone();
        eprintln!("読み取れなかったスキルの復元を保留しました");
    }
    data.as_object_mut().unwrap().remove("pending");
    save(conn, bot, data)
}

fn sources(home: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let folder = home.join("skills");
    ensure!(dir(&folder), "スキルの保存先が見つかりません");
    let mut out = BTreeMap::new();
    for e in fs::read_dir(folder)? {
        let e = e?;
        let Some(name) = e.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if eligible_name(&name) && e.file_type().is_ok_and(|kind| kind.is_dir()) && dir(&e.path()) {
            out.insert(name, e.path());
        }
    }
    Ok(out)
}

pub(super) fn original(conn: &Connection, bot: &V, copy: &V, own: &[V]) -> Option<V> {
    let location = Path::new(copy.s("folder"));
    let home = Path::new(bot.s("home"));
    if location.parent()? != home.join(".agents/skills") {
        return None;
    }
    let name = location.file_name()?.to_str()?;
    let original = home.join("skills").join(name);
    let source = own.iter().find(|s| Path::new(s.s("folder")) == original)?;
    let ledger = load(conn, bot).ok()?;
    let digest = ledger["entries"][name].as_str()?;
    if pristine(location, digest).ok()? && pristine(&original, digest).ok()? {
        Some(source.clone())
    } else {
        None
    }
}

fn sync(conn: &Connection, bot: &V) -> Result<()> {
    homes::check(bot)?;
    let home = Path::new(bot.s("home"));
    let dest = home.join(".agents/skills");
    ensure!(
        dir(&dest) && dir(&home.join(".agents")),
        "スキルの同期先を確認してください"
    );
    let mut ledger = load(conn, bot)?;
    if let Some(expected) = ledger.get("target") {
        ensure!(*expected == folder_key(home)?, "同期先が変更されました");
    }
    let retry = ledger["deferred"]
        .as_object()
        .map(|m| m.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    recover(conn, bot, &dest, &mut ledger)?;
    for name in retry {
        ledger["pending"] = ledger["deferred"]
            .as_object_mut()
            .unwrap()
            .remove(&name)
            .unwrap();
        recover(conn, bot, &dest, &mut ledger)?;
    }
    let src = sources(home)?;
    let names = ledger["entries"]
        .as_object()
        .unwrap()
        .keys()
        .chain(src.keys())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    for name in names {
        if ledger["deferred"].get(&name).is_some() {
            continue;
        }
        let destination = dest.join(&name);
        let old = ledger["entries"][&name].as_str().map(str::to_owned);
        // Inspect and stage one skill before changing the ledger. A malformed
        // entry must not prevent validation of a different, independent copy.
        let mut edited = false;
        let prepared = (|| -> Result<Option<_>> {
            let exists = present(&destination)?;
            if exists {
                let Some(digest) = old.as_ref() else {
                    return Ok(None);
                };
                if !pristine(&destination, digest)? {
                    // An edited copy becomes user-owned, including after source deletion.
                    edited = true;
                    return Ok(None);
                }
            }
            let next = if let Some(path) = src.get(&name) {
                if !present(&path.join("SKILL.md"))? && dir(path) && dir(&home.join("skills")) {
                    // A withdrawn declaration is different from an invalid or unreadable one.
                    None
                } else if declared_skill(path).is_some() {
                    Some(Tree::scan(path, false)?)
                } else {
                    return Ok(None);
                }
            } else {
                // Missing from discovery can also mean a link, invalid declaration,
                // changed directory or access failure. Only definite absence retires.
                if !dir(&home.join("skills")) || present(&home.join("skills").join(&name))? {
                    return Ok(None);
                }
                None
            };
            if next.is_none() && old.is_none() || next == old && exists {
                return Ok(None);
            }
            let id = uid();
            let backup = dest.join(format!(".pod-old-{id}"));
            let stage = dest.join(format!(".pod-stage-{id}"));
            ensure!(
                dir(&dest) && !present(&backup)? && !present(&stage)?,
                "同期先を確認してください"
            );
            let staged = next
                .as_ref()
                .map(|digest| Stage::prepare(&src[&name], &stage, digest))
                .transpose()?;
            Ok(Some((id, backup, stage, next, exists, staged)))
        })();
        let (id, backup, stage, next, exists, mut staged) = match prepared {
            Ok(Some(value)) => value,
            Ok(None) => {
                if edited {
                    ledger["entries"].as_object_mut().unwrap().remove(&name);
                    save(conn, bot, &ledger)?;
                }
                continue;
            }
            Err(_) => {
                ensure!(
                    dir(&dest) && dir(&home.join(".agents")) && dir(&home.join("skills")),
                    "同期先が変わりました"
                );
                eprintln!("読み取れないか容量を超えたスキルの同期を保留しました。");
                continue;
            }
        };
        ledger["pending"] = json!({"name":name,"id":id,"next":next});
        if let Some(guard) = &staged {
            ledger["pending"]["stageIdentity"] = json!(guard.directories[1].1);
        }
        save(conn, bot, &ledger)?;
        if let Some(guard) = &mut staged {
            guard.recorded = true;
        }
        let result = (|| -> Result<()> {
            ensure!(dir(&dest), "同期先が変わりました");
            if next.is_none() {
                let source = home.join("skills").join(&name);
                ensure!(
                    dir(&home.join("skills"))
                        && (!present(&source)?
                            || dir(&source) && !present(&source.join("SKILL.md"))?),
                    "削除前に原本が変わりました"
                );
            }
            if exists {
                ensure!(
                    pristine(&destination, old.as_ref().unwrap())?,
                    "コピー先に変更があります"
                );
                fs::rename(&destination, &backup)?;
            }
            if let Some(expected) = &next {
                ensure!(
                    !present(&destination)?
                        && dir(&dest)
                        && staged.as_ref().is_some_and(Stage::matches)
                        && pristine(&stage, expected)?,
                    "コピー先に変更があります"
                );
                fs::rename(&stage, &destination)?;
            }
            Ok(())
        })();
        recover(conn, bot, &dest, &mut ledger)?;
        if result.is_err() {
            ensure!(
                dir(&dest) && dir(&home.join(".agents")),
                "同期先が変わりました"
            );
            eprintln!("変更されたスキルの同期を保留しました。");
        }
    }
    Ok(())
}

fn fingerprint(home: &Path) -> Result<String> {
    let mut digests = BTreeMap::new();
    for (name, dir) in sources(home)? {
        digests.insert(name, Tree::scan(&dir, true).ok());
    }
    Ok(hash(&json!(digests).to_string()))
}

pub(crate) struct Watch {
    stop: mpsc::Sender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn binding(path: &Path) -> Result<V> {
    Ok(json!({"link":platform::skill_link_identity(path)?,
        "parent":platform::directory_identity(path.parent().context("保存先を確認してください")?)?,
        "target":platform::link_target(path)?}))
}

#[cfg(windows)]
pub(super) fn has_ledger(conn:&Connection,bot:&V)->Result<bool>{
    Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM settings WHERE name=?)",
        [ledger_key(bot)], |row|row.get(0))?)
}

pub(crate) fn remember_link(conn: &Connection, home: &Path, id: &str) -> Result<()> {
    let path = home.join(".agents/skills");
    let record = binding(&path)?;
    conn.execute(
        "INSERT OR REPLACE INTO settings VALUES(?,?)",
        params![format!("skills/entry/{id}"), record],
    )?;
    Ok(())
}

fn folder_key(home: &Path) -> Result<V> {
    let parent = home.join(".agents");
    let folder = parent.join("skills");
    ensure!(dir(&parent) && dir(&folder), "同期先を確認してください");
    Ok(json!([
        platform::directory_identity(&parent)?,
        platform::directory_identity(&folder)?
    ]))
}

// Even an initially empty directory must be distinguishable from one the
// owner later puts in its place, including after switching away from agy.
pub(crate) fn remember_folder(conn: &Connection, home: &Path, id: &str) -> Result<()> {
    let bot = json!({"home":home,"id":id});
    conn.execute(
        "INSERT INTO settings(name,value) VALUES(?,?)",
        params![
            ledger_key(&bot),
            json!({"target":folder_key(home)?,"entries":{}})
        ],
    )?;
    Ok(())
}

fn owns_folder(conn: &Connection, bot: &V) -> Result<bool> {
    let ledger = load(conn, bot)?;
    Ok(!ledger["target"].is_null() && ledger["target"] == folder_key(Path::new(bot.s("home")))?)
}

fn prepare_target(conn: &Connection, bot: &V) -> Result<()> {
    homes::check(bot)?;
    let home = Path::new(bot.s("home"));
    let parent = home.join(".agents");
    let path = parent.join("skills");
    ensure!(
        dir(&parent) && dir(&home.join("skills")),
        "同期先を確認してください"
    );
    if dir(&path) {
        ensure!(
            owns_folder(conn, bot)?,
            "管理されていないフォルダーは変更できません"
        );
        return Ok(());
    }
    let key = format!("skills/entry/{}", bot.s("id"));
    let raw: String = conn.query_row("SELECT value FROM settings WHERE name=?", [&key], |r| {
        r.get(0)
    })?;
    let recorded: V = serde_json::from_str(&raw)?;
    let backup = parent.join(format!(".pod-link-{}", hash(bot.s("id"))));
    if !present(&path)? && present(&backup)? && binding(&backup)? == recorded {
        fs::rename(&backup, &path)?;
    }
    ensure!(
        binding(&path)? == recorded
            && path.resolved()? == home.join("skills")
            && !present(&backup)?,
        "管理されていないリンクは変更できません"
    );
    fs::rename(&path, &backup)?;
    if binding(&backup).ok().as_ref() != Some(&recorded) || fs::create_dir(&path).is_err() {
        if !present(&path)? {
            fs::rename(&backup, &path)?;
        }
        bail!("同期先が変更されました");
    }
    remember_folder(conn, home, bot.s("id"))?;
    if binding(&backup)? == recorded {
        platform::unlink_dir(&backup)?;
    }
    conn.execute("DELETE FROM settings WHERE name=?", [key])?;
    Ok(())
}

struct Owner {
    root: PathBuf,
    identity: (u64, u64),
    bot: V,
    chat: V,
}
// An incomplete copy waits for another edit or the final flush. Failure
// to acquire a slot is different: the request has not been attempted yet.
#[derive(Default)]
struct Schedule {
    previous: Option<String>,
    busy: bool,
}
impl Schedule {
    fn poll(
        &mut self,
        current: Option<String>,
        force: bool,
        attempt: impl FnOnce() -> Result<bool>,
    ) -> Result<()> {
        if force || self.busy || self.previous != current {
            self.previous = current;
            self.busy = false;
            self.busy = !attempt()?;
        }
        Ok(())
    }
}

impl Owner {
    fn active(&self, conn: &Connection) -> Result<bool> {
        self.allowed(conn, true)
    }
    fn allowed(&self, conn: &Connection, watching: bool) -> Result<bool> {
        Ok(platform::file_identity(&self.root.join("bots.sqlite"))?==self.identity &&
            conn.query_row("SELECT EXISTS(SELECT 1 FROM bots b JOIN chats c ON b.id=c.bot WHERE b.id=? AND b.home=?
            AND c.id=? AND c.token=? AND c.closed=0 AND b.archived=0 AND b.paused=0
            AND (NOT ?5 OR b.agent='agy' OR c.agent='agy') AND b.permission<>'read'
            AND NOT EXISTS(SELECT 1 FROM settings WHERE name='mods/off/bots'))",
                params![self.bot["id"],self.bot["home"],self.chat["id"],self.chat["token"],watching],|row|row.get(0))?)
    }
    fn synchronize(&self, conn: &Connection, watching: bool) -> Result<bool> {
        ensure!(self.allowed(conn, watching)?, "同期を停止しました");
        if !watching {
            let recorded: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE name=?)",
                [ledger_key(&self.bot)],
                |row| row.get(0),
            )?;
            if !recorded {
                return Ok(true);
            }
        }
        // Across processes one writer per Bot, up to four different Bots.
        let lock = |slot: &str| -> Result<Option<fs::File>> {
            let base = self.root.join("updates");
            ensure!(dir(&base), "保存先が変わりました");
            let handle = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(base.join(format!("skills-{slot}.lock")))?;
            match handle.try_lock() {
                Ok(()) => Ok(Some(handle)),
                Err(fs::TryLockError::WouldBlock) => Ok(None),
                Err(e) => Err(e.into()),
            }
        };
        let Some(_bot) = lock(&hash(self.bot.s("id")))? else {
            return Ok(false);
        };
        let mut slot = None;
        for index in 0..4 {
            slot = lock(&index.to_string())?;
            if slot.is_some() {
                break;
            }
        }
        let Some(_slot) = slot else { return Ok(false) };
        ensure!(self.allowed(conn, watching)?, "同期を停止しました");
        // Only agy may convert a recorded link into a real directory.
        if watching {
            prepare_target(conn, &self.bot)?;
        }
        ensure!(
            self.allowed(conn, watching)? && owns_folder(conn, &self.bot)?,
            "同期を停止しました"
        );
        sync(conn, &self.bot)?;
        Ok(true)
    }
    fn run(self, stop: mpsc::Receiver<()>, mut schedule: Schedule) -> Result<()> {
        let conn = Connection::open_with_flags(
            self.root.join("bots.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?;
        conn.busy_timeout(Duration::from_millis(300))?;
        let home = Path::new(self.bot.s("home"));
        loop {
            let closing = !matches!(
                stop.recv_timeout(Duration::from_millis(500)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            if !self.active(&conn)? {
                break;
            }
            let current = fingerprint(home).ok();
            if schedule
                .poll(current, closing, || {
                    if !closing {
                        thread::sleep(Duration::from_millis(25));
                    }
                    self.synchronize(&conn, true)
                })
                .is_err()
            {
                eprintln!("未反映のスキルがあります。次の応答時に再確認します。");
            }
            if closing {
                break;
            }
        }
        Ok(())
    }
}

pub(crate) fn watch(db: &Store, b: &V, c: &V, settings: &V) -> Option<Watch> {
    if !cfg!(windows)
        || settings["permission"] == "read"
        || !dir(&Path::new(b.s("home")).join(".agents"))
    {
        return None;
    }
    let owner = Owner {
        root: db.root.clone(),
        identity: db.database?,
        bot: json!({"home":b["home"],"id":b["id"]}),
        chat: json!({"id":c["id"],"token":c["token"]}),
    };
    let watching = b["agent"] == "agy" || c["agent"] == "agy";
    // Sample before copying so changes made during the copy trigger a new pass.
    let initial = if watching {
        fingerprint(Path::new(b.s("home"))).ok()
    } else {
        None
    };
    let mut schedule = Schedule::default();
    if schedule
        .poll(initial, true, || owner.synchronize(&db.conn, watching))
        .is_err()
    {
        eprintln!("固有スキルの同期を保留しました。");
    }
    if !watching {
        return None;
    }
    let (stop, rx) = mpsc::channel();
    let worker = thread::Builder::new()
        .spawn(move || {
            let _ = owner.run(rx, schedule);
        })
        .ok()?;
    Some(Watch {
        stop,
        worker: Some(worker),
    })
}

#[test]
fn managed_copy_preserves_owner_edits_and_recovers() -> Result<()> {
    let root = env::temp_dir().join(format!("herdr-test-{}", uid()));
    let home = root.join("home");
    let source = home.join("skills/docs");
    let dest = home.join(".agents/skills");
    let target = dest.join("docs");
    fs::create_dir_all(source.join("notes"))?;
    fs::create_dir_all(&dest)?;
    let bot = json!({"id":"bot","home":home});
    let conn = Connection::open_in_memory()?;
    conn.execute(
        "CREATE TABLE settings(name TEXT PRIMARY KEY,value TEXT)",
        [],
    )?;
    fs::write(
        source.join("SKILL.md"),
        "---\nname: docs\ndescription: example\n---\n",
    )?;
    fs::write(source.join("notes/one"), "original")?;
    let run = || sync(&conn, &bot);
    run()?;
    assert_eq!(fs::read_to_string(target.join("notes/one"))?, "original");
    let own = declared_skill(&source).unwrap();
    let copy = declared_skill(&target).unwrap();
    assert_eq!(original(&conn, &bot, &copy, &[own.clone()]), Some(own));
    let mut record = load(&conn, &bot)?;
    let previous = record["entries"]["docs"].clone();
    let id = uid();
    let backup = dest.join(format!(".pod-old-{id}"));
    fs::rename(&target, &backup)?;
    record["pending"] = json!({"name":"docs","id":id,"next":hash("unpublished")});
    save(&conn, &bot, &record)?;
    run()?;
    assert!(target.exists() && !backup.exists());
    assert_eq!(load(&conn, &bot)?["entries"]["docs"], previous);
    fs::write(source.join("notes/one"), "changed")?;
    save(&conn, &bot, &json!({"entries":{"../escape":"bad"}}))?;
    assert!(run().is_err());
    assert_eq!(fs::read_to_string(target.join("notes/one"))?, "original");
    save(&conn, &bot, &json!({"entries":{"docs":previous}}))?;
    run()?;
    assert_eq!(fs::read_to_string(target.join("notes/one"))?, "changed");
    fs::remove_dir_all(&source)?;
    run()?;
    assert!(!target.exists());
    fs::create_dir(&source)?;
    fs::write(
        source.join("SKILL.md"),
        "---\nname: docs\ndescription: example\n---\n",
    )?;
    run()?;
    fs::write(target.join("SKILL.md"), "my content")?;
    fs::remove_dir_all(&source)?;
    run()?;
    assert_eq!(fs::read_to_string(target.join("SKILL.md"))?, "my content");
    assert!(load(&conn, &bot)?["entries"]["docs"].is_null());
    fs::remove_dir_all(&home)?;
    assert!(run().is_err() && !home.exists());
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn managed_copy_interrupted_edits_and_agent_switch() -> Result<()> {
    let root = env::temp_dir().join(format!("pod-managed-{}", uid()));
    let db = Store::open(&root)?;
    let created = db.call("bot.save", &json!({"agent":"codex","name":"copy"}))?;
    let bot = db.bot(created.s("bot"))?;
    let id = bot.s("id");
    let home = Path::new(bot.s("home"));
    let dest = home.join(".agents/skills");
    let user_link = home.join(".agents/original-link");
    let key = created.s("chat");
    let token = uid();
    db.exec("UPDATE chats SET token=? WHERE id=?", params![token, key])?;
    let owner = Owner {
        root: root.clone(),
        identity: db.database.unwrap(),
        bot: bot.clone(),
        chat: db.chat(key)?,
    };
    assert!(!owner.active(&db.conn)?);
    db.exec("UPDATE chats SET agent='agy' WHERE id=?", [key])?;
    assert!(owner.active(&db.conn)?);
    db.exec("UPDATE chats SET agent='codex' WHERE id=?", [key])?;
    db.exec("UPDATE bots SET agent='agy' WHERE id=?", [id])?;
    assert!(owner.active(&db.conn)?);
    db.exec("UPDATE bots SET permission='read' WHERE id=?", [id])?;
    assert!(!owner.active(&db.conn)?);
    db.exec("UPDATE bots SET permission='standard' WHERE id=?", [id])?;
    #[cfg(not(windows))]
    remember_link(&db.conn, home, id)?;
    fs::rename(&dest, &user_link)?;
    symlink(Path::new("..").join("skills"), &dest)?;
    assert!(prepare_target(&db.conn, &bot).is_err());
    assert!(platform::link_target(&dest).is_ok());
    platform::unlink_dir(&dest)?;
    fs::rename(&user_link, &dest)?;
    prepare_target(&db.conn, &bot)?;
    assert!(dir(&dest));
    let setup = |name: &str| -> Result<()> {
        let skill = home.join("skills").join(name);
        fs::create_dir_all(&skill)?;
        fs::write(
            skill.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: body\n---\n"),
        )?;
        Ok(())
    };
    setup("alpha")?;
    setup("beta")?;
    let initial = fingerprint(home)?;
    sync(&db.conn, &bot)?;
    let target = dest.join("alpha");
    let mut pending = load(&db.conn, &bot)?;
    let first = uid();
    let backup = dest.join(format!(".pod-old-{first}"));
    fs::rename(&target, &backup)?;
    fs::write(backup.join("edit"), "user")?;
    pending["pending"] = json!({"name":"alpha","id":first,"next":hash("pending")});
    save(&db.conn, &bot, &pending)?;
    sync(&db.conn, &bot)?;
    assert_eq!(fs::read_to_string(target.join("edit"))?, "user");
    assert!(load(&db.conn, &bot)?["entries"]["alpha"].is_null());
    let second = uid();
    let backup = dest.join(format!(".pod-old-{second}"));
    fs::rename(dest.join("beta"), &backup)?;
    fs::write(backup.join("edit"), "preserved")?;
    let source = home.join("skills/beta");
    fs::write(source.join("more"), "newer")?;
    let digest = Tree::scan(&source, false)?;
    let mut published = Stage::prepare(&source, &dest.join("beta"), &digest)?;
    published.recorded = true;
    let mut pending = load(&db.conn, &bot)?;
    pending["pending"] = json!({"name":"beta","id":second,"next":digest});
    save(&db.conn, &bot, &pending)?;
    sync(&db.conn, &bot)?;
    assert_eq!(fs::read_to_string(backup.join("edit"))?, "preserved");
    assert_eq!(fs::read_to_string(dest.join("beta/more"))?, "newer");
    assert_eq!(load(&db.conn, &bot)?["entries"]["beta"], digest);
    let third = uid();
    let bad = dest.join(format!(".pod-old-{third}"));
    fs::write(&bad, "unexpected")?;
    let mut pending = load(&db.conn, &bot)?;
    pending["pending"] = json!({"name":"beta","id":third,"next":digest});
    save(&db.conn, &bot, &pending)?;
    setup("gamma")?;
    assert_ne!(initial, fingerprint(home)?);
    sync(&db.conn, &bot)?;
    assert!(dest.join("gamma/SKILL.md").is_file());
    assert!(load(&db.conn, &bot)?["deferred"]["beta"].is_object());
    assert_eq!(fs::read_to_string(&bad)?, "unexpected");
    fs::remove_file(bad)?;
    sync(&db.conn, &bot)?;
    assert!(load(&db.conn, &bot)?["deferred"]["beta"].is_null());
    db.exec("UPDATE chats SET closed=1 WHERE id=?", [key])?;
    assert!(!owner.active(&db.conn)?);
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn managed_copy_reconciles_after_agent_switch_and_contention() -> Result<()> {
    let root = env::temp_dir().join(format!("pod-skills-{}", uid()));
    let db = Store::open(&root)?;
    let created = db.call("bot.save", &json!({"agent":"codex","name":"copy"}))?;
    let bot = db.bot(created.s("bot"))?;
    let home = Path::new(bot.s("home"));
    #[cfg(not(windows))]
    remember_link(&db.conn, home, bot.s("id"))?;
    db.exec(
        "UPDATE chats SET token=?,agent='agy' WHERE id=?",
        params![uid(), created["chat"]],
    )?;
    let owner = Owner {
        root: root.clone(),
        identity: db.database.unwrap(),
        bot: bot.clone(),
        chat: db.chat(created.s("chat"))?,
    };
    let data = home.join("skills");
    let dest = home.join(".agents/skills");
    for name in ["alpha", "beta", "gamma"] {
        let entry = data.join(name);
        fs::create_dir_all(&entry)?;
        fs::write(
            entry.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: original\n---\n"),
        )?;
    }
    let locks = root.join("updates");
    fs::create_dir_all(&locks)?;
    let mut occupied = vec![];
    for slot in 0..4 {
        let handle = fs::File::create(locks.join(format!("skills-{slot}.lock")))?;
        handle.try_lock()?;
        occupied.push(handle);
    }
    let mut schedule = Schedule::default();
    let initial = fingerprint(home).ok();
    schedule.poll(initial.clone(), true, || owner.synchronize(&db.conn, true))?;
    assert!(schedule.busy && !dir(&dest));
    occupied.pop();
    schedule.poll(initial, false, || owner.synchronize(&db.conn, true))?;
    assert!(!schedule.busy && dir(&dest));
    drop(occupied);
    db.exec(
        "UPDATE chats SET agent='codex' WHERE id=?",
        [created.s("chat")],
    )?;
    assert!(!owner.active(&db.conn)?);
    fs::write(data.join("alpha/new"), "v2")?;
    fs::write(dest.join("beta/._notes"), "owner")?;
    fs::remove_dir_all(data.join("beta"))?;
    fs::remove_dir_all(data.join("gamma"))?;
    db.exec(
        "UPDATE bots SET permission='read' WHERE id=?",
        [created.s("bot")],
    )?;
    assert!(owner.synchronize(&db.conn, false).is_err());
    assert!(!dest.join("alpha/new").exists() && dest.join("gamma").exists());
    db.exec(
        "UPDATE bots SET permission='standard' WHERE id=?",
        [created.s("bot")],
    )?;
    assert!(owner.synchronize(&db.conn, false)?);
    assert_eq!(fs::read_to_string(dest.join("alpha/new"))?, "v2");
    assert_eq!(fs::read_to_string(dest.join("beta/._notes"))?, "owner");
    assert!(!dest.join("gamma").exists());
    db.exec("UPDATE bots SET agent='agy' WHERE id=?", [created.s("bot")])?;
    assert!(owner.active(&db.conn)? && owner.synchronize(&db.conn, true)?);
    db.exec(
        "UPDATE bots SET agent='codex' WHERE id=?",
        [created.s("bot")],
    )?;
    fs::remove_dir_all(data.join("alpha"))?;
    assert!(owner.synchronize(&db.conn, false)?);
    assert!(!dest.join("alpha").exists() && dest.join("beta/._notes").exists());
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn managed_copy_limits_and_quiet_retries() -> Result<()> {
    let root = env::temp_dir().join(format!("pod-limits-{}", uid()));
    let home = root.join("home");
    let bot = json!({"id":"b","home":home});
    let conn = Connection::open_in_memory()?;
    conn.execute(
        "CREATE TABLE settings(name TEXT PRIMARY KEY,value TEXT)",
        [],
    )?;
    let data = home.join("skills");
    let dest = home.join(".agents/skills");
    fs::create_dir_all(&dest)?;
    for name in ["alpha", "beta"] {
        let entry = data.join(name);
        fs::create_dir_all(&entry)?;
        fs::write(
            entry.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: item\n---\n"),
        )?;
    }
    let large = data.join("alpha/large");
    fs::File::create(&large)?.set_len(4 * 1024 * 1024 + 1)?;
    let mut schedule = Schedule::default();
    let count = std::cell::Cell::new(0);
    let mut poll = |force: bool| {
        schedule.poll(fingerprint(&home).ok(), force, || {
            count.set(count.get() + 1);
            sync(&conn, &bot)?;
            Ok(true)
        })
    };
    poll(true)?;
    assert!(dest.join("beta/SKILL.md").is_file() && !dest.join("alpha").exists());
    assert_eq!(fs::read_dir(&dest)?.count(), 1);
    for _ in 0..4 {
        poll(false)?;
    }
    assert_eq!(count.get(), 1);
    fs::write(data.join("beta/file"), "next")?;
    poll(false)?;
    assert_eq!(fs::read_to_string(dest.join("beta/file"))?, "next");
    fs::write(&large, "ok")?;
    poll(false)?;
    assert_eq!(fs::read_to_string(dest.join("alpha/large"))?, "ok");
    fs::File::create(dest.join("alpha/large"))?.set_len(4 * 1024 * 1024 + 1)?;
    fs::write(&large, "changed")?;
    fs::write(data.join("beta/file"), "changed")?;
    poll(false)?;
    assert_eq!(fs::read_to_string(dest.join("beta/file"))?, "changed");
    assert!(load(&conn, &bot)?["entries"]["alpha"].is_string());
    fs::write(dest.join("alpha/large"), "ok")?;
    poll(false)?;
    assert_eq!(count.get(), 4);
    poll(true)?;
    assert_eq!(fs::read_to_string(dest.join("alpha/large"))?, "changed");
    assert_eq!(count.get(), 5);
    for current in [None, Some("known".into())] {
        assert!(
            schedule
                .poll(current.clone(), true, || bail!("error"))
                .is_err()
        );
        schedule.poll(current, false, || panic!("no repeat without a change"))?;
    }
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn managed_copy_empty_home_and_missing_declarations() -> Result<()> {
    let root = env::temp_dir().join(format!("pod-declarations-{}", uid()));
    let db = Store::open(&root)?;
    let created = db.call("bot.save", &json!({"agent":"codex","name":"empty"}))?;
    let bot = db.bot(created.s("bot"))?;
    let home = Path::new(bot.s("home"));
    let dest = home.join(".agents/skills");
    let src = home.join("skills");
    db.exec(
        "UPDATE chats SET token=?,agent='codex' WHERE id=?",
        params![uid(), created["chat"]],
    )?;
    let owner = Owner {
        root: root.clone(),
        identity: db.database.unwrap(),
        bot: bot.clone(),
        chat: db.chat(created.s("chat"))?,
    };
    fs::create_dir_all(root.join("updates"))?;
    // Simulate the real directory created for agy before any skill exists.
    platform::unlink_dir(&dest)?;
    fs::create_dir(&dest)?;
    remember_folder(&db.conn, home, bot.s("id"))?;
    assert!(owns_folder(&db.conn, &bot)?);
    assert!(!owner.active(&db.conn)?);
    for name in ["drop", "edit", "invalid", "blocked"] {
        let source = src.join(name);
        fs::create_dir_all(&source)?;
        fs::write(
            source.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: skill\n---\n"),
        )?;
        fs::write(source.join("attachment"), "keep")?;
    }
    db.exec(
        "UPDATE bots SET permission='read' WHERE id=?",
        [created.s("bot")],
    )?;
    assert!(owner.synchronize(&db.conn, false).is_err());
    assert!(!dest.join("drop").exists());
    db.exec(
        "UPDATE bots SET permission='standard' WHERE id=?",
        [created.s("bot")],
    )?;
    assert!(owner.synchronize(&db.conn, false)?);
    assert!(dest.join("drop/SKILL.md").is_file());
    fs::write(dest.join("edit/user"), "owner")?;
    for name in ["drop", "edit", "blocked"] {
        fs::remove_file(src.join(name).join("SKILL.md"))?;
    }
    fs::create_dir(src.join("blocked/SKILL.md"))?;
    fs::write(src.join("invalid/SKILL.md"), "invalid declaration")?;
    assert!(owner.synchronize(&db.conn, false)?);
    assert!(!dest.join("drop").exists() && src.join("drop/attachment").is_file());
    assert_eq!(fs::read_to_string(dest.join("edit/user"))?, "owner");
    for name in ["blocked", "invalid"] {
        assert!(dest.join(name).join("SKILL.md").is_file());
        assert!(load(&db.conn, &bot)?["entries"][name].is_string());
    }
    fs::rename(&dest, home.join(".agents/previous"))?;
    fs::create_dir(&dest)?;
    fs::write(dest.join("personal"), "own")?;
    assert!(owner.synchronize(&db.conn, false).is_err());
    assert!(prepare_target(&db.conn, &bot).is_err());
    assert_eq!(fs::read_dir(&dest)?.count(), 1);
    assert_eq!(fs::read_to_string(dest.join("personal"))?, "own");
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn managed_stage_cleans_only_its_own_writes() -> Result<()> {
    let root = env::temp_dir().join(format!("pod-stage-{}", uid()));
    let src = root.join("source");
    let parent = root.join("target");
    let path = parent.join(".pod-stage-test");
    fs::create_dir_all(src.join("sub"))?;
    fs::create_dir(&parent)?;
    fs::write(src.join("sub/file"), "old")?;
    let old = Tree::scan(&src, false)?;
    fs::write(src.join("sub/file"), "updated")?;
    assert!(Stage::prepare(&src, &path, &old).is_err());
    assert!(!path.exists());
    {
        let mut partial = Stage::new(&parent)?;
        partial.mkdir(&path)?;
        let mut first = true;
        assert!(
            partial
                .write(&path.join("partial"), b"partial", |file, bytes| {
                    if first {
                        first = false;
                        file.write(&bytes[..3])
                    } else {
                        Err(io::Error::other("write error"))
                    }
                })
                .is_err()
        );
        assert_eq!(fs::read_to_string(path.join("partial"))?, "par");
    }
    assert!(!path.exists());
    let digest = Tree::scan(&src, false)?;
    {
        let _staged = Stage::prepare(&src, &path, &digest)?;
        fs::write(path.join("sub/file"), "owner edit")?;
    }
    assert_eq!(fs::read_to_string(path.join("sub/file"))?, "owner edit");
    fs::rename(&path, parent.join("edited"))?;
    {
        let _staged = Stage::prepare(&src, &path, &digest)?;
        fs::rename(&path, parent.join("moved"))?;
        fs::create_dir(&path)?;
        fs::write(path.join("user"), "owner")?;
    }
    assert_eq!(fs::read_to_string(path.join("user"))?, "owner");
    fs::rename(&path, parent.join("kept"))?;
    {
        let _staged = Stage::prepare(&src, &path, &digest)?;
        fs::rename(&parent, root.join("before"))?;
        fs::create_dir_all(&path)?;
        fs::write(path.join("user"), "new parent")?;
    }
    assert_eq!(fs::read_to_string(path.join("user"))?, "new parent");
    fs::remove_dir_all(root)?;
    Ok(())
}
