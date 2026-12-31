import { test } from "node:test";
import assert from "node:assert/strict";
import { Lines, Runtime, WorkerSubscriptions } from "../../mods/bots/rpc.js";

const bytes = (s) => new TextEncoder().encode(s);
const turn = () => new Promise((resolve) => setImmediate(resolve));

test("UTF-8 can cross chunks, newlines can share a chunk", async () => {
  const raw = bytes("最初🐋\n返信①\n次\n");
  const chunks = [raw.slice(0, 2), raw.slice(2, 8), raw.slice(8)];
  const reader = new Lines({ read: async () => chunks.shift() });
  for (const expected of ["最初🐋", "返信①", "次"]) assert.equal(await reader.read(), expected);
  await assert.rejects(reader.read(), /接続が閉じ/);
});

const info = { pid: 42, port: 123, identity: "instance", token: "example" };
function channel(identity = info.identity) {
  const writes = [];
  const incoming = [bytes(identity + '\n{"ready":true,"pid":42}\n')];
  let receive;
  const push = (value) => {
    if (receive) {
      const done = receive;
      receive = null;
      done(value);
    } else incoming.push(value);
  };
  return {
    writes,
    read: () => incoming.length ? Promise.resolve(incoming.shift()) : new Promise((done) => { receive = done; }),
    send(frame) { push(bytes(JSON.stringify(frame) + "\n")); },
    async write(s) { writes.push(s); },
    close() { push(null); },
  };
}

test("concurrent calls, events and errors share one socket, including a long request", async () => {
  const stream = channel();
  let launches = 0;
  const rpc = new Runtime(async () => { launches++; return info; }, async () => stream);
  const revisions = [];
  const done = rpc.run({ sleep: turn }, (r) => revisions.push(r), assert.fail);
  const first = rpc.call("read");
  const other = rpc.call("save", { text: "🐋".repeat(310000) });
  const fail = rpc.call("bad");
  await turn();
  assert.equal(stream.writes[0], "example\n");
  const requests = stream.writes.slice(1).join("").trim().split("\n").map((s) => JSON.parse(s));
  assert.deepEqual(requests.map((r) => r.id), [1, 2, 3]);
  assert.equal(requests[1].params.text, "🐋".repeat(310000));
  for (const part of stream.writes) {
    assert.ok(bytes(part).length <= 1024 * 1024);
    assert.equal(new TextDecoder().decode(bytes(part)), part);
  }
  stream.send({ id: 2, result: "保存" });
  stream.send({ event: "bots.changed", revision: "revision1" });
  stream.send({ event: "ping", revision: "revision1" });
  stream.send({ id: 3, error: "unknown" });
  stream.send({ id: 1, result: 5 });
  await assert.rejects(fail, /unknown/);
  assert.deepEqual(await Promise.all([first, other]), [5, "保存"]);
  assert.equal(launches, 1);
  assert.equal(stream.writes.at(-1), "pong\n");
  assert.equal(revisions[0], "revision1");
  rpc.close();
  await done;
});

test("disconnect never replays a submitted mutation, reconnect requests a refresh", async () => {
  const a = channel(), b = channel();
  const connections = [a, b], revisions = [], failures = [];
  const rpc = new Runtime(async () => info, async () => connections.shift());
  const done = rpc.run({ sleep: turn }, (r) => revisions.push(r), (e) => failures.push(e));
  const request = rpc.call("bots.groups.send", { messageId: "once" });
  await turn();
  assert.equal(a.writes.length, 2);
  a.close();
  await assert.rejects(request, /再送前に履歴/);
  await assert.rejects(rpc.call("worker.start"), /再接続を待って/);
  await turn();
  assert.equal(failures.length, 1);
  assert.deepEqual(revisions, [null]);
  assert.deepEqual(b.writes, ["example\n"]);
  const next = rpc.call("snapshot");
  await turn();
  b.send({ id: 1, result: { count: 1 } });
  assert.deepEqual(await next, { count: 1 });
  rpc.close();
  await done;
  await assert.rejects(rpc.call("read"), /終了/);
});

test("no credential is sent to a different listener", async () => {
  const stream = channel("different");
  const rpc = new Runtime(async () => info, async () => stream);
  const waiting = rpc.call("read");
  await rpc.run({ sleep: turn }, assert.fail, () => rpc.close());
  await assert.rejects(waiting, /接続先/);
  assert.deepEqual(stream.writes, []);
});

