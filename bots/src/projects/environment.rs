//! Owner-managed project variables. Only names reach the general snapshot.
//! Host environment bindings hold a reference, never a copy of the secret.
use super::*;

fn valid_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    (1..=128).contains(&key.len())
        && !key.as_bytes()[0].is_ascii_digit()
        && key.bytes().all(|c| c == b'_' || c.is_ascii_alphanumeric())
        && !matches!(
            upper.as_str(),
            "PATH"
                | "HOME"
                | "USER"
                | "SHELL"
                | "TERM"
                | "PWD"
                | "OLDPWD"
                | "TMPDIR"
                | "TEMP"
                | "TMP"
                | "NODE_OPTIONS"
                | "NODE_PATH"
                | "IFS"
                | "ENV"
                | "BASH_ENV"
                | "PROMPT_COMMAND"
                | "ZDOTDIR"
                | "SSH_ASKPASS"
                | "PYTHONPATH"
                | "PYTHONHOME"
                | "RUBYOPT"
                | "PERL5OPT"
                | "HTTP_PROXY"
                | "HTTPS_PROXY"
                | "ALL_PROXY"
                | "NO_PROXY"
                | "USERPROFILE"
                | "APPDATA"
                | "LOCALAPPDATA"
                | "COMSPEC"
                | "PATHEXT"
                | "SYSTEMROOT"
                | "WINDIR"
        )
        && ![
            "ORCA_",
            "LD_",
            "DYLD_",
            "ELECTRON_",
            "NPM_CONFIG_",
            "HERDR_",
            "HC_",
            "GIT_",
            "XDG_",
            "CODEX_",
            "CLAUDE_",
            "OPENAI_",
            "ANTHROPIC_",
            "GEMINI_",
            "GOOGLE_",
            "AGY_",
            "PI_",
            "BASH_FUNC_",
        ]
        .iter()
        .any(|prefix| upper.starts_with(prefix))
        && !provider::API_KEYS.contains(&upper.as_str())
}
pub(super) fn key(v: &V) -> Result<&str> {
    let name = v.as_str().context("環境変数名を入力してください")?.trim();
    ensure!(
        valid_key(name) && name == name.to_ascii_uppercase(),
        "無効な名前または実行環境の予約名です"
    );
    Ok(name)
}

pub fn grants(project: &V, values: &V) -> Result<V> {
    let values = values
        .as_array()
        .context("許可する秘密情報を確認してください")?;
    let mut normalized = Vec::with_capacity(values.len());
    let mut seen = std::collections::HashSet::new();
    for name in values {
        let name = key(name)?;
        ensure!(
            seen.insert(name) && project["config"]["secretDeclarations"].get(name).is_some(),
            "宣言済みの名前を選んでください"
        );
        normalized.push(name);
    }
    Ok(json!(normalized))
}

pub(super) fn redact(project: &mut V) {
    if let Some(config) = project["config"].as_object_mut() {
        if let Some(vars) = config.remove("envVars") {
            config.insert(
                "environmentNames".into(),
                json!(
                    vars.as_object()
                        .map(|m| m.keys().collect::<Vec<_>>())
                        .unwrap_or_default()
                ),
            );
        }
        config.remove("bindings");
    }
}

fn resolve(config: &V, name: &str) -> Option<String> {
    let binding = config["bindings"][name].as_str()?;
    if !valid_key(binding) {
        return None;
    }
    env::var(binding).ok().filter(|s| !s.trim().is_empty())
}

// This helper is deliberately called with no grants for persistent providers.
// Even an approved binding belongs only to an explicit, one-shot owner invocation.
pub(super) fn resolved(config: &V, grants: &[V]) -> Result<V> {
    let mut out = json!({});
    if let Some(vars) = config["envVars"].as_object() {
        for (name, value) in vars {
            if valid_key(name)
                && value.is_string()
                && config["secretDeclarations"].get(name).is_none()
            {
                out[name] = value.clone();
            }
        }
    }
    for grant in grants {
        let name = key(grant)?;
        let Some(decl) = config["secretDeclarations"].get(name) else {
            continue;
        };
        if decl["stage"] != "build" {
            out[name] = json!(
                resolve(config, name)
                    .with_context(|| format!("{name} を実行先で解決できません"))?
            );
        }
    }
    Ok(out)
}

