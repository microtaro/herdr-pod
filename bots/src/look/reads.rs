//! Only a small common subset of command syntax is recognized. Translate
//! each read to a store operation. No part is ever executed as shell input.
use super::*;

const DENIED: &str = "look_around_reads_only";

pub(super) fn spec() -> V {
    json!({"name":"query","description":"Inspect this bot during a look. Reads only: herdr-bots bot chats, herdr-bots bot work list, herdr-bots bot item list, herdr-bots bot item show NUMBER, herdr-bots bot connectors. Chain up to eight reads with &&. No shell execution.",
        "inputSchema":{"type":"object","properties":{"command":{"type":"string","maxLength":1024}},
        "required":["command"],"additionalProperties":false}})
}

#[derive(Debug, PartialEq)]
enum Read {
    Chats,
    Work,
    Items(Option<i64>),
    Connectors,
}

fn parse(command: &str) -> Result<Vec<Read>> {
    ensure!(
        command.len() <= 1024
            && command
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'\t' | b'-' | b'&')),
        DENIED
    );
    let mut out = Vec::new();
    for part in command.split("&&") {
        ensure!(out.len() < 8, DENIED);
        let words = part.split_ascii_whitespace().collect::<Vec<_>>();
        let ["herdr-bots", "bot", rest @ ..] = words.as_slice() else {
            bail!(DENIED)
        };
        let op = match rest {
            ["chats"] => Read::Chats,
            ["work", "list"] => Read::Work,
            ["item", "list"] => Read::Items(None),
            ["item", "show", id] if id.bytes().all(|v| v.is_ascii_digit()) => Read::Items(Some(
                id.parse::<i64>().ok().filter(|n| *n > 0).context(DENIED)?,
            )),
            ["connectors"] => Read::Connectors,
            _ => bail!(DENIED),
        };
        out.push(op);
    }
    Ok(out)
}
pub(super) fn query(db: &Store, token: &str, args: &V) -> Result<V> {
    ensure!(args.as_object().is_some_and(|m| m.len() == 1), DENIED);
    let reads = parse(args.s("command"))?;
    db.tx(false,||{
        let session=cli::verify(db,token)?;
        let actor=source(db,&session)?;
        let bot=actor.s("bot");
        let features=db.features()?;
        ensure!(features.bots && features.automations,DENIED);
        let chat=db.chat(actor.s("chat"))?;
        let scope=json!({"bot":bot,"id":"","agent":chat["agent"]});
        let mut results=Vec::new();
        for read in reads {
            let result=match read{
                Read::Chats=>json!(context::recent(db,&scope)?.into_iter().map(|(_,v)|v).collect::<Vec<_>>()),
                Read::Work=>json!(context::active_at(db,&scope,false,now())?.lines),
                Read::Items(id)=>{
                    let rows=db.rows("SELECT i.id,i.title,i.state FROM item_activity_rows i JOIN chats c ON c.id=i.chat
                        WHERE i.bot=?1 AND c.bot=?1 AND i.personal=0 AND c.kind IN ('home','chat') AND c.room IS NULL
                        AND c.closed=0 AND (?2 IS NULL OR i.id=?2) ORDER BY i.last_active DESC,i.id LIMIT 40",
                        params![bot,id])?;
                    let items:Vec<_>=rows.into_iter().filter(|r|!sensitive(r.s("title"))).map(|r|
                        json!({"number":r["id"],"title":context::inline(r.s("title"),80),"state":r["state"]})).collect();
                    ensure!(id.is_none() || items.len()==1,DENIED);
                    json!(items)
                },
                Read::Connectors=>{
                    ensure!(features.github,DENIED);
                    json!({"github":github::settings(db,bot)?["repositories"]})
                }
            };
            ensure!(!sensitive(&result.to_string()),DENIED);
            results.push(result);
        }
        Ok(json!({"results":results}))
    })
}

#[cfg(test)]
#[test]
fn look_chain_is_all_or_nothing() -> Result<()> {
    assert_eq!(
        parse("herdr-bots bot chats && herdr-bots bot item show 12")?,
        vec![Read::Chats, Read::Items(Some(12))]
    );
    for refused in [
        "",
        "herdr-bots bot chats open",
        "herdr-bots bot chats close",
        "herdr-bots bot chats --on other",
        "herdr-bots bot item show 0",
        "herdr-bots bot connectors --offer github",
        "herdr-bots bot chats > file",
        "git branch topic",
        "gh issue view --web",
        "gh pr list -Rother.example/repo",
        "$cmd",
        "& cmd",
        "foo | bar",
        "herdr-bots bot chats\nexit",
        "herdr-bots bot chats; exit",
        "herdr-bots bot chats `exit`",
    ] {
        assert!(parse(&format!("herdr-bots bot work list && {refused}")).is_err());
    }
    Ok(())
}
