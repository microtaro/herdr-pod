import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import {
  attachTemplate, enteredHome, importNameChanged, rememberSource, guardedTab,
  canCreate, createProfile, creationFields, cycleFace, discoverImports, openTemplates, paletteTemplate, profileOrigin, profileTabs,
  reorderProfileTabs, sameEditor, sourceName, spareName, templateIdentity, templateKey, templateMatches,
  unsentBotDraft, skillSelection, scanSkills, skillRows, skillFolder, skillSourcesForHost, toolStateMatches,
} from "../../mods/bots/profile.js";
import {
  changeControl, changeLaunch, finishName, flushPicture, loadPicture, queuePicture, memberChange,
} from "../../mods/bots/setting-changes.js";
import { templates } from "../../mods/bots/catalog.js";
import { firstMessage } from "../../mods/bots/first-message.js";
import { ChatDrafts, commentKey, draftKey } from "../../mods/bots/chat-draft.js";
import { importPlanAction } from "../../mods/bots/transcript-actions.js";
import { faces, GroupTranscripts } from "../../mods/bots/model.js";
import {
  chooseSetup, chooseChatDefault, followCreation, moveCreation, rememberCreation, permissionRows, permissionDefault, composerDefault, setupParts,
} from "../../mods/bots/launch-options.js";

function field(value = "") {
  return { value: () => value, set_value(v) { value = v; }, focus() { this.focused = true; } };
}
function editor() {
  const calls = [], tasks = [];
  const cx = { notify() {}, async sleep(ms) { assert.equal(ms, 500); }, spawn(fn) { tasks.push(fn(cx)); } };
  const rpc = { async call(op, p) {
    calls.push({ op, p });
    return { bot: p.bot, revision: p.revision + 1, ...p.updates };
  } };
  const v = {
    rpc, host: { key: "one" }, mode: "edit", editorPage: "", controlQueue: { pending: {} },
    data: { root: "/root", environmentId: "A", bots: [{ id: "a", name: "P" }] },
    inputs: { source: field(), name: field("P") }, profile: { id: "a", revision: 3, name: "P", face: "A1" },
    face: "A1", initialSchedule: {}, reload() {}, agent: "codex", agentOptions: [{ agent: "codex", installed: true }],
  };
  v.editorOrigin = { rpc, host: "one", destination: JSON.stringify(profileOrigin(v)) };
  return { cx, v, calls, async drain() { while (tasks.length) await tasks.shift(); } };
}

function creation(key, current = "claude", agents = ["claude", "codex"], root = "/" + key) {
  const { v } = editor();
  v.mode = "new";
  v.profile = null;
  v.host.key = key;
  v.data.environmentId = key;
  v.data.root = root;
  v.editorOrigin = { host: key, destination: JSON.stringify(profileOrigin(v)), rpc: v.rpc };
  v.inputs.model = field();
  v.permission = "standard";
  v.chooseDefault = true;
  refreshChoices(v, current, agents);
  return v;
}
function refreshChoices(v, current, agents = ["claude", "codex"]) {
  v.agentOptions = agents.map(agent => ({ agent, installed: true }));
  v.data.choices = { defaultAgent: current, agents: v.agentOptions };
  return followCreation(v, v.data.choices);
}
const creationSetup = v => [v.agent, v.inputs.model.value(), v.effort, v.permission, v.chatDefault];

test("an offer follows available agents on each host until Chat default is explicitly chosen", () => {
  const a = creation("A"), b = creation("B"), c = creation("C", "claude", ["claude"]);
  a.offerSetup = { agent: "codex", model: "proposal", effort: "high" };
  assert.equal(followCreation(a, a.data.choices), true);
  moveCreation(a, b);
  assert.deepEqual(creationSetup(b), ["codex", "proposal", "high", "standard", false]);
  moveCreation(b, c);
  assert.deepEqual(creationSetup(c), ["claude", "", "", "standard", true]);
  moveCreation(c, a);
  assert.equal(a.inputs.model.value(), "proposal");
  chooseSetup(a, "model", "codex", "manual", "low");
  moveCreation(a, b);
  assert.equal(b.inputs.model.value(), "proposal");
  chooseChatDefault(b);
  const returned = creation("A");
  moveCreation(b, returned);
  assert.deepEqual(creationSetup(returned), ["claude", "", "", "standard", true]);
  refreshChoices(returned, "codex");
  assert.deepEqual(creationSetup(returned), ["codex", "", "", "standard", true]);
});

test("only the last manual choice survives a round trip and never matches a different store", () => {
  const a = creation("A"), b = creation("B");
  chooseSetup(a, "model", "codex", "explicit", "low");
  a.permission = "ask";
  a.serviceTier = "fast";
  rememberCreation(a);
  moveCreation(a, b);
  assert.deepEqual(creationSetup(b), ["claude", "", "", "ask", false]);
  assert.equal(b.serviceTier, null);
  const other = creation("A", "claude", ["claude", "codex"], "/other");
  moveCreation(b, other);
  assert.equal(other.agent, "claude");
  assert.equal(other.inputs.model.value(), "");
  const back = creation("A");
  moveCreation(b, back);
  assert.deepEqual(creationSetup(back), ["codex", "explicit", "low", "ask", false]);
  assert.equal(back.serviceTier, "fast");
  chooseSetup(b, "model", "claude", "changed", "medium");
  const fresh = creation("A");
  moveCreation(b, fresh);
  assert.deepEqual(creationSetup(fresh), ["claude", "", "", "ask", false]);
  const last = creation("B");
  moveCreation(fresh, last);
  assert.equal(last.inputs.model.value(), "changed");
});

