//! Only explicit owner operations import files. Keep the original bytes for a delayed delivery.
use super::*;
#[cfg(any(windows,test))]
pub(crate) mod managed_skills;
mod picture;
#[cfg(any(windows, test))]
mod wsl;
pub(crate) mod chat_upload;
pub(crate) mod item_upload;
pub(crate) mod group_upload;
use platform::symlink;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const IMAGE_BYTES: u64 = 10_000_000;
pub(crate) const MESSAGE_IMAGE_BYTES: usize = GROUP_TOTAL_BYTES;
const GROUP_IMAGE_BYTES: u64 = 50 * 1024 * 1024;
const GROUP_TOTAL_BYTES: usize = 64 * 1024 * 1024;

fn image_type(data: &[u8]) -> Result<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok("png");
    }
    if data.starts_with(b"\xff\xd8\xff") {
        return Ok("jpg");
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Ok("gif");
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return Ok("webp");
    }
    bail!("PNG・JPEG・WebP・GIF の画像を選んでください")
}
fn bytes(path: &Path) -> Result<Vec<u8>> {
    let limit = if path.parent().and_then(Path::file_name).is_some_and(|name| name == "portraits") {
        10 * 1024 * 1024
    } else { IMAGE_BYTES };
    ensure!(
        path.is_absolute()
            && !path.is_symlink()
            && path.is_file()
            && path.metadata()?.len() <= limit,
        "画像のパスまたは容量を確認してください（上限10 MB）"
    );
    let data = fs::read(path)?;
    ensure!(data.len() as u64 <= limit, "画像が大きすぎます");
    Ok(data)
}
fn group_bytes(path: &Path, stored: bool) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = platform::read_regular(path, stored)?;
    let len = file.metadata()?.len();
    ensure!(len <= GROUP_IMAGE_BYTES, "画像が大きすぎます（上限50 MiB）");
    let mut data = Vec::with_capacity(len as usize);
    file.take(GROUP_IMAGE_BYTES + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 == len, "読込中に添付画像の容量が変わりました");
    Ok(data)
}

fn keep(folder: &Path, data: &[u8], portrait: bool, group: Option<&Store>) -> Result<PathBuf> {
    let ext = image_type(data)?;
    // Herdr reloads the whole mod if it sees a new asset under mods/.
    // A dot-prefixed, content-addressed file leaves open drafts intact.
    let prefix = if portrait { "." } else { "" };
    let name = format!("{prefix}{:x}.{ext}", Sha256::digest(data));
    ensure!(!folder.is_symlink(), "保存先がリンクです");
    fs::create_dir_all(folder)?;
    let dst = folder.join(&name);
    if let Some(db) = group {
        use std::io::Write;
        ensure!(folder.resolved()? == folder, "添付の保存先が変わりました");
        match fs::OpenOptions::new().write(true).create_new(true).open(&dst) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(data) {
                    drop(file);
                    let _ = fs::remove_file(&dst);
                    return Err(error.into());
                }
                if !db.conn.is_autocommit() {
                    db.group_files.borrow_mut().push(dst.clone());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    } else if !dst.exists() {
        let tmp = folder.join(format!(".{}", uid()));
        fs::write(&tmp, data)?;
        fs::rename(tmp, &dst)?;
    }
    ensure!(
        !dst.is_symlink() && (if group.is_some() || !portrait { group_bytes(&dst, true)? } else { bytes(&dst)? }) == data,
        "保存済みの画像が変更されています"
    );
    Ok(dst)
}
pub fn verify(path: &Path) -> Result<Vec<u8>> {
    let data = if path.parent().and_then(Path::file_name).is_some_and(|p|p=="attachments"){ group_bytes(path,true)? } else { bytes(path)? };
    let name = format!("{:x}.{}", Sha256::digest(&data), image_type(&data)?);
    ensure!(
        path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            n == name
                || (path
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|p| p == "portraits")
                    && n.strip_prefix('.') == Some(name.as_str()))
        }),
        "添付画像の内容が一致しません"
    );
    Ok(data)
}
pub(super) fn is_image_attachment(path: &Path) -> bool {
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    matches!(&*ext, "png" | "jpg" | "jpeg" | "webp" | "gif")
}

