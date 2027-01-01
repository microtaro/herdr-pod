use super::*;

#[test]
fn document_identity_conflicts_and_missing_files() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let b = db.bot(id)?;
    let home = Path::new(b.s("home"));
    let mut soul = json!({"bot":id,"file":"SOUL.md","expectedRoot":db.root,"expectedEnvironment":servers::identity(db)?});
    let before = db.call("note.read", &soul)?;
    fs::remove_file(home.join("SOUL.md"))?;
    assert_eq!(db.call("note.read", &soul)?["body"], "");
    soul["action"] = json!("replace");
    soul["expected"] = before["hash"].clone();
    soul["body"] = json!("replacement");
    if before["body"] != "" {
        assert!(db.call("note.save", &soul).is_err());
    }
    soul["expected"] = json!(hash(""));
    soul["expectedEnvironment"] = json!("other");
    assert!(db.call("note.read", &soul).is_err());
    assert!(db.call("note.save", &soul).is_err());
    soul["expectedEnvironment"] = json!(servers::identity(db)?);
    assert_eq!(db.call("note.save", &soul)?["body"], "replacement");
    assert!(db.call("note.save", &soul).is_err());
    let path = home.join("SOUL.md");
    assert!(memory_files::replace(&path, None, "wrong").is_err());
    assert!(memory_files::replace(&path, Some("wrong"), "collision").is_err());
    assert_eq!(fs::read_to_string(&path)?, "replacement");
    fs::remove_file(home.join("MEMORY.md"))?;
    assert_eq!(db.call("profile", &lab.a)?["memory"], "");
    let mut fact = json!({"bot":id,"text":"one"});
    assert!(db.call("bots.memory.edit", &fact)?.yes("changed"));
    assert!(db.call("bots.memory.edit", &fact)?.yes("alreadyInMemory"));
    fact["callerSessionId"] = lab.b["chat"].clone();
    assert!(db.call("bots.memory.edit", &fact).is_err());
    for op in [
        "bots.memory.edit",
        "bots.memory.history",
        "bots.memory.undo",
        "note.read",
        "note.save",
        "tidy.undo",
    ] {
        assert!(
            call_local(db, op, soul.clone(), Some("foreign.invalid")).is_err(),
            "{op}"
        );
    }
    let mut topic = json!({"bot":id,"topic":"notes.md"});
    fs::write(home.join("memory/notes.md"), "\nA\n \nB\n")?;
    let counts = db.call(
        "note.read",
        &json!({"bot":id,"file":"MEMORY.md","topics":true}),
    )?;
    assert_eq!(counts["topicCounts"]["notes.md"], 2);
    topic["expected"] = db.call("note.read", &topic)?["hash"].clone();
    topic["action"] = json!("replace");
    topic["body"] = json!("C");
    db.call("note.save", &topic)?;
    assert!(db.call("note.save", &topic).is_err());
    assert_eq!(fs::read_to_string(home.join("memory/notes.md"))?, "C");
    topic["topic"] = json!("../SOUL.md");
    assert!(db.call("note.read", &topic).is_err());
    assert!(db.call("note.save", &topic).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(home.join("SOUL.md"), home.join("memory/alias.md"))?;
        topic["topic"] = json!("alias.md");
        assert!(db.call("note.read", &topic).is_err());
        assert!(db.call("note.save", &topic).is_err());
        fs::remove_file(home.join("SOUL.md"))?;
        std::os::unix::fs::symlink(home.join("MEMORY.md"), home.join("SOUL.md"))?;
        let settings = db.call("profile", &json!({"bot":id,"toolSummary":true}))?;
        assert!(settings["roleHash"].is_null() && settings["noteErrors"]["role"].is_string());
        assert!(settings.s("memory").contains("one"));
        assert!(db.call("note.save", &soul).is_err());
        assert!(db.runtime_profile(db.bot(id)?).is_err());
    }
    Ok(())
}

#[test]
fn memory_rows_history_and_private_sources() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let b = db.bot(id)?;
    let raw = "# Index\n- 2026-11-02 A · from: chat\n- B\n";
    db.update_note(&b, "MEMORY.md", raw)?;
    let ask = |fact: &str, text: &str| {
        db.call(
            "bots.memory.edit",
            &json!({"bot":id,"fact":fact,"text":text}),
        )
    };
    db.update_note(&b, "MEMORY.md", &format!("- later\n{raw}"))?;
    let row = ask("A", "C")?;
    assert!(ask("A", "D").is_err());
    assert!(
        db.call("profile", &lab.a)?
            .s("memory")
            .contains("- 2026-11-02 C · from: chat")
    );
    ask("C", "D")?;
    assert_eq!(
        db.call("bots.memory.undo", &json!({"bot":id,"id":row["revision"]}))?["undone"],
        false
    );
    let secret = "password=unpublished-example";
    let id_rev = db
        .call("bots.memory.edit", &json!({"bot":id,"text":secret}))?
        .n("revision");
    memorylog::author(
        db,
        id_rev,
        &json!({"kind":"chat","source":secret,"sessionId":lab.a["chat"]}),
    )?;
    let history = db.call("bots.memory.history", &lab.a)?;
    assert!(!history.to_string().contains(secret));
    assert_eq!(history["rows"][0]["undoable"], false);
    let latest = db.call("bots.memory.edit", &json!({"bot":id,"text":"public"}))?;
    let previous = db.call("history", &json!({"bot":id,"id":latest["revision"]}))?;
    assert!(!previous.to_string().contains(secret));
    assert!(
        !db.one("SELECT * FROM revisions WHERE id=?", [latest.n("revision")])?
            .to_string()
            .contains(secret)
    );
    let a = db.call(
        "bots.memory.forget",
        &json!({"bot":id,"fact":"- 2026-11-02 D · from: chat"}),
    )?;
    assert!(a.yes("forgot"));
    assert!(
        !db.call("profile", &lab.a)?
            .s("memory")
            .contains(" D · from:")
    );
    Ok(())
}