test("an offer, manual default agent and explicit Chat default have distinct refresh rules", () => {
  const v = creation("A");
  v.offerSetup = { agent: "claude", model: "", effort: "" };
  refreshChoices(v, "claude");
  assert.equal(v.chatDefault, false);
  chooseSetup(v, "model", "claude");
  assert.equal(v.chatDefault, true);
  refreshChoices(v, "codex");
  assert.equal(v.agent, "claude");
  assert.equal(v.chatDefault, false);
  chooseSetup(v, "model", "claude", "pinned", "high");
  refreshChoices(v, "codex", ["codex"]);
  assert.deepEqual(creationSetup(v), ["codex", "", "", "standard", true]);
  refreshChoices(v, "", []);
  assert.match(canCreate(v), /ありません/);
  refreshChoices(v, "codex");
  assert.deepEqual(creationSetup(v), ["claude", "pinned", "high", "standard", false]);
  chooseChatDefault(v);
  assert.equal(v.agent, "codex");
  refreshChoices(v, "claude");
  assert.equal(v.agent, "claude");
  assert.equal(v.chatDefault, true);
});

test("profile agent changes reject unsupported permissions even with confirmation skipped", () => {
  for (const [agent, permission, readOnly] of [
    ["codex", "accept-edits"], ["agy", "full-access"], ["agy", "auto"], ["agy", "ask"],
    ["agy", "read"], ["agy", "read", false], ["pi", "standard"], ["aug", "standard"],
  ]) {
    const { v, cx, calls } = editor();
    Object.assign(v.profile, { agent: "claude", model: "saved", effort: "low", permission });
    Object.assign(v, { agent, permission, effort: "high", skipAgentConfirm: () => true });
    v.agentOptions = [{ agent, installed: true, readOnly }];
    v.inputs.model = field("other");
    changeLaunch(v, cx);
    assert.match(v.error, /権限/);
    assert.deepEqual([v.agent, v.inputs.model.value(), v.effort, v.permission], ["claude", "saved", "low", permission]);
    assert.equal(calls.length, 0);
  }
});

test("profile switch rechecks host read support on confirmation and only sends launch fields", async () => {
  const { v, cx, calls, drain } = editor();
  Object.assign(v.profile, { agent: "codex", permission: "read" });
  Object.assign(v, { agent: "pi", permission: "read", effort: "", editorFocus: field() });
  v.inputs.model = field();
  v.agentOptions = [{ agent: "pi", installed: true, readOnly: true }];
  changeLaunch(v, cx);
  v.agentOptions[0].readOnly = false;
  v.confirm.save(cx);
  assert.equal(calls.length, 0);
  assert.equal(v.agent, "codex");
  v.agentOptions[0].readOnly = true;
  v.agent = "pi";
  changeLaunch(v, cx);
  v.confirm.save(cx);
  await drain();
  assert.deepEqual(calls.map(c => c.p.updates), [{ agent: "pi", launch: null }]);
  assert.equal(v.profile.permission, "read");
});

test("switching back to a supported agent restores the saved watch without losing local edits", async () => {
  for (const on of [true, false]) {
    const { v, cx, drain } = editor();
    v.profile.agent = "agy";
    v.schedule = { lookAround: { on: false } };
    v.initialSchedule.lookAround = { on: false, focus: "" };
    v.inputs.lookFocus = field(on ? "" : "local draft");
    const look = { policy: JSON.stringify({ on, focus: "saved", every: "mornings" }) };
    v.rpc.call = async () => ({ bot: "a", agent: "codex", revision: 4, look });
    changeControl(v, cx, { agent: "codex", launch: null });
    await drain();
    assert.equal(v.schedule.lookAround.on, on);
    assert.equal(v.initialSchedule.lookAround.every, "mornings");
    assert.equal(v.inputs.lookFocus.value(), on ? "saved" : "local draft");
    assert.deepEqual(v.profile.maintenance.look, look);
  }
});

test("elevated creation permissions stay with the selected host and store", () => {
  for (const permission of ["accept-edits", "auto", "full-access"]) {
    const a = creation("A");
    a.permission = permission;
    rememberCreation(a);
    for (const target of [creation("B"), creation("A", "claude", ["claude"], "/other")]) {
      moveCreation(a, target);
      assert.equal(target.permission, "standard");
    }
  }
});

test("permissions stay visible and incompatible choices require an explicit replacement", () => {
  const v = creation("A");
  v.permission = "accept-edits";
  rememberCreation(v);
  chooseSetup(v, "model", "codex");
  refreshChoices(v, "codex");
  assert.equal(v.permission, "accept-edits");
  assert.equal(permissionRows(v).some(([id]) => id === v.permission), false);
  assert.notEqual(setupParts(v, "model").agent, "");
  v.permission = "read";
  rememberCreation(v);
  const b = creation("B");
  moveCreation(v, b);
  assert.equal(b.permission, "read");
  assert.equal(b.chatDefault, false);
  chooseChatDefault(b);
  assert.deepEqual(creationSetup(b), ["claude", "", "", "standard", true]);
  assert.equal(setupParts(b, "model").agent, "");
});

