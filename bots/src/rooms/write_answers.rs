use super::*;

const LIMIT: usize = 256;
const TTL: i64 = 20 * 60_000;
pub const INTERNAL: &str = "room.create";
pub const ALIAS: &str = "bots.groups.create";
pub const LOOKUP: &str = "clientWrite.answer";

pub fn tracks(method: &str, p: &V) -> bool {
    !p["clientWriteId"].is_null()
        && (matches!(method, INTERNAL | ALIAS | LOOKUP | "bots.create")
            || method == "bot.save" && p["bot"].is_null())
}

struct Key<'a> {
    scope: String,
    device: &'a str,
    method: &'a str,
    id: &'a str,
}

impl<'a> Key<'a> {
    fn new(db: &Store, method: &'a str, p: &'a V) -> Result<Self> {
        ensure!(matches!(method, INTERNAL | ALIAS | "bot.save" | "bots.create"), "作成操作を確認してください");
        let scope = if let Some(relay) = p["_groupWriteScope"].as_str() {
            ensure!(relay.len() == 64 && relay.bytes().all(|b| b.is_ascii_hexdigit()), "作成元を確認してください");
            format!("machine:{relay}")
        } else {
            format!("local:{}", rpc::scope()?)
        };
        let scope = hash(&json!([servers::identity(db)?, db.root, scope]).to_string());
        let id = p.field("clientWriteId", 128)?;
        let device = if p["clientDeviceId"].is_null() && matches!(method, ALIAS | "bots.create") {
            ""
        } else {
            p.field("clientDeviceId", 128)?
        };
        ensure!(!id.contains(char::is_control) && !device.contains(char::is_control), "作成の受付番号を確認してください");
        Ok(Self { scope, device, method, id })
    }
}

pub(crate) struct Receipt<'a> {
    key: Key<'a>,
    attempt: String,
}

fn lease_dir(db: &Store) -> PathBuf {
    db.root.join(".group-write-leases")
}

#[cfg(windows)]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn check_lease_dir(dir: &Path) -> Result<()> {
    let meta = dir.symlink_metadata()?;
    ensure!(meta.is_dir(), "受付の保存先を確認してください");
    #[cfg(windows)]
    ensure!(!is_reparse_point(&meta), "受付の保存先にはリンクを使えません");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
            "受付の保存先の所有者と権限を確認してください");
    }
    Ok(())
}

struct Lease {
    file: Option<fs::File>,
    path: PathBuf,
}

impl Lease {
    fn new(db: &Store, attempt: &str) -> Result<Self> {
        let dir = lease_dir(db);
        if let Err(error) = platform::private_dir(&dir) {
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error.into());
            }
        }
        check_lease_dir(&dir)?;
        let path = dir.join(attempt);
        let file = fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path)?;
        file.lock()?;
        Ok(Self { file: Some(file), path })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.path);
    }
}

fn valid_attempt(attempt: &str) -> bool {
    attempt.len() == 32 && attempt.bytes().all(|b| b.is_ascii_hexdigit())
}

fn stopped_lease(path: &Path) -> bool {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {
            let mut options = fs::OpenOptions::new();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                if is_reparse_point(&meta) {
                    return false;
                }
                const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
                options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            }
            options.read(true).write(true).open(path).is_ok_and(|file| {
                #[cfg(windows)]
                if !file.metadata().is_ok_and(|actual| actual.is_file() && !is_reparse_point(&actual)) {
                    return false;
                }
                file.try_lock().is_ok()
            })
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => true,
        _ => false,
    }
}

