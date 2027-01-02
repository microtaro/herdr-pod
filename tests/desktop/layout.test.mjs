import {
  changeControl,
  changeLaunch,
  changeSwitch,
  memoryLines,
  saveFact,
} from "../../mods/bots/setting-changes.js";
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  groupPortraits,
  orderMembers,
  threadRows,
  missingGroup,
  groupMode,
  suggestGroup,
} from "../../mods/bots/group-pick.js";
import {
  composerState,
  composerPermission,
  saveChoice,
  effortLevels,
  resolvedEffort,
  chooseSetup,
  chooseEffort,
  modelRows,
  permissionChoices,
  searchModels,
  setupParts,
} from "../../mods/bots/launch-options.js";
import { draftFor, saveSchedule } from "../../mods/bots/automation-draft.js";
import { pinState, moveListedPin, renameFolderPin } from "../../mods/bots/pins.js";
import { arrangeRows, sidebarRows } from "../../mods/bots/sidebar-list.js";
import { rowKey, sortRows } from "../../mods/bots/sidebar-order.js";
import { notifications, notificationChoices } from "../../mods/bots/notifications.js";
import { status } from "../../mods/bots/model.js";

test("a project schedule does not send the picker id as a chat or bind a bot", () => {
  const b = { project: "C:\\Work\\Platform", agent: "codex", name: "Platform" };
  const c = { id: "picker-row", projectTarget: b, kind: "project" };
  const draft = draftFor(null, c, b);
  Object.assign(draft, { title: "Daily", prompt: "Check status" });
  for (const mode of ["existing", "new_per_run"]) {
    draft.projectMode = mode;
    const { params: p } = saveSchedule(draft, c, b);
    assert.equal(p.chat, undefined);
    assert.equal(p.bot, undefined);
    assert.equal(p.agentId, "codex");
    assert.equal(p.repo, b.project);
    assert.equal(p.workspace, mode === "existing" ? b.project : undefined);
  }
  draft.permission = "ask";
  draft.args = "--model x";
  const created = saveSchedule(draft, c, b).params;
  assert.equal(created.launchSetupPatch.choices.permissionMode, "ask");
  assert.equal(created.launchSetupPatch.arguments.value, "--model x");
  assert.equal(created.extraAgentArgs, undefined);
  const job = { id: 7, title: "Daily", prompt: "Check", definition: JSON.stringify({
    workspaceMode: "existing", launchPreferences: { permissionMode: "ask" }
  }) };
  const edit = draftFor(job, c, b);
  assert.equal(edit.permission, "ask");
  assert.equal(saveSchedule(edit, c, b).params.updates.launchSetupPatch, undefined);
  edit.permission = "read";
  assert.equal(saveSchedule(edit, c, b).params.updates.launchSetupPatch.choices.permissionMode, "read");
});
test("skill subscriptions refresh the list and failed project switches restore the saved target", async () => {
  let active, root = "/platform";
  const calls = [];
  const cx = { spawn(fn) { active = fn({ notify() {} }); } };
  const v = {
    profile: { id: "Sora", revision: 1, project: root, skills: [], delegate: true },
    inputs: { project: { value: () => root, set_value: (value) => (root = value) } },
    mode: "edit", initialSchedule: {}, controlQueue: { pending: {} }, reload() {},
    rpc: {
      async call(method, params) {
        calls.push(method);
        if (method === "profile") return { skills: ["api", "platform"] };
        if (params.updates.projectId) throw Error("conflict");
        return { bot: "Sora", revision: 2 };
      },
    },
  };
  changeControl(v, cx, { skillProjects: ["/api", "/platform"] });
  await active;
  assert.deepEqual(calls, ["bot.controls", "profile"]);
  assert.deepEqual(v.profile.skills, ["api", "platform"]);
  assert.deepEqual(v.profile.skillProjects, ["/api", "/platform"]);
  root = "/other";
  v.delegate = false;
  v.projectDraft = { root };
  changeControl(v, cx, { projectId: root });
  await active;
  assert.match(v.error, /conflict/);
  assert.equal(root, "/platform");
  assert.equal(v.delegate, true);
  assert.equal(v.projectDraft, null);
});

test("a stricter bot policy takes precedence over an old chat choice", () => {
  for (const [bot, chat, expected] of [
    ["read", "auto", "read"],
    ["ask", "auto", "ask"],
    ["full-access", "ask", "ask"],
    ["full-access", "standard", "standard"],
  ]) {
    assert.equal(composerPermission({ permission_choice: chat }, { permission: bot }), expected);
  }
});

test("memory saves a single line without committing another field or dropping later input", () => {
  assert.equal(memoryLines(""), 0);
  assert.equal(memoryLines("a\n\nb\n\n"), 3);
  let typed = "first",
    body = "",
    finish;
  const v = {
    mode: "edit",
    editorPage: "memory",
    profile: { id: "bot", memoryHash: "before" },
    savedNotes: { memory: "" },
    inputs: {
      memory: { value: () => body, set_value: (t) => (body = t) },
      newFact: { value: () => typed, set_value: (t) => (typed = t) },
    },
    request(cx, method, args, done) {
      assert.equal(method, "note.save");
      assert.deepEqual(args, {
        file: "MEMORY.md",
        bot: "bot",
        expected: "before",
        action: "add",
        text: "first",
      });
      finish = done;
    },
  };
  saveFact(v, {}, "add", { text: typed });
  typed = "second";
  finish({ body: "- first\n", facts: [{ text: "first" }], hash: "after" });
  assert.equal(v.profile.memoryHash, "after");
  assert.equal(v.savedNotes.memory, "- first\n");
  assert.equal(typed, "second");
});