#[test]
fn maintenance_rebases_reviews_and_preserves_unread_turns() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let home = lab.a.s("chat");
    let bot = db.bot(id)?;
    let paths = Path::new(bot.s("home"));
    let before = "# Index\n- 2026-11-01 OLD\n- Keep\n";
    db.update_note(&bot, "MEMORY.md", before)?;
    let prepare = || -> Result<V> {
        let mid = db.add(
            home,
            "automation",
            "整理",
            false,
            &json!({"purpose":"tidy"}),
        )?;
        let m = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
        schedule::prompt(db, &db.profile(bot.clone())?, &m)?;
        Ok(m)
    };
    let opening = prepare()?;
    let midway = format!("{before}- External\n");
    db.update_note(&bot, "MEMORY.md", &midway)?;
    let draft = "BEGIN MEMORY.md\n- 2026-11-20 NEW\nEND MEMORY.md\nBEGIN memory/record.md\n# Record\n- OLD\nEND memory/record.md";
    schedule::propose(db, &bot, &opening, draft)?;
    let last = tidy::view(db, id)?["tidyUp"]["last"].take();
    assert_eq!(last["learned"], json!(["NEW"]));
    assert_eq!(last["filed"][0]["count"], 1);
    assert!(db.has(
        "SELECT 1 FROM messages WHERE chat=? AND purpose='tidy-summary'",
        [home]
    )?);
    let body = db.call("profile", &lab.a)?;
    assert!(body.s("memory").contains("External") && body.s("memory").contains("Keep"));
    assert!(!body.s("memory").contains("OLD"));
    let unchanged = prepare()?;
    schedule::propose(db, &bot, &unchanged, "MEMORY.md unchanged. No new facts.")?;
    assert_eq!(
        tidy::view(db, id)?["tidyUp"]["last"]["rowId"],
        last["rowId"]
    );
    let rev = last.s("rowId").parse::<i64>()?;
    db.exec("UPDATE revisions SET undoable=0 WHERE id=?", [rev])?;
    assert!(tidy::view(db, id)?["tidyUp"]["last"]["rowId"].is_null());
    assert!(
        db.call("bots.tidyUp.undo", &json!({"bot":id,"id":rev}))
            .is_err()
    );
    db.exec("UPDATE revisions SET undoable=1 WHERE id=?", [rev])?;
    assert!(
        db.call("bots.tidyUp.undo", &json!({"bot":id,"id":rev+1}))
            .unwrap_err()
            .to_string()
            .contains("tidy_up_stale")
    );
    call_owner(
        db,
        "bots.tidyUp.undo",
        json!({"bot":id,"rowId":rev.to_string()}),
    )?;
    assert_eq!(db.call("profile", &lab.a)?["memory"], midway);
    assert_eq!(
        fs::read_to_string(paths.join("memory/record.md"))?,
        "# Record\n- 2026-11-01 OLD\n"
    );
    let stale = prepare()?;
    db.update_note(&bot, "MEMORY.md", "- Keep\n- Something else\n")?;
    assert!(schedule::propose(db, &bot, &stale, draft).is_err());
    assert_eq!(
        db.call("profile", &lab.a)?["memory"],
        "- Keep\n- Something else\n"
    );
    fs::write(paths.join("memory/archive.md"), "a".repeat(24500) + "last")?;
    assert!(tidy::details(&bot)?.s("archive.md").ends_with("last"));
    Ok(())
}

#[test]
fn memory_windows_trim_before_budget_and_keep_codepoints() -> Result<()> {
    let lab = Lab::new()?;
    let bot = lab.db.bot(lab.a.s("bot"))?;
    let dir = Path::new(bot.s("home")).join("memory");
    fs::create_dir_all(&dir)?;
    let pad = "　".repeat(12_007);
    let head = "先".repeat(2_999);
    let tail = "尾".repeat(5_999);
    fs::write(dir.join("a.md"), format!("\u{feff}{pad}{head}🌿後"))?;
    fs::write(dir.join("b.md"), format!("前{pad}後"))?;
    fs::write(dir.join("c.md"), format!(" 前後{pad}"))?;
    fs::write(dir.join("archive.md"), format!("先🌿{tail}{pad}\n"))?;
    fs::write(dir.join("d.md"), pad)?;
    fs::write(dir.join("e.md"), "\u{feff}\u{85}本文\u{85}\u{feff}")?;
    let files = tidy::details(&bot)?;
    assert_eq!(files.s("e.md"), "\u{85}本文\u{85}");
    assert_eq!(files.s("a.md"), head);
    assert_eq!(files.s("b.md"), format!("前{}", "　".repeat(2999)));
    assert_eq!(files.s("c.md"), "前後");
    assert_eq!(files.s("archive.md"), tail);
    assert!(files.get("d.md").is_none());
    Ok(())
}

