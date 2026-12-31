import { div } from "gpui-kit";
import { icon, row, col, clip, small, button, fill, field, line, theme } from "./ui.js";
import { settingBox } from "./editor-parts.js";
import { dateTime } from "./model.js";

import { memoryLines } from "./setting-changes.js";
import { openNote, noteButton, noteChanged } from "./note-tab.js";
import { showHistory, dayName, draftFact, hasWords, findFact, saveNotes, sourceLink } from "./note-edits.js";

function change(v, cx, op, params) {
  if (!v.savingNote) saveNotes(v, cx, noteChanged, () => ({ op, params }));
}

export function submitFact(v, cx, editing = false, done) {
  if (v.mode !== "edit" || v.editorPage !== "memory" || v.savingNote) return;
  if (!hasWords((editing ? v.inputs.editMemory : v.inputs.newFact).value())) {
    v.error = "記憶する内容を入力してください。";
    cx.notify();
    return;
  }
  const request = draftFact(v, editing);
  if (!request && editing) return cancelEdit(v);
  saveNotes(v, cx, noteChanged, () => request, done);
}

function cancelEdit(v) {
  v.editLine = null;
  v.inputs.editMemory.set_value("");
  v.editorFocus.focus();
}

export function memoryEscape(v) {
  if (v.editorPage !== "memory" || v.memoryHistory || v.savingNote) return false;
  if (v.editLine && v.noteFocus !== "newFact") { cancelEdit(v); return true; }
  if (v.noteFocus !== "newFact") return false;
  const input = v.inputs.newFact, hadText = !!input.value();
  input.set_value("");
  input.blur();
  return hadText;
}

function startEdit(v, cx, fact) {
  if (v.savingNote) return;
  const open = (c) => {
    v.editLine = fact;
    v.inputs.editMemory.set_value(fact.text);
    c.spawn(async (ctx) => {
      await ctx.sleep(0);
      if (!v.closed && v.editLine === fact && v.editorPage === "memory") v.inputs.editMemory.focus();
    });
  };
  if (draftFact(v, true)) submitFact(v, cx, true, open);
  else open(cx);
}

function editingRow(v) {
  return col(3).flex_none().p(6)
    .child(v.savingNote ? small(v.inputs.editMemory.value()) : field(v.inputs.editMemory, 2))
    .child(row().child(fill()).child(button("cancel-edit", "キャンセル", () => {
      if (!v.savingNote) cancelEdit(v);
    })).child(button("save-edit", v.savingNote ? "保存中…" : "保存", (c) => submitFact(v, c, true), "primary")));
}

function changes(v, panel) {
  const rows = v.factChanges;
  if (!rows?.length) return panel.child(small(v.readingNote.memory ? "読み込み中…" : "変更はまだありません。"));
  let day = "";
  for (const r of rows.slice(0, v.factLimit)) {
    const when = dateTime(r.at),
      group = dayName(r.at);
    if (day !== group) {
      panel.child(small(group));
      day = group;
    }
    const card = settingBox().gap(3);
    const added = r.change.added,
      removed = r.change.removed;
    const label = added.length ? (removed.length ? "編集" : "追加") : "削除";
    const expanded = v.selectedChange === r.id;
    const author = { owner: "あなた", bot: "ボット", chat: "会話", undo: "元に戻す", tidy: "整理" }[
      r.by?.kind
    ];
    card.child(
      button(
        "change-" + r.id,
        row(6)
          .flex_1()
          .child(small(added.length ? "+" : "−"))
          .child(
            col(3)
              .flex_1()
              .min_w(0)
              .child(
                div()
                  .truncate()
                  .child(label + "　" + (added[0] || removed[0]).line),
              )
              .child(
                row()
                  .child(
                    small(r.chat || author || "変更")
                      .flex_1()
                      .truncate(),
                  )
                  .child(small(when.split(" ")[1])),
              ),
          )
          .child(small(expanded ? "⌄" : "›")),
        () => {
          v.selectedChange = expanded ? null : r.id;
        },
      ),
    );
    if (expanded) {
      for (const [list, sign, color] of [
        [removed, "−", theme().blocked],
        [added, "＋", theme().done],
      ])
        for (const x of list)
          card.child(
            row().px(10).items_start().child(small(sign, color)).child(div().flex_1().child(x.line)),
          );
      if (r.undoable)
        card.child(
          row()
            .child(fill())
            .child(button("undo-" + r.id, "元に戻す", (c) => change(v, c, "bots.memory.undo", { id: r.id }))),
        );
    }
    panel.child(card);
  }
  if (rows.length > v.factLimit)
    panel.child(
      button("show-changes", "以前の変更", () => {
        v.factLimit += 10;
      }),
    );
}

