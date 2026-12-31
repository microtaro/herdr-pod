// A look has its own identity. The owner chat only supplies the hc seat and home.
use super::*;
const HOUR: i64 = 3_600_000;

pub(crate) fn policy(saved: &V) -> V {
    let mut out = json!({"every":"every-4h","weekdaysOnly":true,"on":true,"focus":""});
    let raw = serde_json::from_str::<V>(saved.s("policy")).unwrap_or_default();
    for field in ["on", "weekdaysOnly"] {
        if raw[field].is_boolean() {
            out[field] = raw[field].clone();
        }
    }
    if raw["focus"].is_string() {
        out["focus"] = raw["focus"].clone();
    }
    if matches!(raw.s("every"), "every-2h" | "twice-daily" | "mornings") {
        out["every"] = raw["every"].clone();
    }
    if saved.n("enabled_at") > 0 {
        out["since"] = saved["enabled_at"].clone();
    } else if raw.n("since") > 0 {
        out["since"] = raw["since"].clone();
    }
    out
}

pub(crate) fn cron(policy: &V) -> Result<String> {
    let hours = match policy.s("every") {
        "every-4h" => "8,12,16,20",
        "every-2h" => "8,10,12,14,16,18,20",
        "twice-daily" => "8,13",
        "mornings" => "8",
        _ => bail!("頻度を選択してください"),
    };
    Ok(format!(
        "0 {hours} * * {}",
        if policy.yes("weekdaysOnly") {
            "1-5"
        } else {
            "*"
        }
    ))
}

struct Clock {
    rule: V,
    spread: i64,
    armed: i64,
    first: i64,
    since: i64,
    until: i64,
    last: i64,
    ended: i64,
    missed: Option<i64>,
}

impl Clock {
    fn load(db: &Store, saved: &V, skip: Option<i64>) -> Result<Self> {
        let bot = saved.s("bot");
        let p = policy(saved);
        let armed = saved.n("armed_at");
        let gap = match p.s("every") {
            "every-2h" => 2,
            "twice-daily" => 5,
            "mornings" => 24,
            _ => 4,
        };
        let recent = db.rows(
            "SELECT * FROM current_looks WHERE bot=?1 AND delivery!='canceled' AND message IS NOT ?2
            ORDER BY message DESC LIMIT 50",
            params![bot, skip],
        )?;
        let ended = recent
            .iter()
            .find(|r| r["finished"].is_number())
            .map_or(0, |r| r.n("finished"));
        let until = recent
            .iter()
            .find(|r| r["delivery"] == "sent" || r["background_pause"] == "limit")
            .map_or(0, |r| r.n("limited_until"));
        let last = recent
            .iter()
            .find(|r| r["background_pause"].is_null())
            .map_or(0, |r| r.n("created"));
        let missed = recent
            .first()
            .filter(|r| r["background_pause"].is_string())
            .map(|r| r.n("created"));
        Ok(Self {
            rule: json!({"days":"cron","at":cron(&p)?,"dtstart":armed}),
            spread: spread(bot),
            armed,
            first: armed + gap * HOUR,
            since: saved.n("enabled_at"),
            until,
            last,
            ended,
            missed,
        })
    }
    fn due(&self, ms: i64, retry: bool) -> Result<Option<i64>> {
        if self.armed == 0 || ms < self.until || ms < self.first + self.spread {
            return Ok(None);
        }
        let Some(slot) = schedule::occurrence(&self.rule, ms - self.spread, false)? else {
            return Ok(None);
        };
        let current = schedule::local(ms, "")?;
        let then = schedule::local(slot, "")?;
        if slot < self.first
            || slot + self.spread < self.since
            || (current.tm_year, current.tm_yday) != (then.tm_year, then.tm_yday)
            || slot - self.last < HOUR
            || (retry && self.missed.is_some_and(|at| at >= slot) && ms - self.ended < HOUR / 4)
        {
            return Ok(None);
        }
        Ok(Some(slot))
    }
    fn next(&self, ms: i64) -> Result<Option<i64>> {
        if self.armed == 0 {
            return Ok(None);
        }
        let after = (ms - self.spread)
            .max(self.first - 1)
            .max(self.until - self.spread)
            .max(self.last + HOUR - 1);
        let next = schedule::occurrence(&self.rule, after, true)?.map(|n| n + self.spread);
        if self.until > 0 {
            for at in [self.until, self.ended + HOUR / 4] {
                if at > ms
                    && at >= self.until
                    && next.is_none_or(|n| at < n)
                    && self.due(at, true)?.is_some()
                {
                    return Ok(Some(at));
                }
            }
        }
        Ok(next)
    }
}

