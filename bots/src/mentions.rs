//! Routing for a personal post, an explicit command, and an agent's reply.
//! The original message is always retained. Masking only affects who wakes.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
pub(crate) mod markdown;

#[derive(Debug, Default)]
pub struct Reach {
    pub targets: Vec<String>,
    pub offsets: Vec<usize>,
    pub compact: Option<String>,
}

// Orca's locale-independent search keys also normalize typographic quotes.
pub fn fold(s: &str) -> String {
    let mut out = String::new();
    let mut i = false;
    for c in s.chars() {
        match c {
            '\u{307}' if i => continue,
            'İ' | 'ı' => out.push('i'),
            'ς' => out.push('σ'),
            '‘' | '’' | '‚' | '‛' | '′' | '‵' | '‹' | '›' | '＇' => out.push('\''),
            '“' | '”' | '„' | '‟' | '″' | '‶' | '«' | '»' | '＂' => out.push('"'),
            _ => out.extend(c.to_lowercase()),
        }
        i = matches!(c, 'i' | 'I' | 'ı' | 'İ');
    }
    out
}

fn separator(c: char) -> bool {
    c.is_whitespace() || ",:!?，、：！？".contains(c)
}
fn glued(s: &str) -> bool {
    static CJK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}，、。：；！？）]").unwrap()
    });
    CJK.is_match(s)
}
fn punctuation(s: &str, name: bool) -> bool {
    s.trim_start_matches(['.', '…']).chars().next().is_none_or(|c| {
        c.is_whitespace() || ",:;!?)".contains(c) || name && matches!(c, '–' | '—')
    })
}

// Keep code-like prefixes such as arr[@A] and logs/**@everyone** inert.
fn markup_open(prefix: &str) -> bool {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(
        r"[\p{L}\p{N}&&[^\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}]]$"
    ).unwrap());
    !prefix.ends_with(['/', ')', ']']) && !WORD.is_match(prefix)
}

fn ending(mut s: &str, reply: bool, first: bool, prefix: &str) -> bool {
    if reply {
        return s.chars().next().is_none_or(|c| !c.is_alphanumeric() && c != '_');
    }
    if let Some(left) = prefix.strip_suffix('[')
        && s.starts_with(']') && !s.starts_with("]:") && markup_open(left)
    {
        return true;
    }
    if first && let Some(rest) = s.strip_prefix(['\'', '’']).and_then(|r| r.strip_prefix(['s','S'])) {
        s = rest;
    }
    if punctuation(s, true) {
        return true;
    }
    let dots = s.trim_start_matches(['.', '…']);
    let tail = dots.trim_start_matches(['*', '_']);
    tail.len() != dots.len() && (punctuation(tail, true) || glued(tail.trim_start_matches(['.', '…'])))
}

fn everyone_end(prefix: &str, after: &str, reply: bool) -> bool {
    if reply {
        return ending(after, true, false, prefix);
    }
    if punctuation(after, false) {
        return true;
    }
    let left = prefix.trim_end_matches('*');
    let stars = &prefix[left.len()..];
    !stars.is_empty() && markup_open(left)
        && after.strip_prefix(stars).is_some_and(|s| punctuation(s, false) || glued(s))
}
fn blank(input: &str, pattern: &Regex) -> String {
    pattern
        .replace_all(input, |c: &regex::Captures<'_>| " ".repeat(c[0].len()))
        .into_owned()
}
fn prose(body: &str, reply: bool) -> String {
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?ms)@"[^"\n]*"|@(?:[\\/~]|[a-zA-Z]:[\\/])\S*|```.*?(?:```|\z)|^[ \t]*(?:[-*+] )?~~~.*?(?:~~~|\z)|``[^\n]*?``|`[^`\n]*`|^[ \t]*>[^\n]*|"[^"\n]*"|“[^”]*”"#).unwrap()
    });
    static HISTORY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)<quoted_room_history>.*?(?:</quoted_room_history>|\z)").unwrap()
    });
    if reply {
        static STRINGS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"@"[^"\n]*"|@(?:[\\/~]|[a-zA-Z]:[\\/])\S*|"[^"\n]*"|“[^”]*”"#).unwrap()
        });
        return blank(&blank(&markdown::mask(body), &HISTORY), &STRINGS);
    }
    let masked = body;
    let mut text = blank(masked, &QUOTED);
    let mut start = 0;
    let mut seen = false;
    let mut indented = false;
    let mut buffer = false;
    for line in masked.split_inclusive('\n') {
        let content = line.trim();
        if !content.is_empty() {
            seen = true;
            let spaces = line.len() - line.trim_start_matches(' ').len();
            let code = spaces >= 4 || line.trim_start_matches(' ').starts_with('\t');
            if code && (indented || buffer) {
                let s = &text[start..start + line.len()];
                let value = s.replace('@', " ");
                text.replace_range(start..start + line.len(), &value);
            }
            indented = code && (indented || buffer);
            buffer = false;
        } else if seen {
            buffer = true;
        }
        start += line.len();
    }
    text
}