test("explicitly picking the unchanged Chat default is an unsaved change, unlike automatic refresh", async () => {
  const { registerHooks } = await import("node:module");
  const editorFile = new URL("../../mods/bots/editor.js", import.meta.url);
  const hooks = registerHooks({ load(url, context, next) {
    const loaded = next(url, context);
    if (url !== editorFile.href) return loaded;
    const body = loaded.source.toString().replace(/^import \{[^}]*\} from "[^"]+";$/gm, "");
    return { ...loaded, format:"module", source:
      "const leaveProject=()=>false,leaveNotes=()=>false;\n" + body + "\nexport { signature };" };
  } });
  let editorModule;
  try { editorModule = await import(editorFile.href); } finally { hooks.deregister(); }
  const v = creation("A");
  for (const key of ["role","memory","project","folder","idle","lookFocus","tidyAt","newFact","oldReply","watches","does","reports"])
    v.inputs[key] = field();
  v.original = editorModule.signature(v);
  refreshChoices(v, "codex");
  let left = 0;
  editorModule.editorGuard(v, {}, () => left++);
  assert.equal(left, 1);
  chooseChatDefault(v);
  editorModule.editorGuard(v, {}, () => left++);
  assert.equal(left, 1);
  assert.match(v.confirm.message, /破棄/);
});

test("sidebar creation and reset keep the confirmed default only for the same environment and root", async () => {
  const { registerHooks } = await import("node:module");
  const main = new URL("../../mods/bots/main.js", import.meta.url);
  const hooks = registerHooks({ load(url, context, next) {
    const loaded = next(url, context);
    if (url !== main.href) return loaded;
    const body = loaded.source.toString().replace(/^import \{[^}]*\} from "[^"]+";$/gm, "");
    return { ...loaded, format:"module", source:
      'class View {}\nconst faces=["A1"],colors=["blue"],nonce=()=>"",checking=()=>false;\n' +
      'const startEditor=v=>{v.defaultAgent=v.data.choices?.defaultAgent || v.agent;};\n' +
      body + "\nexport { Panel };" };
  } });
  let Panel;
  try { ({ Panel } = await import(main.href)); } finally { hooks.deregister(); }
  const cache = new GroupTranscripts();
  const v = creation("A");
  const initial = v.data;
  let loads = 0;
  Object.assign(v, { edit: Panel.prototype.edit, settingsScroll:{scroll_to_item(){}},
    inputs:new Proxy({}, {get:(fields, key) => fields[key] ??= field()}),
    editorFocus:field(), fleet:{panels:[v]}, reload(){ loads++; } });
  const home = { environmentId:"A", root:"/A", bots:[{id:"p"}], revision:"r2" };
  v.data = cache.merge(initial, home);
  Panel.prototype.createFrom.call(v, "new", {});
  assert.equal(v.agent,"claude");
  assert.equal(loads,0);
  chooseSetup(v,"model","codex","chosen","high");
  chooseChatDefault(v);
  assert.deepEqual(creationSetup(v),["claude","","","standard",true]);
  for (const changed of [{root:"/B"},{environmentId:"B"}]) {
    v.data = cache.merge(initial, {...home,...changed});
    assert.equal(v.data.choices,undefined);
    v.agentOptions = initial.choices.agents;
    Panel.prototype.createFrom.call(v, "new", {});
    assert.equal(v.agentOptions,undefined);
    assert.ok(canCreate(v));
  }
  assert.equal(loads,2);
});

test("an open narrow picker drops the old effort slider and fetches the new default agent's models", async () => {
  const { registerHooks } = await import("node:module");
  const picker = new URL("../../mods/bots/model-picker.js", import.meta.url);
  const hooks = registerHooks({ load(url, context, next) {
    const loaded = next(url, context);
    if (url !== picker.href) return loaded;
    const body = loaded.source.toString().replace(/^import \{[^}]*\} from "([^"]+)";$/gm,
      (line,name) => name === "./launch-options.js" ? line : "");
    const fake = "const SliderState={new:()=>({on(key,fn){this[key+'Fn']=fn;},set_value(){},release(){this.retired=true;}})};\n";
    return { ...loaded, format:"module", source:fake + body };
  } });
  let openModels;
  try { ({ openModels } = await import(picker.href)); } finally { hooks.deregister(); }
  const v = creation("A","codex",["codex"]);
  const model = { id:"def", isDefault:true, efforts:["medium","high"], defaultEffort:"medium" };
  const agents = [], jobs = [];
  const cx = { notify(){}, spawn(f){ jobs.push(f(cx)); } };
  Object.assign(v.inputs,{modelSearch:field(),roomModelSearch:field(),customId:field()});
  v.width = 400;
  v.modelScroll = {scroll_to_item(){}};
  v.rpc.call = async (op, params) => {
    assert.equal(op,"models.list");
    agents.push(params.agent);
    return {models:[model]};
  };
  openModels(v,"model",cx);
  await jobs.shift();
  const old = v.effortBar.state;
  const agentsNow = [{agent:"claude",installed:true},{agent:"codex",installed:true}];
  v.agentOptions = agentsNow;
  v.data.choices = {defaultAgent:"claude",agents:agentsNow};
  followCreation(v,v.data.choices,cx);
  assert.equal(old.retired,true);
  old.releaseFn(1,cx);
  assert.equal(v.agent,"claude");
  assert.equal(v.hostPick,undefined);
  await jobs.shift();
  assert.deepEqual(agents,["codex","claude"]);
  assert.notEqual(v.effortBar.state,old);
  old.releaseFn(1,cx);
  assert.equal(v.hostPick,undefined);
  v.effortBar.state.releaseFn(1,cx);
  assert.equal(v.hostPick.agent,"claude");
  assert.equal(v.hostPick.effort,"high");
});

