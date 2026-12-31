use super::*;

fn stores(test: impl FnOnce(&Store, &Store, &V) -> Result<()>) -> Result<()> {
    let root = env::temp_dir().join(format!("pod-relay-{}", uid()));
    let home = Store::open(&root.join("home"))?;
    let peer = Store::open(&root.join("peer"))?;
    let bot = home.call("bot.save", &json!({"name":"Echo"}))?;
    peer.call("bot.save", &json!({"name":"Echo"}))?;
    home.exec(
        "INSERT INTO pod_servers(id,machine,name,core,cli,created)
        VALUES(?,'west','Lab','core-aa','herdr-bots',0)",
        [servers::identity(&peer)?],
    )?;
    let result = test(&home, &peer, &home.chat(bot.s("chat"))?);
    drop((home, peer));
    fs::remove_dir_all(root)?;
    result
}

fn admitted(home: &Store, peer: &Store, chat: &V, kind: &str) -> Result<V> {
    let row = reserved(home, peer, chat, kind, None, true)?;
    let envelope: V = serde_json::from_str(row.s("envelope"))?;
    let receipt = peer.tx(true, || {
        delivery::accept(peer, &envelope, &mut Effects::default())
    })?;
    assert!(receipt.yes("received"));
    home.exec(
        "UPDATE peer_questions SET started=?,state='sent' WHERE request=?",
        params![now(), row["request"]],
    )?;
    let row = home.one(
        "SELECT * FROM peer_questions WHERE request=?",
        [row.s("request")],
    )?;
    assert!(enabled(&row));
    let mut old = row.clone();
    old["member"] = json!("{}");
    assert!(!enabled(&old));
    Ok(row)
}

fn reserved(
    home: &Store,
    peer: &Store,
    chat: &V,
    kind: &str,
    destination: Option<&str>,
    modern: bool,
) -> Result<V> {
    let address = json!({"target":"bot:Echo","item":null,"destinationChat":destination});
    let id = servers::identity(peer)?;
    let p = json!({"chat":chat["id"],"on":id,"type":kind,"subject":"照会","target":"bot:Echo","destinationChat":destination});
    let host = servers::listed(home)?
        .into_iter()
        .find(|h| h["environmentId"] == id)
        .unwrap();
    let mut probe = servers::call(
        peer,
        "peer.identity",
        &json!({"withRoot":true,"mailRecipient":address}),
    )?;
    assert_eq!(probe["mailProtocol"], 1);
    assert_eq!(probe["mailPull"], 1);
    if !modern {
        probe.as_object_mut().unwrap().remove("mailPull");
    }
    let out = messages::reserve(home, chat, &p, &host, &probe, &address, None)?;
    let row = home.one(
        "SELECT * FROM peer_questions WHERE request=?",
        [out.s("messageId")],
    )?;
    assert!(!enabled(&row));
    Ok(row)
}

fn answer(peer: &Store, q: &V, body: &str) -> Result<()> {
    let m=peer.one("SELECT m.* FROM messages m JOIN peer_receipts r ON r.message=m.id AND m.chat=r.chat WHERE r.request=?",
        [q.s("request")])?;
    peer.tx(true, || {
        messages::answer(peer, &peer.chat(m.s("chat"))?, &m, body, false)
    })
}

fn request(home: &Store, peer: &Store) -> Result<V> {
    Ok(
        json!({"origin":servers::identity(home)?,"expectedEnvironment":servers::identity(peer)?,
        "expectedRoot":peer.root,"conversations":[]}),
    )
}

