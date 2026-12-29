use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

pub(super) fn receipt(db: &Store, p: &V) -> Result<Option<V>> {
    Ok(db
        .rows(
            "SELECT * FROM peer_receipts WHERE origin=? AND request=?",
            params![p.field("origin", 64)?, p.field("requestId", 64)?],
        )?
        .pop())
}

pub(super) fn accept(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    if let Some(record) = receipt(db, p)? {
        ensure!(
            record.s("payload") == p.to_string(),
            "送信番号が同じで内容が異なります"
        );
        return status(db, p);
    }
    let cid = p.field("chatSessionId", 128)?;
    let c = db.chat(cid)?;
    ensure!(
        c["kind"] == "home" && c["bot"] == p.field("botId", 128)?,
        "相手のホームが変わりました。メンバーを選び直してください"
    );
    db.ready(&c)?;
    let body = p.field("body", 800_000)?;
    let (message, dispatch) = match p.s("kind") {
        "question" => {
            let mid = db.add(
                cid,
                "owner",
                body,
                true,
                &json!({"group":true,"purpose":"remote"}),
            )?;
            fx.wake.push(cid.to_owned());
            (Some(mid), None)
        }
        "worker" => {
            let out = workers::start(
                db,
                &json!({"chat":cid,"spec":body,"body":body,"title":p.field("title",400)?,"worktree":"current"}),
                fx,
            )?;
            (None, Some(out.n("dispatchId")))
        }
        _ => bail!("依頼方法が不正です"),
    };
    db.exec("INSERT INTO peer_receipts(origin,request,payload,chat,message,dispatch) VALUES(?,?,?,?,?,?)",
        params![p["origin"],p["requestId"],p,cid,message,dispatch])?;
    status(db, p)
}

pub fn status(db: &Store, p: &V) -> Result<V> {
    let Some(record) = receipt(db, p)? else {
        return Ok(json!({"received":false}));
    };
    if p.get("kind").is_some() && record.s("payload") != p.to_string() {
        return Ok(json!({"received":false}));
    }
    if let Some(did) = record["dispatch"].as_i64() {
        return tasks::status(db, did);
    }
    let rows=db.rows("SELECT delivery,error,manual_stop,(SELECT body FROM messages a WHERE a.chat=m.chat AND a.reply_to=m.id AND role='agent' ORDER BY id DESC LIMIT 1) AS answer FROM messages m WHERE m.id=? AND m.chat=?",params![record["message"],record["chat"]])?;
    let Some(row) = rows.first() else {
        return Ok(json!({"received":true,"finished":true,"error":"相手の会話は削除されました"}));
    };
    let done = matches!(row.s("delivery"), "failed" | "canceled" | "sent");
    let mut result = json!({"received":true,"finished":done});
    if done {
        if let Some(s) = row["answer"]
            .as_str()
            .map(silence::text)
            .filter(|v| !v.is_empty())
        {
            result["answer"] = json!(mask(db, s));
        } else {
            result["error"] = json!(if row.yes("manual_stop") {
                "相手が停止しました".to_owned()
            } else if row.s("error").is_empty() {
                "返答がありません".to_owned()
            } else {
                mask(db, row.s("error"))
            });
        }
    }
    Ok(result)
}

// Lease before touching the transport. A crash after this point can leave the
// outcome unknown, but the next runtime will never initiate a second submission.
fn claim(db: &Store) -> Result<Option<V>> {
    if !db.has(
        "SELECT 1 FROM peer_questions WHERE finished IS NULL AND due<=?",
        [now()],
    )? {
        return Ok(None);
    }
    db.tx(true,||{
        let row=db.rows("SELECT * FROM peer_questions WHERE finished IS NULL AND due<=? ORDER BY due,rowid LIMIT 1",[now()])?.pop();
        if let Some(q)=&row {
            db.exec("UPDATE peer_questions SET started=coalesce(started,?),due=? WHERE request=?",params![now(),now()+135_000,q["request"]])?;
        }
        Ok(row)
    })
}
fn contact(db: &Store, q: &V) -> Result<V> {
    let member: V = serde_json::from_str(q.s("member"))?;
    let host = match servers::lookup(db, member.s("environmentId")) {
        Ok(h) => h,
        Err(e) if q["started"].is_null() => return Ok(json!({"rejected":e.to_string()})),
        Err(e) => return Err(e),
    };
    let envelope: V = serde_json::from_str(q.s("envelope"))?;
    if q["started"].is_null() {
        return servers::send(&host, "peer.accept", envelope);
    }
    let mut p = json!({"requestId":q["request"],"origin":envelope["origin"]});
    let method = if q.yes("stopped") && q["item"].is_number() {
        "peer.cancel"
    } else if let Some(response) = q["response"].as_str() {
        let answer: V = serde_json::from_str(response)?;
        p["message"] = answer["message"].clone();
        p["body"] = answer["body"].clone();
        "peer.answer"
    } else {
        "peer.status"
    };
    servers::send(&host, method, p)
}

