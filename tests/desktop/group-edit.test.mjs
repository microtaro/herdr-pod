import { test } from "node:test";
import assert from "node:assert/strict";
import { filterGroupName, missingGroup, orderMembers, suggestGroup, unchangedGroup } from "../../mods/bots/group-pick.js";
import { applyGroupInventory, bindGroupHost, clearRegisteredGroupPicks, groupAvailable, groupCandidates, groupLocation, groupOwner, groupPickProblem, groupRoster,
  groupOrigin, groupWindowScope, otherBots, reconcileRegisteredGroupPicks, remoteKey, sameGroupOrigin } from "../../mods/bots/remote-members.js";
import { createGroupOnHost } from "../../mods/bots/group-write.js";

function fleet() {
  const model = {};
  const panel = (host, bots) => ({ fleet: model, host, ready: true, data: { bots, chats: [] } });
  const windows = panel({ key: "win", primary: true, name: "Windows" }, [{ id: "same", name: "Win" }]);
  const ubuntu = panel({ key: "ubu", environmentId: "U", name: "Ubuntu" }, [
    { id: "same", name: "Ubu", homeSession: "home-u" }, { id: "two", name: "未開封" },
  ]);
  const standalone = panel({ key: "solo", machine: "solo", name: "Solo" }, [{ id: "same", name: "Solo" }]);
  model.panels = [windows, ubuntu, standalone];
  return { windows, ubuntu, standalone };
}

test("group menu requires a reachable pair and a popped-out window keeps its own roster", () => {
  const { windows, ubuntu, standalone } = fleet();
  assert.equal(groupOwner(ubuntu), windows);
  assert.equal(groupAvailable(windows), true);
  ubuntu.offline = true;
  assert.equal(groupAvailable(windows), false);
  standalone.data.bots.push({ id: "two", name: "Two" });
  assert.equal(groupAvailable(windows), true);
  windows.tabs = [{ chat: "first" }, { chat: "closed" }, { chat: "unknown" }];
  windows.data.chats.push({ id: "first", bot: "same" }, { id: "closed", bot: "two", closed: true });
  windows.data.bots.push({ id: "two", name: "Two" });
  assert.deepEqual(groupWindowScope(windows), ["same"]);
  assert.equal(groupAvailable(windows), false);
  assert.deepEqual(groupCandidates(windows, false, [], groupWindowScope(windows)).map((b) => b.id), ["same"]);
});

test("group members use bound hosts and preserve offline seats until explicitly removed", () => {
  const { windows, ubuntu } = fleet();
  const [local, remote, withoutHome, standalone] = groupCandidates(windows);
  assert.equal(remote.id, remoteKey({ environmentId: "U", botId: local.id }));
  assert.equal(withoutHome.chatSessionId, undefined);
  assert.deepEqual(otherBots(windows).map((b) => b.id), [remote.id]);
  assert.deepEqual(groupLocation([local, remote], false), {});
  assert.deepEqual(groupLocation([remote, withoutHome], false), { target: "U" });
  assert.deepEqual(groupLocation([standalone], false), { targetHost: "solo" });
  assert.match(groupPickProblem(windows, standalone, [local], false), /Mods 設定/);
  assert.match(groupPickProblem(windows, local, [standalone], false), /Mods 設定/);
  assert.match(groupPickProblem(ubuntu, groupCandidates(ubuntu, true).find((b) => b.computer === "Windows"), [], true), /同じ実行先/);
  assert.deepEqual(groupRoster([remote, withoutHome], "U", false), { members: ["same", "two"] });
  ubuntu.offline = true;
  const saved = { environmentId: "U", botId: "same", chatSessionId: "home-u", name: "Ubu" };
  const kept = groupCandidates(windows, true, [saved]).find((b) => b.id === remote.id);
  assert.equal(kept.offline, true);
  assert.equal(groupPickProblem(windows, kept, [local, kept], true, [kept.id]), "");
  assert.deepEqual(groupRoster([local, kept], null, false, [saved]),
    { members: ["same"], remoteBots: [{ environmentId: "U", botId: "same", chatSessionId: "home-u" }] });
  assert.deepEqual(groupRoster([local], null, false, [saved]), { members: ["same"], remoteBots: [] });
  assert.deepEqual(groupRoster([local], null, false), { members: ["same"] });
});

