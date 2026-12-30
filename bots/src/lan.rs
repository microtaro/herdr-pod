//! The LAN service exchanges envelopes, never owner RPCs or terminal access.
//! Only the local UI can enqueue an outgoing message or start a local chat.
use super::*;
use std::net::{SocketAddrV4, TcpListener, TcpStream};
use std::sync::{
    Mutex,
    mpsc::{self, SyncSender},
};
mod targets;
mod wire;

const MAX_TEXT: usize = 8192;
const CONTACTS: i64 = 24;
const PENDING: i64 = 128;
const MAX_HISTORY: i64 = 1024;
const PREFIX: &str = "pod-lan1.";
static LISTENING: Mutex<String> = Mutex::new(String::new());

fn address(value: &str) -> Result<SocketAddrV4> {
    let addr = value
        .parse::<SocketAddrV4>()
        .context("IPv4 とポートを指定してください")?;
    let ip = addr.ip();
    ensure!(
        (ip.is_private() || ip.is_loopback()) && addr.port() >= 1024 && addr.to_string() == value,
        "LAN 内かこの PC の IPv4 と 1024 以上のポートを指定してください"
    );
    Ok(addr)
}
const BIND_ERROR: &str =
    "この実行先で待ち受けできません。IPv4 を確認して、空きポートを選んでください。";

