const day = 24 * 60 * 60 * 1000;
const foldLimit = 500;

export function sidebarScope(host, data) {
  return data.root ? JSON.stringify([host.key, data.root, data.environmentId || null]) : null;
}

export function sidebarKey(...parts) {
  return JSON.stringify(parts);
}

export function sidebarVisitKey(scope, kind, id) {
  return scope && "bots.sidebarVisit:" + sidebarKey(scope, kind, id);
}

export function sidebarFoldEntries(entries) {
  const stored = new Map();
  for (const entry of Array.isArray(entries) ? entries : []) {
    const [key, open] = typeof entry === "string" ? [entry, true] : Array.isArray(entry) ? entry : [];
    if (typeof key !== "string" || typeof open !== "boolean") continue;
    stored.delete(key);
    stored.set(key, open);
  }
  return [...stored].slice(-foldLimit);
}

export function setSidebarChatFold(entries, key, open) {
  return [...sidebarFoldEntries(entries).filter(([id]) => id !== key), [key, open]].slice(-foldLimit);
}

export function sidebarParentDestination(data, parent, last, front, tabs, floating = false) {
  if (parent.kind === "bot") return botDestination(data, parent.id, floating ? front : last, tabs);
  const room = data.chats.find((chat) => chat.id === front)?.room;
  return roomDestination(data, parent.id, floating ? room : last, floating ? null : room, tabs);
}

export function sidebarFrontChat(before, target, sameHost, chat) {
  return sameHost && before?.pane && before.tab &&
    before.pane === target?.pane && before.tab === target.tab ? chat : null;
}

export function sidebarHeldChat(requests, scope, token, now) {
  return requests.find((req) => sidebarRequestCurrent(req, token, scope, now))?.id || null;
}

export function sidebarWindowProbe(registrations, scope, activeWindow) {
  const windows = scope ? Object.keys(registrations || {}).filter((id) =>
    id !== activeWindow && registrations[id]?.scope === scope && Array.isArray(registrations[id].tabs)).sort() : [];
  return { scope, windows, signature: sidebarKey(scope, windows) };
}

export function sidebarWindowProbeCurrent(probe, now, age = 45000) {
  return !!probe && now - probe.at < age;
}

export function sidebarWindowsInProbe(registrations, requested, answer, now) {
  if (!sidebarWindowProbeCurrent(answer, now) || answer.signature !== requested.signature ||
      answer.scope !== requested.scope) return [];
  return requested.windows.flatMap((id) =>
    registrations[id]?.scope === requested.scope && now - answer.live?.[id] < 45000
      ? registrations[id].tabs : []);
}

export function acknowledgeSidebarWindow(probe, windowId, scope, now) {
  return sidebarWindowProbeCurrent(probe, now) && probe.scope === scope &&
    probe.windows.includes(windowId) && (probe.live?.[windowId] ?? -1) < probe.at
    ? { ...probe, live: { ...probe.live, [windowId]: now } } : probe;
}

export function sidebarFoldTargets(shown) {
  return shown.filter((row) => row.kind === "bot" && row.writable);
}

export function activeSidebarWorkspace(panel, bot, space) {
  if (!space || !panel.matchesSpace(space)) return null;
  const work = panel.data.workspaces?.find((row) =>
    row.bot === bot && row.space && panel.spaceId(row.space) === space.id,
  );
  return work ? sidebarKey(work.chat, work.space) : null;
}

export function sidebarRowPress(event, keyboard = false) {
  return keyboard
    ? !event.is_held && ["enter", "space"].includes(event.keystroke)
    : !(event?.click_count > 1);
}

export function botDestination(data, botId, last, tabs) {
  if (!data.bots.some((bot) => bot.id === botId && !bot.archived)) return null;
  const chats = data.chats.filter((chat) => chat.bot === botId && !chat.room && !chat.closed);
  return chats.find((chat) => chat.id === last && validBotTab(chat, tabs)) ||
    chats.find((chat) => chat.kind === "home" && (!tabs || tabs.has(chat.id))) ||
    (tabs && chats.find((chat) => validBotTab(chat, tabs))) || null;
}

function validBotTab(chat, tabs) {
  return ["home", "chat", "worker", "auto"].includes(chat.kind) &&
    (tabs ? tabs.has(chat.id) : !chat.tab_hidden);
}

