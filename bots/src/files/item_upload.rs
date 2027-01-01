//! Attachments for work shared across a registered pair. Both uploads and
//! consumption check the same immutable item id and its current assignment.
use super::*;
use std::io::Read;

#[derive(Default)]
struct Totals {
    images: usize,
    bytes: u64,
    documents: usize,
}
impl Totals {
    fn add(&mut self, name: &str, size: u64) -> Result<()> {
        ensure!(size <= GROUP_IMAGE_BYTES, "添付は1件50 MiBまでです");
        if is_image_attachment(Path::new(&chat_upload::portable_name(name))) {
            self.images += 1;
            self.bytes += size;
            ensure!(
                self.images <= 20 && self.bytes <= GROUP_TOTAL_BYTES as u64,
                "画像は20件、合計64 MiBまでです"
            );
        } else {
            self.documents += 1;
            ensure!(self.documents <= 10, "ファイルは10件までです");
        }
        Ok(())
    }
}

pub(crate) fn prepare(p: &V, probe: &V, mut deliver: impl FnMut(V) -> Result<V>) -> Result<V> {
    let Some(paths) = p["files"].as_array().filter(|files| !files.is_empty()) else {
        return Ok(V::Null);
    };
    if probe["itemUploads"] != 1 {
        return Ok(V::Null);
    }
    ensure!(
        p["_mailActor"].is_null() && !p.yes("_pairedMail"),
        "この送信元は手元のファイルを転送できません"
    );
    let to = &probe["recipient"];
    ensure!(
        p.s("target").starts_with("bot:") && !p["item"].is_null() && to["item"].is_i64(),
        "添付先のボットと仕事を指定してください"
    );
    let base = json!({"expectedEnvironment":probe.field("environmentId",128)?,"expectedRoot":probe.field("root",4096)?,
        "botId":to.field("botId",128)?,"chat":to.field("chatSessionId",128)?,"itemUid":to.field("uid",128)?});
    let mut plan = Vec::new();
    let mut totals = Totals::default();
    for entry in paths {
        let path = Path::new(entry.as_str().context("ファイルを確認してください")?);
        let file = platform::read_regular(path, false)?;
        let size = file.metadata()?.len();
        totals.add(
            path.file_name()
                .and_then(|v| v.to_str())
                .context("ファイル名を確認してください")?,
            size,
        )?;
        plan.push((std::path::absolute(path)?, size));
    }
    let mut out = vec![];
    for (path, size) in plan {
        let mut job = base.clone();
        job["path"] = json!(path);
        job["attempt"] = json!(Uuid::new_v4().to_string());
        let saved = chat_upload::register(&job)?.send_sized(Some(size), &mut deliver)?;
        out.push(saved["path"].clone());
    }
    Ok(json!(out))
}
pub(super) fn check_target(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    let uid = p.field("itemUid", 128)?;
    ensure!(
        db.features()?.bots
            && db.has(
                "SELECT 1 FROM item_identity x JOIN items i ON i.id=x.item
        WHERE x.uid=? AND x.retired_bot IS NULL AND i.bot=? AND i.chat=?
        AND i.state NOT IN ('done','canceled') AND i.personal=0",
                params![uid, p["botId"], p["chat"]]
            )?,
        "仕事の担当か会話が変わりました"
    );
    let c = db.chat(p.s("chat"))?;
    ensure!(
        c["bot"] == p["botId"] && c["room"].is_null(),
        "仕事の会話を確認してください"
    );
    Ok(c)
}
fn key(uid: &str, path: &Path) -> String {
    format!(
        "item.upload/{}",
        store::hash(&json!([uid, path]).to_string())
    )
}
pub(super) fn record(db: &Store, p: &V, path: &Path, digest: &str) -> Result<()> {
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
        params![key(p.s("itemUid"), path), digest],
    )?;
    Ok(())
}
fn document(db: &Store, path: &Path) -> Result<()> {
    let part = path.parent().context("格納先を確認してください")?;
    let base = db.root.join("agent-session-attachments");
    ensure!(
        part.parent() == Some(base.as_path())
            && part
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(arguments::message_id)
            && !base.is_symlink()
            && !part.is_symlink()
            && !path.is_symlink()
            && path.resolved()? == path,
        "この仕事の添付ファイルではありません"
    );
    Ok(())
}
pub(crate) fn verify(db: &Store, id: i64, files: &V) -> Result<()> {
    let Some(list) = files.as_array().filter(|list| !list.is_empty()) else {
        ensure!(
            files.is_null() || files == &json!([]),
            "添付を確認してください"
        );
        return Ok(());
    };
    let uid = items::identifier(db, id)?;
    let mut totals = Totals::default();
    for entry in list {
        let path = Path::new(entry.as_str().context("ファイルを確認してください")?);
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("ファイル名を確認してください")?;
        let data = if is_image_attachment(path) {
            verify_group(db, path)?
        } else {
            document(db, path)?;
            let mut bytes = vec![];
            platform::read_regular(path, true)?
                .take(GROUP_IMAGE_BYTES + 1)
                .read_to_end(&mut bytes)?;
            bytes
        };
        totals.add(name, data.len() as u64)?;
        ensure!(
            db.has(
                "SELECT 1 FROM settings WHERE name=? AND value=?",
                params![
                    key(uid.as_str().context("仕事を確認してください")?, path),
                    format!("{:x}", Sha256::digest(&data))
                ]
            )?,
            "この仕事に届いた添付と一致しません"
        );
    }
    Ok(())
}
pub(crate) fn rollback_document(db: &Store, path: &Path, digest: &str) -> Result<()> {
    document(db, path)?;
    let mut sha = Sha256::new();
    std::io::copy(
        &mut platform::read_regular(path, true)?.take(GROUP_IMAGE_BYTES + 1),
        &mut sha,
    )?;
    ensure!(
        format!("{:x}", sha.finalize()) == digest,
        "保存先が変更されました"
    );
    fs::remove_file(path)?;
    if let Some(dir) = path.parent() {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

#[test]
fn checked_item_files() -> Result<()> {
    let temp = env::temp_dir().join(format!("item-files-{}", uid()));
    let db = Store::open(&temp.join("target"))?;
    let bot = db.call("bot.save", &json!({"name":"Echo"}))?;
    db.exec(
        "INSERT INTO items(bot,chat,title,goal,state,updated) VALUES(?,?,'test','','working',?)",
        params![bot["bot"], bot["chat"], now()],
    )?;
    let id = db.last();
    let dest = json!({"botId":bot["bot"],"chatSessionId":bot["chat"],"uid":items::identifier(&db,id)?,"item":id});
    let probe = json!({"itemUploads":1,"recipient":dest,"root":db.root,"environmentId":servers::identity(&db)?});
    let pdf = temp.join("設計書.pdf");
    let png = temp.join("画像.png");
    fs::write(&pdf, vec![7u8; 400000])?;
    fs::write(&png, b"\x89PNG\r\n\x1a\nTEST")?;
    let p = json!({"files":[pdf,png],"target":"bot:Echo","item":id});
    let relay = |part: V| {
        assert!(part.get("path").is_none());
        db.tx(true, || chat_upload::receive(&db, &part))
    };
    assert_eq!(prepare(&p, &V::Null, |_| unreachable!())?, V::Null);
    for (key, bad) in [
        ("item", V::Null),
        ("target", json!("chat:bad")),
        ("_mailActor", json!("agent")),
        ("files", json!(vec![&pdf; 11])),
        ("files", json!(vec![&png; 21])),
        ("files", json!([pdf, temp])),
    ] {
        let mut bad_p = p.clone();
        bad_p[key] = bad;
        assert!(prepare(&bad_p, &probe, |_| unreachable!()).is_err());
    }
    let saved = prepare(&p, &probe, relay)?;
    verify(&db, id, &saved)?;
    assert_ne!(saved, p["files"]);
    let remote = Path::new(saved[0].as_str().unwrap());
    assert_eq!(fs::read(remote)?, fs::read(&pdf)?);
    assert!(verify(&db, id, &p["files"]).is_err());
    db.exec(
        "INSERT INTO items(bot,chat,title,goal,state,updated) VALUES(?,?,'other','','working',?)",
        params![bot["bot"], bot["chat"], now()],
    )?;
    assert!(verify(&db, db.last(), &saved).is_err());
    fs::write(remote, b"changed")?;
    assert!(verify(&db, id, &saved).is_err());
    let mut count = 0;
    assert!(
        prepare(&p, &probe, |part| {
            count += 1;
            if count == 1 {
                fs::write(&pdf, b"changed")?;
            }
            relay(part)
        })
        .is_err()
    );
    assert_eq!(count, 1);
    let mut path = PathBuf::new();
    assert!(
        db.tx(true, || -> Result<()> {
            path = PathBuf::from(
                prepare(&p, &probe, |part| chat_upload::receive(&db, &part))?[0]
                    .as_str()
                    .unwrap(),
            );
            assert!(path.is_file());
            bail!("rollback")
        })
        .is_err()
    );
    assert!(path.is_absolute() && !path.exists());
    db.exec("UPDATE items SET state='done' WHERE id=?", [id])?;
    assert!(prepare(&p, &probe, relay).is_err());
    drop(db);
    fs::remove_dir_all(&temp)?;
    Ok(())
}
