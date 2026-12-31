import { test } from "node:test";
import assert from "node:assert/strict";
import { cancelConfirmation, confirmationKey } from "../../mods/bots/confirmation.js";
import {
  acknowledgeSidebarWindow,
  activeSidebarWorkspace,
  botDestination,
  chatTree,
  groupSidebarWorkspaces,
  keepWorkspacePage,
  roomDestination,
  setSidebarChatFold,
  sidebarFloatTarget,
  sidebarFoldEntries,
  sidebarFoldTargets,
  sidebarFrontChat,
  sidebarHeldChat,
  sidebarKey,
  sidebarParentDestination,
  sidebarRequestCurrent,
  sidebarRowPress,
  sidebarScope,
  sidebarVisitAllowed,
  sidebarVisitKey,
  sidebarWindowProbe,
  sidebarWindowsInProbe,
  splitOlderChats,
  windowDestinations,
  workspaceActivity,
} from "../../mods/bots/sidebar-nav.js";

const first = sidebarScope({ key: "local" }, { root: "home", environmentId: "X" });
const second = sidebarScope({ key: "remote" }, { root: "home", environmentId: "Y" });
const valid = {
  bots: [{ id: "same" }, { id: "another" }, { id: "rest", paused: true }],
  chats: [
    { id: "same-home", bot: "same", kind: "home" },
    { id: "side", bot: "same", kind: "chat" },
    { id: "worker", bot: "same", kind: "worker" },
    { id: "closed", bot: "same", kind: "chat", closed: true },
    { id: "hidden", bot: "same", kind: "chat", tab_hidden: 1 },
    { id: "wrong", bot: "another", kind: "chat" },
    { id: "main", bot: "rest", room: "main", kind: "group", seat: 1 },
    { id: "main-second", bot: "same", room: "main", kind: "group", seat: 2 },
    { id: "thread", bot: "same", room: "thread", kind: "group", seat: 1 },
    { id: "other-thread", bot: "same", room: "other-thread", kind: "group", seat: 1 },
  ],
  rooms: [{ id: "main" }, { id: "thread", main: "main" }, { id: "other-thread", main: "other" }],
};

test("returning to a bot uses its last valid conversation then its own Home", () => {
  assert.equal(botDestination(valid, "same", "side").id, "side");
  assert.equal(botDestination(valid, "same", "worker").id, "worker");
  for (const id of [null, "closed", "wrong", "hidden", "thread", "erased"])
    assert.equal(botDestination(valid, "same", id).id, "same-home");
  assert.equal(botDestination(valid, "missing", "same-home"), null);
  assert.equal(botDestination({ ...valid, bots: [{ id: "same", archived: true }] }, "same", "side"), null);
  assert.equal(botDestination(valid, "same", "side", new Set(["same-home"])).id, "same-home");
});

test("a group's last thread returns when away and the main room opens when that thread is front", () => {
  assert.equal(roomDestination(valid, "main", "thread", null).id, "thread");
  assert.equal(roomDestination(valid, "main", "thread", "thread").id, "main-second");
  assert.equal(roomDestination(valid, "main", null, null).id, "main-second");
  assert.equal(roomDestination(valid, "main", "other-thread", null).id, "main-second");
  assert.equal(roomDestination(valid, "other", "thread", null), null);
  const closed = { ...valid, chats: valid.chats.map((chat) =>
    chat.id === "thread" ? { ...chat, closed: true } : chat) };
  assert.equal(roomDestination(closed, "main", "thread", null).id, "main-second");
});

test("only a live window in the exact scope can claim a floating request once", () => {
  const windows = {
    stale: { scope: first, tabs: ["side"], front: "side" },
    live: { scope: first, tabs: ["same-home", "side"], front: "side" },
    elsewhere: { scope: second, tabs: ["same-home", "side"], front: "side" },
    oldRoot: { scope: sidebarScope({ key: "local" }, { root: "old", environmentId: "X" }), tabs: ["side"], front: "side" },
  };
  const choose = (front, tabs) => botDestination(valid, "same", front, tabs);
  assert.deepEqual(windowDestinations(windows, second, choose), { elsewhere: "side" });
  assert.deepEqual(windowDestinations(windows, null, choose), {});
  const targets = windowDestinations(windows, first, choose);
  assert.deepEqual(targets, { stale: "side", live: "side" });
  let request = { scope: first, destinations: targets, token: "one", at: 100 };
  const claim = (owner, scope, tabs, stamp) => {
    const id = sidebarFloatTarget(request, owner, tabs.map((chat) => ({ chat })), null, scope, stamp, 200);
    if (id) request = null;
    return id;
  };
  assert.equal(claim("elsewhere", second, ["side"], "one"), null);
  assert.equal(claim("live", first, ["same-home"], "one"), null);
  assert.equal(claim("live", first, ["side"], "later"), null);
  assert.equal(claim("live", first, ["side"], "one"), "side");
  assert.equal(claim("live", first, ["side"], "one"), null);
});