test("subscription responses stay on the originating connection, distinct from changes", async () => {
  const socket = channel(), next = channel(), channels = [socket, next];
  const frames = [], revisions = [];
  const rpc = new Runtime(async () => info, async () => channels.shift());
  const done = rpc.run({ sleep: turn }, (r) => revisions.push(r), () => {});
  const sub = rpc.subscribe("orchestration.workerApprovalsSubscribe", { chat: "a" }, (f) => frames.push(f));
  await turn();
  assert.equal(JSON.parse(socket.writes[1]).stream, true);
  socket.send({ id: 1, result: { subscriptionId: "one", frames: ["first"] } });
  const change = { event: "subscription", id: 1, subscriptionId: "one", frames: ["second"] };
  socket.send({ ...change, subscriptionId: "wrong" });
  socket.send(change);
  socket.send({ ...change, ended: true });
  socket.send(change);
  assert.deepEqual((await sub).frames, ["first"]);
  await turn();
  assert.deepEqual(frames, [change, { ...change, ended: true }]);
  assert.deepEqual(revisions, []);
  assert.equal(rpc.session.subscriptions.size, 0);
  const dock = rpc.subscribe("orchestration.workerDockSubscribe", { chat: "a" }, assert.fail);
  await turn();
  socket.send({ id: 2, result: { subscriptionId: "two" } });
  await dock;
  const old = rpc.session;
  socket.close();
  await turn();
  await turn();
  assert.deepEqual(revisions, [null]);
  assert.equal(old.subscriptions.size, 0);
  rpc.close();
  await done;
});

test("closing or changing a Worker panel drops both subscriptions and ignores late frames", async () => {
  const updates = [], stopped = [], handlers = [];
  const runtime = {
    session: {},
    subscribe(method, p, callback) {
      assert.equal(p.chat, "lead");
      handlers.push(callback);
      return Promise.resolve({ subscriptionId: method, frames: [] });
    },
    async call(op, args) {
      assert.equal(op, "orchestration.workerApprovalsUnsubscribe");
      stopped.push(args.subscription);
    },
  };
  const view = new WorkerSubscriptions(runtime, "lead", () => updates.push(1), assert.fail);
  await view.start();
  handlers[0]({ frames: [{ identities: [{ dispatchId: "2" }, { dispatchId: "1" }],
    dispatches: [{ worker: "second", id: 2 }] }] });
  handlers[1]({ frames: [{ type: "begin" }, { type: "approval",
    entry: { approval: { state: "open", worker: { dispatchId: "2" } } } }, { type: "complete" }] });
  assert.deepEqual([...view.pending], ["2"]);
  assert.deepEqual(view.rows([{ worker: "first", id: 1 }]).map((d) => d.worker), ["second","first"]);
  handlers[1]({ frames: [{ type: "begin" }, { type: "complete" }] });
  assert.equal(view.pending.size, 0);
  view.close();
  handlers[0]({ frames: [{}] });
  assert.equal(updates.length, 3);
  assert.equal(stopped.length, 2);
  const switching = new WorkerSubscriptions(runtime, "lead", assert.fail, assert.fail);
  const starting = switching.start();
  switching.close();
  await starting;
  assert.equal(stopped.length, 4);
});

test("Worker subscriptions bind their host and invalidate controls after the stream ends", async () => {
  const handlers = [];
  const session = {};
  const runtime = {
    session,
    async subscribe(method, p, callback) {
      assert.equal(p.expectedEnvironment, "worker-host");
      assert.equal(p.expectedRoot, "/one");
      if (method.includes("workerDock")) assert.equal(p.currentOnly, true);
      handlers.push(callback);
      return { subscriptionId: method, frames: [] };
    },
    async call() {},
  };
  const view = new WorkerSubscriptions(runtime, "chat", () => {}, assert.fail,
    { expectedEnvironment: "worker-host", expectedRoot: "/one" });
  await view.start();
  handlers[0]({ frames: [{ identities: [], dispatches: [], elsewhere: [{ count: 2 }] }] });
  assert.deepEqual(view.rows([{ id: 1, worker: "expired" }]), []);
  assert.equal(view.latest.elsewhere[0].count, 2);
  handlers[0]({ ended: true });
  assert.equal(view.disconnected, true);
  runtime.session = {};
  assert.notEqual(view.session, runtime.session);
  view.close();
});

import { MachineRuntime } from "../../mods/bots/fleet.js";

