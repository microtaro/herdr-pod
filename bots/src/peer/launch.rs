//! The task and Run belong to the caller. Only a concrete assignment, never
//! a local path, session token, task number or launch authority, crosses hosts.
use super::*;

const OPTIONS: &[&str] = &[
    "worktree",
    "repo",
    "agent",
    "model",
    "effort",
    "setup",
    "baseBranch",
    "name",
    "displayName",
    "comment",
    "timeoutMs",
];

fn selector(p: &V) -> Result<&str> {
    let place = p
        .field("worktree", 256)
        .context("--on には --worktree id:<Bot ID> または新しい作業場所を指定してください")?;
    let selected = if matches!(place, "new-child" | "new-top-level") {
        p.field("repo", 256)
            .context("別ホストの新しい作業場所には --repo id:<Bot ID> が必要です")?
    } else {
        ensure!(
            [
                "repo",
                "setup",
                "baseBranch",
                "name",
                "displayName",
                "comment"
            ]
            .iter()
            .all(|k| p[*k].is_null()),
            "作成用の引数は新しい作業場所だけに指定できます"
        );
        place
    };
    selected.strip_prefix("id:").filter(|id|!id.is_empty() && id.len()<=100 &&
        id.bytes().all(|b|b.is_ascii_alphanumeric() || b"_-".contains(&b)))
        .context("bot list --json にある実行先の Bot を id:<Bot ID> で指定してください。別ホストの current は使えません")
}

pub(crate) fn validate(p: &V) -> Result<()> {
    p.field("on", 200)?;
    selector(p)?;
    ensure!(
        [
            "terminal",
            "retryOf",
            "cwd",
            "forQuestion",
            "origin",
            "onClient",
            "setupSource",
            "reuse",
            "keepOpen"
        ]
        .iter()
        .all(|k| p[*k].is_null()),
        "別ホストでは端末の再利用、再派遣、保持、手元の仕事や質問へのリンクを指定できません"
    );
    ensure!(
        p["setup"].is_null() || matches!(p.s("setup"), "skip" | "run" | "inherit"),
        "初期設定の方法を確認してください"
    );
    provider::validate(
        p.field("agent", 128)
            .context("別ホストでは --agent を指定してください")?,
    )?;
    Ok(())
}

fn options(p: &V) -> V {
    let mut out = json!({});
    for k in OPTIONS {
        if !p[*k].is_null() {
            out[*k] = p[*k].clone();
        }
    }
    out
}

fn task(db: &Store, caller: &V, item: i64) -> Result<V> {
    messages::direct(db, caller.s("id"))?;
    let row = db
        .one(
            "SELECT t.*,r.state AS run_state FROM task_list t LEFT JOIN runs r ON r.id=t.run
        WHERE t.id=? AND t.bot=? AND t.chat=? AND t.personal=0 AND t.status='ready'
        AND (t.run IS NULL OR (r.chat=t.chat AND r.state IN ('draft','active')))
        AND NOT EXISTS(SELECT 1 FROM dispatches WHERE item=t.id AND ended IS NULL)
        AND NOT EXISTS(SELECT 1 FROM peer_questions WHERE item=t.id AND finished IS NULL)
        AND NOT EXISTS(SELECT 1 FROM item_identity WHERE item=t.id AND retired_bot IS NOT NULL)",
            params![item, caller["bot"], caller["id"]],
        )
        .context("委任元の会話と仕事の状態を確認してください")?;
    ensure!(
        row["run_state"] != "active" || work::allowed(db, &row)?,
        "先行の仕事・承認・同時実行数を確認してください"
    );
    Ok(row)
}

