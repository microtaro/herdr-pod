//! Automation launch choices. Resolve inherited selections at run time.
//! Never pass a prompt, a command string or permission flags through as extra arguments.
use super::*;

pub(super) fn local(name: &str) -> &str {
    if name == "antigravity" { "agy" } else { name }
}

fn remove(d: &mut V, k: &str) {
    if let Some(obj) = d.as_object_mut() {
        obj.remove(k);
    }
}
fn put(d: &mut V, k: &str, v: &V) {
    if v.is_null() {
        remove(d, k);
    } else {
        d[k] = v.clone();
    }
}
fn arguments(d: &mut V, p: &V) -> Result<()> {
    match p.s("kind") {
        "legacy-extras" => {
            d["extraAgentArgs"] = p["value"].clone();
        }
        "value" => {
            d["agentArgs"] = p["value"].clone();
        }
        "empty" => {
            d["agentArgs"] = json!("");
        }
        "inherit" => remove(d, "agentArgs"),
        _ => bail!("起動引数の形式が違います"),
    }
    Ok(())
}
pub(super) fn patch(d: &mut V, p: &V, previous_agent: &V) -> Result<()> {
    let patch = &p["launchSetupPatch"];
    if let Some(raw) = p.get("extraAgentArgs") {
        ensure!(
            raw.is_string() && patch.is_null(),
            "起動引数は一つの形式で指定してください"
        );
    }
    if !previous_agent.is_null() && *previous_agent != d["agentId"] {
        remove(d, "launchPreferences");
        remove(d, "agentArgs");
    }
    if patch.is_null() {
        return Ok(());
    }
    ensure!(
        patch.as_object().is_some_and(|o| !o.is_empty()
            && o.keys().all(|k| matches!(
                k.as_str(),
                "surface" | "copy" | "choices" | "arguments" | "sources"
            ))),
        "起動設定を確認してください"
    );
    if let Some(copy) = patch.get("copy") {
        for k in [
            "surface",
            "extraAgentArgs",
            "launchPreferences",
            "agentArgs",
        ] {
            put(d, k, &copy[k]);
        }
    }
    if let Some(surface) = patch.get("surface") {
        ensure!(
            matches!(surface.as_str(), Some("chat" | "terminal")),
            "起動方法が違います"
        );
        put(d, "surface", surface);
    }
    if let Some(args) = patch.get("arguments") {
        arguments(d, args)?;
    }
    let src = &patch["sources"];
    if let Some(keys) = src["retiredChoices"].as_array() {
        for key in keys {
            let k = key.as_str().context("起動項目を確認してください")?;
            if let Some(opt) = k.strip_prefix("options.") {
                remove(&mut d["launchPreferences"]["options"], opt);
            } else {
                remove(&mut d["launchPreferences"], k);
            }
        }
    }
    if let Some(legacy) = src.get("legacyArguments") {
        put(d, "extraAgentArgs", legacy);
    }
    if let Some(choices) = patch.get("choices") {
        for k in ["model", "permissionMode"] {
            if let Some(v) = choices.get(k) {
                put(&mut d["launchPreferences"], k, v);
            }
        }
        if let Some(options) = choices["options"].as_object() {
            ensure!(options.len() <= 32, "起動項目は32個までです");
            for (k, v) in options {
                ensure!(
                    !k.is_empty()
                        && !matches!(
                            k.as_str(),
                            "__proto__"
                                | "constructor"
                                | "prototype"
                                | "agentId"
                                | "model"
                                | "permissionMode"
                        ),
                    "起動項目を確認してください"
                );
                put(&mut d["launchPreferences"]["options"], k, v);
            }
        }
    }
    if let Some(args) = src.get("arguments") {
        arguments(d, args)?;
    }
    if let Some(extra) = src.get("extraAgentArgs") {
        put(d, "extraAgentArgs", extra);
    }
    remove(d, "launchSetupPatch");
    Ok(())
}
fn extras(agent: &str, raw: &str, choices: &mut V) -> Result<()> {
    ensure!(
        raw.len() <= 4096
            && !raw
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')),
        "起動引数の長さか文字を確認してください"
    );
    let words = mcp::tokenize(raw)?;
    let mut tokens = words.iter();
    let mut argv = vec![];
    let mut found = std::collections::HashSet::new();
    while let Some(word) = tokens.next() {
        let (flag, value) = if let Some(pair) = word.split_once('=') {
            pair
        } else {
            (
                word.as_str(),
                tokens.next().context("起動引数に値が必要です")?.as_str(),
            )
        };
        ensure!(
            !value.is_empty() && !value.starts_with('-'),
            "起動引数の値を確認してください"
        );
        let (key, value) = match (agent, flag) {
            (
                "claude" | "codex" | "agy" | "codebuddy" | "copilot" | "cursor" | "grok" | "omp"
                | "pi",
                "--model",
            )
            | ("codex" | "cursor" | "grok", "-m")
            | ("agy", "-model") => ("model", value),
            ("claude" | "codebuddy" | "grok" | "agy", "--effort")
            | ("agy", "-effort")
            | ("grok", "--reasoning-effort") => ("effort", value),
            ("codex", "--config" | "-c") => (
                "effort",
                value
                    .strip_prefix("model_reasoning_effort=")
                    .filter(|s| !s.is_empty())
                    .context("推論量の設定だけを指定できます")?,
            ),
            ("pi", "--thinking")
                if matches!(
                    value,
                    "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
                ) =>
            {
                ("effort", value)
            }
            ("copilot", "--reasoning-effort")
                if matches!(
                    value,
                    "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
                ) =>
            {
                ("effort", value)
            }
            ("claude", "--add-dir") | ("copilot", "--context")
                if agent == "claude" || matches!(value, "default" | "long_context") =>
            {
                argv.push(flag);
                argv.push(value);
                continue;
            }
            _ => bail!("この Agent の予定では使えない引数です　{flag}"),
        };
        ensure!(found.insert(key), "起動引数が重複しています　{key}");
        choices[key] = json!(value);
    }
    if !argv.is_empty() {
        choices["argv"] = json!(argv);
    }
    Ok(())
}

