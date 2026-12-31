// The helper gets a one-run credential, never a general chat credential.
// Its stdio protocol deliberately has no opener, shell, arbitrary RPC or file input.
use super::*;

pub(crate) fn flags(db: &Store, args: &[String], suggest: bool) -> Result<V> {
    let mut p = json!({});
    let mut iter = args.iter().peekable();
    while let Some(flag) = iter.next() {
        let (key, val) = match flag.as_str() {
            "--json" => ("json", json!(true)),
            "--on" | "--off" if !suggest => ("on", json!(flag == "--on")),
            "--weekdays-only" | "--every-day" if !suggest => {
                ("weekdaysOnly", json!(flag == "--weekdays-only"))
            }
            "--focus" if !suggest => (
                "focus",
                json!(if iter.peek().is_some_and(|t| !t.starts_with("--")) {
                    iter.next().unwrap().as_str()
                } else {
                    ""
                }),
            ),
            _ => {
                let name = flag
                    .strip_prefix("--")
                    .context("オプションには -- を付けてください")?;
                ensure!(
                    if suggest {
                        matches!(name, "title" | "why" | "ask" | "link")
                    } else {
                        matches!(name, "bot" | "every")
                    },
                    "オプションを確認してください"
                );
                let value = iter
                    .next()
                    .filter(|t| !t.starts_with("--") && !t.trim().is_empty())
                    .context("オプションの値がありません")?;
                if name == "bot" {
                    ("botId", profile_cli::resolve_bot(db, value)?)
                } else {
                    (name, json!(value))
                }
            }
        };
        ensure!(
            p.get(key).is_none(),
            "同じ設定に複数のオプションを指定できません"
        );
        p[key] = val;
    }
    if suggest {
        for field in ["title", "ask", "why"] {
            p.field(field, 8000)?;
        }
    }
    Ok(p)
}

pub(crate) fn claim(db: &Store, c: &V, mid: i64) -> Result<String> {
    let run=db.one("SELECT session FROM current_looks WHERE message=? AND chat=? AND bot=? AND delivery='running'",
        params![mid,c["id"],c["bot"]])?;
    let session = run.s("session");
    let token = c.field("token", 256)?;
    let scope = json!([&db.root, c["bot"], c["id"], session, mid, token]);
    Ok(format!("look:{session}.{}", hash(&scope.to_string())))
}

pub(super) fn verify(db: &Store, token: &str) -> Result<String> {
    let id = token
        .strip_prefix("look:")
        .and_then(|v| v.split_once('.'))
        .context("見回りの実行元を確認してください")?
        .0;
    let src = source(db, id)?;
    let c = db.chat(src.s("chat"))?;
    db.ready(&c)?;
    ensure!(
        claim(db, &c, src.n("id"))? == token
            && db.has(
                "SELECT 1 FROM look_runs WHERE message=? AND sent IS NOT NULL",
                [src.n("id")]
            )?,
        "見回りが終了したか実行元が変わりました"
    );
    Ok(id.to_owned())
}

fn submit(db: &Store, token: &str, args: &V) -> Result<V> {
    let id = verify(db, token)?;
    let mut input = json!({"callerSessionId":id});
    for field in ["title", "why", "ask", "link"] {
        if let Some(value) = args.get(field) {
            input[field] = value.clone();
        }
    }
    call_owner(db, "bots.suggest", input)
}

pub(crate) fn run(db: &Store, args: &[String], token: Option<&str>, suggest: bool) -> Result<V> {
    let p = flags(db, args, suggest)?;
    let out = if suggest {
        submit(db, token.context("見回り実行中だけ提案できます")?, &p)?
    } else {
        call_local(db, "bots.lookAround.set", p.clone(), token)?
    };
    if p.yes("json") {
        return Ok(out);
    }
    if suggest {
        println!("Suggested: {}", out["suggestion"].s("title"));
    } else {
        println!("{}", out.s("change"));
    }
    Ok(V::Null)
}

pub(crate) fn response(db: &Store, token: &str, req: &V) -> V {
    let id = &req["id"];
    let result = match req.s("method") {
        "initialize" => json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},
            "serverInfo":{"name":"pod_look","version":env!("CARGO_PKG_VERSION")}}),
        "ping" => json!({}),
        "tools/list" => {
            json!({"tools":[{"name":"suggest","description":"Save one suggestion for this look.",
            "inputSchema":{"type":"object","properties":{"title":{"type":"string","maxLength":80},
            "why":{"type":"string","maxLength":400},"ask":{"type":"string","maxLength":2000},
            "link":{"type":"string","maxLength":2048}},"required":["title","why","ask"],"additionalProperties":false}},connector::spec(),reads::spec()]})
        }
        "tools/call" if matches!(req["params"].s("name"),"connector_act"|"query")=>{
            let run=if req["params"]["name"]=="query" {reads::query} else {connector::query};
            let result=run(db,token,&req["params"]["arguments"]);
            let failed=result.is_err();
            let text=result.map(|v|v.to_string()).unwrap_or_else(|_|"look_around_reads_only".into());
            json!({"isError":failed,"content":[{"type":"text","text":text}]})
        }
        "tools/call" if req["params"]["name"] == "suggest" => {
            let result = submit(db, token, &req["params"]["arguments"]);
            let failed = result.is_err();
            let text = match result {
                Ok(v) => v["suggestion"].to_string(),
                Err(e) => e.to_string(),
            };
            json!({"isError":failed,"content":[{"type":"text","text":text}]})
        }
        _ => {
            return json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}});
        }
    };
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

pub(crate) fn serve(db: &Store, token: &str) -> Result<V> {
    let mut stream = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let mut line = String::new();
        if std::io::Read::take(&mut stream, 65537).read_line(&mut line)? == 0 {
            break;
        }
        ensure!(line.len() <= 65536, "入力が長すぎます");
        let input = serde_json::from_str::<V>(&line)?;
        if input.get("id").is_none() {
            continue;
        }
        writeln!(output, "{}", response(db, token, &input))?;
        output.flush()?;
    }
    Ok(V::Null)
}