test("a pending sidebar open yields to a later selection, changed scope or expiry", () => {
  const request = { token: "first", scope: first, at: 100, id: "same-home" };
  assert.equal(sidebarRequestCurrent(request, "first", first, 20100), true);
  assert.equal(sidebarRequestCurrent(request, "second", first, 20100), false);
  assert.equal(sidebarRequestCurrent(request, "first", second, 20100), false);
  assert.equal(sidebarRequestCurrent(request, "first", first, 20101), false);
  assert.equal(sidebarRequestCurrent(request, null, first, 100), false);
});

test("fold history keeps the newest 500 open and closed choices across hosts", () => {
  const x = sidebarKey(first, "same", "side");
  const y = sidebarKey(second, "same", "side");
  const opens = setSidebarChatFold([x], y, true);
  assert.deepEqual(setSidebarChatFold(opens, y, false), [[x, true], [y, false]]);
  const others = Array.from({ length: 499 }, (_, i) => [sidebarKey(first, "same", String(i)), true]);
  assert.deepEqual(sidebarFoldEntries([[x, true], [y, false], ...others]), [[y, false], ...others]);
  assert.deepEqual(setSidebarChatFold([x, y], x, false), [[y, true], [x, false]]);
});

test("the normal pane's shared visits give the rail its bot, thread and focus history", () => {
  const values = new Map();
  const newEnvironment = sidebarScope({ key: "local" }, { root: "home", environmentId: "replacement" });
  const writeInPane = (kind, id, value) => values.set(sidebarVisitKey(first, kind, id), value);
  const readInRail = (scope, kind, id) => values.get(sidebarVisitKey(scope, kind, id));
  const bot = { kind: "bot", id: "same" };
  const room = { kind: "room", id: "main" };
  const now = 3 * 86400000;
  writeInPane("bot", "same", "side");
  writeInPane("room", "main", "thread");
  writeInPane("focus", "side", now - 1);
  assert.equal(sidebarParentDestination(valid, bot, readInRail(first, "bot", "same")).id, "side");
  assert.equal(sidebarParentDestination(valid, room, readInRail(first, "room", "main"), "side").id, "thread");
  assert.equal(sidebarParentDestination(valid, room, readInRail(first, "room", "main"), "thread").id, "main-second");
  assert.equal(readInRail(first, "focus", "side"), now - 1);
  for (const scope of [second, newEnvironment]) assert.equal(readInRail(scope, "bot", "same"), undefined);
});

test("post-confirmation bot restore uses the refreshed validity of its last tab", () => {
  const parent = { kind: "bot", id: "same" };
  assert.equal(sidebarParentDestination(valid, parent, "side").id, "side");
  const changed = { ...valid, chats: valid.chats.map((chat) =>
    chat.id === "side" ? { ...chat, tab_hidden: 1 } : chat) };
  assert.equal(sidebarParentDestination(changed, parent, "side").id, "same-home");
});

test("a visit waiting for a created row requires the same environment, id and navigation stamp", () => {
  const pending = { scope: first, id: "new-thread", stamp: "creation" };
  assert.equal(sidebarVisitAllowed(pending, first, "new-thread", "creation"), true);
  assert.equal(sidebarVisitAllowed(pending, first, "other", "creation"), false);
  assert.equal(sidebarVisitAllowed(pending, first, "new-thread", "already-completed-selection"), false);
  assert.equal(sidebarVisitAllowed(pending, second, "new-thread", "creation"), false);
});

test("sidebar chat body accepts a single click, Enter or Space without repeat", () => {
  assert.equal(sidebarRowPress({ click_count: 1 }), true);
  assert.equal(sidebarRowPress({ click_count: 2 }), false);
  assert.equal(sidebarRowPress({ keystroke: "enter" }, true), true);
  assert.equal(sidebarRowPress({ keystroke: "space" }, true), true);
  assert.equal(sidebarRowPress({ keystroke: "space", is_held: true }, true), false);
  assert.equal(sidebarRowPress({ keystroke: "ctrl-enter" }, true), false);
});

