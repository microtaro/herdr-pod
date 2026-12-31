//! List models only when a picker opens, on the host that would run the agent.
//! No chat, prompt, tool request or settings change is needed for discovery.
use super::*;
use std::{
    io::Read,
    sync::{Mutex, mpsc},
};

const LIMIT: u64 = 8 * 1024 * 1024;
const MAX_ROWS: usize = 1024;
const TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Default)]
struct Models(Vec<V>);

struct RecentList {
    directory: PathBuf,
    agent: &'static str,
    at: Instant,
    models: Vec<V>,
}
impl RecentList {
    fn matches(&self, directory: &Path, agent: &str) -> bool {
        self.directory == directory
            && self.agent == agent
            && self.at.elapsed() < Duration::from_secs(300)
    }
    fn model(&self, id: &str) -> Option<&V> {
        self.models.iter().find(|m| {
            if id.is_empty() {
                m.yes("isDefault")
            } else {
                m["id"] == id
            }
        })
    }
}
static RECENT: Mutex<Vec<RecentList>> = Mutex::new(Vec::new());

pub(super) fn remember(directory: &Path, agent: &'static str, models: &[V]) {
    if let Ok(mut lists) = RECENT.lock() {
        lists.retain(|l| {
            l.at.elapsed() < Duration::from_secs(300)
                && (l.directory != directory || l.agent != agent)
        });
        if lists.len() >= 32 {
            lists.remove(0);
        }
        if !models.is_empty() {
            lists.push(RecentList {
                directory: directory.to_owned(),
                agent,
                at: Instant::now(),
                models: models.to_vec(),
            });
        }
    }
}

pub(super) fn require_current(
    directory: &Path, agent: &str, model: &str, effort: &str, tier: &V,
) -> Result<()> {
    let lists = RECENT.lock().map_err(|_| anyhow!("モデル一覧を確認できません"))?;
    let list = lists.iter().find(|l| l.matches(directory, agent))
        .context("実行先のモデル一覧を取得してからもう一度選んでください")?;
    validate_choice(list, model, true, effort, tier)?;
    if !effort.is_empty() && !(agent == "codex" && effort == "none") {
        ensure!(list.model(model).is_some_and(|row| row["efforts"].is_array()),
            "このモデルで指定できる推論量を確認できません");
    }
    Ok(())
}

pub(super) fn require_catalog_choice(
    directory: &Path,
    agent: &str,
    model: &str,
    changed_model: bool,
    effort: &str,
    tier: &V,
) -> Result<()> {
    let Ok(lists) = RECENT.lock() else {
        return Ok(());
    };
    let Some(list) = lists.iter().find(|l| l.matches(directory, agent)) else {
        return Ok(());
    };
    validate_choice(list, model, changed_model, effort, tier)
}

fn validate_choice(list: &RecentList, model: &str, changed_model: bool, effort: &str, tier: &V) -> Result<()> {
    let agent = list.agent;
    let row = list.model(model);
    if changed_model && !model.is_empty() && row.is_none() {
        if let Some(match_label) = list
            .models
            .iter()
            .find(|m| m.s("label").eq_ignore_ascii_case(model))
        {
            bail!("モデル ID {} を使ってください", match_label.s("id"));
        }
        bail!("この実行先の一覧にないモデルです");
    }
    if !effort.is_empty()
        && !(agent == "codex" && effort == "none")
        && let Some(levels) = row.and_then(|m| m["efforts"].as_array())
    {
        ensure!(
            levels.iter().any(|level| level == effort),
            "このモデルで指定できる推論量を選んでください"
        );
    }
    if let Some(tier) = tier.as_str()
        && let Some(row) = row
    {
        ensure!(
            codex_tier(&list.models, row, tier, "") == tier,
            "このモデルで使える速度設定を選んでください"
        );
    }
    Ok(())
}

