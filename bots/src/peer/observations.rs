//! A page of observations is read-only. No accept, cancel or delivery retry.
use super::*;
use std::collections::BTreeMap;

pub(crate) fn worker_observations(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    let origin = p.field("origin", 64)?;
    let ids = p["requests"]
        .as_array()
        .context("受付番号を指定してください")?;
    ensure!(
        (1..=100).contains(&ids.len())
            && ids
                .iter()
                .all(|v| v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 64)),
        "受付番号を確認してください"
    );
    let rows=db.rows("SELECT r.request,d.state,d.kept,d.ended FROM peer_receipts r
        JOIN dispatches d ON d.id=r.dispatch WHERE r.origin=? AND r.request IN (SELECT value FROM json_each(?))",
        params![origin,p["requests"]])?;
    Ok(json!({"observations":rows,"asOf":response::iso(now())?}))
}

pub(crate) fn observe_workers(db: &Store, out: &mut V) -> Result<()> {
    observe_with(db, out, |host, p| {
        servers::send(host, "peer.workerObservations", p)
    })
}

pub(super) fn observe_with(
    db: &Store,
    out: &mut V,
    mut send: impl FnMut(&V, V) -> Result<V>,
) -> Result<()> {
    let rows = out["workers"]
        .as_array_mut()
        .context("Worker の一覧を確認してください")?;
    let origin = servers::identity(db)?;
    let mut errors = vec![];
    let mut groups = BTreeMap::<(String, String, String), Vec<(usize, String)>>::new();
    for (i, row) in rows.iter().enumerate() {
        let Some(key) = row.s("dispatchId").strip_prefix("peer:") else {
            continue;
        };
        let env = row["server"].s("environmentId");
        let check = || -> Result<(String, String)> {
            let q = db.one(
                "SELECT member,envelope FROM peer_questions WHERE request=? AND item IS NOT NULL",
                [key],
            )?;
            let member: V = serde_json::from_str(q.s("member"))?;
            let frame: V = serde_json::from_str(q.s("envelope"))?;
            ensure!(
                frame["origin"] == origin
                    && member["environmentId"] == env
                    && frame["requestId"] == key
                    && frame["expectedEnvironment"] == env,
                "委任先の登録を確認してください"
            );
            Ok((
                frame.field("expectedRoot", 32768)?.to_owned(),
                member["binding"].field("route", 128)?.to_owned(),
            ))
        };
        match check() {
            Ok((root, route)) => groups
                .entry((env.to_owned(), root, route))
                .or_default()
                .push((i, key.to_owned())),
            Err(e) => errors.push(
                json!({"environmentId":env,"dispatchId":row["dispatchId"],"error":e.to_string()}),
            ),
        }
    }
    for ((env, root, route), members) in groups {
        let ids = members.iter().map(|(_, id)| id).collect::<Vec<_>>();
        let result=servers::lookup(db,&env).and_then(|host|{
ensure!(roster::route(&host)==route,"委任先の登録が変更されました");
send(&host,json!({"origin":origin,"expectedEnvironment":env,"expectedRoot":root,"requests":ids}))});
        match result {
            Ok(value) if value["observations"].is_array() => {
                for (i, id) in members {
                    let row = &mut rows[i];
                    row["server"]["reachable"] = json!(true);
                    if let Some(obs) = value["observations"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|o| o["request"] == id && o["state"].is_string())
                    {
                        row["server"]["asOf"] = value["asOf"].clone();
                        row["workerState"] = obs["state"].clone();
                        row["observation"] =
                            json!({"state":obs["state"],"kept":obs["kept"],"ended":obs["ended"]});
                    } else {
                        errors.push(json!({"environmentId":env,"dispatchId":row["dispatchId"],"error":"委任先に記録が見つかりません"}))
                    }
                }
            }
            reply => {
                for (i, _) in members {
                    rows[i]["server"]["reachable"] = json!(false);
                }
                errors.push(json!({"environmentId":env,"error":reply.err().map(|e|e.to_string()).unwrap_or_else(||"委任先の応答を確認してください".into())}))
            }
        }
    }
    out["hostErrors"] = json!(errors);
    Ok(())
}
