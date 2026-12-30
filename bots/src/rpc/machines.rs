//! Only desktop connections may use hc to reach another configured machine.
//! Keep payloads off argv and both runtime credentials on their own machine.
use super::*;
mod bridge;
pub(super) use bridge::accept;
pub(crate) use bridge::link;

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

// A sidebar, a conversation and a settings window often watch the same revision.
// Share only a concurrent wait. Reads and mutations always make their own calls.
type Listeners = std::collections::HashMap<String, Vec<(u64, Out)>>;
static WATCHES: std::sync::LazyLock<Mutex<Listeners>> = std::sync::LazyLock::new(Mutex::default);
fn join_watch(key: &str, job: &Job) -> Result<bool> {
    let mut waiting = WATCHES.lock().unwrap();
    if let Some(others) = waiting.get_mut(key) {
        if others.len() >= 128 {
            job.out
                .send(packet(job.id, Err(anyhow!("別ホストの監視数が多すぎます"))))?;
        } else {
            others.push((job.id, job.out.clone()));
        }
        return Ok(true);
    }
    waiting.insert(key.into(), Vec::new());
    Ok(false)
}
fn finish_watch(key: Option<&str>, result: &Result<V>) {
    let Some(key) = key else { return };
    let waiting = WATCHES.lock().unwrap().remove(key).unwrap_or_default();
    for (id, out) in waiting {
        let _ = out.send(packet(
            id,
            result.as_ref().cloned().map_err(|e| anyhow!("{e:#}")),
        ));
    }
}

pub(super) fn dispatch(
    mut job: Job,
    active: Arc<AtomicUsize>,
    routes: Arc<Mutex<Store>>,
) -> Result<()> {
    let key = (job.params["request"]["method"] == "machine.watch")
        .then(|| store::hash(&job.params.to_string()));
    if let Some(key) = &key
        && join_watch(key, &job)?
    {
        return Ok(());
    }
    // A slow machine must not occupy any of the local SQLite worker pool.
    if ACTIVE.fetch_add(1, Ordering::Relaxed) >= 24 {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
        let result = Err(anyhow!("別ホストへの処理が混み合っています"));
        finish_watch(key.as_deref(), &result);
        job.out.send(packet(job.id, result))?;
        return Ok(());
    }
    active.fetch_add(1, Ordering::Relaxed);
    thread::spawn(move || {
        let result = (|| {
            // Route by the core id recorded during pairing, never an id supplied by a client.
            job.params["core"] = V::Null;
            if let Some(id) = job.params["request"]["destination"].as_str() {
                let db = routes
                    .lock()
                    .map_err(|_| anyhow!("サーバーの登録を確認できません"))?;
                let core = servers::verify_route(&db, id, &job.params)?;
                job.params["core"] = json!(core);
            }
            forward(&job.params)
        })();
        finish_watch(key.as_deref(), &result);
        let _ = job.out.send(packet(job.id, result));
        active.fetch_sub(1, Ordering::Relaxed);
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    });
    Ok(())
}

pub(crate) fn validate(p: &V) -> Result<()> {
    let machine = p.field("machine", 128)?;
    let exe = p.field("cli", 2048)?;
    ensure!(
        servers::valid_name(machine),
        "hc のマシン名を確認してください"
    );
    ensure!(
        exe == "herdr-bots"
            || exe == "herdr-bots.exe"
            || (exe.starts_with('/') && exe.ends_with("/herdr-bots"))
            || (exe.as_bytes().get(1..3) == Some(b":\\") && exe.ends_with("\\herdr-bots.exe")),
        "実行先の herdr-bots を指定してください"
    );
    ensure!(
        !exe.contains(char::is_control),
        "実行先のパスを確認してください"
    );
    Ok(())
}

pub(crate) fn forward(p: &V) -> Result<V> {
    validate(p)?;
    if cfg!(windows)
        && let Some(result) = bridge::try_call(p)
    {
        return result;
    }
    let machine = p.s("machine");
    let exe = p.s("cli");
    let mut child = Command::new("hc")
        .args([
            "exec",
            "--on",
            p["core"].as_str().unwrap_or(machine),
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
    let frame: V = serde_json::from_reader(io::stdin().take(LIMIT as u64 + 1))?;
    receive_frame(db, frame)
}

fn receive_frame(db: &Store, mut frame: V) -> Result<V> {
    let method = frame.field("method", 160)?;
    ensure!(
        method != "machine.call" && !method.starts_with("servers."),
        "再転送はできません"
    );
    if !frame["destination"].is_null() && frame["destination"] != servers::identity(db)? {
        if method == "peer.accept" {
            return Ok(json!({"result":{"rejected":"接続先が登録時と異なります"}}));
        }
        bail!("接続先が登録時と異なります");
    }
    if method.starts_with("peer.") {
        ensure!(
            matches!(
                method,
                "peer.identity"
                    | "peer.roster"
                    | "peer.accept"
                    | "peer.status"
                    | "peer.cancel"
                    | "peer.answer"
            ),
            "この操作は手元のホストで実行してください"
        );
        if method != "peer.identity" {
            ensure!(
                !frame["destination"].is_null(),
                "接続先が指定されていません"
            );
        }
        let p = &frame["params"];
        let result = match call_owner(db, method, p.clone()) {
            Ok(v) => v,
            Err(e) if method == "peer.answer" => json!({"responseError":cut(&e.to_string(),1000)}),
            Err(e) if method == "peer.accept" => {
                let receipt = peer::status(db, p)?;
                if receipt.yes("received") {
                    receipt
                } else {
                    json!({"rejected":cut(&e.to_string(),1200)})
                }
            }
            Err(e) => return Err(e),
        };
        return Ok(json!({"result":result}));
    }
    ensure!(
        !method.starts_with("lan."),
        "LAN の依頼は実行先の本人が操作してください"
    );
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
    // hc on Windows closes the entire exec job after this command exits.
    // A listener launched here would die with the job and leave a stale rendezvous.
    if cfg!(windows) {
        let result = match method {
            "runtime.recovery" => runtime::recover_pending(db, runtime::pending(db)?)?,
            "worker.settings" => workers::set_preferences(db, &frame["params"])?,
            _ => call_owner(db, method, frame["params"].clone())?,
        };
        return Ok(json!({"result":result}));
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

#[test]
fn peer_hosts_identical_waits_share_once_per_revision() -> Result<()> {
    let (out, rx) = std::sync::mpsc::sync_channel(2);
    let mut job = Job {
        id: 1,
        local_caller: None,
        method: "machine.call".into(),
        params: json!({}),
        out,
    };
    let key = uid();
    assert!(!join_watch(&key, &job)?);
    job.id = 2;
    assert!(join_watch(&key, &job)?);
    finish_watch(Some(&key), &Ok(json!("revision")));
    let v: V = serde_json::from_str(&rx.try_recv()?)?;
    assert_eq!(v, json!({"id":2,"result":"revision"}));
    assert!(!join_watch(&key, &job)?);
    finish_watch(Some(&key), &Err(anyhow!("offline")));
    assert!(rx.try_recv().is_err());
    Ok(())
}
