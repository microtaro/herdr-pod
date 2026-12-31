//! Offline gh executable. Every network-shaped operation must match a fixture.
use super::*;
use std::io::Read;

pub fn serve() {
    let root = PathBuf::from(env::var_os("HERDR_BOTS_HOME").unwrap());
    let args: Vec<_> = env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("auth") {
        assert_eq!(&args[2..], ["--hostname", "github.com"]);
        if args[1]=="token" && root.join("old-cli").exists() {
            eprintln!("unknown command \"token\" for \"gh auth\"");
            std::process::exit(1);
        }
        assert!(args[1]=="token" || args[1]=="status" && root.join("old-cli").exists());
        if root.join("signed-out").exists() || root.join("expired").exists() {
            eprintln!("not logged in");
            std::process::exit(1);
        }
        if root.join("offline").exists() { std::process::exit(1); }
        println!("fixture-authenticated");
        return;
    }
    assert_eq!(&args[..4], ["api", "--hostname", "github.com", "--method"]);
    let path = &args[5];
    let read = |name: &str| -> V {
        fs::read(root.join(name))
            .ok()
            .map(|data| serde_json::from_slice(&data).unwrap())
            .unwrap_or(json!([]))
    };
    let alice = json!({"login":"alice","type":"User","id":101});
    let out = if args[4] == "POST" {
        assert_eq!(&args[6..], ["--input", "-"]);
        let mut input = String::new();
        std::io::stdin().read_to_string(&mut input).unwrap();
        let body: V = serde_json::from_str(&input).unwrap();
        if path == "graphql" {
            assert!(text(&body["query"]).starts_with("query("));
            assert_eq!(body["variables"]["number"], 3);
            json!({"data":{"repositoryOwner":{"projectV2":{"items":{"pageInfo":{"hasNextPage":false},
                "nodes":[{"content":{"__typename":"PullRequest","url":"https://github.com/one/demo/pull/4","title":"Project row"}},{"content":null}]}}}}})
        } else {
            assert!(matches!(
                path.as_str(),
                "repos/one/demo/issues/4/comments" | "repos/one/demo/pulls/4/comments/42/replies"
            ));
            assert!(text(&body["body"]).contains("<!-- herdr-pod:"));
            if root.join("rate-limit").exists() {
                let limit=read("rate-limit");
                let mut attempts=read("attempts");
                let rows=attempts.as_array_mut().unwrap();
                rows.push(body.clone());
                let rejected=rows.len()<=limit["count"].as_u64().unwrap() as usize;
                fs::write(root.join("attempts"),attempts.to_string()).unwrap();
                if rejected {
                    println!("{}",json!({"status":"429","retry_after":limit["after"]}));
                    std::process::exit(1)
                }
            }
            let mut log = read("posts");
            let reply = json!({"path":path,"body":body["body"],"user":alice,"html_url":"https://github.com/one/demo/pull/4#issuecomment-101"});
            log.as_array_mut().unwrap().push(reply.clone());
            fs::write(root.join("posts"), log.to_string()).unwrap();
            if root.join("drop-response").exists() {
                std::process::exit(1)
            }
            reply
        }
    } else {
        assert_eq!(args[4], "GET");
        match path.split('?').next().unwrap() {
            "user" | "users/bob" if root.join("signed-out").exists() => std::process::exit(4),
            "user" | "users/bob" if root.join("expired").exists() => {
                println!("{}", json!({"status":"401"}));
                std::process::exit(1);
            }
            "user" | "users/bob" if root.join("offline").exists() => std::process::exit(1),
            "user" if root.join("switched").exists() => {
                json!({"login":"alice","type":"User","id":666})
            }
            "user" if root.join("renamed").exists() => json!({"login":"renamed","type":"User","id":101}),
            "user" => alice,
            "users/bob" => json!({"login":"bob","type":"User","id":202}),
            "repos/one/demo" if root.join("denied").exists() => {
                println!("{}",read("denied"));
                std::process::exit(1);
            }
            "repos/one/demo" => {
                json!({"id":if root.join("moved").exists(){567}else{123},"full_name":"one/demo"})
            }
            "repos/one/demo/issues" if root.join("issues").exists() => read("issues"),
            "repos/one/demo/issues" => {
                json!([{"title":"untrusted title","html_url":"https://github.com/one/demo/pull/4","number":4,"pull_request":{}}])
            }
            "repos/one/demo/issues/comments" => read("comments"),
            "repos/one/demo/pulls/comments" => read("reviews"),
            "repos/one/demo/pulls/4/comments" | "repos/one/demo/issues/4/comments" => read("posts"),
            "repos/one/demo/actions/runs" => {
                json!({"workflow_runs":[{"id":900,"event":"pull_request","status":"completed","conclusion":"success","updated_at":"2099-01-01T00:00:00Z","repository":{"id":123},"head_repository":{"id":123}}]})
            }
            _ => panic!("unexpected gh endpoint {path}"),
        }
    };
    println!("{out}");
}

pub fn setup(t: &Lab) -> V {
    let file = |s: &str| {
        t.root
            .join("bin")
            .join(s)
            .with_extension(env::consts::EXE_EXTENSION)
    };
    fs::hard_link(file("fixture"), file("gh")).unwrap();
    let b = t.call("bot.save", json!({"name":"Mina"}));
    assert_eq!(
        t.call("bots.github.state", json!({}))["value"]["current"]["userId"],
        "101"
    );
    b
}
pub fn link(t: &Lab, b: &V, auto: bool) -> V {
    let person = t.call("bots.github.users", json!({"query":"bob"}));
    assert_eq!(person["value"]["members"][0]["id"], "202");
    t.call(
        "bots.github.link",
        json!({"userId":"101","repo":"one/demo","botId":b["bot"],"handle":"mina",
        "members":[{"userId":"202","login":"bob"}],"autoRun":auto,"autoPost":auto}),
    )
}
pub fn comment(id: i64, author: u64, review: bool) -> V {
    let mut r = json!({"body":"@herdr-pod mina Check tests","user":{"id":author,"login":if author==202{"bob"}else{"alice"},"type":"User"},
        "id":id,"created_at":"2099-01-01T00:00:00Z","updated_at":"2099-01-01T00:00:00Z",
        "html_url":format!("https://github.com/one/demo/pull/4#issuecomment-{id}")});
    if review {
        r["pull_request_url"] = json!("https://api.github.com/repos/one/demo/pulls/4");
        r["in_reply_to_id"] = json!(42)
    } else {
        r["issue_url"] = json!("https://api.github.com/repos/one/demo/issues/4")
    }
    r
}
pub fn feed(t: &Lab, key: &str, rows: V) {
    fs::write(t.home.join(key), rows.to_string()).unwrap();
}
pub fn inbox(t: &Lab) -> V {
    t.call("bots.github.inbox", json!({}))["entries"].take()
}
pub fn reply(entry: &V) -> V {
    json!({"id":entry["id"],"route":entry["route"],"repo":"one/demo","number":4,"confirm":true,"body":"Reviewed\nok"})
}