test("workspace overflow keeps the current line and leaves no single hidden line", () => {
  const work = Array.from({ length: 11 }, (_, i) => ({ id: i + 1 }));
  assert.equal(keepWorkspacePage(work.slice(0, 9), 8).length, 9);
  assert.equal(keepWorkspacePage(work.slice(0, 10), 8).length, 8);
  assert.equal(keepWorkspacePage(work.slice(0, 10), 8, work[9]).length, 10);
  assert.deepEqual(keepWorkspacePage(work, 8, work[10]), [...work.slice(0, 8), work[10]]);
});

test("listed conversations put Home first, then attention, running and the most recent other chats", () => {
  const chats = [
    { id: "old", bot: "same", kind: "chat", latest_at: 4 },
    { id: "recent", bot: "same", kind: "chat", latest_at: 5 },
    { id: "running", bot: "same", kind: "chat", tab_hidden: 1, sidebarWorkerLive: 1, latest_at: 2 },
    { id: "needs", bot: "same", kind: "chat", latest_at: 1 },
    { id: "closed", bot: "same", kind: "chat", closed: true, latest_at: 8 },
    { id: "hidden-idle", bot: "same", kind: "chat", tab_hidden: 1 },
    { id: "home", bot: "same", kind: "home" },
  ];
  const data = { chats, approvals: [{ chat: "needs" }] };
  const list = (opts) => chatTree(data, "same", new Map(), opts).rows.map((chat) => chat.id);
  assert.deepEqual(list({}), ["home", "needs", "running", "recent", "old"]);
  assert.deepEqual(list({ viewerTabs: new Set(["recent", "needs"]) }), ["home", "needs", "recent"]);
  assert.equal(list({ showClosed: true }).at(-1), "closed");
});

test("a workspace stays with its exact conversation and attention ranks outrank active and idle lines", () => {
  const home = { id: "home" };
  const firstSide = { id: "side" };
  const secondSide = { id: "side2" };
  const firstHost = { id: "same-line", chat: "side", rank: 2, at: 1, ambiguous: true };
  const secondHost = { id: "same-line", chat: "side2", rank: 2, at: 2, ambiguous: true };
  const ambiguous = { id: "unknown", legacyChat: "side2", rank: 2, at: 2, ambiguous: true };
  const attention = { id: "approval", chat: "side", rank: 0, at: 0 };
  const working = { id: "running", chat: "side", rank: 1, at: 10 };
  const { byChat, heldChats } = groupSidebarWorkspaces(
    [home, firstSide, secondSide],
    [firstHost, secondHost, ambiguous, attention, working],
    home,
  );
  assert.deepEqual(byChat.get("side"), [attention, working, firstHost]);
  assert.deepEqual(byChat.get("side2"), [secondHost]);
  assert.deepEqual(byChat.get("home"), [ambiguous]);
  assert.deepEqual(heldChats, new Set(["side", "side2"]));
});

test("older chats need two dated eligible rows and keep the front and recently focused conversations", () => {
  const day = 86400000;
  const now = 3 * day;
  const base = { bot: "same", kind: "chat", latest_at: day, sidebarWorkerEnded: -1 };
  const data = { chats: [
    { ...base, id: "a", sidebarWorkerEnded: 2 * day },
    { ...base, id: "b" },
    { ...base, id: "needs" },
    { ...base, id: "live", sidebarWorkerLive: 1 },
    { ...base, id: "undated", sidebarWorkerEnded: 0 },
    { ...base, id: "new", sidebarWorkerEnded: now - 100 },
    { ...base, id: "legacy", sidebarWorkerEnded: undefined },
    { ...base, id: "ambiguous" },
    { ...base, id: "focus" },
    { ...base, id: "home", kind: "home" },
  ], approvals: [{ chat: "needs" }], sidebarPeerEnds: [] };
  const { rows, flags } = chatTree(data, "same", new Map(), {});
  const held = new Set(["ambiguous"]);
  const focus = (id) => id === "focus" ? now - 1 : 0;
  const split = (front = null, keep = null) => splitOlderChats(rows, flags, held, focus, front, now, keep);
  assert.deepEqual(split().older.map((chat) => chat.id).sort(), ["a", "b"]);
  assert.equal(split("a").older.length, 0);
  assert.equal(split(null, new Set()).older.length, 0);
  assert.equal(split(null, new Set(["a", "b"])).older.length, 2);
});

