//! Local Orca BotPackageV1 import and export. Never copy an agent's entire home.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::BTreeMap;

pub mod content;
pub const MANIFEST: &str = "dev.orca.bot-sharing/bot.json";

pub fn prepare(db: &Store, p: &V, write: bool) -> Result<V> {
    let b = db.bot(p.s("bot"))?;
    let name = b.s("name");
    ensure!(
        name.encode_utf16().count() <= 64 && !name.contains(char::is_control),
        "ボットの名前を64文字以内にしてください"
    );
    let src = Path::new(b.s("home")).join("SOUL.md");
    ensure!(
        src.symlink_metadata()?.is_file() && src.metadata()?.len() <= 32000,
        "役割のファイルを確認してください"
    );
    let reviewed = p.yes("shared") || p["candidateId"].is_string();
    let mut role = fs::read_to_string(src)?;
    let agent = if b["agent"] == "agy" {
        "antigravity"
    } else {
        b.s("agent")
    };
    let inferred;
    let purpose = if reviewed && p["purpose"].is_null() {
        let first = homes::description(&role).unwrap_or_default();
        inferred = content::clean(&first)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        task_text::utf16_prefix(&inferred, 200).trim_end()
    } else {
        p.s("purpose")
    };
    let mut manifest = json!({
        "schemaVersion":1,"name":name,"purpose":purpose,"agentHint":agent,
        "avatar":{"mascot":b["face"],"color":b["color"]},
        "skills":[],"tools":[],"connectors":[],"schedules":[],"eventSuggestions":[],"memory":[]
    });
    ensure!(
        p.s("purpose").encode_utf16().count() <= 200,
        "目的を短くしてください"
    );
    if let Some(note) = p["setupNote"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        ensure!(note.chars().count() <= 2000, "使い方を短くしてください");
        manifest["setupNote"] = json!(note);
    }
    if !b.s("outfit").is_empty() {
        manifest["avatar"]["outfit"] = b["outfit"].clone();
    }
    let home = Path::new(b.s("home"));
    let mut choices = vec![];
    let mut contents = Parts::default();
    let selection = p["include"].as_array().cloned().unwrap_or_default();
    let outside = db.rows(
        "SELECT name,path FROM bot_skill_links WHERE bot=?",
        [b.s("id")],
    )?;
    let mut included = vec![];
    for (kind, folder) in [("skill", "skills"), ("memory", "memory")] {
        let root = home.join(folder);
        if root.is_symlink() || !root.is_dir() {
            continue;
        }
        for entry in fs::read_dir(root)? {
            let f = entry?;
            let part = f.file_name().to_string_lossy().to_string();
            let Some(part) = (if kind == "memory" {
                part.strip_suffix(".md")
            } else {
                Some(part.as_str())
            }) else {
                continue;
            };
            if !valid_part(part) {
                continue;
            }
            let rel = relative(kind, part);
            let path = home.join(&rel);
            if !path.is_file() {
                continue;
            }
            let real = path.resolved()?;
            let key = format!("{kind}/{part}");
            let mut choice = json!({"key":key,"name":part,"kind":kind});
            if real != path {
                if kind != "skill"
                    || !outside.iter().any(|row| {
                        row["name"] == part && Path::new(row.s("path")).join("SKILL.md") == real
                    })
                {
                    continue;
                }
                let opt = hash(&real.to_string_lossy());
                choice["optInFrom"] = json!(real.parent());
                choice["optInKey"] = json!(opt);
                if selection.contains(&json!(key)) {
                    ensure!(
                        p["outsideSkills"].as_array().is_some_and(|picks| picks
                            .iter()
                            .any(|v| v["name"] == part && v["key"] == opt)),
                        "スキルの参照先を確認してください"
                    );
                }
            }
            choices.push(choice);
            if !selection.contains(&json!(key)) {
                continue;
            }
            let (field, value) = if kind == "memory" {
                ("memory", json!({"topic":part}))
            } else {
                ("skills", json!({"name":part}))
            };
            manifest[field].as_array_mut().unwrap().push(value);
            if real == path {
                contents.add(home, kind, part)?;
            } else {
                let root = real.parent().context("スキルの参照先")?;
                let mut linked = Parts::default();
                linked.walk(root, root, 0)?;
                contents.total += linked.total;
                contents.nodes += linked.nodes;
                ensure!(
                    contents.total <= 16_000_000 && contents.nodes <= 512,
                    "ファイルが多すぎます"
                );
                for (name, file) in linked.files {
                    contents.files.insert(format!("skills/{part}/{name}"), file);
                }
            }
            included.push(key);
        }
    }
    for job in db.rows("SELECT s.* FROM schedules s JOIN chats c ON c.id=s.chat WHERE c.bot=? AND c.kind='home' AND s.kind='normal' AND s.item IS NULL ORDER BY s.id",[b.s("id")])?{
        let Some(rrule)=schedule_rule(&job)else{continue};
        let key=format!("job/{}",job.n("id"));
        choices.push(json!({"key":key,"name":job["title"],"kind":"job","automationId":job.n("id").to_string(),"rrule":rrule,"timezone":job["timezone"]}));
        if selection.contains(&json!(key)){
            ensure!(job.s("title").chars().count()<=200 && job.s("prompt").chars().count()<=20000,"予定の名前と依頼文を短くしてください");
            let mut value=json!({"name":job["title"],"id":format!("job-{}",job.n("id")),"prompt":job["prompt"],"rrule":rrule,"results":"chat"});
            if !job.s("timezone").is_empty(){value["timezone"]=job["timezone"].clone();}
            manifest["schedules"].as_array_mut().unwrap().push(value);
            included.push(key);
        }
    }
    let mut contents = contents.files;
    let mut changes = content::Changes::default();
    if reviewed {
        changes = content::select(&mut contents);
        role = content::clean(&role);
        manifest["purpose"] = json!(
            content::clean(manifest.s("purpose"))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        );
        if manifest["setupNote"].is_string() {
            manifest["setupNote"] = json!(content::clean(manifest.s("setupNote")));
        }
        manifest["skills"]
            .as_array_mut()
            .unwrap()
            .retain(|s| changes.descriptions.contains_key(s.s("name")));
        manifest["memory"]
            .as_array_mut()
            .unwrap()
            .retain(|e| contents.contains_key(&format!("memory/{}.md", e.s("topic"))));
        for j in manifest["schedules"].as_array_mut().unwrap() {
            for k in ["name", "prompt"] {
                j[k] = json!(content::clean(j.s(k)));
            }
        }
    }
    ensure!(
        included.len() == selection.len()
            && manifest["skills"].as_array().unwrap().len() <= 64
            && manifest["memory"].as_array().unwrap().len() <= 64
            && manifest["schedules"].as_array().unwrap().len() <= 32
            && manifest.to_string().len() <= 250000,
        "含める記録の内容または件数を確認してください"
    );
    for key in ["skills", "memory"] {
        manifest[key]
            .as_array_mut()
            .unwrap()
            .sort_by_key(|x| x.to_string());
    }
    choices.sort_by_key(|x| x.s("key").to_owned());
    let mut image = None;
    if !b.s("portrait").is_empty() && p["home"].is_string() {
        let data = files::verify(&files::portraits(p)?.join(b.s("portrait")))?;
        if avatar(&data) {
            image = if reviewed {
                content::png(&data)
            } else {
                Some(data)
            };
            if image.is_some() {
                manifest["avatar"] = json!({"image":"avatar.png"});
            } else {
                changes.removed.push("the picture".into());
            }
        }
    }
    if image.is_none() && b.s("face").is_empty() {
        manifest.as_object_mut().unwrap().remove("avatar");
    }
    let fingerprint = hash(&json!([b["id"], manifest, role, contents, b["portrait"]]).to_string());
    if !write {
        let candidate = format!(
            "{fingerprint}.{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(&selection)?)
        );
        return Ok(
            json!({"manifest":manifest,"role":role,"candidateId":candidate,"check":fingerprint,"choices":choices,"include":selection,"contents":contents,"notIncluded":changes.removed,"rewritten":changes.rewritten,"descriptions":changes.descriptions}),
        );
    }
    ensure!(
        p["check"] == fingerprint,
        "内容が変わりました。プレビューし直してください"
    );
    let reviewed_index = if let Some(candidate) = p["candidateId"].as_str() {
        let stored = sharing::candidate(db, b.s("id"), candidate)?;
        ensure!(
            stored["check"] == fingerprint && stored["include"].as_array() == Some(&selection),
            "表示中の内容をもう一度確認してください"
        );
        Some(stored["candidate"].clone())
    } else {
        None
    };
    let exports = db.root.join("exports");
    ensure!(!exports.is_symlink(), "書き出し先がリンクです");
    fs::create_dir_all(&exports)?;
    let share = uid();
    let dir = exports.join(&share);
    fs::create_dir(&dir)?;
    fs::create_dir(dir.join("dev.orca.bot-sharing"))?;
    atomic(&dir.join("SOUL.md"), &role)?;
    write_parts(&dir, &json!(contents))?;
    atomic(
        &dir.join(MANIFEST),
        &serde_json::to_string_pretty(&manifest)?,
    )?;
    if let Some(data) = image {
        fs::write(dir.join("avatar.png"), data)?;
    }
    db.exec("INSERT OR REPLACE INTO package_picks VALUES(?,?)",params![b["id"],json!({"include":selection,"setupNote":manifest["setupNote"],"purpose":manifest["purpose"],"outsideSkills":p["outsideSkills"]})])?;
    match archive::reviewed(&dir, &manifest, &json!(contents), reviewed_index.as_ref()) {
        Ok((path, _)) => Ok(json!({"folder":dir,"archive":path,"shareId":share})),
        Err(e) => Ok(json!({"folder":dir,"archiveWarning":e.to_string(),"shareId":share})),
    }
}

