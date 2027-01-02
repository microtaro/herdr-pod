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
// The same chat may have been an ordinary owner conversation, or held
// another assignment before it was abandoned. Only explicit continuations
// share the current worker's journal.
const JOURNAL_START: &str = "WITH RECURSIVE lineage(id,previous) AS (
            SELECT d.id,d.follow_up_of FROM dispatches d JOIN chats c ON c.id=d.worker
            WHERE c.id=?1 AND c.kind='worker' AND c.parent=?2 AND d.parent=c.parent AND d.item=c.item
              AND d.id=(SELECT max(id) FROM dispatches WHERE worker=?1)
            UNION ALL
            SELECT d.id,d.follow_up_of FROM dispatches d JOIN lineage n ON n.previous=d.id
            WHERE d.id<n.id AND d.worker=?1 AND d.parent=?2 AND d.state<>'abandoned')
        SELECT min(i.message) AS first FROM lineage l JOIN worker_inputs i ON i.dispatch=l.id
        JOIN messages m ON m.id=i.message AND m.chat=?1
        WHERE EXISTS(SELECT 1 FROM lineage x JOIN worker_inputs j ON j.dispatch=x.id WHERE x.id=?3)";

// Run the ownership check and the archive lookup in one SQLite snapshot.
pub(crate) fn has_archive(db: &Store, d: &V) -> Result<bool> {
    db.has(
        &format!("SELECT 1 FROM chat_messages WHERE chat=?1 AND role IN ('agent','progress') AND id>=({JOURNAL_START})"),
        params![d["worker"], d["parent"], d["id"]],
    )
}

pub(super) fn journal_start(db: &Store, p: &V, row: &V) -> Result<Option<i64>> {
    ensure!(
        p["chat"].is_null() || p["chat"] == row["parent"],
        "別の会話の Worker です"
    );
    ensure!(
        ["bot", "botId"]
            .iter()
            .all(|k| p[*k].is_null() || p[*k] == row["bot"]),
        "別のボットの Worker です"
    );
    ensure!(
        p["run"].is_null() || p["run"] == row["run"],
        "別の Run の Worker です"
    );
    let first = db.one(
        JOURNAL_START,
        params![row["id"], row["parent"], row["dispatchId"]],
    )?;
    Ok(first["first"].as_i64())
}

