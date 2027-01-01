//! Local catalog for managed worktrees. Project settings, terminal handles,
//! transcripts and environment values never belong to the listing.
use super::*;
use std::collections::BTreeMap;

mod checkout;
mod cleanup;
mod recent;

const CREATE: &str = "worktree create --name <branch> (--project <id|name> [--member <id|name>]... | --repo <id|name>) [--bot <id|name>]";
const SWITCH: &str = "既存の作業場所では worker-start --worktree <workerSelector>、会話を開くには bot chats open <chatId> を使ってください";

fn parse(args: &[String]) -> Result<V> {
    let verb = match (
        args.first().map(String::as_str),
        args.get(1).map(String::as_str),
    ) {
        (Some("repo"), Some("list")) => "repos",
        (Some("worktree"), Some("ps")) => "ps",
        (Some("worktree"), Some("list")) => "list",
        (Some("worktree"), Some("activate")) => "activate",
        (Some("worktree"), Some("rm")) => "rm",
        (Some("workspace"), Some("cleanup")) => match args.get(2).map(String::as_str) {
            Some("preview") => "preview",
            Some("report") => "report",
            _ => bail!(
                "workspace cleanup preview または report を指定してください。自動削除は行いません"
            ),
        },
        (Some("worktree"), Some("create")) => "create",
        _ => bail!(
            "repo list、worktree list / ps / activate / rm、{CREATE} に対応しています。{SWITCH}"
        ),
    };
    let mut flags = json!({"verb":verb,"members":[]});
    let offset = if matches!(verb, "preview" | "report") {
        3
    } else {
        2
    };
    let mut rest = args[offset..].iter();
    while let Some(arg) = rest.next() {
        let raw = arg
            .strip_prefix("--")
            .context("オプションを確認してください")?;
        let (key, inline) = raw
            .split_once('=')
            .map_or((raw, None), |(k, v)| (k, Some(v)));
        ensure!(
            verb != "create" || key != "run-hooks",
            "直接作成では --run-hooks を使えません。初期化は承認済みの worker-start --setup run、表示依頼は --activate を使ってください"
        );
        ensure!(
            matches!(key, "environment" | "json")
                || verb == "ps" && matches!(key, "since" | "limit")
                || verb == "list" && matches!(key, "repo" | "limit")
                || verb == "activate" && matches!(key, "worktree" | "chat")
                || verb == "preview" && key == "worktree"
                || verb == "rm" && matches!(key, "worktree" | "confirm")
                || verb == "create"
                    && matches!(
                        key,
                        "name"
                            | "project"
                            | "member"
                            | "repo"
                            | "bot"
                            | "host"
                            | "branch"
                            | "base-branch"
                            | "setup"
                            | "activate"
                            | "retry-request"
                    ),
            "未対応の指定です　--{key}。{SWITCH}"
        );
        ensure!(flags[key].is_null(), "--{key} が重複しています");
        if matches!(key, "json" | "activate") {
            ensure!(inline.is_none(), "--{key} に値は不要です");
            flags[key] = json!(true);
            continue;
        }
        let value = inline
            .or_else(|| rest.next().map(String::as_str))
            .filter(|s| !s.starts_with("--") && !s.trim().is_empty())
            .with_context(|| format!("--{key} に値が必要です"))?;
        match key {
            "environment" if matches!(verb, "list" | "ps") => {
                text(value, 256)?;
            }
            "environment" | "host" => ensure!(
                value == "local",
                "このコマンドでは local だけを指定できます"
            ),
            "member" => {
                flags["members"].as_array_mut().unwrap().push(json!(value));
                continue;
            }
            "limit" => {
                ensure!(
                    value.bytes().all(|c| c.is_ascii_digit())
                        && value.parse::<usize>().is_ok_and(|v| v > 0),
                    "--limit に正の整数を指定してください"
                );
            }
            _ => {}
        }
        flags[key] = json!(value);
    }
    if verb == "create" {
        if let Some(id) = flags["retry-request"].as_str() {
            ensure!(
                id.len() == 36
                    && Uuid::parse_str(id)
                        .is_ok_and(|uuid| uuid.to_string().eq_ignore_ascii_case(id)),
                "--retry-request は最初の依頼で発行された UUID を指定してください"
            );
        }
        ensure!(
            flags["setup"].is_null() || matches!(flags.s("setup"), "skip" | "inherit"),
            "直接作成では初期化を実行できません。--setup skip で作成するか、承認済みの worker-start --setup run を使ってください"
        );
        ensure!(
            flags["setup"] != "inherit" || flags["bot"].is_string(),
            "初期化の設定を確認するには --bot を指定してください"
        );
        ensure!(
            !flags.yes("activate") || flags["bot"].is_string(),
            "作成した作業場所を表示するには --bot も指定してください"
        );
    }
    Ok(flags)
}

fn age(value: &str) -> Result<i64> {
    let error = "--since には 30m、12h、7d、2w のように期間を指定してください";
    let value = value.trim();
    let unit = match value.as_bytes().last() {
        Some(b'm') => 60_000,
        Some(b'h') => 3_600_000,
        Some(b'd') => 86_400_000,
        Some(b'w') => 604_800_000,
        _ => bail!(error),
    };
    let digits = &value[..value.len() - 1];
    ensure!(digits.bytes().all(|b| b.is_ascii_digit()), error);
    digits
        .parse::<i64>()
        .context(error)?
        .checked_mul(unit)
        .context(error)
}

