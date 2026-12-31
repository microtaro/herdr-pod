// The CLI never accepts a caller identity flag. A write uses the same live
// claim and the same transaction as an agent calling the local JSON method.
use super::*;

fn status(value: &str) -> Result<&str> {
    Ok(match value.trim() {
        "in-progress" | "in_progress" => "working",
        "needs-you" | "needs_you" => "needs_you",
        s @ ("done" | "canceled" | "waiting" | "planned") => s,
        _ => bail!("invalid_argument: --status を確認してください"),
    })
}

pub(crate) fn parse(args: &[String]) -> Result<(String, V)> {
    let cmd = args
        .first()
        .context("仕事の操作を指定してください")?
        .as_str();
    let words = match cmd {
        "add" => "title description done-means status link for chat",
        "set" => {
            "id expected-version title description done-means status note reason force ask option recommended multi comment file"
        }
        "list" => "bot status all here everyone chat link limit cursor",
        "show" => "id after",
        "link" => "id ref",
        "reassign" => "id to expected-version chat note",
        "comment" => "id text file",
        "done" => "id note reason force",
        "cancel" => "id reason force",
        _ => bail!("仕事の操作を確認してください"),
    };
    let mut flags = args.iter().skip(1);
    let mut p = json!({});
    let mut questions = Vec::<V>::new();
    while let Some(token) = flags.next() {
        let flag = token
            .strip_prefix("--")
            .context("-- から始まるオプションを指定してください")?;
        let (name, attached) = flag
            .split_once('=')
            .map_or((flag, None), |(k, v)| (k, Some(v)));
        let base = name.strip_suffix("-file").unwrap_or(name);
        ensure!(
            name == "json"
                || (words.split_whitespace().any(|w| w == base)
                    && (base == name
                        || matches!(
                            base,
                            "description" | "done-means" | "comment" | "note" | "reason" | "text"
                        ))),
            "invalid_argument: --{name} は指定できません"
        );
        if matches!(
            name,
            "multi" | "json" | "force" | "all" | "here" | "everyone"
        ) {
            ensure!(
                attached.is_none(),
                "invalid_argument: --{name} に値は不要です"
            );
            if name == "multi" {
                questions
                    .last_mut()
                    .context("--ask の後に --multi を指定してください")?["multi"] = json!(true);
            } else if name != "json" {
                p[name] = json!(true);
            }
            continue;
        }
        let raw = if let Some(v) = attached {
            v
        } else {
            flags
                .next()
                .filter(|v| !v.starts_with("--"))
                .with_context(|| format!("--{name} に値が必要です"))?
                .as_str()
        };
        let content;
        let value = if base != name {
            use std::io::Read;
            content = {
                let file = platform::read_regular(&env::current_dir()?.join(raw), false)?;
                let mut s = String::new();
                file.take(100001).read_to_string(&mut s)?;
                ensure!(s.len() <= 100000, "ファイルが大きすぎます");
                s
            };
            content.as_str()
        } else {
            raw
        };
        let key = match base {
            "id" => "item",
            "done-means" => "doneMeans",
            "for" => "forBot",
            "bot" => "botId",
            "expected-version" => "expectedVersion",
            "file" => "files",
            "ref" => "refs",
            "link" if cmd == "add" => "links",
            _ => base,
        };
        match key {
            "ask" => questions.push(json!({"prompt":value,"options":[]})),
            "option" | "recommended" => {
                let q = questions
                    .last_mut()
                    .context("--ask の後に指定してください")?;
                let opts = q["options"].as_array_mut().unwrap();
                if key == "option" {
                    let (label, detail) = value.split_once('|').unwrap_or((value, ""));
                    let mut opt = json!({"label":label.trim()});
                    if !detail.trim().is_empty() {
                        opt["detail"] = json!(detail.trim());
                    }
                    opts.push(opt);
                } else {
                    let n = value.parse::<usize>()?;
                    ensure!(
                        (1..=opts.len()).contains(&n),
                        "--recommended は直前の質問の選択肢を1から数えます"
                    );
                    q["recommended"] = json!(n - 1);
                }
            }
            "status" if cmd == "list" => {
                p["statuses"] = json!(value.split(',').map(status).collect::<Result<Vec<_>>>()?)
            }
            "status" => p["status"] = json!(status(value)?),
            "expectedVersion" | "limit" => {
                let n = value.parse::<i64>()?;
                ensure!(n > 0, "invalid_argument: --{name} は正整数です");
                p[key] = json!(n);
            }
            "links" | "refs" | "files" => {
                ensure!(!value.trim().is_empty(), "--{name} の値は空にできません");
                if p[key].is_null() {
                    p[key] = json!([]);
                }
                let v = if key == "files" {
                    json!(env::current_dir()?.join(value))
                } else {
                    json!(value)
                };
                p[key].as_array_mut().unwrap().push(v);
            }
            _ => p[key] = json!(value),
        }
    }
    if !matches!(cmd, "list" | "add") {
        p.field("item", 128)?;
    }
    if cmd == "reassign" {
        p.field("to", 128)?;
    }
    if cmd == "link" {
        ensure!(p["refs"].is_array(), "--ref を指定してください");
    }
    if cmd == "comment" && p["text"].is_null() {
        p["text"] = json!("");
    }
    if !questions.is_empty() {
        let mut ask = json!({"questions":questions});
        if let Some(context) = p["comment"].as_str() {
            ask["context"] = json!(context.trim());
        }
        p["comment"] = json!(normalize_ask(&ask)?.1);
        p["ask"] = ask;
    }
    Ok((format!("bots.items.{cmd}"), p))
}
fn statuses(row: &mut V) {
    for key in ["state", "status"] {
        if row[key] == "working" {
            row[key] = json!("in_progress");
        }
    }
}
pub(crate) fn run(db: &Store, args: &[String], claim: Option<&str>) -> Result<V> {
    let (method, mut p) = parse(args).context("invalid_argument")?;
    if !matches!(method.as_str(), "bots.items.list" | "bots.items.show") {
        ensure!(claim.is_some(), "担当のボットの会話から操作してください");
    }
    if let Some(bot) = p["botId"].as_str() {
        let key = bot.strip_prefix("bot:").unwrap_or(bot);
        p["botId"] = db.one(
            "SELECT id FROM bots WHERE archived=0 AND (id=?1 OR name=?1)",
            [key],
        )?["id"]
            .take();
    }
    let mut out = call_local(db, &method, p, claim)?;
    if out["item"].is_object() {
        statuses(&mut out["item"]);
    }
    for row in out["items"].as_array_mut().into_iter().flatten() {
        statuses(row);
    }
    for e in out["events"].as_array_mut().into_iter().flatten() {
        if !matches!(e.s("kind"), "status" | "made") {
            continue;
        }
        for k in ["status", "from", "to"] {
            if e["data"][k] == "working" {
                e["data"][k] = json!("in_progress");
            }
        }
    }
    if let Some(counts) = out["counts"].as_object_mut()
        && let Some(n) = counts.remove("working")
    {
        counts.insert("in_progress".into(), n);
    }
    Ok(out)
}
