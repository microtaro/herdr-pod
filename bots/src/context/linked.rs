//! Project membership determines when to read a list. Delivery and compaction
//! track the section the child actually received, independently of membership.
use super::*;

#[derive(Default)]
pub(super) struct State {
    projects: Option<String>,
    text: String,
    live: bool,
}

#[derive(Clone, Copy)]
enum Delivery {
    Index,
    Loaded,
    Names,
}

struct Project {
    name: String,
    skills: Vec<V>,
}

fn section(
    projects: &[Project],
    delivery: Delivery,
    agent: &str,
    worker: bool,
    choices: &V,
) -> String {
    if projects.is_empty() {
        return String::new();
    }
    let usage = if worker {
        "担当の仕事に当てはまるものを使う。"
    } else if choices["codeWork"] == "self" {
        "該当するプロジェクトで自分が作業するときに使う。"
    } else {
        "計画と進行に使い、コードを委任するときは該当するスキル名を Worker の依頼に記す。"
    };
    let names = projects
        .iter()
        .map(|p| quote(agent, &p.name))
        .collect::<Vec<_>>()
        .join(", ");
    let mut text = format!("## 連携プロジェクトのスキル\n\n{names} のスキル。{usage}");
    let mut lines = Vec::new();
    match delivery {
        Delivery::Loaded => return text,
        Delivery::Names => {
            for p in projects {
                let skills = p
                    .skills
                    .iter()
                    .map(|s| quote(agent, s.s("name")))
                    .collect::<Vec<_>>()
                    .join(", ");
                lines.push(format!("- {}: {skills}", quote(agent, &p.name)));
            }
        }
        Delivery::Index => {
            let mut used = 0;
            let len = |line: &str| line.encode_utf16().count() + 1;
            for (manual, intro) in [
                (
                    false,
                    "未読のスキルです。該当するときは先に SKILL.md を読んでください。",
                ),
                (
                    true,
                    "手動限定（manualOnly）。本人が名前を指定したときだけ、先に SKILL.md を読んで使ってください。",
                ),
            ] {
                let listed = projects
                    .iter()
                    .filter_map(|p| {
                        let rows = p
                            .skills
                            .iter()
                            .filter(|s| s.yes("manualOnly") == manual)
                            .collect::<Vec<_>>();
                        (!rows.is_empty()).then_some((&p.name, rows))
                    })
                    .collect::<Vec<_>>();
                if listed.is_empty() {
                    continue;
                }
                if used + len(intro) > 12_000 {
                    let rest: usize = listed.iter().map(|(_, s)| s.len()).sum();
                    lines.push(format!(
                        "- 本人の名指しが必要なスキルをほかに {rest} 件省略"
                    ));
                    continue;
                }
                lines.push(intro.to_owned());
                used += len(intro);
                for (n, (project, skills)) in listed.iter().enumerate() {
                    let header = format!("- {}:", quote(agent, project));
                    if used + len(&header) > 12_000 {
                        let note = format!("- ほか {} プロジェクトを省略", listed.len() - n);
                        used += len(&note);
                        lines.push(note);
                        break;
                    }
                    used += len(&header);
                    lines.push(header);
                    for (i, row) in skills.iter().enumerate() {
                        let name = quote(agent, row.s("name"));
                        let detail = if manual {
                            String::new()
                        } else {
                            format!(": {}", quote(agent, row.s("description")))
                        };
                        let line = format!("  - {name}{detail} → {}", quote(agent, row.s("path")));
                        if used + len(&line) > 12_000 {
                            let note = format!("  - ほか {} 件を省略", skills.len() - i);
                            used += len(&note);
                            lines.push(note);
                            break;
                        }
                        used += len(&line);
                        lines.push(line);
                    }
                }
            }
        }
    }
    text.push_str("\n\n");
    text.push_str(&lines.join("\n"));
    text
}

struct Selection {
    ids: Vec<String>,
    disabled: V,
    home: bool,
    worker: bool,
}

