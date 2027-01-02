use super::*;

// Recheck the confirmed source inside the regular runUse transaction.
pub(crate) fn verify_fork_run(db: &Store, p: &V) -> Result<()> {
    ensure!(p["expectedEnvironment"].is_string() && p["expectedRoot"].is_string(),
        "分岐先の保存先を確認できません");
    verify_origin(db, p)?;
    let source = p.field("forkSource", 128)?;
    let chat = p.field("chat", 128)?;
    let run = p["run"].as_i64().context("Run を指定してください")?.to_string();
    let target = db.chat(chat)?;
    db.ready(&target)?;
    let origin = db.chat(source)?;
    ensure!(source != chat && target["kind"] == "chat" && target["room"].is_null()
        && origin["bot"] == target["bot"] && matches!(origin.s("kind"), "home" | "chat")
        && !origin.yes("closed") && !context::github_chat(db, source)? && !context::github_chat(db, chat)?,
        "元の会話と分岐先を確認してください");
    ensure!(queries::active_runs(db, source)?["runIds"].as_array()
        .is_some_and(|ids| ids.iter().any(|id| id == run.as_str())), "元の会話の進行中の Run を選んでください");
    Ok(())
}

fn side_receipt(db: &Store, chat: &str, nonce: &str) -> Result<Option<V>> {
    db.rows("SELECT value FROM settings WHERE name=?", [format!("chat.side/{chat}/{nonce}")])?
        .pop().map(|row| serde_json::from_str(row.s("value"))).transpose().map_err(Into::into)
}

pub(crate) fn side_status(db: &Store, p: &V) -> Result<V> {
    verify_origin(db, p)?;
    let receipt = side_receipt(db, p.s("chat"), p.field("nonce", 80)?)?
        .context("分岐の受付記録が見つかりません")?;
    ensure!(receipt["chat"] == p["destination"] && receipt["message"] == p["id"],
        "別の分岐の質問です");
    let row = db.rows(
        "SELECT m.delivery,m.error,m.body,
                EXISTS(SELECT 1 FROM settings s WHERE s.name='chat.turn/'||m.id)
                OR EXISTS(SELECT 1 FROM streams s WHERE s.chat=m.chat AND s.message=m.id) AS delivered
         FROM messages m WHERE m.chat=? AND m.id=? AND m.role='owner'",
        params![receipt["chat"], receipt["message"]],
    )?.pop();
    let Some(row) = row else {
        return Ok(json!({"status":"canceled","error":"分岐先で質問が取り消されました。元の下書きを残しました。"}));
    };
    if row["body"] != receipt["question"] {
        return Ok(json!({"status":"changed","error":"分岐先で質問が編集されました。元の下書きを残しました。"}));
    }
    let status = match row.s("delivery") {
        "failed" => "failed",
        "sent" => "delivered",
        "running" if row.yes("delivered") => "delivered",
        _ => "pending",
    };
    Ok(json!({"status":status,"error":row["error"]}))
}

// Called inside the owner mutation transaction. Never replay work, tool calls or approvals.
// The selection belongs to the snapshot that the user saw. A second window
// can replace the agent or append a reply while a draft is still open.
pub(crate) fn side_source(db: &Store, c: &V) -> Result<V> {
    let row = db.one(
        "SELECT (SELECT id FROM messages WHERE chat=?1 AND id>?2 AND role='agent'
          AND delivery IN ('sent','saved') AND item IS NULL AND purpose='' AND source IS NULL
          AND (body!='' OR attachments!='[]') ORDER BY id DESC LIMIT 1) AS throughItemId,
          EXISTS(SELECT 1 FROM settings WHERE name='chat.target/'||?1) OR
          (EXISTS(SELECT 1 FROM settings WHERE name IN ('chat.switch/'||?1,'chat.blockedSwitch/'||?1))
           AND EXISTS(SELECT 1 FROM bots WHERE id=?3 AND agent<>?4)) AS switching",
        params![c.s("id"), c.n("launch"), c["bot"], c["agent"]],
    )?;
    Ok(json!({"chat":c["id"],"agent":c["agent"],"model":c["model"],"launch":c["launch"],
              "throughItemId":row["throughItemId"],"switching":row.yes("switching")}))
}

