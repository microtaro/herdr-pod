//! Only the desktop's checked relay opens the source file. The other machine
//! receives an owner, a conversation snapshot and bytes, never a source path.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::io::Read;
use std::sync::{LazyLock, Mutex};

const BLOCK: usize = 384 * 1024;
const MAX: u64 = 50 * 1024 * 1024;
static ACTIVE: LazyLock<Mutex<BTreeMap<String, bool>>> = LazyLock::new(Default::default);

fn scope(p: &V) -> Result<V> {
    store::offers::owner(p)?;
    ensure!(
        arguments::message_id(p.s("attempt")),
        "転送番号を確認してください"
    );
    if p.get("itemUid").is_some() {
        return Ok(
            json!({"expectedEnvironment":p.field("expectedEnvironment",128)?,
        "expectedRoot":p.field("expectedRoot",4096)?, "chat":p.field("chat",128)?,
        "botId":p.field("botId",128)?, "itemUid":p.field("itemUid",128)?, "attempt":p["attempt"]}),
        );
    }
    let chat = &p["expectedChat"];
    ensure!(
        ["session", "launch", "agent", "cwd"]
            .iter()
            .all(|key| chat.get(*key).is_some())
            && chat["cwd"].is_string()
            && chat["agent"].is_string(),
        "会話の実行条件を確認してください"
    );
    Ok(
        json!({"expectedEnvironment":p.field("expectedEnvironment",128)?,
        "expectedRoot":p.field("expectedRoot",4096)?, "chat":p.field("chat",128)?,
        "botId":p.field("botId",128)?, "expectedChat":chat, "attempt":p["attempt"]}),
    )
}

pub(crate) struct Upload {
    key: String,
    frame: V,
    path: PathBuf,
}
impl Drop for Upload {
    fn drop(&mut self) {
        ACTIVE.lock().unwrap().remove(&self.key);
    }
}
pub(crate) fn interrupt(p: &V) -> Result<()> {
    if let Some(stopped) = ACTIVE.lock().unwrap().get_mut(&scope(p)?.to_string()) {
        *stopped = true;
    }
    Ok(())
}
pub(crate) fn register(p: &V) -> Result<Upload> {
    let frame = scope(p)?;
    let key = frame.to_string();
    let path = PathBuf::from(p.field("path", 4096)?);
    ensure!(path.is_absolute(), "ファイルを選び直してください");
    let mut jobs = ACTIVE.lock().unwrap();
    ensure!(!jobs.contains_key(&key), "転送中です");
    jobs.insert(key.clone(), false);
    Ok(Upload { key, frame, path })
}

