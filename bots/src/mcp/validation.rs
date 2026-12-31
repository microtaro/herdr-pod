use super::*;

pub(super) fn name(value: &str) -> Result<()> {
    ensure!(
        value.len() <= 64
            && value
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
        "接続名は英数字で始まる64文字以内の英数字、-、_ にしてください"
    );
    Ok(())
}

pub(super) fn origin(url: &str) -> Result<String> {
    tool_url(&json!({"url":url}))?;
    let (scheme, addr) = url.split_once("://").unwrap();
    let scheme = scheme.to_ascii_lowercase();
    let raw = addr
        .split(['/', '?', '#'])
        .next()
        .unwrap()
        .rsplit('@')
        .next()
        .unwrap();
    let (host, port) = raw
        .rsplit_once(':')
        .filter(|(_, p)| !p.contains(']'))
        .unwrap_or((raw, ""));
    let host = if let Some(ip) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        format!("[{}]", ip.parse::<std::net::Ipv6Addr>()?)
    } else {
        host.to_ascii_lowercase()
    };
    let port = if port.is_empty() {
        if scheme == "https" { 443 } else { 80 }
    } else {
        port.parse::<u16>()?
    };
    Ok(format!("{scheme}://{host}:{port}"))
}

fn key_name(k: &str, header: bool) -> bool {
    !k.is_empty()
        && k.len() <= 256
        && if header {
            k.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))
        } else {
            k.bytes()
                .enumerate()
                .all(|(i, c)| c.is_ascii_alphabetic() || c == b'_' || i > 0 && c.is_ascii_digit())
        }
}
fn valid_value(value: &str, header: bool) -> bool {
    !value.contains('\0')
        && value.encode_utf16().count() <= 4096
        && (!header || !value.contains(['\n', '\r']))
}

fn unique(k: &str, header: bool, seen: &mut std::collections::BTreeSet<String>) -> Result<()> {
    let normalized = if header || cfg!(windows) {
        k.to_ascii_lowercase()
    } else {
        k.to_owned()
    };
    ensure!(
        key_name(k, header) && seen.insert(normalized),
        "名前の形式または重複を確認してください"
    );
    Ok(())
}

pub(super) fn secrets(cfg: &V, old: &V, header: bool) -> Result<V> {
    let field = if header { "headers" } else { "env" };
    let mut values = json!({});
    let Some(rows) = cfg.get(field) else {
        return Ok(values);
    };
    let rows = rows.as_array().context("秘密値の行を確認してください")?;
    ensure!(rows.len() <= 64, "秘密値は64件までです");
    let mut seen = Default::default();
    for row in rows {
        let key = row.field("key", 256)?;
        unique(key, header, &mut seen)?;
        ensure!(
            row.as_object().is_some_and(|fields| fields
                .keys()
                .all(|k| matches!(k.as_str(), "key" | "keep" | "value" | "configured"))),
            "秘密値の指定を確認してください"
        );
        let value = match (row.get("keep"), row.get("value")) {
            (Some(V::Bool(true)), None) => {
                if header {
                    ensure!(
                        old["url"].is_string() && origin(old.s("url"))? == origin(cfg.s("url"))?,
                        "接続先が変わりました。ヘッダーを再入力してください"
                    );
                } else {
                    ensure!(
                        old["command"] == cfg["command"],
                        "実行ファイルが変わりました。環境変数を再入力してください"
                    );
                }
                let saved = &old[field];
                saved[key]
                    .as_str()
                    .or_else(|| {
                        if !header {
                            return None;
                        }
                        saved
                            .as_object()?
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(key))?
                            .1
                            .as_str()
                    })
                    .context("保存値がありません。再入力してください")?
            }
            (None, Some(V::String(value))) if !value.is_empty() => value.as_str(),
            _ => bail!("保存値の維持または新しい値を指定してください"),
        };
        ensure!(
            valid_value(value, header),
            "秘密値は4096文字までで、ヘッダーでは改行できません"
        );
        let key = if header {
            key.to_ascii_lowercase()
        } else {
            key.to_owned()
        };
        values[key] = json!(value);
    }
    Ok(values)
}

pub(super) fn transport_fields(s: &V) -> Result<()> {
    ensure!(
        !s.as_object().is_some_and(|row| row.keys().any(|k| matches!(
            k.trim()
                .replace(['_', '-'], "")
                .to_ascii_lowercase()
                .as_str(),
            "httpheaders"
                | "envhttpheaders"
                | "bearertokenenvvar"
                | "bearertoken"
                | "authorization"
                | "auth"
                | "oauth"
                | "accesstoken"
        ) || (k != "headers"
            && k.trim().eq_ignore_ascii_case("headers")))),
        "認証情報はヘッダーの設定欄で指定してください"
    );
    Ok(())
}