#[test]
fn direct_mail_pull_rotates_only_known_conversations() -> Result<()> {
    stores(|home, peer, chat| {
        let mut p = request(home, peer)?;
        let mut keys = Vec::new();
        for _ in 0..51 {
            let row = admitted(home, peer, chat, "status")?;
            keys.push(key(&row, false)?);
        }
        p["conversations"] = json!(keys);
        let first = receive(peer, PULL, &p)?;
        assert_eq!(array(&first, "items", 50)?.len(), 50);
        assert_eq!(
            first["items"][0]["conversationId"],
            keys[0]["conversationId"]
        );
        p["cursor"] = first["cursor"].clone();
        let second = receive(peer, PULL, &p)?;
        assert_eq!(
            second["items"][0]["conversationId"],
            keys[50]["conversationId"]
        );
        p["holdBack"] = json!([keys[0]["conversationId"]]);
        let held = receive(peer, PULL, &p)?;
        assert_eq!(array(&held, "items", 50)?.len(), 50);
        assert!(
            array(&held, "items", 50)?
                .iter()
                .all(|i| i["conversationId"] != keys[0]["conversationId"])
        );
        p["holdBack"] = json!([]);
        let mut bad = keys[1].clone();
        bad["conversationId"] = keys[0]["conversationId"].clone();
        p["conversations"] = json!([bad]);
        assert_eq!(receive(peer, PULL, &p)?["items"], json!([]));
        p["conversations"] = json!([keys[0]]);
        p["conversations"][0]["after"] = json!(0);
        let both = receive(peer, PULL, &p)?;
        assert_eq!(both["items"][0]["sequence"], 1);
        assert_eq!(both["items"][1]["sequence"], 2);
        let mut ack = request(home, peer)?;
        ack["acknowledgments"] = json!([keys[0], bad]);
        ack["acknowledgments"][0]["throughSequence"] = json!(1);
        ack["acknowledgments"][1]["throughSequence"] = json!(2);
        let out = receive(peer, ACK, &ack)?;
        assert_eq!(out["acknowledged"], 2);
        assert_eq!(out["accepted"].as_array().unwrap().len(), 1);
        let last = receive(peer, PULL, &p)?;
        assert_eq!(last["items"].as_array().unwrap().len(), 1);
        assert_eq!(last["items"][0]["sequence"], 2);
        ack["acknowledgments"][0]["throughSequence"] = json!(2);
        ack["origin"] = json!(uid());
        assert_eq!(receive(peer, ACK, &ack)?["accepted"], json!([]));
        assert_eq!(receive(peer, PULL, &p)?, last);
        p["origin"] = ack["origin"].clone();
        assert_eq!(receive(peer, PULL, &p)?["items"], json!([]));
        for field in [
            "expectedRoot",
            "expectedEnvironment",
            "clientAsks",
            "role",
            "direction",
        ] {
            let mut bad = ack.clone();
            bad[field] = json!("foreign");
            assert!(receive(peer, ACK, &bad).is_err());
        }
        let fresh = reserved(home, peer, chat, "question", None, true)?;
        let envelope: V = serde_json::from_str(fresh.s("envelope"))?;
        let status = serde_json::from_str::<V>(
            peer.one(
                "SELECT payload FROM peer_receipts WHERE request=?",
                [keys[0].s("requestId")],
            )?
            .s("payload"),
        )?;
        p["origin"] = json!(servers::identity(home)?);
        ack["origin"] = p["origin"].clone();
        for (method, params) in [
            (PULL, p.clone()),
            (ACK, ack),
            ("peer.accept", envelope),
            ("peer.status", status),
        ] {
            let frame =
                json!({"method":method,"destination":p["expectedEnvironment"],"params":params});
            rpc::machines::prepare_incoming(peer, &mut frame.clone())?;
            for field in [
                "agent",
                "phone",
                "plugin",
                "teammate",
                "callerSessionId",
                "shared",
                "agentId",
                "shareViewer",
                "pairedDeviceId",
                "pluginId",
                "teammateId",
            ] {
                let mut bad = frame.clone();
                bad[field] = json!(true);
                assert!(rpc::machines::prepare_incoming(peer, &mut bad).is_err());
                let mut bad = frame.clone();
                bad["params"][field] = json!(true);
                assert!(rpc::machines::prepare_incoming(peer, &mut bad).is_err());
            }
        }
        assert!(!peer.has(
            "SELECT 1 FROM peer_receipts WHERE request=?",
            [fresh.s("request")]
        )?);
        assert!(!peer.has("SELECT 1 FROM messages WHERE role='peer'", [])?);
        Ok(())
    })
}

#[test]
fn direct_mail_pull_waits_without_a_writer_lock() -> Result<()> {
    stores(|home, peer, chat| {
        let q = admitted(home, peer, chat, "question")?;
        let mut p = request(home, peer)?;
        p["conversations"] = json!([key(&q, false)?]);
        p["waitMs"] = json!(-9);
        assert_eq!(wait_time(&p)?, Duration::ZERO);
        p["waitMs"] = json!(26000);
        assert_eq!(wait_time(&p)?, Duration::from_secs(25));
        assert_eq!(pull(peer, &p, || true)?["items"], json!([]));
        p["waitMs"] = json!(2);
        let began = Instant::now();
        assert_eq!(pull(peer, &p, || false)?["items"], json!([]));
        assert!(began.elapsed() >= Duration::from_millis(2));
        p["waitMs"] = json!(2000);
        let writer = Store::open(&peer.root)?;
        let mut wakes = 0;
        let result = pull(peer, &p, || {
            wakes += 1;
            if wakes == 1 {
                writer.exec("UPDATE bots SET name='Elsewhere'", []).unwrap();
            }
            if wakes == 2 {
                answer(&writer, &q, "返信").unwrap();
            }
            false
        })?;
        assert_eq!(result["items"][0]["sequence"], 2);
        assert!(result["items"][0].s("payload").contains("返信"));
        Ok(())
    })
}

#[test]
fn direct_mail_pull_commits_before_ack_and_retries_only_ack() -> Result<()> {
    stores(|home, peer, chat| {
        let pending = admitted(home, peer, chat, "question")?;
        let ready = admitted(home, peer, chat, "question")?;
        answer(peer, &ready, "返信")?;
        let first = delivery::claim(home)?.unwrap();
        assert_eq!(first["request"], pending["request"]);
        Relay::default().sync(home, &first, |host, method, p| {
            assert_eq!(host["environmentId"], servers::identity(peer)?);
            assert_eq!(method, PULL);
            assert_eq!(p["conversations"].as_array().unwrap().len(), 2);
            assert_eq!(p["waitMs"], 0);
            receive(peer, method, &p)
        })?;
        assert!(home.has(
            "SELECT 1 FROM peer_questions WHERE request=? AND finished IS NULL AND mail_ack=0",
            [pending.s("request")]
        )?);
        let ack = delivery::claim(home)?.unwrap();
        assert_eq!(ack["request"], ready["request"]);
        assert_eq!(ack["mail_ack"], 2);
        let reopened = Store::open(&home.root)?;
        assert!(reopened.has(
            "SELECT 1 FROM messages WHERE role='answer' AND body='返信' AND reply_to=?",
            params![ready["post"]]
        )?);
        assert!(
            Relay::default()
                .sync(&reopened, &ack, |_, method, p| {
                    assert_eq!(method, ACK);
                    assert_eq!(receive(peer, method, &p)?["acknowledged"], 1);
                    bail!("lost response")
                })
                .is_err()
        );
        let resumed = Store::open(&home.root)?;
        resumed.exec(
            "UPDATE peer_questions SET due=0 WHERE request=?",
            [ready.s("request")],
        )?;
        let replay = delivery::claim(&resumed)?.unwrap();
        assert_eq!(replay["mail_ack"], 2);
        Relay::default().sync(&resumed, &replay, |_, method, p| {
            assert_eq!(method, ACK);
            receive(peer, method, &p)
        })?;
        assert!(!resumed.has("SELECT 1 FROM peer_questions WHERE mail_ack>0", [])?);
        assert_eq!(
            resumed
                .one("SELECT count(*) AS n FROM messages WHERE role='answer'", [])?
                .n("n"),
            1
        );
        assert!(peer.has(
            "SELECT 1 FROM peer_receipts WHERE mail_acked=2 AND request=?",
            [ready.s("request")]
        )?);
        assert!(peer.has(
            "SELECT 1 FROM peer_receipts WHERE mail_acked=0 AND request=?",
            [pending.s("request")]
        )?);
        Ok(())
    })
}