pub(super) fn keep_effort(directory: &Path, agent: &str, model: &str, effort: &str) -> bool {
    if agent == "agy" {
        return effort.is_empty();
    }
    if agent == "codex" && effort == "none" {
        return true;
    }
    RECENT.lock().ok().is_none_or(|lists| {
        lists
            .iter()
            .find(|l| l.matches(directory, agent))
            .and_then(|l| l.model(model))
            .and_then(|row| row["efforts"].as_array())
            .is_none_or(|levels| levels.iter().any(|level| level == effort))
    })
}

pub(super) fn fast_tier(directory: &Path, model: &str) -> String {
    let recent = RECENT.lock().ok().and_then(|lists| {
        lists
            .iter()
            .find(|list| list.matches(directory, "codex"))
            .and_then(|list| list.model(model))
            .and_then(|row| row["fastTier"].as_str())
            .map(str::to_owned)
    });
    recent.unwrap_or_else(|| "fast".to_owned())
}

pub(super) fn default_launch(directory: &Path, agent: &str) -> Option<(String, Option<String>)> {
    let lists = RECENT.lock().ok()?;
    let list = lists.iter().find(|l| l.matches(directory, agent))?;
    let row = list.model("")?;
    Some((
        row.s("id").to_owned(),
        row["declaredDefaultEffort"].as_str().map(str::to_owned),
    ))
}

pub(crate) fn valid_model(model: &str) -> bool {
    model.len() <= 160
        && model == model.trim()
        && !model.starts_with('-')
        && !model.eq_ignore_ascii_case("default")
        && !model.chars().any(char::is_control)
}

pub(crate) fn valid_effort(agent: &str, effort: &str) -> bool {
    matches!(effort, "" | "low" | "medium" | "high" | "xhigh" | "max")
        || (agent == "codex" && option_id(effort))
}

fn option_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && !value.starts_with('-')
        && !value.eq_ignore_ascii_case("default")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

fn effort_rank(level: &str) -> Option<u8> {
    match level.to_ascii_lowercase().as_str() {
        "none" | "off" => Some(0),
        "minimal" => Some(1),
        "low" => Some(2),
        "medium" => Some(3),
        "high" => Some(4),
        "xhigh" => Some(5),
        "max" => Some(6),
        "ultra" => Some(7),
        _ => None,
    }
}

pub(super) fn codex_effort<'a>(row: &'a V, effort: &'a str) -> Option<&'a str> {
    if effort.is_empty() {
        return None;
    }
    let Some(levels) = row["efforts"]
        .as_array()
        .filter(|levels| !levels.is_empty())
    else {
        return Some(effort);
    };
    if effort == "none" || levels.iter().any(|level| level == effort) {
        return Some(effort);
    }
    if !matches!(effort, "ultra" | "persistent") {
        // Unknown levels may be supported by a newer CLI.
        let Some(ceiling) = effort_rank(effort) else {
            return Some(effort);
        };
        if let Some((level, _)) = levels
            .iter()
            .filter_map(|level| Some((level.as_str()?, effort_rank(level.as_str()?)?)))
            .filter(|(_, rank)| *rank <= ceiling)
            .max_by_key(|(_, rank)| *rank)
        {
            return Some(level);
        }
    }
    row["defaultEffort"]
        .as_str()
        .filter(|default| levels.iter().any(|level| level == *default))
}

pub(super) fn codex_tier<'a>(rows: &[V], row: &V, tier: &'a str, reported: &str) -> &'a str {
    if tier == "default"
        || row["serviceTiers"]
            .as_array()
            .is_none_or(|tiers| tiers.iter().any(|id| id == tier))
        || (tier == reported
            && !rows
                .iter()
                .filter_map(|r| r["serviceTiers"].as_array())
                .flatten()
                .any(|id| id == tier))
    {
        tier
    } else {
        "default"
    }
}

pub(super) fn codex_rows(entries: &V) -> Vec<V> {
    let mut models = Models::default();
    models.codex(entries);
    models.0
}

