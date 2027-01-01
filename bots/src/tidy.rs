//! Normal tidy-up accepts a checked draft. Pilot operations can only move original lines.
mod draft;
mod pilot;
pub(crate) use pilot::exclude;
mod salvage;
mod state;
pub fn pilot_snapshot(s: &str, month: String) -> Result<(V, V)> {
    ensure!(pilot::fits(s), "一覧にできない記憶の行が5件を超えています");
    Ok(salvage::start(s, month))
}
use super::*;
pub use draft::{DRAFT, details, pilot, skills};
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
    let selection: V = mode
        .as_ref()
        .and_then(|m| m["move_plan"].as_str())
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    if !use_pilot
        && !data.contains("BEGIN MEMORY.md")
        && regex::Regex::new(r"(?i)^MEMORY\.md unchanged\b")?.is_match(data)
    {
        let b = db.profile(db.bot(bot)?)?;
        let original = selection["original"].as_str().unwrap_or(b.s("memory"));
        ensure!(
            hash(original) == base && original.trim_end().lines().count() <= 200,
            "記憶の変更か行数を確認してください"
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
        return draft::apply(db, bot, source, base, data, &selection);
    }
    if !use_pilot && mode.is_some() {
        ensure!(
            selection.yes("legacyReview") && !data.starts_with('['),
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
    let b = db.profile(db.bot(bot)?)?;
    let original = selection["original"].as_str().unwrap_or(b.s("memory"));
    ensure!(
        hash(original) == base,
        "記憶が変更されたため整理を中止しました"
    );
    let (shown, snapshot, status) = if use_pilot {
        salvage::materialize(original, &selection)?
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
    let mut reasons = BTreeMap::new();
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
            if topic == "archive" && use_pilot {
                let operation = if keep.is_some() {
                    "merged".to_owned()
                } else {
                    format!("retired ({})", op.s("reason"))
                };
                reasons.insert(lines[i as usize], operation);
            }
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
    let next = if original == b.s("memory") {
        next
    } else {
        let mut targets = BTreeSet::new();
        for line in moves.values().flatten() {
            if let Some(f) = memory::facts(line).first() {
                targets.insert(memorylog::key(f.s("text")));
            }
        }
        let groups = |body: &str| {
            let lines = body.lines().collect::<Vec<_>>();
            let mut grouped = BTreeMap::<String, Vec<String>>::new();
            for f in memory::facts(body) {
                let key = memorylog::key(f.s("text"));
                if targets.contains(&key) {
                    grouped
                        .entry(key)
                        .or_default()
                        .push(lines[f.n("line") as usize].trim_end().to_owned());
                }
            }
            grouped
        };
        ensure!(
            groups(original) == groups(b.s("memory")),
            "整理中に移動対象が変更されました"
        );
        memorylog::rebase(original, &next, b.s("memory"))
    };
    let mut meta = json!({"removed":removed.len(),"archived":lost,"skipped":skipped,"merged":merged,"moved":lost-merged,
        "reasons":reasons,"pilot":use_pilot});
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
    homes::check(b)?;
    let draft = db
        .rows(
            "SELECT input_chats,move_plan FROM draft_memory WHERE message=?",
            [source],
        )?
        .pop()
        .unwrap_or_default();
    let plan: V = serde_json::from_str(draft.s("move_plan")).unwrap_or_default();
    let started = Instant::now();
    let date = schedule::local(now(), "")?;
    let today = format!(
        "{:04}-{:02}-{:02}",
        date.tm_year + 1900,
        date.tm_mon + 1,
        date.tm_mday
    );
    let dir = Path::new(b.s("home")).join("memory");
    ensure!(!dir.is_symlink(), "分類の保存先を確認してください");
    fs::create_dir_all(&dir)?;
    let mut writes = vec![];
    let mut written = BTreeMap::new();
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
        let previous = memory_files::read(&path)?;
        let mut body = previous.clone().unwrap_or_default();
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
            if line.starts_with("# ") && previous.is_some() {
                continue;
            }
            let marked;
            let line = if name == "archive" && !plan.is_null() {
                let entry = memory::facts(line).into_iter().next().unwrap_or_default();
                let kind = meta["reasons"][line].as_str().unwrap_or("moved");
                marked = if meta["replaced"]
                    .as_array()
                    .is_some_and(|items| items.contains(&entry["text"]))
                {
                    format!(
                        "- {} ~~{}~~ · replaced {today}",
                        entry.s("date"),
                        entry.s("text")
                    )
                } else {
                    format!("{} · {kind} {today}", line.trim_end())
                };
                marked.as_str()
            } else {
                line
            };
            if !body.lines().any(|s| s.trim() == line.trim()) {
                if !line.starts_with("# ") {
                    *written.entry(name.as_str()).or_insert(0usize) += 1;
                }
                if !body.is_empty() && !body.ends_with('\n') {
                    body.push('\n');
                }
                body.push_str(line);
                body.push('\n');
            }
        }
        if !name.starts_with("journal/")
            && meta["moreToAdd"].is_null()
            && !meta.yes("pilot")
            && name != "archive"
            && !next.contains(&format!("memory/{name}.md"))
        {
            if !next.is_empty() && !next.ends_with('\n') {
                next.push('\n');
            }
            next.push_str(&format!("- {name} → memory/{name}.md\n"));
        }
        if previous.as_deref() != Some(&body) && !body.is_empty() {
            writes.push((path, previous, body));
        }
    }
    let length = next.trim_end().lines().count();
    ensure!(
        next.len() <= 48000 && (length <= 200 || length <= prev.trim_end().lines().count()),
        "整理後の記憶が長すぎます"
    );
    let change = memorylog::tidy_change(prev, &next)?;
    let wrote = !writes.is_empty();
    meta.as_object_mut().unwrap().remove("reasons");
    // Copy first. The original index can be restored without deleting files the owner may edit later.
    for (path, previous, body) in writes {
        ensure!(
            started.elapsed() < Duration::from_secs(60),
            "整理結果の保存が60秒を超えました"
        );
        memory_files::replace(&path, previous.as_deref(), &body)?;
    }
    ensure!(
        started.elapsed() < Duration::from_secs(60),
        "整理結果の保存が60秒を超えました"
    );
    let rev = if prev != next {
        db.update_note(&b, "MEMORY.md", &next)?;
        memorylog::record_change(db, db.last(), change, &json!({"kind":"tidy"}))?;
        Some(db.last())
    } else {
        None
    };
    if let Some(revision) = rev {
        for (topic, lines) in &moves {
            if let Some(month) = topic.strip_prefix("journal/") {
                if let Err(e) = salvage::record(db, bot, revision, month, lines) {
                    eprintln!("日誌への移動記録を保存できません。{e}");
                }
            }
        }
    }
    let remaining = memory::facts(&next)
        .iter()
        .map(|f| memorylog::key(f.s("text")))
        .collect::<BTreeSet<_>>();
    let topics = moves
        .iter()
        .filter(|(name, _)| name.as_str() != "archive")
        .filter_map(|(name, lines)| {
            let gone = lines
                .iter()
                .flat_map(|line| memory::facts(line))
                .map(|f| memorylog::key(f.s("text")))
                .filter(|k| !remaining.contains(k))
                .collect::<BTreeSet<_>>();
            let count = written
                .get(name.as_str())
                .copied()
                .unwrap_or(0)
                .max(gone.len());
            (count > 0).then(|| json!({"topic":name,"count":count}))
        })
        .collect::<Vec<_>>();
    if draft["input_chats"].is_number() {
        meta["chats"] = draft["input_chats"].clone();
    }
    meta["filed"] = json!(topics);
    let changed = rev.is_some() || wrote;
    let count = if changed {
        (meta["learned"].as_array().map_or(0, Vec::len)
            + meta["replaced"].as_array().map_or(0, Vec::len)) as i64
            + meta.n("moved")
            + meta.n("merged")
            + topics.iter().map(|t| t.n("count")).sum::<i64>()
    } else {
        0
    };
    meta["changeCount"] = json!(count);
    let row = rev.filter(|id| db.has("SELECT 1 FROM revisions WHERE bot=? AND file='MEMORY.md' AND id=? AND undoable=1 AND created>=?",
        params![bot,id,now()-90*DAY]).unwrap_or(false));
    meta["rowId"] = json!(row.map(|n| n.to_string()));
    state::finish(db, bot, plan.n("readAt"), meta.yes("moreToAdd"))?;
    db.exec("INSERT INTO suggestions(bot,body,created,kind,base,source,state,revision,plan) VALUES(?,?,?,'tidy',?,?,?,?,?)",
        params![bot,if draft.is_null() && !look::sensitive(&next) { next.as_str() } else { "" },now(),base,source,if changed{"accepted"}else{"unchanged"},row,meta])?;
    if let Some(reason) = meta["opsError"].as_str() {
        // The journal migration has already succeeded. Close the failed
        // operations without rolling back that work or advancing through.
        if db.exec("UPDATE messages SET delivery='failed',finished=?,error=? WHERE id=? AND purpose='tidy' AND delivery='running'",
            params![now(),reason,source])?==1 {
            check_failures(db,bot,"tidy",reason)?;
        }
    }
    if count > 0
        && let Some(home) = db
            .rows(
                "SELECT id FROM chats WHERE bot=? AND kind='home' AND closed=0",
                [bot],
            )?
            .first()
    {
        db.add(
            home.s("id"),
            "notice",
            &format!("記憶を{count}件整理しました。"),
            false,
            &json!({"purpose":"tidy-summary"}),
        )?;
    }
    Ok(true)
}
pub fn setting(db: &Store, b: &V) -> Result<V> {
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
    if b["tidy_since"].is_number() {
        setting["since"] = b["tidy_since"].clone();
    }
    if options["atSince"].is_number() {
        setting["atSince"] = options["atSince"].clone();
    }
    Ok(setting)
}
// An approved, pre-structured proposal can change only a heading, date
// or source. Such a revision is real but has no displayable fact delta.
fn legacy_document_undo(db: &Store, bot: &str, last: &V, history: &V) -> Result<bool> {
    let row = &history["history"][0];
    if last["state"] != "accepted" || !last["plan"].is_null()
        || row["id"] != last["revision"] || !row.yes("undoable")
        || row["after_hash"] != hash(last.s("body"))
        || look::sensitive(last.s("body"))
        || serde_json::from_str::<V>(row.s("changes"))? != json!({"added":[],"removed":[]}) {
        return Ok(false);
    }
    let id = row.n("id");
    if db.has("SELECT 1 FROM revisions WHERE bot=? AND file='MEMORY.md' AND id>?",
        params![bot,id])? {
        return Ok(false);
    }
    let before = db.one("SELECT body FROM revisions WHERE bot=? AND file='MEMORY.md' AND id=?",
        params![bot,id])?;
    let text = before.s("body");
    if text == memorylog::MASKED || look::sensitive(text) || last["base"] != hash(text)
        || text == last.s("body") || memorylog::counts(text,last.s("body")) != (0,0) {
        return Ok(false);
    }
    let b = db.bot(bot)?;
    homes::check(&b)?;
    let path = Path::new(b.s("home")).join("MEMORY.md");
    Ok(memory_files::read(&path)?.as_deref() == Some(last.s("body")))
}

pub(super) fn latest(db: &Store, bot: &str) -> Result<V> {
    // Old accepted suggestions predate the change count. A newer summary
    // without a matching history row must still supersede an older undo.
    let mut last=db.rows("SELECT * FROM suggestions WHERE bot=? AND kind='tidy'
        AND (CASE WHEN json_valid(plan) THEN coalesce(json_extract(plan,'$.changeCount'),revision IS NOT NULL)
            ELSE revision IS NOT NULL END)>0 ORDER BY id DESC LIMIT 1",[bot])?.pop().unwrap_or_default();
    if let Some(revision) = last["revision"].as_i64() {
        let history = memorylog::history(db, bot).unwrap_or_default();
        let entries = history["history"].as_array().into_iter().flatten();
        if !history["rows"].as_array().into_iter().flatten()
            .any(|r| r.s("id") == revision.to_string() && r.yes("undoable"))
            && !legacy_document_undo(db,bot,&last,&history).unwrap_or(false)
        {
            last["revision"] = V::Null;
        } else if entries.filter(|r| r.n("id") > revision).any(|r| {
            let by: V = serde_json::from_str(r.s("author")).unwrap_or_default();
            by["kind"] == "undo" && by.s("of") == revision.to_string()
        }) {
            last["state"] = json!("undone");
        }
    }
    Ok(last)
}
fn redact_summary(value: &mut V) {
    match value {
        V::String(s) if look::sensitive(s) => *s = memorylog::MASKED.into(),
        V::Array(list) => list.iter_mut().for_each(redact_summary),
        V::Object(fields) => fields.values_mut().for_each(redact_summary),
        _ => (),
    }
}
pub fn public_view(db: &Store, bot: &str) -> Result<V> {
    let mut v = view(db, bot)?;
    if let Some(row) = v["last"].as_object_mut() {
        row.remove("body");
    }
    Ok(v)
}
pub fn view(db: &Store, bot: &str) -> Result<V> {
    let mut last = latest(db, bot)?;
    if !last.is_null() {
        let mut info: V = serde_json::from_str(last.s("plan")).unwrap_or_default();
        if let Some(obj) = info.as_object_mut() {
            obj.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "learned"
                        | "replaced"
                        | "filed"
                        | "skipped"
                        | "changeCount"
                        | "merged"
                        | "moved"
                        | "archived"
                        | "removed"
                        | "rowId"
                        | "moreToAdd"
                        | "opsError"
                        | "pilot"
                        | "chats"
                )
            });
        }
        redact_summary(&mut info);
        last.as_object_mut().unwrap().remove("plan");
        last.as_object_mut().unwrap().remove("base");
        last["summary"] = info.clone();
        if last["revision"].is_null() && last["summary"].is_object() {
            last["summary"]["rowId"] = V::Null;
        }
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
    let setting = setting(db, &b)?;
    let error=db.rows("SELECT error FROM messages WHERE purpose='tidy' AND chat IN (SELECT id FROM chats WHERE bot=?) ORDER BY id DESC LIMIT 1",[bot])?.pop().unwrap_or_default();
    let body = last.as_object_mut().and_then(|r| r.remove("body"));
    let mut tidy = json!({"supportsTime":true,"last":last,"setting":setting,"running":running.iter().any(|r|r["purpose"]=="tidy"),"turnedOff":b["tidy_off"],"error":error["error"]});
    redact_summary(&mut tidy["error"]);
    redact_summary(&mut tidy["turnedOff"]);
    // The mod uses the numeric SQLite revision. The public tidyUp view uses a string.
    if last.is_object() {
        last["rowId"] = last["revision"].clone();
        if let Some(text) = body
            && !look::sensitive(text.as_str().unwrap_or_default())
        {
            last["body"] = text;
        }
    }
    Ok(
        json!({"tidyUp":tidy,"last":last,"look":if matches!(b.s("agent"),"claude"|"codex"){look::summary(db,bot)?}else{V::Null},"running":running,"isRunning":running.iter().any(|r|r["purpose"]=="tidy")}),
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
    if db.has(
        "SELECT 1 FROM tidy_wait WHERE message=? AND urgent=0",
        [mid],
    )? {
        let chat = db.chat(m.s("chat"))?;
        let bot = db.bot(chat.s("bot"))?;
        let current = setting(db, &bot)?;
        // A queued check has not started a provider. Never place it in
        // front of an owner's request that arrived while the host was full.
        if !current.yes("on")
            || current.n("atSince").max(current.n("since")) > m.n("created")
            || !agents::readable(bot.s("agent"))
            || chat["kind"] != "home"
            || db.has(
                "SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat
                 WHERE c.bot=? AND m.id<>? AND m.delivery IN ('running','queued','held')",
                params![bot["id"], mid],
            )?
        {
            let end = now();
            db.exec("UPDATE messages SET delivery='failed',finished=?,error='設定または処理状況が変わったため整理を見送りました'
                 WHERE id=? AND delivery='queued'",params![end,mid])?;
            db.exec("INSERT INTO timings(message,finished,background_pause) VALUES(?,?,'deferred')
                 ON CONFLICT(message) DO UPDATE SET finished=excluded.finished,background_pause=excluded.background_pause",
                 params![mid,end])?;
            return Ok(false);
        }
    }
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
        WHERE m.chat=? AND m.purpose='tidy' AND m.delivery='queued' AND w.urgent=0 LIMIT 1",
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
    state::tick(db, ms, fx)
}
// ECMAScript whitespace for both chat lines and memory file boundaries.
fn memory_whitespace(c: char) -> bool {
    c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())
}

// Rows arrive newest first. Charge the same labels and separators as Orca
// 1.4.329 tidyUpChatsText, but keep Pod's structured role and body fields.
fn speaker_units(role: &str) -> usize {
    if role == "owner" {
        "Owner: ".len()
    } else {
        "You: ".len()
    }
}

fn chat_tail(rows: &[V], limit: usize, mut emit: impl FnMut(&V, &str)) -> usize {
    let mut left = limit;
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            left = left.saturating_sub(1);
        }
        if left == 0 {
            break;
        }
        let text = row.s("body");
        for (start, ch) in text.char_indices().rev() {
            if ch.len_utf16() > left {
                if start + ch.len_utf8() < text.len() {
                    emit(row, &text[start + ch.len_utf8()..]);
                }
                return limit - left;
            }
            left -= ch.len_utf16();
        }
        emit(row, text);
        left = left.saturating_sub(speaker_units(row.s("role")));
    }
    limit - left
}

