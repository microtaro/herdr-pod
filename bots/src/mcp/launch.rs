//! Resolve the effective configuration in the same app-server and working
//! directory as the thread. A partial response cannot prove MCP is off.
use super::*;

pub(crate) fn codex_read_only(response: &V, look: bool) -> Result<V> {
    let error = "Codex の MCP を無効にできないため読み取り専用実行を中止しました";
    ensure!(
        response["config"].is_object() && response["origins"].is_object(),
        "{error}"
    );
    let mut out = json!({"features.plugins":false,"web_search":"disabled"});
    if cfg!(windows) {
        out["allow_login_shell"] = json!(false);
    }
    // No shell command is allowed until a command-specific policy can run.
    out["features.shell_tool"] = json!(false);
    out["features.unified_exec"] = json!(false);
    out["features.hooks"] = json!(false);
    if !look {
        for feature in [
            "hooks",
            "shell_tool",
            "unified_exec",
            "view_image",
            "image_generation",
            "apps",
            "browser_use",
            "in_app_browser",
            "computer_use",
            "multi_agent",
            "memories",
        ] {
            out[format!("features.{feature}")] = json!(false);
        }
    }
    if let Some(servers) = response["config"]
        .get("mcp_servers")
        .filter(|v| !v.is_null())
    {
        for (name, server) in servers.as_object().context(error)? {
            ensure!(safe_key(name) && server.is_object(), "{error}");
            let key = format!("mcp_servers.{name}.enabled");
            ensure!(
                !matches!(
                    response["origins"][&key]["name"].s("type"),
                    "legacyManagedConfigTomlFromFile" | "legacyManagedConfigTomlFromMdm"
                ),
                "{error}"
            );
            out[key] = json!(false);
        }
    }
    Ok(out)
}

fn safe_key(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

// Dotted settings preserve unrelated servers. A URL merged onto a stdio
// command is invalid in Codex. Neither a shared server nor a URL gets a caller.
pub(crate) fn codex_tools(servers: &V, effective: &V, config: &V) -> Result<V> {
    let mut out = json!({});
    let existing = &effective["config"]["mcp_servers"];
    ensure!(
        effective["config"].is_object() && (existing.is_null() || existing.is_object()),
        "Codex の MCP 設定を確認してください"
    );
    for (name, server) in servers.as_object().context("MCP の形式")? {
        if server["enabled"] == false {
            continue;
        }
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        {
            eprintln!("Codex で起動できない名前の接続を省きました");
            continue;
        }
        let own = config["ownTools"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|k| k == name));
        let http = server["url"].is_string();
        if existing.get(name).is_some() {
            eprintln!("Codex に同名の設定があるため Bot からの指定を省きました");
            continue;
        }
        let prefix = format!("mcp_servers.{name}");
        if http {
            out[format!("{prefix}.url")] = server["url"].clone();
            if server["http_headers"].is_object() {
                out[format!("{prefix}.http_headers")] = server["http_headers"].clone();
            }
        } else {
            out[format!("{prefix}.command")] = server["command"].clone();
            out[format!("{prefix}.args")] =
                json!(server["args"].as_array().cloned().unwrap_or_default());
            let mut vars = server["env"].clone();
            if own && let Some(id) = config["toolSession"].as_str() {
                ensure!(
                    vars.is_null() || vars.is_object(),
                    "環境変数を確認してください"
                );
                vars["HERDR_POD_SESSION_ID"] = json!(id);
            }
            if !vars.is_null() {
                out[format!("{prefix}.env")] = vars;
            }
        }
    }
    Ok(out)
}

#[test]
fn thread_configuration_and_managed_layers() -> Result<()> {
    let mut config = json!({"origins":{},"config":{"mcp_servers":{"taken":{"command":"bin"}}}});
    let off = codex_read_only(&config, false)?;
    assert_eq!(off["mcp_servers.taken.enabled"], false);
    assert_eq!(off["features.shell_tool"], false);
    assert_eq!(off["features.plugins"], false);
    assert_eq!(
        codex_read_only(&config, true)?["features.shell_tool"],
        false
    );
    config["origins"]["mcp_servers.taken.enabled"] =
        json!({"name":{"type":"legacyManagedConfigTomlFromMdm"}});
    assert!(codex_read_only(&config, true).is_err());
    for bad in [
        json!({"config":{}}),
        json!({"config":{"mcp_servers":{"wrong.key":{}}},"origins":{}}),
        json!({"config":{"mcp_servers":[]},"origins":{}}),
    ] {
        assert!(codex_read_only(&bad, true).is_err());
    }
    let out = codex_tools(
        &json!({"taken":{"url":"https://example.invalid"},"sub":{"command":"sub"},"shared":{"command":"host"}}),
        &config,
        &json!({"ownTools":["taken","sub"],"toolSession":"chat"}),
    )?;
    assert!(out.get("mcp_servers.taken.url").is_none());
    assert!(out.get("mcp_servers.shared.env").is_none());
    assert_eq!(out["mcp_servers.sub.env"]["HERDR_POD_SESSION_ID"], "chat");
    Ok(())
}

