//! Version-matched Pod manuals. Use only compiled-in topics and documents.
//! The JSON "skills" operation in the editor remains a separate API.
use super::*;
mod install;
pub(crate) use install::refresh_global;

struct Topic {
    name: &'static str,
    manual: &'static str,
    refs: &'static [(&'static str, &'static str)],
}

macro_rules! topic {
    ($name:literal, $($page:literal),+ $(,)?) => {
        Topic {
            name: $name,
            manual: include_str!(concat!("../skills/", $name, "/SKILL.md")),
            refs: &[$(($page, include_str!(concat!("../skills/", $name, "/references/", $page, ".md")))),+],
        }
    };
}

const TOPICS: &[Topic] = &[
    topic!(
        "orchestration",
        "coordinator-loop",
        "low-level-topology",
        "messaging-and-gates",
        "parallel-start",
        "placement-and-remote",
        "recovery-and-cleanup",
        "worker-teardown"
    ),
    topic!(
        "pod-cli",
        "automations",
        "bots",
        "bot-import",
        "github",
        "items",
        "messages",
        "search",
        "takeover",
        "worktrees"
    ),
];

fn metadata(topic: &Topic) -> (&str, &str) {
    let (header, body) = topic
        .manual
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---\n"))
        .or_else(|| {
            topic
                .manual
                .strip_prefix("---\r\n")
                .and_then(|s| s.split_once("\r\n---\r\n"))
        })
        .expect("bundled skill frontmatter");
    (
        header
            .lines()
            .find_map(|s| s.strip_prefix("description: "))
            .expect("bundled description"),
        body.trim_start(),
    )
}

#[derive(Default)]
struct Options {
    name: Option<String>,
    page: Option<String>,
    full: bool,
    list_refs: bool,
    json: bool,
}

fn parse(args: &[String], list: bool) -> Result<Options> {
    let mut opt = Options::default();
    let mut it = args.iter();
    while let Some(word) = it.next() {
        let (key, inline) = word
            .split_once('=')
            .map_or((word.as_str(), None), |(k, v)| (k, Some(v)));
        match key {
            "--json" if inline.is_none() && !opt.json => opt.json = true,
            "--full" if !list && inline.is_none() && !opt.full => opt.full = true,
            "--references" if !list && inline.is_none() && !opt.list_refs => opt.list_refs = true,
            "--topic" | "--reference" if !list => {
                let value = inline
                    .or_else(|| it.next().map(String::as_str))
                    .unwrap_or("")
                    .trim();
                ensure!(
                    !value.is_empty() && !value.starts_with('-'),
                    "{key} に名前が必要です"
                );
                let target = if key == "--topic" {
                    &mut opt.name
                } else {
                    &mut opt.page
                };
                ensure!(
                    target.replace(value.to_owned()).is_none(),
                    "{key} が重複しています"
                );
            }
            _ if !list && !word.starts_with('-') && opt.name.is_none() => {
                opt.name = Some(word.clone())
            }
            _ => bail!("スキルの引数を確認してください　{word}"),
        }
    }
    ensure!(
        [opt.full, opt.list_refs, opt.page.is_some()]
            .into_iter()
            .filter(|v| *v)
            .count()
            <= 1,
        "--full、--references、--reference は一つだけ指定してください"
    );
    Ok(opt)
}

