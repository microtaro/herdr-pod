// Read-only transcript queries and local imports for the owner's composer.
// No path is resolved relative to another machine, bot, or the process cwd.
use super::*;

fn selected(db: &Store, p: &V) -> Result<V> {
    p.field("expectedEnvironment", 128)?;
    p.field("expectedRoot", 4096)?;
    rooms::verify_origin(db, p)?;
    let chat = db.chat(p.field("chat", 128)?)?;
    ensure!(
        chat["bot"] == p.field("botId", 128)?
            && chat["room"].is_null()
            && p["callerSessionId"].is_null()
            && p["viewerChat"].is_null()
            && p["botToken"].is_null()
            && db.features()?.bots,
        "個別の会話を選び直してください"
    );
    verify_selection(db, &chat, p)?;
    Ok(chat)
}

pub(crate) fn verify_selection(db: &Store, chat: &V, p: &V) -> Result<()> {
    if let Some(expected) = p.get("expectedChat") {
        if expected.get("effectivePermission").is_some() || expected.get("botRevision").is_some() {
            let bot = db.bot(chat.s("bot"))?;
            ensure!(
                expected["botRevision"] == bot["revision"]
                    && expected["effectivePermission"]
                        == provider::settings(chat, &bot, &V::Null)["permission"],
                "担当または権限が変更されました。選び直してください"
            );
        }
        ensure!(
            expected.is_object()
                && ["session", "launch", "cwd", "agent"]
                    .iter()
                    .all(|k| expected.get(*k).is_some_and(|value| *value == chat[*k]))
                && ["model", "agent_effort", "service_tier", "permission_choice"]
                    .iter()
                    .all(|k| expected.get(*k).is_none_or(|value| *value == chat[*k])),
            "会話の実行条件が変わりました。選び直してください"
        );
    }
    Ok(())
}

pub(crate) fn references(db: &Store, c: &V, p: &V) -> Result<()> {
    if p["references"].is_null() {
        return Ok(());
    }
    let refs = p["references"]
        .as_array()
        .context("宛先を確認してください")?;
    ensure!(
        refs.len() <= 128 && matches!(c.s("kind"), "chat" | "home"),
        "宛先を確認してください"
    );
    for r in refs {
        ensure!(
            r["host"] == p["expectedEnvironment"] && r["host"].is_string(),
            "宛先のホストが変わりました"
        );
        let bot = db.bot(r.field("bot", 128)?)?;
        ensure!(
            !bot.yes("paused") && !bot.yes("archived"),
            "宛先のボットが停止中です"
        );
        if let Some(id) = r["chat"].as_str() {
            let to = db.chat(id)?;
            ensure!(to["id"] != c["id"], "現在の会話は指定できません");
            ensure!(
                to["bot"] == bot["id"]
                    && to["room"].is_null()
                    && matches!(to.s("kind"), "home" | "chat"),
                "指定された会話の担当が異なります"
            );
            db.ready(&to)?;
        } else {
            ensure!(
                bot["id"] != c["bot"] && r["chat"].is_null(),
                "自分の別の会話を選んでください"
            );
        }
    }
    Ok(())
}

// Return small pages even when the conversation contains long messages.
// Hit order and positions are based on the same saved text as the visible rows.
fn index(db: &Store, c: &V, p: &V) -> Result<V> {
    let id = c.s("id");
    let before = p["before"].as_i64().filter(|v| *v > 0).unwrap_or(i64::MAX);
    let mut rows=db.rows("SELECT id,role,body,source,purpose,item,manual_stop,delivery FROM messages
        WHERE chat=? AND id<? AND role!='copy' AND purpose!='offer-answer'
        AND NOT (role='setup' AND purpose IN ('greeting','greeting-retry'))
        AND NOT (role='tool' AND EXISTS(SELECT 1 FROM messages r WHERE r.id=messages.reply_to
            AND r.chat=messages.chat AND r.role='setup' AND r.purpose IN ('greeting','greeting-retry')))
        ORDER BY id DESC LIMIT 101",
        params![id,before])?;
    let more = rows.len() > 100;
    rows.truncate(100);
    let next = rows.last().filter(|_| more).map(|r| r.n("id"));
    ensure!(p.s("query").len() <= 2048, "検索語は2,048バイトまでです");
    let q = mentions::fold(p.s("query"));
    let mut entries = Vec::new();
    for row in rows {
        let own = row["role"] == "owner"
            && row["source"].is_null()
            && row["item"].is_null()
            && row.s("purpose").is_empty()
            && !(row.yes("manual_stop") && row["delivery"] == "failed");
        let body = row.s("body");
        if q.trim().is_empty() {
            if own && !body.trim().is_empty() {
                entries.push(json!({"id":row["id"],"text":cut(body,32000)}));
            }
        } else {
            let count = mentions::fold(body).matches(q.as_str()).count();
            if count > 0 {
                entries.push(json!({"id":row["id"],"count":count}));
            }
        }
    }
    Ok(json!({"entries":entries,"next":next}))
}

