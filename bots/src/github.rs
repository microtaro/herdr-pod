//! Desktop owner operations. GitHub requests never enter the agent action
//! dispatcher. Authorization uses numeric GitHub IDs, not display names.
use super::*;
mod api;
mod delivery;
mod sync;
mod tasks;

const ROUTES: &str = "SELECT r.*, a.login, a.default_bot, b.name, b.paused, b.archived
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
    let removed = db
        .rows(
            "SELECT repo_id FROM github_routes WHERE bot=? AND enabled=0 ORDER BY id",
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
    db.rows("SELECT user_id AS userId,login,default_bot AS defaultBotId FROM github_accounts ORDER BY rowid",[])
}

fn signed_out() -> V {
    json!({"ok":false,"error":"signed_out"})
}

fn state(db: &Store, include_local: bool) -> Result<V> {
    // The desktop can manage saved routes even while gh is unavailable.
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
    if let Some(gh) = gh {
        state["value"]["gh"] = json!(gh);
    }
    Ok(state)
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
    let handle = p.s("handle").trim();
    ensure!(
        (1..=64).contains(&handle.len())
            && handle
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || b"-_".contains(&x)),
        "呼び名には英数字、-、_ を使ってください"
    );
    let mut members = vec![];
    if let Some(people) = p["members"].as_array() {
        ensure!(people.len() <= 20, "一度に指定できる依頼者は20人までです");
        for who in people {
            let u = api::user(Some(who.s("login")))?;
            ensure!(
                who["userId"] == u["userId"],
                "依頼者のアカウントが変わりました"
            );
            if u["userId"] != owner && !members.contains(&u) {
                members.push(u)
            }
        }
    }
    ensure!(
        !p.yes("autoPost") || p.yes("autoRun"),
        "自動返信には自動実行を指定してください"
    );
    let since = response::iso(now())?;
    db.tx(true,||{
        db.exec("INSERT INTO github_accounts(user_id,login) VALUES(?,?)
             ON CONFLICT(user_id) DO UPDATE SET login=excluded.login",params![owner,login["login"]])?;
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

fn change(db: &Store, op: &str, p: &V) -> Result<V> {
    if op == "setDefaultBot" {
        let bot = p
            .get("botId")
            .or_else(|| p.get("bot"))
            .context("ボットか解除を指定してください")?;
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
            ensure!(
                db.exec(
                    "DELETE FROM github_accounts WHERE user_id=?",
                    params![owner]
                )? == 1,
                "未接続のアカウントです"
            );
        }
        "remove" => {
            db.tx(true, || {
                ensure!(
                    db.exec(
                        "DELETE FROM github_routes WHERE id=? AND owner=? AND (?3 IS NULL OR bot=?3)",
                        params![p["route"], owner, p["bot"]]
                    )? == 1,
                    "接続が見つかりません"
                );
                db.exec(
                    "UPDATE github_accounts SET default_bot=NULL WHERE user_id=?1
                     AND NOT EXISTS (SELECT 1 FROM github_routes WHERE owner=?1 AND bot=github_accounts.default_bot)",
                    params![owner],
                )?;
                Ok(())
            })?;
        }
        "setDefaultBot" => {
            let bot = &p["bot"];
            ensure!(
                bot.is_null()
                    || db.has(
                        "SELECT 1 FROM github_routes WHERE owner=? AND bot=?",
                        params![owner, bot]
                    )?,
                "接続済みのボットを選んでください"
            );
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
    // Account removal by stored id and local history work even when gh is disabled.
    let local = matches!(op, "inbox" | "dismiss")
        || (matches!(op, "remove" | "unlink" | "setDefaultBot") && p["userId"].is_string());
    if !local {
        ensure!(db.features()?.github, "この実行先の GitHub 連携はオフです");
    }
    match op {
        "state" => return state(db, p.yes("includeLocal")),
        "users" => {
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
    let out = match op {
        "link" => link(db, p),
        "setDefaultBot" | "unlink" | "remove" => change(db, op, p),
        "dispatch" => delivery::dispatch(db, p.n("id")),
        "dismiss" => delivery::dismiss(db, p.n("id")),
        "send" => tasks::send(db, p),
        "reply" => delivery::reply(db, p, false),
        _ => bail!("不明な GitHub 操作です"),
    };
    db.signal()?;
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
pub fn connection(db: &Store, p: &V) -> Result<V> {
    ensure!(
        p["source"] == "github" && p["on"].is_boolean(),
        "GitHub の登録先を選んでください"
    );
    let bot = p.field("bot", 128)?;
    let id = p.field("id", 128)?;
    ensure!(
        db.has(
            "SELECT 1 FROM github_routes WHERE bot=? AND repo_id=?",
            params![bot, id]
        )?,
        "接続先がありません"
    );
    let enabled = p.yes("on");
    if enabled {
        ensure!(db.features()?.github, "GitHub 連携はオフです");
    }
    if db.exec("UPDATE github_routes SET enabled=?,members='[]',next_check=0 WHERE bot=? AND repo_id=? AND enabled<>?1",params![enabled,bot,id])?>0{
        let last=!db.has("SELECT 1 FROM github_routes WHERE bot=? AND enabled=1",[bot])?;
        let mut prefs:V=serde_json::from_str(db.bot(bot)?.s("preferences"))?;
        if let Some(rows)=prefs["members"].as_array_mut(){
            rows.retain(|m|m["source"]!="github" || (!last&&m["workspaceId"]!=id));
        }
        db.exec("UPDATE bots SET preferences=?,revision=revision+1 WHERE id=?",params![prefs,bot])?;
    }
    Ok(json!({"bot":catalog::record(db,&p["bot"])?}))
}
