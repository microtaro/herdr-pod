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
    append_payload(&mut tar, &src, build)?;
    tar.resize(tar.len() + 1024, 0);
    let sha = format!("{:x}", Sha256::digest(&tar));
    Ok((
        json!({"core":core,"machine":machine["name"],"target":target,"version":VERSION,
        "sha256":sha,"bytes":tar.len(),"build":build}),
        tar,
    ))
}

fn append_payload(tar: &mut Vec<u8>, src: &Path, build: bool) -> Result<()> {
    // Include only the reviewed inventory. The target never receives host configuration.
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
            checks.push_str(&append_file(tar, &from, &to, false)?);
            if build && (template.is_some() || asset == Some("faces/A1.webp")) {
                append_file(tar, &from, &format!("source/{path}"), false)?;
            }
        } else if build {
            append_file(tar, &src.join(path), &format!("source/{path}"), false)?;
        }
    }
    archive::append(tar, "runtime.sha256", false, checks.as_bytes(), b'0');
    Ok(())
}

pub(super) fn plan(db: &Store, p: &V) -> Result<V> {
    check_previous(db,p)?;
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
    let mut args=json!({"machine":current["machine"],"core":current["core"],"name":p["name"],
        "remoteRoot":p["remoteRoot"],"environmentId":p["environmentId"],"expectedEnvironment":p["expectedEnvironment"],"expectedRoot":p["expectedRoot"]});
    if let Some(expected)=p.get("expectedServer"){args["expectedServer"]=expected.clone();}
    check_previous(db,&args)?;
    let cli = transfer(&current, &tar)?;
    args["cli"]=json!(cli);
    register(db,&args)
}

#[test]
fn peer_hosts_install_inventory() -> Result<()> {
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
        "bots/src/rooms/history.rs",
        "bots/src/rooms/write_answers.rs",
        "bots/src/rpc/machines/bridge.rs",
        "bots/src/tests/group_edit.rs",
        "bots/v65.sql",
        "bots/v66.sql",
        "bots/v67.sql",
        "bots/src/worker_cli.rs",
        "bots/src/guides.rs",
        "bots/src/guides/install/releases.txt",
        "bots/skills/pod-cli/SKILL.md",
        "bots/skills/orchestration/SKILL.md",
        "bots/skills/pod-chat-visuals/SKILL.md",
        "bots/src/tests/worker_control.rs",
        "mods/bots/faces/A1.webp",
        "bots/templates/packages.json",
    ] {
        assert!(seen.contains(name));
    }

    let src = Path::new(BASE);
    let mut tar = Vec::new();
    append_payload(&mut tar, src, true)?;
    let staging = env::temp_dir().join(format!("pod-install-inventory-{}", uid()));
    let mut entries = tar.as_slice();
    let mut long_path = None;
    while !entries.is_empty() {
        let header = &entries[..512];
        let end = header[..100].iter().position(|c| *c == 0).unwrap_or(100);
        let path = std::str::from_utf8(&header[..end])?;
        let octal = std::str::from_utf8(&header[124..136])?.trim_matches(['\0', ' ']);
        let size = usize::from_str_radix(octal, 8)?;
        let data = &entries[512..512 + size];
        if header[156] == b'x' {
            long_path = std::str::from_utf8(data)?.split_once(" path=")
                .map(|(_, name)| name.trim_end_matches('\n'));
        } else if let Some(path) = Some(long_path.take().unwrap_or(path)).filter(|p| p.starts_with("source/")) {
            let file = staging.join(path);
            fs::create_dir_all(file.parent().context("隔離先がありません")?)?;
            fs::write(file, data)?;
        }
        entries = &entries[512 + size.next_multiple_of(512)..];
    }
    // Require every Rust source and top-level SQL migration in the checkout,
    // independently of the list that produced the staging archive.
    let mut folders = vec![src.join("bots/src")];
    let mut required = vec![src.join("Cargo.toml"), src.join("Cargo.lock")];
    for entry in fs::read_dir(src.join("bots"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "sql") { required.push(path); }
    }
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() { folders.push(path); }
            else if path.extension().is_some_and(|ext| ext == "rs") { required.push(path); }
        }
    }
    for path in required {
        let copied = staging.join("source").join(path.strip_prefix(src)?);
        assert_eq!(fs::read(&copied).with_context(|| copied.display().to_string())?, fs::read(path)?);
    }
    fs::remove_dir_all(staging)?;
    Ok(())
}
