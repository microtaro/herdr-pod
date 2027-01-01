//! Only a listening desktop may receive a short-lived navigation request.
//! Reuse the existing one-shot ui.open receipt and its stale-selection rules.
use super::*;

pub(crate) fn method(op: &str) -> bool {
    matches!(
        op,
        "worktree.ps"
            | "worktree.list"
            | "worktree.activate"
            | "worktree.rm"
            | "workspace.cleanup.preview"
            | "workspace.cleanup.report"
    )
}
pub(crate) fn changes(op: &str) -> bool {
    matches!(op, "worktree.rm" | "worktree.activate")
}

pub(crate) fn owner(db: &Store, op: &str, p: &V, claim: Option<&str>) -> Result<V> {
    ensure!(claim.is_none(), "作業場所の管理は所有者が行ってください");
    if changes(op) {
        p.field("expectedRoot", 32768)?;
        p.field("expectedEnvironment", 128)?;
    }
    places_cli::owner(db, op, p)
}

pub(crate) fn listening(db: &Store) -> Result<fs::File> {
    let lease = runtime::launch_file(&db.root, "worktree-ui")?;
    lease.lock_shared()?;
    Ok(lease)
}

pub(crate) fn request(db: &Store, chat: &str) -> Result<V> {
    let Ok(lease) = runtime::launch_file(&db.root, "worktree-ui") else {
        return Ok(json!({"hostWindow":"unavailable"}));
    };
    match lease.try_lock() {
        Ok(()) => return Ok(json!({"hostWindow":"none"})),
        Err(fs::TryLockError::Error(_)) => return Ok(json!({"hostWindow":"unavailable"})),
        Err(fs::TryLockError::WouldBlock) => (),
    }
    db.tx(true,||{
        ensure!(db.has("SELECT 1 FROM chats c JOIN bots b ON c.bot=b.id WHERE c.id=? AND c.closed=0 AND b.archived=0",[chat])?,
            "開ける会話を選択してください");
        chats::offer_navigation(db,chat,true)
    })?;
    Ok(json!({"hostWindow":if db.signal().is_ok(){"requested"}else{"unavailable"}}))
}

#[cfg(test)]
#[test]
fn a_request_is_not_a_claim() -> Result<()> {
    let root = env::temp_dir().join(uid());
    let db = Store::open(&root)?;
    let chat = db.call("bot.save", &json!({"name":"Switch"}))?["chat"].clone();
    let id = chat.as_str().unwrap();
    assert_eq!(request(&db, id)?["hostWindow"], "none");
    let window = listening(&db)?;
    assert_eq!(request(&db, id)?["hostWindow"], "requested");
    let ticket: V = serde_json::from_str(
        db.one("SELECT value FROM settings WHERE name='ui.open'", [])?
            .s("value"),
    )?;
    assert_eq!(ticket["chat"], chat);
    assert!(ticket.yes("worktree"));
    assert!(chats::claim_open(&db, &ticket)?.yes("claimed"));
    assert!(!chats::claim_open(&db, &ticket)?.yes("claimed"));
    drop(window);
    assert_eq!(request(&db, id)?["hostWindow"], "none");
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}