test("Fast follows the bot only in home and inherited group chats and clears with model changes", () => {
  const b = { agent: "codex", model: "one", service_tier: "priority" };
  const chat = { agent: "codex", model: "one", kind: "chat" };
  assert.equal(composerState(chat, b).serviceTier, null);
  assert.equal(composerState({ ...chat, kind: "group", agent_effort: "" }, b).serviceTier, null);
  assert.equal(composerState({ ...chat, kind: "group" }, b).serviceTier, "priority");
  assert.equal(composerState({ ...chat, service_tier: "default" }, b).expected.serviceTier, "default");
  let model = "one";
  const v = {
    composerSetup: composerState({ ...chat, kind: "home" }, b),
    inputs: { composerModel: { value: () => model, set_value: (t) => (model = t) } },
  };
  chooseSetup(v, "composerModel", "codex", "one", "low");
  assert.equal(v.composerSetup.serviceTier, "priority");
  chooseSetup(v, "composerModel", "codex", "two");
  assert.equal(v.composerSetup.serviceTier, null);
});

test("new groups need two seats, edits preserve existing seats and drop a removed default", () => {
  assert.ok(missingGroup("Workshop", 1, false));
  assert.equal(missingGroup("Workshop", 1, true), "");
  assert.ok(missingGroup(" ", 2, false));
  assert.ok(missingGroup("Workshop", 33, false));
  assert.deepEqual(orderMembers(["a", "b", "c"], ["c", "d", "b"]), ["b", "c", "d"]);
  assert.equal(groupMode("", ["a", "b"]), "a");
  assert.equal(groupMode("a", ["b"]), "mention");
  assert.equal(groupMode("all", ["b"]), "all");
  assert.equal(suggestGroup(["甲", "乙"]), "甲、乙");
  assert.ok(suggestGroup(["a".repeat(63) + "🌏", "b"]).length <= 64);
});

test("model discovery respects explicit unsupported effort and distinguishes a default from an inherited choice", () => {
  const rows = [
    { id: "no", efforts: [] },
    { id: "six", label: "Astra", efforts: ["high", "ultra", "xhigh", "high"] },
  ];
  assert.deepEqual(effortLevels("codex", rows, "no"), []);
  assert.deepEqual(effortLevels("codex", rows, "six"), ["high", "xhigh", "ultra"]);
  assert.deepEqual(effortLevels("agy", rows, "six"), []);
  assert.equal(searchModels("codex", rows, " AST ")[0].id, "six");
  assert.deepEqual(
    modelRows({ rows }, ["custom", "custom", "six"], "no").map((r) => r.id),
    ["no", "six", "custom"],
  );
  let id = "six";
  const input = {
    value: () => id,
    set_value: (v) => {
      id = v;
    },
  };
  const v = {
    agent: "codex",
    effort: "ultra",
    inputs: { model: input, workerModel: input, chatModel: input },
    bot: { agent: "codex" },
    modelLists: new Map([["codex", { rows }]]),
  };
  chooseSetup(v, "model", "codex", "no");
  assert.equal(v.effort, "");
  chooseSetup(v, "workerModel", "codex", "six", "");
  assert.equal(v.workerEffortChosen, true);
  chooseSetup(v, "chatModel", "codex", "six", "ultra");
  chooseSetup(v, "chatModel", "claude");
  assert.equal(v.chatEffort, "");
  assert.equal(id, "");
  assert.deepEqual(
    permissionChoices("codex").map((x) => x[0]),
    ["standard", "ask", "auto", "full-access", "read"],
  );
  assert.deepEqual(
    permissionChoices("agy", false).map((x) => x[0]),
    ["standard"],
  );
});

test("new bot schedules start a fresh session and never make another turn without the switch", () => {
  const bot = { id: "a", agent: "codex" };
  const home = { id: "h", agent: "codex", kind: "home" };
  const draft = { ...draftFor(null, home, bot), title: "review", prompt: "weekly" };
  const saved = () => saveSchedule(draft, home, bot).params.bot;
  assert.deepEqual(saved(), { botId: "a", runsIn: "new", resultsTo: "chat" });
  draft.react = true;
  assert.equal(saved().letBotReact, true);
  draft.results = "none";
  assert.equal(saved().letBotReact, undefined);
  draft.destination = "chat";
  assert.equal(saved().letBotReact, undefined);
  assert.equal(draftFor(null, { ...home, kind: "chat" }, bot).destination, "chat");
});

