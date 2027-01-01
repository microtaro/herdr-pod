import {test} from "node:test";
import assert from "node:assert/strict";
import { MachineRuntime } from "../../mods/bots/fleet.js";
import { ChatDrafts, draftKey } from "../../mods/bots/chat-draft.js";
import { submitChatDraft, importPlanAction } from "../../mods/bots/transcript-actions.js";
import { dispatchInput, keyAction, queuedHead, primary, promptChoices, stopRunning } from "../../mods/bots/compose-model.js";
import { composerMode, modeCommand } from "../../mods/bots/chat-mode.js";
import { composerState, saveChoice } from "../../mods/bots/launch-options.js";
import { changeLaunch } from "../../mods/bots/setting-changes.js";
import { refreshForkChoices } from "../../mods/bots/fork-choice.js";
import { toolbarLayout } from "../../mods/bots/chat-appearance.js";
import { composeScope, dropQueued, finishQueue, layoutQueue, queueTitle, queueSendLabel, planMove, canBatch, batchRequest, clearQueue,
  performQueue, closeEdit, lease, saveEdit, selection, beginSubmission, unconfirmed, chooseQueueAgent, queueAgent, checkSubmission } from "../../mods/bots/queue-model.js";

const card=id=>({id,chat:"same",role:"owner",body:String(id),fingerprint:"fp"+id,attachments:[],
  sendable:true,steerable:true,editable:true,clearable:true,movable:true});
function panel() {
  const q={chat:"same",version:"rev",cards:[1,2,3].map(card),leading:1,turn:9,stopFence:"f",batch:true};
  const calls=[],tasks=[],copies=[],timers=[];
  const cx={spawn:fn=>tasks.push(fn(cx)),notify(){},sleep:ms=>new Promise(resolve=>{
    assert.equal(ms,30000);timers.push(resolve);
  })};
  const v={cid:"same",bot:{id:"b",follow:"queue"},chat:{kind:"home",id:"same",bot:"b",agent:"codex",running:true},
    host:{key:"here"},data:{environmentId:"wsl",root:"/here",queue:q},active:true,compose:{},
    reload(){this.reloaded=true;},rpc:{call:async(method,params)=>{calls.push({method,...params});return {status:"held"};}},
    drafts:{key:"original",state:{files:[]},returnMessage:(...args)=>copies.push(args)},
    inputs:{message:{value:()=>"",focus(){},set_value(){}}}};
  return {v,q,cx,tasks,calls,copies,timers};
}
const flush=()=>new Promise(resolve=>setImmediate(resolve));
function start(v,cx,q) {
  const edit=v.editQueue={message:q.cards[0],id:1,key:v.drafts.key,input:{value:()=>"edited",release(){this.done=true;}}};
  lease(v,cx,edit);return edit;
}
test("queue collapses for questions and expands on focus or edit",()=>{
  const {v,q}=panel();
  v.height=450;
  assert.equal(layoutQueue(v,q).rows.length,2);
  v.compose.all=true;
  assert.equal(layoutQueue(v,q).rows.length,3);
  q.asking=true;
  assert.equal(layoutQueue(v,q).expanded,false);
  assert.equal(layoutQueue(v,q,true).expanded,true);
  v.compose.fold=true;
  assert.equal(layoutQueue(v,q,true).expanded,false);
  assert.match(queueTitle({...q,pause:"failed"},false),/送信失敗.*3件/);
  assert.doesNotMatch(queueTitle({...q,pause:"failed"},true),/3件/);
  assert.match(queueTitle({...q,limit:true,scheduled:true},true),/自動再開予定/);
  layoutQueue(v,null);
  assert.equal(v.compose.fold,false);
  v.editQueue={};
  assert.equal(layoutQueue(v,q).rows.length,3);
});
test("queue head never skips another sender or a held first row",()=>{
  const {v,q}=panel();
  assert.equal(primary(v,true).head,q.cards[0]);
  assert.equal(primary(v).stop,true);
  assert.equal(queueSendLabel(q.cards[0]),"実行中に追記");
  assert.equal(queueSendLabel({retry:true}),"再試行");
  for(const flag of ["held","editing","command","returned"]) {
    q.cards[0][flag]=true;
    assert.equal(queuedHead(v),undefined);
    q.cards[0][flag]=false;
  }
  q.leading=0;
  assert.equal(queuedHead(v),undefined);
  v.chat.running=false;
  assert.equal(primary(v,true).steer,primary(v).steer);
});
test("queue stop confirms the observed turn and does not cross hosts",()=>{
  const {v,q,cx}=panel();
  let saved;
  v.request=(_,op,p,_after,finish)=>{saved={op,p};finish();};
  stopRunning(v,cx);
  v.host.key="elsewhere";
  v.confirm.save(cx);
  assert.equal(saved,undefined);
  v.host.key="here";
  v.confirm.save(cx);
  assert.equal(saved.p.stopFence,q.stopFence);
  assert.equal(saved.p.runningMessage,9);
  assert.equal(saved.p.expectedRoot,"/here");
  assert.equal(v.compose.stopping,false);
});
test("queue move skips fixed positions and rolls back a stale anchor",async()=>{
  const {v,q,cx,tasks}=panel();
  q.cards[1].movable=false;
  assert.deepEqual(planMove(q.cards,3,1).anchor,{beforeMessageId:1});
  assert.equal(planMove(q.cards,1,2),undefined);
  v.rpc.call=async(_,{afterMessageId,version})=>{
    assert.equal(afterMessageId,3);
    assert.equal(version,q.version);
    return {status:"stale"};
  };
  performQueue(v,cx,q,"move",q.cards[0],3);
  assert.deepEqual(layoutQueue(v,q).rows.map(m=>m.id),[3,2,1]);
  await tasks[0];
  assert.deepEqual(layoutQueue(v,q).rows.map(m=>m.id),[1,2,3]);
  assert.match(v.error,/順番/);
});
test("send all rejects mixed state and reuses the submission only for the same version",async()=>{
  const {v,q,cx,tasks}=panel();
  assert.ok(canBatch(v,q));
  for(const field of ["limit","asking","scheduled"]){
    q[field]=true; assert.ok(!canBatch(v,q)); q[field]=false;
  }
  for(const field of ["held","editing","command"]){
    q.cards[2][field]=true; assert.ok(!canBatch(v,q)); q.cards[2][field]=false;
  }
  Object.assign(q,{liveTurnId:"current",generation:"g"});
  const first=batchRequest(v.compose,q);
  assert.equal(first.liveTurnId,"current");
  assert.equal(first.generation,"g");
  v.rpc.call=async()=>{throw Object.assign(new Error("unknown"),{code:"remote_runtime_unavailable"});};
  performQueue(v,cx,q,"sendAll");
  assert.ok(!canBatch(v,q));
  v.host.key="other";
  await tasks[0];
  assert.equal(v.reloaded,undefined);
  assert.equal(v.error,"");
  assert.deepEqual(batchRequest(v.compose,q),first);
  q.version="next";
  assert.notEqual(batchRequest(v.compose,q).operationId,first.operationId);
});
test("clear all ignores in-flight and foreign rows and limits parallel deletion",async()=>{
  const {q,v}=panel();
  q.cards=Array.from({length:14},(_,i)=>card(i));
  q.cards[1].steer=2;q.cards[2].role="peer";q.cards[3].role="automation";
  let busy=0,peak=0;
  const removed=[];
  const result=await clearQueue(q,{async call(_,p){
    assert.equal(p.expectedEnvironment,"wsl");
    peak=Math.max(++busy,peak);
    await flush(); busy--;removed.push(p.id);
    if (p.id===10) throw Error("gone");
    return p.id===11?{disposition:"dispatched"}:{deleted:true};
  }},selection(v));
  assert.equal(peak,8);assert.equal(removed.length,12);assert.ok(removed.includes(3));
  assert.match(result,/1件は送信済み.*1件を削除/);
});
test("edit renews after expiry and releases even after a lost hold reply",async()=>{
  const {v,q,cx,tasks,calls,timers}=panel();
  const rpc=v.rpc.call;
  v.rpc.call=async(method,p)=>{
    const r=await rpc(method,p);
    if (calls.length===1) throw Error("unreachable");
    return p.action==="renewEdit"?{status:"expired"}:r;
  };
  const edit=start(v,cx,q);
  await flush();
  assert.match(edit.warning,/30秒/);
  saveEdit(v,cx,edit);
  assert.equal(calls.length,1);
  timers.shift()();await flush();
  assert.ok(edit.held);
  timers.shift()();await flush();
  closeEdit(v);
  await Promise.all(tasks);await flush();
  assert.deepEqual(calls.map(r=>r.action),["holdEdit","holdEdit","renewEdit","holdEdit","releaseEdit"]);
  assert.ok(calls.every(r=>r.editId===calls[0].editId));
});
test("edit cancel during acquisition releases on the original host",async()=>{
  const {v,q,cx,tasks,calls,copies}=panel();
  const edit=start(v,cx,q);
  closeEdit(v);
  v.host.key="other";v.data.root="/other";v.rpc={call:()=>assert.fail()};
  await Promise.all(tasks);await flush();
  assert.ok(edit.input.done);
  assert.deepEqual(calls.map(r=>r.action),["holdEdit","releaseEdit"]);
  assert.ok(calls.every(r=>r.expectedRoot==="/here"));
  assert.equal(copies.length,0);
});
test("edit conflict recovers only the source draft and requests a fresh card",async()=>{
  const {v,q,cx,tasks,copies}=panel();
  const edit=start(v,cx,q);
  await flush();
  v.rpc.call=async()=>({status:"changed"});
  saveEdit(v,cx,edit);
  await Promise.all(tasks);await flush();
  assert.equal(v.editQueue,null);
  assert.equal(v.compose.reopen.id,1);
  assert.deepEqual(copies,[["original","edited",[]]]);
});
test("edit text survives a switch to a host with the same bot and chat",async()=>{
  const {v,q,cx,tasks,calls,copies}=panel();
  start(v,cx,q);
  v.drafts.key="elsewhere";v.host.key="other";v.data.root="/other";
  closeEdit(v,true);
  await Promise.all(tasks);await flush();
  assert.deepEqual(copies,[["original","edited",[]]]);
  assert.ok(calls.every(r=>r.expectedRoot==="/here"));
});

