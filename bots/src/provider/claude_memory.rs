//! Match Orca's bot-session policy at child launch. Never edit Claude settings.
use super::*;

const SWITCH: &str = "CLAUDE_CODE_DISABLE_AUTO_MEMORY";

pub(super) fn configure(cmd: &mut Command, cwd: &Path) {
    if env::var_os(SWITCH).is_some() {
        return;
    }
    let Some(config) = env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| platform::home().ok().map(|home| home.join(".claude")))
    else {
        return;
    };
    if !in_use(&config, cwd, &managed()) {
        cmd.env(SWITCH, "1");
    }
}

fn managed() -> PathBuf {
    let file = env::var("CLAUDE_CODE_MANAGED_SETTINGS_PATH").unwrap_or_default();
    let base = if !file.trim().is_empty() {
        let p = PathBuf::from(file.trim());
        if p.extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("json"))
        {
            return p;
        }
        p
    } else if cfg!(windows) {
        PathBuf::from(env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into()))
            .join("ClaudeCode")
    } else if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/ClaudeCode")
    } else {
        PathBuf::from("/etc/claude-code")
    };
    base.join("managed-settings.json")
}
fn opted_in(file: &Path) -> bool {
    let Ok(text) = fs::read_to_string(file) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<V>(text.trim_start_matches('\u{feff}')) else {
        return false;
    };
    v["autoMemoryEnabled"] == true || !v.s("autoMemoryDirectory").trim().is_empty()
}

fn git_pointer(dir: &Path, name: &str, prefix: &str) -> Option<PathBuf> {
    let file = dir.join(name);
    let meta = file.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 65536 {
        return None;
    }
    let raw = fs::read_to_string(file).ok()?;
    let path = raw.strip_prefix(prefix)?.trim();
    if path.is_empty() {
        return None;
    }
    dir.join(path).resolved().ok()
}

fn main_checkout(dir: &Path) -> Option<PathBuf> {
    let admin = git_pointer(dir, ".git", "gitdir:")?;
    let common = git_pointer(&admin, "commondir", "")?;
    // Accept a worktree pointer only when Git's reverse pointer agrees.
    if dir.starts_with(&admin)
        || admin.parent()? != common.join("worktrees").resolved().ok()?
        || !common.join("HEAD").is_file()
        || !common.join("objects").is_dir()
        || git_pointer(&admin, "gitdir", "")? != dir.join(".git")
    {
        return None;
    }
    if common.ends_with(".git") {
        Some(common.parent()?.to_owned())
    } else {
        Some(common)
    }
}

fn project_root(cwd: &Path) -> PathBuf {
    let cwd = cwd.resolved().unwrap_or_else(|_| cwd.to_owned());
    for dir in cwd.ancestors() {
        let marker = dir.join(".git");
        if marker.is_dir() {
            return dir.to_owned();
        }
        if marker.is_file() {
            return main_checkout(dir).unwrap_or_else(|| dir.to_owned());
        }
    }
    cwd
}

fn buckets(root: &str) -> Vec<String> {
    let mut names = vec![];
    add_buckets(&mut names, root);
    if !root.is_ascii()
        && let Some(nfc) = platform::nfc(root)
        && nfc != root
    {
        add_buckets(&mut names, &nfc);
    }
    names
}

fn add_buckets(names: &mut Vec<String>, root: &str) {
    // Claude counts UTF-16 code units, including two dashes for a surrogate pair.
    let encoded: String = root
        .encode_utf16()
        .map(|n| match u8::try_from(n) {
            Ok(b) if b.is_ascii_alphanumeric() => b as char,
            _ => '-',
        })
        .collect();
    if encoded.len() > 200 {
        let native = root.replace('/', std::path::MAIN_SEPARATOR_STR);
        for path in [root, native.as_str()] {
            let mut hash = path
                .encode_utf16()
                .fold(0i32, |a, n| a.wrapping_mul(31).wrapping_add(i32::from(n)))
                .unsigned_abs();
            let mut tail = String::new();
            loop {
                tail.insert(0, char::from_digit(hash % 36, 36).unwrap());
                hash /= 36;
                if hash == 0 {
                    break;
                }
            }
            names.push(format!("{}-{tail}", &encoded[..200]));
            if root == native {
                break;
            }
        }
    }
    if !names.contains(&encoded) {
        names.push(encoded);
    }
}

fn notes(dir: &Path) -> bool {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().ends_with(".md"))
}
fn subagents(dir: &Path) -> bool {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| notes(&e.path()))
}
fn in_use(config: &Path, cwd: &Path, managed: &Path) -> bool {
    let root = project_root(cwd);
    let mut dirs = vec![cwd.join(".claude")];
    if root != cwd {
        dirs.push(root.join(".claude"));
    }
    opted_in(managed)
        || std::iter::once(config)
            .chain(dirs.iter().map(PathBuf::as_path))
            .any(|dir| {
                ["settings.json", "settings.local.json"]
                    .iter()
                    .any(|file| opted_in(&dir.join(file)))
            })
        || buckets(&root.to_string_lossy())
            .iter()
            .any(|p| notes(&config.join("projects").join(p).join("memory")))
        || subagents(&config.join("agent-memory"))
        || dirs
            .iter()
            .any(|d| subagents(&d.join("agent-memory")) || subagents(&d.join("agent-memory-local")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn composed_project_aliases() {
        // v1.4.323 claudeProjectBuckets keeps both the original and NFC names.
        let root = "/tmp/か\u{3099}";
        let names = buckets(root);
        assert!(names.iter().any(|s| s == "-tmp---"));
        if cfg!(not(windows)) && platform::nfc(root).is_none() {
            return;
        }
        assert_eq!(platform::nfc(root).as_deref(), Some("/tmp/が"));
        assert!(names.iter().any(|s| s == "-tmp--"));
        let name = format!("/{}Cafe\u{301}", "a".repeat(200));
        let names = buckets(&name);
        for suffix in ["Cafe-", "Caf-", "-c3qlpn", "-8rw6ls"] {
            assert!(names.iter().any(|s| s.ends_with(suffix)), "{suffix}");
        }
    }

    #[test]
    fn linked_checkout_and_project_notes() {
        let temp = env::temp_dir().join(uid());
        let main = temp.join("main");
        let tree = temp.join("working");
        let cwd = tree.join("nested");
        let config = temp.join("config");
        let managed = temp.join("managed.json");
        let git = main.join(".git");
        let admin = git.join("worktrees/working");
        for dir in [&admin, &cwd, &git.join("objects")] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(tree.join(".git"), "gitdir: ../main/.git/worktrees/working").unwrap();
        fs::write(admin.join("commondir"), "../..").unwrap();
        assert_eq!(project_root(&cwd), tree.resolved().unwrap());
        fs::write(admin.join("gitdir"), "../../../../working/.git").unwrap();
        let main = main.resolved().unwrap();
        assert_eq!(project_root(&cwd), main);
        assert_eq!(buckets("C:\\A .あ🦀"), ["C--A-----"]);
        let bucket = buckets(&main.to_string_lossy());
        let notes = config.join("projects").join(&bucket[0]).join("memory");
        fs::create_dir_all(&notes).unwrap();
        let check = || in_use(&config, &cwd, &managed);
        assert!(!check());
        fs::write(&managed, r#"{"autoMemoryEnabled":true}"#).unwrap();
        assert!(check());
        fs::write(&managed, r#"{"autoMemoryEnabled":false}"#).unwrap();
        assert!(!check());
        fs::write(notes.join("MEMORY.md"), "note").unwrap();
        assert!(check());
        fs::remove_dir_all(temp).unwrap();
    }
}
