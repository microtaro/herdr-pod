use super::*;

pub(crate) fn replay(db: &Store, p: &V) -> Result<Option<V>> {
    if p["operationId"].is_null() {
        return Ok(None);
    }
    let op = p.field("operationId", 128)?;
    let Some(row) = db
        .rows(
            "SELECT request,result FROM queue_requests WHERE chat=? AND operation=?",
            params![p["chat"], op],
        )?
        .pop()
    else {
        return Ok(None);
    };
    ensure!(
        row["request"] == hash(&p.to_string()),
        "この操作番号は別の依頼で使用済みです"
    );
    let mut value: V = serde_json::from_str(row.s("result"))?;
    if p["action"] == "interrupt"
        && let Some(row) = db
            .rows(
                "SELECT state FROM queue_live_turns WHERE message=? AND generation=?",
                params![p["turn"], p["generation"]],
            )?
            .pop()
    {
        value["status"] = row["state"].clone();
        match row.s("state") {
            "confirmed" => value["cancelled"] = json!(true),
            "rejected" => value["cancelled"] = json!(false),
            _ => {}
        }
    }
    if p["action"] == "resume" {
        value["resumed"] = json!(false);
    }
    value["replayed"] = json!(true);
    Ok(Some(value))
}
pub(crate) fn save(db: &Store, p: &V, value: V) -> Result<V> {
    if p["operationId"].is_string() {
        db.exec(
            "INSERT INTO queue_requests(chat,operation,request,result) VALUES(?,?,?,?)",
            params![p["chat"], p["operationId"], hash(&p.to_string()), value],
        )?;
    }
    Ok(value)
}

fn expired(db: &Store, p: &V) -> Result<bool> {
    Ok(!db.has(
        "SELECT 1 FROM queue_edits WHERE chat=? AND owner=? AND edit=? AND message=? AND expires>?",
        params![p["chat"], p["editor"], p["editId"], p["id"], now()],
    )?)
}
fn release(db: &Store, p: &V) -> Result<()> {
    db.exec(
        "DELETE FROM queue_edits WHERE chat=? AND owner=? AND edit=? AND message=?",
        params![p["chat"], p["editor"], p["editId"], p["id"]],
    )?;
    Ok(())
}
fn edit(db: &Store, c: &V, p: &V, card: &V) -> Result<V> {
    let id = p.n("id");
    let chat = p.s("chat");
    if !card.yes("editable") {
        return Ok(json!({"status":"not-editable"}));
    }
    let same = p["fingerprint"] == card["fingerprint"];
    if p["action"] == "edit" && p["body"] == card["body"] {
        release(db, p)?;
        return Ok(json!({"status":"unchanged","fingerprint":card["fingerprint"]}));
    }
    if !same && p["fingerprint"].is_string() {
        return Ok(json!({"status":"changed"}));
    }
    if p["action"] != "edit" || !p["editId"].is_null() || !p["fingerprint"].is_null() {
        p.field("editId", 128)?;
        p.field("editor", 128)?;
        ensure!(same, "本文の版を確認してください");
        db.exec("DELETE FROM queue_edits WHERE expires<=?", [now()])?;
        let expiry = now() + 120_000;
        let active = !expired(db, p)?;
        if p["action"] == "holdEdit" {
            db.exec(
                "INSERT INTO queue_edits(chat,owner,edit,message,expires) VALUES(?,?,?,?,?)
                ON CONFLICT(chat,owner,edit) DO NOTHING",
                params![chat, p["editor"], p["editId"], id, expiry],
            )?;
            let Some(lease) = db.rows(
                "SELECT expires FROM queue_edits WHERE chat=? AND owner=? AND edit=? AND message=?",
                params![chat, p["editor"], p["editId"], id],
            )?.pop() else { return Ok(json!({"status":"changed"})); };
            return Ok(json!({"status":"held","expires":lease["expires"]}));
        }
        if !active {
            return Ok(json!({"status":"expired"}));
        }
        if p["action"] == "renewEdit" {
            db.exec("UPDATE queue_edits SET expires=max(expires,?) WHERE chat=? AND owner=? AND edit=? AND message=?",
                params![expiry,chat,p["editor"],p["editId"],id])?;
            return Ok(json!({"status":"held","expires":expiry}));
        }
    }
    if !same {
        ensure!(
            p["expected"] == card["body"],
            "送信待ちの内容が更新されました"
        )
    }
    let files = card["attachments"]
        .as_array()
        .context("添付を確認してください")?;
    let text = if p["body"] == "" && !files.is_empty() {
        ""
    } else {
        p.field("body", 32_000)?
    };
    if matches!(c.s("agent"),"claude"|"codex") || card["groupAgent"] == "claude" || !card["interactionMode"].is_null() {
        provider::claude_mode::check_edit(c.s("agent"),text)?;
    }
    if let Some(agent) = card["agent"].as_str() {
        agent::available(
            db,
            c,
            &db.bot(c.s("bot"))?,
            agent,
            text.trim_start().starts_with('/'),
        )?;
    }
    let mut skills = V::Null;
    if card["skills"].is_array() {
        skills=chat_skills::retained(text,&card["skills"],&["$","/"])?;
        context::input::save(db,chat,id,&json!({"skills":skills}))?;
    }
    capacity(db, chat, true, id, text, &card["attachments"], &skills)?;
    verify_images(db, files)?;
    db.exec("UPDATE messages SET body=? WHERE id=?", params![text, id])?;
    Ok(json!({"status":"updated","fingerprint":fingerprint_with_skills(chat,text,&card["attachments"],&skills)}))
}

