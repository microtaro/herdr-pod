//! Worker-list rows have descending dispatch order. The unfiltered cursor
//! keeps a high-water mark. A filtered cursor pins membership, not values.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as URL};
const EXPIRED: &str = "worker_list_cursor_expired　一覧を最初から開いてください";
const INVALID: &str = "Worker の一覧の位置と絞り込みを確認してください";
const TOO_LARGE: &str = "worker_list_snapshot_too_large　Worker の一覧を絞り込んでください";
const MAX: i64 = 5000;
const WHERE: &str = "WHERE (?1 IS NULL OR d.parent=?1) AND (?2 IS NULL OR i.run=?2)
    AND (?3 IS NULL OR terminalState=?3) AND d.id<=?4";
fn scope(p: &V) -> String {
    json!([p["chat"], p["run"], p["terminalState"]]).to_string()
}
fn pin(db: &Store, p: &V, ids: &[i64]) -> Result<String> {
    let key = format!("wls_{}", uid());
    let data = json!(ids).to_string();
    ensure!(
        ids.len() <= MAX as usize && data.len() <= 512 * 1024,
        TOO_LARGE
    );
    db.exec(
        "INSERT INTO worker_pages VALUES(?,?,?,?)",
        params![key, scope(p), data, now()],
    )?;
    db.exec("DELETE FROM worker_pages WHERE id IN (SELECT id FROM (SELECT id,row_number() OVER w AS n,sum(length(members)) OVER w AS bytes FROM worker_pages WINDOW w AS (ORDER BY touched DESC,rowid DESC)) WHERE n>32 OR bytes>4194304)",[])?;
    Ok(key)
}
fn decode(input: &V) -> Result<V> {
    if input.is_null() {
        return Ok(V::Null);
    }
    let s = input
        .as_str()
        .filter(|s| s.len() <= 65536)
        .context(INVALID)?;
    let v: V = serde_json::from_slice(&URL.decode(s).context(INVALID)?).context(INVALID)?;
    let safe = |n: &V| {
        n.as_i64()
            .is_some_and(|v| (1..=9_007_199_254_740_991).contains(&v))
    };
    let snapshot = &v["snapshot"];
    let anchor = &v["after"];
    let order = |k: &V| k["createdAt"].is_string() && k["dispatchId"].is_string();
    ensure!(
        match v.n("version") {
            1 => order(snapshot) && order(anchor),
            2 => safe(&snapshot["databaseId"]) && order(anchor),
            3 =>
                !snapshot.s("id").is_empty()
                    && v["offset"]
                        .as_i64()
                        .is_some_and(|i| (0..=9_007_199_254_740_991).contains(&i)),
            4 =>
                snapshot["local"].as_u64().is_some()
                    && safe(&snapshot["remote"])
                    && anchor["stamp"].as_i64().is_some()
                    && anchor["key"].as_i64().is_some(),
            _ => false,
        },
        INVALID
    );
    Ok(v)
}
fn filtered(db: &Store, p: &V, cursor: &V, limit: i64) -> Result<V> {
    let key = cursor["snapshot"].s("id");
    let offset = cursor.n("offset");
    let state = p.field("terminalState", 64)?;
    let saved = db
        .one("SELECT scope,members FROM worker_pages WHERE id=?", [key])
        .context(EXPIRED)?;
    ensure!(saved["scope"] == scope(p), INVALID);
    db.exec(
        "UPDATE worker_pages SET touched=? WHERE id=?",
        params![now(), key],
    )?;
    let members: Vec<i64> = serde_json::from_str(saved.s("members"))?;
    let ids = members
        .iter()
        .skip(offset as usize)
        .take(limit as usize + 1)
        .copied()
        .collect::<Vec<_>>();
    let rows = db.rows(
        &format!("{FLEET} WHERE d.id IN (SELECT value FROM json_each(?)) ORDER BY d.id DESC"),
        params![ids],
    )?;
    ensure!(rows.len() == ids.len(), EXPIRED);
    let inventory = json!({"total":members.len(),"counts":{(state):members.len()}});
    result(rows, inventory, limit, cursor.clone())
}
fn result(mut rows: Vec<V>, inventory: V, limit: i64, mut cursor: V) -> Result<V> {
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let next = if more {
        if cursor["version"] == 3 {
            cursor["offset"] = json!(cursor.n("offset") + limit);
        } else if cursor["version"] != 4 {
            let anchor = rows.last().context(INVALID)?;
            cursor["after"] = json!({"createdAt":response::iso(anchor.n("dispatched"))?,"dispatchId":anchor.n("dispatchId").to_string(),"databaseId":anchor["dispatchId"]});
            cursor["inventory"] = inventory.clone();
        }
        json!(URL.encode(serde_json::to_vec(&cursor)?))
    } else {
        V::Null
    };
    Ok(
        json!({"workers":rows,"counts":inventory["counts"],"page":{"limit":limit,"total":inventory["total"],"hasMore":more,"nextCursor":next},"nextCursor":next,"next":next,"hasMore":more}),
    )
}
pub(super) fn list(db: &Store, p: &V) -> Result<V> {
    ensure!(
        matches!(
            p.s("terminalState"),
            "" | "active"
                | "reclaimable"
                | "retained"
                | "release_pending"
                | "release_unknown"
                | "released"
        ),
        "端末の状態が違います"
    );
    let paged = p.yes("paginate") || !p["limit"].is_null() || !p["before"].is_null();
    let limit = if paged {
        p["limit"].as_i64().unwrap_or(100).clamp(1, 100)
    } else {
        MAX
    };
    // Plain dispatch IDs are cursors from earlier clients.
    let cursor = if let Some(id) = p["before"].as_i64() {
        ensure!(id > 0, INVALID);
        json!({"after":{"dispatchId":id.to_string()}})
    } else {
        decode(&p["before"])?
    };
    if cursor["version"] == 3 {
        return filtered(db, p, &cursor, limit);
    }
    if cursor["version"] == 4 {
        ensure!(
            cursor["scope"] == scope(p) && p["terminalState"].is_null(),
            INVALID
        );
        return mixed(db, p, limit, cursor);
    }
    let bound = match cursor.n("version") {
        1 => cursor["snapshot"]
            .s("dispatchId")
            .parse::<i64>()
            .context(INVALID)?,
        2 => cursor["snapshot"].n("databaseId"),
        _ => db
            .one("SELECT coalesce(max(id),0) AS id FROM dispatches", [])?
            .n("id"),
    };
    let anchor = if cursor.is_null() {
        i64::MAX
    } else {
        let k = &cursor["after"];
        let id = k.s("dispatchId").parse::<i64>().context(INVALID)?;
        ensure!(k["databaseId"].as_i64().is_none_or(|n|n<=0||n==id) && id<=bound && db.has("SELECT 1 FROM dispatches d JOIN items i ON i.id=d.item WHERE d.id=? AND (?2 IS NULL OR i.run=?2) AND (?3 IS NULL OR d.parent=?3)",params![id,p["run"],p["chat"]])?,EXPIRED);
        id
    };
    let run = p["run"].as_i64().map(|i| i.to_string());
    let carried = &cursor["inventory"];
    let inventory = if carried["runId"] == json!(run)
        && carried["terminalState"] == p["terminalState"]
        && carried["total"].as_u64().is_some()
        && carried["counts"]
            .as_object()
            .is_some_and(|m| m.values().all(V::is_u64))
    {
        carried.clone()
    } else {
        let mut totals = json!({"counts":{}});
        let mut total = 0;
        for row in db.rows(
            &format!(
                "SELECT terminalState,count(*) AS n FROM ({FLEET} {WHERE}) GROUP BY terminalState"
            ),
            params![p["chat"], p["run"], p["terminalState"], bound],
        )? {
            if row["terminalState"].is_string() {
                totals["counts"][row.s("terminalState")] = row["n"].clone();
            }
            total += row.n("n");
        }
        totals["total"] = json!(total);
        if let Some(run) = run {
            totals["runId"] = json!(run);
        }
        if !p["terminalState"].is_null() {
            totals["terminalState"] = p["terminalState"].clone();
        }
        totals
    };
    let filtered = cursor.is_null() && p["terminalState"].is_string();
    ensure!(
        !(filtered || !paged) || inventory.n("total") <= MAX,
        TOO_LARGE
    );
    if cursor.is_null() && !filtered {
        let remote = db.one("SELECT count(*) AS total, max(q.rowid) AS bound FROM peer_questions q
            JOIN items i ON i.id=q.item WHERE q.item IS NOT NULL AND (?1 IS NULL OR i.chat=?1) AND (?2 IS NULL OR i.run=?2)",
            params![p["chat"],p["run"]])?;
        if remote.n("total") > 0 {
            let mut inventory = inventory;
            inventory["total"] = json!(inventory.n("total") + remote.n("total"));
            ensure!(paged || inventory.n("total") <= MAX, TOO_LARGE);
            return mixed(
                db,
                p,
                limit,
                json!({"version":4,"snapshot":{"local":bound,"remote":remote["bound"]},
                "scope":scope(p),"inventory":inventory}),
            );
        }
    }
    let mut next = json!({"version":2,"snapshot":{"databaseId":bound}});
    if filtered && inventory.n("total") > limit {
        let ids = db
            .rows(
                &format!("SELECT dispatchId FROM ({FLEET} {WHERE}) ORDER BY dispatchId DESC"),
                params![p["chat"], p["run"], p["terminalState"], bound],
            )?
            .iter()
            .map(|v| v.n("dispatchId"))
            .collect::<Vec<_>>();
        next = json!({"version":3,"snapshot":{"id":pin(db,p,&ids)?},"offset":0});
    }
    let rows = db.rows(
        &format!("{FLEET} {WHERE} AND d.id<?5 ORDER BY d.id DESC LIMIT ?6"),
        params![
            p["chat"],
            p["run"],
            p["terminalState"],
            bound,
            anchor,
            limit + 1
        ],
    )?;
    ensure!(paged || rows.len() <= MAX as usize, TOO_LARGE);
    result(rows, inventory, limit, next)
}

