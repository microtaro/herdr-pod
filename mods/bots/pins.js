// Pins are local to this desktop and host. Never move the underlying bot
// out of its folder when pinning it or sorting the pinned section.
export function pinState(value) {
  return {
    folded: value?.folded === true,
    keys: Array.isArray(value?.keys) ? [...new Set(value.keys.filter((k) => typeof k === "string"))] : [],
  };
}
export function pinKey(item) {
  return item.kind + ":" + item.id;
}
// A plain click navigates. Its row is the first selection if Ctrl-click follows.
// A range starts at the last plain or Ctrl click, even when Shift reverses direction.
export function selectedRows(visible, chosen, anchor, target, shift, plain) {
  const start = visible.findIndex((x) => x.id === anchor);
  const end = visible.findIndex((x) => x.id === target.id);
  if (shift) {
    if (start < 0 || end < 0) return { rows: [target], anchor: target.id };
    return { rows: visible.slice(Math.min(start, end), Math.max(start, end) + 1), anchor };
  }
  const keys = new Set(chosen.map((r) => r.id));
  if (plain && !keys.size && start >= 0) keys.add(anchor);
  if (keys.has(target.id)) keys.delete(target.id);
  else keys.add(target.id);
  return { rows: visible.filter((x) => keys.has(x.id)), anchor: target.id };
}
export function renameFolderPin(pins, before, after) {
  const old = "folder:" + before;
  return { ...pins, keys: pins.keys.flatMap((k) => (k !== old ? [k] : after ? ["folder:" + after] : [])) };
}
export function movePin(pins, keys, target) {
  const moving = new Set(keys);
  if (moving.has(target) || !pins.keys.includes(target) || keys.some((k) => !pins.keys.includes(k)))
    return pins;
  const others = pins.keys.filter((k) => !moving.has(k));
  others.splice(others.indexOf(target), 0, ...pins.keys.filter((k) => moving.has(k)));
  return { ...pins, keys: others };
}
// Compute activity once per snapshot, independently of the row order and folders.
export function activityIndex(data) {
  const entries = new Map();
  function get(key) {
    if (!entries.has(key)) entries.set(key, { time: 0, rank: 3 });
    return entries.get(key);
  }
  const pending = new Set((data.approvals || []).map((a) => a.chat));
  const tasks = new Set((data.requests || []).map((r) => r.item));
  const byChat = new Map();
  for (const chat of data.chats) {
    if (chat.closed) continue;
    const row = get(chat.room || chat.bot);
    row.time = Math.max(row.time, chat.latest_at || chat.created || 0);
    row.rank = Math.min(
      row.rank,
      pending.has(chat.id) ? 0 : chat.unread ? 1 : chat.running || chat.queued ? 2 : 3,
    );
    byChat.set(chat.id, row);
  }
  for (const item of data.items) {
    const row = byChat.get(item.chat) || get(item.bot);
    if (item.state === "needs_you" || tasks.has(item.id)) row.rank = 0;
    row.time = Math.max(row.time, item.last_active || item.updated || 0);
  }
  return entries;
}

export function sections(pins, bots, rooms, folders, query, sort, activity = new Map(), loose = []) {
  const pinned = new Set(pins.keys),
    lookup = new Map();
  const groups = new Map([...folders, ""].map((folder) => [folder, { folder, ordered: [] }]));
  function add(x, bot) {
    const key = (bot ? "bot:" : "room:") + x.id,
      item = { x, bot };
    if (pinned.has(key)) lookup.set(key, { folder: null, ordered: [item] });
    else groups.get(x.folder)?.ordered.push(item);
  }
  bots.forEach((b) => add(b, true));
  rooms.forEach((r) => add(r, false));
  const rest = [];
  for (const [folder, group] of groups) {
    if (query && !group.ordered.length) continue;
    group.ordered.sort(
      (a, b) => a.x.position - b.x.position || a.x.created - b.x.created || a.x.id.localeCompare(b.x.id),
    );
    if (sort === "name") group.ordered.sort((a, b) => a.x.name.localeCompare(b.x.name));
    if (sort === "smart" || sort === "recent")
      group.ordered.sort(({ x: a }, { x: b }) => {
        const left = activity.get(a.id),
          right = activity.get(b.id);
        const rank = sort === "smart" ? (left?.rank ?? 3) - (right?.rank ?? 3) : 0;
        return rank || Math.max(right?.time || 0, b.created || 0) - Math.max(left?.time || 0, a.created || 0);
      });
    if (folder && pinned.has("folder:" + folder)) lookup.set("folder:" + folder, group);
    else rest.push(group);
  }
  const top = pins.keys.map((k) => lookup.get(k)).filter(Boolean);
  const root = rest.flatMap((group) => group.folder
    ? [{ key: "folder:" + group.folder, group }]
    : group.ordered.map((entry) => ({
        key: (entry.bot ? "bot:" : "room:") + entry.x.id,
        group: { folder: "", ordered: [entry] },
      })));
  if (sort === "manual" && loose?.length) {
    const rank = new Map(loose.map((k, index) => [k, index + 1]));
    root.sort((a, b) => (rank.get(a.key) || 0) - (rank.get(b.key) || 0));
  }
  const rows = root.map((r) => r.group);
  return { hasPins: top.length > 0, root: root.map((r) => r.key), rows: pins.folded && !query ? rows : [...top, ...rows] };
}

// Include the next folder for hosts that only understand per-kind positions.
export function shiftFolder(order, name, direction) {
  const index = order.indexOf("folder:" + name);
  if (index < 0 || !order[index + direction]) return null;
  const rest = order.slice(direction < 0 ? index - 1 : index + 2);
  const folder = rest.find((key) => key !== "folder:" + name && key.startsWith("folder:"));
  return { rootBefore: rest[0] || "", before: folder?.slice(7) || "" };
}
