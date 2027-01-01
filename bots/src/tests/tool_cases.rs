use super::*;

#[test]
fn tools_guarded_changes_and_receipts() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let chat = lab.a.s("chat");
    let add = |name: &str| {
        call_owner(
            db,
            "bots.tools.add",
            json!({"callerSessionId":chat,"botId":bot,
        "config":{"name":name,"command":"local","args":["--token","private-value"],"env":[{"key":"TOKEN","value":"private-value"}]}}),
        )
    };
    for name in ["_demo", "-demo", "a.b", "abc def"] {
        assert!(add(name).is_err());
    }
    let added = add("demo")?;
    assert!(!added.to_string().contains("private-value"));
    assert!(add("demo").is_err());
    let body = db.one(
        "SELECT card FROM messages WHERE chat=? AND purpose='tool-added'",
        [chat],
    )?;
    assert!(!body.to_string().contains("private-value"));
    assert_eq!(
        serde_json::from_str::<V>(body.s("card"))?["toolAdded"]["name"],
        "demo"
    );
    let receipt = || -> Result<V> {
        let snapshot = db.call("snapshot", &json!({"chat":chat}))?;
        let row = snapshot["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["card"]["toolAdded"]["name"] == "demo")
            .unwrap();
        Ok(row["card"]["toolAdded"].clone())
    };
    assert_eq!(receipt()?["installed"], true);
    assert_eq!(receipt()?["codexLogin"], false);
    let inspect = || call_owner(db, "bots.tools.details", json!({"botId":bot,"name":"demo"}));
    let detail = inspect()?;
    let mut edit = json!({"name":"demo","botId":bot,"version":detail["version"],"config":{
        "name":"new","command":"local","args":[],"env":[{"key":"TOKEN","keep":true}] }});
    let edit_call = |p: V| call_owner(db, "bots.tools.update", p);
    for bad in [
        json!({"key":"TOKEN","keep":true,"value":"replacement"}),
        json!({"key":"token","keep":true}),
        json!({"key":"OTHER","value":"x".repeat(4097)}),
    ] {
        let mut p = edit.clone();
        p["config"]["env"][0] = bad;
        assert!(edit_call(p).is_err());
    }
    let mut bad = edit.clone();
    bad["config"]["command"] = json!("different");
    assert!(edit_call(bad).is_err());
    let mut bad = edit.clone();
    bad["config"]["args"] = json!(["a\0b"]);
    assert!(edit_call(bad).is_err());
    add("second")?;
    assert!(edit_call(edit.clone()).is_err());
    edit["version"] = inspect()?["version"].clone();
    assert_eq!(edit_call(edit)?["tool"]["name"], "new");
    assert!(inspect().is_err());
    assert_eq!(receipt()?["installed"], false);
    db.exec("UPDATE bots SET agent='codex' WHERE id=?", [bot])?;
    call_owner(
        db,
        "bots.tools.add",
        json!({"botId":bot, "name":"demo", "source":"https://example.invalid/mcp"}),
    )?;
    let linked = receipt()?;
    assert_eq!(linked["codexLogin"], true);
    assert_eq!(linked["revision"], db.bot(bot)?["revision"]);
    assert!(!linked.to_string().contains("private-value"));
    for other in [
        json!({"botId":lab.b["bot"],"callerSessionId":chat}),
        json!({"botId":bot,"expectedEnvironment":"elsewhere","expectedRoot":db.root}),
        json!({"botId":bot,"caller":chat}),
    ] {
        assert!(call_owner(db, "bots.tools.list", other).is_err());
    }
    assert!(
        call_owner(
            db,
            "bots.tools.setHostMcpServers",
            json!({"botId":bot,"callerSessionId":chat,"enabled":true})
        )
        .is_err()
    );
    for body in [
        json!({"bot":bot,"host_mcp":true}),
        json!({"bot":bot,"updates":{"skillProjects":["/other"]}}),
    ] {
        assert!(call_local(db, "bot.save", body, Some("agent")).is_err());
    }
    let scope = json!({"botId":bot,"callerSessionId":chat,"enabled":false});
    let switch = "bots.tools.setHostMcpServers";
    assert!(call_local(db, switch, scope.clone(), Some("agent")).is_err());
    assert!(
        call_local(
            db,
            switch,
            json!({"botId":lab.b["bot"],"callerSessionId":chat,"enabled":true}),
            None
        )
        .is_err()
    );
    assert_eq!(
        call_local(db, switch, scope, None)?["hostMcpServers"],
        false
    );
    let enable = || {
        call_owner(
            db,
            "bots.tools.setHostMcpServers",
            json!({"botId":bot,"enabled":true}),
        )
    };
    let first = enable()?;
    assert_eq!(enable()?["revision"], first["revision"]);
    let before = db.bot(bot)?;
    db.exec(
        "INSERT OR REPLACE INTO settings VALUES('host.mcp','[]')",
        [],
    )?;
    assert!(mcp::resolve(db, &before)?["new"].is_object());
    assert!(call_owner(db, "bots.tools.list", json!({"botId":bot}))?["hostError"].is_string());
    assert!(mcp::parse_owned(db, r#"{"a":{"command":"x"},"a":{"command":"y"}}"#).is_err());
    db.exec("UPDATE bots SET tools='{}' WHERE id=?", [bot])?;
    assert!(mcp::for_chat(db, &before, &db.chat(chat)?).is_err());
    Ok(())
}

#[test]
fn tools_credential_version_and_destination() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let start = call_owner(
        db,
        "bots.tools.add",
        json!({"botId":id,"source":"claude mcp add --transport http demo https://Example.invalid:443/a --header 'X-Test: secret-marker'"}),
    )?;
    assert!(!start.to_string().contains("secret-marker"));
    let raw = db.bot(id)?;
    assert!(!raw.s("tools").contains("secret-marker"));
    let cfg: V = serde_json::from_str(raw.s("tools"))?;
    let secret = cfg["demo"].field("credential", 64)?;
    let inspect = || call_owner(db, "bots.tools.details", json!({"botId":id,"name":"demo"}));
    let edit = |url: &str, version: &V| {
        call_owner(
            db,
            "bots.tools.update",
            json!({"botId":id,"name":"demo","version":version,
        "config":{"name":"demo","url":url,"transport":"http","headers":[{"key":"X-TEST","keep":true}]}}),
        )
    };
    let details = inspect()?;
    let version = &details["version"];
    for url in [
        "https://example.invalid.evil/a",
        "http://example.invalid/a",
        "https://example.invalid:444/a",
    ] {
        assert!(edit(url, version).is_err());
    }
    let first = "https://Example.invalid:443/a";
    edit(first, version)?;
    let second = inspect()?;
    assert_ne!(second["version"], *version);
    assert_eq!(
        serde_json::from_str::<V>(db.bot(id)?.s("tools"))?["demo"]["credential"],
        secret
    );
    assert!(edit(first, version).is_err());
    let mut unprotected = raw.clone();
    unprotected["host_mcp"] = json!(true);
    db.exec(
        "INSERT OR REPLACE INTO settings VALUES('host.mcp',?)",
        params![json!({"demo":{"url":"https://other.invalid/"}})],
    )?;
    unprotected["tools"] =
        json!(json!({
        "demo":{"url":"https://example.invalid/","headers":{"Authorization":"secret-marker"}},
        "valid":{"url":"https://example.invalid/safe"},
        "local":{"command":"stdio"}
    }).to_string());
    let selected = mcp::resolve(db, &unprotected)?;
    assert!(selected.get("demo").is_none());
    assert_eq!(selected["valid"]["url"], "https://example.invalid/safe");
    assert_eq!(selected["local"]["command"], "stdio");
    let mut moved = raw.clone();
    moved["home"] = lab.b["home"].clone();
    assert!(mcp::resolve(db, &moved)?["demo"].is_null());
    let path = "https://example.invalid/path@v2";
    edit(path, &second["version"])?;
    assert_eq!(
        mcp::resolve(db, &db.bot(id)?)?["demo"]["headers"]["x-test"],
        "secret-marker"
    );
    let details = inspect()?;
    db.conn.execute_batch("CREATE TEMP TRIGGER busy_tool BEFORE UPDATE OF tools ON bots BEGIN SELECT RAISE(ABORT,'busy'); END;")?;
    assert!(edit(path, &details["version"]).is_err());
    assert_eq!(inspect()?["version"], details["version"]);
    db.conn.execute_batch("DROP TRIGGER busy_tool;")?;
    call_owner(db, "bots.tools.remove", json!({"botId":id,"name":"demo"}))?;
    assert!(!db.has(
        "SELECT 1 FROM settings WHERE name LIKE 'bot-tool-credentials/%'",
        []
    )?);
    Ok(())
}

#[test]
fn tools_personal_and_project_rows() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let b = db.bot(id)?;
    let home = Path::new(b.s("home"));
    let skill = |root: &Path, name: &str| -> Result<()> {
        let folder = root.join(name);
        fs::create_dir_all(&folder)?;
        fs::write(
            folder.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: 'Don't do this'\n---\n"),
        )?;
        Ok(())
    };
    let root = db.root.join("skills-source");
    skill(&root.join(".agents/skills"), ".first")?;
    skill(&root.join(".claude/skills"), "other")?;
    skill(&home.join("skills"), "own")?;
    skill(&home.join("skills"), ".hidden")?;
    let personal = call_owner(
        db,
        "bots.skillProjects.scan",
        json!({"botId":id,"repoIds":[],"ownOnly":true}),
    )?;
    assert_eq!(personal["own"]["skills"].as_array().unwrap().len(), 1);
    assert_eq!(personal["own"]["skills"][0]["name"], "own");
    assert_eq!(personal["own"]["skills"][0]["description"], "Don't do this");
    assert_eq!(
        personal["own"]["skills"][0]["loadedBy"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let p = call_owner(
        db,
        "bots.skillProjects.scan",
        json!({"botId":id,"repoIds":[root,"ssh://host/repo","//wsl.localhost/Test/home"],"projectsOnly":true}),
    )?;
    assert!(p.get("own").is_none());
    assert_eq!(p["projects"][0]["skills"][0]["name"], ".first");
    assert_eq!(p["projects"][1]["status"], "ssh");
    assert_eq!(p["projects"][2]["status"], "wsl");
    Ok(())
}

#[test]
fn tools_offline_notice_is_stable_and_private() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let mut bot = db.bot(lab.a.s("bot"))?;
    let chat = db.chat(lab.a.s("chat"))?;
    let entries = [
        "//wsl.localhost/Test/private/one",
        "//wsl$/Other/private/two",
    ];
    bot["preferences"] = json!(json!({"skillProjects":entries}).to_string());
    files::offline_note(db, &bot, &chat)?;
    files::offline_note_with(db, &bot, &chat, |_| Some("stopped"))?;
    assert!(!db.has("SELECT 1 FROM messages WHERE purpose='skill-offline'", [])?);
    for pair in [entries, [entries[1], entries[0]]] {
        bot["preferences"] = json!(json!({"skillProjects":pair}).to_string());
        files::offline_note_with(db, &bot, &chat, |path| {
            Some(if path.contains("Other") {
                "drive"
            } else {
                "offline"
            })
        })?;
    }
    let rows = db.rows(
        "SELECT body,card FROM messages WHERE chat=? AND purpose='skill-offline'",
        [chat.s("id")],
    )?;
    assert_eq!(rows.len(), 1);
    assert!(rows[0].s("body").contains("WSL"));
    assert!(rows[0].s("body").contains("ドライブ"));
    assert!(!rows[0].to_string().contains("private"));
    let other = db.chat(lab.b.s("chat"))?;
    files::offline_note(db, &bot, &other)?;
    assert!(!db.has(
        "SELECT 1 FROM messages WHERE chat=? AND purpose='skill-offline'",
        [other.s("id")]
    )?);
    Ok(())
}

#[test]
fn tools_delete_forgets_only_this_home() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    for bot in [&lab.a, &lab.b] {
        call_owner(
            db,
            "bots.tools.add",
            json!({"botId":bot["bot"],"config":{"name":"same","url":"https://example.invalid/",
            "headers":[{"key":"X-Same","value":format!("private-{}",bot.s("bot"))}]}}),
        )?;
    }
    let mut p = json!({"bot":lab.a["bot"]});
    p["confirm"] = db.call("bots.delete", &p)?["confirm"].clone();
    db.call("bots.delete", &p)?;
    assert_eq!(
        db.one(
            "SELECT count(*) n FROM settings WHERE name LIKE 'bot-tool-credentials/%'",
            []
        )?["n"],
        1
    );
    assert_eq!(
        mcp::resolve(db, &db.bot(lab.b.s("bot"))?)?["same"]["headers"]["x-same"],
        format!("private-{}", lab.b.s("bot"))
    );
    Ok(())
}

