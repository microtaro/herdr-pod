//! Worker reports are scoped to a single dispatch, including when an hc terminal restarts.
use super::*;

fn labels(value: &V) -> Vec<String> {
    if value.is_null() || value == "" {
        return vec![];
    }
    value
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(value))
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string())
        })
        .collect()
}

pub fn record(db: &Store, c: &V, d: &V, kind: &str, p: &V, fx: &mut Effects) -> Result<V> {
    ensure!(!dock::closing::pending(db,c.s("id"))?,"停止中の担当です");
    let payload: V = match serde_json::from_str(p.s("payload")) {
        Ok(value) => value,
        Err(_) if kind=="heartbeat" => return Ok(json!({"ignored":true})),
        Err(_) => bail!("報告に委任番号を含む JSON が必要です"),
    };
    if kind=="heartbeat" && payload.s("dispatchId").is_empty() {
        return Ok(json!({"ignored":true}));
    }
    let dispatch = d.n("id").to_string();
    let task = d.n("item").to_string();
    ensure!(
        payload.is_object()
            && payload["dispatchId"] == dispatch
            && (kind == "heartbeat" && payload["taskId"].is_null() || payload["taskId"] == task),
        "委任番号と仕事番号が一致しません。workerShow で確認し、同じ dispatchId と taskId を添えて再送してください"
    );
    ensure!(
        c["kind"]=="worker" && d["worker"] == c["id"] && d["item"] == c["item"]
            && c["parent"] == d["parent"] && !c.yes("closed"),
        "この Worker からは報告できません"
    );
    let done = kind == "worker_done";
    let beat = kind == "heartbeat";
    if beat && (d["state"] != "running" || d["ended"].is_number() || d["start_issue"]=="unconfirmed") {
        return Ok(json!({"suppressed":true,"dispatchId":dispatch}));
    }
    if done && d["explicit_message"].is_number() && d["ended"].is_number() {
        let previous: V = serde_json::from_str(d.s("report_data"))?;
        let mid = previous.n("messageId");
        let saved = db.one("SELECT chat,mail_payload FROM messages WHERE id=? AND source=? AND mail_dispatch=?",
            params![mid,c["id"],d["id"]])?;
        ensure!(serde_json::from_str::<V>(saved.s("mail_payload"))? == payload
            && previous["body"] == p["body"] && previous["subject"] == p["subject"],
            "inactive_dispatch: すでに異なる結果を受領しています");
        return Ok(json!({"settled":true,"duplicate":true,"message":mid,"messages":[mid],
            "root":d["explicit_message"],"recipients":[saved["chat"]],"runId":d["run"],"dispatchId":d["id"]}));
    }
    ensure!(matches!(d.s("state"),"running"|"waiting") && d["ended"].is_null(),
        "inactive_dispatch: この委任は終了しました");
    let failed = payload["outcome"] == "failed";
    let subject = p.field("subject", 1000)?;
    let body = if done {
        ensure!(
            failed || payload["outcome"] == "succeeded",
            "完了報告には succeeded か failed を指定してください"
        );
        ensure!(
            !db.has(
                "SELECT 1 FROM gates WHERE requester=? AND responded IS NULL AND NOT EXISTS(SELECT 1 FROM gate_timeouts x WHERE x.gate=gates.id)",
                [d.n("id")]
            )?,
            "先に所有者の回答が必要です"
        );
        ensure!(
            !db.has(
                "SELECT 1 FROM questions WHERE origin=? AND canceled=0 AND answer IS NULL",
                [c.s("id")]
            )?,
            "未回答の質問があります"
        );
        ensure!(!db.has("SELECT 1 FROM requests WHERE chat=?1 AND state='open'
            UNION ALL SELECT 1 FROM dispatches WHERE parent=?1 AND ended IS NULL AND worker IS NOT NULL
            UNION ALL SELECT 1 FROM messages WHERE source=?1 AND role='peer' AND purpose='question'
            AND outcome='' AND delivery IN ('queued','running','sent','saved')", [c.s("id")])?,
            "未処理の質問または補助 Worker があります");
        p.field("body", 32000)?
    } else if p.s("body").is_empty() {
        subject
    } else {
        p.field("body", 32000)?
    };
    let source = c.s("id");
    let explicit = p.s("target");
    let gate_request = kind=="decision_gate";
    let direct_escalation = kind=="escalation" && !explicit.is_empty();
    let mut mailbox = mail::delivery::report_mailbox(db,d,
        gate_request || direct_escalation && explicit.starts_with("run:"))?;
    if direct_escalation || gate_request && !explicit.is_empty() {
        if direct_escalation && !explicit.starts_with("run:") && !explicit.starts_with("dispatch:") {
            ensure!(explicit==mail::delivery::receiver(db,d)?,"報告先の会話が一致しません");
            mailbox=None;
        } else {
            ensure!(mailbox.as_deref()==Some(explicit),"報告先の受信箱が一致しません");
        }
    }
    let receiver = if mailbox.as_deref().is_some_and(|m|m.starts_with("run:")) {
        db.rows("SELECT c.id FROM runs r JOIN chats c ON c.id=r.chat WHERE r.id=? AND c.closed=0",params![d["run"]])?
            .pop().map(|row|row.s("id").to_owned())
    } else {
        Some(mail::delivery::receiver(db,d)?)
    };
    ensure!(!gate_request || receiver.is_some(),"承認には計画の調整役が必要です");
    let parent = receiver.as_deref().unwrap_or(source);
    let at = now();
    let mut gate = V::Null;
    if kind == "decision_gate" {
        let question = payload.field("question", 4000)?;
        let run = d["run"].as_i64().context("承認には計画が必要です")?;
        ensure!(db.has("SELECT 1 FROM items WHERE id=? AND run=? AND state IN ('working','needs_you','waiting')",params![d["item"],run])?,"仕事が終了しました");
        let created = work::change(
            db,
            "gate.create",
            &json!({"run":run,"task":d["item"],"body":question,"options":labels(&payload["options"])}),
            None,
            fx,
        )?;
        gate = created["gate"].clone();
        db.exec(
            "UPDATE gates SET requester=? WHERE id=?",
            params![d["id"], gate],
        )?;
    }
    // The report is a new envelope but still answers this worker's brief.
    // A room may subsequently bind it to the parent's actual room request.
    let brief = db.rows("SELECT root FROM messages WHERE chat=? AND item=? AND purpose='worker' AND role IN ('owner','answer') ORDER BY id DESC LIMIT 1",params![source,d["item"]])?.pop().map(|row|row["root"].clone());
    let outbound = db.add(
        source,
        "outgoing",
        body,
        false,
        &json!({"item":d["item"],"purpose":kind,"root":brief}),
    )?;
    let m = db.one("SELECT * FROM messages WHERE id=?", [outbound])?;
    let role = if done && failed {
        "failure"
    } else if done {
        "report"
    } else {
        "notice"
    };
    let wake = receiver.is_some() && !beat && !gate_request && !p.yes("manual");
    let mid = db.add(
        parent,
        role,
        body,
        wake,
        &json!({"source":source,"reply_to":outbound,"root":brief,"item":d["item"],"purpose":kind}),
    )?;
    if done && wake {
        group::inbox::report(db, parent, d.n("id"), mid)?;
    }
    db.exec("UPDATE messages SET mail_type=?,mail_priority=?,mail_subject=?,mail_payload=?,mail_thread=?,mail_run=?,mail_dispatch=?,mailbox=?,mail_sender_dispatch=? WHERE id=?",
        params![kind,p["priority"].as_str().unwrap_or("normal"),subject,p["payload"],p["threadId"],d["run"],d["id"],mailbox,d["id"],mid])?;
    if wake {
        fx.wake.push(parent.into());
    }
    if done {
        let files = payload["filesModified"]
            .as_array()
            .filter(|a| a.iter().all(V::is_string))
            .cloned()
            .unwrap_or_default();
        let report = json!({"provenance":"worker_report","outcome":payload["outcome"],"messageId":mid,"reportedBy":source,
            "subject":subject,"body":body,"completedBy":source,"completedAt":at,"filesModified":files,"reportPath":payload["reportPath"].as_str()});
        work::report(db, c, &m, body, failed, fx)?;
        db.exec(
            "UPDATE dispatches SET explicit_message=?,report_data=?,
                 release_at=CASE WHEN NOT EXISTS(SELECT 1 FROM messages WHERE chat=dispatches.worker
                    AND delivery IN ('running','queued','held')) THEN release_at END
                 WHERE id=? AND ended IS NOT NULL",
            params![outbound, report, d["id"]],
        ).and_then(|count| {
            ensure!(count == 1,"報告の確定前に待機状態になりました");
            Ok(())
        })?;
        // A direct orchestration task is distinct from a Bot item linked
        // through origin. Only this attempt's task may settle here.
        let settled = db.exec("UPDATE items SET state=?1,reason=?2,result=?3,revision=revision+1,updated=?4
            WHERE id=?5 AND run IS NOT NULL AND (state='working' OR
                (state='waiting' AND reason=?7 AND ?8='unconfirmed'))
            AND EXISTS(SELECT 1 FROM dispatches d WHERE d.id=?6 AND d.item=items.id
                AND json_extract(d.start_facts,'$.directStart')=1
                AND (EXISTS(SELECT 1 FROM runs r WHERE r.id=items.run AND r.chat=d.parent)
                    OR EXISTS(SELECT 1 FROM task_origins o WHERE o.item=d.item AND o.pane=d.parent
                        AND json_extract(d.start_facts,'$.creatorDispatchId') IS NOT NULL)))
            AND NOT EXISTS(SELECT 1 FROM dispatches WHERE item=?5 AND id<>?6 AND
                (ended IS NULL OR (id>?6 AND depth<=(SELECT depth FROM dispatches WHERE id=?6))))
            AND NOT EXISTS(SELECT 1 FROM gates WHERE run=items.run AND answer IS NULL AND (task IS NULL OR task=?5))
            AND NOT EXISTS(SELECT 1 FROM questions WHERE item=?5 AND answer IS NULL AND canceled=0)
            AND NOT EXISTS(SELECT 1 FROM links WHERE item=?5 AND state='open')
            AND NOT EXISTS(SELECT 1 FROM requests WHERE item=?5 AND state='open')
            AND NOT EXISTS(SELECT 1 FROM peer_questions WHERE item=?5 AND finished IS NULL)",
            params![if failed {"canceled"} else {"done"},cut(body,1000),report,at,d["item"],d["id"],workers::UNCONFIRMED,d["start_issue"]])?;
        let direct:V=serde_json::from_str(d.s("start_facts")).unwrap_or_default();
        if direct.yes("directStart") && d["run"].is_i64() {
            ensure!(settled==1, "operation_unknown: 仕事の担当が変わりました。委任を照会してください");
        }
        if settled == 1 {
            let status = if failed {"canceled"} else {"done"};
            let event = work::event(db,d.n("item"),source,"state",status)?;
            db.exec("INSERT INTO journal(event,bot,title,item,state,created) SELECT ?,bot,title,id,state,? FROM items WHERE id=?",
                params![event,at,d["item"]])?;
        }
    } else {
        db.exec("UPDATE dispatches SET last_heartbeat=CASE WHEN ? THEN ? ELSE last_heartbeat END,progress_note=?,progress_updated=? WHERE id=?",params![beat,at,body,at,d["id"]])?;
    }
    Ok(
        json!({"root":outbound,"message":mid,"messages":[mid],"recipients":[receiver.as_deref().or(mailbox.as_deref())],"runId":d["run"],"dispatchId":d["id"],"gate":gate,"settled":done}),
    )
}

pub fn resume(db: &Store, run: i64, fx: &mut Effects) -> Result<()> {
    // A gate may be resolved with 'hold'. In that case resume only when the owner resumes the run.
    let ready=db.rows("SELECT g.*,d.worker,d.parent FROM gates g JOIN dispatches d ON d.id=g.requester
        JOIN runs r ON r.id=g.run JOIN chats c ON c.id=d.worker JOIN bots b ON b.id=c.bot
        WHERE g.run=? AND r.state IN ('active','draft') AND g.answer IS NOT NULL AND g.responded IS NULL
        AND NOT EXISTS(SELECT 1 FROM gate_timeouts x WHERE x.gate=g.id)
        AND d.state IN ('running','waiting') AND json_extract(d.start_facts,'$.closing') IS NULL AND c.closed=0 AND b.paused=0 AND b.archived=0
        AND NOT EXISTS(SELECT 1 FROM gates other WHERE other.run=g.run AND other.answer IS NULL AND (other.task IS NULL OR other.task=g.task))
        ORDER BY g.id",[run])?;
    for g in ready {
        let msg = format!("所有者の判断\n{}\n回答\n{}", g.s("body"), g.s("answer"));
        let mid = db.add(
            g.s("worker"),
            "owner",
            &msg,
            true,
            &json!({"source":g["parent"],"item":g["task"],"purpose":"gate"}),
        )?;
        db.exec(
            "UPDATE gates SET responded=? WHERE id=?",
            params![mid, g["id"]],
        )?;
        db.exec(
            "UPDATE dispatches SET state='running',ended=NULL,release_at=NULL WHERE id=?",
            params![g["requester"]],
        )?;
        fx.wake.push(g.s("worker").to_owned());
    }
    Ok(())
}
