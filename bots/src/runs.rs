//! A coordinator is bound to its chat. Tasks are registered before it runs.
//! Wakeups come directly from changes to dependencies and gates.
use super::*;

// Record the handle only when a chat actually owns one. Persist neither
// a reusable session token nor a later session in place of the original.
fn incarnation(c:&V) -> Option<String> {
    c["token"].as_str().filter(|v|!v.is_empty())
        .map(|token|hash(&format!("worker-incarnation/{}:{token}",c.s("id"))))
}

pub(super) fn record_binding(db:&Store,run:i64,c:&V)->Result<()> {
    ensure!(db.exec("INSERT OR REPLACE INTO run_bindings(run,generation,pane,handle,incarnation)
        SELECT id,generation,chat,?1,?2 FROM runs WHERE id=?3 AND chat=?4",
        params![c["address"],incarnation(c),run,c["id"]])?==1,"計画の引継ぎ先が変わりました");
    Ok(())
}

pub(super) fn record_creator(db:&Store,id:i64,c:&V)->Result<()> {
    db.exec("INSERT INTO task_origins(item,generation,pane,handle,incarnation)
        SELECT i.id,r.generation,?1,?2,?3 FROM items i JOIN runs r ON r.id=i.run
        WHERE i.id=?4 AND (r.chat=?1 OR EXISTS(SELECT 1 FROM dispatches d JOIN items parent ON parent.id=d.item
            WHERE d.worker=?1 AND parent.run=r.id AND d.ended IS NULL))",
        params![c["id"],c["address"],incarnation(c),id])?;
    Ok(())
}

fn task(db: &Store, id: i64) -> Result<V> {
    db.one("SELECT * FROM task_list WHERE id=?", [id])
}
fn run_scope(db: &Store, p: &V) -> Result<()> {
    if let Some(run) = p["run"].as_i64() {
        let scope = db.one("SELECT chat FROM runs WHERE id=?", [run])?;
        if let Some(from) = p["from"].as_str() {
            ensure!(
                scope["chat"] == arguments::chat(db, from)?,
                "この計画の担当が違います"
            );
        }
    }
    Ok(())
}
pub fn tasks(db: &Store, p: &V) -> Result<V> {
    if p["run"]==LEGACY {
        ensure!(db.has("SELECT 1 FROM mailbox_runs WHERE id=?",[LEGACY])?,"run_not_found");
        return Ok(json!({"runId":LEGACY,"legacyReadOnly":true,"count":0,"tasks":[],"items":[]}));
    }
    run_scope(db, p)?;
    let mut rows=db.rows("SELECT t.*,d.progress_note AS progressNote,d.progress_updated AS progressUpdatedAt,d.worker AS worker FROM task_list t LEFT JOIN dispatches d ON d.id=t.dispatchId WHERE (?1 IS NULL OR t.run=?1) AND (?2 IS NULL OR t.state=?2) AND (?4=1 OR ?3 IS NULL OR t.status=?3) AND (?4=0 OR t.status='ready') AND (?5 IS NULL OR t.bot=?5) AND (?6 IS NULL OR t.id<?6) AND (?7 IS NULL OR t.personal=?7) ORDER BY t.id LIMIT ?8",params![p["run"],p["state"],p["status"],p.yes("ready"),p["bot"],p["before"],p["personal"],p["limit"].as_i64().unwrap_or(-1)])?;
    for row in &mut rows {
        if row["spec"].is_null() {
            row["spec"] = if row.s("description").is_empty() {
                row["title"].clone()
            } else {
                row["description"].clone()
            };
        }
        if p.yes("brief") {
            let (brief, truncated) = task_text::brief(row.s("spec"));
            row["spec"] = json!(brief);
            row["spec_truncated"] = json!(truncated);
            row["description"] = json!(task_text::brief(row.s("description")).0);
        }
        row["deps"] = json!(
            db.rows(
                "SELECT requires FROM deps WHERE item=? ORDER BY requires",
                [row.n("id")]
            )?
            .into_iter()
            .map(|v| v.n("requires"))
            .collect::<Vec<_>>()
        );
    }
    Ok(
        json!({"runId":p["run"],"legacyReadOnly":false,"count":rows.len(),"tasks":rows,"items":rows}),
    )
}
pub fn gates(db: &Store, p: &V) -> Result<V> {
    run_scope(db, p)?;
    let status = if !p.s("status").is_empty() {
        p.s("status")
    } else if p.yes("all") || p["task"].is_number() {
        ""
    } else {
        "pending"
    };
    ensure!(
        matches!(status, "" | "resolved" | "pending" | "timeout"),
        "承認の状態を確認してください"
    );
    let mut entries=db.rows("SELECT g.*,g.body AS question,g.answer AS resolution,CASE WHEN EXISTS(SELECT 1 FROM gate_timeouts x WHERE x.gate=g.id) THEN 'timeout' WHEN g.answer IS NULL THEN 'pending' ELSE 'resolved' END AS status FROM gates g WHERE (?1 IS NULL OR g.run=?1) AND (?2 IS NULL OR g.task=?2) AND (?3='' OR status=?3) ORDER BY g.id",params![p["run"],p["task"],status])?;
    for v in &mut entries {
        v["options"] = serde_json::from_str(v.s("options"))?;
    }
    Ok(json!({"runId":p["run"],"count":entries.len(),"gates":entries}))
}
const LEGACY: &str = "run_legacy_local";
const UNBOUND: &str = "run_unbound";