test("unanswered questions use the actual origin and item chat and hold older rows", () => {
  const day = 86400000;
  const base = { bot: "same", kind: "chat", latest_at: day, sidebarWorkerEnded: -1 };
  const data = {
    chats: [
      { ...base, id: "quiet" },
      { ...base, id: "parent" },
      { ...base, id: "worker", kind: "worker", parent: "parent" },
      { ...base, id: "originates" },
      { ...base, id: "idle-unfinished", sidebarWorkerPending: 1 },
      { ...base, id: "hidden-idle", sidebarWorkerPending: 1, tab_hidden: 1 },
      { ...base, id: "hidden-live", sidebarWorkerPending: 1, sidebarWorkerLive: 1, tab_hidden: 1 },
      { ...base, id: "finished-recently", sidebarTurnEnded: 3 * day - 1 },
    ],
    items: [{ id: 3, chat: "originates" }],
    questions: [{ id: 8, item: 3, origin: "worker", answer: null, canceled: 0 }],
    sidebarPeerEnds: [],
  };
  function inspect() {
    const tree = chatTree(data, "same", new Map(), {});
    return {
      ...tree,
      older: splitOlderChats(tree.rows, tree.flags, new Set(), () => 0, null, 3 * day).older,
    };
  }
  const held = inspect();
  assert.deepEqual(held.rows.slice(0, 3).map((chat) => chat.id), ["parent", "worker", "originates"]);
  assert.equal(held.rows.some((chat) => chat.id === "hidden-idle"), false);
  assert.equal(held.rows.some((chat) => chat.id === "hidden-live"), true);
  assert.equal(held.flags.get("idle-unfinished").running, true);
  assert.equal(held.flags.get("idle-unfinished").active, false);
  assert.deepEqual(held.older, []);
  data.questions[0].answer = "done";
  assert.deepEqual(inspect().older.map((chat) => chat.id), ["quiet", "parent", "originates"]);
});

test("native workspace and agent activity affect only the scope-qualified work line", () => {
  const home = { id: "home" };
  const x = { key: sidebarKey(first, "same-line"), id: "same-line", chat: "side",
    rank: workspaceActivity(null, [{ status: "blocked" }]), at: 1 };
  const y = { key: sidebarKey(second, "same-line"), id: "same-line", chat: "other",
    rank: workspaceActivity({ status: "idle" }, []), at: 10 };
  const active = { key: sidebarKey(first, "active"), id: "active", chat: "side",
    rank: workspaceActivity({ status: "working" }, []), at: 2 };
  const { byChat, heldChats } = groupSidebarWorkspaces(
    [home, { id: "side" }, { id: "other" }],
    [active, x, y],
    home,
  );
  assert.deepEqual(byChat.get("side"), [x, active]);
  assert.deepEqual(byChat.get("other"), [y]);
  assert.deepEqual(heldChats, new Set(["side"]));
});


test("a group's thread counts as front only in the native pane and tab shown before opening", () => {
  const group = { kind: "room", id: "main" };
  const target = { pane: "pod", tab: "bots" };
  const visible = sidebarFrontChat(target, target, true, "thread");
  assert.equal(sidebarParentDestination(valid, group, "thread", visible).id, "main-second");
  for (const [front, sameHost] of [
    [{ pane: "editor", tab: "other-tab" }, true],
    [{ pane: "editor", tab: "bots" }, true],
    [{ pane: "pod", tab: "other-tab" }, true],
    [target, false],
  ]) {
    const previous = sidebarFrontChat(front, target, sameHost, "thread");
    assert.equal(previous, null);
    assert.equal(sidebarParentDestination(valid, group, "thread", previous).id, "thread");
  }
});

test("only pop-outs that answer this sidebar remain hidden under the hide-popped setting", () => {
  const registrations = {
    stale: { scope: first, tabs: ["side"] },
    running: { scope: first, tabs: ["side"] },
    anotherHost: { scope: second, tabs: ["side"] },
  };
  const now = 1000;
  const requested = sidebarWindowProbe(registrations, first);
  assert.deepEqual(requested.windows, ["running", "stale"]);
  assert.deepEqual(sidebarWindowsInProbe(registrations, requested, null, now), []);
  const probe = { ...requested, at: now, live: {} };
  assert.deepEqual(sidebarWindowsInProbe(registrations, requested, probe, now), []);
  assert.equal(acknowledgeSidebarWindow(probe, "anotherHost", second, now), probe);
  const answered = acknowledgeSidebarWindow(probe, "running", first, now);
  assert.deepEqual(sidebarWindowsInProbe(registrations, requested, answered, now), ["side"]);
  assert.deepEqual(sidebarWindowsInProbe(registrations, requested, answered, now + 45000), []);
  delete registrations.running;
  const afterClose = sidebarWindowProbe(registrations, first);
  assert.deepEqual(sidebarWindowsInProbe(registrations, afterClose, answered, now), []);
  assert.deepEqual(sidebarWindowsInProbe(registrations, sidebarWindowProbe(registrations, second), answered, now), []);
});

