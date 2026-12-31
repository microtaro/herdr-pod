//! First page is the newest tail. Follow-up reads move forward from the
//! verified prefix, independent of scrolling back through the chat history.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as URL};
use sha2::{Digest, Sha256};
const MAX_POSITION: i64 = 9_007_199_254_740_991;
fn decode(input: &V, id: &str) -> Result<V> {
    if input.is_null() {
        return Ok(V::Null);
    }
    if let Some(n) = input
        .as_i64()
        .or_else(|| {
            input
                .as_str()
                .filter(|s| s.bytes().all(|c| c.is_ascii_digit()))
                .and_then(|s| s.parse::<i64>().ok())
        })
        .filter(|n| (0..=MAX_POSITION).contains(n))
    {
        return Ok(json!({"p":n,"s":"terminal"}));
    }
    let raw = input
        .as_str()
        .filter(|s| s.len() <= 2048)
        .and_then(|s| s.strip_prefix("owr1_"))
        .context("出力の読み取り位置が違います")?;
    let page: V = serde_json::from_slice(&URL.decode(raw)?)?;
    ensure!(
        page["v"] == 1
            && matches!(page.s("s"), "transcript" | "terminal")
            && (1..=128).contains(&page.s("i").len())
            && page["p"]
                .as_i64()
                .is_some_and(|n| (0..=MAX_POSITION).contains(&n))
            && (page.get("c").is_none()
                || page["s"] == "transcript" && (1..=128).contains(&page.s("c").len())),
        "出力の読み取り位置が違います"
    );
    ensure!(page["d"] == id, "別の委任の読み取り位置です");
    Ok(page)
}
fn cursor(id: &str, kind: &str, identity: &str, pos: i64) -> String {
    // Keep the property order of encodeWorkerOutputCursor.
    let data = format!(
        r#"{{"v":1,"d":{},"s":{},"i":{},"p":{pos}}}"#,
        json!(id),
        json!(kind),
        json!(identity)
    );
    format!("owr1_{}", URL.encode(data))
}
fn short(hash: Sha256) -> String {
    URL.encode(hash.finalize())[..32].into()
}
fn prefix(db: &Store, w: &str, d: &str, position: i64) -> Result<String> {
    let mut h = Sha256::new();
    // A dispatch incarnation and its hc chat identify our structured journal.
    let mut header = json!(["structured-journal", d, w]).to_string();
    header.pop();
    h.update(header);
    let mut stmt = db
        .conn
        .prepare("SELECT id,journal_revision FROM chat_messages WHERE chat=? ORDER BY id LIMIT ?")?;
    let mut rows = stmt.query(params![w, position])?;
    let mut first = true;
    while let Some(row) = rows.next()? {
        let id = row.get::<_, i64>(0)?;
        if first {
            h.update(format!(r#","{id}""#));
            first = false;
        }
        let rev = row.get::<_, i64>(1)?;
        h.update(format!(r#","{id}","{rev}""#));
    }
    if first {
        h.update(r#","""#);
    }
    h.update("]");
    Ok(short(h))
}
pub(crate) fn redact<'a>(
    text: &'a str,
    warnings: &mut Vec<&'static str>,
    terminal: bool,
) -> std::borrow::Cow<'a, str> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re =
        RE.get_or_init(|| regex::Regex::new(r"(?-u:\b)dcap_[A-Za-z0-9_-]{20,}(?-u:\b)").unwrap());
    let out = re.replace_all(text, "[dispatch capability redacted]");
    if let std::borrow::Cow::Owned(_) = out {
        let warning = if terminal {
            "Dispatch capability tokens were redacted from terminal output."
        } else {
            "Dispatch capability tokens were redacted from transcript output."
        };
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    out
}
fn message(row: &V, clipped: &mut bool, warnings: &mut Vec<&'static str>) -> V {
    let role = match row.s("role") {
        "agent" => "assistant",
        "tool" => "tool",
        "notice" | "failure" | "system" => "system",
        _ => "user",
    };
    let mut used = 0;
    let input = format!("{}{}", row.s("prefix"), row.s("body"));
    let text = redact(&input, warnings, false);
    let mut part = String::new();
    for ch in text.chars() {
        used += ch.len_utf16();
        if used > 1200 {
            part.push_str("\n… (truncated)");
            if !*clipped {
                warnings.push("Oversized transcript text was clipped.");
            }
            *clipped = true;
            break;
        }
        part.push(ch);
    }
    let mut out = json!({"id":row.n("id").to_string(),"role":role,"timestamp":row["created"],"source":"transcript","blocks":[{"type":"text","text":part}]});
    if let Ok(sender) = serde_json::from_str::<V>(row.s("sender")) {
        out["from"] = sender;
    }
    out
}
pub(super) fn read(db: &Store, params: &V, view: &mut V, row: &V) -> Result<()> {
    let w = row.s("id");
    let id = row.n("dispatchId").to_string();
    let page = decode(&params["cursor"], &id)?;
    let source = match params.s("source") {
        "" | "auto" if !page.is_null() => page.s("s"),
        "" | "auto" => "transcript",
        s => s,
    };
    ensure!(
        page.is_null() || page["s"] == source,
        "前回と出力元が違います"
    );
    let chat = db.chat(w)?;
    let live = runtime::live_terminal(&chat);
    let state = match live {
        Ok(Some(_)) => "live",
        Ok(None) => "missing",
        Err(_) => "unverifiable",
    };
    let active = state == "live";
    view["dispatchId"] = json!(id);
    view["source"] = json!(source);
    view["status"] = json!({"worker":worker_state(row),"terminal":if active{"running"}else if state=="missing"{"exited"}else{"unknown"},"liveness":state});
    view["fallbackReason"] = V::Null;
    let mut warnings = Vec::new();
    if source == "terminal" {
        ensure!(active, "Worker の端末は終了しました");
        let mut h = Sha256::new();
        h.update(json!([id, w, chat["address"], chat["token"]]).to_string());
        let identity = short(h);
        ensure!(
            page["i"].is_null() || page["i"] == identity,
            "Worker の端末が変わりました"
        );
        let n = params["limit"].as_i64().unwrap_or(50).clamp(1, 200);
        let mut terminal = runtime::hc(&["read", chat.s("address"), "--lines", "2000"])?;
        ensure!(runtime::terminal(&chat)?, "読み取り中に端末が変わりました");
        let masked = redact(terminal.s("text"), &mut warnings, true);
        let lines = masked.lines().collect::<Vec<_>>();
        let total = lines.len() as i64;
        let start = if page.is_null() {
            (total - n).max(0)
        } else {
            page.n("p")
        };
        ensure!(
            start <= total,
            "端末の履歴が更新されました。初めから取得してください"
        );
        let end = (start + n).min(total);
        let tail = lines[start as usize..end as usize].join("\n");
        let truncated = terminal["complete"] == false || end < total || page.is_null() && start > 0;
        terminal["text"] = json!(tail);
        terminal["tail"] = json!(tail);
        terminal["truncated"] = json!(truncated);
        terminal["status"] = json!("running");
        view["terminal"] = terminal;
        view["cursor"] = json!(cursor(&id, source, &identity, end));
        view["sourceIdentity"] = json!(identity);
        view["sourceExact"] = json!(true);
        view["contentComplete"] = json!(!truncated);
        view["hasMore"] = json!(end < total);
    } else {
        let mut limit = params.n("limit");
        if limit <= 0 {
            limit = 40;
        }
        limit = limit.min(50);
        let count = db
            .one("SELECT count(*) AS n FROM chat_messages WHERE chat=?", [w])?
            .n("n");
        let from = if page.is_null() {
            (count - limit).max(0)
        } else {
            page.n("p")
        };
        ensure!(
            from <= count,
            "履歴が短くなりました。初めから取得してください"
        );
        if !page.is_null() {
            ensure!(
                page["i"] == prefix(db, w, &id, from)?,
                "読み取った履歴が変わりました。初めから取得してください"
            );
        }
        let mut slice = db.rows(
            "SELECT m.id,m.role,m.body,m.created,i.sender,i.prefix FROM chat_messages m LEFT JOIN worker_inputs i ON i.message=m.id WHERE m.chat=? ORDER BY m.id LIMIT ? OFFSET ?",
            params![w, limit, from],
        )?;
        let end = from + slice.len() as i64;
        let identity = if from == end && !page.is_null() {
            page.s("i").to_owned()
        } else {
            prefix(db, w, &id, end)?
        };
        let next = cursor(&id, source, &identity, end);
        let mut clipped = false;
        let messages = slice
            .iter()
            .map(|m| message(m, &mut clipped, &mut warnings))
            .collect::<Vec<_>>();
        let limited = if page.is_null() {
            from > 0
        } else {
            end < count
        } || clipped;
        view["transcript"] = json!({"messages":messages,"nextCursor":next,"limited":limited,"returnedMessageCount":messages.len()});
        view["sourceIdentity"] = json!(identity);
        view["provider"] = json!(if row["agent"] == "agy" {
            "antigravity"
        } else {
            row.s("agent")
        });
        view["cursor"] = json!(next);
        view["hasMore"] = json!(end < count);
        view["next"] = json!(next);
        if row["terminalState"] == "released" {
            view["archived"] = json!(true);
        }
        for (source, entry) in slice.iter_mut().zip(&messages) {
            // Mod rows keep the original task. Only the public structured
            // transcript includes the dispatch preamble and sender attribution.
            let obj = source.as_object_mut().unwrap();
            obj.remove("prefix");
            obj.remove("sender");
            source["body"] = if entry["from"].is_object() {
                message(source, &mut clipped, &mut warnings)["blocks"][0]["text"].clone()
            } else {
                entry["blocks"][0]["text"].clone()
            };
        }
        view["items"] = json!(slice);
        slice.reverse();
        view["messages"] = json!(slice);
    }
    view["warnings"] = json!(warnings);
    Ok(())
}
