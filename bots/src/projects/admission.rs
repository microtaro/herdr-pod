//! Filesystem operations run on the selected host, outside the SQLite writer lock.
use super::*;

pub(super) fn is_git(dir: &Path) -> bool {
    dir.join(".git")
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() || m.is_dir())
}

fn scan(root: &Path) -> Result<Vec<PathBuf>> {
    let mut todo = vec![(root.to_owned(), 0)];
    let mut repos = vec![];
    let mut seen = 0usize;
    while let Some((parent, depth)) = todo.pop() {
        let entries = match fs::read_dir(&parent) {
            Ok(entries) => entries,
            Err(_) if depth > 0 => continue,
            Err(e) => return Err(e.into()),
        };
        for entry in entries.flatten() {
            seen += 1;
            ensure!(
                seen <= 50000,
                "このフォルダーは大きいため、範囲を絞ってください"
            );
            if !entry.file_type().is_ok_and(|t| t.is_dir())
                || matches!(
                    entry.file_name().to_str(),
                    Some(".git" | "node_modules" | "target")
                )
            {
                continue;
            }
            let dir = entry.path();
            if dir.resolved().ok().as_deref() != Some(&dir) || !dir.starts_with(root) {
                continue;
            }
            if is_git(&dir) {
                repos.push(dir);
                ensure!(
                    repos.len() <= 512,
                    "リポジトリが多いため、範囲を絞ってください"
                );
            } else if depth < 8 {
                todo.push((dir, depth + 1));
            }
        }
    }
    repos.sort();
    Ok(repos)
}

pub fn inspect(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    if p.yes("capabilities") {
        return Ok(json!({"git":platform::program("git").is_some()}));
    }
    let root = path(p.field("root", 4096)?)?;
    let git = is_git(&root);
    let children = if git { vec![] } else { scan(&root)? };
    let worktrees = git
        .then(|| workers::git(&root, &["worktree", "list", "--porcelain"]).ok())
        .flatten();
    Ok(json!({"root":root,"git":git,"nested":children,"worktrees":worktrees}))
}

// Only remove the metadata just initialized in an empty folder, never a user's checkout.
fn initialize(dir: &Path) -> Result<()> {
    let init = workers::git(dir, &["init"]).context("Git を初期化できませんでした")?;
    if let Err(e) = workers::git(dir, &["commit", "--allow-empty", "-m", "Initial commit"]) {
        let metadata = dir.join(".git");
        if init.starts_with("Initialized ")
            && metadata.symlink_metadata().is_ok_and(|m| m.is_dir())
            && workers::git(
                dir,
                &[
                    "cat-file",
                    "--batch-all-objects",
                    "--batch-check=%(objecttype) %(objectsize)",
                ],
            )
            .is_ok_and(|rows| rows.lines().all(|r| r == "tree 0"))
        {
            let _ = fs::remove_dir_all(metadata);
        }
        if ["user.email", "user.name", "Please tell me who you are"]
            .iter()
            .any(|k| e.to_string().contains(k))
        {
            bail!("Git の user.name と user.email を設定してください");
        }
        return Err(e.context("最初のコミットを作成できませんでした"));
    }
    Ok(())
}