pub(crate) fn rewind_check(db: &Store, p: &V) -> Result<V> {
    let c = selected(db, p)?;
    db.ready(&c)?;
    let chat = c.s("id");
    let mid = p.n("id");
    ensure!(
        matches!(c.s("kind"), "chat" | "home")
            && !context::github_chat(db, chat)?
            && mid > c.n("launch"),
        "現在のチャットの発言を選んでください"
    );
    let fence = db.one(
        "SELECT max(id) AS last,count(*) AS total,
        max(delivery IN ('running','queued','held')) AS busy FROM messages WHERE chat=?",
        [chat],
    )?;
    ensure!(
        fence["last"] == p["last"],
        "新しい発言があります。確認し直してください"
    );
    ensure!(
        !fence.yes("busy")
            && !db.has(
                "SELECT 1 FROM approvals WHERE chat=? AND state='open'",
                [chat]
            )?
            && !db.has(
                "SELECT 1 FROM questions WHERE origin=? AND canceled=0 AND answer IS NULL",
                [chat]
            )?,
        "作業または確認が終わってから操作してください"
    );
    let row = db.one(
        "SELECT id,body,attachments FROM messages WHERE id=? AND chat=? AND role='owner'
        AND delivery IN ('sent','saved') AND reply_to IS NULL
        AND NOT EXISTS(SELECT 1 FROM turn_inputs WHERE message=messages.id AND opener!=message)",
        params![mid, chat],
    )?;
    ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND id>=? AND
        (role NOT IN ('owner','agent','tool') OR source IS NOT NULL OR item IS NOT NULL OR question IS NOT NULL OR purpose!='')",params![chat,mid])?,
        "別の仕事が関係する発言は巻き戻せません");
    let paths: Vec<String> = serde_json::from_str(row.s("attachments"))?;
    let mut draft = row.s("body");
    if !paths.is_empty() {
        ensure!(
            p["returnAttachments"] == true && paths.len() <= 20,
            "この添付の復元には対応していません"
        );
        let folder = db.root.join("attachments");
        let mut size = 0;
        for name in &paths {
            let path = Path::new(name);
            ensure!(
                !folder.is_symlink()
                    && path.parent() == Some(folder.as_path())
                    && path.file_name().is_some_and(|key| folder.join(key) == path),
                "保存された添付を確認できません"
            );
            size += files::verify(path)?.len();
            ensure!(size <= 20_000_000, "画像は合計20 MBまでです");
        }
        let block = paths
            .iter()
            .map(|name| format!("添付ファイル  {name}"))
            .collect::<Vec<_>>()
            .join("\n");
        draft = if draft == block {
            ""
        } else {
            draft.strip_suffix(&format!("\n{block}")).unwrap_or(draft)
        };
    }
    let (_, checkpoint) = rooms::branch_context(db, &c, &row, mid - 1, true)?;
    let epoch = hash(
        &json!([
            chat,
            c["launch"],
            c["session"],
            c["agent"],
            c["stopped"],
            fence,
            checkpoint,
            mid,
            row["body"],
            row["attachments"],
            c["cwd"],
            c["permission_choice"],
            c["model"]
        ])
        .to_string(),
    );
    ensure!(
        p["expectedEpoch"].is_null() || p["expectedEpoch"] == epoch,
        "確認中に会話が変わりました"
    );
    Ok(json!({"epoch":epoch,"restoreFiles":false,"draft":draft,"draftFiles":paths}))
}

// A paste can exceed the transport's single-frame ceiling. Keep incomplete
// fragments out of the attachment directory and never join across a session.
const PASTE_BYTES: usize = 16 * 1024 * 1024;

struct Paste {
    client: String,
    scope: String,
    text: String,
    total: usize,
    at: Instant,
}

use std::{collections::BTreeMap, sync::Mutex};
static PARTS: Mutex<BTreeMap<String, Paste>> = Mutex::new(BTreeMap::new());

pub(crate) fn expire_pastes(disconnected: Option<&str>) {
    if let Ok(mut parts) = PARTS.lock() {
        parts.retain(|_, paste| {
            Some(paste.client.as_str()) != disconnected
                && paste.at.elapsed() < Duration::from_secs(120)
        });
    }
}

