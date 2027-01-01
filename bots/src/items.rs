//! Local item commands. A multipart edit, its events, and the mailbox entries
//! for the responsible chat are committed by the same Store transaction.
use super::*;
pub(super) mod advice;
pub(super) mod answers;
pub(super) mod assign;
pub(super) mod cli;
pub(super) mod journal;
pub(super) mod marks;
pub(super) mod notice;
pub(super) mod pr;
mod read;
pub(crate) mod skills;
use std::collections::HashSet;

const STATES: [&str; 6] = [
    "planned",
    "working",
    "waiting",
    "needs_you",
    "done",
    "canceled",
];
fn event_key(e: i64) -> V {
    if e > 0 {
        json!(format!("e{e}"))
    } else {
        V::Null
    }
}
fn recent(db: &Store, id: i64) -> Result<i64> {
    Ok(db
        .one(
            "SELECT coalesce(max(id),0) AS n FROM events WHERE item=?",
            [id],
        )?
        .n("n"))
}
pub(super) fn resolve(db: &Store, key: &str) -> Result<i64> {
    if let Ok(n) = key.trim().parse::<i64>() {
        ensure!(n > 0, "仕事番号が違います");
        return Ok(n);
    }
    Ok(db
        .one("SELECT item FROM item_identity WHERE uid=?", [key.trim()])
        .context("仕事が見つかりません")?
        .n("item"))
}
pub(super) fn identifier(db: &Store, id: i64) -> Result<V> {
    Ok(db.one("SELECT uid FROM item_identity WHERE item=?", [id])?["uid"].take())
}
fn expose(mut row: V) -> V {
    for (to, from) in [
        ("number", "id"),
        ("ownerBotId", "bot"),
        ("chatId", "chat"),
        ("version", "revision"),
        ("status", "state"),
        ("doneMeans", "goal"),
        ("lastActivityAt", "last_active"),
    ] {
        row[to] = row[from].clone();
    }
    row["questionId"] = event_key(row.n("question_event"));
    row["lastEventId"] = event_key(row.n("last_event"));
    row["othersLastEventId"] = json!(format!("e{}", row.n("others_event")));
    row
}
const VIEW: &str = "SELECT i.*, (SELECT uid FROM item_identity WHERE item=i.id) AS uid,
    b.name AS owner_name,c.title AS chat_title,c.kind AS chat_kind,coalesce(m.bot,m.former_bot) AS maker_bot,coalesce(creator.name,m.former_name) AS maker_name,
    coalesce((SELECT min(e.created) FROM events e WHERE e.item=i.id),i.updated) AS createdAt,
    coalesce((SELECT e.created FROM events e WHERE e.item=i.id AND e.kind NOT IN ('snooze','unsnooze','wait_ended') AND e.actor NOT IN ('waiting-check-back','usage-limit','bot-deleted') ORDER BY e.id DESC LIMIT 1),i.updated) AS last_active,
    CASE WHEN i.reason='Bot deleted' AND EXISTS(SELECT 1 FROM item_identity WHERE item=i.id AND retired_bot IS NOT NULL)
        THEN i.updated ELSE (SELECT e.created FROM events e WHERE e.item=i.id AND e.kind='state' ORDER BY id DESC LIMIT 1) END AS state_at,
    (SELECT max(e.id) FROM events e WHERE e.item=i.id) AS last_event,
    (SELECT coalesce(max(e.id),0) FROM events e WHERE e.item=i.id AND e.actor!='owner') AS others_event
    FROM items i LEFT JOIN bots b ON b.id=i.bot LEFT JOIN chats c ON c.id=i.chat LEFT JOIN chats m ON m.id=i.made_by LEFT JOIN bots creator ON creator.id=m.bot";
pub(crate) fn receipt(db: &Store, id: i64) -> Result<V> {
    let mut row = expose(db.one(&format!("{VIEW} WHERE i.id=?"), [id])?);
    read::enrich(db, std::slice::from_mut(&mut row), false)?;
    Ok(row)
}
fn supported(p: &V, capability: &str) -> bool {
    p["clientKind"].is_null()
        || p["clientCapabilities"]
            .as_array()
            .is_some_and(|caps| caps.iter().any(|v| v == capability))
}

fn compat(p: &V, out: &mut V) {
    if p["clientKind"].is_null() {
        return;
    }
    let waiting = supported(p, "bots.item-waiting.v1");
    let ended = supported(p, "items.wait-ended.v1");
    let reassigned = p["clientKind"] == "desktop"
        || p["clientKind"] != "mobile" && supported(p, "bots.item-reassign.v1");
    if !waiting {
        let adapt = |row: &mut V| {
            for key in ["status", "state"] {
                if row[key] == "waiting" {
                    row[key] = json!("working");
                }
            }
        };
        if out["item"].is_object() {
            adapt(&mut out["item"]);
        }
        for row in out["items"].as_array_mut().into_iter().flatten() {
            adapt(row);
        }
        if let Some(counts) = out["counts"].as_object_mut()
            && let Some(n) = counts.remove("waiting")
        {
            let total =
                counts.get("working").and_then(V::as_i64).unwrap_or(0) + n.as_i64().unwrap_or(0);
            counts.insert("working".into(), json!(total));
        }
    }
    if let Some(events) = out["events"].as_array_mut() {
        events.retain(|e| {
            (ended || e["kind"] != "wait_ended") && (reassigned || e["kind"] != "reassigned")
        });
        if !waiting {
            for e in events.iter_mut().filter(|e| e["kind"] == "status") {
                for key in ["from", "to"] {
                    if e["data"][key] == "waiting" {
                        e["data"][key] = json!("working");
                    }
                }
            }
        }
    }
}

