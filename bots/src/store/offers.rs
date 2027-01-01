// The owner's desktop relays receipts. Neither computer acquires access to the other.
use super::*;

pub(crate) fn restricted(method: &str) -> bool {
    matches!(
        method,
        "bots.offer.reserve"
            | "bots.offer.reservation"
            | "bots.offer.settle"
            | "bots.offer.create"
            | "bots.offer.lookup"
            | "bots.offer.abandon"
    )
}

pub(crate) fn owner(p: &V) -> Result<()> {
    ensure!(
        p["agent"].is_null() || p["agent"] == false,
        "所有者が操作してください"
    );
    owner_fields(p)
}

pub(crate) fn owner_fields(p: &V) -> Result<()> {
    ensure!(
        [
            "agentId",
            "phone",
            "teammate",
            "teammateId",
            "pluginId",
            "shared",
            "shareViewer",
            "plugin",
            "caller",
            "callerSessionId",
            "orchestrationCaller",
            "orchestrationCompatibilityEvidence",
            "localCaller",
            "viewerChat",
            "botToken",
            "pairedDeviceId",
            "workerItem"
        ]
        .iter()
        .all(|k| p[*k].is_null()),
        "提案の受諾は所有者が操作してください"
    );
    Ok(())
}

pub(crate) fn creation_owner(p: &V) -> Result<()> {
    // agent is the selected provider and shared:false is an editor option.
    if p["shared"] == false {
        let mut values = p.clone();
        values.as_object_mut().unwrap().remove("shared");
        owner_fields(&values)
    } else {
        owner_fields(p)
    }
}

pub(crate) fn frame_owner(frame: &V) -> Result<()> {
    let method = frame.s("method");
    let values = &frame["params"];
    if method == "bots.chats.search" || method == "search" && values.yes("chatSearch") {
        // localCaller is checked by call_local, which binds the viewer itself.
        // Never accept shared-device or plugin identities inside either envelope.
        let mut origin = frame.clone();
        if origin["localCaller"].is_string() {
            origin.as_object_mut().unwrap().remove("localCaller");
        }
        owner(&origin)?;
        return owner(values);
    }
    if session_cli::method(method) || place_navigation::method(method) {
        owner(frame)?;
        return owner(values);
    }
    if method.starts_with("project.") || method == "servers.projectRoutes" {
        owner(frame)?;
        // A task's agent names the selected provider, not the caller.
        return if method == "project.task" { owner_fields(values) } else { owner(values) };
    }
    if matches!(method,"chat.visual"|"chat.uploadAttachment"|"chat.rewind"|"chat.rewindCheck"|"chat.rewindResult") || restart::method(method)
        || prompts::method(method)
        || method == "chat.sendReferenced"
        || method == "chat.setInteractionMode"
        || method == "chat.queue" && values["action"] == "edit"
        || matches!(method, "chat.sendChecked" | "chat.sendReferenced")
            && (values["expectedChat"].get("interactionVersion").is_some()
                || !values["options"]["interactionMode"].is_null()
                || values["expectedChat"]["agent"] == "claude"
                    && provider::claude_mode::plan_text(values.s("body")).is_some())
        || matches!(
            method,
            "approval.answer" | "bots.sendRunAgain" | "local.again" | "orchestration.workerTranscript"
        )
    {
        owner(frame)?;
        owner(values)?;
    } else if matches!(method, "machine.call" | "machine.callChecked") {
        owner(frame)?;
        owner(values)?;
    } else if matches!(method, "bots.createOffer" | "offer.create") {
        // Only the validated local caller token can identify a CLI session.
        let mut outer = frame.clone();
        if let Some(fields) = outer.as_object_mut() {
            fields.remove("localCaller");
        }
        owner(&outer)?;
    } else if matches!(method, "bots.create" | "bot.save") && !values["fromOffer"].is_null() {
        owner(frame)?;
        creation_owner(values)?;
    } else if method == "snapshot" {
        owner(frame)?;
    }
    Ok(())
}