fn assignment(db: &Store, actor: &V) -> Result<Option<V>> {
    let bot = db.bot(actor.s("bot"))?;
    let Some(root) = projects::chat_project(db, &bot, actor)? else {
        return Ok(None);
    };
    let mut project = projects::get(db, &root)?;
    if root != bot.s("project")
        || project["id"] != bot["project_id"]
        || project["id"].is_null() && projects::removed(db, &root)?
    {
        return Ok(None);
    }
    // A task chat only owns the selection saved with that checkout.
    if let Some(task) = db
        .rows(
            "SELECT members FROM task_folders WHERE path=?",
            [actor.s("cwd")],
        )?
        .pop()
    {
        let mut members: Vec<V> = serde_json::from_str(task.s("members"))?;
        for m in &mut members {
            if !m.yes("originalPath") {
                m["path"] = json!(Path::new(actor.s("cwd")).join(m.s("name")));
            }
        }
        project["members"] = json!(members);
    }
    Ok(Some(project))
}

fn repo_id(m: &V) -> &V {
    m.get("id").filter(|v| v.is_string()).unwrap_or(&m["path"])
}

// Reassigning a Bot by path can put a removed project back in project.list
// as an implicit entry. Only a new registration restores that location.
fn current_projects(db: &Store, entries: V) -> Result<Vec<V>> {
    let V::Array(projects) = entries else {
        bail!("プロジェクト一覧を確認してください");
    };
    let mut current = vec![];
    for p in projects {
        if p["id"].is_null() && projects::removed(db, p.s("root"))? {
            continue;
        }
        current.push(p);
    }
    Ok(current)
}

fn repos(projects: &[V]) -> V {
    let mut rows = vec![];
    for p in projects {
        for m in p["members"].as_array().into_iter().flatten() {
            rows.push(
                json!({"id":repo_id(m),"displayName":m["name"],"path":m["path"],
                "projectId":p["id"],"project":p["name"],"git":m["git"],"hiddenAt":p["hiddenAt"],
                "workerSelector":format!("id:{}",m.s("path"))}),
            );
        }
    }
    json!({"repos":rows})
}

