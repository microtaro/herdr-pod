import { test } from "node:test";
import assert from "node:assert/strict";
import { ChatDrafts, draftKey, commentKey } from "../../mods/bots/chat-draft.js";
import {
  appearanceStep,
  chatAppearance,
  chatLimit,
  composerLayout,
} from "../../mods/bots/chat-appearance.js";
import { shiftFolder, pinState, selectedRows } from "../../mods/bots/pins.js";
import {
  adjacentMenu,
  itemWalk,
  localTime,
  nearestSlot,
  snoozeOptions,
  snoozeRange,
  snoozeTime,
  timeSlots,
  workerActivity,
  workerNote,
  workerSummary,
} from "../../mods/bots/work-view.js";
import { retryDelay } from "../../mods/bots/rpc.js";
import { arrangeRows, sidebarRows } from "../../mods/bots/sidebar-list.js";
import { rowKey, sortRows } from "../../mods/bots/sidebar-order.js";

const host = { key: "local" };
const env = { root: "d", environmentId: "one" };
const room = { room: "g", id: "seat-a" };
const group = draftKey(host, env, room);

function local() {
  const saved = new Map();
  return {
    getItem: (key) => saved.get(key) ?? null,
    setItem: (key, body) => saved.set(key, body),
    removeItem: (key) => saved.delete(key),
  };
}

test("a new view restores the same room's exact text, file paths and one-off audience", () => {
  const storage = local();
  const view = new ChatDrafts(storage);
  assert.equal(view.open(group), "");
  const body = " @Sora  確認\nつづき　🐋";
  view.edit(body);
  view.addFiles(group, ["/mnt/c/資料 1.webp", "/mnt/c/資料 1.webp"]);
  view.target(["sora", "wsl/yuki"], 5);
  const next = new ChatDrafts(storage);
  assert.equal(next.open(draftKey(host, env, { ...room, id: "seat-b" })), body);
  const sent = next.state;
  assert.deepEqual(sent, { body, files: ["/mnt/c/資料 1.webp"], members: ["sora", "wsl/yuki"], revision: 5 });
  for (const key of [
    draftKey({ key: "remote" }, env, room),
    draftKey(host, { ...env, environmentId: "two" }, room),
    draftKey(host, { ...env, root: "alt" }, room),
    draftKey(host, env, { room: "sub", id: "seat-a" }),
    draftKey(host, env, { id: "g" }),
    draftKey(host, env, { ...room, closed: true }),
    draftKey(host, {}, room),
  ]) {
    assert.equal(next.open(key), "");
    assert.deepEqual(next.state.files, []);
    assert.deepEqual(next.state.members, []);
  }
  assert.equal(next.sent(group, sent), false);
  assert.equal(view.open(group), "");
  assert.equal(storage.getItem(group), null);
});

test("a delayed send or a stale view cannot erase newer text", () => {
  const storage = local();
  const a = new ChatDrafts(storage);
  const b = new ChatDrafts(storage);
  a.open(group);
  a.edit("old");
  const sent = a.state;
  b.open(group);
  b.edit("new");
  a.sent(group, sent);
  a.edit("");
  assert.equal(a.open(group), "new");
  b.edit("");
  assert.equal(a.open(group), "");
});

test("a changed group requires a new choice, even when the selected bot still exists", () => {
  const view = new ChatDrafts(local());
  view.open(group);
  const bots = [{ id: "sora" }, { id: "yuki" }];
  view.target(["sora"], 2);
  view.open(group);
  assert.equal(view.stale({ revision: 2 }, bots), false);
  assert.equal(view.stale({ revision: 2 }, [bots[1]]), true);
  assert.equal(view.stale({ revision: 3 }, bots), true);
  assert.equal(view.stale(null, []), true);
  view.target(["yuki"], 3);
  assert.equal(view.stale({ revision: 3 }, bots), false);
  view.target([]);
  assert.equal(view.open(group), "");
  assert.equal(view.state.revision, null);
  assert.equal(view.stale({ revision: 4 }, []), false);
});

