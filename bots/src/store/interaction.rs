//! The next personal send uses the owner's saved mode. Neither a provider
//! report nor a queued message changes the choice in a different window.
use super::*;

fn switching(db: &Store, c: &V) -> Result<bool> {
    db.has("SELECT 1 FROM settings WHERE name IN
        ('chat.target/'||?1,'chat.switch/'||?1,'chat.blockedSwitch/'||?1)", [c.s("id")])
}

pub(crate) fn snapshot(db: &Store, c: &V) -> Result<Option<V>> {
    if !matches!(c.s("agent"), "claude" | "codex")
        || !matches!(c.s("kind"), "home" | "chat") || !c["room"].is_null()
        || c.s("bot").starts_with("project:") || c.yes("closed")
        || context::github_chat(db,c.s("id"))? {
        return Ok(None);
    }
    let b = db.bot(c.s("bot"))?;
    let settings = provider::settings(c,&b,&V::Null);
    let ready = !b.yes("paused") && !b.yes("archived") && !switching(db,c)?;
    let enabled = ready && settings["permission"] != "read"
        && matches!(settings.s("launchArgs"), "" | "[]")
        && (c["agent"] != "codex" || !settings.s("model").trim().is_empty());
    Ok(Some(json!({"chat":c["id"],"agent":c["agent"],"version":c["plan_version"],
        "mode":c["plan_mode"].as_str().unwrap_or("default"),
        "enabled":enabled,"canExit":ready && c["plan_mode"]=="plan"})))
}

fn verify(db: &Store, c: &V, p: &V) -> Result<()> {
    offers::owner(p)?;
    p.field("expectedEnvironment",128)?;
    p.field("expectedRoot",32000)?;
    rooms::verify_origin(db,p)?;
    let expected = &p["expectedChat"];
    ensure!(p["botId"]==c["bot"] && expected["botRevision"].is_i64()
        && expected["effectivePermission"].is_string()
        && ["model","agent_effort","service_tier","permission_choice"].iter()
            .all(|k| expected.get(*k).is_some())
        && expected["interactionVersion"].is_i64()
        && expected["interactionVersion"]==c["plan_version"],
        "計画モードまたは会話の設定が変更されました。会話を開き直してください");
    composer::verify_selection(db,c,p)
}

pub(crate) fn set(db: &Store, p: &V) -> Result<V> {
    let c = db.chat(p.field("chat",128)?)?;
    verify(db,&c,p)?;
    db.ready(&c)?;
    let mode = p.field("mode",16)?;
    let current = snapshot(db,&c)?.context("この会話は計画モードに対応していません")?;
    ensure!(matches!(mode,"plan"|"default")
        && (current.yes("enabled") || mode=="default" && current.yes("canExit"))
        && !p.yes("firstMessage") && !p.yes("forceSteer")
        && ["targetSelection","targetAgent","stagedTarget","permissionMode","options","optionsAgent",
            "importPlan","room","attachments","body","references","goalScope"].iter().all(|k| p[*k].is_null()),
        "この会話では計画モードを変更できません");
    ensure!(db.exec("UPDATE chats SET plan_mode=?,plan_version=plan_version+1
        WHERE id=? AND plan_version=? AND closed=0",params![mode,c["id"],c["plan_version"]])?==1,
        "計画モードが変更されました");
    snapshot(db,&db.chat(c.s("id"))?)?.context("計画モードを保存できませんでした")
}

/// Only an answered, live owner's ExitPlanMode request can change the saved
/// choice. A queued turn may have been admitted before a newer selection.
pub(crate) fn answer(db: &Store, row: &V, p: &V) -> Result<()> {
    offers::owner(p)?;
    ensure!(!p.yes("_coordinatorAgent") && row["questions"].is_null()
        && db.has("SELECT 1 FROM chats c JOIN messages m ON m.chat=c.id
            JOIN prompt_receipts pr ON pr.generation=c.token
            WHERE c.id=? AND c.agent='claude' AND c.kind IN ('chat','home') AND c.room IS NULL
            AND c.closed=0 AND m.id=? AND m.delivery='running' AND m.role='owner'
            AND m.interaction_mode='plan' AND m.interaction_agent='claude'
            AND m.interaction_version=? AND pr.prompt=?",
            params![row["chat"],row["message"],row["plan_version"],row["id"]])?,
        "計画の承認先が変更されました");
    // A denial keeps the same selection. Claude may ask again during this
    // turn. A later explicit choice, even Plan again, owns a new version.
    if p.yes("allow") {
        db.exec("UPDATE chats SET plan_mode='default',plan_version=plan_version+1
            WHERE id=? AND plan_mode='plan' AND plan_version=?",
            params![row["chat"],row["plan_version"]])?;
    }
    Ok(())
}

/// The owner rejected a live tool request in this transaction. The new
/// instruction is independent of the mode in which that turn began.
pub(super) fn alternative(db: &Store, row: &V, p: &V) -> Result<(&'static str,V)> {
    let c = db.chat(row.s("chat"))?;
    let body = p.field("alternative",32000)?;
    if c["plan_mode"]!="plan" {
        return Ok(("chat.send",json!({"chat":c["id"],"body":body})));
    }
    offers::owner(p)?;
    ensure!(c["agent"]=="codex" && !p.yes("_coordinatorAgent") && !row.yes("personOnly")
        && p["expectedChat"]==c["id"] && p["expectedMessage"]==row["message"]
        && p["expectedCreated"]==row["created"] && p["expectedRevision"]==1
        && !body.trim_start().starts_with('/') && provider::claude_mode::command("codex",body).is_none()
        && !switching(db,&c)?
        && db.has("SELECT 1 FROM prompt_receipts r JOIN messages m ON m.id=?1
            WHERE r.prompt=?2 AND r.generation=?3 AND m.chat=?4 AND m.delivery='running'",
            params![row["message"],row["id"],c["token"],c["id"]])?,
        "別の指示を送る会話または承認要求が変わりました");
    let b=db.bot(c.s("bot"))?;
    let permission=provider::settings(&c,&b,&V::Null);
    let mut expected=json!({"botRevision":b["revision"],"effectivePermission":permission["permission"],
        "interactionVersion":c["plan_version"]});
    for key in ["session","launch","cwd","agent","model","agent_effort","service_tier","permission_choice"] {
        expected[key]=c[key].clone();
    }
    Ok(("chat.sendChecked",json!({"expectedEnvironment":p["expectedEnvironment"],
        "expectedRoot":p["expectedRoot"],"expectedChat":expected,"botId":c["bot"],
        "chat":c["id"],"body":body,"steer":false,"stagedTarget":null})))
}

/// Bind the original submission before attachment preservation and before
/// deriving the provider options. Do not bind transient delivery preferences
/// or a session id assigned after starting the first turn.
pub(crate) fn receipt(c: &V, p: &V, op: &str) -> Result<Option<String>> {
    let version=&p["expectedChat"]["interactionVersion"];
    if !matches!(op,"chat.sendChecked"|"chat.sendReferenced") || !version.is_i64()
        || p.yes("firstMessage") || !p["importPlan"].is_null() || !p["nonce"].is_string() {
        return Ok(None);
    }
    offers::owner(p)?;
    ensure!(p["botId"]==c["bot"] && p["chat"]==c["id"], "会話の送信先を確認してください");
    let mut data=json!({"method":op,"version":version});
    for key in ["chat","botId","expectedEnvironment","expectedRoot","nonce","body","attachments",
        "references","stagedTarget","targetSelection","targetAgent","permissionMode","options",
        "optionsAgent","goalScope"] {
        data[key]=p[key].clone();
    }
    // Keep pre-skill receipts readable after an upgrade.
    if p["skills"].is_array() { data["skills"]=p["skills"].clone(); }
    Ok(Some(hash(&data.to_string())))
}

/// A prefixed submission has already confirmed its selection. Never repeat
/// that write on a retry (including a withdrawn message's nonce).
pub(crate) fn input(db: &Store, c: &V, p: &V, op: &str) -> Result<Option<V>> {
    let versioned = p["expectedChat"].get("interactionVersion").is_some();
    if !matches!(op,"chat.sendChecked"|"chat.sendReferenced") {
        ensure!(p["options"]["interactionMode"].is_null()
            && !(op=="chat.send" && c["plan_mode"]=="plan"),
            "計画モードは本人の入力欄から送信してください");
        return Ok(None);
    }
    if !versioned {
        // Old clients retain their per-message API only in untouched chats.
        ensure!(c["plan_mode"].is_null() || (!p["stagedTarget"].is_null()
            && p["options"]["interactionMode"].is_null() && !p.s("body").starts_with('/')),
            "計画モードを確認するため会話を開き直してください");
        return Ok(None);
    }
    verify(db,c,p)?;
    let current = snapshot(db,c)?.context("計画モードの送信先を確認してください")?;
    let prefix = provider::claude_mode::command(c.s("agent"),p.s("body"));
    ensure!(p["options"]["interactionMode"].is_null(), "実行指定が重複しています");
    if current["mode"]=="plan" && c["kind"]=="home" && c["switch_permission"].is_string() {
        // A profile edit reserves the next independent post for the new
        // Agent. Keep the old Plan for already accepted turns only.
        ensure!(db.bot(c.s("bot"))?["agent"]!=c["agent"]
            && !db.has("SELECT 1 FROM settings WHERE name='chat.target/'||?",[c.s("id")])?
            && !p.s("body").trim_start().starts_with('/')
            && provider::claude_mode::command("codex",p.s("body")).is_none()
            && !p.yes("firstMessage") && !p.yes("forceSteer")
            && ["stagedTarget","targetSelection","targetAgent","options","optionsAgent",
                "permissionMode","importPlan","goalScope"].iter().all(|k| p[*k].is_null()),
            "切替先に送る通常の文を確認してください");
        return Ok(None);
    }
    if let Some((mode,text))=prefix {
        ensure!(!text.trim().is_empty() && !text.trim_start().starts_with('/')
            && current["mode"]==mode && c["plan_mode"]==mode,
            "計画モードを確認してから本文を送ってください");
    } else if current["mode"]!="plan"
        || p["stagedTarget"].is_string()
        || p["targetSelection"]["agent"].as_str().is_some_and(|a| a!=c.s("agent"))
        || mentions::command(p.s("body")).is_some() {
        return Ok(None);
    }
    ensure!(current.yes("enabled") && p["options"].is_null() && p["optionsAgent"].is_null(),
        "計画モードの実行条件が変わりました。会話の設定を確認してください");
    let mut send = p.clone();
    send["optionsAgent"] = c["agent"].clone();
    send["options"] = json!({"interactionMode":current["mode"]});
    Ok(Some(send))
}