pub(super) fn branch(db: &Store, p: &V, rewind: bool, fx: &mut Effects) -> Result<V> {
    let id = p.s("chat");
    let c = db.chat(id)?;
    db.ready(&c)?;
    ensure!(
        matches!(c.s("kind"), "home" | "chat") && c["room"].is_null(),
        "個別の会話を選んでください"
    );
    ensure!(!context::github_chat(db, id)?, "GitHub 専用の会話は分岐・巻き戻しできません");
    let mut returned=V::Null;
    if rewind {
        store::offers::owner(p)?;
        ensure!(p["restoreFiles"].is_null() || p["restoreFiles"].is_boolean(),"ファイルの復元方法を選び直してください");
        if p.yes("restoreFiles") {
            p.field("expectedEpoch",128)?;
            p.field("fileCheckpoint",128)?;
        }
        if !p["expectedEpoch"].is_null() { returned=store::composer::rewind_check(db, p)?; }
        ensure!(!db.has("SELECT 1 FROM turn_inputs WHERE message=? AND opener!=message", params![p["id"]])?, "実行中の追記は巻き戻しの起点にできません");
    }
    let side = p["question"].as_str();
    if !p["question"].is_null() {
        ensure!(
            side.is_some() && !rewind
                && (p["attachments"].is_null() || p["attachments"].as_array().is_some_and(Vec::is_empty)),
            "分岐の質問はテキストだけ送れます"
        );
    }
    let question = side.filter(|text| !text.trim().is_empty())
        .map(|text| super::text(text, 32000)).transpose()?;
    let nonce = if side.is_some() { Some(p.field("nonce", 80)?) } else { None };
    let receipt = nonce.as_ref().map(|nonce| format!("chat.side/{id}/{nonce}"));
    if let Some(nonce) = nonce
        && let Some(mut saved) = side_receipt(db, id, nonce)?
    {
        ensure!(saved["question"] == p["question"], "別の分岐の質問です");
        db.chat(saved.s("chat"))?;
        if saved["message"].is_number() {
            let question = db.rows("SELECT body,delivery FROM messages WHERE chat=? AND id=? AND role='owner'",
                params![saved["chat"],saved["message"]])?.pop()
                .context("分岐先で質問が取り消されました。元の下書きを残しました。")?;
            ensure!(question["body"] == saved["question"],
                "分岐先で質問が編集されました。元の下書きを残しました。");
            if question["delivery"] == "queued" {
                fx.wake.push(saved.s("chat").to_string());
            }
        }
        saved.as_object_mut().unwrap().remove("question");
        return Ok(saved);
    }
    if !rewind {
        ensure!(Path::new(c.s("cwd")).is_dir(), "分岐元の作業場所がありません");
    }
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
    let mid = if side.is_some() {
        // Replays were handled above. Never retarget a new submission.
        let source = side_source(db, &c)?;
        if let Some(expected) = p.get("expectedSource") {
            ensure!(expected == &source,
                "元の会話が変わりました。最新の返答と Agent を確認してから分岐してください。");
            ensure!(question.is_none() || !source.yes("switching"),
                "Agent の指定を戻すか、通常の発言で切り替えてから質問してください。");
        }
        source["throughItemId"].as_i64().context("まだ分岐できる返答がありません")?
    } else {
        p.n("id")
    };
    let m = db.one(
        "SELECT * FROM messages WHERE chat=? AND id=? AND delivery IN ('sent','saved')",
        params![id, mid],
    )?;
    ensure!(
        mid > c.n("launch")
            && m["role"] == if rewind { "owner" } else { "agent" }
            && m["item"].is_null()
            && m["source"].is_null()
            && m.s("purpose").is_empty(),
        "現在の会話の発言を選んでください"
    );
    let end = if rewind {
        mid - 1
    } else if let Some(request) = m["reply_to"].as_i64() {
        db.one(
            "SELECT max(id) AS last FROM messages WHERE chat=? AND reply_to=? AND id>=?
             AND role='agent' AND delivery IN ('sent','saved') AND source IS NULL
             AND item IS NULL AND purpose=''",
            params![id, request, mid],
        )?.n("last")
    } else {
        mid
    };
    let bot = db.bot(c.s("bot"))?;
    let config = provider::settings(&c, &bot, &json!({}));
    let permission = if rewind { &c["permission_choice"] } else { &config["permission"] };
    if !rewind {
        ensure!(provider::permits(c.s("agent"), config.s("permission")),
            "分岐元の実効権限を維持できません");
    }
    let suffix = if rewind { " · 巻き戻し前" } else { " · 分岐" };
    let title = c.s("title");
    let mut keep = title.len().min(400 - suffix.len());
    while !title.is_char_boundary(keep) {
        keep -= 1;
    }
    let title = format!("{}{suffix}", &title[..keep]);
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
        ("permission", permission),
        ("speed", &config["serviceTier"]),
    ] {
        if let Some(value) = val.as_str() {
            db.exec(
                "INSERT INTO settings(name,value) VALUES(?,?)",
                params![format!("chat.{name}/{copy}"), value],
            )?;
        }
    }
    if !rewind {
        ensure!(provider::settings(&db.chat(&copy)?, &bot, &V::Null)["permission"] == *permission,
            "分岐元の実効権限を維持できません");
    }
    let dest = if rewind { id } else { &copy };
    let (history, checkpoint) = branch_context(db, &c, &m, end, rewind)?;
    if rewind {
        ensure!(
            db.one("SELECT max(id) AS last FROM messages WHERE chat=?", [id])?["last"] == p["last"],
            "新しい発言があります。確認し直してください"
        );
        ensure!((m.s("attachments")=="[]" || returned["draftFiles"].is_array()) && !db.has("SELECT 1 FROM messages WHERE chat=? AND id>=? AND (role NOT IN ('owner','agent','progress','tool','woken') OR source IS NOT NULL OR item IS NOT NULL OR question IS NOT NULL OR purpose NOT IN ('','woken','asked') AND NOT (purpose='continuation' AND coalesce(nonce,'') LIKE 'limit/%'))",params![id,mid])?,"添付や別の仕事が関係する発言は巻き戻せません");
        db.exec(
            "UPDATE messages SET chat=? WHERE chat=? AND id>=?",
            params![copy, id, mid],
        )?;
        db.exec(
            "UPDATE chats SET closed=1,session=? WHERE id=?",
            params![c["session"], copy],
        )?;
        db.exec("UPDATE chats SET session=NULL WHERE id=?", [id])?;
        // The request that met a usage limit left this conversation.
        db.exec("DELETE FROM continuations WHERE chat=? AND message>=?", params![id, mid])?;
        db.exec(
            "UPDATE chats SET retry_message=NULL,retry_at=NULL WHERE id=? AND retry_message>=?",
            params![id, mid],
        )?;
        // Work left in the background would still answer for the discarded
        // turns. The conversation ends that process as soon as it looks.
        if c["agent"] == "claude" && c["pid"].is_number() {
            fx.wake.push(id.to_string());
        }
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
    let mut result = json!({"chat":dest,"archive":rewind.then_some(&copy),"draft":if rewind{m["body"].clone()}else{V::Null}});
    if rewind {
        let mut kept=false;
        if p.yes("restoreFiles"){
            ensure!(returned["restoreFiles"]==true && p["fileCheckpoint"]==returned["fileCheckpoint"],
                "ファイルの復元元が変わりました。確認し直してください");
            ensure!(db.restore.borrow().is_none(),"別の復元が進行中です");
            let guard=checkpoint::restore(db,&c,mid,p.s("fileCheckpoint"))?;
            kept=guard.kept;
            *db.restore.borrow_mut()=Some(guard);
        }
        result["filesRestored"]=json!(p.yes("restoreFiles"));
        result["keptFilesOfUnknownAge"]=json!(kept);
        result["epoch"]=json!(hash(&json!([id,copy,mid,p["expectedEpoch"]]).to_string()));
        db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
            params![format!("rewind.result/{id}/{mid}"),json!({"archive":copy,"epoch":result["epoch"],
            "chat":id,"botId":c["bot"],"fileCheckpoint":p["fileCheckpoint"],"expectedEpoch":p["expectedEpoch"],
            "filesRestored":result["filesRestored"],"keptFilesOfUnknownAge":kept}).to_string()])?;
    }
    if returned["draftSkills"].is_array() {
        result["draftSkills"]=returned["draftSkills"].take();
    }
    if returned["draftFiles"].as_array().is_some_and(|files|!files.is_empty()) {
        result["draft"]=returned["draft"].take();
        result["draftFiles"]=returned["draftFiles"].take();
    }
    if side.is_some() {
        if let Some(text) = question {
            let post = db.add(dest, "owner", text, true, &json!({"nonce":nonce}))?;
            fx.wake.push(dest.to_string());
            result["message"] = json!(post);
        }
        let mut saved = result.clone();
        saved["question"] = p["question"].clone();
        db.exec("INSERT INTO settings(name,value) VALUES(?,?)",
            params![receipt, saved.to_string()])?;
    } else if !rewind {
        result["activeRuns"] = queries::active_runs(db, id)?["runIds"].clone();
    }
    Ok(result)
}

// Check the same retained messages and provider checkpoint before and after confirmation.
pub(crate) fn branch_context(db: &Store, c: &V, m: &V, end: i64, rewind: bool) -> Result<(Vec<V>, Option<V>)> {
    let id = c.s("id");
    let mid = m.n("id");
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
    Ok((history, checkpoint))
}
