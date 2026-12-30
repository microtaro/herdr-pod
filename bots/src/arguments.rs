//! Names used by the owner's local commands and Orca's method definitions.
//! Handles crossing into this store only. Never interpret a remote session,
//! a second computer's workspace, or a cloud URL as a local identifier.
use super::*;

// BotGroupSend uses z.string().uuid(). The UUID parser alone also accepts
// compact, URN and braced spellings that the wire format does not accept.
fn message_id(value: &str) -> bool {
    value.len() == 36
        && Uuid::parse_str(value).is_ok_and(|id| {
            matches!(id.as_u128(), 0 | u128::MAX)
                || ((1..=8).contains(&id.get_version_num()) && id.as_bytes()[8] & 0xc0 == 0x80)
        })
}

fn copy(p: &mut V, from: &str, to: &str) -> Result<()> {
    if p[from].is_null() {
        return Ok(());
    }
    ensure!(
        p[to].is_null() || p[to] == p[from],
        "{from} と {to} が一致しません"
    );
    p[to] = p[from].clone();
    Ok(())
}
pub(super) fn chat(db: &Store, key: &str) -> Result<V> {
    if let Some(id) = key.strip_prefix("orca_session_id:") {
        return Ok(db.chat(id)?["id"].clone());
    }
    let key = key.strip_prefix("chat:").unwrap_or(key);
    let rows = db.rows(
        "SELECT id FROM chats WHERE id=?1 OR session=?1 OR address=?1",
        [key],
    )?;
    ensure!(rows.len() == 1 && !key.is_empty(), "会話を指定してください");
    Ok(rows[0]["id"].clone())
}
fn session(db: &Store, p: &mut V, from: &str) -> Result<()> {
    if let Some(key) = p[from].as_str() {
        let c = chat(db, key)?;
        ensure!(
            p["chat"].is_null() || p["chat"] == c,
            "送信元と会話が一致しません"
        );
        p["chat"] = c;
    }
    Ok(())
}
pub fn merge(mut target: V, src: &V) -> Result<V> {
    for (key, value) in src.as_object().context("変更する項目を指定してください")? {
        ensure!(
            !matches!(
                key.as_str(),
                "id" | "bot"
                    | "job"
                    | "chat"
                    | "revision"
                    | "roleHash"
                    | "memoryHash"
                    | "home"
                    | "importFolder"
            ),
            "対象を変更できません"
        );
        target[key] = value.clone();
    }
    Ok(target)
}
// The local CLI carries a credential for one hc generation outside the parameters.
// The owner API, remote machine routes and ordinary chat addresses never supply it.
pub(super) const SESSION_ENV: &str = "HERDR_POD_SESSION";
pub(super) fn session_claim(c: &V) -> Option<String> {
    let id = c.s("id");
    let token = c.s("token");
    if id.is_empty() || token.is_empty() || c.yes("closed") {
        return None;
    }
    Some(format!(
        "{}.{}",
        id,
        hash(&format!("pod-caller-v1\n{id}\n{token}"))
    ))
}

pub(super) fn session_method(op: &str) -> Option<&'static str> {
    match op {
        "orchestration.check" => Some("terminal"),
        "orchestration.ask" | "orchestration.callerShow" => Some("from"),
        _ => None,
    }
}

pub fn owner(db: &Store, op: &str, p: V) -> Result<V> {
    local(db, op, p, None)
}

