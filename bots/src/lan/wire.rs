//! Both owners pin the other public key before any content is exchanged.
//! No early data, user content is sent only in transport mode.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use std::io::Read;
const MAGIC: &[u8] = b"herdr-pod/lan/1";
const PATTERN: &str = "Noise_KK_25519_ChaChaPoly_SHA256";
const MAX: usize = 54 * 1024;
const TTL: Duration = Duration::from_secs(5);

pub(super) fn decode(value: &str) -> Result<[u8; 32]> {
    let bytes: [u8; 32] = B64
        .decode(value)?
        .try_into()
        .ok()
        .context("公開コードの長さが違います")?;
    ensure!(
        B64.encode(bytes) == value && bytes != [0; 32],
        "公開コードを確認してください"
    );
    Ok(bytes)
}
fn key_file(db: &Store) -> PathBuf {
    db.root.join(".lan-key")
}
fn read_key(db: &Store) -> Result<[u8; 64]> {
    let mut key = [0; 64];
    let mut file = platform::read_regular(&key_file(db), true)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = file.metadata()?;
        ensure!(
            m.mode() & 0o077 == 0 && m.uid() == unsafe { libc::geteuid() },
            "LAN 鍵の所有者と権限を確認してください"
        );
    }
    ensure!(file.metadata()?.len() == 64, "LAN 鍵が不正です");
    file.read_exact(&mut key)?;
    Ok(key)
}
pub(super) fn identity(db: &Store, prior: &str) -> Result<String> {
    let path = key_file(db);
    if !path.try_exists()? && prior.is_empty() {
        let k = snow::Builder::new(PATTERN.parse()?).generate_keypair()?;
        let mut f = platform::private_file(&path, false)?;
        f.write_all(&k.private)?;
        f.write_all(&k.public)?;
        f.sync_all()?;
    }
    let public = B64.encode(&read_key(db)?[32..]);
    ensure!(
        prior.is_empty() || prior == public,
        "LAN 鍵と保存した公開コードが一致しません"
    );
    Ok(public)
}
struct Link {
    stream: TcpStream,
    until: Instant,
}
impl Link {
    fn deadline(&self) -> Result<Duration> {
        let left = self.until.saturating_duration_since(Instant::now());
        ensure!(!left.is_zero(), "接続が時間切れです");
        Ok(left)
    }
    fn read(&mut self, mut dst: &mut [u8]) -> Result<()> {
        while !dst.is_empty() {
            self.stream.set_read_timeout(Some(self.deadline()?))?;
            let n = self.stream.read(dst)?;
            ensure!(n > 0, "切断されました");
            dst = &mut dst[n..];
        }
        Ok(())
    }
    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.stream.set_write_timeout(Some(self.deadline()?))?;
        self.stream.write_all(bytes)?;
        Ok(())
    }
    fn frame(&mut self, limit: usize) -> Result<Vec<u8>> {
        let mut size = [0; 2];
        self.read(&mut size)?;
        let n = u16::from_be_bytes(size) as usize;
        ensure!((16..=limit).contains(&n), "受信長が不正です");
        let mut buf = vec![0; n];
        self.read(&mut buf)?;
        Ok(buf)
    }
    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        ensure!(bytes.len() <= MAX, "送信長が不正です");
        self.write(&(bytes.len() as u16).to_be_bytes())?;
        self.write(bytes)
    }
    fn handshake(
        &mut self,
        client: bool,
        private: &[u8],
        remote: &[u8],
    ) -> Result<snow::TransportState> {
        let builder = snow::Builder::new(PATTERN.parse()?)
            .prologue(MAGIC)?
            .local_private_key(private)?
            .remote_public_key(remote)?;
        let mut state = if client {
            builder.build_initiator()?
        } else {
            builder.build_responder()?
        };
        let mut buffer = [0; 256];
        for sending in [client, !client] {
            if sending {
                let n = state.write_message(&[], &mut buffer)?;
                self.put(&buffer[..n])?;
            } else {
                let packet = self.frame(buffer.len())?;
                ensure!(
                    state.read_message(&packet, &mut buffer)? == 0,
                    "最初のデータは空にしてください"
                );
            }
        }
        Ok(state.into_transport_mode()?)
    }
    fn send(&mut self, state: &mut snow::TransportState, value: &V) -> Result<()> {
        let bytes = serde_json::to_vec(value)?;
        let mut buf = vec![0; bytes.len() + 16];
        let n = state.write_message(&bytes, &mut buf)?;
        self.put(&buf[..n])
    }
    fn value(&mut self, state: &mut snow::TransportState) -> Result<V> {
        let bytes = self.frame(MAX)?;
        let mut buf = vec![0; bytes.len()];
        let n = state.read_message(&bytes, &mut buf)?;
        Ok(serde_json::from_slice(&buf[..n])?)
    }
    fn get(&mut self, state: &mut snow::TransportState) -> Result<V> {
        let v = self.value(state)?;
        ensure!(
            v.as_object()
                .is_some_and(|o| o.len() == 2 && o.contains_key("post") && o.contains_key("ack")),
            "受信形式が違います"
        );
        Ok(v)
    }
    // Version 1 ends after the third frame. Never put a directed request in
    // that exchange: an older peer must not display it as personal mail.
    fn more(&mut self) -> Result<bool> {
        self.stream.set_read_timeout(Some(self.deadline()?))?;
        match self.stream.peek(&mut [0u8; 1]) {
            Ok(n) => Ok(n != 0),
            Err(e) if closed(&e) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
    fn directed(
        &mut self,
        db: &Store,
        id: &str,
        client: bool,
        state: &mut snow::TransportState,
    ) -> Result<()> {
        let hello = json!({"lan":2});
        if client {
            if !self.more()? {
                return targets::legacy(db, id);
            }
            ensure!(self.value(state)? == hello, "宛先の形式を確認してください");
            let offer = targets::offer(db, id)?;
            self.send(state, &offer)?;
            let response = self.value(state)?;
            targets::confirm(db, id, &offer, &response["ack"])?;
            let ack = targets::receive_offer(db, id, &response["offer"])?;
            self.send(state, &ack)?;
        } else {
            if let Err(e) = self.send(state, &hello) {
                if e.downcast_ref::<std::io::Error>().is_some_and(closed) {
                    return targets::legacy(db, id);
                }
                return Err(e);
            }
            if !self.more()? {
                return targets::legacy(db, id);
            }
            let ack = targets::receive_offer(db, id, &self.value(state)?)?;
            let offer = targets::offer(db, id)?;
            self.send(state, &json!({"ack":ack,"offer":offer}))?;
            targets::confirm(db, id, &offer, &self.value(state)?)?;
        }
        Ok(())
    }
}

fn closed(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(e.kind(), ConnectionReset | ConnectionAborted | BrokenPipe)
}

pub(super) fn exchange(db: &Store, stream: TcpStream, dial: Option<&V>) -> Result<String> {
    exchange_inner(db, stream, dial, true)
}

#[cfg(test)]
pub(super) fn legacy_exchange(db: &Store, stream: TcpStream, dial: Option<&V>) -> Result<String> {
    exchange_inner(db, stream, dial, false)
}

fn exchange_inner(
    db: &Store,
    stream: TcpStream,
    dial: Option<&V>,
    extended: bool,
) -> Result<String> {
    stream.set_nodelay(true)?;
    let mut link = Link {
        stream,
        until: Instant::now() + TTL,
    };
    let cfg = config(db)?;
    ensure!(cfg.yes("enabled"), "LAN オフ");
    let key = read_key(db)?;
    ensure!(
        B64.encode(&key[32..]) == cfg["public"],
        "公開コードが変わりました"
    );
    let mut remote = [0; 32];
    let id = if let Some(c) = dial {
        remote = decode(c.s("public"))?;
        link.write(MAGIC)?;
        link.write(&key[32..])?;
        c.s("id").to_owned()
    } else {
        let mut header = [0; MAGIC.len()];
        link.read(&mut header)?;
        ensure!(header == MAGIC, "形式が違います");
        link.read(&mut remote)?;
        let peer = db.one(
            "SELECT id FROM lan_contacts WHERE enabled=1 AND public=?",
            [B64.encode(remote)],
        )?;
        peer.s("id").to_owned()
    };
    let mut state = link.handshake(dial.is_some(), &key[..32], &remote)?;
    if dial.is_some() {
        let out = pending(db, &id)?;
        link.send(&mut state, &json!({"post":out,"ack":null}))?;
        let packet = link.get(&mut state)?;
        receipt(db, &id, &out, &packet["ack"])?;
        if !packet["post"].is_null() {
            receive(db, &id, &packet["post"])?;
        }
        link.send(&mut state, &json!({"post":null,"ack":packet["post"]["id"]}))?;
    } else {
        let packet = link.get(&mut state)?;
        ensure!(packet["ack"].is_null(), "受信確認の順序が違います");
        if !packet["post"].is_null() {
            receive(db, &id, &packet["post"])?;
        }
        let out = pending(db, &id)?;
        link.send(&mut state, &json!({"post":out,"ack":packet["post"]["id"]}))?;
        let done = link.get(&mut state)?;
        ensure!(done["post"].is_null(), "終了形式が違います");
        receipt(db, &id, &out, &done["ack"])?;
    }
    if extended {
        link.directed(db, &id, dial.is_some(), &mut state)?;
    }
    Ok(id)
}
