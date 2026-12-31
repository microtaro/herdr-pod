//! Edit one line without reformatting markdown, comments, source labels or CRLF.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
pub const SEED: &str =
    "# Memory\n\nOne line per fact, newest first. Longer notes go in memory/<topic>.md.\n";
static SKIP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:#{1,6}(?:\s|$)|\||<!--|[\s*_=:-]+$)").unwrap());
// Legacy editors sent the date only when the separator was a fullwidth colon.
static DATE_IN_WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}：").unwrap());
static LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[-*]\s+)?(?:([0-9]{4}-[0-9]{2}-[0-9]{2})(?:\s*[:：–—-]\s*|\s+))?(.*)$")
        .unwrap()
});

pub fn openers(lines: &[String]) -> Vec<Option<usize>> {
    let mut open = None;
    let mut at = vec![None];
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        let ch = t.chars().next().unwrap_or_default();
        let n = t.chars().take_while(|c| *c == ch).count();
        if matches!(ch, '`' | '~') && n >= 3 && (ch == '~' || !t[n..].contains('`')) {
            match open {
                None => open = Some((ch, n, i)),
                Some((c, width, _)) if c == ch && n >= width && n == t.len() => open = None,
                _ => {}
            }
        }
        at.push(open.map(|v| v.2));
    }
    at
}
pub fn facts(s: &str) -> Vec<V> {
    let lines = s.lines().map(String::from).collect::<Vec<_>>();
    let marks = openers(&lines);
    let mut out = vec![];
    for (line, raw) in lines.iter().enumerate() {
        if marks[line].is_some() || marks[line + 1].is_some() {
            continue;
        }
        let t = raw.trim();
        if t.is_empty()
            || SKIP.is_match(t)
            || t == "One line per fact, newest first. Longer notes go in memory/<topic>.md."
        {
            continue;
        }
        let Some(m) = LINE.captures(t) else { continue };
        let body = m[2].trim();
        let (fact, source) = body
            .rsplit_once(" · from: ")
            .map_or((body, ""), |(v, k)| (v.trim(), k.trim()));
        out.push(json!({"line":line,"text":fact,"date":m.get(1).map(|x|x.as_str()),"source":(!source.is_empty()).then_some(source)}));
    }
    out
}
static NORMALIZE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*[\r\n\x0b\x0c\u{2028}\u{2029}]\s*").unwrap());
static SEPARATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s*·\s*(from:)").unwrap());
pub(super) fn single(s: &str) -> String {
    SEPARATOR
        .replace_all(&NORMALIZE.replace_all(s.trim(), " "), " - $1")
        .into_owned()
}
fn add(prev: &str, rows: &[V], new: &str) -> Result<Option<String>> {
    let d = schedule::local(now(), "")?;
    let added = format!(
        "- {:04}-{:02}-{:02} {new}",
        d.tm_year + 1900,
        d.tm_mon + 1,
        d.tm_mday
    );
    let parsed = facts(&added);
    let key = memorylog::key(
        parsed
            .first()
            .context("記憶する内容を指定してください")?
            .s("text"),
    );
    ensure!(!key.is_empty(), "記憶する内容を指定してください");
    if rows.iter().any(|f| memorylog::key(f.s("text")) == key) {
        return Ok(None);
    }
    let nl = if prev.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines = prev
        .replace("\r\n", "\n")
        .split('\n')
        .map(String::from)
        .collect::<Vec<_>>();
    let first = rows.iter().map(|f| f.n("line") as usize).find(|&i| {
        let raw = lines[i].trim_start();
        raw.strip_prefix(['-', '*'])
            .is_some_and(|s| s.starts_with(char::is_whitespace))
    });
    let pos = first.or_else(|| openers(&lines)[lines.len()]);
    let next = if let Some(i) = pos {
        lines.insert(i, added);
        lines.join(nl)
    } else if prev.trim_end().is_empty() {
        format!("{added}{nl}")
    } else {
        format!("{}{nl}{nl}{added}{nl}", prev.trim_end())
    };
    Ok(Some(memorylog::apply_edit(prev, &next)))
}

