//! Bot-owned skills live in real direct children of home/skills.
//! Agent-specific folders may contain user material, including other links.
use super::*;

pub(crate) fn own_skill_folders(home: &Path) -> Vec<PathBuf> {
    declared_skills(&home.join("skills"), home, true)
        .into_iter()
        .map(|s| PathBuf::from(s.s("folder")))
        .collect()
}

fn real_dir(path: &Path) -> Result<()> {
    if !dir(path) {
        fs::create_dir(path)?;
        ensure!(dir(path), "スキルの保存先を確認してください");
    }
    Ok(())
}

// Compare the actual link text, even if its original target has gone away.
// Resolving through a chain could incorrectly claim a user's alias.
fn links_to(path: &Path, expected: &Path) -> bool {
    let Ok(raw) = platform::link_target(path) else {
        return false;
    };
    let Some(parent) = path.parent() else {
        return false;
    };
    let mut normalized = PathBuf::new();
    for part in parent.join(raw).components() {
        match part {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {}
            other => normalized.push(other),
        }
    }
    normalized == expected
        || cfg!(windows)
            && normalized
                .as_os_str()
                .eq_ignore_ascii_case(expected.as_os_str())
}

fn repair_folder(home: &Path, agent: &str, own: &[PathBuf]) -> Result<bool> {
    let source = home.join("skills");
    let parent = home.join(agent);
    real_dir(&parent)?;
    let target = parent.join("skills");
    if links_to(&target, &source) {
        return Ok(false);
    }
    if dir(&target) {
        let entries = fs::read_dir(&target)?.collect::<io::Result<Vec<_>>>()?;
        let can_move = entries
            .iter()
            .all(|e| links_to(&e.path(), &source.join(e.file_name())));
        for e in entries {
            let path = e.path();
            let original = source.join(e.file_name());
            if (can_move
                || original
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound))
                && links_to(&path, &original)
            {
                platform::unlink_dir(path)?;
            }
        }
        if can_move {
            fs::remove_dir(&target)?;
        }
    }
    if target
        .symlink_metadata()
        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    {
        if symlink(&source, &target).is_ok() {
            return Ok(true);
        }
        if links_to(&target, &source) {
            return Ok(false);
        }
        real_dir(&target)?;
    }
    if dir(&target) {
        for path in own {
            let dst = target.join(path.file_name().context("スキル名を確認してください")?);
            if let Err(e) = symlink(path, &dst)
                && e.kind() != io::ErrorKind::AlreadyExists
            {
                eprintln!("スキルをリンクできませんでした。{} {e}", dst.display());
            }
        }
    }
    Ok(false)
}

pub(crate) fn repair_own_links(_db: &Store, b: &V, _c: &V) -> Result<()> {
    homes::check(b)?;
    let home = Path::new(b.s("home"));
    real_dir(&home.join("skills"))?;
    let own = own_skill_folders(home);
    let claude = repair_folder(home, ".claude", &own);
    #[cfg(windows)]
    {
        real_dir(&home.join(".agents"))?;
        if managed_skills::has_ledger(&_db.conn, b)? {
            // watch() validates the ledger, recovers backups and refreshes copies.
            return claude.map(|_| ());
        }
    }
    let _created = repair_folder(home, ".agents", &own)?;
    #[cfg(windows)]
    if _created {
        managed_skills::remember_link(&_db.conn, home, b.s("id"))?;
    }
    claude.map(|_| ())
}
