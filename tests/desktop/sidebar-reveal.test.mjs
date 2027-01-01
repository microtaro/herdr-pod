import assert from "node:assert/strict";
import { test } from "node:test";
import { arrangeRows, activityByRow } from "../../mods/bots/sidebar-list.js";
import { chatTree, sidebarKey } from "../../mods/bots/sidebar-nav.js";
import { rowKey } from "../../mods/bots/sidebar-order.js";
import {
  chooseRevealRow, clearSidebarReveal, cycleRows, faceRows, frontSidebarRow, nextCycleRow, palettePickCurrent, paletteWait, pendingWindowChat,
  projectCandidates, revealDisplayDeadline, revealKeys, revealRequestCurrent, revealWait,
  revealWindowState, scopedSidebarRows, searchHitTarget, sidebarCycleSurface, windowChatScope, windowCreatedChat,
  windowOriginMatches, windowViewAvailable,
} from "../../mods/bots/sidebar-reveal.js";

function host(key) {
  return {
    host: { key }, sidebarScope: sidebarKey(key, "/store", "environment"),
    data: { bots: [], chats: [], rooms: [], workspaces: [], folders: [] },
    matchesSpace: (space) => space.machine === key,
    spaceId: (id) => key + "/" + id,
  };
}

function owner(panel, id, { kind = "bot", folder = "", home = "/home/" + id, signal = 3, paused = false } = {}) {
  const chat = { id: id + "-home", bot: id, kind: "home" };
  return { kind, folder, key: rowKey(panel.host.key, kind, id), host: panel.host.key, panel, writable: true,
    id, x: { home, paused }, home: chat, related: [chat], signal };
}

test("reveal a conversation by its scoped parent even when the other host repeats all IDs", () => {
  const a = host("A"), b = host("B");
  const rows = [owner(a, "same"), owner(b, "same"), owner(b, "group", { kind: "room" })];
  const front = { host: "B", scope: b.sidebarScope, kind: "bot", id: "same", chat: "same-chat" };
  assert.deepEqual(frontSidebarRow(front, null, rows, true), { row: rows[1], chat: "same-chat" });
  assert.equal(frontSidebarRow({ ...front, scope: a.sidebarScope }, null, rows, false), null);
  assert.equal(frontSidebarRow(front, null, [rows[0]], false), null);
  assert.equal(frontSidebarRow({ ...front, closed: true }, null, rows, false).chat, null);
  assert.deepEqual(frontSidebarRow({ ...front, kind: "room", id: "group" }, null, rows, false), { row: rows[2], chat: null });
});

test("worker reveal follows the exact native machine and workspace or yields to Projects", () => {
  const a = host("A"), b = host("B");
  const rows = [owner(a, "same"), owner(b, "same")];
  for (const panel of [a, b]) {
    panel.data.chats.push({ id: "worker", bot: "same", kind: "worker" });
    panel.data.workspaces.push({ bot: "same", chat: "worker", space: "work" });
  }
  const space = { machine: "B", id: "B/work" };
  assert.deepEqual(frontSidebarRow(null, space, rows, true), { project: "B/work" });
  assert.deepEqual(frontSidebarRow(null, space, rows, false), { row: rows[1], chat: "worker", workspace: "work" });
  assert.equal(frontSidebarRow(null, { ...space, machine: "C" }, rows, false), null);
  b.data.chats[0].closed = true;
  assert.equal(frontSidebarRow(null, space, rows, false), null);
  b.data.chats[0].closed = false;
  b.data.workspaces.push({ bot: "same", chat: "ambiguous", space: "work" });
  assert.equal(frontSidebarRow(null, space, rows, false), null);
});

