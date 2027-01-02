//! Each post, mention or mailbox line has a sequence. A delivery has its own
//! operation id. A late turn can change place without changing that id.
use super::*;
pub(super) mod context;
pub(super) mod inbox;
pub(super) mod members;
pub(super) mod pages;
mod placement;
pub(super) mod quotes;
pub(super) mod questions;
pub(super) mod record;
pub(super) mod woken;
fn fill_order(db: &Store, room: &mut V) -> Result<()> {
    let rank = sidebar::current_rank(db, "room", room.s("id"), room.n("position"))?.unwrap_or(0);
    room["sidebarOrder"] = json!(rank);
    room["position"] = json!(rank);
    Ok(())
}

pub fn profile(db: &Store, id: &str) -> Result<V> {
    let mut r = db.one("SELECT * FROM rooms WHERE id=? AND archived=0", [id])?;
    r["replyMode"] = match r.s("mode") {
        "mention" => json!({"kind":"mentions"}),
        "all" => json!({"kind":"all"}),
        s => json!({"kind":"bot","botId":s}),
    };
    r["hostId"] = json!("local");
    r["sidebarFolder"] = r["folder"].clone();
    if let Some(home) = r["home"].as_str() {
        r["folder"] = json!(Path::new(home).file_name().and_then(|f| f.to_str()));
    }
    r["createdAt"] = r["created"].clone();
    let former = |rid: &str| -> Result<V> {
        Ok(json!(
            db.rows(
                "SELECT id FROM chats WHERE room=? AND closed=1 ORDER BY seat,rowid",
                [rid]
            )?
            .iter()
            .map(|c| c.s("id"))
            .collect::<Vec<_>>()
        ))
    };
    r["formerSessionIds"] = former(id)?;
    // An outer join can materialize every room_lines row (including unrelated
    // malformed profiles) before filtering the timeline. Read just the valid
    // latest line, and never substitute the private prompt for its projection.
    let invalid = pages::INVALID_REPORT;
    let mut local_id=0;
    if let Some(mut latest) = db.rows(&format!("SELECT CASE WHEN m.role!='owner' THEN coalesce(json_extract(m.at_turn,'$.name'),b.name,c.former_name) END AS authorName,
        substr(CASE WHEN m.sequence IS NULL THEN m.body ELSE (SELECT text FROM room_lines WHERE id=m.id) END,1,500) AS text,m.created AS at,m.id AS latestId
        FROM messages m JOIN chats c ON c.id=m.chat LEFT JOIN bots b ON b.id=c.bot
        LEFT JOIN messages opener ON m.role='agent' AND opener.id=m.reply_to AND opener.chat=m.chat
        LEFT JOIN room_completions done ON done.message=opener.id AND done.room=c.room
            AND done.chat=c.id AND done.operation=opener.operation AND done.settled=1
        LEFT JOIN room_ends moved ON moved.message=opener.id AND moved.room=c.room
        WHERE c.room=? AND (m.sequence IS NOT NULL OR m.role='agent')
        AND (m.at_turn IS NULL OR json_valid(m.at_turn))
        AND NOT EXISTS(SELECT 1 FROM messages src WHERE src.id=m.reply_to AND src.at_turn IS NOT NULL AND NOT json_valid(src.at_turn))
        AND NOT EXISTS(SELECT 1 FROM room_replies r JOIN messages d ON d.id=r.message
            WHERE r.message=CASE WHEN m.role='agent' THEN m.reply_to ELSE m.id END
              AND (r.room!=c.room OR d.chat!=m.chat OR {invalid}))
        ORDER BY coalesce(moved.sequence,done.after_sequence,m.sequence,opener.sequence,
            (SELECT p.sequence FROM messages p WHERE p.id=opener.root),0) DESC,
            coalesce(done.ordinal,0) DESC,m.id DESC LIMIT 1"),params![id, json!(agents::ALL)]).context("グループの最新の発言を取得できません")?.pop(){
        local_id=latest.n("latestId");
        latest.as_object_mut().unwrap().remove("latestId");
        let text=latest.s("text").encode_utf16().take(500).collect::<Vec<_>>();
        latest["text"]=json!(String::from_utf16_lossy(&text));
        r["latest"]=latest;
    }
    if let Some(mut latest)=db.rows("SELECT authorName,text,at FROM (
        SELECT json_extract(q.member,'$.name') AS authorName,
            substr(CASE WHEN q.room_cursor IS NULL THEN q.answer ELSE q.room_preview END,1,500) AS text,
            q.finished AS at,coalesce(q.room_placed,q.finished) AS placed,q.room_position AS position,q.room_local AS last_local
        FROM peer_questions q JOIN messages m ON m.id=q.post JOIN chats c ON c.id=m.chat
        WHERE c.room=?1 AND json_valid(q.member) AND q.state='sent'
        UNION ALL SELECT json_extract(q.member,'$.name'),a.preview,a.received,a.placed,a.position,a.last_local
        FROM peer_room_answers a JOIN peer_questions q ON q.request=a.request
        JOIN messages m ON m.id=q.post JOIN chats c ON c.id=m.chat
        WHERE c.room=?1 AND a.preview IS NOT NULL AND json_valid(q.member))
        WHERE trim(coalesce(text,''))!='' AND (last_local>=?3 OR (last_local IS NULL AND placed>=?2))
        ORDER BY position DESC,placed DESC LIMIT 1",params![id,r["latest"].n("at"),local_id])?.pop(){
        latest["text"]=json!(pages::head(latest.s("text"),500));
        r["latest"]=latest;
    }
    r["folderWorkspaceId"] = if r["main"].is_string() {
        r["main"].clone()
    } else {
        r["id"].clone()
    };
    fill_order(db, &mut r)?;
    r["remoteMembers"] = peer::roster::published(db,id)?;
    r["members"]=json!(db.rows("SELECT coalesce(c.bot,c.former_bot) AS botId,c.id AS sessionId,coalesce(b.name,c.former_name) AS botName,coalesce(c.stopped_through,0) AS stoppedThroughSequence,c.seen FROM chats c LEFT JOIN bots b ON b.id=c.bot WHERE c.room=? AND c.closed=0 ORDER BY c.seat,c.rowid",[id])?);
    r["threads"]=json!(db.rows("SELECT id,created AS createdAt,CASE WHEN untitled=0 THEN name END AS title FROM rooms WHERE main=? AND archived=0 ORDER BY rowid",[id])?);
    for entry in r["threads"].as_array_mut().unwrap() {
        if entry["title"].is_null() {
            entry.as_object_mut().unwrap().remove("title");
        }
        entry["formerSessionIds"] = former(entry.s("id"))?;
        entry["members"]=json!(db.rows("SELECT c.bot AS botId,c.id AS sessionId,coalesce(c.stopped_through,0) AS stoppedThroughSequence FROM chats c WHERE c.room=? AND c.closed=0 ORDER BY c.seat,c.rowid",[entry.s("id")])?);
    }
    Ok(r)
}
pub fn listing(db: &Store, bot: &V) -> Result<V> {
    let mut rooms=db.rows("SELECT * FROM rooms WHERE archived=0 AND (?1 IS NULL OR id IN (SELECT room FROM chats WHERE bot=?1 AND closed=0)) ORDER BY coalesce((SELECT CAST(value AS INTEGER) FROM settings WHERE name='sidebar.rank/room/'||rooms.id),nullif(position,0),-1),created DESC,rowid",params![bot])?;
    for room in &mut rooms {
        fill_order(db, room)?;
    }
    let groups = rooms
        .iter()
        .filter(|r| r["main"].is_null())
        .map(|r| profile(db, r.s("id")))
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({"rooms":rooms,"groups":groups}))
}
// Materialize only display data. A room can outlive both its membership and
// the bot that replied. Never consult a new seat for an older operation.
fn turn_identity(turn: &mut V) -> Result<()> {
    let map = turn.as_object_mut().unwrap();
    if let Some(profile) = map
        .remove("profile")
        .and_then(|s| s.as_str().map(String::from))
    {
        let b: V = serde_json::from_str(&profile)?;
        map.insert("botId".into(), b["id"].clone());
        map.insert("botName".into(), b["name"].clone());
        map.insert("avatar".into(), catalog::avatar(&b));
        map.insert(
            "agent".into(),
            if b["agent"] == "agy" {
                json!("antigravity")
            } else {
                b["agent"].clone()
            },
        );
        for (src, dst) in [("color", "avatarColor"), ("outfit", "avatarOutfit")] {
            if !b.s(src).is_empty() {
                map.insert(dst.into(), b[src].clone());
            }
        }
    }
    if turn.yes("revoked") {
        turn["revoked"] = json!(true);
    } else {
        turn.as_object_mut().unwrap().remove("revoked");
    }
    if turn["reply"].is_string() {
        turn["outcome"] = json!("success")
    }
    if turn["status"] == "failed" {
        turn["outcome"] = json!(if turn.yes("manual_stop") {
            "cancellation"
        } else {
            "failure"
        });
    }
    if let (Some(start), Some(end)) = (turn["started"].as_i64(), turn["finished"].as_i64()) {
        turn["durationMs"] = json!((end - start).max(0));
    }
    if turn["error"].is_null() {
        turn.as_object_mut().unwrap().remove("error");
    }
    Ok(())
}
fn journal(m: &V, operation: &str) -> V {
    let mut item = m.clone();
    let role = match m.s("role") {
        "owner" | "copy" => "user",
        "agent" | "progress" => "assistant",
        "tool" => "tool",
        "thinking" => "reasoning",
        _ => "system",
    };
    item["itemId"] = json!(format!("message-{}", m.n("id")));
    item["revision"] = json!(1);
    item["sequence"] = m["id"].clone();
    item["observedAt"] = m["created"].clone();
    item["turnScope"] = json!({"kind":"turn","turnItemId":operation});
    item["body"] = json!({"kind":"message","role":role,"blocks":[{"type":"text","text":m["body"]}],"state":if m["delivery"]=="running"{"running"}else{"completed"}});
    if let Some(note) = m["compact"].as_str() {
        item["body"]["command"] = compact(note);
    }
    item
}
fn compact(note: &str) -> V {
    let mut value = json!({"name":"compact"});
    if !note.is_empty() {
        value["instructions"] = json!(note);
    }
    value
}
fn line_author(line: &V) -> V {
    if line["role"] == "owner" && line["mail_kind"].is_null() {
        json!({"kind":"owner"})
    } else if line["purpose"] == "mention" {
        json!({"kind":"bot","id":line["speaker_id"],"name":line["speaker_name"]})
    } else {
        json!({"kind":"bot","id":line["recipient_id"],"name":line["recipient_name"]})
    }
}