test("automation edits preserve the host launch definition and use the original version", () => {
  const bot = { id: "a", agent: "codex" },
    chat = { id: "c", title: "Test", agent: "codex" };
  const d = draftFor(null, chat, bot);
  assert.equal(d.enabled, false);
  assert.throws(() => saveSchedule(d, chat, bot));
  Object.assign(d, {
    title: " Morning ",
    prompt: "text",
    destination: "new",
    agent: "claude",
    model: "one",
    effort: "high",
  });
  const create = saveSchedule(d, chat, bot);
  assert.equal(create.op, "automation.create");
  assert.equal(create.params.title, "Morning");
  assert.deepEqual(create.params.bot.agentSetup, { agent: "claude", model: "one", effort: "high" });
  const edit = draftFor(
    {
      id: 3,
      version: 4,
      title: "test",
      prompt: "x",
      definition: JSON.stringify({
        bot: create.params.bot,
        precheck: { command: "check", timeoutSeconds: 50 },
      }),
    },
    chat,
    bot,
  );
  assert.equal(edit.model, "one");
  edit.timeout = "0";
  assert.throws(() => saveSchedule(edit, chat, bot));
  edit.precheck = "";
  const saved = saveSchedule(edit, chat, bot);
  assert.equal(saved.op, "automation.update");
  assert.equal(saved.params.expectedVersion, 4);
  assert.equal(saved.params.updates.precheck, null);
  assert.equal(Object.hasOwn(saved.params.updates, "bot"), false);
  edit.react = true;
  const changed = saveSchedule(edit, chat, bot).params.updates.bot;
  assert.deepEqual(changed, { ...create.params.bot, letBotReact: true });
  assert.equal(edit.definition.bot.letBotReact, undefined);
  const reopened = draftFor({id: 3, version: 5, title: "test", prompt: "x",
    definition: JSON.stringify({bot: changed})}, chat, bot);
  reopened.results = "none";
  assert.deepEqual(saveSchedule(reopened, chat, bot).params.updates.bot,
    { ...create.params.bot, resultsTo: "none" });
  d.destination = "project";
  assert.throws(() => saveSchedule(d, chat, bot));
});

test("a pinned room, bot and their folder never duplicate or reparent entries", () => {
  const bots = [
    { id: "a", folder: "blue", name: "a" },
    { id: "b", folder: "blue", name: "b" },
    { id: "c", folder: "", name: "c" },
  ];
  const rooms = [{ id: "r", folder: "blue", name: "r" }];
  const panel = { host: { key: "host" }, ready: true, data: {
    bots, rooms, folders: ["blue"], items: [],
    chats: [...bots.map((b) => ({ id: "home-" + b.id, bot: b.id, kind: "home" })),
      { id: "group-r", bot: "b", room: "r" }],
  } };
  const room = rowKey("host", "room", "r"), folder = rowKey("host", "folder", "blue"), a = rowKey("host", "bot", "a");
  const missing = rowKey("absent", "bot", "hidden");
  const pins = pinState({ keys: [room, folder, missing, a, room] });
  const { rows } = sidebarRows([panel]);
  const get = (state, q = "") =>
    arrangeRows([panel], rows, state, q, "manual").visible.map((r) => r.id);
  assert.deepEqual(get(pins), ["r", "b", "a", "c"]);
  const moved = moveListedPin(pins, [room, folder, a], a, folder);
  assert.deepEqual(moved.keys, [room, a, missing, folder]);
  assert.deepEqual(get(moved), ["r", "a", "b", "c"]);
  assert.deepEqual(get({ ...pins, folded: true }), ["c"]);
  assert.deepEqual(get({ ...pins, folded: true }, "x"), get(pins));
  const legacy = pinState({ keys: ["room:r", "folder:blue", "bot:a"] });
  assert.equal(renameFolderPin(legacy, "blue", "red").keys[1], "folder:red");
  assert.deepEqual(renameFolderPin(legacy, "blue", "").keys, ["room:r", "bot:a"]);
  assert.equal(bots[0].folder, "blue");
});

test("notification types are independent, preserve mute and do not replay a saved transcript", () => {
  const bot = { id: "a", name: "A", muted: 0 };
  const chat = { id: "c", bot: "a", title: "C", running: 1 };
  const before = { bots: [bot], chats: [chat], questions: [], items: [], rooms: [], approvals: [] };
  const done = { ...before, chats: [{ ...chat, running: 0, last_delivery: "sent", result_key: "10:home" }] };
  const next = { ...done, approvals: [{ id: "ap1", chat: "c" }] };
  assert.equal(status(bot, next, []), "needs_you");
  assert.equal(notifications(before, next).length, 2);
  assert.deepEqual(notifications(next, next), []);
  assert.deepEqual(
    notifications(done, { ...done, chats: [{ ...done.chats[0], latest: 22, unread: 2 }] }),
    [],
  );
  const current = { ...bot, notification_prefs: '{"taskComplete":false}' };
  assert.equal(notifications(before, { ...next, bots: [current] })[0].title, "A  ·  操作の許可");
  assert.deepEqual(notifications(before, { ...done, bots: [current] }), []);
  assert.equal(
    notificationChoices({ preferences: '{"notifications":{"taskComplete":false}}' }).taskComplete,
    false,
  );
  assert.deepEqual(notifications(before, { ...next, bots: [{ ...bot, muted: 1 }] }), []);
  const fail = { ...chat, room: "r", running: 0, last_delivery: "failed", result_key: "10:worker" };
  assert.equal(notifications(before, { ...done, chats: [fail] }).length, 1);
  assert.deepEqual(notifications(before, { ...done, chats: [fail], rooms: [{ id: "r", muted: true }] }), []);
  assert.deepEqual(notifications(before, { ...done, chats: [{ ...fail, last_delivery: "stopped" }] }), []);
  for (const kind of ["home", "chat", "group"]) {
    const own = { ...fail, room: null, result_key: "10:" + kind };
    assert.equal(notifications(before, { ...done, chats: [own] })[0].title, "A  ·  完了できませんでした");
    const off = { ...bot, notification_prefs: '{"couldNotFinish":false}' };
    assert.deepEqual(notifications(before, { ...done, bots: [off], chats: [own] }), []);
  }
});

