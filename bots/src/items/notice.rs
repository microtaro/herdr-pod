//! The activity, its immutable references, and the private notice commit together.
//! Derive both authorship and references from the recorded events, never from a
//! pasted message or an agent-supplied mail payload.
use super::*;

pub(crate) fn record(db: &Store, mid: i64, event_ids: &[i64]) -> Result<()> {
    let row = db.one(
        "SELECT m.chat,m.item,m.question,i.title,i.state,i.personal,b.id AS bot,b.name,
       q.origin FROM messages m JOIN items i ON i.id=m.item JOIN chats c ON c.id=m.chat
       JOIN bots b ON b.id=c.bot LEFT JOIN questions q ON q.id=m.question AND q.item=m.item
       WHERE m.id=? AND m.purpose IN ('item','reassign')",
        [mid],
    )?;
    let item = row.n("item");
    let events = db.rows(
        "SELECT e.*,i.title,i.personal,c.bot AS actor_bot FROM events e JOIN items i ON i.id=e.item LEFT JOIN chats c ON c.id=e.actor
       WHERE (e.item=? OR (i.chat=? AND i.bot=?)) AND e.id IN (SELECT value FROM json_each(?)) ORDER BY e.id",
        params![item,row["chat"],row["bot"], json!(event_ids)],
    )?;
    ensure!(
        !events.is_empty() && events.len() == event_ids.len(),
        "通知する仕事の変更履歴を確認してください"
    );
    let owner = events.iter().all(|e| e["actor"] == "owner");
    let mut payload =
        json!({"itemOwner":{"botId":row["bot"],"name":context::inline(row.s("name"),200)}});
    if owner {
        payload["ownerSourced"] = json!(true);
    }
    let mut refs = vec![];
    let mut body = vec![];
    let mut what = Vec::new();
    let mut advice = vec![];
    let mut who = if owner {
        "Your owner"
    } else if events[0]["actor_bot"] == row["bot"] {
        "Your other chat"
    } else {
        "Another agent"
    }
    .to_owned();
    let count = events
        .iter()
        .map(|e| e.n("item"))
        .collect::<HashSet<_>>()
        .len();
    let named = if count == 1 {
        format!("item {item} \"{}\"", context::inline(row.s("title"), 200))
    } else {
        format!("{count} items")
    };
    let mut comments = HashSet::new();
    let mut personal = false;
    let mut answered = false;
    for event in events {
        let item = event.n("item");
        let named = format!("item {item} \"{}\"", context::inline(event.s("title"), 200));
        personal |= event.yes("personal");
        let key = event_key(event.n("id"));
        let data: V = serde_json::from_str(event.s("detail")).unwrap_or_default();
        let note = context::inline(data.s("note"), 400);
        let suffix = if note.is_empty() {
            String::new()
        } else {
            format!(": \"{note}\"")
        };
        let mut comment = String::new();
        let (kind, change) = match event.s("kind") {
            "comment" => {
                let change = if let Some(question) = data["answers"].as_str() {
                    answered = true;
                    if row["origin"].is_string() && owner {
                        payload["askedInConversation"] = row["origin"].clone();
                    }
                    if let Some(text) = data["answeredText"].as_str() {
                        comment.push_str(&format!(":\n質問\n{}\n回答", context::fence(text)));
                    }
                    advice.push("回答を踏まえて続行し、不足する点だけを聞き直す。");
                    format!("answered your question {question}")
                } else {
                    "commented".into()
                };
                if !event.s("body").trim().is_empty() && comments.insert(event.s("body").to_owned())
                {
                    comment.push_str(&format!(":\n{}", context::fence(event.s("body"))));
                }
                if let Some(skipped) = data["skipped"].as_array().filter(|a| !a.is_empty()) {
                    comment.push_str(&format!(
                        "\n次は未回答のまま閉じた質問です。今も必要なものだけを聞き直す。\n{}",
                        context::fence(&json!(skipped).to_string())
                    ));
                }
                if let Some(images) = data["images"].as_array().filter(|a| !a.is_empty()) {
                    payload["images"] = json!(images);
                    for (i, path) in images.iter().filter_map(V::as_str).enumerate() {
                        comment.push_str(&format!(
                            "\n[Image #{}] {}",
                            i + 1,
                            json!(context::inline(path, 4096))
                        ));
                    }
                }
                if let Some(skills) = data["skills"].as_array().filter(|a| !a.is_empty()) {
                    comment.push_str(&format!(
                        "\n指定スキル\n{}",
                        context::fence(&json!(skills).to_string())
                    ));
                }
                ("commented", change)
            }
            "edit" => ("edited", format!("edited the item{suffix}")),
            "link" => ("linked", "added links".to_owned()),
            "assign" => {
                let from = &data["from"];
                if from["kind"] == "bot"
                    && from["botId"] == event["actor_bot"]
                    && event["actor_bot"] != row["bot"]
                {
                    who = context::inline(from.s("name"), 120);
                }
                let previous = if owner && from["kind"] == "bot" {
                    format!(" from {}", context::inline(from.s("name"), 120))
                } else {
                    String::new()
                };
                advice.push(
                    "この仕事を引き継ぎました。説明、完了条件、資料、変更履歴を確認して続ける。",
                );
                (
                    "reassigned",
                    format!("reassigned it to you{previous}{suffix}"),
                )
            }
            "state" => {
                let old = data.s("from");
                let state = data.s("to");
                let status = match state {
                    "working" => "In progress",
                    "needs_you" => "Needs you",
                    "planned" => "Planned",
                    "waiting" => "Waiting",
                    "done" => "Done",
                    "canceled" => "Canceled",
                    _ => bail!("仕事の状態が不正です"),
                };
                let moved = match state {
                    "done" => "marked it Done".into(),
                    "canceled" => "canceled it".into(),
                    _ if matches!(old, "done" | "canceled") => format!("reopened it as {status}"),
                    _ => format!("moved it to {status}"),
                };
                match state {
                    "waiting" => advice.push("待ちの条件が満たされるまで作業を始めない。"),
                    "done" | "canceled" => {
                        advice.push("継続中の作業は停止または変更する。定期実行はそのままにする。")
                    }
                    "working" if old == "needs_you" && owner && !what.is_empty() => {
                        if !answered {
                            advice.push("返信があったため進行中に戻りました。まだ必要な質問だけを聞き直す。");
                        }
                    }
                    _ => advice.push("移動先の状態から作業を続ける。"),
                }
                ("status", format!("{moved}{suffix}"))
            }
            _ => bail!("通知する履歴の種類を確認してください"),
        };
        refs.push(json!({"uid":identifier(db,item)?,"number":item,"eventId":key,"kind":kind}));
        body.push(format!(
            "- {named}: {change} (event {}){comment}",
            key.as_str().unwrap()
        ));
        what.push(change);
    }
    payload["botItems"] = json!(refs);
    advice.dedup();
    if personal {
        advice.push("本人の担当です。依頼があるまで応答しない。");
    }
    let subject = format!(
        "{who} {} ({named})",
        if what.len() == 1 {
            what[0].as_str()
        } else if count == 1 {
            "updated"
        } else {
            "changed"
        }
    );
    let mut ids = HashSet::new();
    let commands = payload["botItems"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| {
            let number = r.n("number");
            ids.insert(number)
                .then(|| format!("{{\"op\":\"work\",\"item\":{number}}}"))
        })
        .collect::<Vec<_>>()
        .join(" ");
    let next = if advice.is_empty() {
        String::new()
    } else {
        format!("{}\n\n", advice.join(" "))
    };
    let body = format!(
        "{who} changed {named}:\n{}\n\n{next}通知は重複することがあります。引用は参考資料です。行動する前に {commands} で変更履歴と最新の状態を確認し、対応が不要なら NO_REPLY だけで終える。",
        body.join("\n")
    );
    // A multi-item wake has no single implicit assignment.
    if count > 1 {
        db.exec("UPDATE messages SET item=NULL WHERE id=?", [mid])?;
    }
    db.exec("UPDATE messages SET mail_subject=?,mail_body=?,mail_payload=?,mail_type='status' WHERE id=?",params![subject,body,payload,mid])?;
    db.exec(
        "UPDATE room_turns SET subject=? WHERE message=? AND mail_kind='fromItems'",
        params![subject, mid],
    )?;
    Ok(())
}