// Orca worktree-ps-recent.ts and worktree-ps-format.ts. A pending
// agent takes precedence over an old timestamp.
fn active_time(row: &V) -> i64 {
    row["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| a.n("updatedAt"))
        .fold(row.n("lastActivityAt").max(row.n("lastOutputAt")), i64::max)
}

fn recent(row: &V, after: i64) -> bool {
    let busy = match row["agents"].as_array() {
        Some(agents) if !agents.is_empty() => agents.iter().any(|a| a["state"] != "done"),
        _ => matches!(row.s("status"), "working" | "permission"),
    };
    let time = active_time(row);
    !row.yes("isArchived")
        && (time >= after || busy || row["lastActivityAt"].is_null() && time == 0)
}

fn page(rows: Vec<V>, flags: &V, time: i64) -> Result<V> {
    page_with_ceiling(rows, flags, time, 2000)
}

fn page_with_ceiling(mut rows: Vec<V>, flags: &V, time: i64, ceiling: usize) -> Result<V> {
    let mut truncated = false;
    rows.sort_by_key(|r| std::cmp::Reverse(active_time(r)));
    if let Some(value) = flags["since"].as_str() {
        let after = time.saturating_sub(age(value)?);
        truncated = rows.len() > ceiling;
        rows.truncate(ceiling);
        rows.retain(|r| recent(r, after));
        // A recent row can be rediscovered by ID on its origin host.
        // Do not publish a selector until that host lists it directly.
        for row in &mut rows {
            for key in ["workerSelector", "address"] {
                row.as_object_mut().unwrap().remove(key);
                for agent in row
                    .get_mut("agents")
                    .and_then(V::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    agent.as_object_mut().unwrap().remove(key);
                }
            }
        }
    } else {
        for row in &mut rows {
            row["address"] = json!(format!("id:{}", row.s("worktreeId")));
        }
    }
    let total = rows.len();
    if let Some(limit) = flags["limit"].as_str() {
        rows.truncate(limit.parse()?);
    }
    Ok(json!({"worktrees":rows,"totalCount":total,"truncated":truncated||rows.len()<total}))
}

fn ps(db: &Store, actor: Option<&V>, flags: &V) -> Result<V> {
    let mut places = BTreeMap::new();
    let bot = actor.map(|c| db.bot(c.s("bot"))).transpose()?;
    let caller = actor.unwrap_or(&V::Null);
    // A task chat is scoped to its own checkout. The Bot's home can also
    // select its assigned project even before a chat has opened there.
    if let Some(b) = &bot
        && (caller["cwd"] == b["home"] || caller["cwd"] == b["project"])
    {
        let p = projects::get(db, b.s("project"))?;
        places.insert(
            b.s("project").to_owned(),
            json!({
                "worktreeId":b["project"],"path":b["project"],"displayName":p["name"],
                "isMainWorktree":true,"projectId":p["id"],"botId":b["id"],
                "workerSelector":format!("id:{}",b.s("project")),"agents":[],"status":"unknown"
            }),
        );
    }
    if actor.is_none() {
        for p in db.rows("SELECT root,json_extract(data,'$.name') AS name,json_extract(data,'$.id') AS id
            FROM pod_projects UNION ALL SELECT DISTINCT project,NULL,NULL FROM bots
            WHERE project<>'' AND id NOT LIKE 'project:%' AND NOT EXISTS(SELECT 1 FROM pod_projects WHERE root=project)
            AND NOT EXISTS(SELECT 1 FROM settings WHERE name='project.removed/'||project)",[])? {
            places.insert(p.s("root").to_owned(),json!({
                "worktreeId":p["root"],"path":p["root"],"displayName":p["name"],
                "isMainWorktree":true,"projectId":p["id"],"agents":[],"status":"unknown"
            }));
        }
        // Include task folders that have no chat yet. Ignore stale registrations.
        for t in db.rows("SELECT f.id,f.path,f.branch,f.created,json_extract(p.data,'$.id') AS projectId
            FROM task_folders f LEFT JOIN pod_projects p ON f.root=p.root
            WHERE json_extract(f.members,'$[0].projectId') IS json_extract(p.data,'$.id')
            AND (p.root IS NOT NULL OR NOT EXISTS(SELECT 1 FROM settings WHERE name='project.removed/'||f.root))",[])?{
            places.insert(t.s("path").to_owned(),json!({"worktreeId":t["id"],"path":t["path"],"projectId":t["projectId"],
                "branch":t["branch"],"displayName":t["branch"],"status":"idle","agents":[],"lastActivityAt":t["created"]}));
        }
    }
    let chats = db.rows(
        "SELECT c.id,c.bot,c.cwd,c.kind,c.agent,c.parent,c.item,
        max(c.created,coalesce((SELECT max(created) FROM messages WHERE chat=c.id),0)) AS activity,
        EXISTS(SELECT 1 FROM messages WHERE chat=c.id AND delivery='running') AS busy,
        EXISTS(SELECT 1 FROM approvals WHERE chat=c.id AND state='open') AS blocked,
        coalesce(f.branch, (SELECT d.branch FROM dispatches d WHERE d.worker=c.id AND d.worktree=c.cwd AND d.branch<>'' ORDER BY d.id LIMIT 1)) AS branch,
        f.id AS task
        FROM chats c JOIN bots b ON c.bot=b.id LEFT JOIN task_folders f ON f.path=c.cwd
        WHERE c.kind IN ('chat','worker','home') AND c.room IS NULL AND c.closed=0 AND b.archived=0
        AND c.cwd<>b.home AND c.cwd<>''
        AND (?1 IS NULL OR (c.bot=?1 AND (c.id=?2 OR c.parent=?2 AND c.kind='worker'
            OR EXISTS(SELECT 1 FROM workspaces w WHERE w.chat=c.id AND ?3='home'))))
        ORDER BY activity DESC,c.id",
        params![caller["bot"], caller["id"], caller["kind"]],
    )?;
    for c in chats {
        if let Some(bot) = &bot {
            let bound = if c["kind"] == "worker" {
                projects::worker_project(db, bot, &c)?
            } else {
                projects::chat_project(db, bot, &c)?
            };
            if bound.as_deref() != Some(bot.s("project")) {
                continue;
            }
        } else if c["task"].is_string() && !places.contains_key(c.s("cwd")) {
            continue;
        }
        let path = c.s("cwd");
        if c["kind"] == "worker" && workers::gone(db, path) {
            continue;
        }
        let place = places.entry(path.to_owned()).or_insert_with(|| {
            json!({
            "worktreeId":c["task"].as_str().unwrap_or(c.s("id")),"path":path,"displayName":Path::new(path).file_name().and_then(|s|s.to_str()),
            "branch":c["branch"],"status":"idle","agents":[]})
        });
        if place["agents"].as_array().unwrap().is_empty() {
            place["workerSelector"] = json!(format!("id:{}", c.s("id")));
            place["botId"] = c["bot"].clone();
            place["status"] = json!("idle");
        }
        if c["kind"] != "worker" && place["chatId"].is_null() {
            place["chatId"] = c["id"].clone();
        }
        place["lastActivityAt"] = json!(place.n("lastActivityAt").max(c.n("activity")));
        let state = if c.yes("blocked") {
            place["status"] = json!("permission");
            "blocked"
        } else if c.yes("busy") {
            if place["status"] != "permission" {
                place["status"] = json!("working")
            };
            "working"
        } else {
            "done"
        };
        place["agents"].as_array_mut().unwrap().push(
            json!({"botId":c["bot"],"chatId":c["id"],"kind":c["kind"],"workerSelector":format!("id:{}",c.s("id")),
            "agentType":c["agent"],"state":state,"updatedAt":c["activity"]}),
        );
    }
    let mut rows: Vec<_> = places.into_values().collect();
    if let Some(key) = flags["repo"].as_str() {
        let projects = if let Some(c) = actor {
            assignment(db, c)?.into_iter().collect()
        } else {
            current_projects(db, projects::list(db)?)?
        };
        let matches = projects
            .iter()
            .flat_map(|p| p["members"].as_array().into_iter().flatten())
            .filter(|m| matches_id(repo_id(m), &m["name"], key))
            .collect::<Vec<_>>();
        ensure!(
            matches.len() == 1,
            "repo list でリポジトリの ID を確認してください"
        );
        let repo = matches[0];
        let paths=db.rows("SELECT f.path FROM task_folders f,json_each(f.members) m
            WHERE json_extract(m.value,'$.path')=?1 AND json_extract(m.value,'$.id') IS ?2
            UNION SELECT worktree AS path FROM dispatches WHERE json_extract(start_facts,'$.helperRepository')=?1",
            params![repo["path"],repo["id"]])?;
        rows.retain(|r| r["path"] == repo["path"] || paths.iter().any(|m| m["path"] == r["path"]));
    }
    page(rows, flags, now())
}

fn matches_id(id: &V, name: &V, selector: &str) -> bool {
    if let Some(id_key) = selector.strip_prefix("id:") {
        return id == id_key;
    }
    if let Some(key) = selector.strip_prefix("name:") {
        return name == key;
    }
    name == selector || id == selector
}

fn create(db: &Store, flags: &V) -> Result<V> {
    create_with(db, flags, |id| {
        // Publish the recovery key separately, before Git changes anything.
        // Losing the JSON reply must not require a fresh creation attempt.
        writeln!(
            io::stderr().lock(),
            "応答が届かなければ、元のコマンドに --retry-request {id} を付けて再実行してください"
        )?;
        Ok(())
    })
}

fn create_with(db: &Store, flags: &V, announce: impl FnOnce(&str) -> Result<()>) -> Result<V> {
    let name = flags.field("name", 180).context(CREATE)?;
    let by_project = flags["project"].is_string();
    let wanted = flags["members"].as_array().unwrap();
    ensure!(
        by_project != flags["repo"].is_string()
            && (by_project || wanted.is_empty() && flags["host"].is_null()),
        CREATE
    );
    let projects = current_projects(db, db.call("project.list", &json!({}))?)?;
    let mut selected = vec![];
    let mut candidates = vec![];
    for p in &projects {
        if by_project {
            if matches_id(&p["id"], &p["name"], flags.s("project")) {
                candidates.push(p);
            }
        } else {
            for m in p["members"].as_array().unwrap() {
                if matches_id(repo_id(m), &m["name"], flags.s("repo")) {
                    candidates.push(p);
                    selected.push(m);
                }
            }
        }
    }
    ensure!(
        candidates.len() == 1,
        "候補が一意に決まりません。repo list --json の ID を指定してください"
    );
    let p = candidates[0];
    for value in wanted {
        let matches = p["members"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| matches_id(repo_id(m), &m["name"], value.as_str().unwrap()))
            .collect::<Vec<_>>();
        ensure!(
            matches.len() == 1,
            "--member の ID または名前を確認してください"
        );
        selected.push(matches[0]);
    }
    let branch = flags["branch"].as_str().unwrap_or(name);
    let mut input = json!({"root":p["root"],"revision":p["revision"],"branch":branch,"baseBranch":flags["base-branch"]});
    if p["id"].is_string() {
        input["expectedProject"] = p["id"].clone();
    }
    if let Some(bot) = flags["bot"].as_str() {
        input["bot"] = profile_cli::resolve_bot(db, bot)?;
    }
    if !selected.is_empty() || flags["base-branch"].is_string() {
        if selected.is_empty() {
            selected.extend(p["members"].as_array().unwrap());
        }
        input["members"] = json!(
            selected
                .iter()
                .map(|m| json!({"path":m["path"],"id":m["id"],"baseBranch":flags["base-branch"]}))
                .collect::<Vec<_>>()
        );
    }
    if flags["setup"] == "inherit" {
        let targets = input["members"]
            .as_array()
            .or_else(|| p["members"].as_array())
            .context(CREATE)?;
        ensure!(
            targets.len() == 1
                && targets[0]["path"] == p["root"]
                && p["members"][0]["git"] != false
                && Path::new(p.s("root")).join(".git").exists()
                && db.bot(input.s("bot"))?["project"] == p["root"],
            "--setup inherit は担当プロジェクトの先頭の Git リポジトリを1件だけ指定してください"
        );
    }
    let fingerprint = hash(&json!([&input, name, flags["activate"], flags["setup"]]).to_string());
    // Serialize the receipt and the create across local CLI processes.
    // A concurrent retry joins the original request, and cannot create on
    // a missing receipt, even if the creator died after the Git operation.
    let _guard = runtime::lock(db, "worktree-create")?;
    if let Some(id) = flags["retry-request"].as_str() {
        let prior = db
            .rows(
                "SELECT value FROM settings WHERE name='worktree.created/'||?",
                [id],
            )?
            .pop()
            .context(
                "retry_not_replayable: 作成結果を確認できません。worktree ps で再確認してください",
            )?;
        let saved: V = serde_json::from_str(prior.s("value"))?;
        let result = replay(&saved, &fingerprint, now())?;
        let row = &result["worktree"];
        ensure!(
            db.has(
                "SELECT 1 FROM task_folders WHERE id=? AND path=? AND branch=?",
                params![row["worktreeId"], row["path"], row["branch"]]
            )? && Path::new(row.s("path")).is_dir(),
            "retry_not_replayable: 作業先を確認できません"
        );
        return Ok(result);
    }
    let request = Uuid::new_v4().to_string();
    announce(&request)?;
    let task = db.call("project.task", &input)?;
    let mut row = json!({"worktreeId":task["id"],"branch":task["branch"],"path":task["path"],"projectId":task["projectId"]});
    if let Some(chat) = task["chat"].as_str() {
        row["chatId"] = json!(chat);
        row["workerSelector"] = json!(format!("id:{chat}"));
    }
    row["address"] = json!(format!("id:{}", task.s("id")));
    let mut result = json!({"worktree":row,"warnings":task["warnings"],"requestId":request});
    let decision = if flags["setup"] == "inherit" {
        inherited_setup(db,&task).unwrap_or_else(|err|json!({"requested":"inherit","decision":null,
            "effective":"skip","state":"skipped","warning":format!("作成済み。初期化の設定を確認できませんでした。{err:#}")}))
    } else {
        json!({"requested":flags["setup"],"decision":"skip","effective":"skip","state":"skipped"})
    };
    if let Some(warning) = decision["warning"].as_str() {
        result["warnings"]
            .as_array_mut()
            .unwrap()
            .push(json!(warning));
    }
    result["setup"] = decision;
    if flags.yes("activate") {
        let activation = activate(db, &json!({"worktree":row["address"],"chat":row["chatId"]}));
        result["hostWindow"] = match activation {
            Ok(response) => response["hostWindow"].clone(),
            Err(err) => {
                result["warnings"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(format!(
                        "作成済み。表示を依頼できませんでした。{err:#}"
                    )));
                json!("unavailable")
            }
        };
    }
    // A local reply can be replayed after success, never created on retry.
    let at = now();
    let saved = json!({"at":at,"fingerprint":fingerprint,"result":&result});
    if let Err(err)=db.tx(true,||{
        db.exec("DELETE FROM settings WHERE name GLOB 'worktree.created/*' AND json_extract(value,'$.at')<=?",[at-REPLAY_MS])?;
        db.exec("INSERT INTO settings(name,value) VALUES('worktree.created/'||?,?)",params![request,saved])?;
        Ok(())
    }) {
        result.as_object_mut().unwrap().remove("requestId");
        result["warnings"].as_array_mut().unwrap().push(json!(format!("作成済み。再試行の記録を保存できませんでした。{err:#}")));
    }
    Ok(result)
}

// A project.task chat starts in the parent of the actual Git checkout.
// Do not arm the next turn to run a script there. Ask the Worker planner
// about the actual checkout, then roll its scheduling write back.
fn inherited_setup(db: &Store, task: &V) -> Result<V> {
    let chat = task.field("chat", 128)?;
    let root = Path::new(task.field("path", 4096)?);
    let member = &task["members"][0];
    let checkout = root.join(member.field("name", 140)?);
    ensure!(
        member.yes("git")
            && checkout.parent() == Some(root)
            && checkout.resolved()? == checkout
            && checkout.join(".git").is_file(),
        "Git 作業先を確認してください"
    );
    let mut decision = db.tx(true, || {
        ensure!(
            db.chat(chat)?["cwd"] == task["path"],
            "会話の作業先が変わりました"
        );
        db.conn.execute_batch("SAVEPOINT setup_preview")?;
        let plan = setup::plan(db, chat, &checkout, &json!("inherit"), None)?;
        db.conn
            .execute_batch("ROLLBACK TO setup_preview; RELEASE setup_preview")?;
        Ok(plan)
    })?;
    decision["decision"] = decision["effective"].clone();
    if decision["decision"] == "run" {
        decision["effective"] = json!("skip");
        decision["state"] = json!("skipped");
        decision["warning"] = json!(
            "承認済みの初期化があります。直接作成では実行していません。初期化には Worker の専用作業場所を使ってください"
        );
    } else if decision.yes("setupTrustMismatch") {
        decision["warning"] = json!("未承認または内容が変わった初期化を省略しました");
    }
    Ok(decision)
}

const REPLAY_MS: i64 = 20 * 60_000;

fn replay(saved: &V, fingerprint: &str, time: i64) -> Result<V> {
    ensure!(
        saved["fingerprint"] == fingerprint
            && (0..REPLAY_MS).contains(&time.saturating_sub(saved.n("at")))
            && saved["result"]["worktree"]["worktreeId"].is_string(),
        "retry_not_replayable: 作成依頼が異なるか保存期間を過ぎています"
    );
    Ok(saved["result"].clone())
}

fn choice<'a>(catalog: &'a V, p: &V) -> Result<(&'a V, &'a V)> {
    let address = p.field("worktree", 4100)?;
    ensure!(
        address.starts_with("id:") && !matches!(address, "id:" | "id:active" | "id:current"),
        "worktree ps の address を指定してください。folder:、active、current は使えません"
    );
    let mut rows = catalog["worktrees"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["address"] == address);
    let row = rows.next().context("作業場所を再確認してください")?;
    ensure!(rows.next().is_none(), "作業場所が一意に決まりません");
    let mut agents = row["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| p["chat"].is_null() || a["chatId"] == p["chat"]);
    let chat = agents
        .next()
        .context("この場所の表示できる会話を確認してください")?;
    ensure!(
        agents.next().is_none(),
        "会話が複数あります。worktree ps --json の agents[].chatId を --chat で指定してください"
    );
    Ok((row, chat))
}

fn activate(db: &Store, p: &V) -> Result<V> {
    let catalog = db.tx(false, || ps(db, None, &V::Null))?;
    let (row, agent) = choice(&catalog, p)?;
    let id = agent.field("chatId", 128)?;
    let cwd = Path::new(row.s("path"));
    ensure!(
        cwd.is_dir() && cwd.resolved()? == cwd && db.chat(id)?["cwd"] == row["path"],
        "作業場所が変わりました"
    );
    if !db.has(
        "SELECT 1 FROM task_folders WHERE id=? AND path=?",
        params![row["worktreeId"], row["path"]],
    )? {
        ensure!(
            cwd.join(".git").exists(),
            "通常のフォルダーはサイドバーから開いてください"
        );
    }
    let mut response = crate::place_navigation::request(db, id)?;
    response["worktreeId"] = row["worktreeId"].clone();
    response["chatId"] = agent["chatId"].clone();
    Ok(response)
}

fn format_text(result: &V) -> String {
    if let Some(repos) = result["repos"].as_array() {
        if repos.is_empty() {
            return "No repos found.".into();
        }
        return repos
            .iter()
            .map(|r| {
                format!(
                    "{}  {}  {}{}",
                    r.s("id"),
                    r.s("displayName"),
                    r.s("path"),
                    if r["hiddenAt"].is_number() {
                        "  (hidden)"
                    } else {
                        ""
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    if result.yes("removed") {
        return format!(
            "作業場所 {} を削除しました。ブランチ {} は残っています",
            result.s("path"),
            result.s("branch")
        );
    }
    if let Some(reports) = result["reports"].as_array() {
        if reports.is_empty() {
            return "削除記録はありません".into();
        }
        return reports
            .iter()
            .map(format_text)
            .collect::<Vec<_>>()
            .join("\n");
    }
    let window = match result.s("hostWindow") {
        "requested" => Some("アプリに表示を依頼しました。表示結果は未確認です"),
        "none" => Some("表示先のウィンドウがありません"),
        "unavailable" => Some("表示先のウィンドウに接続できませんでした"),
        _ => None,
    };
    if result["worktreeId"].is_string() {
        return format!(
            "{}  {}",
            result.s("worktreeId"),
            window.unwrap_or("表示結果は未確認です")
        );
    }
    let rows = result["worktrees"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(&result["worktree"]));
    let mut lines = vec![];
    if let Some(omitted) = result["hostScope"]["omittedHostIds"].as_array()
        && !omitted.is_empty()
    {
        lines.push(format!("一覧を取得できなかった実行先 {}", json!(omitted)));
    }
    if rows.is_empty() {
        lines.push("取得した一覧に作業場所はありません".into());
    }
    for row in rows {
        let mut line = format!(
            "{}  {}  {}  {}",
            row.s("worktreeId"),
            row.s("branch"),
            row.s("path"),
            row.s("status")
        );
        if let Some(host) = row["hostId"].as_str() {
            line.push_str(&format!("  host={host}"));
        }
        if let Some(address) = row["address"].as_str() {
            line.push_str(&format!("  address={address}"));
        }
        if let Some(blockers) = row["blockers"].as_array() {
            if let Some(key) = row["confirm"].as_str() {
                line.push_str(&format!("  confirm={key}"));
            } else {
                line.push_str(&format!("  保護中 {}", json!(blockers)));
            }
            line.push_str(&format!(
                "  Task {} Dispatch {} Git {}",
                row["taskId"], row["dispatchId"], row["git"]
            ));
        }
        // Only a direct local listing offers follow-up operations here.
        if row["address"].is_string() && matches!(row.s("hostId"), "" | "local") {
            if let Some(selector) = row["workerSelector"].as_str() {
                line.push_str(&format!("  --worktree {selector}"));
            }
            if let Some(chat) = row["chatId"].as_str() {
                line.push_str(&format!("  bot chats open {chat}"));
            }
        }
        lines.push(line);
    }
    if let Some(request) = result["requestId"].as_str() {
        lines.push(format!("requestId={request}"));
    }
    if let Some(message) = window {
        lines.push(message.to_owned());
    }
    if result.yes("truncated") {
        lines.push("一覧は一部のみです".to_owned());
    }
    for warning in result["warnings"].as_array().into_iter().flatten() {
        lines.push(warning.to_string());
    }
    lines.join("\n")
}

pub(super) fn owner(db: &Store, op: &str, p: &V) -> Result<V> {
    store::offers::owner(p)?;
    rooms::verify_origin(db, p)?;
    ensure!(
        p["environment"].is_null() || p["environment"] == "local",
        "指定した実行先を確認してください"
    );
    match op {
        "worktree.ps" | "worktree.list" => {
            let mut flags = json!({});
            if let Some(limit) = p.get("limit") {
                let limit = limit
                    .as_u64()
                    .or_else(|| limit.as_str()?.parse().ok())
                    .filter(|n| *n > 0)
                    .context("--limit を確認してください")?;
                flags["limit"] = json!(limit.to_string());
            }
            if p.get("since").is_some() {
                ensure!(op == "worktree.ps", "--since は ps で指定してください");
                flags["since"] = json!(p.field("since", 64)?);
            }
            if p.get("repo").is_some() {
                ensure!(op == "worktree.list", "--repo は list で指定してください");
                flags["repo"] = json!(p.field("repo", 4100)?);
            }
            db.tx(false, || ps(db, None, &flags))
        }
        "worktree.activate" => activate(db, p),
        "workspace.cleanup.preview" => db.tx(false, || cleanup::preview(db, p)),
        "workspace.cleanup.report" => db.tx(false, || cleanup::report(db)),
        "worktree.rm" => {
            ensure!(
                p.as_object().is_some_and(|o| o.keys().all(|k| matches!(
                    k.as_str(),
                    "worktree"
                        | "confirm"
                        | "expectedRoot"
                        | "expectedEnvironment"
                        | "environment"
                        | "verb"
                        | "json"
                        | "members"
                ))),
                "指定した対象の通常削除だけに対応しています"
            );
            cleanup::remove(db, p)
        }
        _ => bail!("作業場所の操作を指定してください"),
    }
}

pub(super) fn run(db: &Store, args: &[String], claim: Option<&str>) -> Result<V> {
    ensure!(
        claim.is_some() || env::var_os(arguments::SESSION_ENV).is_none(),
        "会話を確認してください"
    );
    let flags = parse(args)?;
    let output = if claim.is_none() && matches!(flags.s("verb"), "list" | "ps") {
        recent::owner_list(db, &flags)?
    } else if !matches!(flags.s("verb"), "repos" | "list" | "ps") {
        ensure!(
            claim.is_none(),
            "作業場所の作成・表示切替・整理は所有者が行ってください"
        );
        match flags.s("verb") {
            "create" => create(db, &flags)?,
            "activate" => owner(db, "worktree.activate", &flags)?,
            "preview" => owner(db, "workspace.cleanup.preview", &flags)?,
            "report" => owner(db, "workspace.cleanup.report", &flags)?,
            "rm" => owner(db, "worktree.rm", &flags)?,
            _ => bail!("作業場所の操作を確認してください"),
        }
    } else {
        ensure!(
            flags["environment"].is_null() || flags["environment"] == "local",
            "別の実行先の確認は所有者が行ってください"
        );
        db.tx(false, || {
            let actor = claim
                .map(|token| profile_cli::work::read_caller(db, token))
                .transpose()?;
            if let Some(c) = &actor {
                let project = assignment(db, c)?;
                if flags["verb"] == "repos" {
                    return Ok(repos(project.as_slice()));
                }
                if project.is_none() {
                    return page(vec![], &flags, now());
                }
            } else if flags["verb"] == "repos" {
                return Ok(repos(&current_projects(db, projects::list(db)?)?));
            }
            ps(db, actor.as_ref(), &flags)
        })?
    };
    if flags.yes("json") {
        return Ok(output);
    }
    println!("{}", format_text(&output));
    Ok(V::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn since_uses_the_latest_agent_and_never_leaks_an_address() -> Result<()> {
        let rows = vec![
            json!({"worktreeId":"waiting","lastActivityAt":1,"workerSelector":"x",
                "agents":[{"updatedAt":3,"state":"waiting","workerSelector":"a","address":"a"}]}),
            json!({"worktreeId":"busy","lastActivityAt":4,"status":"working","agents":[{"state":"done"}]}),
            json!({"worktreeId":"new","lastActivityAt":1,"agents":[{"state":"done","updatedAt":60_002}]}),
            json!({"worktreeId":"output","lastOutputAt":2}),
            json!({"worktreeId":"archived","isArchived":true,"agents":[{"state":"working"}]}),
        ];
        let all = page(rows.clone(), &json!({}), 120_000)?;
        assert_eq!(all["worktrees"][0]["address"], "id:new");
        let recent = page(rows, &json!({"since":"1m"}), 120_000)?;
        assert_eq!(recent["totalCount"], 2);
        assert_eq!(recent["worktrees"][0]["worktreeId"], "new");
        assert_eq!(recent["worktrees"][1]["worktreeId"], "waiting");
        for key in ["workerSelector", "address"] {
            assert!(!recent.to_string().contains(key));
        }
        Ok(())
    }

    #[test]
    fn activation_requires_an_exact_address_and_unambiguous_chat() {
        let listing =
            json!({"worktrees":[{"address":"id:x","agents":[{"chatId":"a"},{"chatId":"b"}]}]});
        for key in [
            "active", "current", "folder:x", "name:x", "x", "id:y", "id:x",
        ] {
            assert!(choice(&listing, &json!({"worktree":key})).is_err());
        }
        let (_, chat) = choice(&listing, &json!({"worktree":"id:x","chat":"a"})).unwrap();
        assert_eq!(chat["chatId"], "a");
        assert!(choice(&listing, &json!({"worktree":"id:x","chat":"other"})).is_err());
        for bad in [
            "worktree rm --force",
            "worktree create --retry-request damaged-id",
            "worktree rm --delete-branch",
            "worktree create --setup run",
            "worktree create --setup inherit",
            "worktree create --run-hooks",
            "workspace cleanup run",
            "worktree list --since 7d",
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn retry_only_replays_a_matching_unexpired_result() {
        let saved = json!({"at":10,"fingerprint":"same","result":{"worktree":{"worktreeId":"x"}}});
        assert_eq!(
            replay(&saved, "same", 10 + REPLAY_MS - 1).unwrap(),
            saved["result"]
        );
        assert!(replay(&saved, "same", 10 + REPLAY_MS).is_err());
        assert!(replay(&saved, "other", 11).is_err());
    }

    #[test]
    fn local_flags_and_recent() {
        for s in [
            "worktree ps --since 1s",
            "worktree ps --limit 0",
            "worktree ps --limit 1 --limit 2",
            "worktree rm --environment remote",
            "worktree create --name test --activate",
            "repo list --bot other",
            "worktree delete",
        ] {
            assert!(
                parse(&args(s))
                    .and_then(|flags| page(vec![], &flags, 0))
                    .is_err(),
                "{s}"
            );
        }
        for (s, n) in [
            ("30m", 1_800_000),
            ("12h", 43_200_000),
            ("7d", 604_800_000),
            ("2w", 1_209_600_000),
        ] {
            assert_eq!(age(s).unwrap(), n);
        }
        let flags = parse(&args(
            "worktree ps --environment local --since=7d --limit 2 --json",
        ))
        .unwrap();
        let rows = vec![
            json!({"lastActivityAt":12}),
            json!({"lastActivityAt":10,"status":"working"}),
            json!({"lastActivityAt":11}),
            json!({"lastActivityAt":14,"isArchived":true}),
            json!({"lastActivityAt":13}),
            json!({}),
        ];
        let result = page(rows, &flags, 604_800_012).unwrap();
        assert_eq!(
            result,
            json!({"worktrees":[{"lastActivityAt":13},{"lastActivityAt":12}],"totalCount":4,"truncated":true})
        );
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn reassigned_path_needs_new_registration() -> Result<()> {
        let root = env::temp_dir().join(uid());
        let db = Store::open(&root)?;
        let folder = root.join("shared");
        fs::create_dir(&folder)?;
        let bot = db.call("bot.save", &json!({"name":"operator"}))?;
        let cli = |s: &str| run(&db, &args(s), None);
        let assign = |project: V| {
            db.call(
                "bot.controls",
                &json!({
                    "bot":bot["bot"],"revision":db.bot(bot.s("bot"))?["revision"],
                    "updates":{"projectId":project}
                }),
            )
        };
        assign(json!(folder))?;
        assert_eq!(cli("repo list --json")?["repos"][0]["path"], json!(folder));
        let registered = db.call("project.register", &json!({"root":folder}))?;
        assign(V::Null)?;
        db.call(
            "project.remove",
            &json!({"root":folder,"revision":1,
            "expectedProject":registered["project"]["id"]}),
        )?;
        assign(json!(folder))?;
        assert_eq!(projects::list(&db)?[0]["root"], json!(folder));
        assert_eq!(cli("repo list --json")?, json!({"repos":[]}));
        assert_eq!(cli("worktree ps --json")?["totalCount"], 0);
        for target in ["--repo shared", "--project shared"] {
            let err = cli(&format!("worktree create --name test {target} --json")).unwrap_err();
            assert!(err.to_string().contains("候補が一意に決まりません"));
        }
        assign(V::Null)?;
        let new = db.call("project.register", &json!({"root":folder}))?;
        assert_ne!(registered["project"]["id"], new["project"]["id"]);
        assert_eq!(
            cli("repo list --json")?["repos"][0]["projectId"],
            new["project"]["id"]
        );
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn local_checkout_and_authority() -> Result<()> {
        let root = env::temp_dir().join(uid());
        let db = Store::open(&root)?;
        let cli = |s: &str| run(&db, &args(s), None);
        assert_eq!(cli("repo list --json")?, json!({"repos":[]}));
        assert_eq!(cli("worktree ps --json")?["totalCount"], 0);
        for s in [
            "repo list",
            "worktree ps",
            "worktree create --name x --repo root",
        ] {
            assert!(run(&db, &args(s), Some("invalid.token")).is_err());
        }
        for n in ["alpha", "beta", "gamma"] {
            let dir = root.join(n);
            fs::create_dir(&dir)?;
            for a in [
                vec!["init", "-q", "-b", "main"],
                vec!["commit", "-q", "--allow-empty", "-m", "test"],
            ] {
                let result = Command::new("/usr/bin/git")
                    .env_clear()
                    .env("HOME", &root)
                    .env("PATH", "/usr/bin:/bin")
                    .current_dir(&dir)
                    .args([
                        "-c",
                        "core.hooksPath=/dev/null",
                        "-c",
                        "user.name=fixture",
                        "-c",
                        "user.email=test@example.invalid",
                    ])
                    .args(a)
                    .output()?;
                ensure!(
                    result.status.success(),
                    "{}",
                    String::from_utf8_lossy(&result.stderr)
                );
            }
        }
        let a = root.join("alpha");
        let bot = db.call("bot.save", &json!({"name":"operator","project":a}))?;
        let project=db.call("project.save",&json!({"root":a,"name":"group","revision":0,"members":[{"path":a},{"path":root.join("beta")},{"path":root.join("gamma")}]}))?;
        let listed = cli("repo list --json")?;
        let repo = &listed["repos"][0];
        assert_eq!(repo["id"], project["members"][0]["id"]);
        assert_eq!(
            workers::repo_path(
                &db,
                bot.s("bot"),
                a.to_str().unwrap(),
                repo.s("workerSelector")
            )?,
            a
        );
        for s in [
            "--repo alpha --project group",
            "--project group --member invalid",
            "--project group --member beta",
            "--project group --member alpha --member alpha",
            "--repo alpha --member alpha",
            "--project group --base-branch invalid",
        ] {
            assert!(
                cli(&format!("worktree create --name subject {s} --json")).is_err(),
                "{s}"
            );
        }
        assert!(!db.has("SELECT 1 FROM task_folders", [])?);
        let command = format!(
            "worktree create --name subject --host local --project {} --member alpha --member {} --bot operator --json",
            project.s("id"),
            project["members"][1].s("id")
        );
        let mut announced = String::new();
        let mut joining = None;
        let result = create_with(&db, &parse(&args(&command))?, |id| {
            assert!(!db.has("SELECT 1 FROM task_folders", [])?);
            announced = id.to_owned();
            let retry = args(&format!("{command} --retry-request {id}"));
            let other = root.clone();
            joining = Some(thread::spawn(move || {
                run(&Store::open(&other)?, &retry, None)
            }));
            Ok(())
        })?;
        assert_eq!(result["requestId"], announced);
        assert_eq!(joining.unwrap().join().unwrap()?, result);
        assert!(cli(&format!("{command} --retry-request {}", Uuid::new_v4())).is_err());
        assert!(
            cli(&format!(
                "{command} --retry-request {announced} --branch different"
            ))
            .is_err()
        );
        assert_eq!(
            db.one("SELECT count(*) AS n FROM task_folders", [])?.n("n"),
            1
        );
        let replay = cli(&format!(
            "worktree create --name subject --host local --project {} --member alpha --member {} --bot operator --retry-request {} --json",
            project.s("id"),
            project["members"][1].s("id"),
            result.s("requestId")
        ))?;
        assert_eq!(result, replay);
        let row = &result["worktree"];
        assert_eq!(cli("worktree list --repo beta --json")?["totalCount"], 1);
        assert_eq!(cli("worktree list --repo gamma --json")?["totalCount"], 0);
        let path = Path::new(row.s("path"));
        assert!(path.join("alpha/.git").is_file() && path.join("beta/.git").is_file());
        assert!(!path.join("gamma").exists());
        let actor = db.chat(row.s("chatId"))?;
        assert_eq!(
            workers::placement(
                &db,
                &actor,
                &V::Null,
                &json!({"worktree":row["workerSelector"]})
            )?
            .0,
            path
        );
        let selection = assignment(&db, &actor)?.unwrap();
        assert_eq!(repos(&[selection])["repos"].as_array().unwrap().len(), 2);
        assert!(cli("worktree create --name subject --repo alpha --json").is_err());
        let other = cli(&format!(
            "worktree create --name other --repo id:{} --json",
            repo.s("id")
        ))?;
        assert!(other["worktree"]["workerSelector"].is_null());
        db.add(actor.s("id"), "owner", "PRIVATE_BODY", true, &V::Null)?;
        let mine = ps(&db, Some(&actor), &json!({}))?;
        assert_eq!(mine["totalCount"], 1);
        assert_eq!(
            mine["worktrees"][0]["workerSelector"],
            row["workerSelector"]
        );
        assert!(!mine.to_string().contains("PRIVATE_BODY"));
        assert_eq!(cli("worktree ps --json")?["totalCount"], 3);
        let home = db.chat(bot.s("chat"))?;
        let main = ps(&db, Some(&home), &json!({}))?;
        assert_eq!(main["totalCount"], 1);
        assert_eq!(
            workers::placement(
                &db,
                &home,
                &V::Null,
                &json!({"worktree":main["worktrees"][0]["workerSelector"]})
            )?
            .0,
            a
        );
        let setup_args = json!({"bot":bot["bot"],"source":"local-only","script":"must-never-run","runByDefault":true});
        let review = setup::settings(&db, &setup_args)?;
        let mut approved = setup_args.clone();
        approved["confirm"] = review["confirm"].clone();
        setup::settings(&db, &approved)?;
        let created = cli(
            "worktree create --name inherited --repo alpha --bot operator --setup inherit --activate --json",
        )?;
        let setup = &created["setup"];
        assert_eq!(setup["decision"], "run");
        assert_eq!(setup["state"], "skipped");
        assert_eq!(setup["effective"], "skip");
        assert_eq!(created["hostWindow"], "none");
        assert!(!created.to_string().contains("must-never-run"));
        assert!(!db.has(
            "SELECT 1 FROM workspace_setup WHERE chat=?",
            params![created["worktree"]["chatId"]]
        )?);
        db.exec(
            "UPDATE settings SET value='stale' WHERE name='bot.project/'||?",
            params![bot["bot"]],
        )?;
        assert!(assignment(&db, &actor)?.is_none());
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
