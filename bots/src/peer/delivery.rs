use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

pub(super) fn receipt(db: &Store, p: &V) -> Result<Option<V>> {
    rooms::verify_origin(db,p)?;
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
    let original = db.chat(p.field("chatSessionId", 128)?)?;
    let c = if p["kind"]=="question" && p.yes("homeOnceClosed") && original.yes("closed")
        && matches!(original.s("kind"), "chat"|"home") && original["bot"]==p["botId"] {
        db.one("SELECT * FROM chats WHERE bot=? AND kind='home' AND closed=0", [original.s("bot")])?
    } else { original };
    let cid = c.s("id");
    ensure!(
        (c["kind"] == "home" || p["kind"]=="mail" && c["kind"]=="chat") && c["bot"] == p.field("botId", 128)?,
        "相手のホームが変わりました。メンバーを選び直してください"
    );
    db.ready(&c)?;
    let body = if matches!(p.s("kind"),"mail"|"placedWorker") { "" } else { p.field("body", 800_000)? };
    let (message, dispatch) = match p.s("kind") {
        "mail" => (Some(messages::receive(db,p,fx)?),None),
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
        "placedWorker" => (None,Some(launch::receive(db,&c,p,fx)?.n("dispatchId"))),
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
    let result = status(db, p)?;
    // A notice completes on admission. Keep that result even if the chat
    // disappears before the sender's first poll.
    if p["kind"]=="mail" && result.yes("finished") {
        db.exec("UPDATE peer_receipts SET mail_result=? WHERE origin=? AND request=? AND mail_result IS NULL",
            params![result,p["origin"],p["requestId"]])?;
    }
    Ok(result)
}

pub fn status(db: &Store, p: &V) -> Result<V> {
    let Some(record) = receipt(db, p)? else {
        return Ok(json!({"received":false}));
    };
    if p.get("kind").is_some() && record.s("payload") != p.to_string() {
        return Ok(json!({"received":false}));
    }
    if record.s("request").starts_with("msg_"){
        let envelope:V=serde_json::from_str(record.s("payload"))?;
        if envelope["kind"]=="mail" {return messages::status(db,p,&record,&envelope);}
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
    if let Some(mail)=room_mail::page(db,&record,p)? {
        result["roomMail"]=mail;
    }
    Ok(result)
}

// A new group question follows the main room's home, even in a thread.
// Existing receipts still need polling, and workers have no originating post.
// Use the same predicate for the timer so a blocked due row cannot spin it.
const ELIGIBLE: &str = "((q.mail_ack>0 AND q.stopped=0) OR (q.room_watch=1 AND q.stopped=0 AND q.finished IS NOT NULL
         AND EXISTS(SELECT 1 FROM messages m JOIN chats c ON m.chat=c.id JOIN rooms r ON r.id=c.room
            JOIN peer_seats s ON s.room=r.id AND s.address=q.address
            JOIN pod_servers h ON h.id=json_extract(q.member,'$.environmentId') AND h.enabled=1
            WHERE m.id=q.post AND r.archived=0)) OR (q.finished IS NULL AND (
    q.started IS NOT NULL OR q.post IS NULL OR EXISTS(
        SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat
        LEFT JOIN rooms r ON r.id=c.room LEFT JOIN rooms g ON g.id=coalesce(r.main,r.id)
        WHERE m.id=q.post AND (c.room IS NULL OR
            (r.archived=0 AND g.archived=0 AND nullif(g.home,'') IS NOT NULL))
    ))))";

fn next_due(db: &Store) -> Result<Option<i64>> {
    let sql = format!("SELECT min(q.due) AS due FROM peer_questions q WHERE {ELIGIBLE}");
    Ok(db.one(&sql, [])?["due"].as_i64())
}

