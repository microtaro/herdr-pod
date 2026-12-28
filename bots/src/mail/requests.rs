//! Reconcile a bot question from durable facts in the writer's transaction.
//! A child may settle during its parent's turn, or outlive a host restart.
use super::*;

fn acting_request(db: &Store, m: &V) -> Result<Option<i64>> {
    let id = match m.s("role") {
        "peer" if matches!(m.s("purpose"), "question" | "handoff") => Some(m.n("id")),
        "answer" | "failure" | "notice" => db
            .rows(
                "SELECT parent FROM request_children WHERE child=?",
                [m.n("reply_to")],
            )?
            .first()
            .map(|r| r.n("parent")),
        _ => None,
    };
    Ok(id)
}

pub(crate) fn link(db: &Store, c: &V, m: &V, child: i64) -> Result<()> {
    if c["kind"] == "worker" || !c["room"].is_null() {
        return Ok(());
    }
    // The caller of orchestration.send gets its own outgoing receipt. Never
    // associate an idle chat's latest question with an unrelated new send.
    let active = if m["role"] == "outgoing" {
        db.rows(
            "SELECT * FROM messages WHERE chat=? AND delivery='running' LIMIT 1",
            [c.s("id")],
        )?
        .pop()
    } else {
        None
    };
    if let Some(parent) =
        acting_request(db, active.as_ref().unwrap_or(m))?.or(m["taken_request"].as_i64())
    {
        let linked=db.exec("INSERT INTO request_children(child,parent)
            SELECT ?1,id FROM messages WHERE id=?2 AND chat=?3 AND outcome='' AND role='peer' AND purpose IN ('question','handoff')",
            params![child,parent,c["id"]])?;
        if linked == 1 {
            db.exec(
                "INSERT OR IGNORE INTO request_watches(request) VALUES(?)",
                [parent],
            )?;
        }
    }
    Ok(())
}

// A follow-up can only reply on behalf of its own original recipient.
pub(crate) fn parent(db: &Store, c: &V, m: &V) -> Result<Option<V>> {
    if !matches!(m.s("role"), "answer" | "failure" | "notice") {
        return Ok(None);
    }
    let Some(parent) = acting_request(db, m)? else {
        return Ok(None);
    };
    Ok(db
        .rows(
            "SELECT q.* FROM messages q JOIN request_watches w ON w.request=q.id
        WHERE q.id=? AND q.chat=? AND q.outcome IN ('','unanswered')",
            params![parent, c["id"]],
        )?
        .pop())
}

fn watch(db: &Store, m: &V) -> Result<()> {
    db.exec("INSERT OR IGNORE INTO request_watches(request) SELECT id FROM messages WHERE id=? AND outcome=''",[m.n("id")])?;
    db.exec(
        "UPDATE messages SET consumed=1,mail_taker=chat WHERE id=? AND outcome=''",
        [m.n("id")],
    )?;
    Ok(())
}

fn busy(db: &Store, id: &str) -> Result<bool> {
    db.has(
        "SELECT 1 FROM messages WHERE chat=? AND delivery IN ('queued','running','held')",
        [id],
    )
}
fn awaiting_owner(db: &Store, id: &str) -> Result<bool> {
    db.has(
        "SELECT 1 FROM questions WHERE origin=?1 AND answer IS NULL AND canceled=0
        UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'
        UNION ALL SELECT 1 FROM requests WHERE chat=?1 AND state='open'",
        [id],
    )
}

fn waiting(db: &Store, request: i64) -> Result<bool> {
    db.has("SELECT 1 FROM request_children l JOIN messages child ON child.id=l.child JOIN chats c ON c.id=child.chat
        WHERE l.parent=?1 AND child.outcome='' AND c.closed=0 AND c.bot IS NOT NULL
        AND child.delivery NOT IN ('failed','canceled') AND c.stopped<child.root
        UNION ALL SELECT 1 FROM dispatches WHERE question_link=?1 AND state IN ('running','waiting')",[request])
}

pub(crate) fn after_turn(
    db: &Store,
    c: &V,
    m: &V,
    reply: &str,
    silent: bool,
    fx: &mut Effects,
) -> Result<()> {
    if let Some(original) = parent(db, c, m)? {
        if !silent && !waiting(db, original.n("id"))? {
            rooms::answer(db, c, &original, reply, false, fx)?;
        }
    } else if m["role"] == "peer" {
        if silent && c["room"].is_null() && matches!(m.s("purpose"), "question" | "handoff") {
            watch(db, m)?;
        } else if silent {
            rooms::answer(db, c, m, "返答なしで終了しました", true, fx)?;
        } else {
            rooms::answer(db, c, m, reply, false, fx)?;
        }
    }
    Ok(())
}

fn notice(db: &Store, m: &V, owner: bool, fx: &mut Effects) -> Result<()> {
    let id = m.n("id");
    let target = db.chat(m.s("source"))?;
    if !rooms::active(db, &target, m.n("root"))? {
        db.exec(
            "UPDATE messages SET outcome='stopped' WHERE id=? AND outcome=''",
            [id],
        )?;
        return Ok(());
    }
    let (purpose, body) = if owner {
        (
            "awaiting_owner",
            format!("依頼 #{id} は利用者に確認中です。回答が届くまでお待ちください。"),
        )
    } else {
        (
            "unanswered",
            format!(
                "依頼 #{id} は回答がないまま処理が終了しました。後から回答が届く場合があります。"
            ),
        )
    };
    let wake = db.ready(&target).is_ok();
    let mid=db.add(target.s("id"),"notice",&body,wake,&json!({"source":m["chat"],"reply_to":id,"root":m["root"],"purpose":purpose,"item":m["item"]}))?;
    db.exec("UPDATE messages SET mail_type='status',mail_thread=?,mail_run=?,mail_dispatch=? WHERE id=?",params![m["mail_thread"],m["mail_run"],m["mail_dispatch"],mid])?;
    if wake {
        fx.wake.push(target.s("id").to_owned());
    }
    Ok(())
}

pub(crate) fn reconcile(db: &Store, fx: &mut Effects) -> Result<()> {
    // Process descendants first. A newly queued callback keeps its parent alive.
    for row in db.rows(
        "SELECT request FROM request_watches WHERE told=0 ORDER BY request DESC",
        [],
    )? {
        let id = row.n("request");
        let m=db.one("SELECT m.*, w.held FROM messages m JOIN request_watches w ON m.id=w.request WHERE m.id=?",[id])?;
        if m.s("outcome").is_empty() && m["source"].is_string() {
            if waiting(db, id)? {
                continue;
            }
            // A deleted or unanswered child never emits an answer that could
            // release replies already held for this particular question.
            if db.exec("UPDATE messages SET delivery='queued' WHERE chat=? AND delivery='held'
                AND role IN ('answer','failure') AND reply_to IN (SELECT child FROM request_children WHERE parent=?)",
                params![m["chat"],id])?>0{
                fx.wake.push(m.s("chat").to_owned());
            }
            if busy(db, m.s("chat"))? {
                continue;
            }
            if awaiting_owner(db, m.s("chat"))? {
                if !m.yes("held") {
                    notice(db, &m, true, fx)?;
                    db.exec("UPDATE request_watches SET held=1 WHERE request=?", [id])?;
                }
                continue;
            }
            notice(db, &m, false, fx)?;
            db.exec(
                "UPDATE messages SET outcome='unanswered' WHERE id=? AND outcome=''",
                [id],
            )?;
        }
        db.exec("UPDATE request_watches SET told=1 WHERE request=?", [id])?;
    }
    Ok(())
}