test("bot and group sorting keeps pending, unread, active and recent signals separate", () => {
  const bots = ["new", "pending", "active", "idle"].map((id, position) => ({
    id,
    position,
    created: position + 1,
    name: id,
    folder: "",
  }));
  const rooms = [{ id: "team", folder: "", name: "team", position: 6, created: 1 }];
  const panel = { host: { key: "activity" }, ready: true, data: {
    bots, rooms,
    chats: [
      ...bots.map((b) => ({ bot: b.id, id: "home-" + b.id, kind: "home" })),
      { bot: "active", id: "worker", running: 1, latest_at: 53 },
      { bot: "idle", room: "team", id: "group", unread: 1, latest_at: 37 },
      { bot: "pending", id: "ask", latest_at: 2 },
      { bot: "new", id: "recent", latest_at: 84 },
      { bot: "idle", id: "closed", closed: true, unread: 3, latest_at: 110 },
    ],
    items: [{ bot: "idle", updated: 4 }],
    approvals: [{ chat: "ask" }],
  } };
  const { rows } = sidebarRows([panel]);
  assert.equal(rows.find((r) => r.id === "idle").signal, 3);
  const order = (sort) => sortRows(rows, sort).map((r) => r.id);
  assert.deepEqual(order("manual"), ["new", "pending", "active", "idle", "team"]);
  assert.deepEqual(order("smart"), ["pending", "team", "active", "new", "idle"]);
  assert.deepEqual(order("recent"), ["new", "active", "team", "idle", "pending"]);
  assert.deepEqual(order("name"), ["active", "idle", "new", "pending", "team"]);
});

test("composer picks keep the chat and serialize quick model and effort changes", async () => {
  const bot = { id: "b", revision: 3, agent: "codex", model: "one", effort: "high", permission: "standard" };
  const chat = { id: "h", agent: "codex", model: "one", agent_effort: null, permission_choice: "ask" };
  assert.equal(composerPermission(chat, bot), "ask");
  assert.equal(composerPermission(chat, { ...bot, permission: "read" }), "read");
  assert.equal(composerState({ ...chat, agent_effort: "" }, bot).effort, "");
  assert.equal(composerState({ ...chat, model: "other" }, bot).effort, "");
  const state = composerState(chat, bot),
    calls = [];
  let finished;
  const cx = {
    spawn(run) {
      finished = run({ notify() {} });
    },
  };
  const v = {
    cid: chat.id,
    composerSetup: state,
    inputs: { composerModel: { value: () => "two" } },
    reload() {},
    rpc: {
      async call(op, p) {
        calls.push([op, p]);
        return { ...p.expected, chat: p.chat, model: p.model, revision: p.expected.revision + 1 };
      },
    },
  };
  saveChoice(v, cx);
  state.effort = "low";
  saveChoice(v, cx);
  v.cid = "other";
  state.effort = "ultra";
  saveChoice(v, cx);
  await finished;
  assert.deepEqual(
    calls.map(([op, p]) => [op, p.chat, p.expected.revision, p.effort]),
    [
      ["chat.configure", "h", 3, "high"],
      ["chat.configure", "h", 4, "low"],
    ],
  );
  assert.equal(state.saving, false);
  assert.equal(state.expected.revision, 5);
});

test("group tabs keep one active chat per thread and exclude other groups and former members", () => {
  const data = {
    rooms: [
      { id: "aside", main: "root", name: "Root · 1", untitled: 1, created: 3 },
      { id: "root", name: "Root", created: 1 },
      { id: "closed", main: "root", archived: 1 },
      { id: "other", name: "Other" },
      { id: "left", main: "root" },
    ],
    bots: [{ id: "a", paused: true }, { id: "b" }, { id: "gone", archived: true }],
    chats: [
      { room: "root", id: "0", bot: "a", seat: 0 },
      { room: "root", id: "1", bot: "b", seat: 1 },
      { room: "aside", id: "2", bot: "a", seat: 0 },
      { room: "aside", id: "3", bot: "b", seat: 1, unread: 1 },
      { room: "left", id: "4", bot: "gone" },
      { room: "left", id: "5", bot: "b", closed: 1 },
      { room: "closed", id: "6", bot: "b" },
      { room: "other", id: "7", bot: "b" },
    ],
  };
  const tabs = threadRows(data, "root", "2");
  assert.deepEqual(
    tabs.map((r) => [r.chat.id, r.name, r.unread]),
    [
      ["1", "Root", false],
      ["2", "新規スレッド", true],
    ],
  );
  assert.equal(threadRows(data, "root", "0")[0].chat.id, "0");
});

