//! A scheduler pass owns the SQLite write transaction. Only a message that
//! has not been admitted can be recovered. A lost receipt is not a retry.
use super::*;
const MINUTE: i64 = 60_000;
const DELAYS: [i64; 4] = [2, 5, 15, 30];

pub(crate) fn pause(db: &Store, old: &V) -> Result<()> {
    let job = db.one("SELECT * FROM schedules WHERE id=?", [old.n("id")])?;
    if job["kind"] != "normal"
        || job["deadline"].is_number()
        || matches!(job.s("days"), "once" | "event")
    {
        return Ok(());
    }
    let unchanged = ["at", "days", "timezone", "dtstart"]
        .iter()
        .all(|key| old[*key] == job[*key]);
    // The active timer must be disarmed. Keep the frozen nominal instant in
    // the definition, separately from its wake time.
    let mut def: V = serde_json::from_str(job.s("definition"))?;
    let before = def.clone();
    if job.yes("enabled") {
        def.as_object_mut()
            .context("予定を確認してください")?
            .remove("pausedAt");
    } else if !unchanged || old.yes("enabled") || !def["pausedAt"].is_i64() {
        let paused = if unchanged && old["next_run"].is_i64() {
            old["next_run"].as_i64()
        } else {
            occurrence(&job, now(), true).unwrap_or(None)
        };
        if paused.is_some() {
            def["pausedAt"] = json!(paused);
        } else if let Some(object) = def.as_object_mut() {
            object.remove("pausedAt");
        }
    }
    if before != def {
        db.exec(
            "UPDATE schedules SET definition=? WHERE id=?",
            params![def, job["id"]],
        )?;
    }
    Ok(())
}

