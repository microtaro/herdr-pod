//! Recover admitted turns separately from reattaching a live hc seat.
//! A marker is an offer to continue the existing session, never to replay a prompt.
use super::*;
pub(crate) mod ownership;

const RETENTION: i64 = 600_000;
const CONTINUE: &str = "前の処理が中断しました。中断前に完了した操作と残っている作業を確認し、完了済みの操作を繰り返さずに続けてください。";
const ROWS:&str="SELECT o.*,p.session,p.guard,p.host,p.accepted,
    coalesce((SELECT x.body FROM turn_inputs i JOIN messages x ON x.id=i.message AND x.chat=o.chat
        WHERE i.opener=o.message AND i.kind='steer' AND x.role='owner' AND x.delivery='sent' ORDER BY x.id DESC LIMIT 1),
      nullif(m.body,''),(SELECT x.body FROM messages x WHERE x.id=m.reply_to AND x.chat=o.chat),'') AS body,m.delivery,
    m.delivery='sent' AND EXISTS(SELECT 1 FROM settings s WHERE s.name='chat.work/'||o.chat AND s.value='lost/'||p.generation) AS background,c.agent,c.model,c.bot,c.cwd,c.closed,c.title,c.token,
    a.message AS attempt,a.submitted,a.admitted,n.delivery AS state,n.error,n.finished AS ended,t.dispatch_failure
    FROM restart_offers o JOIN provider_turns p ON p.message=o.message AND p.chat=o.chat
    JOIN messages m ON m.id=o.message AND m.chat=o.chat JOIN chats c ON c.id=o.chat
    LEFT JOIN restart_attempts a ON a.reservation=o.reserved AND a.marker=o.marker
    LEFT JOIN messages n ON n.id=a.message LEFT JOIN timings t ON t.message=a.message";
fn guard(db: &Store, c: &V) -> Result<String> {
    let b = db.bot(c.s("bot"))?;
    Ok(store::hash(
        &json!([
            c["id"],
            c["bot"],
            c["kind"],
            c["launch"],
            c["stopped"],
            c["session"],
            c["cwd"],
            c["agent"],
            b["agent"],
            b["project"],
            provider::settings(c, &b, &V::Null)
        ])
        .to_string(),
    ))
}
pub(crate) fn method(op: &str) -> bool {
    matches!(
        op,
        "agentSession.restartResumable"
            | "agentSession.restartContinue"
            | "agentSession.restartResume"
            | "agentSession.restartLaunchSettled"
            | "agentSession.restartResumableDismiss"
            | "agentSession.continueInterrupted"
            | "agentSession.resumeWorkOnRestart"
            | "agentSession.continueAfterUsageLimit"
    )
}

