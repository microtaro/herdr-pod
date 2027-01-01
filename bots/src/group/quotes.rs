//! The public question behind a room follow-up. Never quote a private mailbox body.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

fn prefix(s: &str) -> &str {
    // The budget is in UTF-16 code units. Keep combining marks, skin tones,
    // emoji sequences joined with ZWJ, and flag pairs with their base.
    static MARK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\p{Mark}\p{Grapheme_Extend}\x{1f3fb}-\x{1f3ff}]").unwrap());
    let mut used = 0;
    let mut start = 0;
    let mut join = false;
    let mut flag = false;
    for (i, c) in s.char_indices() {
        let regional = ('\u{1f1e6}'..='\u{1f1ff}').contains(&c);
        if !join
            && c != '\u{200d}'
            && !(regional && flag)
            && (c.is_ascii() || !MARK.is_match(&s[i..]))
        {
            start = i;
        }
        join = c == '\u{200d}';
        flag = regional && !flag;
        used += c.len_utf16();
        if used > 500 {
            return &s[..start];
        }
    }
    s
}

fn words(s: &str, images: usize) -> String {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?sm)<!--.*?(?:-->|\z)|^ {0,3}(?:`{3,}|~{3,})[^\n]*|`+[^`\n]+`+|^ {0,3}(?:(?:#{1,6}|[-*+]|\d{1,9}[.)])[ \t]+|>+[ \t]*)|\[Image #([0-9]+)\]|!?\[([^]\n]*)\]\([^)\n]*\)|\*\*([^*\n]+)\*\*|__([^_\n]+)__|~~([^~\n]+)~~"
    ).unwrap()
    });
    let plain = TOKENS.replace_all(s, |cap: &regex::Captures<'_>| {
        let a = &cap[0];
        if let Some(n) = cap.get(1) {
            if !(1..=images).contains(&n.as_str().parse::<usize>().unwrap_or(0)) {
                return a.to_owned();
            }
        } else if let Some(inner) = cap.iter().skip(2).flatten().next() {
            return inner.as_str().to_owned();
        } else if a.starts_with('`') && !a.starts_with("```") {
            return a.trim_matches('`').to_owned();
        }
        " ".to_owned()
    });
    let plain = plain
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let unescaped = plain.replace("&nbsp;", " ");
    let text = if unescaped.trim().is_empty() {
        &plain
    } else {
        &unescaped
    };
    prefix(&text.split_whitespace().collect::<Vec<_>>().join(" ")).to_owned()
}

pub(super) fn owner(text: &str, files: &[String]) -> String {
    let quote = words(text, files.len());
    if !quote.is_empty() {
        return quote;
    }
    let without = files.iter().enumerate().fold(text.to_owned(), |s, (i, _)| {
        s.replace(&format!("[Image #{}]", i + 1), "")
    });
    if !without.trim().is_empty() {
        return String::new();
    }
    match files {
        [] => String::new(),
        [file] => words(
            Path::new(file)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(file),
            0,
        ),
        _ => format!("{} images", files.len()),
    }
}

pub(super) fn desktop_source(db: &Store, room: &str, turn: i64, request: &V) -> Result<V> {
    if let Some(operation) = request["from"]["operationId"].as_str() {
        // The originating operation is only a locator. Use its visible answer
        // row and the public excerpt already saved at the time of the mention.
        let answer = db.rows(
            "SELECT a.id FROM messages source JOIN chats seat ON seat.id=source.chat
             JOIN messages a ON a.reply_to=source.id AND a.chat=source.chat AND a.role='agent'
             WHERE seat.room=? AND source.operation=? AND EXISTS(
                SELECT 1 FROM room_order o WHERE o.room=seat.room
                AND o.post=CASE WHEN source.role='copy' THEN source.root ELSE source.id END
             ) ORDER BY a.id LIMIT 1",
            params![room,operation],
        )?.pop();
        return Ok(answer.map_or(V::Null, |answer| json!({
            "id":answer["id"],"text":request["text"],"name":request["from"]["name"]
        })));
    }
    let root = db.rows(
        "SELECT l.id,l.text,l.attachments FROM messages origin JOIN chats seat ON seat.id=origin.chat
         JOIN room_lines l ON l.id=coalesce(origin.root,origin.id) JOIN chats c ON c.id=l.chat
         WHERE c.room=? AND seat.room=c.room AND origin.id=? AND l.role='owner' AND l.mail_kind IS NULL
         AND coalesce(l.nonce,CAST(l.id AS TEXT))=?",
        params![room,turn,request["id"]],
    )?.pop();
    let Some(root) = root else { return Ok(V::Null); };
    let images: Vec<String> = serde_json::from_str(root.s("attachments"))?;
    Ok(json!({"id":root["id"],"text":owner(root.s("text"), &images)}))
}

