import { sidebarKey } from "./sidebar-nav.js";
import { rowKey } from "./sidebar-order.js";

export const revealWait = 10000;
export const paletteWait = 500;

export function revealKeys(host, kind, id, chat, workspace) {
  return [rowKey(host, kind, id), chat && sidebarKey(host, kind, id, chat),
    workspace && sidebarKey(host, kind, id, chat, workspace)].filter(Boolean);
}

// A native space belongs to a bot only when we can match its registration and
// the saved workspace on that registration. Bare space IDs can recur on peers.
export function frontSidebarRow(front, activeSpace, rows, projectsShown) {
  if (front) {
    const row = rows.find((entry) => entry.host === front.host && entry.panel.sidebarScope === front.scope &&
      entry.kind === front.kind && entry.id === front.id);
    return row ? { row, chat: front.kind === "bot" && !front.closed ? front.chat : null } : null;
  }
  if (!activeSpace || projectsShown) return activeSpace ? { project: activeSpace.id } : null;
  const matches = [];
  for (const row of rows) {
    const panel = row.panel;
    if (row.kind !== "bot" || !panel.matchesSpace(activeSpace)) continue;
    for (const work of panel.data.workspaces || []) {
      if (work.bot !== row.id || !work.space || panel.spaceId(work.space) !== activeSpace.id) continue;
      const chat = panel.data.chats.find((entry) => entry.id === work.chat);
      if (chat?.closed || (chat && (chat.kind !== "worker" || chat.bot !== row.id))) continue;
      matches.push({ row, chat: work.chat, workspace: work.space });
    }
  }
  return matches.length === 1 ? matches[0] : null;
}

export function chooseRevealRow(keys, rendered) {
  const last = keys.at(-1);
  return rendered.has(last) ? last : rendered.has(keys[0]) ? keys[0] : null;
}

export function revealRequestCurrent(request, current, now) {
  return current?.token === request.token && now < request.until &&
    (!request.source || current.source === request.source);
}

export function clearSidebarReveal(list, request = list.reveal) {
  if (list.reveal !== request) return false;
  list.reveal = null;
  list.revealFlash = null;
  return true;
}

export function sidebarCycleSurface(list, viewport) {
  return list.viewport === viewport ? list.surface : null;
}

export function scopedSidebarRows(rows, panel, tabs, hidePaused) {
  const { bots, rooms } = windowChatScope(panel.data, tabs);
  return rows.filter((row) => row.panel === panel && (!hidePaused || row.kind !== "bot" || !row.x.paused) &&
    (row.kind === "bot" ? bots.has(row.id) : rooms.has(row.id)));
}

export function windowOriginMatches(origin, data) {
  return !!(origin?.expectedRoot && origin.expectedRoot === data.root &&
    (!origin.expectedEnvironment || origin.expectedEnvironment === data.environmentId));
}

export function revealDisplayDeadline(key, wanted, before, now, highlight) {
  if (!key || key !== wanted) return null;
  return before ?? now + (highlight ? 1500 : 64);
}

export function revealWindowState(live, registered, owns, now, until) {
  if (live.some(owns)) return "owned";
  return registered.some(owns) && now < until ? "pending" : "free";
}

function windowGroup(chat, chats, rooms) {
  const visited = new Set();
  while (chat?.kind === "worker" && !chat.room && chat.parent && !visited.has(chat.id)) {
    visited.add(chat.id);
    chat = chats.get(chat.parent);
  }
  return chat?.room && rooms.get(chat.room);
}

function windowRooms(data) {
  const rooms = new Map((data.rooms || []).filter((room) => !room.archived).map((room) => [room.id, room.main || room.id]));
  for (const [id, main] of rooms) if (!rooms.has(main)) rooms.delete(id);
  return rooms;
}

export function windowChatScope(data, tabs) {
  const bots = new Set((data.bots || []).filter((bot) => !bot.archived).map((bot) => bot.id));
  const rooms = windowRooms(data);
  const chats = new Map((data.chats || []).filter((chat) => bots.has(chat.bot)).map((chat) => [chat.id, chat]));
  const ownedBots = new Set();
  const ownedRooms = new Set();
  const initial = [];
  for (const claim of tabs) {
    const chat = chats.get(claim.chat);
    if (!chat) continue;
    const kind = chat.room ? "room" : "bot";
    const id = chat.room ? rooms.get(chat.room) : chat.bot;
    if (!id || (claim.kind && (claim.kind !== kind || claim.id !== id))) continue;
    (kind === "room" ? ownedRooms : ownedBots).add(id);
    if (!chat.closed) initial.push(chat.id);
  }
  const allowed = new Set();
  const history = new Set();
  for (const chat of chats.values()) {
    if (ownedRooms.has(windowGroup(chat, chats, rooms)) || (!chat.room && ownedBots.has(chat.bot))) {
      if (!chat.closed) allowed.add(chat.id);
      else if (!chat.room && ownedBots.has(chat.bot)) history.add(chat.id);
    }
  }
  if (!initial.length) {
    const home = [...allowed].find((id) => chats.get(id).kind === "home");
    const other = allowed.values().next().value;
    if (home || other) initial.push(home || other);
  }
  return { allowed, history, initial, bots: ownedBots, rooms: ownedRooms };
}

