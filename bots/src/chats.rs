//! Owner chat actions, local session addressing and grouped search.
use super::*;

// The permission picker is independent of changes to the launch configuration.
// A null value explicitly resumes following the configured default.
fn permission_only(p: &V, stage: bool) -> bool {
    !stage
        && p.get("permission").is_some_and(|v| v.is_null() || v.is_string())
        && ["agent", "model", "effort", "serviceTier", "adoptModel"]
            .iter()
            .all(|key| p.get(*key).is_none())
}

#[test]
fn active_permission_pick() {
    let pick = json!({"chat":"home","permission":"ask","expected":{"agent":"claude"}});
    assert!(permission_only(&pick, false));
    assert!(permission_only(&json!({"permission":null}), false));
    assert!(!permission_only(&pick, true));
    assert!(!permission_only(&json!({}), false));
    assert!(!permission_only(&json!({"permission":true}), false));
    for key in ["agent", "model", "effort", "serviceTier", "adoptModel"] {
        let mut mixed = pick.clone();
        mixed[key] = V::Null;
        assert!(!permission_only(&mixed, false));
    }
}

/// Change the next turn in an owner's composer, without sending a prompt.
/// Selecting a model in Home also changes the bot's default launch choice.
/// A permission picked here belongs to that chat or that group seat alone.
pub fn configure(db: &Store, p: &V, stage: bool) -> Result<V> {
    rooms::verify_origin(db,p)?;
    store::offers::owner_fields(p)?;
    let id = p.field("chat", 128)?;
    let mut c = db.chat(id)?;
    db.ready(&c)?;
    let group = c["kind"] == "group";
    if group {
        ensure!(
            p["room"].is_string()
                && c["room"] == p["room"]
                && db.has(
                    "SELECT 1 FROM rooms WHERE id=? AND revision=? AND archived=0",
                    params![c["room"], p["groupRevision"]]
                )?,
            "参加者が変わりました。宛先を確認してください"
        );
    } else {
        ensure!(
            p["room"].is_null() && matches!(c.s("kind"), "home" | "chat"),
            "チャットと宛先を選び直してください"
        );
    }
    let b = db.bot(c.s("bot"))?;
    let mut current = json!({"bot":b["id"], "revision":b["revision"],"agent":c["agent"],
        "model":c["model"],"effort":c["agent_effort"],"permission":c["permission_choice"]});
    if !c["service_tier"].is_null() {
        current["serviceTier"] = c["service_tier"].clone();
    }
    ensure!(
        p["expected"] == current,
        "会話か設定が更新されました。選び直してください"
    );
    let busy = db.has(
        "SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued')",
        [id],
    )?;
    ensure!(
        !busy || permission_only(p, stage),
        "会話の処理が終わってから変更してください"
    );
    let target_key = format!("chat.target/{id}");
    let target = staged(db,id)?;
    if stage || p.get("expectedTarget").is_some() {
        ensure!(p["expectedTarget"] == target, "次の Agent が変更されました。会話を開き直してください");
    }
    if stage {
        p.field("expectedEnvironment",128)?;
        p.field("expectedRoot",4096)?;
        ensure!(!group && !context::github_chat(db,id)? && p.get("permission").is_none(),
            "この会話では切り替えられません");
        if p["agent"] == c["agent"] {
            db.exec("DELETE FROM settings WHERE name=?", [target_key])?;
            return Ok(json!({"chat":id,"staged":null}));
        }
        ensure!(c["switch_permission"].is_null(),"この会話では切り替えられません");
        p.field("agent",128)?;
    }
    if group && p.get("permission").is_none() {
        follow_group_member(db, &mut c, &b)?;
    }
    if let Some(value) = p.get("permission") {
        let settings = provider::settings(&c, &b, &V::Null);
        ensure!(
            ["agent", "model", "effort", "serviceTier"]
                .iter()
                .all(|key| p.get(*key).is_none_or(|supplied| {
                    let saved = &current[*key];
                    supplied == saved || supplied == &settings[*key]
                })),
            "権限と起動設定は別々に変更してください"
        );
        let key = format!("chat.permission/{id}");
        if value.is_null() {
            db.exec("DELETE FROM settings WHERE name=?", [key])?;
        } else {
            let choice = value.as_str().context("権限を選び直してください")?;
            let agent = if group { b.s("agent") } else { c.s("agent") };
            ensure!(
                provider::permits(agent, choice)
                    && (!busy || provider::permits(c.s("agent"), choice))
                    && (choice == b.s("permission")
                        || b["permission"] == "full-access"
                        || choice == "read"
                        || (choice == "ask" && b["permission"] != "read")),
                "ボットの権限の範囲内で選んでください"
            );
            db.exec(
                "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
                params![key, choice],
            )?;
        }
        store::home_permissions::select(db,&b,&c,!value.is_null())?;
        if group && !busy {
            c = db.chat(id)?;
            follow_group_member(db, &mut c, &b)?;
        } else if let Some(value)=target.as_str() {
            let mut pick:V=serde_json::from_str(value)?;
            let changed=provider::settings(&db.chat(id)?, &b, &V::Null);
            ensure!(pick["expected"]==current && provider::permits_switch(c.s("agent"),pick.s("agent"),changed.s("permission")),
                "切替先の権限を確認してください");
            pick["expected"]["permission"]=db.chat(id)?["permission_choice"].clone();
            db.exec("UPDATE settings SET value=? WHERE name=?",params![pick.to_string(),target_key])?;
        }
    } else {
        let home = c["kind"] == "home";
        ensure!(
            p.get("agent").is_none_or(V::is_string),
            "Agent を選び直してください"
        );
        let agent = p["agent"].as_str().unwrap_or(c.s("agent"));
        ensure!(
            !group || c["agent"] == agent,
            "グループの Agent はボット設定で変更してください"
        );
        provider::validate(agent)?;
        let setting = provider::settings(&c, &b, &V::Null);
        let provider_change = c["agent"] != agent;
        let option = |key: &str, fallback: &str| -> Result<String> {
            Ok(match p.get(key) {
                None if !provider_change => fallback.to_owned(),
                None | Some(V::Null) => String::new(),
                Some(v) => v
                    .as_str()
                    .context("起動設定を選び直してください")?
                    .to_owned(),
            })
        };
        let model = option("model", c.s("model"))?;
        let effort = option("effort", setting.s("effort"))?;
        let adopt_model = provider_change
            || p.get("adoptModel")
                .map_or(p.get("model").is_some(), |v| v == true);
        let update_bot = home
            && (provider_change || c["agent"] == b["agent"])
            && (adopt_model || b["model"] == model);
        ensure!(
            (p.get("model").is_none() && !provider_change) || models::valid_model(&model),
            "モデル名を確認してください"
        );
        ensure!(
            models::valid_effort(agent, &effort) && (agent != "agy" || effort.is_empty()),
            "推論量を確認してください"
        );
        ensure!(
            provider::permits_switch(c.s("agent"), agent, setting.s("permission"))
                && (!update_bot
                    || provider::permits_switch(b.s("agent"), agent, b.s("permission"))),
            "指定の権限を引き継げません"
        );
        if provider_change {
            ensure!(
                platform::program(agents::launch(agent).0).is_some(),
                "切替先の Agent が見つかりません"
            );
        }
        let changed = provider_change || c["model"] != model;
        let tier = p.get("serviceTier").cloned().unwrap_or_else(|| {
            if changed {
                V::Null
            } else {
                setting["serviceTier"].clone()
            }
        });
        ensure_tier(agent, &tier)?;
        models::require_catalog_choice(
            Path::new(c.s("cwd")),
            agent,
            &model,
            provider_change || c["model"] != model,
            if p.get("effort").is_some() && setting["effort"] != effort {
                &effort
            } else {
                ""
            },
            if p.get("serviceTier").is_some() && setting["serviceTier"] != tier {
                &tier
            } else {
                &V::Null
            },
        )?;
        if stage {
            let pick = json!({"chat":id, "expected":current,"agent":agent,"model":model,
                "effort":effort,"serviceTier":tier,"adoptModel":true,"cwd":c["cwd"],"launch":c["launch"]});
            let value = pick.to_string();
            db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)", params![target_key, value])?;
            return Ok(json!({"chat":id,"staged":value}));
        }
        db.exec("DELETE FROM settings WHERE name=?", [target_key])?;
        let key = if update_bot {
            format!("bot.speed/{}", b.s("id"))
        } else {
            format!("chat.speed/{id}")
        };
        if update_bot {
            if b.s("agent") != agent {
                reset_group_choices(db, b.s("id"))?;
            } else if b["model"] != model || b["effort"] != effort || b["service_tier"] != tier {
                sync_home_pick(db, &b, &model, &effort, &tier)?;
            }
            let mut pref: V = serde_json::from_str(b.s("preferences"))?;
            catalog::replace_launch_seed(&mut pref, &model, &effort, &tier);
            db.exec(
                "UPDATE bots SET agent=?, model=?, effort=?, preferences=?, revision=revision+1 WHERE id=?",
                params![agent, &model, &effort, pref, b["id"]],
            )?;
            if b.s("agent")!=agent { jobs::follow_agent(db,b.s("id"),agent); }
            db.exec(
                "DELETE FROM settings WHERE name IN ('chat.switch/'||?1,'chat.blockedSwitch/'||?1,'chat.speed/'||?1)",
                [id],
            )?;
        }
        let pinned = (!update_bot).then_some(effort.as_str());
        if provider_change {
            switch_provider(db, &c, agent, &model, pinned, None)?;
            if update_bot && b.s("agent")!=agent {look::on_switch(db,b.s("id"),agent)?;}
            if home && let Err(error) = store::manifest(&db.bot(b.s("id"))?) {
                eprintln!("ホーム設定を反映できませんでした: {error:#}");
                db.add(
                    id,
                    "notice",
                    "会話は切り替わりました。ホームの設定を反映できませんでした。",
                    false,
                    &json!({"purpose":"home_sync_failed"}),
                )?;
            }
        } else {
            db.exec(
                "UPDATE chats SET model=?,agent_effort=? WHERE id=?",
                params![model, pinned, id],
            )?;
        }
        if p.get("model").is_some() {
            db.exec("DELETE FROM settings WHERE name='chat.fallback/'||?",[id])?;
        }
        set_tier(db, &key, agent, &tier)?;
    }
    let next = db.chat(id)?;
    let bot = db.bot(c.s("bot"))?;
    let mut reply = json!({"chat":id,"bot":bot["id"],"revision":bot["revision"],"agent":next["agent"],
        "model":next["model"],"effort":next["agent_effort"],"permission":next["permission_choice"]});
    if !next["service_tier"].is_null() {
        reply["serviceTier"] = next["service_tier"].clone();
    }
    if next["kind"] == "home" {
        reply["botLaunch"] = json!({"agent":bot["agent"],"model":bot["model"],
            "effort":bot["effort"],"serviceTier":bot["service_tier"]});
    }
    Ok(reply)
}