test("reveal uses a parent during loading with an independent deadline and cancels stale work", () => {
  const keys = revealKeys("B", "bot", "same", "worker", "workspace");
  const other = revealKeys("A", "bot", "same", "worker", "workspace");
  const rendered = new Map([[other[2], 1], [keys[0], 30], [keys[1], 31]]);
  assert.equal(chooseRevealRow(keys, rendered), keys[0]);
  rendered.set(keys[2], 32);
  assert.equal(chooseRevealRow(keys, rendered), keys[2]);
  assert.equal(chooseRevealRow([keys[0]], rendered), keys[0]);
  const live = { token: "first", source: "B", until: 200 + revealWait };
  assert.equal(revealRequestCurrent(live, live, 10199), true);
  assert.equal(revealRequestCurrent(live, live, 10200), false);
  assert.equal(revealRequestCurrent(live, { ...live, source: "A" }, 201), false);
  assert.equal(revealRequestCurrent(live, { ...live, token: "newer" }, 201), false);
  const palette = { token: "palette", until: 200 + paletteWait };
  assert.equal(revealRequestCurrent(palette, palette, 699), true);
  assert.equal(revealRequestCurrent(palette, palette, 700), false);
});

test("reveal can reach a hidden loaded worker but never brings a closed worker back", () => {
  const data = { chats: [{ id: "home", bot: "a", kind: "home" },
    { id: "worker", bot: "a", kind: "worker", tab_hidden: true }], items: [] };
  const options = { hideSleepingWorkers: true, revealChat: "worker" };
  assert.deepEqual(chatTree(data, "a", new Map(), { hideSleepingWorkers: true }).rows.map((chat) => chat.id), ["home"]);
  assert.deepEqual(chatTree(data, "a", new Map(), options).rows.map((chat) => chat.id), ["home", "worker"]);
  data.chats[1].closed = true;
  assert.deepEqual(chatTree(data, "a", new Map(), options).rows.map((chat) => chat.id), ["home"]);
});

test("cycling uses displayed Home rows with open pins, skips groups and wraps across both sections", () => {
  const panel = host("A");
  const a = owner(panel, "a"), b = owner(panel, "b", { folder: "Closed" }), c = owner(panel, "c");
  const group = owner(panel, "group", { kind: "room" });
  panel.data.folders = ["Closed"];
  panel.fold = { Closed: true };
  const pinned = { keys: [b.key], folded: false };
  const visible = arrangeRows([panel], [a, b, group, c], pinned, "", "name").visible;
  panel.data.workspaces = [{ chat: a.home.id, bot: "a", space: "a" }];
  const projects = projectCandidates([{ id: "A/project", machine: "A", name: "Project" },
    { id: "A/a", machine: "A", name: "Home" }], true, "");
  const botsFirst = cycleRows(visible, projects, false, true);
  assert.deepEqual(botsFirst.map((row) => row.row?.id || row.space.id), ["b", "a", "c", "A/project"]);
  assert.equal(nextCycleRow(botsFirst, botsFirst[0].key, -1), botsFirst[3]);
  assert.equal(nextCycleRow(botsFirst, botsFirst[3].key, 1), botsFirst[0]);
  assert.equal(nextCycleRow([], "missing", 1), null);
  assert.deepEqual(cycleRows(visible, projects, true, false), projects);
  assert.deepEqual(cycleRows(visible, projects, true, true).map((row) => row.row?.id || row.space.id),
    ["A/project", "A/a", "b", "c"]);
  const folded = arrangeRows([panel], [a, b, group, c], { ...pinned, folded: true }, "", "name").visible;
  assert.deepEqual(cycleRows(folded, [], false, true).map((r) => r.row.id), ["a", "c"]);
});

test("collapsed faces keep attention first, then pins in saved order across hosts", () => {
  const x = host("X"), y = host("Y");
  const row = (panel, id, faceSignal, props) => ({ ...owner(panel, id), faceSignal, ...props });
  const rows = [
    row(x,"a",1), row(x,"b",0), row(y,"a",3), row(x,"c",2),
    row(y,"b",0), row(y,"e",0,{ writable:false }), row(x,"d",1), row(y,"r",0,{ kind:"room" })
  ];
  const pins = [rows[2],rows[7],rows[4],rows[3],rows[2]].map(r=>r.key);
  const faces = faceRows(rows, pins);
  assert.deepEqual(faces.map(f=>f.row), [4,1,2,3,0,6,5].map(i=>rows[i]));
  assert.deepEqual(faces.map(f=>f.signal), [0,0,3,2,1,1,3]);
  assert.equal(rows[0].id, "a");
});

