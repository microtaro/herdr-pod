import { openGitHub } from "./github.js";
import { openModSettings } from "./bot-settings.js";
import { appearance } from "./display.js";
import { roster } from "./fleet.js";
import { div } from "gpui-kit";
import { agents, run, spaces, layout, layoutOptions, setShared } from "herdr";
import { status, termFor } from "./model.js";
import {
  col,
  row,
  fill,
  title,
  small,
  clip,
  button as defaultButton,
  field,
  line,
  scroll,
  avatar,
  statusColor,
  theme,
} from "./ui.js";

import { stylePicker, entry, beginRows, selectionBar, dragFolder, target, finishDrop } from "./selection.js";
const labels = {
  paused: "一時停止中",
  working: "作業中",
  needs_you: "要対応",
  quota: "利用上限",
  failed: "実行失敗",
  stopped: "停止済み",
  missing: "接続を確認",
  queued: "送信待ち",
};

function chatRow(v, c, level, button) {
  const live = termFor(c, v.terms);
  const content = row()
    .flex_1()
    .pl(c.kind === "worker" ? 6 + 16 * Math.max(1, level) : 6)
    .child(small(c.kind === "worker" ? "↳" : c.kind === "home" ? "⌂" : "◌", statusColor(live?.status)))
    .child(clip(c.title));
  if (c.unread && c.id !== v.cid) content.child(small("●", theme().accent));
  if (c.last_delivery === "failed") content.child(small("!", theme().blocked));
  if (c.closed) content.child(small("閉"));
  return button("chat-" + c.id, content, (cx) => v.select(cx, c.id), v.cid === c.id ? "selected" : "quiet");
}

function botRows(v, nav, bot, q) {
  const { button, height } = nav;
  const data = v.data,
    state = status(bot, data, v.terms);
  const chats = data.chats.filter((c) => c.bot === bot.id && !c.room);
  const home = chats.find((c) => c.kind === "home");
  const header = row(height ? 5 : 8)
    .flex_1()
    .child(avatar(bot, height ? Math.min(height - 3, 24) : 30))
    .child(
      (height ? row(4) : col(1))
        .flex_1()
        .child(clip(bot.name).font_semibold())
        .when(!!labels[state], (el) => el.child(small(labels[state], statusColor(state)).flex_none())),
    )
    .child(small(bot.muted ? "◌" : "●", statusColor(state)));
  nav.child(entry(v, bot, home, "bot", header, v.bot?.id === bot.id && !v.room, labels[state], button));
  if ((v.bot?.id !== bot.id || v.room) && !q) return;
  const shown = chats.filter((c) => !c.closed || v.includeClosed || q);
  const descendants = new Map(),
    placed = new Set();
  for (const c of shown) {
    if (!descendants.has(c.parent)) descendants.set(c.parent, []);
    descendants.get(c.parent).push(c);
  }
  function renderChat(c, level) {
    if (placed.has(c.id)) return;
    placed.add(c.id);
    nav.child(chatRow(v, c, level, button), c.id);
    const w = data.workspaces?.find((w) => w.chat === c.id && w.space);
    const sp = w && spaces().find((s) => v.matchesSpace(s) && s.id === v.spaceId(w.space));
    if (sp) {
      nav.child(
        button("workspace-" + w.chat, clip("▣  " + sp.name), () =>
          run("space.select", { id: sp.id }),
        ).tooltip(w.folder),
      );
      for (const a of agents().filter((a) => a.space === sp.id)) {
        nav.child(
          button("agent-" + w.chat + a.address, clip("↳ " + (a.app || a.tab_name) + "　" + a.status), () => {
            run("space.select", { id: sp.id });
            run("tab.select", { id: a.tab });
          }).tooltip(a.title || a.address),
        );
      }
    }
    for (const worker of descendants.get(c.id) || []) renderChat(worker, level + 1);
  }
  for (const c of shown) if (!c.parent) renderChat(c, 0);
  // A closed or group parent can be outside this visible tree.
  for (const c of shown) if (!placed.has(c.id)) renderChat(c, 0);
  if (v.bot?.id === bot.id && !v.room) {
    nav.child(
      button("new-chat", "＋ 新しい会話", () => {
        if (v.rail) return v.openPanel("chat", home.id);
        v.nextAgent = "";
        v.takeFolder = "";
        v.takeFrom = null;
        v.takeHome = false;
        v.takeSpace = "";
        v.inputs.chatModel.set_value("");
        v.openModels = null;
        v.inputs.takeover.set_value("");
        v.mode = "chat";
        v.panel = 1;
        v.inputs.title.set_value("");
      }),
    );
    if (chats.some((c) => c.closed))
      nav.child(
        button("closed", v.includeClosed ? "閉じた会話を隠す" : "閉じた会話を表示", () => {
          v.includeClosed = !v.includeClosed;
        }),
      );
  }
}