fn settle(db: &Store, q: &V, response: Result<V>) -> Result<()> {
    let reachable = response.is_ok();
    let reply = response.unwrap_or_else(|_| json!({}));
    let state = if reply["rejected"].is_string() {
        "failed"
    } else if reply.yes("received") || q["state"] == "sent" {
        "sent"
    } else {
        "unknown"
    };
    let finished = state == "failed" || reply.yes("finished");
    let error = reply["rejected"]
        .as_str()
        .or(reply["error"].as_str())
        .map(|s| cut(s, 1200));
    let at = now();
    let elapsed = at - q["started"].as_i64().unwrap_or(at);
    let delay = if !reply.yes("received") {
        if elapsed < 30_000 { 3000 } else { 60_000 }
    } else if elapsed < 30_000 {
        750
    } else if elapsed < 120_000 {
        2500
    } else {
        10_000
    };
    let ack = reply.yes("responded") || reply["responseError"].is_string();
    let observed = reply["observation"].is_object();
    let changed = q["state"] != state
        || finished
        || ack
        || q["item"].is_number()
            && (q.yes("reachable") != reachable
                || observed && q.s("observation") != reply["observation"].to_string());
    db.tx(true,||{
        if db.exec("UPDATE peer_questions SET state=?,due=CASE WHEN due=0 THEN 0 ELSE ? END,finished=?,answer=?,error=?,unread=?,
            observation=coalesce(?,observation),observed=coalesce(?,observed),reachable=?,
            response=CASE WHEN ? THEN NULL ELSE response END,response_error=CASE WHEN ? THEN ? ELSE response_error END
            WHERE request=? AND finished IS NULL",
            params![state,at+delay,finished.then_some(at),reply["answer"],error,finished&&q["post"].is_number(),reply["observation"],
             observed.then_some(at),reachable,ack||finished,ack,reply["responseError"],q["request"]])?>0 && finished {
            if q["item"].is_number() {
                tasks::complete(db,q,&reply,error.as_deref())?;
            } else if q["post"].is_number() && reply["answer"].is_string() {
                // Anchor at the last public post in this thread, inside the
                // same commit. Polling again must never move an answer.
                db.exec("UPDATE peer_questions SET answer_after=(
                    SELECT m.id FROM messages m JOIN chats c ON c.id=m.chat
                    WHERE c.room=(SELECT s.room FROM chats s JOIN messages p ON p.chat=s.id WHERE p.id=?1)
                     AND m.sequence IS NOT NULL ORDER BY m.sequence DESC LIMIT 1)
                    WHERE request=?2",params![q["post"],q["request"]])?;
            }
        }
        Ok(())
    })?;
    if changed {
        let room = db
            .rows(
                "SELECT c.room FROM chats c JOIN messages m ON m.chat=c.id WHERE m.id=?",
                params![q["post"]],
            )?
            .pop();
        db.signal_room(room.as_ref().and_then(|r| r["room"].as_str()))?;
    }
    Ok(())
}

pub fn start(root: &Path, active: Arc<AtomicUsize>) -> Result<std::sync::mpsc::SyncSender<()>> {
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};
    let (notify, events) = sync_channel(1);
    let db = Store::open(root)?;
    // One outbound request at a time. No transaction spans hc exec or an agent turn.
    thread::Builder::new()
        .name("pod-remote".into())
        .spawn(move || {
            loop {
                match claim(&db) {
                    Ok(Some(q)) => {
                        active.fetch_add(1, Ordering::Relaxed);
                        let reply = contact(&db, &q);
                        let _ = settle(&db, &q, reply);
                        active.fetch_sub(1, Ordering::Relaxed);
                    }
                    Ok(None) => {
                        let next = db
                            .one(
                                "SELECT min(due) AS due FROM peer_questions WHERE finished IS NULL",
                                [],
                            )
                            .ok()
                            .and_then(|r| r["due"].as_i64());
                        let wait = next.map(|n| (n - now()).clamp(1, 15_000)).unwrap_or(15_000);
                        if matches!(
                            events.recv_timeout(Duration::from_millis(wait as u64)),
                            Err(RecvTimeoutError::Disconnected)
                        ) {
                            break;
                        }
                    }
                    Err(_) => thread::sleep(Duration::from_secs(1)),
                }
            }
        })?;
    Ok(notify)
}

