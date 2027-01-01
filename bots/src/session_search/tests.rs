//! Synthetic histories only. No environment-dependent discovery or running host.
use super::*;
use sources::{Message, Session};

fn db() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch("PRAGMA foreign_keys=ON")?;
    index::init(&conn)?;
    Ok(conn)
}

fn seed(conn: &Connection, n: i64, title: &str, cwd: &str, body: &str) -> Result<()> {
    let path = format!("/synthetic/{n}.jsonl");
    let updated = 1_700_000_000_000 + n;
    conn.execute(
        "INSERT INTO files(id,path,agent,modified,size) VALUES(?,?,'codex',?,10)",
        rusqlite::params![n, path, updated],
    )?;
    index::store(
        conn,
        n,
        Session {
            id: n.to_string(),
            title: title.into(),
            updated,
            cwd: Some(cwd.into()),
            branch: None,
            resume: Some("codex resume placeholder".into()),
            messages: vec![
                Message {
                    role: "assistant",
                    text: body.into(),
                    timestamp: Some(updated),
                },
                Message {
                    role: "tool",
                    text: "hiddenxyz".into(),
                    timestamp: None,
                },
            ],
        },
    )
}

fn page(conn: &Connection, p: V) -> Result<V> {
    query::page(conn, &p, i64::MIN, false)
}

