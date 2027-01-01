//! Wording guidance for a posted question. Never edit the owner's copy.
//! Work in the same UTF-16 limits as Orca 1.4.329. No model calls.
use super::*;
use crate::task_text::utf16_prefix;
use regex::Regex;
use std::sync::LazyLock;

fn prose(text: &str) -> String {
    let text = utf16_prefix(text, 8000);
    // Pair identical backtick runs. Single and double runs may only pair
    // on their own line. Index by byte position so unmatched runs stay visible.
    let mut close = std::collections::HashMap::new();
    let mut pairs = Vec::new();
    let bytes = text.as_bytes();
    let (mut line, mut end) = (0, bytes.len());
    while end > 0 {
        let start = end - 1;
        if bytes[start] != b'\x60' {
            line += usize::from(bytes[start] == b'\n');
            end = start;
            continue;
        }
        let mut left = start;
        while left > 0 && bytes[left - 1] == b'\x60' {
            left -= 1;
        }
        let n = end - left;
        if let Some(right) = close.insert((n, if n > 2 { 0 } else { line }), end) {
            pairs.push((left, right));
        }
        end = left;
    }
    let mut visible = String::new();
    let mut cursor = 0;
    for (left, right) in pairs.into_iter().rev() {
        if left >= cursor {
            visible.push_str(&text[cursor..left]);
            visible.push(' ');
            cursor = right;
        }
    }
    visible.push_str(&text[cursor..]);
    static LINKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\[[^\[\]\n]*\])\([^\s\[\]()]*\)").unwrap());
    let labels = LINKS.replace_all(&visible, "$1");
    let mut words = String::new();
    for word in labels.split_whitespace() {
        words.push(' ');
        if let Some(pos) = word.find("://") {
            words.push_str(
                word[..pos]
                    .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "+.-".contains(c)),
            );
            words.push(' ');
            let end = word
                .trim_end_matches(['.', ',', ';', ':', '!', '?', '？', '؟', ')'])
                .len();
            words.push_str(&word[end..]);
        } else {
            words.push_str(word);
        }
    }
    words
}

pub(crate) fn question(text: &str) -> bool {
    prose(text).contains(['?', '？', '؟', '՞'])
}

fn choices(text: &str) -> bool {
    static CHOICES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r#"(?i:(?-u:\b)(?:reply|answer|say)\s+(?:with\s+)?(?:e\.g\.\s*)?[*"“'\x60]|"#,
        r"(?-u:\b)(?:pick(?: one)?|choose|options?)\s*:|\(recommended\)|,\s*recommended\))|",
        r"\(\s*[a-dA-D1-4]\s*\)\s|(?:^|\s)[A-D]\)\s|(?-u:\b)(?:Option [A-D1-4]|[A-D]/[A-D])(?-u:\b)|",
        r"(?i:(?-u:\b)(?:reply|answer|say)\s+(?:with\s+)?)[A-D1-4](?:[\s,.;]|$)"
    )).unwrap()
    });
    CHOICES.is_match(text)
}

