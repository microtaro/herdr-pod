//! Local commands for the Windows mod and the owner's terminal.
//! The transport is process + JSON. The restricted agent mailbox is in turns.rs.
use super::*;

pub fn route(db: &Store, op: &str, p: &V) -> Option<Result<V>> {
    if !matches!(
        op.split('.').next(),
        Some("automation" | "bots" | "orchestration")
    ) {
        return None;
    }
    let mut args = p.clone();
    let action = match op {
        // Orca's migration fence runs before dispatch, even though both
        // handlers still exist. The desktop has a separate local scheduler.
        "orchestration.run" | "orchestration.runStop" => {
            return Some(Err(anyhow!(
                "この計画操作は廃止されています。操作は実行されませんでした"
            )));
        }
        "bots.templates.suggest" => {
            return Some(Ok(
                json!({"ok":false,"error":"Bot suggestions were removed. Update Orca on this computer."}),
            ));
        }
        "bots.createOffer" => "offer.create",
        "bots.offer.answer" => "offer.answer",
        "bots.connection.set" => "connection.set",
        "bots.connectors.link" => "connector.link",
        "bots.connectors.remove" => "connector.remove",
        "bots.connectors.emit" => "connector.emit",
        "automation.create" => "job.add",
        "automation.update" => "job.edit",
        "automation.delete" => "job.remove",
        "automation.cancelRun" => {
            args["cancelRecord"] = json!(true);
            "job.cancel"
        }
        "automation.runNow" => "job.run",
        "automation.rerun" => "job.rerun",
        "bots.create" | "bots.update" => "bot.save",
        "bots.avatar.upload" if p["png"].is_string() => "local.avatar",
        "bots.avatar.upload" => "portrait",
        "bots.chat.reset" if !p["bot"].is_null() => "local.reset",
        "bots.chat.reset" => "chat.reset",
        "bots.chat.open" => "local.home",
        "bots.chats.close" if p["chatIds"].is_array() => "chat.batch-close",
        "bots.chats.close" => "chat.close",
        "bots.chats.seen" if p["sessionIds"].is_array() => "chat.batch-seen",
        "bots.chats.seen" => "chat.seen",
        "bots.chats.unseen" if p["chat"].is_null() => return Some(Ok(json!({"unseen":{}}))),
        "bots.chats.unseen" => "chat.unseen",
        "bots.chats.search" => "search",
        "bots.session.start" => "local.session",
        "bots.chats.adoptContinuedHome" => "local.adopt",
        "bots.groups.create" => "room.create",
        "bots.groups.update" => "room.update",
        "bots.groups.newThread" => "room.thread",
        "bots.groups.send" => "room.post",
        "bots.groups.stop" => "room.stop",
        "bots.groups.reorder" => "order",
        "bots.groups.renameThread" => "local.rename",
        "bots.import.sources" => return Some(grouped_sources(db)),
        "bots.import.plan" => "local.plan",
        "bots.import.done" => "local.done",
        "bots.items.chatOpenTarget" => return None,
        _ if op.starts_with("bots.items.") && !op.ends_with(".list") && !op.ends_with(".show") => {
            args["operation"] = json!(op);
            "local.items"
        }
        "bots.kickoff.retry" => "local.kickoff",
        "bots.sendRunAgain" => "local.again",
        "bots.lookAround.lookNow" => "local.look",
        "bots.lookAround.set" => "local.policy",
        "bots.tidyUp.now" => "local.tidy",
        "bots.tidyUp.undo" => "tidy.undo",
        "bots.memory.edit" => "memory.edit",
        "bots.memory.forget" => "memory.forget",
        "bots.memory.undo" => "memory.undo",
        "bots.share.review" if p["folder"].is_string() => {
            args["review"] = json!(true);
            "import.preview"
        }
        "bots.share.prepare" => return Some(sharing::prepare(db, p)),
        "bots.share.review" => "share.prepare",
        "bots.share.view" if p["candidateId"].is_string() && !p.s("candidateId").contains('.') => {
            return Some(sharing::view(db, p));
        }
        "bots.share.view" if p["bot"].is_string() => return Some(package::view(db, p)),
        "bots.share.view" => "import.preview",
        "bots.suggest" => "local.suggest",
        "bots.suggestions.start" => "suggestion.start",
        "bots.suggestions.dismiss" => "suggestion.dismiss",
        "bots.upNext.seen" => "local.seen",
        "bots.takeOver" => "chat.take",
        "bots.work.forget" => "local.forget",
        "bots.tools.problems" if p["botId"].is_string() => return Some(mcp::problems(db, p)),
        "bots.tools.connect" => "tools.check",
        "bots.tools.cancelProblems" => "tools.cancel",
        "bots.tools.add"
        | "bots.tools.remove"
        | "bots.tools.update"
        | "bots.tools.setHostMcpServers" => {
            args["operation"] = json!(op);
            "local.tools"
        }
        "orchestration.reset" => "local.reset",
        "orchestration.approvalAnswer" => "approval.answer",
        "orchestration.ask" | "orchestration.send" => {
            args["asking"] = json!(op.ends_with("ask"));
            args["purpose"] = json!(if op.ends_with("ask") || p["type"] == "question" {
                "question"
            } else {
                p["purpose"].as_str().unwrap_or("status")
            });
            "local.mail"
        }
        "orchestration.reply" => "local.reply",
        "orchestration.check" => "local.check",
        "orchestration.brief" if p["dispatch"].is_i64() => "local.brief",
        "orchestration.partyOpen" => "local.open",
        "orchestration.dispatch" if p.yes("delegate") && !p.yes("dryRun") => "worker.start",
        "orchestration.dispatch" => "local.dispatch",
        "orchestration.gateCreate" => "gate.create",
        "orchestration.gateResolve" => "gate.resolve",
        "orchestration.coordinatorStart" if p["spec"].is_string() => "local.run",
        "orchestration.coordinatorStart" => "run.start",
        "orchestration.runCreate" => "run.create",
        "orchestration.runCurrent" => "run.current",
        "orchestration.runUse" => "local.bind",
        "orchestration.coordinatorStop" if p["run"].is_null() => "local.run-stop",
        "orchestration.coordinatorStop" => {
            if p.yes("cancel") {
                "run.cancel"
            } else {
                "run.stop"
            }
        }
        "orchestration.taskCreate" => "local.task",
        "orchestration.taskUpdate" => "local.progress",
        "orchestration.workerStart" => "local.worker",
        "orchestration.workerAbandon" => "worker.abandon",
        "orchestration.workerDockResult" => "worker.result",
        "orchestration.workerRelease" => "worker.release",
        "orchestration.workerDockAcknowledge" if p["settlements"].is_array() => "local.acks",
        "orchestration.workerDockAcknowledge" => {
            args["ack"] = json!(p["ack"] != false);
            "worker.ack"
        }
        "orchestration.workerKeepOpen" | "orchestration.workerRetain" => {
            args["keep"] = json!(op.ends_with("Retain") || p["keep"] != false);
            "worker.keep"
        }
        // Typing or viewing cannot restart a worker or extend its lease.
        "orchestration.workerChatTouch" | "orchestration.workerTerminalUserInput" => {
            return Some(Ok(json!({"changed":0})));
        }
        "orchestration.workerStop" => "local.workerStop",
        "orchestration.workerDockStop" => "local.dockStop",
        "orchestration.workerApprovalsSubscribe"
        | "orchestration.workerDockSubscribe"
        | "orchestration.workerApprovalsUnsubscribe" => return Some(queries::subscribe(db, op, p)),
        _ => return None,
    };
    if op == "automation.rerun" && !args["clientWriteId"].is_null() {
        let key = match args.field("clientWriteId", 200) {
            Ok(k) => k,
            Err(e) => return Some(Err(e)),
        };
        args["requestId"] = json!(format!("automation.rerun/{key}"));
        return Some(mail::execute(db, op, action, &mut args));
    }
    if op.starts_with("orchestration.") {
        return Some(mail::execute(db, op, action, &mut args));
    }
    Some(db.call(action, &args))
}
pub use crate::queries::read;
pub fn sources(db: &Store) -> Result<V> {
    let mut result = files::discover()?;
    for s in result["sources"].as_array_mut().unwrap() {
        s["imported"] = json!(db.rows("SELECT i.bot,b.name,i.created FROM imports i JOIN bots b ON b.id=i.bot WHERE i.folder=?", [s.s("path")])?);
    }
    Ok(result)
}
pub fn import(db: &Store, info: &V, p: &V) -> Result<()> {
    let dir = Path::new(p.s("importFolder")).resolved()?;
    let preview = package::source(&dir, p.yes("shared"))?;
    if !p.s("importHash").is_empty() {
        ensure!(
            p["importHash"] == hash(&preview.to_string()),
            "読み込み元が変わりました"
        );
    }
    db.exec(
        "INSERT INTO imports(bot,folder,created) VALUES(?,?,?)",
        params![info["bot"], dir, now()],
    )?;
    if p.yes("includeParts") {
        ensure!(
            preview.yes("package") && !p.s("importHash").is_empty(),
            "内容を確認したパッケージだけを指定してください"
        );
        package::unpack(db, info, &preview)?;
        if let Some(data) = preview["avatarPng"].as_str()
            && p["home"].is_string()
        {
            use base64::{Engine, engine::general_purpose::STANDARD};
            let name = files::store_portrait(p, &STANDARD.decode(data)?)?;
            db.exec(
                "UPDATE bots SET portrait=? WHERE id=?",
                params![name, info["bot"]],
            )?;
        }
    }
    let mut parts = Vec::new();
    for (key, label) in [("role", "役割"), ("memory", "記憶")] {
        if preview[key].is_string() {
            parts.push(label.to_owned());
        }
    }
    if p.yes("includeParts") {
        if preview["avatarPng"].is_string() {
            parts.push("画像".into());
        }
        if let Some(files) = preview["contents"].as_object() {
            for path in files.keys() {
                if let Some(topic) = path
                    .strip_prefix("memory/")
                    .and_then(|s| s.strip_suffix(".md"))
                {
                    parts.push(format!("記憶「{topic}」"));
                } else if let Some(name) = path
                    .strip_prefix("skills/")
                    .and_then(|s| s.strip_suffix("/SKILL.md"))
                {
                    parts.push(format!("スキル「{name}」"));
                }
            }
        }
        for job in preview["jobs"].as_array().into_iter().flatten() {
            parts.push(format!("予定「{}」（オフ）", job.s("title")));
        }
    }
    let list = parts.join("、");
    db.add(
        info.s("chat"),
        "import",
        &format!("取り込み元　{}\n確認した項目　{list}", dir.display()),
        false,
        &json!({"purpose":"plan"}),
    )?;
    db.add(
        info.s("chat"),
        "import",
        "取り込み完了。元のフォルダーは変更していません。",
        false,
        &json!({"purpose":"done"}),
    )?;
    Ok(())
}
pub fn change(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    let cid = p.s("chat");
    match op {
        "local.reset" => chats::reset(db, p, fx),
        "local.home" => chats::home(db, p, fx),
        "local.avatar" => {
            use base64::{Engine, engine::general_purpose::STANDARD};
            let b = db.bot(p.field("bot", 128)?)?;
            ensure!(
                (p["pictureRevision"].is_null() || p["pictureRevision"] == b["avatar_revision"])
                    && (p["expectedAvatarEpoch"].is_null()
                        || p["expectedAvatarEpoch"] == Uuid::parse_str(b.s("id"))?.to_string()),
                "ボットの設定が変わりました"
            );
            let data = STANDARD.decode(p.field("png", 2796204)?)?;
            ensure!(
                package::avatar(&data)
                    && u32::from_be_bytes(data[16..20].try_into()?) >= 512
                    && data.ends_with(b"IEND\xaeB\x60\x82"),
                "512〜2000ピクセルの正方形の PNG を指定してください"
            );
            let name = files::store_portrait(p, &data)?;
            db.exec(
                "UPDATE bots SET portrait=?,avatar_png=?,emoji='',avatar_revision=avatar_revision+1,revision=revision+1 WHERE id=?",
                params![name, p["png"], b["id"]],
            )?;
            store::manifest(&db.bot(b.s("id"))?)?;
            Ok(
                json!({"portrait":name,"avatar":format!("upload:{name}"),"avatarRevision":b.n("avatar_revision")+1,"avatarEpoch":Uuid::parse_str(b.s("id"))?.to_string()}),
            )
        }
        "local.run" | "local.run-stop" | "local.task" | "local.progress" | "local.dispatch"
        | "local.bind" => runs::change(db, op, p, fx),
        "local.acks" => {
            let entries = p["settlements"]
                .as_array()
                .context("報告を指定してください")?;
            ensure!(
                entries.len() <= 1000 && p["ack"].is_boolean(),
                "報告と既読の指定を確認してください"
            );
            for entry in entries {
                let id = entry.field("dispatchId", 32)?.parse::<i64>()?;
                let stamp = entry.field("settlement", 128)?;
                let row=db.one("SELECT * FROM dispatches WHERE id=? AND parent=? AND worker IS NOT NULL AND ended IS NOT NULL",params![id,cid])?;
                if let Ok(legacy) = stamp.parse::<i64>() {
                    ensure!(legacy == row.n("settled"), "担当または報告が変わりました");
                } else if !matches!(dock::worker_state(&row), "failed" | "stopped" | "abandoned")
                    || dock::settlement(&row)? != stamp
                {
                    // Late acknowledgment for a replaced outcome does not clear its successor.
                    continue;
                }
                db.exec(
                    "UPDATE dispatches SET acknowledged=? WHERE id=? AND acknowledged!=?",
                    params![p["ack"], id, p["ack"]],
                )?;
            }
            Ok(json!({"count":entries.len(),"acknowledged":p["ack"]}))
        }
        "local.worker" => workers::start(db, p, fx),
        "local.items" => items::write(db, p, fx),
        "local.tools" => mcp::change(db, p),

        "local.brief" => work::brief(db, p),
        "local.mail" | "local.reply" | "local.check" | "local.open" => mail::change(db, op, p, fx),
        "local.look" | "local.policy" | "local.tidy" | "local.suggest" | "local.seen"
        | "local.again" => schedule::local_change(db, op, p, fx),
        "local.plan" | "local.done" => {
            let c = db.chat(cid)?;
            ensure!(
                matches!(c.s("kind"), "chat" | "home")&&!c.yes("closed")&&!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running' AND purpose='look'",[cid])?,
                "個人の会話を指定してください"
            );
            let id = db.add(
                cid,
                "import",
                p.field("body", 64000)?,
                false,
                &json!({"purpose":op.trim_start_matches("local.")}),
            )?;
            if p["card"].is_object() {
                db.exec(
                    "UPDATE messages SET card=? WHERE id=?",
                    params![p["card"], id],
                )?;
                return Ok(
                    json!({"messageId":id,"message":if op.ends_with("plan"){"取り込み計画を表示しました。ここで止めて利用者の選択を待ってください。"}else{"結果を表示しました。休止中の予定は移行元を停止した後で有効にしてください。"},"card":p["card"]}),
                );
            }
            Ok(json!({"message":id}))
        }
        "local.session" => catalog::session(db, p, fx),
        "local.adopt" => {
            let old = db.chat(cid)?;
            let upstream = p["replacedSessionId"].is_string();
            let target = p.field("next", 128)?;
            let bot = db.bot(old.s("bot"))?;
            let eligible=old["kind"]=="home" && !old.yes("closed") && !bot.yes("archived")
                && db.has("SELECT 1 FROM chats WHERE id=? AND bot=? AND kind='chat' AND closed=0 AND room IS NULL AND cwd=?",
                   params![target,old["bot"],bot["home"]])?;
            if !eligible && upstream {
                return Ok(json!({"adopted":false}));
            }
            ensure!(eligible, "同じ担当の通常の会話を選んでください");
            let new = db.chat(target)?;
            chats::replaceable(db, cid)?;
            ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery IN ('queued','held','running')", [new.s("id")])?, "作業中の会話です");
            db.exec(
                "UPDATE chats SET kind='chat',title='以前のホーム' WHERE id=?",
                [cid],
            )?;
            db.exec(
                "UPDATE chats SET kind='home',title='ホームチャット',tab_hidden=0 WHERE id=?",
                [new.s("id")],
            )?;
            db.exec(
                "UPDATE bots SET agent=?,model=?,revision=revision+1 WHERE id=?",
                params![new["agent"], new["model"], old["bot"]],
            )?;
            chats::hand_over(db, cid, new.s("id"), fx)?;
            rooms::stop(db, &old, fx)?;
            store::manifest(&db.bot(old.s("bot"))?)?;
            if upstream {
                Ok(json!({"adopted":true}))
            } else {
                Ok(json!({"adopted":true,"chat":new["id"]}))
            }
        }
        "local.kickoff" => {
            let c = db.one(
                "SELECT * FROM chats WHERE bot=? AND kind='home'",
                [p.s("bot")],
            )?;
            Ok(json!({"retried":chats::retry_kickoff(db,c.s("id"),true,fx)?}))
        }
        "local.rename" => {
            ensure!(
                db.exec(
                    "UPDATE rooms SET name=?,untitled=0 WHERE main IS NOT NULL AND id=?",
                    params![p.field("name", 150)?, p["room"]]
                )? == 1,
                "スレッドを選んでください"
            );
            db.exec(
                "UPDATE chats SET title=? WHERE room=?",
                params![p["name"], p["room"]],
            )?;
            let main = db.one("SELECT main FROM rooms WHERE id=?", params![p["room"]])?;
            Ok(json!({"group":group::profile(db,main.s("main"))?}))
        }
        "local.forget" => {
            ensure!(!cid.is_empty(), "作業していた会話を指定してください");
            let c = db.chat(cid)?;
            let active=db.has("SELECT 1 FROM messages WHERE chat=? AND id>max(?,coalesce(?,0)) AND role IN ('owner','agent','automation','peer')",params![cid,c["work_since"],c["launch"]])?;
            let n = db.exec("DELETE FROM workspaces WHERE chat=?", [cid])?;
            db.exec(
                "UPDATE chats SET work_since=(SELECT coalesce(max(id),0) FROM messages) WHERE id=?",
                [cid],
            )?;
            Ok(json!({"forgotten":active||n>0}))
        }
        "local.workerStop" | "local.dockStop" => {
            let c = db.chat(p.s("worker"))?;
            ensure!(c["kind"] == "worker", "Worker を指定してください");
            if op == "local.dockStop" {
                let d = dock::result(db, p)?;
                if let Some(request) = p["requestId"].as_str()
                    && db.exec(
                        "INSERT OR IGNORE INTO dock_stop VALUES(?,?)",
                        params![d["id"], text(request, 256)?],
                    )? == 0
                {
                    return Ok(
                        json!({"stopped":true,"replay":true,"alreadySettled":true,"processAction":"none"}),
                    );
                }
            }
            {
                let settled = db.has(
                    "SELECT 1 FROM dispatches WHERE worker=? AND ended IS NOT NULL AND id=?",
                    params![c["id"], p["id"]],
                )?;
                if settled && c["address"].is_null() && c["token"].is_null() {
                    return Ok(
                        json!({"stopped":true,"alreadySettled":true,"processAction":"none"}),
                    );
                }
                dock::stop_tree(db, c.s("id"), fx)?;
                Ok(
                    json!({"stopped":true,"dispatchId":p["id"],"alreadySettled":settled,"processAction":if c["address"].is_string(){"closed_agent_terminal"}else{"none"}}),
                )
            }
        }
        _ => bail!("対象外の操作です"),
    }
}