impl Selection {
    fn read(db: &Store, b: &V, c: &V) -> Result<Self> {
        ensure!(
            c["bot"].is_string() && c["bot"] == b["id"],
            "スキルの所有者が違います"
        );
        homes::check(b)?;
        let worker = c["kind"] == "worker";
        let project = if worker {
            projects::worker_project(db, b, c)?
        } else {
            projects::chat_project(db, b, c)?
        };
        let home = if worker {
            catalog::home_worker(db, b, c, project.as_deref())?
        } else {
            matches!(c.s("kind"), "home" | "chat")
                && (c["cwd"] == b["home"]
                    || c["cwd"] == b["project"] && project.as_deref() == Some(b.s("project")))
        };
        let spec = projects::get(
            db,
            if home {
                b.s("project")
            } else {
                project.as_deref().unwrap_or_default()
            },
        )?;
        let ids = if home {
            // A saved path may now belong to a different registration, or
            // a selected project ID may have been removed. Check the same
            // host-local bindings as linked_roots, without touching a checkout.
            let prefs: V = serde_json::from_str(b.s("preferences"))?;
            let mut valid = Vec::new();
            for id in catalog::effective_skill_ids(db, b)? {
                if catalog::skill_path(db, &id, &prefs["skillRegistrations"])?.is_some() {
                    valid.push(id);
                }
            }
            valid
        } else {
            spec["members"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|m| m.s("path"))
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect()
        };
        Ok(Self {
            ids,
            disabled: spec["config"]["disabledSkills"].clone(),
            home,
            worker,
        })
    }
    fn key(&self, choices: &V) -> String {
        if self.ids.is_empty() {
            return String::new();
        }
        let mut ids = self.ids.clone();
        ids.sort();
        let mut disabled = self
            .disabled
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, v)| **v == true)
            .map(|(k, _)| k)
            .collect::<Vec<_>>();
        disabled.sort();
        let mut value = json!({"ids":ids,"disabled":disabled});
        if !self.worker {
            value["codeWork"] = choices["codeWork"].clone();
        }
        hash(&value.to_string())
    }
    fn scan(&self, db: &Store, b: &V, c: &V, sync: bool) -> Result<Vec<Project>> {
        if !self.home {
            // A task checkout may expose a subset of a project's members. Do not
            // grant it the Bot's linked root or any of the Bot's own skills.
            let rows = skill_entries(db, b, c, Path::new(b.s("home")), false)
                .context("作業先を確認できません")?;
            let mut grouped = std::collections::BTreeMap::<String, Vec<V>>::new();
            for row in rows {
                if !row.s("project").is_empty() {
                    grouped
                        .entry(row.s("project").to_owned())
                        .or_default()
                        .push(row);
                }
            }
            return Ok(grouped
                .into_iter()
                .map(|(name, skills)| Project { name, skills })
                .collect());
        }
        let groups = if sync {
            catalog::refresh_links_with_skills(db, b, c)?.context("リンクを準備できません")?
        } else {
            let mut groups = Vec::new();
            for dir in catalog::linked_roots(db, b)?.unwrap_or_default() {
                let path = PathBuf::from(dir.as_str().context("登録先を確認してください")?);
                let mut rows = files::project_skills(&path)?.1;
                rows.retain(|s| self.disabled[s.s("name")] != true);
                groups.push((path, rows));
            }
            groups
        };
        let mut projects = Vec::new();
        for (path, mut skills) in groups {
            if skills.is_empty() {
                continue;
            }
            for skill in &mut skills {
                skill["path"] = json!(Path::new(skill.s("folder")).join("SKILL.md"));
            }
            let spec = projects::get(db, path.to_str().context("登録先を確認してください")?)?;
            projects.push(Project {
                name: spec.s("name").to_owned(),
                skills,
            });
        }
        Ok(projects)
    }
}

pub(crate) struct Launch {
    key: String,
    pub text: String,
    fallback: String,
    live: bool,
    pub offline: files::Offline,
}