// Never accept a Bot ID, choices or a path to a document as a caller argument.
#[derive(Default)]
struct Reader {
    choices: Option<V>,
    features: Option<features::Features>,
    worker: bool,
}
impl Reader {
    fn from_session(db: &Store, claim: &str) -> Result<Self> {
        let id = claim
            .split_once('.')
            .context("会話の識別情報がありません")?
            .0;
        let c = db.chat(id)?;
        ensure!(
            arguments::session_claim(&c).as_deref() == Some(claim) && c.n("pid") > 0,
            "会話が終了しています"
        );
        let worker = c["kind"] == "worker";
        let b = db.bot(c.s("bot"))?;
        Ok(Self {
            worker,
            features: Some(db.features()?),
            choices: if worker {
                None
            } else {
                Some(catalog::work_choices(db, &b)?)
            },
        })
    }
    fn allows(&self, page: &str) -> bool {
        match (page, self.features.as_ref()) {
            ("search", _) if self.worker => false,
            ("automations", Some(flags)) => flags.automations,
            ("github", Some(flags)) => flags.automations && flags.github,
            _ => true,
        }
    }
    fn note(&self, topic: &str, reference: Option<&str>, full: bool) -> String {
        let mut parts = Vec::new();
        let has = |page| full || reference == Some(page);
        let worker = topic == "orchestration";
        if self.worker {
            parts.push("このセッションは Worker。委任時の指示と対象範囲を守り、Bot 本人用の操作を使わない。");
        } else if let Some(choices) = &self.choices {
            let (code, questions) = catalog::guidance_parts(choices);
            if worker || has("bots") || has("worktrees") || has("automations") || has("github") {
                parts.push(code);
            }
            if worker || has("items") || has("bots") {
                parts.push(questions);
            }
        } else if worker || has("automations") || has("github") || has("bots") {
            parts.push("この操作からは担当設定を確認できない。会話に渡された担当・質問先・権限を優先する。");
        }
        if let Some(flags) = &self.features {
            if !flags.automations {
                parts.push("このホストでは自動実行が無効。")
            }
            if !flags.github {
                parts.push("このホストでは GitHub 連携が無効。")
            }
        }
        if !self.worker && topic == "pod-cli" && reference == Some("bots") {
            if self.allows("automations") {
                parts.push("予定の提案は --reference automations を参照する。");
            }
            if self.allows("github") {
                parts.push("PR の担当と監視条件は --reference github を参照する。");
            }
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("> {}\n\n", parts.join(" "))
        }
    }
}

fn find_topic(name: &str) -> Result<&'static Topic> {
    let name = match name {
        "orca-cli" | "herdr-pod" | "herdr-bots" => "pod-cli",
        other => other,
    };
    TOPICS
        .iter()
        .find(|topic| topic.name == name)
        .context("不明なスキルです。skills list で一覧を確認してください")
}

