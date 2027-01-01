use super::*;

pub fn worker_rows(db: &Store) -> Result<Vec<V>> {
    let mut rows=db.rows("SELECT request AS requestId,item,member,state,stopped,finished,error,observation,observed,reachable,response IS NOT NULL AS responding,response_error AS responseError FROM peer_questions WHERE item IS NOT NULL AND finished IS NULL ORDER BY rowid DESC",[])?;
    for r in &mut rows {
        r["member"] = roster::public(serde_json::from_str(r.s("member"))?);
        if r["observation"].is_string() {
            r["observation"] = serde_json::from_str(r.s("observation"))?;
        }
    }
    Ok(rows)
}

pub(super) fn reserve(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db,p)?;
    let id = p.n("item");
    let row = db.one("SELECT * FROM items WHERE id=?", [id])?;
    ensure!(
        p["revision"].is_null() || p["revision"] == row["revision"],
        "仕事が更新されました"
    );
    db.ready(&db.chat(row.s("chat"))?)?;
    ensure!(
        !row.yes("personal")
            && !matches!(row.s("state"), "done" | "canceled")
            && work::allowed(db, &row)?,
        "先行の仕事・承認・実行状態を確認してください"
    );
    ensure!(!db.has("SELECT 1 FROM peer_questions WHERE item=?1 AND finished IS NULL UNION ALL SELECT 1 FROM dispatches WHERE item=?1 AND state IN ('running','waiting')",[id])?,"すでに依頼中です");
    let host = servers::lookup(db, p.field("environmentId", 64)?)?;
    let member = json!({"environmentId":host["environmentId"],"computer":host["name"],"botId":p.field("botId",128)?,"chatSessionId":p.field("chatSessionId",128)?,"name":p.field("name",256)?});
    let request = uid();
    let brief = if p.s("body").trim().is_empty() {
        row.s("goal")
    } else {
        p.s("body")
    };
    let body = if brief.is_empty() {
        row.s("title")
    } else {
        brief
    };
    let envelope = json!({"requestId":request,"origin":servers::identity(db)?,"kind":"worker","answerProtocol":mail::later::PROTOCOL,"botId":member["botId"],"chatSessionId":member["chatSessionId"],"body":mask(db,text(body,48000)?),"title":mask(db,row.s("title"))});
    enqueue(db,id,&member,&envelope,body)
}

pub(super) fn enqueue(db:&Store,id:i64,member:&V,envelope:&V,body:&str)->Result<V>{
    let request=envelope.field("requestId",64)?;
    db.exec(
        "INSERT INTO peer_questions(request,item,address,member,envelope,requested) VALUES(?,?,?,?,?,?)",
        params![request, id, roster::address(member), member, envelope,now()],
    )?;
    db.exec("UPDATE items SET state='working',reason='',snoozed=0,updated=?,revision=revision+1 WHERE id=?",params![now(),id])?;
    work::event(
        db,
        id,
        "owner",
        "peer.delegated",
        &format!("{} / {}\n{}", member.s("computer"), member.s("name"), body),
    )?;
    Ok(
        json!({"requestId":request,"dispatchId":format!("peer:{request}"),"item":id,"state":"sending"}),
    )
}
pub(super) fn complete(db: &Store, q: &V, reply: &V, error: Option<&str>) -> Result<()> {
    let id = q.n("item");
    let m: V = serde_json::from_str(q.s("member"))?;
    let by = format!("{} / {}", m.s("computer"), m.s("name"));
    let body = error.unwrap_or_else(|| reply.s("answer"));
    work::event(
        db,
        id,
        &by,
        if error.is_some() {
            "peer.failed"
        } else {
            "peer.report"
        },
        body,
    )?;
    db.exec("UPDATE items SET state='needs_you',reason=?,updated=?,revision=revision+1,checked=0 WHERE id=? AND state='working'",
        params![if error.is_some(){"別のサーバーでの作業が停止しました"}else{"別のサーバーから報告が届きました"},now(),id])?;
    Ok(())
}
pub(super) fn stop(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db,p)?;
    let key = p.field("requestId", 64)?;
    let row = db.one(
        "SELECT * FROM peer_questions WHERE request=? AND item IS NOT NULL AND finished IS NULL",
        [key],
    )?;
    let member:V=serde_json::from_str(row.s("member"))?;
    let status:V=serde_json::from_str(row.s("observation")).unwrap_or_default();
    ensure!(p["workerEnvironment"].is_null() || p["workerEnvironment"]==member["environmentId"],
        "Worker の実行先が変わりました");
    ensure!(!status.yes("keepOpen"),"terminal_kept_open: 実行先で保持を解除してください");
    if row["started"].is_null() {
        db.exec("UPDATE peer_questions SET stopped=1,finished=?,state='failed',error='送信前に停止しました' WHERE request=?",params![now(),key])?;
        complete(db, &row, &V::Null, Some("送信前に停止しました"))?;
    } else {
        db.exec(
            "UPDATE peer_questions SET stopped=1,due=0,response=NULL WHERE request=?",
            [key],
        )?;
    }
    Ok(json!({"ok":true}))
}
pub(super) fn cancel(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let Some(row) = delivery::receipt(db, p)? else {
        return Ok(json!({"received":false}));
    };
    let did = row["dispatch"]
        .as_i64()
        .context("この依頼は Worker ではありません")?;
    if let Some(work) = db
        .rows(
            "SELECT * FROM dispatches WHERE id=? AND state IN ('running','waiting')",
            [did],
        )?
        .first()
    {
        if dock::user_kept(work) {
            let mut current=status(db,did)?;
            current["stopRefused"]=json!("terminal_kept_open");
            return Ok(current);
        }
        let children=dock::stop_tree(db, work.s("worker"), fx)?;
        let mut current=status(db,did)?;
        current["children"]=json!(children);
        return Ok(current);
    }
    status(db, did)
}
pub(super) fn status(db: &Store, did: i64) -> Result<V> {
    let Some(d)=db.rows("SELECT state,summary,worker,parent,created,ended,progress_note,progress_updated,kept,start_facts,
        EXISTS(SELECT 1 FROM worker_rest w WHERE w.dispatch=dispatches.id) AS idle
        FROM dispatches WHERE id=?",[did])?.pop()else{
        return Ok(json!({"received":true,"finished":true,"error":"相手の仕事が削除されました"}))
    };
    let mut result = json!({"received":true,"finished":!matches!(d.s("state"),"running"|"waiting"),"dispatchId":did});
    let mut observed = json!({"dispatchId":did,"keepOpen":dock::user_kept(&d),"worker":d["worker"],"state":d["state"],"created":d["created"],"ended":d["ended"],
        "progress":mask(db,d.s("progress_note")),"progressUpdated":d["progress_updated"],"idle":d.yes("idle")});
    if !result.yes("finished") {
        if let Some(q)=db.rows("SELECT id,body FROM messages WHERE chat=? AND source=? AND mail_dispatch=? AND role='peer' AND purpose='question' AND outcome='' AND delivery IN ('saved','sent','queued') ORDER BY id LIMIT 1",params![d["parent"],d["worker"],did])?.pop(){
            observed["question"]=json!({"message":q["id"],"body":mask(db,q.s("body"))});
        }
        if observed["question"].is_null() && let Some(mut answered)=mail::later::observed(db,did)? {
            answered["body"]=json!(mask(db,answered.s("body")));
            observed["answeredQuestion"]=answered;
        }
        observed["approval"] = json!(db.has(
            "SELECT 1 FROM approvals WHERE chat=? AND state='open'",
            params![d["worker"]]
        )?);
    }
    result["observation"] = observed;
    if d["state"] == "reported" {
        result["answer"] = json!(mask(db, d.s("summary")));
    } else if result.yes("finished") {
        result["error"] = json!(if d.s("summary").is_empty() {
            d.s("state").to_owned()
        } else {
            mask(db, d.s("summary"))
        });
    }
    Ok(result)
}

