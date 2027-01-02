mod history;
pub(crate) mod home_recovery;
pub(crate) use history::{branch_context, side_source, side_status};
pub(crate) use history::verify_fork_run;
pub(crate) mod write_answers;
use super::*;
use std::collections::HashSet;
pub fn members(db: &Store, room: &str) -> Result<Vec<V>> {
    db.rows("SELECT c.*,b.name,b.paused,b.archived FROM chats c JOIN bots b ON b.id=c.bot WHERE c.room=? AND c.closed=0 AND b.archived=0 ORDER BY c.seat,c.rowid", [room])
}

fn assert_current_seat(db: &Store, chat: &V) -> Result<()> {
    if let Some(room) = chat["room"].as_str() {
        ensure!(chat.s("kind") == "group" && !chat.yes("closed") && active_group_room(db, room)?,
            "このボットはグループの現在のメンバーではありません");
    }
    Ok(())
}

pub(crate) fn resume_target(db:&Store,p:&V)->Result<()> {
    verify_origin(db,p)?;
    let c=db.chat(p.field("chat",128)?)?;
    let room=p.field("room",128)?;
    let m=db.one("SELECT * FROM messages WHERE chat=? AND id=? AND operation IS NOT NULL
        AND delivery IN ('queued','running') AND manual_stop=0",params![c["id"],p["message"]])?;
    ensure!(db.features()?.bots && p["expectedEnvironment"].is_string() && p["expectedRoot"].is_string()
        && c["room"]==room && c["kind"]=="group" && !c.yes("closed") && c["bot"]==p["bot"]
        && p["revision"].is_number() && db.has("SELECT 1 FROM rooms WHERE id=? AND revision=?",params![room,p["revision"]])?
        && group::inbox::active(db,&c,&m)?, "再開する依頼が変わりました。開き直してください");
    db.ready(&c)
}

pub(super) fn active_group_room(db: &Store, room: &str) -> Result<bool> {
    db.has("SELECT 1 FROM rooms r JOIN rooms g ON g.id=coalesce(r.main,r.id)
        WHERE r.id=? AND r.archived=0 AND g.archived=0", [room])
}
pub fn destinations(db: &Store, c: &V) -> Result<Vec<V>> {
    if let Some(room) = c["room"].as_str() {
        return Ok(members(db, room)?
            .into_iter()
            .filter(|m| m["id"] != c["id"] && !m.yes("paused"))
            .collect());
    }
    let parent = c["parent"].as_str().unwrap_or(c.s("id"));
    db.rows(
        "SELECT c.id,c.title,c.kind,b.name,c.bot FROM chats c JOIN bots b ON b.id=c.bot WHERE c.closed=0 AND b.archived=0 AND b.paused=0 AND c.id<>?1 AND (c.parent=?2 OR c.id=?2 OR (?3=0 AND c.kind='home' AND c.bot<>?4))",
        params![c["id"], parent, c["kind"] == "worker", c["bot"]],
    )
}
fn post(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    verify_origin(db, p)?;
    let mut normalized=p.clone();
    normalized["body"]=json!(p.s("body").trim());
    let p=&normalized;
    let original_attachments = p["attachments"].as_array();
    let rid = p.s("room");
    ensure!(active_group_room(db, rid)?, "グループがありません");
    let room = db.one("SELECT * FROM rooms WHERE id=? AND archived=0", [rid])?;
    if let Some(group) = p["groupId"].as_str() {
        ensure!(room["main"].as_str().unwrap_or(rid) == group &&
            room["main"].is_string() == p["threadId"].is_string() &&
            p["threadId"].as_str().is_none_or(|thread| thread == rid), "別のグループの会話です");
    }
    if let Some(key)=p["nonce"].as_str() && let Some(prev)=db.rows("SELECT m.id,m.sequence,m.body,m.attachments,c.room FROM messages m JOIN chats c ON c.id=m.chat WHERE m.nonce=? AND m.role='owner'",[key])?.first(){
        let count=serde_json::from_str::<Vec<String>>(prev.s("attachments"))?.len();
        ensure!(prev["room"]==p["room"]&&prev.s("body")==p.s("body")&&count==p["attachments"].as_array().map_or(0,Vec::len),"この送信番号は別の投稿に使用済みです");
        if let Some(q)=p.get("answerQuestion").filter(|q|!q.is_null()) {
            ensure!(db.has("SELECT 1 FROM room_questions WHERE answered=? AND chat=? AND prompt=?",
                params![prev["id"],q["sessionId"],q["promptKey"]])?,"別の質問で使用された投稿番号です");
        }
        return group::record::replay_post(db, rid, prev.n("id"), p["steer"] != false);
    }
    ensure!(
        p["revision"].is_null() || room["revision"] == p["revision"],
        "参加者が変わりました。グループを開き直してください"
    );
    ensure!(db.features()?.bots, "この実行先の Bots はオフです");
    let mut seats = members(db, rid)?;
    ensure!(!seats.is_empty(), "メンバーがいません");
    files::group_upload::materialize(db,p)?;
    let data = files::preserve_group(db, p)?;
    let p = &data;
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
    let count=p["attachments"].as_array().map_or(0,Vec::len);
    let masked=mentions::strip_markers(body,count);
    let audience = mentions::reach(&masked, &seats, false, has_images,
        !dest.is_empty() || room["mode"] != "mention")?;
    let compact = audience.compact;
    if compact.is_none() && !has_images && let Some(token)=body.strip_prefix('/').and_then(|s|s.split(char::is_whitespace).next()) {
        ensure!(token.contains('/'),"このコマンドは各ボットのネイティブセッションで実行してください");
    }
    if dest.is_empty() { dest = audience.targets.clone(); }
    group::questions::check(db,p,&dest,&audience.targets,compact.is_some())?;
    if dest.is_empty() {
        for s in &seats {
            if room["mode"] == "all" || room["mode"] == s["bot"] {
                dest.push(s.s("id").to_owned())
            }
        }
    }
    ensure!(!dest.is_empty() || room["mode"]=="mention",
        "既定の担当がグループにいません。返信先を選び直してください");
    let selected: Vec<V> = remote
        .into_iter()
        .filter(|m| dest.contains(&peer::roster::address(m)))
        .collect();
    dest.retain(|id| !id.starts_with("remote:"));
    let reserve = |id| {
        group::record::attachments(db, rid, id, p)?;
        group::questions::record(db,p,id)?;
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
            "SELECT last+1 AS n FROM room_last_sequence WHERE room=?",
            [rid],
        )?
        .n("n");
    let mut warnings = vec![];
    if room.yes("untitled") && compact.is_none() {
        let images = p["attachments"].as_array().map_or(0, Vec::len);
        let image_name = original_attachments.into_iter().flatten()
            .filter_map(V::as_str).map(Path::new).find(|path| files::is_image_attachment(path))
            .and_then(Path::file_name).and_then(|name| name.to_str());
        let attachment_lines = original_attachments.into_iter().flatten().filter_map(V::as_str)
            .map(|path| format!("添付ファイル  {path}")).collect::<Vec<_>>().join("\n");
        let summary = body.strip_suffix(&attachment_lines)
            .filter(|prefix| prefix.is_empty() || prefix.ends_with('\n')).unwrap_or(body);
        let title = first_thread_title(summary, images, image_name);
        if !title.is_empty() {
            db.exec("UPDATE rooms SET name=?,untitled=0 WHERE id=?", params![title, rid])?;
            warnings = sync_group_chat_names(db, room["main"].as_str().unwrap_or(rid))?;
        }
    }
    if dest.is_empty() {
        let c = seats.first().context("メンバーがいません")?;
        let id=db.add(c.s("id"),"owner",body,false,&json!({"nonce":p["nonce"],"attachments":p["attachments"],"group":true,"purpose":if selected.is_empty(){"note"}else{"remote"}}))?;
        db.exec("UPDATE messages SET sequence=? WHERE id=?", [sequence, id])?;
        reserve(id)?;
        return Ok(with_group_warnings(group::posted(db, id)?, warnings));
    }
    let mut id = 0;
    for cid in dest {
        let c = db.chat(&cid)?;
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
        if seats.iter().any(|seat| seat["id"]==cid && seat.yes("paused")) {
            db.exec("UPDATE messages SET delivery='failed',error='groupBotUnavailable: ボットは休止中です',
                finished=? WHERE id=?",params![now(),member_message])?;
        } else {
            fx.wake.push(cid);
        }
    }
    db.exec("UPDATE messages SET sequence=? WHERE id=?", [sequence, id])?;
    reserve(id)?;
    Ok(with_group_warnings(group::posted(db, id)?, warnings))
}

pub(super) fn with_group_warnings(mut result: V, warnings: Vec<String>) -> V {
    if !warnings.is_empty() {
        result["warnings"] = json!(warnings);
    }
    result
}

pub(super) fn sync_group_chat_names(db: &Store, group: &str) -> Result<Vec<String>> {
    let seats = db.rows(
        "SELECT c.id,c.title AS current,b.name AS bot,CASE WHEN r.untitled=1 THEN g.name ELSE r.name END AS title
         FROM rooms g JOIN rooms r ON r.id=g.id OR r.main=g.id
         JOIN chats c ON c.room=r.id JOIN bots b ON b.id=c.bot
         WHERE g.id=?1 AND g.archived=0 AND r.archived=0 AND c.closed=0 AND b.archived=0
           AND c.kind='group'
         ORDER BY (r.id<>g.id), r.created, c.seat", [group],
    )?;
    let mut warnings = vec![];
    for seat in seats {
        let Some(title) = member_chat_name(seat.s("title")) else { continue };
        if title == seat.s("current") { continue; }
        if let Err(error) = db.exec("UPDATE chats SET title=? WHERE id=? AND closed=0", params![title,seat["id"]]) {
            if db.conn.is_autocommit() {
                return Err(error).context("グループの保存が取り消されました");
            }
            warnings.push(format!("{} のチャット名を更新できませんでした。{error}", seat.s("bot")));
        }
    }
    Ok(warnings)
}
fn stop_receipt(db: &Store, c: &V, fx: &mut Effects) -> Result<V> {
    let id = c.s("id");
    let active = db.has(
        "SELECT 1 FROM messages WHERE chat=? AND delivery IN ('queued','running','held')",
        [id],
    )?;
    let returned = db.rows("SELECT id,operation AS operationId,body,attachments FROM messages
        WHERE chat=? AND role IN ('owner','copy') AND delivery='queued' AND compact IS NULL ORDER BY id",[id])?;
    let withdrawn = db.rows("SELECT id,operation AS operationId FROM messages WHERE chat=?
        AND delivery='queued' AND compact IS NOT NULL ORDER BY id",[id])?;
    stop(db, c, fx)?;
    let row=db.one("SELECT stopped,coalesce((SELECT max(id) FROM messages WHERE chat=?1),0) AS seq FROM chats WHERE id=?1",[id])?;
    Ok(
        json!({"sessionId":id,"stopped":true,"ok":true,"replayed":false,"fence":row["stopped"],
             "cursor":{"epoch":id,"sequence":row["seq"]},"value":{"cancelled":active,"returned":returned,"withdrawn":withdrawn}}),
    )
}
// Revoke the current terminal generation inside the pause transaction. The
// deferred hc stop checks this snapshot's chat and run labels, even if Resume
// has since started a replacement. Keep the stop fence and waiting mail intact.
pub(crate) fn stop_paused_bot(db: &Store, bot: &str, fx: &mut Effects) -> Result<()> {
    for chat in db.rows(
        "SELECT * FROM chats c WHERE bot=? AND closed=0 AND kind IN ('home','chat','group')
         AND (token IS NOT NULL OR EXISTS(
             SELECT 1 FROM messages WHERE chat=c.id AND delivery='running'))",
        [bot],
    )? {
        let id = chat.s("id");
        db.exec(
            "UPDATE chats SET token=NULL,pid=NULL,address=NULL WHERE id=? AND token IS ?",
            params![id,chat["token"]],
        )?;
        if chat["token"].is_string() {
            fx.stop.push(chat.clone());
        }
        turns::late::goal_fence(db, &chat)?;
        // A steer already written to the provider cannot safely be replayed.
        if chat["kind"] != "group" {
            db.exec(
                "UPDATE messages SET delivery='failed',steer=0,finished=?,
                 error='受領を確認できません。実行結果を確認してください。'
                 WHERE chat=? AND role='owner' AND delivery='queued' AND steer=2",
                params![now(),id],
            )?;
        }
        for msg in db.rows("SELECT * FROM messages WHERE chat=? AND delivery='running'", [id])? {
            let mid = msg.n("id");
            db.exec("UPDATE messages SET manual_stop=1 WHERE id=?", [mid])?;
            if msg["purpose"] == "look" && look::defer(db, mid)? {
                continue;
            }
            db.exec("UPDATE queue_live_turns SET state=CASE state WHEN 'pending' THEN 'unknown' ELSE 'ended' END
                WHERE message=? AND state IN ('pending','ready')", [mid])?;
            turns::fail_delivery(db, &chat, &msg, "running", "一時停止しました", fx)?;
        }
    }
    Ok(())
}

pub fn stop(db: &Store, c: &V, fx: &mut Effects) -> Result<()> {
    if c["kind"]=="worker" {
        ensure!(!dock::closing::pending(db,c.s("id"))?,"停止または解放を再確認してください");
    }
    stop_with_reason(db, c, fx, false, false, false)
}
#[cfg(test)]
pub(super) fn pause(db:&Store,c:&V,fx:&mut Effects)->Result<()> {
    if c["kind"]=="worker" {
        ensure!(!dock::closing::pending(db,c.s("id"))?,"停止または解放を再確認してください");
    }
    stop_with_reason(db,c,fx,false,false,true)?;
    // Only the read handoffs pending at this precise pause may still be
    // answered when the owner resumes. Never lower the chat stop fence.
    db.exec("UPDATE mail_requests SET paused_through=(SELECT stopped FROM chats WHERE id=?1)
        WHERE target=?1 AND outcome='' AND message IN (SELECT id FROM messages
          WHERE chat=?1 AND role='peer' AND purpose='handoff' AND consumed=1 AND delivery IN ('sent','saved'))",
          params![c["id"]])?;
    Ok(())
}
pub(super) fn finish_close(db: &Store, c: &V, fx: &mut Effects) -> Result<()> {
    stop_with_reason(db, c, fx, false, true, true)
}
fn stop_with_reason(db: &Store, c: &V, fx: &mut Effects, closing: bool, verified: bool, preserve_handoff: bool) -> Result<()> {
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
    if !verified {
        fx.stop.push(c.clone());
    }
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
    turns::words::settle(db, Some(id), None)?;
    if c["kind"] == "worker" {
        mail::delivery::hand_back(db, id, false, fx)?;
    }
    let pending = db.rows(
        "SELECT * FROM messages WHERE chat=? AND (delivery IN ('queued','running','held') OR
         (? AND delivery='saved' AND role='peer' AND outcome='' AND consumed=0) OR
         (? AND delivery IN ('saved','sent') AND role='peer' AND outcome='' AND purpose='handoff'
          AND id IN (SELECT message FROM mail_requests WHERE outcome='')))",
        params![id, closing, !preserve_handoff],
    )?;
    // A look is provisional until its first prompt. Settle it before the blanket stop
    // so a late provider result cannot count a second failure or replace the outcome.
    for m in pending.iter().filter(|m| m["purpose"] == "look") {
        let mid = m.n("id");
        db.exec("UPDATE messages SET manual_stop=1 WHERE id=?", [mid])?;
        if !look::defer(db, mid)? {
            turns::fail_delivery(db, c, m, m.s("delivery"), "停止しました", fx)?;
        }
    }
    // hand_over has already moved the Home queue. A scheduled prompt bound
    // to this exact session stays queued when its Home becomes a normal chat.
    let swapped = verified && c["kind"]=="home" && db.chat(id)?["kind"]=="chat";
    db.exec("UPDATE messages SET delivery='failed',manual_stop=1,finished=?,error='停止しました。再送前に作業結果を確認してください。'
        WHERE chat=? AND delivery IN ('queued','running','held') AND NOT (? AND role='automation'
        AND delivery IN ('queued','held') AND EXISTS(SELECT 1 FROM executions e WHERE e.message=messages.id
        AND e.chat=messages.chat AND json_extract(json_extract(e.spec,'$.definition'),'$.bot.chat.sessionId')=messages.chat))",
        params![now(), id, swapped])?;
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
            if preserve_handoff && m["purpose"]=="handoff" && db.has("SELECT 1 FROM mail_requests WHERE message=? AND outcome=''",params![m["id"]])?{
                db.exec("UPDATE messages SET delivery='saved' WHERE id=?",params![m["id"]])?;
                continue;
            }
            answer(db, c, &m, reason, true, fx)?;
        }
    }
    Ok(())
}
pub(super) fn verify_origin(db: &Store, p: &V) -> Result<()> {
    if !p["expectedEnvironment"].is_null() {
        ensure!(p["expectedEnvironment"] == servers::identity(db)?, "接続先が変更されました。もう一度開いてください");
    }
    if !p["expectedRoot"].is_null() {
        ensure!(p["expectedRoot"].as_str().is_some_and(|path| Path::new(path) == db.root),
            "保存先が変更されました。もう一度開いてください");
    }
    Ok(())
}

pub(super) fn reply_target(db: &Store, p: &V) -> Result<V> {
    verify_origin(db, p)?;
    let chat = db.chat(p.s("chat"))?;
    let found = db.has(
        "SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat
         WHERE m.id=? AND (c.id=? OR c.room=?)
           AND m.role NOT IN ('copy','outgoing') AND m.purpose!='offer-answer'",
        params![p["id"], chat["id"], chat["room"]],
    )?;
    Ok(json!({"available":found}))
}

pub(super) fn group_input(db: &Store, op: &str, p: &V) -> Result<()> {
    verify_origin(db, p)?;
    ensure!(db.features()?.bots, "この実行先の Bots はオフです");
    if op == "room.create" {
        ensure!(p["room"].is_null() && p["groupId"].is_null() && p["threadId"].is_null(),
            "新規作成では既存グループを指定できません");
    } else if op == "room.update" {
        ensure!(p["threadId"].is_null() && db.has(
            "SELECT 1 FROM rooms WHERE id=? AND archived=0 AND main IS NULL", [p.s("room")],
        )?, "グループ本体を指定してください");
    }
    let name = group_name(p.s("name"));
    let valid_name = !name.is_empty() && name.encode_utf16().count() <= 64 && !name.contains(char::is_control);
    let unchanged_legacy = !valid_name && op == "room.update" && db.has(
        "SELECT 1 FROM rooms WHERE id=? AND name=?", params![p["room"], name],
    )?;
    ensure!(valid_name || unchanged_legacy, "グループ名は制御文字を除いて1〜64文字で入力してください");
    let members = p["members"].as_array().context("メンバーを確認してください")?;
    ensure!((1..=32).contains(&members.len()), "同じ実行先のボットを1〜32体選んでください");
    let mut found = std::collections::HashSet::new();
    for member in members {
        let id = member.as_str().filter(|id| !id.is_empty()).context("担当を確認してください")?;
        ensure!(found.insert(id), "同じ担当を2回選べません");
        ensure!(!id.starts_with("project:") && db.has("SELECT 1 FROM bots WHERE id=? AND archived=0",[id])?,
            "実行先のボットを確認してください");
        if op != "room.create" {db.bot(id)?;}
    }
    if !p["remoteBots"].is_null() {
        ensure!(p["remoteBots"].as_array().is_some_and(|rows| rows.len() <= 31),
            "ほかの実行先のメンバーは31体までです");
    }
    if op == "room.update" {
        ensure!(p["revision"].is_null() || p["revision"].as_i64().is_some_and(|r| r > 0),
            "グループの版を確認してください");
    }
    Ok(())
}

fn js_space(c: char) -> bool {
    // ECMAScript trim excludes NEL and includes the byte order mark.
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

fn group_name(input: &str) -> &str {
    input.trim_matches(js_space)
}

fn member_chat_name(input: &str) -> Option<String> {
    static UNRENDERABLE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[\s\p{Cc}[\p{Cf}--[\x{200C}\x{200D}]]]+").unwrap()
    });
    let collapsed = UNRENDERABLE.replace_all(input, " ");
    let title = collapsed.trim_matches(' ');
    let blank = [' ', '\u{200c}', '\u{200d}'];
    if title.trim_matches(blank).is_empty() {
        return None;
    }
    let short = group::pages::head(title, 200);
    let name = if short.len() == title.len() { short } else { short.trim_end_matches(blank) };
    (!name.is_empty()).then(|| name.to_owned())
}

fn thread_line(input: &str) -> String {
    input.split(js_space).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

pub(super) fn thread_name(input: &str) -> Result<String> {
    let name = thread_line(group::pages::head(input, 320));
    let name = group::pages::head(&name, 80).trim_end_matches(js_space);
    ensure!(!name.is_empty() && !name.contains('\0'), "スレッドに名前を付けてください");
    Ok(name.to_owned())
}

fn first_thread_title(body: &str, images: usize, image_name: Option<&str>) -> String {
    // The desktop supplies images separately, but compatible clients can include
    // their numbered prompt markers. Keep ordinary text and literal code spans.
    use regex::{Captures, Regex};
    use std::sync::LazyLock;
    static MARKERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(
        r"(?s)`[^`]*`|\[Image #([0-9]+)\]"
    ).unwrap());
    let title = if images > 0 {
        let stripped = MARKERS.replace_all(body, |capture: &Captures<'_>| {
            match capture.get(1).and_then(|number| number.as_str().parse::<usize>().ok()) {
                Some(number) if (1..=images).contains(&number) => String::new(),
                _ => capture[0].to_owned(),
            }
        });
        thread_line(&stripped)
    } else {
        thread_line(body)
    };
    let title = if !title.is_empty() {
        title
    } else if images == 1 {
        image_name.unwrap_or("画像").to_owned()
    } else if images > 1 {
        format!("{images} images")
    } else {
        String::new()
    };
    group::pages::head(&title, 80).to_owned()
}

fn edit_room(db: &Store, op: &str, p: &V, fx: &mut Effects,
    child: Option<(&str, &str, bool, i64)>,
) -> Result<V> {
    if op != "room.thread" && child.is_none() {
        group_input(db, op, p)?;
    }
    if op=="room.create" {
        let ids=p["members"].as_array().context("メンバーを確認してください")?;
        return group::members::prepare(db,ids,|prepared| {
            publish_room(db,op,p,fx,child,prepared)
        });
    }
    publish_room(db,op,p,fx,child,&[])
}

fn publish_room(db: &Store, op: &str, p: &V, fx: &mut Effects,
    child: Option<(&str, &str, bool, i64)>, prepared:&[group::members::Session],
) -> Result<V> {
    let is_new = matches!(op, "room.create" | "room.thread");
    let id = if op == "room.thread" {
        format!("bot-group-thread-{}", uid())
    } else if is_new {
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
        verify_origin(db, p)?;
        ensure!(db.features()?.bots, "この実行先の Bots はオフです");
        ensure!(active_group_room(db, p.s("room"))?, "グループがありません");
        let r = db.one(
            "SELECT coalesce(main,id) AS id FROM rooms WHERE id=? AND (?2 IS NULL OR (id=?2 AND main IS NULL))",
            params![p.s("room"),p["groupId"]],
        )?;
        ensure!(p["revision"].is_null() || db.one("SELECT revision FROM rooms WHERE id=?",[r.s("id")])?["revision"] == p["revision"],
            "参加者が変わりました。グループを開き直してください");
        let current: Vec<_> = members(db, r.s("id"))?.iter().map(|m| m.s("bot").to_owned()).collect();
        ensure!(p["remoteBots"].is_null() && (ids.is_empty() || ids == current),
            "スレッドはグループ本体のメンバーを使います");
        ids = current;
        Some(r.s("id").to_owned())
    } else {
        None
    };
    let name = group_name(p.s("name"));
    if op == "room.thread" || child.is_some() {
        text(name, 320)?;
    }
    let group_defaults = main.as_deref().map(|id| {
        db.one("SELECT folder,mode FROM rooms WHERE id=?", [id])
    }).transpose()?;
    let folder = group_defaults.as_ref().map(|group| group.s("folder")).or(p["folder"].as_str());
    if let Some(folder) = folder.filter(|name| !name.is_empty()) {
        db.exec("INSERT OR IGNORE INTO folders(name) VALUES(?)", [folder])?;
    }
    ensure!((1..=32).contains(&ids.len()), "1〜32人を選んでください");
    let previous = (!is_new && child.is_none()).then(|| db.one(
        "SELECT mode,revision FROM rooms WHERE id=? AND archived=0", [&id])).transpose()?;
    if let Some(old) = &previous {
        ensure!(p["revision"].is_null() || p["revision"] == old["revision"],
            "groupChanged: グループが変更されました。開き直してください");
    }
    let mode = group_defaults.as_ref().map(|group| group.s("mode")).or(p["mode"].as_str())
        .filter(|s| !s.is_empty()).or_else(|| previous.as_ref().map(|old| {
            let prior = old.s("mode");
            if prior == "all" || ids.iter().any(|id| id == prior) { prior } else { "mention" }
        })).unwrap_or(&ids[0]);
    ensure!(
        matches!(mode, "all" | "mention") || ids.iter().any(|id| id == mode),
        "groupReplierGone: 既定の担当を確認してください"
    );
    let new_home = if op=="room.create" {Some(db.reserve_group_home(name)?)} else {None};
    if is_new {
        db.exec(
            "INSERT INTO rooms(id,name,created,folder,mode,main) VALUES(?,?,?,?,?,?)",
            params![id, name, now(), folder.unwrap_or_default(), mode, main],
        )?;
    } else {
        ensure!(
            db.exec(
                "UPDATE rooms SET name=?1,mode=?2,folder=coalesce(?3,folder),revision=coalesce(?6,revision+1) WHERE id=?4 AND archived=0 AND (?5 IS NULL OR revision=?5)",
                params![name, mode, folder, id,p["revision"], child.map(|(_,_,_,revision)| revision)]
            )? == 1,
            "部屋がありません"
        );
    }
    if let Some(parent) = &main {
        db.exec("UPDATE rooms SET revision=(SELECT revision FROM rooms WHERE id=?),untitled=? WHERE id=?",params![parent,p.yes("autoTitle"),id])?;
    }
    let inherited = main.as_deref().or(child.map(|(id, _, _, _)| id));
    peer::roster::edit(db, &id, &ids, p, inherited)?;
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
            group::record::freeze(db, c.s("id"))?;
            stop(db, &c, fx)?;
            db.exec("UPDATE chats SET closed=1 WHERE id=?", [c.s("id")])?;
        }
    }
    let chat_name = if p.yes("autoTitle") {
        main.as_deref().map(|parent| db.one("SELECT name FROM rooms WHERE id=?", [parent]))
            .transpose()?.map(|row| row.s("name").to_owned())
    } else {
        child.and_then(|(_, parent_name, untitled, _)| untitled.then(|| parent_name.to_owned()))
    };
    let chat_name = member_chat_name(chat_name.as_deref().unwrap_or(name));
    for (idx, bid) in ids.iter().enumerate() {
        let session = prepared.get(idx);
        let bot = if let Some(seat) = session {
            ensure!(seat.bot["id"]==*bid,"グループの順序が変わりました");
            seat.bot.clone()
        } else {
            db.bot(bid)?
        };
        ensure!(!bot.yes("archived"), "取り除いた担当です");
        if db.exec(
            "UPDATE chats SET seat=? WHERE room=? AND bot=? AND closed=0",
            params![idx, id, bid],
        )? == 0
        {
            let title = chat_name.as_deref().unwrap_or("グループ会話");
            let c = if let Some(seat)=session {
                db.insert_chat(seat.id.clone(), &bot, title, "group", &json!({"room":id}))?
            } else {
                db.new_chat(&bot,title,"group",&json!({"room":id}))?
            };
            db.exec("UPDATE chats SET seat=? WHERE id=?", params![idx, c])?;
            store::home_permissions::select(db,&bot,&db.chat(&c)?,false)?;
            let effective=provider::settings(&db.chat(&c)?,&bot,&V::Null);
            if let Some(seat)=session {
                ensure!(effective["permission"]==seat.permission,"グループの権限が変わりました");
            }
            db.exec("INSERT INTO room_seat_modes(chat,agent,permission) VALUES(?,?,?)",
                params![c,bot["agent"],effective["permission"]])?;
        }
    }
    if is_new {
        // Members run from their own homes. A room has a separate hidden
        // workspace shared by the main thread and each side thread.
        let home = if let Some(parent) = &main {
            db.one("SELECT home FROM rooms WHERE id=?", [parent])?["home"].clone()
        } else {
            json!(new_home.context("グループのホームがありません")?)
        };
        db.exec("UPDATE rooms SET home=?,home_agent=CASE WHEN main IS NULL THEN
            (SELECT agent FROM bots WHERE id=?) ELSE (SELECT home_agent FROM rooms parent WHERE parent.id=rooms.main) END
            WHERE id=?", params![home, ids[0], id])?;
    }
    let seats = members(db, &id)?;
    if !is_new && child.is_none() {
        let group_revision = db.one("SELECT revision FROM rooms WHERE id=?", [&id])?.n("revision");
        for child in db.rows(
            "SELECT id,name,untitled FROM rooms WHERE main=? AND archived=0",
            [&id],
        )? {
            edit_room(
                db,
                "room.update",
                &json!({"room":child["id"],"name":child["name"],"members":p["members"],"remoteBots":p["remoteBots"],"mode":mode,"folder":folder}),
                fx,
                Some((&id, name, child.yes("untitled"), group_revision)),
            )?;
        }
    }
    let mut result = json!({"room":id,"chat":seats[0]["id"],"group":group::profile(db,main.as_deref().unwrap_or(&id))?});
    let mut warnings = vec![];
    if is_new && p.yes("openTab") {
        match chats::offer_open(db, seats[0].s("id")) {
            Ok(open) => { result["open"] = open; }
            Err(error) => warnings.push(format!("グループは保存しましたが、タブを開けませんでした。{error:#}")),
        }
    }
    if main.is_some() {
        result["threadId"] = json!(id);
    }
    if child.is_none() {
        warnings.extend(sync_group_chat_names(db, main.as_deref().unwrap_or(&id))?);
    }
    Ok(with_group_warnings(result, warnings))
}
pub fn change(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    let id = p.s("chat");
    match op {
        "chat.queue" => return queue::change(db, p, fx),
        "chat.setInteractionMode" => return store::interaction::set(db,p),
        "chat.configure" | "chat.stageAgent" => return chats::configure(db, p, op=="chat.stageAgent"),
        "chat.tab" => {
            if p.yes("ifPresent") && p.yes("visible") &&
                !db.has("SELECT 1 FROM chats WHERE id=? AND bot=? AND kind='chat' AND closed=0",params![id,p["bot"]])? {
                return Ok(json!({"missing":true}));
            }
            let c = db.chat(id)?;
            ensure!(p["bot"].is_null() || p["bot"] == c["bot"], "別の担当の会話です");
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
            db.exec("DELETE FROM settings WHERE name='chat.background/'||?", [id])?;
            return Ok(json!({"chat":id,"tab":visible}));
        }
        "room.create" | "room.update" | "room.thread" => return edit_room(db, op, p, fx, None),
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
        "room.delete" => {
            verify_origin(db, p)?;
            let room = p.field("room", 128)?;
            ensure!(active_group_room(db, room)?, "グループがありません");
            ensure!(!db.has("SELECT 1 FROM items i JOIN chats c ON c.id=i.chat JOIN rooms r ON r.id=c.room
                WHERE (r.id=?1 OR r.main=?1) AND r.archived=0 AND i.state NOT IN ('done','canceled')", [room])?,
                "未完了の仕事があります");
            for entry in db.rows("SELECT id FROM rooms WHERE (id=?1 OR main=?1) AND archived=0", [room])? {
                let id = entry.s("id");
                peer::stop(db, id, "")?;
                for chat in members(db, id)? { stop_receipt(db, &chat, fx)?; }
                db.exec("UPDATE chats SET closed=1 WHERE room=?", [id])?;
                db.exec("UPDATE rooms SET archived=1,name=name||' · '||substr(id,1,6),
                    stopped=(SELECT coalesce(max(m.id),0) FROM messages m JOIN chats c ON c.id=m.chat WHERE c.room=?1) WHERE id=?1", [id])?;
            }
        }
        "room.stop" => {
            verify_origin(db,p)?;
            let room = p.field("room", 128)?;
            ensure!(
                active_group_room(db, room)?,
                "グループがありません"
            );
            let state = db.one("SELECT revision,main FROM rooms WHERE id=?", [room])?;
            ensure!(p["revision"].is_null() || p["revision"] == state["revision"], "グループが変更されました");
            if let Some(chat) = p["sessionId"].as_str() {
                ensure!(db.has("SELECT 1 FROM chats WHERE room=? AND bot=? AND id=? AND closed=0",
                    params![room,p["bot"],chat])?, "停止する席が変わりました");
            }
            if p.s("bot").starts_with("remote:") {
                ensure!(db.has("SELECT 1 FROM peer_seats WHERE room=? AND address=?",params![room,p["bot"]])?,
                    "停止するメンバーがいません");
            }
            db.exec("UPDATE rooms SET revision=revision+1 WHERE coalesce(main,id)=(SELECT coalesce(main,id) FROM rooms WHERE id=?)",[room])?;
            db.exec("UPDATE chats SET stopped_through=(SELECT coalesce(max(sequence),0) FROM room_order WHERE room=?1) WHERE room=?1 AND closed=0 AND (?2 IS NULL OR bot=?2)",params![room,p["bot"]])?;
            peer::stop_recent(db, room, p.s("bot"))?;
            if p["bot"].is_string() {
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
            return Ok(json!({"results":results}));
        }
        "room.post" => return post(db, p, fx),
        "order" if p["sidebarOrder"].is_number() => {
            let pos = p["sidebarOrder"]
                .as_i64()
                .context("整数の並び順を指定してください")?;
            let id = p.field("room", 128)?;
            ensure!(db.has("SELECT 1 FROM rooms WHERE id=? AND archived=0", [id])?, "グループがありません");
            sidebar::set_rank(db, "room", id, pos)?;
            sidebar::update_loose_ranks(db)?;
        }
        "order" => {
            sidebar::verify_origin(db, p)?;
            let kind = if p["kind"] == "room" { "room" } else { "bot" };
            let table = if kind == "room" { "rooms" } else { "bots" };
            for (index, value) in p["ids"].as_array().context("並び順")?.iter().enumerate() {
                let id = value.as_str().context("並べ替える対象を確認してください")?;
                let Some(row) = db.rows(
                    &format!("SELECT position FROM {table} WHERE id=? AND archived=0"),
                    [id],
                )?.pop() else {
                    ensure!(p["expectedRanks"].is_null(), "並び順の対象が変わりました");
                    continue;
                };
                if let Some(expected) = p["expectedRanks"].as_object() {
                    ensure!(
                        expected.get(id) == Some(&json!(sidebar::current_rank(db, kind, id, row.n("position"))?)),
                        "並び順が変わりました。もう一度移動してください"
                    );
                }
                sidebar::set_rank(db, kind, id, index as i64 + 1)?;
            }
            sidebar::update_loose_ranks(db)?;
        }
        "chat.take" => {
            verify_origin(db, p)?;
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
                    &json!({"cwd":cwd,"agent":p["agent"],"model":p["model"],"effort":p["effort"],"inheritLaunch":p["inheritLaunch"]}),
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
                ensure!(own || w["id"] == p["space"], "引き継ぐ作業場所が違います");
                w.field("name",400)?;
                ensure!(handoff["agents"].as_array().is_some_and(|agents| agents.len()<=50 &&
                    agents.iter().all(|name| name.as_str().is_some_and(|s| !s.trim().is_empty() && s.len()<=400))),
                    "担当の一覧を確認してください");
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
        "chat.fork" | "chat.rewind" => {
            verify_origin(db, p)?;
            return history::branch(db, p, op == "chat.rewind", fx);
        }
        "chat.new" => {
            verify_origin(db, p)?;
            let cwd = if let Some(task) = p["task"].as_str() {
                let t=db.one("SELECT path,root,json_extract(members,'$[0].projectId') AS projectId FROM task_folders WHERE id=? AND root=(SELECT project FROM bots WHERE id=?)",params![task,p["bot"]])?;
                ensure!(projects::task_root(db,&t)?.is_some() && p.get("expectedProject").is_none_or(|id|id==&t["projectId"]), "作業場所のプロジェクトが変更されています");
                ensure!(Path::new(t.s("path")).is_dir(), "作業場所がありません");
                t["path"].clone()
            } else {
                V::Null
            };
            let cid = db.new_chat(
                &db.bot(p.s("bot"))?,
                p.field("title", 400)?,
                "chat",
                &json!({"cwd":cwd,"agent":p["agent"],"model":p["model"],"effort":p["effort"],"inheritLaunch":p["inheritLaunch"]}),
            )?;
            return Ok(json!({"chat":cid}));
        }
        "chat.send" | "chat.sendChecked" | "chat.sendReferenced" | "chat.sendGoal" => {
            if op == "chat.sendReferenced" {
                ensure!(p["references"].as_array().is_some_and(|r| !r.is_empty()) && p["botId"].is_string()
                    && !p.yes("firstMessage") && p["importPlan"].is_null(), "指名先を確認してください");
            }
            if op != "chat.send" {
                ensure!(p["expectedEnvironment"].is_string() && p["expectedRoot"].is_string(),
                    "個別の会話の保存先を確認できません");
            }
            verify_origin(db, p)?;
            let c = db.chat(id)?;
            db.ready(&c)?;
            ensure!(p["botId"].is_null() || p["botId"] == c["bot"], "送信先のボットが変わりました");
            ensure!(c["room"].is_null(), "部屋の宛先を指定してください");
            let mut normalized;
            let p = if !p["skills"].is_null() {
                store::offers::owner(p)?;
                ensure!(matches!(op,"chat.sendChecked"|"chat.sendReferenced")
                    && p["expectedChat"].is_object() && p["botId"]==c["bot"]
                    && !p.yes("firstMessage") && p["importPlan"].is_null()
                    && !context::github_chat(db,id)?, "個別の会話でスキルを選び直してください");
                normalized = p.clone();
                normalized["skills"] = chat_skills::retained(p.s("body"), &p["skills"], &["$","/"])?;
                &normalized
            } else { p };
            let receipt=store::interaction::receipt(&c,p,op)?;
            if let Some(signature)=receipt.as_deref() {
                if let Some(result)=queue::previous_input(db,&c,p,Some(signature))? {
                    return Ok(result);
                }
                ensure!(p["expectedChat"]["interactionVersion"]==c["plan_version"],
                    "interactionVersionChanged: 未受付のまま計画モードが変わりました。会話を開き直してください");
            }
            if matches!(op, "chat.sendChecked" | "chat.sendReferenced" | "chat.sendGoal") {
                store::composer::verify_selection(db, &c, p)?;
            }
            let selected = store::interaction::input(db,&c,p,op)?;
            let mut plan;
            let p = if let Some(selected)=selected.as_ref() {
                selected
            } else if matches!(op, "chat.sendChecked" | "chat.sendReferenced")
                && c["agent"] == "claude"
                && provider::claude_mode::plan_text(p.s("body")).is_some() {
                ensure!((p["options"].is_null() || p["options"] == json!({"interactionMode":"plan"}))
                    && (p["optionsAgent"].is_null() || p["optionsAgent"] == "claude"),
                    "計画モードと送信設定が一致しません");
                plan = p.clone();
                plan["options"] = json!({"interactionMode":"plan"});
                plan["optionsAgent"] = json!("claude");
                &plan
            } else { p };
            if !p["options"]["interactionMode"].is_null() {
                queue::check_interaction_mode(db, &c, op, p)?;
            }
            let picked = store::composer::references(db, &c, p)?;
            ensure!(picked.is_empty() || op == "chat.sendReferenced", "指名先の受付方法を確認してください");
            let goal = op=="chat.sendGoal";
            let nonce = if goal { json!(store::chat_goal::receipt(db,&c,p)?) } else { p["nonce"].clone() };
            if !p["importPlan"].is_null() {
                ensure!(op == "chat.sendChecked", "取り込み先の会話を確認してください");
                local::select_import(db, &c, p)?;
            }
            let input_files = &p["attachments"];
            let data = files::preserve(db, p)?;
            let p = &data;
            if !goal && !p.yes("firstMessage") && let Some(result)=queue::admission(db,&c,p)? {
                return Ok(result);
            }
            if op == "chat.sendChecked" && p.yes("firstMessage") {
                let nonce = p.field("nonce",128)?;
                ensure!(c["kind"] == "chat" && c["bot"] == p["botId"], "送信先の会話を確認してください");
                if let Some(previous) = db.rows("SELECT id,chat,body,attachments FROM messages WHERE nonce=? AND role='owner'",[nonce])?.first() {
                    ensure!(previous["chat"] == id && previous["body"] == p["body"]
                        && serde_json::from_str::<V>(previous.s("attachments"))? == p["attachments"],
                        "この送信番号は別のメッセージに使用済みです");
                    return Ok(json!({"message":previous["id"],"outcome":"recorded"}));
                }
                let bot = db.bot(c.s("bot"))?;
                ensure!(!c.yes("tab_hidden") && p["expectedRevision"] == bot["revision"]
                    && p["expectedAgent"] == c["agent"] && c["agent"] == bot["agent"]
                    && p["expectedPermission"] == provider::settings(&c, &bot, &V::Null)["permission"],
                    "宛先の設定が変更されました。選び直してください");
                ensure!(!db.has("SELECT 1 FROM messages WHERE chat=?", [id])?, "既に使われている会話です。送信先を選び直してください");
            }
            let mut data = json!({"item":c["item"],"steer":!goal && p["steer"]!=false,"nonce":nonce,"attachments":p["attachments"]});
            let body = if p["body"] == "" && p["attachments"].as_array().is_some_and(|a| !a.is_empty()) {
                ""
            } else { p.field("body",32000)? };
            let c=if p.get("stagedTarget").is_some() {
                chats::apply_target(db,&c,p,op)?
            } else {c};
            if p["skills"].as_array().is_some_and(|a| !a.is_empty()) {
                let target = p["targetSelection"]["agent"].as_str().or_else(||p["targetAgent"].as_str())
                    .or_else(||c["pending_agent"].as_str()).unwrap_or(c.s("agent"));
                let options = chat_skills::choices(db, &c, target)?;
                let selected = chat_skills::picked(&options, body, &p["skills"])?;
                ensure!(selected==p["skills"],"担当が変わりました。スキルを選び直してください");
                data["skills"] = selected;
            }
            let mid = db.add(id, "owner", body, true, &data)?;
            chat_skills::save(db,id,mid,&data["skills"])?;
            if matches!(op, "chat.sendChecked" | "chat.sendReferenced") {
                store::composer::record_files(db,mid,body,input_files,&p["attachments"])?;
            }
            mentions::routes::record(db, &c, mid, body, picked)?;
            if let Some(signature)=receipt {
                db.exec("UPDATE messages SET interaction_receipt=? WHERE id=?",params![signature,mid])?;
            }
            if !goal && p.yes("forceSteer") && p.yes("steer") && c["room"].is_null() {
                db.exec("UPDATE messages SET steer=3 WHERE id=?", [mid])?;
            }
            if matches!(c.s("kind"), "home" | "chat") {
                context::stopped::register(db, id, mid)?;
            }
            fx.wake.push(id.into());
            return queue::record(db,&c,p,mid);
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
                    (1..=100).contains(&keys.len())
                },
                "会話の数を確認してください"
            );
            // Resolve aliases before the first mutation. An owner command with
            // no explicit bot must identify exactly one bot across all targets.
            let mut scope = p["bot"].clone();
            let mut targets = Vec::new();
            for key in keys {
                let raw = key.as_str().context("会話IDを確認してください")?.trim();
                let mut id = raw.trim_start_matches("chat:").trim_start_matches("orca_session_id:").to_owned();
                if !seen {
                    if let Ok(resolved) = arguments::chat(db,raw) {
                        id = resolved.as_str().context("会話IDを確認してください")?.to_owned();
                        let bot = db.chat(&id)?["bot"].clone();
                        if p["bot"].is_null() {
                            ensure!(scope.is_null() || scope == bot, "同じボットの会話を選んでください");
                            scope = bot;
                        }
                    } else {
                        id.clear();
                    }
                }
                targets.push((raw,id));
            }
            let mut results = vec![];
            for (raw, resolved) in targets {
                let id = resolved.as_str();
                let matches = db.rows(
                    "SELECT * FROM chats WHERE id=?1 OR (?2 AND session=?1)",
                    params![id, seen],
                )?;
                if !seen && (matches.len()!=1 || id.is_empty() || matches[0]["bot"] != scope) {
                    let reason = if matches.is_empty() || id.is_empty() { "会話が見つかりません" } else { "別の担当の会話です" };
                    ensure!(p.yes("reportRefused") || keys.len() > 1, "{reason}");
                    results.push(json!({"chatId":raw,"status":"refused","reason":reason,"closed":false}));
                    continue;
                }
                ensure!(matches.len() == 1 && !id.is_empty(), "会話が見つかりません");
                let c = &matches[0];
                ensure!(
                    p["bot"].is_null() || c["bot"] == p["bot"],
                    "別の担当の会話です"
                );
                if seen {
                    db.exec("UPDATE peer_room_answers SET unread=0 WHERE unread=1 AND request IN (
                        SELECT q.request FROM peer_questions q JOIN messages m ON m.id=q.post JOIN chats c ON c.id=m.chat WHERE c.room=?)",params![c["room"]])?;
                    db.exec("UPDATE peer_questions SET unread=0 WHERE unread=1 AND post IN (SELECT m.id FROM messages m JOIN chats c ON c.id=m.chat WHERE c.room=?)",params![c["room"]])?;
                    db.exec("UPDATE chats SET seen=max(seen,coalesce((SELECT max(id) FROM messages WHERE chat=chats.id),0)) WHERE id=? OR room=?",params![c["id"],c["room"]])?;
                } else {
                    let refusal = if p["viewerChat"] == c["id"] {
                        Some("操作元の会話は閉じられません")
                    } else if c.yes("closed") {
                        None
                    } else if c["kind"] != "chat" || !c["room"].is_null() || context::github_chat(db, id)? {
                        Some("ホーム、Worker、グループ、連携、自動実行の会話は閉じられません")
                    } else if db.has("SELECT 1 FROM messages WHERE chat=?1 AND (delivery IN ('running','queued','held')
                            OR (role='peer' AND outcome=''))
                        UNION ALL SELECT 1 FROM messages WHERE source=?1 AND role='peer' AND outcome=''
                        UNION ALL SELECT 1 FROM dispatches WHERE parent=?1 AND ended IS NULL
                        UNION ALL SELECT 1 FROM questions WHERE origin=?1 AND canceled=0 AND answer IS NULL
                        UNION ALL SELECT 1 FROM chats WHERE parent=?1 AND closed=0
                        UNION ALL SELECT 1 FROM continuations WHERE chat=?1
                        UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'
                        UNION ALL SELECT 1 FROM schedules WHERE chat=?1
                        UNION ALL SELECT 1 FROM items WHERE chat=?1 AND personal=0 AND state NOT IN ('done','canceled')", [id])? {
                        Some("仕事、依頼、未回答の質問または予定があります")
                    } else {
                        None
                    };
                    if let Some(reason) = refusal {
                        ensure!(keys.len() > 1 || p.yes("reportRefused"), "{reason}");
                        results.push(json!({"chatId":id,"title":c["title"],"status":"refused","reason":reason,"closed":false}));
                        continue;
                    }
                    if !c.yes("closed") {
                        if let Err(err) = runtime::stop_before_close(db,c) {
                            ensure!(keys.len() > 1 || p.yes("reportRefused"), "{err}");
                            results.push(json!({"chatId":id,"title":c["title"],"status":"refused","reason":err.to_string(),"closed":false}));
                            continue;
                        }
                        finish_close(db, c, fx)?;
                        db.exec("UPDATE chats SET closed=1,tab_hidden=0 WHERE id=?", [id])?;
                    }
                    db.exec("DELETE FROM settings WHERE name='chat.background/'||?", [id])?;
                }
                results
                    .push(json!({"chatId":c["id"],"title":c["title"],"closed":!seen,"alreadyClosed":c.yes("closed"),"status":if seen{"seen"}else if c.yes("closed"){"already-closed"}else{"closed"}}));
            }
            let mut out = json!({"ok":true,"chats":results});
            if !seen && let Some(bot) = scope.as_str() {
                out["bot"] = db.bot(bot)?["name"].clone();
            }
            return Ok(out);
        }
        "chat.seen" => {
            verify_origin(db, p)?;
            let c = db.chat(id)?;
            if c["room"].is_string() && p["answersSeen"].is_array() {
                assert_current_seat(db,&c)?;
                ensure!(p["room"]==c["room"] && p["expectedEnvironment"].is_string()
                    && p["expectedRoot"].is_string(),"表示中のグループを確認してください");
                db.exec("UPDATE peer_questions SET unread=0 WHERE unread=1 AND state='sent'
                    AND (request,finished) IN (SELECT json_extract(value,'$.id'),json_extract(value,'$.at')
                        FROM json_each(?1) WHERE type='object')
                    AND post IN (SELECT m.id FROM messages m JOIN chats c ON c.id=m.chat WHERE c.room=?2)",
                    params![p["answersSeen"],c["room"]])?;
                db.exec("UPDATE peer_room_answers SET unread=0 WHERE unread=1 AND
                    (id,received) IN (SELECT json_extract(value,'$.id'),json_extract(value,'$.at')
                        FROM json_each(?1) WHERE type='object')
                    AND request IN (SELECT q.request FROM peer_questions q JOIN messages m ON m.id=q.post
                        JOIN chats c ON c.id=m.chat WHERE c.room=?2)",params![p["answersSeen"],c["room"]])?;
                if p.yes("answersOnly"){return Ok(json!({"ok":true}));}
            }
            db.exec(
                "UPDATE chats SET seen=max(?,seen) WHERE id=? OR room=?",
                params![p["seen"], id, c["room"]],
            )?;
        }
        "chat.rename" => {
            let c = db.chat(id)?;
            ensure!(p["bot"].is_null() || p["bot"]==c["bot"],"別の担当の会話です");
            assert_current_seat(db, &c)?;
            ensure!(
                db.exec(
                    "UPDATE chats SET title=? WHERE id=? AND kind IN ('chat','worker','group')",
                    params![p.field("title", 400)?, id]
                )? > 0,
                "変更できません"
            );
        }
        "chat.delete" => {
            if p.yes("ifPresent") && p.yes("confirm") && !db.has("SELECT 1 FROM chats WHERE id=?", [id])? {
                let home = db.one("SELECT id FROM chats WHERE bot=? AND kind='home'", [p.field("bot",128)?])?;
                return Ok(json!({"deleted":id,"chat":home["id"],"missing":true}));
            }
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
                    "SELECT 1 FROM messages WHERE chat=?1 AND delivery IN ('running','queued','held')
                     UNION ALL SELECT 1 FROM dispatches WHERE parent=?1 AND ended IS NULL
                     UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'",
                    [id]
                )?,
                "作業中です"
            );
            ensure!(!db.has("SELECT 1 FROM schedules WHERE chat=?1 UNION ALL SELECT 1 FROM workspaces WHERE chat=?1 UNION ALL SELECT 1 FROM chats WHERE parent=?1 UNION ALL SELECT 1 FROM items WHERE chat=?1 UNION ALL SELECT 1 FROM messages WHERE source=?1 AND chat<>?1",[id])?,"この会話を使っている仕事や予定、引き継ぎがあります");
            runtime::stop_before_close(db, &c)?;
            finish_close(db, &c, fx)?;
            db.exec("DELETE FROM settings WHERE name='chat.background/'||?",[id])?;
            db.exec(
                "DELETE FROM settings WHERE name IN ('chat.permission/'||?1,'chat.target/'||?1,'chat.speed/'||?1,'chat.project/'||?1,'chat.branch/'||?1,'chat.provider/'||?1,'chat.switch/'||?1,'chat.blockedSwitch/'||?1,'chat.github-context/'||?1) OR name IN (SELECT 'chat.turn/'||id FROM messages WHERE chat=?1)",
                [id],
            )?;
            db.exec("DELETE FROM settings WHERE name GLOB 'chat.side/*' AND
              (name GLOB 'chat.side/'||?1||'/*' OR json_extract(value,'$.chat')=?1)", [id])?;
            db.exec(
                "DELETE FROM draft_memory WHERE message IN (SELECT id FROM messages WHERE chat=?)",
                [id],
            )?;
            db.exec("DELETE FROM messages WHERE chat=?", [id])
                .context("ほかの記録がこの履歴を参照しています")?;
            db.exec("DELETE FROM chats WHERE id=?", [id])
                .context("ほかの記録がこの会話を参照しています")?;
            db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES('chat.deleted/'||?,?)",params![id,now()])?;
            return Ok(
                json!({"deleted":id,"chat":db.one("SELECT id FROM chats WHERE bot=? AND kind='home'",[c.s("bot")])?["id"]}),
            );
        }
        "chat.close" | "chat.reopen" | "chat.reset" => {
            verify_origin(db,p)?;
            let c = db.chat(id)?;
            ensure!(p["bot"].is_null() || p["bot"] == c["bot"], "別の担当の会話です");
            if op == "chat.reopen" {
                p.field("expectedEnvironment",128)?;
                p.field("expectedRoot",4096)?;
                verify_origin(db,p)?;
                ensure!(p["bot"] == c["bot"] && p["expectedCreated"] == c["created"]
                    && p["expectedKind"] == c["kind"] && matches!(c.s("kind"), "chat"|"worker"|"auto")
                    && c["room"].is_null(), "履歴の会話が変更されました");
                let bot = db.bot(c.s("bot"))?;
                ensure!(!bot.yes("archived") && !bot.yes("paused"),"このボットは停止中です");
                if !c.yes("closed") {
                    return Ok(json!({"chat":id,"reopened":false}));
                }
            }
            if op == "chat.close" && c.yes("closed") && (p["expectedClosed"] == false || c["kind"] == "chat") {
                db.exec("DELETE FROM settings WHERE name='chat.background/'||?", [id])?;
                return Ok(json!({"chat":id,"alreadyClosed":true}));
            }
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
                    if c["kind"] == "chat" {
                        runtime::stop_before_close(db, &c)?;
                        finish_close(db, &c, fx)?;
                    } else if closing {
                        runtime::close_worker(db,&c)?;
                        stop_with_reason(db,&c,fx,true,true,false)?;
                    } else {
                        stop_with_reason(db, &c, fx, false, false, true)?;
                    }
                }
                db.exec("DELETE FROM settings WHERE name='chat.background/'||?", [id])?;
                if c.yes("closed") {
                    ensure!(db.exec("UPDATE chats SET closed=0,tab_hidden=0 WHERE id=? AND closed=1",[id])? == 1,
                        "履歴の会話が変更されました");
                    return Ok(json!({"chat":id,"reopened":true}));
                }
                db.exec("UPDATE chats SET closed=1,tab_hidden=0 WHERE id=? AND closed=0", [id])?;
            }
        }
        "wake" => {
            if db.chat(id)?["room"].is_string() || p["room"].is_string() {
                resume_target(db,p)?;
            } else {fx.wake.push(id.into());}
        }
        "stop" => {
            verify_origin(db,p)?;
            if p["stopFence"].is_string() {
                let c=db.chat(id)?;
                ensure!(c["room"].is_null() && matches!(c.s("kind"),"home"|"chat")
                    && p["expectedEnvironment"].is_string() && p["expectedRoot"].is_string()
                    && p["botId"]==c["bot"] && p["expectedChat"].is_object(),"会話を確認してください");
                if let Some(value)=queue::replay(db,p)? {return Ok(value)}
                ensure!(p["stopFence"]==queue::stop_fence(db,&c)?,"停止対象が変わりました");
            }
            if let Some(expected) = p.get("runningMessage") {
                ensure!(expected.is_i64() && db.has("SELECT 1 FROM messages WHERE id=? AND chat=? AND delivery='running'",params![expected,id])?,"実行中の依頼が変わりました");
            }
            let chat = db.chat(id)?;
            if let Some(turn) = p.get("workerTurn") {
                ensure!(chat["kind"]=="worker" && turn.is_object() && p["runningMessage"].is_i64()
                    && p["runningMessage"]==turn["message"] && p["expectedEnvironment"].is_string()
                    && p["expectedRoot"].is_string() && p["dispatch"].is_i64()
                    && p["settled"].is_i64() && p["expectedParent"].is_string()
                    && workers::running_turn(db,&chat)?==*turn,
                    "実行中の応答が変わりました。会話を確認してください");
            }
            if p.get("runningMessage").is_some() || p["expectedChat"].is_object() {
                store::composer::verify_selection(db, &chat, p)?;
                ensure!(p["botId"]==chat["bot"], "実行中の担当が変わりました");
            }
            assert_current_seat(db, &chat)?;
            if chat["kind"]=="worker" {
                ensure!(!dock::closing::pending(db,id)?,"停止または解放を再確認してください");
                let d=db.one("SELECT * FROM dispatches WHERE worker=? ORDER BY id DESC LIMIT 1",[id])?;
                ensure!(d["parent"]==chat["parent"] && d["item"]==chat["item"]
                    && (p["expectedParent"].is_null() || p["expectedParent"]==d["parent"])
                    && (p["dispatch"].is_null() || p["dispatch"]==d["id"])
                    && (p["settled"].is_null() || p["settled"]==d["settled"]),
                    "担当が変更されました");
                if p["workerTurn"].is_object() {
                    ensure!(d["ended"].is_number(),"担当が変更されました");
                    let m=db.one("SELECT * FROM messages WHERE id=? AND chat=? AND delivery='running'",
                        params![p["runningMessage"],id])?;
                    turns::cancel_turn(db,&chat,&m,"本人がこの応答を停止しました",fx)?;
                    turns::late::goal_fence(db,&chat)?;
                    dock::rest(db,&chat)?;
                    return Ok(json!({"stopped":true,"dispatchId":d["id"],"message":m["id"],"processAction":"none"}));
                }
                if d["ended"].is_number() {
                    return dock::change(db,"worker.release",&json!({"worker":id,"id":d["id"],"settled":d["settled"]}),fx);
                }
                let children=dock::stop_tree(db,id,fx)?;
                return Ok(json!({"stopped":true,"dispatchId":d["id"],"children":children}));
            }
            let active=chat["token"].is_string() || db.has("SELECT 1 FROM messages WHERE chat=?1 AND delivery IN ('running','held','queued')
                UNION ALL SELECT 1 FROM continuations WHERE chat=?1 UNION ALL SELECT 1 FROM approvals WHERE chat=?1 AND state='open'", [id])?;
            if active {
                context::stopped::withdraw(db, id)?;
                queue::pause(db,&chat,"stopped")?;
                stop(db, &chat, fx)?;
            }
            let result=json!({"cancelled":active,"stopped":active});
            return if p["stopFence"].is_string(){queue::save(db,p,result)}else{Ok(result)}
        }
        "message.retry" => {
            verify_origin(db,p)?;
            let c = db.chat(id)?;
            if p["expectedChat"].is_object() {
                ensure!(p["botId"]==c["bot"],"送信先の担当が変わりました");
                store::composer::verify_selection(db,&c,p)?;
            }
            db.ready(&c)?;
            let m = db.one(
                "SELECT * FROM messages WHERE id=? AND chat=? AND delivery='failed'",
                params![p["id"], id],
            )?;
            ensure!(!store::chat_goal::guarded(&m), "現在の目標を確認して操作を選び直してください");
            ensure!(m["role"]!="woken", "この応答は再送できません。続きを新しく依頼してください");
            if m["role"]=="peer" && m["purpose"]=="handoff" && m["source"].is_string() {
                ensure!(!db.has("SELECT 1 FROM mail_requests WHERE message=? AND
                    (target<>? OR outcome<>'' OR ended IS NOT NULL)",
                    params![m["id"],id])?,
                    "引継ぎの結果が確定したため再送できません。送信元から新しい依頼を送ってください");
            }
            if m["role"]=="peer" && m["source"].is_null() {
                ensure!(!db.has("SELECT 1 FROM peer_receipts WHERE message=? AND chat=?
                    AND json_extract(payload,'$.kind')='mail' AND mail_result IS NOT NULL",
                    params![m["id"],id])?,
                    "別の実行先からの依頼は結果が確定したため再送できません。送信元から新しい依頼を送ってください");
            }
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
            if c["room"].is_null() && matches!(c.s("kind"),"home"|"chat") && m["role"]=="owner" {
                ensure!(!db.has("SELECT 1 FROM messages WHERE chat=?1 AND id<>?2 AND
                    (delivery IN ('queued','running','held') OR (id>?2 AND role='owner' AND delivery IN ('failed','sent')))",
                    params![id,m["id"]])?, "新しい依頼または送信待ちの依頼があります");
                queue::capacity(db,id,true,m.n("id"),m.s("body"),&serde_json::from_str(m.s("attachments"))?,&chat_skills::saved(&m))?;
                queue::released(db,m.n("id"))?;
                db.exec("UPDATE chats SET retry_message=NULL,retry_at=NULL WHERE id=? AND retry_message=?",
                    params![id,m["id"]])?;
            }
            workers::retry_launch(db, &c, &m)?;
            // Only the owner's explicit retry of this failed message may
            // release its delivery receipt. A replay of room.post never does.
            if let Some(room) = c["room"].as_str()
                && group::record::delivery_mode(db, room, &m, false)?.is_some()
            {
                db.exec("DELETE FROM receipts WHERE msg=? AND key='group.delivery'", [m.n("id")])?;
            }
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
    ensure!(c["kind"]!="worker" || target["room"].is_null(),"グループの席に直接送れません");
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
    let outgoing=m["role"]=="outgoing";
    let live = if c["room"].is_string() && c["room"] == dest["room"] && outgoing {
        db.rows("SELECT * FROM messages WHERE chat=? AND delivery='running' AND operation IS NOT NULL ORDER BY id LIMIT 1",
            [c.s("id")])?.pop()
    } else {
        None
    };
    if c["room"].is_string() && m["role"] == "outgoing" && dest["room"].is_string() {
        ensure!(live.is_some(), "このグループで実行中の依頼がありません");
    }
    let m = live.as_ref().unwrap_or(m);
    if c["room"].is_string() && c["room"]==dest["room"] && m["operation"].is_string() {
        ensure!(db.has("SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat
            JOIN messages post ON post.id=m.root JOIN chats root ON root.id=post.chat
            JOIN chats recipient ON recipient.room=c.room AND recipient.id=? AND recipient.closed=0
            WHERE m.id=? AND m.operation=? AND m.chat=? AND m.root=? AND c.room=? AND root.room=c.room AND c.closed=0",
            params![dest["id"],m["id"],m["operation"],c["id"],m["root"],c["room"]])?,
            "グループの元の依頼と担当を確認できません");
    }
    let body = op.field("body", 32000)?;
    if !outgoing && m["role"] == "peer" && m["source"] == dest["id"] && op["purpose"] != "question" {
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
    if !outgoing && let Some(r) = db.rows("SELECT id FROM messages WHERE reply_to=? AND chat=? AND role IN ('peer','notice') AND body=? AND purpose=?", params![refid, dest["id"], body, purpose])?.first() {
        return Ok(json!({"message":r["id"],"duplicate":true}));
    }
    let wake = purpose != "status" || dest["room"].is_string() && !op.yes("manual");
    let id = db.add(dest.s("id"), if purpose == "status" { "notice" } else { "peer" }, body, wake, &json!({"root":root,"reply_to":refid,"source":c["id"],"item":m["item"],"depth":m.n("depth")+1,"purpose":purpose}))?;
    if matches!(purpose, "question" | "handoff") {
        mail::requests::link(db, c, m, id)?;
        mail::cards::from_turn(db,c,dest,m,op,id)?;
    }
    if wake {
        group::inbox::peer(db, c, dest, id, op)?;
        fx.wake.push(dest.s("id").to_owned())
    }
    Ok(json!({"message":id,"root":root}))
}
pub fn answer(db: &Store, c: &V, m: &V, body: &str, failed: bool, fx: &mut Effects) -> Result<()> {
    if m["role"]=="peer" && m["source"].is_null() {
        return peer::messages::answer(db,c,m,body,failed);
    }
    if m["role"] != "peer" {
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
    let live = (active(db, &dest, root)? || db.has("SELECT 1 FROM messages WHERE id=? AND chat=? AND purpose='retry' AND delivery IN ('running','sent')", params![root, dest["id"]])?) && (failed || m.yes("_resumeHandoff") || active(db, &db.chat(c.s("id"))?, root)?);
    let live=live && (mail::reply::sender_active(db,m)? || db.has("SELECT 1 FROM worker_questions WHERE message=?",params![m["id"]])?);
    let outcome = if !live {
        "stopped"
    } else if failed {
        "failed"
    } else {
        "answered"
    };
    if db.exec(
        "UPDATE messages SET outcome=? WHERE id=? AND (outcome='' OR (outcome IN ('unanswered','dropped') AND ?1='answered'))",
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
    let dispatch=mail::reply::return_dispatch(m);
    let role = if failed { "failure" } else { "answer" };
    let id = db.add(dest.s("id"), role, &cut(body, 32000), true, &json!({"root":root,"reply_to":m["id"],"source":c["id"],"item":m["item"],"depth":m.n("depth"),"purpose":"reply"}))?;
    group::inbox::peer(db, c, dest, id, &V::Null)?;
    db.exec("UPDATE messages SET mail_run=?,mail_thread=coalesce(?,CAST(? AS TEXT)),mail_dispatch=?,mail_subject=?,mail_type='status' WHERE id=?",params![m["mail_run"],m["mail_thread"],m["id"],dispatch,if m["mail_subject"]=="Question"{Some("Re: Question")}else{None},id])?;
    if !failed {
        group::record::append_answer(db,c,m,body)?;
        mail::reply::recorded(db,c,m,id)?;
    }
    if dest["kind"]=="worker" && dispatch.is_number(){
        db.exec("UPDATE messages SET mailbox='dispatch:'||? WHERE id=?",params![dispatch,id])?;
        if mail::wait::listening(db,dest,None,Some(m.n("id")),"status")? {return Ok(());}
    }
    // A sleeping leader can take siblings' replies together. Unrelated requests remain independent.
    if home_recovery::waiting(db, dest)? || db.has("SELECT 1 FROM messages WHERE role='peer' AND source=? AND reply_to=? AND outcome='' AND purpose<>'mention' AND delivery IN ('running','queued','saved')", params![dest["id"], m["reply_to"]])? {
        db.exec("UPDATE messages SET delivery='held' WHERE id=?", [id])?;
    } else {
        db.exec("UPDATE messages SET delivery='queued' WHERE chat=? AND root=? AND delivery='held'", params![dest["id"], root])?;
        fx.wake.push(dest.s("id").into());
    }
    Ok(())
}
pub fn finish(db: &Store, c: &V, m: &V, reply: &str, fx: &mut Effects) -> Result<()> {
    finish_public(db,c,m,reply,fx)?;
    mail::requests::after_turn(db, c, m, silence::text(reply), silence::silent(reply), fx)
}

pub(crate) fn finish_public(db:&Store,c:&V,m:&V,reply:&str,fx:&mut Effects)->Result<()> {
    let silent = silence::silent(reply);
    let reply = silence::text(reply);
    if !c["room"].is_null()
        && !silent
        && active(db, &db.chat(c.s("id"))?, m.n("root"))?
        && group::context::begin_handoff(db, m, reply)?
    {
        if !reply.trim().is_empty() && m["purpose"]!="woken" {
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
        let mut seats = members(db, c.s("room"))?;
        for member in peer::roster::members(db, c.s("room"))? {
            seats.push(json!({"id":peer::roster::address(&member),"name":member["name"]}));
        }
        let named = mentions::reach(reply, &seats, true, false, true)?;
        let mut reservations = vec![];
        for (target, offset) in named.targets.into_iter().zip(named.offsets) {
            if target.starts_with("remote:") || target == c["id"]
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
    Ok(())
}
