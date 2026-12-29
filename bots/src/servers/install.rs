//! Install into a versioned user directory through a trusted, direct hc route.
//! Plans do not upload files. The confirmed host, mode and contents must still match.
use super::*;
use sha2::{Digest, Sha256};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const FILES: &str = include_str!("../../runtime-files.txt");
const CHUNK: usize = 4 * 1024 * 1024;
const MAX: usize = 64 * 1024 * 1024;

fn remote(
    core: &str,
    win: bool,
    script: &str,
    vars: &[(&str, &str)],
    data: Option<&[u8]>,
) -> Result<String> {
    let mut c = Command::new("hc");
    c.args(["exec", "--on", core, "--timeout", "540"]);
    for (key, value) in vars {
        c.args(["--env", &format!("{key}={value}")]);
    }
    if data.is_some() {
        c.arg("-i");
    }
    c.arg("--");
    if win {
        c.args([
            "powershell.exe",
            "-NoLogo",
            "-NonInteractive",
            "-NoProfile",
            "-Command",
            script,
        ]);
    } else {
        c.args(["/bin/sh", "-c", script]);
    }
    let mut child = c
        .stdin(if data.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("hc exec を開始できません")?;
    let write = if let Some(bytes) = data {
        child.stdin.take().unwrap().write_all(bytes)
    } else {
        Ok(())
    };
    let out = child.wait_with_output()?;
    ensure!(
        out.status.success(),
        "接続先の準備に失敗しました。{}",
        cut(&String::from_utf8_lossy(&out.stderr), 600)
    );
    write?;
    Ok(String::from_utf8(out.stdout)?.trim().to_string())
}

fn platform_of(core: &str) -> Result<(&'static str, &'static str)> {
    let probe = remote(core, false, "uname -sm", &[], None);
    match probe.as_deref() {
        Ok("Linux x86_64") => Ok(("linux", "x86_64")),
        Ok("Linux aarch64") => Ok(("linux", "aarch64")),
        Ok(_) => bail!("自動導入は Windows と Linux に対応しています"),
        Err(_) => match remote(core, true, "$env:PROCESSOR_ARCHITECTURE", &[], None)?.as_str() {
            "AMD64" => Ok(("windows", "x86_64")),
            "ARM64" => Ok(("windows", "aarch64")),
            _ => bail!("接続先の CPU を確認できません"),
        },
    }
}

fn append_file(tar: &mut Vec<u8>, file: &Path, dest: &str, exec: bool) -> Result<String> {
    let meta = file
        .symlink_metadata()
        .with_context(|| format!("導入用ファイルが見つかりません　{dest}"))?;
    ensure!(
        meta.is_file() && meta.len() <= MAX as u64 && meta.len() as usize + tar.len() <= MAX,
        "導入用ファイルを確認してください　{dest}"
    );
    let data = fs::read(file)?;
    archive::append(tar, dest, exec, &data, b'0');
    Ok(format!("{:x}  {dest}\n", Sha256::digest(&data)))
}

fn package(db: &Store, machine: &V) -> Result<(V, Vec<u8>)> {
    let core = machine.field("id", 180)?;
    let (os, arch) = platform_of(core)?;
    let exe = if os == "windows" {
        "herdr-bots.exe"
    } else {
        "herdr-bots"
    };
    let local = executable()?;
    let target = format!("{os}-{arch}");
    let binary = if os == env::consts::OS && arch == env::consts::ARCH {
        local.clone()
    } else {
        db.root.join("targets").join(&target).join(exe)
    };
    let build = !binary.is_file();
    let deployed = local.parent().context("実行先")?.join("source");
    let src = if deployed.join("Cargo.toml").is_file() {
        deployed
    } else {
        PathBuf::from(BASE)
    };
    let mut tar = Vec::new();
    if !build {
        append_file(&mut tar, &binary, exe, true)?;
    }
    // The inventory is compiled in. Never enumerate a user's checkout, data,
    // configuration, .git directory, credential files, or project contents.
    let mut checks = String::new();
    for path in FILES.lines() {
        let asset = path.strip_prefix("mods/bots/");
        let template = path.strip_prefix("bots/templates/");
        let runtime = match (asset, template) {
            (Some("catalog.js" | "sidebar-options.json"), _) => None,
            (Some(rel), _) => Some((assets(false).join(rel), rel.to_owned())),
            (_, Some(rel)) => Some((assets(true).join(rel), format!("templates/{rel}"))),
            _ if path == "LICENSE" => Some((
                if assets(false).join("LICENSE").is_file() {
                    assets(false).join("LICENSE")
                } else {
                    src.join(path)
                },
                path.into(),
            )),
            _ => None,
        };
        if let Some((from, to)) = runtime {
            checks.push_str(&append_file(&mut tar, &from, &to, false)?);
            if build && (template.is_some() || asset == Some("faces/A1.webp")) {
                append_file(&mut tar, &from, &format!("source/{path}"), false)?;
            }
        } else if build {
            append_file(&mut tar, &src.join(path), &format!("source/{path}"), false)?;
        }
    }
    archive::append(&mut tar, "runtime.sha256", false, checks.as_bytes(), b'0');
    tar.resize(tar.len() + 1024, 0);
    let sha = format!("{:x}", Sha256::digest(&tar));
    Ok((
        json!({"core":core,"machine":machine["name"],"target":target,"version":VERSION,
        "sha256":sha,"bytes":tar.len(),"build":build}),
        tar,
    ))
}

pub(super) fn plan(db: &Store, p: &V) -> Result<V> {
    let machine = select_machine(db, p)?;
    let (plan, _) = package(db, &machine)?;
    Ok(plan)
}

fn transfer(plan: &V, tar: &[u8]) -> Result<String> {
    let win = plan.s("target").starts_with("windows-");
    let script = if win {
        include_str!("install.ps1")
    } else {
        include_str!("install.sh")
    };
    let stage = uid();
    let run = |step: &str, data: Option<&[u8]>| {
        remote(
            plan.s("core"),
            win,
            script,
            &[
                ("POD_STAGE", &stage),
                ("POD_VERSION", VERSION),
                ("POD_SHA", plan.s("sha256")),
                ("POD_BUILD", if plan.yes("build") { "1" } else { "0" }),
                ("POD_STEP", step),
            ],
            data,
        )
    };
    let result = (|| {
        let status = run("start", None)?;
        if status == "ready" {
            for part in tar.chunks(CHUNK) {
                run("chunk", Some(part))?;
            }
            return run("finish", None);
        }
        ensure!(
            status.starts_with("reuse "),
            "導入先の応答を確認してください"
        );
        Ok(status[6..].to_string())
    })();
    if result.is_err() {
        let _ = run("cancel", None);
    }
    result
}

pub(super) fn apply(db: &Store, p: &V) -> Result<V> {
    ensure!(p["confirm"] == true, "接続先への導入には確認が必要です");
    let plan = &p["plan"];
    let machine = select_machine(db, &json!({"machine":plan["machine"],"core":plan["core"]}))?;
    let (current, tar) = package(db, &machine)?;
    ensure!(
        &current == plan,
        "導入するファイルか接続先が変わりました。もう一度確認してください"
    );
    let cli = transfer(&current, &tar)?;
    register(
        db,
        &json!({"machine":current["machine"],"core":current["core"],"name":p["name"],
        "environmentId":p["environmentId"],"cli":cli}),
    )
}

#[test]
fn peer_hosts_install_inventory() {
    let mut seen = std::collections::HashSet::new();
    for name in FILES.lines() {
        assert!(
            name.split('/')
                .all(|p| !p.is_empty() && !p.starts_with('.'))
        );
        assert!(seen.insert(name));
        assert!(Path::new(BASE).join(name).is_file(), "{name}");
        assert!(!name.ends_with("config.js") && !name.ends_with("hosts.js"));
    }
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        "bots/src/servers/install.rs",
        "bots/src/servers/install.ps1",
        "bots/src/servers/install.sh",
        "mods/bots/faces/A1.webp",
        "bots/templates/packages.json",
    ] {
        assert!(seen.contains(name));
    }
}