// An ephemeral browser handshake must not start unrelated configured commands.
// Never merge an owner's existing transport or credentials into this server.
pub(crate) fn codex_login(name: &str, tools: &V, effective: &V) -> Result<V> {
    validation::name(name)?;
    ensure!(
        effective["config"]["mcp_servers"].get(name).is_none(),
        "同名の MCP 設定があります"
    );
    let mut out = codex_read_only(effective, false)?;
    let url = tool_url(&tools[name])?;
    ensure!(
        url.starts_with("https://"),
        "HTTPS の接続先を確認してください"
    );
    out[format!("mcp_servers.{name}.url")] = json!(url);
    out[format!("mcp_servers.{name}.enabled")] = json!(true);
    Ok(out)
}

#[test]
fn login_thread_excludes_unrelated_commands() -> Result<()> {
    let effective = json!({"origins":{},"config":{"mcp_servers":{"taken":{"command":"local"}}}});
    let servers =
        json!({"a":{"url":"https://example.invalid"},"taken":{"url":"https://example.invalid"}});
    assert!(codex_login("taken", &servers, &effective).is_err());
    let configured = codex_login("a", &servers, &effective)?;
    assert_eq!(configured["mcp_servers.taken.enabled"], false);
    assert_eq!(configured["mcp_servers.a.enabled"], true);
    assert_eq!(configured["features.shell_tool"], false);
    assert_eq!(configured["mcp_servers.a.url"], "https://example.invalid");
    Ok(())
}

fn pairs(values: &V) -> V {
    match values {
        V::Array(_) => values.clone(),
        V::Object(values) => json!(
            values
                .iter()
                .map(|(name, value)| json!({"name":name,"value":value}))
                .collect::<Vec<_>>()
        ),
        _ => json!([]),
    }
}
fn absolute(command: &str, vars: &V, cmd: &Command, cwd: &Path) -> Option<PathBuf> {
    if Path::new(command).is_absolute() {
        return Some(command.into());
    }
    let path_key = |key: &str| key == "PATH" || cfg!(windows) && key.eq_ignore_ascii_case("PATH");
    let mut candidates = vec![];
    if let Some(suffix) = command
        .strip_prefix("~/")
        .or_else(|| command.strip_prefix("~\\"))
    {
        let home = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
        candidates.push(PathBuf::from(home).join(suffix));
    } else if command.contains(['/', '\\']) {
        candidates.push(cwd.join(command));
    } else {
        let inherited = cmd
            .get_envs()
            .find(|(name, _)| name.to_str().is_some_and(path_key))
            .map(|(_, v)| v.map(std::ffi::OsStr::to_owned))
            .unwrap_or_else(|| env::var_os("PATH"));
        let path = vars
            .as_array()?
            .iter()
            .find(|row| path_key(row.s("name")))
            .map(|row| std::ffi::OsString::from(row.s("value")))
            .or(inherited)?;
        for dir in env::split_paths(&path).filter(|s| !s.as_os_str().is_empty()) {
            candidates.push(cwd.join(dir).join(command));
        }
    }
    for path in candidates {
        let mut files = vec![path.clone()];
        if cfg!(windows) && path.extension().is_none() {
            for ext in ["exe", "cmd", "bat", "com"] {
                files.push(path.with_extension(ext));
            }
        }
        if let Some(file) = files.into_iter().find(|p| {
            p.is_absolute()
                && p.metadata()
                    .is_ok_and(|m| m.is_file() && platform::executable_file(p, &m))
        }) {
            return Some(file);
        }
    }
    None
}
pub(crate) fn acp_servers(agent: &str, tools: &V, cmd: &Command, cwd: &Path) -> Result<Vec<V>> {
    let mut servers = vec![];
    for (name, value) in tools.as_object().context("MCP の形式")? {
        if value["url"].is_string() {
            servers.push(json!({"name":name,"type":"http","url":value["url"],"headers":pairs(&value["headers"])}));
        } else {
            let vars = pairs(&value["env"]);
            let program = executable(value)?;
            let command = if matches!(agent, "qoder-cn" | "dsh") {
                let Some(path) = absolute(program, &vars, cmd, cwd) else {
                    eprintln!("実行ファイルが見つからない MCP 接続を省きました。");
                    continue;
                };
                json!(path)
            } else {
                json!(program)
            };
            servers.push(json!({"name":name,"command":command,"args":value["args"].as_array().cloned().unwrap_or_default(),"env":vars}));
        }
    }
    Ok(servers)
}

