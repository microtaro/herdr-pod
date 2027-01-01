//! Recover only an answer to a verified Run question. Recorded mail is not
//! authority for a new task, another bot, a different workspace or a retry.
use super::*;

#[derive(Debug, PartialEq)]
pub(crate) struct Plan {
    pub latest: i64,
    pub worker: String,
    pub leader: String,
    pub generation: i64,
    pub run: i64,
    pub question: i64,
    pub unread: Vec<i64>,
    pub cut: bool,
    pub older_sender: bool,
}

fn clean(d: &V) -> bool {
    d["state"] == "reported"
        && d["ended"].is_number()
        && d["item_state"] == "done"
        && d.yes("own_report")
        && d["outcome"] == "succeeded"
}

// A missing address alone cannot prove that a command never reached hc.
// A failed spawn, or a queued opener reserved in an earlier runtime before
// any launch token was claimed, can. Never retry an unconfirmed delivery.
fn unplaced(d: &V, facts: &V, c: &V, epoch: Option<&str>, successor: Option<i64>) -> bool {
    // The original opener may now be an answer on a newer assignment.
    // Its new timing and the current terminal belong to that assignment.
    let moved = successor.is_some() && facts["answerMovedTo"].as_i64() == successor;
    if !d["follow_up_of"].is_number()
        || !d["ready"].is_null()
        || !d["explicit_message"].is_null()
        || !facts["terminal"].is_null()
        || !facts["incarnation"].is_null()
        || !facts["unknown"].is_null()
        || !facts["launchUnknown"].is_null()
        || !facts.yes("reused")
        || (!moved && (!d["attempted"].is_null() || !c["address"].is_null() || c.n("pid") > 0))
    {
        return false;
    }
    if d["state"] == "failed" {
        return d["ended"].is_number()
            && d.yes("process_failed")
            && d["exit_reason"] == "start_failed"
            && d["item_state"] == "canceled"
            && d["reason"] == workers::START_FAILED
            && (moved || d["opener_delivery"] == "failed")
            && !workers::circuit_broken(d);
    }
    d["state"] == "running"
        && successor.is_none()
        && !facts.yes("answerAllocated")
        && d["ended"].is_null()
        && d["item_state"] == "working"
        && d["opener_delivery"] == "queued"
        && c["token"].is_null()
        && facts["admission"]["state"] == "starting"
        && facts["answerEpoch"]
            .as_str()
            .zip(epoch)
            .is_some_and(|(then, now)| !then.is_empty() && then != now)
}

// The fallback is the old message's actual sender. Only an authenticated
// current creator still serving its original delegated turn may be considered.
fn creator_live(db: &Store, d: &V, old: &V) -> Result<bool> {
    let Some(parent_id) = d["creator"].as_i64() else {
        return Ok(false);
    };
    if old["kind"] != "worker"
        || old["address"].is_null()
        || old["token"].is_null()
        || old["cwd"] != d["worktree"]
    {
        return Ok(false);
    }
    let identity =
        store::hash(&json!([old["id"], old["token"], old["pid"], old["address"]]).to_string());
    if !db.has("SELECT 1 FROM dispatches WHERE id=? AND worker=? AND json_extract(start_facts,'$.incarnation')=?",
        params![parent_id,old["id"],identity])? {return Ok(false);}
    let Ok(ticket) =
        workers::helpers::automatic(db, old, &json!({"run":d["run"],"worktree":"current"}))
    else {
        return Ok(false);
    };
    Ok(ticket["dispatch"] == parent_id)
}

