//! R196. Orca 1.4.329 structured-agent-session-turn-interrupt.ts,
//! claude-structured-control-actions.ts and claude-kept-agent-query.ts.
use super::*;

pub fn supports(interrupt_turn: bool, provider_support: Option<bool>) -> bool {
    interrupt_turn && provider_support.unwrap_or(true)
}

pub struct ChildTurn<'a> {
    pub session: &'a str,
    pub ready: bool,
    pub closing: bool,
    pub fence: &'a str,
}

pub fn not_running() -> V {
    json!({"cancelled":false,"refusal":{"turnNotRunning":true}})
}

pub fn interrupt<'a>(
    child: Option<ChildTurn<'a>>,
    supported: bool,
    explicit: Option<&'a str>,
    work: impl FnOnce() -> Option<&'a str>,
    live: impl FnOnce() -> Option<&'a str>,
    acknowledged: Option<&str>,
    request: impl FnOnce(&str, &str, &str) -> Result<V>,
) -> Result<V> {
    let Some(child) = child.filter(|c| c.ready && !c.closing && supported) else {
        return Ok(not_running());
    };
    let Some(turn) = explicit
        .or_else(work)
        .or_else(live)
        .filter(|id| !id.is_empty())
    else {
        return Ok(not_running());
    };
    if acknowledged == Some(turn) {
        return Ok(json!({"cancelled":true,"turnId":turn}));
    }
    request(child.session, turn, child.fence)
}

pub fn claude_request(id: &str) -> V {
    json!({"type":"control_request","request_id":id,"request":{"subtype":"interrupt"}})
}

pub fn claude_response(packet: &V, request: &str, turn: &str) -> Option<V> {
    let reply = &packet["response"];
    if packet["type"] != "control_response" || reply["request_id"] != request {
        return None;
    }
    match reply.s("subtype") {
        "success" => Some(json!({"cancelled":true,"turnId":turn})),
        "error" => {
            let mut refusal = json!({});
            if let Some(error) = reply["error"].as_str().filter(|s| !s.is_empty()) {
                refusal["detail"] = json!(error);
            }
            Some(json!({"cancelled":false,"refusal":refusal}))
        }
        _ => None,
    }
}

#[test]
fn current_turn_only() -> Result<()> {
    let refusal = json!({"cancelled":false,"refusal":{"turnNotRunning":true}});
    assert!(supports(true, None));
    assert!(!supports(true, Some(false)));
    assert!(!supports(false, Some(true)));
    let child = |ready, closing| {
        Some(ChildTurn {
            session: "s",
            fence: "generation",
            ready,
            closing,
        })
    };
    for (session, capable) in [
        (None, true),
        (child(false, false), true),
        (child(true, true), true),
        (child(true, false), false),
    ] {
        assert_eq!(
            interrupt(
                session,
                capable,
                None,
                || panic!(),
                || panic!(),
                None,
                |_, _, _| panic!()
            )?,
            refusal
        );
    }
    for (explicit, work, live, expected) in [
        (Some("explicit"), Some("work"), Some("live"), "explicit"),
        (None, Some("work"), Some("live"), "work"),
        (None, None, Some("live"), "live"),
        (Some(""), Some("work"), Some("live"), ""),
        (None, Some(""), Some("live"), ""),
        (None, None, None, ""),
    ] {
        let reply = interrupt(
            child(true, false),
            true,
            explicit,
            || work,
            || live,
            Some("old"),
            |session, turn, fence| {
                assert_eq!((session, turn, fence), ("s", expected, "generation"));
                Ok(json!({"cancelled":false,"refusal":{"detail":"provider"}}))
            },
        )?;
        if expected.is_empty() {
            assert_eq!(reply, refusal);
        } else {
            assert_eq!(reply["refusal"]["detail"], "provider");
        }
    }
    assert_eq!(
        interrupt(
            child(true, false),
            true,
            Some("t"),
            || panic!(),
            || panic!(),
            Some("t"),
            |_, _, _| panic!()
        )?,
        json!({"cancelled":true,"turnId":"t"})
    );
    assert!(
        interrupt(
            child(true, false),
            true,
            Some("t"),
            || panic!(),
            || panic!(),
            None,
            |_, _, _| bail!("timeout")
        )
        .is_err()
    );
    assert_eq!(
        claude_request("req")["request"],
        json!({"subtype":"interrupt"})
    );
    let mut reply =
        json!({"type":"control_response","response":{"request_id":"req","subtype":"success"}});
    assert!(claude_response(&reply, "other", "t").is_none());
    assert_eq!(
        claude_response(&reply, "req", "t").unwrap(),
        json!({"cancelled":true,"turnId":"t"})
    );
    reply["response"]["subtype"] = json!("error");
    reply["response"]["error"] = json!("refused");
    assert_eq!(
        claude_response(&reply, "req", "t").unwrap(),
        json!({"cancelled":false,"refusal":{"detail":"refused"}})
    );
    Ok(())
}
