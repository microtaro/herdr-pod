//! Native notifications include changes made by hc terminals outside this process.
//! Recheck the revision on timeout as well (coalesced events and missing watches).
use super::*;

#[cfg(target_os = "linux")]
pub struct Watch(Option<fs::File>);
#[cfg(target_os = "linux")]
impl Watch {
    pub fn new(dir: &Path) -> Self {
        use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
        let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
            return Self(None);
        };
        // SAFETY: the descriptor is owned by File and path remains alive through the call.
        unsafe {
            let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            if fd < 0 {
                return Self(None);
            }
            let file = fs::File::from_raw_fd(fd);
            let wd = libc::inotify_add_watch(
                fd,
                path.as_ptr(),
                libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE,
            );
            Self((wd >= 0).then_some(file))
        }
    }
    pub fn wait(&mut self) {
        use std::os::fd::AsRawFd;
        if let Some(file) = self.0.as_mut() {
            let mut event = libc::pollfd {
                fd: file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: event is one live pollfd, and only this thread reads the watch.
            let ret = unsafe { libc::poll(&mut event, 1, 2000) };
            if ret == 0 {
                return;
            }
            if ret > 0 && file.read(&mut [0; 4096]).is_ok_and(|n| n > 0) {
                return;
            }
            self.0 = None;
        }
        thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::os::windows::{ffi::OsStrExt, io::RawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FindFirstChangeNotificationW(path: *const u16, subtree: i32, filter: u32) -> RawHandle;
        fn FindNextChangeNotification(handle: RawHandle) -> i32;
        fn FindCloseChangeNotification(handle: RawHandle) -> i32;
        fn WaitForSingleObject(handle: RawHandle, timeout: u32) -> u32;
    }

    pub struct Watch(Option<RawHandle>);
    impl Watch {
        pub fn new(dir: &Path) -> Self {
            let path: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
            // FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE
            let h = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 0, 0x11) };
            Self((!h.is_null() && h as isize != -1).then_some(h))
        }
        pub fn wait(&mut self) {
            if let Some(h) = self.0 {
                // Rearm before reading the revision, so a simultaneous rename is observed.
                unsafe {
                    match WaitForSingleObject(h, 2000) {
                        258 => return,
                        0 if FindNextChangeNotification(h) != 0 => return,
                        _ => {
                            FindCloseChangeNotification(h);
                            self.0 = None;
                        }
                    }
                }
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
    impl Drop for Watch {
        fn drop(&mut self) {
            if let Some(h) = self.0.take() {
                unsafe {
                    FindCloseChangeNotification(h);
                }
            }
        }
    }
}
#[cfg(windows)]
pub use windows::Watch;

#[cfg(not(any(target_os = "linux", windows)))]
pub struct Watch;
#[cfg(not(any(target_os = "linux", windows)))]
impl Watch {
    pub fn new(_: &Path) -> Self {
        Self
    }
    pub fn wait(&mut self) {
        thread::sleep(Duration::from_millis(200))
    }
}
