import { test } from "node:test";
import assert from "node:assert/strict";
import { groupHomeChat, groupMemberHome, groupRoomRename, threadRows } from "../../mods/bots/group-pick.js";
import { GroupTranscripts, completeGroupReplies, groupTranscriptPage, joinGroupTranscript,
  readBoundGroupReplies, showConversationPanel, syncPostFocus } from "../../mods/bots/model.js";
import { pendingWindowChat } from "../../mods/bots/sidebar-reveal.js";

const group = { id: "group", name: "班", revision: 5 };
const child = { id: "thread", name: "班 · 2", main: group.id, untitled: 1, revision: 5 };
const origin = { expectedRoot: "/store", expectedEnvironment: "environment" };

test("the main tab rename is versioned and the untitled thread label is never saved unchanged", () => {
  assert.equal(groupRoomRename(group, child, origin, "新規スレッド", "  新規スレッド "), null);
  assert.equal(groupRoomRename(group, child, origin, "新規スレッド", "  "), null);
  assert.equal(groupRoomRename(group, child, null, "新規スレッド", "題"), null);
  assert.equal(groupRoomRename(group, { ...child, main: "other" }, origin, "新規スレッド", "題"), null);
  assert.deepEqual(groupRoomRename(group, child, origin, "新規スレッド", " 題\n２ "), {
    op: "bots.groups.renameThread", args: { ...origin, groupId: group.id, threadId: child.id, title: "題\n２" },
  });
  const long = "字".repeat(63) + "🐋";
  assert.deepEqual(groupRoomRename(group, group, origin, "班", long), {
    op: "bots.groups.update", args: { ...origin, groupId: group.id, revision: 5, name: "字".repeat(63) },
  });
});

test("the group tab list keeps its saved thread order after the system clock moves back", () => {
  const first = { ...child, id: "first", threadOrder: 2, created: 50 };
  const second = { ...child, id: "second", threadOrder: 3, created: 30 };
  const data = { rooms: [second, group, first], bots: [{ id: "bot" }],
    chats: [group, first, second].map((room) => ({ id: "chat-" + room.id, room: room.id, bot: "bot" })) };
  assert.deepEqual(threadRows(data, group.id, null).map((item) => item.room.id), [group.id, first.id, second.id]);
});

test("a group face opens only the home session belonging to that member's saved host", () => {
  const bot = { id: "twin" };
  const local = { ready: true, host: { environmentId: "local" }, data: { environmentId: "local", bots: [bot], chats: [
    { id: "side", bot: bot.id, kind: "chat" }, { id: "home", bot: bot.id, kind: "home" },
  ] } };
  const other = { ...local, host: { environmentId: "other" }, data: { ...local.data, environmentId: "other" } };
  local.fleet = { panels: [local, other] };
  const remote = { environmentId: "other", botId: bot.id, chatSessionId: "home" };
  assert.equal(groupMemberHome(local, bot).target, local);
  assert.equal(groupMemberHome(local, bot).chat.id, "home");
  assert.equal(groupMemberHome(local, remote).target, other);
  assert.equal(groupMemberHome(local, { ...remote, chatSessionId: "missing" }), null);
  other.data.environmentId = "replaced";
  assert.equal(groupMemberHome(local, remote), null);
  other.data.environmentId = "other";
  other.offline = true;
  assert.equal(groupMemberHome(local, remote), null);
});

test("rechecking a group face after window handoff refuses a former home or disabled host", () => {
  const expected = { bot: "bot", chat: "before" };
  const old = { id: "before", bot: "bot", kind: "home" };
  const initial = { chats: [old], bots: [{ id: "bot" }], features: { bots: true } };
  assert.equal(groupHomeChat(initial, expected), old);
  assert.equal(groupHomeChat({ ...initial, features: { bots: false } }, expected), null);
  assert.equal(groupHomeChat({ ...initial, bots: [{ id: "bot", archived: true }] }, expected), null);
  assert.equal(groupHomeChat({ ...initial, chats: [{ ...old, bot: "different" }] }, expected), null);
  assert.equal(groupHomeChat({ ...initial, chats: [{ ...old, kind: "chat" }, { ...old, id: "after" }] }, expected), null);
});