pub(crate) fn select(
    db: &Store,
    question: i64,
    caller: Option<(&str, i64)>,
    epoch: Option<&str>,
) -> Result<Option<Plan>> {
    // The answer's own Dispatch and the current Run binding are independent:
    // run.use does not rewrite a completed worker's historical parent.
    let Some(q)=db.rows("SELECT q.dispatch,q.message,r.id AS run,r.generation,r.chat AS leader,
            b.handle,b.incarnation,m.root,m.source AS worker
        FROM worker_questions q JOIN messages m ON m.id=q.message
        JOIN messages a ON a.id=q.first_answer AND a.reply_to=m.id AND a.chat=m.source AND a.role='answer'
        JOIN runs r ON r.id=m.mail_run JOIN run_bindings b ON b.run=r.id AND b.generation=r.generation AND b.pane=r.chat
        WHERE q.message=? AND q.generation IS NOT NULL AND r.state IN ('draft','active')
          AND m.role='peer' AND m.purpose='question' AND m.consumed=1 AND m.outcome='answered'
          AND m.mailbox='run:'||r.id AND m.mail_dispatch=q.dispatch AND m.mail_sender_dispatch=q.dispatch
          AND a.mail_run=r.id AND a.mail_thread=CAST(m.id AS TEXT)",[question])?.pop() else {return Ok(None)};
    if caller.is_some_and(|(id, generation)| q["leader"] != id || q["generation"] != generation) {
        return Ok(None);
    }
    let worker = db.chat(q.s("worker"))?;
    let leader = db.chat(q.s("leader"))?;
    if worker["kind"] != "worker"
        || worker["bot"] != leader["bot"]
        || !rooms::active(db, &leader, q.n("root"))?
        || db.ready(&leader).is_err()
        || leader["room"].is_string()
        || !matches!(leader.s("kind"), "home" | "chat")
        || !rooms::active(db, &worker, q.n("root"))?
        || db.ready(&worker).is_err()
        || db.bot(worker.s("bot"))?.yes("paused")
        || db.has(
            "SELECT 1 FROM approvals WHERE chat=? AND state='open'",
            params![worker["id"]],
        )?
    {
        return Ok(None);
    }
    let chain=db.rows("SELECT d.*,i.run,i.state AS item_state,i.reason,
            d.id=(SELECT max(id) FROM dispatches WHERE item=d.item) AS current_task,
            json_extract(d.report_data,'$.outcome') AS outcome,
            json_extract(d.start_facts,'$.creatorDispatchId') AS creator,
            EXISTS(SELECT 1 FROM messages report WHERE report.id=d.explicit_message
                AND report.chat=d.worker AND report.role='outgoing' AND report.purpose='worker_done'
                AND report.item=d.item AND json_extract(d.report_data,'$.reportedBy')=d.worker) AS own_report,
            EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=d.id) AS paired,
            m.id AS opener,m.delivery AS opener_delivery,t.started AS attempted
        FROM dispatches d JOIN items i ON i.id=d.item LEFT JOIN worker_inputs w ON w.dispatch=d.id
        LEFT JOIN messages m ON m.id=w.message LEFT JOIN timings t ON t.message=m.id
        WHERE d.worker=? AND d.id>=? ORDER BY d.id",params![q["worker"],q["dispatch"]])?;
    let Some(last) = chain.last() else {
        return Ok(None);
    };
    if last["item"] != worker["item"]
        || last["parent"] != worker["parent"]
        || chain[0]["id"] != q["dispatch"]
        || !clean(&chain[0])
    {
        return Ok(None);
    }
    let mut previous = None;
    let mut consecutive = 0;
    let bot = db.bot(worker.s("bot"))?;
    let permission =
        provider::permission_rank(provider::settings(&worker, &bot, &V::Null).s("permission"));
    for (at, row) in chain.iter().enumerate() {
        let facts: V = serde_json::from_str(row.s("start_facts")).unwrap_or_default();
        if row["run"] != q["run"]
            || row.yes("paired")
            || !row.yes("current_task")
            || row["worktree"] != worker["cwd"]
            || !row["start_issue"].is_null()
            || !facts["closing"].is_null()
            || !facts.yes("directStart")
            || provider::permission_rank(facts.s("permission")) == usize::MAX
            || permission > provider::permission_rank(facts.s("permission"))
            || previous.is_some_and(|prior: i64| {
                row["follow_up_of"] != prior || !row["retry_of"].is_null()
            })
        {
            return Ok(None);
        }
        if clean(row) {
            consecutive = 0;
        } else if unplaced(
            row,
            &facts,
            &worker,
            epoch,
            chain.get(at + 1).map(|d| d.n("id")),
        ) {
            consecutive += 1;
        } else {
            return Ok(None);
        }
        if consecutive >= workers::FAILURE_LIMIT {
            return Ok(None);
        }
        previous = Some(row.n("id"));
    }
    let old = db.chat(last.s("parent"))?;
    if old["bot"] != leader["bot"]
        || (old["id"] != leader["id"]
            && leader["cwd"] != old["cwd"]
            && leader["cwd"] != worker["cwd"])
    {
        return Ok(None);
    }
    let mut unread = Vec::new();
    let mut first_from_creator = false;
    let mut has_answer = false;
    let mut includes_question = false;
    let rows=db.rows("SELECT m.id,m.delivery,m.source,m.mail_sender_dispatch,m.root,m.role,m.mail_type,m.reply_to,
            m.mail_dispatch,m.mailbox,m.mail_run,m.consumed,q.dispatch AS asked,
            (m.role='answer' AND a.id IS NOT NULL AND a.id<=m.id AND q.generation IS NOT NULL
             AND orig.outcome='answered' AND orig.mailbox='run:'||?2 AND orig.source=?1
             AND m.mail_thread=CAST(orig.id AS TEXT)) AS verified
        FROM messages m LEFT JOIN worker_questions q ON q.message=m.reply_to
        LEFT JOIN messages orig ON orig.id=q.message LEFT JOIN messages a ON a.id=q.first_answer
          AND a.role='answer' AND a.chat=m.chat AND a.reply_to=q.message
        WHERE m.chat=?1 AND (m.delivery IN ('queued','running','held') OR
          (m.mail_dispatch=?3 AND m.consumed=0 AND m.role IN ('answer','peer')
           AND (m.delivery='saved' OR m.delivery='failed' AND m.purpose='worker')))
        ORDER BY m.id",params![q["worker"],q["run"],last["id"]])?;
    for mail in rows {
        if last["state"] == "running" && mail["role"] == "owner" && mail["id"] == last["opener"] {
            continue;
        }
        if mail["mail_dispatch"] != last["id"]
            || mail["mail_run"] != q["run"]
            || mail.yes("consumed")
            || mail["mailbox"] != format!("dispatch:{}", last.n("id"))
            || !matches!(mail.s("delivery"), "queued" | "saved" | "failed")
            || !rooms::active(db, &worker, mail.n("root"))?
        {
            return Ok(None);
        }
        if mail.yes("verified") && chain.iter().any(|d| d["id"] == mail["asked"]) {
            has_answer = true;
            includes_question |= mail["reply_to"] == question;
            if wait::reserved(db, &worker, &mail)? {
                return Ok(None);
            }
        } else if mail["role"] == "peer"
            && mail["mail_type"] == "status"
            && mail["source"] == old["id"]
            && last["creator"].is_number()
            && mail["mail_sender_dispatch"] == last["creator"]
        {
            if unread.is_empty() {
                first_from_creator = true;
            }
        } else {
            return Ok(None);
        }
        unread.push(mail.n("id"));
    }
    if caller.is_none() && (!includes_question || !has_answer) {
        return Ok(None);
    }
    if caller.is_none() && repeated(last, &unread) {
        return Ok(None);
    }
    let fenced = q["handle"].is_string()
        && (q["handle"] != leader["address"]
            || q["incarnation"]
                != store::hash(&format!(
                    "worker-incarnation/{}:{}",
                    leader.s("id"),
                    leader.s("token")
                )));
    let older_sender =
        caller.is_none() && fenced && first_from_creator && creator_live(db, last, &old)?;
    if fenced && !older_sender {
        return Ok(None);
    }
    Ok(Some(Plan {
        latest: last.n("id"),
        worker: q.s("worker").into(),
        leader: q.s("leader").into(),
        generation: q.n("generation"),
        run: q.n("run"),
        question,
        unread,
        cut: last["state"] == "running",
        older_sender,
    }))
}

// Worker inputs have a unique increasing sequence even when the clock
// rounds two deliveries to the same millisecond.
fn repeated(d: &V, unread: &[i64]) -> bool {
    d["state"] == "reported"
        && d["follow_up_of"].is_number()
        && d["opener"].is_number()
        && unread.iter().all(|id| *id <= d.n("opener"))
}

#[test]
fn never_repeat_a_reported_batch_or_an_ambiguous_launch() {
    let mut d = json!({"state":"reported","follow_up_of":1,"opener":8});
    assert!(repeated(&d, &[5, 7]));
    assert!(!repeated(&d, &[5, 9]));
    d = json!({"state":"running","follow_up_of":2,"item_state":"working","opener_delivery":"queued"});
    let mut facts = json!({"reused":true,"admission":{"state":"starting"},"answerEpoch":"old","answerAllocated":1});
    assert!(!unplaced(&d, &facts, &V::Null, Some("new"), None));
    facts["answerAllocated"] = json!(0);
    assert!(unplaced(&d, &facts, &V::Null, Some("new"), None));
    d = json!({"state":"failed","follow_up_of":2,"ended":42,"process_failed":1,
        "exit_reason":"start_failed","item_state":"canceled","reason":workers::START_FAILED,
        "opener_delivery":"sent","attempted":45});
    let current = json!({"pid":1,"address":"new"});
    facts["answerMovedTo"] = json!(8);
    assert!(unplaced(&d, &facts, &current, None, Some(8)));
    assert!(!unplaced(&d, &facts, &current, None, Some(9)));
    assert!(!unplaced(&d, &facts, &current, None, None));
}

// All writes here run inside a single caller-owned transaction. The normal
// worker launcher rechecks the permission ceiling and original workspace.
pub(super) fn start(
    db: &Store,
    plan: &Plan,
    p: Option<&V>,
    fx: &mut Effects,
) -> Result<(i64, i64)> {
    let worker = db.chat(&plan.worker)?;
    let from = db.chat(if plan.older_sender {
        worker.s("parent")
    } else {
        &plan.leader
    })?;
    if p.is_none()
        && !plan.older_sender
        && db.has(
            "SELECT 1 FROM messages WHERE chat=? AND delivery='running'",
            params![from["id"]],
        )?
    {
        worker_cli::automatic_message(db, &from)?;
    }
    if plan.cut {
        ensure!(
            db.exec(
                "UPDATE dispatches SET state='failed',ended=?1,process_failed=1,
              failure_count=failure_count+1,exit_reason='start_failed',release_at=NULL
            WHERE id=?2 AND state='running' AND ended IS NULL AND ready IS NULL
              AND NOT EXISTS(SELECT 1 FROM chats c WHERE c.id=dispatches.worker
                AND (c.token IS NOT NULL OR c.address IS NOT NULL OR c.pid>0))",
                params![now(), plan.latest]
            )? == 1,
            "consumer_fenced"
        );
        ensure!(
            db.exec(
                "UPDATE items SET state='canceled',reason=?,revision=revision+1,updated=?
            WHERE id=? AND state='working'",
                params![workers::START_FAILED, now(), worker["item"]]
            )? == 1,
            "consumer_fenced"
        );
        db.exec("UPDATE messages SET delivery='failed',finished=?,error=?
            WHERE id=(SELECT message FROM worker_inputs WHERE dispatch=?) AND role='owner' AND delivery='queued'",
            params![now(),workers::START_FAILED,plan.latest])?;
    }
    // Hold the exact unconsumed rows while admitting the continuation.
    // The original answer IDs and the old worker_questions row stay intact.
    for id in &plan.unread {
        ensure!(
            db.exec(
                "UPDATE messages SET delivery='saved' WHERE id=? AND chat=? AND mail_dispatch=?
            AND delivery IN ('queued','saved','failed') AND consumed=0",
                params![id, plan.worker, plan.latest]
            )? == 1,
            "consumer_fenced"
        );
    }
    let mut request = json!({"subject":"新しい連絡","body":"未読の連絡が順に届きます。それぞれ確認して対応してください。"});
    if let Some(p) = p {
        request["_mailActor"] = p["_mailActor"].clone();
        if plan.unread.is_empty() {
            request["subject"] = json!("Re: Question");
            request["body"] = p["body"].clone();
        }
    }
    let (next, id) = routing::answer_dispatch(db, &from, &request, plan, fx)?;
    ensure!(db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,
        '$.answerQuestion',?1,'$.answerAllocated',?6,'$.answerEpoch',(SELECT json_extract(value,'$.generation') FROM settings
            WHERE name='resume.settled' AND json_valid(value)))
        WHERE id=?2 AND worker=?3 AND follow_up_of=?4 AND worktree=?5
          AND json_extract(start_facts,'$.boundProject') IS
              (SELECT json_extract(start_facts,'$.boundProject') FROM dispatches WHERE id=?4)",
        params![plan.question,next,plan.worker,plan.latest,worker["cwd"],
            worker["token"].is_string() || worker["address"].is_string() || worker.n("pid")>0])?==1,"consumer_fenced");
    if !plan.unread.is_empty() {
        // The brief is consumed first, then each original mail exactly once.
        db.exec("UPDATE messages SET queue_pos=0 WHERE id=?", [id])?;
        db.exec(
            "UPDATE dispatches SET start_facts=json_set(start_facts,'$.answerMovedTo',?)
            WHERE id=? AND state='failed'",
            params![next, plan.latest],
        )?;
        for old in &plan.unread {
            ensure!(db.exec("UPDATE messages SET mail_dispatch=?1,mailbox='dispatch:'||?1,delivery='queued',
                 purpose=CASE WHEN purpose='worker' THEN 'reply' ELSE purpose END,
                 item=(SELECT item FROM dispatches WHERE id=?1),error='',finished=NULL
                 WHERE id=?2 AND mail_dispatch=?3 AND consumed=0 AND delivery='saved'",
                 params![next,old,plan.latest])?==1,"consumer_fenced");
        }
    }
    Ok((next, id))
}

