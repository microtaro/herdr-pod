//! Connection-owned streams and one-shot cursor waits share a listener.
//! Waiting for a Worker must never occupy a command worker or a read transaction.
use super::*;
use std::collections::HashMap;
use std::sync::mpsc::RecvTimeoutError;

pub(super) fn handles(method: &str) -> bool {
    matches!(
        method,
        "orchestration.workerApprovalsSubscribe"
            | "orchestration.workerDockSubscribe"
            | "orchestration.workerApprovalsUnsubscribe"
    )
}

enum Event {
    Request(String, Job, bool),
    Changed,
    Close(String),
}

pub(super) struct Hub(SyncSender<Event>);
impl Hub {
    pub(super) fn new(root: &Path) -> Result<Self> {
        let db = Store::open(root)?;
        let (tx, rx) = mpsc::sync_channel(32);
        thread::spawn(move || run(&db, rx));
        Ok(Self(tx))
    }
    pub(super) fn request(&self, key: &str, job: Job, stream: bool) -> Result<()> {
        self.0
            .send(Event::Request(key.to_owned(), job, stream))
            .map_err(|_| anyhow!("購読処理が終了しました"))
    }
    pub(super) fn changed(&self) {
        let _ = self.0.try_send(Event::Changed);
    }
    pub(super) fn close(&self, key: &str) {
        let _ = self.0.send(Event::Close(key.to_owned()));
    }
}

struct Watch {
    key: String,
    job: Job,
    id: String,
    channel: &'static str,
    deadline: Instant,
    stream: bool,
    first: bool,
    expiry: Option<i64>,
}
impl Watch {
    fn emit(&mut self, db: &Store) -> Result<bool> {
        let view = queries::observation(db, &self.id, self.channel, &self.job.params)?;
        let end = view.yes("ended");
        self.expiry = view["data"]["nextExpiry"].as_i64();
        if self.stream {
            if self.first || end || view.yes("changed") {
                let frame = if self.first {
                    packet(self.job.id, Ok(view.clone()))
                } else {
                    json!({"event":"subscription","id":self.job.id,"subscriptionId":self.id,"frames":view["frames"],"cursor":view["cursor"],"ended":end}).to_string()
                };
                ensure!(frame.len() <= LIMIT, "購読の応答が8 MiBを超えました");
                self.job.out.send(frame)?;
                self.first = false;
                self.job.params["cursor"] = view["cursor"].clone();
            }
            if !end && Instant::now() >= self.deadline {
                db.exec(
                    "UPDATE subscriptions SET expires=? WHERE id=?",
                    params![now() + 120000, self.id],
                )?;
                self.deadline = Instant::now() + Duration::from_secs(60);
            }
            Ok(!end)
        } else if end || view.yes("changed") || Instant::now() >= self.deadline {
            let frame = packet(self.job.id, Ok(view));
            ensure!(frame.len() <= LIMIT, "購読の応答が8 MiBを超えました");
            self.job.out.send(frame)?;
            Ok(false)
        } else {
            Ok(true)
        }
    }
}

fn run(db: &Store, rx: mpsc::Receiver<Event>) {
    let mut pending: Vec<Watch> = vec![];
    let mut owners = HashMap::<String, String>::new();
    // Direct CLI writes can bypass host events. data_version is a cheap check
    // for external commits, without rebuilding the views when nothing changed.
    let version = || {
        db.conn
            .query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .ok()
    };
    let mut last = version();
    loop {
        let next = if pending.is_empty() {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            let until = pending.iter().map(|w| w.deadline).min().unwrap();
            rx.recv_timeout(
                until
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(200)),
            )
        };
        match next {
            Ok(Event::Request(key, mut job, stream)) => {
                let registration = (|| {
                    let mut p = owner_params(db, &job.method, job.params.take())?;
                    if job.method.ends_with("Unsubscribe")
                        && let Some(watch) = pending.iter().find(|w| w.key==key && w.stream
                            && w.channel.ends_with("Approvals") && w.job.id.to_string()==p["subscription"])
                    {
                        p["subscription"] = json!(watch.id);
                    }
                    if let Some(id) = p["subscription"].as_str() {
                        ensure!(
                            owners.get(id).is_none_or(|owner| owner == &key),
                            "別の接続の購読です"
                        );
                    }
                    if job.method.ends_with("Unsubscribe") {
                        let result = queries::subscribe(db, &job.method, &p)?;
                        owners.remove(p.s("subscription"));
                        job.out.send(packet(job.id, Ok(result)))?;
                        return Ok(None);
                    }
                    let (id, channel) = queries::register(db, &job.method, &p)?;
                    let wait = if stream {
                        Duration::from_secs(60)
                    } else {
                        Duration::from_millis(p.n("waitMs").clamp(0, 30000) as u64)
                    };
                    job.params = p;
                    Ok(Some((id, channel, wait)))
                })();
                match registration {
                    Ok(Some((id, channel, wait))) => {
                        owners.insert(id.clone(), key.clone());
                        pending.push(Watch {
                            key,
                            job,
                            id,
                            channel,
                            deadline: Instant::now() + wait,
                            stream,
                            first: true,
                            expiry: None,
                        });
                    }
                    Ok(None) => (),
                    Err(e) => {
                        let _ = job.out.send(packet(job.id, Err(e)));
                        continue;
                    }
                }
            }
            Ok(Event::Close(key)) => {
                pending.retain(|w| w.key != key);
                owners.retain(|id, owner| {
                    if *owner != key {
                        return true;
                    }
                    let _ = db.exec("DELETE FROM subscriptions WHERE id=?", [id]);
                    false
                });
                continue;
            }
            Ok(Event::Changed) => (),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let current = version();
                if current.is_some()
                    && last == current
                    && pending.iter().all(|w| w.deadline > Instant::now() && w.expiry.is_none_or(|at| at>now()))
                {
                    continue;
                }
                last = current;
            }
        }
        pending.retain_mut(|watch| match watch.emit(db) {
            Ok(keep) => keep,
            Err(e) => {
                let _ = watch.job.out.send(packet(watch.job.id, Err(e)));
                owners.remove(&watch.id);
                let _ = db.exec("DELETE FROM subscriptions WHERE id=?", [&watch.id]);
                false
            }
        });
    }
}
