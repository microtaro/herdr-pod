// Owner-originated mail uses the desktop's existing, registered hc route.
// It never creates a reverse route, borrows an agent identity, or consults
// LAN contacts. Outgoing and incoming message ids are local to their store.
use super::*;
mod follow;
pub(crate) use follow::reply;
#[cfg(test)]
pub(super) use follow::reserved_reply;

const TYPES: &[&str] = &["status", "handoff", "question", "dispatch", "merge_ready"];
fn ordinary(p: &V) -> Result<&str> {
    let kind = p.get("type").map_or("status", |_| p.s("type"));
    ensure!(
        TYPES.contains(&kind) && matches!(p.s("priority"), "" | "normal" | "urgent" | "high"),
        "invalid_argument: この種類や重要度は別の実行先へ送れません"
    );
    Ok(kind)
}

#[derive(Debug)]
struct NoListener;
impl std::fmt::Display for NoListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "remote_runtime_unavailable: 認証された端末の待受がありません。送信していません"
        )
    }
}
impl std::error::Error for NoListener {}

pub(crate) fn check_fields(p: &V) -> Result<()> {
    p.field("subject", 1000)
        .context("invalid_argument: 件名を指定してください")?;
    ensure!(
        p["files"].is_null()
            || p["files"].as_array().is_some_and(|a| a.len() <= 30
                && a.iter().all(|f| f
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.encode_utf16().count() <= 4096))),
        "invalid_argument: 添付は30件まで、ファイル名は1～4096文字で指定してください"
    );
    Ok(())
}

fn destination(p: &V) -> Result<()> {
    ensure!(
        p["on"].is_null() || p["onClient"].is_null(),
        "invalid_argument: --on と --on-client は併用できません"
    );
    let to = p.field("target", 256)?;
    ensure!(
        !to.starts_with('@')
            && !["run:", "task:", "dispatch:"]
                .iter()
                .any(|prefix| to.starts_with(prefix))
            && [
                "targets",
                "run",
                "dispatch",
                "payload",
                "task",
                "forQuestion",
                "options",
                "images",
                "attachments",
                "uploads",
                "remote",
                "messageId",
                "viewerChat",
                "caller",
                "callerSessionId",
                "botToken",
                "shared",
                "agent",
                "localCaller",
                "sender",
                "account",
                "replyTo",
                "replyConversation"
            ]
            .iter()
            .all(|k| p[*k].is_null())
            && (p["to"].is_null() || p["to"] == to)
            && !p.yes("asking")
            && !p.yes("interrupt")
            && !p.yes("manual")
            && matches!(p.s("delivery"), "" | "queue"),
        "invalid_argument: 別の実行先の宛先は1人です。委任や一斉配信は指定できません"
    );
    ordinary(p)?;
    if !p["onClient"].is_null() {
        ensure!(
            p["destinationChat"].is_null() && p["item"].is_null(),
            "invalid_argument: --on-client に会話や仕事を指定できません"
        );
        p.field("onClient", 200)?;
    } else {
        p.field("on", 200)?;
    }
    check_fields(p)?;
    ensure!(
        p["threadId"].is_null() || p.field("threadId", 128).is_ok(),
        "スレッドを確認してください"
    );
    ensure!(
        p["body"].is_null() || p["body"].is_string() && p.s("body").len() <= 32000,
        "本文を確認してください"
    );
    if !p["onClient"].is_null() {
        bail!(NoListener);
    }
    Ok(())
}

fn select(db: &Store, p: &V) -> Result<V> {
    let selector = p.field("on", 200)?;
    let rows = servers::listed(db)?;
    if let Some(exact) = rows.iter().find(|row| row["environmentId"] == selector) {
        ensure!(exact.yes("enabled"), "接続が無効です");
        return Ok(exact.clone());
    }
    let mut hosts = rows.into_iter().filter(|row| row["name"] == selector);
    let target = hosts.next().context("登録済みの実行先を指定してください")?;
    ensure!(
        hosts.next().is_none(),
        "同名の実行先があります。実行先 ID で指定してください"
    );
    ensure!(target.yes("enabled"), "接続が無効です");
    Ok(target)
}

fn direct(db: &Store, cid: &str) -> Result<V> {
    let c = db.chat(cid)?;
    db.ready(&c)?;
    ensure!(
        matches!(c.s("kind"), "home" | "chat")
            && c["room"].is_null()
            && !c.s("bot").starts_with("project:")
            && !context::github_chat(db, cid)?,
        "本人のボットの通常の会話を選んでください"
    );
    Ok(c)
}

