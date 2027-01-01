//! Workspace cleanup is opt-in per checkout. The bot rule only classifies
//! candidates. An owner must select the exact Dispatch and confirm the preview.
use super::*;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

// Orca 1.4.329 workspace-cleanup-bot-holds.ts, isLosslessBotGitState.
// A settled named branch can retain unpushed commits. A detached HEAD cannot.
fn qualifies(git: &V, named: bool, open_agent: bool, activity: i64, clock: i64) -> bool {
    if git["clean"] != true
        || !git["aheadOfDefault"].is_i64()
        || !git["unpushed"].is_i64()
        || !named && git.n("unpushed") != 0
    {
        return false;
    }
    let unchanged = git.n("aheadOfDefault") == 0;
    let awaiting = open_agent && unchanged && !git.yes("closedReview");
    (!awaiting && (unchanged || git.yes("landed") || git.yes("closedReview")))
        || (activity > 0 && clock.saturating_sub(activity) >= 7 * DAY)
}

fn address(selector: &str) -> Result<&str> {
    let id = selector.strip_prefix("id:").unwrap_or("");
    ensure!(
        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "workspace cleanup preview の正確な address を指定してください"
    );
    Ok(id)
}

fn holds(e: &V, git: &V, clock: i64) -> Vec<&'static str> {
    let mut list = vec![];
    if !e.yes("dedicated") {
        list.push("not-dedicated");
    }
    if e.yes("shared") {
        list.push("bot-workspace-shared");
    }
    if e.yes("openReview") {
        list.push("open-pr");
    }
    if e.yes("retained") {
        list.push("pinned");
    }
    if e.yes("active") {
        list.push("bot-work-active");
    }
    if !e.yes("exited") {
        list.push("exit-unverified");
    }
    if e.yes("unanswered") {
        list.push("unanswered");
    }
    if e.yes("unsaved") {
        list.push("unsaved");
    }
    let activity = e.n("lastActivityAt");
    if activity <= 0 {
        list.push("activity-unverified");
    } else if clock.saturating_sub(activity) < HOUR {
        list.push("recent-activity");
    }
    if !git["clean"].is_boolean() {
        list.push("git-status-error");
    } else {
        if git["clean"] != true {
            list.push("dirty-files");
        }
        if !git["aheadOfDefault"].is_i64() {
            list.push("unknown-base");
        }
        if !qualifies(
            git,
            !e.s("branch").is_empty(),
            e.yes("openAgent"),
            activity,
            clock,
        ) {
            list.push("unsettled");
        }
        // Pod has no backup of ignored data. This explicit non-force path
        // therefore keeps it even if the general bot rule would qualify.
        if !git["ignoredFiles"].as_array().is_some_and(Vec::is_empty) {
            list.push("ignored-files");
        }
    }
    list
}

