//! The worker's terminal is temporary. Its chat, reports and worktree persist.
use super::*;
mod output;
pub(crate) use output::redact;
mod paging;

pub const GRACE_MS: i64 = 120_000;
pub fn result(db: &Store, p: &V) -> Result<V> {
    db.one(
        "SELECT * FROM dispatches WHERE id=? AND worker=? AND settled=?",
        params![p["id"], p["worker"], p["settled"]],
    )
}
// Revoke the assignment without destroying its workspace or the owner's terminal.
fn abandon(db: &Store, d: &V, c: &V, fx: &mut Effects) -> Result<()> {
    let id = c.s("id");
    let item = d.n("item");
    ensure!(
        c["kind"] == "worker"
            && c["item"] == d["item"]
            && matches!(d.s("state"), "running" | "waiting" | "quota"),
        "この委任は終了しています"
    );
    mail::delivery::hand_back(db, id, false, fx)?;
    let pending = db.rows(
        "SELECT * FROM messages WHERE chat=? AND delivery IN ('running','queued','held')",
        [id],
    )?;
    db.exec("UPDATE messages SET delivery='canceled',error='委任を解除しました',finished=? WHERE chat=? AND delivery IN ('running','queued','held')", params![now(), id])?;
    db.exec("DELETE FROM streams WHERE chat=?", [id])?;
    db.exec(
        "UPDATE approvals SET state='expired' WHERE chat=? AND state='open'",
        [id],
    )?;
    db.exec("UPDATE questions SET canceled=1 WHERE origin=? AND item=? AND canceled=0 AND answer IS NULL", params![id, item])?;
    db.exec("UPDATE dispatches SET state='abandoned',summary='委任を解除しました',settled=settled+1,acknowledged=0,kept=1,release_at=NULL,ended=? WHERE id=?", params![now(), d["id"]])?;
    db.exec("UPDATE chats SET kind='chat',parent=NULL,item=NULL,stopped=(SELECT coalesce(max(id),0) FROM messages) WHERE id=?", [id])?;
    for msg in pending {
        if msg["role"] == "peer" {
            rooms::answer(db, c, &msg, "委任が解除されました", true, fx)?;
        }
    }
    // Do not reassign work held by a sibling, the owner or an unrelated conversation.
    let reason = format!("{} への委任を解除しました", c.s("title"));
    db.exec("UPDATE items SET state=CASE WHEN EXISTS(SELECT 1 FROM dispatches WHERE item=?1 AND state IN ('running','waiting') AND worker IS NOT NULL) THEN 'working' ELSE 'waiting' END,reason=?2,revision=revision+1,updated=?3,checked=0 WHERE id=?1 AND chat=?4 AND personal=0 AND state IN ('working','needs_you','waiting') AND NOT EXISTS(SELECT 1 FROM questions WHERE item=?1 AND canceled=0 AND answer IS NULL)",params![item,reason,now(),d["parent"]])?;
    db.exec(
        "INSERT INTO events(item,actor,kind,body,created) VALUES(?,'owner','note',?,?)",
        params![item, reason, now()],
    )?;
    Ok(())
}
fn clear(db: &Store, c: &V) -> Result<bool> {
    let id = c.s("id");
    Ok(db.exec(
        "UPDATE chats SET token=NULL,pid=NULL,address=NULL WHERE id=?1 AND kind='worker' AND token=?2
        AND NOT EXISTS(SELECT 1 FROM messages WHERE chat=?1 AND delivery IN ('running','queued','held'))
        AND NOT EXISTS(SELECT 1 FROM questions WHERE origin=?1 AND answer IS NULL AND canceled=0)
        AND NOT EXISTS(SELECT 1 FROM approvals WHERE chat=?1 AND state='open')
        AND NOT EXISTS(SELECT 1 FROM messages WHERE source=?1 AND role='peer' AND purpose!='mention' AND outcome='' AND delivery IN ('queued','running','sent'))",
        params![id, c["token"]],
    )? == 1)
}
pub fn change(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    if op == "worker.abandon" && p["worker"].is_null() {
        return abandon_context(db, p);
    }
    let d = result(db, p)?;
    let c = db.chat(d.s("worker"))?;
    let id = d.n("id");
    match op {
        "worker.abandon" => {
            if d["ended"].is_number() {
                return Ok(json!({"alreadySettled":true,"stale":d["state"]!="abandoned"}));
            }
            abandon(db, &d, &c, fx)?;
            return Ok(json!({"abandoned":true,"alreadySettled":false}));
        }
        "worker.ack" => {
            ensure!(d["ended"].is_number(), "実行中の報告です");
            db.exec(
                "UPDATE dispatches SET acknowledged=? WHERE id=?",
                params![p.yes("ack"), id],
            )?;
        }
        "worker.keep" => {
            let keep = p.yes("keep");
            ensure!(
                !c.yes("closed") && c["kind"] == "worker",
                "開いている Worker を指定してください"
            );
            db.exec(
                "UPDATE dispatches SET kept=?,release_at=? WHERE id=?",
                params![
                    keep,
                    if !keep
                        && workers::auto_release(db)?
                        && d["ended"].is_number()
                        && c["address"].is_string()
                    {
                        Some(now() + GRACE_MS)
                    } else {
                        None
                    },
                    id
                ],
            )?;
            if !keep && workers::auto_release(db)? && c["address"].is_string() && !c.yes("stopped")
            {
                fx.wake.push(c.s("id").into());
            }
            return auto_close(db, p);
        }
        "worker.release" => {
            ensure!(d["ended"].is_number(), "実行中の Worker は解放できません");
            if c["address"].is_null() && c["token"].is_null() && !db.has("SELECT 1 FROM messages WHERE chat=? AND delivery IN ('queued','held','running')",[c.s("id")])?{
                // Stopping a retained worker already closed its terminal. An
                // explicit release may relinquish that hold, never a new process.
                let released=d.yes("kept")&&matches!(d.s("state"),"stopped"|"canceled")&&
                    db.exec("UPDATE dispatches SET kept=0,release_at=NULL WHERE id=? AND kept=1 AND ended IS NOT NULL",[id])?==1;
                ensure!(!d.yes("kept")||released,"端末の保持を解除してください");
                return Ok(json!({"released":true,"alreadyReleased":!released,"processAction":"none"}));
            }
            ensure!(!d.yes("kept"), "端末の保持を解除してください");
            ensure!(clear(db, &c)?, "進行中の仕事や返信待ちがあります");
            db.exec("UPDATE dispatches SET release_at=NULL WHERE id=?", [id])?;
            let live = c["address"].is_string();
            fx.stop.push(c);
            return Ok(
                json!({"released":true,"alreadyReleased":false,"processAction":if live {"closed_agent_terminal"}else{"none"}}),
            );
        }
        _ => bail!("Worker の操作が不正です"),
    }
    Ok(json!({}))
}
pub fn deadline(db: &Store, id: &str) -> Result<Option<i64>> {
    if !workers::auto_release(db)? {
        return Ok(None);
    }
    Ok(db.rows("SELECT release_at FROM dispatches WHERE worker=? AND kept=0 AND release_at IS NOT NULL AND ended IS NOT NULL", [id])?.first().and_then(|row| row["release_at"].as_i64()))
}
pub fn expire(db: &Store, id: &str, token: &str) -> Result<bool> {
    let expired = db.tx(true, || {
        if !deadline(db, id)?.is_some_and(|at| at <= now()) {
            return Ok(false);
        }
        let c = db.chat(id)?;
        if c["token"] != token {
            return Ok(false);
        }
        let released = clear(db, &c)?;
        db.exec(
            "UPDATE dispatches SET release_at=? WHERE worker=?",
            params![
                if released {
                    None
                } else {
                    Some(now() + GRACE_MS)
                },
                id
            ],
        )?;
        Ok(released)
    })?;
    if expired {
        db.signal()?;
    }
    Ok(expired)
}

