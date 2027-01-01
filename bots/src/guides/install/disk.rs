//! Stage alongside the destination, recheck under the owner lock, never merge trees.
use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;

// Only potentially replaced user directories need the more expensive walk.
// A symlink contributes its own target name, never the contents it points at.
pub(super) fn signature(path: &Path) -> Result<String> {
    let mut todo = vec![(path.to_owned(), 0)];
    let mut hash = Sha256::new();
    while let Some((entry, depth)) = todo.pop() {
        ensure!(depth <= 128, "スキルの階層が深すぎます");
        let meta = entry.symlink_metadata()?;
        hash.update(entry.strip_prefix(path)?.as_os_str().as_encoded_bytes());
        hash.update([0]);
        if !plain(&meta) {
            hash.update(b"link");
            hash.update(fs::read_link(&entry)?.as_os_str().as_encoded_bytes());
        } else if meta.is_dir() {
            hash.update(b"dir");
            let mut children = fs::read_dir(&entry)?
                .map(|e| e.map(|e| e.path()))
                .collect::<io::Result<Vec<_>>>()?;
            children.sort();
            todo.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
        } else {
            ensure!(meta.is_file(), "特殊ファイルの置換はできません");
            let mut digest = Sha256::new();
            io::copy(&mut platform::read_regular(&entry, false)?, &mut digest)?;
            hash.update(b"file");
            hash.update(digest.finalize());
        }
        hash.update([0]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn plain(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.is_symlink()
}
fn folder(base: &Path, dir: &Path, create: bool) -> Result<()> {
    let mut path = base.to_owned();
    ensure!(
        base.is_absolute() && base.resolved()? == base,
        "保存先が変わりました"
    );
    for part in dir.strip_prefix(base)?.components() {
        ensure!(
            matches!(part, std::path::Component::Normal(_)),
            "保存先を確認してください"
        );
        path.push(part);
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound && !create => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => fs::create_dir(&path)?,
            Err(e) => return Err(e.into()),
            Ok(meta) => ensure!(
                plain(&meta) && meta.is_dir(),
                "リンク先やファイルには配置できません"
            ),
        }
        ensure!(path.resolved()? == path, "配置先の実体を確認してください");
    }
    Ok(())
}
pub(super) fn lock(base: &Path) -> Result<fs::File> {
    let dir = base.join(".agents");
    folder(base, &dir, true)?;
    let path = dir.join(".herdr-pod-skills.lock");
    let file = match fs::File::create_new(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            ensure!(path.resolved()? == path, "ロックファイルを確認してください");
            platform::read_regular(&path, true)?
        }
        Err(e) => return Err(e.into()),
    };
    file.try_lock().context("スキルの更新中です")?;
    Ok(file)
}
fn normalized(text: &str) -> String {
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}
fn frontmatter_name(text: &str) -> Option<&str> {
    let mut lines = text.lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut name = None;
    for line in lines {
        if line.trim_end() == "---" {
            return name;
        }
        if name.is_none()
            && let Some(value) = line.strip_prefix("name:")
        {
            let value = value.trim();
            name = Some(
                ['\'', '"']
                    .into_iter()
                    .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote))
                    .unwrap_or(value),
            );
        }
    }
    None
}
fn observe_checked(base: &Path, path: &Path, content: &str, shared: &Path) -> Result<V> {
    folder(
        base,
        path.parent().context("保存先を確認してください")?,
        false,
    )?;
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(json!({"class":"missing"})),
        Err(e) => return Err(e.into()),
    };
    if !plain(&meta) {
        if path != shared && platform::link_target(path).ok().as_deref() == Some(shared) {
            return Ok(json!({"class":"linked"}));
        }
        return Ok(json!({"class":"protected"}));
    }
    ensure!(
        meta.is_dir() && path.resolved()? == path,
        "スキルの保存先を確認してください"
    );
    let mut files = vec![];
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow!("ファイル名を確認してください"))?;
        let m = entry.path().symlink_metadata()?;
        files.push((name, m.len(), m.modified().ok(), plain(&m), m.is_file()));
    }
    files.sort();
    let mut digest = None;
    let mut class = "other";
    if let Some((_, len, _, true, true)) = files.iter().find(|e| e.0 == "SKILL.md")
        && *len <= 1024 * 1024
    {
        let file = path.join("SKILL.md");
        let mut text = String::new();
        platform::read_regular(&file, true)?
            .take(1024 * 1024 + 1)
            .read_to_string(&mut text)?;
        let text = normalized(&text);
        let d = hash(&text);
        let only = files.iter().all(|(name, _, _, regular, file)| {
            *regular && *file && matches!(&**name, "SKILL.md" | ".DS_Store" | "Thumbs.db")
        });
        let name = path.file_name().and_then(|p| p.to_str()).unwrap_or("");
        class = if text == content {
            "current"
        } else if only && super::released(name, &d) {
            "released"
        } else if frontmatter_name(&text) == Some(name) {
            "edited"
        } else {
            "other"
        };
        digest = Some(d);
    }
    Ok(json!({"class":class,"entries":hash(&format!("{files:?}")),"skillDigest":digest}))
}