// The desktop RPC serves several windows on one process. Join before a
// caller starts waiting for SQLite, including requests with a write receipt.
// A later explicit retry starts a new attempt after a failed install.
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};
type Completion = OnceLock<std::result::Result<V, String>>;
type Flights = std::collections::HashMap<String, Weak<Completion>>;
static LOCAL: LazyLock<Mutex<Flights>> = LazyLock::new(Default::default);

pub(crate) struct Flight(Arc<Completion>);

pub(crate) fn flight(db: &Store, p: &V) -> Result<Flight> {
    let src = &p["fromOffer"];
    creation_owner(p)?;
    rooms::verify_origin(db, p)?;
    ensure!(
        p["bot"].is_null()
            && src.as_object().is_some_and(|fields| fields
                .keys()
                .all(|key| matches!(key.as_str(), "botId" | "offerId" | "notify"))),
        "提案元と作成者を確認してください"
    );
    let key = json!([db.root, offer(src)?]).to_string();
    let mut flights = LOCAL
        .lock()
        .map_err(|_| anyhow!("提案の作成状態を読み取れません"))?;
    flights.retain(|_, item| item.strong_count() != 0);
    if let Some(shared) = flights.get(&key).and_then(Weak::upgrade)
        && shared.get().is_none()
    {
        return Ok(Flight(shared));
    }
    let shared = Arc::new(OnceLock::new());
    flights.insert(key, Arc::downgrade(&shared));
    Ok(Flight(shared))
}

impl Flight {
    pub(crate) fn run(
        &self,
        write: impl FnOnce() -> Result<V>,
        replay: impl FnOnce(&V) -> Result<()>,
    ) -> Result<V> {
        let mut first = false;
        let value = self
            .0
            .get_or_init(|| {
                first = true;
                write().map_err(|e| format!("{e:#}"))
            })
            .as_ref()
            .map_err(|e| anyhow!("{e}"))?;
        if !first {
            replay(value)?;
        }
        Ok(value.clone())
    }
}

fn offer(o: &V) -> Result<V> {
    Ok(json!({"botId":o.field("botId",128)?,"offerId":o.field("offerId",256)?}))
}

pub(crate) fn source(db: &Store, o: &V) -> Result<V> {
    let Some(row) = db
        .rows(
            "SELECT reservation,result FROM bot_offer_sources WHERE source=? AND offer=?",
            params![o["botId"], o["offerId"]],
        )?
        .pop()
    else {
        return Ok(V::Null);
    };
    let mut state = json!({"reservation":serde_json::from_str::<V>(row.s("reservation"))?});
    if row["result"].is_string() {
        state["result"] = serde_json::from_str(row.s("result"))?;
    }
    Ok(state)
}

fn validate_create(create: &V) -> Result<()> {
    let name = create.field("name", 256)?;
    ensure!(
        name.encode_utf16().count() <= 64 && !name.chars().any(char::is_control),
        "担当名を確認してください"
    );
    provider::validate(create.field("agent", 64)?)?;
    ensure!(
        create
            .as_object()
            .is_some_and(|v| v.keys().all(|k| matches!(
                k.as_str(),
                "name"
                    | "role"
                    | "seed"
                    | "agent"
                    | "model"
                    | "effort"
                    | "serviceTier"
                    | "launch"
                    | "emoji"
                    | "face"
                    | "outfit"
                    | "color"
                    | "permission"
                    | "permissionMode"
                    | "delegate"
                    | "codeWork"
                    | "questions"
                    | "greet"
                    | "follow"
                    | "folder"
                    | "memory"
                    | "idle"
                    | "template"
                    | "fromTemplate"
                    | "templateNameShown"
                    | "project"
                    | "projectId"
                    | "expectedProject"
            ))),
        "別のホストに引き渡せない作成項目があります"
    );
    if !create.s("project").is_empty() || !create["projectId"].is_null() {
        ensure!(
            create.field("expectedProject", 4096)? == create.field("projectId", 4096)?,
            "作成先のプロジェクトを確認してください"
        );
    }
    if !create["fromTemplate"].is_null() || !create["template"].is_null() {
        ensure!(
            create["fromTemplate"].field("id", 128)? == create.field("template", 128)?
                && catalog::template_role(create.s("template")).is_ok(),
            "テンプレートを確認してください"
        );
    }
    Ok(())
}