#[test]
fn memory_topic_admission_counts_the_original_surrogate_pair() -> Result<()> {
    let lab = Lab::new()?;
    let bot = lab.db.bot(lab.a.s("bot"))?;
    let dir = Path::new(bot.s("home")).join("memory");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("a.md"), "あ".repeat(2999) + "🌿")?;
    for name in ["b.md", "c.md", "d.md"] {
        fs::write(dir.join(name), "い".repeat(3000))?;
    }
    fs::write(dir.join("e.md"), "末")?;
    fs::write(dir.join("z.md"), "もう一件")?;
    fs::write(dir.join("archive.md"), "履歴")?;
    let files = tidy::details(&bot)?;
    assert_eq!(files.s("a.md").encode_utf16().count(), 2999);
    assert!(files.get("e.md").is_none());
    assert_eq!(files.s("archive.md"), "履歴");
    fs::write(dir.join("d.md"), "い".repeat(2999))?;
    fs::write(dir.join("e.md"), "末尾")?;
    let files = tidy::details(&bot)?;
    assert_eq!(files.s("e.md"), "末尾");
    assert!(files.get("z.md").is_none());
    Ok(())
}

#[test]
fn maintenance_limits_schedule_and_priority() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let home = lab.a.s("chat");
    let bot = db.bot(id)?;
    let update = |patch: V| {
        db.call(
            "bot.controls",
            &json!({"bot":id,"revision":db.bot(id)?["revision"],"updates":{"tidyUp":patch}}),
        )
    };
    update(json!({"on":false}))?;
    update(json!({"at":"02:17"}))?;
    let off = tidy::view(db, id)?["tidyUp"]["setting"].take();
    assert_eq!(off["on"], false);
    assert!(off.n("atSince") > 0);
    update(json!({"every":"week","on":true}))?;
    let on = tidy::view(db, id)?["tidyUp"]["setting"].take();
    assert_eq!(on["at"], "02:17");
    assert_eq!(on["atSince"], off["atSince"]);
    assert!(on.n("since") > 0);
    assert!(update(json!({"at":"24:00"})).is_err());
    let save = |text: &str| db.update_note(&bot, "MEMORY.md", text);
    let prepare = || -> Result<V> {
        let mid = db.add(
            home,
            "automation",
            "整理",
            false,
            &json!({"purpose":"tidy"}),
        )?;
        let m = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
        schedule::prompt(db, &db.profile(bot.clone())?, &m)?;
        Ok(m)
    };
    save("- 2026-01-01 A\n- 2026-02-01 A\n- B\n- C\n- D\n")?;
    let m = prepare()?;
    let apply = |text: &str| schedule::propose(db, &bot, &m, text);
    assert!(apply("BEGIN MEMORY.md\nEND MEMORY.md").is_err());
    assert!(apply("BEGIN MEMORY.md\n- A\nEND MEMORY.md\nBEGIN memory/notes.md\n- Unknown\nEND memory/notes.md").is_err());
    let mut draft = "BEGIN MEMORY.md\n- A\n".to_string();
    for n in 0..7 {
        draft += &format!("- 2026-10-01 idea{n}\n");
    }
    draft += "- 2026-10-01 See memory/notes.md\nEND MEMORY.md";
    apply(&draft)?;
    let last = tidy::view(db, id)?["last"].take();
    assert_eq!(last["summary"]["moreToAdd"], true);
    let saved = db.profile(bot.clone())?;
    assert!(saved.s("memory").contains("See memory/notes.md"));
    assert!(!saved.s("memory").contains("idea5"));
    assert!(last.s("body").is_empty());
    assert_eq!(
        db.one(
            "SELECT CAST(value AS INTEGER) AS at FROM settings WHERE name='tidy.through/'||?",
            [id]
        )?
        .n("at"),
        0
    );
    save(&"- fixed\n".repeat(201))?;
    assert!(schedule::propose(db, &bot, &prepare()?, "MEMORY.md unchanged").is_err());
    Ok(())
}

#[test]
fn look_policy_alias_checks_target_and_feature() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let before = || db.one("SELECT policy FROM look_policy WHERE bot=?", [bot]);
    let initial = before()?;
    for method in ["local.policy", "bots.lookAround.set"] {
        for field in ["expectedRoot", "expectedEnvironment"] {
            let mut p = json!({"bot":bot,"focus":"private"});
            p[field] = json!("other");
            assert!(call_owner(db, method, p).is_err());
        }
        let p = json!({"bot":bot,"focus":"private"});
        assert!(call_local(db, method, p.clone(), Some("invalid")).is_err());
        assert!(
            call_owner(
                db,
                method,
                json!({"bot":bot,"callerSessionId":lab.b["chat"],"focus":"private"})
            )
            .is_err()
        );
    }
    db.call(
        "mods.setEnabled",
        &json!({"feature":"bots","enabled":false}),
    )?;
    for method in ["local.policy", "bots.lookAround.set"] {
        assert!(call_owner(db, method, json!({"bot":bot,"focus":"private"})).is_err());
    }
    assert_eq!(before()?, initial);
    Ok(())
}

