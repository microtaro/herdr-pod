//! Match a reply to the questions in the original order, including lines
//! already answered since the message was drafted.
use super::*;

fn head(prompt: &str) -> String {
    prompt
        .lines()
        .map(task_text::heading)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}
fn labels(prompt: &str) -> Vec<String> {
    let plain = head(prompt);
    let old = prompt
        .lines()
        .find(|s| !s.trim().is_empty())
        .unwrap_or_default()
        .trim();
    let mut values = vec![format!("{plain} →")];
    if old != plain {
        values.push(format!("{old} →"))
    }
    values
}

pub(super) fn record(
    db: &Store,
    item: i64,
    event: i64,
    question: i64,
    p: &V,
    data: &mut V,
) -> Result<()> {
    let group = db.rows(
        "SELECT * FROM questions WHERE item=? AND event_id=? ORDER BY id",
        params![item, question],
    )?;
    // A reply can reach a different chat. Include the original questions,
    // even when this reply answers only one line of a set.
    let asked = if group.is_empty() {
        db.one(
            "SELECT body FROM events WHERE id=? AND item=?",
            params![question, item],
        )?
        .s("body")
        .trim()
        .to_owned()
    } else {
        group
            .iter()
            .map(|q| q.s("prompt"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    if !asked.is_empty() {
        let part = task_text::utf16_prefix(&asked, 2500);
        data["answeredText"] = if part.len() < asked.len() {
            json!(format!("{part}…"))
        } else {
            json!(asked)
        };
    }
    if group.is_empty() {
        return Ok(());
    }
    let labels: Vec<_> = group.iter().map(|q| labels(q.s("prompt"))).collect();
    let mut assigned = vec![None; group.len()];
    let words = data.s("text").trim();
    let mut by_order = false;
    if let Some(decisions) = p["decisions"].as_array() {
        for (ix, entry) in decisions.iter().enumerate().take(group.len()) {
            if let Some(answer) = entry.as_str().filter(|s| !s.trim().is_empty()) {
                assigned[ix] = Some(answer.trim());
            }
        }
    } else {
        for line in words.lines().map(str::trim).filter(|s| !s.is_empty()) {
            let mut best = None;
            for (i, leads) in labels.iter().enumerate() {
                for name in leads.iter().filter(|name| line.starts_with(name.as_str())) {
                    let rank = (name.len(), assigned[i].is_none());
                    if best.is_none_or(|(prev, _)| rank > prev) {
                        best = Some((rank, i));
                    }
                }
            }
            if let Some(((size, _), i)) = best
                && assigned[i].is_none()
            {
                assigned[i] = Some(line[size..].trim());
            }
        }
        if assigned.iter().all(Option::is_none) {
            // A reply to an earlier ask must not be applied to the new one by position.
            let older = if words.contains(" →") {
                db.rows("SELECT DISTINCT prompt FROM questions WHERE item=? AND event_id IS NOT NULL AND event_id<?",params![item,question])?
            } else {
                vec![]
            };
            let sent_for_earlier = !older.is_empty()
                && words
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .all(|line| {
                        older.iter().any(|q| {
                            self::labels(q.s("prompt"))
                                .iter()
                                .any(|lead| line.starts_with(lead))
                        })
                    });
            if !sent_for_earlier
                && let Some(i) = group
                    .iter()
                    .position(|q| q["answer"].is_null() && !q.yes("canceled"))
            {
                let options: Vec<String> = serde_json::from_str(group[i].s("options"))?;
                by_order = group.len() > 1 || !options.iter().any(|opt| opt == words);
                assigned[i] = Some(words)
            }
        }
    }
    let mut skipped = Vec::new();
    for (i, q) in group.iter().enumerate() {
        if q.yes("canceled") || !q["answer"].is_null() && !q.yes("by_order") {
            continue;
        }
        if let Some(answer) = assigned[i]
            .filter(|s| !s.is_empty() || data["images"].as_array().is_some_and(|a| !a.is_empty()))
        {
            db.exec(
                "UPDATE questions SET answer=?,answered=?,answer_event=?,by_order=? WHERE id=?",
                params![answer, now(), event, by_order, q["id"]],
            )?;
        } else if q["answer"].is_null()
            && p["questionId"].is_number()
            && p["skipped"]
                .as_array()
                .is_some_and(|ids| ids.contains(&json!(i)))
        {
            db.exec(
                "UPDATE questions SET canceled=1 WHERE id=? AND answer IS NULL",
                [q.n("id")],
            )?;
            skipped.push(head(q.s("prompt")));
        }
    }
    if !skipped.is_empty() {
        data["skipped"] = json!(skipped);
    } else if let Some(o) = data.as_object_mut() {
        o.remove("skipped");
    }
    Ok(())
}

// The native owner form uses question row IDs. Stale forms cannot submit
// answers for a newly opened ask, even if it has the same number of lines.
pub(crate) fn form(db: &Store, row: &V, p: &V, qs: &[V], fx: &mut Effects) -> Result<V> {
    let item = row.n("id");
    let ask = qs[0].n("event_id");
    let group = db.rows(
        "SELECT * FROM questions WHERE item=? AND event_id=? ORDER BY id",
        params![item, ask],
    )?;
    let answers = p["answers"].as_object().context("回答を入力してください")?;
    ensure!(
        qs.iter().all(|q| q["event_id"] == ask) && answers.len() == qs.len(),
        "質問が変わりました。回答を確認してください"
    );
    let mut decisions = Vec::new();
    let mut skipped = Vec::new();
    let mut lines = Vec::new();
    for (i, q) in group.iter().enumerate() {
        if q.yes("canceled") || !q["answer"].is_null() {
            decisions.push(V::Null);
            continue;
        }
        let value = answers
            .get(&q.n("id").to_string())
            .and_then(V::as_str)
            .context("質問が変わりました")?
            .trim();
        if value.is_empty() {
            decisions.push(V::Null);
            if p.yes("skipRest")
                || p["skipIds"]
                    .as_array()
                    .is_some_and(|ids| ids.contains(&q["id"]))
            {
                skipped.push(i)
            }
            continue;
        }
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        decisions.push(json!(value));
        if group.len() == 1 {
            lines.push(value);
        } else {
            lines.push(format!("{} → {value}", head(q.s("prompt"))));
        }
    }
    let body = lines.join("\n");
    ensure!(
        !body.is_empty() && body.encode_utf16().count() <= 8000,
        "回答を1つ以上、合計8000文字以内で入力してください"
    );
    let eid = post(
        db,
        row,
        &json!({"body":body,"text":body,"questionId":ask,"skipped":skipped,"decisions":decisions,
            "requestId":p["requestId"],"files":p["files"],"skills":p["skills"],"botId":p["botId"],
            "_pairedItemFiles":p["_pairedItemFiles"],"itemUploads":p["itemUploads"],"expectedItemChat":p["expectedItemChat"]}),
        true,
        "owner",
        fx,
    )?;
    Ok(json!({"item":item,"eventId":event_key(eid)}))
}
