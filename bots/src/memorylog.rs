//! Memory history is a sequence of fact changes. A later edit to a
//! different fact must not prevent its owner from undoing an earlier one.
use super::*;
use std::collections::{HashMap, HashSet};
const DAYS: i64 = 90 * 86_400_000;

pub fn key(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn entry_key(e: &V) -> String {
    memory::facts(e.s("line"))
        .first()
        .map(|f| key(f.s("text")))
        .unwrap_or_default()
}
fn entries(text: &str) -> Vec<(String, V)> {
    let mut facts = memory::facts(text).into_iter().peekable();
    let mut after = None;
    let mut out = vec![];
    for (n, line) in text.lines().enumerate() {
        if let Some(f) = facts.next_if(|f| f.n("line") == n as i64) {
            out.push((key(f.s("text")), json!({"line":line,"after":after})));
        }
        if !line.trim().is_empty() {
            after = Some(line)
        }
    }
    out
}
fn keys(entries: &[(String, V)]) -> HashSet<&str> {
    entries.iter().map(|e| e.0.as_str()).collect()
}
fn diff(prev: &str, next: &str) -> V {
    let before = entries(prev);
    let after = entries(next);
    let only = |a: &[(String, V)], b: &[(String, V)]| {
        let present = keys(b);
        a.iter()
            .filter(|(k, _)| !present.contains(k.as_str()))
            .map(|e| &e.1)
            .cloned()
            .collect::<Vec<_>>()
    };
    json!({"added":only(&after,&before),"removed":only(&before,&after)})
}
fn redact(change: &mut V) -> bool {
    let mut whole = true;
    for kind in ["added", "removed"] {
        for line in change[kind].as_array_mut().unwrap() {
            for k in ["line", "after"] {
                if look::sensitive(line.s(k)) {
                    line[k] = json!("（非表示）");
                    whole = false;
                }
            }
        }
    }
    whole
}
pub fn record(db: &Store, id: i64, before: &str, after: &str, actor: &V) -> Result<()> {
    let mut change = diff(before, after);
    let whole = redact(&mut change);
    db.exec(
        "UPDATE revisions SET author=?,changes=?,undoable=? WHERE id=?",
        params![actor, change, whole, id],
    )?;
    Ok(())
}
pub fn author(db: &Store, id: i64, by: &V) -> Result<()> {
    db.exec(
        "UPDATE revisions SET author=? WHERE id=? AND file='MEMORY.md'",
        params![by, id],
    )?;
    Ok(())
}
pub fn history(db: &Store, bot: &str) -> Result<V> {
    let b = db.bot(bot)?;
    let data=db.rows("SELECT id,file,created,after_hash,author,changes,undoable FROM revisions WHERE bot=? AND file='MEMORY.md' AND created>=? ORDER BY id DESC",params![bot,now()-DAYS])?;
    let mut rows = vec![];
    let mut previous = None;
    for r in &data {
        let id = r.n("id");
        let mut undoable = r.yes("undoable");
        let mut change = if let Some(encoded) = r["changes"].as_str() {
            serde_json::from_str::<V>(encoded)?
        } else {
            // Old databases kept only the original and a checksum. A
            // later external edit is not part of this revision.
            let next = if let Some(p) = previous {
                db.one("SELECT body FROM revisions WHERE id=?", [p])?
                    .s("body")
                    .to_string()
            } else {
                notes(Path::new(b.s("home")), false)?
                    .s("memory")
                    .to_string()
            };
            let before = db.one("SELECT body FROM revisions WHERE id=?", [id])?;
            undoable &= r["after_hash"] == hash(&next);
            diff(before.s("body"), &next)
        };
        previous = Some(id);
        undoable &= redact(&mut change);
        if change["added"] == json!([]) && change["removed"] == json!([]) {
            continue;
        }
        let by =
            serde_json::from_str::<V>(r.s("author")).unwrap_or_else(|_| json!({"kind":"owner"}));
        let title = by["sessionId"]
            .as_str()
            .and_then(|c| db.chat(c).ok())
            .map(|c| c["title"].clone());
        rows.push(json!({"id":id.to_string(),"at":r["created"],"by":by,"chat":title,"change":change,"undoable":undoable}));
    }
    Ok(json!({"rows":rows,"history":data}))
}
fn rows<'a>(change: &'a V, field: &str) -> impl Iterator<Item = &'a V> {
    change[field].as_array().into_iter().flatten()
}
// An RPC requests a change of facts, not a replacement of the file. Apply
// the difference against the current lines, using the same anchors as undo.
pub fn apply_edit(text: &str, proposed: &str) -> String {
    let change = diff(text, proposed);
    let remove = rows(&change, "removed").map(entry_key).collect();
    let add = rows(&change, "added").collect::<Vec<_>>();
    apply(text, &remove, &add)
}
pub fn drop_keys(text: &str, removed: &HashSet<String>) -> String {
    let indices = memory::facts(text)
        .into_iter()
        .filter(|f| removed.contains(&key(f.s("text"))))
        .map(|f| f.n("line") as usize)
        .collect::<HashSet<_>>();
    if indices.is_empty() {
        return text.to_owned();
    }
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    text.replace("\r\n", "\n")
        .split('\n')
        .enumerate()
        .filter(|p| !indices.contains(&p.0))
        .map(|p| p.1)
        .collect::<Vec<_>>()
        .join(nl)
}
fn apply(text: &str, removed: &HashSet<String>, add: &[&V]) -> String {
    if removed.is_empty() && add.is_empty() {
        return text.to_owned();
    }
    let kept = drop_keys(text, removed);
    if add.is_empty() {
        return kept;
    }
    let left = entries(&kept);
    let present = keys(&left);
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines = kept
        .replace("\r\n", "\n")
        .split('\n')
        .map(String::from)
        .collect::<Vec<_>>();
    for item in add {
        if present.contains(entry_key(item).as_str()) {
            continue;
        }
        let at = match item["after"].as_str() {
            None => 0,
            Some(anchor) => {
                let fences = memory::openers(&lines);
                let location = |needle: &str| {
                    lines.iter().enumerate().rev().find_map(|(i, s)| {
                        (s == needle && fences[i + 1].is_none()).then_some(i + 1)
                    })
                };
                location(anchor)
                    .or_else(|| {
                        let key = entry_key(&json!({"line":anchor}));
                        if key.is_empty() {
                            return None;
                        }
                        entries(&lines.join(nl))
                            .iter()
                            .rev()
                            .find(|(k, _)| k == &key)
                            .and_then(|(_, line)| location(line.s("line")))
                    })
                    .unwrap_or_else(|| {
                        fences[lines.len()].unwrap_or_else(|| {
                            lines
                                .iter()
                                .rposition(|v| !v.trim().is_empty())
                                .map_or(0, |at| at + 1)
                        })
                    })
            }
        };
        lines.insert(at, item.s("line").to_owned());
    }
    lines.join(nl)
}
pub fn undo(db: &Store, b: &V, id: i64) -> Result<String> {
    let history = history(db, b.s("id"))?;
    let list = history["rows"].as_array().unwrap();
    let requested = id.to_string();
    let pos = list
        .iter()
        .position(|r| r.s("id") == requested)
        .context("戻せる記録がありません")?;
    let row = &list[pos];
    ensure!(
        row.yes("undoable"),
        "非表示の情報を含む変更は復元できません"
    );
    let mut later = HashSet::new();
    for entry in &list[..pos] {
        if entry["by"]["kind"] == "kept" {
            continue;
        }
        let change = &entry["change"];
        later.extend(
            rows(change, "added")
                .chain(rows(change, "removed"))
                .map(entry_key),
        );
    }
    let file = entries(b.s("memory"));
    let present = keys(&file);
    let change = &row["change"];
    let live = rows(change, "added")
        .filter(|r| {
            let key = entry_key(r);
            present.contains(key.as_str()) && !later.contains(&key)
        })
        .collect::<Vec<_>>();
    let restore = if live.len() == rows(change, "added").count() {
        rows(change, "removed")
            .filter(|r| !later.contains(&entry_key(r)))
            .collect::<Vec<_>>()
    } else {
        vec![]
    };
    // A tidy undo can restore the record of a fact that was already in the file.
    let remove = live
        .into_iter()
        .filter(|r| !r.yes("alreadyInFile"))
        .map(entry_key)
        .collect();
    Ok(apply(b.s("memory"), &remove, &restore))
}