test("profile name suggestions respect case, numeric suffix and a UTF-16 boundary", () => {
  assert.equal(spareName("Team", [{ name: " TEAM " }, { name: "Team 2" }]), "Team 3");
  const name = "あ".repeat(61) + "😀";
  assert.equal(spareName(name, [{ name }]), "あ".repeat(61) + " 2");
  assert.equal(sourceName("C:\\A\\demo-bot_export\\"), "Demo bot");
});

test("profile templates match translated and original terms and one schedule at a time", () => {
  assert.equal(templates.length, 24);
  const match = templateMatches("レビュー GITHUB risky pr-review-checklist", "コーディング");
  assert.equal(match[0].entry.id, "pr-review");
  assert.equal(match[0].showApps, true);
  assert.equal(templateMatches("Weekdays 9 午後", "").some(({entry}) => entry.id === "email-digest"), false);
  assert.equal(templateMatches("Weekdays 9 午前", "").some(({entry}) => entry.id === "email-digest"), true);
  assert.equal(templateMatches("github", "").filter((x) => x.header).length,
    new Set(templateMatches("github", "").map((x) => x.entry.category)).size);
  for (const e of templates) {
    assert.ok(e.name && e.line && e.english.name && e.english.line && e.firstChat && e.example1 && e.example2);
    assert.ok(e.english.does && e.english.watches && e.english.reports);
  }
});

test("profile template details, search and original seeds survive the keyboard paths", () => {
  const input = field("review"), focus = { focus() {}, is_focused: () => true };
  const v = { mode: "templates", width: 800, browsing: "pr-review", templateTyping: true, inputs: { template: input },
    editorFocus: focus, templateScroll: { scroll_to_item(i) { assert.ok(i >= 0); } } };
  assert.equal(templateKey(v, "enter", false), true);
  assert.equal(v.templateDetail, true);
  assert.equal(templateKey(v, "down", false), false);
  assert.equal(templateKey(v, "escape", false), true);
  assert.equal(v.templateDetail, false);
  assert.equal(input.value(), "review");
  assert.equal(templateKey(v, "escape", false), true);
  assert.equal(input.value(), "");
  assert.equal(templateKey(v, "up", false), true);
  assert.equal(v.browsing, templates[0].id);
  const e = templates[0];
  v.template = e.id;
  v.keptSkills = [];
  const original = creationFields(v, { role: templateIdentity(e), permission: "ask", model: "m", effort: "high" });
  assert.equal(original.seed.watches, e.english.watches);
  assert.equal(original.permissionMode, "ask");
  assert.deepEqual(original.launch, { model: "m", options: { effort: "high" } });
  assert.deepEqual(original.fromTemplate.skills, []);
  assert.deepEqual(creationFields(v, { role: "custom" }).seed, { purpose: "custom", templateId: e.id });
  assert.deepEqual(creationFields(v, { role: "" }).seed, { purpose: e.english.line, templateId: e.id });
  v.portrait = "file";
  const custom = creationFields(v, { role: "", color: "red", outfit: "tie" });
  assert.ok(!("color" in custom) && !("outfit" in custom));
});

test("profile creation stops for missing agent, changed host and incomplete image", () => {
  const {v} = editor();
  assert.equal(canCreate(v), "");
  v.agentOptions = [];
  assert.match(canCreate(v), /Agent/);
  v.pictureLoading = {};
  assert.match(canCreate(v), /画像/);
  v.data.root = "/other";
  assert.equal(sameEditor(v), false);
  v.data.root = "/root";
  v.host.environmentId = "old";
  assert.equal(profileOrigin(v), null);
  assert.equal(sameEditor(v), false);
});

test("profile interrupted creation looks up one write and never resends", async () => {
  const calls = [];
  const rpc = { async call(op, p) {
    calls.push({op, p});
    if (op === "bot.save") throw Object.assign(Error("lost"), { code: "remote_runtime_unavailable" });
    if (calls.length === 2) return { writeStatus: "pending" };
    return { writeStatus: "accepted", result: { bot: "a", chat: "b" } };
  } };
  const args = { expectedRoot: "/data", expectedEnvironment: "A", name: "test" };
  const result = await createProfile(rpc, args, { sleep(ms) { assert.equal(ms, 250); } });
  assert.equal(result.chat, "b");
  assert.deepEqual(calls.map(({op}) => op), ["bot.save","clientWrite.answer","clientWrite.answer"]);
  for (const {p} of calls) {
    assert.equal(p.clientWriteId, calls[0].p.clientWriteId);
    assert.equal(p.clientDeviceId, calls[0].p.clientDeviceId);
    assert.equal(p.expectedRoot, args.expectedRoot);
    assert.equal(p.expectedEnvironment, "A");
  }
  let attempts = 0;
  await assert.rejects(createProfile({ async call() { attempts++; throw Error("bot_name_taken"); } }, args, {}));
  assert.equal(attempts, 1);
});

