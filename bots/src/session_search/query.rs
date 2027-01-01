//! Search one SQLite snapshot. A cursor only names the query and offset,
//! never the file or message a caller is authorized to read.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use plan::Plan;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

const CANDIDATES: usize = 600;
const POSTINGS: usize = 10_000;
const MESSAGES: usize = 2000;

struct Scope {
    agents: Vec<String>,
    paths: HashSet<String>,
    since: Option<i64>,
    scope: String,
    newest: bool,
    key: String,
}

fn list(p: &V, key: &str, max: usize, length: usize) -> Result<Vec<String>> {
    let Some(value) = p.get(key) else {
        return Ok(Vec::new());
    };
    let values = value.as_array().context("invalid_argument")?;
    ensure!(values.len() <= max, "invalid_argument: {key}");
    let mut out = Vec::new();
    for item in values {
        let s = item.as_str().context("invalid_argument")?;
        ensure!(
            !s.is_empty() && !s.contains('\0') && s.encode_utf16().count() <= length,
            "invalid_argument: {key}"
        );
        out.push(s.to_owned());
    }
    out.sort();
    Ok(out)
}

impl Scope {
    fn new(db: &Connection, p: &V) -> Result<Self> {
        let f = &p["filters"];
        ensure!(
            p["query"].is_string() && (p.get("filters").is_none() || f.is_object()),
            "invalid_argument: query"
        );
        let scope = p.get("scope").unwrap_or(&V::Null).as_str().unwrap_or("all");
        let sort = f["sort"].as_str().unwrap_or("relevance");
        ensure!(
            matches!(scope, "all" | "conversation") && matches!(sort, "relevance" | "newest"),
            "invalid_argument: scope/sort"
        );
        ensure!(
            p.get("scope").is_none_or(V::is_string)
                && f.get("sort").is_none_or(V::is_string)
                && p.get("freshness")
                    .is_none_or(|v| matches!(v.as_str(), Some("indexed" | "wait-until-current")))
                && p.get("limit").is_none_or(V::is_number)
                && p.get("titles").is_none_or(V::is_boolean)
                && p.get("namedSessions")
                    .is_none_or(|v| v.as_array().is_some_and(|a| a.len() <= 512)),
            "invalid_argument"
        );
        let agents = list(f, "agents", 512, 64)?;
        let mut paths = list(
            f,
            "scopePaths",
            if p.yes("_resolvedScope") { 4096 } else { 64 },
            4096,
        )?;
        let since = f
            .get("since")
            .map(|v| iso_ms(db, v.as_str().context("invalid_argument: since")?))
            .transpose()?;
        let identity = json!([
            p["query"],
            scope,
            sort,
            since,
            agents,
            paths,
            p["titles"],
            p["namedSessions"]
        ]);
        let key = B64.encode(Sha256::digest(identity.to_string()))[..16].to_owned();
        for path in &mut paths {
            *path = plan::path_key(path);
        }
        Ok(Self {
            agents,
            paths: paths.into_iter().collect(),
            since,
            scope: scope.into(),
            newest: sort == "newest",
            key,
        })
    }

    fn contains(&self, cwd: &str) -> bool {
        if self.paths.is_empty() {
            return true;
        }
        if cwd.is_empty() {
            return false;
        }
        let key = plan::path_key(cwd);
        !key.is_empty()
            && (self.paths.contains(&key)
                || key.match_indices('/').any(|(i, _)| {
                    (i > 0 && self.paths.contains(&key[..i])) || self.paths.contains(&key[..=i])
                }))
    }
}

#[derive(Debug)]
struct Record {
    id: i64,
    updated: i64,
    count: i64,
    name: (String, String),
    fit: u8,
    digest: Option<String>,
}

