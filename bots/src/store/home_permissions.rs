//! U075, U076. Orca 1.4.329 bot-home-permission-sync.ts and
//! bot-controller-store.ts (homesFollowed). The host supplies supported modes.
use super::*;
use std::collections::HashSet;

const DEFAULT_KEYS: [&str; 3] = [
    "agentPermissionDefault",
    "agentPermissionOverrides",
    "nativeChatPermissionMode",
];

fn choice(mode: &str) -> bool {
    matches!(
        mode,
        "own" | "ask" | "auto" | "accept-edits" | "full-access"
    )
}

fn compatible<'a>(mode: &'a str, supported: &[&str]) -> Option<&'a str> {
    if supported.is_empty() {
        None
    } else if mode == "own" || supported.contains(&mode) {
        Some(mode)
    } else {
        Some("ask")
    }
}

fn configured<'a>(
    agent: &str,
    fixed: Option<&'a str>,
    defaults: &'a V,
    supported: &[&str],
) -> Option<&'a str> {
    let all = defaults.s(DEFAULT_KEYS[0]);
    let local = defaults[DEFAULT_KEYS[1]].s(agent);
    compatible(
        fixed.unwrap_or_else(|| {
            if !choice(all) {
                defaults.s(DEFAULT_KEYS[2])
            } else if choice(local) {
                local
            } else {
                all
            }
        }),
        supported,
    )
}

struct Seat<'a> {
    id: &'a str,
    group: bool,
    readable: bool,
    current: &'a str,
    provider: &'a str,
    modes: &'a [&'a str],
}

fn apply<'a>(
    seats: impl IntoIterator<Item = Seat<'a>>,
    fixed: Option<&str>,
    defaults: &V,
    followed: &V,
    follow_only: bool,
    full_blocked: bool,
    mut write: impl FnMut(&str, &str) -> Result<()>,
) -> V {
    let mut changes = json!({});
    if follow_only && fixed.is_some() {
        return changes;
    }
    let mut visited = HashSet::new();
    for seat in seats {
        let id = seat.id;
        if !visited.insert(id) || !seat.readable {
            continue;
        }
        let entry = followed[id].as_str().filter(|_| follow_only);
        if entry == Some("picked") {
            continue;
        }
        let Some(mode) = configured(seat.provider, fixed, defaults, seat.modes) else {
            continue;
        };
        let current = seat.current;
        changes[id] = if follow_only && entry.is_none() && seat.group {
            json!(if current == mode { mode } else { "picked" })
        } else if entry
            .is_some_and(|prior| compatible(prior, seat.modes).unwrap_or(prior) != current)
        {
            json!("picked")
        } else if mode == "full-access" && current != mode && full_blocked {
            if choice(current) {
                json!(current)
            } else {
                V::Null
            }
        } else if current == mode {
            json!(mode)
        } else if let Err(error) = write(id, mode) {
            eprintln!("会話 {id} に権限を適用できませんでした。{error}");
            V::Null
        } else {
            json!(mode)
        };
    }
    changes
}

fn merged(
    prior: &V,
    changes: &V,
    replace: bool,
    homes: &HashSet<&str>,
    active_groups: Option<&HashSet<&str>>,
) -> V {
    let mut entries = if replace {
        Default::default()
    } else {
        prior.as_object().cloned().unwrap_or_default()
    };
    for (id, value) in changes.as_object().into_iter().flatten() {
        if !replace && entries.get(id).is_some_and(|v| v == "picked") {
            continue;
        }
        if value.is_null() {
            entries.remove(id);
        } else {
            entries.insert(id.clone(), value.clone());
        }
    }
    entries.retain(|key, _| {
        homes.contains(key.as_str())
            || active_groups.map_or_else(
                || key.starts_with("bot-group-member-"),
                |g| g.contains(key.as_str()),
            )
    });
    if entries.is_empty() {
        V::Null
    } else {
        V::Object(entries)
    }
}

