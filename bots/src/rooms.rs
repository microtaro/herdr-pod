mod history;
use super::*;
use std::collections::HashSet;
pub fn members(db: &Store, room: &str) -> Result<Vec<V>> {
    db.rows("SELECT c.*,b.name,b.paused,b.archived FROM chats c JOIN bots b ON b.id=c.bot WHERE c.room=? AND c.closed=0 AND b.archived=0 ORDER BY c.seat,c.rowid", [room])
}
pub fn destinations(db: &Store, c: &V) -> Result<Vec<V>> {
    if let Some(room) = c["room"].as_str() {
        return Ok(members(db, room)?
            .into_iter()
            .filter(|m| m["id"] != c["id"])
            .collect());
    }
    let parent = c["parent"].as_str().unwrap_or(c.s("id"));
    db.rows(
        "SELECT c.id,c.title,c.kind,b.name,c.bot FROM chats c JOIN bots b ON b.id=c.bot WHERE c.closed=0 AND b.archived=0 AND b.paused=0 AND c.id<>?1 AND (c.parent=?2 OR c.id=?2 OR (?3=0 AND c.kind='home' AND c.bot<>?4))",
        params![c["id"], parent, c["kind"] == "worker", c["bot"]],
    )
}
fn post(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    if let Some(key)=p["nonce"].as_str() && let Some(prev)=db.rows("SELECT m.id,m.sequence,m.body,m.attachments,c.room FROM messages m JOIN chats c ON c.id=m.chat WHERE m.nonce=? AND m.role='owner'",[key])?.first(){
        let count=serde_json::from_str::<Vec<String>>(prev.s("attachments"))?.len();
        ensure!(prev["room"]==p["room"]&&prev.s("body")==p.s("body")&&count==p["attachments"].as_array().map_or(0,Vec::len),"この送信番号は別の投稿に使用済みです");
        return group::posted(db,prev.n("id"));
    }
    let data = files::preserve(db, p)?;
    let p = &data;
    let rid = p.s("room");
    let room = db.one("SELECT * FROM rooms WHERE id=? AND archived=0", [rid])?;
    ensure!(
        p["revision"].is_null() || room["revision"] == p["revision"],
        "参加者が変わりました。グループを開き直してください"
    );
    let mut seats = members(db, rid)?;
    let remote = peer::roster::members(db, rid)?;
    for member in &remote {
        let key = peer::roster::address(member);
        seats.push(json!({"id":key,"bot":key,"name":member["name"]}));
    }
    let body = p.s("body");
    ensure!(
        body.encode_utf16().count() <= 100000
            && (!body.trim().is_empty()
                || p["attachments"].as_array().is_some_and(|a| !a.is_empty())),
        "投稿は画像または10万文字以内の本文を指定してください"
    );
    let mut dest = seats
        .iter()
        .filter(|m| {
            p["members"]
                .as_array()
                .is_some_and(|a| a.contains(&m["bot"]))
        })
        .map(|m| m.s("id").to_owned())
        .collect::<Vec<_>>();
    if !p["members"].is_null() {
        let selected = p["members"]
            .as_array()
            .context("宛先の指定を確認してください")?;
        ensure!(
            dest.len() == selected.len(),
            "選択した宛先がないか重複しています。選び直してください"
        );
    }
    let has_images = p["attachments"].as_array().is_some_and(|v| !v.is_empty());
    let mut compact = None;
    if dest.is_empty() {
        let audience = mentions::reach(body, &seats, false, has_images, room["mode"] != "mention")?;
        dest = audience.targets;
        compact = audience.compact;
    } else if !has_images {
        compact = mentions::command(body.trim_start());
    }
    if dest.is_empty() {
        for s in &seats {
            if room["mode"] == "all" || room["mode"] == s["bot"] {
                dest.push(s.s("id").to_owned())
            }
        }
    }
    let selected: Vec<V> = remote
        .into_iter()
        .filter(|m| dest.contains(&peer::roster::address(m)))
        .collect();
    dest.retain(|id| !id.starts_with("remote:"));
    let reserve = |id| {
        peer::reserve(
            db,
            &room,
            id,
            &selected,
            body,
            p["attachments"].as_array().map_or(0, Vec::len),
            compact.is_some(),
        )
    };
    let sequence = db
        .one(
            "SELECT coalesce(max(sequence),0)+1 AS n FROM room_order WHERE room=?",
            [rid],
        )?
        .n("n");
    if room.yes("untitled") && compact.is_none() {
        let title = cut(
            body.lines()
                .find(|s| !s.trim().is_empty())
                .unwrap_or("画像")
                .trim(),
            80,
        );
        db.exec(
            "UPDATE rooms SET name=?,untitled=0 WHERE id=?",
            params![title, rid],
        )?;
        db.exec("UPDATE chats SET title=? WHERE room=?", params![title, rid])?;
    }
    if dest.is_empty() {
        let c = seats.first().context("メンバーがいません")?;
        let id=db.add(c.s("id"),"owner",body,false,&json!({"nonce":p["nonce"],"attachments":p["attachments"],"group":true,"purpose":if selected.is_empty(){"note"}else{"remote"}}))?;
        db.exec("UPDATE messages SET sequence=? WHERE id=?", [sequence, id])?;
        reserve(id)?;
        return group::posted(db, id);
    }
    let mut id = 0;
    for cid in dest {
        let c = db.chat(&cid)?;
        db.ready(&c)?;
        let lines = group::context::history(db, &c, if id == 0 { i64::MAX } else { id })?;
        if id == 0 {
            id = db.add(
                &cid,
                "owner",
                body,
                true,
                &json!({"nonce":p["nonce"],"group":true,"attachments":p["attachments"],"steer":p["steer"]!=false}),
            )?;
        } else {
            db.add(
                &cid,
                "copy",
                body,
                true,
                &json!({"root":id,"reply_to":id,"group":true,"attachments":p["attachments"],"steer":p["steer"]!=false}),
            )?;
        }
        let member_message = db.last();
        db.exec(
            "UPDATE messages SET operation=?,compact=? WHERE id=?",
            params![uid(), compact, member_message],
        )?;
        group::context::reserve(db, member_message, &lines)?;
        fx.wake.push(cid);
    }
    db.exec("UPDATE messages SET sequence=? WHERE id=?", [sequence, id])?;
    reserve(id)?;
    group::posted(db, id)
}
fn stop_receipt(db: &Store, c: &V, fx: &mut Effects) -> Result<V> {
    let id = c.s("id");
    let active = db.has(
        "SELECT 1 FROM messages WHERE chat=? AND delivery IN ('queued','running','held')",
        [id],
    )?;
    stop(db, c, fx)?;
    let row=db.one("SELECT stopped,coalesce((SELECT max(id) FROM messages WHERE chat=?1),0) AS seq FROM chats WHERE id=?1",[id])?;
    Ok(
        json!({"sessionId":id,"stopped":true,"ok":true,"replayed":false,"fence":row["stopped"],
             "cursor":{"epoch":id,"sequence":row["seq"]},"value":{"cancelled":active}}),
    )
}
pub fn stop(db: &Store, c: &V, fx: &mut Effects) -> Result<()> {
    stop_with_reason(db, c, fx, false)
}
fn stop_with_reason(db: &Store, c: &V, fx: &mut Effects, closing: bool) -> Result<()> {
    let reason = if closing {
        workers::CLOSED
    } else {
        "担当が停止しました"
    };
    db.exec("DELETE FROM continuations WHERE chat=?", [c.s("id")])?;
    db.exec(
        "UPDATE chats SET retry_at=NULL,retry_message=NULL WHERE id=?",
        [c.s("id")],
    )?;
    fx.stop.push(c.clone());
    db.exec(
        "UPDATE dispatches SET release_at=NULL WHERE worker=?",
        [c.s("id")],
    )?;
    let id = c.s("id");
    db.exec("UPDATE chats SET token=NULL,pid=NULL,address=NULL,stopped=(SELECT coalesce(max(id),0) FROM messages) WHERE id=?", [id])?;
    db.exec(
        "UPDATE approvals SET state='expired' WHERE state='open' AND chat=?",
        [id],
    )?;
    db.exec("DELETE FROM streams WHERE chat=?", [id])?;
    if c["kind"] == "worker" {
        mail::delivery::hand_back(db, id, false, fx)?;
    }
    let pending = db.rows(
        "SELECT * FROM messages WHERE chat=? AND (delivery IN ('queued','running','held') OR
         (? AND delivery='saved' AND role='peer' AND outcome='' AND consumed=0))",
        params![id, closing],
    )?;
    db.exec("UPDATE messages SET delivery='failed',manual_stop=1,finished=?,error='停止しました。再送前に作業結果を確認してください。' WHERE chat=? AND delivery IN ('queued','running','held')", params![now(), id])?;
    if closing {
        workers::operator_close(db, c, fx)?;
    }
    db.exec("UPDATE dispatches SET state='stopped',ended=?,settled=settled+1,summary='停止しました',acknowledged=0 WHERE worker=? AND state IN ('running','waiting')", params![now(), id])?;
    for m in pending {
        if m["role"] == "peer" {
            if m["delivery"] == "saved" {
                db.exec(
                    "UPDATE messages SET delivery='failed',finished=?,error=? WHERE id=?",
                    params![now(), reason, m["id"]],
                )?;
            }
            answer(db, c, &m, reason, true, fx)?;
        }
    }
    Ok(())
}
fn edit_room(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    let is_new = matches!(op, "room.create" | "room.thread");
    let id = if is_new {
        uid()
    } else {
        p.s("room").to_owned()
    };
    let mut ids = vec![];
    if let Some(a) = p["members"].as_array() {
        for b in a {
            let bid = b.as_str().context("担当を確認してください")?.to_owned();
            ensure!(!ids.contains(&bid), "同じ担当を2回選べません");
            ids.push(bid);
        }
    }
    let main = if op == "room.thread" {
        let r = db.one(
            "SELECT * FROM rooms WHERE id=? AND archived=0",
            [p.s("room")],
        )?;
        if ids.is_empty() {
            ids = members(db, r.s("id"))?
                .iter()
                .map(|m| m.s("bot").to_owned())
                .collect();
        }
        Some(r["main"].as_str().unwrap_or(r.s("id")).to_owned())
    } else {
        None
    };
    let name = p.field("name", 150)?.trim();
    let folder = p.s("folder");
    if !folder.is_empty() {
        db.exec("INSERT OR IGNORE INTO folders(name) VALUES(?)", [folder])?;
    }
    ensure!((1..=32).contains(&ids.len()), "1〜32人を選んでください");
    let mode = p["mode"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(&ids[0]);
    ensure!(
        matches!(mode, "all" | "mention") || ids.iter().any(|id| id == mode),
        "既定の担当を確認してください"
    );
    if is_new {
        db.exec(
            "INSERT INTO rooms(id,name,created,folder,mode,main) VALUES(?,?,?,?,?,?)",
            params![id, name, now(), folder, mode, main],
        )?;
    } else {
        ensure!(
            db.exec(
                "UPDATE rooms SET name=?,mode=?,folder=?,revision=revision+1 WHERE id=? AND archived=0 AND (?5 IS NULL OR revision=?5)",
                params![name, mode, folder, id,p["revision"]]
            )? == 1,
            "部屋がありません"
        );
    }
    if let Some(parent) = &main {
        db.exec("UPDATE rooms SET revision=(SELECT revision FROM rooms WHERE id=?),untitled=? WHERE id=?",params![parent,p.yes("autoTitle"),id])?;
    }
    peer::roster::edit(db, &id, &ids, p, main.as_deref())?;
    for c in members(db, &id)? {
        if !ids.iter().any(|b| *b == c["bot"]) {
            ensure!(
                !db.has(
                    "SELECT 1 FROM items WHERE chat=? AND state NOT IN ('done','canceled')",
                    [c.s("id")]
                )?,
                "未完了の仕事がある担当です"
            );
            ensure!(
                !db.has(
                    "SELECT 1 FROM questions WHERE origin=? AND canceled=0 AND answer IS NULL",
                    [c.s("id")]
                )?,
                "未回答の質問があります"
            );
            stop(db, &c, fx)?;
            db.exec("UPDATE chats SET closed=1 WHERE id=?", [c.s("id")])?;
        }
    }
    for (idx, bid) in ids.iter().enumerate() {
        let bot = db.bot(bid)?;
        ensure!(!bot.yes("archived"), "取り除いた担当です");
        if db.exec(
            "UPDATE chats SET title=?,seat=? WHERE room=? AND bot=? AND closed=0",
            params![name, idx, id, bid],
        )? == 0
        {
            let c = db.new_chat(&bot, name, "group", &json!({"room":id}))?;
            db.exec("UPDATE chats SET seat=? WHERE id=?", params![idx, c])?;
        }
    }
    if is_new {
        // Members run from their own homes. A room has a separate hidden
        // workspace shared by the main thread and each side thread.
        let home = if let Some(parent) = &main {
            db.one("SELECT home FROM rooms WHERE id=?", [parent])?["home"].clone()
        } else {
            json!(homes::reserve(db, name, true)?)
        };
        db.exec("UPDATE rooms SET home=? WHERE id=?", params![home, id])?;
    }
    let seats = members(db, &id)?;
    if !is_new && !p.yes("child") {
        for child in db.rows(
            "SELECT id,name FROM rooms WHERE main=? AND archived=0",
            [&id],
        )? {
            edit_room(
                db,
                "room.update",
                &json!({"room":child["id"],"name":child["name"],"members":p["members"],"remoteBots":p["remoteBots"],"mode":mode,"folder":folder,"child":true}),
                fx,
            )?;
        }
    }
    let mut result = json!({"room":id,"chat":seats[0]["id"],"group":group::profile(db,main.as_deref().unwrap_or(&id))?});
    if is_new && p.yes("openTab") {
        result["open"] = chats::offer_open(db, seats[0].s("id"))?;
    }
    if main.is_some() {
        result["threadId"] = json!(id);
    }
    Ok(result)
}
fn queue(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let chat = p.field("chat", 128)?;
    let m=db.one("SELECT m.* FROM messages m JOIN chats c ON c.id=m.chat WHERE m.id=? AND m.chat=? AND m.delivery='queued' AND m.role='owner' AND c.room IS NULL AND c.kind IN ('chat','home') AND m.purpose='' AND m.item IS NULL AND m.steer<>2",params![p["id"],chat])?;
    ensure!(p["expected"] == m["body"], "送信待ちの内容が更新されました");
    let id = m.n("id");
    match p.s("action") {
        "edit" => {
            db.exec(
                "UPDATE messages SET body=? WHERE id=?",
                params![p.field("body", 32000)?, id],
            )?;
        }
        "cancel" => {
            db.exec("DELETE FROM messages WHERE id=?", [id])?;
        }
        "up" | "down" | "send" => {
            let mut rows=db.rows("SELECT id,coalesce(queue_pos,id) AS pos FROM messages WHERE chat=? AND delivery='queued' AND role='owner' AND item IS NULL AND purpose='' AND steer<>2 ORDER BY pos,id",[chat])?;
            let i = rows
                .iter()
                .position(|v| v.n("id") == id)
                .context("メッセージが見つかりません")?;
            let mut order: Vec<i64> = rows.iter().map(|v| v.n("id")).collect();
            let target = match p.s("action") {
                "up" => i.saturating_sub(1),
                "down" => (i + 1).min(order.len() - 1),
                _ => 0,
            };
            order.remove(i);
            order.insert(target, id);
            for (r, num) in rows.drain(..).zip(order) {
                db.exec(
                    "UPDATE messages SET queue_pos=? WHERE id=?",
                    params![r["pos"], num],
                )?;
            }
            if p["action"] == "send" {
                db.exec("UPDATE messages SET steer=3 WHERE id=?", [id])?;
                fx.wake.push(chat.to_string());
            }
        }
        _ => bail!("送信待ちの操作を確認してください"),
    }
    Ok(json!({"id":id,"action":p["action"]}))
}
pub fn change(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    let id = p.s("chat");
    match op {
        "chat.queue" => return queue(db, p, fx),
        "chat.configure" => return chats::configure(db, p),
        "chat.tab" => {
            let c = db.chat(id)?;
            ensure!(
                c["kind"] == "chat" && !c.yes("closed"),
                "開いているサイドチャットを選んでください"
            );
            let visible = p["visible"]
                .as_bool()
                .context("タブの表示を指定してください")?;
            db.exec(
                "UPDATE chats SET tab_hidden=?1 WHERE id=?2 AND tab_hidden!=?1",
                params![!visible, id],
            )?;
            return Ok(json!({"chat":id,"tab":visible}));
        }
        "room.create" | "room.update" | "room.thread" => return edit_room(db, op, p, fx),
        "room.folder" => {
            let name = p.s("folder").trim();
            if !name.is_empty() {
                db.exec(
                    "INSERT OR IGNORE INTO folders(name) VALUES(?)",
                    [text(name, 150)?],
                )?;
            }
            db.exec(
                "UPDATE rooms SET folder=? WHERE id=?",
                params![name, p["room"]],
            )?;
        }
        "room.stop" | "room.delete" => {
            let room = p.field("room", 128)?;
            ensure!(
                db.has("SELECT 1 FROM rooms WHERE id=? AND archived=0", [room])?,
                "グループがありません"
            );
            if op == "room.stop" {
                db.exec("UPDATE rooms SET revision=revision+1 WHERE coalesce(main,id)=(SELECT coalesce(main,id) FROM rooms WHERE id=?)",[room])?;
                db.exec("UPDATE chats SET stopped_through=(SELECT coalesce(max(sequence),0) FROM room_order WHERE room=?1) WHERE room=?1 AND closed=0 AND (?2 IS NULL OR bot=?2)",params![room,p["bot"]])?;
            }
            peer::stop(db, room, if op == "room.stop" { p.s("bot") } else { "" })?;
            if op == "room.stop" && p["bot"].is_string() {
                if p.s("bot").starts_with("remote:") {
                    return Ok(json!({"results":[],"stopped":true}));
                }
                let seat = db.one(
                    "SELECT * FROM chats WHERE room=? AND bot=? AND closed=0",
                    params![room, p["bot"]],
                )?;
                let receipt = stop_receipt(db, &seat, fx)?;
                return Ok(json!({"chat":seat["id"],"results":[receipt]}));
            }
            db.exec(
                "UPDATE rooms SET stopped=(SELECT coalesce(max(id),0) FROM messages) WHERE id=?",
                [room],
            )?;
            let mut results = Vec::new();
            for c in members(db, room)? {
                results.push(stop_receipt(db, &c, fx)?);
            }
            if op == "room.stop" {
                return Ok(json!({"results":results}));
            }
            if op == "room.delete" {
                ensure!(!db.has("SELECT 1 FROM items i JOIN chats c ON c.id=i.chat WHERE c.room=? AND i.state NOT IN ('done','canceled')", [room])?, "未完了の仕事があります");
                db.exec("UPDATE chats SET closed=1 WHERE room=?", [room])?;
                db.exec(
                    "UPDATE rooms SET archived=1,name=name||' · '||substr(id,1,6) WHERE id=?",
                    [room],
                )?;
            }
        }
        "room.post" => return post(db, p, fx),
        "order" if p["sidebarOrder"].is_number() => {
            let pos = p["sidebarOrder"]
                .as_i64()
                .context("整数の並び順を指定してください")?;
            ensure!(
                db.exec(
                    "UPDATE rooms SET position=? WHERE id=? AND archived=0",
                    params![pos, p.field("room", 128)?]
                )? == 1,
                "グループがありません"
            );
        }
        "order" => {
            for (i, v) in p["ids"].as_array().context("並び順")?.iter().enumerate() {
                let sql = if p["kind"] == "room" {
                    "UPDATE rooms SET position=? WHERE id=?"
                } else {
                    "UPDATE bots SET position=? WHERE id=?"
                };
                db.exec(sql, params![i as i64 + 1, v])?;
            }
        }
        "chat.take" => {
            let bot = db.bot(p.s("bot"))?;
            let own = p["takeOver"]["workspace"]["id"] == bot["id"]
                && p["folder"].is_null()
                && p["space"].is_null();
            let path = if own {
                Path::new(bot.s("home"))
            } else {
                Path::new(p.field("folder", 4096)?)
            };
            ensure!(
                path.is_absolute() && path.is_dir(),
                "作業場所を確認してください"
            );
            let cwd = path.resolved()?;
            ensure!(
                own || !cwd.starts_with(&db.root),
                "Bots の保存先は引継ぎ対象にできません"
            );
            let message = if p.s("body").trim().is_empty() {
                "この作業場所で何をすればよいか、本人に確認してください。指示があるまでコマンドの実行、変更、担当への連絡はしないでください。"
            } else {
                p.field("body", 16000)?
            };
            let cid = if p.yes("home") {
                let home = db.one(
                    "SELECT * FROM chats WHERE kind='home' AND bot=?",
                    [bot.s("id")],
                )?;
                ensure!(
                    !db.has("SELECT 1 FROM workspaces WHERE chat=?", [home.s("id")])?,
                    "先に引継ぎを解除してください"
                );
                home.s("id").to_owned()
            } else {
                db.new_chat(
                    &bot,
                    if p.s("title").is_empty() {
                        cwd.file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("作業の引継ぎ")
                    } else {
                        p.field("title", 400)?
                    },
                    "chat",
                    &json!({"cwd":cwd,"agent":p["agent"],"model":p["model"],"effort":p["effort"]}),
                )?
            };
            db.ready(&db.chat(&cid)?)?;
            let note = if p.yes("home") {
                format!("作業場所　{}\n{message}", cwd.display())
            } else {
                message.to_owned()
            };
            let mid = db.add(&cid, "owner", &note, true, &json!({"purpose":"takeover"}))?;
            if let Some(handoff) = p.get("takeOver").filter(|v| v.is_object()) {
                let w = &handoff["workspace"];
                let facts =
                    json!({"id":w["id"],"name":w["name"],"project":w["project"],"folder":cwd});
                db.exec(
                    "INSERT INTO takeover_notes(message,workspace,agents,has_goal) VALUES(?,?,?,?)",
                    params![
                        mid,
                        facts,
                        handoff["agents"],
                        !p.s("body").trim().is_empty()
                    ],
                )?;
            }
            if !own {
                workspace::take(db, &cid, &cwd, message, mid, p, fx)?;
            }
            fx.wake.push(cid.clone());
            return Ok(json!({"chat":cid,"sessionId":cid,"handoff":mid}));
        }
        "chat.forget" => {
            let c = db.chat(id)?;
            let bot = db.bot(c.s("bot"))?;
            ensure!(
                c["kind"] == "chat" && c["cwd"] != bot["home"] && c.yes("closed"),
                "先に引き継いだ会話を閉じてください"
            );
            db.exec("DELETE FROM workspaces WHERE chat=?", [id])?;
            db.exec("UPDATE chats SET cwd=?,session=NULL,launch=(SELECT coalesce(max(id),0) FROM messages),stopped=(SELECT coalesce(max(id),0) FROM messages) WHERE id=?", params![bot["home"], id])?;
        }
        "chat.unseen" => {
            let c = db.chat(id)?;
            db.exec("UPDATE chats SET seen=coalesce((SELECT max(id)-1 FROM messages WHERE chat=chats.id AND role IN ('agent','answer','peer','report','failure')),seen) WHERE id=? OR room=?", params![id, c["room"]])?;
        }
        "chat.fork" | "chat.rewind" => return history::branch(db, p, op == "chat.rewind"),
        "chat.new" => {
            let cwd = if let Some(task) = p["task"].as_str() {
                let t=db.one("SELECT path FROM task_folders WHERE id=? AND root=(SELECT project FROM bots WHERE id=?)",params![task,p["bot"]])?;
                ensure!(Path::new(t.s("path")).is_dir(), "作業場所がありません");
                t["path"].clone()
            } else {
                V::Null
            };
            let cid = db.new_chat(
                &db.bot(p.s("bot"))?,
                p.field("title", 400)?,
                "chat",
                &json!({"cwd":cwd,"agent":p["agent"],"model":p["model"],"effort":p["effort"]}),
            )?;
            return Ok(json!({"chat":cid}));
        }
        "chat.send" => {
            let data = files::preserve(db, p)?;
            let p = &data;
            let c = db.chat(id)?;
            db.ready(&c)?;
            ensure!(c["room"].is_null(), "部屋の宛先を指定してください");
            let data = json!({"item":c["item"],"steer":p["steer"]!=false,"nonce":p["nonce"],"attachments":p["attachments"]});
            let mid = db.add(id, "owner", p.field("body", 32000)?, true, &data)?;
            if matches!(c.s("kind"), "home" | "chat") {
                context::stopped::register(db, id, mid)?;
            }
            fx.wake.push(id.into());
            return Ok(json!({"message":mid}));
        }
        "chat.batch-close" | "chat.batch-seen" => {
            let seen = op == "chat.batch-seen";
            let keys = p[if seen { "sessionIds" } else { "chatIds" }]
                .as_array()
                .context("対象を指定してください")?;
            ensure!(
                if seen {
                    keys.len() <= 100
                } else {
                    (1..=500).contains(&keys.len())
                },
                "会話の数を確認してください"
            );
            let mut results = vec![];
            for key in keys {
                let id = key
                    .as_str()
                    .context("会話IDを確認してください")?
                    .trim()
                    .trim_start_matches("chat:")
                    .trim_start_matches("orca_session_id:");
                let matches = db.rows(
                    "SELECT * FROM chats WHERE id=?1 OR (?2 AND session=?1)",
                    params![id, seen],
                )?;
                ensure!(matches.len() == 1 && !id.is_empty(), "会話が見つかりません");
                let c = &matches[0];
                ensure!(
                    p["bot"].is_null() || c["bot"] == p["bot"],
                    "別の担当の会話です"
                );
                if seen {
                    db.exec("UPDATE peer_questions SET unread=0 WHERE unread=1 AND post IN (SELECT m.id FROM messages m JOIN chats c ON c.id=m.chat WHERE c.room=?)",params![c["room"]])?;
                    db.exec("UPDATE chats SET seen=max(seen,coalesce((SELECT max(id) FROM messages WHERE chat=chats.id),0)) WHERE id=? OR room=?",params![c["id"],c["room"]])?;
                } else if !c.yes("closed") {
                    change(db, "chat.close", &json!({"chat":c["id"]}), fx)?;
                }
                results
                    .push(json!({"chatId":c["id"],"title":c["title"],"closed":!seen,"alreadyClosed":c.yes("closed"),"status":if seen{"seen"}else if c.yes("closed"){"already-closed"}else{"closed"}}));
            }
            return Ok(json!({"ok":true,"chats":results}));
        }
        "chat.seen" => {
            let c = db.chat(id)?;
            db.exec("UPDATE peer_questions SET unread=0 WHERE unread=1 AND post IN (SELECT m.id FROM messages m JOIN chats c ON c.id=m.chat WHERE c.room=? AND m.id<=?)",params![c["room"],p["seen"]])?;
            db.exec(
                "UPDATE chats SET seen=max(?,seen) WHERE id=? OR room=?",
                params![p["seen"], id, c["room"]],
            )?;
        }
        "chat.rename" => {
            ensure!(
                db.exec(
                    "UPDATE chats SET title=? WHERE id=? AND kind IN ('chat','worker')",
                    params![p.field("title", 400)?, id]
                )? > 0,
                "変更できません"
            );
        }
        "chat.delete" => {
            let c = db.chat(id)?;
            ensure!(
                p.yes("confirm")
                    && c["kind"] == "chat"
                    && c["room"].is_null()
                    && c["bot"] == p["bot"],
                "個別のチャットを指定し、削除を確認してください"
            );
            ensure!(
                !db.has(
                    "SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued')",
                    [id]
                )?,
                "作業中です"
            );
            ensure!(!db.has("SELECT 1 FROM schedules WHERE chat=?1 UNION ALL SELECT 1 FROM workspaces WHERE chat=?1 UNION ALL SELECT 1 FROM chats WHERE parent=?1 UNION ALL SELECT 1 FROM items WHERE chat=?1 UNION ALL SELECT 1 FROM messages WHERE source=?1 AND chat<>?1",[id])?,"この会話を使っている仕事や予定、引き継ぎがあります");
            stop(db, &c, fx)?;
            db.exec(
                "DELETE FROM settings WHERE name IN ('chat.permission/'||?1,'chat.speed/'||?1,'chat.branch/'||?1) OR name IN (SELECT 'chat.turn/'||id FROM messages WHERE chat=?1)",
                [id],
            )?;
            db.exec(
                "DELETE FROM draft_memory WHERE message IN (SELECT id FROM messages WHERE chat=?)",
                [id],
            )?;
            db.exec("DELETE FROM messages WHERE chat=?", [id])
                .context("ほかの記録がこの履歴を参照しています")?;
            db.exec("DELETE FROM chats WHERE id=?", [id])
                .context("ほかの記録がこの会話を参照しています")?;
            return Ok(
                json!({"deleted":id,"chat":db.one("SELECT id FROM chats WHERE bot=? AND kind='home'",[c.s("bot")])?["id"]}),
            );
        }
        "chat.close" | "chat.reset" => {
            let c = db.chat(id)?;
            if op == "chat.close" && !c.yes("closed") {
                ensure!(
                    !db.has("SELECT 1 FROM schedules WHERE chat=?", [id])?,
                    "このチャットは予定の実行先です。先に予定の実行先を変更してください"
                );
            }
            let closing = op == "chat.close" && c["kind"] == "worker" && !c.yes("closed");
            ensure!(
                closing
                    || !db.has(
                        "SELECT 1 FROM messages WHERE chat=? AND delivery IN ('running','queued')",
                        [id]
                    )?,
                "作業中です"
            );
            ensure!(
                !db.has(
                    "SELECT 1 FROM questions WHERE origin=? AND canceled=0 AND answer IS NULL",
                    [id]
                )?,
                "未回答の質問があります"
            );
            if op == "chat.reset" {
                ensure!(c["kind"] == "home", "ホームを選んでください");
                stop(db, &c, fx)?;
                db.exec("UPDATE chats SET session=NULL,launch=(SELECT coalesce(max(id),0) FROM messages) WHERE id=?", [id])?;
            } else {
                ensure!(
                    matches!(c.s("kind"), "chat" | "worker" | "auto"),
                    "ホームとグループは閉じられません"
                );
                if c.yes("closed") {
                    if let Some(pid) = c["parent"].as_str() {
                        ensure!(!db.chat(pid)?.yes("closed"), "親を先に開いてください")
                    }
                } else {
                    ensure!(!db.has("SELECT 1 FROM items WHERE chat=? AND state NOT IN ('done','canceled') AND personal=0", [id])?, "未完了の仕事を別の担当に移してください");
                    ensure!(
                        !db.has("SELECT 1 FROM chats WHERE parent=? AND closed=0", [id])?,
                        "先に配下の Worker を閉じてください"
                    );
                    stop_with_reason(db, &c, fx, closing)?;
                }
                db.exec(
                    "UPDATE chats SET closed=1-closed,tab_hidden=0 WHERE id=?",
                    [id],
                )?;
            }
        }
        "wake" => fx.wake.push(id.into()),
        "stop" => {
            context::stopped::withdraw(db, id)?;
            stop(db, &db.chat(id)?, fx)?
        }
        "message.retry" => {
            let c = db.chat(id)?;
            db.ready(&c)?;
            let m = db.one(
                "SELECT * FROM messages WHERE id=? AND chat=? AND delivery='failed'",
                params![p["id"], id],
            )?;
            if !active(db, &c, m.n("root"))? {
                ensure!(
                    matches!(m.s("role"), "owner" | "automation"),
                    "停止した依頼は新しいメッセージで送ってください"
                );
                if let Some(room) = c["room"].as_str() {
                    ensure!(
                        db.has(
                            "SELECT 1 FROM rooms WHERE id=? AND archived=0 AND stopped<?",
                            params![room, m["root"]]
                        )?,
                        "停止済みの部屋の依頼です"
                    );
                }
                // A retry keeps its original receipt keys. Do not lower the stop watermark.
                db.exec(
                    "UPDATE messages SET purpose='retry' WHERE id=? AND purpose=''",
                    [m.n("id")],
                )?;
            }
            workers::retry_launch(db, &c, &m)?;
            context::stopped::forget(db, m.n("id"))?;
            db.exec("DELETE FROM continuations WHERE chat=?", [id])?;
            ensure!(db.exec("UPDATE messages SET delivery='queued',manual_stop=0,error='',finished=NULL,outcome='' WHERE id=? AND chat=? AND delivery='failed'", params![p["id"], id])? == 1, "再送できません");
            fx.wake.push(id.into());
        }
        _ => bail!("操作を確認してください {op}"),
    }
    Ok(json!({}))
}
// Bind every delivery to its immediate request and to the owner's root message.
pub(crate) fn active(db: &Store, c: &V, root: i64) -> Result<bool> {
    Ok(!c.yes("closed")
        && c.n("stopped") < root
        && (!c["room"].is_string()
            || db.has(
                "SELECT 1 FROM rooms WHERE id=? AND archived=0 AND stopped<?",
                params![c["room"], root],
            )?))
}
pub fn handoff(db: &Store, c: &V, m: &V, op: &V, fx: &mut Effects) -> Result<V> {
    let target = op
        .field("target", 200)?
        .trim_start_matches("bot:")
        .trim_start_matches('@');
    let choices = destinations(db, c)?;
    let dest = if let Some(d) = choices.iter().find(|d| d["id"] == target) {
        d
    } else {
        let mut matching = choices.iter().filter(|d| {
            if d["kind"] == "worker" {
                d["title"] == target
            } else {
                d["bot"] == target || d.s("name").eq_ignore_ascii_case(target)
            }
        });
        let d = matching.next().context("宛先が範囲外または停止中です")?;
        ensure!(
            matching.next().is_none(),
            "複数候補があります。会話 ID を指定してください"
        );
        d
    };
    let target = db.chat(dest.s("id"))?;
    if m["role"] != "outgoing"
        && op["purpose"] == "status"
        && c["room"].is_null()
        && target["room"].is_null()
        && matches!(c.s("kind"), "home" | "chat")
        && matches!(target.s("kind"), "home" | "chat")
    {
        db.ready(&target)?;
        ensure!(active(db, c, m.n("root"))?, "停止済みの依頼です");
        ensure!(
            ["files", "images", "attachments"]
                .iter()
                .all(|k| op[*k].is_null() || op[*k] == json!([])),
            "進捗にファイルは添付できません。仕事にコメントを追加してください"
        );
        return items::status_note(db, c, &target, &m["item"], op.field("body", 32000)?);
    }
    deliver(db, c, m, op, &target, fx)
}
pub fn deliver(db: &Store, c: &V, m: &V, op: &V, dest: &V, fx: &mut Effects) -> Result<V> {
    db.ready(dest)?;
    // A send through orchestration.send records an outgoing receipt. Its
    // sender is still the live member turn, just as for the peer tool.
    let live = if c["room"].is_string() && c["room"] == dest["room"] && m["role"] == "outgoing" {
        db.rows("SELECT * FROM messages WHERE chat=? AND delivery='running' AND operation IS NOT NULL ORDER BY id LIMIT 1",
            [c.s("id")])?.pop()
    } else {
        None
    };
    if c["room"].is_string() && m["role"] == "outgoing" && dest["room"].is_string() {
        ensure!(live.is_some(), "このグループで実行中の依頼がありません");
    }
    let m = live.as_ref().unwrap_or(m);
    let body = op.field("body", 32000)?;
    if m["role"] == "peer" && m["source"] == dest["id"] && op["purpose"] != "question" {
        answer(db, c, m, body, false, fx)?;
        return Ok(json!({"answered":m["id"]}));
    }
    let purpose = op["purpose"].as_str().unwrap_or("question");
    ensure!(
        matches!(purpose, "question" | "handoff" | "status" | "mention"),
        "依頼の種類を確認してください"
    );
    ensure!(
        purpose != "handoff" || c["kind"] != "worker",
        "仕事の引継ぎは親に依頼してください"
    );
    let root = m.n("root");
    ensure!(
        active(db, dest, root)?
            && (m["purpose"] == "retry" || active(db, &db.chat(c.s("id"))?, root)?),
        "停止済みの依頼です"
    );
    let refid = m.n("id");
    if let Some(r) = db.rows("SELECT id FROM messages WHERE reply_to=? AND chat=? AND role IN ('peer','notice') AND body=? AND purpose=?", params![refid, dest["id"], body, purpose])?.first() {
        return Ok(json!({"message":r["id"],"duplicate":true}));
    }
    let wake = purpose != "status" || dest["room"].is_string() && !op.yes("manual");
    let id = db.add(dest.s("id"), if purpose == "status" { "notice" } else { "peer" }, body, wake, &json!({"root":root,"reply_to":refid,"source":c["id"],"item":m["item"],"depth":m.n("depth")+1,"purpose":purpose}))?;
    if matches!(purpose, "question" | "handoff") {
        mail::requests::link(db, c, m, id)?;
    }
    if wake {
        group::inbox::peer(db, c, dest, id, op)?;
        fx.wake.push(dest.s("id").to_owned())
    }
    Ok(json!({"message":id,"root":root}))
}
pub fn answer(db: &Store, c: &V, m: &V, body: &str, failed: bool, fx: &mut Effects) -> Result<()> {
    if m["role"] != "peer" || m["source"].is_null() {
        return Ok(());
    }
    // A home can be replaced while the other bot is generating its reply.
    // Resolve the sender inside the write that claims the outcome.
    let current = db.one("SELECT source FROM messages WHERE id=?", [m.n("id")])?;
    let Some(sender) = current["source"].as_str() else {
        return Ok(());
    };
    let dest = db.chat(sender)?;
    let root = m.n("root");
    let live = (active(db, &dest, root)? || db.has("SELECT 1 FROM messages WHERE id=? AND chat=? AND purpose='retry' AND delivery IN ('running','sent')", params![root, dest["id"]])?) && (failed || active(db, &db.chat(c.s("id"))?, root)?);
    let outcome = if !live {
        "stopped"
    } else if failed {
        "failed"
    } else {
        "answered"
    };
    if db.exec(
        "UPDATE messages SET outcome=? WHERE id=? AND (outcome='' OR (outcome='unanswered' AND ?1='answered'))",
        params![outcome, m["id"]],
    )? == 0
        || !live
    {
        return Ok(());
    }
    if m["purpose"] == "mention" && !failed {
        return Ok(());
    }
    deliver_answer(db, c, &dest, m, body, failed, fx)
}
// A new answer from the coordinator is follow-up mail. Keep the original
// outcome, including the ID returned by a waiting ask.
pub(super) fn follow_up(db: &Store, c: &V, m: &V, body: &str, fx: &mut Effects) -> Result<()> {
    let dest = db.chat(m.s("source"))?;
    ensure!(
        active(db, &dest, m.n("root"))? && active(db, c, m.n("root"))?,
        "この会話は終了しています"
    );
    deliver_answer(db, c, &dest, m, body, false, fx)
}
fn deliver_answer(
    db: &Store,
    c: &V,
    dest: &V,
    m: &V,
    body: &str,
    failed: bool,
    fx: &mut Effects,
) -> Result<()> {
    let root = m.n("root");
    let role = if failed { "failure" } else { "answer" };
    let id = db.add(dest.s("id"), role, &cut(body, 10000), true, &json!({"root":root,"reply_to":m["id"],"source":c["id"],"item":m["item"],"depth":m.n("depth"),"purpose":"reply"}))?;
    group::inbox::peer(db, c, dest, id, &V::Null)?;
    db.exec("UPDATE messages SET mail_run=?,mail_thread=?,mail_dispatch=?,mail_subject=?,mail_type='status' WHERE id=?",params![m["mail_run"],m["mail_thread"],m["mail_dispatch"],if m["mail_subject"]=="Question"{Some("Re: Question")}else{None},id])?;
    // A sleeping leader can take siblings' replies together. Unrelated requests remain independent.
    if db.has("SELECT 1 FROM messages WHERE role='peer' AND source=? AND reply_to=? AND outcome='' AND purpose<>'mention' AND delivery IN ('running','queued','saved')", params![dest["id"], m["reply_to"]])? {
        db.exec("UPDATE messages SET delivery='held' WHERE id=?", [id])?;
    } else {
        db.exec("UPDATE messages SET delivery='queued' WHERE chat=? AND root=? AND delivery='held'", params![dest["id"], root])?;
        fx.wake.push(dest.s("id").into());
    }
    Ok(())
}
pub fn finish(db: &Store, c: &V, m: &V, reply: &str, fx: &mut Effects) -> Result<()> {
    let silent = silence::silent(reply);
    let reply = silence::text(reply);
    if !c["room"].is_null()
        && !silent
        && active(db, &db.chat(c.s("id"))?, m.n("root"))?
        && group::context::begin_handoff(db, m, reply)?
    {
        if !reply.trim().is_empty() {
            group::pages::complete(db, c, m)?;
        }
        let already: HashSet<_> = db
            .rows(
                "SELECT chat FROM messages WHERE reply_to=? AND role IN ('peer','notice','answer')",
                [m.n("id")],
            )?
            .iter()
            .map(|x| x.s("chat").to_owned())
            .collect();
        let seats = members(db, c.s("room"))?;
        let named = mentions::reach(reply, &seats, true, false, true)?;
        let mut reservations = vec![];
        for (target, offset) in named.targets.into_iter().zip(named.offsets) {
            if target == c["id"]
                || (target == m["source"] && m["role"] == "peer" && m["purpose"] != "mention")
                || already.contains(&target)
                || seats.iter().any(|s| s["id"] == target && s.yes("paused"))
            {
                continue;
            }
            let dest = db.chat(&target)?;
            if !active(db, &dest, m.n("root"))? {
                continue;
            }
            let (lines, text) = group::context::mention(db, m, &dest, reply, offset)?;
            reservations.push((dest, lines, text));
        }
        let mut handed = vec![];
        for (dest, lines, text) in reservations {
            let target = dest.s("id");
            let id=db.add(target,"peer",&text,true,&json!({"group":true,"root":m["root"],"reply_to":m["id"],"source":c["id"],"item":m["item"],"depth":m.n("depth")+1,"purpose":"mention"}))?;
            group::context::reserve(db, id, &lines)?;
            group::quotes::reserve(db, id, Some(reply))?;
            fx.wake.push(target.to_owned());
            handed.push(dest["bot"].clone());
        }
        db.exec(
            "UPDATE room_turns SET handed_off=? WHERE message=?",
            params![handed, m["id"]],
        )?;
    }
    mail::requests::after_turn(db, c, m, reply, silent, fx)
}