// A plan can be dispatched directly to a chat without creating a worker terminal.
// Withdraw only that assignment, including its pending approval and queued questions.
fn abandon_context(db: &Store, p: &V) -> Result<V> {
    let d=db.one("SELECT * FROM dispatches WHERE id=? AND worker IS NULL AND settled=? AND origin IS NOT NULL",params![p["id"],p["settled"]])?;
    if d["ended"].is_number() {
        return Ok(json!({"alreadySettled":true,"stale":d["state"]!="abandoned"}));
    }
    ensure!(
        d["ended"].is_null() && d["state"] == "running",
        "この仕事はすでに終了しています"
    );
    let id = d.n("item");
    ensure!(
        !db.has(
            "SELECT 1 FROM dispatches WHERE item=? AND worker IS NOT NULL AND ended IS NULL",
            [id]
        )?,
        "先に担当の Worker を確認してください"
    );
    let msg = d.n("origin");
    let reason = "計画の委任を解除しました";
    db.exec("UPDATE messages SET delivery='canceled',outcome='stopped',finished=?,error=? WHERE (root=? OR id=?) AND delivery IN ('queued','held','running')",params![now(),reason,msg,msg])?;
    db.exec("UPDATE approvals SET state='expired' WHERE state='open' AND message IN (SELECT id FROM messages WHERE root=?)",[msg])?;
    db.exec(
        "DELETE FROM streams WHERE message IN (SELECT id FROM messages WHERE root=?)",
        [msg],
    )?;
    db.exec(
        "UPDATE questions SET canceled=1 WHERE origin=? AND item=? AND answer IS NULL",
        params![d["parent"], id],
    )?;
    db.exec(
        "UPDATE requests SET state='canceled' WHERE item=? AND state='open'",
        [id],
    )?;
    db.exec(
        "UPDATE dispatches SET state='abandoned',summary=?,ended=? WHERE id=?",
        params![reason, now(), d["id"]],
    )?;
    db.exec("UPDATE items SET state='waiting',reason=?,revision=revision+1,updated=?,checked=? WHERE id=? AND chat=? AND state IN ('working','needs_you','waiting')",params![reason,now(),now(),id,d["parent"]])?;
    db.exec(
        "INSERT INTO events(item,actor,kind,body,created) VALUES(?,'owner','note',?,?)",
        params![id, reason, now()],
    )?;
    Ok(json!({"abandoned":true,"item":id}))
}