impl Models {
    // Older CLIs omit this field. An explicit empty list, on the other hand,
    // means the selected model has no effort control.
    fn capabilities(&mut self, start: usize, agent: &str, row: &V) {
        let Some(model) = self.0.get_mut(start) else {
            return;
        };
        if agent == "codex" {
            let tiers = row.get("serviceTiers").or_else(|| row.get("service_tiers"));
            let advertised = tiers.and_then(V::as_array).map(|rows| {
                rows.iter()
                    .filter_map(|r| r.as_str().or_else(|| r["id"].as_str()))
                    .filter(|id| *id == "default" || option_id(id))
                    .collect::<Vec<_>>()
            });
            let legacy = row
                .get("additionalSpeedTiers")
                .or_else(|| row.get("additional_speed_tiers"));
            if let Some(tiers) = advertised {
                if let Some(tier) = tiers.iter().find(|&&id| matches!(id, "priority" | "fast")) {
                    model["fastTier"] = json!(tier);
                }
                model["serviceTiers"] = json!(tiers);
            } else if tiers.is_none()
                && legacy
                    .and_then(V::as_array)
                    .is_some_and(|r| r.iter().any(|v| v == "fast"))
            {
                model["fastTier"] = json!("fast");
            }
        }
        let levels = if agent == "codex" {
            row.get("supportedReasoningEfforts")
                .or_else(|| row.get("supported_reasoning_levels"))
        } else {
            row.get("supportedEffortLevels")
        };
        if row["supportsEffort"] == false {
            model["efforts"] = json!([]);
        } else if let Some(list) = levels.and_then(V::as_array) {
            let mut supported = Vec::new();
            for entry in list {
                if let Some(value) = entry
                    .as_str()
                    .or_else(|| entry["reasoningEffort"].as_str())
                    .or_else(|| entry["effort"].as_str())
                    && !value.is_empty()
                    && valid_effort(agent, value)
                    && !supported.contains(&value)
                {
                    supported.push(value);
                }
            }
            model["efforts"] = json!(supported);
        }
        let default = [
            row.s("defaultReasoningEffort"),
            row.s("default_reasoning_level"),
            row.s("defaultEffort"),
        ]
        .into_iter()
        .find(|s| !s.is_empty());
        if let Some(level) = default.filter(|s| {
            model["efforts"]
                .as_array()
                .is_some_and(|xs| xs.iter().any(|v| v == *s))
        }) {
            model["defaultEffort"] = json!(level);
            model["declaredDefaultEffort"] = json!(level);
        }
        if row.yes("isDefault") || row.yes("is_default") {
            model["isDefault"] = json!(true);
        }
    }
    fn add(&mut self, id: &str, label: &str) {
        let id = id.trim();
        if id.is_empty()
            || !valid_model(id)
            || self.0.len() >= MAX_ROWS
            || self.0.iter().any(|m| m["id"] == id)
        {
            return;
        }
        let label = label.trim();
        let label = if label.is_empty() || label.len() > 240 || label.chars().any(char::is_control)
        {
            id
        } else {
            label
        };
        self.0.push(json!({"id":id,"label":label}));
    }
    fn codex(&mut self, entries: &V) {
        for row in entries.as_array().into_iter().flatten() {
            if !row.yes("hidden") && matches!(row.s("visibility"), "" | "list") {
                let id = [row.s("model"), row.s("slug"), row.s("id")]
                    .into_iter()
                    .find(|s| !s.is_empty())
                    .unwrap_or("");
                let start = self.0.len();
                self.add(id, row.s("displayName"));
                self.capabilities(start, "codex", row);
            }
        }
    }
    fn claude(&mut self, entries: &V) {
        for row in entries.as_array().into_iter().flatten() {
            let id = row.s("value");
            if !id.is_empty() && id != "default" {
                // Keep aliases, including those with a different context window.
                let start = self.0.len();
                self.add(id, row.s("displayName"));
                self.capabilities(start, "claude", row);
            }
        }
    }
    fn agy(&mut self, line: &str) {
        if let Some((id, name)) = line.split_once('\t')
            && !name.trim().is_empty()
            && !name.contains('\t')
        {
            self.add(id, name);
        }
    }
}

