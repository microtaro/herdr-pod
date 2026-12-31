//! Per-host links for desktop connector mods. The provider retains credentials.
//! Only the owner API handles registration. A list never launches a provider.
use super::*;

pub(crate) fn protected(op:&str)->bool {
    op.starts_with("bots.github.") || op.starts_with("bots.connectors.") ||
    op.starts_with("bots.links.") || matches!(op, "bots.connection.set" | "connection.set" |
        "connector.link" | "connector.remove" | "connector.emit")
}

pub(crate) fn check_caller(p:&V)->Result<()> {
    ensure!(["callerSessionId","caller","viewerChat","botToken","shared","teammate","plugin","localCaller","shareViewer"]
        .iter().all(|k|p[*k].is_null()) && ["phone","pairedDeviceId","pluginId","share","agentId","teammateId","pluginCaller"].iter().all(|k|p[*k].is_null()) && (p["agent"].is_null() || p["agent"]==false),
        "連携はこの実行先の所有者が操作してください");
    Ok(())
}

pub(crate) fn owner(db:&Store,p:&V)->Result<()> {
    rooms::verify_origin(db,p)?;
    check_caller(p)
}

fn prefix(bot: &str) -> String {
    format!("connector/{bot}/")
}

pub fn forget(db: &Store, bot: &str) -> Result<()> {
    db.exec(
        "DELETE FROM settings WHERE substr(name,1,length(?1))=?1",
        [prefix(bot)],
    )?;
    Ok(())
}

fn links(db: &Store, bot: &str) -> Result<Vec<V>> {
    db.rows(
        "SELECT value FROM settings WHERE substr(name,1,length(?1))=?1 ORDER BY rowid",
        [prefix(bot)],
    )?
    .into_iter()
    .map(|r| Ok(serde_json::from_str(r.s("value"))?))
    .collect()
}

pub(crate) fn accounts(db:&Store,op:&str,p:&V)->Result<V> {
    owner(db,p)?;
    if op=="bots.links.list" {
        let rows=github::accounts(db)?.into_iter().map(|a|json!({"source":"github","workspaceId":"github.com",
            "userId":a["userId"],"login":a["login"]})).collect::<Vec<_>>();
        return Ok(json!({"links":rows}));
    }
    ensure!(p["source"]=="github" && p["workspaceId"]=="github.com" && github_id(p.s("userId")),
        "解除するアカウントを確認してください");
    github::call(db,"unlink",p)
}

fn github_id(value:&str)->bool {
    (1..=20).contains(&value.len()) && !value.starts_with('0') && value.bytes().all(|v|v.is_ascii_digit())
}

pub fn list(db: &Store, p: &V) -> Result<V> {
    owner(db,p)?;
    let bot = p.field("bot", 128)?;
    let record=db.bot(bot)?;
    // GitHub routes remain the single source of truth for the built-in connector.
    let mut rows = db.rows(
        "SELECT 'github' AS mod, r.id AS route, r.owner AS userId, a.login,
                r.repo AS label, r.handle, r.error, r.bot AS botId,r.repo_id AS installationId,r.enabled
         FROM github_routes r JOIN github_accounts a ON a.user_id=r.owner
         WHERE r.bot=? ORDER BY r.id",
        [bot],
    )?;
    // Switching a route bumps the bot revision, even for two changes in the
    // same second. A stale list must never authorize deletion of a later inbox.
    for row in rows.iter_mut().filter(|r| !r.yes("enabled")) {
        row["disabledRevision"]=record["revision"].clone();
    }
    rows.extend(links(db, bot)?);
    Ok(json!({"links":rows}))
}

