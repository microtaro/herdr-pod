// Last known state belongs to the initiating server. A list or show must work
// while the executing host is offline and cannot establish terminal liveness.
use super::*;

fn stamp(t: &V) -> Result<V> {
    Ok(if let Some(ms) = t.as_i64() {
        json!(response::iso(ms)?)
    } else {
        V::Null
    })
}
fn record(q: &V) -> Result<V> {
    let member: V = serde_json::from_str(q.s("member"))?;
    let snapshot = if let Some(raw) = q["observation"].as_str() {
        serde_json::from_str::<V>(raw)?
    } else {
        V::Null
    };
    let server = json!({"name":member["computer"],"environmentId":member["environmentId"],"asOf":stamp(&q["observed"])?,
        "reachable":q["reachable"].as_i64().map(|v|v!=0)});
    let status = if q.yes("stopped") && q["finished"].is_number() && q["answer"].is_null() {
        "cancelled"
    } else if q["error"].is_string() {
        "failed"
    } else if q["answer"].is_string() {
        "completed"
    } else if q["state"] == "sent" {
        "dispatched"
    } else {
        "pending"
    };
    let state = if q["finished"].is_number() {
        status
    } else if let Some(s) = snapshot["state"].as_str() {
        s
    } else {
        q.s("state")
    };
    let dispatch = format!("peer:{}", q.s("request"));
    let task = q.n("item").to_string();
    let run = q["run"].as_i64().map(|v| v.to_string());
    let reason = if q.yes("stopped") && q["finished"].is_null() {
        "停止を依頼中です。接続が戻ると相手側で停止します。"
    } else {
        "端末と出力は実行先のサーバーで確認してください。"
    };
    let mut view =
        json!({"dispatch":{"id":dispatch,"taskId":task,"task_id":task,"runId":run,"status":status,"dispatchedAt":stamp(&snapshot["created"])?,
        "completedAt":stamp(&snapshot["ended"])?,"progressNote":snapshot["progress"],"progressUpdatedAt":stamp(&snapshot["progressUpdated"])?,"lastFailure":q["error"]},
        "worker":{"dispatchId":dispatch,"state":state,"stage":"server_record","updatedAt":server["asOf"],"agentTerminalHandle":null,"worktreeId":null,"lastError":q["error"]},
        "server":server,"lastReport":q["answer"],"terminal":null,"terminalResource":null,"autoReleaseAt":null,"projection":null,
        "observation":{"status":"unverifiable","exactWorker":false,"reason":reason}});
    dock::redact_output(&mut view);
    Ok(view)
}
const FROM: &str = "FROM peer_questions q JOIN items i ON i.id=q.item LEFT JOIN pod_servers s ON s.id=json_extract(q.member,'$.environmentId')";
const COLUMNS: &str = "q.request,q.member,q.item,q.state,q.stopped,q.finished,q.error,q.observation,q.observed,CASE WHEN s.enabled=1 THEN q.reachable ELSE 0 END AS reachable,i.run";
pub fn worker_cards(db: &Store, keys: &[V]) -> Result<Vec<V>> {
    let rows = db.rows(
        &format!(
            "SELECT {COLUMNS},q.answer IS NOT NULL AS answered {FROM}
        WHERE q.request IN (SELECT value FROM json_each(?))"
        ),
        params![json!(keys)],
    )?;
    let mut cards = Vec::with_capacity(rows.len());
    for mut row in rows {
        if row.yes("answered") {
            row["answer"] = json!("");
        }
        let view = record(&row)?;
        let d = &view["dispatch"];
        cards.push(json!({
            "dispatchId":d["id"],"taskId":d["taskId"],"runId":d["runId"],"workerState":view["worker"]["state"],
            "dispatchStatus":d["status"],"agentTerminalHandle":null,"terminalState":null,"resource":null,"server":view["server"]
        }));
    }
    Ok(cards)
}
pub fn remote_operation(db: &Store, op: &str, p: &V) -> Option<Result<V>> {
    let key = p["dispatch"]
        .as_str()
        .or(p["id"].as_str())?
        .strip_prefix("peer:")?;
    if !matches!(
        op,
        "orchestration.workerShow"
            | "orchestration.dispatchShow"
            | "orchestration.workerRead"
            | "orchestration.workerStop"
    ) {
        return None;
    }
    Some((|| {
        rooms::verify_origin(db,p)?;
        ensure!(
            p["dispatch"].is_null() || p["id"].is_null() || p["id"] == p["dispatch"],
            "委任番号が一致しません"
        );
        let q = db.one(
            &format!("SELECT {COLUMNS},q.answer,i.chat,c.bot {FROM} JOIN chats c ON c.id=i.chat WHERE q.request=?"),
            [key],
        )?;
        ensure!(
            arguments::worker_parent(db,p)?.is_none_or(|id| id == q["chat"]),
            "別の会話の Worker です"
        );
        ensure!(
            ["bot", "botId"].iter().all(|k| p[*k].is_null() || p[*k] == q["bot"]),
            "別のボットの Worker です"
        );
        ensure!(
            p["run"].is_null() || p["run"] == q["run"] || p["run"] == q["run"].to_string(),
            "別の Run の Worker です"
        );
        match op {
            "orchestration.workerRead" => {
                bail!("別のサーバーの端末出力はそのサーバーで確認してください")
            }
            "orchestration.workerStop" => db.call("peer.stopWorker", &json!({"requestId":key})),
            _ => record(&q),
        }
    })())
}
