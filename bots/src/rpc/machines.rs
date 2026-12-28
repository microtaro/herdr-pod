//! Only desktop connections may use hc to reach another configured machine.
//! Keep payloads off argv and both runtime credentials on their own machine.
use super::*;

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

pub(super) fn dispatch(job: Job, active: Arc<AtomicUsize>) -> Result<()> {
    // A slow machine must not occupy any of the local SQLite worker pool.
    if ACTIVE.fetch_add(1, Ordering::Relaxed) >= 24 {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
        job.out.send(packet(
            job.id,
            Err(anyhow!("別ホストへの処理が混み合っています")),
        ))?;
        return Ok(());
    }
    active.fetch_add(1, Ordering::Relaxed);
    thread::spawn(move || {
        let result = forward(&job.params);
        let _ = job.out.send(packet(job.id, result));
        active.fetch_sub(1, Ordering::Relaxed);
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    });
    Ok(())
}

fn forward(p: &V) -> Result<V> {
    let machine = p.field("machine", 128)?;
    let exe = p.field("cli", 2048)?;
    ensure!(
        machine
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && !machine.starts_with('-'),
        "hc のマシン名を確認してください"
    );
    ensure!(
        exe == "herdr-bots"
            || exe == "herdr-bots.exe"
            || (exe.starts_with('/') && exe.ends_with("/herdr-bots"))
            || (exe.as_bytes().get(1..3) == Some(b":\\") && exe.ends_with("\\herdr-bots.exe")),
        "実行先の herdr-bots を指定してください"
    );
    let mut child = Command::new("hc")
        .args([
            "exec",
            "--on",
            machine,
            "-i",
            "--timeout",
            "120",
            exe,
            "machine-request",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("hc exec を開始できません")?;
    let write = serde_json::to_writer(child.stdin.take().unwrap(), &p["request"]);
    let out = child.wait_with_output()?;
    if !out.status.success() {
        // machine-request reports a rejected request on stdout and exits 1.
        // Keep that distinct from hc failing to reach the machine.
        if let Ok(body) = serde_json::from_slice::<V>(&out.stdout)
            && let Some(message) = body["error"].as_str()
        {
            bail!("{}", cut(message, 1200))
        }
        bail!(
            "{} に接続できません。{}",
            machine,
            cut(&String::from_utf8_lossy(&out.stderr), 400)
        )
    }
    write?;
    let mut body: V = serde_json::from_slice(&out.stdout).context("別ホストの応答を読めません")?;
    if let Some(message) = body["error"].as_str() {
        bail!("{message}")
    }
    ensure!(body.get("result").is_some(), "別ホストからの応答が不正です");
    Ok(body["result"].take())
}

pub(crate) fn receive(db: &Store) -> Result<V> {
    let mut frame: V = serde_json::from_reader(io::stdin().take(LIMIT as u64 + 1))?;
    let method = frame.field("method", 160)?;
    ensure!(method != "machine.call", "再転送はできません");
    if method == "machine.watch" {
        let since = frame["params"].s("since");
        let dir = db.root.join("updates");
        let mut watch = changes::Watch::new(&dir);
        let started = Instant::now();
        loop {
            let revision = store::changes::Changes::read(&dir).revision();
            if frame["params"]["since"].is_null()
                || revision != since
                || started.elapsed() >= Duration::from_secs(5)
            {
                return Ok(json!({"result":revision}));
            }
            watch.wait();
        }
    }
    // Use the same owner checks, recovery and response shaping as the local UI.
    let info = start(db)?;
    let mut socket = TcpStream::connect((LOOPBACK, u16::try_from(info.n("port"))?))?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(15)))?;
    let mut input = BufReader::new(socket.try_clone()?);
    let mut line = String::new();
    (&mut input).take(128).read_line(&mut line)?;
    ensure!(line.trim_end() == info.s("identity"), "接続先が違います");
    writeln!(socket, "{}", info.s("token"))?;
    line.clear();
    (&mut input).take(4096).read_line(&mut line)?;
    let hello: V = serde_json::from_str(&line)?;
    ensure!(
        hello.yes("ready") && hello["pid"] == info["pid"],
        "接続に失敗しました"
    );
    frame["id"] = json!(1);
    frame["stream"] = json!(false);
    writeln!(socket, "{frame}")?;
    loop {
        line.clear();
        ensure!(
            (&mut input).take(LIMIT as u64 + 1).read_line(&mut line)? > 0,
            "応答前に切断されました"
        );
        let v: V = serde_json::from_str(&line)?;
        if v["id"] == 1 {
            return Ok(v);
        }
        if v.s("event") == "ping" {
            writeln!(socket, "pong")?;
        }
    }
}
