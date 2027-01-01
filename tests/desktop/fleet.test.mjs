import { test } from "node:test";
import assert from "node:assert/strict";
import { catalog, sidebarCatalog, kept, remember, MachineRuntime } from "../../mods/bots/fleet.js";

const primary = { name: "Windows", cli: "C:\\app\\herdr-bots.exe" };
const wsl = { name: "Ubuntu", wsl: "Ubuntu", cli: "/home/project/herdr-bots" };
const machine = { name: "Build", machine: "builder", cli: "/home/project/herdr-bots" };

test("host selection is scoped to the machine and executable, not a bot id or label", () => {
  const [here, linux, other] = catalog(primary, [wsl, machine]);
  assert(here.primary && here.windows && !linux.windows);
  assert.notEqual(linux.key, other.key);
  assert.equal(catalog(primary, [{ ...wsl, name: "Local" }])[1].key, linux.key);
  assert.notEqual(catalog(primary, [{ ...wsl, wsl: "Debian" }])[1].key, linux.key);
  assert.throws(() => catalog(primary, [wsl, wsl]));
  assert.throws(() => catalog(primary, [{ ...wsl, machine: "a" }]));
});

test("one home and group per host, archived bots excluded, offline rows carry no chat or path", () => {
  const data = {
    bots: [{ id: "A", name: "Mina", home: "secret" }, { id: "B", name: "Old", archived: 1 }],
    chats: [
      { bot: "A", id: "a", kind: "home" }, { bot: "A", id: "b", kind: "chat", unread: 1 },
      { bot: "A", id: "c", kind: "group", room: "1", unread: 2 },
      { bot: "B", id: "d", kind: "home" }, { bot: "A", id: "e", kind: "group", room: "2", closed: 1 },
    ],
    rooms: [{ id: "1", name: "Design" }, { id: "2", name: "Closed" }],
  };
  assert.deepEqual(sidebarCatalog(data).map((e) => [e.home?.id, e.unread]), [
    ["a", 1], ["c", 2],
  ]);
  assert.deepEqual(kept(remember(data)), [
    { name: "Mina", group: false, id: "A", folder: "" },
    { name: "Design", group: true, id: "1", folder: "" },
  ]);
  assert(!remember(data).includes("secret"));
  assert.deepEqual(kept('[{"name":"Old cache","group":false}]'), [{ name: "Old cache", group: false }]);
  assert.deepEqual(kept('{"bad":1}'), []);
  assert.deepEqual(kept("{"), []);
});

test("a machine failure never falls through to a local mutation", async () => {
  const calls = [];
  const runtime = new MachineRuntime({ call: (name,p) => {
    calls.push([name,p]);
    return Promise.reject(Error("offline"));
  } }, machine);
  const params = { chat:"same-id", body:"質問" };
  await assert.rejects(runtime.call("chat.send",params), /offline/);
  assert.deepEqual(calls,[["machine.call", { machine:"builder",cli:machine.cli, request:{ method:"chat.send",params } }]]);
});

test("both look-around settings names require an environment and root before forwarding", async () => {
  const calls = [];
  const runtime = new MachineRuntime({ call: (name,p) => calls.push([name,p.request.method]) },machine);
  for (const method of ["local.policy","bots.lookAround.set"]) {
    const p = {bot:"same",focus:"private"};
    await assert.rejects(runtime.call(method,p));
    await assert.rejects(runtime.call(method,{...p,expectedRoot:"A"}));
    await runtime.call(method,{...p,expectedRoot:"A",expectedEnvironment:"one"});
  }
  assert.deepEqual(calls,[["machine.callChecked","local.policy"],["machine.callChecked","bots.lookAround.set"]]);
});

test("machine watches refresh subscriptions, forget canceled watches and resume on reconnect", async () => {
  const revisions=[], updates=[], errors=[];
  let n=0;
  const rt=new MachineRuntime({
    async call(name,{request}) {
      if (request.method!=="machine.watch") return {frames:[n]};
      n++;
      if(n===2) throw Error("offline");
      if(n===4) rt.close();
      return String(n);
    },
    close() {},
  },machine);
  await rt.subscribe("orchestration.workerDockSubscribe",{},p=>updates.push(p.frames[0]));
  const x=await rt.subscribe("orchestration.workerApprovalsSubscribe",{},()=>assert.fail("canceled"));
  await rt.call("orchestration.workerApprovalsUnsubscribe",{subscription:x.subscriptionId});
  await rt.run({ sleep:async()=>{} },(_,revision)=>{ assert.equal(rt.offline,false); revisions.push(revision); },(_,e)=>errors.push(e.message));
  assert.deepEqual(errors,["offline"]);
  assert.deepEqual(revisions,["1",null]);
  assert.deepEqual(updates,[1,3]);
});