pub(crate) fn launch(db: &Store, b: &V, c: &V, choices: &V, settings: &mut V) -> Result<Launch> {
    let mut selected = Selection::read(db, b, c)?;
    let sync = selected.home && settings["permission"] != "read";
    let agent = c.s("agent");
    let live = sync && matches!(agent, "claude" | "codex");
    if sync && agent == "pi" {
        settings["ownSkillFolders"] = json!(files::own_skill_folders(Path::new(b.s("home"))));
    }
    let (unread, offline) = files::skill_status(db, &selected.ids, files::inaccessible_project)?;
    let projects = selected.scan(db, b, c, sync)?;
    selected.ids.retain(|id| !unread.contains(id));
    let loaded = live
        || (sync
            && !projects.is_empty()
            && provider::skills::configure_agent(agent, settings, &catalog::linked_folder(db, b)));
    if live {
        settings["linkedFolder"] = json!(catalog::linked_folder(db, b));
    }
    let fallback = section(&projects, Delivery::Index, agent, selected.worker, choices);
    let text = if loaded {
        section(&projects, Delivery::Loaded, agent, selected.worker, choices)
    } else {
        fallback.clone()
    };
    Ok(Launch {
        key: selected.key(choices),
        text,
        fallback,
        live,
        offline,
    })
}

impl Plan {
    pub(crate) fn skill_launch(&mut self, launch: Launch, delivered: bool, refused: bool) {
        let mut text = launch.text;
        if refused && !launch.fallback.is_empty() {
            text = launch.fallback;
            self.keys["skills"] = V::Null;
            self.keys["launchedSkills"] = V::Null;
        } else if delivered {
            self.keys["skills"] = json!(hash(&text));
            self.keys["launchedSkills"] = self.keys["skills"].clone();
        } else {
            self.keys["launchedSkills"] = V::Null;
        }
        self.cache.linked = State {
            projects: Some(launch.key),
            text,
            live: launch.live && !refused,
        };
    }

    pub(super) fn update_skills(&mut self, db: &Store, b: &V, c: &V, choices: &V) {
        let state = &mut self.cache.linked;
        if let Ok(selected) = Selection::read(db, b, c) {
            let key = selected.key(choices);
            if state.projects.as_ref() != Some(&key)
                && let Ok((unread, _)) =
                    files::skill_status(db, &selected.ids, files::inaccessible_project)
                && unread.is_empty()
            {
                let mut mode = Delivery::Index;
                let projects = if state.live {
                    match selected.scan(db, b, c, true) {
                        Ok(groups) => {
                            mode = Delivery::Names;
                            Ok(groups)
                        }
                        Err(_) => selected.scan(db, b, c, false),
                    }
                } else {
                    selected.scan(db, b, c, false)
                };
                if let Ok(groups) = projects {
                    state.text = section(&groups, mode, c.s("agent"), selected.worker, choices);
                    state.projects = Some(key);
                }
            }
        }
        if state.projects.is_none() {
            return;
        }
        let text = state.text.clone();
        let had = self.keys.yes("hadSkills")
            || self.previous.yes("hadSkills")
            || self.keys["skills"]
                .as_str()
                .is_some_and(|key| key != hash(""));
        if self.changed_key("skills", &text) {
            if !text.is_empty() {
                self.sections.push(format!(
                    "利用できるスキルを次の一覧に置き換える。解除済みのものは使用しない。\n\n{text}"
                ));
            } else if had {
                self.sections
                    .push("リンクしたスキルはすべて解除。前の一覧は使用しない。".into());
            }
        }
        self.keys["hadSkills"] = json!(had || !text.is_empty());
    }
}

#[cfg(test)]
pub(crate) fn linked_skills(db: &Store, b: &V, c: &V, choices: &V) -> Option<(String, String)> {
    let selected = Selection::read(db, b, c).ok()?;
    let groups = selected.scan(db, b, c, false).ok()?;
    Some((
        selected.key(choices),
        section(
            &groups,
            Delivery::Index,
            c.s("agent"),
            selected.worker,
            choices,
        ),
    ))
}
