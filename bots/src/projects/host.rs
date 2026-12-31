//! The desktop pairs registrations explicitly. Local IDs still own all access,
//! paths, chats and credentials. A peer ID only addresses declaration updates.
use super::*;

fn validate_base(project: &V, value: &str) -> Result<PathBuf> {
    let base = path(value)?;
    ensure!(
        base == Path::new(value)
            && !fs::metadata(&base)?.permissions().readonly()
            && project["members"]
                .as_array()
                .unwrap()
                .iter()
                .all(|member| !base.starts_with(member.s("path"))),
        "作業場所にはプロジェクト外の書き込み可能な実フォルダーを選んでください"
    );
    Ok(base)
}

pub(super) fn task_base(db: &Store, project: &V) -> Result<PathBuf> {
    let Some(value) = project["worktreeBasePath"].as_str() else {
        return Ok(db.root.join("tasks"));
    };
    let base = validate_base(project, value)?;
    ensure!(
        project["worktreeBaseIdentity"] == json!(platform::directory_identity(&base)?),
        "作業場所の基点が変わりました。設定を開き直してください"
    );
    Ok(base)
}

fn checked_kind(next: &str, kind: &str) -> Result<(PathBuf, bool)> {
    let dir = path(next)?;
    ensure!(
        dir.to_str() == Some(next),
        "リンクを経由しない絶対パスで指定してください"
    );
    let git = match kind {
        "git" => true,
        "folder" => false,
        _ => bail!("Git またはフォルダーを指定してください"),
    };
    ensure!(
        git == admission::is_git(&dir),
        "実際のフォルダーと種類が違います"
    );
    if git {
        let top = workers::git(&dir, &["rev-parse", "--show-toplevel"])?;
        ensure!(
            path(top.trim_end())? == dir,
            "Git のルートを指定してください"
        );
    }
    Ok((dir, git))
}

fn update_member(member: &mut V, dir: &Path, git: bool, moved: bool) -> Result<()> {
    let remotes = if git {
        workers::git(dir, &["remote"])?
    } else {
        String::new()
    };
    if moved {
        member["id"] = json!(uid());
    }
    member["path"] = json!(dir);
    member["git"] = json!(git);
    member["remotes"] = json!(remotes.lines().collect::<Vec<_>>());
    for key in ["baseBranch", "defaultRemote", "startRef"] {
        member[key] = json!("");
    }
    Ok(())
}

fn member_kind(p: &V, project: &mut V) -> Result<()> {
    let id = p.field("memberId", 128)?;
    let next = p.field("memberPath", 4096)?;
    let member = project["members"]
        .as_array_mut()
        .context("登録を確認してください")?
        .iter_mut()
        .skip(1)
        .find(|m| m["id"] == id && m["path"] == next)
        .context("変更するメンバーを選び直してください")?;
    let (dir, git) = checked_kind(next, p.s("kind"))?;
    ensure!(member["git"] != git, "種類はすでに同じです");
    update_member(member, &dir, git, false)
}

fn setup(db: &Store, p: &V, project: &mut V) -> Result<()> {
    let root = p.field("root", 4096)?;
    let next = p.field("path", 4096)?;
    let (dir, git) = checked_kind(next, p.s("kind"))?;
    let moved = root != next;
    let primary = &project["members"][0];
    if moved {
        ensure!(
            !db.has("SELECT 1 FROM pod_projects WHERE root=?1
                UNION ALL SELECT 1 FROM bots WHERE project IN (?1,?2)
                UNION ALL SELECT 1 FROM bots b,json_each(b.preferences,'$.skillProjects') link
                    WHERE link.value IN (?1,?2,?3,?4)
                UNION ALL SELECT 1 FROM task_folders WHERE root IN (?1,?2) OR path=?1
                UNION ALL SELECT 1 FROM dispatches WHERE state IN ('running','waiting')
                    AND json_valid(start_facts) AND json_extract(start_facts,'$.boundProject') IN (?1,?2)
                UNION ALL SELECT 1 FROM settings WHERE name='host.mcp.project/'||?3",
                params![next,root,project["id"],primary["id"]])?
                && project["members"].as_array().unwrap().iter().skip(1).all(|m| Path::new(m.s("path")) != dir)
                && project["sharedProjectId"].is_null()
                && project.s("instructionsPath").is_empty()
                && ["envVars","bindings"].iter().all(|key|project["config"][*key].as_object().is_none_or(|v|v.is_empty())),
            "既存の登録、ボット、作業場所、接続や環境設定を確認してください。使用中のプロジェクトは移せません"
        );
    }
    if moved || primary["git"] != git {
        update_member(&mut project["members"][0], &dir, git, moved)?;
        project["root"] = json!(dir);
    }
    if moved {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('project.removed/'||?,?)",
            params![root, project["id"]],
        )?;
    }
    let base = p["worktreeBasePath"]
        .as_str()
        .context("作業場所の基点を指定してください")?;
    if base.is_empty() {
        project.as_object_mut().unwrap().remove("worktreeBasePath");
        project
            .as_object_mut()
            .unwrap()
            .remove("worktreeBaseIdentity");
    } else {
        let base = validate_base(project, base)?;
        project["worktreeBaseIdentity"] = json!(platform::directory_identity(&base)?);
        project["worktreeBasePath"] = json!(base);
    }
    Ok(())
}

