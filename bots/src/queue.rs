//! Personal chat admission and delivery. All mutations run in the same write
//! transaction as the message, before waking the terminal.
use super::*;
use store::hash;
mod actions;
mod agent;
pub(crate) use actions::{change, replay, save};
pub(crate) use agent::switch;

fn personal(c: &V) -> bool {
    c["room"].is_null() && matches!(c.s("kind"), "home" | "chat")
}
fn ordinary(m: &V) -> bool {
    m["role"] == "owner"
        && m["item"].is_null()
        && context::input::personal(m)
        && m["purpose"]
            .as_str()
            .is_some_and(|s| s.is_empty() || s == "retry")
}
fn command(m: &V) -> bool {
    store::chat_goal::guarded(m) || m.s("body").trim_start().starts_with('/')
        || !m["interaction_mode"].is_null() && provider::claude_mode::command("codex",m.s("body")).is_some()
}
pub(super) fn check_interaction_mode(db: &Store, c: &V, op: &str, p: &V) -> Result<()> {
    store::offers::owner(p)?;
    let plain = match provider::claude_mode::command(c.s("agent"),p.s("body")) {
        Some((mode,text)) => p["options"]["interactionMode"] == mode && !text.trim().is_empty()
            && !text.trim_start().starts_with('/'),
        None => !p.s("body").trim_start().starts_with('/'),
    };
    ensure!(
        matches!(op, "chat.sendChecked" | "chat.sendReferenced")
            && personal(c)
            && (c["agent"]=="claude" || c["agent"]=="codex" && p["expectedChat"]["interactionVersion"].is_i64())
            && c["bot"] == p["botId"]
            && p["expectedChat"]["agent"] == c["agent"]
            && p["expectedChat"]["effectivePermission"].is_string()
            && p["expectedChat"]["effectivePermission"] != "read"
            && p["expectedChat"]["botRevision"].is_i64()
            && p["optionsAgent"] == c["agent"]
            && matches!(c.s("launch_arguments"), ""|"[]")
            && !db.has("SELECT 1 FROM settings WHERE name IN ('chat.target/'||?1,'chat.switch/'||?1,'chat.blockedSwitch/'||?1)",[c.s("id")])?
            && matches!(p["options"].s("interactionMode"), "plan" | "default")
            && p["options"].as_object().is_some_and(|o| o.len() == 1)
            && p["permissionMode"].is_null()
            && (p["targetSelection"].is_null()
                || p["targetSelection"]==json!({"agent":c["agent"]})
                    && p["expectedChat"]["interactionVersion"].is_i64()
                    && p["options"]["interactionMode"]=="plan"
                    && provider::claude_mode::command("codex",p.s("body")).is_none())
            && p["targetAgent"].is_null()
            && p["stagedTarget"].is_null() && p["importPlan"].is_null()
            && !p.yes("firstMessage") && !p.yes("forceSteer")
            && plain
            && !context::github_chat(db, c.s("id"))?,
        "計画モードの個別の会話と実行条件を確認してください"
    );
    Ok(())
}
pub(super) fn same_audience(c: &V, active: &V, next: &V) -> bool {
    // A cross-host recipient belongs to exactly one owner message. A steer
    // would share its running message and skip the next recipient check.
    if mentions::routes::scoped(active) || mentions::routes::scoped(next) {
        return false;
    }
    // Stop marks a returned personal post as a retry. It can still be
    // steered into a new owner turn without changing the turn's audience.
    context::audience(c, active) == context::audience(c, next)
        || personal(c)
            && context::owner(c, active)
            && ordinary(next)
            && next["purpose"] == "retry"
            && !context::command(next)
            && !store::chat_goal::guarded(next)
}
fn body(c: &str, text: &str, attachments: &V) -> V {
    json!({"chat":c,"body":text,"attachments":attachments.as_array().cloned().unwrap_or_default()})
}
pub(crate) fn fingerprint(c: &str, text: &str, attachments: &V) -> String {
    fingerprint_with_skills(c,text,attachments,&V::Null)
}
fn fingerprint_with_skills(c:&str,text:&str,attachments:&V,skills:&V) -> String {
    let mut input = body(c,text,attachments);
    if skills.as_array().is_some_and(|a|!a.is_empty()) {
        input["skills"]=skills.clone();
    }
    hash(&input.to_string())
}
fn settings(c: &V, b: &V) -> (String, String) {
    let options = provider::settings(c, b, &V::Null);
    (
        hash(&options.to_string()),
        options.s("permission").to_owned(),
    )
}
fn verify_images(db: &Store, paths: &[V]) -> Result<()> {
    ensure!(paths.len() <= 20, "添付は20件までです");
    let mut bytes = 0;
    for file in paths {
        let path = Path::new(file.as_str().context("画像を確認してください")?);
        let folder = db.root.join("attachments");
        ensure!(
            path.parent() == Some(folder.as_path()) && !folder.is_symlink(),
            "添付の保存先が変わりました"
        );
        bytes += files::verify(path)?.len();
        ensure!(bytes <= files::MESSAGE_IMAGE_BYTES, "画像は合計64 MiBまでです");
    }
    Ok(())
}