test("profile pending rename and picture writes preserve revisions and restore failed controls", async () => {
  const {v,cx,calls,drain} = editor();
  v.renamingProfile = v.profile;
  v.inputs.name.set_value("cancel");
  finishName(v, cx, true);
  assert.equal(v.inputs.name.value(), "P");
  v.renamingProfile = v.profile;
  v.inputs.name.set_value("  accepted  ");
  finishName(v, cx);
  await drain();
  assert.equal(v.profile.name, "accepted");
  assert.equal(cycleFace(v, -1), faces.at(-1));
  v.face = "B1";
  queuePicture(v, cx);
  v.face = "D1";
  queuePicture(v, cx);
  await drain();
  assert.equal(v.profile.face, "D1");
  assert.deepEqual(calls.map(({p}) => [p.bot, p.revision, p.expectedRoot]), [["a",3,"/root"],["a",4,"/root"]]);
  v.rpc.call = async () => { throw Error("conflict"); };
  v.face = "G1";
  queuePicture(v, cx);
  assert.equal(flushPicture(v, cx), true);
  await drain();
  assert.equal(v.face, "D1");
  assert.match(v.error, /conflict/);
  v.data.environmentId = "other";
  changeControl(v, cx, { name: "wrong host" });
  assert.equal(v.profile.name, "accepted");
  assert.match(v.error, /接続/);
});

test("profile obsolete image and discovery responses cannot replace a new choice", async () => {
  const {v,cx,drain} = editor();
  v.mode = "new";
  v.editorPage = "import";
  v.inputs.name.set_value("");
  let resolve;
  v.rpc.call = () => new Promise((done) => { resolve = done; });
  discoverImports(v, cx);
  v.rpc.call = async () => ({ sources: [{ path:"/b", name:"B", app:"Hermes", imported:[] }] });
  discoverImports(v, cx);
  resolve({ sources: [{path:"/a", name:"A"}] });
  await drain();
  assert.equal(v.inputs.name.value(), "B");
  v.rpc.call = async (op,p) => ({ portrait:p.path });
  loadPicture(v, cx, () => new Promise((done) => { resolve = done; }), "/app", (p) => p);
  loadPicture(v, cx, () => ["current"], "/app", (p) => p);
  resolve(["stale"]);
  await drain();
  assert.equal(v.portrait, "current");
});

test("profile deletion guards the exact host and import omissions exclude read-only items", () => {
  const {v} = editor();
  const storage = new Map();
  v.drafts = new ChatDrafts({ getItem:k => storage.get(k), setItem:(k,s) => storage.set(k,s) });
  const chat = { id: "home", bot: "a", kind: "home" };
  v.drafts.open(draftKey(v.host, v.data, chat));
  v.drafts.edit("unfinished");
  assert.equal(unsentBotDraft(v, "a", [chat]), true);
  v.host = { key: "other" };
  assert.equal(unsentBotDraft(v, "a", [chat]), false);
  const m = { chat: "home", id: 7, card: { botImportPlan: { items: [
    { group:"comes", what:"A" }, { group:"stays", what:"B" }, {group:"changed",what:"C"},
  ] } } };
  v.data.messages = [m];
  v.cid = "home";
  const calls = [];
  v.request = (_,op,p) => calls.push({op,p});
  const action = importPlanAction(v, m);
  action.skip[0] = true;
  action.send({});
  assert.deepEqual(calls[0].p.selected, [2]);
  assert.match(calls[0].p.body, /\nA$/);
  action.skip[2] = true;
  action.send({});
  assert.equal(calls.length,1);
});

test("profile tabs retain hidden positions and prioritize the selection in a narrow pane", () => {
  const wide = profileTabs(null, "home", 700, true);
  assert.deepEqual(wide.visible, ["home","connectors","chats","people","files"]);
  const middle = profileTabs(wide.order, "files", 216, true);
  assert.deepEqual(middle.visible, ["home", "connectors", "files"]);
  assert.equal(middle.labels.has("files"), true);
  assert.deepEqual(middle.more, ["chats", "people"]);
  const narrow = profileTabs(wide.order,"files",125,true);
  assert.equal(narrow.labels.has("files"), false);
  assert.deepEqual(narrow.visible,["home","files"]);
  assert.deepEqual(reorderProfileTabs(narrow,"files","home"),["files","connectors","chats","people","home"]);
  assert.equal(reorderProfileTabs(narrow,"home","people"),narrow.order);
  assert.equal(profileTabs(wide.order, "home", 600, false).visible.includes("people"), false);
});

test("profile palette names open the requested template and focus its search", async () => {
  const manifest = JSON.parse(readFileSync(new URL("../../mods/bots/mod.json", import.meta.url), "utf8"));
  const names = manifest.palette.filter((row) => row.command.startsWith("bots.template-"));
  assert.deepEqual(names.map((x) => paletteTemplate(x.command.slice(5))), templates.map((x) => x.id));
  assert.equal(paletteTemplate("something-else"), undefined);
  const tasks = [], seen = [];
  const cx = { notify() {}, async sleep() {}, spawn(work) { tasks.push(work(cx)); } };
  const v = { inputs: { template: field() }, templateScroll: { scroll_to_item(i) { seen.push(i); } } };
  const id = templates.at(-1).id;
  openTemplates(v, cx, id);
  await Promise.all(tasks);
  assert.equal(v.browsing, id);
  assert.equal(v.inputs.template.focused, true);
  assert.deepEqual(seen, [templateMatches("", "").at(-1).index]);
});

