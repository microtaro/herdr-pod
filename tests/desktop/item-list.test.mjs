import assert from "node:assert/strict";
import { test } from "node:test";
import { panelKey,remember,remembered,itemFilter,visibleItems,itemRows,toggleItem,backToItem,itemRequests,submitItems,waitingNote } from "../../mods/bots/item-list.js";

const uid=i=>"i_"+i.toString(16).padStart(32,"0");
function panel(){
  const bot={id:"a"};
  const items=Array.from({length:8},(_,i)=>({id:i+1,uid:uid(i+1),chat:"home",bot:"a",state:"working",updated:i,title:"Café "+i,revision:i+1,others_event:i}));
  return {bot,host:{key:"main"},inputs:{filter:{text:"",value(){return this.text;}}},foldItems:{},openedItemGroups:new Set(),itemSelection:new Set(),itemFilters:new Map(),rememberItem(){},
    data:{items,environmentId:"env",root:"/lab",chats:[{id:"home",bot:"a",kind:"home"},{id:"g",bot:"a",room:"group"}]}};
}

test("remembered detail uses UID and both host and environment, retains 64 and ignores stale cleanup",()=>{
  const v=panel();
  const s={getItem(){return this.raw;},setItem(k,value){this.raw=value;},removeItem(){delete this.raw;}};
  const key=panelKey(v);
  remember(s,key,uid(2));
  v.host.key="remote";
  assert.equal(remembered(s,panelKey(v)),undefined);
  v.host.key="main";v.data.environmentId="other";
  assert.equal(remembered(s,panelKey(v)),undefined);
  remember(s,key,uid(3));
  remember(s,key,null,uid(2));
  assert.equal(remembered(s,key),uid(3));
  remember(s,"123",uid(777));
  assert.equal(remembered(s,"123"),undefined);
  for(let i=0;i<64;i++){
    v.bot.id="bot-"+i;
    remember(s,panelKey(v),uid(i));
  }
  assert.equal(remembered(s,key),undefined);
  s.raw="broken";
  assert.equal(remembered(s,key),undefined);
});
test("range stays inside visible rows and back reveals a folded or hidden destination",()=>{
  const v=panel();
  assert.equal(itemRows(v,visibleItems(v)).length,5);
  toggleItem(v,uid(8));toggleItem(v,uid(5),true);
  assert.equal(v.itemSelection.size,4);
  toggleItem(v,uid(7),true);
  assert.deepEqual([...v.itemSelection],[uid(8)]);
  v.searchItems=true;
  v.inputs.filter.text="cafe";
  assert.equal(itemRows(v,visibleItems(v)).length,8);
  v.searchItems=false;
  assert.equal(itemRows(v,visibleItems(v)).length,5);
  v.inputs.filter.text="";
  backToItem(v,v.data.items[0]);
  assert.equal(itemRows(v,visibleItems(v)).at(-1).uid,uid(1));
  v.room={id:"group"};
  v.data.items[1].made_by="g";
  assert.deepEqual(visibleItems(v).map(x=>x.id),[2]);
  itemFilter(v).all=true;
  assert.equal(visibleItems(v).length,8);
  itemFilter(v).needs=true;
  assert.equal(visibleItems(v).length,0);
  v.room=null;
  assert.equal(visibleItems(v).length,8);
});
test("status and snooze use distinct concurrency guards and retain other bot failures",async()=>{
  const items=panel().data.items;
  items[0].bot="b";items[0].state="done";
  const origin={expectedRoot:"/lab",expectedEnvironment:"env"};
  const snooze=itemRequests(items,{until:null},origin);
  assert.equal(snooze.length,1);
  assert.deepEqual(snooze[0].items[0],{item:uid(2),othersLastEventId:"e1"});
  const requests=itemRequests(items,{status:"waiting",note:waitingNote(" 確認 ")},origin);
  assert.equal(requests.length,2);
  assert.deepEqual(requests[0].items[0],{item:uid(1),revision:1});
  const called=[];
  const fails=await submitItems({async call(op,p){called.push(p.botId);if(p.botId==="b")throw Error("競合");return {}; }},requests);
  assert.deepEqual(called,["b","a"]);
  assert.match(fails[0],/競合/);
  assert.throws(()=>waitingNote("a\nb"));
  assert.throws(()=>waitingNote("あ".repeat(201)));
  assert.throws(()=>itemRequests(items,{status:"waiting"},{}));
});

