//! Desktop owner operations. GitHub requests never enter the agent action
//! dispatcher. Authorization uses numeric GitHub IDs, not display names.
use super::*;
mod api;
mod delivery;
mod sync;
mod tasks;

const MEMBER_LIMIT: usize = 50;
pub(crate) use api::local_status;
pub(crate) use api::valid_login;
pub(crate) use delivery::{draft,reply_actor,reply_claim};
pub(crate) fn permitted_sender(route:&V, user:&str)->Result<bool>{delivery::allowed(route,user)}


const ROUTES: &str = "SELECT r.*, a.login, a.default_bot, b.name, b.paused, b.archived, b.revision AS bot_revision
 FROM github_routes r JOIN github_accounts a ON a.user_id=r.owner JOIN bots b ON b.id=r.bot";

pub fn summary(db: &Store) -> Result<V> {
    db.one("SELECT count(*) AS connected,
        count(*) FILTER (WHERE error!='') AS errors,
        (SELECT count(*) FROM github_inbox i JOIN github_routes g ON i.route=g.id WHERE g.enabled=1 AND (state IN ('pending','posting')
         OR (state='running' AND EXISTS (SELECT 1 FROM messages WHERE reply_to=i.message AND role='agent')))) AS pending
        FROM github_routes WHERE enabled=1",[])
}

pub fn settings(db: &Store, bot: &str) -> Result<V> {
    let repos=db.rows("SELECT repo_id AS repositoryId, repo AS fullName,handle FROM github_routes WHERE bot=? AND enabled=1 ORDER BY id",[bot])?;
    // Inactive rows also retain history after the last disconnection.
    // Only the explicit active repository list can enable deliveries.
    let removed = db
        .rows(
            "SELECT repo_id FROM github_routes WHERE bot=? AND enabled=0 ORDER BY id DESC LIMIT 100",
            [bot],
        )?
        .into_iter()
        .map(|r| r["repo_id"].clone())
        .collect::<Vec<_>>();
    Ok(if repos.is_empty() {
        V::Null
    } else {
        json!({"repositories":repos,"removedInstallationIds":removed})
    })
}

pub(super) fn accounts(db: &Store) -> Result<Vec<V>> {
    let mut users=db.rows("SELECT user_id AS userId,login,default_bot AS defaultBotId FROM github_accounts ORDER BY rowid",[])?;
    for user in &mut users {
        user["connectionRevision"]=connection_revision(db,&user["userId"])?;
    }
    Ok(users)
}

fn connection_revision(db:&Store, owner:&V)->Result<V> {
    let rows=db.rows("SELECT r.id,r.owner,r.bot,r.repo_id,r.repo,r.enabled,r.created,b.revision FROM github_routes r JOIN bots b ON b.id=r.bot WHERE r.owner=? ORDER BY r.id",
        params![owner])?;
    Ok(json!(hash(&json!(rows).to_string())))
}

// The profile shows this store's active authorizations without contacting gh.
pub(super) fn requester_routes(db:&Store,bot:&str)->Result<Vec<V>> {
    let mut rows=db.rows("SELECT r.id,r.repo_id AS repoId,r.repo,r.owner,a.login,r.members
        FROM github_routes r JOIN github_accounts a ON a.user_id=r.owner
        WHERE r.bot=? AND r.enabled=1 ORDER BY r.repo,r.id",[bot])?;
    for row in &mut rows { row["members"]=serde_json::from_str(row.s("members"))?; }
    Ok(rows)
}

// Owner preview of the data safe to display in one shared Bot's list.
// Never run gh or include another Bot's default, routes or member grants.
fn shared_state(db:&Store,bot:&str)->Result<V> {
    ensure!(!db.bot(bot)?.yes("archived"), "ボットを確認してください");
    let mut accounts=vec![];
    let mut installs=vec![];
    for a in self::accounts(db)? {
        let rows=db.rows("SELECT repo,repo_id FROM github_routes WHERE owner=? AND bot=? AND enabled=1 ORDER BY id",
            params![a["userId"],bot])?;
        if rows.is_empty(){continue;}
        for r in &rows {
            installs.push(json!({"installationId":r["repo_id"],"accountLogin":r.s("repo").split('/').next(),
                "repositories":[{"fullName":r["repo"]}]}));
        }
        accounts.push(json!({"userId":a["userId"],"login":a["login"],
            "installations":rows.iter().map(|r|&r["repo_id"]).collect::<Vec<_>>(),
            "defaultBotId":(a["defaultBotId"]==bot).then_some(bot)}));
    }
    Ok(json!({"ok":true,"value":{"installUrl":"","account":accounts.first(),"accounts":accounts,"installations":installs}}))
}

// One explicitly selected repository. Never infer that an approval request
// exists from a 404, and do not save any access during the read.
fn access(db:&Store,p:&V)->Result<V> {
    let name=api::repository(p.s("repo").trim())?;
    ensure!(!db.bot(p.s("bot"))?.yes("archived"), "有効なボットを指定してください");
    ensure!(api::user(None)?["userId"]==p["userId"],"サインイン中のアカウントが変わりました");
    let data=match api::get(&format!("repos/{name}")) {
        Ok(data)=>data,
        Err(e)=>return match e.downcast_ref::<api::RepositoryUnavailable>() {
            Some(api::RepositoryUnavailable(reason))=>Ok(json!({"status":reason})),
            None=>Err(e),
        }
    };
    let full=api::repository(data.s("full_name"))?;
    ensure!(name.eq_ignore_ascii_case(full),"リポジトリ名が変わりました");
    Ok(json!({"status":"ready","installations":[{"installationId":api::id(&data)?,
        "accountLogin":full.split('/').next(),"repositories":[{"fullName":full}]}]}))
}

fn signed_out() -> V {
    json!({"ok":false,"error":"signed_out"})
}

fn state(db: &Store, include_local: bool) -> Result<V> {
    // The desktop can manage saved routes even while gh is unavailable.
    let probe=include_local.then(||thread::spawn(api::local_status));
    let (gh, user) = match api::signed_in() {
        Ok((_, V::Null)) if !include_local => return Ok(signed_out()),
        Ok((gh, user)) => (Some(gh), user),
        Err(_) if include_local => (None, V::Null),
        Err(e) => return Err(e),
    };
    let mut accounts = accounts(db)?;
    let mut routes = db.rows(&format!("{ROUTES} ORDER BY r.id"), [])?;
    let mut installations = vec![];
    for a in &mut accounts {
        let mut ids = vec![];
        for r in routes.iter().filter(|r| r["owner"] == a["userId"]) {
            if ids.contains(&r["repo_id"]) {
                continue;
            }
            ids.push(r["repo_id"].clone());
            installations.push(json!({"installationId":r["repo_id"],"accountLogin": r.s("repo").split('/').next(),"repositories":[{"fullName":r["repo"]}]}));
        }
        a["installations"] = json!(ids);
    }
    for r in &mut routes {
        r["members"] = serde_json::from_str(r.s("members"))?;
    }
    let account = accounts.iter().find(|a| a["userId"] == user["userId"]);
    let mut state = json!({"ok":true,"value":{"installUrl":"https://cli.github.com/","current":user,"account":account,"accounts":accounts,
        "installations":installations,"defaultBotId":account.map(|a|&a["defaultBotId"]),
        "routes":routes,"transport":"gh","mention":"@herdr-pod"}});
    if include_local {
        let mut counts = json!({});
        for row in db.rows("SELECT id,COALESCE(json_array_length(preferences,'$.members'),0) AS n FROM bots WHERE archived=0", [])? {
            counts[row.s("id")] = row["n"].clone();
        }
        state["value"]["botMembers"] = counts;
        state["value"]["memberLimit"] = json!(MEMBER_LIMIT);
        state["value"]["localSignIn"] = json!(probe.and_then(|t|t.join().ok().flatten()));
    }
    if let Some(gh) = gh {
        state["value"]["gh"] = json!(gh);
    }
    Ok(state)
}

// Count enabled routes in the same write transaction as the change.
// When editing one route its replacement is already included in proposed.
fn member_limit(db:&Store,bot:&str,except:Option<&str>,proposed:usize)->Result<()> {
    let other = db.one("SELECT COALESCE(sum(json_array_length(members)),0) AS n FROM github_routes
        WHERE bot=?1 AND (?2 IS NULL OR repo_id<>?2) AND enabled=1",params![bot,except])?.n("n") as usize;
    ensure!(proposed+other<=200,"質問できる人はボット全体で200人までです");
    Ok(())
}

pub(super) fn check_ordinary_members(db:&Store, bot:&str, before:&V, next:&V)->Result<()> {
    if next.is_null() || next==before {return Ok(())}
    let members=next.as_array().context("質問できる人を確認してください")?;
    let mut old=before.as_array().into_iter().flatten().collect::<Vec<_>>();
    let only_removals=members.iter().all(|m| {
        if let Some(i)=old.iter().position(|u|["source","workspaceId","id"].iter().all(|key| u[*key]==m[*key])){
            old.swap_remove(i);
            true
        } else {false}
    });
    if !only_removals { member_limit(db,bot,None,members.len())?; }
    Ok(())
}

// Verify the permissions shown in the editor again in the write transaction.
// Unrelated poll timestamps and inbox activity do not invalidate a draft.
fn check_members(db: &Store, p: &V, repo: &str, members: &[V]) -> Result<()> {
    let bot = p.field("bot", 128)?;
    ensure!(members.len()<=MEMBER_LIMIT,"この接続で質問できる人は50人までです");
    let row = db.rows("SELECT id,repo_id AS repoId,handle,auto_run AS autoRun,auto_post AS autoPost,enabled,members
        FROM github_routes WHERE owner=? AND bot=? AND repo_id=?",params![p["userId"],bot,repo])?.pop();
    let mut saved = row.unwrap_or_default();
    if !saved.is_null() {
        saved["members"] = serde_json::from_str(saved.s("members"))?;
    }
    ensure!(p.get("expectedRoute").is_none_or(|expected| expected == &saved),
        "接続設定が変更されました。もう一度開いてください");
    let record=db.bot(bot)?;
    ensure!(p.get("expectedRevision").is_none_or(|r|r==&record["revision"]),
        "ボットの設定が変更されました。もう一度開いてください");
    let prefs: V = serde_json::from_str(record.s("preferences"))?;
    let proposed = prefs["members"].as_array().map_or(0,Vec::len) + members.len();
    let only_removals = saved.yes("enabled") && members.iter().all(|m|
        saved["members"].as_array().is_some_and(|old| old.iter().any(|u| u["userId"]==m["userId"])));
    if !members.is_empty() && !only_removals {
        member_limit(db,bot,Some(repo),proposed)?;
        // A person may be allowed on two repositories of the same workspace.
        // Count them once for the workspace without widening either grant.
        if let Some((org,_))=p.s("repo").trim().split_once('/') {
            let mut ids=members.iter().map(|m|m.s("userId").to_owned()).collect::<std::collections::HashSet<_>>();
            for row in requester_routes(db,bot)? {
                if row["repoId"]!=repo && row.s("repo").split_once('/').is_some_and(|(name,_)|name.eq_ignore_ascii_case(org)){
                    ids.extend(row["members"].as_array().into_iter().flatten().map(|m|m.s("userId").to_owned()));
                }
            }
            ensure!(ids.len()<=MEMBER_LIMIT,"同じ GitHub 組織で質問できる人は50人までです");
        }
    }
    Ok(())
}

fn save_requesters(db:&Store,p:&V,repo:&str,members:&[V])->Result<V>{
    let saved=&p["expectedRoute"];
    ensure!(saved.yes("enabled") && saved["repoId"]==repo && p["members"].is_array(),
        "接続済みのリポジトリを指定してください");
    check_members(db,p,repo,members)?;
    if saved["members"]==json!(members) {
        return Ok(json!({"route":saved["id"],"members":members}));
    }
    ensure!(db.exec("UPDATE github_routes SET members=? WHERE id=? AND owner=? AND bot=? AND repo_id=? AND enabled=1",
        params![json!(members),saved["id"],p["userId"],p["bot"],repo])?==1,"接続先が変更されました");
    Ok(json!({"route":saved["id"],"members":members}))
}

// Add against the current row under the writer lock. Other additions may
// have arrived while GitHub resolved these names. Do not replay old members.
fn add_requesters(db:&Store,p:&V,repo:&str,people:&[V])->Result<V>{
    let saved=&p["expectedRoute"];
    let additive=p["addMembers"].is_array() && p["members"].is_null();
    ensure!(saved.yes("enabled") && saved["repoId"]==repo &&
        (additive && !people.is_empty() || p["members"].is_array() && !p.yes("requesterOnly")),
        "追加先と利用者を確認してください");
    let mut current=db.one("SELECT id,repo_id AS repoId,handle,auto_run AS autoRun,auto_post AS autoPost,enabled,members
        FROM github_routes WHERE id=? AND owner=? AND bot=? AND repo_id=? AND enabled=1",
        params![saved["id"],p["userId"],p["bot"],repo])?;
    current["members"]=serde_json::from_str(current.s("members"))?;
    ensure!(["id","repoId","handle","enabled","autoRun","autoPost"].iter().all(|key|saved[*key]==current[*key]),
        "接続設定が変更されました。もう一度開いてください");
    let mut next=current["members"].as_array().context("利用者を確認できません")?.clone();
    let old=saved["members"].as_array().context("元の依頼者を確認してください")?;
    ensure!(!p.yes("undo") || additive && old.is_empty() && next.is_empty(),
        "依頼者が変更されました。もう一度確認してください");
    let known=|user:&V|old.iter().any(|m|m["userId"]==user["userId"]);
    if !additive {
        // Remove only the people actually removed from the displayed list.
        next.retain(|m|!known(m) || people.iter().any(|u|u["userId"]==m["userId"]));
    }
    for who in people {
        if known(who) {continue;}
        ensure!(!db.has("SELECT 1 FROM github_accounts WHERE user_id=?",params![who["userId"]])?,
            "連携の所有者は追加できません");
        if !next.iter().any(|u|u["userId"]==who["userId"]) {next.push(who.clone());}
    }
    let mut update=p.clone();
    update["expectedRoute"]=current;
    update["members"]=json!(next);
    save_requesters(db,&update,repo,&next)
}

fn link(db: &Store, p: &V) -> Result<V> {
    let b = db.bot(p.s("bot"))?;
    ensure!(!b.yes("archived"), "有効なボットを選んでください");
    let login = api::user(None)?;
    let owner = login.s("userId");
    ensure!(
        p["userId"] == owner,
        "サインイン中のアカウントが変わりました"
    );
    let repo = api::repository(p.s("repo").trim())?;
    let info = api::get(&format!("repos/{repo}"))?;
    let full = api::repository(info.s("full_name"))?;
    ensure!(
        full.eq_ignore_ascii_case(repo),
        "リポジトリ名が変わりました"
    );
    let id = api::id(&info)?;
    ensure!(p.get("expectedRepository").is_none_or(|expected|expected==&id),
        "リポジトリが変更されました。もう一度確認してください");
    let handle = p.s("handle").trim();
    ensure!(
        (1..=64).contains(&handle.len())
            && handle
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || b"-_".contains(&x)),
        "呼び名には英数字、-、_ を使ってください"
    );
    let mut members = vec![];
    let additions = p.yes("requesterOnly") && p.get("addMembers").is_some();
    let field = if additions {"addMembers"} else {"members"};
    if let Some(people) = p[field].as_array() {
        ensure!(people.len() <= 200, "一度に指定できる依頼者は200人までです");
        for who in people {
            let u = api::user(Some(who.s("login")))?;
            ensure!(
                who["userId"] == u["userId"],
                "依頼者のアカウントが変わりました"
            );
            if u["userId"] != owner && !members.iter().any(|m:&V|m["userId"]==u["userId"]) {
                ensure!(!db.has("SELECT 1 FROM github_accounts WHERE user_id=?",params![u["userId"]])?,
                    "連携の所有者は追加できません");
                members.push(u)
            }
        }
    }
    ensure!(
        !p.yes("autoPost") || p.yes("autoRun"),
        "自動返信には自動実行を指定してください"
    );
    let confirmed=api::user(None)?;
    ensure!(confirmed["userId"]==owner,"サインイン中のアカウントが変わりました");
    let since = response::iso(now())?;
    db.tx(true,||{
        ensure!(!db.bot(b.s("id"))?.yes("archived") && db.features()?.github,"接続先が利用できません");
        db.exec("INSERT INTO github_accounts(user_id,login) VALUES(?,?)
             ON CONFLICT(user_id) DO UPDATE SET login=excluded.login WHERE github_accounts.login<>excluded.login",
             params![owner,confirmed["login"]])?;
        if additions { return add_requesters(db,p,&id,&members); }
        if p.yes("requesterOnly") {return save_requesters(db,p,&id,&members);}
        let saved=&p["expectedRoute"];
        if saved.yes("enabled") && saved["handle"]==handle && saved.yes("autoRun")==p.yes("autoRun") &&
            saved.yes("autoPost")==p.yes("autoPost") && p["members"].is_array() &&
            db.has("SELECT 1 FROM github_routes WHERE id=? AND repo=?",params![saved["id"],full])? {
            let mut out=add_requesters(db,p,&id,&members)?;
            out["repo"]=json!(full);
            out["handle"]=json!(handle);
            return Ok(out);
        }
        check_members(db,p,&id,&members)?;
        ensure!(!db.has("SELECT 1 FROM github_routes WHERE repo_id=? AND owner<>?",params![id,owner])?,
            "別アカウントで接続済みのリポジトリです");
        ensure!(!db.has("SELECT 1 FROM github_routes WHERE repo_id=? AND handle=? AND bot<>?",params![id,handle,b["id"]])?,
            "このリポジトリでは別のボットがこの呼び名を使っています");
        db.exec("INSERT INTO github_routes(owner,repo_id,repo,bot,handle,members,auto_run,auto_post,created,since)
              VALUES(?,?,?,?,?,?,?,?,?,?)
              ON CONFLICT(owner,repo_id,bot) DO UPDATE SET enabled=1,repo=excluded.repo,handle=excluded.handle,
              members=excluded.members,auto_run=excluded.auto_run,auto_post=excluded.auto_post,
              since=excluded.since,created=excluded.created,next_check=0,error=''",
              params![owner,id,full,b["id"],handle,members,p.yes("autoRun"),p.yes("autoPost"),since,since])?;
        db.one("SELECT id AS route,repo,handle FROM github_routes WHERE owner=? AND bot=? AND repo_id=?",
                params![owner,b["id"],id])
    })
}

fn clear_grants(db:&Store, bot:&str, id:&str)->Result<()> {
    let last=!db.has("SELECT 1 FROM github_routes WHERE bot=? AND enabled=1",[bot])?;
    let mut prefs:V=serde_json::from_str(db.bot(bot)?.s("preferences"))?;
    if let Some(rows)=prefs["members"].as_array_mut(){
        rows.retain(|m|m["source"]!="github" || (!last&&m["workspaceId"]!=id));
    }
    db.exec("UPDATE bots SET preferences=?,revision=revision+1 WHERE id=?",params![prefs,bot])?;
    Ok(())
}

fn change(db: &Store, op: &str, p: &V) -> Result<V> {
    if op == "setDefaultBot" {
        let bot = p
            .get("botId")
            .or_else(|| p.get("bot"))
            .context("ボットか解除を指定してください")?;
        ensure!(p.get("bot").is_none_or(|id|id==bot),"ボットが一致しません");
        ensure!(
            bot.is_null() || bot.as_str().is_some_and(|id| !id.is_empty()),
            "ボットを確認してください"
        );
    }
    let owner = if p["userId"].is_string() {
        p["userId"].clone()
    } else if matches!(op, "unlink" | "setDefaultBot") {
        let (_, user) = api::signed_in()?;
        if user.is_null() {
            return Ok(signed_out());
        }
        user["userId"].clone()
    } else {
        api::user(None)?["userId"].clone()
    };
    match op {
        "unlink" => {
            db.tx(true,||{
                if !db.has("SELECT 1 FROM github_accounts WHERE user_id=?",params![owner])? {return Ok(());}
                if p.get("expectedBots").is_some() || p.get("connectionRevision").is_some() {
                    ensure!(p["connectionRevision"]==connection_revision(db,&owner)?,
                        "接続が変更されました。もう一度確認してください");
                }
                if let Some(expected)=p["expectedBots"].as_array() {
                    let current=db.rows("SELECT DISTINCT r.bot FROM github_routes r JOIN bots b ON b.id=r.bot
                        WHERE r.owner=? AND r.enabled=1 AND b.archived=0 ORDER BY r.bot",
                        params![owner])?;
                    ensure!(current.is_empty() || current.len()==expected.len() &&
                        current.iter().all(|r|expected.contains(&r["bot"])),
                        "接続しているボットが変わりました。もう一度確認してください");
                }
                let links=db.rows("SELECT bot,repo_id FROM github_routes WHERE owner=? AND enabled=1",params![owner])?;
                db.exec("DELETE FROM github_accounts WHERE user_id=?",params![owner])?;
                for link in links {clear_grants(db,link.s("bot"),link.s("repo_id"))?;}
                Ok(())
            })?;
        }
        "remove" => {
            db.tx(true, || {
                let route=db.one("SELECT bot,repo_id,enabled FROM github_routes WHERE id=? AND owner=?",
                    params![p["route"],owner])?;
                let bot=p.get("botId").unwrap_or(&p["bot"]);
                ensure!(p.get("bot").is_none_or(|id|id==bot),"ボットが一致しません");
                if p.get("disabledOnly").is_some() || p.get("repoId").is_some() || p.get("disabledRevision").is_some() {
                    ensure!(p["disabledOnly"]==true && p["userId"]==owner && route["bot"]==*bot &&
                        route["repo_id"]==p["repoId"] && !route.yes("enabled") &&
                        p["disabledRevision"].is_number() && p["disabledRevision"]==db.bot(route.s("bot"))?["revision"],
                        "接続先が変更されました。もう一度開いてください");
                }
                ensure!(
                    db.exec(
                        "DELETE FROM github_routes WHERE id=? AND owner=? AND (?3 IS NULL OR bot=?3)",
                        params![p["route"], owner, bot]
                    )? == 1,
                    "接続が見つかりません"
                );
                if route.yes("enabled") {clear_grants(db,route.s("bot"),route.s("repo_id"))?;}
                db.exec(
                    "UPDATE github_accounts SET default_bot=NULL WHERE user_id=?1
                     AND NOT EXISTS (SELECT 1 FROM github_routes WHERE owner=?1 AND bot=github_accounts.default_bot AND enabled=1)",
                    params![owner],
                )?;
                Ok(())
            })?;
        }
        "setDefaultBot" => {
            let bot = p.get("botId").unwrap_or(&p["bot"]);
            ensure!(
                bot.is_null()
                    || db.has(
                        "SELECT 1 FROM github_routes r JOIN bots b ON b.id=r.bot WHERE r.owner=? AND r.bot=? AND r.enabled=1 AND b.archived=0",
                        params![owner, bot]
                    )?,
                "接続済みのボットを選んでください"
            );
            let existing=db.one("SELECT default_bot FROM github_accounts WHERE user_id=?",params![owner])?;
            if existing["default_bot"]==*bot {return Ok(json!({"ok":true}));}
            ensure!(p.get("expectedDefaultBotId").is_none_or(|old|old==&existing["default_bot"]),
                "既定の担当が変更されました。もう一度確認してください");
            ensure!(
                db.exec(
                    "UPDATE github_accounts SET default_bot=? WHERE user_id=?",
                    params![bot, owner]
                )? == 1,
                "未接続のアカウントです"
            );
        }
        _ => bail!("操作が不正です"),
    }
    // JSON omits the undefined result of unlink and setDefaultBot.
    Ok(if op == "remove" {
        json!({"ok":true,"value":{}})
    } else {
        json!({"ok":true})
    })
}

pub fn call(db: &Store, op: &str, p: &V) -> Result<V> {
    connectors::owner(db,p)?;
    // Account removal by stored id and local history work even when gh is disabled.
    let local = matches!(op, "inbox" | "dismiss")
        || (matches!(op, "remove" | "unlink" | "setDefaultBot") && p["userId"].is_string());
    if !local {
        ensure!(db.features()?.github, "この実行先の GitHub 連携はオフです");
    }
    match op {
        "state" if p.get("sharedBotId").is_some() => return shared_state(db,p.field("sharedBotId",128)?),
        "state" => return state(db, p.yes("includeLocal")),
        "local" => return Ok(json!({"gh":local_status()})),
        "access" => return access(db,p),
        "users" => {
            if !p["userId"].is_null() {
                let account = match api::user(None) {
                    Ok(u) => u,
                    Err(e) if e.is::<api::SignedOut>() => return Ok(signed_out()),
                    Err(e) => return Err(e),
                };
                ensure!(account["userId"] == p["userId"], "サインイン中のアカウントが変わりました");
            }
            let user = match api::user(Some(p.s("query").trim().trim_start_matches('@'))) {
                Ok(u) => u,
                Err(e) if e.is::<api::SignedOut>() => return Ok(signed_out()),
                Err(e) => return Err(e),
            };
            return Ok(
                json!({"ok":true,"value":{"members":[{"id":user["userId"],"name":user["login"]}],"complete":true}}),
            );
        }
        "inbox" => return delivery::list(db, p),
        "tasks" => return tasks::list(p),
        "sync" => return sync::poll(db, p.n("route"), false),
        _ => {}
    }
    let _lock = runtime::lock(db, "github")?;
    let flags = db.features()?;
    ensure!(local || flags.github, "この実行先の GitHub 連携はオフです");
    if matches!(op, "send" | "dispatch" | "reply") {
        ensure!(flags.bots, "この実行先の Bots はオフです");
    }
    let before=db.conn.total_changes();
    let out = match op {
        "link" => link(db, p),
        "setDefaultBot" | "unlink" | "remove" => change(db, op, p),
        "dispatch" => delivery::dispatch(db, p.n("id")),
        "dismiss" => delivery::dismiss(db, p.n("id")),
        "send" => tasks::send(db, p),
        "reply" => delivery::reply(db, p, false),
        _ => bail!("不明な GitHub 操作です"),
    };
    if db.conn.total_changes()!=before { db.signal()?; }
    out
}

pub fn due(db: &Store) -> Result<bool> {
    let flags = db.features()?;
    Ok(flags.github
        && flags.bots
        && db.has(
            "SELECT 1 FROM github_routes WHERE enabled=1 AND next_check<=?",
            [now()],
        )?)
}

// The periodic desktop tick and the optional hc timer use the same lock and
// cursor. A GitHub timeout never holds a SQLite transaction or blocks the timer.
pub fn background(db: &Store) {
    if !due(db).unwrap_or(false) {
        return;
    }
    static CHECKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if CHECKING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let root = db.root.clone();
    thread::spawn(move || {
        if let Ok(db) = Store::open(&root) {
            let _ = sync::poll(&db, 0, true);
        }
        CHECKING.store(false, std::sync::atomic::Ordering::Release);
    });
}

// gh routes expose a repository's numeric id as the installation id.
// A per-bot switch preserves the account, other repositories and the inbox.
// Evaluate the entire confirmation under the existing connection.set write
// lock. Each route keeps its own repository, owner and automatic-run policy.
fn organization(db:&Store,p:&V)->Result<V> {
    let bot=p.field("bot",128)?;
    let org=p.field("organization",39)?;
    let owner=p.field("userId",20)?;
    let on=p.yes("on");
    let expected=p["expectedRoutes"].as_array().filter(|ids|!ids.is_empty())
        .context("接続一覧をもう一度確認してください")?;
    ensure!(valid_login(org),"組織名を確認してください");
    let rows=db.rows("SELECT id,repo_id,repo,owner,enabled FROM github_routes WHERE bot=? ORDER BY id",[bot])?;
    let selected=rows.iter().filter(|row|row.yes("enabled")!=on && row["owner"]==owner &&
        row.s("repo").split_once('/').is_some_and(|(name,_)|name.eq_ignore_ascii_case(org))).collect::<Vec<_>>();
    if !selected.is_empty() {
        ensure!(expected.len()==selected.len() && selected.iter().all(|row|expected.iter()
            .any(|r|r["route"]==row["id"] && r["id"]==row["repo_id"])),
            "組織の接続先が変更されました。もう一度確認してください");
        let partial=rows.iter().filter(|r|r.yes("enabled")).count()>selected.len();
        ensure!(on || p["expectedPartial"]==partial,"ほかの接続が変更されました。もう一度確認してください");
        if !on && partial {
            ensure!(rows.iter().filter(|r|!r.yes("enabled")).count()+selected.len()<=100,
                "外した接続が100件を超えます");
        }
        for row in selected {
            switch_route(db,&json!({"bot":bot,"id":row["repo_id"],"source":"github","on":on,
                "expectedRoute":row["id"],"userId":owner}),true)?;
        }
    }
    Ok(json!({"bot":catalog::record(db,&p["bot"])?}))
}

pub fn connection(db: &Store, p: &V) -> Result<V> {
    if matches!(p.s("source"),"linear"|"discord") {return connectors::disconnect(db,p);}
    connectors::owner(db,p)?;
    ensure!(
        p["source"] == "github" && p["on"].is_boolean(),
        "GitHub の登録先を選んでください"
    );
    if p.get("organization").is_some(){return organization(db,p);}
    ensure!(p.get("expectedRoutes").is_none(),"組織を指定してください");
    switch_route(db,p,false)
}

fn switch_route(db:&Store,p:&V,batch_checked:bool)->Result<V>{
    let bot = p.field("bot", 128)?;
    let id = p.field("id", 128)?;
    let enabled = p.yes("on");
    let row=db.rows("SELECT id,owner,enabled FROM github_routes WHERE bot=? AND repo_id=?",params![bot,id])?.pop();
    let unchanged=|| -> Result<V> { Ok(json!({"bot":catalog::record(db,&p["bot"])?})) };
    let Some(row)=row else {
        ensure!(!enabled && p["expectedRoute"].is_number() ||
            db.has("SELECT 1 FROM github_routes WHERE repo_id=?",[id])?, "接続先がありません");
        return unchanged();
    };
    if row.yes("enabled")==enabled { return unchanged(); }
    ensure!(p.get("expectedRoute").is_none_or(|r|r==&row["id"]) &&
        p.get("userId").is_none_or(|u|u==&row["owner"]), "接続先が変更されました。もう一度開いてください");
    if enabled {
        ensure!(db.features()?.github && !db.bot(bot)?.yes("archived"), "GitHub 連携はオフです");
    } else {
        let partial=db.has("SELECT 1 FROM github_routes WHERE bot=? AND repo_id<>? AND enabled=1",params![bot,id])?;
        ensure!(p.get("expectedPartial").is_none_or(|v|v==partial),
            "ほかの接続が変更されました。再読み込みしてもう一度確認してください");
        ensure!(batch_checked || !partial || db.one("SELECT count(*) AS n FROM github_routes WHERE bot=? AND enabled=0",[bot])?.n("n")<100,
            "外した接続が100件に達しました");
    }
    // A re-added route starts with owner confirmation, never the old grants or automatic posting.
    let since=response::iso(now())?;
    if db.exec("UPDATE github_routes SET enabled=?,members='[]',auto_run=0,auto_post=0,next_check=0,
        created=?2,since=?2,error='' WHERE bot=?3 AND repo_id=?4 AND enabled<>?1",
        params![enabled,since,bot,id])?>0{
        db.exec("UPDATE github_accounts SET default_bot=NULL WHERE default_bot=?1 AND NOT EXISTS
            (SELECT 1 FROM github_routes WHERE owner=github_accounts.user_id AND bot=?1 AND enabled=1)", [bot])?;
        clear_grants(db,bot,id)?;
    }
    Ok(json!({"bot":catalog::record(db,&p["bot"])?}))
}

// Owner-only refresh for a linked PR. Use the already enabled route, never
// look up an arbitrary repository supplied by an item author.
pub(super) fn item_pr(db:&Store,bot:&str,repo:&str,number:i64)->Result<String> {
    let route=db.one(&format!("{ROUTES} WHERE r.bot=? AND r.enabled=1 AND lower(r.repo)=? AND b.archived=0 AND b.paused=0"),params![bot,repo])?;
    ensure!(number>0 && api::user(None)?["userId"]==route["owner"],"接続した GitHub アカウントを確認してください");
    let path=api::check_repo(&route)?;
    let pr=api::get(&format!("{path}/pulls/{number}"))?;
    ensure!(pr["number"]==number && api::id(&pr["base"]["repo"])?==route.s("repo_id") &&
        db.has("SELECT 1 FROM github_routes WHERE id=? AND enabled=1 AND bot=? AND repo_id=? AND owner=?",
            params![route["id"],bot,route["repo_id"],route["owner"]])?,"接続先を確認できません");
    Ok(match pr.s("state") {
        "open" if pr.yes("draft")=>"draft",
        "open"=>"open",
        "closed" if pr.yes("merged")=>"merged",
        "closed"=>"closed",
        _=>bail!("PR の状態を確認できません"),
    }.to_string())
}

#[test]
fn requester_scope_and_limits() -> Result<()> {
    let path = env::temp_dir().join(format!("pod-requesters-{}",uid()));
    let db = Store::open(&path)?;
    let bot = db.call("bot.save",&json!({"name":"Review"}))?["bot"].clone();
    let owner = json!({"userId":"1","bot":bot,"expectedRoute":null});
    let member = json!({"userId":"2","login":"maru"});
    let people = vec![member.clone()];
    check_members(&db,&owner,"100",&people)?;
    db.exec("INSERT INTO github_accounts(user_id,login) VALUES('1','owner')",[])?;
    db.exec("INSERT INTO github_routes(owner,bot,repo_id,repo,handle,members,created,since)
        VALUES('1',?,'100','owner/p','m',?,'','')",params![bot,json!(people)])?;
    assert!(check_members(&db,&owner,"100",&people).is_err());
    let mut current = owner.clone();
    current["expectedRoute"] = json!({"id":1,"repoId":"100","handle":"m","autoRun":0,
        "autoPost":0,"enabled":1,"members":people});
    check_members(&db,&current,"100",&people)?;
    let local=(0..199).map(|id|json!({"source":"slack","workspaceId":"w","id":id.to_string()})).collect::<Vec<_>>();
    let id=bot.as_str().unwrap();
    let apply=|updates:V|db.call("bot.controls",&json!({"bot":bot,"revision":db.bot(id)?["revision"],"updates":updates}));
    let all=apply(json!({"addMembers":local}))?;
    assert_eq!(all["members"],json!(local));
    let extra=json!({"source":"slack","workspaceId":"w","id":"200"});
    assert!(apply(json!({"addMembers":[extra]})).is_err());
    let other=db.call("bot.save",&json!({"name":"Other"}))?["bot"].clone();
    db.call("bot.controls",&json!({"bot":other,"revision":db.bot(other.as_str().unwrap())?["revision"],"updates":{"addMembers":local}}))?;
    let second=json!({"userId":"3","login":"hana"});
    let two=vec![people[0].clone(),second];
    current["members"]=json!(two);
    assert!(db.tx(true,||save_requesters(&db,&current,"100",&two)).is_err());
    let cleared=apply(json!({"removeMembers":local}))?;
    assert_eq!(cleared["members"],json!([]));
    // Prepare a replacement under the old valid total. Change only the
    // connector before committing it, leaving the ordinary revision intact.
    let replacement=catalog::input(&db,"bots.update",json!({"bot":bot,"updates":{"members":local}}))?;
    db.tx(true,||save_requesters(&db,&current,"100",&two))?;
    assert!(apply(json!({"addMembers":local})).is_err());
    assert!(db.call("bot.save",&replacement).is_err());
    let reopened=Store::open(&path)?;
    assert_eq!(reopened.profile(reopened.bot(id)?)?["members"],json!([]));
    assert_eq!(requester_routes(&reopened,id)?[0]["members"],json!(two));
    drop(reopened);
    current["expectedRoute"]["members"]=json!(two);
    current["members"]=json!(people);
    db.tx(true,||save_requesters(&db,&current,"100",&people))?;
    current["expectedRoute"]["members"]=json!(people);
    assert_eq!(apply(json!({"addMembers":local}))?["members"],json!(local));
    assert!(check_members(&db,&owner,"200",&people).is_err());
    check_members(&db,&current,"100",&people)?;
    assert_eq!(requester_routes(&db,bot.as_str().unwrap())?[0]["members"],json!(people));
    db.exec("UPDATE github_routes SET since='unchanged',next_check=123",[])?;
    current["members"]=json!([]);
    db.tx(true,||save_requesters(&db,&current,"100",&[]))?;
    let saved=db.one("SELECT members,since,next_check FROM github_routes",[])?;
    assert_eq!(saved,json!({"members":"[]","since":"unchanged","next_check":123}));
    assert!(save_requesters(&db,&current,"100",&people).is_err());
    current["expectedRoute"]["members"]=json!([]);
    db.exec("UPDATE github_routes SET enabled=0,members=?",params![json!(two)])?;
    assert_eq!(apply(json!({"addMembers":[extra]}))?["members"].as_array().unwrap().len(),200);
    db.exec("UPDATE github_routes SET enabled=1",[])?;
    assert_eq!(apply(json!({"removeMember":extra}))?["members"],json!(local));
    db.exec("UPDATE github_routes SET enabled=0",[])?;
    assert!(check_members(&db,&current,"100",&people).is_err());
    assert!(call(&db,"users",&json!({"expectedRoot":"other","query":"never"})).is_err());
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}


#[test]
fn access_round_trip() -> Result<()> {
    let path=env::temp_dir().join(format!("pod-gh-grants-{}",uid()));
    let db=Store::open(&path)?;
    let b=db.call("bot.save",&json!({"name":"Tsubaki"}))?;
    let bot=b.s("bot");
    db.exec("INSERT INTO github_accounts(user_id,login,default_bot) VALUES('11','owner',?)",[bot])?;
    for id in ["12","13"] {
        db.exec("INSERT INTO github_routes(owner,bot,repo_id,repo,handle,created,since)
            VALUES('11',?1,?2,'org/r'||?2,'t','x','y')",params![bot,id])?;
    }
    let saved=json!({"id":1,"repoId":"12","handle":"t","autoRun":0,"autoPost":0,"enabled":1,"members":[]});
    let who=|id:usize|json!({"userId":id.to_string(),"login":format!("person{id}")});
    let add=|members: Vec<V>| {
        let p=json!({"bot":bot,"userId":"11","expectedRoute":saved,"addMembers":members});
        db.tx(true,||add_requesters(&db,&p,"12",&members))
    };
    add(vec![who(100)])?;
    let merged=add(vec![who(100),who(101)])?;
    assert_eq!(merged["members"],json!([who(100),who(101)]));
    assert!(add(vec![who(11)]).is_err());
    let undo=json!({"bot":bot,"userId":"11","expectedRoute":saved,"undo":true,"addMembers":[who(100)]});
    assert!(db.tx(true,||add_requesters(&db,&undo,"12",&[who(100)])).is_err());
    let mut delta=json!({"bot":bot,"userId":"11","repo":"org/r12","expectedRoute":saved,"members":[who(101),who(102)]});
    delta["expectedRoute"]["members"]=json!([who(101),who(109)]);
    let merged_delta=db.tx(true,||add_requesters(&db,&delta,"12",&[who(101),who(102)]))?;
    assert_eq!(merged_delta["members"],json!([who(100),who(101),who(102)]));
    delta["expectedRoute"]["members"]=json!([who(102)]);
    delta["members"]=json!([]);
    db.tx(true,||add_requesters(&db,&delta,"12",&[]))?;
    assert!(db.has("SELECT 1 FROM github_routes WHERE id=1 AND since='y' AND created='x'",[])?);

    // A partially fitting batch is refused as a whole.
    assert!(add((102..151).map(who).collect()).is_err());
    assert_eq!(requester_routes(&db,bot)?[0]["members"],merged["members"]);
    assert_eq!(add((102..150).map(who).collect())?["members"].as_array().unwrap().len(),50);
    assert!(add(vec![who(999)]).is_err());
    let mut second=json!({"bot":bot,"userId":"11","repo":"ORG/r13","expectedRoute":saved});
    second["expectedRoute"]["id"]=json!(2);
    second["expectedRoute"]["repoId"]=json!("13");
    check_members(&db,&second,"13",&[who(120)])?;
    assert!(check_members(&db,&second,"13",&[who(121),who(999)]).is_err());
    second["repo"]=json!("other/r13");
    check_members(&db,&second,"13",&[who(999)])?;
    let view=shared_state(&db,bot)?;
    assert_eq!(view["value"]["accounts"][0]["installations"],json!(["12","13"]));
    assert_eq!(view["value"]["installUrl"],"");
    for key in ["gh","current","routes","members","botMembers","localSignIn"] {assert!(view["value"].get(key).is_none());}
    let mut org=json!({"bot":bot,"source":"github","on":false,"userId":"11","organization":"ORG",
        "expectedRoutes":[{"route":1,"id":"12"}],"expectedPartial":false});
    assert!(db.call("connection.set",&org).is_err());
    org["expectedRoutes"]=json!([{"route":1,"id":"12"},{"route":2,"id":"13"}]);
    let mut remove=json!({"bot":bot,"userId":"11","id":"12","source":"github","on":false,
        "expectedRoute":1,"expectedPartial":true});
    for key in ["callerSessionId","teammate","agent","expectedRoot","expectedEnvironment","phone"] {
        let mut invalid=remove.clone();
        invalid[key]=json!("other");
        assert!(db.call("connection.set",&invalid).is_err());
    }
    assert!(call_local(&db,"bots.connection.set",remove.clone(),Some("invalid")).is_err());
    db.call("connection.set",&json!({"bot":bot,"source":"github","id":"13","on":false}))?;
    assert!(db.call("connection.set",&remove).is_err());
    assert_eq!(requester_routes(&db,bot)?[0]["members"].as_array().unwrap().len(),50);
    remove["expectedPartial"]=json!(false);
    db.call("connection.set",&remove)?;
    let revision=db.bot(bot)?["revision"].clone();
    db.call("connection.set",&remove)?;
    assert_eq!(db.bot(bot)?["revision"],revision);
    assert_eq!(settings(&db,bot)?,V::Null);
    assert!(accounts(&db)?[0]["defaultBotId"].is_null());
    assert!(add(vec![who(999)]).is_err());
    remove["on"]=json!(true);
    db.call("connection.set",&remove)?;
    let stale=json!({"bot":bot,"userId":"11","expectedRoute":saved,"expectedRevision":revision,
        "addMembers":[who(999)]});
    assert!(db.tx(true,||add_requesters(&db,&stale,"12",&[who(999)])).is_err());
    let reopened=Store::open(&path)?;
    let routes=requester_routes(&reopened,bot)?;
    assert_eq!(routes.len(),1);
    assert_eq!(routes[0]["members"],json!([]));
    assert_eq!(routes[0]["repoId"],"12");
    drop(reopened);
    db.call("connection.set",&json!({"bot":bot,"source":"github","id":"13","on":true}))?;
    db.call("connection.set",&org)?;
    assert!(requester_routes(&db,bot)?.is_empty());
    org["on"]=json!(true);
    db.call("connection.set",&org)?;
    assert_eq!(requester_routes(&db,bot)?.len(),2);
    let unlink=json!({"source":"github","workspaceId":"github.com","userId":"11"});
    assert!(db.call("bots.links.unlink",&json!({"source":"github","workspaceId":"other","userId":"11"})).is_err());
    assert_eq!(db.call("bots.links.list",&json!({}))?["links"][0]["userId"],"11");
    db.call("bots.links.unlink",&unlink)?;
    db.call("bots.links.unlink",&unlink)?;
    assert!(accounts(&db)?.is_empty());
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}

#[test]
fn confirmation_scope() -> Result<()> {
    let path=env::temp_dir().join(format!("pod-gh-confirm-{}",uid()));
    let db=Store::open(&path)?;
    let b=db.call("bot.save",&json!({"name":"Confirm"}))?;
    let bot=b.s("bot");
    let add=|id:&str| -> Result<()> {
        db.exec("INSERT OR IGNORE INTO github_accounts(user_id,login) VALUES('11','owner')",[])?;
        db.exec("INSERT INTO github_routes(owner,bot,repo_id,repo,handle,created,since)
            VALUES('11',?1,?2,'org/r'||?2,'t','x','y')",params![bot,id])?;
        db.exec("INSERT INTO github_inbox(route,origin,number,kind,author_id,author,url,body,created,marker)
            SELECT id,'c',1,'issue','11','owner','u','b',1,'marker'||id FROM github_routes WHERE repo_id=?",[id])?;
        Ok(())
    };
    add("12")?;
    let unlink=json!({"source":"github","workspaceId":"github.com","userId":"11","expectedBots":[bot],
        "connectionRevision":accounts(&db)?[0]["connectionRevision"]});
    db.call("bots.links.unlink",&unlink)?;
    db.call("bots.links.unlink",&unlink)?;
    add("12")?;
    assert!(db.call("bots.links.unlink",&unlink).is_err());
    let mut fresh=unlink.clone();
    fresh["connectionRevision"]=accounts(&db)?[0]["connectionRevision"].clone();
    add("13")?;
    assert!(db.call("bots.links.unlink",&fresh).is_err());
    let mut off=json!({"bot":bot,"id":"13","source":"github","on":false});
    db.call("connection.set",&off)?;
    assert!(db.call("bots.links.unlink",&fresh).is_err());
    let list=||db.call("bots.connectors.list",&json!({"bot":bot}));
    let mut remove=json!({"botId":bot,"userId":"11","route":3,"repoId":"13","disabledOnly":true});
    assert!(db.call("bots.github.remove",&remove).is_err());
    remove["disabledRevision"]=list()?["links"][1]["disabledRevision"].clone();
    let before=accounts(&db)?[0]["connectionRevision"].clone();
    off["on"]=json!(true);
    db.call("connection.set",&off)?;
    assert!(db.call("bots.github.remove",&remove).is_err());
    assert_eq!(db.one("SELECT count(*) AS n FROM github_inbox",[])?.n("n"),2);
    db.exec("INSERT INTO github_inbox(route,origin,number,kind,author_id,author,url,body,created,marker)
        VALUES(3,'new',1,'issue','11','owner','u','new message',2,'new')",[])?;
    off["on"]=json!(false);
    db.call("connection.set",&off)?;
    assert_ne!(before,accounts(&db)?[0]["connectionRevision"]);
    assert!(db.call("bots.github.remove",&remove).is_err());
    assert!(db.has("SELECT 1 FROM github_inbox WHERE route=3 AND marker='new'",[])?);
    assert_eq!(db.one("SELECT count(*) AS n FROM github_inbox",[])?.n("n"),3);
    remove["disabledRevision"]=list()?["links"][1]["disabledRevision"].clone();
    db.call("bots.github.remove",&remove)?;
    assert_eq!(db.one("SELECT count(*) AS n FROM github_inbox",[])?.n("n"),1);
    assert_eq!(db.one("SELECT route FROM github_inbox",[])?.n("route"),2);
    assert_eq!(requester_routes(&db,bot)?.len(),1);
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}

#[test]
fn exclusion_boundary() -> Result<()> {
    let path=env::temp_dir().join(format!("pod-gh-exclusions-{}",uid()));
    let db=Store::open(&path)?;
    let b=db.call("bot.save",&json!({"name":"Exclusions"}))?;
    let bot=b.s("bot");
    db.exec("INSERT INTO github_accounts(user_id,login) VALUES('11','owner')",[])?;
    db.exec("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<102)
        INSERT INTO github_routes(owner,bot,repo_id,repo,handle,created,since,enabled)
        SELECT '11',?,i,'org/r'||i,'t','x','y',i>99 FROM n",[bot])?;
    let count=|| -> Result<usize>{Ok(settings(&db,bot)?["removedInstallationIds"].as_array().unwrap().len())};
    assert_eq!(count()?,99);
    let toggle=|id:&str,on:bool|db.call("connection.set",&json!({"bot":bot,"id":id,"source":"github","on":on}));
    toggle("100",false)?;
    assert_eq!(count()?,100);
    assert!(toggle("101",false).is_err());
    db.call("connection.set",&json!({"bot":bot,"source":"github","on":false,"userId":"11","organization":"org",
        "expectedRoutes":[{"route":101,"id":"101"},{"route":102,"id":"102"}],"expectedPartial":false}))?;
    assert_eq!(settings(&db,bot)?,V::Null);
    db.exec("INSERT INTO github_routes(owner,bot,repo_id,repo,handle,created,since)
        VALUES('11',?,'103','other/r','t','x','y')",[bot])?;
    assert_eq!(count()?,100);
    assert_eq!(requester_routes(&db,bot)?.len(),1);
    toggle("1",true)?;
    assert_eq!(count()?,100);
    assert_eq!(requester_routes(&db,bot)?.len(),2);
    assert_eq!(db.one("SELECT count(*) AS n FROM github_routes",[])?.n("n"),103);
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}
