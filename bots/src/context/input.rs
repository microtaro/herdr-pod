//! Host observations stay beside the message. Never derive authority or quote
//! boundaries from text, user-supplied options, or a later schedule revision.
use super::*;

pub(crate) fn fields(m: &V) -> V {
    if let Some(card) = m["card"].as_str() {
        return serde_json::from_str::<V>(card).unwrap_or_default()["hostInput"].clone();
    }
    m["card"]["hostInput"].clone()
}

// Strip only host metadata from a copy leaving the store. The transcript
// exposes an object, while mailbox and history readers return JSON text.
pub(crate) fn for_output(row: &mut V) -> Result<()> {
    let Some(card) = row.get_mut("card") else {
        return Ok(());
    };
    let mut parsed;
    let encoded = card.is_string();
    let visible = if let Some(raw) = card.as_str() {
        parsed = serde_json::from_str::<V>(raw)?;
        &mut parsed
    } else {
        &mut *card
    };
    if let Some(map) = visible.as_object_mut()
        && map.remove("hostInput").is_some()
    {
        if map.is_empty() {
            *card = V::Null;
        } else if encoded {
            *card = V::String(visible.to_string());
        }
    }
    Ok(())
}

pub(crate) fn has_memory_source(m: &V) -> bool {
    !m.s("memorySource").is_empty() || !fields(m).s("memorySource").is_empty()
}

pub(crate) fn personal(m: &V) -> bool {
    if !m["source"].is_null()
        || !m["from"].is_null()
        || !m["origin"].is_null()
        || !m["automationRun"].is_null()
        || !m.s("memorySource").is_empty()
        || !matches!(m.s("role"), "owner" | "copy")
        || matches!(
            m.s("purpose"),
            "takeover" | "github" | "offer-answer" | "greeting" | "greeting-retry"
        )
    {
        return false;
    }
    let saved = fields(m);
    saved["origin"].is_null() && saved.s("memorySource").is_empty()
}

pub(crate) fn save(db: &Store, chat: &str, mid: i64, fields: &V) -> Result<()> {
    ensure!(db.exec(
        "UPDATE messages SET card=json_patch(coalesce(card,'{}'),json_object('hostInput',json(?))) WHERE id=? AND chat=?",
        params![fields,mid,chat])? == 1, "送信元の会話を確認できません");
    Ok(())
}

pub(crate) fn quoted(body: &str) -> V {
    json!({"quoted":[[0, body.encode_utf16().count()]],"bodyHash":hash(body)})
}

pub(crate) fn automation(spec: &V, body: &str) -> V {
    // event can advance as more occurrences fold into the same execution.
    let event = spec.get("sentEvent").unwrap_or(&spec["event"]);
    let label = memorylog::automation_label(spec, event);
    let mut input = json!({"memorySource":label});
    if !input.s("memorySource").is_empty()
        && !event.s("source").is_empty()
        && !event.s("event").is_empty()
    {
        let mut trigger = json!({"source":event["source"],"event":event["event"]});
        for key in ["actor", "actorId", "place"] {
            if !event.s(key).is_empty() {
                trigger[key] = event[key].clone();
            }
        }
        input["triggeredBy"] = trigger;
    }
    if let Some(prompt) = spec["instruction"]
        .as_str()
        .filter(|s| body.starts_with(*s))
    {
        let end = prompt.encode_utf16().count();
        input["origin"] = json!("automation-run");
        input["instructionsLength"] = json!(end);
        if prompt.len() < body.len() {
            input["quoted"] = json!([[end, body.encode_utf16().count()]]);
            input["bodyHash"] = json!(hash(body));
        }
    }
    input
}

// A received request carries the event for the record. Its memory source and
// permissions remain those of a request, even on a subsequent hand-off.
pub(crate) fn request_trigger(m: &V) -> V {
    let saved = fields(m);
    if m["role"] == "peer" {
        saved["requestTrigger"].clone()
    } else if !saved.s("memorySource").is_empty() {
        saved["triggeredBy"].clone()
    } else {
        V::Null
    }
}

