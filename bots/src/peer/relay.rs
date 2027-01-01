//! An hc call has no authenticated reverse address. Only return direct mail
//! identified by a request AND conversation the opening store already knows.
//! A receipt has two possible positions: admission (1), final result (2).
use super::*;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

const PAGE: usize = 50;
const WINDOW: usize = 100;
const PULL: &str = "peer.mailPull";
const ACK: &str = "peer.mailAck";

fn array<'a>(p: &'a V, key: &str, max: usize) -> Result<&'a [V]> {
    let list = p[key].as_array().context("連絡の一覧を確認してください")?;
    ensure!(list.len() <= max, "連絡の件数が多すぎます");
    Ok(list)
}

fn matches_route(route: &V, other: &V) -> bool {
    ["origin", "expectedEnvironment", "expectedRoot"]
        .iter()
        .all(|key| route[*key] == other[*key])
}

// Never use a caller-supplied role or direction to select a receipt. The
// receiving store can only return its own side of a direct exchange.
fn exchange(db: &Store, p: &V, key: &V) -> Result<Option<(V, V)>> {
    let id = key.s("requestId");
    let conversation = key.s("conversationId");
    if !messages::identifier(id, "msg_")
        || !messages::identifier(conversation, "peerconv_")
        || !key.as_object().is_some_and(|fields| {
            fields.keys().all(|k| {
                matches!(
                    k.as_str(),
                    "requestId" | "conversationId" | "after" | "throughSequence"
                )
            })
        })
    {
        return Ok(None);
    }
    let Some(row) = db
        .rows(
            "SELECT * FROM peer_receipts WHERE origin=? AND request=? AND dispatch IS NULL",
            params![p["origin"], id],
        )?
        .pop()
    else {
        return Ok(None);
    };
    let original: V = serde_json::from_str(row.s("payload"))?;
    if original["kind"] != "mail"
        || original["conversation"] != conversation
        || original["requestId"] != id
        || original["chatSessionId"] != row["chat"]
        || !matches_route(&original, p)
    {
        return Ok(None);
    }
    let status = messages::status(db, &original, &row, &original)?;
    Ok(Some((row, status)))
}

fn acknowledge(db: &Store, p: &V) -> Result<V> {
    let acks = array(p, "acknowledgments", PAGE)?;
    let mut accepted = Vec::new();
    db.tx(true,||{
        for key in acks {
            let through=key["throughSequence"].as_i64().filter(|n| *n>=0).context("受領番号を確認してください")?;
            let Some((row,status))=exchange(db,p,key)? else {continue};
            let available=if status.yes("finished"){2}else{1};
            // A stale or overshooting Ack must never hide a future reply.
            db.exec("UPDATE peer_receipts SET mail_acked=max(mail_acked,?) WHERE origin=? AND request=?",
                 params![through.min(available),row["origin"],row["request"]])?;
            if through<=available{accepted.push(key.clone());}
        }
        Ok(())
    })?;
    Ok(json!({"acknowledged":acks.len(),"accepted":accepted}))
}

fn page(db: &Store, p: &V, keys: &[V], hold: &HashSet<&str>, freeze: bool) -> Result<Option<V>> {
    let mut pending = Vec::new();
    let mut seen = HashSet::new();
    for key in keys {
        let conversation = key.s("conversationId");
        if hold.contains(conversation) || seen.contains(conversation) {
            continue;
        }
        let Some((row, status)) = exchange(db, p, key)? else {
            continue;
        };
        seen.insert(conversation);
        let after = row.n("mail_acked").max(key.n("after").clamp(0, 1));
        if after < 1 || after < 2 && status.yes("finished") {
            pending.push((key, after, status, row["mail_result"].is_null()));
        }
    }
    let n = pending.len();
    let share = (PAGE / n.max(1)).max(1);
    let start = if n > PAGE {
        p.n("cursor").max(0) as usize % n
    } else {
        0
    };
    let mut items = Vec::new();
    for (key, after, status, unsaved) in pending.iter().cycle().skip(start).take(n.min(PAGE)) {
        let event = |seq: i64, kind: &str, body: &V| {
            json!({
                "conversationId":key["conversationId"],"requestId":key["requestId"],
                "sequence":seq,"messageId":format!("{}:{seq}",key.s("requestId")),
                "kind":kind,"payload":body.to_string()
            })
        };
        if *after < 1 {
            items.push(event(
                1,
                "receipt",
                &json!({"received":true,"finished":false}),
            ));
            if share == 1 {
                continue;
            }
        }
        if status.yes("finished") {
            // An explicit reply already committed with its read marker.
            // Pin a terminal notice at its first delivery as well. Re-read
            // under the writer lock only for those previously unpinned rows.
            if *unsaved {
                if !freeze {
                    return Ok(None);
                }
                db.exec("UPDATE peer_receipts SET mail_result=? WHERE origin=? AND request=? AND mail_result IS NULL",
                    params![status,p["origin"],key["requestId"]])?;
            }
            items.push(event(2, "result", status));
        }
    }
    Ok(Some(json!({"items":items,"cursor":(start+PAGE)%n.max(1)})))
}