pub(crate) fn on_switch(db: &Store, bot: &str, agent: &str) -> Result<()> {
    if matches!(agent, "codex" | "claude")
        && !bot.starts_with("project:")
        && !db.has("SELECT 1 FROM look_policy WHERE bot=?", [bot])?
    {
        schedule::local_change(
            db,
            "local.policy",
            &json!({"bot":bot}),
            &mut Effects::default(),
        )?;
    }
    Ok(())
}

// Reconcile only the unsent opening captured before hc was started.
// A bound seat, a new generation or a claimed message owns its outcome.
pub(crate) fn launch_failed(
    db: &Store,
    id: &str,
    token: &str,
    mid: i64,
    error: &str,
    fx: &mut Effects,
) -> Result<()> {
    let c = db.chat(id)?;
    if c["token"] != token || !c.s("address").is_empty() || c.n("pid") > 0 {
        return Ok(());
    }
    if let Some(m)=db.rows("SELECT m.* FROM messages m JOIN look_runs r ON r.message=m.id AND r.opening=m.nonce
         WHERE m.id=? AND m.chat=? AND m.delivery='queued' AND r.sent IS NULL AND r.bot=? AND m.purpose='look'",
         params![mid,id,c["bot"]])?.pop(){
        turns::fail_delivery(db,&c,&m,"queued",error,fx)?;
    }
    Ok(())
}

pub(crate) fn busy(db: &Store, bot: &str) -> Result<bool> {
    db.has(
        "SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat WHERE c.bot=?
        AND m.purpose='look' AND m.delivery IN ('queued','running','held')",
        [bot],
    )
}

pub(crate) fn due(db: &Store, job: &V, ms: i64) -> Result<Option<i64>> {
    let Some(saved) = db
        .rows(
            "SELECT l.* FROM look_policy l JOIN bots b ON b.id=l.bot
        JOIN chats c ON c.bot=b.id AND c.kind='home' AND c.closed=0
        WHERE l.job=? AND c.id=? AND b.archived=0 AND b.paused=0
        AND b.agent IN ('codex','claude') AND c.agent=b.agent",
            params![job["id"], job["chat"]],
        )?
        .pop()
    else {
        return Ok(None);
    };
    let bot = saved.s("bot");
    if !policy(&saved).yes("on") || busy(db, bot)? {
        return Ok(None);
    }
    // A Home seat exists even before a conversation. A real tab or a
    // non-maintenance exchange inside the home is the first conversation.
    if saved["armed_at"].is_null() {
        db.exec("UPDATE look_policy SET armed_at=?1 WHERE bot=?2 AND armed_at IS NULL
           AND EXISTS(SELECT 1 FROM chats c JOIN bots b ON b.id=c.bot WHERE c.bot=?2
            AND c.closed=0 AND c.room IS NULL AND c.cwd=b.home AND
            (c.kind='chat' OR c.kind='home' AND EXISTS(SELECT 1 FROM messages m
             WHERE m.chat=c.id AND m.role IN ('owner','agent','answer') AND m.purpose NOT IN ('tidy','look'))))",
             params![ms,bot])?;
        return Ok(None);
    }
    Clock::load(db, &saved, None)?.due(ms, true)
}