#[test]
fn document_owner_routes_require_a_bound_target() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let chat = lab.a.s("chat");
    let session = format!("orca_session_id:{chat}");
    let token = uid();
    db.exec("UPDATE chats SET token=? WHERE id=?", params![token, chat])?;
    for op in [
        "bots.memory.edit",
        "bots.memory.undo",
        "bots.memory.history",
    ] {
        assert!(call_owner(db, op, json!({"botToken":token,"text":"none"})).is_err());
        assert!(call_owner(db, op, json!({"callerSessionId":session,"text":"none"})).is_err());
        assert!(
            call_owner(
                db,
                op,
                json!({"botId":lab.b["bot"],"callerSessionId":session,"text":"none"})
            )
            .is_err()
        );
    }
    call_owner(db, "bots.memory.edit", json!({"bot":id,"text":"owner"}))?;
    let changes = call_owner(db, "bots.memory.history", json!({"bot":id}))?;
    let rev = &changes["rows"][0]["id"];
    assert!(rev.is_string());
    call_owner(db, "bots.memory.undo", json!({"bot":id,"id":rev}))?;
    call_owner(
        db,
        "bots.memory.edit",
        json!({"botId":id,"text":"forget me"}),
    )?;
    assert!(
        call_owner(
            db,
            "bots.memory.forget",
            json!({"callerSessionId":session,"fact":"forget me"})
        )?
        .yes("forgot")
    );
    assert!(
        !db.call("profile", &lab.a)?
            .s("memory")
            .contains("forget me")
    );
    Ok(())
}

#[test]
fn maintenance_first_empty_night_and_late_activity() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let id = lab.a.s("bot");
    let chat = lab.a.s("chat");
    let mut local = schedule::local(now(), "")?;
    local.tm_hour = 6;
    local.tm_min = 0;
    local.tm_sec = 0;
    local.tm_isdst = -1;
    let ms = unsafe { platform::mktime(&mut local) } * 1000;
    let day = 86_400_000;
    db.exec(
        "UPDATE bots SET created=? WHERE id=?",
        params![ms - 2 * day, id],
    )?;
    let tick = |at| -> Result<bool> {
        let mut fx = Effects::default();
        tidy::tick(db, at, &mut fx)?;
        Ok(fx.wake.iter().any(|c| c == chat))
    };
    assert!(!tick(ms)?);
    assert_eq!(db.bot(id)?.n("tidy_checked"), ms);
    let start = || {
        db.one(
            "SELECT CAST(value AS INTEGER) AS at FROM settings WHERE name='tidy.firstFrom/'||?",
            [id],
        )
    };
    assert_eq!(start()?.n("at"), ms - day);
    let owner = db.add(chat, "owner", "since first attempt", false, &V::Null)?;
    db.exec(
        "UPDATE messages SET created=?,delivery='sent' WHERE id=?",
        params![ms - 1, owner],
    )?;
    assert!(!tick(ms + 1)?);
    assert!(tick(ms + day)?);
    assert!(!tick(ms + day + 1)?);
    assert_eq!(start()?.n("at"), ms - day);
    let m = db.one(
        "SELECT * FROM messages WHERE chat=? AND purpose='tidy' AND delivery='queued'",
        [chat],
    )?;
    db.add(chat, "owner", "urgent", true, &V::Null)?;
    assert!(!tidy::admit(db, &m)?);
    assert_eq!(
        db.one(
            "SELECT background_pause FROM timings WHERE message=?",
            [m.n("id")]
        )?["background_pause"],
        "deferred"
    );
    Ok(())
}

fn prepare_tidy(lab: &Lab) -> Result<V> {
    let db = &lab.db;
    let mid = db.add(
        lab.a.s("chat"),
        "automation",
        "整理",
        false,
        &json!({"purpose":"tidy"}),
    )?;
    let m = db.one("SELECT * FROM messages WHERE id=?", [mid])?;
    schedule::prompt(db, &db.profile(db.bot(lab.a.s("bot"))?)?, &m)?;
    Ok(m)
}

#[test]
fn owner_forget_during_a_provider_deletion() -> Result<()> {
    for replay in [false, true] {
        let lab = Lab::new()?;
        let db = &lab.db;
        let bot = lab.a.s("bot");
        let b = db.bot(bot)?;
        let c = db.chat(lab.a.s("chat"))?;
        let path = Path::new(b.s("home")).join("MEMORY.md");
        let start = "- 2026-03-01 X\n- A\n";
        db.update_note(&b, "MEMORY.md", start)?;
        let m = lab.post(&c, "質問")?;
        db.exec(
            "UPDATE messages SET delivery='running' WHERE id=?",
            [m.n("id")],
        )?;
        db.exec(
            "INSERT INTO timings(message,started) VALUES(?,?)",
            params![m["id"], now()],
        )?;
        let window = memorylog::Window::start(db, &b, &c, &m)?;
        fs::write(&path, "- A\n")?;
        memorylog::witness(db, m.n("id"), &b, &provider::Edits::default())?;
        db.call("bots.memory.edit", &json!({"bot":bot,"text":"B"}))?;
        let forget = |x: &str| db.call("bots.memory.forget", &json!({"bot":bot,"fact":x}));
        assert!(!forget("absent")?.yes("forgot"));
        assert!(forget("X")?.yes("forgot"));
        assert!(!forget("X")?.yes("forgot"));
        if replay {
            fs::write(&path, start)?;
        }
        window.settle_turn(db, Some(start), &provider::Edits::default())?;
        let saved = db.profile(db.bot(bot)?)?;
        assert!(!saved.s("memory").contains("X"));
        assert!(saved.s("memory").contains("A") && saved.s("memory").contains("B"));
    }
    Ok(())
}