fn prune(db: &Store, scope: &str, time: i64) -> Result<()> {
    let dir = lease_dir(db);
    match dir.symlink_metadata() {
        Ok(_) => check_lease_dir(&dir)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    {
        for row in db.rows("SELECT attempt,committed FROM group_write_answers WHERE settled IS NULL", [])? {
            let attempt = row.s("attempt");
            if valid_attempt(attempt) && stopped_lease(&dir.join(attempt)) {
                if let Some(committed) = row["committed"].as_i64() {
                    db.exec("UPDATE group_write_answers SET settled=? WHERE attempt=? AND settled IS NULL", params![committed, attempt])?;
                } else {
                    db.exec("DELETE FROM group_write_answers WHERE attempt=? AND settled IS NULL", [attempt])?;
                }
                let _ = fs::remove_file(dir.join(attempt));
            }
        }
        // A replaced attempt can leave a lease without a receipt after an
        // interruption. Skip young files whose writer may still be registering.
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let file = entry.file_name();
                let Some(name) = file.to_str().filter(|name| valid_attempt(name)) else { continue };
                let old = entry.metadata().ok().and_then(|m| m.modified().ok())
                    .and_then(|modified| modified.elapsed().ok())
                    .is_some_and(|age| age >= Duration::from_millis(TTL as u64));
                if old && !db.has("SELECT 1 FROM group_write_answers WHERE attempt=? AND settled IS NULL", [name])?
                    && stopped_lease(&entry.path()) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
    db.exec(
        "DELETE FROM group_write_answers WHERE settled<?",
        [time - TTL],
    )?;
    db.exec(
        "DELETE FROM group_write_answers WHERE rowid IN (
             SELECT rowid FROM group_write_answers WHERE scope=? AND settled IS NOT NULL
             ORDER BY rowid DESC LIMIT -1 OFFSET max(0, ?2 - (
                 SELECT count(*) FROM group_write_answers WHERE scope=?1 AND settled IS NULL
             ))
         )",
        params![scope, LIMIT],
    )?;
    Ok(())
}

impl Receipt<'_> {
    fn settle(&self, db: &Store, answer: &V) -> Result<()> {
        let k = &self.key;
        let time = now();
        db.exec(
            "UPDATE group_write_answers SET settled=?,answer=?
             WHERE scope=? AND device=? AND method=? AND write_id=? AND attempt=?",
            params![time, answer, k.scope, k.device, k.method, k.id, self.attempt],
        )?;
        prune(db, &k.scope, time)
    }

    pub fn accept(&self, db: &Store, result: &V) -> Result<()> {
        let k = &self.key;
        let answer = json!({"writeStatus":"accepted","result":result});
        db.exec(
            "UPDATE group_write_answers SET committed=?,answer=?
             WHERE scope=? AND device=? AND method=? AND write_id=? AND attempt=? AND settled IS NULL",
            params![now(), answer, k.scope, k.device, k.method, k.id, self.attempt],
        )?;
        Ok(())
    }

    pub fn finish(&self, db: &Store, result: &V) -> Result<()> {
        db.tx(true, || self.settle(db, &json!({"writeStatus":"accepted","result":result})))
    }
}

