//! An automated edit can only move the original lines, never substitute the response
//! text for somebody's notes. Unstructured legacy replies still go through review.
use super::*;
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
    let at = |key: &V| {
        rows.iter()
            .position(|row| row["ref"] == *key)
            .context("参照が無効です")
    };
    let movable = |r: &&V| !r.yes("keep") && !used.contains(&r.n("line"));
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
        rows[first..=last].iter().filter(movable).collect()
    } else {
        op["lines"]
            .as_array()
            .context("対象がありません")?
            .iter()
            .map(|s| Ok(&rows[at(s)?]))
            .collect::<Result<Vec<_>>>()?
    };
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
                .position(|r| r["ref"] == op["keep"])
                .context("残す行が不明です")?;
            keep = Some(chosen.remove(i).n("line"));
            "archive"
        }
        "retire" => "archive",
        "demote" => {
            let topic = op.field("topic", 40)?;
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
    if data.starts_with("MEMORY.md unchanged") {
        return Ok(true);
    }
    let Ok(ops) = serde_json::from_str::<Vec<V>>(data) else {
        return Ok(false);
    };
    ensure!(ops.len() <= 512, "整理の操作が多すぎます");
    let b = db.profile(db.bot(bot)?)?;
    ensure!(
        b["memoryHash"] == base,
        "記憶が変更されたため整理を中止しました"
    );
    let prev = b.s("memory");
    let snapshot = snapshot(prev);
    let rows = snapshot.as_array().unwrap();
    let lines = prev.lines().collect::<Vec<_>>();
    let mut used = BTreeSet::new();
    let mut removed = BTreeSet::new();
    let mut moves = BTreeMap::<String, Vec<&str>>::new();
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
    let mut next = prev
        .split_inclusive('\n')
        .enumerate()
        .filter_map(|(i, l)| (!removed.contains(&(i as i64))).then_some(l))
        .collect::<String>();
    let dir = Path::new(b.s("home")).join("memory");
    ensure!(!dir.is_symlink(), "分類の保存先を確認してください");
    fs::create_dir_all(&dir)?;
    let mut writes = vec![];
    for (name, lines) in &moves {
        let path = dir.join(format!("{name}.md"));
        ensure!(!path.is_symlink(), "分類のファイルを確認してください");
        let mut body = if path.exists() {
            fs::read_to_string(&path)?
        } else {
            String::new()
        };
        for &line in lines {
            if !body.lines().any(|s| s == line) {
                if !body.is_empty() && !body.ends_with('\n') {
                    body.push('\n');
                }
                body.push_str(line);
                body.push('\n');
            }
        }
        if name != "archive" && !next.contains(&format!("memory/{name}.md")) {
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
    let topics = moves
        .iter()
        .filter(|(name, _)| name.as_str() != "archive")
        .map(|(name, lines)| json!({"topic":name,"count":lines.len()}))
        .collect::<Vec<_>>();
    let meta = json!({"removed":removed.len(),"archived":lost,"filed":topics,"skipped":skipped,"rowId":rev.map(|n|n.to_string()),"merged":merged,"moved":lost-merged});
    db.exec("INSERT INTO suggestions(bot,body,created,kind,base,source,state,revision,plan) VALUES(?,?,?,'tidy',?,?,?,?,?)",params![bot,next,now(),base,source,if rev.is_some(){"accepted"}else{"unchanged"},rev,meta])?;
    Ok(true)
}
pub fn view(db: &Store, bot: &str) -> Result<V> {
    let mut last=db.rows("SELECT *,revision AS rowId FROM suggestions WHERE bot=? AND kind='tidy' ORDER BY id DESC LIMIT 1",[bot])?.pop().unwrap_or_default();
    if !last.is_null() {
        let info: V = serde_json::from_str(last.s("plan")).unwrap_or_default();
        last["summary"] = info.clone();
        let (count, took) = if let Some(source) = last["source"].as_i64() {
            let timing = db
                .one(
                    "SELECT started,finished FROM timings WHERE message=?",
                    [source],
                )
                .unwrap_or_default();
            let n=db.one("SELECT count(DISTINCT chat) AS chats FROM (SELECT m.chat FROM messages m JOIN chats c ON c.id=m.chat
                WHERE c.bot=?1 AND c.kind!='worker' AND m.role IN ('owner','agent','answer','peer') AND m.purpose NOT IN ('look','tidy') AND m.id<?2 AND m.created>coalesce(
                (SELECT max(t.created) FROM messages t JOIN chats k ON k.id=t.chat WHERE k.bot=?1 AND t.purpose='tidy' AND t.delivery='sent' AND t.id<?2),?3) ORDER BY m.id DESC LIMIT 48)",params![bot,source,last.n("created")-DAY])?;
            (
                n.n("chats"),
                (timing.n("finished") - timing.n("started")).max(0),
            )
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
    let running=db.rows("SELECT id,purpose,delivery FROM messages WHERE purpose IN ('look','tidy') AND chat IN (SELECT id FROM chats WHERE bot=?) AND delivery IN ('running','queued')",[bot])?;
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
    db.rows("SELECT c.id AS chatId,c.title,m.role,substr(m.body,1,1400) AS body,m.created AS at FROM messages m JOIN chats c ON c.id=m.chat WHERE c.bot=?1 AND c.kind!='worker' AND m.purpose NOT IN ('look','tidy') AND m.role IN ('owner','agent','answer','peer') AND m.created>coalesce((SELECT max(t.created) FROM messages t JOIN chats k ON k.id=t.chat WHERE k.bot=?1 AND t.purpose='tidy' AND t.delivery='sent'),?2) ORDER BY m.id DESC LIMIT 48",params![bot,ms-DAY])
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
    let count=db.one("SELECT count(*) AS n FROM (SELECT delivery FROM messages m JOIN chats c ON m.chat=c.id WHERE c.bot=? AND m.purpose=? AND m.created>=? ORDER BY m.id DESC LIMIT 10) WHERE delivery='failed'",params![bot,kind,since])?;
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