#[test]
fn forgotten_rows_are_not_reconstructed_from_requests() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let b = db.bot(bot)?;
    let c = db.chat(lab.a.s("chat"))?;
    let path = Path::new(b.s("home")).join("MEMORY.md");
    let secret = "refresh_token=sample";
    for mode in [
        "duplicates",
        "secret",
        "source",
        "anchor",
        "other",
        "readd",
        "readd-secret",
    ] {
        let x = if matches!(mode, "secret" | "readd-secret") {
            secret
        } else {
            "X"
        };
        let heading = if mode == "anchor" {
            "# TEAM_API_KEY=sample"
        } else {
            "# Index"
        };
        let source = if mode == "source" { secret } else { "相談" };
        let original = format!(
            "{heading}\r\n- 2026-03-01 {x} · from: {source}\r\n- 2026-03-02 {x}\r\n- A\r\n"
        );
        db.update_note(&b, "MEMORY.md", &original)?;
        let m = lab.post(&c, "質問")?;
        db.exec(
            "UPDATE messages SET delivery='running' WHERE id=?",
            [m.n("id")],
        )?;
        db.exec(
            "INSERT INTO timings(message,started) VALUES(?,?)",
            params![m["id"], now()],
        )?;
        let window = memorylog::Window::start(db, &b, &c, &m)?;
        fs::write(&path, format!("{heading}\r\n- A\r\n"))?;
        let forget = || db.call("bots.memory.forget", &json!({"bot":bot,"fact":x}));
        let id = forget()?.n("revision");
        assert!(id > 0 && !forget()?.yes("forgot"));
        let undo = || db.call("bots.memory.undo", &json!({"bot":bot,"id":id}));
        assert!(undo().is_err());
        let add = |text: &str| db.call("bots.memory.edit", &json!({"bot":bot,"text":text}));
        if mode == "other" {
            add(secret)?;
            db.call("bots.memory.forget", &json!({"bot":bot,"fact":secret}))?;
        }
        if mode.starts_with("readd") {
            add(x)?;
        } else {
            if mode != "duplicates" {
                add("B")?;
            }
            fs::write(&path, &original)?;
        }
        window.settle_turn(db, Some(&original), &provider::Edits::default())?;
        let saved = fs::read_to_string(&path)?;
        let history = db.call("bots.memory.history", &lab.a)?.to_string();
        assert!(
            !history.contains(secret) && !history.contains("TEAM_API_KEY=sample"),
            "{mode}"
        );
        let stored = db.one("SELECT * FROM revisions WHERE id=?", [id])?;
        assert!(
            !stored.to_string().contains(secret)
                && !stored.to_string().contains("TEAM_API_KEY=sample")
        );
        assert!(
            saved.contains("- A") && !saved.contains(memorylog::MASKED),
            "{mode}"
        );
        let count = memory::facts(&saved)
            .iter()
            .filter(|f| f.s("text") == x)
            .count();
        if mode.starts_with("readd") {
            assert_eq!(count, 1, "{mode}");
        } else {
            assert_eq!(count, 0, "{mode}");
            if mode != "duplicates" && mode != "anchor" {
                assert!(saved.contains(" B"), "{mode}");
            }
            if matches!(mode, "duplicates" | "other") {
                assert!(undo()?.yes("undone"));
                let reverted = fs::read_to_string(&path)?;
                if mode == "duplicates" {
                    assert_eq!(reverted, original);
                } else {
                    assert!(
                        reverted.contains(" B") && reverted.contains("2026-03-01 X · from: 相談")
                    );
                }
            } else {
                assert!(undo().is_err());
            }
        }
        db.exec(
            "UPDATE messages SET delivery='sent' WHERE id=?",
            [m.n("id")],
        )?;
        db.exec(
            "UPDATE timings SET finished=? WHERE message=?",
            params![now(), m["id"]],
        )?;
    }
    Ok(())
}