fn ids(page: &V) -> Vec<&str> {
    page["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit.s("sessionId"))
        .collect()
}

#[test]
fn operators_agents_since_and_unspaced_text() -> Result<()> {
    let conn = db()?;
    seed(&conn, 1, "One", "/work/project", "以前の履歴を調べる")?;
    seed(&conn, 2, "Two", "/work/project/src", "以前の履歴を調べる")?;
    seed(&conn, 3, "Three", "/work/project2", "以前の履歴を調べる")?;
    seed(&conn, 4, "Four", "C:\\Work\\Agent A", "例")?;
    let scoped = page(
        &conn,
        json!({"query":"履歴","filters":{"agents":["codex","pi"],"scopePaths":["/work/project/"],"sort":"newest"}}),
    )?;
    assert_eq!(ids(&scoped), ["2", "1"]);
    assert_eq!(
        scoped["hits"][0]["evidence"]["snippet"],
        "以前の[[履歴]]を調べる"
    );
    assert_eq!(
        scoped["hits"][0]["evidence"]["timestamp"],
        "2023-11-14T22:13:20.002Z"
    );
    assert_eq!(scoped["hits"][0]["messageCount"], 1);
    let refined = page(
        &conn,
        json!({"query":"repo:project path:src 履歴","filters":{"since":"2023-11-15T07:13:20.0011+09:00"}}),
    )?;
    assert_eq!(ids(&refined), ["2"]);
    assert_eq!(
        iso_ms(&conn, "2023-11-15T07:13:20.0011+0900")?,
        1_700_000_000_002
    );
    for invalid in [
        "2023-11-14",
        "2023-11-14T22:13:20",
        "2023-02-29T22:13:20Z",
        "2023-11-14T23:59:60Z",
    ] {
        assert!(iso_ms(&conn, invalid).is_err());
    }
    assert_eq!(
        ids(&page(
            &conn,
            json!({"query":"repo:'Agent A'","filters":{"scopePaths":["c:/work"]}})
        )?),
        ["4"]
    );
    assert!(
        page(
            &conn,
            json!({"query":"test","filters":{"scopePaths":vec!["/";65]}})
        )
        .is_err()
    );
    assert_eq!(
        page(&conn, json!({"query":"test","filters":{"agents":["pi"]}}))?,
        unavailable("unsupported-agent")
    );
    for scope in ["conversation", "all"] {
        assert!(ids(&page(&conn, json!({"query":"hiddenxyz","scope":scope}))?).is_empty());
    }
    Ok(())
}

#[test]
fn phrase_and_or_repair_and_title_fit() -> Result<()> {
    let conn = db()?;
    seed(&conn, 1, "unrelated", "/", "retry queue soon")?;
    seed(&conn, 2, "Email", "/", "queue may retry again")?;
    seed(&conn, 3, "サーバーAPI", "/", "restart process")?;
    seed(&conn, 4, "API", "/", "restart service")?;
    seed(&conn, 5, "API staging", "/", "unrelated")?;
    let ask = |s: &str| page(&conn, json!({"query":s,"debug":true}));
    let result = ask("retry queue")?;
    assert_eq!(ids(&result), ["1"]);
    assert_eq!(result["debug"]["route"], "phrase");
    assert_eq!(ask("retry again queue")?["debug"]["route"], "and");
    assert_eq!(ask("retry missing")?["debug"]["route"], "or");
    assert_eq!(ask("restatr")?["debug"]["route"], "typo+or");
    assert_eq!(
        ask("restatr")?["debug"]["repairedTerms"],
        json!(["restart"])
    );
    assert_eq!(ids(&ask("api")?), ["4", "5", "3"]);
    assert!(ids(&ask("ai")?).is_empty());
    assert!(ids(&page(&conn, json!({"query":"api","titles":false}))?).is_empty());
    assert_eq!(
        ids(&page(
            &conn,
            json!({"query":"invisible","namedSessions":[{"agent":"codex","sessionId":"1"}]})
        )?),
        ["1"]
    );
    Ok(())
}

#[test]
fn inner_words_and_periods_preserve_evidence() -> Result<()> {
    let conn = db()?;
    for (index, text) in [
        "Open refundService.ts",
        "refund refund service: rounding is wrong in src/billing/refundService.ts:42",
        "Edited src/billing/refundService.js and src/index.ts",
        "We need a retry queue for the webhooks",
        "Add a retry queue.",
        "The queue will retry",
        "Done",
        "See src/billing/refundService.ts",
    ]
    .into_iter()
    .enumerate()
    {
        seed(&conn, index as i64 + 1, "", "/", text)?;
    }
    let search = |q: &str| page(&conn, json!({"query":q,"scope":"conversation"}));
    assert_eq!(ids(&search("refundService.ts")?), ["1", "8", "2"]);
    assert_eq!(ids(&search("retry queue")?), ["4", "5"]);
    assert_eq!(ids(&search("rounding refundService.ts")?), ["2", "1"]);
    Ok(())
}

#[test]
fn caps_and_generation_bound_pages() -> Result<()> {
    let conn = db()?;
    for i in 1..=601 {
        seed(&conn, i, "", "/", "needle")?;
    }
    let first = page(&conn, json!({"query":"needle"}))?;
    assert_eq!(ids(&first).len(), 20);
    assert_eq!(first["truncated"]["candidates"], true);
    let cursor = &first["page"]["cursor"];
    let next = page(&conn, json!({"query":"needle","limit":101,"cursor":cursor}))?;
    assert_eq!(ids(&next).len(), 100);
    assert!(ids(&next).iter().all(|id| !ids(&first).contains(id)));
    assert_eq!(
        page(&conn, json!({"query":"other","cursor":cursor}))?["kind"],
        "malformed-cursor"
    );
    assert_eq!(
        page(&conn, json!({"query":"needle","cursor":"%"}))?["kind"],
        "malformed-cursor"
    );
    conn.execute("UPDATE state SET generation=generation+1", [])?;
    assert_eq!(
        page(&conn, json!({"query":"needle","cursor":cursor}))?["kind"],
        "stale-cursor"
    );
    assert!(plan::Plan::parse(&"😀".repeat(257)).truncated);
    assert!(plan::Plan::parse(&"a ".repeat(49)).truncated);
    Ok(())
}

const SET: &str = "aiVault.setSearchEnabled";
const STATUS: &str = "aiVault.searchStatus";
const SEARCH: &str = "aiVault.searchSessions";
const CLEAR: &str = "aiVault.clearSearchIndex";
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn synthetic() -> Result<Temp> {
    let path = env::temp_dir().join(uid());
    fs::create_dir(&path)?;
    Ok(Temp(path.canonicalize()?))
}

fn history(home: &Path, id: &str, text: &str) -> Result<PathBuf> {
    let folder = home.join(".codex/sessions");
    fs::create_dir_all(&folder)?;
    let path = folder.join(format!("rollout-{id}.jsonl"));
    let meta = json!({"type":"session_meta","payload":{"id":id,"cwd":"/work/project"}});
    let row = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}});
    fs::write(&path, format!("{meta}\n{row}\n"))?;
    Ok(path)
}