pub fn session(db: &Store, b: &V, c: &V) -> Result<V> {
    if b.s("id").is_empty() || b["id"] != c["bot"] {
        return Ok(json!({}));
    }
    let root = if c["kind"] == "worker" {
        worker_project(db, b, c)?
    } else {
        chat_project(db, b, c)?
    };
    let mut values = json!({});
    let mut remove = std::collections::BTreeSet::new();
    // The parent process can already carry the host-side secret. Do not
    // inherit it under either its original name or its project alias.
    for binding in db.rows(
        "SELECT DISTINCT b.value AS source FROM pod_projects p,
            json_each(p.data,'$.config.bindings') b WHERE b.type='text'",
        [],
    )? {
        if valid_key(binding.s("source")) {
            remove.insert(binding.s("source").to_owned());
        }
    }
    let mut roots = std::collections::BTreeSet::new();
    if let Some(path) = root.as_deref() {
        roots.insert(path);
    }
    if !b.s("project").is_empty() {
        roots.insert(b.s("project"));
    }
    for path in roots {
        let spec = get(db, path)?;
        let cfg = &spec["config"];
        if let Some(names) = cfg["secretDeclarations"].as_object() {
            remove.extend(names.keys().filter(|name| valid_key(name)).cloned());
        }
        if let Some(bindings) = cfg["bindings"].as_object() {
            remove.extend(
                bindings
                    .values()
                    .filter_map(V::as_str)
                    .filter(|name| valid_key(name))
                    .map(str::to_string),
            );
        }
        if Some(path) == root.as_deref()
            && (c["kind"] == "worker" || path == b.s("project"))
            && !c.yes("githubScoped")
            && c["kind"] != "group"
        {
            values = resolved(cfg, &[])?;
        }
    }
    Ok(json!({"set":values,"remove":remove}))
}

