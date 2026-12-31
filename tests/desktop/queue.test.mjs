import {test} from "node:test";
import assert from "node:assert/strict";
import { MachineRuntime } from "../../mods/bots/fleet.js";
import { ChatDrafts, draftKey } from "../../mods/bots/chat-draft.js";
import { submitChatDraft } from "../../mods/bots/transcript-actions.js";
import { keyAction, queuedHead, primary, stopRunning } from "../../mods/bots/compose-model.js";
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
    "./chat-goal.js","./chat-draft.js","./compose-files.js","./reply.js","./transcript-actions.js","./model.js"]);
  const widgets=`
    export const clicks=new Map();
    export const row=()=>new Proxy({},{get:(obj,key,widget)=>()=>widget});
    export function button(id,label,click){ clicks.set(id,click);return row(); }
    export {row as col,row as small,row as clip,row as avatar,row as theme,row as fill};
  `;
  const stubs=new Map([
    ["./ui.js",widgets],["./host.js","export const hostPath=null;"],
    ["herdr","export const shared=()=>null,setShared=()=>{},window=()=>null,pickFiles=null;"],
    ["gpui-base","export const Textarea=null,TextareaState=null;"],["gpui-kit","export const div=null;"],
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
      return {...loaded,source:"class View {}\n"+source+"\nexport {Panel};"};
    }
  });
  try {
    const {Panel}=await import(main.href);
    const composer=await import("../../mods/bots/composer-input.js");
    const {queueView}=await import("../../mods/bots/queue-view.js");
    const {row,clicks}=await import(url(widgets));
    return {...composer,Panel,queueView,row,clicks};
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
