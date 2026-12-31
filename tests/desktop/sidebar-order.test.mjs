import { test } from "node:test";
import assert from "node:assert/strict";
import { sidebarCatalog, kept, remember } from "../../mods/bots/fleet.js";
import { activityByRow, arrangeRows, displayRows, sidebarRows, sidebarHostChoices, hostRoot, hostSavedRoot, savedFolderMembers, seedVisiblePlacement } from "../../mods/bots/sidebar-list.js";
import { folderPosition, shiftFolder, resolvedPinKeys, selectedRows, storedPinKeys } from "../../mods/bots/pins.js";
import { contextSelection, rootDropPlan, folderDrop, folderDropMembers, selectionFromMenu, visibleSelection, normalizedHostScope, visibleHostScope, syncRowFocus, retainSelection, selectionUnchanged, moveWorkBot, checkWriteResult, heldOrder, placeRow, rankChanges, rowKey, serializeOrder, sortRows, writeRanks } from "../../mods/bots/sidebar-order.js";

const bot = (id, name, created, fields) => ({ id, name, created, folder: "", ...fields });
const home = (bot, latest_at, fields) => ({ id: "home-" + bot, kind: "home", title: "Home", bot, latest_at, ...fields });
const panel = (key, bots, chats, more) => ({
  host: { key }, ready: true, fold: {}, terms: [],
  data: { bots, chats, rooms: [], items: [], folders: [], ...more },
});
const labels = (rows) => rows.map((row) => row.name);
const arrange = (rows, options = {}) => displayRows(rows, {
  hidden: new Set(), pins: { keys: [] }, options: {}, sort: "manual", query: "", floating: new Map(), ...options,
});

test("Bot Home association and Manual, Name, Recent and Agent Activity share one global order", () => {
  const x = panel("X", [bot("same", "Alpha", 10), bot("c", "Bravo", 30)], [
    home("same", 60, { running: true }), home("c", 40, { unread: 1 }),
  ]);
  const y = panel("Y", [bot("same", "Charlie", 20)], [], {
    rooms: [{ id: "g", name: "Group", created: 25 }], approvals: [{ chat: "home-same" }],
  });
  assert.deepEqual(labels(sidebarRows([x, y]).rows), ["Bravo", "Alpha"]);
  y.data.chats.push(home("same", 50), { id: "group", bot: "same", room: "g" });
  const { rows } = sidebarRows([x, y]);
  assert.deepEqual(labels(rows), ["Bravo", "Group", "Charlie", "Alpha"]);
  assert.notEqual(rows[2].key, rows[3].key);
  assert.deepEqual(labels(sortRows(rows, "name")), ["Alpha", "Bravo", "Charlie", "Group"]);
  assert.deepEqual(labels(sortRows(rows, "recent")), ["Alpha", "Charlie", "Bravo", "Group"]);
  assert.deepEqual(labels(sortRows(rows, "smart")), ["Charlie", "Bravo", "Alpha", "Group"]);
  x.data.chats.push({ id: "worker", kind: "worker", bot: "c", latest_at: 70, title: "Worker" });
  assert.deepEqual(labels(sortRows(sidebarRows([x, y]).rows, "recent")), ["Bravo", "Alpha", "Charlie", "Group"]);
  x.data.bots[0].sidebarRank = 0;
  y.data.bots[0].position = 1;
  assert.deepEqual(labels(sidebarRows([x, y]).rows), ["Bravo", "Group", "Alpha", "Charlie"]);
  assert.deepEqual(labels(sortRows([
    ...rows.slice(2).map((r, i) => ({ ...r, name: i ? "Á" : "a" })),
  ], "name")), ["a", "Á"]);
});

test("equal ranks and timestamps keep Bot input order before group entries", () => {
  const x = panel("X", [bot("a", "A", 10), bot("c", "C", 10)],
    [home("a", 10), home("c", 10), { id: "group", bot: "c", room: "g" }],
    { rooms: [{ id: "g", name: "G", created: 10 }] });
  const y = panel("Y", [bot("b", "B", 10)], [home("b", 10)]);
  assert.deepEqual(labels(sidebarRows([x, y]).rows), ["A", "C", "B", "G"]);
});

test("activity changes hold relative order while entries are engaged and admit new rows", () => {
  const old = [{ key: "a" }, { key: "b" }, { key: "c" }];
  const updated = [old[2], { key: "d" }, old[0]];
  assert.deepEqual(heldOrder(old.map((r) => r.key), updated).map((r) => r.key), ["a", "c", "d"]);
});

