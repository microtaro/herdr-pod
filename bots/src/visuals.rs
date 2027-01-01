//! Chat visuals live on the execution host, outside the working tree.
use super::*;
use regex::Regex;
use std::{io::Read, sync::LazyLock};

const SKILL: &str = include_str!("../skills/pod-chat-visuals/SKILL.md");
const SCRATCH: &str = "HERDR_POD_CHAT_SCRATCH_DIR";
const LIMIT: usize = 512 * 1024;

fn checked_dir(path: &Path, create: bool) -> Result<(u64, u64)> {
    if create {
        match platform::private_dir(path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            other => other?,
        }
    }
    platform::directory_identity(path)
}

fn folder(root: &Path, chat: &str) -> PathBuf {
    root.join("chat-scratch").join(&hash(chat)[..32])
}

fn checked_read(folder: &Path, name: &str, limit: usize) -> Result<String> {
    let parent = folder.parent().context("保存先")?;
    let directories = || {
        Ok::<_, anyhow::Error>((
            checked_dir(parent, false)?,
            checked_dir(folder, false)?,
            folder.resolved()?,
        ))
    };
    let original = directories()?;
    let path = folder.join(name);
    let before = platform::file_identity(&path)?;
    let file = platform::read_regular(&path, true)?;
    let meta = file.metadata()?;
    #[cfg(unix)]
    let opened = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let opened = platform::opened_file_identity(&file)?;
    ensure!(
        before == opened
            && meta.len() <= limit as u64
            && directories()? == original
            && path.resolved()?.parent() == Some(original.2.as_path()),
        "保存先または容量を確認してください"
    );
    let mut source = String::new();
    file.take(limit as u64 + 1).read_to_string(&mut source)?;
    ensure!(
        source.len() <= limit
            && !source.contains('\0')
            && platform::file_identity(&path)? == opened
            && directories()? == original,
        "ファイルが変更されています"
    );
    Ok(source)
}

fn prepare_inner(root: &Path, chat: &str) -> Result<V> {
    ensure!(root.is_absolute() && !chat.is_empty(), "保存先");
    // Materialize the manual from this binary, never a client path or the agent's cwd.
    let skills = root.join("bundled-skills");
    checked_dir(&skills, true)?;
    let dir = skills.join(format!("pod-chat-visuals-{}", &hash(SKILL)[..32]));
    checked_dir(&dir, true)?;
    let file = dir.join("SKILL.md");
    match platform::private_file(&file, false) {
        Ok(mut f) => f.write_all(SKILL.as_bytes())?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    ensure!(
        checked_read(&dir, "SKILL.md", SKILL.len())? == SKILL,
        "表示用スキルを確認してください"
    );
    let folder = folder(root, chat);
    checked_dir(folder.parent().unwrap(), true)?;
    checked_dir(&folder, true)?;
    let folder = folder.to_str().context("保存先")?;
    let file = file.to_str().context("スキル")?;
    ensure!(!folder.contains(char::is_control), "保存先");
    Ok(
        json!({"folder":folder,"section":format!("表や報告書を会話に表示するときは、先に {} を読む。この会話の保存先（{SCRATCH}）は {}。以前の会話の保存先は使わない。",json!(file),json!(folder))}),
    )
}

fn prepare(root: &Path, chat: &str, enabled: bool) -> Option<V> {
    if !enabled {
        return None;
    }
    prepare_inner(root, chat)
        .map_err(|_| {
            eprintln!("表示用スキルまたは保存先を準備できないため、会話だけで続行します。")
        })
        .ok()
}

fn personal(c: &V) -> bool {
    matches!(c.s("kind"), "home" | "chat") && c["room"].is_null() && !c.yes("githubScoped")
}

// The same value participates in the live child's reuse check and in its environment.
pub(super) fn configure(root: &Path, c: &V, settings: &mut V) -> Option<String> {
    let enabled = personal(c) && !settings.yes("quiet") && settings["permission"] != "read";
    let visual = prepare(root, c.s("id"), enabled)?;
    settings["chatVisuals"] = json!({"folder":visual["folder"]});
    Some(visual.s("section").to_owned())
}

pub(super) fn environment(cmd: &mut Command, visual: &V) {
    for key in [SCRATCH, "ORCA_CHAT_SCRATCH_DIR", "ORCA_CHAT_VISUALS_DIR"] {
        cmd.env_remove(key);
    }
    if let Some(folder) = visual["folder"].as_str() {
        cmd.env(SCRATCH, folder);
    }
}

static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}][\p{L}\p{N}\p{M}._-]*\.html$").unwrap());
static DEVICE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(con|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³])\.").unwrap());