fn valid_generation(id: &V) -> bool {
    id.is_null()
        || id.as_str().is_some_and(|s| {
            s.len() == 32
                && s.bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        })
}

// A deletion invalidates this generation locally, even when a third peer
// still has a copy. This history never grants permission to forward a delete.
pub(super) fn retire(project: &mut V, name: &str, generation: &V) -> Result<()> {
    ensure!(
        valid_generation(generation),
        "宣言の識別子を確認してください"
    );
    let history = &mut project["retiredDeclarationIds"][name];
    if history.is_null() {
        *history = json!([]);
    }
    let ids = history
        .as_array_mut()
        .context("宣言の履歴を確認してください")?;
    if !ids.contains(generation) {
        ids.push(generation.clone());
    }
    Ok(())
}

// Never import values, environment references, grants, paths or skill keys.
// Refuse a conflicting local declaration and refuse to unlink a bound name.
fn mirror(db: &Store, project: &mut V, p: &V) -> Result<()> {
    let config = &p["config"];
    let incoming = config["secretDeclarations"]
        .as_object()
        .context("宣言を確認してください")?;
    ensure!(
        config.as_object().is_some_and(|c| c.len() == 1) && incoming.len() <= 512,
        "転送できるのはシークレットの宣言だけです"
    );
    for (name, declaration) in incoming {
        let generation = &p["declarationIds"][name];
        ensure!(
            environment::key(&json!(name))? == name
                && valid_generation(generation)
                && declaration.as_object().is_some_and(|d| d.len() == 2)
                && declaration["required"].is_boolean()
                && matches!(declaration.s("stage"), "build" | "runtime" | "both")
                && project["config"]["envVars"].get(name).is_none(),
            "実行先の宣言か環境変数を確認してください"
        );
        if let Some(existing) = project["config"]["secretDeclarations"].get(name) {
            ensure!(
                existing == declaration && project["declarationIds"][name] == *generation,
                "同名の宣言が変更されました"
            );
        } else {
            ensure!(
                !project["retiredDeclarationIds"][name]
                    .as_array()
                    .is_some_and(|ids| ids.contains(generation) || generation.is_null())
                    && !project["removedDeclarations"]
                        .get(name)
                        .is_some_and(|r| r["id"] == *generation),
                "この実行先で削除した宣言が含まれています。削除した側から再送してください"
            );
            ensure!(
                project["config"]["bindings"].get(name).is_none(),
                "既存の参照があります"
            );
            project["config"]["secretDeclarations"][name] = declaration.clone();
            // A new generation supersedes the old retry, never its invalidation.
            if let Some(removals) = project["removedDeclarations"].as_object_mut() {
                removals.remove(name);
            }
            if !generation.is_null() {
                project["declarationIds"][name] = generation.clone();
            }
        }
    }
    if let Some(removals) = p.get("removedDeclarations") {
        for (name, removed) in removals
            .as_object()
            .context("削除する宣言を確認してください")?
        {
            remove_declaration(
                db,
                project,
                incoming,
                name,
                &removed["previous"],
                &removed["id"],
            )?;
        }
    }
    if let Some(removed) = p.get("removed") {
        remove_declaration(
            db,
            project,
            incoming,
            environment::key(removed)?,
            &p["previous"],
            &V::Null,
        )?;
    }
    Ok(())
}

