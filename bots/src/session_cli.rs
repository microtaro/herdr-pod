//! One execution host per command. The existing JSON chat search has a
//! separate contract and remains available to old desktop clients.
use super::*;
use std::collections::BTreeSet;
const SEARCH: &str = "aiVault.searchSessions";
const STATUS: &str = "aiVault.searchStatus";
const SET: &str = "aiVault.setSearchEnabled";
const CLEAR: &str = "aiVault.clearSearchIndex";

pub(crate) fn method(op: &str) -> bool {
    matches!(op, SEARCH | STATUS | SET | CLEAR)
}
pub(crate) fn changes(op: &str) -> bool {
    matches!(op, SET | CLEAR)
}

pub(crate) fn is_command(args: &[String]) -> bool {
    !args.first().is_some_and(|s| {
        matches!(s.as_str(), "-" | "--request")
            || s.trim_start().starts_with('{')
                && serde_json::from_str::<V>(s).is_ok_and(|v| v.is_object())
    })
}

struct CommandLine {
    op: &'static str,
    environment: String,
    machine: bool,
    params: V,
}

fn parse(args: &[String]) -> Result<CommandLine> {
    let mut f = json!({});
    let mut agents = vec![];
    let mut paths = vec![];
    let mut it = args.iter();
    while let Some(word) = it.next() {
        let Some(flag) = word.strip_prefix("--") else {
            ensure!(f["query"].is_null(), "複数の語は引用符で囲ってください");
            f["query"] = json!(word);
            continue;
        };
        let (key, inline) = flag
            .split_once('=')
            .map_or((flag, None), |(k, v)| (k, Some(v)));
        ensure!(
            matches!(
                key,
                "agent"
                    | "path"
                    | "scope"
                    | "query"
                    | "sort"
                    | "since"
                    | "limit"
                    | "cursor"
                    | "environment"
                    | "index-status"
                    | "fresh"
                    | "json"
                    | "debug"
            ),
            "未対応の指定です　--{key}"
        );
        ensure!(f[key].is_null(), "--{key} が重複しています");
        if matches!(key, "index-status" | "fresh" | "json" | "debug") {
            ensure!(inline.is_none(), "--{key} に値は不要です");
            f[key] = json!(true);
            continue;
        }
        let s = inline
            .or_else(|| it.next().map(String::as_str))
            .filter(|s| !s.trim().is_empty() && !s.starts_with("--"))
            .with_context(|| format!("--{key} の値が必要です"))?;
        match key {
            "agent" => {
                let agent = match s {
                    "codex" | "claude" | "agy" => s,
                    "antigravity" => "agy",
                    "codebuddy" | "qoder" | "hermes" | "pi" | "omp" | "prime-agent" | "cursor"
                    | "gemini" | "rovo" | "copilot" | "opencode" | "opencode2" | "zcode"
                    | "grok" | "openclaw" | "devin" | "droid" | "cline" | "kimi" | "muse"
                    | "jcode" | "kiro" | "dsh" => s,
                    _ => bail!("未知の --agent {s}。codex、claude、agy を指定してください"),
                };
                if !agents.contains(&agent) {
                    agents.push(agent);
                }
            }
            "path" => {
                ensure!(
                    paths.len() < 64 && s.encode_utf16().count() <= 4096,
                    "--path は64件まで、各4096文字以内で指定してください"
                );
                paths.push(s);
            }
            "limit" => {
                ensure!(
                    s.bytes().all(|c| c.is_ascii_digit()) && s.parse::<u32>().is_ok_and(|n| n > 0),
                    "--limit は正の整数です"
                );
                f[key] = json!(s.parse::<u32>()?.min(100));
            }
            _ => f[key] = json!(s),
        }
    }
    let environment = f["environment"].as_str().unwrap_or("local").to_owned();
    let machine = f.yes("json");
    let mut request = json!({});
    let op = if f.yes("index-status") {
        ensure!(
            paths.is_empty()
                && agents.is_empty()
                && f.as_object()
                    .unwrap()
                    .keys()
                    .all(|k| matches!(k.as_str(), "index-status" | "environment" | "json")),
            "--index-status と検索条件は併用できません"
        );
        STATUS
    } else {
        let q = f.s("query").trim();
        ensure!(!q.is_empty(), "検索語か --index-status を指定してください");
        ensure!(
            f["scope"].is_null() || matches!(f.s("scope"), "all" | "conversation"),
            "--scope は all または conversation です"
        );
        ensure!(
            f["sort"].is_null() || matches!(f.s("sort"), "relevance" | "newest"),
            "--sort は relevance または newest です"
        );
        if let Some(s) = f["since"].as_str() {
            session_search::iso_ms(&Connection::open_in_memory()?, s)
                .context("--since は時差付きの ISO 8601 で指定してください")?;
        }
        request["query"] = json!(q);
        for key in ["scope", "debug", "limit", "cursor"] {
            if !f[key].is_null() {
                request[key] = f[key].take();
            }
        }
        if f.yes("fresh") {
            request["freshness"] = json!("wait-until-current");
        }
        if !paths.is_empty() {
            request["filters"]["scopePaths"] = json!(paths);
        }
        if !agents.is_empty() {
            request["filters"]["agents"] = json!(agents);
        }
        for key in ["sort", "since"] {
            if !f[key].is_null() {
                request["filters"][key] = f[key].take();
            }
        }
        SEARCH
    };
    Ok(CommandLine {
        op,
        environment,
        machine,
        params: request,
    })
}

