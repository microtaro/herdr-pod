//! R396. Orca 1.4.329 codex-mcp-tool-approval, codex-mcp-form-elicitation,
//! acp-form-elicitation and acp-form-field-choices. What an MCP server or an
//! ACP agent asks with a form becomes an approval or a question card.
use super::*;

/// A card shows this much. The asker reads the answer as data, so a form with
/// a field that the card would cut off is not shown at all.
const MAX_FIELDS: usize = 4;
const MAX_OPTIONS: usize = 64;
/// A choice with this value takes its text from `<key>_other`.
const OTHER: &str = "other";

/// Codex asks to run one tool of an MCP server. There is no field to fill in.
pub(super) fn tool_call(p: &V) -> bool {
    let schema = &p["requestedSchema"];
    p["_meta"]["codex_approval_kind"] == "mcp_tool_call"
        && p.get("mode").is_none_or(|mode| mode == "form")
        && (schema.is_null()
            || schema["type"] == "object"
                && schema["properties"].as_object().is_some_and(|fields| fields.is_empty()))
}
pub(super) fn keeps_for_session(p: &V) -> bool {
    let persist = &p["_meta"]["persist"];
    persist == "session" || persist.as_array().is_some_and(|list| list.iter().any(|v| v == "session"))
}
pub(super) fn tool_text(p: &V) -> String {
    let title = Some(p.s("message")).filter(|s| !s.is_empty()).unwrap_or("MCP の道具を使います");
    match &p["_meta"]["tool_params"] {
        V::Null => title.to_owned(),
        input => format!("{title}\n{input}"),
    }
}
/// The reply that Codex's own terminal sends. A cancel refuses this one call
/// and the turn goes on.
pub(super) fn tool_reply(choice: Approval) -> V {
    match choice {
        Approval::Once => json!({"action":"accept","content":null,"_meta":null}),
        Approval::Session => json!({"action":"accept","content":null,"_meta":{"persist":"session"}}),
        Approval::Deny => json!({"action":"cancel","content":null,
            "_meta":{"codex_approval_cancellation_reason":"user"}}),
    }
}

/// Forms were checked with the real agy. Nobody answers one in a quiet or
/// read-only run, where the agent asks in plain words as before.
pub(super) fn offered(agent: &str, config: &V) -> bool {
    agent == "agy" && !config.yes("quiet") && config["permission"] != "read"
}
pub(super) fn capabilities(agent: &str, config: &V) -> V {
    if offered(agent, config) { json!({"elicitation":{"form":{}}}) } else { json!({}) }
}

fn counts(message: &str) -> bool {
    message == "The agent has a question."
        || message.strip_prefix("The agent has ").and_then(|m| m.strip_suffix(" questions."))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}
/// An agy without forms asks through a permission request. Its options are the
/// choices, so an ordinary approval would answer with the first of them.
pub(super) fn interaction(agent: &str, p: &V) -> Option<V> {
    let call = &p["toolCall"];
    if agent != "agy" || !call.s("toolCallId").starts_with("interaction_") {
        return None;
    }
    let mut labels = p["options"].as_array()?.iter().map(|o| o.s("name").to_owned()).collect::<Vec<_>>();
    distinct(&mut labels, |i| p["options"][i].s("optionId").to_owned());
    let options = p["options"].as_array()?.iter().zip(labels)
        .map(|(o, label)| json!({"id":o["optionId"],"label":label})).collect::<Vec<_>>();
    Some(json!([{"id":"q1","question":call["title"].as_str().unwrap_or("質問"),"options":options}]))
}
pub(super) fn chosen(questions: &V, answers: &[V]) -> Option<V> {
    questions[0]["options"].as_array()?.iter().find(|o| Some(&o["label"]) == answers.first()).map(|o| o["id"].clone())
}

/// The card gives back the label. Equal ones also show their value.
fn distinct(labels: &mut [String], value: impl Fn(usize) -> String) {
    let all = labels.to_vec();
    for (i, label) in labels.iter_mut().enumerate() {
        if label.is_empty() || all.iter().filter(|other| *other == label).count() > 1 {
            *label = format!("{label}（{}）", value(i));
        }
    }
}