test("queue cancels before the first write or withdraws an accepted post",async()=>{
  const {v,calls}=panel();
  const post={...selection(v),nonce:"receipt",body:"new"};
  const before=beginSubmission(v,"chat.sendChecked",post);
  before.cancel();
  assert.equal(await before.send(),null);
  assert.equal(calls.length,0);
  let done;
  v.rpc.call=(method,p,_update,request)=>{
    calls.push([method,p]);
    if (!request) return {status:"gone",disposition:"dispatched"};
    request.beforeWrite();
    return new Promise(resolve=>{done=resolve;});
  };
  const accepted=beginSubmission(v,"chat.sendChecked",post);
  const answer=accepted.send();
  accepted.cancel();
  done({message:4,fingerprint:"fp4"});
  assert.match((await answer).warnings[0],/送信されました/);
  assert.equal(calls[1][0],"chat.queue");
  assert.equal(calls[1][1].id,4);
  assert.equal(calls[1][1].fingerprint,"fp4");
});
test("lost acceptance blocks send all until observed and does not reassign its nonce",async()=>{
  const {v,q}=panel();
  v.rpc.call=async()=>{throw Object.assign(Error("lost"),{code:"remote_runtime_unavailable"});};
  const post={...selection(v),nonce:"receipt",body:"new"};
  await assert.rejects(beginSubmission(v,"chat.sendChecked",post).send(),/lost/);
  assert.ok(unconfirmed(v));
  assert.ok(!canBatch(v,q));
  v.host.key="elsewhere";
  assert.ok(!unconfirmed(v));
  const foreign={...post,nonce:"different"};
  const other=beginSubmission(v,"chat.sendChecked",foreign);
  assert.equal(other.nonce,"different");
  v.host.key="here";
  assert.equal(await other.send(),null);
  q.cards[0].nonce="receipt";
  assert.ok(canBatch(v,q));
  const again={...post,nonce:"next"};
  const retry=beginSubmission(v,"chat.sendChecked",again);
  assert.equal(again.nonce,"receipt");
  v.rpc.call=async()=>({message:1,replayed:true});
  assert.ok((await retry.send()).replayed);
  assert.equal(v.queueReceipts.size,0);
});
test("interrupt uses only a ready turn of the currently observed generation",async()=>{
  const {v,q,cx,calls,tasks}=panel();
  performQueue(v,cx,q,"interrupt");
  assert.equal(calls.length,0);
  Object.assign(q,{interruptible:true,liveTurnId:"live",generation:"generation"});
  performQueue(v,cx,q,"interrupt");
  await tasks[0];
  assert.equal(calls[0].liveTurnId,"live");
  assert.equal(calls[0].generation,"generation");
  assert.equal(calls[0].turn,9);
  q.stopping=true;
  assert.equal(queuedHead(v),undefined);
  assert.ok(!canBatch(v,q));
});
test("explicit next agent is host-scoped and never joins a different live turn",()=>{
  const {v,q}=panel();
  v.agentOptions=[{agent:"claude",installed:true},{agent:"agy",installed:false}];
  chooseQueueAgent(v,"agy");
  assert.equal(v.compose.nextAgent,undefined);
  chooseQueueAgent(v,"claude");
  const p={body:"new"};
  assert.equal(queueAgent(v,p),undefined);
  assert.deepEqual(p.targetSelection,{agent:"claude"});
  assert.equal(primary(v,true).steer,false);
  assert.ok(queueAgent(v,{body:" /compact"}));
  q.cards[0].another=true;q.cards[0].interrupt=true;q.cards[0].steerable=false;
  assert.equal(queueSendLabel(q.cards[0]),"中断して送信");
  assert.equal(queuedHead(v),undefined);
  assert.ok(!canBatch(v,q));
  v.host.key="other";
  assert.ok(queueAgent(v,{body:"new"}));
});
test("unconfirmed receipts poll the original chat for up to a minute without resending",async()=>{
  const {v,q,cx,tasks}=panel();
  v.rpc.call=async()=>{throw Object.assign(Error("lost"),{code:"remote_runtime_unavailable"});};
  await assert.rejects(beginSubmission(v,"chat.sendChecked",{...selection(v),nonce:"lost1",body:"x"}).send());
  let elapsed=0;
  cx.sleep=async ms=>{elapsed+=ms;};
  v.rpc.call=async(method,p)=>{
    assert.equal(method,"chat.queue");
    assert.equal(p.action,"status");
    assert.equal(p.nonce,"lost1");
    assert.equal(p.expectedRoot,"/here");
    return {status:"missing"};
  };
  checkSubmission(v,cx);
  await tasks[0];
  assert.equal(elapsed,60000);
  assert.ok(!canBatch(v,q));
  v.rpc.call=async()=>({status:"accepted"});
  checkSubmission(v,cx,true);
  await tasks[1];
  assert.ok(canBatch(v,q));
  assert.match(v.error,/受け取りました/);
});

test("queued head shortcut works idle and refuses blocked heads without skipping",async()=>{
  const {v,q,cx,tasks,calls}=panel();
  Object.assign(v,{canUseComposer:()=>true,mode:"home"});
  v.compose.key=v.drafts.key;
  v.inputs.message.selected_range=()=>({start:0,end:0});
  v.chat.running=false;q.turn=null;
  const trigger=()=>keyAction(v,"ctrl-shift-enter",{},cx,"enter");
  for (const key of ["held","returned","editing","command","another","interrupt"]) {
    q.cards[0][key]=true;trigger();q.cards[0][key]=false;
  }
  v.compose.pending="move";trigger();v.compose.pending=null;
  assert.equal(calls.length,0);
  assert.ok(trigger());
  await Promise.all(tasks);
  assert.equal(calls.length,1);assert.ok(calls[0].head);assert.equal(calls[0].id,1);
  const first=q.cards[0];
  first.role="automation";first.steerable=false;
  v.chat.running=true;q.turn=22;trigger();
  v.chat.running=false;q.turn=null;
  first.sendable=false;trigger();
  assert.equal(calls.length,1);
  first.sendable=true;assert.ok(trigger());
  await Promise.all(tasks);
  assert.equal(calls.length,2);assert.equal(calls[1].id,first.id);
  assert.equal(calls[1].action,"send");assert.ok(calls[1].head);
  assert.match(queueTitle({...q,pause:"failed",limit:true},true),/上限の解除待ち/);
  assert.match(queueTitle({...q,pause:"failed",limit:true,scheduled:true},true),/自動再開予定/);
});

test("queue drag re-resolves id and fingerprint after refresh and ignores foreign windows",async()=>{
  const {v,q,cx,tasks,calls}=panel();
  const drag={scope:composeScope(v),version:q.version,id:1,fingerprint:"fp1"};
  v.data.queue=JSON.parse(JSON.stringify(q));
  dropQueued(v,cx,drag,2);
  await Promise.all(tasks);
  assert.equal(calls[0].afterMessageId,2);
  v.data.queue.version="new";v.error="";
  v.host.key="another";
  dropQueued(v,cx,drag,2);
  assert.equal(v.error,"");
  v.host.key="here";
  dropQueued(v,cx,drag,2);
  assert.match(v.error,/順番/);
  assert.equal(calls.length,1);
});

test("delayed saves retain typing on the original host, including window close",async()=>{
  for (const status of ["updated","unchanged","refused"]) for (const close of [true,false]) {
    const {v,q,cx,tasks,copies}=panel();
    const edit=start(v,cx,q);
    await flush();
    let send,body="甲",saved,closed=false;
    const rows=[];
    edit.input.value=()=>body;
    v.rpc.call=async(_,p)=>{
      assert.ok(!closed);
      rows.push(p.action);
      if(p.action==="edit") {
        saved=p.body;
        await new Promise(resolve=>send=resolve);
        if (status==="refused") throw Error("refused");
        return {status,fingerprint:"new"};
      }
    };
    saveEdit(v,cx,edit);body="甲\n乙";
    let ending;
    if (close) {
      ending=finishQueue(v).then(()=>{closed=true;});
      v.host.key="other";v.drafts.key="other";
    }
    send();await flush();
    if (!close && status==="refused") {
      assert.equal(edit.input.value(),body);
      assert.equal(!!edit.unknown,false);
      await finishQueue(v);
    }
    await ending;await Promise.all(tasks);
    assert.equal(saved,"甲");
    assert.deepEqual(copies,[["original",body,[]]]);
    assert.deepEqual(rows,["edit","releaseEdit"]);
  }
});

test("normal window shutdown waits for hold then releases only its lease",async()=>{
  for (const pending of [true,false]) {
    const {v,q,cx,tasks}=panel();
    let holding,closed=false;
    const owners=new Set(["another"]);
    v.rpc.call=async(_,p)=>{
      assert.ok(!closed);
      if (p.action==="holdEdit") {
        await new Promise(resolve=>holding=resolve);
        owners.add(p.editor);
        return {status:"held"};
      }
      assert.equal(p.action,"releaseEdit");
      owners.delete(p.editor);
    };
    const edit=start(v,cx,q);
    if (!pending) {
      holding();await flush();
      edit.input.value=()=>"あ".repeat(10667);
      saveEdit(v,cx,edit);
      assert.match(edit.warning,/32,000/);
      edit.message.agent="claude";
      edit.input.value=()=>"  /compact";
      saveEdit(v,cx,edit);
      assert.match(edit.warning,/コマンド/);
    }
    const end=finishQueue(v).then(()=>closed=true);
    if(pending)holding();
    await end;await Promise.all(tasks);
    assert.ok(closed);
    assert.deepEqual([...owners],["another"]);
  }
});

