import { keptCatalog, sidebarCatalog } from "./fleet.js";
import { rowKey, manualOrder, sortRows, heldOrder } from "./sidebar-order.js";
import { termFor } from "./model.js";

const idle = { signal: 3, time: 0 };

export function activityByRow(data, panel, scene = {}, homeUnreadOnly = false) {
  const activity = new Map();
  const groupOf = new Map(data.rooms.filter((r) => r.main).map((r) => [r.id, r.main]));
  const requests = new Set((data.requests || []).map((r) => r.item));
  const approvals = new Set((data.approvals || []).map((a) => a.chat));
  const bots = new Map(data.bots.map((bot) => [bot.id, bot]));
  const chats = new Map(data.chats.map((chat) => [chat.id, chat]));
  function add(kind, id, time, signal) {
    if (!id) return;
    const key = rowKey(panel.host.key, kind, id);
    const former = activity.get(key) || idle;
    activity.set(key, { signal: Math.min(former.signal, signal), time: Math.max(former.time, time || 0) });
  }
  for (const chat of data.chats) {
    if (chat.closed) continue;
    const live = panel.terms && termFor(chat, panel.terms);
    const attention = approvals.has(chat.id) || chat.last_delivery === "failed" ||
      chat.retry_message || live?.status === "blocked";
    const signal = attention ? 0 : chat.unread && (!homeUnreadOnly || chat.kind === "home") ? 1 :
      chat.running || chat.queued || live?.status === "working" ? 2 : 3;
    if (chat.room) add("room", groupOf.get(chat.room) || chat.room, chat.latest_at, signal);
    if (!chat.room || chat.kind === "worker") add("bot", chat.bot, chat.latest_at, signal);
  }
  const spaces = new Map((scene.spaces || []).filter((space) => panel.matchesSpace?.(space))
    .map((space) => [space.id, space]));
  const agents = new Map();
  for (const agent of scene.agents || []) {
    if (!spaces.has(agent.space)) continue;
    if (!agents.has(agent.space)) agents.set(agent.space, []);
    agents.get(agent.space).push(agent);
  }
  for (const work of data.workspaces || []) {
    const chat = chats.get(work.chat);
    if (!chat || chat.closed || !work.space || !work.bot || work.bot !== chat.bot || !bots.has(chat.bot)) continue;
    const space = spaces.get(panel.spaceId(work.space));
    if (!space) continue;
    const occupants = agents.get(space.id) || [];
    const activity = Math.max(0, ...occupants.map((agent) => agent.since || 0),
      ...(space.tabs || []).map((tab) => tab.changed_at || 0));
    const signal = space.status === "blocked" || occupants.some((a) => a.status === "blocked") ? 0
      : space.status === "working" || occupants.some((a) => a.status === "working") ? 2 : 3;
    if (chat.room) add("room", groupOf.get(chat.room) || chat.room, activity, signal);
    if (!chat.room || chat.kind === "worker") add("bot", chat.bot, activity, signal);
  }
  for (const item of data.items || []) {
    const chat = chats.get(item.chat);
    const task = !bots.get(item.bot)?.paused &&
      (requests.has(item.id) || (item.state === "needs_you" && !(item.snoozed > Date.now())));
    const signal = task ? 0 : item.state === "working" ? 2 : 3;
    const time = item.last_active || item.updated;
    if (chat?.room) add("room", groupOf.get(chat.room) || chat.room, time, signal);
    else add("bot", item.bot, time, signal);
  }
  return activity;
}

export function sidebarHostChoices(panels) {
  return panels.filter((panel) => panel.ready
    ? sidebarCatalog(panel.data).length > 0 : panel.savedRows?.length);
}

export function sidebarRows(panels, freshPanel, freshData, scene) {
  const bots = [];
  const rooms = [];
  let complete = true;
  for (const panel of panels) {
    const writable = panel.ready && !panel.offline && !panel.closed;
    const data = panel === freshPanel ? freshData : panel.data;
    const liveCatalog = panel.ready || panel === freshPanel;
    let known;
    if (liveCatalog) {
      const expected = data.bots.filter((b) => !b.archived).length +
        data.rooms.filter((r) => !r.archived && !r.main).length;
      known = sidebarCatalog(data);
      if (known.length !== expected) complete = false;
    } else {
      known = keptCatalog(panel.savedRows);
      if (!known.length || panel.savedRows.some((row) => !row.id)) complete = false;
    }
    const activity = writable && liveCatalog ? activityByRow(data, panel, scene) : new Map();
    for (const r of known) {
      const key = rowKey(panel.host.key, r.kind, r.id);
      const { signal, time } = activity.get(key) || idle;
      const entry = { ...r, key, host: panel.host.key, panel, writable: Boolean(writable), signal, time,
        environment: liveCatalog ? data.environmentId : panel.savedEnvironment, root: data?.root };
      (r.kind === "bot" ? bots : rooms).push(entry);
    }
  }
  return { rows: manualOrder([...bots, ...rooms]), complete };
}

export function displayRows(catalog, { hidden, pins, options, sort, query, floating, protectedRows, engaged, preview }) {
  const pinned = new Set(pins.keys);
  const rows = catalog.filter((r) => {
    if (hidden.has(r.host)) return false;
    const popped = floating.get(r.host)?.has(r.key);
    if (options.hidePopped && popped && !query) return false;
    if (query) {
      return (r.name + " " + r.folder).toLowerCase().includes(query) ||
        r.related.some((c) => c.title?.toLowerCase().includes(query));
    }
    if (r.kind === "room" || pinned.has(r.key)) return true;
    if (options.hidePaused && r.x.paused) return false;
    const current = r.panel.active && r.panel.bot?.id === r.id &&
      (!r.panel.parentRoom || r.panel.chat?.kind === "worker");
    return !options.hideSleeping || r.signal < 3 || current || popped || protectedRows?.has(r.key);
  });
  const ordered = sortRows(rows, sort);
  const settled = engaged?.sort === sort ? heldOrder(engaged.keys, ordered) : ordered;
  if (preview?.sort !== sort) return settled;
  const rank = new Map(preview.keys.map((key, i) => [key, i]));
  return settled.sort((a, b) => (rank.get(a.key) ?? Infinity) - (rank.get(b.key) ?? Infinity) || 0);
}

