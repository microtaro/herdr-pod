//! Owner chat actions, local session addressing and grouped search.
use super::*;

/// Change the next turn in an owner's composer, without sending a prompt.
/// Selecting a model in Home also changes the bot's default launch choice.
/// A permission picked here belongs to that chat or that group seat alone.
pub fn configure(db: &Store, p: &V) -> Result<V> {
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
    ensure!(
        !db.has(
            "SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued')",
            [id]
        )?,
        "会話の処理が終わってから変更してください"
    );
    if group {
        follow_group_member(db, &mut c, &b)?;
    }
    if let Some(value) = p.get("permission") {
        let choice = value.as_str().context("権限を選び直してください")?;
        ensure!(
            choice == b.s("permission")
                || (b["permission"] == "full-access" && provider::permits(c.s("agent"), choice))
                || (choice == "read" && agents::readable(c.s("agent")))
                || (choice == "ask"
                    && b.s("permission") != "read"
                    && matches!(c.s("agent"), "codex" | "claude")),
            "ボットの権限の範囲内で選んでください"
        );
        let key = format!("chat.permission/{id}");
        if choice == b.s("permission") {
            db.exec("DELETE FROM settings WHERE name=?", [key])?;
        } else {
            db.exec(
                "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
                params![key, choice],
            )?;
        }
    } else {
        let agent = p.field("agent", 64)?;
        ensure!(
            !group || c["agent"] == agent,
            "グループの Agent はボット設定で変更してください"
        );
        provider::validate(agent)?;
        let model = p["model"].as_str().context("モデルを指定してください")?;
        let effort = p["effort"]
            .as_str()
            .context("推論レベルを選び直してください")?;
        ensure!(
            model.len() <= 160 && !model.starts_with('-') && !model.chars().any(char::is_control),
            "モデル名を確認してください"
        );
        ensure!(
            models::valid_effort(agent, effort),
            "推論量を確認してください"
        );
        let setting = provider::settings(&c, &b, &V::Null);
        ensure!(
            provider::permits(agent, setting.s("permission")),
            "指定の権限を引き継げません"
        );
        ensure!(
            setting["permission"] != "read" || agents::readable(agent),
            "この Agent は読み取り専用で起動できません"
        );
        ensure!(
            setting["permission"] != "ask"
                || matches!(agent, "codex" | "claude")
                || agent == c.s("agent"),
            "この Agent では承認を求める設定を引き継げません"
        );
        let home = c["kind"] == "home";
        let previous = if home { &b } else { &c };
        let changed = previous.s("agent") != agent || previous.s("model") != model;
        let tier = p.get("serviceTier").cloned().unwrap_or_else(|| {
            if changed {
                V::Null
            } else {
                previous["service_tier"].clone()
            }
        });
        let key = if home {
            format!("bot.speed/{}", b.s("id"))
        } else {
            format!("chat.speed/{id}")
        };
        set_tier(db, &key, agent, model, &tier)?;
        if home {
            if b.s("agent") != agent {
                reset_group_choices(db, b.s("id"))?;
            } else if changed || b.s("effort") != effort || b["service_tier"] != tier {
                keep_existing_picks(db, &b)?;
            }
            let mut pref: V = serde_json::from_str(b.s("preferences"))?;
            pref["launch"] = json!({"model":model,"options":{"effort":effort}});
            if !tier.is_null() {
                pref["launch"]["options"]["serviceTier"] = tier;
            }
            db.exec(
                "UPDATE bots SET agent=?, model=?, effort=?, preferences=?, revision=revision+1 WHERE id=?",
                params![agent, model, effort, pref, b["id"]],
            )?;
        }
        // An existing CLI session is only meaningful to the same provider.
        db.exec("UPDATE chats SET session=CASE WHEN agent=?1 THEN session END,agent=?1,model=?2,agent_effort=?3,
            retry_at=NULL,retry_message=NULL WHERE id=?4",
            params![agent,model,(!home).then_some(effort),id])?;
    }
    let next = db.chat(id)?;
    let bot = db.bot(c.s("bot"))?;
    let mut reply = json!({"chat":id,"bot":bot["id"],"revision":bot["revision"],"agent":next["agent"],
        "model":next["model"],"effort":next["agent_effort"],"permission":next["permission_choice"]});
    if !next["service_tier"].is_null() {
        reply["serviceTier"] = next["service_tier"].clone();
    }
    Ok(reply)
}