// Lease before touching the transport. A crash after this point can leave the
// outcome unknown, but the next runtime will never initiate a second submission.
pub(super) fn claim(db: &Store) -> Result<Option<V>> {
    claim_next(db,&[])
}
fn claim_next(db:&Store, busy:&[String])->Result<Option<V>> {
    if next_due(db)?.is_none_or(|due| due > now()) {
        return Ok(None);
    }
    db.tx(true, || {
        let sql = format!(
            "SELECT q.* FROM peer_questions q WHERE {ELIGIBLE}
            AND q.due<=?1 AND (json_array_length(?2)=0 OR (q.post IS NOT NULL
                AND q.item IS NULL AND substr(q.request,1,4)!='msg_' AND json_valid(q.member)
                AND json_extract(q.member,'$.environmentId') NOT IN (SELECT value FROM json_each(?2))))
            ORDER BY q.due,q.rowid LIMIT 1"
        );
        let row = db.rows(&sql, params![now(),json!(busy)])?.pop();
        lease(db, row)
    })
}

// Called inside the writer transaction. A background listener and the
// originating CLI must never both start delivery of the same message.
fn lease(db: &Store, row: Option<V>) -> Result<Option<V>> {
    if let Some(q) = &row {
        db.exec(
            "UPDATE peer_questions SET started=coalesce(started,?),due=? WHERE request=?",
            params![now(), now() + 135_000, q["request"]],
        )?;
    }
    Ok(row)
}

// A session CLI cannot start an owner listener. Claim only its newly
// committed client message, never the next available job or a retry.
pub(super) fn claim_client(db: &Store, request: &str, chat: &str, pair: &V) -> Result<Option<V>> {
    ensure!(messages::identifier(request, "msg_") && pair.is_object(), "指名先を確認してください");
    db.tx(true, || {
        let row = db.rows(
            "SELECT q.* FROM peer_questions q JOIN messages m ON m.id=q.post
             WHERE q.request=? AND m.chat=? AND m.role='outgoing' AND m.purpose='remote-mail'
               AND q.started IS NULL AND q.finished IS NULL AND q.stopped=0 AND q.due<=?
               AND json_extract(q.member,'$.mentionBinding') IS NOT NULL
               AND json_extract(q.envelope,'$.address.pair')=?",
            params![request,chat,now(),pair.to_string()],
        )?.pop();
        lease(db, row)
    })
}

pub(super) fn send_client(db: &Store, request: &str, chat: &str, pair: &V) -> Result<()> {
    if let Some(row) = claim_client(db, request, chat, pair)? {
        send_claim(db, &row);
    }
    Ok(())
}