test("switches and launch options acknowledge only their own fields in revision order", async () => {
  let done,
    model = "one";
  const calls = [],
    cx = {
      spawn: (f) => {
        done = f(cx);
      },
      notify() {},
    };
  const v = {
    mode: "edit",
    profile: { id: "A", name: "Saved", agent: "codex", revision: 7, permission: "standard" },
    inputs: { model: { value: () => model, set_value: (x) => (model = x) }, name: { value: () => "Draft" } },
    effort: "high",
    agent: "codex",
    controlQueue: { pending: {} },
    schedule: { muted: false },
    initialSchedule: { muted: false },
    reload() {},
    editorFocus: { focus() {} },
    rpc: {
      async call(op, p) {
        calls.push({ op, ...p });
        return { bot: p.bot, revision: p.revision + 1 };
      },
    },
  };
  changeLaunch(v, cx);
  v.effort = "low";
  changeLaunch(v, cx);
  changeSwitch(v, cx, "muted");
  changeControl(v, cx, { permission: "ask" });
  await done;
  assert.deepEqual(
    calls.map((c) => [c.op, c.bot, c.revision, Object.keys(c.updates).sort()]),
    [
      ["bot.controls", "A", 7, ["agent", "launch"]],
      ["bot.controls", "A", 8, ["agent", "launch", "muted", "permission"]],
    ],
  );
  assert.equal(v.profile.name, "Saved");
  assert.equal(v.profile.effort, "low");
  assert.equal(v.initialSchedule.muted, true);
  assert.equal(v.profile.permission, "ask");
  assert.equal(v.controlQueue.saving, false);
  v.agent = "claude";
  model = "opus";
  changeLaunch(v, cx);
  assert.equal(v.agent, "codex");
  assert.equal(model, "one");
  assert.equal(calls.length, 2);
  v.confirm.save(cx);
  await done;
  assert.equal(v.profile.agent, "claude");
  assert.equal(v.profile.model, "opus");
  v.rpc.call = async () => {
    throw Error("conflict");
  };
  changeSwitch(v, cx, "muted");
  await done;
  assert.equal(v.initialSchedule.muted, true);
  assert.match(v.error, /conflict/);
});

import {
  groupAudience,
  mentionToken,
  mentionChoices,
  completionEdit,
  recentPick,
} from "../../mods/bots/mentions.js";
test("preview chooses one member only for a single unambiguous group recipient", () => {
  const bots = [
    { id: "A", name: "設計" },
    { id: "B", name: "レビュー" },
    { id: "C", name: "設計図" },
    { id: "D", name: "QA bot" },
  ];
  const preview = (message, mode = "A", override = []) => groupAudience(message, mode, bots, override);
  assert.equal(preview("").bot.id, "A");
  assert.equal(preview("@レビュー これ").bot.id, "B");
  const names = [...bots, { id: "E", name: "QA" }];
  assert.equal(groupAudience(mentionToken("QA") + "bot", "mention", names).bot.id, "E");
  assert.equal(groupAudience("@QA bot", "mention", names).bot.id, "D");
  assert.equal(preview("@レビューから @レビュー です").bot.id, "B");
  assert.equal(preview("@設計図が必要").bot.id, "C");
  assert.equal(preview("a@example.com @QA bot").bot.id, "D");
  assert.equal(preview("hello @設計", "all").bot.id, "A");
  assert.equal(preview("@レビュー @everyone").ids.length, 4);
  assert.equal(preview("hello", "mention").bot, null);
  assert.equal(preview("@foo hello").invalid, true);
  assert.equal(preview("@foo").bot.id, "A");
  assert.equal(preview("@設計 /compact @レビュー").bot.id, "A");
  assert.equal(preview("@設計 @レビュー").bot, null);
  assert.equal(preview("> @レビュー\n\n    @everyone").bot.id, "A");
  assert.equal(preview("hello `@レビュー`").bot.id, "A");
  assert.equal(preview("@everyone", "A", ["B"]).bot.id, "B");
  assert.equal(preview("@everyone", "A", ["unknown"]).invalid, true);
  assert.equal(groupAudience("@設計 ", "A", [...bots, { name: "設計", id: "E" }]).invalid, true);
  assert.equal(mentionChoices("@eve", 4, bots).options[0].name, "everyone");
  assert.equal(mentionChoices("a@eve", 5, bots), null);
  assert.equal(mentionChoices("担当は@設", 5, bots).options.length, 2);
  assert.equal(mentionChoices("ユーザー@eve", 8, bots).options[0].name, "everyone");
  assert.equal(preview("宛先は@レビュー").bot.id, "B");
  const url = "https://example.org/目录@設計";
  assert.equal(mentionChoices(url, url.length, bots), null);
  assert.deepEqual(preview(url, "mention").ids, []);
  assert.deepEqual(preview(url + "。宛先は@レビュー", "mention").ids, ["B"]);
  assert.equal(mentionChoices("メモ @設", 5, bots).options.length, 2);
});

