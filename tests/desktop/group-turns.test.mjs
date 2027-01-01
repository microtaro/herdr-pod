import test from "node:test";
import assert from "node:assert/strict";
import { groupAudience, groupReplyDraft } from "../../mods/bots/mentions.js";
import { GroupAnswers, GroupTurnDetails } from "../../mods/bots/group-turn-state.js";

test("reply addresses a current group member before the existing draft", () => {
  const members = [{ id: "a", name: "A new" }, { id: "b", name: "B" }, { id: "c", name: "A new joined" }];
  const draft = groupReplyDraft("a", "@B please check", members);
  assert.equal(draft, "@A new\t@B please check");
  assert.deepEqual(groupAudience(draft, "mention", members).ids, ["a", "b"]);
  for (const block of ["> @B", "# Title", "```\n@B\n```", "- - -", "~~~\n@B\n~~~"])
    assert.equal(groupReplyDraft("a", "   " + block, members), "@A new\n\n" + block);
  assert.equal(groupReplyDraft("a", "@B", [...members, { id: "d", name: "A new, Jr" }]), "@A new\n@B");
  assert.equal(groupReplyDraft("former", "@B please check", members), "@B please check");
});

function waitForResult() {
  let settle;
  const result = new Promise((resolve) => { settle = resolve; });
  return { result, settle };
}

test("collapsing or leaving cannot apply a late detail to a reopened turn", async () => {
  const state = new GroupTurnDetails();
  const row = { id: 13, turnId: "turn", expandable: true };
  const old = waitForResult();
  const reopen = waitForResult();
  const response = (text) => ({ items: [{ itemId: "message-13", turnScope: { kind: "turn", turnItemId: "turn" },
    body: { kind: "message", role: "assistant", blocks: [{ type: "text", text }] } }] });
  const notify = () => {};
  const error = (e) => assert.fail(e);
  const toggle = (scope, fetch) => state.toggle(scope, row, fetch, () => true, notify, error);
  let cancelled;
  const pending = toggle("host one/room", (read) => { cancelled = read; return old.result; });
  await toggle("host one/room", () => assert.fail("collapsing started a second read"));
  assert.equal(cancelled.cancelled, true);
  const fresh = toggle("host one/room", () => reopen.result);
  old.settle(response("old"));
  await pending;
  assert.equal(state.get("host one/room", row).body, undefined);
  reopen.settle(response("fresh"));
  await fresh;
  assert.equal(state.get("host one/room", row).body, "fresh");

  let otherRead;
  const other = waitForResult();
  const leaving = toggle("host two/room", (read) => { otherRead = read; return other.result; });
  state.cancelPending();
  assert.equal(otherRead.cancelled, true);
  other.settle(response("other"));
  await leaving;
  assert.equal(state.get("host two/room", row), undefined);
  assert.equal(state.get("host one/room", row).body, "fresh");
  await state.toggle("host one/room", { ...row, id: 15, expandable: false }, () => assert.fail("complete row fetched"),
    () => true, notify, error);
});

test("a late approval failure cannot release a newer answer or a different host's seat", () => {
  const state = new GroupAnswers();
  const first = { chat: "seat", id: "first", message: 1 };
  const next = { chat: "seat", id: "next", message: 2 };
  const old = state.begin("one", first);
  const sent = state.begin("one", next);
  state.begin("two", next);
  assert.equal(state.settle(old, null), null);
  assert.equal(state.holds("one", next), true);
  assert.equal(state.settle(sent, { approvalId: "next", groupAnswer: { chat: "seat", operationId: "x", message: 1 } }), false);
  assert.equal(state.holds("one", next), false);
  assert.equal(state.holds("two", next), true);

  const accepted = state.begin("one", next);
  assert.equal(state.settle(accepted, { approvalId: "next", groupAnswer: { chat: "seat", operationId: "x", message: 2 } }), true);
  assert.equal(state.holds("one", next), true);
  state.prune("one", []);
  assert.equal(state.holds("one", next), false);
  assert.equal(state.holds("two", next), true);
});

import { replyActions, audienceForDraft, withReply } from "../../mods/bots/reply.js";
import { ChatDrafts } from "../../mods/bots/chat-draft.js";

