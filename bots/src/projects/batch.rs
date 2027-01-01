//! Orca W009: addLocalPathsForGeneration. Each folder commits independently.
//! The picker and the editor's navigation generation are outside this module.
use super::*;

// Return after each selection so a stale window cannot register the next one.
// Only counts cross calls. No project or file is authorized by the cursor.
pub fn step(db: &Store, p: &V) -> Result<V> {
    offers::owner(p)?;
    rooms::verify_origin(db, p)?;
    let total = p.n("total");
    let index = p.n("index");
    let mut skipped = p.n("skipped");
    ensure!(
        total > 1 && (0..total).contains(&index) && (0..=index).contains(&skipped),
        "複数のフォルダーを選んでください。"
    );
    let mut completed = index - skipped;
    let mut first = None;
    let mut failure = None;
    match add_one(db, p, &p["folder"]) {
        Ok(Some(result)) => {
            if completed == 0 {
                first = Some(result)
            }
            completed += 1;
        }
        Ok(None) => skipped += 1,
        Err(e) => failure = Some(format!("{e:#}")),
    }
    let status = if failure.is_none() && index + 1 < total {
        "next"
    } else if completed > 0 {
        "completed"
    } else {
        "unsettled"
    };
    Ok(json!({"status":status,"first":first,"skipped":skipped,
        "completed":completed,"failure":failure}))
}

fn add_one(db: &Store, origin: &V, entry: &V) -> Result<Option<V>> {
    let root = path(entry.field("root", 4096)?)?;
    if !admission::is_git(&root) {
        // Never offer nested imports or "open as folder" during a batch.
        return Ok(None);
    }
    let mut request = json!({
        "root":root,
        "expectedRoot":origin["expectedRoot"],
        "expectedEnvironment":origin["expectedEnvironment"],
        "revision":entry["revision"]
    });
    if let Some(id) = entry.get("expectedProject") {
        request["expectedProject"] = id.clone();
    }
    let result = db.call("project.register", &request)?;
    // A transient worktree listing failure must not undo a persisted repo.
    let _ = workers::git(&root, &["worktree", "list", "--porcelain"]);
    Ok(Some(result))
}

// Query a drive letter only. In particular a dropped path must never be
// passed to a shell, and resolving a mapped share must not launch a distro.
#[cfg(windows)]
fn mapped_drive(letter: u8) -> Option<String> {
    #[link(name = "mpr")]
    unsafe extern "system" {
        fn WNetGetConnectionW(drive: *const u16, target: *mut u16, length: *mut u32) -> u32;
    }
    let drive = [letter as u16, b':' as u16, 0];
    let mut out = vec![0u16; 32768];
    let mut len = out.len() as u32;
    if unsafe { WNetGetConnectionW(drive.as_ptr(), out.as_mut_ptr(), &mut len) } != 0 {
        return None;
    }
    let end = out.iter().position(|c| *c == 0)?;
    String::from_utf16(&out[..end]).ok()
}

#[cfg(any(windows, test))]
fn wsl_folder(
    path: &str,
    mapped: &mut impl FnMut(u8) -> Option<String>,
) -> Option<(String, String)> {
    let mut path = path.replace('\\', "/");
    if let [letter, b':', b'/', ..] = path.as_bytes()
        && letter.is_ascii_alphabetic()
    {
        let share = mapped(letter.to_ascii_uppercase())?;
        path = format!(
            "{}{}",
            share.replace('\\', "/").trim_end_matches('/'),
            &path[2..]
        );
    }
    let mut parts = path
        .strip_prefix("//")?
        .split('/')
        .filter(|p| !p.is_empty());
    let mut server = parts.next()?;
    if matches!(server, "?" | ".") && parts.next()?.eq_ignore_ascii_case("UNC") {
        server = parts.next()?;
    }
    if !server.eq_ignore_ascii_case("wsl$") && !server.eq_ignore_ascii_case("wsl.localhost") {
        return None;
    }
    let distro = parts.next()?;
    if distro == "." || distro == ".." || distro.contains([':', '\0']) {
        return None;
    }
    let mut linux = Vec::new();
    for p in parts {
        match p {
            "." => (),
            ".." => {
                linux.pop()?;
            }
            name => linux.push(name),
        }
    }
    Some((distro.into(), format!("/{}", linux.join("/"))))
}

