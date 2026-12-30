//! Normal tidy-up accepts a checked draft. Pilot operations can only move original lines.
mod draft;
mod pilot;
pub(crate) use pilot::exclude;
mod salvage;
pub fn pilot_snapshot(s: &str, month: String) -> Result<(V, V)> {
    ensure!(pilot::fits(s), "一覧にできない記憶の行が5件を超えています");
    Ok(salvage::start(s, month))
}
use super::*;
pub use draft::{DRAFT, details, pilot};
use std::collections::{BTreeMap, BTreeSet};
pub const PROMPT: &str = r#"長期記憶の整理。記憶は番号付き資料。返信は操作のJSON配列のみ。変更しない場合は []。新規作成や言い換えは禁止。日付なし、所有者の決定・希望・規則は残す。重複は {"op":"merge","lines":["L1#...","L2#..."],"keep":"L2#..."}。不要な行は {"op":"retire","line":"L1#...","reason":"stale"}。理由は stale, done, wrong, not-a-lesson のいずれか。統合と除外は合計25%まで。詳細の移動は {"op":"demote","lines":["L1#..."],"topic":"notes"}。topic は英小文字、数字、ハイフンのみ。"#;
pub fn snapshot(s: &str) -> V {
    let lines = s.lines().collect::<Vec<_>>();
    let mut facts = memory::facts(s);
    for (i, f) in facts.iter_mut().enumerate() {
        let raw = lines[f.n("line") as usize];
        f["ref"] = json!(format!("L{}#{}", i + 1, &hash(raw.trim_end())[..4]));
        let keep = f["date"].is_null()
            || look::sensitive(raw)
            || matches!(f.s("source"), "owner" | "user" | "human")
            || [
                "必ず", "禁止", "決定", "好み", "方針", "希望", "always ", "never ", "prefer ",
            ]
            .iter()
            .any(|word| raw.to_lowercase().contains(word));
        f["keep"] = json!(keep);
        if look::sensitive(raw) {
            f["text"] = json!("(非表示)");
            f["source"] = V::Null;
        }
    }
    json!(facts)
}
fn pick<'a>(
    op: &V,
    rows: &'a [V],
    used: &BTreeSet<i64>,
) -> Result<(String, Vec<&'a V>, Option<i64>)> {
    ensure!(
        matches!(op.s("op"), "retire" | "merge" | "demote"),
        "操作が不明です"
    );
    if op["op"] == "merge" {
        ensure!(
            op["lines"]
                .as_array()
                .is_some_and(|a| (2..=8).contains(&a.len())),
            "まとめる行は2～8件です"
        );
    }
    if op["op"] == "demote" && !op["range"].is_null() {
        ensure!(
            op["range"].as_array().is_some_and(|a| a.len() == 2),
            "範囲の指定を確認してください"
        );
    }
    let at = |key: &V| {
        rows.iter()
            .position(|row| Some(row.s("ref")) == key.as_str().map(str::trim))
            .context("参照が無効です")
    };
    let movable = |r: &&V| !r.yes("keep") && !used.contains(&r.n("line"));
    let selectable =
        |row: &&V| !used.contains(&row.n("line")) && (!row.yes("keep") || row.yes("decision"));
    let mut chosen = if op["op"] == "retire" {
        ensure!(
            matches!(op.s("reason"), "stale" | "done" | "wrong" | "not-a-lesson"),
            "除外する理由が必要です"
        );
        vec![&rows[at(&op["line"])?]]
    } else if op["op"] == "demote" && op["range"].is_array() {
        let first = at(&op["range"][0])?;
        let last = at(&op["range"][1])?;
        ensure!(first <= last, "範囲が逆です");
        let slice = &rows[first..=last];
        let moving = slice.iter().filter(movable).collect::<Vec<_>>();
        ensure!(
            !moving.is_empty() || slice.iter().filter(selectable).next().is_none(),
            "本人の決定を保護しました"
        );
        moving
    } else {
        op["lines"]
            .as_array()
            .context("対象がありません")?
            .iter()
            .map(|s| Ok(&rows[at(s)?]))
            .collect::<Result<Vec<_>>>()?
    };
    ensure!(
        !chosen.iter().any(|r| r.yes("decision")),
        "本人の決定を保護しました"
    );
    let mut unique = BTreeSet::new();
    ensure!(
        chosen
            .iter()
            .all(|r| unique.insert(r.n("line")) && movable(r)),
        "重複または固定の行です"
    );
    let mut keep = None;
    let topic = match op.s("op") {
        "merge" => {
            let i = chosen
                .iter()
                .position(|r| r["ref"] == op.s("keep").trim())
                .context("残す行が不明です")?;
            keep = Some(chosen.remove(i).n("line"));
            "archive"
        }
        "retire" => "archive",
        "demote" => {
            let topic = text(op.s("topic").trim(), 40)?;
            ensure!(
                topic != "archive"
                    && !topic.starts_with('-')
                    && topic
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
                "分類名を確認してください"
            );
            topic
        }
        _ => bail!("整理の操作が違います"),
    };
    ensure!(!chosen.is_empty(), "移動する行を指定してください");
    Ok((topic.into(), chosen, keep))
}
pub fn apply(db: &Store, bot: &str, source: i64, base: &str, result: &str) -> Result<bool> {
    let data = result
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    let mode = db
        .rows(
            "SELECT pilot,move_plan FROM draft_memory WHERE message=?",
            [source],
        )?
        .pop();
    let use_pilot = mode.as_ref().is_some_and(|m| m.yes("pilot"));
    if !use_pilot && (data == "MEMORY.md unchanged" || data == "[]" && mode.is_some()) {
        let b = db.profile(db.bot(bot)?)?;
        ensure!(
            b["memoryHash"] == base,
            "記憶が変更されたため整理を中止しました"
        );
        return store(
            db,
            &b,
            source,
            base,
            b.s("memory").into(),
            BTreeMap::new(),
            json!({"removed":0,"archived":0,"merged":0,"moved":0}),
        );
    }
    if !use_pilot && data.contains("BEGIN MEMORY.md") {
        return draft::apply(db, bot, source, base, data);
    }
    if !use_pilot && mode.is_some() {
        ensure!(
            !data.starts_with('['),
            "通常の整理には MEMORY.md の区画が必要です"
        );
        return Ok(false);
    }
    let parsed = if use_pilot {
        pilot::reply(result)
    } else {
        serde_json::from_str::<Vec<V>>(data).ok()
    };
    let unreadable = parsed.is_none();
    if unreadable && !use_pilot {
        return Ok(false);
    }
    let ops = parsed.unwrap_or_default();
    ensure!(ops.len() <= 512, "整理の操作が多すぎます");
    let b = db.profile(db.bot(bot)?)?;
    ensure!(
        b["memoryHash"] == base,
        "記憶が変更されたため整理を中止しました"
    );
    let selection: V = if use_pilot {
        serde_json::from_str(mode.as_ref().unwrap().s("move_plan"))
            .context("整理を開始し直してください")?
    } else {
        V::Null
    };
    let (shown, snapshot, status) = if use_pilot {
        salvage::materialize(b.s("memory"), &selection)?
    } else {
        (b.s("memory").to_string(), snapshot(b.s("memory")), vec![])
    };
    let prev = shown.as_str();
    let rows = snapshot.as_array().unwrap();
    let lines = prev.lines().collect::<Vec<_>>();
    let mut used = BTreeSet::new();
    let mut removed = BTreeSet::new();
    let mut moves = BTreeMap::<String, Vec<&str>>::new();
    if !status.is_empty() {
        moves.insert(format!("journal/{}", selection.s("month")), status);
    }
    let mut skipped = vec![];
    let mut lost = 0;
    let mut merged = 0;
    let max = (rows.len() / 4).max(1);
    for op in ops {
        let (topic, chosen, keep) = match pick(&op, rows, &used) {
            Ok(x) => x,
            Err(e) => {
                skipped.push(e.to_string());
                continue;
            }
        };
        if topic == "archive" {
            if lost + chosen.len() > max {
                skipped.push("一度に除外できる件数を超えます".into());
                continue;
            }
            lost += chosen.len();
            if keep.is_some() {
                merged += chosen.len();
            }
        }
        if let Some(n) = keep {
            used.insert(n);
        }
        for row in chosen {
            let i = row.n("line");
            used.insert(i);
            removed.insert(i);
            moves
                .entry(topic.clone())
                .or_default()
                .push(lines[i as usize]);
        }
    }
    let next = prev
        .split_inclusive('\n')
        .enumerate()
        .filter_map(|(i, l)| (!removed.contains(&(i as i64))).then_some(l))
        .collect::<String>();
    let issue = if unreadable {
        Some("整理の操作を一つに特定できません")
    } else if use_pilot && removed.is_empty() {
        skipped
            .iter()
            .find(|s| s.as_str() != "本人の決定を保護しました")
            .map(String::as_str)
    } else {
        None
    };
    let mut meta = json!({"removed":removed.len(),"archived":lost,"skipped":skipped,"merged":merged,"moved":lost-merged});
    if let Some(why) = issue {
        ensure!(!moves.is_empty(), "{why}");
        meta["moreToAdd"] = json!(true);
        meta["opsError"] = json!(format!("進捗だけを日誌へ移しました。{why}"));
    }
    store(db, &b, source, base, next, moves, meta)
}