pub(crate) fn start(
    db: &Store,
    c: &V,
    saved: &V,
    slot: Option<i64>,
    fx: &mut Effects,
) -> Result<V> {
    let bot = c.s("bot");
    let b = db.bot(bot)?;
    let p = policy(saved);
    ensure!(
        !b.yes("archived") && !c.yes("closed") && c["kind"] == "home" && c["cwd"] == b["home"],
        "look_now_not_found"
    );
    ensure!(
        matches!(b.s("agent"), "claude" | "codex") && c["agent"] == b["agent"],
        "look_now_unsupported"
    );
    ensure!(p.yes("on"), "look_now_off");
    ensure!(!b.yes("paused"), "look_now_paused");
    ensure!(!busy(db, bot)?, "look_now_running");
    db.ready(c)?;
    let session = Uuid::new_v4().to_string();
    let opening = Uuid::new_v4().to_string();
    let mid = db.add(
        c.s("id"),
        "automation",
        &format!("仕事を探す {}", p.s("focus")),
        true,
        &json!({"purpose":"look","nonce":opening}),
    )?;
    db.exec(
        "UPDATE look_policy SET armed_at=coalesce(armed_at,?) WHERE bot=?",
        params![now(), bot],
    )?;
    db.exec(
        "INSERT INTO look_runs(message,bot,session,opening,slot,policy) VALUES(?,?,?,?,?,?)",
        params![mid, bot, session, opening, slot, p],
    )?;
    // Keep a single undo record only until this run actually sends its opening.
    if let Some(old) = db
        .rows(
            "SELECT r.* FROM look_runs r JOIN current_looks c ON c.message=r.message WHERE r.bot=?
         ORDER BY coalesce(c.background_pause='sleep',0),r.message DESC LIMIT 1 OFFSET 50",
            [bot],
        )?
        .pop()
    {
        db.exec(
            "UPDATE look_runs SET displaced=? WHERE message=?",
            params![old, mid],
        )?;
        db.exec(
            "INSERT INTO look_past(session,bot) VALUES(?,?)",
            params![old["session"], bot],
        )?;
        db.exec(
            "DELETE FROM look_runs WHERE message=?",
            params![old["message"]],
        )?;
    }
    fx.wake.push(c.s("id").to_owned());
    Ok(json!({"started":true,"message":mid,"sessionId":session}))
}

// Check twice, before launching and immediately before handing off the text.
// Ignore the pending opening itself when recomputing which slot is owed.
pub(crate) fn may_send(db: &Store, c: &V, mid: i64, ms: i64) -> Result<bool> {
    let Some(run) = db
        .rows(
            "SELECT r.* FROM current_looks r JOIN messages m ON m.id=r.message
        WHERE r.message=? AND r.chat=? AND r.bot=? AND r.opening=m.nonce
        AND m.delivery='running' AND m.purpose='look'",
            params![mid, c["id"], c["bot"]],
        )?
        .pop()
    else {
        return Ok(false);
    };
    let Some(saved) = db
        .rows(
            "SELECT l.* FROM look_policy l JOIN bots b ON b.id=l.bot
        JOIN schedules s ON s.id=l.job JOIN chats c ON c.id=s.chat AND c.bot=b.id
        WHERE l.bot=? AND c.id=? AND c.kind='home' AND c.closed=0 AND c.cwd=b.home AND b.home=?
        AND b.paused=0 AND b.archived=0 AND c.agent=b.agent AND b.agent=? AND s.enabled=1",
            params![c["bot"], c["id"], c["cwd"], c["agent"]],
        )?
        .pop()
    else {
        return Ok(false);
    };
    if !db.features()?.bots
        || !db.features()?.automations
        || policy(&saved) != serde_json::from_str::<V>(run.s("policy"))?
    {
        return Ok(false);
    }
    let Some(slot) = run["slot"].as_i64() else {
        return Ok(true);
    };
    if db.has(
        "SELECT 1 FROM settings WHERE name='schedule.wake' AND json_extract(value,'$.until')>?",
        [ms],
    )? {
        return Ok(false);
    }
    Ok(Clock::load(db, &saved, Some(mid))?.due(ms, true)? == Some(slot))
}