const PI_EXTENSION: &str = r#"const key = Symbol.for("herdr.pod.mcp");
export default function register(api) {
  const input = process.env.HERDR_POD_PI_SERVERS;
  delete process.env.HERDR_POD_PI_SERVERS;
  if (input) globalThis[key] = JSON.parse(input);
  if (typeof api.registerMcpServer !== "function") return;
  for (const [name, server] of Object.entries(globalThis[key] || {})) {
    try { api.registerMcpServer(name, server); }
    catch { console.error("MCP registration failed", name); }
  }
}
"#;

pub(crate) struct PiExtension {
    path: PathBuf,
    identity: (u64, u64),
}
impl Drop for PiExtension {
    fn drop(&mut self) {
        if platform::file_identity(&self.path).ok() == Some(self.identity)
            && fs::metadata(&self.path).is_ok_and(|m| m.len() == PI_EXTENSION.len() as u64)
            && fs::read_to_string(&self.path).is_ok_and(|s| s == PI_EXTENSION)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}
pub(crate) fn pi_extension(
    root: &Path,
    tools: &V,
    cmd: &mut Command,
) -> Result<Option<PiExtension>> {
    cmd.env_remove("HERDR_POD_PI_SERVERS");
    if tools == &json!({}) {
        return Ok(None);
    }
    ensure!(
        root.resolved()? == root,
        "Pi の会話フォルダーを確認してください"
    );
    let mut servers = json!({});
    for (name, configured) in tools.as_object().context("MCP の形式")? {
        let mut server = configured.clone();
        if let Some(row) = server.as_object_mut() {
            row.retain(|key, _| {
                matches!(key.as_str(), "url" | "headers" | "command" | "args" | "env")
            });
            if server["env"].is_array() {
                let mut vars = json!({});
                for row in server["env"].as_array().unwrap() {
                    vars[row.s("name")] = row["value"].clone();
                }
                server["env"] = vars;
            }
        }
        servers[name] = server;
    }
    let path = root.join(format!(".tools-{}.mjs", uid()));
    let mut file = platform::private_file(&path, false)?;
    file.write_all(PI_EXTENSION.as_bytes())?;
    drop(file);
    let identity = platform::file_identity(&path)?;
    cmd.arg("--extension")
        .arg(&path)
        .env("HERDR_POD_PI_SERVERS", servers.to_string());
    Ok(Some(PiExtension { path, identity }))
}

#[test]
fn acp_pairs_and_private_pi_extension() -> Result<()> {
    let temp = env::temp_dir().join(format!("herdr-test-{}", uid()));
    fs::create_dir(&temp)?;
    let root = temp.resolved()?;
    let tools = json!({"remote":{"url":"https://example.invalid/","type":"http","headers":{"X-Key":"private-value"}},
        "stdio":{"command":"missing-program-for-test","args":["--demo"],"env":{"NAME":"value"}}});
    let mut cmd = Command::new("unused");
    cmd.env_remove("PATH");
    let config = acp_servers("agy", &tools, &cmd, &root)?;
    let server = |name: &str| {
        config
            .iter()
            .find(|row| row["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(
        server("remote")["headers"],
        json!([{"name":"X-Key","value":"private-value"}])
    );
    assert_eq!(
        server("stdio")["env"],
        json!([{"name":"NAME","value":"value"}])
    );
    assert_eq!(acp_servers("dsh", &tools, &cmd, &root)?.len(), 1);
    let extension = pi_extension(&root, &tools, &mut cmd)?.unwrap();
    let path = extension.path.clone();
    assert!(!fs::read_to_string(&path)?.contains("private-value"));
    assert!(
        !cmd.get_args()
            .any(|arg| arg.to_string_lossy().contains("private-value"))
    );
    drop(extension);
    assert!(!path.exists());
    fs::remove_dir_all(temp)?;
    Ok(())
}
