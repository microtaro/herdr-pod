//! The request card belongs to the sender. All links here are local to one Store.
use super::*;

fn eligible(db: &Store, c: &V, to: &V) -> Result<bool> {
    Ok(matches!(c.s("kind"), "home" | "chat")
        && c["room"].is_null()
        && c["id"] != to["id"]
        && !context::github_chat(db, c.s("id"))?
        && !db.has("SELECT 1 FROM workspaces WHERE chat=?", [c.s("id")])?)
}

pub(super) fn prepare(db: &Store, c: &V, to: &V, worker: &V, p: &V, kind: &str) -> Result<V> {
    let turn=db.rows("SELECT id,root,role,purpose,source,card FROM messages WHERE chat=? AND delivery='running' ORDER BY id LIMIT 1",[c.s("id")])?
        .pop().unwrap_or_default();
    let key = if worker["id"].is_number() {
        Some(format!("dispatch:{}", worker["id"]))
    } else {
        turn["id"].as_i64().map(|id| format!("{}:{id}", c.s("id")))
    };
    let destination = if p["destinationChat"] == "new" {
        "new"
    } else if to["kind"] == "home" {
        ""
    } else {
        to.s("id")
    };
    let send_key = key.as_ref().map(|k| {
        hash(
            &json!([
                k,
                to["bot"],
                destination,
                kind,
                p["subject"],
                p.s("body"),
                p["payload"]
            ])
            .to_string(),
        )
    });
    let parents=db.rows("SELECT m.id,m.root,m.depth,r.root_key,r.requesters FROM messages m
        LEFT JOIN mail_requests r ON r.message=m.id
        WHERE m.role='peer' AND m.purpose IN ('question','handoff')
          AND ((m.chat=?1 AND (m.id=?2 OR m.id IN (SELECT message FROM turn_inputs WHERE opener=?2)
          OR m.id IN (SELECT parent FROM request_children l JOIN messages a ON a.reply_to=l.child WHERE a.id=?2)))
          OR (m.id=?3 AND m.chat=?4))
        ORDER BY m.id",params![c["id"],turn["id"],worker["question_link"],worker["parent"]])?;
    let first = parents.first();
    let root = first.map(|m| m["root"].clone());
    let depth = parents.iter().map(|m| m.n("depth")).max().unwrap_or(0) + 1;
    let root_key = first
        .and_then(|m| m["root_key"].as_str())
        .map(str::to_owned)
        .or(key)
        .unwrap_or_else(|| format!("send:{}", uid()));
    let mut requesters = vec![];
    for parent in &parents {
        if let Ok(previous) = serde_json::from_str::<Vec<V>>(parent.s("requesters")) {
            for identity in previous {
                if !requesters.contains(&identity) {
                    requesters.push(identity);
                }
            }
        }
    }
    // Include all inputs to this turn. A remote question uses an owner-shaped
    // row for delivery, but carries no proof of the local owner's identity.
    if db.has("SELECT 1 FROM messages m WHERE (m.id=?1 OR m.id IN
            (SELECT message FROM turn_inputs WHERE opener=?1)) AND
            (m.purpose IN ('remote','github') OR (m.role IN ('owner','copy') AND m.source IS NOT NULL))",
            params![turn["id"]])? && !requesters.contains(&json!("unknown")) {
        requesters.push(json!("unknown"));
    }
    if requesters.is_empty() {
        requesters.push(json!(if turn["role"] == "owner" && context::input::personal(&turn)
            || p["_mailActor"].is_null() && turn.is_null()
        {
            "owner"
        } else {
            "unknown"
        }));
    }
    let target = db.bot(to.s("bot"))?;
    Ok(
        json!({"sendKey":send_key,"rootKey":root_key,"root":root,"depth":depth,
        "requesters":requesters,"triggeredBy":context::input::request_trigger(&turn),
        "show":eligible(db,c,to)?,"parents":parents.iter().map(|m|m.n("id")).collect::<Vec<_>>(),
        "toBotId":target["id"],"toBotName":target["name"],"purpose":kind,
        "subject":routing::units(p.s("subject"),300)}),
    )
}