pub(super) fn portable_name(value: &str) -> String {
    let leaf = value
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or("");
    let cleaned: String = leaf
        .chars()
        .map(|c| {
            if (c as u32) < 32 || matches!(c, '\x7f' | '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut name = cleaned
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .to_owned();
    if name.is_empty() {
        return "attachment".into();
    }
    let base = name.split('.').next().unwrap().to_ascii_lowercase();
    let device = base
        .strip_prefix("com")
        .or_else(|| base.strip_prefix("lpt"))
        .is_some_and(|digit| digit.chars().count() == 1 && "0123456789¹²³".contains(digit));
    if matches!(base.as_str(), "con" | "prn" | "aux" | "nul") || device {
        name.insert(0, '_');
    }
    if name.len() > 200 {
        let ext = name
            .rfind('.')
            .filter(|&i| i > 0 && name.len() - i <= 16)
            .map(|i| &name[i..])
            .unwrap_or("");
        let mut end = 200 - ext.len();
        while !name.is_char_boundary(end) {
            end -= 1
        }
        name = format!("{}{ext}", &name[..end])
            .trim_end_matches(['.', ' '])
            .to_owned();
    }
    if name.is_empty() {
        "attachment".into()
    } else {
        name
    }
}

impl Upload {
    fn active(&self) -> Result<()> {
        ensure!(
            ACTIVE.lock().unwrap().get(&self.key) == Some(&false),
            "転送を中止しました"
        );
        Ok(())
    }
    pub(crate) fn send(&self, send: impl FnMut(V) -> Result<V>) -> Result<V> {
        self.send_sized(None, send)
    }
    pub(super) fn send_sized(
        &self,
        expected: Option<u64>,
        mut send: impl FnMut(V) -> Result<V>,
    ) -> Result<V> {
        self.active()?;
        let mut frame = self.frame.clone();
        let name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .context("ファイル名を確認してください")?;
        // Preflight the selected conversation before reading any local bytes.
        ensure!(
            send(frame.clone())?.yes("ready"),
            "添付先の準備ができていません"
        );
        self.active()?;
        let file = platform::read_regular(&self.path, false)?;
        let size = file.metadata()?.len();
        ensure!(
            expected.is_none_or(|n| n == size),
            "転送前にファイルのサイズが変わりました"
        );
        ensure!(size <= MAX, "添付は1件50 MiBまでです");
        let mut data = Vec::with_capacity(size as usize);
        file.take(size + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 == size, "読込中にファイルが変わりました");
        if is_image_attachment(&self.path) {
            image_type(&data)?;
        }
        frame["name"] = json!(name);
        frame["bytes"] = json!(size);
        frame["digest"] = json!(format!("{:x}", Sha256::digest(&data)));
        let parts = data.len().div_ceil(BLOCK).max(1);
        let result = (|| {
            for part in 0..parts {
                self.active()?;
                frame["part"] = json!(part);
                frame["chunk"] =
                    json!(STANDARD.encode(&data[part * BLOCK..data.len().min((part + 1) * BLOCK)]));
                let reply = send(frame.clone())?;
                self.active()?;
                ensure!(
                    reply["part"] == part && reply["attempt"] == frame["attempt"],
                    "転送先の応答が一致しません"
                );
                if part + 1 == parts {
                    reply.field("path", 4096)?;
                    ensure!(
                        reply["digest"] == frame["digest"],
                        "添付の内容が一致しません"
                    );
                    return Ok(reply);
                }
            }
            bail!("転送に失敗しました")
        })();
        if result.is_err() && parts > 1 {
            let mut cancel = self.frame.clone();
            cancel["cancel"] = json!(true);
            let _ = send(cancel);
        }
        result
    }
}

fn folder(root: &Path, name: &str) -> Result<PathBuf> {
    let dir = root.join(name);
    ensure!(!dir.is_symlink(), "添付の保存先がリンクです");
    match fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    ensure!(
        dir.resolved()? == dir && dir.is_dir(),
        "添付の保存先が変わりました"
    );
    Ok(dir)
}
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    if let Err(e) = file.write_all(bytes) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(e.into());
    }
    Ok(())
}
pub(crate) fn expire(db: &Store) -> Result<()> {
    let dir = db.root.join(".chat-parts");
    if !dir.is_dir() || dir.is_symlink() || dir.resolved()? != dir {
        return Ok(());
    }
    for file in fs::read_dir(dir)?.flatten() {
        let name = file.file_name();
        if name.len() == 64
            && name
                .to_string_lossy()
                .bytes()
                .all(|c| c.is_ascii_hexdigit())
            && file.file_type().is_ok_and(|kind| kind.is_file())
            && file
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|m| m.elapsed().is_ok_and(|age| age > Duration::from_secs(1800)))
        {
            let _ = fs::remove_file(file.path());
        }
    }
    Ok(())
}

