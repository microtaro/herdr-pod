import { test } from "node:test";
import assert from "node:assert/strict";
import { confirmedMessage, consultationBots, localQuestion, partnerCode, reviewMessage } from "../../mods/bots/lan-review.js";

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