// Resolve only identities in this host's own catalog. Unknown identities
// must never turn a narrow request into a search of every directory.
fn scoped(db: &Store, p: &V) -> Result<Option<V>> {
    let within = &p["within"];
    if within.is_null() {
        return Ok(Some(p.clone()));
    }
    ensure!(
        p["filters"]["scopePaths"].is_null(),
        "範囲とパスは同時に指定できません"
    );
    let mut paths = BTreeSet::new();
    match within.s("kind") {
        "project" => {
            let key = within.field("projectKey", 1024)?;
            for project in projects::list(db)?.as_array().into_iter().flatten() {
                let root = project.s("root");
                if project["id"] != key
                    && !(project["id"].is_null() && root == key && !projects::removed(db, root)?)
                {
                    continue;
                }
                paths.insert(root.to_owned());
                for m in project["members"].as_array().into_iter().flatten() {
                    paths.insert(m.s("path").to_owned());
                }
                // The editor shows only the newest sixty. Resolve all checkouts
                // against the registration that originally created them.
                for row in db.rows("SELECT path FROM task_folders WHERE root=?1 AND json_extract(members,'$[0].projectId') IS ?2
                    UNION SELECT d.worktree AS path FROM dispatches d JOIN chats c ON c.id=d.worker AND c.cwd=d.worktree
                    WHERE json_valid(d.start_facts) AND json_extract(d.start_facts,'$.boundProject')=?1
                    AND json_extract(d.start_facts,'$.boundProjectId') IS ?2 AND d.worktree<>''",
                    params![root, project["id"]])? {
                    paths.insert(row.s("path").to_owned());
                }
            }
        }
        "workspace" => {
            let key = within.field("worktreeId", 8192)?;
            let places = places_cli::owner(db, "worktree.list", &json!({}))?;
            for row in places["worktrees"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| row["worktreeId"] == key)
            {
                paths.insert(row.s("path").to_owned());
            }
            if paths.len() != 1 {
                return Ok(None);
            }
        }
        _ => bail!("検索範囲を確認してください"),
    }
    paths.remove("");
    if paths.is_empty() || paths.len() > 4096 {
        return Ok(None);
    }
    let mut out = p.clone();
    out.as_object_mut().unwrap().remove("within");
    ensure!(
        out["filters"].is_null() || out["filters"].is_object(),
        "検索条件が不正です"
    );
    out["_resolvedScope"] = json!(true);
    out["filters"]["scopePaths"] = json!(paths);
    Ok(Some(out))
}

fn redact(out: &mut V) {
    for root in out["degradedRoots"].as_array_mut().into_iter().flatten() {
        *root = json!({"reason":"Source root could not be verified."});
    }
    for hit in out["hits"].as_array_mut().into_iter().flatten() {
        if let Some(map) = hit.as_object_mut() {
            for key in [
                "resumeCommand",
                "sourcePath",
                "accountPath",
                "accountRoot",
                "accountDir",
                "accountHome",
                "accountWslDistro",
            ] {
                map.remove(key);
            }
        }
        if let Some(map) = hit["source"].as_object_mut() {
            map.retain(|k, _| k == "presence");
        }
    }
}