test("machine relay rechecks a lost post and withdrawal on its original host",async()=>{
  const {v,cx,tasks}=panel();
  const relay=[];
  v.rpc=new MachineRuntime({call:async(op,p,_,read)=>{
    assert.equal(op,"machine.callChecked");
    assert.equal(p.request.destination,"wsl");
    relay.push(p.request);
    if(read) {
      read.beforeWrite();
      await flush();
      if (relay.length>1) return {message:8,fingerprint:"fp8"};
      throw Object.assign(Error("reply"),{code:"remote_runtime_unavailable"});
    }
    if(p.request.params.action==="status")
      return {status:"queued",message:7,fingerprint:"fp7",destination:"same"};
    return {deleted:true};
  }},{machine:"linux",environmentId:"wsl",cli:"test"});
  const params={...selection(v),nonce:"same-number",body:"text",attachments:[]};
  const post=beginSubmission(v,"chat.sendChecked",params);
  const attempt=post.send();post.cancel();
  await assert.rejects(attempt);
  cx.sleep=async()=>{};
  checkSubmission(v,cx);
  await Promise.all(tasks);
  assert.deepEqual(relay.map(r=>r.params.action),[undefined,"status","cancel"]);
  assert.equal(relay[1].params.nonce,"same-number");
  assert.equal(relay[2].params.fingerprint,"fp7");
  assert.equal(relay[2].params.id,7);
  assert.equal(v.error,"取り消されています。");
  assert.equal(v.queueReceipts.size,0);
  const retry=beginSubmission(v,"chat.sendChecked",{...params,nonce:"new-number"});
  assert.equal((await retry.send()).message,8);
  assert.equal(relay[3].params.nonce,"new-number");
  assert.equal(relay[3].params.expectedRoot,"/here");
  assert.deepEqual(relay[3].params.attachments,[]);
});

// Use the desktop's Enter handler, Panel.send/request, pending-row button and
// render-time receipt check. Leave unrelated panels and native widgets unloaded.
async function queuePanel() {
  const {registerHooks}=await import("node:module");
  const main=new URL("../../mods/bots/main.js",import.meta.url);
  const keep=new Set(["./group-write.js","./composer-input.js","./queue-view.js","./compose-model.js","./queue-model.js",
    "./chat-mode.js","./chat-goal.js","./chat-draft.js","./compose-files.js","./chat-upload.js","./reply.js","./transcript-actions.js","./remote-members.js","./model.js"]);
  const widgets=`
    export const clicks=new Map(), buttons=new Map();
    export const row=()=>new Proxy({children:[]},{get:(obj,key,widget)=>key in obj?obj[key]:(...args)=>{
      if (key==="child" || key==="content") obj.children.push(args[0]);
      if (key==="on_key_down" || key==="on_hover") obj[key+"Handler"]=args[0];
      if (key==="tooltip" || key==="accessibility_label") obj[key+"Text"]=args[0];
      return widget;
    }});
    export function button(id,label,click){
      clicks.set(id,click);const el=row();el.label=label;buttons.set(id,el);return el;
    }
    export {row as col,row as small,row as clip,row as avatar,row as theme,row as fill,row as icon,row as agentIcon};
  `;
  const stubs=new Map([
    ["./ui.js",widgets],["./host.js","export const hostPath=null;"],
    ["herdr","export const shared=()=>null,setShared=()=>{},window=()=>null,pickFiles=null;"],
    ["./model-picker.js","export const openModels=null,modelPopup=null,closeModels=null;"],
    ["gpui-base","export const Textarea=null,TextareaState=null,Popup={new:(id,trigger)=>trigger};"],["gpui-kit","export const div=null;"],
  ]);
  const url=source=>"data:text/javascript,"+encodeURIComponent(source);
  const hooks=registerHooks({
    resolve(name,context,next) {
      if (stubs.has(name)) return {shortCircuit:true,url:url(stubs.get(name))};
      return next(name,context);
    },
    load(file,context,next) {
      const loaded=next(file,context);
      if (file!==main.href) return loaded;
      const source=loaded.source.toString().replace(/^import \{[^}]*\} from "([^"]+)";$/gm,
        (line,name)=>keep.has(name)?line:"");
      return {...loaded,source:"class View {}\nconst focused=()=>null;\n"+source+"\nexport {Panel};"};
    }
  });
  try {
    const {Panel}=await import(main.href);
    const composer=await import("../../mods/bots/composer-input.js");
    const {queueView}=await import("../../mods/bots/queue-view.js");
    const {composerOptions}=await import("../../mods/bots/composer-options.js");
    const {row,clicks,buttons}=await import(url(widgets));
    return {...composer,Panel,queueView,row,clicks,buttons,composerOptions};
  } finally { hooks.deregister(); }
}

test("Enter during status or cancel preserves the draft until an explicit send after withdrawal",async()=>{
  const {Panel,newCompose,nativeSubmit,watchComposer,queueView,row,clicks}=await queuePanel();
  for (const remote of [true,false]) {
    const {v,q,cx,tasks}=panel();
    Object.setPrototypeOf(v,Panel.prototype);
    Object.assign(v,{mode:"home",ready:true,groupTranscriptVisible:()=>true});
    v.data.rooms=[];
    Object.assign(cx,{stop_propagation(){},sleep:async()=>{}});
    if (remote) v.host={...v.host,machine:"linux",environmentId:"wsl",cli:"test"};
    q.cards=[];
    const local=[],guest=[],requests=[],storage=new Map();
    const files=remote?[]:["p.png"];
    let input="原文",status,cancel;
    v.inputs.message={value:()=>input,set_value:value=>{input=value;},
      selected_range:()=>({start:input.length,end:input.length})};
    const key=draftKey(v.host,v.data,v.chat);
    v.drafts=new ChatDrafts({getItem:k=>storage.get(k),setItem:(k,value)=>storage.set(k,value),removeItem:k=>storage.delete(k)});
    v.drafts.open(key);v.drafts.edit(input);v.drafts.addFiles(key,files);
    newCompose(v,key);
    for (const path of files) v.compose.attach.set(path,{ready:true});
    const transport={call:async(method,params,_update,read)=>{
      const relayed=method==="machine.callChecked";
      const destination=relayed?guest:local;
      const request=relayed?params.request:{method,params};
      requests.push(request);
      const p=request.params;
      if (read) {
        read.beforeWrite();
        const existing=destination.find(r=>r.nonce===p.nonce);
        if (existing) return {replayed:true,outcome:"queued",message:7,fingerprint:"fp7"};
        destination.push(p);
        if (requests.length===1) {
          await flush();
          throw Object.assign(Error("lost"),{code:remote?"remote_runtime_unavailable":"agent_session_operation_unknown"});
        }
        return {message:8,fingerprint:"fp8"};
      }
      if (p.action==="status") return new Promise(resolve=>{
        status=()=>resolve({status:"queued",message:7,fingerprint:"fp7",destination:"same"});
      });
      return new Promise(resolve=>{
        cancel=()=>{destination.splice(0,1);resolve({deleted:true,status:"withdrawn"});};
      });
    }};
    v.rpc=remote?new MachineRuntime(transport,v.host,false):transport;
    const enter=()=>{
      const count=tasks.length;
      nativeSubmit(v,{},cx);v.compose.held=false;
      assert.equal(tasks.length,count+1);
      return tasks.at(-1);
    };
    const kept=()=>{
      assert.equal(input,"原文");
      assert.equal(v.drafts.state.body,input);
      assert.deepEqual(v.drafts.state.files,files);
      const saved=JSON.parse(storage.get(key));
      assert.equal(saved.body,input);assert.deepEqual(saved.files,files);
    };
    const first=enter();
    clicks.clear();queueView(v,row());clicks.get("queue-withdraw")(cx);
    await first;kept();
    watchComposer(v,cx);
    await flush();
    assert.ok(status);
    await enter();kept();
    assert.equal(requests.length,2);
    status();await flush();
    assert.ok(cancel);
    await enter();kept();
    assert.equal(requests.length,3);
    cancel();await Promise.all(tasks);kept();
    assert.equal(v.queueReceipts.size,0);
    assert.equal(guest.length+local.length,0);
    await enter();
    assert.equal(input,"");assert.ok(!storage.has(key));
    assert.deepEqual(requests.map(r=>r.params.action||r.method),["chat.sendChecked","status","cancel","chat.sendChecked"]);
    assert.equal(requests[1].params.nonce,requests[0].params.nonce);
    assert.equal(requests[2].params.id,7);assert.equal(requests[2].params.fingerprint,"fp7");
    assert.notEqual(requests[3].params.nonce,requests[0].params.nonce);
    assert.equal(requests[0].params.body,requests[3].params.body);
    assert.deepEqual(requests[3].params.attachments,files);
    assert.ok(requests.every(r=>r.params.chat==="same" && r.params.botId==="b" &&
      r.params.expectedRoot==="/here" && (!remote || r.destination==="wsl")));
    assert.equal((remote?guest:local).length,1);
    assert.equal((remote?local:guest).length,0);
  }
});

test("a delayed status cannot cancel a receipt already removed by the visible card",async()=>{
  const {v,q,cx,tasks}=panel();
  let status;
  const calls=[];
  v.rpc.call=async(method,p,_,read)=>{
    calls.push(p.action||method);
    if (read) {
      read.beforeWrite();await flush();
      throw Object.assign(Error("lost"),{code:"agent_session_operation_unknown"});
    }
    if (p.action==="status") return new Promise(resolve=>{status=resolve;});
    return {deleted:true};
  };
  const post=beginSubmission(v,"chat.sendChecked",{...selection(v),nonce:"lost",body:"本文"});
  const attempt=post.send();post.cancel();await assert.rejects(attempt);
  cx.sleep=async()=>{};
  checkSubmission(v,cx);
  await flush();
  q.cards[0].nonce="lost";
  performQueue(v,cx,q,"cancel",q.cards[0]);
  await tasks.at(-1);
  assert.equal(v.queueReceipts.size,0);
  v.error="現在の表示";
  status({status:"queued",message:1,fingerprint:"fp1",destination:"same"});
  await Promise.all(tasks);
  assert.deepEqual(calls,["chat.sendChecked","status","cancel"]);
  assert.equal(v.error,"現在の表示");
});

test("a withdrawal replay keeps the submitted text and files until a fresh acceptance",async()=>{
  const {v,cx}=panel();
  let stored=null,input="原文",attempt;
  v.drafts=new ChatDrafts({getItem:()=>stored,setItem:(_,r)=>{stored=r;},removeItem:()=>{stored=null;}});
  v.drafts.open("original");v.drafts.edit(input);v.drafts.addFiles("original",["p.png"]);
  v.inputs.message={value:()=>input,set_value:value=>{input=value;}};
  v.request=(_,op,params,after,finish)=>{
    attempt=beginSubmission(v,op,params).send().then(r=>{if (r) after();}).finally(finish);
  };
  const post=nonce=>{
    const state=v.drafts.state;
    submitChatDraft(v,cx,{...selection(v),nonce,body:state.body,attachments:state.files},"original",state,input,false);
    return attempt;
  };
  const ids=[];
  v.rpc.call=async(_,p)=>{
    ids.push(p.nonce);
    if (ids.length===1) throw Object.assign(Error("lost"),{code:"agent_session_operation_unknown"});
    return ids.length===2 ? {outcome:"withdrawn",replayed:true} : {message:8};
  };
  await assert.rejects(post("old"));
  await post("recheck");
  assert.equal(v.drafts.state.body,"原文");assert.deepEqual(v.drafts.state.files,["p.png"]);
  assert.equal(JSON.parse(stored).body,input);
  await post("fresh");
  assert.deepEqual(ids,["old","old","fresh"]);
  assert.equal(input,"");assert.deepEqual(v.drafts.state.files,[]);
});

