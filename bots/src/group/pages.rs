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

fn present(post: &mut V, budget: &mut usize, shortened: &mut std::collections::HashSet<i64>) {
    post.as_object_mut().unwrap().remove("mailFollowUp");
    if post.get("serves").is_some() {
        for key in ["rootRequestId", "rootSequence", "parentOperationIds"] {
            post.as_object_mut().unwrap().remove(key);
        }
    }
    if let Some(asks) = post.get_mut("remoteAsks").and_then(V::as_array_mut) {
        for ask in asks {
            if ask["state"]=="sending" && !peer::sending(ask.s("requestId")) {
                ask["state"]=json!("unknown");
            }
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
                shortened.insert(turn.n("id"));
                json!(format!("{preview}…"))
            } else {
                json!(preview)
            };
        }
    }
}

// A completed report also appears in the base page and the group's latest
// line. Reject its answer there before ordering or applying either limit.
pub(super) const INVALID_REPORT: &str = "d.sequence IS NULL OR coalesce(d.operation,'')=''
    OR CASE WHEN json_valid(d.at_turn) THEN
        json_type(d.at_turn,'$.id') IS NOT 'text' OR json_extract(d.at_turn,'$.id')=''
        OR json_type(d.at_turn,'$.name') IS NOT 'text' OR json_extract(d.at_turn,'$.name')=''
        OR coalesce(json_extract(d.at_turn,'$.agent'),'') NOT IN
            (SELECT value FROM json_each(?) UNION ALL SELECT 'antigravity')
        ELSE 1 END";