// Keep the complete Worker subtree in the safety check, including a helper
// placed elsewhere. Unknown or reused workers cannot prove exclusive use.
const EVIDENCE:&str="
WITH RECURSIVE team(id) AS (
 SELECT ?1 UNION SELECT c.id FROM chats c JOIN team t ON c.parent=t.id
 UNION SELECT d.worker FROM dispatches d JOIN team t ON d.parent=t.id WHERE d.worker IS NOT NULL
)
SELECT c.id,c.kind,c.bot,c.item,c.cwd,c.parent,c.created,
 d.id AS dispatchId,d.item AS taskId,d.worker,d.parent AS coordinator,d.ended,d.state,d.settled,d.kept,
 d.worktree AS path,d.branch,d.placement,d.pull_request,d.origin_item,d.start_issue,d.ready,
 json_extract(d.start_facts,'$.helperRepository') AS repository,
 json_extract(d.start_facts,'$.boundProject') AS project,
 json_extract(d.start_facts,'$.boundProjectId') AS projectId,
 json_extract(d.start_facts,'$.reused') AS reused,
 json_extract(d.start_facts,'$.lastClose') AS lastClose,
 json_extract(d.start_facts,'$.closing') IS NOT NULL OR
 json_extract(d.start_facts,'$.closeError') IS NOT NULL OR
 json_extract(d.start_facts,'$.unknown') IS NOT NULL AS uncertain,
 i.state AS taskState,i.revision,
 max(c.created,coalesce(d.created,0),coalesce(i.updated,0),coalesce(d.ended,0),
     coalesce(d.progress_updated,0),coalesce((SELECT max(max(m.created,coalesce(m.finished,0))) FROM messages m WHERE m.chat=c.id),0)) AS activity,
 c.closed=0 AND (nullif(c.session,'') IS NOT NULL OR c.address IS NOT NULL) AS openAgent,
 c.address IS NULL AND c.pid IS NULL AND c.token IS NULL AND d.ended IS NOT NULL AS released,
 EXISTS(SELECT 1 FROM messages WHERE chat=c.id AND delivery IN ('queued','held','running')
    UNION ALL SELECT 1 FROM schedules WHERE chat=c.id AND enabled=1
    UNION ALL SELECT 1 FROM items WHERE (chat=c.id OR id=d.origin_item) AND state NOT IN ('done','canceled')
    UNION ALL SELECT 1 FROM item_link_activity l JOIN items x ON x.id=l.item
      WHERE (l.latest_dispatch=d.id OR l.target='dispatch:'||d.id) AND x.state NOT IN ('done','canceled')
    UNION ALL SELECT 1 FROM workspace_setup WHERE chat=c.id AND script<>''
    UNION ALL SELECT 1 FROM provider_turns WHERE chat=c.id AND released IS NULL
    UNION ALL SELECT 1 FROM continuations WHERE chat=c.id) AS active,
 EXISTS(SELECT 1 FROM questions WHERE (origin=c.id OR item=d.item) AND answer IS NULL AND canceled=0
    UNION ALL SELECT 1 FROM approvals WHERE chat=c.id AND state='open'
    UNION ALL SELECT 1 FROM requests WHERE (chat=c.id OR item=d.item) AND state='open'
    UNION ALL SELECT 1 FROM mail_requests WHERE (source=c.id OR target=c.id) AND outcome='' AND ended IS NULL
    UNION ALL SELECT 1 FROM worker_questions WHERE dispatch=d.id AND first_answer IS NULL
    UNION ALL SELECT 1 FROM messages WHERE source=c.id AND role='peer' AND purpose!='mention'
        AND outcome='' AND delivery IN ('queued','running','sent','saved')) AS unanswered,
 EXISTS(SELECT 1 FROM streams WHERE chat=c.id UNION ALL SELECT 1 FROM interrupted_inputs WHERE chat=c.id AND stopped=0 AND carried_by IS NULL) AS unsaved,
 EXISTS(SELECT 1 FROM workspaces WHERE chat=c.id UNION ALL SELECT 1 FROM peer_receipts WHERE dispatch=d.id OR chat=c.id
    UNION ALL SELECT 1 FROM peer_receipts WHERE chat=d.parent AND dispatch IS NOT NULL) AS shared,
 EXISTS(SELECT 1 FROM links WHERE item IN (d.item,d.origin_item) AND kind IN ('pr','url') AND state IN ('open','draft','')) AS review
 FROM team t JOIN chats c ON c.id=t.id LEFT JOIN dispatches d ON d.worker=c.id LEFT JOIN items i ON i.id=d.item
 ORDER BY c.id,d.id";

fn worker_matches(w: &V) -> bool {
    w["kind"] == "worker"
        && w["worker"] == w["id"]
        && w["cwd"] == w["path"]
        && w["item"] == w["taskId"]
        && w["taskId"].is_i64()
        && w["parent"] == w["coordinator"]
        && w["coordinator"].is_string()
        && w["reused"] == 0
}

