//! Each Bot has one skill-only plugin folder, outside the Bot's own home.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

fn safe_name(raw: &str) -> String {
    let mut out = String::new();
    let mut replacing = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
            replacing = false;
        } else if !replacing {
            out.push('-');
            replacing = true;
        }
    }
    if matches!(out.as_str(), "" | "." | "..") {
        "project".to_owned()
    } else {
        out
    }
}

pub(crate) fn linked_folder(db: &Store, b: &V) -> PathBuf {
    db.root.join("bot-linked-skills").join(safe_name(b.s("id")))
}

// Host setup in Pod changes the local project member itself (projects/host.rs).
// IDs retained as sources must resolve in this host's registry too.
pub(crate) fn effective_skill_ids(db: &Store, b: &V) -> Result<Vec<String>> {
    let prefs: V = serde_json::from_str(b.s("preferences"))?;
    let explicit = prefs["skillProjects"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .context("登録先を確認してください")
        })
        .collect::<Result<Vec<_>>>()?;
    if b.s("project").is_empty() {
        return Ok(explicit);
    }
    let spec = projects::get(db, b.s("project"))?;
    let sources = projects::source_members(db, &spec)?;
    let mut seen: BTreeSet<_> = explicit.iter().map(String::as_str).collect();
    let mut ids = vec![];
    for id in spec["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["path"].as_str())
        .chain(sources.iter().filter_map(V::as_str))
    {
        if !id.is_empty() && seen.insert(id) {
            ids.push(id.to_owned());
        }
    }
    ids.extend(explicit);
    Ok(ids)
}