struct Choice {
    value: String,
    label: String,
}
struct Entry {
    key: String,
    /// The text box that stands beside the choices of this field.
    other: Option<String>,
    /// The choices themselves list "other".
    lists_other: bool,
    required: bool,
    schema: V,
    choices: Option<Vec<Choice>>,
}
pub(super) struct Form {
    fields: Vec<Entry>,
    pub questions: V,
}

fn titled(schema: &V) -> Option<&Vec<V>> {
    match schema.s("type") {
        "boolean" => None,
        "array" => schema["items"]["anyOf"].as_array(),
        _ => schema["oneOf"].as_array(),
    }
}
fn named(schema: &V) -> Option<&Vec<V>> {
    match schema.s("type") {
        "boolean" => None,
        "array" => schema["items"]["enum"].as_array(),
        _ => schema["enum"].as_array(),
    }
}
fn text_box(schema: &V) -> bool {
    schema["type"] == "string"
        && schema["enum"].is_null()
        && schema["oneOf"].is_null()
        && schema["format"].is_null()
}
fn number(schema: &V) -> bool {
    matches!(schema.s("type"), "number" | "integer")
}
fn parse(schema: &V, text: &str) -> Option<V> {
    let text = text.trim();
    // Rust also reads "inf" and "nan".
    if !text.bytes().all(|c| c.is_ascii_digit() || b"+-.eE".contains(&c)) {
        return None;
    }
    let value: f64 = text.parse().ok().filter(|v: &f64| v.is_finite())?;
    if schema["minimum"].as_f64().is_some_and(|low| value < low)
        || schema["maximum"].as_f64().is_some_and(|high| value > high)
    {
        return None;
    }
    if schema["type"] == "number" {
        return Some(json!(value));
    }
    (value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0).then(|| json!(value as i64))
}

