// Read-only preflight before recording any card. Keep hc calls outside write transactions.
use super::*;

pub(crate) fn choices(db: &Store, name: &V) -> Result<V> {
    let mut result = catalog::choices(db, &json!({"proposedName":name}))?;
    if result["offer"].yes("botsEnabled") && !result["offer"].yes("nameTaken") {
        let agents = catalog::choices(db, &V::Null)?;
        result["agents"] = agents["agents"].clone();
        result["unavailable"] = agents["unavailable"].clone();
    }
    result["environmentId"] = json!(servers::identity(db)?);
    result["offer"]["podProtocol"] = json!(1);
    Ok(result)
}

pub(crate) fn available(options: &V, agent: &str) -> Result<()> {
    let agent = if agent == "agy" { "antigravity" } else { agent };
    ensure!(
        options["offer"]["podProtocol"] == 1 && options["offer"].yes("botsEnabled"),
        "作成先の Pod を更新し、Bots を有効にしてください"
    );
    ensure!(
        !options["offer"].yes("nameTaken"),
        "作成先に同じ名前のボットがあります"
    );
    ensure!(
        options["agents"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|x| x == agent))
            && options["unavailable"][agent].is_null(),
        "作成先でこの Agent を利用できません"
    );
    Ok(())
}

// The owner may be relaying between two other machines. Validate each
// selected registration on the machine that actually owns the registry.
pub(crate) fn verify_routes(db: &Store, bindings: &V) -> Result<Vec<V>> {
    let rows = bindings
        .as_array()
        .context("登録した作成先を確認してください")?;
    ensure!((1..=2).contains(&rows.len()), "作成先を選び直してください");
    let mut selected = Vec::new();
    for chosen in rows {
        let mut current = servers::lookup(db, chosen.field("environmentId", 128)?)?;
        ensure!(
            chosen["core"] == current["core"] && chosen["binding"] == hash(&current.to_string()),
            "登録先が変更されました。提案を開き直してください"
        );
        ensure!(
            !selected
                .iter()
                .any(|s: &V| s["environmentId"] == chosen["environmentId"]),
            "提案の接続先が重複しています"
        );
        runtime_matches(&chosen["runtime"], &chosen["runtime"])?;
        current["offerRuntime"] = chosen["runtime"].clone();
        selected.push(current);
    }
    Ok(selected)
}

pub(crate) fn runtime_matches(expected: &V, current: &V) -> Result<()> {
    ensure!(
        expected == current
            && (expected == &json!({"kind":"direct"})
                || expected["kind"] == "listener" && !expected.s("id").is_empty()),
        "offer_runtime_changed 実行先の接続が変わりました。提案を開き直してください"
    );
    Ok(())
}

pub(crate) fn bindings(db: &Store) -> Result<V> {
    let mut bindings = json!({});
    for row in db.rows("SELECT id AS environmentId,machine,core,name,cli,enabled,created FROM pod_servers WHERE enabled=1",[])? {
        bindings[row.s("environmentId")]=json!(hash(&row.to_string()));
    }
    Ok(bindings)
}

fn route(db: &Store, selector: &str) -> Result<V> {
    let rows = db.rows(
        "SELECT id AS environmentId,machine,core,name,cli,enabled,created FROM pod_servers
        WHERE id=?1 OR name=?1 ORDER BY id=?1 DESC",
        [selector],
    )?;
    let target = rows.first().context("登録済みの実行先を選んでください")?;
    ensure!(
        rows.len() == 1 || target["environmentId"] == selector,
        "同名の実行先があります。ID を指定してください"
    );
    ensure!(
        target.yes("enabled")
            && !target.s("core").is_empty()
            && target["environmentId"] != servers::identity(db)?,
        "この実行先に接続できません"
    );
    Ok(target.clone())
}

