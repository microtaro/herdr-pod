//! Validate the stored question and its originating turn before crossing the
//! provider boundary. A retry can read the receipt without writing again.
use super::*;

/// Orca 1.4.329 journal-prompt-body-bounds. A longer request is still shown to
/// its owner, with its size in place of the rest.
pub(crate) const MAX_TEXT: usize = 128 * 1024;
pub(crate) fn bounded(text: &str) -> std::borrow::Cow<'_, str> {
    if text.len() <= MAX_TEXT {
        return text.into();
    }
    let mut end = MAX_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n[ここから先は省略しています。全体は {} バイトです]",
        &text[..end],
        text.len()
    )
    .into()
}

pub(crate) fn method(op: &str) -> bool {
    matches!(
        op,
        "agentSession.respondToQuestion"
            | "agentSession.respondToApproval"
            | "agentSession.skipAsyncQuestions"
    )
}
pub(crate) fn call(db: &Store, op: &str, p: &V) -> Result<V> {
    offers::owner(p)?;
    rooms::verify_origin(db, p)?;
    ensure!(db.features()?.bots, "この実行先の Bots はオフです");
    let cid = p["envelope"]["sessionId"]
        .as_str()
        .or_else(|| p["sessionId"].as_str())
        .context("会話を指定してください")?;
    if op == "agentSession.skipAsyncQuestions" {
        let changed=db.tx(true,||{
            let c=db.chat(cid)?;
            let rows=match c["room"].as_str() {
                Some(room)=>group::questions::waiting(db,room)?,
                None=>asked::open(db,cid)?,
            };
            let Some(q)=rows.iter().find(|q| q["chat"]==cid && p["itemId"]==q["promptKey"] &&
                p.get("promptKey").is_none_or(|key|*key==q["promptKey"]) &&
                p.get("message").is_none_or(|id|*id==q["message"])) else{return Ok(false)};
            Ok(db.exec("INSERT INTO prompt_skips(chat,through) VALUES(?,?)
                ON CONFLICT(chat) DO UPDATE SET through=excluded.through WHERE excluded.through>prompt_skips.through",
                params![cid,q["message"]])?==1)
        })?;
        if changed {
            db.signal()?;
        }
        return Ok(json!({"changed":changed}));
    }
    let mut input = p.clone();
    input["id"] = json!(p.field("itemId", 128)?);
    input["expectedChat"] = json!(cid);
    input["_structuredPrompt"] = json!(true);
    let question = op.ends_with("Question");
    input["kind"] = json!(if question { "question" } else { "approval" });
    if question {
        input["forSession"] = json!(false);
        input["allow"] = json!(true);
    } else {
        let option = p.s("optionId");
        input["allow"] = json!(option != "deny");
        input["forSession"] = json!(option == "allowForSession");
    }
    db.call("approval.answer", &input)
}

// Native Codex declares isOther. Claude permits a typed answer even beside
// choices. Keep the original provider keys in the adapter, never infer them
// from display order when processing a structured answer.
pub(crate) fn questions(raw: &V, agent: &str) -> Result<V> {
    let mut list = raw.clone();
    let mut keys = std::collections::HashSet::new();
    for (i, q) in list
        .as_array_mut()
        .context("質問を確認してください")?
        .iter_mut()
        .enumerate()
    {
        ensure!(
            q.is_object() && !q.s("question").is_empty() && !q.yes("isSecret"),
            "質問を確認してください"
        );
        if q["id"].is_null() {
            q["id"] = json!(format!("q{}", i + 1));
        }
        ensure!(
            keys.insert(q.field("id", 512)?.to_owned()),
            "質問 ID が重複しています"
        );
        let mut ids = std::collections::HashSet::new();
        if let Some(options) = q["options"].as_array_mut() {
            for (k, o) in options.iter_mut().enumerate() {
                o.field("label", 16000)?;
                if o["id"].is_null() {
                    o["id"] = json!(format!("o{}", k + 1));
                }
                ensure!(
                    ids.insert(o.field("id", 512)?.to_owned()),
                    "選択肢が重複しています"
                );
            }
        }
        if q.get("freeTextQuestionId").is_none()
            && (ids.is_empty() || q.yes("isOther") || agent == "claude")
        {
            q["freeTextQuestionId"] = q["id"].clone();
        }
    }
    Ok(list)
}

