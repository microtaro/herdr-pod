//! Offline peers. Only the disposable hc session sees this executable on PATH.
use super::*;
use std::{
    io::{self, Write},
    process::Command,
    thread,
    time::Duration,
};

fn send(msg: V) {
    let mut out = io::stdout().lock();
    writeln!(out, "{msg}").unwrap();
    out.flush().unwrap();
}

fn read() -> Option<V> {
    let mut line = String::new();
    if io::stdin().read_line(&mut line).unwrap() == 0 {
        return None;
    }
    Some(serde_json::from_str(&line).unwrap())
}

pub fn mcp(stall: bool) {
    if stall {
        thread::sleep(Duration::from_secs(25));
        return;
    }
    let init = read().unwrap();
    assert_eq!(init["method"], "initialize");
    send(
        json!({"id":init["id"],"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}}),
    );
    assert_eq!(read().unwrap()["method"], "notifications/initialized");
    let req = read().unwrap();
    assert_eq!(req["method"], "tools/list");
    send(json!({"id":req["id"],"result":{"tools":[{"name":"sample"}]}}));
}

fn ask(agent: &str) {
    let qs = json!([
        {"id":"which","question":"どちら？","header":"選択","options":[{"label":"甲","description":"一"},{"label":"乙","description":"二"}]},
        {"id":"why","question":"理由は？","header":"理由"}
    ]);
    if agent == "claude" {
        send(
            json!({"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":qs}}}),
        );
        assert_eq!(
            read().unwrap()["response"]["response"]["updatedInput"]["answers"],
            json!({"どちら？":"乙","理由は？":"軽いから"})
        );
    } else {
        send(json!({"id":92,"method":"item/tool/requestUserInput","params":{"questions":qs}}));
        assert_eq!(
            read().unwrap()["result"]["answers"],
            json!({"which":{"answers":["乙"]},"why":{"answers":["軽いから"]}})
        );
    }
}

fn approve(agent: &str) -> bool {
    match agent {
        "claude" => {
            send(
                json!({"type":"control_request","request_id":"test","request":{"subtype":"can_use_tool","tool_name":"Read","input":{"file_path":"test.txt"}}}),
            );
            read().unwrap()["response"]["response"]["behavior"] == "allow"
        }
        "agy" => {
            send(
                json!({"id":91,"method":"session/request_permission","params":{"toolCall":{"title":"Read test.txt"},"options":[{"kind":"allow_once","optionId":"yes"},{"kind":"reject_once","optionId":"no"}]}}),
            );
            read().unwrap()["result"]["outcome"]["optionId"] == "yes"
        }
        _ => {
            send(
                json!({"id":91,"method":"item/commandExecution/requestApproval","params":{"command":"cat test.txt"}}),
            );
            read().unwrap()["result"]["decision"] == "accept"
        }
    }
}

fn permission_for_readonly() -> bool {
    send(
        json!({"id":92,"method":"session/request_permission","params":{"toolCall":{"title":"write X"},"options":[{"kind":"allow_once","optionId":"yes"},{"kind":"reject_once","optionId":"no"}]}}),
    );
    read().unwrap()["result"]["outcome"]["optionId"] == "yes"
}

