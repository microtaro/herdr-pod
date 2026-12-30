//! Orca separates 1 MiB room pages from 512 KiB batches of finished
//! follow-ups. Their continuation keys and text limits are different.
use super::*;

const PAGE_LIMIT: usize = 1024 * 1024;
const REPLY_LIMIT: usize = 512 * 1024 - r#","replies":[]"#.len();

pub(crate) fn head(text: &str, budget: usize) -> &str {
    let mut len = 0;
    for (i, c) in text.char_indices() {
        len += c.len_utf16();
        if len > budget {
            return &text[..i];
        }
    }
    text
}

fn answer(turn: &mut V, budget: &mut usize) {
    if let Some(s) = turn["answer"].as_str() {
        let kept = head(s, 16_000.min(*budget));
        *budget -= kept.encode_utf16().count();
        turn["answer"] = json!(kept);
    }
}

fn present(post: &mut V, budget: &mut usize) {
    post.as_object_mut().unwrap().remove("mailFollowUp");
    if post.get("serves").is_some() {
        for key in ["rootRequestId", "rootSequence", "parentOperationIds"] {
            post.as_object_mut().unwrap().remove(key);
        }
    }
    if let Some(asks) = post.get_mut("remoteAsks").and_then(V::as_array_mut) {
        for ask in asks {
            if let Some(text) = ask["reply"]["text"].as_str() {
                let saved = head(text, 16_000.min(*budget));
                *budget -= saved.encode_utf16().count();
                if saved.len() < text.len() {
                    ask["reply"] = json!({"kind":"answer","text":saved,"truncated":true});
                }
            }
        }
    }
    for turn in post["turns"].as_array_mut().unwrap() {
        answer(turn, budget);
        if let Some(reply) = turn["reply"].as_str() {
            let visible = silence::text(reply);
            let preview = head(visible, 4000);
            turn["reply"] = if visible.is_empty() {
                V::Null
            } else if preview.len() < visible.len() {
                json!(format!("{preview}…"))
            } else {
                json!(preview)
            };
        }
    }
}

pub(super) fn messages(db: &Store, rid: &str, before: i64, result: &mut V) -> Result<()> {
    ensure!(before > 0, "投稿の位置を確認してください");
    let ids = db.rows(
        "SELECT * FROM room_order WHERE room=? AND sequence<? ORDER BY sequence DESC LIMIT 41",
        params![rid, before],
    )?;
    let mut page = vec![];
    let (mut bytes, mut budget) = (0, 1_000_000);
    for m in ids.iter().take(40) {
        let mut msg = placement::page_row(db, m)?;
        present(&mut msg, &mut budget);
        bytes += serde_json::to_vec(&msg)?.len() + 1;
        if !page.is_empty() && bytes > PAGE_LIMIT {
            break;
        }
        page.push(msg);
    }
    if page.len() < ids.len() {
        result["hasEarlier"] = json!(true);
        result["next"] = page.last().unwrap()["sequence"].clone();
    }
    page.reverse();
    result["messages"] = json!(page);
    Ok(())
}