impl Form {
    /// None when the card could not show every field.
    pub(super) fn read(p: &V) -> Option<Self> {
        let schema = &p["requestedSchema"];
        let fields = schema["properties"].as_object()?;
        // agy opens with only a count. The title of each field is the question.
        let message = p["message"].as_str().map(|m| if counts(m) { "" } else { m })?;
        if p["mode"] != "form"
            || fields.values().any(|f| !matches!(f.s("type"), "string" | "boolean" | "array" | "number" | "integer"))
        {
            return None;
        }
        let required: Vec<&str> = match &schema["required"] {
            V::Null => vec![],
            list => list.as_array()?.iter().map(|k| k.as_str().filter(|k| fields.contains_key(*k))).collect::<Option<_>>()?,
        };
        let beside = |key: &str| fields.get(key).is_some_and(text_box) && !required.contains(&key);
        let mut pairs = std::collections::HashMap::new();
        for (key, field) in fields {
            let lists_other = titled(field).is_some_and(|list| list.iter().any(|c| c["const"] == OTHER));
            let direct = format!("{key}_other");
            if lists_other && beside(&direct) {
                pairs.insert(key.as_str(), (direct, true));
            } else if !required.contains(&key.as_str())
                && (field["type"] == "array" || field["type"] == "string" && !(field["enum"].is_null() && field["oneOf"].is_null()))
                && let Some(other) = ["__other", "_custom", "_other"].iter().map(|end| format!("{key}{end}")).find(|k| beside(k))
            {
                pairs.insert(key.as_str(), (other, false));
            }
        }
        let keys: Vec<&String> = fields.keys().filter(|key| pairs.values().all(|(other, _)| other != *key)).collect();
        if keys.is_empty() || keys.len() > MAX_FIELDS {
            return None;
        }
        let mut form = Self { fields: vec![], questions: json!([]) };
        for (i, key) in keys.into_iter().enumerate() {
            let field = &fields[key];
            let (other, lists_other) = pairs.remove(key.as_str()).map_or((None, false), |(k, listed)| (Some(k), listed));
            let needed = required.contains(&key.as_str());
            if titled(field).or(named(field)).is_some_and(|list| list.len() > MAX_OPTIONS) {
                return None;
            }
            let mut notes = vec![];
            let choices = if field["type"] == "boolean" {
                Some(vec![Choice { value: "true".into(), label: "はい".into() }, Choice { value: "false".into(), label: "いいえ".into() }])
            } else if let Some(list) = titled(field) {
                let mut choices = vec![];
                for c in list {
                    let value = c["const"].as_str()?;
                    if lists_other && value == OTHER {
                        continue;
                    }
                    notes.push(c["description"].clone());
                    choices.push(Choice { value: value.into(), label: Some(c.s("title")).filter(|s| !s.is_empty()).unwrap_or(value).into() });
                }
                Some(choices)
            } else if let Some(list) = named(field) {
                Some(list.iter().map(|v| v.as_str().map(|v| Choice { value: v.into(), label: v.into() })).collect::<Option<Vec<_>>>()?)
            } else {
                None
            };
            let choices = choices.map(|mut list| {
                let mut labels = list.iter().map(|c| c.label.clone()).collect::<Vec<_>>();
                distinct(&mut labels, |i| list[i].value.clone());
                for (choice, label) in list.iter_mut().zip(labels) { choice.label = label; }
                list
            });
            if choices.as_ref().is_some_and(Vec::is_empty) && other.is_none() || field["type"] == "array" && choices.is_none() {
                return None;
            }
            let defaults = match &field["default"] {
                V::Array(list) => list.clone(),
                V::Bool(v) => vec![json!(v.to_string())],
                V::Null => vec![],
                v => vec![v.clone()],
            };
            let mut choices = choices;
            for c in choices.iter_mut().flatten() {
                if defaults.iter().any(|v| *v == c.value.as_str()) {
                    c.label.push_str(" (Recommended)");
                }
            }
            let own: Vec<&str> = ["title", "description"].iter().map(|k| field.s(k)).filter(|s| !s.is_empty()).collect();
            let mut parts: Vec<&str> = vec![];
            // The message covers the whole form, so only the first card opens with it.
            for part in Some(message).filter(|m| !m.is_empty() && (i == 0 || own.is_empty())).into_iter().chain(own) {
                if !parts.contains(&part) {
                    parts.push(part);
                }
            }
            let id = format!("q{}", i + 1);
            let mut q = json!({"id":id,"question":if parts.is_empty() { key.clone() } else { parts.join("\n\n") },
                "multiSelect":field["type"]=="array","skippable":!needed});
            if !field.s("title").is_empty() {
                q["header"] = field["title"].clone();
            }
            if let Some(list) = &choices {
                q["options"] = list.iter().enumerate().map(|(k, c)| {
                    let mut option = json!({"id":format!("o{}", k + 1),"label":c.label});
                    if let Some(note) = notes.get(k).filter(|n| n.is_string()) {
                        option["description"] = note.clone();
                    }
                    option
                }).collect();
            }
            q["freeTextQuestionId"] = if choices.is_none() || other.is_some() { json!(id) } else { V::Null };
            if choices.is_none() {
                let filled = number(field) || needed && field.n("minLength") >= 1;
                q["freeTextInput"] = json!({"allowEmpty":!filled,"typedValue":number(field)||!field["format"].is_null()});
            }
            form.questions.as_array_mut()?.push(q);
            form.fields.push(Entry { key: key.clone(), other, lists_other, required: needed, schema: field.clone(), choices });
        }
        Some(form)
    }
    /// The answers in the order of the questions, by the values of the form.
    /// Err names the field whose answer does not fit.
    pub(super) fn content(&self, answers: &[V]) -> std::result::Result<V, usize> {
        let mut out = json!({});
        for (i, field) in self.fields.iter().enumerate() {
            let said: Vec<&str> = match answers.get(i) {
                Some(V::String(s)) => vec![s],
                Some(V::Array(list)) => list.iter().filter_map(V::as_str).collect(),
                _ => vec![],
            };
            let Some(choices) = &field.choices else {
                let text = said.first().copied().unwrap_or_default();
                if text.is_empty() && !field.required {
                    continue;
                }
                out[&field.key] = if number(&field.schema) { parse(&field.schema, text).ok_or(i)? } else { json!(text) };
                continue;
            };
            if said.is_empty() {
                continue;
            }
            let (mut values, mut typed) = (vec![], None);
            for text in said {
                match choices.iter().find(|c| c.label == text) {
                    Some(c) => values.push(c.value.as_str()),
                    None => typed = Some(text),
                }
            }
            if field.lists_other && typed.is_some() {
                values.push(OTHER);
            }
            if field.schema["type"] == "array" {
                out[&field.key] = json!(values);
            } else if let Some(value) = values.first() {
                out[&field.key] = if field.schema["type"] == "boolean" { json!(*value == "true") } else { json!(value) };
            }
            if let (Some(key), Some(text)) = (&field.other, typed) {
                out[key] = json!(text);
            }
        }
        Ok(out)
    }
}

