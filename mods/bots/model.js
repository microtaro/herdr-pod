export const names = {
  needs_you: "対応が必要",
  working: "進行中",
  waiting: "待機中",
  planned: "予定",
  done: "完了",
  canceled: "キャンセル",
  closed: "クローズ",
  snoozed: "スヌーズ中",
  stale: "停滞",
};
export const sections = ["needs_you", "working", "waiting", "planned", "snoozed", "stale", "closed"];
export const defaultFolded = ["planned", "snoozed", "stale", "closed"];
export const states = Object.keys(names).slice(0, 6);
export const eventNames = {
  add: "追加",
  ask: "質問",
  answer: "回答",
  state: "状態",
  note: "理由",
  comment: "コメント",
  request: "Worker の提案",
  link: "関連資料",
  worker: "Worker",
  report: "作業報告",
  snooze: "スヌーズ",
  unsnooze: "スヌーズを解除",
  assign: "担当変更",
  send: "依頼",
};
export const faces = "A1 B1 D1 E1 F1 G1 H1 H2 I1 J1 K2 L2 M1 N1 O1 P3 Q1 R3 T1".split(" ");
/** @type {Array<`#${string}`>} */
export const colors = [
  "#b3dbf4",
  "#ffffff",
  "#c9b8e8",
  "#f4c4cf",
  "#f8cfa8",
  "#f6e3a1",
  "#c5dfb5",
  "#b5e3d8",
  "#8fa3b8",
  "#3a3f4b",
  "#1f2126",
];
export function activityAt(item, now) {
  return Math.max(item.last_active ?? item.updated, item.snoozed <= now ? item.snoozed : 0);
}
export function section(item, now = Date.now()) {
  if (["done", "canceled"].includes(item.state)) return "closed";
  if (item.snoozed > now) return "snoozed";
  if (
    item.stale_days != null &&
    !item.open_work &&
    ["planned", "working", "waiting"].includes(item.state) &&
    now - activityAt(item, now) >= item.stale_days * 86400000
  )
    return "stale";
  return item.state;
}
// A host snapshot already holds the list. Opening the group reveals its
// remaining rows. Keep this in the panel so opening one item doesn't reset it.
export function itemPreview(count, opened, search) {
  const expanded = opened && !search;
  const shown = search || expanded || count < 7 ? count : 5;
  return { shown, more: count - shown, fewer: expanded && count >= 7 };
}

export function groupItems(tasks, now = Date.now()) {
  const groups = Object.create(null);
  for (const id of sections) groups[id] = [];
  for (const item of tasks) groups[section(item, now)]?.push(item);
  for (const id of sections)
    groups[id].sort((a, b) =>
      id === "snoozed"
        ? a.snoozed - b.snoozed || b.id - a.id
        : b.unseen - a.unseen || activityAt(b, now) - activityAt(a, now) || b.id - a.id,
    );
  return groups;
}
export function termFor(ch, terms) {
  return (
    ch?.address &&
    terms.find(
      (t) =>
        t.address === ch.address &&
        t.state === "live" &&
        t.labels?.bots_chat === ch.id &&
        t.labels?.bots_run === ch.token,
    )
  );
}
export function status(b, data, terms) {
  const chats = data.chats.filter((c) => c.bot === b.id && !c.closed);
  const live = chats.map((c) => termFor(c, terms)).filter(Boolean);
  if (data.requests?.some((r) => data.items.some((i) => i.id === r.item && i.bot === b.id)))
    return "needs_you";
  if (
    data.approvals?.some(a=>chats.some(c=>a.chat===c.id)) ||
    data.items.some((x) => x.bot === b.id && section(x) === "needs_you") ||
    live.some((t) => t.status === "blocked")
  )
    return "needs_you";
  if (live.some((t) => t.status === "working")) return "working";
  if (b.paused) return "paused";
  if (chats.some((c) => c.running && !termFor(c, terms))) return data.separateCore ? "working" : "missing";
  if (chats.some((c) => c.queued)) return "queued";
  if (chats.some((c) => c.retry_message)) return "quota";
  if (chats.some((c) => c.last_delivery === "failed")) return "failed";
  if (!live.length && chats.some((c) => c.last_delivery === "stopped")) return "stopped";
  return "idle";
}
export function stamp(ms) {
  const d = new Date(ms);
  return [d.getHours(), d.getMinutes()].map((x) => String(x).padStart(2, "0")).join(":");
}
export function dateTime(ms) {
  const d = new Date(ms);
  return d.getMonth() + 1 + "/" + d.getDate() + " " + stamp(ms);
}
export const nonce = () => Date.now().toString(36) + Math.random().toString(36).slice(2);