fn reserve(db: &Store, id: &str, p: &V) -> Result<V> {
    ensure!(db.features()?.bots, "Bots はオフです");
    let o = offer(&p["offer"])?;
    db.bot(o.s("botId"))?;
    let to = p.field("destinationInstallationId", 128)?;
    ensure!(to != id, "同じホストでは直接作成してください");
    validate_create(&p["create"])?;
    let digest = hash(&p["create"].to_string());
    let current = source(db, &o)?;
    if !current.is_null() {
        let r = &current["reservation"];
        ensure!(
            r["sourceInstallationId"] == id
                && r["destinationInstallationId"] == to
                && r["digest"] == digest,
            "この提案には別の予約があります"
        );
        return Ok(current);
    }
    let message=db.one("SELECT m.card FROM messages m JOIN chats c ON c.id=m.chat WHERE c.bot=? AND c.closed=0
        AND m.purpose='bot-offer' AND json_valid(m.card) AND json_extract(m.card,'$.botOffer.offerId')=?",
        params![o["botId"],o["offerId"]]).context("提案元の会話を確認してください")?;
    let card: V = serde_json::from_str(message.s("card"))?;
    let dest = &card["botOffer"]["destination"];
    if dest["installationId"] == to {
        ensure!(
            dest["revision"] == hash(&servers::lookup(db, to)?.to_string()),
            "提案先の登録が変更されました"
        );
    }
    let mut r = json!({"offer":o,"sourceInstallationId":id,"destinationInstallationId":to,"digest":digest,"attemptId":uid()});
    if db.has(
        "SELECT 1 FROM bot_offer_choices WHERE source=? AND offer=? AND choice='dismissed'",
        params![o["botId"], o["offerId"]],
    )? {
        r["dismissed"] = json!(true);
    }
    ensure!(
        db.exec(
            "INSERT INTO bot_offer_choices(source,offer,choice) VALUES(?,?,'reserved')
             ON CONFLICT(source,offer) DO UPDATE SET choice='reserved' WHERE choice='dismissed'",
            params![o["botId"], o["offerId"]]
        )? == 1,
        "この提案には既に回答しています"
    );
    db.exec(
        "INSERT INTO bot_offer_sources(source,offer,reservation) VALUES(?,?,?)",
        params![o["botId"], o["offerId"], r],
    )?;
    Ok(json!({"reservation":r}))
}

fn settle(db: &Store, id: &str, p: &V) -> Result<V> {
    let r = &p["reservation"];
    ensure!(r["sourceInstallationId"] == id, "提案元が違います");
    let o = offer(&r["offer"])?;
    let state = source(db, &o)?;
    let result = &p["result"];
    if state.is_null() && result["state"] == "abandoned" {
        return Ok(V::Null);
    }
    ensure!(state["reservation"] == *r, "予約と受領記録が一致しません");
    if result["state"] == "abandoned" {
        ensure!(state["result"].is_null(), "既に作成済みです");
        ensure!(
            db.exec(
                "DELETE FROM bot_offer_choices WHERE source=? AND offer=? AND choice='reserved'",
                params![o["botId"], o["offerId"]]
            )? == 1,
            "提案の状態が変わりました"
        );
        if r.yes("dismissed") {
            db.exec(
                "INSERT INTO bot_offer_choices(source,offer,choice) VALUES(?,?,'dismissed')",
                params![o["botId"], o["offerId"]],
            )?;
        }
        return Ok(V::Null);
    }
    let bot = result.field("botId", 128)?;
    ensure!(
        matches!(result.s("state"), "created" | "deleted"),
        "受領結果を確認してください"
    );
    if !state["result"].is_null() {
        ensure!(state["result"]["botId"] == bot, "別のボットが作成済みです");
        if state["result"]["state"] == "deleted" || state["result"]["state"] == result["state"] {
            return Ok(state);
        }
    }
    let saved = json!({"state":result["state"],"botId":bot});
    db.exec(
        "UPDATE bot_offer_sources SET result=? WHERE source=? AND offer=?",
        params![saved, o["botId"], o["offerId"]],
    )?;
    Ok(json!({"reservation":r,"result":saved}))
}

