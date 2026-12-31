import { div } from "gpui-kit";
import { icon, row, col, button, small, clip, scroll, title, fill, line, field, theme } from "./ui.js";
import { chatScope, orderChats, loadChatList, clearChatSearch, chatWorkers, pageSize, expandWorkers, foldRuns } from "./chat-list.js";
import { draftKey } from "./chat-draft.js";
import { dateTime } from "./model.js";
import { openConnectors } from "./connectors.js";
import { botTabs, guardedTab, profileTabs, profileOrigin, reorderProfileTabs } from "./profile.js";
import { editorGuard } from "./editor.js";

function loadPath(v, cx, parts) {
  const bot = v.bot?.id;
  const origin = profileOrigin(v), rpc = v.rpc;
  if (!bot || !origin || v.offline) return;
  const state = { bot, parts, loading: true, destination: JSON.stringify(origin) };
  v.browse = state;
  v.inputs.fileSearch.set_value("");
  cx.spawn(async (c) => {
    try {
      const data = await rpc.call("home.browse", { bot, parts, ...origin });
      if (v.browse !== state || v.bot?.id !== bot || rpc !== v.rpc ||
          state.destination !== JSON.stringify(profileOrigin(v))) return;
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
  guardedTab(v, cx, key, editorGuard, openConnectors, loadPath);
}

export function rightFrame(v, content) {
  const t = theme();
  const selected = v.mode === "connectors" ? "connectors"
    : v.mode === "edit" ? (v.editorPage === "people" ? "people" : "home")
    : v.room ? "home" : v.sideTab || "home";
  const storage = "bots.activityBarBotOrder";
  let saved;
  try { saved = JSON.parse(localStorage.getItem(storage)); } catch {}
  const tabs = v.room ? { visible: ["home"], more: [], labels: new Set(["home"]) }
    : profileTabs(saved, selected, v.narrow ? v.width : v.right, !!v.bot && !v.bot.shareViewer);
  const top = row(2).h(39).flex_none().px(7);
  for (const key of tabs.visible) {
    const label = botTabs[key];
    const entry = button("side-" + key, row(5).child(icon(key, 15))
      .when(tabs.labels.has(key), (el) => el.child(label)),
      (cx) => {
        if (v.profileTabsMoved) return;
        selectSide(v, cx, key);
      }, key === selected ? "selected" : "quiet")
      .px(7).py(4).tooltip(label).accessibility_label(label);
    if (!v.room) entry.on_mouse_down("left", () => {
      v.profileTabsMoved = false;
      v.profileTabDrag = { key, scope: v.sidebarScope, bot: v.bot?.id, visible: tabs.visible.join() };
    })
      .on_mouse_up("left", (_, cx) => {
        const drag = v.profileTabDrag;
        v.profileTabDrag = null;
        if (!drag || drag.scope !== v.sidebarScope || drag.bot !== v.bot?.id ||
            drag.visible !== tabs.visible.join() || key === drag.key || !tabs.visible.includes(drag.key)) return;
        v.profileTabsMoved = true;
        try { localStorage.setItem(storage, JSON.stringify(reorderProfileTabs(tabs, drag.key, key))); }
        catch { v.error = "タブの並びを保存できません。"; }
        cx.notify();
      });
    top.child(entry);
  }
  if (tabs.more.length) top.child(
    button("more-side-tabs", "…", () => { v.moreProfileTabs = !v.moreProfileTabs; }).tooltip("その他のタブ"));
  const menu = col(1).flex_none().bg(t.raised).px(7);
  if (tabs.more.length && v.moreProfileTabs)
    for (const key of tabs.more)
      menu.child(button("more-side-" + key, row(5).child(icon(key, 15)).child(botTabs[key]),
        (c) => selectSide(v, c, key)));
  return col(0)
    .when(v.narrow, (e) => e.flex_1().w_full())
    .when(!v.narrow, (e) => e.flex_none().w(v.right))
    .bg(t.chrome)
    .border_l_1()
    .border_color(t.border)
    .child(top)
    .when(!!tabs.more.length && !!v.moreProfileTabs, (e) => e.child(menu))
    .child(line())
    .child(content);
}

function chatEntry(v, pane, state, chat, cx) {
  const id = chat.id, worker = chat.kind === "worker", home = chat.kind === "home";
  const label = home ? "ホームチャット" : chat.title || "新しい会話";
  const status = chat.closed ? "閉じた会話" : chat.usageLimitContinue ? "利用上限" :
    chat.live === "needs-you" ? "返答待ち" : chat.live === "replying" ? "応答中" : chat.queued ? "送信待ち" : "";
  const originName = chat.originName || (chat.origin === "automation" ? "オートメーション" : "");
  const sub = [originName,status, chat.preview || (!status && "まだメッセージはありません")].filter(Boolean).join(" · ");
  const info = col(2).flex_1().min_w(0).child(clip(label).font_semibold())
    .child(small(sub).truncate().tooltip(sub));
  const body = row(5).flex_1().min_w(0)
    .child(small(home ? "⌂" : worker ? "↳" : chat.kind === "auto" ? "◷" : "◌"))
    .child(info);
  if (chat.unread && id !== v.cid) body.child(small("●", theme().accent));
  if (chat.lastActiveAt) body.child(small(Date.now() - chat.lastActiveAt < 60000 ? "今" : dateTime(chat.lastActiveAt)));
  const valid = () => v.chatList === state && v.rpc === state.rpc && v.active && !v.offline &&
    state.scope === chatScope(v) && v.sideTab === "chats";
  const open = (cx, event) => {
    if (event?.click_count > 1 || event?.is_held || !valid()) return;
    v.chatActions = "";
    const current = v.data.chats.find((c) => c.id === id && c.bot === state.bot && !c.room);
    if (!current) { state.key = null; v.reload(cx); return; }
    v.openSidebarChat(cx, id, "home", null, null, undefined, { chats: true });
  };
  const entry = row(1);
  const expanded = state.expanded.get(id);
  const total = (chat.finishedTotal || 0) + (chat.runningTotal || 0);
  if (total && !state.query) entry.child(button("fold-chat-" + id, expanded ? "⌄" : "›", (cx) => {
    if (expanded) state.expanded.delete(id);
    else expandWorkers(v, cx, state, chat, 5);
  }).px(4).tooltip("Worker " + total + "件"));
  const focus = v.sidebarFocusFor(cx, JSON.stringify(["chatList",id]));
  entry.child(button("side-chat-" + id, body, open, id === v.cid ? "selected" : "quiet", true)
    .when(!!focus, (el) => el.track_focus(focus).tab_index(0).tab_stop(true))
    .tooltip(label).flex_1().min_w(0).on_key_down((e, c) => {
      if (["enter","space"].includes(e.keystroke)) { open(c,e); c.stop_propagation(); c.notify(); }
    }));
  const menu = !worker && ["home","chat"].includes(chat.kind);
  if (menu) {
    const actions = () => { v.chatActions = v.chatActions === id ? "" : id; };
    entry.on_mouse_down("right", (_, c) => { actions(); c.stop_propagation(); c.notify(); })
      .child(button("chat-more-" + id, "…", actions).px(4).tooltip("チャットの操作"));
  }
  pane.child(entry);
  if (v.chatActions === id && menu) {
    pane.child(button("open-chat-" + id, "↗　開く", open));
    if (chat.kind === "chat" && !v.bot.shareViewer && !v.data.chatDeleteSupported)
      pane.child(line()).child(small("削除には実行先の Pod の更新が必要です。"));
    if (chat.kind === "chat" && !v.bot.shareViewer && v.data.chatDeleteSupported) pane.child(line()).child(button(
      "delete-chat-" + id, "チャットを削除", (cx) => {
        v.chatActions = "";
        if (!valid()) return;
        const origin = profileOrigin(v);
        const save = (a) => {
          if (!valid() || !v.data.chatDeleteSupported) { v.error = "実行先または会話が変更されました。"; return; }
          const stamp = v.navigationStamp;
          v.request(a, "chat.delete", { chat: id, bot: state.bot, confirm: true, ifPresent: true, ...origin }, (r,c) => {
            if (!valid()) return;
            if (v.closedTabs?.has(state.scope))
              v.closedTabs.set(state.scope,v.closedTabs.get(state.scope).filter((tab) => tab.id !== id));
            state.key = null;
            if (v.cid === id && stamp === v.navigationStamp) v.select(c, r.chat);
          });
        };
        if (v.skipDelete) save(cx);
        else {
          let skip = false;
          v.confirm = {
            renderMessage: () => col(5).child(title("このチャットを削除しますか？")).child(clip(label))
              .child(small("この操作は元に戻せません。"))
              .child(button("skip-delete", (skip ? "☑ " : "☐ ") + "今後表示しない（このウィンドウ）", () => { skip = !skip; })),
            cancel: "キャンセル", yes: "削除", save: (a) => { v.skipDelete = skip; save(a); },
          };
        }
      }, "warn"));
  }
  if (!expanded || state.query) return;
  const children = chatWorkers(chat);
  const count = pageSize(total, expanded);
  for (const d of children.slice(0, count)) {
    const c = v.data.chats.find((r) => r.id === d.worker && r.kind === "worker" && r.bot === state.bot);
    const text = d.state === "needs-you" ? "返答待ち" : d.ended ? "終了" : "実行中";
    pane.child(button("chat-worker-" + d.key, row(4).child(clip("↳　" + d.title)).child(small(text)), (cx) => {
      if (!valid()) return;
      if (c) v.openSidebarChat(cx, c.id, "home", null, null, undefined, { chats: true });
      else if (v.data.items.some((x) => x.id === d.item && x.bot === state.bot)) v.select(cx, id, d.item);
    }).ml(21));
  }
  if (state.pages.has(id)) pane.child(small("読み込み中…"));
  else if (children.length < total || count < total)
    pane.child(button("older-workers-" + id, "以前の Worker を表示", (cx) => expandWorkers(v,cx,state,chat,expanded+8)));
  if (expanded > 5) pane.child(button("less-workers-" + id, "表示を減らす", () => state.expanded.set(id,5)));
}

export function chatList(v, cx) {
  const state = loadChatList(v, cx);
  const frame = col(6).flex_1().min_h(0).p(9);
  if (!state) return frame.child(small(v.offline ? "オフラインです" : "接続を確認しています…"));
  const search = row(2).flex_none().child(field(v.inputs.chatSearch).flex_1().h(30));
  if (v.inputs.chatSearch.value()) search.child(button("chat-search-clear", "×", () => clearChatSearch(v)));
  frame.child(search);
  if (state.error) frame.child(small(state.error, theme().blocked))
    .child(button("retry-chat-list", "再試行", () => { state.key = null; }));
  const pane = scroll(state.query ? "chat-search-results" : "chat-tree").min_h(0)
    .track_scroll(state.query ? v.chatHitScroll : v.chatTreeScroll);
  frame.child(pane);
  if (state.loading) pane.child(small("読み込み中…"));
  if (state.query) {
    const hits = state.hits;
    if (!hits) return frame;
    if (!hits.chats.length && !hits.workers.length && !state.loading && !state.error)
      pane.child(small("一致する会話がありません。")).child(button("clear-no-results", "検索をクリア", () => clearChatSearch(v)));
    for (const [label,rows] of [["チャット",hits.chats],["Worker",hits.workers]]) {
      if (rows.length) pane.child(small(label).font_semibold());
      for (const c of rows) chatEntry(v, pane, state, c, cx);
    }
    if (hits.more) pane.child(small("ほか " + hits.more + " 件。検索語を追加してください。"));
    return frame;
  }
  if (!state.rows) return frame;
  const rows = foldRuns(orderChats(state.rows, state.bot), (chat) => {
    if (v.cid === chat.id) return true;
    const key = draftKey(v.host,v.data,chat);
    try { return key && !!localStorage.getItem(key); } catch { return true; }
  });
  const shown = pageSize(rows.length,state.limit);
  for (const {chat,older} of rows.slice(0,shown)) {
    chatEntry(v,pane,state,chat,cx);
    if (!older.length) continue;
    const all = [chat,...older], open = all.some((r) => state.runs.has(r.id));
    const unread = !open && older.some((r) => r.unread);
    pane.child(button("runs-" + chat.id,(open ? "⌄ " : "› ") + (unread ? "● " : "") + "以前の実行 " + older.length + " 件",
      () => { for (const row of all) open ? state.runs.delete(row.id) : state.runs.add(row.id); }));
    if (open) for (const row of older) chatEntry(v,pane,state,row,cx);
  }
  if (!rows.length || (rows.length === 1 && rows[0].chat.kind === "home" && !rows[0].chat.finishedTotal)) {
    pane.child(small("新規チャットやオートメーションの実行と、それぞれの Worker がここに表示されます。").px(8));
    const home = v.data.chats.find((c) => c.bot === state.bot && c.kind === "home" && !c.closed);
    if (!rows.length && home && !v.bot.paused && !state.loading && !state.error)
      pane.child(button("chat-open-home","ホームチャットを開く",(c) => v.openSidebarChat(c,home.id)));
  }
  const older = rows.slice(shown).reduce((n,r) => n + 1 + r.older.length,0);
  if (shown < rows.length) pane.child(button("older-chats","以前の会話を表示（" + older + "）",
    () => { state.limit += 8; }));
  if (state.limit > 8) pane.child(button("fewer-chats","表示を減らす",() => { state.limit = 8; }));
  return frame;
}

export function fileList(v, pane) {
  const state = v.browse?.bot === v.bot.id && v.browse?.destination === JSON.stringify(profileOrigin(v)) ? v.browse : null;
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