import { notifications, questionTarget } from "../../mods/bots/notifications.js";
import { questionKey, linkTarget } from "../../mods/bots/item-list.js";

test("question notice targets only the live UID, event and chat",()=>{
  const {data}=panel();
  data.bots=[{id:"a",name:"A"}];
  data.approvals=[];data.questions=[];data.rooms=[];
  const before={...data,items:[]};
  const item=data.items[0];
  item.state="needs_you";item.question_event=41;
  const calls=notifications(before,data);
  assert.equal(calls.length,1);
  const command=calls[0].action.name.slice(5);
  assert.equal(questionTarget(data,command).item.uid,item.uid);
  assert.equal(notifications(data,data).length,0);
  item.question_event=42;
  assert.equal(questionTarget(data,command),undefined);
  item.superseded=1;
  assert.equal(notifications(before,data).length,0);
  item.superseded=0;
  data.bots[0].paused=true;
  assert.equal(notifications(before,data).length,0);
});
test("question keys cycle choices and preserve text selection and IME",()=>{
  const step=(key,current,extra={})=>questionKey({keystroke:key,...extra},2,current);
  assert.deepEqual(step("1",-1),{pick:0});
  assert.deepEqual(step("3",-1),{focus:2});
  assert.equal(step("1",-1,{is_held:true}),undefined);
  assert.equal(step("2",-1,{is_composing:true}),undefined);
  assert.deepEqual(step("ctrl-up",0),{focus:2});
  assert.deepEqual(step("cmd-down",1),{focus:2});
  const fromInput=(keystroke,start,end)=>questionKey({keystroke},2,-1,"言葉",{start,end});
  assert.deepEqual(fromInput("cmd-up",0,0),{focus:1});
  assert.equal(fromInput("cmd-up",0,2),undefined);
  assert.equal(fromInput("cmd-down",1,1),undefined);
  assert.deepEqual(fromInput("cmd-down",2,2),{focus:0});
  assert.equal(fromInput("1",0,0),undefined);
});
test("link chips choose latest worker, automation, PR, external Web or confined file",()=>{
  assert.deepEqual(linkTarget({kind:"dispatch",target:"dispatch:12",latest_dispatch:16}),{dispatch:16});
  assert.deepEqual(linkTarget({kind:"automation",target:"automation:12"}),{job:12});
  assert.deepEqual(linkTarget({kind:"pr",target:"pr:a/b#12"}),{web:"https://github.com/a/b/pull/12"});
  assert.deepEqual(linkTarget({kind:"file",id:11,target:"https://example.test"}),{file:11});
  assert.deepEqual(linkTarget({kind:"url",target:"javascript:alert(1)"}),{});
});

