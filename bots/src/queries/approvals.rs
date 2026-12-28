//! Approval changes are published as one complete snapshot, one entry per
//! frame. A subscriber replacing its cache never sees a half-applied update.
use super::*;

pub(super) fn entries(db: &Store, p: &V) -> Result<V> {
    let rows=db.rows("SELECT a.*,c.title,c.agent,c.address,d.id AS did,d.item,d.state AS progress,
        coalesce(d.ended,a.answered_at,a.created) AS changed, t.title AS task,d.ended
        FROM approvals a JOIN chats c ON c.id=a.chat
        JOIN dispatches d ON d.worker=a.chat AND d.created<=a.created AND (d.ended IS NULL OR a.created<=d.ended)
        JOIN items t ON t.id=d.item
        WHERE d.parent=?1 OR (d.parent IS NULL AND t.chat=?1)
        ORDER BY (a.state='open' AND d.ended IS NULL) DESC,changed DESC,a.created DESC,a.id LIMIT 100",params![p["chat"]])?;
    let mut list = vec![];
    for row in rows {
        let state = match row.s("state") {
            "open" if row["ended"].is_null() => "open",
            "allowed" | "denied" => "answered",
            _ => "expired",
        };
        let handle = format!("dispatch:{}", row.n("did"));
        let open = state == "open";
        let desc = row.s("description");
        let mut payload = json!({"v":1,"approvalId":row["id"],"state":state,
            "worker":{"handle":handle,"dispatchId":row.n("did").to_string(),"taskId":row.n("item").to_string()},
            "summary":{"title":cut(desc.lines().next().unwrap_or("承認"),192),"detail":desc,"reason":row["reason"]},
            "allowedActions":if open{json!(["allow","deny"])}else{json!([])}});
        if open && row.yes("session_option") {
            payload["allowForSession"] = json!(true);
        }
        if !open {
            let choice = match row.s("state") {
                "allowed" => Some("allow"),
                "denied" => Some("deny"),
                _ => None,
            };
            let by = if state == "expired" {
                "worker-ended"
            } else {
                row["answered_by"].as_str().unwrap_or("unknown")
            };
            payload["outcome"] =
                json!({"by":by,"decision":choice,"reason":row["reason"],"reasonDelivered":false});
            if row.yes("for_session") {
                payload["outcome"]["forSession"] = json!(true);
            }
        }
        let worker = json!({"partyKey":handle,"role":"worker","label":row["title"],"agentKind":row["agent"],
            "status":row["progress"],"task":{"title":row["task"],"state":row["progress"]},"openTarget":{"kind":"dispatch","address":handle}});
        list.push(json!({"approval":payload,"at":response::iso(row["answered_at"].as_i64().unwrap_or(row.n("changed")))?,"askedAt":response::iso(row.n("created"))?,"worker":worker}));
    }
    Ok(json!(list))
}
pub(super) fn frames(entries: &V) -> Vec<V> {
    let mut list = vec![json!({"type":"begin"})];
    for item in entries.as_array().into_iter().flatten() {
        list.push(json!({"type":"approval","entry":item}));
    }
    list.push(json!({"type":"complete"}));
    list
}
