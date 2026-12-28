//! Droid loads an existing session in a short-lived stream-jsonrpc process.
//! Its ACP connection is reused only after the helper has exited.
use super::*;
use std::io::Read;

const MAX_LINE: usize = 256 * 1024;
fn frame(input: &mut impl BufRead) -> Result<Option<V>> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = input
            .take((MAX_LINE + 1) as u64)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(None);
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if line.len() > MAX_LINE {
            input.skip_until(b'\n')?;
            let mut quoted = false;
            let mut escaped = false;
            let mut prefix = None;
            for (at, byte) in line.iter().copied().enumerate() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if quoted && byte == b'\\' {
                    escaped = true;
                    continue;
                }
                if byte == b'"' {
                    quoted = !quoted;
                    continue;
                }
                if !quoted
                    && matches!(byte, b'{' | b'[')
                    && line[..at].iter().any(|c| !c.is_ascii_whitespace())
                {
                    let mut raw = line[..at].to_vec();
                    raw.extend_from_slice(b"null}");
                    prefix = serde_json::from_slice::<V>(&raw).ok();
                    break;
                }
            }
            let msg = prefix.context("Droid から長すぎる応答を受け取りました")?;
            if msg["type"] == "notification" {
                continue;
            }
            ensure!(
                msg["type"] == "response"
                    && msg["id"] == "load"
                    && msg.get("result").is_some()
                    && msg.get("error").is_none(),
                "Droid から長すぎる応答を受け取りました"
            );
            return Ok(Some(msg));
        }
        if let Ok(msg) = serde_json::from_slice::<V>(&line)
            && msg["type"] == "response"
        {
            return Ok(Some(msg));
        }
    }
}

fn request(writer: &mut impl Write, id: &str, method: &str, params: V) -> Result<()> {
    writeln!(
        writer,
        "{}",
        json!({"jsonrpc":"2.0","factoryApiVersion":"1.0.0","factoryProtocolVersion":"1.365.0","type":"request","id":id,"method":method,"params":params})
    )?;
    writer.flush()?;
    Ok(())
}
fn exchange(child: &mut Child, session: &str, sink: &mut impl Sink) -> Result<()> {
    let mut input = child.stdin.take().context("Droid への接続がありません")?;
    let stdout = child
        .stdout
        .take()
        .context("Droid の応答を取得できません")?;
    let (tx, rx) = mpsc::sync_channel(4);
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let msg = frame(&mut reader);
            let stop = !matches!(msg, Ok(Some(_)));
            if tx.send(msg).is_err() || stop {
                break;
            }
        }
    });
    let start = Instant::now();
    request(
        &mut input,
        "load",
        "droid.load_session",
        json!({"sessionId":session}),
    )?;
    let mut loaded = false;
    loop {
        ensure!(
            start.elapsed() < Duration::from_secs(600),
            "Droid の要約が時間切れです"
        );
        sink.tick()?;
        let msg = match rx.recv_timeout(Duration::from_millis(80)) {
            Ok(item) => item?.context("Droid の要約中に接続が終了しました")?,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(_) => bail!("Droid の応答を読み取れません"),
        };
        if !loaded && msg["id"] == "load" {
            ensure!(msg["error"].is_null(), "Droid に保存した会話を開けません");
            request(&mut input, "compact", "droid.compact_session", json!({}))?;
            loaded = true;
        } else if loaded && msg["id"] == "compact" {
            ensure!(msg["error"].is_null(), "Droid が会話の要約に失敗しました");
            ensure!(
                msg["result"]["newSessionId"]
                    .as_str()
                    .is_none_or(|id| id == session),
                "Droid が要約を別の会話に移しました"
            );
            return Ok(());
        }
    }
}
pub(super) fn compact(session: &str, config: &V, sink: &mut impl Sink) -> Result<()> {
    ensure!(
        config["permission"] != "read",
        "読み取り専用の Droid では保存した会話を更新できません"
    );
    ensure!(!session.is_empty(), "Droid に保存した会話がありません");
    let cwd = config.s("cwd");
    let mut command = platform::command(agents::launch("droid").0);
    for k in API_KEYS {
        command.env_remove(k);
    }
    let mut child = command
        .current_dir(cwd)
        .args([
            "exec",
            "--input-format",
            "stream-jsonrpc",
            "--output-format",
            "stream-jsonrpc",
            "--cwd",
            cwd,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Droid の要約処理を起動できません")?;
    let result = exchange(&mut child, session, sink);
    for _ in 0..25 {
        if child.try_wait()?.is_some() {
            return result;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    child
        .wait()
        .context("Droid の要約処理の終了を確認できません")?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_session_load() -> Result<()> {
        let sample = "x".repeat(MAX_LINE + 10);
        let mut input = io::Cursor::new(format!(
            "{}\n{}\n{}\n",
            r#"{"type":"notification","data":{"content":""#.to_owned() + &sample + r#""}}"#,
            r#"{"type":"response","id":"load","result":{"data":""#.to_owned() + &sample + r#""}}"#,
            r#"{"type":"response","id":"compact","result":{"data":""#.to_owned()
                + &sample
                + r#""}}"#,
        ));
        assert_eq!(frame(&mut input)?.unwrap()["id"], "load");
        assert!(frame(&mut input).is_err());
        assert!(frame(&mut input)?.is_none());
        Ok(())
    }
}
