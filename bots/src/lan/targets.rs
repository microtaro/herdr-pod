//! A share publishes a name and an opaque address for one contact only.
//! Neither a received request nor a decision received over the wire can wake a bot.
use super::*;
use std::collections::HashSet;

const MAX_BOTS: usize = 32;
fn address_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_name(s: &str) -> bool {
    s.len() <= 128 && !s.chars().any(char::is_control) && validate_text(s).is_ok()
}
fn available(b: &V) -> bool {
    !b.s("id").starts_with("project:")
        && !b.yes("paused")
        && !b.yes("archived")
        && agents::readable(b.s("agent"))
        && valid_name(b.s("name"))
}

pub(super) fn choices(db: &Store) -> Result<Vec<V>> {
    let on = db.features()?.bots;
    let mut bots = db.rows(
        "SELECT id,name,agent,paused,archived FROM bots WHERE id NOT LIKE 'project:%'
         AND (archived=0 OR id IN (SELECT bot FROM lan_shares)) ORDER BY name",
        [],
    )?;
    for b in &mut bots {
        b["available"] = json!(on && available(b));
    }
    Ok(bots)
}

fn directory(c: &V) -> Result<Vec<V>> {
    Ok(serde_json::from_str(c["roster"].as_str().unwrap_or("[]"))?)
}

pub(super) fn describe(db: &Store, contacts: &mut [V]) -> Result<()> {
    let shares = db.rows("SELECT contact,bot,recipient FROM lan_shares", [])?;
    for peer in contacts {
        peer["targets"] = json!(directory(peer)?);
        peer["addressing"] = json!(!peer["roster"].is_null());
        peer.as_object_mut().unwrap().remove("roster");
        peer["shares"] = V::Array(
            shares
                .iter()
                .filter(|s| s["contact"] == peer["id"])
                .map(|s| json!({"bot":s["bot"],"recipient":s["recipient"]}))
                .collect(),
        );
    }
    Ok(())
}

// Only the local owner calls this function. Issuing a new share mints a fresh
// address, even if the same bot is later shared with this contact again.
pub(super) fn share(db: &Store, c: &V, p: &V) -> Result<V> {
    let id = c.s("id");
    let bot = p.field("bot", 128)?;
    let enable = p["enabled"].as_bool().context("共有するか選んでください")?;
    let b = if enable {
        db.bot(bot)?
    } else {
        db.one("SELECT name FROM bots WHERE id=?", [bot])?
    };
    ensure!(
        p["name"] == b["name"]
            && p["review"]["key"] == c["public"]
            && p["review"]["name"] == c["name"],
        "相手またはボットが変更されました。もう一度確認してください"
    );
    if enable {
        ensure!(
            db.features()?.bots && available(&b),
            "このボットは今、依頼を受けられません"
        );
        ensure!(
            db.one("SELECT count(*) AS n FROM lan_shares WHERE contact=?", [id])?
                .n("n")
                < MAX_BOTS as i64,
            "1人に共有できるボットは32体までです"
        );
        db.exec(
            "INSERT OR IGNORE INTO lan_shares(contact,bot,recipient) VALUES(?,?,?)",
            params![id, bot, uid()],
        )?;
    } else {
        let recipient = p.field("recipient", 32)?;
        ensure!(
            db.exec(
                "DELETE FROM lan_shares WHERE contact=? AND bot=? AND recipient=?",
                params![id, bot, recipient]
            )? == 1,
            "共有状態が変わりました。もう一度確認してください"
        );
        db.exec("UPDATE lan_mail SET state='read',decision='unavailable',report=1 WHERE contact=? AND incoming=1 AND recipient=? AND decision='pending'",
            params![id,recipient])?;
    }
    Ok(json!({}))
}