fn clone_https(parent: &Path, name: &str, url: &str) -> Result<()> {
    ensure!(
        url.len() <= 2048
            && regex::Regex::new(r"^https://[A-Za-z0-9][A-Za-z0-9.-]*(:[0-9]+)?/[^\s?#\\]+$")?
                .is_match(url)
            && !url.contains(char::is_control),
        "認証情報を含まない HTTPS URL を指定してください"
    );
    let result = Command::new("git")
        .current_dir(parent)
        .args([
            "-c",
            "protocol.allow=never",
            "-c",
            "protocol.https.allow=always",
            "clone",
            "--",
            url,
            name,
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()?;
    ensure!(
        result.status.success(),
        "複製できませんでした。URL と保存先を確認してください"
    );
    Ok(())
}

pub fn create(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    let parent = path(p.field("parent", 4096)?)?;
    let name = p.field("name", 140)?.trim();
    ensure!(valid_name(name), "プロジェクト名を確認してください");
    let kind = p.s("kind");
    ensure!(
        matches!(kind, "git" | "folder" | "clone"),
        "プロジェクトの種類を選んでください"
    );
    let target = parent.join(name);
    let root = target.to_str().context("保存先を確認してください")?;
    let existing = get(db, root)?;
    if existing.n("revision") > 0 {
        ensure!(
            kind != "clone" && path(root)? == target,
            "この保存先は登録済みです"
        );
        return Ok(json!({"project":summary(existing),"existing":true}));
    }
    let existed = match target.symlink_metadata() {
        Ok(m) => {
            ensure!(
                kind != "clone" && m.is_dir() && fs::read_dir(&target)?.next().is_none(),
                "既存のファイルや空でないフォルダーには作成できません"
            );
            true
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e.into()),
    };
    if kind == "clone" {
        clone_https(&parent, name, p.field("url", 2048)?.trim())?;
    } else {
        if !existed {
            fs::create_dir(&target)?;
        }
        if kind == "git"
            && let Err(e) = initialize(&target)
        {
            if !existed {
                let _ = fs::remove_dir(&target);
            }
            return Err(e);
        }
    }
    ensure!(
        path(root)? == target && is_git(&target) == (kind != "folder"),
        "作成場所を確認してください"
    );
    db.call("project.register", &json!({"root":root,"expectedRoot":p["expectedRoot"],"expectedEnvironment":p["expectedEnvironment"]}))
}

pub fn register(db: &Store, p: &V) -> Result<V> {
    let base = path(p.field("root", 4096)?)?;
    let root = base.to_str().context("場所を確認してください")?;
    let old = get(db, root)?;
    ensure!(
        p.get("expectedProject").is_none_or(|id| id == &old["id"]),
        "プロジェクトの登録が変わりました"
    );
    let mut members = old["members"]
        .as_array()
        .context("プロジェクトを確認してください")?
        .clone();
    let before = members.len();
    if let Some(nested) = p.get("nested") {
        let dirs = nested.as_array().context(" Git の一覧を確認してください")?;
        ensure!(
            dirs.len() <= 64 && !is_git(&base),
            "通常フォルダーのリポジトリを選んでください"
        );
        for child in dirs {
            let child = path(child.as_str().context("場所を確認してください")?)?;
            ensure!(
                child != base && child.starts_with(&base) && is_git(&child),
                "配下の Git を選んでください"
            );
            if !members.iter().any(|m| Path::new(m.s("path")) == child) {
                members.push(json!({"path":child}));
            }
        }
    }
    if old.n("revision") > 0 && before == members.len() {
        return Ok(json!({"project":summary(old),"existing":true}));
    }
    ensure!(
        old.n("revision") == 0 || p["revision"] == old["revision"],
        "登録が更新されました。再度選んでください"
    );
    let result = change(db, "project.save", &{
        let mut save =
            json!({"root":root,"revision":old["revision"],"members":members,"name":old["name"]});
        if let Some(id) = p.get("expectedProject") {
            save["expectedProject"] = id.clone();
        }
        save
    })?;
    Ok(json!({"project":result,"existing":false}))
}

// A standalone record describes a collection. It does not register a filesystem
// root, authorize a checkout, or inherit any Bot's tools or environment.
pub(super) fn standalone(db: &Store, op: &str, p: &V) -> Result<V> {
    ensure!(
        p.get("root").is_none() && p.get("parent").is_none(),
        "独立プロジェクトにはフォルダーを指定できません"
    );
    match op {
        "project.list" => {
            let mut out = vec![];
            for row in db.rows(
                "SELECT value FROM settings WHERE name GLOB 'project.record/*' ORDER BY rowid",
                [],
            )? {
                out.push(serde_json::from_str::<V>(row.s("value"))?);
            }
            Ok(json!(out))
        }
        "project.create" => {
            let name = p.field("displayName", 180)?.trim();
            let id = match p.get("id") {
                Some(v) => v
                    .as_str()
                    .context("プロジェクト ID を確認してください")?
                    .trim(),
                None => "",
            };
            let id = if id.is_empty() {
                format!("proj_{}", Uuid::new_v4())
            } else {
                text(id, 128)?.to_owned()
            };
            ensure!(!id.contains(['/', '\\']) && !id.contains(char::is_control) &&
                registered_path(db,&id)?.is_none() &&
                !db.has("SELECT 1 FROM settings WHERE name='project.record/'||?1
                    UNION SELECT 1 FROM bots WHERE id=?1 UNION SELECT 1 FROM workspaces WHERE space=?1",[&id])?,
                "プロジェクト ID が不正または登録済みです");
            let color = p["badgeColor"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("#64748b");
            ensure!(
                color.len() == 7
                    && color.starts_with('#')
                    && color[1..].bytes().all(|c| c.is_ascii_hexdigit()),
                "表示色を確認してください"
            );
            let mut sources = vec![];
            let mut members = vec![];
            if let Some(rows) = p.get("members") {
                let rows = rows.as_array().context("メンバー一覧を指定してください")?;
                ensure!(rows.len() <= 64, "作業先は64件までです");
                let mut seen = std::collections::HashSet::new();
                for row in rows {
                    let key = row.field("id", 128)?.trim();
                    let title = row.field("displayName", 180)?.trim();
                    ensure!(
                        seen.insert(key) && matches!(row.s("kind"), "git" | "folder"),
                        "メンバーの ID または種類を確認してください"
                    );
                    let mut member = json!({"id":key,"displayName":title,"kind":row["kind"]});
                    for field in [
                        "repoId",
                        "sourcePath",
                        "sourceHostId",
                        "defaultRemote",
                        "defaultBaseBranch",
                        "relativePath",
                        "description",
                    ] {
                        if let Some(value) = row.get(field) {
                            let value = value
                                .as_str()
                                .context("メンバーの指定を確認してください")?
                                .trim();
                            if value.is_empty() {
                                continue;
                            }
                            member[field] = json!(text(value, 4096)?);
                            if field == "repoId" && !sources.contains(&value) {
                                sources.push(value);
                            }
                        }
                    }
                    members.push(member);
                }
            }
            ensure!(
                p.get("config").is_none() && p.get("repoIcon").is_none(),
                "独立プロジェクトの実行設定とアイコンは未対応です"
            );
            let stamp = now();
            let mut data = json!({"id":id,"displayName":name,"badgeColor":color,"isStandalone":true,"sourceRepoIds":sources,
                "members":members,"configUpdatedAt":stamp,"createdAt":stamp,"updatedAt":stamp});
            if let Some(code) = p.get("shortCode") {
                let code = code.as_str().context("略称を確認してください")?.trim();
                if !code.is_empty() {
                    data["shortCode"] = json!(text(code, 64)?.to_uppercase());
                }
            }
            db.exec(
                "INSERT INTO settings(name,value) VALUES('project.record/'||?,?)",
                params![id, data],
            )?;
            Ok(json!({"project":data}))
        }
        "project.remove" => {
            let id = p.field("projectId", 128)?.trim();
            ensure!(
                registered_path(db, id)?.is_none(),
                "フォルダー由来の登録はプロジェクト設定から削除してください"
            );
            let Some(row) = db
                .rows(
                    "SELECT value FROM settings WHERE name='project.record/'||?",
                    [id],
                )?
                .pop()
            else {
                return Ok(json!({"removed":false}));
            };
            let data: V = serde_json::from_str(row.s("value"))?;
            ensure!(
                data["isStandalone"] == true
                    && data["id"] == id
                    && p.get("expectedCreatedAt")
                        .is_none_or(|v| v == &data["createdAt"]),
                "独立プロジェクトを確認してください"
            );
            db.exec("DELETE FROM settings WHERE name='project.record/'||?", [id])?;
            Ok(json!({"removed":true,"project":data}))
        }
        _ => bail!("独立プロジェクトの操作を確認してください"),
    }
}