fn remove_declaration(
    db: &Store,
    project: &mut V,
    incoming: &serde_json::Map<String, V>,
    name: &str,
    previous: &V,
    generation: &V,
) -> Result<()> {
    ensure!(
        environment::key(&json!(name))? == name
            && !incoming.contains_key(name)
            && project["config"]["bindings"].get(name).is_none()
            && !db.has(
                "SELECT 1 FROM bots b,json_each(b.preferences,'$.projectSecretGrants') g
                        WHERE b.project=? AND trim(g.value)=?",
                params![project["root"], name]
            )?,
        "この実行先で使用中の宣言は削除できません"
    );
    if let Some(existing) = project["config"]["secretDeclarations"].get(name) {
        ensure!(
            existing == previous && project["declarationIds"][name] == *generation,
            "宣言が変更されました"
        );
        project["config"]["secretDeclarations"]
            .as_object_mut()
            .unwrap()
            .remove(name);
        if let Some(ids) = project["declarationIds"].as_object_mut() {
            ids.remove(name);
        }
    }
    retire(project, name, generation)
}

fn peer(db: &Store, project: &mut V, p: &V) -> Result<()> {
    let shared = p.field("sharedProjectId", 36)?;
    let env = p.field("peerEnvironment", 32)?;
    let other = p.field("peerProject", 36)?;
    ensure!(
        Uuid::parse_str(shared).is_ok()
            && Uuid::parse_str(other).is_ok()
            && env.len() == 32
            && env.bytes().all(|c| c.is_ascii_hexdigit())
            && env != servers::identity(db)?,
        "別の実行先の登録を選んでください"
    );
    let linked = project["projectPeers"].get(env);
    match p.s("action") {
        "link" => {
            ensure!(linked.is_none_or(|id|id==other)
                && (project["sharedProjectId"].is_null() || project["sharedProjectId"]==shared)
                && !db.has("SELECT 1 FROM pod_projects WHERE root<>? AND json_extract(data,'$.sharedProjectId')=?",
                    params![project["root"],shared])?,
                "同じ実行先の別の登録と共有中です");
            project["sharedProjectId"] = json!(shared);
            project["projectPeers"][env] = json!(other);
        }
        "unlink" | "sync" => {
            ensure!(
                project["sharedProjectId"] == shared && linked.is_some_and(|id| id == other),
                "共有先が変更されました"
            );
            if p["action"] == "sync" {
                return mirror(db, project, p);
            }
            let peers = project["projectPeers"].as_object_mut().unwrap();
            peers.remove(env);
            if peers.is_empty() {
                project.as_object_mut().unwrap().remove("sharedProjectId");
                project.as_object_mut().unwrap().remove("projectPeers");
            }
            if let Some(removals) = project["removedDeclarations"].as_object_mut() {
                removals.retain(|_, removed| {
                    if let Some(targets) = removed["targets"].as_object_mut() {
                        targets.remove(env);
                        return !targets.is_empty();
                    }
                    false
                });
            }
        }
        _ => bail!("ホストの操作を確認してください"),
    }
    Ok(())
}

pub fn update(db: &Store, p: &V) -> Result<V> {
    offers::owner(p)?;
    p.field("expectedEnvironment", 128)?;
    p.field("expectedRoot", 4096)?;
    rooms::verify_origin(db, p)?;
    let root = p.field("root", 4096)?;
    let mut project = get(db, root)?;
    ensure!(
        project.n("revision") > 0
            && project["revision"] == p["revision"]
            && project["id"].is_string()
            && p["expectedProject"] == project["id"],
        "プロジェクトを読み込み直してください"
    );
    if p["action"] == "setup" {
        setup(db, p, &mut project)?;
    } else if p["action"] == "memberKind" {
        member_kind(p, &mut project)?;
    } else {
        peer(db, &mut project, p)?;
    }
    project["revision"] = json!(project.n("revision") + 1);
    ensure!(
        db.exec(
            "UPDATE pod_projects SET root=?,revision=?,data=? WHERE root=? AND revision=?",
            params![
                project["root"],
                project["revision"],
                project,
                root,
                p["revision"]
            ]
        )? == 1,
        "プロジェクトが変更されました"
    );
    Ok(summary(project))
}
