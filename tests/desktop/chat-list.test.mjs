import assert from "node:assert/strict";
import { test } from "node:test";
import { chatScope, orderChats, pageSize, chatWorkers, chatHits, loadChatList, expandWorkers, clearChatSearch,
  orderedTabs, rememberClosed, reopenCandidate, startSideChat } from "../../mods/bots/chat-list.js";
import { folderError, folderMembers, chosenMembers, folderMoves } from "../../mods/bots/folder-values.js";

function panel(host = "ubuntu") {
  const home = { bot:"b", id:"h", kind:"home", created:3 };
  const input = { raw:"", value(){ return this.raw; }, set_value(s){ this.raw=s; }, focus(){ this.focused=true; } };
  return { active:true, host:{key:host}, mode:"home", sideTab:"chats", bot:{ id:"b", agent:"codex" }, cid:"h",
    data:{ environmentId:"e", root:"/pod", chats:[home] }, chat:home, inputs:{chatSearch:input}, rpc:{} };
}

function context() {
  const jobs = [], waits = [];
  return { jobs, waits, spawn(fn){ jobs.push(fn(this)); }, async sleep(ms){ waits.push(ms); }, notify(){} };
}

test("home, pending replies, grouped workers and the last one on each page", () => {
  const home = panel().chat;
  const waiting = { id:1,key:"worker:1",state:"needs-you" };
  const done = { id:2,key:"worker:2",ended:200 };
  const rows = orderChats([home, { bot:"b", id:"room", room:"r", kind:"group", running:[waiting], runningTotal:1,
    finished:[done], finishedTotal:1 }, { bot:"b", id:"c", closed:true }, { bot:"b", id:"a", live:"replying" },
    { bot:"b", id:"q", live:"needs-you" }, { bot:"b", id:"latest", lastActiveAt:10 },
    { bot:"b", id:"old", lastActiveAt:1 }, { bot:"b", kind:"worker" }, { bot:"x", id:"h" }],"b");
  assert.deepEqual(rows.map((c) => c.id), ["h","q","a","latest","old","c"]);
  assert.deepEqual(chatWorkers(rows[0]), [waiting,done]);
  assert.equal(home.running,undefined);
  assert.deepEqual([7,8,9,10,17,18].map((n) => pageSize(n,n > 10 ? 16 : 8)),[7,8,9,8,17,16]);
  assert.deepEqual([5,6,7,14,15].map((n) => pageSize(n,n > 7 ? 13 : 5)),[5,6,5,14,13]);
});

test("175ms debounce rejects stale searches and different roots with the same IDs", async () => {
  const v = panel(), cx = context(), input = v.inputs.chatSearch, calls = [];
  let finish;
  v.rpc.call = async (name,params) => {
    calls.push([name,params]);
    if (params.query === "old") return new Promise((resolve) => { finish=resolve; });
    if (!params.query) return { chats:[v.chat] };
    return { chats:[v.chat], matches:[{chatId:"h"}] };
  };
  input.set_value("o");
  loadChatList(v,cx);
  input.set_value("old");
  loadChatList(v,cx);
  await Promise.resolve();
  assert.deepEqual(calls.map((r) => r[1].query),["old"]);
  input.set_value("new");
  const state=loadChatList(v,cx);
  await cx.jobs[2];
  finish({ chats:[], matches:[] });
  await Promise.all(cx.jobs);
  assert.deepEqual(cx.waits,[175,175,175]);
  assert.deepEqual(calls[1],["bots.chats.search",{botId:"b",expectedRoot:"/pod",expectedEnvironment:"e",query:"new"}]);
  assert.deepEqual(state.hits.chats,[v.chat]);
  clearChatSearch(v);
  assert.equal(input.focused,true);
  loadChatList(v,cx);
  await cx.jobs[3];
  assert.deepEqual(state.rows,[v.chat]);
  assert.notEqual(state.scope,chatScope(panel("windows")));
  v.data.root="/replacement";
  const next=loadChatList(v,cx);
  assert.notEqual(next.scope,state.scope);
  v.offline=true;
  await cx.jobs[4];
  assert.equal(next.rows,undefined);
  v.offline=false;
  loadChatList(v,cx);
  await cx.jobs[5];
  assert.deepEqual(next.rows,[v.chat]);
  v.host.environmentId="other";
  assert.equal(loadChatList(v,cx),null);
});

