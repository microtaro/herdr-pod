import { test } from "node:test";
import assert from "node:assert/strict";
import { ChatDrafts, draftKey, commentKey } from "../../mods/bots/chat-draft.js";
import {
  appearanceStep,
  chatAppearance,
  chatLimit,
  composerLayout,
} from "../../mods/bots/chat-appearance.js";
import { sections, shiftFolder, pinState, selectedRows } from "../../mods/bots/pins.js";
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
  const bots = ["p", "a", "b"].map((id, position) => ({ id, position, created: 0, folder: "" }));
  const layout = (sort, list) =>
    sections(pinState({ keys: ["bot:p"] }), bots, [], ["Office", "Doc"], "", sort, new Map(), list);
  const order = layout("manual", []).root;
  assert.deepEqual(order, ["folder:Office", "folder:Doc", "bot:a", "bot:b"]);
  assert.deepEqual(shiftFolder(order, "Doc", 1), { rootBefore: "bot:b", before: "" });
  assert.equal(shiftFolder(order, "Office", -1), null);
  const loose = ["bot:a", "folder:Doc", "bot:b"];
  assert.deepEqual(layout("manual", loose).root, ["folder:Office", ...loose]);
  assert.deepEqual(shiftFolder(layout("manual", loose).root, "Doc", -1), { rootBefore: "bot:a", before: "" });
  assert.deepEqual(layout("recent", loose).root, order);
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
