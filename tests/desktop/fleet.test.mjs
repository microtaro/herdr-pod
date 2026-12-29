import { test } from "node:test";
import assert from "node:assert/strict";
import { catalog, roster, kept, remember, MachineRuntime } from "../../mods/bots/fleet.js";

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
      { bot: "A", id: "c", kind: "group", room: 1, unread: 2 },
      { bot: "B", id: "d", kind: "home" }, { bot: "A", id: "e", kind: "group", room: 2, closed: 1 },
    ],
    rooms: [{ id: 1, name: "Design" }, { id: 2, name: "Closed" }],
  };
  assert.deepEqual(roster(data).map((e) => [e.chat,e.unread]), [["a",true],["c",true]]);
  assert.deepEqual(kept(remember(data)), [{ name:"Mina", group:false }, { name:"Design", group:true }]);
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
  await rt.run({ sleep:async()=>{} },(_,revision)=>revisions.push(revision),(_,e)=>errors.push(e.message));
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
