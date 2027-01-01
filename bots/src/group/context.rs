//! Orca botGroupContext and withNamingReply count UTF-16 units in the
//! serialized history. Never count a byte offset in masked Markdown as UTF-16.
use super::*;

const MAX: usize = 24_000;
const SAVED_REPLY: usize = 16_000;

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

pub(crate) fn tail(s: &str) -> &str {
    let mut n = 0;
    for (i, ch) in s.char_indices().rev() {
        n += ch.len_utf16();
        if n > SAVED_REPLY {
            return &s[i + ch.len_utf8()..];
        }
    }
    s
}

fn author(row: &V) -> V {
    json!({"kind":"bot","id":row["bot"],"name":row["name"]})
}

fn fit(lines: &mut Vec<V>, keep: usize) {
    let mut n = 1;
    for (i, line) in lines.iter().enumerate().rev() {
        n += 1 + units(&line.to_string());
        if n > MAX && i < lines.len() - keep {
            lines.drain(..=i);
            break;
        }
    }
}

fn named(lines: &mut Vec<V>, speaker: &V, reply: &str, offset: usize) -> String {
    let saved = tail(reply);
    let from = reply.len() - saved.len();
    let (source, pos, before, after) = if offset >= from {
        (
            saved,
            offset - from,
            units(&saved[..offset - from]),
            units(&reply[offset..]),
        )
    } else {
        (reply, offset, 1000, 3000)
    };
    let chars = source.encode_utf16().collect::<Vec<_>>();
    let at = units(&source[..pos]);
    let (mut before, mut after) = (before, after);
    loop {
        let l = at.saturating_sub(before);
        let r = chars.len().min(at + after);
        let text = format!(
            "{}{}{}",
            if l == 0 { "" } else { "…" },
            String::from_utf16_lossy(&chars[l..r]),
            if r == chars.len() { "" } else { "…" }
        );
        let line = json!({"author":author(speaker),"text":text});
        if units(&line.to_string()) + 2 <= MAX {
            let index = lines.iter().position(|v| *v == line).unwrap_or_else(|| {
                lines.push(line);
                lines.len() - 1
            });
            let keep = lines.len() - index;
            fit(lines, keep);
            return text;
        }
        before /= 2;
        after /= 2;
    }
}

