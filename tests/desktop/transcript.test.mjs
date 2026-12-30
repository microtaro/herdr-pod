import { test } from "node:test";
import assert from "node:assert/strict";
import { GroupTranscripts, groupPeerLine, groupMessageId, sendAgainTarget, unaskedGroupPost } from "../../mods/bots/model.js";

test("Send again is bound to a proven unspent attempt in this conversation", () => {
  const card = { execution: 2, notStarted: 1, resent: 0 };
  const row = { chat: "c", id: 100, delivery: "failed" };
  assert.equal(sendAgainTarget(row), null);
  assert.deepEqual(sendAgainTarget({ ...row, runCard: card }), { sessionId: "c", runId: "2" });
  for (const change of [{ notStarted: 0 }, { resent: 1 }, { execution: null }])
    assert.equal(sendAgainTarget({ ...row, runCard: { ...card, ...change } }), null);
  assert.equal(sendAgainTarget({ ...row, runCard: card, delivery: "running" }), null);
});

test("a note belongs to the room, even though its history uses the first bot's chat", () => {
  const note = { role: "owner", purpose: "note", delivery: "saved", chat: "first-seat" };
  assert.equal(unaskedGroupPost(note), true);
  assert.equal(unaskedGroupPost({ ...note, role: "notice" }), false);
  for (const delivery of ["queued", "running", "failed", "sent"]) {
    assert.equal(unaskedGroupPost({ role: "owner", chat: note.chat, delivery }), false);
  }
});

test("a new group post gets its own UUID", () => {
  const ids = new Set(Array.from({length: 128}, groupMessageId));
  assert.equal(ids.size,128);
  for (const id of ids) assert.match(id, /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/);
});

test("peer lines use the stored speaker and target, independent of the current roster", () => {
  const peer = { author: {kind:"bot",name:"甲"}, turns: [{botName:"乙"}] };
  assert.equal(groupPeerLine({ ...peer, requester: {name:"甲"} }), "甲 が 乙 に質問しました");
  assert.equal(groupPeerLine({ ...peer, requester: {name:"甲",told:true} }), "甲 が 乙 に伝えました");
  assert.equal(groupPeerLine({ ...peer, answeredBy: {name:"丙"} }), "甲 が 丙 の返信を読みました");
  assert.equal(groupPeerLine({ ...peer, fromItems:true }), "甲 が項目の更新を読みました");
  assert.equal(groupPeerLine(peer), "甲 がフォローアップしました");
});

const data = { root: "C:\\記録", revision: "a", messages: [{ id: 41, body: "最新" }] };
const group = { id: "room" };
const thread = { id: "topic", main: group.id };

test("a room, a thread and a different data directory cannot share a transcript", () => {
  const cache = new GroupTranscripts();
  cache.remember(data, group);
  assert.deepEqual(cache.read(data, thread), []);
  assert.deepEqual(cache.read(data, { ...group, archived: 1 }), []);
  assert.deepEqual(cache.read(data, null), []);
  assert.deepEqual(cache.read({ ...data, root: "別" }, group), []);
  cache.remember({ ...data, messages: [{ id: 42 }] }, thread);
  assert.deepEqual(cache.read(data, { ...thread, main: "other" }), []);
  assert.deepEqual(cache.read(data, thread), [{ id: 42 }]);
  assert.deepEqual(cache.read(data, group), data.messages);
});

test("earlier pages do not replace the last page, and changes invalidate it", () => {
  const cache = new GroupTranscripts();
  cache.remember(data, group, 0);
  cache.remember({ ...data, messages: [{ id: 1 }] }, group, 41);
  assert.deepEqual(cache.read(data, group), data.messages);
  assert.deepEqual(cache.read({ ...data, revision: "b" }, group), []);
  cache.remember({ ...data, messages: [] }, group);
  assert.deepEqual(cache.read(data, group), []);
  cache.remember(data, group);
  cache.clear();
  assert.deepEqual(cache.read(data, group), []);
});