pub fn set_tier(db: &Store, key: &str, agent: &str, model: &str, tier: &V) -> Result<()> {
    if tier.is_null() {
        db.exec("DELETE FROM settings WHERE name=?", [key])?;
    } else {
        ensure!(
            agent == "codex"
                && !model.is_empty()
                && matches!(tier.as_str(), Some("priority" | "fast" | "default")),
            "Codex の速度設定を確認してください"
        );
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
            params![key, tier],
        )?;
    }
    Ok(())
}

// A home composer pick seeds future conversations. Materialize the previous
// inherited settings before changing the seed. A profile edit is different.
fn keep_existing_picks(db: &Store, b: &V) -> Result<()> {
    if let Some(tier) = b["service_tier"].as_str() {
        db.exec("INSERT OR REPLACE INTO settings(name,value)
            SELECT 'chat.speed/'||id,? FROM chats WHERE bot=? AND kind='group' AND agent_effort IS NULL",
            params![tier,b["id"]])?;
    }
    db.exec("UPDATE chats SET agent=?1,model=?2,agent_effort=?3
        WHERE bot=?4 AND agent_effort IS NULL AND (kind='group' OR (kind='chat' AND agent=?1 AND model=?2))",
        params![b["agent"],b["model"],b.s("effort"),b["id"]])?;
    Ok(())
}

