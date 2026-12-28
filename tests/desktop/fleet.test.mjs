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
