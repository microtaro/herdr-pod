//! Mask reply code and quotations before looking for @names. Newlines and byte
//! offsets stay intact, so callers can still address the original string.
use super::*;
use std::collections::HashMap;

fn inline(part: &mut [u8]) {
    if !part.contains(&b'`') {
        return;
    }
    // Code delimiters pair only with a run of the same length. Index them in
    // reverse to avoid repeatedly scanning long unclosed spans.
    let mut runs = Vec::new();
    let mut at = 0;
    while at < part.len() {
        if part[at] != b'`' {
            at += 1;
            continue;
        }
        let from = at;
        while at < part.len() && part[at] == b'`' {
            at += 1;
        }
        let escaped = part[..from]
            .iter()
            .rev()
            .take_while(|b| **b == b'\\')
            .count()
            % 2
            != 0;
        runs.push((from, at, escaped, None));
    }
    let mut next = HashMap::new();
    for (from, end, escaped, close) in runs.iter_mut().rev() {
        if *end - *from > usize::from(*escaped) {
            *close = next.get(&(*end - *from - usize::from(*escaped))).copied();
        }
        next.insert(*end - *from, *end);
    }
    let mut skipped = 0;
    for (from, _, escaped, close) in runs {
        if from < skipped {
            continue;
        }
        if let Some(end) = close {
            skipped = end;
            erase(&mut part[from + usize::from(escaped)..end]);
        }
    }
}
fn erase(bytes: &mut [u8]) {
    for b in bytes {
        if !matches!(*b, b'\r' | b'\n') {
            *b = b' '
        }
    }
}
fn table_line(line: &mut [u8]) {
    let mut from = 0;
    for k in 0..line.len() {
        if line[k] == b'|' && (k == 0 || line[k - 1] != b'\\') {
            inline(&mut line[from..k]);
            from = k + 1;
        }
    }
    inline(&mut line[from..]);
}

pub(crate) fn mask(body: &str) -> String {
    if !body.contains(['@', '<']) && !body.contains("NO_REPLY") {
        return body.to_owned();
    }
    static ITEM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:(?:[-+*]|[0-9]{1,9}[.)])[ \t]+)+").unwrap());
    static DIVIDER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[ \t]*\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$").unwrap()
    });
    static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#{1,6}(?:[ \t]|$)").unwrap());
    let mut out = body.as_bytes().to_vec();
    let mut lines = body.split_inclusive('\n').peekable();
    let (mut start, mut from) = (0usize, 0usize);
    let mut fence: Option<(u8, usize)> = None;
    let mut quote = false;
    let mut table = false;
    let mut paragraph = false;
    while let Some(line) = lines.next() {
        let end = start + line.len();
        let trim = line.trim();
        let mut content = trim;
        let list = ITEM.find(trim);
        if let Some(item) = list {
            content = &content[item.end()..]
        }
        let marker = content.as_bytes().first().copied().unwrap_or(0);
        let width = content.bytes().take_while(|b| *b == marker).count();
        let indent = line.starts_with("    ") || line.trim_start_matches(' ').starts_with('\t');
        let heading = HEAD.is_match(content);
        let starts_code = (!indent || list.is_some())
            && width >= 3
            && (marker == b'~' || marker == b'`' && !content[width..].contains('`'));
        let blank = trim.is_empty();
        let hide = if let Some((m, size)) = fence {
            if marker == m && width >= size && content[width..].trim().is_empty() && !indent {
                fence = None;
            }
            true
        } else if starts_code {
            fence = Some((marker, width));
            quote = false;
            true
        } else if blank {
            quote = false;
            false
        } else if marker == b'>' || quote && list.is_none() && !heading {
            // GFM allows lazy paragraph continuations after a quote marker.
            quote = !content.trim_start_matches('>').trim().is_empty();
            true
        } else {
            quote = false;
            indent && !paragraph
        };
        table = !hide
            && !blank
            && list.is_none()
            && trim.contains('|')
            && (table || lines.peek().is_some_and(|s| DIVIDER.is_match(s.trim_end())));
        if hide || blank || table || heading || list.is_some() {
            inline(&mut out[from..start]);
            from = start;
            if hide {
                erase(&mut out[start..end]);
                from = end
            } else if table {
                table_line(&mut out[start..end]);
                from = end
            } else if heading || blank {
                inline(&mut out[start..end]);
                from = end
            }
        }
        paragraph = !hide && !blank && !heading && !table;
        start = end;
    }
    inline(&mut out[from..]);
    String::from_utf8(out).expect("only byte-aligned Markdown spans are blanked")
}