#[test]
fn tools_host_scope_and_secrets() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let chat = lab.a.s("chat");
    let alias = json!({"url":"https://example.invalid/","http_headers":{"X-Key":"testvalue42"}});
    assert!(
        call_owner(
            db,
            "bots.tools.add",
            json!({"bot":bot,"name":"x","server":alias})
        )
        .is_err()
    );
    assert!(
        db.call(
            "bot.save",
            &json!({"name":"alias","tools":json!({"bad":alias}).to_string()})
        )
        .is_err()
    );
    for bad in [alias, json!({"command":"demo","env":{"BAD-KEY":"bad"}})] {
        assert!(
            db.call("host.tools", &json!({"servers":{"bad":bad}}))
                .is_err()
        );
    }
    let mut req = json!({"servers":{
        "demo":{"url":"https://example.invalid","headers":[{"key":"X-Test","value":"host-secret-1"}]},
        "off":{"url":"https://example.invalid","enabled":false},
        "他":{"command":"local","env":[{"name":"X","value":"val"}],"unknown":"no"},
        "extra":{"url":"https://example.invalid","headers":[{"key":"X-Test","value":"host-secret-2"}]}
    }});
    assert!(
        db.call(
            "host.tools",
            &json!({"servers":{},"expectedRoot":db.root.join("elsewhere")})
        )
        .is_err()
    );
    req["confirm"] = db.call("host.tools", &req)?["confirm"].clone();
    assert!(Lab::new()?.db.call("host.tools", &req).is_err());
    db.call("host.tools", &req)?;
    assert!(!db.has(
        "SELECT 1 FROM settings WHERE value LIKE '%host-secret-%'",
        []
    )?);
    call_owner(
        db,
        "bots.tools.setHostMcpServers",
        json!({"botId":bot,"enabled":true}),
    )?;
    call_owner(
        db,
        "bots.tools.add",
        json!({"botId":bot,"config":{"name":"demo","url":"https://own.invalid","headers":[{"key":"X-Key","value":"own-secret"}]}}),
    )?;
    let b = db.bot(bot)?;
    let c = db.chat(chat)?;
    let mut settings = json!({});
    mcp::launch_settings(db, &b, &c, &mut settings)?;
    let mut tools: V = serde_json::from_str(settings.s("tools"))?;
    assert_eq!(tools["demo"]["headers"]["x-key"], "own-secret");
    assert_eq!(tools["extra"]["headers"]["x-test"], "host-secret-2");
    assert_eq!(settings["toolRelay"]["dedicated"], json!(["demo"]));
    assert_eq!(settings["toolRelay"]["names"].as_array().unwrap().len(), 2);
    assert!(mcp::for_provider(&V::Null, &mut tools.clone()).is_err());
    mcp::for_provider(&settings, &mut tools)?;
    assert!(tools.get("off").is_none() && tools["他"].get("unknown").is_none());
    assert_eq!(tools["他"]["env"]["X"], "val");
    let out = mcp::launch::codex_tools(
        &json!({"他":tools["他"],"demo":{"url":"https://own.invalid"}}),
        &json!({"config":{"mcp_servers":{"demo":{"url":"https://old.invalid","bearer_token_env_var":"old","enabled":false}}}}),
        &json!({"ownTools":["demo"]}),
    )?;
    assert_eq!(out["mcp_servers.他.env"]["X"], "val");
    assert!(out.get("mcp_servers.demo.url").is_none());
    db.exec("UPDATE settings SET value='[]' WHERE name='host.mcp'", [])?;
    assert!(mcp::resolve(db, &b)?["demo"]["url"].is_string());
    let mut replace = json!({"servers":{}});
    replace["confirm"] = db.call("host.tools", &replace)?["confirm"].clone();
    db.call("host.tools", &replace)?;
    Ok(())
}