pub(super) fn observe(base: &Path, path: &Path, content: &str, shared: &Path) -> V {
    observe_checked(base, path, content, shared).unwrap_or_else(|_| json!({"class":"protected"}))
}

#[cfg(target_os = "linux")]
fn put(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let a = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let b = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    // Neither a replaced directory nor a new user file may be overwritten.
    if unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn put(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

pub(super) fn apply(
    home: &Path,
    base: &Path,
    op: &V,
    shared: &Path,
    content: &str,
) -> Result<Option<PathBuf>> {
    let path = Path::new(op.s("path"));
    let parent = path.parent().context("保存先を確認してください")?;
    folder(base, parent, true)?;
    let temp = parent.join(format!(".herdr-pod-stage-{}", uid()));
    let create_link = op["linkTarget"].is_string();
    let mut backup = None;
    let mut staged = false;
    let result = (|| -> Result<()> {
        if op["requires"].is_string() {
            ensure!(
                observe(base, shared, content, shared)["class"] == "current",
                "共通スキルを更新できなかったため見送ります"
            );
        }
        #[cfg(unix)]
        if create_link {
            std::os::unix::fs::symlink(shared, &temp)?;
            staged = true;
        }
        if !create_link {
            fs::create_dir(&temp)?;
            staged = true;
            let mut file = fs::File::create_new(temp.join("SKILL.md"))?;
            file.write_all(content.as_bytes())?;
            file.sync_all()?;
        }
        ensure!(
            observe_checked(base, path, content, shared)? == op["observed"],
            "配置先が変わりました"
        );
        if op["kind"] == "replace" {
            ensure!(
                signature(path)? == op["treeDigest"],
                "スキル内のファイルが変更されました"
            );
        }
        if op["observed"]["class"] != "missing" {
            let old = if op["kind"] == "replace" {
                let root = home.join(".agents/.herdr-pod-skill-backups").join(uid());
                folder(home, &root, true)?;
                root.join(path.file_name().context("配置先を確認してください")?)
            } else {
                parent.join(format!(".herdr-pod-old-{}", uid()))
            };
            put(path, &old).context("既存のスキルを退避できません。元の場所を維持します")?;
            backup = Some(old);
        }
        let swap = (|| -> Result<()> {
            folder(base, parent, false)?;
            if let Some(old) = &backup {
                let root = if op["kind"] == "replace" { home } else { base };
                let saved = observe_checked(root, old, content, shared)?;
                if op["kind"] == "replace" {
                    ensure!(
                        signature(old)? == op["treeDigest"],
                        "退避した内容が変更されました"
                    );
                }
                ensure!(
                    saved["entries"] == op["observed"]["entries"]
                        && saved["skillDigest"] == op["observed"]["skillDigest"],
                    "退避した内容が変更されました"
                );
            }
            put(&temp, path)?;
            Ok(())
        })();
        if let Err(err) = swap {
            if let Some(old) = &backup {
                folder(base, parent, false)?;
                put(old, path).with_context(|| format!("復元用の退避先　{}", old.display()))?;
            }
            return Err(err);
        }
        if op["kind"] == "update"
            && let Some(old) = &backup
        {
            // Remove known bytes only. Unexpected files stay in the recovery directory.
            if fs::read_to_string(old.join("SKILL.md"))
                .is_ok_and(|s| hash(&normalized(&s)) == op["observed"]["skillDigest"])
                && fs::remove_file(old.join("SKILL.md")).is_ok()
                && fs::remove_dir(old).is_ok()
            {
                backup = None;
            }
        }
        Ok(())
    })();
    if result.is_err() && staged && folder(base, parent, false).is_ok() {
        if !create_link {
            if temp.join("SKILL.md").is_file() {
                let _ = fs::remove_file(temp.join("SKILL.md"));
            }
            let _ = fs::remove_dir(&temp);
        } else if temp.is_symlink() {
            let _ = fs::remove_file(&temp);
        }
    }
    result?;
    Ok(backup)
}