fn prefix(db: &Store, w: &str, d: &str, start: i64, position: i64) -> Result<String> {
    let mut h = Sha256::new();
    // A dispatch incarnation and its hc chat identify our structured journal.
    let mut header = json!(["structured-journal", d, w]).to_string();
    header.pop();
    h.update(header);
    let mut stmt = db.conn.prepare(
        "SELECT id,journal_revision FROM chat_messages WHERE chat=? AND id>=? ORDER BY id LIMIT ?",
    )?;
    let mut rows = stmt.query(params![w, start, position])?;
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
    // A stored JSON string can contain "\ndcap_..." and the last
    // base64url character can be '-'. Neither edge is a word boundary.
    let re = RE.get_or_init(|| regex::Regex::new(r"dcap_[A-Za-z0-9_-]{20,}").unwrap());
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
// Also cover nested reports, sender names, metadata, live drafts and
// projections added after the journal was read. Never edit persisted content.
pub(crate) fn redact_output(out: &mut V) {
    fn visit(value: &mut V, warnings: &mut Vec<&'static str>, terminal: bool) {
        match value {
            V::Object(fields) => {
                fields.retain(|key, _| {
                    matches!(
                        redact(key, warnings, terminal),
                        std::borrow::Cow::Borrowed(_)
                    )
                });
                for entry in fields.values_mut() {
                    visit(entry, warnings, terminal);
                }
            }
            V::Array(entries) => {
                for entry in entries {
                    visit(entry, warnings, terminal);
                }
            }
            V::String(text) => {
                if let std::borrow::Cow::Owned(masked) = redact(text, warnings, terminal) {
                    *text = masked;
                }
            }
            _ => (),
        }
    }
    let terminal = out["source"] == "terminal";
    let mut warnings = Vec::new();
    if out["transcript"]["path"].is_string()
        && matches!(
            redact(out["transcript"].s("path"), &mut warnings, false),
            std::borrow::Cow::Owned(_)
        )
    {
        out["transcript"] = V::Null;
    }
    visit(out, &mut warnings, terminal);
    if let Some(list) = out.get_mut("warnings").and_then(V::as_array_mut) {
        for warning in warnings {
            if !list.iter().any(|v| v == warning) {
                list.push(json!(warning));
            }
        }
    }
}

fn message(row: &V, clipped: &mut bool, warnings: &mut Vec<&'static str>) -> V {
    let role = match row.s("role") {
        "agent" | "progress" => "assistant",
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
fn terminal_identity(chat: &V, id: &str) -> String {
    let mut h = Sha256::new();
    h.update(
        json!([
            id,
            chat["id"],
            chat["parent"],
            chat["item"],
            chat["agent"],
            chat["address"],
            chat["token"],
            chat["launch"],
            chat["pid"],
            chat["session"]
        ])
        .to_string(),
    );
    short(h)
}

pub(crate) fn check_output(db: &Store, view: V) -> Result<V> {
    if view["source"] == "terminal" {
        let id = view.s("dispatchId");
        let current = db.one(
            "SELECT c.* FROM chats c JOIN dispatches d ON d.worker=c.id
            WHERE c.id=? AND c.kind='worker' AND d.id=? AND c.parent=d.parent AND c.item=d.item
            AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id)
            AND json_extract(d.start_facts,'$.closing') IS NULL",
            params![view["id"], id],
        )?;
        ensure!(
            view["sourceIdentity"] == terminal_identity(&current, id),
            "読み取り中に端末が変わりました"
        );
    }
    Ok(view)
}

pub(super) fn read(db: &Store, params: &V, view: &mut V, row: &V, start: i64) -> Result<()> {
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
    ensure!(
        chat["kind"] == "worker"
            && chat["parent"] == row["parent"]
            && (params["chat"].is_null() || params["chat"] == row["parent"]),
        "別の会話の Worker です"
    );
    let releasing = closing::pending(db, w)?;
    let live = runtime::live_terminal(&chat);
    let state = match live {
        Ok(Some(_)) => "live",
        Ok(None) => "missing",
        Err(_) => "unverifiable",
    };
    let active = state == "live";
    let archived = releasing
        || row["terminalState"] == "released"
        || (!active
            && matches!(
                row.s("state"),
                "failed" | "stopped" | "reported" | "done" | "canceled"
            ));
    ensure!(
        archived || state != "missing" || chat["address"].is_null(),
        "Worker の端末を確認できません"
    );
    view["dispatchId"] = json!(id);
    view["source"] = json!(source);
    view["status"] = json!({"worker":worker_state(row),"terminal":if active{"running"}else if state=="missing"{"exited"}else{"unknown"},"liveness":state});
    view["fallbackReason"] = V::Null;
    let mut warnings = Vec::new();
    if source == "terminal" {
        ensure!(active && !archived && chat["item"]==row["taskId"] && db.has(
            "SELECT 1 FROM dispatches WHERE worker=?1 AND id=?2 AND id=(SELECT max(id) FROM dispatches WHERE worker=?1)",
            params![w,row["dispatchId"]])?, "Worker の端末は終了しました");
        // A reused hc pane may still show lines from before the first
        // assignment. Only trust a new terminal recorded for this dispatch.
        ensure!(
            !db.has(
                "SELECT 1 FROM messages WHERE chat=? AND id<?",
                params![w, start]
            )? || db.has(
                "SELECT 1 FROM dispatches WHERE id=? AND json_extract(start_facts,'$.terminal')=?",
                params![row["dispatchId"], chat["address"]]
            )?,
            "委任前の端末出力は取得できません"
        );
        let before = live?.context("Worker の端末を確認できません")?;
        let identity = terminal_identity(&chat, &id);
        ensure!(
            page["i"].is_null() || page["i"] == identity,
            "Worker の端末が変わりました"
        );
        let n = params["limit"].as_i64().unwrap_or(50).clamp(1, 200);
        let mut terminal = runtime::hc(&["read", chat.s("address"), "--lines", "2000"])?;
        let after = runtime::live_terminal(&chat)?.context("読み取り中に端末が変わりました")?;
        ensure!(
            terminal.is_object()
                && ["id", "pid", "address", "started_at", "created_at"]
                    .iter()
                    .all(|key| before[*key] == after[*key]),
            "読み取り中に端末が変わりました"
        );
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
        if archived {
            ensure!(
                db.has(
                    "SELECT 1 FROM chat_messages WHERE chat=? AND id>=?",
                    params![w, start]
                )?,
                "保存された Worker の出力がありません"
            );
            view["archived"] = json!(true);
        }
        journal(db, params, view, row, &page, start)?;
        return Ok(());
    }
    view["warnings"] = json!(warnings);
    Ok(())
}

fn journal(db: &Store, params: &V, view: &mut V, row: &V, page: &V, start: i64) -> Result<()> {
    let mut warnings = Vec::new();
    let w = row.s("id");
    let id = row.n("dispatchId").to_string();
    let mut limit = params.n("limit");
    if limit <= 0 {
        limit = 40;
    }
    limit = limit.min(50);
    let count = db
        .one(
            "SELECT count(*) AS n FROM chat_messages WHERE chat=? AND id>=?",
            params![w, start],
        )?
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
            page["i"] == prefix(db, w, &id, start, from)?,
            "読み取った履歴が変わりました。初めから取得してください"
        );
    }
    let mut slice = db.rows(
            "SELECT m.id,m.role,m.body,m.created,i.sender,i.prefix FROM chat_messages m LEFT JOIN worker_inputs i ON i.message=m.id WHERE m.chat=? AND m.id>=? ORDER BY m.id LIMIT ? OFFSET ?",
            params![w,start, limit, from],
        )?;
    let end = from + slice.len() as i64;
    let identity = if from == end && !page.is_null() {
        page.s("i").to_owned()
    } else {
        prefix(db, w, &id, start, end)?
    };
    let next = cursor(&id, "transcript", &identity, end);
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
    view["warnings"] = json!(warnings);
    Ok(())
}

