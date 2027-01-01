//! Per-owner-turn Git checkpoints. Do not alter HEAD or the real index.
use super::*;
mod git;
mod restore;
use git::Repo;
pub(crate) use restore::Restore;

fn reference(chat: &str, mid: i64) -> String {
    format!(
        "refs/herdr-pod/checkpoints/{}/turn-{}",
        &hash(chat)[..24],
        &hash(&mid.to_string())[..20]
    )
}
fn key(chat: &str, mid: i64) -> String {
    format!("rewind.checkpoint/{chat}/{mid}")
}
fn save(db: &Store, row: &V) -> Result<()> {
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
        params![key(row.s("chat"), row.n("mid")), row.to_string()],
    )?;
    Ok(())
}
fn load(db: &Store, chat: &str, mid: i64) -> Result<V> {
    Ok(serde_json::from_str(
        db.one("SELECT value FROM settings WHERE name=?", [key(chat, mid)])?
            .s("value"),
    )?)
}
fn workspace_clock(repo: &Repo) -> Option<u64> {
    if platform::directory_identity(&repo.root).ok()?.0
        != platform::directory_identity(&repo.git).ok()?.0
    {
        return None;
    }
    let file = repo.git.join(format!("pod-clock-{}", uid()));
    let clock = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)
        .ok()?;
    let time = clock.metadata().and_then(|m| m.modified());
    drop(clock);
    let _ = fs::remove_file(file);
    time.ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis()
        .try_into()
        .ok()
}
fn rows(db: &Store, chat: &str) -> Result<Vec<V>> {
    db.rows("SELECT name,value FROM settings WHERE name LIKE 'rewind.checkpoint/%' AND json_extract(value,'$.chat')=?
        ORDER BY json_extract(value,'$.mid') DESC",[chat])?.into_iter()
        .map(|r| Ok(serde_json::from_str(r.s("value"))?)).collect()
}
fn prune(db: &Store, chat: &str) -> Result<()> {
    let mut ready = 0;
    let end = Instant::now() + Duration::from_secs(15);
    for (i, row) in rows(db, chat)?.iter().enumerate() {
        if row["status"] == "ready" {
            ready += 1;
        }
        if i < 50 && (row["status"] != "ready" || ready <= 30) {
            continue;
        }
        let mid = row.n("mid");
        if row["status"] == "ready" {
            let repo = Repo::open(Path::new(row.s("cwd")), end)?;
            ensure!(row["identity"] == repo.identity, "作業先が移動しました");
            repo.call(
                &[
                    "update-ref",
                    "-d",
                    &reference(chat, mid),
                    git::oid(row.s("commit"))?,
                ],
                &[],
            )?;
        }
        db.exec("DELETE FROM settings WHERE name=?", [key(chat, mid)])?;
    }
    Ok(())
}

// A missing or failed checkpoint disables just the file option. It cannot
// replace a previously captured baseline if a queued delivery is retried.
pub(crate) fn capture(db: &Store, c: &V, m: &V) -> Result<()> {
    let chat = c.s("id");
    let mid = m.n("id");
    let cwd = Path::new(c.s("cwd"));
    if m["role"] != "owner"
        || !m.s("purpose").is_empty()
        || !c["room"].is_null()
        || !matches!(c.s("kind"), "home" | "chat")
        || mid <= 0
        || m["chat"] != chat
    {
        return Ok(());
    }
    if c["permission_choice"] == "read"
        || db.bot(c.s("bot"))?["permission"] == "read"
        || m["interaction_permission"] == "read"
    {
        return Ok(());
    }
    if db.has("SELECT 1 FROM settings WHERE name=?", [key(chat, mid)])? {
        return Ok(());
    }
    let history = rows(db, chat)?;
    if history.len() >= 60 {
        return Ok(());
    }
    if history.len() >= 2
        && history[..2]
            .iter()
            .all(|r| r.yes("timeout") && r.n("capturedAt") > now() - 300_000)
    {
        return Ok(());
    }
    let mut row = json!({"chat":chat,"mid":mid,"cwd":cwd,"agent":c["agent"],"capturedAt":now(),"status":"capturing"});
    if !cwd.join(".git").exists() {
        row["status"] = json!("missing");
        save(db, &row)?;
    } else {
        let result = (|| -> Result<()> {
            let repo = Repo::open(cwd, Instant::now() + Duration::from_secs(5))?;
            ensure!(
                !db.root.starts_with(&repo.root),
                "データベースを含む作業先は復元できません"
            );
            ensure!(
                !repo.git.join("herdr-pod-rewind").exists(),
                "未完了の復元があります"
            );
            row["identity"] = repo.identity.clone();
            row["workspaceClockMs"] = json!(workspace_clock(&repo));
            save(db, &row)?;
            let previous = history.iter().find(|prev| {
                prev["status"] == "ready"
                    && prev["cwd"] == row["cwd"]
                    && prev["identity"] == row["identity"]
                    && prev["agent"] == row["agent"]
            });
            let (id, signature, copied) = repo.commit(&reference(chat, mid), previous)?;
            row["commit"] = json!(id);
            row["signature"] = json!(signature);
            row["copied"] = json!(copied);
            row["status"] = json!("ready");
            Ok(())
        })();
        if let Err(e) = result {
            row["status"] = json!("error");
            row["timeout"] = json!(e.to_string().contains("checkpoint timeout"));
            row["reason"] = json!(cut(&e.to_string(), 200));
        }
        save(db, &row)?;
    }
    if history.len() >= 30 {
        prune(db, chat)?;
    }
    Ok(())
}

fn check(db: &Store, c: &V, mid: i64, end: Instant) -> Result<(Repo, V)> {
    ensure!(
        c["permission_choice"] != "read" && db.bot(c.s("bot"))?["permission"] != "read",
        "読み取り専用の会話では作業先を復元できません"
    );
    let row = load(db, c.s("id"), mid)?;
    ensure!(
        row["status"] == "ready"
            && row["chat"] == c["id"]
            && row["mid"] == mid
            && row["cwd"] == c["cwd"]
            && row["agent"] == c["agent"],
        "この発言の作業ファイルを復元できません"
    );
    let repo = Repo::open(Path::new(c.s("cwd")), end)?;
    ensure!(
        repo.identity == row["identity"] && !db.root.starts_with(&repo.root),
        "作業先が移動しました"
    );
    ensure!(
        !repo.git.join("herdr-pod-rewind").exists(),
        "前の復元の退避先を確認してください"
    );
    for other in db.rows("SELECT DISTINCT cwd FROM chats c WHERE id<>? AND (EXISTS (SELECT 1 FROM messages m WHERE m.chat=c.id AND m.delivery IN ('running','queued','held')) OR EXISTS(SELECT 1 FROM dispatches d WHERE (d.worker=c.id OR d.parent=c.id) AND d.state IN ('running','waiting')))",[c.s("id")])?{
        let dir=Path::new(other.s("cwd"));
        let actual=dir.resolved().unwrap_or_else(|_|dir.to_path_buf());
        ensure!(!actual.starts_with(&repo.root)&&!repo.root.starts_with(&actual),"同じ作業先を使用中の会話があります");
    }
    let commit = repo.line(&["rev-parse", "--verify", &reference(c.s("id"), mid)])?;
    ensure!(
        row["commit"] == git::oid(&commit)?,
        "復元元が変更されました"
    );
    Ok((repo, row))
}
pub(crate) fn available(db: &Store, c: &V, mid: i64) -> Option<String> {
    let (_, row) = check(db, c, mid, Instant::now() + Duration::from_secs(5)).ok()?;
    Some(hash(&row.to_string()))
}
pub(crate) fn restore(db: &Store, c: &V, mid: i64, token: &str) -> Result<Restore> {
    ensure!(
        !db.conn.is_autocommit(),
        "復元のために作業先を確保してください"
    );
    let (repo, row) = check(db, c, mid, Instant::now() + Duration::from_secs(30))?;
    ensure!(
        token == hash(&row.to_string()),
        "復元元の確認をやり直してください"
    );
    restore::begin(&repo, &row, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Sandbox(PathBuf);
    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn capture_and_rewind() -> Result<()> {
        let sandbox = Sandbox(env::temp_dir().join(format!("pod-checkpoint-{}", uid())));
        let root = sandbox.0.join("project");
        fs::create_dir_all(&root)?;
        let db = Store::open(&sandbox.0.join("pod"))?;
        let bot = db.call("bot.save", &json!({"name":"確認"}))?;
        let mut c = db.chat(bot.s("chat"))?;
        c["cwd"] = json!(root);
        let m = json!({"id":31,"chat":c["id"],"role":"owner"});
        let git = |args: &[&str]| workers::git(&root, args);
        git(&["init", "-q"])?;
        let a = root.join("a.txt");
        let b = root.join("b.dat");
        fs::write(&a, "base")?;
        fs::write(&b, [0, 255, 0, 13, 10])?;
        git(&["add", "."])?;
        git(&[
            "-c",
            "user.email=test@localhost",
            "-c",
            "user.name=fixture",
            "commit",
            "-qm",
            "base",
        ])?;
        let head = git(&["rev-parse", "HEAD"])?;
        fs::write(&a, "staged before")?;
        git(&["add", "a.txt"])?;
        fs::write(&a, "unstaged before")?;
        fs::write(root.join("私用.txt"), "prior")?;
        let index = fs::read(root.join(".git/index"))?;
        capture(&db, &c, &m)?;
        let row = load(&db, c.s("id"), 31)?;
        ensure!(row["status"] == "ready", "{row}");
        assert_eq!(fs::read(root.join(".git/index"))?, index);
        let token = available(&db, &c, 31).unwrap();
        let mut other = m.clone();
        other["id"] = json!(32);
        capture(&db, &c, &other)?;
        let next = load(&db, c.s("id"), 32)?;
        assert!(next.yes("copied"), "{next}");
        assert_eq!(next["commit"], row["commit"]);
        other["id"] = json!(33);
        fs::write(&a, "unstaged BEFORE")?;
        capture(&db, &c, &other)?;
        let changed = load(&db, c.s("id"), 33)?;
        assert_eq!(changed["status"], "ready");
        assert_ne!(changed["commit"], row["commit"]);
        assert!(!changed.yes("copied"));
        thread::sleep(Duration::from_millis(12));
        fs::write(&a, "after")?;
        fs::remove_file(&b)?;
        fs::write(root.join(".gitignore"), "hidden.tmp\n")?;
        fs::write(root.join("hidden.tmp"), "temp")?;
        fs::write(root.join("added"), "new")?;
        let old = root.join("preserve");
        fs::write(&old, "keep")?;
        fs::File::open(&old)?.set_modified(UNIX_EPOCH + Duration::from_secs(900000000))?;
        capture(&db, &c, &m)?;
        assert_eq!(available(&db, &c, 31).unwrap(), token);
        let (repo, row) = check(&db, &c, 31, Instant::now() + Duration::from_secs(10))?;
        assert!(restore::begin(&repo, &row, Some(1)).is_err());
        assert_eq!(fs::read(&a)?, b"after");
        assert!(!b.exists());
        assert!(root.join("added").exists());
        assert!(!repo.git.join("herdr-pod-rewind").exists());
        fs::write(repo.git.join("index.lock"), "busy")?;
        assert!(available(&db, &c, 31).is_some());
        fs::remove_file(repo.git.join("index.lock"))?;
        let second = db.call("bot.save", &json!({"name":"試験2"}))?;
        db.exec(
            "UPDATE chats SET cwd=? WHERE id=?",
            params![root, second["chat"]],
        )?;
        let mid = db.add(second.s("chat"), "owner", "busy", true, &json!({}))?;
        assert!(available(&db, &c, 31).is_none());
        db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [mid])?;
        db.tx(true, || {
            assert!(restore(&db, &c, 31, "wrong").is_err());
            let guard = restore(&db, &c, 31, &token)?;
            assert!(guard.kept);
            assert_eq!(fs::read(&a)?, b"unstaged before");
            assert_eq!(fs::read(&b)?, [0, 255, 0, 13, 10]);
            assert!(!root.join("added").exists());
            assert!(!root.join("hidden.tmp").exists());
            assert_eq!(fs::read(&old)?, b"keep");
            assert_eq!(fs::read(root.join("私用.txt"))?, b"prior");
            guard.commit();
            Ok(())
        })?;
        assert_eq!(fs::read(root.join(".git/index"))?, index);
        assert_eq!(git(&["rev-parse", "HEAD"])?, head);
        fs::write(&a, b"uncommitted before swap")?;
        let mut recovery = restore::begin(&repo, &row, None)?;
        let moved = sandbox.0.join("moved");
        fs::rename(&root, &moved)?;
        fs::create_dir(&root)?;
        fs::write(&a, b"unrelated")?;
        assert!(recovery.rollback().is_err());
        assert_eq!(fs::read(&a)?, b"unrelated");
        assert!(moved.join(".git/herdr-pod-rewind/paths.jsonl").is_file());
        fs::remove_file(&a)?;
        fs::remove_dir(&root)?;
        fs::rename(&moved, &root)?;
        recovery.rollback()?;
        assert_eq!(fs::read(&a)?, b"uncommitted before swap");
        git(&["update-ref", "-d", &reference(c.s("id"), 31)])?;
        assert!(available(&db, &c, 31).is_none());
        Ok(())
    }
}

// The journal can survive the Rust process. SQLite has either committed the
// transcript and its result together or neither. Never replay file mutations.
// Keep the original bytes as evidence when the outcome could be partial.
pub(crate) fn recover(db: &Store, c: &V) -> Result<()> {
    use std::io::{BufRead, BufReader, Read};
    let root = Path::new(c.s("cwd"));
    let git = root.join(".git");
    if !root.is_absolute() || !git.exists() {
        return Ok(());
    }
    let marker = "herdr-pod-rewind";
    if git.is_dir() && !git.join(marker).exists() {
        return Ok(());
    }
    // A worktree has a .git file, not a directory. Do not launch Git or
    // block a normal message on a stale link without a recovery journal.
    if !git.is_dir() {
        if !git.is_file() || git.is_symlink() {
            return Ok(());
        }
        let mut bytes = Vec::new();
        platform::read_regular(&git, true)?
            .take(16385)
            .read_to_end(&mut bytes)?;
        let Some(pointer) = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|s| s.trim_end_matches(['\r', '\n']).strip_prefix("gitdir: "))
        else {
            return Ok(());
        };
        if pointer.is_empty()
            || pointer.len() > 16384
            || pointer.contains(['\n', '\r', '\0'])
            || !root.join(pointer).join(marker).is_dir()
        {
            return Ok(());
        }
    }
    let repo = Repo::open(root, Instant::now() + Duration::from_secs(5))?;
    let journal = repo.git.join(marker);
    if !journal.exists() {
        return Ok(());
    }
    let recovered = db.tx(true, || -> Result<_> {
        if !journal.try_exists()? {
            return Ok(None);
        }
        ensure!(
            !journal.is_symlink() && journal.resolved()? == journal,
            "復元の退避先が変更されました"
        );
        let file = platform::read_regular(&journal.join("paths.jsonl"), true)?;
        let mut header = String::new();
        BufReader::new(file.take(65536)).read_line(&mut header)?;
        let record: V = serde_json::from_str(&header)?;
        let checkpoint = &record["checkpoint"];
        let chat = checkpoint.field("chat", 128)?;
        let mid = checkpoint["mid"]
            .as_i64()
            .context("復元対象を確認できません")?;
        let identity = platform::directory_identity(&journal)?;
        ensure!(
            record["operation"] == "prepared"
                && record["journal"] == json!(identity)
                && repo.identity == checkpoint["identity"]
                && load(db, chat, mid)? == *checkpoint,
            "復元中に作業先が変更されました。退避先を確認してください"
        );
        let result = format!("rewind.result/{chat}/{mid}");
        let completed = db.has(
            "SELECT 1 FROM settings WHERE name=? AND json_extract(value,'$.filesRestored')=1
            AND json_extract(value,'$.fileCheckpoint')=?",
            params![result, hash(&checkpoint.to_string())],
        )?;
        let saved = repo
            .git
            .join(format!("herdr-pod-recovered-{}", hash(&header)));
        if !completed {
            db.exec(
                "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
                params![
                    result,
                    json!({"filesRestored":false,"interrupted":true,"backup":saved,"at":now()})
                ],
            )?;
        }
        ensure!(
            platform::directory_identity(&journal)? == identity && !saved.try_exists()?,
            "退避先が変更されました"
        );
        // The journal is private Git metadata. Preserve it, never edit the
        // user's checkout during recovery, even when rollback was interrupted.
        Ok(Some((saved, completed, identity)))
    })?;
    let Some((path, completed, identity)) = recovered else {
        return Ok(());
    };
    // Commit the receipt first. A failed commit must leave the original
    // journal discoverable. Serialize the final move against other callers.
    db.tx(true, || -> Result<()> {
        if !journal.try_exists()? && platform::directory_identity(&path)? == identity {
            return Ok(());
        }
        ensure!(
            !journal.is_symlink()
                && platform::directory_identity(&journal)? == identity
                && !path.try_exists()?,
            "退避先が変更されました"
        );
        fs::rename(&journal, &path)?;
        Ok(())
    })?;
    if !completed {
        bail!(
            "前回の巻き戻し中に切断されました。会話は未確定です。作業ファイルと退避先 {} を確認してください。自動で再適用はしません。",
            path.display()
        );
    }
    Ok(())
}