test("collapsed faces use Home unread and activity, omit groups and retain the original tie order", () => {
  const panel = host("A");
  const a = owner(panel, "a"), b = owner(panel, "b"), c = owner(panel, "c"), d = owner(panel, "d");
  panel.data.bots = [a, b, c, d].map((row) => ({ id: row.id }));
  panel.data.chats = [a.home, b.home, c.home, d.home, { id: "side", bot: "b", kind: "chat", unread: true },
    { id: "worker", bot: "c", kind: "worker", running: true }];
  panel.data.approvals = [{ chat: d.home.id }];
  const activity = activityByRow(panel.data, panel, {}, true);
  const rows = [b, a, c, d, owner(panel, "group", { kind: "room" })]
    .map((row) => ({ ...row, faceSignal: activity.get(row.key)?.signal ?? 3 }));
  assert.deepEqual(faceRows(rows).map(({ row }) => row.id), ["d", "c", "b", "a"]);
  assert.equal(activityByRow(panel.data, panel).get(b.key).signal, 1);
});

test("a floating sidebar expands only the owned bots and rooms, preserving paused filtering", () => {
  const a = host("A"), b = host("B");
  const x = owner(a, "same", { folder: "Hidden" }), y = owner(b, "same"), z = owner(a, "sleep", { paused: true });
  const room = owner(a, "group", { kind: "room" });
  const rows = [x, y, z, room];
  const sibling = { bot: x.id, id: "side", kind: "chat" };
  const worker = { bot: x.id, id: "worker", kind: "worker", tab_hidden: true };
  const seat = { bot: z.id, room: room.id, id: "seat" };
  a.data.bots = [{ id: x.id }, { id: z.id }, { id: "unrelated" }];
  a.data.rooms = [{ id: room.id }];
  a.data.chats = [x.home, z.home, sibling, worker, seat, { bot: "unrelated", id: "other" }];
  const scope = [{ chat: x.home.id, id: x.id, kind: "bot" }, { chat: z.home.id }, { chat: seat.id, id: room.id, kind: "room" }];
  assert.deepEqual(scopedSidebarRows(rows, a, scope, false), [x, z, room]);
  assert.deepEqual(scopedSidebarRows(rows, a, scope, true), [x, room]);
  assert.deepEqual(scopedSidebarRows(rows, a, [{ chat: "gone" }], false), []);
  assert.deepEqual([...windowChatScope(a.data, [scope[0]]).allowed], [x.home.id, sibling.id, worker.id]);
  assert.deepEqual(chatTree(a.data, x.id, new Map(), { showWorkers: true }).rows.map(({ id }) => id),
    [x.home.id, sibling.id, worker.id]);
  assert.deepEqual([...windowChatScope(a.data, [{ ...scope[0], id: "another" }]).allowed], []);
  a.data.bots[0].archived = true;
  assert.deepEqual(windowChatScope(a.data, [scope[0]]).initial, []);
  assert.deepEqual(windowChatScope(a.data, scope).initial, [z.home.id, seat.id]);
});

test("a temporarily mounted reveal row survives scroll issuance and paint", () => {
  const keys = revealKeys("B", "bot", "same", "idle-worker");
  const wanted = keys.at(-1);
  const deadline = revealDisplayDeadline(wanted, wanted, null, 100, true);
  assert.equal(deadline, 1600);
  assert.equal(revealDisplayDeadline(wanted, wanted, deadline, 132, true), deadline);
  assert.equal(revealDisplayDeadline(keys[0], wanted, deadline, 133, true), null);
  assert.equal(revealDisplayDeadline(wanted, wanted, null, 100, false), 164);
});

test("a known window is undecided before its probe, owned after response, and free after timeout", () => {
  const owns = (chat) => ["home", "worker", "side"].includes(chat);
  assert.equal(revealWindowState([], ["side"], owns, 649, 650), "pending");
  assert.equal(revealWindowState(["side"], ["side"], owns, 649, 650), "owned");
  assert.equal(revealWindowState(["worker"], ["side"], owns, 650, 650), "owned");
  assert.equal(revealWindowState([], ["side"], owns, 650, 650), "free");
  assert.equal(revealWindowState([], ["other"], owns, 640, 650), "free");
});