test("reading a room keeps it among the sixteen most recent rooms", () => {
  const cache = new GroupTranscripts();
  for (let id = 1; id <= 16; id++) cache.remember(data, { id });
  assert.deepEqual(cache.read(data, { id: 1 }), data.messages);
  cache.remember(data, { id: 17 });
  assert.deepEqual(cache.read(data, { id: 1 }), data.messages);
  assert.deepEqual(cache.read(data, { id: 2 }), []);
  assert.deepEqual(cache.read(data, { id: 17 }), data.messages);
});

test("room updates preserve other histories and streams across merged changes", () => {
  const cache = new GroupTranscripts();
  const a = { id: "a", room: group.id }, b = { id: "b", room: thread.id };
  const state = { ...data, chats: [a, b], rooms: [group, thread], streams: [{chat:"a"}, {chat:"b"}] };
  cache.remember(state, group);
  cache.remember({ ...state, messages: [{ id: 42 }] }, thread);
  const next = cache.merge(state, { revision: "b", changedRooms: [thread.id],
    rooms: [{ ...thread, title: "更新" }], chats: [{ ...b, latest: 43 }], streams: [] });
  assert.equal(next.messages, state.messages);
  assert.equal(next.chats[1].latest, 43);
  assert.equal(next.rooms[1].title, "更新");
  assert.deepEqual(next.streams, [{chat:"a"}]);
  assert.deepEqual(cache.read(next, thread), []);
  assert.equal(cache.read(next, group), state.messages);
  const last = cache.merge(next, { revision: "c", changedRooms: [group.id, thread.id],
    rooms: [group, thread], chats: [a, b], messages: [{ id: 44 }], streams: [{chat:"b"}] });
  assert.deepEqual(last.messages, [{ id: 44 }]);
  assert.deepEqual(cache.read(last, group), []);
  assert.deepEqual(last.streams, [{chat:"b"}]);
});

import { roomTimeline, answerRevision } from "../../mods/bots/room-timeline.js";

test("late replies land once beside the post seen at receipt, with a link to the question", () => {
  const a = { requestId: "r", answerAfter: 3, answeredAt: 50, reply: { text: "42" } };
  const first = { id: 1, role: "owner", body: "元の質問", remoteAsks: [a], copies: [{ id: 2 }] };
  const later = { id: 3, role: "owner", body: "次の質問" };
  const local = { id: 4, role: "agent", reply_to: 2, created: 60 };
  const messages = [first, later, local];
  const rows = roomTimeline(messages);
  assert.deepEqual(
    rows.map((m) => m.id),
    [1, 3, "reply-r", 4],
  );
  assert.deepEqual(rows[2].quote, { id: 1, text: first.body });
  assert.equal(rows[3].quote, null);
  assert.equal(rows[3].answers, 1);
  assert.equal(roomTimeline([first]).length, 1);
  const next = roomTimeline([{ ...later, priorAnswers: [{ id: first.id, text: first.body, ask: a }] }]);
  assert.deepEqual(next[1].quote, rows[2].quote);
  assert.equal(next[1].peerAnswer.reply.text, "42");
  assert.equal(answerRevision(messages), answerRevision(next));
  assert.notEqual(answerRevision(messages), answerRevision([later]));
  assert.deepEqual(
    messages.map((m) => m.id),
    [1, 3, 4],
  );
});
test("only the first delayed answer in a run quotes the question, and adjacent answers do not", () => {
  const msg = {
    id: 7,
    role: "owner",
    body: "質問",
    remoteAsks: [4, 2].map((n) => ({
      requestId: String(n),
      answeredAt: n,
      answerAfter: 7,
      reply: { text: String(n) },
    })),
  };
  const rows = roomTimeline([msg]);
  assert.deepEqual(
    rows.map((r) => r.id),
    [7, "reply-2", "reply-4"],
  );
  assert.equal(
    rows.some((r) => r.quote),
    false,
  );
  const m = roomTimeline([msg, { id: 9, role: "owner" }, { id: 10, role: "agent", reply_to: 7 }]);
  assert.equal(m.at(-1).quote.id, 7);
});