function column(tree) {
  return tree?.children?.find((c) => c.id === "sidebar")?.children?.find((c) => c.id === "sidebar-lists");
}
export function embedded() {
  if (layoutOptions().pod_show_mods === false) return false;
  const rail = column(layout())?.children?.find((b) => b.id === "bots-list");
  return rail?.content?.mod === "bots" && rail.content.props?.rail;
}
function swapRail() {
  const tree = layout();
  const lists = column(tree);
  if (lists?.children?.length !== 2 || !embedded()) return;
  lists.children.reverse();
  run("layout.set", { layout: tree });
}

export function sidebar(v) {
  const t = theme(),
    i = v.inputs,
    d = v.data;
  beginRows(v);
  const options = appearance();
  const height = options.compact ? options.height : 0;
  const button = height
    ? (...args) => defaultButton(...args).py(0).px(5).h(height)
    : defaultButton;
  const isFirst = v.rail && column(layout())?.children?.[0]?.id === "bots-list";
  const left = col(height ? 0 : 7)
    .px(height ? 8 : 10)
    .py(height ? 4 : 10)
    .bg(t.chrome)
    .border_r_1()
    .border_color(t.border);
  if (v.rail) left.w_full().flex_1();
  else left.w(v.width < 780 ? v.width : v.width >= 1120 ? 260 : 210);
  const gh = d.github;
  const shortcuts = [
    {
      id: "github", show: options.github,
      label: "GitHub" + (d.features?.github === false ? "　オフ" :
        (gh?.pending ? "　未処理 " + gh.pending : "") + (gh?.errors ? "　接続を確認" : "")),
      open: (cx) => openGitHub(v, cx),
    },
    {
      id: "auto", show: options.automations,
      label: "◷   オートメーション" + (d.features?.automations === false ? "　オフ" :
        d.unseenSuggestions ? "　" + d.unseenSuggestions : ""),
      open: () => {
        if (v.rail) return v.openPanel("auto");
        v.menu = false;
        v.mode = "auto";
        v.panel = 1;
      },
    },
  ];
  function withShortcuts(list) {
    if (shortcuts.some((s) => s.show)) list.child(line());
    for (const s of shortcuts) {
      if (!s.show) continue;
      list.child(button(s.id, s.label, s.open));
    }
    return list;
  }
  const headButton = (...args) => button(...args).px(4);
  const settings = headButton("mods-settings", "Mods 設定", openModSettings);
  if (!options.bots) {
    left.child(row().child(settings).child(fill()));
    if (v.fleet.panels.length > 1)
      for (const [n, p] of v.fleet.panels.entries())
        left.child(button("host-only-" + n, p.host.name, (c) => v.fleet.activate(p, c),
          p === v ? "selected" : "quiet"));
    return withShortcuts(left.child(fill()));
  }
  const botPanel = col(height ? 0 : 6).flex_1().min_h(0);
  left.child(
    row(3)
      .flex_none()
      .child(field(i.find).flex_1().h(height || 32).bg(t.raised).border_color(t.raised))
      .when(!!i.find.value(), (e) =>
        e.child(
          button("clear-find", "✕", () => {
            i.find.set_value("");
            v.revealed = null;
          }),
        ),
      ),
  );
  botPanel.child(
    row(2).flex_none().flex_wrap()
      .child(
        (height ? div().font_semibold().text_size(13).child("Bots") : title("Bots"))
          .id("bots-header")
          .on_mouse_down("left", (e) => {
            v.sectionDrag = e.position.y;
          }),
      )
      .when(v.rail, (e) =>
        e.child(
          headButton("swap-layout", isFirst ? "↓" : "↑", swapRail).tooltip("Spaces・Agents と上下を入れ替える"),
        ),
      )
      .child(fill())
      .child(settings)
      .child(
        headButton("select-rows", v.multi ? "完了" : "☑", () => {
          v.multi = !v.multi;
          v.selectedRows = [];
        }).tooltip("複数選択"),
      )
      .child(
        headButton("sort", v.sort ? "名前順" : "標準順", () => {
          v.sort = !v.sort;
        }),
      )
      .child(
        headButton("add-menu", "＋", () => {
          v.menu = !v.menu;
          v.health = null;
          v.revealed = null;
          if (v.menu) v.navScroll.scroll_to_item(0);
        }),
      ),
  );
  if (v.multi || v.selectedRows.length) botPanel.child(selectionBar(v, button));
  const entries = scroll("nav").gap(height ? 0 : 2).track_scroll(v.navScroll);
  let index = 0;
  const nav = {
    height,
    button,
    child(element, chat) {
      entries.child(element);
      if (chat && chat === v.cid && v.revealed !== chat && !v.menu && v.oldFolder === undefined) {
        v.revealed = chat;
        v.navScroll.scroll_to_item(index);
      }
      index++;
      return this;
    },
  };
  function editFolder(old) {
    i.folderName.set_value(old);
    const existing = d.folderStyles?.find((x) => x.name === old);
    v.folderIcon = existing?.icon || "▰";
    v.folderColor = existing?.color || "";
    v.oldFolder = old;
    v.navScroll.scroll_to_item(0);
    v.menu = false;
  }
  if (v.fleet.panels.length > 1) {
    const query = i.find.value().trim().toLowerCase();
    for (const [n, panel] of v.fleet.panels.entries()) {
      if (panel === v && !v.offline) continue;
      const name = panel.host.name;
      const offline = panel.offline || !panel.ready;
      if (offline) nav.child(small(name + (panel.offline ? " · 切断" : " · 接続中")).tooltip(panel.error || name));
      else {
        const needs = panel.data.items.filter((x) => x.state === "needs_you").length;
        nav.child(button("target-" + n, row().flex_1().child(clip(name)).child(small(needs ? "要対応 " + needs : "開く")),
          (cx) => v.fleet.activate(panel, cx), "raised"));
      }
      const rows = offline ? panel.savedRows : roster(panel.data);
      for (const [j, r] of rows.entries()) {
        if (query && !r.name.toLowerCase().includes(query) && !name.toLowerCase().includes(query)) continue;
        if (offline) nav.child(small((r.group ? "◎ " : "  ") + r.name).truncate());
        else {
          const content = row().flex_1().child(r.bot ? avatar(r.bot, height ? Math.min(height - 3, 24) : 24) : small("◎")).child(clip(r.name));
          if (r.unread) content.child(small("●", t.accent));
          nav.child(button("other-" + n + "-" + j, content, (cx) => v.fleet.activate(panel, cx, r.chat)).tooltip(name));
        }
      }
    }
    if (v.offline) return left.child(botPanel.child(entries));
    nav.child(line()).child(small(v.host.name));
  }
  if (v.oldFolder !== undefined)
    nav.child(
      col(4)
        .flex_none()
        .child(field(i.folderName))
        .child(stylePicker(v))
        .child(
          row()
            .flex_wrap()
            .child(
              button("cancel-folder", "戻る", () => {
                v.oldFolder = undefined;
              }),
            )
            .child(
              button(
                "save-folder",
                "保存",
                (cx) => {
                  const name = i.folderName.value().trim();
                  if (!name) {
                    v.error = "フォルダー名を入力してください。";
                    return;
                  }
                  v.request(
                    cx,
                    "folder.save",
                    { old: v.oldFolder, name, icon: v.folderIcon, color: v.folderColor },
                    () => {
                      v.oldFolder = undefined;
                    },
                  );
                },
                "primary",
              ),
            )
            .when(!!v.oldFolder, (e) =>
              e.child(
                button(
                  "remove-folder",
                  "削除",
                  (cx) => {
                    v.confirmAction(
                      cx,
                      "folder.save",
                      { old: v.oldFolder, name: "" },
                      "フォルダーを削除しますか？ 中のボットと会話は残ります。",
                    );
                    v.oldFolder = undefined;
                  },
                  "warn",
                ),
              ),
            ),
        ),
    );
  if (d.approvals?.length) {
    for (const a of d.approvals) {
      const target = d.chats.find((c) => c.id === a.chat);
      const who = d.bots.find((b) => b.id === target?.bot);
      nav.child(
        button(
          "permit-" + a.id,
          clip("要確認　" + who?.name + " · " + target?.title),
          (cx) => v.select(cx, a.chat),
          "warn",
        ),
      );
    }
  }
  const count = d.items.filter(
    (x) =>
      (x.state === "needs_you" || (x.personal && !["done", "canceled"].includes(x.state))) &&
      x.seen < x.updated,
  ).length;
  const noBots = !d.bots.some((b) => !b.archived);
  if (noBots && !v.menu)
    nav.child(button("first-bot", "＋ 新規ボット", () => (v.rail ? v.openPanel("new") : v.edit(null))));
  if (d.features?.bots === false) nav.child(small("Bots はオフです。", t.muted));
  if (v.menu && v.cid)
    nav.child(
      button("records", "記憶・連絡・履歴", (cx) => {
        if (v.rail) return v.openPanel("records");
        v.openRecords(cx, "memory");
      }),
    );
  if (v.menu || count)
    nav.child(
      button(
        "inbox",
        "要対応・自分の仕事" + (count ? "　" + count : ""),
        () => {
          if (v.rail) return v.openPanel("inbox");
          v.mode = "inbox";
          v.panel = 1;
        },
        count ? "raised" : "quiet",
      ),
    );
  if (v.menu) {
    nav
      .child(button("folder-add", "＋ 新規フォルダー", () => editFolder("")))
      .child(button("create", "＋ 新規ボット", () => (v.rail ? v.openPanel("new") : v.edit(null))))
      .child(
        button("new-room", "＋ グループチャット", () => {
          if (v.rail) return v.openPanel("room");
          v.mode = "room";
          v.roomAction = "room.create";
          v.replyMode = "mention";
          v.panel = 1;
          v.members = [];
          v.menu = false;
          i.folder.set_value("");
          i.title.set_value("");
        }),
      );
    if (v.cid)
      nav.child(
        button("mark-unread", "この会話を未読にする", (cx) => {
          v.menu = false;
          setShared(v.key("unread"), v.cid);
          v.request(cx, "chat.unseen", { chat: v.cid });
        }),
      );
    const check = v.health;
    const h = check?.info;
    const label = !check ? "実行環境を確認" : h || check.error ? "確認結果を閉じる" : "確認中…　閉じる";
    nav.child(button("doctor", label, (cx) => v.diagnose(cx), check ? "selected" : "quiet"));
    if (check) {
      botPanel.track_focus(v.healthFocus).on_key_down((event, cx) => {
        if (event.keystroke !== "escape") return;
        v.health = null;
        cx.stop_propagation();
        cx.notify();
      });
      if (check.error) nav.child(small(check.error, t.blocked).truncate().tooltip(check.error));
    }
    if (h) {
      nav.child(
        small(
          "hc " + h.version + " · " + (h.same === null ? v.host.name : h.same ? "接続先が一致" : "接続先が違います"),
          h.same === false ? t.blocked : t.done,
        ),
      );
      for (const [name, path] of Object.entries(h.paths))
        nav.child(
          small(name + "  " + (path || "見つかりません"))
            .truncate()
            .tooltip(path || name),
        );
      nav.child(small(h.root).truncate().tooltip(h.root));
      nav.child(button("doctor-close", "確認結果を閉じる", () => { v.health = null; }));
    }
    if (d.bots.some((b) => b.archived)) {
      for (const b of d.bots.filter((b) => b.archived))
        nav.child(button("restore-" + b.id, clip(b.name + " を戻す"), (cx) => v.toggle(cx, b, "archived")));
    }
  }
  const q = i.find.value().trim().toLowerCase();
  if (q) {
    nav.child(
      button(
        "search-all",
        "発言を検索",
        (cx) =>
          v.request(cx, "search", { query: q }, (r) => {
            v.query = q;
            v.results = r.hits;
            v.nextResult = r.next;
          }),
        "raised",
      ),
    );
    if (q === v.query) {
      nav.child(small(v.results.length + " 件を表示"));
      for (const hit of v.results)
        nav.child(
          defaultButton(
            "hit-" + hit.id,
            col(2)
              .flex_1()
              .child(small(hit.name + " / " + hit.title).truncate())
              .child(clip(hit.excerpt)),
            (cx) => {
              i.find.set_value("");
              if (v.rail) return v.openPanel("home", hit.chat, hit.id + 1);
              v.select(cx, hit.chat);
              v.page = hit.id + 1;
              v.reload(cx);
            },
          ),
        );
      if (v.nextResult)
        nav.child(
          button(
            "more-search",
            "さらに前の発言",
            (cx) =>
              v.request(cx, "search", { query: q, before: v.nextResult }, (r) => {
                v.results = v.results.concat(r.hits);
                v.nextResult = r.next;
              }),
            "raised",
          ),
        );
    }
  }
  const bots = d.bots.filter(
    (b) =>
      !b.archived &&
      (!v.hidePaused || !b.paused) &&
      (!q ||
        (b.folder + " " + b.name).toLowerCase().includes(q) ||
        d.chats.some((c) => !c.room && c.bot === b.id && c.title.toLowerCase().includes(q))),
  );
  if (v.sort) bots.sort((a, b) => a.name.localeCompare(b.name));
  for (const folder of ["", ...(d.folders || [])]) {
    const group = bots.filter((b) => b.folder === folder);
    const rooms = d.rooms.filter(
      (r) => r.folder === folder && (r.name + " " + r.folder).toLowerCase().includes(q),
    );
    if (q && !group.length && !rooms.length) continue;
    const count = d.items.filter((x) => x.state === "needs_you" && group.some((b) => b.id === x.bot)).length;
    const style = d.folderStyles?.find((x) => x.name === folder);
    if (!folder && d.folders?.length)
      nav.child(target(v, row().id("no-folder").when(!!height, el => el.h(height)).py(2).child(small("フォルダーなし")).child(fill()), ""));
    if (folder)
      nav.child(
        dragFolder(
          v,
          row()
            .id("folder-row-" + folder)
            .child(
              button(
                "folder-" + folder,
                row()
                  .flex_1()
                  .child(small(style?.icon || "▰", style?.color || t.muted))
                  .child(clip((v.fold[folder] ? "▸  " : "▾  ") + folder))
                  .child(small(count ? "要対応 " + count : group.length + rooms.length)),
                () => {
                  if (Date.now() > (v.noClick || 0)) v.fold[folder] = !v.fold[folder];
                },
              ).flex_1(),
            )
            .child(button("manage-" + folder, "…", () => editFolder(folder))),
          folder,
        ),
      );
    if (folder && v.fold[folder] && !q) continue;
    const ordered = [...group.map((x) => ({ x, bot: true })), ...rooms.map((x) => ({ x, bot: false }))];
    ordered.sort((a, b) =>
      v.sort
        ? a.x.name.localeCompare(b.x.name)
        : a.x.position - b.x.position || a.x.created - b.x.created || a.x.id.localeCompare(b.x.id),
    );
    for (const { x: room, bot } of ordered) {
      if (bot) {
        botRows(v, nav, room, q);
        continue;
      }
      const seats = d.chats.filter(
        (c) => c.room === room.id && !c.closed && d.bots.some((b) => b.id === c.bot && !b.archived),
      );
      const seat = seats.find((c) => !d.bots.find((b) => b.id === c.bot).paused) || seats[0];
      if (seat)
        nav.child(
          entry(
            v,
            room,
            seat,
            "room",
            clip(
              (seats.some((c) => c.unread) && room.id !== v.room?.id ? "●  " : "◎  ") +
                (room.main ? "↳ " : "") +
                room.name +
                (room.muted ? "　◌" : ""),
            ),
            room.id === v.chat?.room,
            "グループ",
            button,
          ),
          room.id === v.chat?.room ? v.cid : null,
        );
    }
  }
  if (d.bots.some((b) => b.paused))
    nav.child(
      button("hide", small(v.hidePaused ? "一時停止中も表示" : "一時停止中を隠す"), () => {
        v.hidePaused = !v.hidePaused;
      }),
    );
  botPanel.child(entries);
  left.id("bots-sections").on_window_mouse_up("left", (e, c) => {
    finishDrop(v, c);
    if (v.sectionDrag === undefined) return;
    const distance = e.position.y - v.sectionDrag;
    v.sectionDrag = undefined;
    if (v.rail) {
      if ((isFirst ? distance : -distance) > 50) swapRail();
    } else if ((v.projectsFirst ? -distance : distance) > 50) {
      v.projectsFirst = !v.projectsFirst;
      localStorage.setItem("projectsFirst", v.projectsFirst ? "yes" : "no");
    }
  });
  if (v.rail) return withShortcuts(left.child(botPanel));
  const available = Math.max(180, v.height - 136);
  const projectHeight = Math.max(74, Math.min(available - 98, available * v.projectSize));
  const project = col(3).flex_none().h(projectHeight);
  const projectList = scroll("projects").gap(height ? 0 : 1);
  const flip = () => {
    v.projectsFirst = !v.projectsFirst;
    localStorage.setItem("projectsFirst", v.projectsFirst ? "yes" : "no");
  };
  project.child(
    row(3)
      .child(clip("プロジェクト").font_semibold())
      .child(button("swap", v.projectsFirst ? "↓" : "↑", flip).tooltip("Bots と上下を入れ替える")),
  );
  for (const s of spaces().filter((s) => s.name.toLowerCase().includes(q))) {
    projectList.child(
      button("space-" + s.id, row().flex_1().child(small("▤", t.accent)).child(clip(s.name)), () =>
        run("space.select", { id: s.id }),
      ),
    );
  }
  project.child(projectList);
  const grip = col(0)
    .id("bots-divider")
    .h(9)
    .flex_none()
    .justify_center()
    .cursor_row_resize()
    .on_mouse_down("left", (e, cx) => {
      if (e.click_count === 2) {
        v.projectSize = 0.29;
        localStorage.setItem("projectSize", String(v.projectSize));
        cx.notify();
      } else v.divider = { y: e.position.y, h: projectHeight };
    })
    .child(line());
  left
    .id("bots-navigation")
    .on_window_mouse_move((e, cx) => {
      if (!v.divider || e.pressed_button !== "left") return;
      const h = v.divider.h + (v.projectsFirst ? 1 : -1) * (e.position.y - v.divider.y);
      v.projectSize = Math.max(0.12, Math.min(0.8, h / available));
      cx.notify();
    })
    .on_window_mouse_up("left", () => {
      if (v.divider) localStorage.setItem("projectSize", String(v.projectSize));
      v.divider = null;
    });
  return withShortcuts(left
    .child(v.projectsFirst ? project : botPanel)
    .child(grip)
    .child(v.projectsFirst ? botPanel : project));
}
