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
mod exits;
pub(crate) mod machines;
mod mail_waits;
mod subscriptions;
const LIMIT: usize = 8 * 1024 * 1024;
const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;
const IDLE: Duration = Duration::from_secs(15);
const HEARTBEAT: Duration = Duration::from_secs(8);

// Only a listener launched independently of hc exec can outlive a command.
// Its public generation is independent of the socket identity and token.
static OFFER_RUNTIME: std::sync::OnceLock<V> = std::sync::OnceLock::new();

// machine-request reads exactly one frame per process. Keep handles for
// children it launched, including indirect launches from owner operations.
// A shared desktop listener is never owned by this guard.
static EXEC_CHILDREN: Mutex<Vec<std::process::Child>> = Mutex::new(Vec::new());
struct ExecLifetime;
impl Drop for ExecLifetime {
    fn drop(&mut self) {
        let mut children = EXEC_CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
        for mut child in children.drain(..) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn direct_runtime() -> V {
    json!({"kind":"direct"})
}

pub(crate) fn offer_runtime() -> V {
    if let Some(runtime)=OFFER_RUNTIME.get() {
        runtime.clone()
    } else if cfg!(windows) {
        direct_runtime()
    } else { V::Null }
}

// A read-only probe must not launch a replacement when a listener disappeared.
pub(crate) fn active_offer_runtime(db:&Store) -> V {
    if cfg!(windows) || OFFER_RUNTIME.get().is_some(){ return offer_runtime(); }
    let Ok(key) = scope() else { return V::Null };
    let path = db.root.join(".runtime").join(key);
    let file = match platform::read_regular(&path, true) {
        Ok(file) => file,
        Err(e) if e.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == io::ErrorKind::NotFound) =>
            return direct_runtime(),
        Err(_) => return V::Null,
    };
    let Ok(info) = serde_json::from_reader::<_, V>(file.take(4096)) else { return V::Null };
    if reachable(&info) { info["offerRuntime"].clone() } else { direct_runtime() }
}

pub(crate) fn scope() -> Result<String> {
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
    listener(db, true)?.context("Bots の常駐処理を開始できません")
}

fn listener(db: &Store, allow_start: bool) -> Result<Option<V>> {
    let key = scope()?;
    let _lock = runtime::lock(db, &format!("rpc-{key}"))?;
    let dir = db.root.join(".runtime");
    if !allow_start && !dir.try_exists()? {
        return Ok(None);
    }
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
            && info["offerRuntime"]["kind"] == "listener"
            && reachable(&info)
        {
            return Ok(Some(info));
        }
        if !allow_start { return Ok(None); }
        if let Err(e) = fs::remove_file(&path)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
    }
    if !allow_start { return Ok(None); }
    let mut cmd = Command::new(executable()?);
    cmd.arg("runtime-listen")
        .env("HERDR_BOTS_HOME", &db.root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Linux hc also reaps descendants on exec completion. Keep the normal
    // recovery, subscriptions and delivery while the request is running.
    // Only the launcher determines this lifetime, never a relayed frame.
    let hc_exec = env::args_os().nth(1).is_some_and(|op| op == "machine-request")
        || OFFER_RUNTIME.get().is_some_and(|runtime| runtime["kind"] == "direct");
    if hc_exec {
        cmd.arg("--hc-exec");
    } else if env::args_os().nth(1).is_some_and(|op| op=="runtime") {
        cmd.arg("--local-owner");
    }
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
    let started = (|| -> Result<Option<V>> {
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
        // The exec that owns this child can exit while another exec is
        // waiting for a reply. Never publish a command-scoped child.
        if !hc_exec {
            platform::private_file(&path, false)?.write_all(line.as_bytes())?;
        }
        Ok(Some(info))
    })();
    if started.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    } else if hc_exec {
        EXEC_CHILDREN.lock().unwrap_or_else(|e| e.into_inner()).push(child);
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
    writes: runtime::GroupWrites,
    launch: std::sync::OnceLock<std::result::Result<String, String>>,
}

impl Flights {
    fn begin_launch(&self, db: &Store) -> Result<String> {
        self.launch.get_or_init(|| {
            self.writes.retry(db, || restart::begin(db)).map_err(|e| e.to_string())
        }).clone().map_err(|e| anyhow!(e))
    }

