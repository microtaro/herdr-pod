import { test } from "node:test";
import assert from "node:assert/strict";
import { GroupTranscripts, groupPeerLine, groupMessageId, sendAgainTarget, unaskedGroupPost } from "../../mods/bots/model.js";

test("Send again is bound to a proven unspent attempt in this conversation", () => {
  const card = { execution: 2, notStarted: 1, resent: 0 };
  const row = { chat: "c", id: 100, delivery: "failed" };
  assert.equal(sendAgainTarget(row), null);
  assert.deepEqual(sendAgainTarget({ ...row, runCard: card }), { sessionId: "c", runId: "2" });
  for (const change of [{ notStarted: 0 }, { resent: 1 }, { execution: null }])
    assert.equal(sendAgainTarget({ ...row, runCard: { ...card, ...change } }), null);
  assert.equal(sendAgainTarget({ ...row, runCard: card, delivery: "running" }), null);
});

test("a note belongs to the room, even though its history uses the first bot's chat", () => {
  const note = { role: "owner", purpose: "note", delivery: "saved", chat: "first-seat" };
  assert.equal(unaskedGroupPost(note), true);
  assert.equal(unaskedGroupPost({ ...note, role: "notice" }), false);
  for (const delivery of ["queued", "running", "failed", "sent"]) {
    assert.equal(unaskedGroupPost({ role: "owner", chat: note.chat, delivery }), false);
  }
});

test("a new group post gets its own UUID", () => {
  const ids = new Set(Array.from({length: 128}, groupMessageId));
  assert.equal(ids.size,128);
  for (const id of ids) assert.match(id, /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/);
});

test("peer lines use the stored speaker and target, independent of the current roster", () => {
  const peer = { author: {kind:"bot",name:"甲"}, turns: [{botName:"乙"}] };
  assert.equal(groupPeerLine({ ...peer, requester: {name:"甲"} }), "甲 が 乙 に質問しました");
  assert.equal(groupPeerLine({ ...peer, requester: {name:"甲",told:true} }), "甲 が 乙 に伝えました");
  assert.equal(groupPeerLine({ ...peer, answeredBy: {name:"丙"} }), "甲 が 丙 の返信を読みました");
  assert.equal(groupPeerLine({ ...peer, fromItems:true }), "甲 が項目の更新を読みました");
  assert.equal(groupPeerLine(peer), "甲 がフォローアップしました");
});

const data = { root: "C:\\記録", revision: "a", messages: [{ id: 41, body: "最新" }] };
const group = { id: "room" };
const thread = { id: "topic", main: group.id };

test("a room, a thread and a different data directory cannot share a transcript", () => {
  const cache = new GroupTranscripts();
  cache.remember(data, group);
  assert.deepEqual(cache.read(data, thread), []);
  assert.deepEqual(cache.read(data, { ...group, archived: 1 }), []);
  assert.deepEqual(cache.read(data, null), []);
  assert.deepEqual(cache.read({ ...data, root: "別" }, group), []);
  cache.remember({ ...data, messages: [{ id: 42 }] }, thread);
  assert.deepEqual(cache.read(data, { ...thread, main: "other" }), []);
  assert.deepEqual(cache.read(data, thread), [{ id: 42 }]);
  assert.deepEqual(cache.read(data, group), data.messages);
});

test("earlier pages do not replace the last page, and changes invalidate it", () => {
  const cache = new GroupTranscripts();
  cache.remember(data, group, 0);
  cache.remember({ ...data, messages: [{ id: 1 }] }, group, 41);
  assert.deepEqual(cache.read(data, group), data.messages);
  assert.deepEqual(cache.read({ ...data, revision: "b" }, group), []);
  cache.remember({ ...data, messages: [] }, group);
  assert.deepEqual(cache.read(data, group), []);
  cache.remember(data, group);
  cache.clear();
  assert.deepEqual(cache.read(data, group), []);
});