test("receipt withdrawal distinguishes dispatch, edit rejection and a lost cancellation reply",async()=>{
  for (const reason of ["sent","edited","lost"]) {
    const {v,cx,tasks}=panel();
    let checks=0;
    v.rpc.call=async(_,p,_update,read)=>{
      if (read) {
        read.beforeWrite();await flush();
        throw Object.assign(Error("lost"),{code:"remote_runtime_unavailable"});
      }
      if (p.action==="status") return ++checks===1 ?
        {status:"queued",message:7,fingerprint:"fp7",destination:"same"} : {status:"withdrawn"};
      assert.equal(p.action,"cancel");
      if (reason==="sent") return {deleted:false,disposition:"dispatched"};
      if (reason==="edited") throw Error("本文変更");
      throw Object.assign(Error("lost"),{code:"agent_session_operation_unknown"});
    };
    const post=beginSubmission(v,"chat.sendChecked",{...selection(v),nonce:"old",body:"text"});
    const attempt=post.send();post.cancel();await assert.rejects(attempt);
    cx.sleep=async()=>{};checkSubmission(v,cx);await Promise.all(tasks);
    assert.match(v.error,reason==="sent"?/送信済み/:reason==="edited"?/取り消せません.*本文変更/:/取り消されています/);
    assert.equal(checks,reason==="lost"?2:1);
    assert.equal(v.queueReceipts.size,reason==="lost"?0:1);
  }
});

test("closing before a scheduled save starts returns the latest draft without writing",async()=>{
  const {v,q,cx,calls,copies,tasks}=panel();
  const edit=start(v,cx,q);
  await flush();
  let save;
  saveEdit(v,{spawn:run=>{save=run;}},edit);
  edit.input.value=()=>"変更後";
  await finishQueue(v);
  await save(cx);
  await Promise.all(tasks);
  assert.deepEqual(calls.map(c=>c.action),["holdEdit","releaseEdit"]);
  assert.deepEqual(copies,[["original","変更後",[]]]);
});

async function modePanel(agent="claude") {
  const {Panel,newCompose,nativeSubmit,individualButton,suggestions,composerOptions,row,clicks,buttons}=await queuePanel();
  const {v,q,cx,calls,tasks}=panel();
  v.navigationStamp=1;
  v.sidebarScope="host A";
  Object.setPrototypeOf(v,Panel.prototype);
  Object.assign(v,{mode:"home",ready:true,chatWidth:580,groupTranscriptVisible:()=>true,
    composerPlanFocus:{is_focused:()=>false},agentOptions:[{agent,installed:true}]});
  Object.assign(cx,{stop_propagation(){},sleep:async()=>{}});
  Object.assign(v.chat,{agent,model:"m",session:"s",launch:"l",cwd:"/work",running:false});
  Object.assign(v.bot,{agent,revision:5,permission:"ask"});
  Object.assign(v.data,{rooms:[],bots:[v.bot,{id:"other",name:"Other"}],chats:[v.chat],messages:[],
    composerMode:{agent,chat:v.cid,version:7,mode:"default",enabled:true,canExit:false}});
  q.cards=[];
  const storage=new Map();
  v.drafts=new ChatDrafts({getItem:k=>storage.get(k),setItem:(k,val)=>storage.set(k,val),removeItem:k=>storage.delete(k)});
  const key=draftKey(v.host,v.data,v.chat);
  v.drafts.open(key);
  newCompose(v,key);
  v.compose.focus=true;
  let text="",caret=0,focused=0;
  const input=v.inputs.message={value:()=>text,set_value:value=>{text=value;caret=text.length;},
    set_selected_range:range=>{caret=range.start;},selected_range:()=>({start:caret,end:caret}),focus:()=>{focused++;}};
  const write=(value,pos=value.length)=>{
    input.set_value(value);caret=pos;v.drafts.edit(value);v.compose.hidden=null;
  };
  const enter=(secondary=false)=>{nativeSubmit(v,{secondary},cx);v.compose.held=false;return tasks.at(-1);};
  const sendButton=()=>{clicks.clear();individualButton(v);return buttons.get("send");};
  const clickSend=()=>{
    clicks.clear();individualButton(v);clicks.get("send")(cx,{click_count:1});return tasks.at(-1);
  };
  const draw=()=>{
    clicks.clear();buttons.clear();
    const foot=row();
    composerOptions(v,foot,null,row(),row());
    return foot;
  };
  const pick=()=>{clicks.clear();suggestions(v,row());clicks.get("choice-0")(cx);return tasks.at(-1);};
  v.rpc.call=async(method,p)=>{
    calls.push({method,...p});
    if (method==="chat.setInteractionMode") return {...v.data.composerMode,mode:p.mode,canExit:p.mode==="plan",
      version:p.expectedChat.interactionVersion+1};
    return {message:3};
  };
  return {v,cx,calls,tasks,input,write,enter,clickSend,sendButton,draw,pick,clicks,buttons,focusCount:()=>focused};
}

test("a busy composer can change just its own permission without sending the draft", async () => {
  for (const pending of ["running", "queued"]) {
    const {v, cx, calls, tasks, clicks, draw, write, input} = await modePanel();
    v.editorFocus = {focus() {}};
    v.chat[pending] = true;
    v.bot.permission = "full-access";
    write("下書き", 3);
    v.rpc.call = async (method, p) => {
      calls.push({method, ...p});
      return {chat: p.chat, ...p.expected, permission: p.permission};
    };
    draw();
    clicks.get("composer-access")(cx);
    draw();
    clicks.get("access-ask")(cx);
    await tasks.at(-1);
    assert.equal(calls.length, 1);
    assert.equal(calls[0].method, "chat.configure");
    assert.equal(calls[0].chat, v.cid);
    assert.equal(calls[0].permission, "ask");
    assert.ok(!("agent" in calls[0]) && !("model" in calls[0]));
    assert.equal(input.value(), "下書き");
    v.bot.shareViewer = true;
    draw();
    assert.ok(!clicks.has("composer-access"));
  }
});

test("plan selection keeps the surrounding draft, reply and caret; the overflow chip exits without posting",async()=>{
  const {v,cx,calls,input,write,pick,draw,buttons,clicks,focusCount,tasks}=await modePanel();
  const reply={id:4,name:"B",text:"quote"};
  v.drafts.update({reply,files:["x"]});
  write("🐳 前 /pl 後","🐳 前 /pl".length);
  await pick();
  assert.equal(input.value(),"🐳 前 後");
  assert.equal(input.selected_range().start,"🐳 前 ".length);
  assert.equal(v.drafts.state.reply,reply);
  assert.deepEqual(v.drafts.state.files,["x"]);
  assert.equal(calls.length,1);
  assert.deepEqual(calls[0],{method:"chat.setInteractionMode",...selection(v),mode:"plan",
    expectedChat:{...selection(v).expectedChat,interactionVersion:7}});
  assert.equal(composerMode(v).version,8);
  const foot=draw();
  const chip=buttons.get("cancel-plan");
  assert.equal(chip.label,"✎ Plan");
  assert.ok(foot.children.indexOf(chip)>foot.children.indexOf(buttons.get("composer-access")));
  chip.on_hoverHandler(true,cx);draw();assert.equal(buttons.get("cancel-plan").label,"× Plan");
  chip.on_hoverHandler(false,cx);v.composerPlanFocus.is_focused=()=>true;
  v.chatWidth=220;
  assert.ok(toolbarLayout(166,{},["plan"]).hidden.has("plan"));
  v.editorFocus={focus(){}};
  draw();clicks.get("composer-more")(cx);draw();
  assert.equal(buttons.get("cancel-plan").label,"× Plan");
  assert.ok(buttons.get("composer-more").children[0].children.includes(buttons.get("cancel-plan")));
  const exit=buttons.get("cancel-plan").on_key_downHandler;
  exit({keystroke:"enter"},cx);exit({keystroke:"enter"},cx);
  await Promise.all(tasks);
  assert.equal(v.composerMore,false);
  assert.equal(focusCount(),2);
  assert.deepEqual(calls.map(r=>[r.method,r.mode,r.expectedChat.interactionVersion]),
    [["chat.setInteractionMode","plan",7],["chat.setInteractionMode","default",8]]);
  assert.equal(input.value(),"🐳 前 後");
  draw();assert.ok(!buttons.has("cancel-plan"));
});

test("standalone plan and default never post, never consume replies and reject attachments",async()=>{
  const {v,calls,cx,write,enter,input,tasks}=await modePanel("codex");
  const reply={id:4,name:"B",text:"quoted /plan"};
  v.drafts.update({reply,files:["x"]});
  write("/plan");await enter();v.send(cx);
  assert.equal(calls.length,0);
  assert.match(v.error,/添付/);
  assert.equal(input.value(),"/plan");
  v.drafts.update({files:[]});
  await enter();
  assert.equal(input.value(),"");
  write("/PLAN \r\n");
  v.send(cx);v.send(cx);await Promise.all(tasks);
  write("/default");await enter();
  assert.equal(v.drafts.state.reply,reply);
  assert.deepEqual(calls.map(r=>[r.mode,r.expectedChat.interactionVersion,r.body]),
    [["plan",7,undefined],["plan",8,undefined],["default",9,undefined]]);
  for (const text of [" /plan","/planfile","> /plan","a /plan","/plan/foo"]) assert.ok(!modeCommand(v,text));
  v.chat.agent="claude";
  assert.ok(!modeCommand(v,"/default"));
});