pub fn auto_close(db: &Store, p: &V) -> Result<V> {
    let mut row=db.rows("SELECT d.kept AS keepOpen,d.release_at AS autoCloseAt,d.ended AS endedAt,c.address FROM dispatches d JOIN chats c ON c.id=d.worker WHERE d.id=? AND c.id=? AND c.closed=0 AND c.address IS NOT NULL",params![p["id"],p["worker"]])?.pop();
    let worker = row.is_some();
    if worker && !workers::auto_release(db)? {
        row = None;
    }
    if let Some(view) = row.as_mut() {
        view["kept"] = json!(view.yes("keepOpen"));
        if !view.yes("kept") {
            view["closesAt"] = json!(
                view["autoCloseAt"]
                    .as_i64()
                    .map(response::iso)
                    .transpose()?
            );
        }
    }
    Ok(json!({"autoClose":row,"worker":worker}))
}
// Capture the terminal outcome, not a mutable counter. The same report must
// give identical keys in the dock, its detail and a later acknowledgment.
pub(super) fn settlement(d: &V) -> Result<V> {
    let Some(ended) = d["ended"].as_i64() else {
        return Ok(V::Null);
    };
    let report: V = serde_json::from_str(d.s("report_data")).unwrap_or_default();
    if let Some(mid) = report["messageId"].as_i64() {
        return Ok(json!(format!("worker_report:{mid}")));
    }
    let state = worker_state(d);
    if matches!(state, "failed" | "stopped" | "abandoned") {
        return Ok(json!(format!("{state}:{}", response::iso(ended)?)));
    }
    Ok(V::Null)
}
pub fn snapshot(db: &Store, p: &V) -> Result<V> {
    let source = p.field("chat", 128)?;
    let revision = db
        .one("SELECT value FROM dock_revision WHERE id=1", [])?
        .n("value");
    let mut identities = vec![];
    let mut rows=db.rows("SELECT d.*,EXISTS(SELECT 1 FROM worker_rest w WHERE w.dispatch=d.id) AS idle,c.title,c.agent,c.model,c.closed,c.address,t.title AS taskTitle,t.display_name AS displayName,(SELECT id FROM messages m WHERE m.chat=d.parent AND m.source=d.worker AND m.role='report' AND m.item=d.item AND m.created>=d.created ORDER BY id DESC LIMIT 1) AS resultId,d.created AS startedAt,coalesce(d.ended,d.progress_updated,d.created) AS changedAt,d.progress_note AS progressNote,d.release_at AS autoCloseAt FROM dispatches d JOIN chats c ON c.id=d.worker JOIN items t ON t.id=d.item WHERE d.parent=?1 AND (?2 OR (d.acknowledged=0 AND d.state<>'stopped' AND d.exit_reason IS NOT 'operator_close')) ORDER BY d.ended IS NULL DESC,changedAt DESC,d.id DESC",params![source,p.yes("all")])?;
    let mut expiry = None;
    let enabled = workers::auto_release(db)?;
    for r in &mut rows {
        if !enabled {
            r["autoCloseAt"] = V::Null;
            r["release_at"] = V::Null;
        }
        let id = r.n("id").to_string();
        r["dispatchId"] = json!(id);
        r["identity"] = json!(json!(["local", source, "worker", id]).to_string());
        if let Ok(report) = serde_json::from_str::<V>(r.s("report_data"))
            && report["messageId"].is_number()
        {
            r["resultId"] = report["messageId"].clone();
        }
        r["settlement"] = settlement(r)?;
        if r["release_at"].is_number() {
            expiry = Some(expiry.unwrap_or(i64::MAX).min(r.n("release_at")));
        }
        let state = dock_state(r);
        identities.push(json!({"id":r["identity"],"hasModel":!r.s("model").is_empty(),"dispatchId":id,"state":state,"changedAt":r["changedAt"],"settlement":if r["ended"].is_null(){V::Null}else{r["settlement"].clone()},"ownerActionsAvailable":true}));
    }
    if p.yes("seed") && rows.is_empty() {
        return Ok(
            json!({"revision":0,"expired":false,"identities":[],"rows":[],"anchor":null,"dispatches":[]}),
        );
    }
    let center = identities
        .iter()
        .position(|v| v["id"] == p["anchor"] || v["dispatchId"] == p["anchor"])
        .unwrap_or(0);
    let start = center.saturating_sub(match p.s("direction") {
        "after" => 0,
        "before" => 49,
        _ => 10,
    });
    let data = if p["includeRows"] == false {
        &rows[..0]
    } else {
        &rows[start..rows.len().min(start + 50)]
    };
    let projected = data.iter().map(entry).collect::<Vec<_>>();
    let mut snapshot = json!({"dispatches":data,"rows":projected,"identities":identities,"anchor":identities.get(center).map(|e|&e["id"]),"currentOnly":p.yes("currentOnly"),"nextExpiry":expiry,"revision":revision,"expired":!p["revision"].is_null()&&revision!=p["revision"]});
    if expiry.is_none() {
        snapshot.as_object_mut().unwrap().remove("nextExpiry");
    }
    if !p.yes("currentOnly") {
        snapshot.as_object_mut().unwrap().remove("currentOnly");
    }
    if p.yes("currentOnly") {
        snapshot["elsewhere"]=json!(db.rows("SELECT d.parent AS sessionId,d.parent AS source,count(*) AS running,count(*) AS count FROM dispatches d JOIN chats c ON c.id=d.parent WHERE c.bot=(SELECT bot FROM chats WHERE id=?1) AND d.parent!=?1 AND d.worker IS NOT NULL AND d.acknowledged=0 AND d.state<>'stopped' AND d.exit_reason IS NOT 'operator_close' GROUP BY d.parent",[source])?);
    }
    snapshot["hostNow"] = json!(now());
    Ok(snapshot)
}
const FLEET:&str="SELECT coalesce(c.id,d.recipient) AS id,c.bot,c.title,c.item,c.agent,c.model,c.agent_effort AS effort,d.parent,c.cwd,c.address,c.closed,c.created,d.created AS dispatched,i.run,d.id AS dispatchId,d.item AS taskId,d.state,d.settled,d.kept,d.release_at AS autoReleaseAt,d.progress_note AS progressNote,
 CASE WHEN d.worker IS NULL THEN CASE WHEN d.recipient IS NOT NULL THEN 'retained' END WHEN c.closed=1 OR d.ended IS NOT NULL AND c.address IS NULL THEN 'released' WHEN d.kept=1 OR d.state IN ('stopped','canceled','abandoned') THEN 'retained' WHEN d.ended IS NOT NULL THEN 'reclaimable' ELSE 'active' END AS terminalState
 FROM dispatches d LEFT JOIN chats c ON d.worker=c.id JOIN items i ON i.id=d.item";
