//! Never touch a UNC checkout just to learn whether its distro is running.
use super::*;

#[cfg(windows)]
pub(super) fn blocked(rest: &str) -> Option<&'static str> {
    use std::sync::Mutex;
    static LIST: Mutex<Option<(Instant, Option<Vec<V>>)>> = Mutex::new(None);
    let Ok(mut latest) = LIST.lock() else {
        return Some("wsl");
    };
    if latest
        .as_ref()
        .is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(15))
    {
        *latest = Some((Instant::now(), servers::list_wsl().ok()));
    }
    state(rest, latest.as_ref().and_then(|(_, rows)| rows.as_deref()))
}

fn state(rest: &str, rows: Option<&[V]>) -> Option<&'static str> {
    let mut parts = rest.split('/');
    let name = parts.next().unwrap_or_default();
    let Some(rows) = rows.filter(|_| !matches!(name, "" | "." | "..")) else {
        return Some("wsl");
    };
    if let Some(row) = rows.iter().find(|r| r.s("name").eq_ignore_ascii_case(name)) {
        return (!row.yes("running")).then_some("wsl");
    }
    // A successful list with no registration leaves no local route to the project.
    let drive = parts.next() == Some("mnt")
        && parts
            .next()
            .is_some_and(|p| p.len() == 1 && p.as_bytes()[0].is_ascii_alphabetic());
    Some(if drive { "drive" } else { "offline" })
}

#[test]
fn stopped_offline_and_recovery() {
    let path = "ubuntu/home/project";
    assert_eq!(state(path, None), Some("wsl"));
    let mut rows = [json!({"name":"Ubuntu","running":false})];
    assert_eq!(state(path, Some(&rows)), Some("wsl"));
    assert_eq!(state("gone/home/a", Some(&rows)), Some("offline"));
    assert_eq!(state("gone/mnt/c/a", Some(&rows)), Some("drive"));
    rows[0]["running"] = json!(true);
    assert_eq!(state(path, Some(&rows)), None);
}