// Extra metadata belongs to storage only. Never let an Agent interpret
// unknown fields as a second transport or credential source.
pub(super) fn runtime(s: &V) -> Result<V> {
    server(s)?;
    let mut entry = if s["url"].is_string() {
        json!({"type":"http","url":s["url"]})
    } else {
        json!({"command":s["command"]})
    };
    for k in ["enabled", "args", "headers", "env"] {
        if let Some(value) = s.get(k) {
            entry[k] = value.clone();
        }
    }
    if let Some(rows) = s["env"].as_array() {
        let mut map = json!({});
        for row in rows {
            map[row.s("name")] = row["value"].clone();
        }
        entry["env"] = map;
    }
    Ok(entry)
}

pub(super) fn server(s: &V) -> Result<()> {
    transport_fields(s)?;
    ensure!(
        s.is_object() && s.get("enabled").is_none_or(V::is_boolean),
        "MCP の形式を確認してください"
    );
    let remote = s["url"].is_string();
    if remote {
        tool_url(s)?;
        ensure!(
            s["env"].is_null() && s["args"].is_null(),
            "URL に環境変数や引数を指定できません"
        );
    } else {
        ensure!(
            s["url"].is_null() && s["headers"].is_null() && s["credential"].is_null(),
            "コマンド形式の設定を確認してください"
        );
        executable(s)?;
    }
    let field = if remote { "headers" } else { "env" };
    if let Some(rows) = s.get(field) {
        let mut seen = Default::default();
        ensure!(
            rows.as_object().map_or_else(
                || rows.as_array().is_some_and(|a| !remote && a.len() <= 64),
                |o| o.len() <= 64
            ),
            "秘密値は64件までです"
        );
        let entries = rows
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.as_str(), v))
            .chain(
                rows.as_array()
                    .into_iter()
                    .flatten()
                    .map(|v| (v.s("name"), &v["value"])),
            );
        for (k, v) in entries {
            unique(k, remote, &mut seen)?;
            ensure!(
                v.as_str().is_some_and(|s| valid_value(s, remote)),
                "秘密値を確認してください"
            );
        }
    }
    Ok(())
}

pub(super) fn scrub(server: &V, text: &str) -> String {
    let mut values = Vec::new();
    for key in ["headers", "env"] {
        values.extend(
            server[key]
                .as_object()
                .into_iter()
                .flat_map(|m| m.values())
                .filter_map(V::as_str),
        );
        values.extend(
            server[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v["value"].as_str()),
        );
    }
    values.retain(|s| !s.is_empty());
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    values.dedup();
    values
        .into_iter()
        .fold(text.to_owned(), |s, value| s.replace(value, "[redacted]"))
}

// Read only names and enablement. Thread startup still checks the actual effective Codex
// configuration, including overrides not visible in the owner's file.
pub(super) fn owner_names(db: &Store, bot: &V) -> Result<std::collections::BTreeSet<String>> {
    Ok(owner_servers(db, bot)?.0)
}

type Names = std::collections::BTreeSet<String>;

