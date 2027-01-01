//! Owner-only local skill management. Never execute agent installers or forward writes.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
mod disk;

#[derive(Default)]
struct Request {
    names: BTreeSet<&'static str>,
    agents: Option<BTreeSet<String>>,
    all: bool,
    update: bool,
    workspace: bool,
    preview: bool,
    force: bool,
    json: bool,
}

fn parse_args(args: &[String]) -> Result<Request> {
    let mut r = Request {
        update: args[0] == "update",
        ..Default::default()
    };
    let mut it = args[1..].iter();
    let mut seen = BTreeSet::new();
    while let Some(token) = it.next() {
        let (key, inline) = token
            .split_once('=')
            .map_or((token.as_str(), None), |(k, v)| (k, Some(v)));
        ensure!(
            key == "--skill" || seen.insert(key),
            "指定が重複しています　{key}"
        );
        ensure!(
            args[0] != "installed" || key == "--json",
            "installed で使用できない指定です　{key}"
        );
        match key {
            "--skill" | "--agent" => {
                let raw = inline
                    .or_else(|| it.next().map(String::as_str))
                    .context("指定の値が必要です")?
                    .trim();
                if key == "--skill" {
                    r.names.insert(find_topic(raw)?.name);
                } else {
                    let mut targets = BTreeSet::new();
                    for key in raw.split(',').map(str::trim).filter(|k| !k.is_empty()) {
                        let id = match key {
                            "claude-code" => "claude",
                            "antigravity" => "agy",
                            a => a,
                        };
                        ensure!(
                            agents::ALL.contains(&id) || id == "universal",
                            "未知の担当です　{key}"
                        );
                        targets.insert(id.to_owned());
                    }
                    ensure!(!targets.is_empty(), "--agent の指定が必要です");
                    r.agents = Some(targets);
                }
            }
            _ => {
                ensure!(inline.is_none(), "フラグに値は指定できません");
                match key {
                    "--all" => r.all = true,
                    "--local" => r.workspace = true,
                    "--force" => r.force = true,
                    "--dry-run" => r.preview = true,
                    "--json" => r.json = true,
                    _ => bail!("この機械で実行してください。対象外の指定です　{key}"),
                }
            }
        }
    }
    if r.all {
        ensure!(r.names.is_empty(), "--all と --skill は併用できません");
        r.names.extend(TOPICS.iter().map(|t| t.name));
    }
    Ok(r)
}

// Providers not listed here use the shared folder, including Codex and Pi.
const EXTRA: &[(&str, &str, &str, bool)] = &[
    ("claude", ".claude", "CLAUDE_CONFIG_DIR", true),
    ("cursor", ".cursor", "", false),
    ("grok", ".grok", "GROK_HOME", true),
    ("aug", ".augment", "", true),
    ("codebuddy", ".codebuddy", "CODEBUDDY_CONFIG_DIR", true),
    ("kiro", ".kiro", "KIRO_HOME", true),
    ("agy", ".gemini/config", "", false),
];

fn roots(base: &Path, r: &Request, discover: bool) -> Vec<(String, PathBuf)> {
    let mut result = vec![("universal".into(), base.join(".agents/skills"))];
    for &(agent, folder, key, local) in EXTRA {
        if r.workspace && !local {
            continue;
        }
        let dir = if !r.workspace && !key.is_empty() {
            env::var_os(key)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| base.join(folder))
        } else {
            base.join(folder)
        };
        if !discover {
            if r.workspace && !dir.join("skills").is_dir() {
                continue;
            }
            if let Some(picks) = &r.agents {
                if !picks.contains(agent) {
                    continue;
                }
            } else if platform::program(agents::launch(agent).0).is_none() {
                continue;
            }
        }
        let path = dir.join("skills");
        if !result.iter().any(|(_, p)| p == &path) {
            result.push((agent.to_owned(), path));
        }
    }
    result
}