fn pasted(db: &Store, c: &V, p: &V) -> Result<V> {
    let part = p["text"]
        .as_str()
        .context("貼り付ける内容を確認してください")?;
    let total = if p["total"].is_null() {
        part.len()
    } else {
        usize::try_from(
            p["total"]
                .as_u64()
                .context("貼り付ける容量を確認してください")?,
        )?
    };
    ensure!(
        !part.is_empty() && part.len() <= total && total <= PASTE_BYTES,
        "貼り付けは16 MiBまでです"
    );
    let client = if part.len() == total && p["ticket"].is_null() {
        ""
    } else {
        p.field("_pasteClient", 64)?
    };
    let scope = json!([
        p["expectedEnvironment"],
        db.root,
        c["bot"],
        c["id"],
        c["cwd"],
        c["agent"],
        c["session"],
        c["launch"]
    ])
    .to_string();
    let mut parts = PARTS
        .lock()
        .map_err(|_| anyhow!("貼り付けを準備できません"))?;
    parts.retain(|_, paste| paste.at.elapsed() < Duration::from_secs(120));
    let (ticket, mut paste) = if p["ticket"].is_null() {
        ensure!(
            p["offset"].is_null() || p["offset"] == 0,
            "貼り付けの先頭からやり直してください"
        );
        ensure!(
            part.len() == total || parts.len() < 4,
            "ほかの貼り付けが終わるまでお待ちください"
        );
        (
            uid(),
            Paste {
                client: client.to_owned(),
                scope,
                text: String::new(),
                total,
                at: Instant::now(),
            },
        )
    } else {
        let key = p.field("ticket", 64)?;
        let old = parts.get(key).context("貼り付けの受付が終了しました")?;
        ensure!(
            scope == old.scope
                && client == old.client
                && old.total == total
                && p["offset"] == old.text.len()
                && old.text.len() + part.len() <= total,
            "貼り付け先か順序が変わりました"
        );
        (
            key.to_owned(),
            parts.remove(key).context("貼り付けの受付が終了しました")?,
        )
    };
    paste.text.push_str(part);
    if paste.text.len() < paste.total {
        let offset = paste.text.len();
        paste.at = Instant::now();
        parts.insert(ticket.clone(), paste);
        return Ok(json!({"ticket":ticket,"offset":offset}));
    }
    drop(parts);
    let folder = db.root.join("attachments");
    if !folder.exists() {
        match platform::private_dir(&folder) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            result => result?,
        }
    }
    ensure!(
        folder.is_dir() && !folder.is_symlink(),
        "添付先を確認してください"
    );
    let path = folder.join(format!("{}-paste.txt", uid()));
    let mut file = platform::private_file(&path, false)?;
    if let Err(e) = file.write_all(paste.text.as_bytes()) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(e.into());
    }
    Ok(json!({"path":path}))
}

pub(super) fn read(db: &Store, op: &str, p: &V) -> Result<V> {
    let c = selected(db, p)?;
    match op {
        "chat.index" => index(db, &c, p),
        "chat.earlier" => {
            ensure!(p.n("before") > 0, "読込位置を確認してください");
            let mut out = json!({});
            db.transcript(&c, p, &mut out)?;
            Ok(out)
        }
        "chat.rewindCheck" => rewind_check(db, p),
        "chat.completions" => {
            db.ready(&c)?;
            let cwd = Path::new(c.s("cwd"));
            let mut names = Vec::new();
            if cwd.is_absolute() && !cwd.is_symlink() {
                for file in fs::read_dir(cwd)?.take(512).flatten() {
                    let name = file.file_name().to_string_lossy().into_owned();
                    if !name.starts_with('.')
                        && !name.contains(['\n', '\r'])
                        && file.file_type()?.is_file()
                    {
                        names.push(name);
                    }
                }
            }
            names.sort();
            Ok(json!({"names":names,"cwd":c["cwd"]}))
        }
        "chat.prepareAttachment" => {
            db.ready(&c)?;
            if !p["text"].is_null() {
                return pasted(db, &c, p);
            }
            let path = PathBuf::from(p.field("path", 4096)?);
            ensure!(
                path.is_absolute() && !path.is_symlink() && path.is_file(),
                "添付先が見つかりません"
            );
            let next = files::preserve(db, &json!({"attachments":[path]}))?;
            Ok(json!({"path":next["attachments"][0].as_str().map(PathBuf::from).unwrap_or(path)}))
        }
        _ => bail!("未対応の操作です"),
    }
}