test("name search normalizes Unicode and edit comparison respects ordered host-qualified IDs", () => {
  assert.equal(filterGroupName("  E\u0301LODIE  "), filterGroupName("Élodie"));
  assert.notEqual(filterGroupName("D’Art"), filterGroupName("D'Art"));
  const saved = ["same", "remote:U:same"];
  const reordered = orderMembers(saved, ["remote:U:same", "new", "same"]);
  assert.deepEqual(reordered, [...saved, "new"]);
  assert.equal(unchangedGroup("班", saved, " 班 ", reordered), false);
  assert.equal(unchangedGroup("班", saved, " 班 ", saved), true);
  assert.equal(missingGroup("🌍".repeat(32), 63, false, 31), "");
  assert.match(missingGroup("🌍".repeat(33), 2, false), /64/);
  assert.match(missingGroup("句\u0085中", 2, false), /制御文字/);
  assert.match(missingGroup("班", 64, false, 31), /32/);
  assert.match(missingGroup("班", 63, false, 32), /31/);
  assert.equal(suggestGroup(["A", "B", "C", "D"]), "A、B ほか 2 件");
});

const status = (code, rest = {}) => Object.assign(Error(code), { code, ...rest });
const noBudget = () => new Promise(() => {});
function transport(reply, primary = false) {
  const calls = [];
  const panel = { host: { key: primary ? "win" : "ubu", primary }, rpc: { async call(method, params) {
    calls.push({ method, params });
    return reply(method, params);
  } } };
  return { panel, calls };
}

test("remote group creation sends once and checks its answer after 0, 1 and 3 second delays", async () => {
  let attempts = 0;
  const delays = [];
  const lost = status("remote_runtime_unavailable");
  const { panel, calls } = transport((method) => {
    if (method === "room.create" || ++attempts < 3) throw lost;
    return { writeStatus: "accepted", result: { chat: "c", group: { hostId: "local", name: "班" } } };
  });
  const result = await createGroupOnHost(panel, { name: "班" }, {}, {
    sleep(ms) { delays.push(ms); return Promise.resolve(); }, budget: noBudget,
  });
  assert.deepEqual(delays, [0, 1000, 3000]);
  assert.equal(result.group.hostId, "ubu");
  assert.deepEqual(calls.map((r) => r.method), ["room.create", ...Array(3).fill("clientWrite.answer")]);
  const { clientWriteId, clientDeviceId } = calls[0].params;
  assert.ok(clientWriteId && clientDeviceId);
  for (const call of calls.slice(1)) assert.deepEqual(call.params, { method: "room.create", clientWriteId, clientDeviceId });
});

test("group creation distinguishes a refused write, an unknown write and calls not sent", async () => {
  const timing = { sleep: async () => {}, budget: noBudget };
  const lost = status("invalid_runtime_response");
  for (const answer of [{ writeStatus: "refused", message: "版が違います" }, { writeStatus: "unknown" }]) {
    const { panel, calls } = transport((method) => {
      if (method === "room.create") throw lost;
      return answer;
    });
    await assert.rejects(createGroupOnHost(panel, {}, {}, timing),
      (error) => answer.writeStatus === "refused" ? error.message === answer.message : error === lost);
    assert.equal(calls.length, 2);
  }
  const unsent = status("remote_runtime_unavailable", { requestSent: false });
  const direct = transport(() => { throw unsent; });
  await assert.rejects(createGroupOnHost(direct.panel, {}, {}, timing), (error) => error === unsent);
  assert.equal(direct.calls.length, 1);
  const local = transport(() => ({ chat: "local", group: {} }), true);
  assert.equal((await createGroupOnHost(local.panel, { name: "班" }, {}, timing)).group.hostId, "win");
  assert.deepEqual(local.calls, [{ method: "room.create", params: { name: "班" } }]);
});

test("a pending group answer is bounded by one budget and never reissues the create", async () => {
  const lost = status("runtime_timeout");
  let finish;
  const budget = new Promise((resolve) => { finish = resolve; });
  let asks = 0;
  const { panel, calls } = transport((method) => {
    if (method === "room.create") throw lost;
    if (++asks > 2) throw Error("期限後に再照会されました");
    return { writeStatus: "pending" };
  });
  await assert.rejects(createGroupOnHost(panel, {}, {}, {
    sleep: async (ms) => { if (ms === 200) finish(); }, budget: () => budget,
  }), (error) => error === lost);
  assert.equal(calls.filter((c) => c.method === "room.create").length, 1);
  assert.equal(asks, 1);
});

test("group origins distinguish the same host alias and same bot ids in different stores", () => {
  const { windows, ubuntu } = fleet();
  Object.assign(ubuntu.data, { environmentId: "U", root: "/one", groupBindingProtocol: 1 });
  const first = groupCandidates(windows)[1];
  assert.deepEqual(first.origin, { expectedEnvironment: "U", expectedRoot: "/one" });
  ubuntu.data.root = "/two";
  assert.equal(groupCandidates(windows)[1].id, first.id);
  assert.equal(sameGroupOrigin(first.origin, groupOrigin(ubuntu)), false);
  ubuntu.data.root = "/one";
  ubuntu.data.environmentId = "V";
  assert.equal(sameGroupOrigin(first.origin, groupOrigin(ubuntu)), false);
  delete ubuntu.data.groupBindingProtocol;
  assert.equal(groupOrigin(ubuntu), null);
});