fn staged(db: &Store,id: &str) -> Result<V> {
    Ok(db.one("SELECT (SELECT value FROM settings WHERE name='chat.target/'||?) AS value", [id])?["value"].clone())
}

// Apply only the exact pick displayed by this composer, in the transaction admitting its message.
pub(super) fn apply_target(db:&Store,c:&V,p:&V,op:&str) -> Result<V> {
    let target=staged(db,c.s("id"))?;
    ensure!(target==p["stagedTarget"], "Agent の仮選択が変わりました。会話を開き直してください");
    if let Some(value)=target.as_str() {
        ensure!(matches!(op,"chat.sendChecked"|"chat.sendReferenced") && !p.yes("firstMessage")
            && p["targetSelection"].is_null() && p["targetAgent"].is_null() && p["importPlan"].is_null()
            && !p.s("body").trim_start().starts_with('/') && !context::github_chat(db,c.s("id"))?
            && c["switch_permission"].is_null(), "Agent の仮選択を解除してから送信してください");
        store::offers::owner(p)?;
        let pick:V=serde_json::from_str(value)?;
        ensure!(pick["chat"]==c["id"] && pick["cwd"]==c["cwd"] && pick["launch"]==c["launch"]
            && pick["agent"]!=c["agent"],"送信先の会話が変更されました");
        configure(db,&pick,false)?;
        return db.chat(c.s("id"));
    }
    Ok(c.clone())
}

pub fn set_tier(db: &Store, key: &str, agent: &str, tier: &V) -> Result<()> {
    ensure_tier(agent, tier)?;
    if tier.is_null() {
        db.exec("DELETE FROM settings WHERE name=?", [key])?;
    } else {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
            params![key, tier],
        )?;
    }
    Ok(())
}

fn ensure_tier(agent: &str, tier: &V) -> Result<()> {
    ensure!(
        tier.is_null()
            || (agent == "codex" && matches!(tier.as_str(), Some("priority" | "fast" | "default"))),
        "Codex の速度設定を確認してください"
    );
    Ok(())
}

pub(super) fn switch_provider(
    db: &Store,
    chat: &V,
    agent: &str,
    model: &str,
    effort: Option<&str>,
    first_message: Option<i64>,
) -> Result<()> {
    let id = chat.s("id");
    let handoff = format!("chat.provider/{id}");
    let shared = context::github_chat(db, id)?;
    let prior = db
        .rows("SELECT value FROM settings WHERE name=?", [&handoff])?
        .pop()
        .and_then(|row| serde_json::from_str::<V>(row.s("value")).ok());
    let restore = prior
        .as_ref()
        .filter(|old| {
            !shared
                && chat.s("session").is_empty()
                && old["from"] == agent
                && old["to"] == chat["agent"]
                && old["cwd"] == chat["cwd"]
                && old["launch"] == chat["launch"]
                && old["accepted"].is_null()
        })
        .and_then(|old| old["session"].as_str())
        .filter(|id| !id.is_empty());
    db.exec(
        "UPDATE chats SET agent=?,model=?,agent_effort=?,session=?,launch_arguments='[]',
         retry_at=NULL,retry_message=NULL WHERE id=?",
        params![agent, model, effort, restore, id],
    )?;
    store::home_permissions::switched(db, chat, agent)?;
    db.exec("DELETE FROM settings WHERE name='chat.branch/'||?", [id])?;
    db.exec("DELETE FROM settings WHERE name='chat.speed/'||?", [id])?;
    let prior_history = !chat.s("session").is_empty() || db.has(
        "SELECT 1 FROM messages WHERE chat=? AND id>? AND role IN ('owner','agent','answer','peer','report')
         AND delivery IN ('sent','saved')",
        params![id,chat.n("launch")],
    )?;
    db.exec("DELETE FROM settings WHERE name='chat.target/'||?", [id])?;
    let handover = restore.is_none() && prior_history;
    if handover || chat["kind"] == "chat" && !shared {
        let divider = db.add(
            id,
            "notice",
            &format!("{} から {agent} に切り替えました。", chat.s("agent")),
            false,
            &json!({"purpose":"provider-switch"}),
        )?;
        if !handover {
            db.exec("DELETE FROM settings WHERE name=?", [&handoff])?;
            return Ok(());
        }
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
            params![
                handoff,
                json!({"from":chat["agent"],"to":agent,"cwd":chat["cwd"],"launch":chat["launch"],
                "session":if shared {V::Null} else {chat["session"].clone()},"divider":divider,"firstMessage":first_message})
            ],
        )?;
    } else {
        db.exec("DELETE FROM settings WHERE name=?", [&handoff])?;
    }
    Ok(())
}

fn sync_home_launch(
    db: &Store,
    old: &V,
    agent: &str,
    model: &str,
    effort: &str,
    tier: &V,
) -> Result<()> {
    let homes = db.rows(
        "SELECT id FROM chats WHERE bot=? AND kind='home' AND closed=0",
        [old.s("id")],
    )?;
    for row in homes {
        let id = row.s("id");
        let chat = db.chat(id)?;
        let switch_key = format!("chat.switch/{id}");
        if chat["agent"] == agent || old["agent"] != agent {
            db.exec("DELETE FROM settings WHERE name='chat.blockedSwitch/'||?", [id])?;
        }
        if chat["agent"] == agent {
            db.exec("DELETE FROM settings WHERE name=?", [&switch_key])?;
            let provider_changed = old["agent"] != agent;
            let model_changed = !model.is_empty() && chat["model"] != model;
            let model_cleared = !old.s("model").is_empty() && model.is_empty();
            let restored = restore_launch_default(old, agent, model);
            let applied_model =
                if old["agent"] == agent && old.s("model").is_empty() && model.is_empty() {
                    chat.s("model")
                } else {
                    model
                };
            let (next_model, next_effort) =
                rested_options(&chat, old, applied_model, effort, restored.as_ref());
            let next_effort = if provider_changed
                || model_changed
                || model_cleared
                || !effort.is_empty()
                || !old.s("effort").is_empty()
            {
                next_effort
            } else {
                chat["agent_effort"].as_str()
            };
            db.exec(
                "UPDATE chats SET model=?,agent_effort=? WHERE id=?",
                params![next_model, next_effort, id],
            )?;
            if provider_changed
                || model_changed
                || model_cleared
                || !old["service_tier"].is_null()
                || !tier.is_null()
            {
                let local_tier = if next_model == model { &V::Null } else { tier };
                set_tier(db, &format!("chat.speed/{id}"), agent, local_tier)?;
            }
            continue;
        }
        if chat["session"].is_null() && !db.has("SELECT 1 FROM messages WHERE chat=?", [id])? {
            let settings = provider::settings(&chat, old, &V::Null);
            ensure!(
                provider::permits_switch(chat.s("agent"), agent, settings.s("permission")),
                "現在の権限を引き継げないため、Agent を切り替えられません"
            );
            db.exec("UPDATE chats SET agent=?,model=?,agent_effort=NULL,launch_arguments='[]' WHERE id=?", params![agent, model, id])?;
            store::home_permissions::switched(db, &chat, agent)?;
            db.exec("DELETE FROM settings WHERE name=?", [&switch_key])?;
            continue;
        }
        // An in-progress turn keeps its provider. Re-check the policy at the next
        // independent owner send, before detaching this chat's prior session.
        if old["agent"] != agent {
            let ceiling = provider::settings(&chat, old, &V::Null);
            db.exec(
                "UPDATE chats SET agent_effort=? WHERE id=?",
                params![ceiling["effort"], id],
            )?;
            set_tier(
                db,
                &format!("chat.speed/{id}"),
                chat.s("agent"),
                &ceiling["serviceTier"],
            )?;
            let last = db.one(
                "SELECT coalesce(max(id),0) AS last FROM messages WHERE chat=?",
                [id],
            )?;
            db.exec(
                "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
                params![
                    switch_key,
                    json!({"permission":ceiling["permission"],"after":last["last"]})
                ],
            )?;
        }
    }
    Ok(())
}

pub(super) fn follow_home_agent(
    db: &Store,
    c: &mut V,
    bot: &V,
    message: &V,
    release_provider: impl FnOnce(),
) -> Result<Option<&'static str>> {
    // A post admitted during a pending profile change must never fall
    // through to the former Agent if that reservation was canceled.
    let target=message["home_target"].as_str();
    let stale=target.map(|_| "受付後にホームの切替先が変わりました。送信先を確認してください");
    if let Some(agent)=target {
        if c["agent"]==agent {
            return Ok(None);
        }
        if bot["agent"]!=agent {
            return Ok(stale);
        }
    }
    // Stop returns an admitted card with purpose='retry'. Only a card
    // bound to this reservation can still initiate that profile change.
    let retry=target.is_some() && message["purpose"]=="retry";
    if c["kind"] != "home"
        || c["agent"] == bot["agent"]
        || message["role"] != "owner"
        || !message.s("purpose").is_empty() && !retry
        || (matches!(message.s("attachments"), "" | "[]")
            && mentions::command(message.s("body").trim_start()).is_some())
    {
        return Ok(stale);
    }
    let id = c.s("id");
    let key = format!("chat.switch/{id}");
    let blocked = format!("chat.blockedSwitch/{id}");
    let Some(saved) = db
        .rows("SELECT value FROM settings WHERE name IN (?1,?2) ORDER BY name=?1", [&key,&blocked])?
        .pop()
    else {
        return Ok(stale);
    };
    let saved: V = serde_json::from_str(saved.s("value"))?;
    if message.n("id") <= saved.n("after") {
        return Ok(stale);
    }
    let current = provider::settings(c, bot, message);
    let mode = current.s("permission");
    let mut candidate = c.clone();
    candidate["agent"] = bot["agent"].clone();
    candidate["permission_choice"] = json!(mode);
    let next = provider::settings(&candidate, bot, message);
    let failure = if !provider::permits_switch(c.s("agent"), bot.s("agent"), mode)
        || !provider::permits(bot.s("agent"), next.s("permission"))
        || provider::permission_rank(next.s("permission")) > provider::permission_rank(mode)
    {
        Some("現在の権限を引き継げないため、Agent を切り替えられません")
    } else if platform::program(agents::launch(bot.s("agent")).0).is_none() {
        Some("切替先の Agent が見つかりません")
    } else {
        None
    };
    if failure.is_some() {
        // Retain the original cutoff and permission ceiling across restarts.
        // A later send must also pass these checks before using the new provider.
        db.exec("UPDATE OR REPLACE settings SET name=? WHERE name=?", [&blocked,&key])?;
        return Ok(failure);
    }
    release_provider();
    switch_provider(
        db,
        c,
        bot.s("agent"),
        bot.s("model"),
        None,
        Some(message.n("id")),
    )?;
    if mode != bot.s("permission") {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('chat.permission/'||?,?)",
            params![id, mode],
        )?;
    }
    db.exec("DELETE FROM settings WHERE name IN (?,?)", [&key,&blocked])?;
    *c = db.chat(id)?;
    Ok(None)
}

