// Host-qualified keys are used for UI identity. Only the local kind and ID go to a host.
export function rowKey(host, kind, id) {
  return JSON.stringify([host, kind, id]);
}

export function sortRank(entry) {
  return entry.sidebarRank ?? (entry.position > 0 ? entry.position : undefined);
}

const names = typeof Intl !== "undefined" && typeof Intl.Collator === "function"
  ? new Intl.Collator(undefined, { sensitivity: "base" }) : null;
const baseName = (name) => name.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

export function manualOrder(rows) {
  return [...rows].sort((a, b) =>
    (a.rank ?? -1) - (b.rank ?? -1) || (b.created || 0) - (a.created || 0),
  );
}

export function sortRows(rows, sort) {
  const ordered = manualOrder(rows);
  if (sort === "name") ordered.sort((a, b) => names ? names.compare(a.name, b.name) : baseName(a.name).localeCompare(baseName(b.name)));
  if (sort === "smart" || sort === "recent") {
    ordered.sort((a, b) => {
      const rank = sort === "smart" ? a.signal - b.signal : 0;
      return rank || Math.max(b.time, b.created || 0) - Math.max(a.time, a.created || 0);
    });
  }
  return ordered;
}

export function heldOrder(previous, rows) {
  const positions = new Map(rows.map((r, i) => [r.key, i]));
  const existing = new Set(previous);
  const ordered = [];
  function appendNew(start) {
    for (let i = start; i < rows.length && !existing.has(rows[i].key); i++) ordered.push(rows[i]);
  }
  appendNew(0);
  for (const key of previous) {
    const at = positions.get(key);
    if (at === undefined) continue;
    ordered.push(rows[at]);
    appendNew(at + 1);
  }
  return ordered;
}

// Replace only the visible slots; preserve ranks on the unchanged prefix.
export function placeRanks(rows, order) {
  const ranks = new Map(rows.map((r) => [r.key, r.rank]));
  const shown = order.filter((key) => ranks.has(key));
  const moving = new Set(shown);
  const changes = [];
  let next = 0;
  let last = -Infinity;
  let lastStayed = true;
  for (const place of rows) {
    const key = moving.has(place.key) ? shown[next++] : place.key;
    const slot = place.rank ?? -1;
    const stayed = key === place.key && (slot > last || (lastStayed && slot === last));
    const rank = stayed || (slot > last && slot >= 0) ? slot : Math.max(last, -1) + 1;
    if (!stayed && rank !== ranks.get(key)) changes.push({ key, rank });
    last = rank;
    lastStayed = stayed;
  }
  return changes;
}

export function placeRows(order, sources, target, after = false) {
  const moving = new Set(sources);
  const remaining = order.filter((key) => !moving.has(key));
  const at = remaining.indexOf(target);
  if (at < 0 || remaining.length + sources.length !== order.length) return order;
  remaining.splice(at + Number(after), 0, ...sources);
  return remaining.every((key, index) => key === order[index]) ? order : remaining;
}

export function placeRow(order, source, target, after = false) {
  return placeRows(order, [source], target, after);
}

function replayMove(now, shown, moved) {
  const rest = now.filter((key) => key !== moved);
  const at = shown.indexOf(moved);
  const next = rest.indexOf(shown[at + 1]);
  rest.splice(next < 0 ? rest.indexOf(shown[at - 1]) + 1 : next, 0, moved);
  return rest;
}

export function rankChanges(every, shown, moved, complete) {
  const rows = manualOrder(every);
  const byKey = new Map(rows.map((r) => [r.key, r]));
  const here = new Set(shown);
  const current = rows.filter((r) => here.has(r.key));
  const order = moved && current.some((r) => r.key === moved)
    ? replayMove(current.map((r) => r.key), shown.filter((key) => byKey.has(key)), moved)
    : shown;
  let changes = placeRanks(rows, order);
  if (changes.some(({ key }) => !here.has(key) && (!complete || !byKey.get(key).writable))) {
    changes = placeRanks(current, order);
  }
  return changes.flatMap(({ key, rank }) => {
    const row = byKey.get(key);
    return row.writable ? [{ row, rank }] : [];
  });
}

export async function settleWrites(writes) {
  let failed = false;
  let firstError;
  const results = await Promise.allSettled(writes.map((write) => Promise.resolve().then(write).catch((error) => {
    if (!failed) {
      failed = true;
      firstError = error;
    }
    throw error;
  })));
  if (failed) throw firstError;
  return results.map((result) => result.value);
}

export function checkWriteResult(result) {
  if (result?.errors?.length) throw Error(result.errors.join("\n"));
  return result;
}

export function sameSidebarRow(a, b) {
  return !!a && !!b && a.key === b.key && a.environment === b.environment && a.root === b.root;
}

export function retainSelection(visible, selected, anchorRow) {
  const current = new Map(visible.map((row) => [row.key, row]));
  const rows = selected.flatMap((row) => {
    const result = current.get(row.key);
    return sameSidebarRow(row, result) ? [result] : [];
  });
  const anchor = visible.find((row) => sameSidebarRow(anchorRow, row)) || rows[0] || null;
  return { rows, anchor };
}

