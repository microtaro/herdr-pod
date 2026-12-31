// A local answer is linked to the outgoing post, which owns the return route.
// Never reconstruct a recipient from a label, a thread id, or a chat supplied
// by the replier. A status reply adds context without starting a second turn.
use super::*;

fn prior(db: &Store, p: &V) -> Result<Option<V>> {
    Ok(db
        .rows(
            "SELECT q.request,q.member,q.envelope,q.stopped,a.id AS answer FROM messages a
        JOIN messages m ON m.id=a.reply_to AND m.chat=a.chat
        JOIN peer_questions q ON q.post=m.id
        WHERE a.id=? AND a.chat=? AND a.role='answer' AND a.purpose='reply'
          AND m.purpose='remote-mail' AND m.role='outgoing' AND q.state='sent'
          AND q.finished IS NOT NULL AND q.answer IS NOT NULL",
            params![p["message"], p["chat"]],
        )?
        .pop())
}

fn prepare(db: &Store, p: &V, row: &V) -> Result<V> {
    ensure!(
        !p.yes("_noPeerReply")
            && [
                "on",
                "onClient",
                "run",
                "target",
                "to",
                "files",
                "payload",
                "botToken",
                "callerSessionId",
                "viewerChat",
                "agent",
                "task",
                "dispatch",
                "item",
                "threadId",
                "priority",
                "type"
            ]
            .iter()
            .all(|k| p[*k].is_null())
            && !p.yes("failed"),
        "request_mismatch: この返信は元の端末から本人が宛先を指定せずに送ってください"
    );
    rooms::verify_origin(db, p)?;
    ensure!(
        !row.yes("stopped"),
        "request_mismatch: 元の登録は解除されています"
    );
    let body = p.field("body", 32000)?;
    let member: V = serde_json::from_str(row.s("member"))?;
    let envelope: V = serde_json::from_str(row.s("envelope"))?;
    let host = servers::lookup(db, member.s("environmentId"))?;
    let sender = direct(db, p.field("chat", 128)?)?;
    ensure!(
        envelope["kind"] == "mail"
            && envelope["origin"] == servers::identity(db)?
            && member["sourceChat"] == sender["id"]
            && member["sourceBot"] == sender["bot"]
            && member["core"] == host["core"]
            && member["cli"] == host["cli"]
            && envelope["expectedEnvironment"] == host["environmentId"]
            && member["chatSessionId"] == envelope["chatSessionId"]
            && member["botId"] == envelope["botId"],
        "request_mismatch: 返信先が変更されました"
    );
    let subject = envelope.s("subject");
    let subject = if subject.is_empty() || subject.starts_with("Re: ") || subject.len() > 996 {
        envelope["subject"].clone()
    } else {
        json!(format!("Re: {subject}"))
    };
    Ok(
        json!({"chat":sender["id"],"on":host["environmentId"],"type":"status",
        "target":format!("chat:{}",member.field("chatSessionId",128)?),"threadId":envelope["threadId"],
        "subject":subject,"body":body,"message":row["answer"],"_mutation":p["_mutation"]}),
    )
}

pub(crate) fn reply(db: &Store, p: &V) -> Result<Option<V>> {
    let Some(row) = prior(db, p)? else {
        return Ok(None);
    };
    let params = prepare(db, p, &row)?;
    submit(db, &params, Some(&row)).map(Some)
}

pub(super) fn link(db: &Store, p: &V, row: &V, host: &V, envelope: &mut V) -> Result<()> {
    ensure!(
        prior(db, p)?.as_ref() == Some(row),
        "返信元が見つかりません"
    );
    let old: V = serde_json::from_str(row.s("envelope"))?;
    let member: V = serde_json::from_str(row.s("member"))?;
    ensure!(
        host["core"] == member["core"]
            && host["cli"] == member["cli"]
            && [
                "expectedEnvironment",
                "expectedRoot",
                "origin",
                "botId",
                "chatSessionId",
                "threadId"
            ]
            .iter()
            .all(|k| envelope[*k] == old[*k]),
        "返信先が変更されました"
    );
    envelope["replyTo"] = row["request"].clone();
    envelope["replyConversation"] = old["conversation"].clone();
    Ok(())
}

pub(super) fn resolve(db: &Store, p: &V) -> Result<V> {
    if p["replyTo"].is_null() && p["replyConversation"].is_null() {
        return Ok(V::Null);
    }
    ensure!(
        p["type"] == "status"
            && p["address"]["item"].is_null()
            && identifier(p.s("replyTo"), "msg_")
            && identifier(p.s("replyConversation"), "peerconv_"),
        "返信元を確認してください"
    );
    let row = db.one("SELECT a.id,r.payload FROM peer_receipts r
        JOIN messages m ON m.id=r.message AND m.chat=r.chat AND m.outcome='answered'
        JOIN messages a ON a.reply_to=m.id AND a.chat=m.chat AND a.purpose='peer-reply' AND a.role='outgoing'
        WHERE r.origin=? AND r.request=? AND r.chat=?",
        params![p["origin"],p["replyTo"],p["chatSessionId"]]).context("返信元の会話を確認できません")?;
    let original: V = serde_json::from_str(row.s("payload"))?;
    ensure!(
        original["kind"] == "mail"
            && original["conversation"] == p["replyConversation"]
            && ["expectedRoot", "expectedEnvironment", "threadId", "botId"]
                .iter()
                .all(|key| p[*key] == original[*key]),
        "別の会話への返信です"
    );
    Ok(row["id"].clone())
}

#[cfg(test)]
pub(in crate::peer) fn reserved_reply(db: &Store, other: &Store, c: &V, server: &V) -> Result<(V, V)> {
    let id = db.one(
        "SELECT id FROM messages WHERE role='answer' AND chat=?",
        [c.s("id")],
    )?;
    let mut p = json!({"message":id["id"],"chat":c["id"],"body":"ありがとう","on":"Lab"});
    let row = prior(db, &p)?.unwrap();
    assert!(prepare(db, &p, &row).is_err());
    p["on"] = V::Null;
    let data = prepare(db, &p, &row)?;
    let address = json!({"target":data["target"]});
    let probe = servers::call(
        other,
        "peer.identity",
        &json!({"mailRecipient":address,"withRoot":true}),
    )?;
    let sent = reserve(db, c, &data, server, &probe, &address, Some(&row))?;
    let q = db.one(
        "SELECT * FROM peer_questions WHERE request=?",
        [sent.s("messageId")],
    )?;
    Ok((q, id))
}

#[cfg(test)]
pub(super) fn check(db: &Store, other: &Store, c: &V, server: &V) -> Result<()> {
    let (q, id) = reserved_reply(db, other, c, server)?;
    let mut envelope: V = serde_json::from_str(q.s("envelope"))?;
    let mut bad = envelope.clone();
    bad["replyConversation"] = json!("peerconv_000000000000");
    assert!(resolve(other, &bad).is_err());
    let response = other.tx(true, || {
        delivery::accept(other, &envelope, &mut Effects::default())
    })?;
    assert!(response.yes("finished"));
    delivery::settle(db, &q, Ok(response))?;
    assert!(
        db.one(
            "SELECT consumed FROM messages WHERE id=?",
            params![id["id"]]
        )?
        .yes("consumed")
    );
    envelope["threadId"] = json!("wrong");
    assert!(resolve(other, &envelope).is_err());
    Ok(())
}

#[cfg(test)]
pub(super) fn check_removed(db: &Store, p: &V) -> Result<()> {
    let row = prior(db, p)?.context("返信元が必要です")?;
    assert!(prepare(db, p, &row).is_err());
    Ok(())
}