#[test]
fn tools_safe_names_and_owner_conflict() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    db.exec("UPDATE bots SET agent='codex' WHERE id=?", [bot])?;
    let add = |source: &str, name: V| {
        call_owner(
            db,
            "bots.tools.add",
            json!({"botId":bot,"callerSessionId":lab.a["chat"],"source":source,"name":name}),
        )
    };
    for (source, name, expected) in [
        ("demo --token testvalue42", V::Null, "demo"),
        ("runner --header 'X-Key: testvalue42'", V::Null, "runner"),
        ("probe --token testvalue42", json!("custom"), "custom"),
        ("npx -y @example/mcp-weather", V::Null, "weather"),
    ] {
        let res = add(source, name)?;
        assert_eq!(res["tool"]["name"], expected);
        assert!(!res.to_string().contains("testvalue42"));
    }
    let snapshot = db.call("snapshot", &json!({"chat":lab.a["chat"]}))?;
    assert!(!snapshot["messages"].to_string().contains("testvalue42"));
    fs::create_dir_all(db.root.join(".codex"))?;
    fs::write(
        db.root.join(".codex/config.toml"),
        "[mcp_servers.demo]\nenabled=false\n[mcp_servers.taken]\ncommand='x'\n",
    )?;
    assert!(add("taken", V::Null).is_err());
    let raw = json!({"taken":{"command":"test"}}).to_string();
    assert!(
        db.call(
            "bot.save",
            &json!({"agent":"codex","name":"raw","tools":raw})
        )
        .is_err()
    );
    let list = call_owner(db, "bots.tools.list", json!({"botId":bot}))?;
    assert!(
        list["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["name"] == "demo")
    );
    Ok(())
}

