//! Room lines have their own position. Moving an answer must never resend its
//! request, duplicate a subscription turn, or turn a private mail body public.
use super::*;
use std::collections::HashSet;

fn move_line(db: &Store, rid: &str, turn: i64, post: i64, seq: i64, at: i64) -> Result<()> {
    db.exec(
        "INSERT INTO room_ends(message,post,room,sequence,whole,created)
      SELECT ?1,l.id,?2,?3,(l.mail_kind IS NOT NULL OR
        (l.role!='owner' AND coalesce(l.purpose,'')!='mention')),?4
      FROM room_lines l WHERE l.id=?5
      ON CONFLICT(message) DO UPDATE SET sequence=excluded.sequence,created=excluded.created",
        params![turn, rid, seq, at, post],
    )?;
    Ok(())
}

/// Called in the transaction that ends a turn. Follow parent operations only
/// within this room. Queued work still needs its own original reading point.
pub(super) fn end(db: &Store, rid: &str, m: &V) -> Result<()> {
    let Some(start) = db
        .rows(
            "SELECT p.id AS post,coalesce(e.sequence,p.sequence) AS place
       FROM messages m JOIN messages p ON p.id=CASE WHEN m.role='copy' THEN m.root ELSE m.id END
       JOIN chats c ON c.id=p.chat LEFT JOIN room_ends e ON e.message=m.id
       WHERE m.id=? AND c.room=? AND m.operation IS NOT NULL AND p.sequence IS NOT NULL",
            params![m["id"], rid],
        )?
        .pop()
    else {
        return Ok(());
    };
    let newest = db
        .one(
            "SELECT coalesce(max(sequence),0) AS n FROM room_order WHERE room=?",
            [rid],
        )?
        .n("n");
    if newest <= start.n("place") {
        return Ok(());
    }
    let mut newest = db.one("SELECT last FROM room_last_sequence WHERE room=?", [rid])?.n("last");
    let mut leads = HashSet::from([m.n("id")]);
    let mut moving = vec![(m.n("id"), start.n("post"))];
    let later = db.rows(
        "SELECT o.post, t.id,t.reply_to,t.delivery,t.error,c.closed,
           rt.context IS NOT NULL AS pending,rt.reply
      FROM room_order o JOIN messages t ON t.id=coalesce(o.moved,o.post)
      JOIN chats c ON c.id=t.chat LEFT JOIN room_turns rt ON rt.message=t.id
      WHERE o.room=? AND o.sequence>? ORDER BY o.sequence DESC LIMIT 200",
        params![rid, start["place"]],
    )?;
    for row in later.iter().rev() {
        if !leads.contains(&row.n("reply_to")) {
            continue;
        }
        leads.insert(row.n("id"));
        if row["delivery"] == "running"
            && row.s("error").is_empty()
            && !row.yes("closed")
            && row["reply"].is_null()
            && !row.yes("pending")
        {
            moving.push((row.n("id"), row.n("post")));
        }
    }
    let at = now();
    for (mid, post) in moving {
        newest += 1;
        move_line(db, rid, mid, post, newest, at)?;
    }
    Ok(())
}

pub(super) fn page_row(db: &Store, position: &V) -> Result<V> {
    let mut line = posted(db, position.n("post"))?;
    let Some(mid) = position["moved"].as_i64() else {
        for end in db.rows(
            "SELECT message FROM room_ends WHERE post=? AND whole=0",
            [position["post"].as_i64().unwrap()],
        )? {
            if let Some(t) = line["turns"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|t| t["id"] == end["message"])
            {
                t.as_object_mut().unwrap().retain(|key, _| {
                    matches!(
                        key.as_str(),
                        "id" | "operationId"
                            | "botId"
                            | "botName"
                            | "avatar"
                            | "avatarOutfit"
                            | "avatarColor"
                            | "agent"
                            | "sessionId"
                            | "placed"
                            | "mailbox"
                    )
                });
                t["reply"] = V::Null;
                t["openerKeepsTurn"] = json!(true);
            }
        }
        return Ok(line);
    };
    let owner = line["author"]["kind"] == "owner" && !line.yes("mailFollowUp");
    let mut serves = line
        .get("serves")
        .cloned()
        .unwrap_or_else(|| json!({"id":line.get("rootRequestId").unwrap_or(&line["id"])}));
    if owner {
        let files: Vec<String> = serde_json::from_str(line.s("attachments"))?;
        let text = quotes::owner(line.s("text"), &files);
        if !text.is_empty() {
            serves["text"] = json!(text)
        }
    }
    if position.yes("whole") {
        if !line.yes("fromItems") && !line.yes("fromChat") {
            line["text"] = json!("")
        }
        for key in ["rootRequestId", "rootSequence", "parentOperationIds"] {
            line.as_object_mut().unwrap().remove(key);
        }
    } else {
        let mut turn = line["turns"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|t| t.n("id") == mid)
            .context("移動元の応答が見つかりません")?
            .take();
        turn["mailbox"] = json!(true);
        let mut row = json!({"id":format!("reply:{}",turn.s("operationId")),
            "message":mid,"groupId":line["groupId"],"text":"",
            "author":{"kind":"bot","id":turn["botId"],"name":turn["botName"]},
            "turns":[turn]});
        for key in ["threadId", "requester", "answeredBy"] {
            if let Some(value) = line.get(key) {
                row[key] = value.clone()
            }
        }
        if owner {
            row["answersPerson"] = json!(true)
        }
        line = row;
    }
    line["serves"] = serves;
    line["sequence"] = position["sequence"].clone();
    line["createdAt"] = position["created"].clone();
    Ok(line)
}