import { configuredHosts } from "../../mods/bots/fleet.js";
import { otherBots, groupLocation, remoteKey, pendingPeer } from "../../mods/bots/remote-members.js";
import { groupAudience } from "../../mods/bots/mentions.js";

test("registered hc peers replace an alias, carry a destination and never reuse its UI state", async () => {
  const defaults = catalog(primary, [wsl, machine]);
  const peer = { ...machine, enabled: 1, environmentId: "east" };
  const list = configuredHosts(defaults, [peer]);
  assert.equal(list.length, 3);
  assert.equal(configuredHosts(defaults, [{ ...peer, enabled: 0 }]).length, 2);
  assert.notEqual(configuredHosts(defaults, [{ ...peer, environmentId: "west" }])[2].key, list[2].key);
  const calls = [];
  const rpc = new MachineRuntime({ call: (method, p) => calls.push([method, p]) }, list[2]);
  await rpc.call("snapshot");
  assert.equal(calls[0][1].request.destination, "east");
  assert.equal(calls[0][1].request.method, "snapshot");
});

test("a mixed group stays local, preserves its home after reset, and lets offline members leave", () => {
  const b = { id: "same", name: "D’Art", agent: "codex", homeSession: "a" };
  const remote = { host: { environmentId: "east", name: "East" }, data: { bots: [b] }, ready: true };
  const v = { host: { primary: true }, fleet: { panels: [remote] } };
  const [m] = otherBots(v);
  assert.equal(m.id, "remote:east:same");
  assert.equal(m.id, remoteKey(m));
  assert.equal(m.chatSessionId, "a");
  const local = { id: "same", name: "Here" };
  assert.deepEqual(groupLocation([m], false), { target: "east" });
  assert.ok(groupLocation([m], true).problem);
  assert.ok(groupLocation([m, { ...m, environmentId: "west" }], false).problem);
  assert.ok(groupLocation([m, { ...local, name: "D'Art" }], true).problem);
  assert.deepEqual(groupLocation([local, m], true), {});
  assert.deepEqual(groupAudience("@D'Art 受信", "mention", [local, m], []).ids, [m.id]);
  b.homeSession = "b";
  assert.equal(otherBots(v, [m])[0].chatSessionId, "a");
  remote.offline = true;
  assert.deepEqual(otherBots(v), []);
  assert.ok(otherBots(v, [m])[0].offline);
  assert.ok(pendingPeer({ state: "unknown" }));
  assert.ok(!pendingPeer({ state: "sent", stopped: true }));
  assert.ok(!pendingPeer({ state: "sent", reply: { text: "yes" } }));
});

test("closing a saved machine must not disconnect the shared primary session", () => {
  let closed = 0;
  const local = { close: () => closed++ };
  new MachineRuntime(local, machine, false).close();
  assert.equal(closed, 0);
  new MachineRuntime(local, machine).close();
  assert.equal(closed, 1);
});

test("renaming an hc connection preserves an attached Pod panel without reusing another core's key", () => {
  const peer = { ...machine, enabled: 1, core: "hc-one", environmentId: "east" };
  const key = (p) => configuredHosts([primary], [p])[1].key;
  assert.equal(key(peer), key({ ...peer, machine: "after", name: "After" }));
  assert.notEqual(key(peer), key({ ...peer, core: "hc-two" }));
  assert.equal(configuredHosts([primary], []).length, 1);
});

import { groupAvailable, groupOwner, bindGroupHost } from "../../mods/bots/remote-members.js";