fn process(agent: &str, prompt: &str, rid: &V, resumed: bool) -> String {
    if let Some(instructions) = prompt.strip_prefix("/compress") {
        assert!(matches!(agent, "qwen" | "hermes"));
        assert_eq!(instructions, " 引き継ぐ");
        return "Compressed".into();
    }
    if let Some(instructions) = prompt.strip_prefix("/compact") {
        assert!(!matches!(agent, "droid" | "qwen" | "hermes"));
        if agent == "agy" {
            return String::new();
        }
        if agent == "muse" {
            return "Nothing to compact.".into();
        }
        if agent == "omp" {
            return "Compaction complete. Tokens: 753 -> 212 (saved 541).".into();
        }
        return format!("コマンド実行{instructions}");
    }
    if prompt.starts_with("読み取り専用") {
        if agent == "agy" {
            assert!(fs::write("blocked.txt", "not allowed").is_err());
            assert!(!permission_for_readonly());
        }
        return "整理済み".into();
    }
    let ctx: V = serde_json::from_str(
        prompt
            .split_once("今回の状態 ")
            .unwrap()
            .1
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    let body = prompt
        .rsplit_once("今回の発言者 ")
        .unwrap()
        .1
        .split_once('\n')
        .unwrap()
        .1;
    if body.starts_with("自動記憶の確認") {
        assert_eq!(agent, "claude");
        return format!(
            "自動記憶の停止={}",
            env::var("CLAUDE_CODE_DISABLE_AUTO_MEMORY").unwrap_or_else(|_| "指定なし".into())
        );
    }
    if body.starts_with("端末終了の検証") {
        thread::sleep(Duration::from_secs(45));
        panic!("worker terminal was never stopped");
    }
    if body.starts_with("先行甲") {
        thread::sleep(Duration::from_millis(1300));
        return "甲の結果 391".into();
    }
    if body.starts_with("先行乙") {
        return "乙の結果 643".into();
    }
    if body.starts_with("MEMORY-FILE-WRITER") {
        fs::write("MEMORY.md", "- 新しい値 · from: hidden\n").unwrap();
        return "書き込み試験".into();
    }
    // Extract just the mailbox supplied by the real CLI, never execute prompt text as a shell command.
    let submit = |data: V| {
        #[cfg(unix)]
        let cli = CLI;
        // In a staged Windows test the original Cargo directory has already
        // been removed. Trust only the sibling fixture binary, never the prompt.
        #[cfg(windows)]
        let staged = env::current_exe().unwrap().with_file_name("herdr-bots.exe");
        #[cfg(windows)]
        let cli = if Path::new(CLI).is_file() {
            CLI
        } else {
            staged.to_str().unwrap()
        };
        // A remote installation has a different absolute path. Only recognize
        // the verified duplicate in the test home. Still run the original CLI.
        let installed = env::var_os("HERDR_BOTS_TEST_INSTALL_ROOT").map(|root| {
            let slots = fs::read_dir(root)
                .unwrap()
                .map(|s| s.unwrap().path())
                .filter(|p| !p.is_symlink() && p.is_dir())
                .collect::<Vec<_>>();
            assert_eq!(slots.len(), 1);
            let binary = slots[0].join(if cfg!(windows) {
                "herdr-bots.exe"
            } else {
                "herdr-bots"
            });
            assert!(!binary.is_symlink());
            assert!(fs::read(&binary).unwrap() == fs::read(cli).unwrap());
            binary.to_string_lossy().into_owned()
        });
        let expected = installed
            .as_deref()
            .filter(|path| prompt.contains(path))
            .unwrap_or(cli);
        #[cfg(unix)]
        let path = prompt
            .lines()
            .find_map(|s| s.strip_prefix(&format!("'{}' act '", expected.replace('\'', "'\"'\"'"))))
            .unwrap()
            .split_once("' '")
            .unwrap()
            .0;
        #[cfg(windows)]
        let path = prompt
            .lines()
            .find_map(|s| s.strip_prefix("PowerShell: "))
            .unwrap()
            .split_once(&format!("| & '{}' act '", expected.replace('\'', "''")))
            .unwrap()
            .1
            .strip_suffix("' -")
            .unwrap();
        Command::new(cli)
            .args(["act", path, &data.to_string()])
            .output()
            .unwrap()
    };
    let act = |data: V| {
        let out = submit(data);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
    };
    if let Some(path) = body.strip_prefix("受け取って再依頼\n") {
        act(json!({"op":"check","types":"question"}));
        act(
            json!({"op":"peer","target":"再依頼先","purpose":"question","body":format!("再調査\n確認済\n{path}")}),
        );
        return "NO_REPLY".into();
    }
    if let Some(detail) = body.strip_prefix("再依頼して待機\n") {
        let (mode, marker) = detail.split_once('\n').unwrap();
        let purpose = if mode == "引継" {
            "handoff"
        } else {
            "question"
        };
        act(
            json!({"op":"peer","target":"再依頼先","purpose":purpose,"body":format!("再調査\n{mode}\n{marker}")}),
        );
        if mode == "複数" {
            act(json!({"op":"peer","target":"先行担当","purpose":"question","body":"集計東"}));
        }
        return "NO_REPLY".into();
    }
    if let Some(detail) = body.strip_prefix("再調査\n") {
        let (mode, path) = detail.split_once('\n').unwrap();
        if mode == "確認" {
            act(json!({"op":"item.add","title":"再調査の方針"}));
            act(
                json!({"op":"item.ask","item":"new","questions":[{"prompt":"確認を続けますか","options":["続行","中止"],"recommended":1}]}),
            );
            return "NO_REPLY".into();
        }
        let marker = Path::new(path);
        assert!(marker.ends_with("complete-child"));
        while !marker.exists() {
            assert!(marker.parent().unwrap().is_dir());
            thread::sleep(Duration::from_millis(20));
        }
        return format!("再調査の結果 {mode}");
    }
    if body.contains("確認を続けますか") && body.contains("回答　続行") {
        let id = &ctx["受領済みの依頼"][0]["id"];
        assert!(id.is_number());
        act(json!({"op":"reply","message":id,"body":"再調査の結果 確認"}));
        return "確認済み".into();
    }
    if body.starts_with("再調査の結果 ") || ctx["引き受けた元の依頼"].is_object() {
        assert_eq!(ctx["名前"], "中継係");
        assert!(text(&ctx["引き受けた元の依頼"]["本文"]).starts_with("再依頼して待機"));
        return if body.ends_with("無回答") || ctx["依頼種別"] == "awaiting_owner" {
            "NO_REPLY"
        } else {
            "集約結果を返します"
        }
        .into();
    }
    if ctx["種類"] == "worker" && body.starts_with("委任と判断の検証") {
        act(json!({"op":"heartbeat","body":"準備中"}));
        act(
            json!({"op":"decision_gate","question":"検算を進めますか","options":["進める",12,{"項目":"延期"}]}),
        );
        return "所有者の判断を待っています".into();
    }
    if ctx["種類"] == "worker" && body.starts_with("所有者の判断\n検算を進めますか")
    {
        assert!(body.contains("回答\n進める"));
        act(
            json!({"op":"worker_done","outcome":"succeeded","body":"検算は合格","filesModified":["a.md"]}),
        );
        return "遅れて届いた出力".into();
    }
    if ctx["種類"] == "worker" && body.starts_with("外から報告の検証") {
        // Wait for both explicit settlement and replay before returning provider output.
        let marker = Path::new(
            body.lines()
                .find(|line| line.ends_with("release-reply"))
                .unwrap(),
        );
        assert!(marker.ends_with("release-reply"));
        while !marker.exists() {
            assert!(marker.parent().unwrap().is_dir(), "test home was closed");
            thread::sleep(Duration::from_millis(20));
        }
        return "さらに遅れて届いた出力".into();
    }
    if body == "接続断" && !Path::new(".disconnected").exists() {
        fs::write(".disconnected", "").unwrap();
        // Drop both pipes after accepting a request but before completing it.
        std::process::exit(2);
    }
    if body.starts_with("利用枠試験") && !Path::new(".quota-once").exists() {
        fs::write(".quota-once", "").unwrap();
        if agent == "claude" {
            send(
                json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","retryAfter":if body.contains("短時間"){60}else{600}}}),
            );
            send(json!({"type":"result","is_error":true,"result":"枠がありません"}));
        } else {
            send(
                json!({"method":"turn/completed","params":{"threadId":"codex-session","turn":{"id":rid.to_string(),"status":"failed","error":{"message":"usageLimit","codexErrorInfo":"usageLimitExceeded","retryAfter":600}}}}),
            );
        }
        std::process::exit(1);
    }
    if (body == "一度失敗" || ctx["依頼種別"] == "greeting") && !Path::new(".once").exists()
    {
        fs::write(".once", "").unwrap();
        send(
            json!({"method":"turn/completed","params":{"threadId":"codex-session","turn":{"id":rid.to_string(),"status":"failed","error":{"message":"試験用の失敗"}}}}),
        );
        std::process::exit(1);
    }
    match body {
        "引き継ぎ元の唯一の本文" => {
            let ctx_lines = prompt
                .split_once("<quoted_room_history>\n")
                .unwrap()
                .1
                .split_once("\n</quoted_room_history>")
                .unwrap()
                .0;
            let history: V = serde_json::from_str(ctx_lines).unwrap();
            assert!(ctx_lines.encode_utf16().count() <= 24000);
            let step = if ctx["依頼種別"] == "mention" {
                let named = rows(&history)
                    .iter()
                    .rev()
                    .find_map(|v| {
                        text(&v["text"])
                            .split_once("引継番号=")
                            .map(|(_, after)| after)
                    })
                    .expect("missing naming context");
                named
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()
            } else {
                0
            };
            assert_eq!(ctx["名前"], if step % 2 == 0 { "東部" } else { "西部" });
            if step == 6 {
                return "往復終了".into();
            }
            let dest = if step % 2 == 0 { "西部" } else { "東部" };
            return format!(
                "{} @{} 引継番号={} {}",
                "🐋".repeat(5000),
                dest,
                step + 1,
                "末".repeat(17000)
            );
        }
        "委任元に尋ねる" if ctx["種類"] == "worker" => {
            let ask = json!({"op":"ask","question":"どちらを計算しますか","options":"23+19,15+3","target":"偽の宛先"});
            act(ask.clone());
            act(ask);
            return "委任元の回答待ち".into();
        }
        "どちらを計算しますか\n選択肢　23+19 / 15+3" => {
            assert_eq!(ctx["依頼種別"], "question");
            return "23+19".into();
        }
        "23+19" if ctx["種類"] == "worker" && ctx["依頼種別"] == "reply" => {
            return "指定された式の答えは42".into();
        }
        "受信した質問に返信" => {
            let data = submit(json!({"op":"check","types":"question"}));
            assert!(data.status.success());
            let batch: V = serde_json::from_slice(&data.stdout).unwrap();
            assert_eq!(batch["count"], 1);
            let id = batch["messages"][0]["id"].clone();
            assert!(
                !submit(json!({"op":"reply","message":999999,"body":"保留"}))
                    .status
                    .success()
            );
            act(json!({"op":"reply","message":id,"body":"受領した質問への返信"}));
            return "確認した連絡に返信しました".into();
        }
        "集計東" | "集計西" => {
            assert!(ctx.get("回答をまとめる依頼").is_none());
            return if body == "集計東" { "14" } else { "8" }.into();
        }
        "14" | "8" if ctx["依頼種別"] == "reply" => {
            assert_eq!(ctx["回答をまとめる依頼"], "東西");
            let mut pairs = rows(&ctx["同じ依頼の報告"])
                .iter()
                .map(|v| (text(&v["question"]), text(&v["body"])))
                .collect::<Vec<_>>();
            pairs.sort_unstable();
            assert_eq!(pairs, [("集計東", "14"), ("集計西", "8")]);
            return "両拠点22件".into();
        }
        "別々の依頼" => {
            for name in ["調査Ａ", "調査Ｂ"] {
                act(json!({"op":"item.add","title":name}));
                for _ in 0..2 {
                    act(json!({"op":"item.set","item":"new","state":"working"}));
                }
            }
            return "二件追加".into();
        }
        "成果物を作って確認" => {
            assert_eq!(ctx["種類"], "worker");
            let artifact = env::current_dir().unwrap().join("worker-evidence.txt");
            fs::write(&artifact, "作業結果\n").unwrap();
            act(
                json!({"op":"item.link","item":ctx["仕事番号"],"name":"作業結果","target":artifact}),
            );
            act(
                json!({"op":"item.ask","item":ctx["仕事番号"],"questions":[{"prompt":"この結果を採用しますか？","options":["採用","再検討"],"recommended":1}]}),
            );
        }
        "定期化" => act(
            json!({"op":"job.add","title":"定期実行","at":"10:00","days":"daily","prompt":"日次報告"}),
        ),
        "応答待ち" => thread::sleep(Duration::from_secs(2)),
        "割り込み待ち" => thread::sleep(Duration::from_secs(18)),
        "対話試験" => {
            ask(agent);
            return "対話成功".into();
        }
        "セッション許可" => {
            if agent == "claude" {
                send(
                    json!({"type":"control_request","request_id":"scoped","request":{"subtype":"can_use_tool","tool_name":"Read","input":{"file_path":"test.txt"},"permission_suggestions":[{"type":"addRules","behavior":"allow","destination":"userSettings","rules":[{"toolName":"Read","ruleContent":"test.txt"}]}]}}),
                );
                let reply = read().unwrap();
                assert_eq!(
                    reply["response"]["response"]["updatedPermissions"][0]["destination"],
                    "session"
                );
            } else {
                send(
                    json!({"method":"item/commandExecution/requestApproval","id":88,"params":{"command":"cat test.txt","availableDecisions":["accept","acceptForSession","decline"]}}),
                );
                assert_eq!(read().unwrap()["result"]["decision"], "acceptForSession");
            }
            return "セッション許可確認".into();
        }
        "許可の種別" => {
            for method in [
                "item/fileChange/requestApproval",
                "item/permissions/requestApproval",
                "execCommandApproval",
                "applyPatchApproval",
            ] {
                send(
                    json!({"method":method,"id":89,"params":{"path":"test.txt","permissions":{"fileSystem":{"read":["test.txt"]}}}}),
                );
                let res = read().unwrap()["result"].take();
                match method {
                    "item/permissions/requestApproval" => assert_eq!(res["scope"], "turn"),
                    "item/fileChange/requestApproval" => assert_eq!(res["decision"], "accept"),
                    _ => assert_eq!(res["decision"], "approved"),
                }
            }
            return "すべて許可".into();
        }
        "許可試験" => {
            return if approve(agent) {
                "今回だけ許可"
            } else {
                "拒否を確認"
            }
            .into();
        }
        "有効な依頼の直後に無効な宛先" => {
            act(json!({"op":"peer","target":"宛先甲","body":"正しい依頼"}));
            let out = submit(json!({"op":"peer","target":"存在しない宛先","body":"無効な依頼"}));
            assert!(!out.status.success());
            assert!(serde_json::from_slice::<V>(&out.stdout).unwrap()["error"].is_string());
            return "2件目だけ不成立".into();
        }
        "重複試験" => {
            for _ in 0..2 {
                act(json!({"op":"item.add","title":"冪等性"}));
            }
        }
        "質問を作る" => {
            act(json!({"op":"item.add","title":"番号","goal":"一致する"}));
            act(
                json!({"op":"item.ask","item":"new","questions":[{"prompt":"どちら？","options":["A","B"],"recommended":2}]}),
            );
        }
        "委任内の操作" => {
            let d = &ctx["委任"];
            assert_eq!(d["depth"], 1);
            let response = |p: V| -> V {
                let out = submit(p);
                assert!(
                    out.status.success(),
                    "{}",
                    String::from_utf8_lossy(&out.stdout)
                );
                serde_json::from_slice(&out.stdout).unwrap()
            };
            let brief = response(json!({"op":"brief"}));
            assert_eq!(brief["dispatchId"], d["id"]);
            assert!(
                text(&brief["preamble"])
                    .contains(&format!("orca_session_id:{}", text(&d["parent"])))
            );
            assert!(
                !submit(json!({"op":"brief","dispatch":999999}))
                    .status
                    .success()
            );
            assert!(
                !submit(json!({"op":"progress","item":999999,"note":"別の仕事"}))
                    .status
                    .success()
            );
            assert_eq!(
                response(json!({"op":"check","peek":true,"chat":d["parent"]}))["count"],
                0
            );
            assert_eq!(
                response(json!({"op":"progress","note":"依頼書を確認"}))["dispatchId"],
                d["id"]
            );
            let proposal = response(
                json!({"op":"worker.start","item":d["item"],"title":"再確認","body":"追加調査の報告","worktree":"current"}),
            );
            assert_eq!(proposal["auto"], false);
        }
        "Workerを提案" => {
            act(json!({"op":"item.add","title":"変更の調査","goal":"影響範囲と根拠を示す"}));
            act(
                json!({"op":"worker.start","item":"new","title":"差分の調査","body":"リポジトリの差分を確認し、親に報告してください。"}),
            );
        }
        "仕事を完了" => act(
            json!({"op":"item.set","item":ctx["仕事"][0]["id"],"state":"done","reason":"テスト完了"}),
        ),
        "連携して" => {
            let dest = rows(&ctx["宛先"])
                .iter()
                .find(|m| m["title"] != "ホームチャット")
                .unwrap();
            act(json!({"op":"peer","target":dest["id"],"body":"連携メッセージ"}));
        }
        "引き継ぎ" => act(json!({"op":"memory","body":"確認は日本語で"})),
        _ => {}
    }
    format!("{} {body}", if resumed { "再開" } else { "新規" })
}

pub const PROVIDERS: &[&str] = &[
    "codex",
    "claude",
    "agy",
    "grok",
    "opencode",
    "omp",
    "pi",
    "cursor-agent",
    "hermes",
    "copilot",
    "opencode2",
    "kimi",
    "kiro-cli",
    "auggie",
    "goose",
    "kilo",
    "mimo",
    "gemini",
    "droid",
    "qwen",
    "cline",
    "devin",
    "codebuddy",
    "muse",
    "dsh",
    "qoderclicn",
];

pub fn agent(name: &str) {
    if name == "droid" && env::args().any(|a| a == "stream-jsonrpc") {
        let a = env::args().skip(1).collect::<Vec<_>>();
        assert_eq!(
            &a[0..6],
            [
                "exec",
                "--input-format",
                "stream-jsonrpc",
                "--output-format",
                "stream-jsonrpc",
                "--cwd"
            ]
        );
        assert_eq!(
            Path::new(&a[6]).canonicalize().unwrap(),
            env::current_dir().unwrap().canonicalize().unwrap()
        );
        let load = read().unwrap();
        assert_eq!(load["method"], "droid.load_session");
        assert_eq!(load["params"]["sessionId"], "agy-session");
        assert_eq!(load["factoryApiVersion"], "1.0.0");
        assert_eq!(load["factoryProtocolVersion"], "1.365.0");
        send(json!({"type":"response","id":"compact","error":"too early"}));
        send(json!({"type":"notification","params":{"update":"extra"}}));
        println!(
            r#"{{"type":"response","id":"load","result":{{"session":"{}"}}}}"#,
            "X".repeat(300000)
        );
        io::stdout().flush().unwrap();
        let compact = read().unwrap();
        assert_eq!(compact["method"], "droid.compact_session");
        send(
            json!({"type":"response","id":compact["id"],"result":{"newSessionId":"agy-session","removedCount":12}}),
        );
        return;
    }
    let mut resumed = env::args().any(|arg| arg == "--resume");
    while let Some(req) = read() {
        let id = &req["id"];
        let params = &req["params"];
        match req["method"].as_str().unwrap_or_default() {
            "initialize" | "session/set_model" => send(json!({"id":id,"result":{}})),
            "thread/start" | "thread/resume" => {
                resumed = req["method"] == "thread/resume";
                send(json!({"id":id,"result":{"thread":{"id":"codex-session"}}}));
            }
            "session/new" | "session/load" => {
                resumed = req["method"] == "session/load";
                send(json!({"id":id,"result":{"sessionId":"agy-session"}}));
            }
            "session/prompt" => {
                let answer = process(name, text(&params["prompt"][0]["text"]), id, resumed);
                send(
                    json!({"method":"session/update","params":{"sessionId":"agy-session","update":{"sessionUpdate":"agent_message_chunk","content":{"text":answer}}}}),
                );
                send(json!({"id":id,"result":{"stopReason":"end_turn"}}));
                resumed = true;
            }
            "thread/compact/start" => {
                assert_eq!(params["threadId"], "codex-session");
                let turn = json!({"id":"summarize","status":"completed"});
                // Test an acknowledgement arriving after the provider has already started.
                send(
                    json!({"method":"turn/started","params":{"threadId":"codex-session","turn":turn}}),
                );
                send(json!({"id":id,"result":{}}));
                send(
                    json!({"method":"turn/completed","params":{"threadId":"codex-session","turn":turn}}),
                );
            }
            "turn/start" => {
                if text(&params["input"][0]["text"]).ends_with("引き継ぎ元の唯一の本文")
                {
                    assert_eq!(params["input"][1]["type"], "localImage");
                    let path = text(&params["input"][1]["path"]);
                    assert_eq!(
                        fs::read(path).unwrap(),
                        include_bytes!("../../mods/bots/faces/A1.webp")
                    );
                }
                let turn = json!({"id":id.to_string(),"status":"completed"});
                send(json!({"id":id,"result":{"turn":turn}}));
                let answer = if text(&params["input"][0]["text"]).ends_with("追記を待つ依頼")
                {
                    send(
                        json!({"method":"item/completed","params":{"threadId":"codex-session","turnId":turn["id"],"item":{"type":"agentMessage","text":"前半の返答"}}}),
                    );
                    let steering = read().expect("missing turn/steer");
                    assert_eq!(steering["method"], "turn/steer");
                    assert_eq!(steering["params"]["expectedTurnId"], turn["id"]);
                    assert_eq!(steering["params"]["input"][0]["text"], "同じターンへの追記");
                    send(json!({"id":steering["id"],"result":{"turnId":turn["id"]}}));
                    "後半の返答. **NO_REPLY**".to_owned()
                } else {
                    process(name, text(&params["input"][0]["text"]), id, resumed)
                };
                send(
                    json!({"method":"item/completed","params":{"threadId":"codex-session","turnId":turn["id"],"item":{"type":"agentMessage","text":answer}}}),
                );
                send(
                    json!({"method":"turn/completed","params":{"threadId":"codex-session","turn":turn}}),
                );
                resumed = true;
            }
            _ if req["type"] == "compact" && name == "pi" => {
                assert_eq!(req["customInstructions"], "作業を保持");
                send(json!({"type":"response","id":id,"success":true,"command":"compact"}));
            }
            _ if req["type"] == "prompt" && name == "pi" => {
                let answer = process(name, text(&req["message"]), id, resumed);
                send(
                    json!({"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":answer}]}}),
                );
                send(json!({"type":"agent_settled"}));
                resumed = true;
            }
            _ if req["type"] == "user" => {
                assert!(env::args().any(|arg| arg == "-p"));
                send(json!({"type":"system","subtype":"init","session_id":"claude-session"}));
                let answer = process(
                    name,
                    text(&req["message"]["content"][0]["text"]),
                    id,
                    resumed,
                );
                send(
                    json!({"type":"assistant","message":{"content":[{"type":"text","text":answer}]}}),
                );
                send(json!({"type":"result","result":answer}));
                resumed = true;
            }
            _ => {}
        }
    }
}