fn edit(prev: &str, f: &V, new: &str) -> String {
    let nl = if prev.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines = prev
        .replace("\r\n", "\n")
        .split('\n')
        .map(String::from)
        .collect::<Vec<_>>();
    let raw = &mut lines[f.n("line") as usize];
    let body = raw.trim_start();
    let first = body
        .strip_prefix(['-', '*'])
        .filter(|s| s.starts_with(char::is_whitespace))
        .map_or(body, str::trim_start);
    let mut words = String::new();
    if let Some(d) = f["date"].as_str() {
        words.push_str(d);
        words.push(' ');
    }
    words.push_str(new);
    if let Some(s) = f["source"].as_str() {
        words.push_str(" · from: ");
        words.push_str(s);
    }
    let prefix = &raw[..raw.len() - first.len()];
    for candidate in [format!("{prefix}{words}"), format!("- {words}")] {
        if !facts(&candidate).is_empty() {
            *raw = candidate;
            break;
        }
    }
    memorylog::apply_edit(prev, &lines.join(nl))
}
// Resolve the same single fact on disk and in the active turn's record.
pub(super) fn forget_key(request: &str) -> String {
    let request = request.trim();
    let wanted = request
        .strip_prefix(['-', '*'])
        .filter(|s| s.starts_with(char::is_whitespace))
        .map_or(request, str::trim_start);
    if wanted.contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        return String::new();
    }
    facts(&format!("- {wanted}"))
        .first()
        .map(|f| memorylog::key(f.s("text")))
        .unwrap_or_default()
}

// Use the same dated entries and line/source checks for edits in a
// settings draft as for immediate owner actions in the records view.
fn edited(prev: &str, rows: &[V], op: &str, p: &V) -> Result<Option<String>> {
    let next = if op == "memory.forget" {
        let key = forget_key(p.field("fact", 6000)?);
        if key.is_empty() {
            prev.to_string()
        } else {
            memorylog::drop_keys(prev, &[key].into_iter().collect())
        }
    } else {
        let new = single(p.field("text", 6000)?);
        ensure!(
            !new.trim_matches([' ', '-', '*', ':', '：', '–', '—'])
                .is_empty(),
            "記憶する内容を指定してください"
        );
        if p["fact"].is_string() {
            let matches_line = |r: &&V| p["line"].is_null() || p["line"] == r["line"];
            if let Some(f) = rows
                .iter()
                .filter(matches_line)
                .find(|r| r["text"] == p["fact"])
            {
                edit(prev, f, &new)
            } else {
                // Older editors include the date in both the key and the replacement.
                let requested = p.s("fact");
                ensure!(
                    !requested.contains(['\n', '\r']),
                    "記憶は1行で指定してください"
                );
                ensure!(
                    DATE_IN_WORDS.is_match(requested),
                    "指定した記憶は変更されました"
                );
                let lines: Vec<_> = prev.lines().collect();
                let asked = facts(requested)
                    .into_iter()
                    .next()
                    .context("記憶を確認してください")?;
                let mut found = rows
                    .iter()
                    .filter(matches_line)
                    .find(|r| {
                        r["text"] == asked["text"]
                            && r["date"] == asked["date"]
                            && lines
                                .get(r.n("line") as usize)
                                .is_some_and(|line| line.contains(requested))
                    })
                    .context("指定した記憶は変更されました")?
                    .clone();
                found["date"] = V::Null;
                edit(prev, &found, &new)
            }
        } else {
            let Some(next) = add(prev, rows, &new)? else {
                return Ok(None);
            };
            next
        }
    };
    Ok(Some(next))
}