test("plan prefix confirms before sending quoted text, references and attachments; later sends use the saved version",async()=>{
  const {v,calls,cx,write,enter,input,tasks}=await modePanel("codex");
  v.chat.running=true;
  v.bot.follow="steer";
  v.drafts.update({reply:{id:4,name:"B",text:"/plan"},files:["x"]});
  v.compose.attach.set("x",{ready:true});
  const text="/Plan\n  [Bot: Other](bot:other) へ";
  write(text);
  v.send(cx,true);
  assert.deepEqual(calls.map(r=>r.method),["chat.setInteractionMode"]);
  await Promise.all(tasks);
  assert.equal(input.value(),"");
  assert.equal(calls[1].method,"chat.sendReferenced");
  assert.equal(calls[1].body,"> Replying to the earlier message from B:\n> /plan\n\n"+text+"\n添付ファイル  x");
  assert.deepEqual(calls[1].attachments,["x"]);
  assert.equal(calls[1].references[0].bot,"other");
  assert.equal(v.drafts.state.reply,undefined);
  write("次も");await enter();
  write("/default 通常");await enter();
  assert.deepEqual(calls.map(r=>[r.method,r.expectedChat.interactionVersion]),[
    ["chat.setInteractionMode",7],["chat.sendReferenced",8],["chat.sendChecked",8],
    ["chat.setInteractionMode",8],["chat.sendChecked",9]]);
  assert.ok(calls.filter(r=>r.body).every(r=>!r.steer && !r.forceSteer && r.delivery==="queue-if-active"));
});

test("plan command refuses stale, unsupported, closed and staged targets, invalid drafts and IME",async()=>{
  for (const invalidate of [
    v=>delete v.data.composerMode,v=>v.data.composerMode.version=-1,v=>v.data.composerMode.chat="other",
    v=>v.data.composerMode.enabled=false,v=>v.chat.kind="worker",v=>v.bot.shareViewer=true,
    v=>v.chat.pending_agent="codex",v=>v.chat.staged_target="other",v=>v.compose.nextAgent={agent:"codex"},
    v=>v.host.key="different",v=>v.data.environmentId="different",v=>v.data.root="/other",v=>v.chat.closed=true,
    v=>v.compose.composing=true,v=>v.editQueue={},v=>v.offline=true,v=>v.chat.agent="agy",
  ]) {
    const {v,cx,calls,write,input}=await modePanel();
    write("/plan");invalidate(v);v.send(cx);
    assert.equal(calls.length,0,String(invalidate));
    assert.equal(input.value(),"/plan");
  }
  const {v,cx,calls,write}=await modePanel();
  for (const text of ["/plan /compact","/plan [Bot: lost](bot:lost)","/plan "+"x".repeat(32000)]) {
    write(text);v.send(cx);
    assert.ok(v.error);
  }
  v.drafts.update({files:["x"]});write("/plan 本文");v.send(cx);
  assert.equal(calls.length,0);
});

test("plan changes reject failures, competing snapshots, host switches, cancellation and draft edits before posting",async()=>{
  for (const scenario of ["refused","unknown","wrong","later","changed","session","rpc","close","edit","cancel"]) {
    const {v,write,input,calls,enter}=await modePanel();
    write("/plan 原文");
    const reply={id:4,name:"B",text:"quoted"};
    v.drafts.update({reply});
    let resolve,reject;
    v.rpc.call=async(method,p)=>{
      calls.push({method,...p});
      if (method!=="chat.setInteractionMode") return {message:3};
      return new Promise((yes,no)=>{resolve=yes;reject=no;});
    };
    const done=enter();
    const result={...v.data.composerMode,version:8,mode:"plan",canExit:true};
    if (scenario==="refused") reject(Error("refused"));
    if (scenario==="unknown") reject(Object.assign(Error("lost"),{code:"agent_session_operation_unknown"}));
    if (scenario==="wrong") result.agent="codex";
    if (scenario==="later") v.data.composerMode={...v.data.composerMode,version:9};
    if (scenario==="changed") v.host.key="new";
    if (scenario==="session") v.chat.session="other";
    if (scenario==="rpc") v.rpc={call:()=>assert.fail()};
    if (scenario==="close") v.closed=true;
    if (scenario==="edit") write("新しい下書き");
    if (scenario==="cancel") v.compose.submission.cancel();
    resolve(result);await done;
    assert.equal(calls.length,1,scenario);
    assert.equal(input.value(),scenario==="edit"?"新しい下書き":"/plan 原文");
    assert.equal(v.drafts.state.reply,reply);
    assert.equal(v.busy,false);
    assert.ok(!unconfirmed(v));
  }
});

test("lost plan post reuses the admitted version and nonce without overwriting a later exit",async()=>{
  const {v,write,input,calls,enter}=await modePanel();
  write("/plan 原文");
  const send=v.rpc.call;
  v.rpc.call=async(method,p)=>{
    const result=await send(method,p);
    if (calls.length===2) throw Object.assign(Error("lost"),{code:"agent_session_operation_unknown"});
    return result;
  };
  await enter();
  assert.equal(input.value(),"/plan 原文");
  assert.equal(composerMode(v).mode,"plan");
  v.data.composerMode={...v.data.composerMode,version:9,mode:"default"};
  await enter();
  assert.deepEqual(calls.map(r=>r.method),["chat.setInteractionMode","chat.sendChecked","chat.sendChecked"]);
  assert.equal(calls[1].nonce,calls[2].nonce);
  assert.equal(calls[2].expectedChat.interactionVersion,8);
  assert.equal(composerMode(v).mode,"default");
});

test("plan chip only clears a saved read-only mode; stale clicks and failed picks keep the draft",async()=>{
  const {v,cx,calls,input,write,pick,draw,buttons,clicks,tasks}=await modePanel("codex");
  v.bot.permission="read";
  v.data.composerMode={...v.data.composerMode,enabled:false,canExit:true,mode:"plan"};
  write("/default 本文");
  v.send(cx);
  assert.equal(calls.length,0);
  draw();
  const stale=clicks.get("cancel-plan");
  v.data.composerMode={...v.data.composerMode,version:8,canExit:false};
  stale(cx);draw();clicks.get("cancel-plan")(cx);
  assert.equal(calls.length,0);
  v.data.composerMode={...v.data.composerMode,canExit:true};
  draw();clicks.get("cancel-plan")(cx);await Promise.all(tasks);
  assert.equal(calls[0].mode,"default");
  assert.equal(calls[0].expectedChat.effectivePermission,"read");
  assert.equal(input.value(),"/default 本文");
  draw();assert.ok(!buttons.has("cancel-plan"));
  v.bot.permission="ask";
  v.data.composerMode={...v.data.composerMode,version:10,enabled:true,mode:"default",canExit:false};
  v.rpc.call=async()=>{throw Error("changed");};
  write("左 /pl 右",5);
  await pick();
  assert.match(v.error,/changed/);
  assert.equal(input.value(),"左 /pl 右");
  assert.equal(v.drafts.state.body,input.value());
  assert.equal(composerMode(v).mode,"default");
});

test("lost posts after a plan change use the old receipt once and require explicit resubmission if absent",async()=>{
  for (const prefix of [true,false]) for (const received of ["visible","resolved","absent","unknown","withdrawn","cancel"]) {
    const {v,write,input,calls,enter}=await modePanel();
    const text=prefix?"/plan 原文":"原文";
    write(text);
    v.drafts.update({reply:{id:1,name:"B",text:"quote"}});
    const send=v.rpc.call;
    let first,posts=0;
    v.rpc.call=async(method,p)=>{
      const result=await send(method,p);
      if (method==="chat.setInteractionMode") return result;
      posts++;
      if (!first) {
        first=p;
        throw Object.assign(Error("lost"),{code:"agent_session_operation_unknown"});
      }
      if (first.nonce===p.nonce) {
        assert.deepEqual(p.expectedChat,first.expectedChat);
        assert.equal(p.body,first.body);
        if (received==="absent") throw Error("interactionVersionChanged: 未受付");
        if (received==="unknown") throw Object.assign(Error("interactionVersionChanged: 通信障害"),
          {code:"remote_runtime_unavailable"});
        if (received==="withdrawn") return {outcome:"withdrawn"};
        return {message:1,replayed:true,outcome:"accepted"};
      }
      return result;
    };
    await enter();
    const receipt=unconfirmed(v);
    assert.equal(receipt.nonce,first.nonce);
    v.data.composerMode={...v.data.composerMode,version:9,mode:"default"};
    if (received==="visible") v.data.messages.push({chat:v.cid,nonce:first.nonce});
    if (received==="resolved") receipt.resolved=true;
    if (received==="cancel") receipt.removing=true;
    v.host.key="other";
    assert.ok(!unconfirmed(v));
    v.host.key="here";
    await enter();
    assert.equal(posts,received==="cancel"?1:2);
    assert.equal(composerMode(v).mode,"default");
    assert.equal(calls.filter(r=>r.method==="chat.setInteractionMode").length,Number(prefix));
    if (["visible","resolved"].includes(received)) {
      assert.equal(input.value(),"");
      assert.equal(v.queueReceipts.size,0);
    } else {
      assert.equal(input.value(),text);
      assert.equal(v.drafts.state.reply.text,"quote");
      if (received==="unknown" || received==="cancel") {
        assert.equal(unconfirmed(v).nonce,first.nonce);
      } else {
        assert.equal(v.queueReceipts.size,0);
        if (received==="absent") assert.match(v.error,/未受付/);
        await enter();
        assert.notEqual(calls.at(-1).nonce,first.nonce);
        assert.equal(calls.at(-1).expectedChat.interactionVersion,prefix?10:9);
        assert.equal(input.value(),"");
      }
    }
  }
});

test("import cards keep their omissions and use the owner's version after leaving plan mode",async()=>{
  const {v,cx,calls,write,enter,tasks}=await modePanel();
  const message={id:99,chat:v.cid,card:{botImportPlan:{items:[{what:"A",group:"comes"},{what:"B",group:"changed"}]}}};
  v.data.messages.push(message);
  const card=()=>importPlanAction(v,message);
  const stale=card();
  stale.skip[1]=true;
  write("/plan");await enter();
  stale.send(cx);card().send(cx);
  assert.match(v.error,/解除/);
  assert.equal(calls.length,1);
  const chip=await queuePanel();
  chip.composerOptions(v,chip.row(),null,chip.row(),chip.row());
  chip.clicks.get("cancel-plan")(cx);
  await Promise.all(tasks);
  const after=card();
  assert.equal(after.skip[1],true);
  v.host.key="other";
  after.send(cx);v.host.key="here";
  stale.send(cx);assert.equal(calls.length,2);
  after.send(cx);after.send(cx);
  await Promise.all(tasks);
  assert.equal(calls.length,3);
  const p=calls.at(-1);
  assert.equal(p.method,"chat.sendChecked");
  assert.equal(p.nonce,"import-99");
  assert.deepEqual(p.selected,[0]);assert.match(p.body,/\nB$/);
  assert.equal(p.botId,v.bot.id);
  assert.deepEqual(p.expectedChat,{...selection(v).expectedChat,interactionVersion:9});
  assert.ok(!v.compose.submission);
  v.data.messages.push({id:100,chat:v.cid,role:"owner"});
  card().send(cx);assert.equal(calls.length,3);
});