test("reading a room keeps it among the sixteen most recent rooms", () => {
  const cache = new GroupTranscripts();
  for (let id = 1; id <= 16; id++) cache.remember(data, { id });
  assert.deepEqual(cache.read(data, { id: 1 }), data.messages);
  cache.remember(data, { id: 17 });
  assert.deepEqual(cache.read(data, { id: 1 }), data.messages);
  assert.deepEqual(cache.read(data, { id: 2 }), []);
  assert.deepEqual(cache.read(data, { id: 17 }), data.messages);
});

test("room updates preserve other histories and streams across merged changes", () => {
  const cache = new GroupTranscripts();
  const a = { id: "a", room: group.id }, b = { id: "b", room: thread.id };
  const state = { ...data, chats: [a, b], rooms: [group, thread], streams: [{chat:"a"}, {chat:"b"}] };
  cache.remember(state, group);
  cache.remember({ ...state, messages: [{ id: 42 }] }, thread);
  const next = cache.merge(state, { revision: "b", changedRooms: [thread.id],
    rooms: [{ ...thread, title: "更新" }], chats: [{ ...b, latest: 43 }], streams: [] });
  assert.equal(next.messages, state.messages);
  assert.equal(next.chats[1].latest, 43);
  assert.equal(next.rooms[1].title, "更新");
  assert.deepEqual(next.streams, [{chat:"a"}]);
  assert.deepEqual(cache.read(next, thread), []);
  assert.equal(cache.read(next, group), state.messages);
  const last = cache.merge(next, { revision: "c", changedRooms: [group.id, thread.id],
    rooms: [group, thread], chats: [a, b], messages: [{ id: 44 }], streams: [{chat:"b"}] });
  assert.deepEqual(last.messages, [{ id: 44 }]);
  assert.deepEqual(cache.read(last, group), []);
  assert.deepEqual(last.streams, [{chat:"b"}]);
});

import { roomTimeline, answerRevision } from "../../mods/bots/room-timeline.js";

test("a moved reply keeps its link to the public question outside the loaded page", () => {
  const reply = { id: 91, role: "agent", reply_to: 72, root: 4, body: "返答", sourceQuote: { id: 4, text: "最初" } };
  const question = { id: 4, role: "owner", body: "最初", copies: [{ id: 72 }] };
  assert.deepEqual(roomTimeline([reply])[0].quote, { id: 4, text: "最初" });
  const joined = roomTimeline([question, { id: 5, role: "owner", body: "途中" }, reply]);
  assert.equal(joined.at(-1).quote.id, question.id);
  assert.equal(joined.at(-1).answers, question.id);
  assert.equal(roomTimeline([question, reply]).at(-1).quote, null);
});

test("a moved reply to a bot keeps the public bot answer as its quote across loaded pages", () => {
  const body = "@東 確認してください";
  const question = { id: 5, role: "agent", turnId: "leader-answer", body, reply_to: 4, root: 4 };
  const quote = { id: question.id, text: body, name: "統括" };
  const incoming = { id: 90, role: "agent", reply_to: 7, root: 4, body: "返答", sourceQuote: quote,
    serves: { id: "person", text: body, from: { operationId: question.turnId } } };
  const oldest = [{ id: 4, role: "owner", body: "調査" }, question,
    { id: 7, role: "notice", roomLine: { author: { name: "東" } }, body: "通知" }];
  const recent = Array.from({ length: 82 }, (_, offset) => ({ id: 8 + offset, role: "owner", body: "他の投稿" }));
  for (const rows of [[incoming], [...recent, incoming], [...oldest, ...recent, incoming]]) {
    assert.deepEqual(roomTimeline(rows).at(-1).quote, quote);
  }
  assert.equal(roomTimeline([...oldest, ...recent, { ...incoming, sourceQuote: null }]).at(-1).quote, undefined);
});

