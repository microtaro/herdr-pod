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
function transcriptIdentity(data, room) {
  if (!data.environmentId || !data.root || !room || room.archived || !Number.isSafeInteger(room.revision)) return null;
  const members = data.chats.filter((chat) => chat.room === room.id && !chat.closed).map((chat) => chat.id).sort();
  const remote = (room.remoteMembers || []).map((member) => JSON.stringify([
    member.environmentId, member.botId, member.chatSessionId,
  ])).sort();
  return {
    scope: JSON.stringify([data.root, data.environmentId, room.main || room.id, room.id]),
    members: JSON.stringify([members, remote]),
    revision: room.revision,
  };
}

export function groupTranscriptPage(data, room) {
  const identity = transcriptIdentity(data, room);
  if (!identity || !Array.isArray(data.messages) ||
      data.messages.some((row) => !Number.isSafeInteger(row.roomSequence)))
    return null;
  const messages = data.messages.filter((row) => !row.retainedRoomReply).sort(transcriptOrder);
  const first = messages.find((row) => row.roomPage) || messages[0];
  return { ...identity, messages, retainedReplies: data.messages.filter((row) => row.retainedRoomReply),
    earlier: first?.olderThan || 0, start: first?.pageStart || 0, replyCursor: first?.roomReplyCursor || 0 };
}

function transcriptOrder(a, b) {
  return a.roomSequence - b.roomSequence || Number(a.role === "agent") - Number(b.role === "agent") || a.id - b.id;
}

function transcriptRows(previous, incoming) {
  const key = (row) => row.role === "agent" && row.turnId ? "reply:" + row.turnId : row.id;
  const rows = new Map(previous.map((row) => [key(row), row]));
  for (const row of incoming) rows.set(key(row), row);
  return [...rows.values()].sort(transcriptOrder);
}

export async function completeGroupReplies(data, room, read, current) {
  if (!data.roomReplyNext) return data;
  const identity = transcriptIdentity(data, room);
  if (!identity) return null;
  const messages = [...data.messages];
  for (let next = data.roomReplyNext; next;) {
    if (!current()) return null;
    const slice = await read(next);
    if (!current()) return null;
    const found = transcriptIdentity(slice, slice.rooms?.find((entry) => entry.id === room.id));
    if (found?.scope !== identity.scope || found?.members !== identity.members || found?.revision !== identity.revision ||
        !Array.isArray(slice.messages) || slice.messages.some((row) => row.role !== "agent" ||
          !Number.isSafeInteger(row.roomSequence) || row.roomSequence < next.floor || row.roomSequence > next.end)) return null;
    messages.push(...slice.messages);
    const cursor = slice.roomReplyNext;
    if (cursor && (cursor.after <= next.after || ["floor", "start", "end", "through", "revision", "carryAfter"]
      .some((key) => cursor[key] !== next[key]))) return null;
    next = cursor;
  }
  return { ...data, messages: transcriptRows([], messages), roomReplyNext: undefined };
}

export function readBoundGroupReplies(snapshot, chat, previous, read, current) {
  const seat = snapshot.chats?.find((row) => row.id === chat);
  const room = seat?.room && snapshot.rooms?.find((row) => row.id === seat.room && !row.archived);
  if ((seat?.room && (seat.closed || !room)) || (snapshot.roomReplyNext && !seat)) {
    // Always pass the membership snapshot on, even when it revokes the
    // previous room. Its obsolete transcript cannot hold up that change.
    return { ...snapshot, messages: [], roomReplyNext: undefined };
  }
  if (!snapshot.roomReplyNext) return snapshot;
  const root = snapshot.root ?? previous.root;
  const environmentId = snapshot.environmentId ?? previous.environmentId;
  if (!room || !root || !environmentId) return null;
  return completeGroupReplies({ ...snapshot, root, environmentId }, room, (roomReplyPage) => read({
    expectedRoot: root, expectedEnvironment: environmentId, chat, room: room.id, roomReplyPage,
  }), current);
}

export function syncPostFocus(view, cx) {
  const posts = new Set((view.data.messages || []).filter((m) => m.role === "owner" || m.role === "agent").map((m) => m.id));
  for (const [id, handle] of view.postFocus) {
    if (!posts.has(id)) {
      handle.release();
      view.postFocus.delete(id);
    }
  }
  for (const id of posts) if (!view.postFocus.has(id)) view.postFocus.set(id, cx.focus_handle());
  if (!posts.has(view.messageMenu)) view.messageMenu = null;
  if (!posts.has(view.messageHover)) view.messageHover = null;
}

export function showConversationPanel(view, panel) {
  if (view.panel !== panel) view.cancelSidebarOpen();
  view.panel = panel;
  if (panel === 2) view.mode = "home";
}