/// Preview only a named part of a local draft. Resolve the name against
/// the export choices so a caller cannot ask for an arbitrary path.
pub fn view(db: &Store, p: &V) -> Result<V> {
    let part = p.field("part", 240)?;
    if let Some(expected) = p["check"].as_str() {
        ensure!(
            prepare(db, p, false)?["check"] == expected,
            "内容が変わりました。プレビューし直してください"
        );
        ensure!(
            part == "role"
                || p["include"]
                    .as_array()
                    .is_some_and(|a| a.contains(&p["part"])),
            "書き出しに含まれない項目です"
        );
    }
    let include = if part == "role" {
        json!([])
    } else {
        json!([part])
    };
    let draft = prepare(db, &json!({"bot":p["bot"],"include":include}), false)?;
    let files = if part == "role" {
        json!({"SOUL.md":draft["role"]})
    } else if part.starts_with("job/") {
        json!({"schedule.json":draft["manifest"]["schedules"][0].to_string()})
    } else {
        draft["contents"].clone()
    };
    Ok(json!({"files":files}))
}

fn db_date(folder: &Path) -> Result<i64> {
    Ok(fs::metadata(folder)?
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as i64)
}
pub fn source(folder: &Path, shared: bool) -> Result<V> {
    let mut data = preview(folder)?;
    if shared {
        content::review(&mut data)?;
        if data.yes("package") {
            sharing::recipient(db_date(folder)?, &mut data)?;
        }
    }
    Ok(data)
}
pub fn preview(folder: &Path) -> Result<V> {
    if folder.is_file() {
        return archive::read(folder);
    }
    let path = folder.join(MANIFEST);
    if !path.try_exists()? {
        return notes(folder, true);
    }
    ensure!(
        folder.is_absolute()
            && folder.resolved()? == folder
            && !folder.join("dev.orca.bot-sharing").is_symlink()
            && path.symlink_metadata()?.is_file()
            && path.metadata()?.len() <= 262144,
        "パッケージの場所と形式を確認してください"
    );
    let m: V = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(m["schemaVersion"] == 1, "対応していない形式です");
    let name = m.field("name", 150)?;
    ensure!(!name.contains(char::is_control), "名前を確認してください");
    let path = folder.join("SOUL.md");
    ensure!(
        path.symlink_metadata()?.is_file() && path.metadata()?.len() <= 32000,
        "役割のファイルを確認してください"
    );
    let role = fs::read_to_string(path)?;
    let face = m["avatar"].s("mascot");
    let mut contents = Parts::default();
    for (kind, key, field) in [("skill", "skills", "name"), ("memory", "memory", "topic")] {
        if let Some(entries) = m[key].as_array() {
            ensure!(entries.len() <= 64, "項目数を確認してください");
            for e in entries {
                let part = e.s(field);
                ensure!(valid_part(part), "取り込むファイル名を確認してください");
                contents.add(folder, kind, part)?;
            }
        }
    }
    let contents = contents.files;
    let mut jobs = vec![];
    if let Some(schedules) = m["schedules"].as_array() {
        ensure!(schedules.len() <= 32, "取り込む予定が多すぎます");
        for job in schedules {
            let arg = json!({"title":job.field("name",400)?,"prompt":job.field("prompt",32000)?,"days":"rrule","at":job.field("rrule",512)?,"timezone":job.s("timezone")});
            schedule::validate_schedule(&arg)?;
            jobs.push(arg);
        }
    }
    let mut out = json!({"manifest":m,"name":name,"role":role,"package":true,"contents":contents,"jobs":jobs,"setupNote":m["setupNote"],"agentHint":m["agentHint"]});
    if m["avatar"]["image"] == "avatar.png" {
        let path = folder.join("avatar.png");
        ensure!(
            path.symlink_metadata()?.is_file() && path.metadata()?.len() <= 2 * 1024 * 1024,
            "画像を確認してください"
        );
        let data = fs::read(path)?;
        ensure!(avatar(&data), "正方形の PNG が必要です");
        out["avatarPng"] = json!(STANDARD.encode(data));
    }
    if !face.is_empty()
        && face.bytes().all(|c| c.is_ascii_alphanumeric())
        && assets(false).join(format!("faces/{face}.webp")).is_file()
    {
        out["face"] = json!(face);
    }
    let color = m["avatar"].s("color");
    if color.len() == 7
        && color.starts_with('#')
        && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        out["color"] = json!(color);
    }
    let outfit = m["avatar"].s("outfit");
    if !outfit.is_empty()
        && outfit
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        && assets(false)
            .join(format!("outfits/{outfit}.webp"))
            .is_file()
    {
        out["outfit"] = json!(outfit);
    }
    Ok(out)
}

