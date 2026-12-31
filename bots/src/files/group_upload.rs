//! Transport only explicit group attachments over a checked, paired route.
//! No source path crosses that boundary. Promote complete images in the post.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

const BLOCK: usize = 2 * 1024 * 1024;
const TTL: i64 = 30 * 60 * 1000;

// A cancellation is registered before any potentially slow network probe.
// Jobs with the same post id can never run two upload loops concurrently.
use std::sync::{LazyLock, Mutex};
type Jobs = std::collections::HashMap<String, (String, bool)>;
static JOBS: LazyLock<Mutex<Jobs>> = LazyLock::new(|| Mutex::new(Jobs::new()));
pub(crate) struct Job {
    key: String,
    frame: V,
    paths: Vec<V>,
}
impl Drop for Job {
    fn drop(&mut self) {
        JOBS.lock().unwrap().remove(&self.key);
    }
}
fn job_key(p: &V) -> String {
    json!([
        p["expectedEnvironment"],
        p["expectedRoot"],
        p["room"],
        p["sessionId"],
        p["nonce"]
    ])
    .to_string()
}
pub(crate) fn interrupt(p: &V) {
    if let Some((attempt, cancelled)) = JOBS.lock().unwrap().get_mut(&job_key(p))
        && (p["attempt"].is_null() || p["attempt"] == attempt.as_str())
    {
        *cancelled = true;
    }
}
fn attempt(p: &V) -> Result<String> {
    if p["attempt"].is_null() {
        return Ok(Uuid::new_v4().to_string());
    }
    ensure!(
        arguments::message_id(p.s("attempt")),
        "転送番号を確認してください"
    );
    Ok(p.s("attempt").to_owned())
}
fn scope(p: &V) -> Result<V> {
    ensure!(
        p.n("revision") > 0 && arguments::message_id(p.s("nonce")),
        "画像の送信番号と版を確認してください"
    );
    Ok(
        json!({"room":p.field("room",128)?, "sessionId":p.field("sessionId",128)?,
        "revision":p["revision"], "nonce":p["nonce"], "expectedEnvironment":p.field("expectedEnvironment",128)?,
        "expectedRoot":p.field("expectedRoot",4096)?}),
    )
}

// Reserve in the dispatcher before starting the worker, including the initial
// machine identity check. Dropping the worker on any error releases the slot.
pub(crate) fn register(p: &V) -> Result<Job> {
    let mut frame = scope(p)?;
    let paths = p["attachments"]
        .as_array()
        .context("画像を選んでください")?;
    ensure!((1..=20).contains(&paths.len()), "画像は1件から20件までです");
    let token = attempt(p)?;
    frame["attempt"] = json!(token);
    let mut jobs = JOBS.lock().unwrap();
    let key = job_key(p);
    ensure!(
        !jobs.contains_key(&key),
        "前の画像送信が終了するまでお待ちください"
    );
    jobs.insert(key.clone(), (token, false));
    Ok(Job { key, frame, paths: paths.clone() })
}

#[cfg(test)]
pub(crate) fn transfer(p: &V, send: impl FnMut(V) -> Result<V>) -> Result<V> {
    send_registered(register(p)?, send)
}

pub(crate) fn send_registered(mut job: Job, mut send: impl FnMut(V) -> Result<V>) -> Result<V> {
    let frame = &mut job.frame;
    let paths = &job.paths;
    let check = || -> Result<()> {
        ensure!(
            JOBS.lock().unwrap().get(&job.key).is_some_and(|(_, c)| !*c),
            "画像送信を取り消しました"
        );
        Ok(())
    };
    let mut send = |frame: V| -> Result<V> {
        check()?;
        let response = send(frame)?;
        check()?;
        Ok(response)
    };
    // Resolve a posted nonce even if the user has since removed the file.
    let preflight = send(frame.clone())?;
    if preflight["attachments"].is_array() {
        ensure!(
            preflight["attachments"].as_array().unwrap().len() == paths.len(),
            "保存済みの画像枚数が異なります"
        );
        return Ok(preflight);
    }
    ensure!(preflight.yes("ready"), "接続先のグループを確認できません");
    let mut images = vec![];
    let mut total = 0;
    for item in paths {
        check()?;
        let source = item.as_str().context("画像を選んでください")?;
        let path = Path::new(source);
        ensure!(
            path.is_absolute()
                && !path.is_symlink()
                && source.encode_utf16().count() <= 4096
                && is_image_attachment(path),
            "画像の絶対パスを指定してください"
        );
        let data = group_bytes(path, false)?;
        image_type(&data)?;
        total += data.len();
        ensure!(total <= GROUP_TOTAL_BYTES, "画像は合計64 MiBまでです");
        images.push(data);
    }
    let mut stored = vec![];
    for (slot, data) in images.iter().enumerate() {
        frame["slot"] = json!(slot);
        frame["digest"] = json!(format!("{:x}.{}", Sha256::digest(data), image_type(data)?));
        frame["bytes"] = json!(data.len());
        for (part, chunk) in data.chunks(BLOCK).enumerate() {
            frame["part"] = json!(part);
            frame["chunk"] = json!(STANDARD.encode(chunk));
            let reply = send(frame.clone())?;
            if (part + 1) * BLOCK >= data.len() {
                stored.push(reply.field("path", 4096)?.to_owned());
            }
        }
    }
    Ok(json!({"attachments":stored}))
}

