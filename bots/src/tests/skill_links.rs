use super::*;

fn declare(path: &Path, name: &str) -> Result<()> {
    fs::create_dir_all(path)?;
    fs::write(
        path.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: demo\n---\n"),
    )?;
    Ok(())
}

#[test]
fn restart_repairs_own_links_and_preserves_manual_files() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let b = db.bot(lab.a.s("bot"))?;
    let c = db.chat(lab.a.s("chat"))?;
    let home = Path::new(b.s("home"));
    let src = home.join("skills");
    let agents = home.join(".agents/skills");
    let claude = home.join(".claude/skills");
    for dir in [&agents, &claude] {
        platform::unlink_dir(dir)?;
        fs::create_dir(dir)?;
    }
    for name in ["kept", "new", ".hidden"] {
        declare(&src.join(name), name)?;
    }
    platform::symlink(src.join("kept"), agents.join("kept"))?;
    fs::write(claude.join("kept"), "user")?;
    let other = db.root.join("external");
    declare(&other, "external")?;
    platform::symlink(&other, claude.join("external"))?;
    platform::symlink(&other, src.join("alias"))?;
    let stale = src.join("old");
    fs::create_dir(&stale)?;
    platform::symlink(&stale, claude.join("old"))?;
    fs::remove_dir(&stale)?;
    let reopened = Store::open(&db.root)?;
    catalog::refresh_links(&reopened, &b, &c)?;
    assert_eq!(agents.resolved()?, src);
    assert_eq!(fs::read_to_string(claude.join("kept"))?, "user");
    assert_eq!(claude.join("external").resolved()?, other);
    assert_eq!(claude.join("new").resolved()?, src.join("new"));
    for name in [".hidden", "alias", "old"] {
        assert!(!claude.join(name).is_symlink());
    }
    assert_eq!(
        reopened.call("profile", &lab.a)?["skills"],
        json!(["kept", "new"])
    );
    platform::unlink_dir(&agents)?;
    fs::create_dir(&agents)?;
    catalog::refresh_links(&reopened, &b, &c)?;
    assert_eq!(agents.resolved()?, src);
    Ok(())
}

#[test]
fn managed_project_links_keep_successes_on_both_paths() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let chat = db.chat(lab.a.s("chat"))?;
    let bot = db.bot(id)?;
    let home = Path::new(bot.s("home"));
    let local = home.join("skills/demo");
    declare(&local, "local")?;
    let a = db.root.join("one");
    let b = db.root.join("two");
    let first = a.join(".agents/skills/demo");
    let second = b.join(".claude/skills/Demo");
    let later = b.join(".claude/skills/next  記録");
    for dir in [&first, &second, &later] {
        declare(dir, "linked")?;
    }
    let legacy = home.join("skills/demo-2");
    platform::symlink(&first, &legacy)?;
    db.exec(
        "INSERT INTO bot_skill_links VALUES(?,'demo-2',?)",
        params![id, first],
    )?;
    db.exec(
        "INSERT INTO bot_skill_links VALUES(?,'demo',?)",
        params![id, first],
    )?;
    let folder = catalog::linked_folder(db, &bot);
    let common = folder.join("skills");
    let claude = folder.join(".claude/skills");
    assert!(!folder.starts_with(home));
    fs::create_dir_all(common.join("demo"))?;
    fs::write(common.join("demo/keep"), "user")?;
    platform::symlink(&first, common.join("retired"))?;
    fs::create_dir_all(&claude)?;
    fs::write(claude.join("Demo-2"), "user")?;
    let set = |ids: V| {
        db.call(
            "bot.controls",
            &json!({"bot":id,"revision":db.bot(id)?["revision"],"updates":{"skillProjects":ids}}),
        )
    };
    set(json!([a, b]))?;
    let b = db.bot(id)?;
    let e = catalog::refresh_links_with_skills(db, &b, &chat)
        .unwrap_err()
        .to_string();
    assert!(e.contains("skills/demo") && e.contains("Demo-2"));
    assert!(!legacy.is_symlink() && !common.join("retired").is_symlink());
    assert!(local.join("SKILL.md").is_file() && !local.is_symlink());
    assert_eq!(fs::read_to_string(common.join("demo/keep"))?, "user");
    assert_eq!(fs::read_to_string(claude.join("Demo-2"))?, "user");
    assert_eq!(common.join("Demo-2").resolved()?, second);
    assert_eq!(claude.join("demo").resolved()?, first);
    for dir in [&common, &claude] {
        assert_eq!(dir.join("next-").resolved()?, later);
    }
    fs::remove_file(common.join("demo/keep"))?;
    fs::remove_dir(common.join("demo"))?;
    fs::remove_file(claude.join("Demo-2"))?;
    assert_eq!(
        catalog::refresh_links_with_skills(db, &b, &chat)?
            .unwrap()
            .len(),
        2
    );
    set(json!([]))?;
    for dir in [&common, &claude] {
        assert_eq!(fs::read_dir(dir)?.count(), 0);
    }
    assert!(local.join("SKILL.md").is_file() && first.join("SKILL.md").is_file());
    Ok(())
}