#[test]
fn forgotten_facts_stay_out_of_stale_files() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let b = db.bot(bot)?;
    let c = db.chat(lab.a.s("chat"))?;
    let path = Path::new(b.s("home")).join("MEMORY.md");
    let secret = "refresh_token=sample";
    let secret_heading = "# TEAM_API_KEY=sample";
    let add = |text: &str| db.call("bots.memory.edit", &json!({"bot":bot,"text":text}));
    let forget = |fact: &str| db.call("bots.memory.forget", &json!({"bot":bot,"fact":fact}));
    for (mode, missing) in [
        "plain",
        "secret",
        "secret-pair",
        "other",
        "other-pair",
        "source",
        "anchor",
        "readd",
        "readd-secret",
        "new-date",
        "private-source",
        "changed-source",
        "whole-file",
    ]
    .into_iter()
    .flat_map(|mode| [(mode, false), (mode, true)])
    {
        if missing && matches!(mode, "whole-file" | "changed-source") {
            continue;
        }
        let case = format!("{mode}, missing={missing}");
        let x = if matches!(mode, "secret" | "secret-pair" | "readd-secret") {
            secret
        } else {
            "X"
        };
        let heading = if mode == "anchor" {
            secret_heading
        } else {
            "# Index"
        };
        let from = if mode == "source" { secret } else { "相談" };
        let second = if mode.ends_with("-pair") {
            format!("- 2026-03-02 {x}\r\n")
        } else {
            String::new()
        };
        let old = format!("{heading}\r\n- 2026-03-01 {x} · from: {from}\r\n{second}- A\r\n");
        let without = format!("{heading}\r\n- A\r\n");
        db.update_note(&b, "MEMORY.md", &old)?;
        let m = lab.post(&c, "質問")?;
        db.exec(
            "UPDATE messages SET delivery='running' WHERE id=?",
            [m.n("id")],
        )?;
        db.exec(
            "INSERT INTO timings(message,started) VALUES(?,?)",
            params![m["id"], now()],
        )?;
        let window = memorylog::Window::start(db, &b, &c, &m)?;
        if missing {
            fs::write(&path, &without)?;
        } else if mode == "changed-source" {
            fs::write(&path, old.replace(" · from: 相談", ""))?;
        }
        if mode == "whole-file" {
            db.call(
                "note.save",
                &json!({"bot":bot,"file":"MEMORY.md","expected":hash(&old),
                "action":"replace","body":without}),
            )?;
        } else {
            assert!(forget(x)?.yes("forgot"), "{case}");
        }
        assert!(!forget(x)?.yes("forgot"), "{case}");
        let unrelated_secret = matches!(mode, "other" | "other-pair" | "whole-file");
        if unrelated_secret {
            add(secret)?;
            assert!(forget(secret)?.yes("forgot"));
        }
        add("B")?;
        if mode.starts_with("readd") {
            assert!(add(x)?.yes("changed"));
        }
        let mut replay = old.clone();
        if mode == "new-date" {
            replay.push_str("- 2026-04-02 X\r\n");
        }
        if mode == "private-source" {
            let private = format!("- D · from: {secret}\r\n");
            db.update_note(
                &b,
                "MEMORY.md",
                &format!("{}{private}", fs::read_to_string(&path)?),
            )?;
            replay.push_str(&private);
        }
        // Include the exact old copy as well as a stale rewrite with new lines.
        let provider_add = !matches!(mode, "secret" | "other" | "secret-pair" | "other-pair");
        if provider_add {
            replay.push_str("- C\r\n");
        }
        fs::write(&path, &replay)?;
        window.settle_turn(db, Some(&old), &provider::Edits::default())?;
        db.exec(
            "UPDATE messages SET delivery='sent' WHERE id=?",
            [m.n("id")],
        )?;
        db.exec(
            "UPDATE timings SET finished=? WHERE message=?",
            params![now(), m["id"]],
        )?;
        let saved = db.profile(db.bot(bot)?)?;
        assert_eq!(fs::read_to_string(&path)?, saved.s("memory"), "{case}");
        let has = |word: &str| {
            saved["facts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f.s("text") == word)
        };
        assert!(has("A") && has("B") && !has(memorylog::MASKED), "{case}");
        assert_eq!(has("C"), provider_add, "{case}");
        assert_eq!(
            has(x),
            mode.starts_with("readd") || mode == "new-date",
            "{case}"
        );
        if mode == "new-date" {
            assert!(saved.s("memory").contains("2026-04-02 X"));
        }
        if mode == "private-source" {
            assert!(saved.s("memory").contains(&format!("D · from: {secret}")));
        }
        if unrelated_secret {
            assert!(!has(secret), "{case}");
        }
        if !has(x) {
            assert!(add(x)?.yes("changed"), "{case}");
            let reread = db.profile(db.bot(bot)?)?;
            assert!(
                reread["facts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|f| f.s("text") == x),
                "{case}"
            );
        }
        let history = db.call("bots.memory.history", &lab.a)?.to_string();
        assert!(!history.contains("lineDigest") && !history.contains("afterDigest"));
        let stored = db.rows(
            "SELECT body,changes,author FROM revisions WHERE bot=? AND file='MEMORY.md'",
            [bot],
        )?;
        for raw in [secret, secret_heading] {
            assert!(
                !history.contains(raw) && stored.iter().all(|r| !r.to_string().contains(raw)),
                "{case}"
            );
        }
    }
    Ok(())
}

#[test]
fn legacy_tidy_undo_requires_untouched_document() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let b = db.bot(bot)?;
    let path = Path::new(b.s("home")).join("MEMORY.md");
    let last = || -> Result<V> { Ok(db.call("bots.tidyUp.get", &lab.a)?["tidyUp"]["last"].take()) };
    for mode in [
        "heading", "source", "secret", "expired", "newer", "outside", "missing", "damaged",
    ] {
        let before = if mode == "secret" {
            "# refresh_token=sample\r\n- X\r\n"
        } else {
            "# 旧見出し\r\n- X\r\n"
        };
        let after = if mode == "source" {
            "# 旧見出し\r\n- 2026-03-01 X · from: 相談\r\n"
        } else {
            "# 新見出し\r\n- X\r\n"
        };
        db.update_note(&b, "MEMORY.md", before)?;
        db.exec("INSERT INTO suggestions(bot,body,created,state,kind,base) VALUES(?,?,?,'open','tidy',?)",
            params![bot,after,now(),hash(before)])?;
        let id = db.last();
        let accepted = call_owner(db, "suggestion.accept", json!({"id":id,"bot":bot}))?;
        let rev = accepted.n("revision");
        assert!(rev > 0 && fs::read_to_string(&path)? == after);
        let undo = || db.call("bots.tidyUp.undo", &json!({"bot":bot,"id":rev}));
        match mode {
            "heading" | "source" => {
                assert_eq!(last()?["rowId"], rev.to_string());
                assert!(undo()?.yes("undone"));
                assert!(last()?.yes("undone"));
                assert_eq!(fs::read_to_string(&path)?, before);
                assert!(last()?["rowId"].is_null());
                continue;
            }
            "secret" => {}
            "expired" => {
                db.exec("UPDATE revisions SET created=1 WHERE id=?", [rev])?;
            }
            "newer" => {
                db.update_note(&b, "MEMORY.md", "- later\n")?;
                db.update_note(&b, "MEMORY.md", after)?;
            }
            "outside" => fs::write(&path, "- external\n")?,
            "missing" => {
                db.exec("DELETE FROM revisions WHERE id=?", [rev])?;
            }
            "damaged" => {
                db.exec("UPDATE revisions SET changes='bad' WHERE id=?", [rev])?;
            }
            _ => unreachable!(),
        }
        let unchanged = fs::read_to_string(&path)?;
        assert!(last()?["rowId"].is_null(), "{mode}");
        assert!(undo().is_err(), "{mode}");
        assert_eq!(fs::read_to_string(&path)?, unchanged);
    }
    Ok(())
}

