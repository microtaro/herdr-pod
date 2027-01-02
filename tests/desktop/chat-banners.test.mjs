import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

// Render the actual conversation, tabs, buttons and owner checks. Record the
// widget hierarchy and callbacks without starting a desktop or a transport.
async function loadConversation() {
  const entry = new URL("../../mods/bots/conversation.js", import.meta.url);
  const keep = new Set(["herdr", "gpui-kit", "gpui-base", "./chat-list.js", "./profile.js",
    "./restart.js", "./progress-rows.js", "./asked-questions.js", "./first-message.js", "./model.js", "./chat-appearance.js", "./ui.js"]);
  const native = `
    export const notices = [], notify = n => notices.push(n), theme = () => ({}), props = () => null;
    export const spaces = () => [], run = null, pickFiles = null, openOverlay = null;
    export const TextView = null, Input = null, Textarea = null;
    export function div() {
      return new Proxy({ nodes:[], key:null, click:undefined,
        id(key) { this.key = key; return this; },
        child(node) { this.nodes.push(node); return this; },
        children(nodes) { this.nodes.push(...nodes); return this; },
        when(condition, apply) { return condition ? apply(this) : this; },
        on_click(fn) { this.click = cx => fn({}, cx); return this; },
      }, { get: (target, name, self) => name in target ? target[name] : () => self });
    }
    export { div as image, div as svg, div as h_flex, div as v_flex };
    export const Popup = {new: (_, trigger) => trigger};
  `;
  const url = "data:text/javascript," + encodeURIComponent(native);
  const hooks = registerHooks({
    resolve(name, context, next) {
      if (["gpui-kit", "gpui-base", "herdr"].includes(name)) return {shortCircuit:true, url};
      return next(name, context);
    },
    load(file, context, next) {
      const loaded = next(file, context);
      if (file !== entry.href) return loaded;
      const source = loaded.source.toString().replace(/^import \{[^}]*\} from "([^"]+)";$/gm,
        (line, name) => keep.has(name) ? line : "");
      return { ...loaded, source: source + `
        const appearance = () => ({size:13}), appearanceMenu = div, tabStyles = () => ({}),
          tabActions = (_, tab) => tab, queueFor = () => null, hostName = h => h.name,
          earlierRow = () => {}, assistantActionRows = () => new Map(), readerOverlay = (_, rows) => rows,
          workerDock = () => {}, queueView = () => {}, threadTabs = () => {}, groupOrigin = () => null,
          roomTimeline = rows => rows;
      ` };
    },
  });
  try {
    const { conversation } = await import(entry.href);
    const { notices } = await import(url);
    return { conversation, notices };
  } finally { hooks.deregister(); }
}

const { conversation, notices } = await loadConversation();
function flatten(node) {
  return typeof node === "string" ? [node] : [node, ...node.nodes.flatMap(flatten)];
}
const find = (node, key) => flatten(node).find(n => n.key === key);

function view() {
  const chat = { id:"h", bot:"b", kind:"home", created:1 };
  const bot = { id:"b", name:"Rin", emoji:"🌱", paused:true, revision:3 };
  const calls = [], jobs = [];
  const cx = { notify(){}, spawn(fn){ jobs.push(() => fn(cx)); } };
  const v = {
    chat, bot, active:true, cid:chat.id, middle:600, host:{key:"ubuntu", name:"Ubuntu", machine:"u"},
    data:{ chats:[chat], bots:[bot], environmentId:"e", root:"/pod" },
    fleet:{panels:[]}, tabs:[], mode:"home", panel:1, sideTab:"chats", item:"job",
    rpc:{ async call(...args){ calls.push(args); return {bot:"b", revision:4}; } },
    switchChat(_, next){ next(); }, rememberItem(item){ this.remembered = item; },
    reloads:0, reload(){ this.reloads++; },
  };
  return { v, cx, jobs, calls, render:() => conversation(v) };
}