#[test]
fn consent_change_disable_and_clear() -> Result<()> {
    let home = synthetic()?;
    let dir = home.0.join("ai-vault");
    let refused = || -> Result<PathBuf> { panic!("discovery before consent") };
    let run = |op: &str, p: V| request(&dir, || Ok(home.0.clone()), op, &p);
    assert_eq!(
        request(&dir, refused, STATUS, &json!({}))?,
        idle(false, None)
    );
    assert_eq!(
        request(&dir, refused, SEARCH, &json!({"query":"test"}))?,
        unavailable("disabled")
    );
    assert!(!dir.exists());
    for d in [0, 3651] {
        assert!(run(SET, json!({"enabled":true,"historyDays":d})).is_err());
    }
    let path = history(&home.0, "sample", "test record")?;
    let old = history(&home.0, "old", "test record")?;
    fs::File::open(&old)?.set_modified(SystemTime::now() - Duration::from_secs(2 * 86400))?;
    let status = run(
        SET,
        json!({"enabled":true,"freshness":"wait-until-current"}),
    )?;
    assert_eq!(status["phase"], "current");
    assert_eq!(status["filesIndexed"], 2);
    let first = run(SEARCH, json!({"query":"test","limit":1}))?;
    assert_eq!(first["hits"][0]["resumeCommand"], "codex resume sample");
    let cursor = &first["page"]["cursor"];
    run(CLEAR, json!({"freshness":"wait-until-current"}))?;
    assert_eq!(
        run(SEARCH, json!({"query":"test","cursor":cursor}))?["kind"],
        "stale-cursor"
    );
    let updated = run(
        SET,
        json!({"enabled":true,"historyDays":1,"freshness":"wait-until-current"}),
    )?;
    assert_eq!(updated["filesIndexed"], 1);
    let lock = platform::read_regular(&dir.join("writer.lock"), true)?;
    lock.lock()?;
    let partial = with_budget(
        &dir,
        refused,
        SEARCH,
        &json!({"query":"test","freshness":"wait-until-current"}),
        Duration::from_millis(10),
    )?;
    assert_eq!(ids(&partial), ["sample"]);
    assert_eq!(partial["truncated"]["freshness"], true);
    drop(lock);
    assert_eq!(
        request(&dir, refused, SET, &json!({"enabled":false}))?["enabled"],
        false
    );
    assert!(dir.join(DATABASE).exists());
    assert_eq!(
        request(&dir, refused, SEARCH, &json!({"query":"test"}))?,
        unavailable("disabled")
    );
    request(&dir, refused, CLEAR, &json!({}))?;
    assert!(!dir.join(DATABASE).exists());
    assert!(path.is_file());
    Ok(())
}

#[test]
fn interruption_failure_retry_and_delete() -> Result<()> {
    let conn = db()?;
    let home = synthetic()?;
    let path = history(&home.0, "sample", "old message")?;
    let pass = |seconds| {
        index::reconcile(
            &conn,
            &home.0,
            i64::MIN,
            Instant::now() + Duration::from_secs(seconds),
        )
    };
    assert!(!pass(0)?);
    assert_eq!(index::status(&conn, None, i64::MIN, false)?["filesDue"], 1);
    assert!(pass(5)?);
    fs::write(&path, b"{broken")?;
    assert!(pass(5)?);
    let degraded = index::status(&conn, None, i64::MIN, false)?;
    assert_eq!(degraded["phase"], "degraded");
    assert_eq!(degraded["filesFailed"], 1);
    assert_eq!(ids(&page(&conn, json!({"query":"old"}))?), ["sample"]);
    history(&home.0, "sample", "updated text")?;
    assert!(pass(5)?);
    assert!(ids(&page(&conn, json!({"query":"old"}))?).is_empty());
    assert_eq!(ids(&page(&conn, json!({"query":"updated"}))?), ["sample"]);
    fs::remove_file(path)?;
    assert!(pass(5)?);
    assert_eq!(
        index::status(&conn, None, i64::MIN, false)?["phase"],
        "degraded"
    );
    assert!(pass(5)?);
    assert!(ids(&page(&conn, json!({"query":"updated"}))?).is_empty());
    Ok(())
}