fn grouped_sources(db: &Store) -> Result<V> {
    let mut grouped: Vec<V> = vec![];
    for entry in sources(db)?["sources"].as_array().unwrap() {
        let app = entry.s("app").to_lowercase();
        let path = Path::new(entry.s("path"));
        let mut bot = entry.clone();
        bot["id"] = json!(path.file_name().and_then(|x| x.to_str()).unwrap_or("main"));
        bot["agent"] = bot["id"].clone();
        bot["absolutePath"] = json!(path);
        if let Some(i) = entry["imported"].as_array().and_then(|a| a.first()) {
            bot["importedAs"] = json!({"botId":i["bot"],"name":i["name"]});
        }
        if let Some(row) = grouped.iter_mut().find(|r| r["app"] == app) {
            row["bots"].as_array_mut().unwrap().push(bot);
        } else {
            let folder = path.parent().unwrap_or(path);
            grouped.push(json!({"app":app,"home":folder,"bots":[bot]}));
        }
    }
    Ok(json!({"sources":grouped}))
}

pub fn import_card(kind: &str, record: &V, bot: &str) -> Result<V> {
    let app = record.field("app", 60)?;
    let name = record.field("name", 120)?;
    let mut body = json!({"kind":"status","presentation":format!("bot-import-{kind}")});
    let mut lines = vec![];
    let key = if kind == "plan" {
        let items = record["items"]
            .as_array()
            .context("計画の項目を指定してください")?;
        ensure!(
            (1..=40).contains(&items.len())
                && (record["again"].is_null() || record["again"].is_boolean()),
            "計画の項目数を確認してください"
        );
        lines.push(format!("{app} から {name} を取り込む計画"));
        for item in items {
            ensure!(
                matches!(item.s("group"), "comes" | "changed" | "already" | "stays"),
                "項目の分類を確認してください"
            );
        }
        for (group, title) in [
            ("comes", "そのまま取り込む"),
            ("changed", "変更して取り込む"),
            ("already", "取り込み済み"),
            ("stays", "移行元に残す"),
        ] {
            for (i, row) in items.iter().filter(|r| r["group"] == group).enumerate() {
                if i == 0 {
                    lines.push(title.into());
                }
                let to = if row["to"].is_null() {
                    String::new()
                } else {
                    format!(" → {}", row.field("to", 80)?)
                };
                lines.push(format!(
                    "- {}{to}　{}",
                    row.field("what", 120)?,
                    row.field("why", 240)?
                ));
            }
        }
        lines.push("取り込む項目を選び、この会話で返答してください。".into());
        "botImportPlan"
    } else {
        let created = record["created"]
            .as_array()
            .context("取り込み結果を確認してください")?;
        let stayed = record["stayed"]
            .as_array()
            .context("残した項目を確認してください")?;
        let count = record["paused"]
            .as_u64()
            .context("休止数を確認してください")?;
        ensure!(
            created.len() <= 12 && stayed.len() <= 12 && count <= 500,
            "取り込んだ件数を確認してください"
        );
        lines.push(format!("{app} から {name} を取り込みました"));
        for row in created {
            ensure!(
                matches!(
                    row.s("kind"),
                    "soul" | "memory" | "abilities" | "automations" | "tools" | "other"
                ),
                "結果の種別を確認してください"
            );
            let detail = if row["detail"].is_null() {
                ""
            } else {
                row.field("detail", 200)?
            };
            lines.push(format!("- {}　{detail}", row.field("what", 80)?));
        }
        if !stayed.is_empty() {
            let rows = stayed
                .iter()
                .map(|s| text(s.as_str().unwrap_or(""), 80))
                .collect::<Result<Vec<_>>>()?;
            lines.push(format!("{app} に残した項目　{}", rows.join("、")));
        }
        if count > 0 {
            lines.push(format!(
                "予定 {count} 件を休止しました。{app} 側を停止した後に有効にしてください。"
            ));
        }
        "botImportDone"
    };
    body["text"] = json!(lines.join("\n"));
    body[key] = record.clone();
    body[key]["botId"] = json!(bot);
    Ok(body)
}