test("the pause status follows the tab strip, above Home and loading or closed history", () => {
  const { v, cx, render } = view();
  const root = render();
  assert.equal(root.nodes.length, 3);
  assert.ok(find(root.nodes[0], "bot-chat-tabs"));
  assert.equal(root.nodes[1].key, "bot-paused-banner");
  assert.ok(find(root.nodes[1], "resume-home").click);
  const home = find(root.nodes[2], "home-banner");
  assert.ok(flatten(home).includes("Rin") && flatten(home).includes("🌱"));
  assert.ok(flatten(root.nodes[2]).includes("会話の履歴を読み込んでいます…"));
  home.click(cx);
  assert.deepEqual([v.sideTab, v.panel, v.item, v.remembered], ["home", 2, null, null]);
  v.middle = 264;
  assert.equal(find(render(), "home-banner"), undefined);
  assert.ok(find(render(), "resume-home").click);
  v.middle = 265;
  assert.ok(find(render(), "home-banner"));
  v.chat.kind = "chat";
  v.data.messages = [];
  assert.equal(find(render(), "home-banner"), undefined);
  assert.equal(find(render(), "composer"), undefined);
  assert.equal(flatten(render()).filter(n => n.key === "resume-home").length, 1);
  v.chat.closed = true;
  const history = render();
  assert.ok(flatten(history).includes("閉じた会話です。"));
  assert.equal(find(history, "close"), undefined);
  assert.ok(find(history, "resume-home").click);
  v.bot.paused = false;
  assert.equal(find(render(), "bot-paused-banner"), undefined);
  assert.ok(find(render(), "close").click);
});

