//! Saved details belong to one session and operation. Rejoining or renaming
//! a bot never grants a new seat the old seat's pending work.
use super::*;

// The operation id identifies a seat's delivery. A provider's request id
// belongs to its connection and cannot be used to replay an operation.
fn fingerprint(room: &str, m: &V, immediate: bool) -> String {
    store::hash(&json!([
        room, m["chat"], m["operation"], m["root"], m["role"], m["body"],
        m["attachments"], m["compact"], immediate
    ]).to_string())
}

// Read the mode that actually reached admission, even when a restart or
// changed follow-up preference would now choose the other one. The outcome
// stays on this exact message and its timings, including failure or unknown.
pub(crate) fn delivery_mode(db: &Store, room: &str, m: &V, immediate: bool) -> Result<Option<bool>> {
    let Some(saved) = db.rows(
        "SELECT result FROM receipts WHERE msg=? AND key='group.delivery'", [m.n("id")],
    )?.pop() else {
        return Ok(None);
    };
    for mode in [immediate, !immediate] {
        if saved["result"] == fingerprint(room, m, mode) {
            return Ok(Some(mode));
        }
    }
    bail!("グループの配信記録と操作が一致しません")
}

// Commit the receipt together with the queue claim or steer reservation,
// before writing any input to the provider.
pub(crate) fn admit_delivery(db: &Store, room: &str, m: &V, immediate: bool) -> Result<()> {
    db.exec(
        "INSERT INTO receipts(msg,key,result) VALUES(?,'group.delivery',?)",
        params![m["id"],fingerprint(room, m, immediate)],
    )?;
    Ok(())
}

pub(crate) fn replay_post(db: &Store, room: &str, post: i64, immediate: bool) -> Result<V> {
    for m in db.rows("SELECT * FROM messages WHERE root=? AND role IN ('owner','copy')
        AND operation IS NOT NULL", [post])? {
        // An unclaimed post can still be waiting for its seat. Returning it
        // neither changes the mode nor queues another wake.
        delivery_mode(db, room, &m, immediate)?;
    }
    posted(db, post)
}

pub(crate) fn attachments(db: &Store, room: &str, post: i64, p: &V) -> Result<()> {
    let mut paths = std::collections::BTreeSet::new();
    for file in p["attachments"].as_array().into_iter().flatten() {
        paths.insert(PathBuf::from(
            file.as_str().context("添付先を確認してください")?,
        ));
    }
    // A pasted reference to an existing upload also needs a claim. Never
    // accept arbitrary local paths or follow a link when resolving a name.
    let folder = db.root.join("attachments");
    let prefix = folder.to_string_lossy();
    for (_, suffix) in p
        .s("body")
        .match_indices(prefix.as_ref())
        .map(|(i, s)| (i, &p.s("body")[i + s.len()..]))
    {
        let Some(rest) = suffix.strip_prefix(std::path::MAIN_SEPARATOR) else {
            continue;
        };
        let name = rest
            .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '.')
            .next()
            .unwrap_or("");
        let Some((hash, _)) = name.split_once('.') else {
            continue;
        };
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let path = folder.join(name);
        if !paths.contains(&path) {
            ensure!(paths.len() < 64, "本文内の添付が多すぎます");
            files::verify_group(db, &path)?;
            paths.insert(path);
        }
    }
    for path in paths {
        ensure!(
            db.exec(
                "INSERT INTO room_attachments(post,chat,path)
            SELECT ?,id,? FROM chats WHERE room=? AND kind='group' AND closed=0",
                params![post, path, room]
            )? > 0,
            "画像を保管する席がありません"
        );
    }
    Ok(())
}

pub(crate) fn freeze(db: &Store, chat: &str) -> Result<()> {
    for row in db.rows(
        "SELECT m.id,m.operation FROM messages m WHERE m.chat=? AND m.operation IS NOT NULL
        AND NOT EXISTS(SELECT 1 FROM room_archives a WHERE a.message=m.id) ORDER BY m.id",
        [chat],
    )? {
        let id = row.n("id");
        let rows=db.rows("SELECT m.*,coalesce(b.name,c.former_name) AS name FROM messages m JOIN chats c ON c.id=m.chat
            LEFT JOIN bots b ON b.id=c.bot WHERE m.chat=? AND (m.id=?2 OR m.reply_to=?2) ORDER BY m.id",
            params![chat,id])?;
        let mut turn = posted_turns(db, id, false, None)?
            .into_iter()
            .find(|m| m["id"] == id)
            .context("退席する担当の履歴が見つかりません")?;
        turn["revoked"] = json!(true);
        db.exec(
            "INSERT INTO room_archives(message,operation,chat,rows,turn) VALUES(?,?,?,?,?)",
            params![id, row["operation"], chat, json!(rows), turn],
        )?;
    }
    Ok(())
}