fn jargon(text: &str) -> bool {
    static IDS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(?:(?:ctx|task|msg|wf|run)_[0-9a-z]{8,}|[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12})$").unwrap()
    });
    static FUSED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[a-z]{12}[A-Z0-9]|[a-z]{22}").unwrap());
    static PATH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:/|\\\\|(?:~|\.{1,2}|[a-zA-Z]:)[/\\])").unwrap());
    let mut long = 0;
    for word in text.split_whitespace() {
        if PATH.is_match(word.trim_start_matches(|c| r#"([{<"'“‘"#.contains(c) || c == '\x60'))
        {
            continue;
        }
        if word.contains("orca_session_id:") {
            return true;
        }
        for piece in word.split(|c| r#"/+,;:()[]{}<>"'“”‘’|=*"#.contains(c) || c == '\x60')
        {
            let id = utf16_prefix(piece, 200).trim_matches(['.', '!', '?', '…', '-']);
            if id.len() < 8 {
                continue;
            }
            if IDS.is_match(id)
                || id
                    .split(|c: char| !matches!(c,'0'..='9'|'a'..='f'))
                    .any(|s| {
                        s.len() >= 12
                            && s.bytes().any(|b| b.is_ascii_digit())
                            && s.bytes().any(|b| b.is_ascii_lowercase())
                    })
            {
                return true;
            }
            long += usize::from(FUSED.is_match(id));
            if long >= 2 {
                return true;
            }
        }
    }
    false
}

pub(super) fn advice(p: &V) -> V {
    let ask = &p["ask"];
    let comment = p.s("comment");
    let mut long_context = false;
    let mut prose_choices = false;
    let mut no_question = false;
    let mut no_ask = false;
    let mut long_question = false;
    let words;
    if let Some(qs) = ask["questions"].as_array() {
        let context = ask.s("context").trim();
        long_context = context.encode_utf16().count() > 300
            || context
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count()
                > 5;
        let mut all = vec![prose(context)];
        let mut bare = all.clone();
        for q in qs {
            let prompt = q.s("prompt");
            no_question |= !question(prompt);
            long_question |= prompt.encode_utf16().count() > 140;
            all.push(prose(prompt));
            let options = q["options"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if options.is_empty() {
                bare.push(prose(prompt));
            }
            for o in options {
                all.push(prose(o.s("label")));
                all.push(prose(o.s("detail")));
            }
        }
        if bare.len() > 1 {
            prose_choices = choices(&bare.join("\n"));
        }
        words = all.join("\n");
    } else {
        static END: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\n\s*(?:\n|(?:[-*]|[0-9]+[.)])\s)").unwrap());
        let lead = utf16_prefix(comment, 8000).trim_start();
        let first = END.find(lead).map_or(lead, |m| &lead[..m.start()]);
        long_question = first.encode_utf16().count() > 300;
        words = prose(comment);
        no_ask = !question(comment);
        prose_choices = choices(&words);
    }
    let mut codes = Vec::new();
    let mut tip = "";
    for (found, code, note) in [
        (
            prose_choices,
            "prose_choices",
            "選択肢は本文に並べず、質問の選択ボタンとして指定してください。",
        ),
        (
            no_question,
            "no_question",
            "質問の文末に疑問符を付けてください。",
        ),
        (
            no_ask,
            "no_ask",
            "質問が書かれていません。別の会話で回答を待っている場合は進行中にしてください。",
        ),
        (
            long_question,
            "long_question",
            "質問は140文字以内の1行を目安にし、理由は説明欄に書いてください。",
        ),
        (
            long_context,
            "long_context",
            "説明を短くするか、詳細へのリンクを添えてください。",
        ),
        (
            jargon(&words),
            "jargon",
            "識別子やハッシュが何を指すのか説明するか、リンクにしてください。",
        ),
    ] {
        if found {
            if codes.is_empty() {
                tip = note;
            }
            codes.push(code);
        }
    }
    if codes.is_empty() {
        V::Null
    } else {
        json!({"codes":codes,"tip":format!("投稿しました。{tip} 書き直す場合はもう一度回答待ちにしてください。")})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_question_marks() {
        for s in [
            "確認 https://example.test/?q=ok",
            "``a?``",
            "[資料](file?a)",
            "```\na?\n```",
            "`?`",
        ] {
            assert!(!question(s), "{s}");
        }
        for s in [
            "[進めますか？](file?a)",
            "続行 https://example.test/？",
            "ok https://e.a/a?!)",
            "ok؟",
            "ok՞",
            "`unclosed?",
            "`x?\n`",
            "``a?```",
            "[ok](a ? b)",
        ] {
            assert!(question(s), "{s}");
        }
        assert!(!question(&format!("{}?", "🍒".repeat(4000))));
        assert!(question(&format!("{}?", "🍒".repeat(3999))));
    }

    #[test]
    fn posted_question_order_and_options() {
        let ask = |prompt: &str, options: V| {
            advice(&json!({"ask":{"context":"説明".repeat(151),
            "questions":[{"prompt":prompt,"options":options}]}}))
        };
        let text = format!("Reply A or B. task_12345678 {}", "x".repeat(141));
        let a = ask(&text, json!([]));
        assert_eq!(
            a["codes"],
            json!([
                "prose_choices",
                "no_question",
                "long_question",
                "long_context",
                "jargon"
            ])
        );
        assert!(a.s("tip").contains("選択ボタン"));
        assert_eq!(
            ask("Options: A/B?", json!([{"label":"A"},{"label":"B"}]))["codes"],
            json!(["long_context"])
        );
        assert_eq!(advice(&json!({"comment":"Reply a little later?"})), V::Null);
        assert_eq!(
            advice(&json!({"comment":"reply 1 now"}))["codes"],
            json!(["prose_choices", "no_ask"])
        );
        assert_eq!(
            advice(&json!({"comment":"https://a.test/?x"}))["codes"],
            json!(["no_ask"])
        );
    }

    #[test]
    fn references_in_paths_and_details() {
        for stem in ["/tmp/", "~/", "./", "../", "D:\\", "\\\\desk\\"] {
            assert_eq!(
                advice(&json!({"comment":format!("check {stem}task_12345678 ?")})),
                V::Null
            );
        }
        assert_eq!(
            advice(&json!({"comment":"確認？\n\n".to_string()+&"詳".repeat(501)})),
            V::Null
        );
        assert_eq!(
            advice(&json!({"comment":"説明？ abc3df22aa45"}))["codes"],
            json!(["jargon"])
        );
        assert_eq!(
            advice(&json!({"comment":"説明？ 1234567890123456"})),
            V::Null
        );
        assert_eq!(
            advice(
                &json!({"ask":{"questions":[{"prompt":"OK?","options":[{"label":"a","detail":"run_01234567"}]}]}})
            )["codes"],
            json!(["jargon"])
        );
    }
}