// Only the configured Codex model takes the configured effort as its picker default.
fn apply_defaults(models: &mut Models, agent: &str, config: &V) {
    let selected = config.s("model");
    let effort = if agent == "codex" {
        config.s("model_reasoning_effort")
    } else {
        config.s("effortLevel")
    };
    for row in &mut models.0 {
        if !selected.is_empty() {
            if row.s("id") == selected {
                row["isDefault"] = json!(true)
            } else {
                row.as_object_mut().unwrap().remove("isDefault");
            }
        }
        if (agent == "claude" || row.yes("isDefault"))
            && !effort.is_empty()
            && row["efforts"]
                .as_array()
                .is_some_and(|xs| xs.iter().any(|v| v == effort))
        {
            row["defaultEffort"] = json!(effort);
        }
    }
}

fn claude_defaults() -> Option<V> {
    let home = env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or(platform::home().ok()?.join(".claude"));
    let file = platform::read_regular(&home.join("settings.json"), false).ok()?;
    let settings: V = serde_json::from_reader(file.take(LIMIT)).ok()?;
    Some(
        json!({"model":settings["model"],"effortLevel":env::var("CLAUDE_CODE_EFFORT_LEVEL").ok().or_else(||settings["effortLevel"].as_str().map(str::to_owned))}),
    )
}

fn send(input: &mut impl Write, body: V) -> Result<()> {
    writeln!(input, "{body}")?;
    input.flush()?;
    Ok(())
}

fn read_listing(agent: &str, mut input: impl Write, out: impl Read) -> Result<Models> {
    let mut models = Models::default();
    let mut seq = 1;
    let mut config = V::Null;
    let mut cursor = String::new();
    let mut complete = !matches!(agent, "codex" | "claude" | "pi");
    match agent {
        "codex" => send(
            &mut input,
            json!({"method":"initialize","id":seq,
            "params":{"clientInfo":{"name":"herdr_bots","version":env!("CARGO_PKG_VERSION")}}}),
        )?,
        "claude" => send(
            &mut input,
            json!({"type":"control_request","request_id":"pod-list",
            "request":{"subtype":"list_models"}}),
        )?,
        "pi" => send(&mut input, json!({"type":"get_available_models"}))?,
        _ => {}
    }
    // Codex expects stdin to stay open across paginated replies. Batch CLIs
    // (including Claude in print mode) can wait for EOF before exiting.
    let mut input = (agent == "codex").then_some(input);
    for line in BufReader::new(out.take(LIMIT)).lines() {
        let line = line?;
        if agent == "agy" {
            models.agy(&line);
            continue;
        }
        if agent == "opencode" {
            if line.contains('/') && !line.contains(char::is_whitespace) {
                models.add(&line, "");
            }
            continue;
        }
        let Ok(msg) = serde_json::from_str::<V>(&line) else {
            continue;
        };
        match agent {
            "codex" if msg["id"] == "defaults" => {
                config = msg["result"]["config"].clone();
                send(
                    input.as_mut().unwrap(),
                    json!({"method":"model/list","id":seq,"params":{"limit":100,"includeHidden":false}}),
                )?;
            }
            "codex" if msg["id"] == seq => {
                let input = input.as_mut().unwrap();
                ensure!(msg["error"].is_null(), "Codex の一覧を取得できません");
                let mut params = json!({"limit":100,"includeHidden":false});
                if seq == 1 {
                    send(input, json!({"method":"initialized"}))?;
                    seq += 1;
                    send(
                        input,
                        json!({"method":"config/read","id":"defaults","params":{}}),
                    )?;
                    continue;
                } else {
                    let result = &msg["result"];
                    models.codex(&result["data"]);
                    let next = result.s("nextCursor");
                    if next.is_empty() {
                        complete = true;
                        break;
                    }
                    ensure!(
                        next != cursor && seq < 12 && models.0.len() < MAX_ROWS,
                        "Codex のモデル一覧は途中までしか取得できませんでした"
                    );
                    cursor = next.to_owned();
                    params["cursor"] = json!(next);
                }
                seq += 1;
                send(
                    input,
                    json!({"method":"model/list","id":seq,"params":params}),
                )?;
            }
            "claude"
                if msg["type"] == "control_response"
                    && msg["response"]["request_id"] == "pod-list" =>
            {
                models.claude(&msg["response"]["response"]["models"]);
                complete = msg["response"]["response"]["models"].is_array();
                break;
            }
            "pi" if msg["command"] == "get_available_models" => {
                for row in msg["data"]["models"].as_array().into_iter().flatten() {
                    if !row.s("id").is_empty() && !row.s("provider").is_empty() {
                        models.add(
                            &format!("{}/{}", row.s("provider"), row.s("id")),
                            row.s("name"),
                        );
                    }
                }
                complete = msg["data"]["models"].is_array();
                break;
            }
            _ => {}
        }
    }
    ensure!(complete, "モデル一覧は途中までしか取得できませんでした");
    if agent == "codex" {
        apply_defaults(&mut models, agent, &config);
    }
    Ok(models)
}

