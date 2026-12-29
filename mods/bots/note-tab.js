import { run, shared, setShared } from "herdr";
import { row, col, button, clip, small, field, theme, icon } from "./ui.js";
import { replaceNote } from "./setting-changes.js";

const names = { role: "SOUL.md", memory: "MEMORY.md" };
const signal = (v, bot, key) => v.key("note." + bot + "." + key);
export const noteChanged = (v, id, key, hash) => setShared(signal(v, id, key), hash);

export function noteButton(v, key) {
  const file = names[key];
  return button("open-" + key, icon("open", 13), () => {
    if (v.inputs[key].value() !== v.savedNotes[key]) {
      v.error = "先に編集内容を保存してください。";
      return;
    }
    try {
      run("tab.new", {
        name: file,
        mod: "bots",
        props: {
          host: v.host.key,
          binding: v.host,
          document: { bot: v.profile.id, key },
        },
      });
    } catch (e) {
      v.error = String(e);
    }
  })
    .tooltip(file + " を別のタブで開く")
    .accessibility_label(file + " をファイルとして開く");
}

// Only hashes cross between views. Never replace a dirty buffer with text
// from another tab. The runtime verifies the hash again on every write.
export function watchNotes(v, cx) {
  const p = v.profile;
  if (!p || v.mode !== "edit") return;
  for (const key of ["role", "memory"]) {
    const version = shared(signal(v, p.id, key));
    const first = !(key in v.noteVersions);
    if (!first && v.noteVersions[key] === version) continue;
    v.noteVersions[key] = version;
    if (first || !version || p[key + "Hash"] === version) continue;
    const untouched = () =>
      v.inputs[key].value() === v.savedNotes[key] && (key !== "memory" || !v.inputs.newFact.value());
    const hash = p[key + "Hash"];
    cx.spawn(async (c) => {
      try {
        const result = await v.rpc.call("profile", { bot: p.id });
        if (p !== v.profile || hash !== p[key + "Hash"] || version !== v.noteVersions[key]) return;
        if (!untouched())
          v.error = names[key] + " が別の画面で変更されました。下書きはこの画面に残っています。";
        else {
          replaceNote(v, key, result[key], result[key + "Hash"], result.facts);
          p.history = result.history;
        }
      } catch (e) {
        if (p === v.profile) v.error = String(e);
      }
      c.notify();
    });
  }
}

export function loadDocument(v, cx) {
  const doc = v.document,
    key = doc.key;
  if (!["role", "memory"].includes(key) || !doc.bot || v.busy) return;
  v.busy = true;
  cx.spawn(async (c) => {
    try {
      const p = await v.rpc.call("profile", { bot: doc.bot });
      if (p.id !== doc.bot) throw Error("ボットを確認してください。");
      v.inputs[key].set_value(p[key]);
      v.note = { name: p.name, saved: v.inputs[key].value(), hash: p[key + "Hash"] };
      v.error = "";
    } catch (e) {
      v.error = String(e);
    } finally {
      v.busy = false;
      c.notify();
    }
  });
}

export function renderDocument(v) {
  const t = theme(),
    { key, bot } = v.document,
    file = names[key],
    input = v.inputs[key],
    state = v.note;
  const pane = col(9).size_full().p(15).bg(t.background).text_color(t.foreground);
  if (v.error) pane.child(small(v.error, t.blocked));
  if (!state)
    return pane.child(
      v.busy ? small("読み込み中…") : button("retry-note", "再試行", (c) => loadDocument(v, c)),
    );
  const dirty = input.value() !== state.saved;
  const save = (cx) => {
    if (v.busy || !dirty) return;
    v.busy = true;
    const body = input.value();
    cx.spawn(async (c) => {
      try {
        const r = await v.rpc.call("note.save", { bot, file, expected: state.hash, body, action: "replace" });
        state.saved = body;
        state.hash = r.hash;
        noteChanged(v, bot, key, r.hash);
        v.error = "";
      } catch (e) {
        v.error = String(e);
      } finally {
        v.busy = false;
        c.notify();
      }
    });
  };
  return pane
    .child(
      row()
        .child(clip(state.name + "  /  " + file).font_semibold())
        .child(small(v.busy ? "保存中…" : dirty ? "未保存" : "保存済み"))
        .when(dirty, (el) => el.child(button("save-note", "保存", save, "primary")))
        .when(!dirty, (el) =>
          el.child(
            button("reload-note", icon("refresh", 14), (c) => loadDocument(v, c)).tooltip("再読み込み"),
          ),
        ),
    )
    .child(field(input, 18).flex_1().min_h(0))
    .child(small(dirty ? "タブを閉じる前に保存してください。" : "Markdown"));
}