pub(super) fn choices(d: &V, c: &V, b: &V) -> Result<V> {
    let target = &d["bot"];
    let setup = &target["agentSetup"];
    let bot = target.is_object();
    let agent = if bot {
        setup["agent"].as_str().unwrap_or(b.s("agent"))
    } else {
        d["agentId"].as_str().unwrap_or(c.s("agent"))
    };
    let a = local(agent);
    provider::validate(a)?;
    let mut out = json!({"agent":a});
    if !setup.is_object() && a == c["agent"] {
        out["model"] = if bot {
            b["model"].clone()
        } else {
            c["model"].clone()
        };
        out["effort"] = if bot {
            b["effort"].clone()
        } else {
            provider::settings(c, b, &V::Null)["effort"].clone()
        };
    } else {
        out["model"] = json!("");
        out["effort"] = json!("");
    }
    let prefs = if bot {
        &setup["launch"]
    } else if d["launchPreferences"].is_object() {
        &d["launchPreferences"]
    } else {
        &d["launchSetupPatch"]["choices"]
    };
    if let Some(v) = prefs["model"].as_str().or(setup["model"].as_str()) {
        if out["model"] != v {
            out["effort"] = json!("");
        }
        out["model"] = json!(v);
    }
    if let Some(v) = prefs["options"]["effort"]
        .as_str()
        .or(prefs["options"]["reasoningEffort"].as_str())
        .or(prefs["effort"].as_str())
        .or(setup["effort"].as_str())
    {
        out["effort"] = json!(v);
    }
    if d.yes("projectOnly") {
        let mode = match prefs.get("permissionMode") {
            None | Some(V::Null) => "standard",
            Some(value) => match value.as_str().context("予定の権限を確認してください")?
            {
                "default" => "standard",
                mode => mode,
            },
        };
        ensure!(
            provider::permits(a, mode),
            "予定の Agent に指定できない権限です"
        );
        out["permission"] = json!(mode);
    }
    if !bot {
        let raw = d["agentArgs"].as_str().unwrap_or(d.s("extraAgentArgs"));
        if !raw.trim().is_empty() {
            ensure!(
                !d.yes("reuseSession"),
                "追加引数には新しいセッションが必要です"
            );
            extras(a, raw, &mut out)?;
        }
    }
    if matches!(a, "codex" | "claude") {
        ensure!(
            models::valid_effort(a, out.s("effort")),
            "推論量を確認してください"
        );
    }
    Ok(out)
}

