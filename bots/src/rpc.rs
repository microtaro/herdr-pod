//! Local RPC for the desktop mod. Only the initial rendezvous uses exec.
//! Each host/session owns one listener; hc still owns every live conversation.
use super::*;
use std::{
    io::Read,
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, SyncSender},
    },
};

mod changes;
pub(crate) mod machines;
mod mail_waits;
mod subscriptions;
const LIMIT: usize = 8 * 1024 * 1024;
const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;
const IDLE: Duration = Duration::from_secs(15);
const HEARTBEAT: Duration = Duration::from_secs(8);

fn scope() -> Result<String> {
    let exe = executable()?;
    Ok(hash(&format!(
        "bots-1|{:?}|{:?}|{:?}|{:?}",
        exe,
        exe.metadata()?.modified()?,
        env::var_os("HC_SESSION"),
        env::var_os("HC_SOCKET")
    )))
}

// The descriptor never goes into the database, command line, logs or shared UI state.
// Check the random server identity before sending credentials, including across WSL forwarding.
fn reachable(info: &V) -> bool {
    let Ok(port) = u16::try_from(info.n("port")) else {
        return false;
    };
    let Ok(mut s) = TcpStream::connect_timeout(&(LOOPBACK, port).into(), Duration::from_secs(1))
    else {
        return false;
    };
    if s.set_read_timeout(Some(Duration::from_secs(2))).is_err() {
        return false;
    }
    let mut bytes = [0u8; 33];
    s.read_exact(&mut bytes).is_ok()
        && bytes[32] == b'\n'
        && &bytes[..32] == info.s("identity").as_bytes()
}

