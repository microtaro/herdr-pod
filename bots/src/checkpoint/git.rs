// Checkpoint Git commands never inherit an index, worktree or hook from the
// invoking shell. The temporary index stores raw blobs without clean filters.
use super::*;
use std::{collections::BTreeMap, io::Read};
pub(super) const LIMIT: usize = 128 * 1024 * 1024;
pub(super) struct Repo {
    pub root: PathBuf,
    pub git: PathBuf,
    pub identity: V,
    pub end: Instant,
}
pub(super) fn oid(id: &str) -> Result<&str> {
    ensure!(
        matches!(id.len(), 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit()),
        "Git オブジェクトを確認できません"
    );
    Ok(id)
}
pub(super) fn relative(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && !name.starts_with('"')
            && !name.contains([':', '\\', '\n', '\r', '\0'])
            && name.split('/').all(|c| !c.is_empty()
                && !matches!(c, "." | "..")
                && !c.trim_end_matches(['.', ' ']).eq_ignore_ascii_case(".git")
                && !c.ends_with(['.', ' '])),
        "ファイル名を安全に復元できません"
    );
    Ok(())
}
pub(super) fn path_in(root: &Path, name: &str) -> Result<PathBuf> {
    relative(name)?;
    let dst = root.join(name);
    for parent in dst.parent().unwrap().ancestors().take_while(|p| *p != root) {
        if parent.try_exists()? {
            ensure!(
                !parent.is_symlink()
                    && parent.is_dir()
                    && parent.resolved()? == parent
                    && !parent.join(".git").exists(),
                "作業フォルダーの構成が変わりました"
            );
        } else {
            ensure!(!parent.is_symlink(), "リンク先には復元できません")
        }
    }
    ensure!(
        !dst.is_symlink() && (!dst.try_exists()? || dst.is_file()),
        "ファイル以外には復元できません"
    );
    Ok(dst)
}
fn run(
    root: &Path,
    end: Instant,
    args: &[&str],
    input: &[u8],
    index: Option<&Path>,
) -> Result<Vec<u8>> {
    ensure!(Instant::now() < end, "checkpoint timeout");
    let mut cmd = Command::new("git");
    for (name, _) in env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(name);
        }
    }
    cmd.current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_AUTHOR_NAME", "Herdr Pod")
        .env("GIT_COMMITTER_NAME", "Herdr Pod")
        .env("GIT_AUTHOR_EMAIL", "pod@localhost")
        .env("GIT_COMMITTER_EMAIL", "pod@localhost")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.splitIndex=false",
            "-c",
            "core.ignorestat=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(index) = index {
        cmd.env("GIT_INDEX_FILE", index);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    thread::scope(|s| -> Result<_> {
        let writer = s.spawn(move || stdin.write_all(input));
        let errors = s.spawn(move || -> io::Result<_> {
            let mut message = vec![];
            (&mut stderr).take(16384).read_to_end(&mut message)?;
            io::copy(&mut stderr, &mut io::sink())?;
            Ok(String::from_utf8_lossy(&message).contains("index.lock"))
        });
        let reader = s.spawn(move || -> io::Result<_> {
            let mut bytes = vec![];
            stdout.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
            Ok(bytes)
        });
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= end {
                let _ = child.kill();
                let _ = child.wait();
                bail!("checkpoint timeout")
            }
            thread::sleep(Duration::from_millis(3));
        };
        if !status.success() && errors.join().unwrap()? {
            bail!("git-index-locked: Git の作業が終わってからやり直してください")
        }
        ensure!(status.success(), "Git {} に失敗しました", args[0]);
        writer.join().unwrap()?;
        let out = reader.join().unwrap()?;
        ensure!(out.len() <= LIMIT, "復元データが大きすぎます");
        Ok(out)
    })
}