pub fn command(text: &str) -> Option<String> {
    let rest = text.trim_end();
    let cmd = rest.get(..8)?;
    let after = &rest[8..];
    if !cmd.eq_ignore_ascii_case("/compact") || after.starts_with(|c: char| !c.is_whitespace()) {
        return None;
    }
    Some(after.trim().to_owned())
}

pub(super) fn strip_markers(body:&str, count:usize)->std::borrow::Cow<'_,str>{
    static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[Image #(\d+)\]").unwrap());
    if count==0{return std::borrow::Cow::Borrowed(body);}
    MARKER.replace_all(body,|c:&regex::Captures<'_>|{
        if c[1].parse::<usize>().is_ok_and(|n|n>0 && n<=count){" ".repeat(c[0].len())}
        else {c[0].to_owned()}
    })
}

pub fn reach(body: &str, seats: &[V], reply: bool, images: bool, default: bool) -> Result<Reach> {
    let mut out = Reach::default();
    let plain = prose(body, reply);
    let mut leading = Some(0usize);
    let mut previous = None;

    static CJK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}ー]$").unwrap());
    static WEB: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)https?://[^\s\x{3000}-\x{303f}\x{ff00}-\x{ff0f}\x{ff1a}-\x{ff20}]*")
            .unwrap()
    });
    let mut addresses = WEB.find_iter(&plain).peekable();
    let mut link = false;
    let mut scan_from = 0;
    let roster = seats
        .iter()
        .map(|s| (s.s("id"), fold(s.s("name"))))
        .collect::<Vec<_>>();
    // The instruction to /compact can itself contain @names. Only names before
    // the command determine its recipients. An image always keeps this a post.
    let compact =
        |from: usize| -> Option<String> {
            if reply || images {
                return None;
            }
            let rest = &body[from..];
            let cmd = rest.trim_start_matches(separator);
            let gap = &rest[..rest.len() - cmd.len()];
            if from == 0 && !gap.trim().is_empty() {
                return None;
            }
            if gap.split('\n').skip(1).any(|line| {
                line.starts_with("    ") || line.trim_start_matches(' ').starts_with('\t')
            }) {
                return None;
            }
            command(cmd)
        };
    out.compact = compact(0);
    for (index, _) in plain.match_indices('@') {
        if out.compact.is_some() {
            break;
        }
        for c in plain[scan_from..index].chars() {
            if c.is_whitespace() {
                link = false;
            } else if "/?#&".contains(c) {
                link = true;
            }
        }
        scan_from = index;
        let before = plain[..index].chars().next_back();
        let boundary = index - before.map_or(0, char::len_utf8);
        while addresses.peek().is_some_and(|url| url.end() <= boundary) {
            addresses.next();
        }
        let cjk = CJK.is_match(&plain[boundary..index]);
        let in_url = cjk && addresses.peek().is_some_and(|url| url.start() <= boundary);
        if previous.is_some_and(|end| index < end)
            || before.is_some_and(|c| {
                c.is_alphanumeric() && !cjk
                    || "_.@".contains(c)
                    || (in_url || link && "/=#".contains(c))
                        && previous.is_none_or(|end| boundary > end)
            })
        {
            continue;
        }
        let first = leading.is_some_and(|end| plain[end..index].chars().all(separator));
        let rest = &plain[index + 1..];
        let mut strong: Vec<(usize, &str)> = vec![];
        let mut attached: Vec<(usize, &str)> = vec![];
        let mut longest = 0;
        for (id, name) in &roster {
            if name.is_empty() {
                continue;
            }
            let mut len = 0;
            let mut n = 0;
            let mut after_i = false;
            for c in rest.chars() {
                if !(after_i && c == '\u{307}') {
                    if n == name.len() {
                        break;
                    }
                    after_i = matches!(c, 'i' | 'I' | 'ı' | 'İ');
                    n += if c.is_ascii() {
                        1
                    } else {
                        fold(&c.to_string()).len()
                    };
                }
                len += c.len_utf8();
            }
            if fold(&rest[..len]) != *name {
                continue;
            }
            longest = longest.max(len);
            if ending(&rest[len..], reply, first, &plain[..index]) {
                strong.push((len, id));
            } else if glued(&rest[len..]) {
                attached.push((len, id));
            }
        }
        let choices = if attached.iter().any(|(len, _)| *len == longest) {
            &attached
        } else {
            &strong
        };
        let best = choices.iter().map(|(len, _)| *len).max();
        let broadcast = rest
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("everyone"))
            && (everyone_end(&plain[..index], &rest[8..], reply) || longest <= 8 && glued(&rest[8..]));
        let mut targets = Vec::new();
        let len = if let Some(n) = best {
            targets.extend(choices.iter().filter(|(l, _)| *l == n).map(|(_, id)| *id));
            if targets.len() > 1 || n == 8 && broadcast {
                ensure!(reply, "宛先に同じ名前が複数あります");
                targets.clear();
            }
            n
        } else if broadcast {
            if !reply {
                targets.extend(roster.iter().map(|v| v.0));
            }
            8
        } else {
            ensure!(reply || !first, "先頭の宛先が見つかりません");
            rest.find(|c: char| c.is_whitespace() || c == '@')
                .unwrap_or(rest.len())
        };
        let end = index + 1 + len;
        previous = Some(end);
        leading = first.then_some(end);
        if first {
            out.compact = compact(end);
        }
        for id in targets {
            if !out.targets.iter().any(|old| old == id) {
                out.targets.push(id.to_owned());
                out.offsets.push(index);
            }
        }
    }
    ensure!(
        default || !out.targets.is_empty() || out.compact.is_none(),
        "要約する会話を指定してください"
    );
    Ok(out)
}