test("new group from either host lists both homes with two or three bots", () => {
  const fleet = {};
  const win = { fleet, host: { primary: true }, ready: true, data: { bots: [{ id: "1", name: "Win" }] } };
  const ubuntu = { fleet, host: { machine: "ubuntu", environmentId: "U" }, ready: true,
    data: { bots: [{ id: "1", name: "A", homeSession: "a" }] } };
  fleet.panels = [win, ubuntu];
  for (const expected of [["a"], ["a", "b"]]) {
    for (const start of fleet.panels) {
      assert.equal(groupOwner(start), win);
      assert.ok(groupAvailable(start));
      const remote = otherBots(groupOwner(start));
      assert.deepEqual(remote.map((m) => m.chatSessionId), expected);
      assert.deepEqual(groupLocation([win.data.bots[0], ...remote], false), {});
      assert.equal(groupLocation(remote, false).target, "U");
    }
    ubuntu.data.bots.push({ id: "2", name: "B", homeSession: "b" });
  }
  win.offline = true;
  assert.equal(groupOwner(ubuntu), ubuntu);
});

test("static hc alias needs explicit registration and never re-enables a disabled server", async () => {
  const calls = [];
  const servers = [];
  const local = { host: { primary: true }, rpc: { async call(method, args) {
    if (method === "servers.list") return { machines: [{ name: machine.machine, id: "core" }], servers };
    calls.push([method, args]);
  } } };
  await bindGroupHost(local, machine);
  assert.deepEqual(calls, [["servers.register", { ...machine, kind: "existing", core: "core" }]]);
  await assert.rejects(bindGroupHost(local, { ...machine, core: "old" }));
  servers.push({ machine: machine.machine, enabled: false });
  await assert.rejects(bindGroupHost(local, machine));
  assert.equal(calls.length, 1);
});

import { hostPinned, hostRows, loadHostChoices, retryAgents, unregisteredHosts, refreshOnReturn, waitForAddedHost } from "../../mods/bots/host-creation.js";
import { peoplePicker, peopleRows, searchPeople, togglePerson } from "../../mods/bots/ask-people.js";

test("new bot keeps a scoped draft, filters unavailable hosts and rejects old search results", async () => {
  const fleet = { panels: [] }, pending = [], jobs = [];
  function panel(key, machine) {
    const p = {
      fleet, active: !machine, inputs: {}, ready: true, mode: machine ? "home" : "new", popup: "host",
      host: { key, machine, environmentId: key },
      data: { root: "/" + key, environmentId: key, createProtocol: 1, features: { bots: true } },
      rpc: { call(method, p) {
        assert.equal(method, "snapshot");
        assert.deepEqual(p, { editor: true, expectedEnvironment: key, expectedRoot: "/" + key });
        return new Promise((resolve) => pending.push(resolve));
      } },
    };
    fleet.panels.push(p);
    return p;
  }
  const here = panel("East"), there = panel("West", "west"), old = panel("N", "old");
  delete old.data.createProtocol;
  there.offline = true;
  assert.deepEqual(hostRows(here).map((r) => r.blocked), ["", "切断中", "Pod の更新が必要"]);
  assert(hostRows(here)[1].reconnect);
  fleet.machines={machines:[{id:"a",name:"west"},{id:"b",name:"unused"},{id:"c",name:"transient",temporary:true}]};
  assert.deepEqual(unregisteredHosts(here),[{machine:"unused",core:"b",reason:"Pod は未登録"}]);
  here.fromOffer = { offerId: "123" };
  assert.equal(hostPinned(here), true);
  assert.equal(hostRows(here).length, 1);
  assert.deepEqual(unregisteredHosts(here),[]);
  delete here.fromOffer;
  there.offline = false;
  const cx = {
    notify() {}, spawn(job) { jobs.push(job(cx)); },
    sleep(ms) { assert.equal(ms, 30000); return new Promise(() => {}); },
  };
  const choices = { agents: [{ installed: true, agent: "codex" }], defaultAgent: "codex" };
  let commits = 0;
  const load = () => loadHostChoices(here, there, cx, () => commits++);
  load();
  load();
  pending.shift()({ ...there.data, choices });
  await jobs.shift();
  assert(here.hostChange);
  assert.equal(commits, 0);
  pending.shift()({ ...there.data, choices, root: "/other" });
  await jobs.shift();
  assert.match(here.error, /変更/);
  assert.equal(commits, 0);
  load();
  here.popup = "";
  pending.shift()({ ...there.data, choices });
  await jobs.shift();
  assert.equal(commits, 0);
  here.popup = "host";
  load();
  pending.shift()({ ...there.data, choices });
  await jobs.shift();
  assert.equal(commits, 1);
  here.chooseDefault = true;
  retryAgents(here, cx);
  pending.shift()({ ...here.data, choices });
  await jobs.shift();
  assert.equal(here.agent, "codex");
  assert.deepEqual(here.agentOptions, choices.agents);
  here.editorOrigin={rpc:here.rpc,host:here.host.key,destination:JSON.stringify({expectedRoot:"/East",expectedEnvironment:"East"})};
  here.data.wslHost=true;
  here.popup="";
  here.agentOptions=[];
  refreshOnReturn(here,cx,true);
  assert.equal(pending.length,0);
  refreshOnReturn(here,cx,false);
  refreshOnReturn(here,cx,true);
  refreshOnReturn(here,cx,true);
  assert.equal(pending.length,1);
  pending.shift()({ ...here.data, choices });
  await jobs.shift();
  assert.deepEqual(here.agentOptions, choices.agents);
});

