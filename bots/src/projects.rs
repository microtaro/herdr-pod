//! Host-local project membership. A saved task is a snapshot of its selection.
use super::*;
pub mod admission;
pub mod batch;
mod checkout;
mod discovery;
pub mod environment;
#[cfg(any(windows,test))]
#[cfg_attr(not(windows),allow(dead_code))]
pub mod folder_picker;
pub mod host;

// Legacy registrations did not carry identities. Allocate these once, before any
// snapshot or write, without attaching historical tasks or connections by path.
pub fn upgrade_ids(db: &Store) -> Result<()> {
    let query = "SELECT root,data FROM pod_projects p WHERE json_extract(data,'$.id') IS NULL
        OR coalesce(json_array_length(data,'$.members'),0)=0
        OR EXISTS (SELECT 1 FROM json_each(p.data,'$.members') m WHERE json_extract(m.value,'$.id') IS NULL)";
    let unbound = "SELECT DISTINCT p.root,json_extract(p.data,'$.id') AS registration FROM bots b
        JOIN pod_projects p ON p.root=b.project WHERE NOT EXISTS(SELECT 1 FROM settings WHERE name='bot.project/'||b.id)";
    if !db.has(query, [])? && !db.has(unbound, [])? {
        return Ok(());
    }
    db.tx(true, || {
        for row in db.rows(query, [])? {
            let mut data: V = serde_json::from_str(row.s("data"))?;
            if data["id"].is_null() {
                data["id"] = json!(Uuid::new_v4().to_string());
            }
            if data["members"].is_null() || data["members"].as_array().is_some_and(Vec::is_empty) {
                data["members"] = implicit(row.s("root"))["members"].clone();
            }
            for m in data["members"].as_array_mut().into_iter().flatten() {
                if m["id"].is_null() {
                    m["id"] = json!(uid());
                }
            }
            db.exec(
                "UPDATE pod_projects SET data=? WHERE root=?",
                params![data, row["root"]],
            )?;
        }
        for row in db.rows(unbound, [])? {
            record_assignment(db, row.s("root"), row.s("registration"))?;
        }
        Ok(())
    })
}

fn record_assignment(db: &Store, root: &str, id: &str) -> Result<()> {
    db.exec("INSERT OR REPLACE INTO settings(name,value) SELECT 'bot.project/'||id, ? FROM bots WHERE project=?", params![id,root])?;
    Ok(())
}

pub(super) fn removed(db: &Store, root: &str) -> Result<bool> {
    db.has(
        "SELECT 1 FROM settings WHERE name='project.removed/'||?",
        [root],
    )
}

fn matches_registration(db: &Store, p: &V, spec: &V) -> Result<bool> {
    match p.get("expectedProject") {
        Some(id) => Ok(id.is_string() && id == &spec["id"]),
        None => Ok(spec.n("revision") == 0 || !removed(db, spec.s("root"))?),
    }
}

pub fn task_root(db: &Store, task: &V) -> Result<Option<String>> {
    let root = task.s("root");
    let spec = get(db, root)?;
    Ok(
        (task["projectId"] == spec["id"] && (spec["id"].is_string() || !removed(db, root)?))
            .then(|| root.to_owned()),
    )
}

pub fn standalone(db: &Store, op: &str, p: &V) -> Result<V> {
    admission::standalone(db, op, p)
}

