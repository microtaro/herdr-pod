import { test } from "node:test";
import assert from "node:assert/strict";
import { introPlan, syncWorkIntro, workRow, workTopic } from "../../mods/bots/work-intro.js";
import { changeControl } from "../../mods/bots/setting-changes.js";

function host(key, workIntro, bots = [{id: "a"}]) {
  const calls = [];
  return { ready: true, host: {key}, calls, data: {
    workIntro, environmentId: key, root: "/"+key, bots,
  }, rpc: { async call(op, args) {
    calls.push([op, args]);
    return { workIntro: args.workIntro };
  } } };
}
function run(fleet, close = false) {
  let job;
  syncWorkIntro(fleet, { spawn(fn) { job = fn({ notify() {} }); } }, close);
  return job;
}

test("the first computer still opens its settings after others take the card over", async () => {
  const win = host("win", []), linux = host("linux", "card");
  const fleet = { panels: [win, linux] };
  await run(fleet);
  assert.equal(introPlan(fleet).source.p, linux);
  assert.deepEqual(win.calls, [["mods.workIntro", {
    expectedRoot: "/win", expectedEnvironment: "win", workIntro: "card",
  }]]);
  assert.equal(linux.calls.length, 0);
  await run(fleet, true);
  assert.equal(introPlan(fleet).card, false);
  for (const p of fleet.panels) assert.deepEqual(p.data.workIntro, ["codeWork", "questions"]);
  assert.equal(run(fleet), undefined);
});

test("a told topic cancels pending cards, both topics merge, old and inactive hosts are skipped", async () => {
  const a = host("a", "card"), b = host("b", ["questions"]), c = host("c", ["codeWork"]);
  const hidden = [host("old"), host("unknown", ["bogus"]), host("offline", []), host("off", []), host("moved", [])];
  hidden[2].offline = true;
  hidden[3].data.features = { bots: false };
  hidden[4].host.environmentId = "elsewhere";
  const fleet = { panels: [a, b, ...hidden] };
  await run(fleet);
  assert.deepEqual(a.data.workIntro, ["questions"]);
  fleet.panels.push(c);
  await run(fleet);
  for (const p of [a,b,c]) assert.deepEqual(p.data.workIntro, ["codeWork", "questions"]);
  for (const p of hidden) assert.equal(p.calls.length, 0);
});

test("no card opens settings for a host without its own bot", () => {
  for (const bots of [[], [{shareViewer:true}]]) {
    const fleet = { panels: [host("one", "card", bots), host("two", "card")] };
    assert.equal(introPlan(fleet).source.p.host.key, "two");
  }
});

test("closing while propagation is in flight also marks the new host as told", async () => {
  const a = host("a", []), b = host("b", "card"), fleet = { panels: [a,b] };
  const job = run(fleet);
  assert.equal(run(fleet, true), undefined);
  await job;
  assert.equal(a.calls.length, 2);
  assert.equal(b.calls.length, 1);
  assert.equal(introPlan(fleet).card, false);
});

test("failed propagation is retried on next launch, never on each repaint", async () => {
  const a = host("a", []), b = host("b", ["questions"]), fleet = { panels: [a,b] };
  let count = 0;
  a.rpc.call = async () => { count++; throw Error("off"); };
  await run(fleet);
  assert.equal(run(fleet), undefined);
  assert.equal(count, 1);
  await run({panels:fleet.panels});
  assert.equal(count, 2);
});

test("an old reply cannot write through a changed host binding", async () => {
  const a = host("a", []), b = host("b", ["questions"]), fleet = { panels: [a,b] };
  const job = run(fleet);
  a.host.environmentId = "elsewhere";
  await job;
  assert.deepEqual(a.data.workIntro, []);
  assert.equal(a.calls.length, 1);
});

test("only the two settings links resolve, and only explicit bot choices override their host", () => {
  assert.equal(workTopic("bot-settings:questions"), "questions");
  assert.equal(workTopic("bot-settings:code-work"), "codeWork");
  for (const bad of ["bot-settings:code-work?x=1", "https://a/bot-settings:questions", "", "bot-settings:other"])
    assert.equal(workTopic(bad), null);
  const defaults = {codeWork:"self", questions:"chat"};
  for (const [key, yes] of [["codeWork","workers"],["questions","needs-you"]]) {
    const inherited = workRow(key, {[key]:null}, defaults);
    assert.equal(inherited.own, false);
    assert.equal(inherited.checked, false);
    assert.equal(inherited.next, yes);
    assert.equal(workRow(key, {[key]:yes}, defaults).checked, true);
    assert.equal(workRow(key, {[key]:defaults[key]}, defaults).own, true);
  }
});

test("switches immediately save just the choice, accept a reset, and preserve their value on failure", async () => {
  let active, fail = false;
  const calls = [];
  const cx = { spawn(fn) { active = fn({notify(){}}); } };
  const v = {
    mode: "edit", inputs: {}, initialSchedule: {}, controlQueue:{pending:{}}, reload(){},
    profile: {id:"A", revision:1}, data:{root:"x", environmentId:"abc"},
    rpc:{async call(op,args) {
      calls.push([op,args.updates,args.revision]);
      if (fail) throw Error("conflict");
      return {bot:"A",revision:args.revision+1};
    }},
  };
  for (const codeWork of ["self",null]) {
    changeControl(v,cx,{codeWork});
    await active;
    assert.equal(v.profile.codeWork,codeWork);
    assert.equal(v.codeWork,codeWork);
  }
  fail = true;
  changeControl(v,cx,{codeWork:"workers"});
  await active;
  assert.match(v.error,/conflict/);
  assert.equal(v.codeWork,null);
  assert.deepEqual(calls, [["bot.controls",{codeWork:"self"},1],["bot.controls",{codeWork:null},2],
    ["bot.controls",{codeWork:"workers"},3]]);
});