#[test]
fn recover_never_replays_disk_edits() -> Result<()> {
    let dir = env::temp_dir().join(format!("pod-recover-{}", uid()));
    let root = dir.join("repo");
    fs::create_dir_all(&root)?;
    workers::git(&root, &["init", "-q"])?;
    let db = Store::open(&dir.join("data"))?;
    let bot = db.call("bot.save", &json!({"name":"test","permission":"ask"}))?;
    let mut c = db.chat(bot.s("chat"))?;
    let broken = dir.join("broken");
    fs::create_dir_all(&broken)?;
    c["cwd"] = json!(broken);
    for contents in ["damaged", "gitdir: missing\n", "gitdir: ../repo/.git\n"] {
        fs::write(broken.join(".git"), contents)?;
        recover(&db, &c)?;
    }
    c["cwd"] = json!(root);
    let repo = Repo::open(&root, Instant::now() + Duration::from_secs(20))?;
    let file = root.join("user.txt");
    let lock = repo.git.join("index.lock");
    fs::write(&lock, b"other git operation")?;
    for (mid, success) in [(10, false), (11, true)] {
        fs::write(&file, b"before")?;
        let m = json!({"role":"owner","id":mid,"chat":c["id"]});
        c["permission_choice"] = json!("read");
        capture(&db, &c, &m)?;
        assert!(load(&db, c.s("id"), mid).is_err());
        c["permission_choice"] = json!("ask");
        capture(&db, &c, &m)?;
        let checkpoint = load(&db, c.s("id"), mid)?;
        let token = available(&db, &c, mid).unwrap();
        fs::write(&file, b"after")?;
        let mut guard = restore::begin(&repo, &checkpoint, None)?;
        assert_eq!(fs::read(&file)?, b"before");
        let result = format!("rewind.result/{}/{mid}", c.s("id"));
        if success {
            db.exec(
                "INSERT INTO settings(name,value) VALUES(?,?)",
                params![result, json!({"filesRestored":true,"fileCheckpoint":token})],
            )?;
        }
        // Simulate a dead process without executing its Drop implementation.
        guard.abandon_for_crash_test();
        fs::write(&file, b"new manual edit")?;
        if !success {
            db.conn.execute_batch(
                "CREATE TEMP TRIGGER reject_recovery BEFORE INSERT ON settings
                WHEN new.name LIKE 'rewind.result/%' BEGIN SELECT RAISE(ABORT,'blocked'); END;",
            )?;
            assert!(recover(&db, &c).is_err());
            assert!(repo.git.join("herdr-pod-rewind/paths.jsonl").exists());
            db.conn.execute_batch("DROP TRIGGER reject_recovery")?;
        }
        let status = recover(&db, &c);
        if success {
            status?;
        } else {
            assert!(status.unwrap_err().to_string().contains("自動で再適用"));
        }
        recover(&db, &c)?;
        let receipt: V = serde_json::from_str(
            db.one("SELECT value FROM settings WHERE name=?", [result])?
                .s("value"),
        )?;
        assert_eq!(receipt["filesRestored"], success);
        if !success {
            assert_eq!(
                fs::read(Path::new(receipt.s("backup")).join("0.original"))?,
                b"after"
            );
        }
        assert_eq!(fs::read(&file)?, b"new manual edit");
        assert_eq!(fs::read(&lock)?, b"other git operation");
    }
    drop(db);
    fs::remove_dir_all(dir)?;
    Ok(())
}