// Keep only a provider's own log reference. Never search other sessions or use a
// path from a request, a tool call, a Worker message or the terminal's text.
fn named_log(root: &Path, agent: &str, session: &str, path: &Path) -> bool {
    if !path.is_absolute()
        || path.to_str().is_none_or(|s| {
            s.len() > 4096
                || s.starts_with("//")
                || s.starts_with(r"\\")
                || s.chars().any(char::is_control)
        })
    {
        return false;
    }
    match agent {
        "pi" => {
            session.len() == 32
                && session.bytes().all(|b| b.is_ascii_hexdigit())
                && path == root.join("pi").join(format!("{session}.jsonl"))
        }
        "codex" if arguments::message_id(session) => {
            let Some(home) = env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .or_else(|| platform::home().ok().map(|p| p.join(".codex")))
            else {
                return false;
            };
            codex_rollout(&home, session, path)
        }
        _ => false,
    }
}

fn codex_rollout(home: &Path, session: &str, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(home.join("sessions")) else {
        return false;
    };
    let mut parts = relative.iter().filter_map(|s| s.to_str());
    if ![4, 2, 2].into_iter().all(|n| {
        parts
            .next()
            .is_some_and(|s| s.len() == n && s.bytes().all(|b| b.is_ascii_digit()))
    }) {
        return false;
    }
    let Some(stem) = parts.next().and_then(|s| s.strip_suffix(".jsonl")) else {
        return false;
    };
    // A reverted rollout has its own suffix, separate from the thread ID.
    let thread = match stem.split_once('_') {
        Some((thread, revision)) if arguments::message_id(revision) => thread,
        Some(_) => return false,
        None => stem,
    };
    parts.next().is_none()
        && thread.starts_with("rollout-")
        && !thread.contains([':', '\\'])
        && thread.ends_with(&format!("-{session}"))
}