export function windowCreatedChat(data, tabs, from, id, item = null, owned = windowChatScope(data, tabs)) {
  if ((!owned.allowed.has(from) && !owned.history.has(from)) || !owned.allowed.has(id)) return false;
  const chats = new Map(data.chats.map((chat) => [chat.id, chat]));
  const rooms = windowRooms(data);
  const source = chats.get(from), target = chats.get(id);
  if (item != null && target.kind === "worker" && String(target.item) !== String(item)) return false;
  const group = windowGroup(source, chats, rooms);
  return group ? group === windowGroup(target, chats, rooms) : !target.room && source.bot === target.bot;
}

export function windowViewAvailable(owned, id, openedHistory) {
  return owned.allowed.has(id) || (id === openedHistory && owned.history.has(id));
}

export function pendingWindowChat(pending, current, data, tabs, owned) {
  if (pending.mode !== current.mode || pending.scope !== current.scope || pending.id !== current.id ||
      pending.stamp !== current.stamp || current.now - pending.at > 20000 ||
      !windowCreatedChat(data, tabs, pending.id, pending.target, pending.item, owned)) return null;
  return { chat: pending.target, item: pending.item };
}

export function cycleHomeKey(row, projects) {
  const native = (row.panel.data.workspaces || []).find((work) => work.chat === row.home.id && work.bot === row.id &&
    work.space && projects.some(({ space }) => row.panel.matchesSpace(space) && row.panel.spaceId(work.space) === space.id));
  return native ? projectCycleKey(row.panel.spaceId(native.space)) : sidebarKey("bot", row.host, row.home.id);
}

export const projectCycleKey = (id) => sidebarKey("space", id);

export function projectCandidates(spaces, shown, query) {
  return shown ? spaces.filter((space) => space.name.toLowerCase().includes(query))
    .map((space) => ({ space, key: projectCycleKey(space.id) })) : [];
}

export function searchHitTarget(data, hit) {
  if (data.environmentId !== hit.environment || data.root !== hit.root) return null;
  const chat = data.chats.find((entry) => entry.id === hit.chat);
  const bot = chat && data.bots.find((entry) => entry.id === chat.bot && !entry.archived);
  if (!bot || (chat.room && !data.rooms.some((entry) => entry.id === chat.room && !entry.archived))) return null;
  return chat;
}

export function palettePickCurrent(ticket, pick, stamp, pane, now) {
  return pick?.owner === ticket.owner && pick.ref === ticket.ref && ticket.stamp === stamp &&
    ticket.pane === pane && now - pick.at < paletteWait;
}

export function cycleRows(visible, projects, projectsFirst, botsShown) {
  const homes = botsShown ? visible.filter((row) => row.kind === "bot" && row.home && row.writable)
    .map((row) => ({ row, key: cycleHomeKey(row, projects) })) : [];
  const all = projectsFirst ? [...projects, ...homes] : [...homes, ...projects];
  const seen = new Set();
  return all.filter((candidate) => {
    if (seen.has(candidate.key)) return false;
    seen.add(candidate.key);
    return true;
  });
}

export function nextCycleRow(rows, current, direction) {
  if (!rows.length) return null;
  const index = rows.findIndex((row) => row.key === current);
  return rows[index === -1 ? (direction < 0 ? rows.length - 1 : 0) :
    (index + direction + rows.length) % rows.length];
}

export function faceRows(rows, pins = []) {
  const position = new Map();
  for (const key of pins) if (!position.has(key)) position.set(key, position.size);
  return rows.filter((row) => row.kind === "bot").map((row, index) => {
    const signal = !row.writable ? 3 : row.faceSignal ?? row.signal;
    return { row, index, signal };
  }).sort((a, b) => {
    const rank = item => item.signal === 0 ? 0 : position.has(item.row.key) ? 1 : item.signal + 1;
    const order = item => position.get(item.row.key) ?? position.size + item.index;
    return rank(a) - rank(b) || order(a) - order(b);
  });
}