test("profile every right tab waits for edit confirmation and rejects stale hosts", () => {
  const { v, cx } = editor();
  const moved = [];
  Object.assign(v, { bot:v.profile, loadEditor(_, to) { moved.push(to); }, soulConflict:{ hash:"old" } });
  let accept;
  const guard = (_, c, next) => { accept = () => next(c); };
  const choose = (key) => guardedTab(v, cx, key, guard, () => moved.push("connectors"), () => moved.push("files"));
  for (const key of ["connectors","people","home","files","chats"]) {
    choose(key);
    assert.equal(v.mode, "edit");
    assert.deepEqual(moved, []);
    assert.equal(v.soulConflict.hash, "old");
  }
  choose("people");
  v.data.root = "/other";
  accept();
  assert.deepEqual(moved, []);
  for (const key of ["people","connectors","files"]) {
    choose(key);
    accept();
  }
  assert.deepEqual(moved, ["people","connectors","files"]);
});

test("profile restored Home reopens once with the destination and separates refusal from failure", async () => {
  const { v, cx, calls, drain } = editor();
  const setup = { chat:"h", role:"setup", delivery:"failed", purpose:"greeting", id:1 };
  Object.assign(v, { mode:"home", active:true, fleet:{}, bot:v.profile, cid:"h", chat:{kind:"home",id:"h",bot:"a"} });
  v.data.messages = [setup];
  enteredHome(v,cx);
  enteredHome(v,cx);
  await drain();
  assert.equal(calls.length,1);
  assert.equal(calls[0].op,"bots.chat.open");
  assert.deepEqual(calls[0].p, { botId:"a", expectedChat:"h", expectedRoot:"/root", expectedEnvironment:"A" });
  const later = { chat:"h",role:"owner",delivery:"failed",id:2 };
  assert.equal(firstMessage([setup,later]).setup, undefined);
  assert.equal(firstMessage([setup,{...later,dispatchFailure:"refused"}]).setup.failed,true);
  assert.equal(firstMessage([setup,{...later,dispatchFailure:"unconfirmed"}]).setup,undefined);
  v.homeVisit = null;
  v.bot.paused = true;
  enteredHome(v,cx);
  await drain();
  assert.equal(calls.length,1);
});

test("profile offer uses bundled template components and keeps proposal edits", () => {
  const { v } = editor();
  v.fromOffer = { botId:"source", offerId:"offer" };
  v.offerSeed = { templateId:"pr-review", purpose:"original" };
  Object.assign(v.inputs, { watches:field("watch"), does:field(""), reports:field("report") });
  attachTemplate(v,v.offerSeed.templateId);
  assert.ok(v.keptSkills.length);
  v.keptSkills = [];
  const data = creationFields(v, { role:"edited",fromOffer:v.fromOffer });
  assert.deepEqual(data.seed, {purpose:"edited",watches:"watch",reports:"report",templateId:"pr-review"});
  assert.deepEqual(data.fromTemplate,{id:"pr-review",skills:[]});
  assert.equal(data.fromOffer.offerId,"offer");
});

test("profile returning to an empty import name restores Update without reviving Tab suggestions", () => {
  const { v } = editor();
  rememberSource(v,{name:"old",path:"/source",imported:[{bot:"a"}]});
  assert.equal(v.inputs.name.value(),"");
  assert.equal(v.importAgain,true);
  v.profileNameFocus = true;
  importNameChanged(v,"other");
  assert.equal(v.importAgain,false);
  importNameChanged(v,"");
  assert.equal(v.importAgain,true);
  assert.equal(v.typedImportName,true);
  v.importChoice = null;
  importNameChanged(v,"");
  assert.equal(v.importAgain,false);
  assert.equal(v.typedImportName,true);
});

test("profile deletion considers only comments belonging to this bot on this destination", () => {
  const { v } = editor();
  const item={ bot:"a", id:4 };
  const saved=commentKey(v.host,v.data,item);
  v.drafts = { storage:{ getItem(key) { return key===saved ? "draft" : null; } } };
  assert.ok(unsentBotDraft(v,"a",[],[item]));
  assert.equal(unsentBotDraft(v,"b",[],[item]),false);
  v.data.root="/elsewhere";
  assert.equal(unsentBotDraft(v,"a",[],[item]),false);
});

test("profile deletion blocks unsaved comment text and attachments after a storage error", () => {
  const { v } = editor();
  const item = { bot:"a", id:4 };
  const key = commentKey(v.host,v.data,item);
  const storage = { getItem() { return null; }, setItem() { throw Error("full"); } };
  const warnings = [];
  v.drafts = new ChatDrafts(storage);
  v.comments = new ChatDrafts(storage, (msg) => warnings.push(msg));
  v.comments.open(key);
  assert.equal(unsentBotDraft(v,"a",[],[item]),false);
  v.comments.edit("not saved");
  assert.ok(unsentBotDraft(v,"a",[],[item]));
  v.comments.edit("");
  v.comments.addFiles(key, ["/doc"]);
  assert.equal(warnings.length,2);
  assert.ok(unsentBotDraft(v,"a",[],[item]));
  assert.equal(unsentBotDraft(v,"a",[],[{...item,id:5}]),false);
  assert.equal(unsentBotDraft(v,"b",[],[item]),false);
  v.host.key = "elsewhere";
  assert.equal(unsentBotDraft(v,"a",[],[item]),false);
});

