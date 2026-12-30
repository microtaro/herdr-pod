//! Reassignment keeps the original workspace references and transfers only
//! pending assignment mail, leaving earlier messages in the conversation.
use super::*;

fn move_files(db: &Store, id: i64, folder: &str) -> Result<()> {
    if folder.is_empty() {
        return Ok(());
    }
    for link in db.rows(
        "SELECT id,target FROM links WHERE item=? AND kind='file'",
        [id],
    )? {
        let path = link.s("target");
        let drive = path.as_bytes();
        if path.starts_with(['/', '\\'])
            || path == "~"
            || path.starts_with("~/")
            || path.starts_with("~\\")
            || drive.len() >= 3
                && drive[0].is_ascii_alphabetic()
                && drive[1] == b':'
                && matches!(drive[2], b'/' | b'\\')
        {
            continue;
        }
        // Resolve the name lexically. A linked file can be a proposed output.
        let mut next = PathBuf::from(folder);
        for part in Path::new(path).components() {
            use std::path::Component::*;
            match part {
                CurDir => (),
                ParentDir => {
                    next.pop();
                }
                _ => next.push(part.as_os_str()),
            }
        }
        let target = next.to_string_lossy().into_owned();
        if db.has(
            "SELECT 1 FROM links WHERE item=? AND kind='file' AND target=?",
            params![id, target],
        )? {
            db.exec("DELETE FROM links WHERE id=?", params![link["id"]])?;
        } else {
            db.exec(
                "UPDATE links SET target=? WHERE id=?",
                params![target, link["id"]],
            )?;
        }
    }
    Ok(())
}

pub(crate) fn reassign(db: &Store, row: &V, p: &V, by: &str, fx: &mut Effects) -> Result<V> {
    let id = row.n("id");
    ensure!(
        !matches!(row.s("state"), "done" | "canceled"),
        "閉じた仕事を再開してください"
    );
    let dest = p.s("bot");
    let cid = row.s("chat");
    let personal = dest.is_empty();
    let who = p["chat"].as_str();
    ensure!(
        !personal || who.is_none(),
        "本人への引き継ぎに会話は指定できません"
    );
    let same = if personal {
        row.yes("personal")
    } else {
        !row.yes("personal") && dest == row.s("bot") && who.is_none_or(|c| c == cid)
    };
    if same {
        return Ok(json!({"item":id,"unchanged":true}));
    }
    let previous = if row.s("bot").is_empty() {
        V::Null
    } else {
        db.bot(row.s("bot"))?
    };
    let from = if row.yes("personal") {
        json!({"kind":"owner"})
    } else {
        json!({"kind":"bot","botId":row["bot"],"name":previous["name"]})
    };
    let note = p.s("note").trim();
    ensure!(
        note.encode_utf16().count() <= 800,
        "引き継ぎの補足は800文字以内です"
    );
    let mut detail = json!({"from":from});
    if !note.is_empty() {
        detail["note"] = json!(note);
    }
    db.exec("UPDATE messages SET delivery='canceled',outcome='stopped',finished=?,error='担当が変わりました' WHERE item=? AND purpose='reassign' AND delivery IN ('queued','held')",params![now(),id])?;
    let mut notice = None;
    let name = if personal {
        db.exec("UPDATE items SET personal=1 WHERE id=?", [id])?;
        detail["to"] = json!({"kind":"owner"});
        "自分".to_owned()
    } else {
        let bot = db.bot(dest)?;
        let c = if let Some(who) = who {
            db.chat(who)?
        } else if row["bot"] == dest && !cid.is_empty() {
            db.chat(cid)?
        } else {
            db.one(
                "SELECT * FROM chats WHERE bot=? AND kind='home' AND closed=0",
                [dest],
            )?
        };
        ensure!(
            c["bot"] == dest && c["kind"] != "worker",
            "引き継ぎ先が違います"
        );
        db.ready(&c)?;
        if !p.yes("planOnly") || by != "owner" {
            ensure!(work::allowed(db, row)?, "先行の仕事か承認を待っています");
        }
        work::end_snooze(db, id, by)?;
        if row["bot"] != dest {
            move_files(db, id, previous.s("home"))?;
        }
        db.exec(
            "UPDATE items SET personal=0,bot=?,chat=? WHERE id=?",
            params![dest, c["id"], id],
        )?;
        detail["to"] = json!({"kind":"bot","botId":dest,"name":bot["name"]});
        if by == "owner" && p.yes("planOnly") {
            db.exec("UPDATE items SET state='planned' WHERE id=?", [id])?;
        } else if c["id"] != by {
            notice=Some(db.add(
                c.s("id"),
                if by == "owner" { "owner" } else { "handoff" },
                &format!(
                    "仕事 #{id} を引き継いでください。\n{}\n{}\n{}\n{}",
                    row.s("title"),
                    row.s("description"),
                    row.s("goal"),
                    note
                ),
                true,
                &json!({"item":id,"source":row["chat"],"purpose":"reassign",
                    "actorName":if by=="owner"{"Your owner"}else{previous.s("name")},
                    "change":if note.is_empty(){"reassigned it to you".to_owned()}else{format!("reassigned it to you: \"{note}\"")}}),
            )?);
            fx.wake.push(c.s("id").into());
        }
        bot.s("name").to_owned()
    };
    let eid = work::event(db, id, by, "assign", &name)?;
    db.exec(
        "UPDATE events SET detail=? WHERE id=?",
        params![detail, eid],
    )?;
    if let Some(mid) = notice {
        notice::record(db, mid, &[eid])?;
    }
    bump(db, id)?;
    if let Some(run) = row["run"].as_i64() {
        work::advance(db, run, fx)?;
    }
    Ok(json!({"item":id,"eventId":event_key(eid)}))
}