pub(crate) fn defer(db: &Store, mid: i64) -> Result<bool> {
    if db.exec(
        "INSERT INTO look_past(session,bot) SELECT session,bot FROM look_runs
        WHERE message=? AND sent IS NULL",
        [mid],
    )? == 0
    {
        return Ok(false);
    }
    let removed = db.one("SELECT displaced FROM look_runs WHERE message=?", [mid])?;
    db.exec("DELETE FROM look_runs WHERE message=?", [mid])?;
    if let Some(raw) = removed["displaced"].as_str() {
        let old: V = serde_json::from_str(raw)?;
        if db.exec(
            "INSERT INTO look_runs(message,bot,session,opening,slot,policy,sent,alerted,steps)
            SELECT ?,?,?,?,?,?,?,?,? WHERE EXISTS(SELECT 1 FROM messages WHERE id=?1)",
            params![
                old["message"],
                old["bot"],
                old["session"],
                old["opening"],
                old["slot"],
                old["policy"],
                old["sent"],
                old["alerted"],
                old["steps"]
            ],
        )? > 0
        {
            db.exec("DELETE FROM look_past WHERE session=?", [old.s("session")])?;
        }
    }
    db.exec("UPDATE messages SET delivery='canceled',finished=?,error='送信前に見回りの条件が変わりました'
        WHERE id=? AND delivery IN ('queued','running','held')",params![now(),mid])?;
    db.exec("DELETE FROM draft_memory WHERE message=?", [mid])?;
    db.exec("DELETE FROM streams WHERE message=?", [mid])?;
    Ok(true)
}

pub(crate) fn commit_opening(db: &Store, mid: i64) -> Result<()> {
    db.exec(
        "UPDATE look_runs SET displaced=NULL WHERE message=? AND displaced IS NOT NULL",
        [mid],
    )?;
    Ok(())
}

pub(crate) fn step(db: &Store, mid: i64, body: &str) -> Result<()> {
    let label = match body
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .next()
        .unwrap_or("")
    {
        "Read" => "ファイルを読む",
        "Grep" => "内容を検索",
        "Glob" | "LS" => "ファイルを検索",
        "mcp__pod_look__suggest" => "候補を保存",
        "mcp__pod_look__connector_act" => "連携先を確認",
        "mcp__pod_look__query" => "担当中の仕事を確認",
        _ => "資料を確認",
    };
    // Avoid persisting tool arguments or raw output in the owner's history.
    db.exec("UPDATE look_runs SET steps=json_insert(steps,'$[#]',?) WHERE message=? AND json_array_length(steps)<50",params![label,mid])?;
    Ok(())
}

pub(crate) fn streak(db: &Store, bot: &str, before: i64) -> Result<(usize, bool)> {
    let rows = db.rows(
        "SELECT delivery,alerted FROM current_looks WHERE bot=? AND message<?
      AND delivery IN ('sent','failed') AND background_pause IS NULL ORDER BY message DESC",
        params![bot, before],
    )?;
    let mut count = 0;
    let mut alerted = false;
    for row in rows.into_iter().take_while(|r| r["delivery"] == "failed") {
        count += 1;
        alerted |= row.yes("alerted");
    }
    Ok((count, alerted))
}

pub(crate) fn finished(db: &Store, bot: &str, mid: i64, reason: &str) -> Result<()> {
    expire(db, bot, now())?;
    commit_opening(db, mid)?;
    let Some(run) = db
        .rows("SELECT * FROM current_looks WHERE message=?", [mid])?
        .pop()
    else {
        return Ok(());
    };
    if run["background_pause"] == "sleep" {
        return Ok(());
    }
    let limit = run["background_pause"] == "limit";
    let (failures, alerted) = streak(db, bot, mid)?;
    let quiet = if limit {
        db.has("SELECT 1 FROM (SELECT background_pause FROM current_looks WHERE bot=? AND message<? AND delivery IN ('sent','failed') ORDER BY message DESC LIMIT 1) WHERE background_pause='limit'",params![bot,mid])?
    } else {
        alerted
    };
    if !quiet && (limit || failures < 9) {
        db.exec("UPDATE look_runs SET alerted=1 WHERE message=?", [mid])?;
        let detail = if limit {
            "利用上限に達しました"
        } else if sensitive(reason) {
            "完了しませんでした"
        } else {
            reason
        };
        db.add(
            run.s("chat"),
            "notice",
            &format!("見回り　{}", cut(detail, 200)),
            false,
            &json!({"purpose":"look-alert"}),
        )?;
    }
    Ok(())
}

pub(crate) fn state(db: &Store, saved: &V, ms: i64) -> Result<V> {
    let bot = saved.s("bot");
    let clock = Clock::load(db, saved, None)?;
    let rows = db.rows(
        "SELECT * FROM current_looks WHERE bot=? AND delivery!='canceled' ORDER BY message DESC LIMIT 2",
        [bot],
    )?;
    let active = rows
        .iter()
        .find(|r| matches!(r.s("delivery"), "running" | "queued" | "held"));
    let mut state = json!({"running":active.is_some(),"seenAt":saved.n("seen_at"),
        "count":db.one("SELECT count(*) AS n FROM active_suggestions WHERE bot=? AND kind='look'",[bot])?.n("n")});
    if let Some(r) = active {
        state["runSessionId"] = r["session"].clone();
        state["steps"] = serde_json::from_str(r.s("steps"))?;
        state["step"] = json!(if r["delivery"] == "queued" {
            "実行待ち"
        } else if r["sent"].is_null() {
            "読み取り専用で起動中"
        } else {
            "資料を確認中"
        });
    }
    if let Some(r) = rows
        .iter()
        .find(|r| matches!(r.s("delivery"), "failed" | "sent"))
    {
        state["lastSessionId"] = r["session"].clone();
        state["lastLookedAt"] = r["finished"].clone();
        state["tookMs"] = json!((r.n("finished") - r.n("created")).max(0));
        if r["delivery"] == "failed" {
            let reason = r.s("error");
            let (code, description) = match r.s("background_pause") {
                "sleep" => ("lookAsleep", "スリープで中断しました"),
                "limit" => ("usageLimited", "利用上限に達しました"),
                _ if reason.contains("10分") => ("lookTimedOut", "10分を超えました"),
                _ if reason.contains("端末の終了") => {
                    ("lookInterrupted", "実行が中断されました")
                }
                _ if r["sent"].is_null() => ("lookCouldNotStart", "開始できませんでした"),
                _ => ("lookUnfinished", "完了しませんでした"),
            };
            state["failure"] = json!({"code":code});
            state["error"] = json!(description);
        }
    }
    if policy(saved).yes("on") {
        state["nextAt"] = json!(clock.next(ms)?);
        state["dueNow"] = json!(
            active.is_none()
                && clock.due(ms, false)?.is_some()
                && db.has(
                    "SELECT 1 FROM bots WHERE id=? AND paused=0 AND archived=0",
                    [bot]
                )?
        );
    }
    Ok(state)
}

pub(crate) fn summary(db: &Store, bot: &str) -> Result<V> {
    let mut record = db
        .rows("SELECT * FROM look_policy WHERE bot=?", [bot])?
        .pop()
        .unwrap_or_else(|| json!({"bot":bot}));
    record["policy"] = json!(policy(&record).to_string());
    record["state"] = state(db, &record, now())?;
    Ok(record)
}
