//! One auto-reset event per live chat. The queue in SQLite is authoritative,
//! so consecutive wake signals may coalesce. hc stdin remains the fallback.
use super::*;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(attrs: *const (), manual: i32, initial: i32, name: *const u16) -> RawHandle;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> RawHandle;
    fn SetEvent(handle: RawHandle) -> i32;
    fn WaitForSingleObject(handle: RawHandle, timeout: u32) -> u32;
}

fn name(token: &str) -> Vec<u16> {
    format!("Local\\herdr-bots-{}\0", hash(token))
        .encode_utf16()
        .collect()
}

pub fn notify(token: &str) -> bool {
    // EVENT_MODIFY_STATE, without inheritance. OpenEventW returns NULL on failure.
    let raw = unsafe { OpenEventW(2, 0, name(token).as_ptr()) };
    if raw.is_null() {
        return false;
    }
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    unsafe { SetEvent(event.as_raw_handle()) != 0 }
}

pub enum Event {
    Ready,
    Closed,
    Elapsed,
}
struct Signal {
    event: OwnedHandle,
    closed: AtomicBool,
}
pub struct Listener(io::Result<Arc<Signal>>);
impl Listener {
    pub fn new(token: &str) -> Self {
        let raw = unsafe { CreateEventW(std::ptr::null(), 0, 0, name(token).as_ptr()) };
        if raw.is_null() {
            return Self(Err(io::Error::last_os_error()));
        }
        let signal = Arc::new(Signal {
            event: unsafe { OwnedHandle::from_raw_handle(raw) },
            closed: AtomicBool::new(false),
        });
        // A terminal can signal focus or resize without readable text. Wait
        // for actual bytes separately so those events can't block the queue.
        #[cfg(not(test))]
        {
            use std::io::Read;
            let input = signal.clone();
            thread::spawn(move || {
                let mut buf = [0; 256];
                loop {
                    let closed = match io::stdin().read(&mut buf) {
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Ok(n) => n == 0,
                        Err(_) => true,
                    };
                    input.closed.store(closed, Ordering::Release);
                    unsafe {
                        SetEvent(input.event.as_raw_handle());
                    }
                    if closed {
                        break;
                    }
                }
            });
        }
        Self(Ok(signal))
    }
    pub fn wait(&self, timeout: Option<Duration>) -> Result<Event> {
        let signal = self.0.as_ref().map_err(|e| anyhow!("{e}"))?;
        let ms = timeout.map_or(u32::MAX, |t| {
            t.as_millis().min((u32::MAX - 1) as u128) as u32
        });
        match unsafe { WaitForSingleObject(signal.event.as_raw_handle(), ms) } {
            0 if signal.closed.load(Ordering::Acquire) => Ok(Event::Closed),
            0 => Ok(Event::Ready),
            258 => Ok(Event::Elapsed),
            _ => Err(io::Error::last_os_error().into()),
        }
    }
}

#[test]
fn only_the_named_chat_wakes_once() -> Result<()> {
    let token = uid();
    let wake = Listener::new(&token);
    assert!(!notify(&uid()));
    assert!(notify(&token));
    assert!(matches!(
        wake.wait(Some(Duration::from_secs(1)))?,
        Event::Ready
    ));
    assert!(matches!(
        wake.wait(Some(Duration::from_millis(10)))?,
        Event::Elapsed
    ));
    Ok(())
}