    fn run(&self, db: &Store, id: String) {
        loop {
            runtime::deliver_group(db, id.clone(), &self.writes);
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
    pub(super) fn launch_generation(&self, deadline: Instant) -> Result<V> {
        loop {
            ensure!(self.flights.writes.owns_database(), "保存先が閉じられました");
            if let Some(generation) = self.flights.launch.get() {
                return generation.as_ref().map(|id| json!(id)).map_err(|e| anyhow!(e.clone()));
            }
            ensure!(Instant::now() < deadline, "起動時の復旧を確認できません");
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn new(owner: &Store, active: Arc<AtomicUsize>) -> Result<Self> {
        let root = &owner.root;
        // Keep a ready connection for single-recipient sends and a fallback
        // for a transient error opening a connection during fan-out.
        let (ready, rx) = mpsc::sync_channel::<String>(0);
        let flights = Arc::new(Flights {
            seats: Mutex::default(),
            active,
            writes: runtime::GroupWrites::new(owner)?,
            launch: Default::default(),
        });
        let db = Store::open_owned(root, &flights.writes)?;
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
                if let Ok(store) = Store::open_owned(&extra.root, &extra.flights.writes) {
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

#[test]
fn launch_waits_for_this_listener() -> Result<()> {
    let root = env::temp_dir().join(format!("herdr-launch-{}", uid()));
    let result = (|| {
        let blocker = Store::open(&root)?;
        let mut reader = Store::open(&root)?;
        let recovery = Store::open(&root)?;
        let host = GroupDelivery::new(&reader, Arc::default())?;
        reader.group_delivery = Some(host.clone());
        let previous = restart::begin(&blocker)?;
        blocker.exec("UPDATE settings SET value=json_set(value,'$.taken',json('[1]'))
            WHERE name='resume.settled'", [])?;
        blocker.conn.execute_batch("BEGIN IMMEDIATE")?;
        let flights = host.flights.clone();
        let writer = thread::spawn(move || -> Result<()> {
            let generation = flights.begin_launch(&recovery)?;
            restart::abandon(&recovery, &generation)
        });
        let (tx, rx) = mpsc::channel();
        let subscriber = thread::spawn(move || {
            let _ = tx.send(reader.call("agentSession.restartLaunchSettled", &json!({"until":"taken"})));
        });
        let early = rx.recv_timeout(Duration::from_millis(150));
        blocker.conn.execute_batch("COMMIT")?;
        writer.join().unwrap()?;
        subscriber.join().unwrap();
        assert!(matches!(early, Err(mpsc::RecvTimeoutError::Timeout)));
        assert_eq!(rx.recv()??["sessions"], json!([]));
        assert_ne!(host.launch_generation(Instant::now())?, previous);
        Ok(())
    })();
    let _ = fs::remove_dir_all(root);
    result
}

struct Job {
    id: u64,
    local_caller: Option<String>,
    method: String,
    params: V,
    out: Out,
}

impl Job {
    fn watches_recovery(&self) -> bool {
        matches!(self.method.as_str(), "runtime.recovery" | "agentSession.restartLaunchSettled")
    }
}

fn packet(id: u64, result: Result<V>) -> String {
    match result {
        Ok(v) => json!({"id":id,"result":v}).to_string(),
        Err(e) if e.is::<machines::GroupReplyLost>() =>
            json!({"id":id,"error":format!("{e:#}"),"errorCode":"remote_runtime_unavailable"}).to_string(),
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
    group_delivery: GroupDelivery,
    exits: exits::Exits,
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
        let startup = Arc::new(std::sync::OnceLock::new());
        // Tool checks, cancellations and normal reads can progress independently.
        // SQLite transactions and per-chat locks also cover other hc processes.
        let peer_updates = peer::start(&db.root, active.clone())?;
        let delivery = GroupDelivery::new(&db, active.clone())?;
        let recovery = Store::open_owned(&db.root, &delivery.flights.writes)?;
        let routes = Arc::new(Mutex::new(Store::open_owned(&db.root, &delivery.flights.writes)?));
        let mut stores = vec![];
        for _ in 0..3 {
            stores.push(Store::open_owned(&db.root, &delivery.flights.writes)?);
        }
        // Every subscriber sees this listener's launch gate before jobs are
        // admitted. A busy writer must not block the PID handshake.
        let started = now();
        stores.push(db);
        for mut db in stores {
            let startup = startup.clone();
            let flights = delivery.flights.clone();
            db.group_delivery = Some(delivery.clone());
            let rx = queue.clone();
            let count = active.clone();
            thread::spawn(move || {
                loop {
                    let job = rx.lock().unwrap().recv();
                    let Ok(job) = job else { break };
                    // Recovery itself holds a lease. A disconnected subscriber
                    // waiting for that result must not prevent idle shutdown.
                    let watching = job.watches_recovery();
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if job.method == "runtime.recovery" {
                            return Ok(V::clone(startup.wait()));
                        }
                        ensure!(flights.writes.owns_database(), "保存先が閉じられました");
                        if job.method == "worker.settings" {
                            ensure!(job.local_caller.is_none(), "Worker の設定は端末の所有者だけが変更できます");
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
                    if !watching { count.fetch_sub(1, Ordering::Relaxed); }
                    if failed || !db.conn.is_autocommit() {
                        let root = db.root.clone();
                        let delivery = db.group_delivery.take();
                        drop(db);
                        let Ok(fresh) = Store::open_owned(&root, &flights.writes) else { break };
                        db = fresh;
                        db.group_delivery = delivery;
                    }
                }
            });
        }
        let count = active.clone();
        let flights = delivery.flights.clone();
        let exits = exits::Exits::default();
        let watch = (exits.clone(), Store::open_owned(&recovery.root, &flights.writes)?);
        count.fetch_add(1, Ordering::Relaxed);
        thread::spawn(move || {
            let result = flights.begin_launch(&recovery)
                .and_then(|generation| runtime::recover_generation(
                    &recovery, stalled, &flights.writes, started, generation,
                ))
                .unwrap_or_else(|e| json!({"errors":[e.to_string()]}));
            let retry=result.yes("retryGroups");
            let _ = startup.set(result);
            // Recovery settled what ended while no listener was running.
            watch.0.follow(watch.1, flights.clone());
            count.fetch_sub(1, Ordering::Relaxed);
            if retry {runtime::retry_groups(&recovery,&flights.writes);}
        });
        Ok(Self {
            clients: Mutex::new(Vec::new()),
            jobs,
            subscriptions,
            mail_waits,
            peer_updates,
            routes,
            group_delivery: delivery,
            exits,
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
        let (tx, rx) = mpsc::sync_channel::<String>(32);
        let key = uid();
        {
            let mut clients = self.clients.lock().unwrap();
            ensure!(self.group_delivery.flights.writes.owns_database(), "保存先が閉じられました");
            writeln!(stream, "{}", json!({"ready":true,"pid":std::process::id()}))?;
            clients.push((key.clone(), tx.clone()));
        }
        thread::spawn(move || {
            for mut frame in rx {
                frame.push('\n');
                if stream.write_all(frame.as_bytes()).is_err() {
                    break;
                }
            }
            let _ = stream.shutdown(Shutdown::Both);
        });
        let probes=machines::Probes::new();
        let result = self.requests(input, tx, &key,&probes);
        probes.close();
        store::composer::expire_pastes(Some(&key));
        mcp::codex_login::disconnected(&key);
        self.mail_waits.close(&key);
        self.subscriptions.close(&key);
        self.clients.lock().unwrap().retain(|(k, _)| *k != key);
        // The socket is already closed. Waiting for a SQLite writer while
        // clearing probe state must not extend this client's idle lease.
        if let Ok(db)=self.routes.lock() {
            let _=db.exec("DELETE FROM settings WHERE name GLOB ?",[format!("mcp/*/{}/*",hash(&key))]);
        }
        result
    }

    fn requests(&self, mut input: impl BufRead, tx: Out, key: &str,probes:&machines::Probes) -> Result<()> {
        let mut line = String::new();
        let mut navigation = None;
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
            if let Some(session)=v["orchestrationCompatibilityEvidence"]["agentSessionId"].as_str() {
                let db=self.routes.lock().map_err(|_|anyhow!("保存先を確認できません"))?;
                if let Err(e)=check_background(&db,&method,session){tx.send(packet(id,Err(e)))?;continue}
            }
            if let Err(e)=offers::frame_owner(&v){tx.send(packet(id,Err(e)))?;continue}
            if method=="snapshot" && v["params"].yes("navigationWindow") && navigation.is_none()
                && v["localCaller"].is_null() && let Ok(db)=self.routes.lock() {
                navigation=place_navigation::listening(&db).ok();
            }
            if look::owner_action(&method) || offers::restricted(&method) || matches!(method.as_str(),"bots.offer.answer"|"offer.answer"|"chat.stageAgent"|"chat.configure") {
                if let Err(e)=offers::owner(&v){tx.send(packet(id,Err(e)))?;continue}
            }
            if let Some(params) = v["params"].as_object_mut() {
                params.remove("_groupWriteScope");
                params.remove("_probeClient");
                params.remove("_probeActor");
                if matches!(method.as_str(),"tools.check"|"tools.cancel"|"bots.tools.problems"|"bots.tools.cancelProblems"|"bots.tools.connect"|"bots.tools.loginStatus"|"bots.tools.cancelLogin") {
                    params.insert("_probeClient".into(), json!(key));
                }
                if method == "chat.prepareAttachment" {
                    params.insert("_pasteClient".into(),json!(key));
                }
            }
            if !v["localCaller"].is_null() && !v["localCaller"].is_string() {
                tx.send(packet(id, Err(anyhow!("呼出元を確認してください"))))?;
                continue;
            }
            let job = Job {
                id,
                local_caller: v["localCaller"].as_str().map(str::to_owned),
                method,
                params: v["params"].take(),
                out: tx.clone(),
            };
            if matches!(job.method.as_str(), "machine.call" | "machine.callChecked") {
                machines::dispatch(job, self.active.clone(), self.routes.clone(),probes.clone())?;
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
            let watching = job.watches_recovery();
            if !watching { self.active.fetch_add(1, Ordering::Relaxed); }
            if self.jobs.try_send(job).is_err() {
                if !watching { self.active.fetch_sub(1, Ordering::Relaxed); }
                tx.send(packet(id, Err(anyhow!("処理中の依頼が多すぎます"))))?;
            }
        }
    }
}

pub fn listen(db: Store, hc_exec: bool) -> Result<()> {
    let refresh=(!hc_exec && env::args_os().nth(2).is_some_and(|a|a=="--local-owner")).then(||db.root.clone());
    let listener = TcpListener::bind((LOOPBACK, 0))?;
    let port = listener.local_addr()?.port();
    let dir = db.root.join("updates");
    let path = db.root.join(".runtime").join(scope()?);
    let mut lan = None;
    lan::refresh(&db, &mut lan);
    let server = Arc::new(Server::new(db)?);
    let generation = if hc_exec { direct_runtime() } else { json!({"kind":"listener","id":uid()}) };
    OFFER_RUNTIME.set(generation).map_err(|_|anyhow!("常駐処理は起動済みです"))?;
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
        json!({"pid":std::process::id(),"port":port,"identity":server.identity,"token":server.token,"offerRuntime":offer_runtime()})
    );
    io::stdout().flush()?;
    if let Some(root)=refresh {
        let _=thread::Builder::new().name("pod-skills".into()).spawn(move||guides::refresh_global(&root));
    }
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
            store::composer::expire_pastes(None);
            server.broadcast(json!({"event":"ping","revision":revision}));
        }
        // Backoff alone must not keep an abandoned listener alive forever.
        // Stop retries first, then let the worker unwind before exiting.
        let clients = server.clients.lock().unwrap();
        let writes = &server.group_delivery.flights.writes;
        let active = server.active.load(Ordering::Relaxed);
        if !clients.is_empty() || active > writes.waiting() {
            last = Instant::now();
        } else if last.elapsed() > IDLE {
            writes.stop();
            if active == 0 { break; }
        }
    }
    server.exits.close();
    if !hc_exec && let Ok(f) = platform::read_regular(&path, true)
        && let Ok(info) = serde_json::from_reader::<_, V>(f.take(4096))
        && info["identity"] == server.identity
    {
        let _ = fs::remove_file(path);
    }
    Ok(())
}
