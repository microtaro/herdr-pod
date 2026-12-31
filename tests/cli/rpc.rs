//! --runtime reuses one live production connection per isolated case.
//! Keep the child handle so the test never has to stop a user's listener.
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

pub struct Client {
    _server: Process,
    reader: BufReader<TcpStream>,
    next: u64,
    pending: BTreeMap<u64, V>,
}

fn line(reader: &mut impl BufRead) -> String {
    let mut s = String::new();
    reader.read_line(&mut s).unwrap();
    assert!(s.ends_with('\n'), "unexpected end of RPC stream");
    s.pop();
    s
}
impl Client {
    pub fn disconnect(self) -> Process {
        self._server
    }

    pub fn crash(&mut self) {
        self._server.0.kill().unwrap();
        self._server.0.wait().unwrap();
    }
    pub fn new(lab: &Lab) -> Self {
        let mut server = Process(lab.command(CLI).arg("runtime-listen").spawn().unwrap());
        let info: V =
            serde_json::from_str(&line(&mut BufReader::new(server.0.stdout.take().unwrap())))
                .unwrap();
        assert_eq!(info["pid"], server.0.id());
        let port = u16::try_from(info["port"].as_u64().unwrap()).unwrap();
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_nodelay(true).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        assert!(line(&mut reader) == text(&info["identity"]));
        writeln!(reader.get_mut(), "{}", text(&info["token"])).unwrap();
        let hello: V = serde_json::from_str(&line(&mut reader)).unwrap();
        assert_eq!(hello["ready"], true);
        assert_eq!(hello["pid"], server.0.id());
        Self {
            _server: server,
            reader,
            next: 0,
            pending: BTreeMap::new(),
        }
    }
    pub fn send(&mut self, op: &str, p: V) -> u64 {
        self.next += 1;
        let frame = json!({"id":self.next,"method":op,"params":p}).to_string();
        writeln!(self.reader.get_mut(), "{frame}")
            .unwrap_or_else(|e| panic!("RPC {op} #{}: {e}", self.next));
        self.next
    }
    pub fn finish(&mut self, id: u64, seconds: u64) -> (bool, V) {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            if let Some(mut frame) = self.pending.remove(&id) {
                if let Some(v) = frame.get_mut("error") {
                    return (false, json!({"error":v}));
                }
                assert!(frame.get("result").is_some());
                return (true, frame["result"].take());
            }
            self.reader
                .get_ref()
                .set_read_timeout(Some(deadline.saturating_duration_since(Instant::now())))
                .unwrap();
            let frame: V = serde_json::from_str(&line(&mut self.reader)).unwrap();
            match frame["event"].as_str() {
                Some("ping") => writeln!(self.reader.get_mut(), "pong").unwrap(),
                Some("bots.changed") => assert!(frame["revision"].is_string()),
                _ => {
                    let rid = frame["id"].as_u64().unwrap();
                    assert!(rid <= self.next && self.pending.insert(rid, frame).is_none());
                }
            }
        }
    }
}