fn sort_id(v: &V) -> Result<i64> {
    match v.as_str() {
        Some(LEGACY) => Ok(-2),
        Some(UNBOUND) => Ok(-1),
        Some(raw) => raw
            .parse::<i64>()
            .ok()
            .filter(|n| *n > 0)
            .context("計画の番号を確認してください"),
        _ => bail!("計画の番号を確認してください"),
    }
}

pub fn list(db: &Store, p: &V) -> Result<V> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
    let take = if p["limit"].is_null() && p["before"].is_null() {
        None
    } else {
        let count = if p["limit"].is_null() {
            100
        } else {
            p.n("limit")
        };
        ensure!((1..=100).contains(&count), "計画の件数は1から100までです");
        Some(count)
    };
    let bad = "計画の一覧の続きが不正です";
    let (stamp, seq) = if let Some(cursor) = p["before"].as_str() {
        ensure!(cursor.len() <= 512, bad);
        let value: V = serde_json::from_slice(&B64.decode(cursor).context(bad)?).context(bad)?;
        let iso = value["createdAt"].as_str().context(bad)?;
        let stamp = db.one(
            "SELECT CAST(round(unixepoch(?,'subsec')*1000) AS INTEGER) AS ms",
            [iso],
        )?["ms"]
            .as_i64()
            .context(bad)?;
        ensure!(response::iso(stamp)? == iso, bad);
        (stamp, sort_id(&value["id"])?)
    } else if let Some(n) = p["before"].as_i64() {
        // An existing Pod client may still hold a numeric cursor.
        (
            db.one("SELECT created FROM runs WHERE id=?", [n])?
                .n("created"),
            n,
        )
    } else {
        ensure!(p["before"].is_null(), bad);
        (i64::MAX, i64::MAX)
    };
    let mut rows=db.rows("WITH visible AS (
       SELECT id AS seq,created,NULL AS special FROM runs WHERE (created,id)<(?1,?2)
         AND (?3 IS NULL OR chat=?3 OR id IN (SELECT run FROM items WHERE chat=?3))
       UNION ALL SELECT CASE id WHEN 'run_legacy_local' THEN -2 ELSE -1 END AS seq,created,id AS special
         FROM mailbox_runs WHERE ?3 IS NULL AND (created,seq)<(?1,?2)
       ORDER BY created DESC,seq DESC LIMIT ?4)
       SELECT r.*,v.special,v.created AS created FROM visible v LEFT JOIN runs r ON r.id=v.seq
       ORDER BY v.created DESC,v.seq DESC",params![stamp,seq,p["chat"],take.map_or(-1,|n|n+1)])?;
    let more = take.is_some_and(|n| rows.len() > n as usize);
    if more {
        rows.pop();
    }
    for row in &mut rows {
        let special = row.as_object_mut().unwrap().remove("special").unwrap();
        if special.is_string() {
            *row = json!({"id":special,"created":row["created"]});
        }
    }
    let mut out = json!({"next":null,"nextCursor":null});
    if more && let Some(row) = rows.last() {
        let id = row["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| row["id"].to_string());
        let key = json!({"createdAt":response::iso(row.n("created"))?,"id":id});
        out["next"] = row["id"].clone();
        out["nextCursor"] = json!(B64.encode(key.to_string()));
    }
    out["runs"] = V::Array(rows);
    Ok(out)
}

