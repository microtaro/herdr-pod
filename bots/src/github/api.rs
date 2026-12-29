use super::*;
use std::io::Read;

pub(super) fn valid_login(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(super) fn repository(s: &str) -> Result<&str> {
    let (owner, name) = s.split_once('/').context("owner/repo を指定してください")?;
    ensure!(
        valid_login(owner)
            && (1..=100).contains(&name.len())
            && !matches!(name, "." | "..")
            && name
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x)),
        "リポジトリ名が不正です"
    );
    Ok(s)
}

pub(super) fn id(v: &V) -> Result<String> {
    Ok(v["id"]
        .as_u64()
        .filter(|i| *i > 0)
        .context("GitHub の番号を確認できません")?
        .to_string())
}

fn binary() -> Option<PathBuf> {
    platform::program("gh").filter(|p| {
        p.is_absolute()
            && (!cfg!(windows) || p.extension().is_some_and(|s| s.eq_ignore_ascii_case("exe")))
    })
}

#[derive(Debug)]
pub(super) struct SignedOut;
impl std::fmt::Display for SignedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("実行先で gh auth login を確認してください")
    }
}
impl std::error::Error for SignedOut {}

// GraphQL queries and comments use JSON on stdin. No shell, token export,
// command-line comment bodies, or propagation of gh's diagnostic output.
pub(super) fn request(path: &str, post: Option<&V>) -> Result<V> {
    let mut cmd = Command::new(binary().context("GitHub CLI (gh) が見つかりません")?);
    cmd.args([
        "api",
        "--hostname",
        "github.com",
        "--method",
        if post.is_some() { "POST" } else { "GET" },
        path,
    ])
    .env("GH_PROMPT_DISABLED", "1")
    .env("GH_NO_UPDATE_NOTIFIER", "1")
    .env("GH_PAGER", "")
    .env_remove("GH_DEBUG")
    .env_remove("GH_FORCE_TTY")
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .stdin(Stdio::null());
    if post.is_some() {
        cmd.args(["--input", "-"]).stdin(Stdio::piped());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.spawn().context("gh を起動できません")?;
    let read = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        read.take(16 * 1024 * 1024 + 1).read_to_end(&mut buf)?;
        Ok::<_, io::Error>(buf)
    });
    let writer = post.map(|s| {
        let input = child.stdin.take().unwrap();
        let body = s.clone();
        thread::spawn(move || serde_json::to_writer(input, &body))
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() >= Duration::from_secs(25) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("GitHub が時間内に応答しませんでした")
        }
        thread::sleep(Duration::from_millis(15));
    };
    let bytes = reader
        .join()
        .map_err(|_| anyhow!("gh の応答を読めません"))??;
    ensure!(
        bytes.len() <= 16 * 1024 * 1024,
        "GitHub の応答が大きすぎます"
    );
    if let Some(writer) = writer {
        writer.join().map_err(|_| anyhow!("投稿に失敗しました"))??;
    }
    let data = serde_json::from_slice::<V>(&bytes).unwrap_or_default();
    // gh exit 4 requires authentication. Timeouts, quota and network
    // errors cannot tell us whether the account is signed in.
    if status.code() == Some(4)
        || (!status.success() && (data.s("status") == "401" || data["status"] == 401))
    {
        return Err(SignedOut.into());
    }
    if path == "graphql"
        && let Some(errors) = data["errors"].as_array()
        && !errors.is_empty()
    {
        if errors
            .iter()
            .any(|error| error["type"] == "INSUFFICIENT_SCOPES")
        {
            bail!("GitHub Projects の閲覧には gh の read:project 権限が必要です")
        }
        bail!("GitHub Projects の所有者、番号と閲覧権限を確認してください")
    }
    if !status.success() {
        match data.s("status") {
            "403" | "429" => bail!("GitHub の権限か利用上限を確認してください"),
            "404" => bail!("GitHub に対象がないか、閲覧できません"),
            _ => bail!(
                "GitHub に接続できません。実行先の gh auth status とアクセス権を確認してください"
            ),
        }
    }
    ensure!(
        data.is_object() || data.is_array(),
        "GitHub の応答を確認できません"
    );
    Ok(data)
}

pub(super) fn get(path: &str) -> Result<V> {
    request(path, None)
}

pub(super) fn pages(
    path: &str,
    field: Option<&str>,
    mut process: impl FnMut(&V) -> Result<()>,
) -> Result<()> {
    let delimiter = if path.contains('?') { '&' } else { '?' };
    for page in 1..=100 {
        let data = get(&format!("{path}{delimiter}per_page=100&page={page}"))?;
        let rows = field
            .map_or(&data, |key| &data[key])
            .as_array()
            .context("GitHub の一覧を確認できません")?;
        for row in rows {
            process(row)?
        }
        if rows.len() < 100 {
            return Ok(());
        }
    }
    bail!("対象が多すぎるため同期位置を維持しました")
}

pub(super) fn user(login: Option<&str>) -> Result<V> {
    let who = if let Some(s) = login {
        ensure!(valid_login(s), "GitHub のユーザー名を指定してください");
        let data = get(&format!("users/{s}"))?;
        ensure!(
            s.eq_ignore_ascii_case(data.s("login")),
            "ユーザーが一致しません"
        );
        data
    } else {
        get("user")?
    };
    ensure!(
        valid_login(who.s("login")) && who["type"] == "User",
        "GitHub の個人アカウントを選んでください"
    );
    Ok(json!({"login":who["login"],"userId":id(&who)?}))
}

pub(super) fn signed_in() -> Result<(&'static str, V)> {
    if binary().is_none() {
        return Ok(("missing", V::Null));
    }
    match user(None) {
        Ok(u) => Ok(("signed-in", u)),
        Err(e) if e.is::<SignedOut>() => Ok(("signed-out", V::Null)),
        Err(e) => Err(e),
    }
}

pub(super) fn check_repo(route: &V) -> Result<String> {
    let name = repository(route.s("repo"))?;
    let path = format!("repos/{name}");
    let value = get(&path)?;
    ensure!(
        id(&value)? == route.s("repo_id") && value.s("full_name").eq_ignore_ascii_case(name),
        "接続時とリポジトリが異なります。設定を見直してください"
    );
    Ok(path)
}