fn contact(db: &Store, q: &V) -> Result<V> {
    if q.s("request").starts_with("msg_") {
        return relay::contact_mail(db,q,rpc::machines::probe_mail);
    }
    let envelope: V = serde_json::from_str(q.s("envelope"))?;
    // Only bind_home can install expectedRoot, and it must commit before
    // peer.accept. A lost lease before that commit proves nothing was sent.
    if envelope["kind"]=="placedWorker" && q["started"].is_number() && envelope["expectedRoot"].is_null() {
        return Ok(json!({"rejected":"委任先の確認中に中断しました。依頼は未送信です","notSent":true}));
    }
    let member: V = serde_json::from_str(q.s("member"))?;
    let host = match servers::lookup(db, member.s("environmentId")) {
        Ok(h) => h,
        Err(e) if q["started"].is_null() => return Ok(json!({"rejected":e.to_string()})),
        Err(e) => return Err(e),
    };
    ensure!(envelope["kind"]!="mail","連絡の送信番号が不正です");
    let placed=envelope["kind"]=="placedWorker";
    if placed {
        if member["binding"]["route"]!=roster::route(&host)
            || envelope["expectedEnvironment"]!=host["environmentId"]
            || envelope["botId"]!=member["botId"] || envelope["requestId"]!=q["request"]
            || envelope["origin"]!=servers::identity(db)? {
            if q["started"].is_number(){bail!("委任時の登録先が変わりました");}
            return Ok(json!({"rejected":"送信先が変更されたため委任を中止しました"}));
        }
        if q["started"].is_null() {
            let prepared=servers::send(&host,"peer.roster",json!({"includeWithoutHome":true}))
                .and_then(|catalog|launch::bind_home(db,q,&host,&catalog));
            let frame=match prepared {
                Ok(frame)=>frame,
                Err(e)=>return Ok(json!({"rejected":e.to_string()})),
            };
            return rpc::machines::send_peer_checked(&host,frame,||launch::active(db,q,&member));
        }
        ensure!(!envelope.s("expectedRoot").is_empty() && envelope["expectedRoot"]==member["binding"]["root"],
            "委任先を確認できないため再送しません");
    }
    if envelope["kind"]=="question" {
        if member["binding"]["route"]!=roster::route(&host)
            || envelope["expectedEnvironment"]!=host["environmentId"]
            || envelope.s("expectedRoot").is_empty() || envelope["expectedRoot"]!=member["binding"]["root"]
            || envelope["origin"]!=servers::identity(db)? {
            if q["started"].is_number(){bail!("質問時の登録先が変わりました");}
            return Ok(json!({"rejected":"登録先が変更されたため質問を中止しました"}));
        }
        if q["started"].is_number() {
            return rpc::machines::send_checked(&host,"peer.status",json!({"requestId":q["request"],"origin":envelope["origin"],
                "roomAddress":envelope["roomAddress"],"roomAfter":q.n("room_cursor"),
                "expectedEnvironment":host["environmentId"],"expectedRoot":envelope["expectedRoot"]}));
        }
        let active=||->Result<bool>{
            if !db.features()?.bots || !servers::lookup(db,member.s("environmentId")).is_ok_and(|h|
                member["binding"]["route"]==roster::route(&h)) || !runtime::GroupWrites::new(db)?.owns_database() {
                return Ok(false);
            }
            db.has("SELECT 1 FROM peer_questions q JOIN messages m ON m.id=q.post
            JOIN chats c ON c.id=m.chat JOIN rooms r ON r.id=c.room JOIN peer_seats seat ON seat.room=r.id AND seat.address=q.address
            WHERE q.request=? AND m.id=? AND q.finished IS NULL AND q.stopped=0 AND r.archived=0
              AND json_extract(seat.member,'$.binding.route')=json_extract(q.member,'$.binding.route')
              AND json_extract(seat.member,'$.binding.root')=json_extract(q.member,'$.binding.root')
              AND json_extract(seat.member,'$.chatSessionId')=json_extract(q.member,'$.chatSessionId')
              AND json_extract(seat.member,'$.joinedAfter')=json_extract(q.member,'$.joinedAfter')",
            params![q["request"],q["post"]])
        };
        if !active()?{return Ok(json!({"rejected":"グループの送信先が変更されたか停止しました"}));}
        return rpc::machines::send_peer_checked(&host,envelope,active);
    }
    if q["started"].is_null() {
        if q["post"].is_number() && !db.has("SELECT 1 FROM peer_questions q JOIN messages m ON m.id=q.post
            JOIN chats c ON c.id=m.chat JOIN rooms r ON r.id=c.room JOIN peer_seats seat ON seat.room=r.id AND seat.address=q.address
            WHERE q.request=? AND m.id=? AND q.finished IS NULL AND q.stopped=0 AND r.archived=0",
            params![q["request"],q["post"]])? {
            return Ok(json!({"rejected":"グループの送信先が変更されたか停止しました"}));
        }
        return servers::send(&host, "peer.accept", envelope);
    }
    let mut p = json!({"requestId":q["request"],"origin":envelope["origin"]});
    if placed {
        p["expectedRoot"]=envelope["expectedRoot"].clone();
        p["expectedEnvironment"]=envelope["expectedEnvironment"].clone();
    }
    let send=|method:&str,args:V| if placed {
        rpc::machines::send_checked(&host,method,args)
    }else{
        servers::send(&host,method,args)
    };
    let method = if q.yes("stopped") && q["item"].is_number() {
        // An older peer cannot prove whether a person kept the terminal.
        // Do not turn an unavailable observation into permission to stop.
        let mut current = send("peer.status",p.clone())?;
        if current.yes("finished") { return Ok(current); }
        if current["observation"]["keepOpen"]!=false {
            current["stopRefused"]=json!(if current["observation"]["keepOpen"]==true {
                "terminal_kept_open"
            } else {"stop_unknown"});
            return Ok(current);
        }
        "peer.cancel"
    } else if let Some(response) = q["response"].as_str() {
        let answer: V = serde_json::from_str(response)?;
        p["message"] = answer["message"].clone();
        p["body"] = answer["body"].clone();
        if answer["afterAnswer"].is_i64() {
            p["generation"]=answer["generation"].clone();
            p["afterAnswer"]=answer["afterAnswer"].clone();
        }
        "peer.answer"
    } else {
        "peer.status"
    };
    send(method,p)
}