pub fn preserve(db: &Store, p: &V) -> Result<V> {
    preserve_limit(db,p,20)
}
pub(crate) fn preserve_limit(db: &Store,p:&V,limit:usize)->Result<V>{
    let mut out = p.clone();
    let Some(files) = p["attachments"].as_array() else {
        ensure!(p["attachments"].is_null(), "添付を確認してください");
        return Ok(out);
    };
    ensure!(files.len() <= limit, "添付は{limit}件までです");
    let mut saved = vec![];
    let mut size = 0;
    for file in files {
        let path = Path::new(file.as_str().context("添付先を確認してください")?);
        ensure!(
            path.is_absolute() && path.is_file(),
            "添付先が見つかりません"
        );
        if !is_image_attachment(path) {
            continue;
        }
        let folder = db.root.join("attachments");
        let data = if path.parent() == Some(folder.as_path()) {
            ensure!(!folder.is_symlink(), "保存先がリンクです");
            verify(path)?
        } else {
            group_bytes(path,false)?
        };
        size += data.len();
        ensure!(size <= MESSAGE_IMAGE_BYTES, "画像は合計64 MiBまでです");
        saved.push(keep(&db.root.join("attachments"), &data, false, None)?);
    }
    out["attachments"] = json!(saved);
    Ok(out)
}

fn committed_group_image(folder: &Path, path: &Path) -> Result<()> {
    let name = path.file_name().and_then(|name| name.to_str()).context("添付先を確認してください")?;
    ensure!(path.parent() == Some(folder) && folder.join(name) == path
        && !folder.is_symlink() && folder.resolved()? == folder && path.resolved().ok().as_deref() == Some(path),
        "保存済みの画像が見つからないか、保存先が変わりました");
    ensure!(name.split_once('.').is_some_and(|(hash, extension)| hash.len() == 64
        && hash.bytes().all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
        && matches!(extension, "png" | "jpg" | "webp" | "gif")), "画像の保存が完了していません");
    Ok(())
}

// Another machine cannot ask this host to import an arbitrary local path.
pub(super) fn check_paired_group_images(db: &Store, params: &V) -> Result<()> {
    let folder = db.root.join("attachments");
    for key in ["attachments", "images"] {
        let Some(images) = params[key].as_array() else { continue };
        ensure!(images.len() <= 20, "添付は20件までです");
        for image in images {
            let path = Path::new(image.as_str().context("添付先を確認してください")?);
            committed_group_image(&folder, path)?;
        }
    }
    Ok(())
}

pub(super) fn verify_group(db: &Store, path: &Path) -> Result<Vec<u8>> {
    committed_group_image(&db.root.join("attachments"), path)?;
    let data = group_bytes(path, true)?;
    let name = format!("{:x}.{}", Sha256::digest(&data), image_type(&data)?);
    ensure!(path.file_name().and_then(|n| n.to_str()) == Some(name.as_str()), "添付画像の内容が一致しません");
    Ok(data)
}

