import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

// Exercise Panel.reload from main.js. Expose the class only to this test and
// leave native Herdr and GPUI views unloaded.
async function loadPanel() {
  const main = new URL("../../mods/bots/main.js", import.meta.url);
  const hooks = registerHooks({
    load(url, context, next) {
      const loaded = next(url, context);
      if (url !== main.href) return loaded;
      const source = loaded.source.toString().replace(/^import \{[^}]*\} from "([^"]+)";$/gm,
        (line, name) => ["./item-list.js","./snapshot-retry.js"].includes(name) ? line : "");
      return {
        ...loaded,
        format: "module",
        source: 'class View {}\nconst shared = () => null;\nconst sidebarIntent = "bots.sidebarIntent";\n' +
          'const embedded = () => true, sidebarRequestCurrent = req => !!req;\n' +
          source + "\nexport { Panel };",
      };
    },
  });
  try {
    return (await import(main.href)).Panel;
  } finally {
    hooks.deregister();
  }
}

async function firstSnapshot(Panel, initial) {
  const panel = Object.assign(Object.create(Panel.prototype), {
    mode: "home",
    seq: 0,
    error: "",
    groupOpenOrigin: null,
    data: { bots: [], chats: [], rooms: [] },
    fleet: { settings: false },
    ...initial,
  });
  panel.fleet.active = panel;
  const requests = [];
  let deliver;
  const response = new Promise((resolve) => { deliver = resolve; });
  panel.rpc = {
    call(method, params) {
      requests.push({ method, params });
      return response;
    },
  };
  const tasks = [];
  const cx = { spawn: (task) => tasks.push(task), notify() {} };
  panel.reload(cx);
  assert.equal(tasks.length, 1);
  const done = tasks[0](cx);
  // A later read supersedes this response. The regression is in preparing
  // the first request, before any response or widget is needed.
  panel.seq++;
  deliver({});
  await done;
  assert.equal(panel.error, "");
  assert.equal(requests.length, 1);
  assert.equal(requests[0].method, "snapshot");
  return requests[0].params;
}

test("first launch requests a snapshot in both the main pane and rail without a selected chat", async () => {
  const Panel = await loadPanel();
  for (const rail of [false, true]) {
    for (const groupOpenOrigin of [null, undefined]) {
      const params = await firstSnapshot(Panel, { rail, groupOpenOrigin });
      assert.equal(params.rail, rail);
      assert.equal(params.navigationWindow, rail || undefined);
      assert.equal(params.persona, !rail);
      assert.equal(params.chat, undefined);
      assert.equal(Object.hasOwn(params, "expectedRoot"), false);
      assert.equal(Object.hasOwn(params, "expectedEnvironment"), false);
    }
  }
});

test("only the selected group chat contributes a saved origin to its snapshot", async () => {
  const Panel = await loadPanel();
  const groupOpenOrigin = {
    chat: "group-chat",
    origin: { expectedRoot: "/fixture/pod", expectedEnvironment: "fixture-host" },
  };
  const matching = await firstSnapshot(Panel, { cid: "group-chat", groupOpenOrigin });
  assert.equal(matching.chat, "group-chat");
  assert.equal(matching.expectedRoot, "/fixture/pod");
  assert.equal(matching.expectedEnvironment, "fixture-host");

  const another = await firstSnapshot(Panel, { cid: "another-chat", groupOpenOrigin });
  assert.equal(another.chat, "another-chat");
  assert.equal(Object.hasOwn(another, "expectedRoot"), false);
  assert.equal(Object.hasOwn(another, "expectedEnvironment"), false);
});

test("only an explicit workspace request can switch hosts and newer navigation wins", async () => {
  const Panel = await loadPanel();
  const win = { mode:"home" }, opened=[], claims=[];
  const fleet = { active:win, switchHost(next){this.active=next;} };
  const wsl = Object.assign(Object.create(Panel.prototype),{
    fleet, seq:1, rail:true, mode:"home", openPanel:(mode,id)=>opened.push([mode,id]),
    rpc:{async call(op,p){claims.push([op,p.key]);return {claimed:true};}}
  });
  Object.defineProperties(wsl,{sidebarScope:{value:"wsl"},sidebarRequestedChat:{value:null}});
  fleet.panels=[win,wsl];
  const send=(key,worktree=true)=>wsl.openWorktreeOnInactiveHost({
    open:{key,chat:"ubuntu",worktree},chats:[{id:"ubuntu"}]
  },1,{});
  await send("ordinary",false);
  win.confirm=true;
  await send("blocked");
  win.confirm=false;
  const stale=send("stale");
  win.pendingSidebar={};
  await stale;
  assert.equal(fleet.active,win);
  win.pendingSidebar=null;
  await send("ok");
  assert.equal(fleet.active,wsl);
  assert.deepEqual(opened,[["home","ubuntu"]]);
  assert.deepEqual(claims,[["focus.claim","stale"],["focus.claim","ok"]]);
});