fn inspect(db: &Store, key: &str, r: &V) -> Result<Option<V>> {
    let row = db
        .rows("SELECT * FROM bot_offer_receipts WHERE attempt=?", [key])?
        .pop();
    if let Some(old) = &row {
        ensure!(
            serde_json::from_str::<V>(old.s("reservation"))? == *r,
            "保存済みの予約と異なります"
        );
    }
    Ok(row)
}

fn abandon(db: &Store, key: &str, r: &V) -> Result<()> {
    db.exec(
        "INSERT INTO bot_offer_receipts(attempt,reservation,status) VALUES(?,?,'abandoned')
        ON CONFLICT(attempt) DO UPDATE SET status='abandoned' WHERE status='pending'",
        params![key, r],
    )?;
    Ok(())
}

fn kickoff(db: &Store, key: &str, row: &V) -> Result<()> {
    if !row["kickoff"].is_string() {
        return Ok(());
    }
    let cid=db.tx(true,||{
        let home=db.one("SELECT c.*,b.first_run FROM chats c JOIN bots b ON c.bot=b.id WHERE c.kind='home' AND c.bot=?",[row.s("target")])?;
        let cid=home.s("id");
        let send=home.yes("first_run") && !db.has("SELECT 1 FROM messages WHERE chat=? AND (purpose='greeting' OR role='owner')",[cid])?;
        if send{
            db.ready(&home)?;
            let text=row.s("kickoff");
            db.exec("INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
                params![format!("bot.kickoff/{cid}"),hash(&json!([cid,text]).to_string())])?;
            db.add(cid,"setup",text,true,&json!({"purpose":"greeting"}))?;
        }
        // After this commit the ordinary durable delivery queue owns retries.
        db.exec("UPDATE bot_offer_receipts SET kickoff=NULL WHERE attempt=?",[key])?;
        Ok(send.then(||cid.to_owned()))
    })?;
    if let Some(chat) = cid {
        let errors = runtime::flush(
            db,
            Effects {
                wake: vec![chat],
                ..Default::default()
            },
        );
        ensure!(errors.is_empty(), "{}", errors.join("、"));
    }
    Ok(())
}

