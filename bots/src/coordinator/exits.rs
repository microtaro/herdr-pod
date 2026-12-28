//! Only active plans own this subscription. An hc event is a hint, never
//! permission to fail a dispatch at an address now occupied by someone else.
use super::*;
use std::sync::mpsc::{self, TryRecvError};

pub(super) struct Watch {
    child: std::process::Child,
    changed: mpsc::Receiver<()>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn subscribe() -> Result<Watch> {
    let mut child = Command::new("hc")
        .args(["events", "--json", "--label", "bots_reload=1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let pipe = child.stdout.take().context("hc events")?;
    let (send, changed) = mpsc::sync_channel(1);
    thread::spawn(move || {
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            // hc starts with a snapshot, covering exits before the listener
            // connected. Coalesce bursts without retaining command data.
            if !line.contains("finished") {
                continue;
            }
            let Ok(frame) = serde_json::from_str::<V>(&line) else {
                continue;
            };
            if frame["params"]["type"] == "finished" || frame["terminals"].is_array() {
                let _ = send.try_send(());
            }
        }
    });
    Ok(Watch { child, changed })
}

pub(super) fn observe(db: &Store, invocation: &str, watch: &mut Option<Watch>) -> Result<()> {
    if watch.is_none() {
        *watch = Some(subscribe()?);
    }
    match watch.as_ref().unwrap().changed.try_recv() {
        Err(TryRecvError::Empty) => return Ok(()),
        Err(TryRecvError::Disconnected) => {
            *watch = None;
            return Ok(());
        }
        Ok(()) => (),
    }
    let rows = db.rows(
        "SELECT c.id,c.token FROM chats c JOIN dispatches d ON d.worker=c.id
        JOIN items i ON i.id=d.item JOIN scheduled_plans r ON r.id=i.run
        WHERE r.invocation=? AND d.state='running'
        AND c.address IS NOT NULL AND c.closed=0 AND c.kind='worker'",
        [invocation],
    )?;
    for seen in rows {
        let id = seen.s("id");
        let mut fx = Effects::default();
        {
            let _lock = runtime::lock(db, id)?;
            let c = db.chat(id)?;
            if c["token"] != seen["token"] {
                continue;
            }
            let Some(t) = runtime::owned_terminal(&c)? else {
                continue;
            };
            if t["state"] != "finished" {
                continue;
            }
            db.tx(true,||{
                if db.has("SELECT 1 FROM dispatches d JOIN items i ON i.id=d.item JOIN scheduled_plans r ON r.id=i.run
                    JOIN chats c ON c.id=d.worker WHERE d.worker=? AND c.token=? AND d.state='running'
                    AND r.invocation=?",params![id,c["token"],invocation])? {
                    runtime::interrupted(db,&c,Some(&t),&mut fx)?;
                }
                Ok(())
            })?;
        }
        for error in runtime::flush(db, fx) {
            eprintln!("{error}");
        }
    }
    Ok(())
}
