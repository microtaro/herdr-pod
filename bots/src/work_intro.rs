//! One introduction per host, following Orca 1.4.329 work-intro.ts.
//! An absent setting is undecided. "card" holds both tips until the owner acts.
use super::*;

const TOPICS: [&str; 2] = ["codeWork", "questions"];

fn valid(value: &V) -> bool {
    value == "card"
        || value.as_array().is_some_and(|a| {
            a.iter()
                .all(|v| v.as_str().is_some_and(|s| TOPICS.contains(&s)))
        })
}

// Compute from explicit choices only. A LAN contact's shared bot does not
// stand for this owner's choice. A stale card can never erase a known topic.
fn decision(db: &Store, incoming: &V) -> Result<(V, bool)> {
    ensure!(db.features()?.bots, "この実行先の Bots はオフです");
    let saved = db
        .rows("SELECT value FROM settings WHERE name='botWorkIntro'", [])?
        .pop()
        .map(|r| serde_json::from_str::<V>(r.s("value")))
        .transpose()?;
    ensure!(
        saved.as_ref().is_none_or(valid),
        "仕事の案内記録を確認してください"
    );
    let mut told: Vec<V> = Vec::new();
    for source in [saved.as_ref(), Some(incoming)].into_iter().flatten() {
        for topic in source.as_array().into_iter().flatten() {
            if !told.contains(topic) {
                told.push(topic.clone());
            }
        }
    }
    for (topic, key) in TOPICS.into_iter().zip(["botCodeWork", "botQuestions"]) {
        if !told.iter().any(|v| v == topic) && db.has(
            "SELECT 1 FROM settings WHERE name=?1
             UNION ALL SELECT 1 FROM bots b WHERE archived=0 AND id NOT LIKE 'project:%'
             AND json_extract(CASE WHEN json_valid(b.preferences) THEN b.preferences END,?2) IS NOT NULL
             AND NOT EXISTS(SELECT 1 FROM lan_shares s WHERE s.bot=b.id) LIMIT 1",
            params![key,format!("$.{topic}")],
        )? {
            told.push(json!(topic));
        }
    }
    let card = told.is_empty()
        && (incoming == "card"
            || saved.as_ref().is_some_and(|v| v == "card")
            || saved.is_none()
                && db.has(
                    "SELECT 1 FROM bots WHERE archived=0 AND id NOT LIKE 'project:%'
             AND (EXISTS(SELECT 1 FROM items) OR EXISTS(SELECT 1 FROM dispatches WHERE parent IN
                (SELECT id FROM chats WHERE bot=bots.id))) LIMIT 1",
                    [],
                )?);
    let state = if card { json!("card") } else { V::Array(told) };
    let changed = saved.as_ref() != Some(&state);
    Ok((state, changed))
}

// Call with the SQLite writer lock. Never carry a read snapshot across a write.
fn merge(db: &Store, incoming: &V) -> Result<V> {
    let (state, changed) = decision(db, incoming)?;
    if changed {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('botWorkIntro',?)",
            [state.to_string()],
        )?;
    }
    Ok(state)
}

pub(super) fn update(db: &Store, p: &V) -> Result<V> {
    offers::owner(p)?;
    connectors::check_caller(p)?;
    ensure!(valid(&p["workIntro"]), "仕事の案内項目を確認してください");
    Ok(json!({"workIntro":merge(db,&p["workIntro"])?}))
}

pub(super) fn list(db: &Store, p: &V, out: &mut V) {
    if offers::owner(p).is_err() || connectors::owner(db, p).is_err() {
        return;
    }
    // No write lock on routine refresh. A failed decision is retried later.
    if let Ok((state, changed)) = db.tx(false, || decision(db, &V::Null)) {
        if !changed {
            out["workIntro"] = state;
        } else if let Ok(current) = db.tx(true, || merge(db, &V::Null)) {
            out["workIntro"] = current;
        }
    }
}