fn destination(
    db: &Store,
    id: &str,
    method: &str,
    p: &V,
    choices: fn(&Store, &V) -> Result<V>,
) -> Result<V> {
    let creating = method == "bots.offer.create";
    let mut r = if creating {
        p["reservation"].clone()
    } else {
        p.clone()
    };
    if let Some(fields) = r.as_object_mut() {
        fields.remove("expectedRoot");
        fields.remove("expectedEnvironment");
    }
    let o = offer(&r["offer"])?;
    let from = r.field("sourceInstallationId", 128)?;
    ensure!(
        r["destinationInstallationId"] == id && id != from,
        "提案の作成先が違います"
    );
    let key = json!([from, o["botId"], o["offerId"], r.field("attemptId", 128)?]).to_string();
    let digest = r.field("digest", 128)?;
    ensure!(
        digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
            && Uuid::parse_str(r.s("attemptId")).is_ok()
            && r.as_object()
                .is_some_and(|obj| obj.len() == 5 + usize::from(r.yes("dismissed")))
            && r["offer"] == o,
        "予約の形式を確認してください"
    );
    if creating {
        validate_create(&p["create"])?;
        ensure!(
            hash(&p["create"].to_string()) == r["digest"],
            "作成内容が予約と異なります"
        );
    }
    let _lock = runtime::lock(db, &format!("offer-{}", hash(&key)))?;
    let previous = inspect(db, &key, &r)?;
    let mut changed = false;
    if previous
        .as_ref()
        .is_none_or(|row| row["status"] == "pending")
    {
        if method == "bots.offer.lookup" {
            return Ok(V::Null);
        }
        if !creating || previous.is_some() {
            db.tx(true, || abandon(db, &key, &r))?;
        } else {
            let mut draft = p["create"].clone();
            draft["profileCreate"] = json!(true);
            let first = draft["greet"] != false;
            draft["greet"] = json!(false);
            db.tx(true,||{
                ensure!(db.features()?.bots,"Bots はオフです");
                db.exec("INSERT INTO bot_offer_receipts(attempt,reservation,status) VALUES(?,?,'pending')",params![key,r])?;
                Ok(())
            })?;
            // Installation and publication are one transaction. Failed templates leave
            // no visible draft, and Store rolls back its newly reserved home directory.
            let mut fx = Effects::default();
            if let Err(error)=db.tx(true,||{
                let options=choices(db,&draft["name"])?;
                proposals::available(&options,draft.s("agent"))?;
                let info=db.change("bot.save",&draft,&mut fx)?;
                db.bot(info.s("bot"))?;
                db.exec("UPDATE bot_offer_receipts SET status='created',target=?,kickoff=? WHERE attempt=?",
                    params![info["bot"],first.then(||catalog::kickoff(&draft)),key])?;
                Ok(())
            }) {
                db.tx(true,||abandon(db,&key,&r))?;
                return Err(error)
            }
            for error in runtime::flush(db, fx) {
                eprintln!("作成後の処理を確認してください。{error}");
            }
        }
        changed = true;
    }
    let row = inspect(db, &key, &r)?.context("受領記録を確認してください")?;
    let result = if row["status"] == "abandoned" {
        json!({"state":"abandoned"})
    } else {
        let exists = db.has("SELECT 1 FROM bots WHERE id=?", [row.s("target")])?;
        if exists
            && matches!(method, "bots.offer.create" | "bots.offer.lookup")
            && row["kickoff"].is_string()
        {
            if let Err(error) = kickoff(db, &key, &row) {
                eprintln!("最初の送信を確認してください。{error:#}");
            }
            changed = true;
        }
        json!({"state":if exists{"created"}else{"deleted"},"botId":row["target"]})
    };
    if changed {
        db.signal()?;
    }
    Ok(json!({"reservation":r,"result":result}))
}

pub(crate) fn call(db: &Store, method: &str, p: &V) -> Result<V> {
    owner(p)?;
    p.field("expectedRoot", 32768)?;
    let id = p.field("expectedEnvironment", 128)?;
    rooms::verify_origin(db, p)?;
    if method == "bots.offer.reservation" {
        return source(db, &offer(p)?);
    }
    if matches!(method, "bots.offer.reserve" | "bots.offer.settle") {
        let before = db.conn.total_changes();
        let out = db.tx(true, || {
            if method == "bots.offer.reserve" {
                reserve(db, id, p)
            } else {
                settle(db, id, p)
            }
        })?;
        if before != db.conn.total_changes() {
            db.signal()?;
        }
        Ok(out)
    } else {
        destination(db, id, method, p, proposals::choices)
    }
}

#[cfg(test)]
pub(crate) fn save_without_wake(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    db.tx(true, || db.change("bot.save", p, fx))
}

#[cfg(test)]
pub(crate) fn simulated_create(db: &Store, p: &V) -> Result<V> {
    // Replace only the installed-program probe. Use the real transaction and template setup.
    destination(
        db,
        &servers::identity(db)?,
        "bots.offer.create",
        p,
        |db, name| {
            let mut ready = proposals::choices(db, name)?;
            ready["agents"] = json!(["codex"]);
            ready["unavailable"] = json!({});
            Ok(ready)
        },
    )
}