fn evidence(team: &[V], w: &V) -> V {
    let exited = team.iter().all(|c| {
        worker_matches(c)
            && c.yes("released")
            && !c.yes("uncertain")
            && c["start_issue"].is_null()
            && c["ready"].is_number()
            && c["lastClose"].is_string()
            && c.n("settled") > 0
            && !matches!(c.s("state"), "" | "running" | "waiting")
    });
    json!({"worktreeId":w["id"],"address":format!("id:{}",w.s("id")),"path":w["path"],"branch":w["branch"],
        "taskId":w["taskId"],"dispatchId":w["dispatchId"],"botId":w["bot"],
        "lastActivityAt":team.iter().map(|c|c.n("activity")).max().unwrap_or(0),
        "exited":exited,"retained":team.iter().any(|c|c.yes("kept")),
        "active":team.iter().any(|c|c.yes("active") || !matches!(c.s("taskState"),"done"|"canceled")),
        "unsaved":team.iter().any(|c|c.yes("unsaved")),
        "unanswered":team.iter().any(|c|c.yes("unanswered")),
        "shared":team.iter().any(|c|c.yes("shared") || c["bot"]!=w["bot"]),
        "openAgent":team.iter().any(|c|c.yes("openAgent")),
        "openReview":team.iter().any(|c|c.yes("review") || c["id"]!=w["id"] && !c["pull_request"].is_null()),
        "helpers":team.iter().filter(|c|c["id"]!=w["id"]).map(|c|&c["dispatchId"]).collect::<Vec<_>>()})
}

