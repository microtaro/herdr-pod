// A caller on this host may ask its registered, enabled servers once.
// Do not forward chat handles, account data, settings or other servers' routes.
use super::*;

fn safe_line(raw: &str, max: usize) -> String {
    raw.chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(*ch,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(max)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn public(db: &Store) -> Result<V> {
    if !db.features()?.bots {
        return Ok(json!({"environmentId":identity(db)?,"bots":[],"botsEnabled":false}));
    }
    let mut bots=db.rows("SELECT id,name,agent,paused,home FROM bots WHERE archived=0 AND id NOT LIKE 'project:%' ORDER BY position,created,rowid LIMIT 1000",[])?;
    for bot in &mut bots {
        let soul = Path::new(bot.s("home")).join("SOUL.md");
        bot.as_object_mut().unwrap().remove("home");
        bot["specialty"] = json!(homes::roster_description(&soul));
        bot["paused"] = json!(bot.yes("paused"));
        bot["linked"] = json!([]);
    }
    Ok(json!({"environmentId":identity(db)?,"bots":bots,"botsEnabled":db.features()?.bots}))
}

fn descriptor(servers: &[V], entry: &V) -> V {
    let name = safe_line(entry.s("name"), 200);
    let on = if name.is_empty()
        || name != entry["name"]
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || "._-".contains(c))
        || name.starts_with('-')
        || servers.iter().any(|s| {
            s["environmentId"] != entry["environmentId"]
                && (s["name"] == name || s["environmentId"] == name)
        }) {
        entry.s("environmentId")
    } else {
        &name
    };
    json!({"name":name,"on":on})
}

fn merge(result: &mut V, servers: &[V], answers: &[V], catalog: &[V]) -> Result<()> {
    let mut unreachable = vec![];
    let bots = result["bots"]
        .as_array_mut()
        .context("ボットの一覧を確認できません")?;
    for (entry, answer) in servers.iter().zip(answers) {
        let server = descriptor(catalog, entry);
        let Some(rows) = answer["bots"].as_array().filter(|_| {
            answer["environmentId"] == entry["environmentId"] && answer["botsEnabled"] == true
        }) else {
            unreachable.push(json!({"name":server["name"]}));
            continue;
        };
        for row in rows.iter().take(1000) {
            let id = row.s("id");
            let name = safe_line(row.s("name"), 200);
            if !(1..=100).contains(&id.len())
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                || name.is_empty()
                || !row["paused"].is_boolean()
                || !agents::ALL.contains(&row.s("agent"))
            {
                continue;
            }
            let specialty = safe_line(row.s("specialty"), 120);
            let linked: Vec<_> = row["linked"]
                .as_array()
                .into_iter()
                .flatten()
                .take(64)
                .filter_map(V::as_str)
                .map(|s| safe_line(s, 120))
                .filter(|s| !s.is_empty())
                .collect();
            let agent = if row["agent"] == "agy" {
                "antigravity"
            } else {
                row.s("agent")
            };
            bots.push(
                json!({"id":id,"name":name,"agent":agent,"paused":row["paused"],"linked":linked,
                "specialty":(!specialty.is_empty()).then_some(specialty),"server":server}),
            );
        }
    }
    result["unreachable"] = json!(unreachable);
    Ok(())
}

// Hints for an undeliverable local address, never an authorization or a
// replacement destination. Only the id and name survive a CLI invocation.
// A timeout leaves the last good hints usable. A changed binding invalidates
// them even if a display name or alias is recycled.
fn binding(server: &V) -> String {
    store::hash(&json!([server["environmentId"], server["core"], server["cli"]]).to_string())
}

pub(super) fn forget(db: &Store, environment: &str) -> Result<()> {
    db.exec(
        "DELETE FROM settings WHERE name=?",
        [format!("peer.roster/{environment}")],
    )?;
    Ok(())
}

fn remember(db: &Store, targets: &[V], answers: &[V], view: &V, catalog: &[V]) -> Result<()> {
    if targets.is_empty()
        || db.conn.is_readonly(rusqlite::MAIN_DB)?
        || db.one("PRAGMA query_only", [])?.yes("query_only")
    {
        return Ok(());
    }
    db.tx(true, || {
        let current = listed(db)?;
        for (row, answer) in targets.iter().zip(answers) {
            if !current.contains(row) || answer.is_null() {
                continue;
            }
            if answer["environmentId"] != row["environmentId"] || answer["botsEnabled"] != true {
                forget(db, row.s("environmentId"))?;
                continue;
            }
            if !answer["bots"].is_array() {
                continue;
            }
            let server = descriptor(catalog, row);
            let names: Vec<_> = view["bots"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|bot| bot["server"] == server)
                .map(|bot| json!({"id":bot["id"],"name":bot["name"]}))
                .collect();
            let value = json!({"binding":binding(row),"bots":names});
            db.exec(
                "INSERT INTO settings(name,value) VALUES(?,?)
                ON CONFLICT(name) DO UPDATE SET value=excluded.value WHERE value<>excluded.value",
                params![format!("peer.roster/{}", row.s("environmentId")), value],
            )?;
        }
        Ok(())
    })
}

pub(crate) fn known(db: &Store) -> Result<Vec<V>> {
    let targets = listed(db)?;
    let mut known = vec![];
    for server in targets.iter().filter(|s| s.yes("enabled")) {
        let Some(row) = db
            .rows(
                "SELECT value FROM settings WHERE name=?",
                [format!("peer.roster/{}", server.s("environmentId"))],
            )?
            .pop()
        else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<V>(row.s("value")) else {
            continue;
        };
        if value["binding"] != binding(server) {
            continue;
        }
        let hint = descriptor(&targets, server);
        for bot in value["bots"].as_array().into_iter().flatten().take(1000) {
            if !bot.s("id").is_empty() && !bot.s("name").is_empty() {
                known.push(json!({"id":bot["id"],"name":bot["name"],"server":hint}));
            }
        }
    }
    Ok(known)
}

pub(crate) fn append(db: &Store, result: &mut V) -> Result<()> {
    let targets: Vec<_> = listed(db)?
        .into_iter()
        .filter(|s| s.yes("enabled"))
        .collect();
    let mut answers = vec![V::Null; targets.len()];
    for (chunk, results) in targets.chunks(4).zip(answers.chunks_mut(4)) {
        thread::scope(|scope| {
            for (host, answer) in chunk.iter().zip(results) {
                scope.spawn(move || {
                    *answer =
                        send(host, "peer.roster", json!({"publicRoster":true})).unwrap_or_default();
                });
            }
        });
    }
    let current = listed(db)?;
    for (host, result) in targets.iter().zip(&mut answers) {
        if !current.contains(host) {
            *result = V::Null;
        }
    }
    // Disabled registrations reserve their id and display name in --on too.
    merge(result, &targets, &answers, &current)?;
    // Cache failure cannot turn a successful roster read into a failed one.
    let _ = remember(db, &targets, &answers, result, &current);
    Ok(())
}

#[test]
fn list_preserves_scope() -> Result<()> {
    let list = json!([{"environmentId":"A","name":"Lab"},{"environmentId":"B","name":"Lab"},{"environmentId":"C","name":"West"}]);
    let servers = list.as_array().unwrap();
    let mut view = json!({"bots":[{"id":"same","self":true}]});
    let row = json!({"id":"same","name":"Lab\nBot","agent":"codex","paused":false,"chat":"private","self":true,"choices":true,"linked":["a"]});
    let answers = [
        json!({"environmentId":"A","botsEnabled":true,"bots":[row,{"id":"oops:1"}]}),
        V::Null,
        json!({"environmentId":"A","botsEnabled":true,"bots":[row]}),
    ];
    merge(&mut view, servers, &answers, servers)?;
    assert_eq!(view["unreachable"], json!([{"name":"Lab"},{"name":"West"}]));
    assert_eq!(view["bots"].as_array().unwrap().len(), 2);
    assert_eq!(
        view["bots"][1],
        json!({"id":"same","name":"LabBot","agent":"codex","paused":false,"linked":["a"],"specialty":null,"server":{"name":"Lab","on":"A"}})
    );
    Ok(())
}

#[test]
fn known_names_follow_the_registered_route() -> Result<()> {
    let path = env::temp_dir().join(format!("pod-roster-{}", uid()));
    let db = Store::open(&path)?;
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES('R','west','West','AA','herdr-bots',0)",[])?;
    let servers = listed(&db)?;
    let answer = json!({"environmentId":"R","botsEnabled":true,"bots":[
        {"id":"b","name":"Test","agent":"codex","specialty":"secret","paused":false,"linked":[]}]});
    let mut view = json!({"bots":[]});
    let mut catalog = servers.clone();
    catalog.push(json!({"name":"West","environmentId":"other","enabled":0}));
    merge(&mut view, &servers, std::slice::from_ref(&answer), &catalog)?;
    assert_eq!(view["bots"][0]["server"]["on"], "R");
    remember(&db, &servers, &[answer], &view, &catalog)?;
    remember(&db, &servers, &[V::Null], &json!({"bots":[]}), &catalog)?;
    let reopened = Store::open(&path)?;
    assert_eq!(
        known(&reopened)?,
        vec![json!({"id":"b","name":"Test","server":{"name":"West","on":"West"}})]
    );
    assert!(
        !db.one("SELECT value FROM settings WHERE name='peer.roster/R'", [])?
            .s("value")
            .contains("secret")
    );
    db.exec("UPDATE pod_servers SET core='BB'", [])?;
    assert!(known(&reopened)?.is_empty());
    db.exec("UPDATE pod_servers SET core='AA',name='新しい名前'", [])?;
    assert_eq!(known(&db)?[0]["server"]["name"], "新しい名前");
    call(&db, "servers.disable", &json!({"environmentId":"R"}))?;
    assert!(known(&reopened)?.is_empty());
    assert!(!db.has("SELECT 1 FROM settings WHERE name='peer.roster/R'", [])?);
    drop((db, reopened));
    fs::remove_dir_all(path)?;
    Ok(())
}
