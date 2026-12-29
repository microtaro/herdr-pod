//! Display projections only. The full task spec is retained for the worker.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn utf16_prefix(text: &str, units: usize) -> &str {
    let mut n = 0;
    for (index, ch) in text.char_indices() {
        n += ch.len_utf16();
        if n > units {
            return &text[..index];
        }
    }
    text
}
fn line(s: &str, limit: usize, mark: &str) -> (String, bool) {
    let text = s
        .split(|c: char| c.is_whitespace() || c == '\u{feff}')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.encode_utf16().count() <= limit {
        return (text, false);
    }
    let body = utf16_prefix(&text, limit - mark.encode_utf16().count()).trim_end();
    (format!("{body}{mark}"), true)
}
pub fn brief(spec: &str) -> (String, bool) {
    line(spec, 160, "…")
}

// A coordinator's task title is plain text. Preserve code spans, globs,
// snake_case names and arithmetic; strip paired Markdown markers.
pub(super) fn heading(raw: &str) -> String {
    static MARKER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:#{1,6}|>|[-*+]|\d+[.)])(?:\s+|$)").unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\[([^\[\]]*(?:\[[^\[\]]*\][^\[\]]*)*)\]\((?:\\.|[^()\\]|\([^()]*\))*\)")
            .unwrap()
    });
    static EMPHASIS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?P<p>^|[^\p{L}\p{N}_*/\\])(?:\*\*(?P<a>[^\s*](?:[^*]*?[^\s*])?)\*\*|__(?P<b>[^\s_](?:[^_]*?[^\s_])?)__|\*(?P<c>[^\s*](?:[^*]*?[^\s*])?)\*|_(?P<d>[^\s_](?:[^_]*?[^\s_])?)_)(?P<q>$|[^\p{L}\p{N}_*])").unwrap()
    });
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"``([^`]+)``|`([^`]+)`").unwrap());
    static SLOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x01(\d+)\x02").unwrap());
    let line = utf16_prefix(raw, 4000).replace(['\x01', '\x02'], "");
    let mut code = Vec::new();
    let line = CODE.replace_all(&line, |c: &regex::Captures<'_>| {
        code.push(c.get(1).or_else(|| c.get(2)).unwrap().as_str().to_owned());
        format!("\x01{}\x02", code.len() - 1)
    });
    let mut text = MARKER.replace(line.trim(), "").into_owned();
    for _ in 0..8 {
        let s = LINK.replace_all(&text, "$1");
        let next = EMPHASIS.replace_all(&s, "$p$a$b$c$d$q");
        if text == next {
            break;
        }
        text = next.into_owned();
    }
    SLOT.replace_all(&text, |c: &regex::Captures<'_>| {
        code[c[1].parse::<usize>().unwrap()].clone()
    })
    .trim()
    .into()
}
pub fn metadata(p: &mut V, display: &str) {
    let mut title = line(p.s("title"), 80, "...").0;
    if title.is_empty() {
        let first = p.s("spec").lines().map(heading).find(|v| !v.is_empty());
        title = line(first.as_deref().unwrap_or(p.s("spec")), 80, "...").0;
    }
    let name = line(p.s(display), 160, "...").0;
    p[display] = if name.is_empty() {
        json!(title)
    } else {
        json!(name)
    };
    p["title"] = json!(title);
}
