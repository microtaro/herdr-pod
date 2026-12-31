use super::*;

// One persisted lower bound for both the scheduler and the actual reader.
// An initial empty check, failed provider, or truncated answer must not
// silently advance it on the following night.
fn stamp(db: &Store, bot: &str, key: &str, fallback: i64) -> Result<i64> {
    Ok(db.one(
        "SELECT coalesce((SELECT CAST(value AS INTEGER) FROM settings WHERE name=?),?) AS stamp",
        params![format!("tidy.{key}/{bot}"),fallback])?.n("stamp"))
}
fn set(db: &Store, bot: &str, key: &str, at: i64) -> Result<()> {
    db.exec("INSERT INTO settings(name,value) VALUES(?,?) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![format!("tidy.{key}/{bot}"),at])?;
    Ok(())
}
fn through(db: &Store, bot: &str) -> Result<i64> {
    let value = stamp(db, bot, "through", -1)?;
    if value >= 0 {
        return Ok(value);
    }
    // Upgrade old histories without treating an open proposal, or a
    // migration-only result, as having processed all the owner's turns.
    Ok(db
        .one(
            "SELECT coalesce(max(t.created),0) AS at FROM messages t JOIN chats c ON c.id=t.chat
      WHERE c.bot=?1 AND t.purpose='tidy' AND t.delivery='sent' AND NOT EXISTS(
        SELECT 1 FROM suggestions s WHERE s.source=t.id AND
            (s.state='open' OR (json_valid(s.plan) AND json_extract(s.plan,'$.moreToAdd')=1)))",
            [bot],
        )?
        .n("at"))
}
pub(super) fn since(db: &Store, bot: &str, at: i64) -> Result<i64> {
    let through = through(db, bot)?;
    if through > 0 {
        return Ok(through);
    }
    let start = stamp(db, bot, "firstFrom", 0)?;
    if start > 0 {
        return Ok(start);
    }
    set(db, bot, "firstFrom", at - DAY)?;
    set(db, bot, "through", 0)?;
    Ok(at - DAY)
}
pub(super) fn finish(db: &Store, bot: &str, read_at: i64, remaining: bool) -> Result<()> {
    if read_at > 0 && !remaining {
        set(db, bot, "through", read_at)?;
    }
    Ok(())
}
fn taken(history: &[V], start: i64, at: i64) -> bool {
    let mut recent = history.iter().filter(|run| run.n("began") >= start);
    let Some(last) = recent.next() else {
        return false;
    };
    last["background_pause"].is_null()
        || at - last.n("ended") < 15 * 60_000
        || recent.any(|run| run["background_pause"].is_null())
}

pub(super) fn tick(db: &Store, ms: i64, fx: &mut Effects) -> Result<()> {
    let candidates=db.rows("SELECT b.id,c.id AS chat,c.agent,b.tidy_job,b.tidy_since,b.created,b.tidy_checked,s.enabled,s.at,s.days,b.preferences
        FROM bots b JOIN chats c ON b.id=c.bot AND c.kind='home' LEFT JOIN schedules s ON s.id=b.tidy_job
        WHERE b.archived=0 AND b.paused=0 AND c.closed=0 AND coalesce(s.enabled,b.auto_tidy)=1",[])?;
    for bot in candidates {
        let id = bot.s("id");
        let prefs: V = serde_json::from_str(bot.s("preferences")).unwrap_or_default();
        let history = db.rows("SELECT m.id,coalesce(t.started,m.created) AS began,
            coalesce(t.finished,m.finished,t.started,m.created) AS ended,t.background_pause,
            m.delivery='sent' AND (m.nonce LIKE 'tidy-%' OR EXISTS(SELECT 1 FROM executions x WHERE x.message=m.id))
                AND t.background_pause IS NULL AS scheduled
            FROM messages m JOIN chats c ON c.id=m.chat LEFT JOIN timings t ON t.message=m.id
            WHERE c.bot=? AND m.purpose='tidy' ORDER BY m.id DESC LIMIT 30",[id])?;
        let mut offered = stamp(db, id, "offeredAt", 0)?;
        if !matches!(bot.s("agent"), "codex" | "claude")
            && prefs["tidyUp"].is_null()
            && bot["tidy_job"].is_null()
            && history.is_empty()
            && offered == 0
        {
            set(db, id, "offeredAt", ms)?;
            offered = ms;
        }
        if !agents::readable(bot.s("agent")) {
            continue;
        }
        let start = slot(bot["at"].as_str().unwrap_or("03:00"), ms)?;
        let day = slot("00:00", start)?;
        let changed = prefs["tidyUp"].n("atSince");
        let used_today = if changed >= start {
            taken(&history, day, ms) || bot.n("tidy_checked") >= day
        } else {
            changed >= day
                && history
                    .iter()
                    .any(|r| r.n("began") >= day && r.yes("scheduled"))
        };
        if offered > start
            || used_today
            || bot.n("tidy_checked") >= start
            || taken(&history, start, ms)
            || ms < start + offset(id)
            || ms >= start + 5 * 3_600_000
                && bot.n("tidy_since").max(bot.n("created")).max(offered) > start
            || (bot["days"] == "weekly" && through(db, id)? >= start - 6 * DAY)
            || busy(db, id)?
        {
            continue;
        }
        since(db, id, ms)?;
        let chats = match recent(db, id, ms) {
            Ok(rows) => rows,
            Err(error) => {
                // Close this attempt and keep the lower bound for tomorrow.
                let mid = db.add(
                    bot.s("chat"),
                    "automation",
                    "記憶を整理",
                    false,
                    &json!({"purpose":"tidy"}),
                )?;
                db.exec(
                    "UPDATE messages SET delivery='failed',finished=?,error=? WHERE id=?",
                    params![ms, format!("会話を読めません。{error}"), mid],
                )?;
                check_failures(db, id, "tidy", "会話を読めません")?;
                continue;
            }
        };
        if chats.is_empty() {
            db.exec("UPDATE bots SET tidy_checked=? WHERE id=?", params![ms, id])?;
            continue;
        }
        let mid = db.add(
            bot.s("chat"),
            "automation",
            "記憶を整理",
            true,
            &json!({"purpose":"tidy","nonce":format!("tidy-{id}-{start}-{ms}")}),
        )?;
        db.exec("INSERT INTO tidy_wait(message,urgent) VALUES(?,0)", [mid])?;
        if bot["tidy_job"].is_number() {
            db.exec(
                "INSERT INTO executions(job,chat,message,slot,created,prompt) VALUES(?,?,?,?,?,?)",
                params![bot["tidy_job"], bot["chat"], mid, start, ms, "記憶を整理"],
            )?;
        }
        fx.wake.push(bot.s("chat").to_owned());
    }
    Ok(())
}

#[test]
fn interrupted_slot_delay() {
    let mut runs = vec![json!({"began":100,"ended":200,"background_pause":"sleep"})];
    assert!(taken(&runs, 100, 200 + 899_999));
    assert!(!taken(&runs, 100, 200 + 900_000));
    runs.push(json!({"began":95,"ended":99}));
    assert!(taken(&runs, 90, 200 + 900_000));
    assert!(!taken(&runs, 101, 200 + 900_000));
}