pub(crate) fn reserve(db: &Store, mid: i64, reply: Option<&str>) -> Result<()> {
    // Only use a public post from this same room. A private request, even
    // if the sender and recipient are both members, is not public text.
    let Some(row) = db
        .rows(
            "SELECT l.request_id,l.role,l.speaker_id,l.speaker_name,l.source_operation,
            parent.role AS src,rt.serves,root.role AS first_role,root.text,root.attachments,
            root.mail_kind
        FROM room_lines l JOIN chats here ON here.id=l.chat
        JOIN room_lines root ON root.id=l.root
        JOIN chats there ON there.id=root.chat AND there.room=here.room
        JOIN messages m ON m.id=l.id
        LEFT JOIN messages parent ON parent.id=m.reply_to AND parent.root=root.id
           AND parent.chat IN (SELECT id FROM chats WHERE room=here.room)
        LEFT JOIN room_turns rt ON rt.message=parent.id
        WHERE l.id=? AND l.mail_kind IS NULL",
            [mid],
        )?
        .pop()
    else {
        return Ok(());
    };
    let mut serves = json!({"id":row["request_id"]});
    if let Some(text) = reply {
        serves["text"] = json!(words(text, 0));
        serves["from"] = json!({"id":row["speaker_id"],"name":row["speaker_name"],"operationId":row["source_operation"]});
    } else if matches!(row.s("role"), "notice" | "peer" | "woken") {
        if let Some(s) = row["serves"].as_str() {
            serves = serde_json::from_str(s)?;
        } else if matches!(row.s("src"), "owner" | "copy")
            && row["first_role"] == "owner"
            && row["mail_kind"].is_null()
        {
            let files: Vec<String> = serde_json::from_str(row.s("attachments"))?;
            let text = owner(row.s("text"), &files);
            if !text.is_empty() {
                serves["text"] = json!(text)
            }
        }
    }
    db.exec(
        "UPDATE room_turns SET serves=coalesce(serves,?) WHERE message=?",
        params![serves, mid],
    )?;
    Ok(())
}

#[test]
fn room_quotes() {
    for (s, want) in [
        (
            "@juno Compare:\n\n1. price\n2. `taste`",
            "@juno Compare: price taste",
        ),
        ("&nbsp; <!-- private -->", "&nbsp;"),
        ("<!-- note -->", ""),
        (" ", ""),
        ("[仕様](./guide.md) の **改訂**", "仕様 の 改訂"),
        ("`[Image #1]`", "[Image #1]"),
    ] {
        assert_eq!(owner(s, &[]), want);
    }
    assert_eq!(
        owner("[Image #1]", &["/folder/menu.png".to_owned()]),
        "menu.png"
    );
    assert_eq!(owner(&"a".repeat(900), &[]), "a".repeat(500));
    for (prefix, tail) in [(498, "👨‍👩‍👧‍👦"), (499, "か\u{3099}"), (498, "🇯🇵"), (498, "👋🏽")]
    {
        let head = "a".repeat(prefix);
        assert_eq!(owner(&format!("{head}{tail}"), &[]), head);
    }
}