fn probe(root: &Path, agent: &'static str, exe: &Path) -> Result<Models> {
    let args: &[&str] = match agent {
        "codex" => &["app-server"],
        "claude" => &[
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--strict-mcp-config",
            "--no-session-persistence",
            "--disable-slash-commands",
            "--tools",
            "",
        ],
        "agy" | "opencode" => &["models"],
        "pi" => &["--mode", "rpc", "--no-session", "--no-extensions"],
        _ => return Ok(Models::default()),
    };
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let (mut child, group) = platform::ProcessGroup::spawn(&mut cmd)?;
    let input = child.stdin.take().unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = tx.send(read_listing(agent, input, out));
    });
    let result = rx.recv_timeout(TIMEOUT);
    // These processes only belong to this probe. Never stop the chat's CLI.
    group.kill();
    let _ = child.wait();
    result?
}

fn cache(agent: &str) -> Result<Models> {
    let (dir, folder, name) = match agent {
        "codex" => ("CODEX_HOME", ".codex", "models_cache.json"),
        "hermes" => ("HERMES_HOME", ".hermes", "provider_models_cache.json"),
        _ => return Ok(Models::default()),
    };
    let home = env::var_os(dir)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(platform::home()?.join(folder));
    let file = platform::read_regular(&home.join(name), false)?;
    let data: V = serde_json::from_reader(file.take(LIMIT))?;
    let mut models = Models::default();
    if agent == "codex" {
        models.codex(&data["models"]);
    } else if let Some(providers) = data.as_object() {
        for (provider, record) in providers {
            if record.yes("fallback")
                || !provider
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
            {
                continue;
            }
            for value in record["models"].as_array().into_iter().flatten() {
                if let Some(id) = value.as_str() {
                    models.add(&format!("{provider}:{id}"), "");
                }
            }
        }
    }
    Ok(models)
}

pub(super) fn cached_codex_rows() -> Vec<V> {
    cache("codex").unwrap_or_default().0
}

