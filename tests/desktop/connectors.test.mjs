import test from "node:test";
import assert from "node:assert/strict";
import { accountGroups, candidates, connectorSummary, linkRequest, nativeGitHub, providers } from "../../mods/bots/connector-catalog.js";

const sample = { mod: "pod-signal", name: "Signal", description: "チームへの通知" };

test("settings show one account across hosts while keeping default bot choices on their own host", () => {
  const panel = (host, userId, linked, offline = false) => ({
    host, ready: true, offline,
    data: {
      accounts: [{ userId, login: "same-name" }],
      bots: [{id: "a"}, {id: "b"}],
      links: [
        { mod: "github", userId, botId: linked, total: 2 },
        { mod: "github", userId: "other", botId: "a" },
        { mod: sample.mod, botId: "b" },
      ],
    },
  });
  const hosts = [panel("one", "42", "a"), panel("two", "42", "b"), panel("three", "43", "b"),
    panel("offline", "42", "a", true), { ready: false }];
  const groups = accountGroups(hosts);
  assert.deepEqual(groups.map(g => g.map(r => [r.panel.host, r.candidates.map(b => b.id)])),
    [[["one", ["a"]], ["two", ["b"]]], [["three", ["b"]]]]);
  assert.equal(groups[0][1].panel, hosts[1]);
});

test("host connector summary keeps unused services, missing mods and detached accounts distinct", () => {
  const all = providers([sample]);
  const summary = connectorSummary(all, [
    { mod: "github", total: 2, errors: 1 }, { mod: "github", total: 1, errors: 0 },
    { mod: "gone", total: 3, errors: 0 },
  ]);
  assert.deepEqual(summary.map(p => [p.mod, p.total, p.errors, p.registered]),
    [["github", 3, 1, true], [sample.mod, 0, 0, true], ["gone", 3, 0, false]]);
  assert.deepEqual(connectorSummary(all, []).map(p => p.total), [0, 0]);
  assert.equal(all[0].total, undefined);
});

test("a provider adds one catalog entry and cannot replace the built-in connector", () => {
  for (const value of [null, {}, 1, []]) assert.deepEqual(providers(value), [nativeGitHub]);
  const entries = providers([null, ...["../bad", "github", "bots", "pod-side", "bad.mod", "Bad"]
    .map(mod => ({ ...sample, mod })), { ...sample, command: "ignored" }, sample]);
  assert.deepEqual(entries, [nativeGitHub, sample]);
  assert.deepEqual(candidates(entries, "mod", "チーム"), [sample]);
  assert.deepEqual(candidates(entries, "builtin", "gitHUB"), [nativeGitHub]);
  assert.deepEqual(candidates(entries, "all", "POD-"), [sample]);
  assert.deepEqual(candidates(entries, "mod", "github"), []);
});

test("a setup response cannot select another bot, host, provider or arbitrary command", () => {
  const offer = { externalId: "team-12", label: "確認用", mod: "github", botId: "other",
    host: "other", token: "discarded", action: "send", body: "discarded" };
  assert.deepEqual(linkRequest("first", sample.mod, offer),
    { botId: "first", mod: sample.mod, externalId: "team-12", label: "確認用" });
  for (const extra of [{ label: " " }, { label: "a\nb" }, { label: "a".repeat(65) },
    { externalId: "../app" }, { externalId: "https://example.org/private" }, { externalId: null }])
    assert.equal(linkRequest("first", sample.mod, { ...offer, ...extra }), null);
  assert.equal(linkRequest("first", sample.mod, null), null);
});