#[test]
fn archive_and_live_retire_only_on_a_confirmed_listing() -> Result<()> {
    let conn = db()?;
    let home = synthetic()?;
    let codex = home.0.join(".codex");
    let archive = codex.join("archived_sessions");
    let offline = home.0.join("offline");
    let keep = history(&home.0, "live", "retirement")?;
    let other = history(&home.0, "archive", "retirement")?;
    fs::create_dir(&archive)?;
    fs::rename(&other, archive.join(other.file_name().unwrap()))?;
    let pass = |count: i64, phase: &str| -> Result<()> {
        assert!(index::reconcile(
            &conn,
            &home.0,
            i64::MIN,
            Instant::now() + Duration::from_secs(5)
        )?);
        let status = index::status(&conn, None, i64::MIN, false)?;
        assert_eq!(status["filesIndexed"], count, "{status}");
        assert_eq!(status["phase"], phase, "{status}");
        Ok(())
    };
    pass(2, "current")?;
    fs::rename(&codex, &offline)?;
    for _ in 0..2 {
        pass(2, "degraded")?;
    }
    fs::create_dir(&codex)?;
    for _ in 0..2 {
        pass(2, "degraded")?;
    }
    fs::remove_dir(&codex)?;
    fs::rename(&offline, &codex)?;
    pass(2, "current")?;
    fs::remove_dir_all(archive)?;
    pass(2, "degraded")?;
    pass(1, "current")?;
    history(&home.0, "replacement", "replacement")?;
    fs::remove_file(keep)?;
    pass(1, "current")?;
    assert!(ids(&page(&conn, json!({"query":"retirement"}))?).is_empty());
    Ok(())
}

#[test]
fn metadata_alone_can_move_or_rename_a_hit() -> Result<()> {
    let conn = db()?;
    let home = synthetic()?;
    history(&home.0, "named", "untitled")?;
    let agy = home.0.join(".gemini/antigravity-cli");
    let logs = agy.join("brain/session/.system_generated/logs");
    fs::create_dir_all(&logs)?;
    fs::write(
        logs.join("transcript.jsonl"),
        json!({"type":"REQUEST","source":"USER","content":"migration"}).to_string(),
    )?;
    let scope = |path: &str| {
        page(
            &conn,
            json!({"query":"migration","filters":{"scopePaths":[path]}}),
        )
    };
    let pass = || {
        index::reconcile(
            &conn,
            &home.0,
            i64::MIN,
            Instant::now() + Duration::from_secs(5),
        )
    };
    let metadata = agy.join("history.jsonl");
    fs::write(
        &metadata,
        json!({"conversationId":"session","workspace":"/first"}).to_string(),
    )?;
    pass()?;
    assert_eq!(ids(&scope("/first")?), ["session"]);
    let names = home.0.join(".codex/session_index.jsonl");
    fs::write(
        &names,
        json!({"id":"named","thread_name":"renamed"}).to_string(),
    )?;
    fs::write(
        &metadata,
        json!({"conversationId":"session","workspace":"/second"}).to_string(),
    )?;
    pass()?;
    assert!(ids(&scope("/first")?).is_empty());
    assert_eq!(ids(&scope("/second")?), ["session"]);
    assert_eq!(ids(&page(&conn, json!({"query":"renamed"}))?), ["named"]);
    fs::remove_file(names)?;
    fs::write(
        &metadata,
        format!(
            "{}\n{{",
            json!({"conversationId":"session","workspace":"/partial"})
        ),
    )?;
    pass()?;
    assert!(ids(&scope("/partial")?).is_empty());
    assert!(ids(&page(&conn, json!({"query":"renamed"}))?).is_empty());
    Ok(())
}