fn store(
    db: &Store,
    b: &V,
    source: i64,
    base: &str,
    mut next: String,
    moves: BTreeMap<String, Vec<&str>>,
    mut meta: V,
) -> Result<bool> {
    let bot = b.s("id");
    let prev = b.s("memory");
    let dir = Path::new(b.s("home")).join("memory");
    ensure!(!dir.is_symlink(), "分類の保存先を確認してください");
    fs::create_dir_all(&dir)?;
    let mut writes = vec![];
    for (name, lines) in &moves {
        if name.starts_with("journal/") {
            let journal = dir.join("journal");
            ensure!(
                !journal.is_symlink(),
                "記憶の日誌の保存先を確認してください"
            );
            fs::create_dir_all(&journal)?;
        }
        let path = dir.join(format!("{name}.md"));
        ensure!(!path.is_symlink(), "分類のファイルを確認してください");
        let mut body = if path.exists() {
            fs::read_to_string(&path)?
        } else {
            String::new()
        };
        if let Some(month) = name.strip_prefix("journal/") {
            let title = format!("# Status moved out of MEMORY.md, {month}");
            if !body.lines().any(|s| s == title) {
                if !body.is_empty() && !body.ends_with('\n') {
                    body.push('\n');
                }
                body.push_str(&title);
                body.push('\n');
            }
        }
        for &line in lines {
            if !body.lines().any(|s| s == line) {
                if !body.is_empty() && !body.ends_with('\n') {
                    body.push('\n');
                }
                body.push_str(line);
                body.push('\n');
            }
        }
        if !name.starts_with("journal/")
            && meta["moreToAdd"].is_null()
            && name != "archive"
            && !next.contains(&format!("memory/{name}.md"))
        {
            if !next.is_empty() && !next.ends_with('\n') {
                next.push('\n');
            }
            next.push_str(&format!("- {name} → memory/{name}.md\n"));
        }
        writes.push((path, body));
    }
    ensure!(next.len() <= 48000, "整理後の記憶が長すぎます");
    // Copy first. The original index can be restored without deleting files the owner may edit later.
    for (path, body) in writes {
        atomic(&path, &body)?;
    }
    let rev = if prev != next {
        db.update_note(&b, "MEMORY.md", &next)?;
        memorylog::author(db, db.last(), &json!({"kind":"tidy"}))?;
        Some(db.last())
    } else {
        None
    };
    if let Some(revision) = rev {
        for (topic, lines) in &moves {
            if let Some(month) = topic.strip_prefix("journal/") {
                salvage::record(db, bot, revision, month, lines)?;
            }
        }
    }
    let topics = moves
        .iter()
        .filter(|(name, _)| name.as_str() != "archive")
        .map(|(name, lines)| json!({"topic":name,"count":lines.len()}))
        .collect::<Vec<_>>();
    if let Some(r) = db
        .rows(
            "SELECT input_chats FROM draft_memory WHERE message=?",
            [source],
        )?
        .pop()
        && r["input_chats"].is_number()
    {
        meta["chats"] = r["input_chats"].clone();
    }
    meta["filed"] = json!(topics);
    meta["rowId"] = json!(rev.map(|n| n.to_string()));
    db.exec("INSERT INTO suggestions(bot,body,created,kind,base,source,state,revision,plan) VALUES(?,?,?,'tidy',?,?,?,?,?)",params![bot,next,now(),base,source,if rev.is_some(){"accepted"}else{"unchanged"},rev,meta])?;
    Ok(true)
}
pub fn view(db: &Store, bot: &str) -> Result<V> {
    let mut last=db.rows("SELECT *,revision AS rowId FROM suggestions WHERE bot=? AND kind='tidy' ORDER BY id DESC LIMIT 1",[bot])?.pop().unwrap_or_default();
    if !last.is_null() {
        let info: V = serde_json::from_str(last.s("plan")).unwrap_or_default();
        last["summary"] = info.clone();
        if info["opsError"].is_string() {
            last["error"] = info["opsError"].clone();
        }
        let (count, took) = if let Some(source) = last["source"].as_i64() {
            let timing = db
                .one(
                    "SELECT started,finished FROM timings WHERE message=?",
                    [source],
                )
                .unwrap_or_default();
            let count = if let Some(count) = info["chats"].as_i64() {
                count
            } else {
                db.one("SELECT count(DISTINCT chat) AS chats FROM (SELECT m.chat FROM messages m JOIN chats c ON c.id=m.chat
                WHERE c.bot=?1 AND c.kind!='worker' AND m.role IN ('owner','agent','answer','peer') AND m.purpose NOT IN ('look','tidy') AND m.id<?2 AND m.created>coalesce(
                (SELECT max(t.created) FROM messages t JOIN chats k ON k.id=t.chat WHERE k.bot=?1 AND t.purpose='tidy' AND t.delivery='sent' AND t.id<?2),?3) ORDER BY m.id DESC LIMIT 48)",params![bot,source,last.n("created")-DAY])?.n("chats")
            };
            (count, (timing.n("finished") - timing.n("started")).max(0))
        } else {
            (0, 0)
        };
        last["at"] = last["created"].clone();
        last["tookMs"] = json!(took);
        last["chats"] = json!(count);
        last["rowId"] = json!(last["revision"].as_i64().map(|n| n.to_string()));
        last["undone"] = json!(last["state"] == "undone");
        for k in ["learned", "replaced", "filed", "skipped"] {
            last[k] = if info[k].is_array() {
                info[k].clone()
            } else {
                json!([])
            };
        }
        last["moved"] = info["moved"]
            .as_i64()
            .map_or_else(|| json!(info.n("archived")), V::from);
        last["merged"] = json!(info.n("merged"));
    }
    let running=db.rows("SELECT id,purpose,delivery FROM messages WHERE purpose IN ('look','tidy') AND chat IN (SELECT id FROM chats WHERE bot=?) AND delivery IN ('running','queued') AND NOT EXISTS(SELECT 1 FROM tidy_wait WHERE message=messages.id AND urgent=0)",[bot])?;
    let b = db.bot(bot)?;
    let preferences: V = serde_json::from_str(b.s("preferences")).unwrap_or_else(|_| json!({}));
    let options = &preferences["tidyUp"];
    let mut setting = json!({"on":b.yes("auto_tidy"),"every":options["every"].as_str().unwrap_or("night"),"at":options["at"].as_str().unwrap_or("03:00")});
    if let Some(job) = db
        .rows(
            "SELECT enabled,days,at FROM schedules WHERE id=?",
            params![b["tidy_job"]],
        )?
        .first()
    {
        setting["on"] = json!(job.yes("enabled"));
        setting["at"] = job["at"].clone();
        setting["every"] = json!(if job["days"] == "weekly" {
            "week"
        } else {
            "night"
        });
    }
    let error=db.rows("SELECT error FROM messages WHERE purpose='tidy' AND chat IN (SELECT id FROM chats WHERE bot=?) ORDER BY id DESC LIMIT 1",[bot])?.pop().unwrap_or_default();
    let tidy = json!({"last":last,"setting":setting,"running":running.iter().any(|r|r["purpose"]=="tidy"),"turnedOff":b["tidy_off"],"error":error["error"]});
    // The mod uses the numeric SQLite revision. The public tidyUp view uses a string.
    if last.is_object() {
        last["rowId"] = last["revision"].clone();
    }
    Ok(
        json!({"tidyUp":tidy,"last":last,"look":db.rows("SELECT * FROM look_policy WHERE bot=?",[bot])?.pop(),"running":running,"isRunning":running.iter().any(|r|r["purpose"]=="tidy")}),
    )
}

