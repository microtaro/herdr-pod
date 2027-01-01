import test from "node:test";
import assert from "node:assert/strict";
import { profileOrigin } from "../../mods/bots/profile.js";
import { noteAction, showHistory, dayName, draftFact, findFact, hasWords, nextDraft, refreshNotes, refreshUpkeep,
  roleWordCount, saveFocus, saveNotes, saveOnClose, soulRequest, sourceLink, tidyTimes, useTheirSoul } from "../../mods/bots/note-edits.js";

test("role word count keeps ordinary whitespace words and splits mixed Japanese text", () => {
  for (const [text, count] of [
    ["\n  ", 0], ["日本語 AI", 4], ["Bot2をレビュー。", 6], ["か\u3099く AI2026", 3],
    ["a-b 3.2.1 ###", 3], ["𠮷野・API/v2", 4], ["日本e\u0301cole62😀", 3],
    ["中文\nhello-world", 3], ["作業ログA1+B2", 6],
  ]) assert.equal(roleWordCount(text), count, text);
});

function field(text = "") {
  return { value: () => text, set_value: (value) => { text = value; } };
}
function editor(operation) {
  const calls = [], work = [], delays = [];
  const cx = { notify() {}, spawn(fn) { work.push(fn(cx)); }, async sleep(ms) { delays.push(ms); } };
  const rpc = { async call(op, data) { calls.push({ op, data }); return operation(op, data); } };
  const v = { mode:"edit", editorPage:"role", host:{key:"host"}, rpc,
    data:{ root:"/root", environmentId:"environment" },
    profile:{ id:"one", role:"A", roleHash:"a", memory:"", memoryHash:"0", history:[] },
    controlQueue:{}, schedule:{lookAround:{}}, initialSchedule:{lookAround:{}},
    savedNotes:{ role:"A", memory:"" }, readingNote:{}, noteErrors:{}, factRows:[],
    inputs:{ role:field("A"), memory:field(), editMemory:field(), newFact:field(), lookFocus:field(), tidyAt:field() } };
  v.editorOrigin = { host:v.host.key, rpc, destination:JSON.stringify(profileOrigin(v)) };
  return { v, calls, cx, delays, async drain() { while (work.length) await work.shift(); } };
}
function deferred() {
  let resolve;
  const promise = new Promise((r) => { resolve = r; });
  return { promise, resolve };
}

test("Soul preserves a conflict until an explicit choice and uses the displayed disk hash", async () => {
  let disk = "B";
  const { v, calls, cx, drain } = editor((op, data) => {
    if (op === "note.save") {
      assert.equal(data.expected, disk.toLowerCase());
      disk = data.body;
    }
    return { id:"one", body:disk, hash:disk.toLowerCase() };
  });
  v.inputs.role.set_value("C");
  await refreshNotes(v, "role");
  assert.equal(v.inputs.role.value(), "C");
  assert.equal(soulRequest(v), null);
  assert.equal(v.soulConflict.body, "B");
  await saveOnClose(v);
  assert.equal(calls.length, 1);
  saveNotes(v, cx, null, () => soulRequest(v, true));
  await drain();
  assert.equal(disk, "C");
  assert.equal(v.profile.roleHash, "c");
  assert.equal(nextDraft(v), null);
  disk = "D";
  v.inputs.role.set_value("E");
  await refreshNotes(v,"role");
  useTheirSoul(v);
  assert.equal(v.inputs.role.value(), "D");
  assert.equal(v.savedNotes.role, "D");
  assert.ok(calls.every(({ data }) => data.expectedRoot === "/root" && data.expectedEnvironment === "environment"));
});

test("overlapping Soul writes are serialized, a stale host may not update a replacement editor", async () => {
  const gate = deferred();
  let disk = "A";
  const { v, calls, cx, drain } = editor(async (op, data) => {
    if (op === "note.save") {
      if (data.body === "B") await gate.promise;
      disk = data.body;
    }
    return { id:"one", hash:disk.toLowerCase(), body:disk };
  });
  v.inputs.role.set_value("B");
  saveNotes(v,cx,null,() => soulRequest(v));
  v.inputs.role.set_value("C");
  saveNotes(v,cx,null,() => soulRequest(v));
  assert.equal(calls.length, 1);
  gate.resolve();
  await drain();
  assert.deepEqual(calls.filter((c) => c.op === "note.save").map((c) => c.data.expected), ["a","b"]);
  assert.equal(disk,"C");
  v.data.environmentId = "other";
  v.inputs.role.set_value("D");
  await saveOnClose(v);
  assert.equal(disk, "C");
  const stall = deferred();
  const other = editor(() => stall.promise);
  const pending = refreshNotes(other.v,"role");
  other.v.editorOrigin = { ...other.v.editorOrigin };
  stall.resolve({id:"one",hash:"x",body:"wrong"});
  await pending;
  assert.equal(other.v.savedNotes.role,"A");
});

