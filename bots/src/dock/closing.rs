//! A stop can outlive the RPC and can race the launch reply. Persist the
//! identities, then confirm each terminal separately under its launch lock.
use super::*;

pub(crate) fn pending(db: &Store, chat: &str) -> Result<bool> {
    db.has("SELECT 1 FROM dispatches WHERE worker=? AND json_extract(start_facts,'$.closing') IS NOT NULL",[chat])
}

// This nonblocking lock spans the reservation and external confirmation.
// Process exit releases it even if the durable stop was left unresolved.
pub(super) fn claim(db: &Store, did: i64) -> Result<std::fs::File> {
    let lock = runtime::launch_file(&db.root, &format!("worker-close-{did}"))?;
    lock.try_lock()
        .map_err(|_| anyhow!("停止を実行中です。完了を待ってください"))?;
    Ok(lock)
}

fn epoch(c: &V) -> String {
    store::hash(&format!("worker-close/{}/{}", c.s("id"), c.s("token")))
}

pub(super) fn stage(db: &Store, d: &V, c: &V, release: bool, fx: &mut Effects) -> Result<()> {
    fx.close_locks.push(claim(db, d.n("id"))?);
    let facts: V = serde_json::from_str(d.s("start_facts")).unwrap_or_default();
    let mut ticket = facts["closing"].clone();
    if ticket.is_null() {
        ticket = json!({"id":uid(),"epoch":epoch(c),"worker":d["worker"],"dispatch":d["id"],
            "address":c["address"],"parent":d["parent"],"settled":d["settled"],"release":release});
        db.exec("UPDATE dispatches SET start_facts=json_set(coalesce(start_facts,'{}'),'$.closing',json(?)) WHERE id=?",
            params![ticket,d["id"]])?;
    }
    ensure!(
        ticket.yes("release") == release && ticket["epoch"] == epoch(c),
        "担当の起動状態が変更されました"
    );
    if !release {
        reconcile_stop(db, d)?;
    }
    fx.closing.push(ticket);
    Ok(())
}

fn plan(op: &str, p: &V) -> Option<String> {
    if op == "peer.cancel" {
        return Some(format!(
            "worker.peer.close/{}",
            store::hash(&json!([p["origin"], p["requestId"]]).to_string())
        ));
    }
    if !matches!(op, "local.workerStop" | "local.dockStop" | "worker.release") {
        return None;
    }
    p["_mutation"]
        .as_str()
        .map(|key| format!("worker.close/{}", store::hash(key)))
}