const DAY: i64 = 86_400_000;
fn slot(at: &str, time: i64) -> Result<i64> {
    let (hour, minute) = at.split_once(':').context("整理時刻が不正です")?;
    let mut t = schedule::local(time, "")?;
    t.tm_hour = hour.parse()?;
    t.tm_min = minute.parse()?;
    t.tm_sec = 0;
    t.tm_isdst = -1;
    // Local civil time, including days on which the UTC offset changes.
    let mut start = unsafe { platform::mktime(&mut t) } * 1000;
    if start > time {
        t.tm_mday -= 1;
        t.tm_isdst = -1;
        start = unsafe { platform::mktime(&mut t) } * 1000;
    }
    Ok(start)
}
fn offset(bot: &str) -> i64 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bot.as_bytes());
    i64::from(u32::from_be_bytes(digest[..4].try_into().unwrap())) % 3_600_000
}
// One host has at most two running tidy-ups. Order waiters by manual
// priority and then by admission order, without pre-empting active turns.
pub(crate) fn admit(db: &Store, m: &V) -> Result<bool> {
    let mid = m.n("id");
    db.exec(
        "INSERT OR IGNORE INTO tidy_wait(message,urgent)
        SELECT ?1,NOT EXISTS(SELECT 1 FROM executions WHERE message=?1) WHERE NOT EXISTS
        (SELECT 1 FROM tidy_wait WHERE message=?1)",
        [mid],
    )?;
    db.has("SELECT 1 FROM (SELECT w.message FROM tidy_wait w
        JOIN messages m ON m.id=w.message JOIN chats c ON c.id=m.chat JOIN bots b ON b.id=c.bot
        WHERE m.delivery='queued' AND c.closed=0 AND b.paused=0 AND b.archived=0
        AND (m.id=?1 OR c.token IS NOT NULL)
        ORDER BY w.urgent DESC,w.seq LIMIT (SELECT max(0,2-count(*)) FROM messages WHERE purpose='tidy' AND delivery='running'))
        WHERE message=?1",[mid])
}
pub(crate) fn promote(db: &Store, chat: &str) -> Result<Option<i64>> {
    let Some(r) = db
        .rows(
            "SELECT w.message FROM tidy_wait w JOIN messages m ON m.id=w.message
        WHERE m.chat=? AND m.purpose='tidy' AND m.delivery='queued' LIMIT 1",
            [chat],
        )?
        .pop()
    else {
        return Ok(None);
    };
    db.exec(
        "UPDATE tidy_wait SET urgent=1 WHERE message=?",
        [r.n("message")],
    )?;
    Ok(Some(r.n("message")))
}