test("offline caches keep status-neutral rows in global ranking without conversation access", () => {
  const x = panel("X", [bot("a", "A", 10)], [home("a", 60, { running: true })]);
  const y = panel("Y", [bot("b", "B", 20, { home: "/private", position: 0 })], [home("b", 50, { unread: 1 })]);
  assert.equal(activityByRow(y.data, y).get(rowKey("Y", "bot", "b")).signal, 1);
  y.offline = true;
  let state = sidebarRows([x, y]);
  assert.deepEqual(labels(state.rows), ["B", "A"]);
  assert.deepEqual(labels(sortRows(state.rows, "smart")), ["A", "B"]);
  assert.equal(state.rows[0].writable, false);
  assert.equal(state.rows[0].home.id, "home-b");
  assert.equal(state.complete, true);
  y.savedRows = kept(remember(y.data));
  y.ready = false;
  state = sidebarRows([x, y]);
  assert.equal(state.rows[0].home, undefined);
  assert.equal(state.rows[0].x.home, undefined);
  assert.deepEqual(labels(state.rows), ["B", "A"]);
});

test("mixed pins, filters, folders and ranges use host-and-kind identity", () => {
  const x = panel("X", [bot("a", "Alpha", 10, { folder: "F", position: 2 }), bot("c", "Bravo", 30)], [
    home("a", 10), home("c", 30),
  ], { folders: ["F"] });
  const y = panel("Y", [bot("a", "Charlie", 20, { paused: true, folder: "F", position: 1 })], [home("a", 20)],
    { folders: ["F"] });
  const ra = rowKey("X", "bot", "a"), rb = rowKey("Y", "bot", "a"), rc = rowKey("X", "bot", "c");
  const { rows } = sidebarRows([x, y]);
  const pins = { keys: [rb, rowKey("Y", "folder", "F"), ra], folded: false };
  const passed = arrange(rows, { pins, options: { hideSleeping: true, hidePaused: true } });
  assert.deepEqual(labels(passed), ["Charlie", "Alpha"]);
  const pinned = arrangeRows([x, y], arrange(rows, { pins, sort: "name" }), pins, "", "name");
  assert.deepEqual(pinned.visible.map((r) => r.key), [rb, ra, rc]);
  const direct = selectedRows(pinned.visible, [pinned.visible[0]], rb, pinned.visible[2], true, false);
  assert.deepEqual(direct.rows.map((r) => r.key), [rb, ra, rc]);
  assert.deepEqual(selectedRows(pinned.visible, direct.rows, rb, pinned.visible[1], false, false).rows.map((r) => r.key),
    [rb, rc]);
  assert.deepEqual(labels(arrange(rows, { pins, hidden: new Set(["Y"]) })), ["Bravo", "Alpha"]);
  assert.deepEqual(labels(arrangeRows([x, y], rows, { ...pins, folded: true }, "", "manual").visible), ["Bravo"]);
  x.fold.F = true;
  assert.deepEqual(labels(arrangeRows([x, y], rows, { keys: [] }, "", "name").visible), ["Charlie", "Bravo"]);
  assert.equal(sidebarCatalog(x.data).length, 2);
});

function record(host, id, created, rank, writable = true, kind = "bot") {
  return { host, id, kind, key: rowKey(host, kind, id), created, rank, writable };
}

test("drop writes changed ranks on original hosts and leaves new zero-rank rows ahead", async () => {
  const a = record("X", "same", 10);
  const b = record("Y", "same", 20);
  const c = record("Z", "c", 30);
  const before = [c.key, b.key, a.key];
  assert.equal(placeRow(before, a.key, b.key, true), before);
  const target = placeRow(before, a.key, b.key);
  const writes = [];
  await writeRanks([a, b, c], target, a.key, true, (r, p) => {
    writes.push([r.host, p.entries[0]]);
    r.rank = p.entries[0].rank;
  });
  assert.deepEqual(writes, [
    ["X", { kind: "bot", id: "same", rank: 0, expected: null }],
    ["Y", { kind: "bot", id: "same", rank: 1, expected: null }],
  ]);
  const d = record("X", "d", 40);
  assert.deepEqual(sortRows([a, b, c, d], "manual").map((r) => r.key), [d.key, ...target]);
});

test("a stale Manual view replays only the dragged row beside its new neighbor", () => {
  const a = record("X", "a", 10, 2);
  const b = record("X", "b", 20, 1);
  const c = record("X", "c", 30, 0);
  const d = record("X", "d", 40, 3);
  const changes = rankChanges([a, b, c, d], [a.key, d.key, b.key, c.key], d.key, true);
  for (const { row, rank } of changes) row.rank = rank;
  assert.deepEqual(sortRows([a, b, c, d], "manual"), [c, d, b, a]);
});

test("outside rows only get renumbered when the list is complete and those rows are writable", () => {
  const a = record("X", "a", 40);
  const b = record("Y", "b", 30);
  const c = record("X", "c", 20);
  const d = record("X", "d", 10);
  const ordered = [c.key, a.key];
  const ranks = (complete) => rankChanges([a, b, c, d], ordered, c.key, complete)
    .map(({ row, rank }) => [row.id, rank]);
  assert.deepEqual(ranks(true), [["c", 0], ["b", 1], ["a", 2], ["d", 3]]);
  assert.deepEqual(ranks(false), [["c", 0], ["a", 1]]);
  b.writable = false;
  assert.deepEqual(ranks(true), [["c", 0], ["a", 1]]);
  assert(!rankChanges([a, b, c, d], [c.key, a.key, b.key], c.key, false).some(({ row }) => row === b));
});