fn discover(home: &Path, cwd: &Path) -> Result<V> {
    let mut rows = BTreeMap::<PathBuf, V>::new();
    for (scope, base) in [("workspace", cwd), ("global", home)] {
        let request = Request {
            workspace: scope == "workspace",
            ..Default::default()
        };
        for (provider, dir) in roots(base, &request, true) {
            let mut todo = vec![(dir, 0)];
            let mut seen = BTreeSet::new();
            while let Some((path, depth)) = todo.pop() {
                let Ok(real) = path.resolved() else { continue };
                if !seen.insert(real.clone()) {
                    continue;
                }
                if depth > 0
                    && let Some(skill) = files::declared_skill(&real)
                {
                    let entry=rows.entry(real.clone()).or_insert_with(||json!({
                        "id":hash(&real.to_string_lossy()),"name":skill["name"],"description":skill["description"],
                        "providers":[],"sourceKind":scope,"sourceLabel":path
                    }));
                    let providers = entry["providers"].as_array_mut().unwrap();
                    if !providers.iter().any(|p| p == &provider) {
                        providers.push(json!(provider));
                    }
                    continue;
                }
                if depth >= 5 {
                    continue;
                }
                for entry in fs::read_dir(&real).into_iter().flatten().flatten() {
                    if !entry.file_name().to_string_lossy().starts_with('.')
                        && entry.path().is_dir()
                    {
                        todo.push((entry.path(), depth + 1));
                    }
                }
            }
        }
    }
    let mut skills = rows.into_values().collect::<Vec<_>>();
    skills.sort_by(|a, b| a.s("name").cmp(b.s("name")));
    Ok(json!({"skills":skills}))
}

// No path or credential from an installed workspace is interpolated into a shell command.
fn stub(topic: &Topic) -> String {
    format!(
        "---\nname: {}\ndescription: {}\n---\n\n# Herdr Pod\n\nUse the herdr-bots executable shown in the current Pod session. Outside a session use the local herdr-bots on PATH. Keep using that exact executable. If it is unavailable, stop and report it.\n\nRun `herdr-bots skills get {}` before using the commands. Load only the referenced pages with `--reference NAME`. On older versions without reference selection, read that section of `--full`. Follow the current conversation's permission and Worker limits.\n",
        topic.name,
        metadata(topic).0,
        topic.name
    )
}

fn plan(base: &Path, r: &Request) -> Result<V> {
    let destinations = roots(base, r, false);
    let mut skills = vec![];
    let mut missing = vec![];
    for &name in &r.names {
        let content = stub(find_topic(name)?);
        let shared = destinations[0].1.join(name);
        let mut ops = vec![];
        let mut ready = false;
        for (index, (agent, dir)) in destinations.iter().enumerate() {
            let path = dir.join(name);
            let observed = disk::observe(base, &path, &content, &shared);
            let class = observed.s("class");
            if r.update && matches!(class, "missing" | "other") {
                continue;
            }
            let can_link = index != 0 && ready && cfg!(unix);
            let kind = match class {
                "current" => "keep",
                "linked" if ready => "keep",
                "released" => "update",
                "missing" if index == 0 => "write",
                "missing" if can_link => "link",
                "missing" if ready => "copy",
                "edited" | "other" if r.force => "replace",
                _ => "leave",
            };
            if index == 0 {
                ready = kind != "leave";
            }
            let link = can_link && matches!(kind, "link" | "replace");
            let mut op = json!({"path":path,"agent":agent,"kind":kind,"observed":observed});
            if kind == "replace" {
                op["treeDigest"] = json!(disk::signature(&path)?);
            }
            if link {
                op["linkTarget"] = json!(shared);
            }
            if link || kind == "copy" {
                op["requires"] = json!(shared);
            }
            ops.push(op);
        }
        if !ops.is_empty() {
            skills.push(json!({"name":name,"digest":hash(&content),"ops":ops}));
        } else if !r.all {
            missing.push(name);
        }
    }
    let mut value = json!({"scope":if r.workspace{"workspace"}else{"global"},"directory":base,"skills":skills,"notInstalled":missing});
    value["planDigest"] = json!(hash(&value.to_string()));
    Ok(value)
}

fn execute(home: &Path, base: &Path, r: &Request, proposed: &V) -> Result<V> {
    let _lock = disk::lock(base)?;
    execute_locked(home, base, r, proposed)
}