test("worker matches exclude foreign workers and pagination suppresses duplicate requests", async () => {
  const v=panel(), cx=context();
  const worker={ bot:"b", kind:"worker", key:"2" };
  const row={ ...v.chat, workers:[worker,{...worker,bot:"c"}], hasMoreFinished:true, finishedAfter:"after", finished:[{key:"1"}] };
  assert.deepEqual(chatHits({ chats:[row], matches:[{ chatId:"h", workerKeys:["2"] },{ chatId:"h" }] },"b"),
    { chats:[row], workers:[] });
  assert.deepEqual(chatHits({ chats:[row], matches:[{ chatId:"h" },{ chatId:"h", workerKeys:["2"] }] },"b"),
    { chats:[row], workers:[] });
  assert.deepEqual(chatHits({ chats:[row], matches:[{ chatId:"h", workerKeys:["2"] }] },"b"),
    { chats:[], workers:[worker] });
  assert.deepEqual(chatHits({ chats:[row], matches:[{ chatId:"h", workerKeys:["3"] }] },"b"),
    { chats:[], workers:[] });
  v.rpc.call=async (name,p) => {
    assert.equal(name,"bots.chatTree");
    if (!p.chatId) return { chats:[row] };
    assert.equal(p.finishedAfter,"after");
    return { chats:[{ ...row, finished:[{ key:"1" },worker], hasMoreFinished:false, finishedTotal:2 }] };
  };
  const state=loadChatList(v,cx);
  await cx.jobs[0];
  expandWorkers(v,cx,state,row,13);
  expandWorkers(v,cx,state,row,13);
  await Promise.all(cx.jobs);
  assert.equal(cx.jobs.length,2);
  assert.deepEqual(row.finished.map((w) => w.key),["1","2"]);
});

test("home stays first despite pin and creation time, closed history skips invalid and visible entries", () => {
  const v=panel();
  const row={bot:"b",kind:"chat",created:1};
  v.data.chats.push({...v.chat,id:"z"}, {...v.chat,id:"a",created:0,previewTab:true},
    {...row,id:"a"}, {...row,id:"b"}, {...row,id:"gone",closed:true}, {...row,id:"hidden",tab_hidden:1});
  const visible=orderedTabs(v,{ b:{pin:true} });
  assert.deepEqual(visible.map((t) => t.id),["h","b","a"]);
  let stack=[];
  for (let i=0; i<40; i++) stack=rememberClosed(stack,{id:String(i)});
  for (const id of ["hidden","hidden","a","gone","h"]) stack=rememberClosed(stack,{id,color:"#e14447"});
  assert.equal(stack.length,30);
  assert.equal(stack.filter((r) => r.id==="hidden").length,1);
  assert.equal(reopenCandidate(stack,v,visible).id,"hidden");
  v.data.chats.at(-1).bot="other";
  assert.equal(reopenCandidate(stack,v,visible),null);
});

test("new agent uses the chosen host and never falls back to a different provider", () => {
  const v=panel(), calls=[];
  v.agentOptions=[{agent:"codex",installed:true},{agent:"claude",installed:false}];
  v.requestOpenChat=(...args) => calls.push(args);
  startSideChat(v,1,"claude");
  assert.equal(calls.length,0);
  startSideChat(v,2,"codex");
  assert.deepEqual(calls,[[2,"bots.session.start",{botId:"b",agent:"codex",expectedRoot:"/pod",expectedEnvironment:"e"},{resultKey:"sessionId"}]]);
  v.bot.paused=true;
  startSideChat(v,3,"codex");
  assert.equal(calls.length,1);
});