// No provider is launched by this notice. The coordinator can find it
// both in the transcript and on the next check of the same Run mailbox.
fn hold(db: &Store, candidate: &V, reason: &str) -> Result<()> {
    let did = candidate.n("id");
    if candidate["state"] == "running" {
        // Startup may already have released the old token. If the launch
        // could have reached hc, a queued wake must not start a second one.
        if db.exec(
            "UPDATE dispatches SET start_issue='unconfirmed',
                start_facts=json_set(start_facts,'$.launchUnknown',1,'$.unknown',1)
              WHERE id=? AND state='running' AND ready IS NULL AND ended IS NULL
                AND NOT EXISTS(SELECT 1 FROM chats c WHERE c.id=dispatches.worker AND
                    (c.token IS NOT NULL OR c.address IS NOT NULL OR c.pid>0))
                AND json_extract(start_facts,'$.closing') IS NULL
                AND json_extract(start_facts,'$.launchUnknown') IS NULL",
            [did],
        )? == 1
        {
            workers::mark_unconfirmed(db, did)?;
        }
    } else {
        // Keep the finished dispatch idle. A later answer
        // may take this same unread mail through normal admission.
        db.exec(
            "UPDATE messages SET delivery='saved'
            WHERE chat=?1 AND mail_dispatch=?2 AND mailbox='dispatch:'||?2 AND mail_run=?3
              AND delivery='queued' AND consumed=0 AND (
                (role='answer' AND reply_to IN (SELECT message FROM worker_questions
                    WHERE generation IS NOT NULL AND first_answer<=messages.id))
                OR (role='peer' AND mail_type='status' AND source=?4 AND mail_sender_dispatch=?5))",
            params![
                candidate["worker"],
                did,
                candidate["run"],
                candidate["parent"],
                candidate["creator"]
            ],
        )?;
    }
    if db.exec(
        "UPDATE dispatches SET start_facts=json_set(start_facts,'$.answerNotice',?1)
        WHERE id=?2 AND json_extract(start_facts,'$.answerNotice') IS NOT ?1",
        params![candidate["batch"], did],
    )? == 0
    {
        return Ok(());
    }
    let message = format!("Worker（dispatch:{did}）の未読回答を保存しました。{reason}");
    let mid = db.add(
        candidate.s("leader"),
        "notice",
        &message,
        false,
        &json!({"purpose":"worker-mail-held","source":candidate["worker"]}),
    )?;
    db.exec(
        "UPDATE messages SET mail_type='status',mail_subject='未読の回答を保留しました',
            mailbox='run:'||?1,mail_run=?1,mail_dispatch=?2 WHERE id=?3",
        params![candidate["run"], did, mid],
    )?;
    Ok(())
}