fn records(
    db: &Connection,
    p: &V,
    scope: &Scope,
    plan: &Plan,
    cutoff: i64,
) -> Result<HashMap<i64, Record>> {
    let mut named = HashMap::new();
    if let Some(names) = p["namedSessions"].as_array() {
        for n in names {
            let key = (
                n.field("agent", 256)?.to_string(),
                n.field("sessionId", 2048)?.to_string(),
            );
            let fit = n.get("fit").map_or(1, |v| v.as_u64().unwrap_or(4));
            ensure!(fit <= 3, "invalid_argument: fit");
            named.insert(key, fit as u8);
        }
    }
    let mut stmt = db.prepare(
        "SELECT id,agent,session,title,cwd,path,updated,count,digest FROM files
        WHERE session IS NOT NULL AND modified>=? AND updated>=? ORDER BY updated DESC,id",
    )?;
    let mut rows = stmt.query([cutoff, scope.since.unwrap_or(i64::MIN)])?;
    let mut out = HashMap::new();
    while let Some(r) = rows.next()? {
        let agent: String = r.get(1)?;
        if !scope.agents.is_empty() && !scope.agents.contains(&agent) {
            continue;
        }
        let cwd = r.get::<_, Option<String>>(4)?.unwrap_or_default();
        if !scope.contains(&cwd) || !plan.operators(&cwd, &r.get::<_, String>(5)?) {
            continue;
        }
        let name = (agent, r.get(2)?);
        let title = if p["titles"] == false || plan.terms.is_empty() {
            0
        } else {
            plan.fit(&r.get::<_, String>(3)?)
        };
        let fit = title.max(*named.get(&name).unwrap_or(&0));
        let id = r.get(0)?;
        out.insert(
            id,
            Record {
                id,
                updated: r.get(6)?,
                count: r.get(7)?,
                name,
                fit,
                digest: r.get(8)?,
            },
        );
    }
    Ok(out)
}

struct Retrieval<'a> {
    db: &'a Connection,
    scope: &'a Scope,
    population: &'a HashMap<i64, Record>,
    incomplete: bool,
    left: usize,
}

#[derive(Clone, Copy)]
struct Match {
    id: i64,
    score: f64,
}
type Matches = HashMap<i64, Match>;

struct Look {
    route: &'static str,
    matches: Matches,
    written: bool,
}

fn quote(word: &str) -> String {
    format!("\"{}\"", plan::tokenize(word).replace('"', "\"\""))
}

fn ends(word: &str, include: bool) -> String {
    let base = word.trim_end_matches('.');
    let options = [base.to_owned(), format!("{base}."), format!("{base}...")];
    format!(
        "({})",
        options
            .iter()
            .filter(|s| include || *s != word)
            .map(|s| quote(s))
            .collect::<Vec<_>>()
            .join(" OR ")
    )
}

