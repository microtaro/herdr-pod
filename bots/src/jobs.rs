//! Scheduled and one-shot runs. Each execution retains its own launch snapshot.
//! Only the owner's local automation.create/update path may set a precheck.
use super::*;
pub(crate) mod dispatch;
mod guard;
pub(crate) mod cli;
pub(crate) mod filters;
pub(crate) use guard::precheck_flags;
#[cfg(test)]
pub(crate) use guard::session as precheck_session;
mod launch;
pub(crate) mod limited;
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
    "createdBy",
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
// The local event occupies days/at on its own, or localEvent when a
// recurrence is also present. Compare the subscribed event, not its encoding.
fn local_event(row:&V,def:&V)->V {
    if row["days"]=="event" {row["at"].clone()} else {def["localEvent"].clone()}
}
pub(crate) fn follow_agent(db:&Store,bot:&str,agent:&str) {
    let agent=if agent=="agy"{"antigravity"}else{agent};
    if let Err(error)=db.exec("UPDATE schedules SET definition=json_set(definition,'$.agentId',?1),
        updated_at=?2,version=version+1 WHERE json_valid(definition) AND json_extract(definition,'$.bot.botId')=?3
        AND json_type(definition,'$.bot.agentSetup') IS NULL AND json_extract(definition,'$.agentId') IS NOT ?1
        AND EXISTS(SELECT 1 FROM chats c WHERE c.id=schedules.chat AND c.bot=?3)",params![agent,now(),bot]){
        eprintln!("予定の Agent を更新できませんでした　{error:#}");
    }
}
// If a bot has disappeared, only its owner's explicit name-only patch can
// survive. Recheck the owner, version and missing target in the write lock.
fn detached_rename(db:&Store,row:&V,p:&V)->Result<Option<String>>{
    if !p["callerSessionId"].is_null() || !p["caller"].is_null() || row["kind"]!="normal" ||
        !p["updates"].as_object().is_some_and(|o|o.len()==1 && (o.contains_key("name")||o.contains_key("title"))){
        return Ok(None);
    }
    let def=definition(row)?;
    let Some(bot)=def["bot"]["botId"].as_str() else{return Ok(None)};
    if db.has("SELECT 1 FROM bots WHERE id=?",[bot])? {return Ok(None)}
    let c=db.chat(row.s("chat"))?;
    ensure!(c["bot"]==bot || c["bot"].is_null() && c["former_bot"]==bot,"予定の所有者が異なります");
    let key=if p["updates"].get("name").is_some(){"name"}else{"title"};
    Ok(Some(p["updates"].field(key,400)?.trim().to_owned()))
}