pub(super) fn preserve_group(db: &Store, params: &V) -> Result<V> {
    // The receiving transport sets this restriction. It travels with a
    // forwarded request until the room has checked for a committed nonce.
    if params.yes("_pairedGroupImages") {
        check_paired_group_images(db, params)?;
    }

    let mut out = params.clone();
    let Some(files) = params["attachments"].as_array() else {
        ensure!(params["attachments"].is_null(), "添付を確認してください");
        return Ok(out);
    };
    ensure!(files.len() <= 20, "添付は20件までです");
    if files.is_empty() { return Ok(out); }
    let folder = db.root.join("attachments");
    if folder.try_exists()? {
        ensure!(!folder.is_symlink() && folder.resolved()? == folder, "添付の保存先が変わりました");
    }
    let mut sources = BTreeMap::<&Path, Vec<u8>>::new();
    let mut order = vec![];
    let mut total = 0;
    for value in files {
        let path = Path::new(value.as_str().context("添付先を確認してください")?);
        ensure!(path.is_absolute() && value.as_str().is_some_and(|s|s.encode_utf16().count()<=4096),
            "添付先を確認してください");
        let stored = path.starts_with(&folder);
        if stored {
            committed_group_image(&folder, path)?;
        } else if !is_image_attachment(path) {
            ensure!(params["images"].is_null(), "画像ファイルを指定してください");
            // Existing local CLI callers can include paths to other regular files in the body.
            ensure!(path.is_file(), "添付先が見つかりません");
            continue;
        }
        let data = match sources.entry(path) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let data = if stored {
                    verify_group(db, path)?
                } else {
                    let data = group_bytes(path, false)?;
                    image_type(&data)?;
                    data
                };
                entry.insert(data)
            }
        };
        total += data.len();
        ensure!(total <= GROUP_TOTAL_BYTES, "画像は合計64 MiBまでです");
        order.push(path);
    }
    let saved = sources.iter()
        .map(|(&path, data)| Ok((path, keep(&folder, data, false, Some(db))?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    out["attachments"] = json!(order.into_iter().map(|path| &saved[path]).collect::<Vec<_>>());
    Ok(out)
}

pub fn portraits(p: &V) -> Result<PathBuf> {
    let app = p.field("home", 4096)?;
    let path = if Path::new(app).is_absolute() {
        PathBuf::from(app)
    } else {
        ensure!(cfg!(unix), "Windows の絶対パスを指定してください");
        let output = Command::new("wslpath").args(["-u", app]).output()?;
        ensure!(output.status.success(), "Windows の保存先がありません");
        PathBuf::from(String::from_utf8(output.stdout)?.trim())
    };
    let folder = path.join("mods/bots");
    ensure!(
        folder.is_absolute() && !folder.is_symlink() && folder.join("mod.json").is_file(),
        "Bots の配置先がありません"
    );
    Ok(folder.join("portraits"))
}
pub fn store_portrait(p: &V, data: &[u8]) -> Result<String> {
    let dst = keep(&portraits(p)?, data, true, None)?;
    Ok(dst.file_name().unwrap().to_str().context("画像名")?.into())
}
pub fn portrait(p: &V) -> Result<V> {
    let path = Path::new(p.field("path", 4096)?);
    if p.yes("profile") || p.yes("folderIcon") { return picture::prepare(p, path); }
    let data = bytes(path)?;
    Ok(json!({"portrait":store_portrait(p,&data)?}))
}
pub fn valid_portrait(name: &str) -> bool {
    name.is_empty()
        || name
            .strip_prefix('.')
            .unwrap_or(name)
            .split_once('.')
            .is_some_and(|(id, ext)| {
                id.len() == 64
                    && id.bytes().all(|b| b.is_ascii_hexdigit())
                    && matches!(ext, "jpg" | "gif" | "png" | "webp")
            })
}
// Skills are explicit, reversible links. Never overwrite local or template material.
pub fn sources(b: &V) -> Result<BTreeMap<String, PathBuf>> {
    let mut out = BTreeMap::new();
    if b.s("project").is_empty() || !Path::new(b.s("project")).is_dir() {
        return Ok(out);
    }
    let root = Path::new(b.s("project")).resolved()?;
    for rel in [".agents/skills", ".claude/skills", "skills"] {
        let dir = root.join(rel);
        if !dir.is_dir() || !dir.resolved()?.starts_with(&root) {
            continue;
        }
        for entry in fs::read_dir(dir)? {
            let e = entry?;
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || !e.path().join("SKILL.md").is_file() {
                continue;
            }
            let path = e.path().resolved()?;
            if path.starts_with(&root) && path.join("SKILL.md").resolved()?.starts_with(&path) {
                out.entry(name).or_insert(path);
            }
        }
    }
    Ok(out)
}
pub fn skills(db: &Store, p: &V, link: Option<bool>) -> Result<V> {
    let b = db.bot(p.s("bot"))?;
    let src = sources(&b)?;
    let folder = Path::new(b.s("home")).join("skills");
    ensure!(
        folder.is_dir() && !folder.is_symlink(),
        "スキルの保存先を確認してください"
    );
    // Project-wide subscriptions are independent of legacy, individually
    // selected skills. Only the latter follow changes of the working project.
    let subscriptions = db.rows(
        "SELECT name,path FROM bot_skill_links WHERE bot=?",
        [b.s("id")],
    )?;
    let subscribed = |name: &std::ffi::OsStr, path: &Path| {
        subscriptions.iter().any(|row| {
            name == std::ffi::OsStr::new(row.s("name")) && path == Path::new(row.s("path"))
        })
    };
    if let Some(link) = link {
        ensure!(p["revision"] == b["revision"], "設定が更新されました");
        let name = p.field("name", 255)?;
        ensure!(
            !name.starts_with('.') && !name.contains(['/', '\\', ':']),
            "スキル名を確認してください"
        );
        let dst = folder.join(name);
        if link {
            let source = src.get(name).context("プロジェクトのスキルがありません")?;
            ensure!(
                p.s("source") == source.to_string_lossy(),
                "接続先が変わりました"
            );
            symlink(source, dst)?;
        } else {
            ensure!(
                !subscribed(name.as_ref(), Path::new(p.s("source"))),
                "提供元のプロジェクトから解除してください"
            );
            ensure!(
                platform::link_target(&dst)?.to_string_lossy() == p.s("source"),
                "リンク先が変わりました"
            );
            platform::unlink_dir(dst)?;
        }
        db.exec(
            "UPDATE bots SET revision=revision+1 WHERE id=?",
            [b.s("id")],
        )?;
    }
    let mut options = vec![];
    for (name, path) in src {
        let dst = folder.join(&name);
        if dst
            .symlink_metadata()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        {
            options.push(json!({"name":name,"source":path,"linked":false}));
        }
    }
    for e in fs::read_dir(folder)? {
        let e = e?;
        if let Ok(target) = platform::link_target(&e.path()) {
            if subscribed(&e.file_name(), &target) {
                continue;
            }
            options.push(json!({"name":e.file_name().to_str(),"source":target,"linked":true}));
        }
    }
    Ok(json!({"skills":options}))
}

// Only the owner can request discovery. Leave role and memory untouched until preview.
pub fn discover() -> Result<V> {
    let home = platform::home()?;
    let app_path = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    Ok(discover_in(
        &home,
        app_path("OPENCLAW_STATE_DIR"),
        app_path("HERMES_HOME").or_else(|| {
            if !cfg!(windows) { return None; }
            app_path("LOCALAPPDATA").map(|p| p.join("hermes")).filter(|p| dir(p))
        }),
    ))
}
fn dir(path: &Path) -> bool {
    path.is_absolute() && path.is_dir() && path.resolved().is_ok_and(|p| p == path)
}
fn children(root: &Path) -> Vec<String> {
    if !dir(root) {
        return vec![];
    }
    let mut ids = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|p| p.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|p| p.file_name().into_string().ok())
        .filter(|id| !id.starts_with('.') && !id.contains(char::is_control))
        .collect::<Vec<_>>();
    ids.sort();

    ids
}
fn identity(folder: &Path) -> Option<String> {
    let file = folder.join("IDENTITY.md");
    if file.is_symlink() || !file.is_file() || file.metadata().ok()?.len() > 32768 {
        return None;
    }
    fs::read_to_string(file).ok()?.lines().find_map(|line| {
        let (label, name) = line.split_once(':')?;
        let name = name.trim_matches([' ', '\t', '*']);
        (label
            .trim_matches([' ', '\t', '*', '-'])
            .eq_ignore_ascii_case("name")
            && !name.is_empty()
            && name.chars().count() <= 120
            && !name.starts_with('(')
            && !name.contains(char::is_control))
        .then(|| name.into())
    })
}
fn discover_in(home: &Path, claw: Option<PathBuf>, hermes: Option<PathBuf>) -> V {
    let mut result = Vec::new();
    let mut roots = Vec::new();
    let mut add = |app: &str, agent: &str, name: &str, path: &Path| {
        result.push(json!({"app":app,"agent":agent,"name":name,"path":path}));
    };
    if let Some(root) = claw
        .into_iter()
        .chain([".openclaw", ".clawdbot", ".moltbot"].map(|d| home.join(d)))
        .find(|p| dir(p))
    {
        roots.push(json!({"app":"openclaw","home":root,"bots":[]}));
        let mut ids = children(&root.join("agents"));
        if ids.is_empty() && dir(&root.join("workspace")) {
            ids.push("main".into());
        }
        for id in ids.into_iter().take(24) {
            let ws = root.join("workspace");
            let Some(path) = (id == "main")
                .then(|| ws.clone())
                .into_iter()
                .chain([
                    root.join(format!("workspace-{id}")),
                    ws.join(&id),
                    root.join("agents").join(&id),
                ])
                .find(|p| dir(p))
            else {
                continue;
            };
            let label = if path == root.join("agents").join(&id) {
                None
            } else {
                identity(&path)
            }.unwrap_or_else(|| candidate_name(&id));
            add("OpenClaw", &id, &label, &path);
        }
    }
    let mut h = hermes.unwrap_or_else(|| home.join(".hermes"));
    if h.parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n == "profiles")
    {
        h.pop();
        h.pop();
    }
    if dir(&h) { roots.push(json!({"app":"hermes","home":h,"bots":[]})); }
    let profiles = h.join("profiles");
    let mut count = 0;
    for (name, p) in std::iter::once(("default".to_owned(), h.clone())).chain(
        children(&profiles).into_iter().map(|name| {
            let path = profiles.join(&name);
            (name, path)
        }),
    ) {
        if dir(&p)
            && ["SOUL.md", "config.yaml"]
                .iter()
                .any(|n| p.join(n).symlink_metadata().is_ok_and(|m| m.is_file()))
        {
            let label = if p == h { "Hermes".to_owned() } else { candidate_name(&name) };
            add("Hermes", &name, &label, &p);
            count += 1;
            if count == 24 {
                break;
            }
        }
    }
    let openbot = home.join("OpenBot/Agents");
    let data = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from).filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join("AppData/Roaming"))
    } else {
        env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"))
    }.join("OpenBot");
    if dir(&data) || dir(&openbot) {
        roots.push(json!({"app":"openbot","home":data,"bots":[]}));
    }
    for name in children(&openbot).into_iter().take(24) {
        let id = name.strip_prefix("agent-").or_else(|| name.strip_prefix("bot-")).unwrap_or(&name);
        let label = if id.as_bytes().get(..14).is_some_and(|part|
            part.iter().enumerate().all(|(i, b)| if i == 8 || i == 13 { *b == b'-' } else { b.is_ascii_hexdigit() })) {
            "OpenBot agent".to_owned()
        } else {
            candidate_name(id)
        };
        add("OpenBot", &name, &label, &openbot.join(&name));
    }
    json!({"sources":result,"apps":roots})
}