test("late replies land once beside the post seen at receipt, with a link to the question", () => {
  const a = { requestId: "r", answerAfter: 3, answeredAt: 50, reply: { text: "42" } };
  const first = { id: 1, role: "owner", body: "元の質問", remoteAsks: [a], copies: [{ id: 2 }] };
  const later = { id: 3, role: "owner", body: "次の質問" };
  const local = { id: 4, role: "agent", reply_to: 2, created: 60 };
  const messages = [first, later, local];
  const rows = roomTimeline(messages);
  assert.deepEqual(
    rows.map((m) => m.id),
    [1, 3, "reply-r", 4],
  );
  assert.deepEqual(rows[2].quote, { id: 1, text: first.body });
  assert.equal(rows[3].quote, null);
  assert.equal(rows[3].answers, 1);
  assert.equal(roomTimeline([first]).length, 1);
  const next = roomTimeline([{ ...later, priorAnswers: [{ id: first.id, text: first.body, ask: a }] }]);
  assert.deepEqual(next[1].quote, rows[2].quote);
  assert.equal(next[1].peerAnswer.reply.text, "42");
  assert.equal(answerRevision(messages), answerRevision(next));
  assert.notEqual(answerRevision(messages), answerRevision([later]));
  assert.deepEqual(
    messages.map((m) => m.id),
    [1, 3, 4],
  );
});
test("only the first delayed answer in a run quotes the question, and adjacent answers do not", () => {
  const msg = {
    id: 7,
    role: "owner",
    body: "質問",
    remoteAsks: [4, 2].map((n) => ({
      requestId: String(n),
      answeredAt: n,
      answerAfter: 7,
      reply: { text: String(n) },
    })),
  };
  const rows = roomTimeline([msg]);
  assert.deepEqual(
    rows.map((r) => r.id),
    [7, "reply-2", "reply-4"],
  );
  assert.equal(
    rows.some((r) => r.quote),
    false,
  );
  const m = roomTimeline([msg, { id: 9, role: "owner" }, { id: 10, role: "agent", reply_to: 7 }]);
  assert.equal(m.at(-1).quote.id, 7);
});

import { excerpt, firstQuoteLine, splitReply, withReply } from "../../mods/bots/reply.js";
import { ChatDrafts, draftKey } from "../../mods/bots/chat-draft.js";
import { MachineRuntime } from "../../mods/bots/fleet.js";
import { cancelConfirmation } from "../../mods/bots/confirmation.js";
import {
  assistantActionRows, codeForSelection, composerReceivesText, copyResponse, individualSendOrigin,
  quoteSelection, showMessageActions, sideQuestion, confirmForkRun, importPlanAction, submitChatDraft,
} from "../../mods/bots/transcript-actions.js";

test("completed response actions follow the last ordinary response of each turn", () => {
  const answer = { role: "agent", body: "答え", delivery: "saved", chat: "a" };
  const messages = [
    { ...answer, id: 2, reply_to: 1 },
    { ...answer, id: 3, reply_to: 1, purpose: "narration" },
    { ...answer, id: 4, reply_to: 1 },
    { ...answer, id: 5, reply_to: 1, card: { text: "status" } },
    { ...answer, id: 6, chat: "b", reply_to: 1 },
    { role: "owner", id: 7, chat: "a", delivery: "running" },
    { ...answer, id: 8, reply_to: 7 },
    { ...answer, id: 9, body: "", attachments: "[]" },
    { ...answer, id: 10, body: "", attachments: '["preview.png"]' },
    { ...answer, id: 11, role: "notice" },
  ];
  assert.deepEqual([...assistantActionRows(messages)].sort((a, b) => a - b), [4, 6, 10]);
});

