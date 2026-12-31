//! Read only the declared front matter of a linked skill. Never infer the
//! description from a heading, an example, or the body of the instructions.
use super::*;

pub(super) fn read(path: &Path) -> Option<V> {
    let folder = path.resolved().ok()?;
    let file = folder.join("SKILL.md");
    if !file.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let handle = platform::read_regular(&file,false).ok()?;
    if !handle.metadata().ok()?.is_file() {
        return None;
    }
    use std::io::Read;
    handle.take(256 * 1024).read_to_end(&mut bytes).ok()?;
    if folder.resolved().ok()? != folder || file.resolved().ok()? != file { return None; }
    let mut value = metadata(&String::from_utf8_lossy(&bytes))?;
    value["folder"] = json!(folder);
    Some(value)
}

// Only the three scalar fields consumed by a turn are retained. A sequence
// under a field or a nested mapping does not declare that field.
fn metadata(doc: &str) -> Option<V> {
    let mut lines = doc.trim_start_matches('\u{feff}').lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut fields = BTreeMap::new();
    let mut lines = lines.by_ref().peekable();
    loop {
        let line = lines.next()?;
        if line.trim_end() == "---" {
            break;
        }
        let Some((key, tail)) = line.split_once(':') else {
            continue;
        };
        let key = bare_key(key);
        if !matches!(key, "name" | "description" | "disable-model-invocation") {
            continue;
        }
        fields.remove(key);
        let mut first = tail.trim();
        if first.is_empty() || first.starts_with('#') {
            while lines
                .peek()
                .is_some_and(|s| s.trim().is_empty() || s.trim_start().starts_with('#'))
            {
                lines.next();
            }
            let next = lines.peek()?;
            if !next.starts_with(char::is_whitespace) {
                continue;
            }
            first = next.trim();
            if first
                .strip_prefix('-')
                .is_some_and(|s| s.is_empty() || s.starts_with(char::is_whitespace))
                || first.split_once(':').is_some_and(|(k, s)| {
                    !k.is_empty()
                        && bare_key(k)
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                        && (s.is_empty() || s.starts_with(char::is_whitespace))
                })
            {
                continue;
            }
            lines.next();
        }
        let mut text = String::new();
        if let Some(mut indent) = block(first) {
            while let Some(next) = lines.peek() {
                let s = next.trim_start();
                if !s.is_empty() {
                    let spaces = next.len() - s.len();
                    if indent == 0 {
                        indent = spaces;
                    }
                    if spaces == 0 || (spaces < indent && s.starts_with('#')) {
                        break;
                    }
                    text.push(' ');
                    text.push_str(s);
                }
                lines.next();
            }
        } else {
            let quote = first.chars().next().filter(|c| matches!(c, '\'' | '"'));
            let mut part = first;
            loop {
                if let Some(q) = quote {
                    let start = if text.is_empty() { 1 } else { 0 };
                    if let Some(end) = closed(&part[start..], q) {
                        text.push_str(&part[..start + end]);
                        break;
                    }
                } else if let Some(n) = part.char_indices().find_map(|(i, c)| {
                    (c.is_whitespace() && part[i + c.len_utf8()..].starts_with('#')).then_some(i)
                }) {
                    text.push_str(&part[..n]);
                    break;
                }
                text.push_str(part);
                while lines.peek().is_some_and(|s| s.trim().is_empty()) {
                    lines.next();
                }
                let Some(next) = lines.peek() else {
                    break;
                };
                if !next.starts_with(char::is_whitespace)
                    || (quote.is_none() && next.trim_start().starts_with('#'))
                {
                    break;
                }
                if quote == Some('"')
                    && text.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1
                {
                    text.pop();
                } else {
                    text.push(' ');
                }
                part = lines.next()?.trim();
            }
            if let Some(q) = quote
                && let Some(inner) = text.strip_prefix(q).and_then(|v| v.strip_suffix(q))
            {
                text = if q == '\'' {
                    inner.replace("''", "'")
                } else {
                    unescape(inner)
                        .unwrap_or_else(|| inner.replace("\\\"", "\"").replace("\\\\", "\\"))
                };
            }
        }
        let value = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !value.is_empty() {
            fields.insert(key, value);
        }
    }
    let mut row = json!({"name":fields.get("name")?,"description":fields.get("description")?});
    if fields
        .get("disable-model-invocation")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    {
        row["manualOnly"] = json!(true);
    }
    Some(row)
}
fn bare_key(k: &str) -> &str {
    for q in ['\'', '"'] {
        if let Some(name) = k.strip_prefix(q).and_then(|s| s.strip_suffix(q)) {
            return name;
        }
    }
    k
}
fn closed(s: &str, q: char) -> Option<usize> {
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if c == '\\' && q == '"' {
            it.next();
            continue;
        }
        if c == q {
            if c == '\'' && it.peek().is_some_and(|(_, c)| *c == '\'') {
                it.next();
                continue;
            }
            // An apostrophe inside a scalar (Don't) does not close it.
            let tail = s[i + 1..].trim_start();
            if tail.is_empty() || tail.starts_with('#') {
                return Some(i + 1);
            }
        }
    }
    None
}
fn block(s: &str) -> Option<usize> {
    let head = s.split_whitespace().next()?;
    if !head.starts_with(['|', '>']) {
        return None;
    }
    let comment = s[head.len()..].trim_start();
    if !comment.is_empty() && !comment.starts_with('#') {
        return None;
    }
    let mut indent = 0;
    let mut chomp = false;
    for c in head.chars().skip(1) {
        match c {
            '+' | '-' if !chomp => chomp = true,
            '1'..='9' if indent == 0 => indent = c.to_digit(10)? as usize,
            _ => return None,
        }
    }
    Some(indent)
}
fn unescape(s: &str) -> Option<String> {
    if !s.contains('\\') {
        return Some(s.to_owned());
    }
    if let Ok(value) = serde_json::from_str::<String>(&format!("\"{s}\"")) {
        return Some(value);
    }
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let esc = chars.next()?;
        out.push(match esc {
            '"' | '\\' | '/' | ' ' => esc,
            'r' | 'n' | 't' | 'v' | 'f' | 'N' | '_' | 'L' | 'P' => ' ',
            '0' => '\0',
            'a' => '\x07',
            'b' => '\x08',
            'e' => '\x1b',
            'x' | 'u' | 'U' => {
                let n = match esc {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let mut point = 0;
                for _ in 0..n {
                    point = point * 16 + chars.next()?.to_digit(16)?;
                }
                char::from_u32(point)?
            }
            _ => return None,
        });
    }
    Some(out)
}

