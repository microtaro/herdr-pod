//! Only protocol-level completed edits count. A filename printed by a command,
//! a request for approval and a failed tool result are not evidence of a write.
use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Edits {
    pending: HashMap<String, HashSet<PathBuf>>,
    paths: HashSet<PathBuf>,
    pending_lines: HashMap<String, Vec<(PathBuf, Delta)>>,
    completed: HashMap<PathBuf, Delta>,
    dirty: bool,
}
#[derive(Default)]
struct Delta {
    added: HashSet<String>,
    removed: HashSet<String>,
    incomplete: bool,
    rewrite: bool,
}
fn facts(text: &str) -> HashSet<String> {
    memory::facts(text)
        .iter()
        .map(|row| hash(&memorylog::key(row.s("text"))))
        .collect()
}
impl Delta {
    fn lines(old: &str, new: &str) -> Self {
        let before = facts(old);
        let after = facts(new);
        Self {
            added: after.difference(&before).cloned().collect(),
            removed: before.difference(&after).cloned().collect(),
            ..Self::default()
        }
    }
    fn append(&mut self, next: Self) {
        self.incomplete |= next.incomplete;
        self.rewrite |= next.rewrite;
        for key in next.removed {
            self.added.remove(&key);
            self.removed.insert(key);
        }
        for key in next.added {
            self.removed.remove(&key);
            self.added.insert(key);
        }
        if self.added.len() + self.removed.len() > 4096 {
            self.incomplete = true;
            self.added.clear();
            self.removed.clear();
        }
    }
    fn patch(diff: &str) -> Self {
        let mut old = String::new();
        let mut new = String::new();
        let mut full = false;
        let mut context = false;
        for line in diff.lines() {
            if line.starts_with("@@ -1,") {
                full = true;
            }
            if line.starts_with(' ') {
                context = true;
            }
            if line.starts_with("+++ ") || line.starts_with("--- ") {
                continue;
            }
            if let Some(s) = line.strip_prefix('+') {
                new.push_str(s);
                new.push('\n');
            }
            if let Some(s) = line.strip_prefix('-') {
                old.push_str(s);
                old.push('\n');
            }
        }
        let mut delta = Self::lines(&old, &new);
        delta.rewrite = full && !context && !old.is_empty();
        delta
    }
}
fn path_key(path: &Path) -> PathBuf {
    let p = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    #[cfg(windows)]
    let p = PathBuf::from(p.to_string_lossy().to_lowercase());
    p
}
impl Edits {
    pub fn any(&self) -> bool {
        !self.paths.is_empty()
    }
    pub(crate) fn memory_notes(&self,home:&Path)->Vec<String> {
        let dir=home.join("memory");
        if dir.is_symlink() {return vec![];}
        let dir=path_key(&dir);
        let mut notes:Vec<_>=self.paths.iter()
            .filter(|path|path.parent()==Some(dir.as_path()))
            .filter_map(|path|path.file_name()?.to_str())
            .filter(|name|name.ends_with(".md") && !name.chars().any(char::is_control))
            .map(|name|memorylog::snapshot(name).to_owned()).collect();
        notes.sort_unstable();
        notes.truncate(64);
        notes
    }
    pub fn contains(&self, path: &Path) -> bool {
        self.paths.contains(&path_key(path))
    }
    fn start(&mut self, cwd: &Path, id: &str, path: &str) {
        if id.is_empty() || path.is_empty() || path.len() > 8192 {
            return;
        }
        let filename = Path::new(path);
        if filename
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case("md"))
        {
            return;
        }
        self.pending
            .entry(id.to_owned())
            .or_default()
            .insert(cwd.join(filename));
    }
    fn delta(&mut self, cwd: &Path, id: &str, path: &str, d: Delta) {
        if path.is_empty() || id.is_empty() || !path.to_ascii_lowercase().ends_with("memory.md") {
            return;
        }
        self.pending_lines
            .entry(id.to_owned())
            .or_default()
            .push((cwd.join(path), d));
    }
    pub fn proof(&self, path: &Path) -> V {
        let Some(d) = self.completed.get(&path_key(path)) else {
            return if self.contains(path) {
                json!({"incomplete":true})
            } else {
                json!({})
            };
        };
        json!({"added":d.added,"incomplete":d.incomplete,"rewrite":d.rewrite})
    }
    pub(super) fn publish(&mut self, sink: &mut impl Sink) -> Result<()> {
        if std::mem::take(&mut self.dirty) {
            sink.edited(self)?;
        }
        Ok(())
    }
    fn end(&mut self, id: &str, ok: bool) {
        let deltas = self.pending_lines.remove(id).unwrap_or_default();
        if let Some(rows) = self.pending.remove(id)
            && ok
        {
            self.paths.extend(rows.iter().map(|path| path_key(path)));
            for path in rows {
                if path
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("MEMORY.md"))
                {
                    self.dirty = true;
                    if !deltas.iter().any(|(p, _)| *p == path) {
                        self.completed
                            .entry(path_key(&path))
                            .or_default()
                            .incomplete = true;
                    }
                }
            }
            for (p, delta) in deltas {
                self.completed
                    .entry(path_key(&p))
                    .or_default()
                    .append(delta);
            }
        }
    }
    pub(crate) fn codex(&mut self, cwd: &Path, row: &V) {
        if row["type"] != "fileChange" || row["status"] != "completed" {
            return;
        }
        for file in row["changes"].as_array().into_iter().flatten() {
            self.start(cwd, "codex", file.s("path"));
            let mut delta = Delta::patch(file.s("diff"));
            let kind = &file["kind"];
            delta.incomplete |= !file["diff"].is_string()
                || file.yes("truncated")
                || row.yes("truncated")
                || matches!(kind.s("type"), "delete" | "rename")
                || kind["move_path"].is_string()
                || file["movePath"].is_string();
            self.delta(cwd, "codex", file.s("path"), delta);
            self.start(cwd, "codex", file["kind"].s("move_path"));
            self.start(cwd, "codex", file.s("movePath"));
        }
        self.end("codex", true);
    }
    fn input(&mut self, cwd: &Path, id: &str, name: &str, input: &V) {
        if matches!(
            name,
            "Write" | "Edit" | "MultiEdit" | "str_replace" | "write" | "edit"
        ) {
            let path = input["file_path"].as_str().unwrap_or(input.s("path"));
            self.start(cwd, id, path);
            if path.to_ascii_lowercase().ends_with("memory.md") {
                let mut delta = Delta::default();
                if matches!(name, "write" | "Write") {
                    delta = Delta::lines("", input.s("content"));
                    delta.rewrite = true;
                } else {
                    for edit in input["edits"]
                        .as_array()
                        .map(|v| v.as_slice())
                        .unwrap_or(std::slice::from_ref(input))
                    {
                        let old = edit["old_string"].as_str().unwrap_or(edit.s("oldText"));
                        if let Some(new) = edit["new_string"]
                            .as_str()
                            .or_else(|| edit["newText"].as_str())
                        {
                            delta.append(Delta::lines(old, new));
                        } else {
                            delta.incomplete = true;
                        }
                    }
                }
                self.delta(cwd, id, path, delta);
            }
        }
    }
    pub(super) fn claude(&mut self, cwd: &Path, v: &V) {
        if !v["parent_tool_use_id"].is_null() {
            return;
        }
        for part in v["message"]["content"].as_array().into_iter().flatten() {
            match (v.s("type"), part.s("type")) {
                ("assistant", "tool_use") => {
                    self.input(cwd, part.s("id"), part.s("name"), &part["input"])
                }
                ("user", "tool_result") => self.end(part.s("tool_use_id"), !part.yes("is_error")),
                _ => {}
            }
        }
    }
    pub(super) fn acp(&mut self, cwd: &Path, u: &V) {
        if !matches!(u.s("sessionUpdate"), "tool_call" | "tool_call_update") {
            return;
        }
        let id = u.s("toolCallId");
        if u["kind"] == "edit" {
            self.input(cwd, id, "edit", &u["rawInput"]);
            for loc in u["locations"].as_array().into_iter().flatten() {
                self.start(cwd, id, loc.s("path"))
            }
        }
        for part in u["content"].as_array().into_iter().flatten() {
            if part["type"] == "diff" {
                self.start(cwd, id, part.s("path"));
                let mut delta = Delta::lines(part.s("oldText"), part.s("newText"));
                delta.incomplete = part.yes("truncated") || !part["newText"].is_string();
                self.delta(cwd, id, part.s("path"), delta);
            }
        }
        if matches!(u.s("status"), "completed" | "failed" | "cancelled") {
            self.end(id, u["status"] == "completed")
        }
    }
    pub(super) fn pi(&mut self, cwd: &Path, v: &V) {
        match v.s("type") {
            "tool_execution_start" => {
                self.input(cwd, v.s("toolCallId"), v.s("toolName"), &v["args"])
            }
            "tool_execution_end" => self.end(v.s("toolCallId"), !v.yes("isError")),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completed_diffs() {
        let cwd = env::current_dir().unwrap();
        let path = cwd.join("MEMORY.md");
        let mut e = Edits::default();
        let change = |diff: &str, truncated: bool| json!({"type":"fileChange","status":"completed","changes":[{"path":"MEMORY.md","diff":diff,"truncated":truncated}]});
        e.codex(&cwd, &change("@@ -3,1 +3,2 @@\n A\n+- RED", false));
        assert_eq!(e.proof(&path)["added"], json!([hash("RED")]));
        e.codex(&cwd, &change("-- RED\n+- BLUE", false));
        assert_eq!(e.proof(&path)["added"], json!([hash("BLUE")]));
        e.codex(&cwd, &change("+- GREEN", true));
        assert!(e.proof(&path).yes("incomplete"));
        let mut e = Edits::default();
        e.claude(&cwd,&json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","id":"3","input":{"file_path":"MEMORY.md","old_string":"- A","new_string":"- B"}}]}}));
        assert_eq!(e.proof(&path), json!({}));
        e.claude(&cwd,&json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"3"}]}}));
        assert_eq!(e.proof(&path)["added"], json!([hash("B")]));
    }
    #[test]
    fn completed_targets() {
        let mut edits = Edits::default();
        let cwd = env::current_dir().unwrap();
        let file = cwd.join("MEMORY.md");
        let start = json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Write","id":"1","input":{"file_path":"MEMORY.md"}}]}});
        let end = |id: &str, failed: bool| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":failed}]}});
        edits.claude(&cwd, &start);
        edits.claude(&cwd, &end("wrong", false));
        edits.claude(&cwd, &end("1", true));
        edits.codex(
            &cwd,
            &json!({"type":"fileChange","status":"failed","changes":[{"path":"MEMORY.md"}]}),
        );
        edits.codex(&cwd,&json!({"type":"fileChange","status":"completed","changes":[{"path":"other/MEMORY.md"}]}));
        assert!(!edits.contains(&file));
        edits.claude(&cwd, &start);
        edits.claude(&cwd, &end("1", false));
        assert!(edits.contains(&file));
        let mut edits = Edits::default();
        edits.acp(&cwd,&json!({"sessionUpdate":"tool_call","kind":"edit","toolCallId":"1","locations":[{"path":"MEMORY.md"}]}));
        assert!(!edits.contains(&file));
        edits.acp(
            &cwd,
            &json!({"sessionUpdate":"tool_call_update","status":"completed","toolCallId":"1"}),
        );
        assert!(edits.contains(&file));
        let mut edits = Edits::default();
        edits.pi(&cwd,&json!({"type":"tool_execution_start","toolCallId":"2","toolName":"edit","args":{"path":"MEMORY.md"}}));
        edits.pi(
            &cwd,
            &json!({"type":"tool_execution_end","toolCallId":"2","isError":false}),
        );
        assert!(edits.contains(&file));
    }
}
