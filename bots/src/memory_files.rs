//! A document is addressed by bot and filename on its own execution host.
//! Never follow links, create a missing parent, or substitute a different home.
use super::*;
use std::io::Read;

pub fn read(path: &Path) -> Result<Option<String>> {
    if !path.try_exists()? {
        ensure!(!path.is_symlink(), "リンク先は読み込めません");
        return Ok(None);
    }
    let mut body = String::new();
    platform::read_regular(path, true)?.read_to_string(&mut body)?;
    Ok(Some(body))
}

#[derive(Debug)]
pub struct Changed;
impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("changed-on-disk ファイルが変更されました。再読み込みしてください")
    }
}
impl std::error::Error for Changed {}

pub fn replace(path: &Path, before: Option<&str>, text: &str) -> Result<()> {
    let dir = path.parent().context("保存先を確認してください")?;
    ensure!(
        dir.resolved()? == dir && !dir.is_symlink(),
        "保存先が移動しました"
    );
    let temp = dir.join(format!(".{}", uid()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut handle = options.open(&temp)?;
    let result = (|| {
        handle.write_all(text.as_bytes())?;
        handle.sync_all()?;
        drop(handle);
        ensure!(
            dir.resolved()? == dir && !dir.is_symlink(),
            "保存先が移動しました"
        );
        if before.is_some() {
            ensure!(read(path)?.as_deref() == before, Changed);
            fs::rename(&temp, path)?;
        } else {
            // Link only once the complete regular file exists, without replacing
            // a file saved by another editor between the read and this point.
            match fs::hard_link(&temp, path) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => bail!(Changed),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    })();
    if result.is_err() || before.is_none() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub fn topic(db: &Store, p: &V, save: bool) -> Result<V> {
    let b = db.bot(p.field("bot", 128)?)?;
    homes::check(&b)?;
    let name = p.field("topic", 255)?;
    ensure!(
        name.ends_with(".md")
            && !name.starts_with('.')
            && !name.contains(['/', '\\', ':'])
            && !name.chars().any(char::is_control),
        "トピック名を確認してください"
    );
    let target = json!({"bot":b["id"],"parts":["memory", name]});
    let current = files::browse(db, &target)?;
    let before = current["text"]
        .as_str()
        .context("トピックを確認してください")?;
    let mut body = before;
    if save {
        ensure!(p["expected"] == hash(before), Changed);
        let text = p["body"].as_str().context("文書を確認してください")?;
        ensure!(
            !text.contains('\0') && text.len() <= 128 * 1024,
            "128 KiB以内のテキストを指定してください"
        );
        if text != before {
            replace(
                &Path::new(b.s("home")).join("memory").join(name),
                Some(before),
                text,
            )?;
            body = text;
        }
    }
    Ok(json!({"id":b["id"],"name":b["name"],"body":body,"hash":hash(body)}))
}

pub fn topics(db: &Store, p: &mut V, with_counts: bool) {
    let id = p.s("id").to_owned();
    let Ok(dir) = files::browse(db, &json!({"bot":id,"parts":["memory"]})) else {
        return;
    };
    let mut files = vec![];
    let mut counts = json!({});
    for entry in dir["entries"].as_array().into_iter().flatten() {
        let name = entry.s("name");
        if entry.yes("directory") || !name.ends_with(".md") {
            continue;
        }
        files.push(name);
        if with_counts
            && let Ok(doc) = files::browse(db, &json!({"bot":id,"parts":["memory",name]}))
        {
            counts[name] = json!(
                doc.s("text")
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .count()
            );
        }
    }
    files.sort_unstable();
    p["topicFiles"] = json!(files);
    p["topicCounts"] = counts;
}

pub fn document(db: &Store, p: &V) -> Result<V> {
    if p["topic"].is_string() {
        return topic(db, p, false);
    }
    let mut b = db.bot(p.field("bot", 128)?)?;
    homes::check(&b)?;
    let file = p.s("file");
    ensure!(
        matches!(file, "SOUL.md" | "MEMORY.md"),
        "ボットの文書を選択してください"
    );
    let body = read(&Path::new(b.s("home")).join(file))?.unwrap_or_default();
    let mut result = json!({"id":b["id"],"name":b["name"],"body":body,"hash":hash(&body)});
    if file == "MEMORY.md" {
        result["facts"] = json!(memory::facts(&body));
        if p.yes("topics") {
            topics(db, &mut b, true);
            result["topicFiles"] = b["topicFiles"].take();
            result["topicCounts"] = b["topicCounts"].take();
        }
    } else {
        result["history"] = json!(db.rows("SELECT id,file,created,after_hash FROM revisions WHERE bot=? AND file='SOUL.md' ORDER BY id DESC",[b.s("id")])?);
    }
    Ok(result)
}