fn wait_time(p: &V) -> Result<Duration> {
    let wait = match p.get("waitMs") {
        Some(ms) => ms.as_f64().context("待ち時間を確認してください")?,
        None => 0.0,
    };
    Ok(Duration::from_millis(wait.clamp(0.0, 25000.0) as u64))
}

fn pull(db: &Store, p: &V, mut cancelled: impl FnMut() -> bool) -> Result<V> {
    let keys = array(p, "conversations", WINDOW)?;
    let hold = if p.get("holdBack").is_some() {
        array(p, "holdBack", PAGE)?
            .iter()
            .map(|v| v.as_str().context("保留する会話を確認してください"))
            .collect::<Result<HashSet<_>>>()?
    } else {
        HashSet::new()
    };
    let deadline = Instant::now() + wait_time(p)?;
    let version =
        || -> Result<i64> { Ok(db.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?) };
    loop {
        let generation = version()?;
        let reply = match db.tx(false, || page(db, p, keys, &hold, false))? {
            Some(reply) => reply,
            None => db
                .tx(true, || page(db, p, keys, &hold, true))?
                .context("連絡の結果を保存できません")?,
        };
        if reply["items"].as_array().is_some_and(|v| !v.is_empty()) {
            return Ok(reply);
        }
        // machine-request runs in its own process. Sleep outside the read
        // transaction and re-check only after a commit to this database.
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || cancelled() {
                return Ok(reply);
            }
            thread::sleep(left.min(Duration::from_millis(100)));
            if version()? != generation {
                break;
            }
        }
    }
}

#[cfg(unix)]
fn caller_gone() -> bool {
    // The caller has already closed stdin after writing the frame. Its
    // reader of stdout must still exist for this request to be useful.
    let mut out = libc::pollfd {
        fd: libc::STDOUT_FILENO,
        events: 0,
        revents: 0,
    };
    // SAFETY: out is live for the duration of this nonblocking poll.
    unsafe {
        libc::poll(&mut out, 1, 0) > 0
            && out.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
    }
}
#[cfg(not(unix))]
fn caller_gone() -> bool {
    false
}

pub(crate) fn receive(db: &Store, method: &str, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    let store = runtime::GroupWrites::new(db)?;
    let origin = p.field("origin", 32)?;
    ensure!(
        origin.len() == 32
            && origin.bytes().all(|b| b.is_ascii_hexdigit())
            && origin != servers::identity(db)?
            && p["expectedEnvironment"].is_string()
            && p["expectedRoot"].is_string()
            && p["clientAsks"].is_null()
            && p["direction"].is_null()
            && p["role"].is_null()
            && p["readReports"].is_null()
            && p["checkWorkerReports"].is_null(),
        "連絡の送信元を確認してください"
    );
    let mut result = match method {
        PULL => pull(db, p, caller_gone)?,
        ACK => acknowledge(db, p)?,
        _ => bail!("連絡の種類を確認してください"),
    };
    ensure!(store.owns_database(), "連絡の保存先が変更されました");
    for key in ["origin", "expectedEnvironment", "expectedRoot"] {
        result[key] = p[key].clone();
    }
    Ok(result)
}

pub(super) fn enabled(q: &V) -> bool {
    q["started"].is_number()
        && q.s("request").starts_with("msg_")
        && (q.n("mail_ack") > 0
            || serde_json::from_str::<V>(q.s("member")).is_ok_and(|m| m.yes("mailPull")))
}