fn execute_locked(home: &Path, base: &Path, r: &Request, proposed: &V) -> Result<V> {
    ensure!(
        plan(base, r)? == *proposed,
        "計画後にスキルの状態が変わりました。もう一度実行してください"
    );
    let mut failed = 0;
    let mut skipped = 0;
    let mut results = vec![];
    for entry in proposed["skills"].as_array().unwrap() {
        let name = entry.s("name");
        let content = stub(find_topic(name)?);
        let shared = base.join(".agents/skills").join(name);
        let mut outcomes = vec![];
        let mut shared_ok = false;
        for op in entry["ops"].as_array().unwrap() {
            let mut out = json!({"kind":op["kind"],"path":op["path"]});
            let state = match op.s("kind") {
                _ if op["requires"].is_string() && !shared_ok => {
                    skipped += 1;
                    out["reason"] = json!("shared-not-current");
                    "skipped"
                }
                "leave" => {
                    skipped += 1;
                    out["reason"] = op["observed"]["class"].clone();
                    "skipped"
                }
                "keep" => "unchanged",
                _ => match disk::apply(home, base, op, &shared, &content) {
                    Ok(backup) => {
                        out["backupPath"] = json!(backup);
                        "applied"
                    }
                    Err(e) => {
                        failed += 1;
                        out["error"] = json!(format!("{e:#}"));
                        "failed"
                    }
                },
            };
            out["status"] = json!(state);
            if op["agent"] == "universal" {
                shared_ok = matches!(state, "applied" | "unchanged");
            }
            outcomes.push(out)
        }
        results.push(json!({"name":name,"ops":outcomes}));
    }
    Ok(
        json!({"result":{"skills":results},"summary":{"exitCode":if failed==0{0}else{1},"failed":failed,"skipped":skipped}}),
    )
}

fn dispatch(home: &Path, base: &Path, r: &Request) -> Result<V> {
    let proposed = plan(base, r)?;
    let mut out = json!({"executed":!r.preview,"scope":proposed["scope"],"planDigest":proposed["planDigest"],
        "notInstalled":proposed["notInstalled"],"plan":proposed});
    if !r.preview {
        let has_writes = out["plan"]["skills"].as_array().unwrap().iter().any(|s| {
            s["ops"]
                .as_array()
                .unwrap()
                .iter()
                .any(|op| !matches!(op.s("kind"), "leave" | "keep"))
        });
        let result = if has_writes {
            execute(home, base, r, &out["plan"])?
        } else {
            dry_outcomes(&out["plan"])
        };
        out["result"] = result["result"].clone();
        out["summary"] = result["summary"].clone();
    }
    Ok(out)
}

fn dry_outcomes(plan: &V) -> V {
    let mut result = plan["skills"].clone();
    let mut skipped = 0;
    for entry in result.as_array_mut().unwrap() {
        for op in entry["ops"].as_array_mut().unwrap() {
            op["status"] = if op["kind"] == "leave" {
                skipped += 1;
                json!("skipped")
            } else {
                json!("unchanged")
            };
        }
    }
    json!({"result":{"skills":result},"summary":{"exitCode":0,"skipped":skipped,"failed":0}})
}

fn display(value: &V) {
    if let Some(names) = value["availableSkills"].as_array() {
        for name in names {
            println!("{}", name.as_str().unwrap())
        }
        return;
    }
    if let Some(rows) = value["skills"].as_array() {
        for row in rows {
            println!(
                "{} ({})\n  {}\n  {}",
                row.s("name"),
                row.s("id"),
                row.s("description"),
                row.s("sourceLabel")
            )
        }
        if rows.is_empty() {
            println!("導入済みのスキルはありません")
        }
        return;
    }
    let section = if value.yes("executed") {
        "result"
    } else {
        "plan"
    };
    for entry in value[section]["skills"].as_array().unwrap() {
        for op in entry["ops"].as_array().unwrap() {
            println!(
                "{} {} {} {} {} {}",
                entry.s("name"),
                op.s("kind"),
                op.s("path"),
                op.s("status"),
                op.s("backupPath"),
                op.s("error")
            );
        }
    }
    for name in value["notInstalled"].as_array().unwrap() {
        println!("{name} は未導入のため見送りました")
    }
    if !value.yes("executed") {
        println!("計画　{}", value.s("planDigest"))
    }
}

fn forwarded() -> bool {
    [arguments::SESSION_ENV, "HERDR_POD_CLI_CWD", "ORCA_CLI_CWD"]
        .iter()
        .any(|k| env::var_os(k).is_some())
}

