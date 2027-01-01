use super::*;
use git::{Repo, executable, oid, path_in, relative};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

struct Blob {
    bytes: Vec<u8>,
    executable: bool,
}
impl Blob {
    fn stamp(&self) -> String {
        format!("{}:{:x}", self.executable, Sha256::digest(&self.bytes))
    }
}
fn read(path: &Path) -> Result<Option<Blob>> {
    if !path.try_exists()? && !path.is_symlink() {
        return Ok(None);
    }
    let file = platform::read_regular(path, true)?;
    let meta = file.metadata()?;
    let mut bytes = Vec::new();
    file.take(git::LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= git::LIMIT && bytes.len() as u64 == meta.len(),
        "読込中にファイルが変更されました"
    );
    Ok(Some(Blob {
        bytes,
        executable: executable(&meta),
    }))
}
fn tree(repo: &Repo, commit: &str) -> Result<BTreeMap<String, Blob>> {
    let names = repo.call(&["ls-tree", "-rz", "-l", oid(commit)?], &[])?;
    let mut input = vec![];
    let mut rows = vec![];
    let mut total = 0_usize;
    for row in std::str::from_utf8(&names)?.split_terminator('\0') {
        let (head, name) = row.split_once('\t').context("Git のツリーが不正です")?;
        relative(name)?;
        let fields = head.split_whitespace().collect::<Vec<_>>();
        ensure!(
            fields.len() == 4 && fields[1] == "blob" && matches!(fields[0], "100644" | "100755"),
            "リンクとサブモジュールは復元できません"
        );
        let size: usize = fields[3].parse()?;
        total = total.saturating_add(size);
        ensure!(total <= git::LIMIT, "復元するファイルが大きすぎます");
        writeln!(input, "{}", oid(fields[2])?)?;
        rows.push((name, fields[0] == "100755", fields[2], size));
    }
    let data = repo.call(&["cat-file", "--batch"], &input)?;
    let mut cursor = &data[..];
    let mut files = BTreeMap::new();
    for (name, exec, id, size) in rows {
        let header = format!("{id} blob {size}\n");
        cursor = cursor
            .strip_prefix(header.as_bytes())
            .context("保存内容を読み取れません")?;
        ensure!(cursor.get(size) == Some(&b'\n'), "復元元が不完全です");
        files.insert(
            name.into(),
            Blob {
                bytes: cursor[..size].to_vec(),
                executable: exec,
            },
        );
        cursor = &cursor[size + 1..];
    }
    ensure!(cursor.is_empty(), "復元元に余分な内容があります");
    Ok(files)
}

struct Replacement {
    name: String,
    expected: Option<String>,
    wanted: Option<Blob>,
}
struct Edit {
    name: String,
    backup: Option<PathBuf>,
    after: Option<String>,
}