// Item activity outlives the schedule. Keep only the trigger's public label
// and the run that launched, never the prompt, filters, or event payload.
fn item_wait_end(db: &Store, job: &V, claimed: bool) -> Result<Option<V>> {
    let id = job.n("id");
    let def: V = serde_json::from_str(job.s("definition")).unwrap_or_default();
    let mut facts = json!({"id":id.to_string(),"name":job["title"]});
    let triggers: Vec<_> = def["on"].as_array().into_iter().flatten().filter_map(|rule| {
        let mut label = json!({"source":rule["source"].as_str()?,"event":rule["event"].as_str()?});
        if !rule.s("subject").is_empty() {
            label["subject"] = rule["subject"].clone();
        }
        Some(label)
    }).collect();
    if !triggers.is_empty() {
        facts["on"] = json!(triggers);
    }
    if !claimed {
        facts["ending"] = json!({"kind":"cancelled","at":now()});
        return Ok(Some(facts));
    }
    // Exhausting start retries retires the wait, but never wakes a chat.
    // An admission stamp may precede a confirmed provider start failure.
    let Some(run) = db.rows(
        concat!("SELECT e.id,e.chat,e.scheduled_for,e.spec
         FROM executions e JOIN schedules s ON s.id=e.job JOIN messages m ON m.id=e.message AND m.chat=e.chat
         JOIN chats c ON c.id=e.chat LEFT JOIN timings t ON t.message=m.id
         WHERE e.job=? AND c.bot=(SELECT bot FROM chats WHERE id=?) AND e.slot IS NOT NULL
           AND substr(coalesce(e.status,''),1,8)!='skipped_'
           AND (e.ack_at IS NOT NULL OR m.delivery='sent' OR e.status='completed')
           AND coalesce(t.dispatch_failure,'') NOT IN ('transport','refused')
           AND ", wait_run!(), " ORDER BY e.id DESC LIMIT 1"), params![id,job["chat"]])?.pop() else {
        return Ok(None);
    };
    let Ok(spec) = serde_json::from_str::<V>(run.s("spec")) else {
        return Ok(None);
    };
    let event = &spec["event"];
    facts["ending"] = if event["occurredAt"].is_i64() {
        json!({"kind":"event","at":event["occurredAt"],
            "event":{"source":event["source"],"event":event["event"]}})
    } else if event.is_null() && run["scheduled_for"].is_i64() {
        json!({"kind":"deadline","at":run["scheduled_for"]})
    } else {
        return Ok(None);
    };
    facts["chatId"] = run["chat"].clone();
    facts["runId"] = json!(run.n("id").to_string());
    Ok(Some(facts))
}

pub(super) fn remove(db: &Store, id: i64, finished_wait: bool) -> Result<()> {
    let row = db.one("SELECT * FROM schedules WHERE id=?", [id])?;
    ensure!(row["kind"]=="normal" || !db.has("SELECT 1 FROM look_policy WHERE job=?1 UNION ALL SELECT 1 FROM bots WHERE tidy_job=?1",[id])?,"ボットの設定で変更してください");
    let wait=row["deadline"].is_number();
    let mut ended=finished_wait;
    if wait {
        // A running scheduled check has not handed the prompt to a chat. The
        // script polls delivery and the final admission checks this same row.
        if !finished_wait {
            db.exec("UPDATE messages SET delivery='canceled',finished=?,error='待機を取り消しました'
                WHERE delivery='running' AND id IN (SELECT message FROM executions WHERE job=?
                AND ack_at IS NULL AND precheck IS NULL AND json_extract(spec,'$.scheduled')=1
                AND json_type(json_extract(spec,'$.definition'),'$.precheck')='object')",params![now(),id])?;
            // A withdrawn retry cannot consume the wait on behalf of an
            // earlier transport failure. Count only attempts we cannot withdraw.
            ended=claimed(db, true)?.contains(&id);
        }
    }
    let detail = if wait || row["days"] == "once" {
        item_wait_end(db, &row, ended)?
    } else {
        None
    };
    if wait && let Some(facts) = &detail {
        let ending=if ended{"ended"}else{"cancelled"};
        db.exec("UPDATE messages SET card=json_set(card,'$.automationSaved.wait.ending',?,'$.automationSaved.wait.at',?)
            WHERE role='notice' AND purpose='schedule' AND json_valid(card) AND json_extract(card,'$.automationSaved.id')=?
            AND json_type(card,'$.automationSaved.wait')='object'",params![ending,facts["ending"]["at"],id])?;
    }
    if !finished_wait {
        // A dispatch still consulting the execution row may have a pending
        // precheck. Never remove its launch snapshot while that happens.
        ensure!(
            !db.has(
                "SELECT 1 FROM executions e JOIN messages m ON m.id=e.message
            WHERE e.job=? AND m.delivery='running' AND e.ack_at IS NULL",
                [id]
            )?,
            "起動を確認中です。完了後にもう一度削除してください"
        );
        jobs::keep_result_routes(db, id)?;
        // Cancel before removing the index. A concurrent delivery can only
        // claim the queue before this transaction or observe cancellation.
        db.exec("UPDATE messages SET delivery='canceled',finished=?,error='予定が取り消されました'
            WHERE id IN (SELECT message FROM executions WHERE job=?) AND delivery IN ('queued','held')",params![now(),id])?;
        db.exec("DELETE FROM executions WHERE job=?", [id])?;
        if wait && !ended {
            db.add(
                row.s("chat"),
                "notice",
                &format!("待機を取り消しました　{}", row.s("title")),
                false,
                &json!({"purpose":"schedule"}),
            )?;
        }
    }
    for link in db.rows("SELECT DISTINCT item FROM links WHERE kind='automation' AND target='automation:'||?",[id])? {
        let item=link.n("item");
        if let Some(facts) = &detail {
            let eid=work::event(db,item,"automation-ended","wait_ended",row.s("title"))?;
            db.exec("UPDATE events SET detail=? WHERE id=?",params![facts,eid])?;
        }
        db.exec("UPDATE items SET revision=revision+1,updated=max(updated+1,?) WHERE id=?",params![now(),item])?;
    }
    ensure!(
        db.exec("DELETE FROM schedules WHERE id=?", [id])? == 1,
        "予定がありません"
    );
    Ok(())
}

// The owner can run a wait manually. That does not consume the deadline.
// A transport failure before delivery is not an admission either.
pub(crate) fn claimed_waits(db: &Store) -> Result<std::collections::HashSet<i64>> {
    claimed(db, false)
}
fn claimed(db: &Store, withdrawing: bool) -> Result<std::collections::HashSet<i64>> {
    Ok(db
        .rows(
            concat!("SELECT s.id FROM schedules s JOIN executions e ON e.job=s.id
         JOIN messages m ON m.id=e.message LEFT JOIN timings t ON t.message=m.id
         WHERE s.deadline IS NOT NULL AND e.slot IS NOT NULL
           AND substr(coalesce(e.status,''),1,8)!='skipped_'
           AND (NOT ? OR m.delivery IN ('sent','failed') OR (m.delivery='running' AND e.ack_at IS NOT NULL))
           AND ", wait_run!(), "
         GROUP BY s.id HAVING count(*)>=5 OR
           max(m.delivery!='failed' OR coalesce(t.dispatch_failure,'')!='transport'
               OR coalesce(e.status,'') NOT IN ('','dispatch_failed'))=1"),
            [withdrawing],
        )?
        .iter()
        .map(|s| s.n("id"))
        .collect())
}

pub(super) fn retire_waits(db: &Store) -> Result<()> {
    db.exec("DELETE FROM settings WHERE name GLOB 'schedule.result/*' AND NOT EXISTS
        (SELECT 1 FROM messages WHERE id=CAST(substr(settings.name,17) AS INTEGER) AND delivery='running')",[])?;
    // Only runs of this wait can consume it. Removal waits for every run,
    // including manual runs and work started on the previous schedule.
    for id in claimed_waits(db)? {
        if !db.has(
            "SELECT 1 FROM executions e JOIN messages m ON m.id=e.message
             WHERE e.job=? AND e.status IS NULL AND m.delivery IN ('running','queued','held')",
            [id],
        )? {
            remove(db, id, true)?;
        }
    }
    Ok(())
}

pub(super) fn tick_wait(db: &Store, job: &V, ms: i64, at: i64, fx: &mut Effects) -> Result<()> {
    let id = job.n("id");
    // Pending and dispatching block a launch regardless of the trigger.
    // Once admitted, a run blocks removal only (see jobs::receipt::status).
    if db.has(
        "SELECT 1 FROM executions e JOIN messages m ON m.id=e.message
        WHERE e.job=? AND e.status IS NULL AND
        (m.delivery='held' OR (e.ack_at IS NULL AND m.delivery IN ('running','queued')))",
        [id],
    )? {
        return Ok(());
    }
    let prior = db.rows(
        concat!("SELECT e.id,e.chat,e.created,e.ack_at,e.status,e.spec,e.scheduled_for,t.started,t.dispatch_failure,m.delivery
         FROM executions e JOIN schedules s ON s.id=e.job JOIN messages m ON m.id=e.message LEFT JOIN timings t ON t.message=m.id
         WHERE e.job=? AND e.slot IS NOT NULL AND ", wait_run!(), " ORDER BY e.id DESC"),
        [id],
    )?;
    let mut failures = 0;
    let mut last = 0;
    for attempt in &prior {
        if attempt.s("status").starts_with("skipped_") {
            continue;
        }
        if attempt["delivery"] != "failed"
            || attempt["dispatch_failure"] != "transport"
            || !matches!(attempt.s("status"), "" | "dispatch_failed")
        {
            return Ok(());
        }
        failures += 1;
        last = last
            .max(attempt.n("created"))
            .max(attempt.n("started"))
            .max(attempt.n("ack_at"));
    }
    let slot = if failures == 0 {
        if at > ms {
            return Ok(());
        }
        format!("once-{at}")
    } else {
        if failures > DELAYS.len() || ms - last < DELAYS[failures - 1] * MINUTE {
            return Ok(());
        }
        format!("once-{at}-retry-{failures}")
    };
    // A skipped precheck already owns the old message nonce. Re-use the
    // occurrence, but give its next attempt a distinct, reproducible nonce.
    let slot = if let Some(last) = prior
        .first()
        .filter(|r| r.s("status").starts_with("skipped_"))
    {
        format!("{slot}-after-{}", last.n("id"))
    } else {
        slot
    };
    let failed=prior.iter().find(|r|!r.s("status").starts_with("skipped_"));
    if let Some(attempt)=failed && db.chat(attempt.s("chat"))?["bot"] != db.chat(job.s("chat"))?["bot"] {
        return Ok(());
    }
    let at=failed.and_then(|r|r["scheduled_for"].as_i64()).unwrap_or(at);
    let previous=failed.map(|r|serde_json::from_str::<V>(r.s("spec"))).transpose()?.unwrap_or_default();
    let mut launch=job.clone();
    if previous["event"].is_object(){
        events::attach(&mut launch,&previous["event"])?;
    }else{
        let def:V=serde_json::from_str(job.s("definition"))?;
        let command=job.s("prompt").strip_prefix('/').and_then(|s|s.split_whitespace().next().filter(|v|s.starts_with(*v)&&!v.contains('/'))).is_some();
        let reason=if def["once"]["by"].is_null(){
            "待っていたイベントは7日以内に届きませんでした。ボットの方針に沿って必要な確認をしてください。"
        }else if def["on"].is_array(){
            "イベントより先に期限が来ました。"
        }else{"指定した実行時刻になりました。"};
        if !command || def["on"].is_array(){
            launch["instruction"]=job["prompt"].clone();
            launch["prompt"]=json!(format!("{}\n\n[Pod　{}　{}この待機の実行は1回限りです。]",job.s("prompt"),response::iso(at)?,reason));
        }
    }
    enqueue(db, &launch, Some(&slot), fx)?;
    db.exec(
        "UPDATE executions SET scheduled_for=? WHERE job=? AND slot=?",
        params![at, id, slot],
    )?;
    Ok(())
}

// A new process starts settled. Desktop and timer processes share a short
// lease after a missed heartbeat, so another window cannot dispatch early.
pub(super) fn wake_delay(db: &Store, ms: i64) -> Result<Option<i64>> {
    use std::sync::{Mutex, OnceLock};
    static LAST: OnceLock<Mutex<std::collections::HashMap<PathBuf, i64>>> = OnceLock::new();
    let last = LAST
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(db.root.clone(), ms);
    let saved = db
        .rows("SELECT value FROM settings WHERE name='schedule.wake'", [])?
        .pop()
        .and_then(|r| serde_json::from_str::<V>(r.s("value")).ok());
    if last.is_some_and(|old| ms - old > 90_000)
        && db.has("SELECT 1 FROM schedules WHERE enabled=1", [])?
    {
        let first = saved.as_ref().map_or(ms, |r| r.n("first").min(ms));
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('schedule.wake',?)",
            params![json!({"first":first,"until":ms+120_000})],
        )?;
        return Ok(None);
    }
    if let Some(gate) = saved {
        if (1..=120_000).contains(&(gate.n("until") - ms)) {
            return Ok(None);
        }
        db.exec("DELETE FROM settings WHERE name='schedule.wake'", [])?;
        return Ok(Some((ms - gate.n("first")).clamp(0, 180_000)));
    }
    Ok(Some(0))
}

pub(super) fn too_late(job: &V, ms: i64, fire: i64, delay: i64) -> bool {
    let grace = job["grace"]
        .as_i64()
        .unwrap_or(if job.yes("catchup") { 1440 } else { 0 })
        .max(0);
    ms.saturating_sub(fire).saturating_sub(delay) > grace.saturating_add(2).saturating_mul(MINUTE)
}
pub(super) fn skip(db: &Store, job: &V, code: &str, at: i64, ms: i64) -> Result<()> {
    let id = job.n("id");
    let code=if code=="targetUnavailable"{jobs::dispatch::target_failure(db,job)?.unwrap_or(code)}else{code};
    if code != "missedGraceWindow"
        && let Some(row) = db
            .rows(
                "SELECT id,spec FROM executions WHERE job=? ORDER BY id DESC LIMIT 1",
                [id],
            )?
            .pop()
    {
        let mut prior: V = serde_json::from_str(row.s("spec")).unwrap_or_default();
        if prior["errorCode"] == code && prior["version"] == job["version"] {
            if prior["lastOccurrenceAt"] != at {
                prior["lastOccurrenceAt"] = json!(at);
                prior["occurrenceCount"] = json!(prior.n("occurrenceCount") + 1);
                db.exec(
                    "UPDATE executions SET spec=? WHERE id=?",
                    params![prior, row["id"]],
                )?;
            }
            return Ok(());
        }
    }
    let (status, description) = match code {
        "missedGraceWindow" => ("skipped_missed", "実行の猶予時間を過ぎました"),
        "earlierRunQueued" => ("skipped_unavailable", "前の予定が実行待ちです"),
        "targetUnavailable"|"botMissing"|"botPaused"|"botFolderMissing"|"botsOff"|"destinationChanged" =>
            ("skipped_unavailable",jobs::dispatch::refusal(code)),
        _ => ("skipped_unavailable", "この予定を評価できません"),
    };
    let msg = db.add(
        job.s("chat"),
        "notice",
        &format!("{description}。{}　{}", job.s("title"), job.s("at")),
        false,
        &json!({"item":job["item"],"purpose":"schedule"}),
    )?;
    let mut spec = job.clone();
    spec["errorCode"] = json!(code);
    spec["occurrenceCount"] = json!(1);
    spec["lastOccurrenceAt"] = json!(at);
    let slot = format!("at-{at}");
    db.exec("INSERT INTO executions(job,chat,message,slot,created,prompt,spec,status,scheduled_for) VALUES(?,?,?,?,?,?,?,?,?)",
        params![id,job["chat"],msg,slot,ms,job["prompt"],spec,status,at])?;
    jobs::dispatch::prune(db,id)?;
    db.exec(
        "UPDATE schedules SET last_run=? WHERE id=?",
        params![slot, id],
    )?;
    Ok(())
}

pub(super) fn queued(db: &Store, id: i64, at: i64) -> Result<bool> {
    db.has(
        "SELECT 1 FROM executions e JOIN messages m ON m.id=e.message
        WHERE e.job=?1 AND e.status IS NULL AND m.delivery='running' AND e.ack_at IS NULL
        AND EXISTS(SELECT 1 FROM executions q JOIN messages p ON p.id=q.message WHERE q.job=?1
            AND q.status IS NULL AND q.slot IS NOT NULL AND q.scheduled_for!=?2
            AND q.ack_at IS NULL AND p.delivery='queued')",
        params![id, at],
    )
}

pub(super) fn retry(db: &Store, job: &V, ms: i64, delay: i64, fx: &mut Effects) -> Result<()> {
    let id = job.n("id");
    let Some(latest) = db
        .rows(
            "SELECT e.scheduled_for,m.delivery,t.dispatch_failure,e.status
        FROM executions e JOIN messages m ON m.id=e.message LEFT JOIN timings t ON t.message=m.id
        WHERE e.job=? AND e.slot IS NOT NULL AND e.slot LIKE 'at-%' AND e.scheduled_for IS NOT NULL
        ORDER BY e.scheduled_for DESC,e.id DESC LIMIT 1",
            [id],
        )?
        .pop()
    else {
        return Ok(());
    };
    if latest["delivery"] != "failed" && latest["status"] != "skipped_unavailable" {
        return Ok(());
    }
    let at = latest.n("scheduled_for");
    let attempts = db.rows(
        "SELECT e.created,e.status,m.delivery,t.dispatch_failure,e.ack_at,t.started,
        EXISTS(SELECT 1 FROM resends WHERE execution=e.id) AS resent,
        EXISTS(SELECT 1 FROM messages WHERE role='agent' AND reply_to=e.message) AS replied
        FROM executions e JOIN messages m ON m.id=e.message LEFT JOIN timings t ON t.message=m.id
        WHERE e.job=? AND e.slot LIKE 'at-%' AND e.scheduled_for=? ORDER BY e.id LIMIT 5",
        params![id, at],
    )?;
    if attempts.is_empty() || attempts.len() > DELAYS.len() {
        return Ok(());
    }
    let transient = |a: &V| {
        a["delivery"] == "failed"
            && a["dispatch_failure"] == "transport"
            && (a["status"].is_null() || a["status"] == "dispatch_failed")
    };
    if !attempts.iter().any(transient)
        || attempts.iter().any(|a| {
            a.yes("resent")
                || a.yes("replied")
                || !(transient(a) || a["status"] == "skipped_unavailable" && a["ack_at"].is_null())
        })
    {
        return Ok(());
    }
    let previous = attempts
        .iter()
        .map(|a| a.n("created").max(a.n("started")).max(a.n("ack_at")))
        .max()
        .unwrap();
    if ms - previous < DELAYS[attempts.len() - 1] * MINUTE
        || db.has(
            "SELECT 1 FROM executions e JOIN messages m ON m.id=e.message
        LEFT JOIN timings t ON t.message=m.id WHERE e.job=? AND e.slot IS NULL AND e.created>=?
        AND (e.rerun_of IS NULL OR e.scheduled_for=?) AND coalesce(e.status,'') NOT LIKE 'skipped_%'
        AND NOT(m.delivery='failed' AND coalesce(t.dispatch_failure,'')='transport')",
            params![id, attempts[0]["created"], at],
        )?
    {
        return Ok(());
    }
    if too_late(
        job,
        ms,
        at + occurrence::spread(job, &id.to_string(), at),
        delay,
    ) || queued(db, id, at)?
        || occurrence(job, ms, false)? != Some(at)
    {
        return Ok(());
    }
    let slot = format!("at-{at}-retry-{}", attempts.len());
    enqueue(db, job, Some(&slot), fx)?;
    db.exec(
        "UPDATE executions SET scheduled_for=? WHERE job=? AND slot=?",
        params![at, id, slot],
    )?;
    Ok(())
}

pub(crate) fn recover_schedule(db: &Store, ms: i64) -> Result<()> {
    // A saved zone may no longer give the stored occurrence (for example
    // after a timezone rule update). Do not catch up a nonexistent instant.
    for job in db.rows("SELECT * FROM schedules WHERE kind='normal' AND enabled=1 AND deadline IS NULL
        AND days NOT IN ('once','event') AND timezone!='' AND next_run IS NOT NULL",[])? {
        let at=job.n("next_run");
        if let Ok(latest)=occurrence(&job,at,false) && latest!=Some(at)
            && matches!(occurrence(&job,ms,true),Ok(Some(_))){
            occurrence::advance(db,&job,ms)?;
        }
    }
    let mut notified=std::collections::HashSet::new();
    for e in db.rows("SELECT e.id,e.job,e.scheduled_for,e.message,e.chat,e.slot,e.spec FROM executions e
        JOIN messages m ON m.id=e.message AND m.chat=e.chat
        WHERE m.delivery='queued' AND e.ack_at IS NULL AND e.status IS NULL
        AND m.role='automation' AND (e.slot IS NULL OR e.slot LIKE 'event-%' OR e.slot LIKE 'at-%' OR e.slot LIKE 'once-%')",[])?{
        let current=db.rows("SELECT * FROM schedules WHERE id=?",[e.n("job")])?.pop();
        let resume=||->Result<bool>{
            let chat=db.chat(e.s("chat"))?;
            if !jobs::dispatch::valid(db,&chat,e.n("message"))? {return Ok(false)}
            if db.has("SELECT 1 FROM resends WHERE execution=? AND message=?",params![e["id"],e["message"]])?{return Ok(true)}
            let Some(job)=current.as_ref() else{return Ok(false)};
            if e["slot"].is_null(){return Ok(true)}
            if !job.yes("enabled"){return Ok(false)}
            if job["deadline"].is_number(){
                return db.has(concat!("SELECT 1 FROM executions e JOIN schedules s ON s.id=e.job
                    WHERE e.id=? AND ", wait_run!()), [e.n("id")]);
            }
            if e.s("slot").starts_with("event-"){
                return Ok(!too_late(job,ms,e.n("scheduled_for"),0))
            }
            let at=e.n("scheduled_for");
            let newest=db.one("SELECT id FROM executions WHERE job=? AND slot LIKE 'at-%'
                AND coalesce(json_extract(spec,'$.errorCode'),'')!='earlierRunQueued' ORDER BY scheduled_for DESC,id DESC LIMIT 1",[e.n("job")])?;
            if newest["id"]!=e["id"] || too_late(job,ms,at+occurrence::spread(job,&e.n("job").to_string(),at),0){return Ok(false)}
            let latest=occurrence(job,ms,false)?;
            Ok(job["next_run"].as_i64().is_some_and(|next|next>ms) || latest==Some(at))
        };
        if !resume().unwrap_or(false){
            db.exec("UPDATE messages SET delivery='failed',finished=?,error='再開時に予定が変更されたか、実行の猶予時間を過ぎました' WHERE id=? AND delivery='queued'",params![ms,e["message"]])?;
            db.exec("UPDATE executions SET status='dispatch_failed' WHERE id=?",[e.n("id")])?;
            if notified.insert(e.n("job")) && let Some(j)=current.as_ref(){
                db.add(j.s("chat"),"notice",&format!("予定を再開できませんでした　{}",j.s("title")),false,
                    &json!({"purpose":"schedule"}))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn grace_edge_excludes_settling_time() {
    let job = json!({"grace":15});
    let fire = 120_000;
    let delay = 180_000;
    assert!(!too_late(&job, fire + delay + 17 * MINUTE, fire, delay));
    assert!(too_late(&job, fire + delay + 17 * MINUTE + 1, fire, delay));
    let leap = json!({"grace":525601});
    assert!(!too_late(
        &leap,
        fire + delay + 525603 * MINUTE,
        fire,
        delay
    ));
    assert!(too_late(
        &leap,
        fire + delay + 525603 * MINUTE + 1,
        fire,
        delay
    ));
    assert!(!too_late(&json!({"grace":i64::MAX}), i64::MAX, 0, 0));
}