test("late palette picks cannot apply after a navigation stamp or pane changed", () => {
  const ticket = { owner: "one", ref: "pick", stamp: "start", pane: "pane-A" };
  const pick = { owner: "one", ref: "pick", at: 10 };
  assert.equal(palettePickCurrent(ticket, pick, "start", "pane-A", 509), true);
  assert.equal(palettePickCurrent(ticket, pick, "start", "pane-A", 510), false);
  assert.equal(palettePickCurrent(ticket, pick, "later", "pane-A", 11), false);
  assert.equal(palettePickCurrent(ticket, pick, "start", "pane-B", 11), false);
  assert.equal(palettePickCurrent(ticket, { ...pick, owner: "other" }, "start", "pane-A", 11), false);
});

test("unopenable search hits and replaced window origins fail before navigating", () => {
  const data = { environmentId: "one", root: "/old", rooms: [], bots: [{ id: "a" }],
    chats: [{ id: "a-home", bot: "a" }] };
  const hit = { chat: "a-home", environment: "one", root: "/old" };
  assert.equal(searchHitTarget(data, hit), data.chats[0]);
  assert.equal(searchHitTarget(data, { ...hit, chat: "deleted" }), null);
  assert.equal(searchHitTarget(data, { ...hit, chat: "project:automation" }), null);
  assert.equal(searchHitTarget({ ...data, environmentId: "substitute" }, hit), null);
  assert.equal(searchHitTarget({ ...data, root: "/replacement" }, hit), null);
  const origin = { expectedEnvironment: "one", expectedRoot: "/old" };
  assert.equal(windowOriginMatches(origin, data), true);
  assert.equal(windowOriginMatches(origin, { ...data, root: "/replacement" }), false);
  assert.equal(windowOriginMatches(origin, { ...data, environmentId: "substitute" }), false);
  assert.equal(windowOriginMatches(null, data), false);
});

test("different native spaces in the same folder still cycle and search uses visible projects", () => {
  const panel = host("A"), a = owner(panel, "a");
  const native = [{ machine: "A", id: "A/first", folder: "/home/a", name: "First" },
    { machine: "A", id: "A/second", folder: "/home/a", name: "Second" }];
  const projects = projectCandidates(native, true, "");
  assert.equal(cycleRows([a], projects, false, true).length, 3);
  assert.equal(nextCycleRow(projects, projects[0].key, -1), projects[1]);
  assert.deepEqual(projectCandidates(native, true, "second").map(({ space }) => space.id), ["A/second"]);
});

test("opening or cancelling the palette clears the reveal color without clearing a later request", () => {
  const first = { token: "first" }, later = { token: "later" };
  const list = { reveal: first, revealFlash: { token: first.token, key: "old" } };
  assert.equal(clearSidebarReveal(list), true);
  assert.deepEqual(list, { reveal: null, revealFlash: null });
  list.reveal = later;
  const flash = list.revealFlash = { token: later.token, key: "new" };
  assert.equal(clearSidebarReveal(list, first), false);
  assert.equal(list.reveal, later);
  assert.equal(list.revealFlash, flash);
  assert.equal(clearSidebarReveal(list, later), true);
});

test("hidden narrow content cannot cycle using a retained sidebar snapshot", () => {
  const viewport = {}, replacement = {};
  const list = { viewport, surface: { projects: [] } };
  assert.equal(sidebarCycleSurface(list, viewport), list.surface);
  list.viewport = null;
  assert.equal(sidebarCycleSurface(list, viewport), null);
  list.viewport = replacement;
  list.surface = { projects: [{ space: { id: "new" } }] };
  assert.equal(sidebarCycleSurface(list, replacement), list.surface);
  assert.equal(sidebarCycleSurface(list, viewport), null);
});