test("a choice answers an open question with an ordinary message", async () => {
  const { askedDock } = await import("../../mods/bots/asked-questions.js");
  const { v, cx, calls, render } = view();
  const sent = [];
  let draft = "";
  Object.assign(v, { busy:false, canUseComposer:() => true, drafts:{edit(text){ draft = text; }},
    inputs:{message:{value:() => draft, set_value(text){ draft = text; }}},
    send(){ sent.push(draft); draft = ""; }, request(_, op, p){ calls.push([op, p]); } });
  const ask = (id, ...list) => ({id, chat:"h", message:7, questions:JSON.stringify(list)});
  const color = {question:"好きな色は？\n一つだけ", options:[{label:"赤"},{label:"青"}]};
  v.data.messages = [];
  v.data.askedQuestions = [ask("a", color), {...ask("other", color), chat:"elsewhere"}];
  assert.equal(find(render(), "asked-other-0-0"), undefined);
  find(render(), "asked-a-0-1").click(cx);
  assert.deepEqual(sent, ["> 好きな色は？ 一つだけ\n\n青"]);

  // What the owner was typing is kept and not sent for them.
  draft = "書きかけ";
  find(render(), "asked-a-0-1").click(cx);
  find(render(), "asked-a-0-0").click(cx);
  assert.equal(draft, "> 好きな色は？ 一つだけ\n\n赤\n\n書きかけ");
  assert.equal(sent.length, 1);

  // One message answers everything that waits, so all of it shares one card.
  draft = "";
  const first = ask("first", color), second = {...ask("second", {question:"大きさは？", options:[{label:"大"},{label:"小"}]}), message:9};
  v.data.askedQuestions = [first];
  render();
  v.data.askedQuestions = [first, second];
  find(render(), "asked-first-0-1").click(cx);
  assert.equal(sent.length, 1);
  // A choice survives a redraw and a further question.
  render();
  find(render(), "asked-second-0-1").click(cx);
  const before = find(render(), "asked-send");
  v.data.askedQuestions = [first, second, ask("third", {question:"ほかには？", options:[]})];
  const send = find(render(), "asked-send");
  before.click(cx);
  assert.equal(sent.length, 1);
  send.click(cx);
  assert.equal(sent.pop(), "> 好きな色は？ 一つだけ\n\n青\n\n> 大きさは？\n\n小");
  // The turn ends before the answer is sent, and its questions move together.
  v.data.askedQuestions = [first, second];
  find(render(), "asked-first-0-0").click(cx);
  find(render(), "asked-second-0-0").click(cx);
  v.data.askedQuestions = [ask("first", color, {question:"大きさは？", options:[{label:"大"},{label:"小"}]})];
  find(render(), "asked-send").click(cx);
  const answer = sent.pop();
  assert.equal(answer, "> 好きな色は？ 一つだけ\n\n赤\n\n> 大きさは？\n\n大");
  // It waits behind the running turn. Nobody has to answer twice.
  v.data.messages = [{id:20, chat:"h", role:"owner", delivery:"queued", body:answer, created:1}];
  const cards = [];
  const dock = () => { askedDock(v, {child:(card) => cards.push(card)}); return cards.length; };
  assert.equal(dock(), 0);
  v.data.messages[0].delivery = "failed";
  assert.equal(dock(), 1);
  v.data.messages = [];
  v.data.askedQuestions = [first, second];
  find(render(), "asked-skip").click(cx);
  assert.deepEqual([calls.at(-1)[1].itemId, calls.at(-1)[1].message], ["second", 9]);

  draft = "";
  v.data.askedQuestions = [ask("b", color, {question:"大きさは？", options:[{label:"大"}]}, {question:"理由は？", options:[]})];
  find(render(), "asked-b-0-0").click(cx);
  find(render(), "asked-b-1-0").click(cx);
  assert.equal(sent.length, 1);
  find(render(), "asked-send").click(cx);
  assert.equal(sent[1], "> 好きな色は？ 一つだけ\n\n赤\n\n> 大きさは？\n\n大");
  const old = find(render(), "asked-skip");
  old.click(cx);
  assert.deepEqual(calls.at(-1), ["agentSession.skipAsyncQuestions",
    {expectedRoot:"/pod", expectedEnvironment:"e", sessionId:"h", itemId:"b", promptKey:"b", message:7}]);
  const count = calls.length;
  v.data.askedQuestions = [];
  old.click(cx);
  assert.equal(calls.length, count);
  v.data.askedQuestions = [ask("c", color)];
  v.bot.shareViewer = true;
  assert.equal(find(render(), "asked-c-0-0"), undefined);
});

test("a failed resume notifies, unlocks and retries only paused=false on the original host", async () => {
  const { v, cx, jobs, calls, render } = view();
  let reject;
  const send = v.rpc.call;
  v.rpc.call = (...args) => new Promise((_, fail) => { calls.push(args); reject = fail; });
  const action = find(render(), "resume-home").click;
  action(cx);
  const pending = jobs.shift()();
  action(cx);
  assert.equal(jobs.length, 0);
  assert.equal(find(render(), "resume-home").click, undefined);
  reject(Error("版が変わりました"));
  await pending;
  assert.equal(notices.at(-1).level, "error");
  assert.match(notices.at(-1).title, /Ubuntu.*Rin.*再開できませんでした/);
  assert.match(notices.at(-1).body, /版が変わりました/);
  assert.equal(v.busy, false);
  assert.equal(v.bot.paused, true);
  assert.equal(v.reloads, 1);
  v.rpc.call = send;
  v.bot.revision = 4;
  action(cx);
  assert.equal(jobs.length, 0);
  const before = notices.length;
  find(render(), "resume-home").click(cx);
  await jobs.shift()();
  assert.equal(notices.length, before);
  assert.deepEqual(calls, [3, 4].map(revision => ["bot.controls", {
    bot:"b", expectedEnvironment:"e", expectedRoot:"/pod", revision, updates:{paused:false},
  }]));
  assert.equal(v.busy, false);
  assert.equal(v.reloads, 2);
  v.bot.paused = false;
  assert.equal(find(render(), "resume-home"), undefined);
  assert.ok(find(render(), "home-banner").click);
});