pub fn draft(db: &Store, p: &V) -> Result<V> {
    let prev = p["body"].as_str().context("記憶を確認してください")?;
    let action = p.s("action");
    let next = match action {
        "parse" => prev.to_string(),
        "add" | "edit" | "forget" => {
            let op = if action == "forget" {
                "memory.forget"
            } else {
                "memory.edit"
            };
            if action == "edit" {
                p.field("fact", 6000)?;
            }
            edited(prev, &facts(prev), op, p)?.context("すでに記憶されています")?
        }
        "undo" => {
            let b = db.profile(db.bot(p.s("bot"))?)?;
            ensure!(
                prev == b.s("memory") && p["memoryHash"] == b["memoryHash"],
                "記憶を保存してから履歴を開き直してください"
            );
            memorylog::undo(db, &b, p.n("id"))?
        }
        _ => bail!("記憶の操作を確認してください"),
    };
    ensure!(
        next.len() <= 48000.max(prev.len()),
        "記憶は現在の長さか 48 KB の範囲で入力してください"
    );
    Ok(json!({"body":next,"facts":facts(&next)}))
}

// Editor operations never submit the rest of the profile. Validate the same
// version for explicit whole-file saves and for individual fact changes.
pub fn save_note(db: &Store, p: &V) -> Result<V> {
    if p["topic"].is_string() {
        ensure!(
            p.s("action") == "replace",
            "トピックの操作を確認してください"
        );
        return memory_files::topic(db, p, true);
    }
    let mut b = db.bot(p.field("bot", 128)?)?;
    homes::check(&b)?;
    let (key, name) = match p.s("file") {
        "SOUL.md" => ("role", "SOUL.md"),
        "MEMORY.md" => ("memory", "MEMORY.md"),
        _ => bail!("ボットの文書を選択してください"),
    };
    let version = format!("{key}Hash");
    let prev = memory_files::document(db, p)?;
    ensure!(
        p["expected"].is_string() && p["expected"] == prev["hash"],
        memory_files::Changed
    );
    if p.s("action") == "replace" {
        let text = p["body"].as_str().context("文書を確認してください")?;
        b[&version] = p["expected"].clone();
        db.update_note(&b, name, text)?;
        return Ok(
            json!({"body":text,"hash":hash(text),"facts":if key=="memory"{facts(text)}else{vec![]}}),
        );
    } else {
        ensure!(key == "memory", "対象は MEMORY.md のみです");
        let op = match p.s("action") {
            "add" => "memory.edit",
            "edit" => {
                p.field("fact", 6000)?;
                "memory.edit"
            }
            "forget" => "memory.forget",
            "undo" => "memory.undo",
            _ => bail!("記憶の操作を確認してください"),
        };
        let mut args =
            json!({"bot":b["id"],"memoryHash":p["expected"],"text":p["text"],"id":p["id"]});
        if matches!(p.s("action"), "edit" | "forget") {
            args["fact"] = p["fact"].clone();
            args["line"] = p["line"].clone();
        }
        let r = change(db, op, &args)?;
        ensure!(!r.yes("alreadyInMemory"), "すでに記憶されています");
    }
    memory_files::document(db, p)
}

pub fn change(db: &Store, op: &str, p: &V) -> Result<V> {
    change_as(db, op, p, None)
}
pub fn change_as(db: &Store, op: &str, p: &V, source: Option<&str>) -> Result<V> {
    for attempt in 1..=3 {
        db.conn.execute_batch("SAVEPOINT edit_memory")?;
        let result = change_once(db, op, p, source);
        if result.is_err() {
            db.conn.execute_batch("ROLLBACK TO edit_memory")?;
        }
        db.conn.execute_batch("RELEASE edit_memory")?;
        if attempt == 3
            || !result
                .as_ref()
                .is_err_and(|err| err.is::<memory_files::Changed>())
        {
            return result;
        }
    }
    unreachable!()
}