export function memoryEditor(v, panel) {
  const p = v.profile,
    input = v.inputs.newFact,
    state = v.inputs.memory,
    rows = v.factRows;
  const edit = findFact(rows, v.editLine);
  if (v.noteMessage) panel.child(small(v.noteMessage));
  const part = v.memoryHistory;
  panel.child(
    row(2)
      .flex_none()
      .bg(theme().raised)
      .rounded(9)
      .p(3)
      .child(
        button(
          "memory-facts",
          "覚えていること" + (rows.length ? "　" + rows.length : ""),
          () => {
            v.memoryHistory = false;
          },
          part ? "quiet" : "selected",
        )
          .flex_1()
          .justify_center(),
      )
      .child(
        button(
          "memory-log",
          "履歴",
          (cx) => showHistory(v, cx, noteChanged),
          part ? "selected" : "quiet",
        )
          .flex_1()
          .justify_center(),
      ),
  );
  if (part) return changes(v, panel);
  const lines = memoryLines(state.value());
  const gauge = div()
    .w(40)
    .h(4)
    .bg(theme().raised)
    .rounded(2)
    .child(
      div()
        .w(Math.min(40, Math.ceil(lines / 5)))
        .h(4)
        .rounded(2)
        .bg(lines > 200 ? theme().blocked : theme().accent),
    );
  const text = input.value().trim();
  panel.child(
    row(4)
      .flex_none()
      .child(v.savingNote ? small(input.value() || "保存中…").flex_1() : field(input).flex_1().min_w(0))
      .when(!!text && !v.savingNote, (el) => el.child(button("add-fact", "保存", (c) => submitFact(v, c), "primary"))),
  );
  if (v.editLine && (!edit || rows.indexOf(edit) >= v.factLimit)) {
    if (!edit) panel.child(small("元の行が見つからないため、新しい記憶として保存します。"));
    panel.child(editingRow(v));
  }
  panel.child(
    row(4)
      .px(5)
      .child(small("MEMORY.md"))
      .child(noteButton(v, "memory"))
      .child(fill())
      .child(small(lines + " / 200 行", lines > 200 ? theme().blocked : theme().muted))
      .child(gauge)
      .tooltip("会話に読み込むのは先頭の200行です。残りはファイルに残ります。"),
  );
  if (!rows.length) panel.child(settingBox().p(9).child(small("覚えていることはまだありません。")));
  const box = settingBox();
  for (const [i, f] of rows.slice(0, v.factLimit).entries()) {
    if (i) box.child(line());
    if (edit === f) { box.child(editingRow(v)); continue; }
    const begin = (c) => startEdit(v, c, f);
    const cell = col(4).p(8).flex_none()
      .child(div().id("fact-" + i).cursor_pointer().child(f.text).on_click((_, c) => { begin(c); c.notify(); }));
    const source = sourceLink(f.source);
    const date = f.date ? Number(f.date.slice(5, 7)) + "月" + Number(f.date.slice(-2)) + "日" : "";
    const meta = row(3).child(small(date));
    if (source.text) {
      const text = small("出典 " + source.text).truncate();
      meta.child(source.url ? button("source-" + i, text, (c) => c.open_url(source.url)).min_w(0).flex_1()
        .tooltip(source.url) : text.flex_1());
    } else meta.child(fill());
    cell.child(meta
      .child(button("edit-line-" + i, "編集", begin).py(2))
      .child(button("forget-" + i, "忘れる", (c) => {
        const fact = state.value().split(/\r?\n/)[f.line];
        if (fact) change(v, c, "bots.memory.forget", { fact });
      }, "warn").py(2)));
    box.child(cell);
  }
  if (rows.length) panel.child(box);
  if (rows.length > v.factLimit)
    panel.child(
      button("more-facts", "さらに表示", () => {
        v.factLimit += 10;
      }),
    );
  const files = p.topicFiles || [];
  for (const archive of [false,true]) {
    const names = files.filter((n) => (n === "archive.md") === archive).sort();
    if (!names.length) continue;
    panel.child(small(archive ? "アーカイブ" : "トピックファイル").font_semibold());
    for (const name of names) {
      const count = p.topicCounts?.[name];
      panel.child(button("topic-" + name, row().flex_1().child(icon("file"))
        .child(clip(name)).child(fill()).child(small(typeof count === "number" ? count + " 行" : ""))
        .child(icon("open", 13)), () => openNote(v, "memory", name)));
    }
  }
}
