//! Incremental reads. Commit the next cursor only after a complete read. A
//! duplicate page, a restart or overlapping clocks cannot deliver a comment twice.
use super::*;

pub(super) fn poll(db: &Store, id: i64, background: bool) -> Result<V> {
    let _lock = runtime::lock(db, "github")?;
    if background && !due(db)? {
        return Ok(json!({}));
    }
    let flags = db.features()?;
    ensure!(
        flags.github && flags.bots,
        "GitHub 連携または Bots がオフです"
    );
    let rows = db.rows(
        &format!("{ROUTES} WHERE r.enabled=1 AND (?1=0 OR r.id=?1) AND (?2=0 OR r.next_check<=?2) ORDER BY r.id"),
        params![id, if background { now() } else { 0 }],
    )?;
    ensure!(id == 0 || !rows.is_empty(), "接続が見つかりません");
    if rows.is_empty() {
        return Ok(json!({"received":0,"posted":0}));
    }
    let user = api::user(None);
    let mut received = 0;
    let mut posted = 0;
    let mut errors = vec![];
    let mut changed = false;
    for route in &rows {
        let result = (|| -> Result<()> {
            let u = user.as_ref().map_err(|e| anyhow!("{e}"))?;
            ensure!(
                u["userId"] == route["owner"],
                "@{} で gh にサインインしてください",
                route.s("login")
            );
            if route.yes("paused") || route.yes("archived") {
                return Ok(());
            }
            let path = api::check_repo(route)?;
            let cutoff = response::iso(now() - 3000)?;
            received += read(db, route, &path)?;
            // PR decoration is optional. A missing permission must not block mailbox delivery.
            let _ = refresh_work(db, route, &path);
            db.exec(
                "UPDATE github_routes SET since=max(since,?) WHERE id=?",
                params![cutoff, route["id"]],
            )?;
            if flags.automations {
                posted += delivery::auto_replies(db, route.n("id"))?;
            }
            Ok(())
        })();
        let error = result
            .err()
            .map(|e| cut(&e.to_string(), 400))
            .unwrap_or_default();
        changed |= route["error"] != error;
        let wait = if error.is_empty() {
            60_000
        } else {
            errors.push(format!("{} · {error}", route.s("repo")));
            300_000
        };
        db.exec(
            "UPDATE github_routes SET next_check=?,error=? WHERE id=?",
            params![now() + wait, error, route["id"]],
        )?;
    }
    if changed || received + posted > 0 || !errors.is_empty() {
        db.signal()?;
    }
    Ok(json!({"received":received,"posted":posted,"problems":errors}))
}

fn owned_pr(r: &V, pr: &V) -> Option<V> {
    if pr["state"] != "open"
        || api::id(&pr["user"]).ok()? != r.s("owner")
        || !pr["head"]["repo"]
            .s("full_name")
            .eq_ignore_ascii_case(r.s("repo"))
    {
        return None;
    }
    let n = pr["number"].as_i64()?;
    let url = format!("https://github.com/{}/pull/{n}", r.s("repo"));
    Some(
        json!({"number":n,"url":url,"title":pr["title"],"draft":pr["draft"],"branch":pr["head"]["ref"],"repo":r["repo"]}),
    )
}
fn refresh_work(db: &Store, r: &V, path: &str) -> Result<()> {
    let rows=db.rows("SELECT d.id,d.branch,d.repository FROM dispatches d JOIN chats c ON c.id=d.worker WHERE c.bot=? AND d.branch!='' AND d.repository IS NOT NULL ORDER BY d.id DESC LIMIT 100",[r.s("bot")])?;
    let mut repos = std::collections::HashMap::new();
    let mut matches = vec![];
    for row in rows {
        let known = repos
            .entry(row.s("repository").to_owned())
            .or_insert_with(|| {
                let Ok(url) = workers::git(
                    Path::new(row.s("repository")),
                    &["remote", "get-url", "origin"],
                ) else {
                    return false;
                };
                let short = url.trim_end_matches('/').trim_end_matches(".git");
                [
                    "https://github.com/",
                    "git@github.com:",
                    "ssh://git@github.com/",
                ]
                .iter()
                .any(|s| {
                    short
                        .strip_prefix(s)
                        .is_some_and(|p| p.eq_ignore_ascii_case(r.s("repo")))
                })
            });
        if *known {
            matches.push(row)
        }
    }
    if matches.is_empty() {
        return Ok(());
    }
    let mut prs = vec![];
    api::pages(&format!("{path}/pulls?state=open"), None, |pr| {
        if let Some(info) = owned_pr(r, pr) {
            prs.push(info)
        }
        Ok(())
    })?;
    db.tx(true, || {
        for m in matches {
            let pr = prs.iter().find(|pr| pr["branch"] == m["branch"]);
            db.exec(
                "UPDATE dispatches SET pull_request=? WHERE id=?",
                params![pr, m["id"]],
            )?;
        }
        Ok(())
    })
}
#[test]
fn project_cases_only_own_pr() {
    let route = json!({"owner":"42","repo":"org/example"});
    let mut pr = json!({"user":{"id":42},"state":"open","number":11,"draft":true,"head":{"repo":{"full_name":"org/example"},"ref":"branch"}});
    assert!(owned_pr(&route, &pr).unwrap().yes("draft"));
    pr["user"]["id"] = json!(17);
    assert!(owned_pr(&route, &pr).is_none());
}
fn read(db: &Store, r: &V, path: &str) -> Result<usize> {
    let mut count = 0;
    let since = r.s("since").get(..19).context("同期日時が不正です")?;
    for (kind, endpoint) in [
        ("comment", "issues/comments"),
        ("review_comment", "pulls/comments"),
    ] {
        let query = format!("{path}/{endpoint}?sort=updated&direction=asc&since={since}Z");
        api::pages(&query, None, |row| {
            count += receive(db, r, kind, row)? as usize;
            Ok(())
        })?;
    }
    events(db, r, path, since)?;
    Ok(count)
}