pub(crate) fn expire(db: &Store) -> Result<()> {
    db.exec("DELETE FROM room_uploads WHERE created<?", [now() - TTL])?;
    db.exec(
        "DELETE FROM room_upload_attempts WHERE touched<?",
        [now() - TTL],
    )?;
    Ok(())
}
fn clear(db: &Store, p: &V) -> Result<()> {
    db.exec(
        "DELETE FROM room_uploads WHERE room=? AND chat=? AND nonce=?",
        params![p["room"], p["sessionId"], p["nonce"]],
    )?;
    Ok(())
}
pub(crate) fn receive(db: &Store, op: &str, p: &V) -> Result<V> {
    let _ = scope(p)?;
    rooms::verify_origin(db, p)?;
    expire(db)?;
    if op == "room.releaseImages" {
        if p["attempt"].is_string() {
            let token = attempt(p)?;
            if db.has("SELECT 1 FROM room_upload_attempts WHERE room=? AND chat=? AND nonce=? AND attempt=? AND released=0",
                params![p["room"],p["sessionId"],p["nonce"],token])? {clear(db,p)?;}
            db.exec("INSERT INTO room_upload_attempts(room,chat,nonce,attempt,released,touched)
              VALUES(?,?,?,?,1,?) ON CONFLICT(room,chat,nonce,attempt) DO UPDATE SET released=1,touched=excluded.touched",
                params![p["room"],p["sessionId"],p["nonce"],token,now()])?;
        } else {
            clear(db, p)?;
            db.exec("UPDATE room_upload_attempts SET released=1,touched=? WHERE room=? AND chat=? AND nonce=?",
                params![now(),p["room"],p["sessionId"],p["nonce"]])?;
        }
        return Ok(json!({"released":true}));
    }
    if let Some(post)=db.rows("SELECT m.attachments,c.room FROM messages m JOIN chats c ON c.id=m.chat WHERE m.nonce=? AND m.role='owner'",[p.s("nonce")])?.first(){
        ensure!(post["room"]==p["room"] && p["chunk"].is_null(),"この送信番号は使用済みです");
        return Ok(json!({"attachments":serde_json::from_str::<Vec<String>>(post.s("attachments"))?}));
    }
    ensure!(db.features()?.bots, "この実行先の Bots はオフです");
    let room = p.s("room");
    ensure!(
        rooms::active_group_room(db, room)?
            && db.has(
                "SELECT 1 FROM rooms WHERE id=? AND revision=?",
                params![room, p["revision"]]
            )?
            && rooms::members(db, room)?
                .first()
                .is_some_and(|seat| seat["id"] == p["sessionId"]),
        "グループの参加者が変わりました。開き直してください"
    );
    let key = params![room, p["sessionId"], p["nonce"], p["attempt"]];
    ensure!(
        arguments::message_id(p.s("attempt")),
        "転送番号を確認してください"
    );
    if p["chunk"].is_null() {
        ensure!(!db.has("SELECT 1 FROM room_upload_attempts WHERE room=? AND chat=? AND nonce=? AND attempt=? AND released=1",key.clone())?,
          "画像送信を取り消しました");
        db.exec("UPDATE room_upload_attempts SET released=1 WHERE room=? AND chat=? AND nonce=? AND attempt<>?",key)?;
        db.exec("INSERT INTO room_upload_attempts(room,chat,nonce,attempt,released,touched) VALUES(?,?,?,?,0,?)
            ON CONFLICT(room,chat,nonce,attempt) DO UPDATE SET touched=excluded.touched",
            params![room,p["sessionId"],p["nonce"],p["attempt"],now()])?;
        return Ok(json!({"ready":true}));
    }
    ensure!(db.has("SELECT 1 FROM room_upload_attempts WHERE room=? AND chat=? AND nonce=? AND attempt=? AND released=0",key)?,
        "画像送信を取り消しました");
    let digest = p.field("digest", 72)?;
    ensure!(
        digest
            .split_once('.')
            .is_some_and(|(hash, ext)| hash.len() == 64
                && hash
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && matches!(ext, "png" | "jpg" | "gif" | "webp")),
        "画像の保存名を確認してください"
    );
    let slot = p.n("slot");
    let part = p.n("part");
    let size = p.n("bytes");
    ensure!(
        p["slot"].is_i64()
            && (0..20).contains(&slot)
            && p["part"].is_i64()
            && (1..=GROUP_IMAGE_BYTES as i64).contains(&size)
            && (0..=(size - 1) / BLOCK as i64).contains(&part),
        "画像の容量と順番を確認してください"
    );
    let chunk = p.field("chunk", BLOCK * 2)?;
    ensure!(
        STANDARD.decode(chunk)?.len() == BLOCK.min(size as usize - part as usize * BLOCK),
        "画像の容量を確認してください"
    );
    let key = params![room, p["sessionId"], p["nonce"], slot];
    let previous=db.rows("SELECT bytes,digest FROM room_uploads WHERE room=? AND chat=? AND nonce=? AND slot=? LIMIT 1",key)?;
    if let Some(row) = previous.first() {
        ensure!(
            row["bytes"] == size && row["digest"] == digest,
            "画像が変わりました。送信を破棄してから選び直してください"
        );
    } else {
        let total=db.one("SELECT coalesce(sum(bytes),0) AS total FROM (SELECT max(bytes) AS bytes FROM room_uploads WHERE room=? AND chat=? AND nonce=? GROUP BY slot)",params![room,p["sessionId"],p["nonce"]])?;
        ensure!(
            total.n("total") + size <= GROUP_TOTAL_BYTES as i64,
            "画像は合計64 MiBまでです"
        );
    }
    db.exec("INSERT INTO room_uploads(room,chat,nonce,slot,part,digest,bytes,chunk,created)
         VALUES(?,?,?,?,?,?,?,?,?) ON CONFLICT(room,chat,nonce,slot,part) DO UPDATE SET created=excluded.created,chunk=excluded.chunk",
        params![room,p["sessionId"],p["nonce"],slot,part,digest,size,chunk,now()])?;
    Ok(json!({"path":db.root.join("attachments").join(digest)}))
}