impl Retrieval<'_> {
    fn expression(&self, expr: &str) -> String {
        if self.scope.scope == "conversation" {
            format!("{{user_text assistant_text}}: ({expr})")
        } else {
            expr.into()
        }
    }

    fn find(
        &mut self,
        expr: &str,
        inner: &[String],
        tier: usize,
        hits: &mut Matches,
    ) -> Result<bool> {
        if self.left == 0 {
            self.incomplete = true;
            return Ok(false);
        }
        let expression = if inner.is_empty() {
            self.expression(expr)
        } else {
            expr.to_string()
        };
        let mut stmt = self.db.prepare_cached(
            "SELECT m.file,m.id,-bm25(words,3.0,2.0,1.0) FROM words
             JOIN messages m ON m.id=words.rowid WHERE words MATCH ? ORDER BY words.rowid DESC",
        )?;
        let mut rows = stmt.query([expression])?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            if self.left == 0 || count >= MESSAGES {
                self.incomplete = true;
                break;
            }
            self.left -= 1;
            let file: i64 = row.get(0)?;
            if !self.population.contains_key(&file) {
                continue;
            }
            let id: i64 = row.get(1)?;
            if !inner.is_empty() {
                let text: String = self
                    .db
                    .prepare_cached("SELECT body FROM messages WHERE id=?")?
                    .query_row([id], |r| r.get(0))?;
                let lower = text.to_lowercase();
                if !inner.iter().all(|w| {
                    lower.match_indices(w).any(|(i, _)| {
                        !lower[..i].ends_with(|c: char| c.is_ascii_alphanumeric())
                            && !lower[i + w.len()..]
                                .starts_with(|c: char| c.is_ascii_alphanumeric())
                    })
                }) {
                    continue;
                }
            }
            count += 1;
            let score = row.get::<_, f64>(2)? - tier as f64 * 10_000.0;
            if hits
                .get(&file)
                .is_none_or(|m| score > m.score || (score == m.score && id < m.id))
            {
                hits.insert(file, Match { id, score });
            }
        }
        Ok(count > 0)
    }

    fn inner(&mut self, terms: &[String], tier: usize, hits: &mut Matches) -> Result<bool> {
        let mut inner = Vec::new();
        let mut expr = Vec::new();
        for term in terms {
            let lower = term.to_lowercase();
            let pieces = plan::pieces(&lower, 12);
            if pieces.is_empty() {
                expr.push(self.expression(&ends(term, true)));
            } else {
                inner.push(lower.trim_end_matches('.').to_string());
                expr.extend(pieces.iter().map(|s| quote(s)));
            }
        }
        if inner.is_empty() {
            return Ok(false);
        }
        self.find(&expr.join(" AND "), &inner, tier, hits)
    }

    fn look(&mut self, plan: &Plan, terms: &[String]) -> Result<Look> {
        let mut hits = HashMap::new();
        let mut written = false;
        let mut tier = 0;
        if terms.len() > 1 || plan.literal {
            let phrase = terms.join(" ");
            let exact = self.find(&quote(&phrase), &[], tier, &mut hits)?;
            tier += usize::from(exact);
            written = self.find(&ends(&phrase, false), &[], tier, &mut hits)?;
            tier += usize::from(written);
            if exact {
                if terms.len() == 1 {
                    self.inner(terms, tier, &mut hits)?;
                }
                return Ok(Look {
                    matches: hits,
                    route: "phrase",
                    written: true,
                });
            }
            if terms.len() > 1 {
                let expr = terms
                    .iter()
                    .map(|s| quote(s))
                    .collect::<Vec<_>>()
                    .join(" AND ");
                let and = self.find(&expr, &[], tier, &mut hits)?;
                tier += usize::from(and);
                let wider = terms
                    .iter()
                    .map(|s| ends(s, true))
                    .collect::<Vec<_>>()
                    .join(" AND ");
                let more = self.find(&format!("({wider}) NOT ({expr})"), &[], tier, &mut hits)?;
                written |= more;
                tier += usize::from(more);
                if and {
                    return Ok(Look {
                        matches: hits,
                        route: "and",
                        written: true,
                    });
                }
            }
            let inner = self.inner(terms, tier, &mut hits)?;
            written |= inner;
            tier += usize::from(inner);
        }
        let expanded = plan.expansion(terms);
        let expr = expanded
            .iter()
            .map(|s| quote(s))
            .collect::<Vec<_>>()
            .join(" OR ");
        let exact = self.find(&expr, &[], tier, &mut hits)?;
        let wider = expanded
            .iter()
            .map(|s| ends(s, true))
            .collect::<Vec<_>>()
            .join(" OR ");
        self.find(
            &format!("({wider}) NOT ({expr})"),
            &[],
            tier + usize::from(exact),
            &mut hits,
        )?;
        Ok(Look {
            matches: hits,
            route: "or",
            written,
        })
    }

    fn occurrences(&mut self, word: &str) -> Result<usize> {
        let mut stmt = self.db.prepare_cached(
            "SELECT m.file FROM words JOIN messages m ON m.id=words.rowid WHERE words MATCH ?",
        )?;
        let mut rows = stmt.query([self.expression(&ends(word, true))])?;
        let mut count = 0;
        while let Some(r) = rows.next()? {
            if self.left == 0 {
                self.incomplete = true;
                break;
            }
            self.left -= 1;
            if self.population.contains_key(&r.get(0)?) {
                count += 1;
            }
            if count == 64 {
                break;
            }
        }
        Ok(count)
    }

    fn repair(&mut self, terms: &[String]) -> Result<Option<Vec<String>>> {
        let mut repaired = terms.to_vec();
        let mut left = 4000;
        self.db.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS temp.vocab USING fts5vocab(main,words,'row')",
        )?;
        for word in &mut repaired {
            if self.incomplete {
                break;
            }
            let lower = word.to_lowercase();
            let chars = lower.chars().collect::<Vec<_>>();
            if !(4..=40).contains(&chars.len()) || self.occurrences(&lower)? > 0 {
                continue;
            }
            for prefix in [
                format!("{}{}", chars[0], chars[1]),
                format!("{}{}", chars[1], chars[0]),
                chars[0].to_string(),
            ] {
                let mut stmt = self.db.prepare_cached(
                    "SELECT term FROM temp.vocab WHERE term>=? ORDER BY term LIMIT ?",
                )?;
                let mut rows = stmt.query(rusqlite::params![prefix, left])?;
                let mut candidates = Vec::new();
                while let Some(row) = rows.next()? {
                    let term: String = row.get(0)?;
                    if !term.starts_with(&prefix) {
                        break;
                    }
                    left -= 1;
                    let len = term.chars().count();
                    if len >= 3 && len.abs_diff(chars.len()) <= 2 {
                        let score = plan::similarity(&lower, &term);
                        if score >= 0.82 {
                            candidates.push((term, score));
                        }
                    }
                }
                candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
                let mut best = None;
                for (candidate, score) in candidates.into_iter().take(8) {
                    let seen = self.occurrences(&candidate)?;
                    if seen >= 2
                        && best
                            .as_ref()
                            .is_none_or(|(s, n, _)| (score, seen) > (*s, *n))
                    {
                        best = Some((score, seen, candidate));
                    }
                }
                if left == 0 {
                    self.incomplete = true;
                }
                if let Some((_, _, term)) = best {
                    *word = term;
                    break;
                }
                if self.incomplete {
                    break;
                }
            }
        }
        Ok((repaired != terms).then_some(repaired))
    }
}