pub(super) fn messages(db: &Store, rid: &str, before: i64, result: &mut V) -> Result<std::collections::HashSet<i64>> {
    let mut shortened = std::collections::HashSet::new();
    ensure!(before > 0, "投稿の位置を確認してください");
    // The desktop asks for the base page first. Keep a corrupt detached
    // report out of room_lines there too, before applying the page limit.
    let ids = db.rows(
        &format!("SELECT * FROM room_order o WHERE o.room=? AND o.sequence<?
         AND NOT EXISTS (
            SELECT 1 FROM room_replies r JOIN messages d ON d.id=r.message
            WHERE r.message=o.post AND r.room=o.room
            AND ({INVALID_REPORT}))
         ORDER BY sequence DESC LIMIT 41"),
        params![rid, before, json!(agents::ALL)],
    )?;
    let mut page = vec![];
    let (mut bytes, mut budget) = (0, 1_000_000);
    for m in ids.iter().take(40) {
        let mut msg = placement::page_row(db, m)?;
        present(&mut msg, &mut budget, &mut shortened);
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
    Ok(shortened)
}

pub(crate) fn complete(db: &Store, c: &V, m: &V) -> Result<()> {
    record::reserve(db,c,m,false)?;
    place(db,c,m)?;
    record::settle(db,c,m)
}

fn place(db: &Store,c:&V,m:&V)->Result<()> {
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

fn detached_turn(db: &Store, room: &str, wake: &V) -> Result<Option<V>> {
    let message = wake.n("message");
    let Some(operation) = wake["operationId"].as_str().filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    // Build only this turn. The room_lines view reads JSON for the question
    // and speaker, neither of which belongs in a detached reply.
    let mut turns = match super::posted_turns(db, message, wake.yes("mailbox"), Some(room)) {
        Ok(turns) => turns,
        Err(error) if error.downcast_ref::<serde_json::Error>().is_some() => return Ok(None),
        Err(error) => return Err(error.context("返信のターンを取得できません")),
    };
    let Some(turn) = turns.pop() else { return Ok(None) };
    let valid = turn["id"] == message && turn["operationId"] == operation
        && ["botId", "botName", "sessionId"].iter().all(|k| !turn.s(k).is_empty())
        && (turn["agent"] == "antigravity" || agents::ALL.contains(&turn.s("agent")))
        && (turn["avatar"].is_null() || turn["avatar"].is_string());
    Ok(valid.then_some(turn))
}

const DETACHED: &str = "SELECT r.*,m.operation AS operationId,
        (t.mail_kind IS NOT NULL OR (m.role!='owner' AND coalesce(m.purpose,'')!='mention')) AS mailbox
    FROM room_replies r LEFT JOIN messages m ON m.id=r.message AND m.sequence IS NOT NULL
    LEFT JOIN room_turns t ON t.message=r.message";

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
            &format!("{DETACHED} WHERE r.room=? AND r.id>? AND r.id<=? ORDER BY r.id LIMIT 40"),
            params![rid, id.max(pos.n("id")), through],
        )?
    } else {
        db.rows(&format!("{DETACHED} WHERE r.room=? AND r.anchor BETWEEN ? AND ? AND r.id<=? AND (r.anchor,r.id)>(?,?) ORDER BY r.anchor,r.id LIMIT 40"),
            params![rid,first,last,through,pos.n("anchor"),pos.n("id")])?
    };
    let mut remaining = REPLY_LIMIT;
    let mut data = vec![];
    let mut next = pos.clone();
    for row in &rows {
        if let Some(mut turn) = detached_turn(db, rid, row)? {
            let fields = turn.as_object_mut().unwrap();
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
                v["turn"].as_object_mut().unwrap().remove("frozenItems");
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
pub(crate) fn desktop(db: &Store, seat: &V, p: &V) -> Result<(Vec<V>, V)> {
    let rid = seat.s("room");
    let before=match p["before"].as_i64().filter(|n|*n!=0){
        Some(key) if key<0=>key.checked_neg().context("投稿の位置を確認してください")?,
        Some(id)=>db.one("SELECT coalesce(min(m.sequence),?3) AS n FROM messages m JOIN chats c ON c.id=m.chat WHERE c.room=?1 AND m.id>=?2",
            params![rid,id,i64::MAX])?.n("n"),
        None=>i64::MAX
    };
    let resume = &p["roomReplyPage"];
    let continuing = resume.is_object();
    let mut page = json!({"messages":[]});
    let mut shortened = if continuing { std::collections::HashSet::new() }
        else { messages(db, rid, before, &mut page)? };
    let posts = page["messages"].as_array().unwrap();
    let (start, end) = if continuing {
        (resume.n("start"), resume.n("end"))
    } else if let Some(first) = posts.first() {
        (first.n("sequence"), posts.last().unwrap().n("sequence"))
    } else {
        return Ok((vec![], V::Null));
    };
    let mut entries = std::collections::HashMap::new();
    let mut bodies = std::collections::HashMap::new();
    let mut answers=std::collections::BTreeMap::new();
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
            if record::distinct_answer(turn.s("reply"),turn.s("answer")) {
                answers.insert(turn.n("id"),turn["answer"].clone());
            }
            if let Some(text) = turn["reply"].as_str() {
                bodies.insert(turn.n("id"), text.to_owned());
            }
        }
    }
    // An older report can finish after the next page has started. Attach its
    // reply once at the post current at completion, never on both pages.
    let cursor = db.one("SELECT coalesce(max(id),0) AS n FROM room_replies WHERE room=?", [rid])?.n("n");
    let revision = db.one("SELECT revision FROM rooms WHERE id=?", [rid])?.n("revision");
    let prior = &p["roomReplies"];
    let carry = !continuing && before == i64::MAX && !seat.yes("closed") && prior["room"] == rid
        && prior.n("start") > 0 && prior.n("start") < start && prior.n("last") >= start
        && prior["after"].as_i64().is_some_and(|after| (0..cursor).contains(&after))
        && prior["root"] == json!(db.root) && prior["environment"] == servers::identity(db)?
        && prior["revision"] == revision;
    let (floor, carry_after, mut after, through) = if continuing {
        let (floor, old, after, through) = (resume.n("floor"), resume.n("carryAfter"), resume.n("after"), resume.n("through"));
        ensure!(resume.n("revision") == revision && 0 < floor && floor <= start && start <= end
            && 0 <= old && old <= through && 0 <= after && after < through && through <= cursor,
            "返信の読込位置を確認してください");
        (floor, old, after, through)
    } else if carry {
        (prior.n("start"), prior.n("after"), 0, cursor)
    } else {
        (start, 0, 0, cursor)
    };
    // These replies are positioned by their anchor, even when their original
    // report is in this page. Keep them out of the base page and page them once.
    if !bodies.is_empty() {
        for bound in db.rows(
            "SELECT message FROM room_replies r WHERE room=? AND message IN (SELECT value FROM json_each(?))
             AND NOT EXISTS(SELECT 1 FROM room_ends e WHERE e.message=r.message)",
            params![rid,turns],
        )? {
            bodies.remove(&bound.n("message"));
            shortened.remove(&bound.n("message"));
        }
    }
    let mut retained = std::collections::HashSet::new();
    let mut remaining = REPLY_LIMIT;
    let mut next_reply = None;
    'batches: loop {
        let bounds = db.rows(
            &format!("{DETACHED} WHERE r.room=?1 AND r.id>?2 AND r.id<=?3
             AND NOT EXISTS(SELECT 1 FROM room_ends e WHERE e.message=r.message)
             AND (r.anchor BETWEEN ?4 AND ?5 OR (r.anchor>=?6 AND r.anchor<?4 AND r.id>?7)) ORDER BY r.id LIMIT 40"),
            params![rid, after, through, start, end, floor, carry_after],
        )?;
        for bound in &bounds {
            let id = bound.n("message");
            let anchor = bound.n("anchor");
            if let std::collections::hash_map::Entry::Vacant(slot) = bodies.entry(id) {
                let turn = detached_turn(db, rid, bound)?;
                if let Some(reply) = turn.as_ref().and_then(|turn| turn["reply"].as_str()) {
                    let visible = silence::text(reply);
                    if visible.is_empty() { continue; }
                    let preview = head(visible, 4000);
                    let text = if preview.len() < visible.len() {
                        shortened.insert(id);
                        format!("{preview}…")
                    } else { preview.to_owned() };
                    let size = serde_json::to_vec(&text)?.len() + 512;
                    if size > remaining {
                        next_reply = Some(json!({"floor":floor,"carryAfter":carry_after,"start":start,"end":end,
                            "after":bound.n("id")-1,"through":through,"revision":revision}));
                        break 'batches;
                    }
                    remaining -= size;
                    turns.push(id);
                    slot.insert(text);
                }
            }
            reply_order.insert(id, anchor);
            if anchor < start { retained.insert(id); }
        }
        if bounds.len() < 40 { break; }
        after = bounds.last().unwrap().n("id");
    }
    let ids: Vec<_> = entries.keys().copied().collect();
    let rows=db.rows("SELECT m.id,m.chat,m.role,m.delivery,m.error,m.manual_stop,m.created,m.reply_to,
           m.source,m.item,m.at_turn,m.outcome,m.root,m.purpose,m.attachments,op.operation AS turnId,
           length(cast(m.body AS blob)) AS bodyBytes,
           CASE WHEN m.role='agent' AND op.role IN ('report','failure') AND
                EXISTS(SELECT 1 FROM room_replies rr WHERE rr.message=op.id AND rr.completed IS NOT NULL)
             THEN coalesce((SELECT serves FROM room_turns WHERE message=op.id),'{}') END AS report_source
         FROM messages m LEFT JOIN messages op ON op.id=m.reply_to
         WHERE m.id IN (SELECT value FROM json_each(?1))
           OR (m.role='agent' AND m.reply_to IN (SELECT value FROM json_each(?2)) AND m.chat=op.chat)
         ORDER BY m.id", params![ids,turns])?;
    let mut out = vec![];
    for mut m in rows {
        if let Some(raw) = m.as_object_mut().unwrap().remove("report_source")
            && let Some(src) = raw.as_str()
        {
            // A whole mail line can acquire its public root only when it
            // moves. Earlier snapshots may only have the stored reference.
            let saved: V = serde_json::from_str(src)?;
            let reference = served.get(&m.n("reply_to")).unwrap_or(&saved);
            if !reference["id"].is_null() {
                m["roomReportFor"] = reference["id"].clone();
            }
        }
        if let Some(post) = entries.get(&m.n("id")) {
            m["body"] = post["text"].clone();
            let status:Vec<_>=post["turns"].as_array().into_iter().flatten().filter_map(|turn|{
                if turn.yes("openerKeepsTurn") || turn["reply"].is_string() { return None; }
                let state=match turn.s("status") {
                    "sent" if turn["continuedBy"].is_string()=>"continued",
                    "sent"=>return None,
                    _ if turn.yes("revoked")=>"removed",
                    _ if turn["dispatchFailure"]=="unconfirmed"=>"unknown",
                    "queued"|"held"=>"queued",
                    "running" if turn["started"].is_null()=>"starting",
                    "running"=>"running",
                    "failed" if turn["started"].is_null() || turn["dispatchFailure"]=="refused"=>"refused",
                    "failed"=>"ended",
                    _=>return None,
                };
                let mut badge = json!({"name":turn["botName"],"state":state,"sessionId":turn["sessionId"]});
                if turn.yes("placed") && !turn.yes("revoked") && turn.s("error").is_empty()
                    && turn["finished"].is_null() && turn["outcome"].is_null()
                    && matches!(state, "queued" | "starting" | "running")
                {
                    badge["pending"] = json!(true);
                }
                Some(badge)
            }).collect();
            if post["author"]["kind"] == "owner" && status.iter().any(|s| s.yes("pending")) {
                let files: Vec<String> = serde_json::from_str(m.s("attachments"))?;
                m["roomQuestion"] = json!({"id":m["id"],"post":post["id"],
                    "text":quotes::owner(m.s("body"), &files)});
            }
            if !status.is_empty(){m["roomStatus"]=json!(status);}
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
                m["serves"] = request.clone();
                m["sourceQuote"] = quotes::desktop_source(db, rid, m.n("reply_to"), request)?;
            }
            if let Some(answer)=answers.remove(&m.n("reply_to")) {
                m["roomAnswer"]=answer;
            }
            m["body"] = json!(body);
            m["expandable"] = json!(shortened.contains(&m.n("reply_to")) || m.n("bodyBytes") > body.len() as i64);
        } else {
            continue;
        }
        out.push(m);
    }
    for (turn,answer) in answers {
        if let Some(row)=out.iter_mut().find(|row| row["id"]==turn || row["id"]==row["root"] && row["role"]=="owner"
            && posts.iter().any(|p|p["message"]==row["id"] && p["turns"].as_array().is_some_and(|ts|ts.iter().any(|t|t["id"]==turn)))) {
            if !row["roomAnswers"].is_array(){row["roomAnswers"]=json!([]);}
            row["roomAnswers"].as_array_mut().unwrap().push(answer);
        }
    }
    for row in &mut out {
        let id = row.n("id");
        row["roomSequence"] = json!(order
            .get(&id)
            .or_else(|| reply_order.get(&row.n("reply_to")))
            .copied()
            .unwrap_or(end));
        if retained.contains(&row.n("reply_to")) && row["role"] == "agent" {
            row["retainedRoomReply"] = json!(true);
        }
    }
    out.sort_by_key(|row| (row.n("roomSequence"), row["role"] == "agent", row.n("id")));
    // A cross-host answer may arrive after its question left this page.
    // Read the public room line only, never the peer's prompt or envelope.
    let mut budget = REPLY_LIMIT;
    for prior in db.rows(
        "SELECT DISTINCT q.post,substr(l.text,1,240) AS question
         FROM peer_questions q JOIN room_lines l ON l.id=q.post
         JOIN chats c ON c.id=l.chat WHERE (q.answer_after IN (SELECT value FROM json_each(?1)) OR q.request IN (
             SELECT request FROM peer_room_answers WHERE after_post IN (SELECT value FROM json_each(?1))))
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
    if !continuing && let Some(row) = out.iter_mut().find(|row| !row.yes("retainedRoomReply")) {
        row["roomPage"] = json!(true);
        row["pageStart"] = json!(start);
        row["roomReplyCursor"] = json!(through);
        if page.yes("hasEarlier") {
            // A moved line may have a much older delivery id. Negative keys name a sequence.
            row["olderThan"] = json!(-start);
        }
    }
    Ok((out, next_reply.unwrap_or(V::Null)))
}