#[test]
fn tools_cli_protects_generated_name() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let added = profile_cli::run(
        db,
        &[
            "tools",
            "add",
            "--bot",
            bot,
            "--json",
            "demo --token marker42",
        ]
        .map(str::to_owned),
        None,
    )?;
    assert_eq!(added["tool"]["name"], "demo");
    assert!(!added.to_string().contains("marker42"));
    let list = profile_cli::run(
        db,
        &["tools", "list", "--bot", bot, "--json"].map(str::to_owned),
        None,
    )?;
    assert_eq!(list["own"][0]["name"], "demo");
    assert!(!list.to_string().contains("marker42"));
    Ok(())
}

#[test]
fn tools_skill_refresh_and_boundaries() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let c = db.chat(lab.a.s("chat"))?;
    let b = db.bot(bot)?;
    let home = Path::new(b.s("home"));
    let root = db.root.join("registered");
    fs::create_dir(&root)?;
    let project = db.call("project.register", &json!({"root":root}))?["project"].clone();
    let edit = |ids: V| {
        db.call(
            "bot.controls",
            &json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":{"skillProjects":ids}}),
        )
    };
    assert!(edit(V::Null).is_err());
    edit(json!([project["id"]]))?;
    let b = db.bot(bot)?;
    let get = |b: &V, chat: &V| context::skills(db, b, chat, home, "codex");
    assert_eq!(get(&b, &c).as_deref(), Some("[]"));
    let personal = home.join("skills/one");
    let source = root.join(".agents/skills/one");
    fs::create_dir_all(&personal)?;
    fs::create_dir_all(&source)?;
    fs::write(
        personal.join("SKILL.md"),
        "---\nname: personal\ndescription: own\n---\n",
    )?;
    fs::write(
        source.join("SKILL.md"),
        "---\nname: project\ndescription: linked\n---\n",
    )?;
    let link = catalog::linked_folder(db,&b).join("skills/one");
    assert!(get(&b, &c).unwrap().contains("linked"));
    catalog::refresh_links(db, &b, &c)?;
    assert_eq!(platform::link_target(&link)?, source);
    assert!(!personal.is_symlink());
    let mut worker = c.clone();
    worker["kind"] = json!("worker");
    assert!(!get(&b, &worker).unwrap_or_default().contains("linked"));
    let bad = json!({"bot":bot,"callerSessionId":c["id"],"repoIds":[db.root]});
    assert!(files::projects(db, &bad).is_err());
    for who in [&c["id"], &lab.b["chat"]] {
        assert!(
            call_local(
                db,
                "skill.link",
                json!({"bot":bot,"name":"one","revision":b["revision"],"link":false}),
                Some(&format!("{}.x", who))
            )
            .is_err()
        );
    }
    let away = db.root.join("offline");
    fs::rename(&root, &away)?;
    assert!(get(&b, &c).is_none());
    assert!(catalog::refresh_links(db, &b, &c).is_err());
    assert_eq!(platform::link_target(&link)?, source);
    fs::rename(&away, &root)?;
    db.exec(
        "UPDATE pod_projects SET data=json_set(data,'$.id','new') WHERE root=?",
        params![root],
    )?;
    catalog::refresh_links(db, &b, &c)?;
    assert!(!link.is_symlink());
    assert!(!get(&b, &c).unwrap().contains("linked"));
    edit(json!(["new"]))?;
    assert!(link.is_symlink());
    edit(json!([]))?;
    assert!(!link.is_symlink());
    assert!(personal.join("SKILL.md").is_file());
    assert!(!get(&db.bot(bot)?, &c).unwrap().contains("linked"));
    Ok(())
}

