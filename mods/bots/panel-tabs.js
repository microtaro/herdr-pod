import { div } from "gpui-kit";
import { icon, row, col, button, small, clip, scroll, title, fill, line, field, theme } from "./ui.js";
import { agentName } from "./launch-options.js";
import { openConnectors } from "./connectors.js";
import { editorGuard } from "./editor.js";

function loadPath(v, cx, parts) {
  const bot = v.bot?.id;
  if (!bot) return;
  const state = { bot, parts, loading: true };
  v.browse = state;
  v.inputs.fileSearch.set_value("");
  cx.spawn(async (c) => {
    try {
      const data = await v.rpc.call("home.browse", { bot, parts });
      if (v.browse !== state || v.bot?.id !== bot) return;
      Object.assign(state, data);
    } catch (e) {
      state.error = String(e);
    } finally {
      state.loading = false;
      if (v.browse === state) c.notify();
    }
  });
}

export function selectSide(v, cx, key) {
  if (v.mode === "connectors" && v.connectors?.busy) return;
  if (key === "connectors") {
    if (v.mode !== "connectors") openConnectors(v, cx);
    return;
  }
  editorGuard(v, cx, (c) => {
    v.mode = "home";
    v.connectors = null;
    v.sideTab = key;
    v.options = v.searchItems = false;
    v.popup = "";
    v.openModels = null;
    v.panel = 2;
    if (key === "files" && v.browse?.bot !== v.bot.id) loadPath(v, c, []);
    if (key === "home" && v.item) {
      v.item = null;
      v.rememberItem(null);
    }
  });
}

export function rightFrame(v, content) {
  const t = theme();
  const tabs = [["home", "ホーム"]];
  if (!v.room) tabs.push(["connectors", "コネクター"], ["chats", "チャット"], ["files", "ファイル"]);
  const top = row(2).h(39).flex_none().px(7);
  const selected =
    v.mode === "connectors" ? "connectors" : v.mode === "edit" || v.room ? "home" : v.sideTab || "home";
  for (const [key, label] of tabs) {
    const on = key === selected;
    top.child(
      button(
        "side-" + key,
        row(5)
          .child(icon(key, 15))
          .when(on, (el) => el.child(label)),
        (cx) => selectSide(v, cx, key),
        on ? "selected" : "quiet",
      )
        .px(7)
        .py(4)
        .tooltip(label)
        .accessibility_label(label),
    );
  }
  return col(0)
    .when(v.narrow, (e) => e.flex_1().w_full())
    .when(!v.narrow, (e) => e.flex_none().w(v.right))
    .bg(t.chrome)
    .border_l_1()
    .border_color(t.border)
    .child(top)
    .child(line())
    .child(content);
}

export function chatList(v, pane) {
  const q = v.inputs.chatSearch.value().trim().toLowerCase();
  const chats = v.data.chats.filter((c) => c.bot === v.bot.id && !c.room);
  const home = chats.find((c) => c.kind === "home");
  pane.child(
    row(3)
      .child(field(v.inputs.chatSearch).flex_1().h(30))
      .child(button("new-side", "＋", () => v.beginChat()).tooltip("新規チャット")),
  );
  const matches = chats.filter(
    (c) =>
      (!c.closed || q || v.showClosed) && [c.title, c.agent, c.model].join(" ").toLowerCase().includes(q),
  );
  matches.sort(
    (a, b) =>
      Number(a.closed) - Number(b.closed) ||
      Number(b.kind === "home") - Number(a.kind === "home") ||
      b.created - a.created,
  );
  if (!matches.length) pane.child(small("一致するチャットはありません。").p(8));
  for (const c of matches) {
    const label = c === home ? "ホームチャット" : c.title;
    const state = c.closed
      ? "閉じた会話"
      : c.running
        ? "応答中"
        : c.queued
          ? "送信待ち"
          : c.kind === "worker"
            ? "Worker"
            : c.model || agentName(c.agent);
    const info = col(2).flex_1().child(clip(label).font_semibold()).child(small(state).truncate());
    const r = row(8)
      .flex_1()
      .child(small(c === home ? "⌂" : c.kind === "worker" ? "↳" : "◌"))
      .child(info);
    if (c.unread && c.id !== v.cid) r.child(small("●", theme().accent));
    const entry = row(3).child(
      button(
        "side-chat-" + c.id,
        r,
        (cx) => {
          if (c.id !== v.cid) v.select(cx, c.id);
          v.sideTab = "chats";
          v.panel = 1;
        },
        c.id === v.cid ? "selected" : "quiet",
      )
        .tooltip(label)
        .flex_1(),
    );
    if (c.kind === "chat")
      entry.child(
        button("chat-more-" + c.id, "…", () => {
          v.chatActions = v.chatActions === c.id ? "" : c.id;
        }).tooltip("チャットの操作"),
      );
    pane.child(entry);
    if (v.chatActions === c.id && c.kind === "chat") {
      pane.child(
        button("open-chat-" + c.id, "開く", (cx) => {
          v.chatActions = "";
          v.select(cx, c.id);
        }),
      );
      pane.child(
        button(
          "delete-chat-" + c.id,
          "チャットを削除",
          (cx) => {
            v.chatActions = "";
            const save = (a) =>
              v.request(a, "chat.delete", { chat: c.id, bot: c.bot, confirm: true }, (r, b) => {
                if (v.cid === c.id) v.select(b, r.chat);
              });
            if (v.skipDelete) save(cx);
            else {
              let skip = false;
              v.confirm = {
                renderMessage: () =>
                  col(5)
                    .child(title("このチャットを削除しますか？"))
                    .child(clip(label))
                    .child(small("この操作は元に戻せません。"))
                    .child(
                      button("skip-delete", (skip ? "☑ " : "☐ ") + "今後表示しない（このウィンドウ）", () => {
                        skip = !skip;
                      }),
                    ),
                cancel: "キャンセル",
                yes: "削除",
                save: (a) => {
                  v.skipDelete = skip;
                  save(a);
                },
              };
            }
          },
          "warn",
        ),
      );
    }
  }
  if (chats.length === 1 && !q)
    pane.child(
      small("新規チャットやオートメーションの実行と、それぞれの Worker がここに表示されます。").px(8),
    );
  if (!q && chats.some((c) => c.closed))
    pane.child(
      button("show-closed", v.showClosed ? "閉じた会話を隠す" : "以前の会話を表示", () => {
        v.showClosed = !v.showClosed;
      }),
    );
  return pane;
}

