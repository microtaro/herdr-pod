//! Query operators and literal planning are shared by title and message retrieval.
use super::*;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Plan {
    pub terms: Vec<String>,
    title: Vec<String>,
    paths: Vec<String>,
    repos: Vec<String>,
    pub literal: bool,
    pub truncated: bool,
}

fn unspaced(c: char) -> bool {
    matches!(c,'\u{3040}'..='\u{30ff}'|'\u{3400}'..='\u{9fff}'|'\u{f900}'..='\u{faff}'|'\u{ff66}'..='\u{ff9f}'|'\u{20000}'..='\u{323af}')
}

// Unicode61 groups a Japanese sentence into a single token. Mark character
// boundaries identically in the search text and index, retaining verbatim evidence.
pub(super) fn tokenize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = false;
    for c in text.chars() {
        let split = unspaced(c);
        if split || last {
            out.push(' ');
        }
        out.push(c);
        last = split;
    }
    out
}

pub(super) fn pieces(text: &str, limit: usize) -> Vec<String> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for raw in text.split(|c: char| !(c.is_ascii_alphanumeric() || "_./-".contains(c))) {
        if !(3..=120).contains(&raw.len())
            || !raw
                .bytes()
                .any(|b| b.is_ascii_uppercase() || b"_./-".contains(&b))
        {
            continue;
        }
        for word in raw.split(['_', '.', '/', '-']).filter(|w| w.len() >= 2) {
            let bytes = word.as_bytes();
            let mut start = 0;
            for i in 1..=word.len() {
                if i == word.len()
                    || (bytes[i].is_ascii_uppercase()
                        && (!bytes[i - 1].is_ascii_uppercase()
                            || bytes.get(i + 1).is_some_and(u8::is_ascii_lowercase)))
                {
                    let part = &word[start..i];
                    if part.len() >= 2 && seen.insert(part.to_ascii_lowercase()) {
                        result.push(part.to_ascii_lowercase());
                        if result.len() == limit {
                            return result;
                        }
                    }
                    start = i;
                }
            }
            if word != raw && seen.insert(word.to_ascii_lowercase()) {
                result.push(word.to_ascii_lowercase());
                if result.len() == limit {
                    return result;
                }
            }
        }
    }
    result
}

pub(super) fn path_key(path: &str) -> String {
    let normalized = if path.is_ascii() {
        path.into()
    } else {
        platform::nfc(path).unwrap_or_else(|| path.into())
    };
    let unc = normalized.starts_with(r"\\") || normalized.starts_with("//");
    let drive =
        matches!(normalized.as_bytes(),[letter,b':',b'/'|b'\\',..] if letter.is_ascii_alphabetic());
    let input = if unc || drive {
        normalized.replace('\\', "/")
    } else {
        normalized
    };
    let mut key = String::new();
    let mut slash = false;
    if unc {
        key.push('/');
    }
    for c in input.chars() {
        if c != '/' || !slash {
            key.push(c);
        }
        slash = c == '/';
    }
    if key.ends_with('/') && key != "/" && !(drive && key.len() == 3) {
        key.pop();
    }
    if unc {
        let mut parts = key.trim_start_matches('/').splitn(3, '/');
        if let (Some(server), Some(distro)) = (parts.next(), parts.next())
            && (server.eq_ignore_ascii_case("wsl.localhost") || server.eq_ignore_ascii_case("wsl$"))
        {
            let tail = parts
                .next()
                .map_or(String::new(), |tail| format!("/{tail}"));
            return format!("//wsl/{}{tail}", distro.to_lowercase());
        }
    }
    if unc || drive {
        key.to_lowercase()
    } else {
        key
    }
}

fn fold(text: &str) -> String {
    let lower = text.to_lowercase().replace('ς', "σ");
    if lower.is_ascii() {
        lower
    } else {
        platform::nfc(&lower).unwrap_or(lower)
    }
}

fn split(mut text: &str) -> (String, &str, bool) {
    if let Some(quote @ ('\'' | '"')) = text.chars().next()
        && let Some((word, rest)) = text[1..].split_once(quote)
    {
        return (word.trim().into(), rest, true);
    }
    let at = text.find(char::is_whitespace).unwrap_or(text.len());
    let word = text[..at].to_owned();
    text = &text[at..];
    (word, text, false)
}