pub(crate) fn start(db: &Store, caller: &V, p: &V, created: bool) -> Result<V> {
    validate(p)?;
    ensure!(
        p["_startReservation"].is_object() && p["_mutation"].is_string(),
        "別ホストへの依頼には worker-start を使ってください"
    );
    let row = task(db, caller, p.n("item"))?;
    let host = servers::lookup(db, messages::select(db, p)?.s("environmentId"))?;
    ensure!(
        host["environmentId"] != servers::identity(db)?,
        "このホストでは --on を外してください"
    );
    let body = p.field("body", worker_cli::SPEC_LIMIT)?;
    let title = p.field("title", 400)?;
    ensure!(
        mask(db, body) == body && mask(db, title) == title,
        "別ホストに送れない添付や手元のパスを依頼文から外してください"
    );
    let plan = json!({"options":options(p),"title":title,"environment":host["environmentId"],
        "route":roster::route(&host),"revision":row["revision"],"bot":caller["bot"]});
    let mut out = if let Some(origin) = p["_delegationMessage"].as_i64() {
        // Automatic delegation on this computer never authorizes a transfer.
        // The owner's existing proposal view shows the exact destination and body.
        ensure!(
            !db.has(
                "SELECT 1 FROM requests WHERE item=? AND state='open'",
                params![row["id"]]
            )?,
            "この仕事の提案が残っています"
        );
        let setup = if p["setup"] == "run" {
            "初期設定を実行　"
        } else {
            ""
        };
        let label = format!(
            "別ホスト {} ({}) / {}　{setup}{}",
            host.s("name"),
            host.s("environmentId"),
            selector(p)?,
            title
        );
        let place = if p["worktree"] == "new-child" {
            json!("new-top-level")
        } else {
            p["worktree"].clone()
        };
        let saved = json!({"remoteWorker":plan,"worktree":place,"repo":p["repo"],
            "baseBranch":p["baseBranch"],"effort":p["effort"]});
        db.exec("INSERT INTO requests(item,chat,title,body,project,created,auto,origin,agent,model,placement_args)
            VALUES(?,?,?,?,?,?,0,?,?,?,?)",params![row["id"],caller["id"],label,body,"",now(),origin,p.s("agent"),p.s("model"),saved])?;
        let rid = db.last();
        work::event(db, row.n("id"), caller.s("id"), "request", &label)?;
        db.add(
            caller.s("id"),
            "item",
            &format!("Worker の提案　{label}"),
            false,
            &json!({"item":row["id"]}),
        )?;
        json!({"state":"approval_required","stage":"proposal","request":rid,
            "next":"所有者が仕事の Worker 提案で実行先と依頼文を確認し、起動を選択してください。未送信です。"})
    } else {
        offers::owner_fields(p)?;
        queue(db, &row, &plan, body)?
    };
    out["taskId"] = json!(row.n("id").to_string());
    out["server"] = json!({"name":host["name"],"environmentId":host["environmentId"]});
    if let Some(run) = row["run"].as_i64() {
        out["runId"] = json!(run.to_string());
        out["run"] = json!({"id":run.to_string(),"created":created,
            "objective":db.one("SELECT title FROM runs WHERE id=?",[run])?["title"]});
    }
    if p["worktree"] == "new-child" {
        out["warning"] = json!(
            "ホストをまたいだ親子配置には対応していないため、実行先に独立した作業場所を作成します"
        );
    }
    Ok(out)
}

pub(crate) fn approve(db: &Store, p: &V, req: &V, row: &V, plan: &V) -> Result<V> {
    offers::owner(p)?;
    ensure!(
        !req.yes("auto")
            && !p.yes("auto")
            && p["on"].is_null()
            && OPTIONS.iter().all(|key| p[*key].is_null())
            && req["chat"] == row["chat"]
            && plan["bot"] == row["bot"]
            && plan["revision"] == row["revision"]
            && (p["expectedParent"].is_null() || p["expectedParent"] == req["chat"]),
        "提案、担当または起動条件が変わりました。提案を作り直してください"
    );
    task(db, &db.chat(req.s("chat"))?, row.n("id"))?;
    let out = queue(db, row, plan, req.s("body"))?;
    db.exec(
        "UPDATE requests SET state='accepted' WHERE id=?",
        params![req["id"]],
    )?;
    Ok(out)
}

fn queue(db: &Store, row: &V, plan: &V, body: &str) -> Result<V> {
    let host = servers::lookup(db, plan.s("environment"))?;
    ensure!(
        roster::route(&host) == plan["route"],
        "実行先の登録が変更されました"
    );
    let bot = selector(&plan["options"])?;
    let member = json!({"environmentId":host["environmentId"],"computer":host["name"],
        "name":bot,"botId":bot,"binding":{"route":plan["route"],"source":row["chat"]}});
    let envelope = json!({"kind":"placedWorker","requestId":uid(),"origin":servers::identity(db)?,
        "answerProtocol":mail::later::PROTOCOL,"botId":bot,"expectedEnvironment":host["environmentId"],
        "options":plan["options"],"body":body,"title":plan["title"]});
    let mut out = tasks::enqueue(db, row.n("id"), &member, &envelope, body)?;
    out["stage"] = json!("queued");
    out["next"] = json!(
        "送信待ちです。再送せず workerShow に dispatchId を指定して状態と報告を確認してください"
    );
    Ok(out)
}

// Probe without the assignment. Pin the roster's active home before delivery.
// After an ambiguous submission we only poll this stored host and root.
pub(super) fn bind_home(db: &Store, q: &V, host: &V, catalog: &V) -> Result<V> {
    let mut member: V = serde_json::from_str(q.s("member"))?;
    let mut envelope: V = serde_json::from_str(q.s("envelope"))?;
    ensure!(
        catalog["workerPlacement"] == 1
            && catalog["botsEnabled"] == true
            && catalog["environmentId"] == host["environmentId"]
            && !catalog.s("root").is_empty(),
        "実行先の Pod の版と接続先を確認してください"
    );
    let mut choices = catalog["bots"]
        .as_array()
        .context("別ホストの名簿がありません")?
        .iter()
        .filter(|b| b["botId"] == member["botId"]);
    let target = choices.next().context("別ホストの Bot が見つかりません")?;
    ensure!(choices.next().is_none(), "別ホストの Bot を特定できません");
    member["name"] = json!(target.field("name", 256)?);
    member["chatSessionId"] = json!(target.field("chatSessionId", 128)?);
    member["binding"]["root"] = catalog["root"].clone();
    envelope["chatSessionId"] = member["chatSessionId"].clone();
    envelope["expectedRoot"] = catalog["root"].clone();
    db.tx(true, || {
        ensure!(
            active(db, q, &member)?
                && db.exec(
                    "UPDATE peer_questions SET member=?,envelope=?
            WHERE request=? AND envelope=? AND member=? AND stopped=0 AND finished IS NULL",
                    params![member, envelope, q["request"], q["envelope"], q["member"]]
                )? == 1,
            "送信が取り消されました"
        );
        Ok(())
    })?;
    Ok(envelope)
}

pub(super) fn active(db: &Store, q: &V, member: &V) -> Result<bool> {
    Ok(db.features()?.bots
        && servers::lookup(db, member.s("environmentId"))
            .is_ok_and(|h| roster::route(&h) == member["binding"]["route"])
        && db.has(
            "SELECT 1 FROM peer_questions q JOIN items i ON i.id=q.item
            JOIN chats c ON c.id=i.chat JOIN bots b ON b.id=c.bot
            WHERE q.request=? AND q.finished IS NULL AND q.stopped=0 AND i.state='working'
            AND c.closed=0 AND b.paused=0 AND b.archived=0 AND c.id=? AND i.bot=c.bot
            AND (i.run IS NULL OR EXISTS(SELECT 1 FROM runs WHERE id=i.run AND chat=c.id AND state IN ('draft','active')))
            AND NOT EXISTS(SELECT 1 FROM gates WHERE run=i.run AND answer IS NULL AND (task IS NULL OR task=i.id))",
            params![q["request"],member["binding"]["source"]],
        )?)
}

pub(super) fn receive(db: &Store, c: &V, p: &V, fx: &mut Effects) -> Result<V> {
    p.field("expectedRoot", 4096)?;
    p.field("expectedEnvironment", 128)?;
    rooms::verify_origin(db, p)?;
    let mut args = options(&p["options"]);
    provider::validate(args.field("agent", 128)?)?;
    ensure!(
        args == p["options"] && selector(&args)? == c["bot"] && !c.s("bot").starts_with("project:"),
        "依頼先の Bot と作業場所を確認してください"
    );
    if matches!(args.s("worktree"), "new-child" | "new-top-level") {
        // A takeover attached to the home overrides the local worker default.
        // The remote repo selector must still identify this Bot's own project.
        ensure!(
            !db.has(
                "SELECT 1 FROM workspaces w JOIN bots b ON b.id=?
            WHERE w.chat=? AND w.folder IS NOT b.project",
                params![c["bot"], c["id"]]
            )?,
            "ホームに別の作業場所を引き継いでいます。指定したプロジェクトでの起動を中止しました"
        );
        args["worktree"] = json!("new-top-level");
    } else {
        args["worktree"] = json!(format!("id:{}", c.s("id")));
        args["cwd"] = c["cwd"].clone();
    }
    args["chat"] = c["id"].clone();
    args["title"] = json!(p.field("title", 400)?);
    args["spec"] = json!(p.field("body", worker_cli::SPEC_LIMIT)?);
    args["body"] = args["spec"].clone();
    workers::start(db, &args, fx)
}

#[cfg(test)]
mod tests;