pub(super) fn local(db: &Store, op: &str, mut p: V, claim: Option<&str>) -> Result<V> {
    if !matches!(
        op.split('.').next(),
        Some("automation" | "bots" | "orchestration")
    ) {
        return Ok(p);
    }
    if p.is_null() {
        p = json!({});
    }
    if let Some(o) = p.as_object_mut() {
        o.remove("_checkGeneration");
    }
    if let Some(field) = session_method(op)
        && let Some(source) = claim
    {
        let (id, _) = source
            .split_once('.')
            .context("会話の呼び出し元を確認できません")?;
        let declared = format!("orca_session_id:{id}");
        ensure!(
            p[field].is_null() || p[field] == declared,
            "別の会話からは操作できません"
        );
        p[field] = json!(declared);
    }
    if op.starts_with("bots.items.")
        && let Some(item) = p["item"].as_str()
    {
        p["item"] = json!(item.trim());
    }
    // Orca serializes its opaque IDs as strings. SQLite sequence IDs in
    // this store are integers. Leave UUIDs, hashes, names and non-IDs alone.
    for key in [
        "job",
        "execution",
        "automationId",
        "runId",
        "gate",
        "item",
        "run",
        "task",
        "parent",
        "retryOf",
        "adoptTaskId",
        "dispatch",
        "message",
        "resume",
        "suggestionId",
        "rowId",
        "seenEventId",
        "beforeSequence",
        "clearedThrough",
        "before",
        "cursor",
    ] {
        if let Some(s) = p[key].as_str()
            && let Ok(n) = s.parse::<i64>()
        {
            p[key] = json!(n);
        }
    }
    if (op.starts_with("automation.")
        || matches!(
            op,
            "orchestration.gateResolve"
                | "orchestration.taskUpdate"
                | "orchestration.reply"
                | "orchestration.runShow"
                | "orchestration.runUse"
                | "bots.memory.undo"
                | "bots.tidyUp.undo"
        ))
        && let Ok(n) = p.s("id").parse::<i64>()
    {
        p["id"] = json!(n);
    }
    if op.starts_with("bots.items.") {
        for k in [
            "seenEventId",
            "clearedThrough",
            "questionId",
            "after",
            "before",
        ] {
            if let Some(s) = p[k].as_str().and_then(|s| s.strip_prefix('e')) {
                p[k] = json!(s.parse::<i64>()?);
            }
        }
        if let Some(chat_id) = p["chat"].as_str().and_then(|s| s.strip_prefix("chat:")) {
            p["chat"] = json!(chat_id);
        }
        if let Some(sender) = p["callerSessionId"].as_str() {
            let caller = db.chat(chat(db, sender)?.as_str().unwrap_or(""))?;
            ensure!(
                caller["kind"] != "worker" && !caller.yes("closed"),
                "親の会話を選んでください"
            );
            ensure!(
                p["botId"].is_null() || p["botId"] == caller["bot"],
                "送信元の担当が違います"
            );
            p["caller"] = caller["id"].clone();
            if !op.ends_with(".reassign") {
                p["bot"] = caller["bot"].clone();
            }
        }
    }
    // The owner's tools and reassignment use Orca's built-in needs-you
    // policy even if the bot or the server prefers questions in chat.
    let default_advice = matches!(
        op,
        "bots.items.owner.comment"
            | "bots.items.owner.reassign"
            | "bots.items.owner.snooze"
            | "bots.items.reassign"
    );
    if (default_advice
        || matches!(
            op,
            "bots.items.show"
                | "bots.items.chatOpenTarget"
                | "bots.items.set"
                | "bots.items.comment"
                | "bots.items.link"
                | "bots.items.done"
                | "bots.items.cancel"
        ))
        && let Some(key) = p["item"].as_str()
    {
        let chat = if default_advice {
            false
        } else if let Some(bot) = p["bot"].as_str() {
            catalog::work_choices(db, &db.bot(bot)?)?["questions"] == "chat"
        } else {
            catalog::defaults(db)?["questions"] == "chat"
        };
        let tip = if chat {
            "必要ならチャットで知らせてください。"
        } else {
            "必要なら新しい仕事を作成してください。"
        };
        bail!("仕事 {} は作成されていません。{tip}", cut(key, 100));
    }
    if op.starts_with("bots.items.")
        && let Some(items) = p["items"].as_array_mut()
    {
        for i in items {
            if let Some(fields) = i.as_object_mut() {
                for key in ["item", "othersLastEventId"] {
                    if let Some(V::String(s)) = fields.get(key) {
                        let n = s
                            .strip_prefix('e')
                            .unwrap_or(s)
                            .parse::<i64>()
                            .context("仕事の番号と履歴を確認してください")?;
                        fields.insert(key.into(), json!(n));
                    }
                }
            }
            if let Some(id) = i.as_str() {
                *i = json!({"item":id.parse::<i64>().context("仕事の番号を確認してください")?});
            }
        }
    }
    copy(&mut p, "botId", "bot")?;
    copy(&mut p, "chatId", "chat")?;
    copy(&mut p, "cursor", "before")?;
    copy(&mut p, "expectedVersion", "revision")?;
    if op.starts_with("bots.") {
        chats::input(db, op, &mut p)?;
    }
    if op.starts_with("bots.tools.") {
        mcp::input(db, op, &mut p)?;
    }
    if op.starts_with("bots.groups.") {
        copy(&mut p, "groupId", "room")?;
        copy(&mut p, "beforeSequence", "before")?;
        copy(&mut p, "botIds", "members")?;
        if p["replyMode"].is_object() {
            p["mode"] = match p["replyMode"].s("kind") {
                "mentions" => json!("mention"),
                "all" => json!("all"),
                "bot" => json!(p["replyMode"].field("botId", 128)?),
                _ => bail!("返答者を確認してください"),
            };
        } else {
            copy(&mut p, "replyMode", "mode")?;
        }
        copy(&mut p, "images", "attachments")?;
        if let Some(f) = p["followUps"].as_str() {
            ensure!(
                matches!(f, "steer" | "queue"),
                "追記の送り方を確認してください"
            );
            p["steer"] = json!(f == "steer");
        }
        if op == "bots.groups.send" && p["groupId"].is_string() {
            ensure!(
                p.n("revision") > 0 && message_id(p.s("messageId")),
                "版と UUID 形式の送信番号が必要です"
            );
            ensure!(p["text"].is_string(), "投稿本文を指定してください");
            if let Some(images) = p.get("images") {
                ensure!(
                    images.as_array().is_some_and(|a| a.len() <= 20
                        && a.iter().all(|v| v
                            .as_str()
                            .is_some_and(|s| !s.is_empty() && s.encode_utf16().count() <= 4096))),
                    "画像は20枚以内でパスを指定してください"
                );
            }
            ensure!(
                p.get("followUps").is_none_or(V::is_string),
                "追記の送り方を確認してください"
            );
        }
        if op == "bots.groups.update" && p["groupId"].is_string() {
            ensure!(p.n("revision") > 0, "版を指定してください");
        }
        if let Some(thread) = p["threadId"].as_str() {
            ensure!(
                db.has(
                    "SELECT 1 FROM rooms WHERE id=? AND coalesce(main,id)=?",
                    params![thread, p["room"]]
                )?,
                "別のグループの会話です"
            );
            p["room"] = json!(thread);
        }
    }
    if op.starts_with("automation.") {
        if op == "automation.update" && !p["id"].is_null() {
            ensure!(
                p["updates"].is_object(),
                "予定の変更は updates に指定してください"
            );
        }
        copy(&mut p, "id", "job")?;
        copy(&mut p, "automationId", "job")?;
        copy(&mut p, "runId", "execution")?;
        jobs::normalize(db, op, &mut p)?;
        copy(&mut p, "name", "title")?;
        if let Some(rule) = p["rrule"].as_str() {
            let recurring = rule.contains('=');
            let expr = if recurring {
                rule.to_ascii_uppercase()
            } else {
                rule.to_owned()
            };
            p["days"] = json!(if recurring { "rrule" } else { "cron" });
            p["at"] = json!(expr);
        }
    }
    if op.starts_with("bots.items.") {
        copy(&mut p, "doneMeans", "goal")?;
        copy(&mut p, "status", "state")?;
        if op.ends_with(".comment") {
            copy(&mut p, "text", "body")?;
        }
    }
    if matches!(
        op,
        "orchestration.workerChatTouch"
            | "orchestration.workerTerminalUserInput"
            | "orchestration.workerAutoClose"
            | "orchestration.workerKeepOpen"
    ) && p["worker"].is_null()
    {
        let key = ["sessionId", "paneKey", "terminal"]
            .into_iter()
            .find_map(|k| p[k].as_str())
            .context("Worker の会話を選んでください")?;
        let wid = chat(db, key)?;
        for handle in ["sessionId", "paneKey", "terminal"] {
            if let Some(v) = p[handle].as_str() {
                ensure!(
                    chat(db, v)? == wid,
                    "同じ Worker の会話と端末を指定してください"
                );
            }
        }
        let d = db.one(
            "SELECT id FROM dispatches WHERE worker=? ORDER BY id DESC LIMIT 1",
            params![wid],
        )?;
        p["dispatch"] = d["id"].clone();
    }
    if op == "orchestration.workerKeepOpen" {
        ensure!(p["keep"].is_boolean(), "開いたままにするか指定してください");
    }
    if op.starts_with("orchestration.worker") && p["dispatch"].is_number() {
        let d = db.one(
            "SELECT id,worker,settled,parent FROM dispatches WHERE id=?",
            [p.n("dispatch")],
        )?;
        if let Some(party) = p["party"].as_str() {
            ensure!(chat(db, party)? == d["parent"], "別の会話の Worker です");
            p["chat"] = d["parent"].clone();
        }
        for k in ["worker", "id", "settled"] {
            ensure!(
                p[k].is_null() || p[k] == d[k],
                "Worker の状態が変わりました"
            );
            p[k] = d[k].clone();
        }
    }
    match op {
        "orchestration.approvalAnswer" if p["decision"].is_string() => {
            copy(&mut p, "prompt", "id")?;
            let decision = p.s("decision").to_string();
            ensure!(
                matches!(decision.as_str(), "allow" | "deny" | "allowForSession"),
                "許可の種類が不正です"
            );
            p["allow"] = json!(decision != "deny");
            p["forSession"] = json!(decision == "allowForSession");
        }
        "orchestration.dispatch" => {
            copy(&mut p, "task", "item")?;
            if let Some(to) = p["to"].as_str() {
                p["target"] = chat(db, to)?;
            }
        }
        "orchestration.inbox" | "orchestration.check" => mail::address(db, &mut p, "terminal")?,
        "orchestration.workerDockAcknowledge" if !p["settlements"].is_null() => {
            session(db, &mut p, "party")?;
            p.field("chat", 128)?;
            copy(&mut p, "acknowledged", "ack")?;
        }
        "orchestration.workerDockRead"
        | "orchestration.workerDockSubscribe"
        | "orchestration.workerApprovalsSubscribe" => session(db, &mut p, "party")?,
        "bots.create" | "bots.update" => {
            p = catalog::input(db, op, p)?;
        }
        "bots.avatar.upload" if p["png"].is_string() => {
            if p["home"].is_null() {
                p["home"] = json!(
                    env::var("HERDR_APP_HOME")
                        .context("Herdr の設定フォルダーを指定してください")?
                );
            }
            copy(&mut p, "expectedAvatarRevision", "pictureRevision")?;
        }
        "bots.share.view" if p.s("candidateId").contains('.') => {
            let token = p.field("candidateId", 32768)?;
            let (check, include) = token.split_once('.').context("プレビュー番号が違います")?;
            let selection: Vec<String> = serde_json::from_slice(&base64::Engine::decode(
                &base64::engine::general_purpose::URL_SAFE_NO_PAD,
                include,
            )?)?;
            ensure!(
                p["check"].is_null() && p["include"].is_null(),
                "プレビューを選び直してください"
            );
            p["check"] = json!(check);
            p["include"] = json!(selection);
            let part = p.field("part", 300)?;
            if part == "soul" {
                p["part"] = json!("role");
            }
        }
        "bots.share.review" if p["shareId"].is_string() => {
            let id = p.field("shareId", 32)?;
            ensure!(
                id.len() == 32
                    && id.bytes().all(|c| c.is_ascii_hexdigit())
                    && p["folder"].is_null(),
                "ローカルの書き出し番号を指定してください"
            );
            let exports = db.root.join("exports");
            let folder = exports.join(id);
            ensure!(
                folder.is_dir() && !folder.is_symlink() && !exports.is_symlink(),
                "書き出しが見つかりません"
            );
            p["folder"] = json!(folder);
            p["shared"] = json!(true);
        }
        "bots.chat.reset" if p["chat"].is_null() => {
            p["chat"] = db.one(
                "SELECT id FROM chats WHERE bot=? AND kind='home'",
                [p.s("bot")],
            )?["id"]
                .clone();
        }
        "bots.chats.adoptContinuedHome" => {
            session(db, &mut p, "replacedSessionId")?;
            copy(&mut p, "nextSessionId", "next")?;
        }
        "bots.groups.renameThread" => copy(&mut p, "title", "name")?,
        "bots.import.plan" | "bots.import.done" if p["body"].is_null() => {
            let k = if op.ends_with("plan") { "plan" } else { "done" };
            session(db, &mut p, "callerSessionId")?;
            let c = db.chat(p.field("chat", 128)?)?;
            let card = local::import_card(k, &p[k], c.s("bot"))?;
            p["body"] = card["text"].clone();
            p["card"] = card;
        }
        "bots.items.owner.reassign" | "bots.items.reassign"
            if !p["assignee"].is_null() || !p["to"].is_null() =>
        {
            if let Some(owner) = p["bot"].as_str() {
                ensure!(
                    db.has(
                        "SELECT 1 FROM items WHERE id=? AND bot=?",
                        params![p["item"], owner]
                    )?,
                    "担当が違います"
                );
            }
            let dest = if let Some(to) = p["to"].as_str() {
                let to = to.trim();
                if to.eq_ignore_ascii_case("owner") {
                    V::Null
                } else {
                    let key = to.strip_prefix("bot:").unwrap_or(to);
                    db.one(
                        "SELECT id FROM bots WHERE archived=0 AND (id=?1 OR name=?1)",
                        [key],
                    )?["id"]
                        .clone()
                }
            } else {
                match p["assignee"].s("kind") {
                    "bot" => json!(p["assignee"].field("botId", 128)?),
                    "owner" => V::Null,
                    _ => bail!("担当を選んでください"),
                }
            };
            p["bot"] = dest;
        }
        "bots.groups.send" => {
            copy(&mut p, "text", "body")?;
            if p["text"].is_string() {
                p["body"] = json!(p.s("text").trim());
            }
            copy(&mut p, "messageId", "nonce")?;
        }
        "bots.groups.newThread" if p["name"].is_null() => {
            let room = db.one("SELECT * FROM rooms WHERE id=?", [p.s("room")])?;
            let next = db
                .one(
                    "SELECT count(*) AS n FROM rooms WHERE main=?",
                    [p.s("room")],
                )?
                .n("n")
                + 1;
            p["autoTitle"] = json!(true);
            p["name"] = json!(format!("{} · {next}", room.s("name")));
            p["folder"] = room["folder"].clone();
            p["mode"] = room["mode"].clone();
        }
        "bots.groups.update" if p["groupId"].is_string() => {
            let room = db.one("SELECT * FROM rooms WHERE id=?", [p.s("room")])?;
            for key in ["name", "mode", "folder"] {
                if p[key].is_null() {
                    p[key] = room[key].clone();
                }
            }
            if p["replyMode"].is_null()
                && p["mode"] == room["mode"]
                && !matches!(p.s("mode"), "all" | "mention")
                && p["members"]
                    .as_array()
                    .is_some_and(|a| !a.contains(&p["mode"]))
            {
                p["mode"] = json!("mention");
            }
            if p["members"].is_null() {
                p["members"] = json!(
                    rooms::members(db, p.s("room"))?
                        .iter()
                        .map(|r| r.s("bot"))
                        .collect::<Vec<_>>()
                );
            }
        }
        "bots.takeOver" if !p["takeOver"].is_null() => {
            let w = p["takeOver"]["workspace"].clone();
            ensure!(
                matches!(p.s("chat"), "home" | "new"),
                "引き継ぎ先の会話を選んでください"
            );
            w.field("name", 400)?;
            let agents = p["takeOver"]["agents"]
                .as_array()
                .context("担当の一覧を指定してください")?;
            ensure!(
                agents.len() <= 50
                    && agents.iter().all(|name| name
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty() && s.len() <= 400)),
                "担当の一覧を確認してください"
            );
            if !p["takeOver"]["goal"].is_null() {
                p["takeOver"].field("goal", 16000)?;
            }
            ensure!(
                w["computer"].is_null() && w["environment"].is_null(),
                "このコンピューターのスペースを選んでください"
            );
            p["home"] = json!(p["chat"] == "home");
            p["chat"] = V::Null;
            p["space"] = w["id"].clone();
            p["title"] = w["name"].clone();
            p["body"] = p["takeOver"]["goal"].clone();
            let space = w.field("id", 128)?;
            if space == p.s("bot") && p["folder"].is_null() {
                // folderWorkspaceId of this bot is its own home. It is
                // already attached. Never resolve an arbitrary DB path here.
                p["space"] = V::Null;
            } else if p["folder"].is_null() {
                let existing = db.rows("SELECT folder FROM workspaces WHERE space=?", [space])?;
                if let Some(old) = existing.first() {
                    p["folder"] = old["folder"].clone();
                } else {
                    let v = runtime::hc(&["ls", "--label", &format!("herdr.space={space}")])?;
                    let paths: std::collections::BTreeSet<_> = v["terminals"]
                        .as_array()
                        .context("このスペースで端末を開いてください")?
                        .iter()
                        .filter_map(|t| t["cwd"].as_str())
                        .collect();
                    ensure!(
                        paths.len() == 1,
                        "このスペースの作業フォルダーを画面で選んでください"
                    );
                    p["folder"] = json!(paths.first().unwrap());
                }
            }
        }
        "bots.suggestions.start" | "bots.suggestions.dismiss" => {
            copy(&mut p, "suggestionId", "id")?;
            ensure!(
                db.has(
                    "SELECT 1 FROM suggestions WHERE id=? AND bot=? AND kind='look'",
                    params![p["id"], p["bot"]]
                )?,
                "担当が異なる提案です"
            );
        }
        "bots.lookAround.set" => {
            if let Some(id) = p["callerSessionId"].as_str() {
                let c = db.chat(chat(db, id)?.as_str().unwrap())?;
                ensure!(
                    p["bot"].is_null() || p["bot"] == c["bot"],
                    "別の Bot の設定です"
                );
                ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running' AND purpose='look'",[c.s("id")])?,"確認中は読み取り専用です");
                p["bot"] = c["bot"].clone();
            }
            ensure!(
                matches!(db.bot(p.s("bot"))?.s("agent"), "claude" | "codex"),
                "Claude または Codex を選んでください"
            );
        }
        "bots.tidyUp.undo" => copy(&mut p, "rowId", "id")?,
        "bots.skillProjects.scan" => copy(&mut p, "repoIds", "projects")?,
        "bots.suggest" => {
            p.field("callerSessionId", 256)?;
            session(db, &mut p, "callerSessionId")?;
            let src=db.one("SELECT c.bot,m.id FROM chats c JOIN messages m ON c.id=m.chat WHERE c.id=? AND c.kind='home' AND m.delivery='running' AND m.purpose='look'",params![p["chat"]])?;
            ensure!(
                (p["bot"].is_null() || p["bot"] == src["bot"])
                    && (p["source"].is_null() || p["source"] == src["id"]),
                "提案の実行元を確認してください"
            );
            p["source"] = src["id"].clone();
            p["bot"] = src["bot"].clone();
        }
        "bots.request.outcome" => {
            copy(&mut p, "messageId", "message")?;
            ensure!(
                p["message"].is_i64() || !p.s("message").trim().is_empty(),
                "依頼の番号を指定してください"
            );
            if let Ok(n) = p.s("message").parse::<i64>() {
                p["message"] = json!(n);
            }
        }
        "bots.sendRunAgain" => {
            session(db, &mut p, "sessionId")?;
            copy(&mut p, "runId", "execution")?;
        }
        "orchestration.requestShow" => {
            p.field("request", 256)?;
        }
        "orchestration.sessionAddress" | "orchestration.sessionActiveRuns" => {
            session(db, &mut p, "sessionId")?
        }
        "orchestration.partyOpen" | "orchestration.partyLocation" => {
            mail::address(db, &mut p, "address")?
        }
        "orchestration.runShow" | "orchestration.runUse" => copy(&mut p, "id", "run")?,
        "orchestration.runCreate" => copy(&mut p, "objective", "title")?,
        "orchestration.coordinatorStart" if p["spec"].is_string() => {
            ensure!(
                p["run"].is_null(),
                "起動先の計画とスペースを確認してください"
            );
            p.field("spec", 16000)?;
        }
        "orchestration.gateCreate" => {
            if let Some(raw) = p["options"].as_str() {
                p["options"] = json!(
                    serde_json::from_str::<Vec<String>>(raw)
                        .context("選択肢には文字列の JSON 配列を指定してください")?
                );
            }
            copy(&mut p, "question", "body")?;
            if p["task"].is_number() {
                let task = db.one(
                    "SELECT run FROM items WHERE id=? AND run IS NOT NULL",
                    params![p["task"]],
                )?;
                ensure!(
                    p["run"].is_null() || p["run"] == task["run"],
                    "別の計画の仕事です"
                );
                ensure!(!db.has("SELECT 1 FROM dispatches WHERE item=? AND worker IS NOT NULL AND state IN ('running','waiting')",params![p["task"]])?,"Worker の実行中は本人からの承認依頼を使ってください");
                p["run"] = task["run"].clone();
            }
        }
        "orchestration.gateResolve" => {
            copy(&mut p, "id", "gate")?;
            copy(&mut p, "resolution", "answer")?;
        }
        "orchestration.taskList" => session(db, &mut p, "callerTerminalHandle")?,
        "orchestration.taskCreate" => {
            session(db, &mut p, "callerTerminalHandle")?;
            if p["chat"].is_null() && p["run"].is_number() {
                p["chat"] =
                    db.one("SELECT chat FROM runs WHERE id=?", params![p["run"]])?["chat"].clone();
            }
            copy(&mut p, "taskTitle", "title")?;
            if p["spec"].is_string() {
                copy(&mut p, "spec", "description")?;
                task_text::metadata(&mut p, "displayName");
            }
        }
        "orchestration.taskUpdate" => {
            session(db, &mut p, "callerTerminalHandle")?;
            copy(&mut p, "id", "item")?;
            if p["note"].is_string() && p["item"].is_null() {
                p["item"]=db.one("SELECT item FROM dispatches WHERE (worker=?1 OR recipient=?1) AND state='running' ORDER BY id DESC LIMIT 1",params![p["chat"]])?["item"].clone();
            }
            if p["run"].is_number() {
                ensure!(
                    db.has(
                        "SELECT 1 FROM items WHERE run=? AND id=?",
                        params![p["run"], p["item"]]
                    )?,
                    "別の計画の仕事です"
                );
            }
            if p["note"].is_string() && p["state"].is_null() {
                copy(&mut p, "note", "body")?;
            }
        }
        "orchestration.workerStart" => {
            ensure!(
                !p["spec"].is_string()
                    || p["item"].is_null() && p["task"].is_null() && p["retryOf"].is_null(),
                "spec と既存の仕事・再試行は併用できません"
            );
            ensure!(
                [
                    "on",
                    "crossStoreParent",
                    "adoptTaskId",
                    "botOwner",
                    "taskDisplayName",
                    "chatLineage"
                ]
                .iter()
                .all(|k| p[k].is_null()),
                "別のコンピューター向けの指定です"
            );
            copy(&mut p, "task", "item")?;
            copy(&mut p, "taskTitle", "title")?;
            if p["spec"].is_string() {
                copy(&mut p, "spec", "body")?;
                task_text::metadata(&mut p, "taskDisplayName");
            }
            if p["item"].is_number() {
                let row = db.one(
                    "SELECT chat,title,description FROM items WHERE id=?",
                    params![p["item"]],
                )?;
                if let Some(sender) = p["from"].as_str() {
                    let sender = chat(db, sender)?;
                    let source = db.chat(sender.as_str().unwrap_or(""))?;
                    ensure!(sender==row["chat"]||source["kind"]=="worker"&&source["item"]==p["item"]||db.has("SELECT 1 FROM runs r JOIN items i ON i.run=r.id WHERE i.id=? AND r.chat=?",params![p["item"],sender])?,"別の会話の仕事です");
                }
                if p["title"].is_null() {
                    p["title"] = row["title"].clone();
                }
                if p["body"].is_null() {
                    p["body"] = if row.s("description").trim().is_empty() {
                        row["title"].clone()
                    } else {
                        row["description"].clone()
                    };
                }
            }
        }
        "orchestration.workerApprovalsUnsubscribe" => {
            copy(&mut p, "subscriptionId", "subscription")?;
            p.field("subscription", 150)?;
        }
        "orchestration.reply" => copy(&mut p, "id", "message")?,
        "orchestration.ask" | "orchestration.send" => {
            if op.ends_with("ask") {
                copy(&mut p, "question", "body")?;
            } else if p["from"].is_string() && p["to"].is_string() && p["chat"].is_string() {
                p["destinationChat"] = p["chat"].take();
            }
            if p["to"].is_string() {
                copy(&mut p, "to", "target")?;
            }
        }
        _ => {}
    }
    if matches!(op, "orchestration.taskCreate" | "orchestration.workerStart")
        && let Some(deps) = p["deps"].as_str()
    {
        p["deps"] = json!(
            serde_json::from_str::<Vec<String>>(deps)?
                .into_iter()
                .map(|s| s.parse::<i64>())
                .collect::<std::result::Result<Vec<_>, _>>()?
        );
    }
    if op.starts_with("orchestration.") && p["chat"].is_null() {
        mail::address(db, &mut p, "from")?;
    }
    // Sleeping chats cannot reserve the mail that will wake them. Returning
    // from a turn is not a release: the live provider remains in its hc slot.
    if let Some(field) = session_method(op)
        && let Some(id) = p.s(field).strip_prefix("orca_session_id:")
    {
        let c = db.chat(id)?;
        ensure!(
            p["chat"] == id && claim.is_some() && session_claim(&c).as_deref() == claim,
            "会話番号だけではその会話として操作できません"
        );
        db.ready(&c)?;
        ensure!(
            c.n("pid") > 0 && runtime::terminal(&c)?,
            "このセッションは実行中ではありません。受信した連絡は次の起動時に確認できます"
        );
        if op == "orchestration.ask" && p["resume"].is_null() {
            ensure!(c["kind"]=="worker" && db.has(
                "SELECT 1 FROM dispatches WHERE worker=? AND item=? AND id=(SELECT max(id) FROM dispatches WHERE worker=?1)",
                params![id,c["item"]])?, "委任された Worker から質問してください");
        }
        if op == "orchestration.check" {
            p["_checkGeneration"] = json!(hash(c.s("token")));
        }
    }
    // A pane lives as long as the chat. The hc address can change on restart.
    let pane = match op {
        "orchestration.send" | "orchestration.taskUpdate" => Some("senderPaneKey"),
        "orchestration.check" => Some("terminalPaneKey"),
        _ => None,
    };
    if let Some(field) = pane
        && !p[field].is_null()
    {
        let cid = p.field(field, 128)?.to_owned();
        let c = db.chat(&cid)?;
        ensure!(
            !c.yes("closed") && (p["chat"].is_null() || p["chat"] == cid),
            "操作元の会話と端末が一致しません"
        );
        p["chat"] = json!(cid);
        if op == "orchestration.taskUpdate" && p["callerTerminalHandle"].is_null() {
            p["callerTerminalHandle"] = json!(cid);
        }
    }
    if matches!(
        op,
        "orchestration.taskList" | "orchestration.taskCreate" | "orchestration.gateList"
    ) && p["run"].is_null()
        && p["chat"].is_string()
        && let Some(row)=db.rows("SELECT id FROM runs r JOIN settings s ON r.id=CAST(s.value AS INTEGER) WHERE s.name=? AND r.chat=?",params![format!("run/{}",p.s("chat")),p["chat"]])?.first()
    {
        p["run"]=row["id"].clone();
    }
    if op.starts_with("bots.")
        && !op.starts_with("bots.items.")
        && !matches!(op, "bots.chats" | "bots.chats.close")
        && p["chat"].is_null()
    {
        session(db, &mut p, "callerSessionId")?;
    }
    if matches!(
        op,
        "bots.sendRunAgain"
            | "bots.chats.adoptContinuedHome"
            | "bots.chats.open"
            | "bots.chat.reset"
    ) && p["bot"].is_string()
        && p["chat"].is_string()
    {
        ensure!(
            db.chat(p.s("chat"))?["bot"] == p["bot"],
            "担当の会話が違います"
        );
    }
    // Requests from the Desktop have an explicit selection. Never turn a
    // missing target into every bot's history or an unscoped subscription.
    match op {
        "bots.create" => ensure!(
            p["name"].is_string(),
            "名前を指定してください。空文字なら自動で付けます"
        ),
        "bots.chats" | "bots.items.list" if p["viewerChat"].is_null() => {
            db.bot(p.field("bot", 128)?)?;
        }
        "orchestration.taskList" | "orchestration.gateList" if p["run"].is_null() => {
            // A selected task can supply a missing binding in the Desktop.
            if op.ends_with("gateList") && p["task"].is_i64() {
                p["run"] =
                    db.one("SELECT run FROM items WHERE id=?", [p.n("task")])?["run"].clone();
            }
            ensure!(p["run"].is_i64(), "実行計画を作成するか選択してください");
        }
        "bots.activity" | "bots.memory.history" | "bots.tidyUp.get" => {
            db.bot(p.field("bot", 128)?)?;
        }
        "bots.items.owner.list" if !p.yes("personal") => {
            db.bot(p.field("bot", 128)?)?;
        }
        "bots.chatTree" if p["chat"].is_null() && p["viewerChat"].is_null() => {
            db.bot(p.field("bot", 128)?)?;
        }
        "bots.skillProjects.scan" => ensure!(
            p["projects"].is_array(),
            "プロジェクトの一覧を指定してください"
        ),
        "orchestration.sessionActiveRuns"
        | "orchestration.workerDockRead"
        | "orchestration.workerDockSubscribe"
        | "orchestration.workerApprovalsSubscribe" => {
            db.chat(p.field("chat", 128)?)?;
        }
        _ => {}
    }
    Ok(p)
}
