//! Ask this Codex child about the actual working directory. During a steer,
//! other replies, requests and streamed text must reach the main loop in order.
use super::*;

impl Live {
    pub(super) fn append_skills(
        &mut self,
        body: &str,
        rows: &V,
        parts: &mut Vec<V>,
        sink: &mut impl Sink,
    ) -> Result<()> {
        if self.agent != "codex" || !rows.as_array().is_some_and(|a| !a.is_empty()) {
            return Ok(());
        }
        let cwd = self.config.s("cwd").to_owned();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut changed = false;
        let report = 'report: loop {
            let mut params = json!({"cwds":[cwd]});
            if changed {
                params["forceReload"] = json!(true);
            }
            let id = self.request("skills/list", params)?;
            while Instant::now() < deadline {
                sink.tick()?;
                match self.rx.recv_timeout(Duration::from_millis(80)) {
                    Ok(v) if v["method"] == "skills/changed" => {
                        changed = true;
                        continue 'report;
                    }
                    Ok(mut v) if v["id"] == id && v["method"].is_null() => {
                        break 'report v["error"].is_null().then(|| v["result"].take());
                    }
                    Ok(v) => self.deferred.push_back(v),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(_) => bail!("Codex の接続が終了しました。"),
                }
            }
            break None;
        };
        // A change while listing invalidated that generation. A failed refresh
        // must not pass on a path that the child may have just unloaded.
        if !changed || report.is_some() {
            parts.extend(chat_skills::codex_input(body, rows, report.as_ref(), &cwd)?);
        }
        Ok(())
    }
}

// One Codex child owns the entire extraRoots set. Ask before thread/start or
// thread/resume. No roots refusal should prevent a thread from being started.
impl Live {
    pub(super) fn set_skill_roots(&mut self, folder: &Path, sink: &mut impl Sink) -> Result<bool> {
        let id = self.request(
            "skills/extraRoots/set",
            json!({"extraRoots":[folder.join("skills")]}),
        )?;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Some(v) = self.next(sink)?
                && v["id"] == id
                && v["method"].is_null()
            {
                return Ok(v["error"].is_null() && v.get("result").is_some());
            }
        }
        Ok(false)
    }
}

fn version(agent: &str) -> Option<(u32, u32, u32)> {
    let mut cmd = platform::command(agents::launch(agent).0);
    for key in API_KEYS {
        cmd.env_remove(key);
    }
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (mut child, group) = platform::ProcessGroup::spawn(&mut cmd).ok()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                group.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let text = String::from_utf8(child.wait_with_output().ok()?.stdout).ok()?;
    let value = regex::Regex::new(r"(?:^|\s)v?(\d+)\.(\d+)\.(\d+)(?:\s|$)")
        .ok()?
        .captures(&text)?;
    Some((
        value[1].parse().ok()?,
        value[2].parse().ok()?,
        value[3].parse().ok()?,
    ))
}

fn inline_paths(content: &str, dir: &Path) -> Option<String> {
    let mut config: V = if content.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(content).ok()?
    };
    let skills = config
        .as_object_mut()?
        .entry("skills")
        .or_insert_with(|| json!({}));
    let paths = if skills.is_array() {
        skills
    } else {
        skills
            .as_object_mut()?
            .entry("paths")
            .or_insert_with(|| json!([]))
    };
    paths.as_array_mut()?.push(json!(dir));
    Some(config.to_string())
}

fn inherited(settings: &V, name: &str) -> Option<String> {
    let plan = &settings["projectEnv"];
    if plan["remove"]
        .as_array()
        .is_some_and(|a| a.iter().any(|v| v == name))
    {
        return Some(String::new());
    }
    if let Some(value) = plan["set"][name].as_str() {
        return Some(value.to_owned());
    }
    match env::var(name) {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => Some(String::new()),
        Err(_) => None,
    }
}

pub(crate) fn configure_agent(agent: &str, settings: &mut V, folder: &Path) -> bool {
    let dir = folder.join("skills");
    match agent {
        "pi" | "aug" => settings["skillArgs"] = json!(["--skill", dir]),
        "omp" if !version(agent).is_some_and(|v| ((18, 1, 5)..(18, 1, 9)).contains(&v)) => {
            settings["skillArgs"] = json!(["--plugin-dir", folder]);
        }
        "copilot" => {
            let Some(path) = dir.to_str().filter(|p| !p.contains(',')) else {
                return false;
            };
            let name = "COPILOT_SKILLS_DIRS";
            let Some(content) = inherited(settings, name) else {
                return false;
            };
            let dirs = if content.trim().is_empty() {
                path.to_owned()
            } else {
                format!("{},{path}", content.trim())
            };
            settings["skillEnv"] = json!({(name):dirs});
        }
        "opencode" | "opencode2" if version(agent).is_some_and(|v| v >= (2, 0, 14)) => {
            let name = "OPENCODE_CONFIG_CONTENT";
            let Some(content) = inherited(settings, name).and_then(|s| inline_paths(&s, &dir))
            else {
                return false;
            };
            settings["skillEnv"] = json!({(name):content});
        }
        // Grok skips outward links in a plugin directory.
        _ => return false,
    }
    true
}

pub(super) fn command(cmd: &mut Command, agent: &str, config: &V) {
    if agent == "claude"
        && let Some(folder) = config["linkedFolder"].as_str()
    {
        cmd.arg("--add-dir").arg(folder);
    }
    if agent == "pi" {
        for path in config["ownSkillFolders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(V::as_str)
        {
            cmd.arg("--skill").arg(path);
        }
    }
    cmd.args(
        config["skillArgs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(V::as_str),
    );
    for (key, value) in config["skillEnv"].as_object().into_iter().flatten() {
        if let Some(value) = value.as_str() {
            cmd.env(key, value);
        }
    }
}

#[test]
fn linked_provider_roots() {
    let root = Path::new("bot-linked-skills/test");
    let mut config = json!({"linkedFolder":root});
    let mut cmd = Command::new("claude");
    command(&mut cmd, "claude", &config);
    assert_eq!(
        cmd.get_args().collect::<Vec<_>>(),
        ["--add-dir", "bot-linked-skills/test"]
    );
    assert!(!configure_agent("grok", &mut config, root));
    assert!(configure_agent("pi", &mut config, root));
    assert_eq!(config["skillArgs"], json!(["--skill", root.join("skills")]));
    let paths = inline_paths(r#"{"other":true,"skills":{"paths":["a"],"keep":1}}"#, root).unwrap();
    assert_eq!(
        serde_json::from_str::<V>(&paths).unwrap(),
        json!({"other":true,"skills":{"paths":["a",root],"keep":1}})
    );
    for raw in ["/*note*/{}", r#"{"skills":{"paths":null}}"#, "[]"] {
        assert!(inline_paths(raw, root).is_none());
    }
}
