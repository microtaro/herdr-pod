//! Local catalog for repo list / worktree ps. Project settings, terminal handles,
//! transcripts and environment values never belong to the listing.
use super::*;
use std::collections::BTreeMap;

const CREATE: &str = "worktree create --name <branch> (--project <id|name> [--member <id|name>]... | --repo <id|name>) [--bot <id|name>]";
const SWITCH: &str = "既存の作業場所では worker-start --worktree <workerSelector>、会話を開くには bot chats open <chatId> を使ってください";

fn parse(args: &[String]) -> Result<V> {
    let verb = match (
        args.first().map(String::as_str),
        args.get(1).map(String::as_str),
    ) {
        (Some("repo"), Some("list")) => "list",
        (Some("worktree"), Some("ps")) => "ps",
        (Some("worktree"), Some("create")) => "create",
        _ => bail!("repo list、worktree ps、{CREATE} に対応しています。{SWITCH}"),
    };
    let mut flags = json!({"verb":verb,"members":[]});
    let mut rest = args[2..].iter();
    while let Some(arg) = rest.next() {
        let raw = arg
            .strip_prefix("--")
            .context("オプションを確認してください")?;
        let (key, inline) = raw
            .split_once('=')
            .map_or((raw, None), |(k, v)| (k, Some(v)));
        ensure!(
            matches!(key, "environment" | "json")
                || verb == "ps" && matches!(key, "since" | "limit")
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
                    ),
            "未対応の指定です　--{key}。{SWITCH}"
        );
        ensure!(flags[key].is_null(), "--{key} が重複しています");
        if key == "json" {
            ensure!(inline.is_none(), "--json に値は不要です");
            flags[key] = json!(true);
            continue;
        }
        let value = inline
            .or_else(|| rest.next().map(String::as_str))
            .filter(|s| !s.starts_with("--") && !s.trim().is_empty())
            .with_context(|| format!("--{key} に値が必要です"))?;
        match key {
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

fn page(mut rows: Vec<V>, flags: &V, time: i64) -> Result<V> {
    let mut truncated = false;
    rows.sort_by_key(|r| std::cmp::Reverse(r.n("lastActivityAt")));
    if let Some(value) = flags["since"].as_str() {
        let after = time.saturating_sub(age(value)?);
        truncated = rows.len() > 2000;
        rows.truncate(2000);
        rows.retain(|r| {
            !r.yes("isArchived")
                && (r.n("lastActivityAt") >= after
                    || r["lastActivityAt"].is_null()
                    || matches!(r.s("status"), "working" | "permission"))
        });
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
        f.branch, f.id AS task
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
            json!({"botId":c["bot"],"chatId":c["id"],"workerSelector":format!("id:{}",c.s("id")),
            "agentType":c["agent"],"state":state,"updatedAt":c["activity"]}),
        );
    }
    page(places.into_values().collect(), flags, now())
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
    let task = db.call("project.task", &input)?;
    let mut row = json!({"worktreeId":task["id"],"branch":task["branch"],"path":task["path"],"projectId":task["projectId"]});
    if let Some(chat) = task["chat"].as_str() {
        row["chatId"] = json!(chat);
        row["workerSelector"] = json!(format!("id:{chat}"));
    }
    Ok(json!({"worktree":row,"warnings":task["warnings"]}))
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
    let rows = result["worktrees"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(&result["worktree"]));
    if rows.is_empty() {
        return "作業場所はありません".into();
    }
    let mut lines = vec![];
    for row in rows {
        let mut line = format!(
            "{}  {}  {}  {}",
            row.s("worktreeId"),
            row.s("branch"),
            row.s("path"),
            row.s("status")
        );
        if let Some(selector) = row["workerSelector"].as_str() {
            line.push_str(&format!("  --worktree {selector}"));
        }
        if let Some(chat) = row["chatId"].as_str() {
            line.push_str(&format!("  bot chats open {chat}"));
        }
        lines.push(line);
    }
    if result.yes("truncated") {
        lines.push("一覧は一部のみです".to_owned());
    }
    for warning in result["warnings"].as_array().into_iter().flatten() {
        lines.push(warning.to_string());
    }
    lines.join("\n")
}

pub(super) fn run(db: &Store, args: &[String], claim: Option<&str>) -> Result<V> {
    ensure!(
        claim.is_some() || env::var_os(arguments::SESSION_ENV).is_none(),
        "会話を確認してください"
    );
    let flags = parse(args)?;
    let output = if flags["verb"] == "create" {
        ensure!(claim.is_none(), "作業場所の作成は所有者が行ってください");
        create(db, &flags)?
    } else {
        db.tx(false, || {
            let actor = claim
                .map(|token| profile_cli::caller(db, token))
                .transpose()?;
            if let Some(c) = &actor {
                let project = assignment(db, c)?;
                if flags["verb"] == "list" {
                    return Ok(repos(project.as_slice()));
                }
                if project.is_none() {
                    return page(vec![], &flags, now());
                }
            } else if flags["verb"] == "list" {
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
    fn local_flags_and_recent() {
        for s in [
            "worktree ps --since 1s",
            "worktree ps --limit 0",
            "worktree ps --limit 1 --limit 2",
            "worktree ps --environment remote",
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
        let result = cli(&format!(
            "worktree create --name subject --host local --project {} --member alpha --member {} --bot operator --json",
            project.s("id"),
            project["members"][1].s("id")
        ))?;
        let row = &result["worktree"];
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
