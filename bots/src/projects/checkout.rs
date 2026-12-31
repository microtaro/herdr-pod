//! Plan explicit repository selections before materializing any files.
use super::*;
use std::io::Read;

pub(super) fn select(data: &V, p: &V) -> Result<Vec<V>> {
    let saved = data["members"].as_array().context("作業先がありません")?;
    let Some(value) = p.get("members") else {
        return Ok(saved.iter().map(|m| json!({"path":m["path"]})).collect());
    };
    let requested = value.as_array().context("作業先を選んでください")?;
    ensure!(!requested.is_empty(), "作業先を選んでください");
    let mut picked = std::collections::HashMap::new();
    for entry in requested {
        let path = entry.field("path", 4096)?;
        ensure!(
            picked.insert(path, entry).is_none(),
            "作業先が重複しています"
        );
    }
    let mut out = vec![];
    let mut git = 0;
    for member in saved {
        if let Some(entry) = picked.remove(member.s("path")) {
            ensure!(
                entry.get("id").is_none_or(|v| v == &member["id"]),
                "作業先が変わりました"
            );
            if member.yes("git") {
                git += 1;
            }
            out.push(entry.clone());
        } else if member["git"] == false {
            // Never broaden a previous live-folder confirmation by implication.
            out.push(json!({"path":member["path"]}));
        } else {
            ensure!(
                member["path"] != data["root"],
                "初期リポジトリを選んでください"
            );
        }
    }
    ensure!(picked.is_empty(), "未登録の作業先です");
    ensure!(
        git > 0 || !saved.iter().any(|m| m.yes("git")),
        "Git を1件以上選んでください"
    );
    Ok(out)
}

pub(super) fn base(src: &Path, m: &mut V, entry: &V, common: &str) -> Result<String> {
    let branch = entry.s("baseBranch").trim();
    let custom = !branch.is_empty() && branch != m.s("baseBranch");
    let remote = if m.s("defaultRemote").is_empty() {
        "origin"
    } else {
        m.s("defaultRemote")
    };
    let mut refs = vec![];
    let mut expand = |s: &str| {
        if !s.is_empty() {
            refs.push(s.to_owned());
            if !s.contains('/') {
                refs.push(format!("{remote}/{s}"));
            }
        }
    };
    if custom {
        expand(branch);
    } else {
        expand(common.trim());
        expand(m.s("startRef"));
        if !m.s("baseBranch").is_empty() {
            expand(m.s("baseBranch"));
        } else if !m.s("defaultRemote").is_empty() {
            expand(&format!("{remote}/HEAD"));
        } else {
            expand("HEAD");
        }
    }
    for base in refs {
        ensure!(
            !base.starts_with('-') && !base.contains(char::is_control) && base.len() <= 512,
            "ベースブランチを確認してください"
        );
        if let Ok(commit) = workers::git(
            src,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{base}^{{commit}}"),
            ],
        ) {
            m["baseBranch"] = json!(base);
            m["commit"] = json!(commit);
            return Ok(commit);
        }
    }
    bail!("{} の基点を確認してください", m.s("name"))
}

fn read_list(src: &Path, name: &str) -> Option<String> {
    let mut text = String::new();
    platform::read_regular(&src.join(name), false)
        .ok()?
        .take(262145)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= 262144).then_some(text)
}

// Parse only the literal paths of the block list. Never execute YAML tags,
// interpret an expression as a glob, or follow a directory link to another root.
fn includes(src: &Path) -> Vec<String> {
    let Some(raw) = read_list(src, "orca.yaml") else {
        return vec![];
    };
    if let Ok(data) = serde_json::from_str::<V>(&raw) {
        return data["worktree"]["include"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
    }
    let mut worktree = false;
    let mut child_indent = None;
    let mut indent = None;
    let mut item_indent = None;
    let mut list = vec![];
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let n = line.len() - line.trim_start().len();
        if n == 0 {
            worktree = s == "worktree:";
            child_indent = None;
            indent = None;
            item_indent = None;
            continue;
        }
        if !worktree {
            continue;
        }
        if indent.is_none() && *child_indent.get_or_insert(n) == n && s == "include:" {
            indent = Some(n);
            continue;
        }
        if let Some(level) = indent {
            if n <= level {
                break;
            }
            if n != *item_indent.get_or_insert(n) {
                continue;
            }
            if let Some(path) = s.strip_prefix("- ") {
                list.push(path.trim().trim_matches(['\'', '"']).to_string());
            } else {
                break;
            }
        }
    }
    list
}

