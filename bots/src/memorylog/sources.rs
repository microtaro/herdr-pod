//! Local equivalent of bot-memory-source. Only host observations participate.
//! Keep different outside sources on mixed turns. No label means owner only.
use super::*;

#[derive(Clone, Debug)]
pub struct Source {
    place: String,
    person: String,
    link: String,
}
impl Source {
    fn new(place: &str, person: &str, link: &str) -> Self {
        Self {
            place: place.to_owned(),
            person: person.to_owned(),
            link: link.to_owned(),
        }
    }
}
pub(crate) fn cleaned(s: &str) -> String {
    let mut used = 0;
    s.split(|c: char| c.is_whitespace() || matches!(c, '·' | '<' | '>'))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= 200
        })
        .collect()
}
#[derive(Default)]
struct Sources {
    places: Vec<(String, Vec<String>)>,
    urls: Vec<String>,
}
impl Sources {
    fn add(&mut self, source: Option<Source>) {
        let Some(Source {
            place,
            person,
            link,
        }) = source
        else {
            return;
        };
        if !link.is_empty() && self.urls.len() < 2 && !self.urls.contains(&link) {
            self.urls.push(link);
        }
        let people = if let Some(i) = self.places.iter().position(|p| p.0 == place) {
            &mut self.places[i].1
        } else {
            if self.places.len() >= 200 {
                return;
            }
            self.places.push((place, vec![]));
            &mut self.places.last_mut().unwrap().1
        };
        if !person.is_empty() && people.len() < 200 && !people.contains(&person) {
            people.push(person);
        }
    }
    fn label(&self) -> V {
        if self.places.is_empty() {
            return V::Null;
        }
        let text = self
            .places
            .iter()
            .map(|(place, people)| {
                if people.is_empty() {
                    place.clone()
                } else {
                    format!("{place}, {}", people.join(" + "))
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        let mut label = cleaned(&text);
        if let [url] = self.urls.as_slice()
            && url.encode_utf16().count() <= 300
            && url.strip_prefix("https://").is_some_and(|x| {
                !x.is_empty() && !x.contains(|c: char| c.is_whitespace() || matches!(c, '<' | '>'))
            })
        {
            label.push_str(&format!(" <{url}>"));
        }
        json!(label)
    }
}

pub fn automation_label(spec: &V, event: &V) -> V {
    let mut sources = Sources::default();
    let service = match event.s("source") {
        "github" => "GitHub",
        other => other,
    };
    let place = event.s("place");
    let mut label = if service.is_empty() {
        format!("Automation {}", spec.s("title"))
    } else if place.is_empty() {
        service.to_owned()
    } else if place == service || place.strip_prefix(service).is_some_and(|rest| rest.starts_with(' ')) {
        place.to_owned()
    } else {
        format!("{service} {place}")
    };
    if !event.s("actor").is_empty() {
        label.push_str(&format!(", {}",event.s("actor")));
    }
    sources.add(Some(Source::new(&label, "", event.s("url"))));
    sources.label()
}

pub fn origin(db: &Store, m: &V) -> Result<Option<Source>> {
    let input = context::input::fields(m);
    let label = input.s("memorySource");
    if !label.is_empty() {
        let (place, url) = label.strip_suffix('>').and_then(|s|s.rsplit_once(" <"))
            .unwrap_or((label, ""));
        return Ok(Some(Source::new(place, "", url)));
    }
    if m["purpose"] == "github" {
        let entry=db.rows("SELECT g.author,g.url,r.repo FROM github_inbox g JOIN github_routes r ON r.id=g.route WHERE g.message=? AND g.chat=?",params![m["id"],m["chat"]])?.pop();
        return Ok(Some(if let Some(entry) = entry {
            Source::new(
                &format!("GitHub {}", entry.s("repo")),
                entry.s("author"),
                entry.s("url"),
            )
        } else {
            Source::new("GitHub", "", "")
        }));
    }
    if m["role"] == "automation" {
        let execution = db
            .rows(
                "SELECT spec FROM executions WHERE message=? AND chat=? ORDER BY id DESC LIMIT 1",
                params![m["id"], m["chat"]],
            )?
            .pop()
            .unwrap_or_default();
        let spec: V = serde_json::from_str(execution.s("spec")).unwrap_or_default();
        let event = &spec["eventOrigin"];
        if !event.s("place").is_empty() {
            let mut text = event.s("place").to_owned();
            if !event.s("actor").is_empty() {
                text.push_str(&format!(", {}", event.s("actor")));
            }
            return Ok(Some(Source::new(&cleaned(&text), "", event.s("url"))));
        }
        return Ok(Some(Source::new(
            &cleaned(&format!("Automation {}", spec.s("title"))),
            "",
            "",
        )));
    }
    if matches!(m.s("purpose"), "item" | "reassign")
        && matches!(m.s("role"), "owner" | "item" | "handoff")
    {
        let data: V = serde_json::from_str(m.s("mail_payload")).unwrap_or_default();
        if m["role"] == "owner"
            && data["ownerSourced"] == true
            && data["botItems"].as_array().is_some_and(|a| !a.is_empty())
        {
            return Ok(None);
        }
        return Ok(Some(Source::new("another agent", "", "")));
    }
    Ok((m["source"].is_string()
        || matches!(
            m.s("role"),
            "peer" | "report" | "handoff" | "item" | "answer"
        ))
    .then(|| Source::new("another agent", "", "")))
}

pub fn turn_source(db: &Store, opener: i64, source: Option<Source>) -> Result<V> {
    let mut all = Sources::default();
    all.add(source);
    for row in db.rows("SELECT m.* FROM turn_inputs a JOIN messages m ON m.id=a.message WHERE a.opener=? ORDER BY a.rowid",[opener])?{
        all.add(origin(db,&row)?);
    }
    Ok(all.label())
}

#[test]
fn aggregate_sources() {
    let mut sources = Sources::default();
    assert_eq!(sources.label(), V::Null);
    let first = Source::new("GitHub org/repo", "Dana", "https://example.org/a");
    sources.add(Some(first.clone()));
    sources.add(Some(first));
    sources.add(Some(Source::new("another agent", "", "")));
    sources.add(Some(Source::new(
        "GitHub org/repo",
        "Bob",
        "https://example.org/a",
    )));
    assert_eq!(
        sources.label(),
        "GitHub org/repo, Dana + Bob; another agent <https://example.org/a>"
    );
    sources.add(Some(Source::new(
        "GitHub org/repo",
        "Bob",
        "https://example.org/b",
    )));
    assert_eq!(
        sources.label(),
        "GitHub org/repo, Dana + Bob; another agent"
    );
    let mut other = Sources::default();
    other.add(Some(Source::new(
        "Automation  · <確認>\n表",
        "",
        "http://example.org",
    )));
    assert_eq!(other.label(), "Automation 確認 表");
    assert_eq!(cleaned(&("a".repeat(199) + "🌏")), "a".repeat(199));
}