test("after a saved resume, report every delivery and publication failure and reload the original bot", async () => {
  const delivery = ["配信 A", "配信 B"], publication = ["更新通知 C", "更新通知 D"];
  for (const [errors, warnings] of [[delivery, publication], [delivery, undefined], [undefined, publication]]) {
    const { v, cx, jobs, render } = view();
    const before = notices.length;
    v.rpc.call = async () => ({ bot:"b", revision:4, errors, warnings });
    v.reload = () => { v.reloads++; v.bot.paused = false; v.bot.revision = 4; };
    find(render(), "resume-home").click(cx);
    await jobs.shift()();
    assert.deepEqual(notices.slice(before), [{
      level:"warning", title:"Ubuntu · Rin の再開設定を保存しました",
      body:[...(errors ? ["保留中の依頼を配信できませんでした。", ...errors] : []), ...(warnings || [])].join("\n"),
    }]);
    assert.equal(v.busy, false);
    assert.equal(v.reloads, 1);
    assert.equal(find(render(), "resume-home"), undefined);
  }
});

test("stale, unavailable, shared and group pages cannot resume another bot", async () => {
  for (const change of [
    v => v.host.key = "windows", v => v.rpc = {}, v => v.data.root = "/other",
    v => v.data.environmentId = "other", v => v.bot.revision++, v => v.bot.paused = false,
    v => v.bot.shareViewer = true, v => v.bot.archived = true, v => v.offline = true,
    v => v.active = false, v => v.closed = true, v => v.cid = "other", v => v.chat.bot = "other",
    v => v.room = {id:"group"}, v => v.chat.room = "group",
  ]) {
    const { v, cx, jobs, calls, render } = view();
    const action = find(render(), "resume-home").click;
    action(cx);
    change(v);
    await jobs.shift()();
    assert.equal(v.busy, false);
    action(cx);
    assert.deepEqual([jobs.length, calls.length], [0, 0], String(change));
  }
  const { v, render } = view();
  v.bot.shareViewer = true;
  assert.ok(flatten(render()).includes("Rin"));
  assert.ok(find(render(), "bot-paused-banner"));
  assert.equal(find(render(), "home-banner"), undefined);
  assert.equal(find(render(), "resume-home"), undefined);
  v.bot.shareViewer = false;
  v.offline = true;
  assert.equal(find(render(), "resume-home").click, undefined);
  v.offline = false;
  v.bot.revision = null;
  assert.equal(find(render(), "resume-home").click, undefined);
  v.chat.room = "g";
  v.room = {id:"g"};
  v.chat.kind = "group";
  v.chat.closed = true;
  v.offline = true;
  assert.equal(find(render(), "bot-paused-banner"), undefined);
});

test("deferred Home and a late resume reply leave the replacement host untouched", async () => {
  for (const details of [{}, { errors:["配信失敗"], warnings:["通知失敗"] }]) {
    const { v, cx, jobs, render } = view();
    const before = notices.length;
    let open, answer;
    v.switchChat = (_, next) => { open = next; };
    v.rpc.call = () => new Promise(resolve => { answer = resolve; });
    const root = render();
    find(root, "home-banner").click(cx);
    find(root, "resume-home").click(cx);
    const pending = jobs.shift()();
    v.host.key = "windows";
    v.host.name = "Windows";
    open();
    answer({ bot:"b", revision:4, ...details });
    await pending;
    if (details.errors) {
      assert.equal(notices.length, before + 1);
      assert.match(notices.at(-1).title, /Ubuntu.*Rin.*保存しました/);
      assert.doesNotMatch(notices.at(-1).title, /Windows/);
      assert.match(notices.at(-1).body, /配信失敗\n通知失敗/);
    } else assert.equal(notices.length, before);
    assert.deepEqual([v.sideTab, v.panel, v.item, v.reloads, v.bot.paused], ["chats", 1, "job", 0, true]);
  }
});