pub fn list(db: &Store, p: &V) -> Result<V> {
    paging::list(db, p)
}
pub fn read(db: &Store, p: &V, output: bool) -> Result<V> {
    let id = p.field("worker", 128)?;
    let mut row = db.one(
        &format!("{FLEET} WHERE c.id=?1 AND (?2 IS NULL OR d.id=?2)"),
        params![id, p["dispatch"]],
    )?;
    let details = db.one(
        "SELECT last_heartbeat,report_data FROM dispatches WHERE id=?",
        [row.n("dispatchId")],
    )?;
    row["lastHeartbeatAt"] = details["last_heartbeat"].clone();
    row["report"] = serde_json::from_str(details.s("report_data")).unwrap_or(V::Null);
    let source = p.s("source");
    ensure!(
        matches!(source, "" | "transcript" | "auto" | "terminal"),
        "出力の種類を確認してください"
    );
    let take = p["limit"].as_i64().unwrap_or(50).clamp(1, 200);
    let before = p["before"].as_i64().unwrap_or(i64::MAX);
    let mut messages = if output {
        Vec::new()
    } else {
        db.rows(
            "SELECT * FROM messages WHERE chat=? AND id<? ORDER BY id DESC LIMIT ?",
            params![id, before, take + 1],
        )?
    };
    let more = messages.len() > take as usize;
    messages.truncate(take as usize);
    let next = messages.last().filter(|_| more).map(|m| m["id"].clone());
    let mut data = json!({"worker":row,"setup":setup::receipt(db,id)?,"projection":row,"messages":messages,"next":next,"cursor":next,"hasMore":more,"dispatches":db.rows("SELECT * FROM dispatches WHERE worker=? ORDER BY id",[id])?,"stream":db.rows("SELECT * FROM streams WHERE chat=?",[id])?.pop()});
    if output {
        output::read(db, p, &mut data, &row)?;
        row.as_object_mut().unwrap().remove("dispatchId");
    } else {
        data["source"] = json!("transcript");
    }
    data.as_object_mut()
        .unwrap()
        .append(row.as_object_mut().unwrap());
    Ok(data)
}
pub fn stop_tree(db: &Store, id: &str, fx: &mut Effects) -> Result<()> {
    let tree=db.rows("WITH RECURSIVE branch(id) AS (SELECT ?1 UNION SELECT c.id FROM chats c JOIN branch b ON c.parent=b.id WHERE c.kind='worker' AND c.closed=0) SELECT b.id FROM branch b LEFT JOIN dispatches d ON d.worker=b.id GROUP BY b.id ORDER BY coalesce(max(d.depth),0) DESC",[id])?;
    for row in tree {
        rooms::change(db, "stop", &json!({"chat":row["id"]}), fx)?;
    }
    Ok(())
}

