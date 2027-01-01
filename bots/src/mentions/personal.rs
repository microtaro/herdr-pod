//! U193. Orca 1.4.329 bot-mention-targets.ts, bot-mention-context.ts,
//! use-bot-chat-composer-room.tsx. The label never determines the address.
use super::{LazyLock, Regex};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Target {
    Local,
    Chat(String),
    Server(String),
    Client(String),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pick {
    pub id: String,
    pub name: String,
    pub target: Target,
}

fn encode(server: &str) -> String {
    let mut out = String::new();
    for byte in server.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            write!(out, "%{byte:02X}").unwrap();
        }
    }
    out
}

fn decode(server: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut iter = server.bytes();
    while let Some(byte) = iter.next() {
        bytes.push(if byte == b'%' {
            let digits = [iter.next()?, iter.next()?];
            u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
        } else {
            byte
        });
    }
    let decoded = String::from_utf8(bytes).ok()?;
    (encode(&decoded) == server).then_some(decoded)
}

impl Target {
    pub fn remote(server: Option<&str>, client: Option<&str>) -> Self {
        if let Some(id) = client.filter(|s| !s.is_empty()) {
            Self::Client(id.into())
        } else if let Some(id) = server.filter(|s| !s.is_empty()) {
            Self::Server(id.into())
        } else {
            Self::Local
        }
    }

    pub fn resolve<'a>(
        &'a self,
        active: Option<&'a str>,
        clients: &[(&'a str, &str)],
    ) -> Option<&'a str> {
        match self {
            Self::Client(inst) => clients
                .iter()
                .find(|(_, id)| *id == inst)
                .map(|(host, _)| *host),
            Self::Server(host) => Some(host),
            _ => active,
        }
    }

    pub fn token(&self, id: &str, name: &str) -> String {
        let label = name
            .replace('\\', "\\\\")
            .replace('[', "\\[")
            .replace(']', "\\]");
        let address = match self {
            Self::Local => format!("bot:{id}"),
            Self::Chat(chat) => format!("bot-chat:{id}/{chat}"),
            Self::Server(server) => format!("bot:{id}@{}", encode(server)),
            Self::Client(inst) => format!("bot:{id}@client:{inst}"),
        };
        format!("[Bot: {label}]({address})")
    }

    pub fn unavailable(&self, paused: bool, relayed_wsl: bool) -> Option<&'static str> {
        if paused {
            Some("Paused")
        } else if matches!(self, Self::Server(_)) && relayed_wsl {
            Some("Unreachable")
        } else {
            None
        }
    }
}

// The first occurrence of the chat's own bot moves; peer order stays intact.
pub fn order_active<T>(bots: &mut Vec<T>, own: impl Fn(&T) -> bool, self_chats: bool) {
    if let Some(at) = bots.iter().position(own) {
        let me = bots.remove(at);
        if self_chats {
            bots.insert(0, me);
        }
    }
}

pub fn picks(body: &str) -> Vec<Pick> {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\[Bot: ((?:\\[\\\[\]]|[^\\\[\]\n])+)\]\((?:bot:([a-zA-Z0-9_-]+)(?:@client:([a-zA-Z0-9_-]+)|@([a-zA-Z0-9_.~%\-]+))?|bot-chat:([a-zA-Z0-9_-]+)/([a-zA-Z0-9_-]+))\)").unwrap()
    });
    let mut seen = HashSet::new();
    TOKEN
        .captures_iter(body)
        .filter_map(|m| {
            let (id, target) = if let Some(id) = m.get(2) {
                let server = match m.get(4) {
                    Some(written) => Some(decode(written.as_str())?),
                    None => None,
                };
                (
                    id.as_str(),
                    Target::remote(server.as_deref(), m.get(3).map(|v| v.as_str())),
                )
            } else {
                (m.get(5)?.as_str(), Target::Chat(m[6].into()))
            };
            if !seen.insert((id, target.clone())) {
                return None;
            }
            let mut name = String::new();
            let mut chars = m[1].chars();
            while let Some(ch) = chars.next() {
                name.push(if ch == '\\' { chars.next()? } else { ch });
            }
            Some(Pick {
                id: id.into(),
                name,
                target,
            })
        })
        .collect()
}