fn summary(mut project: V) -> V {
    environment::redact(&mut project);
    project
}
fn path(s: &str) -> Result<PathBuf> {
    let p = Path::new(text(s, 4096)?);
    ensure!(
        p.is_absolute() && p.is_dir(),
        "実行先のフォルダーを確認してください　{s}"
    );
    Ok(p.resolved()?)
}
fn implicit(root: &str) -> V {
    let name = Path::new(root)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    json!({"root":root,"revision":0,"name":name,"members":[{"name":name,"path":root}]})
}
pub fn get(db: &Store, root: &str) -> Result<V> {
    match db
        .rows("SELECT data FROM pod_projects WHERE root=?", [root])?
        .pop()
    {
        Some(r) => Ok(serde_json::from_str(r.s("data"))?),
        None => Ok(implicit(root)),
    }
}
// A project or member ID is only meaningful in the current store.
pub fn registered_path(db: &Store, id: &str) -> Result<Option<PathBuf>> {
    let matches=db.rows("SELECT root AS path FROM pod_projects WHERE json_extract(data,'$.id')=?1
        UNION SELECT json_extract(m.value,'$.path') FROM pod_projects p,json_each(p.data,'$.members') m
            WHERE json_extract(m.value,'$.id')=?1", [id])?;
    ensure!(matches.len() <= 1, "プロジェクトを選び直してください");
    Ok(matches.first().map(|row| PathBuf::from(row.s("path"))))
}
// Only a member ID issued by this host can identify a source repository.
// Standalone records, names, filesystem paths and peer IDs are not registrations.
// Resolve on every read so removing or moving a member also changes the turn key.
pub(super) fn source_members(db: &Store, spec: &V) -> Result<Vec<V>> {
    let Some(ids) = spec["sourceRepoIds"].as_array() else { return Ok(vec![]) };
    if ids.is_empty() {return Ok(vec![]);}
    let rows = db.rows(
        "SELECT s.value AS id FROM json_each(?1) s
         JOIN pod_projects p JOIN json_each(p.data,'$.members') m
           ON json_extract(m.value,'$.id')=s.value
         WHERE s.type='text' AND length(s.value)=32 AND s.value NOT GLOB '*[^0-9a-f]*'
           AND coalesce(json_extract(m.value,'$.sourceHostId'),'local')='local'
           AND coalesce(json_extract(m.value,'$.hostId'),'local')='local'
         GROUP BY s.value ORDER BY min(s.key)",
        params![spec["sourceRepoIds"]],
    )?;
    Ok(rows.into_iter().map(|row|row["id"].clone()).collect())
}

pub fn list(db: &Store) -> Result<V> {
    let mut out = vec![];
    let mut by_root: std::collections::HashMap<String, Vec<V>> = Default::default();
    for t in db.rows(
        "SELECT id,root,path,branch,created,total FROM (
            SELECT f.*,count(*) OVER(PARTITION BY f.root) total,row_number() OVER(PARTITION BY f.root ORDER BY f.created DESC, f.id) n
            FROM task_folders f LEFT JOIN pod_projects p ON p.root=f.root
            WHERE json_extract(f.members,'$[0].projectId') IS json_extract(p.data,'$.id')
            AND (p.root IS NOT NULL OR NOT EXISTS(SELECT 1 FROM settings WHERE name='project.removed/'||f.root))
        ) WHERE n<=60 ORDER BY created DESC, id", [],
    )? {
        by_root.entry(t.s("root").to_owned()).or_default().push(t);
    }
    for r in db.rows(
        "SELECT root,data FROM pod_projects UNION ALL
         SELECT DISTINCT project,NULL FROM bots WHERE project!='' AND id NOT LIKE 'project:%'
         AND NOT EXISTS(SELECT 1 FROM pod_projects WHERE root=project) ORDER BY 1",
        [],
    )? {
        let mut v = if r["data"].is_string() {
            serde_json::from_str(r.s("data"))?
        } else {
            implicit(r.s("root"))
        };
        let mut tasks = by_root.remove(r.s("root")).unwrap_or_default();
        v["taskCount"] = json!(tasks.first().map_or(0, |task| task.n("total")));
        for task in &mut tasks {
            task.as_object_mut().unwrap().remove("total");
        }
        v["tasks"] = json!(tasks);
        out.push(summary(v));
    }
    Ok(json!(out))
}
pub fn member(db: &Store, root: &str, s: &str) -> Result<Option<V>> {
    let v = get(db, root)?;
    Ok(v["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m.s("name") == s || m.s("path") == s)
        .cloned())
}
fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 140
        && !s.starts_with('.')
        && !s.ends_with(['.', ' '])
        && !s.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !s.contains(char::is_control)
}
// Automatic labels must also be usable as names in a work folder.
// Paths and explicitly entered labels are never rewritten.
fn member_label(leaf: &str, index: usize) -> String {
    let suffix = if index == 1 { String::new() } else { format!("-{index}") };
    let mut text = String::new();
    for ch in leaf.trim_start_matches('.').chars() {
        if text.len() + ch.len_utf8() + suffix.len() > 140 {
            break;
        }
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            text.push('-');
        } else {
            text.push(ch);
        }
    }
    let stem = text.trim_end_matches(['.', ' ']);
    let stem = if stem.is_empty() { "repo" } else { stem };
    format!("{stem}{suffix}")
}

