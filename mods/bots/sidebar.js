import { projectSettings } from "./project-admission.js";
import { beginTransfer } from "./project-transfer.js";
import { openFolder, folderBadge } from "./folders.js";
import { openLan } from "./lan.js";
import { remoteFace } from "./remote-members.js";
import { groupFace } from "./groups.js";
import { firstBot, openNewMenu } from "./sidebar-menu.js";
import { openGitHub } from "./github.js";
import { introPlan, syncWorkIntro } from "./work-intro.js";
import { openModSettings } from "./bot-settings.js";
import { hiddenHosts, optionButton, popped, sidebarView, pruneHostScope, adoptSidebarView } from "./sidebar-options.js";
import { activityByRow, arrangeRows, displayRows, sidebarRows } from "./sidebar-list.js";
import { rowKey } from "./sidebar-order.js";
import { sidebarChatContent, sidebarChatLabel, sidebarChatLine, sidebarRowAction, sidebarRowBody, sidebarRowDot,
  sidebarRowSlot } from "./sidebar-row.js";
import { appearance } from "./display.js";
import { div } from "gpui-kit";
import { agents, focused, openOverlay, panes, run, spaces, layout, layoutOptions, shared, setShared, window } from "herdr";
import { nonce, status, termFor, stamp } from "./model.js";
import {
  activeSidebarWorkspace, chatTree, groupSidebarWorkspaces, keepWorkspacePage, sidebarFoldTargets, sidebarKey, sidebarRowPress,
  splitOlderChats, workspaceActivity,
} from "./sidebar-nav.js";
import {
  chooseRevealRow, clearSidebarReveal, cycleHomeKey, cycleRows, faceRows, frontSidebarRow, nextCycleRow, palettePickCurrent,
  paletteWait, projectCandidates, revealDisplayDeadline, revealKeys, revealRequestCurrent, revealWait, scopedSidebarRows,
  searchHitTarget, sidebarCycleSurface,
} from "./sidebar-reveal.js";
import {
  col,
  card,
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
  setPins,
  migratePins,
  readFolderFolds,
  setFolderFold,
  clearSelection,
  listState,
  dragMove,
  manualUndo,
  runSidebarMenu,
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

export const sidebarPaletteResult = "bots.sidebarPaletteResult";
export const sidebarOpened = "bots.sidebarOpened";
export const sidebarIntent = "bots.sidebarIntent";
export const sidebarFrontKey = (pane) => "bots.sidebarFront:" + pane;

function front(v) {
  const focus = focused();
  const pane = panes().find((p) => p.pane === focus?.pane && p.tab === focus.tab && p.mod === "bots");
  const recorded = pane && shared(sidebarFrontKey(pane.pane));
  const chat = v.tabs || v.fleet.pane && v.fleet.pane === focus?.pane ? v.sidebarFront() :
    recorded?.tab === focus?.tab && recorded?.space === focus?.space
    ? recorded?.chat : null;
  return { chat, source: sidebarKey(focus?.space, focus?.tab, focus?.pane, chat?.scope, chat?.chat) };
}

function paneFocusKey() {
  const pane = focused();
  return pane?.pane && sidebarKey(pane.space, pane.tab, pane.pane);
}

function sidebarSource(row) {
  return sidebarKey(row.host, row.environment, row.root);
}

function closeSearch(v) {
  v.findOpen = false;
  v.inputs.find.set_value("");
  const list = listState(v);
  list.searchChange = (list.searchChange || 0) + 1;
  list.messages = null;
  list.receivingSearch = null;
}

export function sidebarOpenEffect(panel, kind, id) {
  const v = panel.fleet.active;
  const list = panel.fleet.sidebarList;
  if (!list?.query || list.viewport !== v) return null;
  const key = rowKey(panel.host.key, kind, id);
  const ticket = { owner: panel.fleet.sidebarOwner, key, ref: nonce(), search: true };
  list.receivingSearch = { ...ticket, change: list.searchChange,
    focus: v.fleet.panels.some((p) => p.findFocused) || list.focus.get(key)?.is_focused() };
  return ticket;
}

function revealPath(v, row, pins, detailed) {
  const directPin = pins.keys.includes(row.key);
  const folderPin = row.folder && pins.keys.includes(rowKey(row.host, "folder", row.folder));
  if ((directPin || folderPin) && pins.folded) setPins(v, { ...pins, folded: false });
  if (row.folder && !directPin && row.panel.fold[row.folder]) setFolderFold(row.panel, row.folder, false);
  if (detailed && row.kind === "bot" && row.panel.foldBots[row.id]) row.panel.setSidebarBotFold(row.id, false);
}

function requestReveal(v, cx, target, options = {}) {
  const list = listState(v);
  const { row } = target;
  const request = { ...options, token: nonce(), until: (options.started ?? Date.now()) + (options.palette ? paletteWait : revealWait),
    owner: sidebarSource(row), key: row.key, chat: null, workspace: null };
  if (Date.now() >= request.until) return;
  list.reveal = request;
  list.revealFlash = null;
  if (!options.keepFolds && !options.palette) v.botsFolded = false;
  cx.notify();
  cx.spawn(async (c) => {
    const ownerDeadline = Date.now() + 650;
    const ownedChats = new Set([target.chat, ...row.related.filter((chat) => !chat.closed).map((chat) => chat.id)]);
    let last = null, planned = false, shownUntil = null, loadedChat = false;
    while (true) {
      // GPUI consumes the scroll request after layout. The row map can change
      // when the parent opens or the host's conversation data arrives.
      await c.sleep(32);
      const shown = list.surface?.normalRows.find((entry) => entry.key === request.key);
      const now = Date.now();
      if (v.closed || list.viewport !== v || !shown || sidebarSource(shown) !== request.owner ||
          list.query || v.botsFolded && !v.tabs || request.stamp && shared(sidebarIntent) !== request.stamp ||
          !revealRequestCurrent(request, {
            token: list.reveal?.token, source: request.source && front(v).source,
          }, now)) break;
      if (request.pane && request.pane !== paneFocusKey()) {
        if (request.palette && !planned) continue;
        break;
      }
      if (target.workspace && !shown.panel.data.workspaces?.some((work) => work.bot === shown.id &&
          work.chat === target.chat && work.space === target.workspace)) break;
      if (!planned) {
        const ownership = options.checkWindow && shown.writable
          ? row.panel.sidebarRevealOwnership(c, (id) => ownedChats.has(id), ownerDeadline) : "free";
        if (ownership === "pending") continue;
        if (shown.writable && !options.keepFolds && ownership === "free") {
          request.chat = target.chat;
          request.workspace = target.workspace;
        }
        if (!options.keepFolds) {
          revealPath(v, shown, pinsFor(v), !!request.chat);
          if (request.workspace) row.panel.setSidebarChatOpen(row.id, request.chat, true);
        }
        planned = true;
        c.notify();
        continue;
      }
      if (!shown.writable && request.chat) {
        request.chat = request.workspace = null;
        shownUntil = null;
        c.notify();
        continue;
      }
      if (request.chat) {
        const available = shown.panel.data.chats.find((chat) => chat.id === request.chat);
        if (available?.closed || (!available && loadedChat)) break;
        loadedChat = !!available;
      }
      const keys = revealKeys(row.host, row.kind, row.id, request.chat, request.workspace);
      const key = chooseRevealRow(keys, list.renderedRows);
      const index = list.renderedRows.get(key);
      if (key && (last?.key !== key || last.index !== index)) {
        last = { key, index };
        v.fleet.panels[0].navScroll.scroll_to_item(index);
        if (request.highlight) list.revealFlash = { key, token: request.token };
        c.notify();
      }
      shownUntil = revealDisplayDeadline(key, keys.at(-1), shownUntil, now, request.highlight);
      if (shownUntil !== null && now >= shownUntil) break;
    }
    if (clearSidebarReveal(list, request) && !v.closed) c.notify();
  });
}

function revealCurrent(v, cx) {
  const list = listState(v);
  const surface = list.surface;
  if (!surface) return;
  const current = front(v);
  const target = frontSidebarRow(current.chat, spaces().find((space) => space.active),
    surface.catalog, surface.projectsShown);
  if (!target) return;
  if (target.project) {
    const index = list.projectRows?.get(target.project);
    if (index !== undefined) v.projectScroll.scroll_to_item(index);
    return;
  }
  const row = surface.normalRows.find((entry) => entry.key === target.row.key);
  if (!row) return;
  closeSearch(v);
  if (!v.rail && v.narrow) v.panel = 0;
  requestReveal(v, cx, { ...target, row }, { source: current.source, highlight: true, checkWindow: !v.tabs });
}

function openPalette(v, cx) {
  const list = listState(v);
  const ticket = { owner: v.fleet.sidebarOwner, ref: nonce(), stamp: v.cancelSidebarOpen(), pane: paneFocusKey() };
  list.palette = ticket;
  clearSidebarReveal(list);
  cx.notify();
  const rows = sidebarRows(v.fleet.panels).rows.filter((r) => r.writable && r.home).map((r) => ({
    key: r.key, source: sidebarSource(r), name: r.name, host: r.panel.host.name, kind: r.kind,
  }));
  openOverlay({ kind: "dialog", mod: "bots", width: 460, height: 420,
    props: { sidebarPicker: { ...ticket, rows } } });
}

function cycle(v, cx, direction) {
  const list = listState(v);
  const s = sidebarCycleSurface(list, v);
  if (!s) return;
  const all = cycleRows(list.visible, s.projects, s.projectsFirst, !v.botsFolded && !list.query);
  const frontChat = front(v).chat;
  const row = frontChat && list.visible.find((x) => x.host === frontChat.host &&
    x.kind === frontChat.kind && x.id === frontChat.id && x.panel.sidebarScope === frontChat.scope);
  const currentHome = row?.kind === "bot" && row.home && cycleHomeKey(row, s.projects);
  const active = spaces().find((space) => space.active);
  const activeProject = s.projects.find((x) => x.space.id === active?.id);
  const current = currentHome || activeProject?.key;
  const next = nextCycleRow(all, current, direction);
  if (!next || next.key === current) return;
  if (next.space) {
    v.cancelSidebarOpen();
    run("space.select", { id: next.space.id });
    const index = list.projectRows.get(next.space.id);
    if (index !== undefined) v.projectScroll.scroll_to_item(index);
    return;
  }
  const owner = next.row;
  if (owner.panel.sidebarScope && owner.environment === owner.panel.data.environmentId && owner.root === owner.panel.data.root) {
    const effect = { owner: v.fleet.sidebarOwner, key: owner.key, ref: nonce(), cycle: true };
    list.cycle = effect;
    owner.panel.openSidebarRow(cx, owner.kind, owner.x, owner.home, effect);
  }
}

export function sidebarCommand(v, command, cx) {
  if (!v || v.closed || v.nav || v.tabs || v.confirm || v.fleet.settings || v.document ||
      !v.rail && (embedded() || focused()?.pane !== v.fleet.pane)) return;
  if (command === "sidebar-palette") return openPalette(v, cx);
  if (!listState(v).surface) return;
  if (command === "sidebar-reveal-current") revealCurrent(v, cx);
  if (command === "sidebar-previous") cycle(v, cx, -1);
  if (command === "sidebar-next") cycle(v, cx, 1);
}

export function receiveSidebarEffects(v, cx) {
  const list = v.fleet.sidebarList;
  if (!list || v.tabs || v.nav || v.document || v.fleet.settings) return;
  const result = shared(sidebarPaletteResult);
  const ticket = list.palette;
  const opened = shared(sidebarOpened);
  const search = list.receivingSearch;
  const cycle = list.cycle;
  const palettePick = result && ticket && result.owner === ticket.owner && result.ref === ticket.ref && !ticket.used;
  const openEffect = opened && opened.owner === v.fleet.sidebarOwner && opened.ref !== list.opened &&
    (opened.ref === search?.ref || opened.ref === ticket?.ref || opened.ref === cycle?.ref);
  if ((!palettePick && !openEffect) || list.receivingEffects) return;
  list.receivingEffects = true;
  cx.spawn(async (c) => {
    await c.sleep(0);
    list.receivingEffects = false;
    if (v.closed || v.fleet.active !== v) return;
    if (palettePick && list.palette === ticket && shared(sidebarPaletteResult)?.ref === result.ref) {
      ticket.used = true;
      setShared(sidebarPaletteResult, null);
      if (!palettePickCurrent(ticket, result, shared(sidebarIntent), paneFocusKey(), Date.now())) return;
      const row = sidebarRows(v.fleet.panels).rows.find((item) => item.key === result.key &&
        sidebarSource(item) === result.source && item.writable && item.home);
      if (!row) return;
      row.panel.openSidebarRow(c, row.kind, row.x, row.home, { ...ticket, key: row.key, palette: true });
    }
    if (!openEffect || shared(sidebarOpened)?.ref !== opened.ref || shared(sidebarIntent) !== opened.stamp) return;
    list.opened = opened.ref;
    setShared(sidebarOpened, null);
    const shown = list.viewport === v && !!list.surface;
    const row = list.surface?.normalRows.find((item) => item.key === opened.key && item.panel.sidebarScope === opened.scope);
    if (opened.search && list.receivingSearch === search && search.change === list.searchChange) {
      const handle = list.focus.get(opened.key);
      if (row && shown) {
        v.botsFolded = false;
        revealPath(v, row, pinsFor(v), false);
        if (handle && search.focus && window()?.active &&
            (v.fleet.panels.some((p) => p.findFocused) || handle.is_focused())) handle.focus();
      }
      closeSearch(v);
      if (row && shown) requestReveal(v, c, { row }, { stamp: opened.stamp, keepFolds: true });
      else c.notify();
    }
    if (opened.palette && list.palette === ticket && row && shown && !opened.floating && opened.pane &&
        !v.botsFolded && !list.query)
      requestReveal(v, c, { row }, { palette: true, started: opened.at, stamp: opened.stamp, pane: opened.pane });
    if (opened.cycle && list.cycle === cycle && row && shown && !v.botsFolded && !list.query)
      requestReveal(v, c, { row }, { keepFolds: true, stamp: opened.stamp });
  });
}

function chatRow(v, c, level, button, workspaces, owner, cx) {
  const live = termFor(c, v.terms);
  const current = v === owner && v.mode === "home" && c.id === v.cid;
  const title = clip(c.title).tooltip(c.title);
  const leading = [small(c.kind === "worker" ? "↳" : c.kind === "home" ? "⌂" : "◌", statusColor(live?.status)).flex_none()];
  let time;
  if (c.kind === "worker") {
    const bot = v.data.bots.find((b) => b.id === c.bot);
    const project = (bot?.project || c.cwd || "").split(/[\\/]/).filter(Boolean).pop();
    if (v.projectBadge && project)
      leading.push(small(Array.from(project)[0]).px(3).min_w(0).truncate().rounded(4).bg(theme().raised).tooltip(project));
    if (v.agentIcon)
      leading.push(agentIcon(c.agent || bot?.agent, 13).tooltip(c.agent || bot?.agent || "Agent"));
    if (v.projectName && project)
      leading.push(div().min_w(0).max_w(42).truncate().child(project + " ·").tooltip(project));
    if (v.timestamp && (c.latest_at || c.created)) {
      const at = c.latest_at || c.created,
        min = Math.max(0, Math.floor((Date.now() - at) / 60000));
      time = small(
        min < 1
          ? "今"
          : min < 60
            ? min + "m"
            : min < 1440
              ? Math.floor(min / 60) + "h"
              : Math.floor(min / 1440) + "d",
      ).tooltip(new Date(at).toLocaleDateString() + " " + stamp(at));
    }
  }
  const label = sidebarChatLabel(row(), c.kind === "worker" ? Math.max(1, level) : 0, title, leading, time);
  const statusMark = c.kind === "worker" && v.status
    ? sidebarRowDot(div(), statusColor(live?.status || (c.running ? "working" : "idle"))) : null;
  const unread = c.unread && !current ? sidebarRowDot(div(), theme().accent, false, 6) : null;
  const delivery = c.last_delivery === "failed" || c.closed ? row(2)
    .when(c.last_delivery === "failed", (mark) => mark.child(small("!", theme().blocked)))
    .when(!!c.closed, (mark) => mark.child(small("閉"))) : null;
  const content = sidebarChatContent(row(), label, statusMark, unread, delivery);
  const open = (ctx) => v.openSidebarChat(ctx, c.id, "home", null, null, focused(), sidebarOpenEffect(v, "bot", c.bot));
  const body = button("chat-" + c.id, content, (ctx, event) => {
    if (sidebarRowPress(event)) open(ctx);
  }, current ? "selected" : "quiet", true).flex_1().min_w(0).role("button").accessibility_label(c.title);
  const handle = v.sidebarFocusFor(cx, c.id);
  if (handle) body.track_focus(handle).tab_index(0).tab_stop(true).on_key_down((event, ctx) => {
    if (!["enter", "space"].includes(event.keystroke)) return;
    ctx.stop_propagation();
    if (sidebarRowPress(event, true)) {
      open(ctx);
      ctx.notify();
    }
  });
  if (!workspaces.length) return sidebarChatLine(row(), body);
  const expanded = v.sidebarChatOpen(c.bot, c.id);
  const foldLabel = c.title + (expanded ? " の作業場所を折りたたむ" : " の作業場所を展開");
  const fold = button("chat-fold-" + c.id, small(expanded ? "⌄" : "›"), () =>
    v.toggleSidebarChat(c.bot, c.id),
  ).tooltip(foldLabel).accessibility_label(foldLabel);
  return sidebarChatLine(row(), body, fold);
}

function botRows(v, nav, bot, q) {
  const { button, height } = nav;
  const owner = nav.owner || v.fleet.active;
  const data = v.data;
  const state = status(bot, data, v.terms);
  const front = v === owner && v.mode === "home" ? v.cid : null;
  const closedKey = sidebarKey(bot.id, "closed");
  const showClosed = !nav.scoped && !!v.sidebarPages.get(closedKey);
  const own = data.chats.filter((chat) => chat.bot === bot.id && !chat.room);
  const live = new Map(own.map((chat) => [chat.id, termFor(chat, v.terms)?.status]));
  const reveal = v.fleet.sidebarList?.reveal;
  const key = rowKey(v.host.key, "bot", bot.id);
  const detail = reveal?.key === key ? reveal.chat : null;
  const treeData = chatTree(data, bot.id, live, {
    showClosed: showClosed || !!q,
    query: q,
    hideSleepingWorkers: !nav.scoped && v.hideSleepingWorkers,
    showWorkers: nav.scoped,
    revealChat: detail,
  });
  const { flags, home, hasClosed } = treeData;
  const rows = treeData.rows;
  const visibleSpaces = nav.spaces || spaces();
  const ownSpaces = new Map(visibleSpaces.filter((space) => v.matchesSpace(space)).map((space) => [space.id, space]));
  const ownAgents = new Map();
  for (const agent of nav.agents || agents()) {
    if (!ownSpaces.has(agent.space)) continue;
    if (!ownAgents.has(agent.space)) ownAgents.set(agent.space, []);
    ownAgents.get(agent.space).push(agent);
  }
  const chats = new Map(own.map((chat) => [chat.id, chat]));
  const lines = (data.workspaces || []).filter((work) => work.bot === bot.id && (!nav.scoped || chats.get(work.chat) &&
    !chats.get(work.chat).closed)).map((work) => {
    const chat = chats.get(work.chat);
    const space = ownSpaces.get(v.spaceId(work.space));
    const flag = flags.get(chat?.id);
    return {
      id: work.space || work.folder,
      key: sidebarKey(v.host.key, work.space || work.folder),
      rowKey: sidebarKey(work.chat, work.space || work.folder),
      work,
      space,
      chat: chat?.id,
      workerOnly: chat?.kind === "worker",
      ambiguous: !!work.space && visibleSpaces.some((candidate) =>
        !v.matchesSpace(candidate) &&
        (candidate.machine ? candidate.id.slice(candidate.machine.length + 1) : candidate.id) === work.space),
      current: !!space?.active,
      rank: Math.min(workspaceActivity(space, ownAgents.get(space?.id) || []), flag?.needs ? 0 : flag?.active ? 1 : 2),
      at: flag?.at || work.created || 0,
    };
  });
  const line = lines.find((item) => item.current);
  if (!nav.scoped && reveal?.key !== key) v.observeSidebarLine(nav.cx, bot.id, line?.rowKey ?? null, nav.onlyUnderBot);
  const folded = !nav.scoped && !!v.foldBots[bot.id];
  const gap = height ? 5 : 8;
  const name = (height ? row(4) : col(1))
    .flex_1()
    .child(clip(bot.name).font_semibold())
    .when(!!labels[state], (el) => el.child(small(labels[state], statusColor(state)).min_w(0).truncate()));
  const label = row(gap)
    .child(avatar(bot, height ? Math.min(height - 3, 24) : 30))
    .child(name);
  const header = sidebarRowBody(row(gap), label)
    .child(sidebarRowSlot(row(0), "status", sidebarRowDot(div(), statusColor(state), bot.muted)));
  const { byChat, heldChats } = groupSidebarWorkspaces(rows, lines, home);
  const requested = v.sidebarRequestedChat;
  if (requested) heldChats.add(requested);
  if (detail) heldChats.add(detail);
  for (const id of heldChats) {
    const parent = chats.get(id)?.parent;
    if (parent) heldChats.add(parent);
  }
  const list = v.fleet.sidebarList;
  const held = (list?.hover && v.sidebarHolds.has(bot.id)) ||
    list?.focus.get(rowKey(v.host.key, "bot", bot.id))?.is_focused() ||
    own.some((chat) => v.sidebarChatFocus.get(chat.id)?.is_focused()) ||
    v.fleet.panels[0].sidebarTreeFocus?.is_focused();
  const fresh = !!data.revision && !v.loadingKey && !v.reloadPending && !v.offline && !v.error;
  const previous = v.sidebarOlder.get(bot.id) || new Set();
  const { recent, older } = splitOlderChats(
    rows,
    flags,
    heldChats,
    (id) => Number(v.sidebarVisit("focus", id)),
    front,
    Date.now(),
    fresh && !held ? null : previous,
  );
  v.sidebarOlder.set(bot.id, new Set(older.map((chat) => chat.id)));
  const olderKey = sidebarKey(bot.id, "older");
  const olderOpen = !!(nav.scoped || q || v.sidebarPages.get(olderKey));
  const frontVisible = (!folded || q) &&
    (recent.some((chat) => chat.id === front) || (olderOpen && older.some((chat) => chat.id === front)));
  const parentCurrent = !!front && v.chat?.bot === bot.id && !v.room && !frontVisible;
  const foldLabel = bot.name + (folded ? " を展開" : " を折りたたむ");
  const parent = row(1)
    .w_full()
    .flex_none()
    .child(nav.scoped ? button("scoped-bot-" + bot.id, header, (c) => v.openSidebarRow(c, "bot", bot, home, null),
      parentCurrent ? "selected" : "quiet").flex_1().min_w(0) : home
      ? entry(v, bot, home, "bot", header, parentCurrent, labels[state], button, frontVisible).flex_1().min_w(0)
      : header.px(gap));
  if (!nav.scoped) {
    parent.child(sidebarRowAction(button("fold-" + bot.id, small(folded ? "›" : "⌄"), () =>
      v.setSidebarBotFold(bot.id, !folded),
    )).tooltip(foldLabel).accessibility_label(foldLabel));
    parent.child(home ? sidebarRowAction(button("new-chat-" + bot.id, "＋", (cx) =>
      v.openSidebarChat(cx, home.id, "chat"),
    )).tooltip(bot.name + " · 新しい会話") : sidebarRowSlot(row(0), "action"));
  }
  const tree = { child(element, id = null) {
    nav.child(col(0).flex_none().id("bot-line-" + sidebarKey(v.host.key, bot.id, id || lineIndex++))
      .on_hover((hover, cx) => {
      if (v.sidebarHolds.has(bot.id) === hover) return;
      if (hover) v.sidebarHolds.set(bot.id, true);
      else v.sidebarHolds.delete(bot.id);
      cx.notify();
      }).child(element), id);
  } };
  let lineIndex = 0;
  tree.child(parent, key);
  if (folded && !q) return;

  function workspaceRows(work, key) {
    const page = 1 + (v.sidebarPages.get(key) || 0);
    const visible = keepWorkspacePage(work, page * 8, line);
    for (const item of visible) {
      const { space, work } = item;
      const label = space?.name || work.folder;
      if (!label) continue;
      const title = clip("▣  " + label).tooltip(work.folder || label);
      if (!space) tree.child(title.pl(20));
      else {
        tree.child(button("workspace-" + item.rowKey, title, () => {
          v.cancelSidebarOpen();
          run("space.select", { id: space.id });
        }, space.active ? "selected" : "quiet").pl(20),
        revealKeys(v.host.key, "bot", bot.id, item.chat, work.space).at(-1));
        for (const agent of ownAgents.get(space.id) || [])
          tree.child(button("agent-" + item.rowKey + agent.address, clip("↳ " + (agent.app || agent.tab_name) + "　" + agent.status), () => {
            v.cancelSidebarOpen();
            run("space.select", { id: space.id });
            run("tab.select", { id: agent.tab });
          }).pl(34).tooltip(agent.title || agent.address));
      }
    }
    if (visible.length < work.length)
      tree.child(button("more-workspaces-" + key, "さらに表示", () => v.sidebarPages.set(key, page)).pl(20));
    else if (page > 1)
      tree.child(button("less-workspaces-" + key, "表示を減らす", () => v.sidebarPages.delete(key)).pl(20));
  }
  const parents = new Map();
  const olderIds = new Set(older.map((chat) => chat.id));
  function isUnderOlder(chat) {
    const seen = new Set([chat.id]);
    let parent = chat.parent;
    while (parent && !seen.has(parent)) {
      if (olderIds.has(parent)) return true;
      seen.add(parent);
      parent = chats.get(parent)?.parent;
    }
    return false;
  }
  for (const chat of recent) {
    if (!chat.parent || isUnderOlder(chat) || chat.workerPlacement === "new-top-level") continue;
    if (!parents.has(chat.parent)) parents.set(chat.parent, []);
    parents.get(chat.parent).push(chat);
  }
  const placed = new Set();
  function renderChat(chat, level, old) {
    if (placed.has(chat.id)) return;
    placed.add(chat.id);
    const work = old ? [] : byChat.get(chat.id) || [];
    tree.child(chatRow(v, chat, level, button, work, owner, nav.cx), revealKeys(v.host.key, "bot", bot.id, chat.id).at(-1));
    if (work.length && v.sidebarChatOpen(bot.id, chat.id))
      workspaceRows(work, sidebarKey(bot.id, chat.id, "workspaces"));
    if (!old)
      for (const child of parents.get(chat.id) || []) renderChat(child, level + 1, false);
  }
  for (const chat of recent)
    if (!chat.parent || chat.workerPlacement === "new-top-level") renderChat(chat, 0, false);
  for (const chat of recent) {
    // When a closed or group parent is absent, a current worker still has its own row.
    if (!isUnderOlder(chat) || chat.id === front) renderChat(chat, 0, false);
  }
  if (older.length && !nav.scoped) {
    const label = olderOpen ? "古い会話を隠す" : "古い会話 " + older.length + " 件を表示";
    tree.child(button("older-" + bot.id, label, () => {
      if (olderOpen) v.sidebarPages.delete(olderKey);
      else v.sidebarPages.set(olderKey, true);
    }).pl(20).accessibility_label(label));
    if (olderOpen) for (const chat of older) renderChat(chat, 0, true);
  }
  if (nav.scoped) for (const chat of older) renderChat(chat, 0, true);
  if (!rows.length) workspaceRows(lines, sidebarKey(bot.id, "workspaces"));
  if (hasClosed && !nav.scoped)
    tree.child(button("closed-" + bot.id, showClosed ? "閉じた会話を隠す" : "閉じた会話を表示", () => {
      if (showClosed) v.sidebarPages.delete(closedKey);
      else v.sidebarPages.set(closedKey, true);
    }));
}

function roomRow(v, nav, item) {
  const { button, height } = nav;
  const room = item.x;
  const participants = v.data.chats
    .filter((c) => c.room === room.id && !c.closed)
    .sort((a, b) => a.seat - b.seat)
    .map((c) => v.data.bots.find((b) => b.id === c.bot && !b.archived))
    .filter(Boolean)
    .concat((room.remoteMembers || []).map(remoteFace));
  const content = row(7)
    .flex_1()
    .child(groupFace(participants, height ? Math.min(height - 2, 24) : 30));
  const active = v.active && room.id === v.parentRoom?.id;
  const name = (item.unread && !active ? "●  " : "") + room.name + (room.muted ? "　◌" : "");
  content.child(
    height ? clip(name) : col(1).flex_1()
      .child(clip(name))
      .child(small(participants.map((b) => b.name).join("、")).truncate()),
  );
  nav.child(nav.scoped ? button("scoped-room-" + room.id, content, (c) =>
    v.openSidebarRow(c, "room", room, item.home, null), active ? "selected" : "quiet") :
    entry(v, room, item.home, "room", content, active, "グループ", button), item.key);
}

function hostButton(nav, panel) {
  return (id, ...args) => nav.button(JSON.stringify([panel.host.key, id]), ...args);
}

function mixedRows(v, nav, q, layout, pins) {
  const list = listState(v);
  if (layout.hasPins) nav.child(
    nav.button("toggle-pins", small((pins.folded && !q ? "›  " : "⌄  ") + "ピン留め").font_semibold(), () =>
      setPins(v, { ...pins, folded: !pins.folded }),
    ),
  );
  const scoped = new Map(v.fleet.panels.map((panel) => [panel, { ...nav, button: hostButton(nav, panel) }]));
  for (const group of layout.groups) {
    const { panel, folder, ordered } = group;
    const view = scoped.get(panel);
    const { button, height } = view;
    if (folder) {
      const count = ordered.filter((r) => r.signal === 0).length;
      const style = panel.data.folderStyles?.find((x) => x.name === folder);
      const toggle = () => {
        if (Date.now() > (list.noClick || 0)) setFolderFold(panel, folder, !panel.fold[folder]);
      };
      const caption = v.fleet.panels.length > 1 ? folder + " · " + panel.host.name : folder;
      const body = row()
        .flex_1()
        .child(folderBadge(style, height ? Math.min(height - 2, 21) : 30))
        .child(
          height ? clip(caption) : col(1).flex_1()
            .child(clip(caption))
            .child(small(count ? "要対応 " + count : ordered.length + " 件")),
        )
        .child(small(panel.fold[folder] ? "›" : "⌄"));
      const el = row()
        .id("folder-row-" + group.key)
        .on_mouse_down("right", (_, cx) => {
          cx.stop_propagation();
          if (!panel.offline && panel.ready) openFolderMenu(panel, folder);
        })
        .child(button("folder-" + folder, body, toggle).flex_1());
      if (!panel.offline && panel.ready)
        el.child(button("manage-" + folder, "…", () => openFolderMenu(panel, folder))
          .on_mouse_down("left", (_, c) => c.stop_propagation()));
      nav.child(dragFolder(v, el, group, toggle), group.key);
      const key = panel.key("folderReveal");
      const reveal = shared(key);
      if (!q && reveal?.name === folder && Date.now() - reveal.at <= 20000 &&
          reveal.expectedEnvironment === panel.data.environmentId && reveal.expectedRoot === panel.data.root)
        nav.cx.spawn(async (c) => {
          await c.sleep(0);
          if (v.closed || shared(key)?.at !== reveal.at || !list.renderedRows.has(group.key)) return;
          setShared(key,null);
          setFolderFold(panel,folder,false);
          v.fleet.panels[0].navScroll.scroll_to_item(list.renderedRows.get(group.key));
        });
      if (panel.fold[folder] && !q) continue;
      if (q && !ordered.length) nav.child(small("該当する項目がありません。"));
      if (panel.ready && !panel.offline && !q && !ordered.length)
        nav.child(button("folder-add-" + folder, clip("＋　ボットやグループチャットを追加").text_size(12), () =>
          openFolder(panel, "add", folder),
        ));
    }
    for (const item of ordered) {
      if (!item.writable) {
        const label = (item.kind === "room" ? "◎  " : "") + item.name;
        nav.child(entry(panel, item.x, item.home, item.kind, clip(label).flex_1(),
          false, panel.offline ? "切断" : "接続中", button), item.key);
      } else if (item.kind === "bot") botRows(panel, view, item.x, q);
      else roomRow(panel, view, item);
    }
  }
}

function searchMessages(v, query, list, c, more = false) {
  const panels = v.fleet.panels.filter((p) => p.ready && !p.offline && !hiddenHosts(v).has(p.host.key));
  const prior = more ? list.messages : null;
  const request = { query, hits: prior?.hits || [], cursors: new Map(), pending: true };
  list.messages = request;
  c.spawn(async (cx) => {
    const calls = panels.filter((p) => !prior || prior.cursors.has(p));
    const results = await Promise.allSettled(calls.map(async (p) =>
      [p, p.data.environmentId, p.data.root, await p.rpc.call("search", { query, before: prior?.cursors.get(p),
        expectedEnvironment:p.data.environmentId, expectedRoot:p.data.root,
        sidebarBotIds:p.data.bots.filter((b) => !b.archived && !b.shareViewer).map((b) => b.id) })],
    ));
    if (list.messages !== request) return;
    const hits = new Map(request.hits.map((hit) => [rowKey(hit.panel.host.key, "message", hit.id), hit]));
    for (const result of results) {
      if (result.status === "rejected") {
        request.error ||= String(result.reason);
        continue;
      }
      const [panel, environment, root, resultPage] = result.value;
      if (!v.fleet.panels.includes(panel) || panel.data.environmentId !== environment || panel.data.root !== root) continue;
      if (resultPage.next) request.cursors.set(panel, resultPage.next);
      for (const hit of resultPage.hits)
        hits.set(rowKey(panel.host.key, "message", hit.id), { ...hit, panel, environment, root });
    }
    request.hits = [...hits.values()];
    request.pending = false;
    cx.notify();
  });
}

function openSearchHit(v, hit, cx) {
  const { panel } = hit;
  const list = listState(v);
  const session = list.messages;
  const scope = panel.sidebarScope;
  const owns = () => scope && panel.sidebarScope === scope && list.messages === session &&
    list.rawQuery === v.inputs.find.value() && list.viewport === v && panel.ready && !panel.offline && !panel.closed &&
    v.fleet.panels.includes(panel) && !hiddenHosts(v).has(panel.host.key) &&
    panel.data.environmentId === hit.environment && panel.data.root === hit.root;
  if (!owns()) return;
  const token = panel.cancelSidebarOpen();
  const pane = paneFocusKey();
  const at = Date.now();
  const pending = { token, scope, at };
  const current = () => owns() && paneFocusKey() === pane && shared(sidebarIntent) === token;
  cx.spawn(async (c) => {
    try {
      const searchHit = { id: hit.id, created: hit.created };
      const fresh = await panel.rpc.call("snapshot", { rail: true, chat: hit.chat, searchHit,
        expectedEnvironment: hit.environment, expectedRoot: hit.root });
      if (!current()) return;
      const chat = searchHitTarget(fresh, hit);
      if (fresh.verifiedSearchHit !== hit.id || !chat || !searchHitTarget(panel.data, hit)) {
        session.error = "検索結果の発言は開けません。";
        return;
      }
      const room = chat.room && fresh.rooms.find((item) => item.id === chat.room);
      const effect = sidebarOpenEffect(panel, room ? "room" : "bot", room ? room.main || room.id : chat.bot);
      if (effect) panel.openSidebarChat(c, chat.id, "home", null, pending, focused(), { ...effect, before: hit.id + 1, searchHit });
    } catch (error) {
      if (current()) session.error = String(error);
    } finally {
      c.notify();
    }
  });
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

function rememberActiveWorkspace(catalog, scene) {
  const active = scene.spaces.find((space) => space.active);
  if (!active || !scene.onlyUnderBot) return;
  for (const { panel, id } of sidebarFoldTargets(catalog)) {
    const line = activeSidebarWorkspace(panel, id, active);
    if (line) panel.rememberSidebarLine(id, line, true);
  }
}

function collapsedFaces(v, cx, catalog, scene, normalRows, height, pins) {
  const list = listState(v);
  const visible = new Set(normalRows.map((item) => item.key));
  const activity = new Map(v.fleet.panels.map((panel) =>
    [panel, activityByRow(panel.data, panel, scene, true)]));
  const facts = faceRows(catalog.filter((row) => visible.has(row.key)).map((row) => ({
    ...row, faceSignal: activity.get(row.panel).get(row.key)?.signal ?? 3,
  })), pins.keys);
  if (!facts.length) return null;
  const { chat } = front(v);
  const active = facts.findIndex(({ row }) => chat?.kind === "bot" && chat.host === row.host &&
    chat.scope === row.panel.sidebarScope && chat.id === row.id);
  const scroll = v.fleet.panels[0].faceScroll;
  const tail = facts[active]?.row.key;
  const revealFace = (c) => {
    if (active >= 0) {
      scroll.scroll_to_item(active);
      c.notify();
    }
  };
  const signature = sidebarKey(tail, active, facts.length);
  if (list.currentFace !== signature) {
    list.currentFace = signature;
    cx.spawn(async (c) => {
      await c.sleep(0);
      if (v.botsFolded && !v.closed && list.currentFace === signature) revealFace(c);
    });
  }
  return row(height ? 1 : 4).id("bots-faces").flex_none().min_w(0).h(height || 38)
    .overflow_x_scroll().track_scroll(scroll).on_size_change((_, c) => revealFace(c))
    .children(facts.map(({ row: item, signal }, index) => {
      const name = item.name + " · " + item.panel.host.name;
      const accent = [theme().blocked, theme().accent, theme().working, theme().border][signal];
      const size = height ? 20 : 24;
      const face = item.x.color && (item.x.face || item.x.portrait || item.x.emoji)
        ? avatar(item.x, size) : div().size(size).flex_none().rounded(6).bg(theme().raised).flex()
          .items_center().justify_center().child(small(Array.from(item.name)[0] || "?"));
      return defaultButton("bot-face-" + item.key, row(1).child(face)
        .when(signal < 3, (el) => el.child(small("●", accent))), (c) => {
        if (item.writable && item.home && item.environment === item.panel.data.environmentId && item.root === item.panel.data.root)
          item.panel.openSidebarRow(c, item.kind, item.x, item.home, null);
      }, index === active ? "selected" : "quiet").px(4).py(1).flex_none().tooltip(name)
        .role("button").accessibility_label(name).when(!item.writable, (el) => el.opacity(0.6));
    }));
}

function workNotice(v) {
  const fleet = v.fleet;
  if (fleet.workCardClosed || fleet.fixed || v.tabs || v.nav || v.findOpen || v.botsFolded ||
      v.confirm || v.menu || v.height < 245 || (!v.rail && embedded())) return;
  const { card: due, source, hosts } = introPlan(fleet);
  if (!due) return;
  const target = source || hosts.find(h => h.p.host.primary);
  const dismiss = c => syncWorkIntro(fleet, c, true);
  const open = c => {
    const current = introPlan(fleet);
    if (fleet.workCardClosed || !current.card || !target ||
        (current.source || current.hosts.find(h => h.p.host.primary))?.id !== target.id) return;
    const opened = openOverlay({
      kind: "dialog", mod: "bots", width: 760, height: 620,
      props: { initialHost: target.p.host.key, requiredHost: target.p.host.key, origin: target.origin,
        section: "bots", workSettings: true },
    });
    if (opened) dismiss(c);
  };
  return card().p(8).gap(5).child(row()
    .child(clip("Bots").font_semibold())
    .child(defaultButton("intro-close", "×", dismiss).py(1).accessibility_label("案内を閉じる")))
    .child(defaultButton("intro-options", col(3).flex_1()
      .child(row().child(clip("Worker を使う")).child(small("オン")))
      .child(row().child(clip("仕事と質問を記録")).child(small("オン"))), open, "raised").text_size(12))
    .child(small("Bot 自身にコード作業を任せたり、タスクの記録をオフにしたりできます。"))
    .child(target ? defaultButton("intro-settings", "設定を開く →", open, "selected").py(3) :
      defaultButton("intro-done", "閉じる", dismiss).py(3));
}

export function sidebar(v, cx) {
  const t = theme(),
    i = v.inputs,
    d = v.data;
  const options = appearance();
  const list = listState(v);
  const scoped = !!v.tabs;
  list.viewport = v;
  if (!scoped) adoptSidebarView(v, cx);
  const prefs = sidebarView(v);
  const panels = v.fleet.panels;
  for (const panel of panels) {
    Object.assign(panel, prefs);
    panel.readSidebarFolds();
    if (!panel.ready) panel.readSidebarRoster();
    if (!scoped) readFolderFolds(panel);
    if (!panel.active && panel.ready && !panel.offline) panel.updateTerms();
  }
  const rawQuery = scoped ? "" : i.find.value();
  const q = rawQuery.trim().toLowerCase();
  if (list.rawQuery !== rawQuery) {
    list.messages = null;
    list.rawQuery = rawQuery;
    list.searchChange = (list.searchChange || 0) + 1;
  }
  list.query = q;
  if (!scoped) pruneHostScope(v, cx);
  const hidden = scoped ? new Set() : hiddenHosts(v);
  const displayed = panels.filter((panel) => !hidden.has(panel.host.key));
  const nativeColumn = column(layout());
  const nativeLists = nativeColumn?.children?.find((item) => item.id === "herdr-lists");
  const nativeSpaces = nativeLists?.children?.find((item) => item.id === "spaces");
  const projectsShown = !scoped && (v.rail ? !!nativeSpaces && nativeLists.hidden !== true && nativeSpaces.hidden !== true : !v.projectsFolded);
  const onlyUnderBot = !projectsShown;
  const scene = { spaces: spaces(), agents: agents(), onlyUnderBot };
  const catalog = sidebarRows(panels, undefined, undefined, scene);
  const pins = scoped ? { keys: [], folded: false } : pinsFor(v);
  if (!scoped) migratePins(v, cx, pins);
  const floating = new Map(panels.map((panel) => {
    const chats = scoped ? new Set() : popped(panel, cx);
    return [panel.host.key, new Set(catalog.rows.filter((r) => r.panel === panel &&
      r.related.some((c) => chats.has(c.id))).map((r) => r.key))];
  }));
  const protectedRows = new Set();
  if (prefs.hideSleeping) {
    const activeSpaces = scene.spaces.filter((s) => s.active);
    for (const panel of displayed) {
      const owned = new Set(activeSpaces.filter((s) => panel.matchesSpace(s)).map((s) => s.id));
      if (!owned.size) continue;
      const workers = new Map(panel.data.chats.filter((c) => c.kind === "worker").map((c) => [c.id, c]));
      for (const workspace of panel.data.workspaces || []) {
        const worker = workers.get(workspace.chat);
        if (worker && workspace.space && owned.has(panel.spaceId(workspace.space)))
          protectedRows.add(rowKey(panel.host.key, "bot", worker.bot));
      }
    }
  }
  const filters = { hidden, pins, options: prefs, sort: prefs.sort, floating, protectedRows };
  const scopedRows = scoped ? scopedSidebarRows(catalog.rows, v, v.tabs, prefs.hidePaused) : null;
  const shown = scopedRows || displayRows(catalog.rows, { ...filters, query: q,
    engaged: list.hover || list.drag?.started ? list.engaged : null, preview: list.preview });
  const normalRows = q ? displayRows(catalog.rows, { ...filters, query: "" }) : shown;
  list.engaged = ["smart", "recent"].includes(prefs.sort) ? { sort: prefs.sort, keys: shown.map((r) => r.key) } : null;
  list.catalog = catalog;
  const arrangement = scoped ? { loose: [], root: [], groups: [], visible: shown, folders: [] } :
    arrangeRows(displayed, shown, pins, q, prefs.sort);
  Object.assign(list, {
    loose: arrangement.loose, root: arrangement.root, folders: arrangement.folders,
    rootBeforePins: arrangement.rootBeforePins,
    hasPins: arrangement.hasPins,
    pinnedKeys: arrangement.groups.filter((g) => g.pinned).map((g) => g.key),
  });
  for (const panel of panels) panel.rootRows = arrangement.root.filter((g) => g.panel === panel).map((g) =>
    g.folder ? "folder:" + g.folder : g.ordered[0].kind + ":" + g.ordered[0].id,
  );
  beginRows(v, cx, !scoped && !v.botsFolded && options.bots ? arrangement.visible : [],
    !v.botsFolded && options.bots ? arrangement.groups.filter((g) => g.folder) : []);
  list.surface = options.bots || scoped ? { catalog: scopedRows || catalog.rows, normalRows, projectsShown,
    projects: projectCandidates(scene.spaces, projectsShown, v.rail ? "" : q),
    projectsFirst: v.rail ? nativeColumn?.children?.[0]?.id === "herdr-lists" : v.projectsFirst } : null;
  list.renderedRows = new Map();
  list.projectRows = new Map();
  runSidebarMenu(v, cx);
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
  if (scoped) {
    if (v.width >= 610 && v.width < 780) left.w(192);
    const entries = scroll("scoped-bots").gap(height ? 0 : 2).track_scroll(v.navScroll);
    const nav = { ...scene, cx, height, button, scoped, child: (el) => entries.child(el) };
    for (const item of shown) {
      if (!item.writable) entries.child(small(item.name + " · 接続を確認"));
      else if (item.kind === "bot") botRows(v, nav, item.x, "");
      else roomRow(v, nav, item);
    }
    if (!shown.length && !v.ready) entries.child(small("接続しています…"));
    return left.child(entries);
  }
  if (options.bots && !q) for (const panel of displayed) {
    if (!panel.ready || panel.offline || panel.closed || !panel.data.environmentId || !panel.data.root ||
        panel.data.features?.bots === false) continue;
    const homes = new Set(panel.data.chats.filter((c) => c.kind === "home").map((c) => c.bot));
    for (const b of panel.data.bots) {
      if (b.archived || b.paused || b.shareViewer || b.id.startsWith("project:") || homes.has(b.id)) continue;
      const rpc = panel.rpc, expectedEnvironment = panel.data.environmentId, expectedRoot = panel.data.root;
      left.child(button("recover-home-" + panel.host.key + "-" + b.id,clip(b.name + " · ホームを復旧"), (c) => {
        if (panel.busy || panel.closed || panel.offline || panel.rpc !== rpc) return;
        const stamp = v.cancelSidebarOpen();
        panel.request(c,"bots.chat.open",{ botId:b.id, expectedRoot, expectedEnvironment },(r,ctx) => {
          if (!r.chat || v.closed || panel.closed || !v.active || panel.offline || panel.rpc !== rpc ||
              panel.data.root !== expectedRoot || panel.data.environmentId !== expectedEnvironment ||
              v.navigationStamp !== stamp) return;
          v.fleet.activate(panel,ctx,r.chat);
        });
      }));
    }
  }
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
    if (!lan) return;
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
  if (!options.bots || panels.every((p) => p.data.features?.bots === false && !p.data.bots.some((b) => !b.archived))) {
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
  const toggleSearch = (c) => {
    if (v.findOpen) return closeSearch(v);
    v.findOpen = true;
    v.menu = false;
    v.botsFolded = false;
    c.spawn(async (ctx) => {
      await ctx.sleep(0);
      if (!v.closed && v.findOpen) i.find.focus();
    });
  };
  const heading = row(v.rail ? 2 : 1)
    .flex_none()
    .flex_wrap()
    .child(
      headButton("bots-header", (v.botsFolded ? "› " : "⌄ ") + "Bots", () => {
        if (Date.now() > (v.noClick || 0)) {
          if (v.findOpen) closeSearch(v);
          v.botsFolded = !v.botsFolded;
        }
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
    .child(headButton("reveal-current", "⊙", (c) => revealCurrent(v, c))
      .tooltip("現在の行を表示").accessibility_label("現在の行を表示"))
    .child(settings);
  if (catalog.rows.some((r) => r.kind === "bot")) {
    const needs = (d.approvals?.length || 0) + d.items.filter((x) =>
      x.state === "needs_you" && !(x.snoozed > Date.now())).length;
    heading.child(headButton("activity", row(2).child(icon("bell", 13))
      .when(needs > 0, (r) => r.child(small(String(needs), t.blocked))), (cx) => {
        if (v.rail) return v.openPanel("activity");
        v.openRequest(cx, { mode: "activity" });
      }).tooltip("アクティビティ").accessibility_label("アクティビティ"));
    const targets = sidebarFoldTargets(shown);
    const folded = targets.every((r) => r.panel.foldBots[r.id]);
    if (targets.length || panels.some((panel) => Object.keys(panel.foldBots).length)) heading.child(
      headButton("fold-bots", folded ? "↕" : "⇅", () => {
        if (folded) {
          for (const panel of panels) panel.expandSidebarBots();
        } else {
          rememberActiveWorkspace(catalog.rows, scene);
          for (const r of targets) r.panel.setSidebarBotFold(r.id, true);
        }
      }).tooltip(folded ? "すべてのボットを展開" : "すべてのボットを折りたたむ"),
    );
  }
  heading
    .child(optionButton(v, headButton, openModSettings))
    .child(
      headButton("find-bots", "⌕", toggleSearch, v.findOpen ? "selected" : "quiet").tooltip("ボットを検索")
        .accessibility_label("ボットを検索").track_focus(panels[0].sidebarFindFocus).tab_stop(true).tab_index(0)
        .on_key_down((event, c) => {
          if (!sidebarRowPress(event, true)) return;
          c.stop_propagation();
          toggleSearch(c);
          c.notify();
        }),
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
        .on_key_down((event, c) => {
          if (event.keystroke !== "escape") return;
          c.stop_propagation();
          closeSearch(v);
          panels[0].sidebarFindFocus.focus();
          c.notify();
        })
        .child(
          field(i.find)
            .flex_1()
            .min_w(0)
            .h(height || 32)
            .bg(t.raised)
            .border_color(t.raised),
        )
        .child(
          button("clear-find", "×", () => closeSearch(v)),
        ),
    );
  if (list.multi || !list.plain && list.selected.length) botPanel.child(selectionBar(v, button));
  const undo = manualUndo(v, button);
  if (undo) botPanel.child(undo);
  const entries = scroll("nav")
    .gap(height ? 0 : 2)
    .track_scroll(panels[0].navScroll)
    .on_hover((hover, c) => {
      if (list.hover === hover) return;
      list.hover = hover;
      c.notify();
    });
  if (panels[0].sidebarTreeFocus) entries.track_focus(panels[0].sidebarTreeFocus);
  let index = 0;
  const nav = {
    cx,
    ...scene,
    height,
    button,
    child(element, key = null) {
      if (key) list.renderedRows.set(key, index);
      if (key && list.revealFlash?.key === key) element.bg(t.selected);
      index++;
      entries.child(element);
      return this;
    },
  };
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
  const noBots = !catalog.rows.some((r) => r.kind === "bot");
  if (noBots && !v.menu && d.features?.bots !== false) {
    const create = (c) => (v.rail ? v.openPanel("new") : v.switchChat(c, (ctx) => v.createFrom("new", ctx)));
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
  if (q) {
    const found = list.messages;
    nav.child(button(
      "search-all", found?.pending ? "検索中…" : "発言を検索",
      (cx) => { if (!list.messages?.pending) searchMessages(v, q, list, cx); },
      "raised",
    ));
    if (found?.query === q) {
      if (found.error) nav.child(small(found.error, t.blocked).truncate().tooltip(found.error));
      nav.child(small(found.hits.length + " 件を表示"));
      for (const hit of found.hits) {
        if (!panels.includes(hit.panel) || hidden.has(hit.panel.host.key)) continue;
        nav.child(button(
          rowKey(hit.panel.host.key, "message", hit.id),
          col(2).flex_1().child(small(hit.panel.host.name + " · " + hit.name + " / " + hit.title).truncate())
            .child(clip(hit.excerpt)),
          (cx) => openSearchHit(v, hit, cx),
        ));
      }
      if (found.cursors.size && !found.pending)
        nav.child(button("more-search", "さらに前の発言", (cx) => searchMessages(v, q, list, cx, true), "raised"));
    }
  }
  if (!v.botsFolded) {
    mixedRows(v, nav, q, arrangement, pins);
    botPanel.child(entries);
  } else {
    const faces = collapsedFaces(v, cx, catalog.rows, scene, normalRows, height, pins);
    if (faces) botPanel.child(faces);
  }
  const notice = workNotice(v);
  if (notice) botPanel.child(notice);
  if (list.drag?.started && list.drag.item.folder && !list.drag.folder)
    botPanel.child(target(v, row().id("no-folder").h(height || 32).justify_center()
      .border_1().border_color(t.border).rounded(6).child(small("フォルダーなし")),
      { key: "unfiled", kind: "unfiled", folder: "" },
    ));
  botPanel.id("bots-selection").on_mouse_down_out((_, c) => {
    if (!list.selected.length && !list.anchorRow) return;
    clearSelection(list);
    c.notify();
  });
  left.id("bots-sections")
    .on_window_mouse_move((e, c) => dragMove(v, e, c))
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
  const project = col(3).flex_none().when(!v.projectsFolded, (el) => el.h(projectHeight));
  const projectList = scroll("projects").track_scroll(v.projectScroll).gap(height ? 0 : 1);
  const flip = () => {
    v.projectsFirst = !v.projectsFirst;
    localStorage.setItem("projectsFirst", v.projectsFirst ? "yes" : "no");
  };
  project.child(
    row(3)
      .child(button("fold-projects", (v.projectsFolded ? "› " : "⌄ ") + "プロジェクト", () => {
        v.projectsFolded = !v.projectsFolded;
      }).font_semibold())
      .when(v.mode==="home" && !v.offline && Array.isArray(v.data.projects) && v.data.features?.bots!==false,
        (el)=>el.child(button("main-projects","管理",(c)=>projectSettings(v,c)).tooltip(v.host.name+" のプロジェクトを管理")))
      .child(button("swap", v.projectsFirst ? "↓" : "↑", flip).tooltip("Bots と上下を入れ替える")),
  );
  for (const [n, s] of scene.spaces.filter((s) => s.name.toLowerCase().includes(q)).entries()) {
    if (!v.projectsFolded) list.projectRows.set(s.id, n);
    const owners = displayed.filter((p) => p.matchesSpace(s));
    const panel = owners.length===1 ? owners[0] : null;
    const entry = row(2).child(button("space-" + s.id,
      row().flex_1().child(small("▤", t.accent)).child(clip(s.name)),
      () => run("space.select", { id: s.id })).flex_1().min_w(0));
    if (s.folder && panel?.ready && !panel.offline && panel.mode==="home" &&
        panel.data.features?.bots!==false && v.mode==="home")
      entry.child(button("transfer-space-"+s.id, "引き継ぎ", (c) => beginTransfer(panel,c,s)));
    projectList.child(entry);
  }
  if (!v.projectsFolded) project.child(projectList);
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
      .when(!v.projectsFolded, (el) => el.child(grip))
      .child(v.projectsFirst ? botPanel : project),
  );
}