pub(crate) fn materialize(db: &Store, p: &V) -> Result<()> {
    if !p.yes("groupUpload") {
        return Ok(());
    }
    let _ = scope(p)?;
    rooms::verify_origin(db, p)?;
    ensure!(
        rooms::members(db, p.s("room"))?
            .first()
            .is_some_and(|seat| seat["id"] == p["sessionId"]),
        "グループの参加者が変わりました"
    );
    if !p["attempt"].is_null() {
        ensure!(db.has("SELECT 1 FROM room_upload_attempts WHERE room=? AND chat=? AND nonce=? AND attempt=? AND released=0",
            params![p["room"],p["sessionId"],p["nonce"],p["attempt"]])?,"画像送信を取り消しました");
    }
    let images = p["attachments"]
        .as_array()
        .context("画像を確認してください")?;
    ensure!(
        (1..=20).contains(&images.len()),
        "画像は1件から20件までです"
    );
    let folder = db.root.join("attachments");
    let mut total = 0;
    for (slot, path) in images.iter().enumerate() {
        let rows=db.rows("SELECT part,digest,bytes,chunk FROM room_uploads WHERE room=? AND chat=? AND nonce=? AND slot=? AND created>=? ORDER BY part",
             params![p["room"],p["sessionId"],p["nonce"],slot as i64,now()-TTL])?;
        let first = rows
            .first()
            .context("画像の準備期限が切れました。再試行してください")?;
        let mut bytes = Vec::new();
        for (part, row) in rows.iter().enumerate() {
            ensure!(
                row.n("part") == part as i64 && row["digest"] == first["digest"],
                "画像の準備が完了していません"
            );
            bytes.extend(STANDARD.decode(row.s("chunk"))?);
        }
        total += bytes.len();
        ensure!(
            total <= GROUP_TOTAL_BYTES
                && bytes.len() as i64 == first.n("bytes")
                && format!("{:x}.{}", Sha256::digest(&bytes), image_type(&bytes)?)
                    == first.s("digest")
                && json!(folder.join(first.s("digest"))) == *path,
            "画像の内容が一致しません"
        );
        keep(&folder, &bytes, false, Some(db))?;
    }
    db.exec(
        "DELETE FROM room_upload_attempts WHERE room=? AND chat=? AND nonce=?",
        params![p["room"], p["sessionId"], p["nonce"]],
    )?;
    clear(db, p)
}