test("remote work and local needs-you keep the right conversation out of older chats", () => {
  const day = 86400000;
  const now = 3 * day;
  const base = { bot: "same", kind: "chat", latest_at: day, sidebarWorkerEnded: -1 };
  const data = {
    chats: ["quiet", "remote", "item", "snoozed", "hidden"].map((id) =>
      ({ ...base, id, tab_hidden: id === "hidden" })),
    items: [
      { id: 1, chat: "remote", state: "working" },
      { id: 2, chat: "item", state: "needs_you" },
      { id: 3, chat: "snoozed", state: "needs_you", snoozed: now + 1 },
      { id: 4, chat: "hidden", state: "working" },
    ],
    peerWorkers: [
      { item: 1, finished: null, reachable: 1, observation: { state: "running", idle: false, approval: true } },
      { item: 4, finished: null, reachable: 0, observation: { state: "running", idle: false, question: { message: 5 } } },
      { item: 99, finished: null, reachable: 1, observation: { state: "running", idle: false, approval: true, chat: "quiet" } },
    ],
    sidebarPeerEnds: [],
  };
  function view() {
    const { rows, flags } = chatTree(data, "same", new Map(), {}, now);
    const { older } = splitOlderChats(rows, flags, new Set(), () => 0, null, now);
    return { rows, flags, older: older.map((chat) => chat.id) };
  }
  let result = view();
  assert.deepEqual(result.rows.slice(0, 2).map((chat) => chat.id), ["remote", "item"]);
  assert.deepEqual(result.older, ["quiet", "snoozed"]);
  assert.equal(result.rows.some((chat) => chat.id === "hidden"), false);
  assert.equal(result.flags.get("hidden").running, true);
  assert.equal(result.flags.get("hidden").needs, false);

  data.peerWorkers[1].reachable = 1;
  assert.equal(view().rows.some((chat) => chat.id === "hidden"), true);
  data.peerWorkers.splice(0, 1);
  data.sidebarPeerEnds = [{ chat: "remote", at: now }];
  data.items[0].state = "needs_you";
  assert.equal(view().older.includes("remote"), false);
  data.items[0].state = "done";
  data.items[1].state = "done";
  result = view();
  assert.deepEqual(result.older, ["quiet", "item", "snoozed"]);
});

test("an already-received open request holds the conversation until cancel, expiry or a newer choice", () => {
  const request = { id: "side", token: "one", scope: first, at: 100 };
  const held = [request, null, null];
  assert.equal(sidebarHeldChat(held, first, "one", 150), "side");
  assert.equal(sidebarHeldChat(held, first, "one", 19000), "side");
  assert.equal(sidebarHeldChat(held, second, "one", 19000), null);
  assert.equal(sidebarHeldChat(held, first, "two", 19000), null);
  assert.equal(sidebarHeldChat(held, first, "one", 20101), null);
  assert.equal(sidebarHeldChat([null, null, null], first, "one", 19000), null);
});

test("fold-all uses filtered rows before folder and pin collapse, and sees active work in those rows", () => {
  const local = {
    data: { workspaces: [{ bot: "same", chat: "worker", space: "workspace" }] },
    matchesSpace: (space) => space.machine === null,
    spaceId: (id) => id,
  };
  const remote = {
    ...local,
    matchesSpace: (space) => space.machine === "peer",
    spaceId: (id) => "peer/" + id,
  };
  const shown = [
    { kind: "bot", id: "visible", writable: true, panel: local },
    { kind: "bot", id: "same", writable: true, folder: "closed", panel: local },
    { kind: "bot", id: "pinned", writable: true, pinned: true, panel: local },
    { kind: "bot", id: "offline", writable: false, panel: remote },
    { kind: "room", id: "group", writable: true, panel: local },
  ];
  const space = { id: "workspace", machine: null };
  assert.deepEqual(sidebarFoldTargets(shown).map((row) => row.id), ["visible", "same", "pinned"]);
  assert.equal(activeSidebarWorkspace(local, "same", space), sidebarKey("worker", "workspace"));
  assert.equal(activeSidebarWorkspace(local, "visible", space), null);
  assert.equal(activeSidebarWorkspace(remote, "same", space), null);
});