fn directive(line: &str) -> Option<V> {
    if line.len() > 2048 || line.encode_utf16().count() > 512 || line.starts_with("    ") {
        return None;
    }
    let mut rest = line
        .trim_start_matches(' ')
        .strip_prefix("::orca-visual{")?
        .trim_end_matches([' ', '\t'])
        .strip_suffix('}')?
        .trim_matches([' ', '\t']);
    let mut attrs = std::collections::HashMap::new();
    while !rest.is_empty() {
        let (key, tail) = rest.split_once("=\"")?;
        let (value, tail) = tail.split_once('"')?;
        if key.is_empty()
            || !key.bytes().all(|b| b.is_ascii_lowercase())
            || value.contains(['\\', '\x7f'])
            || value.bytes().any(|b| b < 32)
            || attrs.insert(key, value).is_some()
            || !tail.is_empty() && !tail.starts_with([' ', '\t'])
        {
            return None;
        }
        rest = tail.trim_start_matches([' ', '\t']);
    }
    let file = *attrs.get("file")?;
    let title = attrs.get("title").copied().unwrap_or("").trim();
    if file.encode_utf16().count() > 128
        || !NAME.is_match(file)
        || file.contains("..")
        || DEVICE.is_match(file)
        || title.encode_utf16().count() > 120
    {
        return None;
    }
    Some(json!({"file":file,"title":(!title.is_empty()).then_some(title)}))
}

fn directives(body: &str) -> Vec<V> {
    let mut out = vec![];
    if !body.contains("::orca-visual{") {
        return out;
    }
    let mut fence = None;
    for (index, line) in body.lines().enumerate() {
        if line.starts_with("    ") {
            continue;
        }
        let bare = line.trim_start_matches(' ');
        if let Some(first @ ('`' | '~')) = bare.chars().next() {
            let suffix = bare.trim_start_matches(first);
            let n = bare.len() - suffix.len();
            if let Some((ch, min)) = fence {
                if ch == first && n >= min && suffix.trim_matches([' ', '\t']).is_empty() {
                    fence = None;
                }
            } else if n >= 3 && (first == '~' || !suffix.contains('`')) {
                fence = Some((first, n));
            }
        } else if fence.is_none()
            && let Some(mut item) = directive(line)
        {
            item["line"] = json!(index);
            out.push(item);
            if out.len() == 8 {
                break;
            }
        }
    }
    out
}

pub(super) fn annotate(c: &V, message: &mut V) {
    if personal(c)
        && message["chat"] == c["id"]
        && message["role"] == "agent"
        && message["delivery"] == "saved"
    {
        let items = directives(message.s("body"));
        if !items.is_empty() {
            message["visuals"] = V::Array(items);
        }
    }
}

pub(super) fn open(db: &Store, c: &V, p: &V) -> Result<V> {
    offers::owner(p)?;
    ensure!(
        personal(c)
            && !context::github_chat(db, c.s("id"))?
            && p["expectedChat"].is_object()
            && p.n("id") > 0
            && ["body", "path", "folder", "source"]
                .iter()
                .all(|k| p.get(*k).is_none()),
        "個別の会話と返答を選び直してください"
    );
    let saved = db.one("SELECT chat,body FROM chat_messages WHERE id=? AND chat=? AND role='agent' AND delivery='saved'",
        params![p.n("id"),c["id"]])?;
    let mut result = read(&db.root, saved.s("chat"), saved.s("body"), p)?;
    result["chat"] = saved["chat"].clone();
    result["id"] = p["id"].clone();
    Ok(result)
}