test("group response lookup preserves the selected origin and only runs for unmarked transport failure", async () => {
  const args = { expectedEnvironment: "U", expectedRoot: "/one" };
  for (const sent of [true, false, undefined]) {
    const failure = status("remote_runtime_unavailable", sent === undefined ? {} : { requestSent: sent });
    const { panel, calls } = transport((method, params) => {
      if (method === "room.create") throw failure;
      assert.equal(params.expectedEnvironment, args.expectedEnvironment);
      assert.equal(params.expectedRoot, args.expectedRoot);
      return { writeStatus: "unknown" };
    });
    await assert.rejects(createGroupOnHost(panel, args, {}, { sleep: async () => {}, budget: noBudget }),
      (error) => error === failure);
    assert.equal(calls.length, sent === undefined ? 2 : 1);
  }
});

test("registration clears only picks for the old route and does not carry equal bot ids to a new host", async () => {
  const { windows, ubuntu, standalone } = fleet();
  const metadata = (panel, environmentId, root) => Object.assign(panel.data, {
    environmentId, root, groupBindingProtocol: 1,
  });
  metadata(windows, "W", "/win");
  metadata(ubuntu, "U", "/other");
  metadata(standalone, "S", "/solo");
  const [local, remote, , old] = groupCandidates(windows);
  const picked = [local.id, remote.id, old.id];
  const origins = new Map([[remote.id, remote.origin], [old.id, old.origin]]);
  const calls = [];
  const registration = { ...windows, rpc: { async call(method, params) {
    calls.push([method, params]);
    if (method === "servers.list") return { machines: [{ name: "solo", id: "core-s" }], servers: [] };
    if (calls.length === 2) throw Error("切断");
    return { environmentId: "S" };
  } } };
  standalone.host.cli = "herdr-bots";
  await assert.rejects(bindGroupHost(registration, standalone.host, old.origin, groupOrigin(windows)), /切断/);
  assert.deepEqual(picked, [local.id, remote.id, old.id]);
  await bindGroupHost(registration, standalone.host, old.origin, groupOrigin(windows));
  assert.deepEqual(calls[3], ["servers.register", { kind: "existing", machine: "solo", core: "core-s",
    name: "Solo", cli: "herdr-bots", environmentId: "S", remoteRoot: "/solo",
    expectedEnvironment: "W", expectedRoot: "/win" }]);
  assert.deepEqual(clearRegisteredGroupPicks(picked, origins, groupCandidates(windows), standalone.host.key),
    [local.id, remote.id]);
  assert.deepEqual([...origins.keys()], [remote.id]);
  standalone.host.key = "registered";
  standalone.host.environmentId = "S";
  assert.ok(groupCandidates(windows).some((bot) => bot.id === "remote:S:same"));
});

test("settings inventory drops stale root and protocol when a same-id host switches to an older runtime", () => {
  const { windows, ubuntu } = fleet();
  const modern = { environmentId: "U", root: "/first", groupBindingProtocol: 1, bots: ubuntu.data.bots };
  applyGroupInventory(ubuntu.data, modern);
  assert.deepEqual(groupCandidates(windows)[1].origin, { expectedEnvironment: "U", expectedRoot: "/first" });
  applyGroupInventory(ubuntu.data, { environmentId: "U", bots: modern.bots });
  assert.equal(groupOrigin(ubuntu), null);
  assert.equal(groupCandidates(windows)[1].origin, null);
  assert.equal(ubuntu.data.root, null);
  applyGroupInventory(ubuntu.data, { ...modern, root: "/second" });
  assert.deepEqual(groupCandidates(windows)[1].origin, { expectedEnvironment: "U", expectedRoot: "/second" });
});

test("a registry refresh reconciles a lost bind response without discarding other selections", () => {
  const { windows, ubuntu, standalone } = fleet();
  Object.assign(standalone.host, { core: "s", cli: "herdr-bots" });
  applyGroupInventory(standalone.data, { environmentId: "S", root: "/solo", groupBindingProtocol: 1, bots: standalone.data.bots });
  const [local, existing, , old] = groupCandidates(windows);
  const picked = [local.id, existing.id, old.id];
  const origins = new Map([[old.id, old.origin]]);
  const previous = [windows.host, ubuntu.host, standalone.host];
  const binding = { enabled: true, machine: "solo", core: "s", cli: "herdr-bots", environmentId: "S" };
  for (const rows of [[], [{ ...binding, enabled: false }], [{ ...binding, environmentId: "other" }]])
    assert.deepEqual(reconcileRegisteredGroupPicks(picked, origins, previous, rows), picked);
  assert.deepEqual(reconcileRegisteredGroupPicks(picked, origins, previous, [binding]), [local.id, existing.id]);
  assert.equal(origins.has(old.id), false);
});
