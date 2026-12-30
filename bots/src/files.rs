//! Only explicit owner operations import files. Keep the original bytes for a delayed delivery.
use super::*;
use platform::symlink;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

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
    ensure!(
        path.is_absolute()
            && !path.is_symlink()
            && path.is_file()
            && path.metadata()?.len() <= 10_000_000,
        "画像のパスまたは容量を確認してください（上限10 MB）"
    );
    let data = fs::read(path)?;
    ensure!(data.len() <= 10_000_000, "画像が大きすぎます");
    Ok(data)
}
fn keep(folder: &Path, data: &[u8], portrait: bool) -> Result<PathBuf> {
    let ext = image_type(data)?;
    // Herdr reloads the whole mod if it sees a new asset under mods/.
    // A dot-prefixed, content-addressed file leaves open drafts intact.
    let prefix = if portrait { "." } else { "" };
    let name = format!("{prefix}{:x}.{ext}", Sha256::digest(data));
    ensure!(!folder.is_symlink(), "保存先がリンクです");
    fs::create_dir_all(folder)?;
    let dst = folder.join(&name);
    if !dst.exists() {
        let tmp = folder.join(format!(".{}", uid()));
        fs::write(&tmp, data)?;
        fs::rename(tmp, &dst)?;
    }
    ensure!(
        !dst.is_symlink() && bytes(&dst)? == data,
        "保存済みの画像が変更されています"
    );
    Ok(dst)
}
pub fn verify(path: &Path) -> Result<Vec<u8>> {
    let data = bytes(path)?;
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
pub fn preserve(db: &Store, p: &V) -> Result<V> {
    let mut out = p.clone();
    let Some(files) = p["attachments"].as_array() else {
        ensure!(p["attachments"].is_null(), "添付を確認してください");
        return Ok(out);
    };
    ensure!(files.len() <= 20, "添付は20件までです");
    let mut saved = vec![];
    let mut size = 0;
    for file in files {
        let path = Path::new(file.as_str().context("添付先を確認してください")?);
        ensure!(
            path.is_absolute() && path.is_file(),
            "添付先が見つかりません"
        );
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if !matches!(&*ext, "png" | "jpg" | "jpeg" | "webp" | "gif") {
            continue;
        }
        let data = bytes(path)?;
        size += data.len();
        ensure!(size <= 20000000, "画像は合計20 MBまでです");
        saved.push(keep(&db.root.join("attachments"), &data, false)?);
    }
    out["attachments"] = json!(saved);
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
    let dst = keep(&portraits(p)?, data, true)?;
    Ok(dst.file_name().unwrap().to_str().context("画像名")?.into())
}
pub fn portrait(p: &V) -> Result<V> {
    let data = bytes(Path::new(p.field("path", 4096)?))?;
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
        app_path("HERMES_HOME"),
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
    ids.truncate(24);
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
    let mut add = |app: &str, name: &str, path: &Path| {
        result.push(json!({"app":app,"name":name,"path":path}));
    };
    if let Some(root) = claw
        .into_iter()
        .chain([".openclaw", ".clawdbot", ".moltbot"].map(|d| home.join(d)))
        .find(|p| dir(p))
    {
        let mut ids = children(&root.join("agents"));
        if ids.is_empty() && dir(&root.join("workspace")) {
            ids.push("main".into());
        }
        for id in ids {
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
            add("OpenClaw", identity(&path).as_deref().unwrap_or(&id), &path);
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
    let profiles = h.join("profiles");
    let mut count = 0;
    for (name, p) in std::iter::once(("Hermes".to_owned(), h)).chain(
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
            add("Hermes", &name, &p);
            count += 1;
            if count == 24 {
                break;
            }
        }
    }
    let openbot = home.join("OpenBot/Agents");
    for name in children(&openbot) {
        let label = name
            .strip_prefix("agent-")
            .or_else(|| name.strip_prefix("bot-"))
            .unwrap_or(&name);
        add(
            "OpenBot",
            if Uuid::parse_str(label).is_ok() {
                "OpenBot agent"
            } else {
                label
            },
            &openbot.join(&name),
        );
    }
    json!({"sources":result})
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

pub fn projects(db: &Store, p: &V) -> Result<V> {
    let mut projects = vec![];
    let mut own = V::Null;
    let mut dirs = p["projects"].as_array().cloned().unwrap_or_default();
    if let Some(id) = p["bot"].as_str() {
        let b = db.profile(db.bot(id)?)?;
        own = own_skills(Path::new(b.s("home")));
        if p["repoIds"].is_null() && !b.s("project").is_empty() && !dirs.contains(&b["project"]) {
            dirs.push(b["project"].clone());
        }
    }
    ensure!(dirs.len() <= 100, "プロジェクト数を確認してください");
    for dir in dirs {
        let key = dir.as_str().context("作業場所を確認してください")?;
        let path = if Path::new(key).is_absolute() {
            PathBuf::from(key)
        } else {
            let candidate=db.rows("SELECT project FROM bots WHERE id=?1 AND project!='' UNION SELECT folder FROM workspaces WHERE space=?1",[key])?.pop().unwrap_or_default();
            PathBuf::from(candidate.s("project"))
        };
        if !path.is_dir() {
            projects.push(
                json!({"repoId":key,"name":key,"skillsDir":null,"status":"missing","skills":[]}),
            );
            continue;
        }
        let root = path.resolved()?;
        let (skills_dir, mut skills) = project_skills(&root)?;
        for row in &mut skills {
            row.as_object_mut().unwrap().remove("folder");
        }
        projects.push(json!({"folder":root,"name":root.file_name().and_then(|v|v.to_str()).unwrap_or(key),"repoId":key,"status":"local","skillsDir":skills_dir,"skills":skills}));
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
pub(super) fn declared_skill(path: &Path) -> Option<V> {
    skill::read(path)
}
// A directory at depth four is the deepest allowed parent of SKILL.md.
// Resolve once per path to break cycles, including directory junctions on Windows.
fn walk_skills(
    dir: &Path,
    depth: u8,
    boundary: &Path,
    synced: Option<&Path>,
    visited: &mut std::collections::BTreeSet<PathBuf>,
    out: &mut Vec<V>,
) -> Result<()> {
    let root = dir.resolved()?;
    if root == boundary
        || !root.starts_with(boundary)
        || synced.is_some_and(|p| root.starts_with(p))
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
        let name = file.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = file.path();
        if path.is_dir() {
            walk_skills(&path, depth + 1, boundary, synced, visited, out)?;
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
            root,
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
fn declared_skills(dir: &Path) -> Vec<V> {
    let mut folders = BTreeMap::new();
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if !e.file_name().to_string_lossy().starts_with('.')
            && let Some(s) = declared_skill(&e.path())
        {
            folders.insert(s.s("folder").to_owned(), s);
        }
    }
    let mut rows: Vec<V> = folders.into_values().collect();
    rows.sort_by(|a, b| a.s("name").cmp(b.s("name")));
    rows
}
fn own_skills(home: &Path) -> V {
    let dir = home.join("skills");
    let mut own = declared_skills(&dir);
    let mut agent_only = Vec::new();
    for name in ["agents", "claude"] {
        for row in declared_skills(&home.join(format!(".{name}/skills"))) {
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
    json!({"skillsDir":display,"skills":own,"agentOnly":agent_only})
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