// Local selectors use the registered path or the id of its bot, chat or hc workspace.
fn project(db: &Store, key: &str) -> Result<PathBuf> {
    let name = key.strip_prefix("id:").unwrap_or(key);
    let dir = if Path::new(name).is_absolute() {
        PathBuf::from(name)
    } else {
        PathBuf::from(
            db.one(
                "SELECT project FROM bots WHERE (id=?1 OR name=?1) AND project!=''",
                [name],
            )?
            .s("project"),
        )
    };
    ensure!(dir.is_dir(), "プロジェクトを確認してください");
    Ok(dir.resolved()?)
}
pub(super) fn target(db: &Store, d: &mut V, input: &mut V) -> Result<()> {
    if d["bot"].is_object() {
        let b = db.bot(d["bot"].field("botId", 128)?)?;
        let agent = d["bot"]["agentSetup"]["agent"]
            .as_str()
            .unwrap_or(b.s("agent"));
        let a = local(agent);
        ensure!(
            d["bot"]["agentSetup"].is_null() || d["bot"]["runsIn"] == "new",
            "既存の会話では Agent を変更できません"
        );
        ensure!(
            d["agentId"].as_str().is_none_or(|s| local(s) == a)
                && d.s("extraAgentArgs").trim().is_empty()
                && d.s("agentArgs").trim().is_empty()
                && d["launchPreferences"]["permissionMode"].is_null()
                && !d.yes("reuseSession")
                && ["runContext", "sourceContext", "repo", "workspace"]
                    .into_iter()
                    .all(|k| d[k].is_null())
                && d["workspaceMode"] != "new_per_run",
            "ボットの予定はその担当の Agent・会話・フォルダーを使います"
        );
        d["agentId"] = json!(if a == "agy" { "antigravity" } else { a });
        d["workspaceMode"] = json!("existing");
        d["projectId"] = json!("");
        return Ok(());
    }
    let project_target =
        d["repo"].is_string() || d["workspace"].is_string() || d["workspaceMode"].is_string();
    if !project_target {
        return Ok(());
    }
    let mode = d["workspaceMode"]
        .as_str()
        .unwrap_or(if d["workspace"].is_string() {
            "existing"
        } else {
            "new_per_run"
        })
        .to_owned();
    ensure!(
        mode == "existing" || !d.yes("reuseSession"),
        "セッションの再利用には既存の作業場所を選んでください"
    );
    if input["chat"].is_null()
        && (d["repo"].is_string() || Path::new(d.s("workspace")).is_absolute())
    {
        let repo = project(db, d["repo"].as_str().unwrap_or(d.s("workspace")))?;
        if mode == "existing" {
            ensure!(
                project(db, d.field("workspace", 4096)?)? == repo,
                "指定した作業場所とプロジェクトが違います"
            );
            d["workspace"] = json!(repo);
            d["workspaceId"] = json!(repo);
        }
        d["projectId"] = json!(repo);
        d["repo"] = json!(repo);
        d["workspaceMode"] = json!(mode);
        d["projectOnly"] = json!(true);
        return Ok(());
    }
    if input["chat"].is_null() {
        let key = d["workspace"]
            .as_str()
            .unwrap_or(d.s("repo"))
            .trim_start_matches("id:");
        let matches=db.rows("SELECT h.id FROM bots b JOIN chats h ON h.bot=b.id AND h.kind='home' WHERE b.archived=0 AND (b.project=?1 OR b.id=?1 OR b.name=?1 OR EXISTS(SELECT 1 FROM chats x LEFT JOIN workspaces w ON w.chat=x.id WHERE x.bot=b.id AND (x.id=?1 OR x.cwd=?1 OR w.space=?1)))",[key])?;
        ensure!(
            matches.len() == 1,
            "このプロジェクトを担当する会話を指定してください"
        );
        input["chat"] = matches[0]["id"].clone();
    }
    let c = db.chat(input.s("chat"))?;
    let b = db.bot(c.s("bot"))?;
    let workspace = if mode == "existing" {
        let w = d.field("workspace", 4096)?;
        Some(workers::placement(db, &c, &b, &json!({"worktree":w}))?.0)
    } else {
        None
    };
    let repo = if let Some(repo) = d["repo"].as_str() {
        project(db, repo)?
    } else if !b.s("project").is_empty() {
        project(db, b.s("project"))?
    } else {
        workspace
            .clone()
            .context("プロジェクトを指定してください")?
    };
    if let Some(dir) = workspace.as_ref()
        && *dir != repo
    {
        let git_dir = |path: &Path| {
            workers::git(
                path,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            )
        };
        ensure!(
            git_dir(dir)? == git_dir(&repo)?,
            "プロジェクトと作業場所のリポジトリが違います"
        );
    }
    let ctx = &d["runContext"];
    if !ctx.is_null() {
        ensure!(
            ctx["kind"] == "workspace-run"
                && matches!(ctx.s("hostId"), "local" | "runtime:local")
                && !ctx.s("projectId").is_empty()
                && !ctx.s("projectHostSetupId").is_empty()
                && project(db, ctx.field("repoId", 4096)?)? == repo
                && Path::new(ctx.s("path")) == repo,
            "実行先がプロジェクトと一致しません"
        );
    }
    d["projectId"] = json!(repo);
    d["workspaceMode"] = json!(mode);
    d["workspaceId"] = workspace
        .as_ref()
        .map_or(V::Null, |_| d["workspace"].clone());
    if mode == "new_per_run" {
        d["repo"] = json!(repo);
    }
    Ok(())
}