#[test]
fn formatted_personal_mentions() -> Result<()> {
    let seats = [json!({"id":"a","name":"Aki"}), json!({"id":"b","name":"Beni"})];
    for body in [
        "**@Aki** 確認",
        "_**@Aki**_。",
        "**宛先 @Aki...**",
        "[@Aki](doc)",
        "@Aki’s task",
        "@Aki—start",
        "@Aki…",
        "質問 @Aki**です",
        "設計[@Aki]",
        "@Aki...",
        "@Aki–ok",
    ] {
        assert_eq!(reach(body, &seats, false, false, true)?.targets.join(""), "a", "{body}");
    }
    for body in [
        "**@everyone** 確認",
        "注意 @everyone…",
        "*@everyone*さん",
        "**@Aki** と **@Beni**",
    ] {
        assert_eq!(reach(body, &seats, false, false, true)?.targets.join(""), "ab", "{body}");
    }
    for body in [
        "ログ @Aki.js",
        "ログ @Aki...js",
        "**@Aki**.js",
        "メモ @Aki's task",
        "[@Aki]: doc",
        "test[@Aki]",
        "logs/**@everyone**",
        "note @everyone**",
        "[@everyone]",
        "注意 @everyone—check",
        "**@everyone**—check",
        "**@everyone*",
        "**@Aki**x",
        "`**@Aki**`",
        "> **@Aki**",
        "foo)***@everyone***",
        "id/**@everyone**",
        "/src[@Aki]",
    ] {
        assert_eq!(reach(body, &seats, false, false, true)?.targets.join(""), "", "{body}");
    }
    let reply = reach("**@everyone** と **@Aki**", &seats, true, false, true)?;
    assert_eq!(reply.targets, ["a"]);
    Ok(())
}
