// An explicit owner refresh never holds the item write lock while reading
// GitHub. Recheck the complete link snapshot including the winning retry.
use super::*;
use std::collections::{HashMap, HashSet};

pub(super) fn cached(db: &Store, row: &V) -> Option<V> {
    let pr = serde_json::from_str::<V>(row.s("pull_request")).ok()?;
    if row.s("branch").is_empty()
        || pr["branch"] != row["branch"]
        || pr.n("number") <= 0
        || pr.s("repo").is_empty()
        || workers::gone(db, row.s("worktree"))
    {
        return None;
    }
    Some(pr)
}

pub(crate) fn active(db: &Store, only: Option<i64>) -> Result<HashSet<i64>> {
    let mut open = db
        .rows(
            "SELECT item FROM links WHERE kind='url' AND state='open' AND (?1 IS NULL OR item=?1)",
            params![only],
        )?
        .into_iter()
        .map(|r| r.n("item"))
        .collect::<HashSet<_>>();
    if !db.features()?.github {
        return Ok(open);
    }
    for row in db.rows(
        "SELECT l.item,d.pull_request,d.branch,d.worktree FROM item_link_activity l
        JOIN dispatches d ON d.id=l.latest_dispatch JOIN items i ON i.id=l.item
        WHERE (?1 IS NULL OR i.id=?1) AND l.kind='dispatch' AND d.pull_request IS NOT NULL",
        params![only],
    )? {
        if let Some(pr) = cached(db, &row)
            && matches!(pr.s("state"), "open" | "draft")
        {
            open.insert(row.n("item"));
        }
    }
    Ok(open)
}

fn snapshot(db: &Store, p: &V) -> Result<Vec<V>> {
    let id = p.n("item");
    ensure!(p["revision"].is_i64() && p["uid"].is_string() && p["bot"].is_string() &&
        db.has("SELECT 1 FROM item_activity_rows i JOIN bots b ON b.id=i.bot
            WHERE i.id=? AND i.bot=? AND i.uid=? AND i.revision=? AND i.state NOT IN ('done','canceled')
            AND b.paused=0 AND b.archived=0",params![id,p["bot"],p["uid"],p["revision"]])?,
            "item_changed: 最新の仕事を確認してください");
    db.rows(
        "SELECT l.*,d.pull_request,d.branch,d.worktree FROM item_link_activity l
        LEFT JOIN dispatches d ON d.id=l.latest_dispatch WHERE l.item=? ORDER BY l.id",
        [id],
    )
}

fn reference(db: &Store, l: &V) -> Option<(String, i64)> {
    if l["kind"] == "pr" && matches!(l.s("state"), "" | "open" | "draft") {
        let (repo, number) = l.s("target").strip_prefix("pr:")?.split_once('#')?;
        let n = number.parse().ok()?;
        if n > 0 {
            return Some((repo.to_ascii_lowercase(), n));
        }
    }
    if let Some(pr) = cached(db, l)
        && matches!(pr.s("state"), "open" | "draft")
    {
        return Some((pr.s("repo").to_ascii_lowercase(), pr.n("number")));
    }
    None
}

pub(crate) fn refresh(db: &Store, p: &V) -> Result<V> {
    ensure!(
        p["caller"].is_null()
            && p["callerSessionId"].is_null()
            && p["expectedRoot"].is_string()
            && p["expectedEnvironment"].is_string(),
        "所有者がこのホストで操作してください"
    );
    let out = refresh_with(db, p, |repo, n| github::item_pr(db, p.s("bot"), repo, n))?;
    if out.n("changed") > 0 {
        db.signal()?;
    }
    Ok(out)
}

pub(crate) fn refresh_with(
    db: &Store,
    p: &V,
    mut get: impl FnMut(&str, i64) -> Result<String>,
) -> Result<V> {
    ensure!(db.features()?.github, "GitHub 連携がオフです");
    let before = db.tx(false, || snapshot(db, p))?;
    let mut results = HashMap::new();
    for l in &before {
        if results.len() >= 10 {
            break;
        }
        if let Some(key) = reference(db, l) {
            results
                .entry(key)
                .or_insert_with_key(|(repo, n)| get(repo, *n).ok());
        }
    }
    db.tx(true,||{
        rooms::verify_origin(db,p)?;
        ensure!(db.features()?.github && db.features()?.bots && before==snapshot(db,p)?,
            "item_changed: 参照先が変更されました");
        let mut changed=0;
        for l in before {
            let Some(key)=reference(db,&l) else {continue;};
            let Some(Some(state))=results.get(&key) else {continue;};
            ensure!(matches!(state.as_str(),"open"|"draft"|"merged"|"closed"),"PR の状態が不明です");
            if l["kind"]=="pr" {
                changed+=db.exec("UPDATE links SET state=?1 WHERE id=?2 AND state IS NOT ?1",params![state,l["id"]])?;
            }else if let Some(mut pr)=cached(db,&l) && pr["state"]!=*state {
                pr["state"]=json!(state);
                pr["draft"]=json!(state=="draft");
                changed+=db.exec("UPDATE dispatches SET pull_request=? WHERE id=?",params![pr,l["latest_dispatch"]])?;
            }
        }
        Ok(json!({"changed":changed,"checked":results.values().filter(|s|s.is_some()).count(),"requested":results.len()}))
    })
}