fn safe_target(dst: &Path, relative: &str) -> Option<PathBuf> {
    if relative.split('/').any(|s| {
        s.is_empty()
            || s == "."
            || s == ".."
            || s.contains([':', '\\'])
            || s.trim_end_matches([' ', '.']).eq_ignore_ascii_case(".git")
    }) {
        return None;
    }
    let mut target = dst.to_owned();
    if target.resolved().ok()? != target {
        return None;
    }
    let mut segments = relative.split('/').peekable();
    while let Some(part) = segments.next() {
        target.push(part);
        if segments.peek().is_some() {
            if !target.try_exists().ok()? {
                fs::create_dir(&target).ok()?;
            }
            if !target.symlink_metadata().ok()?.is_dir() || target.resolved().ok()? != target {
                return None;
            }
        }
    }
    if target.symlink_metadata().is_ok() {
        return None;
    }
    Some(target)
}

pub(super) fn copy_includes(src: &Path, dst: &Path, companion: bool) -> Result<()> {
    let extras = if companion {
        read_list(src, ".worktreeinclude").unwrap_or_default()
    } else {
        String::new()
    };
    let paths = includes(src);
    for name in extras
        .lines()
        .chain(paths.iter().map(String::as_str))
        .take(1024)
    {
        let name = name.trim().replace('\\', "/");
        let name = name.strip_prefix("./").unwrap_or(&name);
        if name.starts_with('#')
            || name.starts_with('/')
            || name.contains(':')
            || name.split('/').any(|s| s == "..")
        {
            continue;
        }
        let file = src.join(name);
        if !file.symlink_metadata().is_ok_and(|s| s.is_file())
            || !file
                .resolved()
                .is_ok_and(|f| f == file && f.starts_with(src))
        {
            continue;
        }
        let Some(target) = safe_target(dst, name) else {
            continue;
        };
        let mut source = platform::read_regular(&file, false)?;
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(target) {
            Ok(mut out) => {
                io::copy(&mut source, &mut out)?;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(super) fn link_nested(anchor: &Path, checkout: &Path, src: &Path, dst: &Path) {
    let Ok(rel) = src.strip_prefix(anchor) else {
        return;
    };
    let Some(name) = rel.to_str() else {
        return;
    };
    let name = name.replace('\\', "/");
    if name.is_empty()
        || name.starts_with(':')
        || workers::git(checkout, &["check-ignore", "-q", "--", &name]).is_err()
        || !workers::git(
            checkout,
            &["ls-files", "-z", "--", &format!(":(literal){name}")],
        )
        .is_ok_and(|s| s.is_empty())
    {
        return;
    }
    if let Some(target) = safe_target(checkout, &name) {
        let _ = platform::symlink(dst, &target);
    }
}

// The user confirmed a live folder. Link individual regular files, never a
// whole ancestor of an excluded Git repository. Own only newly created paths.
#[derive(Default)]
pub(super) struct LooseFiles {
    links: Vec<(PathBuf, PathBuf)>,
    directories: Vec<(PathBuf, (u64, u64))>,
}

impl LooseFiles {
    pub(super) fn entries(&self, root: &Path) -> Vec<String> {
        self.links
            .iter()
            .filter_map(|(path, _)| path.strip_prefix(root).ok())
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    pub(super) fn undo(&self) {
        for (target, source) in self.links.iter().rev() {
            let ours = fs::read_link(target).is_ok_and(|p| &p == source)
                || platform::file_identity(target)
                    .is_ok_and(|i| platform::file_identity(source).ok() == Some(i));
            if ours
                && target
                    .parent()
                    .is_some_and(|p| p.resolved().is_ok_and(|dir| dir == p))
            {
                let _ = fs::remove_file(target);
            }
        }
        for (path, id) in self.directories.iter().rev() {
            if platform::directory_identity(path).ok() == Some(*id)
                && path.resolved().is_ok_and(|dir| dir == *path)
            {
                let _ = fs::remove_dir(path);
            }
        }
    }

    fn link(&mut self, source: &Path, target: &Path) -> io::Result<()> {
        if !source.symlink_metadata()?.is_file()
            || source.resolved()? != source
            || !target
                .parent()
                .is_some_and(|p| p.resolved().is_ok_and(|dir| dir == p))
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(source, target)?;
        #[cfg(windows)]
        match std::os::windows::fs::symlink_file(source, target) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 1314)) => fs::hard_link(source, target)?,
            result => result?,
        }
        self.links.push((target.to_owned(), source.to_owned()));
        Ok(())
    }

    pub(super) fn populate(
        &mut self,
        root: &Path,
        task: &Path,
        members: &[V],
        warnings: &mut Vec<String>,
    ) {
        if task.starts_with(root) || root.starts_with(task) {
            return;
        }
        let mut stack = vec![root.to_owned()];
        let mut regular = vec![];
        let mut remaining = 4096usize;
        let mut failed = false;
        let mut cross_device = false;
        while let Some(dir) = stack.pop() {
            if !dir.resolved().is_ok_and(|d| d == dir) {
                continue;
            }
            let Ok(rows) = fs::read_dir(&dir) else {
                failed = true;
                continue;
            };
            let entries: Vec<_> = rows.take(remaining + 1).filter_map(|r| r.ok()).collect();
            if entries.len() >= remaining {
                warnings.push("項目数が多いため Git 外のファイルは元の場所で開いてください".into());
                return;
            }
            remaining -= entries.len() + 1;
            let contains = |name: &str| {
                entries
                    .iter()
                    .any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
            };
            if contains(".git")
                || contains(".pod-task-folder.json")
                || contains(".orca-task-folder.json")
                || contains("HEAD") && contains("refs") && contains("objects")
            {
                continue;
            }
            for entry in entries {
                let path = entry.path();
                let name = entry.file_name();
                if name.to_string_lossy().eq_ignore_ascii_case(".orca")
                    || members.iter().any(|m| {
                        path == Path::new(m.s("path"))
                            || dir == root
                                && name.to_string_lossy().eq_ignore_ascii_case(m.s("name"))
                    })
                {
                    continue;
                }
                let Ok(kind) = entry.file_type() else {
                    failed = true;
                    continue;
                };
                if kind.is_dir() {
                    stack.push(path);
                } else if kind.is_file() {
                    regular.push(path);
                }
            }
        }
        for source in regular {
            let Ok(relative) = source.strip_prefix(root) else {
                continue;
            };
            let target = task.join(relative);
            let mut dir = task.to_owned();
            let mut skip = false;
            for component in relative.parent().unwrap().iter() {
                dir.push(component);
                if let Some((_, id)) = self.directories.iter().find(|(path, _)| *path == dir) {
                    if platform::directory_identity(&dir).ok() != Some(*id) {
                        skip = true;
                        break;
                    }
                } else {
                    if fs::create_dir(&dir).is_err() {
                        skip = true;
                        break;
                    }
                    let Ok(id) = platform::directory_identity(&dir) else {
                        skip = true;
                        break;
                    };
                    self.directories.push((dir.clone(), id));
                }
                if !dir.resolved().is_ok_and(|p| p == dir) {
                    skip = true;
                    break;
                }
            }
            if skip {
                failed = true;
                continue;
            }
            if let Err(e) = self.link(&source, &target) {
                failed = true;
                cross_device |= e.kind() == io::ErrorKind::CrossesDevices;
            }
        }
        if cross_device {
            warnings
                .push("ドライブが異なるため一部の Git 外ファイルをリンクできませんでした".into());
        } else if failed {
            warnings.push("一部の Git 外ファイルは元のフォルダーで開いてください".into());
        }
    }
}