// Only a closed chat reopened along its explicit follow-up edge can
// transfer a prior local reference to the new dispatch.
pub(crate) fn carry_transcript(db: &Store, c: &V, prior: i64, next: i64) -> Result<()> {
    db.exec(
        "UPDATE settings SET value=json_set(value,'$.dispatch',?1)
        WHERE name='worker.transcript/'||?2 AND json_valid(value)
        AND json_extract(value,'$.worker')=?2 AND json_extract(value,'$.dispatch')=?3
        AND json_extract(value,'$.session')=?4 AND json_extract(value,'$.agent')=?5
        AND json_extract(value,'$.parent')=?6 AND json_extract(value,'$.bot')=?7
        AND json_extract(value,'$.host')=?8
        AND EXISTS(SELECT 1 FROM dispatches d JOIN chats c ON c.id=d.worker
           WHERE d.id=?1 AND c.id=?2 AND d.follow_up_of=?3 AND c.session=?4
           AND c.agent=?5 AND c.parent=?6 AND d.parent=?6 AND c.bot=?7
           AND c.kind='worker' AND c.closed=0 AND c.item=d.item)",
        params![
            next,
            c["id"],
            prior,
            c["session"],
            c["agent"],
            c["parent"],
            c["bot"],
            restart::ownership::host(db)?
        ],
    )?;
    Ok(())
}

pub(crate) fn record_transcript(
    db: &Store,
    c: &V,
    mid: i64,
    pid: u32,
    session: &str,
    path: Option<&Path>,
) -> Result<()> {
    // Called in the same checked transaction that binds the provider PID. A
    // stale callback must not overwrite or clear a newer generation's record.
    let Some(row)=db.rows("SELECT d.id FROM chats c JOIN dispatches d ON d.worker=c.id
        JOIN worker_inputs i ON i.dispatch=d.id JOIN messages m ON m.chat=c.id
        WHERE c.id=? AND c.token=? AND c.pid=? AND m.id=? AND m.delivery='running'
        AND c.kind='worker' AND c.closed=0 AND c.agent=? AND c.bot=? AND c.parent=? AND c.item=?
        AND d.parent=c.parent AND d.item=c.item AND d.id=(SELECT max(id) FROM dispatches WHERE worker=c.id)
        AND i.message<=m.id AND coalesce(c.session,'')=?",
        params![c["id"],c["token"],pid,mid,c["agent"],c["bot"],c["parent"],c["item"],session])?.pop()
    else {return Ok(())};
    let key = format!("worker.transcript/{}", c.s("id"));
    if let Some(path) = path.filter(|p| named_log(&db.root, c.s("agent"), session, p)) {
        let record = json!({"worker":c["id"],"parent":c["parent"],"bot":c["bot"],"dispatch":row["id"],
            "host":restart::ownership::host(db)?,"session":session,"agent":c["agent"],"path":path});
        db.exec(
            "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
            params![key, record],
        )?;
    } else if path.is_none() && !session.is_empty() && c["session"] == session {
        // Resume can omit the location. Only retain an already-bound
        // reference for this same session, never a new or invalid path.
        db.exec(
            "DELETE FROM settings WHERE name=? AND (NOT json_valid(value) OR
            json_extract(value,'$.session') IS NOT ? OR json_extract(value,'$.dispatch') IS NOT ?)",
            params![key, session, row["id"]],
        )?;
    } else {
        db.exec("DELETE FROM settings WHERE name=?", [key])?;
    }
    Ok(())
}

fn verified_log(path: &Path, agent: &str, session: &str) -> Option<()> {
    // Check the ancestors before resolving, including Windows junctions.
    for parent in path
        .ancestors()
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let meta = parent.symlink_metadata().ok()?;
        if !meta.is_dir() {
            return None;
        }
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
            return None;
        }
    }
    if !path.symlink_metadata().ok()?.is_file() || path.resolved().ok()? != path {
        return None;
    }
    let file = platform::read_regular(path, true).ok()?;
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::uid(&file.metadata().ok()?) != unsafe { libc::geteuid() } {
        return None;
    }
    if agent == "codex" {
        use std::io::Read;
        let mut first = String::new();
        BufReader::new(file.take(1_048_576))
            .read_line(&mut first)
            .ok()?;
        let header: V = serde_json::from_str(&first).ok()?;
        if header["type"] != "session_meta" || header["payload"]["id"] != session {
            return None;
        }
    }
    Some(())
}