#[test]
fn fresh_joins_a_short_writer_and_then_reconciles() -> Result<()> {
    let home = synthetic()?;
    let dir = home.0.join("ai-vault");
    let run = |op: &str, p: V| request(&dir, || Ok(home.0.clone()), op, &p);
    run(SET, json!({"enabled":true}))?;
    let lock = platform::read_regular(&dir.join("writer.lock"), true)?;
    lock.lock()?;
    history(&home.0, "ready", "afterwait")?;
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        drop(lock);
    });
    let hit = run(
        SEARCH,
        json!({"query":"afterwait","freshness":"wait-until-current"}),
    )?;
    release.join().unwrap();
    assert_eq!(ids(&hit), ["ready"]);
    assert_eq!(hit["truncated"]["freshness"], false);
    Ok(())
}

#[test]
fn windows_and_wsl_scope_identity() -> Result<()> {
    let conn = db()?;
    seed(&conn, 1, "", r"\\wsl$\Ubuntu\home\Repo", "message")?;
    seed(&conn, 2, "", "//wsl.localhost/ubuntu/home/repo", "message")?;
    let scoped = page(
        &conn,
        json!({"query":"message","filters":{"scopePaths":["//WSL.localhost/Ubuntu/home/Repo/"]}}),
    )?;
    assert_eq!(ids(&scoped), ["1"]);
    let mut paths = vec!["/none"; 65];
    paths.push("//wsl$/ubuntu/home");
    let expanded = page(
        &conn,
        json!({"query":"message","filters":{"scopePaths":paths},"_resolvedScope":true}),
    )?;
    assert_eq!(ids(&expanded), ["2", "1"]);
    Ok(())
}

