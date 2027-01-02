//! Integration tests with real isolated hc terminals, Git worktrees and offline AI peers.
use super::*;

cases!(hc:
    profile_import_authenticated_cli,
    profile_same_agent_catalog_cli,
    fork_run_owner_only,
    mod_settings,
    connector_settings,
    connectors,
    github_owner_access,
    github_offer_card,
    github_requester_cursor,
    github_handoff,
    github_comments,
    github_shared_thread_context,
    github_switch_discards_legacy_session,
    github_legacy_queued_input_does_not_fail_worker,
    github_auto,
    github_reply_backoff,
    github_scoped_draft,
    github_events,
    claude_memory,
    claude_managed_tools,
    claude_plan_wire,
    claude_permission_fallback,
    live_claude_permission,
    live_plan_permission,
    live_codex_permission,
    claude_conversation_plan,
    codex_conversation_plan,
    codex_plan_handover_retry,
    codex_soul_context,
    background_declared_caller,
    codex_review_notice,
    codex_launch_controls,
    answered_worker_after_restart,
    legacy_worker_question,
    worker_in_existing_conversation,
    standalone_project_automation,
    scheduled_workspace_choices,
    preserve_agent_memory,
    reduce_restored_oversize_memory,
    absolute_worker_brief_keeps_project_guidance,
    distinct_recent_item_actions,
    conversation,
    worker_retention_result_and_release,
    resend_expired_worker_launch,
    placed_worker_retry_and_dock,
    worker_delivery_modes,
    worker_claude_delivery_modes,
    dispatch_question_links,
    worker_asks_creator,
    completed_worker_asks_parent,
    same_worker_followup,
    owner_turn_choices,
    agent_takes_mail,
    trusted_workspace_setup,
    gated_plan_and_explicit_recipient,
    owner_batch_delivers_once_to_live_coordinator,
    owner_worker_commands,
    worker,
    group,
    group_close_after_notification_failure,
    group_thread_context,
    room_mentions_and_recovery,
    group_steer,
    group_steer_refusals,
    group_steer_live_queue_preference,
    claude_group_steer,
    claude_group_woken_reply,
    compact_and_mention_audience,
    provider_compaction_dialects,
    reload_at_turn_boundary,
    worker_proposal_and_journal,
    nested_worker_request,
    nested_dispatched_worker,
    automatic_worker,
    two_workers_and_conversation_lifecycle,
    home_switch,
    reserved_provider_switch_quotes_old_history,
    abandon_worker_without_deleting_the_workspace,
    worker_question_and_artifact,
    cancel_chat_watch,
    quiet_run_delivery,
    usage_is_per_session,
    retry_once_and_automation,
    automation_destinations_and_prechecks,
    schedule_idempotent_manual_start,
    timer_singleton,
    stopped_history,
    pause_during_open,
    queue_stop_and_retry,
    queue_interrupt_turn,
    queue_claude_interrupt,
    queue_interrupt_switch,
    queue_split_switch,
    queue_split_steer,
    queue_claude_ready,
    multiple_recipients,
    worker_does_not_erase_owner_decision,
    user_input_protocols,
    group_user_input_protocols,
    group_waiting_checkback_questions,
    approval_protocols,
    approval_waits_for_its_owner,
    words_before_the_answer,
    codex_plan_and_open_question,
    codex_goal_turns,
    form_requests,
    recover_abrupt_exit,
    terminal_exit_is_settled_at_once,
    claude_background_lost_with_terminal,
    claude_card_after_a_follow_up,
    peer_independent_receipts,
    reuse_reset_and_takeover,
    rerun_keeps_occurrence_and_cancellation_is_local,
    owner_kickoff_and_failed_automation,
    claude_automation_background,
    claude_late_reply_keeps_its_question,
    claude_late_reply_endings,
    claude_late_reply_outlives_idle,
    claude_worker_waits_for_late_reply,
    claude_worker_overlapping_late_reply,
    claude_rewind_discards_late_reply,
    claude_interrupt_withdraws_waiting_input,
    claude_group_ended_process_rests,
    claude_background_allows_mode_change,
    claude_late_reply_that_cannot_start,
    claude_group_handback_reply,
    owner_suggestion_to_task_and_tidy,
    owner_session_dispatch_and_gate,
    owner_manual_reply_delivery,
    peer_ownership,
    spec_run,
    parallel_plan,
    shared_coordinator,
    scoped_coordinator,
    joining_coordinator,
    idle_plan_terminals,
    plan_process_exit,
    worker_operator_close,
    live_plan_handover,
    delegated_question,
    delegated_unanswered,
    delegated_waiting_owner,
    delegated_deleted,
    delegated_handover,
    delegated_held_handover,
    delegated_after_check,
    plan_base_drift,
    worker_lifecycle_gate,
    worker_lifecycle_receipts,
    worker_queued_retry_after_reply,
    worker_rejected_before_ready,
    worker_unconfirmed_start,
    worker_late_start,
    worker_waits_requested_budget,
    worker_no_report,
    all_cli_sessions,
    retry_limits,
    usage_limit_goes_on_by_itself,
    recover_core,
    take_space,
    agy_read_only,
    agy_event_quotes,
    worker_quota,
    disconnected_cli,
    worker_permission_kinds,
    session_grants,
);

fn profile_same_agent_catalog_cli(t: &Lab) {
    let made = t.call("bot.save", json!({"name":"モデル照合","agent":"codex"}));
    let id = &made["bot"];
    let original = t.profile(id);
    let controls = Path::new(text(&original["home"])).join(".pod-launch-controls");
    let set = |flag: &str, value: &str, success: bool| {
        let out = t.command(CLI).args(["bot","set","--bot",text(id),flag,value]).output().unwrap();
        assert_eq!(out.status.success(), success, "{flag} {value} {:?} {:?}", out.stdout, out.stderr);
        let saved = t.profile(id);
        assert_eq!(saved["permission"], original["permission"]);
        assert_eq!(saved["agent"], "codex");
        saved
    };
    let listed = "observed-test-model";
    assert_eq!(set("--model",listed,false)["revision"], original["revision"]);
    fs::write(&controls, "").unwrap();
    assert_eq!(set("--model","unlisted",false)["revision"], original["revision"]);
    assert_eq!(set("--model",listed,true)["model"], listed);
    assert_eq!(set("--effort","high",false)["effort"], "");
    let saved = set("--effort","xhigh",true);
    assert_eq!(saved["effort"], "xhigh");
    fs::remove_file(&controls).unwrap();
    assert_eq!(set("--model",listed,true)["revision"], saved["revision"]);
    assert_eq!(set("--effort","xhigh",true)["revision"], saved["revision"]);
    assert_eq!(set("--effort","default",true)["effort"], "");
    assert_eq!(set("--model","default",true)["model"], "");
}

fn profile_import_authenticated_cli(t:&Lab) {
    let bot=t.call("bot.save",json!({"name":"取込","agent":"codex"}));
    t.send(&bot["chat"],"取込カードを検査");
    let (data,_)=t.reply(&bot["chat"],"取込カードの検査完了");
    let cards=rows(&data["messages"]).iter().filter(|m| m["role"]=="import").collect::<Vec<_>>();
    assert_eq!(cards.len(),2);
    assert_eq!(cards[0]["card"]["presentation"],"bot-import-plan");
    assert_eq!(cards[0]["card"]["botImportPlan"]["botId"],bot["bot"]);
    assert_eq!(cards[0]["card"]["botImportPlan"]["items"][1]["to"],"休止");
    assert!(text(&cards[1]["card"]["text"]).contains("2 件"));
}

fn fork_run_owner_only(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"分岐元","agent":"codex"}));
    let source = &bot["chat"];
    let db = t.db();
    db.execute("INSERT INTO runs(chat,title,created) VALUES(?,'計画',1)",[text(source)]).unwrap();
    let run = db.last_insert_rowid();
    db.execute("INSERT INTO gates(run,body,created) VALUES(?,'未回答',1)",[run]).unwrap();
    db.execute("INSERT INTO messages(chat,role,body,created,delivery) VALUES(?,'agent','回答',1,'saved')",[text(source)]).unwrap();
    let view = t.chat(source);
    let fork = t.call("chat.fork",json!({"chat":source,"id":db.last_insert_rowid(),
        "expectedRoot":view["root"],"expectedEnvironment":view["environmentId"]}));
    let target = &fork["chat"];
    assert_eq!(fork["activeRuns"],json!([run.to_string()]));
    let params = json!({"source":source,"chat":target,"id":run.to_string(),
        "expectedRoot":view["root"],"expectedEnvironment":view["environmentId"]});
    t.send(target,&format!("引継ぎ操作の拒否を検査\n{params}"));
    t.reply(target,"本人の操作を待ちます");
    let coordinator = || db.query_row("SELECT chat FROM runs WHERE id=?",[run],|row| row.get::<_,String>(0)).unwrap();
    assert_eq!(coordinator(),text(source));
    t.call("chat.useForkRun",params);
    assert_eq!(coordinator(),text(target));
}

fn codex_review_notice(t: &Lab) {
    let chat=t.bot("審査");
    t.send(&chat,"審査通知を確認");
    let (result,_)=t.reply(&chat,"審査通知を確認");
    let notes=rows(&result["messages"]).iter().filter(|m|m["purpose"]=="codex-review-denied").collect::<Vec<_>>();
    assert_eq!(notes.len(),1);
    assert_eq!(notes[0]["role"],"notice");
    assert!(text(&notes[0]["body"]).contains("テスト用の拒否"));
    assert!(rows(&result["approvals"]).is_empty());
}

fn codex_soul_context(t: &Lab) {
    for version in ["0.175.0", "0.174.0"] {
        let bot = t.call("bot.save", json!({"name":format!("役割 {version}"),"agent":"codex"}));
        let chat = &bot["chat"];
        let profile = t.profile(&bot["bot"]);
        let home = Path::new(text(&profile["home"]));
        fs::write(home.join(".pod-soul-context"), version).unwrap();
        let step = |message: &str| -> V {
            t.send(chat, message);
            t.reply(chat, message);
            let wire = home.join(".pod-soul-wire");
            let observed: V = serde_json::from_slice(&fs::read(&wire).unwrap()).unwrap();
            fs::remove_file(wire).unwrap();
            assert!(text(&observed["body"]).contains(message));
            observed
        };
        fs::write(home.join("SOUL.md"), "SOUL-INITIAL").unwrap();
        let first = step("最初の役割");
        assert!(text(&first["launch"]).contains("SOUL-INITIAL"));
        assert!(first["context"].is_null());
        fs::write(home.join("SOUL.md"), "SOUL-CHANGED").unwrap();
        let changed = step("変更後の役割");
        if version == "0.174.0" {
            assert!(changed["context"].is_null());
            assert!(text(&changed["body"]).contains("SOUL-CHANGED"));
            continue;
        }
        let soul = &changed["context"]["orca_soul"];
        assert_eq!(soul["kind"], "application");
        assert!(text(&soul["value"]).contains("SOUL-CHANGED"));
        assert!(text(&soul["value"]).contains("[Sent "));
        assert!(!text(&changed["body"]).contains("SOUL-CHANGED"));
        let same = step("役割を維持");
        assert!(same["context"].is_null());
        assert!(!text(&same["body"]).contains("SOUL-CHANGED"));
        let long = "漢".repeat(13_500);
        fs::write(home.join("SOUL.md"), &long).unwrap();
        let large = step("長い役割");
        assert!(text(&large["body"]).contains(&long));
        let notice = &large["context"]["orca_soul"];
        assert_eq!(notice["kind"], "application");
        assert!(text(&notice["value"]).contains("SOUL.md"));
        assert!(!text(&notice["value"]).contains(&long));
    }
}

fn codex_launch_controls(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"モデル設定","agent":"codex"}));
    let id = &bot["bot"];
    let chat = &bot["chat"];
    let profile = t.profile(id);
    fs::write(Path::new(text(&profile["home"])).join(".pod-launch-controls"), "").unwrap();
    let save = |options: V| {
        t.call("bot.controls", json!({"bot":id,"revision":t.profile(id)["revision"],
            "updates":{"launch":{"model":"test-dispatch","options":options}}}));
    };
    save(json!({"effort":"xhigh","serviceTier":"priority"}));
    t.send(chat, "推論を選んだ送信");
    let (_, first) = t.reply(chat, "推論を選んだ送信");
    save(json!({}));
    t.send(chat, "推論を解除した送信");
    let (_, second) = t.reply(chat, "推論を解除した送信");
    assert_eq!(first["session"], second["session"]);
}

fn background_declared_caller(t: &Lab) {
    let bot=t.call("bot.save",json!({"name":"Ordinary","agent":"claude"}));
    let other=t.bot("Tidy");
    t.db().execute("INSERT INTO messages(chat,role,body,created,delivery,purpose) VALUES(?,'automation','tidy',1,'running','tidy')",[text(&other)]).unwrap();
    t.send(&bot["chat"],&format!("CALLER-SESSION-CHECK {}",text(&other)));
    t.reply(&bot["chat"],"異なる会話の整理を確認");
}

fn live_claude_permission(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"即時変更","agent":"claude","permission":"ask"}));
    let chat = &bot["chat"];
    t.send(chat, "Claude 応答中の権限変更を待つ");
    let view = until(|| {
        let v = t.chat(chat);
        (v["queue"]["interruptible"] == true).then_some(v)
    });
    let before = find(&view["chats"], "id", chat);
    let opener = num(&view["queue"]["turn"]);
    t.call("bot.controls", json!({"bot":bot["bot"],"revision":t.profile(&bot["bot"])["revision"],
        "updates":{"permission":"accept-edits"}}));
    let (_, after) = t.reply(chat, "実行中に acceptEdits を受理");
    assert_eq!(before["pid"], after["pid"]);
    let db = t.db();
    assert_eq!(db.query_row("SELECT json_extract(settings,'$.permission') FROM provider_turns WHERE message=?",
        [opener], |r| r.get::<_, String>(0)).unwrap(), "accept-edits");
    assert_eq!(db.query_row("SELECT count(*) FROM messages WHERE purpose='permission-next-message' AND reply_to=?",
        [opener], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

fn live_plan_permission(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"計画中の変更","agent":"claude","permission":"ask"}));
    let chat = &bot["chat"];
    let turn = t.call("chat.sendChecked", merge(queue_origin(&t.chat(chat), &bot),
        json!({"nonce":"plan-live","body":"/plan 計画中の権限変更","stagedTarget":null,"delivery":"queue-if-active"})));
    let wait = || t.wait_for(chat, "approvals", |a| a["chat"] == *chat && a["message"] == turn["message"]);
    let approval = wait();
    t.call("bot.controls", json!({"bot":bot["bot"],"revision":t.profile(&bot["bot"])["revision"],
        "updates":{"permission":"accept-edits"}}));
    assert_eq!(wait()["id"], approval["id"]);
    t.call("approval.answer", json!({"id":approval["id"],"allow":true}));
    t.reply(chat, "計画中の権限変更 acceptEdits");
}

fn live_codex_permission(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"次回変更","agent":"codex","permission":"ask"}));
    let chat = &bot["chat"];
    let home = path(&t.profile(&bot["bot"])["home"]).to_owned();
    t.send(chat, "追送設定の変更を待つ");
    until(|| home.join(".group-ready").is_file().then_some(()));
    let opener = num(&t.chat(chat)["queue"]["turn"]);
    let change = |mode: &str| {
        t.call("bot.controls", json!({"bot":bot["bot"],"revision":t.profile(&bot["bot"])["revision"],
            "updates":{"permission":mode}}));
    };
    let notices = || t.db().query_row("SELECT count(*) FROM messages WHERE role='notice'
        AND purpose='permission-next-message' AND reply_to=?", [opener], |r| r.get::<_, i64>(0)).unwrap();
    change("auto");
    until(|| (notices() == 1).then_some(()));
    change("ask");
    until(|| (notices() == 0).then_some(()));
    change("auto");
    until(|| (notices() == 1).then_some(()));
    fs::write(home.join(".group-release"), "").unwrap();
    t.reply(chat, "設定変更前の回答");
    t.send(chat, "Codex 次の権限を確認");
    t.reply(chat, "新規ターンの権限 auto_review");
    assert_eq!(notices(), 1);
}

fn claude_permission_fallback(t:&Lab) {
    let bot=t.call("bot.save",json!({"name":"権限の代替","agent":"claude","permission":"full-access"}));
    let chat=&bot["chat"];
    t.call("chat.configure",json!({"chat":chat,"permission":"full-access",
        "expected":{"bot":bot["bot"],"revision":t.profile(&bot["bot"])["revision"],
            "agent":"claude","model":"","effort":null,"permission":null}}));
    t.send(chat,"Claude 権限の代替");
    let view=until(|| {
        let v=t.chat(chat);
        (v["queue"]["interruptible"]==true).then_some(v)
    });
    let before=find(&view["chats"],"id",chat);
    assert_eq!(t.db().query_row("SELECT json_extract(settings,'$.permission') FROM provider_turns WHERE message=?",
        [num(&view["queue"]["turn"])], |r|r.get::<_,String>(0)).unwrap(), "auto");
    t.call("chat.send",json!({"chat":chat,"body":"代替の追記","steer":true}));
    let (_,after)=t.reply(chat,"追記を auto で受理");
    assert_eq!(after["pid"],before["pid"]);
    t.send(chat,"Claude 実際は承認待ち");
    t.reply(chat,"報告 default");
    t.send(chat,"Claude 次の代替");
    t.reply(chat,"再選択 auto");
}

// Claude takes no input while its card waits for the owner.
fn claude_card_after_a_follow_up(t:&Lab) {
    let bot=t.call("bot.save",json!({"name":"追記と許可","agent":"claude","permission":"ask","follow":"steer"}));
    let chat=&bot["chat"];
    t.send(chat,"追記の後の許可");
    until(|| (t.chat(chat)["queue"]["interruptible"]==true).then_some(()));
    t.call("chat.send",json!({"chat":chat,"body":"許可より前の追記","steer":true}));
    let card=t.wait_for(chat,"approvals",|a|a["chat"]==*chat);
    thread::sleep(std::time::Duration::from_millis(2600));
    t.call("approval.answer",json!({"id":card["id"],"allow":true}));
    t.reply(chat,"追記も許可も確認");
}

fn claude_plan_wire(t:&Lab){
    let bot=t.call("bot.save",json!({"name":"手順","agent":"claude","permission":"ask"}));
    let chat=&bot["chat"];
    let send=|text:&str|t.call("chat.sendChecked",merge(queue_origin(&t.chat(chat),&bot),
        json!({"nonce":text,"body":text,"stagedTarget":null,"delivery":"queue-if-active"})));
    let first=send("/plan 仮の計画を作る");
    let (view,_)=t.reply(chat,"選択中 plan");
    assert!(rows(&view["messages"]).iter().any(|row|row["id"]==first["message"] && row["body"]=="/plan 仮の計画を作る"));
    send("通常モードに戻る");
    t.reply(chat,"選択中 default");
    let home=path(&t.profile(&bot["bot"])["home"]).to_owned();
    fs::write(home.join(".deny-plan"),"").unwrap();
    let last=send("/plan 拒否時送信禁止");
    let failed=t.wait_for(chat,"messages",|m| m["id"]==last["message"] && m["delivery"]=="failed");
    assert_eq!(failed["body"],"/plan 拒否時送信禁止");
    assert!(text(&failed["error"]).contains("Claude が計画モードへの切替を確認しませんでした"),"{failed}");
    let observed=until(||fs::read_to_string(home.join(".plan-observed")).ok().filter(|s|s.ends_with(",closed")));
    assert_eq!(observed,"denied,closed");
}

fn claude_conversation_plan(t: &Lab) {
    conversation_plan(t, "claude", false);
}

fn codex_conversation_plan(t: &Lab) {
    conversation_plan(t, "codex", false);
}

fn codex_plan_handover_retry(t: &Lab) {
    conversation_plan(t, "codex", true);
}

// Exercise the same selection and version check that a second window uses.
// Each call opens the database again. The fixture reports the provider's actual mode.
fn conversation_plan(t: &Lab, agent: &str, handover: bool) {
    let b = t.call("bot.save", json!({"name":"会話ごとの計画","agent":agent,"permission":"ask"}));
    let chat = &b["chat"];
    if agent == "codex" {
        t.call("bot.controls", json!({"bot":b["bot"],"revision":t.profile(&b["bot"])["revision"],
            "updates":{"launch":{"model":"test-dispatch","options":{"effort":"medium"}}}}));
    }
    let selection = |view: &V| {
        let mode = &view["composerMode"];
        assert_eq!(mode["chat"], *chat);
        assert_eq!(mode["agent"], agent);
        assert!(mode["version"].is_i64());
        let mut p = queue_origin(view, &b);
        let current = find(&view["chats"], "id", chat);
        for key in ["model", "agent_effort", "service_tier", "permission_choice"] {
            p["expectedChat"][key] = current[key].clone();
        }
        p["expectedChat"]["interactionVersion"] = mode["version"].clone();
        p
    };
    let origin = |view: &V| {
        assert_eq!(view["composerMode"]["enabled"], true);
        selection(view)
    };
    let set = |p: V, mode: &str| {
        let changed = t.call("chat.setInteractionMode", merge(p, json!({"mode":mode})));
        assert_eq!(changed["mode"], mode);
        let v = t.chat(chat);
        assert_eq!(v["composerMode"], changed);
        v
    };
    let send = |p: V, body: &str| {
        merge(p, json!({"body":body, "nonce":body, "delivery":"queue-if-active","stagedTarget":null}))
    };
    let before = t.chat(chat);
    assert_eq!(before["composerMode"]["mode"], "default");
    let old = origin(&before);
    let plan = set(old.clone(), "plan");
    assert_eq!(plan["messages"], before["messages"]);
    assert_ne!(plan["composerMode"]["version"], before["composerMode"]["version"]);
    t.reject("chat.setInteractionMode", merge(old.clone(), json!({"mode":"default"})));
    t.reject("chat.sendChecked", send(old, "古い画面からの依頼"));
    assert_eq!(t.chat(chat)["messages"], before["messages"]);
    for (body, expected) in [
        ("/plan 計画検査一", "計画検査一 plan"),
        ("計画検査二", "計画検査二 plan"),
        ("計画検査六", "計画検査六 plan"),
        ("計画検査三", "計画検査三 default"),
    ] {
        let mut view = t.chat(chat);
        assert_eq!(view["composerMode"]["mode"], "plan");
        if body == "計画検査三" {
            let previous = origin(&view);
            let count = rows(&view["messages"]).len();
            view = set(previous.clone(), "default");
            assert_eq!(rows(&view["messages"]).len(), count);
            t.reject("chat.sendChecked", send(previous, "解除前の依頼"));
        }
        let mut input = send(origin(&view), body);
        if body == "計画検査六" {
            input["targetSelection"] = json!({"agent":agent});
        }
        let done = t.call("chat.sendChecked", input);
        let (after, _) = t.reply(chat, expected);
        assert!(rows(&after["messages"]).iter().any(|m| m["id"] == done["message"] && m["body"] == body));
        assert_eq!(after["composerMode"]["mode"], view["composerMode"]["mode"]);
        if handover {
            let first = t.call("chat.sendChecked", send(origin(&after), "端末終了の検証"));
            t.wait_for(chat, "messages", |m| m["id"] == first["message"] && m["delivery"] == "running");
            t.call("bot.controls", json!({"bot":b["bot"],"revision":t.profile(&b["bot"])["revision"],
                "updates":{"agent":"claude","launch":{"model":"sonnet"}}}));
            let pending = t.chat(chat);
            let next = t.call("chat.sendChecked", send(selection(&pending), "計画検査七"));
            assert_eq!(find(&t.chat(chat)["messages"], "id", &next["message"])["delivery"], "queued");
            t.call("stop", json!({"chat":chat}));
            assert_eq!(find(&t.chat(chat)["messages"], "id", &next["message"])["delivery"], "failed");
            t.call("message.retry", json!({"id":next["message"],"chat":chat}));
            let (done, changed) = t.reply(chat, "計画検査七 default");
            assert_eq!(changed["agent"], "claude");
            assert_eq!(done["composerMode"]["mode"], "default");
            assert_eq!(rows(&done["messages"]).iter().filter(|m|
                m["role"] == "agent" && m["body"] == "計画検査七 default").count(), 1);
            return;
        }
    }
    if agent == "codex" {
        let selected = set(origin(&t.chat(chat)), "plan");
        t.reject("chat.send", json!({"chat":chat,"body":"計画検査五"}));
        t.call("chat.sendChecked", send(origin(&selected), "許可試験"));
        let approval = t.wait_for(chat, "approvals", |a| a["chat"] == *chat);
        let mut answer = json!({"id":approval["id"], "chat":chat, "allow":false, "alternative":"計画検査五"});
        t.reject("approval.answer", answer.clone());
        answer = merge(answer, json!({"expectedEnvironment":selected["environmentId"],
            "expectedRoot":selected["root"],"expectedChat":chat,"expectedMessage":approval["message"],
            "expectedCreated":approval["created"],"expectedRevision":1,"kind":"approval"}));
        t.reject("approval.answer", merge(answer.clone(),json!({"chat":"other"})));
        let receipt = t.call("approval.answer", answer.clone());
        assert_eq!(receipt["decision"], "deny");
        assert_eq!(t.call("approval.answer", answer), receipt);
        let (denied, _) = t.reply(chat, "計画検査五 plan");
        assert_eq!(denied["composerMode"]["mode"], "plan");
        assert_eq!(rows(&denied["messages"]).iter().filter(|m|
            m["role"] == "owner" && m["body"] == "計画検査五").count(), 1);
        assert!(rows(&denied["messages"]).iter().any(|m| m["role"] == "agent"
            && m["body"].as_str().is_some_and(|s| s.contains("拒否を確認"))));
        set(origin(&denied), "default");
        // While another turn owns the provider, enqueue a Plan request and
        // exit Plan. The accepted request still has to run in its original mode.
        let home = path(&t.profile(&b["bot"])["home"]).to_owned();
        t.call("chat.sendChecked", send(origin(&t.chat(chat)), "追送設定の変更を待つ"));
        until(|| home.join(".group-ready").exists().then_some(()));
        let selected = set(origin(&t.chat(chat)), "plan");
        let input = send(origin(&selected), "計画検査四");
        let queued = t.call("chat.sendChecked", input.clone());
        let pending = t.chat(chat);
        assert_eq!(find(&pending["messages"], "id", &queued["message"])["delivery"], "queued");
        set(origin(&pending), "default");
        // The first response may be lost. An identical retry must recover
        // the accepted ID, never re-enable Plan or admit a second turn.
        let replay = t.call("chat.sendChecked", input.clone());
        assert_eq!(replay["message"], queued["message"]);
        assert_eq!(replay["replayed"], true);
        t.reject("chat.sendChecked", merge(input, json!({"body":"別の依頼"})));
        let stale = t.reject("chat.sendChecked", send(origin(&selected), "未着の依頼"));
        assert!(stale.contains("interactionVersionChanged"), "{stale}");
        fs::write(home.join(".group-release"), "").unwrap();
        let (done, _) = t.reply(chat, "計画検査四 plan");
        assert_eq!(done["composerMode"]["mode"], "default");
        assert_eq!(rows(&done["messages"]).iter().filter(|m|
            m["role"] == "owner" && m["body"] == "計画検査四").count(), 1);
        let prior = set(origin(&done), "plan");
        t.call("bot.controls", json!({"bot":b["bot"],"revision":t.profile(&b["bot"])["revision"],
            "updates":{"agent":"claude","launch":{"model":"sonnet"}}}));
        t.reject("chat.sendChecked", send(origin(&prior), "旧画面での担当"));
        let pending = t.chat(chat);
        assert_eq!(pending["composerMode"]["enabled"], false);
        t.reject("chat.sendChecked", send(selection(&pending), "/plan 切替前"));
        t.call("chat.sendChecked", send(selection(&pending), "計画検査七"));
        let (changed, home) = t.reply(chat, "計画検査七 default");
        assert_eq!(home["agent"], "claude");
        assert_eq!(changed["composerMode"]["mode"], "default");
    } else {
        let mut view = set(origin(&t.chat(chat)), "plan");
        for (body, allow, expected) in [
            ("計画の拒否を検査", false, "plan"),
            ("計画の許可を検査", true, "default"),
        ] {
            t.call("chat.sendChecked", send(origin(&view), body));
            let request = t.wait_for(chat, "approvals", |a| a["chat"] == *chat);
            assert!(text(&request["description"]).contains("会話の切替を確認する"));
            let answer = json!({"id":request["id"],"allow":allow});
            t.call("approval.answer", answer.clone());
            (view, _) = t.reply(chat, &format!("{body} {expected}"));
            assert_eq!(view["composerMode"]["mode"], expected);
            t.reject("approval.answer", answer);
        }
        let selected = set(origin(&view), "plan");
        let turn = t.call("chat.sendChecked", send(origin(&selected), "同じターンで再提案"));
        for (i, allow) in [false, true].into_iter().enumerate() {
            let request = t.wait_for(chat, "approvals", |a|
                a["chat"] == *chat && a["message"] == turn["message"]
                && text(&a["description"]).contains(&format!("会話の切替を確認する {i}")));
            t.call("approval.answer", json!({"id":request["id"],"allow":allow}));
        }
        let (after, _) = t.reply(chat, "同じターンで再提案 default");
        assert_eq!(after["composerMode"]["mode"], "default");
    }
    assert_eq!(t.profile(&b["bot"])["permission"], "ask");
}

fn claude_managed_tools(t: &Lab) {
    let b=t.call("bot.save",json!({"name":"Managed tools","agent":"claude"}));
    let home=path(&t.profile(&b["bot"])["home"]).to_owned();
    let chat=&b["chat"];
    let cfg=json!({"name":"example","command":t.fixture(),"args":["--fixture-mcp"]});
    t.call("bots.tools.add",json!({"botId":b["bot"],"config":cfg}));
    fs::write(home.join(".test-managed"),"").unwrap();
    let first=t.call("chat.send",json!({"chat":chat,"body":"最初の依頼"}));
    t.wait_for(chat,"messages",|m|m["id"]==first["message"] && m["delivery"]=="failed");
    assert_eq!(fs::read_to_string(home.join(".test-starts")).unwrap(),"refused");
    t.send(chat,"自動記憶の確認");
    t.reply(chat,"自動記憶の停止=1");
    assert_eq!(fs::read_to_string(home.join(".test-starts")).unwrap(),"refused,omitted");
    t.call("bots.tools.details",json!({"callerSessionId":chat,"name":"example"}));
}

fn claude_memory(t: &Lab) {
    let launch = |name: &str, expected: &str| {
        let cid = t.call("bot.save", json!({"name":name,"agent":"claude"}))["chat"].take();
        t.send(&cid, "自動記憶の確認");
        t.reply(&cid, expected);
    };
    launch("記録なし", "自動記憶の停止=1");
    let config = t.root.join(".claude");
    fs::create_dir_all(&config).unwrap();
    let settings = config.join("settings.local.json");
    let body = "\u{feff}{\"autoMemoryDirectory\":\"notes\"}";
    fs::write(&settings, body).unwrap();
    launch("設定あり", "自動記憶の停止=指定なし");
    assert_eq!(fs::read_to_string(&settings).unwrap(), body);
    fs::write(&settings, "{}").unwrap();
    let notes = config.join("agent-memory/worker");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("memo.md"), "既存").unwrap();
    launch("記録あり", "自動記憶の停止=指定なし");
}

impl Lab {
    fn bot(&self, name: &str) -> V {
        self.call("bot.save", json!({"name":name}))["chat"].take()
    }
    fn parent(&self, name: &str) -> V {
        self.call("bot.save", json!({"name":name,"project":self.repo}))["chat"].take()
    }
    fn add_job(&self, cid: &V, title: &str) -> V {
        self.call("item.add", json!({"chat":cid,"title":title}))["item"].take()
    }
    fn worker(&self, item: &V, title: &str, body: &str) -> V {
        self.call(
            "worker.start",
            json!({"item":item,"title":title,"body":body}),
        )["chat"]
            .take()
    }
    fn terminal(&self, c: &V) -> V {
        serde_json::from_str(&self.run("hc", &["get", text(&c["address"])])).unwrap()
    }
    #[track_caller]
    fn wait_for(&self, cid: &V, table: &str, matches: impl Fn(&V) -> bool) -> V {
        let start = std::time::Instant::now();
        let mut described = false;
        until(|| {
            let snapshot = self.chat(cid);
            if !described && start.elapsed().as_secs() >= 8 {
                described = true;
                for k in ["chats", "messages", "dispatches"] {
                    if let Some(rows) = snapshot[k].as_array() {
                        for e in rows.iter().rev().take(4) {
                            eprintln!(
                                "{k}: {}",
                                json!([
                                    e["kind"],
                                    e["role"],
                                    e["running"],
                                    e["delivery"],
                                    e["state"],
                                    e["error"],
                                    e["summary"],
                                    e["body"]
                                        .as_str()
                                        .map(|s| s.chars().take(90).collect::<String>())
                                ])
                            );
                        }
                    }
                }
            }
            rows(&snapshot[table]).iter().find(|x| matches(x)).cloned()
        })
    }
    #[track_caller]
    fn reply(&self, cid: &V, expected: &str) -> (V, V) {
        let start = std::time::Instant::now();
        loop {
            let data = self.chat(cid);
            let c = find(&data["chats"], "id", cid);
            if c["running"] == 0
                && c["queued"] == 0
                && rows(&data["messages"]).iter().any(|m| {
                    m["role"] == "agent" && m["chat"] == *cid && text(&m["body"]).contains(expected)
                })
            {
                let c = c.clone();
                return (data, c);
            }
            assert!(
                start.elapsed().as_secs() < 12,
                "no reply {expected}: {} {} children={} open requests={}",
                c,
                data["messages"],
                V::Array(
                    rows(&data["chats"])
                        .iter()
                        .filter(|child| child["parent"] == *cid)
                        .map(|child| json!([
                            child["kind"],
                            child["latest"],
                            child["last_delivery"],
                            child["running"]
                        ]))
                        .collect()
                ),
                data["requests"]
            );
            thread::sleep(std::time::Duration::from_millis(45));
        }
    }
}

fn conversation(t: &Lab) {
    for agent in ["codex", "claude", "agy"] {
        let cid = t.call("bot.save", json!({"name":agent,"agent":agent}))["chat"].take();
        t.send(&cid, "質問を作る");
        let (s, c) = t.reply(&cid, "新規");
        let q = find(&s["questions"], "origin", &cid);
        t.call(
            "item.answer",
            json!({"item":q["item"],"answers":{(q["id"].to_string()):"1"}}),
        );
        let (s, c2) = t.reply(&cid, "再開");
        assert_eq!(c["address"], c2["address"]);
        assert_eq!(c2["session"], format!("{agent}-session"));
        assert_eq!(
            rows(&s["messages"])
                .iter()
                .filter(|m| m["role"] == "agent")
                .count(),
            2
        );
        t.call("stop", json!({"chat":cid}));
        t.send(&cid, "引き継ぎ");
        let (_, c3) = t.reply(&cid, "再開 引き継ぎ");
        assert_ne!(c3["address"], c["address"]);
        assert!(text(&t.profile(&c3["bot"])["memory"]).contains("日本語"));
    }
}

fn owner_batch_delivers_once_to_live_coordinator(t: &Lab) {
    let c = t.create_bot(json!({"takingOver":true,"name":"集計主"}));
    let a = t.create_bot(json!({"takingOver":true,"name":"集計東","agent":"claude"}));
    let b = t.create_bot(json!({"takingOver":true,"name":"集計西","agent":"agy"}));
    let cid = &c["chat"];
    let ask = t.call(
        "orchestration.ask",
        json!({
            "chat":cid,"body":"東西",
            "targets":[{"chat":a["chat"],"body":"集計東"},{"chat":b["chat"],"body":"集計西"}]
        }),
    );
    let (s, _) = t.reply(cid, "両拠点22件");
    assert_eq!(
        rows(&s["messages"])
            .iter()
            .filter(|m| m["role"] == "agent" && m["root"] == ask["root"])
            .count(),
        1
    );
    assert_eq!(rows(&ask["messages"]).len(), 2);
    for (idx, expected) in rows(&ask["messages"]).iter().zip(["14", "8"]) {
        assert_eq!(
            t.call("bots.request.outcome", json!({"chat":cid,"message":idx}))["answer"],
            expected
        );
    }
    for tab in ["memory", "jobs", "workers", "mail", "manage"] {
        let snap = t.call("snapshot", json!({"chat":cid,"book":{"tab":tab}}));
        assert_eq!(snap["book"]["tab"], tab);
        if tab == "mail" {
            assert_eq!(rows(&snap["book"]["messages"]).len(), 2);
        }
    }
}

fn key(s: &V, wid: &V) -> V {
    let d = find(&s["dispatches"], "worker", wid);
    json!({"id":d["id"],"worker":wid,"settled":d["settled"]})
}

fn distinct_recent_item_actions(t: &Lab) {
    let parent = t.bot("複数登録");
    t.send(&parent, "別々の依頼");
    let (s, _) = t.reply(&parent, "二件追加");
    let items = rows(&s["items"]);
    assert_eq!(items.len(), 2);
    for item in items {
        assert_eq!(item["chat"], parent);
        assert_eq!(item["state"], "working");
        assert_eq!(item["revision"], 2);
    }
    // Repeat the same actions on items already working. No new information
    // means no additional state event, even on the first item.set.
    t.send(&parent, "進行中の依頼");
    let (after, _) = t.reply(&parent, "二件検証");
    assert_eq!(rows(&after["items"]).len(), 4);
    let db = t.db();
    for (title, revision) in [("調査Ａ",2),("調査Ｂ",2),("検証Ａ",1),("検証Ｂ",1)] {
        let item = find(&after["items"], "title", &json!(title));
        assert_eq!(item["chat"], parent);
        assert_eq!(item["state"], "working");
        assert_eq!(item["revision"], revision);
        let events: Vec<String> = db.prepare("SELECT kind FROM events WHERE item=? ORDER BY id")
            .unwrap().query_map([num(&item["id"])], |row| row.get(0)).unwrap()
            .collect::<Result<_,_>>().unwrap();
        if revision == 2 {
            assert_eq!(events, ["add", "state"]);
        } else {
            assert_eq!(events, ["add"]);
        }
    }
}

fn worker_retention_result_and_release(t: &Lab) {
    let parent = t.parent("保管");
    let item = t.add_job(&parent, "記録");
    let wid = t.worker(&item, "一時", "最初の報告");
    let (s, c) = t.reply(&wid, "最初の報告");
    let k = key(&s, &wid);
    let r = t.call("worker.result", k.clone());
    assert!(text(&r["summary"]).contains("最初の報告"));
    assert!((119500..=120500).contains(&(num(&r["release_at"]) - num(&r["ended"]))));
    t.call("worker.keep", merge(k.clone(), json!({"keep":true})));
    assert!(t.call("worker.result", k.clone())["release_at"].is_null());
    t.reject("worker.release", k.clone());
    let ack = merge(k.clone(), json!({"ack":true}));
    t.call("worker.ack", ack.clone());
    assert_eq!(t.call("worker.result", k.clone())["acknowledged"], 1);
    t.send(&wid, "再報告");
    let (s, c2) = t.reply(&wid, "再報告");
    let k2 = key(&s, &wid);
    assert_ne!(k2, k);
    t.reject("worker.ack", ack);
    assert_eq!(t.call("worker.result", k2.clone())["acknowledged"], 0);
    assert_eq!(c2["address"], c["address"]);
    t.call("worker.keep", merge(k2.clone(), json!({"keep":false})));
    t.call("worker.release", k2);
    assert!(find(&t.snapshot()["chats"], "id", &wid)["address"].is_null());
    assert!(path(&c["cwd"]).join(".git").is_file());
    t.send(&wid, "継続の確認");
    let (_, c3) = t.reply(&wid, "継続の確認");
    assert_ne!(c2["address"], c3["address"]);
    assert_eq!(c3["session"], c2["session"]);
}

fn owner_worker_commands(t: &Lab) {
    let c = t.create_bot(json!({"takingOver":true,"name":"引受","project":t.repo}))["chat"].take();
    t.call("orchestration.partyOpen", json!({"address":c}));
    let party = format!("orca_session_id:{}", text(&c));
    t.call("orchestration.workerList", json!({}));
    t.call(
        "orchestration.workerDockSubscribe",
        json!({"party":party,"includeRows":true,"currentOnly":true}),
    );
    let subscription = t.call(
        "orchestration.workerApprovalsSubscribe",
        json!({"party":party}),
    )["subscription"]
        .take();
    t.call(
        "orchestration.workerApprovalsUnsubscribe",
        json!({"subscriptionId":subscription}),
    );
    let item = t.call("bots.items.add", json!({"chat":c,"title":"検査"}))["itemId"].take();
    let wid = t.call(
        "orchestration.workerStart",
        json!({"item":item,"title":"下調べ","body":"確認しました"}),
    )["chat"]
        .take();
    t.reply(&wid, "確認しました");
    let show = || t.call("orchestration.workerShow", json!({"worker":wid}));
    let dock = || {
        t.call(
            "orchestration.workerDockRead",
            json!({"party":party,"seed":true}),
        )
    };
    assert_eq!(
        t.call("orchestration.workerList", json!({"chat":c}))["workers"][0]["id"],
        wid
    );
    assert_eq!(show()["worker"]["parent"], c);
    assert!(
        text(&t.call("orchestration.workerRead", json!({"worker":wid}))["messages"][0]["body"])
            .contains("確認しました")
    );
    let first = dock();
    assert!(first["hostNow"].is_number());
    let k = key(&first, &wid);
    let dispatch = k["id"].to_string();
    t.call("orchestration.brief", json!({"dispatch":dispatch}));
    t.call(
        "orchestration.dispatchShow",
        json!({"task":item.to_string()}),
    );
    let tree = t.call("bots.chatTree", json!({"chat":c}));
    let parent = find(&tree["chats"], "id", &c);
    assert_eq!(parent["children"], json!([wid]));
    assert_eq!(parent["dispatches"][0]["id"], k["id"]);
    let read = |chat: &V| {
        t.call(
            "orchestration.brief",
            json!({"dispatch":k["id"],"chat":chat}),
        )
    };
    let preview = read(&c);
    assert!(preview["fetchedAt"].is_null());
    assert!(text(&preview["preamble"]).contains("確認しました"));
    let brief = read(&wid);
    assert_eq!(brief["taskId"], item.to_string());
    assert!(text(&brief["fetchedAt"]).ends_with('Z'));
    assert_eq!(read(&wid), brief);
    let before = t
        .db()
        .query_row(
            "SELECT release_at FROM dispatches WHERE worker=?",
            [text(&wid)],
            |r| r.get::<_, Option<i64>>(0),
        )
        .unwrap();
    for op in [
        "orchestration.workerChatTouch",
        "orchestration.workerTerminalUserInput",
    ] {
        let seen = t.call(
            op,
            json!({"sessionId":wid,"paneKey":wid,"terminal":wid,"wake":true}),
        );
        assert_eq!(seen, json!({"changed":0}));
        let after = t
            .db()
            .query_row(
                "SELECT release_at FROM dispatches WHERE worker=?",
                [text(&wid)],
                |r| r.get::<_, Option<i64>>(0),
            )
            .unwrap();
        assert_eq!(after, before);
    }
    t.reject("orchestration.workerKeepOpen", json!({"sessionId":wid}));
    let ack = json!({"dispatchId":dispatch,"settlement":k["settled"].to_string()});
    t.reject("orchestration.workerDockAcknowledge",json!({"party":party,"settlements":[ack,{"dispatchId":dispatch,"settlement":"-1"}],"acknowledged":true}));
    assert_eq!(key(&dock(), &wid), k);
    t.call(
        "orchestration.workerDockAcknowledge",
        json!({"party":party,"settlements":[ack],"acknowledged":true}),
    );
    assert_eq!(dock()["dispatches"], json!([]));
    assert!(dock().get("hostNow").is_none());
    t.call(
        "orchestration.workerKeepOpen",
        json!({"sessionId":wid,"paneKey":wid,"terminal":wid,"keep":true}),
    );
    t.reject(
        "orchestration.workerDockResult",
        json!({"party":wid,"dispatch":dispatch}),
    );
    assert_eq!(
        t.call(
            "orchestration.workerDockResult",
            json!({"party":party,"dispatch":dispatch})
        )["kept"],
        1
    );
    let close = t.call(
        "orchestration.workerAutoClose",
        json!({"sessionId":wid,"paneKey":wid,"terminal":wid}),
    );
    assert_eq!(close["worker"], true);
    let retain = t.call("orchestration.workerRetain", json!({"dispatch":dispatch}));
    assert_eq!(retain["mutation"]["replayed"], false);
    assert_eq!(
        t.call("orchestration.workerAutoClose", k.clone())["autoClose"]["keepOpen"],
        1
    );
    t.call(
        "orchestration.workerKeepOpen",
        json!({"sessionId":wid,"paneKey":wid,"terminal":wid,"keep":false}),
    );
    let op = "orchestration.workerRelease";
    let release = t.call(op, json!({"dispatch":dispatch}));
    assert_eq!(release["mutation"]["replayed"], false);
    let key = &release["mutation"]["requestId"];
    let mut expected = release.clone();
    expected["mutation"]["replayed"] = json!(true);
    let retry = json!({"dispatch":dispatch,"retryRequest":key});
    assert_eq!(t.call(op, retry.clone()), expected);
    let db = t.db();
    // After a restart a pending Release can be completed idempotently.
    db.execute(
        "UPDATE mutations SET receipt=NULL,presented=0 WHERE request_id=?",
        [text(key)],
    )
    .unwrap();
    assert_eq!(t.call(op, retry)["mutation"]["requestId"], *key);
    assert!(show()["worker"]["address"].is_null());
    t.call(
        "orchestration.workerChatTouch",
        json!({"worker":wid,"wake":true}),
    );
    t.call(
        "orchestration.workerDockStop",
        json!({"party":party,"dispatch":dispatch,"requestId":"stop-test"}),
    );
    assert!(show()["worker"]["address"].is_null());
    t.call(
        "orchestration.workerChatTouch",
        json!({"worker":wid,"wake":true}),
    );
    t.call("orchestration.workerStop", json!({"dispatch":dispatch}));
    assert!(show()["worker"]["address"].is_null());
    let read = "orchestration.workerRead";
    let first = t.call(read, json!({"dispatch":dispatch,"limit":1}));
    let cursor = &first["cursor"];
    assert!(text(cursor).starts_with("owr1_"));
    assert_eq!(first["transcript"]["limited"], true);
    assert_eq!(first["transcript"]["returnedMessageCount"], 1);
    let after = json!({"dispatch":dispatch,"source":"transcript","cursor":cursor,"limit":1});
    assert_eq!(
        t.call(read, after.clone())["transcript"]["messages"],
        json!([])
    );
    t.reject(read, json!({"dispatch":dispatch,"cursor":"owr1_invalid"}));
    t.reject(
        read,
        json!({"dispatch":dispatch,"cursor":cursor,"source":"terminal"}),
    );
    // Supply two late journal records after the terminal has gone away.
    let conn = t.db();
    let long = format!("{}🌸続き", "あ".repeat(1199));
    for body in [long.as_str(), "完了"] {
        conn.execute("INSERT INTO messages(chat,role,body,created,delivery) VALUES(?,'agent',?,5000000,'saved')", [text(&wid),body]).unwrap();
    }
    let next = t.call(read, after.clone());
    let block = &next["transcript"]["messages"][0]["blocks"][0]["text"];
    assert_eq!(*block, format!("{}\n… (truncated)", "あ".repeat(1199)));
    assert_eq!(next["transcript"]["limited"], true);
    let last = t.call(read, json!({"dispatch":dispatch,"cursor":next["cursor"]}));
    assert_eq!(
        last["transcript"]["messages"][0]["blocks"][0]["text"],
        "完了"
    );
    assert_eq!(last["transcript"]["limited"], false);
    conn.execute(
        "INSERT INTO messages(chat,role,body,created,delivery) VALUES(?,'agent',?,5000022,'saved')",
        [text(&wid), "dcap_ABCDEFGHIJKLMNOP01234567"],
    )
    .unwrap();
    let masked = t.call(read, json!({"dispatch":dispatch,"cursor":last["cursor"]}));
    assert_eq!(
        masked["transcript"]["messages"][0]["blocks"][0]["text"],
        "[dispatch capability redacted]"
    );
    assert!(!masked.to_string().contains("dcap_"));
    assert_ne!(last["sourceIdentity"], masked["sourceIdentity"]);
    conn.execute("UPDATE messages SET consumed=1 WHERE chat=?", [text(&wid)])
        .unwrap();
    let empty = t.call(read, json!({"dispatch":dispatch,"cursor":masked["cursor"]}));
    assert_eq!(empty["cursor"], masked["cursor"]);
    conn.execute(
        "UPDATE messages SET body='訂正' WHERE chat=? AND body=?",
        [text(&wid), long.as_str()],
    )
    .unwrap();
    t.reject(read, json!({"dispatch":dispatch,"cursor":last["cursor"]}));
}

fn worker(t: &Lab) {
    let cid = t.parent("親");
    t.send(&cid, "調査");
    let (_, parent) = t.reply(&cid, "調査");
    let n = t.call(
        "item.add",
        json!({"chat":cid,"title":"テスト","goal":"合格"}),
    )["item"]
        .take();
    let w = t.worker(&n, "作業A", "修正して");
    let (_, worker) = t.reply(&w, "修正して");
    assert!(path(&worker["cwd"]).join(".git").is_file());
    let actual = t.terminal(&worker);
    assert_eq!(actual["parent"], parent["address"]);
    assert_eq!(actual["labels"]["bots_chat"], w);
    t.reply(&cid, "修正して");
    assert_eq!(
        t.run(
            "git",
            &["-C", t.repo.to_str().unwrap(), "status", "--porcelain"]
        ),
        ""
    );
    assert_eq!(t.item(&n)["state"], "working");
}

#[cfg(windows)]
fn reload_at_turn_boundary(t: &Lab) {
    // Windows locks a running exe. A new install takes effect on restart.
    let cid = t.bot("版の切替");
    t.send(&cid, "最初の依頼");
    let (_, before) = t.reply(&cid, "新規 最初の依頼");
    t.call("stop", json!({"chat":cid}));
    t.send(&cid, "更新をまたぐ依頼");
    let (_, after) = t.reply(&cid, "再開 更新をまたぐ依頼");
    assert_ne!(before["address"], after["address"]);
}
#[cfg(unix)]
fn reload_at_turn_boundary(t: &Lab) {
    let cid = t.bot("版の切替");
    let cli = t.root.join("versioned-bots");
    let stage = t.root.join("next-bots");
    let send = |text: &str| {
        let input = json!({"chat":cid,"body":text});
        t.run(cli.to_str().unwrap(), &["chat.send", &input.to_string()]);
    };
    // Keep the executable's writable fd out of this multithreaded parent.
    // A sibling fork could otherwise hold it across our exec (ETXTBSY).
    t.run("/bin/cp", &[CLI, cli.to_str().unwrap()]);
    send("応答待ち");
    t.wait_for(&cid, "messages", |m| m["delivery"] == "running");
    let old = t.terminal(find(&t.snapshot()["chats"], "id", &cid));
    t.run("/bin/cp", &[CLI, stage.to_str().unwrap()]);
    fs::rename(stage, &cli).unwrap();
    send("更新をまたぐ依頼");
    let (s, c) = t.reply(&cid, "再開 更新をまたぐ依頼");
    assert!(
        rows(&s["messages"])
            .iter()
            .any(|m| m["role"] == "agent" && m["body"] == "新規 応答待ち")
    );
    let current = t.terminal(&c);
    assert_eq!(old["pid"], current["pid"]);
    assert_eq!(old["address"], current["address"]);
    assert_eq!(
        fs::read_link(format!("/proc/{}/exe", current["pid"])).unwrap(),
        cli
    );
    t.call("stop", json!({"chat":cid}));
}

fn provider_compaction_dialects(t: &Lab) {
    for (agent, note, want) in [
        ("droid", "", "コンテキストを要約"),
        ("qwen-code", " 引き継ぐ", "コンテキストを要約"),
        ("hermes", " 引き継ぐ", "コンテキストを要約"),
        ("muse", "", "要約する内容がありません"),
        ("omp", "", "753 → 212"),
    ] {
        let id = t.create_bot(json!({"name":format!("要約{agent}"),"agent":agent,"takingOver":true}),
        )["chat"]
            .take();
        t.send(&id, "一回目");
        let (_, before) = t.reply(&id, "一回目");
        t.send(&id, &format!("/compact{note}"));
        t.reply(&id, want);
        t.send(&id, "二回目");
        let (_, after) = t.reply(&id, "再開 二回目");
        assert_eq!(before["session"], after["session"]);
        assert_eq!(before["address"], after["address"]);
    }
}

fn group_thread_context(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"記録係","agent":"codex"}));
    let group = t.call("room.create", json!({"name":"開発チーム","members":[bot["bot"]]}));
    let thread = t.call("room.thread", json!({"room":group["room"],"name":"工程「確認」"}));
    for (room, body) in [(&group, "会話名を検査・親"), (&thread, "会話名を検査・子")] {
        t.call("room.post", json!({"room":room["room"],"members":[bot["bot"]],"body":body}));
        t.reply(&room["chat"], body);
    }
}

fn group_close_after_notification_failure(t: &Lab) {
    let bot = t.create_bot(json!({"name":"終了確認","takingOver":true}));
    let exe = env::current_exe().unwrap();
    for op in ["room.delete", "bots.groups.delete"] {
        let parent = t.call("room.create", json!({"name":"班","members":[bot["bot"]]}));
        let room = &parent["room"];
        let child = t.call("room.thread", json!({"name":"議題","room":room}));
        let home: String = t.db().query_row("SELECT home FROM rooms WHERE id=?", [text(room)], |r| r.get(0)).unwrap();
        let mut addresses = Vec::new();
        for chat in [&parent["chat"], &child["chat"]] {
            let chat = text(chat);
            let token = format!("test-close-{chat}");
            let result: V = serde_json::from_str(&t.run("hc", &[
                "run", "--bg", "--json",
                "--cwd", t.repo.to_str().unwrap(),
                "--label", &format!("bots_chat={chat}"),
                "--label", &format!("bots_run={token}"),
                "--", exe.to_str().unwrap(), "--fixture-sleep",
            ])).unwrap();
            let address = text(&result["address"]);
            t.db().execute("UPDATE chats SET address=?,token=? WHERE id=?", [address,&token,chat]).unwrap();
            addresses.push(address.to_owned());
        }
        let signal = t.home.join("updates/revision");
        fs::remove_file(&signal).unwrap();
        fs::create_dir(&signal).unwrap();
        let mut args = json!({"room":room});
        if op == "bots.groups.delete" {
            args["confirm"] = t.call(op, args.clone())["confirm"].clone();
        }
        let result = t.call(op, args);
        assert!(rows(&result["warnings"]).iter().any(|w| text(w).contains("更新を通知できません")));
        assert!(result["errors"].is_null());
        for address in addresses {
            let stopped: V = serde_json::from_str(&t.run("hc", &["get", &address, "--json"])).unwrap();
            assert_ne!(stopped["state"], "live");
        }
        if op == "bots.groups.delete" {
            assert!(Path::new(text(&result["backup"])).starts_with(t.home.join("trash")));
            assert!(Path::new(text(&result["backup"])).is_dir());
            assert!(!Path::new(&home).exists());
            assert!(!rows(&t.snapshot()["chats"]).iter().any(|c| c["id"] == parent["chat"] || c["id"] == child["chat"]));
        } else {
            let snapshot = t.snapshot();
            for chat in [&parent["chat"], &child["chat"]] {
                assert_eq!(find(&snapshot["chats"], "id", chat)["closed"], 1);
            }
            assert!(Path::new(&home).is_dir());
        }
        fs::remove_dir(signal).unwrap();
    }
}

fn compact_and_mention_audience(t: &Lab) {
    let bots = [
        ("東", "codex"),
        ("西", "claude"),
        ("北", "agy"),
        ("南", "pi"),
    ]
    .map(|(name, agent)| t.create_bot(json!({"name":name,"agent":agent,"takingOver":true})));
    let room=t.call("room.create",json!({"name":"要約試験","members":bots.iter().map(|v|v["bot"].clone()).collect::<Vec<_>>(),"mode":"mention"}))["room"].take();
    let seats = t.snapshot();
    let seat = |i: usize| {
        rows(&seats["chats"])
            .iter()
            .find(|c| c["room"] == room && c["bot"] == bots[i]["bot"])
            .unwrap()["id"]
            .clone()
    };
    let post =
        |id: &str, text: &str| json!({"groupId":room,"revision":1,"messageId":id,"text":text});
    let op = "bots.groups.send";
    t.reject(
        op,
        post(
            "eaf46db7-c504-454a-b7be-44702eabe951",
            "@東、@不明 照合してください",
        ),
    );
    t.reject(op, post("eaf46db7-c504-454a-b7be-44702eabe952", "/compact"));
    let cmd = t.call(
        op,
        post(
            "eaf46db7-c504-454a-b7be-44702eabe953",
            "@西、/compact 依頼 @東 の記録",
        ),
    );
    assert_eq!(
        cmd["command"],
        json!({"name":"compact","instructions":"依頼 @東 の記録"})
    );
    t.reply(&seat(1), "コマンド実行 依頼 @東 の記録");
    assert_eq!(
        t.db()
            .query_row(
                "SELECT count(*) FROM messages WHERE chat=?",
                [text(&seat(0))],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    let follow = t.call(
        op,
        post("eaf46db7-c504-454a-b7be-44702eabe954", "@東、@北：/compact"),
    );
    assert_eq!(rows(&follow["turns"]).len(), 2);
    t.reply(&seat(0), "コンテキストを要約");
    t.reply(&seat(2), "コンテキストを要約");
    t.send(&bots[3]["chat"], "/compact 作業を保持");
    t.reply(&bots[3]["chat"], "コンテキストを要約");
    t.check_db();
}

fn group(t: &Lab) {
    let members =
        ["開発", "開発室"].map(|name| t.call("bot.save", json!({"name":name}))["bot"].take());
    let room = t.call("room.create", json!({"name":"チーム","members":members}))["room"].take();
    let seats = |s: &V, idx: usize| {
        rows(&s["chats"])
            .iter()
            .find(|c| c["room"] == room && c["bot"] == members[idx])
            .unwrap()
            .clone()
    };
    let s = t.snapshot();
    let target = seats(&s, 1);
    let dest = seats(&s, 0);
    t.call(
        "bots.groups.send",
        json!({"groupId":room,"revision":1,"messageId":"61b5443c-2dbe-48e7-933d-d025ffee32aa","text":"@開発室 確認"}),
    );
    let (s, _) = t.reply(&target["id"], "@開発室");
    assert!(seats(&s, 0)["address"].is_null());
    t.call(
        "bots.groups.turnRows",
        json!({"groupId":room,"operationId":"61b5443c-2dbe-48e7-933d-d025ffee32aa"}),
    );
    t.call(
        "room.post",
        json!({"room":room,"members":[members[1]],"body":"連携して"}),
    );
    let (s, _) = t.reply(&dest["id"], "連携メッセージ");
    assert!(
        rows(&s["messages"])
            .iter()
            .any(|m| m["role"] == "peer" && m["source"] == target["id"])
    );
}

fn group_steer(t: &Lab) {
    check_steer(t, "codex")
}
fn group_steer_refusals(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"追送担当","agent":"codex"}))["bot"].take();
    let room = t.call("room.create", json!({"name":"追送の受領","members":[bot]}))["room"].take();
    let trace = path(&t.profile(&bot)["home"]).join(".group-requests");
    fs::write(&trace, "").unwrap();
    let post = |body: &str, nonce: &str, steer: bool| {
        t.call("room.post", json!({"room":room,"members":[bot],"body":body,"steer":steer,"nonce":nonce}))
    };
    let mut expected = String::new();
    for (body, failure) in [
        ("模擬追送の再利用", json!("refused")),
        ("模擬追送の別理由", json!("refused")),
        ("模擬追送の別コード", json!("refused")),
        ("模擬追送の数値エラー", json!("refused")),
        ("模擬追送の応答欠落", json!("unconfirmed")),
        ("模擬追送の別ターン", json!("unconfirmed")),
        ("模擬追送の矛盾", json!("unconfirmed")),
        ("模擬追送の入れ子", V::Null),
    ] {
        let start_key = format!("start-{body}");
        let first = post("模擬追送の拒否を待つ", &start_key, false);
        let second = post(body, body, true);
        let chat = &first["turns"][0]["sessionId"];
        let answer = format!("完了 {body}");
        let (data, _) = t.reply(chat, &answer);
        let again = post(body, body, false);
        assert_eq!(again["message"], second["message"]);
        assert_eq!(again["turns"][0]["operationId"], second["turns"][0]["operationId"]);
        assert_eq!(again["turns"][0]["dispatchFailure"], failure);
        let replay = post("模擬追送の拒否を待つ", &start_key, true);
        assert_eq!(replay["turns"][0]["operationId"], first["turns"][0]["operationId"]);
        expected.push_str("turn/start\nturn/steer\n");
        assert_eq!(fs::read_to_string(&trace).unwrap(), expected);
        let (ok, read) = t.begin("bots.groups.read", json!({"groupId":room})).finish(15);
        assert!(ok, "{read}");
        // A late reply can move past its original line. Only the new position
        // carries the outcome. The original keeps an openerKeepsTurn marker.
        let completed = |post: &V| {
            let mut turns = rows(&read["messages"]).iter()
                .filter(|line| line["message"] == post["message"])
                .flat_map(|line| rows(&line["turns"]))
                .filter(|turn| turn["openerKeepsTurn"] != true);
            let found = turns.next().unwrap_or_else(|| panic!("missing turn: {read}"));
            assert!(turns.next().is_none(), "duplicate completion: {read}");
            found
        };
        let opener = completed(&first);
        if failure.is_null() {
            assert_eq!(opener["continuedBy"], second["turns"][0]["operationId"]);
            assert_eq!(opener["reply"], "追送前の回答");
        } else {
            assert!(opener["continuedBy"].is_null());
            assert_eq!(opener["reply"], answer);
        }
        let follow = completed(&second);
        assert_eq!(follow["operationId"], second["turns"][0]["operationId"]);
        assert_eq!(follow["sessionId"], *chat);
        assert_eq!(follow["dispatchFailure"], failure);
        assert_eq!(follow["status"], if failure.is_null() { "sent" } else { "failed" });
        let replies = rows(&data["messages"]).iter().filter(|m|
            m["role"] == "agent" && m["root"] == second["message"]).count();
        assert_eq!(replies, usize::from(failure.is_null()));
        if failure.is_null() {
            assert_eq!(follow["reply"], answer);
        }
    }
    t.check_db();
}
fn group_steer_live_queue_preference(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"待機担当","agent":"codex","follow":"steer"}))["bot"].take();
    let room = t.call("room.create", json!({"name":"追送設定","members":[bot]}))["room"].take();
    let home = path(&t.profile(&bot)["home"]).to_owned();
    let trace = home.join(".group-requests");
    fs::write(&trace, "").unwrap();
    let first = t.call("room.post", json!({"room":room,"members":[bot],"body":"追送設定の変更を待つ"}));
    until(|| home.join(".group-ready").exists().then_some(()));
    t.call("bot.save", merge(t.profile(&bot), json!({"bot":bot,"follow":"queue"})));
    assert_eq!(t.profile(&bot)["follow"], "queue");
    let next = t.call("bots.groups.send", json!({"groupId":room,"botIds":[bot],"revision":1,
        "messageId":"986bdc59-975d-43af-83ef-3821e7bd7890","text":"追送設定変更後の依頼"}));
    fs::write(home.join(".group-release"), "").unwrap();
    let (data, _) = t.reply(&first["turns"][0]["sessionId"], "待ち行列から一度だけ配信");
    assert_eq!(fs::read_to_string(trace).unwrap(), "turn/start\nturn/start\n");
    assert!(rows(&data["messages"]).iter().any(|m| m["role"]=="agent" && m["root"]==next["messageId"]
        && m["body"]=="待ち行列から一度だけ配信"));
    t.check_db();
}
fn claude_group_woken_reply(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"担当","agent":"claude"}))["bot"].take();
    let room = t.call("room.create", json!({"name":"報告","members":[bot]}))["room"].take();
    let first = t.call("room.post", json!({"room":room,"members":[bot],"body":"背景作業と後続応答"}));
    let chat=&first["turns"][0]["sessionId"];
    let (_,started)=t.reply(chat,"開始しました");
    let (_,ended)=t.reply(chat,"背景作業を完了しました");
    assert_eq!(started["pid"],ended["pid"]);
    assert_eq!(t.db().query_row("SELECT count(*) FROM messages WHERE operation=? AND purpose='woken'",
        [format!("woken:{}:ended",text(chat))],|r|r.get::<_,i64>(0)).unwrap(),1);
}

fn claude_group_steer(t: &Lab) {
    check_steer(t, "claude")
}
fn check_steer(t: &Lab, agent: &str) {
    let bot = t.call("bot.save", json!({"name":"追記試験","agent":agent}))["bot"].take();
    let peer = t.call("bot.save", json!({"name":"別席"}))["bot"].take();
    let room = t.call("room.create", json!({"name":"追記","members":[bot,peer]}))["room"].take();
    let post = |body: &str, steer: bool| {
        t.call(
            "room.post",
            json!({"room":room,"members":[bot],"body":body,"steer":steer}),
        )
    };
    let first = post("追記を待つ依頼", false);
    let second = post("同じターンへの追記", true);
    let chat = &first["turns"][0]["sessionId"];
    let (data, _) = t.reply(chat, "後半の返答");
    let answers = rows(&data["messages"])
        .iter()
        .filter(|m| m["role"] == "agent")
        .collect::<Vec<_>>();
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[0]["root"], first["message"]);
    assert_eq!(answers[1]["root"], second["message"]);
    let (ok, data) = t
        .begin("bots.groups.read", json!({"groupId":room}))
        .finish(15);
    assert!(ok);
    let lines = rows(&data["messages"]);
    assert_eq!(
        lines[0]["turns"][0]["continuedBy"],
        second["turns"][0]["operationId"]
    );
    assert_eq!(lines[0]["turns"][0]["reply"], "前半の返答");
    assert_eq!(lines[1]["turns"][0]["reply"], "後半の返答.");
}
fn room_mentions_and_recovery(t: &Lab) {
    let bots = ["東部", "西部"].map(|name| t.call("bot.save", json!({"name":name}))["bot"].take());
    let room = t.call("room.create", json!({"name":"往復","members":bots}))["room"].take();
    let data = t.snapshot();
    let seats = bots.each_ref().map(|id| {
        rows(&data["chats"])
            .iter()
            .find(|c| c["bot"] == *id && c["room"] == room)
            .unwrap()["id"]
            .clone()
    });
    let held = env::args().any(|s| s == "--runtime").then(|| {
        let f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(t.home.join(format!("launch-{}.lock", text(&seats[0]))))
            .unwrap();
        f.lock().unwrap();
        f
    });
    let post = json!({"room":room,"members":[bots[0]],"body":"引き継ぎ元の唯一の本文","nonce":"one-post",
        "attachments":[Path::new(env!("CARGO_MANIFEST_DIR")).join("mods/bots/faces/A1.webp")]});
    let receipt = t.call("room.post", post.clone());
    if let Some(lock) = held {
        // The post is committed, but hc cannot have started yet.
        t.restart_runtime();
        drop(lock);
        let recovery = t.call("runtime.recovery", json!({}));
        assert_eq!(recovery["woken"], 1, "{recovery}");
        assert_eq!(recovery["errors"], json!([]));
    }
    assert_eq!(t.call("room.post", post)["message"], receipt["message"]);
    let (data, _) = t.reply(&seats[0], "往復終了");
    let messages = rows(&data["messages"]);
    assert_eq!(messages.iter().filter(|m| m["role"] == "owner").count(), 1);
    assert_eq!(messages.iter().filter(|m| m["role"] == "agent").count(), 7);
    assert_eq!(
        messages
            .iter()
            .filter(|m| m["purpose"] == "mention")
            .count(),
        6
    );
    assert!(messages.iter().all(|m| m["root"] == receipt["message"]));
    let (ok, transcript) = t
        .begin("bots.groups.read", json!({"groupId":room}))
        .finish(15);
    assert!(ok);
    let lines = rows(&transcript["messages"]);
    assert_eq!(lines.len(), 7);
    for (i, line) in lines.iter().enumerate() {
        assert_eq!(line["sequence"], i + 1);
        assert_eq!(rows(&line["turns"]).len(), 1);
        let turn = &line["turns"][0];
        assert_eq!(turn["botId"], bots[i % 2]);
        assert!(text(&turn["reply"]).encode_utf16().count() <= 4001);
        assert_eq!(
            turn["handedOff"],
            if i < 6 {
                json!([bots[(i + 1) % 2]])
            } else {
                json!([])
            }
        );
        if i > 0 {
            assert!(line.get("rootRequestId").is_none() && line.get("rootSequence").is_none());
            assert_eq!(line["serves"]["id"], "one-post");
            let speaker = &lines[i - 1]["turns"][0];
            assert_eq!(
                line["serves"]["from"],
                json!({"id":speaker["botId"],"name":speaker["botName"],"operationId":speaker["operationId"]})
            );
            assert!((1..=500).contains(&text(&line["serves"]["text"]).encode_utf16().count()));
            assert_eq!(line["mentioned"], true);
            assert_eq!(line["requester"]["id"], bots[(i - 1) % 2]);
            assert_eq!(line["author"]["id"], bots[(i - 1) % 2]);
            assert_eq!(
                line["id"],
                format!(
                    "handoff:{}:{}",
                    text(&lines[i - 1]["turns"][0]["operationId"]),
                    text(&bots[i % 2])
                )
            );
        }
    }
    if env::args().any(|s| s == "--runtime") {
        t.restart_runtime();
        assert_eq!(t.call("runtime.recovery", json!({}))["woken"], 0);
        assert_eq!(rows(&t.chat(&seats[0])["messages"]).len(), messages.len());
        independent_group_launches(t);
    }
}

fn independent_group_launches(t: &Lab) {
    let members =
        ["青", "赤", "緑", "黄"].map(|name| t.call("bot.save", json!({"name":name}))["bot"].take());
    let room = t.call("room.create", json!({"name":"同時配達","members":members}))["room"].take();
    let snapshot = t.snapshot();
    let seats = members.each_ref().map(|bot| {
        rows(&snapshot["chats"])
            .iter()
            .find(|c| c["bot"] == *bot && c["room"] == room)
            .unwrap()["id"]
            .clone()
    });
    let holds: Vec<_> = seats[..3]
        .iter()
        .map(|id| {
            let f = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(t.home.join(format!("launch-{}.lock", text(id))))
                .unwrap();
            f.lock().unwrap();
            f
        })
        .collect();
    t.call(
        "room.post",
        json!({"room":room,"members":members,"body":"並行して回答","nonce":"four"}),
    );
    let (screen, _) = t.reply(&seats[3], "");
    assert_eq!(
        rows(&screen["messages"])
            .iter()
            .filter(|m| m["role"] == "agent")
            .count(),
        1
    );
    drop(holds);
    for seat in &seats[..3] {
        t.reply(seat, "");
    }
    let page = t.call("snapshot", json!({"chat":seats[0],"roomPage":true}));
    assert_eq!(
        rows(&page["messages"])
            .iter()
            .filter(|m| m["role"] == "agent")
            .count(),
        4
    );
}
fn nested_worker_request(t: &Lab) {
    let cid = t.parent("親の会話");
    let item = t.add_job(&cid, "報告の検証");
    let w = t.worker(&item, "調査", "委任内の操作");
    approve_nested(t, cid, item, w);
}
fn nested_dispatched_worker(t: &Lab) {
    let cid = t.parent("委任元");
    let start=t.call("orchestration.workerStart",json!({"from":cid,"spec":"委任内の操作","taskTitle":"報告の検証","displayName":"調査","agent":"codex","worktree":"current"}));
    approve_nested(t, cid, start["localTaskId"].clone(), start["chat"].clone());
}
fn approve_nested(t: &Lab, cid: V, item: V, w: V) {
    let (s, _) = t.reply(&w, "委任内の操作");
    let req = find(&s["requests"], "chat", &w);
    assert_eq!(req["project"], find(&s["chats"], "id", &w)["cwd"]);
    assert!(!rows(&s["chats"]).iter().any(|c| c["parent"] == w));
    let d = key(&s, &w);
    let preview = t.call(
        "orchestration.dispatchShow",
        json!({"task":item,"preamble":true}),
    );
    let brief = t.call("orchestration.brief", json!({"dispatch":d["id"]}));
    assert_eq!(preview["preamble"], brief["preamble"]);
    assert_eq!(preview["dispatch"]["progress_note"], "依頼書を確認");
    assert!(text(&brief["fetchedAt"]).ends_with('Z'));
    let launch = json!({"item":item,"request":req["id"]});
    t.reject("worker.start", merge(launch.clone(), json!({"auto":true})));
    let nested = t.call("worker.start", launch.clone());
    let w2 = &nested["chat"];
    let (s, c) = t.reply(w2, "追加調査の報告");
    assert_eq!(c["parent"], w);
    assert_eq!(c["id"], *w2);
    assert_ne!(d["id"], key(&s, w2)["id"]);
    t.reject("worker.start", launch);
    let view = t.call(
        "orchestration.dispatchShow",
        json!({"task":item,"preamble":true}),
    );
    assert_eq!(view["dispatch"]["depth"], 2);
    assert_eq!(view["dispatch"]["parent"], w);
    let bot = &find(&s["chats"], "id", &w)["bot"];
    let activity = t.call("bots.activity", json!({"botId":bot}))["activity"].take();
    let nested_row = find(
        &activity["completed"],
        "dispatchId",
        &V::from(view["dispatch"]["id"].to_string()),
    );
    assert_eq!(nested_row["origin"]["kind"], "chat");
    t.reply(&w, "追加調査の報告");
    t.reply(&cid, "追加調査の報告");
    t.check_db();
}
fn worker_proposal_and_journal(t: &Lab) {
    let cid = t.parent("レビュー");
    t.send(&cid, "Workerを提案");
    let (s, _) = t.reply(&cid, "Workerを提案");
    let req = find(&s["requests"], "chat", &cid);
    assert!(!rows(&s["chats"]).iter().any(|c| c["parent"] == cid));
    let w = t.call(
        "worker.start",
        json!({"item":req["item"],"request":req["id"]}),
    );
    t.reply(&w["chat"], "リポジトリ");
    t.reply(&cid, "リポジトリ");
    t.send(&cid, "仕事を完了");
    let (s, chat) = t.reply(&cid, "仕事を完了");
    assert_eq!(find(&s["items"], "id", &req["item"])["state"], "done");
    let journal = fs::read_dir(path(&chat["cwd"]).join("memory/journal"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "md"))
        .map(|p| fs::read_to_string(p).unwrap().matches("変更の調査").count())
        .sum::<usize>();
    assert_eq!(journal, 1);
}

fn automatic_worker(t: &Lab) {
    let cid = t.call(
        "bot.save",
        json!({"name":"自動起動","project":t.repo,"delegate":true}),
    )["chat"]
        .take();
    t.send(&cid, "Workerを提案");
    let (s, parent) = t.reply(&cid, "リポジトリ");
    let w = find(&s["chats"], "parent", &cid);
    assert_ne!(w["cwd"], parent["cwd"]);
    assert!(path(&w["cwd"]).join(".git").is_file());
}

fn two_workers_and_conversation_lifecycle(t: &Lab) {
    let cid = t.parent("兄弟");
    t.send(&cid, "調査");
    t.reply(&cid, "調査");
    let n = t.add_job(&cid, "共同作業");
    let a = t.worker(&n, "作業A", "一件目");
    t.reply(&a, "一件目");
    let b = t.worker(&n, "作業B", "連携して");
    let (s, first) = t.reply(&a, "連携メッセージ");
    assert!(
        rows(&s["messages"])
            .iter()
            .any(|m| m["role"] == "peer" && m["source"] == b)
    );
    assert_ne!(first["cwd"], find(&s["chats"], "id", &b)["cwd"]);
    t.reply(&cid, "連携メッセージ");
    t.call("chat.close", json!({"chat":a}));
    assert_eq!(t.terminal(&first)["state"], "finished");
    t.call("chat.close", json!({"chat":a}));
    t.send(&a, "もう一度");
    let (_, reopened) = t.reply(&a, "再開 もう一度");
    assert_ne!(first["address"], reopened["address"]);
    assert_eq!(first["cwd"], reopened["cwd"]);
}

fn home_switch(t: &Lab) {
    let b = t.call("bot.save", json!({"name":"切替"}));
    let cid = &b["chat"];
    let alt = t.call("chat.new", json!({"bot":b["bot"],"title":"別件"}));
    t.send(cid, "変更前");
    t.reply(cid, "変更前");
    t.call(
        "bot.save",
        merge(
            t.profile(&b["bot"]),
            json!({"bot":b["bot"],"agent":"claude"}),
        ),
    );
    t.send(cid, "変更後");
    let (s, home) = t.reply(cid, "新規 変更後");
    assert_eq!(home["session"], "claude-session");
    assert_eq!(find(&s["chats"], "id", &alt["chat"])["agent"], "codex");
    assert!(rows(&s["messages"]).iter().any(|m| m["body"] == "変更前"));
    assert!(
        rows(&t.call("search", json!({"query":"変更前"}))["hits"])
            .iter()
            .any(|h| h["chat"] == *cid)
    );
    t.call("bot.toggle", json!({"bot":b["bot"],"field":"archived"}));
    assert_eq!(t.terminal(&home)["state"], "finished");
}

fn reserved_provider_switch_quotes_old_history(t: &Lab) {
    let b = t.call("bot.save", json!({"name":"予約切替"}));
    let cid = &b["chat"];
    let sibling = t.call("chat.new", json!({"bot":b["bot"],"title":"別の会話"}))["chat"].take();
    t.send(&sibling, "PROVIDER-HANDOFF-SIBLING");
    t.reply(&sibling, "PROVIDER-HANDOFF-SIBLING");
    t.send(cid, "PROVIDER-HANDOFF-OLD");
    t.reply(cid, "PROVIDER-HANDOFF-OLD");
    t.call("bot.save", merge(t.profile(&b["bot"]),json!({"bot":b["bot"],"agent":"claude"})));
    t.send(cid, "PROVIDER-HANDOFF-FIRST");
    t.reply(cid, "切替前の引用を確認");
    t.send(cid, "PROVIDER-HANDOFF-NEXT");
    t.reply(cid, "切替引用の再掲なし");
}

fn abandon_worker_without_deleting_the_workspace(t: &Lab) {
    let cid = t.parent("引継");
    let n = t.add_job(&cid, "資料");
    let wid = t.worker(&n, "調査", "成果物を作って確認");
    let (s, worker) = t.reply(&wid, "成果物");
    let k = key(&s, &wid);
    t.call(
        "orchestration.workerAbandon",
        json!({"dispatch":k["id"].to_string()}),
    );
    let snap = t.chat(&wid);
    let chat = find(&snap["chats"], "id", &wid);
    assert_eq!(chat["address"], worker["address"]);
    assert_eq!(chat["kind"], "chat");
    assert!(chat["item"].is_null());
    assert!(rows(&snap["questions"]).iter().all(|q| q["origin"] != wid));
    assert!(path(&worker["cwd"]).join("worker-evidence.txt").is_file());
    assert_eq!(find(&snap["items"], "id", &n)["state"], "waiting");
    t.reject("worker.abandon", k);
    t.send(&wid, "独立した会話を継続");
    let (s, _) = t.reply(&wid, "独立した会話");
    assert_eq!(find(&s["dispatches"], "worker", &wid)["state"], "abandoned");
    assert_eq!(t.chat(&cid)["messages"], json!([]));
}

fn worker_question_and_artifact(t: &Lab) {
    let cid = t.parent("成果物");
    let n = t.add_job(&cid, "別の作業場所");
    let wid = t.worker(&n, "実装", "成果物を作って確認");
    let (s, worker) = t.reply(&wid, "成果物");
    let q = find(&s["questions"], "item", &n);
    assert_eq!(q["origin"], wid);
    let evidence = path(&worker["cwd"]).join("worker-evidence.txt");
    assert_eq!(fs::read_to_string(&evidence).unwrap(), "作業結果\n");
    assert!(!t.repo.join("worker-evidence.txt").exists());
    assert_eq!(
        t.call("snapshot", json!({"item":n}))["links"][0]["target"],
        json!(evidence)
    );
    assert_eq!(t.chat(&cid)["messages"], json!([]));
    t.call(
        "item.answer",
        json!({"item":n,"answers":{(q["id"].to_string()):"採用"}}),
    );
    let (s, _) = t.reply(&wid, "回答　採用");
    assert!(
        rows(&s["messages"])
            .iter()
            .any(|m| m["question"] == q["id"])
    );
    t.reply(&cid, "回答　採用");
}

fn retry_once_and_automation(t: &Lab) {
    let cid = t.bot("実行失敗");
    t.send(&cid, "一度失敗");
    let m = t.wait_for(&cid, "messages", |m| m["delivery"] == "failed");
    assert!(text(&m["error"]).contains("試験用の失敗"));
    t.call("message.retry", json!({"id":m["id"],"chat":cid}));
    let (s, _) = t.reply(&cid, "一度失敗");
    assert_eq!(rows(&s["messages"]).len(), 2);
    t.send(&cid, "定期化");
    let (s, _) = t.reply(&cid, "定期化");
    // A new Codex bot also has its own look-around schedule. It must
    // not silently enable this separate automation proposed by a turn.
    let job = find(&s["jobs"], "title", &json!("定期実行"));
    assert_eq!(job["chat"], cid);
    assert_eq!(job["kind"], "normal");
    assert_eq!(job["enabled"], 0);
    assert!(
        rows(&s["jobs"])
            .iter()
            .any(|j| j["kind"] == "look" && j["chat"] == cid && j["enabled"] == 1)
    );
    t.call("automation.runNow", json!({"job":job["id"]}));
    t.reply(&cid, "日次報告");
    t.call("job.remove", json!({"job":job["id"]}));
    assert!(
        rows(&t.snapshot()["jobs"])
            .iter()
            .all(|j| j["id"] != job["id"])
    );
}

fn timer_singleton(t: &Lab) {
    let cid = t.bot("時報");
    let job = t.call(
        "job.add",
        json!({"chat":cid,"title":"確認","prompt":"報告","at":hour(3),"days":"daily"}),
    );
    t.call("job.toggle", job.clone());
    t.call("timer.set", json!({"enabled":true}));
    let timer = t.snapshot()["timer"].take();
    t.call("timer.set", json!({"enabled":true}));
    assert_eq!(t.snapshot()["timer"], timer);
    assert_eq!(t.terminal(&timer)["labels"]["bots_timer"], timer["token"]);
    t.call("timer.set", json!({"enabled":false}));
    assert!(t.snapshot()["timer"].is_null());
    t.call("job.remove", job);
}

fn deliveries(s: &V, table: &str) -> Vec<String> {
    rows(&s[table])
        .iter()
        .map(|m| text(&m["delivery"]).to_owned())
        .collect()
}

fn pause_during_open(t: &Lab) {
    let b = t.call("bot.save", json!({"name":"起動中の一時停止","agent":"codex"}));
    let c = &b["chat"];
    let marker = path(&t.profile(&b["bot"])["home"]).join(".hold-thread");
    fs::write(&marker, "").unwrap();
    t.send(c, "起動中の依頼");
    until(|| marker.with_extension("waiting").exists().then_some(()));
    t.send(c, "再開を待つ依頼");
    let toggle = || t.call("bot.toggle", json!({"bot":b["bot"],"field":"paused"}));
    toggle();
    let status = |body: &str| -> String {
        t.db().query_row("SELECT delivery FROM messages WHERE chat=? AND body=? AND role='owner'",
            [text(c),body], |r| r.get(0)).unwrap()
    };
    assert_eq!(status("起動中の依頼"), "failed");
    assert_eq!(status("再開を待つ依頼"), "queued");
    fs::remove_file(marker).unwrap();
    toggle();
    let (data, _) = t.reply(c, "再開を待つ依頼");
    assert_eq!(status("起動中の依頼"), "failed");
    assert_eq!(rows(&data["messages"]).iter().filter(|m| m["role"] == "agent").count(), 1);
}

fn stopped_history(t: &Lab) {
    let b =
        t.create_bot(json!({"takingOver":true,"name":"中断履歴","agent":"codex","project":t.repo}));
    let c = &b["chat"];
    let marker = path(&t.profile(&b["bot"])["home"]).join(".hold-thread");
    fs::write(&marker, "").unwrap();
    let other = t.repo.join(".hold-thread");
    fs::write(&other, "").unwrap();
    t.send(c, "指示を撤回した本文");
    until(|| {
        [&marker, &other]
            .iter()
            .any(|p| p.with_extension("waiting").exists())
            .then_some(())
    });
    t.send(c, "送信待ちの指示");
    t.call("stop", json!({"chat":c}));
    for p in [marker, other] {
        let _ = fs::remove_file(p);
    }
    t.send(c, "停止履歴を確認");
    t.reply(c, "未送信の本文を一度だけ確認");
    t.send(c, "停止履歴の再確認");
    t.reply(c, "未送信の再掲なし");
}

fn queue_interrupt_switch(t:&Lab) {
    let bot=t.create_bot(json!({"takingOver":true,"name":"次の担当","agent":"codex"}));
    let id=&bot["chat"];
    t.send(id,"応答だけの中断を待つ");
    let view=until(|| {
        let v=t.chat(id);
        (v["queue"]["interruptible"]==true).then_some(v)
    });
    let c=find(&view["chats"],"id",id);
    let b=find(&view["bots"],"id",&bot["bot"]);
    let mut origin=json!({"chat":id,"botId":b["id"],"expectedRoot":view["root"],
        "expectedEnvironment":view["environmentId"],
        "expectedChat":{"session":c["session"],"launch":c["launch"],"agent":c["agent"],"cwd":c["cwd"],
            "botRevision":b["revision"],"effectivePermission":b["permission"]}});
    let input=merge(origin.clone(),json!({"targetSelection":{"agent":"claude"},"body":"次は別の担当",
        "nonce":"dedup","steer":true,"forceSteer":true}));
    let recorded=t.call("chat.sendChecked",input);
    let current=t.chat(id);
    let q=&current["queue"];
    let card=&q["cards"][0];
    assert_eq!(card["id"],recorded["message"]);
    assert_eq!(card["agent"],"claude");
    assert_eq!(card["interrupt"],true);
    assert_eq!(card["steer"],0);
    assert_eq!(card["steerable"],false);
    let mut edit=merge(origin.clone(),json!({"action":"holdEdit","id":card["id"],"fingerprint":card["fingerprint"],"editor":"window","editId":"edit"}));
    t.call("chat.queue",edit.clone());
    edit["action"]=json!("edit");
    for command in ["/compact","  /compact"] {
        edit["body"]=json!(command);
        t.reject("chat.queue",edit.clone());
    }
    edit["action"]=json!("releaseEdit");
    t.call("chat.queue",edit);
    assert_eq!(t.chat(id)["queue"]["cards"][0],*card);
    origin=merge(origin,json!({"action":"send","id":card["id"],"fingerprint":card["fingerprint"],
        "version":q["version"],"generation":q["generation"],"operationId":"next","turn":q["turn"],
        "liveTurnId":q["liveTurnId"],"head":true}));
    t.reject("chat.queue",origin.clone());
    origin["head"]=json!(false);
    let agent=t.root.join("bin/claude").with_extension(env::consts::EXE_EXTENSION);
    let hidden=t.root.join("hidden-claude");
    fs::rename(&agent,&hidden).unwrap();
    t.reject("chat.queue",origin.clone());
    assert_eq!(t.chat(id)["queue"]["interruptState"],"ready");
    fs::rename(&hidden,&agent).unwrap();
    assert_eq!(t.call("chat.queue",origin)["status"],"accepted");
    let (data,after)=t.reply(id,"次は別の担当");
    assert_eq!(after["agent"],"claude");
    assert_eq!(after["session"],"claude-session");
    assert_eq!(find(&data["bots"],"id",&bot["bot"])["agent"],"codex");
    assert_eq!(find(&data["bots"],"id",&bot["bot"])["permission"],b["permission"]);
}

fn queue_interrupt_turn(t:&Lab) {
    let bot=t.create_bot(json!({"takingOver":true,"name":"中断確認","agent":"codex"}));
    let id=&bot["chat"];
    t.send(id,"応答だけの中断を待つ");
    let view=until(|| {
        let v=t.chat(id);
        (v["queue"]["interruptible"]==true).then_some(v)
    });
    let q=&view["queue"];
    let c=find(&view["chats"],"id",id);
    let b=find(&view["bots"],"id",&bot["bot"]);
    let mut p=json!({"action":"interrupt","operationId":"interrupt-1","chat":id,"botId":b["id"],
        "expectedEnvironment":view["environmentId"],"expectedRoot":view["root"],
        "expectedChat":{"session":c["session"],"launch":c["launch"],"agent":c["agent"],"cwd":c["cwd"],
            "botRevision":b["revision"],"effectivePermission":b["permission"]},
        "turn":q["turn"],"generation":q["generation"],"liveTurnId":"earlier"});
    t.reject("chat.queue",p.clone());
    p["liveTurnId"]=q["liveTurnId"].clone();
    assert_eq!(t.call("chat.queue",p.clone())["status"],"pending");
    let stopped=t.wait_for(id,"messages",|m|m["id"]==q["turn"] && m["delivery"]=="failed");
    assert_eq!(stopped["manual_stop"],1);
    assert_eq!(t.call("chat.queue",p.clone())["status"],"confirmed");
    t.send(id,"中断後の通常応答");
    let (_,after)=t.reply(id,"中断後の通常応答");
    assert_eq!(after["pid"],c["pid"]);
    p["operationId"]=json!("stale");
    t.reject("chat.queue",p);
}

fn queue_claude_interrupt(t: &Lab) {
    let bot = t.create_bot(json!({"takingOver":true,"name":"応答の中断","agent":"claude","follow":"queue"}));
    let id = &bot["chat"];
    for probe in ["通常中断", "終端先着", "遅い終端", "拒否継続", "応答なし"] {
        t.send(id, &format!("Claude 中断検査 {probe}"));
        let view = until(|| {
            let v = t.chat(id);
            (v["queue"]["interruptible"] == true).then_some(v)
        });
        let q = &view["queue"];
        let c = find(&view["chats"],"id",id);
        let b = find(&view["bots"],"id",&bot["bot"]);
        let mut p = json!({"action":"interrupt","operationId":probe,"chat":id,"botId":b["id"],
            "expectedEnvironment":view["environmentId"],"expectedRoot":view["root"],
            "expectedChat":{"session":c["session"],"launch":c["launch"],"agent":c["agent"],"cwd":c["cwd"],
                "botRevision":b["revision"],"effectivePermission":b["permission"]},
            "turn":q["turn"],"generation":"stale","liveTurnId":q["liveTurnId"]});
        t.reject("chat.queue", p.clone());
        p["generation"] = q["generation"].clone();
        let queued = format!("予約済み {probe}");
        if probe != "応答なし" {
            t.send(id, &queued);
            assert_eq!(t.chat(id)["queue"]["cards"].as_array().unwrap().len(), 1);
        }
        assert_eq!(t.call("chat.queue", p.clone())["status"], "pending");
        if probe == "応答なし" {
            t.wait_for(id,"messages",|m| m["id"] == q["turn"] && m["delivery"] == "failed");
            assert_eq!(t.call("chat.queue", p)["status"], "unknown");
            continue;
        }
        let (data, after) = t.reply(id, &queued);
        assert_eq!(after["pid"], c["pid"]);
        assert_eq!(after["session"], c["session"]);
        let replay = t.call("chat.queue", p.clone());
        assert_eq!(replay["replayed"], true);
        assert_eq!(replay["turnId"], q["liveTurnId"]);
        assert_eq!(replay["cancelled"], probe != "拒否継続");
        if probe == "拒否継続" {
            assert_eq!(replay["status"], "rejected");
            assert_eq!(replay["refusal"]["detail"], "処理を続けています");
            assert!(rows(&data["messages"]).iter().any(|m| m["body"] == "拒否したので継続"));
        } else {
            assert_eq!(replay["status"], "confirmed");
            assert_eq!(find(&data["messages"], "id", &q["turn"])["manual_stop"], 1);
        }
        p["operationId"] = json!("次の応答");
        t.reject("chat.queue", p);
    }
}

fn queue_stop_and_retry(t: &Lab) {
    let cid = t.bot("中断");
    // The provider must stay active until stop, even across slow desktop calls.
    t.send(&cid, "端末終了の検証");
    t.wait_for(&cid, "messages", |m| m["delivery"] == "running");
    t.send(&cid, "後続");
    assert_eq!(deliveries(&t.chat(&cid), "messages"), ["running", "queued"]);
    t.call("stop", json!({"chat":cid}));
    let s = t.chat(&cid);
    assert_eq!(deliveries(&s, "messages"), ["failed", "failed"]);
    t.call(
        "message.retry",
        json!({"id":s["messages"][1]["id"],"chat":cid}),
    );
    let (s, _) = t.reply(&cid, "後続");
    assert_eq!(deliveries(&s, "messages"), ["failed", "sent", "saved"]);
}

fn multiple_recipients(t: &Lab) {
    let members = ["メンバー1", "メンバー2"]
        .map(|name| t.call("bot.save", json!({"name":name}))["bot"].take());
    let r = t.call("room.create", json!({"name":"二人へ","members":members}));
    t.call(
        "room.post",
        json!({"room":r["room"],"members":members,"body":"両方に連絡"}),
    );
    for c in rows(&t.snapshot()["chats"])
        .iter()
        .filter(|c| c["room"] == r["room"])
    {
        t.reply(&c["id"], "両方に連絡");
    }
    let s = t.chat(&r["chat"]);
    let msgs = rows(&s["messages"]);
    let owner = msgs
        .iter()
        .filter(|m| m["role"] == "owner")
        .collect::<Vec<_>>();
    assert_eq!(owner.len(), 1);
    assert_eq!(owner[0]["copies"][0]["delivery"], "sent");
    assert_eq!(
        msgs.iter()
            .filter(|m| m["role"] == "agent")
            .map(|m| text(&m["chat"]))
            .collect::<std::collections::HashSet<_>>()
            .len(),
        2
    );
}

fn worker_does_not_erase_owner_decision(t: &Lab) {
    let cid = t.parent("確認待ち");
    let n = t.add_job(&cid, "調査");
    t.call(
        "item.ask",
        json!({"item":n,"reason":"確認が必要","questions":[{"prompt":"進めますか？"}]}),
    );
    let w = t.worker(&n, "資料の確認", "参考資料を集める");
    let (_, worker) = t.reply(&w, "参考資料");
    let (s, parent) = t.reply(&cid, "参考資料");
    assert_eq!(t.terminal(&worker)["parent"], parent["address"]);
    let item = find(&s["items"], "id", &n);
    assert_eq!(item["state"], "needs_you");
    assert_eq!(item["reason"], "確認が必要");
    assert_eq!(find(&s["questions"], "item", &n)["origin"], cid);
}

fn user_input_protocols(t: &Lab) {
    for agent in ["claude", "codex"] {
        let cid = t.call(
            "bot.save",
            json!({"name":format!("質問{agent}"),"agent":agent}),
        )["chat"]
            .take();
        t.send(&cid, "対話試験");
        let r = until(|| {
            let v = t.call("orchestration.workerApprovals", json!({"chat":cid}));
            (!rows(&v["approvals"]).is_empty()).then_some(v)
        });
        assert_eq!(rows(&r["approvals"]).len(), 1);
        let request = &r["approvals"][0];
        assert_eq!(
            rows(&serde_json::from_str::<V>(text(&request["questions"])).unwrap()).len(),
            2
        );
        t.reject(
            "orchestration.approvalAnswer",
            json!({"id":request["id"],"allow":true,"answers":["甲"]}),
        );
        t.call(
            "orchestration.approvalAnswer",
            json!({"id":request["id"],"allow":true,"answers":["乙","軽いから"]}),
        );
        t.reply(&cid, "対話成功");
        let token: String = t
            .db()
            .query_row("SELECT token FROM chats WHERE id=?", [text(&cid)], |r| {
                r.get(0)
            })
            .unwrap();
        let result = t.call("bots.asks", json!({"botToken":token}));
        let history = rows(&result["asks"]);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0]["question"], "どちら？");
        assert_eq!(history[0]["state"], "answered-delivered");
        assert!(!result.to_string().contains("軽いから"));
    }
}

fn approval_protocols(t: &Lab) {
    for agent in ["codex", "claude", "agy"] {
        let cid = t.call(
            "bot.save",
            json!({"name":format!("承認{agent}"),"agent":agent}),
        )["chat"]
            .take();
        for allow in [true, false] {
            t.send(&cid, "許可試験");
            let req = t.wait_for(&cid, "approvals", |a| a["chat"] == cid);
            assert_eq!(rows(&t.snapshot()["approvals"]).len(), 1);
            assert!(text(&req["description"]).contains("test.txt"));
            t.reject(
                "approval.answer",
                json!({"id":req["id"],"allow":true,"forSession":true}),
            );
            t.call("approval.answer", json!({"id":req["id"],"allow":allow}));
            t.reply(
                &cid,
                if allow {
                    "今回だけ許可"
                } else {
                    "拒否を確認"
                },
            );
            t.reject("approval.answer", json!({"id":req["id"],"allow":!allow}));
        }
    }
}

// Silence is not a refusal. Only the CLI itself can take its request back.
fn approval_waits_for_its_owner(t: &Lab) {
    for agent in ["codex", "claude", "agy"] {
        let cid = t.call("bot.save", json!({"name":format!("待つ{agent}"),"agent":agent}))["chat"].take();
        let waiting = |word: &str| t.wait_for(&cid, "approvals", |a| a["chat"] == cid && text(&a["description"]).contains(word));
        let state = |id: &V| t.db().query_row("SELECT state FROM approvals WHERE id=?", [text(id)], |r| r.get::<_, String>(0)).unwrap();

        t.send(&cid, "許可の取り下げ");
        let first = waiting("first.txt");
        let second = waiting("second.txt");
        assert_eq!(state(&first["id"]), "expired", "{agent}");
        t.reject("approval.answer", json!({"id":first["id"],"allow":true}));
        // The owner was away for a day.
        t.db().execute("UPDATE approvals SET created=created-86400000 WHERE id=?", [text(&second["id"])]).unwrap();
        thread::sleep(std::time::Duration::from_millis(900));
        assert_eq!(state(&second["id"]), "open", "{agent}");
        t.call("approval.answer", json!({"id":second["id"],"allow":true}));
        t.reply(&cid, "取り下げ後の許可");

        t.send(&cid, "長い許可");
        let long = waiting("長長長");
        assert!(text(&long["description"]).len() > 19_000 && !text(&long["description"]).contains("省略"), "{agent}");
        t.call("approval.answer", json!({"id":long["id"],"allow":true}));
        let longer = waiting("ここから先は省略しています");
        assert!(text(&longer["description"]).len() < 132_000, "{agent}");
        t.call("approval.answer", json!({"id":longer["id"],"allow":true}));
        t.reply(&cid, "長い許可を確認");

        t.send(&cid, "許可待ちで終了");
        let gone = waiting("never.txt");
        let failed = t.wait_for(&cid, "messages", |m| m["body"] == "許可待ちで終了" && m["delivery"] == "failed");
        assert!(text(&failed["error"]).contains("接続が終了しました"), "{failed}");
        assert_eq!(state(&gone["id"]), "expired", "{agent}");
    }
}

// What an agent said on the way stays readable, and the answer stays one row.
fn words_before_the_answer(t: &Lab) {
    for agent in ["codex", "claude", "agy"] {
        let cid = t.call("bot.save", json!({"name":format!("説明{agent}"),"agent":agent}))["chat"].take();
        let said = |ask: &str| {
            let d = t.chat(&cid);
            let all = rows(&d["messages"]);
            let opener = all.iter().find(|m| m["body"] == ask).unwrap()["id"].clone();
            all.iter().filter(|m| m["reply_to"] == opener)
                .map(|m| format!("{} {}", text(&m["role"]), text(&m["body"]))).collect::<Vec<_>>()
        };
        t.send(&cid, "途中の説明");
        t.reply(&cid, "直しました。");
        assert_eq!(said("途中の説明"), ["progress まず、設定を読みます。", "tool 読む",
            "progress 次に、原因を調べます。", "tool 調べる", "agent 直しました。"], "{agent}");

        t.send(&cid, "最後に道具");
        t.reply(&cid, "確認、しました。");
        assert_eq!(said("最後に道具"), ["tool 片付け", "agent 確認、しました。"], "{agent}");

        t.send(&cid, "途中で落ちる");
        t.wait_for(&cid, "messages", |m| m["body"] == "途中で落ちる" && m["delivery"] == "failed");
        assert_eq!(said("途中で落ちる"), ["progress ここまで、分かりました。", "tool 調べる", "progress 原因は、"], "{agent}");

        t.send(&cid, "途中で止める");
        t.wait_for(&cid, "streams", |s| s["chat"] == cid && text(&s["body"]) == "長い、作業を始めます。");
        t.call("stop", json!({"chat":cid}));
        t.wait_for(&cid, "messages", |m| m["body"] == "途中で止める" && m["delivery"] == "failed");
        assert_eq!(said("途中で止める"), ["progress 長い、作業を始めます。"], "{agent}");
        assert!(t.db().query_row("SELECT count(*) FROM streams", [], |r| r.get::<_, i64>(0)).unwrap() == 0);
    }
}

// A plan is no message of the agent, and a question asked without waiting is
// no final answer. Both stay in the answer.
fn codex_plan_and_open_question(t: &Lab) {
    let cid = t.call("bot.save", json!({"name":"計画と質問","agent":"codex"}))["chat"].take();
    let said = |ask: &str| {
        let d = t.chat(&cid);
        let all = rows(&d["messages"]);
        let opener = all.iter().rfind(|m| m["body"] == ask).unwrap()["id"].clone();
        all.iter().filter(|m| m["reply_to"] == opener)
            .map(|m| format!("{} {}", text(&m["role"]), text(&m["body"]).trim())).collect::<Vec<_>>()
    };
    t.send(&cid, "計画だけ返す");
    t.reply(&cid, "1. 書く");
    assert_eq!(said("計画だけ返す"), ["agent # 計画\n1. 書く"]);
    t.send(&cid, "計画に一言添える");
    t.reply(&cid, "進めてよいですか");
    assert_eq!(said("計画に一言添える"), ["agent # 計画\n1. 書く\n\n進めてよいですか"]);

    let open = || rows(&t.chat(&cid)["askedQuestions"]).to_vec();
    for answer in [true, false] {
        t.send(&cid, "待たずに質問");
        t.reply(&cid, "2 + 3 = 5");
        assert_eq!(said("待たずに質問"), ["progress 色を聞いておきます。", "tool 計算",
            "agent 好きな色は？\n- 赤\n- 青\n\n2 + 3 = 5"]);
        let waiting = open();
        assert_eq!(waiting.len(), 1, "{waiting:?}");
        let q = serde_json::from_str::<V>(text(&waiting[0]["questions"])).unwrap();
        assert_eq!(q, json!([{"question":"好きな色は？","options":[{"label":"赤"},{"label":"青"}]}]));
        // Compacting the conversation is no answer.
        let db = t.db();
        db.execute("INSERT INTO messages(chat,role,body,created,delivery,compact) VALUES(?,'owner','/compact',?,'sent',1)",
            (text(&cid), i64::MAX / 2)).unwrap();
        let compact = db.last_insert_rowid();
        db.execute("INSERT INTO timings(message,started) VALUES(?,?)", [compact, i64::MAX / 2]).unwrap();
        assert_eq!(open(), waiting);
        db.execute("UPDATE messages SET compact=NULL WHERE id=?", [compact]).unwrap();
        assert!(open().is_empty());
        db.execute("DELETE FROM timings WHERE message=?", [compact]).unwrap();
        db.execute("DELETE FROM messages WHERE id=?", [compact]).unwrap();
        if answer {
            t.send(&cid, "> 好きな色は？\n\n赤");
            t.reply(&cid, "赤");
        } else {
            let origin = json!({"sessionId":cid,"itemId":waiting[0]["id"],"promptKey":waiting[0]["id"],"message":waiting[0]["message"]});
            assert_eq!(t.call("agentSession.skipAsyncQuestions", origin.clone())["changed"], true);
            assert_eq!(t.call("agentSession.skipAsyncQuestions", origin)["changed"], false);
        }
        assert!(open().is_empty());
    }
}

// With a goal, Codex opens its next turn by itself. Each turn gets its own
// answer, an input joins the open turn, and a stop holds the goal.
fn codex_goal_turns(t: &Lab) {
    let bot = t.create_bot(json!({"takingOver":true,"name":"目標","agent":"codex"}));
    let cid = &bot["chat"];
    let answer = |body: &str| t.wait_for(cid, "messages", |m| m["role"] == "agent" && m["body"] == body);
    let asked = |id: &V| rows(&t.chat(cid)["messages"]).iter().find(|m| m["id"] == *id).cloned();
    t.send(cid, "目標を続ける");
    let first = answer("一");
    let second = answer("二");
    assert_ne!(second["reply_to"], first["reply_to"]);
    // It belongs to the message that set the goal.
    assert_eq!(second["root"], first["root"]);
    let third = until(|| {
        let v = t.chat(cid);
        (v["queue"]["interruptible"] == true && v["queue"]["liveTurnId"].is_string()
            && rows(&v["messages"]).iter().any(|m| m["body"] == "二") && find(&v["chats"], "id", cid)["running"] == 1).then_some(v)
    });
    let c = find(&third["chats"], "id", cid).clone();
    t.call("chat.send", json!({"chat":cid,"body":"途中の質問","steer":false}));
    fs::write(Path::new(text(&c["cwd"])).join(".goal-go"), "").unwrap();
    answer("三");
    let seventh = answer("七");
    assert_eq!(asked(&seventh["reply_to"]).unwrap()["body"], "途中の質問");
    // What Codex said before the input arrived is not lost.
    assert!(rows(&t.chat(cid)["messages"]).iter().any(|m| m["role"] == "progress" && m["body"] == "四を数えます。"));
    t.call("chat.send", json!({"chat":cid,"body":"目標への追記","steer":true}));
    answer("追記を反映");
    let view = until(|| {
        let v = t.chat(cid);
        (v["queue"]["interruptible"] == true && v["queue"]["liveTurnId"] == "goal-f").then_some(v)
    });
    let interrupt = merge(queue_origin(&view, &bot), json!({"action":"interrupt","operationId":"stop-goal",
        "turn":view["queue"]["turn"],"generation":view["queue"]["generation"],"liveTurnId":"goal-f"}));
    assert_eq!(t.call("chat.queue", interrupt)["status"], "pending");
    t.wait_for(cid, "messages", |m| m["id"] == view["queue"]["turn"] && m["delivery"] == "failed");
    t.send(cid, "止めた後の依頼");
    let (_, after) = t.reply(cid, "止めた後に返事");
    assert_eq!(after["pid"], c["pid"]);

    // Stop ends the process, and the next one must not take the goal up again:
    // neither after an answer, nor in the turn that set the goal, nor when the
    // bot was paused.
    let folder = |cid: &V| Path::new(text(&find(&t.chat(cid)["chats"], "id", cid)["cwd"])).to_owned();
    for (ask, words) in [("目標の途中で止める", "目標を始めました"), ("最初の番で止める", "目標の作業中です"), ("最初の番で止める", "")] {
        let bot = t.create_bot(json!({"takingOver":true,"name":format!("目標を止める {ask} {words}"),"agent":"codex"}));
        let cid = &bot["chat"];
        t.send(cid, ask);
        let cwd = folder(cid);
        until(|| fs::read_to_string(cwd.join(".goal-state")).is_ok_and(|s| s == "active").then_some(()));
        if words.is_empty() {
            let set = |paused: bool| t.call("bots.update", json!({"botId":bot["bot"],"updates":{"paused":paused}}));
            set(true);
            set(false);
        } else {
            until(|| t.chat(cid).to_string().contains(words).then_some(()));
            t.call("stop", json!({"chat":cid}));
        }
        t.send(cid, "止めた後の依頼");
        t.reply(cid, "止めた後に返事");
        assert_eq!(fs::read_to_string(cwd.join(".goal-state")).unwrap(), "paused");
        assert!(!cwd.join(".goal-went-on").exists());
    }

    // Plan mode would not reach a turn of the goal, and the goal is not lost.
    let bot = t.create_bot(json!({"takingOver":true,"name":"目標中の計画","agent":"codex"}));
    let cid = &bot["chat"];
    t.call("bot.controls", json!({"bot":bot["bot"],"revision":t.profile(&bot["bot"])["revision"],
        "updates":{"launch":{"model":"test-dispatch","options":{"effort":"medium"}}}}));
    let checked = |mode: Option<&str>, body: &str| {
        let origin = || {
            let view = t.chat(cid);
            let c = find(&view["chats"], "id", cid).clone();
            let mut p = queue_origin(&view, &bot);
            for key in ["model", "agent_effort", "service_tier", "permission_choice"] {
                p["expectedChat"][key] = c[key].clone();
            }
            p["expectedChat"]["interactionVersion"] = view["composerMode"]["version"].clone();
            p
        };
        if let Some(mode) = mode {
            t.call("chat.setInteractionMode", merge(origin(), json!({"mode":mode})));
        }
        t.call("chat.sendChecked", merge(origin(), json!({"body":body,"nonce":body,"delivery":"queue-if-active","stagedTarget":null})));
    };
    let state = || fs::read_to_string(folder(cid).join(".goal-state")).unwrap();
    checked(None, "目標中の計画");
    until(|| t.chat(cid).to_string().contains("計画の前です").then_some(()));
    checked(Some("plan"), "計画検査一");
    fs::write(folder(cid).join(".goal-go"), "").unwrap();
    t.reply(cid, "計画検査一 plan");
    until(|| (state() == "active").then_some(()));
    // A failed plan does not leave the goal paused, and a completed goal stays so.
    let held = || t.db().query_row("SELECT count(*) FROM settings WHERE name='chat.goal-held/'||?", [text(cid)], |r| r.get::<_, i64>(0)).unwrap();
    let failed = |body: &str| t.wait_for(cid, "messages", |m| m["body"] == body && m["delivery"] == "failed");
    checked(None, "計画の途中で失敗");
    failed("計画の途中で失敗");
    until(|| (state() == "active" && held() == 0).then_some(()));
    // A new process: Codex would open a turn before the input arrives.
    let restart = || {
        let c = find(&t.chat(cid)["chats"], "id", cid).clone();
        t.run("hc", &["kill", text(&c["address"])]);
        t.wait_for(cid, "chats", |c| c["id"] == *cid && c["pid"].is_null());
    };
    restart();
    checked(None, "計画検査二");
    t.reply(cid, "計画検査二 plan");
    assert!(!folder(cid).join(".goal-went-on").exists());
    until(|| (state() == "active").then_some(()));
    // Without Plan mode, the input joins that turn.
    restart();
    checked(Some("default"), "計画検査三");
    t.reply(cid, "計画検査三 default");
    assert!(folder(cid).join(".goal-went-on").exists());
    assert_eq!(state(), "active");
    // The process ends during the plan. The next one lets the goal go on.
    checked(Some("plan"), "計画の途中で終了");
    failed("計画の途中で終了");
    assert_eq!((state().as_str(), held()), ("paused", 1));
    checked(None, "計画検査四");
    t.reply(cid, "計画検査四 plan");
    until(|| (state() == "active" && held() == 0).then_some(()));
    checked(None, "計画の途中で完了");
    t.reply(cid, "計画の間に目標も完了");
    until(|| (held() == 0).then_some(()));
    assert_eq!(state(), "complete");
}

// An MCP server asks for approval or for input, and agy asks with a form.
fn form_requests(t: &Lab) {
    let cid = t.call("bot.save", json!({"name":"MCPの確認","agent":"codex"}))["chat"].take();
    t.send(&cid, "MCPの許可");
    let mut seen = vec![];
    for (allow, session) in [(true, false), (true, true), (false, false)] {
        let req = t.wait_for(&cid, "approvals", |a| a["chat"] == cid && !seen.contains(&a["id"]));
        assert!(text(&req["description"]).contains("write_note") && text(&req["description"]).contains(r#"{"text":"first"}"#), "{req}");
        assert_eq!(req["session_option"], 1);
        t.call("approval.answer", json!({"id":req["id"],"allow":allow,"forSession":session}));
        seen.push(req["id"].clone());
    }
    let (data, _) = t.reply(&cid, "MCP ");
    let answer = rows(&data["messages"]).iter().rfind(|m| m["role"] == "agent").unwrap()["body"].clone();
    assert_eq!(text(&answer), format!("MCP {} {} {}", json!({"action":"accept","content":null,"_meta":null}),
        json!({"action":"accept","content":null,"_meta":{"persist":"session"}}),
        json!({"action":"cancel","content":null,"_meta":{"codex_approval_cancellation_reason":"user"}})));

    let form = |cid: &V, prior: &V| t.wait_for(cid, "approvals", |a| a["chat"] == *cid && a["id"] != *prior);
    let fill = |req: &V, answers: V| t.call("approval.answer", json!({"id":req["id"],"allow":true,"answers":answers}));
    t.send(&cid, "MCPの入力欄");
    let req = form(&cid, &V::Null);
    fill(&req, json!([{"questionId":"q1","optionIds":["o2"]},{"questionId":"q2","optionIds":[],"other":"0"}]));
    // The server takes no zero, so the card comes back.
    let again = form(&cid, &req["id"]);
    assert!(text(&again["questions"]).contains("範囲内の数値"), "{again}");
    fill(&again, json!([{"questionId":"q1","optionIds":["o2"]},{"questionId":"q2","optionIds":[],"other":"2"}]));
    t.reply(&cid, &format!("入力 {}", json!({"_meta":null,"action":"accept","content":{"color":"blue","count":2}})));

    let cid = t.call("bot.save", json!({"name":"agyの質問","agent":"agy"}))["chat"].take();
    t.send(&cid, "入力欄で質問");
    let req = form(&cid, &V::Null);
    fill(&req, json!([{"questionId":"q1","optionIds":["o2"]},{"questionId":"q2","optionIds":["o1"],"other":"ねぎ"}]));
    t.reply(&cid, &format!("選択 {}", json!({"action":"accept","content":{"q1":"2","q2":["1"],"q2_other":"ねぎ"}})));
}

// Nobody operates the conversation after its terminal dies.
fn terminal_exit_is_settled_at_once(t: &Lab) {
    let db = t.db();
    let read = |sql: &str, id: &V| db.query_row(sql, [text(id)], |r| r.get::<_, String>(0)).unwrap();
    let cid = t.bot("見守り");
    t.send(&cid, "端末終了の検証");
    let c = t.wait_for(&cid, "chats", |c| c["id"] == cid && c["running"] == 1);
    t.run("hc", &["kill", text(&c["address"])]);
    until(|| (read("SELECT delivery FROM messages WHERE chat=? AND role='owner'", &cid) == "failed").then_some(()));
    assert!(read("SELECT error FROM messages WHERE chat=? AND role='owner'", &cid).contains("hc による強制終了"));
    assert_eq!(read("SELECT coalesce(token,'') FROM chats WHERE id=?", &cid), "");

    // A worker that was asked directly has no plan to watch it.
    let parent = t.parent("直接頼んだ担当の親");
    let w = t.call("orchestration.workerStart", json!({"from":parent,"spec":"端末終了の検証","worktree":"current","agent":"codex"}));
    let worker = t.wait_for(&w["chat"], "chats", |c| c["id"] == w["chat"] && c["running"] == 1);
    t.run("hc", &["kill", text(&worker["address"])]);
    let told = until(|| db.query_row("SELECT body FROM messages WHERE chat=? AND source=? ORDER BY id DESC LIMIT 1",
        [text(&parent), text(&w["chat"])], |r| r.get::<_, String>(0)).ok());
    eprintln!("{told}");
    assert_ne!(read("SELECT state FROM dispatches WHERE worker=? ORDER BY id DESC LIMIT 1", &w["chat"]), "running");
}

// The turn was answered, but Claude left work running that owed one more
// answer. Losing the terminal must not lose that silently.
fn claude_background_lost_with_terminal(t: &Lab) {
    let offer = |cid: &V| rows(&t.call("agentSession.restartResumable", json!({}))["sessions"])
        .iter().find(|o| o["sessionId"] == *cid).cloned();
    let ask = |cid: &V, body: &str| {
        t.send(cid, body);
        let (_, c) = t.reply(cid, "頼みました");
        let db = t.db();
        until(|| db.query_row("SELECT 1 FROM settings WHERE name='chat.work/'||?", [text(cid)], |_| Ok(())).ok());
        assert!(offer(cid).is_none());
        c
    };
    let go_on = |cid: &V, body: &str| {
        let lost = until(|| offer(cid));
        assert_eq!((&lost["background"], &lost["exitUnproven"]), (&json!(true), &json!(false)), "{lost}");
        assert_eq!(lost["latestPrompt"], body);
        let ids = json!({"sessionIds":[cid],"markers":{(text(cid)):lost["marker"]}});
        let result = t.call("agentSession.restartContinue", ids);
        assert_eq!(result["continued"][0]["sessionId"], *cid, "{result}");
        let done = t.wait_for(cid, "messages", |m| m["purpose"] == "continuation" && m["delivery"] == "sent");
        assert!(text(&done["body"]).contains("中断しました"), "{done}");
        assert!(offer(cid).is_none());
        // The original request ran once, and its answer stays.
        let data = t.chat(cid);
        let asked = rows(&data["messages"]).iter().filter(|m| m["role"] == "owner" && m["body"] == body).collect::<Vec<_>>();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["delivery"], "sent");
    };
    let bot = t.create_bot(json!({"takingOver":true,"name":"裏の仕事が消える","agent":"claude"}));
    let c = ask(&bot["chat"], "裏の担当に頼む 手渡し");
    t.run("hc", &["kill", text(&c["address"])]);
    go_on(&bot["chat"], "裏の担当に頼む 手渡し");

    // Mail that was answered in the meantime does not hide what was lost.
    let bot = t.create_bot(json!({"takingOver":true,"name":"裏の仕事の間に連絡","agent":"claude"}));
    let cid = &bot["chat"];
    let c = ask(cid, "裏の担当に頼む 間に連絡");
    mail(t, cid, "別の担当からの連絡");
    t.reply(cid, "連絡を受けました");
    t.run("hc", &["kill", text(&c["address"])]);
    go_on(cid, "裏の担当に頼む 間に連絡");

    // Nor does mail that was still being answered.
    let bot = t.create_bot(json!({"takingOver":true,"name":"連絡の途中で落ちる","agent":"claude"}));
    let cid = &bot["chat"];
    let c = ask(cid, "裏の担当に頼む 間に連絡");
    let note = mail(t, cid, "返事の途中で落ちる連絡");
    let db = t.db();
    until(|| db.query_row("SELECT 1 FROM provider_turns WHERE message=? AND accepted IS NOT NULL", [note], |_| Ok(())).ok());
    t.run("hc", &["kill", text(&c["address"])]);
    go_on(cid, "裏の担当に頼む 間に連絡");

    // An update closes the process as well, but keeps its terminal.
    #[cfg(unix)]
    {
        let cli = t.root.join("versioned-bots");
        let stage = t.root.join("next-bots");
        t.run("/bin/cp", &[CLI, cli.to_str().unwrap()]);
        let bot = t.create_bot(json!({"takingOver":true,"name":"更新で裏の仕事が消える","agent":"claude"}));
        let cid = &bot["chat"];
        let input = json!({"chat":cid,"body":"裏の担当に頼む 手渡し"});
        t.run(cli.to_str().unwrap(), &["chat.send", &input.to_string()]);
        let (_, before) = t.reply(cid, "頼みました");
        let db = t.db();
        until(|| db.query_row("SELECT 1 FROM settings WHERE name='chat.work/'||?", [text(cid)], |_| Ok(())).ok());
        t.run("/bin/cp", &[CLI, stage.to_str().unwrap()]);
        fs::rename(stage, &cli).unwrap();
        t.run("hc", &["send", text(&before["address"]), "bots-wake"]);
        go_on(cid, "裏の担当に頼む 手渡し");
        assert_eq!(find(&t.snapshot()["chats"], "id", cid)["address"], before["address"]);
    }

    // A worker has no owner who could press a button. Its parent hears at once.
    let parent = t.parent("裏の仕事が消えた担当の親");
    let w = t.call("orchestration.workerStart", json!({"from":parent,"spec":"裏の担当に頼む 手渡し","worktree":"current","agent":"claude"}));
    let (_, worker) = t.reply(&w["chat"], "頼みました");
    thread::sleep(std::time::Duration::from_secs(3));
    let told = || rows(&t.chat(&parent)["messages"]).iter().any(|m| m["source"] == w["chat"] && m["purpose"] == "worker_stopped");
    assert!(!told());
    t.run("hc", &["kill", text(&worker["address"])]);
    until(|| told().then_some(()));
}

fn recover_abrupt_exit(t: &Lab) {
    let cid = t.bot("異常終了");
    t.send(&cid, "端末終了の検証");
    let c = t.wait_for(&cid, "chats", |c| c["id"] == cid && c["running"] == 1);
    t.run("hc", &["kill", text(&c["address"])]);
    until(|| (t.terminal(&c)["state"] == "finished").then_some(()));
    // The listener can settle the exit before this explicit recovery does.
    assert!(t.call("recover", json!({}))["interrupted"].as_i64().unwrap() <= 1);
    assert_eq!(t.chat(&cid)["messages"][0]["delivery"], "failed");
    t.send(&cid, "復旧を確認");
    t.reply(&cid, "復旧を確認");
}

fn peer_independent_receipts(t: &Lab) {
    let cid = t.bot("依頼主");
    let dest = t.call("bot.save", json!({"name":"宛先甲","agent":"claude"}));
    t.send(&cid, "有効な依頼の直後に無効な宛先");
    t.reply(&dest["chat"], "正しい依頼");
    let (s, _) = t.reply(&cid, "正しい依頼");
    let msgs = rows(&s["messages"]);
    assert!(msgs.iter().any(|m| m["body"] == "2件目だけ不成立"));
    assert_eq!(msgs.iter().filter(|m| m["role"] == "answer").count(), 1);
    t.send(&cid, "重複試験");
    let (s, _) = t.reply(&cid, "重複試験");
    assert_eq!(rows(&s["items"]).len(), 1);
}

fn reuse_reset_and_takeover(t: &Lab) {
    let b = t.call("bot.save", json!({"name":"引継ぎ"}));
    let cid = &b["chat"];
    t.send(cid, "最初");
    let (_, first) = t.reply(cid, "新規 最初");
    t.send(cid, "続き");
    let (_, second) = t.reply(cid, "再開 続き");
    assert_eq!(first["pid"], second["pid"]);
    t.call("chat.reset", json!({"chat":cid}));
    t.send(cid, "初期化後");
    let (_, third) = t.reply(cid, "新規 初期化後");
    assert_ne!(first["pid"], third["pid"]);
    let take = t.call(
        "bots.takeOver",
        json!({
            "bot":b["bot"],"folder":t.repo,"title":"既存作業",
            "agent":"claude","body":"既存フォルダー"
        }),
    );
    let (_, c) = t.reply(&take["chat"], "既存フォルダー");
    assert_eq!(c["cwd"], json!(t.repo));
    assert_eq!(c["agent"], "claude");
    t.call("chat.close", take.clone());
    t.call("chat.forget", take.clone());
    let snap = t.snapshot();
    let c = find(&snap["chats"], "id", &take["chat"]);
    assert_eq!(c["cwd"], first["cwd"]);
    assert!(c["session"].is_null());
}

fn quiet_run_delivery(t: &Lab) {
    let b = t.create_bot(json!({"takingOver":true,"name":"日次","agent":"codex","project":t.repo}));
    let c = &b["chat"];
    let j=t.call("automation.create",json!({"name":"定期点検","creationKey":"quiet","agentId":"codex","callerSessionId":c,"prompt":"定期点検の検査結果","bot":{"botId":b["bot"],"runsIn":"new","resultsTo":"chat"},"rrule":"15 8 * * 1-5","enabled":false,"dtstart":1}))["job"].take();
    let start = t.call("automation.runNow", json!({"id":j}));
    t.reply(&start["chat"], "新規 定期点検の検査結果");
    let get = || {
        t.wait_for(c, "messages", |m| {
            m["automationResult"]["runId"] == start["runId"]
        })
    };
    let before = get();
    assert_eq!(before["automationResult"]["outcome"], "finished");
    assert!(before["automationResult"]["readWith"].is_null());
    assert!(
        !rows(&t.chat(c)["messages"])
            .iter()
            .any(|m| m["role"] == "agent")
    );
    t.send(c, "起動時に一度だけ拒否");
    t.wait_for(c, "messages", |m| {
        m["role"] == "owner" && m["delivery"] == "failed"
    });
    assert!(get()["automationResult"]["readWith"].is_null());
    t.send(c, "結果を検査する一回目");
    let (data, _) = t.reply(c, "予定を確認した");
    let carrier = find(&data["messages"], "body", &json!("結果を検査する一回目"));
    assert_eq!(get()["automationResult"]["readWith"], carrier["id"]);
    t.send(c, "結果を検査する二回目");
    t.reply(c, "二度読んでいない");
    assert_eq!(get()["automationResult"]["readWith"], carrier["id"]);
    let new = t.call("automation.runNow", json!({"id":j}));
    t.reply(&new["chat"], "新規 定期点検の検査結果");
    let note = || {
        t.wait_for(c, "messages", |m| {
            m["automationResult"]["runId"] == new["runId"]
        })
    };
    assert_eq!(note()["automationResult"]["cleared"], false);
    t.call("chat.reset", json!({"chat":c}));
    assert_eq!(note()["automationResult"]["cleared"], true);
    t.send(c, "クリアした後の発言");
    t.reply(c, "クリア前の結果なし");
}
fn cancel_chat_watch(t: &Lab) {
    let bot =
        t.create_bot(json!({"takingOver":true,"name":"受付係","agent":"codex","project":t.repo}));
    let gate = t.root.join("release-automation");
    let prompt = format!("処理を続ける\n{}\n自動実行の受領を保留", gate.display());
    let job=t.call("automation.create",json!({"creationKey":"admit","agentId":"codex","callerSessionId":bot["chat"],"name":"受領","prompt":prompt,"bot":{"botId":bot["bot"],"runsIn":"new","resultsTo":"owner"},"rrule":"15 8 * * 1-5","enabled":false,"dtstart":1}))["job"].take();
    let started = t.call("automation.runNow", json!({"id":job}));
    let chat = &started["chat"];
    let key = json!({"automationId":job.to_string(),"runId":started["runId"]});
    let show = || t.call("automation.runs", key.clone())["run"].take();
    until(|| gate.with_extension("waiting").exists().then_some(()));
    let active = show();
    assert_eq!(active["status"], "dispatched", "{active}");
    assert!(active["dispatchedAt"].is_number());
    let ended = t.call("automation.cancelRun", key.clone())["run"].take();
    assert_eq!(ended["errorCode"], "runCancelled");
    assert_eq!(ended["dispatchedAt"], active["dispatchedAt"]);
    assert_eq!(ended["usage"]["unavailableReason"], "run_not_finished");
    fs::write(gate, "").unwrap();
    t.reply(chat, "自動実行の受領を保留");
    assert_eq!(show(), ended);
    assert_eq!(t.call("automation.cancelRun", key)["run"], ended);
    assert!(
        !rows(&t.chat(&bot["chat"])["messages"])
            .iter()
            .any(|m| m["purpose"] == "automation-result")
    );
    t.call("stop", json!({"chat":chat}));
}

fn usage_is_per_session(t: &Lab) {
    for (agent, total) in [("codex", 120), ("claude", 42)] {
        let bot = t.call("bot.save", json!({"name":agent,"agent":agent}));
        let cid = &bot["chat"];
        let job=t.call("job.add",json!({"chat":cid,"title":"使用量","prompt":"使用量の確認","days":"daily","at":"09:02"}));
        let list = || t.call("automation.runs", json!({"job":job["job"]}));
        t.call("job.run", job.clone());
        t.reply(cid, "新規 使用量の確認");
        let first = list()["runs"][0].clone();
        assert_eq!(first["status"], "completed");
        assert!(first["dispatchedAt"].is_number());
        let usage = &first["usage"];
        assert_eq!(usage["provider"], agent);
        assert_eq!(usage["status"], "known", "{first}");
        assert_eq!(usage["totalTokens"], total);
        assert_eq!(usage["hasUnpricedModels"], true);
        assert!(usage["estimatedCostUsd"].is_null());
        t.call("job.run", job.clone());
        t.reply(cid, "再開 使用量の確認");
        let both = list();
        assert_eq!(&both["runs"][1]["usage"], usage);
        assert_eq!(
            both["runs"][0]["usage"]["unavailableReason"], "no_matching_session",
            "{both}"
        );
        let all = t.call("automation.list", json!({}));
        let summary = &find(
            &all["items"],
            "automationId",
            &job["job"].to_string().into(),
        )["usageSummary"];
        assert_eq!(summary["knownRuns"], 1);
        assert_eq!(summary["unavailableRuns"], 1);
        assert_eq!(summary["lastRunStatus"], "completed");
        assert_eq!(summary["totalTokens"], total);
        t.call("stop", json!({"chat":cid}));
    }
}

fn rerun_keeps_occurrence_and_cancellation_is_local(t: &Lab) {
    let cid = t.bot("再実行試験");
    let mut spec = json!({"chat":cid,"title":"確認","prompt":"初版","days":"daily","at":"03:00"});
    let job = t.call("job.add", spec.clone());
    t.call("job.run", job.clone());
    let (s, _) = t.reply(&cid, "新規 初版");
    let original = &s["executions"][0];
    spec["prompt"] = json!("端末終了の検証");
    t.call("job.edit", merge(spec.clone(), job.clone()));
    t.call("job.run", job.clone());
    let active = t.chat(&cid)["executions"][0].take();
    t.call(
        "job.cancel",
        merge(job.clone(), json!({"execution":active["id"]})),
    );
    spec["prompt"] = json!("更新後の依頼");
    t.call("job.edit", merge(spec, job.clone()));
    let replay=t.call(
        "automation.rerun",
        json!({"automationId":job["job"].to_string(),"runId":original["id"].to_string(),"expectedOwner":{"selector":{"kind":"self"}}}),
    );
    assert_eq!(replay["run"]["scheduledFor"], original["created"]);
    let (s, _) = t.reply(&cid, "再開 更新後の依頼");
    assert_eq!(deliveries(&s, "executions"), ["sent", "canceled", "sent"]);
}

fn claude_automation_background(t: &Lab) {
    let run = |prompt: &str| {
        let bot=t.create_bot(json!({"takingOver":true,"name":prompt,"agent":"claude"}));
        let cid=bot["chat"].clone();
        let job=t.call("automation.create",json!({"chat":cid,"title":"背景","prompt":prompt,"days":"daily","at":"03:00",
            "bot":{"botId":bot["bot"],"runsIn":"chat","resultsTo":"chat"}}));
        t.call("automation.runNow",json!({"id":job["job"].to_string()}));
        cid
    };
    let cid=run("自動化の背景完了待ち");
    until(|| t.home.join("foreground-ended").is_file().then_some(()));
    thread::sleep(std::time::Duration::from_millis(200));
    let data=t.chat(&cid);
    assert!(rows(&data["messages"]).iter().any(|m|m["role"]=="automation" && m["delivery"]=="running"));
    assert!(!rows(&data["messages"]).iter().any(|m|m["role"]=="agent"));
    std::fs::write(t.home.join("release-child"),b"").unwrap();
    // "Started" and the steps between stay readable. Only the last answer is the result.
    let (done,_)=t.reply(&cid,"今回の自動化だけの返答");
    let said=|v:&V,role:&str|rows(&v["messages"]).iter().filter(|m|m["role"]==role).map(|m|text(&m["body"]).to_owned()).collect::<Vec<_>>();
    assert_eq!(said(&done,"agent"),["今回の自動化だけの返答"]);
    assert_eq!(said(&done,"progress"),["始めました","一つ目、終わり"]);
    t.send(&cid,"本人の次の入力");
    let (next,_)=t.reply(&cid,"本人の次の入力");
    assert_eq!(said(&next,"agent").len(),2);
    let failed=run("自動化の背景切断");
    t.wait_for(&failed,"executions",|e|e["chat"]==failed && e["delivery"]=="failed");
    assert!(!rows(&t.chat(&failed)["messages"]).iter().any(|m|m["role"]=="agent"));
}

// The late answer must reach the conversation by itself, and the next question
// must never be answered with it.
fn claude_late_reply_keeps_its_question(t: &Lab) {
    let bot=t.create_bot(json!({"takingOver":true,"name":"裏の担当","agent":"claude"}));
    let cid=bot["chat"].clone();
    let prompt="裏の担当に頼む 手渡し";
    t.send(&cid,prompt);
    t.reply(&cid,"頼みました");
    std::fs::write(t.home.join("release-helper"),b"").unwrap();
    until(|| t.home.join("late-sent").is_file().then_some(()));
    thread::sleep(std::time::Duration::from_millis(600));
    t.send(&cid,"次の質問");
    until(|| {
        let data=t.chat(&cid);
        let asked=rows(&data["messages"]).iter().find(|m|m["role"]=="owner" && m["body"]=="次の質問")?.clone();
        (asked["delivery"]=="sent").then_some(())
    });
    let data=t.chat(&cid);
    let messages=rows(&data["messages"]);
    let asked=messages.iter().find(|m|m["role"]=="owner" && m["body"]=="次の質問").unwrap();
    let answers=messages.iter().filter(|m|m["role"]=="agent").map(|m|(text(&m["body"]),m["reply_to"]==asked["id"])).collect::<Vec<_>>();
    eprintln!("{answers:?}");
    assert!(answers.iter().filter(|a|a.1).all(|a|a.0.contains("次の質問")),"{answers:?}");
    assert_eq!(answers.iter().filter(|a|a.0=="結果は 3 件" && !a.1).count(),1,"{answers:?}");
}

fn claude_late_reply_endings(t: &Lab) {
    for kind in ["通知だけ", "許可", "失敗", "割込", "止めた子"] {
        for name in ["late-open", "late-sent"] {
            let _ = std::fs::remove_file(t.home.join(name));
        }
        let bot = t.create_bot(json!({"takingOver":true,"name":format!("裏の担当 {kind}"),"agent":"claude","follow":"queue"}));
        let id = &bot["chat"];
        t.send(id, &format!("裏の担当に頼む {kind}"));
        let (_, before) = t.reply(id, "頼みました");
        std::fs::write(t.home.join("release-helper"), b"").unwrap();
        match kind {
            "許可" => {
                let asked = t.wait_for(id, "approvals", |a| a["chat"] == *id);
                assert!(text(&asked["description"]).contains("touch done.flag"), "{asked}");
                t.call("approval.answer", json!({"id":asked["id"],"allow":true}));
                t.reply(id, "結果は 3 件");
            }
            "失敗" => {
                let failed = t.wait_for(id, "messages", |m| m["role"] == "woken" && m["delivery"] == "failed");
                assert!(text(&failed["error"]).contains("裏の返答に失敗しました"), "{failed}");
                // Nobody sent this turn, so there is nothing to send again.
                t.reject("message.retry", json!({"id":failed["id"],"chat":id}));
            }
            "割込" => {
                until(|| t.home.join("late-open").is_file().then_some(()));
                let view = until(|| {
                    let v = t.chat(id);
                    (v["queue"]["interruptible"] == true).then_some(v)
                });
                let q = &view["queue"];
                let c = find(&view["chats"], "id", id);
                let b = find(&view["bots"], "id", &bot["bot"]);
                let stopped = t.call("chat.queue", json!({"action":"interrupt","operationId":"裏の応答を止める","chat":id,"botId":b["id"],
                    "expectedEnvironment":view["environmentId"],"expectedRoot":view["root"],
                    "expectedChat":{"session":c["session"],"launch":c["launch"],"agent":c["agent"],"cwd":c["cwd"],
                        "botRevision":b["revision"],"effectivePermission":b["permission"]},
                    "turn":q["turn"],"generation":q["generation"],"liveTurnId":q["liveTurnId"]}));
                assert_eq!(stopped["status"], "pending", "{stopped}");
                // Recorded like any turn that a person stopped.
                let ended = t.wait_for(id, "messages", |m| m["role"] == "woken" && m["delivery"] == "failed");
                assert_eq!(ended["manual_stop"], 1, "{ended}");
            }
            _ => {
                t.reply(id, "結果は 3 件");
            }
        }
        t.send(id, "次の質問");
        let (data, after) = t.reply(id, "次の質問");
        let messages = rows(&data["messages"]);
        let asked = messages.iter().find(|m| m["role"] == "owner" && m["body"] == "次の質問").unwrap();
        for m in messages.iter().filter(|m| m["role"] == "agent" && m["reply_to"] == asked["id"]) {
            assert!(text(&m["body"]).contains("次の質問"), "{kind}: {m}");
        }
        // Stopped words stay readable, but never as an answer.
        let result: Vec<_> = messages.iter().filter(|m| m["body"] == "結果は 3 件").map(|m| text(&m["role"])).collect();
        let expected = match kind { "失敗" => vec![], "割込" => vec!["progress"], _ => vec!["agent"] };
        assert_eq!(result, expected, "{kind}: {messages:?}");
        // A failed or stopped answer must not end the other background work.
        assert_eq!(after["pid"], before["pid"], "{kind}");
    }
}

// A minute without input must not end a process that still owes an answer.
fn claude_late_reply_outlives_idle(t: &Lab) {
    let bot = t.create_bot(json!({"takingOver":true,"name":"長い裏の仕事","agent":"claude","idle":1}));
    let id = &bot["chat"];
    assert_eq!(t.db().query_row("SELECT idle FROM bots WHERE id=?", [text(&bot["bot"])], |r| r.get::<_, i64>(0)).unwrap(), 1);
    t.send(id, "裏の担当に頼む 通知だけ");
    let (_, before) = t.reply(id, "頼みました");
    assert!(before["pid"].is_number());
    for _ in 0..16 {
        thread::sleep(std::time::Duration::from_secs(4));
        assert_eq!(find(&t.chat(id)["chats"], "id", id)["pid"], before["pid"]);
    }
    std::fs::write(t.home.join("release-helper"), b"").unwrap();
    let (_, after) = t.reply(id, "結果は 3 件");
    assert_eq!(after["pid"], before["pid"]);
}

fn claude_worker_waits_for_late_reply(t: &Lab) {
    let c = t.parent("裏の仕事を持つ担当");
    let w = t.call(
        "orchestration.workerStart",
        json!({"from":c,"spec":"裏の担当に頼む 通知だけ","worktree":"current","agent":"claude"}),
    );
    t.reply(&w["chat"], "頼みました");
    let stopped = || rows(&t.chat(&c)["messages"]).iter()
        .filter(|m| m["source"] == w["chat"] && m["purpose"] == "worker_stopped").cloned().collect::<Vec<_>>();
    thread::sleep(std::time::Duration::from_millis(3_000));
    assert_eq!(stopped(), Vec::<V>::new());
    std::fs::write(t.home.join("release-helper"), b"").unwrap();
    t.reply(&w["chat"], "結果は 3 件");
    let notice = t.wait_for(&c, "messages", |m| m["source"] == w["chat"] && m["purpose"] == "worker_stopped");
    assert!(text(&notice["body"]).contains("結果は 3 件"), "{notice}");
    assert_eq!(stopped().len(), 1);
}

// The parent must hear from the worker even when a late answer was recorded
// after the instruction that the worker then left without a report.
fn claude_worker_overlapping_late_reply(t: &Lab) {
    let c = t.parent("返事が重なる担当");
    let w = t.call(
        "orchestration.workerStart",
        json!({"from":c,"spec":"裏の担当に頼む 重なる","worktree":"current","agent":"claude"}),
    );
    t.reply(&w["chat"], "頼みました");
    std::fs::write(t.home.join("release-helper"), b"").unwrap();
    until(|| (!t.home.join("release-helper").exists()).then_some(()));
    t.send(&w["chat"], "次の指示");
    let (data, _) = t.reply(&w["chat"], "重なった質問への答え");
    let messages = rows(&data["messages"]);
    let asked = messages.iter().find(|m| m["role"] == "owner" && m["body"] == "次の指示").unwrap();
    let answers = messages.iter().filter(|m| m["role"] == "agent" && m["reply_to"] == asked["id"]).map(|m| text(&m["body"])).collect::<Vec<_>>();
    assert_eq!(answers, ["重なった質問への答え"]);
    assert_eq!(messages.iter().filter(|m| m["role"] == "agent" && m["body"] == "結果は 3 件").count(), 1);
    let notice = t.wait_for(&c, "messages", |m| m["source"] == w["chat"] && m["purpose"] == "worker_stopped");
    assert!(text(&notice["body"]).contains("重なった質問への答え"), "{notice}");
}

// Orca stops the agent when its conversation is rewound.
fn claude_rewind_discards_late_reply(t: &Lab) {
    let bot = t.create_bot(json!({"takingOver":true,"name":"巻き戻す担当","agent":"claude"}));
    let id = &bot["chat"];
    t.send(id, "裏の担当に頼む 通知だけ");
    let (data, before) = t.reply(id, "頼みました");
    assert!(before["pid"].is_number());
    let messages = rows(&data["messages"]);
    let asked = messages.iter().find(|m| m["role"] == "owner" && m["body"] == "裏の担当に頼む 通知だけ").unwrap();
    let last = messages.iter().map(|m| m["id"].as_i64().unwrap()).max();
    t.call("chat.rewind", json!({"chat":id,"id":asked["id"],"last":last}));
    until(|| find(&t.chat(id)["chats"], "id", id)["pid"].is_null().then_some(()));
    std::fs::write(t.home.join("release-helper"), b"").unwrap();
    thread::sleep(std::time::Duration::from_millis(1_500));
    let (data, after) = { t.send(id, "新しい質問"); t.reply(id, "新しい質問") };
    assert_ne!(after["pid"], before["pid"]);
    assert!(!rows(&data["messages"]).iter().any(|m| m["body"] == "結果は 3 件" || m["role"] == "woken"), "{data}");
}

// Stop during a late answer also takes back the question that was waiting.
fn claude_interrupt_withdraws_waiting_input(t: &Lab) {
    for (kind, kept) in [("重なる中断", 0), ("重なる先着", 1), ("重なる二度", 1), ("重なる旧版", 0), ("重なる旧版先着", 1)] {
    let bot = t.create_bot(json!({"takingOver":true,"name":format!("{kind}を止める"),"agent":"claude","follow":"queue"}));
    let id = &bot["chat"];
    t.send(id, &format!("裏の担当に頼む {kind}"));
    let (_, before) = t.reply(id, "頼みました");
    std::fs::write(t.home.join("release-helper"), b"").unwrap();
    until(|| (!t.home.join("release-helper").exists()).then_some(()));
    t.send(id, "止める質問");
    let view = until(|| {
        let v = t.chat(id);
        (v["queue"]["interruptible"] == true).then_some(v)
    });
    let q = &view["queue"];
    t.call("chat.queue", merge(queue_origin(&view, &bot), json!({"action":"interrupt","operationId":kind,
        "turn":q["turn"],"generation":q["generation"],"liveTurnId":q["liveTurnId"]})));
    let ended = t.wait_for(id, "messages", |m| m["body"] == "止める質問" && m["delivery"] == "failed");
    assert_eq!(ended["manual_stop"], 1, "{ended}");
    t.send(id, "次の質問");
    let (data, after) = t.reply(id, "次の質問");
    assert!(!rows(&data["messages"]).iter().any(|m| m["role"] == "agent" && m["reply_to"] == ended["id"]), "{data}");
    let said = |role: &str| rows(&data["messages"]).iter().filter(|m| m["role"] == role && m["body"] == "結果は 3 件").count();
    assert_eq!((said("agent"), said("progress")), (kept, 1 - kept), "{kind}");
    // The words of the stopped late answer are not about the withdrawn question.
    assert!(!rows(&data["messages"]).iter().any(|m| m["reply_to"] == ended["id"] && m["body"] != "止めた質問への答え"), "{kind}: {data}");
    assert!(!rows(&data["messages"]).iter().any(|m| m["role"] == "agent" && m["body"] == "止めた質問への答え"
        || m["role"] == "woken" && m["delivery"] == "failed"), "{kind}: {data}");
    assert_eq!(after["pid"], before["pid"], "{kind}");
    }
}

// A late answer that fails before it is read must not fail again and again.
fn claude_late_reply_that_cannot_start(t: &Lab) {
    let bot = t.create_bot(json!({"takingOver":true,"name":"始められない続き","agent":"claude","follow":"queue"}));
    let id = &bot["chat"];
    t.send(id, "裏の担当に頼む 通知だけ");
    t.reply(id, "頼みました");
    // Settings that only the next turn finds out to be unreadable.
    t.db().execute("UPDATE bots SET tools='[]' WHERE id=?", [text(&bot["bot"])]).unwrap();
    std::fs::write(t.home.join("release-helper"), b"").unwrap();
    let count = || t.db().query_row("SELECT count(*) FROM messages WHERE role='woken' AND delivery='failed'", [], |r| r.get::<_, i64>(0)).unwrap();
    until(|| (count() > 0).then_some(()));
    thread::sleep(std::time::Duration::from_secs(1));
    let failed = count();
    assert_eq!(failed, 1);
}

// The next message first changes the mode of a process whose child speaks.
fn claude_background_allows_mode_change(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"裏の仕事と計画","agent":"claude","permission":"ask"}));
    let chat = &bot["chat"];
    t.send(chat, "裏の担当に頼む 計画");
    let (_, before) = t.reply(chat, "頼みました");
    t.call("chat.sendChecked", merge(queue_origin(&t.chat(chat), &bot),
        json!({"nonce":"plan-late","body":"/plan 変更後の質問","stagedTarget":null,"delivery":"queue-if-active"})));
    let (_, after) = t.reply(chat, "変更後の質問");
    assert_eq!(after["pid"], before["pid"]);
}

fn claude_group_handback_reply(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"担当","agent":"claude"}))["bot"].take();
    let room = t.call("room.create", json!({"name":"報告","members":[bot]}))["room"].take();
    let first = t.call("room.post", json!({"room":room,"members":[bot],"body":"裏の担当に頼む 手渡し"}));
    let chat=&first["turns"][0]["sessionId"];
    t.reply(chat,"頼みました");
    std::fs::write(t.home.join("release-helper"),b"").unwrap();
    t.reply(chat,"結果は 3 件");
    // The empty result that closed the hand-back must not end the next turn's record.
    let posts=|| rows(&t.chat(chat)["messages"]).iter().filter(|m|m["role"]=="agent" && m["body"]=="結果は 3 件").count();
    assert_eq!(posts(),1);
    until(|| t.home.join("late-sent").is_file().then_some(()));
    t.call("room.post", json!({"room":room,"members":[bot],"body":"もう一度、裏の担当に頼む 手渡し"}));
    until(|| (rows(&t.chat(chat)["messages"]).iter().filter(|m|m["role"]=="agent" && m["body"]=="頼みました").count()==2).then_some(()));
    std::fs::write(t.home.join("release-helper"),b"").unwrap();
    until(|| (posts()==2).then_some(()));
}

// The process ended with its work unfinished. The seat must still go to rest.
fn claude_group_ended_process_rests(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"担当","agent":"claude","idle":1}))["bot"].take();
    let room = t.call("room.create", json!({"name":"終了","members":[bot]}))["room"].take();
    let first = t.call("room.post", json!({"room":room,"members":[bot],"body":"裏の担当に頼む 落ちる"}));
    let chat=&first["turns"][0]["sessionId"];
    let (_, before)=t.reply(chat,"頼みました");
    assert!(before["pid"].is_number());
    std::fs::write(t.home.join("release-helper"),b"").unwrap();
    let begin=std::time::Instant::now();
    while find(&t.chat(chat)["chats"],"id",chat)["pid"].is_number() {
        assert!(begin.elapsed().as_secs()<80,"the seat kept an ended process");
        thread::sleep(std::time::Duration::from_secs(3));
    }
}

fn owner_kickoff_and_failed_automation(t: &Lab) {
    let b = t.create_bot(json!({"name":"紹介の再送","greet":true,"agent":"codex"}));
    t.wait_for(&b["chat"], "messages", |m| {
        m["delivery"] == "failed" && text(&m["error"]).contains("試験用の失敗")
    });
    t.call("bots.kickoff.retry", json!({"botId":b["bot"]}));
    t.reply(&b["chat"], "最初の質問で終わる");
    let cid =
        t.create_bot(json!({"takingOver":true,"name":"自動の再送","agent":"codex"}))["chat"].take();
    let job = t.call(
        "automation.create",
        json!({"chat":cid,"title":"初回のみ失敗","prompt":"一度失敗","days":"daily","at":"03:00"}),
    );
    t.call("automation.runNow", json!({"id":job["job"].to_string()}));
    let failed = t.wait_for(&cid, "executions", |e| {
        e["chat"] == cid && e["delivery"] == "failed"
    });
    let bot = t.chat(&cid)["chats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == cid)
        .unwrap()["bot"]
        .clone();
    assert_eq!(failed["runCard"]["notStarted"], 0);
    t.reject(
        "bots.sendRunAgain",
        json!({"sessionId":cid,"runId":failed["id"].to_string(),"botId":bot}),
    );
    let prompt = "起動時に一度だけ拒否";
    let second = t.call(
        "automation.create",
        json!({"chat":cid,"title":"起動の拒否","prompt":prompt,"days":"daily","at":"04:00",
            "bot":{"botId":bot,"runsIn":"chat","resultsTo":"chat"}}),
    );
    t.call("automation.runNow", json!({"job":second["job"]}));
    let card = t.wait_for(&cid, "executions", |e| {
        e["job"] == second["job"] && e["delivery"] == "failed"
    });
    assert_eq!(card["runCard"]["notStarted"], 1);
    assert_eq!(card["runCard"]["bot"],bot);
    t.reject("bots.sendRunAgain", json!({"sessionId":cid,"runId":card["id"].to_string()}));
    let send = json!({"sessionId":cid,"runId":card["id"].to_string(),"botId":bot});
    assert_eq!(t.call("bots.sendRunAgain", send.clone())["sessionId"], cid);
    t.reject("bots.sendRunAgain", send);
    let (s, _) = t.reply(&cid, prompt);
    assert_eq!(deliveries(&s, "executions"), ["sent", "failed"]);
}

fn owner_suggestion_to_task_and_tidy(t: &Lab) {
    let b = t.create_bot(json!({"takingOver":true,"name":"提案と整理","memory":"整理する前"}));
    let cid = &b["chat"];
    let args = json!({"botId":b["bot"]});
    t.call("bots.lookAround.lookNow", args.clone());
    let proposal = t.wait_for(cid, "suggestions", |s| {
        s["bot"] == b["bot"] && s["kind"] == "look"
    });
    let draft = t.call(
        "bots.suggestions.start",
        json!({"botId":b["bot"],"suggestionId":proposal["id"].to_string(),"send":true}),
    );
    assert_eq!(draft, json!({"ask":"整理済み"}));
    let s = t.chat(cid);
    assert!(
        !rows(&s["messages"])
            .iter()
            .any(|m| m["role"] == "owner" && m["body"] == draft["ask"])
    );
    t.send(cid, text(&draft["ask"]));
    t.reply(cid, "整理済み");
    t.call("bots.tidyUp.now", args.clone());
    let note = t.wait_for(cid, "suggestions", |s| {
        s["bot"] == b["bot"] && s["kind"] == "tidy"
    });
    assert_eq!(note["body"], "整理済み");
    let result = t.call("suggestion.accept", json!({"id":note["id"]}));
    t.call(
        "bots.tidyUp.undo",
        merge(args, json!({"rowId":result["revision"].to_string()})),
    );
    assert_eq!(t.profile(&b["bot"])["memory"], "整理する前");
}

fn owner_session_dispatch_and_gate(t: &Lab) {
    let b = t.create_bot(json!({"takingOver":true,"name":"計画の担当"}));
    let other = t.call("bots.session.start", json!({"botId":b["bot"]}))["chat"].take();
    assert_ne!(other, b["chat"]);
    let c = t.call(
        "bots.session.start",
        json!({"bot":b["bot"],"title":"会議","body":"新しい相談"}),
    )["chat"]
        .take();
    t.reply(&c, "新しい相談");
    let job = t.call("bots.items.add", json!({"chat":c,"title":"一つ目の依頼"}));
    t.call(
        "orchestration.dispatch",
        json!({"task":job["itemId"].to_string(),"from":b["chat"],"to":c,"inject":true}),
    );
    t.reply(&c, "一つ目の依頼");
    let run = t.call(
        "orchestration.runCreate",
        json!({"chat":c,"title":"順番の確認"}),
    )["run"]["localId"]
        .take();
    t.call(
        "orchestration.taskCreate",
        json!({"run":run,"chat":c,"title":"承認されて開始"}),
    );
    let g = t.call(
        "orchestration.gateCreate",
        json!({"run":run,"body":"進めるか"}),
    );
    t.call("orchestration.coordinatorStart", json!({"run":run}));
    assert_eq!(
        t.call("orchestration.runShow", json!({"run":run}))["dispatches"],
        json!([])
    );
    t.call(
        "orchestration.gateResolve",
        json!({"gate":g["gateId"],"answer":"了承"}),
    );
    t.reply(&c, "承認されて開始");
}

fn scheduler_state(t: &Lab, id: &V) -> String {
    t.db().query_row("SELECT status FROM coordinator_runs WHERE id=? AND (status='running')=(completed_at IS NULL)", [text(id)], |row|row.get(0)).unwrap()
}
fn spec_run(t: &Lab) {
    let b = t.create_bot(json!({"takingOver":true,"name":"計画作成"}));
    t.reject("orchestration.coordinatorStop", json!({}));
    let run = t.call(
        "orchestration.runCreate",
        json!({"from":b["chat"],"objective":"帳票の確認"}),
    )["run"]["localId"]
        .take();
    let input = json!({"from":b["chat"],"spec":"開始","maxConcurrent":1,"pollIntervalMs":100});
    t.reject("orchestration.run", input.clone());
    t.reject("orchestration.runStop", json!({}));
    let scheduled: i64 = t
        .db()
        .query_row("SELECT count(*) FROM coordinator_runs", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(scheduled, 0);
    let empty = t.call("orchestration.coordinatorStart", input.clone());
    assert_eq!(empty["status"], "running");
    assert_eq!(scheduler_state(t, &empty["runId"]), "failed");
    t.reject("orchestration.coordinatorStop", json!({}));
    let task = t.call(
        "orchestration.taskCreate",
        json!({"callerTerminalHandle":b["chat"],"spec":"帳票の確認"}),
    )["item"]
        .take();
    let next = t.call(
        "orchestration.taskCreate",
        json!({"callerTerminalHandle":b["chat"],"spec":"後続の確認","deps":[task]}),
    )["item"]
        .take();
    t.call(
        "orchestration.gateCreate",
        json!({"run":run,"task":next,"body":"次へ進むか"}),
    );
    let r = t.call("orchestration.coordinatorStart", input.clone());
    assert_ne!(r["runId"], run.to_string());
    assert_ne!(r["runId"], empty["runId"]);
    assert_eq!(r["run"], run);
    assert_eq!(scheduler_state(t, &r["runId"]), "running");
    t.reject("orchestration.coordinatorStart", input);
    t.reply(&b["chat"], "帳票の確認");
    t.reject("orchestration.runStop", json!({}));
    let stopped = t.call("orchestration.coordinatorStop", json!({}));
    assert_eq!(stopped["runId"], r["runId"]);
    assert_eq!(scheduler_state(t, &r["runId"]), "failed");
    t.reject("orchestration.coordinatorStop", json!({}));
    let report = t.call("orchestration.runShow", json!({"id":r["run"].to_string()}));
    assert_eq!(report["run"]["state"], "paused");
    assert_eq!(report["run"]["status"], "failed");
    assert_eq!(find(&report["tasks"], "id", &task)["id"], task);
    assert_eq!(find(&report["tasks"], "id", &next)["status"], "blocked");
    assert_eq!(rows(&report["dispatches"]).len(), 1);
    assert_ne!(report["dispatches"][0]["worker"], b["chat"]);
    t.call("run.resume", json!({"run":run}));
    let next = t.call("orchestration.coordinatorStop", json!({}));
    assert_ne!(next["runId"], r["runId"]);
    assert_eq!(scheduler_state(t, &next["runId"]), "failed");
    assert_eq!(scheduler_state(t, &r["runId"]), "failed");
}
fn plan(t: &Lab) -> (V, V) {
    let c =
        t.create_bot(json!({"takingOver":true,"name":"検査係","project":t.repo}))["chat"].take();
    let run = t.call(
        "orchestration.runCreate",
        json!({"from":c,"objective":"依頼を分ける"}),
    )["run"]["localId"]
        .take();
    (c, run)
}
#[track_caller]
fn wait_plan(t: &Lab, run: &V) -> V {
    until(|| {
        let v = t.call("orchestration.runShow", json!({"run":run}));
        if v["run"]["status"] == "failed" {
            panic!("{v}");
        }
        (v["run"]["status"] == "completed").then_some(v)
    })
}
fn parallel_plan(t: &Lab) {
    let (c, run) = plan(t);
    let [x, y] = ["先行甲", "先行乙"].map(|title| {
        t.call("orchestration.taskCreate", json!({"run":run,"spec":title}))["item"].take()
    });
    let z = t.call(
        "orchestration.taskCreate",
        json!({"run":run,"spec":"集計","deps":[x,y]}),
    )["item"]
        .take();
    let receipt = t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"開始","worktree":t.repo,"maxConcurrent":2,"pollIntervalMs":60}),
    );
    let report = wait_plan(t, &run);
    assert_eq!(scheduler_state(t, &receipt["runId"]), "completed");
    let ds = rows(&report["dispatches"]);
    assert_eq!(ds.len(), 3);
    assert!(ds[1]["created"].as_i64().unwrap() < ds[0]["ended"].as_i64().unwrap());
    for d in &ds[..2] {
        assert_eq!(d["worktree"], json!(t.repo));
        assert_ne!(d["worker"], c);
        assert!(num(&d["ended"]) <= num(&ds[2]["created"]));
        assert!(text(&ds[2]["brief"]).contains(text(&d["summary"])));
    }
    assert_ne!(ds[0]["worker"], ds[1]["worker"]);
    assert_eq!(ds[2]["item"], z);
    assert!(
        rows(&report["tasks"])
            .iter()
            .all(|r| r["status"] == "completed")
    );
    t.reject("orchestration.coordinatorStop", json!({}));
}
fn two_plans(t: &Lab) -> (V, V, V) {
    let (c, first) = plan(t);
    let second = t.call(
        "orchestration.runCreate",
        json!({"from":c,"objective":"別の計画"}),
    )["run"]["localId"]
        .take();
    for (run, spec) in [(&first, "先行甲"), (&second, "先行乙")] {
        t.call("orchestration.taskCreate", json!({"run":run,"spec":spec}));
    }
    (c, first, second)
}

fn shared_coordinator(t: &Lab) {
    let (c, first, second) = two_plans(t);
    let start = t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"まとめて処理","maxConcurrent":1,"pollIntervalMs":60}),
    );
    let first = wait_plan(t, &first);
    let second = wait_plan(t, &second);
    assert_eq!(scheduler_state(t, &start["runId"]), "completed");
    for plan in [&first, &second] {
        assert_eq!(rows(&plan["dispatches"]).len(), 1);
        assert_eq!(plan["tasks"][0]["status"], "completed");
    }
    assert!(num(&first["dispatches"][0]["ended"]) <= num(&second["dispatches"][0]["created"]));
    t.reject("orchestration.coordinatorStop", json!({}));
}

fn scoped_coordinator(t: &Lab) {
    let (c, first, second) = two_plans(t);
    let start =
        |id: &V| json!({"from":c,"expectedRun":id,"spec":"選択した計画","pollIntervalMs":60});
    t.reject("orchestration.coordinatorStart", start(&first));
    let scheduled = t.call("orchestration.coordinatorStart", start(&second));
    assert_eq!(scheduled["run"], second);
    wait_plan(t, &second);
    assert_eq!(scheduler_state(t, &scheduled["runId"]), "completed");
    let other = t.call("orchestration.runShow", json!({"run":first}));
    assert_eq!(other["run"]["state"], "draft");
    assert_eq!(other["dispatches"], json!([]));
}
fn joining_coordinator(t: &Lab) {
    let (c, first) = plan(t);
    t.call(
        "orchestration.taskCreate",
        json!({"run":first,"spec":"先行乙"}),
    );
    t.call(
        "orchestration.gateCreate",
        json!({"run":first,"body":"保留"}),
    );
    let start = t.call(
        "orchestration.coordinatorStart",
        json!({"spec":"追加を待つ","pollIntervalMs":60}),
    );
    let other = t.call(
        "orchestration.runCreate",
        json!({"from":c,"objective":"追加した計画"}),
    )["run"]["localId"]
        .take();
    t.call(
        "orchestration.gateCreate",
        json!({"run":other,"body":"条件を確認"}),
    );
    t.call(
        "orchestration.taskCreate",
        json!({"run":other,"spec":"追加の仕事"}),
    );
    let show = |id: &V| t.call("orchestration.runShow", json!({"run":id}));
    for id in [&first, &other] {
        assert_eq!(show(id)["run"]["status"], "running");
    }
    let stopped = t.call("orchestration.coordinatorStop", json!({}));
    assert_eq!(start["runId"], stopped["runId"]);
    assert_eq!(scheduler_state(t, &start["runId"]), "failed");
    for id in [&first, &other] {
        let report = show(id);
        assert_eq!(report["run"]["state"], "paused");
        assert_eq!(report["dispatches"], json!([]));
    }
}
fn idle_plan_terminals(t: &Lab) {
    let a = t.create_bot(json!({"name":"割り振り","takingOver":true}));
    let c = &a["chat"];
    let workers = ["空き端末1", "空き端末2"].map(|title| {
        t.call(
            "bots.session.start",
            json!({"botId":a["bot"],"title":title}),
        )["sessionId"]
            .take()
    });
    // A new session rests until explicitly activated. Start an idle terminal
    // without sending any input that would make it ineligible for reuse.
    for id in &workers {
        t.call("wake", json!({"chat":id}));
    }
    let snap = t.snapshot();
    let originals = workers.each_ref().map(|id| {
        let row = find(&snap["chats"], "id", id);
        assert_eq!(t.terminal(row)["state"], "live");
        row["address"].clone()
    });
    let run = t.call(
        "orchestration.runCreate",
        json!({"from":c,"objective":"空き端末を使う"}),
    )["run"]["localId"]
        .take();
    for spec in ["先行甲", "先行乙", "次の仕事"] {
        t.call("orchestration.taskCreate", json!({"run":run,"spec":spec}));
    }
    t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"開始","maxConcurrent":2,"pollIntervalMs":100}),
    );
    let report = wait_plan(t, &run);
    let ds = rows(&report["dispatches"]);
    assert_eq!(ds.len(), 3);
    for (id, address) in workers.iter().zip(originals) {
        assert!(ds[..2].iter().any(|d| d["worker"] == *id));
        assert_eq!(find(&t.snapshot()["chats"], "id", id)["address"], address);
    }
    assert!(!workers.contains(&ds[2]["worker"]));
    assert!(num(&ds[0]["ended"]).min(num(&ds[1]["ended"])) <= num(&ds[2]["created"]));
}
fn plan_process_exit(t: &Lab) {
    let (c, run) = plan(t);
    let task = t.call(
        "orchestration.taskCreate",
        json!({"run":run,"spec":"端末終了の検証"}),
    )["item"]
        .take();
    t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"開始","pollIntervalMs":100}),
    );
    let mut ids = vec![];
    for attempt in 1..=3 {
        let worker = t.wait_for(&c, "chats", |x| {
            x["kind"] == "worker"
                && x["running"] == 1
                && x["address"].is_string()
                && !ids.contains(&x["id"])
        });
        ids.push(worker["id"].clone());
        t.run("hc", &["kill", text(&worker["address"])]);
        until(|| (t.terminal(&worker)["state"] == "finished").then_some(()));
        // The coordinator must detect the exit even without a UI reconnect
        // or a recovery request from the test.
        until(|| {
            t.db()
                .query_row(
                    "SELECT state='failed' FROM dispatches WHERE worker=?",
                    [text(&worker["id"])],
                    |r| r.get::<_, bool>(0),
                )
                .unwrap()
                .then_some(())
        });
        let show = t.call("orchestration.workerShow", json!({"worker":worker["id"]}));
        assert_eq!(show["dispatch"]["failureCount"], attempt, "{show}");
        assert_eq!(show["dispatch"]["terminationReason"], "signaled", "{show}");
        assert_eq!(
            show["dispatch"]["status"],
            if attempt == 3 {
                "circuit_broken"
            } else {
                "failed"
            }
        );
    }
    let report = until(|| {
        let v = t.call("orchestration.runShow", json!({"run":run}));
        (v["tasks"][0]["status"] == "failed").then_some(v)
    });
    let ds = rows(&report["dispatches"]);
    assert_eq!(ds.len(), 3);
    t.reject(
        "orchestration.workerStart",
        json!({"from":c,"task":task.to_string(),"retryOf":ds[2]["id"].to_string()}),
    );
}
fn worker_operator_close(t: &Lab) {
    let (c, run) = plan(t);
    t.call(
        "orchestration.taskCreate",
        json!({"run":run,"spec":"端末終了の検証"}),
    );
    t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"開始","pollIntervalMs":100}),
    );
    let w = t.wait_for(&c, "chats", |w| {
        w["kind"] == "worker" && w["running"] == 1 && w["address"].is_string()
    });
    let id = &w["id"];
    t.call("chat.close", json!({"chat":id}));
    let show = t.call("orchestration.workerShow", json!({"worker":id}));
    assert_eq!(
        show["dispatch"]["terminationReason"], "operator_close",
        "{show}"
    );
    assert_eq!(show["dispatch"]["failureCount"], 1);
    t.wait_for(&c, "messages", |m| {
        m["role"] == "failure"
            && m["source"] == *id
            && text(&m["body"]).contains("利用者から再開の依頼")
    });
    let plan = until(|| {
        let v = t.call("orchestration.runShow", json!({"run":run}));
        (v["tasks"][0]["status"] == "ready"
            && t.db()
                .query_row(
                    "SELECT state='paused' FROM runs WHERE id=?",
                    [num(&run)],
                    |r| r.get::<_, bool>(0),
                )
                .unwrap())
        .then_some(v)
    });
    assert_eq!(rows(&plan["dispatches"]).len(), 1);
    let dock = t.call(
        "orchestration.workerDockRead",
        json!({"party":format!("orca_session_id:{}",text(&c)),"seed":true}),
    );
    assert!(rows(&dock["identities"]).is_empty(), "{dock}");
    // The collapsed panel reads the snapshot. The expanded one subscribes
    // with all=true so that it can also show acknowledged reports.
    let snap = t.snapshot();
    let history = t.call("orchestration.workerDockRead", json!({"chat":c,"all":true}));
    for data in [snap, history] {
        assert_eq!(
            find(&data["dispatches"], "worker", id)["exit_reason"],
            "operator_close"
        );
    }
    t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"所有者が再開","pollIntervalMs":100}),
    );
    let next = t.wait_for(&c, "chats", |r| {
        r["kind"] == "worker" && r["running"] == 1 && r["id"] != *id
    });
    t.call("orchestration.workerStop", json!({"worker":next["id"]}));
    assert_eq!(
        t.db()
            .query_row(
                "SELECT count(*) FROM messages WHERE source=? AND role='failure'",
                [text(id)],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}

fn live_plan_handover(t: &Lab) {
    let (c, run) = plan(t);
    let bot = t
        .db()
        .query_row("SELECT bot FROM chats WHERE id=?", [text(&c)], |r| {
            r.get::<_, String>(0)
        })
        .unwrap();
    let marker = t.root.join("release-reply");
    t.call(
        "orchestration.taskCreate",
        json!({"run":run,"spec":format!("ホーム移行後に完了報告\n{}",marker.display())}),
    );
    t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"開始","pollIntervalMs":100}),
    );
    let w = t.wait_for(&c, "chats", |w| {
        w["kind"] == "worker" && w["running"] == 1 && w["address"].is_string()
    });
    let next =
        t.call("bots.chat.reset", json!({"botId":bot,"callerSessionId":c}))["sessionId"].take();
    let moved=t.db().query_row("SELECT c.parent=d.parent AND d.parent=?1 AND r.chat=?1 FROM chats c JOIN dispatches d ON d.worker=c.id JOIN items i ON i.id=d.item JOIN runs r ON r.id=i.run WHERE c.id=?2",[text(&next),text(&w["id"])],|r|r.get::<_,bool>(0)).unwrap();
    assert!(moved);
    fs::write(&marker, "1").unwrap();
    t.wait_for(&next, "messages", |m| {
        m["role"] == "report"
            && m["source"] == w["id"]
            && text(&m["body"]).contains("さらに遅れて届いた出力")
    });
    assert_eq!(rows(&wait_plan(t, &run)["dispatches"]).len(), 1);
    assert!(
        !rows(&t.chat(&c)["messages"])
            .iter()
            .any(|m| m["role"] == "report" && m["source"] == w["id"])
    );
}
fn plan_base_drift(t: &Lab) {
    let repo = t.repo.to_str().unwrap();
    let git = |args: &[&str]| t.run("git", &[&["-C", repo][..], args].concat());
    let start = git(&["rev-parse", "HEAD"]);
    for _ in 0..21 {
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "次の変更",
        ]);
    }
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    git(&["checkout", "--detach", start.trim()]);
    let (c, run) = plan(t);
    let a = t.call(
        "orchestration.taskCreate",
        json!({"run":run,"spec":"この行は無効 allow-stale-base: true"}),
    )["item"]
        .take();
    t.call(
        "orchestration.taskCreate",
        json!({"run":run,"spec":"先に調べる\nallow-stale-base: true"}),
    );
    t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"開始","worktree":t.repo,"pollIntervalMs":100}),
    );
    let report = until(|| {
        let v = t.call("orchestration.runShow", json!({"run":run}));
        v["dispatches"][0].is_object().then_some(v)
    });
    assert_eq!(rows(&report["dispatches"]).len(), 1);
    assert_ne!(report["dispatches"][0]["item"], a);
    let msg = text(&report["dispatches"][0]["brief"]);
    assert!(!msg.contains("allow-stale-base"));
    assert!(msg.contains("21 コミット"));
    assert!(text(&find(&report["tasks"], "id", &a)["reason"]).contains("21 コミット"));
    git(&["checkout", "--detach", "refs/remotes/origin/main"]);
    let report = wait_plan(t, &run);
    assert_eq!(report["dispatches"][1]["item"], a);

    // No task is ready until the first report has been settled. The newly
    // unblocked dependent must still see the very same stale repository.
    git(&["checkout", "--detach", start.trim()]);
    let next = t.call(
        "orchestration.runCreate",
        json!({"from":c,"objective":"依存先が完了した直後"}),
    )["run"]["localId"]
        .take();
    let first = t.call(
        "orchestration.taskCreate",
        json!({"run":next,"spec":"調査\nallow-stale-base: true"}),
    )["item"]
        .take();
    let second = t.call(
        "orchestration.taskCreate",
        json!({"run":next,"spec":"依存先を確認","deps":[first]}),
    )["item"]
        .take();
    t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"開始","worktree":t.repo,"pollIntervalMs":100}),
    );
    until(|| {
        let v = t.call("orchestration.runShow", json!({"run":next}));
        assert!(rows(&v["dispatches"]).len() <= 1);
        find(&v["tasks"], "id", &second)["reason"]
            .as_str()
            .is_some_and(|s| s.contains("21 コミット"))
            .then_some(())
    });
    git(&["checkout", "--detach", "refs/remotes/origin/main"]);
    assert_eq!(wait_plan(t, &next)["dispatches"][1]["item"], second);
}
fn peer_ownership(t: &Lab) {
    let a = t.create_bot(json!({"takingOver":true,"name":"西"}));
    let b = t.create_bot(json!({"takingOver":true,"name":"東"}));
    let item = t.call(
        "bots.items.add",
        json!({"callerSessionId":a["chat"],"title":"仕分けの続き"}),
    )["itemId"]
        .to_string();
    t.reject(
        "bots.items.owner.reassign",
        json!({"botId":b["bot"],"item":item,"assignee":{"kind":"owner"}}),
    );
    t.call("bots.items.reassign", json!({"item":item,"to":"bot:東"}));
    t.reply(&b["chat"], "仕分けの続き");
    t.call(
        "bots.items.owner.reassign",
        json!({"botId":b["bot"],"item":item,"assignee":{"kind":"bot","botId":a["bot"]}}),
    );
    t.reply(&a["chat"], "仕分けの続き");
    t.call(
        "bots.items.owner.status",
        json!({"botId":a["bot"],"items":[item],"status":"waiting","note":"元の資料を確認中"}),
    );
    t.reply(&a["chat"], "元の資料を確認中");
    assert_eq!(
        t.call("bots.items.show", json!({"item":item}))["item"]["state"],
        "waiting"
    );
    t.call(
        "orchestration.ask",
        json!({"from":a["chat"],"to":b["chat"],"question":"在庫を確認"}),
    );
    t.reply(&b["chat"], "在庫を確認");
    t.reply(&a["chat"], "在庫を確認");
}
fn owner_manual_reply_delivery(t: &Lab) {
    let [a, b] = ["質問者", "回答者"]
        .map(|name| t.create_bot(json!({"takingOver":true,"name":name}))["chat"].take());
    let msg = t.call(
        "orchestration.ask",
        json!({"manual":true,"chat":a,"target":b,"body":"他の担当への確認"}),
    );
    let public = |id: &V| t.call("bots.request.outcome", json!({"messageId":id}));
    let answer = |id: &V, body: &str, bot_request: bool| {
        let db = t.db();
        let pending: i64 = db.query_row("SELECT count(*) FROM messages m
            WHERE m.id=? AND m.source=? AND m.chat=? AND m.role='peer' AND m.purpose='question'
            AND m.delivery='saved' AND m.consumed=0 AND m.outcome=''
            AND EXISTS(SELECT 1 FROM mail_requests WHERE message=m.id)=?",
            rusqlite::params![text(id),text(&a),text(&b),bot_request], |r| r.get(0)).unwrap();
        assert_eq!(pending, 1);
        let receipt = t.call("orchestration.reply", json!({"id":id,"from":b,"body":body}));
        assert_eq!(receipt["message"]["body"], body);
        assert_eq!(receipt["message"]["reply_to"], *id);
        t.reply(&a, body);
        let received: i64 = db.query_row("SELECT count(*) FROM messages q JOIN messages r ON r.reply_to=q.id
            WHERE q.id=? AND q.outcome='answered' AND q.consumed=1 AND r.role='answer'
            AND r.chat=q.source AND r.source=q.chat AND r.body=? AND r.delivery='sent' AND r.consumed=1",
            [text(id),body], |r| r.get(0)).unwrap();
        assert_eq!(received, 1);
        receipt["message"]["id"].clone()
    };

    // An owner ask has a mailbox reply but no public Bot request card.
    let id = json!(msg["message"].to_string());
    let empty = json!({"outcome":null,"answer":null,"mailIds":[],"chatId":null});
    assert_eq!(public(&id), empty);
    answer(&id, "検証済み", false);
    assert_eq!(t.call("bots.request.outcome",json!({"chat":a,"message":msg["message"]}))["answer"], "検証済み");
    assert_eq!(public(&id), empty);

    let request = t.call("orchestration.send", json!({"from":a,"to":"bot:回答者",
        "manual":true,"type":"question","subject":"確認","body":"他の担当への確認"}));
    let bot_id = &request["messageId"];
    let pending = public(bot_id);
    assert_eq!(pending["chatId"], b);
    assert!(pending["answer"].is_null() && pending["outcome"].is_null());
    let reply_id = answer(bot_id, "カードの回答を検証済み", true);
    let result = public(bot_id);
    assert_eq!(result["answer"], "カードの回答を検証済み");
    assert_eq!(result["outcome"], "answered");
    assert_eq!(result["chatId"], b);
    assert_eq!(result["mailIds"], json!([reply_id]));
    let snapshot = t.chat(&a);
    let card = rows(&snapshot["messages"]).iter()
        .find(|m|m["card"]["botRequest"]["messageId"]==*bot_id).unwrap();
    assert_eq!(card["card"]["botRequest"]["answer"], result["answer"]);
}

fn all_cli_sessions(t: &Lab) {
    let agents = [
        "codex",
        "claude",
        "agy",
        "grok",
        "opencode",
        "omp",
        "pi",
        "cursor",
        "hermes",
        "copilot",
        "opencode2",
        "kimi",
        "kiro",
        "aug",
        "goose",
        "kilo",
        "mimo-code",
        "gemini",
        "droid",
        "qwen-code",
        "cline",
        "devin",
        "codebuddy",
        "muse",
        "dsh",
        "qoder-cn",
    ];
    for agent in agents {
        let cid =
            t.create_bot(json!({"takingOver":true,"name":agent,"agent":agent}))["chat"].take();
        t.send(&cid, "最初");
        let (_, first) = t.reply(&cid, "新規 最初");
        t.send(&cid, "続き");
        let (_, next) = t.reply(&cid, "再開 続き");
        assert_eq!(first["address"], next["address"]);
        assert_eq!(next["agent"], agent);
        t.call("stop", json!({"chat":cid}));
    }
}

fn agy_event_quotes(t: &Lab) {
    let b = t.create_bot(json!({"takingOver":true,"name":"引用の境界","agent":"agy"}));
    let cid = &b["chat"];
    t.call("automation.create", json!({
        "chat":cid,"title":"通知","prompt":"照合 🙂 /plan","days":"event","at":"build.done",
        "enabled":true,"bot":{"botId":b["bot"],"runsIn":"chat","resultsTo":"chat"}
    }));
    let event = json!({"event":"build.done","key":"line-1","subject":"check",
                       "body":"記録 /compact 続き /tmp/example"});
    assert_eq!(t.call("event.emit", event)["queued"], 1);
    let (data, _) = t.reply(cid, "引用の判定完了");
    let saved = rows(&data["messages"]).iter()
        .find(|m| m["role"] == "automation").unwrap();
    let body = text(&saved["body"]);
    assert!(body.starts_with("照合 🙂 /plan"));
    assert!(body.contains("記録 /compact 続き /tmp/example"));
    assert!(!body.contains('\u{200b}'));
}

fn agy_read_only(t: &Lab) {
    let b =
        t.create_bot(json!({"takingOver":true,"name":"読み取り","agent":"agy","memory":"整理前"}));
    let err=t.reject("bots.lookAround.lookNow",json!({"bot":b["bot"]}));
    assert!(err.contains("unsupported"),"{err}");
    assert_eq!(t.db().query_row("SELECT count(*) FROM messages WHERE purpose='look'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    t.call("bots.tidyUp.now",json!({"bot":b["bot"]}));
    let s=t.wait_for(&b["chat"],"suggestions",|p|p["kind"]=="tidy");
    assert_eq!(s["body"],"整理済み");
    assert!(
        !path(&t.profile(&b["bot"])["home"])
            .join("blocked.txt")
            .exists()
    );
}

// Orca continues a limited chat itself once the known reset passed, up to five
// times in a row. The request is never sent twice.
/// A message that waits in the chat, as another agent or the owner left it.
fn waiting(t: &Lab, chat: &V, role: &str, body: &str) -> i64 {
    let db = t.db();
    db.execute("INSERT INTO messages(chat,role,body,created,delivery) VALUES(?,?,?,0,'queued')", [text(chat), role, body]).unwrap();
    let id = db.last_insert_rowid();
    db.execute("UPDATE messages SET root=id WHERE id=?", [id]).unwrap();
    id
}
fn mail(t: &Lab, chat: &V, body: &str) -> i64 {
    let id = waiting(t, chat, "peer", body);
    t.call("wake", json!({"chat":chat}));
    id
}

fn usage_limit_goes_on_by_itself(t: &Lab) {
    let db = t.db();
    let count = |sql: &str, id: &V| db.query_row(sql, [text(id)], |r| r.get::<_, i64>(0)).unwrap();
    let limited = |cid: &V| {
        let c = t.wait_for(cid, "chats", |c| c["id"] == *cid && c["resume_at"].is_number());
        assert_eq!(c["resume_at"].as_i64().unwrap(), c["retry_at"].as_i64().unwrap() + 15_000);
        c
    };
    let pass = || {
        db.execute("UPDATE continuations SET due=due-700000", []).unwrap();
        t.call("tick", json!({}));
    };
    for agent in ["claude", "codex"] {
        let bot = t.create_bot(json!({"takingOver":true,"name":format!("続ける {agent}"),"agent":agent}));
        let cid = &bot["chat"];
        t.send(cid, "最初の依頼");
        t.reply(cid, "最初の依頼");
        t.send(cid, "利用枠試験");
        limited(cid);
        // Nothing goes before the reset.
        t.call("tick", json!({}));
        assert_eq!(count("SELECT count(*) FROM messages WHERE chat=? AND purpose='continuation'", cid), 0);
        pass();
        let (data, c) = t.reply(cid, "再開 中断した所から続けてください");
        assert!(c["retry_message"].is_null() && c["resume_at"].is_null(), "{c}");
        let sent = rows(&data["messages"]).iter().filter(|m| m["role"] == "owner" && m["body"] == "利用枠試験").collect::<Vec<_>>();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["delivery"], "failed");
        t.call("tick", json!({}));
        assert_eq!(count("SELECT count(*) FROM messages WHERE chat=? AND purpose='continuation'", cid), 1);
    }

    // The owner can call it off, and a new request replaces it.
    let bot = t.create_bot(json!({"takingOver":true,"name":"続けない","agent":"claude"}));
    let cid = &bot["chat"];
    t.send(cid, "利用枠試験");
    let c = limited(cid);
    t.call("limit.cancel", json!({"chat":cid,"id":c["retry_message"]}));
    pass();
    assert_eq!(count("SELECT count(*) FROM messages WHERE chat=? AND purpose='continuation'", cid), 0);
    t.call("agentSession.continueAfterUsageLimit", json!({"enabled":false}));
    let bot = t.create_bot(json!({"takingOver":true,"name":"設定オフ","agent":"claude"}));
    t.send(&bot["chat"], "利用枠試験");
    t.wait_for(&bot["chat"], "chats", |c| c["id"] == bot["chat"] && c["retry_message"].is_number());
    assert_eq!(count("SELECT count(*) FROM continuations WHERE chat=?", &bot["chat"]), 0);
    t.call("agentSession.continueAfterUsageLimit", json!({"enabled":true}));

    // A limit that keeps coming back is left to the owner.
    let bot = t.create_bot(json!({"takingOver":true,"name":"続く上限","agent":"claude"}));
    let cid = &bot["chat"];
    t.send(cid, "利用枠が続く");
    for round in 1..=5 {
        limited(cid);
        pass();
        until(|| (count("SELECT count(*) FROM messages WHERE chat=? AND purpose='continuation' AND delivery='failed'", cid) == round).then_some(()));
    }
    assert_eq!(count("SELECT count(*) FROM continuations WHERE chat=?", cid), 0);
    pass();
    assert_eq!(count("SELECT count(*) FROM messages WHERE chat=? AND purpose='continuation'", cid), 5);

    // What waits behind the limit neither replaces the continue nor goes first.
    let state = |id: i64| db.query_row("SELECT delivery FROM messages WHERE id=?", [id], |r| r.get::<_, String>(0)).unwrap();
    let started = |id: i64| db.query_row("SELECT accepted FROM provider_turns WHERE message=?", [id], |r| r.get::<_, i64>(0)).unwrap();
    for (name, body) in [("待つ連絡", "利用枠試験"), ("待つ連絡 二度目", "利用枠が続く")] {
        let bot = t.create_bot(json!({"takingOver":true,"name":name,"agent":"claude"}));
        let cid = &bot["chat"];
        let cwd = Path::new(text(&find(&t.chat(cid)["chats"], "id", cid)["cwd"])).to_owned();
        waiting(t, cid, "owner", body);
        let next = waiting(t, cid, "owner", "後ろで待つ依頼");
        t.call("wake", json!({"chat":cid}));
        limited(cid);
        let note = mail(t, cid, "上限の間の連絡");
        if body == "利用枠が続く" {
            pass();
            until(|| (count("SELECT count(*) FROM messages WHERE chat=? AND purpose='continuation' AND delivery='failed'", cid) == 1).then_some(()));
            limited(cid);
            fs::remove_file(cwd.join(".quota-always")).unwrap();
        }
        // The provider is open again, and the mail still lets the continue go first.
        let open = |ms: i64| db.execute("UPDATE chats SET retry_at=retry_at+? WHERE id=?", (ms, text(cid))).unwrap();
        open(-700_000);
        t.call("wake", json!({"chat":cid}));
        thread::sleep(std::time::Duration::from_millis(900));
        open(700_000);
        assert_eq!((state(note), state(next)), ("queued".into(), "queued".into()), "{name}");
        // Automations may be off. This is what the owner asked for.
        t.call("mods.setEnabled", json!({"feature":"automations","enabled":false}));
        db.execute("UPDATE continuations SET due=due-700000", []).unwrap();
        t.call("tick", json!({}));
        t.call("mods.setEnabled", json!({"feature":"automations","enabled":true}));
        until(|| (state(note) == "sent" && state(next) == "sent").then_some(()));
        let first = db.query_row("SELECT id FROM messages WHERE chat=? AND purpose='continuation' AND delivery='sent'", [text(cid)], |r| r.get::<_, i64>(0)).unwrap();
        assert!(started(first) <= started(note) && started(first) <= started(next), "{name}");
    }

    // The same when the owner books it, also while mail is waiting.
    let bot = t.create_bot(json!({"takingOver":true,"name":"手で予約","agent":"claude"}));
    let cid = &bot["chat"];
    t.send(cid, "利用枠試験");
    let c = limited(cid);
    let note = mail(t, cid, "予約の前の連絡");
    t.call("limit.cancel", json!({"chat":cid,"id":c["retry_message"]}));
    t.call("limit.schedule", json!({"chat":cid,"id":c["retry_message"]}));
    let later = mail(t, cid, "予約の後の連絡");
    pass();
    until(|| (state(note) == "sent" && state(later) == "sent").then_some(()));
    let first = db.query_row("SELECT id FROM messages WHERE chat=? AND purpose='continuation' AND delivery='sent'", [text(cid)], |r| r.get::<_, i64>(0)).unwrap();
    assert!(started(first) <= started(note));

    // Rewound: the booking goes with the request and holds up nobody else.
    let bot = t.create_bot(json!({"takingOver":true,"name":"予約の巻き戻し","agent":"claude"}));
    let cid = &bot["chat"];
    t.send(cid, "最初の依頼");
    let (data, _) = t.reply(cid, "最初の依頼");
    let asked = rows(&data["messages"]).iter().find(|m| m["body"] == "最初の依頼" && m["role"] == "owner").unwrap().clone();
    t.send(cid, "利用枠試験");
    limited(cid);
    let booked = db.query_row("SELECT message,due,requested FROM continuations WHERE chat=?", [text(cid)],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))).unwrap();
    let last = rows(&t.chat(cid)["messages"]).iter().map(|m| m["id"].as_i64().unwrap()).max();
    t.call("chat.rewind", json!({"chat":cid,"id":asked["id"],"last":last}));
    assert_eq!(count("SELECT count(*) FROM continuations WHERE chat=?", cid), 0);
    assert!(find(&t.chat(cid)["chats"], "id", cid)["retry_message"].is_null());
    // An older version left such a booking behind.
    db.execute("INSERT INTO continuations(chat,message,due,requested) VALUES(?,?,?,?)", (text(cid), booked.0, booked.1, booked.2)).unwrap();
    pass();
    assert_eq!(count("SELECT count(*) FROM continuations WHERE chat=?", cid), 0);

    // Nothing continues while no Pod is open. The mail does not wait for that.
    let bot = t.create_bot(json!({"takingOver":true,"name":"続かない連絡","agent":"claude"}));
    let cid = &bot["chat"];
    t.send(cid, "利用枠試験");
    limited(cid);
    db.execute("UPDATE chats SET retry_at=retry_at-1000000 WHERE id=?", [text(cid)]).unwrap();
    db.execute("UPDATE continuations SET due=due-1000000 WHERE chat=?", [text(cid)]).unwrap();
    let note = mail(t, cid, "上限の後の連絡");
    until(|| (state(note) == "sent").then_some(()));

    // The answer that followed can be taken back together with the request.
    let bot = t.create_bot(json!({"takingOver":true,"name":"続きの巻き戻し","agent":"claude"}));
    let cid = &bot["chat"];
    t.send(cid, "最初の依頼");
    t.reply(cid, "最初の依頼");
    t.send(cid, "利用枠試験");
    limited(cid);
    pass();
    let (data, _) = t.reply(cid, "再開 中断した所から続けてください");
    let messages = rows(&data["messages"]);
    let asked = messages.iter().find(|m| m["body"] == "最初の依頼" && m["role"] == "owner").unwrap();
    let last = messages.iter().map(|m| m["id"].as_i64().unwrap()).max();
    let check = merge(queue_origin(&t.chat(cid), &bot), json!({"id":asked["id"],"last":last}));
    t.call("chat.rewindCheck", check);
    t.call("chat.rewind", json!({"chat":cid,"id":asked["id"],"last":last}));
    assert_eq!(count("SELECT count(*) FROM messages WHERE chat=? AND role='owner'", cid), 0);
}

fn retry_limits(t: &Lab) {
    for a in ["claude", "codex"] {
        let bot = t.create_bot(json!({"takingOver":true,"name":a,"agent":a}));
        let cid = bot["chat"].clone();
        t.send(&cid, "利用枠試験");
        let c = t.wait_for(&cid, "chats", |c| {
            c["id"] == cid && c["last_delivery"] == "failed"
        });
        assert!(c["retry_at"].is_number(), "{c}");
        let p = json!({"chat":cid,"id":c["retry_message"]});
        t.call("limit.cancel", p.clone());
        assert_eq!(t.call("limit.schedule", p.clone())["due"], c["retry_at"]);
        t.reject("limit.schedule", p.clone());
        // This used to fail during the nightly tidy-up window. Force both
        // kinds of background turn regardless of the test machine's clock.
        let (op, kind) = if a == "claude" {
            ("bots.tidyUp.now", "tidy")
        } else {
            ("bots.lookAround.lookNow", "look")
        };
        t.call(op, json!({"bot":bot["bot"]}));
        t.wait_for(&cid, "suggestions", |s| s["kind"] == kind);
        let after = t.chat(&cid);
        let row = find(&after["chats"], "id", &cid);
        assert_eq!(row["resume_at"], c["retry_at"]);
        assert_eq!(row["retry_message"], p["id"]);
        t.call("tick", json!({}));
        t.call("limit.cancel", p.clone());
        t.reject("limit.cancel", p.clone());
        t.call("limit.schedule", p.clone());
        t.db()
            .execute("UPDATE continuations SET due=1", [])
            .unwrap();
        t.call("tick", json!({}));
        t.call("tick", json!({}));
        let (s, c) = t.reply(&cid, "中断した所から続けてください");
        assert!(c["retry_message"].is_null() && c["resume_at"].is_null());
        assert_eq!(
            rows(&s["messages"])
                .iter()
                .filter(|m| m["role"] == "agent")
                .count(),
            1
        );
        t.reject("limit.schedule", p);
    }
}
fn recover_core(t: &Lab) {
    let cid = t.bot("復旧");
    let job = t.call(
        "job.add",
        json!({"chat":cid,"title":"再起動","prompt":"時報","at":hour(2),"days":"daily"}),
    );
    t.call("job.toggle", job);
    t.call("timer.set", json!({"enabled":true}));
    t.send(&cid, "停止前");
    t.reply(&cid, "停止前");
    let old = t.snapshot()["timer"].take();
    t.run("hc", &["server", "stop"]);
    t.run("hc", &["server", "start"]);
    t.call("recover", json!({}));
    assert!(find(&t.snapshot()["chats"], "id", &cid)["address"].is_null());
    t.send(&cid, "再起動後");
    t.reply(&cid, "再開 再起動後");
    let new = t.snapshot()["timer"].take();
    assert_ne!(new["token"], old["token"]);
    assert_eq!(t.terminal(&new)["labels"]["bots_timer"], new["token"]);
    t.call("timer.set", json!({"enabled":false}));
}

fn take_space(t: &Lab) {
    let b = t.create_bot(json!({"takingOver":true,"name":"起点"}));
    let dest = t.create_bot(json!({"takingOver":true,"name":"異動先"}));
    let take = json!({"folder":t.repo,"space":"sp123","body":"現在の様子"});
    t.run(
        "hc",
        &[
            "run",
            "--bg",
            "--json",
            "--cwd",
            t.repo.to_str().unwrap(),
            "--label",
            "herdr.space=sp123",
            "--",
            env::current_exe().unwrap().to_str().unwrap(),
            "--fixture-sleep",
        ],
    );
    let a = t.call(
        "bots.takeOver",
        json!({"botId":b["bot"],"chat":"new","takeOver":{"workspace":{"id":"sp123","name":"試験用"},"agents":[],"goal":"現在の様子"}}),
    )["chat"]
        .take();
    t.reply(&a, "現在の様子");
    let w = t.snapshot()["workspaces"][0].take();
    let mut params = merge(take, json!({"bot":dest["bot"]}));
    t.reject("bots.takeOver", params.clone());
    params["from"] = a.clone();
    params["fromStamp"] = json!(1);
    t.reject("bots.takeOver", params.clone());
    params["fromStamp"] = w["created"].clone();
    let cid = t.call("bots.takeOver", params.clone())["chat"].take();
    t.reply(&cid, "現在の様子");
    let s = t.snapshot();
    assert_eq!(find(&s["chats"], "id", &a)["closed"], 1);
    assert_eq!(rows(&s["workspaces"]).len(), 1);
    assert_eq!(s["workspaces"][0]["chat"], cid);
    t.reject("bots.takeOver", params);
    let item = t.add_job(&cid, "リポジトリから派遣");
    let worker = t.worker(&item, "調査", "引継の確認");
    t.reply(&worker, "引継の確認");
}

pub fn soak(t: &Lab, seconds: u64) {
    use std::time::{Duration, Instant};
    let started = Instant::now();
    let bots = ["codex", "claude", "agy"].map(|agent| {
        t.create_bot(json!({"takingOver":true,"name":agent,"agent":agent}))["chat"].take()
    });
    let mut round = 0;
    while started.elapsed().as_secs() < seconds {
        round += 1;
        if round % 25 == 0 {
            t.run("hc", &["server", "stop"]);
            t.run("hc", &["server", "start"]);
            t.call("recover", json!({}));
        }
        let message = format!("疎通 #{}#", round);
        for cid in &bots {
            t.send(cid, &message);
        }
        for cid in &bots {
            t.reply(cid, &message);
        }
        t.call("tick", json!({}));
        t.check_db();
        if round % 10 == 0 {
            println!("{} s, {} replies", started.elapsed().as_secs(), round * 3);
        }
        thread::sleep(Duration::from_millis(3500));
    }
    for cid in bots {
        let count = t
            .db()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE chat=? AND role='agent'",
                [text(&cid)],
                |r| r.get::<_, i32>(0),
            )
            .unwrap();
        assert_eq!(count, round);
    }
    println!(
        "{} s, {} replies, {} core restarts, integrity ok",
        started.elapsed().as_secs(),
        round * 3,
        round / 25
    );
}

fn worker_quota(t: &Lab) {
    let cid = t.parent("待機試験");
    let item = t.add_job(&cid, "調査");
    let worker = t.worker(&item, "調査担当", "利用枠試験");
    let d = t.wait_for(&cid, "dispatches", |d| {
        d["worker"] == worker && d["state"] == "quota"
    });
    let c = t.wait_for(&worker, "chats", |c| {
        c["id"] == worker && c["retry_message"].is_number()
    });
    let id = c["retry_message"].clone();
    assert_eq!(t.item(&item)["state"], "waiting");
    t.call("limit.schedule", json!({"chat":worker,"id":id}));
    t.db()
        .execute("UPDATE continuations SET due=1", [])
        .unwrap();
    t.call("tick", json!({}));
    t.reply(&worker, "利用枠試験");
    t.wait_for(&cid, "dispatches", |r| {
        r["id"] == d["id"] && r["state"] == "reported"
    });
    assert_eq!(t.item(&item)["state"], "working");
}

fn session_grants(t: &Lab) {
    for agent in ["claude", "codex"] {
        let cid = t.parent(agent);
        let job = t.call(
            "bots.items.add",
            json!({"callerSessionId":cid,"title":"確認","description":"セッション許可"}),
        )["itemId"]
            .take();
        let w = t.call(
            "orchestration.workerStart",
            json!({"from":cid,"task":job.to_string(),"agent":agent}),
        )["chat"]
            .take();
        let req = t.wait_for(&w, "approvals", |a| a["chat"] == w);
        assert_eq!(req["session_option"], 1);
        if agent == "claude" {
            assert!(!text(&req["description"]).contains("userSettings"));
            assert!(text(&req["description"]).contains("\"destination\":\"session\""));
        }
        let d = t.wait_for(&cid, "dispatches", |d| d["worker"] == w);
        let dispatch = d["id"].to_string();
        t.call("orchestration.workerShow", json!({"dispatch":dispatch}));
        t.call("orchestration.workerRead", json!({"dispatch":dispatch}));
        let sub = "orchestration.workerApprovalsSubscribe";
        let party = format!("orca_session_id:{}", text(&cid));
        let open = t.call(sub, json!({"party":party}));
        let frames = rows(&open["frames"]);
        assert_eq!(frames[0]["type"], "begin");
        assert_eq!(frames.last().unwrap()["type"], "complete");
        let card = &frames[1]["entry"]["approval"];
        assert_eq!(card["state"], "open");
        assert_eq!(card["approvalId"], req["id"]);
        assert_eq!(card["allowForSession"], true);
        t.reject(
            "orchestration.approvalAnswer",
            json!({"dispatch":"9999","prompt":req["id"],"decision":"allowForSession"}),
        );
        t.call(
            "orchestration.approvalAnswer",
            json!({"dispatch":dispatch,"prompt":req["id"],"decision":"allowForSession","from":cid,"reason":"この試験内の同一操作"}),
        );
        t.reply(&w, "セッション許可確認");
        let closed = t.call(
            sub,
            json!({"party":party,"subscription":open["subscription"],"cursor":open["cursor"]}),
        );
        let card = rows(&closed["frames"])
            .iter()
            .map(|f| &f["entry"]["approval"])
            .find(|a| a["approvalId"] == req["id"])
            .unwrap();
        assert_eq!(card["state"], "answered");
        assert_eq!(card["outcome"]["forSession"], true);
        assert_eq!(card["outcome"]["decision"], "allow");
        assert_eq!(card["allowedActions"], json!([]));
        t.call(
            "orchestration.workerApprovalsUnsubscribe",
            json!({"subscriptionId":open["subscription"]}),
        );
    }
}
fn worker_permission_kinds(t: &Lab) {
    let cid = t.parent("許可試験");
    let item = t.add_job(&cid, "許可の確認");
    let w = t.worker(&item, "権限確認", "許可の種別");
    for _ in 0..4 {
        let a = t.wait_for(&w, "approvals", |a| a["chat"] == w);
        t.call(
            "orchestration.approvalAnswer",
            json!({"id":a["id"],"allow":true}),
        );
    }
    t.reply(&w, "すべて許可");
}

fn disconnected_cli(t: &Lab) {
    for agent in ["claude", "agy", "codex"] {
        let cid =
            t.create_bot(json!({"takingOver":true,"agent":agent,"name":agent}))["chat"].take();
        t.send(&cid, "接続断");
        let m = t.wait_for(&cid, "messages", |m| m["delivery"] == "failed");
        assert!(find(&t.snapshot()["chats"], "id", &cid)["retry_message"].is_null());
        t.call("recover", json!({}));
        t.reject(
            "limit.schedule",
            json!({"chat":cid,"id":m["id"],"minutes":1}),
        );
        t.call("message.retry", json!({"chat":cid,"id":m["id"]}));
        let (s, _) = t.reply(&cid, "接続断");
        assert_eq!(
            rows(&s["messages"])
                .iter()
                .filter(|m| m["role"] == "agent")
                .count(),
            1
        );
    }
}

fn resend_expired_worker_launch(t: &Lab) {
    let parent = t.parent("起動確認");
    let first = t.call(
        "orchestration.workerStart",
        json!({"from":parent,"spec":"同じ宛先に再送","worktree":"current","timeoutMs":1}),
    );
    let worker = &first["chat"];
    let dispatch = &first["localDispatchId"];
    let original = t.wait_for(worker, "messages", |m| m["delivery"] == "failed");
    assert!(
        text(&original["error"]).contains("起動待ち時間"),
        "{original}"
    );
    let request = json!({"chat":worker,"id":original["id"]});
    t.call("message.retry", request.clone());
    let (result, _) = t.reply(worker, "同じ宛先に再送");
    assert_eq!(
        find(&result["messages"], "id", &original["id"])["delivery"],
        "sent"
    );
    let rows = rows(&result["dispatches"]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], *dispatch);
    assert_eq!(rows[0]["state"], "reported");
    t.reject("message.retry", request);
}

fn placed_worker_retry_and_dock(t: &Lab) {
    let c = t.parent("実行役");
    let repo = t.repo.to_str().unwrap();
    t.run("git", &["-C", repo, "branch", "frozen"]);
    let start = t.run("git", &["-C", repo, "rev-parse", "frozen"]);
    t.run(
        "git",
        &[
            "-C",
            repo,
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "next",
        ],
    );
    let op = "orchestration.workerStart";
    for bad in [
        json!({"from":c,"spec":"無効","task":"9"}),
        json!({"from":c,"spec":"無効","retryOf":"2"}),
        json!({"from":c,"spec":"無効","timeoutMs":2147483647}),
        json!({"from":c,"spec":"無効","worktree":"current","baseBranch":"x"}),
    ] {
        t.reject(op, bad);
    }
    let after = t.call("orchestration.runList", json!({}));
    assert_eq!(rows(&after["runs"]).len(), 1);
    assert_eq!(after["runs"][0]["id"], "run_legacy_local");
    assert_eq!(after["runs"][0]["legacy"], 1);
    let first=t.call(op,json!({"from":c,"spec":"場所の確認","worktree":"new-child","name":"verify-a","baseBranch":"frozen","displayName":"点検","agent":"codex","effort":"medium","model":"sample","setup":"skip","timeoutMs":10000}));
    let wid = &first["chat"];
    let did = &first["localDispatchId"];
    let (_, worker) = t.reply(wid, "場所の確認");
    assert_eq!(first["state"], "ready");
    assert_eq!(worker["title"], "点検");
    let read = t.call(
        "orchestration.workerShow",
        json!({"dispatch":first["dispatchId"]}),
    );
    let opts = &read["worker"]["startOptions"];
    assert_eq!(opts["worktree"], "new-child");
    assert_eq!(opts["name"], "verify-a");
    assert_eq!(opts["baseBranch"], "frozen");
    assert_eq!(opts["timeoutMs"], 10000);
    assert_eq!(opts["setup"], "skip");
    assert_eq!(opts["setupSource"], "explicit_request");
    assert_eq!(opts["launch"]["requested"]["model"], "sample");
    assert_eq!(opts["launch"]["effective"]["effort"], "medium");
    assert_eq!(opts["runtime"]["model"], "observed-test-model");
    assert_eq!(read["worker"]["effects"][3]["state"], "accepted");
    assert_eq!(
        t.run("git", &["-C", text(&worker["cwd"]), "rev-parse", "HEAD"]),
        start
    );
    let dock = |args: V| t.call("orchestration.workerDockRead", args);
    let party = format!("orca_session_id:{}", text(&c));
    let ids = dock(json!({"party":party,"includeRows":false,"currentOnly":true}));
    assert_eq!(ids["rows"], json!([]));
    assert_eq!(ids["identities"][0]["dispatchId"], did.to_string());
    let full = dock(
        json!({"party":party,"revision":ids["revision"],"anchor":did.to_string(),"direction":"before"}),
    );
    assert_eq!(full["expired"], false);
    assert_eq!(full["rows"][0]["branch"], "verify-a");
    let screen = t.call(
        "orchestration.workerRead",
        json!({"dispatch":did.to_string(),"source":"terminal","limit":20}),
    );
    assert!(!screen["terminal"].is_null());
    t.call(
        "orchestration.workerStop",
        json!({"dispatch":did.to_string()}),
    );
    assert_eq!(
        dock(json!({"party":c,"revision":ids["revision"]}))["expired"],
        true
    );
    let later=t.call(op,json!({"from":c,"spec":"再試行の確認","worktree":"new-top-level","baseBranch":"frozen","repo":repo,"effort":"low","model":"other","timeoutMs":1}));
    let later_id = &later["localDispatchId"];
    t.wait_for(&c, "dispatches", |d| {
        d["id"] == *later_id && d["state"] == "failed"
    });
    let request = json!({"from":c,"task":later["taskId"],"retryOf":later_id.to_string()});
    let retry = t.call(op, request);
    let (_, child) = t.reply(&retry["chat"], "再試行の確認");
    assert_eq!(child["cwd"], later["worktree"]["path"]);
    assert_eq!(child["agent_effort"], "low");
    assert_eq!(child["model"], "other");
    let page = t.call(
        "orchestration.workerList",
        json!({"run":first["run"]["id"],"paginate":true,"limit":1}),
    );
    let next = t.call(
        "orchestration.workerList",
        json!({"run":first["run"]["id"],"limit":1,"cursor":page["nextCursor"]}),
    );
    assert_ne!(page["workers"][0]["id"], next["workers"][0]["id"]);
    t.check_db();
}
fn gated_plan_and_explicit_recipient(t: &Lab) {
    let a = t.parent("親");
    let b = t.parent("補助");
    let plan = t.call(
        "orchestration.runCreate",
        json!({"objective":"報告","from":a}),
    )["run"]["localId"]
        .to_string();
    let create = "orchestration.taskCreate";
    let x = t.call(
        create,
        json!({"run":plan,"spec":"先行","displayName":"一次照合"}),
    )["item"]
        .to_string();
    let y = t.call(
        create,
        json!({"run":plan,"spec":"後続","parent":x,"deps":json!([x]).to_string()}),
    )["item"]
        .to_string();
    t.reject(create, json!({"run":plan,"spec":"誤り","deps":"1,2"}));
    let ready = || {
        t.call(
            "orchestration.taskList",
            json!({"run":plan,"callerTerminalHandle":a,"ready":true,"brief":true}),
        )["tasks"]
            .take()
    };
    assert_eq!(rows(&ready()).len(), 1);
    let gate = t.call(
        "orchestration.gateCreate",
        json!({"run":plan,"from":a,"task":x,"question":"実施","options":r#"["はい","いいえ"]"#}),
    )["gateId"]
        .to_string();
    assert_eq!(ready(), json!([]));
    assert_eq!(
        t.call(
            "orchestration.gateList",
            json!({"task":x,"from":a,"status":"pending"})
        )["gates"][0]["options"],
        r#"["はい","いいえ"]"#
    );
    t.call(
        "orchestration.gateResolve",
        json!({"run":plan,"from":a,"id":gate,"resolution":"はい"}),
    );
    let d = "orchestration.dispatch";
    let trial = t.call(d, json!({"task":x,"dryRun":true}));
    assert_eq!(trial["dispatch"], V::Null);
    assert_eq!(rows(&ready()).len(), 1);
    t.reject(d, json!({"task":x,"to":a,"from":a,"inject":true}));
    let sent = t.call(
        d,
        json!({"run":plan,"devMode":false,"task":x,"from":a,"to":b,"returnPreamble":true,"inject":true}),
    );
    t.reply(&b, "先行");
    assert_eq!(sent["injected"], true);
    t.call(
        "orchestration.check",
        json!({"terminal":b,"dispatch":sent["dispatch"]["id"].to_string(),"peek":true}),
    );
    let info = t.call(
        "orchestration.dispatchShow",
        json!({"task":x,"from":a,"devMode":false,"preamble":true}),
    );
    assert_eq!(sent["preamble"], info["preamble"]);
    t.call(
        "orchestration.taskUpdate",
        json!({"callerTerminalHandle":b,"senderPaneKey":b,"note":"進行中"}),
    );
    t.reject(
        "orchestration.taskUpdate",
        json!({"id":x,"status":"completed","note":"不正"}),
    );
    t.call(
        "orchestration.taskUpdate",
        json!({"run":plan,"id":x,"status":"completed","result":"観測済み"}),
    );
    assert_eq!(ready()[0]["id"], y);
    t.check_db();
}

// Start a real due occurrence in this isolated store. Run now bypasses the
// scheduled precheck, even when the same job was skipped by its timer.
fn due_precheck(t:&Lab,job:&V)->V{
    let db=t.db();
    let previous:i64=db.query_row("SELECT coalesce(max(id),0) FROM executions WHERE job=?",[num(job)],|r|r.get(0)).unwrap();
    let minute=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 / 60 - if previous==0{9}else{5};
    let at=minute*60_000;
    db.execute("UPDATE schedules SET enabled=1,days='cron',at=?,timezone='UTC' WHERE id=?",
        rusqlite::params![format!("{} * * * *",minute%60),num(job)]).unwrap();
    db.execute("UPDATE schedules SET next_run=?1,wake_at=?1 WHERE id=?2",[at,num(job)]).unwrap();
    t.call("tick",json!({}));
    let run=t.call("automation.runs",json!({"id":job,"limit":1}))["runs"][0].take();
    assert!(run["id"].as_str().unwrap().parse::<i64>().unwrap()>previous);
    assert_eq!(run["trigger"],"scheduled");
    json!({"chat":run["sessionId"],"runId":run["id"]})
}

fn automation_destinations_and_prechecks(t: &Lab) {
    let b =
        t.create_bot(json!({"takingOver":true,"name":"予定係","agent":"codex","project":t.repo}));
    let c = &b["chat"];
    let p = json!({"creationKey":"today","agentId":"codex","callerSessionId":c,"name":"毎朝","prompt":"朝の確認","bot":{"botId":b["bot"],"runsIn":"new","resultsTo":"owner"},"rrule":"15 8 * * 1-5","enabled":false,"dtstart":1,"missedRunGraceMinutes":15,"precheck":{"command":"echo 確認済み; echo 保留 >&2; exit 2"}});
    let job = t.call("automation.create", p.clone())["job"].take();
    let activity = t.call("bots.activity", json!({"botId":b["bot"]}))["activity"].take();
    assert_eq!(activity["automations"][0]["automation"]["name"], "毎朝");
    assert_eq!(activity["automations"][0]["automation"]["enabled"], false);
    assert_eq!(
        activity["automations"][0]["automation"].get("workspaceId"),
        Some(&V::Null)
    );
    assert_eq!(t.call("automation.create", p.clone())["duplicate"], true);
    t.reject("automation.create", merge(p, json!({"prompt":"変更"})));
    t.reject(
        "automation.delete",
        json!({"id":job,"expectedOwner":{"selector":{"kind":"orphan"}}}),
    );
    t.reject(
        "automation.update",
        json!({"id":job,"expectedWorkspaceMode":"new_per_run","updates":{"name":"変更"}}),
    );
    assert_eq!(
        t.call("automation.list", json!({"selector":{"kind":"self"}}))["automations"][0]["missedRunGraceMinutes"],
        15
    );
    let run = due_precheck(t,&job);
    assert_ne!(run["chat"], *c);
    let r = until(|| {
        let r = t.call(
            "automation.runs",
            json!({"automationId":job.to_string(),"runId":run["runId"]}),
        )["run"]
            .take();
        (r["status"] == "skipped_precheck").then_some(r)
    });
    assert_eq!(r["precheckResult"]["exitCode"], 2);
    assert_eq!(r["precheckResult"]["stderr"], "保留\n");
    assert!(r["result"].is_null());
    let updated=t.call("automation.update",json!({"id":job,"updates":{"name":"毎夕","precheck":{"command":"echo OK"},"prompt":"夕方の確認","rrule":"FREQ=DAILY;BYHOUR=16;BYMINUTE=0"}}));
    assert_eq!(updated["automation"]["name"], "毎夕");
    let next = due_precheck(t,&job);
    assert_ne!(next["chat"], run["chat"]);
    t.reply(&next["chat"], "夕方の確認");
    t.wait_for(c, "messages", |m| {
        m["role"] == "report" && m["source"] == next["chat"]
    });
    let page = t.call(
        "automation.runs",
        json!({"automationId":job.to_string(),"limit":1,"preview":true}),
    );
    assert!(page["runs"][0].get("spec").is_none());
    assert_eq!(page["runs"][0]["precheckResult"]["exitCode"], 0);
    assert_eq!(
        t.call(
            "automation.runs",
            json!({"automationId":job.to_string(),"limit":1,"cursor":page["nextCursor"]})
        )["runs"][0]["id"],
        run["runId"]
    );
    t.call(
        "automation.delete",
        json!({"id":job.to_string(),"expectedOwner":{"selector":{"kind":"self"}}}),
    );
}

fn completed_worker_asks_parent(t: &Lab) {
    let parent = t.parent("完了後の受け手");
    let start = t.call(
        "orchestration.workerStart",
        json!({"from":parent,"spec":"完了後の質問","worktree":"current"}),
    );
    let child = &start["chat"];
    t.reply(child, "完了後に質問を送信");
    let id = &start["dispatchId"];
    let show = t.call("orchestration.workerShow", json!({"dispatch":id}));
    assert_eq!(show["state"], "reported");
    let db = t.db();
    let count:i64=db.query_row("SELECT count(*) FROM messages WHERE chat=? AND source=? AND purpose='question' AND mail_body=? AND mail_dispatch=?",
        [text(&parent),text(child),"完了後の相談",text(id)],|r|r.get(0)).unwrap();
    assert_eq!(count, 1);
    // Without the CLI's own local identity an explicit address grants no right to take mail.
    t.reject(
        "orchestration.check",
        json!({"terminal":format!("orca_session_id:{}", text(child)),"peek":true}),
    );
}

fn worker_asks_creator(t: &Lab) {
    let parent = t.parent("質問の受け手");
    let start = t.call(
        "orchestration.workerStart",
        json!({"from":parent,"spec":"委任元に尋ねる","worktree":"current"}),
    );
    let child = &start["chat"];
    let (data, _) = t.reply(child, "指定された式の答えは42");
    let topics = rows(&data["messages"]);
    assert_eq!(topics.iter().filter(|m| m["role"] == "answer").count(), 1);
    let (info, _) = t.reply(&parent, "指定された式の答えは42");
    let received = rows(&info["messages"]);
    assert_eq!(received.iter().filter(|m| m["role"] == "peer").count(), 1);
    assert_eq!(received.iter().filter(|m| m["role"] == "report").count(), 1);
    assert_eq!(
        t.call(
            "orchestration.workerShow",
            json!({"dispatch":start["dispatchId"]})
        )["state"],
        "reported"
    );
}
fn same_worker_followup(t: &Lab) {
    let cid = t.parent("追記照合");
    t.send(&cid, "Workerを提案");
    let (s, _) = t.reply(&cid, "Workerを提案");
    let r = find(&s["requests"], "chat", &cid);
    let worker = t.call("worker.start", json!({"item":r["item"],"request":r["id"]}));
    let w = &worker["chat"];
    let (_, before) = t.reply(w, "リポジトリ");
    t.reply(&cid, "リポジトリ");
    t.send(&cid, "前の担当への追記");
    let (_, after) = t.reply(w, "同じ仕事を追加確認");
    assert_eq!(after["session"], before["session"]);
    t.reply(&cid, "同じ仕事を追加確認");
    t.send(&cid, "以後の質問方法を変更");
    t.reply(&cid, "設定を保存しました");
    t.send(&cid, "本人作業に変更後の案内");
    let (s, _) = t.reply(&cid, "担当の終了を考慮");
    assert_eq!(
        rows(&s["chats"])
            .iter()
            .filter(|r| r["parent"] == cid)
            .count(),
        1
    );
}

fn owner_turn_choices(t: &Lab) {
    let c = t.bot("質問確認係");
    let choices = t.call("bots.agentChoices", json!({}));
    assert_eq!(choices["defaultAgent"], "claude");
    assert_eq!(choices["agents"][0], "claude");
    assert_eq!(choices["newChatAgents"][2], json!({"agent":"antigravity"}));
    assert!(choices["unavailable"].get("codex").is_none());
    let offer = t.call("bots.agentChoices", json!({"proposedName":" 質問確認係 "}));
    assert_eq!(
        offer,
        json!({"agents":[],"offer":{"nameTaken":true,"botsEnabled":true,"accountReady":false}})
    );
    t.send(&c, "以後の質問方法を変更");
    t.reply(&c, "設定を保存しました");
    let address = format!("orca_session_id:{}", text(&c));
    let live = t.call("orchestration.partyOpen", json!({"address":address}));
    assert_eq!(live["location"]["kind"], "chat");
    assert_eq!(live["location"]["sessionId"], c);
    assert!(live["terminal"].is_string());
    assert_eq!(
        t.call(
            "orchestration.partyLocation",
            json!({"address":live["terminal"]})
        )["location"]["kind"],
        "terminal"
    );
    t.send(&c, "質問方法の適用確認");
    t.reply(&c, "次回に適用済み");
    t.send(&c, "質問方法を既定に戻す");
    t.reply(&c, "既定に戻しました");
    t.send(&c, "既定の質問方法を確認");
    t.reply(&c, "既定の方法に戻りました");
}

fn agent_takes_mail(t: &Lab) {
    let parent = t.bot("返信係");
    let sender = t.bot("照会係");
    let m = t.call(
        "orchestration.ask",
        json!({"from":sender,"to":parent,"question":"今日の状況","manual":true,"wait":false}),
    );
    t.send(&parent, "受信した質問に返信");
    t.reply(&parent, "確認した連絡に返信しました");
    t.reply(&sender, "受領した質問への返信");
    assert_eq!(
        t.call(
            "orchestration.ask",
            json!({"from":sender,"resume":m["messageId"],"timeoutMs":0})
        )["answer"],
        "受領した質問への返信"
    );
    assert_eq!(
        t.call(
            "orchestration.check",
            json!({"terminal":parent,"types":"question"})
        )["count"],
        0
    );
}

fn dispatch_question_links(t: &Lab) {
    let parent = t.parent("聞き取り係");
    let other = t.bot("別の担当");
    let release = t.root.join("release-reply");
    let launch = |more: V| {
        t.call("orchestration.workerStart",merge(json!({"from":parent,"spec":format!("外から報告の検証\n{}",release.display()),"worktree":"current"}),more))
    };
    let ask = |from: &V, question: &str| {
        t.call("orchestration.ask",json!({"from":from,"to":parent,"question":question,"options":"東, 西","manual":true,"wait":false}))
    };
    let first = ask(&other, "最初の記録");
    let worker = launch(json!({"forQuestion":first["messageId"]}));
    let target = format!("dispatch:{}", text(&worker["dispatchId"]));
    assert_eq!(
        worker["forQuestion"],
        json!({"question":first["messageId"],"linked":true})
    );
    let send = |from: &V, id: &V| {
        t.call(
            "orchestration.send",
            json!({"from":from,"to":target,"subject":"続きの調査","forQuestion":id,"delivery":"queue"}),
        )
    };
    let ask2 = ask(&other, "次の記録");
    let retry = send(&parent, &first["messageId"]);
    assert_eq!(retry["forQuestion"]["linked"], true);
    for result in [
        send(&parent, &ask2["messageId"]),
        send(&parent, &json!("missing")),
        send(&other, &first["messageId"]),
    ] {
        assert_eq!(result["forQuestion"]["linked"], false);
        assert!(result["forQuestion"]["why"].is_string());
        assert!(result["message"]["id"].is_string());
    }
    let linked = || {
        t.db()
            .query_row(
                "SELECT question_link FROM dispatches WHERE id=?",
                [num(&worker["localDispatchId"])],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    assert_eq!(linked(), num(&first["message"]));
    let more = launch(json!({}));
    assert!(text(&more["openQuestion"]).contains(&format!("#{}", first["message"])));
    t.call(
        "orchestration.reply",
        json!({"from":parent,"id":first["messageId"],"body":"西"}),
    );
    assert_eq!(
        send(&parent, &ask2["messageId"])["forQuestion"]["linked"],
        true
    );
    assert_eq!(linked(), num(&ask2["message"]));
    let bad = launch(json!({"forQuestion":"missing"}));
    assert_eq!(bad["forQuestion"]["linked"], false);
    assert!(bad["dispatchId"].is_string());

    let from = &worker["chat"];
    t.reject(
        "orchestration.ask",
        json!({"from":from,"to":other,"question":"別の担当に送れるか","manual":true}),
    );
    let sent = ask(from, "方角を選ぶ");
    assert_eq!(sent["threadId"], sent["messageId"]);
    assert_eq!(sent["pending"], true);
    let mailbox = json!({"terminal":parent,"run":sent["runId"].to_string()});
    t.reject(
        "orchestration.check",
        merge(mailbox.clone(), json!({"ack":sent["messageId"]})),
    );
    let mut delivery = t.call("orchestration.check", mailbox.clone());
    assert_eq!(delivery["deliveryAcknowledged"], true);
    let row = delivery["messages"][0].take();
    let ack = merge(mailbox.clone(), json!({"ack":delivery["deliveryId"]}));
    let next = ask(from, "次の方角");
    for _ in 0..2 {
        let result = t.call("orchestration.check", ack.clone());
        assert_eq!(result["count"], 0);
        assert_eq!(result["acknowledged"], delivery["deliveryId"]);
    }
    t.reject(
        "orchestration.check",
        json!({"terminal":from,"ack":delivery["deliveryId"]}),
    );
    assert_eq!(
        t.call("orchestration.check", mailbox)["messages"][0]["id"],
        next["messageId"]
    );
    let taskid = worker["taskId"].clone();
    let did = worker["dispatchId"].clone();
    assert_eq!(row["subject"], "Question");
    assert_eq!(row["body"], "方角を選ぶ");
    assert_eq!(row["threadId"], sent["messageId"]);
    assert_eq!(
        serde_json::from_str::<V>(text(&row["payload"])).unwrap(),
        json!({"question":"方角を選ぶ","taskId":taskid,"dispatchId":did,"options":["東","西"]})
    );
    let resume = json!({"from":from,"resume":sent["messageId"],"timeoutMs":0});
    let pending = t.call("orchestration.ask", resume.clone());
    assert_eq!(pending["timedOut"], true);
    assert_eq!(pending["timeoutMs"], 0);
    let answer = json!({"from":parent,"id":sent["messageId"],"body":"東"});
    assert_eq!(
        t.call("orchestration.reply", answer.clone())["duplicate"],
        false
    );
    assert_eq!(t.call("orchestration.reply", answer)["duplicate"], true);
    let after = t.call("orchestration.ask", resume);
    assert_eq!(after["answer"], "東");
    assert_eq!(after["threadId"], sent["messageId"]);
    let addr = json!({"terminal":from,"types":"status"});
    assert!(
        rows(&t.call("orchestration.check", addr)["messages"])
            .iter()
            .all(|m| m["id"].as_i64() != text(&after["answerMessageId"]).parse::<i64>().ok())
    );
    fs::write(release, "").unwrap();
}

fn worker_delivery_modes(t: &Lab) {
    worker_interrupt(t, "codex", "割り込み待ち");
}
fn worker_claude_delivery_modes(t: &Lab) {
    worker_interrupt(t, "claude", "Claude 中断検査 通常中断");
}
fn worker_interrupt(t: &Lab, agent: &str, spec: &str) {
    let parent = t.parent("指示役");
    let started=t.call("orchestration.workerStart",json!({"from":parent,"spec":spec,"worktree":"current","agent":agent,"timeoutMs":15000}));
    let target = &started["chat"];
    let address = format!("dispatch:{}", text(&started["dispatchId"]));
    let req = json!({"from":parent,"to":address,"subject":"割り込み後の集計","type":"status"});
    let op = "orchestration.send";
    let count = || {
        t.db()
            .query_row(
                "select count(*) from messages where body='割り込み後の集計'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    let send_now = merge(req.clone(), json!({"delivery":"immediate"}));
    t.reject(op, send_now.clone());
    assert_eq!(count(), 0);
    t.reject(op, merge(send_now.clone(), json!({"interrupt":true})));
    let result = t.call(op, merge(req, json!({"interrupt":true})));
    assert_eq!(result["interrupt"], "stop requested");
    t.reply(target, "割り込み後の集計");
    assert_eq!(t.db().query_row(
        "SELECT count(DISTINCT t.pid) FROM timings t JOIN messages m ON t.message=m.id
            WHERE m.chat=? AND (m.manual_stop=1 OR m.body='割り込み後の集計')",
        [text(target)], |r| r.get::<_,i64>(0)).unwrap(), 1);
    assert_eq!(
        t.db()
            .query_row(
                "select count(*) from messages where chat=? and manual_stop and delivery='failed'",
                [text(target)],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    t.reject(op, send_now);
}

fn trusted_workspace_setup(t: &Lab) {
    let owner = t.call("bot.save", json!({"name":"初期化","project":t.repo}));
    let chat = &owner["chat"];
    let bot = &owner["bot"];
    let location = t.repo.to_str().unwrap();
    let commit = |s: &str| {
        fs::write(
            t.repo.join("orca.yaml"),
            format!("scripts:\n  setup: |\n    {s}\nsetupAgentStartupPolicy: wait-for-setup\n"),
        )
        .unwrap();
        t.run("git", &["-C", location, "add", "orca.yaml"]);
        t.run(
            "git",
            &[
                "-C",
                location,
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-m",
                "init",
            ],
        );
    };
    let start = |setup: &str| {
        t.call("orchestration.workerStart",json!({"from":chat,"spec":"初期化を確認","worktree":"new-child","agent":"codex","setup":setup,"timeoutMs":20000}))
    };
    let settings = |extra: V| t.call("workspace.setup", merge(json!({"bot":bot}), extra));
    let stamp = |out: &V| path(&out["worktree"]["path"]).join("checked.txt");
    commit("printf '%s' \"$ORCA_WORKTREE_PATH\" > checked.txt");
    let review = settings(json!({}));
    assert_eq!(review["approved"], false);
    let first = start("inherit");
    t.reply(&first["chat"], "初期化を確認");
    assert_eq!(first["setup"]["state"], "skipped");
    assert!(!stamp(&first).exists());
    settings(json!({"confirm":review["confirm"]}));
    let second = start("inherit");
    t.reply(&second["chat"], "初期化を確認");
    let current = t.call(
        "orchestration.workerShow",
        json!({"dispatch":second["dispatchId"]}),
    );
    assert_eq!(current["setup"]["state"], "succeeded");
    assert_eq!(
        fs::read_to_string(stamp(&second)).unwrap(),
        second["worktree"]["path"]
    );
    let skipped = start("skip");
    t.reply(&skipped["chat"], "初期化を確認");
    assert!(!stamp(&skipped).exists());
    commit("echo changed > checked.txt");
    t.reject(
        "workspace.setup",
        json!({"bot":bot,"confirm":review["confirm"]}),
    );
    let changed = start("run");
    t.reply(&changed["chat"], "初期化を確認");
    assert_eq!(changed["setup"]["setupTrustMismatch"], true);
    assert!(!stamp(&changed).exists());
    let local = json!({"script":"exit 12","source":"local-only"});
    let preview = settings(local.clone());
    settings(merge(local, json!({"confirm":preview["confirm"]})));
    let failed = start("run");
    t.wait_for(chat, "dispatches", |d| {
        d["id"] == failed["localDispatchId"] && d["state"] == "failed"
    });
    let read = t.call(
        "orchestration.workerShow",
        json!({"dispatch":failed["dispatchId"]}),
    );
    assert_eq!(read["setup"]["result"]["exitCode"], 12);
    assert!(!t.repo.join("checked.txt").exists());
}

fn preserve_agent_memory(t: &Lab) {
    let b = t.call(
        "bot.save",
        json!({"name":"保存","memory":"- 失ってはいけない値\n"}),
    );
    let cid = &b["chat"];
    t.send(cid, "MEMORY-FILE-WRITER");
    t.reply(cid, "書き込み試験");
    let profile = t.profile(&b["bot"]);
    assert_eq!(rows(&profile["facts"]).len(), 2);
    assert!(text(&profile["memory"]).contains("失ってはいけない値"));
    assert!(text(&profile["memory"]).contains("新しい値"));
    assert!(!text(&profile["memory"]).contains("hidden"));
    let history = t.call("bots.memory.history", json!({"botId":b["bot"]}));
    assert_eq!(history["rows"][0]["by"]["sessionId"], *cid);
    assert_eq!(history["rows"][0]["change"]["removed"], json!([]));
    let entries = rows(&history["rows"]);
    let kept = entries.iter().find(|r| r["by"]["kind"] == "kept").unwrap();
    let edited = entries.iter().find(|r| r["by"]["kind"] == "chat").unwrap();
    assert_eq!(kept["by"]["sessionId"], *cid);
    assert_eq!(kept["undoable"], false);
    assert_eq!(kept["change"]["added"][0]["line"], "- 失ってはいけない値");
    assert_eq!(edited["change"]["added"][0]["line"], "- 新しい値");
    t.wait_for(cid, "messages", |m| m["role"] == "tool"
        && text(&m["body"]).contains("MEMORY.md に追加 1 件、削除 0 件"));
    t.send(cid, "MEMORY-CHECK-RESTORED");
    t.reply(cid, "復元された事実を受信");
}

fn reduce_restored_oversize_memory(t: &Lab) {
    let b = t.call("bot.save", json!({"name":"長い記憶","memory":format!("- {}\n","a".repeat(47_000))}));
    t.send(&b["chat"], "MEMORY-OVERSIZE-WRITER");
    t.reply(&b["chat"], "長い記憶の更新を確認");
    let saved = t.profile(&b["bot"]);
    assert!(text(&saved["memory"]).len() > 48_000);
    assert_eq!(rows(&saved["facts"]).len(), 2);
    assert!(saved["facts"][1]["source"].is_null());
    assert!(!text(&saved["memory"]).contains(" · from: fake"));
    let rewritten = t.call("note.save", json!({"bot":b["bot"],"file":"MEMORY.md",
        "action":"replace","expected":saved["memoryHash"],"body":"- 所有者が残した事実\n"}));
    assert_eq!(rewritten["body"], "- 所有者が残した事実\n");
}

fn absolute_worker_brief_keeps_project_guidance(t: &Lab) {
    let register = |root: &Path, suffix: &str| {
        fs::write(root.join("rules.md"), format!("WORKER-SCOPE-PROJECT-{suffix}")).unwrap();
        let skill = root.join(".agents/skills/review");
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), format!("---\nname: review-{suffix}\ndescription: WORKER-SCOPE-SKILL-{suffix}\n---\nReview the scoped project.\n")).unwrap();
        t.call("project.save",json!({"root":root,"revision":0,"members":[{"path":root}],"instructionsPath":"rules.md"}));
    };
    register(&t.repo, "A");
    let bot = t.call("bot.save", json!({"name":"委任元","project":t.repo}));
    let parent = &bot["chat"];
    let worker = t.call("orchestration.workerStart", json!({"from":parent,"spec":"/tmp/project/src を確認"}));
    t.reply(&worker["chat"],"絶対パスの委任を完了");
    t.wait_for(parent,"dispatches",|d|d["id"]==worker["localDispatchId"] && d["state"]=="reported");
    let failed = t.call("orchestration.workerStart", json!({
        "from":parent,"spec":"/tmp/project/src を確認","worktree":"new-child","name":"context-retry",
        "timeoutMs":1,"setup":"skip"
    }));
    t.wait_for(parent,"dispatches",|d|d["id"]==failed["localDispatchId"] && d["state"]=="failed");
    let project = t.root.join("other-project");
    fs::create_dir(&project).unwrap();
    register(&project, "B");
    t.call("bot.save",merge(t.profile(&bot["bot"]),json!({"bot":bot["bot"],"project":project})));
    let retry = t.call("orchestration.workerStart", json!({
        "from":parent,"task":failed["taskId"],"retryOf":failed["localDispatchId"].to_string()
    }));
    t.reply(&retry["chat"],"絶対パスの委任を完了");
    assert_eq!(retry["worktree"]["path"], failed["worktree"]["path"]);
}

fn worker_lifecycle_gate(t: &Lab) {
    let (c, run) = plan(t);
    let item = t.call(
        "orchestration.taskCreate",
        json!({"run":run,"spec":"委任と判断の検証"}),
    )["item"]
        .take();
    t.call(
        "orchestration.coordinatorStart",
        json!({"from":c,"spec":"開始","pollIntervalMs":100}),
    );
    let show = || t.call("orchestration.runShow", json!({"run":run}));
    let gate = until(|| {
        let s = show();
        (s["dispatches"][0]["state"] == "waiting").then(|| s["gates"][0].clone())
    });
    let s = show();
    assert_eq!(s["tasks"][0]["status"], "blocked");
    assert_eq!(
        gate["options"],
        json!(["進める", "12", "{\"項目\":\"延期\"}"])
    );
    assert_eq!(gate["task"], item);
    let d = &s["dispatches"][0];
    assert_eq!(d["id"], gate["requester"]);
    let show_worker = || {
        t.call(
            "orchestration.workerShow",
            json!({"dispatch":d["id"].to_string()}),
        )
    };
    assert!(show_worker()["worker"]["lastHeartbeatAt"].is_i64());
    let a = t.call(
        "orchestration.gateResolve",
        json!({"id":gate["id"],"resolution":"進める","hold":true}),
    );
    assert_eq!(a["gate"]["status"], "resolved");
    assert_eq!(show()["run"]["state"], "paused");
    assert_eq!(show()["dispatches"][0]["state"], "waiting");
    t.call("run.resume", json!({"run":run}));
    let v = wait_plan(t, &run);
    assert_eq!(v["tasks"][0]["result"], "検算は合格");
    assert_eq!(v["dispatches"][0]["summary"], "検算は合格");
    assert_eq!(
        show_worker()["worker"]["report"]["filesModified"],
        json!(["a.md"])
    );
    let (parent, _) = t.reply(&c, "検算は合格");
    assert_eq!(
        rows(&parent["messages"])
            .iter()
            .filter(|m| m["role"] == "report")
            .count(),
        1
    );
}
fn worker_rejected_before_ready(t: &Lab) {
    let c = t.parent("受付の照合");
    let w = t.call(
        "orchestration.workerStart",
        json!({"from":c,"spec":"試験用の起動受付拒否","worktree":"current","agent":"codex"}),
    );
    assert_ne!(w["state"], "ready", "{w}");
    assert!(w["launch"]["effective"]["model"].is_null());
    assert_eq!(w["keepOpenByDefault"], false);
    t.wait_for(&w["chat"], "messages", |m| {
        m["delivery"] == "failed" && text(&m["error"]).contains("probe start refused")
    });
    let ready: Option<i64> = t
        .db()
        .query_row(
            "SELECT ready FROM dispatches WHERE worker=?",
            [text(&w["chat"])],
            |r| r.get(0),
        )
        .unwrap();
    assert!(ready.is_none());
}
fn worker_no_report(t: &Lab) {
    let c = t.parent("完了の確認");
    let w = t.call(
        "orchestration.workerStart",
        json!({"from":c,"spec":"完了手続を省略","worktree":"current","agent":"codex"}),
    );
    let d = &w["dispatchId"];
    let start = std::time::Instant::now();
    t.reply(&w["chat"], "終わりました");
    let r = t.wait_for(&c, "messages", |m| {
        m["source"] == w["chat"] && m["purpose"] == "worker_stopped"
    });
    assert!(start.elapsed() >= std::time::Duration::from_millis(1100));
    assert!(text(&r["body"]).contains("終わりました"));
    let shown = t.call("orchestration.workerShow", json!({"dispatch":d}));
    assert_eq!(shown["worker"]["state"], "ready", "{shown}");
    assert_eq!(shown["worker"]["stage"], "input_accepted");
    assert_eq!(shown["worker"]["effects"], w["effects"]);
    assert!(shown["worker"]["report"].is_null());
    let count = |kind: &str| {
        t.db()
            .query_row(
                "SELECT count(*) FROM messages WHERE chat=? AND source=? AND mail_type=?",
                [text(&c), text(&w["chat"]), kind],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
    };
    t.call("runtime.recovery", json!({}));
    assert_eq!(count("escalation"), 1);
    assert_eq!(count("worker_done"), 0);
    t.send(&w["chat"], "再開して報告");
    t.wait_for(&c, "messages", |m| {
        m["source"] == w["chat"] && m["role"] == "report"
    });
    assert_eq!(count("worker_done"), 1);
    assert_eq!(count("escalation"), 1);
}
fn worker_waits_requested_budget(t: &Lab) {
    let c = t.parent("受領確認の遅延");
    let w=t.call("orchestration.workerStart",json!({"from":c,"spec":"試験用の遅れた受付","worktree":"current","agent":"codex","timeoutMs":5200}));
    assert_eq!(w["state"], "ready", "{w}");
    assert_eq!(w["effects"][3]["state"], "accepted");
    t.reply(&w["chat"], "終わりました");
}
fn worker_late_start(t: &Lab) {
    let c = t.parent("受領確認の遅延");
    let w = t.call(
        "orchestration.workerStart",
        json!({"from":c,"spec":"試験用の遅れた受付","worktree":"current","agent":"codex","timeoutMs":1500}),
    );
    assert_eq!(w["state"], "outcome_unknown", "{w}");
    let d = &w["dispatchId"];
    let show = || t.call("orchestration.workerShow", json!({"dispatch":d}));
    let pending = show();
    assert_eq!(pending["worker"]["state"], "start_unknown", "{pending}");
    assert_eq!(pending["dispatch"]["status"], "pending");
    assert_eq!(pending["worker"]["effects"], w["effects"]);
    assert_eq!(pending["dispatch"]["hostScope"]["kind"], "local");
    assert_eq!(w["mode"]["mode"], "structured");
    assert_eq!(w["mode"]["reason"], "chat_lineage");
    assert_eq!(w["residualResources"], json!([w["effects"][2]]));
    assert_eq!(w["residualResources"][0]["surface"], "background");
    let read = t.call("orchestration.workerRead", json!({"dispatch":d}));
    let task = &read["transcript"]["messages"][0];
    let source = &task["from"];
    assert_eq!(source["senders"][0]["party"]["orcaSessionId"], c);
    assert_eq!(source["senders"][0]["name"], "受領確認の遅延");
    assert_eq!(source["orchestration"]["dispatchId"], *d);
    let brief = t.call("orchestration.brief", json!({"dispatch":d}));
    assert_eq!(task["blocks"][0]["text"], brief["preamble"]);
    assert!(
        pending["worker"]["effects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["kind"] != "dispatch_input")
    );
    t.reply(&w["chat"], "終わりました");
    let res = show();
    assert_eq!(res["worker"]["state"], "ready", "{res}");
    assert_eq!(res["dispatch"]["status"], "dispatched");
    assert_eq!(res["worker"]["stage"], "input_accepted");
    assert!(res["worker"]["lastError"].is_null());
    assert_eq!(res["worker"]["effects"][0]["action"], "reused");
    assert_eq!(res["worker"]["effects"][1]["state"], "not_applicable");
    assert_eq!(res["worker"]["effects"][2]["action"], "created");
    assert_eq!(res["worker"]["effects"], w["effects"]);
    let saved_options = &res["worker"]["startOptions"];
    assert_eq!(saved_options["timeoutMs"], 1500);
    assert_eq!(saved_options["setupSource"], "existing_worktree");
    assert_eq!(saved_options["worktree"], "current");
    assert_eq!(saved_options["mode"], w["mode"]);
    assert_eq!(saved_options["launch"], w["launch"]);
    assert_eq!(
        saved_options["runtime"],
        json!({"source":"admitted","model":"observed-test-model"})
    );
    assert!(pending["worker"]["startOptions"]["runtime"].is_null());
    assert_eq!(w["residualResources"], res["worker"]["residualResources"]);
    let saved = t.call("orchestration.workerRetain", json!({"dispatch":d}));
    assert_eq!(saved["reason"], "user_requested");
    assert!(saved["archive"].is_null());
    t.reject("orchestration.workerRelease", json!({"dispatch":d}));
    t.call("orchestration.workerStop", json!({"dispatch":d}));
    let done = t.call("orchestration.workerRelease", json!({"dispatch":d}));
    assert_eq!(done["state"], "released", "{done}");
    assert_eq!(done["archive"]["status"], "captured");
    assert_eq!(
        t.call("orchestration.workerRelease", json!({"dispatch":d}))["state"],
        "already_released"
    );
    assert_eq!(
        t.db()
            .query_row(
                "SELECT count(*) FROM messages WHERE chat=? AND purpose='worker'",
                [text(&w["chat"])],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}
fn worker_unconfirmed_start(t: &Lab) {
    let c = t.parent("受領前の切断");
    let w = t.call(
        "orchestration.workerStart",
        json!({"from":c,"spec":"試験用の受付前切断","worktree":"current","agent":"codex"}),
    );
    let d = &w["dispatchId"];
    assert_eq!(w["state"], "outcome_unknown", "{w}");
    assert_eq!(w["stage"], "dispatch_input");
    assert_eq!(w["failedStage"], "dispatch_input");
    assert!(text(&w["lastError"]).contains("二重実行"));
    let saved = t.call("orchestration.workerShow", json!({"dispatch":d}));
    assert_eq!(saved["worker"]["state"], "start_unknown", "{saved}");
    assert!(saved["worker"]["endedAt"].is_null());
    t.reject(
        "orchestration.workerStart",
        json!({"from":c,"task":w["taskId"],"retryOf":d,"agent":"codex"}),
    );
    let stop = t.call("orchestration.workerAbandon", json!({"dispatch":d}));
    assert_eq!(stop["alreadySettled"], false);
    assert_eq!(stop["mutation"]["replayed"], false);
    assert_eq!(stop["residualResources"], w["residualResources"]);
    let result = || {
        t.call(
            "orchestration.workerDockResult",
            json!({"party":c,"dispatch":d}),
        )
    };
    let stamp = result()["settlement"].clone();
    assert!(text(&stamp).starts_with("abandoned:"));
    for (sent, ack, expected) in [
        (json!("stopped:old"), true, false),
        (stamp.clone(), true, true),
        (stamp.clone(), false, false),
    ] {
        t.call("orchestration.workerDockAcknowledge",json!({"party":c,"settlements":[{"dispatchId":d,"settlement":sent}],"acknowledged":ack}));
        assert_eq!(result()["acknowledged"], expected);
    }
    let key = &w["mutation"]["requestId"];
    assert_eq!(w["mutation"]["replayed"], false);
    let request = json!({"from":c,"spec":"試験用の受付前切断","worktree":"current","agent":"codex","retryRequest":key});
    let op = "orchestration.workerStart";
    let mut expected = w.clone();
    expected["mutation"]["replayed"] = json!(true);
    // The dispatch has been abandoned since its original launch.
    assert_eq!(t.call(op, request.clone()), expected);
    assert_eq!(
        t.call("orchestration.requestShow", json!({"request":key}))["receipt"],
        w
    );
    t.reject(op, merge(request.clone(), json!({"spec":"別の仕事"})));
    t.reject(
        op,
        merge(request.clone(), json!({"retryRequest":"missing"})),
    );
    let db = t.db();
    db.execute(
        "UPDATE mutations SET receipt=NULL,presented=0 WHERE request_id=?",
        [text(key)],
    )
    .unwrap();
    t.reject(op, request);
    assert_eq!(
        db.query_row("SELECT count(*) FROM dispatches", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}
fn worker_lifecycle_receipts(t: &Lab) {
    worker_queued_retry(t, true);
}

fn worker_queued_retry_after_reply(t: &Lab) {
    worker_queued_retry(t, false);
}

fn worker_queued_retry(t: &Lab, cancel: bool) {
    let c = t.parent("通知確認");
    let release = t.root.join("release-reply");
    let w = t.call(
        "orchestration.workerStart",
        json!({"from":c,"spec":format!("外から報告の検証\n{}",release.display()),"worktree":"current"}),
    );
    let who = &w["chat"];
    let d = w["dispatchId"].clone();
    let task = w["taskId"].clone();
    let envelope = |kind: &str, who: &V, p: V| json!({"type":kind,"from":who,"senderPaneKey":who,"subject":"途中報告","body":"検算に失敗","payload":p.to_string(),"manual":true});
    let done = "worker_done";
    let op = "orchestration.send";
    t.reject(
        op,
        envelope(done, who, json!({"taskId":task,"dispatchId":d})),
    );
    t.reject(
        op,
        envelope(
            done,
            who,
            json!({"taskId":"9999","dispatchId":d,"outcome":"succeeded"}),
        ),
    );
    t.reject(
        op,
        envelope(
            done,
            who,
            json!({"taskId":task,"dispatchId":"9999","outcome":"succeeded"}),
        ),
    );
    t.reject(
        op,
        envelope(
            done,
            &c,
            json!({"taskId":task,"dispatchId":d,"outcome":"succeeded"}),
        ),
    );
    t.call(op, envelope("heartbeat", who, json!({"dispatchId":d})));
    t.call(
        op,
        envelope("escalation", who, json!({"taskId":task,"dispatchId":d})),
    );
    let mut correct = envelope(
        done,
        who,
        json!({"taskId":task,"dispatchId":d,"outcome":"failed","reportPath":"test.md"}),
    );
    correct["requestId"] = json!("report-001");
    let mut report = t.call(op, correct.clone());
    assert_eq!(report["settled"], true);
    assert_eq!(
        report["mutation"],
        json!({"requestId":"report-001","replayed":false})
    );
    report["mutation"]["replayed"] = json!(true);
    assert_eq!(report, t.call(op, correct));
    // The provider is still running after the structured result.
    let k=key(&t.snapshot(),who);
    t.call("worker.keep",merge(k.clone(),json!({"keep":true})));
    t.call("worker.keep",merge(k.clone(),json!({"keep":false})));
    assert!(t.call("worker.result",k.clone())["release_at"].is_null());
    fs::write(release, "").unwrap();
    t.reply(who, "さらに遅れて届いた出力");
    let rested=t.call("worker.result",k.clone());
    assert!(num(&rested["release_at"]) >= num(&rested["ended"])+120000);
    t.call("worker.keep",merge(k.clone(),json!({"keep":true})));
    assert!(t.call("worker.result",k)["release_at"].is_null());
    let show = t.call("orchestration.workerShow", json!({"dispatch":d}));
    assert_eq!(show["worker"]["state"], "failed");
    assert_eq!(show["worker"]["report"]["reportPath"], "test.md");
    assert_eq!(show["dispatches"][0]["summary"], "検算に失敗");
    let read = || t.call("orchestration.workerDockResult",json!({"party":c,"dispatch":d}));
    t.call("worker.ack",merge(key(&t.snapshot(),who),json!({"ack":true})));
    let before = read();
    assert_eq!(before["acknowledged"], true);
    assert_eq!(before["body"], "検算に失敗");
    t.send(who, "報告済みの会話を続ける");
    t.reply(who, "会話の続きだけ返します");
    assert_eq!(read(), before);
    let repeated = t.call(op, envelope(done, who,
        json!({"taskId":task,"dispatchId":d,"outcome":"failed","reportPath":"test.md"})));
    assert_eq!(repeated["duplicate"], true);
    assert_eq!(repeated["message"], report["message"]);
    let marker=t.root.join("pending-follow-up");
    let k=key(&t.snapshot(),who);
    t.call("worker.keep",merge(k,json!({"keep":false})));
    t.send(who,&format!("報告後の停止を確認\n{}\n{}",text(&task),marker.display()));
    until(|| marker.exists().then_some(()));
    let view=t.chat(who);
    let retained=find(&view["chats"],"id",who);
    let entry=find(&view["dispatches"],"worker",who);
    let turn=&view["workerTurn"];
    assert!(turn["generation"].is_string());
    let stop=json!({"chat":who,"botId":retained["bot"],"expectedEnvironment":view["environmentId"],
        "expectedRoot":view["root"],"expectedParent":entry["parent"],"dispatch":entry["id"],
        "settled":entry["settled"],"runningMessage":turn["message"],"workerTurn":turn});
    fs::remove_file(t.root.join("release-reply")).unwrap();
    let next=t.call("orchestration.workerStart",json!({"from":c,"task":task,"retryOf":d,"worktree":"current"}));
    fs::write(marker.with_extension("next"),"").unwrap();
    until(||marker.with_extension("denied").exists().then_some(()));
    let queued=t.call("chat.send",json!({"chat":who,"body":"旧担当の待機発言"}))["message"].take();
    assert_eq!(find(&t.chat(who)["messages"],"id",&queued)["delivery"],"queued");
    assert!(read()["release_at"].is_null());
    if cancel {
        let stopped=t.call("stop",stop.clone());
        assert_eq!(stopped["message"],turn["message"]);
        t.wait_for(who,"chats",|row|row["id"]==*who && row["pid"].is_null());
    } else {
        fs::remove_file(marker).unwrap();
        t.reply(who,"確認への返答");
    }
    t.reject("stop",stop);
    let rejected=t.wait_for(who,"messages",|row|row["id"]==queued && row["delivery"]=="failed");
    assert!(text(&rejected["error"]).contains("後続の試行"));
    assert_eq!(rejected["manual_stop"],0);
    let after=t.chat(who);
    let same=find(&after["chats"],"id",who);
    assert_eq!(same["address"],retained["address"]);
    assert_eq!(same["token"],retained["token"]);
    let input=find(&after["messages"],"id",&turn["message"]);
    assert_eq!(input["manual_stop"],if cancel {1} else {0});
    assert_eq!(input["delivery"],if cancel {"failed"} else {"sent"});
    let prior=read();
    for field in ["id","settlement","acknowledged","body","outcome","report_data"] {
        assert_eq!(prior[field],before[field],"{field}");
    }
    let delay=num(&prior["release_at"])-num(&rejected["finished"]);
    assert!((120000..=120500).contains(&delay),"{delay}");
    assert_eq!(find(&after["dispatches"],"worker",who)["release_at"],prior["release_at"]);
    let receipt=t.call(op,envelope(done,&next["chat"],json!({"taskId":task,"dispatchId":next["dispatchId"],"outcome":"succeeded"})));
    assert_eq!(receipt["settled"],true);
    fs::write(t.root.join("release-reply"),"").unwrap();
    t.reply(&next["chat"],"さらに遅れて届いた出力");
    assert_eq!(read()["settlement"],before["settlement"]);
    t.reject(
        op,
        envelope(
            done,
            who,
            json!({"taskId":task,"dispatchId":d,"outcome":"succeeded"}),
        ),
    );
}

fn standalone_project_automation(t: &Lab) {
    let id=t.call("automation.create",json!({"name":"Project","prompt":"report project status","workspace":t.repo,"agentId":"codex","workspaceMode":"existing","launchSetupPatch":{"choices":{"permissionMode":"ask"}},"rrule":"FREQ=DAILY;BYHOUR=9","dtstart":1,"enabled":false,"destination":{"selector":{"kind":"self"}}}))["job"].take();
    let chat = t.call("automation.runNow", json!({"id":id.to_string()}))["chat"].take();
    let result = t.wait_for(&chat, "executions", |e| {
        e["delivery"] == "sent" && e["job"] == id
    });
    assert_eq!(t.snapshot()["bots"], json!([]));
    assert!(
        text(&result["project_reply"]).contains("report project status"),
        "{result}"
    );
    let cwd: String = t
        .db()
        .query_row("SELECT cwd FROM chats WHERE id=?", [text(&chat)], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(json!(cwd), json!(t.repo));
    let mode: String = t
        .db()
        .query_row(
            "SELECT value FROM settings WHERE name='chat.permission/'||?",
            [text(&chat)],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mode, "ask");
}

fn scheduled_workspace_choices(t: &Lab) {
    let b =
        t.create_bot(json!({"agent":"claude","name":"試験","projectId":t.repo,"takingOver":true}));
    let c = &b["chat"];
    let owner = json!({"selector":{"kind":"self"}});
    let base = json!({"callerSessionId":c,"name":"照合","agentId":"claude","dtstart":1,"prompt":"照合する","rrule":"FREQ=DAILY;BYHOUR=9","enabled":false,"destination":owner});
    let work = json!({"workspace":t.repo,"workspaceMode":"existing","agentId":"claude","runContext":{"kind":"workspace-run","projectId":t.repo,"repoId":t.repo,"path":t.repo,"hostId":"local","projectHostSetupId":"local"}});
    let create = |p: V| t.call("automation.create", merge(base.clone(), p))["job"].take();
    let run = |id: &V| {
        t.call(
            "automation.runNow",
            json!({"id":id.to_string(),"expectedOwner":owner,"callerSessionId":c}),
        )["chat"]
            .take()
    };
    let show = |id: &V| {
        t.call(
            "automation.show",
            json!({"id":id.to_string(),"expectedOwner":owner}),
        )["automation"]
            .take()
    };
    let plan = merge(
        work.clone(),
        json!({"reuseSession":true,"launchSetupPatch":{"surface":"chat","choices":{"model":"demo-2","options":{"effort":"high"}}}}),
    );
    let j = create(plan);
    let saved = t.call("automation.show", json!({"id":j,"expectedOwner":owner}));
    assert_eq!(saved["owner"], owner);
    assert_eq!(saved["automation"]["launchSetup"]["surface"], "chat");
    assert_eq!(
        saved["automation"]["launchSetup"]["launchPreferences"]["model"],
        "demo-2"
    );
    let first = run(&j);
    assert_ne!(first, *c);
    let (_, chat) = t.reply(&first, "照合する");
    assert_eq!(chat["cwd"], json!(t.repo));
    assert_eq!(chat["model"], "demo-2");
    let conf = |key: &V| {
        t.db()
            .query_row(
                "select agent_effort from chats where id=?",
                [text(key)],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    assert_eq!(conf(&first), "high");
    assert_eq!(run(&j), first);
    t.reply(&first, "照合する");
    assert_eq!(show(&j)["launchPreferences"]["model"], "demo-2");
    t.call("automation.update",json!({"id":j,"callerSessionId":c,"expectedOwner":owner,"expectedWorkspaceMode":"existing","destination":owner,"updates":{"reuseSession":false,"launchSetupPatch":{"choices":{"model":"demo-3","options":{"effort":null}}}}}));
    let second = run(&j);
    assert_ne!(first, second);
    assert_eq!(t.reply(&second, "照合する").1["model"], "demo-3");
    let extra = create(merge(
        work.clone(),
        json!({"extraAgentArgs":"--model demo-4 --effort low"}),
    ));
    let third = run(&extra);
    assert_eq!(t.reply(&third, "照合する").1["model"], "demo-4");
    assert_eq!(conf(&third), "low");
    let new = json!({"repo":t.repo,"workspaceMode":"new_per_run","baseBranch":"HEAD","setupDecision":"skip","setupTrustHash":"old","agentId":"claude","reuseSession":false});
    let n = create(new.clone());
    let updated=t.call("automation.update",json!({"id":n.to_string(),"expectedOwner":owner,"callerSessionId":c,"destination":owner,"expectedWorkspaceMode":"new_per_run","updates":{"name":"照合の続き"}}));
    assert_eq!(updated["automation"]["name"], "照合の続き");
    let fresh = run(&n);
    let data = t.reply(&fresh, "照合する").1;
    assert_ne!(data["cwd"], json!(t.repo));
    assert!(Path::new(text(&data["cwd"])).join(".git").exists());
    for invalid in [
        merge(new, json!({"reuseSession":true})),
        merge(
            work.clone(),
            json!({"extraAgentArgs":"--model a --model b"}),
        ),
        merge(work.clone(), json!({"extraAgentArgs":"--version"})),
        merge(
            work.clone(),
            json!({"extraAgentArgs":"--model c","launchSetupPatch":{"surface":"chat"}}),
        ),
        merge(work, json!({"runContext":{"repoId":"other","path":"/tmp"}})),
    ] {
        t.reject("automation.create", merge(base.clone(), invalid));
    }
    let target = json!({"botId":b["bot"],"runsIn":"new","resultsTo":"owner","agentSetup":{"agent":"codex","launch":{"model":"chosen","options":{"effort":"medium"}}}});
    let q = create(json!({"bot":target,"agentId":"codex"}));
    let ch = run(&q);
    let chosen = t.reply(&ch, "照合する").1;
    assert_eq!(chosen["agent"], "codex");
    assert_eq!(chosen["model"], "chosen");
    assert_eq!(conf(&ch), "medium");
    t.reject(
        "automation.update",
        json!({"id":q,"updates":{"workspaceMode":"new_per_run"}}),
    );
    t.reject(
        "automation.create",
        merge(base.clone(), json!({"bot":target,"workspace":t.repo})),
    );
    let caller = create(
        json!({"bot":{"botId":b["bot"],"runsIn":"new","resultsTo":"owner"},"runsInDefault":true}),
    );
    assert_eq!(show(&caller)["bot"]["chat"]["sessionId"], *c);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let once = |name: &str, by: i64| json!({"name":name,"rrule":"FREQ=DAILY;BYHOUR=0;BYMINUTE=0","dtstart":253370764800000i64,"bot":{"botId":b["bot"],"runsIn":"chat","resultsTo":"owner"},"once":{"by":by},"waitInCallerChat":true});
    for bad in [
        once("過去", ms - 1),
        once("超過", ms + 366 * 86400000i64),
        merge(once("定期", ms + 86400000), json!({"dtstart":ms})),
    ] {
        t.reject("automation.create", merge(base.clone(), bad));
    }
    let wait = create(once("翌日", ms + 86400000));
    assert_eq!(show(&wait)["bot"]["chat"]["sessionId"], *c);
    let sooner = create(once("先に確認", ms + 3600000));
    let waits = || {
        let listing = t.call("bots.list", json!({}));
        let row = find(&listing["bots"], "id", &b["bot"]);
        assert!(row.get("firstRun").is_none() || row["firstRun"] == true);
        listing["waits"][text(&b["bot"])].clone()
    };
    let pending = json!([{"label":"先に確認","by":ms+3600000},{"label":"翌日","by":ms+86400000}]);
    assert_eq!(waits(), pending);
    let target = run(&sooner);
    t.reply(&target, "照合する");
    assert_eq!(waits(), pending);
    t.db()
        .execute(
            "UPDATE executions SET slot='once-test',status='skipped_precheck' WHERE job=?",
            [num(&sooner)],
        )
        .unwrap();
    assert_eq!(waits(), pending);
    t.db()
        .execute(
            "UPDATE executions SET status=NULL WHERE job=?",
            [num(&sooner)],
        )
        .unwrap();
    assert_eq!(waits(), json!([pending[1]]));
}

fn worker_in_existing_conversation(t: &Lab) {
    let a =
        t.create_bot(json!({"name":"依頼元","agent":"codex","takingOver":true,"project":t.repo}));
    let c = &a["chat"];
    let chat = t.call(
        "bots.session.start",
        json!({"botId":a["bot"],"title":"作業先"}),
    )["sessionId"]
        .take();
    let run = t.call(
        "orchestration.runCreate",
        json!({"from":c,"objective":"棚卸"}),
    )["run"]["id"]
        .take();
    let parent = t.call(
        "orchestration.taskCreate",
        json!({"callerTerminalHandle":c,"run":run,"spec":"集計"}),
    )["task"]["id"]
        .take();
    let origin = t.call(
        "bots.items.add",
        json!({"callerSessionId":c,"title":"発注"}),
    )["uid"]
        .take();
    let spec = json!({"from":c,"run":run,"terminal":chat,"spec":"棚卸を確認","taskTitle":"棚卸作業","comment":"箱数の照合","origin":format!("bot-item:{}",text(&origin)),"parent":parent,"deps":"[]","devMode":false});
    for key in [
        "taskDisplayName",
        "adoptTaskId",
        "crossStoreParent",
        "botOwner",
        "chatLineage",
        "on",
    ] {
        let v = match key {
            "chatLineage" => json!(true),
            "crossStoreParent" => {
                json!({"installationId":"foreign","workspaceKey":"a","instanceId":"b","botOwned":true})
            }
            "botOwner" => {
                json!({"installationId":"foreign","botId":a["bot"],"how":"new","placement":"current"})
            }
            _ => json!("foreign"),
        };
        t.reject(
            "orchestration.workerStart",
            merge(spec.clone(), json!({(key):v})),
        );
    }
    let new = t.call("orchestration.workerStart", spec);
    assert_eq!(new["chat"], chat);
    let d = &new["dispatchId"];
    assert_eq!(t.reply(&chat, "棚卸を確認").1["kind"], "worker");
    let work = t.call("bots.work.list", json!({"botId":a["bot"]}));
    let item = &work["items"][0];
    assert_eq!(item["dispatchId"], *d, "{work}");
    assert_eq!(item["chatId"], *c);
    assert_eq!(item["state"], "completed");
    let all = t.call(
        "orchestration.workerList",
        json!({"run":run,"paginate":true}),
    );
    let worker = &all["workers"][0];
    assert_eq!(worker["dispatchId"], *d);
    assert_eq!(worker["dispatchStatus"], "completed");
    assert_eq!(worker["workerState"], "succeeded");
    let projection = &worker["projection"];
    assert_eq!(projection["taskId"], new["taskId"]);
    assert_eq!(projection["parent"]["taskId"], parent);
    assert_eq!(projection["outcome"], "succeeded");
    assert_eq!(projection["provider"]["id"], item["agent"]);
    assert_eq!(projection["host"]["kind"], "local");
    t.reject(
        "orchestration.check",
        json!({"terminal":chat,"dispatch":d,"peek":true}),
    );
    let fleet = t.call(
        "orchestration.workerList",
        json!({"run":run,"terminalState":"active","paginate":true,"includeRemote":false}),
    );
    assert!(
        rows(&fleet["workers"])
            .iter()
            .all(|w| w["terminalState"] == "active")
    );
    let brief = t.call("orchestration.brief", json!({"dispatch":d,"devMode":false}));
    assert_eq!(brief["taskId"], new["taskId"]);
}

fn legacy_worker_question(t: &Lab) {
    let parent = t.parent("質問受付");
    let release = t.root.join("release-reply");
    let worker=t.call("orchestration.workerStart",json!({"from":parent,"spec":format!("外から報告の検証\n{}",release.display()),"worktree":"current"}));
    let from = &worker["chat"];
    let ask=t.call("orchestration.ask",json!({"from":from,"to":parent,"question":"数は？","manual":true,"compatibilityWindowsCommand":"orca-ide","compatibilityCliCommand":"orca-dev"}));
    let message = &ask["messageId"];
    assert_eq!(
        ask["legacyCompatibility"]["resumeCommand"],
        format!("orca-ide orchestration ask --resume {}", text(message))
    );
    t.call(
        "orchestration.reply",
        json!({"from":parent,"id":message,"body":"83"}),
    );
    let after = t.call(
        "orchestration.ask",
        json!({"from":from,"resume":message,"compatibilityCliCommand":"orca-dev","timeoutMs":100}),
    );
    assert_eq!(after["answer"], "83");
    let receipt = &after["legacyCompatibility"]["answerAcknowledgement"];
    assert_eq!(receipt["questionId"], *message);
    let p = json!({"compatibilityQuestionAck":receipt.to_string()});
    t.reject(
        "orchestration.check",
        merge(p.clone(), json!({"terminal":parent})),
    );
    t.reject("orchestration.check",json!({"terminal":from,"compatibilityQuestionAck":json!({"questionId":"0","answerMessageId":receipt["answerMessageId"]}).to_string()}));
    for duplicate in [false, true] {
        if duplicate {
            fs::write(&release, "").unwrap();
            t.reply(from, "さらに遅れて届いた出力");
        }
        let ack = t.call(
            "orchestration.check",
            merge(p.clone(), json!({"terminal":from})),
        );
        assert_eq!(ack["duplicate"], duplicate);
        assert_eq!(ack["acknowledged"][0], after["answerMessageId"]);
    }
    fs::write(release, "").unwrap();
}

fn answered_worker_after_restart(t: &Lab) {
    let c = t.parent("応答の復元");
    for allow in [true, false] {
        let i = t.add_job(&c, if allow { "承認" } else { "拒否" });
        let w = t.worker(&i, "ファイルの確認", "許可試験");
        let req = t.wait_for(&w, "approvals", |a| a["chat"] == w);
        let input = json!({"id":req["id"],"allow":allow});
        t.call("approval.answer", input.clone());
        if env::args().any(|s| s == "--runtime") {
            t.restart_runtime();
        }
        t.call("recover", json!({}));
        assert!(rows(&t.snapshot()["approvals"]).is_empty());
        t.reject("approval.answer", input);
        t.reply(
            &w,
            if allow {
                "今回だけ許可"
            } else {
                "拒否を確認"
            },
        );
        let record = t
            .db()
            .query_row(
                "SELECT state,answered_by FROM approvals WHERE id=?",
                [text(&req["id"])],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .unwrap();
        assert_eq!(record.0, if allow { "allowed" } else { "denied" });
        assert_eq!(record.1, "person");
        assert_eq!(
            t.db()
                .query_row(
                    "SELECT count(*) FROM messages WHERE chat=? AND role='agent'",
                    [text(&w)],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
    }
}

struct Chain {
    a: V,
    b: V,
    c: V,
    parent: i64,
    child: i64,
    marker: PathBuf,
}
impl Chain {
    fn start(t: &Lab, mode: &str) -> Self {
        let [a, b, c] =
            ["依頼元", "中継係", "再依頼先"].map(|name| t.call("bot.save", json!({"name":name})));
        if mode == "複数" {
            t.bot("先行担当");
        }
        let marker = t.root.join("complete-child");
        let ask=t.call("orchestration.ask",json!({"from":a["chat"],"to":b["chat"],"question":format!("再依頼して待機\n{mode}\n{}",marker.display()),"wait":false}));
        let parent = num(&ask["message"]);
        let child = until(|| {
            t.db().query_row("SELECT ch.id FROM request_children r JOIN messages ch ON ch.id=r.child JOIN messages p ON p.id=r.parent WHERE p.delivery='sent' AND r.parent=? AND ch.chat=?",
            rusqlite::params![parent,text(&c["chat"])],|r|r.get(0)).ok()
        });
        let flow = Self {
            a,
            b,
            c,
            parent,
            child,
            marker,
        };
        flow.pending(t);
        flow
    }
    fn count(&self, t: &Lab, role: &str) -> i64 {
        t.db()
            .query_row(
                "SELECT count(*) FROM messages WHERE reply_to=? AND chat=? AND role=?",
                rusqlite::params![self.parent, text(&self.a["chat"]), role],
                |r| r.get(0),
            )
            .unwrap()
    }
    fn pending(&self, t: &Lab) {
        assert_eq!(
            self.count(t, "answer") + self.count(t, "failure") + self.count(t, "notice"),
            0
        );
        assert_eq!(
            t.db()
                .query_row(
                    "SELECT outcome FROM messages WHERE id=?",
                    [self.parent],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            ""
        );
    }
    fn release(&self) {
        fs::write(&self.marker, "1").unwrap();
    }
    fn restart(&self, t: &Lab) {
        if env::args().any(|s| s == "--runtime") {
            t.restart_runtime();
        }
        t.call("recover", json!({}));
    }
}
fn delegated_question(t: &Lab) {
    let flow = Chain::start(t, "複数");
    t.wait_for(&flow.b["chat"], "messages", |m| {
        m["role"] == "answer" && m["delivery"] == "held"
    });
    flow.restart(t);
    flow.pending(t);
    flow.release();
    t.wait_for(&flow.a["chat"], "messages", |m| {
        m["role"] == "answer" && m["body"] == "集約結果を返します"
    });
    assert_eq!(flow.count(t, "answer"), 1);
    assert_eq!(flow.count(t, "notice") + flow.count(t, "failure"), 0);
}

fn delegated_held_handover(t: &Lab) {
    let flow = Chain::start(t, "複数");
    t.wait_for(&flow.b["chat"], "messages", |m| {
        m["role"] == "answer" && m["delivery"] == "held"
    });
    let new = t.call(
        "bots.chat.reset",
        json!({"botId":flow.b["bot"],"callerSessionId":flow.b["chat"]}),
    )["sessionId"]
        .take();
    flow.pending(t);
    flow.release();
    t.wait_for(&flow.a["chat"], "messages", |m| {
        m["role"] == "answer" && m["source"] == new && m["body"] == "集約結果を返します"
    });
    assert_eq!(flow.count(t, "answer"), 1);
    assert_eq!(flow.count(t, "notice"), 0);
}
fn delegated_after_check(t: &Lab) {
    let [a, b, c] = ["依頼者", "中継係", "再依頼先"].map(|name| t.bot(name));
    let marker = t.root.join("complete-child");
    let m = t.call(
        "orchestration.ask",
        json!({"from":a,"to":b,"manual":true,"wait":false,"question":"再依頼して待機\n受信箱"}),
    );
    t.send(&b, &format!("受け取って再依頼\n{}", marker.display()));
    t.wait_for(&c, "messages", |q| q["delivery"] == "running");
    assert!(
        t.db()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM request_children WHERE parent=?)",
                [num(&m["message"])],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
    );
    fs::write(&marker, "1").unwrap();
    t.wait_for(&a, "messages", |r| {
        r["role"] == "answer" && r["reply_to"] == m["message"] && r["body"] == "集約結果を返します"
    });
}
fn delegated_unanswered(t: &Lab) {
    let flow = Chain::start(t, "無回答");
    flow.restart(t);
    flow.pending(t);
    flow.release();
    t.wait_for(&flow.a["chat"], "messages", |m| {
        m["purpose"] == "unanswered" && m["reply_to"] == flow.parent
    });
    flow.restart(t);
    assert_eq!(flow.count(t, "notice"), 1);
    assert_eq!(flow.count(t, "failure"), 0);
    let data = json!({"chat":flow.b["chat"],"message":flow.parent,"body":"遅れて確定しました"});
    t.call("orchestration.reply", data.clone());
    t.call("orchestration.reply", data);
    assert_eq!(flow.count(t, "answer"), 1);
    assert_eq!(
        t.db()
            .query_row(
                "SELECT outcome FROM messages WHERE id=?",
                [flow.parent],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "answered"
    );
}
fn delegated_waiting_owner(t: &Lab) {
    let flow = Chain::start(t, "確認");
    t.wait_for(&flow.b["chat"], "messages", |m| {
        m["purpose"] == "awaiting_owner" && m["reply_to"] == flow.child && m["delivery"] == "sent"
    });
    flow.pending(t);
    flow.restart(t);
    flow.pending(t);
    let q = t.wait_for(&flow.c["chat"], "questions", |q| {
        q["origin"] == flow.c["chat"]
    });
    t.call(
        "item.answer",
        json!({"item":q["item"],"answers":{(q["id"].to_string()):"続行"}}),
    );
    t.wait_for(&flow.a["chat"], "messages", |m| {
        m["role"] == "answer" && m["body"] == "集約結果を返します"
    });
    assert_eq!(flow.count(t, "answer"), 1);
    assert_eq!(flow.count(t, "notice"), 0);
    assert_eq!(flow.count(t, "failure"), 0);
}

fn delegated_deleted(t: &Lab) {
    let flow = Chain::start(t, "確認");
    t.wait_for(&flow.b["chat"], "messages", |m| {
        m["purpose"] == "awaiting_owner" && m["reply_to"] == flow.child && m["delivery"] == "sent"
    });
    t.clean(
        "bots.delete",
        json!({"botId":flow.c["bot"],"deleteFolder":false}),
    );
    t.wait_for(&flow.a["chat"], "messages", |m| {
        m["purpose"] == "unanswered" && m["reply_to"] == flow.parent
    });
    flow.restart(t);
    assert_eq!(flow.count(t, "notice"), 1);
}

fn delegated_handover(t: &Lab) {
    let flow = Chain::start(t, "引継");
    let new = t.call(
        "bots.chat.reset",
        json!({"botId":flow.b["bot"],"callerSessionId":flow.b["chat"]}),
    )["sessionId"]
        .take();
    let from = t
        .db()
        .query_row(
            "SELECT source FROM messages WHERE id=?",
            [flow.child],
            |r| r.get::<_, String>(0),
        )
        .unwrap();
    assert_eq!(from, text(&new));
    flow.pending(t);
    flow.release();
    t.wait_for(&flow.a["chat"], "messages", |m| {
        m["role"] == "answer" && m["source"] == new && m["body"] == "集約結果を返します"
    });
    assert_eq!(flow.count(t, "answer"), 1);
    assert_eq!(flow.count(t, "notice"), 0);
}

fn mod_settings(t: &Lab) {
    use github::*;
    let set = |feature: &str, enabled: bool| {
        t.call(
            "mods.setEnabled",
            json!({"feature":feature,"enabled":enabled}),
        )
    };
    let b = setup(t);
    link(t, &b, true);
    t.reject(
        "mods.setEnabled",
        json!({"feature":"github","enabled":"false"}),
    );
    t.reject(
        "mods.setEnabled",
        json!({"feature":"unknown","enabled":true}),
    );
    let flags = set("bots", false);
    assert_eq!(
        flags["features"],
        json!({"bots":false,"automations":true,"github":true})
    );
    assert_eq!(
        t.call("snapshot", json!({"rail":true}))["features"],
        flags["features"]
    );
    assert!(t.call("bots.github.tasks", json!({"repo":"one/demo"}))["tasks"].is_array());
    t.reject(
        "bots.github.send",
        json!({"botId":b["bot"],"url":"https://github.com/one/demo/pull/4","request":"stopped"}),
    );
    t.reject("bots.github.sync", json!({}));
    t.reject("chat.send", json!({"chat":b["chat"],"body":"disabled"}));
    set("bots", true);
    set("github", false);
    t.reject("bots.github.state", json!({}));
    t.reject("bots.github.tasks", json!({"repo":"one/demo"}));
    t.reject("bots.github.sync", json!({}));
    assert_eq!(
        t.call("bots.connectors.inventory", json!({}))["links"][0]["total"],
        1
    );
    set("github", true);
    set("automations", false);
    feed(t, "comments", json!([comment(701, 101, false)]));
    assert_eq!(t.call("bots.github.sync", json!({}))["received"], 1);
    assert_eq!(inbox(t)[0]["state"], "pending");
    assert_eq!(
        t.call("bots.github.state", json!({}))["value"]["routes"][0]["auto_run"],
        1
    );
    assert_eq!(
        set("automations", true)["features"],
        json!({"bots":true,"automations":true,"github":true})
    );
    assert_eq!(inbox(t)[0]["state"], "pending");
}
fn connector_settings(t: &Lab) {
    let inventory = || t.call("bots.connectors.inventory", json!({}));
    let initial_id = inventory()["environmentId"].take();
    assert_eq!(text(&initial_id).len(), 32);
    assert_eq!(initial_id, t.db().query_row("SELECT id FROM pod_identity", [], |r| r.get::<_,String>(0)).unwrap());
    let wsl = cfg!(target_os="linux") && fs::read_to_string("/proc/sys/kernel/osrelease")
        .is_ok_and(|release| release.to_ascii_lowercase().contains("microsoft"));
    #[cfg(windows)]
    let root = t.home.clone();
    #[cfg(not(windows))]
    let root = t.home.canonicalize().unwrap();
    assert_eq!(
        inventory(),
        json!({"environmentId":initial_id,"bots":[],"accounts":[],"links":[],"schedules":[],"servers":[],
            "root":root,"wslHost":wsl,"groupBindingProtocol":1,"createProtocol":1,
            "workDefaults":{"codeWork":"workers","questions":"needs-you"},
            "features":{"bots":true,"automations":true,"github":true}})
    );
    let a = github::setup(t);
    let b = t.call("bot.save", json!({"name":"Rio"}));
    let initial = inventory();
    assert_eq!(initial["bots"].as_array().unwrap().len(), 2);
    assert_eq!(initial["accounts"], json!([]));
    let editor = t.call(
        "profile",
        json!({"bot":a["bot"],"toolSummary":true,"editor":true}),
    );
    assert!(editor["choices"]["agents"].is_array());
    assert!(editor["folders"].is_array());
    assert!(editor.get("tools").is_none());
    let gh = github::link(t, &a, false);
    for dest in ["team-one", "team-two"] {
        t.call("bots.connectors.link", json!({"botId":b["bot"],"mod":"pod-test","externalId":dest,"label":"Private destination"}));
    }
    let set = |bot: &V| json!({"userId":"101","botId":bot});
    t.reject("bots.github.setDefaultBot", set(&b["bot"]));
    t.call("bots.github.setDefaultBot", set(&a["bot"]));
    let data = inventory();
    assert_eq!(data["root"], json!(root));
    assert_eq!(data["environmentId"], initial_id);
    assert!(data["connectionRevisions"]["101"].is_string());
    assert_eq!(data["connectionRevisions"],inventory()["connectionRevisions"]);
    let db = t.db();
    let routes: i64 = db.query_row("SELECT count(*) FROM github_routes WHERE bot=?", [text(&a["bot"])], |r| r.get(0)).unwrap();
    let links: i64 = db.query_row("SELECT count(*) FROM settings WHERE name GLOB 'connector/*'
        AND json_extract(value,'$.mod')='pod-test' AND json_extract(value,'$.botId')=?",
        [text(&b["bot"])], |r| r.get(0)).unwrap();
    assert_eq!((routes,links),(1,2));
    drop(db);
    assert_eq!(
        data["accounts"],
        json!([{"login":"alice","userId":"101","defaultBotId":a["bot"]}])
    );
    assert_eq!(
        data["links"],
        json!([
            {"mod":"github","userId":"101","botId":a["bot"],"total":1,"errors":0},
            {"mod":"pod-test","userId":null,"botId":b["bot"],"total":2,"errors":0}
        ])
    );
    for private in [
        "Private destination",
        "team-one",
        "one/demo",
        "members",
        "tools",
    ] {
        assert!(!data.to_string().contains(private));
    }
    let local = || t.call("bots.github.state", json!({"includeLocal":true}))["value"].clone();
    for flag in ["signed-out", "expired", "offline"] {
        github::feed(t, flag, json!(true));
        for (op, input) in [
            ("bots.github.state", json!({})),
            ("bots.github.unlink", json!({})),
            ("bots.github.setDefaultBot", json!({"botId":a["bot"]})),
            ("bots.github.users", json!({"query":"bob"})),
        ] {
            if flag == "offline" {
                t.reject(op, input);
            } else {
                assert_eq!(t.call(op, input), json!({"ok":false,"error":"signed_out"}));
            }
        }
        t.reject("bots.github.setDefaultBot", json!({}));
        t.reject("bots.github.users", json!({}));
        let saved = local();
        assert!(saved["current"].is_null());
        assert_eq!(saved["routes"][0]["repo"], "one/demo");
        if flag == "offline" {
            assert!(saved.get("gh").is_none());
        } else {
            assert_eq!(saved["gh"], "signed-out");
        }
        assert_eq!(inventory(), data);
        fs::remove_file(t.home.join(flag)).unwrap();
    }
    assert_eq!(local()["current"]["userId"], "101");
    t.call("bots.github.setDefaultBot", set(&V::Null));
    assert!(inventory()["accounts"][0]["defaultBotId"].is_null());
    t.call(
        "bots.github.remove",
        json!({"userId":"101","botId":a["bot"],"route":gh["route"]}),
    );
    let detached = inventory();
    assert_eq!(detached["accounts"][0]["userId"], "101");
    assert_eq!(detached["links"], json!([data["links"][1]]));
    t.call("bots.github.unlink", json!({"userId":"101"}));
    assert_eq!(inventory()["accounts"], json!([]));
    assert_eq!(inventory()["links"], detached["links"]);
}

fn connectors(t: &Lab) {
    let a = github::setup(t);
    let b = t.call("bot.save", json!({"name":"Rio"}));
    let list = |bot: &V| t.call("bots.connectors.list", json!({"botId":bot}))["links"].take();
    assert_eq!(list(&a["bot"]), json!([]));
    github::link(t, &a, false);
    let gh = list(&a["bot"])[0].take();
    assert_eq!(gh["label"], "one/demo");
    let unlink = |id: &V| json!({"botId":id,"userId":gh["userId"],"route":gh["route"]});
    t.reject("bots.github.remove", unlink(&b["bot"]));
    let link = |id: &V| json!({"botId":id,"mod":"pod-test","externalId":"team-1","label":"テスト","token":"not-stored"});
    for invalid in ["github", "../bad", "bots", "", "pod.test"] {
        let mut p = link(&a["bot"]);
        p["mod"] = json!(invalid);
        t.reject("bots.connectors.link", p);
    }
    let first = t.call("bots.connectors.link", link(&a["bot"]))["link"].take();
    assert_eq!(
        first,
        t.call("bots.connectors.link", link(&a["bot"]))["link"]
    );
    let second = t.call("bots.connectors.link", link(&b["bot"]))["link"].take();
    assert_ne!(first["id"], second["id"]);
    assert_eq!(list(&b["bot"]), json!([second]));
    assert!(!list(&a["bot"]).to_string().contains("not-stored"));
    assert_eq!(list(&a["bot"]), json!([gh, first]));
    for bot in [&a, &b] {
        let j=t.call("job.add",json!({"chat":bot["chat"],"title":"Alert","at":"pod-test.ready","days":"event","prompt":"Review"}));
        t.call("job.toggle", j);
    }
    let mut event = json!({"botId":a["bot"],"mod":"pod-test","id":first["id"],"event":"ready","key":"k-1","body":"Input"});
    assert_eq!(t.call("bots.connectors.emit", event.clone())["queued"], 1);
    assert_eq!(t.call("bots.connectors.emit", event.clone())["queued"], 0);
    let sent_to_b: i64 = t
        .db()
        .query_row(
            "SELECT count(*) FROM executions e JOIN schedules s ON s.id=e.job WHERE s.chat=?",
            [text(&b["chat"])],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sent_to_b, 0);
    event["botId"] = b["bot"].clone();
    t.reject("bots.connectors.emit", event.clone());
    t.reject("bots.connectors.remove", event.clone());
    event["botId"] = a["bot"].clone();
    t.call("bots.connectors.remove", event.clone());
    event["key"] = json!("k-2");
    t.reject("bots.connectors.emit", event);
    assert_eq!(list(&a["bot"]), json!([gh]));
    t.call("bots.github.remove", unlink(&a["bot"]));
    assert_eq!(list(&a["bot"]), json!([]));
    assert_eq!(list(&b["bot"]), json!([second]));
}

fn github_owner_access(t:&Lab) {
    use github::*;
    let b=setup(t);
    feed(t,"old-cli",json!(true));
    let local=t.call("bots.github.local",json!({}));
    assert_eq!(local,json!({"gh":"signed-in"}));
    let bot=&b["bot"];
    let access=json!({"botId":bot,"userId":"101","repo":"one/demo"});
    for (status,message,expected) in [(403,"IP allow list","ip_blocked"),(403,"Forbidden","forbidden"),
        (404,"Not Found","not_visible")] {
        feed(t,"denied",json!({"status":status,"message":message}));
        assert_eq!(t.call("bots.github.access",access.clone())["status"],expected);
    }
    fs::remove_file(t.home.join("denied")).unwrap();
    assert_eq!(t.call("bots.github.access",access)["installations"][0]["installationId"],"123");
    t.reject("bots.github.access",json!({"botId":bot,"userId":"202","repo":"one/demo"}));
    t.reject("bots.github.link",json!({"botId":bot,"repo":"one/demo","userId":"101","handle":"m","expectedRepository":"1"}));
    assert_eq!(t.call("bots.connectors.list",json!({"botId":bot}))["links"],json!([]));
    for source in ["discord","linear"] {
        let input=json!({"botId":bot,"mod":source,"externalId":"team","label":"Team"});
        let row=t.call("bots.connectors.link",input.clone());
        let remove=json!({"botId":bot,"source":source,"id":"team","expectedLink":row["link"]["id"],"on":false});
        let mut on=remove.clone();on["on"]=json!(true);
        t.reject("bots.connection.set",on);
        t.call("bots.connection.set",remove.clone());
        t.call("bots.connection.set",remove.clone());
        t.call("bots.connectors.link",input);
        t.reject("bots.connection.set",remove);
    }
    let route=link(t,&b,true);
    let state=t.call("bots.github.state",json!({"includeLocal":true}));
    assert_eq!(state["value"]["memberLimit"],50);
    assert!(!state.to_string().contains("fixture-authenticated"));
    let saved=json!({"id":route["route"],"repoId":"123","handle":"mina",
        "autoRun":1,"autoPost":1,"enabled":1,"members":[{"userId":"202","login":"bob"}]});
    let mut p=json!({"userId":"101","botId":bot,"repo":"one/demo","handle":"mina",
        "requesterOnly":true,"expectedRoute":saved,"members":[]});
    t.call("bots.github.link",p.clone());
    t.reject("bots.github.link",p.clone());
    p.as_object_mut().unwrap().remove("members");
    p["addMembers"]=saved["members"].clone();
    p["expectedRoute"]["members"]=json!([]);
    let restored=t.call("bots.github.link",p.clone());
    assert_eq!(restored["members"],saved["members"]);
    assert_eq!(t.call("bots.github.link",p.clone()),restored);
    feed(t,"switched",json!(true));
    t.reject("bots.github.link",p);
    fs::remove_file(t.home.join("switched")).unwrap();
    let off=json!({"source":"github","botId":bot,"id":"123","on":false,
        "expectedPartial":false,"expectedRoute":route["route"],"userId":"101"});
    let mut wrong=off.clone();
    wrong["expectedEnvironment"]=json!("another");
    t.reject("bots.connection.set",wrong);
    assert_eq!(t.call("bots.github.state",json!({"sharedBotId":bot}))["value"]["installations"][0]["installationId"],"123");
    t.call("bots.connection.set",off);
    t.reject("bots.github.setDefaultBot",json!({"botId":bot,"userId":"101"}));
    t.call("bots.connection.set",json!({"botId":bot,"id":"123","source":"github","on":true}));
    let r=t.call("bots.github.state",json!({}))["value"]["routes"][0].clone();
    assert_eq!(r["members"],json!([]));
    assert_eq!(r["auto_run"],0);
    assert_eq!(r["auto_post"],0);
    assert!(!t.home.join("posts").exists());
}

fn github_offer_card(t:&Lab) {
    use github::*;
    let b=setup(t);
    t.reject("bots.connector.offer",json!({"callerSessionId":b["chat"],"source":"github"}));
    for connected in [false,true] {
        if connected {link(t,&b,false);}
        for signed_out in [false,true] {
            if signed_out {feed(t,"signed-out",json!(true));}
            let chat=t.call("chat.new",json!({"bot":b["bot"],"title":"GitHub"}))["chat"].take();
            t.send(&chat,"連携カードを検査");
            let (data,_)=t.reply(&chat,"連携カードの検査完了");
            let cards=rows(&data["messages"]).iter().filter(|m|m["chat"]==chat && m["purpose"]=="connector-offer").collect::<Vec<_>>();
            assert_eq!(cards.len(),2);
            let mut expected=json!({"botId":b["bot"],"source":"github"});
            if connected && signed_out {expected["signIn"]=json!(true);}
            else {
                expected["workspace"]=json!("One_Org");
                if connected {expected["addAccess"]=json!(true);}
            }
            assert_eq!(cards[0]["card"]["connectorOffer"],expected);
            assert!(cards[1]["card"]["connectorOffer"].get("workspace").is_none());
            let links=t.call("bots.connectors.list",json!({"botId":b["bot"]}));
            assert_eq!(rows(&links["links"]).len(),usize::from(connected));
            if signed_out {fs::remove_file(t.home.join("signed-out")).unwrap();}
        }
    }
}

fn github_requester_cursor(t:&Lab) {
    use github::*;
    let b=setup(t);
    let route=link(t,&b,false);
    let db=t.db();
    db.execute("UPDATE github_routes SET created=strftime('%Y-%m-%dT%H:%M:%SZ','now','-2 minutes'),
        since=strftime('%Y-%m-%dT%H:%M:%SZ','now','-2 minutes'),next_check=777",[]).unwrap();
    let cursor=||db.query_row("SELECT created,since,next_check FROM github_routes",[],
        |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).unwrap();
    let before=cursor();
    let time:String=db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ','now','-1 minute')",[],|r|r.get(0)).unwrap();
    feed(t,"renamed",json!(true));
    let mut entry=comment(801,101,false);
    entry["updated_at"]=json!(time);
    entry["created_at"]=json!(time);
    feed(t,"comments",json!([entry]));
    let saved=json!({"id":route["route"],"repoId":"123","handle":"mina",
        "autoRun":0,"autoPost":0,"enabled":1,"members":[{"userId":"202","login":"bob"}]});
    t.call("bots.github.link",json!({"botId":b["bot"],"repo":"one/demo","handle":"mina","userId":"101",
        "expectedRoute":saved,"members":[],"autoRun":false,"autoPost":false}));
    assert_eq!(cursor(),before);
    let links=t.call("bots.connectors.list",json!({"botId":b["bot"]}));
    let state=t.call("bots.github.state",json!({"includeLocal":true}));
    assert_eq!(links["links"][0]["login"],"renamed");
    assert_eq!(state["value"]["accounts"][0]["login"],"renamed");
    assert_eq!(state["value"]["current"]["login"],"renamed");
    assert_eq!(state["value"]["account"]["userId"],"101");
    assert_eq!(cursor(),before);
    assert_eq!(t.call("bots.github.sync",json!({}))["received"],1);
    assert_eq!(t.call("bots.github.sync",json!({}))["received"],0);
    assert_eq!(rows(&inbox(t)).len(),1);
}

fn github_handoff(t: &Lab) {
    let b = github::setup(t);
    let tasks = t.call("bots.github.tasks", json!({"repo":"one/demo"}));
    let project = t.call("bots.github.tasks", json!({"owner":"one","project":3}));
    let url = &tasks["tasks"][0]["url"];
    assert_eq!(project["tasks"][0]["url"], *url);
    assert_eq!(project["tasks"][0]["pr"], true);
    let p = json!({"botId":b["bot"],"url":url,"note":"   Check this   ","request":"send-once"});
    let sent = t.call("bots.github.send", p.clone());
    let (data, _) = t.reply(&sent["chat"], "新規");
    assert_eq!(
        data["messages"][0]["body"],
        "https://github.com/one/demo/pull/4\n\nCheck this"
    );
    assert_eq!(t.call("bots.github.send", p)["chat"], sent["chat"]);
    assert_ne!(sent["chat"], b["chat"]);
    t.reject(
        "bots.github.send",
        json!({"botId":b["bot"],"url":"https://other.com/a/b/pull/4","request":"send-twice"}),
    );
    t.reject("bots.github.tasks", json!({"repo":"--help"}));
    assert!(!t.home.join("posts").exists());
}

fn github_comments(t: &Lab) {
    use github::*;
    let b = setup(t);
    link(t, &b, false);
    t.call(
        "bots.github.setDefaultBot",
        json!({"userId":"101","botId":b["bot"]}),
    );
    let mut m = comment(1, 101, false);
    m["body"] = json!("@herdr-pod: Check tests");
    feed(t, "comments", json!([m, m, comment(2, 999, false)]));
    feed(t, "reviews", json!([comment(3, 202, true)]));
    assert_eq!(t.call("bots.github.sync", json!({}))["received"], 2);
    assert_eq!(t.call("bots.github.sync", json!({}))["received"], 0);
    let rows = inbox(t);
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert_eq!(rows[0]["thread"], 42);
    assert_eq!(rows[0]["state"], "pending");
    let id = json!({"id":rows[0]["id"]});
    let first = t.call("bots.github.dispatch", id.clone());
    t.reject("bots.github.dispatch", id);
    t.reply(&first["chat"], "新規");
    let r = reply(&rows[0]);
    for (field, val) in [
        ("repo", json!("one/new")),
        ("confirm", json!(false)),
        ("body", json!("Bearer notarealcredential")),
    ] {
        let mut req = r.clone();
        req[field] = val;
        t.reject("bots.github.reply", req);
    }
    for flag in ["switched", "moved"] {
        feed(t, flag, json!(true));
        t.reject("bots.github.reply", r.clone());
        fs::remove_file(t.home.join(flag)).unwrap();
    }
    assert!(!t.home.join("posts").exists());
    feed(t, "drop-response", json!(true));
    t.reject("bots.github.reply", r.clone());
    assert_eq!(inbox(t)[0]["state"], "posting");
    fs::remove_file(t.home.join("drop-response")).unwrap();
    t.call("bots.github.reply", r.clone());
    t.reject("bots.github.reply", r);
    let posts: V = serde_json::from_slice(&fs::read(t.home.join("posts")).unwrap()).unwrap();
    assert_eq!(posts.as_array().unwrap().len(), 1);
    assert_eq!(
        posts[0]["path"],
        "repos/one/demo/pulls/4/comments/42/replies"
    );
    feed(t, "reviews", json!([comment(4, 202, true)]));
    t.call("bots.github.sync", json!({}));
    let again = t.call("bots.github.dispatch", json!({"id":inbox(t)[0]["id"]}));
    assert_eq!(again["chat"], first["chat"]);
    let route = inbox(t)[0]["route"].clone();
    t.call("bots.github.remove", json!({"userId":"101","route":route}));
    assert_eq!(inbox(t), json!([]));
    link(t, &b, false);
    for enabled in [false, false, true] {
        let result = t.call(
            "bots.connection.set",
            json!({"botId":b["bot"],"source":"github","id":"123","on":enabled}),
        );
        assert_eq!(result["bot"]["id"], b["bot"]);
    }
    t.reject(
        "bots.connection.set",
        json!({"botId":b["bot"],"source":"github","id":"999","on":false}),
    );
    assert!(t.call("bots.github.state", json!({}))["value"]["defaultBotId"].is_null());
    t.call("bots.github.unlink", json!({"userId":"101"}));
    assert_eq!(
        t.call("bots.github.state", json!({}))["value"]["accounts"],
        json!([])
    );
    assert!(t.chat(&first["chat"])["messages"].is_array());
}

fn github_shared_thread_context(t: &Lab) {
    use github::*;
    let b = setup(t);
    link(t, &b, false);
    let sibling = t.call("chat.new", json!({"bot":b["bot"],"title":"OWNER-PRIVATE-SIBLING"}))["chat"].take();
    t.send(&sibling, "OWNER-PRIVATE-SIBLING");
    t.reply(&sibling, "OWNER-PRIVATE-SIBLING");
    let external = |number, body| {
        let mut post = comment(number,202,true);
        post["body"] = json!(format!("@herdr-pod mina {body}"));
        feed(t, "reviews", json!([post]));
        t.call("bots.github.sync", json!({}));
        t.call("bots.github.dispatch",json!({"id":inbox(t)[0]["id"]}))
    };
    let first = external(701, "GITHUB-SCOPE-FIRST");
    let chat = &first["chat"];
    let expect = |mid: &V, answer: &str| {
        t.wait_for(chat, "messages", |m| m["role"] == "agent" && m["reply_to"] == *mid && m["body"] == answer);
        t.reply(chat, answer);
    };
    expect(&first["message"], "scope fresh");
    t.reject("orchestration.workerStart",json!({"from":b["chat"],"terminal":chat,"spec":"GitHub 会話の委任は禁止"}));
    assert_eq!(find(&t.chat(chat)["chats"], "id", chat)["kind"],"chat");
    let ask = t.add_job(chat, "OWNER-PRIVATE-QUESTION");
    t.call("item.ask", json!({"item":ask,"reason":"OWNER-PRIVATE-QUESTION",
        "questions":[{"prompt":"OWNER-PRIVATE-QUESTION","options":["A","B"]}]}));
    // Simulate upgrading an existing conversation whose provider was opened
    // before shared-thread scoping. Its old session must not be resumed.
    t.db().execute("DELETE FROM settings WHERE name='chat.github-context/'||?", [text(chat)]).unwrap();
    let owner = t.call("chat.send",json!({"chat":chat,"body":"GITHUB-SCOPE-OWNER"}));
    expect(&owner["message"], "scope fresh");
    let second = external(702, "/compact GITHUB-SCOPE-NEXT");
    assert_eq!(second["chat"], *chat);
    expect(&second["message"], "scope resumed");
    let compact = t.call("chat.send",json!({"chat":chat,"body":"/compact"}));
    expect(&compact["message"], "会話のコンテキストを要約しました。");
    // A database from before the restriction could contain a converted
    // thread. Delivery must allocate a different conversation for it.
    t.db().execute("UPDATE chats SET kind='worker' WHERE id=?", [text(chat)]).unwrap();
    let new = external(703, "GITHUB-SCOPE-REPLACEMENT");
    assert_ne!(new["chat"], *chat);
    t.reply(&new["chat"], "scope fresh");
    assert!(!t.home.join("posts").exists());
}

fn github_switch_discards_legacy_session(t: &Lab) {
    use github::*;
    let b = setup(t);
    link(t, &b, false);
    let mut post = comment(711,202,true);
    post["body"] = json!("@herdr-pod mina GITHUB-SCOPE-SWITCH");
    feed(t, "reviews", json!([post]));
    t.call("bots.github.sync", json!({}));
    let first = t.call("bots.github.dispatch",json!({"id":inbox(t)[0]["id"]}));
    let chat = &first["chat"];
    t.reply(chat,"scope fresh");
    let switch = |to: &str| {
        let (agent, model, effort) = t.db().query_row("SELECT agent,model,agent_effort FROM chats WHERE id=?",
            [text(chat)], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?))).unwrap();
        t.call("chat.configure",json!({"chat":chat,"agent":to,"model":"","effort":"",
            "expected":{"bot":b["bot"],"revision":t.profile(&b["bot"])["revision"],
                "agent":agent,"model":model,"effort":effort,"permission":null}}));
    };
    switch("claude");
    let key = format!("chat.provider/{}",text(chat));
    let saved: Option<String> = t.db().query_row("SELECT json_extract(value,'$.session') FROM settings WHERE name=?", [&key], |r| r.get(0)).unwrap();
    assert!(saved.is_none());
    // Recreate the deferred handoff record left by an older release, before
    // its classification had cleared any private context.
    t.db().execute("UPDATE settings SET value=json_set(value,'$.session','codex-session') WHERE name=?", [&key]).unwrap();
    t.db().execute("UPDATE settings SET value='1' WHERE name='chat.github-context/'||?", [text(chat)]).unwrap();
    let home = t.profile(&b["bot"]);
    let stop = path(&home["home"]).join(".fail-claude-open");
    fs::write(&stop, "").unwrap();
    let failed = t.call("chat.send",json!({"chat":chat,"body":"GITHUB-SCOPE-FAILED-OPEN"}));
    t.wait_for(chat,"messages",|m| m["id"]==failed["message"] && m["delivery"]=="failed");
    fs::remove_file(stop).unwrap();
    let saved: i64 = t.db().query_row("SELECT count(*) FROM settings WHERE name=?", [&key], |r| r.get(0)).unwrap();
    assert_eq!(saved,0);
    switch("codex");
    let active: Option<String> = t.db().query_row("SELECT session FROM chats WHERE id=?", [text(chat)], |r| r.get(0)).unwrap();
    assert!(active.is_none());
    let fresh = t.call("chat.send",json!({"chat":chat,"body":"GITHUB-SCOPE-NOT-RESUMED"}));
    t.wait_for(chat,"messages",|m| m["reply_to"]==fresh["message"] && m["body"]=="scope fresh");
    assert!(!t.home.join("posts").exists());
}

fn github_legacy_queued_input_does_not_fail_worker(t: &Lab) {
    let bot = t.call("bot.save", json!({"name":"旧版の委任","project":t.repo}));
    let parent = &bot["chat"];
    let item = t.add_job(parent, "既存の仕事");
    let worker = t.worker(&item, "報告済みの担当", "以前の完了報告");
    let (snapshot, _) = t.reply(&worker, "以前の完了報告");
    let dispatch = key(&snapshot, &worker);
    t.call("worker.keep", merge(dispatch, json!({"keep":true})));
    let orphan = t.call("chat.new", json!({"bot":bot["bot"],"title":"委任記録なし"}))["chat"].take();
    t.call("mods.setEnabled", json!({"feature":"automations","enabled":false}));
    let db = t.db();
    db.execute("UPDATE chats SET kind='worker',parent=? WHERE id=?", [text(parent),text(&orphan)]).unwrap();
    let snapshot = || -> (String,String,i64,i64,i64) {
        db.query_row(
            "SELECT d.state,d.summary,d.settled,
                    (SELECT count(*) FROM events e WHERE e.item=d.item),
                    (SELECT count(*) FROM messages m WHERE m.chat=d.parent AND m.source=d.worker
                         AND m.role IN ('report','failure','notice'))
             FROM dispatches d WHERE d.worker=? ORDER BY d.id DESC LIMIT 1",
             [text(&worker)], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
        ).unwrap()
    };
    let before = snapshot();
    assert_eq!(before.0, "reported");
    assert!(before.1.contains("以前の完了報告"));

    // Current GitHub delivery rejects these targets before enqueueing. Seed
    // precisely the old queue row, then let hc run its ordinary claim loop.
    let queue = |chat: &V, role: &str, purpose: &str, body: &str| {
        db.execute("INSERT INTO messages(chat,role,purpose,body,created,delivery)
                    VALUES(?,?,?,?,0,'queued')", [text(chat),role,purpose,body]).unwrap();
        let id = db.last_insert_rowid();
        db.execute("UPDATE messages SET root=id WHERE id=?", [id]).unwrap();
        json!(id)
    };
    for target in [&worker, &orphan] {
        let wrong = queue(target,"owner","github","旧版で待機中の外部投稿");
        let held = queue(target,"automation","","別に待機中の入力");
        t.call("wake",json!({"chat":target}));
        let failed = t.wait_for(target,"messages",|m| m["id"] == wrong && m["delivery"] == "failed");
        assert_eq!(failed["error"], "GitHub の依頼には専用の会話が必要です");
        let (delivery, finished, timing): (String,Option<i64>,i64) = db.query_row(
            "SELECT delivery,finished,(SELECT count(*) FROM timings WHERE message=?1)
             FROM messages WHERE id=?2", [num(&wrong),num(&held)],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).unwrap();
        assert_eq!((delivery.as_str(),finished,timing), ("queued",None,0));
        assert_eq!(snapshot(), before);
    }
    let valid = t.call("chat.send",json!({"chat":worker,"body":"正当な委任の続き"}));
    t.wait_for(&worker,"messages",|m| m["role"]=="agent" && m["reply_to"]==valid["message"]
        && text(&m["body"]).contains("正当な委任の続き"));
    t.wait_for(parent,"dispatches",|d| d["worker"]==worker && d["state"]=="reported" && num(&d["settled"]) > before.2);
}

fn github_scoped_draft(t: &Lab) {
    use github::*;
    let b=setup(t);
    link(t,&b,false);
    let mut row=comment(803,202,true);
    row["body"]=json!("@herdr-pod mina GITHUB-DRAFT-CASE");
    feed(t,"reviews",json!([row]));
    t.call("bots.github.sync",json!({}));
    let first=t.call("bots.github.dispatch",json!({"id":inbox(t)[0]["id"]}));
    t.reply(&first["chat"],"下書きを保存しました");
    let saved=inbox(t)[0].clone();
    assert_eq!(saved["state"],"running");
    assert_eq!(saved["draft"],true);
    assert_eq!(saved["answer"],"要確認\n\nlib.rs:7: 行を確認");
    assert_eq!(saved["auto_reply"],0);
    t.call("bots.github.sync",json!({}));
    assert!(!t.home.join("posts").exists());
}

fn github_reply_backoff(t: &Lab) {
    use github::*;
    let b=setup(t);
    link(t,&b,false);
    feed(t,"comments",json!([comment(1,101,false)]));
    t.call("bots.github.sync",json!({}));
    let item=inbox(t)[0].clone();
    let first=t.call("bots.github.dispatch",json!({"id":item["id"]}));
    t.reply(&first["chat"],"新規");
    let mut req=reply(&item);
    req["review"]=json!({"comments":[{"path":"lib.rs","line":10,"body":"要確認","side":"LEFT"}]});
    let attempts=||serde_json::from_slice::<V>(&fs::read(t.home.join("attempts")).unwrap()).unwrap();
    feed(t,"rate-limit",json!({"after":61,"count":10}));
    t.reject("bots.github.reply",req.clone());
    assert_eq!(attempts().as_array().unwrap().len(),1);
    assert!(text(&attempts()[0]["body"]).contains("lib.rs:10 (old): 要確認"));
    assert_eq!(inbox(t)[0]["state"],"posting");
    t.reject("bots.github.reply",req.clone());
    assert_eq!(attempts().as_array().unwrap().len(),1);
    req["retry"]=json!(true);
    feed(t,"rate-limit",json!({"after":"0","count":10}));
    t.reject("bots.github.reply",req.clone());
    assert_eq!(attempts().as_array().unwrap().len(),4);
    assert!(!t.home.join("posts").exists());
    feed(t,"rate-limit",json!({"after":0,"count":6}));
    t.call("bots.github.reply",req);
    let seen=attempts();
    assert_eq!(seen.as_array().unwrap().len(),7);
    assert!(seen.as_array().unwrap().iter().all(|a|a==&seen[0]));
    let posts:V=serde_json::from_slice(&fs::read(t.home.join("posts")).unwrap()).unwrap();
    assert_eq!(posts.as_array().unwrap().len(),1);
    assert_eq!(inbox(t),json!([]));
}

fn github_auto(t: &Lab) {
    use github::*;
    let b = setup(t);
    link(t, &b, true);
    feed(
        t,
        "comments",
        json!([comment(8, 101, false), comment(9, 202, false)]),
    );
    let sync = t.call("bots.github.sync", json!({}));
    assert_eq!(sync["received"], 2, "{sync}");
    let posted = sync["posted"].as_u64().unwrap();
    let entries = t.call("bots.github.inbox", json!({"all":true}))["entries"].take();
    assert_eq!(entries[0]["state"], "pending");
    let chat = &entries[1]["chat"];
    t.reply(chat, "新規");
    t.call("bots.github.dismiss", json!({"id":entries[0]["id"]}));
    let sync = t.call("bots.github.sync", json!({}));
    assert_eq!(posted + sync["posted"].as_u64().unwrap(), 1, "{sync}");
    assert_eq!(t.call("bots.github.sync", json!({}))["posted"], 0);
    let posts: V = serde_json::from_slice(&fs::read(t.home.join("posts")).unwrap()).unwrap();
    assert_eq!(posts[0]["path"], "repos/one/demo/issues/4/comments");
    assert_eq!(inbox(t), json!([]));
    let db=t.db();
    let copy=|number:i64,state:&str| {
        db.execute("INSERT INTO github_inbox(route,origin,number,kind,thread,author_id,author,url,body,state,
            created,marker,chat,message,auto_reply)
            SELECT route,'extra'||?1,number,kind,thread,author_id,author,url,body,?2,created,'extra'||?1,chat,message,1
            FROM github_inbox WHERE id=?3",rusqlite::params![number,state,entries[1]["id"].as_i64().unwrap()]).unwrap();
    };
    copy(1,"running");
    copy(2,"running");
    feed(t,"rate-limit",json!({"after":61,"count":1}));
    let batch=t.call("bots.github.sync",json!({}));
    assert_eq!(batch["posted"],1,"{batch}");
    assert_eq!(rows(&batch["problems"]).len(),1);
    let status=|id:i64|db.query_row("SELECT state FROM github_inbox WHERE marker='extra'||?",[id],
        |r|r.get::<_,String>(0)).unwrap();
    assert_eq!(status(1),"posting");
    assert_eq!(status(2),"posted");
    for id in 3..=11 {copy(id,"posting");}
    feed(t,"posts",json!([{"user":{"id":101},"body":"<!-- herdr-pod:extra11 -->",
        "html_url":"https://github.com/one/demo/pull/4#issuecomment-11"}]));
    feed(t,"switched",json!(true));
    assert_eq!(t.call("bots.github.sync",json!({}))["posted"],0);
    fs::remove_file(t.home.join("switched")).unwrap();
    assert_eq!(t.call("bots.github.sync",json!({}))["posted"],0);
    assert_eq!(status(11),"posting");
    assert_eq!(t.call("bots.github.sync",json!({}))["posted"],1);
    assert_eq!(status(11),"posted");
    let attempts:V=serde_json::from_slice(&fs::read(t.home.join("attempts")).unwrap()).unwrap();
    assert_eq!(rows(&attempts).len(),2);
}

fn github_events(t: &Lab) {
    use github::*;
    let b = setup(t);
    link(t, &b, false);
    let other = t.bot("Elsewhere");
    for (cid, at) in [
        (&b["chat"], "github.workflow_finished"),
        (&b["chat"], "github.comment"),
        (&other, "github.workflow_finished"),
    ] {
        let job = t.call(
            "job.add",
            json!({"chat":cid,"title":at,"prompt":"Report","at":at,"days":"event"}),
        );
        t.call("job.toggle", job);
    }
    feed(
        t,
        "comments",
        json!([comment(23, 101, false), comment(24, 202, false)]),
    );
    for _ in 0..2 {
        let sync = t.call("bots.github.sync", json!({}));
        assert_eq!(sync["problems"], json!([]), "{sync}");
    }
    let db = t.db();
    let count = |cid: &V| {
        db.query_row(
            "SELECT count(*) FROM executions e JOIN schedules s ON s.id=e.job WHERE s.chat=?",
            [text(cid)],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!(count(&b["chat"]), 2);
    assert_eq!(count(&other), 0);
    assert_eq!(inbox(t).as_array().unwrap().len(), 2);
    assert!(!t.home.join("posts").exists());

    // Inspect the actual sync boundary. A numeric allow-list alone must not
    // authorize the account's own PR. Exclusions still win over fromOwner.
    let rule=json!({"id":"prs","source":"github","event":"pr_opened","in":["one/demo"]});
    let saved=t.call("automation.create",json!({"name":"PR","prompt":"check","agentId":"codex",
        "rrule":"FREQ=DAILY;BYHOUR=0;BYMINUTE=0","dtstart":253370764800000_i64,"on":[rule],
        "bot":{"botId":b["bot"],"runsIn":"chat","resultsTo":"chat"}}));
    let job=num(&saved["job"]);
    let mut total=0;
    for (i,expected) in [0,0,1,0,0].into_iter().enumerate() {
        let mut filter=rule.clone();
        if i==1 {filter["from"]=json!(["101"]);}
        if matches!(i,2|3) {filter["fromOwner"]=json!(true);}
        if i==3 {filter["exceptFrom"]=json!(["101"]);}
        if i!=0 {t.call("automation.update",json!({"id":job,"updates":{"on":[filter]}}));}
        let at=db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ','now','+2 seconds')",[],|r|r.get::<_,String>(0)).unwrap();
        feed(t,"issues",json!([{"id":i+31,"number":i+31,"user":{"id":101,"login":"alice","type":"User"},
            "created_at":at,"pull_request":{},"html_url":format!("https://github.com/one/demo/pull/{}",i+31)}]));
        let sync=t.call("bots.github.sync",json!({}));
        assert_eq!(sync["problems"],json!([]),"{sync}");
        let next=db.query_row("SELECT count(*) FROM executions WHERE job=?",[job],|r|r.get::<_,i64>(0)).unwrap();
        assert_eq!(next-total,expected,"rule {i}");
        total=next;
    }
}

fn group_waiting_checkback_questions(t: &Lab) {
    let db = t.db();
    // The runtime scans once per 15 minutes. Make all four items eligible
    // before the same scan instead of assuming a new process on each tick.
    let mut rooms = vec![];
    for agent in ["codex", "claude"] {
        let bot = t.call("bot.save", json!({"name":agent,"agent":agent}));
        let room = t.call("room.create", json!({"name":agent,"members":[bot["bot"]]}));
        let seat = &room["chat"];
        let mut expected = vec![];
        for allow in [true, false] {
            let reason = if allow { "対話試験" } else { "見送り試験" };
            let item = t.add_job(seat, "再確認");
            t.call("item.set", json!({"item":item,"state":"waiting","reason":reason}));
            db.execute("UPDATE events SET created=1 WHERE item=?", [num(&item)]).unwrap();
            expected.push((item,allow));
        }
        rooms.push((agent,bot,room,expected));
    }
    t.call("tick", json!({}));
    for (agent,bot,room,mut expected) in rooms {
        let seat = &room["chat"];
        while !expected.is_empty() {
            let q = t.wait_for(seat, "approvals", |a| a["chat"] == *seat && a["questions"].is_string());
            let mid = num(&q["message"]);
            let target: i64 = db.query_row("SELECT item FROM messages WHERE id=?", [mid], |r|r.get(0)).unwrap();
            let position = expected.iter().position(|(id,_)|num(id)==target).expect("unexpected checkback");
            let (item,allow) = expected.remove(position);
            assert!(db.query_row("SELECT m.item=? AND m.purpose='checkback' AND m.operation IS NULL
                AND m.delivery='running' AND NOT EXISTS(SELECT 1 FROM executions WHERE message=m.id)
                FROM messages m WHERE m.id=?", [num(&item),mid], |r| r.get::<_,bool>(0)).unwrap());
            let view = t.snapshot();
            let mut reply = json!({"id":q["id"],"allow":allow,"answers":["乙","軽いから"],
                "expectedRoot":view["root"],"expectedEnvironment":view["environmentId"],
                "groupAnswer":{"room":room["room"],"chat":bot["chat"],"message":mid}});
            t.reject("approval.answer", reply.clone());
            reply["groupAnswer"]["chat"] = seat.clone();
            if (agent == "codex") == allow {
                reply = json!({"id":q["id"],"allow":allow,"answers":["乙","軽いから"]});
            }
            let result = t.call("approval.answer", reply.clone());
            assert_eq!(result["groupAnswer"]["operationId"], format!("checkback:{mid}"));
            t.reject("approval.answer", reply);
            let answer = until(|| db.query_row("SELECT a.body FROM messages a JOIN messages m ON m.id=a.reply_to
                WHERE m.id=? AND m.delivery='sent' AND a.role='agent' AND a.chat=m.chat",
                [mid], |r| r.get::<_,String>(0)).ok());
            assert!(answer.contains(if allow { "対話成功" } else { "見送り成功" }), "{answer}");
            assert_eq!(db.query_row("SELECT count(*) FROM executions WHERE message=?", [mid],
                |r| r.get::<_,i64>(0)).unwrap(), 0);
        }
        t.call("room.stop",json!({"room":room["room"]}));
    }
}

fn group_user_input_protocols(t: &Lab) {
    let db = t.db();
    for agent in ["codex","claude"] {
        let bot = t.call("bot.save",json!({"name":agent,"agent":agent}));
        let room = t.call("room.create",json!({"name":agent,"members":[bot["bot"]]}));
        let seat = &room["chat"];
        for (scheduled, allow) in [(false,true),(true,true),(true,false),(false,false)] {
            let body = if allow { "対話試験" } else { "見送り試験" };
            let execution = if scheduled {
                let job = t.call("job.add",json!({"chat":seat,"title":body,"prompt":body,"days":"daily","at":"03:00"}));
                let run = t.call("job.run",job);
                assert_eq!(run["chat"],*seat);
                Some(num(&run["execution"]))
            } else {
                t.call("room.post",json!({"room":room["room"],"members":[bot["bot"]],"body":body}));
                None
            };
            let request = t.wait_for(seat,"approvals",|a| a["chat"] == *seat && a["questions"].is_string());
            let view = t.snapshot();
            let reply = json!({"id":request["id"],"allow":allow,"answers":["乙","軽いから"],
                "expectedRoot":view["root"],"expectedEnvironment":view["environmentId"],
                "groupAnswer":{"room":room["room"],"chat":seat,"message":request["message"]}});
            let result = t.call("approval.answer",reply.clone());
            assert_eq!(result["groupAnswer"]["message"],request["message"]);
            if let Some(id) = execution {
                assert_eq!(result["groupAnswer"]["operationId"], format!("execution:{id}"));
            }
            t.reject("approval.answer",reply);
            let mid = num(&request["message"]);
            let input = until(|| {
                let row = db.query_row("SELECT delivery,error FROM messages WHERE id=?", [mid],
                    |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap();
                (row.0 != "running").then_some(row)
            });
            assert_eq!(input.0,"sent","{input:?}");
            let answer:String = db.query_row("SELECT body FROM messages WHERE reply_to=? AND role='agent'",[mid],
                |r|r.get(0)).unwrap();
            assert!(answer.contains(if allow { "対話成功" } else { "見送り成功" }),"{answer}");
            let state = db.query_row("SELECT state,handed_off FROM approvals WHERE id=?", [text(&request["id"])],
                |r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<i64>>(1)?))).unwrap();
            assert_eq!(state, if allow { ("allowed".into(),Some(1)) } else { ("denied".into(),None) });
        }
        t.call("room.stop",json!({"room":room["room"]}));
    }
}

fn schedule_idempotent_manual_start(t: &Lab) {
    let b = t.create_bot(json!({"takingOver":true,"name":"定期確認","agent":"codex","project":t.repo}));
    let saved = t.call("automation.create", json!({
        "name":"処理開始前の確認","prompt":"点検","agentId":"codex","enabled":false,"dtstart":1,
        "rrule":"30 9 * * *","bot":{"botId":b["bot"],"runsIn":"new","resultsTo":"chat"},
        "precheck":{"command":"printf '%s' \"$ORCA_AGENT_SESSION_ID\"; exit 2"}
    }));
    let start=json!({"id":saved["job"],"clientWriteId":"once-only"});
    let first=t.call("automation.runNow",start.clone());
    let second=t.call("automation.runNow",start);
    assert_eq!(first["runId"],second["runId"]);
    t.reply(&first["chat"], "点検");
    let manual=t.call("automation.runs",json!({"id":saved["job"]}));
    assert_eq!(rows(&manual["runs"]).len(),1);
    assert_eq!(manual["runs"][0]["trigger"],"manual");
    assert!(manual["runs"][0]["precheckResult"].is_null());
    due_precheck(t,&saved["job"]);
    let preview=until(||{
        let reply=t.call("automation.show",json!({"id":saved["job"],"limit":3,"preview":true}));
        (reply["runs"][0]["status"]=="skipped_precheck").then_some(reply)
    });
    assert_eq!(rows(&preview["runs"]).len(),2);
    assert_eq!(preview["runs"][0]["precheckResult"]["stdout"],b["chat"]);
}

fn queue_origin(view:&V,bot:&V) -> V {
    let c=find(&view["chats"],"id",&bot["chat"]);
    let b=find(&view["bots"],"id",&bot["bot"]);
    json!({"chat":bot["chat"],"botId":b["id"],"expectedRoot":view["root"],
        "expectedEnvironment":view["environmentId"],
        "expectedChat":{"session":c["session"],"launch":c["launch"],"agent":c["agent"],"cwd":c["cwd"],
            "botRevision":b["revision"],"effectivePermission":b["permission"]}})
}

fn queue_split_switch(t:&Lab) {
    let bot=t.create_bot(json!({"takingOver":true,"name":"分割の受理","agent":"codex"}));
    let id=&bot["chat"];
    t.send(id,"応答だけの中断を待つ");
    let view=until(||{
        let v=t.chat(id);
        (v["queue"]["interruptible"]==true).then_some(v)
    });
    let mut ids=vec![];
    for (agent,body) in [("claude","分割後の先頭"),("codex","分割後の後続")] {
        let sent=t.call("chat.sendChecked",merge(queue_origin(&view,&bot),
            json!({"targetSelection":{"agent":agent},"body":body,"nonce":agent,"delivery":"queue-if-active"})));
        ids.push(sent["message"].clone());
    }
    t.call("stop",json!({"chat":id}));
    let before=t.chat(id);
    let origin=queue_origin(&before,&bot);
    let batch=merge(origin.clone(),json!({"action":"sendAll","ids":ids,"operationId":"group",
        "version":before["queue"]["version"]}));
    assert_eq!(before["queue"]["batch"],true,"{}",before["queue"]);
    let agent=t.root.join("bin/claude").with_extension(env::consts::EXE_EXTENSION);
    let hidden=t.root.join("hidden-claude");
    fs::rename(&agent,&hidden).unwrap();
    t.reject("chat.queue",batch.clone());
    assert_eq!(t.chat(id)["queue"]["cards"][0]["body"],"分割後の先頭");
    fs::rename(&hidden,&agent).unwrap();
    // Delay only the first automatic claim until the binary has disappeared
    // after commit. Subsequent retries run through the normal serve loop.
    t.db().execute_batch("CREATE TRIGGER defer_first AFTER INSERT ON queue_requests WHEN NEW.operation='group'
        BEGIN INSERT INTO queue_edits SELECT NEW.chat,'delay','lease',json_extract(NEW.result,'$.message'),9000000000000; END;").unwrap();
    t.call("chat.queue",batch);
    fs::rename(&agent,&hidden).unwrap();
    t.call("chat.queue",merge(origin.clone(),json!({"action":"releaseEdit","id":ids[0],"editor":"delay","editId":"lease"})));
    until(||(t.chat(id)["queue"]["pause"]=="agent").then_some(()));
    assert_eq!(t.chat(id)["queue"]["cards"][1]["paused"],"split");
    t.call("chat.queue",merge(origin.clone(),json!({"action":"resume","operationId":"again"})));
    until(||(t.chat(id)["queue"]["pause"]=="agent").then_some(()));
    assert_eq!(t.chat(id)["queue"]["cards"][1]["paused"],"split");
    fs::rename(&hidden,&agent).unwrap();
    t.call("chat.queue",merge(origin,json!({"action":"resume","operationId":"continue"})));
    let (after,c)=t.reply(id,"分割後の後続");
    assert_eq!(c["agent"],"codex");
    let answers=rows(&after["messages"]).iter().filter(|m|m["role"]=="agent").collect::<Vec<_>>();
    assert_eq!(answers.len(),2);
    assert!(text(&answers[0]["body"]).contains("分割後の先頭"));
    assert!(text(&answers[1]["body"]).contains("分割後の後続"));
}

fn queue_split_steer(t:&Lab) {
    let bot=t.create_bot(json!({"takingOver":true,"name":"追記後の分割再開","agent":"codex"}));
    let id=&bot["chat"];
    t.send(id,"応答だけの中断を待つ");
    let ready=||until(||{
        let v=t.chat(id);
        (v["queue"]["interruptible"]==true).then_some(v)
    });
    let view=ready();
    let a=t.call("chat.sendChecked",merge(queue_origin(&view,&bot),
        json!({"body":"同じターンへの追記","nonce":"first","delivery":"queue-if-active"})));
    let b=t.call("chat.sendChecked",merge(queue_origin(&view,&bot),
        json!({"body":"分割後の後続","nonce":"second","delivery":"queue-if-active","targetSelection":{"agent":"claude"}})));
    t.call("stop",json!({"chat":id}));
    let before=t.chat(id);
    let origin=queue_origin(&before,&bot);
    t.db().execute_batch("CREATE TRIGGER defer_first AFTER INSERT ON queue_requests WHEN NEW.operation='group'
        BEGIN INSERT INTO queue_edits SELECT NEW.chat,'delay','lease',json_extract(NEW.result,'$.message'),9000000000000; END;").unwrap();
    t.call("chat.queue",merge(origin.clone(),json!({"action":"sendAll","ids":[a["message"],b["message"]],
        "operationId":"group","version":before["queue"]["version"]})));
    let hold=|v:&V,r:&V| {
        t.call("chat.queue",merge(queue_origin(v,&bot),json!({"action":"hold","id":r["message"],"fingerprint":r["fingerprint"]})));
    };
    hold(&t.chat(id),&a);
    t.call("chat.queue",merge(origin,json!({"action":"releaseEdit","id":a["message"],"editor":"delay","editId":"lease"})));
    t.send(id,"追記を待つ依頼");
    let live=ready();
    let c=t.call("chat.sendChecked",merge(queue_origin(&live,&bot),
        json!({"body":"保留を維持","nonce":"held","delivery":"queue-if-active"})));
    hold(&live,&c);
    let live=t.chat(id);
    let q=&live["queue"];
    assert_eq!(q["cards"][0]["sendable"],true,"{q}");
    assert_eq!(q["cards"][1]["paused"],"split");
    t.call("chat.queue",merge(queue_origin(&live,&bot),json!({"action":"send","operationId":"steer",
        "id":a["message"],"fingerprint":a["fingerprint"],"version":q["version"],"turn":q["turn"]})));
    t.wait_for(id,"messages",|m|m["role"]=="agent" && text(&m["body"]).contains("分割後の後続"));
    let db=t.db();
    let count=|sql:&str,mid:&V|db.query_row(sql,[num(mid)],|r|r.get::<_,i64>(0)).unwrap();
    assert_eq!(count("SELECT count(*) FROM turn_inputs WHERE message=? AND kind='steer'",&a["message"]),1);
    assert_eq!(count("SELECT count(*) FROM messages WHERE reply_to=? AND role='agent'",&b["message"]),1);
    assert_eq!(count("SELECT count(*) FROM queue_cards WHERE message=? AND predecessor IS NULL AND paused IS NULL",&b["message"]),1);
    assert_eq!(count("SELECT count(*) FROM queue_cards q JOIN messages m ON q.message=m.id
        WHERE q.message=? AND q.held=1 AND m.delivery='queued'",&c["message"]),1);
}

fn queue_claude_ready(t:&Lab) {
    let bot=t.create_bot(json!({"takingOver":true,"name":"受入確認","agent":"claude"}));
    let id=&bot["chat"];
    t.send(id,"一括の準備確認");
    let view=until(||{
        let v=t.chat(id);
        (find(&v["chats"],"id",id)["session"]=="claude-session").then_some(v)
    });
    let mut ids=vec![];
    for body in ["一","二"] {
        let sent=t.call("chat.sendChecked",merge(queue_origin(&view,&bot),json!({"nonce":body,"body":body,"delivery":"queue-if-active"})));
        ids.push(sent["message"].clone());
    }
    let submit=|v:&V|merge(queue_origin(v,&bot),json!({"action":"sendAll","ids":ids,"operationId":"merge",
        "version":v["queue"]["version"],"turn":v["queue"]["turn"],
        "liveTurnId":v["queue"]["liveTurnId"],"generation":v["queue"]["generation"]}));
    let before=t.chat(id);
    assert_eq!(before["queue"]["batch"],false);
    t.reject("chat.queue",submit(&before));
    assert_eq!(before["queue"],t.chat(id)["queue"]);
    fs::write(t.home.join("queue-ready"),b"").unwrap();
    let ready=until(||{
        let v=t.chat(id);
        (v["queue"]["batch"]==true).then_some(v)
    });
    t.call("chat.queue",submit(&ready));
    t.reply(id,"一括を受理しました");
}