test("a new floating chat or group thread becomes selectable only in the original owner and saved scope", () => {
  const origin = { expectedRoot: "/r", expectedEnvironment: "A" };
  const before = { root: "/r", environmentId: "A", bots: [{ id: "a" }, { id: "b" }],
    rooms: [{ id: "main" }, { id: "other" }],
    chats: [{ id: "a-home", bot: "a" }, { id: "b-home", bot: "b" },
      { id: "room-seat", room: "main", bot: "a" }, { id: "other-seat", room: "other", bot: "a" }] };
  const claims = before.chats.map((chat) => ({ chat: chat.id }));
  assert.equal(windowCreatedChat(before, claims, "a-home", "new-chat"), false);
  assert.equal(windowCreatedChat(before, claims, "room-seat", "new-thread"), false);
  const after = { ...before, rooms: [...before.rooms, { id: "thread", main: "main" }],
    chats: [...before.chats, { id: "new-chat", bot: "a" }, { id: "new-thread", room: "thread", bot: "b" }] };
  assert.equal(windowCreatedChat(after, claims, "a-home", "new-chat"), true);
  assert.equal(windowCreatedChat(after, claims, "b-home", "new-chat"), false);
  assert.equal(windowCreatedChat(after, claims, "room-seat", "new-thread"), true);
  assert.equal(windowCreatedChat(after, claims, "other-seat", "new-thread"), false);
  assert.equal(windowCreatedChat({ ...after, rooms: after.rooms.filter(({ id }) => id !== "main") },
    claims, "room-seat", "new-thread"), false);
  assert.equal(windowOriginMatches(origin, { ...after, environmentId: "same IDs on host B" }), false);
});

test("a delayed floating worker opens with its task only from the original group and navigation", () => {
  const before = { bots: [{ id: "a" }], rooms: [{ id: "main" }, { id: "other" }],
    chats: [{ id: "seat", room: "main", bot: "a" }, { id: "other-seat", room: "other", bot: "a" },
      { id: "private-chat", bot: "a", kind: "chat" }] };
  const tabs = [{ chat: "seat", kind: "room", id: "main" }];
  const pending = { id: "seat", target: "worker", item: 41, mode: "home", stamp: "one", scope: "A/root", at: 200 };
  const current = { id: pending.id, mode: pending.mode, stamp: pending.stamp, scope: pending.scope, now: 1000 };
  assert.equal(windowCreatedChat(before, tabs, pending.id, pending.target, pending.item), false);
  assert.equal(pendingWindowChat(pending, current, before, tabs, windowChatScope(before, tabs)), null);
  const after = { ...before, chats: [...before.chats,
    { id: "worker", kind: "worker", bot: "a", parent: "seat", item: 41 },
    { id: "other-worker", kind: "worker", bot: "a", parent: "other-seat", item: 41 }] };
  const owned = windowChatScope(after, tabs);
  assert.equal(windowCreatedChat(after, tabs, pending.id, pending.target, "41", owned), true);
  assert.ok(!owned.allowed.has("private-chat"));
  assert.deepEqual(pendingWindowChat(pending, current, after, tabs, owned), { chat: "worker", item: 41 });
  assert.equal(pendingWindowChat({ ...pending, target: "other-worker" }, current, after, tabs, owned), null);
  assert.equal(pendingWindowChat({ ...pending, item: 42 }, current, after, tabs, owned), null);
  for (const changed of [{ stamp: "two" }, { scope: "B/root" }, { id: "other-seat" }, { now: 20201 }, { mode: "room" }])
    assert.equal(pendingWindowChat(pending, { ...current, ...changed }, after, tabs, owned), null);
});

test("owned closed history can stay visible only after explicit selection and is never a registration tab", () => {
  const data = { bots: [{ id: "a" }, { id: "b" }, { id: "former", archived: true }], rooms: [], chats: [
    { id: "home", bot: "a", kind: "home" }, { id: "archive", bot: "a", kind: "chat", closed: true },
    { id: "other", bot: "b", kind: "chat", closed: true }, { id: "removed", bot: "former", kind: "chat", closed: true },
  ] };
  const tabs = [{ chat: "home", kind: "bot", id: "a" }];
  const owned = windowChatScope(data, tabs);
  assert.deepEqual(owned.initial, ["home"]);
  assert.deepEqual([...owned.allowed], ["home"]);
  assert.deepEqual([...owned.history], ["archive"]);
  assert.equal(windowViewAvailable(owned, "archive", null), false);
  assert.equal(windowViewAvailable(owned, "archive", "archive"), true);
  assert.equal(windowViewAvailable(owned, "home", "archive"), true);
  assert.equal(windowViewAvailable(owned, "other", "other"), false);
  assert.equal(windowViewAvailable(owned, "removed", "removed"), false);
  const reopened = { ...data, chats: data.chats.map((chat) => chat.id === "archive" ? { ...chat, closed: false } : chat) };
  assert.deepEqual([...windowChatScope(reopened, tabs).allowed], ["home", "archive"]);
});
