use super::*;
use std::io::Read;

pub(crate) fn valid_login(s: &str) -> bool {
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

// An offline status hint only. Never use the cache to authorize a write.
// Drain both streams, discard credentials immediately and expose no diagnostics.
pub(crate) fn local_status() -> Option<&'static str> {
    type Sample = (Instant, PathBuf, Option<&'static str>);
    static LAST: std::sync::Mutex<Option<Sample>> = std::sync::Mutex::new(None);
    let Some(path) = binary() else { return Some("missing") };
    let mut cache = LAST.lock().ok()?;
    if let Some((start, exe, status)) = cache.as_ref()
        && start.elapsed() < Duration::from_secs(15) && *exe == path {
        return *status;
    }
    let at = Instant::now();
    let result = probe(&path, "token");
    *cache = Some((at, path, result));
    result
}

fn probe(path: &Path, action: &str) -> Option<&'static str> {
    let mut cmd = Command::new(path);
    cmd.args(["auth",action,"--hostname","github.com"]).stdin(Stdio::null())
        .stdout(Stdio::piped()).stderr(Stdio::piped())
        .env_remove("GH_DEBUG").env("GH_PROMPT_DISABLED","1").env("GH_NO_UPDATE_NOTIFIER","1");
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let mut err = child.stderr.take()?;
    let (tx,rx)=std::sync::mpsc::channel();
    let tx_err=tx.clone();
    thread::spawn(move || { let _=tx.send(read_probe(&mut out, false)); });
    thread::spawn(move || { let _=tx_err.send(read_probe(&mut err, true)); });
    let start = Instant::now();
    let limit=Duration::from_secs(5);
    let status=loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < limit => thread::sleep(Duration::from_millis(15)),
            _ => {let _=child.kill(); let _=child.wait(); return None}
        }
    };
    let mut out=false;
    let mut old=false;
    let mut expired=false;
    for _ in 0..2 {
        let (token, legacy, signed_out)=rx.recv_timeout(limit.saturating_sub(start.elapsed())).ok()??;
        out |= token;
        old |= legacy;
        expired |= signed_out;
    }
    if status.success() { Some(if action=="status" || out {"signed-in"} else {"signed-out"}) }
    else if old && action=="token" { probe(path, "status") }
    else if expired || status.code()==Some(4) { Some("signed-out") }
    else { None }
}

fn read_probe(stream:&mut impl Read, stderr:bool)->Option<(bool,bool,bool)> {
    let mut bytes=Vec::new();
    stream.take(8192).read_to_end(&mut bytes).ok()?;
    let s=String::from_utf8_lossy(&bytes);
    let old=s.contains("unknown command \"token\" for \"gh auth\"");
    let expired=stderr && ["no oauth token","not logged in","has expired"].iter().any(|p|s.to_ascii_lowercase().contains(p));
    Some((!stderr && !s.trim().is_empty(),old,expired))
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

// Only an explicit rejection is safe to replay with gh. A timeout or a
// server-side error can also mean that the comment has already been posted.
#[derive(Debug)]
pub(super) struct RateLimit(pub u64);
impl std::fmt::Display for RateLimit {
    fn fmt(&self, f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        f.write_str("GitHub の利用上限に達しました。時間をおいてから再試行してください")
    }
}
impl std::error::Error for RateLimit {}

#[derive(Debug)]
pub(super) struct RepositoryUnavailable(pub &'static str);
impl std::fmt::Display for RepositoryUnavailable {
    fn fmt(&self, f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        f.write_str(match self.0 {
            "ip_blocked"=>"組織の IP 許可リストで接続が拒否されました",
            "forbidden"=>"GitHub のアクセス権を確認してください",
            _=>"GitHub に対象がないか、閲覧できません",
        })
    }
}
impl std::error::Error for RepositoryUnavailable {}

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
        if data["status"]==429 || data["status"]=="429" {
            // Without a parseable delay, leave the attempt for manual review.
            let wait=data["retry_after"].as_u64().or_else(||data.s("retry_after").parse().ok()).unwrap_or(u64::MAX);
            return Err(RateLimit(wait).into());
        }
        if post.is_none() && path.starts_with("repos/") && path.split('/').count()==3 {
            let message=data.s("message").to_ascii_lowercase();
            if data["status"]==403 || data["status"]=="403" {
                if message.contains("ip allow list") || message.contains("ip allowlist") {
                    return Err(RepositoryUnavailable("ip_blocked").into());
                }
                if !message.contains("rate limit") {return Err(RepositoryUnavailable("forbidden").into());}
            }
            if data["status"]==404 || data["status"]=="404" {
                return Err(RepositoryUnavailable("not_visible").into());
            }
        }
        match data.s("status") {
            "403" => bail!("GitHub の権限か利用上限を確認してください"),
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
