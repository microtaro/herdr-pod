//! W282. A second answer is mail to the original worker, never a replacement
//! for an earlier result already returned by ask. Only a negotiated worker
//! receipt may reopen the reply route between two paired stores.
use super::*;
pub(crate) mod recovery;

pub(crate) const PROTOCOL:i64=2;

// These values refer to a question already observed by this sender. Keep the
// generation and last answer across retries so that a delayed A cannot follow B.
pub(crate) struct Relay {
    pub dispatch:i64,
    pub generation:i64,
    pub after:i64,
}

pub(crate) fn latest(db:&Store,q:&V)->Result<V> {
    let first=q["first_answer"].as_i64().context("最初の回答が見つかりません")?;
    db.one("SELECT a.id,a.body FROM messages a JOIN messages original ON original.id=?1
        AND original.role='answer' AND original.reply_to=?2 AND original.chat=a.chat
        WHERE a.role='answer' AND a.reply_to=?2 AND a.id>=?1 ORDER BY a.id DESC LIMIT 1",
        params![first,q["message"]]).context("最初の回答が見つかりません")
}

pub(crate) fn allowed(db:&Store,q:&V,generation:Option<i64>,closed:bool,relay:Option<&Relay>)->Result<bool> {
    let Some(current)=generation else {return Ok(false)};
    if !closed && !q["generation"].is_number() {return Ok(false);}
    let did=q.n("dispatch");
    if let Some(replay)=relay {
        ensure!(current==replay.generation && replay.dispatch==did,"consumer_fenced");
        if closed || latest(db,q)?.n("id")!=replay.after {return Ok(false);}
    }
    db.has("SELECT 1 FROM dispatches d JOIN chats c ON c.id=d.worker WHERE d.id=?1 AND c.item=d.item
        AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id) AND c.closed=0
        AND d.id=(SELECT max(id) FROM dispatches WHERE item=d.item) AND d.start_issue IS NULL
        AND NOT EXISTS(SELECT 1 FROM dispatches x WHERE x.retry_of=d.id OR x.follow_up_of=d.id)
        AND json_extract(d.start_facts,'$.closing') IS NULL
        AND ((?2=0 AND d.ended IS NULL AND d.state IN ('running','waiting'))
            OR (?3=0 AND d.state='reported' AND d.ended IS NOT NULL AND json_extract(d.report_data,'$.outcome')='succeeded'
                AND (?2=1 OR d.explicit_message IS NULL OR coalesce(json_extract(d.start_facts,'$.directStart'),0)=0)))
        AND CASE WHEN ?3=0 THEN NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=d.id)
            ELSE d.ready IS NOT NULL AND c.stopped<?4 AND EXISTS(
                SELECT 1 FROM peer_receipts r WHERE r.dispatch=d.id AND r.chat=d.parent
                AND json_extract(r.payload,'$.kind')='worker'
                AND json_type(r.payload,'$.answerProtocol')='integer'
                AND json_extract(r.payload,'$.answerProtocol')>=?5) END",
        params![did,closed,relay.is_some(),q["message"],PROTOCOL])
}