pub(crate) fn append_answer(db: &Store, seat: &V, request: &V, body: &str) -> Result<()> {
    if seat["room"].is_null() || body.trim().is_empty() {
        return Ok(());
    }
    db.exec("UPDATE room_turns SET peer_answer=CASE WHEN peer_answer IS NULL THEN ?1
        ELSE peer_answer||char(10)||char(10)||?1 END
        WHERE message=(SELECT m.id FROM messages m JOIN chats c ON c.id=m.chat
            JOIN chats recipient ON recipient.id=?2 AND recipient.room=c.room
            WHERE m.chat=?3 AND c.closed=0 AND c.room=?4 AND m.operation IS NOT NULL AND m.delivery='running'
            ORDER BY m.id LIMIT 1)",params![body,request["source"],seat["id"],seat["room"]])?;
    Ok(())
}

pub(crate) fn distinct_answer(words: &str, answer: &str) -> bool {
    let answer = answer.trim();
    !answer.is_empty()
        && !words.match_indices(answer).any(|(at, _)| {
            !words[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
                && !words[at + answer.len()..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphanumeric)
        })
}

pub(crate) fn merged(words: &str, answer: &str) -> String {
    if !distinct_answer(words, answer) {
        words.into()
    } else if words.is_empty() {
        answer.into()
    } else {
        format!("{words}\n\n{answer}")
    }
}

// A delivery's operation and its public posting position are independent.
// Record the end before changing placement so a retry cannot move it twice.
pub(crate) fn reserve(db: &Store, c: &V, m: &V, lost: bool) -> Result<()> {
    db.exec(
        "INSERT INTO room_completions(room,chat,message,operation,after_sequence,ended)
        SELECT c.room,c.id,m.id,m.operation,CASE WHEN ?1 THEN
            (SELECT coalesce(max(sequence),0) FROM room_order WHERE room=c.room)
            ELSE (SELECT last FROM room_last_sequence WHERE room=c.room) END,coalesce(m.finished,?2)
        FROM messages m JOIN chats c ON c.id=m.chat JOIN rooms r ON r.id=c.room
        WHERE m.id=?3 AND m.chat=?4 AND c.room=?5 AND c.closed=0 AND r.archived=0
        AND m.operation IS NOT NULL AND m.operation=?6
        ON CONFLICT(message) DO NOTHING",
        params![lost, now(), m["id"], c["id"], c["room"], m["operation"]],
    )?;
    Ok(())
}

pub(crate) fn settle(db: &Store, c: &V, m: &V) -> Result<()> {
    db.exec("UPDATE room_completions SET settled=1 WHERE message=? AND chat=? AND room=? AND operation=?",
        params![m["id"],c["id"],c["room"],m["operation"]])?;
    Ok(())
}

// Ends committed with their projection do not require a second write. On
// startup retain a seat's readable observations while retrying its group.
type Observations = std::collections::BTreeMap<String, Vec<V>>;

fn inspect(db: &Store, group: &str, seen: &mut Observations) -> Result<bool> {
    let mut incomplete = false;
    let seats = db.rows(
        "SELECT c.id,c.room FROM chats c JOIN rooms r ON r.id=c.room
        JOIN rooms g ON g.id=coalesce(r.main,r.id) WHERE g.id=? AND c.closed=0 AND c.kind='group'
        AND r.archived=0 AND g.archived=0 AND nullif(g.home,'') IS NOT NULL",
        [group],
    )?;
    for seat in seats {
        let rows=db.rows("WITH recent AS (SELECT id FROM messages WHERE chat=?1 AND operation IS NOT NULL
                ORDER BY id DESC LIMIT 6)
            SELECT m.id,m.chat,m.operation,m.finished,m.root,m.role,m.purpose,m.item,m.depth,?2 AS room,
                (SELECT body FROM messages a WHERE a.chat=m.chat AND a.reply_to=m.id AND a.role='agent'
                    ORDER BY a.id DESC LIMIT 1) AS answer
            FROM messages m LEFT JOIN room_turns t ON t.message=m.id
            LEFT JOIN room_completions e ON e.message=m.id
            WHERE m.chat=?1 AND m.delivery='sent' AND m.operation IS NOT NULL AND m.error='' AND m.manual_stop=0
            AND (e.settled=0 OR (e.message IS NULL AND m.id IN recent AND t.message IS NOT NULL
              AND t.reply IS NULL AND t.continued_by IS NULL AND
              (CASE WHEN m.role='copy' THEN m.root ELSE m.id END) IN
                (SELECT post FROM room_order WHERE room=?2 ORDER BY sequence DESC LIMIT 40)))
            AND EXISTS(SELECT 1 FROM messages a WHERE a.chat=m.chat AND a.reply_to=m.id AND a.role='agent')",
            params![seat["id"],seat["room"]]);
        match rows {
            Ok(rows) => {
                seen.insert(seat.s("id").to_owned(), rows);
            }
            Err(error) => {
                incomplete = true;
                eprintln!("グループの返信を読めません。{error:#}");
            }
        }
    }
    Ok(incomplete)
}

fn apply(db: &Store, seen: &Observations, fx: &mut Effects) -> Result<usize> {
    let mut ordered: Vec<_> = seen.values().flatten().collect();
    ordered.sort_by_key(|m| (m.n("finished"), m.n("id")));
    let mut count = 0;
    for observed in ordered {
        let Some(m)=db.rows("SELECT m.* FROM messages m JOIN chats c ON c.id=m.chat
            LEFT JOIN room_completions e ON e.message=m.id
            WHERE m.id=? AND m.chat=? AND c.room=? AND c.closed=0 AND m.operation=? AND m.finished IS ?
            AND m.delivery='sent' AND m.manual_stop=0 AND m.error='' AND coalesce(e.settled,0)=0
            AND EXISTS(SELECT 1 FROM messages a WHERE a.chat=m.chat AND a.reply_to=m.id AND a.role='agent'
                AND a.body=? AND a.id=(SELECT max(id) FROM messages WHERE chat=m.chat AND reply_to=m.id AND role='agent'))",
            params![observed["id"],observed["chat"],observed["room"],observed["operation"],observed["finished"],observed["answer"]])?.pop()
            else{continue};
        let c = db.chat(m.s("chat"))?;
        if rooms::home_recovery::waiting(db, &c)? || !rooms::active_group_room(db, c.s("room"))? {
            continue;
        }
        if rooms::active(db, &c, m.n("root"))? && !silence::silent(observed.s("answer")) {
            reserve(db, &c, &m, true)?;
            rooms::finish_public(db, &c, &m, observed.s("answer"), fx)?;
            count += 1;
        }
        db.exec(
            "DELETE FROM room_completions WHERE message=? AND operation=? AND settled=0",
            params![m["id"], m["operation"]],
        )?;
    }
    Ok(count)
}

fn candidates(db: &Store) -> Result<Vec<V>> {
    db.rows("SELECT id FROM rooms WHERE archived=0 AND main IS NULL AND nullif(home,'') IS NOT NULL
       AND (EXISTS(SELECT 1 FROM room_completions e JOIN rooms r ON r.id=e.room WHERE e.settled=0 AND coalesce(r.main,r.id)=rooms.id)
         OR EXISTS(SELECT 1 FROM chats c JOIN rooms r ON r.id=c.room JOIN messages m ON m.chat=c.id
           WHERE coalesce(r.main,r.id)=rooms.id AND c.closed=0 AND m.delivery='sent' AND m.operation IS NOT NULL))",[])
}

#[cfg(test)]
pub(crate) fn recover(db: &Store, fx: &mut Effects) -> Result<()> {
    for group in candidates(db)? {
        let mut seen = Observations::new();
        inspect(db, group.s("id"), &mut seen)?;
        apply(db, &seen, fx)?;
    }
    woken::restore(db,None,fx)?;
    Ok(())
}

pub(crate) fn restore(db: &Store, writes: &runtime::GroupWrites, fx: &mut Effects) -> Result<bool> {
    let mut delayed = vec![];
    let mut pending = false;
    let save = |seen: &Observations, fx: &mut Effects| -> Result<()> {
        if seen.values().all(Vec::is_empty) {
            return Ok(());
        }
        let count = runtime::delivery_transaction(db, Some(writes), fx, |stage| {
            ensure!(writes.owns_database(), "保存先が変更されました");
            apply(db, seen, stage)
        })?;
        if count > 0 {
            db.signal()?;
        }
        Ok(())
    };
    for group in candidates(db)? {
        let mut seen = Observations::new();
        if inspect(db, group.s("id"), &mut seen)? {
            delayed.push((group, seen));
        } else if let Err(error) = save(&seen, fx) {
            pending = true;
            eprintln!("グループの返信を復元できません。{error:#}");
        }
    }
    if !delayed.is_empty() && writes.wait_for_recovery(2) {
        for (group, mut seen) in delayed {
            pending |= inspect(db, group.s("id"), &mut seen)?;
            if let Err(error) = save(&seen, fx) {
                pending = true;
                eprintln!("グループの返信を復元できません。{error:#}");
            }
        }
    }
    pending |= woken::restore(db,Some(writes),fx)?;
    Ok(pending)
}