test("returning from a picker or a send cannot alter a different draft", () => {
  const storage = local();
  const view = new ChatDrafts(storage);
  view.open(group);
  view.edit("そのまま");
  view.target(["sora"], 1);
  const before = view.state;
  const alt = draftKey(host, env, { id: "other" });
  view.open(alt);
  view.addFiles(group, ["wrong"]);
  assert.deepEqual(view.state.files, []);
  view.open(group);
  view.target(["yuki"], 1);
  assert.equal(view.sent(group, before), false);
  const second = view.state;
  view.addFiles(group, ["追加"]);
  assert.equal(view.sent(group, second), false);
  const next = new ChatDrafts(storage);
  assert.equal(next.open(group), "そのまま");
  assert.deepEqual(next.state.members, ["yuki"]);
  assert.deepEqual(next.state.files, ["追加"]);
  assert.equal(next.sent(group, next.state), true);
  assert.equal(view.open(group), "");
  assert.deepEqual(view.state.files, []);
  assert.deepEqual(view.state.members, []);
});

test("file-only drafts are restored and removed independently for a comment and a conversation", () => {
  const storage = local();
  const view = new ChatDrafts(storage);
  const note = commentKey(host, env, { bot: "sora", id: 7 });
  for (const [key, path] of [
    [group, "group.webp"],
    [note, "note.png"],
  ]) {
    view.open(key);
    view.edit("仮");
    view.addFiles(key, [path]);
    view.edit("");
  }
  const next = new ChatDrafts(storage);
  next.open(note);
  assert.deepEqual(next.state.files, ["note.png"]);
  next.removeFile(group, "note.png");
  assert.deepEqual(next.state.files, ["note.png"]);
  next.removeFile(note, "note.png");
  assert.equal(storage.getItem(note), null);
  next.open(group);
  assert.deepEqual(next.state.files, ["group.webp"]);
  assert.equal(next.sent(group, next.state), true);
  assert.equal(storage.getItem(group), null);
});

test("a malformed draft cannot inherit another conversation's paths or recipients", () => {
  const storage = local();
  const view = new ChatDrafts(storage);
  const alt = draftKey(host, env, { id: "other" });
  view.open(group);
  view.addFiles(group, ["private"]);
  view.target(["sora"], 1);
  for (const raw of [
    "{",
    JSON.stringify({ body: "different", files: [], members: ["sora"], revision: null }),
  ]) {
    storage.setItem(alt, raw);
    assert.throws(() => view.open(alt));
    assert.deepEqual(view.state, { body: "", files: [], members: [], revision: null });
    view.open(group);
    assert.deepEqual(view.state.files, ["private"]);
  }
});

test("an exhausted store keeps the selected audience on screen and warns", () => {
  const warnings = [];
  const storage = local();
  storage.setItem = () => {
    throw Error("full");
  };
  const view = new ChatDrafts(storage, (message) => warnings.push(message));
  view.open(group);
  view.target(["sora"], 1);
  assert.equal(warnings.length, 1);
  assert.deepEqual(view.state.members, ["sora"]);
  assert.equal(storage.getItem(group), null);
});

test("chat text size and reading width are independent, including invalid settings", () => {
  assert.deepEqual(chatAppearance(null), { size: 13, width: "standard" });
  assert.deepEqual(chatAppearance({ size: 10, width: "wide" }), { size: 12, width: "wide" });
  assert.deepEqual(chatAppearance({ size: 31, width: "bad" }), { size: 28, width: "standard" });
  assert.equal(chatLimit(chatAppearance()), 736);
  assert.equal(chatLimit(chatAppearance({ size: 13, width: "wide" })), 960);
  assert.equal(chatLimit(chatAppearance({ width: "full" })), null);
  assert.deepEqual(["ctrl-=", "ctrl--", "ctrl-0", "enter"].map(appearanceStep), [1, -1, 0, undefined]);
});

test("320 px preserves the group target, permissions use More, model is icon-only", () => {
  assert.deepEqual(composerLayout(320, true, false), {
    compact: true,
    more: true,
    moveTarget: false,
    reserve: 194,
  });
  assert.equal(composerLayout(320, false, false).more, false);
  assert.equal(composerLayout(320, false, false).compact, true);
  assert.equal(composerLayout(260, true, false).moveTarget, true);
  assert.equal(composerLayout(660, true, true).compact, false);
});

