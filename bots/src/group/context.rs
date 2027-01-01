//! Orca botGroupContext and withNamingReply count UTF-16 units in the
//! serialized history. Never count a byte offset in masked Markdown as UTF-16.
use super::*;

const MAX: usize = 24_000;
const SHORTENED_LINE_MIN: usize = 200;
const SAVED_REPLY: usize = 16_000;

// A seat title may have been shortened, or still show the previous name
// after a failed rename. Resolve provenance against the room record.
pub(crate) fn names(db: &Store, room: &str) -> Result<V> {
    db.one(
        "SELECT g.name AS group_name,
            CASE WHEN r.untitled=1 THEN g.name ELSE r.name END AS source_name
         FROM rooms r JOIN rooms g ON g.id=coalesce(r.main,r.id) WHERE r.id=?",
        [room],
    )
}

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

pub(crate) fn tail(s: &str) -> &str {
    suffix(s, SAVED_REPLY)
}

fn suffix(s: &str, limit: usize) -> &str {
    let mut n = 0;
    for (i, ch) in s.char_indices().rev() {
        n += ch.len_utf16();
        if n > limit {
            return &s[i + ch.len_utf8()..];
        }
    }
    s
}

fn author(row: &V) -> V {
    json!({"kind":"bot","id":row["bot"],"name":row["name"]})
}

fn shortened_line(line: &V, room: usize) -> Option<String> {
    if room < SHORTENED_LINE_MIN {
        return None;
    }
    let text = line["text"].as_str()?;
    // Only the JSON string changes. Include author, images and both quotes in the budget.
    let fixed = units(&line.to_string()) - units(&serde_json::to_string(text).ok()?);
    let budget = room.checked_sub(fixed)?;
    let mut fits = 0;
    let mut too_long = units(text).min(room) + 1;
    let mut best = None;
    while too_long - fits > 1 {
        let length = (fits + too_long) / 2;
        let half = length / 2;
        let mut left = half;
        let end = text
            .char_indices()
            .find_map(|(i, ch)| {
                if ch.len_utf16() > left {
                    return Some(i);
                }
                left -= ch.len_utf16();
                None
            })
            .unwrap_or(text.len());
        let cut = format!("{}…{}", &text[..end], suffix(text, half));
        if units(&serde_json::to_string(&cut).ok()?) <= budget {
            fits = length;
            best = Some(cut);
        } else {
            too_long = length;
        }
    }
    // Orca checks the candidate length even if a split surrogate pair was skipped.
    best.filter(|_| fits >= SHORTENED_LINE_MIN)
}

fn fit(lines: &mut Vec<V>, keep: usize) {
    let mut room = MAX - 1;
    for i in (0..lines.len()).rev() {
        let size = units(&lines[i].to_string()) + 1;
        if size > room && i < lines.len() - keep {
            if let Some(text) = shortened_line(&lines[i], room.saturating_sub(1)) {
                lines[i]["text"] = V::String(text);
                lines.drain(..i);
            } else {
                lines.drain(..=i);
            }
            return;
        }
        room = room.saturating_sub(size);
    }
}

fn is_shortened(text: &str, full: &str) -> bool {
    let len = units(text);
    if len >= units(full) {
        return false;
    }
    let start = (len / 2).saturating_sub(2);
    let mut at = 0;
    for (i, ch) in text.char_indices() {
        if at >= start && ch == '…' {
            return full.starts_with(&text[..i]) && full.ends_with(&text[i + ch.len_utf8()..]);
        }
        at += ch.len_utf16();
    }
    false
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
            if let Some(index) = lines
                .iter()
                .position(|v| v["author"] == line["author"] && v["text"] == line["text"])
            {
                let keep = lines.len() - index;
                fit(lines, keep);
            } else {
                // Replace the speaker's shortened reply with the excerpt containing the mention.
                if lines.first().is_some_and(|v| {
                    v["author"] == line["author"]
                        && v["text"].as_str().is_some_and(|s| is_shortened(s, saved))
                }) {
                    lines.remove(0);
                }
                lines.push(line);
                fit(lines, 1);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_shortens_only_the_boundary_line_with_json_escapes() {
        let log = format!(
            "@Scout what failed?\n{}disk full",
            "\"batch\" ok\n".repeat(4_000)
        );
        let last = json!({"author":{"kind":"bot","id":"scout","name":"Scout"},"text":"The disk."});
        let mut lines = vec![
            json!({"text":"Morning."}),
            json!({"author":{"kind":"owner"},"text":log}),
            last.clone(),
        ];
        fit(&mut lines, 0);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1], last);
        assert_eq!(lines[0]["author"], json!({"kind":"owner"}));
        let text = lines[0]["text"].as_str().unwrap();
        let (left, right) = text.split_once('…').unwrap();
        assert!(left.starts_with("@Scout what failed?") && right.ends_with("disk full"));
        assert_eq!(units(left), units(right));
        assert!((MAX - 9..=MAX).contains(&units(&json!(lines).to_string())));
    }

    #[test]
    fn shortened_line_checks_200_candidate_units_without_splitting_emoji() {
        let side = "日".repeat(99);
        let line = json!({"text":format!("{side}😀middle😀{side}"),"images":[{"path":"a"}]});
        let expected = format!("{side}…{side}");
        let room = units(&json!({"text":expected,"images":[{"path":"a"}]}).to_string());
        assert_eq!(shortened_line(&line, room), Some(expected));
        let ascii = json!({"text":"a".repeat(300)});
        let base = units(&json!({"text":"…"}).to_string());
        assert_eq!(shortened_line(&ascii, base + 199), None);
        assert_eq!(
            shortened_line(&ascii, base + 200).unwrap().len(),
            200 + '…'.len_utf8()
        );
    }

    #[test]
    fn fit_preserves_exact_limit_and_required_suffix() {
        let base = units(&json!([{"text":""}]).to_string());
        let exact = json!({"text":"x".repeat(MAX - base)});
        let mut lines = vec![exact.clone()];
        fit(&mut lines, 0);
        assert_eq!(lines, vec![exact.clone()]);
        let mut lines = vec![json!({"text":"old"}), exact.clone(), json!({"text":"new"})];
        fit(&mut lines, 2);
        assert_eq!(lines, vec![exact, json!({"text":"new"})]);
    }

    #[test]
    fn named_replaces_the_speakers_shortened_reply() {
        let speaker = json!({"bot":"scout","name":"Scout"});
        let reply = format!("{}@Forge{}", "\"".repeat(7_000), "\"".repeat(7_000));
        let mut lines = vec![json!({"author":author(&speaker),"text":reply})];
        fit(&mut lines, 0);
        assert!(!lines[0]["text"].as_str().unwrap().contains("@Forge"));
        let excerpt = named(&mut lines, &speaker, &reply, 7_000);
        assert!(excerpt.contains("@Forge"));
        assert_eq!(
            lines,
            vec![json!({"author":author(&speaker),"text":excerpt})]
        );
    }
}