test("group writes keep their host and report the first failure after processing later writes", async () => {
  const a = record("Y", "same", 20, undefined, true, "room");
  const b = record("Y", "other", 10, undefined, true, "room");
  const c = record("X", "same", 30, undefined, true, "room");
  const reached = [];
  const save = writeRanks([a, b, c], [b.key, c.key, a.key], undefined, true, async (r, p) => {
    if (r === b) throw Error("first route failed");
    await Promise.resolve();
    reached.push([r.host, p.entries[0].kind, p.entries[0].id]);
  });
  await assert.rejects(save, /first route failed/);
  assert.deepEqual(reached, [["X", "room", "same"], ["Y", "room", "same"]]);
});

test("same-runtime saves are serialized even after failure", async () => {
  const history = [];
  const first = serializeOrder(async () => {
    history.push("first start");
    await Promise.resolve();
    history.push("first fail");
    throw Error("fail");
  });
  const second = serializeOrder(() => history.push("second start"));
  await assert.rejects(first, /fail/);
  await second;
  assert.deepEqual(history, ["first start", "first fail", "second start"]);
});

test("a pin from another environment keeps its slot without pinning a reused ID", () => {
  const same = rowKey("X", "bot", "same");
  const y = rowKey("Y", "room", "same");
  const old = storedPinKeys([same, y], new Map([["X", "old"], ["Y", "other"]]));
  const current = new Map([["X", "active"], ["Y", "other"]]);
  assert.deepEqual(resolvedPinKeys(old, current), [old[0], y]);
  const added = storedPinKeys([...resolvedPinKeys(old, current), same], current);
  assert.deepEqual(added.slice(0, 2), old);
  assert.deepEqual(resolvedPinKeys(added, current), [old[0], y, same]);
});

test("focus changes wait until after render and use the latest set of visible rows", async () => {
  const list = { focus: new Map(), focusKeys: new Set(["a"]) };
  let rendered = true, scheduled, release;
  const calls = [];
  const cx = {
    spawn(fn) {
      scheduled = fn({
        sleep: () => new Promise((resolve) => { release = resolve; }),
        focus_handle() {
          assert.equal(rendered, false);
          calls.push("add");
          return { release: () => calls.push("remove") };
        },
        notify() {
          assert.equal(rendered, false);
          calls.push("notify");
        },
      });
    },
  };
  syncRowFocus(list, cx);
  assert.deepEqual(calls, []);
  list.focusKeys = new Set(["b"]);
  rendered = false;
  release();
  await scheduled;
  assert.deepEqual([...list.focus.keys()], ["b"]);
  syncRowFocus(list, cx);
  assert.deepEqual(calls, ["add", "notify"]);
  list.focusKeys = new Set();
  syncRowFocus(list, cx);
  release();
  await scheduled;
  assert.deepEqual(calls, ["add", "notify", "remove", "notify"]);
});

test("right-click, hidden anchor and changed environment do not replace the selected identity", () => {
  const c = { key: "c", root: "r", environment: "e" };
  const b = { key: "b", root: "t", environment: "f" };
  const a = { key: "a", root: "r", environment: "e" };
  const list = { selected: [c, a], anchorRow: c };
  assert.deepEqual(contextSelection(list, a), [c, a]);
  assert.deepEqual(contextSelection(list, b), [b]);
  assert.equal(list.anchorRow, b);
  assert.deepEqual(selectedRows([c, b, a], list.selected, list.anchorRow.key, a, true, false).rows, [b, a]);
  assert.deepEqual(retainSelection([b, a], [c, a], c), { rows: [a], anchor: a });
  assert.deepEqual(retainSelection([{ ...c, environment: "new" }, b], [c, b], c), { rows: [b], anchor: b });
  assert.deepEqual(retainSelection([{ ...a, root: "new" }], [a], a), { rows: [], anchor: null });
  assert.equal(selectionUnchanged([c, a], [a, c]), true);
  assert.equal(selectionUnchanged([b], [a, c]), false);
});

test("write failures report the first observed rejection after all hosts finish", async () => {
  const a = record("X", "a", 30), b = record("Y", "b", 20), c = record("Z", "c", 10);
  const deferred = new Map();
  let result;
  const task = writeRanks([a, b, c], [c.key, b.key, a.key], null, true, (row) =>
    new Promise((resolve, reject) => deferred.set(row.host, { resolve, reject })),
  ).catch((error) => { result = error.message; });
  await Promise.resolve();
  deferred.get("Y").reject(Error("Y rejected first"));
  await Promise.resolve();
  deferred.get("Z").reject(Error("Z rejected later"));
  await Promise.resolve();
  assert.equal(result, undefined);
  deferred.get("X").resolve({});
  await task;
  assert.equal(result, "Y rejected first");
  assert.throws(() => checkWriteResult({ errors: ["recorded but worker did not start"] }), /did not start/);
});