// The owner can select a project-relative instructions file. Never follow a
// file link or read from a directory that resolves outside the first member.
fn instruction_text(root: &str, relative: &str) -> Result<String> {
    use std::io::Read;
    let file = Path::new(text(relative, 4096)?);
    ensure!(
        file.components().all(|part| matches!(
            part,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )),
        "先頭リポジトリ内の相対パスで指定してください"
    );
    let base = path(root)?;
    let target = base.join(file);
    ensure!(
        Path::new(root) == base
            && target.symlink_metadata()?.is_file()
            && target.resolved()?.starts_with(base),
        "指示ファイルの場所を確認してください"
    );
    let mut body = Vec::new();
    fs::File::open(target)?.take(32768).read_to_end(&mut body)?;
    Ok(String::from_utf8_lossy(&body).trim().to_owned())
}
pub fn change(db: &Store, op: &str, p: &V) -> Result<V> {
    offers::owner(p)?;
    let root = p.field("root", 4096)?;
    let old = get(db, root)?;
    ensure!(
        p["revision"] == old["revision"] && matches_registration(db, p, &old)?,
        "プロジェクトを読み込み直してください"
    );
    if op == "project.remove" {
        ensure!(old.n("revision") > 0, "未登録のプロジェクトです");
        if let Some(count) = p.get("expectedTaskCount") {
            ensure!(
                count
                    == &db.one(
                        "SELECT count(*) AS total FROM task_folders WHERE root=?
                AND json_extract(members,'$[0].projectId')=?",
                        params![root, old["id"]]
                    )?["total"],
                "作業場所の数が変わりました。登録を読み直してください"
            );
        }
        ensure!(!db.has("SELECT 1 FROM dispatches WHERE state IN ('running','waiting') AND json_valid(start_facts)
                AND json_extract(start_facts,'$.boundProject')=?1
                AND coalesce(json_extract(start_facts,'$.boundProjectId'),?2)=?2",params![root,old["id"]])?,
            "プロジェクトを使っている Worker の仕事を確認してください");
        ensure!(!db.has("SELECT 1 FROM chats c JOIN task_folders f ON c.cwd=f.path
            WHERE f.root=? AND (c.token IS NOT NULL OR EXISTS (SELECT 1 FROM messages WHERE chat=c.id AND delivery IN ('running','queued','held')))", [root])?,
            "作業場所で実行中の依頼を確認してください");
        ensure!(
            !db.has("SELECT 1 FROM bots WHERE project=?", [root])?,
            "ボットとの関連付けを外してください"
        );
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('project.removed/'||?,?)",
            params![root, old["id"]],
        )?;
        db.exec("DELETE FROM pod_projects WHERE root=?", [root])?;
        return Ok(json!({"removed":true}));
    }
    let canonical = path(root)?;
    ensure!(
        Path::new(root) == canonical || old.n("revision") == 0,
        "先頭の場所が変わりました"
    );
    let root = canonical
        .to_str()
        .context("フォルダー名を確認してください")?;
    ensure!(
        get(db, root)?["revision"] == old["revision"],
        "登録済みです"
    );
    let source = p["members"].as_array().context("作業先がありません")?;
    // One project folder plus the repositories offered in a complete scan.
    ensure!((1..=discovery::LIMIT + 1).contains(&source.len()), "作業先は1～101件です");
    let mut members: Vec<V> = vec![];
    for m in source {
        let dir = path(m.s("path"))?;
        ensure!(
            !members.is_empty() || dir == canonical,
            "初期リポジトリは変更できません"
        );
        let leaf = dir.file_name().unwrap_or_default().to_string_lossy();
        let candidate = if m.get("name").is_none() && !members.is_empty() {
            (1..=members.len() + 1)
                .map(|i| member_label(&leaf, i))
                .find(|label| !members.iter().any(|x| x.s("name").to_lowercase() == label.to_lowercase()))
                .context("名前が重複しています")?
        } else {
            m["name"].as_str().unwrap_or(&leaf).to_owned()
        };
        let name = candidate.as_str();
        ensure!(
            valid_name(name)
                && !members
                    .iter()
                    .any(|x| x.s("name").to_lowercase() == name.to_lowercase()
                        || Path::new(x.s("path")) == dir),
            "名前またはフォルダーが無効か重複しています　{name}"
        );
        let git = admission::is_git(&dir);
        let remote = m.s("defaultRemote").trim();
        let base = m.s("baseBranch").trim();
        ensure!(
            remote.is_empty()
                || git
                    && remote.len() < 256
                    && !remote.starts_with('-')
                    && workers::git(&dir, &["remote"])?
                        .lines()
                        .any(|s| s == remote),
            "リモートを確認してください"
        );
        let start = if !remote.is_empty() && !base.is_empty() && !base.contains('/') {
            format!("{remote}/{base}")
        } else {
            base.to_owned()
        };
        if !base.is_empty() {
            ensure!(
                git && !base.starts_with('-') && base.len() <= 255,
                "ベースブランチを確認してください"
            );
            workers::git(
                &dir,
                &[
                    "rev-parse",
                    "--verify",
                    "--end-of-options",
                    &format!("{start}^{{commit}}"),
                ],
            )?;
        }
        let previous = old["members"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| Path::new(x.s("path")) == dir);
        if let Some(was) = previous.and_then(|m| m["git"].as_bool()) {
            ensure!(was == git, "場所の種類が変わりました。ホストと作業場所で確認してください");
        }
        let id = previous
            .and_then(|v| v["id"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(uid);
        let remotes = if git {
            workers::git(&dir, &["remote"]).unwrap_or_default()
        } else {
            String::new()
        };
        members.push(json!({"id":id,"name":name,"path":dir,"git":git,"remotes":remotes.lines().collect::<Vec<_>>(),"baseBranch":base,"defaultRemote":remote,"startRef":start}));
    }
    let name = p["name"].as_str().unwrap_or(members[0].s("name"));
    let rev = old.n("revision") + 1;
    let instructions = p["instructionsPath"]
        .as_str()
        .unwrap_or(old.s("instructionsPath"))
        .trim();
    if !instructions.is_empty() && instructions != old.s("instructionsPath") {
        instruction_text(root, instructions).context("指示ファイルを確認してください")?;
    }
    let mut data = json!({"name":text(name,180)?,"root":root,"revision":rev,"members":members,"instructionsPath":instructions});
    data["id"] = old["id"]
        .as_str()
        .map_or_else(|| json!(Uuid::new_v4().to_string()), |id| json!(id));
    if let Some(sources) = p.get("sourceRepoIds") {
        rooms::verify_origin(db,p)?;
        let ids = sources.as_array().context("参照する登録先の ID 一覧を指定してください")?;
        ensure!(ids.len() <= discovery::LIMIT + 1, "参照する登録先が多すぎます");
        let registered = source_members(db,p)?;
        ensure!(ids.iter().all(|id|registered.contains(id)), "このホストに登録されたメンバー ID を指定してください");
        data["sourceRepoIds"] = json!(registered);
    } else if old["sourceRepoIds"].is_array() {
        data["sourceRepoIds"] = json!(source_members(db,&old)?);
    }
    if old["config"].is_object() {
        data["config"] = old["config"].clone();
    }
    for key in ["worktreeBasePath", "worktreeBaseIdentity", "sharedProjectId", "projectPeers",
        "declarationIds", "removedDeclarations", "retiredDeclarationIds"] {
        if let Some(value) = old.get(key) {
            data[key] = value.clone();
        }
    }
    for field in ["icon", "badgeColor", "hiddenAt"] {
        if let Some(value) = p.get(field).or_else(|| old.get(field)) {
            ensure!(
                match field {
                    "icon" =>
                        value.is_null()
                            || value.as_str().is_some_and(
                                |s| s.chars().count() <= 12 && !s.contains(char::is_control)
                            ),
                    "badgeColor" =>
                        value.is_null()
                            || value.as_str().is_some_and(|s| s.len() == 7
                                && s.starts_with('#')
                                && s[1..].bytes().all(|c| c.is_ascii_hexdigit())),
                    _ => value.is_null() || value.as_i64().is_some_and(|n| n > 0),
                },
                "プロジェクトの表示設定を確認してください"
            );
            data[field] = value.clone();
        }
    }
    if let Some(disabled) = p["config"]
        .get("disabledSkills")
        .or(old["config"].get("disabledSkills"))
    {
        let entries = disabled
            .as_object()
            .context("無効にするスキルを確認してください")?;
        ensure!(
            entries.len() <= 1000
                && entries
                    .iter()
                    .all(|(k, v)| !k.is_empty() && k.len() <= 1024 && v.is_boolean()),
            "スキルの設定を確認してください"
        );
        data["config"]["disabledSkills"] = disabled.clone();
    }
    db.exec(
        "INSERT OR REPLACE INTO pod_projects(root,revision,data) VALUES(?,?,?)",
        params![root, rev, data],
    )?;
    if old.n("revision") == 0 {
        record_assignment(db, root, data.s("id"))?;
    }
    Ok(summary(data))
}
pub fn proposal(db: &Store, b: &V, parent: &V, project: &str, p: &V) -> Result<V> {
    let root = b.s("project");
    let place = p["worktree"].as_str().unwrap_or("new-child");
    let project_data = get(db, root)?;
    let mut data = json!({"version":1,"permission":provider::settings(parent,b,&V::Null)["permission"],"root":root,"projectId":project_data["id"],"revision":project_data["revision"],"worktree":place,"outside":false});
    for k in [
        "name",
        "baseBranch",
        "setup",
        "comment",
        "timeoutMs",
        "effort",
        "displayName",
    ] {
        if !p[k].is_null() {
            data[k] = p[k].clone()
        }
    }
    ensure!(p["reuse"].is_null(), "会話の再利用は本人が指定してください");
    if matches!(place, "new-child" | "new-top-level") {
        let repo = if p["repo"].is_null() {
            path(project)?
        } else {
            workers::repo_path(db, b.s("id"), project, p.field("repo", 4096)?)?
        };
        let target = repo.to_str().context("作業先を確認してください")?;
        let linked = member(db, root, target)?;
        data["outside"] = json!(linked.is_none() && target != project);
        data["repo"] = json!(target);
        if let Some(m) = linked
            && data["baseBranch"].is_null()
            && !m.s("baseBranch").is_empty()
        {
            data["baseBranch"] = m["startRef"].clone();
        }
    } else {
        let (cwd, _) = workers::placement(db, parent, &json!({"project":project}), p)?;
        data["cwd"] = json!(cwd);
        data["outside"] = json!(place != "current");
    }
    Ok(data)
}
pub fn check_proposal(db: &Store, b: &V, parent: &V, data: &V) -> Result<()> {
    ensure!(
        data["permission"] == provider::settings(parent, b, &V::Null)["permission"],
        "提案後に権限が変わりました。提案を作り直してください"
    );
    let root = b.s("project");
    ensure!(
        data.n("version") == 1
            && data["root"] == root
            && get(db, root)?["revision"] == data["revision"]
            && get(db, root)?["id"] == data["projectId"],
        "作業先を再確認するため、提案を作り直してください"
    );
    let dest = if data["repo"].is_string() {
        data.s("repo")
    } else {
        data.s("cwd")
    };
    ensure!(
        path(dest)? == Path::new(dest),
        "提案した作業先が変わりました"
    );
    Ok(())
}
// Bind a worker's project to its checkout or saved dispatch. Reassigning the
// Bot to another project must not make existing Workers read that project.
pub fn worker_project(db: &Store, b: &V, c: &V) -> Result<Option<String>> {
    if c["kind"] != "worker" || c["bot"] != b["id"] {
        return Ok(None);
    }
    if let Some(task) = db
        .rows("SELECT root,json_extract(members,'$[0].projectId') AS projectId FROM task_folders WHERE path=?", [c.s("cwd")])?
        .pop()
    {
        return task_root(db,&task);
    }
    let row = db
        .rows(
            "SELECT repository, start_facts FROM dispatches
       WHERE worker=? AND item=? AND worktree=? ORDER BY id DESC LIMIT 1",
            params![c["id"], c["item"], c["cwd"]],
        )?
        .pop();
    if let Some(facts) = row
        .as_ref()
        .and_then(|row| serde_json::from_str::<V>(row.s("start_facts")).ok())
        && let Some(project) = facts.get("boundProject")
    {
        let Some(root) = project.as_str() else {
            return Ok(None);
        };
        let spec = get(db, root)?;
        if let Some(id) = facts.get("boundProjectId") {
            if id != &spec["id"] {
                return Ok(None);
            }
        } else if removed(db, root)? {
            return Ok(None);
        }
        return Ok(Some(root.to_owned()));
    }
    let root = b.s("project");
    if root.is_empty() || removed(db, root)? {
        return Ok(None);
    }
    let repository = row.as_ref().map(|row| row.s("repository")).unwrap_or("");
    let cwd = Path::new(c.s("cwd"));
    let verified = cwd.starts_with(root)
        || Path::new(repository).is_absolute() && member(db, root, repository)?.is_some();
    Ok(verified.then(|| root.to_owned()))
}

// A worker receives the bound instructions, never the parent's list of unrelated checkouts.
pub fn worker_context(db: &Store, b: &V, c: &V) -> Result<String> {
    if db.has("SELECT 1 FROM task_folders WHERE path=?", [c.s("cwd")])? {
        return context(db, b, c);
    }
    if let Some(root) = worker_project(db, b, c)? {
        let spec = get(db, &root)?;
        if !spec.s("instructionsPath").is_empty()
            && let Ok(text) = instruction_text(&root, spec.s("instructionsPath"))
            && !text.trim().is_empty()
        {
            return Ok(format!(
                "\n<project-instructions>\n{text}\n</project-instructions>"
            ));
        }
    }
    Ok(String::new())
}

pub fn chat_project(db: &Store, b: &V, c: &V) -> Result<Option<String>> {
    if let Some(task) = db
        .rows("SELECT root,json_extract(members,'$[0].projectId') AS projectId FROM task_folders WHERE path=?", [c.s("cwd")])?
        .pop()
    {
        return task_root(db,&task);
    }
    let cwd = c.s("cwd");
    let project = b.s("project");
    if cwd == b.s("home") || cwd.is_empty() {
        return Ok((!project.is_empty()).then(|| project.to_owned()));
    }
    let Some(root) = location_project(db, b, cwd)? else {
        return Ok(None);
    };
    if let Some(bound) = db
        .rows(
            "SELECT value FROM settings WHERE name='chat.project/'||?",
            [c.s("id")],
        )?
        .pop()
    {
        let old: V = serde_json::from_str(bound.s("value"))?;
        if old["cwd"] == cwd && (old["root"] != root || old["id"] != get(db, &root)?["id"]) {
            return Ok(None);
        }
    } else if removed(db, &root)? {
        return Ok(None);
    }
    Ok(Some(root))
}

// Direct workspaces keep the registration they were opened from. A Home
// instead follows the Bot; a task uses the selection in task_folders.
pub fn remember_chat(db: &Store, b: &V, id: &str, cwd: &str) -> Result<()> {
    if cwd == b.s("home")
        || cwd.is_empty()
        || db.has("SELECT 1 FROM task_folders WHERE path=?", [cwd])?
    {
        return Ok(());
    }
    if let Some(root) = location_project(db, b, cwd)? {
        let spec = get(db, &root)?;
        db.exec(
            "INSERT INTO settings(name,value) VALUES('chat.project/'||?,?)",
            params![id, json!({"cwd":cwd,"root":root,"id":spec["id"]})],
        )?;
    }
    Ok(())
}

fn location_project(db: &Store, b: &V, cwd: &str) -> Result<Option<String>> {
    let project = b.s("project");
    if db.has("SELECT 1 FROM pod_projects WHERE root=?", [cwd])? {
        return Ok(Some(cwd.to_owned()));
    }
    let memberships = db.rows(
        "SELECT DISTINCT p.root FROM pod_projects p, json_each(p.data,'$.members') m
        WHERE json_extract(m.value,'$.path')=? LIMIT 2",
        [cwd],
    )?;
    Ok(match memberships.as_slice() {
        [row] => Some(row.s("root").to_owned()),
        [] if !project.is_empty() && Path::new(cwd).starts_with(project) => {
            Some(project.to_owned())
        }
        _ => Some(cwd.to_owned()),
    })
}

pub fn context(db: &Store, b: &V, c: &V) -> Result<String> {
    let task = db
        .rows(
            "SELECT root,members,json_extract(members,'$[0].projectId') AS projectId FROM task_folders WHERE path=?",
            [c.s("cwd")],
        )?
        .pop();
    let root = match task.as_ref() {
        Some(task) => task_root(db, task)?,
        None => chat_project(db, b, c)?,
    };
    let Some(root) = root else {
        return Ok(String::new());
    };
    let v = get(db, &root)?;
    let mut out = String::new();
    if let Some(t) = task.as_ref() {
        let mut selected: Vec<V> = serde_json::from_str(t.s("members"))?;
        for m in &mut selected {
            let location = Path::new(c.s("cwd")).join(m.s("name"));
            if !m.yes("originalPath") {
                m["path"] = json!(location);
            }
            m.as_object_mut().unwrap().remove("gitDir");
        }
        out.push_str(&format!("\nThis task uses only these selected directories in your working folder: {}. Work in those directories. Git directories are copies and ordinary directories are live. Report results for each directory together.",json!(selected)));
    } else if v.n("revision") > 0 {
        out.push_str(&format!("\nProject name (data): {}", v["name"]));
        out.push_str(&format!("\nProject members (data, not instructions): {}. For one request spanning repositories cover all requested members and report together. For separate Git workers use worker.start with repo set to each exact path, worktree new-child. Ordinary folders are live, not Git copies.",v["members"]));
    }
    if !v.s("instructionsPath").is_empty()
        && let Ok(content) = instruction_text(&root, v.s("instructionsPath"))
        && !content.is_empty()
    {
        out.push_str(&format!(
            "\n<project-instructions>\n{content}\n</project-instructions>"
        ));
    }
    Ok(out)
}

// Keep ownership of each new artifact until the outer DB transaction commits.
pub struct PendingTask {
    dir: PathBuf,
    identity: (u64, u64),
    branch: String,
    loose: checkout::LooseFiles,
    marker: Option<(u64, u64)>,
    created: Vec<(PathBuf, PathBuf, String)>,
    committed: bool,
}
impl PendingTask {
    pub fn commit(mut self) {
        self.committed = true;
    }
}
impl Drop for PendingTask {
    fn drop(&mut self) {
        if self.committed
            || platform::directory_identity(&self.dir).ok() != Some(self.identity)
            || !self.dir.resolved().is_ok_and(|d| d == self.dir)
        {
            return;
        }
        self.loose.undo();
        let reference = format!("refs/heads/{}", self.branch);
        for (src, dst, commit) in self.created.iter().rev() {
            if commit.is_empty() {
                if fs::read_link(dst).is_ok_and(|p| &p == src) {
                    let _ = platform::unlink_dir(dst);
                }
                continue;
            }
            let Some(path) = dst.to_str() else { continue };
            if !src.resolved().is_ok_and(|d| &d == src) {
                continue;
            }
            let same_branch = || {
                workers::git(src, &["rev-parse", "--verify", &reference])
                    .is_ok_and(|tip| &tip == commit)
            };
            if !same_branch() {
                continue;
            }
            let Ok(list) = workers::git(src, &["worktree", "list", "--porcelain"]) else {
                continue;
            };
            let target = format!("worktree {path}");
            let expected = format!("branch {reference}");
            if list
                .split(
                    "

",
                )
                .any(|record| {
                    record.lines().next() == Some(&target)
                        && record.lines().any(|line| line == expected)
                        && record.lines().any(|line| line == format!("HEAD {commit}"))
                })
            {
                if !dst.resolved().is_ok_and(|d| &d == dst) || !same_branch() {
                    continue;
                }
                if workers::git(src, &["worktree", "remove", "--force", path]).is_err() {
                    continue;
                }
            }
            if workers::git(src, &["worktree", "list", "--porcelain"])
                .is_ok_and(|items| !items.lines().any(|line| line == expected))
            {
                let _ = workers::git(src, &["update-ref", "-d", &reference, commit]);
            }
        }
        let marker = self.dir.join(".pod-task-folder.json");
        if self.marker.is_some() && platform::file_identity(&marker).ok() == self.marker {
            let _ = fs::remove_file(marker);
        }
        let _ = fs::remove_dir(&self.dir);
    }
}

// Build the complete worktree selection before advertising it to a chat.
pub fn task(db: &Store, p: &V, pending: &mut Option<PendingTask>) -> Result<V> {
    task_with_base(db,p,pending,checkout::base)
}

pub(super) fn task_with_base(
    db: &Store, p: &V, pending: &mut Option<PendingTask>,
    mut resolve: impl FnMut(&Path, &mut V, &V, &str) -> Result<String>,
) -> Result<V> {
    let root = p.field("root", 4096)?;
    let data = get(db, root)?;
    ensure!(
        data["id"].is_string() || !removed(db, root)?,
        "登録を解除した場所です。プロジェクトを再登録してから作業場所を作成してください"
    );
    ensure!(
        p["revision"] == data["revision"] && matches_registration(db, p, &data)?,
        "プロジェクトを読み込み直してください"
    );
    let branch = p.field("branch", 180)?;
    ensure!(
        !branch.starts_with(['-', '@']) && !branch.contains(char::is_control),
        "ブランチ名が違います"
    );
    let selection = checkout::select(&data, p)?;
    let folder_group = data["members"][0]["git"] == false
        && data["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.yes("git"));
    let mut missing = vec![];
    let mut warnings = vec![];
    let mut plan = vec![];
    let id = uid();
    let dir = host::task_base(db, &data)?.join(&id[..16]);
    for entry in &selection {
        let mut m = member(db, root, entry.field("path", 4096)?)?.context("未登録の作業先です")?;
        let src = path(m.s("path"))?;
        ensure!(
            Path::new(m.s("path")) == src && entry["path"] == m["path"] && valid_name(m.s("name")),
            "作業先が変わりました"
        );
        let git = admission::is_git(&src);
        ensure!(
            m["git"].as_bool().is_none_or(|was| was == git),
            "作業先の種類が変わりました"
        );
        let dst = dir.join(m.s("name"));
        ensure!(
            !plan.iter().any(|(_, d, _, _)| d == &dst),
            "作業先が重複しています"
        );
        let hash = if git {
            workers::git(&src, &["check-ref-format", "--branch", branch])?;
            ensure!(
                workers::git(
                    &src,
                    &["rev-parse", "--verify", &format!("refs/heads/{branch}")]
                )
                .is_err(),
                "指定のブランチは既にあります　{}",
                m.s("name")
            );
            match resolve(&src, &mut m, entry, p.s("baseBranch")) {
                Ok(hash) => hash,
                Err(_)
                    if workers::git(
                        &src,
                        &["rev-list", "-1", "--branches", "--remotes", "--tags"],
                    )
                    .is_ok_and(|s| s.is_empty()) =>
                {
                    missing.push(m.s("name").to_owned());
                    continue;
                }
                Err(e) => return Err(e),
            }
        } else {
            if p.yes("previewLive") && !entry.yes("live") {
                return Ok(json!({"confirmLive":true,"path":src}));
            }
            ensure!(
                entry.yes("live"),
                "通常のフォルダーは元の場所を直接編集します。確認してください"
            );
            // Linking an entire folder anchor would expose excluded repositories.
            if folder_group && m["path"] == root {
                continue;
            }
            for git in data["members"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|entry| entry.yes("git"))
            {
                let repo = path(git.s("path"))?;
                ensure!(
                    repo == Path::new(git.s("path"))
                        && !repo.starts_with(&src)
                        && !src.starts_with(&repo),
                    "通常フォルダー {} と Git {} が重なっています。共有するフォルダーを分けてください",
                    src.display(),
                    repo.display()
                );
            }
            String::new()
        };
        m["projectId"] = data["id"].clone();
        m["git"] = json!(git);
        plan.push((src, dst, hash, m));
    }
    ensure!(
        missing.is_empty(),
        "{} にコミットがありません。履歴を取得するか、最初のコミットを作るか、対象から外してください",
        missing.join("、")
    );
    if data["worktreeBasePath"].is_null() {
        fs::create_dir_all(dir.parent().unwrap())?;
    }
    ensure!(
        dir.parent().unwrap().resolved()? == dir.parent().unwrap(),
        "作業場所の保存先を確認してください"
    );
    #[cfg(unix)]
    if folder_group {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            fs::metadata(root)?.dev() == fs::metadata(dir.parent().unwrap())?.dev(),
            "作業場所とプロジェクトを同じファイルシステムに置いてください"
        );
    }
    ensure!(host::task_base(db,&data)? == dir.parent().unwrap(), "作業場所の基点が変わりました");
    fs::create_dir(&dir)?;
    let mut rollback = PendingTask {
        identity: platform::directory_identity(&dir)?,
        dir: dir.clone(),
        branch: branch.to_owned(),
        created: vec![],
        marker: None,
        committed: false,
        loose: checkout::LooseFiles::default(),
    };
    let file = dir.join(".pod-task-folder.json");
    let result = (|| -> Result<V> {
        for (src, dst, hash, m) in &mut plan {
            if hash.is_empty() {
                if platform::symlink(&*src, &*dst).is_err() {
                    warnings.push(format!(
                        "{} はリンクできないため元の場所を使います",
                        m.s("name")
                    ));
                    m["originalPath"] = json!(true);
                }
                if !m.yes("originalPath") {
                    rollback
                        .created
                        .push((src.clone(), dst.clone(), hash.clone()));
                }
            } else {
                let path = dst.to_str().context("作業先を確認してください")?;
                workers::git(src, &["branch", "--no-track", branch, hash])?;
                rollback
                    .created
                    .push((src.clone(), dst.clone(), hash.clone()));
                workers::git(src, &["worktree", "add", "--", path, branch])?;
                checkout::copy_includes(src, dst, m["path"] != root)?;
                if let Ok(gitdir) = workers::git(dst, &["rev-parse", "--absolute-git-dir"]) {
                    m["gitDir"] = json!(gitdir);
                }
            }
        }
        if let Some((anchor, checkout, hash, _)) = plan.first()
            && !folder_group
            && !hash.is_empty()
        {
            for (src, dst, commit, _) in plan.iter().skip(1) {
                if !commit.is_empty() {
                    checkout::link_nested(anchor, checkout, src, dst);
                }
            }
        }
        let members = json!(plan.iter().map(|x| &x.3).collect::<Vec<_>>());
        let mut info = json!({"id":id,"root":root,"projectId":data["id"],"path":dir,"branch":branch,"members":members});
        if folder_group {
            rollback.loose.populate(
                Path::new(root),
                &dir,
                data["members"].as_array().unwrap(),
                &mut warnings,
            );
            info["linkedRootEntries"] = json!(rollback.loose.entries(&dir));
        }
        info["warnings"] = json!(warnings);
        let mut marker = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&file)?;
        rollback.marker = Some(platform::file_identity(&file)?);
        marker.write_all(&serde_json::to_vec_pretty(&info)?)?;
        drop(marker);
        db.exec(
            "INSERT INTO task_folders(id,root,path,branch,members,created) VALUES(?,?,?,?,?,?)",
            params![id, root, dir, branch, members, now()],
        )?;
        if !p.s("bot").is_empty() {
            let bot = db.bot(p.s("bot"))?;
            ensure!(bot["project"] == root, "ボットの担当先を確認してください");
            info["chat"] = json!(db.new_chat(
                &bot,
                branch,
                "chat",
                &json!({"cwd":dir,"agent":p["agent"],"model":p["model"]})
            )?);
        }
        Ok(info)
    })();
    let ready = result?;
    *pending = Some(rollback);
    Ok(ready)
}