test("plain click, Ctrl toggles and Shift ranges use the original visible anchor", () => {
  const rows = ["a", "b", "c", "d"].map((id) => ({ id }));
  const [a, b, c, d] = rows;
  const add = selectedRows(rows, [], "a", c, false, true);
  assert.deepEqual(add, { rows: [a, c], anchor: "c" });
  const expand = selectedRows(rows, add.rows, add.anchor, a, true, false);
  assert.deepEqual(expand, { rows: [a, b, c], anchor: "c" });
  const reverse = selectedRows(rows, expand.rows, expand.anchor, d, true, false);
  assert.deepEqual(reverse, { rows: [c, d], anchor: "c" });
  assert.deepEqual(selectedRows(rows, reverse.rows, reverse.anchor, c, false, false).rows, [d]);
  assert.deepEqual(selectedRows(rows, [], "b", b, false, true).rows, []);
  assert.deepEqual(selectedRows(rows, [], "b", d, false, false).rows, [d]);
  assert.deepEqual(selectedRows(rows, [], "deleted", d, true, true).rows, [d]);
});

test("comment drafts do not cross items, bots, rooms or computers", () => {
  const draft = new ChatDrafts(local());
  const item = { id: 1, bot: "sora" };
  const key = commentKey(host, env, item);
  draft.open(key);
  draft.edit("先の仕事へのコメント");
  for (const other of [
    group,
    commentKey(host, env, { ...item, id: 2 }),
    commentKey(host, env, { ...item, bot: "yuki" }),
    commentKey({ key: "remote" }, env, item),
  ])
    assert.equal(draft.open(other), "");
  assert.equal(draft.open(key), "先の仕事へのコメント");
});

test("manual folder order can cross loose rows but never pinned ones", () => {
  const bots = ["p", "a", "b"].map((id, position) => ({ id, name: id, position, created: 0, folder: "" }));
  const layout = (sort, list) => {
    const panel = { host, ready: true, data: {
      bots, rooms: [], items: [], folders: ["Office", "Doc"], sidebarLoose: list,
      chats: bots.map((b) => ({ id: "home-" + b.id, bot: b.id, kind: "home" })),
    } };
    const { rows } = sidebarRows([panel]);
    return arrangeRows([panel], sortRows(rows, sort), pinState({ keys: [rowKey(host.key, "bot", "p")] }), "", sort)
      .root.map(({ folder, ordered }) => folder ? "folder:" + folder : "bot:" + ordered[0].id);
  };
  const order = layout("manual", []);
  assert.deepEqual(order, ["folder:Office", "folder:Doc", "bot:a", "bot:b"]);
  assert.deepEqual(shiftFolder(order, "Doc", 1), { rootBefore: "bot:b", before: "", relative: { kind: "bot", id: "a", after: true } });
  assert.equal(shiftFolder(order, "Office", -1), null);
  const loose = ["bot:a", "folder:Doc", "bot:b"];
  assert.deepEqual(layout("manual", loose), ["folder:Office", ...loose]);
  assert.deepEqual(shiftFolder(layout("manual", loose), "Doc", -1), { rootBefore: "bot:a", before: "", relative: { kind: "bot", id: "a", after: false } });
  assert.deepEqual(layout("recent", loose), order);
});

test("item navigation includes hidden entries of the opening section and keeps their order", () => {
  const tasks = Array.from({ length: 9 }, (_, n) => ({
    id: n + 1,
    updated: n + 100,
    state: "planned",
    unseen: 0,
  }));
  tasks[6].state = "working";
  const walk = itemWalk(tasks, tasks[8]);
  assert.deepEqual(walk, [9, 8, 6, 5, 4, 3, 2, 1]);
  tasks[8].state = "done";
  assert.equal(walk[0], 9);
  assert.deepEqual(itemWalk(tasks, tasks[8]), [9]);
});

test("local presets round past 17:00, skip duplicate Mondays and respect month boundaries", () => {
  const times = (date, picker) => snoozeOptions(date, picker).map((o) => localTime(o[1]));
  assert.deepEqual(times(new Date(2026, 11, 27, 16, 59)), ["2026-12-27 18:00", "2026-12-28 09:00"]);
  assert.deepEqual(times(new Date(2026, 11, 28, 17), true), [
    "2026-12-28 20:00",
    "2026-12-29 09:00",
    "2027-01-04 09:00",
  ]);
  assert.deepEqual(times(new Date(2026, 11, 31, 22, 10)), [
    "2027-01-01 02:00",
    "2027-01-01 09:00",
    "2027-01-04 09:00",
  ]);
});