pub fn avatar(data: &[u8]) -> bool {
    data.len() <= 2 * 1024 * 1024
        && data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        && data.len() >= 33
        && data[16..20] == data[20..24]
        && (1..=2000).contains(&u32::from_be_bytes(data[16..20].try_into().unwrap()))
}
pub fn valid_part(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 64
        && part
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && !part.starts_with('-')
        && !part.ends_with('-')
        && !part.contains("--")
}
fn relative(kind: &str, name: &str) -> String {
    if kind == "memory" {
        format!("memory/{name}.md")
    } else {
        format!("skills/{name}/SKILL.md")
    }
}
fn read_part(path: &Path) -> Result<String> {
    ensure!(
        path.symlink_metadata()?.is_file() && path.metadata()?.len() <= 64000,
        "ファイルが大きすぎます"
    );
    Ok(fs::read_to_string(path)?)
}
// Read only the explicitly selected skill tree. No project links, dotfiles,
// hard links or special devices. Include mode and raw bytes in the review hash.
#[derive(Default)]
struct Parts {
    files: BTreeMap<String, V>,
    total: usize,
    nodes: usize,
}
impl Parts {
    fn add(&mut self, base: &Path, kind: &str, part: &str) -> Result<()> {
        let rel = relative(kind, part);
        let path = base.join(&rel);
        ensure!(
            path.resolved()? == path && path.is_file() && !self.files.contains_key(&rel),
            "同じ名前やリンクは使用できません"
        );
        if kind == "memory" {
            self.files.insert(rel, json!(read_part(&path)?));
        } else {
            self.walk(base, path.parent().unwrap(), 0)?;
            ensure!(
                self.files
                    .get(&rel)
                    .is_some_and(|v| v.is_string() || v["text"].is_string()),
                "SKILL.md はテキストで保存してください"
            );
        }
        Ok(())
    }
    fn walk(&mut self, base: &Path, dir: &Path, depth: usize) -> Result<()> {
        ensure!(
            depth < 16 && dir.resolved()? == dir && !dir.is_symlink(),
            "スキルの階層またはリンクを確認してください"
        );
        for row in fs::read_dir(dir)? {
            let file = row?;
            let path = file.path();
            let name = file
                .file_name()
                .into_string()
                .map_err(|_| anyhow!("ファイル名を UTF-8 にしてください"))?;
            ensure!(
                !name.starts_with('.')
                    && !name.contains(['\\', ':'])
                    && !name.contains(char::is_control),
                "隠しファイルや特殊な名前を含められません　{name}"
            );
            self.nodes += 1;
            ensure!(self.nodes <= 512, "付属ファイルが多すぎます");
            let meta = path.symlink_metadata()?;
            if meta.is_dir() {
                self.walk(base, &path, depth + 1)?;
                continue;
            }
            ensure!(
                meta.is_file() && meta.len() <= 2_000_000,
                "通常ファイルのみ、1件2 MB以内です　{name}"
            );
            let mut data = Vec::new();
            std::io::Read::read_to_end(
                &mut std::io::Read::take(platform::read_regular(&path, true)?, 2_000_001),
                &mut data,
            )?;
            self.total += data.len();
            ensure!(
                data.len() <= 2_000_000 && self.total <= 16_000_000,
                "スキル全体を16 MB以内にしてください"
            );
            let rel = path
                .strip_prefix(base)?
                .to_str()
                .context("ファイル名")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            let executable = platform::executable_file(&path, &meta);
            let v = match std::str::from_utf8(&data) {
                Ok(s) if !s.contains('\0') => {
                    if executable {
                        json!({"text":s,"executable":true})
                    } else {
                        json!(s)
                    }
                }
                _ => {
                    json!({"binary":STANDARD.encode(&data),"bytes":data.len(),"executable":executable})
                }
            };
            ensure!(self.files.insert(rel, v).is_none(), "ファイルの重複");
        }
        Ok(())
    }
}
pub fn write_parts(dir: &Path, contents: &V) -> Result<()> {
    for (rel, value) in contents
        .as_object()
        .context("パッケージを確認してください")?
    {
        let dst = dir.join(rel);
        let folder = dst.parent().context("保存場所が不正です")?;
        ensure!(
            folder.starts_with(dir) && !dst.try_exists()? && !dst.is_symlink(),
            "同じ名前の項目があります"
        );
        fs::create_dir_all(folder)?;
        ensure!(folder.resolved()? == folder, "リンクには保存できません");
        let mut f = platform::private_file(&dst, value.yes("executable"))?;
        if let Some(binary) = value["binary"].as_str() {
            f.write_all(&STANDARD.decode(binary)?)?;
        } else {
            f.write_all(
                value
                    .as_str()
                    .or(value["text"].as_str())
                    .context("ファイルの内容が不正です")?
                    .as_bytes(),
            )?;
        }
    }
    Ok(())
}
pub(super) fn write_setup(home: &Path, setup: &V) -> Result<()> {
    let dir = home.join("import");
    if !dir.try_exists()? {
        fs::create_dir(&dir)?;
    }
    let path = dir.join("shared-setup.json");
    ensure!(
        setup.is_object()
            && !dir.is_symlink()
            && dir.resolved()? == dir
            && !path.is_symlink()
            && !path.try_exists()?,
        "初期設定の保存先を確認してください"
    );
    atomic(
        &path,
        &format!("{}\n", serde_json::to_string_pretty(setup)?),
    )
}