export function roomDestination(data, groupId, lastRoomId, frontRoomId, tabs) {
  if (!data.rooms.some((room) => room.id === groupId && !room.archived && !room.main)) return null;
  const visible = new Map(data.bots.filter((bot) => !bot.archived).map((bot) => [bot.id, bot]));
  function seat(roomId) {
    const seats = data.chats.filter((chat) =>
      chat.room === roomId && !chat.closed && visible.has(chat.bot) && (!tabs || tabs.has(chat.id)),
    ).sort((a, b) => a.seat - b.seat);
    return seats.find((chat) => !visible.get(chat.bot).paused) || seats[0];
  }
  if (lastRoomId !== frontRoomId &&
      data.rooms.some((room) => room.id === lastRoomId && room.main === groupId && !room.archived)) {
    const last = seat(lastRoomId);
    if (last) return last;
  }
  return seat(groupId) || null;
}

export function sidebarRequestCurrent(request, token, scope, now) {
  return !!(scope && token && request?.token === token && request.scope === scope && now - request.at <= 20000);
}

export function windowDestinations(windows, scope, choose, current) {
  const destinations = {};
  if (!scope) return destinations;
  for (const [key, entry] of Object.entries(windows || {})) {
    if (key === current || entry?.scope !== scope || !Array.isArray(entry.tabs)) continue;
    const chat = choose(entry.front, new Set(entry.tabs));
    if (chat) destinations[key] = chat.id;
  }
  return destinations;
}

export function sidebarVisitAllowed(pending, scope, chatId, stamp) {
  return !!(pending && scope && stamp && pending.scope === scope && pending.id === chatId && pending.stamp === stamp);
}

export function sidebarFloatTarget(request, owner, tabs, front, scope, stamp, now) {
  if (!sidebarRequestCurrent(request, stamp, scope, now)) return null;
  const id = request.destinations?.[owner];
  return id && (id === front || tabs.some((tab) => tab.chat === id)) ? id : null;
}

export function workspaceActivity(space, agents) {
  const statuses = [space?.status, ...agents.map((agent) => agent.status)];
  if (statuses.includes("blocked")) return 0;
  if (statuses.includes("working")) return 1;
  return 2;
}

export function keepWorkspacePage(lines, limit, current) {
  const visible = lines.filter((line, index) => index < limit || line === current);
  return lines.length - visible.length < 2 ? lines : visible;
}