test("Work moves are based on effective sidebar ranks, explicit zero, and visible saved slots", () => {
  const a = bot("a", "A", 10);
  const b = bot("b", "B", 20);
  assert.deepEqual(moveWorkBot([a, b], "a", -1), ["a", "b"]);
  assert.deepEqual(moveWorkBot([{ ...a, sidebarRank: 0 }, { ...b, sidebarRank: 1 }], "a", 1), ["b", "a"]);
  assert.deepEqual(moveWorkBot([a, b], "a", 1, ["bot:a", "bot:b"]), ["b", "a"]);
  assert.equal(moveWorkBot([{ ...a, archived: true }, b], "a", 1), null);
});

test("prototype-named folders display both empty and persisted member order", () => {
  for (const folder of ["constructor", "toString", "__proto__"]) {
    const p = panel("X", [], [], { folders: [folder], sidebarMembers: {} });
    assert.equal(arrangeRows([p], [], { keys: [] }, "", "manual").groups[0].folder, folder);
    p.data.bots = [bot("a", "A", 10, { folder }), bot("b", "B", 20, { folder })];
    p.data.chats = [home("a", 10), home("b", 20)];
    p.data.sidebarMembers = JSON.parse(JSON.stringify({ [folder]: ["bot:a", "bot:b"] }));
    assert.deepEqual(labels(arrangeRows([p], sidebarRows([p]).rows, { keys: [] }, "", "manual").visible), ["A", "B"]);
  }
});

test("a group requires an open real seat; a paused seat remains valid and reopening restores the row", () => {
  const p = panel("X", [bot("b", "B", 10, { paused: true })], [home("b", 10)], { rooms: [{ id: "g", name: "G" }] });
  assert.equal(sidebarRows([p]).complete, false);
  assert.deepEqual(sidebarCatalog(p.data).map((r) => r.id), ["b"]);
  p.data.chats.push({ id: "seat", bot: "b", room: "g", closed: true });
  assert.equal(sidebarRows([p]).complete, false);
  p.data.chats[1].closed = false;
  assert.equal(sidebarRows([p]).complete, true);
  assert.equal(sidebarCatalog(p.data).find((r) => r.id === "g").home.id, "seat");
  p.data.bots[0].archived = true;
  assert.deepEqual(kept(remember(p.data)), []);
});

test("workplace activity requires the host, assigned space, and worker owner to match", () => {
  const x = panel("X", [bot("a", "A", 10)], [home("a", 10), { id: "wa", bot: "a", kind: "worker" }]);
  const y = panel("Y", [bot("b", "B", 20)], [home("b", 20), { id: "wb", bot: "b", kind: "worker" }]);
  for (const p of [x, y]) {
    p.matchesSpace = (space) => space.machine === p.host.key;
    p.spaceId = (id) => p.host.key + "/" + id;
    p.data.workspaces = [{ space: "same", chat: p.data.chats[1].id, bot: p.data.bots[0].id }];
  }
  const scene = {
    spaces: [{ id: "X/same", machine: "X", status: "blocked" }, { id: "Y/same", machine: "Y" }],
    agents: [{ space: "X/same", since: 70, status: "blocked" }, { space: "X/other", since: 90, status: "working" }],
  };
  assert.deepEqual(activityByRow(x.data, x, scene).get(rowKey("X", "bot", "a")), { signal: 0, time: 70 });
  assert.deepEqual(activityByRow(y.data, y, scene).get(rowKey("Y", "bot", "b")), { signal: 3, time: 20 });
  scene.spaces[0].status = "working";
  scene.agents[0].status = "working";
  assert.deepEqual(activityByRow(x.data, x, scene).get(rowKey("X", "bot", "a")), { signal: 2, time: 70 });
  x.data.workspaces[0].bot = "someoneElse";
  assert.deepEqual(activityByRow(x.data, x, scene).get(rowKey("X", "bot", "a")), { signal: 3, time: 10 });
});

test("a retired selection cannot fall back to the legacy hidden host preference", () => {
  const legacy = ["X"];
  const old = normalizedHostScope(["X", "Y"], null, legacy);
  assert.deepEqual(old, { visible: ["Y"] });
  assert.deepEqual(normalizedHostScope(["X", "Y"], old, legacy), old);
  const retired = normalizedHostScope(["X"], old, legacy);
  assert.deepEqual(retired, { visible: null });
  assert.deepEqual([...visibleHostScope(["X", "Z"], retired, legacy)], []);
});

test("Name keeps membership-only moves in Name and allows positions within one folder", () => {
  const a = { key: "A", folder: "" };
  const b = { key: "B", folder: "F" };
  const c = { key: "C", folder: "F" };
  assert.deepEqual(folderDrop([a], b, "after", false), { moving: [a], folder: "F", positional: false });
  assert.deepEqual(folderDrop([b], a, "after", false), { moving: [b], folder: "", positional: false });
  assert.deepEqual(folderDrop([a], b, "after", true), { moving: [a], folder: "F", positional: true });
  assert.deepEqual(folderDrop([c], b, "before", false), { moving: [c], folder: "F", positional: true });
});