fn change_once(db: &Store, op: &str, p: &V, source: Option<&str>) -> Result<V> {
    let mut b = db.bot(p.field("bot", 128)?)?;
    homes::check(&b)?;
    let memory = memory_files::read(&Path::new(b.s("home")).join("MEMORY.md"))?.unwrap_or_default();
    b["facts"] = json!(facts(&memory));
    b["memoryHash"] = json!(hash(&memory));
    b["memory"] = json!(memory);
    let prev = b.s("memory");
    if !p["memoryHash"].is_null() {
        ensure!(
            p["memoryHash"] == b["memoryHash"],
            "記憶が更新されました。開き直してください"
        );
    }
    let next = if op == "memory.undo" {
        memorylog::undo(db, &b, p.n("id"))?
    } else if op == "tidy.undo" {
        let s = tidy::latest(db, b.s("id"))?;
        ensure!(
            s["revision"].is_i64() && s["revision"] == p["id"],
            "tidy_up_stale 最後の整理を選んでください"
        );
        if s["state"] == "undone" {
            prev.to_owned()
        } else {
            let id = s.n("revision");
            let rev = db.one(
                "SELECT * FROM revisions WHERE bot=? AND file='MEMORY.md' AND id=?",
                params![b["id"], id],
            )?;
            // Duplicate lines merged by the tidy-up can share a single fact key.
            // Keep exact formatting only for an untouched document.
            let next = if rev["after_hash"] == b["memoryHash"]
                && rev.s("body") != memorylog::MASKED
                && !look::sensitive(rev.s("body"))
                && rev.yes("undoable")
                && rev.n("created") >= now() - 90 * 86_400_000
                && !db.has(
                    "SELECT 1 FROM revisions WHERE bot=? AND file='MEMORY.md' AND id>?
                     AND coalesce(json_extract(author,'$.kind'),'')!='kept'",
                    params![b["id"], id],
                )? {
                rev.s("body").to_owned()
            } else {
                memorylog::undo(db, &b, id)?
            };
            if next != prev {
                db.exec(
                    "UPDATE suggestions SET state='undone' WHERE id=?",
                    [s.n("id")],
                )?;
            }
            next
        }
    } else {
        let Some(next) = edited(prev, b["facts"].as_array().unwrap(), op, p)? else {
            return Ok(json!({"alreadyInMemory":true}));
        };
        next
    };
    let next = if op == "memory.edit" && p["callerSessionId"].is_string() && p["fact"].is_null() {
        // The mailbox supplies this label from the recorded caller. It is never read from text.
        memorylog::tag_new(prev, &next, source)
    } else {
        next
    };
    let forgotten =
        next == prev && op == "memory.forget" && memorylog::forget_missing(db, &b, p.s("fact"))?;
    if next == prev && !forgotten {
        return Ok(
            json!({"changed":false,"forgot":false,"undone":false,"tidyUp":if op=="tidy.undo"{tidy::view(db,b.s("id"))?["tidyUp"].take()}else{V::Null}}),
        );
    }
    if op == "memory.edit"
        && p["callerSessionId"].is_string()
        && p["fact"].is_null()
        && tidy::exclude(db, &b, prev, &next, p.s("ownerWords"))? != next
    {
        return Ok(json!({"changed":false,"keptOut":true}));
    }
    if !forgotten {
        db.update_note(&b, "MEMORY.md", &next)?;
    }
    let actor = if op.ends_with(".undo") {
        json!({"kind":"undo","of":p.n("id").to_string()})
    } else if p["callerSessionId"].is_string() {
        json!({"kind":if op=="memory.forget"{"bot"}else{"chat"},"sessionId":p["callerSessionId"],"source":null})
    } else if p["botId"].is_string() {
        json!({"kind":"owner","via":"cli"})
    } else {
        json!({"kind":"owner"})
    };
    memorylog::author(db, db.last(), &actor)?;
    Ok(
        json!({"changed":true,"alreadyInMemory":false,"revision":db.last(),"memoryHash":hash(&next),"undone":op.ends_with(".undo"),"forgot":op=="memory.forget","tidyUp":if op=="tidy.undo"{tidy::view(db,b.s("id"))?["tidyUp"].take()}else{V::Null}}),
    )
}