test("profile skill aliases represent one removable selection even on another machine", () => {
  const row = { repoId:"P", repoIds:["/p","P"], status:"local" };
  for (const machine of [true,false]) {
    for (const chosen of [["P","other"],["/p","other"],["P","/p","other"]])
      assert.deepEqual(skillSelection(row, chosen, machine), {active:true,next:["other"]});
  }
  assert.deepEqual(skillSelection(row, [], true).next, ["P"]);
  for (const status of ["ssh","remote","missing","wsl","unread",undefined])
    assert.equal(skillSelection({...row,status}, [], true).next, null);
  const projects=[{root:"/p",id:"P",members:[{path:"/p/sub",id:"child"}]}];
  assert.deepEqual(skillSourcesForHost(projects,[{folder:"/p"},{folder:"/q"}]),["P","child","/q"]);
  assert.deepEqual(skillSourcesForHost([{...projects[0],id:"new"}],[]),["new","child"]);
  assert.deepEqual(skillSourcesForHost(projects,[],["/p","P","missing"]),["P","child","/p","missing"]);
  assert.deepEqual(skillSelection(row, [], false), {active:false,next:["P"]});
  assert.equal(skillSelection(row, Array(20).fill("other"), false).next, null);
});

test("profile Home asks the owner host once even if tools fill the first page", async () => {
  for (const count of [39,40]) {
    const { v, cx, calls, drain } = editor();
    Object.assign(v, { mode:"home", active:true, fleet:{}, bot:v.profile, cid:"h", chat:{kind:"home",id:"h",bot:"a"} });
    v.data.messages = [{chat:"h",role:"setup",purpose:"greeting",delivery:"sent"},
      ...Array.from({length: count}, () => ({chat:"h",role:"tool",delivery:"saved"}))].slice(-40);
    v.bot.shareViewer = true;
    enteredHome(v,cx);
    assert.equal(calls.length,0);
    v.bot.shareViewer = false;
    enteredHome(v,cx);
    enteredHome(v,cx);
    await drain();
    assert.deepEqual(calls,[{op:"bots.chat.open",p:{botId:"a",expectedChat:"h",expectedRoot:"/root",expectedEnvironment:"A"}}]);
  }
});

test("deletion still sees unsaved work after navigating away and ignores cleared or foreign drafts",()=>{
  const {v}=editor();
  const item={id:5,bot:"a"},chat={id:"home",bot:"a"};
  const key=commentKey(v.host,v.data,item);
  const storage={getItem:()=>null,setItem:()=>{throw Error("full");}};
  v.comments=new ChatDrafts(storage,()=>{});
  v.drafts=new ChatDrafts(storage,()=>{},()=>{});
  v.comments.open(key);
  v.comments.addFiles(key,["/doc"]);
  v.comments.open("another");
  assert.ok(unsentBotDraft(v,"a",[],[item]));
  assert.ok(!unsentBotDraft(v,"b",[],[item]));
  v.comments.open(key);
  v.comments.removeFile(key,"/doc");
  v.comments.open("another");
  assert.ok(!unsentBotDraft(v,"a",[],[item]));
  const topic=draftKey(v.host,v.data,chat);
  for(const change of [{reply:{name:"X",text:"q"}},{body:"text"},{files:["x.png"]}]) {
    v.drafts.open(topic);
    v.drafts.update(change);
    v.drafts.open("other");
    assert.ok(unsentBotDraft(v,"a",[chat]));
    assert.ok(!unsentBotDraft(v,"b",[chat]));
    for (const [o,k] of [[v.host,"key"],[v.data,"environmentId"],[v.data,"root"]]) {
      const value=o[k]; o[k]="another";
      assert.ok(!unsentBotDraft(v,"a",[chat]));
      o[k]=value;
    }
    v.drafts.open(topic);
    v.drafts.update({reply:undefined,body:"",files:[]});
    v.drafts.open("other");
    assert.ok(!unsentBotDraft(v,"a",[chat]));
  }
});

test("restoring people includes connected GitHub users and survives a concurrent rejection", async () => {
  const {v,cx,drain,calls}=editor();
  const rows=Array.from({length:199},(_,i)=>({source:"s",workspaceId:"w",id:String(i)}));
  const route={members:[{userId:"one"}]};
  v.profile.members=rows;
  v.profile.requesterRoutes=[route];
  let changed=false;
  v.rpc.call=async (method,p)=>{
    calls.push(p);
    if (changed) throw Error("200人までです");
    return {bot:p.bot,revision:p.revision+1,members:p.updates.addMembers || []};
  };
  memberChange(v,cx,{removeMembers:rows});
  await drain();
  assert.deepEqual(v.undoMembers,rows);
  route.members.push({userId:"two"});
  memberChange(v,cx,{addMembers:v.undoMembers});
  await drain();
  assert.equal(calls.length,1);
  assert.match(v.error,/200人/);
  assert.deepEqual(v.profile.members,[]);
  assert.deepEqual(v.undoMembers,rows);
  route.members.pop();
  changed=true;
  memberChange(v,cx,{addMembers:v.undoMembers});
  await drain();
  assert.equal(calls.length,2);
  assert.deepEqual(v.profile.members,[]);
  assert.deepEqual(v.retryMembers.addMembers,rows);
  changed=false;
  memberChange(v,cx,v.retryMembers);
  await drain();
  assert.equal(calls.length,3);
  assert.deepEqual(v.profile.members,rows);
  assert.equal(v.undoMembers,null);
});