export function selectionUnchanged(current, started) {
  return current.length === started.length && started.every((row) =>
    current.some((candidate) => sameSidebarRow(row, candidate)),
  );
}

export function selectionFromMenu(list, menu) {
  return list.selectionChange === menu.selectionChange && selectionUnchanged(list.selected, menu.rows);
}

export function contextSelection(list, item) {
  if (list.selected.length > 1 && list.selected.some((row) => sameSidebarRow(row, item))) return list.selected;
  list.selected = [item];
  list.anchorRow = item;
  list.plain = false;
  list.selectionChange = (list.selectionChange || 0) + 1;
  return list.selected;
}

export function visibleSelection(visible, selected) {
  const keys = new Set(selected.map((item) => item.key));
  return visible.filter((item) => keys.has(item.key));
}

function hasFolderDropAnchor(target, place) {
  return place !== "inside" && target.kind !== "unfiled";
}

export function folderDropMembers(source, target, place, pins) {
  if (!hasFolderDropAnchor(target, place)) return source;
  const pinned = new Set(pins);
  return source.filter((item) => !pinned.has(item.key));
}

export function folderDrop(source, target, place, manual, placementIn) {
  const folder = target.kind === "folder" && place !== "inside" ? "" : target.folder || "";
  const anchor = hasFolderDropAnchor(target, place);
  const sameFolder = source.every((item) => item.folder === folder);
  const positional = anchor && (manual || sameFolder);
  let moving = positional ? source : source.filter((item) => item.folder !== folder);
  if (positional && sameFolder && placementIn) {
    const keys = placementIn(folder).map((item) => item.key);
    if (placeRows(keys, moving.map((item) => item.key), target.key, place === "after") === keys)
      moving = [];
  }
  return { folder, positional, moving };
}

export function hasSavedRoot(panel) {
  return Boolean(panel.data?.sidebarLoose?.length);
}

export function rootDropPlan(rows, source, target, after) {
  if (source.panel === target.panel && (source.panel.data?.folders?.length || hasSavedRoot(source.panel))) {
    return { mode: "placement", panel: source.panel, rootRelative: { kind: target.kind, id: target.id, after } };
  }
  if (hasSavedRoot(source.panel) || hasSavedRoot(target.panel)) return { mode: "unavailable" };
  const visible = rows.filter((entry) => !hasSavedRoot(entry.panel)).map((entry) => entry.key);
  return { mode: "rank", visible, order: placeRow(visible, source.key, target.key, after) };
}

export function syncRowFocus(list, cx) {
  if (list.focusing || (list.focus.size === list.focusKeys.size &&
    [...list.focusKeys].every((key) => list.focus.has(key)))) return;
  list.focusing = true;
  cx.spawn(async (c) => {
    try {
      await c.sleep(0);
      let changed = false;
      for (const [key, handle] of list.focus) {
        if (!list.focusKeys.has(key)) {
          handle.release();
          list.focus.delete(key);
          changed = true;
        }
      }
      for (const key of list.focusKeys) {
        if (list.focus.has(key)) continue;
        list.focus.set(key, c.focus_handle());
        changed = true;
      }
      if (changed) c.notify();
    } finally {
      list.focusing = false;
    }
  });
}

export function moveWorkBot(bots, id, direction, loose = []) {
  const ordered = manualOrder(bots.filter((b) => !b.archived).map((b) => ({ ...b, rank: sortRank(b) })));
  const placed = new Map(loose.map((key, index) => [key, index + 1]));
  ordered.sort((a, b) => (placed.get("bot:" + a.id) || 0) - (placed.get("bot:" + b.id) || 0));
  const ids = ordered.map((b) => b.id);
  const at = ids.indexOf(id);
  if (at < 0 || !ids[at + direction]) return null;
  return placeRow(ids, id, ids[at + direction], direction > 0);
}

let orderQueue = Promise.resolve();

export function serializeOrder(save) {
  if (globalThis.navigator?.locks?.request) return navigator.locks.request("bots.sidebarOrder", save);
  const next = orderQueue.then(save);
  orderQueue = next.catch(() => {});
  return next;
}

export async function writeRanks(every, shown, moved, complete, write) {
  return settleWrites(rankChanges(every, shown, moved, complete).map(({ row, rank }) => () =>
    write(row, { action: "rank", entries: [{ kind: row.kind, id: row.id, rank, expected: row.rank ?? null }] }),
  ));
}

export function visibleHostScope(hosts, stored, legacy) {
  if (Array.isArray(stored?.visible)) return new Set(stored.visible.filter((id) => hosts.includes(id)));
  if (stored || !Array.isArray(legacy)) return new Set();
  const hidden = new Set(legacy);
  return hosts.some((id) => hidden.has(id)) ? new Set(hosts.filter((id) => !hidden.has(id))) : new Set();
}

export function normalizedHostScope(hosts, stored, legacy) {
  const selected = visibleHostScope(hosts, stored, legacy);
  return { visible: selected.size ? [...selected] : null };
}