#[test]
fn bot_search_requires_an_unambiguous_home_session() -> Result<()> {
    let root = synthetic()?;
    let db = Store::open(&root.0)?;
    let a = db.call("bot.save", &json!({"name":"Owner A","agent":"codex"}))?;
    let b = db.call("bot.save", &json!({"name":"Owner B","agent":"codex"}))?;
    let bot = db.bot(a.s("bot"))?;
    let home = bot.s("home");
    let query = |q: &str| {
        call_owner(
            &db,
            "bots.chats.search",
            json!({"botId":a["bot"],"query":q}),
        )
    };
    db.exec("UPDATE chats SET session='1' WHERE id=?", [a.s("chat")])?;
    db.exec("UPDATE chats SET session='2' WHERE id=?", [b.s("chat")])?;
    let worker = db.new_chat(&bot, "worker name", "worker", &json!({"parent":a["chat"]}))?;
    db.exec("UPDATE chats SET session='3' WHERE id=?", [&worker])?;
    // Insertion order can differ from the Dispatch's actual start time.
    let dispatch = |at: i64, label: &str| -> Result<String> {
        let item = db.tx(true, || {
            work::change(
                &db,
                "item.add",
                &json!({"chat":a["chat"],"title":format!("fixture {at}")}),
                None,
                &mut Effects::default(),
            )
        })?;
        db.exec(
            "INSERT INTO dispatches(worker,parent,item,state,created,ended,label) VALUES(?,?,?,'reported',?,?,?)",
            params![worker, a["chat"], item["item"], at, at + 1,label],
        )?;
        Ok(db.last().to_string())
    };
    let latest = dispatch(2, "recent task")?;
    let earlier = dispatch(1, "previoustask")?;
    assert_eq!(
        query("previoustask")?["matches"],
        json!([{"chatId":a["chat"],"workerKeys":[earlier]}])
    );
    assert_eq!(query("deeptext")?["matches"], json!([]));
    // Prebuild a read-only snapshot. No writer.lock, so the test has no path
    // to account discovery even while the index is enabled.
    let dir = db.root.join("ai-vault");
    fs::create_dir(&dir)?;
    fs::write(dir.join("search.lock"), "")?;
    fs::write(dir.join("search.json"), json!({"enabled":true}).to_string())?;
    let snapshot = Connection::open(dir.join(DATABASE))?;
    index::init(&snapshot)?;
    seed(
        &snapshot,
        1,
        "externalname",
        home,
        "deeptext privatebody pageboundary",
    )?;
    seed(&snapshot, 2, "name", home, "foreigntext")?;
    seed(&snapshot, 3, "name", home, "workertext")?;
    seed(&snapshot, 4, "name", home, "unboundtext")?;
    seed(
        &snapshot,
        5,
        "name",
        &format!("{home}-sibling"),
        "siblingtext",
    )?;
    for n in 6..=105 {
        seed(&snapshot, n, "name", home, "pageboundary")?;
    }
    drop(snapshot);
    let result = query("deeptext")?;
    assert_eq!(
        result["matches"],
        json!([{"chatId":a["chat"],"workerKeys":null}])
    );
    assert_eq!(result["hits"], json!([]));
    assert!(!result.to_string().contains("privatebody"));
    // The limit applies before mapping hits to the bot's own sessions.
    for q in ["foreigntext", "unboundtext", "externalname", "pageboundary"] {
        assert_eq!(query(q)?["matches"], json!([]));
    }
    assert_eq!(
        query("workertext")?["matches"],
        json!([{"chatId":a["chat"],"workerKeys":[latest]}])
    );
    for field in [
        json!({"person":"someone"}),
        json!({"shared":true}),
        json!({"teammate":true}),
        json!({"searchBody":false}),
    ] {
        let mut p = json!({"botId":a["bot"],"query":"deeptext"});
        p.as_object_mut()
            .unwrap()
            .extend(field.as_object().unwrap().clone());
        assert_eq!(
            call_owner(&db, "bots.chats.search", p)?["matches"],
            json!([])
        );
    }
    db.exec("UPDATE chats SET session='5' WHERE id=?", [a.s("chat")])?;
    assert_eq!(query("siblingtext")?["matches"], json!([]));
    db.exec("UPDATE chats SET session='1' WHERE id=?", [a.s("chat")])?;
    db.exec("UPDATE chats SET session='1' WHERE id=?", [b.s("chat")])?;
    assert_eq!(query("deeptext")?["matches"], json!([]));
    db.exec("UPDATE chats SET session='2' WHERE id=?", [b.s("chat")])?;
    db.exec("UPDATE chats SET agent='claude' WHERE id=?", [a.s("chat")])?;
    assert_eq!(query("deeptext")?["matches"], json!([]));
    db.exec(
        "UPDATE chats SET agent='codex',cwd='/elsewhere' WHERE id=?",
        [a.s("chat")],
    )?;
    assert_eq!(query("deeptext")?["matches"], json!([]));
    db.exec(
        "UPDATE chats SET cwd=?,title='Title fallback' WHERE id=?",
        params![home, a["chat"]],
    )?;
    let moved = root.0.join("offline");
    fs::rename(home, &moved)?;
    assert_eq!(query("deeptext")?["matches"], json!([]));
    assert_eq!(query("fallback")?["matches"][0]["chatId"], a["chat"]);
    fs::rename(moved, home)?;
    fs::write(dir.join(DATABASE), "invalid")?;
    assert_eq!(query("deeptext")?["matches"], json!([]));
    assert_eq!(query("fallback")?["matches"][0]["chatId"], a["chat"]);
    let failure = call_owner(
        &db,
        "bots.chats.search",
        json!({"botId":"missing","query":"fallback"}),
    )
    .unwrap_err();
    assert!(failure.to_string().contains("bot_not_found"));
    Ok(())
}
