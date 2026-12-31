//! Resolve a schedule against this store. Caller defaults apply once, when
//! creating it. Recheck the saved and the proposed seat under the write lock.
use super::*;

pub(super) fn precheck(saved: &V, patch: &V) -> Result<V> {
    if patch.is_null() {
        return Ok(V::Null);
    }
    ensure!(patch.is_object(), "事前チェックを確認してください");
    let timeout = match patch.get("timeoutSeconds") {
        Some(n) => n
            .as_i64()
            .filter(|v| (1..=600).contains(v))
            .context("事前チェックの上限は1〜600秒の整数です")?,
        None => saved["timeoutSeconds"].as_i64().unwrap_or(60),
    };
    let command = patch
        .get("command")
        .unwrap_or(&saved["command"])
        .as_str()
        .context("事前チェックのコマンドを指定してください")?
        .trim();
    if command.is_empty() {
        return Ok(V::Null);
    }
    Ok(json!({"command":text(command,16000)?,"timeoutSeconds":timeout}))
}

pub(super) fn authorize(db: &Store, chat: &V, caller: Option<&V>) -> Result<()> {
    if let Some(c) = caller {
        ensure!(
            !c.yes("closed") && matches!(c.s("kind"), "home" | "chat" | "group" | "auto"),
            "実行元の会話を確認してください"
        );
        ensure!(!db.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running' AND purpose IN ('look','tidy')",[c.s("id")])?,"確認中は読み取り専用です");
    }
    if chat["kind"] == "group" {
        ensure!(
            !chat.yes("closed") && rooms::active_group_room(db, chat.s("room"))?,
            "グループの席がありません"
        );
        if let Some(c) = caller {
            ensure!(
                c["bot"] == chat["bot"]
                    && (c["id"] == chat["id"]
                        || matches!(c.s("kind"), "home" | "chat") && c["room"].is_null()),
                "この席の担当の会話で登録してください"
            );
        }
    }
    Ok(())
}

pub(super) fn target(
    db: &Store,
    def: &mut V,
    previous: &V,
    caller: Option<&V>,
    editing: bool,
) -> Result<V> {
    ensure!(db.features()?.bots, "この実行先の Bots はオフです");
    if editing
        && def.yes("homeCaller")
        && previous["chat"].is_null()
        && def["bot"]["chat"].yes("homeCaller")
        && previous["botId"] == def["bot"]["botId"]
    {
        ensure!(
            db.has(
                "SELECT 1 FROM chats WHERE id=? AND bot=? AND kind='home' AND closed=0",
                params![def["bot"]["chat"]["sessionId"], previous["botId"]]
            )?,
            "ホームが変わりました。予定を開き直してください"
        );
        def["bot"].as_object_mut().unwrap().remove("chat");
    }
    let target = &def["bot"];
    let bot = db.bot(target.field("botId", 128)?)?;
    ensure!(!bot.yes("archived"), "ボットが保管されています");
    ensure!(
        matches!(target.s("runsIn"), "new" | "chat"),
        "新規または指定会話を選んでください"
    );
    ensure!(
        matches!(target.s("resultsTo"), "chat" | "owner" | "none")
            || target["resultsTo"] == "thread"
                && previous["resultsTo"] == "thread"
                && previous["botId"] == target["botId"],
        "この実行先では指定した送信先を使えません"
    );
    ensure!(
        target["home"].is_null() || editing && target["home"] == previous["home"],
        "別のアカウントのホームは指定できません"
    );
    let setup = &target["agentSetup"];
    ensure!(
        setup["permissionMode"].is_null()
            && setup["launch"]["permissionMode"].is_null()
            && setup["permission"].is_null()
            && setup["launch"]["permission"].is_null()
            && setup["launch"]["options"]["permission"].is_null()
            && setup["launch"]["options"]["permissionMode"].is_null(),
        "ボットの権限は予定から変更できません"
    );
    let once = def["once"].is_object();
    let in_chat = target["runsIn"] == "chat";
    let movable = if once {
        in_chat
    } else {
        !in_chat && target["resultsTo"] != "thread" && setup.is_null()
    };
    let use_caller =
        !editing && movable && target["chat"].is_null() && (def.yes("runsInDefault") || once);
    // A Home caller leaves the original target alone. Older clients display
    // its current Home id on read, but that id is never a saved chat choice.
    let home_caller =
        use_caller && caller.is_some_and(|c| c["bot"] == bot["id"] && c["kind"] == "home");
    let chat = if let Some(c) = caller
        .filter(|c| use_caller && c["bot"] == bot["id"] && matches!(c.s("kind"), "chat" | "group"))
    {
        def["bot"]["runsIn"] = json!("chat");
        def["bot"]["chat"] = json!({"sessionId":c["id"],"title":c["title"]});
        if c["kind"] == "chat" {
            def["bot"]["chat"]["homeIfGone"] = json!(true);
        }
        c.clone()
    } else if in_chat && !target["chat"].is_null() {
        let id = target["chat"].field("sessionId", 300)?;
        let c = db
            .chat(id.strip_prefix("orca_session_id:").unwrap_or(id))
            .context("実行する会話を選び直してください")?;
        if previous["chat"]["sessionId"] == c["id"] && previous["botId"] == bot["id"] {
            def["bot"]["chat"] = previous["chat"].clone();
        } else {
            def["bot"]["chat"] = json!({"sessionId":c["id"],"title":c["title"]});
        }
        c
    } else {
        if !in_chat {
            def["bot"].as_object_mut().unwrap().remove("chat");
        }
        db.one(
            "SELECT * FROM chats WHERE bot=? AND kind='home'",
            [bot.s("id")],
        )?
    };
    ensure!(
        chat["bot"] == bot["id"]
            && !chat.yes("closed")
            && matches!(chat.s("kind"), "home" | "chat" | "group"),
        "予定の Bot と会話が違います"
    );
    if home_caller {
        def["homeCaller"] = json!(true);
    } else if editing
        && (previous["botId"] != def["bot"]["botId"]
            || previous["runsIn"] != def["bot"]["runsIn"]
            || !def["bot"]["chat"].is_null())
    {
        def.as_object_mut().unwrap().remove("homeCaller");
    }
    authorize(db, &chat, caller)?;
    Ok(chat)
}

pub(super) fn verify_write(db: &Store, p: &V, old: Option<&V>) -> Result<()> {
    let caller = p["caller"].as_str().map(|id| db.chat(id)).transpose()?;
    if let Some(old) = old {
        authorize(db, &db.chat(old.s("chat"))?, caller.as_ref())?;
    }
    let def = &p["jobDefinition"];
    let Some(id) = p["chat"].as_str() else {
        return Ok(());
    };
    let c = db.chat(id)?;
    authorize(db, &c, caller.as_ref())?;
    if let Some(id) = def["bot"]["botId"].as_str() {
        ensure!(
            def["bot"]["chat"]["sessionId"] == c["id"]
                || def["bot"]["chat"].is_null() && c["kind"] == "home",
            "予定の実行先が変わりました。選び直してください"
        );
        let owner = db.bot(id)?;
        ensure!(
            db.features()?.bots
                && c["bot"] == id
                && !owner.yes("archived")
                && !c.yes("closed")
                && launch::local(def.s("agentId"))
                    == launch::local(
                        def["bot"]["agentSetup"]["agent"]
                            .as_str()
                            .unwrap_or(owner.s("agent"))
                    ),
            "予定のボットを確認してください"
        );
    }
    Ok(())
}

// A precheck may only use a local, known chat in the owner's Home. Never
// inherit the surrounding process's session identity or issue credentials.
pub(crate) fn session(db: &Store, def: &V, exec: &V) -> Result<Option<String>> {
    let bot = &def["bot"];
    let Some(owner) = bot["botId"].as_str() else {
        return Ok(None);
    };
    if exec["bot"] != owner || !bot["home"].is_null() {
        return Ok(None);
    }
    let Some(home) = db
        .rows(
            "SELECT id,cwd FROM chats WHERE bot=? AND kind='home' AND closed=0",
            [owner],
        )?
        .pop()
    else {
        return Ok(None);
    };
    if let Some(id) = bot["chat"]["sessionId"].as_str() {
        if let Some(c) = db
            .rows("SELECT bot,cwd,closed FROM chats WHERE id=?", [id])?
            .pop()
        {
            return Ok((exec["id"] == id
                && !c.yes("closed")
                && c["bot"] == owner
                && c["cwd"] == home["cwd"])
                .then(|| id.to_owned()));
        }
        if !bot["chat"].yes("homeIfGone") {
            return Ok(None);
        }
    }
    Ok(Some(home.s("id").to_owned()))
}

// CLI flags and JSON requests share the same patch validator. Resolve omitted
// values only after looking up the saved version in the receiving store.
pub(crate) fn precheck_flags(op: &str, p: &mut V, flags: &[String]) -> Result<()> {
    ensure!(
        p.is_object(),
        "自動化の引数に JSON オブジェクトを指定してください"
    );
    if flags.is_empty() {
        return Ok(());
    }
    let target = if op == "automation.update"
        && (p["id"].is_string() || p["id"].is_number() || p["updates"].is_object())
    {
        if p.get("updates").is_none() {
            p["updates"] = json!({});
        }
        &mut p["updates"]
    } else {
        p
    };
    ensure!(
        target.is_object() && target.get("precheck").is_none(),
        "事前チェックは一つの形式で指定してください"
    );
    let mut patch = json!({});
    let mut args = flags.iter().map(String::as_str);
    while let Some(flag) = args.next() {
        let (name, value) = match flag.split_once('=') {
            Some(pair) => pair,
            None => (
                flag,
                args.next().context("事前チェックの値を指定してください")?,
            ),
        };
        match name {
            "--precheck" if patch.get("command").is_none() => patch["command"] = json!(value),
            "--precheck-timeout" if patch.get("timeoutSeconds").is_none() => {
                ensure!(
                    value.bytes().all(|c| c.is_ascii_digit()),
                    "秒数には整数を指定してください"
                );
                let n = value.parse::<u16>().context("制限時間は1〜600秒です")?;
                ensure!((1..=600).contains(&n), "制限時間は1〜600秒です");
                patch["timeoutSeconds"] = json!(n);
            }
            _ => bail!("事前チェックの引数を確認してください"),
        }
    }
    target["precheck"] = patch;
    Ok(())
}