#[test]
fn tools_background_both_session_sources() -> Result<()> {
    let lab=Lab::new()?;
    let db=&lab.db;
    let first=lab.a.s("chat");
    let second=lab.b.s("chat");
    let claim=|cid:&str|->Result<String>{
        let m=lab.post(&db.chat(cid)?,"hello")?;
        db.exec("UPDATE chats SET token=? WHERE id=?",params![uid(),cid])?;
        db.exec("UPDATE messages SET delivery='running' WHERE id=?",params![m["id"]])?;
        arguments::session_claim(&db.chat(cid)?).context("caller")
    };
    let a=claim(first)?;
    let b=claim(second)?;
    let caller=|token:&str,cid:&str|call_local(db,"orchestration.callerShow",
        json!({"callerSessionId":format!("orca_session_id:{cid}")}),Some(token));
    // Unit fixtures have no terminal. A normal caller reaches the separate live-terminal check.
    assert!(caller(&a,first).unwrap_err().to_string().contains("実行中ではありません"));
    db.exec("UPDATE messages SET purpose='tidy' WHERE chat=?",[second])?;
    for result in [caller(&a,second),caller(&b,first)]{
        assert!(result.unwrap_err().to_string().contains("見回り・記憶整理中"));
    }
    // Unit fixtures have no terminal. A normal caller reaches the separate live-terminal check.
    assert!(caller(&a,first).unwrap_err().to_string().contains("実行中ではありません"));
    Ok(())
}

