//! Return only the explicitly addressed answer stream. A request is scoped
//! to one registered host and one thread; a completed conversation is not
//! permission to forward other messages subsequently written in that home.
use super::*;

const SAVED: usize = 64_000;
const WINDOW: i64 = 24 * 60 * 60 * 1000;
// Each text can expand to six bytes per UTF-16 unit when encoded as JSON.
const PAGE: usize = 8;

pub(super) fn room_address(origin: &str, room: &str) -> String {
    store::hash(&json!([origin, room]).to_string())
}

// Read an ordered page including children whose final response still belongs
// to this exact question. No lookups by bot name or by time of last activity.
pub(super) fn page(db: &Store, receipt: &V, p: &V) -> Result<Option<V>> {
    let envelope: V = serde_json::from_str(receipt.s("payload"))?;
    if envelope["kind"] != "question" || envelope["roomProtocol"] != 1 {
        return Ok(None);
    }
    let address = envelope.field("roomAddress", 64)?;
    let chat = receipt.field("chat", 128)?;
    let mid = receipt["message"].as_i64().context("質問がありません")?;
    ensure!(
        p["origin"] == envelope["origin"]
            && p["requestId"] == envelope["requestId"]
            && envelope["expectedEnvironment"] == servers::identity(db)?
            && p["expectedEnvironment"] == envelope["expectedEnvironment"]
            && p["expectedRoot"] == envelope["expectedRoot"]
            && p["roomAddress"] == address,
        "質問の宛先が変わりました"
    );
    rooms::verify_origin(db, p)?;
    let after = p["roomAfter"].as_i64().unwrap_or(0);
    ensure!(after >= 0, "回答位置を確認してください");
    let mut rows = db.rows(
        "SELECT a.id AS seq,a.body,a.created AS at FROM messages a
        JOIN messages src ON src.chat=a.chat AND src.id=a.reply_to
        JOIN messages q ON q.id=?1 AND q.chat=src.chat AND q.purpose='remote'
        WHERE a.chat=?2 AND a.role='agent' AND a.id>?3 AND
        (src.id=q.id OR (src.root=q.id AND src.role IN ('report','answer') AND src.delivery='sent'))
        ORDER BY a.id LIMIT ?4",
        params![mid, chat, after, PAGE + 1],
    )?;
    if after < mid
        && let Some(raw) = receipt["room_silent"].as_str()
    {
        rows.insert(0, json!({"seq":mid,"body":raw,"at":now()}));
    }
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    for row in &mut rows {
        let text = mask(db, row.s("body"));
        let kept = group::pages::head(&text, SAVED);
        row["cut"] = json!(text.len() != kept.len());
        row["body"] = json!(kept);
    }
    let watching=more || db.has("SELECT 1 FROM messages WHERE chat=?1 AND root=?2
        AND delivery IN ('running','queued','held') AND (id=?2 OR role IN ('answer','report'))
        UNION ALL SELECT 1 FROM dispatches d JOIN messages m ON m.id=d.origin WHERE d.parent=?1 AND m.root=?2 AND d.state IN ('running','waiting')
        UNION ALL SELECT 1 FROM mail_requests r JOIN messages m ON m.id=r.message
        WHERE m.root=?2 AND m.source=?1 AND r.ended IS NULL",params![chat,mid])?;
    Ok(Some(
        json!({"roomAddress":address,"origin":envelope["origin"],"environmentId":envelope["expectedEnvironment"],
        "botId":envelope["botId"],"requestId":receipt["request"],"after":after,"answers":rows,"watch":watching,"more":more}),
    ))
}

fn validate(db: &Store, q: &V, mail: &V) -> Result<(i64, i64)> {
    let env: V = serde_json::from_str(q.s("envelope"))?;
    let member: V = serde_json::from_str(q.s("member"))?;
    let room=db.one("SELECT c.room,(SELECT l.post FROM room_order l WHERE l.room=c.room ORDER BY l.sequence DESC LIMIT 1) AS last_post
        FROM messages m JOIN chats c ON m.chat=c.id JOIN rooms r ON r.id=c.room
        WHERE m.id=? AND c.room IS NOT NULL",params![q["post"]])?;
    let origin = servers::identity(db)?;
    ensure!(
        env["roomProtocol"] == 1
            && env["roomAddress"] == room_address(&origin, room.s("room"))
            && mail["roomAddress"] == env["roomAddress"]
            && mail["origin"] == origin
            && env["origin"] == origin
            && mail["botId"] == env["botId"]
            && env["botId"] == member["botId"]
            && mail["environmentId"] == member["environmentId"]
            && env["expectedEnvironment"] == member["environmentId"]
            && q["address"] == roster::address(&member)
            && mail["requestId"] == q["request"]
            && env["requestId"] == q["request"]
            && env["kind"] == "question"
            && q["item"].is_null(),
        "グループの回答元を照合できません"
    );
    Ok((
        room["last_post"]
            .as_i64()
            .context("グループの投稿がありません")?,
        q.n("post"),
    ))
}

// Update the primary answer in place. Later answers have independent read
// marks. The returned bit controls the post-commit room notification.
pub(super) fn place(db: &Store, q: &V, reply: &V, at: i64, delay: i64) -> Result<bool> {
    ensure!(!db.conn.is_autocommit(), "回答は一括保存してください");
    let mail = &reply["roomMail"];
    let (anchor, post) = validate(db, q, mail)?;
    let current = db.one(
        "SELECT * FROM peer_questions WHERE request=?",
        params![q["request"]],
    )?;
    ensure!(
        current["post"] == q["post"]
            && current["envelope"] == q["envelope"]
            && current["member"] == q["member"]
            && current["address"] == q["address"],
        "質問の宛先が変わりました"
    );
    let mut cursor = current.n("room_cursor");
    if mail["after"].as_i64() != Some(cursor) || current["state"] == "failed" {
        return Ok(false);
    }
    let mut rows = mail["answers"]
        .as_array()
        .context("回答一覧がありません")?
        .clone();
    ensure!(rows.len() <= PAGE, "回答が多すぎます");
    rows.sort_by_key(|m| m.n("seq"));
    let last_local = db
        .one("SELECT coalesce(max(id),0) AS n FROM messages", [])?
        .n("n");
    let mut first = current["answer"].is_null();
    let mut changed = current["state"] != "sent";
    for row in rows {
        let seq = row["seq"]
            .as_i64()
            .filter(|s| *s > 0)
            .context("回答の順序が不明です")?;
        if seq <= cursor {
            continue;
        }
        cursor = seq;
        let raw = row["body"].as_str().context("回答の本文がありません")?;
        let visible = silence::text(raw).trim();
        if row.yes("read") && !first {
            continue;
        }
        let body = group::pages::head(raw, SAVED);
        let cut = row.yes("cut") || body.len() != raw.len();
        let received = row["at"].as_i64().unwrap_or(at).clamp(0, at);
        let preview =
            (!visible.is_empty() && !row.yes("read")).then(|| group::pages::head(visible, 500));
        let unread = preview.is_some() && at - received <= WINDOW;
        db.exec(
            "INSERT INTO settings(name,value) VALUES('peer.room.order','1')
            ON CONFLICT(name) DO UPDATE SET value=CAST(value AS INTEGER)+1",
            [],
        )?;
        let position = db
            .one(
                "SELECT CAST(value AS INTEGER) AS n FROM settings WHERE name='peer.room.order'",
                [],
            )?
            .n("n");
        if first {
            db.exec("UPDATE peer_questions SET answer=?,answer_after=?,finished=?,room_cut=?,room_preview=?,room_placed=?,room_local=?,room_position=?,unread=?,error=NULL WHERE request=?",
                params![body,(anchor!=post).then_some(anchor),received,cut,preview,at,last_local,position,unread,q["request"]])?;
            first = false;
        } else {
            let key = format!("reply:{}:{seq}", q.s("request"));
            db.exec("INSERT INTO peer_room_answers(id,request,sequence,after_post,body,received,truncated,preview,placed,last_local,position,unread)
                VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",params![key,q["request"],seq,anchor,body,received,cut,preview,at,last_local,position,unread])?;
        }
        changed = true;
    }
    if first && reply.yes("finished") && current["error"].is_null() && !mail.yes("more") {
        let notice = if reply.s("error").trim().is_empty() {
            "返答がありません".to_owned()
        } else {
            cut(reply.s("error"), 1200)
        };
        db.exec(
            "UPDATE peer_questions SET error=?,finished=?,unread=1 WHERE request=?",
            params![notice, at, q["request"]],
        )?;
        changed = true;
    }
    let poll = mail.yes("more") || mail.yes("watch") || !reply.yes("finished");
    db.exec(
        "UPDATE peer_questions SET room_cursor=?,room_watch=?,state='sent',reachable=1,
        due=? WHERE request=?",
        params![
            cursor,
            poll && !current.yes("stopped"),
            if mail.yes("more") { at } else { at + delay },
            q["request"]
        ],
    )?;
    Ok(changed)
}

#[test]
fn ordered_answers_and_notice_replacement() -> Result<()> {
    let temp = env::temp_dir().join(format!("mail-{}", uid()));
    let db = Store::open(&temp.join("one"))?;
    let other = Store::open(&temp.join("two"))?;
    let local = db.call("bot.save", &json!({"name":"East"}))?;
    let remote = other.call("bot.save", &json!({"name":"West"}))?;
    let origin = servers::identity(&db)?;
    let target = servers::identity(&other)?;
    let chat = remote.s("chat");
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES(?,'w','西','abc','herdr-bots',0)",[&target])?;
    let member = json!({"name":"West","computer":"西","botId":remote["bot"],"chatSessionId":chat,"environmentId":target});
    let room = db.tx(true, || {
        rooms::change(
            &db,
            "room.create",
            &json!({"name":"合同","mode":"mention","members":[local["bot"]],"remoteBots":[member]}),
            &mut Effects::default(),
        )
    })?;
    let post = |body: &str| {
        db.tx(true, || {
            rooms::change(
                &db,
                "room.post",
                &json!({"room":room["room"],"body":body,"nonce":body}),
                &mut Effects::default(),
            )
        })
    };
    post("@West 質問")?;
    let current = || db.one("SELECT * FROM peer_questions", []);
    let mut env: V = serde_json::from_str(current()?.s("envelope"))?;
    env["expectedRoot"] = json!(other.root);
    env["roomProtocol"] = json!(1);
    env["roomAddress"] = json!(room_address(&origin, room.s("room")));
    db.exec("UPDATE peer_questions SET envelope=?", params![env])?;
    let q = current()?;
    let mid = other.add(
        chat,
        "owner",
        "test",
        false,
        &json!({"group":true,"purpose":"remote"}),
    )?;
    let receipt =
        json!({"message":mid,"chat":chat,"payload":env.to_string(),"request":env["requestId"]});
    let mut result = json!({"received":true,"finished":true,"error":"notice","roomMail":page(&other,&receipt,&env)?});
    let placed = |data: &V| db.tx(true, || place(&db, &q, data, now(), 5000));
    for raw in ["", " ", "NO_REPLY"] {
        let mut quiet = result.clone();
        quiet["roomMail"]["answers"] = json!([{"body":raw,"seq":mid}]);
        assert_eq!(
            db.tx(true, || -> Result<()> {
                assert!(place(&db, &q, &quiet, now(), 5000)?);
                let row = current()?;
                assert_eq!(row["answer"], raw);
                assert!(
                    !row.yes("unread") && row["error"].is_null() && row["room_preview"].is_null()
                );
                bail!("roll back quiet test")
            })
            .unwrap_err()
            .to_string(),
            "roll back quiet test"
        );
    }
    assert!(placed(&result)?);
    assert!(!placed(&result)?);
    assert_eq!(current()?["error"], "notice");
    let reply = |body: &str| {
        other.add(
            chat,
            "agent",
            body,
            false,
            &json!({"root":mid,"reply_to":mid}),
        )
    };
    reply("initial")?;
    other.add(chat, "agent", "private", false, &V::Null)?;
    reply("second")?;
    reply(&"😀".repeat(32001))?;
    post("間の投稿")?;
    result["roomMail"] = page(&other, &receipt, &env)?.unwrap();
    assert_eq!(result["roomMail"]["answers"].as_array().unwrap().len(), 3);
    result["roomMail"]["answers"]
        .as_array_mut()
        .unwrap()
        .reverse();
    for k in [
        "environmentId",
        "requestId",
        "roomAddress",
        "origin",
        "botId",
    ] {
        let mut bad = result.clone();
        bad["roomMail"][k] = json!("wrong");
        assert!(placed(&bad).is_err());
    }
    let mut bad = result.clone();
    bad["roomMail"]["answers"][0]["body"] = V::Null;
    assert!(placed(&bad).is_err());
    assert!(current()?["answer"].is_null());
    assert!(!db.has("SELECT 1 FROM peer_room_answers", [])?);
    result["roomMail"]["answers"][0]["at"] = json!(1);
    result["roomMail"]["answers"][1]["at"] = json!(now() + 999_999);
    assert!(placed(&result)?);
    assert_eq!(current()?["answer"], "initial");
    assert!(current()?["answer_after"].is_number());
    assert!(current()?["error"].is_null());
    let rows = db.rows("SELECT * FROM peer_room_answers ORDER BY sequence", [])?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["body"], "second");
    assert!(rows[0].yes("unread") && rows[0].n("received") <= now());
    assert!(rows[1].yes("truncated") && !rows[1].yes("unread"));
    assert_eq!(rows[1].s("body").encode_utf16().count(), 64000);
    assert!(!placed(&result)?);
    env["roomAfter"] = current()?["room_cursor"].clone();
    reply("NO_REPLY")?;
    reply("old")?;
    result["roomMail"] = page(&other, &receipt, &env)?.unwrap();
    result["roomMail"]["answers"][1]["read"] = json!(true);
    assert!(placed(&result)?);
    assert!(current()?["error"].is_null());
    assert_eq!(db.rows("SELECT * FROM peer_room_answers", [])?.len(), 3);
    let quiet = db.one("SELECT * FROM peer_room_answers WHERE body='NO_REPLY'", [])?;
    assert!(quiet["preview"].is_null() && !quiet.yes("unread"));
    drop(other);
    drop(db);
    fs::remove_dir_all(temp)?;
    Ok(())
}

#[test]
fn accept_then_poll_while_work_continues() -> Result<()> {
    let temp = env::temp_dir().join(format!("group-flow-{}", uid()));
    let db = Store::open(&temp.join("one"))?;
    let other = Store::open(&temp.join("two"))?;
    let local = db.call("bot.save", &json!({"name":"East"}))?;
    let remote = other.call("bot.save", &json!({"name":"West"}))?;
    let origin = servers::identity(&db)?;
    let target = servers::identity(&other)?;
    let chat = remote.s("chat");
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES(?,'w','西','abc','herdr-bots',0)",[&target])?;
    let binding = json!({"root":other.root,"route":roster::route(&servers::lookup(&db,&target)?)});
    let member = json!({"name":"West","computer":"西","botId":remote["bot"],"chatSessionId":chat,"environmentId":target,"binding":binding});
    let room = db.tx(true, || {
        rooms::change(
            &db,
            "room.create",
            &json!({"name":"合同","mode":"mention","members":[local["bot"]],"remoteBots":[member]}),
            &mut Effects::default(),
        )
    })?;
    let post = |body: &str| {
        db.tx(true, || {
            rooms::change(
                &db,
                "room.post",
                &json!({"room":room["room"],"body":body,"nonce":body}),
                &mut Effects::default(),
            )
        })
    };
    post("@West 質問")?;
    let q = delivery::claim(&db)?.unwrap();
    let env: V = serde_json::from_str(q.s("envelope"))?;
    let first = other.tx(true, || {
        delivery::accept(&other, &env, &mut Effects::default())
    })?;
    delivery::settle(&db, &q, Ok(first))?;
    let current = || db.one("SELECT * FROM peer_questions", []);
    let query = |q: &V| {
        delivery::status(
            &other,
            &json!({"requestId":q["request"],"origin":origin,"expectedRoot":other.root,
        "expectedEnvironment":target,"roomAddress":env["roomAddress"],"roomAfter":q.n("room_cursor")}),
        )
    };
    let mid = other
        .one("SELECT message FROM peer_receipts", [])?
        .n("message");
    let report = other.add(
        chat,
        "report",
        "reply to work",
        true,
        &json!({"root":mid,"reply_to":mid}),
    )?;
    other.exec("UPDATE messages SET delivery='sent' WHERE id=?", [mid])?;
    other.add(
        chat,
        "agent",
        "初答",
        false,
        &json!({"root":mid,"reply_to":mid}),
    )?;
    let state = current()?;
    delivery::settle(&db, &state, Ok(query(&state)?))?;
    let initial = current()?;
    assert!(initial["finished"].is_number() && initial.yes("room_watch"));
    assert_eq!(initial["answer"], "初答");
    assert!(initial["answer_after"].is_null());
    for i in 0..42 {
        post(&format!("other {i}"))?;
    }
    db.exec("UPDATE peer_questions SET due=0", [])?;
    let lease = delivery::claim(&db)?.unwrap();
    assert!(lease["started"].is_i64());
    other.exec("UPDATE messages SET delivery='sent' WHERE id=?", [report])?;
    other.add(
        chat,
        "agent",
        "調査完了",
        false,
        &json!({"root":mid,"reply_to":report}),
    )?;
    let more = query(&lease)?;
    delivery::settle(&db, &lease, Ok(more.clone()))?;
    delivery::settle(&db, &lease, Ok(more))?;
    assert!(!current()?.yes("room_watch"));
    assert!(delivery::claim(&db)?.is_none());
    let snap = db.call("snapshot", &json!({"chat":room["chat"],"roomPage":true}))?;
    let last = snap["messages"].as_array().unwrap().last().unwrap();
    db.exec("UPDATE peer_room_answers SET placed=0", [])?;
    let extra = &last["priorAnswers"][0]["ask"];
    assert_eq!(extra["reply"]["text"], "調査完了");
    assert_eq!(extra["state"], "unknown");
    assert_eq!(extra["inReplyTo"], q["request"]);
    assert_eq!(
        group::profile(&db, room.s("room"))?["latest"]["text"],
        "調査完了"
    );
    assert_eq!(asks(&db, q.n("post"))?.len(), 2);
    let mut read = json!({"chat":room["chat"],"room":room["room"],"answersOnly":true,
       "expectedEnvironment":origin,"expectedRoot":db.root,"answersSeen":[{"id":extra["requestId"],"at":0}]});
    db.call("chat.seen", &read)?;
    assert!(db.has("SELECT 1 FROM peer_room_answers WHERE unread=1", [])?);
    read["answersSeen"][0]["at"] = extra["answeredAt"].clone();
    db.call("chat.seen", &read)?;
    assert!(!db.has("SELECT 1 FROM peer_room_answers WHERE unread=1", [])?);
    assert!(current()?.yes("unread"));
    let obs = observe(&db, &target)?.unwrap();
    assert!(!arrived(&db, &obs, &arrivals(&other, &obs)?)?);
    let obs = observe(&db, &target)?.unwrap();
    let unrelated = other.add(chat, "owner", "別の話", false, &V::Null)?;
    other.add(
        chat,
        "agent",
        "非公開",
        false,
        &json!({"reply_to":unrelated}),
    )?;
    other.add(
        chat,
        "agent",
        "完了後の続報",
        false,
        &json!({"root":mid,"reply_to":mid}),
    )?;
    let news = other.call("snapshot",&json!({"rail":true,"roomObserver":obs}))?["roomArrivals"].clone();
    assert_eq!(news["rows"].as_array().unwrap().len(), 1);
    assert!(!news.to_string().contains("非公開"));
    let mut forged = news.clone();
    forged["target"] = json!("changed");
    assert!(arrived(&db, &obs, &forged).is_err());
    assert!(arrived(&db, &obs, &news)?);
    let lease = delivery::claim(&db)?.unwrap();
    delivery::settle(&db, &lease, Ok(query(&lease)?))?;
    assert_eq!(asks(&db, q.n("post"))?.len(), 3);
    assert!(!arrived(&db, &obs, &news)?);
    assert!(delivery::claim(&db)?.is_none());
    drop(other);
    drop(db);
    fs::remove_dir_all(temp)?;
    Ok(())
}

// A completed question may have no live child when the first answer arrives.
// Piggyback a cursor on a normal, registered desktop refresh. No background
// reconnections, body fields or home conversations are sent in these hints.
// Hints can only re-arm the existing checked receipt reader.
pub(crate) fn observe(db: &Store, target: &str) -> Result<Option<V>> {
    let host = servers::lookup(db, target)?;
    let route = roster::route(&host);
    let key = format!("room.arrival/{route}");
    let Some(row) = db
        .rows(
            "SELECT json_extract(member,'$.binding.root') AS root,
        coalesce((SELECT CAST(value AS INTEGER) FROM settings WHERE name=?2),0) AS cursor
        FROM peer_questions WHERE post IS NOT NULL AND item IS NULL AND stopped=0
        AND finished IS NOT NULL AND state='sent' AND json_extract(member,'$.environmentId')=?1
        AND json_extract(member,'$.binding.route')=?3 AND json_extract(envelope,'$.roomProtocol')=1
        LIMIT 1",
            params![target, key, route],
        )?
        .pop()
    else {
        return Ok(None);
    };
    Ok(Some(
        json!({"origin":servers::identity(db)?,"target":target,"root":row["root"],
        "after":row["cursor"],"route":route}),
    ))
}

pub(crate) fn arrivals(db: &Store, request: &V) -> Result<V> {
    if request["target"] != servers::identity(db)? || request["root"] != json!(db.root) {
        return Ok(V::Null);
    }
    let origin = request.field("origin", 128)?;
    let after = request["after"]
        .as_i64()
        .filter(|a| *a >= 0)
        .context("回答位置が不明です")?;
    let high = db
        .one(
            "SELECT coalesce(MAX(id),0) AS n FROM messages WHERE role='agent'
        AND reply_to IS NOT NULL",
            [],
        )?
        .n("n");
    if high <= after {
        return Ok(V::Null);
    }
    let rows=db.rows("SELECT a.id AS seq,r.request FROM messages a
        JOIN messages src ON src.id=a.reply_to AND a.chat=src.chat
        JOIN peer_receipts r ON r.message=src.root AND r.chat=src.chat AND r.origin=?1
        WHERE a.role='agent' AND a.reply_to IS NOT NULL AND a.id>?2 AND a.id<=?3
        AND json_extract(r.payload,'$.kind')='question' AND json_extract(r.payload,'$.roomProtocol')=1
        AND (src.id=r.message OR src.role IN ('report','answer'))
        ORDER BY a.id LIMIT 256",params![origin,after,high])?;
    let through = if rows.len() == 256 {
        rows.last().unwrap().n("seq")
    } else {
        high
    };
    Ok(
        json!({"origin":origin,"target":request["target"],"root":db.root,"after":after,"through":through,"rows":rows}),
    )
}

pub(crate) fn arrived(db: &Store, request: &V, news: &V) -> Result<bool> {
    if news.is_null() {
        return Ok(false);
    }
    let host = request.field("target", 128)?;
    let from = request.n("after");
    let through = news.n("through");
    ensure!(
        news["origin"] == servers::identity(db)?
            && news["origin"] == request["origin"]
            && news["target"] == host
            && news["root"] == request["root"]
            && news["after"] == from
            && through > from,
        "グループの到着先が変わりました"
    );
    let rows = news["rows"].as_array().context("到着位置がありません")?;
    ensure!(rows.len() <= 256, "回答が多すぎます");
    db.tx(true,||{
        let route=roster::route(&servers::lookup(db,host)?);
        ensure!(request["route"]==route,"参加先の登録が変わりました");
        let key=format!("room.arrival/{route}");
        if db.has("SELECT 1 FROM settings WHERE name=? AND CAST(value AS INTEGER)>=?",params![key,through])?{
            return Ok(false);
        }
        let mut updated=false;
        for row in rows {
            let seq=row.n("seq");
            ensure!(seq>from && seq<=through,"到着順が変わりました");
            db.exec("UPDATE peer_questions AS q SET room_watch=1,due=?1
                WHERE request=?2 AND state='sent' AND post IS NOT NULL AND item IS NULL AND finished IS NOT NULL
                AND stopped=0 AND room_watch=0 AND started IS NOT NULL AND coalesce(room_cursor,0)<?3
                AND json_extract(q.member,'$.environmentId')=?4 AND json_extract(q.member,'$.binding.route')=?5
                AND json_extract(q.member,'$.binding.root')=?6 AND json_extract(q.envelope,'$.origin')=?7
                AND json_extract(q.envelope,'$.roomProtocol')=1
                AND EXISTS(SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat
                    JOIN rooms r ON r.id=c.room JOIN peer_seats s ON s.room=r.id AND s.address=q.address
                    WHERE m.id=q.post AND r.archived=0 AND json_extract(s.member,'$.binding.route')=?5
                    AND json_extract(s.member,'$.binding.root')=?6
                    AND json_extract(s.member,'$.joinedAfter') IS json_extract(q.member,'$.joinedAfter')
                    AND json_extract(s.member,'$.chatSessionId')=json_extract(q.member,'$.chatSessionId'))",
                params![now(),row.field("request",128)?,seq,host,route,news["root"],request["origin"]])?;
            updated|=db.conn.changes()>0;
        }
        db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",params![key,through.to_string()])?;
        Ok(updated)
    })
}