export function chatTree(data, botId, live, options, now = Date.now()) {
  const all = data.chats.filter((chat) => chat.bot === botId && !chat.room);
  const byId = new Map(all.map((chat) => [chat.id, chat]));
  const attention = new Set((data.approvals || []).map((row) => row.chat));
  const items = new Map((data.items || []).map((item) => [item.id, item]));
  for (const question of data.questions || []) {
    if (question.answer != null || question.canceled) continue;
    attention.add(question.origin);
    const item = items.get(question.item);
    if (item) attention.add(item.chat);
  }
  for (const request of data.requests || []) {
    const item = items.get(request.item);
    if (item) attention.add(item.chat);
  }
  for (const item of items.values())
    if (item.state === "needs_you" && !(item.snoozed > now)) attention.add(item.chat);

  const remotePending = new Set();
  const remoteActive = new Set();
  const remoteEnds = Array.isArray(data.sidebarPeerEnds)
    ? new Map(data.sidebarPeerEnds.map((row) => [row.chat, row.at])) : null;
  for (const worker of data.peerWorkers || []) {
    const item = items.get(worker.item);
    if (!item || worker.finished != null) continue;
    remotePending.add(item.chat);
    const observed = worker.observation;
    if (worker.stopped || worker.reachable === 0 || worker.reachable === false || !observed) continue;
    if (observed.question || observed.approval) attention.add(item.chat);
    // A legacy worker status can confirm unfinished work but cannot prove it is active.
    if (["running", "waiting"].includes(observed.state) && observed.idle === false) remoteActive.add(item.chat);
  }
  const flags = new Map(all.map((chat) => {
    const active = !!(chat.running || chat.queued || chat.sidebarWorkerLive ||
      remoteActive.has(chat.id) || live.get(chat.id) === "working");
    return [chat.id, {
      needs: attention.has(chat.id) || live.get(chat.id) === "blocked",
      active,
      running: active || !!chat.sidebarWorkerPending || remotePending.has(chat.id),
      remoteEnded: remoteEnds ? remoteEnds.get(chat.id) ?? -1 : null,
      at: chat.latest_at || chat.created || 0,
    }];
  }));
  // A worker has its own row in Pod. The originating conversation also reflects its progress.
  for (const chat of all) {
    const from = flags.get(chat.id);
    if (chat.closed || !chat.parent || !(from.needs || from.running)) continue;
    const visited = new Set([chat.id]);
    let ancestor = byId.get(chat.parent);
    while (ancestor && !visited.has(ancestor.id)) {
      visited.add(ancestor.id);
      const to = flags.get(ancestor.id);
      to.needs ||= from.needs;
      to.active ||= from.active;
      to.running ||= from.running;
      ancestor = byId.get(ancestor.parent);
    }
  }
  function listed(chat) {
    if (chat.closed) return options.showClosed;
    if (chat.id === options.revealChat) return true;
    if (options.showWorkers && chat.kind === "worker") return true;
    if (chat.kind === "home") return true;
    if (chat.kind === "worker" && options.hideSleepingWorkers && !options.query &&
        !flags.get(chat.id).running && !flags.get(chat.id).needs && !chat.unread) return false;
    const hasTab = options.viewerTabs ? options.viewerTabs.has(chat.id) : !chat.tab_hidden;
    return !!(hasTab || options.query || (chat.kind === "chat" && !options.viewerTabs && (chat.sidebarWorkerLive || remoteActive.has(chat.id))));
  }
  function rank(chat) {
    if (chat.closed) return 4;
    if (chat.kind === "home") return 0;
    const flag = flags.get(chat.id);
    return flag.needs ? 1 : flag.running ? 2 : 3;
  }
  return {
    rows: all.filter(listed).sort((a, b) => rank(a) - rank(b) || flags.get(b.id).at - flags.get(a.id).at),
    flags,
    home: all.find((chat) => chat.kind === "home" && !chat.closed),
    hasClosed: all.some((chat) => chat.closed),
  };
}

export function groupSidebarWorkspaces(rows, lines, home) {
  const byChat = new Map(rows.map((chat) => [chat.id, []]));
  const heldChats = new Set();
  const ranks = new Map();
  for (const line of lines)
    ranks.set(line.key || line.id, Math.min(line.rank ?? 2, ranks.get(line.key || line.id) ?? 2));
  const rank = (line) => ranks.get(line.key || line.id);
  const ranked = [...lines].sort((a, b) => rank(a) - rank(b) || b.at - a.at);
  for (const line of ranked) {
    if (line.chat && (line.current || rank(line) < 2)) heldChats.add(line.chat);
    if (line.ambiguous) {
      if (line.chat) heldChats.add(line.chat);
      if (line.legacyChat) heldChats.add(line.legacyChat);
    }
    const origin = line.chat || (!line.ambiguous ? line.legacyChat : null);
    const target = origin && byChat.get(origin);
    if (target) target.push(line);
    else if (!line.workerOnly || line.current || rank(line) < 2)
      byChat.get(home?.id)?.push(line);
  }
  return { byChat, heldChats };
}

export function splitOlderChats(rows, flags, held, focus, front, now, keepOlder = null) {
  const cutoff = now - day;
  const older = rows.filter((chat) => {
    if (keepOlder && !keepOlder.has(chat.id)) return false;
    const flag = flags.get(chat.id);
    // Zero reports a worker exit without a known end. Missing means an older Pod server.
    if (chat.kind !== "chat" || chat.closed || !Number.isFinite(chat.sidebarWorkerEnded) ||
        chat.sidebarWorkerEnded === 0 || !Number.isFinite(flag.remoteEnded) || flag.remoteEnded === 0 ||
        flag.needs || flag.running || held.has(chat.id) || front === chat.id || chat.unread) return false;
    const at = Math.max(chat.latest_at || 0, chat.sidebarTurnEnded || 0,
      chat.sidebarWorkerEnded, flag.remoteEnded, focus(chat.id) || 0);
    return at > 0 && at <= cutoff;
  });
  if (older.length < 2) return { recent: rows, older: [] };
  const ids = new Set(older.map((chat) => chat.id));
  return { recent: rows.filter((chat) => !ids.has(chat.id)), older };
}