fn route(db: &Store, q: &V) -> Result<(V, V)> {
    let member: V = serde_json::from_str(q.s("member"))?;
    let envelope: V = serde_json::from_str(q.s("envelope"))?;
    let host = servers::lookup(db, member.field("environmentId", 64)?)?;
    ensure!(
        host["core"] == member["core"]
            && host["cli"] == member["cli"]
            && (member["mentionBinding"].is_null()
                || member["mentionBinding"] == mentions::routes::binding(&host))
            && envelope["kind"] == "mail"
            && envelope["origin"] == servers::identity(db)?
            && envelope["expectedEnvironment"] == host["environmentId"]
            && envelope["requestId"] == q["request"]
            && member["botId"] == envelope["botId"]
            && member["chatSessionId"] == envelope["chatSessionId"]
            && messages::identifier(envelope.s("conversation"), "peerconv_")
            && messages::identifier(q.s("request"), "msg_"),
        "連絡の登録先が変更されました"
    );
    envelope.field("expectedRoot", 4096)?;
    Ok((host, envelope))
}

// Called again inside the commit: removal and re-registration of the same
// alias revoke the old question, even if all display labels match again.
// A reconnect can also let a second process import and acknowledge receipt
// while this one waits. The pending Ack then returns to zero, but state advances.
pub(super) fn current(db: &Store, q: &V) -> Result<bool> {
    if route(db, q).is_err() || runtime::GroupWrites::new(db).is_err() {
        return Ok(false);
    }
    db.has("SELECT 1 FROM peer_questions q JOIN messages m ON m.id=q.post JOIN chats c ON c.id=m.chat
        WHERE q.request=? AND q.member=? AND q.envelope=? AND q.post=? AND q.stopped=0
        AND q.state=? AND q.mail_ack=? AND q.finished IS ? AND q.mail_notify=0 AND m.purpose='remote-mail' AND m.role='outgoing'
        AND c.id=json_extract(q.member,'$.sourceChat') AND c.bot=json_extract(q.member,'$.sourceBot')",
        params![q["request"],q["member"],q["envelope"],q["post"],q["state"],q["mail_ack"],q["finished"]])
}

fn prepare_mail<S>(
    db: &Store,
    q: &V,
    probe: impl FnOnce(&V, &str, &V) -> Result<S>,
) -> Result<(S, V)> {
    let new = q["started"].is_null();
    let (host, envelope) = route(db, q)?;
    let active = || {
        db.tx(false, || {
            if !current(db, q)? {
                return Ok(false);
            }
            if !new {
                return Ok(true);
            }
            Ok(db.features()?.bots
                && db.has(
                    "SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat
            JOIN bots b ON b.id=c.bot WHERE m.id=? AND c.closed=0 AND b.archived=0 AND b.paused=0",
                    params![q["post"]],
                )?)
        })
    };
    ensure!(active()?, "送信元が停止しました");
    let send = probe(
        &host,
        if new { "peer.accept" } else { "peer.status" },
        &envelope,
    )?;
    ensure!(active()?, "登録先が変更されたため連絡を中止しました");
    if new {
        return Ok((send, envelope));
    }
    let status = json!({"requestId":q["request"],"origin":envelope["origin"],
            "conversation":envelope["conversation"],"expectedEnvironment":host["environmentId"],
            "expectedRoot":envelope["expectedRoot"]});
    Ok((send, status))
}

pub(super) fn contact_mail<S: FnOnce(V) -> Result<V>>(
    db: &Store,
    q: &V,
    probe: impl FnOnce(&V, &str, &V) -> Result<S>,
) -> Result<V> {
    // A failed lookup on the very first claim cannot have delivered a body.
    // A later lookup failure says nothing about the original submission.
    let new = q["started"].is_null();
    let (send, params) = match prepare_mail(db, q, probe) {
        Ok(pair) => pair,
        Err(e) if new => return Ok(json!({"rejected":format!("連絡を送信していません。{e}")})),
        Err(e) => return Err(e),
    };
    let result = send(params)?;
    if !new {
        return Ok(result);
    }
    // An immediate answer uses the same durable import and Ack as a late one.
    let member: V = serde_json::from_str(q.s("member"))?;
    if member.yes("mailPull") && result.yes("received") {
        return Ok(json!({"received":true,"finished":false}));
    }
    Ok(result)
}