test("custom snooze offers valid quarter hours only and rejects invalid dates", () => {
  const start = new Date(2026, 11, 29, 23, 15).getTime();
  assert.deepEqual(timeSlots("2026-12-29", start), ["23:30", "23:45"]);
  assert.equal(timeSlots("2026-12-30", start).length, 96);
  for (const value of ["2026-12-29 23:15", "2026-12-29 24:01", "2027-02-29 11:30", "2028-01-01 09:00"])
    assert.equal(snoozeTime(value, start), null);
  assert.equal(localTime(snoozeTime("2026-12-30 09:00", start)), "2026-12-30 09:00");
});

test("snooze keeps its preferred slot, falls back at the limit and skips a spent day", () => {
  const start = new Date(2026, 11, 29, 23, 29).getTime();
  const { first } = snoozeRange(start);
  assert.equal(first, "2026-12-29");
  assert.equal(nearestSlot(timeSlots(first, start), "09:00"), "23:30");
  assert.equal(nearestSlot(timeSlots(first, start), "23:45"), "23:45");
  assert.equal(snoozeRange(start + 16 * 60000).first, "2026-12-30");
  const early = new Date(2026, 11, 29, 4, 36).getTime();
  assert.equal(nearestSlot(timeSlots(snoozeRange(early).last, early), "09:00"), "04:30");
  assert.equal(nearestSlot([], "09:00"), null);
});

test("the snooze submenu fits beside the status list only on a wide, tall panel", () => {
  assert.equal(adjacentMenu({ width: 1024, right: 342, height: 620 }), true);
  assert.equal(adjacentMenu({ width: 320, right: 320, height: 750 }), false);
  assert.equal(adjacentMenu({ width: 724, right: 278, height: 430 }), true);
  assert.equal(adjacentMenu({ width: 723, right: 278, height: 430 }), false);
  assert.equal(adjacentMenu({ width: 900, right: 278, height: 420 }), false);
});

test("worker summary counts open work, then completed work with failures", () => {
  const chip = (...states) => workerSummary(states.map((state) => ({ state })));
  assert.equal(chip("waiting", "reported"), "回答待ち 1");
  assert.equal(chip("running", "waiting", "reported"), "回答待ち 1 · Worker 2");
  assert.equal(chip("running", "reported"), "Worker 1");
  assert.equal(chip("running", "failed"), "Worker 1");
  assert.equal(chip("failed", "reported"), "完了 1 · 失敗 1");
});

test("a worker awaiting its receipt or missing a report stays open", () => {
  const uncertain = { id: 1, state: "waiting", start_issue: "unconfirmed" };
  const idle = { id: 2, state: "running", idle: 1 };
  assert.equal(workerSummary([uncertain, idle]), "受領不明 1 · 待機中 1");
  assert.equal(workerActivity({ ...uncertain, state: "running" }), "受領不明");
  assert.equal(workerActivity({ state: "running", deadline: 70, ready: null }), "起動中");
  assert.equal(workerActivity({ state: "reported", idle: true }), "");
  assert.equal(workerActivity({ state: "waiting" }), "");
});

test("pending permission is attributed to the visible worker and silence stays out of the report", () => {
  const rows = [
    { id: 2, state: "running" },
    { id: 3, state: "reported", ended: 90 },
  ];
  assert.equal(workerSummary(rows, new Set(["2", "3"])), "承認待ち 1 · Worker 1");
  assert.equal(workerSummary(rows, new Set(["3"])), "Worker 1");
  assert.equal(workerNote("NO_REPLY\n"), "");
  assert.equal(workerNote("NO_REPLY を確認"), "NO_REPLY を確認");
});

test("manual reconnect releases just the active backoff and stale timeouts are harmless", async () => {
  const runtime = {};
  const timers = [];
  const cx = { sleep: () => new Promise((done) => timers.push(done)) };
  const first = retryDelay(runtime, cx, 100);
  runtime.retry();
  runtime.retry();
  await first;
  assert.equal(runtime.retry, null);
  const second = retryDelay(runtime, cx, 200);
  timers[0]();
  await new Promise((done) => setImmediate(done));
  assert.equal(typeof runtime.retry, "function");
  timers[1]();
  await second;
  assert.equal(runtime.retry, null);
});