// Rebuild a static document. No source tags, attributes, URLs or script are passed through.
fn preview(source: &str) -> Result<String> {
    let mut out = String::new();
    let mut rest = source;
    let mut stack = vec![];
    let mut hidden = None;
    let mut tags = 0;
    let mut visible = false;
    while !rest.is_empty() {
        let (text, tail) = rest.split_once('<').unwrap_or((rest, ""));
        if hidden.is_none() {
            visible |= !text.trim().is_empty();
            out.push_str(text);
        }
        if tail.is_empty() {
            break;
        }
        let (token, tail) = tail.split_once('>').context("ページの書式")?;
        rest = tail;
        tags += 1;
        ensure!(tags <= 16384, "ページの要素が多すぎます");
        let token = token
            .split_ascii_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches('/')
            .to_ascii_lowercase();
        let closing = token.starts_with('/');
        let tag = token.strip_prefix('/').unwrap_or(&token);
        if let Some(name) = &hidden {
            if closing && name == tag {
                hidden = None;
            }
            continue;
        }
        if !closing
            && matches!(
                tag,
                "head" | "script" | "style" | "iframe" | "svg" | "object" | "template"
            )
        {
            hidden = Some(token);
            continue;
        }
        if !matches!(
            tag,
            "h1" | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "p"
                | "br"
                | "ul"
                | "ol"
                | "li"
                | "table"
                | "thead"
                | "tbody"
                | "tr"
                | "th"
                | "td"
                | "strong"
                | "em"
                | "pre"
                | "code"
        ) {
            continue;
        }
        if closing {
            if stack.last().map(String::as_str) != Some(tag) {
                continue;
            }
            stack.pop();
        } else if tag != "br" {
            ensure!(stack.len() < 48, "ページの入れ子が深すぎます");
            stack.push(token.clone());
        }
        out.push('<');
        out.push_str(&token);
        out.push('>');
    }
    ensure!(visible, "表示できる本文がありません");
    for tag in stack.iter().rev() {
        out.push_str(&format!("</{tag}>"));
    }
    Ok(out)
}

