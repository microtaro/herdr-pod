//! A terminal that dies while Herdr stays open. Its turn used to run until
//! somebody operated the conversation, and the parent of a worker heard
//! nothing. Orca settles both on the exit itself: WorkerExitSettlement.
//! An hc event is only a hint. The exact terminal generation is checked again.
use super::*;
use std::process::{Child, Stdio};

#[derive(Default)]
struct Feed {
    closed: bool,
    child: Option<Child>,
}

/// hc writes its events into a pipe. It must not outlive this process.
#[derive(Clone, Default)]
pub(super) struct Exits(Arc<Mutex<Feed>>);

impl Exits {
    pub(super) fn close(&self) {
        let mut feed = self.0.lock().unwrap();
        feed.closed = true;
        if let Some(mut child) = feed.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    fn open(&self) -> Result<Option<impl io::Read + use<>>> {
        let mut feed = self.0.lock().unwrap();
        if let Some(mut old) = feed.child.take() {
            let _ = old.kill();
            let _ = old.wait();
        }
        if feed.closed {
            return Ok(None);
        }
        let mut child = std::process::Command::new("hc")
            .args(["events", "--json", "--label", "bots_reload=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let pipe = child.stdout.take();
        feed.child = Some(child);
        Ok(pipe)
    }
    pub(super) fn follow(&self, db: Store, flights: Arc<Flights>) {
        let feed = self.clone();
        let _ = thread::Builder::new().name("pod-exits".into()).spawn(move || {
            while flights.writes.owns_database() {
                match feed.open() {
                    Ok(None) => return,
                    Ok(Some(pipe)) => {
                        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                            for address in ended(&line) {
                                if let Err(error) = settle(&db, &flights.writes, &address) {
                                    eprintln!("終了した端末を片付けられませんでした。{error:#}");
                                }
                            }
                        }
                    }
                    Err(error) => eprintln!("端末の終了を監視できません。{error:#}"),
                }
                // The core restarted, or hc is missing. Its next list of
                // terminals also covers what ended in between.
                if !flights.writes.wait_for_recovery(5) {
                    return;
                }
            }
        });
    }
}

/// The terminals that a line reports as finished. The first line lists all.
fn ended(line: &str) -> Vec<String> {
    if !line.contains("finished") {
        return vec![];
    }
    let Ok(frame) = serde_json::from_str::<V>(line) else {
        return vec![];
    };
    if let Some(list) = frame["terminals"].as_array() {
        return list.iter().filter(|t| t["state"] == "finished")
            .map(|t| t.s("address").to_owned()).collect();
    }
    let event = &frame["params"];
    if event["type"] != "finished" {
        return vec![];
    }
    event["terminal"].as_str().map(str::to_owned).into_iter().collect()
}

fn settle(db: &Store, writes: &runtime::GroupWrites, address: &str) -> Result<()> {
    let rows = db.rows("SELECT id,token FROM chats WHERE address=? AND token IS NOT NULL AND closed=0", [address])?;
    for seen in rows {
        let id = seen.s("id");
        let mut fx = Effects::default();
        {
            let _lock = runtime::lock(db, id)?;
            ensure!(writes.owns_database(), "保存先が閉じられました");
            let c = db.chat(id)?;
            if c["token"] != seen["token"] || c["address"] != address || c.yes("closed")
                || workers::launch_unknown(db, id)? || dock::closing::pending(db, id)?
            {
                continue;
            }
            let Some(term) = runtime::owned_terminal(&c)?.filter(|t| t["state"] == "finished") else {
                continue;
            };
            restart::ownership::resolve(db, &c)?;
            runtime::delivery_transaction(db, Some(writes), &mut fx, |stage| {
                let fresh = db.chat(id)?;
                if fresh["token"] != c["token"] {
                    return Ok(());
                }
                let lost = runtime::interrupted(db, &fresh, Some(&term), stage)?;
                // What waited behind a lost personal turn stays held for the
                // owner. Other mail needs a new terminal.
                if (lost == 0 || !matches!(c.s("kind"), "home" | "chat"))
                    && db.ready(&fresh).is_ok()
                    && db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='queued'", [id])?
                {
                    stage.wake.push(id.into());
                }
                Ok(())
            })?;
        }
        for error in runtime::flush_room(db, fx) {
            eprintln!("{error}");
        }
    }
    Ok(())
}

#[test]
fn finished_terminals_come_from_the_list_and_from_events() {
    let list = json!({"seq":1,"terminals":[{"address":"t1","state":"finished"},{"address":"t2","state":"live"}]});
    assert_eq!(ended(&list.to_string()), ["t1"]);
    let event = |kind: &str| json!({"method":"event","params":{"type":kind,"terminal":"t3","data":{"reason":"killed"}}}).to_string();
    assert_eq!(ended(&event("finished")), ["t3"]);
    assert!(ended(&event("created")).is_empty());
    assert!(ended("finished").is_empty());
}