// The launching command has its own stdout/stderr pipes to Herdr. On Windows,
// CreateProcess can pass those handles on even when the child's standard streams
// are redirected. The caller would wait for EOF until the listener's idle exit.
#[cfg(windows)]
fn detach_launcher_pipes() -> io::Result<()> {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetHandleInformation(handle: RawHandle, mask: u32, flags: u32) -> i32;
        fn GetFileType(handle: RawHandle) -> u32;
    }
    for h in [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ] {
        // SAFETY: Borrowed process handles. Only clear HANDLE_FLAG_INHERIT
        // for FILE_TYPE_PIPE. No handle is closed or moved.
        if unsafe { GetFileType(h) == 3 && SetHandleInformation(h, 1, 0) == 0 } {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn start(db: &Store) -> Result<V> {
    let key = scope()?;
    let _lock = runtime::lock(db, &format!("rpc-{key}"))?;
    let dir = db.root.join(".runtime");
    if let Err(e) = platform::private_dir(&dir) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e.into());
        }
        let meta = dir.symlink_metadata()?;
        ensure!(meta.is_dir(), "接続情報の保存先が不正です");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(
                meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
                "接続情報の保存先の所有者と権限を確認してください"
            );
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                "接続情報の保存先にはリンクを使えません"
            );
        }
    }
    let path = dir.join(&key);
    if path.try_exists()? {
        let f = platform::read_regular(&path, true)?;
        if let Ok(info) = serde_json::from_reader::<_, V>(f.take(4096))
            && reachable(&info)
        {
            return Ok(info);
        }
        if let Err(e) = fs::remove_file(&path)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
    }
    let mut cmd = Command::new(executable()?);
    cmd.arg("runtime-listen")
        .env("HERDR_BOTS_HOME", &db.root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        detach_launcher_pipes()?;
        cmd.creation_flags(0x08000000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn()?;
    let started = (|| -> Result<V> {
        let mut line = String::new();
        BufReader::new(
            child
                .stdout
                .take()
                .context("起動通知がありません")?
                .take(4096),
        )
        .read_line(&mut line)?;
        let info: V = serde_json::from_str(&line).context("Bots の常駐処理を開始できません")?;
        ensure!(
            info["pid"] == child.id() && info.s("token").len() == 32,
            "起動通知が不正です"
        );
        platform::private_file(&path, false)?.write_all(line.as_bytes())?;
        Ok(info)
    })();
    if started.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    started
}

type Out = SyncSender<String>;

// The room is committed before dispatch. A launch lock or slow hc call at
// one seat must never consume the last available slot for another seat.
#[derive(Clone)]
pub struct GroupDelivery {
    root: PathBuf,
    ready: SyncSender<String>,
    flights: Arc<Flights>,
}

struct Flights {
    // Another post arrived during this seat's wake. Re-check after that wake
    // instead of making two threads block on the same per-chat launch lock.
    seats: Mutex<std::collections::HashMap<String, bool>>,
    active: Arc<AtomicUsize>,
}

impl Flights {
    fn run(&self, db: &Store, id: String) {
        loop {
            runtime::deliver_group(db, id.clone());
            let mut seats = self.seats.lock().unwrap();
            if let Some(true) = seats.insert(id.clone(), false) {
                continue;
            }
            seats.remove(&id);
            self.active.fetch_sub(1, Ordering::Relaxed);
            break;
        }
    }
}

impl GroupDelivery {
    fn new(root: &Path, active: Arc<AtomicUsize>) -> Result<Self> {
        // Keep a ready connection for single-recipient sends and a fallback
        // for a transient error opening a connection during fan-out.
        let (ready, rx) = mpsc::sync_channel::<String>(0);
        let flights = Arc::new(Flights {
            seats: Mutex::default(),
            active,
        });
        let db = Store::open(root)?;
        let run = flights.clone();
        thread::Builder::new().spawn(move || {
            while let Ok(id) = rx.recv() {
                run.run(&db, id);
            }
        })?;
        Ok(Self {
            root: root.to_owned(),
            ready,
            flights,
        })
    }

    pub fn enqueue(&self, id: &str) -> bool {
        let mut seats = self.flights.seats.lock().unwrap();
        if let Some(pending) = seats.get_mut(id) {
            *pending = true;
            return true;
        }
        seats.insert(id.to_owned(), false);
        self.flights.active.fetch_add(1, Ordering::Relaxed);
        if self.ready.try_send(id.to_owned()).is_ok() {
            return true;
        }
        let extra = self.clone();
        let key = id.to_owned();
        if thread::Builder::new()
            .spawn(move || {
                if let Ok(store) = Store::open(&extra.root) {
                    extra.flights.run(&store, key);
                } else {
                    // The ready receiver lives as long as this sender does.
                    let _ = extra.ready.send(key);
                }
            })
            .is_ok()
        {
            return true;
        }
        seats.remove(id);
        self.flights.active.fetch_sub(1, Ordering::Relaxed);
        false
    }
}

struct Job {
    id: u64,
    local_caller: Option<String>,
    method: String,
    params: V,
    out: Out,
}

fn packet(id: u64, result: Result<V>) -> String {
    match result {
        Ok(v) => json!({"id":id,"result":v}).to_string(),
        Err(e) => json!({"id":id,"error":format!("{e:#}")}).to_string(),
    }
}

struct Server {
    clients: Mutex<Vec<(String, Out)>>,
    jobs: SyncSender<Job>,
    subscriptions: subscriptions::Hub,
    mail_waits: mail_waits::Waits,
    peer_updates: SyncSender<()>,
    routes: Arc<Mutex<Store>>,
    active: Arc<AtomicUsize>,
    identity: String,
    token: String,
}

impl Server {
    fn new(db: Store) -> Result<Self> {
        let (jobs, rx) = mpsc::sync_channel::<Job>(32);
        let queue = Arc::new(Mutex::new(rx));
        let active = Arc::new(AtomicUsize::new(0));
        let subscriptions = subscriptions::Hub::new(&db.root)?;
        let mail_waits = mail_waits::Waits::new(&db.root);
        // Take the cut before admitting fresh sends. The host owns recovery,
        // including when every view stays open and just reconnects.
        let stalled = runtime::pending(&db)?;
        let recovery = Store::open(&db.root)?;
        let startup = Arc::new(std::sync::OnceLock::new());
        // Tool checks, cancellations and normal reads can progress independently.
        // SQLite transactions and per-chat locks also cover other hc processes.
        let peer_updates = peer::start(&db.root, active.clone())?;
        let delivery = GroupDelivery::new(&db.root, active.clone())?;
        let routes = Arc::new(Mutex::new(Store::open(&db.root)?));
        let mut stores = vec![];
        for _ in 0..3 {
            stores.push(Store::open(&db.root)?);
        }
        stores.push(db);
        for mut db in stores {
            let startup = startup.clone();
            db.group_delivery = Some(delivery.clone());
            let rx = queue.clone();
            let count = active.clone();
            thread::spawn(move || {
                loop {
                    let job = rx.lock().unwrap().recv();
                    let Ok(job) = job else { break };
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if job.method == "runtime.recovery" {
                            return Ok(V::clone(startup.wait()));
                        }
                        if job.method == "worker.settings" {
                            return workers::set_preferences(&db, &job.params);
                        }
                        call_local(&db, &job.method, job.params, job.local_caller.as_deref())
                    }));
                    let failed = result.is_err();
                    let value = result.unwrap_or_else(|_| {
                        Err(anyhow!(
                            "操作中にエラーが発生しました。履歴を確認してください"
                        ))
                    });
                    let mut frame = packet(job.id, value);
                    if frame.len() > LIMIT {
                        frame = packet(
                            job.id,
                            Err(anyhow!(
                                "応答が8 MiBを超えました。表示件数を減らしてください"
                            )),
                        );
                    }
                    let _ = job.out.send(frame);
                    count.fetch_sub(1, Ordering::Relaxed);
                    if failed || !db.conn.is_autocommit() {
                        let root = db.root.clone();
                        let delivery = db.group_delivery.take();
                        drop(db);
                        let Ok(fresh) = Store::open(&root) else { break };
                        db = fresh;
                        db.group_delivery = delivery;
                    }
                }
            });
        }
        let count = active.clone();
        count.fetch_add(1, Ordering::Relaxed);
        thread::spawn(move || {
            let result = runtime::recover_pending(&recovery, stalled)
                .unwrap_or_else(|e| json!({"errors":[e.to_string()]}));
            let _ = startup.set(result);
            count.fetch_sub(1, Ordering::Relaxed);
        });
        Ok(Self {
            clients: Mutex::new(Vec::new()),
            jobs,
            subscriptions,
            mail_waits,
            peer_updates,
            routes,
            active,
            identity: uid(),
            token: uid(),
        })
    }

    fn broadcast(&self, msg: V) {
        let frame = msg.to_string();
        for (_, tx) in self.clients.lock().unwrap().iter() {
            // Slow windows catch up by revision on the next heartbeat.
            let _ = tx.try_send(frame.clone());
        }
    }

    fn serve(&self, mut stream: TcpStream) -> Result<()> {
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(Duration::from_secs(8)))?;
        writeln!(stream, "{}", self.identity)?;
        let mut input = BufReader::new(stream.try_clone()?);
        input
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut line = String::new();
        (&mut input).take(66).read_line(&mut line)?;
        if line.len() == 65 && line.ends_with('\n') {
            return machines::accept(self, input, stream, &line[..64]);
        }
        ensure!(
            line.strip_suffix('\n') == Some(&self.token),
            "接続を確認できません"
        );
        // Set both deadlines on the handle that actually reads. With a
        // duplicated Winsock handle the writer's setting can leave this reader
        // using the five-second handshake deadline, shorter than one heartbeat.
        input
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(35)))?;
        writeln!(stream, "{}", json!({"ready":true,"pid":std::process::id()}))?;
        let (tx, rx) = mpsc::sync_channel::<String>(32);
        let key = uid();
        self.clients.lock().unwrap().push((key.clone(), tx.clone()));
        thread::spawn(move || {
            for mut frame in rx {
                frame.push('\n');
                if stream.write_all(frame.as_bytes()).is_err() {
                    break;
                }
            }
            let _ = stream.shutdown(Shutdown::Both);
        });
        let result = self.requests(input, tx, &key);
        self.mail_waits.close(&key);
        self.subscriptions.close(&key);
        self.clients.lock().unwrap().retain(|(k, _)| *k != key);
        result
    }

    fn requests(&self, mut input: impl BufRead, tx: Out, key: &str) -> Result<()> {
        let mut line = String::new();
        loop {
            line.clear();
            let n = (&mut input).take((LIMIT + 1) as u64).read_line(&mut line)?;
            if n == 0 {
                return Ok(());
            }
            ensure!(line.ends_with('\n') && n <= LIMIT, "依頼の長さが不正です");
            if line == "pong\n" {
                continue;
            }
            let mut v: V = serde_json::from_str(&line)?;
            let id = v["id"].as_u64().context("受付番号がありません")?;
            let method = v.field("method", 160)?.to_owned();
            let job = Job {
                id,
                local_caller: v["localCaller"].as_str().map(str::to_owned),
                method,
                params: v["params"].take(),
                out: tx.clone(),
            };
            if job.method == "machine.call" {
                machines::dispatch(job, self.active.clone(), self.routes.clone())?;
                continue;
            }
            if mail_waits::Waits::handles(&job.method, &job.params) {
                self.mail_waits.request(key, job, &self.active)?;
                continue;
            }
            if subscriptions::handles(&job.method) {
                self.subscriptions.request(key, job, v.yes("stream"))?;
                continue;
            }
            self.active.fetch_add(1, Ordering::Relaxed);
            if self.jobs.try_send(job).is_err() {
                self.active.fetch_sub(1, Ordering::Relaxed);
                tx.send(packet(id, Err(anyhow!("処理中の依頼が多すぎます"))))?;
            }
        }
    }
}