fn read(root: &Path, chat: &str, body: &str, p: &V) -> Result<V> {
    let index = p["index"]
        .as_u64()
        .filter(|&n| n < 8)
        .context("成果物の位置")? as usize;
    let items = directives(body);
    let item = items.get(index).context("返答に成果物がありません")?;
    ensure!(p["file"] == item["file"], "返答が変わりました");
    let source = checked_read(&folder(root, chat), item.s("file"), LIMIT).map_err(|_| {
        anyhow!("この会話の成果物を読み込めません。保存先、書式、容量を確認してください。")
    })?;
    let revision = &hash(&source)[..32];
    let mut result = json!({"file":item["file"],"revision":revision,"sizeBytes":source.len()});
    if p["knownRevision"] == revision {
        result["unchanged"] = json!(true);
    } else {
        result["html"] = json!(preview(&source)?);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visuals_delivery() -> Result<()> {
        let root = env::temp_dir().join(uid());
        platform::private_dir(&root)?;
        assert!(prepare(&root, "chat", false).is_none());
        assert!(!root.join("chat-scratch").exists());
        let launch = prepare(&root, "chat", true).unwrap();
        assert_eq!(launch["folder"], json!(folder(&root, "chat")));
        assert!(launch.s("section").contains("SKILL.md"));
        assert_eq!(launch, prepare(&root, "chat", true).unwrap());
        let mut cmd = Command::new("unused");
        for key in [SCRATCH, "ORCA_CHAT_SCRATCH_DIR", "ORCA_CHAT_VISUALS_DIR"] {
            cmd.env(key, "stale");
        }
        environment(&mut cmd, &launch);
        assert!(cmd.get_envs().all(|(k, v)| if k == SCRATCH {
            v == Some(folder(&root, "chat").as_os_str())
        } else {
            v.is_none()
        }));
        environment(&mut cmd, &V::Null);
        assert!(cmd.get_envs().all(|(_, v)| v.is_none()));
        fs::write(folder(&root, "broken"), "occupied")?;
        assert!(prepare(&root, "broken", true).is_none());
        fs::remove_file(folder(&root, "broken"))?;
        assert!(prepare(&root, "broken", true).is_some());
        let skill = root
            .join("bundled-skills")
            .join(format!("pod-chat-visuals-{}", &hash(SKILL)[..32]))
            .join("SKILL.md");
        fs::write(&skill, "untrusted")?;
        assert!(prepare(&root, "chat", true).is_none());
        assert_eq!(fs::read_to_string(skill)?, "untrusted");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn visuals_grammar() {
        let line = r#"  ::orca-visual{file="図-1.html" title=" 結果 " more="1"}"#;
        let rows = directives(&format!("~~~\n{line}\n~~~\n{line}\n> {line}\n    {line}"));
        assert_eq!(
            rows,
            vec![json!({"line":3,"title":"結果","file":"図-1.html"})]
        );
        assert_eq!(directives(&format!("{line}\n").repeat(10)).len(), 8);
        for bad in [
            "../other.html",
            "x..y.html",
            "CON.html",
            "Lpt².x.html",
            "a\\b.html",
            "x.y/a.html",
            "x.html:stream",
            "/x.html",
            "x.HTML",
            "x.html\" file=\"y.html",
        ] {
            assert!(
                directive(&format!("::orca-visual{{file=\"{bad}\"}}")).is_none(),
                "{bad}"
            );
        }
    }

    #[test]
    fn visuals_containment() -> Result<()> {
        let root = env::temp_dir().join(uid());
        platform::private_dir(&root)?;
        for chat in ["chat", "../chat"] {
            prepare_inner(&root, chat)?;
        }
        let path = folder(&root, "chat").join("a.html");
        let body = r#"::orca-visual{file="a.html"}"#;
        let mut request = json!({"index":0,"file":"a.html"});
        fs::write(
            &path,
            r#"<head><style>x</style></head><h2 onclick="bad()">見出し</h2><img src="file:///etc/passwd"><script>fetch('https://example.com')</script><table><tr><td>1</td></tr></table>"#,
        )?;
        let first = read(&root, "chat", body, &request)?;
        assert_eq!(
            first["html"],
            "<h2>見出し</h2><table><tr><td>1</td></tr></table>"
        );
        request["knownRevision"] = first["revision"].clone();
        assert_eq!(read(&root, "chat", body, &request)?["unchanged"], true);
        assert!(read(&root, "../chat", body, &request).is_err());
        assert!(read(&root, "chat", "", &request).is_err());
        fs::write(&path, "x".repeat(LIMIT))?;
        assert_eq!(read(&root, "chat", body, &request)?["sizeBytes"], LIMIT);
        for data in [vec![0], vec![255], vec![b'x'; LIMIT + 1]] {
            fs::write(&path, data)?;
            assert!(read(&root, "chat", body, &request).is_err());
        }
        fs::write(&path, "secret")?;
        let other = folder(&root, "../chat").join("a.html");
        fs::hard_link(&path, &other)?;
        assert!(read(&root, "../chat", body, &request).is_err());
        #[cfg(unix)]
        {
            fs::remove_file(&other)?;
            platform::symlink(&path, &other)?;
            assert!(read(&root, "../chat", body, &request).is_err());
            fs::remove_file(&other)?;
            fs::remove_dir(other.parent().unwrap())?;
            platform::symlink(path.parent().unwrap(), other.parent().unwrap())?;
            assert!(read(&root, "../chat", body, &request).is_err());
            assert!(prepare(&root, "../chat", true).is_none());
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
