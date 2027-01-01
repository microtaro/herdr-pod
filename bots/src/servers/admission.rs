// hc owns SSH credentials and the connection. Only ever pass it a single
// destination argument, never a pasted command line or an arbitrary --via.
use super::*;
use std::io::Read;
use std::net::Ipv6Addr;

fn ssh_word(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn port(s: &str) -> Result<u16> {
    ensure!(
        s.bytes().all(|b| b.is_ascii_digit()),
        "SSH のポートを確認してください"
    );
    s.parse::<u16>()
        .ok()
        .filter(|n| *n > 0)
        .context("SSH のポートは 1〜65535 です")
}

pub(super) fn ssh(input: &str) -> Result<String> {
    ensure!(
        !input.contains(char::is_control),
        "SSH の接続先を1行で指定してください"
    );
    let mut words = input.split_whitespace().peekable();
    let mut user = None;
    let mut number = None;
    if words.peek() == Some(&"ssh") && input.contains(' ') {
        words.next();
        while let Some(flag) = words.next_if(|w| w.starts_with('-')) {
            let value = if flag.len() == 2 {
                words.next().context("SSH の引数が足りません")?
            } else {
                flag.get(2..).context("SSH の引数を確認してください")?
            };
            match flag.get(..2) {
                Some("-p") if number.is_none() => number = Some(port(value)?),
                Some("-l") if user.is_none() => user = Some(value),
                _ => bail!("SSH の鍵や中継先は SSH 設定に保存し、Host の別名を指定してください"),
            }
        }
    }
    let address = words.next().context("SSH のホスト名を指定してください")?;
    ensure!(words.next().is_none(), "SSH の接続先を1件指定してください");
    let uri = address.starts_with("ssh://");
    let mut host = address.strip_prefix("ssh://").unwrap_or(address);
    if let Some((login, rest)) = host.split_once('@') {
        ensure!(user.is_none(), "SSH のユーザーが重複しています");
        user = Some(login);
        host = rest;
    }
    ensure!(
        user.is_none_or(ssh_word),
        "SSH のユーザーを確認してください"
    );
    let literal = host.starts_with('[');
    if literal {
        let (ip, suffix) = host
            .split_once(']')
            .context("IPv6 の形式を確認してください")?;
        ip[1..]
            .parse::<Ipv6Addr>()
            .context("IPv6 の形式を確認してください")?;
        ensure!(
            suffix.is_empty() || suffix.strip_prefix(':').is_some_and(|v| port(v).is_ok()),
            "IPv6 の形式を確認してください"
        );
    } else if !uri && host.parse::<Ipv6Addr>().is_ok() && number.is_none() {
        return Ok(format!(
            "{}{host}",
            user.map_or_else(String::new, |s| format!("{s}@"))
        ));
    }
    if !literal || !host.ends_with(']') {
        if let Some((server, n)) = host.rsplit_once(':') {
            ensure!(number.is_none(), "SSH のポートが重複しています");
            number = Some(port(n)?);
            host = server;
        }
    }
    ensure!(
        literal || ssh_word(host),
        "SSH のホスト名か設定の別名を指定してください"
    );
    let login = user.map_or_else(String::new, |s| format!("{s}@"));
    let prefix = if uri || literal { "ssh://" } else { "" };
    let suffix = number.map_or_else(String::new, |n| format!(":{n}"));
    let target = format!("{prefix}{login}{host}{suffix}");
    text(&target, 255)?;
    Ok(target)
}

fn aliases(input: &str) -> Vec<String> {
    let mut found = std::collections::BTreeMap::new();
    for line in input.lines() {
        let mut words = line
            .split('#')
            .next()
            .unwrap_or_default()
            .split(|c: char| c.is_whitespace() || c == '=')
            .filter(|s| !s.is_empty());
        if words.next().is_some_and(|s| s.eq_ignore_ascii_case("host")) {
            for word in words.filter(|w| w.len() <= 255 && ssh_word(w)) {
                found
                    .entry(word.to_ascii_lowercase())
                    .or_insert_with(|| word.to_owned());
            }
        }
    }
    found.into_values().take(1000).collect()
}

pub(super) fn ssh_aliases() -> Result<V> {
    // An explicit action reads literal Host names only. Do not run SSH,
    // follow Include, expand Match exec, or disclose key paths to the mod.
    let path = platform::home()?.join(".ssh/config");
    let file = platform::read_regular(&path, false).context("SSH 設定を読み取れません")?;
    ensure!(
        file.metadata()?.len() <= 1_048_576,
        "SSH 設定が大きすぎます"
    );
    let mut config = String::new();
    file.take(1_048_577).read_to_string(&mut config)?;
    ensure!(config.len() <= 1_048_576, "SSH 設定が変更されました");
    Ok(json!({"aliases":aliases(&config),"revision":store::hash(&config)}))
}

fn verify_alias(config: &V, name: &str, revision: &V) -> Result<()> {
    ensure!(
        revision.is_string()
            && config["revision"] == *revision
            && config["aliases"]
                .as_array()
                .is_some_and(|list| list.iter().any(|a| a == name)),
        "SSH 設定が変更されました。候補を読み直してください"
    );
    Ok(())
}

pub(super) fn confirm_alias(p: &V) -> Result<()> {
    verify_alias(
        &ssh_aliases()?,
        p.field("target", 255)?,
        &p["aliasRevision"],
    )
}

// One explicit selection at a time. hc may already know this alias. Importing
// it does not authorize Pod to run operations on it or install anything.
pub(super) fn import_alias(db: &Store, p: &V) -> Result<V> {
    ensure!(
        p["confirm"] == true,
        "SSH 設定から登録する接続先を確認してください"
    );
    let target = p.field("target", 255)?;
    let machine = target.to_ascii_lowercase();
    ensure!(valid_name(&machine), "{NAME_HELP}");
    let _guard = runtime::lock(db, "server-list")?;
    let list = catalog()?;
    confirm_alias(p)?;
    if list
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["name"] == machine)
    {
        return Ok(json!({"added":false,"machine":machine}));
    }
    let result = add(&json!({"kind":"ssh","machine":machine,"target":target}))?;
    ensure!(
        result["name"] == machine,
        "hc の登録結果を確認できません。候補を読み直してください"
    );
    Ok(json!({"added":true,"machine":machine}))
}