impl Repo {
    pub fn open(root: &Path, end: Instant) -> Result<Self> {
        ensure!(
            root.is_absolute() && !root.is_symlink() && root.join(".git").exists(),
            "non-git"
        );
        let root = root.resolved()?;
        let out = run(
            &root,
            end,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--absolute-git-dir",
                "--git-common-dir",
            ],
            &[],
            None,
        )?;
        let text = std::str::from_utf8(&out)?;
        let mut dirs = text.lines().map(|s| Path::new(s).resolved());
        ensure!(dirs.next().context("non-git")?? == root, "non-git");
        let git = dirs.next().context("non-git")??;
        let common = dirs.next().context("non-git")??;
        ensure!(dirs.next().is_none(), "Git の作業中です");
        let identity = json!([
            root,
            platform::directory_identity(&root)?,
            git,
            platform::directory_identity(&git)?,
            common,
            platform::directory_identity(&common)?
        ]);
        Ok(Self {
            root,
            git,
            identity,
            end,
        })
    }
    pub fn call(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        run(&self.root, self.end, args, input, None)
    }
    pub fn line(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8(self.call(args, &[])?)?.trim().to_owned())
    }
    pub fn files(&self) -> Result<BTreeMap<String, PathBuf>> {
        let names = self.call(
            &[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--",
            ],
            &[],
        )?;
        let mut paths = BTreeMap::new();
        let mut total = 0_u64;
        for name in std::str::from_utf8(&names)?.split_terminator('\0') {
            ensure!(Instant::now() < self.end, "checkpoint timeout");
            let path = path_in(&self.root, name)?;
            if !path.try_exists()? {
                continue;
            }
            let meta = path.symlink_metadata()?;
            ensure!(meta.is_file(), "サブモジュールまたはリンクは復元できません");
            total = total.saturating_add(meta.len());
            ensure!(
                total <= LIMIT as u64 && paths.len() < 50000,
                "復元対象が多すぎます"
            );
            paths.insert(name.into(), path);
        }
        Ok(paths)
    }
    pub fn commit(&self, reference: &str, previous: Option<&V>) -> Result<(String, String, bool)> {
        let paths = self.files()?;
        let mut names = Vec::new();
        for name in paths.keys() {
            names.extend_from_slice(name.as_bytes());
            names.push(b'\n');
        }
        let blobs = self.call(
            &["hash-object", "-w", "--stdin-paths", "--no-filters"],
            &names,
        )?;
        let mut oids = std::str::from_utf8(&blobs)?.lines();
        let mut entries = Vec::new();
        for (name, path) in paths {
            let id = oid(oids.next().context("保存したファイルが足りません")?)?;
            let mode = if executable(&path.metadata()?) {
                "100755"
            } else {
                "100644"
            };
            write!(entries, "{mode} {id}\t{name}\0")?;
        }
        ensure!(oids.next().is_none(), "保存したファイル数が変わりました");
        // Compare raw blobs with their executable bits, names and parent.
        // Never reuse a baseline merely because mtimes and sizes coincide.
        let parent = self.line(&["rev-parse", "--verify", "HEAD"]).ok();
        let signature = store::hash(&format!(
            "{}\0{}",
            parent.as_deref().unwrap_or(""),
            std::str::from_utf8(&entries)?
        ));
        if let Some(row) = previous
            && parent.is_some()
            && row["signature"] == signature
            && let Ok(commit) = oid(row.s("commit"))
        {
            let from = super::reference(row.s("chat"), row.n("mid"));
            let ops = format!("verify {from} {commit}\ncreate {reference} {commit}\n");
            if from != reference
                && self
                    .call(&["update-ref", "--stdin"], ops.as_bytes())
                    .is_ok()
            {
                return Ok((commit.to_owned(), signature, true));
            }
        }
        let index = self.git.join(format!("pod-index-{}", uid()));
        let write =
            |args: &[&str], input: &[u8]| run(&self.root, self.end, args, input, Some(&index));
        let result = (|| -> Result<String> {
            write(&["read-tree", "--empty"], &[])?;
            if !entries.is_empty() {
                write(&["update-index", "-z", "--index-info"], &entries)?;
            }
            let tree = String::from_utf8(write(&["write-tree"], &[])?)?;
            let mut cmd = vec!["commit-tree", oid(tree.trim())?];

            if let Some(ref head) = parent {
                cmd.extend(["-p", oid(head)?]);
            }
            let commit = String::from_utf8(
                self.call(&cmd, format!("Pod checkpoint {reference}\n").as_bytes())?,
            )?;
            let id = oid(commit.trim())?;
            self.call(&["update-ref", reference, id, ""], &[])?;
            Ok(id.to_owned())
        })();
        let _ = fs::remove_file(&index);
        let _ = fs::remove_file(index.with_extension("lock"));
        result.map(|id| (id, signature, false))
    }
}

pub(super) fn executable(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(windows)]
    {
        let _ = meta;
        false
    }
}