#[test]
fn declarations() {
    let parse = |s: &str| metadata(&format!("\u{feff}---\r\n{s}\n---\n# PRIVATE"));
    for (text, description, manual) in [
        ("name: a\ndescription: 'Don't do this'", "Don't do this", false),
        (
            "name: a\ndescription: >2- # comment\n  alpha\n  beta\ndisable-model-invocation: 'TRUE' # named",
            "alpha beta",
            true,
        ),
        (
            "name: 'a' # name\ndescription: \"\\x41 and \\u03b2\" # comment",
            "A and β",
            false,
        ),
        (
            "name: a\ndescription: first\n  more # comment\n  ignored",
            "first more",
            false,
        ),
        (
            "name: a\ndescription: \"spanning\n   # label\n   lines\"",
            "spanning # label lines",
            false,
        ),
        (
            "name: a\ndescription: # prose\n    plain text",
            "plain text",
            false,
        ),
    ] {
        let x = parse(text).unwrap();
        assert_eq!(x["name"], "a");
        assert_eq!(x["description"], description);
        assert_eq!(x.yes("manualOnly"), manual);
    }
    for s in [
        "name: a\ndescription:\n  - two\n  - entries",
        "name: a\ndescription:\n  nested: value",
        "name: a\ndescription: # empty",
    ] {
        assert!(parse(s).is_none());
    }
}