test("a moved fact is found by text and date, a missing one is added, and both drafts flush", async () => {
  const { v, calls } = editor((op) => op==="note.read"
    ? {id:"one",body:"updated",hash:"updated",facts:[]} : {changed:true});
  const target = {text:"same",date:"2026-10-01",line:3};
  const moved = { ...target, line:12 };
  v.factRows = [{...target,date:"2026-10-02"},moved];
  assert.equal(findFact(v.factRows,target), moved);
  v.editorPage = "memory";
  v.editLine=target;
  v.inputs.editMemory.set_value("new");
  v.inputs.newFact.set_value("more");
  assert.deepEqual(draftFact(v,true).params,{fact:"same",text:"new"});
  v.factRows.pop();
  assert.deepEqual(draftFact(v,true).params,{text:"new"});
  await saveOnClose(v);
  assert.deepEqual(calls.filter((c) => c.op==="bots.memory.edit").map((c) => c.data.text),["new","more"]);
  assert.equal(v.inputs.newFact.value(),"");
  assert.equal(v.editLine,null);
  for (const value of ["  ","-",":","–"]) assert.equal(hasWords(value),false);
});

test("failed edit and no-op undo both reread; failed edits and newer typing survive", async () => {
  let failed = true;
  const {v,calls,cx,drain}=editor((op) => {
    if (op==="bots.memory.edit" && failed) throw Error("changed");
    if (op==="note.read") return {id:"one",body:"disk",hash:"disk",facts:[]};
    if (op==="bots.memory.history") return {rows:[{id:1}]};
    return {undone:false,alreadyInMemory:op==="bots.memory.edit"};
  });
  v.inputs.newFact.set_value("save");
  saveNotes(v,cx,null,() => draftFact(v,false));
  await drain();
  assert.match(v.error,/changed/);
  assert.equal(v.inputs.newFact.value(),"save");
  assert.equal(v.inputs.memory.value(),"disk");
  failed = false;
  saveNotes(v,cx,null,() => draftFact(v,false));
  v.inputs.newFact.set_value("typed later");
  await drain();
  assert.equal(v.inputs.newFact.value(),"typed later");
  assert.match(v.noteMessage,/すでに/);
  v.memoryHistory = true;
  saveNotes(v,cx,null,() => ({op:"bots.memory.undo",params:{id:"2"}}));
  await drain();
  assert.deepEqual(calls.slice(-3).map((c)=>c.op),["bots.memory.undo","note.read","bots.memory.history"]);
  assert.match(v.noteMessage,/ありません/);
  assert.deepEqual(v.factChanges,[{id:1}]);
});

test("maintenance retries, follows untouched focus and keeps a typed value", async () => {
  let attempt = 0;
  const {v,cx,delays,drain} = editor(() => {
    if (++attempt < 4) throw Error("offline");
    return {look:{policy:JSON.stringify({focus:"v"+attempt})},tidyUp:{setting:{at:"03:17",on:true,every:"night"}}};
  });
  refreshUpkeep(v,cx);
  await drain();
  assert.deepEqual(delays,[2000,4000,8000]);
  assert.equal(v.inputs.lookFocus.value(),"v4");
  v.inputs.lookFocus.set_value("draft");
  refreshUpkeep(v,cx);
  await drain();
  assert.equal(v.inputs.lookFocus.value(),"draft");
  assert.equal(v.initialSchedule.lookAround.focus,"v5");
  assert.equal(tidyTimes("03:17").length,49);
  assert.equal(tidyTimes("03:30").length,48);
  assert.equal(tidyTimes("24:00").length,48);
  assert.equal(sourceLink("chat <https://example.org/path>").url,"https://example.org/path");
  for (const s of ["chat <http://example.org>","chat <https://a> more","chat <file:///a>"])
    assert.equal(sourceLink(s).url,undefined);
  const today = new Date(2027,0,1,3).getTime();
  assert.equal(dayName(today,today),"今日");
  assert.equal(dayName(today-86400000,today),"昨日");
});