fn distributions(bytes: &[u8]) -> Result<Vec<V>> {
    let raw = if bytes.contains(&0) {
        ensure!(bytes.len().is_multiple_of(2), "WSL 一覧を読み取れません");
        let wide: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|s| u16::from_le_bytes([s[0], s[1]]))
            .collect();
        String::from_utf16(&wide)?
    } else {
        std::str::from_utf8(bytes)?.to_owned()
    };
    let mut rows = vec![];
    for line in raw.trim_start_matches('\u{feff}').lines() {
        let mut fields = line.trim().trim_start_matches('*').split_whitespace();
        let Some(name) = fields.next().filter(|s| distribution_name(s)) else {
            continue;
        };
        let Some(version @ ("1" | "2")) = fields.next_back() else {
            continue;
        };
        let state = fields.collect::<Vec<_>>().join(" ");
        rows.push(json!({"name":name,"version":version,"running":state.eq_ignore_ascii_case("running") || state=="実行中"}));
    }
    ensure!(!rows.is_empty(), "WSL の登録一覧を確認できません");
    Ok(rows)
}

pub(crate) fn list_wsl() -> Result<Vec<V>> {
    ensure!(cfg!(windows), "Windows の hc から操作してください");
    let out = Command::new("wsl.exe")
        .args(["--list", "--verbose"])
        .stdin(Stdio::null())
        .output()?;
    ensure!(out.status.success(), "WSL の登録一覧を確認できません");
    distributions(&out.stdout)
}

pub(super) fn wsl_target(via: &str) -> Option<&str> {
    via.strip_prefix("wsl.exe -d ")?
        .strip_suffix(" -e sh -c")
        .filter(|s| distribution_name(s))
}

pub(super) fn admit(rows: &[V], machines: &V, target: &str, start: bool) -> Result<()> {
    let entry = rows
        .iter()
        .find(|r| r.s("name").eq_ignore_ascii_case(target))
        .context("WSL に登録されていない名前です")?;
    ensure!(entry["version"] == "2", "WSL 2 を指定してください");
    ensure!(
        !machines
            .as_array()
            .into_iter()
            .flatten()
            .any(|m| m.s("distro").eq_ignore_ascii_case(target)),
        "この WSL は hc に登録済みです。「登録済みの hc」から選んでください"
    );
    ensure!(
        entry.yes("running") || start,
        "停止中か状態不明です。起動を許可してから接続してください"
    );
    Ok(())
}

#[test]
fn destinations() -> Result<()> {
    for (raw, expected) in [
        ("ssh -p 65535 -l dev box", "dev@box:65535"),
        ("ssh -p22 user@box", "user@box:22"),
        ("ssh://a@[::1]:22", "ssh://a@[::1]:22"),
        ("box", "box"),
        ("user@fe80::1", "user@fe80::1"),
    ] {
        assert_eq!(ssh(raw)?, expected);
    }
    for bad in [
        "-oProxyCommand=anything",
        "ssh -p0 box",
        "box:65536",
        "foo:",
        "ssh box whoami",
        "a@@b",
        "user@-bad",
        "ssh -l a b@box",
        "ssh -p4 box:5",
        "x\ny",
        "[bad]:4",
        "[::1]:2:4",
        "[::1]:bad:4",
        "x;rm",
    ] {
        assert!(ssh(bad).is_err(), "{bad}");
    }
    assert_eq!(
        aliases("Host Box dev *.org !hidden\n User dev\nHost=box\nMatch exec private\n"),
        ["Box", "dev"]
    );
    let config = json!({"aliases":["dev"],"revision":"current"});
    verify_alias(&config, "dev", &json!("current"))?;
    assert!(verify_alias(&config, "dev", &json!("old")).is_err());
    assert!(verify_alias(&config, "deleted", &json!("current")).is_err());
    let wide: Vec<_> =
        " NAME STATE VERSION\r\n * Ubuntu Running 2\r\n Old Stopped 1\r\n Dev Stopped 2\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
    let rows = distributions(&wide)?;
    admit(&rows, &json!([]), "ubuntu", false)?;
    admit(&rows, &json!([]), "dev", true)?;
    for (target, start) in [("Old", true), ("dev", false), ("missing", true)] {
        assert!(admit(&rows, &json!([]), target, start).is_err());
    }
    assert!(admit(&rows, &json!([{"distro":"Ubuntu"}]), "ubuntu", true).is_err());
    assert!(wsl_target("wsl.exe -d Ubuntu -e sh -c -private").is_none());
    Ok(())
}