#[test]
fn tools_background_request_guard() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let cid = lab.a.s("chat");
    let row = lab.post(&db.chat(cid)?, "look")?;
    for purpose in ["look", "tidy"] {
        db.exec(
            "UPDATE messages SET purpose=?,delivery='running' WHERE id=?",
            params![purpose, row["id"]],
        )?;
        for op in [
            "skill.link",
            "orchestration.send",
            "bots.tools.add",
            "bots.tools.setHostMcpServers",
        ] {
            assert!(check_background(db, op, cid).is_err());
            assert!(check_background(db, op, &format!("orca_session_id:{cid}")).is_err());
        }
        for op in ["bots.suggest", "bots.tools.list"] {
            assert_eq!(check_background(db, op, cid).is_ok(), purpose == "look");
        }
        assert!(check_background(db, "bots.tools.add", lab.b.s("chat")).is_ok());
    }
    Ok(())
}

#[test]
fn tools_update_keeps_extras_and_enablement() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let inspect = || call_owner(db, "bots.tools.details", json!({"botId":bot,"name":"demo"}));
    let saved =
        || -> Result<V> { Ok(mcp::parse_owned(db, db.bot(bot)?.s("tools"))?["demo"].clone()) };
    let launch = || -> Result<V> {
        let mut config = json!({});
        mcp::launch_settings(db, &db.bot(bot)?, &db.chat(lab.a.s("chat"))?, &mut config)?;
        let mut tools: V = serde_json::from_str(config.s("tools"))?;
        mcp::for_provider(&config, &mut tools)?;
        Ok(tools)
    };
    let raw = |op: &str, server: V| {
        call_owner(
            db,
            op,
            json!({"bot":bot,"name":"demo","revision":db.bot(bot)?["revision"],"server":server}),
        )
    };
    let update = |config: V| {
        call_owner(
            db,
            "bots.tools.update",
            json!({"botId":bot,"name":"demo","version":inspect()?["version"],"config":config}),
        )
    };
    raw(
        "bots.tools.add",
        json!({"command":"demo","metadata":"x","enabled":false}),
    )?;
    let r = raw("bots.tools.update", json!({"command":"updated"}))?;
    assert_eq!(r["own"][0]["enabled"], false);
    assert_eq!(
        saved()?,
        json!({"command":"updated","metadata":"x","enabled":false})
    );
    assert!(launch()?.get("demo").is_none());
    update(json!({"name":"demo","command":"second","args":[]}))?;
    assert_eq!(saved()?["metadata"], "x");
    assert!(launch()?.get("demo").is_none());
    update(json!({"name":"demo","command":"third","args":[],"enabled":true,"metadata":"new"}))?;
    assert_eq!(saved()?["metadata"], "new");
    assert_eq!(launch()?["demo"]["command"], "third");
    assert!(launch()?["demo"].get("metadata").is_none());
    raw(
        "bots.tools.update",
        json!({"command":"again","enabled":false,"metadata":"four"}),
    )?;
    assert_eq!(saved()?["metadata"], "four");
    assert!(launch()?.get("demo").is_none());
    assert!(
        update(json!({"name":"demo","url":"https://example.invalid","credential":"bad"})).is_err()
    );
    Ok(())
}