test("folder comparison, current move target and candidate order", () => {
  const data={ rooms:[{ id:"g",folder:"a" },{id:"thread",main:"g",folder:"a"}],
    bots:[{ id:"b",folder:"a" },{ id:"old",archived:true,folder:"a" }] };
  assert.deepEqual(folderMembers(data,"a"),["room:g","bot:b"]);
  assert.deepEqual(chosenMembers(data,[{kind:"bot",id:"b"},{kind:"room",id:"g"}]).map((r)=>r.id),["g","b"]);
  assert.deepEqual(folderMoves([{folder:""}],["a"]),[{name:"a",current:false}]);
  assert.deepEqual(folderMoves([{folder:"a"}],["a"]),[{name:"",current:false},{name:"a",current:true}]);
  for (const name of [" "," ＡＢ ", "NO FOLDER","フォルダーなし","a".repeat(56)]) assert.ok(folderError(name,["ab"]));
  assert.equal(folderError("a".repeat(55),[]),"");
  assert.equal(folderError("AB",["ab"],"ab"),"");
});

import { taskChoices, taskContact, submitTask } from "../../mods/bots/start-task.js";

function contact(name,host="ubuntu",kind="bot") {
  const p=panel(host);
  p.ready=true;
  p.host.name=host;
  return { kind, id:name, name, host, environment:"e", root:"/pod", panel:p, writable:true, x:{agent:"codex",revision:3} };
}

test("task contacts retain the current unavailable choice and separate identical host-local IDs", () => {
  const rows=[contact("one"),contact("two"),contact("three"),contact("one","windows"),contact("other")];
  rows[3].x.paused=rows[4].x.paused=true;
  const selected=taskContact(rows[3]).picked;
  const result=taskChoices(rows,selected,"thr");
  assert.deepEqual(result.top.map((r)=>r.row),[rows[0],rows[1],rows[3]]);
  assert.equal(result.choice.ready,false);
  assert.deepEqual(result.extra.map((r)=>r.row),[rows[2]]);
  assert.equal(taskChoices(rows.slice(0,3),selected,"").choice,undefined);
});

test("task message starts first, preserves text and uses the same ID for an uncertain delivery", async () => {
  const row=contact("one"), rpc=row.panel.rpc, calls=[];
  const job={ contact:taskContact(row), text:" 文\n", files:[], rpc };
  rpc.call=async (method,p) => {
    calls.push([method,p]);
    if (method==="bots.session.start") return { sessionId:"side", startRevision:3, startAgent:"codex", startPermission:"read" };
    if (calls.length===2) throw Error("切断");
    return { outcome:"unconfirmed" };
  };
  await assert.rejects(submitTask(job),/切断/);
  job.rpc=row.panel.rpc={call:rpc.call};
  assert.equal(await submitTask(job),"side");
  assert.equal(calls[2][1].expectedPermission,"read");
  assert.deepEqual(calls.map((r)=>r[0]),["bots.session.start","chat.sendChecked","chat.sendChecked"]);
  assert.equal(calls[2][1].nonce,calls[1][1].nonce);
  assert.equal(calls[1][1].body,job.text);
  row.panel.data.root="/changed";
  await assert.rejects(submitTask(job),/実行先/);
  assert.equal(calls.length,3);
});

test("group start addresses only the returned thread and rejects images on another machine", async () => {
  const row=contact("one","windows","room"), rpc=row.panel.rpc, calls=[];
  const job={ contact:taskContact(row), text:"調査", files:["x.png"], rpc };
  rpc.call=async (method,p) => {
    calls.push([method,p]);
    return method==="bots.groups.newThread" ? {chat:"seat",threadId:"thread",group:{revision:4}} : {id:"ok"};
  };
  await assert.rejects(submitTask(job),/実行先/);
  job.files=[];
  await assert.rejects(submitTask(job),/設定/);
  assert.equal(calls[0][1].openTab,false);
  assert.equal(calls.length,1);
  job.created.group.revision=3;
  assert.equal(await submitTask(job),"seat");
  assert.deepEqual(calls.map((r)=>r[0]),["bots.groups.newThread","bots.groups.send"]);
  assert.deepEqual([calls[1][1].groupId,calls[1][1].threadId,calls[1][1].revision],["one","thread",3]);
});