pub(super) fn run(args: &[String]) -> Result<V> {
    let r = parse_args(args)?;
    let result = if args[0] != "installed" && r.names.is_empty() {
        json!({"availableSkills":TOPICS.iter().map(|t|t.name).collect::<Vec<_>>()})
    } else {
        ensure!(
            !forwarded(),
            "所有者の端末で操作してください。Bot や転送先からは指定できません"
        );
        let home = platform::home()?.resolved()?;
        let cwd = env::current_dir()?.resolved()?;
        if args[0] == "installed" {
            discover(&home, &cwd)?
        } else {
            dispatch(&home, if r.workspace { &cwd } else { &home }, &r)?
        }
    };
    if !r.json {
        display(&result);
    }
    if result["summary"]["exitCode"] == 1 {
        if r.json {
            println!("{result}")
        }
        std::process::exit(1);
    }
    Ok(if r.json { result } else { V::Null })
}

// Only release-time identifiers can authorize unattended replacement. The
// contents of the installed directory cannot authorize their own update.
fn released(name: &str, digest: &str) -> bool {
    include_str!("install/releases.txt")
        .lines()
        .any(|line| line.split_once(' ') == Some((name, digest)))
}

// One check per local runtime, after the listener becomes ready. A manual
// operation already holding the same lock always takes precedence.
pub(crate) fn refresh_global(root: &Path) {
    if forwarded()
        || ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]
            .iter()
            .any(|k| env::var_os(k).is_some())
    {
        return;
    }
    let Ok(home) = platform::home().and_then(|p| Ok(p.resolved()?)) else {
        return;
    };
    if !home.join(".agents/.herdr-pod-skills.lock").is_file() {
        return;
    }
    refresh_at(root, &home)
}

// A manual edit at another destination must not re-arm a failed upgrade.
fn attempt_key(state: &V) -> Option<String> {
    let entry = state["skills"].as_array()?.first()?;
    let observed = entry["ops"]
        .as_array()?
        .iter()
        .filter(|op| op["kind"] == "update")
        .map(|op| json!([op["path"], op["observed"]]))
        .collect::<Vec<_>>();
    (!observed.is_empty()).then(|| {
        hash(&json!([state["directory"], entry["name"], entry["digest"], observed]).to_string())
    })
}