// Advertise only an existing question from the same live coordinator and
// dispatch. An older peer receives the original unanswered-question contract.
pub(crate) fn observed(db:&Store,did:i64)->Result<Option<V>> {
    let Some(q)=db.rows("SELECT q.*,m.body,r.generation AS current FROM worker_questions q
        JOIN messages m ON m.id=q.message JOIN dispatches d ON d.id=q.dispatch
        JOIN items i ON i.id=d.item JOIN runs r ON r.id=i.run AND r.chat=d.parent
        WHERE q.dispatch=? AND q.generation IS NOT NULL AND m.source=d.worker AND m.chat=d.parent
        AND m.mail_run=r.id AND m.mail_dispatch=d.id AND m.outcome='answered'
        ORDER BY q.message DESC LIMIT 1",[did])?.pop() else {return Ok(None)};
    let Ok(last)=latest(db,&q) else {return Ok(None)};
    let relay=Relay{dispatch:did,generation:q.n("current"),after:last.n("id")};
    if !allowed(db,&q,Some(relay.generation),false,Some(&relay))? {return Ok(None);}
    Ok(Some(json!({"message":q["message"],"body":q["body"],
        "generation":relay.generation,"afterAnswer":relay.after})))
}

// The earlier question remains attached to its original assignment. Only the
// delivery address follows the worker. Retries and unrelated reuse end the chain.
pub(crate) fn running_successor(db:&Store,asked:i64)->Result<Option<i64>> {
    let rows=db.rows("WITH RECURSIVE lineage(id,worker,parent,run) AS (
        SELECT d.id,d.worker,d.parent,i.run FROM dispatches d JOIN items i ON i.id=d.item
        WHERE d.id=?1 AND d.state='reported' AND d.ended IS NOT NULL
          AND json_extract(d.report_data,'$.outcome')='succeeded' AND i.run IS NOT NULL
          AND d.id=(SELECT max(id) FROM dispatches WHERE item=d.item)
          AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=d.id)
        UNION SELECT n.id,n.worker,n.parent,i.run FROM lineage l JOIN dispatches prior ON prior.id=l.id
          JOIN dispatches n ON n.follow_up_of=prior.id AND n.id>prior.id
          JOIN items i ON i.id=n.item AND i.run=l.run WHERE n.worker=l.worker
          AND prior.ended IS NOT NULL AND (
              (prior.state='reported' AND json_extract(prior.report_data,'$.outcome')='succeeded')
              OR (prior.state='failed' AND prior.ready IS NULL AND prior.exit_reason='start_failed'
                  AND json_extract(prior.start_facts,'$.answerMovedTo')=n.id))

          AND (n.parent=l.parent OR json_extract(n.start_facts,'$.answerQuestion') IS NOT NULL
               OR EXISTS(SELECT 1 FROM runs r JOIN run_bindings b ON b.run=r.id AND b.pane=r.chat
                   AND b.generation=r.generation WHERE r.id=l.run AND r.chat=n.parent))
          AND n.retry_of IS NULL AND n.id=(SELECT max(id) FROM dispatches WHERE item=n.item)
          AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=n.id)
    ) SELECT d.id FROM lineage l JOIN dispatches d ON d.id=l.id JOIN chats c ON c.id=l.worker
        WHERE d.id<>?1 AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id)
        AND d.state IN ('running','waiting') AND d.ended IS NULL AND d.start_issue IS NULL
        AND json_extract(d.start_facts,'$.closing') IS NULL
        AND c.item=d.item AND c.kind='worker' AND c.closed=0 AND c.parent=d.parent",
        [asked])?;
    Ok(rows.first().map(|row|row.n("id")))
}

// Return the prior dispatch on which to start a new assignment. A plain reply
// or a task completed by its coordinator cannot act as a worker's own report.
pub(crate) fn completed(db:&Store,q:&V,coordinator:&V,generation:i64)->Result<Option<i64>> {
    Ok(recovery::select(db,q.n("message"),Some((coordinator.s("id"),generation)),None)?
        .map(|plan|plan.latest))
}

// Reuse normal follow-up admission, including the frozen permission and
// workspace. The new assignment's one opener is also the unread reply.
pub(super) fn resume(db:&Store,c:&V,m:&V,p:&V,prior:i64,fx:&mut Effects)->Result<()> {
    let worker=db.chat(m.s("source"))?;
    ensure!(rooms::active(db,c,m.n("root"))? && rooms::active(db,&worker,m.n("root"))?,
        "dispatch_inactive");
    if p["_mailActor"].is_null() && db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running'",
        params![c["id"]])? {
        worker_cli::automatic_message(db,c)?;
    }
    let run=m["mail_run"].clone();
    let generation=db.one("SELECT generation FROM runs WHERE id=? AND chat=?",params![run,c["id"]])?;
    let plan=recovery::select(db,m.n("id"),Some((c.s("id"),generation.n("generation"))),None)?
        .context("consumer_fenced")?;
    ensure!(plan.latest==prior,"consumer_fenced");
    let (next,id)=recovery::start(db,&plan,Some(p),fx)?;
    if !plan.unread.is_empty() {
        let mut rerouted=m.clone();
        rerouted["mail_sender_dispatch"]=json!(next);
        return rooms::follow_up(db,c,&rerouted,p.s("body"),&mut Effects::default());
    }
    ensure!(db.exec("UPDATE messages SET role='answer',body=?1,mail_type='status',mail_subject='Re: Question',
        mail_thread=CAST(?2 AS TEXT),reply_to=?2,mailbox='dispatch:'||?3,mail_run=?4,
        mail_dispatch=?3,source=?5,root=?6,depth=?7
        WHERE id=?8 AND chat=?9 AND purpose='worker' AND role='owner' AND delivery='queued'
          AND EXISTS(SELECT 1 FROM worker_inputs WHERE message=?8 AND dispatch=?3)",
        params![p["body"],m["id"],next,run,c["id"],m["root"],m["depth"],id,worker["id"]])?==1,
        "consumer_fenced");
    reply::recorded(db,c,m,id)
}