// Orca 1.4.329 bot-group-mention-prose: a typed post may close a block
// mid-line. Prefer whole Markdown blocks only when ticks inside code would
// close one prematurely and all the blocks are unambiguous.
fn whole_fences(body: &str) -> HashMap<usize, usize> {
    static INNER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\s`][ \t]*(`{3,})").unwrap());
    let mut ranges = HashMap::new();
    let mut open: Option<(usize, u8, usize)> = None;
    let mut inner = false;
    let mut from = 0;
    for raw in body.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        let text = line.trim_start_matches(' ');
        let indent = line.len() - text.len();
        let run = text.bytes().next().unwrap_or(0);
        let width = text.bytes().take_while(|&c| c == run).count();
        let delimiter = indent <= 3 && matches!(run, b'`' | b'~') && width >= 3;
        if let Some((start, mark, n)) = open {
            if delimiter && run == mark && width >= n && text[width..].trim_matches(' ').is_empty()
            {
                ranges.insert(start, from + line.len());
                open = None;
            } else if mark == b'`' {
                if delimiter
                    && run == mark
                    && text[width..].starts_with(|c: char| !c.is_whitespace())
                    && !text[width..].contains('`')
                {
                    return HashMap::new();
                }
                inner |= INNER.captures_iter(line).any(|m| {
                    let ticks = m.get(1).unwrap();
                    let after = &line[ticks.end()..];
                    ticks.len() >= n
                        && (after.trim_matches([' ', '\t']).is_empty()
                            || after.starts_with(|c: char| {
                                !c.is_whitespace() && !"@,.:;!?，。：；！？".contains(c)
                            }))
                });
            }
        } else if delimiter && (run != b'`' || !text[width..].contains('`')) {
            open = Some((from + indent, run, width));
        } else if text.contains("```") {
            return HashMap::new();
        }
        from += raw.len();
    }
    if inner && open.is_none() {
        ranges
    } else {
        HashMap::new()
    }
}

fn fence_end(body: &str, at: usize, mark: char) -> usize {
    static LIST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[ \t]*(?:(?:[-*+]|\d+[.)])[ \t]+)*$").unwrap());
    let line = body[..at].rsplit('\n').next().unwrap();
    let src = &body[at..];
    let width = src.bytes().take_while(|&b| b == mark as u8).count();
    let rest = &src[width..];
    let info = rest.split('\n').next().unwrap();
    if LIST.is_match(line) {
        if mark == '~' {
            if let Some(i) = info.find("~~~") {
                return at + width + i + 3;
            }
            let mut pos = at + width;
            for row in rest.split_inclusive('\n') {
                let trim = row.trim_start_matches([' ', '\t']);
                if trim.starts_with(&src[..width]) {
                    return pos + row.len() - trim.len() + width;
                }
                pos += row.len();
            }
            return body.len();
        }
        if width <= 20
            && !info.contains('`')
            && let Some(i) = rest.find(&src[..width])
        {
            let end = at + width + i + width;
            let extra = body[end..].bytes().take_while(|&b| b == b'`').count();
            return if body[end + extra..].starts_with(|c: char| !c.is_whitespace()) {
                end
            } else {
                end + extra
            };
        }
    }
    if mark == '~' {
        return at + width;
    }
    src[3..].find("```").map_or(body.len(), |i| at + i + 6)
}