test("GitHub requester search drops late logins, preserves selections and honours both limits", async () => {
  const jobs = [], replies = [], delays = [];
  let input = "";
  const g = {
    page: "connect", bot: "b", scope: { route: 1 },
    state: { current: { userId: "1" }, routes: [], botMembers: { b: 198 } },
    people: [{ login: "One", userId: "2" }],
  };
  const v = {
    inputs: { ghUser: { value: () => input } }, active: true, mode: "github", github: g,
    host: {}, data: { root: "/west", environmentId: "west" },
    rpc: { call(method, p) {
      assert.equal(method, "bots.github.users");
      assert.equal(p.expectedEnvironment, "west");
      assert.equal(p.userId, "1");
      return new Promise((resolve) => replies.push(resolve));
    } },
  };
  const cx = { notify() {}, sleep(ms) { delays.push(ms); }, spawn(job) { jobs.push(job(cx)); } };
  const ask = async (s) => { input = s; searchPeople(v, cx); await Promise.resolve(); };
  const reply = (name, id) => ({ value: { members: [{ id, name }] } });
  g.picking = peoplePicker(g);
  await ask("old");
  await ask("@new");
  replies[1](reply("new", "3"));
  await jobs[1];
  replies[0](reply("old", "4"));
  await jobs[0];
  assert.deepEqual(delays, [250,250]);
  assert.equal(peopleRows(g).person.login, "new");
  togglePerson(g, peopleRows(g).person);
  assert(peopleRows(g).full);
  await ask("One");
  replies[2](reply("One", "2"));
  await jobs[2];
  assert.equal(peopleRows(g).person, null);
  assert.equal(peopleRows(g).chosen[0].login, "new");
  togglePerson(g, peopleRows(g).chosen[0]);
  assert(!peopleRows(g).full);
  await ask("owner");
  replies[3](reply("owner", "1"));
  await jobs[3];
  assert.equal(peopleRows(g).person, null);
  assert(peopleRows(g).own);
  await ask("absent");
  g.state.current.userId = "foreign";
  replies[4](reply("absent", "5"));
  await jobs[4];
  assert.equal(peopleRows(g).person, null);
  g.state.botMembers.b = 0;
  g.people = Array.from({ length: 20 }, (_, n) => ({ userId: String(n), login: "p" + n }));
  assert(peopleRows(g).full);
});

test("new server handoff requires this editor, registration and route, with one shared deadline", async () => {
  const saved = { environmentId: "other", core: "core", machine: "m", cli: "herdr-bots", enabled: true };
  const added = { environmentId: "other", core: "core", binding: "v1" };
  const panel = { host: { ...saved }, ready: true };
  const fleet = { panels: [panel], machines: { servers: [saved], bindings: { other: "v1" } } };
  const moves = [];
  const v = { fleet, mode: "new", active: true, popup: "host", inputs: {},
    moveDraft: (...args) => moves.push(args) };
  let steps = 0;
  const cx = { notify() {}, sleep(ms) { steps++; assert.equal(ms,250); } };
  const wait = () => waitForAddedHost(v,cx,v.serverTicket={},added);
  const start = Date.now();
  await wait();
  assert.equal(moves[0][0], panel);
  assert(moves[0][2] >= start + 30000 && moves[0][2] <= Date.now() + 30000);
  const pending = wait();
  v.serverTicket = null;
  await pending;
  assert.equal(moves.length, 1);
  fleet.machines.bindings.other = "v2";
  steps = 0;
  await wait();
  assert.equal(steps, 120);
  assert.match(v.error,/選び直し/);
  fleet.machines.bindings.other = "v1";
  panel.host.machine = "renamed";
  await wait();
  panel.host.machine = "m";
  saved.enabled = false;
  await wait();
  assert.equal(moves.length, 1);
});