#[test]
fn tools_remote_scope_and_reserved_names() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    db.exec("UPDATE bots SET agent='codex' WHERE id=?", [bot])?;
    let add = |name: &str, source: &str| {
        call_owner(
            db,
            "bots.tools.add",
            json!({"botId":bot,"source":source,"name":name}),
        )
    };
    add("local", "demo")?;
    add("url", "https://example.invalid")?;
    let mut host =
        json!({"servers":{"shared":{"url":"https://host.invalid"},"other":{"command":"demo"}}});
    host["confirm"] = db.call("host.tools", &host)?["confirm"].clone();
    db.call("host.tools", &host)?;
    call_owner(
        db,
        "bots.tools.setHostMcpServers",
        json!({"botId":bot,"enabled":true}),
    )?;
    fs::create_dir_all(db.root.join(".codex"))?;
    let path = db.root.join(".codex/config.toml");
    fs::write(
        &path,
        "[mcp_servers.local]\nenabled=false\n[mcp_servers.url]\nenabled=false\n[mcp_servers.reserved]\nenabled = false # keep\n[mcp_servers.live]\ncommand='ok'\n",
    )?;
    let list = call_owner(db, "bots.tools.list", json!({"botId":bot}))?;
    assert_eq!(
        list["inherited"],
        json!([{"name":"live","agentOwned":true}])
    );
    assert!(
        list["reservedNames"]
            .as_array()
            .unwrap()
            .contains(&json!("reserved"))
    );
    assert!(add("reserved", "demo").is_err());
    add("shared", "demo")?;
    let check = || {
        call_owner(
            db,
            "bots.tools.problems",
            json!({"botId":bot,"scope":"remote"}),
        )
    };
    for r in [check()?, {
        fs::write(&path, [0xff])?;
        check()?
    }] {
        assert_eq!(r["problems"].as_object().unwrap().len(), 1);
        assert!(r["problems"]["url"].is_object());
    }
    Ok(())
}

#[test]
fn tools_skill_keys_at_resume() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let c = db.chat(lab.a.s("chat"))?;
    let home = PathBuf::from(db.bot(bot)?.s("home"));
    let root = db.root.join("workspace");
    let source = root.join(".agents/skills/item");
    let link = catalog::linked_folder(db,&db.bot(bot)?).join("skills/item");
    fs::create_dir_all(&source)?;
    fs::write(
        source.join("SKILL.md"),
        "---\nname: item\ndescription: selected-item\n---\n",
    )?;
    let edit = |ids: V| {
        db.call(
            "bot.controls",
            &json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":{"skillProjects":ids}}),
        )
    };
    let scan = |key: V| {
        call_owner(
            db,
            "bots.skillProjects.scan",
            json!({"botId":bot,"repoIds":[key],"projectsOnly":true}),
        )
    };
    let resume = |active: bool| -> Result<()> {
        let current = db.bot(bot)?;
        catalog::refresh_links(db, &current, &c)?;
        assert_eq!(link.is_symlink(), active);
        assert_eq!(
            context::skills(db, &current, &c, &home, "codex")
                .unwrap()
                .contains("selected-item"),
            active
        );
        Ok(())
    };
    db.exec(
        "UPDATE bots SET project=? WHERE id=?",
        params![root, lab.b["bot"]],
    )?;
    db.exec(
        "INSERT INTO workspaces(chat,folder,goal,created,space) VALUES(?,?,'',100,'alias')",
        params![lab.b["chat"], root],
    )?;
    for alias in [lab.b["bot"].clone(), json!("alias")] {
        assert!(edit(json!([alias])).is_err());
        assert_eq!(scan(alias)?["projects"][0]["status"], "missing");
        resume(false)?;
    }
    edit(json!([root]))?;
    assert_eq!(scan(json!(root))?["projects"][0]["status"], "local");
    resume(true)?;
    let project = db.call("project.register", &json!({"root":root}))?["project"].clone();
    assert_eq!(scan(json!(root))?["projects"][0]["status"], "missing");
    resume(false)?;
    edit(json!([]))?;
    for alias in [
        format!("{}/", root.display()),
        format!("{}/./workspace", db.root.display()),
    ] {
        assert!(edit(json!([alias])).is_err());
        assert!(edit(json!([root, alias])).is_err());
        assert_eq!(scan(json!(alias))?["projects"][0]["status"], "missing");
        resume(false)?;
    }
    for key in [
        project["id"].clone(),
        project["members"][0]["id"].clone(),
        json!(root),
    ] {
        assert!(key.is_string());
        edit(json!([key]))?;
        assert_eq!(scan(key)?["projects"][0]["status"], "local");
        resume(true)?;
        edit(json!([]))?;
        resume(false)?;
    }
    edit(json!([root]))?;
    db.exec(
        "UPDATE pod_projects SET data=json_set(data,'$.id','replacement') WHERE root=?",
        params![root],
    )?;
    assert_eq!(scan(json!(root))?["projects"][0]["status"], "missing");
    resume(false)?;
    edit(json!(["replacement"]))?;
    resume(true)?;
    Ok(())
}

