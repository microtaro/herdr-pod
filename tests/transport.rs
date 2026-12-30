//! Exercise the same discovery command as the desktop mod, including cleanup.
//! These tests never consult the user's Bots directory or run an AI provider.
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::PathBuf,
    process::Command,
    thread,
    time::{Duration, Instant},
};

struct Trial(PathBuf);

impl Trial {
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_herdr-bots"));
        c.env("HERDR_BOTS_HOME", &self.0)
            .env("HC_SESSION", self.0.file_name().unwrap())
            .env_remove("HC_SOCKET");
        c
    }
    fn launch(&self) -> V {
        let data = self.command().arg("runtime").output().unwrap();
        assert!(
            data.status.success(),
            "could not start runtime: {}",
            String::from_utf8_lossy(&data.stdout)
        );
        serde_json::from_slice(&data.stdout).unwrap()
    }
}
impl Drop for Trial {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn line(s: &mut BufReader<TcpStream>) -> String {
    let mut raw = String::new();
    s.read_line(&mut raw).unwrap();
    assert_eq!(raw.pop(), Some('\n'));
    raw
}
fn read(s: &mut BufReader<TcpStream>) -> V {
    loop {
        let v: V = serde_json::from_str(&line(s)).unwrap();
        if v["event"] != "ping" {
            return v;
        }
        writeln!(s.get_mut(), "pong").unwrap();
    }
}

fn connect(info: &V, valid: bool) -> BufReader<TcpStream> {
    let port = u16::try_from(info["port"].as_u64().unwrap()).unwrap();
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut s = BufReader::new(stream);
    assert!(line(&mut s) == info["identity"]);
    let key = if valid {
        info["token"].as_str().unwrap()
    } else {
        "wrong"
    };
    writeln!(s.get_mut(), "{key}").unwrap();
    if valid {
        let reply = read(&mut s);
        assert_eq!(reply, json!({"ready":true,"pid":info["pid"]}));
    }
    s
}

#[test]
fn shared_runtime_notifications_and_idle_exit() {
    eprintln!("testing {}", env!("CARGO_BIN_EXE_herdr-bots"));
    let trial = Trial(std::env::temp_dir().join(format!("bots-rpc-{}", uuid::Uuid::new_v4())));
    let descriptors = thread::scope(|scope| {
        let jobs: Vec<_> = (0..3).map(|_| scope.spawn(|| trial.launch())).collect();
        jobs.into_iter()
            .map(|j| j.join().unwrap())
            .collect::<Vec<_>>()
    });
    let info = &descriptors[0];
    assert!(
        descriptors.iter().all(|d| d == info),
        "multiple listeners for the same profile"
    );
    let mut invalid = connect(info, false);
    match invalid.read_line(&mut String::new()) {
        Ok(0) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
        _ => panic!("expected the unauthenticated connection to close"),
    }
    let mut first = connect(info, true);
    let mut second = connect(info, true);
    // Wait beyond the unauthenticated read deadline on both sockets before
    // sending any commands. In particular, don't hide a timeout with polling.
    for s in [&mut first, &mut second] {
        s.get_ref()
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let heartbeat: V = serde_json::from_str(&line(s)).unwrap();
        assert_eq!(heartbeat["event"], "ping");
        writeln!(s.get_mut(), "pong").unwrap();
    }
    let save = json!({"id":1,"method":"bot.save","params":{"name":"試験","role":"日本語🐋"}});
    writeln!(first.get_mut(), "{save}").unwrap();
    let notice = read(&mut second);
    assert_eq!(notice["event"], "bots.changed");
    let mut reply = read(&mut first);
    if reply.get("event").is_some() {
        reply = read(&mut first);
    }
    assert_eq!(reply["id"], 1);
    let id = &reply["result"]["bot"];
    assert!(id.is_string());
    drop(first);
    for (n, method) in [(2, "snapshot"), (3, "profile"), (4, "wrong.method")] {
        let r = json!({"id":n,"method":method,"params":{"bot":id}});
        writeln!(second.get_mut(), "{r}").unwrap();
    }
    let mut replies = std::collections::BTreeMap::new();
    while replies.len() < 3 {
        let response = read(&mut second);
        if let Some(id) = response["id"].as_u64() {
            replies.insert(id, response);
        }
    }
    assert_eq!(replies[&2]["result"]["revision"], notice["revision"]);
    assert_eq!(replies[&3]["result"]["role"], "日本語🐋");
    assert!(replies[&4]["error"].is_string());
    let external = trial
        .command()
        .args(["bot.save", r#"{"name":"外部からの変更"}"#])
        .output()
        .unwrap();
    assert!(external.status.success());
    let next = read(&mut second);
    assert_eq!(next["event"], "bots.changed");
    assert_ne!(next["revision"], notice["revision"]);
    assert!(trial.launch() == *info);
    machine_request(&trial, &mut second, id, &next["revision"]);
    live_subscriptions(&trial, info, &reply["result"]["chat"]);
    drop(second);
    let start = Instant::now();
    let dir = trial.0.join(".runtime");
    while fs::read_dir(&dir).unwrap().next().is_some() {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "idle listener did not exit"
        );
        thread::sleep(Duration::from_millis(100));
    }
    thread::sleep(Duration::from_millis(250));
    fs::remove_dir_all(&trial.0).unwrap();
}

// Exercise the remote half of hc exec with the local test profile. Neither
// credentials nor caller-supplied transport controls cross this boundary.
fn machine_request(trial: &Trial, socket: &mut BufReader<TcpStream>, bot: &V, revision: &V) {
    let via_stdin = |input: V| {
        let mut child = trial
            .command()
            .arg("machine-request")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), &input).unwrap();
        let out = child.wait_with_output().unwrap();
        let frame: V = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.success(), frame.get("error").is_none());
        for key in ["identity", "token", "port"] {
            assert!(frame.get(key).is_none());
        }
        frame
    };
    let profile = via_stdin(json!({"id":99,"stream":true,"method":"profile","params":{"bot":bot}}));
    assert_eq!(profile["id"], 1);
    assert_eq!(profile["result"]["role"], "日本語🐋");
    assert_eq!(
        via_stdin(json!({"method":"machine.watch","params":{}}))["result"],
        *revision
    );
    assert!(via_stdin(json!({"method":"machine.call","params":{}}))["error"].is_string());
    for (machine, cli) in [("-bad", "herdr-bots"), ("demo", "/usr/bin/other")] {
        let call = json!({"id":8,"method":"machine.call","params":{"machine":machine,"cli":cli,"request":{"method":"snapshot"}}});
        writeln!(socket.get_mut(), "{call}").unwrap();
        let result = response(socket);
        assert_eq!(result["id"], 8);
        assert!(result["error"].is_string());
    }
}