#[test]
fn scan_shared_skills_once_without_staging_or_synced_copies() -> Result<()> {
    let lab = Lab::new()?;
    let root = lab.db.root.join("repo");
    fs::create_dir(&root)?;
    let shared = lab.db.root.join("shared");
    let dir = shared.join("skills");
    for name in [
        "own",
        "synced/account/pdf",
        ".trash/x",
        ".staging/x",
        ".temp.orca-any/x",
    ] {
        declare(&dir.join(name), name)?;
    }
    platform::symlink(&shared, root.join(".claude"))?;
    platform::symlink(&shared, root.join(".agents"))?;
    platform::symlink(dir.join("own"), dir.join("alias"))?;
    platform::symlink(&dir, dir.join("cycle"))?;
    let (folder, rows) = files::project_skills(&root)?;
    assert_eq!(folder, json!(root.join(".agents/skills")));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["folder"], json!(dir.join("own")));
    Ok(())
}

#[test]
fn source_member_requires_local_id_and_expires_during_a_chat() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let root = db.root.join("bound");
    fs::create_dir(&root)?;
    let repository = db.root.join("other");
    let source = repository.join(".agents/skills/tool");
    declare(&source, "read-source")?;
    let original = db.call("project.register", &json!({"root":repository}))?["project"].clone();
    let member = &original["members"][0]["id"];
    let standalone = call_owner(
        db,
        "project.create",
        json!({"kind":"standalone","displayName":"other",
        "members":[{"id":"peer","displayName":"other","kind":"folder","sourceHostId":"elsewhere","repoId":member}]}),
    )?;
    let save = |ids: V| {
        db.call(
            "project.save",
            &json!({"root":root,"revision":0,
        "members":[{"path":root}],"sourceRepoIds":ids}),
        )
    };
    for invalid in [
        json!(repository),
        json!("other"),
        original["id"].clone(),
        standalone["project"]["id"].clone(),
        json!(uid()),
    ] {
        assert!(save(json!([invalid])).is_err());
    }
    let spec = save(json!([member, member]))?;
    assert_eq!(spec["sourceRepoIds"], json!([member]));
    let edited = db.call(
        "project.save",
        &json!({"root":root,"revision":1,"members":spec["members"],"name":"edited"}),
    )?;
    assert_eq!(edited["sourceRepoIds"], json!([member]));
    assert_eq!(edited["members"].as_array().unwrap().len(), 1);
    let reopened = Store::open(&db.root)?;
    let db = &reopened;
    let id = lab.a.s("bot");
    db.call(
        "bot.controls",
        &json!({"bot":id,"revision":db.bot(id)?["revision"],"updates":{"projectId":spec["id"]}}),
    )?;
    let b = db.bot(id)?;
    let c = db.chat(lab.a.s("chat"))?;
    assert_eq!(
        catalog::linked_roots(db, &b)?,
        Some(vec![json!(root), json!(repository)])
    );
    let scan = call_owner(
        db,
        "bots.skillProjects.scan",
        json!({"botId":id,"projects":[]}),
    )?;
    assert_eq!(scan["projects"][1]["repoId"], *member);
    let mut plan = context::Plan::begin(db, &c, "live", None)?;
    let launch = context::linked::launch(db, &b, &c, &V::Null, &mut json!({}))?;
    plan.skill_launch(launch, true, false);
    let link = catalog::linked_folder(db, &b).join("skills/tool");
    assert_eq!(link.resolved()?, source);
    db.call(
        "project.remove",
        &json!({"root":repository,"revision":original["revision"]}),
    )?;
    let replaced = db.call("project.register", &json!({"root":repository}))?;
    assert_ne!(replaced["project"]["members"][0]["id"], *member);
    assert_eq!(catalog::linked_roots(db, &b)?, Some(vec![json!(root)]));
    plan.inputs(
        db,
        &b,
        &c,
        &json!({"role":"owner","body":"test"}),
        &mut json!({}),
    )?;
    assert!(plan.text().contains("すべて解除"));
    assert!(!link.is_symlink() && source.join("SKILL.md").is_file());
    Ok(())
}

