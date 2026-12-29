import { div } from "gpui-kit";
import { icon, row, col, clip, small, button, fill, field, line, theme } from "./ui.js";
import { settingBox } from "./editor-parts.js";
import { dateTime } from "./model.js";

import { memoryLines, saveFact } from "./setting-changes.js";
import { noteButton, noteChanged } from "./note-tab.js";

function loadChanges(v, cx) {
  const profile = v.profile;
  const pending = (v.loadingChanges = {});
  cx.spawn(async (c) => {
    try {
      const r = await v.rpc.call("bots.memory.history", { bot: profile.id });
      if (v.profile === profile && pending === v.loadingChanges) v.factChanges = r.rows;
    } catch (e) {
      if (v.profile === profile && pending === v.loadingChanges) v.error = String(e);
    } finally {
      if (v.loadingChanges === pending) v.loadingChanges = null;
      c.notify();
    }
  });
}

function change(v, cx, action, params) {
  saveFact(v, cx, action, params, (c, hash) => {
    noteChanged(v, v.profile.id, "memory", hash);
    if (v.memoryHistory) loadChanges(v, c);
  });
}

export function submitFact(v, cx) {
  const text = v.inputs.newFact.value();
  if (!text.trim()) return;
  const edit = v.editLine;
  change(v, cx, edit ? "edit" : "add", { line: edit?.line, fact: edit?.text, text });
}

function changes(v, panel) {
  const rows = v.factChanges;
  if (!rows?.length) return panel.child(small(v.loadingChanges ? "読み込み中…" : "変更はまだありません。"));
  let day = "";
  for (const r of rows.slice(0, v.factLimit)) {
    const when = dateTime(r.at),
      group = when.split(" ")[0];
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
                  .child(small(when)),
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
            .child(button("undo-" + r.id, "元に戻す", (c) => change(v, c, "undo", { id: Number(r.id) }))),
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
  if (v.topic) {
    const text = v.topic.text;
    panel.child(
      row()
        .child(
          button("topic-close", "‹", () => {
            v.topic = null;
          }),
        )
        .child(clip(v.topic.name))
        .child(small(text.split("\n").filter((s) => s.trim()).length + " 行")),
    );
    panel.child(settingBox().p(11).child(div().child(text)));
    return;
  }
  const edit = v.editLine;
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
          (cx) => {
            v.memoryHistory = true;
            if (!v.factChanges) loadChanges(v, cx);
          },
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
      .child(field(input).flex_1().min_w(0))
      .when(!!edit, (el) =>
        el.child(
          button("stop-edit", "×", () => {
            v.editLine = null;
            input.set_value("");
          }),
        ),
      )
      .when(!!text, (el) => el.child(button("add-fact", "保存", (c) => submitFact(v, c), "primary"))),
  );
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
    const cell = col(4).p(8).flex_none().child(div().child(f.text));
    cell.child(
      row(3)
        .child(small([f.date, f.source].filter(Boolean).join(" · ")).truncate().flex_1())
        .child(
          button("edit-line-" + i, "編集", () => {
            v.editLine = f;
            input.set_value(f.text);
            input.focus();
            v.pageScroll.scroll_to_item(0);
          }).py(2),
        )
        .child(
          button(
            "forget-" + i,
            "忘れる",
            () => {
              v.confirm = {
                message: "この内容を記憶から外しますか？",
                yes: "忘れる",
                save: (cx) => change(v, cx, "forget", { line: f.line, fact: f.text }),
              };
              v.editorFocus.focus();
            },
            "warn",
          ).py(2),
        ),
    );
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
  if (files.length) {
    panel.child(small("トピックファイル").font_semibold());
    for (const name of [
      ...files.filter((n) => n !== "archive.md"),
      ...files.filter((n) => n === "archive.md"),
    ])
      panel.child(
        button(
          "topic-" + name,
          row()
            .flex_1()
            .child(icon("file"))
            .child(clip(name === "archive.md" ? "アーカイブ" : name))
            .child(icon("open", 13)),
          (cx) =>
            v.request(cx, "home.browse", { bot: p.id, parts: ["memory", name] }, (r) => {
              if (v.profile !== p || v.editorPage !== "memory" || typeof r.text !== "string") return;
              v.topic = { name, text: r.text };
              v.pageScroll.scroll_to_item(0);
            }),
        ),
      );
  }
}
