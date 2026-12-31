import { run, shared, setShared, window as appWindow } from "herdr";
import { EditorState, Editor } from "gpui-base";
import { row, col, button, clip, small, theme, icon } from "./ui.js";
import { profileOrigin, sameEditor } from "./profile.js";
import { noteNames, refreshNotes, saveNotes, soulRequest, nextDraft, refreshUpkeep, saveFocus, useTheirSoul } from "./note-edits.js";

const signal = (v, bot, key) => v.key("note." + bot + "." + key);
export const noteChanged = (v, id, key, hash) => setShared(signal(v, id, key), hash);

export function openNote(v, key, topic = null) {
  const origin = profileOrigin(v);
  if (!origin || !sameEditor(v)) {
    v.error = "元の実行先に接続してから開き直してください。";
    return;
  }
  if (v.inputs[key].value() !== v.savedNotes[key] || v.savingNote || v.soulConflict) {
    v.error = "先に編集内容を保存してください。";
    return;
  }
  try {
    run("tab.new", {
      name: topic || noteNames[key], mod: "bots",
      props: { host: v.host.key, binding: v.host,
        document: { bot: v.profile.id, key, topic, origin } },
    });
  } catch (e) { v.error = String(e); }
}

export function noteButton(v, key) {
  const file = noteNames[key];
  return button("open-" + key, icon("open", 13), () => openNote(v, key))
    .tooltip(file + " を別のタブで開く")
    .accessibility_label(file + " をファイルとして開く");
}

export function reloadNote(v, cx, key, focus = false) {
  if (!sameEditor(v) || !v.profile || v.mode !== "edit") return;
  const p = v.profile;
  cx.spawn(async (c) => {
    if (focus) {
      await c.sleep(0);
      if (v.mode === "edit" && v.profile === p && v.editorPage === key && v.soulEdit && !v.closed)
        v.inputs.role.focus();
    }
    if (v.profile === p && !v.savingNote) await refreshNotes(v, key, key === "memory" && v.memoryHistory);
    if (!v.closed) c.notify();
  });
}

// Shared state carries a hash only. On focus always check disk, including
// changes made by a provider or editor outside the app.
export function watchNotes(v, cx) {
  const p = v.profile;
  if (!p || v.mode !== "edit") return;
  const active = !!appWindow()?.active && sameEditor(v);
  const incoming = active && (!v.notesActive || v.notePage !== v.editorPage);
  const leaving = !active && v.notesActive && sameEditor(v);
  v.notesActive = active;
  v.notePage = v.editorPage;
  if (leaving && !v.busy && !v.confirm && !v.popup && !v.soulConflict) {
    saveFocus(v, cx);
    const flush = (c) => {
      if (p === v.profile && sameEditor(v) && !v.notesActive && !v.soulConflict && (v.savingNote || nextDraft(v)))
        saveNotes(v, c, noteChanged, () => nextDraft(v), flush);
    };
    flush(cx);
  }
  if (!active) return;
  const updated = v.noteRevision !== v.data.revision;
  v.noteRevision = v.data.revision;
  if (["look", "tidy"].includes(v.editorPage) && (incoming || v.upkeepVersion !== v.data.revision)) {
    v.upkeepVersion = v.data.revision;
    refreshUpkeep(v, cx);
  }
  for (const key of ["role", "memory"]) {
    const version = shared(signal(v, p.id, key));
    const changed = version && v.noteVersions[key] !== version && p[key + "Hash"] !== version;
    v.noteVersions[key] = version;
    if (((incoming || updated) && key === v.editorPage) || changed)
      reloadNote(v, cx, key, incoming && key === "role" && !v.inputs.role.value().trim());
  }
}

export function saveSoul(v, cx, keep = false) {
  if (!v.profile || v.mode !== "edit" || v.editorPage !== "role" || (v.soulConflict && !keep)) return;
  if (soulRequest(v, keep) || v.savingNote)
    saveNotes(v, cx, noteChanged, () => soulRequest(v, keep && !!v.soulConflict));
}

export function leaveNotes(v, cx, next) {
  if (v.mode !== "edit" || !v.profile) return false;
  if (saveFocus(v, cx, next)) return true;
  if (v.soulConflict) {
    v.editorPage = "role";
    v.soulEdit = true;
    const original = v.editorOrigin, hash = v.soulConflict.hash;
    const check = () => {
      if (v.editorOrigin === original && sameEditor(v) && !v.savingNote && hash === v.soulConflict?.hash)
        return true;
      v.error = "状態が変わりました。もう一度内容を確認してください。";
      return false;
    };
    v.confirm = {
      message: "SOUL.md がほかで変更されました。どちらを残しますか？",
      cancel: "キャンセル",
      alternate: "ファイルの内容",
      other: (c) => { if (check()) { useTheirSoul(v); next(c); } },
      yes: "自分の編集",
      save: (c) => {
        if (check()) saveNotes(v, c, noteChanged, () => soulRequest(v, true), next);
      },
    };
    return true;
  }
  if (v.savingNote || nextDraft(v)) {
    saveNotes(v, cx, noteChanged, () => nextDraft(v), next);
    return true;
  }
  if (v.editLine && v.inputs.editMemory.value() === v.editLine.text) {
    v.editLine = null;
    v.inputs.editMemory.set_value("");
  }
  return false;
}