export function joinGroupTranscript(current, page, before = 0) {
  if (!page) return current;
  if (!current || current.scope !== page.scope) return before ? current : page;
  if (current.revision > page.revision) return current;
  if (before) {
    if (current.members !== page.members || current.earlier !== before ||
        (page.earlier && page.earlier <= before) || page.messages.some((row) => row.roomSequence >= -before)) return current;
    return { ...current, revision: page.revision, earlier: page.earlier, start: page.start || current.start,
      messages: transcriptRows(page.messages, current.messages) };
  }
  const first = page.messages[0];
  const joins = !first || current.messages.some((row) => row.id === first.id && row.roomSequence === first.roomSequence);
  if (!joins || current.members !== page.members) return page;
  if (!first) return { ...current, revision: page.revision };
  // The new page owns its covered range. An old reply may have moved there
  // with the same operation id, or a previous row may have been removed.
  const old = current.messages.filter((row) => row.roomSequence < page.start);
  const retained = page.retainedReplies.filter((row) => row.roomSequence >= current.start);
  return { ...page, earlier: current.start < page.start ? current.earlier : page.earlier,
    start: Math.min(current.start, page.start), messages: transcriptRows(old, [...retained, ...page.messages]) };
}

export class GroupTranscripts {
  constructor() {
    this.recent = new Map();
  }
  key(data, room) {
    if (!data.root || !data.revision || !room || room.archived) return null;
    return transcriptIdentity(data, room)?.scope ?? JSON.stringify([data.root, data.revision, room.main || room.id, room.id]);
  }
  accept(data, room, before, current) {
    const page = !before && groupTranscriptPage(data, room);
    const next = page ? joinGroupTranscript(current, page) : null;
    if (next) data.messages = next.messages;
    this.remember(data, room, before, next);
    return next;
  }
  remember(data, room, before, page = null) {
    const key = this.key(data, room);
    if (!key || before || !data.messages) return;
    if (page) {
      const identity = transcriptIdentity(data, room);
      if (!identity || page.scope !== identity.scope || page.members !== identity.members || page.revision !== identity.revision) return;
    }
    this.recent.delete(key);
    this.recent.set(key, page ?? data.messages);
    if (this.recent.size > 16) this.recent.delete(this.recent.keys().next().value);
  }
  lookup(data, room) {
    const key = this.key(data, room);
    const entry = this.recent.get(key);
    if (!entry) return null;
    if (!Array.isArray(entry)) {
      const identity = transcriptIdentity(data, room);
      if (!identity || entry.members !== identity.members || entry.revision !== identity.revision) return null;
    }
    this.recent.delete(key);
    this.recent.set(key, entry);
    return entry;
  }
  read(data, room) {
    const entry = this.lookup(data, room);
    return entry?.messages ?? entry ?? [];
  }
  merge(data, update) {
    // Home snapshots omit editor choices. Keep the host default together
    // with its candidates, and only within the same backing store.
    const sameStore = data.root && data.environmentId &&
      data.root === update.root && data.environmentId === update.environmentId;
    if (!update.changedRooms) {
      if (data.revision !== update.revision || data.root !== update.root)
        for (const [key, rows] of this.recent) if (Array.isArray(rows)) this.recent.delete(key);
      return sameStore && data.choices && !("choices" in update) ? { ...update, choices: data.choices } : update;
    }
    const rooms = new Set(update.changedRooms);
    const next = { ...data, ...update };
    if (!("choices" in update) && (next.root !== data.root || next.environmentId !== data.environmentId))
      delete next.choices;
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
      if (!Array.isArray(rows)) {
        retained.set(key, rows);
        continue;
      }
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

// Requests and answers use local message numbers. Cache only for this window,
// server, chat and page. A freshly opened page always reads the stored result.
export function requestReading(card, previous, sentAt, now) {
  if (!card.messageId || !previous?.outcome || !sentAt || now - sentAt < 86400000) return card;
  return previous;
}

export function requestTarget(data, card) {
  if (card.client || !card.messageId || !data.bots.some(b => b.id === card.toBotId && !b.archived)) return null;
  const chats = data.chats.filter(c => c.bot === card.toBotId && !c.closed);
  return chats.find(c => card.chatId ? c.id === card.chatId : c.kind === "home") || null;
}

export function requestState(card) {
  if (card.client) {
    if (!card.messageId) return "接続できませんでした";
    if (card.outcome==="dropped") return "辞退";
    if (card.outcome==="unanswered") return "未回答";
    if (card.outcome) return "";
    if (!card.clientKnown) return (card.client.computer?.trim() || "相手のコンピューター")+"で承認待ち";
    return card.held ? "あなたの承認待ち" : card.delivered ? "配信済み" : "";
  }
  if (!card.messageId) return "送信失敗";
  if (card.outcome === "answered") return "回答済み";
  if (card.outcome === "posted") return "投稿済み";
  if (card.outcome === "unanswered" && card.purpose === "handoff") return "";
  if (["dropped","stopped","unanswered","failed","closed"].includes(card.outcome)) return "中断";
  return card.permission ? "承認待ち" : "進行中";
}

// Only read replies via the sender. A client's numeric id may coincide with
// a local request, but is never a valid lookup key on its own.
export function watchRequests(v,cx,origin) {
  const {rpc,cid,data}=v;
  const scope=JSON.stringify([v.sidebarScope,origin,cid,v.page]);
  if (v.requestCache?.scope!==scope || v.requestCache.rpc!==rpc || v.requestCache.session!==rpc.session)
    v.requestCache={scope,rpc,session:rpc.session,entries:new Map()};
  if (!origin || v.closed || !v.active || v.offline || v.bot?.shareViewer || v.mode!=="home" || v.room) return;
  const cache=v.requestCache, seen=new Set();
  for (const row of data.messages || []) {
    const a=row.card?.botRequest;
    if (row.chat!==cid || row.role!=="outgoing" || !a?.messageId) continue;
    const bot=!a.client && data.bots.find(b=>b.id===a.toBotId && !b.archived);
    if (!bot && !a.client) continue;
    const home=bot && data.chats.find(c=>c.bot===bot.id && c.kind==="home" && !c.closed);
    const id=JSON.stringify([a.messageId,a.toBotId,a.client]);
    seen.add(row.id);
    const prev=cache.entries.get(row.id);
    const same=prev?.id===id;
    if (same && prev.value?.outcome && row.created && Date.now()-row.created>=86400000) continue;
    const stamp=JSON.stringify([a.client && data.revision,bot?.revision,bot?.paused,home?.id,home?.running,
      home?.latest,a.outcome,a.mailIds,a.answer]);
    if (same && stamp===prev.stamp) continue;
    const entry={id,stamp,value:same && prev.value || null};
    cache.entries.set(row.id,entry);
    const active=()=>v.requestCache===cache && cache.entries.get(row.id)===entry &&
      !v.closed && v.active && !v.offline && v.cid===cid && v.rpc===rpc && rpc.session===cache.session &&
      v.data.environmentId===origin.expectedEnvironment && v.data.root===origin.expectedRoot;
    cx.spawn(async c=>{
      if (!active()) return;
      try {
        const out=await rpc.call("bots.request.outcome",{...origin,chat:cid,messageId:a.messageId,
          ...(a.client?{onClient:true}:{})});
        if (!active() || !Array.isArray(out?.mailIds)) return;
        entry.value={outcome:out.outcome,chatId:out.chatId,answer:out.answer,
          mailIds:out.mailIds.map(String),held:out.held,delivered:out.delivered};
        c.notify();
      } catch { /* A failed reread must not replace the last reply. */ }
    });
  }
  for (const id of cache.entries.keys()) if (!seen.has(id)) cache.entries.delete(id);
}

export function requestRows(messages, chat, known, previous, now, entries, panels=[]) {
  const folded = new Set();
  const fresh = new Map();
  const rows = messages.map(m => {
    const raw = m.card?.botRequest;
    if (!raw || m.role !== "outgoing" || m.chat !== chat ||
        !raw.client && !known.some(b => b.id === raw.toBotId && !b.archived)) return m;
    const entry=entries?.get(m.id);
    const result=entry?.id===JSON.stringify([raw.messageId,raw.toBotId,raw.client]) && entry.value;
    const current=result ? {...raw,...result} : raw;
    const read = requestReading(current, previous.get(m.id), m.created, now);
    const reading=read.client ? {...read,clientKnown:!!read.client.installationId &&
      panels.some(p=>!p.closed && !p.offline && p.data?.environmentId===read.client.installationId)} : read;
    fresh.set(m.id, reading);
    for (const id of reading.mailIds || []) folded.add(String(id));
    return { ...m, requestReading: reading };
  });
  return { fresh, rows: rows.filter(m => m.purpose !== "superseded" && !(["answer","failure"].includes(m.role) && m.chat === chat && folded.has(String(m.id)))) };
}

export function sameMailView(view, origin, destination) {
  return !!(origin?.destination && destination && !view.closed && !view.offline &&
    view.mode === "records" && view.book === origin.book && view.cid === origin.chat &&
    view.host?.key === origin.host && view.rpc === origin.rpc && view.rpc.session === origin.session &&
    destination.expectedRoot === origin.destination.expectedRoot &&
    destination.expectedEnvironment === origin.destination.expectedEnvironment);
}

export function warningText(warning) {
  if (typeof warning === "string") return warning;
  const text = warning?.message || warning?.code || "連絡を確認してください。";
  const id = warning?.messageId ?? warning?.questionId;
  return id && !text.includes("#" + id) ? text + " (#" + id + ")" : text;
}