pub fn apply_session(cmd: &mut Command, plan: &V) {
    for (name, value) in plan["set"].as_object().into_iter().flatten() {
        if let Some(text) = value.as_str() {
            cmd.env(name, text);
        }
    }
    for name in plan["remove"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(V::as_str)
    {
        cmd.env_remove(name);
    }
}

fn view(project: &V) -> V {
    let config = &project["config"];
    let mut secrets = vec![];
    let mut ready = true;
    if let Some(declared) = config["secretDeclarations"].as_object() {
        for (name, decl) in declared {
            let source = &config["bindings"][name];
            let status = if source.is_null() {
                "missing"
            } else if resolve(config, name).is_some() {
                "ready"
            } else {
                "resolution-failed"
            };
            if decl["required"] != false && status != "ready" {
                ready = false;
            }
            secrets.push(json!({"name":name,"hostEnv":source,"required":decl["required"],"status":status,"stage":decl["stage"]}));
        }
    }
    json!({"project":summary(project.clone()),"envVars":config["envVars"],"secrets":secrets,"ready":ready})
}

pub fn operate(db: &Store, p: &V) -> Result<V> {
    offers::owner(p)?;
    let root = p.field("root", 4096)?;
    let mut project = get(db, root)?;
    ensure!(
        project.n("revision") > 0
            && (project["revision"] == p["revision"]
                || p["action"] == "undo"
                    && p["expectedProject"].is_string()
                    && p["expected"].is_object()
                    && p["revision"]
                        .as_i64()
                        .is_some_and(|n| n > 0 && n < project.n("revision")))
            && matches_registration(db, p, &project)?,
        "登録済みのプロジェクトを読み込み直してください"
    );
    let action = p.s("action");
    if action == "list" || action == "check" {
        return Ok(view(&project));
    }
    let config = &mut project["config"];
    match action {
        "write" | "undo" => {
            let changes = p["changes"]
                .as_object()
                .context("環境変数を確認してください")?;
            ensure!(
                !changes.is_empty() && changes.len() <= 512,
                "変更は1～512件までです"
            );
            for (name, value) in changes {
                ensure!(
                    valid_key(name) && name == &name.to_ascii_uppercase(),
                    "環境変数 {name} は無効または予約済みです"
                );
                if action == "undo" && p["expected"].get(name) != Some(&config["envVars"][name]) {
                    continue;
                }
                if value.is_null() {
                    if let Some(vars) = config["envVars"].as_object_mut() {
                        vars.remove(name);
                    }
                } else {
                    ensure!(
                        value
                            .as_str()
                            .is_some_and(|s| s.len() <= 32768 && !s.contains('\0')),
                        "値を確認してください"
                    );
                    ensure!(
                        config["secretDeclarations"].get(name).is_none(),
                        "秘密情報には同じ名前を使えません"
                    );
                    config["envVars"][name] = value.clone();
                }
            }
            ensure!(
                config["envVars"].to_string().len() <= 65536,
                "環境変数の合計は64 KiBまでです"
            );
        }
        "declare" => {
            let name = key(&p["name"])?;
            ensure!(
                config["secretDeclarations"].get(name).is_none()
                    && config["envVars"].get(name).is_none(),
                "この名前は使用中です"
            );
            ensure!(
                p.get("value").is_none() && p.get("literalValue").is_none(),
                "値は保存できません。実行先の環境変数名を指定してください"
            );
            let stage = p["stage"].as_str().unwrap_or("runtime");
            ensure!(
                matches!(stage, "build" | "runtime" | "both"),
                "利用段階を確認してください"
            );
            config["secretDeclarations"][name] =
                json!({"required":p["required"]!=false,"stage":stage});
            project["declarationIds"][name] = json!(uid());
            if let Some(removed) = project["removedDeclarations"].as_object_mut() {
                removed.remove(name);
            }
        }
        "bind" | "unbind" | "remove" => {
            let name = key(&p["name"])?;
            ensure!(
                config["secretDeclarations"].get(name).is_some(),
                "宣言されていません"
            );
            if action == "bind" {
                let source = p.field("hostEnv", 128)?.trim();
                ensure!(
                    valid_key(source) && p.get("literalValue").is_none(),
                    "実行先の環境変数名を確認してください"
                );
                config["bindings"][name] = json!(source);
            } else {
                if let Some(bindings) = config["bindings"].as_object_mut() {
                    bindings.remove(name);
                }
                if action == "remove" {
                    let previous = config["secretDeclarations"]
                        .as_object_mut()
                        .unwrap()
                        .remove(name).unwrap();
                    let generation = project["declarationIds"].as_object_mut().and_then(|ids|ids.remove(name));
                    host::retire(&mut project, name, generation.as_ref().unwrap_or(&V::Null))?;
                    if project["projectPeers"].is_object() {
                        // Persist the exact declaration and audience with the owner's deletion.
                        // Even a response lost before the desktop starts sending can be retried.
                        project["removedDeclarations"][name] = json!({
                            "previous": previous, "id": generation, "targets":project["projectPeers"]
                        });
                    }
                    // A later declaration of the same name cannot inherit a deleted grant.
                    for bot in db.rows("SELECT id,preferences FROM bots WHERE project=?", [root])? {
                        let mut prefs: V = serde_json::from_str(bot.s("preferences"))?;
                        if let Some(values) = prefs["projectSecretGrants"].as_array_mut() {
                            let before = values.len();
                            values.retain(|v| v.as_str().map(str::trim) != Some(name));
                            if values.len() == before {
                                continue;
                            }
                            db.exec(
                                "UPDATE bots SET preferences=?,revision=revision+1 WHERE id=?",
                                params![prefs, bot["id"]],
                            )?;
                        }
                    }
                }
            }
        }
        _ => bail!("環境の操作を確認してください"),
    }
    let revision = project.n("revision") + 1;
    project["revision"] = json!(revision);
    ensure!(
        db.exec(
            "UPDATE pod_projects SET revision=?,data=? WHERE root=? AND revision=?",
            params![revision, project, root, revision - 1]
        )? == 1,
        "設定を読み込み直してください"
    );
    Ok(view(&project))
}