function target(v) {
  const { bot, key, topic, origin } = v.document;
  if (!bot || !noteNames[key] || !origin?.expectedRoot || !origin?.expectedEnvironment ||
      (v.host.environmentId && origin.expectedEnvironment !== v.host.environmentId))
    throw Error("元の実行先を確認できません。設定から開き直してください。");
  return { ...origin, bot, file: noteNames[key], ...(topic ? { topic } : {}) };
}

export function loadDocument(v, cx, focus = true) {
  const doc = v.document, rpc = v.rpc;
  if (v.busy) return;
  if (!v.noteEditor) {
    v.noteEditor = EditorState.new({ language: "markdown", soft_wrap: true });
    v.noteEditor.on("change", (_, c) => c.notify());
  }
  v.busy = true;
  cx.spawn(async (c) => {
    try {
      const p = await rpc.call("note.read", target(v));
      if (doc !== v.document || v.closed || v.rpc !== rpc) return;
      if (p.id !== doc.bot || !p.hash || typeof p.body !== "string") throw Error("文書を確認してください。");
      const state = v.note;
      if (state && v.noteEditor.value() !== state.saved && p.body !== v.noteEditor.value()) {
        state.other = p.hash === state.hash ? null : p;
        if (state.other) v.error = "ほかで変更されました。どちらを残すか選んでください。";
        return;
      }
      if (!state || state.hash !== p.hash) {
        v.noteEditor.set_value(p.body);
        v.note = { name: p.name, saved: v.noteEditor.value(), hash: p.hash };
      } else state.other = null;
      v.error = "";
      if (focus) v.noteEditor.focus();
    } catch (e) {
      if (!v.closed) v.error = String(e);
    } finally {
      v.busy = false;
      if (!v.closed) c.notify();
    }
  });
}

export function renderDocument(v, cx) {
  const t = theme(), { key, bot, topic } = v.document, file = topic ? "memory/" + topic : noteNames[key];
  const input = v.noteEditor, state = v.note;
  const active = !!appWindow()?.active;
  const version = shared(signal(v, bot, key));
  if (active && !v.busy) {
    if (state && (!v.documentActive || (version && version !== v.documentVersion && version !== state.hash)))
      loadDocument(v, cx, false);
    v.documentVersion = version;
  }
  v.documentActive = active;
  const pane = col(9).size_full().p(15).bg(t.background).text_color(t.foreground);
  if (v.error) pane.child(small(v.error, t.blocked));
  if (!state)
    return pane.child(v.busy ? small("読み込み中…") : button("retry-note", "再試行", (c) => loadDocument(v, c)));
  const dirty = input.value() !== state.saved, other = state.other;
  const save = (cx) => {
    if (v.busy || !dirty || v.note !== state || state.other !== other) return;
    v.busy = true;
    const body = input.value(), rpc = v.rpc, expected = state.other?.hash || state.hash;
    cx.spawn(async (c) => {
      let conflict = false;
      try {
        const r = await rpc.call("note.save", { ...target(v), expected, body, action: "replace" });
        if (v.closed || rpc !== v.rpc || v.note !== state) return;
        if (r.body !== body || !r.hash) throw Error("保存した本文を確認できません。");
        state.saved = body;
        state.hash = r.hash;
        state.other = null;
        noteChanged(v, bot, key, r.hash);
        v.error = "";
      } catch (e) {
        if (!v.closed) v.error = String(e);
        conflict = String(e).includes("changed-on-disk");
      } finally {
        v.busy = false;
        if (conflict && !v.closed && v.rpc === rpc) loadDocument(v, c, false);
        if (!v.closed) c.notify();
      }
    });
  };
  return pane.child(row()
    .child(clip(state.name + "  /  " + file).font_semibold())
    .child(small(v.busy ? "処理中…" : dirty ? "未保存" : "保存済み"))
    .when(dirty && !!state.other, (el) => el.child(button("discard-note", "ファイルの内容を使う", () => {
      if (v.busy || v.note !== state || !other || state.other !== other) return;
      input.set_value(state.other.body);
      v.note = { name: state.name, saved: input.value(), hash: state.other.hash };
      v.error = "";
    })))
    .when(dirty, (el) => el.child(button("save-note", state.other ? "自分の編集を保存" : "保存", save, "primary")))
    .when(!dirty, (el) => el.child(button("reload-note", icon("refresh", 14), (c) => loadDocument(v, c)).tooltip("再読み込み"))))
    .child(Editor.new(input).flex_1().min_h(0))
    .child(small(dirty ? "タブを閉じる前に保存してください。" : "Markdown"));
}
