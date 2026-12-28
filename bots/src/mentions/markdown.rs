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