import { firstMessage } from "../../mods/bots/first-message.js";
test("setup progress and retry never echo the setup prompt or tool arguments", () => {
  const first = {
    id: 5,
    role: "setup",
    purpose: "greeting",
    chat: "c",
    body: "private kickoff",
    delivery: "running",
  };
  const tool = { id: 6, role: "tool", reply_to: 5, body: "read SOUL.md with private arguments" };
  const result = firstMessage([first, tool]);
  assert.deepEqual(result.setup.activities, ["役割とメモリー"]);
  assert.equal(JSON.stringify(result).includes("private"), false);
  const failure = { ...first, delivery: "failed", error: "stopped" };
  assert.equal(firstMessage([failure]).setup.retry, true);
  const retried = { ...failure, purpose: "greeting-retry" };
  assert.equal(firstMessage([retried]).setup.retry, false);
  const answer = { id: 7, chat: "c", role: "agent", body: "Hello" };
  assert.deepEqual(firstMessage([retried, tool, answer]), { messages: [answer] });
});

import { distributionPath } from "../../mods/bots/fleet.js";
test("Windows project picker paths stay in the selected WSL distribution", () => {
  assert.equal(distributionPath("\\\\wsl.localhost\\Ubuntu\\home\\project", "ubuntu"), "/home/project");
  assert.equal(distributionPath("\\\\wsl$\\Ubuntu", "Ubuntu"), "/");
  assert.throws(() => distributionPath("\\\\wsl$\\Debian\\join", "Ubuntu"));
  assert.equal(distributionPath("\\\\files\\project\\A", "Ubuntu"), null);
  assert.equal(distributionPath("C:\\Users\\Project", "Ubuntu"), null);
});

test("only an exact native edit at an active mention can become a completion", () => {
  const text = "🖊 @eve です";
  const at = text.indexOf(" ");
  const choice = { text, at: at + 5 };
  const change = (
    insert,
    before = text.slice(0, choice.at),
    after = text.slice(choice.at),
    end = before.length + insert.length,
  ) => completionEdit(choice, before + insert + after, { start: before.length + insert.length, end });
  assert.equal(change("  ").key, "tab");
  assert.equal(change("\n").key, "enter");
  assert.equal(change("\t").end, choice.at + 1);
  assert.equal(change(" "), null);
  assert.equal(change("  追加"), null);
  assert.equal(change("\n", "他の文字"), null);
  assert.equal(change("\n", undefined, "別の文"), null);
  assert.equal(change("\n", undefined, undefined, 0), null);
  assert.equal(completionEdit(null, "\n", { start: 1, end: 1 }), null);
});

test("group mention menu lists up to three recent picks then names, and ranks multiword searches", () => {
  const bots = ["Developer QA", "QA bot", "QA", "Eng - Neil", "設計レビュー"].map((name, id) => ({
    name,
    id: "id" + id,
  }));
  const recent = ["id1", "id3", "id2", "id4", "id0", "everyone", "id0"].reduce(recentPick, []);
  assert.deepEqual(recent, ["id0", "everyone", "id4", "id2", "id3"]);
  const pick = (q) => mentionChoices(q, q.length, bots, recent);
  assert.deepEqual(
    pick("@")
      .options.slice(0, 3)
      .map((b) => b.name),
    ["Developer QA", "everyone", "設計レビュー"],
  );
  assert.equal(pick("@").recentCount, 3);
  assert.equal(pick("@q").recentCount, 0);
  assert.deepEqual(
    pick("@qa").options.map((b) => b.name),
    ["QA", "QA bot", "Developer QA"],
  );
  assert.equal(pick("@英"), null);
  assert.equal(pick("@レビュー").options[0].name, "設計レビュー");
  assert.equal(pick("@engn").options[0].name, "Eng - Neil");
  assert.equal(pick("@eng n").options[0].name, "Eng - Neil");
  assert.equal(pick("@eng ").options[0].name, "Eng - Neil");
  assert.equal(pick("@QA "), null);
  assert.equal(pick("@eve\n"), null);
  assert.equal(pick("@ever yone"), null);
});

test("an effort is never part of the truncatable model name", () => {
  const state = {
    agent: "codex",
    effort: "xhigh",
    mode: "new",
    permission: "read",
    inputs: { model: { value: () => "gpt-6.3-astra" } },
    modelLists: new Map([["codex", { rows: [{ id: "gpt-6.3-astra", label: "GPT-6.3-Astra" }] }]]),
  };
  assert.deepEqual(setupParts(state, "model"), {
    agent: "codex",
    name: "GPT-6.3-Astra",
    level: "超高",
    label: "Codex · GPT-6.3-Astra · 超高",
  });
  state.inputs.model.value = () => "";
  state.effort = "";
  state.chatDefault = true;
  state.permission = "standard";
  assert.equal(setupParts(state, "model").name, "●  チャット既定");
  assert.equal(setupParts(state, "model").level, "");
});

test("group faces show up to three people, then the remaining count, and just a pair for tabs", () => {
  const ids = (n, tab = false) => groupPortraits(n, tab).map(([i]) => i);
  assert.deepEqual(ids(0), []);
  assert.deepEqual(ids(1), [0]);
  assert.deepEqual(ids(2), [1, 0]);
  assert.deepEqual(ids(3), [1, 0, 2]);
  assert.deepEqual(ids(4), [1, 0, null]);
  assert.deepEqual(ids(32, true), [1, 0]);
  for (const n of [1, 2, 3, 4, 32])
    for (const [, x, y, d] of groupPortraits(n)) assert.ok(Math.max(x, y) + d <= 28);
});