pub(crate) fn history(db: &Store, seat: &V, before: i64) -> Result<Vec<V>> {
    // Room and thread seats differ. A replacement seat must not inherit the
    // previous session's read position. Commands never consumed room history.
    let page = db.rows(
        "SELECT m.*,o.moved,o.whole,o.sequence AS place FROM room_order o JOIN room_lines m ON m.id=o.post
       WHERE o.room=?1 AND m.id<?2 AND (o.moved IS NULL OR ?2=9223372036854775807 OR
         o.sequence<coalesce((SELECT sequence FROM messages WHERE id=?2),9223372036854775807))
       ORDER BY o.sequence DESC LIMIT 40",
        params![seat["room"], before],
    )?;
    let mut blocks = vec![];
    for post in page {
        if !post["compact"].is_null() {
            continue;
        }
        if seat.s("id").starts_with("remote:")
            && post.n("sequence") > seat.n("joinedAfter")
            && post.n("root_sequence") > seat.n("joinedAfter")
            && !db.has("SELECT 1 FROM peer_posts WHERE post=?", [post.n("root")])?
        {
            continue;
        }
        let turns=db.rows("SELECT m.chat,m.delivery,m.error,t.peer_answer,json_extract(m.at_turn,'$.id') AS bot,
            json_extract(m.at_turn,'$.name') AS name,CASE WHEN ?2 IS NULL AND
            EXISTS(SELECT 1 FROM room_ends e WHERE e.message=m.id) THEN NULL ELSE coalesce(t.reply,
            (SELECT body FROM messages a WHERE a.chat=m.chat AND a.reply_to=m.id AND a.role='agent' ORDER BY id DESC LIMIT 1)) END AS reply
            FROM messages m LEFT JOIN room_turns t ON t.message=m.id
            WHERE (m.id=?1 OR (m.root=?1 AND m.role='copy')) AND m.operation IS NOT NULL
            AND (?2 IS NULL OR ?2=m.id)
            ORDER BY m.id",params![post["id"],post["moved"]])?;
        let moved = !post["moved"].is_null();
        let remote = if moved {
            vec![]
        } else {
            peer::context_asks(db, post.n("id"))?
        };
        let seen = remote.iter().any(|a| {
            peer::roster::address(a) == seat.s("id")
                && a["state"] == "sent"
        }) || !moved
            && post["mail_kind"].is_null()
            && (post["role"] == "owner" || post["purpose"] == "mention")
            && turns.iter().any(|t| {
                t["chat"] == seat["id"]
                    && t.s("error").is_empty()
                    && matches!(t.s("delivery"), "running" | "sent")
            });
        let mut block = vec![];
        if !seen
            && (!moved
                || post.yes("whole") && matches!(post.s("mail_kind"), "fromChat" | "fromItems"))
        {
            let mut line = json!({"author":line_author(&post),"text":post["text"]});
            let files: Vec<String> = serde_json::from_str(post.s("attachments"))?;
            if !files.is_empty() && post["role"] == "owner" && post["mail_kind"].is_null() {
                line["images"]=json!(files.iter().map(|path|json!({"path":path,"name":Path::new(path).file_name().and_then(|s|s.to_str()).unwrap_or(path)})).collect::<Vec<_>>());
            }
            block.push(line);
        }
        for t in turns {
            let words=record::merged(silence::text(t.s("reply")), t.s("peer_answer"));
            if t["bot"] != seat["bot"] && !words.is_empty() {
                block.push(json!({"author":author(&t),"text":tail(&words)}));
            }
        }
        for a in remote {
            let key = peer::roster::address(&a);
            if key != seat.s("id") && a["reply"]["kind"] == "answer" {
                block.push(json!({"author":{"kind":"bot","id":key,"name":format!("{} ({})",a.s("name"),a.s("computer")),"computer":a["computer"]},"text":a["reply"]["text"]}));
            }
        }
        blocks.push(block);
        if seen {
            break;
        }
    }
    let mut lines = blocks.into_iter().rev().flatten().collect();
    fit(&mut lines, 0);
    Ok(lines)
}

pub(crate) fn reserve(db: &Store, mid: i64, lines: &[V]) -> Result<()> {
    db.exec("INSERT INTO room_turns(message,context) VALUES(?,?) ON CONFLICT(message) DO UPDATE SET context=coalesce(context,excluded.context)",params![mid,lines])?;
    Ok(())
}

pub(crate) fn begin_handoff(db: &Store, m: &V, reply: &str) -> Result<bool> {
    Ok(db.exec("INSERT INTO room_turns(message,reply,handed_off) VALUES(?1,?2,'[]') ON CONFLICT(message) DO UPDATE SET reply=excluded.reply,handed_off='[]' WHERE handed_off IS NULL",
        params![m["id"],tail(reply)])?==1)
}

pub(crate) fn mention(
    db: &Store,
    m: &V,
    dest: &V,
    reply: &str,
    offset: usize,
) -> Result<(Vec<V>, String)> {
    let speaker=db.one("SELECT json_extract(at_turn,'$.id') bot,json_extract(at_turn,'$.name') name FROM messages WHERE id=?",[m.n("id")])?;
    let mut lines = history(db, dest, i64::MAX)?;
    let text = named(&mut lines, &speaker, reply, offset);
    Ok((lines, text))
}

pub(crate) fn reserved(db: &Store, seat: &V, m: &V) -> Result<V> {
    if let Some(row) = db
        .rows(
            "SELECT context FROM room_turns WHERE message=? AND context IS NOT NULL",
            [m.n("id")],
        )?
        .first()
    {
        return Ok(serde_json::from_str(row.s("context"))?);
    }
    Ok(json!(history(db, seat, m.n("id"))?))
}

// Only a public room mention inherits the owner's post, never a private peer question.
pub(crate) fn original(db: &Store, seat: &V, m: &V) -> Result<Option<V>> {
    if m["purpose"] != "mention" || seat["room"].is_null() {
        return Ok(None);
    }
    Ok(db.rows("SELECT root.body,root.attachments,root.role,root.card, json_extract(src.at_turn,'$.name') speaker,
         json_extract(curr.at_turn,'$.name') recipient
         FROM messages curr JOIN messages src ON src.id=curr.reply_to
         JOIN messages root ON root.id=curr.root JOIN chats c ON c.id=root.chat
         WHERE curr.id=? AND curr.chat=? AND c.room=? AND root.sequence IS NOT NULL
         AND NOT EXISTS(SELECT 1 FROM room_turns WHERE message=root.id AND mail_kind IS NOT NULL)",
        params![m["id"],seat["id"],seat["room"]])?.pop())
}