// Only the owner's explicit bot settings page fans out launch changes.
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
    // Side chats on the same provider receive the saved launch, including a
    // model selected after the chat opened. Other providers keep their picks.
    db.exec(
        "UPDATE chats SET model=?1,agent_effort=?2,retry_at=NULL,retry_message=NULL
        WHERE bot=?3 AND kind='chat' AND agent=?4 AND closed=0 AND parent IS NULL
        AND id NOT IN (SELECT worker FROM dispatches WHERE worker IS NOT NULL)",
        params![model, effort, id, agent],
    )?;
    db.exec(
        "DELETE FROM settings WHERE name IN (SELECT 'chat.speed/'||id FROM chats
        WHERE bot=? AND kind='chat' AND agent=? AND closed=0 AND parent IS NULL
        AND id NOT IN (SELECT worker FROM dispatches WHERE worker IS NOT NULL))",
        params![id, agent],
    )?;
    if let Some(speed) = next_tier.as_str() {
        db.exec(
            "INSERT INTO settings(name,value) SELECT 'chat.speed/'||id,? FROM chats
            WHERE bot=? AND kind='chat' AND agent=? AND closed=0 AND parent IS NULL
            AND id NOT IN (SELECT worker FROM dispatches WHERE worker IS NOT NULL)",
            params![speed, id, agent],
        )?;
    }
    if model_changed {
        reset_group_choices(db, id)?;
    } else {
        // A single option change must not discard an unrelated room model.
        if old.s("effort") != effort {
            db.exec("UPDATE chats SET agent_effort=? WHERE bot=? AND kind='group' AND agent=? AND agent_effort IS NOT NULL",
                params![effort,id,agent])?;
        }
        if next_tier != &old["service_tier"] {
            db.exec("DELETE FROM settings WHERE name IN (SELECT 'chat.speed/'||id FROM chats WHERE bot=? AND kind='group' AND agent=? AND model=?)",
                params![id,agent,model])?;
            if let Some(speed) = next_tier.as_str() {
                db.exec("INSERT INTO settings(name,value) SELECT 'chat.speed/'||id,? FROM chats WHERE bot=? AND kind='group' AND agent=? AND model=? AND agent_effort IS NOT NULL",
                    params![speed,id,agent,model])?;
            }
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
        c["session"] = V::Null;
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
    if let Some(key) = p["bot"].as_str().filter(|_| op.starts_with("bots.chats.")) {
        let rows = db.rows(
            "SELECT id FROM bots WHERE id=?1 OR name=?1 COLLATE NOCASE",
            [key],
        )?;
        ensure!(rows.len() == 1, "対象の Bot を選んでください");
        p["bot"] = rows[0]["id"].clone();
    }
    if let Some(id) = p["chatId"].as_str() {
        p["chat"] = arguments::chat(db, id.trim().trim_start_matches("chat:"))?;
    }
    if let Some(key) = p["callerSessionId"].as_str() {
        let cid = arguments::chat(db, key)?;
        let c = db.chat(cid.as_str().unwrap())?;
        if matches!(
            op,
            "bots.chats"
                | "bots.chat.reset"
                | "bots.memory.forget"
                | "bots.work.list"
                | "bots.chats.open"
                | "bots.chats.close"
        ) {
            if !matches!(op, "bots.chats.open" | "bots.chats.close") {
                ensure!(
                    p["bot"].is_null() || c["bot"] == p["bot"],
                    "呼び出した Bot が違います"
                );
            }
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
pub fn replaceable(db: &Store, id: &str) -> Result<()> {
    ensure!(
        !db.has(
            &format!("SELECT 1 FROM messages m WHERE m.chat=?1 AND (
        delivery='running' OR (delivery IN ('queued','held') AND NOT (
          ({CARRY}) OR
          (delivery='queued' AND role='peer' AND source IS NOT NULL AND purpose IN ('question','handoff') AND outcome='')
          OR (role IN ('answer','failure','notice') AND consumed=0 AND EXISTS (
              SELECT 1 FROM request_children l JOIN messages q ON q.id=l.parent
              WHERE l.child=m.reply_to AND q.chat=?1 AND q.outcome='' AND q.source IS NOT NULL))
          OR (delivery='queued' AND role IN ('report','failure') AND consumed=0 AND mail_type IS NULL
              AND EXISTS (SELECT 1 FROM runs r WHERE r.chat=?1 AND r.id=coalesce(m.mail_run,(SELECT run FROM items WHERE id=m.item))))
        )))"),
            [id]
        )?,
        "作業中のホームは切り替えられません"
    );
    Ok(())
}

pub fn hand_over(db: &Store, old: &str, next: &str, fx: &mut Effects) -> Result<()> {
    // All three changes belong to the same write transaction as the Home swap.
    // Move direct requests before the Run mailboxes so reads retain their owner.
    let requests = db.rows(
        "SELECT id,consumed,delivery,purpose,mail_subject,
           (SELECT b.name FROM chats c JOIN bots b ON b.id=c.bot WHERE c.id=m.source) AS sender FROM messages m
        WHERE chat=? AND role='peer' AND purpose IN ('question','handoff') AND outcome=''
        AND source IS NOT NULL AND delivery IN ('sent','saved','queued') ORDER BY id",
        [old],
    )?;
    let mut read = Vec::new();
    let mut wake = false;
    let pending=db.rows(&format!("SELECT m.id,m.delivery FROM messages m WHERE m.chat=? AND ({CARRY}) ORDER BY coalesce(m.queue_pos,m.id),m.id"),[old])?;
    for entry in pending {
        let id = entry.n("id");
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
            delivery=CASE WHEN ?2 AND delivery='queued' THEN 'saved' ELSE delivery END WHERE id=?4",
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
    db.exec(
        "UPDATE schedules SET chat=? WHERE chat=? AND kind IN ('look','tidy')",
        params![next, old],
    )?;
    Ok(())
}

pub fn reset(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let old = db.chat(p.s("chat"))?;
    ensure!(
        old["kind"] == "home" && p["bot"] == old["bot"],
        "ホームを確認してください"
    );
    replaceable(db, old.s("id"))?;
    ensure!(
        !db.has(
            "SELECT 1 FROM questions WHERE origin=? AND answer IS NULL AND canceled=0",
            [old.s("id")]
        )?,
        "未回答の質問があります"
    );
    db.exec(
        "UPDATE chats SET kind='chat',title='以前のホーム' WHERE id=?",
        [old.s("id")],
    )?;
    let b = db.bot(old.s("bot"))?;
    let cid = db.new_chat(&b, "ホームチャット", "home", &V::Null)?;
    hand_over(db, old.s("id"), &cid, fx)?;
    rooms::stop(db, &old, fx)?;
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
    let Some(mid)=db.rows("SELECT id FROM messages WHERE chat=?1 AND role='setup'
         AND EXISTS(SELECT 1 FROM chats c JOIN bots b ON b.id=c.bot WHERE c.id=?1 AND c.kind='home' AND b.first_run=1)
         AND (purpose='greeting' OR (?2 AND purpose='greeting-retry')) AND delivery IN ('failed','sent')
         AND NOT EXISTS(SELECT 1 FROM messages q LEFT JOIN timings t ON t.message=q.id
             WHERE q.chat=?1 AND (q.role='agent' OR q.delivery IN ('running','held','queued')
               OR (q.role='owner' AND NOT (?2 AND q.delivery='failed' AND coalesce(t.dispatch_failure,'') IN ('refused','transport')))
               OR (NOT ?2 AND q.purpose='greeting-retry')))
         ORDER BY id DESC LIMIT 1",params![cid,asked])?.pop() else{return Ok(false)};
    let c = db.chat(cid)?;
    db.ready(&c)?;
    let changed=db.exec("UPDATE messages SET purpose='greeting-retry',delivery='queued',finished=NULL,error='',manual_stop=0
           WHERE id=? AND delivery IN ('failed','sent')",[mid.n("id")])?==1;
    if changed {
        fx.wake.push(cid.to_owned());
    }
    Ok(changed)
}
pub fn home(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let mut c = db.one(
        "SELECT id AS chat,bot,title,kind FROM chats WHERE bot=? AND kind='home'",
        [p.s("bot")],
    )?;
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
pub fn search(db: &Store, p: &V, bot: &V, legacy: &mut V) -> Result<()> {
    let q = p.s("query").trim().to_lowercase();
    ensure!(q.chars().count() <= 200, "検索語は200文字までです");
    let cap = p["limit"].as_i64().unwrap_or(30).clamp(1, 100) as usize;
    let mut rows=db.rows("SELECT c.id,c.title,c.kind,c.parent,c.agent,c.bot,c.closed,c.room,b.name,(SELECT max(id) FROM messages WHERE chat=c.id) latest,EXISTS(SELECT 1 FROM messages WHERE chat=c.id AND role NOT IN ('copy','tool') AND instr(lower(body),?1)>0) content FROM chats c JOIN bots b ON b.id=c.bot WHERE b.archived=0 AND (?2 IS NULL OR b.id=?2) ORDER BY latest DESC,c.created DESC",params![q,bot])?;
    let matched = |r: &V| {
        !q.is_empty()
            && (r.yes("content")
                || r.s("title").to_lowercase().contains(&q)
                || r.s("kind").contains(&q)
                || r.s("name").to_lowercase().contains(&q))
    };
    let mut workers = std::collections::HashMap::<String, Vec<V>>::new();
    for c in &rows {
        if c["kind"] == "worker" && matched(c) {
            let list = workers.entry(c.s("parent").to_owned()).or_default();
            if list.len() < 8 {
                list.push(c.clone());
            }
        }
    }
    let mut matches = vec![];
    let mut chats = vec![];
    let mut more = 0;
    for c in &mut rows {
        if c["kind"] == "worker"
            || p["person"].is_string() && !matches!(p.s("person"), "owner" | "me")
        {
            continue;
        }
        let own = c["kind"] != "group" && matched(c);
        let children = workers.remove(c.s("id")).unwrap_or_default();
        if !own && children.is_empty() {
            continue;
        }
        if matches.len() == cap {
            more += 1;
            continue;
        }
        let keys = (!own).then(|| children.iter().map(|d| d["id"].clone()).collect::<Vec<_>>());
        matches.push(json!({"chatId":c["id"],"workerKeys":keys}));
        c["workers"] = json!(children);
        chats.push(c.clone());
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
        for (c, hit) in chats.iter_mut().zip(matches.iter_mut()) {
            if let Some(mut node) = nodes.remove(c.s("id")) {
                if let Some(keys) = hit["workerKeys"].as_array_mut() {
                    for key in keys {
                        if let Some(d) = node["dispatches"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|d| d["worker"] == *key)
                        {
                            *key = d["key"].clone();
                        }
                    }
                }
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
            SELECT c.id,c.parent FROM chats c WHERE c.bot=?1 AND c.kind='worker'
            UNION SELECT a.child,c.parent FROM ancestry a JOIN chats c ON c.id=a.top WHERE c.kind='worker'
        ) SELECT d.id,d.item,d.label,d.worker,d.state,d.parent,d.created,d.ended,d.summary,d.progress_note,t.title AS originTitle,t.kind AS originKind,c.address AS paneKey,c.title,
          EXISTS(SELECT 1 FROM approvals WHERE chat=d.worker AND state='open') AS permission
          FROM dispatches d JOIN ancestry a ON d.worker=a.child JOIN chats t ON t.id=a.top AND t.kind!='worker' JOIN chats c ON c.id=d.worker
          ORDER BY d.id DESC LIMIT 100",[bot])?;
    let runs=db.rows("SELECT e.id,e.job,e.chat,e.created,m.delivery,m.error,e.status,coalesce(m.finished,e.created) AS at,s.title AS automationName
        FROM executions e JOIN chats c ON c.id=e.chat JOIN messages m ON m.id=e.message JOIN schedules s ON s.id=e.job
        WHERE c.bot=? AND s.kind='normal' ORDER BY e.id DESC LIMIT 100",[bot])?;
    let mut up = json!({"suggestions":db.rows("SELECT id,title,body AS ask,why,link,created AS createdAt FROM visible_suggestions WHERE bot=? AND kind='look' ORDER BY id DESC",[bot])?});
    let policy = db
        .rows("SELECT policy,seen_at FROM look_policy WHERE bot=?", [bot])?
        .pop()
        .unwrap_or_default();
    up["seenAt"] = policy["seen_at"].clone();
    up["settings"] = serde_json::from_str(policy.s("policy")).unwrap_or_default();
    if let Some(m)=db.rows("SELECT m.* FROM messages m JOIN chats c ON c.id=m.chat WHERE c.bot=? AND m.purpose='look' ORDER BY m.id DESC LIMIT 1",[bot])?.pop(){
        up["running"]=json!(matches!(m.s("delivery"),"queued"|"running"));up["lastLookedAt"]=m["finished"].clone();up["error"]=m["error"].clone();
    }
    up["state"] = json!({"running":up.yes("running"),"seenAt":up.n("seenAt"),"lastLookedAt":up["lastLookedAt"],"error":up["error"]});
    up["items"] = up["suggestions"].clone();
    for row in up["items"].as_array_mut().unwrap() {
        row["id"] = json!(row.n("id").to_string());
        for k in ["title", "why", "ask"] {
            if row[k].is_null() {
                row[k] = json!("");
            }
        }
    }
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
            "queued" | "held" => "pending",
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
            .or_insert_with(|| json!({"at":r["at"],"status":status}));
        if ongoing {
            active.push(row)
        } else {
            completed.push(row)
        }
    }
    let mut automations = vec![];
    let mut waits = vec![];
    for s in db.rows("SELECT s.* FROM schedules s JOIN chats c ON c.id=s.chat WHERE c.bot=? AND s.kind='normal' ORDER BY s.id DESC",[bot])?{
        let auto=jobs::client(db,&s)?;
        let last=latest.get(&s.n("id"));
        let mut row=json!({"key":format!("automation:{}",s.n("id")),"automation":auto,"failing":last.is_some_and(|r|r["status"]=="dispatch_failed")});
        if let Some(last)=last{row["lastRun"]=last.clone();}
        if s["deadline"].is_i64(){waits.push(row);}else{automations.push(row);}
    }
    completed.sort_by_key(|r| std::cmp::Reverse(r.n("at")));
    completed.truncate(100);
    Ok(
        json!({"readAt":now(),"sessions":sessions,"workers":live,"runs":runs,"upNext":up,"bot":b["name"],"approvals":approvals,"waits":waits,"inProgress":active,"completed":completed,"automations":automations}),
    )
}

// One local request for the host window. A hidden view cannot acknowledge
// a stale request, and rapid selections leave only the latest target.
pub fn offer_open(db: &Store, chat: &str) -> Result<V> {
    let request = json!({"chat":chat,"key":uid(),"expires":now()+20_000});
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
pub fn work(db: &Store, bot: &str) -> Result<V> {
    let mut workspaces=db.rows("SELECT w.*,c.title,c.closed,c.agent,coalesce(w.space,w.chat) AS id,c.title AS name FROM workspaces w JOIN chats c ON c.id=w.chat WHERE c.bot=? ORDER BY w.created DESC",[bot])?;
    workspaces.retain(|w| !workers::gone(db, w.s("folder")));
    let mut items=db.rows("WITH RECURSIVE origins(worker,source) AS (
   SELECT id,parent FROM chats WHERE bot=?1 AND kind='worker'
   UNION SELECT a.worker,c.parent FROM origins a JOIN chats c ON c.id=a.source WHERE c.kind='worker'
 ) SELECT CAST(d.id AS TEXT) AS id,CAST(d.id AS TEXT) AS dispatchId,c.title,c.agent,c.cwd AS workspace,d.repository,d.parent_workspace AS parentWorkspace,d.pull_request,d.created AS startedAt,d.state,d.progress_note,
   h.title AS origin_title,h.id AS chatId FROM dispatches d
   JOIN chats c ON c.id=d.worker JOIN origins a ON a.worker=d.worker
   JOIN chats h ON h.id=a.source AND h.kind!='worker'
   WHERE h.bot=?1 AND d.created>coalesce((SELECT created FROM messages WHERE id=h.work_since),0)
   ORDER BY d.created DESC,d.id DESC",[bot])?;
    items.retain(|row| !workers::gone(db, row.s("workspace")));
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
    Ok(json!({"botName":db.bot(bot)?["name"],"workspaces":workspaces,"items":items}))
}