#[test]
fn reset_and_follow_only() {
    let modes = &["ask", "auto", "full-access"][..];
    let defaults = json!({"agentPermissionDefault":"own","nativeChatPermissionMode":"auto","agentPermissionOverrides":{"codex":"ask"}});
    assert_eq!(configured("codex", None, &defaults, modes), Some("ask"));
    assert_eq!(configured("claude", None, &defaults, modes), Some("own"));
    assert_eq!(
        configured(
            "codex",
            None,
            &json!({"nativeChatPermissionMode":"auto"}),
            modes
        ),
        Some("auto")
    );
    assert_eq!(
        configured("codex", Some("accept-edits"), &defaults, modes),
        Some("ask")
    );
    let seat = |id, current| Seat {
        id,
        current,
        group: false,
        readable: true,
        provider: "codex",
        modes,
    };
    let seats = || {
        [
            seat("home", "own"),
            seat("home", "own"),
            seat("picked", "auto"),
            seat("different", "own"),
            seat("same", "ask"),
            seat("failed", "own"),
            Seat {
                group: true,
                ..seat("first", "auto")
            },
            Seat {
                group: true,
                ..seat("adopt", "ask")
            },
            Seat {
                readable: false,
                ..seat("closed", "own")
            },
            Seat {
                modes: &[],
                ..seat("none", "own")
            },
        ]
    };
    let prior = json!({"home":"own","picked":"picked","different":"auto","same":"accept-edits"});
    let mut writes = vec![];
    let changes = apply(seats(), None, &defaults, &prior, true, false, |id, mode| {
        writes.push((id.to_owned(), mode.to_owned()));
        ensure!(id != "failed", "test");
        Ok(())
    });
    assert_eq!(
        changes,
        json!({"home":"ask","different":"picked","same":"ask","failed":null,"first":"picked","adopt":"ask"})
    );
    assert_eq!(
        writes,
        [
            ("home".into(), "ask".into()),
            ("failed".into(), "ask".into())
        ]
    );
    assert_eq!(
        apply(
            seats(),
            Some("auto"),
            &defaults,
            &prior,
            true,
            false,
            |_, _| panic!()
        ),
        json!({})
    );
    let changed = apply(
        seats(),
        Some("full-access"),
        &defaults,
        &prior,
        false,
        true,
        |_, _| panic!(),
    );
    assert_eq!(changed["picked"], "auto");
    assert_eq!(changed["home"], "own");
    let reset = apply(
        seats(),
        None,
        &defaults,
        &prior,
        false,
        false,
        |_, _| Ok(()),
    );
    assert_eq!(reset["picked"], "ask");
    assert_eq!(reset["first"], "ask");
    let before = json!({"home":"picked","stale":"auto","bot-group-member-g":"own","failed":"ask"});
    let updates = json!({"home":"auto","failed":null});
    let homes = HashSet::from(["home", "failed"]);
    assert_eq!(
        merged(&before, &updates, false, &homes, None),
        json!({"home":"picked","bot-group-member-g":"own"})
    );
    assert_eq!(
        merged(&before, &updates, false, &homes, Some(&HashSet::new())),
        json!({"home":"picked"})
    );
    assert_eq!(
        merged(&before, &updates, true, &homes, None),
        json!({"home":"auto"})
    );
    assert_eq!(merged(&before, &json!({}), true, &homes, None), V::Null);
    assert_eq!(
        merged(
            &before,
            &json!({"legacy-seat":"picked"}),
            true,
            &homes,
            Some(&HashSet::from(["legacy-seat"]))
        ),
        json!({"legacy-seat":"picked"})
    );
}

// Pod stores the authoritative next-turn choice in chat.permission. All writes
// below (including the entire default pass) use the owner's BEGIN IMMEDIATE
// transaction. No live session mutation or untrusted caller key is needed.
fn modes(agent: &str) -> &'static [&'static str] {
    match agent {
        "codex" => &["ask", "auto", "full-access", "read"],
        "claude" => &["ask", "accept-edits", "auto", "full-access", "read"],
        _ if provider::permits(agent, "read") => &["read"],
        _ => &[],
    }
}

pub(crate) fn defaults(db: &Store) -> Result<V> {
    match db
        .rows(
            "SELECT value FROM settings WHERE name='permission.defaults'",
            [],
        )?
        .pop()
    {
        Some(row) => Ok(serde_json::from_str(row.s("value"))?),
        None => Ok(json!({"agentPermissionDefault":"own","agentPermissionOverrides":{}})),
    }
}

fn saved(db: &Store, bot: &str) -> Result<V> {
    match db
        .rows(
            "SELECT value FROM settings WHERE name='permission.follow/'||?",
            [bot],
        )?
        .pop()
    {
        Some(row) => Ok(serde_json::from_str::<V>(row.s("value"))?["entries"].clone()),
        None => Ok(V::Null),
    }
}

fn seats(db: &Store, bot: &str) -> Result<Vec<V>> {
    db.rows(
        "SELECT c.id,c.kind,c.agent,c.session,c.token,c.launch,s.value AS picked
        FROM chats c LEFT JOIN settings s ON s.name='chat.permission/'||c.id
        WHERE c.bot=? AND c.closed=0 AND c.kind IN ('home','group')",
        [bot],
    )
}