test("the same explicit agent retains plan and the chosen destination behind a different queued agent",async()=>{
  for (const target of ["claude","codex",null]) {
    const {v,cx,calls,draw,clicks,buttons,write,enter}=await modePanel();
    Object.assign(v.data.composerMode,{mode:"plan",canExit:true});
    v.data.switchProtocol=1;v.agentOptions.push({agent:"codex",installed:true});
    v.bot.follow="steer";v.chat.running=true;
    v.data.queue.cards=[{...card(1),another:true,agent:"codex"}];
    draw();clicks.get("composer-model")(cx);draw();
    clicks.get("queue-agent-"+(target||"clear"))(cx);
    draw();
    assert.equal(buttons.has("cancel-plan"),target!=="codex");
    if (target) {
      v.drafts.update({reply:{id:4,name:"B",text:"quote"}});
      write("/plan 本文");await enter();
      assert.equal(calls.length,0);
      assert.equal(v.drafts.state.reply.text,"quote");
    }
    write("本文");
    assert.equal(primary(v).steer,false);
    await enter();
    assert.equal(calls.length,1);
    assert.equal(calls[0].targetSelection?.agent,target??undefined);
    assert.equal(calls[0].expectedChat.interactionVersion,7);
    assert.equal(calls[0].steer,false);assert.ok(!calls[0].forceSteer);
    assert.ok(!v.compose.nextAgent);
  }
});

test("connector side view keeps plan in the toolbar or overflow without enabling model edits",async()=>{
  for (const width of [220,580]) {
    const {v,cx,draw,buttons,clicks,focusCount,tasks,calls}=await modePanel();
    Object.assign(v.data.composerMode,{mode:"plan",canExit:true});
    v.width=980;v.chatWidth=width;v.editorFocus={focus(){}};
    draw();assert.ok(buttons.has("cancel-plan"));
    v.mode="connectors";v.connectors={};
    v.groupTranscriptVisible=()=>!v.connectors.add && v.width>=708;
    draw();
    assert.ok(!buttons.has("composer-model") && !buttons.has("composer-access"));
    const exit=clicks.get("cancel-plan");
    v.connectors.add=true;draw();exit(cx);
    assert.ok(!buttons.has("cancel-plan"));assert.equal(calls.length,0);
    v.connectors.add=false;draw();
    if (width===220) {
      clicks.get("composer-more")(cx);draw();
      assert.ok(buttons.get("composer-more").children[0].children.includes(buttons.get("cancel-plan")));
    }
    clicks.get("cancel-plan")(cx);await Promise.all(tasks);
    assert.equal(focusCount(),1);assert.equal(calls.length,1);assert.equal(calls[0].mode,"default");
    v.mode="home";draw();assert.ok(!buttons.has("cancel-plan"));
  }
});

test("mode picks replace matching suffixes and one separator, retaining unmatched prose and line breaks",async()=>{
  for (const [left,right,kept] of [
    ["/pl","an 後","後"],["/PL","AN日本語","日本語"],["/pl","an  後"," 後"],
    ["/plan","\n次","\n次"],["/pl","ant 後","ant 後"],["/pl","📝","📝"],["/def","ault 本文","本文"],
  ]) {
    const {v,write,input,pick,calls}=await modePanel("codex");
    const before="🐳 前 ";
    const reply={id:3,text:"引用",name:"A"};
    v.drafts.update({reply,files:["x"]});
    write(before+left+right,before.length+left.length);
    await pick();
    assert.equal(input.value(),before+kept);
    assert.equal(input.selected_range().start,before.length);
    assert.equal(v.drafts.state.reply,reply);assert.deepEqual(v.drafts.state.files,["x"]);
    assert.equal(calls.length,1);assert.equal(calls[0].mode,left==="/def"?"default":"plan");
  }
});

test("plan checks the 128-reference limit before a send button or Enter changes the setting",async()=>{
  for (const action of ["enter","clickSend"]) for (const count of [128,129]) {
    const ui=await modePanel();
    const {v,write,input,calls}=ui;
    const reply={id:3,text:"引用",name:"A"};
    v.drafts.update({reply});
    const raw="/plan "+"[Bot: Other](bot:other) ".repeat(count);
    write(raw);await ui[action]();
    if (count===129) {
      assert.equal(calls.length,0);
      assert.equal(input.value(),raw);
      assert.equal(v.drafts.state.reply,reply);
    } else {
      assert.deepEqual(calls.map(c=>c.method),["chat.setInteractionMode","chat.sendReferenced"]);
      assert.equal(calls[1].references.length,128);
      assert.equal(input.value(),"");
    }
  }
});

test("an explicit running mode blocks steer after chip exit, approval or a Codex default command",async()=>{
  for (const [agent,exit,turnMode] of [["claude","chip","plan"],["codex","chip","plan"],
    ["claude","approval","plan"],["codex","command","default"]]) {
    const ui=await modePanel(agent);
    const {v,draw,clicks,cx,tasks,buttons,write,sendButton,clickSend,enter,calls}=ui;
    v.chat.running=true;
    const q=v.data.queue;
    q.turnInteractionMode=turnMode;
    Object.assign(v.data.composerMode,{mode:"plan",canExit:true});
    draw();assert.ok(buttons.has("cancel-plan"));
    if (exit==="chip") {
      clicks.get("cancel-plan")(cx);await Promise.all(tasks);
    } else if (exit==="approval") {
      Object.assign(v.data.composerMode,{mode:"default",version:8,canExit:false});
    } else {
      write("/default 通常");await enter();
      assert.equal(calls.at(-1).expectedChat.interactionVersion,8);
    }
    draw();assert.ok(!buttons.has("cancel-plan"));
    for (const follow of ["steer","queue"]) for (const action of ["enter","alternate","click"]) {
      v.bot.follow=follow;
      write("続き");
      const button=sendButton();
      assert.equal(button.label,"⇡");
      assert.equal(button.accessibility_labelText,"順番待ちに追加");
      assert.doesNotMatch(button.tooltipText,/追記/);
      const previous=calls.length;
      if (action==="click") await clickSend();else await enter(action==="alternate");
      assert.equal(calls.length,previous+1);
      const p=calls.at(-1);
      assert.equal(p.method,"chat.sendChecked");
      assert.equal(p.expectedChat.interactionVersion,8);
      assert.equal(p.steer,false);assert.equal(p.delivery,"queue-if-active");assert.ok(!p.forceSteer);
      assert.equal(q.turnInteractionMode,turnMode);
    }
    v.bot.follow="steer";
    write("新しい通常ターン");
    v.data.queue={...q,chat:"other"};
    assert.equal(primary(v).steer,true);
    v.data.queue={...q,turn:null};
    assert.equal(primary(v).steer,true);
    v.data.queue={...q,turn:10,turnInteractionMode:null};
    assert.equal(sendButton().accessibility_labelText,"実行中に追記");
    await enter();assert.equal(calls.at(-1).steer,true);
    v.bot.follow="queue";write("強制追記");await enter(true);
    assert.ok(calls.at(-1).forceSteer);
  }
});

test("pending home switch hides the old plan, blocks new targets, and only queues ordinary text",async()=>{
  for (const running of [true,false]) for (const follow of ["steer","queue"]) {
    const {v,cx,calls,buttons,clicks,draw,write,enter,clickSend,sendButton,input}=await modePanel("codex");
    Object.assign(v.chat,{running,queued:!running});
    Object.assign(v.data.composerMode,{mode:"plan",canExit:true});
    v.data.switchProtocol=1;
    v.agentOptions.push({agent:"claude",installed:true});
    v.bot.follow=follow;
    draw();clicks.get("composer-model")(cx);draw();
    const stalePick=clicks.get("queue-agent-claude");
    clicks.get("queue-agent-codex")(cx);
    const previous=v.compose.nextAgent;
    Object.assign(v.bot,{agent:"claude",revision:6});
    Object.assign(v.chat,{pending_agent:"claude",switch_permission:"ask"});
    Object.assign(v.data.composerMode,{enabled:false,canExit:false});
    write("宛先確認");
    draw();assert.ok(!buttons.has("cancel-plan"));
    assert.ok(!buttons.has("composer-model"));
    assert.ok(buttons.has("queue-agent-clear"));
    stalePick(cx);
    assert.equal(v.compose.nextAgent,previous);
    await enter(true);await clickSend();
    assert.equal(calls.length,0);assert.equal(input.value(),"宛先確認");
    assert.match(sendButton().tooltipText,/指定を解除/);
    draw();clicks.get("queue-agent-clear")(cx);draw();
    assert.ok(!buttons.has("queue-agent-clear") && !buttons.has("composer-model"));
    chooseQueueAgent(v,"codex");chooseQueueAgent(v,"claude");
    assert.ok(!v.compose.nextAgent);
    for (const text of ["/plan","/default 本文","/compact"]) {
      write(text);await enter();assert.equal(input.value(),text);
    }
    assert.equal(calls.length,0);
    for (const action of ["click","enter","alternate"]) {
      write("次の担当へ");
      const button=sendButton();
      assert.equal(button.accessibility_labelText,running?"順番待ちに追加":"送信");
      assert.doesNotMatch(button.tooltipText,/追記/);
      if (action==="click") await clickSend();else await enter(action==="alternate");
      const p=calls.at(-1);
      assert.equal(p.method,"chat.sendChecked");
      assert.equal(p.expectedChat.interactionVersion,7);
      assert.equal(p.expectedChat.botRevision,6);
      assert.equal(p.expectedChat.agent,"codex");
      assert.equal(p.steer,false);assert.equal(p.delivery,"queue-if-active");
      assert.ok(!p.forceSteer && !p.options && !p.targetSelection && !p.stagedTarget);
    }
    assert.equal(calls.length,3);
    for (const key of ["pending_agent","switch_permission"]) {
      const previous=v.chat[key];
      delete v.chat[key];
      draw();assert.ok(!buttons.has("cancel-plan") && !buttons.has("composer-model"));
      assert.equal(primary(v).steer,false);
      v.chat[key]=previous;
    }
    delete v.chat.pending_agent;delete v.chat.switch_permission;
    if (running) {
      v.chat.agent="claude";
      Object.assign(v.data.composerMode,{agent:"claude",mode:"default",version:8,enabled:true});
    } else {
      v.bot.agent="codex";
      Object.assign(v.data.composerMode,{enabled:true,canExit:true});
    }
    draw();assert.equal(buttons.has("cancel-plan"),!running);
    clicks.get("composer-model")(cx);draw();assert.ok(buttons.has("queue-agent-codex"));
    write("続き");
    assert.equal(primary(v).steer,running && follow==="steer");
  }
});