pub(super) fn worker_state(d: &V) -> &str {
    match d.s("state") {
        "waiting" | "running" if d["start_issue"] == "unconfirmed" => "start_unknown",
        "running" if d["deadline"].is_number() && d["ready"].is_null() => "starting",
        "running" | "waiting" | "quota" if d["ended"].is_null() => "ready",
        "reported" | "done" => "succeeded",
        "quota" => "failed",
        "canceled" => "stopped",
        x => x,
    }
}
fn dock_state(d: &V) -> &str {
    match d.s("state") {
        "running" if d["start_issue"] == "unconfirmed" => "needs-you",
        "waiting" | "quota" => "needs-you",
        "running" if d["deadline"].is_number() && d["ready"].is_null() => "starting",
        "running" if d.yes("idle") => "idle",
        "running" if d["address"].is_null() => "starting",
        "reported" | "done" => "saving",
        "canceled" | "stopped" => "idle",
        "abandoned" => "unexpected",
        "running" | "failed" | "stopping" => d.s("state"),
        _ => "unavailable",
    }
}
fn entry(d: &V) -> V {
    let mut row = d.clone();
    row["id"] = d["identity"].clone();
    row["kind"] = json!("worker");
    row["source"] = d["parent"].clone();
    row["name"] = d["displayName"]
        .as_str()
        .map_or_else(|| d["title"].clone(), |s| json!(s));
    row["title"] = d["taskTitle"].clone();
    row["state"] = json!(dock_state(d));
    row["reason"] = if matches!(d.s("state"), "failed" | "quota" | "abandoned") {
        d["summary"].clone()
    } else {
        V::Null
    };
    if d["ended"].is_null() {
        row["settlement"] = V::Null;
    }
    row["resultId"] = json!(d["resultId"].as_i64().map(|v| v.to_string()));
    if d.s("progressNote").is_empty() || !d["ended"].is_null() {
        row.as_object_mut().unwrap().remove("progressNote");
    } else if d["progress_updated"].is_number() {
        row["progressUpdatedAt"] = d["progress_updated"].clone();
    }
    if let Some(a) = d["address"].as_str() {
        row["paneKey"] = json!(a);
    }
    row["stoppable"] = json!(d["ended"].is_null());
    row["ownerActionsAvailable"] = json!(true);
    row
}