// Settings > Bots reads once per execution host. Keep accounts even when
// their last repository has been removed. Only counts cross into the summary.
pub fn inventory(db: &Store) -> Result<V> {
    let mut accounts = github::accounts(db)?;
    let mut revisions=json!({});
    for account in &mut accounts {
        let version=account.as_object_mut().unwrap().remove("connectionRevision").unwrap_or_default();
        revisions[account.s("userId")]=version;
    }
    let bots = db.rows(
        "SELECT id,name,agent,paused,face,outfit,color,portrait,emoji,
          (SELECT c.id FROM chats c WHERE c.bot=bots.id AND c.kind='home' AND c.closed=0) AS homeSession
         FROM bots WHERE archived=0 AND id NOT LIKE 'project:%' ORDER BY position,created,rowid",
        [],
    )?;
    let links = db.rows(
        "SELECT 'github' AS mod, r.owner AS userId, r.bot AS botId, count(*) AS total,
                sum(r.error!='') AS errors
           FROM github_routes r JOIN bots b ON b.id=r.bot AND b.archived=0 AND r.enabled=1
          GROUP BY r.owner,r.bot
         UNION ALL
         SELECT json_extract(s.value,'$.mod'), NULL, b.id, count(*), 0
           FROM settings s JOIN bots b ON b.id=json_extract(s.value,'$.botId') AND b.archived=0
          WHERE s.name GLOB 'connector/*' AND json_valid(s.value)
          GROUP BY b.id,json_extract(s.value,'$.mod')",
        [],
    )?;
    let mut info = json!({"accounts":accounts,"bots":bots,"links":links,"features":db.features()?.json(),
        "servers":servers::listed(db)?,"environmentId":servers::identity(db)?,"root":db.root,"groupBindingProtocol":1,"createProtocol":1,"wslHost":servers::wsl()});
    if !accounts.is_empty() {info["connectionRevisions"]=revisions;}
    info["workDefaults"] = catalog::defaults(db)?;
    info["schedules"] = V::Array(db.rows(
        "SELECT s.id,s.title,s.at,s.enabled,s.days,b.name AS botName FROM schedules s
        JOIN chats c ON c.id=s.chat JOIN bots b ON b.id=c.bot ORDER BY s.id",
        [],
    )?);
    Ok(info)
}

fn slug(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_".contains(&c))
}

// A locally registered provider can identify an existing workspace to
// disconnect. Re-adding it always requires the provider's normal setup.
pub(super) fn disconnect(db:&Store,p:&V)->Result<V> {
    owner(db,p)?;
    ensure!(matches!(p.s("source"),"linear"|"discord") && p["on"]==false,
        "この連携では接続解除だけを指定できます");
    let bot=p.field("bot",128)?;
    let external=p.field("id",160)?;
    if let Some(link)=links(db,bot)?.into_iter()
        .find(|r|r["mod"]==p["source"] && r["externalId"]==external) {
        ensure!(p.get("expectedLink").is_none_or(|id|id==&link["id"]),
            "接続が変更されました。もう一度確認してください");
        change(db,"connector.remove",&json!({"id":link["id"],"bot":bot,"mod":link["mod"]}),
            &mut Effects::default())?;
        let mut prefs:V=serde_json::from_str(db.bot(bot)?.s("preferences"))?;
        if let Some(rows)=prefs["members"].as_array_mut() {
            let before=rows.len();
            rows.retain(|m|m["source"]!=p["source"] || m["workspaceId"]!=external);
            if rows.len()!=before {
                db.exec("UPDATE bots SET preferences=?,revision=revision+1 WHERE id=?",params![prefs,bot])?;
            }
        }
    }
    Ok(json!({"bot":catalog::record(db,&p["bot"])?}))
}

// Called in Store's write transaction. Removal and delivery cannot race each other.
pub fn change(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    owner(db,p)?;
    let bot = p.field("bot", 128)?;
    let b = db.bot(bot)?;
    let name = p.field("mod", 64)?;
    ensure!(
        slug(name) && !matches!(name, "github" | "bots" | "pod-side"),
        "連携 mod の名前を確認してください"
    );
    if op == "connector.link" {
        ensure!(!b.yes("archived"), "有効なボットを選んでください");
        let external = p.field("externalId", 160)?;
        let label = p.field("label", 200)?.trim();
        ensure!(
            external
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.:@".contains(&c))
                && !label.chars().any(char::is_control),
            "接続先の識別子と表示名を確認してください"
        );
        let entries = links(db, bot)?;
        if let Some(old) = entries
            .iter()
            .find(|x| x["mod"] == name && x["externalId"] == external)
        {
            return Ok(json!({"link":old,"existing":true}));
        }
        ensure!(entries.len() < 128, "ボットの接続先は128件までです");
        let id = uid();
        let link = json!({"id":id,"mod":name,"botId":bot,"externalId":external,"label":label});
        db.exec(
            "INSERT INTO settings(name,value) VALUES(?,?)",
            params![format!("{}{id}", prefix(bot)), link.to_string()],
        )?;
        return Ok(json!({"link":link}));
    }
    let id = p.field("id", 32)?;
    ensure!(
        id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()),
        "接続番号を確認してください"
    );
    let key = format!("{}{id}", prefix(bot));
    let value = db.one("SELECT value FROM settings WHERE name=?", [&key])?;
    let link: V = serde_json::from_str(value.s("value"))?;
    ensure!(
        link["mod"] == name && link["botId"] == bot,
        "接続先が一致しません"
    );
    if op == "connector.remove" {
        db.exec("DELETE FROM settings WHERE name=?", [&key])?;
        return Ok(json!({"removed":true}));
    }
    ensure!(op == "connector.emit", "未対応の連携操作です");
    ensure!(!b.yes("archived") && !b.yes("paused"), "ボットは停止中です");
    let event = p.field("event", 100)?;
    ensure!(slug(event), "イベント名を確認してください");
    let msg = json!({
        "event":format!("{name}.{event}"), "_eventBot":bot,
        "key":format!("{id}/{}",p.field("key",460)?), "body":p.field("body",12000)?
    });
    schedule::change(db, "event.emit", &msg, fx)
}