pub fn posted(db: &Store, mid: i64) -> Result<V> {
    let mut row=db.one("SELECT m.id AS message,m.sequence,m.compact,m.nonce AS id,m.text,m.created AS createdAt,m.steer,m.attachments,coalesce(r.main,r.id) AS groupId,CASE WHEN r.main IS NOT NULL THEN r.id END AS threadId FROM room_lines m JOIN chats c ON c.id=m.chat JOIN rooms r ON r.id=c.room WHERE m.id=?",[mid])?;
    if let Some(note) = row["compact"].as_str() {
        row["command"] = compact(note);
    }
    row.as_object_mut().unwrap().remove("compact");
    row["followUps"] = json!(if row.yes("steer") { "steer" } else { "queue" });
    if row.s("id").is_empty() {
        row["id"] = json!(mid.to_string())
    }
    if row["threadId"].is_null() {
        row.as_object_mut().unwrap().remove("threadId");
    }
    let images: Vec<String> = serde_json::from_str(row.s("attachments"))?;
    row["images"]=json!(images.iter().map(|path|{
        let p=Path::new(path);
        json!({"path":path,"name":p.file_name().and_then(|s|s.to_str()).unwrap_or(path),"bytes":p.symlink_metadata().map(|m|m.len()).unwrap_or_default()})
    }).collect::<Vec<_>>());
    let line = db.one("SELECT l.*,t.serves FROM room_lines l LEFT JOIN room_turns t ON t.message=l.id WHERE l.id=?", [mid])?;
    if let Some(quote) = line["serves"].as_str() {
        row["serves"] = serde_json::from_str(quote)?;
    }
    row["author"] = line_author(&line);
    let own = line["mail_kind"].as_str();
    let mailbox = own.is_some() || line["role"] != "owner" && line["purpose"] != "mention";
    if line["role"] != "owner" || own.is_some() {
        if let Some(origin) = own {
            row[origin] = json!(true);
        } else {
            row["rootRequestId"] = line["request_id"].clone();
            row["rootSequence"] = line["root_sequence"].clone();
        }
        if matches!(own, Some("fromItems" | "fromChat"))
            || matches!(line.s("role"), "report" | "failure")
        {
            row["mailFollowUp"] = json!(true);
        }
        let speaker = json!({"id":line["speaker_id"],"name":line["speaker_name"]});
        if line["purpose"] == "mention" && own.is_none() {
            row["id"] = json!(format!(
                "handoff:{}:{}",
                line.s("source_operation"),
                line.s("recipient_id")
            ));
            row["mentioned"] = json!(true);
            row["requester"] = speaker;
        } else {
            row["id"] = json!(format!("mail:{}:{mid}", line.s("chat")));
            if own.is_none() && line["speaker_id"].is_string() && line["speaker_name"].is_string() {
                if line["role"] == "answer" {
                    row["answeredBy"] = speaker;
                } else if matches!(line.s("role"), "notice" | "peer") {
                    row["requester"] = speaker;
                    if line["role"] == "notice" {
                        row["requester"]["told"] = json!(true);
                    }
                }
            }
        }
        let map = row.as_object_mut().unwrap();
        for k in ["followUps", "images", "attachments", "steer"] {
            map.remove(k);
        }
    }
    let turns = posted_turns(db, mid, mailbox, None)?;
    if line["purpose"]=="woken" && let Some(turn)=turns.first() {
        row["id"]=turn["operationId"].clone();
        row["text"]=json!("");
    }
    let asks = peer::asks(db, mid)?;
    if !asks.is_empty() || db.has("SELECT 1 FROM peer_posts WHERE post=?", [mid])? {
        row["remoteAsks"] = json!(asks);
    }
    row["turns"] = json!(turns);
    Ok(row)
}
fn posted_turns(db: &Store, mid: i64, mailbox: bool, detached_room: Option<&str>) -> Result<Vec<V>> {
    let mut turns=db.rows("SELECT m.id,m.operation AS operationId,m.at_turn AS profile,rt.context IS NOT NULL AS has_reservation,c.id AS sessionId,c.closed AS revoked,m.delivery AS status,m.manual_stop,m.error,t.started,t.finished,t.dispatch_failure AS dispatchFailure,
        coalesce(rt.reply,(SELECT body FROM messages WHERE chat=m.chat AND reply_to=m.id AND role='agent' ORDER BY id DESC LIMIT 1)) AS reply,
        rt.continued_by AS continuedBy,rt.handed_off, (SELECT json_group_array(DISTINCT json_extract(p.at_turn,'$.id')) FROM messages p WHERE p.reply_to=m.id AND p.role IN ('peer','notice') AND p.purpose!='mention' AND json_valid(p.at_turn)) AS mailed,
        coalesce(rt.peer_answer,(SELECT body FROM messages a WHERE a.reply_to=m.id AND a.role='answer' LIMIT 1)) AS answer,
        (SELECT json_group_array(CAST(d.id AS TEXT)) FROM dispatches d WHERE d.origin=m.id AND d.worker IS NOT NULL) AS workers
        FROM messages m JOIN chats c ON c.id=m.chat LEFT JOIN timings t ON t.message=m.id
        LEFT JOIN room_turns rt ON rt.message=m.id
        WHERE (m.id=?1 OR (?2 IS NULL AND m.root=?1 AND m.role='copy'))
          AND (?2 IS NULL OR c.room=?2) AND m.operation IS NOT NULL ORDER BY m.id",params![mid, detached_room])?;
    for turn in &mut turns {
        if turn.yes("revoked") && let Some(saved) = db.rows("SELECT turn FROM room_archives
            WHERE message=? AND chat=? AND operation=?",params![turn["id"],turn["sessionId"],turn["operationId"]])?.pop() {
            *turn=serde_json::from_str(saved.s("turn"))?;
            if mailbox {turn["mailbox"]=json!(true);}
            continue;
        }
        turn_identity(turn)?;
        // Only rows that actually reserved a turn get placement, never a pending mention.
        if turn.as_object_mut().unwrap().remove("has_reservation") == Some(json!(1)) {
            turn["placed"] = json!(true);
        }
        if mailbox {
            turn["mailbox"] = json!(true);
        }
        if let Some(text) = turn["reply"].as_str() {
            turn["reply"] = json!(context::tail(text));
        }
        if turn["reply"].is_null() && matches!(turn.s("status"), "running" | "queued" | "held") {
            turn.as_object_mut().unwrap().remove("reply");
        }
        let fields = turn.as_object_mut().unwrap();
        if fields["dispatchFailure"].is_null() {fields.remove("dispatchFailure");}
        if let Some(V::String(raw)) = fields.remove("handed_off") {
            fields.insert("handedOff".into(), serde_json::from_str(&raw)?);
        }
        if let Some(V::String(raw)) = fields.remove("mailed")
            && raw != "[]"
        {
            fields.insert("mailed".into(), serde_json::from_str(&raw)?);
        }
        if fields["continuedBy"].is_null() {
            fields.remove("continuedBy");
        }
        if fields["answer"].is_null() {
            fields.remove("answer");
        }
        let ids: V = serde_json::from_str(turn.s("workers"))?;
        turn.as_object_mut().unwrap().remove("workers");
        if ids != json!([]) {
            turn["workerDispatchIds"] = ids;
        }
    }
    Ok(turns)
}
pub fn read(db: &Store, p: &V, turn: bool) -> Result<V> {
    rooms::verify_origin(db, p)?;
    let rid = p.field("room", 128)?;
    let mut room = db.one("SELECT * FROM rooms WHERE id=? AND archived=0", [rid])?;
    fill_order(db, &mut room)?;
    if let Some(view) = p["viewerChat"].as_str() {
        let c = db.chat(view)?;
        ensure!(
            c["room"] == rid && !c.yes("closed"),
            "参加中の会話を選択してください"
        );
    }
    let mut result = json!({"room":room,"group":profile(db,room["main"].as_str().unwrap_or(rid))?,"members":db.rows("SELECT c.id,c.bot,b.name,c.closed,c.seen FROM chats c LEFT JOIN bots b ON b.id=c.bot WHERE c.room=? AND c.closed=0 ORDER BY c.seat,c.rowid",[rid])?,"threads":db.rows("SELECT * FROM rooms WHERE main=? AND archived=0",[rid])?,"messages":[],"hasEarlier":false});
    if turn {
        if p["groupId"].is_string() && p.s("operationId").is_empty() {
            result["items"] = json!([]);
            return Ok(result);
        }
        let (root, seat) = if let Some(key) = p["operationId"].as_str() {
            let Some(m)=db.rows("SELECT m.id,m.operation FROM messages m JOIN chats c ON c.id=m.chat WHERE c.room=?1 AND ((?3 AND m.nonce=?2 AND m.role='owner') OR m.operation=?2)",params![rid,key,p["groupId"].is_null()])?.pop() else{
                result["items"]=json!([]);
                return Ok(result);
            };
            (m.n("id"), m["operation"] == key)
        } else {
            (
                p["operationId"]
                    .as_i64()
                    .or(p["root"].as_i64())
                    .unwrap_or(0),
                false,
            )
        };
        let saved = if seat {
            db.rows("SELECT a.rows FROM room_archives a JOIN chats c ON c.id=a.chat
                WHERE a.message=? AND a.operation=? AND c.room=? AND c.closed=1",
                params![root,p["operationId"],rid])?.pop()
        } else { None };
        let mut data = if let Some(row)=saved {serde_json::from_str::<Vec<V>>(row.s("rows"))?}
            else {db.rows("SELECT m.*,coalesce(b.name,c.former_name) AS name FROM messages m JOIN chats c ON c.id=m.chat LEFT JOIN bots b ON b.id=c.bot WHERE c.room=?1 AND ((?3 AND (m.id=?2 OR m.reply_to=?2) AND m.chat=(SELECT chat FROM messages WHERE id=?2)) OR (NOT ?3 AND (?2=0 OR m.root=?2 OR m.id=?2))) ORDER BY m.id",params![rid,root,seat])?};
        for row in &mut data {
            crate::context::input::for_output(row)?;
        }
        let items = data
            .iter()
            .map(|m| {
                let op = m["operation"]
                    .as_str()
                    .or(p["operationId"].as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("message-{root}"));
                journal(m, &op)
            })
            .collect::<Vec<_>>();
        result["items"] = json!(items);
        result["messages"] = json!(data);
        return Ok(result);
    }
    if p.yes("includeReplies") {
        if !p["replyRange"].is_null() {
            pages::replies(db, rid, &p["replyRange"], &mut result)?;
            return Ok(result);
        }
        result["replyCursor"] = db.one(
            "SELECT coalesce(max(id),0) AS n FROM room_replies WHERE room=?",
            [rid],
        )?["n"]
            .clone();
    }
    pages::messages(
        db,
        rid,
        p["before"].as_i64().unwrap_or(i64::MAX),
        &mut result,
    )?;
    Ok(result)
}