fn location(db: &Store, row: &V) -> Result<V> {
    let Some(entry) = db
        .rows(
            "SELECT value FROM settings WHERE name='worker.transcript/'||?1 AND NOT EXISTS
                (SELECT 1 FROM chats WHERE id<>?1 AND agent=?2 AND session=?3)",
            params![row["id"], row["agent"], row["session"]],
        )?
        .pop()
    else {
        return Ok(V::Null);
    };
    let log: V = serde_json::from_str(entry.s("value")).unwrap_or_default();
    let path = Path::new(log.s("path"));
    if log["worker"] != row["id"]
        || log["bot"] != row["bot"]
        || log["parent"] != row["parent"]
        || log["dispatch"] != row["latest"]
        || log["agent"] != row["agent"]
        || log["session"] != row["session"]
        || log["host"] != restart::ownership::host(db)?
        || !named_log(&db.root, row.s("agent"), row.s("session"), path)
        || verified_log(path, row.s("agent"), row.s("session")).is_none()
    {
        return Ok(V::Null);
    }
    Ok(json!({"agent":log["agent"],"path":path}))
}

pub(crate) fn transcript(db: &Store, p: &V) -> Result<V> {
    offers::owner(p)?;
    rooms::verify_origin(db, p)?;
    if p.s("dispatch").starts_with("peer:")
        || p["worker"].is_null()
        || !p["host"].is_null() && p["host"] != "local"
        || !p["connectionId"].is_null()
        || !p["on"].is_null()
        || !p["onClient"].is_null()
    {
        return Ok(json!({"transcript":null}));
    }
    // Follow the retained chat, never a retry on a different worker. Once
    // abandoned, this chat may contain the owner's unrelated conversation.
    let row = db.one(
        "SELECT c.id,c.session,c.agent,c.bot,c.parent,d.id dispatchId,last.id latest,t.run
        FROM chats c JOIN dispatches d ON d.worker=c.id JOIN items t ON t.id=d.item
        JOIN dispatches last ON last.id=(SELECT max(id) FROM dispatches WHERE worker=c.id)
        WHERE c.id=? AND (?2 IS NULL OR d.id=?2) AND c.kind='worker'
        AND d.parent=c.parent AND last.parent=c.parent AND last.item=c.item
        ORDER BY d.id DESC LIMIT 1",
        params![p["worker"], p["dispatch"]],
    )?;
    let start = journal_start(db, p, &row)?.context("委任の開始入力がありません")?;
    let page = decode(&p["cursor"], &row.n("dispatchId").to_string())?;
    ensure!(
        page.is_null() || page["s"] == "transcript",
        "前回と出力元が違います"
    );
    let mut view = json!({});
    journal(db, p, &mut view, &row, &page, start)?;
    Ok(
        json!({"transcript":location(db,&row)?,"chatSessionId":row["id"],"chatTranscript":view["transcript"]}),
    )
}

#[test]
fn worker_codex_log_checks_header_and_provider_session() -> Result<()> {
    let home = env::temp_dir().resolved()?.join(uid());
    let session = Uuid::new_v4().to_string();
    let revision = Uuid::new_v4().to_string();
    let path = home.join("sessions/2026/12/31").join(format!(
        "rollout-2026-12-31T12-00-00-{session}_{revision}.jsonl"
    ));
    assert!(codex_rollout(&home, &session, &path));
    assert!(!codex_rollout(&home, &revision, &path));
    assert!(!codex_rollout(&home.join("other"), &session, &path));
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(
        &path,
        format!(
            "{}\n",
            json!({"type":"session_meta","payload":{"id":session}})
        ),
    )?;
    assert!(verified_log(&path, "codex", &session).is_some());
    assert!(verified_log(&path, "codex", &revision).is_none());
    fs::remove_dir_all(home)?;
    Ok(())
}

#[test]
fn worker_terminal_cursor_changes_with_process_and_owner() {
    let chat = json!({"id":"w","parent":"p","item":22,"agent":"codex","token":"run",
        "address":"pane","pid":33,"launch":44,"session":"original"});
    let identity = terminal_identity(&chat, "1");
    for key in [
        "parent", "item", "agent", "token", "address", "pid", "launch", "session",
    ] {
        let mut changed = chat.clone();
        changed[key] = json!("other");
        assert_ne!(terminal_identity(&changed, "1"), identity, "{key}");
    }
    assert_ne!(terminal_identity(&chat, "2"), identity);
}