fn values(q: &V, input: &V) -> Result<Vec<String>> {
    let opts = q["options"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let free = !q.s("freeTextQuestionId").is_empty();
    let empty = q["freeTextInput"].yes("allowEmpty");
    if let Some(value) = input.as_str() {
        let valid = opts.iter().any(|o| o["label"] == value)
            || free
            || q.get("id").is_none() && opts.is_empty();
        ensure!(
            valid
                && (empty || !value.trim().is_empty())
                && value.len() <= 65536
                && !value.contains('\0'),
            "optionRejected"
        );
        return Ok(vec![value.to_owned()]);
    }
    let picks = input["optionIds"].as_array().context("optionRejected")?;
    let mut labels = vec![];
    let mut seen = std::collections::HashSet::new();
    for id in picks {
        ensure!(id.is_string() && seen.insert(id), "optionRejected");
        labels.push(
            opts.iter()
                .find(|o| o["id"] == *id)
                .context("optionRejected")?
                .field("label", 16000)?
                .to_owned(),
        );
    }
    let files = match input.get("attachments") {
        Some(v) => v.as_array().context("optionRejected")?.as_slice(),
        None => &[],
    };
    let mut text = match input.get("other") {
        Some(v) => {
            Some(v.as_str().context("optionRejected")?).filter(|s| empty || !s.trim().is_empty())
        }
        None => None,
    }
    .map(str::to_owned);
    ensure!(text.is_none() || free, "optionRejected");
    ensure!(
        files.is_empty() || free && !q["freeTextInput"].yes("typedValue") && files.len() <= 10,
        "optionRejected"
    );
    ensure!(
        q.yes("multiSelect") || labels.len() + usize::from(text.is_some()) <= 1,
        "optionRejected"
    );
    if !files.is_empty() {
        let mut lines = vec![];
        let mut unique = std::collections::HashSet::new();
        for value in files {
            let path = value.as_str().context("optionRejected")?;
            ensure!(unique.insert(path), "optionRejected");
            let f = Path::new(path);

            let kind = match f
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "jpg" | "jpeg" | "webp" | "gif" | "png" => "image",
                _ => "file",
            };
            lines.push(format!("Attached {kind}: {value}"));
        }
        let mut parts = vec![];
        if !q.yes("multiSelect") {
            for value in labels.drain(..) {
                let trimmed=value.trim_end();
                let suffix="(recommended)";
                let prefix=trimmed.len().checked_sub(suffix.len()).and_then(|at|trimmed.split_at_checked(at))
                    .filter(|(_,tail)|tail.eq_ignore_ascii_case(suffix))
                    .map(|(head,_)|head.trim_end()).filter(|s|!s.is_empty());
                parts.push(prefix.unwrap_or(&value).to_owned());
            }
        }
        if let Some(body) = text.filter(|s| !s.trim().is_empty()) {
            parts.push(body)
        }
        parts.push(lines.join("\n"));
        text = Some(parts.join("\n\n"));
    }
    if let Some(body) = text {
        ensure!(
            body.len() <= 65536 && !body.contains('\0'),
            "optionRejected"
        );
        labels.push(body);
    }
    ensure!(!labels.is_empty() || q.yes("skippable"), "optionRejected");
    Ok(labels)
}
pub(crate) fn answers(q: &V, p: &V) -> Result<V> {
    let questions = q.as_array().context("optionRejected")?;
    let legacy;
    let answers = if let Some(id) = p["optionId"].as_str() {
        ensure!(
            questions.len() == 1 && p["answers"].is_null(),
            "optionRejected"
        );
        legacy = vec![json!({"questionId":questions[0]["id"],"optionIds":[id]})];
        &legacy
    } else {
        p["answers"]
            .as_array()
            .context("全ての質問に回答してください")?
    };
    ensure!(questions.len() == answers.len(), "optionRejected");
    let positional = answers.iter().all(V::is_string);
    ensure!(!positional || !p.yes("_structuredPrompt"), "optionRejected");
    let mut result = vec![];
    let mut keys = std::collections::HashSet::new();
    let mut any = false;
    for (i, q) in questions.iter().enumerate() {
        let answer = if positional {
            &answers[i]
        } else {
            ensure!(
                q["id"].is_string() && keys.insert(q.s("id")),
                "optionRejected"
            );
            answers
                .iter()
                .find(|a| a["questionId"] == q["id"])
                .context("optionRejected")?
        };
        let options = values(q, answer)?;
        any |= !options.is_empty();
        result.push(if q.yes("multiSelect") {
            json!(options)
        } else {
            json!(options.first())
        });
    }
    ensure!(any, "optionRejected");
    for file in answers
        .iter()
        .flat_map(|a| a["attachments"].as_array().into_iter().flatten())
    {
        let path = Path::new(file.as_str().context("optionRejected")?);
        ensure!(path.is_absolute() && path.is_file(), "attachmentExpired");
    }
    Ok(json!(result))
}