test("worker pages follow one host, revision and parent past the latest 200 unrelated assignments", async () => {
  const identities = Array.from({ length: 121 }, (_, i) => ({ dispatchId: String(i + 1), id: "scope-" + i }));
  const page = (start, revision = 2) => ({ identities, revision, hostNow: 7,
    dispatches: identities.slice(start, start + 50).map((identity) => ({
      id: Number(identity.dispatchId), parent: "p", worker: "w" + identity.dispatchId, revision,
    })) });
  const calls = [];
  const runtime = {
    session: {},
    async subscribe(method) {
      return { subscriptionId: method, frames: method.includes("Dock") ? [page(0, 1)] : [] };
    },
    async call(method, p) {
      if (method.endsWith("Unsubscribe")) return;
      assert.equal(method, "orchestration.workerDockRead");
      assert.equal(p.party, "p");
      assert.equal(p.expectedRoot, "/remote");
      assert.equal(p.expectedEnvironment, "e");
      assert.equal(p.currentOnly, true);
      calls.push(p.anchor);
      return page(p.anchor ? Number(p.anchor.slice(6)) : 0);
    },
  };
  const updates = new WorkerSubscriptions(runtime, "p", () => {}, assert.fail,
    { expectedRoot: "/remote", expectedEnvironment: "e" });
  await updates.start();
  assert.deepEqual(calls, ["scope-50", undefined, "scope-50", "scope-100"]);
  const rows = updates.rows(Array.from({ length: 200 }, (_, i) => ({ id: 500 + i, worker: "other" })));
  assert.equal(rows.length, 121);
  assert.ok(rows.every((d) => d.revision === 2 && d.parent === "p"));
  assert.equal(rows.at(-1).worker, "w121");
  updates.close();
});

test("remote worker expiry uses the host clock with no machine revision and ignores unsubscribed replies", async () => {
  const run = new MachineRuntime({ session: {} }, {}, false);
  let reads = 0, polls = 0, sub;
  const delivered = [];
  const remove = run.call.bind(run);
  run.call = async (method) => {
    if (method === "machine.watch") {
      if (++polls > 4) run.close();
      return "same";
    }
    reads++;
    if (reads === 4) await remove("orchestration.workerApprovalsUnsubscribe", { subscription: sub.subscriptionId });
    return { frames: [{ hostNow: 7000000000000, nextExpiry: 7000000000000, sample: reads }] };
  };
  sub = await run.subscribe("orchestration.workerDockSubscribe", {}, (frame) => delivered.push(frame.frames[0].sample));
  await run.run({}, () => {}, assert.fail);
  assert.deepEqual(delivered, [2, 3]);
  assert.equal(reads, 4);
});

import { beginSubmission, selection, unconfirmed, performQueue } from "../../mods/bots/queue-model.js";

test("a relay can lose a queue receipt without losing the local socket",async()=>{
  const stream=channel();
  const runtime=new Runtime(async()=>info,async()=>stream);
  const loop=runtime.run({sleep:turn},assert.fail,assert.fail);
  const target={machine:"guest",cli:"test",key:"guest",environmentId:"environment"};
  const rpc=new MachineRuntime(runtime,target,false);
  const queue={chat:"c",batch:true,version:"v",cards:[1,2].map(id=>({id,chat:"c",role:"owner",movable:true,fingerprint:"fp"+id}))};
  const v={rpc,cid:"c",chat:{id:"c",bot:"bot",kind:"home"},bot:{id:"bot"},host:target,active:true,
    data:{root:"/guest",environmentId:"environment",queue},drafts:{key:"here"},compose:{},reload(){}};
  const send=nonce=>beginSubmission(v,"chat.sendChecked",{...selection(v),body:"本文",nonce}).send();
  const remote=()=>JSON.parse(stream.writes.at(-1));
  const fail=()=>stream.send({id:remote().id,error:"別ホストの応答を読めません",errorCode:"remote_runtime_unavailable"});
  try {
    const first=send("one");
    await turn();
    assert.equal(remote().method,"machine.callChecked");
    fail();await assert.rejects(first);
    assert.equal(unconfirmed(v).nonce,"one");
    const next=send("two");
    await turn();
    assert.equal(remote().params.request.params.nonce,"one");
    stream.send({id:remote().id,result:{replayed:true,message:42}});
    assert.ok((await next).replayed);
    let task;
    const ctx={spawn:f=>{task=f(ctx);},notify(){}};
    const batch=async()=>{
      performQueue(v,ctx,queue,"sendAll");
      await turn();
      const request=remote();
      assert.equal(request.params.request.params.action,"sendAll");
      fail();await task;
      return request.params.request.params.operationId;
    };
    assert.equal(await batch(),await batch());
    const denied=send("three");
    await turn();
    stream.send({id:remote().id,error:"拒否"});
    await assert.rejects(denied);
    assert.equal(unconfirmed(v),undefined);
  } finally {
    runtime.close();await loop;
  }
});
