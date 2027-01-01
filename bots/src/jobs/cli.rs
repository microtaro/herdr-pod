//! The plural command uses the same authorization, ownership and transaction
//! checks as the JSON operation. Never infer a bot from a different host.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
type Flags = BTreeMap<String, String>;
fn parse(args: &[String], verb: &str) -> Result<(Flags, Vec<String>)> {
    let mut args = args.iter().map(String::as_str);
    let mut flags = Flags::new();
    let mut on = vec![];
    while let Some(token) = args.next() {
        if verb=="watch-pr" && !token.starts_with('-') {
            ensure!(flags.insert("pr".into(),token.into()).is_none(), "PR は1件だけ指定してください");
            continue;
        }
        let raw = token
            .strip_prefix("--")
            .context("--オプション名 を指定してください")?;
        let (key, value) = raw
            .split_once('=')
            .map_or((raw, None), |(k, v)| (k, Some(v)));
        if key == "json" {
            ensure!(value.is_none(), "--json は値を取りません");
            flags.insert(key.into(), String::new());
            continue;
        }
        let allowed = match verb {
            "list" => matches!(key, "bot"),
            "trigger-options" => matches!(key, "source" | "bot"),
            "show" | "remove" | "run" => key == "id",
            "cancel-run" | "rerun" => matches!(key, "id" | "run"),
            "runs" => matches!(key, "id" | "limit" | "cursor"),
            "create" | "edit" | "watch-pr" => {
                matches!(
                    key,
                    "name"
                        | "prompt"
                        | "bot"
                        | "enabled"
                        | "disabled"
                        | "timezone"
                        | "agent"
                        | "model"
                        | "effort"
                        | "runs-in"
                        | "results-to"
                        | "grace"
                        | "missed-run-grace-minutes"
                        | "precheck"
                        | "precheck-timeout"
                ) || (verb == "watch-pr" && matches!(key, "pr" | "for"))
                    || (verb != "watch-pr"
                        && matches!(key, "trigger" | "schedule" | "time" | "day" | "on"))
                    || (verb == "edit" && key == "id")
                    || key == "by"
                    || (verb != "edit" && key == "item")
                    || (verb != "watch-pr" && key == "once")
            }
            _ => false,
        };
        ensure!(allowed, "この操作では --{key} は使えません");
        let value = if matches!(key, "once" | "enabled" | "disabled") {
            ensure!(value.is_none(), "--{key} は値を取りません");
            ""
        } else {
            let v = value
                .or_else(|| args.next().filter(|v| !v.starts_with("--")))
                .with_context(|| format!("--{key} の値を指定してください"))?;
            ensure!(
                key == "precheck" || !v.trim().is_empty(),
                "--{key} の値が空です"
            );
            v
        };
        if key == "on" {
            on.push(value.to_owned());
        } else {
            ensure!(
                flags.insert(key.into(), value.to_owned()).is_none(),
                "--{key} が重複しています"
            );
        }
    }
    ensure!(
        !(flags.contains_key("enabled") && flags.contains_key("disabled")),
        "有効か無効の片方だけを指定してください"
    );
    Ok((flags, on))
}
fn duration(raw: &str) -> Result<i64> {
    let re = regex::Regex::new(r"(?i)^(?:([0-9]+)h)?(?:([0-9]+)m)?$")?;
    let cap = re
        .captures(raw.trim())
        .context("期間は 2h または 1h30m のように指定してください")?;
    let n = |i| -> Result<i64> { Ok(cap.get(i).map_or("0", |s| s.as_str()).parse()?) };
    let minutes = n(1)?.saturating_mul(60).saturating_add(n(2)?);
    ensure!(
        (1..=365 * 1440).contains(&minutes),
        "期間は1分から365日です"
    );
    Ok(minutes * 60000)
}
fn condition(raw: &str) -> Result<V> {
    let mut words = vec![];
    let mut part = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in raw.chars() {
        if escaped {
            part.push(c);
            escaped = false;
        } else if c == '\\' && quoted {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if c.is_whitespace() && !quoted {
            if !part.is_empty() {
                words.push(std::mem::take(&mut part));
            }
        } else {
            part.push(c)
        }
    }
    ensure!(!quoted && !escaped, "引用符を閉じてください");
    if !part.is_empty() {
        words.push(part)
    }
    let kind = words
        .first()
        .and_then(|s| s.strip_prefix("github."))
        .filter(|s| filters::EVENTS.contains(s))
        .context("GitHub イベントを指定してください")?;
    let mut rule = json!({"source":"github","event":kind});
    let mut seen = BTreeSet::new();
    for word in &words[1..] {
        let (k, v) = word
            .split_once('=')
            .context("イベント条件は 名前=値 の形式で指定してください")?;
        let v = v.trim();
        ensure!(
            !v.is_empty() && seen.insert(k),
            "空の条件または重複する条件です"
        );
        match k {
            "in" | "from" | "except" => {
                let mut values = BTreeSet::new();
                for val in v.split(',').map(str::trim) {
                    ensure!(!val.is_empty(), "空の条件です");
                    if val == "me" && k != "in" {
                        ensure!(
                            k == "from" && kind == "pr_opened",
                            "from=me は pr_opened 専用です"
                        );
                        rule["fromOwner"] = json!(true);
                    } else {
                        values.insert(val);
                    }
                }
                if !values.is_empty() {
                    rule[if k == "except" { "exceptFrom" } else { k }] = json!(values);
                }
            }
            "contains" => rule["textContains"] = json!(v),
            "subject" => rule["subject"] = json!(filters::pr(v)?),
            "label" | "run" => rule[k] = json!(v),
            _ => bail!("未対応のイベント条件です"),
        }
    }
    if let Some(url) = rule["run"].as_str().filter(|s| s.contains('/')) {
        let re = regex::Regex::new(
            r"^https://github\.com/([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)/actions/runs/([0-9]{1,20})/?$",
        )?;
        let cap = re
            .captures(url)
            .context("試行番号を含まない GitHub Actions の実行リンクを指定してください")?;
        let repo = cap[1].to_ascii_lowercase();
        ensure!(
            rule["in"].is_null()
                || rule["in"]
                    .as_array()
                    .is_some_and(|a| a.len() == 1
                        && a[0].as_str().is_some_and(|n| repo.eq_ignore_ascii_case(n))),
            "リンクとリポジトリが異なります"
        );
        rule["run"] = json!(&cap[2]);
        rule["in"] = json!([repo]);
    }
    rule["id"] = json!(hash(&rule.to_string()));
    Ok(rule)
}
fn plan(flags: &Flags, on: &[String], edit: bool, p: &mut V) -> Result<()> {
    let f = |k: &str| flags.get(k).map(String::as_str);
    ensure!(
        f("trigger").is_none() || f("schedule").is_none(),
        "開始条件を一つ指定してください"
    );
    let trigger = f("trigger").or_else(|| f("schedule"));
    if !on.is_empty() {
        ensure!(
            edit || trigger.is_none(),
            "作成時はイベントと予定を別の自動化に分けてください"
        );
        let mut ids = BTreeSet::new();
        let mut values = vec![];
        for raw in on {
            if raw == "none" {
                ensure!(
                    edit && on.len() == 1,
                    "none とほかのイベントを併用できません"
                );
                continue;
            }
            let rule = condition(raw)?;
            if ids.insert(rule.s("id").to_owned()) {
                values.push(rule);
            }
        }
        p["on"] = json!(values);
    }
    let preset = matches!(trigger, Some("weekly" | "weekdays" | "daily"));
    ensure!(
        (f("time").is_none() || preset) && (f("day").is_none() || trigger == Some("weekly")),
        "時刻または曜日を使える頻度を選んでください"
    );
    if !edit && trigger.is_none() || trigger == Some("none") {
        ensure!(
            (edit || !on.is_empty() || p["once"].is_object()) && trigger.is_none_or(|_| edit),
            "開始条件が必要です"
        );
        p["rrule"] = json!("FREQ=DAILY;BYHOUR=0;BYMINUTE=0");
        p["dtstart"] = json!(filters::NEVER);
    } else if let Some(rule) = trigger {
        ensure!(p["once"].is_null(), "単発と定期指定は併用できません");
        p["dtstart"] = json!(now());
        p["rrule"] = if preset {
            let re = regex::Regex::new(r"^([01]?[0-9]|2[0-3]):([0-5][0-9])$")?;
            let cap = re
                .captures(f("time").unwrap_or("09:00"))
                .context("時刻は HH:MM で指定してください")?;
            let day = match rule {
                "weekly" => {
                    let day = f("day").unwrap_or("1");
                    ensure!(day.len() == 1 && day.parse::<u8>()? <= 6, "曜日は0〜6です");
                    day
                }
                "weekdays" => "1-5",
                _ => "*",
            };
            json!(format!("{} {} * * {day}", &cap[2], &cap[1]))
        } else if rule == "hourly" {
            json!("0 * * * *")
        } else {
            json!(rule)
        };
    }
    Ok(())
}

fn bot(db: &Store, key: &str) -> Result<V> {
    let rows = db.rows(
        "SELECT id FROM bots WHERE id=?1 OR name=?1 COLLATE NOCASE",
        [key],
    )?;
    ensure!(
        rows.len() == 1,
        "このホストのボットを一意に指定してください"
    );
    db.bot(rows[0].s("id"))
}
pub(crate) fn run(db: &Store, args: &[String], claim: Option<&str>) -> Result<V> {
    let verb = args
        .first()
        .context("自動化の操作を指定してください")?
        .as_str();
    let (flags, mut on) = parse(&args[1..], verb)?;
    let f = |k: &str| flags.get(k).map(String::as_str);
    let call = |op: &str, p: V| call_local(db, op, p, claim);
    let mut params = json!({});
    if let Some(raw) = f("id") {
        let id = raw.parse::<i64>()?;
        ensure!(id > 0, "予定 ID を確認してください");
        params["id"] = json!(id);
    }
    if verb == "trigger-options" {
        ensure!(
            f("source") == Some("github"),
            "--source github を指定してください"
        );
        let mut out = json!({"events":filters::EVENTS,"guide":"github.comment subject=owner/repo#123。同期は登録済みの GitHub 連携のみ。"});
        if let Some(key) = f("bot") {
            let b = bot(db, key)?;
            if let Some(token) = claim {
                ensure!(
                    profile_cli::caller(db, token)?["bot"] == b["id"],
                    "別のボットを照会できません"
                );
            }
            out["events"] = json!(filters::LOCAL);
            out["connected"] = json!(
                db.features()?.github
                    && db.has(
                        "SELECT 1 FROM github_routes WHERE bot=? AND enabled=1",
                        [b.s("id")]
                    )?
            );
        }
        return Ok(out);
    }
    if verb == "list" {
        if let Some(key) = f("bot") {
            params["bot"] = bot(db, key)?["id"].clone();
        }
        return call("automation.list", params);
    }
    if verb == "runs" {
        for k in ["limit", "cursor"] {
            if let Some(raw) = f(k) {
                let n = raw.parse::<i64>()?;
                ensure!(n > 0, "正の整数を指定してください");
                params[k] = json!(n);
            }
        }
        return call("automation.runs", params);
    }
    let edit = verb == "edit";
    let current = if edit || matches!(verb, "show" | "run" | "cancel-run" | "remove" | "rerun") {
        ensure!(params["id"].is_number(), "--id が必要です");
        let shown = call("automation.show", params.clone())?;
        if verb == "show" {
            return Ok(shown);
        }
        params["expectedOwner"] = shown["owner"].clone();
        params["expectedVersion"] = shown["job"]["version"].clone();
        if matches!(verb, "cancel-run" | "rerun") {
            params["runId"] = json!(
                f("run")
                    .context("--run を指定してください")?
                    .parse::<i64>()?
            );
            return call(
                if verb == "rerun" {
                    "automation.rerun"
                } else {
                    "automation.cancelRun"
                },
                params,
            );
        }
        if verb == "remove" {
            return call("automation.delete", params);
        }
        if verb == "run" {
            return call("automation.runNow", params);
        }
        shown["automation"].clone()
    } else {
        ensure!(
            matches!(verb, "create" | "watch-pr"),
            "自動化の操作名を確認してください"
        );
        V::Null
    };
    let mut patch = json!({});
    if edit
        && f("name").is_some()
        && flags
            .keys()
            .all(|k| matches!(k.as_str(), "id" | "json" | "name"))
        && on.is_empty()
    {
        params["updates"] = json!({"name":f("name")});
        return call("automation.update", params);
    }
    let b = bot(
        db,
        f("bot")
            .or(current["bot"]["botId"].as_str())
            .context("--bot が必要です")?,
    )?;
    if let Some(token) = claim {
        let id = token.split_once('.').context("会話を確認してください")?.0;
        let caller = db.chat(id)?;
        ensure!(
            arguments::session_claim(&caller).as_deref() == Some(token)
                && caller.n("pid") > 0
                && runtime::terminal(&caller)?
                && caller["bot"] == b["id"]
                && matches!(caller.s("kind"), "home" | "chat" | "auto" | "group"),
            "担当のボットを指定してください"
        );
        db.ready(&caller)?;
    }
    let mut target = if current["bot"].is_object() {
        current["bot"].clone()
    } else {
        json!({"resultsTo":"chat","runsIn":"new"})
    };
    if edit && b["id"] != target["botId"] {
        target.as_object_mut().unwrap().remove("chat");
    }
    target["botId"] = b["id"].clone();
    if let Some(zone) = f("timezone") {
        patch["timezone"] = json!(zone);
        patch["timezoneExplicit"] = json!(true);
    }
    if let Some(name) = f("name") {
        patch["name"] = json!(name);
    }
    if let Some(text) = f("prompt") {
        patch["prompt"] = json!(text);
    }
    ensure!(
        f("grace").is_none() || f("missed-run-grace-minutes").is_none(),
        "猶予時間が重複しています"
    );
    if let Some(n) = f("missed-run-grace-minutes").or(f("grace")) {
        let minutes = n.parse::<i64>()?;
        ensure!(minutes >= 0, "猶予時間を確認してください");
        patch["missedRunGraceMinutes"] = json!((minutes != 0).then_some(minutes));
    }
    let attach = if let Some(raw) = f("item") {
        let item = items::resolve(db, raw)?;
        let row=db.one("SELECT revision FROM items WHERE id=? AND bot=? AND personal=0 AND state NOT IN ('done','canceled')",
            params![item,b["id"]]).context("このボットが担当中の仕事を指定してください")?;
        Some((item, row.n("revision")))
    } else {
        None
    };
    if f("enabled").is_some() || f("disabled").is_some() {
        patch["enabled"] = json!(f("disabled").is_none());
    }
    let once = f("once").is_some() || verb == "watch-pr";
    ensure!(once || f("by").is_none(), "--by には --once が必要です");
    if once {
        patch["once"] = json!({});
        if !edit {
            target["runsIn"] = json!("chat");
        }
        if let Some(by) = f("by") {
            let zone = f("timezone").unwrap_or_else(|| {
                if current.yes("timezoneExplicit") { current.s("timezone") } else { "" }
            });
            let deadline = schedule::deadline(by, zone)?;
            ensure!(deadline > now(), "期限には未来の日時を指定してください");
            patch["once"]["by"] = json!(deadline);
        }
    }
    if verb == "watch-pr" {
        ensure!(
            f("by").is_none() || f("for").is_none(),
            "期限か期間のどちらかを指定してください"
        );
        if f("by").is_none() {
            patch["once"]["by"] = json!(now() + duration(f("for").unwrap_or("2h"))?);
        }
        let pr = filters::pr(f("pr").context("--pr を指定してください")?)?;
        if f("name").is_none() {
            patch["name"] = json!(format!("PR {pr}"));
        }
        let prompt = f("prompt").unwrap_or("確認が必要な点を報告してください");
        patch["prompt"] = json!(format!(
            "{prompt}\n\n期限が先に来た場合も {pr} の状態、競合、CI、未解決のレビューを gh で再確認してください。"
        ));
        for event in [
            "pr_conflicted",
            "pr_merged",
            "pr_closed",
            "review",
            "review_comment",
            "comment",
            "ci_finished",
        ] {
            on.push(format!("github.{event} subject={pr}"));
        }
    }
    plan(&flags, &on, edit, &mut patch)?;
    if let Some(raw) = f("runs-in") {
        target.as_object_mut().unwrap().remove("chat");
        if let Some(id) = raw.strip_prefix("chat:") {
            target["runsIn"] = json!("chat");
            target["chat"] = json!({"sessionId":text(id,300)?});
        } else {
            ensure!(
                matches!(raw, "chat" | "new"),
                "実行先は new、chat または chat:ID です"
            );
            target["runsIn"] = json!(raw);
        }
    } else if !edit {
        patch["runsInDefault"] = json!(true);
    }
    if let Some(to) = f("results-to") {
        target["resultsTo"] = json!(to);
    }
    let pinned = target["agentSetup"].is_null()
        && f("agent").is_none()
        && (f("model").is_some() || f("effort").is_some());
    if f("agent") == Some("bot") {
        ensure!(
            f("model").is_none() && f("effort").is_none(),
            "bot とモデルや推論量は併用できません"
        );
        target.as_object_mut().unwrap().remove("agentSetup");
    } else if f("agent").is_some() || f("model").is_some() || f("effort").is_some() {
        let agent = f("agent")
            .or(target["agentSetup"]["agent"].as_str())
            .unwrap_or(b.s("agent"))
            .to_owned();
        if target["agentSetup"]["agent"].as_str().map(launch::local) != Some(launch::local(&agent)) {
            let following = target["agentSetup"].is_null();
            target["agentSetup"] = json!({"agent":agent});
            if following && launch::local(&agent) == launch::local(b.s("agent")) {
                // Pin only the visible launch choices. Permissions are never
                // inherited into a dedicated automation configuration.
                if !b.s("model").is_empty() {
                    target["agentSetup"]["launch"]["model"] = b["model"].clone();
                }
                if !b.s("effort").is_empty() {
                    target["agentSetup"]["launch"]["options"]["effort"] = b["effort"].clone();
                }
            }
        }
        if let Some(model) = f("model") {
            target["agentSetup"]["launch"]["model"] = json!(model);
        }
        if let Some(effort) = f("effort") {
            target["agentSetup"]["launch"]["options"]["effort"] = json!(effort);
        }
    }
    if !edit {
        patch["agentId"] = target["agentSetup"]
            .get("agent")
            .unwrap_or(&b["agent"])
            .clone();
    }
    if !edit || current["bot"] != target {
        patch["bot"] = target;
    }
    let mut precheck = vec![];
    for key in ["precheck", "precheck-timeout"] {
        if let Some(value) = f(key) {
            precheck.push(format!("--{key}={value}"));
        }
    }
    precheck_flags("automation.create", &mut patch, &precheck)?;
    let saved = if edit {
        params["updates"] = patch;
        call("automation.update", params)?
    } else {
        call("automation.create", patch)?
    };
    if let Some((item, revision)) = attach {
        let job = saved["job"]
            .as_i64()
            .context("登録した予定を確認できません")?;
        call("bots.items.link",json!({"item":item,"botId":b["id"],"expectedVersion":revision,"refs":[format!("automation:{job}")]}))
            .with_context(||format!("予定 #{job} は登録済みです。仕事との関連付けを確認してください"))?;
    }
    if pinned
        && edit
        && f("json").is_none()
        && let Ok(live) = db.bot(b.s("id"))
        && saved["automation"]["bot"]["agentSetup"]["agent"] == live["agent"]
    {
        eprintln!(
            "{} に固定しました。--agent bot でボットの設定に戻せます。",
            live.s("agent")
        );
    }
    Ok(saved)
}

pub(crate) fn authorize(db: &Store, op: &str, p: &mut V, actor: &V) -> Result<()> {
    db.ready(actor)?;
    ensure!(
        matches!(actor.s("kind"), "home" | "chat" | "group" | "auto"),
        "担当の会話から操作してください"
    );
    ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running' AND purpose IN ('look','tidy','github')",[actor.s("id")])?,"この会話からは自動化を変更できません");
    let owner = &actor["bot"];
    if op == "automation.list" {
        ensure!(
            p["botId"].is_null() || p["botId"] == *owner,
            "担当が異なります"
        );
        ensure!(p["bot"].is_null() || p["bot"] == *owner, "担当が異なります");
        p["bot"] = owner.clone();
        return Ok(());
    }
    if op != "automation.create" {
        let mut id = None;
        for key in ["id", "job", "automationId"] {
            if p[key].is_null() {
                continue;
            }
            let n = p[key]
                .as_i64()
                .or_else(|| p.s(key).parse().ok())
                .context("予定 ID を指定してください")?;
            ensure!(id.is_none_or(|v| v == n), "予定 ID が一致しません");
            id = Some(n);
        }
        let id = id.context("担当の予定 ID を指定してください")?;
        let row=db.one("SELECT s.version,s.definition FROM schedules s JOIN chats c ON c.id=s.chat WHERE s.id=? AND c.bot=? AND s.kind='normal'",params![id,owner])?;
        ensure!(
            definition(&row)?["bot"]["botId"] == *owner,
            "ボットの予定だけを操作できます"
        );
        ensure!(
            p["expectedVersion"].is_null() || p["expectedVersion"] == row["version"],
            "予定が変更されました"
        );
        p["expectedVersion"] = row["version"].clone();
    }
    if op == "automation.create" {
        ensure!(
            p["bot"]["botId"] == *owner,
            "担当のボットを指定してください"
        );
    }
    for obj in [&*p, &p["updates"]] {
        ensure!(
            obj["bot"].is_null() || obj["bot"]["botId"] == *owner,
            "担当のボットが異なります"
        );
        ensure!(
            obj["precheck"].is_null() && obj["caller"].is_null() && obj["botId"].is_null(),
            "実行元は変更できません"
        );
    }
    Ok(())
}