pub(super) fn before_item(db: &Store) {
    // The first item must not count as use predating this version.
    let _ = merge(db, &V::Null);
}

use crate::items::advice::question;

fn asked(op: &str, p: &V, out: &V) -> bool {
    let questions = if op == "item.ask" {
        &p["questions"]
    } else if (p["state"] == "needs_you" || p["status"] == "needs_you")
        && !out["eventId"].is_null()
        && !out.yes("unchanged")
        && !out["advice"]["codes"].as_array().is_some_and(|codes| {
            codes.is_empty() || codes.iter().any(|c| c == "no_question" || c == "no_ask")
        })
    {
        if p["ask"].is_null() {
            return question(p.s("comment"));
        }
        &p["ask"]["questions"]
    } else {
        return false;
    };
    questions
        .as_array()
        .is_some_and(|qs| !qs.is_empty() && qs.iter().all(|q| question(q.s("prompt"))))
}

fn take(db: &Store, chat: &str, opener: i64, topic: &str) -> Result<bool> {
    let state = merge(db, &V::Null)?;
    let Some(mut topics) = state.as_array().cloned() else {
        return Ok(false);
    };
    if topics.iter().any(|v| v == topic)
        || db.has(
            "SELECT 1 FROM settings WHERE name='botWorkIntroTurn' AND value=?1
         UNION ALL SELECT 1 FROM lan_mail WHERE chat=?2
         UNION ALL SELECT 1 FROM messages WHERE chat=?2 AND delivery='running' AND id<>?3
         UNION ALL SELECT 1 FROM executions WHERE message=?3 LIMIT 1",
            params![opener.to_string(), chat, opener],
        )?
    {
        return Ok(false);
    }
    let c = db.chat(chat)?;
    let m = db.one(
        "SELECT * FROM messages WHERE chat=? AND id=? AND delivery='running'",
        params![chat, opener],
    )?;
    if c.yes("closed")
        || c.s("bot").starts_with("project:")
        || m["root"] != m["id"]
        || !context::owner(&c, &m)
        || !context::only_owner(db, opener)?
        || context::github_chat(db, chat)?
    {
        return Ok(false);
    }
    let choices = catalog::work_choices(db, &db.bot(c.s("bot"))?)?;
    if choices[topic]
        != if topic == "codeWork" {
            "workers"
        } else {
            "needs-you"
        }
    {
        return Ok(false);
    }
    topics.push(json!(topic));
    db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES('botWorkIntro',?),('botWorkIntroTurn',?)",
        params![topics,opener.to_string()])?;
    Ok(true)
}

// Called only for authenticated bot actions, after delivery. Keep the hint
// out of saved receipts so a replay cannot repeat it or expose it elsewhere.
pub(super) fn tip(db: &Store, chat: &str, opener: i64, op: &str, p: &V, out: &mut V) {
    if !out.is_object() || !out["errors"].is_null() || out["mutation"].yes("replayed") {
        return;
    }
    let (topic, words) = match op {
        "orchestration.workerStart" | "worker.start" if out["state"] == "ready" => (
            "codeWork",
            "会話を続けられるように Worker を起動しました。私自身に作業を任せる場合は [ボット設定](bot-settings:code-work) で変更できます。",
        ),
        "bots.items.set" | "item.set" | "item.ask" if asked(op, p, out) => (
            "questions",
            "この質問は見落とさないように回答待ちにも追加しました。質問の追跡は [ボット設定](bot-settings:questions) でオフにできます。",
        ),
        _ => return,
    };
    if db
        .tx(true, || take(db, chat, opener, topic))
        .unwrap_or(false)
    {
        let tip = format!(
            "今回の回答に一度だけ、リンク先はそのまま、リンク名も含め本人の言語で伝えてください。「{words}」"
        );
        if topic == "codeWork" {
            out["next"] = json!(format!("{} {tip}", out.s("next")).trim());
        } else {
            out["intro"] = json!(tip);
        }
        let _ = db.signal();
    }
}