fn candidate_name(id: &str) -> String {
    let words = id.split(['-', '_']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let mut chars = words.trim().chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => id.to_owned(),
    }
}

#[test]
fn discovery_checks_known_folders_only() -> Result<()> {
    let tmp = env::temp_dir().join(uid());
    fs::create_dir(&tmp)?;
    let ws = tmp.join(".openclaw/workspace");
    fs::create_dir_all(&ws)?;
    fs::write(ws.join("IDENTITY.md"), "- **Name:**  星\nSecret example")?;
    let h = tmp.join(".hermes/profiles/朝");
    fs::create_dir_all(&h)?;
    fs::write(h.join("SOUL.md"), "private role")?;
    symlink(&h, tmp.join(".hermes/profiles/ignored"))?;
    fs::create_dir_all(tmp.join("OpenBot/Agents/bot-収集"))?;
    let names = discover_in(&tmp, None, Some(h.clone()));
    assert_eq!(names["sources"].as_array().unwrap().len(), 3);
    for (i, name) in ["星", "朝", "収集"].iter().enumerate() {
        assert_eq!(names["sources"][i]["name"], *name);
    }
    assert!(!names.to_string().contains("private"));
    assert_eq!(notes(&h, true)?["role"], "private role");
    fs::remove_dir_all(tmp)?;
    Ok(())
}