import { sourceForMember,sourceForRow,rowKey,itemBatches } from "../../mods/bots/item-list.js";
test("same UID on two hosts keeps the recorded home and never redirects a stale mixed group request",()=>{
  const v=panel(), p=panel();
  for (const t of [v,p]) {
    t.data.bots=[{id:"a"}];
    t.data.groupBindingProtocol=1;
    t.data.itemCapabilities=["bots.item-waiting.v1"];
    t.ready=true;t.rpc={session:{}};
  }
  const m={environmentId:"remote",chatSessionId:"home",botId:"a",name:"East"};
  v.room={id:"group",remoteMembers:[m]};
  v.data.chats.push({id:"member",room:"group",bot:"a"});
  v.host.primary=true;
  v.fleet={panels:[v,p]};
  p.host={key:"ubuntu",environmentId:"remote",name:"Ubuntu"};
  p.data.environmentId="remote";p.data.root="/lab/remote";
  itemFilter(v).all=true;
  const rows=visibleItems(v);
  assert.equal(rows.length,16);
  assert.equal(new Set(rows.map(rowKey)).size,16);
  const batches=itemBatches(v,rows,{status:"waiting",note:"資料"});
  assert.equal(batches.length,2);
  assert.equal(batches[0].requests[0].expectedEnvironment,"env");
  assert.equal(batches[1].requests[0].expectedRoot,"/lab/remote");
  assert.equal(batches[1].requests[0].items.length,8);
  assert.equal(batches[1].rpc,p.rpc);
  p.data.itemCapabilities=[];
  assert.throws(()=>itemBatches(v,rows,{status:"waiting",note:"資料"}));
  p.data.chats[0].id="changed";
  assert.equal(sourceForMember(v,m),undefined);
  p.data.chats[0].id="home";
  p.data.root="/replacement";
  assert.equal(sourceForRow(v,rows.at(-1)),undefined);
  assert.throws(()=>itemBatches(v,rows,{status:"done"}));
  p.data.root="/lab/remote";
  p.offline=true;
  assert.equal(visibleItems(v).length,8);
  assert.throws(()=>itemBatches(v,rows,{status:"done"}));
});