fn record(db: &Store, bot: &str, changes: &V, reset: bool, rows: &[V]) -> Result<()> {
    let members = |kind: &str| {
        rows.iter()
            .filter(|r| r["kind"] == kind)
            .map(|r| r.s("id"))
            .collect::<HashSet<_>>()
    };
    let prior = saved(db, bot)?;
    let entries = merged(
        &prior,
        changes,
        reset,
        &members("home"),
        Some(&members("group")),
    );
    if prior == entries {
        return Ok(());
    }
    if entries.is_null() {
        db.exec(
            "DELETE FROM settings WHERE name='permission.follow/'||?",
            [bot],
        )?;
    } else {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('permission.follow/'||?,?)",
            params![
                bot,
                json!({"updatedAt":now(),"entries":entries}).to_string()
            ],
        )?;
    }
    Ok(())
}

fn set_mode(db: &Store, id: &str, mode: &str, policy: &str) -> Result<()> {
    let mode = if mode == "own" { "standard" } else { mode };
    if mode == policy {
        db.exec(
            "DELETE FROM settings WHERE name='chat.permission/'||?",
            [id],
        )?;
    } else {
        ensure!(
            mode == "ask" && policy != "read",
            "ボットの権限を超えています"
        );
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('chat.permission/'||?,?)",
            params![id, mode],
        )?;
    }
    Ok(())
}

fn sync(db: &Store, b: &V, defaults: &V, follow_only: bool) -> Result<()> {
    let bot = b.s("id");
    let policy = b.s("permission");
    let fixed = (policy != "standard").then_some(policy);
    if follow_only && fixed.is_some() {
        return Ok(());
    }
    let rows = seats(db, bot)?;
    let mut prior = saved(db, bot)?;
    // Preserve restrictions from older databases that predate follow records.
    for row in &rows {
        let id = row.s("id");
        if row["picked"].is_string() && prior[id].is_null() {
            if prior.is_null() {
                prior = json!({});
            }
            prior[id] = json!("picked");
        }
    }
    let roster = rows.iter().map(|row| Seat {
        id: row.s("id"),
        group: row["kind"] == "group",
        readable: true,
        current: match row["picked"].as_str() {
            None | Some("standard") => "own",
            Some(m) => m,
        },
        provider: row.s("agent"),
        modes: modes(row.s("agent")),
    });
    let changes = apply(
        roster,
        fixed,
        defaults,
        &prior,
        follow_only,
        false,
        |id, mode| {
            let row = rows
                .iter()
                .find(|r| r["id"] == id)
                .context("会話が変わりました")?;
            ensure!(
                db.has(
                    "SELECT 1 FROM chats WHERE id=? AND bot=? AND closed=0 AND agent=?
            AND session IS ? AND token IS ? AND launch IS ?",
                    params![
                        id,
                        bot,
                        row["agent"],
                        row["session"],
                        row["token"],
                        row["launch"]
                    ]
                )?,
                "実行先が変わりました"
            );
            ensure!(
                provider::permits(
                    row.s("agent"),
                    if mode == "own" { "standard" } else { mode }
                ),
                "Agent がこの権限に対応していません"
            );
            set_mode(db, id, mode, policy)
        },
    );
    if fixed.is_none() {
        let mut updates = changes;
        if follow_only {
            for row in &rows {
                let id = row.s("id");
                if prior[id] == "picked" {
                    updates[id] = json!("picked");
                }
            }
        }
        record(db, bot, &updates, !follow_only, &rows)?;
    }
    Ok(())
}

pub(crate) fn reset(db: &Store, bot: &str) -> Result<()> {
    let b = db.bot(bot)?;
    sync(db, &b, &defaults(db)?, false)
}

pub(crate) fn follow_all(db: &Store) -> Result<()> {
    let defaults = defaults(db)?;
    for b in db.rows(
        "SELECT id,permission FROM bots WHERE permission='standard' AND id NOT LIKE 'project:%'",
        [],
    )? {
        if let Err(e) = sync(db, &b, &defaults, true) {
            eprintln!("ボット {} の権限を同期できませんでした。{e}", b.s("id"));
        }
    }
    Ok(())
}

pub(crate) fn select(db: &Store, b: &V, c: &V, picked: bool) -> Result<()> {
    if b["permission"] != "standard" || !matches!(c.s("kind"), "home" | "group") {
        return Ok(());
    }
    let id = c.s("id");
    let agent = c.s("agent");
    let bot = b.s("id");
    let entry = if picked {
        "picked".to_string()
    } else {
        let Some(mode) = configured(agent, None, &defaults(db)?, modes(agent)).map(str::to_owned)
        else {
            return Ok(());
        };
        if !provider::permits(agent, if mode == "own" { "standard" } else { &mode }) {
            return Ok(());
        }
        set_mode(db, id, &mode, "standard")?;
        mode
    };
    let save = || -> Result<()> {
        let mut entries = saved(db, bot)?;
        if entries.is_null() {
            entries = json!({});
        }
        entries[id] = json!(entry);
        record(db, bot, &entries, true, &seats(db, bot)?)
    };
    if let Err(error) = save() {
        eprintln!("会話 {id} の権限を記録できませんでした。{error}");
    }
    Ok(())
}