#[test]
fn direct_mail_pull_isolates_failed_write_and_detach() -> Result<()> {
    stores(|home, peer, chat| {
        let a = admitted(home, peer, chat, "question")?;
        let b = admitted(home, peer, chat, "question")?;
        answer(peer, &a, "保留")?;
        answer(peer, &b, "保存")?;
        home.conn.execute_batch(
            "CREATE TEMP TRIGGER deny_first BEFORE INSERT ON messages WHEN NEW.body='保留'
            BEGIN SELECT RAISE(ABORT,'hold'); END;",
        )?;
        let first = delivery::claim(home)?.unwrap();
        Relay::default().sync(home, &first, |_, method, p| receive(peer, method, &p))?;
        assert!(home.has("SELECT 1 FROM peer_questions WHERE request=? AND finished IS NULL AND mail_ack=0 AND reachable=0",[a.s("request")])?);
        let ack = delivery::claim(home)?.unwrap();
        assert_eq!(ack["request"], b["request"]);
        Relay::default().sync(home, &ack, |_, method, p| {
            assert_eq!(p["acknowledgments"].as_array().unwrap().len(), 1);
            receive(peer, method, &p)
        })?;
        home.conn.execute_batch("DROP TRIGGER deny_first;")?;
        let c = admitted(home, peer, chat, "question")?;
        answer(peer, &c, "解除後")?;
        let q = delivery::claim(home)?.unwrap();
        Relay::default().sync(home, &q, |host, method, p| {
            assert_eq!(p["holdBack"], json!([key(&a, false)?["conversationId"]]));
            let reply = receive(peer, method, &p)?;
            servers::call(
                home,
                "servers.remove",
                &json!({"environmentId":host["environmentId"]}),
            )?;
            Ok(reply)
        })?;
        assert!(!home.has(
            "SELECT 1 FROM messages WHERE role='answer' AND body<>'保存'",
            []
        )?);
        assert!(delivery::claim(home)?.is_none());
        Ok(())
    })
}

#[test]
fn direct_mail_pull_recovers_ambiguous_admission_without_replaying() -> Result<()> {
    stores(|home, peer, chat| {
        let row = admitted(home, peer, chat, "question")?;
        home.exec(
            "UPDATE peer_questions SET state='unknown' WHERE request=?",
            [row.s("request")],
        )?;
        let mut relay = Relay::default();
        let claimed = delivery::claim(home)?.unwrap();
        let wrong = relay.sync(home, &claimed, |_, method, p| {
            assert_eq!(method, PULL);
            let mut response = receive(peer, method, &p)?;
            response["origin"] = json!(uid());
            Ok(response)
        });
        assert!(wrong.is_err());
        assert!(home.has(
            "SELECT 1 FROM peer_questions WHERE state='unknown' AND mail_ack=0",
            []
        )?);
        home.exec("UPDATE peer_questions SET due=0", [])?;
        let retry = delivery::claim(home)?.unwrap();
        relay.sync(home, &retry, |_, method, p| {
            assert_eq!(method, PULL);
            let page = receive(peer, method, &p)?;
            assert_eq!(page["items"][0]["sequence"], 1);
            Ok(page)
        })?;
        let receipt = delivery::claim(home)?.unwrap();
        assert_eq!(receipt["mail_ack"], 1);
        assert_eq!(receipt["state"], "sent");
        answer(peer, &row, "次の連番")?;
        relay.sync(home, &receipt, |_, method, p| {
            assert_eq!(method, ACK);
            receive(peer, method, &p)
        })?;
        assert!(peer.has("SELECT 1 FROM peer_receipts WHERE mail_acked=1", [])?);
        home.exec("UPDATE peer_questions SET due=0", [])?;
        let next = delivery::claim(home)?.unwrap();
        relay.sync(home, &next, |_, method, p| {
            let page = receive(peer, method, &p)?;
            let items = array(&page, "items", 50)?;
            assert_eq!(items.len(), 1);
            assert_eq!(items[0]["sequence"], 2);
            for field in ["sequence", "requestId", "messageId", "kind", "payload"] {
                let mut bad = items.to_vec();
                bad[0][field] = json!("changed");
                assert!(imported(&next, &bad).is_err());
            }
            Ok(page)
        })?;
        assert_eq!(
            home.one("SELECT mail_ack FROM peer_questions", [])?["mail_ack"],
            2
        );
        assert_eq!(
            peer.one("SELECT count(*) AS n FROM messages WHERE role='peer'", [])?["n"],
            1
        );
        assert_eq!(
            home.one("SELECT count(*) AS n FROM messages WHERE role='answer'", [])?["n"],
            1
        );
        Ok(())
    })
}