async function switchingHome() {
  const ui=await modePanel("codex");
  const {v,input,calls}=ui;
  input.tokens=()=>[];
  v.data.groupBindingProtocol=1;
  v.data.queue.turn=null;
  v.data.messages=[{id:9,chat:v.cid,role:"agent",body:"回答",delivery:"sent"}];
  Object.assign(v.chat,{pending_agent:"claude",switch_permission:"ask"});
  Object.assign(v.bot,{agent:"claude",revision:6});
  Object.assign(v.data.composerMode,{mode:"plan",enabled:false,canExit:false});
  v.rpc.call=async(method,p)=>{
    calls.push({method,...p});
    if (method==="chat.fork") {
      if (v.chat.running || v.chat.queued) throw Error("busy");
      return {chat:"fork",message:42};
    }
    if (method==="chat.sideStatus") return {status:"delivered"};
    throw Error(method);
  };
  return ui;
}

function settleHome(v,complete=false) {
  delete v.chat.pending_agent;
  delete v.chat.switch_permission;
  if (complete) v.chat.agent=v.bot.agent;
  else v.bot.agent=v.chat.agent;
  Object.assign(v.data.composerMode,{agent:v.chat.agent,enabled:true,mode:complete?"default":"plan",canExit:!complete});
}

test("a host with fork source checks cannot receive an unbound side draft during reload",async()=>{
  for (const source of [undefined,{chat:"other",agent:"codex",throughItemId:9},
      {chat:"same",agent:"claude",throughItemId:9},{chat:"same",agent:"codex",throughItemId:null}]) {
    const {v,calls,input,write,clickSend}=await switchingHome();
    settleHome(v);
    v.data.forkSourceProtocol=1;
    if (source?.chat==="same") source.chat=v.cid;
    v.data.forkAvailability={chat:v.cid,allowed:true,source};
    write("/side 質問");
    await clickSend();
    assert.equal(calls.length,0);
    assert.equal(input.value(),"/side 質問");
    assert.match(v.error,/分岐元/);
  }
});

test("a side retry can find its receipt after a rewind removed the last answer",async()=>{
  const {v,calls,input,write,clickSend}=await switchingHome();
  settleHome(v);
  const source={chat:v.cid,agent:v.chat.agent,model:"test",launch:null,throughItemId:9,switching:false};
  v.data.forkSourceProtocol=1;
  v.data.forkAvailability={chat:v.cid,allowed:true,source};
  const call=v.rpc.call;
  v.rpc.call=async(method,p)=>{
    const response=await call(method,p);
    if (calls.length===1) throw Error("reply lost");
    return response;
  };
  write("/side 質問");
  await clickSend();
  assert.equal(input.value(),"/side 質問");
  v.data.forkAvailability.source={...source,throughItemId:null};
  await clickSend();
  assert.deepEqual(calls.map(c=>c.method),["chat.fork","chat.fork","chat.sideStatus"]);
  assert.equal(calls[0].nonce,calls[1].nonce);
  assert.equal(calls[1].expectedSource.throughItemId,null);
  assert.equal(input.value(),"");
});

test("side and btw fork without posting to the home or changing Plan after a switch is cancelled",async()=>{
  for (const cmd of ["side","btw"]) for (const prefix of ["","  ","> 引用\n\n"]) {
    for (const body of ["","質問"]) for (const action of ["enter","clickSend","candidate"]) {
      const {v,cx,calls,input,write,pick,enter,clickSend}=await switchingHome();
      write(prefix+"/");
      assert.deepEqual(promptChoices(v).options.map(i=>i.cmd),["side","btw"]);
      settleHome(v);
      const source={chat:v.cid,agent:v.chat.agent,model:"test",launch:null,throughItemId:9,switching:false};
      v.data.forkSourceProtocol=1;
      v.data.forkAvailability={chat:v.cid,allowed:true,source};
      if (action==="candidate") {
        write(prefix+"/"+cmd.slice(0,2));
        await pick();
        assert.equal(input.value(),prefix+"/"+cmd+" ");
        write(input.value()+body);
      } else write(prefix+"/"+cmd+(body?" "+body:""));
      assert.equal(primary(v).reason,"");
      if (action==="clickSend") await clickSend();
      else {
        // A finished command with its picker dismissed submits on the first Enter.
        if (!body && action==="enter") assert.ok(keyAction(v,"escape",{},cx,"enter"));
        await enter();
      }
      const question=prefix.trim() ? (prefix+body).trim() : body;
      assert.deepEqual(calls.map(c=>c.method),question?["chat.fork","chat.sideStatus"]:["chat.fork"]);
      assert.equal(calls[0].chat,v.cid);
      assert.equal(calls[0].question,question);
      assert.deepEqual(calls[0].expectedSource,source);
      assert.equal(calls[0].expectedEnvironment,"wsl");
      assert.equal(calls[0].expectedRoot,"/here");
      if (question) {
        assert.equal(calls[1].destination,"fork");
        assert.equal(calls[1].nonce,calls[0].nonce);
      }
      assert.equal(input.value(),"");
      assert.equal(v.chat.agent,"codex");
      assert.equal(v.data.composerMode.mode,"plan");
      assert.equal(v.data.composerMode.version,7);
    }
  }
});

test("a side picker completes once and a separate submission only forks empty during a home switch",async()=>{
  for (const token of ["/","/si","/bt","/side","/btw"]) for (const prefix of ["","  ","> 引用\n\n"]) {
    for (const action of ["click","tab","enter"]) {
      const {v,cx,calls,input,write,pick,enter,clickSend}=await switchingHome();
      const completed=prefix+(token.startsWith("/b")?"/btw ":"/side ");
      for (const submit of [enter,clickSend]) for (const question of ["","質問"]) {
        calls.length=0;
        write(prefix+token);
        assert.ok(promptChoices(v));
        if (action==="click") await pick();
        else if (action==="tab") assert.ok(dispatchInput(v,"tab",{},cx,"enter","action"));
        else {
          assert.ok(dispatchInput(v,"enter",{},cx,"enter","native"));
          assert.ok(dispatchInput(v,"enter",{},cx,"enter","action"));
          assert.ok(dispatchInput(v,"enter",{is_held:true},cx,"enter","native"));
          v.compose.held=false;
        }
        assert.equal(input.value(),completed);
        assert.equal(v.drafts.state.body,completed);
        assert.deepEqual(input.selected_range(),{start:completed.length,end:completed.length});
        assert.equal(promptChoices(v),undefined);
        assert.deepEqual(calls,[]);
        if (question) write(input.value()+question);
        await submit();
        const expected=prefix.trim()?(prefix+question).trim():question;
        assert.equal(v.chat.pending_agent,"claude");
        assert.equal(v.chat.switch_permission,"ask");
        assert.equal(v.data.composerMode.mode,"plan");
        assert.equal(v.data.composerMode.version,7);
        if (expected) {
          assert.deepEqual(calls,[]);
          assert.equal(input.value(),completed+question);
          assert.match(primary(v).reason,/Codex（m）/);
        } else {
          assert.deepEqual(calls.map(c=>c.method),["chat.fork"]);
          assert.equal(calls[0].question,"");
          assert.equal(input.value(),"");
        }
      }
    }
  }
});

test("unavailable side picks never submit and alternate send chords also complete a ready pick",async()=>{
  for (const [key,mode] of [["enter","enter"],["ctrl-enter","enter"],["ctrl-enter","mod-enter"],["shift-enter","shift-enter"]]) {
    const {v,cx,calls,input,write}=await switchingHome();
    write("/si");
    for (const offer of [{allowed:false},{workingDirectory:false}]) {
      v.data.forkAvailability={chat:v.cid,...offer};
      assert.ok(promptChoices(v).options[0].unavailable);
      assert.ok(keyAction(v,key,{},cx,mode));
      assert.equal(input.value(),"/si");
    }
    v.data.forkAvailability={chat:"another",allowed:false};
    v.sidePlacement={};
    assert.ok(keyAction(v,key,{},cx,mode));
    assert.equal(input.value(),"/si");
    v.sidePlacement=null;
    assert.ok(keyAction(v,key,{},cx,mode));
    assert.equal(input.value(),"/side ");
    assert.deepEqual(calls,[]);
  }
});

test("the home switch keeps rejected and undelivered forks in the draft without fallback",async()=>{
  for (const reason of ["running","queued","failed","files","reference","host","target","sidecar","btwx"]) {
    const {v,calls,input,write,enter}=await switchingHome();
    if (!["target","sidecar","btwx"].includes(reason)) settleHome(v);
    const raw=reason==="reference"?"/side [Bot: Other](bot:other)":
      ["sidecar","btwx"].includes(reason)?"/"+reason+" 質問":"/side 質問";
    write(raw);
    if (reason==="running" || reason==="queued") v.chat[reason]=true;
    if (reason==="files") v.drafts.update({files:["x"]});
    if (reason==="host") v.host.key="elsewhere";
    if (reason==="target") v.compose.nextAgent={agent:"codex"};
    if (reason==="failed") {
      const call=v.rpc.call;
      v.rpc.call=async(method,p)=>{
        const result=await call(method,p);
        return method==="chat.sideStatus"?{status:"failed"}:result;
      };
    }
    await enter();
    assert.deepEqual(calls.map(c=>c.method),reason==="failed"?["chat.fork","chat.sideStatus"]:
      ["running","queued"].includes(reason)?["chat.fork"]:[],reason);
    assert.equal(input.value(),raw,reason);
    assert.equal(v.drafts.state.body,raw,reason);
  }
});