fn output(list: bool, opt: Options, reader: &Reader) -> Result<V> {
    if list {
        let topics = TOPICS
            .iter()
            .map(|t| json!({"name":t.name,"description":metadata(t).0}))
            .collect::<Vec<_>>();
        return Ok(if opt.json {
            json!({"topics":topics})
        } else {
            json!(
                topics
                    .iter()
                    .map(|t| format!("{}: {}", t.s("name"), t.s("description")))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        });
    }
    let topic =
        find_topic(opt.name.as_deref().context(
            "skills get の後に名前を指定してください。skills list で一覧を確認できます",
        )?)?;
    let name = topic.name;
    let pages = || {
        topic
            .refs
            .iter()
            .copied()
            .filter(|(page, _)| reader.allows(page))
    };
    if opt.list_refs {
        let names = pages().map(|(page, _)| page).collect::<Vec<_>>();
        return Ok(if opt.json {
            json!({"name":name,"references":names})
        } else {
            json!(names.join("\n"))
        });
    }
    if let Some(key) = opt.page {
        let key = key.strip_prefix("references/").unwrap_or(&key);
        let key = key.strip_suffix(".md").unwrap_or(key);
        let (_, text) = pages()
            .find(|(page, _)| *page == key)
            .context("参照できない項目です。--references で一覧を確認してください")?;
        let markdown = reader.note(name, Some(key), false) + text;
        return Ok(if opt.json {
            json!({"name":name,"reference":key,"markdown":markdown})
        } else {
            json!(markdown)
        });
    }
    let body = metadata(topic).1;
    let mut markdown = String::new();
    if opt.json || opt.full {
        markdown.push_str(&topic.manual[..topic.manual.len() - body.len()]);
    }
    markdown.push_str(&reader.note(name, None, opt.full));
    markdown.push_str(body);
    if opt.full {
        markdown.push_str("\n---\n\n# Bundled references\n");
        for (page, text) in pages() {
            markdown.push_str(&format!(
                "\n<!-- bundled-reference: references/{page}.md -->\n\n{text}\n"
            ));
        }
    }
    Ok(if opt.json {
        json!({"name":name,"full":opt.full,"markdown":markdown})
    } else {
        json!(markdown)
    })
}

pub(super) fn run(args: &[String]) -> Result<V> {
    if matches!(args[0].as_str(), "installed" | "install" | "update") {
        return install::run(args);
    }
    let list = args[0] == "list";
    let opt = parse(&args[1..], list)?;
    let reader = if !list && let Ok(claim) = env::var(arguments::SESSION_ENV) {
        let home = env::var_os("HERDR_BOTS_HOME").context("会話の保存先を確認してください")?;
        let root = PathBuf::from(home);
        ensure!(
            root.join("bots.sqlite").is_file(),
            "会話の保存先を確認してください"
        );
        Reader::from_session(
            &Store::context_reader(root, Duration::from_secs(1))?,
            &claim,
        )?
    } else {
        Reader::default()
    };
    let value = output(list, opt, &reader)?;
    if let Some(text) = value.as_str() {
        println!("{}", text.trim_end());
        Ok(V::Null)
    } else {
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn get(input: &str, r: &Reader) -> Result<V> {
        let args = input
            .split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>();
        output(false, parse(&args, false)?, r)
    }
    #[test]
    fn version_matched_guides() -> Result<()> {
        let r = Reader {
            choices: Some(json!({"codeWork":"self","questions":"chat"})),
            features: Some(features::Features {
                bots: true,
                automations: false,
                github: true,
            }),
            worker: false,
        };
        let index = get("orca-cli --reference references/bots.md --json", &r)?;
        assert_eq!(index["name"], "pod-cli");
        assert!(index.s("markdown").contains("チャットで進める"));
        let references = get("orchestration --references --json", &r)?;
        assert_eq!(
            references["references"],
            json!([
                "coordinator-loop",
                "low-level-topology",
                "messaging-and-gates",
                "parallel-start",
                "placement-and-remote",
                "recovery-and-cleanup",
                "worker-teardown"
            ])
        );
        for page in references["references"].as_array().unwrap() {
            let guide = get(
                &format!(
                    "orchestration --reference {} --json",
                    page.as_str().unwrap()
                ),
                &r,
            )?;
            assert_eq!(guide["reference"], *page);
            assert!(guide.s("markdown").contains("# "));
        }
        assert!(
            get("pod-cli --reference search", &r)?
                .as_str()
                .unwrap()
                .contains("--index-status")
        );
        let worker = Reader {
            worker: true,
            ..Reader::default()
        };
        assert!(get("pod-cli --reference search", &worker).is_err());
        assert!(
            !get("orchestration", &r)?
                .as_str()
                .unwrap()
                .starts_with("---")
        );
        assert!(
            get("orchestration --json", &r)?
                .s("markdown")
                .starts_with("---")
        );
        assert!(
            get("orchestration --full", &r)?
                .as_str()
                .unwrap()
                .contains("references/placement-and-remote.md")
        );
        assert!(get("pod-cli --reference automations", &r).is_err());
        assert!(
            !get("pod-cli --references", &r)?
                .as_str()
                .unwrap()
                .contains("automations")
        );
        assert!(
            !get("pod-cli --full", &r)?
                .as_str()
                .unwrap()
                .contains("references/automations.md")
        );
        for invalid in [
            "pod-cli --reference ../bots",
            "pod-cli --full --references",
            "pod-cli --reference",
            "unknown",
        ] {
            assert!(get(invalid, &r).is_err(), "{invalid}");
        }
        Ok(())
    }
}