fn single_end(body: &str, at: usize, mark: char) -> Option<usize> {
    static LETTER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[\p{Latin}\p{Cyrillic}\p{Greek}\p{Hebrew}\p{Armenian}]").unwrap()
    });
    let letter = |c: char| LETTER.is_match(c.encode_utf8(&mut [0; 4]));
    let word = |c: char| c == '_' || c.is_numeric() || letter(c);
    let gap = |c: char| c.is_whitespace() || "([{".contains(c);
    let prev = body[..at].chars().next_back();
    let start = at + mark.len_utf8();
    let rest = &body[start..];
    if mark == '\''
        && (prev.is_some_and(word)
            || prev.is_some_and(|c| !gap(c))
                && rest
                    .strip_prefix('s')
                    .is_some_and(|s| !s.starts_with(letter)))
    {
        return None;
    }
    let mut prev = Some(mark);
    for (i, ch) in rest.char_indices() {
        if matches!(ch, '\n' | '\r') || mark == '‘' && ch == '‘' {
            return None;
        }
        if matches!((mark, ch), ('‘', '’') | ('\'', '\'')) {
            let end = start + i + ch.len_utf8();
            let next = body[end..].chars().next();
            if !(prev.is_some_and(letter) && next.is_some_and(letter)) {
                return (mark == '‘' || !prev.is_some_and(gap) && !next.is_some_and(word))
                    .then_some(end);
            }
        }
        prev = Some(ch);
    }
    None
}

pub(super) fn mention_data(body: &str, reply: bool) -> String {
    static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"@"[^"\n]*""#).unwrap());
    static DATA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"@(?:[\\/~]|[a-zA-Z]:[\\/])\S*|"(?:[^"\\\n]|\\[^"\n]|\\"(?:[^"\\\n]|\\[^"\n])*\\")*"|"[^"\n]*"|“[^”]*”|['‘]|「[^「」]*」|『[^『』]*』|«[^«»\r\n]*»|„[^“”„\r\n]*[“”]"#).unwrap()
    });
    static CODE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)```|~~~|``[^\n]*?``|`[^`\n]*`|^[ \t]*>[^\n]*").unwrap());
    // Resolve overlaps in source order. Examples keep their punctuation and only lose @.
    let source = blank(body, &FILE);
    let body = source.as_str();
    let mut out = body.as_bytes().to_vec();
    let mut at = 0;
    let mut fences = None;
    let mut data = DATA.find_at(body, at);
    let mut code = if reply { None } else { CODE.find_at(body, at) };
    while let Some(m) = data.into_iter().chain(code).min_by_key(|m| m.start()) {
        let start = m.start();
        let mark = m.as_str().chars().next().unwrap();
        at = m.end();
        let mut hide = true;
        if matches!(m.as_str(), "```" | "~~~") {
            let ranges = fences.get_or_insert_with(|| whole_fences(body));
            at = ranges
                .get(&start)
                .copied()
                .unwrap_or_else(|| fence_end(body, start, mark));
            hide = mark != '~' || body[start..at].contains(|c| c != '~');
        } else if matches!(mark, '\'' | '‘') {
            hide = false;
            if let Some(end) = single_end(body, start, mark) {
                at = end;
            }
        } else if matches!(mark, '「' | '『' | '«' | '„') {
            hide = false;
            if mark == '«'
                && body[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_whitespace() && !"([{".contains(c))
            {
                at = start + mark.len_utf8();
            }
        }
        for b in &mut out[start..at] {
            if hide || *b == b'@' {
                *b = b' ';
            }
        }
        if data.is_some_and(|m| m.start() < at) {
            data = DATA.find_at(body, at);
        }
        if code.is_some_and(|m| m.start() < at) {
            code = CODE.find_at(body, at);
        }
    }
    String::from_utf8(out).expect("only complete strings are blanked")
}