test("saved layout adopts a newly ranked row and mixed root rows preserve its resulting order", () => {
  const p = panel("X", [bot("a", "A", 10, { sidebarRank: 0 }),
    bot("b", "B", 20, { sidebarRank: 2 }), bot("c", "C", 30, { sidebarRank: 1 })],
    [home("a", 10), home("b", 20), home("c", 30)], {
      folders: ["F"], sidebarLoose: ["bot:a", "bot:c", "bot:b"],
    });
  const order = (panels) => arrangeRows(panels, sidebarRows(panels).rows, { keys: [] }, "", "manual").visible;
  assert.deepEqual(labels(order([p])), ["A", "C", "B"]);
  delete p.data.sidebarLoose;
  p.data.folders = [];
  const y = panel("Y", [bot("y", "Y", 40, { sidebarRank: 2 })], [home("y", 40)]);
  p.data.bots[1].sidebarRank = 3;
  assert.deepEqual(labels(order([p, y])), ["A", "C", "Y", "B"]);
});

test("selection keeps click order for fallback and display order for commands", () => {
  const a = { key: "A" }, b = { key: "B" }, c = { key: "C" }, d = { key: "D" };
  const all = [a, c, d, b];
  let state = selectedRows(all, [b], b.key, c, false, false);
  state = selectedRows(all, state.rows, state.anchor, a, false, false);
  assert.deepEqual(state.rows, [b, c, a]);
  const kept = retainSelection([c, d, b], state.rows, a);
  assert.equal(kept.anchor, b);
  assert.deepEqual(visibleSelection([c, d, b], kept.rows), [c, b]);
  assert.deepEqual(selectedRows([c, d, b], kept.rows, kept.anchor.key, d, true, false).rows, [d, b]);
  const list = { selected: [c], anchorRow: a };
  contextSelection(list, c);
  assert.equal(list.anchorRow, c);
  assert.deepEqual(selectedRows([c, b, a], list.selected, list.anchorRow.key, a, true, false).rows, [c, b, a]);
  const menu = { rows: [c], selectionChange: list.selectionChange };
  assert(selectionFromMenu(list, menu));
  assert(!selectionFromMenu({ ...list, selected: [b] }, menu));
  assert(!selectionFromMenu({ ...list, selectionChange: list.selectionChange + 1 }, menu));
});

test("host choices require a corresponding visible Home or group seat", () => {
  const x = panel("X", [bot("x", "X", 10)], [home("x", 10)]);
  const y = panel("Y", [bot("y", "Y", 20, { archived: true })], [{ id: "s", room: "g", bot: "y" }],
    { rooms: [{ id: "g", name: "G" }] });
  assert.deepEqual(sidebarHostChoices([x, y]), [x]);
  y.data.bots[0].archived = false;
  assert.deepEqual(sidebarHostChoices([x, y]), [x, y]);
  y.ready = false;
  y.offline = true;
  y.savedRows = kept(remember(y.data));
  assert.deepEqual(sidebarHostChoices([x, y]), [x, y]);
});

test("root drops update local placement even when effective ranks already match the requested order", () => {
  for (const kind of ["bot", "room"]) {
    const x = panel("X", [bot("a", "A", 10), bot("b", "B", 20)], [
      home("a", 10), home("b", 20), { id: "seat", room: "b", bot: "a" },
    ], { rooms: kind === "room" ? [{ id: "b", name: "B", created: 20 }] : [],
      folders: ["F"], sidebarLoose: ["bot:a", kind + ":b"] });
    if (kind === "room") x.data.bots.pop();
    const { rows } = sidebarRows([x]);
    const layout = arrangeRows([x], rows, { keys: [] }, "", "manual");
    assert.deepEqual(labels(rows), ["B", "A"]);
    assert.deepEqual(layout.visible.map(({ name }) => name), ["A", "B"]);
    const [a, b] = layout.loose;
    const plan = rootDropPlan(layout.loose, b, a, false);
    assert.equal(plan.panel, x);
    assert.deepEqual(plan.rootRelative, { kind: "bot", id: "a", after: false });
    assert.deepEqual(rankChanges(rows, [b.key, a.key], b.key, true), []);
  }
});