pub fn busy(db: &Store, id: &str) -> Result<bool> {
    db.has("SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat WHERE c.bot=? AND m.delivery IN ('running','queued','held')",[id])
}
pub fn tick(db: &Store, ms: i64, fx: &mut Effects) -> Result<()> {
    let candidates=db.rows("SELECT b.id,c.id AS chat,c.agent,b.tidy_job,b.tidy_since,b.created,b.tidy_checked,s.enabled,s.at,s.days FROM bots b JOIN chats c ON b.id=c.bot AND c.kind='home' LEFT JOIN schedules s ON s.id=b.tidy_job WHERE b.archived=0 AND b.paused=0 AND c.closed=0 AND coalesce(s.enabled,b.auto_tidy)=1",[])?;
    for bot in candidates {
        let id = bot.s("id");
        if !agents::readable(bot.s("agent")) {
            continue;
        }
        let start = slot(bot["at"].as_str().unwrap_or("03:00"), ms)?;
        if bot.n("tidy_checked") >= start
            || ms < start + offset(id)
            || ms >= start + 5 * 3_600_000 && bot.n("tidy_since").max(bot.n("created")) > start
        {
            continue;
        }
        let state=db.one("SELECT coalesce(max(m.created),0) AS last,coalesce(max(CASE WHEN m.delivery='sent' THEN m.created END),0) AS through FROM messages m JOIN chats c ON m.chat=c.id WHERE c.bot=? AND m.purpose='tidy'",[id])?;
        if state.n("last") >= start
            || (bot["days"] == "weekly" && state.n("through") >= start - 6 * DAY)
            || busy(db, id)?
        {
            continue;
        }
        let since = if state.n("through") > 0 {
            state.n("through")
        } else {
            ms - DAY
        };
        db.exec("UPDATE bots SET tidy_checked=? WHERE id=?", params![ms, id])?;
        if !db.has("SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat WHERE c.bot=? AND c.kind!='worker' AND m.role IN ('owner','agent') AND m.purpose NOT IN ('look','tidy') AND m.created>?",params![id,since])?{continue}
        let mid = db.add(
            bot.s("chat"),
            "automation",
            "記憶を整理",
            true,
            &json!({"purpose":"tidy","nonce":format!("tidy-{id}-{start}")}),
        )?;
        if bot["tidy_job"].is_number() {
            db.exec(
                "INSERT INTO executions(job,chat,message,slot,created,prompt) VALUES(?,?,?,?,?,?)",
                params![bot["tidy_job"], bot["chat"], mid, start, ms, "記憶を整理"],
            )?;
        }
        fx.wake.push(bot.s("chat").to_owned());
    }
    Ok(())
}
pub fn recent(db: &Store, bot: &str, ms: i64) -> Result<Vec<V>> {
    // Use persisted origin and accepted turns. A reply after consuming outside
    // messages isn't evidence that the owner said what that reply contains.
    let since=db.one("SELECT coalesce(max(t.created),?2) AS at FROM messages t JOIN chats c ON c.id=t.chat
      WHERE c.bot=?1 AND t.purpose='tidy' AND t.delivery='sent' AND NOT EXISTS(
        SELECT 1 FROM suggestions s WHERE s.source=t.id AND json_valid(s.plan) AND json_extract(s.plan,'$.moreToAdd')=1)",params![bot,ms-DAY])?.n("at");
    let chats=db.rows("SELECT c.id,c.title,max(m.created) AS stamp FROM chats c JOIN messages m ON m.chat=c.id AND m.id>coalesce(c.launch,0)
      WHERE c.bot=? AND c.kind IN ('chat','home','group') AND m.created>=? AND m.role IN ('owner','agent','copy')
      GROUP BY c.id ORDER BY stamp DESC,c.id LIMIT 20",params![bot,since])?;
    let mut total = 40_000;
    let mut out = vec![];
    for c in chats {
        let mut remaining = total.min(4000);
        if remaining == 0 {
            break;
        }
        let records=db.rows("SELECT c.id AS chatId,c.title,m.role,substr(m.body,-4000) AS body,m.created AS at FROM messages m JOIN chats c ON c.id=m.chat
          LEFT JOIN messages q ON q.id=m.reply_to AND q.chat=m.chat
          WHERE c.id=?1 AND m.id>coalesce(c.launch,0) AND m.created>=?2 AND
          ((m.role IN ('owner','copy') AND m.delivery='sent' AND m.source IS NULL AND m.purpose IN ('','task','owner') AND m.compact IS NULL)
           OR (m.role='agent' AND c.kind IN ('home','chat') AND q.id>coalesce(c.launch,0) AND q.role='owner'
             AND q.source IS NULL AND q.delivery='sent' AND q.purpose IN ('','task','owner') AND q.compact IS NULL
             AND NOT EXISTS(SELECT 1 FROM turn_inputs i LEFT JOIN messages s ON s.id=i.message WHERE i.opener=q.id
                AND (i.kind!='steer' OR s.id IS NULL OR s.role!='owner' OR s.source IS NOT NULL OR s.purpose!=''))
             AND NOT EXISTS(SELECT 1 FROM messages s WHERE s.reply_to=q.id AND s.steer=1 AND s.delivery='sent' AND (s.role!='owner' OR s.source IS NOT NULL))))
          ORDER BY m.id DESC LIMIT 800",params![c["id"],since])?;
        let mut lines = vec![];
        for mut r in records {
            if remaining <= 8 {
                break;
            }
            if look::sensitive(r.s("body")) {
                continue;
            }
            let mut cost = 8;
            let text = r
                .s("body")
                .chars()
                .rev()
                .take_while(|c| {
                    if cost + c.len_utf16() > remaining {
                        return false;
                    }
                    cost += c.len_utf16();
                    true
                })
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>();
            if text.trim().is_empty() {
                continue;
            }
            r["body"] = json!(text);
            r["title"] = json!(context::inline(r.s("title"), 80));
            if r["role"] == "copy" {
                r["role"] = json!("owner")
            }
            lines.push(r);
            remaining -= cost;
            total -= cost;
        }
        out.extend(lines.into_iter().rev())
    }
    Ok(out)
}
pub fn check_failures(db: &Store, bot: &str, kind: &str, reason: &str) -> Result<()> {
    if !matches!(kind, "look" | "tidy") {
        return Ok(());
    }
    let b = db.bot(bot)?;
    let mut since = b.n("tidy_since");
    if kind == "look" {
        since = db
            .rows("SELECT enabled_at FROM look_policy WHERE bot=?", [bot])?
            .first()
            .map_or(0, |r| r.n("enabled_at"));
    }
    let count = db.one(
        "WITH recent AS (
        SELECT m.id,m.delivery,t.background_pause FROM messages m JOIN chats c ON m.chat=c.id
        LEFT JOIN timings t ON t.message=m.id WHERE c.bot=? AND m.purpose=? AND m.created>=?
        ORDER BY m.id DESC LIMIT 50)
        SELECT count(*) AS n FROM (SELECT delivery FROM recent WHERE background_pause IS NULL
        AND delivery IN ('failed','sent') ORDER BY id DESC LIMIT 10) WHERE delivery='failed'",
        params![bot, kind, since],
    )?;
    if count.n("n") < 10 {
        return Ok(());
    }
    if kind == "tidy" {
        db.exec(
            "UPDATE bots SET auto_tidy=0,tidy_off=? WHERE id=?",
            params![cut(reason, 200), bot],
        )?;
        db.exec(
            "UPDATE schedules SET enabled=0 WHERE id=?",
            params![b["tidy_job"]],
        )?;
    } else {
        db.exec(
            "UPDATE schedules SET enabled=0 WHERE id IN(SELECT job FROM look_policy WHERE bot=?)",
            [bot],
        )?;
        db.exec(
            "UPDATE look_policy SET policy=json_set(policy,'$.on',json('false')) WHERE bot=?",
            [bot],
        )?;
    }
    Ok(())
}