pub fn normalize(db: &Store, op: &str, p: &mut V) -> Result<()> {
    rooms::verify_origin(db,p)?;
    local_owner(p)?;
    ensure!(p["teammate"].is_null() && p["pairedDeviceId"].is_null() && p["caller"]["kind"]!="teammate","この実行先の所有者が操作してください");
    if let Some(o)=p.as_object_mut(){for key in ["_detachedVersion","caller","previousVersion","jobDefinition","reschedule","_preserveRule","_scheduleChange"]{o.remove(key);}}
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
    let retry = (editing && p["expectedVersion"].is_null()).then(||p.clone());
    let mut def = json!({});
    let patch = if editing {
        let row = db.one("SELECT * FROM schedules WHERE id=?", [p.n("job")])?;
        ensure!(
            p["expectedVersion"].is_null() || p["expectedVersion"] == row["version"],
            "予定が更新されています。開き直してください"
        );
        if detached_rename(db,&row,p)?.is_some(){
            p["_detachedVersion"]=row["version"].clone();
            return Ok(());
        }
        def = definition(&row)?;
        if let Some(request)=retry {
            p["_scheduleChange"]=json!({"bot":def["bot"],"on":def["on"],"chat":row["chat"],
                "event":local_event(&row,&def),"request":request});
        }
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
        // A legacy event occupies days/at. Keep it as a separate condition
        // if the owner adds a recurring time. A later event edit replaces it.
        if row["days"] == "event" && !def["on"].is_array() && (patch["rrule"].is_string() || p["days"]!="event") {
            ensure!(p["days"]!="once" && def["once"].is_null(),"単発とイベントの併用はできません");
            def["localEvent"]=row["at"].clone();
        } else if patch["days"]=="event" {
            def.as_object_mut().unwrap().remove("localEvent");
        }
        ensure!(def["localEvent"].is_null() || p["days"]!="once","単発とイベントの併用はできません");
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
    if !editing && (p.get("rrule").is_some() || p.get("name").is_some()){
        p.field("agentId",128)?;
        p.field("rrule",32000)?;
        ensure!(p["dtstart"].is_i64() && !p.s("name").is_empty(),"名前と開始時刻を指定してください");
    }
    for key in ["name","rrule","prompt"] {
        if let Some(value)=patch.get(key){ensure!(value.is_string(),"予定の名前、指示、規則を確認してください");}
    }
    if let Some(name)=p["name"].as_str(){
        ensure!(!name.is_empty(),"名前を指定してください");
        p["name"]=json!(if name.trim().is_empty(){"Untitled automation"}else{name.trim()});
    }
    if let Some(created)=patch.get("createdBy"){
        ensure!(p["callerSessionId"].is_null() && !editing,"作成元は所有者の新規登録で指定してください");
        created.field("name",256)?;
        created.field("pluginKey",256)?;
        ensure!(created["endedAt"].is_null() || created["endedAt"].is_i64(),"作成元の終了日時を確認してください");
    }
    let previous_once = def["once"].clone();
    let previous_target=def["bot"].clone();
    let previous_on=def["on"].clone();
    let saved_precheck=def["precheck"].clone();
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
    if patch["once"].is_object() {
        // An edit may change the deadline, never the host's wait boundary.
        let mut once = json!({});
        if let Some(by) = patch["once"].get("by") {
            once["by"] = by.clone();
        }
        if editing {
            if !previous_once.is_object() {
                once["since"] = json!(now());
            } else if previous_once["since"].is_i64() {
                once["since"] = previous_once["since"].clone();
            }
            // Structured event-only rules use a compact local representation.
            if p["days"] == "event" && previous_on.is_array() && patch.get("days").is_none() {
                p["days"] = json!("rrule");
                if !p["rrule"].is_string() {
                    p["rrule"] = json!("FREQ=DAILY;BYHOUR=0;BYMINUTE=0");
                }
                p["reschedule"] = json!(true);
            }
        }
        def["once"] = once;
    }
    ensure!(
        matches!(def.s("workspaceMode"), "" | "existing" | "new_per_run"),
        "作業場所を選んでください"
    );
    launch::patch(&mut def, &patch, &previous_agent)?;
    if let Some(value)=patch.get("precheck"){
        let check=guard::precheck(&saved_precheck,value)?;
        if check.is_null(){def.as_object_mut().unwrap().remove("precheck");}
        else {def["precheck"]=check;}
    }
    if editing && previous_target.is_object(){
        if p["callerSessionId"].is_string() && saved_precheck.is_object(){
            ensure!(previous_target==def["bot"],"事前チェック付きの実行先は所有者が変更してください");
        }
        ensure!(def["bot"].is_object(),"ボットの実行設定を解除できません");
        if !previous_target["home"].is_null(){def["bot"]["home"]=previous_target["home"].clone();}
    }
    if let Some(value)=patch.get("missedRunGraceMinutes"){
        ensure!(value.is_null() || value.as_i64().is_some_and(|s|s>0),"猶予時間は1分以上の整数です");
    }
    if let Some(s) = def["missedRunGraceMinutes"].as_i64() {
        ensure!(s > 0, "猶予時間は1分以上です");
    }
    let retained=if previous_target["botId"]==def["bot"]["botId"]{previous_on}else{V::Null};
    filters::normalize(db,&mut def,&patch,p,&retained)?;
    if !editing || patch.get("dtstart").is_some() || patch.get("once").is_some() {
        ensure!(p.n("dtstart") < 253_370_764_800_000 || def["once"].is_object() || (p["days"]=="event" && !p["rrule"].is_string()) || def["localEvent"].is_string(),
            "実行する時刻またはイベントを指定してください");
    }
    if def["once"].is_object() {
        // The upstream event-only schedule uses midnight on 9999-01-01 UTC.
        // A local one-shot has a deadline in place of an external event.
        ensure!(
            def["bot"].is_object() && !matches!(p.s("days"), "event" | "once") && def["localEvent"].is_null() && p.n("dtstart") >= 253_370_764_800_000,
            "一度だけ待つ予定はボット用です。繰り返し予定とは併用できません"
        );
        let by = def["once"].n("by");
        let created = if let Some(since) = def["once"]["since"].as_i64() {
            since
        } else if editing {
            db.one("SELECT created_at FROM schedules WHERE id=?", [p.n("job")])?
                .n("created_at")
        } else {
            now()
        };
        ensure!(
            (def["once"].get("by").is_none() && def["on"].is_array()) || (by > created && by <= created.saturating_add(365 * 86_400_000)),
            "期限は作成後365日以内で指定してください"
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
        ensure!(patch["agentArgs"].is_null() && patch["workspaceId"].is_null()
            && patch["projectId"].as_str().is_none_or(str::is_empty),
            "ボットに別の作業場所や追加引数は指定できません");
        let chat=guard::target(db,&mut def,&previous_target,caller.as_ref(),editing)?;
        p["chat"] = chat["id"].clone();
    } else if p["chat"].is_null()
        && let Some(c) = caller
    {
        p["chat"] = c["id"].clone();
    }
    if editing && previous_target.is_object() && patch.get("agentId").is_none() {
        def.as_object_mut().unwrap().remove("agentId");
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
            || def["bot"]["runsIn"] == "chat"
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
        return Ok(json!({"job":row["id"],"version":row["version"],"automation":client(db,&row)?,"duplicate":true}));
    }
    let old=p["job"].as_i64().map(|id|db.one("SELECT * FROM schedules WHERE id=?",[id])).transpose()?;
    if let Some(version)=p["_detachedVersion"].as_i64(){
        let row=old.as_ref().context("予定が見つかりません")?;
        let title=detached_rename(db,row,p)?.context("予定の状態が変わりました")?;
        ensure!(db.exec("UPDATE schedules SET title=?,updated_at=?,version=version+1 WHERE id=? AND version=?",
            params![title,now(),row["id"],version])?==1,"予定の状態が変わりました");
        let saved=db.one("SELECT * FROM schedules WHERE id=?",params![row["id"]])?;
        return Ok(json!({"job":saved["id"],"version":saved["version"],"automation":client(db,&saved)?}));
    }
    guard::verify_write(db,p,old.as_ref())?;
    // The legacy job.edit route may not send a definition at all.
    if matches!(p.s("days"),"event"|"once") {
        ensure!(!p["jobDefinition"]["once"].is_object() && !old.as_ref().is_some_and(|row|row["deadline"].is_number()),
            "単発待機には別の開始条件を追加できません");
    }
    if let Some(ref row)=old {
        let id=row.n("id");
        if !p["previousVersion"].is_null() && p["previousVersion"] != row["version"] {
            let old=&p["_scheduleChange"];
            let live=definition(row)?;
            ensure!(old["request"].is_object() && old["chat"] == row["chat"] &&
                old["bot"] == live["bot"] && old["on"] == live["on"]
                && old["event"] == local_event(row,&live),
                "automation_changed 予定が更新されました");
            // A CLI patch prepared before another window renamed the same
            // schedule may still apply. Merge it using the latest locked row.
            let next=arguments::owner(db,"automation.update",old["request"].clone())?;
            return save(db,&next);
        }
        if p["jobDefinition"].is_object() && row["chat"] != p["chat"] {
            ensure!(p["jobDefinition"]["bot"].is_object(), "実行先が異なります");
            if db.chat(row.s("chat"))?["bot"] != p["jobDefinition"]["bot"]["botId"] {
                // A wait that already fired belongs to its original bot,
                // including the gap between failed delivery and retry.
                ensure!(!(row["deadline"].is_number() || p["jobDefinition"]["once"].is_object())
                    || !schedule::wait_started(db, id, p["jobDefinition"]["once"]["since"].as_i64()
                        .or(definition(row)?["once"]["since"].as_i64()))?,
                    "開始済みの待機は別のボットに変更できません");
                let mut def = p["jobDefinition"].clone();
                filters::normalize(db, &mut def, &json!({}), &mut p.clone(), &V::Null)?;
            }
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
    payload["_preserveRule"]=json!(old.as_ref().is_some_and(|row|row["days"]==p["days"] && row["at"]==p["at"]));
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
            let created=db.one("SELECT created_at FROM schedules WHERE id=?",[id])?.n("created_at");
            let made = def["once"]["since"].as_i64().unwrap_or(created);
            Some(def["once"]["by"].as_i64().unwrap_or(made.saturating_add(7*86_400_000)))
        } else {
            None
        };
        db.exec("UPDATE schedules SET definition=?,creation_key=coalesce(creation_key,?),creation_hash=coalesce(creation_hash,?),grace=?,deadline=? WHERE id=?",params![def,key,if key.is_some(){Some(digest)}else{None},def["missedRunGraceMinutes"],deadline,id])?;
    }
    if let Some(row)=old.as_ref(){
        schedule::preserve_pause(db,row)?;
    } else if p["enabled"]==false {
        schedule::preserve_pause(db,&db.one("SELECT * FROM schedules WHERE id=?",[id])?)?;
    }
    if !p.yes("_preserveRule") || p.yes("reschedule") || p["jobDefinition"].is_null() {
        schedule::arm(db, id)?;
    }
    let row = db.one("SELECT * FROM schedules WHERE id=?", [id])?;
    if let Some(caller) = p["caller"].as_str() {
        let action = if p["job"].is_number() {
            "更新"
        } else {
            "登録"
        };
        if let Ok(mid) = db.add(
            caller,
            "notice",
            &format!("予定を{action}　{}　{}", row.s("title"), row.s("at")),
            false,
            &json!({"purpose":"schedule"}),
        ){
            let mut card=json!({"automationSaved":{"id":id,"action":action}});
            if def["once"].is_object(){
                let made = db.one("SELECT created FROM messages WHERE id=?", [mid])?;
                card["automationSaved"]["wait"]=json!({"bot":def["bot"]["botId"],"by":def["once"]["by"],"madeAt":made["created"]});
            }
            db.exec("UPDATE messages SET card=? WHERE id=?",params![card,mid])?;
        }
    }
    Ok(json!({"job":id,"version":row["version"],"automation":client(db,&row)?}))
}
pub(super) fn client(db: &Store, row: &V) -> Result<V> {
    let mut d = definition(row)?;
    if let Some(id) = d["bot"]["chat"]["sessionId"].as_str()
        && let Ok(c) = db.chat(id)
        && c["bot"]==d["bot"]["botId"]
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
    d["rrule"] = if row["days"]=="event" && d["on"].is_array(){json!("FREQ=DAILY;BYHOUR=0;BYMINUTE=0")}else{row["at"].clone()};
    let current = db.chat(row.s("chat"))?;
    if let Some(bot)=d["bot"]["botId"].as_str(){
        let owner=if db.has("SELECT 1 FROM bots WHERE id=?",[bot])?{db.bot(bot)?}else{V::Null};
        if !owner.is_null() && let Some(warning)=filters::warning(db,&d,bot)?{d["wontFire"]=warning;}
        if !owner.is_null(){
            if let Some(setup)=d["bot"].get("agentSetup")
                && (d["bot"]["runsIn"]!="new" || setup["agent"].as_str().is_none_or(|agent|provider::validate(launch::local(agent)).is_err())){
                d["bot"].as_object_mut().unwrap().remove("agentSetup");
            }
            d["agentId"]=d["bot"]["agentSetup"].get("agent").cloned().unwrap_or(owner["agent"].clone());
        }
        if d.yes("homeCaller") && d["bot"]["chat"].is_null() && current["kind"]=="home" && current["bot"]==owner["id"] {
            d["bot"]["chat"]=json!({"sessionId":current["id"],"title":current["title"],"homeCaller":true});
        }
    }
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
    d["nextRunAt"] = json!(schedule::shown(row, now()).unwrap_or(0));
    d["owner"] = json!({"selector":{"kind":"self"}});
    Ok(d)
}
fn preview_page(rows:&[V],runs:&[V],more:bool,budget:usize)->Result<usize>{
    // Both arrays are exposed for compatibility. Include all punctuation
    // and both cursor encodings in the exact UTF-8 size.
    let mut body=0;
    for (index,(row,receipt)) in rows.iter().zip(runs).enumerate(){
        body+=serde_json::to_vec(row)?.len()+serde_json::to_vec(receipt)?.len()+if index==0 {0}else{2};
        let next=(more || index+1<rows.len()).then(||row.n("id"));
        let header=json!({"executions":[],"runs":[],"next":next,"nextCursor":next.map(|i|i.to_string()),"hasMore":next.is_some()});
        if body+serde_json::to_vec(&header)?.len()>budget {
            ensure!(index>0,"実行履歴の先頭が大きすぎます。個別の実行を開いてください");
            return Ok(index)
        }
    }
    Ok(rows.len())
}
pub fn query(db: &Store, op: &str, p: &V) -> Result<V> {
    let mut visible_to=V::Null;
    if let Some(key)=p["callerSessionId"].as_str(){
        let actor=chat_id(db,key)?;
        db.ready(&actor)?;
        visible_to=actor["bot"].clone();
        if op=="automation.list" {
            ensure!(p["bot"]==actor["bot"],"担当の予定を指定してください");
        } else {
            ensure!(db.has("SELECT 1 FROM schedules s JOIN chats c ON s.chat=c.id WHERE s.id=?1
                AND s.kind='normal' AND c.bot=?2 AND json_extract(s.definition,'$.bot.botId')=?2
                AND (?3 IS NULL OR s.version=?3)",params![p["job"],actor["bot"],p["expectedVersion"]])?,
                "予定か担当が変わりました");
        }
    }
    if op == "automation.list" {
        let rows = if p["selector"]["kind"] == "orphan" {
            vec![]
        } else {
            db.rows("SELECT s.* FROM schedules s JOIN chats c ON c.id=s.chat WHERE (?1 IS NULL OR s.chat=?1) AND (?2 IS NULL OR c.bot=?2) AND NOT EXISTS (SELECT 1 FROM look_policy p WHERE p.job=s.id) ORDER BY s.title COLLATE NOCASE,s.id",params![p["chat"],p["bot"]])?
        };
        let jobs = rows
            .iter()
            .map(|r| client(db, r))
            .collect::<Result<Vec<_>>>()?;
        let claimed=schedule::claimed_waits(db)?;
        let fired = rows
            .iter()
            .filter(|j| claimed.contains(&j.n("id")))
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
    let all = op == "automation.runs" && p["before"].is_null() && p["limit"].is_null()
        && p["execution"].is_null() && !p.yes("preview");
    let limit = if all { i64::MAX-1 } else {
        p["limit"].as_i64().unwrap_or(if p.yes("preview") { 20 } else { 1000 }).clamp(1,1000)
    };
    let before = p["before"].as_i64().unwrap_or(i64::MAX);
    let mut rows=db.rows("SELECT e.*,m.delivery,m.error,m.finished,m.item,m.purpose,m.outcome,
    (SELECT started FROM timings WHERE message=m.id) AS started,
    CASE WHEN NOT EXISTS(SELECT 1 FROM provider_turns p WHERE p.message=m.id AND p.accepted IS NOT NULL)
        AND NOT EXISTS(SELECT 1 FROM messages a WHERE a.chat=m.chat AND a.reply_to=m.id AND a.role='agent')
        AND CASE WHEN json_valid(e.spec) THEN json_extract(e.spec,'$.agentAcceptedAt') IS NULL ELSE 0 END
        THEN (SELECT dispatch_failure FROM timings WHERE message=m.id) END AS dispatch_failure,
    (SELECT title FROM schedules WHERE id=e.job) AS job_title,
    (SELECT cwd FROM chats WHERE id=e.chat) AS workspace_path,EXISTS(SELECT 1 FROM resends WHERE execution=e.id) AS resent,(SELECT max(id) FROM messages WHERE reply_to=e.message AND chat=e.chat AND role='agent') AS result_id,(SELECT body FROM messages WHERE reply_to=e.message AND chat=e.chat AND role='agent' ORDER BY id DESC LIMIT 1) AS result,EXISTS(SELECT 1 FROM approvals a WHERE a.message=e.message AND a.state='open') AS waiting FROM executions e JOIN messages m ON m.id=e.message AND m.chat=e.chat WHERE (?1 IS NULL OR e.job=?1) AND e.id<?2 AND (?3 IS NULL OR e.id=?3) AND (?4 IS NULL OR e.chat=?4) AND (?6 IS NULL OR EXISTS(SELECT 1 FROM chats owner WHERE owner.id=e.chat AND owner.bot=?6)) ORDER BY e.id DESC LIMIT ?5",params![p["job"],before,p["execution"],p["chat"],limit+1,visible_to])?;
    let mut more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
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
        } else if row["status"]!="canceled" && let Ok(spec)=serde_json::from_str::<V>(row.s("spec"))
            && spec["fullOutput"].is_string() {
            row["result"]=spec["fullOutput"].clone();
        }
        let mut receipt = receipt::run(row, p.yes("preview"));
        if p["execution"].is_number() {
            receipt["workspaceAvailable"]=json!(row["workspace_path"].as_str().is_some_and(|s|Path::new(s).is_dir()));
            receipt["workspacePath"]=row["workspace_path"].clone();
            if !p.yes("preview") && let Some(value)=receipt["result"].as_str().map(str::to_owned) {
                receipt["outputSnapshot"]["content"]=json!(value);
                receipt["outputSnapshot"]["truncated"]=json!(false);
            }
        }
        if receipt["outputUnavailableReason"]=="shared" || receipt["silent"]==true {
            row["result"]=V::Null;
            row["result_id"]=V::Null;
        }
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
    let mut result=json!({});
    if op.ends_with("show") {
        let row = db.rows("SELECT * FROM schedules WHERE id=?", [p.n("job")])?.pop().context("automation_not_found 予定がありません")?;
        result["automation"] = client(db, &row)?;
        result["owner"] = result["automation"]["owner"].clone();
        result["job"] = row;
    }
    if p.yes("preview") && p["execution"].is_null(){
        // Merging two JSON objects drops two braces and inserts one comma.
        let extra=if op.ends_with("show"){serde_json::to_vec(&result)?.len()-1}else{0};
        let count=preview_page(&rows,&runs,more,(512usize*1024).saturating_sub(extra))?;
        more |= count<rows.len();
        rows.truncate(count);
        runs.truncate(count);
    }
    let next = rows.last().filter(|_| more).map(|r| r.n("id"));
    result["executions"] = V::Array(rows);
    result["runs"] = json!(runs);
    result["next"] = json!(next);
    result["nextCursor"] = json!(next.map(|i|i.to_string()));
    result["hasMore"] = json!(more);
    if !op.ends_with("show") && p["execution"].is_number() {
        ensure!(runs.len() == 1, "実行履歴が見つかりません");
        result["run"] = runs.remove(0);
    }
    if p.yes("preview") && p["execution"].is_null() {
        ensure!(serde_json::to_vec(&result)?.len()<=512*1024,"実行履歴を分割して読み込んでください");
    }
    Ok(result)
}
// Older stores can still reference the former Home. An explicit session
// is never substituted, even if the selected chat has since closed.
pub(super) fn source_chat(db:&Store,j:&V)->Result<V>{
    let def=definition(j)?;
    let target=&def["bot"];
    if let Some(owner)=target["botId"].as_str() && target["chat"].is_null() {
        let saved = db.chat(j.s("chat"))?;
        ensure!(saved["bot"]==owner,"予定の所有者が異なります");
        let home=db.one("SELECT id FROM chats WHERE bot=? AND kind='home' AND closed=0",[owner])?;
        return db.chat(home.s("id"));
    }
    db.chat(j.s("chat"))
}
pub fn destination(db: &Store, j: &V, c: &V) -> Result<String> {
    let def = definition(j)?;
    guard::authorize(db, c, None)?;
    if def["bot"].is_object(){
        ensure!(matches!(def["bot"].s("resultsTo"),"chat"|"owner"|"none"),
            "保存した送信先にはこのホストから結果を送れません");
        ensure!(def["bot"]["botId"]==c["bot"] &&
            ((def["bot"]["chat"].is_null() && c["kind"]=="home") ||
             (def["bot"]["runsIn"]=="chat" && def["bot"]["chat"]["sessionId"]==c["id"] &&
             matches!(c.s("kind"),"home"|"chat"|"group"))),
            "予定の実行先が変わりました。選び直してください");
    }
    if def["bot"]["runsIn"]=="chat" {
        ensure!(!def.yes("reuseSession") && def["bot"]["agentSetup"].is_null() &&
            def["workspace"].is_null() && def["workspaceMode"]!="new_per_run",
            "指定会話の起動設定を確認してください");
        return Ok(c.s("id").into());
    }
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
    if def["bot"]["runsIn"]=="new" {
        db.exec("INSERT INTO settings(name,value) VALUES('chat.background/'||?,'1')",[&id])?;
    }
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
// Deleting a schedule withdraws queued prompts and drops its history. An
// already delivered turn still owes a result. Save only the routing fields,
// never the prompt, precheck or provider options.
pub(crate) fn keep_result_routes(db:&Store,id:i64)->Result<()>{
    for e in db.rows("SELECT e.id,e.job,e.chat,e.message,e.spec,c.bot FROM executions e
        JOIN messages m ON m.id=e.message AND m.chat=e.chat JOIN chats c ON c.id=m.chat
        WHERE e.job=? AND e.status IS NULL AND e.ack_at IS NOT NULL AND m.delivery='running'",[id])? {
        let spec:V=serde_json::from_str(e.s("spec"))?;
        let def=definition(&spec)?;
        let target=&def["bot"];
        if target["botId"]!=e["bot"] || !matches!(target.s("resultsTo"),"owner"|"chat"){continue}
        let def=json!({"bot":{"botId":e["bot"],"runsIn":target["runsIn"],
            "resultsTo":target["resultsTo"],"letBotReact":target.yes("letBotReact")}});
        let route=json!({"id":e["id"],"job":id,"chat":e["chat"],
            "spec":json!({"title":spec["title"],"days":spec["days"],"definition":def.to_string()}).to_string()});
        db.exec("INSERT INTO settings(name,value) VALUES('schedule.result/'||?,?)",params![e["message"],route])?;
    }
    Ok(())
}
fn result_route(db:&Store,c:&V,m:&V,require_ack:bool)->Result<Option<V>>{
    if let Some(row)=db.rows("SELECT id,job,spec FROM executions WHERE message=? AND chat=?
        AND status IS NULL AND (NOT ? OR ack_at IS NOT NULL)",params![m["id"],c["id"],require_ack])?.pop(){
        return Ok(Some(row))
    }
    let key=format!("schedule.result/{}",m.n("id"));
    let Some(saved)=db.rows("SELECT value FROM settings WHERE name=?",[&key])?.pop() else{return Ok(None)};
    let row:V=serde_json::from_str(saved.s("value"))?;
    if row["chat"]!=c["id"]{return Ok(None)}
    // Called in the same write transaction as the reply or failure.
    db.exec("DELETE FROM settings WHERE name=?",[&key])?;
    Ok(Some(row))
}
pub fn results(db: &Store, c: &V, m: &V, body: &str, fx: &mut Effects) -> Result<()> {
    let Some(row) = result_route(db,c,m,false)? else {
        return Ok(());
    };
    let spec: V = serde_json::from_str(row.s("spec")).unwrap_or_default();
    let def = definition(&spec)?;
    if def["bot"]["botId"] != c["bot"] {
        return Ok(());
    }
    if db.has("SELECT 1 FROM turn_inputs WHERE opener=? AND message!=?",params![m["id"],m["id"]])? {
        db.exec("UPDATE executions SET spec=json_set(spec,'$.outputUnavailableReason','shared') WHERE message=? AND status IS NULL",[m.n("id")])?;
        return Ok(());
    }
    if silence::silent(body){
        db.exec("UPDATE executions SET spec=json_set(spec,'$.silent',json('true')) WHERE message=? AND status IS NULL",[m.n("id")])?;
        return Ok(());
    }
    let body=silence::text(body).trim();
    // A chat previews the answer at its own limit. Keep the run output
    // independent of that preview and of the byte limit on a forwarded copy.
    if body.chars().count()>30_000 {
        db.exec("UPDATE executions SET spec=json_set(spec,'$.fullOutput',?) WHERE message=? AND status IS NULL",
            params![body,m["id"]])?;
    }
    if def["bot"]["resultsTo"]=="none"{return Ok(())}
    if body.trim().is_empty(){
        if def["bot"]["resultsTo"]!="chat" || def["bot"]["runsIn"]!="chat"{
            db.exec("UPDATE executions SET status='dispatch_failed',spec=json_set(spec,'$.errorCode','resultUnavailable') WHERE message=? AND status IS NULL",[m.n("id")])?;
            db.exec("UPDATE messages SET error='送信する結果がありません' WHERE id=?",[m.n("id")])?;
        }
        return Ok(());
    }
    let post=||->Result<Option<String>>{
    if def["bot"]["resultsTo"] == "chat" {
        if def["bot"]["runsIn"] == "chat" {
            return Ok(None);
        }
        if def["bot"]["runsIn"] == "new" && !def["bot"].yes("letBotReact") {
            notes::leave(db, c, &row, &spec, body, false)?;
            return Ok(None);
        }
    }
    let dest = if matches!(def["bot"].s("resultsTo"), "chat" | "owner") {
        db.one(
            "SELECT id FROM chats WHERE bot=? AND kind='home'",
            [c.s("bot")],
        )?["id"]
            .clone()
    } else {
        bail!("この実行先では結果を送れません");
    };
    let chat=dest.as_str().context("送信先のホームが見つかりません")?;
    db.ready(&db.chat(chat)?)?;
    if chat != c["id"] {
        let react = def["bot"].yes("letBotReact") && def["bot"]["resultsTo"]=="chat";
        let nonce=format!("automation-result-{}",row.n("id"));
        if db.has("SELECT 1 FROM messages WHERE nonce=?",[&nonce])?{return Ok(None)}
        db.add(
            chat,
            "report",
            &if def["bot"]["resultsTo"]=="owner" {dispatch::post_body(body)} else {cut(body,32000)},
            react,
            &json!({"source":c["id"],"reply_to":m["id"],"purpose":"automation-result","nonce":nonce}),
        )?;
        if react {return Ok(Some(chat.to_owned()));}
    }
    Ok(None)
    };
    db.conn.execute_batch("SAVEPOINT post_automation_result")?;
    match post() {
        Ok(wake)=>{
            db.conn.execute_batch("RELEASE post_automation_result")?;
            if let Some(chat)=wake{fx.wake.push(chat);}
        }
        Err(error)=>{
            db.conn.execute_batch("ROLLBACK TO post_automation_result; RELEASE post_automation_result")?;
            db.exec("UPDATE executions SET status='dispatch_failed',spec=json_set(spec,'$.errorCode','resultUnavailable') WHERE message=? AND status IS NULL",[m.n("id")])?;
            db.exec("UPDATE messages SET error=? WHERE id=?",params![format!("結果を送れませんでした。{}",cut(&error.to_string(),1000)),m["id"]])?;
        }
    }
    Ok(())
}

// A bot can admit a send behind its existing turn. At that point the chat owns
// the send even though the provider has not processed it. Prechecks run first.
pub fn queued_in_chat(db: &Store, j: &V, chat: &str, mid: i64) -> Result<()> {
    let def = definition(j)?;
    if def["bot"]["runsIn"] == "chat" {
        queue::record_automation(db, &db.chat(chat)?, mid)?;
    }
    if def["bot"].is_object()
        && (!j.yes("scheduled") || def["precheck"].is_null())
        && !dispatch::earlier_delivery(db,mid)?
        && db.has(
            "SELECT 1 FROM messages WHERE chat=? AND delivery='running'",
            [chat],
        )?
    {
        ensure!(admitted(db, mid)?, "受付前に実行が取り消されました");
    }
    Ok(())
}
// An owner can wake an existing run in its original chat. Never resolve a
// new destination here: destination() may create another session or worktree.
pub(super) fn queued_for_chat(db: &Store, c: &V, mid: i64) -> Result<bool> {
    let Some(row) = db.rows("SELECT e.spec,e.job FROM executions e
        JOIN schedules s ON s.id=e.job AND s.chat=e.chat
        WHERE e.message=? AND e.chat=? AND e.status IS NULL AND e.canceled_at IS NULL",
        params![mid,c["id"]])?.pop() else { return Ok(false) };
    let spec: V = serde_json::from_str(row.s("spec"))?;
    let def = definition(&spec)?;
    let bot = &def["bot"];
    Ok(spec["id"] == row["job"] && spec["chat"] == c["id"]
        && bot["botId"] == c["bot"] && bot["runsIn"] == "chat"
        && (bot["chat"]["sessionId"] == c["id"] || bot["chat"].is_null() && c["kind"] == "home"))
}
// Check the run in the same transaction as its receipt. A cancellation
// after admission only stops the watch, not the chat that owns the input.
fn admitted(db: &Store, mid: i64) -> Result<bool> {
    let Some(row) = db.rows("SELECT m.chat,m.body,m.attachments,e.ack_at FROM messages m
        JOIN executions e ON e.message=m.id AND e.chat=m.chat WHERE m.id=? AND m.delivery IN ('queued','running')",
        [mid])?.pop() else { return Ok(false) };
    if row["ack_at"].is_number() { return Ok(true); }
    let fingerprint=queue::fingerprint(row.s("chat"),row.s("body"),&serde_json::from_str(row.s("attachments"))?);
    let admitted=db.exec("UPDATE executions SET ack_at=?,admitted_fingerprint=?
        WHERE message=? AND chat=? AND status IS NULL AND canceled_at IS NULL AND ack_at IS NULL",
        params![now(),fingerprint,mid,row["chat"]])?==1;
    if !admitted {
        db.exec("UPDATE messages SET delivery='canceled',finished=?,error='受付前に実行が取り消されました'
            WHERE id=? AND role='automation' AND delivery='running'",params![now(),mid])?;
    }
    Ok(admitted)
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
pub fn precheck(db: &Store, c: &V, m: &V, writes: Option<&runtime::GroupWrites>) -> Result<bool> {
    let id = m.n("id");
    let Some(row) = db
        .rows("SELECT spec FROM executions WHERE message=?", [id])?
        .pop()
    else {
        return Ok(true);
    };
    let spec: V = serde_json::from_str(row.s("spec")).unwrap_or_default();
    let def = definition(&spec)?;
    if !db.delivery_tx(writes,||dispatch::valid(db,c,id))? {
        db.signal()?;
        return Ok(false);
    }
    let Some(command) = def["precheck"]["command"].as_str().filter(|_|spec.yes("scheduled")) else {
        return db.delivery_tx(writes,||{
            if !dispatch::valid(db,c,id)? {return Ok(false);}
            if def["bot"].is_object() { admitted(db,id) } else {Ok(true)}
        });
    };
    let limit = Duration::from_secs(def["precheck"].n("timeoutSeconds").clamp(1, 600) as u64);
    let result = script(db, c, id, command, limit, None)?;
    let timeout = result.yes("timedOut");
    let canceled = result.yes("canceled");
    let pass = !canceled && !timeout && result["exitCode"] == 0;
    let mut proceed = false;
    db.delivery_tx(writes,||{
        if !dispatch::valid(db,c,id)?{return Ok(())}
        if result.n("durationMs")>=limit.as_millis() as i64+15_000 {
            db.exec("UPDATE messages SET delivery='failed',finished=?,error='事前確認の終了待ちが時間切れになりました' WHERE id=? AND delivery='running'",params![now(),id])?;
            db.exec("UPDATE executions SET precheck=?,status='dispatch_failed' WHERE message=? AND status IS NULL",params![result,id])?;
            return Ok(());
        }
        proceed=pass&&db.has("SELECT 1 FROM messages WHERE id=? AND delivery='running'",[id])?;
        let skip=!proceed&&!canceled&&db.exec("UPDATE messages SET delivery='sent',finished=?,error=? WHERE id=? AND delivery='running'",params![now(),if timeout{"事前確認の時間切れ"}else{"事前確認により実行を見送りました"},id])?>0;
        db.exec("UPDATE executions SET precheck=?,status=? WHERE message=? AND status IS NULL",params![result,if skip{Some("skipped_precheck")}else{None},id])?;
        if skip { dispatch::prune(db,spec.n("id"))?; }
        if proceed && def["bot"].is_object() { proceed=admitted(db,id)?; }
        Ok(())
    })?;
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
    cmd.env_remove(arguments::SESSION_ENV).env_remove("ORCA_AGENT_SESSION_ID");
    if root.is_none() {
        let row=db.one("SELECT spec FROM executions WHERE message=?",[id])?;
        let spec:V=serde_json::from_str(row.s("spec"))?;
        if let Some(session)=guard::session(db,&definition(&spec)?,c)?{
            cmd.env("ORCA_AGENT_SESSION_ID",session);
        }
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
    // A descendant may retain a pipe even after the shell exited. Bound the
    // drain as well as the process wait, then leave late readers detached.
    while (!stdout.is_finished() || !stderr.is_finished()) && start.elapsed()<limit+Duration::from_secs(15) {
        thread::sleep(Duration::from_millis(10));
    }
    let (out, out_cut) = if stdout.is_finished(){stdout.join().unwrap_or_default()}else{(String::new(),true)};
    let (err, err_cut) = if stderr.is_finished(){stderr.join().unwrap_or_default()}else{(String::new(),true)};
    let result = json!({"command":command,"startedAt":started,"completedAt":now(),"stdout":out,"stderr":err,"stdoutTruncated":out_cut,"stderrTruncated":err_cut,"error":null,"exitCode":status.code(),"timedOut":timeout,"canceled":canceled,"durationMs":start.elapsed().as_millis()});

    Ok(result)
}