fn request(p: &V, row: &V) -> String {
    let mut answers = p["answers"].clone();
    let mut option = p["optionId"].clone();
    if row["questions"].is_string() {
        if let Some(id) = option.as_str()
            && answers.is_null()
        {
            let q: V = serde_json::from_str(row.s("questions")).unwrap_or_default();
            answers = json!([{"questionId":q[0]["id"],"optionIds":[id]}]);
            option = V::Null;
        }
        if let Some(list) = answers.as_array_mut() {
            for a in list.iter_mut() {
                if a.get("attachments").is_none() && a.is_object() {
                    a["attachments"] = json!([]);
                }
            }
            list.sort_by(|a, b| a.s("questionId").cmp(b.s("questionId")));
        }
    }
    json!([
        p["allow"],
        p.yes("forSession"),
        answers,
        option,
        p["feedback"],
        p["alternative"],
        p["reason"],
        p["kind"],
        p["dispatch"]
    ])
    .to_string()
}
pub(crate) fn validate(db: &Store, p: &V, row: &V) -> Result<Option<V>> {
    let kind = if row["questions"].is_null() {
        "approval"
    } else {
        "question"
    };
    ensure!(
        p.get("kind").is_none_or(|value| *value == kind)
            && p.get("expectedChat").is_none_or(|v| *v == row["chat"])
            && p.get("expectedMessage")
                .is_none_or(|v| *v == row["message"]),
        "promptGone"
    );
    let receipt = db
        .rows("SELECT * FROM prompt_receipts WHERE prompt=?", [p.s("id")])?
        .pop()
        .unwrap_or_default();
    let moved = p.yes("_structuredPrompt") && !p["expectedRevision"].is_i64()
        || p.get("expectedRevision").is_some_and(|rev| *rev != 1)
        || p.get("expectedCreated")
            .is_some_and(|rev| *rev != row["created"]);
    if row["state"] != "open" || moved {
        if p["expectedRevision"].is_i64()
            && p["expectedChat"] == row["chat"]
            && receipt["request"] == request(p, row)
            && receipt["result"].is_string()
        {
            return Ok(Some(serde_json::from_str(receipt.s("result"))?));
        }
        ensure!(!moved, "promptMoved");
        bail!("promptAlreadyResolved")
    }
    if receipt["generation"].is_string() {
        ensure!(db.has("SELECT 1 FROM chats c JOIN messages m ON m.chat=c.id WHERE c.id=? AND c.token=? AND c.closed=0
            AND m.id=? AND m.delivery='running'",params![row["chat"],receipt["generation"],row["message"]])?,"promptOwnerEnded");
    }
    ensure!(p["allow"].is_boolean(), "optionRejected");
    if p.yes("_structuredPrompt") {
        ensure!(
            p["alternative"].is_null() && p["reason"].is_null(),
            "optionRejected"
        );
        if kind == "approval" {
            ensure!(
                matches!(p.s("optionId"), "allow" | "allowForSession" | "deny")
                    && p["answers"].is_null(),
                "optionRejected"
            );
        }
    }
    if !p["feedback"].is_null() {
        ensure!(
            !p.yes("allow")
                && !p.yes("forSession")
                && kind == "approval"
                && p["alternative"].is_null()
                && db.chat(row.s("chat"))?["agent"] == "claude",
            "optionRejected"
        );
        p.field("feedback", 16000)?;
    }
    Ok(None)
}
pub(crate) fn save(db: &Store, p: &V, result: &V) -> Result<()> {
    db.exec(
        "INSERT INTO prompt_receipts(prompt,request,result) VALUES(?,?,?)
        ON CONFLICT(prompt) DO UPDATE SET request=excluded.request,result=excluded.result",
        params![
            p["id"],
            request(
                p,
                &db.one("SELECT questions FROM approvals WHERE id=?", [p.s("id")])?
            ),
            result
        ],
    )?;
    Ok(())
}