pub(super) fn duplicate(db: &Store, meta: &V) -> Result<Option<V>> {
    let Some(key) = meta["sendKey"].as_str() else {
        return Ok(None);
    };
    let record=db.rows("SELECT m.id,m.root,m.chat,m.mail_run FROM mail_requests r LEFT JOIN messages m ON m.id=r.message
        WHERE r.send_key=? AND r.outcome='' AND coalesce(m.outcome,'')='' ORDER BY r.message DESC LIMIT 1",[key])?.pop();
    Ok(record.map(|m|{
        let guidance="同じ依頼が確認待ちです。再送せず受信結果を確認してください。";
        if m["id"].is_null(){
            json!({"duplicate":true,"guidance":guidance,"messages":[],"recipients":[]})
        } else {
            json!({"duplicate":true,"guidance":guidance,"message":m["id"],"messages":[m["id"]],"recipients":[m["chat"]],"root":m["root"],"runId":m["mail_run"]})
        }
    }))
}

pub(super) fn store(db: &Store, from: &V, to: &V, out: i64, mid: i64, meta: &V) -> Result<()> {
    if !meta.is_object() {
        return Ok(());
    }
    db.exec("INSERT INTO mail_requests(message,outgoing,source,target,sender,recipient,send_key,root_key,depth,requesters,item_uid)
        SELECT m.id,?2,?3,m.chat,?4,?5,?6,?7,?8,?9,i.uid FROM messages m
        LEFT JOIN item_identity i ON i.item=m.item WHERE m.id=?1",
        params![mid,out,from["id"],from["bot"],to["bot"],meta["sendKey"],meta["rootKey"],meta["depth"],meta["requesters"]])?;
    db.exec(
        "UPDATE messages SET depth=?,root=coalesce(?,root) WHERE id=?",
        params![meta["depth"], meta["root"], mid],
    )?;
    if meta["triggeredBy"].is_object() {
        context::input::save(db, to.s("id"), mid, &json!({"requestTrigger":meta["triggeredBy"]}))?;
    }
    if meta.yes("show") {
        let card = json!({"botRequest":{"toBotId":meta["toBotId"],"toBotName":meta["toBotName"],"purpose":meta["purpose"],
            "subject":meta["subject"],"messageId":mid.to_string(),"chatId":to["id"]}});
        db.exec("UPDATE messages SET card=? WHERE id=?", params![card, out])?;
    }
    Ok(())
}

// Only a policy refusal at admission creates a line. Bad parameters, a
// transport outage and an ambiguous alias must leave no apparent recipient.
pub(super) fn refused(db: &Store, p: &V, error: &anyhow::Error) -> Result<()> {
    if !matches!(p.s("type"), "question" | "handoff")
        || p.yes("asking")
        || !p["on"].is_null()
        || !p["onClient"].is_null()
    {
        return Ok(());
    }
    let code = match error.to_string().as_str() {
        "bot_paused" => "bot_paused",
        "bots_disabled" => "bots_disabled",
        "recipient_unreachable" => "recipient_unreachable",
        _ => return Ok(()),
    };
    let Some(name) = routing::name(p.s("target")) else {
        return Ok(());
    };
    let added=db.tx(true,||{
        rooms::verify_origin(db,p)?;
        let from=db.chat(p.s("chat"))?;
        let target=routing::bot(db,name,false)?;
        let to=db.chat(target.as_str().unwrap_or(""))?;
        if !eligible(db,&from,&to)? || from.yes("closed"){return Ok(false);}
        let bot=db.bot(to.s("bot"))?;
        let key=p["_mutation"].as_str().map(|v|format!("mail-refusal/{}",hash(v)));
        if db.has("SELECT 1 FROM messages WHERE nonce=?",params![key])? {return Ok(false);}
        let card=json!({"botRequest":{"toBotId":bot["id"],"toBotName":bot["name"],"purpose":p["type"],
            "subject":routing::units(p.s("subject"),300),"refusal":code}});
        let id=db.add(from.s("id"),"outgoing",&format!("{} に送信できませんでした",bot.s("name")),false,&json!({"purpose":"bot-refusal","nonce":key}))?;
        db.exec("UPDATE messages SET card=? WHERE id=?",params![card,id])?;
        Ok(true)
    })?;
    if added {
        db.signal()?;
    }
    Ok(())
}

pub(crate) fn read(db: &Store, m: &mut V) -> Result<()> {
    if !m["card"]["botRequest"]["client"].is_null() {return Ok(());}
    let Some(id) = m["card"]["botRequest"]["messageId"]
        .as_str()
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return Ok(());
    };
    let Some(row)=db.rows("SELECT r.outcome,r.ended,r.target,r.recipient,m.chat,m.mail_thread,
        EXISTS(SELECT 1 FROM approvals WHERE chat=r.target AND state='open') AS permission
        FROM mail_requests r LEFT JOIN messages m ON m.id=r.message WHERE r.message=? AND r.outgoing=? AND r.source=?",
        params![id,m["id"],m["chat"]])?.pop()else{return Ok(())};
    let mut card = m["card"]["botRequest"].clone();
    card["chatId"] = row["chat"].clone();
    card["outcome"] = row["outcome"].clone();
    card["endedAt"] = row["ended"].clone();
    card["permission"] = json!(row.yes("permission"));
    if row["chat"].is_string() {
        // The first reading can be arbitrarily late. Once settled, keep a
        // rendered page stable after one day but always refresh a new page.
        let answers = db.rows(
            "SELECT id,body,json_extract(card,'$.correction') AS correction FROM messages WHERE chat=? AND reply_to=? AND role='answer'
            AND mail_thread=coalesce(?,CAST(? AS TEXT)) ORDER BY id",
            params![m["chat"], id, row["mail_thread"], id],
        )?;
        card["answer"] = answers
            .last()
            .map(|a| a["body"].clone())
            .unwrap_or_default();
        card["correction"] = json!(answers.last().is_some_and(|a| a.yes("correction")));
        card["mailIds"] = json!(answers.iter().map(|a| a.n("id")).collect::<Vec<_>>());
    }
    m["card"]["botRequest"] = card;
    Ok(())
}

// The in-turn peer tool and the CLI share one durable receipt format.
pub(crate) fn from_turn(db: &Store, c: &V, dest: &V, m: &V, op: &V, mid: i64) -> Result<()> {
    if m["role"] == "outgoing"
        || c["kind"] == "worker"
        || dest["kind"] == "worker"
        || !c["room"].is_null()
        || !dest["room"].is_null()
        || !eligible(db, c, dest)?
    {
        return Ok(());
    }
    let purpose = op["purpose"].as_str().unwrap_or("question");
    if !matches!(purpose, "question" | "handoff") {
        return Ok(());
    }
    let mut args = op.clone();
    if args["subject"].is_null() {
        args["subject"] = args["body"].clone();
    }
    let meta = prepare(db, c, dest, &V::Null, &args, purpose)?;
    let out = db.add(
        c.s("id"),
        "outgoing",
        meta.s("subject"),
        false,
        &json!({"root":m["root"],"purpose":purpose}),
    )?;
    store(db, c, dest, out, mid, &meta)
}