fn refresh_at(root: &Path, home: &Path) {
    // Contention isn't an attempted upgrade. Leave the previous record untouched.
    let Ok(_lock) = disk::lock(home) else { return };
    let record = root.join("skill-update.json");
    let mut report = platform::read_regular(&record, true)
        .ok()
        .and_then(|f| serde_json::from_reader::<_, V>(std::io::Read::take(f, 1024 * 1024)).ok())
        .filter(|old| old["skills"].is_object())
        .unwrap_or_else(|| json!({"skills":{}}));
    let mut changed = false;
    for topic in TOPICS {
        let request = Request {
            names: BTreeSet::from([topic.name]),
            update: true,
            ..Default::default()
        };
        let state = match plan(home, &request) {
            Ok(value) => value,
            Err(e) => {
                eprintln!("{} の更新計画を作れません　{e:#}", topic.name);
                continue;
            }
        };
        let prior = &mut report["skills"][topic.name];
        let Some(attempt) = attempt_key(&state) else {
            if !prior.is_null() {
                *prior = V::Null;
                changed = true;
            }
            continue;
        };
        if prior["attempt"] == attempt {
            continue;
        }
        *prior = json!({"at":now(),"attempt":attempt,"planDigest":state["planDigest"]});
        match execute_locked(home, home, &request, &state) {
            Ok(out) => prior["outcome"] = out,
            Err(e) => prior["error"] = json!(format!("{e:#}")),
        }
        changed = true;
    }
    if changed && let Err(e) = atomic(&record, &report.to_string()) {
        eprintln!("スキル更新の記録に失敗しました　{e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn update_ignores_unrelated_changes_and_skips_contention() -> Result<()> {
        let mut state = json!({"skills":[{"name":"pod-cli","digest":"new","ops":[
            {"kind":"update","path":"a","observed":"old"},
            {"kind":"leave","path":"b","observed":"user"}
        ]}]});
        let key = attempt_key(&state).unwrap();
        state["skills"][0]["ops"][1]["observed"] = json!("edit");
        assert_eq!(Some(key.clone()), attempt_key(&state));
        state["skills"][0]["ops"][0]["observed"] = json!("older");
        assert_ne!(Some(key), attempt_key(&state));
        let root = env::temp_dir().join(uid());
        fs::create_dir(&root)?;
        let home = root.resolved()?;
        let record = home.join("skill-update.json");
        let old = json!({"skills":{"pod-cli":{"attempt":"prior"}}}).to_string();
        fs::write(&record, &old)?;
        let manual = disk::lock(&home)?;
        refresh_at(&home, &home);
        assert_eq!(fs::read_to_string(&record)?, old);
        drop(manual);
        refresh_at(&home, &home);
        assert!(
            serde_json::from_str::<V>(&fs::read_to_string(&record)?)?["skills"]["pod-cli"]
                .is_null()
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn install_and_protect_edited_copies() -> Result<()> {
        let dir = env::temp_dir().join(uid());
        fs::create_dir(&dir)?;
        let home = dir.resolved()?;
        let workspace = home.join("repo");
        fs::create_dir(&workspace)?;
        let mut request = parse_args(
            &[
                "install",
                "--skill",
                "orca-cli",
                "--local",
                "--agent",
                "universal",
                "--dry-run",
            ]
            .map(String::from),
        )?;
        let dry = dispatch(&home, &workspace, &request)?;
        assert_eq!(dry["plan"]["skills"][0]["name"], "pod-cli");
        assert!(!workspace.join(".agents").exists());
        request.preview = false;
        request.update = true;
        assert_eq!(
            dispatch(&home, &workspace, &request)?["notInstalled"],
            json!(["pod-cli"])
        );
        request.update = false;
        let installed = dispatch(&home, &workspace, &request)?;
        assert_eq!(installed["summary"]["failed"], 0);
        let dest = workspace.join(".agents/skills/pod-cli");
        let file = dest.join("SKILL.md");
        let original = fs::read_to_string(&file)?;
        assert!(original.contains("skills get pod-cli"));
        assert_eq!(discover(&home, &workspace)?["skills"][0]["name"], "pod-cli");
        request.update = true;
        fs::write(dest.join("my-tool"), "custom")?;
        request.force = true;
        assert_eq!(
            dispatch(&home, &workspace, &request)?["result"]["skills"][0]["ops"][0]["kind"],
            "keep"
        );
        fs::write(&file, "Unrelated README\nname: pod-cli\n")?;
        assert_eq!(
            dispatch(&home, &workspace, &request)?["notInstalled"],
            json!(["pod-cli"])
        );
        assert_eq!(fs::read_to_string(dest.join("my-tool"))?, "custom");
        request.force = false;
        fs::write(&file, format!("{original}\nMy notes"))?;
        fs::write(dest.join("my-tool"), "custom")?;
        assert_eq!(
            dispatch(&home, &workspace, &request)?["summary"]["skipped"],
            1
        );
        request.force = true;
        fs::create_dir(dest.join("tools"))?;
        fs::write(dest.join("tools/x"), "first")?;
        let stale = plan(&workspace, &request)?;
        fs::write(dest.join("tools/x"), "other")?;
        assert!(execute(&home, &workspace, &request, &stale).is_err());
        fs::write(&file, format!("{original}\nChanged"))?;
        assert!(execute(&home, &workspace, &request, &stale).is_err());
        let updated = dispatch(&home, &workspace, &request)?;
        let backup = Path::new(updated["result"]["skills"][0]["ops"][0].s("backupPath"));
        assert_eq!(fs::read_to_string(backup.join("my-tool"))?, "custom");
        assert_eq!(fs::read_to_string(backup.join("tools/x"))?, "other");
        assert!(fs::read_to_string(backup.join("SKILL.md"))?.ends_with("Changed"));
        assert_eq!(fs::read_to_string(file)?, original);
        fs::remove_dir_all(home)?;
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn install_checks_roots_and_dependencies() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = env::temp_dir().join(uid());
        fs::create_dir(&dir)?;
        let root = dir.resolved()?;
        let request =
            parse_args(&["install", "--all", "--agent", "claude", "--local"].map(String::from))?;
        let repo = root.join("repo");
        fs::create_dir_all(repo.join(".claude/skills"))?;
        let state = dispatch(&root, &repo, &request)?;
        assert_eq!(state["summary"]["failed"], 0);
        assert_eq!(
            repo.join(".claude/skills/pod-cli").resolved()?,
            repo.join(".agents/skills/pod-cli")
        );
        let bad = root.join("bad");
        fs::create_dir(&bad)?;
        symlink(&repo, bad.join(".agents"))?;
        let denied = dispatch(&root, &bad, &request)?;
        assert_eq!(denied["summary"]["skipped"], TOPICS.len());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
