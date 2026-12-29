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
    let dest = listener.local_addr()?;
    let s = TcpStream::connect(dest)?;
    let (r, _) = listener.accept()?;
    let path = remote.root.clone();
    let t = thread::spawn(move || wire::exchange(&Store::open(&path)?, r, None));
    let result = wire::exchange(db, s, Some(&contact(db, to)?));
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