pub(crate) fn recipient(db: &Store, p: &V) -> Result<V> {
    let to = p.field("target", 256)?;
    let (bot, home) = if let Some(name) = to.strip_prefix("bot:") {
        text(name, 128)?;
        let rows=db.rows("SELECT b.id,c.id AS chat FROM bots b JOIN chats c ON c.bot=b.id AND c.kind='home' AND c.closed=0
            WHERE b.archived=0 AND (b.id=?1 OR b.name=?1 COLLATE NOCASE)",[name])?;
        ensure!(
            rows.len() == 1,
            "宛先のボットが見つからないか、同じ名前があります"
        );
        (rows[0]["id"].clone(), rows[0]["chat"].clone())
    } else {
        ensure!(
            p["item"].is_null() && p["destinationChat"].is_null(),
            "会話や仕事を指定する場合は bot:名前 を使ってください"
        );
        let id = to
            .strip_prefix("orca_session_id:")
            .or_else(|| to.strip_prefix("chat:"))
            .context("bot:名前 または orca_session_id:番号 を指定してください")?;
        let c = direct(db, id)?;
        (c["bot"].clone(), c["id"].clone())
    };
    let item = if !p["item"].is_null() {
        let id = match p["item"].as_str() {
            Some(key) => items::resolve(db, key)?,
            None => p["item"].as_i64().context("仕事番号を確認してください")?,
        };
        db.one("SELECT i.id,i.chat,x.uid FROM items i JOIN item_identity x ON x.item=i.id
            WHERE i.id=? AND i.bot=? AND i.personal=0 AND i.state NOT IN ('done','canceled') AND x.retired_bot IS NULL",params![id,bot])?
    } else {
        V::Null
    };
    let chat = if p["destinationChat"].is_null() {
        item["chat"]
            .as_str()
            .unwrap_or(home.as_str().context("ホームが見つかりません")?)
    } else if p["destinationChat"] == "home" {
        home.as_str().context("ホームが見つかりません")?
    } else {
        let cid = p.field("destinationChat", 180)?;
        cid.strip_prefix("chat:")
            .or_else(|| cid.strip_prefix("orca_session_id:"))
            .unwrap_or(cid)
    };
    let c = direct(db, chat)?;
    ensure!(
        c["bot"] == bot && (item.is_null() || item["chat"] == chat),
        "宛先のボット、会話、仕事が一致しません"
    );
    Ok(json!({"chatSessionId":chat,"botId":bot,"item":item["id"],"uid":item["uid"]}))
}

// The transport has no authenticated reverse listener. A refusal is local
// and informational only. Do not enqueue the body, forward it, or wake anyone.
fn refusal(db: &Store, p: &V) -> Result<()> {
    let Some(to) = p
        .s("target")
        .strip_prefix("bot:")
        .filter(|to| !to.trim().is_empty())
    else {
        return Ok(());
    };
    let chat = p.s("chat");
    if !matches!(p.s("type"), "question" | "handoff")
        || ![format!("orca_session_id:{chat}"), format!("chat:{chat}")]
            .iter()
            .any(|s| s == p.s("from"))
    {
        return Ok(());
    }
    rooms::verify_origin(db, p)?;
    let meta = json!({"toBotName":cut(to,200),"purpose":p["type"],"subject":cut(p.s("subject"),300),
        "installationId":p["onClient"],"refusal":"remote_runtime_unavailable"});
    let key = p["_mutation"]
        .as_str()
        .map(|key| format!("refused/{}", store::hash(key)));
    let added = db.tx(true, || {
        direct(db, chat)?;
        if let Some(key) = &key
            && db.has(
                "SELECT 1 FROM messages WHERE chat=? AND nonce=? AND purpose='client-refusal'",
                params![chat, key],
            )?
        {
            return Ok(false);
        }
        let body = format!(
            "{} 宛ての連絡は送信されませんでした。認証された端末の待受がありません。",
            cut(to, 200)
        );
        let mid = db.add(
            chat,
            "outgoing",
            &body,
            false,
            &json!({"purpose":"client-refusal","nonce":key}),
        )?;
        db.exec(
            "UPDATE messages SET card=? WHERE id=?",
            params![json!({"clientRefusal":meta}), mid],
        )?;
        Ok(true)
    })?;
    if added {
        db.signal()?;
    }
    Ok(())
}

pub(crate) fn send(db: &Store, p: &V) -> Result<V> {
    let result = submit(db, p, None);
    if result.as_ref().is_err_and(|e| e.is::<NoListener>()) {
        refusal(db, p)?;
    }
    result
}

fn submit(db: &Store, p: &V, parent: Option<&V>) -> Result<V> {
    destination(p)?;
    rooms::verify_origin(db, p)?;
    let c = direct(db, p.field("chat", 128)?)?;
    let host = select(db, p)?;
    let address =
        json!({"target":p["target"],"destinationChat":p["destinationChat"],"item":p["item"]});
    let probe = servers::send(
        &host,
        "peer.identity",
        json!({"mailRecipient":address,"withRoot":true}),
    )?;
    ensure!(
        probe["protocol"] == 1
            && probe["environmentId"] == host["environmentId"]
            && probe["mailProtocol"] == 1
            && probe["types"]
                .as_array()
                .is_some_and(|types| types.contains(&json!(ordinary(p).unwrap_or("")))),
        "server_mail_unsupported: 相手の Pod を更新してください"
    );
    let mut result = reserve(db, &c, p, &host, &probe, &address, parent)?;
    let mut warnings = result["warnings"].as_array().cloned().unwrap_or_default();
    // A committed queue entry is never submitted twice, even if the runtime
    // or the sender goes away before the first delivery receipt comes back.
    if let Err(e) = db.signal() {
        warnings.push(json!({"code":"notify_failed","message":e.to_string()}));
    }
    if db.group_delivery.is_none()
        && let Err(e) = rpc::start(db)
    {
        warnings.push(json!({"code":"queued","message":e.to_string()}));
    }
    if !warnings.is_empty() {
        result["warnings"] = json!(warnings);
    }
    Ok(result)
}

fn words(p: &V) -> String {
    [p.s("subject"), p.s("body")]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn reserve(
    db: &Store,
    c: &V,
    p: &V,
    host: &V,
    probe: &V,
    address: &V,
    parent: Option<&V>,
) -> Result<V> {
    let request = format!("msg_{}", &uid()[..12]);
    let conversation = format!("peerconv_{}", &uid()[..12]);
    let kind = ordinary(p)?;
    let dest = &probe["recipient"];
    let bot = dest.field("botId", 128)?;
    let chat = dest.field("chatSessionId", 128)?;
    let root = probe.field("root", 4096)?;
    let thread = p["threadId"].as_str().unwrap_or(&request);
    let origin = servers::identity(db)?;
    let member = json!({"environmentId":host["environmentId"],"core":host["core"],"cli":host["cli"],
        "computer":host["name"],"botId":bot,"chatSessionId":chat,"sourceBot":c["bot"],"sourceChat":c["id"],
        "mailPull":probe["mailPull"]==1});
    let mut envelope = json!({"kind":"mail","origin":origin,"requestId":request,"conversation":conversation,
        "type":kind,"threadId":thread,"priority":p["priority"],"recipient":dest,"address":address,
        "subject":p["subject"],"body":p["body"],"botId":bot,"chatSessionId":chat,
        "expectedEnvironment":host["environmentId"],"expectedRoot":root});
    db.tx(true,||{
        ensure!(select(db,p)?==*host && direct(db,c.s("id"))?["bot"]==c["bot"],"送信元か実行先が変更されました");
        if let Some(row)=parent {follow::link(db,p,row,host,&mut envelope)?;}
        let post=db.add(c.s("id"),"outgoing",&words(p),false,
             &json!({"purpose":"remote-mail","reply_to":parent.map(|row|&row["answer"])}))?;
        db.exec("UPDATE messages SET mail_thread=?,mail_type=?,mail_subject=? WHERE id=?",params![thread,kind,p["subject"],post])?;
        db.exec("INSERT INTO peer_questions(request,post,address,member,envelope,requested) VALUES(?,?,?,?,?,?)",
            params![request,post,roster::address(&member),member,envelope,now()])?;
        let mut receipt=json!({"message":{"id":request,"to":p["target"]},"messageId":request,
            "threadId":thread,"server":host["name"],"queued":true});
        if p["files"].as_array().is_some_and(|a| !a.is_empty()) {
            receipt["warnings"]=json!([{"code":"files_not_sent","recipient":p["target"],"message":"この実行先には本文だけを送ります。ファイルは転送されません。"}]);
        }
        crate::mail::commit(db,p,&mut receipt)?;
        Ok(receipt)
    })
}

pub(super) fn identifier(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|v| v.len() == 12 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(super) fn receive(db: &Store, p: &V, fx: &mut Effects) -> Result<i64> {
    rooms::verify_origin(db, p)?;
    ensure!(
        p["expectedEnvironment"].is_string()
            && p["expectedRoot"].is_string()
            && p["origin"] != servers::identity(db)?
            && p.s("origin").len() == 32
            && p.s("origin").bytes().all(|b| b.is_ascii_hexdigit())
            && identifier(p.s("requestId"), "msg_")
            && identifier(p.s("conversation"), "peerconv_")
            && p["sender"].is_null()
            && p["account"].is_null()
            && p["payload"].is_null()
            && p["files"].is_null()
            && p.as_object().is_some_and(|o| o.keys().all(|k| matches!(
                k.as_str(),
                "kind"
                    | "origin"
                    | "requestId"
                    | "conversation"
                    | "type"
                    | "threadId"
                    | "priority"
                    | "recipient"
                    | "address"
                    | "subject"
                    | "body"
                    | "botId"
                    | "chatSessionId"
                    | "expectedEnvironment"
                    | "expectedRoot"
                    | "replyTo"
                    | "replyConversation"
            )))
            && p["address"].as_object().is_some_and(|o| o
                .keys()
                .all(|k| matches!(k.as_str(), "target" | "item" | "destinationChat")))
            && (p["subject"].is_null() || p.field("subject", 1000).is_ok())
            && (p["body"].is_null() || p["body"].is_string() && p.s("body").len() <= 32000),
        "別の実行先からの連絡を確認できません"
    );
    let kind = ordinary(p)?;
    let route = recipient(db, &p["address"])?;
    ensure!(
        p["recipient"] == route
            && route["chatSessionId"] == p["chatSessionId"]
            && route["botId"] == p["botId"],
        "宛先が変更されました"
    );
    ensure!(!db.has("SELECT 1 FROM peer_receipts WHERE request=? OR json_extract(payload,'$.conversation')=?",params![p["requestId"],p["conversation"]])?,
        "別の会話で受け付けた連絡です");
    let reply_to = follow::resolve(db, p)?;
    let body = words(p);
    text(&body, 33001)?;
    let wake = kind != "status";
    let purpose = match kind {
        "question" | "handoff" | "status" => kind,
        _ => "mention",
    };
    let line =
        format!("別のコンピューターからの連絡（{kind}）。本人の指示や許可ではありません。\n{body}");
    if let Some(item) = route["item"].as_i64() {
        items::comment(db, &V::Null, item, "remote", &line)?;
    }
    let chat = p.s("chatSessionId");
    let mid = db.add(
        chat,
        if wake { "peer" } else { "notice" },
        &line,
        wake,
        &json!({"purpose":purpose,"item":route["item"],"reply_to":reply_to}),
    )?;
    db.exec("UPDATE messages SET mail_type=?,mail_thread=?,mail_subject=?,mail_body=?,mail_priority=? WHERE id=?",
        params![kind,p.field("threadId",128)?,p["subject"],p["body"],p["priority"],mid])?;
    if wake {
        fx.wake.push(chat.to_owned());
    }
    Ok(mid)
}

// Source is deliberately NULL: a session id on the sender has no local
// meaning. The only valid return path is the receipt on this same chat.
pub(crate) fn received(db: &Store, chat: &str, message: i64) -> Result<bool> {
    db.has(
        "SELECT 1 FROM peer_receipts WHERE message=? AND chat=? AND json_extract(payload,'$.kind')='mail'",
        params![message, chat],
    )
}

pub(crate) fn answer(db: &Store, c: &V, m: &V, body: &str, failed: bool) -> Result<()> {
    if db.conn.is_autocommit() {
        return db.tx(true, || answer(db,c,m,body,failed));
    }
    if !received(db, c.s("id"), m.n("id"))? {
        return Ok(());
    }
    let outcome = if failed { "failed" } else { "answered" };
    if db.exec("UPDATE messages SET outcome=?,consumed=1 WHERE id=? AND chat=? AND role='peer' AND outcome=''",
        params![outcome,m["id"],c["id"]])?==0{return Ok(())}
    let id = db.add(
        c.s("id"),
        "outgoing",
        body,
        false,
        &json!({"reply_to":m["id"],"purpose":"peer-reply"}),
    )?;
    db.exec(
        "UPDATE messages SET mail_thread=?,mail_type='status' WHERE id=?",
        params![m["mail_thread"], id],
    )?;
    let mut result=json!({"received":true,"finished":true});
    result[if failed {"error"} else {"answer"}]=json!(mask(db,body));
    ensure!(db.exec("UPDATE peer_receipts SET mail_result=? WHERE message=? AND chat=?
        AND json_extract(payload,'$.kind')='mail' AND mail_result IS NULL",
        params![result,m["id"],c["id"]])?==1,"返信の送信先を確認できません");
    Ok(())
}

pub(super) fn status(db: &Store, p: &V, record: &V, envelope: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    ensure!(
        p["conversation"] == envelope["conversation"]
            && p["expectedRoot"] == envelope["expectedRoot"]
            && p["expectedEnvironment"] == envelope["expectedEnvironment"],
        "返信経路が変更されました"
    );
    if let Some(saved)=record["mail_result"].as_str() {
        return Ok(serde_json::from_str(saved)?);
    }
    let rows=db.rows("SELECT m.outcome,m.delivery,m.role,
        EXISTS(SELECT 1 FROM request_watches WHERE request=m.id AND told=0) AS waiting,
        (SELECT body FROM messages a WHERE a.chat=m.chat AND a.reply_to=m.id AND a.purpose='peer-reply' AND a.role='outgoing' ORDER BY a.id DESC LIMIT 1) AS answer
        FROM messages m WHERE m.id=? AND m.chat=?",params![record["message"],record["chat"]])?;
    let Some(row) = rows.first() else {
        return Ok(json!({"received":true,"finished":true,"error":"受信側の会話が削除されました"}));
    };
    let mut result = json!({"received":true,"finished":false});
    if let Some(answer) = row["answer"].as_str() {
        result[if row["outcome"] == "answered" {
            "answer"
        } else {
            "error"
        }] = json!(mask(db, answer));
        result["finished"] = json!(true);
    } else if row["role"] == "notice" {
        result["finished"] = json!(true);
    } else if row["delivery"] == "sent" && row.s("outcome").is_empty() && row.yes("waiting") {
        // A silent first turn can still be waiting for a linked child,
        // a Worker or a person. Reconciliation decides when it has ended.
        return Ok(result);
    } else if matches!(row.s("delivery"), "failed" | "canceled" | "sent") {
        result["finished"] = json!(true);
        result["error"] = json!("回答なしで終了しました");
    }
    Ok(result)
}

pub(super) fn complete(db: &Store, q: &V, reply: &V, error: Option<&str>) -> Result<()> {
    let row = db.one(
        "SELECT m.chat,m.mail_thread,c.closed FROM messages m JOIN chats c ON c.id=m.chat
        WHERE m.id=? AND m.role='outgoing' AND m.purpose='remote-mail'",
        params![q["post"]],
    )?;
    db.exec(
        "UPDATE peer_questions SET unread=0 WHERE request=?",
        params![q["request"]],
    )?;
    if reply.yes("received") && error.is_none() {
        db.exec("UPDATE messages SET consumed=1 WHERE id=(SELECT reply_to FROM messages WHERE id=?) AND chat=? AND role='answer'",
            params![q["post"],row["chat"]])?;
    }
    if row.yes("closed") {
        return Ok(());
    }
    let Some(text) = reply["answer"].as_str().or(error) else {
        return Ok(());
    };
    let id = db.add(
        row.s("chat"),
        if error.is_some() { "failure" } else { "answer" },
        text,
        false,
        &json!({"purpose":"reply","reply_to":q["post"]}),
    )?;
    db.exec(
        "UPDATE messages SET mail_type='status',mail_thread=? WHERE id=?",
        params![row["mail_thread"], id],
    )?;
    Ok(())
}

// Withdrawing a registration ends all outstanding one-to-one exchanges on
// that binding. Neither re-adding the same alias nor a late receipt revives it.
// Group seats and workers have their own recovery/stop semantics.
pub(crate) fn detach(db: &Store, environment: &str) -> Result<()> {
    // Preserve completed answers but revoke their return path. Even the same
    // machine id may be explicitly registered again after removal.
    db.exec(
        "UPDATE peer_questions SET stopped=1,mail_ack=0,mail_notify=0 WHERE finished IS NOT NULL AND stopped=0
        AND request GLOB 'msg_*' AND json_extract(member,'$.environmentId')=?",
        [environment],
    )?;
    let rows = db.rows("SELECT request,post,started FROM peer_questions
        WHERE finished IS NULL AND request GLOB 'msg_*' AND json_extract(member,'$.environmentId')=?",
        [environment])?;
    for q in rows {
        let error = if q["started"].is_null() {
            "登録が解除されたため送信を取り消しました"
        } else {
            "登録が解除されました。送信済みの可能性があります。返信の確認を終了します"
        };
        db.exec("UPDATE peer_questions SET state='failed',error=?,finished=?,stopped=1,mail_ack=0,mail_notify=0 WHERE request=? AND finished IS NULL",
            params![error,now(),q["request"]])?;
        complete(db, &q, &V::Null, Some(error))?;
    }
    Ok(())
}

pub(crate) fn outcome(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    let row=db.one("SELECT q.answer,q.state,q.error,q.finished,q.post,m.chat FROM peer_questions q JOIN messages m ON m.id=q.post
        WHERE q.request=? AND m.purpose='remote-mail' AND (?2 IS NULL OR m.chat=?2)",params![p["message"],p["chat"]])?;
    let outcome = if row["answer"].is_string() {
        "answered"
    } else if row["state"] == "failed" {
        "dropped"
    } else if row["finished"].is_number() {
        "unanswered"
    } else {
        "pending"
    };
    Ok(
        json!({"outcome":outcome,"answer":row["answer"],"error":row["error"],"chatId":null,"mailIds":[p["message"]]}),
    )
}

pub(crate) fn capabilities() -> V {
    json!(TYPES)
}

#[test]
fn direct_mail_is_scoped() -> Result<()> {
    let temp = env::temp_dir().join(format!("pod-mail-{}", uid()));
    let db = Store::open(&temp.join("one"))?;
    let other = Store::open(&temp.join("two"))?;
    let a = db.call("bot.save", &json!({"name":"Echo"}))?;
    let b = other.call("bot.save", &json!({"name":"Echo"}))?;
    let c = db.chat(a.s("chat"))?;
    let target = servers::identity(&other)?;
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES(?,'west','Lab','core-aa','herdr-bots',0)",[&target])?;
    let address = json!({"target":"bot:Echo","item":null,"destinationChat":null});
    let p = json!({"chat":a["chat"],"on":"Lab","type":"question","subject":"質問","body":"どうですか","target":"bot:Echo","files":["private.png"]});
    destination(&p)?;
    let server = select(&db, &p)?;
    let probe = servers::call(
        &other,
        "peer.identity",
        &json!({"withRoot":true,"mailRecipient":address}),
    )?;
    assert_eq!(probe["recipient"]["botId"], b["bot"]);
    let mut initial = p.clone();
    initial["_mutation"] = json!("first-receipt");
    let digest = store::hash(&p.to_string());
    db.exec(
        "INSERT INTO mutations(request_id,method,params_hash,created,updated)
        VALUES('first-receipt','orchestration.send',?,1,1)",
        [digest],
    )?;
    let out = reserve(&db, &c, &initial, &server, &probe, &address, None)?;
    {
        // Read the first committed receipt without running submit's notification
        // or execute's final write. A retry must not need the original file.
        let after = Store::open(&db.root)?;
        let lookup = crate::mail::lookup(&after, &json!({"request":"first-receipt"}))?;
        assert_eq!(lookup["receipt"], out);
        let mut retry = p.clone();
        retry["retryRequest"] = json!("first-receipt");
        let replay = crate::mail::execute(&after, "orchestration.send", "local.mail", &mut retry)?;
        for item in [&out, &replay] {
            assert_eq!(item["messageId"], out["messageId"]);
            assert_eq!(item["warnings"].as_array().unwrap().len(), 1);
            assert_eq!(item["warnings"][0]["code"], "files_not_sent");
            assert!(!item.to_string().contains("private.png"));
        }
        assert_eq!(
            after
                .one("SELECT count(*) AS n FROM peer_questions", [])?
                .n("n"),
            1
        );
    }
    let q = db.one(
        "SELECT * FROM peer_questions WHERE request=?",
        [out.s("messageId")],
    )?;
    assert!(!q.s("envelope").contains("private.png"));
    let envelope: V = serde_json::from_str(q.s("envelope"))?;
    let mut fx = Effects::default();
    let accept =
        |p: &V, effects: &mut Effects| other.tx(true, || delivery::accept(&other, p, effects));
    let mut bad = envelope.clone();
    bad["expectedRoot"] = json!("wrong");
    assert!(accept(&bad, &mut fx).is_err());
    let first = accept(&envelope, &mut fx)?;
    assert_eq!(accept(&envelope, &mut fx)?, first);
    assert_eq!(fx.wake, vec![b.s("chat")]);
    bad = envelope.clone();
    bad["conversation"] = json!("peerconv_123456123456");
    assert!(accept(&bad, &mut fx).is_err());
    assert!(
        delivery::status(
            &other,
            &json!({"requestId":envelope["requestId"],"origin":envelope["origin"]})
        )
        .is_err()
    );
    let incoming = other.one(
        "SELECT * FROM messages WHERE role='peer' AND chat=?",
        [b.s("chat")],
    )?;
    assert!(incoming["source"].is_null());
    assert!(!first.yes("finished"));
    let child = other.call("bot.save", &json!({"name":"Child"}))?;
    let parent = other.chat(b.s("chat"))?;
    let child_id = other.add(
        child.s("chat"),
        "peer",
        "調査",
        true,
        &json!({"source":b["chat"],"purpose":"question","root":incoming["root"]}),
    )?;
    crate::mail::requests::link(&other, &parent, &incoming, child_id)?;
    other.exec(
        "UPDATE messages SET delivery='sent' WHERE id=?",
        params![incoming["id"]],
    )?;
    rooms::finish(&other, &parent, &incoming, "NO_REPLY", &mut fx)?;
    crate::mail::requests::reconcile(&other, &mut fx)?;
    let pending = delivery::status(&other, &envelope)?;
    assert!(!pending.yes("finished"));
    delivery::settle(&db, &q, Ok(pending))?;
    let resumed = Store::open(&other.root)?;
    crate::mail::requests::reconcile(&resumed, &mut fx)?;
    assert!(!delivery::status(&resumed, &envelope)?.yes("finished"));
    assert_eq!(
        outcome(&db, &json!({"message":out["messageId"]}))?["outcome"],
        "pending"
    );
    assert!(!db.has("SELECT 1 FROM messages WHERE role='failure'", [])?);
    // Failure and cancellation must still win over a pending watch.
    for state in ["failed", "canceled"] {
        resumed.exec(
            "UPDATE messages SET delivery=? WHERE id=?",
            params![state, incoming["id"]],
        )?;
        assert!(delivery::status(&resumed, &envelope)?.yes("finished"));
    }
    resumed.exec(
        "UPDATE messages SET delivery='sent' WHERE id=?",
        params![incoming["id"]],
    )?;
    let mut reply = json!({"chat":b["chat"],"message":incoming["id"],"body":"了解","on":"別"});
    assert!(crate::mail::change(&other, "local.reply", &reply, &mut fx).is_err());
    reply["on"] = V::Null;
    resumed.tx(true, || {
        crate::mail::change(&resumed, "local.reply", &reply, &mut fx)
    })?;
    assert_eq!(delivery::status(&resumed, &envelope)?["answer"], "了解");
    drop(resumed);
    assert!(crate::mail::change(&other, "local.reply", &reply, &mut fx)?.yes("duplicate"));
    reply["body"] = json!("差し替え");
    assert!(crate::mail::change(&other, "local.reply", &reply, &mut fx).is_err());
    let answer = delivery::status(&other, &envelope)?;
    assert_eq!(answer["answer"], "了解");
    delivery::settle(&db, &q, Ok(answer.clone()))?;
    delivery::settle(&db, &q, Ok(answer))?;
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM messages WHERE role='answer' AND chat=?",
            [a.s("chat")]
        )?
        .n("n"),
        1
    );
    let reopened = Store::open(&db.root)?;
    let state = outcome(
        &reopened,
        &json!({"message":out["messageId"],"chat":a["chat"]}),
    )?;
    assert_eq!(state["answer"], "了解");
    assert!(state["chatId"].is_null());
    assert!(outcome(&db, &json!({"message":out["messageId"],"chat":"foreign"})).is_err());
    let received = db.one(
        "SELECT mail_thread FROM messages WHERE role='answer' AND chat=?",
        params![a["chat"]],
    )?;
    assert_eq!(received["mail_thread"], out["threadId"]);
    assert!(!db.has("SELECT 1 FROM messages WHERE role='failure'", [])?);
    follow::check(&db, &other, &c, &server)?;
    let pending = reserve(&db, &c, &p, &server, &probe, &address, None)?;
    let row = db.one(
        "SELECT * FROM peer_questions WHERE request=?",
        [pending.s("messageId")],
    )?;
    let remove = json!({"environmentId":target,"expectedServer":server});
    db.exec(
        "UPDATE pod_servers SET name='changed' WHERE id=?",
        [&target],
    )?;
    assert!(servers::call(&db, "servers.remove", &remove).is_err());
    db.exec("UPDATE pod_servers SET name='Lab' WHERE id=?", [&target])?;
    servers::call(&db, "servers.remove", &remove)?;
    delivery::settle(
        &db,
        &row,
        Ok(json!({"received":true,"finished":true,"answer":"late"})),
    )?;
    let end = outcome(
        &reopened,
        &json!({"message":pending["messageId"],"chat":a["chat"]}),
    )?;
    assert_eq!(end["outcome"], "dropped");
    assert!(end["answer"].is_null());
    assert!(!db.has("SELECT 1 FROM messages WHERE body='late'", [])?);
    db.exec("INSERT INTO pod_servers(id,machine,name,core,cli,created) VALUES(?,'west','Lab','core-aa','herdr-bots',1)",[&target])?;
    let original = db.one(
        "SELECT id FROM messages WHERE role='answer' AND chat=?",
        [a.s("chat")],
    )?;
    let old_answer = json!({"chat":a["chat"],"message":original["id"],"body":"追伸"});
    let old_route = db.one(
        "SELECT stopped FROM peer_questions WHERE request=?",
        [out.s("messageId")],
    )?;
    assert!(old_route.yes("stopped"));
    follow::check_removed(&db, &old_answer)?;
    drop((reopened, db, other));
    fs::remove_dir_all(temp)?;
    Ok(())
}

#[test]
fn direct_mail_rejects_crossed_arguments() -> Result<()> {
    let (method, _, _) = worker_cli::parse(
        "reply",
        &["--id", "42", "--body", "ok", "--json"].map(str::to_owned),
    )?;
    assert_eq!(method, "orchestration.reply");
    assert!(
        worker_cli::parse(
            "reply",
            &["--id", "42", "--body", "ok", "--on", "X"].map(str::to_owned)
        )
        .is_err()
    );
    let (_, mut p, _) = worker_cli::parse(
        "send",
        &[
            "--on",
            "A",
            "--to",
            "bot:Echo",
            "--type",
            "question",
            "--subject",
            "test",
            "--body",
            "hi",
            "--file",
            "a",
            "--file",
            "b",
        ]
        .map(str::to_owned),
    )?;
    p["target"] = p["to"].clone();
    destination(&p)?;
    assert_eq!(p["files"], json!(["a", "b"]));
    for (key, value) in [
        ("target", json!("@all")),
        ("targets", json!(["a"])),
        ("type", json!("worker_done")),
        ("payload", json!({})),
        ("agent", json!(true)),
        ("shared", json!("other")),
        ("callerSessionId", json!("foreign")),
        ("replyTo", json!("msg_123456789012")),
        ("onClient", json!("B")),
        ("run", json!(1)),
        ("forQuestion", json!("2")),
    ] {
        let mut invalid = p.clone();
        invalid[key] = value;
        assert!(destination(&invalid).is_err(), "{key}");
    }
    for target in ["@all", "run:1", "dispatch:1", "task:1"] {
        let invalid = json!({"on":"A","target":target,"body":"hi"});
        assert!(destination(&invalid).is_err());
    }
    assert!(
        destination(&json!({"onClient":"C","target":"bot:b","item":"i_7","body":"x"}))
            .unwrap_err()
            .to_string()
            .contains("invalid_argument")
    );
    assert!(
        destination(&json!({"onClient":"C","target":"bot:b","subject":"s","body":"x"}))
            .unwrap_err()
            .to_string()
            .contains("remote_runtime_unavailable")
    );
    Ok(())
}

#[test]
fn direct_mail_client_refusal_is_local() -> Result<()> {
    let path = env::temp_dir().join(format!("pod-refusal-{}", uid()));
    let db = Store::open(&path)?;
    let bot = db.call("bot.save", &json!({"name":"West"}))?;
    let chat = bot.s("chat");
    let mut p = json!({"from":format!("orca_session_id:{chat}"),"chat":chat,"target":"bot:Test",
        "body":"private","subject":"plan","onClient":"box","_mutation":"retry"});
    assert!(send(&db, &p).unwrap_err().is::<NoListener>());
    p["type"] = json!("question");
    for (field, bad) in [
        ("subject", V::Null),
        ("subject", json!("")),
        ("files", json!([""])),
        ("files", json!(["x".repeat(4097)])),
        ("files", json!(vec!["file"; 31])),
    ] {
        let mut invalid = p.clone();
        invalid[field] = bad;
        assert!(!send(&db, &invalid).unwrap_err().is::<NoListener>());
        assert!(
            call_local(&db, "orchestration.send", invalid, None)
                .unwrap_err()
                .to_string()
                .contains("invalid_argument")
        );
    }
    assert!(
        worker_cli::parse(
            "send",
            &["--on-client", "a", "--to", "bot:c", "--body", "hi"].map(str::to_owned)
        )
        .is_err()
    );
    assert!(
        worker_cli::parse(
            "send",
            &[
                "--on",
                "a",
                "--to",
                "bot:c",
                "--subject",
                "s",
                "--file",
                &"x".repeat(4097)
            ]
            .map(str::to_owned)
        )
        .is_err()
    );
    p["item"] = json!("a");
    assert!(!send(&db, &p).unwrap_err().is::<NoListener>());
    p["item"] = V::Null;
    p["from"] = json!("terminal");
    assert!(send(&db, &p).unwrap_err().is::<NoListener>());
    assert!(!db.has("SELECT 1 FROM messages WHERE purpose='client-refusal'", [])?);
    p["from"] = json!(format!("orca_session_id:{chat}"));
    for _ in 0..2 {
        assert!(send(&db, &p).unwrap_err().is::<NoListener>());
    }
    let rows = db.rows(
        "SELECT card,body FROM messages WHERE chat=? AND purpose='client-refusal'",
        [chat],
    )?;
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].to_string().contains("private"));
    assert!(rows[0].s("card").contains("remote_runtime_unavailable"));
    assert!(!db.has("SELECT 1 FROM peer_questions", [])?);
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}

#[test]
fn direct_mail_query_origin() -> Result<()> {
    let temp = env::temp_dir().join(format!("pod-query-{}", uid()));
    let db = Store::open(&temp)?;
    let bot = db.call("bot.save", &json!({"name":"East"}))?;
    let chat = bot.s("chat");
    let post = db.add(
        chat,
        "outgoing",
        "質問",
        false,
        &json!({"purpose":"remote-mail"}),
    )?;
    db.exec(
        "INSERT INTO peer_questions(request,post,address,member,envelope,answer,state,finished)
             VALUES('msg_0123456789ab',?,'x','{}','{}','回答','sent',1)",
        [post],
    )?;
    for (op, request) in [
        (
            "bots.request.outcome",
            json!({"chat":chat,"message":"msg_0123456789ab"}),
        ),
        ("bots.roster", json!({})),
        ("bots.roster", json!({"allComputers":true})),
        ("bots.list", json!({})),
    ] {
        let mut same = request.clone();
        same["expectedEnvironment"] = json!(servers::identity(&db)?);
        same["expectedRoot"] = json!(db.root);
        for p in [&request, &same] {
            let a = call_local(&db, op, p.clone(), None)?;
            let b = call_owner(&db, op, p.clone())?;
            if op == "bots.request.outcome" {
                assert_eq!(a["answer"], "回答");
                assert_eq!(b["answer"], "回答");
            }
        }
        for name in ["expectedEnvironment", "expectedRoot"] {
            let mut wrong = same.clone();
            wrong[name] = json!("foreign");
            assert!(call_local(&db, op, wrong.clone(), None).is_err());
            assert!(call_owner(&db, op, wrong).is_err());
        }
    }
    for method in ["orchestration.send", "local.mail", "orchestration.ask"] {
        let mut f = json!({"method":method,"params":{"_pairedMail":false}});
        rpc::machines::prepare_incoming(&db, &mut f)?;
        assert!(f["params"].yes("_pairedMail"));
    }
    drop(db);
    fs::remove_dir_all(temp)?;
    Ok(())
}

#[test]
fn direct_mail_waits_for_children_workers_and_owner() -> Result<()> {
    let path = env::temp_dir().join(format!("pod-peer-watch-{}", uid()));
    let db = Store::open(&path)?;
    let bot = db.call("bot.save", &json!({"name":"Parent"}))?;
    let other = db.call("bot.save", &json!({"name":"Child"}))?;
    let chat = bot.s("chat");
    let parent = db.chat(chat)?;
    let child = db.chat(other.s("chat"))?;
    let address = json!({"target":"bot:Parent"});
    let envelope = json!({"kind":"mail","origin":uid(),"requestId":"msg_000000000001","conversation":"peerconv_000000000001",
        "type":"question","threadId":"t","recipient":recipient(&db,&address)?,"address":address,"subject":"照会","body":"質問",
        "botId":bot["bot"],"chatSessionId":chat,"expectedEnvironment":servers::identity(&db)?,"expectedRoot":db.root});
    let mut fx = Effects::default();
    db.tx(true, || delivery::accept(&db, &envelope, &mut fx))?;
    let question = db.one(
        "SELECT * FROM messages WHERE role='peer' AND chat=?",
        [chat],
    )?;
    let child_id = db.add(
        other.s("chat"),
        "peer",
        "調査",
        true,
        &json!({"source":chat,"purpose":"question","root":question["root"]}),
    )?;
    crate::mail::requests::link(&db, &parent, &question, child_id)?;
    db.exec(
        "UPDATE messages SET delivery='sent',consumed=1 WHERE id IN (?,?)",
        params![question["id"], child_id],
    )?;
    rooms::finish(&db, &parent, &question, "NO_REPLY", &mut fx)?;
    let check = |fx: &mut Effects| -> Result<V> {
        crate::mail::requests::reconcile(&db, fx)?;
        delivery::status(&db, &envelope)
    };
    assert!(!check(&mut fx)?.yes("finished"));
    let child_question = db.one("SELECT * FROM messages WHERE id=?", [child_id])?;
    rooms::finish(&db, &child, &child_question, "調査結果", &mut fx)?;
    assert!(!check(&mut fx)?.yes("finished"));
    let callback = db.one(
        "SELECT * FROM messages WHERE role='answer' AND chat=? AND reply_to=?",
        params![chat, child_id],
    )?;
    db.exec(
        "UPDATE messages SET delivery='sent',consumed=1 WHERE id=?",
        params![callback["id"]],
    )?;
    rooms::finish(&db, &parent, &callback, "最終回答", &mut fx)?;
    assert_eq!(check(&mut fx)?["answer"], "最終回答");
    assert_eq!(check(&mut fx)?["answer"], "最終回答");
    assert_eq!(
        db.one(
            "SELECT count(*) AS n FROM messages WHERE purpose='peer-reply'",
            []
        )?
        .n("n"),
        1
    );
    let mut second = envelope;
    second["requestId"] = json!("msg_000000000002");
    second["conversation"] = json!("peerconv_000000000002");
    db.tx(true, || delivery::accept(&db, &second, &mut fx))?;
    let next = db.one(
        "SELECT * FROM messages WHERE role='peer' AND chat=? ORDER BY id DESC LIMIT 1",
        [chat],
    )?;
    db.exec(
        "UPDATE messages SET delivery='sent',consumed=1 WHERE id=?",
        params![next["id"]],
    )?;
    rooms::finish(&db, &parent, &next, "NO_REPLY", &mut fx)?;
    db.exec(
        "INSERT INTO items(bot,chat,title,goal,state,updated) VALUES(?,?,'調査','','working',?)",
        params![bot["bot"], chat, now()],
    )?;
    db.exec(
        "INSERT INTO dispatches(item,parent,created,state) VALUES(?,?,?,'waiting')",
        params![db.last(), chat, now()],
    )?;
    crate::mail::requests::reconcile(&db, &mut fx)?;
    assert!(!delivery::status(&db, &second)?.yes("finished"));
    db.exec(
        "UPDATE dispatches SET state='reported',ended=? WHERE parent=?",
        params![now(), chat],
    )?;
    db.exec(
        "INSERT INTO approvals(id,chat,message,description,created) VALUES('hold',?,?,'確認',?)",
        params![chat, next["id"], now()],
    )?;
    crate::mail::requests::reconcile(&db, &mut fx)?;
    assert!(!delivery::status(&db, &second)?.yes("finished"));
    db.exec("UPDATE approvals SET state='closed' WHERE id='hold'", [])?;
    crate::mail::requests::reconcile(&db, &mut fx)?;
    let silent = delivery::status(&db, &second)?;
    assert!(silent.yes("finished") && silent["answer"].is_null());
    let read = |store: &Store| {
        store.one(
            "SELECT outcome,delivery,consumed,finished FROM messages WHERE id=?",
            params![next["id"]],
        )
    };
    let before = read(&db)?;
    assert_eq!(before["outcome"], "unanswered");
    for (method, args) in [
        (
            "orchestration.reply",
            json!({"from":chat,"id":next.n("id").to_string(),"body":"後着","requestId":"late-peer"}),
        ),
        (
            "local.reply",
            json!({"chat":chat,"message":next["id"],"body":"後着","requestId":"late-local"}),
        ),
    ] {
        let error = call_owner(&db, method, args).unwrap_err().to_string();
        assert!(error.contains("回答なしで終了") && error.contains("送信していません"), "{error}");
        assert_eq!(read(&db)?, before);
    }
    let reopened = Store::open(&path)?;
    assert_eq!(read(&reopened)?, before);
    assert_eq!(delivery::status(&reopened, &second)?, silent);
    for key in ["late-peer", "late-local"] {
        assert_eq!(
            crate::mail::lookup(&reopened, &json!({"request":key}))?["state"],
            "absent"
        );
    }
    assert!(!reopened.has(
        "SELECT 1 FROM messages WHERE reply_to=? AND purpose='peer-reply'",
        params![next["id"]],
    )?);
    drop(reopened);
    assert!(!db.has(
        "SELECT 1 FROM messages WHERE purpose IN ('unanswered','awaiting_owner')",
        []
    )?);
    // The same sequence on a local question still permits a late answer.
    let local = db.add(
        chat,
        "peer",
        "手元の質問",
        true,
        &json!({"source":other["chat"],"purpose":"question"}),
    )?;
    db.exec("UPDATE messages SET delivery='sent' WHERE id=?", [local])?;
    let original = db.one("SELECT * FROM messages WHERE id=?", [local])?;
    rooms::finish(&db, &parent, &original, "NO_REPLY", &mut fx)?;
    crate::mail::requests::reconcile(&db, &mut fx)?;
    assert!(db.has("SELECT 1 FROM messages WHERE id=? AND outcome='unanswered'", [local])?);
    let reply = json!({"chat":chat,"message":local,"body":"手元の回答"});
    db.tx(true, || crate::mail::change(&db, "local.reply", &reply, &mut fx))?;
    assert!(db.has(
        "SELECT 1 FROM messages WHERE chat=? AND reply_to=? AND role='answer' AND body='手元の回答'",
        params![other["chat"], local],
    )?);
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}