// Never wake another distribution or traverse an arbitrary UNC share to
// populate the settings picker. A local repository on that host is scanned there.
pub(super) fn inaccessible_project(key: &str) -> Option<&'static str> {
    let path = key.replace('\\', "/").to_ascii_lowercase();
    let unc = path.strip_prefix("//?/unc/").or_else(||path.strip_prefix("//"));
    if let Some(rest) = unc.and_then(|v| v.strip_prefix("wsl$/").or_else(||v.strip_prefix("wsl.localhost/"))) {
        #[cfg(windows)]
        return wsl::blocked(rest);
        #[cfg(not(windows))]
        { let _ = rest; return Some("wsl"); }
    }
    if path.starts_with("ssh://") || path.starts_with("ssh:") { return Some("ssh"); }
    if path.starts_with("//") { return Some("remote"); }
    if path.as_bytes().get(1..3) == Some(b":/") {
        if !cfg!(windows) { return Some("remote"); }
        if let Err(error)=Path::new(&path[..3]).metadata() {
            return Some(if error.kind()==io::ErrorKind::NotFound || matches!(error.raw_os_error(),Some(15|21)) {"drive"}else{"unread"});
        }
    } else if cfg!(windows) && path.starts_with('/') {
        return Some("remote");
    }
    None
}

