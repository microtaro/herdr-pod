//! Approval changes are published as one complete snapshot, one entry per
//! frame. A subscriber replacing its cache never sees a half-applied update.
use super::*;

// A capability may wrap in a terminal, in a shell continuation or in a
// JSON-escaped line. Inspect the unsliced text before forming a title.
fn mask(input: &str) -> (String,bool) {
    static TOKEN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static WRAP: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let newline = r"(?:[ \t]*\\?(?:\r\n|\n|\r)|\\r\\n|\\r|\\n)[ \t]*";
    let wrap = WRAP.get_or_init(||regex::Regex::new(newline).unwrap());
    let token = TOKEN.get_or_init(||regex::Regex::new(&format!(
        r"d(?:{newline})?c(?:{newline})?a(?:{newline})?p(?:{newline})?_[A-Za-z0-9_-]*(?:(?:{newline})[A-Za-z0-9_-]+)*"
    )).unwrap());
    let mut wrapped = false;
    let value = token.replace_all(input, |caps: &regex::Captures<'_>| {
        let text = caps.get(0).unwrap().as_str();
        let compact = wrap.replace_all(text,"");
        if compact.len()<25 {return text.to_owned();}
        wrapped |= compact.len()!=text.len();
        "[dispatch capability redacted]".to_owned()
    });
    (value.into_owned(),wrapped)
}

fn limit(s:&str)->String {
    if s.encode_utf16().count() <= 2000 { return s.to_owned(); }
    let mut used = 0;
    let mut result: String = s.chars().take_while(|ch| { used += ch.len_utf16(); used < 2000 }).collect();
    result.push('…');
    result
}

pub(crate) fn sanitize(row:&mut V) {
    let (description,detail_mask) = mask(row.s("description"));
    let (reason,reason_mask) = mask(row.s("reason"));
    row["description"]=json!(description);
    if row["reason"].is_string() { row["reason"]=json!(reason); }
    if detail_mask || reason_mask {
        row["personOnly"]=json!(true);
        row["session_option"]=json!(0);
    }
    row["expiresAt"]=json!(row.n("created").saturating_add(600_000));
}

pub(super) fn entries(db: &Store, p: &V) -> Result<V> {
    let rows=db.rows("SELECT a.*,(SELECT message FROM approval_reasons WHERE approval=a.id) AS reasonMessageId,c.title,c.agent,c.address,d.id AS did,d.item,d.state AS progress,
        coalesce(d.ended,a.answered_at,a.created) AS changed, t.title AS task,d.ended
        FROM approvals a JOIN chats c ON c.id=a.chat
        JOIN dispatches d ON d.worker=a.chat AND d.created<=a.created AND (d.ended IS NULL OR a.created<=d.ended)
        JOIN items t ON t.id=d.item
        WHERE d.parent=?1 OR (d.parent IS NULL AND t.chat=?1)
        ORDER BY (a.state='open' AND d.ended IS NULL) DESC,changed DESC,a.created DESC,a.id LIMIT 100",params![p["chat"]])?;
    let mut list = vec![];
    for mut row in rows {
        sanitize(&mut row);
        let state = match row.s("state") {
            "open" if row["ended"].is_null() => "open",
            "allowed" | "denied" => "answered",
            _ => "expired",
        };
        let handle = format!("dispatch:{}", row.n("did"));
        let open = state == "open";
        let desc = row.s("description");
        let mut payload = json!({"v":1,"approvalId":row["id"],"state":state,
            "worker":{"handle":handle,"dispatchId":row.n("did").to_string(),"taskId":row.n("item").to_string()},
            "summary":{"title":cut(desc.lines().next().unwrap_or("承認"),192),"detail":limit(desc),"reason":row["reason"]},
            "expiresAt":response::iso(row.n("expiresAt"))?,"message":row["message"],
            "allowedActions":if open{json!(["allow","deny"])}else{json!([])}});
        if row.yes("personOnly") {
            payload["personOnly"]=json!(true);
            if open { payload["allowedActions"]=json!(["deny"]); }
        }
        if open && row.yes("session_option") {
            payload["allowForSession"] = json!(true);
        }
        if !open {
            let choice = match row.s("state") {
                "allowed" => Some("allow"),
                "denied" => Some("deny"),
                _ => None,
            };
            let by = if state == "expired" {
                "worker-ended"
            } else {
                row["answered_by"].as_str().unwrap_or("unknown")
            };
            payload["outcome"] =
                json!({"by":by,"decision":choice,"reason":row["reason"],"reasonDelivered":row["reasonMessageId"].is_number(),"reasonMessageId":row["reasonMessageId"].as_i64().map(|m|m.to_string())});
            if row.yes("for_session") {
                payload["outcome"]["forSession"] = json!(true);
            }
        }
        let worker = json!({"partyKey":handle,"role":"worker","label":row["title"],"agentKind":row["agent"],
            "status":row["progress"],"task":{"title":row["task"],"state":row["progress"]},"openTarget":{"kind":"dispatch","address":handle}});
        list.push(json!({"approval":payload,"at":response::iso(row["answered_at"].as_i64().unwrap_or(row.n("changed")))?,"askedAt":response::iso(row.n("created"))?,"worker":worker}));
    }
    Ok(json!(list))
}
pub(super) fn frames(entries: &V) -> Vec<V> {
    let mut list = vec![json!({"type":"begin"})];
    for item in entries.as_array().into_iter().flatten() {
        list.push(json!({"type":"approval","entry":item}));
    }
    list.push(json!({"type":"complete"}));
    list
}