pub fn list(db: &Store, p: &V) -> Result<V> {
    let name = p.field("agent", 80)?;
    let agent = *agents::ALL
        .iter()
        .find(|a| **a == name)
        .context("Agent を確認してください")?;
    let directory = if let Some(id) = p["chat"].as_str() {
        let chat = db.chat(id)?;
        if let Some(bot) = p.get("bot") {
            ensure!(
                chat["bot"] == *bot,
                "モデルを調べる会話を選び直してください"
            );
        }
        PathBuf::from(chat.s("cwd"))
    } else if let Some(id) = p["bot"].as_str() {
        PathBuf::from(db.bot(id)?.s("home"))
    } else {
        db.root.clone()
    };
    let Some(exe) = platform::program(agents::launch(agent).0) else {
        return Ok(json!({"source":"missing","models":[]}));
    };
    let mut listed = probe(&directory, agent, &exe).unwrap_or_default();
    if agent == "claude"
        && let Some(config) = claude_defaults()
    {
        apply_defaults(&mut listed, agent, &config);
    }
    if !listed.0.is_empty() {
        remember(&directory, agent, &listed.0);
        return Ok(json!({"source":"cli","models":listed.0}));
    }
    remember(&directory, agent, &[]);
    let cached = cache(agent).unwrap_or_default();
    let source = if cached.0.is_empty() {
        "unavailable"
    } else {
        "cache"
    };
    Ok(json!({"source":source, "models":cached.0}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_dispatch_leaves_unknown_effort_and_reconciles_known_capabilities() {
        let rows = codex_rows(&json!([
            {"model":"normal","supportedReasoningEfforts":["medium","high"],"defaultReasoningEffort":"medium",
             "serviceTiers":[{"id":"priority"}]},
            {"model":"without-default","supportedReasoningEfforts":["high"],"serviceTiers":[]},
            {"model":"legacy"}
        ]));
        assert_eq!(codex_effort(&rows[0], ""), None);
        assert_eq!(codex_effort(&rows[0], "none"), Some("none"));
        assert_eq!(codex_effort(&rows[0], "high"), Some("high"));
        assert_eq!(codex_effort(&rows[0], "xhigh"), Some("high"));
        assert_eq!(codex_effort(&rows[0], "low"), Some("medium"));
        assert_eq!(codex_effort(&rows[0], "ultra"), Some("medium"));
        assert_eq!(codex_effort(&rows[0], "persistent"), Some("medium"));
        assert_eq!(codex_effort(&rows[0], "new-level"), Some("new-level"));
        assert_eq!(codex_effort(&rows[1], "low"), None);
        assert_eq!(codex_effort(&rows[2], "low"), Some("low"));
        assert_eq!(codex_effort(&json!({"efforts":[]}), "low"), Some("low"));
        assert_eq!(codex_tier(&rows, &rows[0], "priority", ""), "priority");
        assert_eq!(
            codex_tier(&rows, &rows[1], "priority", "priority"),
            "default"
        );
        assert_eq!(codex_tier(&rows, &rows[1], "fast", "fast"), "fast");
        assert_eq!(codex_tier(&rows, &rows[2], "fast", ""), "fast");
    }

    #[test]
    fn effort_choices_follow_the_model_and_ignore_hidden_or_duplicate_entries() {
        let mut m = Models::default();
        m.codex(&json!([
            {"model":"x","isDefault":true,"supportedReasoningEfforts":[{"reasoningEffort":"high"},{"reasoningEffort":"ultra"},{"reasoningEffort":"persistent"}]},
            {"model":"x","supportedReasoningEfforts":[]},
            {"model":"h","hidden":true},
            {"slug":"y","supported_reasoning_levels":[{"effort":"low"},{"effort":"max"},{"effort":"low"}]},
            {"model":"old"}
        ]));
        m.claude(&json!([
            {"value":"opus","supportedEffortLevels":["medium","high","max","unknown"]},
            {"value":"haiku","supportsEffort":false}
        ]));
        assert_eq!(m.0.len(), 5);
        assert_eq!(m.0[0]["efforts"], json!(["high", "ultra", "persistent"]));
        assert!(m.0[0].yes("isDefault"));
        assert_eq!(m.0[1]["efforts"], json!(["low", "max"]));
        assert!(m.0[2].get("efforts").is_none());
        assert_eq!(m.0[3]["efforts"], json!(["medium", "high", "max"]));
        assert_eq!(m.0[4]["efforts"], json!([]));
        assert!(!valid_effort("claude", "persistent"));
    }

    #[test]
    fn configured_defaults_respect_the_model_and_supported_levels() {
        let mut rows = Models::default();
        rows.codex(&json!([{"model":"a","supportedReasoningEfforts":["low","max"],"defaultReasoningEffort":"low"},{"model":"b","supported_reasoning_levels":["low","high"],"default_reasoning_level":"high"}]));
        apply_defaults(
            &mut rows,
            "codex",
            &json!({"model":"a","model_reasoning_effort":"max"}),
        );
        assert_eq!(rows.0[0]["defaultEffort"], "max");
        assert_eq!(rows.0[1]["defaultEffort"], "high");
        let mut rows = Models::default();
        rows.claude(&json!([{"value":"opus","supportedEffortLevels":["high","xhigh"]},{"value":"tiny","supportsEffort":false}]));
        apply_defaults(
            &mut rows,
            "claude",
            &json!({"model":"opus","effortLevel":"xhigh"}),
        );
        assert_eq!(rows.0[0]["defaultEffort"], "xhigh");
        assert!(rows.0[1]["defaultEffort"].is_null());
    }

    #[test]
    fn speed_comes_from_the_selected_cli_model() {
        let mut models = Models::default();
        models.codex(&json!([
            {"model":"one","serviceTiers":[{"id":"priority"}]},
            {"slug":"two","service_tiers":[{"id":"priority"}]},
            {"slug":"three","additional_speed_tiers":["fast"]},
            {"model":"four","serviceTiers":[],"additionalSpeedTiers":["fast"]},
            {"model":"five","serviceTiers":[{"id":"unknown"}]}
        ]));
        assert_eq!(models.0[0]["fastTier"], "priority");
        assert_eq!(models.0[1]["fastTier"], "priority");
        assert_eq!(models.0[2]["fastTier"], "fast");
        assert!(models.0[3]["fastTier"].is_null());
        assert!(models.0[4]["fastTier"].is_null());
    }

    #[test]
    fn codex_pages_preserve_order_skip_hidden_and_never_start_a_thread() {
        let lines = br#"{"id":1,"result":{}}
{"method":"account/updated","params":{}}
{"id":"defaults","result":{"config":{}}}
{"id":2,"result":{"data":[{"id":"u1","model":"first","displayName":"First"},{"id":"hidden","hidden":true}],"nextCursor":"next"}}
{"id":3,"result":{"data":[{"model":"first"},{"model":"second"},{"model":"-bad"}]}}
"#;
        let mut stdin = vec![];
        let models = read_listing("codex", &mut stdin, &lines[..]).unwrap();
        assert_eq!(
            json!(models.0),
            json!([{"id":"first","label":"First"},{"id":"second","label":"second"}])
        );
        let calls = String::from_utf8(stdin)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<V>(l).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            calls.iter().map(|c| c.s("method")).collect::<Vec<_>>(),
            [
                "initialize",
                "initialized",
                "config/read",
                "model/list",
                "model/list"
            ]
        );
        assert_eq!(calls[4]["params"]["cursor"], "next");
        assert_eq!(calls[3]["params"]["includeHidden"], false);
        let mut cached = Models::default();
        cached.codex(
            &json!([{"slug":"cached","visibility":"list"},{"slug":"disabled","visibility":"hide"}]),
        );
        assert_eq!(cached.0.len(), 1);
        assert_eq!(cached.0[0]["id"], "cached");
    }

    #[test]
    fn claude_control_response_does_not_send_a_prompt_or_select_default() {
        let mut input = Vec::new();
        let lines = br#"{"type":"control_response","response":{"request_id":"other","response":{"models":[{"value":"unrelated"}]}}}
{"type":"control_response","response":{"request_id":"pod-list","response":{"models":[{"value":"default"},{"value":"opus","displayName":"Opus"},{"value":"alias[1m]"}]}}}
"#;
        let rows = read_listing("claude", &mut input, &lines[..]).unwrap().0;
        assert_eq!(
            json!(rows),
            json!([{"id":"opus","label":"Opus"},{"id":"alias[1m]","label":"alias[1m]"}])
        );
        let request = serde_json::from_slice::<V>(&input).unwrap();
        assert_eq!(request["request"]["subtype"], "list_models");
        assert_eq!(request["type"], "control_request");
    }

    #[test]
    fn agy_uses_id_not_display_name_and_pi_keeps_provider() {
        let agy = read_listing(
            "agy",
            Vec::new(),
            &b"loading\r\nm1\tModel One\r\nm2\tModel Two\n"[..],
        )
        .unwrap();
        assert_eq!(agy.0.len(), 2);
        assert_eq!(agy.0[1], json!({"id":"m2","label":"Model Two"}));
        let pi = read_listing("pi", Vec::new(), &br#"{"command":"get_available_models","data":{"models":[{"provider":"p","id":"m","name":"Model"}]}}"#[..]).unwrap();
        assert_eq!(pi.0[0]["id"], "p/m");
    }
}