fn personal_request(db: &Store, c: &V) -> Result<()> {
    let running = db.rows(
        "SELECT * FROM messages WHERE chat=? AND delivery='running' LIMIT 2",
        [c.s("id")],
    )?;
    ensure!(
        matches!(running.as_slice(), [m] if matches!(m.s("purpose"), "" | "owner")
            && context::owner(c, m))
            && !context::github_chat(db, c.s("id"))?,
        "履歴検索は所有者からの個別依頼でのみ使用できます"
    );
    Ok(())
}

pub(crate) fn invoke(db: &Store, op: &str, p: &V, claim: Option<&str>) -> Result<V> {
    ensure!(method(op) && p.is_object(), "検索要求が不正です");
    offers::owner(p)?;
    rooms::verify_origin(db, p)?;
    if changes(op) {
        ensure!(claim.is_none(), "検索設定は所有者が変更してください");
        p.field("expectedRoot", 32768)?;
        p.field("expectedEnvironment", 128)?;
    }
    if let Some(token) = claim {
        let c = profile_cli::work::read_caller(db, token)?;
        check_background(db, op, c.s("id"))?;
        personal_request(db, &c)?;
    }
    ensure!(
        p.get("_resolvedScope").is_none(),
        "検索範囲を確認してください"
    );
    let resolved;
    let request = if op == SEARCH && !p["within"].is_null() {
        let Some(scope) = scoped(db, p)? else {
            // Delegate to the index so disabled/not-ready takes precedence.
            let mut unknown = p.clone();
            unknown["within"] = json!({"kind":"unknown"});
            return session_search::call(db, op, &unknown);
        };
        resolved = scope;
        &resolved
    } else {
        p
    };
    let mut out = session_search::call(db, op, request)?;
    if p["transport"] == "relay" {
        redact(&mut out);
    }
    Ok(out)
}

fn target(db: &Store, s: &str) -> Result<V> {
    let targets = servers::listed(db)?
        .into_iter()
        .filter(|t| {
            t.yes("enabled")
                && ["environmentId", "name", "machine"]
                    .iter()
                    .any(|k| t[*k] == s)
        })
        .collect::<Vec<_>>();
    ensure!(
        targets.len() == 1,
        "接続先を一意に特定できません。登録済みの実行先 ID を指定してください"
    );
    Ok(targets.into_iter().next().unwrap())
}