// One chronological page across the two local tables. Use the sender's clock
// and independent high-water marks, so a late reply never moves a row.
fn mixed(db: &Store, p: &V, limit: i64, mut cursor: V) -> Result<V> {
    let keys=db.rows("SELECT stamp,key,request FROM (
        SELECT coalesce(d.created,0) AS stamp,d.id AS key,NULL AS request FROM dispatches d JOIN items i ON i.id=d.item
        WHERE d.id<=?3 AND (?1 IS NULL OR d.parent=?1) AND (?2 IS NULL OR i.run=?2)
        UNION ALL
        SELECT q.requested,-q.rowid,q.request FROM peer_questions q JOIN items i ON i.id=q.item
        WHERE q.item IS NOT NULL AND q.rowid<=?4 AND (?1 IS NULL OR i.chat=?1) AND (?2 IS NULL OR i.run=?2)
    ) WHERE ?5 IS NULL OR (stamp,key)<(?5,?6)
    ORDER BY stamp DESC,key DESC LIMIT ?7",params![p["chat"],p["run"],cursor["snapshot"]["local"],cursor["snapshot"]["remote"],cursor["after"]["stamp"],cursor["after"]["key"],limit+1])?;
    if keys.len() > limit as usize {
        let tail = &keys[limit as usize - 1];
        cursor["after"] = json!({"stamp":tail["stamp"],"key":tail["key"]});
    }
    let remote = keys
        .iter()
        .filter(|r| r["request"].is_string())
        .map(|r| r["request"].clone())
        .collect::<Vec<_>>();
    let local = keys
        .iter()
        .filter_map(|r| (r.n("key") > 0).then_some(r.n("key")))
        .collect::<Vec<_>>();
    let mut cards = std::collections::HashMap::new();
    for row in db.rows(
        &format!("{FLEET} WHERE d.id IN (SELECT value FROM json_each(?))"),
        params![local],
    )? {
        cards.insert(row.n("dispatchId").to_string(), row);
    }
    for row in peer::worker_cards(db, &remote)? {
        cards.insert(row.s("dispatchId").to_owned(), row);
    }
    let mut rows = Vec::with_capacity(keys.len());
    for r in keys {
        let key = if r["request"].is_string() {
            format!("peer:{}", r.s("request"))
        } else {
            r.n("key").to_string()
        };
        rows.push(cards.remove(&key).context(EXPIRED)?);
    }
    result(rows, cursor["inventory"].clone(), limit, cursor)
}