test("leaving the conversation panel cancels a pending thread open even after going back", () => {
  const snapshot = { chats: [{ id: "main", room: group.id, bot: "bot" }, { id: "new", room: child.id, bot: "bot" }],
    bots: [{ id: "bot" }], rooms: [group, child] };
  const tabs = [{ chat: "main", id: group.id, kind: "room" }];
  const pending = { mode: "home", scope: "host", id: "main", target: "new", item: null, stamp: 1, at: 10 };
  for (const leave of [0, 2]) {
    const view = { panel: 1, stamp: 1, mode: "home", scope: "host", id: "main", now: 12,
      cancelSidebarOpen() { this.stamp++; } };
    assert.equal(pendingWindowChat(pending, view, snapshot, tabs).chat, "new");
    showConversationPanel(view, 1);
    assert.equal(pendingWindowChat(pending, view, snapshot, tabs).chat, "new");
    showConversationPanel(view, leave);
    assert.equal(pendingWindowChat(pending, view, snapshot, tabs), null);
    showConversationPanel(view, 1);
    assert.equal(pendingWindowChat(pending, view, snapshot, tabs), null);
  }
});

const row = (id, roomSequence, fields = {}) => ({ id, roomSequence, role: "owner", ...fields });
const data = (messages, opts = {}) => ({ root: "/store", environmentId: "environment", revision: "storage-revision",
  chats: [{ id: "seat", room: child.id }], messages, ...opts });
const page = (messages, opts, room = child) => groupTranscriptPage(data(messages, opts), room);

test("earlier pages join only the current room, storage, roster, revision and first sequence", () => {
  const current = page([row(6, 6, { olderThan: -6, pageStart: 6 }), row(7, 7)]);
  const old = [row(3, 3, { olderThan: -3, pageStart: 3 }), row(4, 4)];
  for (const response of [page(old, { environmentId: "different" }), page(old, { root: "/other" }),
    page(old, { chats: [{ id: "former", room: child.id }] }), page(old, {}, { ...child, revision: 4 }),
    page(old, {}, { ...child, id: "different" }), page([row(99, 6, { pageStart: 6 })])]) {
    assert.equal(joinGroupTranscript(current, response, -6), current);
  }
  assert.equal(joinGroupTranscript(current, page(old), -7), current);
  const added = joinGroupTranscript(current, page(old), -6);
  assert.equal(added.earlier, -3);
  assert.equal(added.start, 3);
  assert.deepEqual(added.messages.map((m) => m.id), [3, 4, 6, 7]);
  assert.equal(joinGroupTranscript(added, page(old), -6), added);
});

test("an overlapping recent page keeps loaded history and moves replies by operation id", () => {
  const current = page([row(3, 3, { olderThan: -3, pageStart: 3 }), row(10, 4, { role: "agent", turnId: "moved" }),
    row(5, 5), row(6, 6), row(7, 7, { body: "old" })]);
  const next = page([row(30, 4, { role: "agent", turnId: "extra", retainedRoomReply: true }),
    row(6, 6, { olderThan: -6, pageStart: 6, roomReplyCursor: 3 }), row(7, 7, { body: "new" }),
    row(11, 7, { role: "agent", turnId: "moved" }), row(8, 8)]);
  const merged = joinGroupTranscript(current, next);
  assert.deepEqual(merged.messages.map((m) => m.id), [3, 30, 5, 6, 7, 11, 8]);
  assert.equal(merged.messages.find((m) => m.id === 7).body, "new");
  assert.equal(merged.earlier, -3);
  assert.equal(merged.replyCursor, 3);
  assert.deepEqual(joinGroupTranscript(merged, page([])).messages, merged.messages);
  assert.deepEqual(joinGroupTranscript(merged, page([row(8, 9, { pageStart: 9 })])).messages.map((m) => m.id), [8]);
  assert.deepEqual(joinGroupTranscript(merged, { ...next, members: "different" }).messages, next.messages);
});

test("cached transcripts survive another room's write and reject changed seats or room versions", () => {
  const cache = new GroupTranscripts();
  const snapshot = data([row(3, 3, { pageStart: 3 })]);
  const saved = groupTranscriptPage(snapshot, child);
  cache.remember(snapshot, child, 0, saved);
  const reread = cache.merge(snapshot, { ...snapshot, revision: "unrelated-write", messages: [] });
  assert.equal(cache.lookup(reread, child), saved);
  assert.equal(cache.lookup({ ...reread, chats: [{ id: "new", room: child.id }] }, child), null);
  assert.equal(cache.lookup(reread, { ...child, revision: 6 }), null);
  assert.equal(cache.lookup({ ...reread, environmentId: "other" }, child), null);
});