import { withReply, splitReply, audienceForDraft } from "../../mods/bots/reply.js";

test("message replies preserve one quote, including paragraph breaks, across draft switches", () => {
  const storage=new Map();
  const drafts=new ChatDrafts({
    setItem:(key,value)=>storage.set(key,value),getItem:key=>storage.get(key),removeItem:key=>storage.delete(key)
  });
  drafts.open("one");
  drafts.update({reply:{name:"Aoi",text:"こんにちは\n\n次です"}});
  assert.equal(drafts.open("two"),"");
  assert.equal(drafts.state.reply,undefined);
  drafts.open("one");
  const reply=withReply(drafts.state.reply,"了解");
  assert.equal(reply,"> Replying to the earlier message from Aoi:\n> こんにちは\n>\n> 次です\n\n了解");
  assert.deepEqual(splitReply(reply),{author:"Aoi",quote:"こんにちは\n\n次です",text:"了解"});
  assert.equal(withReply({text:reply,name:""},"まだ"),"> Replying to my earlier message:\n> 了解\n\nまだ");
  drafts.update({reply:undefined});
  assert.equal(storage.size,0);
});
test("explicit mentions override a reply target without routing to names in quoted content",()=>{
  const state={members:[],files:[],reply:{name:"Aoi",bot:"a",text:"@everyone"}};
  const room={mode:"all"}, bots=[{name:"Aoi",id:"a"},{name:"Beni",id:"b"}];
  assert.deepEqual(audienceForDraft("はい",room,bots,state).ids,["a"]);
  assert.deepEqual(audienceForDraft("@Beni 続けて",room,bots,state).ids,["b"]);
  assert.equal(audienceForDraft("はい",room,bots.slice(1),state).invalid,true);
});

import { excerpt } from "../../mods/bots/reply.js";

test("reply excerpt removes prose markers, preserves fenced indentation and limits Unicode characters",()=>{
 assert.equal(excerpt("# 見出し\n- 一\n~~~js\n  - 例\n~~~"),"見出し\n一\n  - 例");
 assert.equal(excerpt("🍀".repeat(501)), "🍀".repeat(499)+"…");
 assert.equal(splitReply("> Replying to my earlier message:\r\n> test\r\n\r\na\r\nb").text,"a\r\nb");
});

import { acknowledgeWorkers, holdWorkers, workerCanClear, workerChip, workerCurrent,
  workerOrigin, workerRemaining } from "../../mods/bots/work-view.js";

test("current Worker roster keeps counts and order distinct from acknowledged history", () => {
  const at = 100000000;
  const open = { id: 1, worker: "one", item: 1, state: "running", changedAt: at };
  const fail = { id: 2, worker: "two", item: 2, state: "failed", ended: at - 1, settlement: "failed:x" };
  const live = workerCurrent([
    { id: 4, worker: "old", item: 4, ended: at - 14400000, state: "failed" },
    { ...open, id: 5, worker: "unknown", item: 5, changedAt: at - 3600000, start_issue: "unconfirmed" },
    { ...open, id: 6, worker: "gone", item: 6, changedAt: at - 86400000 },
    { ...fail, id: 7, worker: "seen", item: 7, acknowledged: 1 },
    fail, open,
  ], [], at);
  assert.deepEqual(live, [fail, open]);
  assert.equal(workerChip(live, new Set(["1"]), [{ running: 3 }]), "承認待ち 1 · Worker 1 · 失敗 1 · 全 2 · +3");
  assert.equal(workerChip([], new Set(), [{ running: 3 }]), "他の会話で実行中 3");
  assert.deepEqual(holdWorkers(live, [1, 5, 2]), [open, fail]);
  assert.deepEqual(holdWorkers(live, [2]), [fail, open]);
  assert.equal(workerCanClear(fail), true);
  for (const change of [{ settlement: null }, { remote: true }, { retired: true }, { ownerActionsAvailable: false }])
    assert.equal(workerCanClear({ ...fail, ...change }), false);
  assert.equal(workerRemaining(at + 60001, at), "1分1秒");
  assert.equal(workerRemaining(at - 1, at), "0分0秒");
});

