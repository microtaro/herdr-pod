//! A live hc child only needs to know that its SQLite queue changed.
//! Keep hc for ownership, terminals, starts, stops and compatibility with older children.
//! The additional FD has no pathname or data protocol. Only one byte is ever sent.
use super::*;
use std::os::{
    fd::AsRawFd,
    linux::net::SocketAddrExt,
    unix::net::{SocketAddr, UnixDatagram},
};

fn address(token: &str) -> io::Result<SocketAddr> {
    SocketAddr::from_abstract_name(format!("herdr-bots-{}", hash(token)))
}

pub fn notify(token: &str) -> bool {
    let send = || -> io::Result<usize> {
        let client = UnixDatagram::unbound()?;
        client.set_nonblocking(true)?;
        client.send_to_addr(&[1], &address(token)?)
    };
    matches!(send(), Ok(1))
}
pub enum Event {
    Ready,
    Closed,
    Elapsed,
}
pub struct Listener(Option<UnixDatagram>);
impl Listener {
    #[cfg(test)]
    pub(crate) fn take_notification(&self) -> io::Result<bool> {
        // The test runner's stdin may be closed, so inspect only the socket.
        match self.0.as_ref().expect("wake socket").recv(&mut [0]) {
            Ok(n) => Ok(n == 1),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn new(token: &str) -> Self {
        let bind = || -> io::Result<UnixDatagram> {
            let s = UnixDatagram::bind_addr(&address(token)?)?;
            s.set_nonblocking(true)?;
            Ok(s)
        };
        Self(bind().ok())
    }
    pub fn wait(&self, timeout: Option<Duration>) -> Result<Event> {
        let start = Instant::now();
        let fd = self.0.as_ref().map_or(-1, |s| s.as_raw_fd());
        let item = |fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut fds = [item(0), item(fd)];
        loop {
            let ms = timeout.map_or(-1, |t| {
                t.saturating_sub(start.elapsed())
                    .as_millis()
                    .min(i32::MAX as u128) as i32
            });
            // poll only borrows the two descriptors, for the duration of this call.
            let result = unsafe { libc::poll(fds.as_mut_ptr(), 2, ms) };
            if result < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err.into());
            }
            if result == 0 {
                return Ok(Event::Elapsed);
            }
            if fds[0].revents != 0 {
                let mut buf = [0u8; 256];
                // The terminal's stdin is a fallback wake signal, never a command.
                let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    return Ok(Event::Closed);
                }
                return Ok(Event::Ready);
            }
            if let Some(s) = &self.0
                && fds[1].revents & libc::POLLIN != 0
            {
                // The queue is authoritative. One pass covers every signal so far.
                while s.recv(&mut [0]).is_ok() {}
                return Ok(Event::Ready);
            }
        }
    }
}
#[test]
fn only_live_terminals_accept_notifications() {
    let token = uid();
    assert!(!notify(&token));
    let listener = Listener::new(&token);
    assert!(notify(&token));
    assert!(!notify(&uid()));
    assert_eq!(listener.0.as_ref().unwrap().recv(&mut [0]).unwrap(), 1);
    drop(listener);
    assert!(!notify(&token));
}
