//! Local item commands. A multipart edit, its events, and the mailbox entries
//! for the responsible chat are committed by the same Store transaction.
use super::*;
pub(super) mod answers;
pub(super) mod assign;
pub(super) mod journal;
pub(super) mod marks;
pub(super) mod notice;
mod read;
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
fn expose(mut row: V) -> V {
    row["uid"] = json!(row.n("id").to_string());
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
const VIEW: &str = "SELECT i.*,
    b.name AS owner_name,c.title AS chat_title,c.kind AS chat_kind,coalesce(m.bot,m.former_bot) AS maker_bot,coalesce(creator.name,m.former_name) AS maker_name,
    coalesce((SELECT min(e.created) FROM events e WHERE e.item=i.id),i.updated) AS createdAt,
    coalesce((SELECT e.created FROM events e WHERE e.item=i.id AND e.kind NOT IN ('snooze','unsnooze') ORDER BY e.id DESC LIMIT 1),i.updated) AS last_active,
    (SELECT max(e.id) FROM events e WHERE e.item=i.id) AS last_event,
    (SELECT coalesce(max(e.id),0) FROM events e WHERE e.item=i.id AND e.actor!='owner') AS others_event
    FROM items i LEFT JOIN bots b ON b.id=i.bot LEFT JOIN chats c ON c.id=i.chat LEFT JOIN chats m ON m.id=i.made_by LEFT JOIN bots creator ON creator.id=m.bot";
pub(crate) fn receipt(db: &Store, id: i64) -> Result<V> {
    let mut row = expose(db.one(&format!("{VIEW} WHERE i.id=?"), [id])?);
    read::enrich(db, std::slice::from_mut(&mut row), false)?;
    Ok(row)
}
pub fn show(db: &Store, op: &str, p: &V, bot: &V) -> Result<V> {
    let id = p.n("item");
    let mut row = expose(db.one(
        &format!("{VIEW} WHERE i.id=?1 AND (?2 IS NULL OR (i.bot=?2 AND i.personal=0))"),
        params![id, bot],
    )?);
    read::enrich(db, std::slice::from_mut(&mut row), p.yes("summary"))?;
    let newest = op.contains(".owner.") && p.yes("newest");
    let n = if op.contains(".owner.") {
        50
    } else {
        p["limit"].as_i64().unwrap_or(50).clamp(1, 100)
    };
    for k in ["before", "after"] {
        ensure!(
            p[k].is_null() || p[k].as_i64().is_some_and(|v| v >= 0),
            "履歴の番号を確認してください"
        );
    }
    let mut events = if newest {
        db.rows("SELECT events.*,(SELECT coalesce(c.bot,c.former_bot) FROM chats c WHERE c.id=events.actor) AS actor_bot FROM events WHERE item=?1 AND (?2 IS NULL OR id<?2) ORDER BY id DESC LIMIT ?3",params![id,p["before"],n+1])?
    } else {
        db.rows(
            "SELECT events.*,(SELECT coalesce(c.bot,c.former_bot) FROM chats c WHERE c.id=events.actor) AS actor_bot FROM events WHERE item=? AND id>? ORDER BY id LIMIT ?",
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
    result["events"] = json!(events);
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
        .map(|(_, v)| v);
    let states = if p.yes("needsYouOnly") {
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
    let skip_open = owner && p.yes("closedOnly") && !cursor_value.is_null();
    let limit = if owner {
        p["closedLimit"].as_i64().unwrap_or(50).clamp(1, 50)
    } else {
        p["limit"].as_i64().unwrap_or(50).clamp(1, 100)
    };
    // Only the local owner is present. A specific shared account cannot
    // select the owner's rows. A home handoff keeps its originating chat.
    let scope = "(?1 IS NULL OR (i.bot=?1 AND i.personal=0)) AND (?2 IS NULL OR i.personal=?2)
        AND (?3 IS NULL OR i.chat IN (SELECT value FROM json_each(?3))
             OR (?4 AND i.made_by IN (SELECT value FROM json_each(?3))
                 AND EXISTS(SELECT 1 FROM chats home WHERE home.id=i.chat AND home.kind='home')))
        AND (?5 IS NULL OR EXISTS(SELECT 1 FROM links l WHERE l.item=i.id AND l.target=?5))
        AND (?6 IS NULL OR i.run=?6) AND ?7";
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
            AND (?13 IS NULL OR CAST(i.id AS TEXT) IN (SELECT value FROM json_each(?13)))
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
    Ok(result)
}
fn parse_link(input: &str) -> Result<(&'static str, String)> {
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
    if let Some(c) =
        regex::Regex::new(r"^https?://github\.com/([\w.-]+/[\w.-]+)/pull/([1-9]\d*)(?:[/?#].*)?$")?
            .captures(input)
    {
        return Ok(("pr", format!("pr:{}#{}", &c[1], &c[2])));
    }
    if input.starts_with("https://") || input.starts_with("http://") {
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
            || !["terminal:", "session:", "worker:", "chat:", "agent:"]
                .iter()
                .any(|s| input.starts_with(s)),
        "端末の参照には dispatch: を使ってください"
    );
    Ok(("file", text(path, 4096)?.to_owned()))
}
fn links(db: &Store, id: i64, refs: &V, check: bool) -> Result<Vec<String>> {
    let refs = refs.as_array().context("資料を指定してください")?;
    ensure!(!refs.is_empty(), "資料を指定してください");
    let mut existing = db
        .rows("SELECT target FROM links WHERE item=?", [id])?
        .into_iter()
        .map(|r| r.s("target").to_owned())
        .collect::<HashSet<_>>();
    let mut fresh = Vec::new();
    for v in refs {
        let (kind, target) = parse_link(v.as_str().context("資料の形式が違います")?)?;
        if !existing.insert(target.clone()) {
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
    if let Some(s) = a["context"].as_str() {
        ensure!(s.encode_utf16().count() <= 8000, "説明が長すぎます");
        if !s.trim().is_empty() {
            lines.push(s.trim().to_string());
        }
    }
    let mut out = Vec::new();
    for (ix, q) in qs.iter().enumerate() {
        let prompt = q.field("prompt", 2000)?.trim();
        ensure!(
            q.get("multi").is_none_or(V::is_boolean),
            "複数選択は真偽値で指定してください"
        );
        ensure!(
            prompts.insert(prompt) && prompt.encode_utf16().count() <= 500,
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
            let label = o.field("label", 600)?.trim();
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
    Ok((out, lines.join("\n")))
}
pub fn comment(db: &Store, p: &V, id: i64, by: &str, body: &str) -> Result<(i64, V)> {
    let attached = if p["files"].is_array() {
        &p["files"]
    } else {
        &p["images"]
    };
    let mut body = body.to_owned();
    if let Some(files) = attached.as_array() {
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
                body.push_str(&format!("\n{}", path.display()));
            }
        }
    }
    let images = files::preserve(db, &json!({"attachments":attached}))?["attachments"].take();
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
    ensure!(
        !db.has(
            "SELECT 1 FROM messages m JOIN chats c ON c.id=m.source
         WHERE m.chat=? AND c.bot=? AND m.purpose='question' AND m.role='peer' AND m.outcome=''",
            params![source["id"], dest["bot"]]
        )?,
        "相手の質問には進捗報告ではなく返信を使ってください"
    );
    let active = if item.is_null() {
        db.rows("SELECT i.id FROM items i JOIN messages m ON m.item=i.id WHERE m.chat=?1 AND m.delivery='running'
                 AND i.chat=?1 AND i.personal=0 AND i.state NOT IN ('done','canceled') LIMIT 1",
                 params![source["id"]])?.pop().map(|row|row["id"].clone()).unwrap_or_default()
    } else {
        item.clone()
    };
    let rows = db.rows(
        "SELECT id FROM items WHERE chat=?1 AND bot=?2 AND personal=0 AND state NOT IN ('done','canceled')
         AND (?3 IS NULL OR id=?3) LIMIT 2",params![source["id"],source["bot"],active])?;
    ensure!(
        !rows.is_empty(),
        "この会話に進捗を記録する未完了の仕事がありません"
    );
    ensure!(
        rows.len() == 1,
        "この会話には複数の仕事があります。進捗を記録する仕事の番号を指定してください"
    );
    let id = rows[0].n("id");
    let note = format!(
        "Status from {} for {}: {}",
        sender.s("name"),
        recipient.s("name"),
        body
    );
    comment(db, &V::Null, id, "bot-status", &note)?;
    bump(db, id)?;
    Ok(
        json!({"recorded":{"item":id,"bot":sender["name"]},"messages":[],"recipients":0,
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
        "質問を付けるには確認待ちを指定してください"
    );
    ensure!(
        !commenting || !state.is_empty(),
        "コメントだけならコメントの操作を指定してください"
    );
    ensure!(
        commenting || p["files"].as_array().is_none_or(Vec::is_empty),
        "添付にはコメントが必要です"
    );
    ensure!(
        !p.yes("force") || closing,
        "強制指定は完了または中止に限ります"
    );
    let note = p.s("note");
    let reason = p.s("reason");
    let explicit = p["callerSessionId"].is_string() || p["expectedVersion"].is_number();
    if explicit && !reason.is_empty() {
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
        !reopening || moved && !closing || !edited && !commenting && !moved,
        "閉じた仕事を再開してください"
    );
    if old == "canceled" && moved && by != "owner" {
        ensure!(!db.has("SELECT 1 FROM (SELECT actor FROM events WHERE item=? AND kind='state' ORDER BY id DESC LIMIT 1) WHERE actor='owner'", [id])?,"所有者が中止した仕事は所有者に再開を依頼してください");
    }
    if !moved && !edited && !commenting {
        return Ok(());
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
            normalize_ask(&p["ask"])?
        } else {
            (vec![], p.s("comment").into())
        };
        let (eid, _) = comment(db, p, id, by, &body)?;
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
                for q in questions {
                    db.exec("INSERT INTO questions(item,origin,prompt,options,recommended,details,multi,event_id) VALUES(?,?,?,?,?,?,?,?)",params![id,row["chat"],q["prompt"],q["options"],q["recommended"],q["details"],q["multi"],eid])?;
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
            owner
                && p["questionId"].is_i64()
                && (p["questionId"].as_i64() == waiting || p["questionId"].as_i64() == current),
            "質問が変わりました。新しい質問を確認してください"
        );
    }
    let (eid, mut data) = comment(db, p, id, by, p.s("body"))?;
    let answer = owner && !p.yes("plain") && (!qs.is_empty() || current.is_some());
    let cid = if answer && !qs.is_empty() {
        qs[0].s("origin")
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
    let op = p.s("operation");
    let who = p.s("caller");
    let by = if who.is_empty() { "owner" } else { who };
    let mut args = p.clone();
    let mut id = p.n("item");
    validate(p)?;
    match op {
        "bots.items.owner.mark" | "bots.items.owner.snooze" | "bots.items.owner.opened" => {
            return work::marks(db, p, fx);
        }
        "bots.items.owner.status" if p["items"].is_array() => return work::statuses(db, p, fx),
        "bots.items.add" => {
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
            let working = args["state"] == "working";
            if working {
                args["state"] = json!("planned");
            }
            id = work::change(db, "item.add", &args, None, fx)?.n("item");
            // The maker is a separate party only for a handoff to another bot.
            db.exec("UPDATE items SET made_by=CASE WHEN bot<>(SELECT bot FROM chats WHERE id=?1) THEN ?1 END,state=CASE WHEN ?2 THEN 'working' ELSE state END WHERE id=?3",params![p["caller"],working,id])?;
            let mut made =
                json!({"title":p["title"],"status":if working{"working"}else{"planned"}});
            for (k, v) in [("description", "description"), ("goal", "doneMeans")] {
                if !p[k].is_null() {
                    made[v] = p[k].clone();
                }
            }
            if p["links"].as_array().is_some_and(|a| !a.is_empty()) {
                made["links"] = json!(links(db, id, &p["links"], false)?);
            }
            db.exec(
                "UPDATE events SET actor=?,detail=? WHERE item=? AND kind='add'",
                params![by, made, id],
            )?;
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
                    &json!({"item":id,"source":who}),
                )?;
                fx.wake.push(c.s("id").into());
            }
            return Ok(
                json!({"item":id,"uid":id.to_string(),"eventId":event_key(recent(db,id)?),"created":true}),
            );
        }
        _ => {}
    }
    let row = db.one("SELECT i.*,e.actor AS question_event_actor FROM items i LEFT JOIN events e ON i.question_event=e.id WHERE i.id=?", [id])?;
    if !who.is_empty() {
        ensure!(
            db.chat(who)?["bot"] == row["bot"]
                || op == "bots.items.comment" && row["made_by"] == who,
            "仕事の担当が違います"
        );
    }
    ensure!(
        p["botId"].is_null() || row["bot"] == p["botId"],
        "仕事の担当が違います"
    );
    ensure!(
        p["revision"].is_null() || row["revision"] == p["revision"],
        "仕事が更新されました。最新の内容を確認してください"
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
                if !who.is_empty()
                    && (matches!(row.s("state"), "planned" | "waiting")
                        || row["state"] == "needs_you" && row["question_event"].is_null())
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
    let current = recent(db, id)?;
    let unchanged = last == current;
    let mut outcome = json!({"item":id,"uid":id.to_string(),"eventId":event_key(posted.unwrap_or(if unchanged{0}else{current}))});
    if unchanged || !op.ends_with(".reassign") {
        outcome["unchanged"] = json!(unchanged);
    }
    if !unchanged
        && op == "bots.items.set"
        && args["state"] == "needs_you"
        && (!p.s("comment").trim().is_empty() || !p["ask"].is_null())
        && catalog::work_choices(db, &db.bot(row.s("bot"))?)?["questions"] == "chat"
    {
        outcome["advice"] = json!({"codes":[],"tip":"質問はチャットで受け取る設定です。そこで質問し、この仕事を進行中に戻すか完了してください。"});
    }
    Ok(outcome)
}

// A follow-up keeps the original link. Only an explicit origin can consume
// a wait, and even then the worker must still reach readiness for that wait.
pub(crate) fn worker_origin(db: &Store, p: &V, bot: &str) -> Result<Option<(i64, Option<String>)>> {
    let Some(raw) = p["origin"].as_str() else {
        return Ok(None);
    };
    let id = raw
        .strip_prefix("bot-item:")
        .context("元の仕事を確認してください")?
        .parse::<i64>()?;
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
        || row["state"] == "needs_you" && row["question_event"].is_null()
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
            "SELECT * FROM items WHERE id=?1 AND bot=?2 AND state='waiting'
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
