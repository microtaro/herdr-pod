//! CLI projection of the authenticated work and question records.
use super::*;

fn age(at: i64, now: i64) -> String {
    let minutes = now.saturating_sub(at).max(0).saturating_add(30_000) / 60_000;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    let hours = (minutes + 30) / 60;
    if hours < 48 {
        format!("{hours}h")
    } else {
        format!("{}d", (hours + 12) / 24)
    }
}

fn line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn format_asks(result: &V, now: i64) -> String {
    let rows = result["asks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|ask| {
            let mut fields = vec![
                ask.s("state").to_string(),
                format!("chat:{}", ask.s("chatId")),
            ];
            if ask.n("at") > 0 {
                fields.push(format!("{} ago", age(ask.n("at"), now)))
            }
            fields.push(json!(line(ask.s("question"))).to_string());
            fields.join("  ")
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        "No asks.".into()
    } else {
        rows.join("\n")
    }
}

fn format_work(result: &V, now: i64) -> String {
    let mut rows = Vec::new();
    for item in result["items"].as_array().into_iter().flatten() {
        let mut title = format!("{} {}", item.s("id"), line(item.s("title")));
        if !item.s("agent").is_empty() {
            title += &format!(" ({})", line(item.s("agent")))
        }
        let status = if item.yes("idle") {
            "idle"
        } else {
            match item.s("state") {
                "completed" => "finished",
                "working" | "failed" | "stopped" => item.s("state"),
                "unverifiable" => "out of contact",
                _ => "state unknown",
            }
        };
        let mut fields = vec![title, status.to_string()];
        if item["state"] == "working" && !item.s("progressNote").is_empty() {
            let when = item["progressUpdatedAt"]
                .as_i64()
                .map(|at| format!("{} ago", age(at, now)))
                .unwrap_or_else(|| "earlier note".to_string());
            fields.push(format!("{} ({when})", line(item.s("progressNote"))));
        }
        let place = [item.s("workspace"), item.s("server")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .map(line)
            .collect::<Vec<_>>()
            .join(" on ");
        if !place.is_empty() {
            fields.push(place)
        }
        if let Some(n) = item["pr"]["number"].as_i64() {
            fields.push(format!("PR #{n} {}", line(item["pr"].s("url"))))
        }
        if let Some(at) = item["startedAt"].as_i64() {
            fields.push(age(at, now))
        }
        let source = &item["source"];
        let origin = match source.s("source") {
            "" | "app" => "Herdr Pod",
            other => other,
        };
        let mut from = format!("from {origin}");
        if !source.s("title").is_empty() {
            from += &format!(" {}", json!(line(source.s("title"))))
        }
        fields.push(from);
        fields.push(format!("dispatch:{}", item.s("dispatchId")));
        rows.push(fields.join(" · "));
    }
    if rows.is_empty() {
        rows.push("No work started by this bot.".into())
    }
    if let Some(spaces) = result["workspaces"].as_array().filter(|v| !v.is_empty()) {
        rows.push("\nWorkspaces under you:".into());
        for entry in spaces {
            let agent = if entry.yes("closed") || entry.s("agent").is_empty() {
                "no agent open"
            } else {
                entry.s("agent")
            };
            rows.push(format!(
                "{} · {} · --worktree id:{}",
                line(entry.s("name")),
                agent,
                line(entry.s("id"))
            ));
        }
    }
    rows.join("\n")
}

// Use the caller's cached peer records even when the executing host is offline.
// Do not reveal a peer's response body, transport envelope or credentials here.
fn remote_items(db: &Store, bot: &str, out: &mut V) -> Result<()> {
    let rows = db.rows(
        "SELECT q.request, q.requested, i.title, c.title AS origin, c.id AS chat
      FROM peer_questions q JOIN items i ON i.id=q.item JOIN chats c ON c.id=i.chat
      WHERE c.bot=?1 AND i.bot=?1 AND i.personal=0 AND NOT EXISTS
        (SELECT 1 FROM settings WHERE name='work.peer.closed/'||q.request)
      ORDER BY q.requested DESC,q.rowid DESC",
        [bot],
    )?;
    if rows.is_empty() {
        return Ok(());
    }
    let keys = rows
        .iter()
        .map(|q| q["request"].clone())
        .collect::<Vec<_>>();
    let cards = peer::worker_cards(db, &keys)?
        .into_iter()
        .map(|v| (v.s("dispatchId").to_owned(), v))
        .collect::<std::collections::HashMap<_, _>>();
    let items = out["items"]
        .as_array_mut()
        .context("仕事一覧を確認できません")?;
    for row in rows {
        let id = format!("peer:{}", row.s("request"));
        let Some(card) = cards.get(&id) else { continue };
        let state = match card.s("dispatchStatus") {
            "completed" => "completed",
            "failed" => "failed",
            "cancelled" => "stopped",
            "dispatched"
                if card["server"]["reachable"] == true
                    && matches!(card.s("workerState"), "running" | "working" | "waiting") =>
            {
                "working"
            }
            _ => "unverifiable",
        };
        items.push(json!({"id":id,"dispatchId":id,"title":row["title"],"agent":null,"workspace":null,
            "chatId":row["chat"],"server":card["server"]["name"],"state":state,"startedAt":row["requested"],
            "pr":null,"source":{"source":"app","title":row["origin"]}}));
    }
    items.sort_by_key(|v| std::cmp::Reverse(v.n("startedAt")));
    Ok(())
}

mod snapshot;

pub(crate) use snapshot::publish;

// For commands which only inspect public projections. Never use for a change.
pub(crate) fn read_caller(db:&Store,claim:&str)->Result<V> {
    match super::caller(db,claim) {
        Ok(c)=>Ok(c),
        Err(err)=>{
            let Some((id,_))=claim.split_once('.') else {return Err(err)};
            let c=db.chat(id)?;
            let Some(check)=snapshot::fallback(db,&json!({"botId":c["bot"]}),Some(claim),&err) else {return Err(err)};
            check?;
            Ok(c)
        }
    }
}
pub(super) fn run(db: &Store, args: &[String], claim: Option<&str>) -> Result<V> {
    let (method, rest) = match args {
        [verb, rest @ ..] if verb == "asks" => ("bots.asks", rest),
        [_, verb, rest @ ..] if verb == "forget" => ("bots.work.forget", rest),
        [_, verb, rest @ ..] if verb == "list" => ("bots.work.list", rest),
        _ => bail!("bot work list または bot work forget を指定してください"),
    };
    let list = method == "bots.work.list";
    let flags = parse(rest, if list { &["bot"] } else { &[] })?;
    let mut p = json!({});
    if !list {
        ensure!(claim.is_some(), "自分の Bot 会話から実行してください")
    }
    if let Some(name) = flags["bot"].as_str() {
        p["botId"] = resolve_bot(db, name)?;
    }
    if list && claim.is_none() {
        ensure!(!p["botId"].is_null(), "--bot でボットを指定してください")
    }
    // call_local checks the live hc terminal and binds the caller's own Bot.
    // Resolve that Bot here too for the peer projection without a second hc call.
    if list && p["botId"].is_null() {
        let (id, _) = claim
            .and_then(|s| s.split_once('.'))
            .context("会話を確認してください")?;
        p["botId"] = db.chat(id)?["bot"].clone();
    }
    let mut result = if list {
        match snapshot::live(db, &p, claim) {
            Ok(v) => v,
            Err(err) => snapshot::fallback(db, &p, claim, &err).unwrap_or(Err(err))?,
        }
    } else {
        call_local(db, method, p.clone(), claim)?
    };
    if method == "bots.asks" {
        result = json!({"bot":result["bot"],"asks":result["asks"]})
    }
    if flags.yes("json") {
        return Ok(result);
    }
    let text = match method {
        "bots.asks" => format_asks(&result, now()),
        "bots.work.list" if result["asOf"].is_number() => format!(
            "ターン開始時の一覧（{}）\n{}",response::iso(result.n("asOf"))?,format_work(&result,now())),
        "bots.work.list" => format_work(&result, now()),
        _ if result.yes("forgotten") => {
            "Forgot this conversation's work; its next request starts fresh.".into()
        }
        _ => "This conversation had no work to forget.".into(),
    };
    println!("{text}");
    Ok(V::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cli_output() {
        let now = 86_400_000;
        let data = json!({"asks":[{"state":"pending","chatId":"home","question":"a\n b","at":now-60_000}]});
        assert_eq!(
            format_asks(&data, now),
            "pending  chat:home  1m ago  \"a b\""
        );
        let work = json!({"items":[{"id":"42","dispatchId":"42","title":"verify","agent":"codex",
            "startedAt":now-3_600_000,"state":"completed","source":{"source":"app","title":"a"}}]});
        assert_eq!(
            format_work(&work, now),
            "42 verify (codex) · finished · 1h · from Herdr Pod \"a\" · dispatch:42"
        );
    }
}