// A Home pick leaves existing side chats on their previous launch. Group
// seats take the full launch for a model edit, otherwise only the edited keys.
fn sync_home_pick(db: &Store, old: &V, model: &str, effort: &str, tier: &V) -> Result<()> {
    let agent = old.s("agent");
    db.exec(
        "UPDATE chats SET agent_effort=? WHERE bot=? AND agent=? AND kind='chat'
         AND agent_effort IS NULL AND model=?",
        params![old.s("effort"), old["id"], agent, old["model"]],
    )?;
    if old["model"] == model {
        return sync_group_options(db, old, agent, model, effort, tier);
    }
    let restored = restore_launch_default(old, agent, model);
    for seat in db.rows(
        "SELECT id,agent,model,agent_effort FROM chats
         WHERE bot=? AND agent=? AND kind='group' AND closed=0",
        params![old["id"], agent],
    )? {
        let (next_model, next_effort) = rested_options(&seat, old, model, effort, restored.as_ref());
        // Keep a resolved CLI default local so follow_group_member won't
        // replace it with an empty model on the next turn.
        let pinned = (next_model != model).then_some(next_effort.unwrap_or(""));
        db.exec(
            "UPDATE chats SET model=?,agent_effort=? WHERE id=?",
            params![next_model, pinned, seat["id"]],
        )?;
        set_tier(db, &format!("chat.speed/{}", seat.s("id")), agent, &V::Null)?;
    }
    Ok(())
}

// An empty model after removing a fixed choice needs the CLI's saved default.
// Codex and Antigravity keep the running choice if that default is unknown.
fn restore_launch_default(
    old: &V,
    agent: &str,
    model: &str,
) -> Option<Option<(String, Option<String>)>> {
    (old["agent"] == agent
        && !old.s("model").is_empty()
        && model.is_empty()
        && matches!(agent, "codex" | "agy"))
    .then(|| models::default_launch(Path::new(old.s("home")), agent))
}

fn rested_options<'a>(
    chat: &'a V,
    old: &'a V,
    model: &'a str,
    effort: &'a str,
    restored: Option<&'a Option<(String, Option<String>)>>,
) -> (&'a str, Option<&'a str>) {
    match restored {
        Some(Some((model, default))) => (
            model,
            if effort.is_empty() {
                default.as_deref()
            } else {
                Some(effort)
            },
        ),
        Some(None) => {
            let inherited = (chat["agent"] == old["agent"] && chat["model"] == old["model"])
                .then(|| old.s("effort"));
            (chat.s("model"), chat["agent_effort"].as_str().or(inherited))
        }
        None => (model, Some(effort)),
    }
}

// Only the owner's explicit bot settings page updates existing side chats.
// Skip dispatched work, automation sessions, and chats on other agents.
pub fn sync_launch(
    db: &Store,
    old: &V,
    agent: &str,
    model: &str,
    effort: &str,
    tier: Option<&V>,
) -> Result<()> {
    let id = old.s("id");
    let model_changed = old.s("agent") != agent || old.s("model") != model;
    let next_tier = tier.unwrap_or(if model_changed {
        &V::Null
    } else {
        &old["service_tier"]
    });
    if !model_changed && old.s("effort") == effort && next_tier == &old["service_tier"] {
        return Ok(());
    }
    sync_home_launch(db, old, agent, model, effort, next_tier)?;
    let provider_changed = old["agent"] != agent;
    let restored = restore_launch_default(old, agent, model);
    for chat in db.rows(
        "SELECT id,agent,model,agent_effort FROM chats c
         WHERE bot=? AND kind='chat' AND agent=? AND cwd=? AND closed=0 AND parent IS NULL
         AND NOT EXISTS(SELECT 1 FROM workspaces w WHERE w.chat=c.id)
         AND NOT EXISTS(SELECT 1 FROM dispatches d WHERE d.worker=c.id)",
        params![id, agent, old["home"]],
    )? {
        let applied_model = if !model.is_empty() || !old.s("model").is_empty() || provider_changed {
            model
        } else {
            chat.s("model")
        };
        let model_replaced = applied_model != chat.s("model");
        let applied_effort = if !effort.is_empty()
            || !old.s("effort").is_empty()
            || model_replaced
            || provider_changed
        {
            Some(effort)
        } else {
            chat["agent_effort"].as_str()
        };
        let (next_model, next_effort) = if restored.is_some() {
            rested_options(&chat, old, model, effort, restored.as_ref())
        } else {
            (applied_model, applied_effort)
        };
        db.exec(
            "UPDATE chats SET model=?,agent_effort=? WHERE id=?",
            params![next_model, next_effort, chat["id"]],
        )?;
        if !next_tier.is_null()
            || !old["service_tier"].is_null()
            || model_replaced
            || provider_changed
        {
            set_tier(
                db,
                &format!("chat.speed/{}", chat.s("id")),
                agent,
                next_tier,
            )?;
        }
    }
    if model_changed {
        return reset_group_choices(db, id);
    }
    sync_group_options(db, old, agent, model, effort, next_tier)
}

fn sync_group_options(
    db: &Store,
    old: &V,
    agent: &str,
    model: &str,
    effort: &str,
    next_tier: &V,
) -> Result<()> {
    let id = old.s("id");
    // A single option change must not discard an unrelated room model.
    let rows = if agent == "codex" {
        models::cached_codex_rows()
    } else {
        vec![]
    };
    for seat in db.rows(
        "SELECT id,model FROM chats WHERE bot=? AND kind='group' AND agent=?
        AND closed=0 AND agent_effort IS NOT NULL",
        params![id, agent],
    )? {
        let same_model = seat["model"] == model;
        let capability = rows
            .iter()
            .find(|r| r["id"] == seat["model"])
            .unwrap_or(&V::Null);
        if old["effort"] != effort
            && (same_model
                || effort.is_empty()
                || models::codex_effort(capability, effort) == Some(effort))
        {
            db.exec(
                "UPDATE chats SET agent_effort=? WHERE id=?",
                params![effort, seat["id"]],
            )?;
        }
        if next_tier != &old["service_tier"]
            && (same_model
                || next_tier.is_null()
                || next_tier.as_str().is_some_and(|tier| {
                    models::codex_tier(&rows, capability, tier, "") == tier
                }))
        {
            set_tier(
                db,
                &format!("chat.speed/{}", seat.s("id")),
                agent,
                next_tier,
            )?;
        }
    }
    Ok(())
}

/// A bot launch change takes effect when a seat starts its next turn.
/// NULL follows the bot, an empty string explicitly picks the CLI default.
pub fn reset_group_choices(db: &Store, bot: &str) -> Result<()> {
    db.exec("DELETE FROM settings WHERE name IN (SELECT 'chat.speed/'||id FROM chats WHERE bot=? AND kind='group')",[bot])?;
    db.exec("UPDATE chats SET agent_effort=NULL WHERE bot=? AND kind='group' AND agent_effort IS NOT NULL",[bot])?;
    Ok(())
}

/// A group's seat follows the member unless a model was selected for this
/// seat in this room. Side chats and workers never participate.
pub fn follow_group_member(db: &Store, c: &mut V, bot: &V) -> Result<()> {
    if c["kind"] != "group"
        || (c["agent"] == bot["agent"]
            && (c["model"] == bot["model"] || !c["agent_effort"].is_null()))
    {
        return Ok(());
    }
    if c["agent"] != bot["agent"] {
        let permission = provider::settings(c, bot, &V::Null);
        ensure!(
            provider::permits_switch(c.s("agent"), bot.s("agent"), permission.s("permission")),
            "現在の権限を引き継げないため、Agent を切り替えられません"
        );
        switch_provider(db, c, bot.s("agent"), bot.s("model"), None, None)?;
        *c = db.chat(c.s("id"))?;
        return Ok(());
    }
    c["model"] = bot["model"].clone();
    c["agent"] = bot["agent"].clone();
    c["agent_effort"] = V::Null;
    db.exec(
        "UPDATE chats SET agent=?, model=?, session=?,agent_effort=NULL WHERE id=?",
        params![c["agent"], c["model"], c["session"], c["id"]],
    )?;
    Ok(())
}