impl Plan {
    pub fn parse(raw: &str) -> Self {
        static TOKEN: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r"[\p{L}\p{N}\p{M}\p{Co}_./+-]+").unwrap());
        static LITERAL: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(
            r"[a-z][A-Z]|\w[./_]\w|#\d{3,}|[A-Z]{2,6}-\d{2,}|[(){};=]|::|->|--\w|\b(Error|Exception|Traceback|error:|warning:)\b").unwrap()
        });
        let mut units = 0;
        let mut plan = Plan::default();
        let mut text = raw;
        for (at, c) in raw.char_indices() {
            units += c.len_utf16();
            if units > 512 {
                text = &raw[..at];
                plan.truncated = true;
                break;
            }
        }
        loop {
            text = text.trim_start();
            if text.is_empty() {
                break;
            }
            let op = text.get(..5).map(str::to_ascii_lowercase);
            let operator = matches!(op.as_deref(), Some("repo:" | "path:"));
            let (word, rest, quoted) = split(if operator { &text[5..] } else { text });
            text = rest;
            if word.is_empty() {
                continue;
            }
            if operator {
                if op.as_deref() == Some("repo:") {
                    plan.repos.push(fold(&word));
                } else {
                    plan.paths.push(fold(&word));
                }
                continue;
            }
            plan.literal |= (quoted && word.chars().count() >= 3) || LITERAL.is_match(&word);
            let title = word.trim_matches(|c: char| !c.is_alphanumeric() && !"+#".contains(c));
            if !title.is_empty() {
                plan.title.push(fold(title));
            }
            for token in TOKEN
                .find_iter(&word)
                .map(|m| m.as_str())
                .filter(|s| s.chars().any(char::is_alphanumeric))
            {
                if plan.terms.len() == 48 {
                    plan.truncated = true;
                    break;
                }
                plan.terms.push(token.into());
            }
        }
        plan
    }

    pub fn has_operator(&self) -> bool {
        !self.repos.is_empty() || !self.paths.is_empty()
    }

    pub fn operators(&self, cwd: &str, path: &str) -> bool {
        if !self.has_operator() {
            return true;
        }
        let cwd = fold(cwd);
        let slash = cwd.replace('\\', "/");
        let mut last = slash
            .rsplit('/')
            .filter(|s| !s.is_empty())
            .take(2)
            .collect::<Vec<_>>();
        last.reverse();
        let repo = if last.is_empty() {
            "unknown location".into()
        } else {
            last.join("/")
        };
        if self.repos.iter().any(|t| !repo.contains(t)) {
            return false;
        }
        if self.paths.is_empty() {
            return true;
        }
        let search = format!("{cwd} {}", fold(path));
        let normalized = search.replace('\\', "/");
        self.paths
            .iter()
            .all(|t| search.contains(t) || normalized.contains(t))
    }

    pub fn fit(&self, title: &str) -> u8 {
        if self.title.is_empty() {
            return 0;
        }
        let folded = fold(title);
        let separate = |s: &str| {
            s.split(|c: char| !c.is_alphanumeric() && !"+#".contains(c))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let spaced = separate(&folded);
        for term in &self.title {
            let normalized = separate(term);
            let (text, word) = if term != &normalized
                && term.chars().filter(|c| c.is_alphanumeric()).count() >= 2
            {
                (&spaced, &normalized)
            } else {
                (&folded, term)
            };
            if !text.match_indices(word).any(|(at, _)| {
                word.starts_with(unspaced)
                    || text[..at]
                        .chars()
                        .next_back()
                        .is_none_or(|c| !c.is_alphanumeric() || unspaced(c))
            }) {
                return 0;
            }
        }
        let typed = separate(&self.title.join(" "));
        if spaced == typed {
            3
        } else if spaced.starts_with(&typed) {
            2
        } else {
            1
        }
    }

    pub fn expansion(&self, terms: &[String]) -> Vec<String> {
        const STOP: &str = "a an and are as at be but by for from how i if in into is it its of on or that the this to was were what when where which who why with you your we my me do does did not no can could should would about our us they them there their has have had been being so such then than these those there's im ive dont";
        static ACRONYM: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new("^[A-Z]{2,}[a-z]{2}[a-z0-9]*$").unwrap());
        let stop = |w: &str| STOP.split_whitespace().any(|s| s.eq_ignore_ascii_case(w));
        let mut body = terms
            .iter()
            .filter(|t| self.literal || !stop(t))
            .cloned()
            .collect::<Vec<_>>();
        if body.len() < 2 {
            body = terms.to_vec();
        }
        for i in 0..body.len() {
            if ACRONYM.is_match(&body[i]) {
                continue;
            }
            for piece in pieces(&body[i], 12) {
                if !stop(&piece) && !body.contains(&piece) {
                    body.push(piece);
                }
                if body.len() == 64 {
                    return body;
                }
            }
        }
        body
    }
}

// Normalized indel similarity. Neither argument exceeds 42 characters.
pub(super) fn similarity(a: &str, b: &str) -> f64 {
    let mut row = [0usize; 43];
    for right in b.chars() {
        let mut diagonal = 0;
        for (i, left) in a.chars().enumerate() {
            let above = row[i + 1];
            row[i + 1] = if left == right {
                diagonal + 1
            } else {
                above.max(row[i])
            };
            diagonal = above;
        }
    }
    let n = a.chars().count();
    2.0 * row[n] as f64 / (n + b.chars().count()) as f64
}