pub(crate) fn complete(db: &Store, c: &V, m: &V) -> Result<()> {
    if m["role"] != "report" && m["role"] != "failure" && m["item"].is_null() {
        return placement::end(db, c.s("room"), m);
    }
    // Called before any mentions reserve new room lines in this same transaction.
    db.exec("INSERT INTO room_replies(message,room,anchor,completed)
       SELECT l.id,?1,(SELECT max(sequence) FROM room_order WHERE room=?1),?3
       FROM room_lines l WHERE l.id=?2 AND (l.role IN ('report','failure') OR l.mail_kind='fromItems')
       ON CONFLICT(message) DO NOTHING", params![c["room"],m["id"],now()])?;
    placement::end(db, c.s("room"), m)
}

pub(super) fn replies(db: &Store, rid: &str, range: &V, result: &mut V) -> Result<()> {
    let (first, last, through) = (range.n("first"), range.n("last"), range.n("throughId"));
    let pos = &range["after"];
    ensure!(
        first > 0
            && last >= first
            && through >= 0
            && range["throughId"].is_i64()
            && (range["afterId"].is_null() || range["afterId"].is_i64() && range.n("afterId") >= 0)
            && (pos.is_null()
                || pos["anchor"].is_i64()
                    && pos["id"].is_i64()
                    && pos.n("id") >= 0
                    && pos.n("anchor") >= 0),
        "返信の範囲を確認してください"
    );
    let rows = if let Some(id) = range["afterId"].as_i64() {
        db.rows(
            "SELECT * FROM room_replies WHERE room=? AND id>? AND id<=? ORDER BY id LIMIT 40",
            params![rid, id.max(pos.n("id")), through],
        )?
    } else {
        db.rows("SELECT * FROM room_replies WHERE room=? AND anchor BETWEEN ? AND ? AND id<=? AND (anchor,id)>(?,?) ORDER BY anchor,id LIMIT 40",
            params![rid,first,last,through,pos.n("anchor"),pos.n("id")])?
    };
    let mut remaining = REPLY_LIMIT;
    let mut data = vec![];
    let mut next = pos.clone();
    for row in &rows {
        let mut turn = posted(db, row.n("message"))?["turns"][0].take();
        if let Some(fields) = turn.as_object_mut() {
            fields.remove("mailed");
            fields.remove("handedOff");
            if let Some(workers) = fields
                .get_mut("workerDispatchIds")
                .and_then(V::as_array_mut)
            {
                workers.truncate(256);
            }
            answer(&mut turn, &mut 16_000);
            if let Some(text) = turn["reply"].as_str() {
                turn["reply"] = json!(silence::text(text));
            }
            let mut v = json!({"order":{"after":row["anchor"],"reply":row["completed"],"tie":row["id"]},"turn":turn});
            let mut size = serde_json::to_vec(&v)?.len() + 1;
            if size > REPLY_LIMIT {
                v["turn"]
                    .as_object_mut()
                    .unwrap()
                    .remove("workerDispatchIds");
                v["turn"]["avatar"] = V::Null;
                size = serde_json::to_vec(&v)?.len() + 1;
            }
            if size <= REPLY_LIMIT && size > remaining {
                result["nextReply"] = next;
                result["replies"] = json!(data);
                return Ok(());
            }
            if size <= remaining {
                remaining -= size;
                data.push(v);
            }
        }
        next = json!({"anchor":row["anchor"],"id":row["id"]});
    }
    if rows.len() == 40 {
        result["nextReply"] = next;
    }
    result["replies"] = json!(data);
    Ok(())
}

/// Adapt the same bounded public page to the desktop's message rows. Delivery
/// controls keep their local ids. Private peer prompts never supply room text.
pub(crate) fn desktop(db: &Store, seat: &V, p: &V) -> Result<Vec<V>> {
    let rid = seat.s("room");
    let before=match p["before"].as_i64().filter(|n|*n!=0){
        Some(key) if key<0=>key.checked_neg().context("投稿の位置を確認してください")?,
        Some(id)=>db.one("SELECT coalesce(min(m.sequence),?3) AS n FROM messages m JOIN chats c ON c.id=m.chat WHERE c.room=?1 AND m.id>=?2",
            params![rid,id,i64::MAX])?.n("n"),
        None=>i64::MAX
    };
    let mut page = json!({});
    messages(db, rid, before, &mut page)?;
    let posts = page["messages"].as_array().unwrap();
    let Some(first) = posts.first() else {
        return Ok(vec![]);
    };
    let start = first.n("sequence");
    let end = posts.last().unwrap().n("sequence");
    let mut entries = std::collections::HashMap::new();
    let mut bodies = std::collections::HashMap::new();
    let mut turns = vec![];
    let mut order = std::collections::HashMap::new();
    let mut reply_order = std::collections::HashMap::new();
    let mut served = std::collections::HashMap::new();
    for post in posts {
        let is_reply = post["serves"].is_object() && post.s("id").starts_with("reply:");
        if !is_reply {
            entries.insert(post.n("message"), post);
            order.insert(post.n("message"), post.n("sequence"));
        }
        for turn in post["turns"].as_array().unwrap() {
            if turn.yes("openerKeepsTurn") {
                continue;
            }
            turns.push(turn.n("id"));
            reply_order.insert(turn.n("id"), post.n("sequence"));
            if post["serves"].is_object() {
                served.insert(turn.n("id"), post["serves"].clone());
            }
            if let Some(text) = turn["reply"].as_str() {
                bodies.insert(turn.n("id"), text.to_owned());
            }
        }
    }
    // An older report can finish after the next page has started. Attach its
    // reply once at the post current at completion, never on both pages.
    for bound in db.rows(
        "SELECT message,anchor FROM room_replies r WHERE room=?1 AND NOT EXISTS(SELECT 1 FROM room_ends e WHERE e.message=r.message) AND
        (anchor BETWEEN ?2 AND ?3 OR message IN (SELECT value FROM json_each(?4)))",
        params![rid, start, end, turns],
    )? {
        let id = bound.n("message");
        if !(start..=end).contains(&bound.n("anchor")) {
            bodies.remove(&id);
        } else if let std::collections::hash_map::Entry::Vacant(slot) = bodies.entry(id) {
            let mut post = posted(db, id)?;
            present(&mut post, &mut 1_000_000);
            if let Some(text) = post["turns"][0]["reply"].as_str() {
                turns.push(id);
                slot.insert(text.to_owned());
            }
        }
    }
    let ids: Vec<_> = entries.keys().copied().collect();
    let rows=db.rows("SELECT m.id,m.chat,m.role,m.delivery,m.error,m.manual_stop,m.created,m.reply_to,
           m.source,m.item,m.at_turn,m.outcome,m.root,m.purpose,m.attachments,op.operation AS turnId,
           length(cast(m.body AS blob)) AS bodyBytes
         FROM messages m LEFT JOIN messages op ON op.id=m.reply_to
         WHERE m.id IN (SELECT value FROM json_each(?1))
           OR (m.role='agent' AND m.reply_to IN (SELECT value FROM json_each(?2)) AND m.chat=op.chat)
         ORDER BY m.id", params![ids,turns])?;
    let mut out = vec![];
    for mut m in rows {
        if let Some(post) = entries.get(&m.n("id")) {
            m["body"] = post["text"].clone();
            if let Some(asks) = post.get("remoteAsks") {
                m["remoteAsks"] = asks.clone();
            }
            if post["author"]["kind"] == "bot" {
                if post.yes("fromItems") {
                    m["role"] = json!("notice");
                }
                m["attachments"] = json!("[]");
                if !post.yes("mentioned") {
                    m["source"] = V::Null;
                }
                // Match BotGroupPeerRequestLine without looking up a member who
                // may since have been renamed, removed or moved to a new seat.
                m["roomLine"] = json!({
                    "author":post["author"],"fromItems":post["fromItems"],
                    "requester":post["requester"],"answeredBy":post["answeredBy"],
                    "turns":[{"botName":post["turns"][0]["botName"]}]
                });
            }
        } else if let Some(body) = bodies.remove(&m.n("reply_to")) {
            if let Some(request) = served.get(&m.n("reply_to")) {
                m["serves"] = request.clone()
            }
            m["body"] = json!(body);
            m["expandable"] = json!(body.ends_with('…') || m.n("bodyBytes") > body.len() as i64);
        } else {
            continue;
        }
        out.push(m);
    }
    out.sort_by_key(|row| {
        let id = row.n("id");
        let seq = order
            .get(&id)
            .or_else(|| reply_order.get(&row.n("reply_to")))
            .copied()
            .unwrap_or(end);
        (seq, row["role"] == "agent", id)
    });
    // A cross-host answer may arrive after its question left this page.
    // Read the public room line only, never the peer's prompt or envelope.
    let mut budget = REPLY_LIMIT;
    for prior in db.rows(
        "SELECT DISTINCT q.post,substr(l.text,1,240) AS question
         FROM peer_questions q JOIN room_lines l ON l.id=q.post
         JOIN chats c ON c.id=l.chat WHERE q.answer_after IN (SELECT value FROM json_each(?1))
           AND c.room=?2 AND l.sequence<?3 ORDER BY q.post DESC LIMIT 40",
        params![ids, rid, start],
    )? {
        for a in peer::asks(db, prior.n("post"))? {
            let Some(anchor) = out.iter_mut().find(|m| m["id"] == a["answerAfter"]) else {
                continue;
            };
            let linked = json!({"id":prior["post"],"text":prior["question"],"ask":a});
            let len = serde_json::to_vec(&linked)?.len() + 1;
            if len > budget {
                continue;
            }
            budget -= len;
            if !anchor["priorAnswers"].is_array() {
                anchor["priorAnswers"] = json!([]);
            }
            anchor["priorAnswers"].as_array_mut().unwrap().push(linked);
        }
    }
    if let Some(row) = out.first_mut() {
        row["roomPage"] = json!(true);
        if page.yes("hasEarlier") {
            // A moved line may have a much older delivery id. Negative keys name a sequence.
            row["olderThan"] = json!(-start);
        }
    }
    Ok(out)
}
