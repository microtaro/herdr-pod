import { placeRow, rowKey } from "./sidebar-order.js";

function pinIdentity(key) {
  try {
    const parts = JSON.parse(key);
    if (Array.isArray(parts)) return parts;
  } catch {}
  return [];
}

export function resolvedPinKeys(keys, environments) {
  return keys.map((key) => {
    const [host, kind, id, environment] = pinIdentity(key);
    return environment && environments.get(host) === environment ? rowKey(host, kind, id) : key;
  });
}

export function storedPinKeys(keys, environments) {
  return keys.flatMap((key) => {
    const parts = pinIdentity(key);
    if (parts.length === 4) return [key];
    const environment = environments.get(parts[0]);
    return parts.length === 3 && environment ? [JSON.stringify([...parts, environment])] : [];
  });
}

export function pinState(value) {
  return {
    folded: value?.folded === true,
    keys: Array.isArray(value?.keys) ? [...new Set(value.keys.filter((k) => typeof k === "string"))] : [],
  };
}
// A range starts at the last plain or Ctrl click, even when Shift reverses direction.
export function selectedRows(visible, chosen, anchor, target, shift, plain) {
  const keyOf = (row) => row.key ?? row.id;
  const key = keyOf(target);
  const start = visible.findIndex((row) => keyOf(row) === anchor);
  const end = visible.findIndex((row) => keyOf(row) === key);
  if (shift) {
    if (start < 0 || end < 0) return { rows: [target], anchor: key };
    return { rows: visible.slice(Math.min(start, end), Math.max(start, end) + 1), anchor };
  }
  const current = !chosen.length && plain && start >= 0 ? [visible[start]] : chosen;
  const rows = current.some((row) => keyOf(row) === key)
    ? current.filter((row) => keyOf(row) !== key)
    : [...current, target];
  return { rows, anchor: key };
}
export function renameFolderPin(pins, before, after) {
  const old = "folder:" + before;
  return { ...pins, keys: pins.keys.flatMap((k) => (k !== old ? [k] : after ? ["folder:" + after] : [])) };
}
// A filtered pin retains its slot while the visible pins trade places.
export function moveListedPin(pins, listed, key, target, after = false) {
  const next = placeRow(listed, key, target, after);
  if (next === listed) return pins;
  const visible = new Set(listed);
  let at = 0;
  return { ...pins, keys: pins.keys.map((id) => visible.has(id) ? next[at++] : id) };
}

// Include the next folder for hosts that store folder positions separately.
export function folderPosition(placement, source, target, after) {
  const order = placeRow(placement, source, target, after);
  if (order === placement) return null;
  const rest = order.slice(order.indexOf(source) + 1);
  const folder = rest.find((key) => key.startsWith("folder:"));
  const colon = target.indexOf(":");
  return {
    rootBefore: rest[0] || "",
    before: folder?.slice(7) || "",
    relative: { kind: target.slice(0, colon), id: target.slice(colon + 1), after },
  };
}

export function shiftFolder(visible, name, direction, placement = visible) {
  const source = "folder:" + name;
  const index = visible.indexOf(source);
  const target = visible[index + direction];
  if (index < 0 || !target) return null;
  return folderPosition(placement, source, target, direction > 0);
}
