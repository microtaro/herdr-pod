//! Bind an automatic helper to the project and folder selection assigned by the owner.
//! Never feed an unverified selector to the owner's general-purpose repo_path.
use super::*;

const CHANGED: &str = "consumer_fenced: 委任された作業場所が変更されました";

fn folder(db: &Store, cwd: &str) -> Result<Option<V>> {
    Ok(db
        .rows(
            "SELECT id,root,path,members FROM task_folders WHERE path=?",
            [cwd],
        )?
        .pop())
}

fn scope(project: &V, task: Option<&V>) -> V {
    json!({"root":project["root"], "id":project["id"], "revision":project["revision"],
           "folder":task.map(|t|t.s("path")), "selection":task.map(|t|store::hash(&t.to_string()))})
}

// A new target and a later turn in the same chat both keep the initial restriction.
pub(crate) fn remember(
    db: &Store,
    registration: &V,
    cwd: &Path,
    parent: &str,
    source: &V,
    previous: &V,
) -> Result<V> {
    for id in [previous, source].into_iter().filter(|id| id.is_i64()) {
        let prior = db.one(
            "SELECT worktree,start_facts FROM dispatches WHERE id=?",
            params![id],
        )?;
        let facts: V = serde_json::from_str(prior.s("start_facts")).unwrap_or_default();
        if let Some(saved) = facts.get("helperScope") {
            return Ok(saved.clone());
        }
        if let Some(task) = folder(db, prior.s("worktree"))? {
            return Ok(scope(registration, Some(&task)));
        }
    }
    let task = match folder(db, cwd.to_str().context(CHANGED)?)? {
        Some(task) => Some(task),
        None => folder(db, parent)?,
    };
    Ok(scope(registration, task.as_ref()))
}

fn catalog(db: &Store, bot: &V, caller: &V, d: &V) -> Result<(V, Vec<V>)> {
    let root = projects::worker_project(db, bot, caller)?.context(CHANGED)?;
    let project = projects::get(db, &root)?;
    let facts = facts(d)?;
    ensure!(
        facts["boundProject"] == root
            && facts["boundProjectId"] == project["id"]
            && (project["id"].is_string()
                || (bot["project"] == root && !projects::removed(db, &root)?)),
        "{CHANGED}"
    );
    let saved = &facts["helperScope"];
    let task = folder(db, saved["folder"].as_str().unwrap_or(caller.s("cwd")))?;
    let current = scope(&project, task.as_ref());
    ensure!(saved.is_null() || *saved == current, "{CHANGED}");
    let all = project["members"].as_array().context(CHANGED)?;
    let mut members = vec![];
    if let Some(task) = task {
        ensure!(task["root"] == root, "{CHANGED}");
        let selected: Vec<V> = serde_json::from_str(task.s("members"))?;
        for entry in selected {
            let mut member = all
                .iter()
                .find(|m| {
                    m["id"] == entry["id"]
                        && m["path"] == entry["path"]
                        && entry["projectId"] == project["id"]
                        && m["name"] == entry["name"]
                })
                .context(CHANGED)?
                .clone();
            member["git"] = entry["git"].clone();
            member["workspace"] = if entry.yes("git") {
                json!(Path::new(task.s("path")).join(entry.s("name")))
            } else {
                entry["path"].clone()
            };
            members.push(member);
        }
    } else {
        for mut member in all.iter().cloned() {
            member["workspace"] = member["path"].clone();
            if member["git"].is_null() {
                member["git"] = json!(Path::new(member.s("path")).join(".git").exists());
            }
            members.push(member);
        }
    }
    Ok((current, members))
}

fn canonical(path: &str) -> Result<&Path> {
    let path = Path::new(path);
    ensure!(
        path.is_absolute() && path.is_dir() && path.resolved()? == path,
        "{CHANGED}"
    );
    Ok(path)
}

fn common(path: &Path) -> Result<PathBuf> {
    let git_dir = git(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    Ok(Path::new(&git_dir).resolved()?)
}

pub(crate) fn resolve(db: &Store, caller: &V, bot: &V, d: &V, p: &V) -> Result<V> {
    canonical(caller.s("cwd"))?;
    if p["worktree"].is_null() || p["worktree"] == "current" {
        return placement::select(p, caller.s("cwd"), &[], &[]);
    }
    let (scope, members) = catalog(db, bot, caller, d)?;
    let caller_path = caller.s("cwd");
    let selector = p
        .s("worktree")
        .strip_prefix("id:")
        .unwrap_or(p.s("worktree"));
    // Only Pod-created Git checkouts in this same project and selection are reusable.
    let mut managed = vec![];
    for row in db.rows(
        "SELECT c.id,d.worktree,d.repository,d.start_facts FROM chats c
        JOIN dispatches d ON d.worker=c.id AND d.worktree=c.cwd AND d.item=c.item
        WHERE c.kind='worker' AND c.bot=?1 AND d.branch<>'' AND (c.id=?2 OR c.cwd=?2 OR c.cwd=?3)
          AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id)",
        params![caller["bot"], selector, caller_path],
    )? {
        let prior = facts(&row)?;
        let repository = prior.get("helperRepository").unwrap_or(&row["repository"]);
        if prior["helperScope"] != scope
            || !members
                .iter()
                .any(|m| m["path"] == *repository && m.yes("git"))
        {
            continue;
        }
        managed.push(
            json!({"id":row["id"], "path":repository, "workspace":row["worktree"], "git":true}),
        );
    }
    let mut target = placement::select(p, caller_path, &members, &managed)?;
    let source = canonical(target.s("repo"))?;
    let is_git = source
        .join(".git")
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() || m.is_dir());
    ensure!(is_git == target.yes("git"), "{CHANGED}");
    if let Some(cwd) = target["cwd"].as_str() {
        let dest = canonical(cwd)?;
        ensure!(
            dest == source
                || (is_git && dest.join(".git").is_file() && common(dest)? == common(source)?),
            "{CHANGED}"
        );
    }
    if target["cwd"].is_null() {
        let saved = members
            .iter()
            .find(|m| m["path"] == target["repo"])
            .and_then(|m| m["startRef"].as_str());
        let resolved = base::choose(p["baseBranch"].as_str(), saved, |args| git(source, args))?;
        target["base"] = json!(resolved);
    }
    target["scope"] = scope;
    Ok(target)
}

// Prompt data is advisory. The command always reads the assignment again.
pub(crate) fn choices(db: &Store, bot: &V, caller: &V) -> Result<V> {
    let d = creator(db, caller, &V::Null)?;
    let (_, members) = catalog(db, bot, caller, &d)?;
    Ok(V::Array(
        members
            .iter()
            .map(|m| json!({"name":m["name"],"id":m["id"],"git":m["git"]}))
            .collect(),
    ))
}