#[cfg(test)]
#[test]
fn scoped_mentions() {
    let mut rows = vec!["east", "self", "west"];
    order_active(&mut rows, |id| *id == "self", true);
    assert_eq!(rows, ["self", "east", "west"]);
    order_active(&mut rows, |id| *id == "self", false);
    assert_eq!(rows, ["east", "west"]);
    let client = Target::remote(Some("server"), Some("inst-1"));
    assert_eq!(
        client.token("x", "Name"),
        "[Bot: Name](bot:x@client:inst-1)"
    );
    assert_eq!(client.resolve(Some("here"), &[]), None);
    assert_eq!(
        client.resolve(None, &[("one", "other"), ("two", "inst-1")]),
        Some("two")
    );
    assert_eq!(client.unavailable(false, true), None);
    assert_eq!(client.unavailable(true, true), Some("Paused"));
    let server = Target::Server("東 (1)/!~".into());
    assert_eq!(
        server.token("x", "Name"),
        "[Bot: Name](bot:x@%E6%9D%B1%20%281%29%2F%21~)"
    );
    assert_eq!(server.resolve(None, &[]), Some("東 (1)/!~"));
    assert_eq!(server.unavailable(false, true), Some("Unreachable"));
    assert_eq!(server.unavailable(false, false), None);
    assert_eq!(server.unavailable(true, true), Some("Paused"));
    assert_eq!(Target::Local.resolve(Some("here"), &[]), Some("here"));
    let name = r"x\[y](bot:other)";
    let targets = [Target::Local, client, server, Target::Chat("chat".into())];
    let body = targets
        .iter()
        .map(|t| t.token("x", name))
        .collect::<Vec<_>>()
        .join(" ");
    let found = picks(&format!("{body} {body}"));
    assert_eq!(found.len(), 4);
    for (pick, target) in found.iter().zip(targets) {
        assert_eq!(pick.id, "x");
        assert_eq!(pick.name, name);
        assert_eq!(pick.target, target);
    }
    for bad in [
        "%41",
        "%",
        "%ff",
        "%2f",
        "%FF",
        "a/b",
        "client:",
        "client:bad!",
    ] {
        assert!(picks(&format!("[Bot: B](bot:x@{bad})")).is_empty());
    }
}

// A picked address is a reference, not an instruction to send. Pod uses
// a forward route to registered endpoints. A server name is never an ID.
pub fn agent_destination(id: &str, server: &str, kind: &str, selected: &[(&str, &str)]) -> bool {
    let plain = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    };
    matches!(kind, "question" | "handoff")
        && plain(id)
        && plain(server)
        && !server.starts_with('-')
        && selected.contains(&(id, server))
}

#[cfg(test)]
#[test]
fn explicit_address_only() {
    let selected = [("a", "east"), ("b", "west")];
    for kind in ["question", "handoff"] {
        assert!(agent_destination("b", "west", kind, &selected));
        assert!(!agent_destination("a", "west", kind, &selected));
        assert!(!agent_destination("b", "west", kind, &[]));
    }
    assert!(!agent_destination("a", "east", "status", &selected));
    for s in ["", "x y", "x;rm", "--foo", "x'"] {
        assert!(!agent_destination("a", s, "question", &[("a", s)]));
    }
}

// U193. A paired Pod uses its persistent environment id as its installation
// id. A client mention is usable only with the selected Home and both current
// registrations. There is no implicit fallback between --on and --on-client.
pub fn client_pair(
    origin: &str,
    client: &str,
    home: &str,
    registration: &str,
) -> Option<serde_json::Value> {
    let hex = |s: &str, n| s.len() == n && s.bytes().all(|c| c.is_ascii_hexdigit());
    (hex(origin, 32)
        && hex(client, 32)
        && origin != client
        && !home.is_empty()
        && home.len() <= 128
        && home
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        && hex(registration, 64))
    .then(|| {
        serde_json::json!({"origin":origin, "client":client,
            "clientChat":home, "returnBinding":registration})
    })
}

pub fn matches_pick(
    target: &Target,
    bot: &str,
    kind: &str,
    host: &str,
    registration: &str,
    pick: &serde_json::Value,
) -> bool {
    let Some((picked_id, picked_host)) = pick["bot"].as_str().zip(pick["server"].as_str()) else {
        return false;
    };
    pick["binding"] == registration
        && agent_destination(bot, host, kind, &[(picked_id, picked_host)])
        && match target {
            Target::Server(id) => id == host && pick["pair"].is_null(),
            Target::Client(id) => id == host && pick["pair"]["client"] == host,
            _ => false,
        }
}

#[cfg(test)]
#[test]
fn paired_client_requires_exact_home_and_registration() {
    let origin = &"a".repeat(32);
    let host = &"b".repeat(32);
    let back = &"d".repeat(64);
    let pair = client_pair(origin, host, "home_2", back).unwrap();
    assert_ne!(
        Some(&pair),
        client_pair(origin, host, "home_1", back).as_ref()
    );
    assert_ne!(
        Some(&pair),
        client_pair(origin, host, "home_2", &"c".repeat(64)).as_ref()
    );
    assert_eq!(None, client_pair(origin, host, "", back));
    assert_eq!(None, client_pair(origin, host, "home", ""));
    assert_eq!(None, client_pair(host, host, "home", back));
    assert_eq!(None, client_pair(origin, "alias", "home", back));
    let mut pick = serde_json::json!({"binding":"first","bot":"x","server":host,"pair":pair});
    let client = Target::Client(host.clone());
    let server = Target::Server(host.clone());
    assert!(matches_pick(&client, "x", "question", host, "first", &pick));
    assert!(matches_pick(&client, "x", "handoff", host, "first", &pick));
    assert!(!matches_pick(&client, "x", "status", host, "first", &pick));
    assert!(!matches_pick(
        &client, "y", "question", host, "first", &pick
    ));
    assert!(!matches_pick(&client, "x", "question", host, "next", &pick));
    assert!(!matches_pick(
        &server, "x", "question", host, "first", &pick
    ));
    pick["pair"] = serde_json::Value::Null;
    assert!(!matches_pick(
        &client, "x", "question", host, "first", &pick
    ));
    assert!(matches_pick(&server, "x", "question", host, "first", &pick));
}