import { connectionName, connectionConfig } from "../../mods/bots/tool-input.js";

test("personal and linked skills load independently and ignore late responses", async () => {
  const { v, cx, drain } = editor();
  v.editorPage = "skills";
  const pages = [];
  v.rpc.call = async (_, p) => {
    if (p.ownOnly) throw Error("missing");
    pages.push(p.repoIds.length);
    return { projects: p.repoIds.map((repoId) => ({ repoId, folder: repoId.toLowerCase() })) };
  };
  scanSkills(v, cx, [...Array.from({length: 100}, (_, i) => "P" + i), "p0"]);
  await drain();
  assert.deepEqual(pages, [100,1]);
  assert.equal(v.skillScan.own, null);
  assert.equal(v.skillScan.projects.length, 100);
  assert.deepEqual(v.skillScan.projects[0].repoIds, ["P0","p0"]);
  scanSkills(v, cx, ["x"]);
  v.data.environmentId = "elsewhere";
  await drain();
  assert.equal(v.skillScan.projects, undefined);
  assert.equal(v.skillScan.own, undefined);
});

test("skill search includes load state and exposes only folder text", () => {
  const source = { skills: Array.from({length:9},(_,i) => ({ name:"p"+i })) };
  assert.equal(skillRows(source, "p8").shown.length, 5);
  assert.equal(skillRows(source, "", true).shown.length, 9);
  source.agentOnly = [{ name:"extra", description:"OTHER", loadedBy:["claude"] }];
  for (const q of ["extra","other","Claude のみ"]) {
    const r = skillRows(source, q);
    assert.equal(r.search, true);
    assert.equal(r.toggle, false);
    assert.equal(r.shown.length, 1);
  }
  const folder = { skillsDir:"C:/home/a #1" };
  assert.equal(skillFolder(folder), "C:/home/a #1");
  assert.equal(skillFolder({...folder,status:"remote"}), undefined);
  assert.equal(skillFolder({...folder,skillsDirMissing:true}), undefined);
});

test("connection editor preserves masked fields and rejects ambiguous replacements", () => {
  assert.equal(connectionName({reservedNames:["taken","taken-2"],inherited:[]}, "taken"),"taken-3");
  assert.equal(connectionName({reservedNames:[],hostServers:[{name:"shared"}]}, "shared"),undefined);
  assert.equal(connectionName({ own:[{name:"a"}], inherited:[{name:"a-2"}] }, "a"), "a-3");
  assert.equal(connectionName({ own:[{name:"a"}] }, "a", "a"), undefined);
  const h = (key, value = "") => ({key:field(key),value:field(value),configured:true});
  const d = { name:field("demo"), http:true, command:field("run"), url:field("https://example.invalid/x"), headers:[h("X-Test")] };
  assert.deepEqual(connectionConfig(d).headers,[{key:"X-Test",keep:true}]);
  assert.throws(() => connectionConfig({...d,needsHeaders:true}));
  assert.throws(() => connectionConfig({...d,headers:[h("X-A"),h("x-a")]}));
  assert.throws(() => connectionConfig({...d,headers:[h("X-A","v\r\nnew: h")]}));
  d.http = false;
  d.env = [h("Test"),h("test")];
  d.args = [field(""),field("an argument")];
  assert.throws(() => connectionConfig({...d,platform:"win32"}));
  assert.deepEqual(connectionConfig(d).args,["","an argument"]);
});


test("tools follow the current revision, project and agent",()=>{
  const profile={id:"id",project:"a",agent:"codex",revision:2};
  const state={...profile,bot:"id",hostServers:[{name:"x"}],inherited:[{name:"x",shared:true}]};
  assert.ok(toolStateMatches(profile,state));
  for (const changes of [{project:"b"},{agent:"claude"},{revision:3},{id:"b"}])
    assert.equal(toolStateMatches({...profile,...changes},state),false);
  assert.equal(connectionName(state,"x"),undefined);
});

test("the default badge follows only the settings of this host and Agent", () => {
  const v = { agent: "claude", data: {} };
  assert.equal(permissionDefault(v), "standard");
  v.data.permissionDefaults = { nativeChatPermissionMode: "ask" };
  assert.equal(permissionDefault(v), "ask");
  v.data.permissionDefaults = { agentPermissionDefault: "ask", agentPermissionOverrides: { codex: "own" } };
  assert.equal(permissionDefault(v), "ask");
  assert.equal(permissionDefault(v, "codex"), "standard");
  assert.equal(permissionDefault(v, "agy"), "standard");
  const bot = {permission:"standard"};
  const home = {kind:"home",agent:"claude",permission_follow:"ask",permission_choice:"ask"};
  assert.deepEqual(composerDefault(v,home,bot), {mode:"ask",restore:false});
  assert.deepEqual(composerDefault(v,{...home,kind:"group",permission_follow:"picked"},bot), {mode:"ask",restore:true});
  assert.deepEqual(composerDefault(v,{...home,kind:"chat"},bot), {mode:"standard",restore:true});
  assert.deepEqual(composerDefault(v,home,{permission:"read"}), {mode:"read",restore:true});
});
