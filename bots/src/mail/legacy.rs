//! Older clients first display a mailbox page and acknowledge it in a
//! separate call. Replaying a page must not steal newer mail.
use super::*;

pub(super) fn check(p: &V) -> bool {
    p["run"].is_null()
        && p["dispatch"].is_null()
        && [
            "compatibilityCliCommand",
            "compatibilityAck",
            "compatibilityQuestionAck",
        ]
        .iter()
        .any(|key| !p[*key].is_null())
}
pub(super) fn validate(p: &V) -> Result<()> {
    for k in ["compatibilityCliCommand", "compatibilityWindowsCommand"] {
        ensure!(
            p[k].is_null()
                || matches!(p.s(k), "orca" | "orca-ide")
                || k == "compatibilityCliCommand" && p[k] == "orca-dev",
            "互換コマンドを確認してください"
        );
    }
    Ok(())
}
fn principal(scope: &V) -> String {
    json!([scope["run"], scope["dispatch"], scope["generation"]]).to_string()
}
pub(super) fn page(db: &Store, chat: &V, scope: &V, read_only: bool, result: &mut V) -> Result<()> {
    let who = principal(scope);
    let mut recovery = false;
    let mut ids = vec![];
    if !read_only {
        for m in result["messages"].as_array().into_iter().flatten() {
            ids.push(m.n("id").to_string());
            recovery |= db.exec(
                "INSERT OR IGNORE INTO legacy_receipts(chat,principal,message) VALUES(?,?,?)",
                params![chat, who, m["id"]],
            )? == 0;
        }
    }
    for key in ["timedOut", "cancelled", "connectionLost"] {
        result[key] = json!(false);
    }
    result["legacyCompatibility"] =
        json!({"readOnly":read_only,"recovery":recovery,"ackMessageIds":ids});
    Ok(())
}
pub(super) fn acknowledge(db: &Store, p: &V, chat: &V, scope: &V) -> Result<V> {
    let who = principal(scope);
    ensure!(p["ack"].is_null(), "受領方法は一つだけ指定してください");
    let question = p["compatibilityQuestionAck"].is_string();
    let raw = p.field(
        if question {
            "compatibilityQuestionAck"
        } else {
            "compatibilityAck"
        },
        64 * 1024,
    )?;
    let ack: V = serde_json::from_str(raw).context("受領データを確認してください")?;
    let mut filter = String::new();
    let ids = if question {
        let q = ack.field("questionId", 128)?;
        let a = ack.field("answerMessageId", 128)?;
        ensure!(scope["dispatch"].is_number() && db.has("SELECT 1 FROM messages q JOIN messages a ON a.reply_to=q.id WHERE q.id=? AND q.role='peer' AND q.purpose='question' AND q.outcome='answered' AND q.source=? AND q.mail_dispatch=? AND a.id=? AND a.role='answer' AND a.chat=q.source AND a.mail_dispatch=q.mail_dispatch",params![q,chat,scope["dispatch"],a])?,"この Worker の質問と回答を確認してください");
        vec![a]
    } else {
        if let Some(types) = ack.get("types") {
            let mut keys = vec![];
            for key in types.as_array().context("種類を確認してください")? {
                keys.push(
                    key.as_str()
                        .filter(|v| TYPES.contains(v))
                        .context("種類を確認してください")?,
                );
            }
            filter = keys.join(",");
        }
        let messages = if ack.is_array() {
            &ack
        } else {
            &ack["messageIds"]
        };
        let mut ids = Vec::new();
        for key in messages
            .as_array()
            .filter(|s| !s.is_empty() && s.len() <= 1000)
            .context("受領するメッセージを指定してください")?
        {
            ids.push(
                key.as_str()
                    .filter(|v| !v.is_empty())
                    .context("メッセージ番号を確認してください")?,
            );
        }
        ids
    };
    let mut unique = Vec::new();
    for key in &ids {
        let num = key.parse::<i64>()?;
        ensure!(
            num > 0 && num.to_string() == *key,
            "メッセージ番号を確認してください"
        );
        if !unique.contains(&num) {
            unique.push(num);
        }
    }
    let count=db.one("SELECT count(*) AS n FROM legacy_receipts WHERE chat=? AND principal=? AND message IN (SELECT value FROM json_each(?)) AND received IS NOT NULL",params![chat,who,unique])?.n("n");
    let duplicate = count == unique.len() as i64;
    if !duplicate && !question {
        let current = inbox(
            db,
            &json!({"chat":chat,"peek":true,"limit":unique.len(),"types":filter}),
            true,
        )?;
        let page = current["messages"]
            .as_array()
            .context("受信箱を確認してください")?;
        ensure!(
            page.iter().map(|m| m.n("id")).eq(unique.iter().copied()),
            "現在の受信順と受領番号が一致しません"
        );
    }
    for id in unique {
        ensure!(db.has("SELECT 1 FROM messages WHERE id=? AND chat=? AND role IN ('peer','notice','failure','answer','report')",params![id,chat])?,"この受信箱の連絡ではありません");
        db.exec("UPDATE messages SET consumed=1,delivery=CASE WHEN delivery='queued' AND purpose NOT IN ('item','reassign') THEN 'saved' ELSE delivery END WHERE id=?", [id])?;
        db.exec("INSERT INTO legacy_receipts VALUES(?,?,?,?) ON CONFLICT(chat,principal,message) DO UPDATE SET received=coalesce(received,excluded.received)",params![chat,who,id,now()])?;
    }
    Ok(
        json!({"messages":[],"count":0,"acknowledged":ids,"duplicate":duplicate,"legacyCompatibility":{"acknowledged":true}}),
    )
}