import { replacementHome, foldRuns } from "../../mods/bots/chat-list.js";

test("adopted home follows only its retired predecessor on the same host and store", () => {
  const old = panel().data;
  const chat={...old.chats[0],kind:"chat",tab_hidden:1};
  const next={...old, chats:[chat,{...old.chats[0],id:"next"}]};
  assert.equal(replacementHome(old,next,"h").id,"next");
  assert.equal(replacementHome(old,{...next,root:"elsewhere"},"h"),undefined);
  assert.equal(replacementHome(old,{...next,environmentId:"another"},"h"),undefined);
  assert.equal(replacementHome(old,next,"other"),undefined);
  assert.equal(replacementHome(next,next,"h"),undefined);
});

test("fold only consecutive completed runs, keeping a held draft and a closed run separate", () => {
  const rows=Array.from({length:7},(_,i) => ({id:i+1,foldableRunOf:7,closed:i===6}));
  const groups=foldRuns(rows,(chat)=>chat.id===3);
  assert.deepEqual(groups.map((g)=>g.chat.id),[1,2,3,4,7]);
  assert.deepEqual(groups[3].older.map((r)=>r.id),[5,6]);
});

import { visibleElsewhere } from "../../mods/bots/chat-list.js";

test("only another visible tab in the same host, environment, root and bot keeps a tab open", () => {
  const v=panel(),scope=chatScope(v);
  v.data.chats.push({bot:"b",id:"side",kind:"chat",tab_hidden:true});
  const windows={a:{scope,tabs:["side"]},b:{scope,tabs:orderedTabs(v).map((c)=>c.id)},
    c:{scope:chatScope(panel("windows")),tabs:["side"]}};
  assert.equal(visibleElsewhere(windows,"a",scope,"side"),false);
  windows.b.tabs.push("side");
  assert.equal(visibleElsewhere(windows,"a",scope,"side"),true);
  v.data.chats[1].tab_hidden=false;
  v.hiddenTabs=new Set([scope+"side"]);
  const pending={scope,id:"side",index:2,color:"red"};
  assert.equal(reopenCandidate([pending],v,orderedTabs(v)),pending);
});

test("queue, retry, delivery and preview refresh the expanded Worker page",async () => {
  const v=panel(),cx=context(),limits=[];
  v.rpc.call=async (_,p) => {
    limits.push(p.limit);
    return {chats:[{...v.chat,finished:Array.from({length:Math.min(14,p.limit)},(_,id)=>({key:String(id)}))}]};
  };
  const state=loadChatList(v,cx);
  await cx.jobs[0];
  state.expanded.set("h",13);
  for (const key of ["queued","resume_at","last_delivery","preview"]) {
    v.chat[key]=1;
    loadChatList(v,cx);
    await cx.jobs.at(-1);
    assert.equal(state.rows[0].finished.length,14);
  }
  assert.deepEqual(limits,[6,14,14,14,14]);
});

test("a changed recipient revision cannot start a task after selection",async () => {
  const row=contact("one"),rpc=row.panel.rpc;
  const job={contact:taskContact(row),text:"原文",files:[],rpc};
  let calls=0;
  rpc.call=async () => {calls++;};
  row.x.revision++;
  await assert.rejects(submitTask(job),/設定/);
  assert.equal(calls,0);
});

import { adoptionRequest, historyRequest, closeVisibleTab } from "../../mods/bots/chat-list.js";

test("the history button only reopens the original closed chat, including a registered machine", () => {
  const local=panel("windows"), remote=panel("ubuntu");
  remote.host.machine="registered";
  remote.data.environmentId="other";
  const chat={bot:"b",id:"same",kind:"chat",closed:1,created:11};
  for (const v of [local,remote]) {
    const action=historyRequest(v,chat);
    assert.equal(action.method,"chat.reopen");
    assert.equal(action.host,v.host.key);
    assert.equal(action.rpc,v.rpc);
    assert.deepEqual(action.params,{bot:"b",chat:"same",expectedKind:"chat",expectedCreated:11,
      expectedRoot:"/pod",expectedEnvironment:v.data.environmentId});
    assert.equal(historyRequest(v,{...chat,closed:0}),undefined);
    assert.equal(historyRequest(v,{...chat,kind:"home"}),undefined);
    assert.equal(historyRequest(v,{...chat,bot:"other"}),undefined);
  }
  assert.equal(historyRequest(remote,{...chat,kind:"worker",closed:0}),undefined);
  remote.offline=true;
  assert.equal(historyRequest(remote,chat),undefined);
});