// The guard stays alive until SQLite commits. An interrupted process leaves
// the journal and the original bytes for manual recovery, never a second apply.
pub(crate) struct Restore {
    root: PathBuf,
    journal: PathBuf,
    identity: V,
    journal_identity: (u64, u64),
    edits: Vec<Edit>,
    directories: Vec<PathBuf>,
    pub(crate) kept: bool,
    settled: bool,
}
impl Restore {
    #[cfg(test)]
    pub(super) fn abandon_for_crash_test(&mut self) {
        self.settled = true;
    }
    pub(crate) fn holds(&self) -> Result<()> {
        for i in [0, 2, 4] {
            let path = Path::new(self.identity[i].as_str().context("退避先が不明です")?);
            ensure!(
                path.resolved()? == path
                    && json!(platform::directory_identity(path)?) == self.identity[i + 1],
                "復元中に作業先が移動しました。退避先 {}",
                self.journal.display()
            );
        }
        ensure!(
            self.journal.resolved()? == self.journal
                && platform::directory_identity(&self.journal)? == self.journal_identity,
            "復元中に退避先が変更されました"
        );
        Ok(())
    }
    fn replace(&mut self, r: Replacement) -> Result<()> {
        self.holds()?;
        let path = path_in(&self.root, &r.name)?;
        ensure!(
            read(&path)?.as_ref().map(Blob::stamp) == r.expected,
            "確認中に変更されました {}",
            r.name
        );
        let mut entry = Edit {
            name: r.name,
            backup: None,
            after: None,
        };
        let index = self.edits.len();
        let backup = self.journal.join(format!("{index}.original"));
        let mut log = fs::OpenOptions::new()
            .append(true)
            .open(self.journal.join("paths.jsonl"))?;
        writeln!(
            log,
            "{}",
            json!({"index":index,"name":entry.name,"original":r.expected,"new":r.wanted.as_ref().map(Blob::stamp)})
        )?;
        log.sync_data()?;
        self.holds()?;
        path_in(&self.root, &entry.name)?;
        if r.expected.is_some() {
            fs::rename(&path, &backup)?;
            entry.backup = Some(backup.clone());
        }
        self.edits.push(entry);
        if r.expected.is_some() {
            ensure!(
                read(&backup)?.as_ref().map(Blob::stamp) == r.expected,
                "退避中にファイルが変更されました"
            );
        }
        if let Some(blob) = r.wanted {
            let mut missing = vec![];
            for parent in path
                .parent()
                .unwrap()
                .ancestors()
                .take_while(|p| *p != self.root)
            {
                if parent.try_exists()? {
                    break;
                }
                missing.push(parent.to_path_buf());
            }
            for directory in missing.into_iter().rev() {
                fs::create_dir(&directory)?;
                self.directories.push(directory);
            }
            path_in(&self.root, &self.edits.last().unwrap().name)?;
            let temp = self.journal.join(format!("{index}.new"));
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            out.write_all(&blob.bytes)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mut mode = if backup.is_file() {
                    backup.metadata()?.permissions().mode() & 0o666
                } else {
                    out.metadata()?.permissions().mode() & 0o666
                };
                if blob.executable {
                    mode |= (mode & 0o444) >> 2;
                }
                out.set_permissions(fs::Permissions::from_mode(mode))?;
            }
            drop(out);
            // Link first, so a concurrent save cannot be overwritten by rename.
            self.holds()?;
            path_in(&self.root, &self.edits.last().unwrap().name)?;
            fs::hard_link(&temp, &path)?;
            self.edits.last_mut().unwrap().after = Some(blob.stamp());
            fs::remove_file(temp)?;
        }
        Ok(())
    }
    fn apply(&mut self, repo: &Repo, p: &V, fail_after: Option<usize>) -> Result<()> {
        let saved = tree(repo, p.s("commit"))?;
        let current = repo.files()?;
        let baseline = saved.keys().cloned().collect::<BTreeSet<_>>();
        let mut plan = Vec::new();
        for (name, wanted) in saved {
            let path = path_in(&repo.root, &name)?;
            ensure!(
                current.contains_key(&name) || !path.try_exists()?,
                "無視されているファイルが復元先にあります"
            );
            let expected = read(&path)?.as_ref().map(Blob::stamp);
            if expected.as_ref() != Some(&wanted.stamp()) {
                plan.push(Replacement {
                    name,
                    expected,
                    wanted: Some(wanted),
                });
            }
        }
        let mut extras = BTreeSet::new();
        let started = workspace_clock(repo)
            .map(|ms| UNIX_EPOCH + Duration::from_millis(ms) + Duration::from_millis(1));
        let captured = p["workspaceClockMs"]
            .as_u64()
            .map(|ms| UNIX_EPOCH + Duration::from_millis(ms));
        // Restoring a .gitignore may uncover a file hidden during the turn.
        for phase in 0..2 {
            let visible = if phase == 0 {
                current.clone()
            } else {
                repo.files()?
            };
            for (name, path) in visible {
                if baseline.contains(&name) || !extras.insert(name.clone()) {
                    continue;
                }
                let meta = path.metadata()?;
                let modified = meta.modified()?;
                if captured.is_none_or(|t| modified < t || meta.created().is_ok_and(|age| age < t))
                    || started.is_none_or(|t| modified > t)
                {
                    self.kept = true;
                    continue;
                }
                let expected = read(&path)?.as_ref().map(Blob::stamp);
                ensure!(expected.is_some(), "退避するファイルが変更されました");
                plan.push(Replacement {
                    name,
                    expected,
                    wanted: None,
                });
            }
            for change in plan.drain(..) {
                ensure!(Instant::now() < repo.end, "復元が時間切れになりました");
                if fail_after == Some(self.edits.len()) {
                    bail!("restore interrupted")
                }
                self.replace(change)?;
            }
        }
        self.holds()
    }
    pub(crate) fn rollback(&mut self) -> Result<()> {
        self.settled = true;
        self.holds()?;
        let mut failed = vec![];
        for e in self.edits.iter().rev() {
            self.holds()?;
            let undo = (|| -> Result<()> {
                let path = path_in(&self.root, &e.name)?;
                if let Some(after) = &e.after {
                    ensure!(
                        read(&path)?.as_ref().map(Blob::stamp).as_ref() == Some(after),
                        "変更後に再編集されました"
                    );
                    fs::remove_file(&path)?;
                }
                if let Some(backup) = &e.backup {
                    fs::hard_link(backup, &path)?;
                    fs::remove_file(backup)?;
                }
                Ok(())
            })();
            if undo.is_err() {
                failed.push(e.name.clone())
            }
        }
        self.holds()?;
        for dir in self.directories.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
        ensure!(
            failed.is_empty(),
            "復元を取り消せないファイルがあります。退避先 {} 対象 {}",
            self.journal.display(),
            failed.join("、")
        );
        self.holds()?;
        fs::remove_dir_all(&self.journal)?;
        Ok(())
    }
    pub(crate) fn commit(mut self) {
        self.settled = true;
        if let Err(e) = self
            .holds()
            .and_then(|_| Ok(fs::remove_dir_all(&self.journal)?))
        {
            eprintln!(
                "復元後の退避先を確認してください {} {e}",
                self.journal.display()
            );
        }
    }
}
impl Drop for Restore {
    fn drop(&mut self) {
        if !self.settled
            && let Err(e) = self.rollback()
        {
            eprintln!("{e:#}");
        }
    }
}
pub(super) fn begin(repo: &Repo, p: &V, fail_after: Option<usize>) -> Result<Restore> {
    ensure!(
        platform::directory_identity(&repo.root)?.0 == platform::directory_identity(&repo.git)?.0,
        "作業先と退避先が別のドライブです"
    );
    let journal = repo.git.join("herdr-pod-rewind");
    fs::create_dir(&journal).context("前の復元の退避先を確認してください")?;
    let mut guard = Restore {
        root: repo.root.clone(),
        journal_identity: platform::directory_identity(&journal)?,
        identity: repo.identity.clone(),
        journal,
        edits: vec![],
        directories: vec![],
        kept: false,
        settled: false,
    };
    guard.holds()?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(guard.journal.join("paths.jsonl"))?;
    writeln!(
        file,
        "{}",
        json!({"operation":"prepared","checkpoint":p,"journal":guard.journal_identity})
    )?;
    file.sync_all()?;
    drop(file);
    if let Err(error) = guard.apply(repo, p, fail_after) {
        guard.rollback().context(format!("復元失敗 {error:#}"))?;
        return Err(error);
    }
    Ok(guard)
}
