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