test("the remote idle observation affects visibility without losing unfinished work", () => {
  const day = 86400000;
  const now = 3 * day;
  const base = { bot: "same", kind: "chat", latest_at: day, sidebarWorkerEnded: -1 };
  const data = {
    chats: [{ ...base, id: "other" }, { ...base, id: "side", tab_hidden: true }],
    items: [{ id: 13, chat: "side", state: "working" }],
    peerWorkers: [{ item: 13, reachable: 1, finished: null, observation: { state: "running", idle: false } }],
    sidebarPeerEnds: [],
  };
  function listed() {
    return chatTree(data, "same", new Map(), {}, now).rows.some((chat) => chat.id === "side");
  }
  assert.equal(listed(), true);
  const worker = data.peerWorkers[0];
  worker.observation.idle = true;
  assert.equal(listed(), false);
  data.chats[1].tab_hidden = false;
  const { rows, flags } = chatTree(data, "same", new Map(), {}, now);
  assert.equal(flags.get("side").running, true);
  assert.equal(flags.get("side").active, false);
  assert.deepEqual(splitOlderChats(rows, flags, new Set(), () => 0, null, now).older, []);
  data.chats[1].tab_hidden = true;
  worker.observation.idle = false;
  assert.equal(listed(), true);
  worker.reachable = 0;
  assert.equal(listed(), false);
  worker.reachable = 1;
  delete worker.observation.idle;
  assert.equal(listed(), false);
});

test("a remote completion keeps its chat out of the older list until the full day has elapsed", () => {
  const day = 86400000;
  const end = 2 * day;
  const base = { bot: "same", kind: "chat", latest_at: day, sidebarWorkerEnded: -1 };
  const data = {
    chats: [{ ...base, id: "other" }, { ...base, id: "side" }],
    items: [{ id: 13, chat: "side", state: "done" }],
    peerWorkers: [],
    sidebarPeerEnds: [{ chat: "side", at: end }],
  };
  function older(now) {
    const { rows, flags } = chatTree(data, "same", new Map(), {}, now);
    return splitOlderChats(rows, flags, new Set(), () => 0, null, now).older.map((chat) => chat.id);
  }
  assert.deepEqual(older(end), []);
  assert.deepEqual(older(end + day - 1), []);
  assert.deepEqual(older(end + day), ["other", "side"]);
  delete data.sidebarPeerEnds;
  assert.deepEqual(older(end + day + 1), []);
});

test("Escape and the cancel button leave the connector editor and its dirty draft intact", () => {
  let held = { id: "side", token: "one", scope: first, at: 100 };
  let cancels = 0;
  let escapes = 0;
  let notices = 0;
  const confirmation = () => ({
    save: () => assert.fail("cancel must not continue opening the other chat"),
    onCancel: () => { held = null; cancels++; },
  });
  const view = {
    mode: "connectors",
    cid: "home",
    connectors: { from: "edit" },
    draft: { original: "before", value: "changed" },
    confirm: confirmation(),
    cancelConfirmation() { cancelConfirmation(this); },
  };
  const ctx = {
    stop_propagation() { escapes++; },
    notify() { notices++; },
  };
  confirmationKey(view, { keystroke: "enter" }, ctx);
  confirmationKey(view, { keystroke: "escape", is_held: true }, ctx);
  assert.equal(cancels, 0);
  assert.equal(sidebarHeldChat([held], first, "one", 150), "side");
  confirmationKey(view, { keystroke: "escape" }, ctx);
  assert.equal(view.confirm, null);
  assert.equal(sidebarHeldChat([held], first, "one", 150), null);
  assert.equal(view.mode, "connectors");
  assert.equal(view.cid, "home");
  assert.deepEqual(view.draft, { original: "before", value: "changed" });
  assert.equal(cancels, 1);
  assert.equal(escapes, 2);
  assert.equal(notices, 1);
  view.confirm = confirmation();
  assert.equal(cancelConfirmation(view), true);
  assert.equal(cancels, 2);
  assert.equal(cancelConfirmation(view), false);
});
