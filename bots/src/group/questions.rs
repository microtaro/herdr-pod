//! The bot explicitly asks a public question in an active seat. A native
//! prompt or an item's question can never be answered through this path.
use super::*;

pub(crate) fn ask(db: &Store, c: &V, m: &V, p: &V) -> Result<V> {
    ensure!(c["kind"]=="group" && !c.yes("closed") && m["chat"]==c["id"] && m["operation"].is_string()
        && inbox::active(db,c,m)? && !p.yes("isSecret") && db.has("SELECT 1 FROM messages WHERE chat=? AND id=? AND operation=? AND delivery='running'",
         params![c["id"],m["id"],m["operation"]])?,"このグループの現在の応答から質問してください");
    let question = p.field("question", 4000)?;
    let mut options = vec![];
    if !p["options"].is_null() {
        for value in p["options"]
            .as_array()
            .context("選択肢を確認してください")?
        {
            let label = text(value.as_str().context("選択肢を確認してください")?, 300)?;
            ensure!(options.len() < 12, "選択肢は12件までです");
            options.push(json!({"label":label}));
        }
    }
    let key = format!("question-{}", uid());
    ensure!(!db.has("SELECT 1 FROM room_questions q JOIN messages m ON m.id=q.message JOIN chats c ON c.id=q.chat
        WHERE q.chat=? AND q.answered IS NULL AND q.message>coalesce((SELECT through FROM prompt_skips WHERE chat=q.chat),0) AND m.root>c.stopped AND m.delivery IN ('running','sent')",
        params![c["id"]])?,"この担当への未回答の質問があります");
    let questions = json!([{"question":question,"options":options}]);
    db.exec(
        "INSERT INTO room_questions(prompt,chat,message,operation,questions) VALUES(?,?,?,?,?)",
        params![key, c["id"], m["id"], m["operation"], questions],
    )?;
    Ok(json!({"sessionId":c["id"],"promptKey":key}))
}

pub(crate) fn waiting(db: &Store, room: &str) -> Result<Vec<V>> {
    let mut rows=db.rows("SELECT q.prompt AS id,q.prompt AS promptKey,q.chat,q.message,q.questions,c.bot,m.created
        FROM room_questions q JOIN chats c ON c.id=q.chat JOIN rooms r ON r.id=c.room
        JOIN messages m ON m.id=q.message AND m.chat=q.chat AND m.operation=q.operation
        JOIN bots b ON c.bot=b.id WHERE c.room=? AND c.closed=0 AND r.archived=0 AND b.archived=0
        AND q.answered IS NULL AND q.message>coalesce((SELECT through FROM prompt_skips WHERE chat=q.chat),0) AND m.root>max(c.stopped,r.stopped) AND m.delivery IN ('running','sent')
        AND m.manual_stop=0 ORDER BY c.seat,m.id",[room])?;
    for row in &mut rows {
        row["asyncQuestion"] = json!(true);
    }
    Ok(rows)
}

pub(crate) fn check(
    db: &Store,
    p: &V,
    targets: &[String],
    explicit: &[String],
    command: bool,
) -> Result<()> {
    let q = &p["answerQuestion"];
    if q.is_null() {
        return Ok(());
    }
    let chat = q.field("sessionId", 128)?;
    let key = q.field("promptKey", 128)?;
    ensure!(
        !command
            && targets.len() == 1
            && targets == explicit
            && targets[0] == chat
            && p["revision"].is_number()
            && p["expectedEnvironment"].is_string()
            && p["expectedRoot"].is_string()
            && arguments::message_id(p.s("nonce"))
            && waiting(db, p.s("room"))?
                .iter()
                .any(|a| a["chat"] == chat && a["promptKey"] == key),
        "対象の質問または宛先が変わりました。質問を開き直してください"
    );
    Ok(())
}

pub(crate) fn record(db: &Store, p: &V, post: i64) -> Result<()> {
    if !p["answerQuestion"].is_null() {
        let q = &p["answerQuestion"];
        ensure!(db.exec("UPDATE room_questions SET answered=?1,answer_operation=(SELECT operation FROM messages WHERE id=?1)
            WHERE prompt=?2 AND chat=?3 AND answered IS NULL AND EXISTS(SELECT 1 FROM messages m
            WHERE m.chat=?3 AND m.id=?1 AND m.operation IS NOT NULL AND m.role='owner')",
            params![post,q["promptKey"],q["sessionId"]])?==1,"対象の質問は終了しました");
    }
    Ok(())
}