pub fn show(db: &Store, op: &str, p: &V, bot: &V) -> Result<V> {
    let id = p.n("item");
    let mut row = expose(db.one(
        &format!("{VIEW} WHERE i.id=?1 AND (?2 IS NULL OR (i.bot=?2 AND (?3 OR i.personal=0)))"),
        params![id, bot, op == "bots.items.owner.show"],
    )?);
    read::enrich(db, std::slice::from_mut(&mut row), p.yes("summary"))?;
    let newest = op.contains(".owner.") && p.yes("newest");
    let n = if op.contains(".owner.") {
        50
    } else {
        p["limit"].as_i64().unwrap_or(50).clamp(1, 50)
    };
    for k in ["before", "after"] {
        ensure!(
            p[k].is_null() || p[k].as_i64().is_some_and(|v| v >= 0),
            "履歴の番号を確認してください"
        );
    }
    let mut events = if newest {
        db.rows("SELECT events.*,coalesce((SELECT first_event FROM item_actions WHERE event=events.id),events.id) AS action,(SELECT coalesce(c.bot,c.former_bot) FROM chats c WHERE c.id=events.actor) AS actor_bot FROM events WHERE item=?1 AND (?2 IS NULL OR id<?2) ORDER BY id DESC LIMIT ?3",params![id,p["before"],n+1])?
    } else {
        db.rows(
            "SELECT events.*,coalesce((SELECT first_event FROM item_actions WHERE event=events.id),events.id) AS action,(SELECT coalesce(c.bot,c.former_bot) FROM chats c WHERE c.id=events.actor) AS actor_bot FROM events WHERE item=? AND id>? ORDER BY id LIMIT ?",
            [id, p.n("after"), n + 1],
        )?
    };
    let more = events.len() > n as usize;
    events.truncate(n as usize);
    let mut result = json!({"item":row,"questions":db.rows("SELECT * FROM questions WHERE item=? ORDER BY id",[id])?,"links":db.rows("SELECT * FROM links WHERE item=? ORDER BY id",[id])?,"dispatches":db.rows("SELECT * FROM dispatches WHERE item=?",[id])?});
    if op == "bots.items.show" && !matches!(result["item"].s("state"), "done" | "canceled") {
        let open=db.rows("SELECT event_id,prompt FROM questions WHERE item=? AND canceled=0 AND answer IS NULL AND event_id IS NOT NULL ORDER BY event_id DESC,id",[id])?;
        if let Some(q) = open.first()
            && q["event_id"] != result["item"]["question_event"]
        {
            let event = q.n("event_id");
            let mut qs = vec![];
            for question in open.iter().filter(|r| r.n("event_id") == event) {
                qs.push(question["prompt"].clone());
            }
            result["openAsk"] = json!({"eventId":event_key(event),"questions":qs});
        }
    }
    for e in &mut events {
        read::event(e)?;
    }
    if more {
        result[if newest {
            "earlierCursor"
        } else {
            "nextCursor"
        }] = events.last().unwrap()["eventId"].clone();
    }
    if newest {
        events.reverse();
    }
    if op.contains(".owner.") && p.yes("eventsOnly") {
        for key in ["item", "questions", "links", "dispatches"] {
            result.as_object_mut().unwrap().remove(key);
        }
    }
    result["events"] = json!(events);
    compat(p, &mut result);
    Ok(result)
}
fn cursor(value: &V) -> Result<(i64, i64)> {
    if value.is_null() {
        return Ok((i64::MAX, i64::MAX));
    }
    let (a, b) = value
        .as_str()
        .and_then(|v| v.split_once(':'))
        .context("一覧に表示されたカーソルを指定してください")?;
    let (a, b) = (a.parse()?, b.parse()?);
    ensure!(a >= 0 && b > 0, "一覧の位置が違います");
    Ok((a, b))
}
pub fn list(db: &Store, op: &str, p: &V, bot: &V) -> Result<V> {
    let owner = op.contains(".owner.");
    let named = owner && p["uids"].is_array();
    let cursor_value = if owner && (named || p.yes("needsYouOnly")) {
        &V::Null
    } else {
        &p[if owner { "closedCursor" } else { "cursor" }]
    };
    let (at, num) = cursor(cursor_value)?;
    let mut chat_ids = p["chatIds"].clone();
    if p.yes("here") {
        chat_ids = json!([p.field("caller", 120)?]);
    } else if chat_ids.is_null() && !p["chat"].is_null() {
        chat_ids = json!([p["chat"]]);
    }
    if let Some(ids) = chat_ids.as_array_mut() {
        for id in ids {
            if let Some(key) = id.as_str().and_then(|s| s.strip_prefix("chat:")) {
                *id = json!(key);
            }
        }
    }
    for (k, v, n) in [
        ("chatIds", &chat_ids, 5000),
        ("uids", &p["uids"], 100),
        ("statuses", &p["statuses"], 6),
    ] {
        ensure!(
            v.is_null()
                || v.as_array()
                    .is_some_and(|a| a.len() <= n && a.iter().all(|s| s.is_string())),
            "{k} を確認してください"
        );
    }
    if let Some(a) = p["statuses"].as_array() {
        ensure!(
            a.iter().all(|v| STATES.iter().any(|s| v == s)),
            "仕事の状態が違います"
        );
    }
    let link = p["link"]
        .as_str()
        .map(parse_link)
        .transpose()?
        .map(|(kind, target)| json!([kind, target]));
    let mut states = if p.yes("needsYouOnly") {
        json!(["needs_you"])
    } else if p["statuses"].as_array().is_some_and(|v| !v.is_empty()) {
        p["statuses"].clone()
    } else if !p["state"].is_null() {
        json!([p["state"]])
    } else if owner || p.yes("all") {
        json!(STATES)
    } else {
        json!(&STATES[..4])
    };
    if !supported(p, "bots.item-waiting.v1")
        && let Some(s) = states.as_array_mut()
        && s.contains(&json!("working"))
        && !s.contains(&json!("waiting"))
    {
        s.push(json!("waiting"));
    }
    let skip_open = owner && p.yes("closedOnly") && !cursor_value.is_null();
    let limit = if owner {
        p["closedLimit"].as_i64().unwrap_or(50).clamp(1, 50)
    } else {
        p["limit"].as_i64().unwrap_or(50).clamp(1, 100)
    };
    // Only the local owner is present. A specific shared account cannot
    // select the owner's rows. A home handoff keeps its originating chat.
    let mut scope = "(?1 IS NULL OR i.bot=?1) AND (?2 IS NULL OR i.personal=?2)
        AND (?3 IS NULL OR i.chat IN (SELECT value FROM json_each(?3))
             OR (?4 AND i.made_by IN (SELECT value FROM json_each(?3))
                 AND EXISTS(SELECT 1 FROM chats home WHERE home.id=i.chat AND home.kind='home')))
        AND (?5 IS NULL OR EXISTS(SELECT 1 FROM links l WHERE l.item=i.id
            AND l.kind=json_extract(?5,'$[0]') AND l.target=json_extract(?5,'$[1]')))
        AND (?6 IS NULL OR i.run=?6) AND ?7"
        .to_owned();
    if !owner {
        scope.push_str(" AND i.personal=0");
    }
    scope.push_str(
        " AND i.id NOT IN (SELECT item FROM item_identity WHERE retired_bot IS NOT NULL)",
    );
    if let Some(assigned) = p["workerItem"].as_i64() {
        scope.push_str(&format!(" AND i.id={assigned}"));
    }
    let visible = !owner || p["person"].is_null();
    let mut counts = json!({});
    if !p.yes("needsYouOnly") {
        for r in db.rows(
            &format!("SELECT state,count(*) AS n FROM items i WHERE {scope} GROUP BY state"),
            params![bot, p["personal"], chat_ids, owner, link, p["run"], visible],
        )? {
            counts[r.s("state")] = r["n"].clone();
        }
    }
    let mut rows = vec![];
    let mut result = json!({"counts":counts,"botId":bot});
    if bot.is_string() {
        result["botName"] = db.bot(bot.as_str().unwrap())?["name"].clone();
    }
    for open in [true, false] {
        if open && (!owner || named || skip_open) {
            continue;
        }
        let unbounded = owner && (open || named);
        let mut batch = db.rows(
            &format!(
                "{VIEW} WHERE {scope}
            AND i.state IN (SELECT value FROM json_each(?8))
            AND (?9=0 OR (i.state NOT IN ('done','canceled'))=?10)
            AND (last_active,i.id)<(?11,?12)
            AND (?13 IS NULL OR CAST(i.id AS TEXT) IN (SELECT value FROM json_each(?13)) OR i.id IN (SELECT item FROM item_identity WHERE uid IN (SELECT value FROM json_each(?13))))
            ORDER BY last_active DESC,i.id DESC LIMIT ?14"
            ),
            params![
                bot,
                p["personal"],
                chat_ids,
                owner,
                link,
                p["run"],
                visible,
                states,
                owner && !named,
                open,
                if unbounded { i64::MAX } else { at },
                if unbounded { i64::MAX } else { num },
                p["uids"],
                if unbounded { -1 } else { limit + 1 }
            ],
        )?;
        if !unbounded && batch.len() > limit as usize {
            batch.pop();
            if let Some(last) = batch.last() {
                result[if owner { "closedCursor" } else { "nextCursor" }] =
                    json!(format!("{}:{}", last.n("last_active"), last.n("id")));
                result["next"] = result[if owner { "closedCursor" } else { "nextCursor" }].clone();
            }
        }
        rows.extend(batch.into_iter().map(expose));
    }
    if owner {
        let seen=db.one("SELECT coalesce(max(e.id),0) AS n FROM events e JOIN items i ON i.id=e.item WHERE (?1 IS NULL OR i.bot=?1) AND i.seen>=i.updated",params![bot])?.n("n");
        let seen = if bot.is_string() {
            db.rows("SELECT seen FROM item_cursors WHERE bot=?", params![bot])?
                .first()
                .map_or(seen, |r| r.n("seen"))
        } else {
            seen
        };
        result["seenEventId"] = json!(format!("e{seen}"));
        if result["closedCursor"].is_string() {
            result["nextClosedCursor"] = result["closedCursor"].clone();
        }
    }
    read::enrich(db, &mut rows, p.yes("summary"))?;
    result["items"] = json!(rows);
    compat(p, &mut result);
    Ok(result)
}
pub(super) fn parse_link(input: &str) -> Result<(&'static str, String)> {
    let input = text(input.trim(), 4096)?;
    for kind in ["dispatch", "automation"] {
        if let Some(id) = input.strip_prefix(&format!("{kind}:")) {
            text(id, 256)?;
            return Ok((kind, input.to_string()));
        }
    }
    if let Some(pr) = input.strip_prefix("pr:") {
        ensure!(
            regex::Regex::new(r"^[\w.-]+/[\w.-]+#[1-9]\d*$")?.is_match(pr),
            "PR の指定が違います"
        );
        return Ok(("pr", input.to_string()));
    }
    if let Some(c) = regex::Regex::new(
        r"(?i)^https?://(?:www\.)?github\.com/([\w.-]+/[\w.-]+)/pull/([1-9]\d*)(?:[/?#].*)?$",
    )?
    .captures(input)
    {
        return Ok(("pr", format!("pr:{}#{}", &c[1], &c[2])));
    }
    if input.to_ascii_lowercase().starts_with("https://")
        || input.to_ascii_lowercase().starts_with("http://")
    {
        ensure!(
            !input.contains(char::is_whitespace)
                && !input.split('/').nth(2).unwrap_or("").is_empty(),
            "URL が違います"
        );
        return Ok(("url", input.to_owned()));
    }
    let path = input.strip_prefix("file:").unwrap_or(input);
    ensure!(
        path != input
            || !regex::Regex::new(r"^(?:term_|structworker_|orca_session_id:)[a-zA-Z0-9_-]+$")?
                .is_match(input)
                && !["terminal:", "session:", "worker:", "chat:", "agent:"]
                    .iter()
                    .any(|s| input.starts_with(s)),
        "端末の参照には dispatch: を使ってください"
    );
    Ok(("file", text(path, 4096)?.to_owned()))
}
fn chain(db: &Store, target: &str) -> Result<Option<i64>> {
    let Some(did) = target
        .strip_prefix("dispatch:")
        .and_then(|n| n.parse::<i64>().ok())
    else {
        return Ok(None);
    };
    Ok(db.one("WITH RECURSIVE lineage(id) AS (SELECT ? UNION SELECT d.retry_of FROM dispatches d JOIN lineage a ON d.id=a.id WHERE d.retry_of IS NOT NULL) SELECT min(id) AS root FROM lineage", [did])?["root"].as_i64())
}
fn links(db: &Store, id: i64, refs: &V, check: bool) -> Result<Vec<String>> {
    let refs = refs.as_array().context("資料を指定してください")?;
    ensure!(!refs.is_empty(), "資料を指定してください");
    let mut existing = db
        .rows("SELECT kind,target FROM links WHERE item=?", [id])?
        .into_iter()
        .map(|r| (r.s("kind").to_owned(), r.s("target").to_owned()))
        .collect::<HashSet<_>>();
    let mut fresh = Vec::new();
    let mut chains = HashSet::new();
    for (kind, raw) in &existing {
        if kind == "dispatch"
            && let Some(root) = chain(db, raw)?
        {
            chains.insert(root);
        }
    }
    for v in refs {
        let (kind, target) = parse_link(v.as_str().context("資料の形式が違います")?)?;
        if kind == "dispatch"
            && let Some(root) = chain(db, &target)?
            && !chains.insert(root)
        {
            continue;
        }
        if !existing.insert((kind.to_owned(), target.clone())) {
            continue;
        }
        ensure!(existing.len() <= 1000, "資料は1000件までです");
        if check {
            continue;
        }
        let name = target
            .rsplit('/')
            .find(|a| !a.is_empty())
            .unwrap_or(&target);
        db.exec(
            "INSERT INTO links(item,name,target,kind,state) VALUES(?,?,?,?,?)",
            params![
                id,
                name,
                target,
                kind,
                if kind == "pr" { "open" } else { "" }
            ],
        )?;
        fresh.push(match kind {
            "dispatch" | "pr" | "automation" => target,
            _ => format!("{kind}:{target}"),
        });
    }
    Ok(fresh)
}