// The machine probe and the subsequent submission are separate operations.
// The receipt is real, but no hc process, listener or bot is started.
fn deliver(home: &Store, peer: &Store, expected: &V) -> Result<V> {
    let first = delivery::claim(home)?.unwrap();
    assert_eq!(first["request"], expected["request"]);
    assert!(first["started"].is_null());
    let result = contact_mail(home, &first, |target, method, _| {
        assert_eq!(method, "peer.accept");
        assert_eq!(target["environmentId"], servers::identity(peer)?);
        Ok(|envelope: V| {
            peer.tx(true, || {
                delivery::accept(peer, &envelope, &mut Effects::default())
            })
        })
    })?;
    assert!(result.yes("received"));
    delivery::settle(home, &first, Ok(result))?;
    home.one(
        "SELECT * FROM peer_questions WHERE request=?",
        [first.s("request")],
    )
}

fn due(db: &Store, q: &V) -> Result<V> {
    db.exec(
        "UPDATE peer_questions SET due=0 WHERE request=?",
        [q.s("request")],
    )?;
    let row = delivery::claim(db)?.unwrap();
    assert_eq!(row["request"], q["request"]);
    Ok(row)
}

fn pull_final(home: &Store, peer: &Store, q: &V) -> Result<()> {
    let first = due(home, q)?;
    assert!(enabled(&first));
    let mut relay = Relay::default();
    relay.sync(home, &first, |_, method, p| {
        assert_eq!(method, PULL);
        receive(peer, method, &p)
    })?;
    let ack = delivery::claim(home)?.unwrap();
    assert_eq!(ack["request"], q["request"]);
    assert_eq!(ack["mail_ack"], 2);
    relay.sync(home, &ack, |_, method, p| {
        assert_eq!(method, ACK);
        receive(peer, method, &p)
    })?;
    assert!(peer.has(
        "SELECT 1 FROM peer_receipts WHERE request=? AND mail_acked=2",
        [q.s("request")]
    )?);
    assert!(home.has(
        "SELECT 1 FROM peer_questions WHERE request=? AND finished IS NOT NULL
        AND state='sent' AND mail_ack=0 AND mail_notify=0",
        [q.s("request")]
    )?);
    Ok(())
}

fn reconnect_during_pull(in_probe: bool) -> Result<()> {
    stores(|home, peer, chat| {
        let other = Store::open(&home.root.join("elsewhere"))?;
        other.call("bot.save", &json!({"name":"Echo"}))?;
        home.exec(
            "INSERT INTO pod_servers(id,machine,name,core,cli,created)
            VALUES(?,'east','Second','core-bb','herdr-bots',0)",
            [servers::identity(&other)?],
        )?;
        let q = reserved(home, peer, chat, "question", None, true)?;
        let first = delivery::claim(home)?.unwrap();
        let result = contact_mail(home, &first, |_, method, _| {
            assert_eq!(method, "peer.accept");
            Ok(|body: V| -> Result<V> {
                peer.tx(true, || {
                    delivery::accept(peer, &body, &mut Effects::default())
                })?;
                bail!("受領後に応答が消失")
            })
        });
        assert!(result.is_err());
        delivery::settle(home, &first, result)?;
        let a = due(home, &q)?;
        assert_eq!(a["state"], "unknown");
        assert_eq!(a["reachable"], 0);
        let b = Store::open(&home.root)?;
        let snapshot = || {
            home.one(
                "SELECT * FROM peer_questions WHERE request=?",
                [q.s("request")],
            )
        };
        let settled = std::cell::RefCell::new(V::Null);
        let reconnect = || -> Result<()> {
            // Same environment, core and CLI. Reproduce the wakeup in servers.register.
            assert_eq!(
                b.exec(
                    "UPDATE peer_questions SET due=0 WHERE (finished IS NULL OR mail_ack>0)
                 AND reachable=0 AND json_extract(member,'$.environmentId')=?",
                    [servers::identity(peer)?],
                )?,
                1
            );
            let claimed = delivery::claim(&b)?.unwrap();
            assert_eq!(claimed["request"], a["request"]);
            let mut relay = Relay::default();
            relay.sync(&b, &claimed, |_, method, p| {
                assert_eq!(method, PULL);
                let page = receive(peer, method, &p)?;
                assert_eq!(page["items"][0]["sequence"], 1);
                Ok(page)
            })?;
            let ack = delivery::claim(&b)?.unwrap();
            assert_eq!(ack["mail_notify"], 0);
            assert_eq!(ack["mail_ack"], 1);
            relay.sync(&b, &ack, |_, method, p| {
                assert_eq!(method, ACK);
                receive(peer, method, &p)
            })?;
            let done = snapshot()?;
            assert_eq!(done["state"], "sent");
            assert_eq!(done["mail_ack"], 0);
            assert!(done["finished"].is_null());
            assert!(peer.has(
                "SELECT 1 FROM peer_receipts WHERE request=? AND mail_acked=1",
                [q.s("request")]
            )?);
            settled.replace(done);
            Ok(())
        };
        let result = Relay::default().sync_checked(home, &a, |_, method, _| {
            assert_eq!(method, PULL);
            if in_probe {
                reconnect()?;
            }
            Ok(|p: V| {
                assert!(
                    !in_probe,
                    "stale pull submitted after the second process advanced"
                );
                assert_eq!(p["conversations"][0]["after"], 0);
                reconnect()?;
                let page = receive(peer, PULL, &p)?;
                assert_eq!(page["items"], json!([]));
                Ok(page)
            })
        });
        if in_probe {
            assert!(result.is_err());
        } else {
            result?;
        }
        // The obsolete retry must leave even the newer due time untouched.
        assert_eq!(snapshot()?, *settled.borrow());
        delivery::settle(home, &first, Err(anyhow!("late transport failure")))?;
        assert_eq!(snapshot()?, *settled.borrow());
        let reopened = Store::open(&home.root)?;
        let same_host = admitted(&reopened, peer, chat, "question")?;
        let other_host = admitted(&reopened, &other, chat, "question")?;
        answer(peer, &q, "再接続後の回答")?;
        answer(peer, &same_host, "別の会話")?;
        answer(&other, &other_host, "別の登録")?;
        // Both conversations on this route should progress in the same batch.
        reopened.exec("UPDATE peer_questions SET due=0", [])?;
        let poll = delivery::claim(&reopened)?.unwrap();
        assert_eq!(poll["request"], q["request"]);
        let revision = reopened.root.join("updates/revision");
        let before = fs::read(&revision)?;
        let mut relay = Relay::default();
        relay.sync(&reopened, &poll, |_, method, p| {
            assert_eq!(method, PULL);
            assert_eq!(p["conversations"][0]["after"], 1);
            let page = receive(peer, method, &p)?;
            assert_eq!(array(&page, "items", PAGE)?.len(), 2);
            assert_eq!(page["items"][0]["sequence"], 2);
            Ok(page)
        })?;
        assert_ne!(fs::read(&revision)?, before);
        // The other registration stayed ready even as this batch was imported.
        let other_poll = delivery::claim(&reopened)?.unwrap();
        assert_eq!(other_poll["request"], other_host["request"]);
        relay.sync(&reopened, &other_poll, |_, method, p| {
            assert_eq!(method, PULL);
            receive(&other, method, &p)
        })?;
        let ack = delivery::claim(&reopened)?.unwrap();
        assert_eq!(ack["mail_notify"], 0);
        assert_eq!(ack["mail_ack"], 2);
        relay.sync(&reopened, &ack, |_, method, p| {
            assert_eq!(method, ACK);
            assert_eq!(array(&p, "acknowledgments", PAGE)?.len(), 2);
            receive(peer, method, &p)
        })?;
        let other_ack = delivery::claim(&reopened)?.unwrap();
        assert_eq!(other_ack["request"], other_host["request"]);
        relay.sync(&reopened, &other_ack, |_, method, p| {
            assert_eq!(method, ACK);
            receive(&other, method, &p)
        })?;
        for (row, remote, body) in [
            (&q, peer, "再接続後の回答"),
            (&same_host, peer, "別の会話"),
            (&other_host, &other, "別の登録"),
        ] {
            assert_eq!(
                remote.one(
                    "SELECT count(*) AS n FROM peer_receipts WHERE request=? AND mail_acked=2",
                    [row.s("request")]
                )?["n"],
                1
            );
            assert_eq!(reopened.one("SELECT count(*) AS n FROM messages WHERE reply_to=? AND role='answer' AND body=?",
                params![row["post"],body])?["n"], 1);
        }
        assert!(delivery::claim(&reopened)?.is_none());
        Ok(())
    })
}

