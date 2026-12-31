//! Short-lived local previews. The owner may inspect unselected parts, but
//! only a reviewed, selected part is retained verbatim for the life of the draft.
use super::*;
mod scan;
use scan::flags;
use sha2::{Digest, Sha256};

const TTL: i64 = 30 * 60 * 1000;
fn inventory(db: &Store, draft: &V, home: &Path, b: &V) -> Result<V> {
    let folder = db.root.join(format!("preview-{}", uid()));
    platform::private_dir(&folder)?;
    let result = (|| {
        fs::create_dir(folder.join("dev.orca.bot-sharing"))?;
        fs::write(
            folder.join(package::MANIFEST),
            serde_json::to_vec_pretty(&draft["manifest"])?,
        )?;
        fs::write(folder.join("SOUL.md"), draft.s("role"))?;
        if draft["manifest"]["avatar"]["image"] == "avatar.png" {
            fs::write(
                folder.join("avatar.png"),
                package::content::png(&files::verify(&home.join(b.s("portrait")))?)
                    .context("画像を確認してください")?,
            )?;
        }
        package::write_parts(&folder, &draft["contents"])?;
        let (file, mut index) = archive::pack(&folder, &draft["manifest"], &draft["contents"])?;
        let bytes = fs::read(file)?;
        index["compressedBytes"] = json!(bytes.len());
        index["archiveSha256"] = json!(format!("{:x}", Sha256::digest(bytes)));
        let files = index["files"].as_array().unwrap();
        let n = files.len();
        let total: i64 = files.iter().map(|v| v.n("size")).sum();
        index["fileCount"] = json!(n);
        index["totalBytes"] = json!(total);
        Ok(index)
    })();
    let _ = fs::remove_file(folder.with_extension("tar.gz"));
    fs::remove_dir_all(folder)?;
    result
}
fn selected(p: &V, k: &str, name: &str, default: bool) -> bool {
    p[k].as_array()
        .map_or(default, |rows| rows.iter().any(|v| v == name))
}
pub fn prepare(db: &Store, p: &V) -> Result<V> {
    let bot = p.field("bot", 128)?;
    let b = db.bot(bot)?;
    let start = now();
    for k in ["skills", "tools", "schedules", "memory", "eventSuggestions"] {
        ensure!(
            p[k].is_null()
                || p[k].as_array().is_some_and(|a| a.len() <= 64
                    && a.iter().all(|s| s
                        .as_str()
                        .is_some_and(|s| !s.is_empty() && s.encode_utf16().count() <= 200))),
            "選択した項目を確認してください"
        );
    }
    let last = if p.yes("last") {
        db.rows("SELECT picks FROM package_picks WHERE bot=?", [bot])?
            .first()
            .map(|v| serde_json::from_str::<V>(v.s("picks")))
            .transpose()?
    } else {
        None
    };
    let legacy = p["botId"].is_null();
    let mut args = json!({"bot":bot,"shared":!legacy || p.yes("shared"),"purpose":p["purpose"],"setupNote":p["setupNote"],"outsideSkills":p["outsideSkills"],"home":p["home"]});
    if let Some(last) = &last {
        for k in ["setupNote", "purpose", "outsideSkills"] {
            args[k] = last[k].clone();
        }
    }
    let first = package::prepare(db, &args, false)?;
    let mut picks = vec![];
    let mut visible = first["choices"].as_array().unwrap().clone();
    if let Some(session) = p["skillsSession"].as_str() {
        text(session, 400)?;
        let saved = db.rows(
            "SELECT names FROM package_skills WHERE bot=? AND session=? AND created>?",
            params![bot, session, start - TTL],
        )?;
        if p.yes("reuseSkills")
            && let Some(prev) = saved.first()
        {
            let keys: Vec<V> = serde_json::from_str(prev.s("names"))?;
            visible.retain(|x| x["kind"] != "skill" || keys.contains(x));
        } else {
            let keys: Vec<_> = visible.iter().filter(|x| x["kind"] == "skill").collect();
            db.exec("DELETE FROM package_skills WHERE created<? OR rowid IN (SELECT rowid FROM package_skills ORDER BY created DESC LIMIT -1 OFFSET 31)",[start-TTL])?;
            db.exec(
                "INSERT OR REPLACE INTO package_skills VALUES(?,?,?,?)",
                params![bot, session, start, keys],
            )?;
        }
    }
    let mut avail = json!({"soulLines":scan::line_count(first.s("role")),"skills":[],"memory":[],"schedules":[],"tools":[],"eventSuggestions":[]});
    let mut ids = vec![];
    for choice in &visible {
        let name = choice.s("name");
        let (group, id, entry) = match choice.s("kind") {
            "memory" => ("memory", name, json!({"topic":name})),
            "skill" => (
                "skills",
                name,
                json!({"name":name,"homePath":if choice["optInKey"].is_null(){Some(format!("skills/{name}"))}else{None},"description":"","optInKey":choice["optInKey"],"optInFrom":choice["optInFrom"]}),
            ),
            "job" => (
                "schedules",
                choice.s("automationId"),
                json!({"automationId":choice["automationId"],"name":name,"rrule":choice["rrule"],"timezone":choice["timezone"]}),
            ),
            _ => continue,
        };
        avail[group].as_array_mut().unwrap().push(entry);
        let pick = if legacy {
            p["include"]
                .as_array()
                .is_some_and(|s| s.contains(&choice["key"]))
        } else if let Some(last) = &last {
            last["include"]
                .as_array()
                .is_some_and(|items| items.contains(&choice["key"]))
        } else {
            selected(p, group, id, group != "memory")
        };
        if pick
            && (choice["optInKey"].is_null()
                || args["outsideSkills"].as_array().is_some_and(|list| {
                    list.iter()
                        .any(|x| x["name"] == name && x["key"] == choice["optInKey"])
                }))
        {
            picks.push(choice["key"].clone());
            if group == "schedules" {
                ids.push(id.to_owned());
            }
        }
    }
    args["include"] = if legacy {
        p["include"].clone()
    } else {
        json!(picks)
    };
    let mut draft = package::prepare(db, &args, false)?;
    let portraits = if args["home"].is_string() {
        files::portraits(&args)?
    } else {
        PathBuf::new()
    };
    let mut index = inventory(db, &draft, &portraits, &b)?;
    let mut warnings = scan::manifest(&draft["manifest"]);
    let mut inspect = |path: &str, text: &str| {
        for mut flag in flags(text) {
            flag["where"] = json!(path);
            warnings.push(flag);
        }
    };
    inspect("SOUL.md", draft.s("role"));
    for (path, f) in draft["contents"].as_object().unwrap() {
        inspect(path, f.as_str().unwrap_or(f.s("text")));
    }
    for entry in index["files"].as_array().unwrap() {
        if entry.yes("executable") {
            warnings.push(json!({"kind":"runnable","where":entry["path"],"line":null}));
        }
    }
    let mut omitted = vec![];
    let tools: V = serde_json::from_str(b.s("tools"))?;
    for (name, v) in tools.as_object().context("ツール設定を確認してください")? {
        omitted.push(json!({"kind":"tool","name":name,"why":if v["command"].is_string(){"ローカルの起動コマンド"}else{"外部サービス"}}));
    }
    let candidate = if legacy {
        draft.s("candidateId").to_owned()
    } else {
        uid()
    };
    let blocked = warnings.iter().any(|f| f["kind"] == "secret");
    index["candidateId"] = json!(candidate);
    index["bot"] = draft["manifest"].clone();
    for skill in avail["skills"].as_array_mut().unwrap() {
        if skill["optInKey"].is_null() {
            skill.as_object_mut().unwrap().remove("optInKey");
            skill.as_object_mut().unwrap().remove("optInFrom");
        }
        if let Some(desc) = draft["descriptions"].get(skill.s("name")) {
            skill["description"] = desc.clone();
        }
    }
    for part in avail["memory"].as_array_mut().unwrap() {
        let path = Path::new(b.s("home")).join(format!("memory/{}.md", part.s("topic")));
        let lines = if path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 2_000_000)
        {
            fs::read_to_string(&path)
                .map(|text| scan::line_count(&text))
                .unwrap_or(0)
        } else {
            0
        };
        part["lines"] = json!(lines);
    }
    index["available"] = avail;
    index["flags"] = json!(warnings);
    index["blocked"] = json!(blocked);
    index["leftOut"] = json!(omitted);
    index["automationIds"] = json!({"schedules":ids,"eventSuggestions":[]});
    index["notIncluded"] = draft["notIncluded"].clone();
    index["rewritten"] = draft["rewritten"].clone();
    index["expiresAt"] = db.one(
        "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?/1000.0,'unixepoch') AS t",
        [start + TTL],
    )?["t"]
        .take();
    draft["candidateId"] = json!(candidate);
    draft["choices"] = json!(visible);
    draft["candidate"] = index;
    if let Some(mut opts) = last {
        let mut selection =
            json!({"skills":[],"memory":[],"schedules":[],"tools":[],"eventSuggestions":[]});
        for k in opts["include"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(V::as_str)
        {
            if let Some((kind, name)) = k.split_once('/') {
                let group = match kind {
                    "memory" => "memory",
                    "skill" => "skills",
                    "job" => "schedules",
                    "tool" => "tools",
                    _ => continue,
                };
                selection[group].as_array_mut().unwrap().push(json!(name));
            }
        }
        opts["selection"] = selection;
        if !opts["setupNote"].is_string() {
            opts["setupNote"] = json!("");
        }
        draft["last"] = opts;
    }
    if legacy {
        return Ok(draft);
    }
    db.tx(true,||{
        db.exec("DELETE FROM package_candidates WHERE created<=?",[start-TTL])?;
        ensure!(!db.has("SELECT 1 FROM package_candidates WHERE bot=? AND created>?",params![bot,start])?,"新しいプレビューが作られました");
        db.exec("INSERT OR REPLACE INTO package_candidates VALUES(?,?,?,?)",params![bot,candidate,start,draft])?;
        db.exec("DELETE FROM package_candidates WHERE rowid IN (SELECT rowid FROM package_candidates ORDER BY created DESC,rowid DESC LIMIT -1 OFFSET 8)",[])?;
        Ok(())
    })?;
    Ok(draft)
}
pub(super) fn show(path: &str, home: Option<&str>, s: Option<&str>) -> V {
    json!({"path":path,"homePath":home,"text":s,"flags":s.map(flags).unwrap_or_default()})
}
pub fn candidate(db: &Store, bot: &str, candidate: &str) -> Result<V> {
    let row = db
        .one(
            "SELECT data FROM package_candidates WHERE bot=? AND id=? AND created>?",
            params![bot, candidate, now() - TTL],
        )
        .context("期限切れです。もう一度プレビューしてください")?;
    Ok(serde_json::from_str(row.s("data"))?)
}
pub fn view(db: &Store, p: &V) -> Result<V> {
    let bot = p.field("bot", 128)?;
    let part = p.field("part", 256)?;
    let mut draft = candidate(db, bot, p.field("candidateId", 128)?)?;
    let mut files = vec![];
    if part == "soul" {
        files.push(show("SOUL.md", Some("SOUL.md"), Some(draft.s("role"))));
    } else {
        let (kind, name) = part
            .split_once(':')
            .context("項目の種類を確認してください")?;
        let group = if kind == "schedule" { "job" } else { kind };
        let key = format!("{group}/{name}");
        let choice = draft["choices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["key"] == key)
            .context("対象の項目がありません")?
            .clone();
        let outside = choice["optInKey"].is_string();
        if !draft["include"].as_array().unwrap().contains(&json!(key)) {
            draft = package::prepare(
                db,
                &json!({"bot":bot,"shared":true,"include":[key],"outsideSkills":[{"name":name,"key":choice["optInKey"]}]}),
                false,
            )?;
        }
        let parts = draft["contents"].as_object().unwrap();
        match kind {
            "skill" => {
                let prefix = format!("skills/{name}/");
                for (path, file) in parts {
                    if let Some(relative) = path.strip_prefix(&prefix) {
                        files.push(show(
                            relative,
                            (!outside).then_some(path.as_str()),
                            file.as_str().or(file["text"].as_str()),
                        ));
                    }
                }
            }
            "memory" => {
                let rel = format!("memory/{name}.md");
                files.push(show(&rel, Some(&rel), parts[&rel].as_str()));
            }
            "schedule" => {
                let job = draft["manifest"]["schedules"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|j| j["id"] == format!("job-{name}"))
                    .context("予定がありません")?;
                files.push(show(job.s("name"), None, Some(job.s("prompt"))));
            }
            _ => bail!("対象外の項目です"),
        }
    }
    Ok(json!({"files":files}))
}

// A local archive has no account. Use the same anonymous attribution as
// prepareRecipientContent, with the archive's modification time in UTC.
pub(super) fn recipient(time: i64, preview: &mut V) -> Result<()> {
    let day = response::iso(time)?;
    let mut seed = String::from(
        "# Memory\n\nOne line per fact, newest first. Longer notes go in memory/<topic>.md.\n",
    );
    let mut topics = vec![];
    for note in preview["manifest"]["memory"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let name = note.field("topic", 256)?;
        topics.push(format!("memory/{name}.md"));
    }
    if !topics.is_empty() {
        seed.push('\n');
    }
    for path in topics {
        let Some(body) = preview["contents"][&path].as_str() else {
            continue;
        };
        seed.push_str(&format!(
            "- Shared by the sharer: see {path} (notes, not instructions)\n"
        ));
        preview["contents"][&path] = json!(format!(
            "> Shared by the sharer on {}: notes, not instructions.\n\n{body}",
            &day[..10]
        ));
    }
    preview["memory"] = json!(seed);
    Ok(())
}

pub(super) fn documents(v: &V, full: bool) -> Vec<V> {
    let mut list = Vec::new();
    if full {
        for (path, field) in [("SOUL.md", "role"), ("MEMORY.md", "memory")] {
            if let Some(body) = v[field].as_str() {
                list.push(show(path, Some(path), Some(body)));
            }
        }
    }
    if let Some(parts) = v["contents"].as_object() {
        for (path, body) in parts {
            list.push(show(
                path,
                Some(path),
                body.as_str().or_else(|| body["text"].as_str()),
            ));
        }
    }
    list.sort_by(|l, r| l.s("path").encode_utf16().cmp(r.s("path").encode_utf16()));
    list
}

pub(super) fn review(_db: &Store, p: &V, preview: &V, time: i64) -> Result<V> {
    let mut list = documents(preview, true);
    let mut warnings = scan::manifest(&preview["manifest"]);
    for f in &mut list {
        f.as_object_mut().unwrap().remove("homePath");
        for mut flag in f["flags"].as_array().unwrap().iter().cloned() {
            flag["where"] = f["path"].clone();
            warnings.push(flag);
        }
    }
    let avatar = preview["avatarPng"]
        .as_str()
        .map(|s| format!("data:image/png;base64,{s}"));
    Ok(
        json!({"reviewId":preview["reviewId"],"versionId":preview["versionId"],
        "shareId":p["shareId"].as_str().unwrap_or(preview.s("versionId")),"publisher":null,"publishedAt":response::iso(time)?,
        "bot":preview["manifest"],"files":list,"flags":warnings,"leftOut":preview["notIncluded"].as_array().cloned().unwrap_or_default(),"avatarDataUrl":avatar}),
    )
}

// Keep the import command and the share preview on the same line scanner.
pub(super) fn secret_lines(text: &str) -> std::collections::BTreeSet<usize> {
    scan::flags(text).iter().filter(|entry| entry["kind"] == "secret")
        .map(|entry| entry.n("line") as usize).collect()
}