pub fn input(db: &Store, op: &str, p: &mut V) -> Result<()> {
    if op == "bots.chats.open" {
        ensure!(p["chat"].is_string() || p["chatId"].is_string(), "会話を指定してください");
    }
    if matches!(op,"bots.work.list"|"bots.work.forget"|"bots.asks") {rooms::verify_origin(db,p)?;}
    if let Some(key) = p["bot"].as_str().filter(|_| op.starts_with("bots.chats.")) {
        let rows = db.rows(
            "SELECT id FROM bots WHERE id=?1 OR name=?1 COLLATE NOCASE",
            [key],
        )?;
        if op == "bots.chats.search" && rows.is_empty() {
            bail!("bot_not_found");
        }
        ensure!(rows.len() == 1, "対象の Bot を選んでください");
        p["bot"] = rows[0]["id"].clone();
    }
    if let Some(id) = p["chatId"].as_str().filter(|_| op != "bots.chats.close") {
        p["chat"] = arguments::chat(db, id.trim().trim_start_matches("chat:"))?;
    }
    if let Some(key) = p["callerSessionId"].as_str() {
        let cid = arguments::chat(db, key)?;
        let c = db.chat(cid.as_str().unwrap())?;
        if op == "bots.chat.reset" {
            ensure!(c["kind"] == "home" && !c.yes("closed") && (p["chat"].is_null() || p["chat"] == cid),
                "自分のホームからだけ交代できます");
            p["chat"] = cid.clone();
        }
        if matches!(op,"bots.work.list"|"bots.work.forget"|"bots.asks"){
            ensure!(!c.yes("closed") && c["kind"]!="worker" && (p["chat"].is_null() || p["chat"]==cid),
                "呼び出し元の会話が違います");
            ensure!(op != "bots.asks" || p["botToken"] == c["token"], "本人の会話で照会してください");
        }
        if matches!(
            op,
            "bots.chats"
                | "bots.chats.own" | "bots.chats.search" | "bots.chatTree"
                | "bots.chat.reset"
                | "bots.memory.forget"
                | "bots.work.list"
                | "bots.asks"
                | "bots.work.forget"
                | "bots.chats.open"
                | "bots.chats.close"
        ) {
            if matches!(op,"bots.chats.open"|"bots.chats.close"|"bots.chats.search"|"bots.chats"|"bots.chats.own"|"bots.chatTree") {
                ensure!(!c.yes("closed") && matches!(c.s("kind"),"home"|"chat") && c["room"].is_null(), "本人の会話で操作してください");
            }
            ensure!(p["bot"].is_null() || c["bot"] == p["bot"], "呼び出した Bot が違います");
            if p["bot"].is_null() {
                p["bot"] = c["bot"].clone();
            }
            p["viewerChat"] = cid;
        }
        if matches!(
            op,
            "bots.chats.open" | "bots.chats.close" | "bots.chat.reset"
        ) {
            ensure!(
                !db.has(
                    "SELECT 1 FROM messages WHERE chat=? AND purpose='look' AND delivery='running'",
                    [c.s("id")]
                )?,
                "確認中は読み取り専用です"
            );
        }
    }
    if let Some(token) = p["botToken"].as_str() {
        let row = db.one(
            "SELECT c.bot FROM chats c JOIN bots b ON b.id=c.bot
              WHERE c.token=? AND c.closed=0 AND b.archived=0 AND c.kind!='worker'",
            [text(token, 128)?],
        )?;
        ensure!(
            p["bot"].is_null() || p["bot"] == row["bot"],
            "呼び出した Bot が違います"
        );
        p["bot"] = row["bot"].clone();
    }
    if op == "bots.chat.reset" && p["bot"].is_null() && p["chat"].is_string() {
        p["bot"] = db.chat(p.s("chat"))?["bot"].clone();
    }
    Ok(())
}
// Never interrupt a running turn. A queued request, its callbacks and unread
// reports for this coordinator are all moved before the former home stops.
// A queued follow-up cannot steer a turn in the replacement chat. Keep
// connector receipts, operations on the old conversation and in-flight
// submissions on the original home.
const CARRY: &str="m.delivery IN ('queued','held') AND m.steer<>2 AND m.source IS NULL AND (
    (m.role='owner' AND m.item IS NULL AND m.purpose IN ('','owner') AND substr(ltrim(m.body),1,1)<>'/')
    OR (m.role='automation' AND m.purpose NOT IN ('tidy','look') AND
        EXISTS(SELECT 1 FROM executions e WHERE e.chat=m.chat AND e.message=m.id)))";