// Called in a write transaction, so different listeners cannot interleave parts.
pub(crate) fn receive(db: &Store, p: &V) -> Result<V> {
    let origin = scope(p)?;
    ensure!(p.get("path").is_none(), "転送先には手元のパスを渡せません");
    const PARTS: usize = (MAX as usize).div_ceil(BLOCK);
    let key = |part: usize| store::hash(&json!([origin, part]).to_string());
    if p.yes("cancel") {
        rooms::verify_origin(db, &origin)?;
        let dir = folder(&db.root, ".chat-parts")?;
        for part in 0..PARTS {
            let _ = fs::remove_file(dir.join(key(part)));
        }
        return Ok(json!({"cancelled":true}));
    }
    let chat = if origin["itemUid"].is_string() {
        item_upload::check_target(db, &origin)?
    } else {
        store::composer::selected(db, &origin)?
    };
    db.ready(&chat)?;
    if p.get("chunk").is_none() {
        return Ok(json!({"ready":true}));
    }
    let size = p["bytes"]
        .as_u64()
        .filter(|n| *n <= MAX)
        .context("添付は1件50 MiBまでです")? as usize;
    let part = p["part"]
        .as_u64()
        .filter(|i| *i < size.div_ceil(BLOCK).max(1) as u64)
        .context("転送順を確認してください")? as usize;
    let original = p.field("name", 4096)?;
    ensure!(
        !original.contains(['/', '\\']),
        "転送するファイル名を確認してください"
    );
    let normalized = portable_name(original);
    let name = normalized.as_str();
    let digest = p.field("digest", 64)?;
    ensure!(
        digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()),
        "添付の識別子を確認してください"
    );
    let chunk = p["chunk"]
        .as_str()
        .filter(|s| s.len() <= BLOCK * 2)
        .context("添付を確認してください")?;
    let mut data = STANDARD.decode(chunk)?;
    ensure!(
        data.len() == BLOCK.min(size - part * BLOCK),
        "添付の容量を確認してください"
    );
    let mut result = json!({"part":part,"attempt":origin["attempt"]});
    if size > BLOCK {
        let dir = folder(&db.root, ".chat-parts")?;
        let stage = |i| dir.join(key(i));
        ensure!(
            part == 0 || stage(part - 1).is_file(),
            "転送順が変わりました"
        );
        let binding = store::hash(&json!([name, digest, size]).to_string());
        if (part + 1) * BLOCK < size {
            let mut packet = binding.as_bytes().to_vec();
            packet.append(&mut data);
            write_new(&stage(part), &packet)?;
            return Ok(result);
        }
        let mut all = Vec::with_capacity(size);
        for i in 0..part {
            let mut file = platform::read_regular(&stage(i), true)?;
            let mut header = [0; 64];
            file.read_exact(&mut header)?;
            ensure!(
                header == binding.as_bytes(),
                "転送中のファイルが変わりました"
            );
            ensure!(
                file.take(BLOCK as u64 + 1).read_to_end(&mut all)? == BLOCK,
                "転送されたデータの長さが違います"
            );
        }
        all.append(&mut data);
        for i in 0..part {
            fs::remove_file(stage(i))?;
        }
        data = all;
    }
    ensure!(
        format!("{:x}", Sha256::digest(&data)) == digest,
        "転送された添付の内容が一致しません"
    );
    let path = if is_image_attachment(Path::new(name)) {
        keep(&db.root.join("attachments"), &data, false, Some(db))?
    } else {
        let dir = folder(&db.root, "agent-session-attachments")?;
        let parent = folder(&dir, p.s("attempt"))?;
        let dst = parent.join(name);
        if !dst.exists() {
            write_new(&dst, &data)?;
            if !db.conn.is_autocommit() {
                db.uploaded_documents
                    .borrow_mut()
                    .push((dst.clone(), digest.to_owned()))
            }
        }
        let mut saved = Vec::new();
        platform::read_regular(&dst, true)?
            .take(size as u64 + 1)
            .read_to_end(&mut saved)?;
        ensure!(saved == data, "保存先のファイルが変更されました");
        dst
    };
    if origin["itemUid"].is_string() {
        item_upload::record(db, &origin, &path, digest)?;
    }
    result["name"] = json!(name);
    result["byteLength"] = json!(size);
    result["path"] = json!(path);
    result["digest"] = json!(digest);
    Ok(result)
}

// The route is resolved locally from the saved pair. No desktop path can be
// sent to a legacy, unpaired or replaced listener on the same hc alias.
pub(crate) fn target(params: &V, machine: &V) -> Result<V> {
    ensure!(
        machine["chatUploads"] == 1,
        "添付を送るには接続先の Pod を更新してください"
    );
    ensure!(
        params.field("expectedEnvironment", 128)? == machine["environment"]
            && params.field("expectedRoot", 4096)? == machine["root"],
        "添付の送信先が変わりました"
    );
    let runtime = &params["attachmentRuntime"];
    proposals::runtime_matches(runtime, &machine["offerRuntime"])
        .context("転送先が再起動しました。添付を選び直してください")?;
    Ok(runtime.clone())
}

#[test]
fn checked_destination() -> Result<()> {
    assert_eq!(portable_name("dir/...COM¹.ext"), "_COM¹.ext");
    assert_eq!(portable_name("a/b/NUL"), "_NUL");
    assert_eq!(portable_name(".test*  .."), "test_");
    assert_eq!(portable_name("..."), "attachment");
    assert_eq!(portable_name(". test.txt"), " test.txt");
    assert_eq!(
        portable_name(&format!("{}.png", "日".repeat(76))),
        format!("{}.png", "日".repeat(65))
    );
    let machine = json!({"chatUploads":1,"environment":"target","root":"/db","offerRuntime":{"kind":"listener","id":"pid-1"}});
    let params = json!({"expectedEnvironment":"target","expectedRoot":"/db","attachmentRuntime":machine["offerRuntime"]});
    assert_eq!(target(&params, &machine)?, machine["offerRuntime"]);
    for key in ["chatUploads", "environment", "root", "offerRuntime"] {
        let mut changed = machine.clone();
        changed[key] = V::Null;
        assert!(target(&params, &changed).is_err());
    }
    let mut changed = machine;
    changed["offerRuntime"]["id"] = json!("pid-2");
    assert!(target(&params, &changed).is_err());
    changed["offerRuntime"] = json!({"kind":"direct"});
    let mut direct = params;
    direct["attachmentRuntime"] = json!({"kind":"direct"});
    target(&direct, &changed)?;
    Ok(())
}
