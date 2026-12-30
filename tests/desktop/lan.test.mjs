import { test } from "node:test";
import assert from "node:assert/strict";
import { lanNotice, lanContact } from "../../mods/bots/notifications.js";
import {
  addressedBot,
  decisionParams,
  shareChange,
  confirmedMessage,
  consultationBots,
  localQuestion,
  partnerCode,
  reviewMessage,
} from "../../mods/bots/lan-review.js";

const contact = { id: "a", name: "同僚", public: "k".repeat(43), enabled: true };
const mail = { contact: "a", id: "m", incoming: true, body: "相手からの依頼", answer: "非公開の回答" };
const bot = { id: "b" };

test("manual requests and replies require no bot and only send the confirmed text", () => {
  const bots = [bot, { id: "p", paused: true }, { id: "a", archived: true }];
  assert.deepEqual(consultationBots({ bots: [] }), []);
  assert.deepEqual(consultationBots({ bots, features: { bots: false } }), []);
  assert.deepEqual(consultationBots({ bots }), [bot]);
  const body = "手書きで確認しました。";
  for (const original of [null, mail]) {
    const review = reviewMessage(contact, original, body);
    assert.deepEqual(confirmedMessage(review, contact), {
      contact: contact.id,
      reply: original?.id || "",
      body,
    });
  }
  assert.throws(() => localQuestion(contact, mail, null, body));
});

test("only the owner's question enters the local chat", () => {
  assert.deepEqual(localQuestion(contact, mail, bot, "自分の質問"), {
    contact: "a",
    id: "m",
    bot: "b",
    prompt: "自分の質問",
  });
  for (const change of [{ chat: "c" }, { incoming: false }, { contact: "other" }])
    assert.throws(() => localQuestion(contact, { ...mail, ...change }, bot, "自分の質問"));
  for (const actor of [null, { ...bot, paused: true }, { ...bot, archived: true }])
    assert.throws(() => localQuestion(contact, mail, actor, "自分の質問"));
  assert.throws(() => localQuestion(contact, mail, bot, " \n"));
});

test("review holds the exact reply and refuses a changed recipient", () => {
  const current = { ...contact };
  const body = "  送ってよい範囲\nだけです。";
  const preview = reviewMessage(current, mail, body);
  mail.answer = "新しい回答";
  assert.deepEqual(confirmedMessage(preview, current), { contact: "a", reply: "m", body });
  for (const change of [{ id: "b" }, { public: "x" }, { name: "変更" }, { enabled: false }])
    assert.throws(() => confirmedMessage(preview, { ...current, ...change }));
  current.name = "別の人";
  assert.throws(() => confirmedMessage(preview, current));
  assert.throws(() => reviewMessage(contact, { ...mail, incoming: false }, body));
  assert.throws(() => reviewMessage(contact, { ...mail, contact: "other" }, body));
  assert.throws(() => reviewMessage({ ...contact, enabled: false }, null, body));
});

test("outbound limits count bytes including Unicode rather than glyphs", () => {
  const body = "朝".repeat(2730) + "%+";
  assert.equal(Buffer.byteLength(body), 8192);
  assert.deepEqual(reviewMessage(contact, null, body).params, { contact: "a", reply: "", body });
  for (const invalid of ["", "\n", body + "!", "🍵".repeat(2049)])
    assert.throws(() => reviewMessage(contact, null, invalid));
});

test("only public codes provide the contact key and optional address", () => {
  const code = "pod-lan1." + contact.public + "@";
  for (const address of ["", "127.0.0.1:2222"])
    assert.deepEqual(partnerCode(" " + code + address + "\n"), { key: contact.public, address });
  for (const input of ["", "pod-lan1.k@", code + "https://invalid", code + "user:pass", code + "1\n2"])
    assert.throws(() => partnerCode(input));
});

test("a directed preview never silently becomes mail for a person or a renamed bot", () => {
  const target = { id: "route", name: "Sora" };
  const peer = { ...contact, targets: [target] };
  const review = reviewMessage(peer, null, "  依頼 \n", target);
  assert.deepEqual(confirmedMessage(review, peer), {
    contact: "a",
    reply: "",
    body: "  依頼 \n",
    recipient: "route",
    recipientName: "Sora",
  });
  assert.throws(() => reviewMessage(peer, mail, "返信", target));
  for (const targets of [[], undefined, [{ id: "other", name: "Sora" }], [{ ...target, name: "Aoi" }]]) {
    assert.throws(() => reviewMessage({ ...peer, targets }, null, "確認", target));
    assert.throws(() => confirmedMessage(review, { ...peer, targets }));
  }
  target.name = "Aoi";
  assert.throws(() => confirmedMessage(review, peer));
  assert.equal(review.params.recipientName, "Sora");
});

test("sharing and accepting use the displayed peer and the exact local bot", () => {
  const b = { ...bot, name: "Sora", available: true };
  const review = { name: contact.name, key: contact.public };
  const peer = { ...contact, shares: [{ recipient: "link", bot: "b" }] };
  const request = { ...mail, recipient: "link", decision: "pending", state: "unread" };
  const other = { ...b, id: "wrong" };
  assert.equal(shareChange(contact, b, true).enabled, true);
  assert.throws(() => shareChange(contact, { ...b, available: false }, true));
  assert.throws(() => shareChange(peer, b, true));
  assert.equal(shareChange(peer, { ...b, available: false }, false).recipient, "link");
  assert.throws(() => shareChange(contact, b, false));
  assert.throws(() => localQuestion(peer, request, b, "相談"));
  assert.throws(() => reviewMessage(peer, request, "先に返信"));
  assert.equal(addressedBot(peer, request, [other, b]), b);
  assert.equal(addressedBot(contact, request, [b]), undefined);
  const consent = decisionParams(peer, request, b, true);
  const params = { contact: "a", review, id: "m", recipient: "link", body: mail.body, confirmed: true };
  assert.deepEqual(consent, { ...params, bot: b.id, name: b.name });
  assert.deepEqual(decisionParams(peer, request, undefined, false), params);
  for (const actor of [undefined, other, { ...b, available: false }])
    assert.throws(() => decisionParams(peer, request, actor, true));
  for (const change of [
    { decision: "accepted" },
    { state: "read" },
    { incoming: false },
    { contact: "someone" },
    { chat: "already" },
  ])
    assert.throws(() => decisionParams(peer, { ...request, ...change }, b, true));
  assert.throws(() => decisionParams({ ...peer, enabled: false }, request, b, false));
  request.body = "changed";
  assert.equal(consent.body, mail.body);
});

test("only new unread mail raises an actionable notice without text or key", () => {
  const id = "abcdef12".repeat(4);
  const latest = { ...mail, contact: id, seq: 18, sender: "同僚", recipient: "Sora", key: contact.public };
  const lan = { unread: 2, latest };
  const n = lanNotice(lan, 17);
  assert.match(n.title, /同僚/);
  assert.match(n.body, /Sora/);
  assert.equal(lanContact(n.action.name.slice("bots.".length)), id);
  for (const secret of [mail.body, mail.answer, contact.public])
    assert.ok(!JSON.stringify(n).includes(secret));
  for (const prev of [18, 19]) assert.equal(lanNotice(lan, prev), null);
  assert.equal(lanNotice(null), null);
  assert.equal(lanNotice({ ...lan, unread: 0 }), null);
  assert.equal(lanNotice({ ...lan, latest: { ...latest, contact: "unexpected" } }), null);
  assert.equal(lanContact("unrelated"), undefined);
  assert.match(lanNotice({ ...lan, latest: { ...latest, recipient: null } }).body, /あなた宛て/);
});