test("response copy strips only whole visual directives outside code", () => {
  const visual = '::orca-visual{file="chart.html"}';
  const hook = '::orca-webhook{hook="wh_ABCDef0123456789"}';
  const malformed = '::orca-visual{file="../index.html"}';
  const fenced = ["~~~example", visual, "~~~", "", malformed].join("\n");
  assert.equal(copyResponse(["先頭", "", visual, "", hook, "", fenced].join("\n")), "先頭\n\n" + fenced);
  assert.equal(copyResponse("  " + malformed), "  " + malformed);
  assert.equal(copyResponse("文字\n" + visual + "\n次"), "文字\n次");
  assert.equal(copyResponse(visual), "");
  const code = "説明\n~~~js\nconst 座標 = 0;\n\n~~~\n";
  const start = code.indexOf("const");
  assert.equal(codeForSelection(code, { start, end: start + 5 }), "const 座標 = 0;\n");
  assert.equal(codeForSelection(code, { start: 0, end: 1 }), "");
});

test("reply excerpts strip prior quotes and list fences without losing code indentation", () => {
  const reply = { name: "Bot", id: 71, text: "前の回答\n第二行" };
  const words = ["- ~~~md", "  # コード", "  ~~~", "# 見出し", "> 本文"].join("\n");
  const sent = withReply(reply, words);
  assert.equal(splitReply(sent).text, words);
  assert.equal(firstQuoteLine(splitReply(sent).quote), "前の回答");
  assert.equal(excerpt(sent), "  # コード\n見出し\n本文");
  assert.equal(excerpt("1. ~~~\n   - code\n   ~~~\n- 普通"), "   - code\n普通");
  assert.equal(excerpt("- list\n  ~~~\n  # code\n# heading"), "list\n  # code\nheading");
  assert.equal(excerpt("- first\n  - nested\n    ~~~\n    # code\n  # heading"), "first\nnested\n    # code\nheading");
  assert.equal(excerpt("- list\n\t~~~\n\t# code\n\t~~~\n# heading"), "list\n\t# code\nheading");
  assert.equal(excerpt("traceback\n    ~~~~^^\n# heading"), "traceback\n    ~~~~^^\nheading");
  assert.equal(excerpt("paragraph\n2. no break\n  ~~~\n# code\n~~~"), "paragraph\n2. no break\n# code");
  assert.equal(excerpt("🐋".repeat(500)), "🐋".repeat(500));
  assert.equal(excerpt("🐋".repeat(501)), "🐋".repeat(499) + "…");
});

test("a side submission clears only its unmodified command and retains the reply", () => {
  const entries = new Map();
  const storage = {
    getItem: (key) => entries.get(key),
    setItem: (key, value) => entries.set(key, value),
    removeItem: (key) => entries.delete(key),
  };
  const a = new ChatDrafts(storage);
  const b = new ChatDrafts(storage);
  const key = "original";
  const reply = { id: 5, name: "Bot", text: "previous" };
  for (const command of ["/side 質問", "/btw"]) {
    a.open(key);
    a.update({ body: command, reply });
    assert.equal(a.commandSent(key, a.state), true);
    assert.equal(b.open(key), "");
    assert.deepEqual(b.state.reply, reply);
    assert.match(withReply(b.state.reply, "通常文"), /previous\n\n通常文$/);
  }
  a.edit("/side A");
  const sent = a.state;
  b.open(key);
  b.update({ reply: { ...reply, id: 6 } });
  assert.equal(a.commandSent(key, sent), false);
  assert.equal(b.open(key), "/side A");
  assert.equal(b.state.reply.id, 6);
});

