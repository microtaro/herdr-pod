//! Memory history is a sequence of fact changes. A later edit to a
//! different fact must not prevent its owner from undoing an earlier one.
use super::*;
pub(crate) mod receipts;
use std::collections::{HashMap, HashSet, VecDeque};
const DAYS: i64 = 90 * 86_400_000;
const REMOVALS_KEPT: usize = 256;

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
// Ordinary edits work by key. A tidy-up can also consolidate copies of
// the same key. Keep both sides of those replacements for Undo.
pub fn tidy_change(before: &str, after: &str) -> Result<V> {
    let mut change = diff(before, after);
    let mut grouped = HashMap::<String, Vec<V>>::new();
    for (k, item) in entries(before) {
        grouped.entry(k).or_default().push(item);
    }
    let mut remaining = HashMap::<String, Vec<V>>::new();
    for (k, item) in entries(after) {
        remaining.entry(k).or_default().push(item);
    }
    for (k, old) in grouped {
        if let Some(items) = remaining.get(&k)
            && old.len() > items.len()
        {
            change["removed"].as_array_mut().unwrap().extend(old);
            change["added"]
                .as_array_mut()
                .unwrap()
                .extend(items.clone());
        }
    }
    for item in rows(&change, "removed") {
        ensure!(
            !look::sensitive(item.s("line")) && !look::sensitive(item.s("after")),
            "機密情報に隣接する記憶は移動できません"
        );
    }
    Ok(change)
}
pub fn counts(before: &str, after: &str) -> (usize, usize) {
    let change = diff(before, after);
    (
        rows(&change, "added").count(),
        rows(&change, "removed").count(),
    )
}
mod sources;
pub use sources::{automation_label, origin, turn_source};
pub(crate) use sources::cleaned;
pub fn tag_new(before: &str, after: &str, label: Option<&str>) -> String {
    let label = label.map(memory::single).unwrap_or_default();
    let lines = before.lines().collect::<Vec<_>>();
    let facts = memory::facts(before);
    let mut earlier = HashMap::<&str, usize>::new();
    let mut known = HashMap::new();
    for fact in &facts {
        *earlier.entry(lines[fact.n("line") as usize]).or_default() += 1;
        known.entry(key(fact.s("text"))).or_insert(fact.s("source"));
    }
    let mut parts = after
        .split_inclusive('\n')
        .map(String::from)
        .collect::<Vec<_>>();
    for fact in memory::facts(after) {
        let line = &mut parts[fact.n("line") as usize];
        let raw = line.trim_end_matches(['\n', '\r']);
        if let Some(count) = earlier.get_mut(raw)
            && *count > 0
        {
            *count -= 1;
            continue;
        }
        let body = raw.rsplit_once(" · from: ").map_or(raw, |s| s.0);
        let prefix = body.len() - body.trim_start().len();
        let mark = known.get(&key(fact.s("text"))).copied().unwrap_or(&label);
        let source = if mark.is_empty() {
            String::new()
        } else {
            format!(" · from: {mark}")
        };
        *line = format!(
            "{}{}{source}{}",
            &body[..prefix],
            memory::single(body),
            &line[raw.len()..]
        );
    }
    parts.concat()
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
fn masked_actor(actor: &V) -> V {
    let mut masked = actor.clone();
    if look::sensitive(masked.s("source")) {
        masked["source"] = json!("（非表示）");
    }
    masked
}

// The raw pre-edit snapshot is optional for reconciliation, and must never
// put a credential back into the history record after redacting the diff.
pub(super) const MASKED: &str = "（非表示）";
pub(super) fn snapshot(body: &str) -> &str {
    if look::sensitive(body) { MASKED } else { body }
}

pub fn protect(row: &mut V) -> Result<()> {
    if row["author"].is_string() {
        let by = serde_json::from_str::<V>(row.s("author"))?;
        row["author"] = json!(masked_actor(&by).to_string());
    }
    if row["changes"].is_string() {
        let mut change = serde_json::from_str::<V>(row.s("changes"))?;
        ensure!(
            change["added"].is_array() && change["removed"].is_array(),
            "履歴を確認してください"
        );
        if !redact(&mut change) {
            row["undoable"] = json!(0);
        }
        // Line witnesses are private to settlement, not history fields.
        for kind in ["added", "removed"] {
            for line in change[kind].as_array_mut().unwrap() {
                if let Some(fields) = line.as_object_mut() {
                    fields.remove("lineDigest");
                    fields.remove("afterDigest");
                }
            }
        }
        row["changes"] = json!(change.to_string());
    }
    if look::sensitive(row.s("body")) {
        row["body"] = json!("（非表示）");
        row["undoable"] = json!(0);
    }
    Ok(())
}

pub fn record(db: &Store, id: i64, before: &str, after: &str, actor: &V) -> Result<()> {
    record_change(db, id, diff(before, after), actor)
}
// A redacted line can still be a stale copy or a deliberate re-addition.
// Keep the fact key and the dated line distinguishable without storing either.
fn mask_record(change: &mut V) -> bool {
    for kind in ["added", "removed"] {
        for line in change[kind].as_array_mut().unwrap() {
            if look::sensitive(line.s("line")) {
                line["digest"] = json!(hash(&entry_key(line)));
                line["lineDigest"] = json!(hash(&key(line.s("line"))));
            }
            if kind == "added" && look::sensitive(line.s("after")) {
                line["afterDigest"] = json!(hash(&key(line.s("after"))));
            }
        }
    }
    redact(change)
}
pub fn record_change(db: &Store, id: i64, mut change: V, actor: &V) -> Result<()> {
    let whole = mask_record(&mut change);
    db.exec(
        "UPDATE revisions SET author=?,changes=?,undoable=? WHERE id=?",
        params![masked_actor(actor), change, whole, id],
    )?;
    Ok(())
}
pub fn author(db: &Store, id: i64, by: &V) -> Result<()> {
    db.exec(
        "UPDATE revisions SET author=? WHERE id=? AND file='MEMORY.md'",
        params![masked_actor(by), id],
    )?;
    Ok(())
}
pub fn history(db: &Store, bot: &str) -> Result<V> {
    let b = db.bot(bot)?;
    let mut data = db.rows(
        "SELECT id,file,created,after_hash,author,changes,undoable FROM revisions
        WHERE bot=? AND file='MEMORY.md' AND created>=? ORDER BY id DESC LIMIT 1000",
        params![bot, now() - DAYS],
    )?;
    let mut rows = vec![];
    let mut previous = None;
    for r in &mut data {
        protect(r)?;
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
                memory_files::read(&Path::new(b.s("home")).join("MEMORY.md"))?.unwrap_or_default()
            };
            let before = db.one("SELECT body FROM revisions WHERE id=?", [id])?;
            undoable &= r["after_hash"] == hash(&next);
            diff(before.s("body"), &next)
        };
        let by =
            serde_json::from_str::<V>(r.s("author")).unwrap_or_else(|_| json!({"kind":"owner"}));
        if by["kind"] != "kept" {
            previous = Some(id);
        }
        undoable &= redact(&mut change);
        if change["added"] == json!([]) && change["removed"] == json!([]) {
            continue;
        }
        let title = by["sessionId"]
            .as_str()
            .and_then(|c| db.chat(c).ok())
            .filter(|c| c["bot"] == bot)
            .map(|c| {
                if look::sensitive(c.s("title")) {
                    json!("（非表示）")
                } else {
                    c["title"].clone()
                }
            });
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
    rebase(text, proposed, text)
}
pub fn rebase(before: &str, proposed: &str, text: &str) -> String {
    let change = diff(before, proposed);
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
fn entry_digest(row: &V) -> String {
    row["digest"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| hash(&entry_key(row)))
}

// Both an on-disk deletion and a temporary omission count. A provisional
// removal has only the marker until its original turn supplies the lines.
fn removed_digests(delta: &V) -> HashSet<String> {
    rows(delta, "removed")
        .filter(|row| row["line"] != MASKED || row["digest"].is_string())
        .map(entry_digest)
        .chain(delta["withdrawn"].as_str().map(str::to_owned))
        .collect()
}

// Record a removal even if an active provider already removed it from disk.
// The revision is applied to the starting text at settlement just like a
// physical deletion. A repeated request for the same removal is a no-op.
pub fn forget_missing(db: &Store, b: &V, fact: &str) -> Result<bool> {
    let wanted = memory::forget_key(fact);
    if wanted.is_empty() {
        return Ok(false);
    }
    let digest = hash(&wanted);
    let start = db
        .rows(
            "SELECT t.message,json_extract(t.proof,'$.memory.revision') AS first
        FROM turn_edits t JOIN messages m ON m.id=t.message JOIN chats c ON c.id=m.chat
        WHERE c.bot=? AND m.delivery='running' AND c.kind!='worker'
        AND EXISTS (SELECT 1 FROM json_each(t.proof,'$.memory.keys') WHERE value=?)
        ORDER BY first, t.message LIMIT 1",
            params![b["id"], digest],
        )?
        .pop()
        .unwrap_or_default();
    let Some(first) = start["first"].as_i64() else {
        return Ok(false);
    };
    for change in db.rows(
        "SELECT changes FROM revisions WHERE bot=? AND file='MEMORY.md' AND id>?
        AND coalesce(json_extract(author,'$.kind'),'')!='kept' ORDER BY id DESC",
        params![b["id"], first],
    )? {
        let delta: V = serde_json::from_str(change.s("changes"))?;
        if rows(&delta, "added").any(|r| entry_digest(r) == digest) {
            break;
        }
        if removed_digests(&delta).contains(&digest) {
            return Ok(false);
        }
    }
    // The CLI may run in another process. Until the matching turn supplies its
    // original lines and anchors, the removal is effective but not reversible.
    let delta = json!({"added":[],"removed":[{"line":MASKED,"after":null}],
        "withdrawn":digest,"pendingTurn":start["message"]});
    db.exec("INSERT INTO revisions(bot,file,body,created,after_hash,changes,undoable) VALUES(?,'MEMORY.md',?,?,?,?,0)",
        params![b["id"],MASKED,now(),b["memoryHash"],delta])?;
    Ok(true)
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
        later.extend(removed_digests(change));
        later.extend(rows(change, "added").map(entry_digest));
    }
    let file = entries(b.s("memory"));
    let present = keys(&file);
    let change = &row["change"];
    let live = rows(change, "added")
        .filter(|r| {
            let key = entry_key(r);
            present.contains(key.as_str()) && !later.contains(&hash(&key))
        })
        .collect::<Vec<_>>();
    let restore = if live.len() == rows(change, "added").count() {
        rows(change, "removed")
            .filter(|r| !later.contains(&entry_digest(r)))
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
pub fn witness(db: &Store, message: i64, b: &V, edits: &provider::Edits) -> Result<()> {
    let proof = edits.proof(&Path::new(b.s("home")).join("MEMORY.md"));
    db.exec(
        "INSERT INTO turn_edits(message,proof) VALUES(?,?) ON CONFLICT(message) DO UPDATE SET
          proof=json_set(excluded.proof,'$.memory',json_extract(turn_edits.proof,'$.memory'))",
        params![message, proof.to_string()],
    )?;
    Ok(())
}

fn other_lines(s: &str) -> Vec<&str> {
    let indices = memory::facts(s)
        .iter()
        .map(|f| f.n("line") as usize)
        .collect::<HashSet<_>>();
    s.lines()
        .enumerate()
        .filter_map(|(n, l)| {
            let l = l.trim();
            (!l.is_empty() && !indices.contains(&n)).then_some(l)
        })
        .collect()
}

// A single completed edit is enough when alone. With concurrent chats, only
// a unique writer of every inserted fact can be identified. Never infer one
// from arrival order, a heading, a deleted fact or a partial diff.
fn writer_for(
    chat: &str,
    own: &V,
    touched: bool,
    peers: &[V],
    before: &str,
    after: &str,
) -> String {
    if peers.is_empty() {
        return if touched {
            chat.to_owned()
        } else {
            String::new()
        };
    }
    if peers.len() > 8 || other_lines(before) != other_lines(after) {
        return String::new();
    }
    let before_keys = memory::facts(before)
        .into_iter()
        .map(|f| hash(&key(f.s("text"))))
        .collect::<HashSet<_>>();
    let added = memory::facts(after)
        .into_iter()
        .map(|f| hash(&key(f.s("text"))))
        .filter(|v| !before_keys.contains(v))
        .collect::<HashSet<_>>();
    if added.is_empty() {
        return String::new();
    }
    let mut writers = HashSet::new();
    let mut check = |cid: &str, proof: &V| {
        if proof.yes("incomplete") || (proof.yes("rewrite") && !before_keys.is_empty()) {
            return false;
        }
        if let Some(list) = proof["added"].as_array() {
            let known = list.iter().filter_map(V::as_str).collect::<HashSet<_>>();
            if added.iter().all(|k| known.contains(k.as_str())) {
                writers.insert(cid.to_owned());
            }
        }
        writers.len() <= 1
    };
    if !check(chat, own) {
        return String::new();
    }
    for row in peers {
        let Ok(proof) = serde_json::from_str::<V>(row.s("proof")) else {
            return String::new();
        };
        if !proof.is_object() || !check(row.s("chat"), &proof) {
            return String::new();
        }
    }
    writers.into_iter().next().unwrap_or_default()
}

#[test]
fn overlapping_proofs() {
    let own = json!({"added":[hash("青"),hash("赤")]});
    let peer = |proof: V| json!({"chat":"b","proof":proof.to_string()});
    let decide =
        |a: &V, peers: &[V]| writer_for("a", a, true, peers, "- 白\n", "- 白\n- 青\n- 赤\n");
    let empty = json!({});
    assert_eq!(decide(&own, &[peer(empty.clone())]), "a");
    assert_eq!(decide(&empty, &[peer(own.clone())]), "b");
    assert_eq!(decide(&own, &[peer(own.clone())]), "");
    assert_eq!(decide(&own, &[peer(json!({"incomplete":true}))]), "");
    assert_eq!(decide(&own, &[json!({})]), "");
    assert_eq!(decide(&own, &vec![peer(empty.clone()); 8]), "a");
    assert_eq!(decide(&own, &vec![peer(empty.clone()); 9]), "");
    assert_eq!(
        decide(&json!({"added":[hash("青")]}), &[peer(empty.clone())]),
        ""
    );
    assert_eq!(
        writer_for(
            "a",
            &own,
            true,
            &[peer(empty)],
            "- 白\n",
            "# 別\n- 白\n- 青\n"
        ),
        ""
    );
}
pub struct Window {
    opener: i64,
    home: PathBuf,
    bot: String,
    chat: String,
    started: i64,
    source: Option<sources::Source>,
    ask: String,
    revision: i64,
    opening: String,
}
pub struct Settlement {
    pub text: String,
    pub known: bool,
    pub replay: bool,
}

fn replace_memory(file: &Path, expected: &str, updated: &str) -> Result<bool> {
    let temp = file.with_file_name(format!(".{}", uid()));
    let result = (|| {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?
            .write_all(updated.as_bytes())?;
        if file.is_symlink() || fs::read_to_string(file)? != expected {
            return Ok(false);
        }
        fs::rename(&temp, file)?;
        Ok(true)
    })();
    if !matches!(result, Ok(true)) {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn remembered_removal(recent: &mut VecDeque<String>, line: &str) {
    remember_digest(recent, hash(&key(line)));
}
fn remember_digest(recent: &mut VecDeque<String>, line: String) {
    if let Some(index) = recent.iter().position(|seen| seen == &line) {
        recent.remove(index);
    }
    recent.push_back(line);
    if recent.len() > REMOVALS_KEPT {
        recent.pop_front();
    }
}

fn stale_readditions(before: &str, after: &str, removed: &VecDeque<String>) -> HashSet<String> {
    let change = diff(before, after);
    let mut stale = HashSet::new();
    let mut written_anew = HashSet::new();
    for line in rows(&change, "added") {
        let target = if removed.contains(&hash(&key(line.s("line")))) {
            &mut stale
        } else {
            &mut written_anew
        };
        target.insert(entry_key(line));
    }
    stale.retain(|fact| !written_anew.contains(fact));
    stale
}

#[test]
fn stale_copy_guard_distinguishes_new_lines_and_limits_history() {
    let mut recent = VecDeque::new();
    for index in 0..258 {
        remembered_removal(&mut recent, &format!("- 2026-12-31 Fact {index}"));
    }
    assert_eq!(recent.len(), 256);
    let stale = stale_readditions(
        "- Existing",
        "- 2026-12-31  Fact 0\n- 2026-12-31 Fact 257",
        &recent,
    );
    assert_eq!(stale, HashSet::from(["Fact 257".to_owned()]));
    let fresh = "- 2026-12-31 Fact 257\n- 2027-01-01 Fact 257";
    assert!(stale_readditions("- Existing", fresh, &recent).is_empty());
}

impl Window {
    pub fn start(db: &Store, b: &V, c: &V, m: &V) -> Result<Self> {
        let bot = b.s("id");
        let revision = db
            .one(
                "SELECT coalesce(max(id),0) AS id FROM revisions WHERE bot=? AND file='MEMORY.md'",
                [bot],
            )?
            .n("id");

        // Forget evidence once no current turn could have overlapped it.
        db.exec("DELETE FROM turn_edits WHERE message IN (
            SELECT t.message FROM timings t JOIN messages m ON m.id=t.message JOIN chats c ON c.id=m.chat
            WHERE c.bot=?1 AND t.finished IS NOT NULL AND t.finished < coalesce((
              SELECT min(x.started) FROM timings x JOIN messages a ON a.id=x.message JOIN chats b ON b.id=a.chat
              WHERE b.bot=?1 AND a.delivery='running'),?2))",params![bot,now()])?;
        // A provider can temporarily remove a fact before the owner forgets it.
        // Only digests and the revision go to SQLite. The source stays in RAM.
        let initial = context::read_memory(Path::new(b.s("home"))).unwrap_or_default();
        let keys = memory::facts(&initial)
            .iter()
            .map(|f| hash(&key(f.s("text"))))
            .collect::<HashSet<_>>();
        db.exec(
            "INSERT OR REPLACE INTO turn_edits(message,proof) VALUES(?,?)",
            params![
                m.n("id"),
                json!({"memory":{"revision":revision,"keys":keys}})
            ],
        )?;
        Ok(Self {
            opener: m.n("id"),
            home: PathBuf::from(b.s("home")),
            bot: bot.to_owned(),
            chat: c.s("id").to_owned(),
            started: now(),
            source: origin(db, m)?,
            ask: if context::owner(c, m) {
                m.s("body").to_string()
            } else {
                String::new()
            },
            revision,
            opening: initial,
        })
    }
    #[cfg(test)]
    pub fn settle(
        self,
        db: &Store,
        initial: Option<&str>,
        edits: &provider::Edits,
    ) -> Result<Option<String>> {
        Ok(self
            .settle_turn(db, initial, edits)?
            .filter(|r| r.known)
            .map(|r| r.text))
    }
    pub fn settle_turn(
        self,
        db: &Store,
        initial: Option<&str>,
        edits: &provider::Edits,
    ) -> Result<Option<Settlement>> {
        for row in db.rows(
            "SELECT id,changes FROM revisions WHERE bot=? AND file='MEMORY.md' AND id>?
             AND json_extract(changes,'$.pendingTurn')=?",
            params![self.bot, self.revision, self.opener],
        )? {
            let mut delta: V = serde_json::from_str(row.s("changes"))?;
            let removed = entries(&self.opening)
                .into_iter()
                .filter(|(k, _)| delta["withdrawn"] == hash(k))
                .map(|(_, line)| line)
                .collect::<Vec<_>>();
            if !removed.is_empty() {
                delta["removed"] = json!(removed);
                delta.as_object_mut().unwrap().remove("pendingTurn");
                let complete = mask_record(&mut delta);
                db.exec(
                    "UPDATE revisions SET changes=?,undoable=? WHERE id=?",
                    params![delta, complete, row["id"]],
                )?;
            }
        }
        let settled=self.try_settle(db, initial, edits, 3)?;
        receipts::record(db,&self,edits)?;
        Ok(settled)
    }
    fn try_settle(
        &self,
        db: &Store,
        initial: Option<&str>,
        edits: &provider::Edits,
        remaining: u8,
    ) -> Result<Option<Settlement>> {
        let Ok(b) = db.bot(&self.bot) else {
            return Ok(None);
        };
        let dir = Path::new(b.s("home"));
        if dir != self.home {
            return Ok(None);
        }
        let file = dir.join("MEMORY.md");
        if !file.is_file() || file.is_symlink() {
            return Ok(None);
        }
        let Some(current) = context::read_memory(dir) else {
            return Ok(None);
        };
        let changes=db.rows("SELECT id,changes,after_hash,author,body FROM revisions
            WHERE bot=? AND id>? AND file='MEMORY.md' AND coalesce(json_extract(author,'$.kind'),'')!='kept'
            ORDER BY id",params![self.bot,self.revision])?;
        // Forgetting a key must survive a replay even when this or a different
        // change cannot be undone. A later explicit addition releases the key.
        let mut withdrawn = HashSet::new();
        let mut deltas = Vec::new();
        for row in &changes {
            let delta: V = serde_json::from_str(row.s("changes"))?;
            let digests = removed_digests(&delta);
            withdrawn.extend(digests.iter().cloned());
            for added in rows(&delta, "added") {
                withdrawn.remove(&entry_digest(added));
            }
            deltas.push((delta, digests));
        }
        if initial.is_none() && deltas.is_empty() {
            return Ok(None);
        }
        let initial = initial.unwrap_or(&self.opening);
        let mut prior = hash(initial);
        let ours = changes.iter().all(|row| {
            let valid = prior == hash(row.s("body"))
                && serde_json::from_str::<V>(row.s("author"))
                    .is_ok_and(|a| a["sessionId"] == self.chat);
            prior = row.s("after_hash").to_owned();
            valid
        });
        let replayed = !withdrawn.is_empty()
            && entries(&current)
                .iter()
                .any(|(k, _)| withdrawn.contains(&hash(k)));
        if !replayed
            && (changes.is_empty() && current == initial
                || changes
                    .last()
                    .is_some_and(|r| r["after_hash"] == hash(&current)))
        {
            return Ok((!changes.is_empty() && ours).then_some(Settlement {
                text: current,
                known: true,
                replay: false,
            }));
        }
        let peers = db.rows(
            "SELECT m.chat,e.proof,m.id FROM messages m JOIN chats c ON c.id=m.chat JOIN timings t ON t.message=m.id
             LEFT JOIN turn_edits e ON e.message=m.id
             WHERE c.bot=? AND c.id<>? AND c.kind<>'worker' AND coalesce(m.purpose,'') NOT IN ('look','tidy')
             AND (m.delivery='running' OR t.finished>=?) ORDER BY t.started DESC LIMIT 9",
            params![self.bot, self.chat, self.started],
        )?;
        let peer_proof = edits.proof(&file);
        let mut expected = initial.to_owned();
        let mut recent = VecDeque::new();
        let mut unknown = HashSet::new();
        let mut known_lines = None;
        for (mut delta, digests) in deltas {
            let mut removed = HashSet::new();
            for row in rows(&delta, "removed") {
                if let Some(digest) = row["lineDigest"].as_str() {
                    remember_digest(&mut recent, digest.to_owned());
                } else if row["line"] != MASKED {
                    remembered_removal(&mut recent, row.s("line"));
                } else if let Some(digest) = row["digest"].as_str().or(delta["withdrawn"].as_str())
                {
                    unknown.insert(digest.to_owned());
                }
            }
            // The file and the starting record may use different source tags.
            // Remember both forms, including the original of a masked removal.
            if !digests.is_empty() {
                for (k, line) in entries(&expected) {
                    let digest = hash(&k);
                    if digests.contains(&digest) {
                        remembered_removal(&mut recent, line.s("line"));
                        unknown.remove(&digest);
                        removed.insert(k);
                    }
                }
            }
            // A masked addition or anchor may still be on disk. Only replay
            // matching lines from this turn, never the placeholder or request.
            for row in delta["added"].as_array_mut().into_iter().flatten() {
                unknown.remove(&entry_digest(row));
                for (field, digest) in [("line", "lineDigest"), ("after", "afterDigest")] {
                    if let Some(wanted) = row[digest].as_str() {
                        let lines = known_lines.get_or_insert_with(|| {
                            self.opening
                                .lines()
                                .chain(initial.lines())
                                .chain(current.lines())
                                .map(|s| (hash(&key(s)), s))
                                .collect::<HashMap<_, _>>()
                        });
                        if let Some(raw) = lines.get(wanted) {
                            row[field] = json!(raw);
                        }
                    }
                }
            }
            expected = apply(
                &expected,
                &removed,
                &rows(&delta, "added")
                    .filter(|r| r["line"] != MASKED)
                    .collect::<Vec<_>>(),
            );
        }
        let mut stale = stale_readditions(&expected, &current, &recent);
        // A later authorized addition releases the key even if it was masked.
        // Only an unresolved provisional removal has no known line to compare.
        stale.retain(|k| withdrawn.contains(&hash(k)));
        if !unknown.is_empty() {
            stale.extend(
                entries(&current)
                    .into_iter()
                    .map(|(k, _)| k)
                    .filter(|k| unknown.contains(&hash(k))),
            );
        }
        let clean_source = tag_new(&expected, &current, None);
        let clean = drop_keys(&clean_source, &stale);
        let delta = diff(&clean, &expected);
        let restored = apply(
            &clean,
            &HashSet::new(),
            &rows(&delta, "added").collect::<Vec<_>>(),
        );
        let session = if ours {
            writer_for(
                &self.chat,
                &peer_proof,
                edits.contains(&file),
                &peers,
                &expected,
                &restored,
            )
        } else {
            String::new()
        };
        let writer = session == self.chat;
        let label = if writer {
            turn_source(db, self.opener, self.source.clone())?
        } else if let Some(peer) = peers.iter().find(|row| row["chat"] == session) {
            let id = peer.n("id");
            turn_source(
                db,
                id,
                origin(db, &db.one("SELECT * FROM messages WHERE id=?", [id])?)?,
            )?
        } else {
            V::Null
        };
        let final_text = if writer {
            tidy::exclude(db, &b, &expected, &restored, &self.ask)?
        } else {
            restored
        };
        let mut kept = diff(&clean_source, &final_text);
        let changed_by_guard =
            rows(&kept, "added").next().is_some() || rows(&kept, "removed").next().is_some();
        let known = writer && !changed_by_guard && final_text == current;
        let final_text = tag_new(&expected, &final_text, label.as_str());
        if final_text != current {
            match replace_memory(&file, &current, &final_text) {
                Ok(true) => (),
                Ok(false) if remaining > 1 => {
                    return self.try_settle(db, Some(initial), edits, remaining - 1);
                }
                Ok(false) => return Ok(None),
                Err(error) => {
                    eprintln!("記憶の更新を保存できません: {error}");
                    return Ok(None);
                }
            }
        } else if context::read_memory(dir).as_deref() != Some(&current) {
            return if remaining > 1 {
                self.try_settle(db, Some(initial), edits, remaining - 1)
            } else {
                Ok(None)
            };
        }
        if final_text != expected {
            db.exec("INSERT INTO revisions(bot,file,body,created,after_hash) VALUES(?,'MEMORY.md',?,?,?)",params![self.bot,snapshot(&expected),now(),hash(&final_text)])?;
            record(
                db,
                db.last(),
                &expected,
                &final_text,
                &json!({"kind":"chat","sessionId":session,"source":label,
                    "indexChanged":writer && other_lines(&expected)!=other_lines(&final_text)}),
            )?;
        }
        if changed_by_guard {
            redact(&mut kept);
            db.exec(
                "INSERT INTO revisions(bot,file,body,created,after_hash,author,changes,undoable)
                VALUES(?,'MEMORY.md',?,?,?,?,?,0)",
                params![
                    self.bot,
                    snapshot(&final_text),
                    now(),
                    hash(&final_text),
                    json!({"kind":"kept","sessionId":if edits.contains(&file) && (peers.is_empty() || final_text != expected && writer) {self.chat.as_str()} else {""}}),
                    kept
                ],
            )?;
        }
        Ok(writer.then_some(Settlement {
            text: final_text,
            known,
            replay: changed_by_guard,
        }))
    }
}
