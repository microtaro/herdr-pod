//! Synchronous, direct WinHTTP calls. No system credentials, automatic
//! redirects, cookies, proxy authentication, shell or scratch files.
use super::*;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};
type Raw = *mut c_void;
#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> Raw;
    fn WinHttpConnect(session: Raw, host: *const u16, port: u16, reserved: u32) -> Raw;
    fn WinHttpOpenRequest(
        connection: Raw,
        method: *const u16,
        path: *const u16,
        version: *const u16,
        referrer: *const u16,
        accept: *const *const u16,
        flags: u32,
    ) -> Raw;
    fn WinHttpSetOption(request: *const c_void, option: u32, data: *const c_void, size: u32)
    -> i32;
    fn WinHttpSetTimeouts(handle: Raw, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    fn WinHttpSendRequest(
        handle: Raw,
        headers: *const u16,
        length: u32,
        body: *const c_void,
        size: u32,
        total: u32,
        context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(handle: Raw, reserved: Raw) -> i32;
    fn WinHttpQueryHeaders(
        handle: Raw,
        level: u32,
        name: *const u16,
        buffer: Raw,
        size: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpReadData(handle: Raw, buffer: Raw, size: u32, read: *mut u32) -> i32;
    fn WinHttpCloseHandle(handle: Raw) -> i32;
}
struct Handle(Raw);
impl Handle {
    fn new(raw: Raw) -> Reply<Self> {
        if raw.is_null() {
            return Err(error());
        }
        Ok(Self(raw))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn error() -> u16 {
    if io::Error::last_os_error().raw_os_error() == Some(12002) {
        504
    } else {
        502
    }
}
fn check(success: i32) -> Reply<()> {
    if success != 0 { Ok(()) } else { Err(error()) }
}

pub(super) fn forward(
    grant: &Grant,
    incoming: &Incoming,
    body: &[u8],
    client: &mut TcpStream,
) -> Reply<()> {
    let mut headers = String::new();
    for (key, value) in &incoming.headers {
        headers.push_str(&format!("{key}: {value}\r\n"));
    }
    let headers = wide(&headers);
    let method = wide(&incoming.method);
    let timeout = if incoming.method == "POST" {
        300_000
    } else {
        30_000
    };
    let start = Instant::now();
    let mut url = incoming.route.url.clone();
    // All arguments point to live buffers until the synchronous call returns.
    // Handles are destroyed in request, connection, session order on every exit.
    let session =
        Handle::new(unsafe { WinHttpOpen(wide("herdr-bots").as_ptr(), 1, null(), null(), 0) })?;
    for hops in 0..=5 {
        let (host, port, path, tls) = destination(&url).map_err(|_| 502u16)?;
        let remaining = timeout - start.elapsed().as_millis() as i32;
        if remaining <= 0 {
            return Err(504);
        }
        let mut buffer = vec![0u16; MAX_HEAD / 2];
        let mut size = MAX_HEAD as u32;
        let connection;
        let request;
        unsafe {
            check(WinHttpSetTimeouts(
                session.0, 10_000, 10_000, 30_000, remaining,
            ))?;
            connection = Handle::new(WinHttpConnect(session.0, wide(&host).as_ptr(), port, 0))?;
            request = Handle::new(WinHttpOpenRequest(
                connection.0,
                method.as_ptr(),
                wide(&path).as_ptr(),
                null(),
                null(),
                null(),
                if tls { 0x00800000 } else { 0 },
            ))?;
            // WINHTTP_OPTION_DISABLE_FEATURE. Reject the request if even one
            // of cookies, redirects or automatic authentication cannot be disabled.
            let disabled = 1u32 | 2 | 4;
            check(WinHttpSetOption(
                request.0,
                63,
                (&disabled as *const u32).cast(),
                4,
            ))?;
            if !grant.valid(incoming.route.dedicated) {
                return Err(404);
            }
            check(WinHttpSendRequest(
                request.0,
                headers.as_ptr(),
                (headers.len() - 1) as u32,
                if body.is_empty() {
                    null()
                } else {
                    body.as_ptr().cast()
                },
                body.len() as u32,
                body.len() as u32,
                0,
            ))?;
            check(WinHttpReceiveResponse(request.0, null_mut()))?;
            check(WinHttpQueryHeaders(
                request.0,
                22,
                null(),
                buffer.as_mut_ptr().cast(),
                &mut size,
                null_mut(),
            ))?;
        }
        if !grant.valid(incoming.route.dedicated) {
            return Err(404);
        }
        if start.elapsed().as_millis() > timeout as u128 {
            return Err(504);
        }
        let raw = String::from_utf16(&buffer[..size as usize / 2]).map_err(|_| 502u16)?;
        let mut lines = raw.split("\r\n");
        let status = lines
            .next()
            .and_then(|v| v.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|status| (200..600).contains(status))
            .ok_or(502u16)?;
        let mut location = None;
        let mut output = Fields::new();
        for row in lines.take_while(|v| !v.is_empty()) {
            let (key, value) = row.split_once(':').ok_or(502u16)?;
            if value.contains(char::is_control) {
                return Err(502);
            }
            match key.to_ascii_lowercase().as_str() {
                "location" if location.is_none() => location = Some(value.trim()),
                "location" => return Err(502),
                "content-type" | "mcp-session-id" | "mcp-protocol-version" | "retry-after" => {
                    output.insert(key.to_owned(), value.trim().to_owned());
                }
                _ => {}
            }
        }
        if (300..400).contains(&status) {
            url = redirect(&incoming.route.url, status, location.ok_or(502u16)?, hops)?;
            continue;
        }
        if status >= 400 {
            return Err(response_status(status));
        }
        let mut head = format!("HTTP/1.1 {status} OK\r\nConnection: close\r\n");
        for (name, value) in output {
            if incoming.route.reflected(value.as_bytes()) {
                return Err(502);
            }
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        if client.write_all(head.as_bytes()).is_err() {
            return Ok(());
        }
        // Once the response has started, failure can only close this stream.
        let mut part = [0; 16384];
        let mut pending = Vec::new();
        let mut checked = Instant::now();
        loop {
            let mut read = 0;
            if unsafe {
                WinHttpReadData(
                    request.0,
                    part.as_mut_ptr().cast(),
                    part.len() as u32,
                    &mut read,
                )
            } == 0
            {
                break;
            }
            if grant.revoked.load(Ordering::Acquire) {
                break;
            }
            if checked.elapsed() >= Duration::from_millis(250) {
                if !grant.valid(incoming.route.dedicated) {
                    break;
                }
                checked = Instant::now();
            }
            pending.extend_from_slice(&part[..read as usize]);
            if incoming.route.reflected(&pending) {
                break;
            }
            let count = if read == 0 || pending.ends_with(b"\n") {
                pending.len()
            } else {
                pending.len().saturating_sub(incoming.route.longest())
            };
            if client.write_all(&pending[..count]).is_err() || read == 0 {
                break;
            }
            pending.drain(..count);
        }
        return Ok(());
    }
    Err(502)
}