// The caller already holds the writer. Roll back just one failed admission,
// preserving both the coordinator change and every unread message.
pub(crate) fn restore(
    db: &Store,
    run: Option<i64>,
    worker: Option<&str>,
    epoch: Option<&str>,
    fx: &mut Effects,
) -> Result<()> {
    let candidates=db.rows("SELECT d.id,d.state,d.worker,d.parent,r.id AS run,r.chat AS leader,
              min(m.reply_to) AS question,max(m.id) AS batch,
              json_extract(d.start_facts,'$.creatorDispatchId') AS creator
          FROM messages m JOIN worker_questions q ON q.message=m.reply_to AND q.first_answer<=m.id
          JOIN messages orig ON orig.id=q.message AND orig.mailbox='run:'||m.mail_run
            AND orig.source=m.chat AND orig.mail_dispatch=q.dispatch AND orig.outcome='answered'
          JOIN dispatches d ON d.id=m.mail_dispatch AND d.worker=m.chat
          JOIN items i ON i.id=d.item AND i.run=m.mail_run
          JOIN chats c ON c.id=m.chat AND c.item=d.item AND c.kind='worker' AND c.closed=0
          JOIN runs r ON r.id=m.mail_run AND r.state IN ('draft','active')
          JOIN chats leader ON leader.id=r.chat AND c.bot=leader.bot AND leader.closed=0
            AND leader.kind IN ('chat','home') AND leader.room IS NULL
          WHERE m.consumed=0 AND m.role='answer' AND q.generation IS NOT NULL
            AND m.mailbox='dispatch:'||d.id AND m.mail_thread=CAST(orig.id AS TEXT)
            AND (m.delivery IN ('saved','queued') OR (m.delivery='failed' AND m.purpose='worker'))
            AND json_extract(d.start_facts,'$.directStart')=1
            AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id)
            AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=d.id)
            AND NOT EXISTS(SELECT 1 FROM messages WHERE chat=c.id AND delivery='running')
            AND NOT EXISTS(SELECT 1 FROM mail_waiters w WHERE w.chat=c.id
                 AND (w.question=q.message OR w.dispatch=d.id) AND w.expires>?4)
            AND (?1 IS NULL OR m.mail_run=?1) AND (?2 IS NULL OR m.chat=?2)
            AND ((d.state='reported' AND i.state='done' AND d.explicit_message IS NOT NULL
                   AND json_extract(d.report_data,'$.outcome')='succeeded') OR
                 (d.state='failed' AND d.exit_reason='start_failed' AND d.follow_up_of IS NOT NULL) OR
                 (?3 IS NOT NULL AND d.state='running' AND d.ready IS NULL AND d.follow_up_of IS NOT NULL
                   AND json_extract(d.start_facts,'$.answerEpoch')<>?3
                   AND json_extract(d.start_facts,'$.answerQuestion') IS NOT NULL))
          GROUP BY d.id ORDER BY question",params![run,worker,epoch,now()])?;
    for candidate in candidates {
        let Some(plan) = select(db, candidate.n("question"), None, epoch)? else {
            let reason = if candidate["state"] == "running" {
                "再起動前の起動状態を確認できないため、自動で再送しません。"
            } else {
                "新しい連絡か担当の確認が必要なため、自動で再送しません。"
            };
            hold(db, &candidate, reason)?;
            continue;
        };
        db.conn.execute_batch("SAVEPOINT continue_answer")?;
        let mut accepted = Effects::default();
        match start(db, &plan, None, &mut accepted) {
            Ok(_) => {
                db.conn.execute_batch("RELEASE continue_answer")?;
                if !fx.wake.contains(&plan.worker) {
                    fx.wake.append(&mut accepted.wake);
                }
            }
            Err(error) => {
                db.conn
                    .execute_batch("ROLLBACK TO continue_answer; RELEASE continue_answer")?;
                eprintln!("Worker の未読の回答は保留中です。{error}");
                hold(
                    db,
                    &candidate,
                    "作業を再開できませんでした。担当と作業先を確認してください。",
                )?;
            }
        }
    }
    Ok(())
}