#[test]
fn maintenance_refuses_unstructured_replies_and_foreign_approval() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let b = db.bot(bot)?;
    let m = prepare_tidy(&lab)?;
    for result in ["", "NO_REPLY", "整理済み", "[]", "BEGIN MEMORY.md\n- A"] {
        assert!(schedule::propose(db, &b, &m, result).is_err());
    }
    assert!(!db.has("SELECT 1 FROM suggestions WHERE bot=?", [bot])?);
    let p = db.profile(b.clone())?;
    db.exec("INSERT INTO suggestions(bot,body,created,state,kind,base) VALUES(?, '整理済み',1,'open','tidy',?)",params![bot,p["memoryHash"]])?;
    let id = db.last();
    let op = "suggestion.accept";
    assert!(call_local(db, op, json!({"id":id}), Some("claim")).is_err());
    assert!(call_owner(db, op, json!({"id":id,"bot":lab.b["bot"]})).is_err());
    assert!(
        call_owner(
            db,
            op,
            json!({"id":id,"bot":bot,"callerSessionId":lab.a["chat"]})
        )
        .is_err()
    );
    assert!(call_owner(db, op, json!({"id":id,"bot":bot,"expectedRoot":"other"})).is_err());
    assert_eq!(db.profile(b.clone())?["memory"], p["memory"]);
    call_owner(db, op, json!({"id":id,"bot":bot}))?;
    assert_eq!(db.profile(b)?["memory"], "整理済み");
    Ok(())
}

#[test]
fn maintenance_secrets_and_preceding_lines() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let b = db.bot(bot)?;
    let path = Path::new(b.s("home"));
    for ordinary in [
        "eyJshort.payload.sig",
        "eyJ123456789.1234567890.1234567890",
        "eyJ1234567890.1234567890.123456789",
        "EYJ1234567890.1234567890.1234567890",
    ] {
        assert!(!look::sensitive(ordinary));
    }
    for secret in [
        "refresh_token=sample",
        "TEAM_API_KEY=sample",
        r#"{"password":"sample"}"#,
        "https://user:sample@example.org",
        "https://example.org/callback?jwt=eyJsample0102.test_input.sample-sig&view=1",
        "メモeyJsample0102.test_input.sample-sig。",
    ] {
        assert!(look::sensitive(secret));
        let before = format!("- {secret}\n- old\n");
        db.update_note(&b, "MEMORY.md", &before)?;
        db.update_note(&b, "MEMORY.md", "- ordinary\n")?;
        let row = db.last();
        memorylog::author(db, row, &json!({"kind":"chat","source":secret}))?;
        let h = memorylog::history(db, bot)?;
        assert!(!h.to_string().contains("sample"));
        assert_eq!(h["rows"][0]["undoable"], false);
    }
    let m = prepare_tidy(&lab)?;
    schedule::propose(
        db,
        &b,
        &m,
        "BEGIN MEMORY.md\n- 2026-03-09 example · from: password=sample\n- 2026-03-09 example\n- ordinary\nEND MEMORY.md",
    )?;
    let memory = db.profile(b.clone())?;
    assert!(memory.s("memory").contains("example") && !memory.s("memory").contains("password"));
    assert!(
        db.one("SELECT body FROM suggestions WHERE source=?", [m.n("id")])?
            .s("body")
            .is_empty()
    );
    db.exec(
        "UPDATE suggestions SET body='TEAM_API_KEY=sample' WHERE source=?",
        [m.n("id")],
    )?;
    assert!(
        !db.call("bots.tidyUp.get", &lab.a)?
            .to_string()
            .contains("sample")
    );
    fs::write(path.join(".orca-memory-pilot"), "")?;
    let status = "- 2026-01-01 PR #234 pending\n";
    db.update_note(&b, "MEMORY.md", status)?;
    let m = prepare_tidy(&lab)?;
    let live = format!("- password=sample\n{status}");
    db.update_note(&b, "MEMORY.md", &live)?;
    let through = || {
        db.one(
            "SELECT value FROM settings WHERE name='tidy.through/'||?",
            [bot],
        )
    };
    let checkpoint = through()?;
    assert!(schedule::propose(db, &b, &m, "[]").is_err());
    assert_eq!(db.profile(b.clone())?["memory"], live);
    assert_eq!(through()?, checkpoint);
    assert!(!db.has("SELECT 1 FROM memory_moves WHERE bot=?", [bot])?);
    assert!(
        !path.join("memory/journal").exists()
            || fs::read_dir(path.join("memory/journal"))?.count() == 0
    );
    db.update_note(&b, "MEMORY.md", &format!("- safe\n{status}"))?;
    schedule::propose(db, &b, &m, "[]")?;
    assert_eq!(db.profile(b)?["memory"], "- safe\n");
    Ok(())
}