pub(super) enum Reply {
    Withdrawn,
    Unsupported,
    Given(V),
}
impl Live {
    pub(super) fn fill_form(&mut self, request: &V, sink: &mut impl Sink) -> Result<Reply> {
        let Some(mut form) = Form::read(&request["params"]) else {
            return Ok(Reply::Unsupported);
        };
        loop {
            let Some(answers) = self.question(request, sink, &form.questions)? else {
                return Ok(Reply::Withdrawn);
            };
            let Some(answers) = answers else {
                return Ok(Reply::Given(json!({"action":"cancel"})));
            };
            match form.content(&answers) {
                Ok(content) => return Ok(Reply::Given(json!({"action":"accept","content":content}))),
                Err(i) => {
                    // The asker would refuse it. Nothing was sent, so ask again.
                    let note = "\n\n範囲内の数値で答えてください。";
                    let text = form.questions[i].s("question").trim_end_matches(note).to_owned();
                    form.questions[i]["question"] = json!(text + note);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_calls_are_told_from_forms() {
        let call = json!({"mode":"form","_meta":{"codex_approval_kind":"mcp_tool_call","persist":["session","always"],"tool_params":{"text":"a"}},
            "message":"Allow?","requestedSchema":{"type":"object","properties":{}}});
        assert!(tool_call(&call) && keeps_for_session(&call));
        assert_eq!(tool_text(&call), "Allow?\n{\"text\":\"a\"}");
        for (key, value) in [("mode", json!("url")), ("_meta", V::Null),
            ("requestedSchema", json!({"type":"object","properties":{"a":{"type":"string"}}}))] {
            let mut other = call.clone();
            other[key] = value;
            assert!(!tool_call(&other), "{key}");
        }
        let mut once = call;
        once["_meta"]["persist"] = json!("always");
        assert!(!keeps_for_session(&once));
    }

    // The request that agy 1.6.7 sent on 2027-01-02.
    #[test]
    fn choices_return_their_values() {
        let p = json!({"mode":"form","message":"The agent has 2 questions.","requestedSchema":{"type":"object","properties":{
            "q1":{"type":"string","title":"飲み物は？","oneOf":[{"const":"1","title":"お茶"},{"const":"2","title":"水"}]},
            "q1_other":{"type":"string","title":"Other"},
            "q2":{"type":"array","title":"付け合わせは？","items":{"anyOf":[{"const":"1","title":"卵"},{"const":"2","title":"のり"}]}},
            "q2_other":{"type":"string","title":"Other"}}}});
        let form = Form::read(&p).unwrap();
        assert_eq!(form.questions.as_array().unwrap().len(), 2);
        assert_eq!(form.questions[0]["question"], "飲み物は？");
        assert_eq!(form.questions[1]["question"], "付け合わせは？");
        assert!(form.questions[1].yes("multiSelect") && form.questions[0]["freeTextQuestionId"] == "q1");
        let content = |answers: V| form.content(answers.as_array().unwrap()).unwrap();
        assert_eq!(content(json!(["水", ["卵", "のり"]])), json!({"q1":"2","q2":["1","2"]}));
        assert_eq!(content(json!(["牛乳", ["卵", "ねぎ"]])), json!({"q1_other":"牛乳","q2":["1"],"q2_other":"ねぎ"}));
        assert_eq!(content(json!([null, []])), json!({}));
    }

    #[test]
    fn an_interaction_is_answered_by_the_chosen_option() {
        let p = json!({"toolCall":{"toolCallId":"interaction_1","title":"昼は？"},
            "options":[{"optionId":"a","name":"そば","kind":"allow_once"},{"optionId":"b","name":"パン","kind":"allow_once"}]});
        let questions = interaction("agy", &p).unwrap();
        assert_eq!(chosen(&questions, &[json!("パン")]), Some(json!("b")));
        assert_eq!(chosen(&questions, &[V::Null]), None);
        assert!(interaction("grok", &p).is_none());
        assert!(interaction("agy", &json!({"toolCall":{"toolCallId":"call_1"},"options":[]})).is_none());
        assert!(counts("The agent has a question.") && !counts("The agent has questions."));
    }

    // The card gives back the label, so two equal ones would pick the first.
    #[test]
    fn equal_labels_keep_their_own_values() {
        let p = json!({"mode":"form","message":"入力","requestedSchema":{"type":"object","properties":{
            "env":{"type":"string","oneOf":[{"const":"p1","title":"本番"},{"const":"p2","title":"本番"},{"const":"t","title":"試験"},{"const":"n","title":""}]}}}});
        let form = Form::read(&p).unwrap();
        let labels = form.questions[0]["options"].as_array().unwrap().iter().map(|o| o.s("label")).collect::<Vec<_>>();
        assert_eq!(labels, ["本番（p1）", "本番（p2）", "試験", "n"]);
        assert_eq!(form.content(&[json!("本番（p2）")]), Ok(json!({"env":"p2"})));
        assert_eq!(form.content(&[json!("n")]), Ok(json!({"env":"n"})));
        let p = json!({"toolCall":{"toolCallId":"interaction_1","title":"どちら？"},
            "options":[{"optionId":"a","name":"同じ"},{"optionId":"b","name":"同じ"}]});
        let questions = interaction("agy", &p).unwrap();
        assert_eq!(chosen(&questions, &[json!("同じ（b）")]), Some(json!("b")));
    }

    #[test]
    fn typed_fields_are_checked() {
        let p = json!({"mode":"form","message":"入力","requestedSchema":{"type":"object","required":["count","name"],"properties":{
            "count":{"type":"integer","minimum":1,"maximum":9},"memo":{"type":"string"},"name":{"type":"string","minLength":1},
            "sure":{"type":"boolean","default":true}}}});
        let form = Form::read(&p).unwrap();
        let answers = |count: &str| vec![json!(count), json!(""), json!("甲"), json!("はい (Recommended)")];
        assert_eq!(form.content(&answers("3")), Ok(json!({"count":3,"name":"甲","sure":true})));
        for wrong in ["", "0", "10", "2.5", "nan", "0x3"] {
            assert_eq!(form.content(&answers(wrong)), Err(0), "{wrong}");
        }
        assert!(!form.questions[0]["freeTextInput"].yes("allowEmpty") && form.questions[1]["freeTextInput"].yes("allowEmpty"));
    }

    #[test]
    fn a_form_that_would_be_cut_is_not_shown() {
        let form = |fields: V| json!({"mode":"form","message":"入力","requestedSchema":{"type":"object","properties":fields}});
        let text = || json!({"type":"string"});
        assert!(Form::read(&form(json!({"a":text(),"b":text(),"c":text(),"d":text()}))).is_some());
        assert!(Form::read(&form(json!({"a":text(),"b":text(),"c":text(),"d":text(),"e":text()}))).is_none());
        assert!(Form::read(&form(json!({}))).is_none());
        assert!(Form::read(&form(json!({"a":{"type":"object"}}))).is_none());
        assert!(Form::read(&form(json!({"a":{"type":"array","items":{"type":"string"}}}))).is_none());
        let mut missing = form(json!({"a":text()}));
        missing["requestedSchema"]["required"] = json!(["b"]);
        assert!(Form::read(&missing).is_none());
    }
}
