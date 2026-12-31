//! Check the launch snapshot at each boundary before the chat accepts it.
//! Scheduling clocks and previous run numbers may change during a precheck.
use super::*;

fn signature(row: &V) -> String {
    hash(
        &json!([
            row["title"],
            row["prompt"],
            row["at"],
            row["days"],
            row["timezone"],
            row["catchup"],
            row["kind"],
            row["item"],
            row["chat"],
            row["dtstart"],
            row["enabled"],
            row["definition"],
            row["deadline"],
            row["grace"]
        ])
        .to_string(),
    )
}
pub(crate) fn target_failure(db: &Store, job: &V) -> Result<Option<&'static str>> {
    let def = super::definition(job).unwrap_or_default();
    let Some(bot) = def["bot"]["botId"].as_str() else {
        return Ok(None);
    };
    if !db.features()?.bots {
        return Ok(Some("botsOff"));
    }
    let Some(b) = db
        .rows("SELECT paused,archived,home FROM bots WHERE id=?", [bot])?
        .pop()
    else {
        return Ok(Some("botMissing"));
    };
    if b.yes("archived") {
        return Ok(Some("botMissing"));
    }
    if b.yes("paused") {
        return Ok(Some("botPaused"));
    }
    if !Path::new(b.s("home")).is_dir() {
        return Ok(Some("botFolderMissing"));
    }
    let c = db.chat(job.s("chat"))?;
    if c["bot"] != bot || c.yes("closed") {
        return Ok(Some("destinationChanged"));
    }
    if !Path::new(c.s("cwd")).is_dir() {
        return Ok(Some("botFolderMissing"));
    }
    Ok(None)
}
pub(crate) fn refusal(code: &str) -> &'static str {
    match code {
        "botsOff" => "このホストの Bots は停止中です",
        "botMissing" => "予定のボットがありません",
        "botPaused" => "予定のボットが一時停止中です",
        "botFolderMissing" => "予定のボットの作業場所がありません",
        "destinationChanged" => "予定の会話が変わりました",
        _ => "実行する会話または作業場所を確認できません",
    }
}