fn validate(p: &V) -> Result<()> {
    for (k, bound) in [
        ("title", 200),
        ("description", 20000),
        ("goal", 2000),
        ("note", 8000),
        ("reason", 8000),
        ("comment", 8000),
        ("body", 8000),
    ] {
        if let Some(v) = p.get(k) {
            let s = v.as_str().context("文字列で指定してください")?;
            ensure!(
                s.encode_utf16().count() <= bound
                    && !s.contains('\0')
                    && (k != "title" || !s.trim().is_empty()),
                "{k} を確認してください（上限 {bound} 文字）"
            );
        }
    }
    Ok(())
}
fn normalize_ask(a: &V) -> Result<(Vec<V>, String)> {
    let qs = a["questions"]
        .as_array()
        .context("質問を指定してください")?;
    ensure!((1..=5).contains(&qs.len()), "質問は1～5件です");
    let mut prompts = HashSet::new();
    let mut lines = Vec::new();
    if let Some(context) = a.get("context") {
        let s = context
            .as_str()
            .context("説明は文字列で指定してください")?
            .trim();
        ensure!(s.encode_utf16().count() <= 8000, "説明が長すぎます");
        if !s.trim().is_empty() {
            lines.push(s.trim().to_string());
        }
    }
    let mut out = Vec::new();
    for (ix, q) in qs.iter().enumerate() {
        let prompt = q["prompt"]
            .as_str()
            .context("質問は文字列で指定してください")?
            .trim();
        ensure!(
            q.get("multi").is_none_or(V::is_boolean),
            "複数選択は真偽値で指定してください"
        );
        ensure!(
            !prompt.is_empty() && prompts.insert(prompt) && prompt.encode_utf16().count() <= 500,
            "質問が長すぎるか重複しています"
        );
        if !lines.is_empty() {
            lines.push(String::new())
        }
        lines.push(if qs.len() > 1 {
            format!("{}. {prompt}", ix + 1)
        } else {
            prompt.to_owned()
        });
        let opts = q["options"]
            .as_array()
            .context("選択肢を指定してください")?;
        ensure!(opts.len() <= 8, "選択肢は8件までです");
        let mut labels = vec![];
        let mut details = vec![];
        let rec = q
            .get("recommended")
            .map(|v| {
                v.as_u64()
                    .filter(|i| *i < opts.len() as u64)
                    .context("推奨番号が違います")
            })
            .transpose()?;
        for (i, o) in opts.iter().enumerate() {
            let label = o["label"]
                .as_str()
                .context("選択肢は文字列で指定してください")?
                .trim();
            ensure!(
                !label.is_empty() && o.get("detail").is_none_or(V::is_string),
                "選択肢と詳細を確認してください"
            );
            let detail = o.s("detail").trim();
            ensure!(
                label.encode_utf16().count() <= 150
                    && detail.encode_utf16().count() <= 500
                    && !labels.contains(&label),
                "選択肢の文字数と重複を確認してください"
            );
            labels.push(label);
            details.push(detail);
            lines.push(format!(
                "   - {label}{}{}",
                if rec == Some(i as u64) {
                    " (recommended)"
                } else {
                    ""
                },
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                }
            ));
        }
        out.push(json!({"prompt":prompt,"options":labels,"details":details,"multi":q.yes("multi"),"recommended":rec.map(|i|i+1)}));
    }
    let rendered = lines.join("\n");
    ensure!(
        rendered.encode_utf16().count() <= 8000,
        "invalid_argument: 質問と選択肢は合わせて8000文字以内です"
    );
    Ok((out, rendered))
}
pub fn comment(db: &Store, p: &V, id: i64, by: &str, body: &str) -> Result<(i64, V)> {
    comment_limit(db,p,id,by,body,20)
}
pub(crate) fn mail_comment(db: &Store,p:&V,id:i64,by:&str,body:&str)->Result<(i64,V)>{
    comment_limit(db,p,id,by,body,30)
}
fn comment_limit(db:&Store,p:&V,id:i64,by:&str,body:&str,limit:usize)->Result<(i64,V)>{
    ensure!(
        (p["files"].is_null() || p["files"].is_array())
            && (p["images"].is_null() || p["images"].is_array())
            && (p["files"].is_null() || p["images"].is_null()),
        "invalid_argument: 添付を確認してください"
    );
    let attached = if p["files"].is_array() {
        &p["files"]
    } else {
        &p["images"]
    };
    let mut body = body.to_owned();
    let mut total = 0;
    let transferred=p.yes("_pairedItemFiles") && p.yes("itemUploads");
    if transferred {
        files::item_upload::verify(db,id,attached)?;
    } else if p.yes("_pairedItemFiles") || p["clientKind"].is_string() && p["clientKind"] != "desktop" {
        files::check_paired_group_images(db, &json!({"attachments":attached}))?;
    }
    ensure!(
        p["uploads"].is_null() || p["uploads"] == json!([]),
        "アップロード済みの画像を指定してください"
    );
    if let Some(files) = attached.as_array() {
        ensure!(files.len() <= limit, "添付は{limit}件までです");
        for f in files {
            let path = Path::new(f.as_str().context("ファイルの形式が違います")?);
            ensure!(
                path.is_absolute() && path.is_file(),
                "添付ファイルがありません"
            );
            if !matches!(
                path.extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif"
            ) {
                ensure!(!p["images"].is_array(), "画像ファイルを指定してください");
                let kept = if transferred {path.to_owned()} else {files::item_document(db, path, &mut total)?};
                // A reference placed at the caret must refer to the retained
                // file, even when the desktop source is removed after sending.
                let from=files::item_reference(path);
                if body.contains(&from) {
                    body=body.replace(&from,&files::item_reference(&kept));
                } else {
                    body.push_str(&format!("\n{}", kept.display()));
                }
            }
        }
    }
    ensure!(
        body.encode_utf16().count() <= 8000,
        "invalid_argument: 投稿は8000文字以内です"
    );
    let images = files::preserve_limit(db, &json!({"attachments":attached}),limit)?["attachments"].take();
    ensure!(
        !body.trim().is_empty() || images.as_array().is_some_and(|a| !a.is_empty()),
        "コメントを入力してください"
    );
    let mut payload = json!({"text":body});
    for k in ["ask", "requestId", "skills"] {
        if !p[k].is_null() && p[k] != json!([]) {
            payload[k] = p[k].clone()
        }
    }
    if p.yes("plain") {
        payload["plain"] = json!(true)
    }
    if images.as_array().is_some_and(|a| !a.is_empty()) {
        payload["images"] = images.clone()
    }
    let eid = work::event(db, id, by, "comment", &body)?;
    db.exec(
        "UPDATE events SET detail=?,request_key=? WHERE id=?",
        params![payload, p["requestId"], eid],
    )?;
    Ok((eid, payload))
}
// Status sent directly by a bot belongs to its work. It is a comment,
// not a new request in the other bot's mailbox.
pub(crate) fn status_note(db: &Store, source: &V, dest: &V, item: &V, body: &str) -> Result<V> {
    let sender = db.bot(source.s("bot"))?;
    let recipient = db.bot(dest.s("bot"))?;
    if source["kind"]!="worker" && let Some(ask)=db.rows("SELECT m.id FROM messages m
        JOIN chats sender ON sender.id=m.source
        LEFT JOIN items i ON i.id=m.item LEFT JOIN mail_requests r ON r.message=m.id
        WHERE m.chat=?1 AND sender.bot=?2 AND (?2<>?3 OR sender.id=?4)
        AND m.purpose IN ('question','handoff') AND m.role='peer' AND m.created>=?5
        AND (m.item IS NULL AND r.item_uid IS NULL OR i.state NOT IN ('done','canceled') AND (?6 IS NULL OR m.item=?6))
        AND NOT (m.outcome='answered' AND (sender.kind='worker' OR m.purpose='question' AND m.item IS NULL AND ?6 IS NOT NULL))
        ORDER BY m.id DESC LIMIT 1",params![source["id"],dest["bot"],source["bot"],dest["id"],now()-86_400_000,item])?.pop(){
        bail!("bot_ask_waiting: 相手が回答を待っています。orchestration reply --id {} --body 本文 で返信してください",ask.n("id"));
    }
    let mut active=item.clone();
    if active.is_null() && source["kind"]=="worker" {
        active=db.rows("SELECT i.id FROM dispatches d JOIN items i ON i.id=coalesce(d.origin_item,d.item)
            WHERE d.worker=? AND d.item=? AND d.ended IS NULL AND i.bot=? AND i.state NOT IN ('done','canceled')
            ORDER BY d.id DESC LIMIT 1",params![source["id"],source["item"],source["bot"]])?.pop().unwrap_or_default()["id"].clone();
    }
    if active.is_null() {
        let rows=db.rows("SELECT DISTINCT i.id FROM items i JOIN messages m ON m.item=i.id WHERE m.chat=?1 AND m.delivery='running'
                 AND i.bot=?2 AND i.personal=0 AND i.state NOT IN ('done','canceled') LIMIT 2",
                 params![source["id"],source["bot"]])?;
        ensure!(rows.len()<=1,"進捗を記録する仕事を指定してください");
        active=rows.first().map(|r|r["id"].clone()).unwrap_or_default();
    }
    let rows = db.rows(
        "SELECT id,bot FROM items WHERE personal=0 AND state NOT IN ('done','canceled')
         AND ((?3 IS NULL AND chat=?1 AND bot=?2) OR (id=?3 AND (bot=?2 OR ?4 IS NOT NULL AND bot=?5))) LIMIT 2",
        params![source["id"],source["bot"],active,item,dest["bot"]])?;
    ensure!(
        !rows.is_empty(),
        "この会話に進捗を記録する未完了の仕事がありません"
    );
    ensure!(
        rows.len() == 1,
        "この会話には複数の仕事があります。進捗を記録する仕事の番号を指定してください"
    );
    let id = rows[0].n("id");
    let owner = if rows[0]["bot"]==dest["bot"] {&recipient} else {&sender};
    let note = format!(
        "Status from {} for {}: {}",
        sender.s("name"),
        recipient.s("name"),
        body
    );
    comment(db, &V::Null, id, "bot-status", &note)?;
    bump(db, id)?;
    Ok(
        json!({"recorded":{"item":id,"bot":owner["name"]},"messages":[],"recipients":0,
        "next":format!("仕事 {id} に記録しました。相手には送信していません。作業を依頼するときは引き継ぎを使ってください。")}),
    )
}

fn bump(db: &Store, id: i64) -> Result<()> {
    db.exec(
        "UPDATE items SET updated=max(updated+1,?),revision=revision+1,checked=0 WHERE id=?",
        params![now(), id],
    )?;
    Ok(())
}
pub(super) fn from_turn(db: &Store, op: &V, chat: &V, fx: &mut Effects) -> Result<V> {
    ensure!(
        chat["kind"] != "worker"
            && db.has(
                "SELECT 1 FROM items WHERE id=? AND chat=? AND personal=0",
                params![op["item"], chat["id"]]
            )?,
        "この会話の仕事ではありません"
    );
    ensure!(
        op["files"].is_null() && op["images"].is_null() && op["requestId"].is_null(),
        "添付は所有者が選択してください"
    );
    let mut data = op.clone();
    if (data["state"] == "waiting" || data["status"] == "waiting") && data.get("reason").is_some() {
        ensure!(
            data.get("note").is_none(),
            "待機の説明を一つだけ指定してください"
        );
        let reason = data.as_object_mut().unwrap().remove("reason").unwrap();
        data["note"] = reason;
    }
    data["callerSessionId"] = chat["id"].clone();
    data["operation"] = json!("bots.items.set");
    let data = arguments::owner(db, "bots.items.set", data)?;
    write(db, &data, fx)
}
fn set(db: &Store, row: &V, p: &V, by: &str, fx: &mut Effects) -> Result<()> {
    let id = row.n("id");
    let state = p.s("state");
    let old = row.s("state");
    let closing = matches!(state, "done" | "canceled");
    let mut edits = json!({});
    for key in ["title", "description", "goal"] {
        if let Some(v) = p.get(key)
            && *v != row[key]
        {
            let value = |v: &V| {
                if key != "title" && v == "" {
                    V::Null
                } else {
                    v.clone()
                }
            };
            edits[if key == "goal" { "doneMeans" } else { key }] =
                json!({"from":value(&row[key]),"to":value(v)});
        }
    }
    let edited = !edits.as_object().unwrap().is_empty();
    let ask = !p["ask"].is_null();
    let commenting = !p.s("comment").trim().is_empty() || ask;
    ensure!(
        p["state"].is_null() || STATES.contains(&state),
        "状態が違います"
    );
    ensure!(
        !ask || state == "needs_you",
        "invalid_argument: 質問を付けるには確認待ちを指定してください"
    );
    ensure!(
        p.get("comment").is_none() || !state.is_empty(),
        "invalid_argument: コメントだけならコメントの操作を指定してください"
    );
    ensure!(
        commenting || p["files"].as_array().is_none_or(Vec::is_empty),
        "invalid_argument: 添付にはコメントが必要です"
    );
    ensure!(
        !p.yes("force") || closing,
        "強制指定は完了または中止に限ります"
    );
    let note = p.s("note");
    let reason = p.s("reason");
    let explicit =
        by != "owner" || p["callerSessionId"].is_string() || p["expectedVersion"].is_number();
    if explicit && p.get("reason").is_some() {
        ensure!(
            state == "canceled" || (state == "done" && p.yes("force")),
            "この変更の説明には note を指定してください"
        );
    }
    if state == "canceled" {
        ensure!(!reason.trim().is_empty(), "中止の理由を指定してください");
    }
    if state == "done" && p.yes("force") {
        ensure!(
            !reason.trim().is_empty() || !note.trim().is_empty(),
            "強制完了の理由を指定してください"
        );
    }
    let reason = if note.trim().is_empty() || state == "canceled" {
        reason
    } else {
        note
    };
    if state == "waiting" {
        ensure!(
            old != "needs_you"
                && !reason.trim().is_empty()
                && !reason.trim().contains(['\r', '\n'])
                && reason.trim().encode_utf16().count() <= 200,
            "回答待ちの質問を確認し、待つ理由を1行200文字以内で指定してください"
        );
    }
    let moved = !state.is_empty()
        && (state != old
            || (state == "waiting" && reason.trim() != row.s("reason"))
            || (state == "needs_you" && commenting));
    let reopening = matches!(old, "done" | "canceled");
    ensure!(
        !reopening || matches!(state, "planned" | "working"),
        "item_closed: 閉じた仕事を予定または進行中に戻してください"
    );
    if old == "canceled" && moved && by != "owner" {
        ensure!(!db.has("SELECT 1 FROM (SELECT actor FROM events WHERE item=? AND kind='state' ORDER BY id DESC LIMIT 1) WHERE actor='owner'", [id])?,"所有者が中止した仕事は所有者に再開を依頼してください");
    }
    if !moved && !edited && !commenting {
        return Ok(());
    }
    // Check the acting bot before the normalized transition drops its
    // actor and cancels pending questions. The legacy ask requires an
    // owner's reply even if the bot first tries to move back to working.
    if by != "owner" && moved && !p.yes("force") {
        if !matches!(state, "needs_you" | "canceled") {
            ensure!(!db.has("SELECT 1 FROM questions WHERE item=? AND event_id IS NULL AND canceled=0 AND answer IS NULL",[id])?,
                "先に質問に回答してください");
        }
        if closing {
            ensure!(
                !db.has(
                    "SELECT 1 FROM schedules WHERE item=? AND enabled=1 AND days='once'",
                    [id]
                )?,
                "open_work: 実行待ちの予定があります"
            );
        }
    }
    let mut transition = || -> Result<()> {
        if state != "needs_you" {
            db.exec(
                "UPDATE questions SET canceled=1 WHERE item=? AND answer IS NULL",
                [id],
            )?;
            db.exec("UPDATE items SET question_event=NULL WHERE id=?", [id])?;
        }
        if closing || state == "needs_you" {
            work::end_snooze(db, id, by)?;
        }
        if closing && !p.yes("force") {
            let open=db.rows("SELECT l.target FROM item_link_activity l LEFT JOIN dispatches d ON d.id=l.latest_dispatch
                LEFT JOIN schedules s ON l.kind='automation' AND 'automation:'||s.id=l.target
                WHERE l.item=? AND ((l.kind='dispatch' AND d.id IS NOT NULL AND coalesce(d.state,'') NOT IN ('reported','done','failed','abandoned','stopped','canceled'))
                OR (l.kind='pr' AND lower(l.state) IN ('open','draft')) OR s.enabled=1)",[id])?;
            ensure!(
                open.is_empty() && pr::active(db, Some(id))?.is_empty(),
                "open_work: 未完了の作業があります {}",
                open.iter()
                    .map(|r| r.s("target"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        let args = json!({"item":id,"state":state,"reason":reason.trim(),"force":p.yes("force"),"structuredEvent":true});
        let after = recent(db, id)?;
        work::change(db, "item.set", &args, None, fx)?;
        let mut detail = json!({"from":old,"to":state});
        if !reason.trim().is_empty() && (closing || state == "waiting" || !edited) {
            detail["note"] = json!(if state == "waiting" {
                reason.trim()
            } else {
                reason
            });
        }
        if closing && p.yes("force") {
            detail["forced"] = json!(true);
            if state == "done"
                && !p.s("reason").trim().is_empty()
                && !note.trim().is_empty()
                && p.s("reason").trim() != note.trim()
            {
                detail["forceReason"] = p["reason"].clone();
            }
        }
        db.exec(
            "UPDATE events SET actor=?,detail=? WHERE item=? AND id>? AND kind='state'",
            params![by, detail, id, after],
        )?;
        Ok(())
    };
    if reopening && moved {
        transition()?;
    }
    if edited {
        db.exec("UPDATE items SET title=coalesce(?,title),description=coalesce(?,description),goal=coalesce(?,goal) WHERE id=?",params![p["title"],p["description"],p["goal"],id])?;
        let eid = work::event(
            db,
            id,
            by,
            "edit",
            p["title"].as_str().unwrap_or(row.s("title")),
        )?;
        let mut detail = json!({"fields":edits});
        if !note.is_empty() && !matches!(state, "done" | "waiting") {
            detail["note"] = json!(note);
        }
        db.exec(
            "UPDATE events SET detail=? WHERE id=?",
            params![detail, eid],
        )?;
    }
    if commenting {
        let (questions, body) = if ask {
            normalize_ask(&p["ask"]).context("invalid_argument")?
        } else {
            (vec![], p.s("comment").into())
        };
        let mut cleaned;
        let payload = if ask {
            cleaned = p.clone();
            for question in cleaned["ask"]["questions"]
                .as_array_mut()
                .context("質問を確認してください")?
            {
                // Persist the same trimmed strings used for the cards and the
                // expanded comment, including the zero-based recommendation.
                question["prompt"] = json!(question.s("prompt").trim());
                for option in question["options"]
                    .as_array_mut()
                    .context("選択肢を確認してください")?
                {
                    option["label"] = json!(option.s("label").trim());
                    if option["detail"].is_string() {
                        option["detail"] = json!(option.s("detail").trim());
                    }
                }
            }
            if cleaned["ask"]["context"].is_string() {
                cleaned["ask"]["context"] = json!(cleaned["ask"].s("context").trim());
            }
            &cleaned
        } else {
            p
        };
        let (eid, _) = comment(db, payload, id, by, &body)?;
        if state == "needs_you" {
            db.exec(
                "UPDATE items SET question_event=? WHERE id=?",
                params![eid, id],
            )?;
            if ask {
                ensure!(!row.yes("personal"), "質問の担当を指定してください");
                db.exec(
                    "UPDATE questions SET canceled=1 WHERE item=? AND answer IS NULL",
                    [id],
                )?;
                let origin=if by!="owner" && db.has("SELECT 1 FROM chats c JOIN messages m ON m.chat=c.id
                    WHERE c.id=? AND c.bot=? AND c.item=? AND c.kind='chat' AND c.closed=0 AND m.delivery='running'",
                    params![by,row["bot"],id])? {by} else {row.s("chat")};
                for q in questions {
                    db.exec("INSERT INTO questions(item,origin,prompt,options,recommended,details,multi,event_id) VALUES(?,?,?,?,?,?,?,?)",params![id,origin,q["prompt"],q["options"],q["recommended"],q["details"],q["multi"],eid])?;
                }
            }
        }
    }
    if !reopening && moved {
        transition()?;
    }
    // The version is advanced per event: the transition already advanced
    // it once while the edit and comment each contribute their own event.
    for _ in 0..(usize::from(edited) + usize::from(commenting)) {
        bump(db, id)?;
    }
    Ok(())
}

fn post(db: &Store, row: &V, p: &V, owner: bool, by: &str, fx: &mut Effects) -> Result<i64> {
    let id = row.n("id");
    if let Some(key) = p["requestId"].as_str() {
        text(key, 128)?;
        if let Some(e) = db
            .rows(
                "SELECT id FROM events WHERE item=? AND request_key=?",
                params![id, key],
            )?
            .first()
        {
            return Ok(e.n("id"));
        }
    }
    let qs = db.rows(
        "SELECT * FROM questions WHERE item=? AND answer IS NULL AND canceled=0 ORDER BY id",
        [id],
    )?;
    let waiting = qs.first().and_then(|q| q["event_id"].as_i64());
    let current = if row["state"] == "needs_you" {
        row["question_event"]
            .as_i64()
            .filter(|_| row["question_event_actor"] != "owner")
    } else {
        None
    };
    if !p["questionId"].is_null() {
        ensure!(
            !matches!(row.s("state"), "done" | "canceled"),
            "item_closed: 仕事は終了しています"
        );
        ensure!(
            owner
                && p["questionId"].is_i64()
                && (p["questionId"].as_i64() == waiting || p["questionId"].as_i64() == current),
            "item_changed: 質問が変わりました。新しい質問を確認してください"
        );
    }
    let mut resolved;
    let p=if owner && !p["skills"].is_null() {
        resolved=p.clone();
        resolved["skills"]=skills::picked(&skills::choices(db,id)?,p.s("body"),&p["skills"])?;
        &resolved
    } else {p};
    if p.yes("itemUploads"){
        ensure!(p["expectedItemChat"]==row["chat"] && p["botId"]==row["bot"] &&
            !matches!(row.s("state"),"done"|"canceled"),"item_changed: 仕事の担当か会話が変わりました");
    }
    let (eid, mut data) = comment(db, p, id, by, p.s("body"))?;
    let answer = owner && !p.yes("plain") && (!qs.is_empty() || current.is_some());
    let origin = qs
        .iter()
        .find(|q| p["questionId"].is_null() || q["event_id"] == p["questionId"]);
    let cid = if answer
        && let Some(q) = origin
        && let Ok(chat) = db.chat(q.s("origin"))
        && chat["bot"] == row["bot"]
        && db.ready(&chat).is_ok()
    {
        q.s("origin")
    } else {
        row.s("chat")
    };
    if answer {
        if let Some(question) = p["questionId"].as_i64().or(waiting).or(current) {
            data["answers"] = event_key(question);
            answers::record(db, id, eid, question, p, &mut data)?;
            db.exec("UPDATE events SET detail=? WHERE id=?", params![data, eid])?;
        } else {
            // Old item.ask cards carry individual question IDs, without a comment event.
            for q in &qs {
                db.exec(
                    "UPDATE questions SET answer=?,answered=?,answer_event=? WHERE id=?",
                    params![data["text"], now(), eid, q["id"]],
                )?;
            }
        }
    }
    if owner {
        work::end_snooze(db, id, by)?;
    }
    let mut notice_events = vec![eid];
    let still_open=db.rows("SELECT event_id FROM questions WHERE item=? AND answer IS NULL AND canceled=0 ORDER BY id DESC LIMIT 1",[id])?.pop().unwrap_or_default();
    if owner && row["state"] == "needs_you" && !(p.yes("plain") && !qs.is_empty()) {
        db.exec(
            "UPDATE items SET state='working',reason='',question_event=? WHERE id=?",
            params![still_open["event_id"], id],
        )?;
        let moved = work::event(db, id, by, "state", "working")?;
        notice_events.push(moved);
        let mut detail = json!({"from":"needs_you","to":"working"});
        if answer {
            detail["cause"] = json!("answer");
        }
        db.exec(
            "UPDATE events SET detail=? WHERE id=?",
            params![detail, moved],
        )?;
        bump(db, id)?;
    } else if answer && still_open.is_null() {
        db.exec("UPDATE items SET question_event=NULL WHERE id=?", [id])?;
    }
    bump(db, id)?;
    if !row.yes("personal")
        && (owner && p["text"].is_string() || p.yes("send") || by != "owner" && by != cid)
    {
        let mut body = format!(
            "仕事 #{id} への{}\n{}",
            if answer { "回答" } else { "コメント" },
            data.s("text")
        );
        if let Some(asked) = data["answeredText"].as_str() {
            let quote = |s: &str| {
                s.lines()
                    .map(|line| format!("> {line}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            body = format!(
                "仕事 #{id} への回答\n質問\n{}\n回答\n{}",
                quote(asked),
                quote(data.s("text"))
            );
        }
        if let Some(skills) = p["skills"].as_array() {
            body.push_str(&format!("\n指定スキル {}", json!(skills)));
        }
        let send = db.ready(&db.chat(cid)?).is_ok();
        let change = if answer {
            format!("answered your question {}", data.s("answers"))
        } else {
            "commented".to_owned()
        };
        let mid = db.add(
            cid,
            if owner { "owner" } else { "item" },
            &body,
            send,
            &json!({"item":id,"attachments":data["images"],"purpose":"item","question":qs.first().map(|q|&q["id"]),
                "actorName":if owner {"Your owner"} else if db.has("SELECT 1 FROM chats a JOIN chats b ON a.bot=b.bot WHERE a.id=? AND b.id=?",params![cid,by])? {"Your other chat"} else {"Another agent"},
                "change":change}),
        )?;
        notice::record(db, mid, &notice_events)?;
        if send {
            fx.wake.push(cid.into());
        } else {
            db.exec("UPDATE messages SET delivery='held' WHERE id=?", [mid])?;
        }
    }
    Ok(eid)
}
pub fn write(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let after = db
        .one("SELECT coalesce(max(id),0) AS id FROM events", [])?
        .n("id");
    let out = mutate(db, p, fx)?;
    record_action(db, after)?;
    Ok(out)
}
pub(super) fn record_action(db: &Store, after: i64) -> Result<()> {
    // The caller owns the immediate transaction. Only these events
    // can have been added since the watermark.
    db.exec(
        "INSERT INTO item_actions(event,first_event)
        SELECT id,min(id) OVER () FROM events WHERE id>?",
        [after],
    )?;
    Ok(())
}
fn item_source(chat: &V) -> V {
    let kind = match chat.s("kind") {
        "home" => "home",
        "seat" | "group" | "thread" => "thread",
        "automation" | "auto" => "automation",
        _ => "chat",
    };
    json!({"kind":kind,"title":chat["title"]})
}

fn mutate(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let op = p.s("operation");
    let who = p.s("caller");
    let by = if who.is_empty() { "owner" } else { who };
    let mut args = p.clone();
    let mut id = p.n("item");
    validate(p).context("invalid_argument")?;
    if !who.is_empty() {
        let actor = db.chat(who)?;
        db.ready(&actor)?;
        ensure!(
            !op.contains(".owner.")
                && actor["kind"] != "worker"
                && !actor.yes("closed")
                && actor["bot"].is_string(),
            "not_owner: ボット本人の会話から操作してください"
        );
        ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running' AND purpose IN ('look','tidy')",[who])?,"items_read_only: 見回りと整理中は読み取り専用です");
        ensure!(!p.yes("personal"), "本人の仕事は所有者が作成してください");
    }
    match op {
        "bots.items.owner.mark" | "bots.items.owner.snooze" | "bots.items.owner.opened" => {
            return work::marks(db, p, fx);
        }
        "bots.items.owner.status" if p["items"].is_array() => return work::statuses(db, p, fx),
        "bots.items.add" => {
            if !who.is_empty() {
                ensure!(
                    [
                        "run",
                        "parent",
                        "deps",
                        "workerTask",
                        "_creator",
                        "displayName",
                        "spec",
                        "planOnly"
                    ]
                    .iter()
                    .all(|k| p[*k].is_null()),
                    "計画の作成と編集は専用の操作から行ってください"
                );
            }
            if let Some(key) = p["forBot"].as_str() {
                let name = key.strip_prefix("bot:").unwrap_or(key);
                let target = db.one(
                    "SELECT id FROM bots WHERE (name=?1 OR id=?1) AND archived=0 AND paused=0",
                    [name],
                )?;
                if p["chat"].is_null() {
                    args["chat"] = db.one(
                        "SELECT id FROM chats WHERE bot=? AND kind='home'",
                        params![target["id"]],
                    )?["id"]
                        .clone();
                }
                ensure!(
                    db.chat(args.s("chat"))?["bot"] == target["id"],
                    "指定した担当の会話が違います"
                );
            } else if p["chat"].is_null() && !who.is_empty() {
                args["chat"] = json!(who);
            } else if !who.is_empty() {
                ensure!(
                    db.chat(p.s("chat"))?["bot"] == p["bot"],
                    "他の担当には forBot を指定してください"
                );
            }
            if !who.is_empty() {
                let caller = db.chat(who)?;
                let to = db.chat(args.s("chat"))?;
                ensure!(
                    to["room"].is_null() || caller["room"] == to["room"],
                    "指定した会話は別のグループです"
                );
                if caller["room"].is_string() && caller["bot"] != to["bot"] {
                    ensure!(
                        rooms::destinations(db, &caller)?
                            .iter()
                            .any(|c| c["bot"] == to["bot"]),
                        "グループの参加者を選んでください"
                    );
                }
            }
            let mut started_in = None;
            if !who.is_empty() {
                // An earlier GitHub delivery in the same chat is not the source
                // of a later turn. Require a single live, matching delivery.
                let origin = db.rows("SELECT g.url FROM github_inbox g JOIN github_routes r ON r.id=g.route
                   JOIN messages m ON m.id=g.message JOIN chats c ON c.id=m.chat
                   WHERE m.chat=? AND g.chat=m.chat AND c.bot=r.bot AND m.purpose='github'
                   AND m.delivery='running' AND g.state='running'
                   AND NOT EXISTS(SELECT 1 FROM messages m2 WHERE m2.chat=m.chat AND m2.delivery='running' AND m2.id!=m.id)",[who])?.pop();
                if let Some(g) = origin {
                    let mut refs = p["links"].as_array().cloned().unwrap_or_default();
                    let url = g.s("url");
                    if (url.starts_with("https://") || url.starts_with("http://"))
                        && let Ok((kind, target)) = parse_link(url)
                    {
                        started_in = Some(url.to_owned());
                        let page =
                            |s: &str| s.split(['?', '#']).next().unwrap_or_default().to_owned();
                        if refs.len() < 1000
                            && !refs.iter().any(|r| {
                                r.as_str()
                                    .and_then(|s| parse_link(s).ok())
                                    .is_some_and(|(k, t)| {
                                        k == kind
                                            && (if k == "url" {
                                                page(&t) == page(&target)
                                            } else {
                                                t == target
                                            })
                                    })
                            })
                        {
                            refs.push(json!(url));
                            args["links"] = json!(refs);
                        }
                    }
                }
            }
            ensure!(
                args["state"].is_null() || matches!(args.s("state"), "planned" | "working"),
                "invalid_argument: 作成時の状態は予定か進行中です"
            );
            let working = args["state"] == "working";
            if working {
                args["state"] = json!("planned");
            }
            id = work::change(db, "item.add", &args, None, fx)?.n("item");
            // The maker is a separate party only for a handoff to another bot.
            db.exec("UPDATE items SET made_by=CASE WHEN chat<>?1 THEN ?1 END,state=CASE WHEN ?2 THEN 'working' ELSE state END WHERE id=?3",params![p["caller"],working,id])?;
            let mut made =
                json!({"title":p["title"],"status":if working{"working"}else{"planned"}});
            if let Some(url) = started_in {
                made["startedIn"] = json!(url);
            }
            if let Ok(c) = db.chat(args.s("chat")) {
                made["source"] = item_source(&c);
            }
            for (k, v) in [("description", "description"), ("goal", "doneMeans")] {
                if !p[k].is_null() {
                    made[v] = p[k].clone();
                }
            }
            if args["links"].as_array().is_some_and(|a| !a.is_empty()) {
                made["links"] = json!(links(db, id, &args["links"], false)?);
            }
            db.exec(
                "UPDATE events SET actor=?,detail=? WHERE item=? AND kind='add'",
                params![by, made, id],
            )?;
            let uid = identifier(db, id)?;
            if !who.is_empty() && args["chat"] != who {
                let c = db.chat(args.s("chat"))?;
                db.ready(&c)?;
                db.add(
                    c.s("id"),
                    "handoff",
                    &format!(
                        "仕事 #{id}\n{}\n{}\n{}",
                        p.s("title"),
                        p.s("description"),
                        p.s("goal")
                    ),
                    true,
                    &json!({"item":id,"source":who,"purpose":"item-handoff","nonce":format!("msg_item_{}",uid.as_str().context("仕事の識別子がありません")?)}),
                )?;
                fx.wake.push(c.s("id").into());
            }
            return Ok(
                json!({"item":id,"uid":uid,"eventId":event_key(recent(db,id)?),"created":true}),
            );
        }
        _ => {}
    }
    ensure!(
        !db.has(
            "SELECT 1 FROM item_identity WHERE item=? AND retired_bot IS NOT NULL",
            [id]
        )?,
        "item_closed: 担当が削除されています"
    );
    let row = db.one("SELECT i.*,e.actor AS question_event_actor FROM items i LEFT JOIN events e ON i.question_event=e.id WHERE i.id=?", [id])?;
    if !who.is_empty() {
        // The original bot and chat survive a handoff to the owner for
        // history and later reassignment. Neither grants write access.
        ensure!(
            !row.yes("personal"),
            "not_owner: 本人が担当している仕事です"
        );
        let caller = db.chat(who)?;
        let own = caller["bot"] == row["bot"];
        if !own && op == "bots.items.comment" {
            ensure!(
                db.has(
                    "SELECT 1 FROM chats WHERE id=? AND bot=?",
                    params![row["made_by"], caller["bot"]]
                )?,
                "not_owner: 作成したボットから投稿してください"
            );
            ensure!(
                db.ready(&db.chat(row.s("chat"))?).is_ok(),
                "item_closed: 担当の会話が受け取れません"
            );
        } else if !own && op == "bots.items.link" {
            for raw in p["refs"].as_array().context("リンクを確認してください")? {
                let (kind, target) = parse_link(raw.as_str().context("リンクの形式が違います")?)?;
                if kind == "dispatch" {
                    ensure!(db.has("SELECT 1 FROM dispatches d JOIN chats c ON c.id=d.parent WHERE 'dispatch:'||d.id=? AND c.bot=?",params![target,caller["bot"]])?,"not_owner: 自分が起動した Worker を選んでください");
                }
            }
        } else {
            ensure!(own, "not_owner: 仕事の担当が違います");
        }
    }
    ensure!(
        p["botId"].is_null() || row["bot"] == p["botId"],
        "仕事の担当が違います"
    );
    ensure!(
        p["revision"].is_null() || row["revision"] == p["revision"],
        "item_changed: 仕事が更新されました。最新の内容を確認してください"
    );
    let last = recent(db, id)?;
    let mut posted = None;
    match op {
        "bots.items.done" | "bots.items.cancel" | "bots.items.set" | "bots.items.owner.status" => {
            if op.ends_with(".done") {
                args["state"] = json!("done");
            }
            if op.ends_with(".cancel") {
                args["state"] = json!("canceled");
            }
            set(db, &row, &args, by, fx)?;
        }
        "bots.items.link" => {
            ensure!(
                !matches!(row.s("state"), "done" | "canceled"),
                "item_closed: 閉じた仕事に資料を追加できません"
            );
            if p["refs"].is_null() {
                return work::change(db, "item.link", p, None, fx);
            }
            let added = links(db, id, &p["refs"], p.yes("check"))?;
            if !added.is_empty() {
                let eid = work::event(db, id, by, "link", &added.join("\n"))?;
                db.exec(
                    "UPDATE events SET detail=? WHERE id=?",
                    params![json!({"links":added}), eid],
                )?;
                bump(db, id)?;
                if !who.is_empty() && db.chat(who)?["bot"]==row["bot"]
                    && (matches!(row.s("state"), "planned" | "waiting")
                        || row["state"] == "needs_you" && !db.has("SELECT 1 FROM questions WHERE item=? AND answer IS NULL AND canceled=0",[id])?)
                    && added.iter().any(|s| s.starts_with("dispatch:"))
                {
                    set(db, &row, &json!({"state":"working"}), by, fx)?;
                }
            }
        }
        "bots.items.comment" | "bots.items.owner.comment" => {
            if let Some(input) = args.as_object_mut() {
                input.remove("decisions");
            }
            posted = Some(post(db, &row, &args, op.contains(".owner."), by, fx)?);
        }
        "bots.items.reassign" | "bots.items.owner.reassign" => {
            assign::reassign(db, &row, p, by, fx)?;
        }
        _ => bail!("仕事の操作を選んでください"),
    }
    if matches!(
        op,
        "bots.items.set" | "bots.items.done" | "bots.items.cancel" | "bots.items.link"
    ) && by != "owner"
    {
        notice::changes(db, &row, by, last, fx)?;
    }
    let current = recent(db, id)?;
    let unchanged = last == current;
    let mut outcome = json!({"item":id,"uid":identifier(db,id)?,"eventId":event_key(posted.unwrap_or(if unchanged{0}else{current}))});
    if op == "bots.items.comment"
        && !who.is_empty()
        && row["state"] == "needs_you"
        && db.chat(who)?["bot"] == row["bot"]
    {
        outcome["advice"] = json!({"codes":["still_asks"],"tip":"まだ回答待ちです。"});
    }
    if unchanged || !op.ends_with(".reassign") {
        outcome["unchanged"] = json!(unchanged);
    }
    if !unchanged
        && op == "bots.items.set"
        && args["state"] == "needs_you"
        && (!p.s("comment").trim().is_empty() || !p["ask"].is_null())
    {
        if catalog::work_choices(db, &db.bot(row.s("bot"))?)?["questions"] == "chat" {
            outcome["advice"] = json!({"codes":[],"tip":"質問はチャットで受け取る設定です。そこで質問し、この仕事を進行中に戻すか完了してください。"});
        } else if !who.is_empty() {
            let advice = advice::advice(p);
            if !advice.is_null() {
                outcome["advice"] = advice;
            }
        }
    }
    Ok(outcome)
}

// A follow-up keeps the original link. Only an explicit origin can consume
// a wait, and even then the worker must still reach readiness for that wait.
pub(crate) fn worker_origin(db: &Store, p: &V, bot: &str) -> Result<Option<(i64, Option<String>)>> {
    let Some(raw) = p["origin"].as_str() else {
        return Ok(None);
    };
    let id = resolve(
        db,
        raw.strip_prefix("bot-item:")
            .context("元の仕事を確認してください")?,
    )?;
    ensure!(db.has("SELECT 1 FROM items WHERE id=? AND bot=? AND personal=0 AND state NOT IN ('done','canceled')",params![id,bot])?,"元の仕事の担当が違います");
    let linked = db.rows("WITH RECURSIVE lineage(id) AS (
        SELECT id FROM dispatches WHERE id=?1 AND item=?2
        UNION SELECT d.retry_of FROM dispatches d JOIN lineage l ON d.id=l.id WHERE d.retry_of IS NOT NULL
    ) SELECT target FROM links JOIN lineage ON target='dispatch:'||lineage.id
        WHERE item=?3 AND kind='dispatch' LIMIT 1",params![p["retryOf"],p["item"],id])?.pop();
    if linked.is_none() {
        ensure!(
            !db.has("SELECT 1 FROM links WHERE item=? LIMIT 1 OFFSET 999", [id])?,
            "資料は1000件までです"
        );
    }
    Ok(Some((id, linked.map(|v| v.s("target").to_owned()))))
}

pub(crate) fn link_worker(
    db: &Store,
    origin: (i64, Option<String>),
    did: i64,
    actor: &str,
    title: &str,
    fx: &mut Effects,
) -> Result<()> {
    let (id, linked) = origin;
    if let Some(target) = linked {
        db.exec(
            "INSERT INTO worker_waits(dispatch,target,wait_event)
            SELECT ?1,?2,e.id FROM events e JOIN items i ON e.item=i.id
            WHERE i.id=?3 AND i.state='waiting' AND e.kind='state' AND e.body='waiting'
            ORDER BY e.id DESC LIMIT 1",
            params![did, target, id],
        )?;
        return Ok(());
    }
    let target = format!("dispatch:{did}");
    db.exec(
        "INSERT INTO links(item,name,target,kind) VALUES(?,?,?,'dispatch')",
        params![id, title, target],
    )?;
    let eid = work::event(db, id, actor, "link", title)?;
    db.exec(
        "UPDATE events SET detail=? WHERE id=?",
        params![json!({"links":[target]}), eid],
    )?;
    bump(db, id)?;
    let row = db.one("SELECT * FROM items WHERE id=?", [id])?;
    if matches!(row.s("state"), "planned" | "waiting")
        || row["state"] == "needs_you"
            && !db.has(
                "SELECT 1 FROM questions WHERE item=? AND answer IS NULL AND canceled=0",
                [id],
            )?
    {
        set(db, &row, &json!({"state":"working"}), actor, fx)?;
    }
    Ok(())
}

pub(crate) fn worker_ready(db: &Store, worker: &str) -> Result<()> {
    let Some(w) = db
        .rows(
            "SELECT w.*, d.parent, c.bot, d.origin_item FROM worker_waits w
        JOIN dispatches d ON d.id=w.dispatch JOIN chats c ON c.id=d.parent
        WHERE d.worker=? AND d.state='running' AND d.ready IS NOT NULL",
            [worker],
        )?
        .pop()
    else {
        return Ok(());
    };
    db.exec(
        "DELETE FROM worker_waits WHERE dispatch=?",
        params![w["dispatch"]],
    )?;
    let Some(item) = db
        .rows(
            "SELECT * FROM items WHERE id=?1 AND bot=?2 AND state='waiting' AND personal=0
        AND (SELECT max(id) FROM events WHERE item=?1 AND kind='state')=?3
        AND EXISTS(SELECT 1 FROM links WHERE item=?1 AND kind='dispatch' AND target=?4)",
            params![w["origin_item"], w["bot"], w["wait_event"], w["target"]],
        )?
        .pop()
    else {
        return Ok(());
    };
    set(
        db,
        &item,
        &json!({"state":"working"}),
        w.s("parent"),
        &mut Effects::default(),
    )
}

// The client sends the link ID, never a freely chosen path. Relative links
// cannot switch homes. An absolute path may still point to a previous owner.
pub(super) fn open_file(db: &Store, p: &V) -> Result<V> {
    let x = db.one(
        "SELECT l.target,i.bot,b.home FROM links l JOIN items i ON i.id=l.item
        JOIN item_identity u ON u.item=i.id JOIN bots b ON b.id=i.bot
        WHERE l.id=? AND l.kind='file' AND u.uid=? AND b.id=? AND b.archived=0",
        params![p["link"], p["uid"], p["bot"]],
    )?;
    let path = Path::new(x.s("target"));
    let mut allowed = vec![x.clone()];
    if path.is_absolute() {
        allowed.extend(db.rows(
            "SELECT home,id AS bot FROM bots WHERE archived=0 AND id<>? ORDER BY length(home) DESC",
            params![x["bot"]],
        )?);
    }
    for owner in allowed {
        let folder = Path::new(owner.s("home"));
        if !folder.is_absolute() || folder.is_symlink() {
            continue;
        }
        let relative = if path.is_absolute() {
            let Ok(rel) = path.strip_prefix(folder) else {
                continue;
            };
            rel
        } else {
            path
        };
        let mut parts = Vec::new();
        for piece in relative.components() {
            match piece {
                std::path::Component::Normal(raw) => {
                    parts.push(raw.to_str().context("パスを確認してください")?)
                }
                std::path::Component::CurDir => {}
                _ => bail!("ボットのホーム外は表示できません"),
            }
        }
        ensure!(!parts.is_empty(), "ファイルを選択してください");
        let mut view = files::browse(db, &json!({"bot":owner["bot"],"parts":parts}))?;
        ensure!(
            view["text"].is_string(),
            "テキストファイルを選択してください"
        );
        view["bot"] = owner["bot"].clone();
        return Ok(view);
    }
    bail!("ボットのホーム外は表示できません")
}

// Called within the same write transaction as report or resume. A current
// attempt can be linked to an item owned by a different Bot.
pub(super) fn usage_waits(db: &Store, dispatch: Option<i64>) -> Result<()> {
    let rows=db.rows("WITH targets(item,id) AS (
      SELECT item,id FROM dispatches WHERE item IS NOT NULL AND NOT EXISTS(SELECT 1 FROM dispatches d WHERE d.retry_of=dispatches.id)
      UNION SELECT item,latest_dispatch FROM item_link_activity WHERE latest_dispatch IS NOT NULL
    ), live AS (
      SELECT t.item,d.id,d.state,coalesce(r.due,c.retry_at) AS cut,r.due IS NOT NULL AS auto
      FROM targets t JOIN dispatches d ON d.id=t.id LEFT JOIN chats c ON c.id=d.worker AND c.closed=0
      LEFT JOIN continuations r ON r.chat=c.id AND r.message=c.retry_message
      WHERE coalesce(d.state,'') NOT IN ('failed','reported','done','stopped','canceled','abandoned')
      UNION ALL SELECT item,NULL,'running',NULL,0 FROM peer_questions WHERE finished IS NULL
    ) SELECT i.id,i.state,i.revision,i.reason,e.actor,e.body,
      count(l.item) AS active,sum(l.state='quota' AND l.cut+600000*l.auto>?2) AS paused,
      min(CASE WHEN l.state='quota' THEN l.cut END) AS reset,
      min(CASE WHEN l.state='quota' AND l.auto THEN l.cut END) AS resume
      FROM items i LEFT JOIN live l ON l.item=i.id
      LEFT JOIN events e ON e.id=(SELECT max(id) FROM events WHERE item=i.id AND kind='state')
      WHERE i.personal=0 AND i.state IN ('working','waiting') AND (?1 IS NULL OR i.id IN (SELECT item FROM targets WHERE id=?1))
      GROUP BY i.id HAVING paused>0 OR e.actor='usage-limit' OR (e.actor!='owner' AND i.reason='Worker の利用上限')",
        params![dispatch,now()])?;
    for row in rows {
        let paused = row.n("active") > 0 && row.n("active") == row.n("paused");
        let managed = row["actor"] == "usage-limit"
            || row["reason"] == "Worker の利用上限"
                && row["actor"] != "owner"
                && db.has(
                    "SELECT 1 FROM chats WHERE id=? AND kind='worker'",
                    params![row["actor"]],
                )?;
        if row["state"] == "waiting" && !managed || row["state"] == "working" && !paused {
            continue;
        }
        let reason = if !paused {
            String::new()
        } else if let Some(at) = row["reset"].as_i64()
            && let Ok(t) = schedule::local(at, "")
        {
            format!(
                "Worker の利用上限（{} {:04}/{:02}/{:02} {:02}:{:02}）",
                if row["resume"] == row["reset"] {
                    "再開予定"
                } else {
                    "解除予定"
                },
                t.tm_year + 1900,
                t.tm_mon + 1,
                t.tm_mday,
                t.tm_hour,
                t.tm_min
            )
        } else {
            "Worker の利用上限".to_string()
        };
        let target = if paused { "waiting" } else { "working" };
        if row["state"] == target && row["reason"] == reason {
            continue;
        }
        let item = row.n("id");
        if db.exec("UPDATE items SET state=?,reason=?,revision=revision+1,updated=max(updated+1,?),checked=0 WHERE id=? AND revision=?",
            params![target,reason,now(),item,row["revision"]])?==0 {continue;}
        // Carry only a matching reservation across our own bookkeeping.
        // A user edit already made after reservation must still cancel it.
        db.exec("UPDATE continuations SET item_revision=item_revision+1 WHERE item_revision=? AND chat IN
            (SELECT c.id FROM chats c JOIN messages m ON m.id=c.retry_message
             WHERE c.id=m.chat AND coalesce(m.item,c.item)=? AND continuations.message=m.id)",
            params![row["revision"],item])?;
        let eid = work::event(db, item, "usage-limit", "state", target)?;
        db.exec(
            "UPDATE events SET detail=? WHERE id=?",
            params![json!({"from":row["state"],"to":target,"note":reason}), eid],
        )?;
    }
    Ok(())
}