pub fn projects(db: &Store, p: &V) -> Result<V> {
    if !p["callerSessionId"].is_null() || !p["_probeActor"].is_null(){
        let cid=arguments::chat(db,p.field("callerSessionId",300)?)?;
        let c=db.chat(cid.as_str().context("会話を確認してください")?)?;
        ensure!(!c.yes("closed") && c["bot"]==p["bot"] && c["room"].is_null() &&
            matches!(c.s("kind"),"home"|"chat"),"このボットの会話を指定してください");
    }
    let mut projects = Vec::<V>::new();
    let mut selected = Vec::new();
    let mut registrations = V::Null;
    let mut own = V::Null;
    let mut dirs = p["projects"].as_array().or_else(||p["repoIds"].as_array()).cloned().unwrap_or_default();
    ensure!(dirs.len() <= 100, "プロジェクト数を確認してください");
    let mut disabled=V::Null;
    if let Some(id) = p["bot"].as_str() {
        let b = db.bot(id)?;
        if !p.yes("projectsOnly") {
            homes::check(&b)?;
            own = own_skills(db,&b);
        }
        if p.yes("ownOnly") {
            ensure!(!p.yes("projectsOnly") && dirs.is_empty(), "スキルの範囲を確認してください");
            return Ok(json!({"projects":[],"own":own}));
        }
        let prefs: V = serde_json::from_str(b.s("preferences")).unwrap_or_default();
        registrations=prefs["skillRegistrations"].clone();
        selected = prefs["skillProjects"].as_array().cloned().unwrap_or_default();
        let allowed=projects::get(db,b.s("project"))?;
        let sources=projects::source_members(db,&allowed)?;
        if !p["_probeActor"].is_null() || !p["callerSessionId"].is_null(){
            let permitted=|path:&V| selected.contains(path) || !b.s("project").is_empty() && (
                path==&b["project"] || path==&allowed["id"] || sources.contains(path) ||
                allowed["members"].as_array().into_iter().flatten().any(|m|path==&m["id"] || path==&m["path"]));
            ensure!(dirs.iter().all(permitted),"選択済みのプロジェクトを指定してください");
        }
        if !b.s("project").is_empty() {
            let spec=allowed;
            disabled=spec["config"]["disabledSkills"].clone();
            let mut ordered = vec![];
            for path in spec["members"].as_array().into_iter().flatten().map(|m| &m["path"])
                .chain(std::iter::once(&b["project"]))
                .chain(sources.iter())
                .chain(prefs["skillProjects"].as_array().into_iter().flatten())
                .chain(dirs.iter()) {
                if !ordered.contains(path) { ordered.push(path.clone()); }
            }
            if !p.yes("projectsOnly") { dirs = ordered; }
        } else if p["repoIds"].is_null() {
            for path in prefs["skillProjects"].as_array().into_iter().flatten() {
                if !dirs.contains(path) { dirs.push(path.clone()); }
            }
        }
    }
    let mut seen = std::collections::BTreeMap::<PathBuf, usize>::new();
    for dir in dirs.into_iter().take(100) {
        let key = dir.as_str().context("作業場所を確認してください")?;
        if let Some(status) = inaccessible_project(key) {
            projects.push(json!({"repoId":key,"name":key,"skillsDir":null,"status":status,"skills":[],"unread":true}));
            continue;
        }
        let Some(path)=catalog::skill_path(db,key,&registrations)? else {
            projects.push(json!({"repoId":key,"name":key,"skillsDir":null,"status":"missing","skills":[]}));
            continue;
        };
        if let Some(status) = path.to_str().and_then(inaccessible_project) {
            projects.push(json!({"repoId":key,"name":key,"skillsDir":null,"status":status,"skills":[],"unread":true}));
            continue;
        }
        if !path.is_dir() {
            projects.push(
                json!({"repoId":key,"name":key,"skillsDir":null,"status":"missing","skills":[]}),
            );
            continue;
        }
        let root = path.resolved()?;
        if let Some(&index) = seen.get(&root) {
            let row = &mut projects[index];
            if selected.contains(&dir) && !selected.contains(&row["repoId"]) {
                row["repoId"] = dir.clone();
            }
            let ids = row["repoIds"].as_array_mut().unwrap();
            if !ids.contains(&dir) { ids.push(dir); }
            continue;
        }
        seen.insert(root.clone(), projects.len());
        let Ok((skills_dir, mut skills)) = project_skills(&root) else {
            projects.push(json!({"folder":root,"repoId":key,"repoIds":[key],"name":key,"skillsDir":null,
                "status":"unread","skills":[],"unread":true}));
            continue;
        };
        skills.retain(|row| disabled[row.s("name")]!=true);
        for row in &mut skills {
            row.as_object_mut().unwrap().remove("folder");
        }
        projects.push(json!({"folder":root,"name":root.file_name().and_then(|v|v.to_str()).unwrap_or(key),"repoId":key,"repoIds":[key],"status":"local","skillsDir":skills_dir,"skills":skills}));
    }
    let mut result = json!({"projects":projects});
    if !own.is_null() {
        result["own"] = own;
    }
    Ok(result)
}