pub fn create(
    db: &Store,
    method: &str,
    p: &V,
    write: impl FnOnce(&Receipt<'_>) -> Result<V>,
) -> Result<V> {
    super::verify_origin(db, p)?;
    let receipt = Receipt { key: Key::new(db, method, p)?, attempt: uid() };
    let _lease = Lease::new(db, &receipt.attempt)?;
    let k = &receipt.key;
    let previous = db.tx(true, || {
        if matches!(method, "bot.save" | "bots.create") {
            prune(db, &k.scope, now())?;
            if let Some(row) = db.rows(
                "SELECT answer,settled FROM group_write_answers WHERE scope=? AND device=? AND method=? AND write_id=?",
                params![k.scope, k.device, k.method, k.id],
            )?.first() {
                ensure!(!row["settled"].is_null(), "作成中です");
                let answer: V = serde_json::from_str(row.s("answer"))?;
                ensure!(answer["writeStatus"] == "accepted", "{}", answer.s("message"));
                return Ok(Some(answer["result"].clone()));
            }
        }
        db.exec(
            "INSERT OR REPLACE INTO group_write_answers(scope,device,method,write_id,attempt)
             VALUES(?,?,?,?,?)",
            params![k.scope, k.device, k.method, k.id, receipt.attempt],
        )?;
        prune(db, &k.scope, now())?;
        Ok(None)
    })?;
    if let Some(result) = previous { return Ok(result); }
    match write(&receipt) {
        Ok(result) if method == INTERNAL => Ok(json!({"writeStatus":"accepted","result":result})),
        Ok(result) => Ok(result),
        Err(error) => {
            let answer = json!({"writeStatus":"refused","message":format!("{error:#}")});
            if let Err(failure) = db.tx(true, || receipt.settle(db, &answer)) {
                eprintln!("グループの作成拒否を記録できませんでした。{failure:#}");
            }
            if method == INTERNAL { Ok(answer) } else { Err(error) }
        }
    }
}

pub fn answer(db: &Store, p: &V) -> Result<V> {
    super::verify_origin(db, p)?;
    let k = Key::new(db, p.s("method"), p)?;
    let answer = db.tx(true, || {
        prune(db, &k.scope, now())?;
        let rows = db.rows(
            "SELECT answer,settled FROM group_write_answers WHERE scope=? AND device=? AND method=? AND write_id=?",
            params![k.scope, k.device, k.method, k.id],
        )?;
        match rows.first() {
            None => Ok(json!({"writeStatus":"unknown"})),
            Some(row) if row["settled"].is_null() => Ok(json!({"writeStatus":"pending"})),
            Some(row) => Ok(serde_json::from_str::<V>(row.s("answer"))?),
        }
    })?;
    if matches!(k.method, INTERNAL | "bot.save") {
        return Ok(answer);
    }
    match answer.s("writeStatus") {
        "accepted" => Ok(answer["result"].clone()),
        "refused" => bail!("{}", answer.s("message")),
        "pending" => bail!("作成中です"),
        _ => bail!("作成結果が見つかりません"),
    }
}

#[test]
fn group_edit_receipt_expiration_and_capacity_remove_old_settlements() -> Result<()> {
    let root = env::temp_dir().join(format!("pod-group-write-{}", uid()));
    let db = Store::open(&root)?;
    let time = TTL * 2;
    let insert = |scope: &str, id: &str, attempt: &str, settled: Option<i64>| db.exec(
        "INSERT INTO group_write_answers(scope,device,method,write_id,attempt,settled)
         VALUES(?,'','room.create',?,?,?)",
        params![scope, id, attempt, settled],
    );
    let live = uid();
    let stopped = uid();
    let lease = Lease::new(&db, &live)?;
    // Leaving an unlocked file models a process that exited without Drop.
    fs::File::create(lease_dir(&db).join(&stopped))?;
    insert("other-scope", "expired", &uid(), Some(time - TTL - 1))?;
    insert("other-scope", "fresh", &uid(), Some(time - TTL))?;
    insert("scope", "oldest", &uid(), Some(time - TTL))?;
    insert("scope", "pending", &live, None)?;
    insert("other-scope", "stopped", &stopped, None)?;
    for i in 0..LIMIT {
        insert("scope", &i.to_string(), &uid(), Some(time))?;
    }
    prune(&db, "scope", time)?;
    assert_eq!(db.one("SELECT count(*) AS n FROM group_write_answers WHERE scope='scope'", [])?.n("n"), 256);
    assert!(db.has("SELECT 1 FROM group_write_answers WHERE write_id='pending'", [])?);
    assert!(!db.has("SELECT 1 FROM group_write_answers WHERE write_id IN ('expired','oldest','stopped')", [])?);
    assert!(db.has("SELECT 1 FROM group_write_answers WHERE write_id='fresh'", [])?);
    assert!(!lease_dir(&db).join(stopped).exists());
    assert!(!root.join(".runtime").exists());
    drop(lease);
    drop(db);
    fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn group_edit_receipt_rejects_linked_lease_paths() -> Result<()> {
    let root = env::temp_dir().join(format!("pod-group-linked-{}", uid()));
    let db = Store::open(&root)?;
    let dir = lease_dir(&db);
    let target = root.join("plain");
    platform::private_dir(&target)?;
    platform::symlink(&target, &dir)?;
    let attempt = uid();
    assert!(Lease::new(&db, &attempt).is_err());
    assert!(prune(&db, "scope", now()).is_err());
    assert!(!target.join(&attempt).exists());
    platform::unlink_dir(&dir)?;

    platform::private_dir(&dir)?;
    let loose = dir.join(&attempt);
    platform::symlink(&target, &loose)?;
    assert!(!stopped_lease(&loose));
    platform::unlink_dir(&loose)?;
    #[cfg(unix)]
    {
        let target_file = target.join("file");
        fs::File::create(&target_file)?;
        platform::symlink(&target_file, &loose)?;
        assert!(!stopped_lease(&loose));
        fs::remove_file(loose)?;
    }
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn group_edit_receipt_waits_for_publication_and_recovers_committed_writer_exit() -> Result<()> {
    let root = env::temp_dir().join(format!("pod-group-publication-{}", uid()));
    let db = Store::open(&root)?;
    let bot = db.call("bot.save", &json!({"name":"作者"}))?;
    let publication = runtime::lock(&db, "ui-changes")?;
    let file = root.join("updates/revision");
    fs::remove_file(&file)?;
    fs::create_dir(&file)?;
    let p = json!({"name":"班","members":[bot["bot"]],"clientDeviceId":"desktop","clientWriteId":"one","method":INTERNAL});
    let job = {
        let root = root.clone();
        let p = p.clone();
        thread::spawn(move || Store::open(&root)?.call(INTERNAL, &p))
    };
    let before = (|| -> Result<V> {
        let start = Instant::now();
        while !db.has("SELECT 1 FROM group_write_answers WHERE committed IS NOT NULL AND settled IS NULL", [])? {
            ensure!(start.elapsed() < Duration::from_secs(4), "作成が確定しませんでした");
            thread::sleep(Duration::from_millis(10));
        }
        let reader = Store::open(&root)?;
        reader.call(LOOKUP, &p)
    })();
    drop(publication);
    let written = job.join().map_err(|_| anyhow!("試験用の作成処理が停止しました"))??;
    assert_eq!(before?["writeStatus"], "pending");
    assert_eq!(written["writeStatus"], "accepted");
    assert!(written["result"]["errors"].as_array().is_some_and(|rows| !rows.is_empty()));
    assert_eq!(db.call(LOOKUP, &p)?, written);
    assert_eq!(db.one("SELECT count(*) AS n FROM rooms", [])?.n("n"), 1);
    db.exec("UPDATE group_write_answers SET settled=NULL,attempt=?", [uid()])?;
    assert_eq!(db.call(LOOKUP, &p)?, written);
    assert!(db.has("SELECT 1 FROM group_write_answers WHERE settled=committed", [])?);
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}