#[test]
fn peer_hosts_lease_survives_reopen_without_resending() -> Result<()> {
    let path = env::temp_dir().join(format!("pod-lease-{}", uid()));
    let db = Store::open(&path)?;
    let bot = db.call("bot.save", &json!({"name":"Test"}))?;
    let id = db.add(bot.s("chat"), "owner", "質問", false, &V::Null)?;
    db.exec("INSERT INTO peer_questions(request,post,address,member,envelope) VALUES('abc',?,'remote:e:b','{}','{}')",[id])?;
    let first = claim(&db)?.unwrap();
    assert!(first["started"].is_null());
    assert!(claim(&db)?.is_none());
    drop(db);
    let db = Store::open(&path)?;
    db.exec("UPDATE peer_questions SET due=1", [])?;
    let probe = claim(&db)?.unwrap();
    assert!(probe["started"].is_number());
    settle(&db, &probe, Err(anyhow!("timeout")))?;
    let unknown = db.one("SELECT * FROM peer_questions", [])?;
    assert_eq!(unknown["state"], "unknown");
    assert!(unknown["finished"].is_null());
    db.exec("UPDATE peer_questions SET due=1,stopped=1", [])?;
    let late = claim(&db)?.unwrap();
    assert!(late["started"].is_number());
    settle(
        &db,
        &late,
        Ok(json!({"received":true,"finished":true,"answer":"後から届く"})),
    )?;
    assert!(claim(&db)?.is_none());
    settle(&db, &first, Err(anyhow!("late network error")))?;
    let done = db.one("SELECT * FROM peer_questions", [])?;
    assert_eq!(done["answer"], "後から届く");
    assert!(done.yes("unread") && done.yes("stopped"));
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}

#[test]
fn peer_hosts_late_answer_stays_on_receiving_page() -> Result<()> {
    let path = env::temp_dir().join(format!("pod-order-{}", uid()));
    let db = Store::open(&path)?;
    let bot = db.call("bot.save", &json!({"name":"東"}))?;
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES('west','w','西','abc','herdr-bots',0)",[])?;
    let remote = json!({"name":"West","computer":"西","botId":"remote","chatSessionId":"home","environmentId":"west"});
    let group = db.tx(true, || {
        rooms::change(
            &db,
            "room.create",
            &json!({"name":"合同","mode":"mention","members":[bot["bot"]],"remoteBots":[remote]}),
            &mut Effects::default(),
        )
    })?;
    let send = |body: &str| {
        db.tx(true, || {
            rooms::change(
                &db,
                "room.post",
                &json!({"room":group["room"],"body":body,"nonce":body}),
                &mut Effects::default(),
            )
        })
    };
    send("@West 元の質問")?;
    let pending = claim(&db)?.unwrap();
    for i in 0..42 {
        send(&format!("途中の投稿 {i}"))?;
    }
    let answer = json!({"received":true,"finished":true,"answer":"後から届いた答え"});
    settle(&db, &pending, Ok(answer.clone()))?;
    send("次の投稿")?;
    settle(&db, &pending, Ok(answer))?;
    let read = |before: i64| {
        db.call(
            "snapshot",
            &json!({"chat":group["chat"],"roomPage":true,"before":before}),
        )
    };
    let data = read(0)?;
    let rows = data["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 40);
    let latest = &rows[38];
    assert_eq!(latest["body"], "途中の投稿 41");
    let quote = &latest["priorAnswers"][0];
    assert_eq!(quote["text"], "@West 元の質問");
    assert_eq!(quote["ask"]["reply"]["text"], "後から届いた答え");
    assert_eq!(quote["ask"]["answerAfter"], latest["id"]);
    assert_eq!(quote["id"], pending["post"]);
    assert!(!quote.to_string().contains("quoted_room_history"));
    let original = read(quote.n("id") + 1)?;
    let origin = &original["messages"][0];
    assert_eq!(origin["id"], pending["post"]);
    assert_eq!(origin["remoteAsks"][0]["answerAfter"], latest["id"]);
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}
