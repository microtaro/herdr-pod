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
pub fn counts(before: &str, after: &str) -> (usize, usize) {
    let change = diff(before, after);
    (
        rows(&change, "added").count(),
        rows(&change, "removed").count(),
    )
}
mod sources;
pub use sources::{origin, turn_source};
pub fn tag_new(before: &str, after: &str, label: Option<&str>) -> String {
    let Some(label) = label.filter(|s| !s.is_empty()) else {
        return after.to_owned();
    };
    let mark = memory::single(label);
    let old = memory::facts(before)
        .iter()
        .map(|f| key(f.s("text")))
        .collect::<HashSet<_>>();
    let mut parts = after
        .split_inclusive('\n')
        .map(String::from)
        .collect::<Vec<_>>();
    for fact in memory::facts(after) {
        if old.contains(&key(fact.s("text"))) {
            continue;
        }
        let line = &mut parts[fact.n("line") as usize];
        let raw = line.trim_end_matches(['\n', '\r']);
        let body = raw.rsplit_once(" · from: ").map_or(raw, |s| s.0);
        *line = format!(
            "{} · from: {mark}{}",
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
pub fn witness(db: &Store, message: i64, b: &V, edits: &provider::Edits) -> Result<()> {
    let proof = edits.proof(&Path::new(b.s("home")).join("MEMORY.md"));
    db.exec(
        "INSERT OR REPLACE INTO turn_edits(message,proof) VALUES(?,?)",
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
        db.exec(
            "INSERT OR REPLACE INTO turn_edits(message,proof) VALUES(?,'{}')",
            [m.n("id")],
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
        })
    }
    pub fn settle(
        self,
        db: &Store,
        initial: Option<&str>,
        edits: &provider::Edits,
    ) -> Result<Option<String>> {
        self.try_settle(db, initial, edits, 3)
    }
    fn try_settle(
        &self,
        db: &Store,
        initial: Option<&str>,
        edits: &provider::Edits,
        remaining: u8,
    ) -> Result<Option<String>> {
        let Some(initial) = initial else {
            return Ok(None);
        };
        if !self.home.try_exists()? {
            return Ok(None);
        }
        let b = db.bot(&self.bot)?;
        let dir = Path::new(b.s("home"));
        if dir != self.home {
            return Ok(None);
        }
        let file = dir.join("MEMORY.md");
        ensure!(!file.is_symlink(), "記憶の保存先を確認してください");
        if !file.exists() || !dir.is_dir() {
            return Ok(None);
        }
        let Some(current) = context::read_memory(dir) else {
            return Ok(None);
        };
        let changes=db.rows("SELECT id,changes,undoable,after_hash,author,body FROM revisions WHERE bot=? AND id>? AND file='MEMORY.md' ORDER BY id",params![self.bot,self.revision])?;
        let mut prior = hash(initial);
        let ours = changes.iter().all(|row| {
            let valid = prior == hash(row.s("body"))
                && serde_json::from_str::<V>(row.s("author"))
                    .is_ok_and(|a| a["sessionId"] == self.chat);
            prior = row.s("after_hash").to_owned();
            valid
        });
        if changes.is_empty() && current == initial
            || changes
                .last()
                .is_some_and(|r| r["after_hash"] == hash(&current))
        {
            return Ok((!changes.is_empty() && ours).then_some(current));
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
        let mut removed = HashSet::new();
        for r in changes {
            if !r.yes("undoable") {
                return Ok(None);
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
        let session = if ours {
            writer_for(
                &self.chat,
                &peer_proof,
                edits.contains(&file),
                &peers,
                &expected,
                &final_text,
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
            tidy::exclude(db, &b, &expected, &final_text, &self.ask)?
        } else {
            final_text
        };
        let known = writer && final_text == current;
        let final_text = tag_new(&expected, &final_text, label.as_str());
        ensure!(final_text.len() <= 48000, "記憶が長すぎます");
        if context::read_memory(dir).as_deref() != Some(&current) {
            if remaining <= 1 {
                return Ok(None);
            }
            return self.try_settle(db, Some(initial), edits, remaining - 1);
        }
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
                &json!({"kind":"chat","sessionId":session,"source":label}),
            )?;
        }
        Ok(known.then_some(final_text))
    }
}