pub(super) fn report(db: &Store, p: &V, mut d: V) -> Result<V> {
    let report: V = serde_json::from_str(d.s("report_data")).unwrap_or_default();
    let text = report["body"]
        .as_str()
        .or_else(|| d["summary"].as_str())
        .unwrap_or("");
    let stopped = matches!(d.s("state"), "stopped" | "canceled");
    if d["ended"].is_null() || text.is_empty() && !stopped {
        return Ok(V::Null);
    }
    let outcome = if let Some(s @ ("succeeded" | "failed")) = report["outcome"].as_str() {
        s
    } else {
        match d.s("state") {
            "reported" | "done" => "succeeded",
            "failed" | "quota" => "failed",
            "abandoned" => "unexpected",
            _ if stopped => "stopped",
            _ => return Ok(V::Null),
        }
    };
    let item=db.one("SELECT t.title,coalesce(t.display_name,c.title,c.agent,'Worker') AS name FROM items t JOIN chats c ON c.id=? WHERE t.id=?",params![p["worker"],d["item"]])?;
    let msg=report["messageId"].as_i64().or_else(||db.rows("SELECT id FROM messages WHERE chat=? AND source=? AND item=? AND role='report' AND created>=? ORDER BY id DESC LIMIT 1",params![d["parent"],d["worker"],d["item"],d["created"]]).ok()?.first()?.get("id")?.as_i64());
    let body = if stopped {
        String::new()
    } else {
        text.to_owned()
    };
    d["dispatchId"] = json!(d.n("id").to_string());
    d["settlement"] = settlement(&d)?;
    if d["settlement"].is_null()
        && let Some(id) = msg
    {
        d["settlement"] = json!(format!("worker_report:{id}"));
    }
    d["id"] = json!(
        msg.map(|id| id.to_string())
            .unwrap_or_else(|| format!("settlement:{}", d.s("settlement")))
    );
    d["name"] = item["name"].clone();
    d["title"] = item["title"].clone();
    d["outcome"] = json!(outcome);
    d["body"] = json!(body);
    d["at"] = d["ended"].clone();
    d["report"] = json!(msg.is_some() || outcome == "succeeded");
    d["acknowledged"] = json!(d.yes("acknowledged"));
    d["ownerActionsAvailable"] = json!(true);
    if d["worktree"].is_string() {
        d["workspaceId"] = d["worktree"].clone();
    }
    Ok(d)
}