fn response(socket: &mut BufReader<TcpStream>) -> V {
    loop {
        let v = read(socket);
        if v["event"] != "bots.changed" {
            return v;
        }
    }
}

fn live_subscriptions(trial: &Trial, info: &V, chat: &V) {
    let db = rusqlite::Connection::open(trial.0.join("bots.sqlite")).unwrap();
    let mut socket = connect(info, true);
    let sub = "orchestration.workerApprovalsSubscribe";
    let cancel = "orchestration.workerApprovalsUnsubscribe";
    let start = json!({"id":11,"method":sub,"params":{"chat":chat},"stream":true});
    writeln!(socket.get_mut(), "{start}").unwrap();
    let first = response(&mut socket);
    let id = &first["result"]["subscriptionId"];
    assert!(id.is_string(), "{first}");
    assert_eq!(first["result"]["frames"][0]["type"], "begin");
    db.execute(
        "insert into approvals(id,chat,description,created) values('stream',?,'受信',1)",
        [chat.as_str().unwrap()],
    )
    .unwrap();
    let pushed = response(&mut socket);
    assert_eq!(pushed["event"], "subscription");
    assert_eq!(pushed["id"], 11);
    assert_eq!(pushed["subscriptionId"], *id);
    assert_ne!(pushed["cursor"], first["result"]["cursor"]);
    let op = json!({"id":12,"method":cancel,"params":{"subscription":id}});
    let mut other = connect(info, true);
    writeln!(other.get_mut(), "{op}").unwrap();
    assert!(response(&mut other)["error"].is_string());
    writeln!(socket.get_mut(), "{op}").unwrap();
    assert_eq!(response(&mut socket)["result"]["ended"], true);
    assert_eq!(response(&mut socket)["ended"], true);

    let dock = json!({"id":13,"method":"orchestration.workerDockSubscribe","params":{"chat":chat},"stream":true});
    writeln!(socket.get_mut(), "{dock}").unwrap();
    let initial = response(&mut socket);
    assert!(initial["result"]["subscription"].is_string(), "{initial}");
    let cursor = &initial["result"]["cursor"];
    for i in 0..8 {
        let wait = json!({"id":20+i,"method":"orchestration.workerDockSubscribe","params":{"chat":chat,"waitMs":5000,"cursor":cursor}});
        writeln!(socket.get_mut(), "{wait}").unwrap();
        let inbox = json!({"id":40+i,"method":"orchestration.check","params":{"terminal":chat,"wait":true,"timeoutMs":5000}});
        writeln!(other.get_mut(), "{inbox}").unwrap();
    }
    thread::sleep(Duration::from_millis(150));
    for stream in [&mut socket, &mut other] {
        let read = json!({"id":60,"method":"snapshot","params":{"chat":chat}});
        writeln!(stream.get_mut(), "{read}").unwrap();
        let snapshot = response(stream);
        assert_eq!(
            snapshot["id"], 60,
            "waiting calls blocked snapshot: {}",
            snapshot["error"]
        );
        assert_eq!(
            snapshot["result"]["workerSettings"]["nestedWorkerMaxDepth"],
            4
        );
    }
    let request = json!({"id":61,"method":"worker.settings","params":{"nestedWorkerMaxDepth":7}});
    writeln!(other.get_mut(), "{request}").unwrap();
    assert_eq!(response(&mut other)["result"]["nestedWorkerMaxDepth"], 7);
    drop(other);
    drop(socket);
    let start = Instant::now();
    while db
        .query_row("SELECT count(*) FROM subscriptions", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap()
        > 0
    {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "subscriptions survived disconnect"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn restricted_machine_link_reuses_socket_and_checks_every_frame() {
    let trial = Trial(std::env::temp_dir().join(format!("bots-link-{}", uuid::Uuid::new_v4())));
    let out = trial.command().arg("machine-link").output().unwrap();
    assert!(out.status.success());
    let info: V = serde_json::from_slice(&out.stdout).unwrap();
    assert!(info.get("token").is_none());
    let port = info["port"].as_u64().unwrap() as u16;
    let open = || {
        let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(s);
        assert!(line(&mut reader) == info["identity"]);
        reader
    };
    let mut bad = open();
    writeln!(bad.get_mut(), "{}", "0".repeat(64)).unwrap();
    assert!(matches!(bad.read_line(&mut String::new()), Ok(0) | Err(_)));
    let mut s = open();
    writeln!(s.get_mut(), "{}", info["key"].as_str().unwrap()).unwrap();
    assert_eq!(line(&mut s), "ready");
    writeln!(s.get_mut(), "ping").unwrap();
    assert_eq!(line(&mut s), "pong");
    for method in ["machine.call", "servers.list", "lan.list", "peer.answer"] {
        writeln!(s.get_mut(), "{}", json!({"method":method,"params":{}})).unwrap();
        assert!(read(&mut s)["error"].is_string());
    }
    writeln!(
        s.get_mut(),
        "{}",
        json!({"method":"snapshot","destination":"other","params":{}})
    )
    .unwrap();
    assert!(read(&mut s)["error"].is_string());
    for _ in 0..3 {
        writeln!(
            s.get_mut(),
            "{}",
            json!({"method":"snapshot","params":{"rail":true}})
        )
        .unwrap();
        assert_eq!(read(&mut s)["result"]["bots"], json!([]));
    }
    drop(s);
    let until = Instant::now() + Duration::from_secs(23);
    while trial
        .0
        .join(".runtime")
        .read_dir()
        .unwrap()
        .next()
        .is_some()
    {
        assert!(Instant::now() < until, "link did not release idle listener");
        thread::sleep(Duration::from_millis(200));
    }
}