export function fileList(v, pane) {
  const state = v.browse?.bot === v.bot.id ? v.browse : null;
  const path = state?.parts || [];
  const text = typeof state?.text === "string";
  const up = () => path.slice(0, -1);
  const titleRow = row(2);
  if (path.length) titleRow.child(button("up", "‹", (cx) => loadPath(v, cx, up())).tooltip("上の階層に戻る"));
  titleRow.child(
    clip(path.at(-1) || v.bot.name)
      .font_semibold()
      .tooltip([v.bot.home, ...path].join("/")),
  );
  if (!text)
    titleRow.child(
      button("file-search", icon("search"), () => {
        v.showFileSearch = !v.showFileSearch;
        v.inputs.fileSearch.set_value("");
      }).tooltip("ファイルを検索"),
    );
  if (path.length) titleRow.child(button("root", "⌂", (cx) => loadPath(v, cx, [])).tooltip("ホームに戻る"));
  titleRow.child(
    button("read-files", icon("refresh"), (cx) => loadPath(v, cx, path)).tooltip("エクスプローラーを更新"),
  );
  pane.child(titleRow);
  if (!state) return pane.child(button("start-files", "ファイルを表示", (cx) => loadPath(v, cx, [])));
  if (state.error) return pane.child(small(state.error, theme().blocked));
  if (state.loading) return pane.child(small("読み込み中…"));
  if (text) {
    const file = path.at(-1);
    const actions = row().child(button("copy-file", "コピー", (cx) => cx.write_to_clipboard(state.text)));
    if (path.length === 1 && ["SOUL.md", "MEMORY.md"].includes(file))
      actions.child(
        button("edit-file", "設定で編集", (cx) => {
          v.browse = null;
          v.loadEditor(cx, file === "SOUL.md" ? "role" : "memory");
        }),
      );
    return pane
      .child(actions)
      .child(line())
      .child(
        div()
          .text_size(12)
          .child(state.text || "（空のファイル）"),
      );
  }
  if (v.showFileSearch) pane.child(field(v.inputs.fileSearch).h(30));
  const q = v.inputs.fileSearch.value().trim().toLowerCase();
  const entries = (state.entries || []).filter((e) => e.name.toLowerCase().includes(q));
  if (!entries.length) pane.child(small(q ? "一致するファイルがありません。" : "空のフォルダーです。").p(8));
  const limit = state.limit || 150;
  for (const [i, f] of entries.slice(0, limit).entries())
    pane.child(
      button(
        "file-entry-" + i,
        row(5)
          .flex_1()
          .child(small(f.directory ? "›" : "  "))
          .child(icon(f.directory ? "folder" : "file"))
          .child(clip(f.name)),
        (cx) => loadPath(v, cx, path.concat(f.name)),
      )
        .h(26)
        .tooltip(f.name),
    );
  if (limit < entries.length)
    pane.child(
      button("more-files", "さらに表示", () => {
        state.limit = limit + 150;
      }),
    );
  return pane;
}