// Ask the OS for a local candidate. Do not enable the service or exchange
// keys here. Check it again when the owner explicitly saves the endpoint.
pub fn available(p: &V) -> Result<V> {
    let ip = p.field("ip", 15)?;
    let mut addr = address(&format!("{ip}:1024"))?;
    addr.set_port(0);
    let listener = TcpListener::bind(addr).context(BIND_ERROR)?;
    let candidate = listener.local_addr()?.to_string();
    address(&candidate)?;
    Ok(json!({"address": candidate}))
}
fn validate_text(body: &str) -> Result<&str> {
    ensure!(
        body.chars()
            .all(|c| (!c.is_control() || matches!(c, '\n' | '\r' | '\t'))
                && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
        "制御文字は送信できません"
    );
    text(body, MAX_TEXT)
}
fn config(db: &Store) -> Result<V> {
    Ok(db
        .rows("SELECT * FROM lan_config", [])?
        .pop()
        .unwrap_or(json!({})))
}
fn contact(db: &Store, id: &str) -> Result<V> {
    db.one("SELECT c.* FROM lan_contacts c JOIN lan_config l ON l.enabled=1 WHERE c.id=? AND c.enabled=1",[id])
        .context("LAN または相手との接続がオフです")
}
pub fn summary(db: &Store) -> Result<V> {
    if !db.has("SELECT 1 FROM lan_config WHERE enabled=1", [])? {
        return Ok(V::Null);
    }
    let mut out = db.one("SELECT count(*) AS unread FROM lan_mail m JOIN lan_contacts c ON c.id=m.contact WHERE m.state='unread' AND c.enabled=1",[])?;
    if out.n("unread") > 0 {
        out["latest"] = db.one("SELECT m.seq,m.contact,c.name AS sender,m.recipient_name AS recipient FROM lan_mail m JOIN lan_contacts c ON c.id=m.contact WHERE m.state='unread' AND c.enabled=1 ORDER BY m.seq DESC LIMIT 1",[])?;
    }
    Ok(out)
}
pub fn status(db: &Store) -> Result<V> {
    let cfg = config(db)?;
    let enabled = cfg.yes("enabled");
    let addr = cfg.s("address");
    let code = if enabled {
        format!("{PREFIX}{}@{addr}", cfg.s("public"))
    } else {
        String::new()
    };
    let mut contacts = db.rows(
        "SELECT id,name,address,public,enabled,last_ok,last_error,roster,
        (SELECT count(*) FROM lan_mail WHERE contact=c.id AND state='unread') AS unread,
        (SELECT count(*) FROM lan_mail WHERE contact=c.id AND state='queued') AS pending
        FROM lan_contacts c ORDER BY enabled DESC, name",
        [],
    )?;
    let local = targets::choices(db)?;
    targets::describe(db, &mut contacts)?;
    let listening = enabled && !addr.is_empty() && *LISTENING.lock().unwrap() == addr;
    Ok(
        json!({"enabled":enabled,"address":addr,"code":code,"listening":listening,"contacts":contacts,"localBots":local}),
    )
}
pub fn history(db: &Store, p: &V) -> Result<V> {
    let id = p.field("contact", 64)?;
    let name = db.one("SELECT name FROM lan_contacts WHERE id=?", [id])?;
    let before = if p.n("before") > 0 {
        p.n("before")
    } else {
        i64::MAX
    };
    let mut mail=db.rows("SELECT m.*, c.title, b.name AS bot,
        (SELECT substr(body,1,120) FROM lan_mail r WHERE r.contact=m.contact AND r.id=m.reply AND r.incoming<>m.incoming) AS context,
        (SELECT count(*) FROM messages WHERE chat=m.chat AND delivery IN ('running','queued')) AS running,
        (SELECT substr(body,1,16384) FROM messages WHERE chat=m.chat AND role='agent' ORDER BY id DESC LIMIT 1) AS answer,
        (SELECT substr(error,1,300) FROM messages WHERE chat=m.chat AND delivery='failed' ORDER BY id DESC LIMIT 1) AS error
        FROM lan_mail m LEFT JOIN chats c ON c.id=m.chat LEFT JOIN bots b ON b.id=c.bot
        WHERE m.contact=? AND m.state<>'removed' AND m.seq<? ORDER BY m.seq DESC LIMIT 21",params![id,before])?;
    let more = mail.len() > 20;
    mail.truncate(20);
    Ok(json!({"name":name["name"],"messages":mail,"more":more}))
}

fn capacity(db: &Store, id: &str, incoming: bool) -> Result<()> {
    let count = db.one(
        "SELECT count(*) AS total, count(*) FILTER (WHERE state IN ('unread','queued')) AS pending
         FROM lan_mail WHERE contact=? AND state<>'removed' AND incoming=?",
        params![id, incoming],
    )?;
    ensure!(
        count.n("pending") < PENDING,
        "未処理のメッセージが多すぎます"
    );
    ensure!(
        count.n("total") < MAX_HISTORY,
        "この相手の履歴の上限です。設定から古い本文を整理してください"
    );
    Ok(())
}
pub fn change(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    if op == "lan.configure" {
        let on = p["enabled"]
            .as_bool()
            .context("オンかオフを選んでください")?;
        let old = config(db)?;
        let addr = if on {
            p["address"].as_str().context("待受先を指定してください")?
        } else {
            old.s("address")
        };
        if on && !addr.is_empty() {
            let a = address(addr)?;
            if *LISTENING.lock().unwrap() != addr {
                drop(TcpListener::bind(a).context(BIND_ERROR)?);
            }
        }
        let public = if on {
            wire::identity(db, old.s("public"))?
        } else {
            old.s("public").to_owned()
        };
        db.exec(
            "INSERT OR REPLACE INTO lan_config VALUES(1,?,?,?)",
            params![on, addr, public],
        )?;
        if !on {
            targets::forget(db, None)?;
            db.exec(
                "UPDATE lan_mail SET state='cancelled' WHERE state='queued'",
                [],
            )?;
        }
        return Ok(json!({"enabled":on}));
    }
    if op == "lan.add" {
        let cfg = config(db)?;
        ensure!(cfg.yes("enabled"), "LAN をオンにしてください");
        let name = p.field("name", 96)?.trim();
        ensure!(
            !name.chars().any(char::is_control),
            "相手の名前を確認してください"
        );
        validate_text(name)?;
        let (key, addr) = p
            .field("code", 140)?
            .trim()
            .strip_prefix(PREFIX)
            .and_then(|s| s.split_once('@'))
            .context("相手の公開コードを確認してください")?;
        wire::decode(key)?;
        ensure!(key != cfg.s("public"), "自分のコードは使えません");
        if !addr.is_empty() {
            address(addr)?;
        }
        ensure!(
            !addr.is_empty() || !cfg.s("address").is_empty(),
            "どちらか一方で待受を設定してください"
        );
        ensure!(
            !db.has(
                "SELECT 1 FROM lan_contacts WHERE name=?1 COLLATE NOCASE AND public<>?2",
                params![name, key]
            )?,
            "この名前は別の相手が使用中です"
        );
        ensure!(
            db.one(
                "SELECT count(*) AS n FROM lan_contacts WHERE enabled=1 AND public<>?",
                [key]
            )?
            .n("n")
                < CONTACTS,
            "登録上限に達しました"
        );
        if let Some(existing) = db
            .rows("SELECT id FROM lan_contacts WHERE public=?", [key])?
            .first()
        {
            ensure!(
                p["replace"] == existing["id"],
                "登録済みの公開コードです。相手の編集から更新してください"
            );
            db.exec("UPDATE lan_contacts SET enabled=1,address=?,name=?,last_error=NULL,last_ok=NULL WHERE public=?",params![addr,name,key])?;
            return Ok(json!({"contact":existing["id"]}));
        }
        ensure!(
            p.s("replace").is_empty(),
            "公開鍵が違います。新しい相手として登録してください"
        );
        let id = uid();
        db.exec(
            "INSERT INTO lan_contacts(id,public,name,address,enabled) VALUES(?,?,?,?,1)",
            params![id, key, name, addr],
        )?;
        return Ok(json!({"contact":id}));
    }
    let id = p.field("contact", 64)?;
    if op == "lan.trim" {
        // Retain only receipt IDs for duplicate detection and replies to old posts.
        ensure!(p.yes("confirmed"), "履歴の整理を確認してください");
        let count=db.exec("UPDATE lan_mail SET body='',chat=NULL,state='removed' WHERE contact=?1 AND state IN ('delivered','read','cancelled')
            AND seq NOT IN (SELECT seq FROM lan_mail WHERE contact=?1 ORDER BY seq DESC LIMIT 100)", [id])?;
        return Ok(json!({"removed":count}));
    }
    if op == "lan.revoke" {
        targets::forget(db, Some(id))?;
        db.exec("UPDATE lan_contacts SET enabled=0 WHERE id=?", [id])?;
        db.exec(
            "UPDATE lan_mail SET state='cancelled' WHERE contact=? AND state='queued'",
            [id],
        )?;
        return Ok(json!({}));
    }
    let c = contact(db, id)?;
    match op {
        "lan.share" => targets::share(db, &c, p),
        "lan.accept" | "lan.decline" => targets::decide(db, &c, op, p, fx),
        "lan.send" => {
            // The contact might be edited from another window while the preview is open.
            if let Some(review) = p.get("review") {
                ensure!(
                    review["name"] == c["name"] && review["key"] == c["public"],
                    "相手の登録が変わりました。送信先を確認してください"
                );
            }
            let body = validate_text(p.s("body"))?;
            let reply = p.s("reply");
            if !reply.is_empty() {
                ensure!(
                    db.has(
                        "SELECT 1 FROM lan_mail WHERE contact=? AND incoming=1 AND state<>'removed' AND coalesce(decision,'')<>'pending' AND id=?",
                        params![id, reply]
                    )?,
                    "この相手から届いた文を選んでください"
                );
            }
            capacity(db, id, false)?;
            let mid = uid();
            let target = targets::destination(&c, p)?;
            db.exec("INSERT INTO lan_mail(contact,id,incoming,reply,body,state,created,recipient,recipient_name) VALUES(?,?,0,?,?,'queued',?,?,?)",
                params![id,mid,reply,body,now(),target["id"],target["name"]])?;
            if !reply.is_empty() {
                db.exec(
                    "UPDATE lan_mail SET state='read' WHERE contact=? AND incoming=1 AND state<>'removed' AND coalesce(decision,'')<>'pending' AND id=?",
                    params![id, reply],
                )?;
            }
            Ok(json!({"id":mid}))
        }
        "lan.read" => {
            ensure!(db.exec(
                "UPDATE lan_mail SET state='read' WHERE contact=? AND incoming=1 AND state<>'removed' AND coalesce(decision,'')<>'pending' AND id=?",
                params![id, p["id"]],
            )?==1,"指名された依頼には許可か見送りを選んでください");
            Ok(json!({}))
        }
        "lan.ask" => {
            // Deliberately never concatenate received text, author or metadata into a prompt.
            let prompt = p.field("prompt", 32000)?;
            let bot = db.bot(p.field("bot", 64)?)?;
            ensure!(
                agents::readable(bot.s("agent")),
                "読み取り専用で使えるボットを選んでください"
            );
            let row=db.one("SELECT seq FROM lan_mail WHERE contact=? AND incoming=1 AND id=? AND state<>'removed' AND chat IS NULL AND recipient IS NULL",params![id,p["id"]])
                .context("未依頼の受信メッセージを選んでください")?;
            let chat = consult(db, &c, &bot, prompt, fx)?;
            db.exec(
                "UPDATE lan_mail SET chat=?,state='read' WHERE seq=?",
                params![chat, row["seq"]],
            )?;
            Ok(json!({"chat":chat}))
        }
        _ => bail!("LAN の操作を確認してください"),
    }
}

fn consult(db: &Store, c: &V, bot: &V, prompt: &str, fx: &mut Effects) -> Result<String> {
    ensure!(
        agents::readable(bot.s("agent")),
        "読み取り専用に対応していません"
    );
    ensure!(
        !bot.s("id").starts_with("project:"),
        "実行できるボットを選んでください"
    );
    let chat = db.new_chat(bot, &format!("LAN · {}", c.s("name")), "chat", &V::Null)?;
    db.exec(
        "INSERT INTO settings(name,value) VALUES(?,'read')",
        [format!("chat.permission/{chat}")],
    )?;
    db.ready(&db.chat(&chat)?)?;
    db.add(&chat, "owner", prompt, true, &V::Null)?;
    fx.wake.push(chat.clone());
    Ok(chat)
}

// A received envelope has no method, bot ID, file, tool, host or execution fields.
fn receive(db: &Store, id: &str, post: &V) -> Result<()> {
    let obj = post.as_object().context("文面がありません")?;
    ensure!(
        obj.len() == 3 && post["reply"].is_string(),
        "書式を確認してください"
    );
    let mid = post.field("id", 32)?;
    let reply = post.s("reply");
    ensure!(
        mid.len() == 32 && mid.bytes().all(|x| x.is_ascii_hexdigit()),
        "メッセージ番号が不正です"
    );
    let body = validate_text(post.s("body"))?;
    let changed=db.tx(true,||{
        contact(db,id)?;
        if let Some(prior)=db.rows("SELECT body,reply,state,recipient FROM lan_mail WHERE contact=? AND incoming=1 AND id=?",params![id,mid])?.first(){
            ensure!(prior["recipient"].is_null(), "宛先が異なります");
            if prior["state"]=="removed"{return Ok(false)}
            ensure!(prior["body"]==body && prior["reply"]==reply,"受信済みの番号です");
            return Ok(false)
        }
        if !reply.is_empty(){
            ensure!(db.has("SELECT 1 FROM lan_mail WHERE contact=? AND incoming=0 AND id=?",params![id,reply])?,
                "返信元がありません");
        }
        capacity(db,id,true)?;
        db.exec("INSERT INTO lan_mail(contact,id,incoming,reply,body,state,created) VALUES(?,?,1,?,?,'unread',?)",params![id,mid,reply,body,now()])?;
        Ok(true)
    })?;
    if changed {
        db.signal()?;
    }
    Ok(())
}
fn pending(db: &Store, id: &str) -> Result<V> {
    contact(db, id)?;
    Ok(db.rows("SELECT id,reply,body FROM lan_mail WHERE contact=? AND state='queued' AND recipient IS NULL ORDER BY seq LIMIT 1",[id])?
        .pop().unwrap_or(V::Null))
}
fn receipt(db: &Store, id: &str, post: &V, ack: &V) -> Result<()> {
    ensure!(post["id"] == *ack, "配達確認を受け取れませんでした");
    if !post.is_null() && db.exec("UPDATE lan_mail SET state='delivered' WHERE contact=? AND incoming=0 AND id=? AND state='queued'",params![id,ack])? >0{
        db.signal()?;
    }
    Ok(())
}

fn mark(db: &Store, id: &str, ok: bool) -> Result<()> {
    // Avoid waking every desktop panel (and writing SQLite) for each idle poll.
    let changed = if ok {
        db.exec(
            "UPDATE lan_contacts SET last_ok=?1,last_error=NULL WHERE id=?2 AND enabled=1
            AND (last_ok IS NULL OR last_error IS NOT NULL OR last_ok<?1-60000)",
            params![now(), id],
        )?
    } else {
        db.exec(
            "UPDATE lan_contacts SET last_error=? WHERE id=? AND enabled=1 AND last_error IS NULL",
            params![now(), id],
        )?
    };
    if changed > 0 {
        db.signal()?;
    }
    Ok(())
}
pub fn sync(db: &Store, p: &V) -> Result<V> {
    let id = p.field("contact", 64)?;
    let peer = contact(db, id)?;
    let addr = address(peer.s("address")).context("待受側です。相手からの接続を待ってください")?;
    let result = TcpStream::connect_timeout(&addr.into(), Duration::from_secs(2))
        .map_err(anyhow::Error::from)
        .and_then(|s| wire::exchange(db, s, Some(&peer)));
    mark(db, id, result.is_ok())?;
    result.map_err(|_| {
        anyhow!("相手に届きません。双方の登録と待受、ネットワークを確認してください。")
    })?;
    Ok(json!({"ok":true}))
}

// Run only for the lifetime of the existing local runtime. No new daemon.
// At most one inbound and one scheduled outbound exchange at a time.
pub fn refresh(db: &Store, service: &mut Option<SyncSender<()>>) {
    if let Some(tx) = service {
        let _ = tx.try_send(());
    } else if db
        .has("SELECT 1 FROM lan_config WHERE enabled=1", [])
        .unwrap_or(false)
    {
        *service = start(db.root.clone()).ok();
    }
}
fn start(root: PathBuf) -> Result<SyncSender<()>> {
    let (tx, rx) = mpsc::sync_channel(1);
    let db = Store::open(&root)?;
    thread::Builder::new().name("lan".into()).spawn(move || {
        let mut socket: Option<TcpListener> = None;
        let mut bound = String::new();
        let mut dial: Option<SyncSender<()>> = None;
        let mut refresh = true;
        let mut retry = Instant::now();
        let mut check = Instant::now();
        loop {
            if refresh
                || (socket.is_none()
                    && !bound.is_empty()
                    && retry.elapsed() >= Duration::from_secs(3))
            {
                let cfg = config(&db).unwrap_or(V::Null);
                let addr = if cfg.yes("enabled") {
                    cfg.s("address")
                } else {
                    ""
                };
                if addr != bound || (!addr.is_empty() && socket.is_none()) {
                    socket = None;
                    bound = addr.to_owned();
                    retry = Instant::now();
                    if let Ok(a) = address(addr) {
                        if let Ok(listener) = TcpListener::bind(a)
                            && listener.set_nonblocking(true).is_ok()
                        {
                            socket = Some(listener);
                        }
                    }
                    let listening = if socket.is_some() {
                        bound.clone()
                    } else {
                        String::new()
                    };
                    let previous =
                        std::mem::replace(&mut *LISTENING.lock().unwrap(), listening.clone());
                    if previous != listening {
                        let _ = db.signal();
                    }
                }
                if cfg.yes("enabled") && dial.is_none() {
                    dial = dialer(&root).ok();
                }
                if !cfg.yes("enabled") {
                    dial = None;
                }
                if let Some(worker) = &dial {
                    let _ = worker.try_send(());
                }
                refresh = false;
                check = Instant::now();
            }
            if let Some(listener) = &socket
                && let Ok((s, _)) = listener.accept()
            {
                if let Ok(peer) = s.peer_addr()
                    && let std::net::IpAddr::V4(ip) = peer.ip()
                    && (ip.is_loopback() || ip.is_private())
                    && s.set_nonblocking(false).is_ok()
                    && let Ok(id) = wire::exchange(&db, s, None)
                {
                    let _ = mark(&db, &id, true);
                }
                refresh = true;
            }
            let wait = if socket.is_some() {
                Duration::from_millis(120)
            } else if dial.is_some() || !bound.is_empty() {
                Duration::from_secs(3)
            } else {
                Duration::from_secs(600)
            };
            match rx.recv_timeout(wait) {
                Ok(()) => refresh = true,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if check.elapsed() >= Duration::from_secs(3) {
                        refresh = true
                    }
                }
            }
        }
    })?;
    Ok(tx)
}

fn dialer(root: &Path) -> Result<SyncSender<()>> {
    let db = Store::open(root)?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new().name("lan-sync".into()).spawn(move ||{
        let mut next=std::collections::HashMap::<String,Instant>::new();
        loop{
            if matches!(rx.recv_timeout(Duration::from_secs(4)),Err(mpsc::RecvTimeoutError::Disconnected)){break;}
            let Ok(contacts)=db.rows("SELECT c.id,c.last_error, EXISTS(SELECT 1 FROM lan_mail WHERE contact=c.id AND (state='queued' OR report=1)) AS pending
                FROM lan_contacts c JOIN lan_config l ON l.enabled=1 WHERE c.enabled=1 AND c.address<>'' ORDER BY pending DESC",[]) else{continue};
            for c in contacts{
                let id=c.s("id");
                let delay=if !c["last_error"].is_null(){15}else if c.yes("pending"){0}else{4};
                if next.get(id).is_some_and(|t|t.elapsed()<Duration::from_secs(delay)){continue;}
                let _=sync(&db,&json!({"contact":id}));
                next.insert(id.to_owned(),Instant::now());
            }
        }
    })?;
    Ok(tx)
}

#[cfg(test)]
mod tests;
