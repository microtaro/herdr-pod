//! Scheduled and one-shot runs. Each execution retains its own launch snapshot.
//! Only the owner's local automation.create/update path may set a precheck.
use super::*;
mod launch;
pub(crate) mod notes;
mod receipt;
pub(crate) mod usage;
const KEYS: &[&str] = &[
    "precheck",
    "agentId",
    "extraAgentArgs",
    "launchSetupPatch",
    "runContext",
    "sourceContext",
    "bot",
    "once",
    "repo",
    "workspace",
    "workspaceMode",
    "baseBranch",
    "setupDecision",
    "setupTrustHash",
    "reuseSession",
    "timezoneExplicit",
    "missedRunGraceMinutes",
    "runsInDefault",
    "waitInCallerChat",
];

fn definition(row: &V) -> Result<V> {
    if let Some(s) = row["definition"].as_str() {
        Ok(serde_json::from_str(s)?)
    } else {
        Ok(json!({}))
    }
}
fn chat_id(db: &Store, key: &str) -> Result<V> {
    let id = arguments::chat(db, key)?;
    db.chat(id.as_str().context("会話を確認してください")?)
}
fn local_owner(p: &V) -> Result<()> {
    for k in ["expectedOwner", "destination"] {
        ensure!(
            p[k].is_null() || p[k]["selector"]["kind"] == "self",
            "予定を実行するホストが違います"
        );
    }
    ensure!(
        p["selector"].is_null() || matches!(p["selector"].s("kind"), "self" | "orphan"),
        "ホストを確認してください"
    );
    Ok(())
}
pub fn normalize(db: &Store, op: &str, p: &mut V) -> Result<()> {
    local_owner(p)?;
    if op == "automation.runs" {
        ensure!(
            p["execution"].is_null() || p["job"].is_number(),
            "実行履歴には予定の ID も必要です"
        );
    }
    if !matches!(op, "automation.create" | "automation.update") {
        return Ok(());
    }
    let editing = op.ends_with("update");
    let mut def = json!({});
    let patch = if editing {
        let row = db.one("SELECT * FROM schedules WHERE id=?", [p.n("job")])?;
        ensure!(
            p["expectedVersion"].is_null() || p["expectedVersion"] == row["version"],
            "予定が更新されています。開き直してください"
        );
        def = definition(&row)?;
        if let Some(mode) = p["expectedWorkspaceMode"].as_str() {
            ensure!(
                mode == def["workspaceMode"].as_str().unwrap_or("existing"),
                "予定の作業場所が変更されました"
            );
        }
        let patch = if p["updates"].is_object() {
            p["updates"].clone()
        } else {
            p.clone()
        };
        if p["updates"].is_object() {
            ensure!(
                [
                    "id",
                    "job",
                    "chat",
                    "definition",
                    "creationKey",
                    "creation_key",
                    "version",
                    "kind"
                ]
                .iter()
                .all(|k| patch[*k].is_null()),
                "予定の対象は変更できません"
            );
        }
        for k in [
            "title", "prompt", "at", "days", "timezone", "dtstart", "kind", "chat", "item",
            "enabled", "catchup",
        ] {
            p[k] = if let Some(v) = patch.get(k) {
                v.clone()
            } else if matches!(k, "enabled" | "catchup") {
                json!(row.yes(k))
            } else {
                row[k].clone()
            };
        }
        // A client may resend its own default on every edit. A zone explicitly
        // named by the owner survives until another named choice replaces it.
        if def.yes("timezoneExplicit") && !patch.yes("timezoneExplicit") {
            p["timezone"] = row["timezone"].clone();
        }
        p["reschedule"] = json!(
            patch["rrule"].is_string()
                || patch["dtstart"].is_number()
                || ["days", "at", "timezone"]
                    .iter()
                    .any(|key| p[*key] != row[*key])
                || p.yes("enabled") != row.yes("enabled")
        );
        if patch["name"].is_string() {
            p["title"] = V::Null;
            p["name"] = patch["name"].clone();
        }
        if patch["rrule"].is_string() {
            p["rrule"] = patch["rrule"].clone();
        }
        p["previousVersion"] = row["version"].clone();
        patch
    } else {
        ensure!(p["job"].is_null(), "新しい予定には ID を付けないでください");
        p.clone()
    };
    if op == "automation.create" && p["rrule"].is_string() {
        if p["enabled"].is_null() {
            p["enabled"] = json!(true);
        }
        if patch["missedRunGraceMinutes"].is_null() {
            def["missedRunGraceMinutes"] = json!(720);
        }
    }
    let previous_agent = def["agentId"].clone();
    if editing {
        let moved = ["workspace", "workspaceMode", "repo"]
            .iter()
            .any(|k| patch.get(k).is_some());
        ensure!(
            if def["bot"].is_object() {
                !moved
            } else {
                patch["bot"].is_null()
            },
            "ボットとプロジェクトの間では予定を移せません"
        );
        ensure!(
            !(def["workspaceMode"] == "existing"
                && patch["repo"].is_string()
                && patch["workspace"].is_null()
                && patch["workspaceMode"] != "new_per_run"),
            "既存の作業場所でリポジトリだけを変更できません"
        );
        if patch["bot"].is_object() {
            def.as_object_mut().unwrap().remove("agentId");
        }
    }
    for k in KEYS {
        if let Some(val) = patch.get(*k) {
            if val.is_null() {
                def.as_object_mut().unwrap().remove(*k);
            } else {
                def[*k] = val.clone();
            }
        }
    }
    ensure!(
        matches!(def.s("workspaceMode"), "" | "existing" | "new_per_run"),
        "作業場所を選んでください"
    );
    launch::patch(&mut def, &patch, &previous_agent)?;
    if let Some(s) = def["missedRunGraceMinutes"].as_i64() {
        ensure!(s > 0, "猶予時間は1分以上です");
    }
    if !def["precheck"].is_null() {
        def["precheck"].field("command", 16000)?;
        let n = def["precheck"]["timeoutSeconds"]
            .as_i64()
            .unwrap_or(60)
            .clamp(1, 600);
        def["precheck"]["timeoutSeconds"] = json!(n);
    }
    if def["once"].is_object() && (!editing || patch.get("dtstart").is_some()) {
        // The upstream event-only schedule uses midnight on 9999-01-01 UTC.
        // A local one-shot has a deadline in place of an external event.
        ensure!(
            def["bot"].is_object() && p.n("dtstart") >= 253_370_764_800_000,
            "一度だけ待つ予定はボット用です。繰り返し予定とは併用できません"
        );
        let by = def["once"].n("by");
        let created = if editing {
            db.one("SELECT created_at FROM schedules WHERE id=?", [p.n("job")])?
                .n("created_at")
        } else {
            now()
        };
        ensure!(
            by > created && by <= created + 360 * 86_400_000,
            "期限は作成後360日以内で指定してください"
        );
    }
    let caller = if let Some(c) = p["callerSessionId"].as_str() {
        let c = chat_id(db, c)?;
        ensure!(
            c["kind"] != "worker" && !c.yes("closed"),
            "実行元の会話を確認してください"
        );
        p["caller"] = c["id"].clone();
        Some(c)
    } else {
        None
    };
    if def["bot"].is_object() {
        let target = &def["bot"];
        let bot = db.bot(target.field("botId", 128)?)?;
        let in_chat = matches!(target.s("runsIn"), "chat");
        ensure!(
            in_chat || target["runsIn"] == "new",
            "新規または指定会話を選んでください"
        );
        ensure!(
            matches!(target.s("resultsTo"), "chat" | "owner" | "thread" | "none"),
            "ローカルの結果表示先を選んでください"
        );
        let use_caller = def.yes("runsInDefault")
            || def["once"].is_object()
                && (def.yes("waitInCallerChat") || in_chat && target["chat"].is_null());
        let chat = if use_caller && caller.as_ref().is_some_and(|c| c["bot"] == bot["id"]) {
            let c = caller.clone().unwrap();
            def["bot"]["runsIn"] = json!("chat");
            def["bot"]["chat"] = json!({"sessionId":c["id"],"title":c["title"]});
            c
        } else if let Some(id) = target["chat"]["sessionId"].as_str().filter(|_| in_chat) {
            chat_id(db, id)?
        } else {
            db.one(
                "SELECT * FROM chats WHERE bot=? AND kind='home'",
                [bot.s("id")],
            )?
        };
        ensure!(
            chat["bot"] == bot["id"] && !chat.yes("closed"),
            "予定の Bot と会話が違います"
        );
        if chat["room"].is_string()
            && let Some(ref from) = caller
        {
            ensure!(
                from["room"] == chat["room"],
                "別のグループでは登録できません"
            );
        }
        p["chat"] = chat["id"].clone();
    } else if p["chat"].is_null()
        && let Some(c) = caller
    {
        p["chat"] = c["id"].clone();
    }
    launch::target(db, &mut def, p)?;
    let standalone = p["chat"].is_null() && def.yes("projectOnly");
    let (c, b) = if standalone {
        ensure!(
            p["item"].is_null() && def["bot"].is_null() && p["callerSessionId"].is_null(),
            "プロジェクトの実行先を確認してください"
        );
        let agent = launch::local(def["agentId"].as_str().unwrap_or("codex"));
        (
            json!({"agent":agent,"model":""}),
            json!({"agent":agent,"model":"","permission":"standard"}),
        )
    } else {
        let c = db.chat(p.s("chat"))?;
        let b = db.bot(c.s("bot"))?;
        (c, b)
    };
    if def.yes("projectOnly") {
        ensure!(
            p["callerSessionId"].is_null()
                && def["bot"].is_null()
                && (standalone || c.s("bot").starts_with("project:")),
            "プロジェクト単独の予定は所有者が設定してください"
        );
    }
    let planned = launch::choices(&def, &c, &b)?;
    ensure!(
        c["agent"] == planned["agent"]
            || def["bot"]["runsIn"] == "new"
            || def["workspaceMode"] == "new_per_run"
            || def["workspace"].is_string(),
        "予定の Agent と会話の担当が異なります"
    );
    if def["workspaceMode"] == "new_per_run" {
        ensure!(p["item"].is_null(), "仕事の会話を選んでください");
    }
    if let Some(key) = p["creationKey"].as_str() {
        text(key, 512)?;
    }
    p["jobDefinition"] = def;
    Ok(())
}
// The scheduler and execution log use one local identity per project and agent.
// It has no Home chat, login, roster entry, tools, maintenance or delegation.
fn project_account(db: &Store, d: &V) -> Result<String> {
    let root = d.field("projectId", 4096)?;
    let agent = launch::local(d["agentId"].as_str().unwrap_or("codex"));
    provider::validate(agent)?;
    let key = hash(&json!([root, agent]).to_string());
    let id = format!("project:{key}");
    if let Some(c) = db
        .rows("SELECT id FROM chats WHERE bot=? AND kind='chat'", [&id])?
        .pop()
    {
        return Ok(c.s("id").to_owned());
    }
    let dir = db.root.join("automation-projects").join(&key[..24]);
    fs::create_dir_all(dir.join("skills"))?;
    fs::create_dir_all(dir.join("memory"))?;
    ensure!(dir.resolved()? == dir, "予定の保存先を確認してください");
    for file in ["SOUL.md", "MEMORY.md"] {
        if !dir.join(file).exists() {
            atomic(&dir.join(file), "")?;
        }
    }
    let name = format!("Project {}", &key[..18]);
    db.exec("INSERT INTO bots(id,name,home,face,color,folder,project,agent,model,delegate,created,auto_tidy,stale_days,host_mcp,permission) VALUES(?,?,?,'A1','','',?,?,'',0,?,0,NULL,0,'standard')",params![id,name,dir,root,agent,now()])?;
    db.new_chat(&db.bot(&id)?, root, "chat", &json!({"cwd":root}))
}
pub fn save(db: &Store, p: &V) -> Result<V> {
    let key = p["creationKey"].as_str();
    let digest = hash(&p.to_string());
    if let Some(key) = key
        && let Some(row) = db
            .rows("SELECT * FROM schedules WHERE creation_key=?", [key])?
            .pop()
    {
        ensure!(
            row["creation_hash"] == digest,
            "同じ作成キーの内容が違います"
        );
        return Ok(json!({"job":row["id"],"automation":client(db,&row)?,"duplicate":true}));
    }
    if let Some(id) = p["job"].as_i64() {
        let row = db.one("SELECT * FROM schedules WHERE id=?", [id])?;
        ensure!(
            p["previousVersion"].is_null() || p["previousVersion"] == row["version"],
            "予定が更新されました"
        );
        if p["jobDefinition"].is_object() && row["chat"] != p["chat"] {
            ensure!(p["jobDefinition"]["bot"].is_object(), "実行先が異なります");
            db.exec(
                "UPDATE schedules SET chat=? WHERE id=?",
                params![p["chat"], id],
            )?;
        }
    }
    let mut payload = p.clone();
    if p["chat"].is_null() && p["jobDefinition"].yes("projectOnly") {
        payload["chat"] = json!(project_account(db, &p["jobDefinition"])?);
    }
    let p = &payload;
    let id = schedule::save(db, p)?;
    if p.yes("reschedule") {
        db.exec(
            "UPDATE schedules SET next_run=NULL,wake_at=NULL WHERE id=?",
            [id],
        )?;
    }
    if p["jobDefinition"].is_null() && p["timezoneExplicit"].is_boolean() {
        let row = db.one("SELECT definition FROM schedules WHERE id=?", [id])?;
        let mut def = definition(&row)?;
        def["timezoneExplicit"] = p["timezoneExplicit"].clone();
        db.exec(
            "UPDATE schedules SET definition=? WHERE id=?",
            params![def, id],
        )?;
    }
    db.exec("UPDATE schedules SET version=version+1,created_at=coalesce(created_at,?),enabled=coalesce(?,enabled) WHERE id=?",params![now(),p["enabled"].as_bool(),id])?;
    let def = &p["jobDefinition"];
    if def.is_object() {
        let deadline = if def["once"].is_object() {
            let created = db
                .one("SELECT created_at FROM schedules WHERE id=?", [id])?
                .n("created_at");
            Some(def["once"]["by"].as_i64().unwrap_or(created + 7 * 86400000))
        } else {
            None
        };
        db.exec("UPDATE schedules SET definition=?,creation_key=coalesce(creation_key,?),creation_hash=coalesce(creation_hash,?),grace=?,deadline=? WHERE id=?",params![def,key,if key.is_some(){Some(digest)}else{None},def["missedRunGraceMinutes"],deadline,id])?;
    }
    schedule::arm(db, id)?;
    let row = db.one("SELECT * FROM schedules WHERE id=?", [id])?;
    if let Some(caller) = p["caller"].as_str() {
        let action = if p["job"].is_number() {
            "更新"
        } else {
            "登録"
        };
        db.add(
            caller,
            "notice",
            &format!("予定を{action}　{}　{}", row.s("title"), row.s("at")),
            false,
            &json!({"purpose":"schedule"}),
        )?;
    }
    Ok(json!({"job":id,"automation":client(db,&row)?}))
}
pub(super) fn client(db: &Store, row: &V) -> Result<V> {
    let mut d = definition(row)?;
    if let Some(id) = d["bot"]["chat"]["sessionId"].as_str()
        && let Ok(c) = chat_id(db, id)
    {
        d["bot"]["chat"]["title"] = c["title"].clone();
    }
    for k in ["prompt", "timezone", "dtstart"] {
        d[k] = row[k].clone();
    }
    d["name"] = row["title"].clone();
    // The activity reader requires an explicit null for folderless bot runs.
    if d.get("workspaceId").is_none() {
        d["workspaceId"] = V::Null;
    }
    d["id"] = json!(row.n("id").to_string());
    d["enabled"] = json!(row.yes("enabled"));
    d["rrule"] = row["at"].clone();
    let current = db.chat(row.s("chat"))?;
    let a = d["agentId"].as_str().unwrap_or(current.s("agent"));
    d["agentId"] = json!(if a == "agy" { "antigravity" } else { a });
    let created = row["created_at"]
        .as_i64()
        .or(row["updated_at"].as_i64())
        .unwrap_or(row.n("dtstart"));
    d["createdAt"] = json!(created);
    d["updatedAt"] = json!(row["updated_at"].as_i64().unwrap_or(created));
    d["executionTargetType"] = json!("local");
    d["executionTargetId"] = json!("local");
    d["schedulerOwner"] = json!("local_host_service");
    d["missedRunPolicy"] = json!("run_once_within_grace");
    if row["creation_key"].is_string() {
        d["creationKey"] = row["creation_key"].clone();
    }
    // Keep the flattened fields for older clients and return the canonical
    // launch choices as well. An absent argument is different from an empty one.
    let mut setup = json!({});
    for k in [
        "surface",
        "extraAgentArgs",
        "launchPreferences",
        "agentArgs",
    ] {
        if let Some(v) = d.get(k) {
            setup[k] = v.clone();
        }
    }
    d["launchSetup"] = setup;
    let obj = d.as_object_mut().unwrap();
    for (k, v) in [
        ("runContext", V::Null),
        ("sourceContext", V::Null),
        ("workspaceMode", json!("existing")),
        ("baseBranch", V::Null),
        ("precheck", V::Null),
        ("reuseSession", json!(false)),
        ("projectId", json!("")),
        ("missedRunGraceMinutes", json!(720)),
    ] {
        obj.entry(k).or_insert(v);
    }
    d["nextRunAt"] = json!(schedule::shown(row, now())?);
    d["owner"] = json!({"selector":{"kind":"self"}});
    Ok(d)
}
pub fn query(db: &Store, op: &str, p: &V) -> Result<V> {
    if op == "automation.list" {
        let rows = if p["selector"]["kind"] == "orphan" {
            vec![]
        } else {
            db.rows("SELECT s.* FROM schedules s JOIN chats c ON c.id=s.chat WHERE (?1 IS NULL OR s.chat=?1) AND (?2 IS NULL OR c.bot=?2) AND NOT EXISTS (SELECT 1 FROM look_policy p WHERE p.job=s.id) ORDER BY s.id DESC",params![p["chat"],p["bot"]])?
        };
        let jobs = rows
            .iter()
            .map(|r| client(db, r))
            .collect::<Result<Vec<_>>>()?;
        let fired = rows
            .iter()
            .filter(|j| j["deadline"].is_number() && !j.yes("enabled") && j["last_run"].is_string())
            .map(|j| j["id"].clone())
            .collect::<Vec<_>>();
        let summaries = if jobs.is_empty() {
            V::Null
        } else {
            usage::summaries(db)?
        };
        let items = jobs
            .iter()
            .map(|j| json!({"automationId":j["id"],"selector":j["owner"]["selector"],"usageSummary":summaries[j.s("id")]}))
            .collect::<Vec<_>>();
        return Ok(
            json!({"jobs":rows,"automations":jobs,"items":items,"orphanCount":0,"firedWaits":fired}),
        );
    }
    let limit = p["limit"]
        .as_i64()
        .unwrap_or(if p.yes("preview") { 20 } else { 1000 })
        .clamp(1, 1000);
    let before = p["before"].as_i64().unwrap_or(i64::MAX);
    let mut rows=db.rows("SELECT e.*,m.delivery,m.error,m.finished,m.item,m.purpose,m.outcome,
    (SELECT started FROM timings WHERE message=m.id) AS started,
    (SELECT dispatch_failure FROM timings WHERE message=m.id) AS dispatch_failure,
    (SELECT title FROM schedules WHERE id=e.job) AS job_title,
    (SELECT cwd FROM chats WHERE id=e.chat) AS workspace_path,EXISTS(SELECT 1 FROM resends WHERE execution=e.id) AS resent,(SELECT max(id) FROM messages WHERE reply_to=e.message AND role='agent') AS result_id,(SELECT body FROM messages WHERE reply_to=e.message AND role='agent' ORDER BY id DESC LIMIT 1) AS result,EXISTS(SELECT 1 FROM approvals a WHERE a.message=e.message AND a.state='open') AS waiting FROM executions e JOIN messages m ON m.id=e.message WHERE (?1 IS NULL OR e.job=?1) AND e.id<?2 AND (?3 IS NULL OR e.id=?3) AND (?4 IS NULL OR e.chat=?4) ORDER BY e.id DESC LIMIT ?5",params![p["job"],before,p["execution"],p["chat"],limit+1])?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let next = rows.last().filter(|_| more).map(|r| r.n("id"));
    let mut runs = vec![];
    for row in &mut rows {
        row["status"] = json!(
            row["status"]
                .as_str()
                .unwrap_or_else(|| match row.s("delivery") {
                    "sent" => "completed",
                    s => s,
                })
        );
        row["precheckResult"] = serde_json::from_str(row.s("precheck")).unwrap_or(V::Null);
        if p.yes("preview") && p["execution"].is_null() && p.yes("omitOutput") {
            row["result"] = V::Null;
        }
        let receipt = receipt::run(row, p.yes("preview"));
        row["runStatus"] = receipt["status"].clone();
        if row["status"] == "canceled" {
            for key in [
                "result",
                "result_id",
                "error",
                "outcome",
                "finished",
                "delivery",
                "waiting",
            ] {
                row[key] = receipt[key].clone();
            }
        }
        runs.push(receipt);
        for key in ["usage_agent", "usage_record", "canceled_at", "ack_at"] {
            row.as_object_mut().unwrap().remove(key);
        }
        if row["delivery"] == "failed" {
            row["runCard"] = json!(schedule::run_card(db, row.s("chat"), row.n("message"))?);
        }
        if p.yes("preview") {
            row.as_object_mut().unwrap().remove("spec");
            for k in ["prompt", "result", "error"] {
                if let Some(s) = row[k].as_str() {
                    row[k] = json!(cut(s, 1000));
                }
            }
        }
    }
    let mut result = json!({"executions":rows,"runs":runs,"next":next,"nextCursor":next.map(|i|i.to_string()),"hasMore":more});
    if op.ends_with("show") {
        let row = db.one("SELECT * FROM schedules WHERE id=?", [p.n("job")])?;
        result["automation"] = client(db, &row)?;
        result["owner"] = result["automation"]["owner"].clone();
        result["job"] = row;
    } else if p["execution"].is_number() {
        ensure!(runs.len() == 1, "実行履歴が見つかりません");
        result["run"] = runs.remove(0);
    }
    Ok(result)
}
pub fn destination(db: &Store, j: &V, c: &V) -> Result<String> {
    let def = definition(j)?;
    let worktree = def["workspaceMode"] == "new_per_run";
    if def["bot"]["runsIn"] != "new"
        && !worktree
        && def["reuseSession"] != false
        && (def["workspace"].is_null() || def["bot"].is_object())
        && (def["bot"].is_object()
            || ["launchPreferences", "agentArgs", "extraAgentArgs"]
                .iter()
                .all(|k| def[k].is_null()))
    {
        return Ok(c.s("id").into());
    }
    let b = db.bot(c.s("bot"))?;
    let cwd = if worktree {
        workers::placement(
            db,
            c,
            &b,
            &json!({"repo":def["repo"],"baseBranch":def["baseBranch"],"worktree":"new-top-level"}),
        )?
        .0
    } else if let Some(w) = def["workspace"].as_str() {
        workers::placement(db, c, &b, &json!({"worktree":w}))?.0
    } else {
        PathBuf::from(c.s("cwd"))
    };
    let launch = launch::choices(&def, c, &b)?;
    let permission = launch["permission"].as_str().unwrap_or("standard");
    if def.yes("reuseSession")
        && let Some(prev) = db
            .rows(
                "SELECT c.id FROM executions e JOIN chats c ON c.id=e.chat
             LEFT JOIN settings s ON s.name='chat.permission/'||c.id
             WHERE e.job=? AND c.bot=? AND c.kind='auto' AND c.closed=0 AND c.cwd=?
             AND c.agent=? AND c.model=? AND coalesce(c.agent_effort,'')=?
             AND coalesce(s.value,'standard')=? ORDER BY e.id DESC LIMIT 1",
                params![
                    j["id"],
                    b["id"],
                    cwd.to_string_lossy(),
                    launch["agent"],
                    launch["model"],
                    launch["effort"],
                    permission
                ],
            )?
            .first()
    {
        return Ok(prev.s("id").to_owned());
    }
    let id = db.new_chat(
        &b,
        j.s("title"),
        "auto",
        &json!({"cwd":cwd,"agent":launch["agent"],"model":launch["model"]}),
    )?;
    if def.yes("projectOnly") && permission != "standard" {
        ensure!(
            b.s("id").starts_with("project:"),
            "予定の実行先が変わりました"
        );
        db.exec(
            "INSERT INTO settings(name,value) VALUES(?,?)",
            params![format!("chat.permission/{id}"), permission],
        )?;
    }
    if worktree {
        setup::plan(
            db,
            &id,
            &cwd,
            &def["setupDecision"],
            def["setupTrustHash"].as_str(),
        )?;
    }
    db.exec(
        "UPDATE chats SET agent_effort=?, launch_arguments=? WHERE id=?",
        params![
            launch["effort"],
            launch.get("argv").cloned().unwrap_or_else(|| json!([])),
            id
        ],
    )?;
    Ok(id)
}
pub fn results(db: &Store, c: &V, m: &V, body: &str, fx: &mut Effects) -> Result<()> {
    let Some(row) = db
        .rows(
            "SELECT id,job,spec FROM executions WHERE message=? AND status IS NULL",
            [m.n("id")],
        )?
        .pop()
    else {
        return Ok(());
    };
    let spec: V = serde_json::from_str(row.s("spec")).unwrap_or_default();
    let def = definition(&spec)?;
    if !def["bot"].is_object() || def["bot"]["resultsTo"] == "none" || silence::silent(body) {
        return Ok(());
    }
    if def["bot"]["resultsTo"] == "chat" {
        if def["bot"]["runsIn"] == "chat" {
            return Ok(());
        }
        if def["bot"]["runsIn"] == "new" && !def["bot"].yes("letBotReact") {
            return notes::leave(db, c, &row, &spec, body, false);
        }
    }
    let dest = if matches!(def["bot"].s("resultsTo"), "chat" | "owner") {
        db.one(
            "SELECT id FROM chats WHERE bot=? AND kind='home'",
            [c.s("bot")],
        )?["id"]
            .clone()
    } else {
        spec["chat"].clone()
    };
    if let Some(chat) = dest.as_str()
        && chat != c["id"]
        && !db.chat(chat)?.yes("closed")
    {
        let react = def["bot"].yes("letBotReact");
        db.add(
            chat,
            "report",
            &cut(body, 32000),
            react,
            &json!({"source":c["id"],"reply_to":m["id"],"purpose":"automation-result"}),
        )?;
        if react {
            fx.wake.push(chat.to_owned());
        }
    }
    Ok(())
}

// A bot can admit a send behind its existing turn. At that point the chat owns
// the send even though the provider has not processed it. Prechecks run first.
pub fn queued_in_chat(db: &Store, j: &V, chat: &str, mid: i64) -> Result<()> {
    let def = definition(j)?;
    if def["bot"].is_object()
        && def["precheck"].is_null()
        && db.has(
            "SELECT 1 FROM messages WHERE chat=? AND delivery='running'",
            [chat],
        )?
    {
        admitted(db, mid)?;
    }
    Ok(())
}
fn admitted(db: &Store, mid: i64) -> Result<()> {
    db.exec("UPDATE executions SET ack_at=? WHERE message=? AND status IS NULL AND ack_at IS NULL AND EXISTS(SELECT 1 FROM messages WHERE id=?2 AND delivery IN ('queued','running'))",params![now(),mid])?;
    Ok(())
}
pub fn cancel_watch(db: &Store, mid: i64) -> Result<()> {
    let row=db.one("SELECT coalesce(e.status,m.delivery) AS state,e.ack_at FROM executions e JOIN messages m ON m.id=e.message WHERE e.message=?",[mid])?;
    match receipt::status(row.s("state"), row["ack_at"].is_number()) {
        "dispatched" => {
            ensure!(db.exec("UPDATE executions SET status='canceled',canceled_at=? WHERE message=? AND status IS NULL AND ack_at IS NOT NULL",params![now(),mid])?==1,"実行状態が変わりました");
        }
        "completed"
        | "dispatch_failed"
        | "skipped_precheck"
        | "skipped_missed"
        | "skipped_unavailable"
        | "skipped_needs_interactive_auth" => {}
        _ => bail!("起動中です。実行先が依頼を受け付けてから取り消してください。"),
    }
    Ok(())
}

// The predicate runs in the selected workspace, without holding the store lock.
// Drain both streams even after the recorded preview reaches its limit.
pub fn precheck(db: &Store, c: &V, m: &V) -> Result<bool> {
    let id = m.n("id");
    let Some(row) = db
        .rows("SELECT spec FROM executions WHERE message=?", [id])?
        .pop()
    else {
        return Ok(true);
    };
    let spec: V = serde_json::from_str(row.s("spec")).unwrap_or_default();
    let def = definition(&spec)?;
    let Some(command) = def["precheck"]["command"].as_str() else {
        if def["bot"].is_object() {
            admitted(db, id)?;
        }
        return Ok(true);
    };
    let limit = Duration::from_secs(def["precheck"].n("timeoutSeconds").clamp(1, 600) as u64);
    let result = script(db, c, id, command, limit, None)?;
    let timeout = result.yes("timedOut");
    let canceled = result.yes("canceled");
    let pass = !canceled && !timeout && result["exitCode"] == 0;
    let mut proceed = false;
    db.tx(true,||{
        proceed=pass&&db.has("SELECT 1 FROM messages WHERE id=? AND delivery='running'",[id])?;
        let skip=!proceed&&!canceled&&db.exec("UPDATE messages SET delivery='sent',finished=?,error=? WHERE id=? AND delivery='running'",params![now(),if timeout{"事前確認の時間切れ"}else{"事前確認により実行を見送りました"},id])?>0;
        db.exec("UPDATE executions SET precheck=?,status=? WHERE message=?",params![result,if skip{Some("skipped_precheck")}else{None},id])?;
        Ok(())
    })?;
    if proceed && def["bot"].is_object() {
        admitted(db, id)?;
    }
    db.signal()?;
    Ok(proceed)
}

pub fn script(
    db: &Store,
    c: &V,
    id: i64,
    command: &str,
    limit: Duration,
    root: Option<&str>,
) -> Result<V> {
    use std::io::Read;
    let start = Instant::now();
    let started = now();
    fn read(mut pipe: impl Read) -> (String, bool) {
        let mut seen = 0usize;
        let mut buf = [0u8; 4096];
        let mut data = Vec::new();
        while let Ok(n) = pipe.read(&mut buf) {
            if n == 0 {
                break;
            }
            seen += n;
            data.extend_from_slice(&buf[..n.min(16000 - data.len())]);
        }
        let s = String::from_utf8_lossy(&data);
        let short = cut(&s, 4000);
        let clipped = seen > data.len() || short != s;
        (short, clipped)
    }
    let mut cmd = platform::utility("sh")?;
    cmd.args(["-c", command])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .current_dir(c.s("cwd"));
    for k in provider::API_KEYS {
        cmd.env_remove(k);
    }
    if let Some(root) = root {
        cmd.env("ORCA_ROOT_PATH", root)
            .env("ORCA_WORKTREE_PATH", c.s("cwd"))
            .env("ORCA_WORKSPACE_NAME", c.s("title"))
            .env("ORCA_WORKSPACE_ID", c.s("id"))
            .env("ORCA_WORKTREE_ID", c.s("id"));
    }
    let (mut child, group) = platform::ProcessGroup::spawn(&mut cmd)?;
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let stdout = thread::spawn(move || read(out));
    let stderr = thread::spawn(move || read(err));
    let mut timeout = false;
    let mut canceled = false;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        canceled = !db
            .has(
                if root.is_none(){"SELECT 1 FROM messages WHERE id=? AND delivery='running'"}else{"SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat WHERE m.id=? AND m.delivery IN ('running','sent') AND c.closed=0"},
                [id],
            )
            .unwrap_or(false);
        timeout = start.elapsed() >= limit;
        if canceled || timeout {
            // This process group was created for this precheck only.
            group.kill();
            break child.wait()?;
        }
        thread::sleep(Duration::from_millis(40));
    };
    if !stdout.is_finished() || !stderr.is_finished() {
        group.kill();
    }
    let (out, out_cut) = stdout.join().unwrap_or_default();
    let (err, err_cut) = stderr.join().unwrap_or_default();
    let result = json!({"command":command,"startedAt":started,"completedAt":now(),"stdout":out,"stderr":err,"stdoutTruncated":out_cut,"stderrTruncated":err_cut,"error":null,"exitCode":status.code(),"timedOut":timeout,"canceled":canceled,"durationMs":start.elapsed().as_millis()});

    Ok(result)
}