pub(crate) fn snapshot(db: &Store, j: &V, chat: &str, body: &str) -> Result<V> {
    let mut spec = j.clone();
    if j["kind"] == "normal" {
        let c = db.chat(chat)?;
        let row = db.one("SELECT * FROM schedules WHERE id=?", [j.n("id")])?;
        let owner = db.bot(c.s("bot"))?;
        spec["dispatch"] = json!({"definition":signature(&row),"bot":c["bot"],"cwd":c["cwd"],
            "session":chat,"agent":c["agent"],"model":c["model"],"effort":c["agent_effort"],"permission":owner["permission"],"chatPermission":c["permission_choice"],
            "fingerprint":queue::fingerprint(chat,body,&json!([]))});
        if spec["instruction"].is_null() {
            spec["instruction"] = row["prompt"].clone();
        }
    }
    Ok(spec)
}
// The queue and its execution move together. Never bless edits made to the
// source, or a more permissive target, as part of a change of Home.
pub(crate) fn move_home(db:&Store,old:&V,new:&V,mid:i64,mut spec:V)->Result<()>{
    let check=&spec["dispatch"];
    if !check.is_object(){return Ok(())}
    let Some(row)=db.rows("SELECT e.job,e.admitted_fingerprint,m.body,m.attachments
        FROM executions e JOIN messages m ON m.id=e.message AND e.chat=m.chat
        WHERE e.chat=? AND e.message=? AND e.status IS NULL AND m.delivery IN ('queued','held')",
        params![old["id"],mid])?.pop() else{return Ok(())};
    let Some(mut schedule)=db.rows("SELECT * FROM schedules WHERE id=? AND chat=?",
        params![row["job"],old["id"]])?.pop() else{return Ok(())};
    let owner=db.bot(old.s("bot"))?;
    let files:V=serde_json::from_str(row.s("attachments"))?;
    let before=queue::fingerprint(old.s("id"),row.s("body"),&files);
    let def:V=serde_json::from_str(spec.s("definition"))?;
    if check["definition"]!=signature(&schedule) || check["fingerprint"]!=before
        || check["session"]!=old["id"] || check["bot"]!=old["bot"] || check["cwd"]!=old["cwd"]
        || old["cwd"]!=new["cwd"] || check["permission"]!=owner["permission"]
        || check["chatPermission"]!=old["permission_choice"] || old["permission_choice"]!=new["permission_choice"]
        || check["agent"]!=old["agent"] || check["agent"]!=new["agent"] || check["model"]!=old["model"]
        || check["model"]!=new["model"] || check["effort"]!=old["agent_effort"] || check["effort"]!=new["agent_effort"]
        || def["bot"]["botId"]!=new["bot"] || !def["bot"]["chat"].is_null()
        || !matches!(def["bot"].s("runsIn"),"chat"|"new")
        || row["admitted_fingerprint"].is_string() && row["admitted_fingerprint"]!=before {return Ok(())}
    schedule["chat"]=new["id"].clone();
    let after=queue::fingerprint(new.s("id"),row.s("body"),&files);
    spec["chat"]=new["id"].clone();
    spec["dispatch"]["definition"]=json!(signature(&schedule));
    spec["dispatch"]["session"]=new["id"].clone();
    spec["dispatch"]["fingerprint"]=json!(after);
    db.exec("UPDATE executions SET spec=?,admitted_fingerprint=CASE WHEN admitted_fingerprint IS NOT NULL THEN ? END
        WHERE message=? AND chat=?",params![spec,after,mid,old["id"]])?;
    Ok(())
}

// A chat already orders its own queue. Distinct chats can start in parallel,
// so keep later sends behind the earlier launch until it is settled. Never
// wait for the reply or hold the write transaction while a precheck runs.
pub(crate) fn earlier_delivery(db: &Store, mid: i64) -> Result<bool> {
    db.has("SELECT 1 FROM executions current JOIN executions prior
        ON prior.job=current.job AND prior.id<current.id AND prior.chat!=current.chat
        JOIN messages m ON m.id=prior.message AND m.chat=prior.chat
        JOIN chats old ON old.id=prior.chat JOIN chats active ON active.id=current.chat AND active.bot=old.bot
        WHERE current.message=? AND current.ack_at IS NULL AND current.status IS NULL
        AND prior.ack_at IS NULL AND prior.status IS NULL AND m.delivery IN ('running','queued')
        AND NOT EXISTS(SELECT 1 FROM queue_cards q WHERE q.message=m.id AND (q.held=1 OR q.paused IS NOT NULL))",
        [mid])
}
pub(crate) fn valid(db: &Store, c: &V, mid: i64) -> Result<bool> {
    let Some(row)=db.rows("SELECT e.job,e.spec,e.status,e.ack_at,e.admitted_fingerprint,m.chat,m.body,m.attachments,m.delivery,m.purpose,
        EXISTS(SELECT 1 FROM resends r WHERE r.execution=e.id AND r.message=e.message) AS resent
        FROM executions e JOIN messages m ON m.id=e.message AND m.chat=e.chat WHERE e.message=? AND m.chat=?",params![mid,c["id"]])?.pop() else {
        // Maintenance messages may have no execution row.
        return db.has("SELECT 1 FROM messages WHERE id=? AND role='automation' AND delivery IN ('queued','running')
            AND purpose!='normal'",[mid]);
    };
    if !matches!(row.s("delivery"), "queued" | "running") {
        return Ok(false);
    }
    if row["spec"].is_null() {
        return Ok(matches!(row.s("purpose"), "look" | "tidy" | "checkback"));
    }
    let spec: V = serde_json::from_str(row.s("spec"))?;
    let check = &spec["dispatch"];
    if check.is_null() {
        return Ok(true);
    }
    let fingerprint = queue::fingerprint(
        row.s("chat"),
        row.s("body"),
        &serde_json::from_str(row.s("attachments"))?,
    );
    let current = db.chat(c.s("id"))?;
    let code=if check["fingerprint"]!=fingerprint || row["admitted_fingerprint"].is_string() && row["admitted_fingerprint"]!=fingerprint{
        "inputChanged"
    }else if current["bot"]!=check["bot"] || current["cwd"]!=check["cwd"] || current["id"]!=check["session"] ||
        current["permission_choice"]!=check["chatPermission"] || db.ready(&current).is_err() ||
        !Path::new(current.s("cwd")).is_dir() || db.bot(current.s("bot"))?["permission"]!=check["permission"]{
        "destinationChanged"
    }else if row["ack_at"].is_number(){
        // A cancellation after this point withdraws only the result observer.
        return Ok(true);
    }else if row["status"]=="canceled"{
        db.exec("UPDATE messages SET delivery='canceled',finished=?,error='受付前に実行が取り消されました' WHERE id=? AND delivery IN ('queued','running')",params![now(),mid])?;
        return Ok(false);
    }else if !row["status"].is_null(){
        return Ok(false);
    }else if !db.features()?.automations || !db.features()?.bots {
        "featureDisabled"
    }else if db.rows("SELECT * FROM schedules WHERE id=?",[row.n("job")])?.first().map_or_else(
        // Completed waits retire their schedule but retain the chat receipt.
        // Explicit deletion removes that receipt too.
        || !(row.yes("resent") && spec["deadline"].is_number()),
        |j|check["definition"]!=signature(j)){
        "automationChanged"
    }else if guard::authorize(db,&current,None).is_err() ||
        spec["item"].is_number() && !db.has("SELECT 1 FROM items WHERE id=? AND chat=? AND personal=0 AND state NOT IN ('done','canceled')",params![spec["item"],spec["chat"]])?{
        "destinationChanged"
    }else{return Ok(true)};
    let reason = match code {
        "automationChanged" => "受付前に予定が変わりました",
        "inputChanged" => "受付時の本文と一致しません",
        "featureDisabled" => "自動実行が停止中です",
        _ => "受付前に実行先か権限が変わりました",
    };
    db.exec("UPDATE executions SET status=?,spec=json_set(spec,'$.errorCode',?) WHERE message=? AND status IS NULL",
        params![if code=="inputChanged"{"dispatch_failed"}else{"skipped_unavailable"},code,mid])?;
    db.exec("UPDATE messages SET delivery='failed',finished=?,error=? WHERE id=? AND delivery IN ('queued','running')",params![now(),reason,mid])?;
    Ok(false)
}

// Retention concerns execution summaries only. Keep pending inputs and the
// conversation itself, including replies, independently of this bound.
pub(crate) fn prune(db: &Store, job: i64) -> Result<()> {
    db.exec("WITH candidates AS (
      SELECT e.id,e.created,e.scheduled_for,e.status,
        CASE WHEN m.delivery IN ('queued','running','held') THEN 1 ELSE 0 END protected
      FROM executions e JOIN messages m ON m.id=e.message WHERE e.job=?1),
    ranked AS (
      SELECT *,sum(protected) OVER () reserved,
        row_number() OVER (PARTITION BY protected,status='skipped_precheck' ORDER BY created DESC,scheduled_for DESC,id DESC) position
      FROM candidates),
    retained AS (
      SELECT id,reserved,row_number() OVER (ORDER BY created DESC,scheduled_for DESC,id DESC) seq
      FROM ranked WHERE protected=0 AND (status IS NOT 'skipped_precheck' OR position<=10))
    DELETE FROM executions WHERE job=?1 AND id IN (
      SELECT id FROM retained WHERE seq>100-reserved
      UNION ALL SELECT id FROM ranked WHERE protected=0 AND status='skipped_precheck' AND position>10)",[job])?;
    Ok(())
}

// Mask before clipping, so a cut cannot hide half of a credential from a
// detector. This copy is for posting. The execution keeps the original output.
pub(crate) fn post_body(body: &str) -> String {
    const LIMIT: usize = 8192;
    if body.len() <= LIMIT {
        return body.to_owned();
    }
    let sensitive = sharing::secret_lines(body);
    let text = body
        .split('\n')
        .enumerate()
        .map(|(n, line)| {
            if sensitive.contains(&(n + 1)) {
                "[非表示]"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if text.len() <= LIMIT {
        return text;
    }
    const NOTE: &str = "\n\n（以下省略。全文は実行履歴に保存されています。）";
    let mut room = LIMIT - NOTE.len() - 4;
    loop {
        while !text.is_char_boundary(room) {
            room -= 1;
        }
        let mut kept = &text[..room];
        if let Some(end) = kept.rfind('\n')
            && end > room * 9 / 10
        {
            kept = &kept[..end];
        }
        let kept = kept.trim_end();
        let mut fence = "";
        for line in kept.lines().map(str::trim_start) {
            if fence.is_empty() {
                if line.starts_with("```") || line.starts_with("~~~") {
                    let mark = line.as_bytes()[0] as char;
                    fence = &line[..line.len() - line.trim_start_matches(mark).len()];
                }
            } else if line.starts_with(fence)
                && line
                    .trim_end()
                    .trim_matches(fence.as_bytes()[0] as char)
                    .is_empty()
            {
                fence = "";
            }
        }
        if fence.is_empty() {
            return format!("{kept}{NOTE}");
        }
        let needed = kept.len() + 1 + fence.len() + NOTE.len();
        if needed <= LIMIT {
            return format!("{kept}\n{fence}{NOTE}");
        }
        room = room.saturating_sub(needed - LIMIT);
    }
}