test("a saved layout on X does not route or write Y's normal drop and return on X", async () => {
  const x = panel("X", [bot("a", "X A", 9), bot("b", "X B", 19)], [home("a", 9), home("b", 19)],
    { folders: ["F"], sidebarLoose: ["bot:a", "folder:F", "bot:b"] });
  const y = panel("Y", [bot("a", "Y A", 10), bot("b", "Y B", 20)], [home("a", 10), home("b", 20)]);
  const write = (record, p) => {
    assert.equal(record.panel, y);
    const bot = y.data.bots.find((item) => item.id === p.entries[0].id);
    bot.sidebarRank = p.entries[0].rank;
  };
  const visible = () => arrangeRows([x, y], sidebarRows([x, y]).rows, { keys: [] }, "", "manual").loose;
  const [b, a] = visible().filter((r) => r.panel === y);
  let plan = rootDropPlan(visible(), a, b, false);
  assert.equal(plan.mode, "rank");
  assert.deepEqual(plan.visible, [b.key, a.key]);
  await writeRanks(sidebarRows([y]).rows, plan.order, a.key, true, write);
  assert.deepEqual(labels(visible()), ["Y A", "Y B", "X A", "X B"]);
  plan = rootDropPlan(visible(), b, a, false);
  await writeRanks(sidebarRows([y]).rows, plan.order, b.key, true, write);
  assert.deepEqual(labels(visible()), ["Y B", "Y A", "X A", "X B"]);
  assert.deepEqual(x.data.sidebarLoose, ["bot:a", "folder:F", "bot:b"]);
  assert.deepEqual(y.data.sidebarLoose, undefined);
  x.data.folders = [];
  x.data.sidebarLoose = [];
  const target = visible().find((r) => r.panel === x && r.id === "a");
  const cross = rootDropPlan(visible(), b, target, false);
  assert.equal(cross.mode, "rank");
  assert.equal(cross.order.indexOf(b.key) + 1, cross.order.indexOf(target.key));
});

test("switching to Manual for a folder heading seeds the visible order within that host's folders", () => {
  const x = panel("X", [bot("a", "A", 10, { folder: "F" }), bot("b", "B", 20, { folder: "F" }),
    bot("c", "C", 30), bot("d", "D", 40, { folder: "H" })], [home("a", 10), home("b", 20), home("c", 30), home("d", 40)],
    { folders: ["F", "H"], sidebarMembers: { F: ["bot:b", "bot:a"] } });
  const y = panel("Y", [bot("a", "Z", 10, { folder: "F" })], [home("a", 10)],
    { folders: ["F"], sidebarMembers: { F: ["bot:a"] } });
  x.fold.H = true;
  const layout = arrangeRows([x, y], sortRows(sidebarRows([x, y]).rows, "name"), { keys: [] }, "", "name");
  assert.deepEqual(seedVisiblePlacement(layout.root, layout.folders, x), {
    visibleRoot: ["folder:F", "folder:H", "bot:c"],
    visibleFolders: [{ folder: "F", visible: ["bot:a", "bot:b"] }, { folder: "H", visible: ["bot:d"] }],
  });
  x.data.sidebarLoose = ["bot:c", "folder:F"];
  x.data.sidebarMembers.F = ["bot:a", "bot:b"];
  const saved = arrangeRows([x, y], sidebarRows([x, y]).rows, { keys: [] }, "", "manual");
  assert.deepEqual(labels(saved.visible.filter((r) => r.panel === x)), ["C", "A", "B"]);
});

test("the placement plan skips drops that keep the displayed order", () => {
  const x = panel("X", [bot("a", "A", 10), bot("b", "B", 20), bot("c", "C", 30)],
    [home("a", 10), home("b", 20), home("c", 30)], { folders: ["F"] });
  const ordered = (sort) => arrangeRows([x], sortRows(sidebarRows([x]).rows, sort), { keys: [] }, "", sort);
  for (const sort of ["name", "manual"]) {
    const list = ordered(sort);
    const [first, second, third] = list.visible;
    const shown = () => hostRoot(list.root, x);
    const manual = sort === "manual";
    const selected = [first, second];
    assert.equal(rootDropPlan(list.loose, first, second, false).mode, "placement");
    assert.deepEqual(folderDrop([first], second, "before", manual, shown).moving, []);
    assert.deepEqual(folderDrop([second], first, "after", manual, shown).moving, []);
    assert.deepEqual(folderDrop(selected, third, "before", manual, shown).moving, []);
    assert.deepEqual(folderDrop([second, third], first, "after", manual, shown).moving, []);
    assert.deepEqual(selected, [first, second]);
    assert.deepEqual(folderDrop([second], first, "before", manual, shown).moving, [second]);
    assert.equal(x.data.sidebarLoose, undefined);
  }

  x.data.sidebarLoose = ["bot:a", "folder:F", "bot:b"];
  const list = ordered("manual");
  const a = list.visible.find((item) => item.id === "a");
  const b = list.visible.find((item) => item.id === "b");
  assert.deepEqual(hostRoot(list.root, x).map((item) => item.id), ["c", "a", "F", "b"]);
  assert.deepEqual(folderDrop([a], b, "before", true, () => hostRoot(list.root, x)).moving, [a]);
});