import { chooseTarget, readCandidates, requestAdmission, toggleStart, distroChanged } from "../../mods/bots/server-admission.js";

test("server registration and installation preserve the approved alias revision and WSL target", async () => {
  const jobs=[], pending=[], sent=[];
  const field=(value="")=>({ value:()=>value, set_value(next) { value=next; } });
  const inputs={serverDistro:field("A"),serverTarget:field(),machineAlias:field(),serverName:field(),
    serverCli:field("herdr-bots"),serverSession:field()};
  const local={ host:{primary:true}, data:{environmentId:"local",root:"/home"}, inputs,
    rpc:{ call(op,p) {
      if(op==="servers.sshAliases") return new Promise(resolve=>pending.push(resolve));
      sent.push([op,p]);
    } } };
  const cx={notify(){},spawn(cb){ jobs.push(cb(cx)); }};
  const editor={kind:"ssh",origin:JSON.stringify({expectedRoot:"/home",expectedEnvironment:"local"})};
  const fleet={panels:[local],serverEditor:editor};
  const submit=()=>{ for(const op of ["register","installPlan"])
    requestAdmission(fleet,fleet.serverEditor,cx,op,(_,__,method,p)=>local.rpc.call("servers."+method,p)); };
  async function finish(revision, aliases=["Lab"]) {
    pending.shift()({revision,aliases});
    await jobs.shift();
  }
  readCandidates(fleet,cx);
  await finish("one");
  const old=editor.options;
  chooseTarget(fleet,editor,old,"Lab");
  submit();
  assert.deepEqual(sent.splice(0).map(([op,p])=>[op,p.aliasRevision,p.target]),
    [["servers.register","one","Lab"],["servers.installPlan","one","Lab"]]);
  readCandidates(fleet,cx);
  chooseTarget(fleet,editor,old,"Lab");
  submit();
  assert.equal(sent.length,0);
  await finish("two");
  chooseTarget(fleet,editor,old,"Lab");
  submit();
  assert.equal(sent.length,0);
  chooseTarget(fleet,editor,editor.options,"Lab");
  submit();
  assert.deepEqual(sent.splice(0).map(([,p])=>p.aliasRevision),["two","two"]);
  readCandidates(fleet,cx);
  await finish("three",[]);
  submit();
  assert.equal(sent.length,0);
  fleet.serverEditor={kind:"ssh",origin:editor.origin};
  inputs.serverTarget.set_value("manual");
  readCandidates(fleet,cx);
  await finish("four");
  submit();
  assert.deepEqual(sent.splice(0).map(([,p])=>[p.target,p.aliasRevision]),[["manual",undefined],["manual",undefined]]);
  const wsl=fleet.serverEditor={kind:"wsl"};
  toggleStart(fleet,wsl,"A");
  submit();
  assert.deepEqual(sent.splice(0).map(([,p])=>p.startIfStopped),[true,true]);
  inputs.serverDistro.set_value("B");
  submit();
  assert.deepEqual(sent.splice(0).map(([,p])=>[p.target,p.startIfStopped]),[["B",false],["B",false]]);
  distroChanged(wsl,"B");
  toggleStart(fleet,wsl,"A");
  submit();
  assert.deepEqual(sent.splice(0).map(([,p])=>p.startIfStopped),[false,false]);
  toggleStart(fleet,wsl,"B");
  submit();
  assert.deepEqual(sent.splice(0).map(([,p])=>p.startIfStopped),[true,true]);
});

