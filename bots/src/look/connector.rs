//! A look may query confirmed local deliveries for its own bot. Never route
//! an agent-supplied operation into the desktop or the GitHub CLI.
use super::*;

const DENIED: &str = "look_around_reads_only";

pub(super) fn spec() -> V {
    json!({
        "name":"connector_act",
        "description":"Read only this bot's enabled GitHub routes and the metadata of requests already delivered to it. Use places to obtain a repository ID and find to obtain a delivery ID. No network, message bodies, replies, downloads or membership changes.",
        "inputSchema":{"type":"object","additionalProperties":false,"required":["source","verb"],
            "properties":{
                "source":{"const":"github","type":"string"},
                "verb":{"type":"string","enum":["find","capabilities","places","check","read"]},
                "ref":{"type":"string","description":"Repository ID from places"},
                "args":{"type":"object","additionalProperties":false,"properties":{
                    "join":{"type":"boolean","const":false},
                    "id":{"type":"integer","minimum":1}
                }}
            }
        }
    })
}

fn allowed(p: &V) -> Result<()> {
    ensure!(
        p["source"] == "github"
            && p.as_object().is_some_and(|o| o
                .keys()
                .all(|k| matches!(k.as_str(), "source" | "verb" | "args" | "ref"))),
        DENIED
    );
    let args = &p["args"];
    ensure!(p.get("args").is_none() || args.is_object(), DENIED);
    let keys = args.as_object().into_iter().flat_map(|o| o.keys());
    match p.s("verb") {
        "places" | "capabilities" => ensure!(keys.count() == 0 && p.get("ref").is_none(), DENIED),
        "find" => ensure!(keys.count() == 0, DENIED),
        "check" => ensure!(
            keys.into_iter().all(|k| k == "join" && args[k] == false),
            DENIED
        ),
        "read" => ensure!(
            args.get("download").is_none()
                && keys.into_iter().all(|k| k == "id")
                && args["id"].as_i64().is_some_and(|id| id > 0),
            DENIED
        ),
        _ => bail!(DENIED),
    }
    if !matches!(p.s("verb"), "places" | "capabilities") {
        let id = p.s("ref");
        ensure!(
            !id.is_empty() && id.len() <= 24 && id.bytes().all(|v| v.is_ascii_digit()),
            DENIED
        );
    }
    Ok(())
}

pub(super) fn query(db: &Store, token: &str, p: &V) -> Result<V> {
    allowed(p)?;
    db.tx(false,||{
        let session=cli::verify(db,token)?;
        let actor=source(db,&session)?;
        let bot=actor.s("bot");
        let features=db.features()?;
        ensure!(features.bots && features.github && features.automations,DENIED);
        if p["verb"]=="capabilities" {
            return Ok(json!({"source":"github","localOnly":true,"verbs":["places","check","find","read","capabilities"]}));
        }
        if p["verb"]=="places" {
            let rows=db.rows("SELECT DISTINCT repo_id AS id,repo AS name FROM github_routes
                WHERE enabled=1 AND bot=? ORDER BY repo LIMIT 100",[bot])?;
            return Ok(json!({"places":rows}));
        }
        let targets=db.rows("SELECT id,members,owner FROM github_routes WHERE bot=? AND repo_id=? AND enabled=1 LIMIT 2",params![bot,p["ref"]])?;
        ensure!(targets.len()==1,DENIED);
        let route=&targets[0];
        if p["verb"]=="check" {return Ok(json!({"connected":true,"localOnly":true}));}
        let id=p["args"]["id"].as_i64().unwrap_or(0);
        let mut results=Vec::new();
        for row in db.rows("SELECT i.id,i.author_id,i.number,i.created,i.state,i.kind FROM github_inbox i
            JOIN chats c ON c.id=i.chat AND c.bot=?1 AND c.kind='chat' AND c.room IS NULL
            JOIN messages m ON m.id=i.message AND m.chat=c.id
            WHERE i.route=?2 AND (?3=0 OR i.id=?3) AND i.state IN ('running','posting','posted')
            ORDER BY i.id DESC LIMIT 50",params![bot,route["id"],id])? {
            if github::permitted_sender(route,row.s("author_id"))? {
                results.push(json!({"id":row["id"],"number":row["number"],"created":row["created"],"state":row["state"],"kind":row["kind"]}));
            }
        }
        if id!=0 {return results.pop().context(DENIED);}
        Ok(json!({"items":results}))
    })
}