#[test]
fn direct_mail_pull_rechecks_admission_after_reconnect_in_probe() -> Result<()> {
    reconnect_during_pull(true)
}

#[test]
fn direct_mail_pull_discards_stale_empty_page_after_reconnect() -> Result<()> {
    reconnect_during_pull(false)
}

#[test]
fn direct_mail_pull_ends_unsent_requests_on_initial_probe_failure() -> Result<()> {
    for modern in [true, false] {
        stores(|home, peer, chat| {
            let q = reserved(home, peer, chat, "question", None, modern)?;
            let first = delivery::claim(home)?.unwrap();
            assert!(first["started"].is_null());
            let result = contact_mail::<fn(V) -> Result<V>>(home, &first, |_, method, _| {
                assert_eq!(method, "peer.accept");
                bail!("machine-id の照会失敗")
            });
            delivery::settle(home, &first, result)?;
            let reopened = Store::open(&home.root)?;
            let outcome = messages::outcome(&reopened, &json!({"message":q["request"]}))?;
            assert_eq!(outcome["outcome"], "dropped");
            assert!(outcome.s("error").contains("送信していません"));
            assert!(outcome.s("error").contains("machine-id"));
            assert_eq!(
                reopened.one(
                    "SELECT count(*) AS n FROM messages WHERE role='failure'
                    AND reply_to=? AND body=?",
                    params![q["post"], outcome["error"]]
                )?["n"],
                1
            );
            assert!(!peer.has("SELECT 1 FROM peer_receipts", [])?);
            reopened.exec("UPDATE peer_questions SET due=0", [])?;
            assert!(delivery::claim(&reopened)?.is_none());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn direct_mail_pull_preserves_uncertainty_after_submission() -> Result<()> {
    for modern in [true, false] {
        stores(|home, peer, chat| {
            let q = reserved(home, peer, chat, "status", None, modern)?;
            let first = delivery::claim(home)?.unwrap();
            let result = contact_mail(home, &first, |_, method, _| {
                assert_eq!(method, "peer.accept");
                Ok(|body: V| -> Result<V> {
                    peer.tx(true, || {
                        delivery::accept(peer, &body, &mut Effects::default())
                    })?;
                    bail!("受領後に応答が消失")
                })
            });
            assert!(result.is_err());
            delivery::settle(home, &first, result)?;
            let reopened = Store::open(&home.root)?;
            let check = due(&reopened, &q)?;
            assert_eq!(check["state"], "unknown");
            assert_eq!(enabled(&check), modern);
            let unavailable = |_: &V, method: &str, _: &V| -> Result<fn(V) -> Result<V>> {
                assert_eq!(method, if modern { PULL } else { "peer.status" });
                bail!("machine-id の照会失敗")
            };
            if modern {
                assert!(
                    Relay::default()
                        .sync_checked(&reopened, &check, unavailable)
                        .is_err()
                );
            } else {
                let result = contact_mail(&reopened, &check, unavailable);
                assert!(result.is_err());
                delivery::settle(&reopened, &check, result)?;
            }
            let p = json!({"message":q["request"]});
            assert_eq!(messages::outcome(&reopened, &p)?["outcome"], "pending");
            if modern {
                pull_final(&reopened, peer, &q)?;
            } else {
                let check = due(&reopened, &q)?;
                let reply = contact_mail(&reopened, &check, |_, method, _| {
                    assert_eq!(method, "peer.status");
                    Ok(|p: V| delivery::status(peer, &p))
                })?;
                delivery::settle(&reopened, &check, Ok(reply))?;
            }
            assert_eq!(messages::outcome(&reopened, &p)?["outcome"], "unanswered");
            assert!(!reopened.has("SELECT 1 FROM messages WHERE role='failure'", [])?);
            assert_eq!(
                peer.one("SELECT count(*) AS n FROM peer_receipts", [])?["n"],
                1
            );
            assert!(delivery::claim(&reopened)?.is_none());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn direct_mail_pull_keeps_notices_deleted_before_first_poll() -> Result<()> {
    for follow in [false, true] {
        stores(|home, peer, chat| {
            let bot = peer.one("SELECT id FROM bots WHERE name='Echo'", [])?["id"].clone();
            let dest = peer.call("chat.new", &json!({"bot":bot,"title":"受信先"}))?;
            let to = dest.s("chat");
            let (notice, answer) = if follow {
                let q = reserved(home, peer, chat, "question", Some(to), true)?;
                let sent = deliver(home, peer, &q)?;
                let receipt = peer.one(
                    "SELECT message FROM peer_receipts WHERE request=?",
                    [q.s("request")],
                )?;
                peer.tx(true, || {
                    crate::mail::change(
                        peer,
                        "local.reply",
                        &json!({"chat":to,"message":receipt["message"],"body":"回答"}),
                        &mut Effects::default(),
                    )
                })?;
                pull_final(home, peer, &sent)?;
                messages::reserved_reply(home, peer, chat, &servers::listed(home)?.remove(0))?
            } else {
                (
                    reserved(home, peer, chat, "status", Some(to), true)?,
                    V::Null,
                )
            };
            let sent = deliver(home, peer, &notice)?;
            assert!(sent["finished"].is_null());
            let envelope: V = serde_json::from_str(sent.s("envelope"))?;
            assert_eq!(envelope["type"], "status");
            assert_eq!(envelope["replyTo"].is_string(), follow);
            let expected = json!({"received":true,"finished":true});
            assert!(peer.has(
                "SELECT 1 FROM peer_receipts WHERE request=? AND mail_result=? AND mail_acked=0",
                params![sent["request"], expected]
            )?);
            if follow {
                assert!(home.has(
                    "SELECT 1 FROM messages WHERE id=? AND consumed=0",
                    params![answer["id"]]
                )?);
            }
            peer.call("chat.delete", &json!({"chat":to,"bot":bot,"confirm":true}))?;
            let reopened = Store::open(&peer.root)?;
            assert!(!reopened.has("SELECT 1 FROM messages WHERE chat=?", [to])?);
            assert_eq!(delivery::status(&reopened, &envelope)?, expected);
            pull_final(home, &reopened, &sent)?;
            assert!(!home.has("SELECT 1 FROM messages WHERE role='failure'", [])?);
            if follow {
                assert!(home.has(
                    "SELECT 1 FROM messages WHERE id=? AND consumed=1",
                    params![answer["id"]]
                )?);
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn direct_mail_pull_blocks_retry_of_final_peer_failure_only() -> Result<()> {
    stores(|home, peer, chat| {
        let q = admitted(home, peer, chat, "question")?;
        let receipt = peer.one(
            "SELECT message,chat FROM peer_receipts WHERE request=?",
            [q.s("request")],
        )?;
        let cid = receipt.s("chat");
        let mid = receipt.n("message");
        peer.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
        let m = peer.one("SELECT * FROM messages WHERE id=?", [mid])?;
        peer.tx(true, || {
            turns::fail_delivery(
                peer,
                &peer.chat(cid)?,
                &m,
                "running",
                "処理失敗",
                &mut Effects::default(),
            )
        })?;
        let snapshot = || {
            peer.one(
                "SELECT m.delivery,m.error,m.outcome,m.consumed,r.mail_result,r.mail_acked
            FROM messages m JOIN peer_receipts r ON r.message=m.id AND r.chat=m.chat WHERE m.id=?",
                [mid],
            )
        };
        let mut expected = snapshot()?;
        assert_eq!(expected["delivery"], "failed");
        assert_eq!(expected["outcome"], "failed");
        assert!(expected.yes("consumed"));
        assert!(expected.s("mail_result").contains("処理失敗"));
        assert_eq!(expected["mail_acked"], 0);
        let retry = |id: i64, fx: &mut Effects| {
            peer.tx(true, || {
                rooms::change(peer, "message.retry", &json!({"chat":cid,"id":id}), fx)
            })
        };
        for after_ack in [false, true] {
            if after_ack {
                pull_final(home, peer, &q)?;
                expected["mail_acked"] = json!(2);
            }
            let mut fx = Effects::default();
            let err = retry(mid, &mut fx).unwrap_err();
            assert!(err.to_string().contains("結果が確定"));
            assert!(fx.wake.is_empty());
            assert_eq!(snapshot()?, expected);
        }
        assert_eq!(
            home.one(
                "SELECT count(*) AS n FROM messages WHERE role='failure'
            AND reply_to=? AND body='処理失敗'",
                params![q["post"]]
            )?["n"],
            1
        );
        let owner = peer.add(cid, "owner", "もう一度", true, &json!({}))?;
        peer.exec("UPDATE messages SET delivery='failed' WHERE id=?", [owner])?;
        let mut fx = Effects::default();
        retry(owner, &mut fx)?;
        assert_eq!(fx.wake, vec![cid.to_owned()]);
        assert!(peer.has(
            "SELECT 1 FROM messages WHERE id=? AND delivery='queued'",
            [owner]
        )?);
        Ok(())
    })
}

#[test]
fn direct_mail_pull_rechecks_the_registration_after_the_probe() -> Result<()> {
    for change in ["remove", "replace", "disable"] {
        for phase in ["peer.accept", "peer.status", PULL, ACK] {
            stores(|home, peer, chat| {
                let q = reserved(home, peer, chat, "question", None, phase != "peer.status")?;
                let first = if phase == "peer.accept" {
                    delivery::claim(home)?.unwrap()
                } else {
                    let sent = deliver(home, peer, &q)?;
                    assert_eq!(enabled(&sent), phase != "peer.status");
                    let poll = due(home, &sent)?;
                    if phase == ACK {
                        answer(peer, &q, "回答")?;
                        Relay::default()
                            .sync(home, &poll, |_, method, p| receive(peer, method, &p))?;
                        let ack = delivery::claim(home)?.unwrap();
                        assert_eq!(ack["mail_ack"], 2);
                        ack
                    } else {
                        poll
                    }
                };
                let probed = std::cell::Cell::new(false);
                let interrupt = |host: &V, method: &str, _: &V| {
                    assert_eq!(method, phase);
                    probed.set(true);
                    let op = if change == "disable" {
                        "servers.disable"
                    } else {
                        "servers.remove"
                    };
                    servers::call(home, op, &json!({"environmentId":host["environmentId"]}))?;
                    if change == "replace" {
                        home.exec(
                            "INSERT INTO pod_servers(id,machine,name,core,cli,created)
                          VALUES(?,'west','Lab','core-aa','herdr-bots',0)",
                            [servers::identity(peer)?],
                        )?;
                    }
                    Ok(|_: V| -> Result<V> { panic!("submitted a withdrawn request") })
                };
                if enabled(&first) {
                    assert!(
                        Relay::default()
                            .sync_checked(home, &first, interrupt)
                            .is_err()
                    );
                } else {
                    let result = contact_mail(home, &first, interrupt);
                    assert!(result.is_err() || result?["rejected"].is_string());
                }
                assert!(probed.get());
                assert!(!peer.has("SELECT 1 FROM peer_receipts WHERE mail_acked>0", [])?);
                if phase == "peer.accept" {
                    assert!(!peer.has("SELECT 1 FROM peer_receipts", [])?);
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[test]
fn direct_mail_pull_same_bot_id_on_two_hosts_and_legacy_status() -> Result<()> {
    stores(|home, peer, chat| {
        let other = Store::open(&home.root.join("elsewhere"))?;
        let duplicate = other.root.join("bot");
        fs::create_dir(&duplicate)?;
        let id = peer.one("SELECT id FROM bots WHERE name='Echo'", [])?["id"].clone();
        other.exec(
            "INSERT INTO bots(id,name,home,face,color,folder,project,agent,model,created)
            VALUES(?,'Echo',?,'A1','#b3dbf4','','','codex','',1)",
            params![id, duplicate],
        )?;
        other.new_chat(&other.bot(id.as_str().unwrap())?, "Echo", "home", &V::Null)?;
        home.exec(
            "INSERT INTO pod_servers(id,machine,name,core,cli,created)
            VALUES(?,'east','Second','core-bb','herdr-bots',0)",
            [servers::identity(&other)?],
        )?;
        let a = admitted(home, peer, chat, "question")?;
        let b = admitted(home, &other, chat, "question")?;
        answer(peer, &a, "西")?;
        answer(&other, &b, "東")?;
        let first = delivery::claim(home)?.unwrap();
        Relay::default().sync_checked(home, &first, |_, method, _| {
            assert_eq!(method, PULL);
            servers::call(
                home,
                "servers.remove",
                &json!({"environmentId":servers::identity(&other)?}),
            )?;
            Ok(|p: V| {
                assert_eq!(p["conversations"].as_array().unwrap().len(), 1);
                assert_eq!(p["conversations"][0]["requestId"], a["request"]);
                receive(peer, PULL, &p)
            })
        })?;
        assert!(!home.has(
            "SELECT 1 FROM messages WHERE role='answer' AND body='東'",
            []
        )?);
        assert!(home.has(
            "SELECT 1 FROM messages WHERE role='answer' AND body='西'",
            []
        )?);
        let ack = delivery::claim(home)?.unwrap();
        Relay::default().sync(home, &ack, |_, method, p| receive(peer, method, &p))?;
        let old = reserved(home, peer, chat, "question", None, false)?;
        let sent = deliver(home, peer, &old)?;
        assert!(!enabled(&sent));
        answer(peer, &old, "旧版")?;
        let check = due(home, &sent)?;
        let reply = contact_mail(home, &check, |_, method, _| {
            assert_eq!(method, "peer.status");
            Ok(|p: V| delivery::status(peer, &p))
        })?;
        assert_eq!(reply["answer"], "旧版");
        delivery::settle(home, &check, Ok(reply))?;
        assert!(delivery::claim(home)?.is_none());
        Ok(())
    })
}

#[test]
fn direct_mail_pull_retries_notification_before_ack() -> Result<()> {
    stores(|home, peer, chat| {
        let a = admitted(home, peer, chat, "question")?;
        answer(peer, &a, "保存した回答")?;
        let revision = home.root.join("updates/revision");
        if revision.is_file() {
            fs::remove_file(&revision)?;
        }
        fs::create_dir(&revision)?;
        let first = delivery::claim(home)?.unwrap();
        Relay::default().sync(home, &first, |_, method, p| receive(peer, method, &p))?;
        assert!(home.has(
            "SELECT 1 FROM peer_questions WHERE request=? AND finished IS NOT NULL
            AND mail_ack=2 AND mail_notify=1",
            [a.s("request")]
        )?);
        fs::remove_dir(&revision)?;
        let reopened = Store::open(&home.root)?;
        let ready = admitted(&reopened, peer, chat, "question")?;
        answer(peer, &ready, "別の回答")?;
        let mut relay = Relay::default();
        let other = due(&reopened, &ready)?;
        relay.sync(&reopened, &other, |_, method, p| receive(peer, method, &p))?;
        let ack = due(&reopened, &ready)?;
        // The held notification must be excluded even if its retry is due.
        reopened.exec(
            "UPDATE peer_questions SET due=0 WHERE request=?",
            [a.s("request")],
        )?;
        relay.sync(&reopened, &ack, |_, method, p| {
            assert_eq!(method, ACK);
            assert_eq!(p["acknowledgments"].as_array().unwrap().len(), 1);
            receive(peer, method, &p)
        })?;
        assert!(peer.has(
            "SELECT 1 FROM peer_receipts WHERE mail_acked=0 AND request=?",
            [a.s("request")]
        )?);
        let before = fs::read(&revision)?;
        let notify = delivery::claim(&reopened)?.unwrap();
        assert_eq!(notify["mail_notify"], 1);
        relay.sync(&reopened, &notify, |_, _, _| {
            panic!("ack before notification")
        })?;
        let notified = fs::read(&revision)?;
        assert_ne!(before, notified);
        let ack = delivery::claim(&reopened)?.unwrap();
        assert_eq!(ack["mail_notify"], 0);
        assert!(
            relay
                .sync(&reopened, &ack, |_, method, p| {
                    assert_eq!(method, ACK);
                    receive(peer, method, &p)?;
                    bail!("lost acknowledgment")
                })
                .is_err()
        );
        let again = due(&reopened, &ack)?;
        relay.sync(&reopened, &again, |_, method, p| receive(peer, method, &p))?;
        assert_eq!(fs::read(&revision)?, notified);
        assert_eq!(
            reopened.one(
                "SELECT count(*) AS n FROM messages WHERE role='answer' AND reply_to=?",
                params![a["post"]]
            )?["n"],
            1
        );
        assert!(peer.has(
            "SELECT 1 FROM peer_receipts WHERE mail_acked=2 AND request=?",
            [a.s("request")]
        )?);
        Ok(())
    })
}

#[test]
fn direct_mail_pull_keeps_reply_after_receiving_chat_is_deleted() -> Result<()> {
    stores(|home, peer, chat| {
        let bot = peer.one("SELECT id FROM bots WHERE name='Echo'", [])?["id"].clone();
        let dest = peer.call("chat.new", &json!({"bot":bot,"title":"受信先"}))?;
        let to = dest.s("chat");
        let q = reserved(home, peer, chat, "question", Some(to), true)?;
        let sent = deliver(home, peer, &q)?;
        let mid = peer.one(
            "SELECT message FROM peer_receipts WHERE request=?",
            [q.s("request")],
        )?["message"]
            .clone();
        let body = format!("回答 {}", peer.root.display());
        peer.tx(true, || {
            crate::mail::change(
                peer,
                "local.reply",
                &json!({"chat":to,"message":mid,"body":body}),
                &mut Effects::default(),
            )
        })?;
        let mut p = request(home, peer)?;
        p["conversations"] = json!([key(&sent, false)?]);
        let original = receive(peer, PULL, &p)?;
        assert_eq!(original["items"][0]["sequence"], 2);
        assert!(original["items"][0].s("payload").contains("回答 [local]"));
        assert!(
            !original["items"][0]
                .s("payload")
                .contains(peer.root.to_str().unwrap())
        );
        // Simulate a lost response. The receiver's history is deleted before
        // the home can persist the result or acknowledge receipt.
        peer.call("chat.delete", &json!({"chat":to,"bot":bot,"confirm":true}))?;
        let reopened = Store::open(&peer.root)?;
        assert!(!reopened.has("SELECT 1 FROM messages WHERE chat=?", [to])?);
        let first = due(home, &sent)?;
        Relay::default().sync(home, &first, |_, method, p| {
            let replay = receive(&reopened, method, &p)?;
            assert_eq!(replay["items"], original["items"]);
            Ok(replay)
        })?;
        let ack = delivery::claim(home)?.unwrap();
        Relay::default().sync(home, &ack, |_, method, p| receive(&reopened, method, &p))?;
        assert_eq!(receive(&reopened, PULL, &p)?["items"], json!([]));
        assert_eq!(
            home.one(
                "SELECT count(*) AS n FROM messages WHERE role='answer' AND body='回答 [local]'",
                []
            )?["n"],
            1
        );
        let next = peer.call("chat.new", &json!({"bot":bot,"title":"未回答"}))?;
        let unanswered = reserved(home, peer, chat, "question", next["chat"].as_str(), true)?;
        let pending = deliver(home, peer, &unanswered)?;
        peer.exec(
            "UPDATE messages SET delivery='canceled' WHERE chat=?",
            [next.s("chat")],
        )?;
        peer.call(
            "chat.delete",
            &json!({"chat":next["chat"],"bot":bot,"confirm":true}),
        )?;
        p["conversations"] = json!([key(&pending, false)?]);
        let missing = receive(&reopened, PULL, &p)?;
        assert!(missing["items"][0].s("payload").contains("削除"));
        assert!(!missing["items"][0].s("payload").contains("[local]"));
        Ok(())
    })
}