#[test]
fn maintenance_history_undo_and_real_counts() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let b = db.bot(bot)?;
    let original = "- 2026-01-01 A\n- 2026-01-02 A\n- X\n";
    db.update_note(&b, "MEMORY.md", original)?;
    let topic = Path::new(b.s("home")).join("memory/already.md");
    fs::write(&topic, "- X\n")?;
    let m = prepare_tidy(&lab)?;
    schedule::propose(
        db,
        &b,
        &m,
        "BEGIN MEMORY.md\n- 2026-01-02 A\n- X\n- 2026-03-01 Y\nEND MEMORY.md\nBEGIN memory/already.md\n- X\nEND memory/already.md",
    )?;
    let last = || -> Result<V> { Ok(db.call("bots.tidyUp.get", &lab.a)?["tidyUp"]["last"].take()) };
    let summary = last()?;
    assert_eq!(summary["merged"], 1);
    assert_eq!(summary["filed"], json!([]));
    assert_eq!(summary["summary"]["changeCount"], 2);
    assert_eq!(db.profile(b.clone())?.s("memory").matches(" A").count(), 1);
    let rev = summary.s("rowId").parse::<i64>()?;
    db.call("bots.memory.edit", &json!({"bot":bot,"text":"outside"}))?;
    db.call("bots.memory.undo", &json!({"bot":bot,"id":rev}))?;
    assert!(last()?.yes("undone"));
    assert!(
        !db.call("bots.tidyUp.undo", &json!({"bot":bot,"id":rev}))?
            .yes("undone")
    );
    let after = db.profile(b)?;
    assert!(after.s("memory").contains("outside"));
    assert_eq!(after.s("memory").matches(" A").count(), 2);
    assert_eq!(fs::read_to_string(topic)?, "- X\n");
    db.exec("UPDATE revisions SET changes='bad' WHERE id=?", [rev])?;
    assert!(last()?["rowId"].is_null());
    assert_eq!(last()?["merged"], 1);
    Ok(())
}

#[test]
fn maintenance_topic_budget_follows_reply_order() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let b = db.bot(bot)?;
    let home = Path::new(b.s("home"));
    let lines = (0..21)
        .map(|i| format!("- 2026-02-03 fact{i}\n"))
        .collect::<Vec<_>>();
    db.update_note(&b, "MEMORY.md", &lines.concat())?;
    let m = prepare_tidy(&lab)?;
    let answer = format!(
        "BEGIN MEMORY.md\nEND MEMORY.md\nBEGIN memory/z.md\n{}END memory/z.md\nBEGIN memory/a.md\n{}END memory/a.md",
        lines[..19].concat(),
        lines[19..].concat()
    );
    schedule::propose(db, &b, &m, &answer)?;
    assert_eq!(
        fs::read_to_string(home.join("memory/z.md"))?,
        lines[..19].concat()
    );
    assert_eq!(fs::read_to_string(home.join("memory/a.md"))?, lines[19]);
    assert_eq!(db.profile(b)?["memory"], lines[20]);
    Ok(())
}

#[test]
fn maintenance_pilot_partial_failure_stops_after_ten() -> Result<()> {
    let lab = Lab::new()?;
    let db = &lab.db;
    let bot = lab.a.s("bot");
    let b = db.bot(bot)?;
    let home = Path::new(b.s("home"));
    fs::write(home.join(".orca-memory-pilot"), "")?;
    db.update_note(&b, "MEMORY.md", "- 2026-01-01 PR #204 pending\n")?;
    for _ in 0..9 {
        let mid = db.add(
            lab.a.s("chat"),
            "automation",
            "整理",
            false,
            &json!({"purpose":"tidy"}),
        )?;
        db.exec(
            "UPDATE messages SET delivery='failed',finished=? WHERE id=?",
            params![now(), mid],
        )?;
    }
    let m = prepare_tidy(&lab)?;
    db.exec(
        "UPDATE messages SET delivery='running' WHERE id=?",
        [m.n("id")],
    )?;
    schedule::propose(db, &b, &m, "[1] [2]")?;
    let state = db.call("bots.tidyUp.get", &lab.a)?;
    assert!(state["tidyUp"].s("error").contains("進捗だけ"));
    assert_eq!(state["tidyUp"]["setting"]["on"], false);
    assert!(state["tidyUp"]["last"]["summary"].yes("moreToAdd"));
    assert!(db.has(
        "SELECT 1 FROM messages WHERE purpose='tidy-off' AND chat=?",
        [lab.a.s("chat")]
    )?);
    assert!(db.has("SELECT 1 FROM memory_moves WHERE bot=?", [bot])?);
    assert!(!db.profile(b)?.s("memory").contains("pending"));
    Ok(())
}