export function hostRoot(root, panel) {
  return root.filter((group) => group.panel === panel).map((group) =>
    group.folder ? { ...group, kind: "folder", id: group.folder } : group.ordered[0],
  );
}

const positionKey = (row) => row.kind + ":" + row.id;

// A filtered row with a saved slot still occupies that slot when comparing drops.
function includeSavedRows(shown, entries, slots) {
  if (!Array.isArray(slots) || !slots.length) return shown;
  const saved = new Set(slots);
  const rows = new Map(entries.map((entry) => [positionKey(entry), entry]));
  for (const row of shown) rows.set(positionKey(row), row);
  return shown.filter((row) => !saved.has(positionKey(row))).concat(
    slots.flatMap((key) => rows.has(key) ? [rows.get(key)] : []),
  );
}

export function hostSavedRoot(root, catalog, panel, manual) {
  if (!manual) return hostRoot(root, panel);
  // The store places a Manual drop within the complete host order, including
  // unfiled rows hidden by filters before their first placement is saved.
  const rows = catalog.filter((row) => row.panel === panel && !row.folder);
  const saved = arrangeRows([panel], rows, { keys: [] }, "", "manual");
  return hostRoot(saved.rootBeforePins, panel);
}

export function savedFolderMembers(folders, catalog, panel, name, manual) {
  const shown = folders.find((group) => group.panel === panel && group.folder === name)?.ordered || [];
  const stored = panel.data?.sidebarMembers;
  return manual && stored && Object.hasOwn(stored, name) ? includeSavedRows(
    shown,
    catalog.filter((row) => row.panel === panel && row.folder === name),
    stored[name],
  ) : shown;
}

export function seedVisiblePlacement(root, folders, panel) {
  return {
    visibleRoot: hostRoot(root, panel).map(positionKey),
    visibleFolders: folders.filter((group) => group.panel === panel)
      .map(({ folder, ordered }) => ({ folder, visible: ordered.map(positionKey) })),
  };
}

export function arrangeRows(panels, rows, pins, query, sort) {
  const slots = new Map();
  const folders = new Map();
  const groups = new Map();
  for (const panel of panels) {
    for (const name of panel.data?.folders || []) {
      const key = rowKey(panel.host.key, "folder", name);
      const group = { key, folder: name, panel, ordered: [] };
      groups.set(key, group);
      folders.set(key, group);
    }
  }
  const choices = new Map();
  for (const r of rows) {
    const group = folders.get(rowKey(r.host, "folder", r.folder));
    if (group) group.ordered.push(r);
    else groups.set(r.key, { key: r.key, folder: "", panel: r.panel, ordered: [r] });
    choices.set(r.key, r);
  }
  for (const [key, folder] of folders) {
    if (query && !folder.ordered.length && !folder.folder.toLowerCase().includes(query)) {
      groups.delete(key);
      continue;
    }
    if (sort === "manual" && !query) {
      const stored = folder.panel.data.sidebarMembers;
      const members = stored && Object.hasOwn(stored, folder.folder) ? stored[folder.folder] : null;
      if (Array.isArray(members)) {
        const ranks = new Map(members.map((member, i) => [member, i]));
        folder.ordered.sort((a, b) =>
          (ranks.get(a.kind + ":" + a.id) ?? -1) - (ranks.get(b.kind + ":" + b.id) ?? -1),
        );
      } else folder.ordered.sort((a, b) => (a.x.position || 0) - (b.x.position || 0) ||
        (a.created || 0) - (b.created || 0) ||
        (a.kind + ":" + a.id).localeCompare(b.kind + ":" + b.id));
    }
  }
  if (sort === "manual" && !query) {
    for (const panel of panels) {
      for (const local of panel.data?.sidebarLoose || []) {
        const sep = local.indexOf(":");
        const key = rowKey(panel.host.key, local.slice(0, sep), local.slice(sep + 1));
        if (groups.has(key)) slots.set(key, groups.get(key));
      }
    }
  }
  const root = [...groups.values()].filter((g) => !slots.has(g.key)).concat([...slots.values()]);
  const pinned = new Set(pins.keys);
  const withoutPins = (group) => ({ ...group, ordered: group.ordered.filter((r) => !pinned.has(r.key)) });
  const top = pins.keys.flatMap((key) => {
    const folder = groups.get(key);
    if (folder?.folder) return [{ ...withoutPins(folder), pinned: true }];
    const row = choices.get(key);
    return row ? [{ key, panel: row.panel, folder: "", ordered: [row], pinned: true }] : [];
  });
  const loose = root.filter((g) => !pinned.has(g.key)).map(withoutPins);
  const groupsShown = pins.folded && !query ? loose : [...top, ...loose];
  return {
    hasPins: top.length > 0,
    groups: groupsShown,
    visible: groupsShown.flatMap((g) => g.folder && g.panel.fold?.[g.folder] === true && !query ? [] : g.ordered),
    loose: loose.filter((g) => !g.folder).flatMap((g) => g.ordered),
    root: root.filter((g) => !pinned.has(g.key)),
    rootBeforePins: root,
    folders: [...folders.values()].filter((folder) => groups.has(folder.key)),
  };
}