#[test]
fn pi_keeps_own_skills_when_linking_fails() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let mut c = db.chat(lab.a.s("chat"))?;
    c["agent"] = json!("pi");
    let root = db.root.join("source");
    fs::create_dir_all(&root)?;
    db.call(
        "bot.controls",
        &json!({"bot":id,"revision":db.bot(id)?["revision"],
        "updates":{"skillProjects":[root]}}),
    )?;
    let b = db.bot(id)?;
    let own = Path::new(b.s("home")).join("skills/local");
    declare(&own, "local")?;
    let collision = catalog::linked_folder(db, &b).join("skills/blocked");
    fs::write(&collision, "keep")?;
    declare(&root.join(".agents/skills/blocked"), "linked")?;
    let mut settings = json!({"permission":"standard"});
    assert!(context::linked::launch(db, &b, &c, &V::Null, &mut settings).is_err());
    assert_eq!(settings["ownSkillFolders"], json!([own]));
    assert!(settings["skillArgs"].is_null());
    assert_eq!(fs::read_to_string(collision)?, "keep");
    Ok(())
}

#[test]
fn live_skill_registration_expires() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let cid = lab.a.s("chat");
    db.exec(
        "UPDATE chats SET session='linked',agent='codex' WHERE id=?",
        [cid],
    )?;
    let c = db.chat(cid)?;
    let m = lab.post(&c, "確認")?;
    let root = db.root.join("source");
    let source = root.join(".agents/skills/item");
    declare(&source, "item")?;
    let select = |key: V| {
        db.call(
            "bot.controls",
            &json!({"bot":id,"revision":db.bot(id)?["revision"],
        "updates":{"skillProjects":[key]}}),
        )
    };
    select(json!(root))?;
    let b = db.bot(id)?;
    let folder = catalog::linked_folder(db, &b);
    let links = [
        folder.join("skills/item"),
        folder.join(".claude/skills/item"),
    ];
    let mut settings = json!({"permission":"standard"});
    let launch = context::linked::launch(db, &b, &c, &V::Null, &mut settings)?;
    assert!(links.iter().all(|path| path.is_symlink()));
    let mut plan = context::Plan::begin(db, &c, "linked", None)?;
    plan.skill_launch(launch, true, false);
    plan.inputs(db, &b, &c, &m, &mut json!({}))?;
    let mut cache = Some(plan.finish(db, &c, &m, false, None, &provider::Edits::default(), &b)?);
    let mut turn = || -> Result<String> {
        let b = db.bot(id)?;
        let mut plan = context::Plan::begin(db, &c, "linked", cache.take())?;
        plan.inputs(db, &b, &c, &m, &mut json!({}))?;
        let text = plan.text();
        cache = Some(plan.finish(db, &c, &m, false, None, &provider::Edits::default(), &b)?);
        Ok(text)
    };
    let project = db.call("project.register", &json!({"root":root}))?["project"].clone();
    assert!(turn()?.contains("すべて解除"));
    assert!(links.iter().all(|path| !path.is_symlink()));
    select(project["id"].clone())?;
    assert!(turn()?.contains("item"));
    assert!(links.iter().all(|path| path.is_symlink()));
    db.call(
        "project.remove",
        &json!({"root":root,"revision":project["revision"]}),
    )?;
    assert!(turn()?.contains("すべて解除"));
    assert!(links.iter().all(|path| !path.is_symlink()));
    assert!(source.join("SKILL.md").is_file());
    Ok(())
}
