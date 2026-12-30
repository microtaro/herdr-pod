//! A long check/ask must leave the command pool available to supply the answer.
//! Register before reading mail, coalesce wakes and disconnect with the socket.
use super::*;
use std::collections::HashMap;

type Pending = HashMap<String, (String, SyncSender<()>)>;

#[derive(Clone)]
pub(super) struct Waits {
    root: PathBuf,
    pending: Arc<Mutex<Pending>>,
}
impl Waits {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            pending: Default::default(),
        }
    }
    pub(super) fn handles(method: &str, params: &V) -> bool {
        match method {
            "orchestration.check" => params.yes("wait"),
            "orchestration.ask" => {
                params.yes("wait") || params["question"].is_string() || !params["resume"].is_null()
            }
            _ => false,
        }
    }
    pub(super) fn changed(&self) {
        for (_, wake) in self.pending.lock().unwrap().values() {
            let _ = wake.try_send(());
        }
    }
    pub(super) fn close(&self, key: &str) {
        self.pending.lock().unwrap().retain(|_, (k, _)| k != key);
    }
    pub(super) fn request(&self, key: &str, job: Job, active: &Arc<AtomicUsize>) -> Result<()> {
        let id = uid();
        let (wake, rx) = mpsc::sync_channel(1);
        {
            let mut pending = self.pending.lock().unwrap();
            if pending.len() >= 32 {
                drop(pending);
                job.out
                    .send(packet(job.id, Err(anyhow!("受信待ちが多すぎます"))))?;
                return Ok(());
            }
            pending.insert(id.clone(), (key.to_string(), wake));
        }
        let this = self.clone();
        let count = active.clone();
        active.fetch_add(1, Ordering::Relaxed);
        let ticket = id.clone();
        let launched = thread::Builder::new().spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut db = Store::open(&this.root)?;
                db.mail_wake = Some(rx);
                call_local(&db, &job.method, job.params, job.local_caller.as_deref())
            }))
            .unwrap_or_else(|_| Err(anyhow!("受信の待機に失敗しました")));
            this.pending.lock().unwrap().remove(&ticket);
            let _ = job.out.send(packet(job.id, result));
            count.fetch_sub(1, Ordering::Relaxed);
        });
        if launched.is_err() {
            self.pending.lock().unwrap().remove(&id);
            active.fetch_sub(1, Ordering::Relaxed);
        }
        launched?;
        Ok(())
    }
}
