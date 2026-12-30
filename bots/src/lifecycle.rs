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
    let payload: V =
        serde_json::from_str(p.s("payload")).context("報告に委任番号を含む JSON が必要です")?;
    let dispatch = d.n("id").to_string();
    let task = d.n("item").to_string();
    ensure!(
        payload.is_object()
            && payload["dispatchId"] == dispatch
            && (kind == "heartbeat" && payload["taskId"].is_null() || payload["taskId"] == task),
        "委任番号と仕事番号が一致しません"
    );
    ensure!(
        d["worker"] == c["id"]
            && c["parent"] == d["parent"]
            && matches!(d.s("state"), "running" | "waiting"),
        "この Worker からは報告できません"
    );
    let done = kind == "worker_done";
    let beat = kind == "heartbeat";
    let failed = payload["outcome"] == "failed";
    let subject = p.field("subject", 1000)?;
    let body = if done {
        ensure!(
            failed || payload["outcome"] == "succeeded",
            "完了報告には succeeded か failed を指定してください"
        );
        ensure!(
            !db.has(
                "SELECT 1 FROM gates WHERE requester=? AND responded IS NULL",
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
        p.field("body", 32000)?
    } else if p.s("body").is_empty() {
        subject
    } else {
        p.field("body", 32000)?
    };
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
    let source = c.s("id");
    let receiver = mail::delivery::receiver(db, d)?;
    let parent = receiver.as_str();
    // The report is a new envelope but still answers this worker's brief.
    // A room may subsequently bind it to the parent's actual room request.
    let brief = db.rows("SELECT root FROM messages WHERE chat=? AND item=? AND purpose='worker' AND role='owner' ORDER BY id DESC LIMIT 1",params![source,d["item"]])?.pop().map(|row|row["root"].clone());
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
    let wake = !beat && kind != "decision_gate" && !p.yes("manual");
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
    db.exec("UPDATE messages SET mail_type=?,mail_priority=?,mail_subject=?,mail_payload=?,mail_thread=?,mail_run=?,mail_dispatch=? WHERE id=?",
        params![kind,p["priority"].as_str().unwrap_or("normal"),subject,p["payload"],p["threadId"],d["run"],d["id"],mid])?;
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
            "UPDATE dispatches SET explicit_message=?,report_data=? WHERE id=?",
            params![outbound, report, d["id"]],
        )?;
    } else {
        db.exec("UPDATE dispatches SET last_heartbeat=CASE WHEN ? THEN ? ELSE last_heartbeat END,progress_note=?,progress_updated=? WHERE id=?",params![beat,at,body,at,d["id"]])?;
    }
    Ok(
        json!({"root":outbound,"message":mid,"messages":[mid],"recipients":[parent],"runId":d["run"],"dispatchId":d["id"],"gate":gate,"settled":done}),
    )
}

pub fn resume(db: &Store, run: i64, fx: &mut Effects) -> Result<()> {
    // A gate may be resolved with 'hold'. In that case resume only when the owner resumes the run.
    let ready=db.rows("SELECT g.*,d.worker,d.parent FROM gates g JOIN dispatches d ON d.id=g.requester
        JOIN runs r ON r.id=g.run JOIN chats c ON c.id=d.worker JOIN bots b ON b.id=c.bot
        WHERE g.run=? AND r.state IN ('active','draft') AND g.answer IS NOT NULL AND g.responded IS NULL
        AND d.state IN ('running','waiting') AND c.closed=0 AND b.paused=0 AND b.archived=0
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