struct Ranked<'a> {
    record: &'a Record,
    fit: u8,
    message: Option<Match>,
    score: f64,
}

fn rank<'a>(
    population: &'a HashMap<i64, Record>,
    matches: &Matches,
    operators_only: bool,
    newest: bool,
    incomplete: &mut bool,
) -> Vec<Ranked<'a>> {
    let mut entries = Vec::new();
    for record in population.values() {
        let message = matches.get(&record.id).copied();
        if !operators_only && message.is_none() && record.fit == 0 {
            continue;
        }
        let score = message.map_or(0.0, |m| m.score) - 0.02 * (record.count as f64).ln_1p();
        entries.push(Ranked {
            record,
            fit: record.fit,
            message,
            score,
        });
    }
    // Retain the copy with matching evidence, then prefer the newest copy.
    entries.sort_by(|a, b| {
        b.message
            .is_some()
            .cmp(&a.message.is_some())
            .then(b.record.updated.cmp(&a.record.updated))
            .then(b.score.total_cmp(&a.score))
            .then(a.record.id.cmp(&b.record.id))
    });
    let mut unique: Vec<Ranked<'a>> = Vec::new();
    let mut ids = HashMap::new();
    let mut digests = HashMap::new();
    for hit in entries {
        let owner = ids.get(&hit.record.name).copied().or_else(|| {
            hit.record
                .digest
                .as_ref()
                .and_then(|hash| digests.get(hash).copied())
        });
        if let Some(at) = owner {
            let prior: &mut Ranked<'_> = &mut unique[at];
            prior.fit = prior.fit.max(hit.fit);
            continue;
        }
        ids.insert(&hit.record.name, unique.len());
        if let Some(digest) = &hit.record.digest {
            digests.insert(digest, unique.len());
        }
        unique.push(hit);
    }
    let mut titles = 0;
    unique.retain(|hit| {
        if hit.message.is_some() || operators_only {
            return true;
        }
        titles += 1;
        titles <= CANDIDATES / 3
    });
    unique.sort_by(|a, b| {
        let relevant = if newest || operators_only {
            std::cmp::Ordering::Equal
        } else {
            b.fit.cmp(&a.fit).then_with(|| {
                if a.fit == 0 {
                    b.score.total_cmp(&a.score)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
        };
        relevant
            .then(b.record.updated.cmp(&a.record.updated))
            .then(a.record.id.cmp(&b.record.id))
    });
    *incomplete |= unique.len() >= CANDIDATES || titles >= CANDIDATES / 3;
    unique.truncate(CANDIDATES);
    unique
}

fn timestamp(db: &Connection, ms: Option<i64>) -> Result<Option<String>> {
    Ok(db
        .prepare_cached("SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?/1000.0,'unixepoch')")?
        .query_row([ms], |r| r.get(0))?)
}

fn snippet(text: &str, marker: &regex::Regex) -> (String, bool) {
    let at = marker.find(text).map_or(0, |m| m.start());
    let start = text[..at]
        .char_indices()
        .rev()
        .nth(127)
        .map_or(0, |(i, _)| i);
    let part = &text[start..];
    let end = part.char_indices().nth(512).map_or(part.len(), |(i, _)| i);
    let marked = marker.replace_all(&part[..end], "[[$0]]");
    (
        format!(
            "{}{}{}",
            if start > 0 { "…" } else { "" },
            marked,
            if end < part.len() { "…" } else { "" }
        ),
        start > 0 || end < part.len(),
    )
}

fn hit(
    db: &Connection,
    entry: &Ranked<'_>,
    marker: &regex::Regex,
    snippets: &mut usize,
) -> Result<V> {
    let rec = entry.record;
    let mut stmt =
        db.prepare_cached("SELECT path,title,cwd,branch,resume FROM files WHERE id=?")?;
    let mut rows = stmt.query([rec.id])?;
    let r = rows.next()?.context("index changed")?;
    let path: String = r.get(0)?;
    let presence = match Path::new(&path).symlink_metadata() {
        Ok(meta) if meta.is_file() => "present",
        Err(e) if e.kind() == io::ErrorKind::NotFound => "missing",
        _ => "unverifiable",
    };
    let evidence = if let Some(m) = entry.message {
        let (role, ts, body): (String, Option<i64>, String) = db
            .prepare_cached("SELECT role,stamp,body FROM messages WHERE id=? AND file=?")?
            .query_row([m.id, rec.id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        let (text, cut) = snippet(&body, marker);
        *snippets += usize::from(cut);
        json!({"role":role,"timestamp":timestamp(db,ts)?,"snippet":text})
    } else {
        V::Null
    };
    let mut value = json!({"agent":rec.name.0,"sessionId":rec.name.1,"title":r.get::<_,String>(1)?,
        "cwd":r.get::<_,Option<String>>(2)?,"branch":r.get::<_,Option<String>>(3)?,
        "updatedAt":timestamp(db,Some(rec.updated))?, "messageCount":rec.count,
        "score":entry.score, "source":{"presence":presence,"filePath":path},"evidence":evidence});
    if presence == "present"
        && let Some(command) = r.get::<_, Option<String>>(4)?
    {
        value["resumeCommand"] = json!(command);
    }
    Ok(value)
}

fn cursor(
    value: &V,
    key: &str,
    generation: i64,
    incarnation: &str,
) -> std::result::Result<usize, V> {
    let malformed = || json!({"kind":"malformed-cursor"});
    let decoded = value
        .as_str()
        .filter(|s| s.len() <= 1024)
        .and_then(|s| B64.decode(s).ok())
        .and_then(|b| serde_json::from_slice::<V>(&b).ok())
        .ok_or_else(malformed)?;
    let epoch = decoded["g"].as_u64().ok_or_else(malformed)?;
    let offset = decoded["o"]
        .as_u64()
        .filter(|n| *n <= CANDIDATES as u64)
        .ok_or_else(malformed)?;
    if !decoded["k"].is_string() {
        return Err(malformed());
    }
    if epoch != generation as u64 || decoded["i"] != incarnation {
        return Err(
            json!({"kind":"stale-cursor","generation":generation,"expectedGeneration":epoch}),
        );
    }
    if decoded["k"] != key {
        return Err(malformed());
    }
    Ok(offset as usize)
}

pub(super) fn page(db: &Connection, p: &V, cutoff: i64, freshness: bool) -> Result<V> {
    let start = Instant::now();
    let scope = Scope::new(db, p)?;
    if !p["within"].is_null() {
        return Ok(unavailable("scope-unknown"));
    }
    if !scope.agents.is_empty() && !scope.agents.iter().any(|s| AGENTS.contains(&s.as_str())) {
        return Ok(unavailable("unsupported-agent"));
    }
    let (generation, incarnation): (i64, String) =
        db.query_row("SELECT generation,incarnation FROM state", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let offset = if let Some(value) = p.get("cursor") {
        match cursor(value, &scope.key, generation, &incarnation) {
            Ok(offset) => offset,
            Err(reason) => return Ok(reason),
        }
    } else {
        0
    };
    let limit = p["limit"].as_i64().unwrap_or(20).clamp(1, 100) as usize;
    let plan = Plan::parse(p.s("query"));
    let mut population = HashMap::new();
    let mut matches = HashMap::new();
    let mut route = "or".to_string();
    let mut incomplete = false;
    let mut terms = plan.terms.clone();
    if !terms.is_empty() || plan.has_operator() {
        population = records(db, p, &scope, &plan, cutoff)?;
    }
    if !terms.is_empty() && !population.is_empty() {
        let mut retrieval = Retrieval {
            db,
            scope: &scope,
            population: &population,
            incomplete: false,
            left: POSTINGS,
        };
        let first = retrieval.look(&plan, &terms)?;
        route = first.route.into();
        matches = first.matches;
        if !first.written
            && let Some(repaired) = retrieval.repair(&terms)?
        {
            let attempt = retrieval.look(&plan, &repaired)?;
            if !attempt.matches.is_empty() {
                route = format!("typo+{}", attempt.route);
                matches = attempt.matches;
                terms = repaired;
            }
        }
        incomplete = retrieval.incomplete;
    }
    let ranked = rank(
        &population,
        &matches,
        terms.is_empty(),
        scope.newest,
        &mut incomplete,
    );
    let mut keys = plan.expansion(&terms);
    keys.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let marker = regex::Regex::new(&format!(
        "(?i){}",
        keys.iter()
            .map(|s| regex::escape(s))
            .collect::<Vec<_>>()
            .join("|")
    ))?;
    let mut snippets = 0;
    let hits = ranked
        .iter()
        .skip(offset)
        .take(limit)
        .map(|item| hit(db, item, &marker, &mut snippets))
        .collect::<Result<Vec<_>>>()?;
    let next = offset + hits.len();
    let cursor = (next < ranked.len()).then(|| {
        B64.encode(json!({"i":incarnation,"g":generation,"o":next,"k":scope.key}).to_string())
    });
    let mut out = json!({"kind":"results","hits":hits,"page":{"hasMore":cursor.is_some(),"cursor":cursor},
        "generation":generation,"durationMs":start.elapsed().as_millis(),
        "truncated":{"query":plan.truncated,"candidates":incomplete,"snippets":snippets,"freshness":freshness}});
    if p["debug"] == true {
        let mut report = json!({"route":route,"scope":scope.scope});
        if terms != plan.terms {
            report["repairedTerms"] = json!(terms);
        }
        let mut debug = report.clone();
        debug.as_object_mut().unwrap().remove("scope");
        debug["plannerReport"] = report;
        out["debug"] = debug;
    }
    Ok(out)
}