test("old reply controls appear on interaction and only visible writable composers receive text", () => {
  assert.equal(showMessageActions({ owner: false }), false);
  for (const state of ["active", "latest", "forking", "copied"])
    assert.equal(showMessageActions({ owner: false, [state]: true }), true);
  assert.equal(showMessageActions({ owner: true, forking: true }), false);
  const view = { cid: "a", chat: { id: "a" }, drafts: { key: "draft" }, bot: {}, data: {} };
  for (const mode of ["home", "edit", "connectors"]) {
    assert.equal(composerReceivesText({ ...view, mode }, true), true);
    assert.equal(composerReceivesText({ ...view, mode }, false), false);
  }
  assert.equal(composerReceivesText({ ...view, confirm: {} }, true), false);
  assert.equal(composerReceivesText({ ...view, chat: { closed: true } }, true), false);
  assert.equal(composerReceivesText({ ...view, bot: { paused: true } }, true), false);
  const pending = { ...view, data: { approvals: [{ id: "request-1", chat: "a" }] } };
  assert.equal(composerReceivesText(pending, true), false);
  assert.equal(composerReceivesText({ ...pending, foldedRequest: "request-1" }, true), true);
  assert.deepEqual(individualSendOrigin({}, { root: "a", environmentId: "one" }),
    { expectedRoot: "a", expectedEnvironment: "one" });
  assert.equal(individualSendOrigin({ machine: "unknown" }, { root: "a" }), null);
  assert.equal(individualSendOrigin({ environmentId: "a" }, { environmentId: "b", root: "same" }), null);
  assert.equal(individualSendOrigin({}, { root: "same" }), null);
});

test("a rejected machine reply and import keep the draft and selection with the displayed host", async () => {
  const entries = new Map();
  const drafts = new ChatDrafts({
    getItem: (key) => entries.get(key),
    setItem: (key, value) => entries.set(key, value),
    removeItem: (key) => entries.delete(key),
  });
  const calls = [];
  const host = { key: "host", machine: "demo", cli: "herdr-bots" };
  const m = { chat: "same", id: 77, card: { botImportPlan: { items: [{ what: "A" }, { what: "B" }] } } };
  const data = { environmentId: "a", root: "/data", messages: [m] };
  const key = draftKey(host, data, { id: m.chat });
  drafts.open(key);
  const reply = { id: 12, name: "Bot", text: "元の文" };
  let raw = "原稿", available = false, pending;
  drafts.update({ body: raw, reply });
  const rpc = new MachineRuntime({ async call(method, params) {
    calls.push([method, params]);
    if (!available) throw Error("旧版の実行先");
    return { message: 1 };
  } }, host);
  const v = { cid: m.chat, drafts, data, host, sidebarScope: "a",
    inputs: { message: { value: () => raw, set_value: (s) => { raw = s; } } },
    request(_, op, params, after) { pending = rpc.call(op, params).then(after); } };
  const send = () => submitChatDraft(v, {}, { ...individualSendOrigin(host, data), chat: m.chat,
    body: withReply(reply, raw) }, key, drafts.state, raw, false);
  send();
  await assert.rejects(pending, /旧版/);
  assert.equal(raw, "原稿");
  assert.equal(drafts.open(key), raw);
  assert.deepEqual(drafts.state.reply, reply);
  const action = importPlanAction(v, m);
  action.skip[1] = true;
  action.send({});
  await assert.rejects(pending, /旧版/);
  assert.equal(importPlanAction(v, m).skip[1], true);
  v.sidebarScope = "b";
  assert.equal(importPlanAction(v, m).skip[1], undefined);
  action.send({});
  assert.equal(calls.length, 2);
  for (const [method, frame] of calls) {
    assert.equal(method, "machine.callChecked");
    assert.equal(frame.request.method, "chat.sendChecked");
    assert.equal(frame.request.params.expectedEnvironment, "a");
    assert.equal(frame.request.params.expectedRoot, "/data");
  }
  assert.match(calls[0][1].request.params.body, /元の文\n\n原稿$/);
  assert.match(calls[1][1].request.params.body, /除外してください。\nB$/);
  v.sidebarScope = "a";
  available = true;
  action.send({});
  await pending;
  assert.equal(importPlanAction(v, m).skip[1], undefined);
  assert.equal(drafts.read(key), raw);
  send();
  await pending;
  assert.equal(raw, "");
  assert.equal(drafts.read(key), "");
});