fn session(db: &Store, c: &V, p: &V) -> Result<()> {
    rooms::verify_origin(db, p)?;
    db.ready(c)?;
    // Peer questions have role owner but are still remote input. Check the opener
    // and every item folded into its turn, including CLI calls outside act().
    ensure!(!db.has("SELECT 1 FROM messages m WHERE m.chat=?1 AND m.delivery='running' AND
        (m.role!='owner' OR m.source IS NOT NULL OR coalesce(m.purpose,'') NOT IN ('','owner','task')
         OR EXISTS(SELECT 1 FROM turn_inputs t JOIN messages i ON i.id=t.message WHERE t.opener=m.id AND
            (i.role!='owner' OR i.source IS NOT NULL OR coalesce(i.purpose,'') NOT IN ('','owner','task'))))",
        [c.s("id")])?,"本人の依頼だけに使えます");
    ensure!(
        [
            "phone",
            "agentId",
            "viewerChat",
            "workerItem",
            "botToken",
            "localCaller",
            "caller",
            "teammate",
            "shareViewer",
            "teammateId",
            "pluginId",
            "shared",
            "plugin",
            "pairedDeviceId",
            "mascot",
            "destination",
            "onClient"
        ]
        .iter()
        .all(|k| p[*k].is_null())
            && !c.s("bot").starts_with("project:")
            && c["kind"] != "worker"
            && !context::github_chat(db, c.s("id"))?,
        "ボットの会話で提案してください"
    );
    ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running' AND purpose IN ('look','tidy')",
        [c.s("id")])?,"見回り中は提案できません");
    Ok(())
}

pub(crate) fn launch(db: &Store, c: &V, p: &V) -> Result<String> {
    ensure!(
        matches!(c.s("kind"), "home" | "chat") && c["room"].is_null(),
        "本人との個別チャットで提案してください"
    );
    let mut agent = if p["agent"].is_null() {
        db.bot(c.s("bot"))?.s("agent").to_owned()
    } else {
        p.field("agent", 64)?.to_owned()
    };
    if agent == "antigravity" {
        agent = "agy".into();
    }
    provider::validate(&agent)?;
    let launch = &p["launch"];
    let options = &launch["options"];
    ensure!(
        (launch.is_null() || launch.is_object()) && (options.is_null() || options.is_object()),
        "起動設定を確認してください"
    );
    for (v, key, n) in [
        (launch, "model", 160),
        (options, "effort", 64),
        (options, "reasoning_effort", 64),
    ] {
        if v.get(key).is_some() {
            let choice = v.field(key, n)?;
            ensure!(
                !choice.trim_start().starts_with('-') && !choice.chars().any(char::is_control),
                "起動設定を確認してください"
            );
        }
    }
    if agent == "pi"
        && let Some(value) = launch["model"].as_str()
    {
        ensure!(
            value
                .split_once('/')
                .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty()),
            "Pi のモデルは provider/id で指定してください"
        );
    }
    Ok(agent)
}

pub(crate) fn prepare(db: &Store, c: &V, p: &V) -> Result<V> {
    session(db, c, p)?;
    if p["on"].is_null() {
        return Ok(V::Null);
    }
    ensure!(
        p["worktrees"].is_null(),
        "--on と --worktree は併用できません"
    );
    let agent = launch(db, c, p)?;
    let name = p.field("name", 256)?;
    ensure!(
        name.encode_utf16().count() <= 64 && !name.chars().any(char::is_control),
        "担当名を確認してください"
    );
    p.field("purpose", 4000)?;
    let on = p.field("on", 200)?;
    let target = route(db, on)?;
    let status = servers::send(
        &target,
        "peer.identity",
        json!({"withRoot":true,"offer":true}),
    )?;
    ensure!(
        status["environmentId"] == target["environmentId"] && status["createProtocol"] == 1,
        "作成先を確認し、Pod を更新してください"
    );
    ensure!(route(db, on)? == target, "接続先が変更されました");
    let root = status.field("root", 32768)?;
    let options = rpc::machines::send_checked(
        &target,
        "bots.agentChoices",
        json!({"proposedName":name,"podOffer":true,
        "expectedEnvironment":target["environmentId"],"expectedRoot":root}),
    )?;
    ensure!(
        route(db, on)? == target
            && options["environmentId"] == target["environmentId"]
            && options["offer"]["podProtocol"] == 1
            && options["offer"].yes("botsEnabled"),
        "接続先、Pod の版、Bots 設定を確認してください"
    );
    if !options["offer"].yes("nameTaken") {
        available(&options, &agent)?;
    }
    Ok(
        json!({"target":target,"agent":agent,"nameTaken":options["offer"]["nameTaken"],
        "destination":{"installationId":target["environmentId"],"label":target["name"],
            "revision":hash(&target.to_string()),"rootHash":hash(root)}}),
    )
}

