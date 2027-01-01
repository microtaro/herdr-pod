//! A queued selection belongs to one owner input. Never copy launch arguments,
//! a model, or a provider session from another agent.
use super::*;

pub(super) fn explicit<'a>(p: &'a V) -> Option<&'a str> {
    p["targetSelection"]["agent"]
        .as_str()
        .or_else(|| p["targetAgent"].as_str())
}

pub(super) fn candidate(c: &V, b: &V, agent: &str) -> Result<V> {
    provider::validate(agent)?;
    ensure!(
        c["switch_permission"].is_null(),
        "Agent の切替を確認してください"
    );
    let options = provider::settings(c, b, &V::Null);
    let permission = options.s("permission");
    ensure!(
        provider::permits_switch(c.s("agent"), agent, permission)
            && (permission != "read" || agents::readable(agent)),
        "現在の権限を引き継げません"
    );
    if c["agent"] == agent {
        return Ok(c.clone());
    }
    let mut next = c.clone();
    next["agent"] = json!(agent);
    next["model"] = json!("");
    next["agent_effort"] = json!("");
    next["service_tier"] = V::Null;
    next["launch_arguments"] = json!("[]");
    ensure!(
        settings(&next, b).1 == permission,
        "切替後の権限が変わります"
    );
    Ok(next)
}
pub(super) fn check(db: &Store, c: &V, b: &V, agent: &str) -> Result<()> {
    candidate(c, b, agent)?;
    ensure!(
        platform::program(agents::launch(agent).0).is_some(),
        "切替先の Agent が見つかりません"
    );
    ensure!(
        !context::github_chat(db, c.s("id"))?,
        "連携中は Agent を切り替えられません"
    );
    Ok(())
}
pub(super) fn available(db: &Store, c: &V, b: &V, agent: &str, command: bool) -> Result<()> {
    ensure!(!command, "担当を指定したコマンドは送信できません");
    check(db, c, b, agent)?;
    if c["agent"] != agent {
        ensure!(!db.has("SELECT 1 FROM dispatches WHERE parent=?1 AND state IN ('running','waiting')
            UNION ALL SELECT 1 FROM messages WHERE chat=?1 AND delivery IN ('running','held','queued') AND
            (purpose IN ('look','tidy') OR delivery='held' OR steer=2)",[c.s("id")])?,
            "担当の作業が完了してから切り替えてください");
    }
    Ok(())
}
pub(super) fn validate(db: &Store, c: &V, p: &V) -> Result<()> {
    if p["targetSelection"].is_null() && p["targetAgent"].is_null() {
        return Ok(());
    }
    let selected = explicit(p).context("Agent を指定してください")?;
    ensure!(
        p["expectedEnvironment"].is_string()
            && p["expectedRoot"].is_string()
            && p["botId"] == c["bot"]
            && p["expectedChat"]["effectivePermission"].is_string()
            && p["expectedChat"]["botRevision"].is_i64()
            && !p.s("body").trim_start().starts_with('/')
            && p["targetSelection"]["options"].is_null()
            && p["targetSelection"]["permissionMode"].is_null()
            && (p["targetAgent"].is_null() || p["targetAgent"] == selected)
            && (p["options"].is_null() || p["expectedChat"]["interactionVersion"].is_i64()
                && c["agent"]==selected && p["optionsAgent"]==selected
                && p["targetSelection"]==json!({"agent":selected})
                && p["options"]==json!({"interactionMode":"plan"}))
            && p["permissionMode"].is_null()
            && [
                "caller",
                "callerSessionId",
                "viewerChat",
                "botToken",
                "localCaller"
            ]
            .iter()
            .all(|k| p[*k].is_null()),
        "会話と権限を確認して Agent を選び直してください"
    );
    store::composer::verify_selection(db, c, p)?;
    check(db, c, &db.bot(c.s("bot"))?, selected)
}
pub(crate) fn switch(db: &Store, c: &mut V, b: &V, m: &V, release: impl FnOnce()) -> Result<()> {
    if !personal(c) || !ordinary(m) {
        return Ok(());
    }
    let Some(card) = db
        .rows(
            "SELECT agent,permission FROM queue_cards WHERE message=? AND explicit=1",
            [m.n("id")],
        )?
        .pop()
    else {
        return Ok(());
    };
    let agent = card.s("agent");
    check(db, c, b, agent)?;
    if c["agent"] == agent {
        return Ok(());
    }
    ensure!(
        !command(m)
            && !db.has(
                "SELECT 1 FROM messages WHERE chat=? AND delivery='running'",
                [c.s("id")]
            )?,
        "ほかの作業が残っています"
    );
    // An earlier queued selection may have changed Agent in the meantime.
    // Restore only the model admitted for this explicit Plan destination.
    let model=if m["interaction_mode"]=="plan" && m["interaction_agent"]==agent {
        m.s("interaction_model")
    } else { "" };
    release();
    chats::switch_provider(db, c, agent, model, Some(""), Some(m.n("id")))?;
    *c = db.chat(c.s("id"))?;
    ensure!(
        provider::permission_rank(&settings(c, b).1)
            <= provider::permission_rank(card.s("permission")),
        "受付時の権限を超えています"
    );
    Ok(())
}