test("only an explicit confirmation in the same fork transfers the selected Run", () => {
  const fork = { scope: "a", source: "old", runs: ["5", "6"] };
  const calls = [], cx = { notify() {} };
  const v = { cid: "new", sidebarScope: "a", active: true, host: {}, data: { root: "/data", environmentId: "one" },
    branchNotices: new Map([["new", fork]]), editorFocus: { focus() {} },
    request(_, method, params, after) { calls.push([method, params]); after(); } };
  const open = () => confirmForkRun(v, cx, fork, "new", "5");
  open();
  assert.match(v.confirm.message, /#5/);
  assert.equal(cancelConfirmation(v), true);
  open();
  v.sidebarScope = "b";
  v.confirm.save(cx);
  cancelConfirmation(v);
  assert.deepEqual(calls, []);
  v.sidebarScope = "a";
  open();
  v.confirm.save(cx);
  assert.deepEqual(calls, [["chat.useForkRun", { id: "5", source: "old", chat: "new",
    expectedEnvironment: "one", expectedRoot: "/data" }]]);
  assert.deepEqual(fork.runs, ["6"]);
});

test("side drafts keep quote blocks, distinguish empty commands and reject lookalikes", () => {
  const quoted = quoteSelection("  first\r\n\u2028 second  ");
  assert.equal(quoted, "> first\n>\n>  second\n\n");
  assert.equal(sideQuestion(quoted + "/BtW  why?"), "> first\n>\n>  second\n\nwhy?");
  assert.equal(sideQuestion("> a\n\n\n> b\n\n/side"), "> a\n\n\n> b");
  assert.equal(sideQuestion(" \t/side\r\n"), "");
  assert.equal(sideQuestion("/side a\r\nb"), "a\r\nb");
  for (const raw of [
    "/sides", "> /side ? ", "> a\n/side", "> a\n\n    /side", "> a\n\n\t/btw", "    > a\n\n/side",
    "> a\n\n普通\n\n/side", "\`\`\`\n/side\n\`\`\`",
  ]) assert.equal(sideQuestion(raw), null, raw);
});

import { requestRows, requestTarget, requestState } from "../../mods/bots/model.js";
test("request cards stay on the sending host and fold only local answer rows", () => {
  const bots = [{id:"a"},{id:"b"}], chats = [{id:"b1",bot:"b",kind:"home"},{id:"b2",bot:"b",kind:"chat"}];
  const card = {toBotId:"b",chatId:"b2",messageId:"7",purpose:"question",outcome:"answered",answer:"受付",mailIds:[8]};
  const request = {chat:"a1", id:6,role:"outgoing",created:100,card:{botRequest:card}};
  const messages = [request,{chat:"a1",id:8,role:"answer"},{chat:"c",id:8,role:"answer"}];
  const first = requestRows(messages,"a1",bots,new Map(),101);
  assert.equal(first.rows.length,2);
  assert.equal(first.rows[1].chat,"c");
  assert.equal(requestRows(messages,"a1",[],new Map(),101).rows.length,3);
  assert.equal(requestTarget({bots,chats},card).id,"b2");
  assert.equal(requestTarget({bots,chats}, {...card,chatId:"missing"}),null);
  assert.equal(requestTarget({bots,chats}, {...card,chatId:null}).id,"b1");
  assert.equal(requestTarget({bots,chats:chats.map(c=>({...c,closed:c.id==="b2"}))},card),null);
  assert.equal(requestTarget({bots,chats}, {...card,messageId:null}),null);
  assert.equal(requestTarget({bots:[],chats},card),null);
  assert.equal(requestState({...card,outcome:"unanswered",purpose:"handoff"}),"");
  assert.equal(requestState({...card,messageId:null}),"送信失敗");
  const updated = [{...request,card:{botRequest:{...card,answer:"結果"}}}];
  const read = (now,prev) => requestRows(updated,"a1",bots,prev,now).rows[0].requestReading.answer;
  assert.equal(read(86400099,first.fresh),"結果");
  assert.equal(read(86400100,first.fresh),"受付");
  assert.equal(read(86400100,new Map()),"結果");
});

import { sameMailView, warningText } from "../../mods/bots/model.js";
test("mail retains the displayed host, connection, chat and root", () => {
  const rpc = { session: "one" }, book = { tab: "mail" };
  const destination = { expectedRoot: "store", expectedEnvironment: "here" };
  const origin = { rpc, session: "one", chat: "c", book, host: "pod", destination };
  const view = { rpc, cid: "c", book, host: { key: "pod" }, mode: "records" };
  assert.ok(sameMailView(view, origin, destination));
  for (const change of [{ cid: "d" }, { book: { ...book } }, { rpc: { ...rpc } }, { host: { key: "other" } }, { offline: true }])
    assert.equal(sameMailView({ ...view, ...change }, origin, destination), false);
  for (const change of [{ expectedRoot: "other" }, { expectedEnvironment: "other" }])
    assert.equal(sameMailView(view, origin, { ...destination, ...change }), false);
  rpc.session = "two";
  assert.equal(sameMailView(view, origin, destination), false);
});
test("mail warnings preserve the body and display the newer ID once", () => {
  const warning = { code: "superseded_reply", message: "再確認", messageId: "37" };
  assert.equal(["連絡", warning, { ...warning, message: "#37 が届きました" }].map(warningText).join("\n"),
    "連絡\n再確認 (#37)\n#37 が届きました");
});

test("pending group answers follow the newest earlier report of the same seat only", () => {
  const live = { name:"設計", sessionId:"A", state:"running", pending:true };
  const other = { ...live, sessionId:"B" };
  const ended = { name:"設計", sessionId:"A", state:"ended" };
  const post = { id:20, role:"owner", roomQuestion:{id:20,post:"q",text:"次を確認"},roomStatus:[live,other,ended] };
  const report = { id:21,role:"agent",chat:"A",roomReportFor:"old",body:"報告" };
  const newer = {...report,id:22};
  const input = [post,report,newer];
  const rows = roomTimeline(input);
  assert.deepEqual(rows.map(m=>m.id),[20,21,22]);
  assert.deepEqual(rows[0].roomStatus,[other,ended]);
  assert.equal(rows[1].followingTurns,undefined);
  assert.deepEqual(rows[2].followingTurns,[{...live,question:post.roomQuestion}]);
  assert.deepEqual(post.roomStatus,[live,other,ended]);
  assert.equal(newer.followingTurns,undefined);
  for (const different of [{...report,roomReportFor:"q"},{...report,chat:"C"},{...report,roomReportFor:null}])
    assert.deepEqual(roomTimeline([post,different])[0].roomStatus,post.roomStatus);
  assert.deepEqual(roomTimeline([report,post])[1].roomStatus,post.roomStatus);
  const done = roomTimeline([{...post,roomStatus:[]},report,{role:"agent",reply_to:20,chat:"A",id:23}]);
  assert.equal(done[1].followingTurns,undefined);
  assert.equal(done[2].quote.id,20);
});

test("a sender clock change cannot move a later answer ahead of the initial one",()=>{
  const rows=roomTimeline([{id:5,role:"owner",body:"ask",remoteAsks:[2,1].map(n=>({
    requestId:"reply-"+n,answerAfter:5,placedAt:50,answeredAt:50-n,mailOrder:n,reply:{text:String(n)}
  }))}]);
  assert.deepEqual(rows.slice(1).map(r=>r.peerAnswer.reply.text),["1","2"]);
});
test("a receiver clock correction does not reorder the local messages already placed",()=>{
  const rows=roomTimeline([{id:7,role:"owner",remoteAsks:[{
    requestId:"later",answerAfter:7,placedAt:3,answeredAt:3,mailOrder:2,lastLocal:8,reply:{text:"追加"}
  }]},{id:8,role:"agent",created:30},{id:9,role:"agent",created:1}]);
  assert.deepEqual(rows.map(r=>r.id),[7,8,"reply-later",9]);
});