pub fn recent(db: &Store, bot: &str, ms: i64) -> Result<Vec<V>> {
    // Use persisted origin and accepted turns. A reply after consuming outside
    // messages isn't evidence that the owner said what that reply contains.
    let since = state::since(db, bot, ms)?;
    // The host can store an outside sender on an otherwise ordinary
    // owner row. Apply the same provenance check to the chat selection,
    // the opener, the text itself and every steer. An unreadable tag
    // cannot establish that the owner wrote a message.
    let personal = |a: &str| format!(
        "({a}.role='owner' AND {a}.source IS NULL AND {a}.compact IS NULL AND
          CASE WHEN {a}.card IS NULL THEN 1 WHEN json_valid({a}.card) THEN
            json_extract({a}.card,'$.hostInput.origin') IS NULL AND
            coalesce(json_extract({a}.card,'$.hostInput.memorySource'),'')=''
          ELSE 0 END)"
    );
    let owner = personal("m");
    let opener = personal("q");
    let steer = personal("s");
    // Order by the most recent turn (including its answer), then keep
    // only conversations with an accepted owner input during this window.
    let chats = db.rows(&format!(
        "SELECT c.id,c.title,max(m.created) AS stamp FROM chats c
         JOIN messages m ON m.chat=c.id AND m.id>coalesce(c.launch,0)
         WHERE c.bot=? AND c.kind IN ('chat','home','group') AND m.created BETWEEN ? AND ?
           AND (m.delivery='sent' OR (m.role='agent' AND m.delivery='saved'))
         GROUP BY c.id HAVING max({owner} AND m.delivery='sent' AND m.purpose IN ('','task','owner'))
         ORDER BY stamp DESC,c.id LIMIT 20"), params![bot,since,ms])?;
    let mut spare = 40_000;
    let mut reserved = Vec::new();
    let mut stmt = db.conn.prepare_cached(&format!(
        "SELECT m.role,m.body,m.created FROM messages m JOIN chats c ON c.id=m.chat
          LEFT JOIN messages q ON q.id=m.reply_to AND q.chat=m.chat
          WHERE c.id=?1 AND m.id>coalesce(c.launch,0) AND m.created BETWEEN ?2 AND ?3 AND
          (({owner} AND m.delivery='sent' AND m.purpose IN ('','task','owner'))
           OR (m.role='agent' AND c.kind IN ('home','chat') AND q.id>coalesce(c.launch,0) AND {opener}
             AND q.delivery='sent' AND q.purpose IN ('','task','owner')
             AND NOT EXISTS(SELECT 1 FROM turn_inputs i LEFT JOIN messages s ON s.id=i.message WHERE i.opener=q.id
                AND (i.kind!='steer' OR s.id IS NULL OR NOT {steer} OR s.purpose!=''))
             AND NOT EXISTS(SELECT 1 FROM messages s WHERE s.reply_to=q.id AND s.steer=1 AND s.delivery='sent'
                AND (NOT {steer} OR s.purpose!=''))))
          ORDER BY m.id DESC",
    ))?;
    for c in chats {
        if spare == 0 {
            break;
        }
        let mut records = stmt.query(params![c["id"], since, ms])?;
        let mut rows = vec![];
        let mut length = 0;
        while length < spare {
            let Some(record) = records.next()? else { break };
            let body: String = record.get(1)?;
            if look::sensitive(&body) {
                continue;
            }
            let text = body.split(memory_whitespace)
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if text.is_empty() {
                continue;
            }
            let role: String = record.get(0)?;
            length += usize::from(!rows.is_empty())
                + speaker_units(&role)
                + text.encode_utf16().count();
            let at: i64 = record.get(2)?;
            rows.push(json!({"role":role,"body":text,"at":at}));
        }
        let share = chat_tail(&rows, spare.min(4_000), |_, _| {});
        spare -= share;
        reserved.push((c, rows, share));
    }
    let mut out = vec![];
    for (chat, rows, share) in reserved {
        let start = out.len();
        let title = if look::sensitive(chat.s("title")) {
            memorylog::MASKED.to_owned()
        } else {
            context::inline(chat.s("title"), 80)
        };
        let limit = share + spare;
        let used = chat_tail(&rows, limit, |row, body| {
            out.push(json!({"chatId":chat["id"],"title":title,"role":row["role"],
                "body":body,"at":row["at"]}));
        });
        out[start..].reverse();
        spare = limit - used;
    }
    Ok(out)
}
pub fn check_failures(db: &Store, bot: &str, kind: &str, reason: &str) -> Result<()> {
    if !matches!(kind, "look" | "tidy") {
        return Ok(());
    }
    let b = db.bot(bot)?;
    let failures = if kind=="look" {
        look::streak(db,bot,i64::MAX)?.0
    }else{
    let since = b.n("tidy_since");
    let count = db.one(
        "WITH recent AS (
        SELECT m.id,m.delivery,t.background_pause FROM messages m JOIN chats c ON m.chat=c.id
        LEFT JOIN timings t ON t.message=m.id WHERE c.bot=? AND m.purpose=? AND m.created>=?
        ORDER BY m.id DESC LIMIT 50)
        SELECT count(*) AS n FROM (SELECT delivery FROM recent WHERE background_pause IS NULL
        AND delivery IN ('failed','sent') ORDER BY id DESC LIMIT 10) WHERE delivery='failed'",
        params![bot, kind, since],
    )?;
    count.n("n") as usize
    };
    if failures < 10 {
        return Ok(());
    }
    if kind == "tidy" {
        if !b.yes("auto_tidy") {
            return Ok(());
        }
        db.exec(
            "UPDATE bots SET auto_tidy=0,tidy_off=? WHERE id=?",
            params![cut(reason, 200), bot],
        )?;
        db.exec(
            "UPDATE schedules SET enabled=0 WHERE id=?",
            params![b["tidy_job"]],
        )?;
        if let Some(home) = db
            .rows(
                "SELECT id FROM chats WHERE bot=? AND kind='home' AND closed=0",
                [bot],
            )?
            .first()
        {
            db.add(
                home.s("id"),
                "notice",
                "整理が10回連続で失敗したため、メモリーのメンテナンスをオフにしました。",
                false,
                &json!({"purpose":"tidy-off"}),
            )?;
        }
    } else {
        db.exec(
            "UPDATE schedules SET enabled=0 WHERE id IN(SELECT job FROM look_policy WHERE bot=?)",
            [bot],
        )?;
        if db.exec(
            "UPDATE look_policy SET policy=json_set(policy,'$.on',json('false')) WHERE bot=? AND json_extract(policy,'$.on')=1",
            [bot],
        )? > 0 && let Some(home)=db.rows("SELECT id FROM chats WHERE bot=? AND kind='home' AND closed=0",[bot])?.pop() {
            db.add(home.s("id"),"notice","見回りが10回連続で失敗したため、見回りをオフにしました。",false,&json!({"purpose":"look-off"}))?;
        }
    }
    Ok(())
}