pub(super) fn capacity(
    db: &Store,
    chat: &str,
    personal: bool,
    skip: i64,
    prompt: &str,
    images: &V,
    skills: &V,
) -> Result<()> {
    let max = if personal {
        1024 * 1024
    } else {
        1024 * 1024 - 257 * 1024
    };
    let mut size = body(chat, prompt, images).to_string().len();
    if skills.is_array() { size+=skills.to_string().len(); }
    for row in db.rows("SELECT m.body,m.attachments,json_extract(m.card,'$.hostInput.skills') AS skills FROM messages m LEFT JOIN queue_cards q ON q.message=m.id
        WHERE m.chat=? AND m.id<>? AND (m.delivery='queued' OR (m.delivery='failed' AND q.paused='stopped'))",
        params![chat,skip])? {
        let attachments:V=serde_json::from_str(row.s("attachments"))?;
        size+=body(chat,row.s("body"),&attachments).to_string().len()+row.s("skills").len();
    }
    ensure!(
        size <= max,
        "queueTooLarge: 送信待ちの本文が上限を超えました"
    );
    Ok(())
}

pub(super) fn previous_input(db: &Store, c: &V, p: &V, receipt: Option<&str>) -> Result<Option<V>> {
    if !personal(c) {
        return Ok(None);
    }
    let chat = c.s("id");
    if let Some(nonce) = p["nonce"].as_str() {
        text(nonce, 256)?;
        let key = fingerprint_with_skills(chat, p.s("body"), &p["attachments"],&p["skills"]);
        if let Some(row) = db
            .rows(
                "SELECT m.id,m.chat,m.role,m.delivery,m.body,m.attachments,m.interaction_mode,m.interaction_receipt,
                coalesce(m.queue_pos,m.id) AS position,q.original_hash,q.paused,q.origin_chat,q.admission
            FROM messages m LEFT JOIN queue_cards q ON q.message=m.id WHERE m.nonce=?",
                [nonce],
            )?
            .pop()
        {
            let original = match row["original_hash"].as_str() {
                Some(s) => s.to_string(),
                None => fingerprint(
                    chat,
                    row.s("body"),
                    &serde_json::from_str(row.s("attachments"))?,
                ),
            };
            let moved = row["origin_chat"] == chat
                && row["chat"] != chat
                && db.has(
                    "SELECT 1 FROM chats WHERE id=? AND bot=?",
                    params![row["chat"], c["bot"]],
                )?;
            ensure!(
                row["role"] == "owner" && (row["chat"] == chat || moved)
                    && row["interaction_receipt"].as_str()==receipt
                    && (receipt.is_some() || (row["admission"]=="queued" || key == original)
                        && row["interaction_mode"] == p["options"]["interactionMode"]),
                "messageIdReused: この送信番号は使用済みです"
            );
            return Ok(Some(
                json!({"message":row["id"],"fingerprint":original,"replayed":true,"destination":row["chat"],
                "outcome":if row["paused"]=="stopped"{"returned"}else{row.s("delivery")},"position":row["position"]}),
            ));
        }
        if let Some(row) = db
            .rows("SELECT * FROM queue_withdrawals WHERE nonce=?", [nonce])?
            .pop()
        {
            ensure!(
                (row["chat"] == chat
                    || row["origin_chat"] == chat
                        && db.has(
                            "SELECT 1 FROM chats WHERE id=? AND bot=?",
                            params![row["chat"], c["bot"]]
                        )?)
                    && row["interaction_receipt"].as_str()==receipt
                    && (receipt.is_some() || (row.yes("queued") || row["original_hash"] == key)
                        && row["interaction_mode"] == p["options"]["interactionMode"]),
                "messageIdReused: この送信番号は使用済みです"
            );
            return Ok(Some(
                json!({"message":row["message"],"destination":row["chat"],"replayed":true,"outcome":"withdrawn","combined":row["combined"]}),
            ));
        }
    }
    Ok(None)
}