test("side completion replaces matching suffixes and a single space, preserving the rest and caret",async()=>{
  for (const prefix of ["","  ","> 引用\n\n"]) for (const action of ["enter","tab","click"]) {
    const {v,cx,calls,input,write,pick,enter}=await switchingHome();
    settleHome(v);
    for (const [left,right,token,tail] of [
      ["/si","de","/side ",""],["/bt","w 質問","/btw ","質問"],["/side"," 質問","/side ","質問"],
      ["/btw","  質問","/btw "," 質問"],["/s","iDE日本語","/side ","日本語"],["/bt","w\n質問","/btw ","\n質問"],
      ["/si","dent","/side ","dent"],["/bt","w!","/btw ","!"],["/si","de\t質問","/side ","\t質問"],
    ]) {
      calls.length=0;
      write(prefix+left+right,prefix.length+left.length);
      if (action==="click") await pick();
      else assert.ok(keyAction(v,action,{},cx,"enter"));
      const body=prefix+token+tail,pos=prefix.length+token.length;
      assert.equal(input.value(),body);
      assert.equal(v.drafts.state.body,body);
      assert.deepEqual(input.selected_range(),{start:pos,end:pos});
      assert.deepEqual(calls,[]);
      await enter();
      const question=(prefix+tail.trim()).trim();
      assert.deepEqual(calls.map(c=>c.method),question?["chat.fork","chat.sideStatus"]:["chat.fork"]);
      assert.equal(calls[0].question,question);
    }
  }
});

test("send shortcuts complete a leading side token even with text after the caret",async()=>{
  for (const [key,mode] of [["ctrl-enter","enter"],["ctrl-enter","mod-enter"],["ctrl-alt-enter","mod-enter"],
    ["shift-enter","shift-enter"],["ctrl-enter","shift-enter"]]) {
    const {v,cx,tasks,calls,input,write}=await switchingHome();
    settleHome(v);
    for (const prefix of ["","  ","> 引用\n\n"]) for (const [cmd,body] of [
      ["/side",""],["/btw",""],["/side"," 質問"],["/btw"," 質問"],
    ]) for (const at of [3,cmd.length]) {
      calls.length=0;
      write(prefix+cmd+body,prefix.length+at);
      assert.ok(promptChoices(v));
      assert.ok(keyAction(v,key,{},cx,mode));
      if (!prefix || mode==="enter") {
        assert.deepEqual(calls,[]);
        assert.equal(input.value(),prefix+cmd+" "+body.trim());
        const caret=prefix.length+cmd.length+1;
        assert.deepEqual(input.selected_range(),{start:caret,end:caret});
        assert.ok(keyAction(v,key,{},cx,mode));
      }
      await tasks.at(-1);
      const question=(prefix+body.trim()).trim();
      assert.deepEqual(calls.map(c=>c.method),question?["chat.fork","chat.sideStatus"]:["chat.fork"]);
      assert.equal(calls[0].question,question);
    }
  }
});

test("a different picked Agent blocks fork questions, including quote-only drafts, but not empty forks",async()=>{
  for (const mode of ["default","plan"]) for (const source of ["home","permission","pending","staged","next","same","both","complete"]) {
    const {v,write,input,enter,clickSend,calls,sendButton}=await switchingHome();
    if (["staged","next","same","complete"].includes(source)) {
      settleHome(v,source==="complete");
      if (source!=="complete") v.chat.kind="chat";
    }
    if (source==="permission") delete v.chat.pending_agent;
    if (source==="pending") delete v.chat.switch_permission;
    if (source==="staged") v.chat.staged_target=JSON.stringify({
      ...composerState(v.chat,v.bot),agent:"claude",cwd:v.chat.cwd,launch:v.chat.launch,
    });
    if (["next","same","both"].includes(source))
      v.compose.nextAgent={agent:source==="next"?"claude":"codex",scope:composeScope(v)};
    v.data.composerMode.mode=mode;
    const snapshot=()=>JSON.stringify([v.chat,v.compose.nextAgent,v.data.composerMode]);
    const original=snapshot();
    for (const submit of [enter,clickSend]) for (const cmd of ["/side","/btw"]) {
      for (const [text,question] of [[cmd+" 質問","質問"],["> 引用\n\n"+cmd+" ","> 引用"],[cmd+" ",""]]) {
        calls.length=0;
        write(text);
        const blocked=source==="both" || question && !["same","complete"].includes(source);
        if (blocked) {
          const reason=source==="both"?/指定を解除/:/Codex（m）.*通常の発言/;
          assert.match(sendButton().tooltipText,reason);
          v.error="";
          await submit();
          if (submit===enter) assert.match(v.error,reason);
          assert.deepEqual(calls,[]);
          assert.equal(input.value(),text);
          assert.equal(v.drafts.state.body,text);
        } else {
          await submit();
          assert.deepEqual(calls.map(c=>c.method),question?["chat.fork","chat.sideStatus"]:["chat.fork"]);
          assert.equal(calls[0].question,question);
          assert.equal(input.value(),"");
        }
        assert.equal(snapshot(),original);
      }
    }
  }
});

async function delayedChoice(source) {
  const ui=await switchingHome();
  const {v,cx,tasks,calls}=ui;
  settleHome(v);
  v.data.switchProtocol=1;
  v.rpc.session=1;
  v.seq=11;
  v.skipAgentConfirm=()=>true;
  const field={value:()=>"m",set_value(){}};
  if (source==="profile") {
    Object.assign(v,{mode:"edit",width:980,profile:{...v.bot},controlQueue:{pending:{}},
      initialSchedule:{},permission:"ask",agent:"claude",effort:""});
    v.inputs.model=field;
  } else {
    v.chat.kind="chat";
    v.composerSetup={...composerState(v.chat,v.bot),agent:"claude"};
    v.inputs.composerModel=field;
  }
  let resolve,reject,saved;
  const requests=[],call=v.rpc.call;
  v.rpc.call=async(method,p)=>{
    if (!["bot.controls","chat.stageAgent"].includes(method)) return call(method,p);
    requests.push({method,...p});
    return new Promise((yes,no)=>{resolve=yes;reject=no;});
  };
  const start=agent=>{
    if (source==="profile") { v.agent=agent;changeLaunch(v,cx); }
    else { v.composerSetup.agent=agent;saveChoice(v,cx,undefined,true); }
    saved=tasks.at(-1);
  };
  const finish=async(fail=false)=>{
    const request=requests.at(-1);
    assert.equal(request.method,source==="profile"?"bot.controls":"chat.stageAgent");
    if (fail) reject(Error("rejected"));
    else if (source==="profile") resolve({bot:v.bot.id,revision:request.revision+1,agent:request.updates.agent});
    else resolve({chat:request.chat,staged:request.agent===request.expected.agent?null:
      JSON.stringify({...request,cwd:v.chat.cwd,launch:v.chat.launch})});
    await saved;
  };
  const blocked=()=>{
    calls.length=0;
    for (const raw of ["/side 質問","> 引用\n\n/btw "]) {
      ui.write(raw);
      assert.match(ui.sendButton().tooltipText,/Codex（m）/);
      ui.clickSend();
      v.error="";
      ui.enter();
      assert.match(v.error,/Codex（m）/);
      assert.equal(ui.input.value(),raw);
      assert.equal(v.drafts.state.body,raw);
      assert.deepEqual(calls,[]);
    }
  };
  const fork=async(question)=>{
    calls.length=0;
    ui.write("/side "+question);
    await ui.enter();
    assert.deepEqual(calls.map(c=>c.method),question?["chat.fork","chat.sideStatus"]:["chat.fork"]);
    assert.equal(calls[0].question,question);
  };
  return {...ui,start,finish,blocked,fork};
}

test("profile and composer saves protect fork questions across stale reads until a fresh snapshot",async()=>{
  for (const source of ["profile","composer"]) {
    const {v,start,finish,blocked,fork}=await delayedChoice(source);
    start("claude");
    blocked();
    await fork("");
    await finish();
    assert.equal((v.controlQueue||v.composerSetup).saving,false);
    assert.ok(v.reloaded);
    blocked();
    const old=v.seq++;
    refreshForkChoices(v,old,v.data);
    blocked();
    refreshForkChoices(v,v.seq,{...v.data,root:"/other"});
    refreshForkChoices(v,v.seq,{...v.data,chats:[]});
    blocked();
    await fork("");
    if (source==="profile") {
      refreshForkChoices(v,v.seq,v.data);
      blocked();
      Object.assign(v.bot,v.profile);
      Object.assign(v.chat,{pending_agent:"claude",switch_permission:"ask"});
    } else v.chat.staged_target=v.composerSetup.target;
    refreshForkChoices(v,v.seq,v.data);
    assert.equal(v.forkChoices.size,0);
    blocked();
    if (source==="profile") settleHome(v,true);
    else delete v.chat.staged_target;
    await fork("質問");
  }
});

test("a rejected pick releases only that attempt and cancelling restores the current Agent",async()=>{
  for (const source of ["profile","composer"]) {
    const {v,start,finish,blocked,fork}=await delayedChoice(source);
    start("claude");
    blocked();
    await finish(true);
    await fork("拒否後");
    start("claude");
    await finish();
    blocked();
    start("codex");
    await finish(true);
    blocked();
    start("codex");
    await finish();
    assert.equal(v.chat.agent,"codex");
    await fork("取消後");
  }
});

test("local fork protection follows the host, store and exact chat or bot home",async()=>{
  for (const source of ["profile","composer"]) {
    const {v,start,finish,write}=await delayedChoice(source);
    start("claude");
    write("/btw 質問");
    for (const phase of ["pending","accepted"]) {
      if (phase==="accepted") await finish();
      assert.match(primary(v).reason,/Codex/);
      for (const [obj,key,value] of [[v.host,"key","other"],[v.data,"root","/other"],
        [v.data,"environmentId","other"],[v.rpc,"session",2],[v,"rpc",{session:1}]]) {
        const previous=obj[key];
        obj[key]=value;
        assert.equal(primary(v).reason,"");
        obj[key]=previous;
      }
      const chat=v.chat;
      v.chat={...chat,id:"other",kind:"chat"};
      v.cid="other";
      assert.equal(primary(v).reason,"");
      v.cid=chat.id;
      v.chat={...chat,bot:"other"};
      assert.equal(primary(v).reason,"");
      v.chat=chat;
      assert.match(primary(v).reason,/Codex/);
    }
  }
});