// Read declared skill metadata only. A linked directory may point at a
// shared skill, but the SKILL.md itself must be an ordinary bounded file.
mod skill;
mod own_links;
pub(super) use own_links::{repair_own_links,own_skill_folders};
pub(super) fn declared_skill(path: &Path) -> Option<V> {
    skill::read(path)
}
// A directory at depth four is the deepest allowed parent of SKILL.md.
// Resolve once per path to break cycles, including directory junctions on Windows.
fn walk_skills(
    dir: &Path,
    depth: u8,
    synced: Option<&Path>,
    visited: &mut std::collections::BTreeSet<PathBuf>,
    out: &mut Vec<V>,
) -> Result<()> {
    let root = dir.resolved()?;
    if synced.is_some_and(|p| root.starts_with(p) && p != root)
        || !visited.insert(root.clone())
    {
        return Ok(());
    }
    if let Some(skill) = declared_skill(&root) {
        out.push(skill);
    }
    if depth == 4 {
        return Ok(());
    }
    for entry in fs::read_dir(root)? {
        let file = entry?;
        let path = file.path();
        let name=file.file_name();
        let name=name.to_string_lossy();
        if matches!(&*name,"SKILL.md"|".trash"|".staging") ||
            name.strip_prefix('.').is_some_and(|n|n.rfind(".orca-").is_some_and(|i|i>0)) {continue;}
        if path.is_dir() {
            walk_skills(&path, depth + 1, synced, visited, out)?;
        }
    }
    Ok(())
}
pub(super) fn project_skills(root: &Path) -> Result<(V, Vec<V>)> {
    ensure!(
        dir(root),
        "スキルのプロジェクトの場所が変わりました。登録先を確認してください。"
    );
    let synced = root.join(".claude/skills/synced").resolved().ok();
    for rel in [".agents/skills", ".claude/skills"] {
        let dir = root.join(rel);
        if !dir.try_exists()? || !dir.is_dir() {
            continue;
        }
        let mut rows = vec![];
        walk_skills(
            &dir,
            0,
            synced.as_deref(),
            &mut Default::default(),
            &mut rows,
        )?;
        if !rows.is_empty() {
            rows.sort_by(|a, b| (a.s("name"), a.s("folder")).cmp(&(b.s("name"), b.s("folder"))));
            return Ok((json!(dir), rows));
        }
    }
    Ok((V::Null, vec![]))
}
fn declared_skills(dir: &Path, home: &Path, own: bool) -> Vec<V> {
    if !own {
        let mut rows=vec![];
        if dir.is_dir(){
            let _=walk_skills(dir,0,None,&mut Default::default(),&mut rows);
        }
        rows.sort_by(|a,b|a.s("name").cmp(b.s("name")));
        return rows;
    }
    let mut folders = BTreeMap::new();
    if !dir.resolved().is_ok_and(|path| path.starts_with(home) && path == dir) {
        return vec![];
    }
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if !e.file_name().to_string_lossy().starts_with('.')
            && e.file_type().is_ok_and(|kind|kind.is_dir())
            && e.path().resolved().is_ok_and(|path| path == e.path())
            && let Some(s) = declared_skill(&e.path())
        {
            folders.insert(s.s("folder").to_owned(), s);
        }
    }
    let mut rows: Vec<V> = folders.into_values().collect();
    rows.sort_by(|a, b| a.s("name").cmp(b.s("name")));
    rows
}
fn own_skills(_db:&Store,bot:&V) -> V {
    let home=Path::new(bot.s("home"));
    let dir = home.join("skills");
    let mut own = declared_skills(&dir, home, true);
    let mut agent_only = Vec::new();
    for name in ["claude", "agents"] {
        for row in declared_skills(&home.join(format!(".{name}/skills")), home, false) {
            #[cfg(any(windows,test))]
            let row=if name=="agents" {
                managed_skills::original(&_db.conn,bot,&row,&own).unwrap_or(row)
            }else{row};
            let found = own
                .iter_mut()
                .chain(agent_only.iter_mut())
                .find(|s| s["folder"] == row["folder"]);
            if let Some(s) = found {
                if s["loadedBy"].is_null() {
                    s["loadedBy"] = json!([]);
                }
                s["loadedBy"].as_array_mut().unwrap().push(json!(name));
            } else {
                let mut skill = row;
                skill["loadedBy"] = json!([name]);
                agent_only.push(skill);
            }
        }
    }
    for s in &mut own {
        if s["loadedBy"].is_null() {
            s["loadedBy"] = json!([]);
        }
    }
    let display = if !dir.is_dir() && !agent_only.is_empty() {
        home.join(format!(
            ".{}/skills",
            agent_only[0]["loadedBy"][0].as_str().unwrap()
        ))
    } else {
        dir
    };
    let missing = !display.is_dir() || !display.resolved().is_ok_and(|path|path.starts_with(home));
    json!({"skillsDir":display,"skillsDirMissing":missing,"skills":own,"agentOnly":agent_only})
}

// File tab. The caller supplies components relative to the selected bot on
// its own host. Do not turn a remote selection into a UI-host path.
pub fn browse(db: &Store, p: &V) -> Result<V> {
    use std::io::Read;
    let bot = db.bot(p.field("bot", 128)?)?;
    let parts = p["parts"]
        .as_array()
        .context("フォルダーを確認してください")?;
    ensure!(parts.len() <= 20, "階層が深すぎます");
    let valid = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && !s.ends_with([' ', '.'])
            && !s.contains(['/', '\\', ':'])
            && !s.chars().any(char::is_control)
    };
    let mut path = PathBuf::from(bot.s("home"));
    for k in parts {
        let name = k
            .as_str()
            .filter(|s| valid(s))
            .context("ファイル名を確認してください")?;
        path.push(name);
        ensure!(
            !path.is_symlink() && path.resolved()? == path,
            "リンク先は表示できません"
        );
    }
    if !path.is_dir() {
        let file = platform::read_regular(&path, true)?;
        let mut bytes = Vec::new();
        file.take(128 * 1024 + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() <= 128 * 1024,
            "128 KiB までのファイルを表示できます"
        );
        ensure!(!bytes.contains(&0), "テキストのみ表示できます");
        let content = String::from_utf8(bytes).context("UTF-8 のテキストのみ表示できます")?;
        return Ok(json!({"parts":parts, "text":content}));
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(&path)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !valid(&name) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() || !(kind.is_dir() || kind.is_file()) {
            continue;
        }
        entries.push((!kind.is_dir(), name));
        ensure!(
            entries.len() <= 5000,
            "1つのフォルダーに表示できるのは5000件までです"
        );
    }
    entries.sort_unstable();
    let rows = entries
        .into_iter()
        .map(|(file, name)| json!({"name":name, "directory":!file}))
        .collect::<Vec<_>>();
    Ok(json!({"parts":parts,"entries":rows}))
}