// Agent calls are bound to the injected local session. A connector card is
// advice for the owner, never a grant or a request to launch a provider.
pub(crate) fn conversation(db:&Store, op:&str, p:&V, claim:&str) -> Result<V> {
    rooms::verify_origin(db,p)?;
    let actor=if op=="connector.reply"{github::reply_actor(db,claim)?}else{profile_cli::caller(db,claim)?};
    for key in ["chat","sessionId","callerSessionId","viewerChat"] {
        ensure!(p[key].is_null() || arguments::chat(db,p.s(key))?==actor["id"], "別の会話からは操作できません");
    }
    ensure!(["bot","botId"].iter().all(|k|p[*k].is_null() || p[*k]==actor["bot"]) &&
        ["on","onClient","paneKey","teammate","shared","phone","shareViewer","pairedDeviceId","plugin","botToken","teammateId","pluginId","share"].iter().all(|k|p[*k].is_null()), "本人の会話を選んでください");
    ensure!(db.features()?.bots,"この実行先の Bots はオフです");
    check_background(db,op,actor.s("id"))?;
    if op=="connector.reply" {return github::draft(db,&actor,p);}
    ensure!(!context::github_chat(db,actor.s("id"))?, "GitHub の依頼から連携情報は開けません");
    let bot=actor.s("bot");
    let enabled=db.features()?.github;
    let probe=enabled.then(||thread::spawn(github::local_status));
    let rows=links(db,bot)?;
    let routes=github::settings(db,bot)?;
    let status=probe.and_then(|task|task.join().ok().flatten());
    if op=="bots.connectors" {
        ensure!(p.s("workspace").is_empty(),"組織を指定するときは --offer が必要です");
        let mut places=rows.iter().map(|row|json!({"source":row["mod"],"name":row["label"]})).collect::<Vec<_>>();
        places.extend(routes["repositories"].as_array().into_iter().flatten().map(|r|
            json!({"source":"github","id":r["repositoryId"],"name":r["fullName"],"handle":r["handle"]})));
        return Ok(json!({"services":[{"source":"github","tool":"gh","actsAs":"owner","signedIn":status==Some("signed-in"),
            "gh":status,"enabled":enabled,"wakes":enabled && routes.is_object()}],"places":places,
            "transport":"gh","cloudAvailable":false}));
    }
    ensure!(op=="bots.connector.offer" && p["source"]=="github" && enabled, "GitHub の連携を指定してください");
    let result=db.tx(true,||{
        let current=db.chat(actor.s("id"))?;
        ensure!(arguments::session_claim(&current).as_deref()==Some(claim) && current["bot"]==bot &&
            current["room"].is_null() && !context::github_chat(db,actor.s("id"))?,
            "ボット本人の個別の会話で依頼してください");
        db.ready(&current)?;
        ensure!(db.features()?.github && db.features()?.bots, "連携が無効です");
        check_background(db,op,actor.s("id"))?;
        let workspace=p.s("workspace").trim();
        let mut card=json!({"source":"github","botId":bot});
        let connected=github::settings(db,bot)?.is_object();
        let msg=if connected && status==Some("signed-out") {
            card["signIn"]=json!(true);
            "GitHub にサインインしてください。"
        } else {
            if github::valid_login(workspace){card["workspace"]=json!(workspace);}
            if connected {
                card["addAccess"]=json!(true);
                "GitHub のアクセス先を追加してください。"
            }else{"GitHub を接続してください。"}
        };
        let mid=db.add(actor.s("id"),"notice",msg,false,&json!({"purpose":"connector-offer"}))?;
        db.exec("UPDATE messages SET card=? WHERE id=?",params![json!({"connectorOffer":card}),mid])?;
        Ok(json!({"offered":true,"message":msg,"messageId":mid}))
    })?;
    db.signal()?;
    Ok(result)
}