test("look focus saves a trimmed patch before leaving, keeps the draft on failure", async () => {
  let fails = true, moved = 0;
  const {v,cx,drain,calls} = editor(() => {
    if (fails) throw Error("offline");
    return {bot:"one", revision:3};
  });
  v.editorPage = "look";
  v.controlQueue = {saving:false,pending:{}};
  v.reload = () => {};
  v.inputs.project = field();
  v.inputs.lookFocus.set_value("  check this  ");
  const leave = () => saveFocus(v,cx,() => { moved++; });
  assert.equal(leave(), true);
  await drain();
  assert.equal(moved,0);
  assert.equal(v.inputs.lookFocus.value(),"check this");
  fails = false;
  assert.equal(leave(),true);
  await drain();
  assert.equal(moved,1);
  assert.deepEqual(calls[1].data.updates,{lookAround:{focus:"check this"}});
  assert.equal(leave(),false);
  v.inputs.lookFocus.set_value("あ".repeat(501));
  assert.equal(leave(),true);
  assert.equal(calls.length,2);
  assert.match(v.error,/500/);
});

test("record and automation confirmation pin the displayed root, host and bot", () => {
  const {v,cx} = editor();
  const sent = [];
  v.bot = {id:"one"};
  v.data.bots = [v.bot];
  v.request = (_,method,args) => sent.push({method,args});
  const send = noteAction(v,"one");
  const accept = () => send(cx,"suggestion.accept",{id:1});
  v.data.root = "/other";
  accept();
  v.data.root = "/root";
  v.bot = {id:"other"};
  accept();
  v.bot = {id:"one"};
  v.data.environmentId = "changed";
  accept();
  v.data.environmentId = null;
  const missing = noteAction(v,"one");
  v.data.environmentId = "environment";
  missing(cx,"bots.memory.edit",{text:"private"});
  assert.equal(sent.length,0);
  accept();
  assert.deepEqual(sent,[{method:"suggestion.accept",args:{id:1,bot:"one",expectedEnvironment:"environment",expectedRoot:"/root"}}]);
});

test("history awaits row edits and additions and stops on failed save", async () => {
  let fail = true;
  const gate = deferred();
  const {v,calls,cx,drain} = editor(async (op,params) => {
    if (op === "note.read") return {id:"one",hash:"1",body:"changed",facts:[]};
    if (op === "bots.memory.history") return {rows:[{id:"1"}]};
    if (fail) throw Error("pending change");
    if (params.text === "update") await gate.promise;
    return {changed:true};
  });
  v.editorPage = "memory";
  v.editLine = {line:1,text:"old",date:"2026-08-01"};
  v.factRows = [v.editLine];
  v.inputs.editMemory.set_value("update");
  v.inputs.newFact.set_value("add");
  showHistory(v,cx);
  await drain();
  assert.ok(!v.memoryHistory);
  assert.equal(v.inputs.editMemory.value(),"update");
  fail = false;
  saveNotes(v,cx,null,() => draftFact(v,true));
  showHistory(v,cx);
  assert.ok(!v.memoryHistory);
  gate.resolve();
  await drain();
  assert.equal(v.memoryHistory,true);
  assert.equal(v.inputs.newFact.value(),"");
  assert.deepEqual(calls.filter(c => c.op==="bots.memory.edit").map(c=>c.data.text),["update","update","add"]);
  assert.equal(calls.at(-1).op,"bots.memory.history");
  assert.equal(sourceLink("サイト<https://example.org>").url,"https://example.org");
  assert.equal(sourceLink("<https://example.org>").text,"https://example.org");
  for (const text of ["<https://user:pass@example.org>","<file:///a>","<https://a/ malformed>"])
    assert.equal(sourceLink(text).url,undefined);
});

test("closing a look waits for the outstanding control write and flushes the last edit against its revision", async()=>{
  const gate=deferred();
  const {v,cx,calls,drain}=editor(async()=>{await gate.promise;return {bot:"one",revision:4};});
  v.editorPage="look";
  v.profile.revision=3;
  v.controlQueue={saving:false,pending:{}};
  v.reload=()=>{};
  v.inputs.lookFocus.set_value("一回目");
  assert.equal(saveFocus(v,cx),true);
  v.inputs.lookFocus.set_value(" 確定文 ");
  const closing=saveOnClose(v);
  assert.equal(calls.length,1);
  gate.resolve();
  await closing;
  await drain();
  assert.deepEqual(calls.map(c=>[c.data.revision,c.data.updates.lookAround.focus]),[[3,"一回目"],[4,"確定文"]]);
});