// An agent may edit its MEMORY.md directly. Compare its output with the
// latest authorized edits, not simply the file as it was at turn start.
pub struct Window {
    bot: String,
    chat: String,
    initial: String,
    revision: i64,
}
impl Window {
    pub fn start(db: &Store, b: &V, c: &V) -> Result<Self> {
        let bot = b.s("id");
        let revision = db
            .one(
                "SELECT coalesce(max(id),0) AS id FROM revisions WHERE bot=? AND file='MEMORY.md'",
                [bot],
            )?
            .n("id");
        let initial = notes(Path::new(b.s("home")), false)?.s("memory").to_owned();
        Ok(Self {
            bot: bot.to_owned(),
            chat: c.s("id").to_owned(),
            initial,
            revision,
        })
    }
    pub fn settle(self, db: &Store) -> Result<()> {
        let b = db.bot(&self.bot)?;
        let dir = Path::new(b.s("home"));
        let file = dir.join("MEMORY.md");
        ensure!(!file.is_symlink(), "記憶の保存先を確認してください");
        let current = notes(dir, false)?.s("memory").to_owned();
        let changes=db.rows("SELECT id,changes,undoable,after_hash FROM revisions WHERE bot=? AND id>? AND file='MEMORY.md' ORDER BY id",params![self.bot,self.revision])?;
        if changes.is_empty() && current == self.initial
            || changes
                .last()
                .is_some_and(|r| r["after_hash"] == hash(&current))
        {
            return Ok(());
        }
        let mut expected = self.initial;
        let mut removed = HashSet::new();
        for r in changes {
            if !r.yes("undoable") {
                return Ok(());
            }
            let delta: V = serde_json::from_str(r.s("changes"))?;
            for row in rows(&delta, "removed") {
                removed.insert(entry_key(row));
            }
            for row in rows(&delta, "added") {
                removed.remove(&entry_key(row));
            }
            expected = apply(
                &expected,
                &removed,
                &rows(&delta, "added").collect::<Vec<_>>(),
            );
        }
        let old = memory::facts(&expected);
        let known = old
            .iter()
            .map(|f| (key(f.s("text")), f.s("source")))
            .collect::<HashMap<_, _>>();
        let mut parts = current
            .split_inclusive('\n')
            .map(String::from)
            .collect::<Vec<_>>();
        for f in memory::facts(&current) {
            let source = known.get(&key(f.s("text"))).copied().unwrap_or("");
            if source != f.s("source") {
                let line = &mut parts[f.n("line") as usize];
                let body = line.trim_end_matches(['\r', '\n']);
                let content = body.rsplit_once(" · from: ").map_or(body, |s| s.0);
                let mark = if source.is_empty() {
                    String::new()
                } else {
                    format!(" · from: {source}")
                };
                *line = format!("{content}{mark}{}", &line[body.len()..]);
            }
        }
        let clean = parts.concat();
        let delta = diff(&clean, &expected);
        let final_text = apply(&clean, &removed, &rows(&delta, "added").collect::<Vec<_>>());
        ensure!(final_text.len() <= 48000, "記憶が長すぎます");
        if final_text != current {
            atomic(&file, &final_text)?
        }
        if final_text != expected {
            db.exec("INSERT INTO revisions(bot,file,body,created,after_hash) VALUES(?,'MEMORY.md',?,?,?)",params![self.bot,expected,now(),hash(&final_text)])?;
            record(
                db,
                db.last(),
                &expected,
                &final_text,
                &json!({"kind":"chat","sessionId":self.chat,"source":null}),
            )?;
        }
        Ok(())
    }
}
