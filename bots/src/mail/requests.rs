//! Reconcile a bot question from durable facts in the writer's transaction.
//! A child may settle during its parent's turn, or outlive a host restart.
use super::*;

fn acting_request(db: &Store, m: &V) -> Result<Option<i64>> {
    let id = match m.s("role") {
        "peer" if matches!(m.s("purpose"), "question" | "handoff") => Some(m.n("id")),
        "answer" | "failure" | "notice" => db
            .rows(
                "SELECT parent FROM request_children WHERE child=?",
                [m.n("reply_to")],
            )?
            .first()
            .map(|r| r.n("parent")),
        _ => None,
    };
    Ok(id)
}

pub(crate) fn link(db: &Store, c: &V, m: &V, child: i64) -> Result<()> {
    if c["kind"] == "worker" || !c["room"].is_null() {
        return Ok(());
    }
    // The caller of orchestration.send gets its own outgoing receipt. Never
    // associate an idle chat's latest question with an unrelated new send.
    let active = if m["role"] == "outgoing" {
        db.rows(
            "SELECT * FROM messages WHERE chat=? AND delivery='running' LIMIT 1",
            [c.s("id")],
        )?
        .pop()
    } else {
        None
    };
    if let Some(parent) =
        acting_request(db, active.as_ref().unwrap_or(m))?.or(m["taken_request"].as_i64())
    {
        let linked=db.exec("INSERT INTO request_children(child,parent)
            SELECT ?1,id FROM messages WHERE id=?2 AND chat=?3 AND outcome='' AND role='peer' AND purpose IN ('question','handoff')",
            params![child,parent,c["id"]])?;
        if linked == 1 {
            db.exec(
                "INSERT OR IGNORE INTO request_watches(request) VALUES(?)",
                [parent],
            )?;
        }
    }
    Ok(())
}

// A follow-up can only reply on behalf of its own original recipient.
pub(crate) fn parent(db: &Store, c: &V, m: &V) -> Result<Option<V>> {
    if !matches!(m.s("role"), "answer" | "failure" | "notice") {
        return Ok(None);
    }
    let Some(parent) = acting_request(db, m)? else {
        return Ok(None);
    };
    Ok(db
        .rows(
            "SELECT q.* FROM messages q JOIN request_watches w ON w.request=q.id
        WHERE q.id=? AND q.chat=? AND q.outcome IN ('','unanswered')",
            params![parent, c["id"]],
        )?
        .pop())
}

pub(super) fn watch(db: &Store, m: &V) -> Result<()> {
    db.exec("INSERT OR IGNORE INTO request_watches(request) SELECT id FROM messages WHERE id=? AND outcome=''",[m.n("id")])?;
    db.exec(
        "UPDATE messages SET consumed=1,mail_taker=chat WHERE id=? AND outcome=''",
        [m.n("id")],
    )?;
    Ok(())
}

fn busy(db: &Store, id: &str) -> Result<bool> {
    db.has(
        "SELECT 1 FROM chat_messages WHERE chat=? AND (delivery IN ('queued','running','held') OR (delivery='saved' AND consumed=0 AND role IN ('peer','answer','report') AND outcome=''))",
        [id],
    )
}
fn awaiting_owner(db: &Store, id: &str) -> Result<bool> {
    db.has(
        "SELECT 1 FROM questions WHERE origin=?1 AND answer IS NULL AND canceled=0
        UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'
        UNION ALL SELECT 1 FROM requests WHERE chat=?1 AND state='open'",
        [id],
    )
}