test("WSL focus retries a failed search once and preserves other validation errors", async () => {
  const pending=[], jobs=[];
  const cx={ notify(){},spawn(cb){ jobs.push(cb(cx)); },sleep(){return new Promise(()=>{});} };
  const v={mode:"new",active:true,ready:true,agentOptions:[],inputs:{},host:{key:"k",wsl:"A"},
    data:{environmentId:"e",root:"/a",features:{bots:true}},fleet:{panels:[]},
    rpc:{call(){return new Promise((resolve,reject)=>pending.push({resolve,reject}));}}};
  v.fleet.panels.push(v);
  v.editorOrigin={rpc:v.rpc,host:v.host.key,destination:JSON.stringify({expectedRoot:"/a",expectedEnvironment:"e"})};
  const snapshot={...v.data,choices:{agents:[{installed:true,agent:"codex"}]}};
  const focus=()=>{for(const active of [false,true,true]) refreshOnReturn(v,cx,active);};
  retryAgents(v,cx);
  pending.shift().reject(Error("probe failure"));
  await jobs.shift();
  assert.match(v.error,/probe failure/);
  focus();
  assert.equal(pending.length,1);
  pending.shift().resolve(snapshot);
  await jobs.shift();
  assert.equal(v.error,"");
  assert.deepEqual(v.agentOptions,snapshot.choices.agents);
  v.agentOptions=[];
  v.error="名前を確認";
  focus();
  pending.shift().resolve(snapshot);
  await jobs.shift();
  assert.equal(v.error,"名前を確認");
  for(const cancel of [()=>v.editorOrigin={...v.editorOrigin},()=>v.mode="home"]) {
    v.agentOptions=[];
    focus();
    cancel();
    pending.shift().resolve(snapshot);
    await jobs.shift();
    assert.deepEqual(v.agentOptions,[]);
  }
});

test("manual and registered hosts check connector origins before forwarding",async()=>{
  for (const target of [machine,{...machine,environmentId:"one"}]) {
    const calls=[];
    const runtime=new MachineRuntime({call:(method,p)=>calls.push([method,p.request])},target);
    const p={botId:"same",expectedRoot:"/one",expectedEnvironment:"one"};
    for(const method of ["bots.connectors.list","bots.github.state","bots.github.link",
      "bots.github.remove","bots.connection.set","bots.links.unlink"]) {
      await assert.rejects(runtime.call(method,{...p,expectedRoot:null}));
      await assert.rejects(runtime.call(method,{...p,expectedEnvironment:null}));
      if(target.environmentId) await assert.rejects(runtime.call(method,{...p,expectedEnvironment:"two"}));
      await runtime.call(method,p);
      assert.deepEqual(calls.splice(0),[["machine.callChecked",{method,params:p,
        ...(target.environmentId?{destination:"one"}:{})}]]);
    }
  }
});

test("proposal relay verifies the chosen registration without forwarding the local registry to the peer",async()=>{
  const seen=[];
  const remote=new MachineRuntime({call:async(method,p)=>seen.push([method,p])},
    {machine:"west",cli:"cli",environmentId:"B",core:"known"});
  const selected=[{environmentId:"B",core:"known",binding:"before",runtime:{kind:"listener",id:"old"}}];
  const params={expectedEnvironment:"B",expectedRoot:"root",expectedOfferRoutes:selected};
  for (const op of ["bots.offer.create","bots.offer.lookup","bots.agentChoices","bots.offer.reserve"]) {
    await remote.call(op,params);
    const [method,p]=seen.at(-1);
    assert.equal(method,"machine.callChecked");
    assert.deepEqual(p.expectedOfferRoutes,selected);
    assert.equal(p.request.params.expectedOfferRoutes,undefined);
    assert.equal(p.request.destination,"B");
  }
  remote.target.core="new";
  await assert.rejects(remote.call("bots.offer.create",params));
  assert.equal(seen.length,4);
});

test("a peer's listener can change with no new message and no local reconnect",async()=>{
  const session={}, revisions=[];
  let round=0;
  const rt=new MachineRuntime({session,async call(method,{request}){
    assert.equal(request.method,"machine.watch");
    assert.equal(request.params.watchOfferRuntime,true);
    if (++round===4) rt.close();
    return {revision:"unchanged",offerRuntime:{kind:"listener",id:round<3?"before":"after"}};
  }},{machine:"lab",environmentId:"east",cli:"cli",core:"verified"},false);
  await rt.run({},(cx,revision)=>revisions.push(revision),assert.fail);
  assert.equal(rt.session,session);
  assert.equal(rt.offerRuntime.id,"after");
  assert.deepEqual(revisions,["unchanged",null]);
  await assert.rejects(rt.call("bots.offer.create",{expectedEnvironment:"east",expectedRoot:"root",
    expectedOfferRoutes:[{environmentId:"east",core:"verified",runtime:{kind:"listener",id:"before"}}]}));
});