// Decide before stopping either chat. The same item may be named by a
// fixed schedule, a Home schedule and an already submitted earlier version.
fn scheduled_home_items(db:&Store, old:&str)->Result<Vec<i64>> {
    let owner=db.chat(old)?;
    let mut moves=std::collections::BTreeMap::new();
    for link in db.rows(
        "SELECT s.item,s.definition,0 AS queued FROM schedules s
            WHERE s.chat=?1 AND s.item IS NOT NULL
         UNION ALL SELECT m.item,json_extract(e.spec,'$.definition'),1
            FROM messages m JOIN executions e ON e.message=m.id AND e.chat=m.chat
            WHERE m.chat=?1 AND m.role='automation' AND m.item IS NOT NULL
            AND m.delivery IN ('queued','held')",[old])? {
        let item=link.n("item");
        let def:V=serde_json::from_str(link["definition"].as_str().unwrap_or("{}"))?;
        let bot=&def["bot"];
        let follows=if bot.is_object(){
            ensure!(bot["botId"]==owner["bot"] && matches!(bot.s("runsIn"),"new"|"chat")
                && (bot["chat"].is_null() || bot["chat"]["sessionId"]==old),
                "予定の実行先を確認してください");
            bot["chat"].is_null()
        } else {link.yes("queued")};
        ensure!(moves.insert(item,follows).is_none_or(|was|was==follows),
            "同じ仕事を旧ホームと新ホームの両方で使う予定があります。関連する項目を確認してください");
    }
    let mut transfer=vec![];
    for (item,follows) in moves {
        let state=db.one("SELECT i.bot,i.chat,i.personal,i.run,r.chat AS coordinator,
            EXISTS(SELECT 1 FROM questions q WHERE q.item=i.id AND q.origin=?2 AND q.answer IS NULL AND q.canceled=0) AS asking,
            EXISTS(SELECT 1 FROM dispatches d WHERE d.item=i.id AND d.state IN ('running','waiting')) AS active
            FROM items i LEFT JOIN runs r ON r.id=i.run WHERE i.id=?1",params![item,old])?;
        ensure!(state["bot"]==owner["bot"] && state["chat"]==old && !state.yes("personal"),
            "予定の仕事が別の会話に移っています。関連する項目を確認してください");
        let with_plan=state["coordinator"]==old;
        if follows {
            ensure!(with_plan || (state["run"].is_null() && !state.yes("active")),
                "別の計画や実行中の担当に結び付いた仕事を移せません");
            transfer.push(item);
        } else {
            ensure!(!with_plan && !state.yes("asking"),
                "旧ホームに固定した予定と移動する仕事が競合します。関連する項目を確認してください");
        }
    }
    Ok(transfer)
}
pub fn replaceable(db: &Store, id: &str) -> Result<Vec<i64>> {
    // Execution uses trim_start (including tabs, line breaks and Unicode space).
    ensure!(!db.rows("SELECT body FROM messages WHERE chat=? AND role='owner' AND delivery IN ('queued','held')",[id])?
        .iter().any(|m| m.s("body").trim_start().starts_with('/')), "以前のホーム用のコマンドが残っています");
    ensure!(
        !db.has(
            &format!("SELECT 1 FROM messages m WHERE m.chat=?1 AND (
        delivery='running' OR (delivery IN ('queued','held') AND NOT (
          ({CARRY}) OR
          (delivery IN ('queued','held') AND role='peer' AND source IS NOT NULL AND purpose IN ('question','handoff') AND outcome='')
          OR (role IN ('answer','failure','notice') AND consumed=0 AND EXISTS (
              SELECT 1 FROM request_children l JOIN messages q ON q.id=l.parent
              WHERE l.child=m.reply_to AND q.chat=?1 AND q.outcome='' AND q.source IS NOT NULL))
          OR (delivery='queued' AND role IN ('report','failure') AND consumed=0
              AND (mail_type IS NULL OR mail_type='worker_done')
              AND EXISTS (SELECT 1 FROM runs r WHERE r.chat=?1 AND r.id=m.mail_run AND
                (m.mailbox='run:'||r.id OR (m.role='report' AND m.mailbox IS NULL
                   AND (m.item IS NULL OR m.item IN (SELECT id FROM items WHERE run=r.id))))))
        )))"),
            [id]
        )?,
        "作業中のホームは切り替えられません"
    );
    scheduled_home_items(db,id)
}

pub fn hand_over(db: &Store, old: &str, next: &str, items:&[i64], fx: &mut Effects) -> Result<()> {
    // All three changes belong to the same write transaction as the Home swap.
    // Move direct requests first. Only the Run handover may reopen a
    // registered Worker ask or readdress an unread Run question.
    let requests = db.rows(
        "SELECT id,consumed,delivery,purpose,mail_subject,
           (SELECT b.name FROM chats c JOIN bots b ON b.id=c.bot WHERE c.id=m.source) AS sender FROM messages m
        WHERE chat=? AND role='peer' AND purpose IN ('question','handoff') AND outcome=''
        AND (purpose!='question' OR mail_run IS NULL OR mailbox IS NOT 'run:'||mail_run)
        AND source IS NOT NULL AND delivery IN ('sent','saved','queued','held') ORDER BY id",
        [old],
    )?;
    let mut read = Vec::new();
    let mut wake = false;
    let previous = db.chat(old)?;
    let home = db.chat(next)?;
    ensure!(home["kind"]=="home" && !home.yes("closed") && home["bot"]==previous["bot"],
        "同じボットのホームを選んでください");
    let pending=db.rows(&format!("SELECT m.id,m.delivery,e.spec FROM messages m
        LEFT JOIN executions e ON m.role='automation' AND e.message=m.id
        WHERE m.chat=? AND ({CARRY}) ORDER BY coalesce(m.queue_pos,m.id),m.id"),[old])?;
    for entry in pending {
        let id = entry.n("id");
        // A fixed session is still an ordinary live chat after the swap.
        // Decide from the submitted execution, not a later automation edit.
        let spec: V = entry["spec"].as_str().map(serde_json::from_str).transpose()?.unwrap_or_default();
        if let Some(raw) = spec["definition"].as_str() {
            let def: V = serde_json::from_str(raw)?;
            let target=&def["bot"];
            if target.is_object() {
                ensure!(target["botId"] == previous["bot"], "予定の所有者が異なります");
                if !target["chat"].is_null() {
                    ensure!(target["chat"]["sessionId"] == old && target["runsIn"]=="chat",
                        "指定した予定の会話が異なります");
                    if entry["delivery"]=="queued" && !fx.wake.iter().any(|s|s==old) {
                        fx.wake.push(old.to_owned());
                    }
                    continue;
                }
            }
        }
        jobs::dispatch::move_home(db,&previous,&home,id,spec)?;
        db.exec(
            "UPDATE executions SET chat=? WHERE message=? AND chat=?",
            params![next, id, old],
        )?;
        db.exec(
            "UPDATE messages SET chat=?,steer=0 WHERE id=? AND chat=?",
            params![next, id, old],
        )?;
        wake |= entry["delivery"] == "queued";
    }
    for m in &requests {
        db.exec("UPDATE messages SET source=?1 WHERE source=?2 AND outcome='' AND id IN (SELECT child FROM request_children WHERE parent=?3)",
            params![next,old,m["id"]])?;
        let callbacks=db.exec("UPDATE messages SET chat=?1 WHERE chat=?2 AND consumed=0 AND role IN ('answer','failure','notice')
            AND delivery IN ('queued','held','saved') AND reply_to IN (SELECT child FROM request_children WHERE parent=?3)",
            params![next,old,m["id"]])?;
        if callbacks > 0 {
            wake |= db.has(
                "SELECT 1 FROM messages WHERE chat=? AND delivery='queued'",
                [next],
            )?;
        }
        let taken = m.yes("consumed") || m["delivery"] == "sent";
        db.exec(
            "UPDATE messages SET chat=?1,consumed=?2,
            mail_taker=CASE WHEN mail_taker=?3 OR ?2 THEN ?1 ELSE mail_taker END,
            delivery=CASE WHEN ?2 AND delivery IN ('queued','held') THEN 'saved' ELSE delivery END WHERE id=?4",
            params![next, taken, old, m["id"]],
        )?;
        if taken {
            let kind = if m["purpose"] == "question" {
                "質問"
            } else {
                "引き継ぎ"
            };
            let subject = m
                .s("mail_subject")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            read.push(
                format!(
                    "{kind} #{} {} {}",
                    m.n("id"),
                    m.s("sender"),
                    cut(&subject, 80)
                )
                .trim()
                .to_owned(),
            );
        }
        wake |= m["delivery"] == "queued" && !taken;
    }
    if !read.is_empty() {
        // A manual check does not authorize an automatic CLI turn.
        let auto = requests.iter().any(|m| m["delivery"] == "sent");
        let note = format!(
            "以前のホームで受領済みの依頼が{}件あります。\n{}\n再配達はしません。受信箱で進捗を確認し、作業を重複させずに元の番号へ回答してください。",
            read.len(),
            read[read.len().saturating_sub(10)..].join("\n")
        );
        db.add(next, "notice", &note, auto, &json!({"purpose":"handover"}))?;
        wake |= auto;
    }
    if wake {
        fx.wake.push(next.to_owned());
    }
    runs::continue_home(db, old, next, fx)?;
    // Plan items may already have moved in continue_home.
    for item in items {
        ensure!(db.exec("UPDATE items SET chat=?1 WHERE id=?2 AND chat IN (?3,?1) AND bot=?4 AND personal=0",
            params![next,item,old,home["bot"]])?==1,"予定の仕事が変更されています");
    }
    // Retire only undelivered requests left on this home after the transfer.
    // Never withdraw a carried, manually unread request or a settled answer.
    for m in db.rows("SELECT * FROM messages WHERE chat=? AND role='peer'
          AND purpose IN ('question','handoff') AND source IS NOT NULL
          AND delivery='failed' AND consumed=0 AND outcome=''",[old])? {
        rooms::answer(db,&db.chat(old)?,&m,"ホームが交代したため、届かなかった依頼を終了しました。",true,fx)?;
        db.exec("UPDATE messages SET consumed=1 WHERE id=? AND outcome<>''",[m.n("id")])?;
    }
    // Answers route by origin. Keep the item and its open questions together
    // while the same transaction still excludes concurrent replies.
    db.exec("UPDATE items SET chat=?1 WHERE chat=?2 AND id IN
        (SELECT item FROM questions WHERE origin=?2 AND answer IS NULL AND canceled=0)",
        params![next,old])?;
    db.exec("UPDATE questions SET origin=?1 WHERE origin=?2 AND answer IS NULL AND canceled=0",
        params![next,old])?;
    db.exec(
        "UPDATE schedules SET chat=?1,version=version+1 WHERE chat=?2 AND
         (kind IN ('look','tidy') OR (kind='normal' AND json_valid(definition)
         AND json_extract(definition,'$.bot.botId')=?3
         AND json_extract(definition,'$.bot.chat') IS NULL
         AND json_extract(definition,'$.bot.runsIn') IN ('new','chat')))",
        params![next, old, home["bot"]],
    )?;
    Ok(())
}

pub fn reset(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let old = db.chat(p.s("chat"))?;
    ensure!(
        old["kind"] == "home" && !old.yes("closed") && p["bot"] == old["bot"],
        "ホームを確認してください"
    );
    let items=replaceable(db, old.s("id"))?;
    db.exec(
        "UPDATE chats SET kind='chat',title='以前のホーム',tab_hidden=1 WHERE id=?",
        [old.s("id")],
    )?;
    let b = db.bot(old.s("bot"))?;
    let cid = db.new_chat(&b, "ホームチャット", "home", &V::Null)?;
    let previous = provider::settings(&old, &b, &V::Null);
    let mode = previous.s("permission");
    if old["permission_choice"].is_string() || mode != b.s("permission") {
        ensure!(provider::permits_switch(old.s("agent"),b.s("agent"),mode), "以前のホームの権限を引き継げません");
        db.exec("INSERT INTO settings(name,value) VALUES('chat.permission/'||?,?)", params![cid,mode])?;
        ensure!(provider::settings(&db.chat(&cid)?, &b, &V::Null)["permission"] == mode, "以前のホームの権限を引き継げません");
    }
    store::home_permissions::transfer(db,&b,&old,&cid,false)?;
    runtime::stop_before_close(db, &old)?;
    hand_over(db, old.s("id"), &cid, &items, fx)?;
    rooms::finish_close(db, &old, fx)?;
    db.exec(
        "UPDATE bots SET revision=revision+1 WHERE id=?",
        [old.s("bot")],
    )?;
    manifest(&db.bot(old.s("bot"))?)?;
    Ok(json!({"chat":cid,"sessionId":cid,"previous":old["id"]}))
}
/// A page-open retry is automatic and allowed just once. An owner may
/// explicitly retry a silent attempt that ended, even after that one retry.
pub(crate) fn retry_kickoff(db: &Store, cid: &str, asked: bool, fx: &mut Effects) -> Result<bool> {
    let Some(mid) = retry_candidate(db, cid, asked)? else { return Ok(false) };
    db.ready(&db.chat(cid)?)?;
    let changed=db.exec("UPDATE messages SET purpose='greeting-retry',delivery='queued',finished=NULL,error='',manual_stop=0
           WHERE id=? AND delivery IN ('failed','sent')",[mid])?==1;
    if changed { fx.wake.push(cid.to_owned()); }
    Ok(changed)
}

pub(super) fn retry_candidate(db:&Store, cid:&str, asked:bool) -> Result<Option<i64>> {
    if !db.features()?.bots { return Ok(None); }
    let Some(mid)=db.rows("SELECT id,body FROM messages WHERE chat=?1 AND role='setup'
         AND (?2 OR (SELECT count(*) FROM messages WHERE chat=?1 AND role='setup')=1)
         AND EXISTS(SELECT 1 FROM chats c JOIN bots b ON b.id=c.bot WHERE c.id=?1 AND c.kind='home' AND b.first_run=1 AND c.closed=0 AND b.paused=0 AND b.archived=0)
         AND (purpose='greeting' OR (?2 AND purpose='greeting-retry')) AND delivery IN ('failed','sent')
         AND NOT EXISTS(SELECT 1 FROM messages q LEFT JOIN timings t ON t.message=q.id
             WHERE q.chat=?1 AND (q.role='agent' OR q.delivery IN ('running','held','queued')
               OR t.dispatch_failure='unconfirmed'
               OR (q.role!='setup' AND (q.role='owner' OR q.delivery IN ('sent','failed'))
                 AND NOT (?2 AND q.delivery='failed' AND coalesce(t.dispatch_failure,'') IN ('refused','transport')))
               OR (NOT ?2 AND q.purpose='greeting-retry')))
         ORDER BY id DESC LIMIT 1",params![cid,asked])?.pop() else{return Ok(None)};
    if db.has("SELECT 1 FROM messages WHERE chat=? AND role='setup' AND (body<>? OR purpose NOT IN ('greeting','greeting-retry'))",params![cid,mid["body"]])? {
        return Ok(None);
    }
    let fingerprint = hash(&json!([cid, mid["body"]]).to_string());
    let saved = db.rows("SELECT value FROM settings WHERE name=?", [format!("bot.kickoff/{cid}")])?;
    if saved.first().is_some_and(|row| row["value"] != fingerprint)
        || saved.is_empty() && mid["body"] != catalog::kickoff(&json!({}))
    {
        return Ok(None);
    }
    Ok(Some(mid.n("id")))
}
pub fn home(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    rooms::verify_origin(db, p)?;
    ensure!(db.features()?.bots, "この実行先の Bots はオフです");
    let bot = db.bot(p.field("bot",128)?)?;
    ensure!(!bot.yes("archived") && !bot.s("id").starts_with("project:"), "利用できないボットです");
    if !db.has("SELECT 1 FROM chats WHERE bot=? AND kind='home'",[bot.s("id")])? {
        ensure!(!bot.yes("paused") && p["expectedChat"].is_null(), "ホームが変更されたか停止中です");
        let id=db.new_chat(&bot, "ホームチャット", "home", &V::Null)?;
        store::home_permissions::select(db,&bot,&db.chat(&id)?,false)?;
        db.exec("UPDATE bots SET revision=revision+1 WHERE id=?", [bot.s("id")])?;
        manifest(&db.bot(bot.s("id"))?)?;
    }
    let mut c = db.one(
        "SELECT id AS chat,bot,title,kind FROM chats WHERE bot=? AND kind='home'",
        [p.s("bot")],
    )?;
    ensure!(p["expectedChat"].is_null() || c["chat"]==p["expectedChat"],"ホームが変更されました");
    db.exec("UPDATE chats SET tab_hidden=0 WHERE id=? AND tab_hidden!=0", [c.s("chat")])?;
    if db.exec("UPDATE chats SET agent=? WHERE id=? AND coalesce(agent,'')=''",params![bot["agent"], c["chat"]]).is_err() {
        c["warnings"] = json!(["ホームの Agent を補完できませんでした"]);
    }
    c["sessionId"] = c["chat"].clone();
    if !db.bot(c.s("bot"))?.yes("paused") && retry_kickoff(db, c.s("chat"), false, fx)? {
        c["retried"] = json!(true);
    }
    Ok(c)
}
pub fn asks(db: &Store, bot: &str) -> Result<V> {
    let b = db.bot(bot)?;
    // A form occupies one approval row, even for a multi-question Codex prompt.
    // The list shows its first question. Never return the answer contents.
    let mut asks=db.rows("SELECT a.chat AS chatId,a.created AS at,
        CASE WHEN json_valid(a.questions) THEN coalesce(json_extract(a.questions,'$[0].question'),'') ELSE '' END AS question,
        CASE WHEN a.state='open' THEN 'pending' WHEN a.state!='allowed' THEN 'cancelled:'||a.state
             WHEN a.handed_off=1 THEN 'answered-delivered' WHEN a.handed_off=0 THEN 'answered-not-delivered'
             ELSE 'answered' END AS state
        FROM approvals a JOIN chats c ON c.id=a.chat JOIN messages m ON m.id=a.message AND m.chat=a.chat
        WHERE c.bot=? AND c.kind IN ('home','chat','group')
        AND coalesce(m.purpose,'') NOT IN ('look','tidy')
        AND a.questions IS NOT NULL AND a.questions<>'[]' AND a.questions<>'null'
        ORDER BY a.created DESC,a.rowid DESC LIMIT 20",[bot])?;
    for ask in &mut asks {
        ask["question"] = json!(group::pages::head(ask.s("question"), 200));
    }
    let questions=db.rows("SELECT q.* FROM questions q JOIN items i ON i.id=q.item WHERE q.answer IS NULL AND q.canceled=0 AND i.bot=? ORDER BY q.id",[bot])?;
    Ok(json!({"bot":b["name"],"asks":asks,"questions":questions}))
}
// A provider session's explicit owner is the Pod equivalent of Orca's
// structuredSession. A matching path on its own never establishes ownership.
fn indexed_chats(db: &Store, bot: &str, query: &str) -> Result<std::collections::HashSet<String>> {
    if !session_search::enabled(db) {
        return Ok(Default::default());
    }
    let b = db.bot(bot)?; // Includes the home and its bot.json identity check.
    let home = b.field("home", 32768)?;
    let answer = session_search::call(db, "aiVault.searchSessions", &json!({
        "query":query, "titles":false, "limit":100, "filters":{"scopePaths":[home]}
    }))?;
    if answer["kind"] != "results" {
        return Ok(Default::default());
    }
    // Bind identifiers only. Never copy provider text, path or resume hints
    // into a chat row. Ambiguous, group and other-workspace IDs are ineligible.
    let hits = answer["hits"].as_array().into_iter().flatten().take(100)
        .filter(|h| h["evidence"].is_object() && !h.s("sessionId").is_empty())
        .map(|h| json!([h["agent"],h["sessionId"]])).collect::<Vec<_>>();
    let rows = db.rows(
        "WITH identity AS (
            SELECT DISTINCT value->>0 AS agent,value->>1 AS session FROM json_each(?1)
         ), owned AS (
            SELECT min(c.id) AS chat FROM chats c JOIN identity i
                ON c.agent=i.agent AND c.session=i.session
            GROUP BY c.agent,c.session HAVING count(*)=1
         )
         SELECT c.id FROM owned o JOIN chats c ON c.id=o.chat JOIN bots b ON b.id=c.bot
         WHERE c.bot=?2 AND b.archived=0 AND b.home=?3 AND c.cwd=b.home
           AND c.room IS NULL AND c.kind<>'group'",
        params![hits,bot,home])?;
    Ok(rows.into_iter().map(|c|c.s("id").to_owned()).collect())
}

pub fn search(db: &Store, p: &V, bot: &V, legacy: &mut V) -> Result<()> {
    let q = p.s("query").trim().to_lowercase();
    ensure!(q.chars().count() <= 200, "検索語は200文字までです");
    let cap = p["limit"].as_i64().unwrap_or(30).clamp(1, 100) as usize;
    let grouped = p.yes("chatSearch");
    let indexed = if grouped && p["searchBody"] != false {
        indexed_chats(db, bot.as_str().context("bot_not_found")?, p.s("query").trim()).unwrap_or_default()
    } else {
        Default::default()
    };
    // Every task name is searchable. Attribute the hidden worker's own
    // title, preview and indexed text once per parent, to its newest Dispatch.
    let mut rows=db.rows("SELECT c.id,c.title,c.kind,coalesce(d.parent,c.parent) AS parent,c.agent,c.bot,c.closed,c.room,
        CASE WHEN ?4 THEN coalesce(nullif(d.label,''),i.title)
             ELSE (SELECT label FROM dispatches WHERE worker=c.id ORDER BY id DESC LIMIT 1) END AS label,
        CASE WHEN ?4 THEN CAST(d.id AS TEXT)
             ELSE (SELECT CAST(id AS TEXT) FROM dispatches WHERE worker=c.id ORDER BY id DESC LIMIT 1) END AS dispatchKey,
        d.id IS NOT NULL AND EXISTS(SELECT 1 FROM dispatches newer WHERE newer.worker=c.id
            AND coalesce(newer.parent,c.parent)=coalesce(d.parent,c.parent)
            AND (coalesce(newer.created,0),newer.id)>(coalesce(d.created,0),d.id)) AS earlier,
        (SELECT s.title FROM executions e JOIN schedules s ON s.id=e.job WHERE e.chat=c.id AND c.kind='auto' ORDER BY e.id DESC LIMIT 1) AS originName,
        (SELECT substr(m.body,1,200) FROM chat_messages m WHERE m.chat=c.id AND m.role IN ('owner','agent','peer','automation') ORDER BY m.id DESC LIMIT 1) AS preview,
        coalesce((SELECT max(coalesce(m.finished,m.created)) FROM messages m WHERE m.chat=c.id),c.created) AS activity,
        CASE WHEN c.kind='home' AND c.closed=0 THEN 0 WHEN c.closed!=0 THEN 4
             WHEN EXISTS(SELECT 1 FROM approvals a WHERE a.chat=c.id AND a.state='open')
                 OR EXISTS(SELECT 1 FROM dispatches d WHERE d.parent=c.id AND d.state='waiting') THEN 1
             WHEN EXISTS(SELECT 1 FROM messages m WHERE m.chat=c.id AND m.delivery='running')
                 OR EXISTS(SELECT 1 FROM dispatches d WHERE d.parent=c.id AND d.state='running') THEN 2 ELSE 3 END AS rank,
        CASE WHEN ?3 THEN b.home<>'' AND c.cwd=b.home AND EXISTS(SELECT 1 FROM chat_messages WHERE chat=c.id AND role NOT IN ('copy','tool') AND instr(lower(body),?1)>0) ELSE 0 END AS content
        FROM chats c JOIN bots b ON b.id=c.bot
        LEFT JOIN dispatches d ON ?4 AND c.kind='worker' AND d.worker=c.id
        LEFT JOIN items i ON i.id=d.item AND i.bot=c.bot
        WHERE b.archived=0 AND (?2 IS NULL OR b.id=?2)
        ORDER BY rank,activity DESC,c.created DESC,c.rowid DESC,d.created DESC,d.id DESC",
        params![q,bot,!grouped && p["searchBody"]!=false,grouped])?;
    let mut earlier = std::collections::HashSet::new();
    for row in &mut rows {
        if row.as_object_mut().unwrap().remove("earlier") == Some(json!(1)) {
            earlier.insert(row.s("dispatchKey").to_owned());
            row["title"] = row["label"].clone();
            row["preview"] = V::Null;
        }
    }
    // Whole phrase before all words, without mixing title and preview.
    let score_text = |value:&str| {
        let text=value.to_lowercase();
        if text.contains(&q) { 2 } else { u8::from(q.split_whitespace().all(|word|text.contains(word))) }
    };
    let score = |row: &V| -> u8 {
        if earlier.contains(row.s("dispatchKey")) {return score_text(row.s("label"));}
        if row.yes("content") || indexed.contains(row.s("id")) { return 2; }
        let origin = match row.s("kind") {
            "home" => "Home ホーム", "auto" => "Automation オートメーション",
            "worker" => "Worker ワーカー", _ => "Side chat サイドチャット",
        };
        [row.s("title"),row.s("label"),row.s("originName"),row.s("preview"),origin]
            .into_iter().map(score_text).max().unwrap_or(0)
    };
    let mut workers = std::collections::HashMap::<&str, Vec<(u8,&V)>>::new();
    let mut rooms = std::collections::HashMap::new();
    let mut homes = std::collections::HashMap::new();
    for c in &rows {
        if c["kind"]=="home" && !c.yes("closed") { homes.insert(c.s("bot"), c.s("id")); }
        if c["kind"]=="group" { rooms.insert(c.s("id"),c.s("bot")); }
    }
    for c in &rows {
        if c["kind"] != "worker" { continue; }
        let rank = score(c);
        if rank == 0 { continue; }
        let mut parent = c.s("parent");
        if let Some(owner) = rooms.get(parent) {
            let Some(home) = homes.get(owner) else {continue};
            parent=home;
        }
        workers.entry(parent).or_default().push((rank,c));
    }
    let mut ranked = Vec::new();
    for c in &rows {
        if matches!(c.s("kind"),"group"|"worker") { continue; }
        let own = score(c);
        let mut children = workers.remove(c.s("id")).unwrap_or_default();
        children.sort_by_key(|(score,_)|std::cmp::Reverse(*score));
        let top = children.first().map(|r| r.0).unwrap_or(0);
        if own.max(top) == 0 { continue; }
        let mut counts = std::collections::HashMap::<&str,usize>::new();
        let hits = if top>own {
            children.into_iter().filter_map(|(_,row)| {
                let n = counts.entry(row.s("parent")).or_default();
                *n += 1;
                (*n <= 8).then(||row.clone())
            }).collect::<Vec<_>>()
        } else { vec![] };
        ranked.push((own.max(top), c, hits));
    }
    ranked.sort_by_key(|r|std::cmp::Reverse(r.0));
    let more = ranked.len().saturating_sub(cap);
    let mut matches = vec![];
    let mut chats = vec![];
    for (_, c, children) in ranked.into_iter().take(cap) {
        let keys = (!children.is_empty()).then(|| children.iter().map(|d| if d["dispatchKey"].is_string(){d["dispatchKey"].clone()}else{d["id"].clone()}).collect::<Vec<_>>());
        matches.push(json!({"chatId":c["id"],"workerKeys":keys}));
        let mut c=c.clone();
        c["workers"] = json!(children);
        chats.push(c);
    }
    if !chats.is_empty() {
        let selected = chats.iter().map(|c| c["id"].clone()).collect::<Vec<_>>();
        let mut tree = queries::chats(
            db,
            "search.tree",
            &json!({"bot":bot,"closed":true,"selected":selected}),
        )?;
        let mut nodes = tree["chats"]
            .take()
            .as_array()
            .into_iter()
            .flatten()
            .map(|n| (n.s("id").to_string(), n.clone()))
            .collect::<std::collections::HashMap<_, _>>();
        for c in chats.iter_mut() {
            if let Some(mut node) = nodes.remove(c.s("id")) {
                node["workers"] = c["workers"].take();
                *c = node;
            }
        }
    }
    legacy["chats"] = json!(chats);
    legacy["matches"] = json!(matches);
    legacy["more"] = json!(more);
    Ok(())
}
pub fn workers(c: &mut V, p: &V, mut rows: Vec<V>) -> Result<()> {
    c["unreadCount"] = c["unread"].clone();
    c["unread"] = json!(c.n("unread") > 0);
    c["finishedTotal"] = json!(rows.iter().filter(|r| r.n("ended") > 0).count());
    c["failedTotal"] = json!(
        rows.iter()
            .filter(|r| matches!(r.s("state"), "failed" | "abandoned"))
            .count()
    );
    let mut finished = vec![];
    let mut active = vec![];
    rows.sort_by_cached_key(|r| std::cmp::Reverse((r.n("ended"), r.n("id"))));
    for mut r in rows {
        let key = r.n("id").to_string();
        r["key"] = json!(key);
        r["dispatchId"] = r["key"].clone();
        r["startedAt"] = r["created"].clone();
        if r["address"].is_string() {
            r["paneKey"] = r["address"].clone();
        }
        if r["worker"].is_string() {
            r["worktreeId"] = r["worker"].clone();
        }
        if r.n("ended") > 0 {
            r["settledAt"] = r["ended"].clone();
        }
        r["dispatchState"] = r["state"].clone();
        r["state"] = json!(match r.s("state") {
            "reported" | "completed" | "done" => "done",
            "waiting" => "needs-you",
            "running" if r.yes("approving") => "needs-you",
            "running" => "running",
            _ => "failed",
        });
        let at = r.n("ended");
        if at == 0 {
            active.push(r);
            continue;
        }
        if let Some(cursor) = p.get("finishedAfter") {
            let time = cursor["at"]
                .as_i64()
                .context("終了時刻を指定してください")?;
            let after = cursor.field("key", 128)?.parse::<i64>()?;
            if (at, r.n("id")) >= (time, after) {
                continue;
            }
        }
        finished.push(r);
    }
    let count = p["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize;
    let more = finished.len() > count;
    finished.truncate(count);
    if let Some(r) = finished.last().filter(|_| more) {
        c["finishedAfter"] = json!({"at":r["ended"],"key":r["key"]});
    }
    c["hasMoreFinished"] = json!(more);
    c["runningTotal"] = json!(active.len());
    c["running"] = json!(active);
    c["finished"] = json!(finished);
    c["activeWorkers"] = json!(active);
    c["finishedWorkers"] = json!(finished);
    active.extend(finished);
    c["dispatches"] = json!(active);
    Ok(())
}
pub fn activity(db: &Store, bot: &str) -> Result<V> {
    let b = db.bot(bot)?;
    let sessions=db.rows("SELECT c.id AS sessionId,c.title AS label,c.kind,c.agent,c.closed,(SELECT max(created) FROM messages WHERE chat=c.id) AS lastAt,EXISTS(SELECT 1 FROM messages WHERE chat=c.id AND delivery='running') AS running FROM chats c WHERE c.bot=? ORDER BY lastAt DESC",[bot])?;
    let workers=db.rows("WITH RECURSIVE ancestry(child,top) AS (
            SELECT d.id,coalesce(d.parent,c.parent) FROM dispatches d JOIN chats c ON c.id=d.worker
            WHERE c.bot=?1 AND c.kind='worker'
            UNION SELECT a.child,c.parent FROM ancestry a JOIN chats c ON c.id=a.top WHERE c.kind='worker' AND c.bot=?1
        ) SELECT d.id,d.item,d.label,d.worker,d.state,d.parent,d.created,d.ended,d.summary,d.progress_note,t.title AS originTitle,t.kind AS originKind,c.address AS paneKey,c.title,
          EXISTS(SELECT 1 FROM approvals WHERE chat=d.worker AND state='open') AS permission
          FROM dispatches d JOIN ancestry a ON d.id=a.child JOIN chats t ON t.id=a.top AND t.kind!='worker' AND t.bot=?1 JOIN chats c ON c.id=d.worker
          WHERE NOT EXISTS(SELECT 1 FROM settings WHERE name='work.closed/'||d.id)
          ORDER BY d.ended IS NULL DESC,d.ended DESC,d.id DESC",[bot]).unwrap_or_else(|e| {
              eprintln!("Worker の記録を取得できません　{e:#}");
              vec![]
          });
    let runs=db.rows("SELECT e.id,e.job,e.chat,e.created,e.ack_at,m.delivery,m.error,e.status,coalesce(m.finished,e.ack_at,e.created) AS at,s.title AS automationName
        FROM executions e JOIN chats c ON c.id=e.chat JOIN messages m ON m.id=e.message JOIN schedules s ON s.id=e.job
        WHERE c.bot=?1 AND s.kind='normal' AND (
          e.id IN (SELECT x.id FROM executions x JOIN chats y ON y.id=x.chat JOIN schedules z ON z.id=x.job
              WHERE y.bot=?1 AND z.kind='normal' ORDER BY x.id DESC LIMIT 100)
          OR e.id=(SELECT max(x.id) FROM executions x WHERE x.job=s.id)
          OR (e.status IS NULL AND m.delivery IN ('queued','held','running')))
        ORDER BY e.id DESC",[bot]).unwrap_or_default();
    let mut up = json!({"suggestions":db.rows("SELECT id,title,body AS ask,why,link,created AS createdAt FROM active_suggestions WHERE bot=? AND kind='look' ORDER BY id",[bot])?});
    let policy=look::summary(db,bot)?;
    up["settings"]=look::policy(&policy);
    up["state"]=policy["state"].clone();
    for key in ["seenAt","running","lastLookedAt","error"] {up[key]=policy["state"][key].clone();}
    up["items"] = up["suggestions"].clone();
    for row in up["items"].as_array_mut().unwrap() {
        row["id"] = json!(row.n("id").to_string());
        for k in ["title", "why", "ask"] {
            if row[k].is_null() {
                row[k] = json!("");
            }
        }
    }
    if !matches!(b.s("agent"),"claude"|"codex") || !up["settings"].yes("on"){up=V::Null;}
    let approvals=db.rows("SELECT a.id,a.chat AS chatId,a.description,a.created AS at FROM approvals a JOIN chats c ON c.id=a.chat WHERE c.bot=? AND a.state='open' ORDER BY a.created",[bot])?;
    let mut live = vec![];
    let mut active = vec![];
    let mut completed = vec![];
    for mut w in workers {
        w["kind"] = json!("worker");
        w["key"] = json!(format!("dispatch:{}", w.n("id")));
        w["dispatchId"] = json!(w.n("id").to_string());
        w["origin"] = match w.s("originKind") {
            "home" => json!({"kind":"chat"}),
            "automation" => json!({"kind":"automation","name":w["originTitle"]}),
            _ => json!({"kind":"session","label":w["originTitle"]}),
        };
        w["dot"] = json!(if w.yes("permission") {
            "permission"
        } else {
            match w.s("state") {
                "running" => "working",
                "waiting" => "waiting",
                "reported" => "done",
                "stopped" | "abandoned" => "interrupted",
                _ => "failed",
            }
        });
        w["at"] = w["ended"]
            .as_i64()
            .map_or_else(|| w["created"].clone(), V::from);
        if w["ended"].is_i64() {
            completed.push(w);
        } else {
            live.push(w);
        }
    }
    let mut latest = std::collections::HashMap::new();
    for r in &runs {
        let status = match r["status"].as_str().unwrap_or(r.s("delivery")) {
            "queued" if r["ack_at"].is_number() => "dispatched",
            "queued" | "held" => "pending",
            "running" if r["ack_at"].is_null() => "dispatching",
            "running" => "dispatched",
            "sent" | "saved" => "completed",
            s @ ("completed"
            | "pending"
            | "dispatching"
            | "dispatched"
            | "skipped_precheck"
            | "skipped_unavailable"
            | "skipped_missed"
            | "skipped_needs_interactive_auth") => s,
            _ => "dispatch_failed",
        };
        let ongoing = matches!(status, "pending" | "dispatching" | "dispatched");
        let row = json!({"kind":"run","key":format!("run:{}",r.n("id")),"runId":r.n("id").to_string(),"automationId":r.n("job").to_string(),"automationName":r["automationName"],"sessionId":r["chat"],"at":r["at"],"status":status,
            "dot":if ongoing{"working"}else if status=="completed"{"done"}else if status.starts_with("skipped"){"idle"}else{"failed"}});
        latest
            .entry(r.n("job"))
            .or_insert_with(|| json!({"at":r["at"],"status":status,"id":r["id"]}));
        if ongoing {
            active.push(row)
        } else {
            completed.push(row)
        }
    }
    let mut automations = vec![];
    let mut waits = vec![];
    let claimed=schedule::claimed_waits(db)?;
    for s in db.rows("SELECT s.* FROM schedules s JOIN chats c ON c.id=s.chat WHERE c.bot=? AND s.kind='normal'
        ORDER BY s.created_at,s.id",[bot])?{
        if claimed.contains(&s.n("id")){continue}
        let auto=jobs::client(db,&s)?;
        if auto["bot"].is_object() && auto["bot"]["botId"]!=bot || auto["workspaceId"].is_string(){continue}
        let last=latest.get(&s.n("id"));
        let mut row=json!({"key":format!("automation:{}",s.n("id")),"createdAt":auto["createdAt"],"automation":auto,"failing":false});
        if let Some(last)=last{
            row["lastRun"]=json!({"at":last["at"],"status":last["status"]});
            if s.yes("enabled") && matches!(last.s("status"),"dispatch_failed"|"skipped_needs_interactive_auth"){
                row["latestRunId"]=json!(last.n("id").to_string());
                row[if last["status"]=="dispatch_failed"{"failing"}else{"needsSignIn"}]=json!(true);
            }
        }
        if s["deadline"].is_i64(){waits.push(row);}else{automations.push(row);}
    }
    waits.sort_by_key(|r|r["automation"]["once"]["by"].as_i64().unwrap_or(i64::MAX));
    completed.sort_by_key(|r| std::cmp::Reverse(r.n("at")));
    completed.truncate(20);
    Ok(
        json!({"readAt":now(),"sessions":sessions,"workers":live,"runs":runs,"upNext":up,"bot":b["name"],"approvals":approvals,"waits":waits,"inProgress":active,"completed":completed,"automations":automations}),
    )
}

// One local request for the host window. A hidden view cannot acknowledge
// a stale request, and rapid selections leave only the latest target.
pub fn offer_open(db: &Store, chat: &str) -> Result<V> {
    offer_navigation(db, chat, false)
}
pub fn offer_navigation(db: &Store, chat: &str, from_worktree: bool) -> Result<V> {
    let mut request = json!({"chat":chat,"key":uid(),"expires":now()+20_000});
    if from_worktree {
        request["worktree"] = json!(true);
    }
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES('ui.open',?)",
        params![request],
    )?;
    Ok(request)
}
pub fn claim_open(db: &Store, p: &V) -> Result<V> {
    let key = p.field("key", 64)?;
    let changed=db.exec("DELETE FROM settings WHERE name='ui.open' AND json_extract(value,'$.key')=? AND json_extract(value,'$.expires')>? AND EXISTS(SELECT 1 FROM chats c JOIN bots b ON b.id=c.bot WHERE c.id=json_extract(value,'$.chat') AND c.id=? AND c.closed=0 AND b.archived=0)",params![key,now(),p["chat"]])?;
    Ok(json!({"claimed":changed==1}))
}

// BotWorkRecord.list follows the run back to the conversation that started
// it. A worker's follow-ups do not become additional work entries.
// Dispatch IDs are immutable, even when the same terminal is reused. Never
// rewrite the dispatch or change its lifecycle when forgetting a work record.
pub fn close_work(db: &Store, chat: &str, reason: &str) -> Result<usize> {
    // Removed dispatches need no tombstone once the retention period expires.
    // A live dispatch must never reappear just because its close is old.
    let _ = db.exec("DELETE FROM settings WHERE name IN (
            SELECT s.name FROM settings s WHERE s.name GLOB 'work.closed/*' AND json_valid(s.value)
              AND json_extract(s.value,'$.at') < ?1
              AND NOT EXISTS(SELECT 1 FROM dispatches WHERE id=CAST(substr(s.name,13) AS INTEGER))
            LIMIT 256)",[now()-30*86400000]);
    db.exec("WITH RECURSIVE lineage(id) AS (
        SELECT ?1 UNION SELECT c.id FROM chats c JOIN lineage l ON c.parent=l.id WHERE c.kind='worker'
    ) INSERT OR IGNORE INTO settings(name,value)
      SELECT 'work.closed/'||d.id, json_object('reason',?2,'at',?3)
      FROM dispatches d WHERE d.parent IN lineage AND d.worker IS NOT NULL",
        params![chat, reason, now()])
}


// Use the last successful GitHub synchronization for this conversation only.
// Older dispatches are eligible until that work was explicitly closed.
pub fn related_pull_requests(db:&Store,c:&V,limit:usize)->Result<Vec<V>> {
    if limit==0 || !matches!(c.s("kind"),"chat"|"home") || !db.features()?.github {
        return Ok(Vec::new());
    }
    let mut found=vec![];
    let started=std::time::Instant::now();
    let rows=db.rows("SELECT d.pull_request,d.worktree,d.branch FROM dispatches d JOIN chats w ON w.id=d.worker
        WHERE d.parent=?1 AND w.bot=?2 AND d.pull_request IS NOT NULL AND d.state NOT IN ('stopped','canceled','abandoned')
          AND (d.origin>?3 OR ?3=0)
          AND NOT EXISTS(SELECT 1 FROM settings WHERE name='work.closed/'||d.id)
        ORDER BY d.id DESC LIMIT 100",params![c["id"],c["bot"],c.n("work_since").max(c.n("launch"))])?;
    for row in rows {
        if started.elapsed().as_millis()>=1500 || found.len()>=limit {break;}
        let Ok(pr)=serde_json::from_str::<V>(row.s("pull_request")) else {continue;};
        let number=pr.n("number");
        let repo=pr.s("repo");
        if number<=0 || repo.split('/').count()!=2 || !repo.bytes().all(|b|b.is_ascii_alphanumeric() || b"._-/".contains(&b))
            || row["branch"]!=pr["branch"] || workers::gone(db,row.s("worktree")) {continue;}
        if !matches!(pr["state"].as_str(),None|Some("open"|"draft")) {
            let hash=pr.s("headSha");
            let dir=Path::new(row.s("worktree"));
            if !dir.is_absolute() || !dir.starts_with(db.root.join("worktrees")) || hash.is_empty()
                || !workers::git(dir,&["rev-parse","--verify","HEAD"]).is_ok_and(|head|head==hash) {continue;}
        }
        let entry=json!({"repo":repo,"number":number,"draft":pr.yes("draft")});
        if !found.contains(&entry){found.push(entry);}
    }
    Ok(found)
}

pub fn work(db: &Store, bot: &str, active: bool) -> Result<V> {
    work_projection(db,bot,active,true)
}
pub(super) fn work_projection(db: &Store, bot:&str, active:bool, close:bool)->Result<V>{
    let mut workspaces=db.rows("SELECT w.*,c.title,c.closed,c.agent,coalesce(w.space,w.chat) AS id,c.title AS name FROM workspaces w JOIN chats c ON c.id=w.chat WHERE c.bot=? ORDER BY w.created DESC",[bot])?;
    workspaces.retain(|w| !workers::gone(db, w.s("folder")));
    let mut items=db.rows("WITH RECURSIVE origins(dispatch,source) AS (
   SELECT d.id,coalesce(d.parent,c.parent) FROM dispatches d JOIN chats c ON c.id=d.worker WHERE c.bot=?1 AND d.worker IS NOT NULL
   UNION SELECT a.dispatch,c.parent FROM origins a JOIN chats c ON c.id=a.source WHERE c.kind='worker' AND c.bot=?1
 ) SELECT CAST(d.id AS TEXT) AS id,CAST(d.id AS TEXT) AS dispatchId,coalesce(d.label,c.title) AS title,c.agent,
   coalesce(d.worktree,c.cwd) AS workspace,d.repository,d.parent_workspace AS parentWorkspace,d.pull_request,d.created AS startedAt,
   d.state,d.progress_note,d.progress_updated AS progressUpdatedAt,d.start_issue,
   EXISTS(SELECT 1 FROM settings s WHERE s.name='work.closed/'||d.id) AS forgotten,
   h.title AS origin_title,h.id AS chatId FROM dispatches d
   JOIN chats c ON c.id=d.worker JOIN origins a ON a.dispatch=d.id
   JOIN chats h ON h.id=a.source AND h.kind!='worker'
   WHERE h.bot=?1 AND (h.work_since IS NULL OR h.work_since=0 OR d.origin>h.work_since
       OR d.origin IS NULL AND d.created>coalesce((SELECT created FROM messages WHERE id=h.work_since),0))
   ORDER BY d.created DESC,d.id DESC",[bot])?;
    let mut seen=std::collections::HashSet::new();
    items.retain_mut(|row| {
        row["current"]=json!(seen.insert(row.s("chatId").to_owned()));
        if row.yes("forgotten") { return false; }
        row.as_object_mut().unwrap().remove("forgotten");
        let reason=if workers::gone(db,row.s("workspace")) { "workspace_gone" }
            else if matches!(row.s("state"),"stopped"|"abandoned"|"canceled") {"stopped"}
            else if row["state"]=="failed" && !row.s("start_issue").is_empty() {"start_failed"}
            else {""};
        row.as_object_mut().unwrap().remove("start_issue");
        if reason.is_empty() {return true;}
        if !close {return false;}
        if let Err(e)=db.exec("INSERT OR IGNORE INTO settings(name,value) VALUES(?,?)",
            params![format!("work.closed/{}",row.s("id")),json!({"reason":reason,"at":now()})]) {
            eprintln!("仕事の終了を次回確認します　{e:#}");
        }
        false
    });
    for r in &mut items {
        r["source"] = json!({"source":"app","title":r["origin_title"]});
        r["workspace"] = json!(
            Path::new(r.s("workspace"))
                .file_name()
                .and_then(|s| s.to_str())
        );
        r["server"] = V::Null;
        r["pr"] = if db.features()?.github {
            serde_json::from_str(r.s("pull_request")).unwrap_or(V::Null)
        } else {
            V::Null
        };
        r.as_object_mut().unwrap().remove("pull_request");
        if r["agent"] == "agy" {
            r["agent"] = json!("antigravity");
        }
        r["state"] = json!(match r.s("state") {
            "running" | "waiting" => "working",
            "reported" | "done" => "completed",
            "stopped" | "abandoned" | "canceled" => "stopped",
            "quota" | "failed" => "failed",
            _ => "unverifiable",
        });
        if r["state"] == "working" && !r.s("progress_note").is_empty() {
            r["progressNote"] = r["progress_note"].clone();
        }
    }
    if active {
        items.retain(|r| r["state"]=="working" || r["state"]=="unverifiable" ||
            r["state"]=="completed" && r["pr"].is_object() &&
            matches!(r["pr"]["state"].as_str(),None|Some("open"|"draft")));
    }
    Ok(json!({"botName":db.bot(bot)?["name"],"workspaces":workspaces,"items":items}))
}