test("group model search matches the model label and id but cannot switch agents", () => {
  const rows = [{ id: "gpt-6.3-astra", label: "GPT-6.3-Astra" }];
  assert.deepEqual(searchModels("", rows, "codex"), []);
  assert.deepEqual(searchModels("", rows, "astra"), rows);
  assert.deepEqual(searchModels("codex", rows, "codex"), rows);
});

import { itemPreview } from "../../mods/bots/model.js";
test("an opened item section remembers its rows and search always shows all matches", () => {
  assert.deepEqual(itemPreview(6, false, ""), { shown: 6, more: 0, fewer: false });
  assert.deepEqual(itemPreview(7, false, ""), { shown: 5, more: 2, fewer: false });
  assert.deepEqual(itemPreview(9, true, ""), { shown: 9, more: 0, fewer: true });
  assert.deepEqual(itemPreview(9, true, "検算"), { shown: 9, more: 0, fewer: false });
});

test("effective defaults are shown without manufacturing an unsupported effort", () => {
  const rows = [{ id: "a", isDefault: true, efforts: ["low", "max"], defaultEffort: "max" }];
  assert.equal(resolvedEffort("codex", rows, "", ""), "max");
  assert.equal(resolvedEffort("codex", rows, "a", "low"), "low");
  assert.equal(resolvedEffort("claude", [], "opus", ""), "");
  assert.deepEqual(effortLevels("codex", rows, "a"), ["low", "max"]);
});

test("agy effort selection uses only listed variants of this exact family", () => {
  const rows = ["neon-low", "neon-high", "other-max", "neon:medium"].map((id) => ({ id }));
  let id = "neon-low";
  const v = {
    composerSetup: { agent: "agy", effort: "" },
    inputs: { composerModel: { value: () => id, set_value: (x) => (id = x) } },
    modelLists: new Map([["agy", { rows }]]),
  };
  assert.deepEqual(effortLevels("agy", rows, id), ["low", "high"]);
  chooseSetup(v, "composerModel", "agy", id, "high");
  assert.equal(id, "neon-high");
  assert.equal(v.composerSetup.effort, "");
  assert.equal(resolvedEffort("agy", rows, id, ""), "high");
  chooseSetup(v, "composerModel", "agy", id, "max");
  assert.equal(id, "neon-high");
});

test("agy composer effort and explicit model selection send the same model choice", async () => {
  const bot = { id: "b", revision: 1, agent: "agy", model: "neon-low" };
  const chat = { id: "home", kind: "home", agent: "agy", model: "neon-low" };
  const rows = ["neon-low", "neon-high"].map((id) => ({ id }));
  const calls = [];
  let done;
  const cx = { spawn: (run) => (done = run(cx)), notify() {} };
  for (const viaEffort of [true, false]) {
    let picked = "neon-low";
    const v = {
      cid: "home", chat, bot, composerSetup: composerState(chat, bot),
      inputs: { composerModel: { value: () => picked, set_value: (value) => (picked = value) } },
      modelLists: new Map([["agy", { rows }]]),
      reload() {},
      rpc: { async call(op, p) {
        calls.push([op,p]);
        return { chat: p.chat, bot: "b", revision: 2, agent: p.agent, model: p.model };
      } },
    };
    if (viaEffort) {
      assert.equal(chooseEffort(v, "composerModel", "agy", picked, "max", cx), false);
      assert.equal(calls.length, 0);
      chooseEffort(v, "composerModel", "agy", picked, "high", cx);
    } else {
      chooseSetup(v, "composerModel", "agy", "neon-high");
      saveChoice(v, cx, undefined, true);
    }
    await done;
  }
  assert.deepEqual(calls[0], calls[1]);
  assert.equal(calls[0][1].model, "neon-high");
  assert.equal(calls[0][1].effort, "");
  assert.equal(calls[0][1].adoptModel, true);
});

test("Antigravity can select minimal, reopen the picker and return to low", async () => {
  for (const separator of ["-", ":"]) {
    const family = "neon" + separator;
    const bot = { id: "b", revision: 1, agent: "agy", model: family + "low" };
    const chat = { id: "home", kind: "home", agent: "agy", model: bot.model };
    const rows = ["minimal", "low", "ultra"].map((level) => ({ id: family + level }));
    let picked = bot.model, done;
    const calls = [];
    const cx = { spawn: (run) => (done = run(cx)), notify() {} };
    const v = {
      cid: "home", chat, bot, composerSetup: composerState(chat, bot),
      inputs: { composerModel: { value: () => picked, set_value: (value) => (picked = value) } },
      modelLists: new Map([["agy", { rows }]]),
      reload() {},
      rpc: { async call(op, p) {
        calls.push(p);
        return { chat: p.chat, bot: bot.id, revision: calls.length + 1, agent: p.agent, model: p.model };
      } },
    };
    chooseEffort(v, "composerModel", "agy", picked, "minimal", cx);
    await done;
    assert.equal(picked, family + "minimal");
    assert.equal(resolvedEffort("agy", rows, picked, ""), "minimal");
    assert.deepEqual(effortLevels("agy", rows, picked), ["minimal", "low"]);
    v.chat = { ...chat, model: picked };
    v.bot = { ...bot, model: picked, revision: 2 };
    v.composerSetup = composerState(v.chat, v.bot);
    chooseEffort(v, "composerModel", "agy", picked, "low", cx);
    await done;
    assert.deepEqual(calls.map((p) => [p.model, p.effort, p.adoptModel]), [
      [family + "minimal", "", true],
      [family + "low", "", true],
    ]);
  }
});