pub(super) fn forget(db: &Store, id: Option<&str>) -> Result<()> {
    db.exec(
        "DELETE FROM lan_shares WHERE ?1 IS NULL OR contact=?1",
        [id],
    )?;
    db.exec(
        "UPDATE lan_contacts SET roster=NULL WHERE ?1 IS NULL OR id=?1",
        [id],
    )?;
    db.exec("UPDATE lan_mail SET report=0, decision=CASE WHEN decision='pending' THEN 'unavailable' ELSE decision END,
      state=CASE WHEN decision='pending' THEN 'read' ELSE state END WHERE (?1 IS NULL OR contact=?1) AND recipient IS NOT NULL",[id])?;
    Ok(())
}

pub(super) fn legacy(db: &Store, id: &str) -> Result<()> {
    if db.exec(
        "UPDATE lan_contacts SET roster=NULL WHERE id=? AND roster IS NOT NULL",
        [id],
    )? > 0
    {
        db.signal()?;
    }
    Ok(())
}

pub(super) fn destination(c: &V, p: &V) -> Result<V> {
    ensure!(
        p.get("botId").is_none() && p.get("bot").is_none(),
        "相手が共有した宛先を選んでください"
    );
    if p["recipient"].is_null() {
        ensure!(p["recipientName"].is_null(), "宛先を選び直してください");
        return Ok(V::Null);
    }
    ensure!(p.s("reply").is_empty(), "返信は本人宛てです");
    let target = directory(c)?
        .into_iter()
        .find(|b| b["id"] == p["recipient"] && b["name"] == p["recipientName"])
        .context("宛先の共有または名前が変わりました。もう一度選んでください")?;
    ensure!(
        p["review"]["key"] == c["public"] && p["review"]["name"] == c["name"],
        "送信先を確認してください"
    );
    Ok(target)
}

fn shared_bot(db: &Store, id: &str, recipient: &str) -> Result<Option<V>> {
    Ok(db.rows("SELECT b.* FROM lan_shares s JOIN bots b ON b.id=s.bot WHERE s.contact=? AND s.recipient=?",
      params![id,recipient])?.pop())
}

pub(super) fn decide(db: &Store, c: &V, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    let id = c.s("id");
    let recipient = p.field("recipient", 32)?;
    let mail = db.one("SELECT seq,body,recipient_name FROM lan_mail WHERE contact=? AND incoming=1 AND id=? AND recipient=?
        AND state='unread' AND decision='pending' AND chat IS NULL",params![id,p.field("id",32)?,recipient])
        .context("この依頼は確認済みか、共有が解除されています")?;
    ensure!(
        p["confirmed"] == true
            && p["body"] == mail["body"]
            && p["review"]["key"] == c["public"]
            && p["review"]["name"] == c["name"],
        "相手と依頼の内容を確認し直してください"
    );
    let (decision, chat) = if op == "lan.accept" {
        let b = shared_bot(db, id, recipient)?.context("このボットの共有は解除されています")?;
        ensure!(
            p["bot"] == b["id"] && p["name"] == b["name"] && available(&b) && db.features()?.bots,
            "宛先のボットを確認してください。現在は実行できません"
        );
        let chat = consult(db, c, &b, mail.s("body"), fx)?;
        ("accepted", Some(chat))
    } else {
        ("declined", None)
    };
    db.exec(
        "UPDATE lan_mail SET state='read',decision=?,chat=?,report=1 WHERE seq=?",
        params![decision, chat, mail["seq"]],
    )?;
    Ok(json!({"decision":decision,"chat":chat}))
}

fn publish(db: &Store, id: &str) -> Result<Vec<V>> {
    let rows = db.rows(
        "SELECT s.recipient,b.id,b.name,b.agent FROM lan_shares s JOIN bots b ON b.id=s.bot
        WHERE s.contact=? AND b.archived=0 AND b.paused=0 ORDER BY b.name,s.recipient",
        [id],
    )?;
    if rows.is_empty() || !db.features()?.bots {
        return Ok(vec![]);
    }
    Ok(rows
        .into_iter()
        .filter(available)
        .map(|b| json!({"id":b["recipient"],"name":b["name"]}))
        .collect())
}

pub(super) fn offer(db: &Store, id: &str) -> Result<V> {
    db.tx(false, || {
        contact(db, id)?;
        let post = db
            .rows(
                "SELECT id,recipient,recipient_name AS name,body FROM lan_mail
             WHERE contact=? AND recipient IS NOT NULL AND incoming=0 AND state='queued'
             ORDER BY seq LIMIT 1",
                [id],
            )?
            .pop();
        let report = db
            .rows(
                "SELECT id,recipient,decision FROM lan_mail WHERE contact=? AND incoming=1
             AND report=1 ORDER BY seq LIMIT 1",
                [id],
            )?
            .pop();
        Ok(json!({"bots":publish(db,id)?,"post":post,"report":report}))
    })
}

fn validate_roster(raw: &V) -> Result<String> {
    let bots = raw.as_array().context("宛先一覧がありません")?;
    ensure!(bots.len() <= MAX_BOTS, "宛先が多すぎます");
    let mut ids = HashSet::new();
    for b in bots {
        ensure!(
            b.as_object().is_some_and(|obj| obj.len() == 2)
                && address_id(b.s("id"))
                && ids.insert(b.s("id"))
                && valid_name(b.s("name")),
            "宛先を確認してください"
        );
    }
    Ok(serde_json::to_string(bots)?)
}

// The route is resolved again here, after any period offline. A stale target
// never becomes ordinary mail, never defaults to another bot and cannot block the queue.
fn receive_post(db: &Store, id: &str, post: &V) -> Result<(V, bool)> {
    if post.is_null() {
        return Ok((V::Null, false));
    }
    let mid = post.s("id");
    let recipient = post.s("recipient");
    let name = post.s("name");
    ensure!(
        post.as_object().is_some_and(|p| p.len() == 4)
            && address_id(mid)
            && address_id(recipient)
            && valid_name(name),
        "指名の書式が違います"
    );
    let body = validate_text(post.s("body"))?;
    let ok = json!({"id":mid,"received":true});
    let old = db.rows(
        "SELECT recipient,body,recipient_name,state FROM lan_mail WHERE contact=? AND incoming=1 AND id=?",
        params![id, mid],
    )?.pop();
    if let Some(old) = old {
        ensure!(
            old["recipient"] == recipient
                && old["recipient_name"] == name
                && (old["state"] == "removed" || old["body"] == body),
            "同じ送信番号で依頼または宛先が異なります"
        );
        return Ok((ok, false));
    }
    let bot = shared_bot(db, id, recipient)?;
    if !bot.is_some_and(|b| available(&b) && b["name"] == name) || !db.features()?.bots {
        return Ok((json!({"id":mid,"received":false}), false));
    }
    capacity(db, id, true)?;
    db.exec("INSERT INTO lan_mail(contact,id,incoming,reply,body,state,created,recipient,recipient_name,decision)
        VALUES(?,?,1,'',?,'unread',?,?,?,'pending')",params![id,mid,body,now(),recipient,name])?;
    Ok((ok, true))
}

pub(super) fn receive_offer(db: &Store, id: &str, packet: &V) -> Result<V> {
    ensure!(
        packet
            .as_object()
            .is_some_and(|p| p.len() == 3 && p.contains_key("post") && p.contains_key("report")),
        "宛先情報が不正です"
    );
    let roster = validate_roster(&packet["bots"])?;
    let report = &packet["report"];
    // Idle polls only need to compare the roster. Do not take the SQLite
    // writer lock shared with the bot's turns unless there is work to do.
    if report.is_null() && packet["post"].is_null() && contact(db, id)?["roster"] == roster {
        return Ok(json!({"post":null,"report":null}));
    }
    let (result, changed) = db.tx(true, || {
        let c = contact(db, id)?;
        let mut changed = c["roster"] != roster;
        if changed {
            db.exec(
                "UPDATE lan_contacts SET roster=? WHERE id=?",
                params![roster, id],
            )?;
        }
        let (ack, inserted) = receive_post(db, id, &packet["post"])?;
        if !report.is_null() {
            let decision = report.s("decision");
            ensure!(
                report.as_object().is_some_and(|p| p.len() == 3)
                    && address_id(report.s("id"))
                    && address_id(report.s("recipient"))
                    && matches!(decision, "accepted" | "declined" | "unavailable"),
                "確認結果が不正です"
            );
            changed |= db.exec(
                "UPDATE lan_mail SET decision=?,state='delivered'
                 WHERE contact=? AND id=? AND recipient=? AND incoming=0
                 AND decision IS NULL AND state IN ('delivered','queued')",
                params![decision, id, report["id"], report["recipient"]],
            )? > 0;
        }
        Ok((
            json!({"post":ack,"report":report["id"]}),
            changed || inserted,
        ))
    })?;
    if changed {
        db.signal()?;
    }
    Ok(result)
}

pub(super) fn confirm(db: &Store, id: &str, offered: &V, ack: &V) -> Result<()> {
    let post = &offered["post"];
    let report = &offered["report"];
    ensure!(
        ack.as_object()
            .is_some_and(|a| a.len() == 2 && a.contains_key("post") && a.contains_key("report"))
            && ack["report"] == report["id"]
            && ack["post"]["id"] == post["id"]
            && (post.is_null() || ack["post"]["received"].is_boolean()),
        "確認された依頼が異なります"
    );
    if post.is_null() && report.is_null() {
        return Ok(());
    }
    let changed = db.tx(true, || {
        contact(db, id)?;
        if !report.is_null() {
            db.exec(
                "UPDATE lan_mail SET report=0 WHERE contact=? AND id=? AND incoming=1
                 AND recipient=? AND decision=?",
                params![id, report["id"], report["recipient"], report["decision"]],
            )?;
        }
        if post.is_null() {
            return Ok(false);
        }
        let (state, decision) = if ack["post"]["received"] == true {
            ("delivered", None)
        } else {
            ("cancelled", Some("unavailable"))
        };
        Ok(db.exec(
            "UPDATE lan_mail SET state=?,decision=? WHERE contact=? AND id=?
             AND incoming=0 AND state='queued' AND recipient=?",
            params![state, decision, id, post["id"], post["recipient"]],
        )? > 0)
    })?;
    if changed {
        db.signal()?;
    }
    Ok(())
}