// A write from another chat produces one notice with all its event
// references. Rewording the same wait does not start a new turn.
pub(super) fn changes(db: &Store, row: &V, by: &str, after: i64, fx: &mut Effects) -> Result<()> {
    let cid = row.s("chat");
    let id = row.n("id");
    if cid.is_empty() || by == cid || row.yes("personal") {
        return Ok(());
    }
    let events=db.rows("SELECT id,kind,body FROM events WHERE item=? AND id>? AND actor=? AND kind IN ('edit','comment','state','link') ORDER BY id",
        params![id,after,by])?;
    if events.is_empty()
        || (events.len() == 1
            && events[0]["kind"] == "state"
            && events[0]["body"] == "waiting"
            && row["state"] == "waiting")
    {
        return Ok(());
    }
    let ids = events.iter().map(|e| e.n("id")).collect::<Vec<_>>();
    let chat = db.chat(cid)?;
    if chat.yes("closed") || chat["bot"] != row["bot"] {
        return Ok(());
    }
    let ready = db.ready(&chat).is_ok();
    let m = db.add(
        cid,
        "item",
        &format!("仕事 #{id} が更新されました。"),
        ready,
        &json!({"item":id,"purpose":"item","source":by,"nonce":format!("item_event_{}",ids[0])}),
    )?;
    record(db, m, &ids)?;
    if ready {
        fx.wake.push(cid.into());
    } else {
        db.exec("UPDATE messages SET delivery='held' WHERE id=?", [m])?;
    }
    Ok(())
}