pub fn listen(db: Store) -> Result<()> {
    let listener = TcpListener::bind((LOOPBACK, 0))?;
    let port = listener.local_addr()?.port();
    let dir = db.root.join("updates");
    let path = db.root.join(".runtime").join(scope()?);
    let mut lan = None;
    lan::refresh(&db, &mut lan);
    let server = Arc::new(Server::new(db)?);
    let mut changes = changes::Watch::new(&dir);
    let mut revision = store::changes::Changes::read(&dir).revision();
    let owner = server.clone();
    thread::spawn(move || {
        let connections = Arc::new(AtomicUsize::new(0));
        for stream in listener.incoming().flatten() {
            if connections.load(Ordering::Relaxed) >= 32 {
                continue;
            }
            connections.fetch_add(1, Ordering::Relaxed);
            let n = connections.clone();
            let s = owner.clone();
            thread::spawn(move || {
                let _ = s.serve(stream);
                n.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    println!(
        "{}",
        json!({"pid":std::process::id(),"port":port,"identity":server.identity,"token":server.token})
    );
    io::stdout().flush()?;
    let mut last = Instant::now();
    let mut ping = last;
    loop {
        changes.wait();
        let state = store::changes::Changes::read(&dir);
        let value = state.revision();
        if value != revision {
            let rooms = state.rooms_after(&revision);
            revision = value;
            if let Ok(routes) = server.routes.lock() {
                lan::refresh(&routes, &mut lan);
            }
            let _ = server.peer_updates.try_send(());
            server.mail_waits.changed();
            server.subscriptions.changed();
            server.broadcast(json!({"event":"bots.changed","revision":revision,"rooms":rooms}));
        }
        if ping.elapsed() >= HEARTBEAT {
            ping = Instant::now();
            server.broadcast(json!({"event":"ping","revision":revision}));
        }
        if server.active.load(Ordering::Relaxed) > 0 || !server.clients.lock().unwrap().is_empty() {
            last = Instant::now();
        } else if last.elapsed() > IDLE {
            break;
        }
    }
    if let Ok(f) = platform::read_regular(&path, true)
        && let Ok(info) = serde_json::from_reader::<_, V>(f.take(4096))
        && info["identity"] == server.identity
    {
        let _ = fs::remove_file(path);
    }
    Ok(())
}