// A reply is committed at the sender before delivery. Only resend it to the exact
// question that the worker's server reported. That server checks the body on replay.
pub(super) fn respond(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db,p)?;
    let request = p.field("requestId", 64)?;
    let row=db.one("SELECT * FROM peer_questions WHERE request=? AND item IS NOT NULL AND stopped=0 AND finished IS NULL",[request])?;
    let member:V=serde_json::from_str(row.s("member"))?;
    ensure!(p["workerEnvironment"].is_null() || p["workerEnvironment"]==member["environmentId"],
        "Worker の実行先が変わりました");
    let observed: V = serde_json::from_str(row.s("observation"))?;
    let body = mask(db, p.field("body", 10000)?);
    let mut response = json!({"message":p["message"],"body":body});
    ensure!(p["message"].is_i64(),"質問を確認してください");
    if p["message"]!=observed["question"]["message"] {
        let previous=&observed["answeredQuestion"];
        ensure!(previous["message"]==p["message"] && p["afterAnswer"].is_i64()
            && p["generation"].is_i64() && p["afterAnswer"]==previous["afterAnswer"]
            && p["generation"]==previous["generation"],
            "consumer_fenced: 質問が変わりました。最新の状態を確認してください");
        response["generation"]=previous["generation"].clone();
        response["afterAnswer"]=previous["afterAnswer"].clone();
    } else {
        ensure!(p["generation"].is_null() && p["afterAnswer"].is_null(),"consumer_fenced");
    }
    if row["response"].is_string() {
        ensure!(
            row.s("response") == response.to_string(),
            "送信中の回答があります"
        );
    } else {
        db.exec(
            "UPDATE peer_questions SET response=?,response_error=NULL,unread=0,due=0 WHERE request=?",
            params![response, request],
        )?;
        work::event(db, row.n("item"), "owner", "peer.reply", &body)?;
    }
    Ok(json!({"ok":true,"requestId":request,"state":"sending"}))
}
pub(super) fn answer(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let receipt = delivery::receipt(db, p)?.context("依頼がありません")?;
    let did = receipt["dispatch"]
        .as_i64()
        .context("Worker の依頼を指定してください")?;
    let row=db.one("SELECT d.parent FROM messages m JOIN dispatches d ON d.id=m.mail_dispatch WHERE d.id=? AND d.worker=m.source AND d.parent=m.chat AND m.id=? AND m.role='peer' AND m.purpose='question' AND (d.state IN ('running','waiting') OR m.outcome='answered')",params![did,p["message"]])?;
    let relay=if p["afterAnswer"].is_null() && p["generation"].is_null() {None} else {
        Some(mail::later::Relay{dispatch:did,generation:p["generation"].as_i64().context("consumer_fenced")?,
            after:p["afterAnswer"].as_i64().context("consumer_fenced")?})
    };
    let posted=mail::reply::apply_inner(db,&db.chat(row.s("parent"))?,
        &json!({"chat":row["parent"],"message":p["message"],"body":p.field("body",10000)?}),fx,relay.as_ref())?;
    let mut result = status(db, did)?;
    result["responded"] = json!(true);
    result["duplicate"]=posted["duplicate"].clone();
    Ok(result)
}