#[cfg(any(windows, test))]
fn folder_choices(
    paths: &[String],
    saved: &[String],
    mut mapped: impl FnMut(u8) -> Option<String>,
) -> Vec<V> {
    let mut drives = std::collections::HashMap::new();
    let mut resolve = |letter| {
        drives
            .entry(letter)
            .or_insert_with(|| mapped(letter))
            .clone()
    };
    let existing: Vec<_> = saved.iter().map(|p| wsl_folder(p, &mut resolve)).collect();
    paths
        .iter()
        .map(|path| {
            let subject = wsl_folder(path, &mut resolve);
            let equal = |i: usize| match (&subject, &existing[i]) {
                (Some((d, p)), Some((d2, p2))) => d.eq_ignore_ascii_case(d2) && p == p2,
                (None, None) => saved[i]
                    .replace('\\', "/")
                    .trim_end_matches('/')
                    .eq_ignore_ascii_case(path.replace('\\', "/").trim_end_matches('/')),
                _ => false,
            };
            if let Some(index) = (0..saved.len()).find(|i| equal(*i)) {
                return json!({"path":path,"saved":saved[index]});
            }
            if let Some((distro, linux)) = subject {
                let mut parts = linux.split('/').skip(1);
                let drive = parts.next().is_some_and(|s| s.eq_ignore_ascii_case("mnt"))
                    && parts
                        .next()
                        .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_alphabetic());
                if !drive {
                    return json!({"path":path,"distro":distro,"linux":linux});
                }
            }
            json!({"path":path})
        })
        .collect()
}

#[test]
fn folder_targets_keep_local_projects_and_windows_mounts() {
    let paths = [
        r"\\?\UNC\wsl$\Ubuntu\home\P",
        r"\\wsl.localhost\UBUNTU\home\p",
        r"\\.\UNC\WSL$\ubuntu\mnt\C\Repo",
        r"X:\nested",
        r"Y:\data",
        r"C:\new",
    ]
    .map(String::from);
    let rows = folder_choices(
        &paths,
        &[r"\\wsl.localhost\ubuntu\home\P".into()],
        |drive| (drive == b'X').then(|| r"\\wsl$\Second\home".into()),
    );
    assert!(rows[0]["saved"].is_string());
    assert_eq!(rows[1]["linux"], "/home/p");
    assert!(rows[2]["distro"].is_null());
    assert_eq!(rows[3]["distro"], "Second");
    assert_eq!(rows[3]["linux"], "/home/nested");
    assert!(rows[4]["distro"].is_null() && rows[5]["distro"].is_null());
}

#[cfg(any(windows, test))]
pub(super) fn locations(db: &Store, p: &V) -> Result<V> {
    offers::owner(p)?;
    let paths: Vec<String> = serde_json::from_value(p["selectedFolders"].clone())?;
    ensure!(
        (1..=256).contains(&paths.len()) && paths.iter().all(|path| text(path, 4096).is_ok()),
        "選択するフォルダーは256件までです。"
    );
    let roots = db
        .rows("SELECT root FROM pod_projects", [])?
        .into_iter()
        .map(|row| row.s("root").to_owned())
        .collect::<Vec<_>>();
    #[cfg(not(windows))]
    let mapped_drive = |_: u8| None;
    let mut rows = folder_choices(&paths, &roots, mapped_drive);
    if rows.iter().any(|row| row["distro"].is_string()) {
        let targets = servers::registered_wsl(db)?;
        for row in &mut rows {
            if let Some(distro) = row["distro"].as_str() {
                let hits = targets
                    .iter()
                    .filter(|m| m.s("distro").eq_ignore_ascii_case(distro))
                    .collect::<Vec<_>>();
                if let [target] = hits.as_slice() {
                    row["target"] = (*target).clone();
                }
            }
        }
    }
    Ok(json!(rows))
}