pub(crate) fn run(db: &Store, args: &[String], claim: Option<&str>) -> Result<V> {
    let CommandLine {
        op,
        params,
        environment,
        machine,
    } = parse(args)?;
    let mut result = if environment == "local" || environment == servers::identity(db)? {
        invoke(db, op, &params, claim)?
    } else {
        ensure!(
            claim.is_none(),
            "別のホストの記録は所有者の端末で検索してください"
        );
        let host = target(db, &environment)?;
        let mut request = params;
        request["transport"] = json!("relay");
        let mut out = rpc::machines::search(&host, op, request)?;
        redact(&mut out);
        out
    };
    check_cursor(&result)?;
    if machine {
        return Ok(json!({"result":result}));
    }
    if op == STATUS {
        println!(
            "{}  {}  記録 {} 件  残り {} 件  失敗 {} 件",
            if result.yes("enabled") {
                "有効"
            } else {
                "無効"
            },
            result.s("phase"),
            result.n("filesIndexed"),
            result.n("filesDue"),
            result.n("filesFailed")
        );
        return Ok(V::Null);
    }
    match result.s("kind") {
        "results" => {
            for hit in result["hits"].as_array().into_iter().flatten() {
                println!(
                    "{}  {}  {}",
                    hit.s("agent"),
                    line(hit.s("title")),
                    line(hit.s("cwd"))
                );
                println!("  {}", line(hit["evidence"].s("snippet")));
                if let Some(command) = hit["resumeCommand"].as_str() {
                    println!("  {}", line(command));
                }
            }
            if result["hits"].as_array().is_some_and(Vec::is_empty) {
                println!("該当する記録はありません");
            }
            if let Some(cursor) = result["page"]["cursor"].as_str() {
                println!("次のページ  --cursor {}", line(cursor));
            }
            if result["truncated"].as_object().is_some_and(|m| {
                m.values()
                    .any(|v| *v == true || v.as_u64().unwrap_or(0) > 0)
            }) {
                println!("検索範囲の制限  {}", result["truncated"]);
            }
            if result["debug"].is_object() {
                println!("{}", result["debug"].take());
            }
        }
        "stale-cursor" | "malformed-cursor" => {
            bail!("{}  先頭ページから検索し直してください", result.s("kind"))
        }
        _ => bail!(
            "検索を利用できません（{}）。Mods 設定の「過去の作業」を確認してください",
            result.s("reason")
        ),
    }
    Ok(V::Null)
}
fn check_cursor(value: &V) -> Result<()> {
    ensure!(
        value["kind"] != "malformed-cursor",
        "invalid_argument: malformed-cursor。先頭ページから検索し直してください"
    );
    Ok(())
}
fn line(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn command(s: &str) -> Result<CommandLine> {
        parse(&s.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }
    #[test]
    fn no_external_question_or_shared_caller_may_search() -> Result<()> {
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let fixture = Temp(env::temp_dir().join(uid()));
        let db = Store::open(&fixture.0)?;
        let bot = db.call("bot.save", &json!({"name":"Search","agent":"codex"}))?;
        let id = bot.s("chat");
        let c = db.chat(id)?;
        let mid = db.add(id, "owner", "探す", true, &V::Null)?;
        assert!(personal_request(&db, &c).is_err());
        db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
        personal_request(&db, &c)?;
        for purpose in [
            "remote", "task", "look", "tidy", "lan", "takeover", "unknown",
        ] {
            db.exec(
                "UPDATE messages SET purpose=? WHERE id=?",
                params![purpose, mid],
            )?;
            assert!(personal_request(&db, &c).is_err(), "{purpose}");
        }
        db.exec(
            "UPDATE messages SET purpose='owner',card=? WHERE id=?",
            params![json!({"hostInput":{"origin":"forwarded"}}), mid],
        )?;
        assert!(personal_request(&db, &c).is_err());
        for method in ["bots.chats.search", "search"] {
            let mut frame = json!({"method":method,"params":{"chatSearch":true}});
            offers::frame_owner(&frame)?;
            frame["params"]["pairedDeviceId"] = json!("phone");
            assert!(offers::frame_owner(&frame).is_err());
            frame["params"]["pairedDeviceId"] = V::Null;
            frame["teammate"] = json!(true);
            assert!(offers::frame_owner(&frame).is_err());
        }
        Ok(())
    }
    #[test]
    fn arguments_and_remote_output() -> Result<()> {
        for args in [
            "",
            "a b",
            "--index-status --fresh",
            "--index-status a",
            "a --scope tool",
            "a --agent xx",
            "a --limit 0",
            "a --sort descending",
            "a --since 2027-01-01",
            "a --query b",
            "--json=1 a",
        ] {
            assert!(command(args).is_err(), "{args}");
        }
        let parsed = command(
            "--agent claude --agent antigravity --path ~/literal --path /tmp --sort newest --scope all --fresh --limit 500 --json hello",
        )?;
        assert_eq!(
            parsed.params,
            json!({"query":"hello","filters":{"agents":["claude","agy"],"scopePaths":["~/literal","/tmp"],"sort":"newest"},"scope":"all","freshness":"wait-until-current","limit":100})
        );
        assert!(parsed.machine);
        assert!(!is_command(&[r#"{"query":"old"}"#.into()]));
        assert!(!is_command(&["--request".into()]));
        assert!(command("ok --since 2026-01-01T01:20:00+0900 --agent pi --agent codex").is_ok());
        assert!(command("ok --since 2026-02-30T01:20:00Z").is_err());
        let mut r = json!({"hits":[{"source":{"path":"/path","presence":"present"},"accountHome":"secret","accountWslDistro":"secret","resumeCommand":"private","title":"ok"}],"degradedRoots":[{"root":"private","reason":"failed"}]});
        assert!(check_cursor(&json!({"kind":"malformed-cursor"})).is_err());
        redact(&mut r);
        assert_eq!(
            r,
            json!({"hits":[{"source":{"presence":"present"},"title":"ok"}],"degradedRoots":[{"reason":"Source root could not be verified."}]})
        );
        Ok(())
    }
}