pub(super) fn settle(db: &Store, q: &V, response: Result<V>) -> Result<()> {
    settle_mail(db,q,response,None)
}

pub(super) fn settle_mail(db: &Store, q: &V, response: Result<V>, pulled:Option<i64>) -> Result<()> {
    let through = pulled.unwrap_or(0);
    let reachable = response.as_ref().is_ok_and(|r|!r.yes("notSent"));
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
    let group_answer = q["post"].is_number() && q["item"].is_null() && !q.s("request").starts_with("msg_");
    let answer = if group_answer {
        reply["answer"].as_str().map(silence::text).filter(|s|!s.trim().is_empty())
            .map(|s| json!(group::pages::head(s,64_000))).unwrap_or(V::Null)
    } else { reply["answer"].clone() };
    let unread=finished && q["post"].is_number() && (!group_answer ||
        state=="sent" && (answer.is_string() || error.as_deref().is_some_and(|s|!s.trim().is_empty())));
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
    if group_answer && reply["roomMail"].is_object() && state=="sent" {
        let changed=db.tx(true,||room_mail::place(db,q,&reply,at,delay))?;
        if changed {
            let room=db.one("SELECT c.room FROM chats c JOIN messages m ON m.chat=c.id WHERE m.id=?",params![q["post"]])?;
            db.signal_room(room["room"].as_str())?;
        }
        return Ok(());
    }
    if group_answer && q["finished"].is_number() && q.yes("room_watch") {
        db.tx(true,||db.exec("UPDATE peer_questions SET room_watch=?,due=?,reachable=?
            WHERE request=? AND room_cursor=? AND room_watch=1",
            params![!reachable,at+delay,reachable,q["request"],q["room_cursor"]]))?;
        return Ok(())
    }
    let refused = reply["stopRefused"].is_string();
    let ack = reply.yes("responded") || reply["responseError"].is_string();
    let observed = reply["observation"].is_object();
    let changed = refused || q["state"] != state
        || finished
        || ack
        || q["item"].is_number()
            && (q.yes("reachable") != reachable
                || observed && q.s("observation") != reply["observation"].to_string());
    let saved=db.tx(true,||{
        // An empty Pull still depends on the receipt position used to issue it.
        // Neither it nor a late transport error may undo a newer admission.
        if (pulled.is_some() || state=="unknown" && q.s("request").starts_with("msg_"))
            && !relay::current(db,q)? {return Ok(false);}
        // The original lease may have finished binding the home since this
        // recovery pass read the unbound envelope. Never fail a possible send.
        if reply.yes("notSent") && q["started"].is_number() && !db.has(
            "SELECT 1 FROM peer_questions WHERE request=? AND envelope=?",
            params![q["request"],q["envelope"]])? {return Ok(false);}
        // A late acknowledgment of A must never clear a pending B.
        if ack && q["item"].is_number() && !db.has(
            "SELECT 1 FROM peer_questions WHERE request=? AND response IS ? AND stopped=0",
            params![q["request"],q["response"]])? {return Ok(false);}
        if refused {
            db.exec("UPDATE peer_questions SET stopped=0,response_error=? WHERE request=? AND finished IS NULL",
                params![reply["stopRefused"],q["request"]])?;
        }
        let saved=db.exec("UPDATE peer_questions SET state=?,due=CASE WHEN due=0 THEN 0 ELSE ? END,finished=?,answer=?,error=?,unread=?,
            observation=coalesce(?,observation),observed=coalesce(?,observed),reachable=?,
            response=CASE WHEN ? THEN NULL ELSE response END,response_error=CASE WHEN ? THEN ? ELSE response_error END
            WHERE request=? AND finished IS NULL AND (?=0 OR answer IS NULL)",
            params![state,at+delay,finished.then_some(at),answer,error,unread,reply["observation"],
             observed.then_some(at),reachable,ack||finished,ack,reply["responseError"],q["request"],group_answer])?>0;
        if saved && through>0 {
            // Until notification succeeds even a restarted delivery loop
            // may only retry the notification, never acknowledge this result.
            db.exec("UPDATE peer_questions SET mail_ack=?,mail_notify=?,due=? WHERE request=?",
                params![through,changed,if changed {at+3000} else {at},q["request"]])?;
        }
        if saved && finished {
            if q.s("request").starts_with("msg_"){
                messages::complete(db,q,&reply,error.as_deref())?;
            } else if q["item"].is_number() {
                tasks::complete(db,q,&reply,error.as_deref())?;
            } else if q["post"].is_number() && answer.is_string() {
                // Anchor at the last public post in this thread, inside the
                // same commit. Polling again must never move an answer.
                db.exec("UPDATE peer_questions SET answer_after=(
                    SELECT nullif(m.id,?1) FROM messages m JOIN chats c ON c.id=m.chat
                    WHERE c.room=(SELECT s.room FROM chats s JOIN messages p ON p.chat=s.id WHERE p.id=?1)
                     AND m.sequence IS NOT NULL ORDER BY m.sequence DESC LIMIT 1)
                    WHERE request=?2",params![q["post"],q["request"]])?;
            }
        }
        Ok(saved)
    })?;
    if changed && saved {
        if through>0 {return relay::notify(db,q,through);}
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

static IN_FLIGHT:std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>>=
    std::sync::LazyLock::new(std::sync::Mutex::default);
pub(crate) fn sending(id:&str)->bool{
    IN_FLIGHT.lock().unwrap().contains(id)
}
fn send_claim(db:&Store,q:&V) {
    let key=q.s("request");
    if !IN_FLIGHT.lock().unwrap().insert(key.into()) {return;}
    let reply=contact(db,q);
    if let Err(error)=settle(db,q,reply) {
        eprintln!("別のコンピューターの配信結果を保存できません。{error:#}");
    }
    IN_FLIGHT.lock().unwrap().remove(key);
}

fn parallel_claim(db:&Store,busy:&[String],open:impl FnOnce(&Path)->Result<Store>)->Result<Option<(Store,V)>>{
    let peer=open(&db.root)?;
    ensure!(peer.database==db.database,"送信元の保存先が変更されました");
    let Some(q)=claim_next(&peer,busy)? else{return Ok(None);};
    Ok(Some((peer,q)))
}

// Lease no more than one message for each environment. Other kinds of work
// keep the existing serial path. Do not keep a database lock across hc.
fn send_batch(db:&Store,first:&V,mail:&mut relay::Relay){
    if relay::enabled(first) {
        if let Err(error)=mail.sync_checked(db,first,rpc::machines::probe_mail) {
            eprintln!("別のコンピューターの連絡を確認できません。{error:#}");
        }
        return;
    }
    if first["post"].is_null() || first["item"].is_number() || first.s("request").starts_with("msg_"){
        send_claim(db,first);
        return;
    }
    let environment=|q:&V| serde_json::from_str::<V>(q.s("member")).ok()
        .map(|m|m.s("environmentId").to_owned()).unwrap_or_default();
    let mut busy=vec![environment(first)];
    thread::scope(|scope|{
        while busy.len()<4 {
            let Ok(Some((peer,q)))=parallel_claim(db,&busy,|path|Store::open(path)) else {break};
            busy.push(environment(&q));
            let job=q.clone();
            if thread::Builder::new().name("pod-group-send".into()).spawn_scoped(scope,move||{
                send_claim(&peer,&job);
            }).is_err() {send_claim(db,&q);}
        }
        send_claim(db,first);
    });
}

pub fn start(root: &Path, active: Arc<AtomicUsize>) -> Result<std::sync::mpsc::SyncSender<()>> {
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};
    let (notify, events) = sync_channel(1);
    let db = Store::open(root)?;
    thread::Builder::new()
        .name("pod-remote".into())
        .spawn(move || {
            let mut mail=relay::Relay::default();
            loop {
                match claim(&db) {
                    Ok(Some(q)) => {
                        active.fetch_add(1, Ordering::Relaxed);
                        send_batch(&db,&q,&mut mail);
                        active.fetch_sub(1, Ordering::Relaxed);
                    }
                    Ok(None) => {
                        let next = next_due(&db).ok().flatten();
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
fn legacy_home_holds_only_new_group_sends_until_promotion() -> Result<()> {
    let path = env::temp_dir().join(format!("pod-home-lease-{}", uid()));
    let db = Store::open(&path)?;
    let bot = db.call("bot.save", &json!({"name":"東"}))?;
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES('west','w','西','abc','herdr-bots',0)",[])?;
    let remote = json!({"name":"West","computer":"西","botId":"remote","chatSessionId":"home","environmentId":"west"});
    // Supply a saved roster here, without asking a real remote host for one.
    let create = |name: &str| {
        db.tx(true, || {
            rooms::change(
                &db,
                "room.create",
                &json!({"name":name,"mode":"mention","members":[bot["bot"]],"remoteBots":[remote]}),
                &mut Effects::default(),
            )
        })
    };
    let legacy = create("旧室")?;
    let thread = db.call("room.thread", &json!({"room":legacy["room"],"name":"子室"}))?;
    let healthy = create("通常室")?;
    let post = |room: &V, body: &str| {
        db.call(
            "room.post",
            &json!({"room":room["room"],"body":body,"nonce":body}),
        )
    };
    let old = post(&legacy, "@West 送信済み")?;
    let previous = claim(&db)?.unwrap();
    assert_eq!(previous["post"], old["message"]);
    assert!(previous["started"].is_null());
    db.exec("UPDATE rooms SET home='' WHERE id=?", [legacy.s("room")])?;
    db.conn.execute_batch(
        "CREATE TRIGGER reject_promotion BEFORE UPDATE OF home ON rooms
         WHEN old.home='' BEGIN SELECT RAISE(ABORT,'promotion rejected'); END;",
    )?;
    let failed = runtime::recover(&db)?;
    assert!(
        failed["errors"].to_string().contains("promotion rejected"),
        "{failed}"
    );
    let pending = post(&thread, "@everyone 全員へ")?;
    let request = &pending["remoteAsks"][0]["requestId"];
    assert!(request.is_string());
    let original = db.one(
        "SELECT * FROM peer_questions WHERE request=?",
        params![request],
    )?;
    assert!(original["started"].is_null());
    assert!(db.has(
        "SELECT 1 FROM messages WHERE id=? AND delivery='queued' AND error=''",
        [pending.n("message")],
    )?);
    assert!(claim(&db)?.is_none());
    assert!(next_due(&db)?.is_some_and(|due| due > now()));

    let normal = post(&healthy, "@West 通常の依頼")?;
    let item = db.call(
        "item.add",
        &json!({"chat":bot["chat"],"title":"調査","state":"planned"}),
    )?;
    let mut worker = remote.clone();
    worker["item"] = item["item"].clone();
    let delegated = db.tx(true, || tasks::reserve(&db, &worker))?;
    assert_eq!(claim(&db)?.unwrap()["post"], normal["message"]);
    assert_eq!(claim(&db)?.unwrap()["request"], delegated["requestId"]);
    db.exec(
        "UPDATE peer_questions SET due=0 WHERE request=?",
        params![previous["request"]],
    )?;
    let probe = claim(&db)?.unwrap();
    assert_eq!(probe["request"], previous["request"]);
    assert!(probe["started"].is_number());
    assert!(claim(&db)?.is_none());
    assert_eq!(
        db.one(
            "SELECT * FROM peer_questions WHERE request=?",
            params![request]
        )?,
        original
    );

    // Keep the local seat paused while exercising the remote lease path.
    db.exec("UPDATE bots SET paused=1 WHERE id=?", [bot.s("bot")])?;
    db.conn.execute_batch("DROP TRIGGER reject_promotion")?;
    let restored = runtime::recover(&db)?;
    assert_eq!(restored["errors"], json!([]), "{restored}");
    assert_eq!(restored["woken"], 0);
    assert_eq!(next_due(&db)?, Some(0));
    assert_eq!(claim(&db)?.unwrap(), original);
    assert!(claim(&db)?.is_none());
    db.exec(
        "UPDATE peer_questions SET due=0 WHERE request=?",
        params![request],
    )?;
    let probe = claim(&db)?.unwrap();
    assert_eq!(&probe["request"], request);
    assert!(probe["started"].is_number());
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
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

#[test]
fn room_checked_route_and_unread_receipts() -> Result<()> {
    let path=env::temp_dir().join(format!("pod-checked-{}",uid()));
    let db=Store::open(&path)?;
    let a=db.call("bot.save",&json!({"name":"A"}))?;
    let b=db.call("bot.save",&json!({"name":"B"}))?;
    let mut remote=vec![];
    for env in ["east","west"] {
        db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES(?1,?1,?1,?1,'herdr-bots',0)",[env])?;
        let route=roster::route(&servers::lookup(&db,env)?);
        remote.push(json!({"name":env,"computer":env,"botId":"remote","chatSessionId":"home","environmentId":env,
           "binding":{"root":"/destination","route":route}}));
    }
    let call=|method:&str,p:V|db.tx(true,||rooms::change(&db,method,&p,&mut Effects::default()));
    let group=call("room.create",json!({"name":"room","members":[a["bot"],b["bot"]],"remoteBots":remote}))?;
    let room=group.s("room");
    let label=r"[Image](orca-image:abc) /Users/Alice Smith/agent-session-attachments/00000000-0000-0000-0000-000000000000/photo.png
C:\Users\Carol Smith\agent-session-attachments\abc\other.png";
    call("room.post",json!({"room":room,"body":label}))?;
    let post=call("room.post",json!({"room":room,"body":format!("@east @west {label}")}))?;
    assert!(!post.to_string().contains("/destination"));
    let one=claim(&db)?.unwrap();
    let env=vec!["east".to_owned()];
    assert!(parallel_claim(&db,&env,|_|bail!("open failed")).is_err());
    assert_eq!(db.one("SELECT count(*) AS n FROM peer_questions WHERE started IS NULL",[])?.n("n"),1);
    let (_,two)=parallel_claim(&db,&env,|path|Store::open(path))?.unwrap();
    assert!(two["started"].is_null());
    let frame:V=serde_json::from_str(one.s("envelope"))?;
    assert_eq!(frame["expectedEnvironment"],"east");
    assert_eq!(frame["expectedRoot"],"/destination");
    for leaked in ["Alice","Carol","orca-image","photo.png","other.png"] {assert!(!frame.s("body").contains(leaked),"{leaked}");}
    assert!(accept(&db,&frame,&mut Effects::default()).is_err());
    let mut wrong=frame.clone();
    wrong["expectedEnvironment"]=json!(servers::identity(&db)?);
    assert!(accept(&db,&wrong,&mut Effects::default()).is_err());
    db.exec("UPDATE pod_servers SET core='changed' WHERE id='east'",[])?;
    assert!(contact(&db,&one)?["rejected"].is_string());
    db.exec("INSERT INTO settings(name,value) VALUES('mods/off/bots','1')",[])?;
    assert!(contact(&db,&two)?["rejected"].is_string());
    for body in ["@west 宛","@A 宛","@everyone 宛"]{
        assert!(call("room.post",json!({"room":room,"body":body})).is_err());
    }
    db.exec("DELETE FROM settings WHERE name='mods/off/bots'",[])?;
    settle(&db,&one,Ok(json!({"received":true,"finished":true,"answer":"first"})))?;
    let visible=group::posted(&db,post.n("message"))?["remoteAsks"][0].clone();
    assert!(visible["answeredAt"].is_number());
    settle(&db,&two,Ok(json!({"received":true,"finished":true,"answer":"later"})))?;
    let mut read=json!({"chat":group["chat"],"room":room,"seen":post["message"],
       "expectedEnvironment":servers::identity(&db)?,"expectedRoot":db.root,
       "answersSeen":[{"id":visible["requestId"],"at":0}]});
    db.call("chat.seen",&read)?;
    let unread=||db.one("SELECT count(*) AS n FROM peer_questions WHERE unread=1",[]).map(|v|v.n("n"));
    assert_eq!(unread()?,2);
    read["answersSeen"][0]["at"]=visible["answeredAt"].clone();
    db.call("chat.seen",&read)?;
    assert_eq!(unread()?,1);
    db.exec("UPDATE chats SET closed=1 WHERE id=?",params![group["chat"]])?;
    let live=rooms::members(&db,room)?[0]["id"].clone();
    let list=db.call("snapshot",&json!({"chat":live,"roomPage":true}))?;
    assert_eq!(list["chats"].as_array().unwrap().iter().find(|s|s["id"]==live).unwrap()["unread"],1);
    db.call("chat.batch-seen",&json!({"sessionIds":[live]}))?;
    assert_eq!(unread()?,0);
    for (answer,expected) in [(json!({"rejected":"拒否"}),0),
       (json!({"received":true,"finished":true,"answer":"  "}),0),
       (json!({"received":true,"finished":true,"error":"通知"}),1)]{
       call("room.post",json!({"room":room,"body":"@west 返事"}))?;
       let q=claim(&db)?.unwrap();
       settle(&db,&q,Ok(answer))?;
       assert_eq!(unread()?,expected);
       assert_ne!(group::profile(&db,room)?["latest"]["text"],"通知");
    }
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}

#[test]
fn review_interrupted_before_home_binding() -> Result<()> {
    let root = env::temp_dir().join(format!("pod-unbound-{}", uid()));
    let db = Store::open(&root)?;
    let bot = db.call("bot.save", &json!({"name":"調整"}))?;
    let item = db.call("item.add", &json!({"chat":bot["chat"],"title":"確認","state":"planned"}))?;
    let member = json!({"environmentId":"west","botId":"other","computer":"西","name":"他"});
    let envelope = json!({"kind":"placedWorker","requestId":uid(),"origin":servers::identity(&db)?});
    db.tx(true, || tasks::enqueue(&db,item.n("item"),&member,&envelope,"確認"))?;
    assert!(claim(&db)?.unwrap()["started"].is_null());
    drop(db);
    let db = Store::open(&root)?;
    db.exec("UPDATE peer_questions SET due=0", [])?;
    let recovery = claim(&db)?.unwrap();
    assert!(recovery["started"].is_number());
    let result = contact(&db,&recovery)?;
    assert!(result.yes("notSent"));
    settle(&db,&recovery,Ok(result))?;
    let saved = db.one("SELECT state,finished,error FROM peer_questions",[])?;
    assert!(saved["state"]=="failed" && saved["finished"].is_number() && saved.s("error").contains("未送信"));
    assert_eq!(db.one("SELECT state FROM items WHERE id=?",params![item["item"]])?["state"],"needs_you");
    assert!(claim(&db)?.is_none());
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}