pub(crate) fn linked_roots(db: &Store, b: &V) -> Result<Option<Vec<V>>> {
    let prefs: V = serde_json::from_str(b.s("preferences"))?;
    if b.s("project").is_empty() && !prefs["skillProjects"].is_array() {
        return Ok(None);
    }
    let mut dirs = vec![];
    for key in effective_skill_ids(db, b)? {
        if files::inaccessible_project(&key).is_some() {
            continue;
        }
        let Some(path) = skill_path(db, &key, &prefs["skillRegistrations"])? else {
            continue;
        };
        let raw = path
            .to_str()
            .context("プロジェクトの場所を確認してください")?;
        if files::inaccessible_project(raw).is_some() {
            continue;
        }
        ensure!(
            path.is_dir() && path.resolved()?.as_os_str() == path.as_os_str(),
            "スキルの読み込みを保留しました"
        );
        let dir = json!(path);
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    Ok(Some(dirs))
}

pub(super) type Rows = Vec<(PathBuf, Vec<V>)>;
fn scan(db: &Store, b: &V, dirs: &[V]) -> Result<(BTreeMap<String, PathBuf>, Rows)> {
    let mut rows = vec![];
    let project = projects::get(db, b.s("project"))?;
    let disabled = &project["config"]["disabledSkills"];
    let mut taken = BTreeSet::new();
    let mut wanted = BTreeMap::new();
    let mut visited = BTreeSet::new();
    for d in dirs {
        let root = Path::new(d.as_str().context("プロジェクトを確認してください")?);
        let mut skills = vec![];
        for skill in files::project_skills(root)?.1 {
            let path = PathBuf::from(skill.s("folder"));
            if disabled[skill.s("name")] == true || !visited.insert(path.clone()) {
                continue;
            }
            let base = safe_name(
                &path
                    .file_name()
                    .context("スキル名を確認してください")?
                    .to_string_lossy(),
            );
            let mut name = base.clone();
            let mut n = 2;
            while !taken.insert(name.to_ascii_lowercase()) {
                name = format!("{base}-{n}");
                n += 1;
            }
            wanted.insert(name, path);
            skills.push(skill);
        }
        if !skills.is_empty() {
            rows.push((root.to_owned(), skills));
        }
    }
    Ok((wanted, rows))
}

// Never follow a replacement of an ancestor of the managed destination.
fn real_directory(dir: &Path) -> Result<()> {
    match fs::create_dir(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    ensure!(
        dir.is_dir() && dir.resolved()? == dir,
        "スキルの保存先が違います"
    );
    Ok(())
}

fn unlink(db: &Store, path: PathBuf, target: PathBuf) -> Result<()> {
    ensure!(
        platform::link_target(&path)? == target,
        "スキルの参照先が変わりました"
    );
    platform::unlink_dir(&path)?;
    db.skill_edits.borrow_mut().push((path, target, false));
    Ok(())
}

fn sync(
    db: &Store,
    dir: &Path,
    links: &BTreeMap<String, PathBuf>,
    failures: &mut Vec<String>,
) -> Result<()> {
    real_directory(dir)?;
    let mut present = BTreeSet::new();
    for entry in fs::read_dir(dir)? {
        let file = entry?;
        let path = file.path();
        if !file.file_type()?.is_symlink() {
            continue;
        }
        let name = file.file_name();
        if let Some(target) = name.to_str().and_then(|s| links.get(s))
            && path.resolved().is_ok_and(|p| p == *target)
        {
            present.insert(name);
            continue;
        }
        if let Err(e) = platform::link_target(&path)
            .map_err(anyhow::Error::from)
            .and_then(|target| unlink(db, path.clone(), target))
        {
            failures.push(format!("{} {e}", path.display()));
        }
    }
    for (name, target) in links {
        if present.contains(std::ffi::OsStr::new(name)) {
            continue;
        }
        let path = dir.join(name);
        if cfg!(windows) && target.to_string_lossy().starts_with(r"\\") {
            failures.push(format!(
                "ネットワーク上のフォルダーはリンクできません {}",
                target.display()
            ));
            continue;
        }
        match platform::symlink(target, &path) {
            Ok(()) => db
                .skill_edits
                .borrow_mut()
                .push((path, target.clone(), true)),
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && path.is_symlink()
                    && path.resolved().is_ok_and(|p| p == *target) => {}
            Err(e) => failures.push(format!("{} {e}", path.display())),
        }
    }
    Ok(())
}

// Pre-separation Pod recorded only project subscriptions in this table.
// An individual link or a replacement put there by the owner is never removed.
fn migrate_home(db: &Store, b: &V, failures: &mut Vec<String>) -> Result<()> {
    let home = Path::new(b.s("home")).join("skills");
    for old in db.rows(
        "SELECT name,path FROM bot_skill_links WHERE bot=?",
        [b.s("id")],
    )? {
        let name = old.s("name");
        ensure!(
            Path::new(name).file_name() == Some(name.as_ref()) && home.resolved()? == home,
            "旧リンクの保存先を確認してください"
        );
        let dst = home.join(name);
        let target = PathBuf::from(old.s("path"));
        match platform::link_target(&dst) {
            Ok(p) if p == target => {
                if let Err(e) = unlink(db, dst, target) {
                    failures.push(format!("{name} {e}"));
                    continue;
                }
            }
            Err(e)
                if !matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
                ) && dst.is_symlink() =>
            {
                failures.push(format!("{name} {e}"));
                continue;
            }
            _ => {}
        }
        db.exec(
            "DELETE FROM bot_skill_links WHERE bot=? AND name=?",
            params![b["id"], name],
        )?;
    }
    Ok(())
}

// BEGIN IMMEDIATE is acquired before resolving subscriptions or scanning, across
// all Pod processes. Re-read the current revision inside it. Successful edits
// survive individual link failures, but a failed DB commit still rolls them back.
pub(super) fn relink(db: &Store, b: &V) -> Result<(Vec<String>, Rows)> {
    homes::check(b)?;
    let mut failures = vec![];
    let folder = linked_folder(db, b);
    let roots = linked_roots(db, b)?;
    let (links, rows) = scan(db, b, roots.as_deref().unwrap_or_default())?;
    real_directory(&db.root.join("bot-linked-skills"))?;
    real_directory(&folder)?;
    for parent in [&folder, &folder.join(".claude")] {
        if let Err(e) = (if parent == &folder {
            Ok(())
        } else {
            real_directory(parent)
        })
        .and_then(|()| sync(db, &parent.join("skills"), &links, &mut failures))
        {
            failures.push(format!("{} {e}", parent.display()));
        }
    }
    migrate_home(db, b, &mut failures)?;
    Ok((failures, rows))
}