import { openedRange, finishMove, answerText, postingResult, backFromSnooze, showDone } from "../../mods/bots/item-list.js";
test("question route is opaque, host and origin bound and expires for legacy and status-only moves",()=>{
  const {data}=panel();
  Object.assign(data,{bots:[{id:"a",name:"A"}],approvals:[],questions:[{item:1,prompt:"判断"}],rooms:[]});
  const item=data.items[0];
  Object.assign(item,{state:"needs_you",question_move:11});
  const routes={};
  const first=notifications({...data,items:[]},data,"hostA",routes)[0];
  assert.equal(first.body,"判断");
  const key=first.action.name.slice(5);
  assert.ok(!key.includes(item.uid) && !key.includes(data.root));
  assert.ok(questionTarget(data,key,"hostA",routes));
  assert.equal(questionTarget(data,key,"hostB",routes),undefined);
  assert.equal(questionTarget({...data,root:"other"},key,"hostA",routes),undefined);
  assert.equal(questionTarget({...data,environmentId:"other"},key,"hostA",routes),undefined);
  data.bots[0].muted=true;
  assert.equal(questionTarget(data,key,"hostA",routes),undefined);
  data.bots[0].muted=false;
  const old={...data,items:[{...item}]};
  data.questions=[];
  item.question_move=12;
  assert.equal(questionTarget(data,key,"hostA",routes),undefined);
  const next=notifications(old,data,"hostA",routes)[0];
  assert.equal(next.body,item.title);
  const nextKey=next.action.name.slice(5);
  assert.ok(questionTarget(data,nextKey,"hostA",routes));
  routes[nextKey].at-=86400000;
  assert.equal(questionTarget(data,nextKey,"hostA",routes),undefined);
  item.superseded=1;
  assert.equal(notifications(old,data,"hostA",routes).length,0);
});
test("answers count headings and arrows in UTF-16 and retain the complete rejected draft",()=>{
  const questions=[{event_id:2,id:5,label:"一\n補足"},{event_id:2,id:6,label:"二"}];
  for (const target of [7999,8000,8001]) {
    const answers={5:" A\n B ",6:"𠮷"+"x".repeat(target-14)};
    const result=answerText(questions,answers);
    assert.equal(result.length,target);
    assert.ok(result.startsWith("一 → A B\n二 → 𠮷"));
  }
  assert.equal(answerText([{...questions[1],groupSize:2}],{6:"選択"}),"二 → 選択");
  const make=()=>({answer:true,params:{questionId:2,requestId:"id"},body:"原文".repeat(1200)});
  const posted=make();
  assert.ok(postingResult(posted,{errors:["起動失敗"]}));
  assert.ok(posted.saved && posted.blocked);
  assert.match(posted.error,/起動失敗/);
  assert.equal(postingResult(make(),{}),false);
  for (const e of ["item_changed","8000文字まで","item_closed","切断"]) {
    const post=make();
    postingResult(post,null,e);
    assert.equal(post.blocked,e!=="切断");
    assert.equal(post.body,make().body);
  }
});
test("returning to a selection, a single row or a list during detail loading clears only the relevant view",()=>{
  const v=panel(), items=v.data.items.slice(0,2);
  v.itemListFocus={focus(){}};
  v.itemMenu={items,mode:"snooze",fromSelection:true};
  v.snoozeFocus={focus(){}};
  v.picker="calendar";
  v.snoozeSlots=true;
  backFromSnooze(v,true);
  assert.equal(v.picker,"calendar");
  assert.equal(v.snoozeSlots,false);
  backFromSnooze(v,true);
  assert.equal(v.picker,"customTime");
  backFromSnooze(v,true);
  assert.equal(v.picker,"later");
  backFromSnooze(v,false);
  assert.equal(v.itemMenu.mode,"move");
  assert.equal(v.itemMenu.items,items);
  v.itemMenu={items:items.slice(0,1),mode:"snooze"};
  backFromSnooze(v,false);
  assert.equal(v.itemMenu,null);
  assert.equal(v.picker,"");
  assert.ok(showDone({state:"needs_you",question_event:10}));
  assert.ok(!showDone({state:"needs_you",decision:{id:3}}));
  v.item=1;
  Object.assign(items[0],{unseen:1,last_event:21});
  Object.assign(items[1],{personal:1,last_event:22});
  assert.equal(openedRange(v,"panel","a"),0);
  v.itemOpening=v.restoreItemLater=v.itemHistoryFailed=true;
  backToItem(v,items[0]);
  assert.equal(v.item,null);
  assert.ok(!v.itemOpening && !v.restoreItemLater && !v.itemHistoryFailed);
  assert.equal(openedRange(v,"panel","a"),21);
  items[0].last_event++;
  assert.equal(openedRange(v,"panel","a"),0);
});
test("a 201-item selection is never silently split and does not roll back another bot's 200",async()=>{
  const rows=Array.from({length:401},(_,i)=>({uid:uid(i+1),revision:i,bot:i<200?"a":"b"}));
  const origin={expectedRoot:"/lab",expectedEnvironment:"env"};
  const requests=itemRequests(rows,{status:"done"},origin);
  assert.deepEqual(requests.map(r=>r.items.length),[200,201]);
  const committed=[];
  const rpc={call:async(op,r)=>{
    assert.equal(op,"bots.items.owner.status");
    if (r.items.length>200) throw Error("200件まで");
    committed.push(r.botId);
    return {items:r.items.map(x=>({uid:x.item,woke:false}))};
  }};
  const failed=await submitItems(rpc,requests);
  assert.deepEqual(committed,["a"]);
  assert.deepEqual(failed,["Error: 200件まで"]);
  const v=panel();
  v.inputs.reason={set_value(){}};
  const selection=new Set(rows.map(x=>x.uid));
  finishMove(v,selection,failed);
  assert.match(v.error,/200件/);
  assert.equal(selection.size,401);
  const valid=itemRequests(rows.slice(0,400),{status:"done"},origin);
  const success=await submitItems(rpc,valid);
  assert.deepEqual(success,[]);
  assert.deepEqual(committed,["a","a","b"]);
  selection.delete(rows[400].uid);
  finishMove(v,selection,success);
  assert.equal(selection.size,0);
});