pub(super) fn admission(db: &Store, c: &V, p: &V) -> Result<Option<V>> {
    if !personal(c) {
        return Ok(None);
    }
    if let Some(result)=previous_input(db,c,p,None)? {
        return Ok(Some(result));
    }
    let chat = c.s("id");
    agent::validate(db, c, p)?;
    // A stale source agent never supplies model, effort or permission options.
    ensure!(
        p["optionsAgent"].is_null() || p["optionsAgent"] == c["agent"] || p["options"].is_null(),
        "Agent の設定が変わりました"
    );
    if p["queueOnly"] == true && !pending(db, chat, 0)? {
        return Ok(Some(json!({"outcome":"immediate"})));
    }
    Ok(None)
}
fn pending(db: &Store, chat: &str, skip: i64) -> Result<bool> {
    db.has("SELECT 1 FROM messages WHERE chat=?1 AND id<>?2 AND (delivery='running' OR
        (delivery IN ('queued','held') AND NOT EXISTS(SELECT 1 FROM queue_cards q WHERE q.message=messages.id
          AND (q.held=1 OR q.paused IS NOT NULL))))
        UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'",params![chat,skip])
}
pub(super) fn record(db: &Store, c: &V, p: &V, id: i64) -> Result<V> {
    if !personal(c) {
        return Ok(json!({"message":id}));
    }
    let chat = c.s("id");
    let bot = db.bot(c.s("bot"))?;
    if let Some(mode) = p["options"]["interactionMode"].as_str() {
        ensure!(matches!(c.s("agent"),"claude"|"codex") && db.exec(
            "UPDATE messages SET interaction_mode=?,interaction_agent=?,interaction_model=?,interaction_version=?,
             interaction_permission=?,steer=0 WHERE id=? AND chat=? AND role='owner'",
            params![mode,c["agent"],c["model"],p["expectedChat"]["interactionVersion"],
                p["expectedChat"]["effectivePermission"],id,chat])? == 1, "送信先が変わりました");
    } else if c["plan_mode"]=="plan" && c["kind"]=="home" && c["switch_permission"].is_string()
        && p["expectedChat"]["interactionVersion"].is_i64() {
        db.exec("UPDATE messages SET home_target=?,steer=0 WHERE id=? AND chat=? AND role='owner'",
            params![bot["agent"],id,chat])?;
    }
    let explicit = agent::explicit(p);
    let choice = explicit
        .map(|agent| agent::candidate(c, &bot, agent))
        .transpose()?;
    let (options, permission) = settings(choice.as_ref().unwrap_or(c), &bot);
    let running = db
        .rows(
            "SELECT id FROM messages WHERE chat=? AND delivery='running' ORDER BY id LIMIT 1",
            [chat],
        )?
        .pop();
    let busy = pending(db, chat, id)?;
    let another = explicit.is_some_and(|a| a != c.s("agent"));
    let target = running.as_ref().filter(|_| !another).map(|r| r.n("id"));
    let key = fingerprint_with_skills(chat, p.s("body"), &p["attachments"],&p["skills"]);
    let admission = if busy { "queued" } else { "immediate" };
    db.exec("INSERT INTO queue_cards(message,settings_hash,permission,agent,target,original_hash,admission,explicit,origin_chat)
        VALUES(?,?,?,?,?,?,?,?,?)",params![id,options,permission,explicit.unwrap_or(c.s("agent")),target,key,admission,explicit.is_some(),chat])?;
    if busy && !another {
        db.exec("UPDATE queue_cards SET paused='failed' WHERE message=? AND EXISTS(
            SELECT 1 FROM queue_cards q JOIN messages m ON m.id=q.message WHERE m.chat=? AND m.delivery='queued' AND q.paused='failed')", params![id,chat])?;
    }
    if another || p["delivery"]=="queue-if-active" || running.is_some() && db.has(
        "SELECT 1 FROM messages WHERE chat=? AND delivery='queued' AND id<>? AND (nonce LIKE 'goal/%' OR substr(ltrim(body),1,1)='/')",
        params![chat,id])? {
        db.exec("UPDATE messages SET steer=0 WHERE id=?",[id])?;
    }
    Ok(json!({"message":id,"fingerprint":key,"admission":admission,"position":id}))
}

pub(super) fn limit_held(c: &V) -> bool {
    c["retry_message"].is_number() && c.n("retry_at") > now()
}
pub(super) fn record_automation(db: &Store, c: &V, mid: i64) -> Result<()> {
    if personal(c) {
        let (options, permission) = settings(c, &db.bot(c.s("bot"))?);
        db.exec(
            "INSERT INTO queue_cards(message,settings_hash,permission,agent,origin_chat)
            VALUES(?,?,?,?,?)",
            params![mid, options, permission, c["agent"], c["id"]],
        )?;
    }
    Ok(())
}
pub(super) fn pause(db: &Store, c: &V, reason: &str) -> Result<()> {
    if !personal(c) {
        return Ok(());
    }
    db.exec("INSERT INTO queue_cards(message,paused)
        SELECT id,?1 FROM messages WHERE chat=?2 AND delivery='queued' AND steer<>2
        AND role='owner' AND purpose IN ('','retry') AND item IS NULL AND source IS NULL AND coalesce(nonce,'') NOT LIKE 'goal/%'
        AND json_extract(card,'$.hostInput.origin') IS NULL AND coalesce(json_extract(card,'$.hostInput.memorySource'),'')=''
        AND (?1<>'stopped' OR NOT EXISTS(SELECT 1 FROM queue_cards a WHERE a.message=messages.id AND a.admission='immediate'))
        AND NOT EXISTS(SELECT 1 FROM interrupted_inputs i WHERE i.message=messages.id AND i.stopped=1)
        ON CONFLICT(message) DO UPDATE SET paused=excluded.paused,revision=revision+1",
        params![reason,c["id"]])?;
    Ok(())
}
pub(super) fn accepted_predecessor(db: &Store, chat: &str, id: i64) -> Result<()> {
    db.exec("UPDATE queue_cards SET paused=NULL,predecessor=NULL,revision=revision+1 WHERE predecessor=? AND paused='split'
        AND message IN (SELECT id FROM messages WHERE chat=? AND delivery='queued')",params![id,chat])?;
    Ok(())
}
// Only a new personal turn accepted by the provider can lift a Stop.
// A failed launch, agent mail and an individual Send don't resume other cards.
pub(super) fn accepted(db: &Store, c: &V, m: &V) -> Result<()> {
    accepted_predecessor(db, c.s("id"), m.n("id"))?;
    if personal(c) && limit::onward::continues(m) {
        // The failed turn goes on, and with it what waited behind it.
        db.exec("UPDATE queue_cards SET paused=NULL,revision=revision+1 WHERE paused='failed'
            AND message IN (SELECT id FROM messages WHERE chat=? AND delivery='queued')",[c.s("id")])?;
    }
    if personal(c)
        && ordinary(m)
        && !command(m)
        && m.n("id") > c.n("stopped")
        && db.has(
            "SELECT 1 FROM queue_cards WHERE message=? AND admission='immediate'",
            [m.n("id")],
        )?
    {
        resume(db, c.s("id"))?;
    }
    Ok(())
}
fn resume(db: &Store, chat: &str) -> Result<bool> {
    db.exec("UPDATE messages SET delivery='queued',manual_stop=0,error='',finished=NULL,purpose='retry',steer=0
        WHERE chat=? AND delivery='failed' AND manual_stop=1 AND id IN
        (SELECT message FROM queue_cards WHERE paused='stopped')",[chat])?;
    Ok(db.exec(
        "UPDATE queue_cards SET paused=NULL,revision=revision+1 WHERE paused IS NOT NULL AND paused<>'split'
        AND message IN (SELECT id FROM messages WHERE chat=? AND delivery='queued')",
        [chat],
    )? > 0)
}
pub(super) fn released(db: &Store, mid: i64) -> Result<()> {
    db.exec(
        "UPDATE queue_cards SET paused=NULL,held=0,target=NULL,revision=revision+1 WHERE message=?",
        [mid],
    )?;
    Ok(())
}
pub(super) fn blocked(db: &Store, c: &V, m: &V, b: &V, turn: Option<i64>) -> Result<bool> {
    if !personal(c) {
        return Ok(false);
    }
    if db.has(
        "SELECT 1 FROM approvals WHERE chat=? AND state='open'",
        [c.s("id")],
    )? {
        return Ok(true);
    }
    if matches!(m.s("role"),"peer"|"notice"|"answer"|"failure") && limit_held(c) {
        return Ok(true);
    }
    if !ordinary(m) && m["role"] != "automation" {
        return Ok(false);
    }
    let mid = m.n("id");
    // Tidying and looking around use a session of their own. The limit of this
    // conversation does not hold them.
    if limit_held(c)
        && !provider::background(m)
        && !db.has(
            "SELECT 1 FROM queue_cards WHERE message=? AND explicit=1 AND agent<>?",
            params![mid, c["agent"]],
        )?
        || db.has(
            "SELECT 1 FROM queue_edits WHERE message=? AND expires>?",
            params![mid, now()],
        )?
    {
        return Ok(true);
    }
    if let Some(card) = db
        .rows("SELECT * FROM queue_cards WHERE message=?", [mid])?
        .pop()
    {
        if card.yes("held") || card["paused"].is_string() {
            return Ok(true);
        }
        if card.yes("explicit")
            && turn.is_none()
            && let Err(error) = agent::available(db, c, b, card.s("agent"), command(m))
        {
            db.exec(
                "UPDATE messages SET error=? WHERE id=?",
                params![error.to_string(), mid],
            )?;
            db.exec(
                "UPDATE queue_cards SET paused='agent',revision=revision+1 WHERE message=?",
                [mid],
            )?;
            return Ok(true);
        }
        if let Some(running) = turn {
            if !m["interaction_mode"].is_null() || m["home_target"].is_string()
                || card.yes("explicit") && card["agent"]!=c["agent"] || db.has("SELECT 1 FROM queue_live_turns WHERE message=? AND state IN ('pending','confirmed')",[running])?
                || card["target"].is_i64() && card.n("target") != running
                || command(m)
                || c["switch_permission"].is_string()
                || card["settings_hash"].is_string() && card["settings_hash"] != settings(c, b).0
            {
                return Ok(true);
            }
        }
        if card["permission"].is_string()
            && provider::permission_rank(&settings(c, b).1)
                > provider::permission_rank(card.s("permission"))
        {
            if turn.is_none() {
                db.exec("UPDATE queue_cards SET paused='permission',revision=revision+1 WHERE message=?",[mid])?;
            }
            return Ok(true);
        }
    }
    Ok(false)
}

fn running(db: &Store, c: &V) -> Result<V> {
    Ok(db.rows("SELECT id,role,body,attachments,purpose,nonce,item,source,card,interaction_mode FROM messages WHERE chat=? AND delivery='running' ORDER BY id LIMIT 1",[c.s("id")])?.pop().unwrap_or_default())
}
fn stop_key(c: &V, active: &V, last: &V) -> String {
    hash(
        &json!([
            c["id"],
            c["token"],
            c["stopped"],
            c["launch"],
            active["id"],
            last,
            c["retry_message"]
        ])
        .to_string(),
    )
}
pub(super) fn stop_fence(db: &Store, c: &V) -> Result<String> {
    let last = db.one(
        "SELECT max(m.id) AS id,count(*) AS count,sum(q.revision) AS changes
        FROM messages m LEFT JOIN queue_cards q ON q.message=m.id
        WHERE m.chat=? AND m.delivery IN ('queued','held','running')",
        [c.s("id")],
    )?;
    Ok(stop_key(c, &running(db, c)?, &last))
}
pub(super) fn snapshot(db: &Store, c: &V) -> Result<V> {
    let chat = c.s("id");
    let mut rows=db.rows("SELECT m.id,m.chat,m.role,m.body,m.attachments,m.nonce,m.delivery,m.purpose,m.steer,m.item,m.source,m.card,m.interaction_mode,m.home_target,
        coalesce(m.queue_pos,m.id) AS position,q.revision,q.held,q.paused,q.agent,q.explicit,q.settings_hash,q.permission,q.target,
        EXISTS(SELECT 1 FROM queue_edits e WHERE e.message=m.id AND e.expires>?2) AS editing
        FROM messages m LEFT JOIN queue_cards q ON q.message=m.id WHERE m.chat=?1
        AND (m.delivery='queued' OR (m.delivery='failed' AND q.paused='stopped' AND m.manual_stop=1))
        ORDER BY m.steer=2 DESC,position,m.id",params![chat,now()])?;
    let active = running(db, c)?;
    let asks = db.has(
        "SELECT 1 FROM approvals WHERE chat=? AND state='open'",
        [chat],
    )?;
    let scheduled = db.has("SELECT 1 FROM continuations WHERE chat=?", [chat])?;
    let bot=db.one("SELECT *, (SELECT value FROM settings WHERE name='bot.speed/'||bots.id) AS service_tier FROM bots WHERE id=?",[c.s("bot")])?;
    let (options, permission) = settings(c, &bot);
    let fence = stop_fence(db, c)?;
    let pause = rows
        .iter()
        .find_map(|m| m["paused"].as_str())
        .map(str::to_owned);
    let limit = limit_held(c);
    let live = if matches!(c.s("agent"), "codex" | "claude")
        && (ordinary(&active) || active["role"] == "woken" && personal(c))
        && !command(&active)
        && c["token"].is_string()
    {
        db.rows("SELECT generation,turn,state FROM queue_live_turns WHERE message=? AND pid=? AND thread=?",
                params![active["id"],c["pid"],c["session"]])?.pop().unwrap_or_default()
    } else {
        V::Null
    };
    let refusal = if live["state"] == "rejected" {
        db.rows("SELECT json_extract(result,'$.refusal.detail') AS detail FROM queue_requests
            WHERE chat=? AND json_extract(result,'$.turn')=? AND json_extract(result,'$.turnId')=?
            AND json_extract(result,'$.generation')=? LIMIT 1",
            params![chat,active["id"],live["turn"],live["generation"]])?.pop().unwrap_or_default()
    } else { V::Null };
    let interruptible =
        live["state"] == "ready" && !asks && !rows.iter().any(|row| row["steer"] == 2);
    let stopping = matches!(live.s("state"), "pending" | "confirmed");
    let mut permissions = true;
    let mut batch = rows.len() >= 2
        && (!limit
            || rows
                .first()
                .is_some_and(|m| m.yes("explicit") && m["agent"] != c["agent"]))
        && !asks
        && !scheduled
        && c["switch_permission"].is_null();
    let ready = db.has(
        "SELECT 1 FROM queue_cards WHERE message=?1 AND live_settings=?2
        AND (?3='codex' OR (?3='claude' AND ready_pid=?4))",
        params![active["id"], options, c["agent"], c["pid"]],
    )?;
    let can_steer = !stopping
        && ready
        && ordinary(&active)
        && active["interaction_mode"].is_null()
        && !command(&active)
        && c["pid"].is_number()
        && c["token"].is_string()
        && (c["agent"] == "claude" || c["agent"] == "codex" && live["state"] == "ready");
    let leading = rows.first().map(|m| m.n("id"));
    let mut prior = false;
    let mut cards = vec![];
    let version = hash(
        &json!([
            fence,
            live,
            options,
            rows,
            asks,
            scheduled,
            c["retry_at"],
            c["pid"],
            ready
        ])
        .to_string(),
    );
    let mut group_agent = c.s("agent").to_owned();
    let mut availability = std::collections::HashMap::new();
    for m in &mut rows {
        let own = ordinary(m);
        let automation = m["role"] == "automation";
        let command = command(m);
        let sending = m["steer"] == 2;
        let files: V = serde_json::from_str(m.s("attachments"))?;
        let explicit = m.yes("explicit");
        if explicit {
            group_agent = m.s("agent").to_owned();
        }
        let another = explicit && m["agent"] != c["agent"];
        let recipient = if another {
            agent::candidate(c, &bot, m.s("agent"))
                .ok()
                .map(|next| settings(&next, &bot).0)
        } else {
            Some(options.clone())
        };
        let same = m["settings_hash"].is_null()
            || recipient.is_some_and(|hash| m["settings_hash"] == hash);
        let available = !explicit
            || !command
                && *availability
                    .entry(m.s("agent").to_string())
                    .or_insert_with(|| agent::available(db, c, &bot, m.s("agent"), false).is_ok());
        let split = m["paused"] == "split";
        let interrupt =
            available && another && interruptible && Some(m.n("id")) == leading && !command;
        let allowed = m["permission"].is_null()
            || provider::permission_rank(&permission)
                <= provider::permission_rank(m.s("permission"));
        permissions &= allowed;
        let steer = own
            && m["interaction_mode"].is_null()
            && m["home_target"].is_null()
            && can_steer
            && same_audience(c, &active, m)
            && !another
            && same
            && !command
            && files == json!([])
            && c["switch_permission"].is_null()
            && (m["target"].is_null() || m["target"] == active["id"]);
        let idle_run = automation
            && Some(m.n("id")) == leading
            && active.is_null()
            && !scheduled
            && !command
            && !explicit
            && !m.yes("held")
            && m["paused"].is_null()
            && m.n("id") > c.n("stopped")
            && c["switch_permission"].is_null()
            && m["settings_hash"] == options
            && db.features()?.automations
            && jobs::queued_for_chat(db, c, m.n("id")).unwrap_or(false);
        let send = (own || idle_run)
            && available
            && !split
            && !sending
            && !asks
            && allowed
            && (!limit || another)
            && (!another || same)
            && !store::chat_goal::guarded(m)
            && (active.is_null() || interrupt || (steer && m["paused"] != "stopped"))
            && !prior;
        let movable = own && !split && !sending && !store::chat_goal::guarded(m);
        batch &= movable
            && !mentions::routes::scoped(m)
            && m["interaction_mode"].is_null()
            && m["home_target"].is_null()
            && (Some(m.n("id")) != leading || available)
            && allowed
            && !command
            && m["purpose"] == ""
            && (same || !explicit && group_agent != c.s("agent"))
            && !m.yes("held")
            && !m.yes("editing")
            && (active.is_null() || steer);
        prior |= sending
            || another
            || !own
            || m.yes("editing")
            || steer && !m.yes("held") && m["paused"].is_null() && matches!(m.n("steer"), 1 | 3);
        if !own && !automation {
            continue;
        }
        let skills=chat_skills::saved(m);
        let fingerprint = fingerprint_with_skills(chat, m.s("body"), &files,&skills);
        cards.push(json!({"chat":chat,"id":m["id"],"role":m["role"],"body":if automation {V::Null}else{m["body"].clone()},
            "attachments":if automation{json!([])}else{files},"skills":skills,"interactionMode":m["interaction_mode"],"homeTarget":m["home_target"],
            "position":m["position"],"fingerprint":fingerprint,"nonce":if automation {V::Null}else{m["nonce"].clone()},
            "agent":if explicit {m["agent"].clone()} else {V::Null},"groupAgent":group_agent,"another":another,"interrupt":interrupt,"steer":m["steer"],"delivery":m["delivery"],
            "held":m.yes("held"),"editing":m.yes("editing"),"returned":m["paused"]=="stopped",
            "paused":m["paused"],"command":command,"movable":movable,"editable":movable && !command,
            "clearable":!sending,"sendable":send && !m.yes("editing"),"steerable":steer,
            "retry":m["paused"]=="failed","goal":store::chat_goal::guarded(m)}));
    }
    Ok(
        json!({"chat":chat,"version":version,"cards":cards,"leading":leading,"batch":batch,"pause":pause,
        "limit":limit,"permissions":permissions,"scheduled":scheduled,"asking":asks,
        "interruptible":interruptible,"interruptState":live["state"],"interruptRefusal":refusal,"liveTurnId":live["turn"],"generation":live["generation"],"stopping":stopping,
        "turn":active["id"],"turnInteractionMode":active["interaction_mode"],"setup":active["role"]=="setup","stopFence":fence}),
    )
}

// Validate only unsettled rows. A malformed journal is never fixed by
// replaying the prompt, so decoding failures leave the conversation alone.
pub(super) fn verify_recovery(db: &Store, chat: &str) -> Result<()> {
    for m in db.rows(
        "SELECT m.attachments,q.explicit,q.agent FROM messages m
        JOIN queue_cards q ON q.message=m.id WHERE m.chat=? AND m.delivery='queued'",
        [chat],
    )? {
        let _: Vec<String> =
            serde_json::from_str(m.s("attachments")).context("添付の記録を復元できません")?;
        if m.yes("explicit") {
            provider::validate(m.s("agent"))?;
        }
    }
    Ok(())
}
pub(super) fn restart(db: &Store, c: &V, through: i64) -> Result<()> {
    if !personal(c) || through <= 0 {
        return Ok(());
    }
    db.exec(
        "UPDATE queue_cards SET paused='restart',revision=revision+1
        WHERE admission='queued' AND paused IS NULL AND held=0 AND message IN
        (SELECT id FROM messages WHERE chat=? AND id<=? AND delivery='queued'
        AND role='owner' AND item IS NULL AND source IS NULL AND purpose IN ('','retry') AND steer<>2
        AND json_extract(card,'$.hostInput.origin') IS NULL AND coalesce(json_extract(card,'$.hostInput.memorySource'),'')=''
        AND coalesce(nonce,'') NOT LIKE 'goal/%')",
        params![c["id"], through],
    )?;
    Ok(())
}