/// The turn itself failed, or the work it left in the background was lost.
fn lost(r: &V) -> bool {
    r["delivery"] == "failed" || r.yes("background")
}
fn available(db: &Store, r: &V) -> Result<bool> {
    Ok(r["token"].is_null()
        // An updated terminal lost the work, but goes on under the same token.
        || r.yes("background")
            && db.has("SELECT 1 FROM chats WHERE id=? AND token=? AND pid IS NULL", params![r["chat"], r["token"]])?
        || r["failed"].is_number()
            && db.has(
                "SELECT 1 FROM restart_attempts WHERE chat=? AND marker=? AND writer=?",
                params![r["chat"], r["marker"], r["token"]],
            )?)
}
fn list(db: &Store) -> Result<Vec<V>> {
    db.rows(&format!("{ROWS} ORDER BY o.recorded DESC,o.chat"), [])
}
pub(crate) fn wake_mail(db: &Store, chat: &str, unknown: bool) -> Result<bool> {
    let c = db.chat(chat)?;
    if !matches!(c.s("kind"),"home"|"chat") || db.has(
        "SELECT 1 FROM messages m WHERE m.chat=? AND m.delivery='queued'
        AND m.role NOT IN ('peer','answer','notice','failure','report')
        AND NOT EXISTS(SELECT 1 FROM queue_cards q WHERE q.message=m.id AND (q.held=1 OR q.paused IS NOT NULL))
        AND NOT EXISTS(SELECT 1 FROM queue_edits e WHERE e.message=m.id AND e.expires>?)",
        params![chat,now()])? {return Ok(true)}
    if unknown || db.ready(&c).is_err() || queue::limit_held(&c) || !Path::new(c.s("cwd")).is_dir() ||
        db.has("SELECT 1 FROM restart_offers WHERE chat=?1 UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'
            UNION ALL SELECT 1 FROM messages WHERE chat=?1 AND delivery='running'", [chat])? {return Ok(false)}
    Ok(c["token"].is_string()
        || db.has("SELECT 1 FROM settings WHERE name='chat.idle/'||?", [chat])?)
}
fn eligible(db: &Store, r: &V) -> Result<bool> {
    let c = db.chat(r.s("chat"))?;
    Ok(!c.yes("closed") && matches!(c.s("kind"),"home"|"chat") && c["room"].is_null() &&
        c["session"]==r["session"] && !c.s("session").is_empty() && lost(r) &&
        r["revision"]==1 && db.ready(&c).is_ok() && r["guard"]==guard(db,&c)? && r["host"]==ownership::host(db)? &&
        agents::ALL.contains(&c.s("agent")) && !queue::limit_held(&c) &&
        Path::new(c.s("cwd")).is_dir() && !db.has("SELECT 1 FROM continuations WHERE chat=?1
            UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'
            UNION ALL SELECT 1 FROM messages WHERE chat=?1 AND delivery='running'
            UNION ALL SELECT 1 FROM messages m WHERE m.chat=?1 AND m.id>?2 AND m.role='owner' AND m.purpose<>'continuation'
              AND m.delivery IN ('queued','sent','running') AND NOT EXISTS(
                SELECT 1 FROM turn_inputs i WHERE i.opener=?2 AND i.message=m.id AND i.kind='steer')",params![c["id"],r["message"]])?)
}
fn normalize(db: &Store) -> Result<()> {
    // One transaction records the verdict and relinquishes its reservation.
    // A write without acknowledgement may already have reached the provider.
    for r in list(db)? {
        if r["revision"] != 1 || r.yes("closed") || r["host"] != ownership::host(db)? {
            continue;
        }
        let c = db.chat(r.s("chat"))?;
        if db.ready(&c).is_err() {
            continue;
        }
        if r["admitted"].is_number()
            || c["session"] != r["session"]
            || r["guard"] != guard(db, &c)?
            || !lost(&r)
        {
            db.exec("DELETE FROM restart_offers WHERE marker=?", [r.s("marker")])?;
            continue;
        }
        if r["reserved"].is_null() {
            continue;
        }
        let expired = now().saturating_sub(r.n("taken")) > RETENTION;
        if expired
            && (r["attempt"].is_null() || (r["state"] == "queued" && r["submitted"].is_null()))
        {
            if r["attempt"].is_number() {
                // submit records before writing. Fence the old queue entry in
                // this transaction, so a delayed wake cannot send it later.
                ensure!(db.exec("UPDATE messages SET delivery='canceled',finished=?,error='再開予約が失効しました'
                    WHERE id=? AND chat=? AND delivery='queued' AND purpose='continuation' AND EXISTS
                    (SELECT 1 FROM restart_attempts WHERE message=messages.id AND reservation=? AND submitted IS NULL AND admitted IS NULL)",
                    params![now(),r["attempt"],r["chat"],r["reserved"]])?==1,"再開中の入力が変わりました");
            }
            db.exec(
                "UPDATE restart_offers SET reserved=NULL,taken=NULL WHERE marker=?",
                [r.s("marker")],
            )?;
        } else if matches!(r.s("state"), "failed" | "canceled") || expired {
            settle(db, &r, expired)?;
        }
    }
    Ok(())
}
fn settle(db: &Store, r: &V, timeout: bool) -> Result<()> {
    let refused = r["dispatch_failure"] == "refused" && r["state"] == "failed";
    let unconfirmed = !refused
        && (r["submitted"].is_number()
            || r["state"] == "running"
            || timeout && r["state"] == "queued");
    let transient = !unconfirmed && r["dispatch_failure"] == "transport";
    let reason = if r.s("error").is_empty() {
        "続行の受付を確認できません"
    } else {
        r.s("error")
    };
    if r["state"] == "queued" {
        db.exec("UPDATE messages SET delivery='failed',error=?,finished=? WHERE id=? AND delivery='queued'",params![reason,now(),r["attempt"]])?;
    }
    db.exec("UPDATE restart_offers SET failed=?,outcome=?,reason=?,transient=?,reserved=NULL,taken=NULL WHERE marker=? AND reserved=?",
        params![r["ended"].as_i64().unwrap_or_else(now),if unconfirmed{"unconfirmed"}else{"refused"},reason,transient,r["marker"],r["reserved"]])?;
    Ok(())
}
pub(crate) fn enabled(db: &Store) -> Result<bool> {
    db.has(
        "SELECT 1 FROM settings WHERE name='resumeWorkOnRestart' AND value='1'",
        [],
    )
}

pub(crate) fn snapshot(db: &Store) -> Result<V> {
    let mut sessions = vec![];
    let mut failed = vec![];
    let environment = servers::identity(db)?;
    for r in list(db)? {
        if r["reserved"].is_string()
            || r["revision"] != 1
            || r.yes("closed")
            || r["host"] != ownership::host(db)?
        {
            continue;
        }
        let valid = eligible(db, &r)? && available(db, &r)?;
        let mut entry = json!({"sessionId":r["chat"],"botId":r["bot"],"title":r["title"],"agent":r["agent"],"model":r["model"],
            "workspaceId":r["cwd"],"executionHostId":environment,"latestPrompt":cut(r.s("body"),2000),
            "turnItemId":r.n("message").to_string(),"marker":r["marker"],"recordedAt":r["recorded"],
            "trigger":"crash","work":"interrupted","background":r.yes("background"),"exitUnproven":r.yes("uncertain"),"waitingForUser":r.yes("waiting")});
        if r["failed"].is_number() {
            entry["retryable"] = json!(valid && r["outcome"] != "unconfirmed");
            entry["outcome"] = r["outcome"].clone();
            entry["reason"] = r["reason"].clone();
            entry["transientStart"] = json!(r.yes("transient"));
            entry["failedAt"] = r["failed"].clone();
            failed.push(entry)
        } else if valid {
            sessions.push(entry)
        }
    }
    Ok(json!({"sessions":sessions,"failed":failed,"resumeWorkOnRestart":enabled(db)?}))
}

fn selected(p: &V, r: &V) -> bool {
    p["sessionIds"]
        .as_array()
        .is_none_or(|ids| ids.contains(&r["chat"]))
        && p["markers"]
            .as_object()
            .is_none_or(|m| m.get(r.s("chat")) == Some(&r["marker"]))
        && p.get("turnItemId").is_none_or(|id| {
            id == &r["message"] || id.as_str().is_some_and(|s| s == r.n("message").to_string())
        })
}

pub(crate) fn reserve(db: &Store, p: &V, auto: Option<i64>) -> Result<Vec<V>> {
    normalize(db)?;
    let mut taken = Vec::new();
    for mut r in list(db)? {
        if !selected(p, &r)
            || r["reserved"].is_string()
            || !available(db, &r)?
            || !eligible(db, &r)?
            || r["failed"].is_number()
                && (p["sessionIds"].is_null() || r["outcome"] == "unconfirmed")
        {
            continue;
        }
        let stamp = now();
        if let Some(since) = auto {
            if !enabled(db)?
                || r.yes("uncertain")
                || r.yes("waiting")
                || r["declined"].is_number()
                || r.n("recorded") < since
                || db.has(
                    "SELECT 1 FROM restart_automatic WHERE marker=?1 OR
                  (SELECT count(*) FROM restart_automatic WHERE chat=?2 AND acquired>=?3)>=3",
                    params![r["marker"], r["chat"], stamp - 300_000],
                )?
            {
                continue;
            }
            db.exec(
                "INSERT INTO restart_automatic VALUES(?,?,?)",
                params![r["marker"], r["chat"], stamp],
            )?;
        }
        let key = uid();
        ensure!(
            db.exec(
                "UPDATE restart_offers SET reserved=?,taken=? WHERE marker=? AND reserved IS NULL",
                params![key, stamp, r["marker"]]
            )? == 1,
            "再開処理が競合しました"
        );
        r["reserved"] = json!(key);
        taken.push(r);
    }
    Ok(taken)
}

pub(crate) fn verify(db: &Store, c: &V, m: &V) -> Result<()> {
    if m["purpose"] != "continuation" || limit::onward::continues(m) {
        return Ok(());
    }
    ensure!(db.has("SELECT 1 FROM restart_attempts a JOIN restart_offers o ON o.reserved=a.reservation AND o.marker=a.marker
        JOIN provider_turns p ON p.message=o.message AND p.chat=o.chat
        WHERE a.chat=? AND a.message=? AND p.guard=? AND p.session=? AND p.host=? AND o.revision=1 AND a.submitted IS NULL
        AND NOT EXISTS(SELECT 1 FROM messages x WHERE x.chat=o.chat AND x.id>o.message AND x.role='owner'
          AND x.purpose<>'continuation' AND x.delivery IN ('queued','running','sent') AND NOT EXISTS(
          SELECT 1 FROM turn_inputs i WHERE i.opener=o.message AND i.message=x.id AND i.kind='steer'))",
        params![c["id"],m["id"],guard(db,c)?,c["session"],ownership::host(db)?])?,
        "再開する会話の設定または作業が変わりました");
    Ok(())
}

pub(crate) fn submit(db: &Store, c: &V, m: &V) -> Result<()> {
    if m["purpose"] != "continuation" || limit::onward::continues(m) {
        return Ok(());
    }
    db.tx(true, || {
        let row = db.chat(c.s("id"))?;
        db.ready(&row)?;
        verify(db, &row, m)?;
        ensure!(
            row["token"] == c["token"]
                && db.exec(
                    "UPDATE restart_attempts SET submitted=? WHERE message=? AND submitted IS NULL
            AND EXISTS(SELECT 1 FROM messages WHERE id=? AND delivery='running')",
                    params![now(), m["id"], m["id"]]
                )? == 1,
            "再開要求は送信済みです"
        );
        Ok(())
    })
}

pub(crate) fn enqueue(db: &Store, r: &V) -> Result<i64> {
    ensure!(eligible(db,r)? && db.has("SELECT 1 FROM restart_offers o JOIN chats c ON o.chat=c.id
        WHERE o.marker=? AND o.reserved=? AND c.token IS ? AND NOT EXISTS(SELECT 1 FROM restart_attempts WHERE reservation=o.reserved)",
        params![r["marker"],r["reserved"],r["token"]])?,"再開する会話が変更されました");
    let mid = db.add(
        r.s("chat"),
        "owner",
        CONTINUE,
        true,
        &json!({"purpose":"continuation","nonce":format!("continue/{}",r.s("reserved"))}),
    )?;
    keep_plan(db, &db.chat(r.s("chat"))?, mid, &r["message"])?;
    db.exec(
        "INSERT INTO restart_attempts(message,chat,marker,reservation,created) VALUES(?,?,?,?,?)",
        params![mid, r["chat"], r["marker"], r["reserved"], now()],
    )?;
    Ok(mid)
}

/// This is a new admission. A later selection cannot change this row.
/// Before the conversation had a mode, preserve the v75 per-input Plan.
pub(crate) fn keep_plan(db: &Store, c: &V, mid: i64, source: &V) -> Result<()> {
    if c["plan_mode"]=="plan" {
        ensure!(store::interaction::snapshot(db,c)?.is_some_and(|s| s.yes("enabled")),
            "計画モードで続行する条件を確認してください");
        let policy = provider::settings(c,&db.bot(c.s("bot"))?,&V::Null);
        db.exec("UPDATE messages SET interaction_mode='plan',interaction_agent=?,
            interaction_version=?,interaction_permission=? WHERE id=?",
            params![c["agent"],c["plan_version"],policy["permission"],mid])?;
    } else if c.n("plan_version")==0 {
        db.exec("UPDATE messages SET interaction_mode='plan' WHERE id=? AND EXISTS
            (SELECT 1 FROM messages WHERE id=? AND chat=? AND interaction_mode='plan')",
            params![mid,source,c["id"]])?;
    }
    Ok(())
}

pub(crate) fn slot(db: &Store) -> Result<Option<fs::File>> {
    for i in 0..6 {
        let guard = runtime::launch_file(&db.root, &format!("resume-{i}"))?;
        if guard.try_lock().is_ok() {
            return Ok(Some(guard));
        }
    }
    Ok(None)
}
type Wake<'a> = dyn Fn(&Store, &str, &runtime::GroupWrites) -> Result<()> + Sync + 'a;
fn start(db: &Store, r: &V, writes: &runtime::GroupWrites, wake: &Wake<'_>) -> Result<()> {
    let guard;
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        ensure!(writes.owns_database(), "保存先が閉じられました");
        if let Some(lock) = slot(db)? {
            guard = lock;
            break;
        }
        ensure!(Instant::now() < until, "起動枠が満杯です");
        thread::sleep(Duration::from_millis(75));
    }
    let mid = db.tx(true, || enqueue(db, r))?;
    wake(db, r.s("chat"), writes)?;
    // A new terminal is only a supervisor. Keep this slot until its actual
    // provider is attached, or this launch has failed.
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        ensure!(writes.owns_database(), "保存先が閉じられました");
        let state=db.one("SELECT m.delivery,m.error,p.pid FROM messages m LEFT JOIN provider_turns p ON p.message=m.id AND p.chat=m.chat WHERE m.id=?",[mid])?;
        if state["pid"].is_number() {
            break;
        }
        ensure!(
            !matches!(state.s("delivery"), "failed" | "canceled"),
            "開始できませんでした。{}",
            state.s("error")
        );
        ensure!(Instant::now() < until, "Agent の起動を確認できません");
        thread::sleep(Duration::from_millis(75));
    }
    drop(guard);
    Ok(())
}
fn run(db: &Store, p: &V, auto: Option<i64>, writes: &runtime::GroupWrites) -> Result<V> {
    run_with(db, p, auto, writes, &runtime::restart_wake)
}
fn admitted(db: &Store, r: &V) -> Result<Option<i64>> {
    Ok(db
        .rows(
            "SELECT admitted FROM restart_attempts WHERE reservation=? AND chat=? AND marker=?",
            params![r["reserved"], r["chat"], r["marker"]],
        )?
        .pop()
        .and_then(|a| a["admitted"].as_i64()))
}
fn failed_outcome(db: &Store, r: &V) -> Result<V> {
    let refusal=db.rows("SELECT outcome,reason,transient,failed FROM restart_offers WHERE marker=? AND reserved IS NULL",
        [r.s("marker")])?.pop().unwrap_or_default();
    Ok(
        json!({"sessionId":r["chat"],"outcome":refusal["outcome"].as_str().unwrap_or("unconfirmed"),
        "reason":refusal["reason"],"transientStart":refusal.yes("transient"),
        "settledAt":refusal["failed"].as_i64().unwrap_or_else(now)}),
    )
}
pub(crate) fn run_with(
    db: &Store,
    p: &V,
    auto: Option<i64>,
    writes: &runtime::GroupWrites,
    wake: &Wake<'_>,
) -> Result<V> {
    let taken = db.tx(true, || {
        let taken=reserve(db,p,auto)?;
        if auto.is_some(){
            let sessions=taken.iter().map(|row|json!({"sessionId":row["chat"],"botId":row["bot"],"marker":row["marker"],
                "title":row["title"],"agent":row["agent"],"recordedAt":row["recorded"],"turnItemId":row.n("message").to_string()})).collect::<Vec<_>>();
            ensure!(db.exec("UPDATE settings SET value=? WHERE name='resume.settled' AND json_extract(value,'$.generation')=?",
                params![json!({"generation":p["generation"],"taken":sessions,"continued":[],"pending":true}),p["generation"]])?==1,"別の復旧が開始されました");
            decline(db,p)?;
        }
        Ok(taken)
    })?;
    let mut skipped = vec![];
    if let Some(ids) = p["sessionIds"].as_array() {
        for id in ids {
            if !taken.iter().any(|r| r["chat"] == *id) {
                skipped.push(id.clone())
            }
        }
    }
    let queue = std::sync::Mutex::new(taken.iter().enumerate());
    let results = std::sync::Mutex::new(vec![V::Null; taken.len()]);
    let work = |db: &Store| {
        while let Some((i, r)) = {
            let mut items = queue.lock().unwrap();
            items.next()
        } {
            let result = match start(db, r, writes, wake) {
                Ok(()) => json!({"sessionId":r["chat"],"outcome":"resumed"}),
                Err(e) => {
                    let note = cut(&e.to_string(), 500);
                    let verdict = db.tx(true, || -> Result<V> {
                        // hc may lose its reply after the child has already
                        // crossed the handoff. Trust the durable receipt.
                        if admitted(db, r)?.is_some() {
                            return Ok(json!({"sessionId":r["chat"],"outcome":"resumed"}));
                        }
                        if let Some(mut active) = db
                            .rows(&format!("{ROWS} WHERE o.reserved=?"), [r.s("reserved")])?
                            .pop()
                        {
                            if active.s("error").is_empty() {
                                active["error"] = json!(note);
                            }
                            settle(db, &active, false)?;
                        }
                        failed_outcome(db, r)
                    });
                    verdict.unwrap_or_else(|_|json!({"sessionId":r["chat"],"outcome":"unconfirmed","reason":note,"settledAt":now()}))
                }
            };
            results.lock().unwrap()[i] = result;
        }
    };
    thread::scope(|scope| {
        let root = &db.root;
        for _ in 1..taken.len().min(6) {
            let _ = thread::Builder::new().spawn_scoped(scope, || {
                if let Ok(other) = Store::open_owned(root, writes) {
                    work(&other)
                }
            });
        }
        work(db);
    });
    let mut resumed = results.into_inner().unwrap();
    let mut continued = resumed
        .iter()
        .filter(|s| s["outcome"] != "resumed")
        .cloned()
        .collect::<Vec<_>>();
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut waiting = taken
        .iter()
        .zip(&resumed)
        .filter(|(_, s)| s["outcome"] == "resumed")
        .map(|(r, _)| r)
        .collect::<Vec<_>>();
    while !waiting.is_empty() {
        ensure!(writes.owns_database(), "保存先が閉じられました");
        let expired = Instant::now() >= deadline;
        let mut next = vec![];
        for r in waiting {
            let attempt=db.one("SELECT a.admitted,a.submitted,m.delivery FROM restart_attempts a JOIN messages m ON m.id=a.message WHERE reservation=?",[r.s("reserved")])?;
            if attempt["admitted"].is_number() {
                continued.push(json!({"sessionId":r["chat"],"outcome":"continued","settledAt":attempt["admitted"]}));
            } else if expired || matches!(attempt.s("delivery"), "failed" | "canceled") {
                let verdict = db.tx(true, || {
                    if let Some(time) = admitted(db, r)? {
                        return Ok(
                            json!({"sessionId":r["chat"],"outcome":"continued","settledAt":time}),
                        );
                    }
                    if let Some(row) = db
                        .rows(&format!("{ROWS} WHERE o.reserved=?"), [r.s("reserved")])?
                        .pop()
                    {
                        settle(db, &row, expired)?;
                    }
                    failed_outcome(db, r)
                })?;
                continued.push(verdict);
            } else {
                next.push(r)
            }
        }
        waiting = next;
        if !waiting.is_empty() {
            thread::sleep(Duration::from_millis(180))
        }
    }
    // A late receipt can overtake the terminal error while the rest of the
    // batch starts. Never report that same reservation as refused.
    for (r, launch) in taken.iter().zip(resumed.iter_mut()) {
        if launch["outcome"] != "resumed"
            && let Some(time) = admitted(db, r)?
        {
            *launch = json!({"sessionId":r["chat"],"outcome":"resumed"});
            if let Some(result) = continued
                .iter_mut()
                .find(|row| row["sessionId"] == r["chat"])
            {
                *result = json!({"sessionId":r["chat"],"outcome":"continued","settledAt":time});
            }
        }
    }
    continued.sort_by_key(|row| row.n("settledAt"));
    for row in continued.iter_mut().chain(resumed.iter_mut()) {
        if let Some(fields) = row.as_object_mut() {
            fields.remove("settledAt");
        }
    }
    if !taken.is_empty() {
        db.signal()?;
    }
    remaining(
        db,
        json!({"resumed":resumed,"continued":continued,"skipped":skipped}),
        None,
    )
}
pub(crate) fn check_session(db: &Store, c: &V, body: &str) -> Result<()> {
    ensure!(
        !body.is_empty()
            && c["session"] == body
            && db.has(
                "SELECT 1 FROM chats WHERE id=? AND token=? AND session=?",
                params![c["id"], c["token"], body]
            )?,
        "続行先のセッションが変わりました"
    );
    Ok(())
}
pub(crate) fn begin(db: &Store) -> Result<String> {
    let generation = uid();
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES('resume.settled',?)",
        params![json!({"generation":generation,"pending":true})],
    )?;
    Ok(generation)
}
pub(crate) fn abandon(db: &Store, generation: &str) -> Result<()> {
    db.exec("UPDATE settings SET value=json_set(value,'$.pending',json('false'),'$.launchFailed',json('true'),
        '$.taken',coalesce(json_extract(value,'$.taken'),json('[]')),'$.continued',json('[]'),'$.resumed',json('[]'))
        WHERE name='resume.settled' AND json_extract(value,'$.generation')=? AND json_extract(value,'$.pending')=1",[generation])?;
    Ok(())
}
fn remaining(db: &Store, mut info: V, generation: Option<&V>) -> Result<V> {
    db.tx(true,||{
        if let Some(generation)=generation{
            ensure!(db.has("SELECT 1 FROM settings WHERE name='resume.settled' AND json_extract(value,'$.generation')=?",
                params![generation])?,"別の復旧が開始されました");
        }
        normalize(db)?;
        let mut rest=snapshot(db)?;
        info["sessions"]=rest["sessions"].take();
        info["failed"]=rest["failed"].take();
        if let Some(values)=info.as_object_mut(){values.remove("taken");}
        Ok(info)
    })
}
fn decline(db: &Store, p: &V) -> Result<()> {
    db.exec("UPDATE restart_offers SET declined=? WHERE reserved IS NULL AND failed IS NULL AND revision=1
        AND marker IN (SELECT value FROM json_each(?))",params![now(),p["markers"]])?;
    Ok(())
}
fn settled(db: &Store, taken: bool) -> Result<V> {
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut generation = db.group_delivery.as_ref()
        .map(|host| host.launch_generation(deadline)).transpose()?;
    loop {
        let mut info: V = if let Some(row) = db
            .rows("SELECT value FROM settings WHERE name='resume.settled'", [])?
            .pop()
        {
            serde_json::from_str(row.s("value"))?
        } else {
            json!({"taken":[],"resumed":[],"continued":[]})
        };
        let current = generation.get_or_insert_with(|| info["generation"].clone());
        ensure!(info["generation"] == *current, "別の復旧が開始されました");
        if taken && (info["taken"].is_array() || !info.yes("pending")) {
            return Ok(json!({"sessions":info.get("taken").cloned().unwrap_or_else(||json!([]))}));
        }
        if !info.yes("pending") {
            info["continuedSessionIds"] = json!(
                info["continued"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| r["outcome"] == "continued")
                    .map(|r| r.s("sessionId"))
                    .collect::<Vec<_>>()
            );
            return remaining(db, info, (!current.is_null()).then_some(&*current));
        }
        ensure!(Instant::now() < deadline, "起動時の復旧を確認できません");
        thread::sleep(Duration::from_millis(100));
    }
}
pub(crate) fn automatic(
    db: &Store,
    writes: &runtime::GroupWrites,
    started: i64,
    generation: &str,
) -> Result<V> {
    automatic_with(db, writes, started, generation, &runtime::restart_wake)
}
pub(crate) fn automatic_with(
    db: &Store,
    writes: &runtime::GroupWrites,
    started: i64,
    generation: &str,
    wake: &Wake<'_>,
) -> Result<V> {
    // Freeze the decision set. A new interruption after this point must wait
    // for the next launch, including when this launch opts out or fails.
    let mut p = json!({"generation":generation,"markers":{}});
    for row in db.rows("SELECT chat,marker FROM restart_offers WHERE revision=1 AND reserved IS NULL AND failed IS NULL",[])? {
        p["markers"][row.s("chat")]=row["marker"].clone();
    }
    let outcome = (|| -> Result<V> {
        let since=db.tx(true,||{
            ensure!(db.has("SELECT 1 FROM settings WHERE name='resume.settled' AND json_extract(value,'$.generation')=?",[generation])?,"別の復旧が開始されました");
            let previous=db.rows("SELECT value FROM settings WHERE name='resume.started'",[])?.pop();
            db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES('resume.started',?)",[started.to_string()])?;
            normalize(db)?;
            Ok(previous.and_then(|row|row.s("value").parse::<i64>().ok()).unwrap_or(started))
        })?;
        if enabled(db)? {
            run_with(db, &p, Some(since), writes, wake)
        } else {
            Ok(json!({"resumed":[],"continued":[]}))
        }
    })();
    db.tx(true,||{
        let Some(previous)=db.rows("SELECT value FROM settings WHERE name='resume.settled' AND json_extract(value,'$.generation')=?",[generation])?.pop() else {bail!("別の復旧が開始されました")};
        let state:V=serde_json::from_str(previous.s("value"))?;
        decline(db,&p)?;
        let mut answer=outcome.as_ref().cloned().unwrap_or_else(|_|json!({"resumed":[],"continued":[],"launchFailed":true}));
        answer["generation"]=json!(generation);
        if let Some(fields)=answer.as_object_mut(){fields.remove("sessions");fields.remove("failed");}
        answer["taken"]=if state["taken"].is_array(){state["taken"].clone()}else{json!([])};
        db.exec("UPDATE settings SET value=? WHERE name='resume.settled'",params![answer])?;
        Ok(())
    })?;
    outcome
}

pub(crate) fn call(db: &Store, op: &str, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    offers::owner(p)?;
    ensure!(db.features()?.bots, "この実行先の Bots はオフです");
    if let Some(ids) = p.get("sessionIds") {
        ensure!(
            ids.as_array().is_some_and(|a| a.len() <= 256
                && a.iter()
                    .all(|s| s.as_str().is_some_and(|v| text(v, 128).is_ok()))),
            "再開対象を確認してください"
        );
    }
    if let Some(keys) = p.get("markers") {
        ensure!(keys.is_object(), "再開する会話を確認してください");
    }
    match op {
        "agentSession.restartResume" => Ok(json!({"results":[]})),
        "agentSession.resumeWorkOnRestart" => {
            let enabled = p["enabled"]
                .as_bool()
                .context("自動再開の設定を指定してください")?;
            db.exec(
                "INSERT OR REPLACE INTO settings(name,value) VALUES('resumeWorkOnRestart',?)",
                [if enabled { "1" } else { "0" }],
            )?;
            db.signal()?;
            Ok(json!({"enabled":enabled}))
        }
        "agentSession.continueAfterUsageLimit" => {
            let enabled = p["enabled"]
                .as_bool()
                .context("使用上限の解除後に続ける設定を指定してください")?;
            db.tx(true, || limit::onward::enable(db, enabled))?;
            db.signal()?;
            Ok(json!({"enabled":enabled}))
        }
        "agentSession.restartLaunchSettled" => settled(db, p["until"] == "taken"),
        "agentSession.restartContinue" => run(db, p, None, &runtime::GroupWrites::new(db)?),
        "agentSession.continueInterrupted" => {
            let id = p.field("sessionId", 128)?;
            ensure!(
                p["turnItemId"].is_string() || p["turnItemId"].is_i64(),
                "中断したターンを指定してください"
            );
            let mut request = p.clone();
            request["sessionIds"] = json!([id]);
            run(db, &request, None, &runtime::GroupWrites::new(db)?)
        }
        _ => db.tx(true, || {
            normalize(db)?;
            let mut dismissed = 0;
            if op == "agentSession.restartResumableDismiss" {
                for r in list(db)? {
                    if selected(p, &r)
                        && r["reserved"].is_null()
                        && !r.yes("closed")
                        && r["revision"] == 1
                        && r["host"] == ownership::host(db)?
                        && (r["failed"].is_number() || eligible(db, &r)? && r["token"].is_null())
                    {
                        dismissed +=
                            db.exec("DELETE FROM restart_offers WHERE marker=?", [r.s("marker")])?;
                    }
                }
            }
            let mut out = snapshot(db)?;
            if op == "agentSession.restartResumableDismiss" {
                out["dismissed"] = json!(dismissed);
                if dismissed > 0 {
                    db.signal()?;
                }
            }
            Ok(out)
        }),
    }
}