fn waiting(db: &Store, request: i64) -> Result<bool> {
    if db.has(
        "SELECT 1 FROM dispatches WHERE question_link=? AND state IN ('running','waiting')",
        [request],
    )? {
        return Ok(true);
    }
    // A forwarded handoff can stay open long after its recipient went idle.
    // A child question awaiting a person has already notified its own asker.
    // Neither alone keeps an originating Bot question undecided. Manual
    // asks and Worker questions still wait for their child's final outcome.
    for child in db.rows(
        "SELECT child.chat,child.purpose,child.consumed,parent.purpose AS original,
            EXISTS(SELECT 1 FROM mail_requests r WHERE r.message=parent.id) AS bot_request,
            coalesce(w.held,0) AS held
        FROM request_children l JOIN messages parent ON parent.id=l.parent
        JOIN messages child ON child.id=l.child JOIN chats c ON c.id=child.chat
        LEFT JOIN request_watches w ON w.request=child.id
        WHERE l.parent=? AND child.outcome='' AND c.closed=0 AND c.bot IS NOT NULL
        AND (child.delivery NOT IN ('failed','canceled') OR
             (parent.purpose='handoff' AND child.purpose='handoff' AND child.delivery='failed'
              AND w.held=1 AND w.told=0))
        AND c.stopped<child.root",
        [request],
    )? {
        if child["original"] != "question"
            || !child.yes("bot_request")
            || !child.yes("consumed")
            || child["purpose"] == "question" && !child.yes("held")
            || busy(db, child.s("chat"))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn after_turn(
    db: &Store,
    c: &V,
    m: &V,
    reply: &str,
    silent: bool,
    fx: &mut Effects,
) -> Result<()> {
    if let Some(original) = parent(db, c, m)? {
        if !silent && !waiting(db, original.n("id"))? {
            rooms::answer(db, c, &original, reply, false, fx)?;
        }
    } else if m["role"] == "peer" {
        if silent
            && (c["room"].is_null()
                || m["purpose"] == "handoff"
                    && db.has(
                        "SELECT 1 FROM mail_requests WHERE message=?",
                        params![m["id"]],
                    )?)
            && matches!(m.s("purpose"), "question" | "handoff")
        {
            watch(db, m)?;
        } else if silent {
            rooms::answer(db, c, m, "返答なしで終了しました", true, fx)?;
        } else {
            rooms::answer(db, c, m, reply, false, fx)?;
        }
    }
    Ok(())
}

fn notice(db: &Store, m: &V, owner: bool, fx: &mut Effects) -> Result<()> {
    let id = m.n("id");
    let target = db.chat(m.s("source"))?;
    if !reply::sender_active(db, m)? {
        return Ok(());
    }
    let dispatch = reply::return_dispatch(m);
    if !rooms::active(db, &target, m.n("root"))? {
        db.exec(
            "UPDATE messages SET outcome='stopped' WHERE id=? AND outcome=''",
            [id],
        )?;
        return Ok(());
    }
    let (purpose, body) = if owner {
        (
            "awaiting_owner",
            format!("依頼 #{id} は利用者に確認中です。回答が届くまでお待ちください。"),
        )
    } else {
        (
            "unanswered",
            format!(
                "依頼 #{id} は回答がないまま処理が終了しました。後から回答が届く場合があります。"
            ),
        )
    };
    let wake = db.ready(&target).is_ok();
    let mid=db.add(target.s("id"),"notice",&body,wake,&json!({"source":m["chat"],"reply_to":id,"root":m["root"],"purpose":purpose,"item":m["item"]}))?;
    db.exec("UPDATE messages SET mail_type='status',mail_thread=?,mail_run=?,mail_dispatch=? WHERE id=?",params![m["mail_thread"],m["mail_run"],dispatch,mid])?;
    if target["kind"] == "worker" && dispatch.is_number() {
        db.exec(
            "UPDATE messages SET mailbox='dispatch:'||? WHERE id=?",
            params![dispatch, mid],
        )?;
        if wait::listening(db, &target, None, Some(id), "status")? {
            return Ok(());
        }
    }
    if wake {
        fx.wake.push(target.s("id").to_owned());
    }
    Ok(())
}

// The store runs reconciliation both on startup and after a changed write.
// A canceled or expired hold needs no new turn. A queued retry owns its result.
pub(crate) fn recheck_limits(db: &Store, fx: &mut Effects) -> Result<()> {
    for m in db.rows(
        "SELECT m.* FROM request_watches w JOIN mail_requests r ON r.message=w.request
         JOIN messages m ON m.id=r.message AND m.chat=r.target JOIN chats c ON c.id=m.chat
         WHERE w.told=0 AND w.held=1 AND m.purpose='handoff' AND m.delivery='failed'
           AND m.outcome='' AND r.paused_through IS NULL
           AND (c.retry_message IS NOT m.id OR coalesce(c.retry_at,0)<=?)
           AND NOT EXISTS(SELECT 1 FROM continuations WHERE chat=c.id AND message=m.id)",
        [now()],
    )? {
        rooms::answer(db, &db.chat(m.s("chat"))?, &m, m.s("error"), true, fx)?;
    }
    Ok(())
}

pub(crate) fn reconcile(db: &Store, fx: &mut Effects) -> Result<()> {
    recheck_limits(db, fx)?;
    finish_handoffs(db)?;
    readerless(db, fx)?;
    // Cleanup must not undo a pause, a removal or a change of owner if
    // sending a notice fails. Retry on the next reconciliation.
    let mut pending = Effects::default();
    db.conn.execute_batch("SAVEPOINT mail_cleanup")?;
    if let Err(error) = discarded(db, &mut pending) {
        db.conn.execute_batch("ROLLBACK TO mail_cleanup")?;
        eprintln!("未配達の依頼を次回再確認します。{error}");
    } else {
        fx.wake.extend(pending.wake);
    }
    db.conn.execute_batch("RELEASE mail_cleanup")?;
    // Process descendants first. A newly queued callback keeps its parent alive.
    for row in db.rows(
        "SELECT request FROM request_watches WHERE told=0 ORDER BY request DESC",
        [],
    )? {
        let id = row.n("request");
        let m=db.one("SELECT m.*, w.held FROM messages m JOIN request_watches w ON m.id=w.request WHERE m.id=?",[id])?;
        // Paired requests have no local source chat. Keep watching their
        // children and owner approvals, but never synthesize a local sender.
        let remote = m["source"].is_null() && peer::messages::received(db, m.s("chat"), id)?;
        if m.s("outcome").is_empty() && (m["source"].is_string() || remote) {
            if !remote
                && db.has(
                    "SELECT 1 FROM worker_questions WHERE message=? AND told IS NOT NULL",
                    [id],
                )?
            {
                db.exec(
                    "UPDATE request_watches SET told=1,held=0 WHERE request=?",
                    [id],
                )?;
                continue;
            }
            if !remote
                && m["purpose"] == "handoff"
                && db.has(
                    "SELECT 1 FROM mail_requests WHERE message=? AND paused_through IS NOT NULL",
                    [id],
                )?
            {
                continue;
            }
            if m["purpose"] == "handoff" && m["delivery"] == "failed" && m.yes("held") {
                continue;
            }
            // Only a forwarded handoff remains open after a silent turn.
            // Questions still follow the watch, work and child checks below.
            if !remote
                && m["purpose"] == "handoff"
                && db.has(
                    "SELECT 1 FROM request_children l JOIN mail_requests r ON r.message=l.child
                    JOIN chats c ON c.id=r.target WHERE l.child=? AND c.room IS NULL",
                    [id],
                )?
            {
                continue;
            }
            if rooms::home_recovery::waiting(db, &db.chat(m.s("chat"))?)? || waiting(db, id)? {
                continue;
            }
            // A deleted or unanswered child never emits an answer that could
            // release replies already held for this particular question.
            if db.exec("UPDATE messages SET delivery='queued' WHERE chat=? AND delivery='held'
                AND role IN ('answer','failure') AND reply_to IN (SELECT child FROM request_children WHERE parent=?)",
                params![m["chat"],id])?>0{
                fx.wake.push(m.s("chat").to_owned());
            }
            let reported = m["purpose"] == "handoff" && worker_end(db, m.s("chat"), id)?.is_some();
            if !reported && (busy(db, m.s("chat"))?
                || (remote || m["purpose"] == "handoff") && workers_busy(db, m.s("chat"))?)
            {
                continue;
            }
            if !reported && awaiting_owner(db, m.s("chat"))? {
                if db.has("SELECT 1 FROM worker_questions WHERE message=?", [id])? {
                    continue;
                }
                if !remote && !m.yes("held") {
                    notice(db, &m, true, fx)?;
                    db.exec("UPDATE request_watches SET held=1 WHERE request=?", [id])?;
                }
                continue;
            }
            let passive=m["purpose"]=="handoff" && db.has(
                "SELECT 1 FROM mail_requests r JOIN messages out ON out.id=r.outgoing JOIN chats c ON c.id=r.target
                 WHERE r.message=? AND (json_type(out.card,'$.botRequest')='object' OR c.room IS NOT NULL)",[id])?;
            if !remote && !passive {
                notice(db, &m, false, fx)?;
            }
            if db.exec(
                "UPDATE worker_questions SET told='unanswered' WHERE message=?",
                [id],
            )? == 0
            {
                db.exec(
                    "UPDATE messages SET outcome='unanswered' WHERE id=? AND outcome=''",
                    [id],
                )?;
            }
        }
        db.exec(
            "UPDATE request_watches SET told=1,held=0 WHERE request=?",
            [id],
        )?;
    }
    Ok(())
}

// The latest turn can be unrelated. Recover only from successful reports
// received by the original coordinator for every current attempt on this handoff.
fn worker_end(db: &Store, chat: &str, request: i64) -> Result<Option<i64>> {
    let result = db.rows(
        "WITH attempts AS (
            SELECT d.*,i.run,i.state AS task_state FROM dispatches d JOIN items i ON i.id=d.item
            WHERE d.parent=?1 AND coalesce(json_extract(d.start_facts,'$.handoff'),d.origin)=?2
              AND NOT EXISTS(SELECT 1 FROM dispatches n WHERE n.item=d.item AND n.id>d.id)
         ), reports AS (
            SELECT d.id,max(t.finished) AS finished FROM attempts d
            JOIN runs r ON r.id=d.run AND r.chat=?1
            JOIN messages m ON m.id=json_extract(d.report_data,'$.messageId')
              AND m.mail_dispatch=d.id AND m.mail_sender_dispatch=d.id AND m.reply_to=d.explicit_message
              AND m.source=d.worker AND m.chat=?1 AND m.mail_run=r.id AND m.mailbox='run:'||r.id
              AND m.role='report' AND m.mail_type='worker_done' AND m.consumed=1
            JOIN messages opener ON opener.chat=?1 AND opener.delivery='sent' AND
              (opener.id=m.id OR EXISTS(SELECT 1 FROM turn_inputs WHERE opener=opener.id AND message=m.id AND kind='mail'))
            JOIN timings t ON t.message=opener.id AND t.finished IS NOT NULL
            WHERE d.state='reported' AND d.ended IS NOT NULL AND d.task_state='done'
              AND json_extract(d.report_data,'$.provenance')='worker_report'
              AND json_extract(d.report_data,'$.outcome')='succeeded'
            GROUP BY d.id
         )
         SELECT max(finished) AS finished FROM reports
         HAVING count(*)=(SELECT count(*) FROM attempts)
          AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.chat=?1
            AND m.reply_to IN (SELECT child FROM request_children WHERE parent=?2)
            AND (m.delivery IN ('queued','running','held') OR m.delivery='saved' AND m.consumed=0))
          AND NOT EXISTS(SELECT 1 FROM requests WHERE chat=?1 AND origin=?2 AND state='open')
          AND NOT EXISTS(SELECT 1 FROM approvals WHERE chat=?1 AND message=?2 AND state='open')
          AND NOT EXISTS(SELECT 1 FROM questions WHERE origin=?1 AND canceled=0 AND answer IS NULL
            AND item IN (SELECT item FROM attempts))",
        params![chat, request],
    );
    Ok(result?.first().and_then(|row| row["finished"].as_i64()))
}

// A successfully answered handoff can still have work in its recipient chat.
// A later successful turn can finish it, but no later turn can move that date.
fn finish_handoffs(db: &Store) -> Result<()> {
    for row in db.rows(
        "SELECT r.message,r.target,m.root FROM mail_requests r JOIN messages m ON m.id=r.message
        WHERE r.ended IS NULL AND r.outcome IN ('answered','posted') AND m.purpose='handoff'",
        [],
    )? {
        let target = row.s("target");
        if waiting(db, row.n("message"))? {
            continue;
        }
        if let Some(finished) = worker_end(db, target, row.n("message"))? {
            db.exec("UPDATE mail_requests SET ended=? WHERE message=? AND ended IS NULL",
                params![finished,row["message"]])?;
            continue;
        }
        if busy(db, target)?
            || awaiting_owner(db, target)?
            || workers_busy(db, target)?
        {
            continue;
        }
        let last = db
            .rows(
                "SELECT m.delivery,t.finished,
                    (m.id=?2 OR m.root=?3 OR EXISTS(SELECT 1 FROM turn_inputs WHERE opener=m.id AND message=?2)
                     OR m.reply_to IN (SELECT child FROM request_children WHERE parent=?2)) AS related
                   FROM timings t JOIN messages m ON t.message=m.id
                   WHERE m.chat=?1 AND m.id>=?2 ORDER BY t.started DESC,m.id DESC LIMIT 1",
                params![target, row["message"],row["root"]],
            )?
            .pop()
            .unwrap_or_default();
        if last.yes("related") && last["delivery"] == "sent" && last["finished"].is_number() {
            db.exec(
                "UPDATE mail_requests SET ended=? WHERE message=? AND ended IS NULL",
                params![last["finished"], row["message"]],
            )?;
        }
    }
    Ok(())
}

fn workers_busy(db: &Store, target: &str) -> Result<bool> {
    db.has("SELECT 1 FROM dispatches WHERE parent=? AND ended IS NULL AND state IN ('running','waiting')",[target])
}

fn sender_notice(db: &Store, m: &V, purpose: &str, body: &str, fx: &mut Effects) -> Result<()> {
    let Some(sender) = db
        .rows(
            "SELECT * FROM chats WHERE id=? AND closed=0",
            params![m["source"]],
        )?
        .pop()
    else {
        return Ok(());
    };
    let dispatch = reply::return_dispatch(m);
    if !reply::sender_active(db, m)? || !rooms::active(db, &sender, m.n("root"))? {
        return Ok(());
    }
    let wake = db.ready(&sender).is_ok();
    let mid = db.add(
        sender.s("id"),
        "notice",
        body,
        wake,
        &json!({"source":m["chat"],"reply_to":m["id"],"root":m["root"],"purpose":purpose}),
    )?;
    db.exec(
        "UPDATE messages SET mail_type='status',mail_thread=?,mail_run=?,mail_dispatch=?,
        mailbox=CASE WHEN ?='worker' THEN 'dispatch:'||? END WHERE id=?",
        params![
            m["mail_thread"],
            m["mail_run"],
            dispatch,
            sender["kind"],
            dispatch,
            mid
        ],
    )?;
    if wake && !wait::listening(db, &sender, None, Some(m.n("id")), "status")? {
        fx.wake.push(sender.s("id").to_owned());
    }
    Ok(())
}

fn readerless(db: &Store, fx: &mut Effects) -> Result<()> {
    // Never route a retired Run's mail to the chat currently occupying the
    // old address. The recipient is the recorded coordinator of this Run.
    db.exec("UPDATE messages AS m SET chat=(SELECT chat FROM runs WHERE id=m.mail_run)
        WHERE m.mailbox='run:'||m.mail_run AND m.consumed=0 AND m.outcome='' AND m.mail_taker IS NULL
            AND m.role IN ('peer','notice','report','failure') AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=m.mail_sender_dispatch)
            AND EXISTS(SELECT 1 FROM runs r JOIN chats c ON c.id=r.chat WHERE r.id=m.mail_run
                AND c.closed=0 AND c.id<>m.chat)",[])?;
    db.exec("UPDATE messages AS m SET delivery='saved' WHERE m.mailbox='run:'||m.mail_run
        AND m.role IN ('peer','notice','report','failure') AND m.consumed=0 AND m.outcome='' AND m.mail_taker IS NULL
        AND m.delivery IN ('queued','held') AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=m.mail_sender_dispatch)
        AND NOT EXISTS(SELECT 1 FROM runs r JOIN chats c ON c.id=r.chat WHERE r.id=m.mail_run AND c.closed=0)",[])?;
    let rows=db.rows("SELECT m.* FROM worker_questions q JOIN messages m ON m.id=q.message
        LEFT JOIN runs r ON r.id=m.mail_run LEFT JOIN chats c ON c.id=r.chat
        WHERE m.mailbox LIKE 'run:%' AND (c.id IS NULL OR c.closed=1) AND m.consumed=0 AND m.mail_taker IS NULL
        AND m.outcome='' AND q.told IS NULL AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=q.dispatch)",[])?;
    for m in rows {
        sender_notice(
            db,
            &m,
            "no-reader",
            "質問を受け取れる担当者がいません。後任のために質問を未読で残しました。",
            fx,
        )?;
        db.exec(
            "UPDATE worker_questions SET told='no-reader' WHERE message=?",
            params![m["id"]],
        )?;
    }
    Ok(())
}

// Re-check pending mail even on a repeated resume request.
pub(crate) fn pause_changed(db:&Store,bot:&str,paused:bool,fx:&mut Effects)->Result<()> {
    if paused {
        rooms::stop_paused_bot(db, bot, fx)?;
    }
    reconcile(db,fx)?;
    if !paused {
        for c in db.rows("SELECT c.id FROM chats c JOIN bots b ON b.id=c.bot WHERE
            c.bot=? AND b.paused=0 AND b.archived=0 AND c.kind<>'worker' AND c.closed=0
            AND EXISTS(SELECT 1 FROM messages m WHERE m.chat=c.id AND m.delivery='queued')",[bot])? {
            if !fx.wake.iter().any(|id|id==c.s("id")) {fx.wake.push(c.s("id").into());}
        }
    }
    Ok(())
}

fn discarded(db: &Store, fx: &mut Effects) -> Result<()> {
    db.exec(
        "UPDATE messages SET consumed=1,delivery='saved' WHERE role='notice' AND purpose='status'
        AND consumed=0 AND chat IN (SELECT c.id FROM chats c JOIN bots b ON b.id=c.bot
            WHERE b.archived=1 OR c.closed=1)",
        [],
    )?;
    for m in db.rows(
        "SELECT m.* FROM mail_requests r JOIN messages m ON m.id=r.message
        JOIN chats c ON c.id=m.chat JOIN bots b ON b.id=c.bot
        WHERE m.outcome='' AND (c.closed=1 OR b.archived=1 OR b.paused=1 AND c.kind IN ('home','chat')
            AND m.consumed=0 AND m.delivery NOT IN ('running','sent'))
        AND m.purpose IN ('question','handoff')",
        [],
    )? {
        db.exec("UPDATE messages SET outcome='dropped',delivery='saved',consumed=1,finished=? WHERE id=?",params![now(),m["id"]])?;
        sender_notice(
            db,
            &m,
            "dropped",
            "受付先が停止し、依頼を打ち切りました。",
            fx,
        )?;
    }
    Ok(())
}

pub(crate) fn failure_text(db: &Store, m: &V, reason: &str) -> Result<String> {
    if m["role"] != "peer"
        || !db.has(
            "SELECT 1 FROM mail_requests WHERE message=?",
            params![m["id"]],
        )?
    {
        return Ok(reason.to_owned());
    }
    let lower = reason.to_ascii_lowercase();
    if [
        "token",
        "bearer",
        "password",
        "secret",
        "authorization",
        "api_key",
        "api-key",
        "sk-",
        "dcap_",
        "://",
    ]
    .iter()
    .any(|key| lower.contains(key))
    {
        return Ok(
            "送信先で処理に失敗しました。機密情報を含む可能性があるため詳細を省略しました。".into(),
        );
    }
    Ok(cut(&peer::mask(db, reason), 500))
}

// The failed delivery itself was claimed with a conditional write. A duplicate
// failure callback never reaches here. An automatic retry keeps the request open.
pub(crate) fn failed(
    db: &Store,
    c: &V,
    m: &V,
    delivery: &str,
    reason: &str,
    fx: &mut Effects,
) -> Result<bool> {
    if c["room"].is_string()
        || m["role"] != "peer"
        || !db.has(
            "SELECT 1 FROM mail_requests WHERE message=? AND target=? AND outcome=''",
            params![m["id"], c["id"]],
        )?
    {
        return Ok(false);
    }
    let refused = delivery == "queued"
        || db.has(
            "SELECT 1 FROM timings WHERE message=? AND dispatch_failure='refused'",
            params![m["id"]],
        )?;
    let continuing = db.has(
        "SELECT 1 FROM chats WHERE id=? AND retry_message=? AND retry_at>0",
        params![c["id"], m["id"]],
    )?;
    let (purpose, title) = if refused {
        ("not-started", "依頼に着手できませんでした")
    } else if continuing {
        (
            "failed-continues",
            "処理が止まりました。自動再開を待っています",
        )
    } else {
        ("failed", "依頼の処理に失敗しました")
    };
    db.exec(
        "UPDATE messages SET error=? WHERE id=?",
        params![format!("{title}。{reason}"), m["id"]],
    )?;
    if continuing && !refused && m["purpose"] == "handoff" {
        db.exec("INSERT INTO request_watches(request,held) VALUES(?,1)
            ON CONFLICT(request) DO UPDATE SET held=1,told=0", params![m["id"]])?;
    }
    if refused || continuing {
        sender_notice(db, m, purpose, &format!("{title}。{reason}"), fx)?;
        return Ok(true);
    }
    Ok(false)
}
