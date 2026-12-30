import { openFolder, folderBadge } from "./folders.js";
import { openLan } from "./lan.js";
import { remoteFace } from "./remote-members.js";
import { groupFace } from "./groups.js";
import { firstBot, openNewMenu } from "./sidebar-menu.js";
import { openGitHub } from "./github.js";
import { openModSettings } from "./bot-settings.js";
import { hiddenHosts, optionButton, popped } from "./sidebar-options.js";
import { activityIndex, sections } from "./pins.js";
import { appearance } from "./display.js";
import { roster } from "./fleet.js";
import { div } from "gpui-kit";
import { agents, run, spaces, layout, layoutOptions, setShared } from "herdr";
import { status, termFor, stamp } from "./model.js";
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
  agentIcon,
  icon,
  statusColor,
  theme,
} from "./ui.js";

import {
  pinsFor,
  openFolderMenu,
  entry,
  beginRows,
  selectionBar,
  dragFolder,
  target,
  finishDrop,
} from "./selection.js";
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
    .child(small(c.kind === "worker" ? "↳" : c.kind === "home" ? "⌂" : "◌", statusColor(live?.status)));
  if (c.kind === "worker") {
    const bot = v.data.bots.find((b) => b.id === c.bot);
    const project = (bot?.project || c.cwd || "").split(/[\\/]/).filter(Boolean).pop();
    if (v.projectBadge && project)
      content.child(small(Array.from(project)[0]).px(3).rounded(4).bg(theme().raised).tooltip(project));
    if (v.agentIcon)
      content.child(agentIcon(c.agent || bot?.agent, 13).tooltip(c.agent || bot?.agent || "Agent"));
    content.child(clip((v.projectName && project ? project + " · " : "") + c.title));
    if (v.timestamp && (c.latest_at || c.created)) {
      const at = c.latest_at || c.created,
        min = Math.max(0, Math.floor((Date.now() - at) / 60000));
      content.child(
        small(
          min < 1
            ? "今"
            : min < 60
              ? min + "m"
              : min < 1440
                ? Math.floor(min / 60) + "h"
                : Math.floor(min / 1440) + "d",
        ).tooltip(new Date(at).toLocaleDateString() + " " + stamp(at)),
      );
    }
    if (v.status) content.child(small("●", statusColor(live?.status || (c.running ? "working" : "idle"))));
  } else content.child(clip(c.title));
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
  const folded = v.foldBots[bot.id];
  const parent = row(1)
    .flex_none()
    .child(
      entry(v, bot, home, "bot", header, v.bot?.id === bot.id && !v.room, labels[state], button)
        .flex_1()
        .min_w(0),
    )
    .child(
      button("fold-" + bot.id, small(folded ? "›" : "⌄"), () => {
        v.foldBots[bot.id] = !folded;
      })
        .px(4)
        .tooltip(bot.name + (folded ? " を展開" : " を折りたたむ")),
    );
  nav.child(parent);
  if (folded && !q) return;
  const shown = chats.filter(
    (c) =>
      (!c.closed || v.includeClosed || q) &&
      (!v.hideSleepingWorkers ||
        c.kind !== "worker" ||
        c.queued ||
        c.running ||
        c.unread ||
        termFor(c, v.terms)?.status === "working" ||
        q),
  );
  const descendants = new Map(),
    placed = new Set();
  for (const c of shown) {
    if (c.workerPlacement === "new-top-level") continue;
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
  for (const c of shown) if (!c.parent || c.workerPlacement === "new-top-level") renderChat(c, 0);
  // A closed or group parent can be outside this visible tree.
  for (const c of shown) if (!placed.has(c.id)) renderChat(c, 0);
  if (v.bot?.id === bot.id && !v.room) {
    nav.child(
      button("new-chat", "＋ 新しい会話", () => {
        if (v.rail) return v.openPanel("chat", home.id);
        v.beginChat();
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

export function sidebar(v, cx) {
  const t = theme(),
    i = v.inputs,
    d = v.data;
  beginRows(v);
  const options = appearance();
  const height = options.compact ? options.height : 0;
  const button = height
    ? (...args) =>
        defaultButton(...args)
          .py(0)
          .px(5)
          .h(height)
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
      id: "github",
      show: options.github,
      label:
        "GitHub" +
        (d.features?.github === false
          ? "　オフ"
          : (gh?.pending ? "　未処理 " + gh.pending : "") + (gh?.errors ? "　接続を確認" : "")),
      open: (cx) => openGitHub(v, cx),
    },
    {
      id: "auto",
      show: options.automations,
      label:
        "◷   オートメーション" +
        (d.features?.automations === false
          ? "　オフ"
          : d.unseenSuggestions
            ? "　" + d.unseenSuggestions
            : ""),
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
  const headButton = (...args) => button(...args).px(v.rail && v.width >= 315 ? 4 : 2);
  const settings = headButton("mods-settings", "Mods 設定", openModSettings);
  const local = v.fleet.panels.find((p) => p.host.primary);
  const lan = local?.data?.lan;
  const showInbox = (panel) => {
    if (!lan || (!v.host.primary && !lan.unread)) return;
    panel.child(
      button(
        "lan-mail",
        row(5).flex_1()
          .child(clip("LAN の依頼"))
          .child(small(lan.unread ? "未読 " + lan.unread : "›", lan.unread ? t.foreground : t.muted)),
        () => openLan(local, undefined, lan.unread === 1 ? lan.latest?.contact : undefined),
        lan.unread ? "selected" : "quiet",
      ).py(3),
    );
  };
  if (!options.bots || (d.features?.bots === false && !d.bots.some((b) => !b.archived))) {
    left.child(row().child(settings).child(fill()));
    showInbox(left);
    if (v.fleet.panels.length > 1)
      for (const [n, p] of v.fleet.panels.entries())
        left.child(
          button(
            "host-only-" + n,
            p.host.name,
            (c) => v.fleet.activate(p, c),
            p === v ? "selected" : "quiet",
          ),
        );
    return withShortcuts(left.child(fill()));
  }
  const botPanel = col(height ? 0 : 6)
    .flex_1()
    .min_h(0);
  const toggleSearch = () => {
    v.findOpen = !v.findOpen;
    v.revealed = null;
    if (!v.findOpen) i.find.set_value("");
    else {
      v.menu = false;
      v.botsFolded = false;
    }
  };
  const heading = row(v.rail ? 2 : 1)
    .flex_none()
    .flex_wrap()
    .child(
      headButton("bots-header", (v.botsFolded ? "› " : "⌄ ") + "Bots", () => {
        if (Date.now() > (v.noClick || 0)) v.botsFolded = !v.botsFolded;
      })
        .font_semibold()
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
    .child(settings);
  if (d.bots.some((b) => !b.archived)) {
    const needs = (d.approvals?.length || 0) + d.items.filter((x) =>
      x.state === "needs_you" && !(x.snoozed > Date.now())).length;
    heading.child(headButton("activity", row(2).child(icon("bell", 13))
      .when(needs > 0, (r) => r.child(small(String(needs), t.blocked))), (cx) => {
        if (v.rail) return v.openPanel("activity");
        v.openRequest(cx, { mode: "activity" });
      }).tooltip("アクティビティ").accessibility_label("アクティビティ"));
    const folded = d.bots.every((b) => b.archived || v.foldBots[b.id]);
    heading.child(
      headButton("fold-bots", folded ? "↕" : "⇅", () => {
        for (const b of d.bots) v.foldBots[b.id] = !folded;
      }).tooltip(folded ? "すべてのボットを展開" : "すべてのボットを折りたたむ"),
    );
  }
  heading
    .child(optionButton(v, headButton, openModSettings))
    .child(
      headButton("find-bots", "⌕", toggleSearch, v.findOpen ? "selected" : "quiet").tooltip("ボットを検索"),
    )
    .child(
      headButton("add-menu", "＋", () => {
        v.botsFolded = false;
        openNewMenu(v);
      }).tooltip("新規ボット、グループチャット、フォルダー"),
    );
  botPanel.child(heading);
  showInbox(botPanel);
  if (v.findOpen || i.find.value())
    botPanel.child(
      row(3)
        .flex_none()
        .child(
          field(i.find)
            .flex_1()
            .min_w(0)
            .h(height || 32)
            .bg(t.raised)
            .border_color(t.raised),
        )
        .child(
          button("clear-find", "×", () => {
            i.find.set_value("");
            v.findOpen = false;
            v.revealed = null;
          }),
        ),
    );
  if (v.multi || v.selectedRows.length) botPanel.child(selectionBar(v, button));
  const entries = scroll("nav")
    .gap(height ? 0 : 2)
    .track_scroll(v.navScroll);
  let index = 0;
  const nav = {
    height,
    button,
    child(element, chat) {
      entries.child(element);
      if (chat && chat === v.cid && v.revealed !== chat && !v.menu) {
        v.revealed = chat;
        v.navScroll.scroll_to_item(index);
      }
      index++;
      return this;
    },
  };
  if (v.fleet.panels.length > 1) {
    const query = i.find.value().trim().toLowerCase();
    const hidden = hiddenHosts(v);
    for (const [n, panel] of v.fleet.panels.entries()) {
      if (hidden.has(panel.host.key)) continue;
      if (panel === v && !v.offline) continue;
      const name = panel.host.name;
      const offline = panel.offline || !panel.ready;
      if (offline)
        nav.child(small(name + (panel.offline ? " · 切断" : " · 接続中")).tooltip(panel.error || name));
      else {
        const needs = panel.data.items.filter((x) => x.state === "needs_you").length;
        nav.child(
          button(
            "target-" + n,
            row()
              .flex_1()
              .child(clip(name))
              .child(small(needs ? "要対応 " + needs : "開く")),
            (cx) => v.fleet.activate(panel, cx),
            "raised",
          ),
        );
      }
      const rows = offline ? panel.savedRows : roster(panel.data);
      for (const [j, r] of rows.entries()) {
        if (query && !r.name.toLowerCase().includes(query) && !name.toLowerCase().includes(query)) continue;
        if (offline) nav.child(small((r.group ? "◎ " : "  ") + r.name).truncate());
        else {
          const content = row()
            .flex_1()
            .child(r.bot ? avatar(r.bot, height ? Math.min(height - 3, 24) : 24) : small("◎"))
            .child(clip(r.name));
          if (r.unread) content.child(small("●", t.accent));
          nav.child(
            button("other-" + n + "-" + j, content, (cx) => v.fleet.activate(panel, cx, r.chat)).tooltip(
              name,
            ),
          );
        }
      }
    }
    if (v.offline) return left.child(botPanel.child(entries));
    nav.child(line()).child(small(v.host.name));
  }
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
  if (noBots && !v.menu && d.features?.bots !== false) {
    const create = () => (v.rail ? v.openPanel("new") : v.createFrom("new"));
    nav.child(firstBot(v, cx, create));
  }
  if (d.features?.bots === false) nav.child(small("Bots はオフです。", t.muted));
  if (count)
    nav.child(
      button(
        "inbox",
        "要対応・自分の仕事　" + count,
        () => {
          if (v.rail) return v.openPanel("inbox");
          v.mode = "inbox";
          v.editorFocus.focus();
          v.panel = 1;
        },
        "raised",
      ),
    );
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
  const activity = activityIndex(d);
  const floating = popped(v);
  const outside = new Set(d.chats.filter((c) => floating.has(c.id)).map((c) => c.room || c.bot));
  const bots = d.bots.filter(
    (b) =>
      !b.archived &&
      (!v.hidePaused || !b.paused || q) &&
      (!outside.has(b.id) || q) &&
      (!v.hideSleeping ||
        activity.get(b.id)?.rank < 3 ||
        ["working", "needs_you", "queued"].includes(status(b, d, v.terms)) ||
        q) &&
      (!q ||
        (b.folder + " " + b.name).toLowerCase().includes(q) ||
        d.chats.some((c) => !c.room && c.bot === b.id && c.title.toLowerCase().includes(q))),
  );
  const pins = pinsFor(v);
  const groupRoots = new Set(d.rooms.filter((r) => !r.main).map((r) => r.id));
  const hiddenThreads = new Set(d.rooms.filter((r) => groupRoots.has(r.main)).map((r) => r.id));
  const matchedGroups = new Set(
    q ? d.rooms.filter((r) => r.main && r.name.toLowerCase().includes(q)).map((r) => r.main) : [],
  );
  const unread = new Set(d.chats.filter((c) => c.room && !c.closed && c.unread).map((c) => c.room));
  for (const r of d.rooms) if (r.main && unread.has(r.id)) unread.add(r.main);
  const layoutRows = sections(
    pins,
    bots,
    d.rooms.filter(
      (r) =>
        !hiddenThreads.has(r.id) &&
        (!outside.has(r.id) || q) &&
        (matchedGroups.has(r.id) || (r.name + " " + r.folder).toLowerCase().includes(q)),
    ),
    d.folders || [],
    q,
    v.sort,
    activity,
    d.sidebarLoose,
  );
  v.rootRows = layoutRows.root;
  if (layoutRows.hasPins)
    nav.child(
      button("toggle-pins", small((pins.folded && !q ? "›  " : "⌄  ") + "ピン留め").font_semibold(), () =>
        setShared(v.key("pins"), { ...pins, folded: !pins.folded }),
      ),
    );
  for (const { folder, ordered } of layoutRows.rows) {
    const count = folder
      ? d.items.filter(
          (x) => x.state === "needs_you" && ordered.some(({ x: b, bot }) => bot && b.id === x.bot),
        ).length
      : 0;
    const style = d.folderStyles?.find((x) => x.name === folder);
    if (folder)
      nav.child(
        dragFolder(
          v,
          row()
            .id("folder-row-" + folder)
            .on_mouse_down("right", (_, cx) => {
              cx.stop_propagation();
              openFolderMenu(v, folder);
            })
            .child(
              button(
                "folder-" + folder,
                row()
                  .flex_1()
                  .child(folderBadge(style, height ? Math.min(height - 2, 21) : 30))
                  .child(
                    height
                      ? clip(folder)
                      : col(1)
                          .flex_1()
                          .child(clip(folder))
                          .child(
                            small(
                              count
                                ? "要対応 " + count
                                : ordered.length
                                  ? ordered.length + " 件"
                                  : "ボット 0 件",
                            ),
                          ),
                  )
                  .child(small(v.fold[folder] ? "›" : "⌄")),
                () => {
                  if (Date.now() > (v.noClick || 0)) v.fold[folder] = !v.fold[folder];
                },
              ).flex_1(),
            )
            .child(button("manage-" + folder, "…", () => openFolderMenu(v, folder))),
          folder,
        ),
      );
    if (folder && v.fold[folder] && !q) continue;
    if (folder && !q && !ordered.length)
      nav.child(
        button("folder-add-" + folder, clip("＋　ボットやグループチャットを追加").text_size(12), () =>
          openFolder(v, "add", folder),
        ),
      );
    for (const { x: room, bot } of ordered) {
      if (bot) {
        botRows(v, nav, room, q);
        continue;
      }
      const seats = d.chats.filter(
        (c) => c.room === room.id && !c.closed && d.bots.some((b) => b.id === c.bot && !b.archived),
      );
      const participants = seats
        .sort((a, b) => a.seat - b.seat)
        .map((c) => d.bots.find((b) => b.id === c.bot))
        .concat((room.remoteMembers || []).map(remoteFace));
      const roomContent = row(7)
        .flex_1()
        .child(groupFace(participants, height ? Math.min(height - 2, 24) : 30));
      const roomTitle =
        (unread.has(room.id) && room.id !== v.parentRoom?.id ? "●  " : "") +
        (room.main ? "↳ " : "") +
        room.name +
        (room.muted ? "　◌" : "");
      roomContent.child(
        height
          ? clip(roomTitle)
          : col(1)
              .flex_1()
              .child(clip(roomTitle))
              .child(small(participants.map((b) => b.name).join("、")).truncate()),
      );
      const seat = seats.find((c) => !d.bots.find((b) => b.id === c.bot).paused) || seats[0];
      if (seat)
        nav.child(
          entry(v, room, seat, "room", roomContent, room.id === v.parentRoom?.id, "グループ", button),
          room.id === v.parentRoom?.id ? v.cid : null,
        );
    }
  }
  if (!v.botsFolded) botPanel.child(entries);
  if (v.dragRows?.showUnfiled)
    botPanel.child(
      target(
        v,
        row()
          .id("no-folder")
          .h(height || 32)
          .justify_center()
          .border_1()
          .border_color(t.border)
          .rounded(6)
          .child(small("フォルダーなし")),
        "",
      ),
    );
  left
    .id("bots-sections")
    .on_window_mouse_move((e, c) => {
      const drag = v.dragRows;
      if (!drag || drag.showUnfiled || drag.isFolder || e.pressed_button !== "left") return;
      if (
        Math.abs(e.position.y - drag.y) + Math.abs(e.position.x - drag.x) < 5 ||
        !drag.entries.some((x) => x.folder)
      )
        return;
      drag.showUnfiled = true;
      c.notify();
    })
    .on_window_mouse_up("left", (e, c) => {
      finishDrop(v, c);
      if (v.sectionDrag === undefined) return;
      const distance = e.position.y - v.sectionDrag;
      v.sectionDrag = undefined;
      if (Math.abs(distance) > 50) v.noClick = Date.now() + 300;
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
  return withShortcuts(
    left
      .child(v.projectsFirst ? project : botPanel)
      .child(grip)
      .child(v.projectsFirst ? botPanel : project),
  );
}
