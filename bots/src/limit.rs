//! Record explicit provider limits separately from connectivity and ordinary
//! errors. Only an owner-approved, unchanged delivery can be retried on a tick.
use super::*;

pub fn is_limit(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "rate_limit",
        "usage_limit",
        "usage limit",
        "usage cap",
        "rate limit",
        "quota exceeded",
        "quota_exceeded",
        "insufficient_quota",
        "resource_exhausted",
        "usagelimitexceeded",
        "利用上限",
        "使用量の上限",
        "429 too many requests",
        "http 429",
    ]
    .iter()
    .any(|k| lower.contains(k))
}
fn reset(v: &V, base: i64) -> Option<i64> {
    for key in [
        "resetsAt",
        "resets_at",
        "resetAt",
        "reset_at",
        "resetTimestamp",
        "resetsAtMs",
        "retryAfterMs",
        "retry_after_ms",
        "retryAfter",
        "retry_after",
    ] {
        let Some(n) = v[key].as_i64().or_else(|| v.s(key).parse().ok()) else {
            continue;
        };
        let at = match key {
            "retryAfterMs" | "retry_after_ms" => base.saturating_add(n),
            "retryAfter" | "retry_after" => base.saturating_add(n.saturating_mul(1000)),
            _ if n < 100_000_000_000 => n.saturating_mul(1000),
            _ => n,
        };
        if at > base && at <= base + 366 * 86400000 {
            return Some(at);
        }
    }
    None
}
pub fn observe(v: &V) -> Option<i64> {
    let base = now();
    let info = &v["rate_limit_info"];
    if v["type"] == "rate_limit_event" && info["status"] == "rejected" {
        return Some(reset(info, base).unwrap_or(0));
    }
    if v["method"] == "account/rateLimits/updated" {
        let r = &v["params"]["rateLimits"];
        return ["primary", "secondary"]
            .iter()
            .filter_map(|k| {
                let x = &r[*k];
                (x.n("usedPercent") >= 100).then(|| reset(x, base).unwrap_or(0))
            })
            .max();
    }
    let e = if v["method"] == "turn/completed" {
        &v["params"]["turn"]["error"]
    } else if v["method"] == "error" {
        &v["params"]["error"]
    } else if v["type"] == "result" && v.yes("is_error") {
        v
    } else {
        &v["error"]
    };
    if e.is_null() {
        return None;
    }
    let mut hints = vec![
        e,
        &e["data"],
        &e["codexErrorInfo"],
        &e["metadata"],
        &e["rate_limit_info"],
    ];
    if let Some(details) = e["data"]["details"].as_array() {
        hints.extend(details);
    }
    if e["code"] == 429 || e["data"]["status"] == 429 || is_limit(&e.to_string()) {
        return Some(
            hints
                .into_iter()
                .filter_map(|x| reset(x, base))
                .max()
                .unwrap_or(0),
        );
    }
    None
}
pub fn schedule(db: &Store, op: &str, p: &V) -> Result<V> {
    let c = db.chat(p.s("chat"))?;
    let id = p.n("id");
    ensure!(
        id > 0 && c.n("retry_message") == id,
        "上限に達した依頼を確認してください"
    );
    if op == "limit.cancel" {
        ensure!(
            db.exec(
                "DELETE FROM continuations WHERE chat=? AND message=?",
                params![c["id"], id]
            )? == 1,
            "予約が見つかりません"
        );
        return Ok(json!({"canceled":true}));
    }
    db.ready(&c)?;
    let m = db.one(
        "SELECT * FROM messages WHERE id=? AND chat=? AND delivery='failed'",
        params![id, c["id"]],
    )?;
    ensure!(
        m["role"] != "peer"
            && m.n("root") > c.n("stopped")
            && !db.has("SELECT 1 FROM executions WHERE message=?", [id])?,
        "依頼元から再度送ってください"
    );
    ensure!(
        !newer(db, c.s("id"), id)?,
        "新しい依頼があるため、自動再開できません"
    );
    let at = if c.n("retry_at") > now() {
        c.n("retry_at")
    } else {
        let minutes = p.n("minutes");
        ensure!(
            (1..=10080).contains(&minutes),
            "再送までの分数を指定してください"
        );
        now() + minutes * 60000
    };
    let item = m["item"].as_i64().or(c["item"].as_i64());
    db.exec("INSERT INTO continuations(chat,message,due,requested,item_revision) VALUES(?,?,?,?,(SELECT revision FROM items WHERE id=?))",params![c["id"],id,at,now(),item])?;
    Ok(json!({"due":at}))
}
fn newer(db: &Store, id: &str, msg: i64) -> Result<bool> {
    db.has(
        "SELECT 1 FROM messages WHERE chat=? AND id>? AND purpose NOT IN ('look','tidy')
        AND (role IN ('owner','automation','agent','peer') OR delivery IN ('queued','running'))",
        params![id, msg],
    )
}
pub fn tick(db: &Store, fx: &mut Effects) -> Result<()> {
    for row in db.rows("SELECT r.*,c.closed,c.stopped,c.retry_message,m.delivery,m.root,i.revision AS rev,i.state AS state,b.paused,b.archived
        FROM continuations r JOIN chats c ON r.chat=c.id JOIN bots b ON c.bot=b.id JOIN messages m ON r.message=m.id
        LEFT JOIN items i ON i.id=coalesce(m.item,c.item) WHERE r.due<=?",[now()])? {
        let cid=row.s("chat");
        if row.yes("paused"){continue;}
        db.exec("DELETE FROM continuations WHERE chat=?",[cid])?;
        if row.yes("closed")||row.yes("archived")||row["retry_message"]!=row["message"]||row["delivery"]!="failed"||
        row.n("root")<=row.n("stopped")||row["item_revision"]!=row["rev"]||matches!(row.s("state"),"canceled"|"done"|"needs_you")||
        db.has("SELECT 1 FROM executions WHERE message=?", [row.n("message")])?||newer(db,cid,row.n("message"))?{continue;}
        let p=json!({"chat":cid,"id":row["message"]});
        rooms::change(db,"message.retry",&p,fx)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_only_and_normalize_reset() {
        let reset = now() / 1000 + 120;
        assert_eq!(
            observe(
                &json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":reset}})
            ),
            Some(reset * 1000)
        );
        assert_eq!(
            observe(
                &json!({"method":"account/rateLimits/updated","params":{"rateLimits":{"primary":{"usedPercent":100,"resetsAt":reset*1000}}}})
            ),
            Some(reset * 1000)
        );
        assert_eq!(
            observe(&json!({"error":{"code":429,"data":{"resetAt":reset}}})),
            Some(reset * 1000)
        );
        assert_eq!(
            observe(
                &json!({"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning"}})
            ),
            None
        );
        assert_eq!(observe(&json!({"result":"quota exceeded"})), None);
    }
}