fn withdraw(db: &Store, card: &V, combined: Option<i64>) -> Result<()> {
    let id = card.n("id");
    if card["role"] == "automation" {
        ensure!(db.exec("UPDATE messages SET delivery='canceled',error='実行を取り消しました',finished=? WHERE id=? AND delivery='queued' AND role='automation'",
            params![now(),id])?==1,"実行状態が変わりました");
        look::defer(db,id)?;
        db.exec("UPDATE executions SET status='canceled',canceled_at=? WHERE message=? AND status IS NULL",params![now(),id])?;
    } else {
        db.exec("INSERT INTO queue_withdrawals(message,chat,nonce,original_hash,combined,origin_chat,queued,interaction_mode,interaction_receipt)
            SELECT id,chat,nonce,coalesce(q.original_hash,?1),?2,q.origin_chat,q.admission IS 'queued',m.interaction_mode,m.interaction_receipt FROM messages m LEFT JOIN queue_cards q ON q.message=m.id WHERE m.id=?3",
            params![card["fingerprint"],combined,id])?;
        ensure!(
            db.exec("DELETE FROM messages WHERE id=?", [id])? == 1,
            "送信待ちの内容が更新されました"
        );
    }
    Ok(())
}
fn move_card(db: &Store, p: &V, cards: &[V]) -> Result<V> {
    let movable: Vec<_> = cards.iter().filter(|r| r.yes("movable")).collect();
    let mut order: Vec<_> = movable.iter().map(|r| r.n("id")).collect();
    let id = p.n("id");
    let i = order
        .iter()
        .position(|&v| v == id)
        .context("移動できません")?;
    order.remove(i);
    let to = match p.s("action") {
        "up" => i.saturating_sub(1),
        "down" => (i + 1).min(order.len()),
        "move" => {
            let after = p.get("afterMessageId").is_some();
            let anchor = if after {
                &p["afterMessageId"]
            } else {
                &p["beforeMessageId"]
            };
            if *anchor == id {
                return Ok(json!({"status":"unchanged"}));
            }
            if anchor.is_null() {
                order.len()
            } else if let Some(j) = order.iter().position(|k| anchor.as_i64() == Some(*k)) {
                j + usize::from(after)
            } else {
                return Ok(json!({"status":"stale"}));
            }
        }
        _ => 0,
    };
    if to == i {
        return Ok(json!({"status":"unchanged"}));
    }
    order.insert(to, id);
    for (row, num) in movable.iter().zip(order) {
        if row.n("id") != num {
            db.exec(
                "UPDATE messages SET queue_pos=? WHERE id=?",
                params![row["position"], num],
            )?;
        }
    }
    Ok(json!({"status":"moved"}))
}
fn batch(db: &Store, c: &V, p: &V, s: &V, fx: &mut Effects) -> Result<V> {
    let cards = s["cards"].as_array().unwrap();
    ensure!(
        s.yes("batch")
            && p["ids"] == json!(cards.iter().map(|r| r.n("id")).collect::<Vec<_>>())
            && p["turn"] == s["turn"]
            && p["liveTurnId"] == s["liveTurnId"]
            && p["generation"] == s["generation"]
            && p["version"] == s["version"],
        "一括送信の順番または実行状態が変わりました"
    );
    let operation = p.field("operationId", 128)?;
    let mut messages = vec![];
    for (index, rows) in cards
        .chunk_by(|l, r| l["groupAgent"] == r["groupAgent"])
        .enumerate()
    {
        let nonce = if index == 0 {
            format!("batch/{operation}")
        } else {
            format!("batch/{operation}:split:{index}")
        };
        let id = combine(db, c, rows, &nonce, s["turn"].is_i64())?;
        if let Some(previous) = messages.last() {
            db.exec("UPDATE queue_cards SET paused='split',predecessor=?,admission='queued',revision=revision+1 WHERE message=?",
                params![previous,id])?;
        }
        messages.push(id);
    }
    fx.wake.push(c.s("id").to_owned());
    Ok(
        json!({"status":"accepted","message":messages[0],"messages":messages,"submissionId":operation,"turn":s["turn"]}),
    )
}
fn combine(db: &Store, c: &V, cards: &[V], nonce: &str, steer: bool) -> Result<i64> {
    let first = &cards[0];
    if cards.len() == 1 {
        verify_images(db, first["attachments"].as_array().unwrap())?;
        let id = first.n("id");
        if first.yes("returned") {
            db.exec("UPDATE messages SET delivery='queued',manual_stop=0,error='',finished=NULL,purpose='retry' WHERE id=?",[id])?;
        }
        released(db, id)?;
        db.exec("UPDATE messages SET steer=0 WHERE id=?", [id])?;
        return Ok(id);
    }
    let mut files = vec![];
    let mut parts = vec![];
    let image = regex::Regex::new(r"\[Image #([0-9]+)\]")?;
    for (index, card) in cards.iter().enumerate() {
        let paths = card["attachments"].as_array().unwrap();
        let part = image.replace_all(card.s("body"), |m: &regex::Captures<'_>| {
            if let Ok(n) = m[1].parse::<usize>()
                && (1..=paths.len()).contains(&n)
            {
                format!("[Image #{}]", n + files.len())
            } else {
                m[0].to_string()
            }
        });
        parts.push(format!("Queued {}\n\n{part}", index + 1));
        files.extend_from_slice(paths);
    }
    verify_images(db, &files)?;
    let text = parts.join("\n\n---\n\n");
    let picks=cards.iter().flat_map(|m|m["skills"].as_array().into_iter().flatten().cloned()).collect();
    let skills=chat_skills::retained(&text,&V::Array(picks),&["$","/"])?;
    ensure!(
        json!([text, files, skills]).to_string().len() <= 256 * 1024,
        "一括送信の本文が大きすぎます"
    );
    let chat = c.s("id");
    let mut params =
        json!({"batch":true,"body":text,"attachments":files,"skills":skills,"steer":steer,"nonce":nonce});
    if cards.iter().any(|m| m["agent"].is_string()) {
        params["targetAgent"] = first["groupAgent"].clone();
    }
    let ids = cards.iter().map(|r| r.n("id")).collect::<Vec<_>>();
    for row in cards {
        withdraw(db, row, None)?
    }
    let id = db.add(chat, "owner", &text, true, &params)?;
    chat_skills::save(db,chat,id,&skills)?;
    db.exec("UPDATE queue_withdrawals SET combined=? WHERE chat=? AND message IN (SELECT value FROM json_each(?))",
        params![id,chat,ids])?;
    record(db, c, &params, id)?;
    db.exec(
        "UPDATE messages SET queue_pos=?,steer=? WHERE id=?",
        params![first["position"], if steer { 3 } else { 0 }, id],
    )?;
    Ok(id)
}
fn change_one(db: &Store, c: &V, p: &V, s: &V, fx: &mut Effects) -> Result<V> {
    let chat = c.s("id");
    let id = p.n("id");
    let cards = s["cards"].as_array().unwrap();
    if p["action"] == "send" {
        ensure!(!s.yes("asking"), "質問に回答してから送信してください");
    }
    if p["action"] == "interrupt" {
        p.field("operationId", 128)?;
        use provider::turn_interrupt::{self, ChildTurn};
        ensure!(s["turn"] == p["turn"] && p["generation"] == s["generation"]
            && s["liveTurnId"].is_string() && p["liveTurnId"] == s["liveTurnId"],
            "turnNotRunning: この応答は終了しました");
        let mut result = turn_interrupt::interrupt(
            Some(ChildTurn {
                session: c.s("session"),
                fence: s.s("generation"),
                ready: s.yes("interruptible") || s.yes("stopping"),
                closing: c.yes("closed"),
            }),
            turn_interrupt::supports(matches!(c.s("agent"), "codex" | "claude"), None),
            p["liveTurnId"].as_str(),
            || None,
            || s["liveTurnId"].as_str(),
            (s["interruptState"] == "confirmed").then(|| s.s("liveTurnId")),
            |session, turn, fence| {
                if !s.yes("stopping") {
                    ensure!(db.exec("UPDATE queue_live_turns SET state='pending' WHERE message=?
                        AND generation=? AND thread=? AND turn=? AND state='ready'",
                        params![p["turn"],fence,session,turn])? == 1,
                        "中断対象が変わりました");
                }
                Ok(json!({"turnId":turn}))
            },
        )?;
        ensure!(result["refusal"].is_null(),
            "この応答を中断できません。質問や送信中の発言を確認してください");
        result["turn"] = s["turn"].clone();
        result["generation"] = s["generation"].clone();
        result["status"] = json!(if s.yes("stopping") {s.s("interruptState")} else {"pending"});
        return Ok(result);
    }
    if p["action"] == "sendAll" {
        return batch(db, c, p, s, fx);
    }
    if p["action"] == "resume" {
        ensure!(
            !limit_held(c),
            "usageLimitReached: 使用量上限の解除を待っています"
        );
        ensure!(
            s.yes("permissions"),
            "受付時の権限に戻してから再開してください"
        );
        let resumed = resume(db, chat)?;
        if resumed {
            fx.wake.push(chat.to_string())
        }
        return Ok(json!({"resumed":resumed}));
    }
    let Some(card) = cards.iter().find(|r| r.n("id") == id) else {
        let delivered=db.has("SELECT 1 FROM messages WHERE chat=? AND id=? AND delivery IN ('running','sent') AND role IN ('owner','automation')",params![chat,id])?;
        let withdrawn = db.has(
            "SELECT 1 FROM queue_withdrawals WHERE chat=? AND message=?
          UNION ALL SELECT 1 FROM messages WHERE chat=? AND id=? AND delivery='canceled'",
            params![chat, id, chat, id],
        )?;
        if p["action"] == "send" && delivered {
            let orig = db.one(
                "SELECT body,attachments,card FROM messages WHERE chat=? AND id=?",
                params![chat, id],
            )?;
            ensure!(
                p["fingerprint"]
                    == fingerprint_with_skills(
                        chat,
                        orig.s("body"),
                        &serde_json::from_str(orig.s("attachments"))?,&chat_skills::saved(&orig)
                    ),
                "本文が変更されました"
            );
            return Ok(json!({"status":"dispatched","message":id}));
        }
        ensure!(p["action"] != "send", "送信待ちの発言がありません");
        return Ok(
            json!({"status":"gone","deleted":false,"disposition":if delivered{"dispatched"}else if withdrawn{"withdrawn"}else{"missing"}}),
        );
    };
    if matches!(p.s("action"), "edit" | "holdEdit" | "renewEdit") {
        ensure!(!card.yes("goal"), "現在の目標を確認してください");
        return edit(db, c, p, card);
    }
    ensure!(
        if p["fingerprint"].is_null() {
            p["expected"] == card["body"]
        } else {
            p["fingerprint"] == card["fingerprint"]
        },
        "送信待ちの内容が更新されました"
    );
    if p["action"] == "cancel" {
        ensure!(card.yes("clearable"), "送信中です");
        withdraw(db, card, None)?;
        return Ok(json!({"deleted":true,"status":"withdrawn"}));
    }
    if p["action"] == "send" && card["role"] == "automation" {
        ensure!(
            p["version"] == s["version"]
                && p["fingerprint"] == card["fingerprint"]
                && p["turn"].is_null()
                && s["turn"].is_null()
                && s["leading"] == id
                && card.yes("sendable"),
            "先頭の自動実行の状態を確認してください"
        );
        // Keep the scheduled message, execution and original precheck intact.
        fx.wake.push(chat.to_owned());
        return Ok(json!({"status":"accepted","message":id}));
    }
    ensure!(card.yes("movable"), "操作できない発言です");
    match p.s("action") {
        "move" | "up" | "down" => move_card(db, p, cards),
        "send" | "hold" | "unhold" | "steer" | "queue" => {
            let send = p["action"] == "send";
            let steer = send || p["action"] == "steer";
            if send {
                ensure!(
                    card.yes("sendable"),
                    "実行または編集の完了後に送り直してください"
                );
                if p.yes("head") {
                    ensure!(
                        s["leading"] == id
                            && !card.yes("held")
                            && !card.yes("returned")
                            && card["paused"].is_null()
                            && !card.yes("command")
                            && (p["turn"].is_null() || p["turn"] == s["turn"]),
                        "送信待ちの先頭が変わりました"
                    );
                }
                if card.yes("interrupt") {
                    ensure!(
                        !p.yes("head")
                            && p["version"] == s["version"]
                            && s["leading"] == id
                            && p["turn"] == s["turn"]
                            && p["generation"] == s["generation"]
                            && p["liveTurnId"] == s["liveTurnId"],
                        "中断対象が変わりました"
                    );
                    db.exec("UPDATE queue_live_turns SET state='pending' WHERE message=? AND generation=? AND state='ready'",
                        params![s["turn"],s["generation"]])?;
                }
                move_card(db, p, cards)?;
                if card.yes("returned") {
                    db.exec("UPDATE messages SET delivery='queued',manual_stop=0,error='',finished=NULL,purpose='retry' WHERE id=?",[id])?;
                }
            } else {
                ensure!(
                    !card.yes("returned") && (!steer || !card.yes("command")
                        && card["interactionMode"].is_null() && card["homeTarget"].is_null()),
                    "待機中の通常の発言を確認してください"
                );
            }
            let desired = if steer && !card.yes("command") && !card.yes("another")
                && card["interactionMode"].is_null() && card["homeTarget"].is_null() {
                3
            } else {
                0
            };
            if p["action"] == "queue" && card["steer"] == 0
                || p["action"] == "steer" && card["steer"] == desired && !card.yes("held")
            {
                return Ok(json!({"status":"unchanged"}));
            }
            db.exec("INSERT OR IGNORE INTO queue_cards(message) VALUES(?)", [id])?;
            if matches!(p.s("action"), "hold" | "unhold") {
                db.exec(
                    "UPDATE queue_cards SET held=?,revision=revision+1 WHERE message=?",
                    params![p["action"] == "hold", id],
                )?;
            } else {
                db.exec(
                    "UPDATE messages SET steer=? WHERE id=?",
                    params![desired, id],
                )?;
                db.exec("UPDATE queue_cards SET held=CASE WHEN ?1 THEN 0 ELSE held END,paused=CASE WHEN ?2 THEN NULL ELSE paused END,
                    target=?3 WHERE message=?4",params![steer,send,if desired == 3 { &s["turn"] } else { &V::Null },id])?;
            }
            if p["action"] != "hold" {
                fx.wake.push(chat.to_string());
            }
            Ok(json!({"status":"accepted"}))
        }
        _ => bail!("送信待ちの操作を確認してください"),
    }
}

pub(crate) fn change(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    rooms::verify_origin(db, p)?;
    if p["action"] == "edit" {
        store::offers::owner(p)?;
        ensure!(p["options"]["interactionMode"].is_null() && p["interactionMode"].is_null(),
            "送信待ちの編集では実行モードを変更できません");
    }
    let chat = p.field("chat", 128)?;
    let c = db.chat(chat)?;
    ensure!(
        personal(&c)
            && [
                "caller",
                "callerSessionId",
                "botToken",
                "viewerChat",
                "localCaller"
            ]
            .iter()
            .all(|k| p[*k].is_null())
            && (p["botId"].is_null() || p["botId"] == c["bot"]),
        "送信先のボットが変わりました"
    );
    // Legacy local callers used only the id and expected text.
    if !p["fingerprint"].is_null()
        || p["operationId"].is_string()
        || !matches!(p.s("action"), "edit" | "up" | "down" | "send" | "cancel")
    {
        p.field("expectedEnvironment", 128)?;
        p.field("expectedRoot", 4096)?;
        ensure!(
            p["botId"] == c["bot"]
                && p["expectedChat"]["botRevision"].is_i64()
                && p["expectedChat"]["effectivePermission"].is_string(),
            "会話を確認してください"
        );
    }
    if p["action"] == "releaseEdit" {
        release(db, p)?;
        return Ok(json!({"status":"released"}));
    }
    if let Some(value) = replay(db, p)? {
        return Ok(value);
    }
    db.ready(&c)?;
    store::composer::verify_selection(db, &c, p)?;
    if p["action"] == "status" {
        let nonce = p.field("nonce", 256)?;
        if let Some(row) = db
            .rows(
                "SELECT m.id,m.chat,m.delivery,q.phase,q.paused,q.original_hash,m.body,m.attachments FROM messages m
            JOIN queue_cards q ON q.message=m.id JOIN chats t ON t.id=m.chat
            WHERE (m.chat=?1 OR q.origin_chat=?1) AND m.nonce=?2 AND m.role='owner' AND t.bot=?3",
                params![chat, nonce,c["bot"]],
            )?
            .pop()
        {
            let status = match row.s("delivery") {
                "failed" if row["paused"] == "stopped" => "returned",
                "failed" if row["phase"] == "sending" => "unknown",
                "running" if row["phase"] == "accepted" => "accepted",
                "running" => "pending",
                other => other,
            };
            return Ok(json!({"message":row["id"],"destination":row["chat"],"status":status,"phase":row["phase"],
                "fingerprint":row["original_hash"]}));
        }
        if let Some(row)=db.rows("SELECT w.message,w.chat,w.combined FROM queue_withdrawals w JOIN chats c ON c.id=w.chat
            WHERE (w.chat=?1 OR w.origin_chat=?1) AND w.nonce=?2 AND c.bot=?3",params![chat,nonce,c["bot"]])?.pop(){
            return Ok(json!({"status":"withdrawn","message":row["message"],"destination":row["chat"],"combined":row["combined"]}));
        }
        return Ok(json!({"status":"missing"}));
    }
    let s = snapshot(db, &c)?;
    let absent = !s["cards"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["id"] == p["id"]);
    if p["version"].is_string()
        && p["action"] != "interrupt"
        && p["version"] != s["version"]
        && !(absent && matches!(p.s("action"), "send" | "move"))
    {
        if p["action"] == "move" {
            return Ok(json!({"status":"stale"}));
        }
        bail!("送信待ちの順序または実行状態が変わりました")
    }
    let mut out = change_one(db, &c, p, &s, fx)?;
    out["action"] = p["action"].clone();
    out["id"] = p["id"].clone();
    save(db, p, out)
}