pub(crate) fn restore(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<Option<V>> {
    let Some(key) = plan(op, p) else {
        return Ok(None);
    };
    let Some(row) = db
        .rows("SELECT value FROM settings WHERE name=?", [key])?
        .pop()
    else {
        return Ok(None);
    };
    rooms::verify_origin(db, p)?;
    let value: V = serde_json::from_str(row.s("value"))?;
    ensure!(value["op"] == op, "停止依頼が一致しません");
    if op == "peer.cancel" {
        ensure!(
            peer::status(db, p)?["dispatchId"] == value["out"]["dispatchId"],
            "停止依頼が一致しません"
        );
    } else {
        ensure!(
            value["id"] == p["id"] && value["worker"] == p["worker"],
            "停止依頼が一致しません"
        );
    }
    fx.closing = serde_json::from_value(value["tickets"].clone())?;
    for ticket in &fx.closing {
        fx.close_locks.push(claim(db, ticket.n("dispatch"))?);
    }
    Ok(Some(value["out"].clone()))
}

pub(crate) fn save(db: &Store, op: &str, p: &V, fx: &Effects, out: &V) -> Result<()> {
    if let Some(key) = plan(op, p) {
        db.exec(
            "INSERT OR IGNORE INTO settings(name,value) VALUES(?,?)",
            params![
                key,
                json!({"op":op,"id":p["id"],"worker":p["worker"],"tickets":fx.closing,"out":out})
            ],
        )?;
    }
    Ok(())
}

fn verify(term: &V, c: &V) -> Result<()> {
    ensure!(
        term["labels"]["bots_chat"] == c["id"] && term["labels"]["bots_run"] == c["token"],
        "端末の所有者または起動世代が変わりました"
    );
    Ok(())
}

fn finish(db: &Store, t: &V, call: &mut impl FnMut(&[&str]) -> Result<V>) -> Result<Effects> {
    let id = t.s("worker");
    let _launch = runtime::lock(db, id)?;
    db.tx(true, || {
        let mut fx = Effects::default();
        let d = db.one(
            "SELECT * FROM dispatches WHERE id=? AND worker=?",
            params![t["dispatch"], id],
        )?;
        let facts: V = serde_json::from_str(d.s("start_facts"))?;
        if facts["lastClose"] == t["id"] {
            return Ok(fx);
        }
        let c = db.chat(id)?;
        ensure!(
            facts["closing"] == *t
                && c["kind"] == "worker"
                && d["parent"] == t["parent"]
                && c["parent"] == d["parent"]
                && c["item"] == d["item"]
                && d["settled"] == t["settled"]
                && t["epoch"] == epoch(&c)
                && !c.s("token").is_empty()
                && !c.s("address").is_empty()
                && (t["address"].is_null() || t["address"] == c["address"])
                && !db.has(
                    "SELECT 1 FROM dispatches WHERE worker=? AND id>?",
                    params![id, d["id"]]
                )?,
            "担当または端末の起動世代を確認できません"
        );
        if t.yes("release") {
            // The clearance is private to this transaction. Any failure
            // rolls it back, including a lost kill reply.
            ensure!(
                d["ended"].is_number() && !d.yes("kept") && clear(db, &c)?,
                "保持中または進行中の仕事や返信待ちがあります"
            );
        } else {
            ensure!(
                d["ended"].is_null() && !user_kept(&d),
                "実行中の担当の保持を確認してください"
            );
        }
        let address = c.s("address");
        let mut term = call(&["get", address])?;
        if !term.is_null() {
            verify(&term, &c)?;
            if term["state"] == "live" {
                call(&["kill", address])?;
                term = call(&["get", address])?;
                if !term.is_null() {
                    verify(&term, &c)?;
                }
            }
            ensure!(
                term.is_null() || term["state"] == "finished",
                "端末の停止を確認できません"
            );
        }
        if !t.yes("release") {
            context::stopped::withdraw(db, id)?;
            rooms::finish_close(db, &c, &mut fx)?;
            reconcile_stop(db, &d)?;
            mail::requests::reconcile(db, &mut fx)?;
        }
        db.exec(
            "UPDATE dispatches SET release_at=NULL,
            start_facts=json_set(json_remove(start_facts,'$.closing','$.closeError'),'$.lastClose',?) WHERE id=?",
            params![t["id"], d["id"]],
        )?;
        Ok(fx)
    })
}

pub(crate) fn complete(
    db: &Store,
    op: &str,
    p: &V,
    out: &mut V,
    fx: &mut Effects,
    mut call: impl FnMut(&[&str]) -> Result<V>,
) -> Result<()> {
    let _locks = std::mem::take(&mut fx.close_locks);
    let mut incomplete = false;
    for ticket in std::mem::take(&mut fx.closing) {
        let did = ticket.n("dispatch").to_string();
        match finish(db, &ticket, &mut call) {
            Ok(done) => {
                fx.wake.extend(done.wake);
                fx.launch.extend(done.launch);
                fx.stop.extend(done.stop);
                if !ticket.yes("release") && ticket["dispatch"] == out["dispatchId"] {
                    out["processAction"] = json!("closed_agent_terminal");
                }
            }
            Err(err) => {
                incomplete = true;
                db.exec(
                    "UPDATE dispatches SET start_facts=json_set(start_facts,'$.closeError',?)
                    WHERE id=? AND json_extract(start_facts,'$.closing.id')=?",
                    params![cut(&err.to_string(), 500), ticket["dispatch"], ticket["id"]],
                )?;
                if let Some(child) = out["children"]
                    .as_array_mut()
                    .and_then(|rows| rows.iter_mut().find(|row| row["dispatchId"] == did))
                {
                    child["stopped"] = json!(false);
                    child["state"] = json!("stop_unknown");
                    child["lastError"] = json!(err.to_string());
                } else {
                    out["errors"] = json!([err.to_string()]);
                    out["processAction"] = json!("none");
                    if ticket.yes("release") {
                        out["released"] = json!(false);
                        out["state"] = json!("release_unknown");
                    } else {
                        out["stopped"] = json!(false);
                        out["state"] = json!("stop_unknown");
                    }
                }
            }
        }
    }
    if op == "peer.cancel" {
        let mut observed = peer::status(db, p)?;
        observed["children"] = out["children"].take();
        if incomplete {
            observed["stopRefused"] = json!("stop_unknown");
        }
        *out = observed;
    }
    if incomplete {
        if let Some(key) = p["_mutation"].as_str() {
            out["mutation"] = json!({"requestId":key,"replayed":false});
            out["requestId"] = json!(key);
            out["_closePending"] = json!(true);
        }
        return Ok(());
    }
    db.tx(true, || {
        if let Some(key) = plan(op, p) {
            db.exec("DELETE FROM settings WHERE name=?", [key])?;
        }
        mail::commit(db, p, out)
    })
}
