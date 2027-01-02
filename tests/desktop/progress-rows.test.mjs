import assert from "node:assert/strict";
import test from "node:test";
import { foldedProgress } from "../../mods/bots/progress-rows.js";

const ask = (id, more = {}) => ({ id, chat: "c", role: "owner", body: "依頼", delivery: "sent", created: id, ...more });
const row = (id, role, reply_to, more = {}) => ({ id, chat: "c", role, reply_to, body: role + id, delivery: "saved", created: id, ...more });
const folded = (rows, running) => [...foldedProgress(rows, running)];

test("words before the answer fold only after the turn ends", () => {
  const rows = [row(2, "progress", 1), row(3, "tool", 1), row(4, "progress", 1), row(5, "tool", 1)];
  assert.deepEqual(folded([ask(1, { delivery: "running" }), ...rows], true), []);
  assert.deepEqual(folded([ask(1), ...rows, row(6, "agent", 1)]), [2, 4]);
});

test("a turn without an answer keeps its last words in sight", () => {
  const rows = [row(2, "progress", 1), row(3, "tool", 1), row(4, "progress", 1)];
  assert.deepEqual(folded([ask(1, { delivery: "failed" }), ...rows]), [2]);
  assert.deepEqual(folded([ask(1, { delivery: "failed" }), ...rows, row(5, "tool", 1)]), [2]);
});

test("plans and open questions never fold", () => {
  const rows = [row(2, "progress", 1, { purpose: "asked" }), row(3, "tool", 1), row(4, "progress", 1), row(5, "tool", 1), row(6, "progress", 1)];
  assert.deepEqual(folded([ask(1, { delivery: "failed" }), ...rows]), [4]);
});

test("words next to the answer and around a follow-up stay", () => {
  assert.deepEqual(folded([ask(1), row(2, "progress", 1), row(3, "progress", 1), row(4, "agent", 1)]), []);
  const steer = ask(3, { steer: 1, reply_to: 1, finished: 40 });
  const rows = [row(10, "progress", 1), row(20, "tool", 1), row(30, "progress", 1), row(41, "tool", 1),
    row(50, "progress", 1), row(60, "tool", 1), row(70, "progress", 1), row(80, "tool", 1), row(90, "agent", 1)];
  assert.deepEqual(folded([ask(1), steer, ...rows]), [10, 70]);
});

test("a turn that Claude began by itself has no opener on the page", () => {
  const rows = [ask(1), row(2, "agent", 1), row(4, "progress", 3), row(5, "tool", 3)];
  assert.deepEqual(folded(rows, true), []);
  assert.deepEqual(folded([...rows, row(6, "agent", 3)], true), [4]);
});