fn shared_setup(preview: &V) -> V {
    let manifest = &preview["manifest"];
    let schedules = preview["jobs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|j| j.s("title"))
        .collect::<Vec<_>>();
    let connectors = manifest["connectors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(V::as_str)
        .collect::<Vec<_>>();
    let events = manifest["eventSuggestions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| {
            ["name", "source", "event"]
                .iter()
                .all(|k| !e.s(k).is_empty())
        })
        .map(|e| json!({"name":e["name"],"source":e["source"],"event":e["event"]}))
        .collect::<Vec<_>>();
    let mut setup = json!({"sharedBy":null,"connectors":connectors,"toolsToSignIn":[],"schedulesOff":schedules,"eventsSuggested":events});
    if !preview.s("setupNote").is_empty() {
        setup["sharerNote"] = preview["setupNote"].clone();
    }
    setup
}

pub fn unpack(db: &Store, info: &V, preview: &V) -> Result<()> {
    let b = db.bot(info.s("bot"))?;
    let home = Path::new(b.s("home"));
    write_parts(home, &preview["contents"])?;
    write_setup(home, &shared_setup(preview))?;
    for mut job in preview["jobs"].as_array().cloned().unwrap_or_default() {
        job["chat"] = info["chat"].clone();
        schedule::save(db, &job)?;
    }
    Ok(())
}
fn schedule_rule(j: &V) -> Option<String> {
    if j["days"] == "rrule" {
        return Some(j.s("at").trim_start_matches("RRULE:").to_owned());
    }
    let (h, m) = j.s("at").split_once(':')?;
    let h = h.parse::<u8>().ok()?;
    let m = m.parse::<u8>().ok()?;
    let freq = match j.s("days") {
        "daily" => "DAILY",
        "hourly" => return Some(format!("FREQ=HOURLY;BYMINUTE={m}")),
        "weekly" => "WEEKLY;BYDAY=MO",
        "weekdays" => "WEEKLY;BYDAY=MO,TU,WE,TH,FR",
        _ => return None,
    };
    Some(format!("FREQ={freq};BYHOUR={h};BYMINUTE={m}"))
}

pub fn review(db: &Store, p: &V, preview: &mut V) -> Result<()> {
    let digest = hash(&preview.to_string());
    if let Some(version) = p["versionId"].as_str() {
        ensure!(version == digest, "指定した版とは異なる内容です");
    }
    let id = Uuid::new_v4().to_string();
    if preview.yes("package") {
        db.exec(
            "INSERT INTO package_reviews VALUES(?,?,?,?)",
            params![id, p["folder"], digest, now()],
        )?;
        preview["reviewId"] = json!(id);
        preview["versionId"] = json!(digest);
        // A local directory can include executable and binary assets. Only
        // documents belong in the recipient's review of the shared package.
        let mut documents = preview.clone();
        if !p.yes("shared") {
            content::review(&mut documents)?;
        }
        preview["review"] = sharing::review(db, p, &documents, db_date(Path::new(p.s("folder")))?)?;
    }
    preview["importHash"] = json!(digest);
    Ok(())
}
pub fn from_share(db: &Store, p: &mut V) -> Result<()> {
    let share = &p["fromShare"];
    let row = db.one(
        "SELECT * FROM package_reviews WHERE id=?",
        [share.field("reviewId", 64)?],
    )?;
    let preview = source(Path::new(row.s("path")), true)?;
    ensure!(
        preview.yes("package") && hash(&preview.to_string()) == row["digest"],
        "確認後に内容が変わりました"
    );
    ensure!(
        share["toolIds"].as_array().is_none_or(Vec::is_empty),
        "パッケージのツールを確認してください"
    );
    for k in ["role", "memory", "face", "color", "outfit"] {
        if p[k].is_null() && !preview[k].is_null() {
            p[k] = preview[k].clone();
        }
    }
    p["shared"] = json!(true);
    p["importFolder"] = row["path"].clone();
    p["importHash"] = row["digest"].clone();
    p["includeParts"] = json!(true);
    Ok(())
}