// A retry reuses the same post ID. The embedded JS engine can lack Web Crypto.
// This identifies a message, never a credential or permission.
export function groupMessageId() {
  if (globalThis.crypto?.randomUUID) return globalThis.crypto.randomUUID();
  return "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, (key) => {
    const digit = Math.floor(Math.random() * 16);
    return (key === "x" ? digit : (digit & 3) | 8).toString(16);
  });
}

export function sendAgainTarget(row) {
  const card = row.runCard;
  if (!row.chat || row.delivery !== "failed" || !card?.notStarted || card.resent || !card.execution)
    return null;
  return { sessionId: row.chat, runId: String(card.execution) };
}

// rooms::post stores an unaddressed post on the first seat for history only.
// The current reply mode and the absence of a finished reply say nothing about its recipients.
export function unaskedGroupPost(message) {
  return message.role === "owner" && message.purpose === "note";
}

export function groupPeerLine(message) {
  const member = message.turns?.[0]?.botName;
  const name = (message.author?.kind === "bot" && message.author.name) || member || "";
  if (message.requester) {
    const action = message.requester.told ? "に伝えました" : "に質問しました";
    return message.requester.name + " が " + (member || name) + " " + action;
  }
  if (message.fromItems) return name + " が項目の更新を読みました";
  if (message.answeredBy) return name + " が " + message.answeredBy.name + " の返信を読みました";
  return name + " がフォローアップしました";
}

// As in Orca's useBotGroupTranscript, show the last page while re-reading it.
// A thread has its own room in the local database. Keep only message rows,
// never the previous room's approvals, controls, drafts or stream state.
export class GroupTranscripts {
  constructor() {
    this.recent = new Map();
  }
  key(data, room) {
    if (!data.root || !data.revision || !room || room.archived) return null;
    return JSON.stringify([data.root, data.revision, room.main || room.id, room.id]);
  }
  remember(data, room, before) {
    const key = this.key(data, room);
    if (!key || before || !data.messages) return;
    this.recent.delete(key);
    this.recent.set(key, data.messages);
    if (this.recent.size > 16) this.recent.delete(this.recent.keys().next().value);
  }
  read(data, room) {
    const key = this.key(data, room);
    const rows = this.recent.get(key);
    if (!rows) return [];
    this.recent.delete(key);
    this.recent.set(key, rows);
    return rows;
  }
  merge(data, update) {
    if (!update.changedRooms) {
      if (data.revision !== update.revision || data.root !== update.root) this.clear();
      return update;
    }
    const rooms = new Set(update.changedRooms);
    const next = { ...data, ...update };
    delete next.changedRooms;
    for (const key of ["rooms", "chats"]) {
      const rows = new Map(update[key].map((row) => [row.id, row]));
      next[key] = data[key].map((row) => rows.get(row.id) || row);
    }
    if (update.streams) {
      const seats = new Set(update.chats.map((row) => row.id));
      next.streams = [...data.streams.filter((row) => !seats.has(row.chat)), ...update.streams];
    }
    const retained = new Map();
    for (const [key, rows] of this.recent) {
      const [root, revision, groupId, id] = JSON.parse(key);
      if (root === data.root && revision === data.revision && !rooms.has(id))
        retained.set(JSON.stringify([root, next.revision, groupId, id]), rows);
    }
    this.recent = retained;
    return next;
  }
  clear() {
    this.recent.clear();
  }
}