fn delimiter(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

// Antigravity recognizes a slash command anywhere in a text block. Only
// transform the provider copy of host context and attributed quotes.
pub(crate) fn escape(agent: &str, text: &str) -> String {
    if agent != "agy" || !text.contains('/') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    for part in text.split_inclusive(delimiter) {
        if let Some(rest) = part.strip_prefix('/')
            && !rest.trim_end_matches(delimiter).is_empty()
            && !rest.contains('/')
        {
            out.push_str("/\u{200b}");
            out.push_str(rest);
        } else {
            out.push_str(part);
        }
    }
    out
}

pub(crate) fn words(agent: &str, m: &V, text: &str) -> String {
    if agent != "agy" {
        return text.to_owned();
    }
    let saved = fields(m);
    let Some(spans) = saved["quoted"].as_array() else {
        return text.to_owned();
    };
    if saved["bodyHash"] != hash(text) {
        return text.to_owned();
    }
    // Walk in UTF-16 units, slicing only at verified UTF-8 character boundaries.
    let mut units = 0usize;
    let mut bytes = 0;
    let mut chars = text.chars();
    let mut boundary = |at: &V| -> Option<usize> {
        let end = usize::try_from(at.as_u64()?).ok()?;
        while units < end {
            let ch = chars.next()?;
            units += ch.len_utf16();
            bytes += ch.len_utf8();
        }
        (units == end).then_some(bytes)
    };
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for span in spans {
        let (Some(start), Some(end)) = (boundary(&span[0]), boundary(&span[1])) else {
            return text.to_owned();
        };
        out.push_str(&text[last..start]);
        out.push_str(&escape(agent, &text[start..end]));
        last = end;
    }
    out.push_str(&text[last..]);
    out
}

#[test]
fn agy_only_escapes_context_and_quoted_words() {
    let prompt = "/plan 🙂";
    let body = "/plan 🙂\n\nx /compact now";
    let spec = json!({"instruction":prompt,"title":"test"});
    let input = automation(&spec, body);
    assert_eq!(input["instructionsLength"], 8);
    assert_eq!(input["quoted"], json!([[8, 24]]));
    assert_eq!(input["memorySource"], "Automation test");
    assert!(input["triggeredBy"].is_null());
    let m = json!({"body":body,"card":{"hostInput":input},"role":"automation"});
    let actual = words("agy", &m, body);
    assert_eq!(actual, "/plan 🙂\n\nx /\u{200b}compact now");
    assert_eq!(m["body"], body);
    for agent in ["codex", "claude", "pi"] {
        assert_eq!(words(agent, &m, body), body);
    }
    let changed = "new /plan /compact";
    assert_eq!(words("agy", &m, changed), changed);
    assert!(automation(&spec, prompt)["quoted"].is_null());
    let mismatch = automation(&spec, changed);
    assert!(mismatch["quoted"].is_null() && mismatch["origin"].is_null());
    assert_eq!(mismatch["memorySource"], "Automation test");
    let raw = "/a / /a/b //b x/c\u{85}/d\u{feff}/e\n/f";
    assert_eq!(
        escape("agy", raw),
        "/\u{200b}a / /a/b //b x/c\u{85}/\u{200b}d\u{feff}/\u{200b}e\n/\u{200b}f"
    );

    let text = "/a /b /c";
    let mut spans = quoted(text);
    spans["quoted"] = json!([[0, 2], [6, 8]]);
    assert_eq!(
        words("agy", &json!({"card":{"hostInput":spans}}), text),
        "/\u{200b}a /b /\u{200b}c"
    );
    let mut bad = m.clone();
    bad["card"]["hostInput"]["quoted"] = json!([[0, 7]]);
    assert_eq!(words("agy", &bad, body), body);
}

#[test]
fn delivery_origin_and_trigger_are_distinct() {
    let bare = json!({"role":"owner","attachments":"[]","purpose":""});
    let trigger = json!({"source":"github","event":"comment","actor":"A"});
    let chat = json!({"kind":"home"});
    for (stamp, person) in [
        (json!({"triggeredBy":trigger,"memorySource":""}), true),
        (json!({"memorySource":"GitHub"}), false),
        (
            json!({"memorySource":"GitHub","triggeredBy":trigger}),
            false,
        ),
        (json!({"origin":"automation-run"}), false),
        (json!({"quoted":[[0,3]]}), true),
    ] {
        let mut row = bare.clone();
        row["card"] = json!({"hostInput":stamp});
        assert_eq!(personal(&row), person);
        assert_eq!(super::owner(&chat, &row), person);
        assert_eq!(
            request_trigger(&row).is_object(),
            stamp["triggeredBy"].is_object() && !stamp.s("memorySource").is_empty()
        );
    }
    for purpose in ["greeting", "offer-answer", "takeover"] {
        let mut row = bare.clone();
        row["purpose"] = json!(purpose);
        assert!(!personal(&row));
    }
    let event = json!({"source":"github","event":"comment","place":"GitHub org/repo","actor":"A","actorId":"1","url":"https://example.org/a"});
    let saved = automation(
        &json!({"sentEvent":event,"event":{"source":"github","actor":"B"},"instruction":"go"}),
        "go",
    );
    assert_eq!(
        saved["memorySource"],
        "GitHub org/repo, A <https://example.org/a>"
    );
    assert_eq!(saved["triggeredBy"]["actorId"], "1");
    let no_actor = automation(
        &json!({"event":{"source":"github","event":"ci_failed"}}),
        "test",
    );
    assert_eq!(no_actor["memorySource"], "GitHub");
    assert_eq!(
        no_actor["triggeredBy"],
        json!({"source":"github","event":"ci_failed"})
    );
}