#[test]
fn tools_claude_reserved_without_definition() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    db.exec("UPDATE bots SET agent='claude' WHERE id=?", [id])?;
    let b = db.bot(id)?;
    let add = |name: &str| {
        call_owner(
            db,
            "bots.tools.add",
            json!({"botId":id,"name":name,"source":"demo"}),
        )
    };
    add("one")?;
    let key = format!("{}/", b.s("home"));
    let other = db.bot(lab.b.s("bot"))?;
    let settings = json!({"mcpServers":{"one":{},"live":{"enabled":false,"disabled":true}},
        "projects":{(key):{"disabledMcpServers":["one","two"]},(other.s("home")):{"disabledMcpServers":["three"]}}});
    fs::write(db.root.join(".claude.json"), settings.to_string())?;
    let list = call_owner(db, "bots.tools.list", json!({"botId":id}))?;
    assert_eq!(
        list["inherited"],
        json!([{"name":"live","agentOwned":true}])
    );
    assert_eq!(list["reservedNames"], json!(["live", "one", "two"]));
    assert!(
        list["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "one")
    );
    assert!(add("two").is_err());
    add("three")?;
    let mut c = db.chat(lab.a.s("chat"))?;
    c["agent"] = json!("claude");
    let mut launch = json!({});
    mcp::launch_settings(db, &db.bot(id)?, &c, &mut launch)?;
    let tools: V = serde_json::from_str(launch.s("tools"))?;
    assert!(tools.get("one").is_none() && tools.get("two").is_none());
    assert_eq!(tools["three"]["command"], "demo");
    Ok(())
}

#[test]
fn tools_unavailable_keeps_registration_on_unlink() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let other = db.root.join("other");
    fs::create_dir(&other)?;
    // WSL UNC is always unavailable to this scanner and takes the same
    // early return as a missing drive, without waking a distribution.
    let key = "//wsl.localhost/Unavailable/home/project";
    let mut prefs: V = serde_json::from_str(db.bot(bot)?.s("preferences"))?;
    for binding in [json!("original"), V::Null] {
        prefs["skillProjects"] = json!([key, other]);
        prefs["skillRegistrations"] = json!({(key):binding,(other.to_str().unwrap()):null});
        db.exec(
            "UPDATE bots SET preferences=? WHERE id=?",
            params![prefs, bot],
        )?;
        let edit = |ids: V| {
            db.call("bot.controls",&json!({"bot":bot,"revision":db.bot(bot)?["revision"],"updates":{"skillProjects":ids}}))
        };
        edit(json!([key]))?;
        let kept: V = serde_json::from_str(db.bot(bot)?.s("preferences"))?;
        assert_eq!(kept["skillRegistrations"].get(key), Some(&binding));
        assert_eq!(kept["skillRegistrations"].as_object().unwrap().len(), 1);
        edit(json!([]))?;
        let cleared: V = serde_json::from_str(db.bot(bot)?.s("preferences"))?;
        assert!(cleared.get("skillRegistrations").is_none());
    }
    Ok(())
}