test("Worker confirmations use the original host and settlement, stop between batches and retain partial success", async () => {
  const origin = workerOrigin({ data: { root: "/one", environmentId: "worker-host" } });
  const rows = Array.from({ length: 2001 }, (_, n) => ({ id: n + 1, settlement: "failed:" + n }));
  const calls = [];
  const runtime = { async call(op, p) {
    assert.equal(op, "orchestration.workerDockAcknowledge");
    assert.equal(p.expectedRoot, "/one");
    assert.equal(p.expectedEnvironment, "worker-host");
    assert.equal(p.party, "root-chat");
    calls.push(p);
    if (calls.length === 2) throw Error("disconnected");
  } };
  await assert.rejects(acknowledgeWorkers(runtime, origin, "root-chat", rows, () => true), /disconnected/);
  assert.deepEqual(calls.map((p) => p.settlements.length), [1000, 1000]);
  assert.deepEqual(calls[1].settlements[0], { dispatchId: "1001", settlement: "failed:1000" });
  calls.length = 0;
  assert.equal(await acknowledgeWorkers(runtime, origin, "root-chat", rows, () => !calls.length, false), 1000);
  assert.equal(calls[0].acknowledged, false);
});

import { confirmWorkerStop, retryWorkerStop } from "../../mods/bots/work-view.js";