// Keep attachments out of the bot home and the module loader. Non-images
// are referenced in the original comment, never decoded as inline images.
pub(super) fn item_reference(path:&Path) -> String {
    let path=path.to_string_lossy();
    format!("@\"{}\"",path.replace('"',"\\\""))
}

pub(super) fn item_document(db:&Store,path:&Path,total:&mut usize)->Result<PathBuf>{
    use std::io::Read;
    fn data(path:&Path,limit:usize)->Result<Vec<u8>> {
        let mut bytes=Vec::new();
        platform::read_regular(path,true)?.take(limit as u64+1).read_to_end(&mut bytes)?;
        ensure!(bytes.len()<=limit,"ファイルは合計20 MBまでです");
        Ok(bytes)
    }
    let content=data(path,MESSAGE_IMAGE_BYTES.saturating_sub(*total))?;
    *total+=content.len();
    let folder=db.root.join("item-files");
    ensure!(!folder.is_symlink(),"保存先がリンクです");
    fs::create_dir_all(&folder)?;
    ensure!(folder.resolved()?==folder,"保存先を確認してください");
    let name=path.file_name().and_then(|s|s.to_str()).context("添付ファイル名を確認してください")?;
    ensure!(!name.chars().any(char::is_control) && !name.contains(['/', '\\', ':']), "添付ファイル名を確認してください");
    let dest=folder.join(format!("{:x}-{}.bin",Sha256::digest(&content),cut(name,80)));
    ensure!(!dest.is_symlink(),"保存先がリンクです");
    if !dest.exists() {
        let temp=folder.join(format!(".{}",uid()));
        let mut file=fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        std::io::Write::write_all(&mut file,&content)?;
        drop(file);
        fs::rename(&temp,&dest)?;
    }
    ensure!(data(&dest,content.len())?==content,"添付ファイルが変更されました");
    Ok(dest)
}

pub(crate) type Offline = BTreeMap<String, (&'static str, String)>;

pub(crate) fn skill_status(db:&Store,keys:&[String],status_of:impl Fn(&str)->Option<&'static str>)->Result<(Vec<String>,Offline)> {
    let mut unread=vec![];
    let mut offline=Offline::new();
    for key in keys {
        let registered=if Path::new(key).is_absolute() {None}else{projects::registered_path(db,key)?};
        let path=registered.as_ref().and_then(|p|p.to_str()).unwrap_or(key);
        match status_of(path) {
            Some(status @ ("drive"|"offline"))=>{
                let name=path.trim_end_matches(['/','\\']).rsplit(['/','\\']).next().unwrap_or("");
                offline.insert(key.clone(),(status,context::inline(name,80)));
            }
            Some("wsl"|"unread"|"stopped")=>unread.push(key.clone()),
            _=>()
        }
    }
    Ok((unread,offline))
}

#[cfg(test)]
pub(super) fn offline_note(db:&Store,b:&V,c:&V)->Result<()> {
    offline_note_with(db,b,c,inaccessible_project)
}

#[cfg(test)]
pub(super) fn offline_note_with(db:&Store,b:&V,c:&V,status_of:impl Fn(&str)->Option<&'static str>)->Result<()> {
    let (_,ids)=skill_status(db,&catalog::effective_skill_ids(db,b)?,status_of)?;
    publish_offline(db,b,c,&ids)
}

// Only an accepted owner turn with a free notice row consumes the launch note.
pub(super) fn publish_offline(db:&Store,b:&V,c:&V,ids:&Offline)->Result<()> {
    if b["id"]!=c["bot"] || c["room"].is_string() || !matches!(c.s("kind"),"home"|"chat") {return Ok(())}
    if ids.is_empty(){return Ok(())}
    let signature=hash(&json!(ids.keys().collect::<Vec<_>>()).to_string());
    let card=json!({"offlineSkills":signature}).to_string();
    if db.has("SELECT 1 FROM messages WHERE chat=? AND purpose='skill-offline' AND card=?",params![c["id"],card])?{return Ok(())}
    let mut labels=vec![];
    for (kind,label) in [("offline","WSL"),("drive","ドライブ")]{
        let names=ids.values().filter_map(|(status,name)|(*status==kind).then_some(name.as_str())).collect::<Vec<_>>();
        if !names.is_empty(){labels.push(format!("{label}（{}）",names.join("、")));}
    }
    let message=db.add(c.s("id"),"system",&format!("{} に接続できず、一部のスキルを省きました。",labels.join("・")),
        false,&json!({"purpose":"skill-offline"}))?;
    db.exec("UPDATE messages SET card=? WHERE id=?",params![card,message])?;
    Ok(())
}