fn is_managed(base: &Path, dir: &Path) -> bool {
    dir.parent() == Some(base)
        && dir
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.len() == 12 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn occupied(db: &Store, worker: &str, dir: &Path) -> Result<bool> {
    let rows=db.rows("SELECT cwd AS path FROM chats WHERE id<>?1
        UNION SELECT worktree FROM dispatches WHERE worker IS NOT ?1
        UNION SELECT folder FROM workspaces UNION SELECT path FROM task_folders
        UNION SELECT home FROM bots UNION SELECT project FROM bots
        UNION SELECT root FROM pod_projects
        UNION SELECT json_extract(j.value,'$.path') FROM pod_projects p,json_each(p.data,'$.members') j
        UNION SELECT target FROM links l JOIN items i ON i.id=l.item WHERE l.kind='file' AND i.state NOT IN ('done','canceled')",
        [worker])?;
    for r in rows {
        let path = Path::new(r.s("path"));
        if path.is_absolute()
            && (path.starts_with(dir) || path.resolved().is_ok_and(|p| p.starts_with(dir)))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

struct Inspection {
    row: V,
    source: PathBuf,
}

fn inspect(db: &Store, id: &str) -> Result<Inspection> {
    let team = db.rows(EVIDENCE, [id])?;
    let w = team
        .iter()
        .find(|r| {
            r["id"] == id
                && matches!(r.s("placement"), "new-child" | "new-top-level")
                && !r.s("branch").is_empty()
        })
        .context("専用作業場所の作成記録がありません")?;
    let mut e = evidence(&team, w);
    let source = PathBuf::from(w.s("repository"));
    let dir = Path::new(w.s("path"));
    let project = projects::get(db, w.s("project"))?;
    let member = project["members"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["path"] == w["repository"]);
    let dedicated=worker_matches(w) && team.iter().filter(|c|c["id"]==id).count()==1
        && is_managed(&db.root.join("worktrees"),dir) && member.is_some() && project["id"]==w["projectId"]
        && (project["id"].is_string() || !projects::removed(db,w.s("project"))?)
        && db.has("SELECT 1 FROM chats p JOIN bots b ON p.bot=b.id WHERE p.id=? AND p.bot=? AND b.project=?",
            params![w["parent"],w["bot"],w["project"]])?;
    e["dedicated"] = json!(dedicated);
    e["environmentId"] = json!(servers::identity(db)?);
    if dedicated && occupied(db, id, dir)? {
        e["shared"] = json!(true);
    }
    let git = if dedicated {
        checkout::inspect(
            &source,
            dir,
            w.s("branch"),
            member.unwrap(),
            &w["pull_request"],
        )
        .unwrap_or_else(|error| json!({"error":error.to_string()}))
    } else {
        V::Null
    };
    if !w["pull_request"].is_null() && !git.yes("closedReview") {
        e["openReview"] = json!(true);
    }
    let blockers = holds(&e, &git, now());
    e["git"] = git;
    e["blockers"] = json!(blockers);
    e["eligible"] = json!(blockers.is_empty());
    if blockers.is_empty() {
        e["confirm"] = json!(hash(
            &json!([&e, team, project["revision"], source]).to_string()
        ));
    }
    Ok(Inspection { row: e, source })
}

pub(super) fn preview(db: &Store, p: &V) -> Result<V> {
    let target = p
        .get("worktree")
        .map(|v| address(v.as_str().unwrap_or("")))
        .transpose()?;
    let records = db.rows(
        "SELECT DISTINCT d.worker AS id,d.worktree AS path
        FROM dispatches d WHERE d.worker IS NOT NULL AND d.branch<>''
        AND d.placement IN ('new-child','new-top-level') AND (?1 IS NULL OR d.worker=?1)
        ORDER BY d.worker",
        params![target],
    )?;
    let mut rows = vec![];
    for record in records {
        if workers::gone(db, record.s("path")) {
            continue;
        }
        rows.push(inspect(db, record.s("id"))?.row);
    }
    ensure!(
        target.is_none() || rows.len() == 1,
        "対象を一意に確認できません"
    );
    rows.sort_by_key(|r| std::cmp::Reverse(r.n("lastActivityAt")));
    Ok(json!({"automatic":false,"worktrees":rows,"totalCount":rows.len()}))
}

pub(super) fn report(db: &Store) -> Result<V> {
    let results = db.rows(
        "SELECT value FROM settings WHERE name GLOB 'worktree.removed/*'
        ORDER BY json_extract(value,'$.removedAt') DESC LIMIT 100",
        [],
    )?;
    let rows = results
        .iter()
        .map(|v| serde_json::from_str::<V>(v.s("value")))
        .collect::<std::result::Result<Vec<V>, _>>()?;
    Ok(json!({"automatic":false,"reports":rows}))
}

pub(super) fn remove(db: &Store, p: &V) -> Result<V> {
    let id = address(p.s("worktree"))?;
    let confirm = p
        .field("confirm", 64)
        .context("先に workspace cleanup preview で対象と confirm を確認してください")?;
    let _launch = runtime::lock(db, id)?;
    let result=db.tx(true,||{
        rooms::verify_origin(db,p)?;
        // The preview is never trusted as an input snapshot. The transaction
        // fences new Pod users while we rebuild every hold and re-read Git.
        let Inspection{row,source}=inspect(db,id)?;
        ensure!(row.yes("eligible") && row["confirm"]==confirm,"状態が変わったか保護対象です。workspace cleanup preview を確認してください");
        let dir=Path::new(row.s("path"));
        ensure!(!env::current_dir()?.resolved()?.starts_with(dir),"現在の作業場所は削除できません");
        let receipt=json!({"removed":true,"branchPreserved":true,"removedAt":now(),"worktreeId":id,
            "taskId":row["taskId"],"dispatchId":row["dispatchId"],"path":dir,"branch":row["branch"],"head":row["git"]["head"]});
        // Prepare the receipt before the nontransactional Git call. Preserve
        // the Worker transcript and dispatch even after the checkout is gone.
        db.exec("INSERT INTO settings(name,value) VALUES('worktree.removed/'||?,?)",params![id,receipt])?;
        checkout::remove(&source,dir)?;
        Ok(receipt)
    })?;
    if let Err(err) = db.signal() {
        eprintln!("削除済み。画面への通知に失敗しました。{err:#}");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settled_and_recent_are_separate_holds() {
        let now = 20 * DAY;
        let mut git = json!({"clean":true,"ignoredFiles":[],"unpushed":1,"aheadOfDefault":0});
        assert!(qualifies(&git, true, false, now - HOUR, now));
        assert!(!qualifies(&git, false, false, now - 7 * DAY, now));
        assert!(!qualifies(&git, true, true, now - 7 * DAY + 1, now));
        assert!(qualifies(&git, true, true, now - 7 * DAY, now));
        git["closedReview"] = json!(true);
        assert!(qualifies(&git, true, true, now - HOUR, now));
        git["closedReview"] = json!(false);
        git["aheadOfDefault"] = json!(1);
        assert!(!qualifies(&git, true, false, 0, now));
        assert!(!qualifies(&git, true, false, now - 7 * DAY + 1, now));
        assert!(qualifies(&git, true, false, now - 7 * DAY, now));
        git["landed"] = json!(true);
        assert!(qualifies(&git, true, false, now - HOUR, now));
        git["clean"] = json!(false);
        assert!(!qualifies(&git, true, false, now - 14 * DAY, now));
    }

    #[test]
    fn no_activity_no_permission_to_remove() {
        let mut e = json!({"dedicated":true,"exited":true,"branch":"b","lastActivityAt":1});
        let mut git = json!({"clean":true,"ignoredFiles":[],"unpushed":0,"aheadOfDefault":0});
        assert_eq!(holds(&e, &git, HOUR), ["recent-activity"]);
        assert!(holds(&e, &git, HOUR + 1).is_empty());
        for (key, value, reason) in [
            ("dedicated", json!(false), "not-dedicated"),
            ("exited", json!(false), "exit-unverified"),
            ("lastActivityAt", json!(0), "activity-unverified"),
            ("shared", json!(true), "bot-workspace-shared"),
            ("unanswered", json!(true), "unanswered"),
            ("active", json!(true), "bot-work-active"),
            ("openReview", json!(true), "open-pr"),
            ("unsaved", json!(true), "unsaved"),
            ("retained", json!(true), "pinned"),
        ] {
            let prev = e[key].clone();
            e[key] = value;
            assert_eq!(holds(&e, &git, 15 * DAY), [reason]);
            e[key] = prev;
        }
        git["ignoredFiles"] = json!(["build.ignored"]);
        assert_eq!(holds(&e, &git, 15 * DAY), ["ignored-files"]);
        git["clean"] = json!(false);
        assert!(holds(&e, &git, 15 * DAY).contains(&"dirty-files"));
        assert_eq!(holds(&e, &V::Null, 15 * DAY), ["git-status-error"]);
    }

    #[test]
    fn a_closed_task_or_the_absence_of_a_pid_is_not_an_exit_receipt() {
        let w = json!({"kind":"worker","id":"a","worker":"a","cwd":"c","path":"c","taskId":1,"item":1,
            "coordinator":"p","parent":"p","reused":0,"released":1,"ready":9,"lastClose":"lease",
            "settled":1,"state":"reported","taskState":"done"});
        let mut helper = w.clone();
        helper["id"] = json!("b");
        helper["worker"] = json!("b");
        assert!(evidence(&[w.clone(), helper.clone()], &w).yes("exited"));
        for (key, value) in [
            ("lastClose", V::Null),
            ("ready", V::Null),
            ("reused", json!(1)),
            ("taskId", json!(2)),
            ("state", json!("running")),
            ("uncertain", json!(true)),
            ("released", json!(0)),
        ] {
            let mut changed = helper.clone();
            changed[key] = value;
            assert!(!evidence(&[w.clone(), changed], &w).yes("exited"), "{key}");
        }
        for bad in [
            "",
            "id:",
            "id:a",
            "active",
            "current",
            "folder:x",
            "name:test",
            "id:../../etc",
        ] {
            assert!(address(bad).is_err());
        }
    }

    // Isolated Git and Store. No live provider, workspace, host or setup.
    #[cfg(target_os = "linux")]
    #[test]
    fn owner_rechecks_the_selected_checkout_and_keeps_its_branch() -> Result<()> {
        let root = env::temp_dir().join(uid());
        let db = Store::open(&root)?;
        let repo = root.join("repo");
        let dir = root.join("worktrees").join(&uid()[..12]);
        fs::create_dir(&repo)?;
        let git = |args: &[&str]| -> Result<()> {
            let out = Command::new("/usr/bin/git")
                .env_clear()
                .env("HOME", &root)
                .env("PATH", "/usr/bin:/bin")
                .current_dir(&repo)
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=test@example.invalid",
                ])
                .args(args)
                .output()?;
            ensure!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            Ok(())
        };
        git(&["init", "-q", "-b", "main"])?;
        fs::write(repo.join(".gitignore"), "ignored\n")?;
        git(&["add", ".gitignore"])?;
        git(&["commit", "-q", "-m", "first"])?;
        git(&[
            "worktree",
            "add",
            "-b",
            "bot/test",
            dir.to_str().unwrap(),
            "HEAD",
        ])?;
        let project = db.call(
            "project.save",
            &json!({"root":repo,"name":"fixture","revision":0,
            "members":[{"path":repo,"baseBranch":"main"}]}),
        )?;
        let b = db.call("bot.save", &json!({"name":"fixture","project":repo}))?;
        let t = now() - 8 * DAY;
        db.exec("INSERT INTO items(bot,chat,title,goal,state,updated) VALUES(?,?,'test','test','done',?)",
            params![b["bot"],b["chat"],t])?;
        let item = db.last();
        let worker = db.new_chat(
            &db.bot(b.s("bot"))?,
            "test",
            "worker",
            &json!({"cwd":dir,"parent":b["chat"],"item":item}),
        )?;
        db.exec("UPDATE chats SET created=? WHERE id=?", params![t, worker])?;
        let facts = json!({"reused":false,"helperRepository":repo,"boundProject":repo,"boundProjectId":project["id"],"lastClose":"confirmed"});
        db.exec("INSERT INTO dispatches(item,worker,parent,created,ended,ready,state,settled,worktree,branch,placement,start_facts)
            VALUES(?,?,?,?,?,?,'reported',1,?,'bot/test','new-child',?)",
            params![item,worker,b["chat"],t,t,t,dir,facts])?;
        let preview = || owner(&db, "workspace.cleanup.preview", &json!({}));
        let review = preview()?["worktrees"][0].clone();
        assert_eq!(review["eligible"], true, "{review}");
        let request = json!({"worktree":review["address"],"confirm":review["confirm"]});
        let rm = |input: &V| owner(&db, "worktree.rm", input);
        for field in [
            "teammate",
            "callerSessionId",
            "force",
            "deleteBranch",
            "phone",
            "shared",
        ] {
            let mut changed = request.clone();
            changed[field] = json!(true);
            assert!(rm(&changed).is_err());
        }
        assert!(rm(&json!({"worktree":review["address"]})).is_err());
        assert!(rm(&json!({"worktree":review["address"],"confirm":"stale"})).is_err());
        for filename in ["ignored", "dirty"] {
            fs::write(dir.join(filename), "keep me")?;
            assert!(rm(&request).is_err());
            assert!(preview()?["worktrees"][0]["confirm"].is_null());
            assert_eq!(fs::read_to_string(dir.join(filename))?, "keep me");
            fs::remove_file(dir.join(filename))?;
        }
        db.exec("UPDATE dispatches SET kept=1 WHERE worker=?", [&worker])?;
        assert!(rm(&request).is_err());
        db.exec(
            "UPDATE dispatches SET kept=0,settled=settled+1 WHERE worker=?",
            [&worker],
        )?;
        assert!(rm(&request).is_err());
        assert!(report(&db)?["reports"].as_array().unwrap().is_empty());
        let fresh = preview()?["worktrees"][0].clone();
        let result = rm(&json!({"worktree":fresh["address"],"confirm":fresh["confirm"]}))?;
        assert_eq!(report(&db)?["reports"][0], result);
        assert!(result.yes("branchPreserved") && !dir.exists());
        git(&["show-ref", "--verify", "refs/heads/bot/test"])?;
        assert_eq!(db.chat(&worker)?["item"], item);
        assert!(rm(&request).is_err());
        assert_eq!(preview()?["totalCount"], 0);
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