test("a displayed snapshot is remembered before an empty or unrelated queued delta", () => {
  for (const variant of ["initial", "previous", "other room"]) {
    const cache = new GroupTranscripts();
    const first = { ...data([row(20, 20, { roomPage: true, pageStart: 20 })], { revision: "R" }), rooms: [child] };
    const old = { ...first, messages: variant === "previous" ? [row(20, 20, { body: "old", pageStart: 20 })] : [], revision: "old" };
    const prior = variant === "previous" ? cache.accept(old, child, 0) : null;
    const resumed = cache.merge(old, first);
    cache.accept(resumed, child, 0, prior);
    const delta = variant === "other room"
      ? { revision: "R.1", changedRooms: [group.id], rooms: [group], chats: [] }
      : { revision: "R", changedRooms: [], rooms: [], chats: [] };
    const same = cache.merge(resumed, delta);
    assert.equal(cache.lookup(same, group), null);
    assert.deepEqual(cache.lookup(same, child).messages, first.messages);
    assert.equal(cache.lookup({ ...same, chats: [{ id: "replacement", room: child.id }] }, child), null);
  }
});

test("recent and earlier pages accept bounded batches without moving an unrelated room's cursor", async () => {
  const next = { floor: 2, start: 5, end: 9, through: 180, after: 40, carryAfter: 20, revision: 5 };
  const first = row(5, 5, { olderThan: -5, roomPage: true, pageStart: 5, roomReplyCursor: 180 });
  const snapshot = { ...data([first]), rooms: [child], roomReplyNext: next };
  const reply = (id, sequence, extra = {}) => row(id, sequence, { role: "agent", turnId: "op-" + id, ...extra });
  const calls = [];
  const completed = await completeGroupReplies(snapshot, child, async (cursor) => {
    calls.push(cursor.after);
    return { ...snapshot, messages: [reply(cursor.after, 7), reply(cursor.after + 1, 3, { retainedRoomReply: true })],
      roomReplyNext: cursor.after === 40 ? { ...cursor, after: 80 } : null };
  }, () => true);
  assert.deepEqual(calls, [40, 80]);
  const ready = groupTranscriptPage(completed, child);
  assert.equal(ready.earlier, -5);
  assert.deepEqual(ready.messages.map((message) => message.id), [5, 40, 80]);
  assert.deepEqual(ready.retainedReplies.map((message) => message.id), [41, 81]);
  assert.equal(await completeGroupReplies(snapshot, child, async () => ({ ...snapshot, environmentId: "twin" }), () => true), null);
  assert.equal(await completeGroupReplies(snapshot, child, async () => ({ ...snapshot, messages: [], roomReplyNext: next }), () => true), null);
  let visible = true;
  assert.equal(await completeGroupReplies(snapshot, child, async () => {
    visible = false;
    return { ...snapshot, messages: [], roomReplyNext: null };
  }, () => visible), null);
});

test("closed seats and archived rooms keep snapshot metadata without fetching older replies", async () => {
  const departed = { id: "seat", room: child.id, closed: 1 };
  const base = { ...data([row(5, 5)]), rooms: [child], roomReplyNext: { after: 1 }, pending: [],
    flows: "metadata retained" };
  const dead = [{ ...base, chats: [departed] }, { ...base, rooms: [] },
    { ...base, rooms: [{ ...child, archived: 1 }] }];
  const noRead = () => assert.fail("closed or archived snapshots must not ask for a continuation");
  for (const snapshot of dead) {
    const update = await readBoundGroupReplies(snapshot, "seat", data([]), noRead, () => true);
    assert.equal(update.chats, snapshot.chats);
    assert.equal(update.rooms, snapshot.rooms);
    assert.equal(update.flows, base.flows);
    assert.deepEqual(update.messages, []);
    assert.equal(update.roomReplyNext, undefined);
  }
  const cursor = { floor: 2, start: 5, end: 9, through: 180, after: 40, carryAfter: 20, revision: 5 };
  const page = { ...base, roomReplyNext: cursor };
  const available = await readBoundGroupReplies(page, "seat", data([]), async (params) => {
    assert.deepEqual(params, { ...origin, chat: "seat", room: child.id, roomReplyPage: cursor });
    return { ...page, messages: [row(90, 5, { role: "agent" })], roomReplyNext: null };
  }, () => true);
  assert.deepEqual(available.messages.map((row) => row.id), [5, 90]);
});

test("earlier-page focus creation keeps loaded post handles and releases only removed posts", () => {
  let releases = 0;
  let handles = 0;
  const cx = { focus_handle() { return { serial: ++handles, release() { releases++; } }; } };
  const view = { data: { messages: [row(100, 100)] }, postFocus: new Map() };
  syncPostFocus(view, cx);
  const existing = view.postFocus.get(100);
  view.data.messages = [row(20, 20), row(21, 20, { role: "agent" }), ...view.data.messages];
  syncPostFocus(view, cx);
  assert.equal(view.postFocus.size, 3);
  assert.equal(view.postFocus.get(100), existing);
  assert.equal(releases, 0);
  view.data.messages = view.data.messages.slice(1);
  syncPostFocus(view, cx);
  assert.equal(view.postFocus.get(100), existing);
  assert.equal(releases, 1);
});
