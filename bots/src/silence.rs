//! Quiet replies and the visible portion of a mixed reply. Marker-only
//! decisions happen before trimming, so a real sentence cannot become silent.
use regex::Regex;
use std::sync::LazyLock;

const MARKER: &str = "NO_REPLY";
const DRESS: [char; 3] = ['`', '*', '_'];

fn only_line(s: &str) -> bool {
    let Some(suffix) = s.trim_start_matches(DRESS).strip_prefix(MARKER) else {
        return false;
    };
    suffix
        .chars()
        .all(|c| matches!(c, '`' | '*' | '_' | '.' | '!'))
        || (!suffix.starts_with('_')
            && suffix.chars().take(17).count() <= 16
            && !suffix.contains(char::is_whitespace))
}
pub fn silent(s: &str) -> bool {
    if !s.contains(MARKER) {
        return false;
    }
    s.split('\n')
        .all(|line| line.trim().is_empty() || only_line(line.trim()))
}
fn without_first(s: &str) -> &str {
    let start = s.trim_start();
    let mut next = start;
    let mut removed = false;
    while let Some((line, rest)) = next.split_once('\n') {
        let words = line.trim_matches([' ', '\t', '\r']);
        if !only_line(words) && !(removed && words.is_empty()) {
            break;
        }
        removed = true;
        next = rest;
    }
    if removed {
        return next;
    }
    if let Some(n) = start.find([' ', '\t'])
        && start.starts_with(MARKER)
        && only_line(&start[..n])
    {
        return start[n..].trim_start_matches([' ', '\t']);
    }
    s
}
fn balanced(s: &str) -> bool {
    let bare = s.trim_start_matches(DRESS);
    let open = &s[..s.len() - bare.len()];
    if open.len() > 8 {
        return false;
    }
    let close = open.chars().rev().collect::<String>();
    let Some(suffix) = bare
        .strip_prefix(MARKER)
        .and_then(|x| x.trim_end_matches(['.', '!']).strip_suffix(&close))
    else {
        return false;
    };
    let glue = suffix.trim_end_matches(['.', '!']);
    !glue.ends_with('_') && glue.chars().all(|c| c == '_' || c.is_alphanumeric())
}
fn sentence(word: &str, punct: char) -> bool {
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[/:\\_$@<>{}]|\.[^.]").unwrap());
    static CALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}][(\[]").unwrap());
    let word = word.trim_end_matches('.');
    let Some(first) = word.chars().next() else {
        return false;
    };
    if !word.contains(char::is_alphanumeric) {
        return false;
    }
    if first == '`' || first == '*' {
        let n = word.len() - word.trim_start_matches(first).len();
        if n != word.len() - word.trim_end_matches(first).len() {
            return false;
        }
        if first == '`' {
            return true;
        }
    }
    for (open, close) in [
        ('"', '"'),
        ('\'', '\''),
        ('“', '”'),
        ('‘', '’'),
        ('(', ')'),
        ('[', ']'),
    ] {
        if first == open && !word.ends_with(close) {
            return false;
        }
    }
    if word.trim_matches(['_', '*']) == MARKER {
        return true;
    }
    !CODE.is_match(word) && !(punct == '.' && (word.ends_with(['!', '?']) || CALL.is_match(word)))
}
fn inline(message: &str, line: &str, start: usize) -> Option<usize> {
    let at = line.rfind(MARKER)?;
    if line[at..].encode_utf16().count() > 56 && !only_line(&line[at..]) {
        return None;
    }
    let token = line.rfind([' ', '\t']).map_or(0, |i| i + 1);
    if at < token {
        return None;
    }
    let before = line[..token].trim_end_matches([' ', '\t']);
    if before.ends_with(['.', '!', '?']) && only_line(&line[token..]) {
        return Some(before.len());
    }
    let part = &line[token..];
    let point = part[..at - token].rfind(['.', '?', '!'])?;
    let marker = &part[point + 1..];
    if marker.encode_utf16().count() > 48
        || !only_line(marker)
        || !balanced(marker)
        || !sentence(&part[..point], part.as_bytes()[point] as char)
    {
        return None;
    }
    let masked = crate::mentions::markdown::mask(message);
    if masked.as_bytes().get(start + token + point) == Some(&b' ') {
        return None;
    }
    Some(token + point + 1)
}
fn without_last(s: &str) -> &str {
    let mut rest = s.trim_end();
    let mut removed = false;
    while !rest.is_empty() {
        let start = rest.rfind('\n').map_or(0, |i| i + 1);
        let line = &rest[start..];
        if only_line(line.trim_start()) {
            removed = true;
            rest = rest[..start].trim_end();
        } else if let Some(cut) = inline(s, line, start) {
            return &s[..start + cut];
        } else {
            break;
        }
    }
    if removed { rest } else { s }
}
pub fn text(s: &str) -> &str {
    if !s.contains(MARKER) {
        return s;
    }
    if silent(s) {
        return "";
    }
    let body = without_last(without_first(s));
    if body.trim().is_empty() || silent(body) {
        s
    } else {
        body
    }
}