// Reserve even a disabled entry: enabling it later must not merge its
// credentials into a same-named connection in the Bot's launch settings.
pub(super) fn owner_servers(db: &Store, bot: &V) -> Result<(Names, Names)> {
    let mut names = Names::new();
    let mut disabled = Names::new();
    let agent = bot.s("agent");
    if !matches!(agent, "codex" | "claude") {
        return Ok((names, disabled));
    }
    #[cfg(test)]
    let user = db.root.clone();
    #[cfg(not(test))]
    let user = {
        let _ = db;
        platform::home()?
    };
    let mut paths = if agent == "codex" {
        let root = user.join(".codex");
        #[cfg(not(test))]
        let root = env::var_os("CODEX_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or(root);
        vec![root.join("config.toml")]
    } else {
        let path = user.join(".claude.json");
        #[cfg(not(test))]
        let path = env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|d| !d.is_empty())
            .map(|p| PathBuf::from(p).join(".claude.json"))
            .unwrap_or(path);
        vec![path]
    };
    if !bot.s("home").is_empty() {
        paths.push(Path::new(bot.s("home")).join(if agent == "codex" {
            ".codex/config.toml"
        } else {
            ".mcp.json"
        }));
    }
    for (index, path) in paths.into_iter().enumerate() {
        if !path.try_exists()? {
            continue;
        }
        let file = platform::read_regular(&path, false)?;
        ensure!(
            file.metadata()?.len() <= 4 * 1024 * 1024,
            "Agent の設定を確認してください"
        );
        if agent == "codex" {
            let mut section = String::new();
            for line in io::BufReader::new(file.take(4 * 1024 * 1024)).lines() {
                let line = line?;
                let line = line.trim();
                if line.starts_with('[') {
                    section.clear();
                    if let Some(head) = line
                        .trim_start_matches('[')
                        .split_once(']')
                        .map(|v| v.0.trim())
                    {
                        section.push_str(head);
                    }
                }
                let (key, value) = if line.starts_with('[') {
                    (section.clone(), None)
                } else if let Some((field, value)) = line.split_once('=') {
                    let prefix = if section.is_empty() {
                        String::new()
                    } else {
                        format!("{section}.")
                    };
                    (
                        format!("{prefix}{}", field.trim()),
                        Some(value.split('#').next().unwrap_or_default().trim()),
                    )
                } else {
                    continue;
                };
                let mut parts = key.split('.').map(|s| s.trim().trim_matches(['\'', '"']));
                if parts.next() != Some("mcp_servers") {
                    continue;
                }
                let Some(name) = parts.next().filter(|s| !s.is_empty()) else {
                    continue;
                };
                names.insert(name.to_owned());
                if parts.next() == Some("enabled")
                    && parts.next().is_none()
                    && value == Some("false")
                {
                    disabled.insert(name.to_owned());
                }
            }
        } else {
            let mut raw = String::new();
            file.take(4 * 1024 * 1024).read_to_string(&mut raw)?;
            let cfg: V = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
            claude_names(
                &cfg,
                (index == 0).then_some(bot.s("home")),
                &mut names,
                &mut disabled,
            );
        }
    }
    Ok((names, disabled))
}

// Claude project keys may spell a Windows home with either separator.
// Never probe a configured path or merge case-distinct Linux paths.
fn claude_home_key(value: &str) -> String {
    let unc = value.starts_with("//") || value.starts_with(r"\\");
    let drive = value
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
        && matches!(value.as_bytes().get(1..3), Some(b":/" | b":\\"));
    if !unc && !drive {
        return value.trim_end_matches('/').to_owned();
    }
    let path = value.replace('\\', "/");
    let parts = path
        .split('/')
        .filter(|v| !v.is_empty() && *v != ".")
        .collect::<Vec<_>>();
    if unc
        && parts.len() >= 2
        && (parts[0].eq_ignore_ascii_case("wsl.localhost") || parts[0].eq_ignore_ascii_case("wsl$"))
    {
        return format!("//wsl/{}/{}", parts[1].to_lowercase(), parts[2..].join("/"));
    }
    let prefix = if unc { "//" } else { "" };
    format!("{prefix}{}", parts.join("/").to_lowercase())
}

fn claude_names(config: &V, home: Option<&str>, names: &mut Names, disabled: &mut Names) {
    let servers = |block: &V, names: &mut Names| {
        if let Some(rows) = block["mcpServers"].as_object() {
            names.extend(rows.keys().cloned());
        }
    };
    servers(config, names);
    let Some(folder) = home.filter(|home| !home.is_empty()).map(claude_home_key) else {
        return;
    };
    for (key, project) in config["projects"].as_object().into_iter().flatten() {
        if claude_home_key(key) != folder {
            continue;
        }
        servers(project, names);
        for name in project["disabledMcpServers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(V::as_str)
        {
            disabled.insert(name.to_owned());
            names.insert(name.to_owned());
        }
    }
}

#[test]
fn claude_home_reservations_are_scoped() {
    let mut names = Names::new();
    let mut disabled = Names::new();
    let cfg = json!({"mcpServers":{"one":{},"live":{"disabled":true,"enabled":false}},
        "projects":{"c:/users/BOT/":{"disabledMcpServers":["one","two"]},
            "C:/Users/Bot":{"mcpServers":{"scoped":{}}},"C:/Users/other":{"disabledMcpServers":["live","other"]}}});
    claude_names(&cfg, Some(r"C:\Users\BOT"), &mut names, &mut disabled);
    assert_eq!(
        names,
        Names::from(["one", "two", "live", "scoped"].map(str::to_string))
    );
    assert_eq!(disabled, Names::from(["one", "two"].map(str::to_string)));
    assert_ne!(claude_home_key("/home/A"), claude_home_key("/home/a"));
    assert_ne!(
        claude_home_key(r"\\wsl$\Distro\A"),
        claude_home_key("//wsl.localhost/distro/a")
    );
    assert_eq!(
        claude_home_key(r"\\wsl$\Distro\A"),
        claude_home_key("//wsl.localhost/distro/A")
    );
}