/// A provider switch cannot increase the permission on an admitted input.
/// Apply a stricter destination default when the previous choice was implicit.
pub(crate) fn switched(db: &Store, chat: &V, agent: &str) -> Result<()> {
    if !matches!(chat.s("kind"), "home" | "group")
        || chat["agent"] == agent
        || !provider::permits(agent, "ask")
    {
        return Ok(());
    }
    let bot = db.bot(chat.s("bot"))?;
    let id = chat.s("id");
    let entries = saved(db, bot.s("id"))?;
    if bot["permission"] != "standard"
        || entries[id] == "picked"
        || chat["kind"] == "group" && entries[id].is_null()
    {
        return Ok(());
    }
    let current = db.chat(id)?;
    ensure!(
        current["agent"] == agent && current["bot"] == chat["bot"],
        "切替後の権限を確認してください"
    );
    let settings = defaults(db)?;
    match (
        current["permission_choice"].as_str(),
        configured(agent, None, &settings, modes(agent)),
    ) {
        (None, Some("ask")) => select(db, &bot, &current, false),
        // A broader provider default must not silently take effect at restart.
        // Pin the transferred restriction until the owner resets the choice.
        (Some("ask"), Some("own")) if entries[id] == "ask" => record(
            db,
            bot.s("id"),
            &json!({(id):"picked"}),
            false,
            &seats(db, bot.s("id"))?,
        ),
        _ => Ok(()),
    }
}

pub(crate) fn change(db: &Store, p: &V) -> Result<V> {
    p.field("expectedEnvironment", 128)?;
    p.field("expectedRoot", 4096)?;
    let mut next = defaults(db)?;
    ensure!(
        p["expected"] == next,
        "既定の権限が更新されています。開き直してください"
    );
    // Default never grants more than the existing standard bot policy.
    let valid = |v: &V| matches!(v.as_str(), Some("own" | "ask"));
    let mut changed = false;
    for key in DEFAULT_KEYS {
        if let Some(value) = p.get(key) {
            match key {
                "agentPermissionOverrides" => ensure!(
                    value
                        .as_object()
                        .is_some_and(|m| m
                            .iter()
                            .all(|(agent, mode)| matches!(agent.as_str(), "codex" | "claude")
                                && valid(mode))),
                    "Agent ごとの既定を確認してください"
                ),
                _ => ensure!(
                    valid(value) || value.is_null(),
                    "ボットの権限の範囲内で選んでください"
                ),
            }
            changed |= next[key] != *value;
            next[key] = value.clone();
        }
    }
    ensure!(
        valid(&next[DEFAULT_KEYS[0]]) || valid(&next[DEFAULT_KEYS[2]]),
        "既定の権限を選んでください"
    );
    if changed {
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES('permission.defaults',?)",
            [next.to_string()],
        )?;
        follow_all(db)?;
    }
    Ok(next)
}

/// A replacement Home keeps a manual restriction. A copied default stays
/// linked only when it can be carried over without widening the old mode.
pub(crate) fn transfer(db: &Store, b: &V, old: &V, id: &str, explicit_target: bool) -> Result<()> {
    if b["permission"] != "standard" {
        return Ok(());
    }
    let entry = saved(db, b.s("id"))?;
    let prior = &entry[old.s("id")];
    let c = db.chat(id)?;
    let mode = provider::settings(&c, b, &V::Null);
    let policy = defaults(db)?;
    let agent = c.s("agent");
    let inherited = matches!(configured(agent, None, &policy, modes(agent)), Some("ask"));
    let picked = explicit_target
        || prior == "picked"
        || old["permission_choice"].is_string() && *prior != old["permission_choice"]
        || mode["permission"] == "read"
        || mode["permission"] == "ask" && !inherited;
    select(db, b, &c, picked)
}

pub(crate) fn starting(bot: &V, defaults: &V) -> String {
    if bot["permission"] != "standard" {
        return bot.s("permission").to_owned();
    }
    let agent = bot.s("agent");
    if provider::permits(agent, "ask")
        && configured(agent, None, defaults, modes(agent)) == Some("ask")
    {
        "ask".into()
    } else {
        "standard".into()
    }
}
