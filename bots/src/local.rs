//! Local commands for the Windows mod and the owner's terminal.
//! The transport is process + JSON. The restricted agent mailbox is in turns.rs.
use super::*;

pub(crate) fn notes_request(method: &str) -> bool {
    method.starts_with("bots.memory.") || method.starts_with("bots.tidyUp.")
        || matches!(method, "note.read" | "note.save" | "history" | "memory.draft" | "memory.edit"
            | "memory.forget" | "memory.undo" | "tidy.undo" | "local.tidy" | "local.look" | "local.policy"
            | "bots.lookAround.lookNow" | "bots.lookAround.set" | "suggestion.accept" | "suggestion.dismiss"
            | "bots.suggestions.start" | "bots.suggestions.dismiss" | "suggestion.start" | "bots.upNext.seen" | "local.seen")
}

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
                "orchestration_migration_required: reason=command_retired effectsApplied=false requiredContractVersion=1. この計画操作は廃止されています。操作は実行されませんでした。Pod の案内は skills get orchestration --full で確認できます"
            )));
        }
        "bots.templates.suggest" => {
            return Some(Ok(
                json!({"ok":false,"error":"Bot suggestions were removed. Update Orca on this computer."}),
            ));
        }
        "bots.createOffer" => "offer.create",
        "bots.offer.answer" => "offer.answer",
        "bots.links.list" | "bots.links.unlink" => return Some(connectors::accounts(db,op,p)),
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
        "bots.chats.close" => {
            if p["chatIds"].is_null() {
                args["chatIds"] = json!([p["chat"]]);
            }
            "chat.batch-close"
        },
        "bots.chats.seen" if p["sessionIds"].is_array() => "chat.batch-seen",
        "bots.chats.seen" => "chat.seen",
        "bots.chats.unseen" => return Some(Ok(json!({"unseen":{}}))),
        "bots.chats.search" => {
            args["chatSearch"] = json!(true);
            "search"
        }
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
        "bots.import.plan" | "bots.import.done" | "local.plan" | "local.done" =>
            return Some(Err(anyhow!("本人の実行中の会話から取り込みを依頼してください"))),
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
        "bots.tools.connect" if p.yes("login") => return Some(mcp::codex_login::start(db,p)),
        "bots.tools.loginStatus" | "bots.tools.cancelLogin" => return Some(mcp::codex_login::status(db,p,op=="bots.tools.cancelLogin")),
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
            args["retainOnly"] = json!(op.ends_with("Retain"));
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
    if matches!(op,"automation.runNow"|"automation.rerun") && !args["clientWriteId"].is_null() {
        let key = match args.field("clientWriteId", 200) {
            Ok(k) => k,
            Err(e) => return Some(Err(e)),
        };
        args["requestId"] = json!(format!("{op}/{key}"));
        return Some(mail::execute(db, op, action, &mut args));
    }
    if op.starts_with("orchestration.") {
        return Some(mail::execute(db, op, action, &mut args));
    }
    Some(db.call(action, &args))
}
pub use crate::queries::read;
pub fn sources(db: &Store) -> Result<V> {
    ensure!(db.features()?.bots,"この実行先の Bots はオフです");
    let mut result = files::discover()?;
    for s in result["sources"].as_array_mut().unwrap() {
        s["imported"] = json!(db.rows(
            "SELECT b.id AS bot,b.name,coalesce(i.created,b.created) AS created
             FROM bots b LEFT JOIN imports i ON i.bot=b.id AND i.folder=?1
             WHERE i.bot IS NOT NULL OR (json_valid(b.preferences)
                AND json_extract(b.preferences,'$.importedFrom.path')=?1
                AND json_extract(b.preferences,'$.importedFrom.app')=?2)
             ORDER BY created,b.id",
            params![s["path"],s.s("app").to_lowercase()],
        )?);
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
            let epoch = Uuid::parse_str(b.s("id"))?.to_string();
            let generated = !p["pictureRevision"].is_null();
            ensure!(
                (!generated && p["expectedAvatarEpoch"].is_null())
                    || (p["pictureRevision"] == b["avatar_revision"] && p["expectedAvatarEpoch"] == epoch),
                "bot_avatar_changed: ボットの画像が変わりました"
            );
            let data = STANDARD.decode(p.field("png", 2796204)?)?;
            ensure!(
                package::avatar(&data)
                    && u32::from_be_bytes(data[16..20].try_into()?) >= 512
                    && data.ends_with(b"IEND\xaeB\x60\x82"),
                "512〜2000ピクセルの正方形の PNG を指定してください"
            );
            let name = files::store_portrait(p, &data)?;
            let previous = catalog::avatar(&b);
            let mascot = generated.then_some(previous).filter(|value| value.as_str()
                .is_some_and(|avatar| avatar.starts_with("mascot:")));
            db.exec(
                "UPDATE bots SET portrait=?,avatar_png=?,emoji='',avatar_revision=avatar_revision+1,revision=revision+1,
                 preferences=json_patch(coalesce(preferences,'{}'),?) WHERE id=?",
                params![name, p["png"], json!({"generatedOverMascot":mascot}), b["id"]],
            )?;
            store::manifest(&db.bot(b.s("id"))?)?;
            Ok(
                json!({"portrait":name,"avatar":format!("upload:{name}"),"avatarRevision":b.n("avatar_revision")+1,"avatarEpoch":Uuid::parse_str(b.s("id"))?.to_string()}),
            )
        }
        "local.run" | "local.run-stop" | "local.task" | "local.progress" | "local.dispatch"
        | "local.bind" => runs::change(db, op, p, fx),
        "local.acks" => {
            rooms::verify_origin(db,p)?;
            let entries = p["settlements"]
                .as_array()
                .context("報告を指定してください")?;
            ensure!(
                entries.len() <= 1000 && p["ack"].is_boolean(),
                "報告と既読の指定を確認してください"
            );
            ensure!(entries.iter().all(|e| e.s("dispatchId").parse::<i64>().is_ok()
                && e["on"].is_null() && e["onClient"].is_null() && e["remote"].is_null()),
                "remote_owner_actions_unsupported: 別の実行先の報告が含まれています");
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
        "local.worker" => {
            mail::reserve_start(db,p)?;
            workers::start(db,p,fx)
        }
        "local.items" => items::write(db, p, fx),
        "local.tools" => mcp::change(db, p),

        "local.brief" => work::brief(db, p),
        "local.mail" | "local.reply" | "local.check" | "local.open" => mail::change(db, op, p, fx),
        "local.look" | "local.policy" | "local.tidy" | "local.suggest" | "local.seen"
        | "local.again" => schedule::local_change(db, op, p, fx),
        "local.session" => catalog::session(db, p, fx),
        "local.adopt" => {
            let old = db.chat(cid)?;
            let upstream = p["replacedSessionId"].is_string();
            let bot = db.bot(old.s("bot"))?;
            let continued;
            let target = if p.yes("continueHome") {
                ensure!(!upstream && p["next"].is_null() && old["kind"]=="home" && old["bot"]==p["bot"]
                    && old["cwd"]==bot["home"] && p["expectedRevision"]==bot["revision"], "元のホームが変更されました");
                let last = db.one("SELECT max(id) AS id FROM messages WHERE chat=? AND role IN ('owner','agent')",[cid])?;
                ensure!(last["id"].is_number() && last["id"] == p["expectedLast"], "直近の返答を確認してください");
                // The branch and its adoption share a write transaction. A
                // stale source, failed stop or failed copy leaves no spare tab.
                continued = rooms::change(db, "chat.fork", &json!({"chat":cid,"id":last["id"],
                    "expectedEnvironment":p["expectedEnvironment"],"expectedRoot":p["expectedRoot"]}), fx)?;
                continued.field("chat",128)?
            } else {
                p.field("next", 128)?
            };
            let eligible=old["kind"]=="home" && !old.yes("closed") && !bot.yes("archived") && !bot.yes("paused")
                && !context::github_chat(db, target)?
                && (p["bot"].is_null() || p["bot"] == old["bot"])
                && db.has("SELECT 1 FROM chats WHERE id=? AND bot=? AND kind='chat' AND closed=0 AND room IS NULL AND cwd=? AND tab_hidden=0",
                   params![target,old["bot"],bot["home"]])?;
            if !eligible && upstream {
                return Ok(json!({"adopted":false}));
            }
            ensure!(eligible, "同じ担当の通常の会話を選んでください");
            let new = db.chat(target)?;
            if !p.yes("continueHome") && (!upstream && (p["expectedEnvironment"].is_string() || p["expectedRoot"].is_string())
                || p.get("expectedRevision").is_some() || p.get("expectedAgent").is_some()) {
                ensure!(p["expectedRevision"] == bot["revision"] && p["expectedAgent"] == new["agent"],
                    "ボットまたは採用先の Agent が変更されました。もう一度確認してください");
            }
            provider::validate(new.s("agent"))?;
            ensure!(provider::permits_switch(bot.s("agent"),new.s("agent"),bot.s("permission")), "ホームの権限を引き継げません");
            let previous = provider::settings(&old, &bot, &V::Null);
            let selected = provider::settings(&new, &bot, &V::Null);
            let mode = if provider::permission_rank(previous.s("permission")) < provider::permission_rank(selected.s("permission")) {
                previous.s("permission")
            } else {
                selected.s("permission")
            };
            if mode != bot.s("permission") {
                ensure!(provider::permits(new.s("agent"),mode),"以前のホームの権限を引き継げません");
                db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES('chat.permission/'||?,?)",params![target,mode])?;
            }
            let items=chats::replaceable(db, cid)?;
            ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery IN ('queued','held','running')", [new.s("id")])?, "作業中の会話です");
            db.exec(
                "UPDATE chats SET kind='chat',title='以前のホーム',tab_hidden=1 WHERE id=?",
                [cid],
            )?;
            db.exec(
                "UPDATE chats SET kind='home',title='ホームチャット',tab_hidden=0 WHERE id=?",
                [new.s("id")],
            )?;
            db.exec(
                "UPDATE bots SET agent=?1,model=CASE WHEN agent=?1 THEN model ELSE '' END,
                  effort=CASE WHEN agent=?1 THEN effort ELSE '' END,revision=revision+1 WHERE id=?2",
                params![new["agent"], old["bot"]],
            )?;
            if new["agent"] != bot["agent"] {
                jobs::follow_agent(db,old.s("bot"),new.s("agent"));
                look::on_switch(db,old.s("bot"),new.s("agent"))?;
                chats::set_tier(db, &format!("bot.speed/{}",old.s("bot")),new.s("agent"), &V::Null)?;
            }
            store::home_permissions::transfer(db,&bot,&old,target,
                !p.yes("continueHome") && new["permission_choice"].is_string())?;
            let actual = provider::settings(&db.chat(target)?, &db.bot(old.s("bot"))?, &V::Null);
            ensure!(provider::permission_rank(actual.s("permission")) <= provider::permission_rank(mode), "以前のホームの権限を引き継げません");
            runtime::stop_before_close(db, &old)?;
            chats::hand_over(db, cid, new.s("id"), &items, fx)?;
            rooms::finish_close(db, &old, fx)?;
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
            ensure!(p["expectedChat"].is_null() || c["id"]==p["expectedChat"],"ホームが変更されました");
            Ok(json!({"retried":chats::retry_kickoff(db,c.s("id"),true,fx)?}))
        }
        "local.rename" => {
            rooms::verify_origin(db, p)?;
            ensure!(db.features()?.bots, "この実行先の Bots はオフです");
            ensure!(rooms::active_group_room(db, p.s("room"))?, "グループがありません");
            let name = rooms::thread_name(p["name"].as_str().context("スレッドに名前を付けてください")?)?;
            ensure!(
                db.exec(
                    "UPDATE rooms SET name=?,untitled=0 WHERE main IS NOT NULL AND id=? AND archived=0
                     AND (?3 IS NULL OR (main=?3 AND id=?4))",
                    params![name, p["room"], p["groupId"], p["threadId"]]
                )? == 1,
                "スレッドを選んでください"
            );
            let main = db.one("SELECT main FROM rooms WHERE id=?", params![p["room"]])?;
            let warnings = rooms::sync_group_chat_names(db, main.s("main"))?;
            Ok(rooms::with_group_warnings(json!({"group":group::profile(db,main.s("main"))?}), warnings))
        }
        "local.forget" => {
            if cid.is_empty() { return Ok(json!({"forgotten":false})); }
            let c = db.chat(cid)?;
            ensure!(p["bot"].is_null() || p["bot"]==c["bot"], "別の会話の作業です");
            if let Some(expected) = p.get("expectedWork") {
                let entry=db.one("SELECT space,folder,created,handoff FROM workspaces WHERE chat=?", [cid])?;
                ensure!(["space","folder","created","handoff"].iter().all(|k| entry[*k]==expected[*k]),
                    "引継ぎ先が変わりました。もう一度確認してください");
            }
            let closed=chats::close_work(db,cid,"owner_reset")?;
            let peers=db.exec("INSERT OR IGNORE INTO settings(name,value)
                SELECT 'work.peer.closed/'||q.request, json_object('at',?2)
                FROM peer_questions q JOIN items i ON i.id=q.item
                WHERE i.chat=?1 AND i.personal=0",params![cid,now()])?;
            let n = db.exec("DELETE FROM workspaces WHERE chat=?", [cid])?;
            db.exec(
                "UPDATE chats SET work_since=(SELECT coalesce(max(id),0) FROM messages) WHERE id=?",
                [cid],
            )?;
            Ok(json!({"forgotten":closed>0||n>0||peers>0}))
        }
        "local.workerStop" | "local.dockStop" => {
            rooms::verify_origin(db,p)?;
            if p["worker"].is_null() && op == "local.workerStop" {
                return dock::stop_context(db,p);
            }
            let d = dock::result(db,p)?;
            if op == "local.dockStop" {
                ensure!(p["chat"] == d["parent"], "担当の起点が変わりました");
                if let Some(mid)=p.get("runningMessage"){
                    ensure!(mid.is_i64() && db.has("SELECT 1 FROM messages WHERE id=? AND chat=? AND delivery='running'",
                        params![mid,d["worker"]])?,"実行中の依頼が変わりました");
                }
            }
            let c = db.chat(d.s("worker"))?;
            if d["ended"].is_number() {
                // A stop can race a report while the terminal is still in
                // its grace period. Invalidate stale activity, never kill it.
                if op=="local.workerStop" && c["address"].is_string() && d["release_at"].is_number() {
                    db.exec("UPDATE dock_revision SET value=value+1 WHERE id=1",[])?;
                }
                return Ok(json!({"stopped":true,"alreadySettled":true,"processAction":"none"}));
            }
            ensure!(c["kind"] == "worker" && c["item"] == d["item"] && c["parent"] == d["parent"],
                "担当の委任が変わりました");
            ensure!(!db.has("SELECT 1 FROM dispatches WHERE worker=? AND id>?",params![d["worker"],d["id"]])?,
                "担当は別の依頼を開始しました");
            let children = dock::stop_tree(db, c.s("id"), fx)?;
            Ok(json!({"stopped":true,"dispatchId":d["id"],"alreadySettled":false,
                "children":children,"processAction":if c["address"].is_string(){"closed_agent_terminal"}else{"none"}}))
        }
        _ => bail!("対象外の操作です"),
    }
}

fn grouped_sources(db: &Store) -> Result<V> {
    let discovered = sources(db)?;
    let mut grouped = discovered["apps"].as_array().cloned().unwrap_or_default();
    for entry in discovered["sources"].as_array().unwrap() {
        let app = entry.s("app").to_lowercase();
        let path = Path::new(entry.s("path"));
        let mut bot = entry.clone();
        bot["id"] = bot["agent"].clone();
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

// Only invoked after checking a live local CLI caller or the current turn.
pub(super) fn record_import(db:&Store, actor:&V, kind:&str, record:&V) -> Result<V> {
    let cid = actor.field("id",128)?;
    let chat = db.chat(cid)?;
    db.ready(&chat)?;
    ensure!(matches!(chat.s("kind"),"home"|"chat") && chat["room"].is_null()
        && !chat.s("bot").starts_with("project:") && actor["bot"]==chat["bot"]
        && actor["token"]==chat["token"] && !chat.s("token").is_empty()
        && !db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running' AND purpose IN ('look','tidy')",[cid])?,
        "本人の個別の会話で取り込んでください");
    let card = import_card(kind,record,chat.s("bot"))?;
    let id=db.add(cid,"import",card.field("text",64000)?,false,&json!({"purpose":kind}))?;
    db.exec("UPDATE messages SET card=? WHERE id=?",params![card,id])?;
    Ok(json!({"messageId":id,"message":if kind=="plan"{"取り込み計画を表示しました。ここで止めて利用者の選択を待ってください。"}else{"結果を表示しました。休止中の予定は移行元を停止した後で有効にしてください。"},"card":card}))
}

pub fn import_card(kind: &str, record: &V, bot: &str) -> Result<V> {
    fn line(value: &V, max: usize) -> Result<&str> {
        let value = value.as_str().context("取り込みカードに文字列が必要です")?.trim();
        ensure!(!value.is_empty() && !value.contains('\0') && value.encode_utf16().count() <= max,
            "取り込みカードの文字数を確認してください（1～{max}）");
        Ok(value)
    }
    ensure!(matches!(kind, "plan" | "done"), "取り込みカードの種類を確認してください");
    let app = line(&record["app"], 60)?;
    let name = line(&record["name"], 120)?;
    // Only the owner's send transaction can add selected to a plan.
    let mut clean = json!({"app":app,"name":name,"botId":bot});
    let mut body = json!({"kind":"status","presentation":format!("bot-import-{kind}")});
    let mut lines = vec![];
    let key = if kind == "plan" {
        let items = record["items"]
            .as_array()
            .context("計画の項目を指定してください")?;
        ensure!(
            (1..=40).contains(&items.len())
                && record.get("again").is_none_or(V::is_boolean),
            "計画の項目数を確認してください"
        );
        lines.push(format!("{app} から {name} を取り込む計画"));
        if let Some(again) = record.get("again") {
            clean["again"] = again.clone();
        }
        let mut checked = Vec::new();
        for (index, item) in items.iter().enumerate() {
            ensure!(matches!(item.s("group"), "comes" | "changed" | "already" | "stays"),
                "{}行目の分類を確認してください", index + 1);
            let mut row = json!({"group":item["group"]});
            for (key,max) in [("what",120), ("why",240), ("to",80)] {
                if key == "to" && item.get(key).is_none() { continue; }
                row[key] = json!(line(&item[key],max).with_context(||format!("{}行目の {key}",index+1))?);
            }
            checked.push(row);
        }
        for (group, title) in [
            ("comes", "そのまま取り込む"),
            ("changed", "変更して取り込む"),
            ("already", "取り込み済み"),
            ("stays", "移行元に残す"),
        ] {
            for (i, row) in checked.iter().filter(|r| r["group"] == group).enumerate() {
                if i == 0 {
                    lines.push(title.into());
                }
                let to = if row["to"].is_null() {
                    String::new()
                } else {
                    format!(" → {}", row.s("to"))
                };
                lines.push(format!(
                    "- {}{to}　{}",
                    row.s("what"),
                    row.s("why")
                ));
            }
        }
        lines.push("取り込む項目を選び、この会話で返答してください。".into());
        clean["items"] = json!(checked);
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
        let mut checked = Vec::new();
        for (index,row) in created.iter().enumerate() {
            ensure!(
                matches!(
                    row.s("kind"),
                    "soul" | "memory" | "abilities" | "automations" | "tools" | "other"
                ),
                "{}行目の結果の種別を確認してください",index+1
            );
            let what = line(&row["what"],80).with_context(||format!("{}行目の what",index+1))?;
            let mut item = json!({"kind":row["kind"],"what":what});
            if let Some(detail) = row.get("detail") {
                item["detail"] = json!(line(detail,200).with_context(||format!("{}行目の detail",index+1))?);
            }
            lines.push(format!("- {what}　{}", item.s("detail")));
            checked.push(item);
        }
        let rows = stayed.iter().map(|s|line(s,80)).collect::<Result<Vec<_>>>()?;
        clean["stayed"] = json!(rows);
        clean["paused"] = json!(count);
        clean["created"] = json!(checked);
        if !stayed.is_empty() {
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
    body[key] = clean;
    Ok(body)
}

// Record the selected indexes on the displayed plan in the owner's send transaction.
pub(super) fn select_import(db: &Store, chat: &V, p: &V) -> Result<()> {
    let plan = p["importPlan"].as_i64().context("取り込み計画を確認してください")?;
    let cid = chat.s("id");
    let row = db.one(
        "SELECT card FROM messages WHERE id=?1 AND chat=?2 AND role='import' AND purpose='plan'
         AND NOT EXISTS (SELECT 1 FROM messages WHERE chat=?2 AND id>?1 AND role='owner')",
        params![plan, cid],
    )?;
    let mut card: V = serde_json::from_str(row.s("card"))?;
    let data = &mut card["botImportPlan"];
    ensure!(data["botId"] == chat["bot"] && data["selected"].is_null(),
        "取り込み計画の宛先か状態が変わりました");
    let items = data["items"].as_array().context("項目が見つかりません")?;
    let selected = p["selected"].as_array().context("取り込む項目を指定してください")?;
    let mut expected = vec![];
    let mut dropped = vec![];
    for (index, item) in items.iter().enumerate() {
        if matches!(item.s("group"), "comes" | "changed") {
            if selected.contains(&json!(index)) { expected.push(json!(index)); }
            else { dropped.push(item.s("what")); }
        }
    }
    ensure!(!expected.is_empty() && expected == *selected, "取り込む項目を確認してください");
    let body = if dropped.is_empty() {
        "計画どおりすべて取り込んでください。".to_string()
    } else {
        format!("選択した項目を取り込んでください。次の項目は除外してください。\n{}", dropped.join("\n"))
    };
    ensure!(p["body"] == body, "取り込み対象が変わりました");
    data["selected"] = json!(expected);
    db.exec("UPDATE messages SET card=? WHERE id=? AND chat=?", params![card, plan, cid])?;
    Ok(())
}
