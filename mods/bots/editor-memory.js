import { div } from "gpui-kit";
import { icon, row, col, clip, small, button, fill, field, line, theme } from "./ui.js";
import { settingBox } from "./editor-parts.js";
import { dateTime } from "./model.js";

// Line editing changes only the editor buffer. The existing profile save
// checks the original file hash together with all other settings.
function draft(v, cx, action, params = {}) {
  const profile = v.profile,
    input = v.inputs.memory,
    body = input.value(),
    typed = v.inputs.newFact.value();
  v.request(
    cx,
    "memory.draft",
    { bot: profile.id, body, memoryHash: profile.memoryHash, action, ...params },
    (r) => {
      if (profile !== v.profile || input.value() !== body) return;
      input.set_value(r.body);
      v.factRows = r.facts;
      v.factBody = r.body;
      v.memoryEdit = v.memoryHistory = false;
      v.editLine = null;
      if (typed === v.inputs.newFact.value()) v.inputs.newFact.set_value("");
    },
  );
}

function changes(v, panel) {
  const rows = v.factChanges;
  panel.child(small("直近 90 日間の変更"));
  if (!rows?.length) return panel.child(small(v.busy ? "読み込み中…" : "変更はまだありません。"));
  for (const r of rows.slice(0, v.factLimit)) {
    const card = settingBox().p(9).gap(5);
    const top = row().child(clip(dateTime(r.at)).font_semibold());
    if (r.undoable)
      top.child(
        button("undo-" + r.id, "取り消す", () => {
          v.confirm = {
            message: "この変更を取り消した内容を下書きに反映しますか？",
            yes: "取り消す",
            save: (cx) => draft(v, cx, "undo", { id: Number(r.id) }),
          };
          v.editorFocus.focus();
        }),
      );
    card.child(top);
    if (r.chat) card.child(small(r.chat));
    for (const [kind, label, color] of [
      ["added", "追加", theme().done],
      ["removed", "削除", theme().blocked],
    ])
      for (const x of r.change[kind])
        card.child(row(4).items_start().child(small(label, color)).child(div().flex_1().child(x.line)));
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
  const raw = !part && (v.memoryEdit || state.value() !== v.factBody);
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
            if (!v.factChanges)
              v.request(cx, "bots.memory.history", { bot: p.id }, (r) => {
                if (v.profile === p) v.factChanges = r.rows;
              });
          },
          part ? "selected" : "quiet",
        )
          .flex_1()
          .justify_center(),
      ),
  );
  if (part) return changes(v, panel);
  if (raw) {
    panel
      .child(
        row()
          .child(clip("MEMORY.md"))
          .child(button("list-facts", "一覧に戻る", (cx) => draft(v, cx, "parse"))),
      )
      .child(field(state, 13));
    return;
  }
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
      .child(
        button(
          "add-fact",
          edit ? "変更" : "追加",
          (cx) =>
            draft(v, cx, edit ? "edit" : "add", { line: edit?.line, fact: edit?.text, text: input.value() }),
          "raised",
        ),
      ),
  );
  const lines = state.value().split(/\r?\n/).length;
  panel.child(
    row()
      .px(5)
      .child(
        button("open-memory", row(5).child(small("MEMORY.md")).child(icon("open", 13)), () => {
          v.memoryEdit = true;
        }).tooltip("ファイルとして編集"),
      )
      .child(fill())
      .child(small(lines + " 行")),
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
                save: (cx) => draft(v, cx, "forget", { line: f.line, fact: f.text }),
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