fn addressed<'a>(body: &'a str, handle: &str, default: bool) -> Option<&'a str> {
    let s = body.trim_start();
    let marker = "@herdr-pod";
    if !s.get(..marker.len())?.eq_ignore_ascii_case(marker) {
        return None;
    }
    let rest = &s[marker.len()..];
    if rest.starts_with(':') {
        return default.then(|| rest[1..].trim());
    }
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    let (name, words) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    if name.trim_end_matches(':').eq_ignore_ascii_case(handle) {
        Some(words.trim())
    } else {
        None
    }
}

fn receive(db: &Store, r: &V, kind: &str, row: &V) -> Result<bool> {
    let user = &row["user"];
    if user["type"] != "User" || !api::valid_login(user.s("login")) {
        return Ok(false);
    }
    let author = api::id(user)?;
    if !delivery::allowed(r, &author)? {
        return Ok(false);
    }
    let body = row.s("body");
    if body.contains("<!-- herdr-pod:") {
        return Ok(false);
    }
    let review = kind == "review_comment";
    let issue = row.s(if review {
        "pull_request_url"
    } else {
        "issue_url"
    });
    let number = issue
        .rsplit('/')
        .next()
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|n| *n > 0)
        .context("GitHub のコメントに番号がありません")?;
    let repo = r.s("repo");
    let base = format!(
        "https://api.github.com/repos/{repo}/{}/{number}",
        if review { "pulls" } else { "issues" }
    );
    ensure!(
        issue.eq_ignore_ascii_case(&base),
        "依頼元のリポジトリが異なります"
    );
    let comment = api::id(row)?;
    let origin = format!("{kind}:{comment}");
    let url = row.s("html_url");
    ensure!(
        url.to_ascii_lowercase()
            .starts_with(&format!("https://github.com/{repo}/").to_ascii_lowercase()),
        "GitHub のリンクを確認できません"
    );
    let created = row
        .s("created_at")
        .get(..19)
        .context("コメントの日時を確認できません")?;
    if created < r.s("created").get(..19).unwrap_or("") {
        return Ok(false);
    }
    let thread = review.then(|| {
        row["in_reply_to_id"]
            .as_i64()
            .unwrap_or_else(|| row.n("id"))
    });
    let event =
        json!({"repo":repo,"number":number,"author":user["login"],"url":url,"text":cut(body,1500)});
    if author == r.s("owner") {
        emit(db, r, kind, &origin, &event)?;
    }
    let Some(note) = addressed(body, r.s("handle"), r["bot"] == r["default_bot"]) else {
        return Ok(false);
    };
    if note.is_empty() || note.len() > 44000 {
        return Ok(false);
    }
    if author == r.s("owner") {
        emit(db, r, "mentioned", &origin, &event)?;
    }
    // Only the account owner's new, unedited comment is eligible. A later
    // policy change must never send an older draft without confirmation.
    let auto = r.yes("auto_run")
        && db.features()?.automations
        && author == r.s("owner")
        && row["created_at"] == row["updated_at"]
        && created > r.s("created").get(..19).unwrap_or("");
    let inserted=db.exec("INSERT INTO github_inbox(route,origin,number,kind,thread,author_id,author,url,body,created,marker,auto_reply)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(route,origin) DO NOTHING",
        params![r["id"],origin,number,kind,thread,author,user["login"],url,note,now(),uid(),auto && r.yes("auto_post")])?;
    if inserted == 1 && auto {
        let id = db.last();
        delivery::dispatch(db, id)?;
    }
    Ok(inserted == 1)
}