test("the same finished answer offers both a leading mention and a quoted reply", () => {
  const drafts = new ChatDrafts({ getItem: () => null, setItem() {}, removeItem() {} });
  drafts.open("one");
  let body = "@B 確認";
  let focused = 0;
  let current = true;
  const v = { chat: { bot: "b" }, drafts, room: { revision: 3, mode: "mention" },
    inputs: { message: { value: () => body, set_value: (next) => { body = next; }, focus: () => focused++ } } };
  let members = [{ id: "a", name: "A" }, { id: "b", name: "B" }];
  const row = { role: "agent", turnId: "turn", id: 18, delivery: "saved" };
  const actions = () => replyActions(v, row, { bot: "a" }, "A", "以前の回答", false,
    () => current, () => members, () => "Codex");
  const [[mention, , address], [reply, , quote]] = actions();
  assert.deepEqual([mention, reply], ["mention", "reply"]);
  quote();
  assert.deepEqual(drafts.state.reply,
    { name: "A", text: "以前の回答", id: 18, bot: "a", sourceBot: "a", revision: 3 });
  assert.deepEqual(audienceForDraft(body, v.room, members, drafts.state).ids, ["b"]);
  assert.match(withReply(drafts.state.reply, body), /> 以前の回答\n\n@B 確認$/);
  members[0].name = "A2";
  address();
  assert.equal(body, "@A2\t@B 確認");
  assert.equal(drafts.state.reply.id, 18);
  assert.deepEqual(audienceForDraft(body, v.room, members, drafts.state).ids, ["a", "b"]);
  assert.equal(audienceForDraft("@A2\t/compact @B", v.room, members, drafts.state).command, true);
  assert.equal(focused, 2);
  members = members.slice(1);
  body = "退室後";
  address();
  assert.equal(body, "退室後");
  current = false;
  members.unshift({ id: "a", name: "別ホストの A" });
  address();
  assert.equal(body, "退室後");
  assert.deepEqual(actions(), []);
  current = true;
  v.room = null;
  assert.deepEqual(actions().map(([key]) => key), ["reply"]);
  actions()[0][2]();
  assert.equal(drafts.state.reply.name, "Codex");
  assert.equal(drafts.state.reply.bot, undefined);
});

test("a completed detail reopens without another RPC even after disconnect", async () => {
  const state = new GroupTurnDetails();
  const row = { id: 18, turnId: "turn", expandable: true };
  let reads = 0;
  const toggle = (scope) => state.toggle(scope, row, async () => {
    reads++;
    return { items: [{ itemId: "message-18", turnScope: { kind: "turn", turnItemId: "turn" },
      body: { kind: "message", role: "assistant", blocks: [{ type: "text", text: scope }] } }] };
  }, () => true, () => {}, assert.fail);
  await toggle("one");
  await toggle("one");
  assert.equal(state.get("one", row), undefined);
  state.cancelPending();
  await toggle("two");
  await toggle("one");
  assert.equal(state.get("one", row).body, "one");
  assert.equal(state.get("two", row).body, "two");
  assert.equal(reads, 2);
});

test("formatted group addresses keep preview and delivery in sync", () => {
  const members = [{ id: "a", name: "Aki" }, { id: "b", name: "Beni" }];
  for (const body of [
    "**@Aki** 確認",
    "_**@Aki**_。",
    "**宛先 @Aki...**",
    "[@Aki](doc)",
    "@Aki’s task",
    "@Aki—start",
    "@Aki…",
    "質問 @Aki**です",
    "設計[@Aki]",
    "@Aki...",
    "@Aki–ok",
  ]) {
    const audience = groupAudience(body, "b", members);
    assert.equal(audience.ids.join(""), "a", body);
    assert.equal(audience.explicit, true, body);
  }
  for (const body of [
    "**@everyone** 確認",
    "注意 @everyone…",
    "*@everyone*さん",
    "**@Aki** と **@Beni**",
  ]) {
    const audience = groupAudience(body, "b", members);
    assert.equal(audience.ids.join(""), "ab", body);
    assert.equal(audience.explicit, true, body);
  }
  for (const body of [
    "ログ @Aki.js",
    "ログ @Aki...js",
    "**@Aki**.js",
    "メモ @Aki's task",
    "[@Aki]: doc",
    "test[@Aki]",
    "logs/**@everyone**",
    "note @everyone**",
    "[@everyone]",
    "注意 @everyone—check",
    "**@everyone**—check",
    "**@everyone*",
    "**@Aki**x",
    "`**@Aki**`",
    "> **@Aki**",
    "foo)***@everyone***",
    "id/**@everyone**",
    "/src[@Aki]",
  ]) {
    const audience = groupAudience(body, "b", members);
    assert.equal(audience.ids.join(""), "b", body);
    assert.equal(audience.explicit, false, body);
  }
});
