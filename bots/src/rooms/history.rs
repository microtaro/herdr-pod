use super::*;

// Called inside the owner mutation transaction. Never replay work, tool calls or approvals.
pub(super) fn branch(db: &Store, p: &V, rewind: bool) -> Result<V> {
    let id = p.s("chat");
    let c = db.chat(id)?;
    db.ready(&c)?;
    ensure!(
        matches!(c.s("kind"), "home" | "chat") && c["room"].is_null(),
        "個別の会話を選んでください"
    );
    ensure!(
        !db.has(
            "SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued')",
            [id]
        )? && !db.has(
            "SELECT 1 FROM approvals WHERE chat=? AND state='open'",
            [id]
        )? && !db.has(
            "SELECT 1 FROM questions WHERE origin=? AND canceled=0 AND answer IS NULL",
            [id]
        )?,
        "作業または確認が終わってから操作してください"
    );
    let mid = p.n("id");
    let m = db.one(
        "SELECT * FROM messages WHERE chat=? AND id=? AND delivery IN ('sent','saved')",
        params![id, mid],
    )?;
    ensure!(
        mid > c.n("launch")
            && m["role"] == if rewind { "owner" } else { "agent" }
            && m["item"].is_null()
            && m.s("purpose").is_empty(),
        "現在の会話の発言を選んでください"
    );
    let end = if rewind { mid - 1 } else { mid };
    let bot = db.bot(c.s("bot"))?;
    let config = provider::settings(&c, &bot, &json!({}));
    let title = format!(
        "{} · {}",
        cut(c.s("title"), 360),
        if rewind { "巻き戻し前" } else { "分岐" }
    );
    let copy = db.new_chat(
        &bot,
        &title,
        "chat",
        &json!({"agent":c["agent"],"model":c["model"],"effort":config["effort"],"cwd":c["cwd"]}),
    )?;
    db.exec(
        "UPDATE chats SET launch_arguments=? WHERE id=?",
        params![c["launch_arguments"], copy],
    )?;
    for (name, val) in [
        ("permission", &c["permission_choice"]),
        ("speed", &config["serviceTier"]),
    ] {
        if let Some(value) = val.as_str() {
            db.exec(
                "INSERT INTO settings(name,value) VALUES(?,?)",
                params![format!("chat.{name}/{copy}"), value],
            )?;
        }
    }
    let dest = if rewind { id } else { &copy };
    let history=db.rows("SELECT id,role,body,created,at_turn,reply_to FROM messages WHERE chat=? AND id>? AND id<=? AND role IN ('owner','agent') AND delivery IN ('sent','saved') ORDER BY id",params![id,c.n("launch"),end])?;
    let mut checkpoint = None;
    if c["agent"] == "codex" {
        let boundary = if rewind {
            Some(mid)
        } else {
            m["reply_to"].as_i64()
        };
        if let Some(request) = boundary {
            if let Some(row) = db
                .rows(
                    "SELECT value FROM settings WHERE name='chat.turn/'||?",
                    [request],
                )?
                .first()
            {
                let mut point: V = serde_json::from_str(row.s("value"))?;
                if point["threadId"] == c["session"] && !history.is_empty() {
                    point[if rewind { "beforeTurnId" } else { "lastTurnId" }] =
                        point["turn"].take();
                    checkpoint = Some(point);
                }
            }
        }
    }
    if checkpoint.is_none() {
        ensure!(
            history.iter().map(|r| r.s("body").len()).sum::<usize>() <= 96000,
            "履歴が長すぎます。新しい会話に必要な発言を引用してください"
        );
    }
    if rewind {
        ensure!(
            db.one("SELECT max(id) AS last FROM messages WHERE chat=?", [id])?["last"] == p["last"],
            "新しい発言があります。確認し直してください"
        );
        ensure!(m.s("attachments")=="[]" && !db.has("SELECT 1 FROM messages WHERE chat=? AND id>=? AND (role NOT IN ('owner','agent','tool') OR source IS NOT NULL OR item IS NOT NULL OR question IS NOT NULL OR purpose!='')",params![id,mid])?,"添付や別の仕事が関係する発言は巻き戻せません");
        db.exec(
            "UPDATE messages SET chat=? WHERE chat=? AND id>=?",
            params![copy, id, mid],
        )?;
        db.exec(
            "UPDATE chats SET closed=1,session=? WHERE id=?",
            params![c["session"], copy],
        )?;
        db.exec("UPDATE chats SET session=NULL WHERE id=?", [id])?;
    } else {
        let mut ids = std::collections::HashMap::new();
        for row in &history {
            let new = db.add(
                dest,
                row.s("role"),
                row.s("body"),
                false,
                &json!({"reply_to":ids.get(&row.n("reply_to"))}),
            )?;
            db.exec(
                "UPDATE messages SET created=?,at_turn=? WHERE id=?",
                params![row["created"], row["at_turn"], new],
            )?;
            ids.insert(row.n("id"), new);
        }
    }
    let last = db.one(
        "SELECT coalesce(max(id),0) AS last FROM messages WHERE chat=?",
        [dest],
    )?;
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES('chat.branch/'||?,?)",
        params![
            dest,
            json!({"checkpoint":checkpoint,"end":last["last"]}).to_string()
        ],
    )?;
    Ok(
        json!({"chat":dest,"archive":if rewind{Some(copy)}else{None},"draft":if rewind{m["body"].clone()}else{V::Null}}),
    )
}