pub fn show(db: &Store, p: &V) -> Result<V> {
    if matches!(p.s("run"), LEGACY | UNBOUND) {
        return Ok(
            json!({"run":db.one("SELECT * FROM mailbox_runs WHERE id=?",params![p["run"]])?}),
        );
    }
    let id = p.n("run");
    let mut run = db.one("SELECT * FROM runs WHERE id=?", [id]).context("run_not_found: 計画が見つかりません")?;
    let args = json!({"run":id,"all":true});
    if !run["coordinator"].is_null() {
        run["status"] = run["coordinator"].clone();
    }
    let mut out = json!({"run":run,"tasks":tasks(db,&args)?["tasks"],"gates":gates(db,&args)?["gates"],"dispatches":db.rows("SELECT * FROM dispatches WHERE item IN (SELECT id FROM items WHERE run=?) ORDER BY id",[id])?,"deps":db.rows("SELECT * FROM deps WHERE item IN (SELECT id FROM items WHERE run=?)",[id])?});
    out["removedWork"] = removed_work(db, id, run.n("created"), p)?;
    Ok(out)
}
fn lineage(kind: &str, raw: &str) -> V {
    // The reference decoder projects a fixed set of nullable fields. Old
    // records can be incomplete. Unknown fields never enter a public result.
    let fields = match kind {
        "task" => "parentTaskId title createdByHandle createdByPaneKey deps status createdAt",
        "dispatch" => {
            "taskId retryOfDispatchId creatorDispatchId creatorHandle creatorPaneKey creatorOrcaSessionId assigneeHandle assigneePaneKey assigneeOrcaSessionId hostScope depth status terminationReason createdAt"
        }
        "worker" => "state stage worktreeId terminalHandle createdAt",
        "terminal" => {
            "originDispatchId ownerDispatchId priorOwnerDispatchIds terminalHandle paneKey worktreeId hostScope ownershipState releaseState createdAt"
        }
        _ => return json!({"unreadable":true}),
    };
    let Some(mut record) = serde_json::from_str::<V>(raw).ok().filter(V::is_object) else {
        return json!({"unreadable":true});
    };
    let mut result = json!({});
    for key in fields.split_whitespace() {
        let mut value = record[key].take();
        let valid = match key {
            "depth" | "createdAt" => value.is_i64(),
            "deps" | "priorOwnerDispatchIds" => {
                if value.is_string() {
                    value = serde_json::from_str(value.as_str().unwrap()).unwrap_or_default();
                }
                if let Some(ids) = value.as_array_mut() {
                    ids.retain(V::is_string);
                    true
                } else {
                    false
                }
            }
            _ => value.is_string(),
        };
        result[key] = if valid { value } else { V::Null };
    }
    result
}
fn removed_work(db: &Store, run: i64, created: i64, p: &V) -> Result<V> {
    let since = db
        .one("SELECT stamp FROM removed_since WHERE id=1", [])?
        .n("stamp");
    let mut out=db.one("SELECT count(*) FILTER(WHERE kind='task') AS tasks,
      count(*) FILTER(WHERE kind='dispatch') AS dispatches,count(*) FILTER(WHERE kind='terminal') AS terminals,
      count(DISTINCT entity) FILTER(WHERE kind='worker') AS workers,
      count(DISTINCT entity) FILTER(WHERE kind='worker' AND active=1) AS activeWorkersAtRemoval,
      max(stamp) AS lastRemovedAt FROM removed_work WHERE run=?",[run])?;
    out["coverage"] = json!(if created >= since {
        "complete"
    } else {
        "partial"
    });
    out["recordedSince"] = json!(response::iso(since)?);
    out["lastRemovedAt"] = json!(
        out["lastRemovedAt"]
            .as_i64()
            .map(response::iso)
            .transpose()?
    );
    if p.yes("removed") || !p["before"].is_null() {
        let cursor = if p["before"].is_null() {
            0
        } else {
            p["before"]
                .as_i64()
                .filter(|&v| v >= 0)
                .context("削除履歴のカーソルを確認してください")?
        };
        let records = db.rows(
            "SELECT * FROM removed_work WHERE run=? AND seq>? ORDER BY seq LIMIT 201",
            [run, cursor],
        )?;
        let more = records.len() > 200;
        let mut entries = Vec::new();
        for row in records.iter().take(200) {
            let mut entry = lineage(row.s("kind"), row.s("record"));
            entry["id"] = row["entity"].clone();
            entry["seq"] = row["seq"].clone();
            entry["kind"] = row["kind"].clone();
            entry["removedAt"] = json!(response::iso(row.n("stamp"))?);
            if !entry.yes("unreadable") {
                entry["createdAt"] =
                    json!(entry["createdAt"].as_i64().map(response::iso).transpose()?);
                if row["kind"] == "worker" {
                    entry["activeAtRemoval"] = json!(row.yes("active"));
                }
            }
            entries.push(entry);
        }
        let next = entries
            .last()
            .filter(|_| more)
            .map(|r| r.n("seq").to_string());
        out["page"] = json!({"hasMore":more,"nextCursor":next});
        out["items"] = json!(&entries);
        out["entries"] = V::Array(entries);
    }
    Ok(out)
}
fn identity(
    task: i64,
    dispatch: &str,
    parent: &str,
    worker: &str,
    depth: i64,
    limit: i64,
) -> String {
    let scope = if depth < limit {
        "再委任は依頼で必要な場合だけ行い、このターンの委任条件に従ってください。"
    } else {
        "再委任は階層の上限に達しました。"
    };
    format!(
        "仕事 #{task}　委任 {dispatch}　階層 {depth}\n依頼元 orca_session_id:{parent}\n担当 orca_session_id:{worker}\n今回の依頼に限り、ターンの act コマンドで brief は指示の再確認、check は受信、progress は進捗、peer は連絡に使えます。{scope}\n"
    )
}
pub const REPORT_PATH: &str =
    "利用者のために作成したファイルがあれば、報告に絶対パスを記載してください。";

pub fn worker_brief(d: &V, text: &str, limit: i64) -> String {
    identity(
        d.n("item"),
        &d["id"].to_string(),
        d.s("parent"),
        d.s("worker"),
        d.n("depth"),
        limit,
    ) + "完了時は act で worker_done を1回送り、成果、未確認の点、成功か失敗かを親に報告して待機してください。"
        + REPORT_PATH
        + "\n\n"
        + text
}
fn preamble(row: &V, dispatch: &str, parent: &str, worker: &str, depth: i64, limit: i64) -> String {
    let mut body = identity(row.n("id"), dispatch, parent, worker, depth, limit);
    body.push_str(row.s("title"));
    for field in ["description", "spec", "goal"] {
        let value = row.s(field);
        if !value.is_empty() && !body.contains(value) {
            body.push_str("\n\n");
            body.push_str(value);
        }
    }
    body
}
pub fn dispatch_info(db: &Store, p: &V) -> Result<V> {
    let row = if p["task"].is_number() {
        task(db, p.n("task"))?
    } else {
        task(
            db,
            db.one("SELECT item FROM dispatches WHERE id=?", [p.n("id")])?
                .n("item"),
        )?
    };
    let d=db.rows("SELECT * FROM dispatches WHERE item=?1 AND (?2 IS NULL OR id=?2) ORDER BY id DESC LIMIT 1",params![row["id"],p["id"]])?.pop();
    if !p["id"].is_null() {
        ensure!(d.is_some(), "この仕事の委任ではありません");
    }
    let mut out = d.clone().unwrap_or(json!({}));
    out["dispatch"] = json!(d);
    if p.yes("preamble") {
        out["preamble"] = if out["worker"].is_string() {
            json!(worker_brief(&out, out.s("brief"), workers::max_depth(db)?))
        } else if let Some(body) = out["brief"].as_str() {
            json!(body)
        } else {
            let parent = out["parent"]
                .as_str()
                .or(p["chat"].as_str())
                .unwrap_or(row.s("chat"));
            let depth = if parent.is_empty() {
                1
            } else {
                workers::child_depth(db, &db.chat(parent)?)?
            };
            json!(preamble(
                &row,
                "ctx_preview",
                parent,
                "worker",
                depth,
                workers::max_depth(db)?
            ))
        };
    }
    Ok(out)
}
fn dispatch(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let row = task(db, p.n("item"))?;
    let id = row.n("id");
    ensure!(
        p["run"].is_null() || row["run"] == p["run"],
        "別の計画の仕事です"
    );
    let parent = p["chat"].as_str().unwrap_or(row.s("chat"));
    let depth = if parent.is_empty() {
        1
    } else {
        workers::child_depth(db, &db.chat(parent)?)?
    };
    if let Some(run) = row["run"].as_i64() {
        let r = db.one("SELECT chat FROM runs WHERE id=?", [run])?;
        ensure!(r["chat"] == parent, "この計画の担当から依頼してください");
    } else {
        ensure!(p["from"].is_null() && row["chat"]==parent, "計画のある仕事を指定してください");
    }
    if let Some(target) = p["target"].as_str() {
        db.ready(&db.chat(target)?)?;
        ensure!(!p.yes("inject") || target != parent, "同じ会話に依頼を送り返せません");
    }
    if p.yes("dryRun") {
        return Ok(
            json!({"dispatch":null,"injected":false,"dryRun":true,"preamble":preamble(&row,"ctx_dryrun",parent,p["target"].as_str().unwrap_or("worker"),depth,workers::max_depth(db)?)}),
        );
    }
    ensure!(
        row["status"] == "ready" && !row.yes("personal"),
        "開始可能な仕事を指定してください"
    );
    let dest = p.field("target", 160)?;
    let inject = p.yes("inject");
    db.exec(
        "INSERT INTO dispatches(item,parent,recipient,created,state,depth) VALUES(?,?,?,?,'running',?)",
        params![id, parent, dest, now(),depth],
    )?;
    let did = db.last();
    let body = preamble(
        &row,
        &did.to_string(),
        parent,
        dest,
        depth,
        workers::max_depth(db)?,
    );
    let origin = if inject {
        let mid = db.add(
            dest,
            "owner",
            &body,
            true,
            &json!({"item":id,"purpose":"task"}),
        )?;
        fx.wake.push(dest.to_owned());
        Some(mid)
    } else {
        None
    };
    db.exec(
        "UPDATE dispatches SET origin=?,brief=? WHERE id=?",
        params![origin, body, did],
    )?;
    db.exec(
        "UPDATE items SET state='working',revision=revision+1,updated=? WHERE id=?",
        params![now(), id],
    )?;
    work::event(db, id, parent, "send", &body)?;
    let mut result =
        json!({"dispatch":db.one("SELECT * FROM dispatches WHERE id=?",[did])?,"injected":inject});
    if p.yes("returnPreamble") {
        result["preamble"] = json!(body);
    }
    Ok(result)
}
pub(super) fn progress(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let id = p.n("item");
    let r = task(db, id)?;
    let mut current = r["dispatchId"].clone();
    if let Some(c) = p["callerTerminalHandle"].as_str() {
        let who = arguments::chat(db, c)?;
        let own=db.rows("SELECT id FROM dispatches WHERE item=?1 AND (worker=?2 OR recipient=?2) AND parent IS NOT ?2 AND state='running' ORDER BY id DESC LIMIT 1",params![id,who])?.pop();
        if p["note"].is_string() {
            let d=own.context("この仕事の進行中の担当ではありません")?;
            ensure!(p["dispatch"].is_null() || p["dispatch"] == d["id"], "委任番号が違います");
            current = d["id"].clone();
        } else {
            ensure!(if r["run"].is_i64() {
                db.has("SELECT 1 FROM runs WHERE id=? AND chat=?", params![r["run"],who])?
            } else { who == r["chat"] }, "この計画の担当から更新してください");
        }
    }
    if p["note"].is_string() {
        ensure!(
            p["status"].is_null() && p["result"].is_null(),
            "進捗のメモと結果は一緒に指定できません"
        );
        let note = p.field("note", 2000)?.trim();
        ensure!(
            note.encode_utf16().count() <= 500,
            "進捗のメモは500文字以内です"
        );
        ensure!(p["callerTerminalHandle"].is_string() || !db.has(
            "SELECT 1 FROM dispatches WHERE item=? AND state IN ('running','waiting')", [id])?,
            "進捗を送る担当を指定してください");
        let at = now();
        let changed=db.exec("UPDATE dispatches SET progress_note=?,progress_updated=? WHERE id=? AND state='running'",params![note,at,current])?;
        if changed == 0 {
            ensure!(
                p["callerTerminalHandle"].is_null(),
                "進行中の委任がありません"
            );
            work::change(db, "item.comment", p, None, fx)?;
        }
        return Ok(
            json!({"task":task(db,id)?,"dispatchId":current,"progressNote":note,"progressUpdatedAt":at}),
        );
    }
    let mut data = p.clone();
    let op = if let Some(status) = p["status"].as_str() {
        let state = match status {
            "pending" | "ready" => "planned",
            "dispatched" => "working",
            "blocked" => "waiting",
            "failed" => "canceled",
            "completed" => "done",
            _ => bail!("仕事の状態を確認してください"),
        };
        let live=db.rows("SELECT id,worker FROM dispatches WHERE item=? AND state IN ('running','waiting') ORDER BY worker IS NOT NULL DESC,id DESC LIMIT 1",[id])?.pop();
        let remote = db.has("SELECT 1 FROM peer_questions WHERE item=? AND finished IS NULL", [id])?;
        ensure!(!remote || status == "dispatched" && r["status"] == "dispatched",
            "task_not_startable: 別の実行先の Worker を先に確認してください");
        ensure!(
            status != "dispatched" || live.is_some() || remote,
            "実行中の担当がいません"
        );
        if let Some(active) = &live {
            ensure!(
                matches!(status, "dispatched" | "completed" | "failed"),
                "実行中の担当があります"
            );
            ensure!(
                active["worker"].is_null() || status == "dispatched" && r["status"] == "dispatched",
                "Worker の結果を待つか、先に停止してください"
            );
        }
        if status == r["status"] && p["result"].is_null() {
            return Ok(json!({"task":r,"item":id}));
        }
        if state == "waiting" && p.s("result").is_empty() {
            data["reason"] = json!("保留中");
        } else {
            data["reason"] = json!(cut(p.s("result"), 1000));
        }
        let result = p["result"].as_str().map(|s| {
            s.strip_prefix(r#"{"provenance":"turn_failure","#)
                .map_or_else(
                    || s.to_owned(),
                    |tail| format!(r#"{{"provenance":"task_update",{tail}"#),
                )
        });
        db.exec(
            "UPDATE items SET result=coalesce(?,result),task_phase=? WHERE id=?",
            params![
                result,
                matches!(status, "ready" | "pending").then_some(status),
                id
            ],
        )?;
        data["state"] = json!(state);
        "task.status"
    } else if p["state"].is_null() {
        for key in ["goal", "title", "description"] {
            if data[key].is_null() {
                data[key] = r[key].clone();
            }
        }
        "item.edit"
    } else {
        "item.set"
    };
    work::change(db, op, &data, None, fx)?;
    Ok(json!({"task":task(db,id)?,"item":id}))
}
pub(super) fn record_start(
    db: &Store,
    plans: &[i64],
    spec: &str,
    handle: &str,
    poll: i64,
    has_tasks: bool,
) -> Result<String> {
    let receipt = format!("run_{}", &uid()[..12]);
    let created = now();
    let plan = plans.first().filter(|_| plans.len() == 1);
    db.exec(
        "INSERT INTO coordinator_runs(id,plan,spec,coordinator_handle,poll_interval_ms,status,created_at,completed_at)
         VALUES(?,?,?,?,?,?,?,?)",
        params![receipt,plan,spec,handle,poll,if has_tasks{"running"}else{"failed"},created,(!has_tasks).then_some(created)],
    )?;
    if has_tasks {
        for run in plans {
            db.exec(
                "INSERT INTO coordinator_targets(invocation,plan) VALUES(?,?)",
                params![receipt, run],
            )?;
        }
    }
    Ok(receipt)
}
fn start(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let spec = p.field("spec", 16000)?;
    ensure!(
        !db.has(
            "SELECT 1 FROM runs WHERE coordinator='running' AND state='active'",
            []
        )?,
        "すでに計画が実行中です"
    );
    let selected = if p["chat"].is_string() {
        db.rows("SELECT r.id FROM runs r JOIN settings s ON s.name='run/'||r.chat AND CAST(s.value AS INTEGER)=r.id WHERE r.chat=?",[p.s("chat")])?.pop().map(|r|r.n("id"))
    } else {
        None
    };
    ensure!(
        p["expectedRun"].is_null()
            || p["expectedRun"]
                .as_i64()
                .is_some_and(|id| Some(id) == selected),
        "使用中の計画が変わりました"
    );
    // RunParams.from is the coordinator's address, not a task filter.
    // The Desktop's explicit per-plan action adds an expectedRun guard.
    let plans: Vec<i64> = db
        .rows(
            "SELECT id FROM runs r WHERE state IN ('draft','paused') AND (?1 IS NULL OR r.id=?1)
         AND EXISTS(SELECT 1 FROM items i WHERE i.run=r.id AND i.personal=0)
         ORDER BY id",
            params![p["expectedRun"]],
        )?
        .iter()
        .map(|r| r.n("id"))
        .collect();
    let poll = p["pollIntervalMs"].as_i64().unwrap_or(2000);
    ensure!(poll > 0, "監視間隔を確認してください");
    let handle = p["from"].as_str().unwrap_or("coordinator");
    // The RPC acknowledges the scheduler invocation first. Decomposition
    // can then fail immediately without scheduling a single worker.
    if plans.is_empty() {
        let id = record_start(db, selected.as_slice(), spec, handle, poll, false)?;
        return Ok(json!({"run":selected,"runId":id,"status":"running"}));
    }
    let mut path_arg = V::Null;
    if let Some(path) = p["worktree"].as_str() {
        let wt = Path::new(path).resolved()?;
        ensure!(wt.is_dir()&&!db.has("SELECT 1 FROM chats c JOIN items i ON c.id=i.chat JOIN bots b ON b.id=c.bot WHERE i.run IN (SELECT value FROM json_each(?1)) AND COALESCE(c.cwd,'')!=?2 AND COALESCE(b.project,'')!=?2",params![json!(plans),wt])?,"全担当に共通する作業場所を指定してください");
        path_arg = json!(wt);
    }
    let id = record_start(db, &plans, spec, handle, poll, true)?;
    if p["expectedRun"].is_null() {
        db.exec("UPDATE coordinator_runs SET all_plans=1 WHERE id=?", [&id])?;
    }
    for run in &plans {
        db.exec(
            "UPDATE runs SET coordinator='running',spec=?,poll_ms=?,worktree=? WHERE id=?",
            params![spec, poll, path_arg, run],
        )?;
        work::change(
            db,
            "run.start",
            &json!({"run":run,"maxConcurrent":p["maxConcurrent"].as_i64().unwrap_or(4)}),
            None,
            fx,
        )?;
    }
    Ok(json!({"run":plans.first().filter(|_|plans.len()==1),"runId":id,"status":"running"}))
}
// An unscoped scheduler sees tasks added while it is running. Register
// the draft on its first task in the same transaction as the task itself.
pub(super) fn join_scheduler(db: &Store, plan: i64) -> Result<()> {
    let Some(active) = db
        .rows(
            "SELECT s.* FROM scheduled_plans s JOIN coordinator_runs c ON c.id=s.invocation
         WHERE c.all_plans=1 AND EXISTS(SELECT 1 FROM runs WHERE id=?1 AND state='draft')
         AND NOT EXISTS(SELECT 1 FROM items i JOIN chats p ON p.id=i.chat JOIN bots b ON b.id=i.bot
                        WHERE i.run=?1 AND s.worktree IS NOT NULL
                        AND coalesce(p.cwd,'')!=s.worktree AND coalesce(b.project,'')!=s.worktree)
         LIMIT 1",
            [plan],
        )?
        .pop()
    else {
        return Ok(());
    };
    db.exec(
        "UPDATE coordinator_runs SET plan=NULL WHERE id=?",
        params![active["invocation"]],
    )?;
    db.exec(
        "INSERT INTO coordinator_targets(invocation,plan) VALUES(?,?)",
        params![active["invocation"], plan],
    )?;
    db.exec("UPDATE runs SET state='active',coordinator='running',spec=?,poll_ms=?,worktree=?,concurrency=? WHERE id=?",
        params![active["spec"],active["poll_ms"],active["worktree"],active["concurrency"],plan])?;
    Ok(())
}
pub fn change(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    match op {
        "local.task" => {
            if p["callerTerminalHandle"].is_string() || p["from"].is_string() {
                ensure!(db.has("SELECT 1 FROM runs r JOIN settings s ON s.name='run/'||r.chat
                    AND CAST(s.value AS INTEGER)=r.id WHERE r.id=? AND r.chat=?",params![p["run"],p["chat"]])?,
                    "consumer_fenced: 現在の計画の担当から作成してください");
            }
            let mut result = work::change(db, "item.add", p, None, fx)?;
            result["task"] = task(db, result.n("item"))?;
            Ok(result)
        }
        "local.run" => start(db, p, fx),
        "local.run-stop" => {
            let invocation = db
                .one(
                    "SELECT id,plan FROM coordinator_runs WHERE status='running'",
                    [],
                )
                .context("実行中の計画がありません")?;
            for target in db.rows(
                "SELECT id FROM scheduled_plans WHERE invocation=?",
                params![invocation["id"]],
            )? {
                let run = target.n("id");
                work::change(db, "run.stop", &json!({"run":run}), None, fx)?;
                db.exec("UPDATE runs SET coordinator='failed' WHERE id=?", [run])?;
            }
            Ok(json!({"runId":invocation["id"],"stopped":true}))
        }
        "local.bind" => {
            rooms::verify_origin(db,p)?;
            if !p["forkSource"].is_null() {
                rooms::verify_fork_run(db, p)?;
            }
            ensure!(!p.yes("takeoverLegacy"), "旧版の計画ではありません");
            let cid = p.field("chat", 128)?;
            let c = db.chat(cid)?;
            ensure!(c["kind"] != "worker", "Worker に計画を移せません");
            let mut prior = V::Null;
            let mut changed = false;
            if p["run"].is_number() {
                let r = db.one("SELECT * FROM runs WHERE id=?", [p.n("run")])?;
                if r["chat"] != cid {
                    ensure!(!p["from"].is_null(), "計画を引き継ぐ会話を指定してください");
                    prior = r["chat"].clone();
                    changed = true;
                    move_run(db, p.n("run"), r["chat"].as_str(), cid, mail::delivery::Transfer::Binding, fx)?;
                }
            }
            let mut out = work::change(db, "run.use", p, None, fx)?;
            if !prior.is_null() {
                out["previousCoordinator"] = prior;
            }
            if changed {
                mail::later::recovery::restore(db,Some(p.n("run")),None,None,fx)?;
            }
            Ok(out)
        }
        "local.progress" => progress(db, p, fx),
        "local.dispatch" => dispatch(db, p, fx),
        _ => bail!("計画の操作を確認してください"),
    }
}

// Home replacement and run-use share the same generation fence. The old
// coordinator can no longer acknowledge a delivery or receive worker mail.
fn move_run(db: &Store, run: i64, binding: Option<&str>, next: &str, reason: mail::delivery::Transfer, fx: &mut Effects) -> Result<()> {
    // A detached Run has no active coordinator. Only its own recorded
    // binding can identify the predecessor of still-running assignments.
    let prior=db.rows("SELECT b.pane FROM run_bindings b JOIN runs r ON r.id=b.run AND r.generation=b.generation
        JOIN chats c ON c.id=b.pane WHERE r.id=? AND r.chat IS NULL AND c.kind<>'worker'",[run])?.pop();
    let old=binding.or_else(||prior.as_ref().and_then(|p|p["pane"].as_str()));
    ensure!(!db.has("SELECT 1 FROM dispatches d JOIN items i ON i.id=d.item WHERE i.run=? AND d.parent=?
        AND d.ended IS NULL AND json_extract(d.start_facts,'$.closing') IS NOT NULL",params![run,old])?,
        "担当の停止を再確認してください");
    ensure!(
        db.exec(
            "UPDATE runs SET chat=?,generation=generation+1 WHERE id=? AND chat IS ?",
            params![next, run, binding]
        )? == 1,
        "調整役が変更されています"
    );
    record_binding(db,run,&db.chat(next)?)?;
    let Some(old)=old else {return Ok(())};
    db.exec(
        "DELETE FROM settings WHERE name='run/'||? AND CAST(value AS INTEGER)=?",
        params![old, run],
    )?;
    mail::delivery::transfer(db, run, old, next, reason, fx)?;
    db.exec("UPDATE chats SET parent=? WHERE parent=? AND id IN (SELECT d.worker FROM dispatches d JOIN items i ON d.item=i.id WHERE i.run=? AND d.state IN ('running','waiting'))",params![next,old,run])?;
    db.exec("UPDATE dispatches SET parent=? WHERE parent=? AND item IN (SELECT id FROM items WHERE run=?) AND state IN ('running','waiting')",params![next,old,run])?;
    Ok(())
}

pub fn continue_home(db: &Store, old: &str, next: &str, fx: &mut Effects) -> Result<()> {
    let plans=db.rows("SELECT r.id, EXISTS(SELECT 1 FROM settings s WHERE s.name='run/'||r.chat AND CAST(s.value AS INTEGER)=r.id) AS selected
        FROM runs r WHERE r.chat=? ORDER BY r.id",[old])?;
    for plan in plans {
        let run = plan.n("id");
        move_run(db, run, Some(old), next, mail::delivery::Transfer::Home, fx)?;
        // Same bot, continued chat. Leave explicitly assigned tasks with their assignee.
        db.exec(
            "UPDATE items SET chat=? WHERE chat=? AND run=?",
            params![next, old, run],
        )?;
        db.exec("UPDATE coordinator_runs SET coordinator_handle=? WHERE coordinator_handle=? AND status='running' AND id IN (SELECT invocation FROM coordinator_targets WHERE plan=?)",params![next,old,run])?;
        if plan.yes("selected") {
            db.exec(
                "INSERT OR IGNORE INTO settings(name,value) VALUES('run/'||?,?)",
                params![next, run],
            )?;
        }
        mail::later::recovery::restore(db,Some(run),None,None,fx)?;
    }
    Ok(())
}