test("a home pick refreshes the open settings panel only for the same bot and chat", async () => {
  for (const kind of ["home", "chat", "group"]) {
    const bot = { id: "a", revision: 1, agent: "codex", model: "a", effort: "low" };
    const chat = { id: "c", kind, agent: "codex", model: "a" };
    let saved,
      model = "a";
    const v = {
      cid: "c",
      mode: "edit",
      profile: { ...bot },
      chat,
      composerSetup: composerState(chat, bot),
      inputs: { composerModel: { value: () => "b" }, model: { set_value: (x) => (model = x) } },
      reload() {},
      rpc: {
        async call() {
          return { chat: "c", bot: "a", model: "b", revision: 2 };
        },
      },
    };
    v.composerSetup.effort = "high";
    saveChoice(v, { spawn: (fn) => (saved = fn({ notify() {} })) }, undefined, true);
    await saved;
    assert.equal(model, kind === "home" ? "b" : "a");
    assert.equal(v.profile.effort, kind === "home" ? "high" : "low");
    assert.equal(v.profile.revision, kind === "home" ? 2 : 1);
  }
});

test("a new chat inherits the bot before consulting the CLI default", () => {
  const v = {
    bot: { agent: "codex", model: "a", effort: "medium" },
    inputs: { chatModel: { value: () => "" } },
    modelLists: new Map([["codex", { rows: [
      { id: "a", label: "A", isDefault: true, defaultEffort: "max", efforts: ["medium", "max"] },
    ] }]]),
  };
  assert.equal(setupParts(v, "chatModel").level, "中");
  assert.equal(setupParts(v, "chatModel").name, "A");
  v.chatEffortChosen = true;
  v.chatEffort = "max";
  assert.equal(setupParts(v, "chatModel").level, "最大");
});

test("the home composer confirms provider changes and uses the returned bot defaults", async () => {
  const bot = { id: "B", name: "受付", revision: 3, agent: "codex", model: "", effort: "low" };
  const chat = { id: "C", kind: "home", agent: "codex", model: "reported-default" };
  const calls = [];
  let done, draft = "sonnet", editorModel = "";
  const cx = { spawn: (run) => (done = run(cx)), notify() {} };
  const setup = composerState(chat, bot);
  const v = {
    cid: "C", mode: "edit", bot, profile: { ...bot }, chat, composerSetup: setup,
    inputs: {
      composerModel: { value: () => draft, set_value: (value) => (draft = value) },
      model: { set_value: (value) => (editorModel = value) },
    },
    editorFocus: { focus() {} }, reload() {},
    rpc: { async call(op, p) {
      calls.push([op, p]);
      return { chat: "C", bot: "B", revision: 4, agent: p.agent, model: p.model,
        serviceTier: p.serviceTier, effort: p.effort,
        botLaunch: p.adoptModel
          ? { agent: p.agent, model: p.model, effort: p.effort, serviceTier: p.serviceTier }
          : { agent: bot.agent, model: bot.model, effort: bot.effort, serviceTier: null } };
    } },
  };
  setup.agent = "claude";
  saveChoice(v, cx, undefined, true);
  assert.equal(calls.length, 0);
  assert.equal(draft, "reported-default");
  v.confirm = null;
  assert.equal(setup.agent, "codex");

  setup.effort = "high";
  setup.serviceTier = "priority";
  saveChoice(v, cx);
  await done;
  assert.equal(calls[0][1].adoptModel, false);
  assert.equal(v.profile.model, "");
  assert.equal(v.profile.effort, "low");
  assert.equal(v.profile.service_tier, null);
  assert.equal(v.serviceTier, null);
  assert.equal(editorModel, "");
  assert.equal(setup.expected.botLaunch, undefined);

  v.chat = { ...chat, agent_effort: "high", service_tier: "priority" };
  v.composerSetup = composerState(v.chat, v.profile);
  assert.equal(v.composerSetup.serviceTier, "priority");
  chooseEffort(v, "composerModel", "codex", draft, "xhigh", cx);
  await done;
  assert.equal(calls[1][1].serviceTier, "priority");
  assert.equal(calls[1][1].adoptModel, false);

  draft = "sonnet";
  v.composerSetup.agent = "claude";
  v.composerSetup.serviceTier = null;
  saveChoice(v, cx, undefined, true);
  assert.equal(calls.length, 2);
  v.confirm.save(cx);
  await done;
  assert.equal(calls[2][1].agent, "claude");
  assert.equal(calls[2][1].adoptModel, true);
});