pub(super) fn notify(db: &Store, q: &V, through: i64) -> Result<()> {
    ensure!(
        runtime::GroupWrites::new(db)?.owns_database(),
        "連絡の保存先が変更されました"
    );
    db.signal()?;
    db.exec("UPDATE peer_questions SET mail_notify=0,due=? WHERE request=? AND mail_ack=? AND mail_notify=1
        AND stopped=0 AND member=? AND envelope=?",params![now(),q["request"],through,q["member"],q["envelope"]])?;
    Ok(())
}

#[derive(Default)]
pub(super) struct Relay {
    // One machine-request process serves one frame. Keep the next position
    // in the opening store's delivery loop, independently for each peer.
    cursors: HashMap<String, usize>,
}

fn key(q: &V, ack: bool) -> Result<V> {
    let envelope: V = serde_json::from_str(q.s("envelope"))?;
    let mut pair = json!({"requestId":q["request"],"conversationId":envelope["conversation"]});
    if ack {
        pair["throughSequence"] = q["mail_ack"].clone();
    } else {
        pair["after"] = json!(if q["state"] == "sent" { 1 } else { 0 });
    }
    Ok(pair)
}

// A failed import postpones only that conversation. Other conversations on
// the same route may still be pulled, including ones past the first page.
fn batch(db: &Store, first: &V, host: &V, original: &V, ack: bool) -> Result<(Vec<V>, Vec<V>)> {
    let limit = if ack { PAGE } else { WINDOW };
    db.tx(true, || {
        ensure!(current(db, first)?, "連絡の送信元が変更されました");
        let mut rows = vec![first.clone()];
        let mut held = Vec::new();
        let at = now();
        let candidates = db.rows(
            "SELECT * FROM peer_questions
            WHERE request GLOB 'msg_*' AND request<>? AND stopped=0 AND started IS NOT NULL AND mail_notify=0
            AND (mail_ack>0)=? AND (finished IS NULL OR (mail_ack>0 AND stopped=0))
            AND (due<=? OR (mail_ack=0 AND reachable=0))
            AND json_extract(member,'$.mailPull')=1 AND json_extract(member,'$.environmentId')=?
            AND json_extract(member,'$.core')=? AND json_extract(member,'$.cli')=?
            AND json_extract(envelope,'$.expectedRoot')=? AND json_extract(envelope,'$.origin')=?
            ORDER BY due,rowid LIMIT ?",
            params![
                first["request"],
                ack,
                at,
                host["environmentId"],
                host["core"],
                host["cli"],
                original["expectedRoot"],
                original["origin"],
                limit - 1
            ],
        )?;
        for row in candidates {
            if !current(db, &row)? {
                continue;
            }
            if row.n("due") > at {
                if held.len() < PAGE {
                    held.push(key(&row, false)?);
                }
                continue;
            }
            db.exec(
                "UPDATE peer_questions SET due=? WHERE request=?",
                params![at + 135000, row["request"]],
            )?;
            rows.push(row);
        }
        Ok((rows, held))
    })
}

fn retry(db: &Store, q: &V) -> Result<()> {
    // Keep the answer and pending Ack intact after a transport failure.
    let delay = if now() - q.n("started") < 30000 {
        3000
    } else {
        60000
    };
    db.exec(
        "UPDATE peer_questions SET due=?,reachable=0 WHERE request=? AND finished IS ?
        AND stopped=0 AND state=? AND mail_ack=? AND member=? AND envelope=? AND due<>0",
        params![
            now() + delay,
            q["request"],
            q["finished"],
            q["state"],
            q["mail_ack"],
            q["member"],
            q["envelope"]
        ],
    )?;
    Ok(())
}

fn imported(q: &V, items: &[V]) -> Result<(V, i64)> {
    let pair = key(q, false)?;
    let mut through = 0;
    let mut expected = pair.n("after") + 1;
    let mut result = json!({"received":q["state"]=="sent","finished":false});
    for item in items
        .iter()
        .filter(|v| v["conversationId"] == pair["conversationId"])
    {
        let sequence = item.n("sequence");
        ensure!(
            sequence == expected
                && sequence <= 2
                && item["requestId"] == pair["requestId"]
                && item["messageId"] == format!("{}:{sequence}", q.s("request"))
                && item["kind"] == if sequence == 1 { "receipt" } else { "result" },
            "連絡の受領番号が一致しません"
        );
        let body: V = serde_json::from_str(item.s("payload"))?;
        ensure!(
            body["received"] == true
                && body["finished"] == (sequence == 2)
                && body.as_object().is_some_and(|o| o
                    .keys()
                    .all(|k| matches!(k.as_str(), "received" | "finished" | "answer" | "error")))
                && ["answer", "error"]
                    .iter()
                    .all(|k| body[*k].is_null() || sequence == 2 && body[*k].is_string())
                && (body["answer"].is_null() || body["error"].is_null()),
            "連絡の応答が不正です"
        );
        result = body;
        through = sequence;
        expected += 1;
    }
    Ok((result, through))
}

impl Relay {
    #[cfg(test)]
    pub(super) fn sync(
        &mut self,
        db: &Store,
        first: &V,
        send: impl FnOnce(&V, &str, V) -> Result<V>,
    ) -> Result<()> {
        self.sync_checked(db, first, |host, method, _| {
            let host = host.clone();
            let method = method.to_owned();
            Ok(move |p| send(&host, &method, p))
        })
    }

    pub(super) fn sync_checked<S: FnOnce(V) -> Result<V>>(
        &mut self,
        db: &Store,
        first: &V,
        probe: impl FnOnce(&V, &str, &V) -> Result<S>,
    ) -> Result<()> {
        if first.yes("mail_notify") {
            if let Err(error) = notify(db, first, first.n("mail_ack")) {
                retry(db, first)?;
                return Err(error);
            }
            return Ok(());
        }
        let (host, original) = match route(db, first) {
            Ok(pair) => pair,
            Err(e) => {
                retry(db, first)?;
                return Err(e);
            }
        };
        let ack = first.n("mail_ack") > 0;
        let method = if ack { ACK } else { PULL };
        // No other reservations are leased during the blocking identity
        // probe. Re-read the first and select the others only afterwards.
        let (send, (rows, held)) = match probe(&host, method, &original)
            .and_then(|send| Ok((send, batch(db, first, &host, &original, ack)?)))
        {
            Ok(batch) => batch,
            Err(e) => {
                retry(db, first)?;
                return Err(e);
            }
        };
        let mut request = json!({"origin":original["origin"],"expectedEnvironment":original["expectedEnvironment"],
            "expectedRoot":original["expectedRoot"]});
        let keys = rows
            .iter()
            .map(|q| key(q, ack))
            .collect::<Result<Vec<_>>>()?;
        let peer = host.s("environmentId").to_owned();
        if ack {
            request["acknowledgments"] = json!(keys);
        } else {
            // This loop also delivers groups and Worker actions, so it must
            // never long-poll an idle peer while other work is waiting.
            request["waitMs"] = json!(0);
            request["cursor"] = json!(self.cursors.get(&peer).copied().unwrap_or(0));
            request["holdBack"] = json!(
                held.iter()
                    .map(|v| &v["conversationId"])
                    .collect::<Vec<_>>()
            );
            request["conversations"] = json!(keys.iter().chain(held.iter()).collect::<Vec<_>>());
        }
        let response = send(request).and_then(|v| {
            ensure!(matches_route(&original, &v), "連絡の実行先が一致しません");
            if ack {
                ensure!(v["acknowledged"] == keys.len(), "受領件数が一致しません");
            }
            array(&v, if ack { "accepted" } else { "items" }, PAGE)
                .map(<[V]>::to_vec)
                .map(|list| (list, v.n("cursor")))
        });
        let (list, cursor) = match response {
            Ok(reply) => reply,
            Err(error) => {
                for q in &rows {
                    retry(db, q)?;
                }
                return Err(error);
            }
        };
        if !ack {
            self.cursors
                .insert(peer, cursor.clamp(0, WINDOW as i64) as usize);
        }
        for (q, pair) in rows.iter().zip(&keys) {
            let applied = if ack {
                if list.contains(pair) {
                    db.exec(
                        "UPDATE peer_questions SET mail_ack=0,due=? WHERE request=? AND stopped=0
                        AND mail_ack=? AND member=? AND envelope=? AND mail_notify=0",
                        params![
                            now() + 750,
                            q["request"],
                            q["mail_ack"],
                            q["member"],
                            q["envelope"]
                        ],
                    )
                    .map(|_| ())
                } else {
                    Err(anyhow!("受領した会話が一致しません"))
                }
            } else {
                imported(q, &list)
                    .and_then(|(reply, through)| delivery::settle_mail(db, q, Ok(reply), Some(through)))
            };
            if let Err(error) = applied {
                eprintln!("連絡の確認を延期しました。{error:#}");
                retry(db, q)?;
            }
        }
        Ok(())
    }
}
