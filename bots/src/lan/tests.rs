use super::*;
struct Pair {
    path: PathBuf,
}
impl Drop for Pair {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
impl Pair {
    fn open() -> Result<(Self, Store, Store)> {
        let path = env::temp_dir().join(format!("pod-lan-{}", uid()));
        let a = Store::open(&path.join("a"))?;
        let b = Store::open(&path.join("b"))?;
        Ok((Self { path }, a, b))
    }
}
fn setup(db: &Store, addr: &str) -> Result<String> {
    db.call("lan.configure", &json!({"enabled":true,"address":addr}))?;
    Ok(status(db)?.s("code").to_owned())
}
fn free(db: &Store) -> Result<String> {
    Ok(db
        .call("lan.available", &json!({"ip":"127.0.0.1"}))?
        .s("address")
        .to_owned())
}
fn pair(db: &Store, code: &str) -> Result<String> {
    let p = db.call("lan.add", &json!({"name":"同僚","code":code}))?;
    Ok(p.s("contact").to_owned())
}
fn exchange(listener: &TcpListener, db: &Store, to: &str, remote: &Store) -> Result<()> {
    round_trip(listener, db, to, remote, true, true)
}
fn round_trip(
    listener: &TcpListener,
    db: &Store,
    to: &str,
    remote: &Store,
    dial_new: bool,
    listen_new: bool,
) -> Result<()> {
    let dest = listener.local_addr()?;
    let s = TcpStream::connect(dest)?;
    let (r, _) = listener.accept()?;
    let path = remote.root.clone();
    let accept = if listen_new {
        wire::exchange
    } else {
        wire::legacy_exchange
    };
    let dial = if dial_new {
        wire::exchange
    } else {
        wire::legacy_exchange
    };
    let t = thread::spawn(move || accept(&Store::open(&path)?, r, None));
    let result = dial(db, s, Some(&contact(db, to)?));
    let other = t.join().unwrap();
    result?;
    other?;
    Ok(())
}
#[test]
fn mutual_contacts_exchange_text_without_execution() -> Result<()> {
    let (_root, a, b) = Pair::open()?;
    let address = free(&b)?;
    let own = setup(&a, "")?;
    let peer = setup(&b, &address)?;
    let listener = TcpListener::bind(&address)?;
    assert_eq!(own, setup(&a, "")?);
    assert!(pair(&a, &own).is_err());
    let to = pair(&a, &peer)?;
    let body = "依頼です。\n  本文を変えない。";
    let sent = a.call("lan.send", &json!({"contact":to,"body":body}))?;
    assert!(exchange(&listener, &a, &to, &b).is_err());
    assert!(!b.has("SELECT 1 FROM lan_mail", [])?);
    assert_eq!(pending(&a, &to)?["id"], sent["id"]);
    let from = pair(&b, &own)?;
    let other = Store::open(&_root.path.join("other"))?;
    let other_code = setup(&other, "")? + &address;
    let wrong = a.call("lan.add", &json!({"name":"別の相手","code":other_code}))?;
    assert!(exchange(&listener, &a, wrong.s("contact"), &b).is_err());
    assert!(!b.has("SELECT 1 FROM lan_mail", [])?);
    exchange(&listener, &a, &to, &b)?;
    let incoming = history(&b, &json!({"contact":from}))?;
    assert_eq!(incoming["messages"][0]["body"], body);
    assert_eq!(summary(&b)?["unread"], 1);
    assert!(!b.has("SELECT 1 FROM chats UNION ALL SELECT 1 FROM messages", [])?);
    assert!(pending(&a, &to)?.is_null());
    // A lost receipt must result in exactly one inbox entry.
    a.exec("UPDATE lan_mail SET state='queued'", [])?;
    b.call(
        "lan.send",
        &json!({"contact":from,"reply":sent["id"],"body":"私が選んだ返信"}),
    )?;
    exchange(&listener, &a, &to, &b)?;
    let got = history(&a, &json!({"contact":to}))?;
    assert_eq!(got["messages"][0]["reply"], sent["id"]);
    assert_eq!(got["messages"][0]["body"], "私が選んだ返信");
    assert_eq!(got["messages"][1]["state"], "delivered");
    assert_eq!(
        history(&b, &json!({"contact":from}))?["messages"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(summary(&b)?["unread"], 0);
    a.call("lan.revoke", &json!({"contact":to}))?;
    assert!(pending(&a, &to).is_err());
    assert!(exchange(&listener, &b, &from, &a).is_err());
    Ok(())
}

#[test]
fn lan_contact_is_not_a_group_or_bot_target() -> Result<()> {
    let (_root, a, b) = Pair::open()?;
    let address = free(&b)?;
    let own = setup(&a, "")?;
    let to = pair(&a, &setup(&b, &address)?)?;
    let from = pair(&b, &own)?;
    let listener = TcpListener::bind(&address)?;
    let local = a.call("bot.save", &json!({"name":"Aoi","agent":"codex"}))?;
    let other = b.call("bot.save", &json!({"name":"Sora","agent":"claude"}))?;
    let catalog = a.call("peer.roster", &json!({}))?;
    assert_eq!(catalog["bots"].as_array().unwrap().len(), 1);
    assert_eq!(catalog["bots"][0]["botId"], local["bot"]);
    let remote = b.call("peer.roster", &json!({}))?["bots"][0].clone();
    assert_eq!(remote["botId"], other["bot"]);
    assert!(!remote.s("chatSessionId").is_empty());

    // A LAN contact grants no seat, even if we know the remote bot and its Home Chat.
    for id in [&to, other.s("bot")] {
        let roster = json!({"name":"合同","members":[local["bot"],id]});
        assert!(a.call("room.create", &roster).is_err());
    }
    for env in [&to, &servers::identity(&b)?] {
        let mut member = remote.clone();
        member["environmentId"] = json!(env);
        let roster = json!({"name":"合同","members":[local["bot"]],"remoteBots":[member]});
        for op in ["room.create", "bots.groups.create"] {
            let error = a.call(op, &roster).unwrap_err();
            assert!(error.to_string().contains("サーバーが未接続"));
        }
    }
    assert!(!a.has(
        "SELECT 1 FROM rooms UNION ALL SELECT 1 FROM peer_seats UNION ALL SELECT 1 FROM pod_servers",
        []
    )?);

    // Neither a named mention nor the presence of one bot means consent to run it.
    let sent = a.call(
        "lan.send",
        &json!({"contact":to,"body":"@Sora 確認をお願いします"}),
    )?;
    exchange(&listener, &a, &to, &b)?;
    assert_eq!(
        history(&a, &json!({"contact":to}))?["messages"][0]["state"],
        "delivered"
    );
    assert_eq!(summary(&b)?["unread"], 1);
    assert!(!b.has(
        "SELECT 1 FROM messages UNION ALL SELECT 1 FROM chats WHERE kind<>'home'",
        []
    )?);
    // A reply must belong to the same pair, even if a third contact knows the ID.
    let c = Store::open(&a.root.with_file_name("c"))?;
    let third = setup(&c, &free(&c)?)?;
    let add = json!({"name":"別の同僚","code":third});
    let third_a = a.call("lan.add", &add)?;
    let third_b = b.call("lan.add", &add)?;
    let at_a = third_a.s("contact");
    let at_b = third_b.s("contact");
    let reply = json!({"id":uid(),"reply":sent["id"],"body":"返信"});
    assert!(receive(&a, at_a, &reply).is_err());
    let outgoing = json!({"contact":at_b,"reply":sent["id"],"body":"返信"});
    assert!(b.call("lan.send", &outgoing).is_err());
    assert!(pending(&b, at_b)?.is_null());
    let ask = json!({"contact":from,"id":sent["id"],"bot":local["bot"],"prompt":"確認"});
    let mut fx = Effects::default();
    assert!(b.tx(true, || change(&b, "lan.ask", &ask, &mut fx)).is_err());
    assert!(fx.wake.is_empty());
    assert!(pending(&b, &from)?.is_null());
    Ok(())
}

#[test]
fn owner_prompt_and_reply_are_separate_decisions() -> Result<()> {
    let (_root, a, b) = Pair::open()?;
    setup(&a, "")?;
    let id = pair(&a, &setup(&b, &free(&b)?)?)?;
    let bot = a.call(
        "bot.save",
        &json!({"name":"個人","agent":"codex","permission":"standard"}),
    )?;
    let req = json!({"id":uid(),"reply":"","body":"this text must not enter the agent prompt"});
    receive(&a, &id, &req)?;
    let prompt = "自分が入力した指示だけ";
    let ask = json!({"id":req["id"],"contact":id,"bot":bot["bot"],"prompt":prompt});
    let mut fx = Effects::default();
    let response = a.tx(true, || change(&a, "lan.ask", &ask, &mut fx))?;
    assert_eq!(fx.wake, vec![response.s("chat")]);
    assert_eq!(a.chat(response.s("chat"))?["permission_choice"], "read");
    assert_eq!(
        a.one(
            "SELECT body FROM messages WHERE chat=? AND role='owner'",
            [response.s("chat")]
        )?["body"],
        prompt
    );
    assert!(a.tx(true, || change(&a, "lan.ask", &ask, &mut fx)).is_err());
    a.add(
        response.s("chat"),
        "agent",
        "private draft",
        false,
        &V::Null,
    )?;
    assert_eq!(
        history(&a, &json!({"contact":id}))?["messages"][0]["answer"],
        "private draft"
    );
    assert!(pending(&a, &id)?.is_null());
    a.call(
        "lan.send",
        &json!({"contact":id,"reply":req["id"],"body":"手直し後"}),
    )?;
    let packet = pending(&a, &id)?;
    assert_eq!(packet.as_object().unwrap().len(), 3);
    assert_eq!(packet["body"], "手直し後");
    a.call("lan.configure", &json!({"enabled":false}))?;
    assert!(pending(&a, &id).is_err());
    setup(&a, "")?;
    assert!(pending(&a, &id)?.is_null());
    Ok(())
}
#[test]
fn invalid_routes_payloads_and_stale_contacts_fail_closed() -> Result<()> {
    let (_root, a, b) = Pair::open()?;
    assert!(summary(&a)?.is_null());
    assert!(!a.root.join(".lan-key").exists());
    for ip in [
        "0.0.0.0:5000",
        "8.8.8.8:1234",
        "localhost:6000",
        "192.168.0.7:80",
        "127.0.0.1:0",
    ] {
        assert!(setup(&a, ip).is_err());
    }
    setup(&a, &free(&a)?)?;
    let to = pair(&a, &setup(&b, "")?)?;
    for post in [
        json!({"body":"a","method":"chat.send","reply":"","id":uid()}),
        json!({"body":"a","botId":"Sora","reply":"","id":uid()}),
        json!({"body":"a","reply":uid(),"id":uid()}),
        json!({"body":"a","reply":"","id":"bad"}),
        json!({"body":"\u{1b}","reply":"","id":uid()}),
        json!({"body":"x".repeat(MAX_TEXT+1),"reply":"","id":uid()}),
    ] {
        assert!(receive(&a, &to, &post).is_err());
    }
    let msg = json!({"body":"message","reply":"","id":uid()});
    receive(&a, &to, &msg)?;
    let mut changed = msg.clone();
    changed["body"] = json!("edited");
    assert!(receive(&a, &to, &changed).is_err());
    a.call("lan.revoke", &json!({"contact":to}))?;
    assert!(receive(&a, &to, &msg).is_err());
    assert!(!a.has("SELECT 1 FROM messages", [])?);
    Ok(())
}

#[test]
fn listener_preflight_and_changed_recipients() -> Result<()> {
    let (_root, a, b) = Pair::open()?;
    for ip in ["0.0.0.0", "127.0.0.1:1", "1.1.1.1", "localhost", "::1"] {
        assert!(a.call("lan.available", &json!({"ip":ip})).is_err());
    }
    let occupied = TcpListener::bind("127.0.0.1:0")?;
    let busy = occupied.local_addr()?.to_string();
    assert!(setup(&a, &busy).is_err());
    assert!(!a.root.join(".lan-key").exists());
    let address = free(&a)?;
    assert!(!status(&a)?.yes("enabled"));
    let original = setup(&a, &address)?;
    assert!(setup(&a, &busy).is_err());
    assert_eq!(status(&a)?["code"], original);
    let code = setup(&b, "")?;
    let id = pair(&a, &code)?;
    let old = contact(&a, &id)?;
    let mut send = json!({"contact":id,"body":"確認した本文","review":{"key":old["public"],"name":old["name"]}});
    a.call(
        "lan.add",
        &json!({"replace":id,"code":code,"name":"変更後"}),
    )?;
    assert!(a.call("lan.send", &send).is_err());
    assert!(pending(&a, &id)?.is_null());
    send["review"]["name"] = json!("変更後");
    a.call("lan.send", &send)?;
    assert_eq!(pending(&a, &id)?.as_object().unwrap().len(), 3);
    let reopened = Store::open(&a.root)?;
    assert_eq!(status(&reopened)?["code"], original);
    assert_eq!(pending(&reopened, &id)?["body"], "確認した本文");
    Ok(())
}

fn review(db: &Store, id: &str) -> Result<V> {
    let c = contact(db, id)?;
    Ok(json!({"name":c["name"],"key":c["public"]}))
}
fn share(db: &Store, id: &str, bot: &V) -> Result<V> {
    let p =
        json!({"contact":id,"bot":bot["bot"],"name":"Sora","enabled":true,"review":review(db,id)?});
    db.call("lan.share", &p)?;
    let mut unshare = p;
    unshare["enabled"] = json!(false);
    unshare["recipient"] = db.one(
        "SELECT recipient FROM lan_shares WHERE contact=? AND bot=?",
        params![id, bot["bot"]],
    )?["recipient"]
        .clone();
    Ok(unshare)
}
fn request(db: &Store, id: &str) -> Result<V> {
    let target = &status(db)?["contacts"][0]["targets"][0];
    Ok(
        json!({"contact":id,"review":review(db,id)?,"body":"  内容を調べて\n原文のまま  ","recipient":target["id"],"recipientName":target["name"]}),
    )
}
#[test]
fn named_bot_requires_a_single_reviewed_decision() -> Result<()> {
    let (_root, a, b) = Pair::open()?;
    let address = free(&b)?;
    let own = setup(&a, "")?;
    let to = pair(&a, &setup(&b, &address)?)?;
    let from = pair(&b, &own)?;
    let listener = TcpListener::bind(&address)?;
    let bot = b.call(
        "bot.save",
        &json!({"name":"Sora","agent":"codex","permission":"standard"}),
    )?;
    let other = b.call("bot.save", &json!({"name":"NonShared","agent":"claude"}))?;
    exchange(&listener, &a, &to, &b)?;
    assert_eq!(status(&a)?["contacts"][0]["targets"], json!([]));
    let shared = share(&b, &from, &bot)?;
    exchange(&listener, &a, &to, &b)?;
    let c = &status(&a)?["contacts"][0];
    assert_eq!(
        c["targets"],
        json!([{"id":shared["recipient"],"name":"Sora"}])
    );
    assert_ne!(shared["recipient"], bot["bot"]);
    let req = request(&a, &to)?;
    let sent = a.call("lan.send", &req)?;
    assert!(pending(&a, &to)?.is_null());
    let offer = targets::offer(&a, &to)?;
    exchange(&listener, &a, &to, &b)?;
    assert!(!b.has(
        "SELECT 1 FROM messages UNION ALL SELECT 1 FROM chats WHERE kind<>'home'",
        []
    )?);
    let summary = super::summary(&b)?;
    assert_eq!(summary["unread"], 1);
    assert_eq!(summary["latest"]["sender"], "同僚");
    assert_eq!(summary["latest"]["recipient"], "Sora");
    assert_eq!(summary["latest"]["contact"], from);
    assert!(summary["latest"].get("body").is_none());
    let incoming = &history(&b, &json!({"contact":from}))?["messages"][0];
    assert_eq!(incoming["decision"], "pending");
    assert_eq!(incoming["id"], sent["id"]);
    assert_eq!(incoming["body"], req["body"]);
    let approve = json!({"contact":from,"id":sent["id"],"recipient":req["recipient"],"name":"Sora","bot":bot["bot"],"confirmed":true,"body":req["body"],"review":review(&b,&from)?});
    let mut fx = Effects::default();
    for (field, wrong) in [
        ("bot", other["bot"].clone()),
        ("review", V::Null),
        ("confirmed", json!(false)),
        ("body", json!("編集")),
        ("name", json!("別人")),
        ("recipient", json!(uid())),
    ] {
        let mut p = approve.clone();
        p[field] = wrong;
        assert!(
            b.tx(true, || change(&b, "lan.accept", &p, &mut fx))
                .is_err()
        );
    }
    assert!(b.call("lan.read", &approve).is_err());
    let mut ask = approve.clone();
    ask["prompt"] = json!("相談");
    assert!(b.tx(true, || change(&b, "lan.ask", &ask, &mut fx)).is_err());
    assert!(
        b.call(
            "lan.send",
            &json!({"contact":from,"reply":sent["id"],"body":"先に返信"})
        )
        .is_err()
    );
    assert!(fx.wake.is_empty());
    let response = b.tx(true, || change(&b, "lan.accept", &approve, &mut fx))?;
    for op in ["lan.accept", "lan.decline"] {
        assert!(b.tx(true, || change(&b, op, &approve, &mut fx)).is_err())
    }
    let chat = response.s("chat");
    assert_eq!(fx.wake, vec![chat]);
    assert_eq!(b.chat(chat)?["permission_choice"], "read");
    assert_eq!(b.chat(chat)?["bot"], bot["bot"]);
    assert_eq!(
        b.one(
            "SELECT body FROM messages WHERE chat=? AND role='owner'",
            [chat]
        )?["body"],
        req["body"]
    );
    b.add(chat, "agent", "private draft", false, &V::Null)?;
    assert_eq!(super::summary(&b)?["unread"], 0);
    let report = targets::offer(&b, &from)?;
    assert_eq!(
        report["report"],
        json!({"id":sent["id"],"recipient":req["recipient"],"decision":"accepted"})
    );
    assert!(!report.to_string().contains("private draft"));
    assert!(pending(&b, &from)?.is_null());
    // Lost receipts in either direction cannot enqueue another turn.
    assert_eq!(
        targets::receive_offer(&b, &from, &offer)?["post"]["received"],
        true
    );
    let reopened = Store::open(&a.root)?;
    targets::receive_offer(&reopened, &to, &report)?;
    exchange(&listener, &reopened, &to, &b)?;
    assert_eq!(
        history(&a, &json!({"contact":to}))?["messages"][0]["decision"],
        "accepted"
    );
    assert!(targets::offer(&b, &from)?["report"].is_null());
    assert_eq!(
        history(&b, &json!({"contact":from}))?["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    b.call(
        "lan.send",
        &json!({"contact":from,"reply":sent["id"],"body":"選んだ文"}),
    )?;
    exchange(&listener, &a, &to, &b)?;
    let answer = history(&a, &json!({"contact":to}))?;
    assert_eq!(answer["messages"][0]["body"], "選んだ文");
    assert!(!answer.to_string().contains("private draft"));
    Ok(())
}

#[test]
fn addresses_are_scoped_revocable_and_never_fall_back() -> Result<()> {
    let (_root, a, b) = Pair::open()?;
    let address = free(&b)?;
    let own = setup(&a, "")?;
    let to = pair(&a, &setup(&b, &address)?)?;
    let from = pair(&b, &own)?;
    let listener = TcpListener::bind(&address)?;
    let bot = b.call("bot.save", &json!({"name":"Sora","agent":"claude"}))?;
    let third = Store::open(&a.root.with_file_name("third"))?;
    let code = setup(&third, "")?;
    let third = b.call("lan.add", &json!({"name":"第三者","code":code}))?;
    let alt = third.s("contact");
    let share1 = share(&b, &from, &bot)?;
    assert_eq!(targets::offer(&b, alt)?["bots"], json!([]));
    let share2 = share(&b, alt, &bot)?;
    assert_ne!(share1["recipient"], share2["recipient"]);
    exchange(&listener, &a, &to, &b)?;
    let req = request(&a, &to)?;
    a.call("lan.send", &req)?;
    let pkt = targets::offer(&a, &to)?;
    assert_eq!(
        targets::receive_offer(&b, alt, &pkt)?["post"]["received"],
        false
    );
    let mut bad = pkt.clone();
    bad["post"]["botId"] = bot["bot"].clone();
    assert!(targets::receive_offer(&b, &from, &bad).is_err());
    bad = pkt.clone();
    bad["bots"] = json!([{"name":"bad\nname","id":uid()}]);
    assert!(targets::receive_offer(&b, &from, &bad).is_err());
    b.call("lan.share", &share1)?;
    let share3 = share(&b, &from, &bot)?;
    assert_ne!(share3["recipient"], share1["recipient"]);
    exchange(&listener, &a, &to, &b)?;
    assert!(!b.has("SELECT 1 FROM lan_mail", [])?);
    assert_eq!(
        history(&a, &json!({"contact":to}))?["messages"][0]["decision"],
        "unavailable"
    );
    assert!(a.call("lan.send", &req).is_err());
    for change in ["paused=1", "name='NewName'"] {
        exchange(&listener, &a, &to, &b)?;
        a.call("lan.send", &request(&a, &to)?)?;
        b.exec(&format!("UPDATE bots SET {change}"), [])?;
        exchange(&listener, &a, &to, &b)?;
        assert!(!b.has("SELECT 1 FROM lan_mail", [])?);
        b.exec("UPDATE bots SET paused=0,name='Sora'", [])?;
    }
    exchange(&listener, &a, &to, &b)?;
    a.call("lan.send", &request(&a, &to)?)?;
    exchange(&listener, &a, &to, &b)?;
    assert_eq!(summary(&b)?["unread"], 1);
    b.call("lan.share", &share3)?;
    assert_eq!(summary(&b)?["unread"], 0);
    exchange(&listener, &a, &to, &b)?;
    assert_eq!(
        history(&a, &json!({"contact":to}))?["messages"][0]["decision"],
        "unavailable"
    );
    assert!(!b.has("SELECT 1 FROM messages", [])?);
    b.call("lan.revoke", &json!({"contact":alt}))?;
    assert!(!b.has("SELECT 1 FROM lan_shares", [])?);
    share(&b, &from, &bot)?;
    b.call("lan.configure", &json!({"enabled":false}))?;
    assert!(!b.has(
        "SELECT 1 FROM lan_shares UNION SELECT 1 FROM lan_contacts WHERE roster IS NOT NULL",
        []
    )?);
    Ok(())
}

#[test]
fn reverse_requests_and_v1_mail_coexist() -> Result<()> {
    let (_root, a, b) = Pair::open()?;
    let address = free(&b)?;
    let own = setup(&a, "")?;
    let to = pair(&a, &setup(&b, &address)?)?;
    let from = pair(&b, &own)?;
    let listener = TcpListener::bind(&address)?;
    let bot = a.call("bot.save", &json!({"name":"Sora","agent":"codex"}))?;
    share(&a, &to, &bot)?;
    exchange(&listener, &a, &to, &b)?;
    let req = request(&b, &from)?;
    let sent = b.call("lan.send", &req)?;
    for (dial, listen) in [(false, true), (true, false)] {
        for (db, id) in [(&a, &to), (&b, &from)] {
            db.call("lan.send", &json!({"contact":id,"body":"本人宛て"}))?;
        }
        round_trip(&listener, &a, &to, &b, dial, listen)?;
        assert!(a.has(
            "SELECT 1 FROM lan_mail WHERE incoming=1 AND body='本人宛て'",
            []
        )?);
        assert!(!a.has("SELECT 1 FROM lan_mail WHERE recipient IS NOT NULL", [])?);
        assert!(b.has(
            "SELECT 1 FROM lan_mail WHERE recipient IS NOT NULL AND state='queued'",
            []
        )?);
    }
    exchange(&listener, &a, &to, &b)?;
    let p = json!({"contact":to,"id":sent["id"],"recipient":req["recipient"],"confirmed":true,"body":req["body"],"review":review(&a,&to)?});
    a.call("lan.decline", &p)?;
    exchange(&listener, &a, &to, &b)?;
    let m = b.one("SELECT * FROM lan_mail WHERE id=?", [sent.s("id")])?;
    assert_eq!(m["decision"], "declined");
    assert!(!a.has("SELECT 1 FROM messages", [])?);
    Ok(())
}

#[test]
fn only_explicit_bot_addresses_and_no_group_access() -> Result<()> {
    let (_root, a, b) = Pair::open()?;
    let address = free(&b)?;
    let own = setup(&a, "")?;
    let to = pair(&a, &setup(&b, &address)?)?;
    let from = pair(&b, &own)?;
    let listener = TcpListener::bind(&address)?;
    let local = a.call("bot.save", &json!({"name":"Aoi","agent":"codex"}))?;
    let bot = b.call("bot.save", &json!({"name":"Sora","agent":"codex"}))?;
    // Project-only automation identities also have rows in the bots table.
    // They must neither become shareable nor receive a local consultation.
    let project = "project:unit";
    b.exec("INSERT INTO bots(id,name,home,face,color,folder,project,agent,model,delegate,created,auto_tidy,stale_days,host_mcp,permission) VALUES(?,'Project',?,'A1','','','','codex','',0,0,0,NULL,0,'standard')",params![project,b.root.to_str().unwrap()])?;
    let hidden = b.bot(project)?;
    assert_eq!(hidden["name"], "Project");
    let choices = status(&b)?["localBots"].clone();
    assert_eq!(choices.as_array().unwrap().len(), 1);
    assert_eq!(choices[0]["id"], bot["bot"]);
    let bad_share = json!({"contact":from,"bot":project,"name":"Project","enabled":true,"review":review(&b,&from)?});
    assert!(b.call("lan.share", &bad_share).is_err());
    let share = share(&b, &from, &bot)?;
    let msg = json!({"contact":to,"body":"@Sora 通常のメッセージ"});
    let personal = a.call("lan.send", &msg)?;
    exchange(&listener, &a, &to, &b)?;
    let notification = &b.call("snapshot", &json!({"rail":true}))?["lan"];
    assert_eq!(notification["unread"], 1);
    assert!(notification["latest"]["recipient"].is_null());
    let mut fx = Effects::default();
    let ask = json!({"contact":from,"id":personal["id"],"bot":project,"prompt":"相談"});
    assert!(b.tx(true, || change(&b, "lan.ask", &ask, &mut fx)).is_err());
    assert!(fx.wake.is_empty());
    let address = share.s("recipient");
    assert_eq!(status(&a)?["contacts"][0]["targets"][0]["id"], address);
    let catalog = a.call("peer.roster", &json!({}))?;
    assert_eq!(catalog["bots"].as_array().unwrap().len(), 1);
    assert_eq!(catalog["bots"][0]["botId"], local["bot"]);
    let local_member = json!({"name":"Team","members":[local["bot"],address]});
    let remote_member = json!({"name":"Team","members":[local["bot"]],"remoteBots":[{"environmentId":to,"botId":address}]});
    for p in [&local_member, &remote_member] {
        assert!(a.call("bots.groups.create", p).is_err());
    }
    assert!(!a.has("SELECT 1 FROM peer_seats UNION ALL SELECT 1 FROM rooms UNION ALL SELECT 1 FROM pod_servers",[])?);
    // A shared address is usable only through the dedicated LAN flow.
    a.call("lan.send", &request(&a, &to)?)?;
    exchange(&listener, &a, &to, &b)?;
    let notice = &b.call("snapshot", &json!({"rail":true}))?["lan"];
    assert_eq!(notice["unread"], 2);
    assert_eq!(notice["latest"]["recipient"], "Sora");
    assert!(!b.has("SELECT 1 FROM messages", [])?);
    Ok(())
}
