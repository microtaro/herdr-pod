//! A helper's authority comes from the dispatch being served, never a task's
//! parent field or two participants happening to share the same Run.
use super::*;
use std::collections::HashSet;
pub(super) mod placement;
mod base;
pub(crate) mod catalog;

fn number(value: &V) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

pub(crate) fn creator(db: &Store, caller: &V, p: &V) -> Result<V> {
    ensure!(p["on"].is_null() && p["onClient"].is_null() && p["terminal"].is_null(),
        "invalid_argument: 補助 Worker はこの実行先の新しい Agent で開始してください");
    let creator=db.rows("SELECT d.*,i.run,r.chat AS coordinator FROM dispatches d
        JOIN items i ON d.item=i.id JOIN runs r ON r.id=i.run
        JOIN chats c ON c.id=d.worker
        WHERE d.worker=?1 AND d.id=(SELECT max(id) FROM dispatches WHERE worker=?1)
        AND c.kind='worker' AND c.item=d.item AND c.parent=d.parent AND c.bot=i.bot
        AND c.closed=0 AND c.stopped=0 AND d.ended IS NULL AND d.state='running'
        AND d.start_issue IS NULL AND json_extract(d.start_facts,'$.closing') IS NULL
        AND r.state IN ('draft','active')
        AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=d.id)",
        params![caller["id"]])?.pop().context("consumer_fenced: 補助 Worker を開始できる担当がありません")?;
    ensure!(p["run"].is_null() || number(&p["run"])==creator["run"].as_i64(),
        "consumer_fenced: 自分の計画だけを指定してください");
    ensure!(creator.n("depth") < max_depth(db)?, "Worker の階層が上限に達しました");
    let mut current=caller.clone();
    let mut seen=HashSet::new();
    while current["kind"]=="worker" {
        ensure!(seen.insert(current.s("id").to_owned()), "consumer_fenced: 委任元が循環しています");
        current=db.chat(current.s("parent"))?;
    }
    ensure!(current["id"]==creator["coordinator"] && current["bot"]==caller["bot"],
        "consumer_fenced: この計画の調整役を確認してください");
    let task=if p["task"].is_null() {&p["item"]} else {&p["task"]};
    if !task.is_null() {
        ensure!(db.has("SELECT 1 FROM items i JOIN dispatches d ON d.item=i.id
            WHERE i.id=?1 AND i.run=?2 AND d.id=(SELECT max(id) FROM dispatches WHERE item=i.id)
            AND d.parent=?3 AND d.worker IS NOT NULL AND json_extract(d.start_facts,'$.creatorDispatchId')=?4",
            params![number(task),creator["run"],caller["id"],creator["id"]])?,
            "task_not_found: 最後に自分が派遣した補助 Worker の仕事を指定してください");
    }
    Ok(creator)
}

// The CLI has already verified the live hc session. Repeat the generation,
// assignment, turn, and delegation checks under the writer lock before launch.
pub(crate) fn automatic(db: &Store, caller: &V, p: &V) -> Result<V> {
    db.ready(caller)?;
    let d=creator(db,caller,p)?;
    let bot=db.bot(caller.s("bot"))?;
    ensure!(bot.yes("delegate") && !bot.yes("paused") && caller.n("pid")>0
        && !caller.s("token").is_empty() && d["ready"].is_number()
        && caller["cwd"]==d["worktree"]
        && provider::settings(caller,&bot,&V::Null)["permission"]!="read"
        && ["cwd","retryOf","origin","reuse","request"]
            .iter().all(|key| p[*key].is_null()),
        "consumer_fenced: 補助 Worker の委任許可と担当を確認してください");
    let turn=db.rows("SELECT m.id FROM messages m JOIN worker_inputs w ON w.message=m.id
        JOIN chats c ON c.id=m.chat WHERE c.id=? AND c.token=? AND c.pid=? AND w.dispatch=?
        AND m.delivery='running' AND m.purpose='worker' AND NOT EXISTS(
            SELECT 1 FROM messages other WHERE other.chat=c.id AND other.id<>m.id AND other.delivery='running')",
        params![caller["id"],caller["token"],caller["pid"],d["id"]])?
        .pop().context("consumer_fenced: 委任された処理中だけ補助 Worker を開始できます")?;
    let target=catalog::resolve(db,caller,&bot,&d,p)?;
    Ok(json!({"dispatch":d["id"],"message":turn["id"],"target":target,
        "generation":store::hash(&json!([caller["id"],caller["token"],caller["pid"],caller["address"]]).to_string())}))
}

fn predecessor(db:&Store,row:&V,previous:&V)->Result<Option<V>> {
    if !previous.is_i64() {return Ok(None);}
    Ok(db.rows("SELECT d.*,i.run FROM dispatches d JOIN items i ON d.item=i.id
        WHERE d.id=? AND d.worker=? AND i.run=? AND d.ended IS NOT NULL
        AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=d.id)",
        params![previous,row["worker"],row["run"]])?.pop())
}

fn facts(row:&V)->Result<V> {
    Ok(serde_json::from_str(row.s("start_facts"))?)
}

// Follow an explicit handover, never retry_of, a recycled pane name or the
// most recent task of the same worker. A cycle or missing owner proves nothing.
pub(crate) fn follow(db:&Store,creator:&V,target:&V)->Result<()> {
    let unavailable="task_not_found: この Worker が起動した補助 Worker を指定してください";
    ensure!(creator["run"].is_i64() && creator["run"]==target["run"]
        && creator["worker"]==target["parent"],"{unavailable}");
    let mut holder=target.clone();
    let mut seen=HashSet::new();
    while holder["follow_up_of"].is_i64() {
        ensure!(seen.insert(holder.n("id")),"{unavailable}");
        holder=predecessor(db,&holder,&holder["follow_up_of"])?.context(unavailable)?;
    }
    let owner=facts(&holder)?["creatorDispatchId"].as_i64().context(unavailable)?;
    let mut pending=vec![creator.clone()];
    let mut visited=HashSet::new();
    while let Some(row)=pending.pop() {
        if !visited.insert(row.n("id")) {continue;}
        if row.n("id")==owner {return Ok(());}
        for id in [&row["follow_up_of"],&facts(&row)?["previousCustodian"]] {
            if let Some(prior)=predecessor(db,&row,id)? {pending.push(prior);}
        }
    }
    bail!("{unavailable}")
}

// Only an acceptance on the same live process proves prior custody. Neither a
// matching path nor an hc handle proves that the same process still exists.
pub(crate) fn accept_custody(db:&Store,c:&V,d:&V)->Result<()> {
    if c.s("token").is_empty() || c.n("pid")<=0 || c.s("address").is_empty() {return Ok(());}
    let identity=store::hash(&json!([c["id"],c["token"],c["pid"],c["address"]]).to_string());
    let previous=db.rows("SELECT id FROM dispatches WHERE worker=?1
        AND id=(SELECT max(id) FROM dispatches WHERE worker=?1 AND id<?2) AND ended IS NOT NULL
        AND json_extract(start_facts,'$.incarnation')=?3
        AND NOT EXISTS(SELECT 1 FROM peer_receipts WHERE dispatch=dispatches.id)",
        params![c["id"],d["id"],identity])?.pop();
    db.exec("UPDATE dispatches SET start_facts=json_set(start_facts,'$.incarnation',?,
        '$.previousCustodian',CASE WHEN json_extract(start_facts,'$.reused') THEN ? END)
        WHERE id=? AND worker=? AND start_facts IS NOT NULL",
        params![identity,previous.map(|row|row.n("id")),d["id"],c["id"]])?;
    Ok(())
}