test("a pinned leading folder stays in the Name-to-Manual placement seed for its own host", () => {
  const x = panel("X", [bot("a", "A", 10), bot("b", "B", 20)], [home("a", 10), home("b", 20)], { folders: ["F"] });
  const y = panel("Y", [bot("a", "Y", 5, { folder: "F" })], [home("a", 5)],
    { folders: ["F"], sidebarMembers: { F: ["bot:a"] } });
  const pins = { keys: [rowKey("X", "folder", "F"), rowKey("Y", "folder", "F")] };
  const list = arrangeRows([x, y], sortRows(sidebarRows([x, y]).rows, "name"), pins, "", "name");
  assert.deepEqual(hostRoot(list.root, x).map((item) => item.id), ["a", "b"]);
  const seed = seedVisiblePlacement(list.rootBeforePins, list.folders, x);
  assert.deepEqual(seed.visibleRoot, ["folder:F", "bot:a", "bot:b"]);
  assert.deepEqual(seed.visibleFolders, [{ folder: "F", visible: [] }]);
  x.data = { ...x.data, sidebarLoose: ["bot:b", "bot:a"], sidebarMembers: { F: [] } };
  const unpinned = arrangeRows([x, y], sidebarRows([x, y]).rows,
    { keys: [rowKey("Y", "folder", "F")] }, "", "manual");
  assert.deepEqual(hostRoot(unpinned.root, x).map((item) => item.id), ["F", "b", "a"]);
  assert.deepEqual(unpinned.groups.filter((group) => group.pinned).map((group) => group.key), [rowKey("Y", "folder", "F")]);
  assert.deepEqual(y.data.sidebarMembers, { F: ["bot:a"] });
});

test("relative folder drops leave selected pins in place and center drops retain their membership moves", () => {
  for (const folder of ["", "F"]) {
    const x = panel("X", [bot("a", "A", 10, { folder }), bot("b", "B", 20, { folder }),
      bot("c", "C", 30, { folder })], [home("a", 10), home("b", 20), home("c", 30)], { folders: ["F"] });
    const pins = { keys: [rowKey("X", "bot", "c")] };
    const name = sortRows(sidebarRows([x]).rows, "name");
    const list = arrangeRows([x], name, pins, "", "name");
    const [c, a, b] = list.visible;
    const selected = [c, a];
    const placementIn = (name) => name
      ? list.folders.find((group) => group.folder === name).ordered
      : hostRoot(list.rootBeforePins, x);
    assert.deepEqual(labels(list.visible), ["C", "A", "B"]);
    const positional = folderDropMembers(selected, b, "after", pins.keys);
    assert.deepEqual(labels(positional), ["A"]);
    assert.deepEqual(folderDrop(positional, b, "after", false, placementIn), { folder, positional: true, moving: [a] });
    assert.deepEqual(folderDrop(positional, b, "before", false, placementIn).moving, []);
    assert.deepEqual(labels(selected), ["C", "A"]);
    const destination = { kind: "folder", folder: "F" };
    const inside = folderDropMembers(selected, destination, "inside", pins.keys);
    assert.deepEqual(labels(inside), ["C", "A"]);
    const members = folderDrop(inside, destination, "inside", false, placementIn);
    assert.equal(members.positional, false);
    assert.deepEqual(labels(members.moving), folder ? [] : ["C", "A"]);
  }
});

test("the stored root keeps a pinned interleaving folder in the positional comparison", () => {
  const x = panel("X", [bot("a", "A", 10), bot("b", "B", 20)], [home("a", 10), home("b", 20)],
    { folders: ["F"], sidebarLoose: ["bot:a", "folder:F", "bot:b"] });
  const pins = { keys: [rowKey("X", "folder", "F")] };
  const manual = (state) => arrangeRows([x], sidebarRows([x]).rows, state, "", "manual");
  const pinned = manual(pins);
  const [a, b] = pinned.visible;
  assert.deepEqual(hostRoot(pinned.root, x).map((r) => r.id), ["a", "b"]);
  const placementIn = () => hostRoot(pinned.rootBeforePins, x);
  assert.deepEqual(placementIn().map((r) => r.id), ["a", "F", "b"]);
  assert.deepEqual(folderDrop([a], b, "before", true, placementIn).moving, [a]);
  assert.deepEqual(folderDrop([b], a, "after", true, placementIn).moving, [b]);

  x.data.sidebarLoose = ["bot:a", "bot:b"];
  const adjacent = manual(pins);
  assert.deepEqual(folderDrop([a], b, "before", true, () => hostRoot(adjacent.rootBeforePins, x)).moving, []);
  assert.deepEqual(hostRoot(manual({ keys: [] }).root, x).map((r) => r.id), ["F", "a", "b"]);

  x.data.sidebarLoose = ["bot:a", "bot:b", "folder:F"];
  assert.deepEqual(hostRoot(manual({ keys: [] }).root, x).map((r) => r.id), ["a", "b", "F"]);
});

test("folder headings move across a pinned folder in the saved sequence", () => {
  const x = panel("X", [bot("a", "A", 10)], [home("a", 10)], { folders: ["F", "H"] });
  const { rows } = sidebarRows([x]);
  const pin = { keys: [rowKey("X", "folder", "H")] };
  const layout = arrangeRows([x], rows, pin, "", "manual");
  const key = (r) => r.kind + ":" + r.id;
  const shown = hostRoot(layout.root, x).map(key);
  const saved = hostSavedRoot(layout.rootBeforePins, rows, x, true).map(key);
  assert.deepEqual(shown, ["folder:F", "bot:a"]);
  assert.deepEqual(saved, ["folder:F", "folder:H", "bot:a"]);
  assert.equal(folderPosition(shown, "folder:F", "bot:a", false), null);
  assert.deepEqual(folderPosition(saved, "folder:F", "bot:a", false), {
    rootBefore: "bot:a", before: "", relative: { kind: "bot", id: "a", after: false },
  });
  assert.equal(folderPosition(["folder:H", "folder:F", "bot:a"], "folder:F", "bot:a", false), null);

  x.data = { ...x.data, folders: ["H", "F"], sidebarLoose: ["bot:a"] };
  const unpinned = arrangeRows([x], sidebarRows([x]).rows, { keys: [] }, "", "manual");
  assert.deepEqual(hostRoot(unpinned.root, x).map(key), ["folder:H", "folder:F", "bot:a"]);
});