fn interested(db: &Store, r: &V, name: &str) -> Result<bool> {
    db.has("SELECT 1 FROM schedules s JOIN chats c ON c.id=s.chat WHERE s.days='event' AND s.enabled=1 AND c.bot=? AND s.at=?",
        params![r["bot"],format!("github.{name}")])
}

fn emit(db: &Store, r: &V, name: &str, key: &str, event: &V) -> Result<()> {
    if !interested(db, r, name)? {
        return Ok(());
    }
    let event_name = format!("github.{name}");
    let key = format!("{}:{key}", r.s("repo_id"));
    db.call(
        "event.emit",
        &json!({"event":event_name,"key":key,"body":event.to_string(),"_eventBot":r["bot"],"_eventRepo":r["repo"],"_eventActor":event["author"],"_eventUrl":event["url"]}),
    )?;
    Ok(())
}

fn events(db: &Store, r: &V, path: &str, since: &str) -> Result<()> {
    if !db.features()?.automations {
        return Ok(());
    }
    // Request extra endpoints only when the owner has created a matching job.
    let subscriptions = db.rows(
        "SELECT DISTINCT substr(s.at,8) AS event FROM schedules s JOIN chats c ON c.id=s.chat
        WHERE s.days='event' AND s.enabled=1 AND c.bot=? AND s.at LIKE 'github.%'",
        [r.s("bot")],
    )?;
    let watches = |kinds: &[&str]| subscriptions.iter().any(|s| kinds.contains(&s.s("event")));
    if watches(&[
        "issue_opened",
        "issue_closed",
        "pr_opened",
        "pr_merged",
        "pr_closed",
    ]) {
        api::pages(
            &format!("{path}/issues?state=all&since={since}Z&sort=updated&direction=asc"),
            None,
            |item| {
                let pr = item["pull_request"].is_object();
                let source = api::id(&item["user"])?;
                if source != r.s("owner") {
                    return Ok(());
                }
                let event =
                    json!({"repo":r["repo"],"number":item["number"],"url":item["html_url"]});
                for (time, name) in [
                    ("created_at", if pr { "pr_opened" } else { "issue_opened" }),
                    (
                        "closed_at",
                        if !pr {
                            "issue_closed"
                        } else if item["pull_request"]["merged_at"].is_string() {
                            "pr_merged"
                        } else {
                            "pr_closed"
                        },
                    ),
                ] {
                    if item.s(time).get(..19).is_some_and(|t| t >= since) {
                        emit(
                            db,
                            r,
                            name,
                            &format!("{}:{}", api::id(item)?, item.s(time)),
                            &event,
                        )?;
                    }
                }
                Ok(())
            },
        )?;
    }
    if watches(&["workflow_finished", "ci_passed", "ci_failed", "ci_finished"]) {
        // The most recent completed runs include ones started before the cursor.
        let runs = api::get(&format!(
            "{path}/actions/runs?status=completed&per_page=100"
        ))?;
        let repository_id = r.s("repo_id").parse::<u64>()?;
        for run in runs["workflow_runs"]
            .as_array()
            .context("Actions の閲覧権限を確認してください")?
        {
            if run.s("updated_at").get(..19).is_none_or(|t| t < since)
                || run["head_repository"]["id"] != run["repository"]["id"]
                || run["repository"]["id"] != repository_id
            {
                continue;
            }
            let key = format!("{}:{}", api::id(run)?, run.n("run_attempt"));
            let event = json!({"repo":r["repo"],"run":run["id"],"conclusion":run["conclusion"],"url":run["html_url"],"head":run["head_sha"]});
            emit(db, r, "workflow_finished", &key, &event)?;
            if run["event"] == "pull_request" {
                emit(db, r, "ci_finished", &key, &event)?;
                match run.s("conclusion") {
                    "success" => emit(db, r, "ci_passed", &key, &event)?,
                    "failure" | "timed_out" => emit(db, r, "ci_failed", &key, &event)?,
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn github_mentions_require_an_exact_destination() {
        assert_eq!(
            addressed("@herdr-pod Mina 設計を確認", "mina", false),
            Some("設計を確認")
        );
        assert_eq!(addressed("@Herdr-Pod: hello", "mina", true), Some("hello"));
        for body in [
            "@herdr-pod: hello",
            "> @herdr-pod mina hello",
            "@herdr-pod-2 mina hello",
            "@herdr-pod minako hi",
            "@orca-bots mina hello",
        ] {
            assert_eq!(addressed(body, "mina", false), None)
        }
    }
}