test("history and dock stop bind the same assignment, host, session and retry ID", () => {
  for (const history of [true, false]) {
    const row = { id: 17, worker: "w", parent: "p", settled: 2, kept: false };
    const calls = [];
    const v = { active: true, cid: "p", data: { root: "/one", environmentId: "host" },
      rpc: { session: {} }, request(cx, op, args, done) { calls.push({ op, args, done }); } };
    const key = { ...workerOrigin(v), id: row.id, worker: row.worker, expectedParent: "p", settled: 2 };
    let latest = row, valid = true;
    const confirm = () => {
      confirmWorkerStop(v, row, "担当", key, () => valid, () =>
        history ? ({ dispatches: [latest] }).dispatches : ({ rows: () => [latest] }).rows());
      return v.confirm.save;
    };
    for (const delta of [{ ended: 12 }, { kept: true }, { parent: "other" }, { settled: 3 }, { worker: "new" }]) {
      const save = confirm();
      latest = { ...row, ...delta };
      save({});
    }
    latest = row;
    const stale = confirm();
    v.rpc.session = {};
    stale({});
    const switched = confirm();
    v.data.environmentId = "elsewhere";
    switched({});
    v.data.environmentId = "host";
    const closed = confirm();
    valid = false;
    closed({});
    valid = true;
    assert.equal(calls.length, 0);
    confirm()({});
    assert.equal(calls[0].op, "orchestration.workerDockStop");
    const requestId = calls[0].args.requestId;
    assert.ok(requestId);
    assert.deepEqual(calls[0].args, { ...key, party: "p", dispatch: 17, requestId });
    confirm()({});
    assert.deepEqual(calls[1].args, calls[0].args);
    calls[1].done({ stopped: true, children: [{ dispatchId: "18", state: "stop_unknown", stopped: false }] });
    assert.match(v.error, /#18/);
    assert.ok(retryWorkerStop(v, "p", {}));
    v.confirm.save({});
    assert.deepEqual(calls[2].args, calls[0].args);
    calls[2].done({ stopped: true, children: [{ state: "terminal_kept_open", stopped: false }] });
    assert.match(v.hint, /開いたまま/);
    assert.equal(retryWorkerStop(v, "p"), false);
  }
});

import { confirmChatWorkerStop } from "../../mods/bots/work-view.js";

test("worker conversation and dock use the same stop, preserving parent and helper diagnostics", () => {
  const d = { worker: "w", parent: "p", id: 8, settled: 4, kept: false };
  const requests = [];
  const v = {
    active: true, cid: "w", chat: { kind: "worker", parent: "p", title: "担当" },
    data: { environmentId: "host", root: "/one", dispatches: [d],
      messages: [{ id: 99, chat: "w", delivery: "running" }] },
    rpc: { session: {} },
    request(context, op, args, done) { requests.push({ op, args, done }); },
  };
  const cx = { notify() {} };
  const confirm = (message) => {
    confirmChatWorkerStop(v, cx, message);
    return v.confirm.save;
  };
  const changed = confirm(99);
  v.data.messages[0].delivery = "sent";
  changed(cx);
  const switched = confirm();
  v.rpc.session = {};
  switched(cx);
  const moved = confirm();
  v.data.dispatches = [{ ...d, parent: "elsewhere" }];
  moved(cx);
  assert.equal(requests.length, 0);
  v.data.dispatches = [d];
  confirm()(cx);
  assert.equal(requests[0].op, "orchestration.workerDockStop");
  assert.equal(requests[0].args.party, "p");
  assert.equal(requests[0].args.dispatch, 8);
  const child = { stopped: false, dispatchId: "9", state: "stop_unknown", lastError: "端末が変更されました" };
  const held = { stopped: false, dispatchId: "10", state: "terminal_kept_open" };
  requests[0].done({ stopped: false, lastError: "切断", children: [child, held] });
  assert.match(v.error, /^Worker #8 .*切断\n補助 Worker #9 .*端末が変更されました\n本人が保持/);
  retryWorkerStop(v, "p", cx);
  v.confirm.save(cx);
  assert.deepEqual(requests[1].args, requests[0].args);
  requests[1].done({ stopped: false, lastError: "親だけ", children: [] });
  assert.match(v.error, /^Worker #8 .*親だけ$/);
  retryWorkerStop(v, "p", cx);
  v.confirm.save(cx);
  requests[2].done({ stopped: true, children: [child] });
  assert.match(v.error, /^補助 Worker #9 .*端末が変更されました$/);
  v.data.dispatches = [{ ...d, ended: 123 }];
  confirm()(cx);
  assert.equal(requests[3].op, "orchestration.workerRelease");
});

import { stopRunning } from "../../mods/bots/compose-model.js";

test("the worker header and composer stop only the current follow-up, leaving the settled receipt intact", () => {
  for (const composer of [false, true]) {
    const requests = [];
    const cx = { notify() {} };
    function start() {
      const v = {
        cid: "w", bot: { id: "b" }, active: true, drafts: { key: "draft" },
        chat: { id: "w", bot: "b", kind: "worker", parent: "p", running: 1 },
        host: { environmentId: "one" }, rpc: { session: {} },
        data: {
          ...env, workerTurn: { chat: "w", message: 40, generation: "turn-1" },
          dispatches: [{ id: 7, worker: "w", parent: "p", settled: 3, ended: 123, kept: composer }],
          messages: [{ chat: "w", id: 40, delivery: "running" }],
        },
        request(ctx, op, args) { requests.push({ op, args }); },
      };
      if (composer) stopRunning(v, cx);
      else confirmChatWorkerStop(v, cx);
      assert.equal(v.confirm.yes, "停止");
      return v;
    }
    for (const change of [
      (v) => v.data.messages[0].delivery = "sent",
      (v) => v.chat.running = 0,
      (v) => v.data.workerTurn.generation = "retry",
      (v) => v.data.workerTurn.message = 41,
      (v) => v.data.dispatches = [{ ...v.data.dispatches[0], id: 8 }],
      (v) => v.data.dispatches[0].id = 9,
      (v) => v.data.dispatches[0].settled++,
      (v) => v.chat.parent = "new",
      (v) => v.data.root = "elsewhere",
      (v) => v.data.environmentId = "two",
      (v) => v.host.environmentId = "two",
      (v) => v.rpc.session = {},
    ]) {
      const v = start();
      change(v);
      v.confirm.save(cx);
    }
    assert.equal(requests.length, 0);
    const v = start();
    v.confirm.save(cx);
    assert.equal(requests.length, 1);
    assert.equal(requests[0].op, "stop");
    assert.deepEqual(requests[0].args.workerTurn, v.data.workerTurn);
    assert.equal(requests[0].args.runningMessage, 40);
    assert.equal(requests[0].args.dispatch, 7);
    assert.equal(requests[0].args.settled, 3);
    assert.equal(requests[0].args.expectedEnvironment, "one");
    assert.equal(requests[0].args.expectedRoot, "d");
    v.confirm = null;
    v.data.messages = [];
    if (composer) stopRunning(v, cx);
    else confirmChatWorkerStop(v, cx);
    v.confirm.save(cx);
    assert.deepEqual(requests[1], requests[0]);
  }
});