test("folder menu moves to the visible neighbor while keeping its order relative to a pinned folder", () => {
  assert.deepEqual(shiftFolder(
    ["bot:a", "folder:F", "bot:b"], "F", -1, ["bot:a", "folder:H", "folder:F", "bot:b"],
  ), { rootBefore: "bot:a", before: "H", relative: { kind: "bot", id: "a", after: false } });
});

test("Manual comparisons retain active saved positions when a row is filtered out", () => {
  const p = panel("X", [bot("a", "A", 10), bot("b", "B", 20, { paused: true }),
    bot("c", "C", 30, { folder: "H" }), bot("d", "D", 40, { folder: "H", paused: true }),
    bot("e", "E", 50, { folder: "H" })], [home("a", 10), home("b", 20), home("c", 30), home("d", 40), home("e", 50)], {
    folders: ["F", "H"], sidebarLoose: ["folder:F", "bot:b", "bot:a"], sidebarMembers: { H: ["bot:c", "bot:d", "bot:e"] },
  });
  const { rows } = sidebarRows([p]);
  const filtered = displayRows(rows, { hidden: new Set(), pins: { keys: [] }, options: { hidePaused: true },
    sort: "manual", query: "", floating: new Map() });
  const layout = arrangeRows([p], filtered, { keys: [] }, "", "manual");
  assert.deepEqual(hostRoot(layout.rootBeforePins, p).map((r) => r.id), ["H", "F", "a"]);
  assert.deepEqual(hostSavedRoot(layout.rootBeforePins, rows, p, true).map((r) => r.id), ["H", "F", "b", "a"]);
  assert.deepEqual(savedFolderMembers(layout.folders, rows, p, "H", true).map((r) => r.id), ["c", "d", "e"]);
  assert.deepEqual(savedFolderMembers(layout.folders, rows, p, "H", false).map((r) => r.id), ["c", "e"]);
});

test("hidden unplaced rows participate only in the Manual root placement comparison", () => {
  const x = panel("X", [bot("a", "A", 10), bot("b", "B", 20, { paused: true })],
    [home("a", 10), home("b", 20)], { folders: ["F"] });
  const y = panel("Y", [bot("b", "Other B", 30)], [home("b", 30)]);
  const pins = { keys: [] };
  const shown = (hidePaused, sort = "manual") => {
    const { rows } = sidebarRows([x, y]);
    const filtered = displayRows(rows, { hidden: new Set(), pins, options: { hidePaused },
      sort, query: "", floating: new Map() });
    return { rows, layout: arrangeRows([x, y], filtered, pins, "", sort) };
  };
  const localKeys = (rows) => rows.map((r) => r.kind + ":" + r.id);
  for (const slots of [[], ["bot:b", "bot:a"]]) {
    x.data.sidebarLoose = slots;
    const { rows, layout } = shown(true);
    assert.deepEqual(localKeys(hostRoot(layout.root, x)), ["folder:F", "bot:a"]);
    assert.deepEqual(labels(layout.visible), ["Other B", "A"]);
    const actual = localKeys(hostSavedRoot(layout.rootBeforePins, rows, x, true));
    assert.deepEqual(actual, ["folder:F", "bot:b", "bot:a"]);
    assert.deepEqual(folderPosition(actual, "folder:F", "bot:a", false), {
      rootBefore: "bot:a", before: "", relative: { kind: "bot", id: "a", after: false },
    });
    assert.deepEqual(labels(layout.visible), ["Other B", "A"]);
  }

  x.data.sidebarLoose = ["bot:b", "folder:F", "bot:a"];
  const filtered = shown(true);
  assert.deepEqual(localKeys(hostRoot(filtered.layout.root, x)), ["folder:F", "bot:a"]);
  assert.deepEqual(labels(filtered.layout.visible), ["Other B", "A"]);
  const actual = localKeys(hostSavedRoot(filtered.layout.rootBeforePins, filtered.rows, x, true));
  assert.equal(folderPosition(actual, "folder:F", "bot:a", false), null);
  assert.deepEqual(localKeys(hostRoot(shown(false).layout.root, x)), ["bot:b", "folder:F", "bot:a"]);

  const name = shown(true, "name");
  const nameOrder = localKeys(hostSavedRoot(name.layout.rootBeforePins, name.rows, x, false));
  assert.deepEqual(nameOrder, ["folder:F", "bot:a"]);
});