test("manual home adoption captures the confirmed settings before another window edits", () => {
  const v=panel(), home=v.chat;
  v.bot.home="/home";
  v.bot.revision=3;
  v.chat={id:"next",kind:"chat",bot:"b",agent:"codex",cwd:"/home"};
  v.cid=v.chat.id;
  const request=adoptionRequest(v,home);
  v.chat.agent="claude";
  v.bot.revision++;
  v.data.root="/other";
  assert.deepEqual(request,{botId:"b",chat:"h",next:"next",expectedRevision:3,expectedAgent:"codex",
    expectedRoot:"/pod",expectedEnvironment:"e"});
  v.chat.tab_hidden=1;
  assert.equal(adoptionRequest(v,home),undefined);
});

test("closing the last dedicated or split view clears local tabs, records once and preserves failures",async () => {
  for (const keep of [false,true]) {
    const v=panel(),home=v.chat,scope=chatScope(v),calls=[];
    const side={bot:"b",id:"side",agent:"codex",kind:"chat",created:4,tab_hidden:true};
    v.data.chats.push(side);
    v.tabs=[{kind:"bot",id:"b"}];
    v.chat=side;
    v.cid=side.id;
    v.navigationStamp="first";
    v.localTabs=new Set([scope+side.id]);
    const close=(style,tab=side) => closeVisibleTab(v,v.rpc,{expectedRoot:"/pod",expectedEnvironment:"e"},
      tab,style,1,keep,"first");
    v.rpc.call=async()=>{throw Error("切断");};
    assert.equal(await close({pin:true}),false);
    assert.equal(await close({},home),false);
    if (!keep) await assert.rejects(close({}),/切断/);
    assert.equal(v.localTabs.size,1);
    assert.equal(v.closedTabs,undefined);
    v.rpc.call=async(op,p)=>{calls.push([op,p]);};
    assert.equal(await close({color:"red"}),true);
    assert.equal(calls.length,keep ? 0 : 1);
    assert.equal(v.localTabs.size,0);
    v.chat=home;
    v.cid=home.id;
    assert.deepEqual(orderedTabs(v),[home]);
    const history=v.closedTabs?.get(scope) || [];
    assert.equal(history.length,keep ? 0 : 1);
    if (!keep) {
      const next=reopenCandidate(history,v,orderedTabs(v));
      assert.deepEqual([next.id,next.index,next.color],["side",1,"red"]);
      v.hiddenTabs.delete(scope+side.id);
      v.localTabs.add(scope+side.id);
      assert.equal(reopenCandidate(history,v,orderedTabs(v)),null);
    }
  }
});

test("selecting another bot during the close reply never changes the new selection or its tabs",async () => {
  const v=panel(),scope=chatScope(v);
  const side={bot:"b",id:"side",agent:"codex",kind:"chat",tab_hidden:true};
  v.localTabs=new Set([scope+"side"]);
  v.rpc.call=async()=>{
    v.bot={id:"elsewhere"};
    v.chat={bot:v.bot.id,id:"side",kind:"chat"};
    v.cid=v.chat.id;
    v.localTabs.add(chatScope(v)+"side");
    v.navigationStamp="after";
  };
  assert.equal(await closeVisibleTab(v,v.rpc,{},side,{},1,false,"before"),false);
  assert.equal(v.localTabs.has(scope+"side"),false);
  assert.equal(v.localTabs.has(chatScope(v)+"side"),true);
  assert.equal(v.closedTabs.get(scope).length,1);
  assert.equal(v.closedTabs.has(chatScope(v)),false);
});