pub(crate) fn append(db: &Store, c: &V, p: &V, prepared: &V) -> Result<V> {
    let current = db.chat(c.s("id"))?;
    session(db, &current, p)?;
    ensure!(
        current["bot"] == c["bot"]
            && current["token"] == c["token"]
            && current["session"] == c["session"],
        "提案元の会話が変わりました"
    );
    if prepared.is_null() {
        return catalog::propose(db, &current, p);
    }
    ensure!(
        route(db, p.s("on"))? == prepared["target"]
            && launch(db, &current, p)? == prepared["agent"],
        "提案の実行先が変わりました"
    );
    if prepared.yes("nameTaken") {
        return Ok(json!({"offered":false,"message":"作成先に同名のボットがあります"}));
    }
    catalog::propose_at(db, &current, p, &prepared["destination"])
}

pub(crate) fn publish(db: &Store, p: &V, claim: Option<&str>) -> Result<V> {
    let c = if let Some(token) = claim {
        let c = profile_cli::caller(db, token)?;
        ensure!(
            p["callerSessionId"].is_null()
                || arguments::chat(db, p.s("callerSessionId"))? == c["id"],
            "別の会話には提案できません"
        );
        c
    } else {
        let id = arguments::chat(db, p.field("callerSessionId", 300)?)?;
        db.chat(id.as_str().context("会話を確認してください")?)?
    };
    let prepared = prepare(db, &c, p)?;
    let out = db.tx(true, || append(db, &c, p, &prepared))?;
    if out.yes("offered") {
        db.signal()?;
    }
    Ok(out)
}

pub(crate) fn flags(db: &Store, actor: &V, args: &[String]) -> Result<V> {
    let mut p = json!({});
    let mut work = vec![];
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let key = arg
            .strip_prefix("--")
            .context("-- でオプションを指定してください")?;
        ensure!(
            key == "worktree" || p.get(key).is_none(),
            "同じオプションを複数回指定できません"
        );
        if matches!(key, "offer" | "json") {
            p[key] = json!(true);
            continue;
        }
        ensure!(
            matches!(
                key,
                "name"
                    | "purpose"
                    | "watches"
                    | "does"
                    | "reports"
                    | "agent"
                    | "model"
                    | "effort"
                    | "template"
                    | "on"
                    | "worktree"
            ),
            "オプションを確認してください　--{key}"
        );
        let value = args.next().context("オプションの値がありません")?.trim();
        ensure!(
            !value.is_empty() && !value.starts_with("--"),
            "値を指定してください　--{key}"
        );
        if key == "worktree" {
            work.push(value);
        } else {
            p[key] = json!(value);
        }
    }
    ensure!(
        p.yes("offer"),
        "作成は本人が行います。--offer で提案してください"
    );
    ensure!(
        work.is_empty() || p["on"].is_null(),
        "--on と --worktree は併用できません"
    );
    if let Some(agent) = p["agent"].as_str() {
        provider::validate(if agent == "antigravity" { "agy" } else { agent })?;
    }
    if p["template"].is_string() {
        let mut defaults = json!({"fromTemplate":{"id":p["template"]}});
        catalog::template(&mut defaults)?;
        defaults
            .field("templateName", 256)
            .context("テンプレートを確認してください")?;
        p["templateId"] = p["template"].clone();
        if p["name"].is_null() {
            p["name"] = defaults["templateName"].clone();
        }
        for k in ["purpose", "watches", "does", "reports"] {
            if p[k].is_null() && !defaults["seed"].s(k).is_empty() {
                p[k] = defaults["seed"][k].clone();
            }
        }
    }
    p.field("name", 256)?;
    p.field("purpose", 4000)?;
    if p["model"].is_string() {
        p["launch"]["model"] = p["model"].take();
    }
    if p["effort"].is_string() {
        p["launch"]["options"]["effort"] = p["effort"].take();
    }
    if !work.is_empty() {
        let mut rows = Vec::new();
        for key in work {
            let mut found = db.rows(
                "SELECT coalesce(w.space,w.chat) AS id,c.title AS name FROM workspaces w
                JOIN chats c ON c.id=w.chat WHERE c.bot=?1 AND c.closed=0
                AND (w.space=?2 OR w.chat=?2 OR w.folder=?2 OR c.title=?2)",
                params![actor["bot"], key],
            )?;
            ensure!(
                found.len() == 1 && !rows.contains(&found[0]),
                "自分の作業場所を重複なく指定してください"
            );
            rows.push(found.remove(0));
        }
        p["worktrees"] = catalog::hand_off(&json!(rows))?;
    }
    p["callerSessionId"] = actor["id"].clone();
    Ok(p)
}
