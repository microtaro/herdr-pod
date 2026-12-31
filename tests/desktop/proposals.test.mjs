import assert from "node:assert/strict";
import test from "node:test";
import {
  accept, agentCheck, asked, destination, readHome, recover, remoteCreate, route, valid,
} from "../../mods/bots/offer-state.js";

const ids={botId:"sender",offerId:"one"};
const offer={...ids,destination:{installationId:"B",rootHash:"hash"}};
const reservation={sourceInstallationId:"A",destinationInstallationId:"B",offer:ids,attemptId:"first",digest:"digest"};
const receipt={reservation,result:{state:"created",botId:"new"}};
const values={name:"Proposal",agent:"codex",worktrees:[{name:"local"}]};
const ready={agents:["codex"],environmentId:"B",offer:{podProtocol:1,botsEnabled:true,nameTaken:false}};

function fleet(reply) {
  const calls=[], fleet={panels:[]};
  for (const id of ["A","B"]) fleet.panels.push({
    fleet,host:{primary:id==="A",environmentId:id,key:id,machine:id==="B"?"peer":null,core:"verified"},
    data:{environmentId:id,offerRuntime:{kind:"listener",id:"start-"+id},offerBindings:{B:"registered"},root:"root"+id,features:{bots:true},offerProtocol:1,createProtocol:1,offerRoot:"hash"},
    bot:{id:"sender",agent:"codex"},ready:true,
    rpc:{session:42,async call(method,p){
      assert.equal(p.expectedRoot,"root"+id);
      assert.equal(p.expectedEnvironment,id);
      calls.push([id,method]);
      return reply(method,p);
    }},
  });
  const [a,b]=fleet.panels;
  return {a,b,calls,source:route(a),target:destination(a,offer)};
}

test("proposals use distinct connected installations and do not infer an agent for a local empty offer",()=>{
  const {a,b,source,target}=fleet();
  assert.equal(asked(a,ids,source),null);
  assert.equal(asked(a,offer,target),"codex");
  assert.equal(asked(a,{...offer,remote:{reservation}},target),null);
  a.bot.shareViewer=true;
  assert.equal(asked(a,offer,target),null);
  b.data.offerRoot="moved";
  assert.equal(destination(a,offer),null);
  b.rpc.session++;
  assert.equal(valid(target),false);
  a.fleet.panels.push({...b});
  assert.equal(route(b),null);
  assert.equal(valid(source),true);
  assert.deepEqual(remoteCreate(values),{name:"Proposal",agent:"codex"});
  assert.throws(()=>remoteCreate({...values,importFolder:"old"}));
});

test("proposals share checks until 60 seconds after success and discard failed checks",async()=>{
  let time=0, result=ready;
  const {calls,target}=fleet(method=>{if (method==="bots.offer.checkRuntime") return true;
    if (!result) throw Error("lost");time=1;return result;});
  const check=(a,p)=>agentCheck(target,a,p,()=>time);
  assert.deepEqual(await Promise.all([check("codex"),check("claude")]),["ready","unavailable"]);
  time=60000;
  assert.equal(await check("codex"),"ready");
  assert.deepEqual(calls.map(([,m])=>m),["bots.agentChoices","bots.offer.checkRuntime"]);
  time++;
  result=null;
  assert.equal(await check("codex","ready"),"ready");
  assert.equal(await check("codex"),"failed");
  result={...ready,unavailable:{codex:"signed out"}};
  assert.equal(await check("codex","ready"),"unavailable");
  assert.equal(calls.filter(([,m])=>m==="bots.agentChoices").length,4);
});

test("proposals reserve first, omit worktrees and settle only a matching receipt",async()=>{
  for (const replay of [false,true]) {
    const {calls,source,target}=fleet((method,p)=>{
      if (method==="bots.agentChoices") return ready;
      if (method==="bots.offer.settle") return receipt;
      assert.equal(p.create.worktrees,undefined);
      if (method==="bots.offer.reserve") return replay?receipt:{reservation};
      assert.deepEqual(p.reservation,reservation);
      return receipt;
    });
    assert.deepEqual(await accept(source,target,offer,values),receipt);
    assert.deepEqual(calls,[["B","bots.agentChoices"],["A","bots.offer.reserve"],
      ...replay?[]:[["B","bots.offer.create"],["A","bots.offer.settle"]]]);
  }
  const {source,target,calls}=fleet(m=>m==="bots.agentChoices"?ready:
    m==="bots.offer.reserve"?{reservation}:{reservation:{...reservation,attemptId:"stale"}});
  await assert.rejects(accept(source,target,offer,values),/一致/);
  assert.equal(calls.length,3);
  await assert.rejects(accept(source,source,offer,values));
  assert.equal(calls.length,3);
});

test("proposals recheck selection after preflight and never reserve on a replacement host",async()=>{
  const {source,target,calls,b}=fleet(()=>{b.rpc.session++;return ready;});
  await assert.rejects(accept(source,target,offer,values),/接続先/);
  assert.deepEqual(calls,[["B","bots.agentChoices"]]);
});

test("proposals recover through lookup, abandon only unconfirmed attempts and check the home again",async()=>{
  for (const kind of ["unconfirmed","created","final"]) {
    const {source,target,calls}=fleet((method,p)=>{
      switch(method) {
        case "bots.offer.reservation": return kind==="final"?receipt:{reservation};
        case "bots.offer.lookup": return kind==="created"?receipt:null;
        case "bots.offer.abandon": return {reservation,result:{state:"abandoned"}};
        case "bots.offer.settle": return p.result.state==="created"?receipt:null;
        case "snapshot":return {environmentId:"B",root:"rootB",bots:[{id:"new"}],chats:[{id:"home",bot:"new",kind:"home"}]};
        default: throw Error(method);
      }
    });
    const state=await recover(source,target,offer);
    assert.deepEqual(state,kind==="unconfirmed"?null:receipt);
    assert.equal(calls.some(([,m])=>m==="bots.offer.abandon"),kind==="unconfirmed");
    assert.equal(calls.some(([,m])=>m==="bots.offer.settle"),kind!=="final");
    assert.equal(await readHome(target,"new"),"home");
    assert.equal(await readHome(target,"deleted"),null);
  }
});

import { composerState, chooseSetup, nextEffort, saveChoice, stagedAgent, switchAvailable } from "../../mods/bots/launch-options.js";

test("effort stepping requires an advertised current level and stops at both ends",()=>{
  const rows=[{id:"one",isDefault:true,efforts:["low","medium","high"]}];
  assert.equal(nextEffort("codex",rows,"","medium",1),"high");
  assert.equal(nextEffort("codex",rows,"one","medium",-1),"low");
  assert.equal(nextEffort("codex",rows,"one","high",1),null);
  assert.equal(nextEffort("codex",rows,"one","low",-1),null);
  assert.equal(nextEffort("codex",rows,"one","",1),null);
  assert.equal(nextEffort("codex",rows,"two","medium",1),null);
  assert.equal(nextEffort("codex",[{id:"one"}],"one","medium",1),null);
});

test("a Home pick confirms scope once, stages without switching, and restores the prior draft on rejection",async()=>{
  const bot={id:"b",revision:3,name:"案内",agent:"codex",model:""};
  const chat={id:"c",kind:"home",bot:"b",agent:"codex",model:"",cwd:"x",launch:3};
  let value="",skip=false,done,failed=false;
  const calls=[];
  const v={
    host:{environmentId:"A"},data:{root:"root",environmentId:"A",switchProtocol:1},cid:"c",chat,bot,
    inputs:{composerModel:{value:()=>value,set_value:x=>value=x}},composerSetup:composerState(chat,bot),
    editorFocus:{focus(){}},reload(){},skipAgentConfirm(s){if(s!==undefined)skip=s;return skip;},
    rpc:{session:1,async call(method,p){
      calls.push([method,p]);
      assert.equal(method,"chat.stageAgent");
      if (failed) throw Error("changed");
      return {chat:"c",staged:p.agent===chat.agent?null:JSON.stringify({...p,cwd:"x",launch:3})};
    }},
  };
  const cx={notify(){},spawn(fn){done=fn(cx);}};
  const select=(agent,model="")=>{chooseSetup(v,"composerModel",agent,model);saveChoice(v,cx,undefined,true);};
  select("claude");
  assert.match(v.confirm.message,/案内.*Claude.*Slack/);
  assert.equal(skip,false);
  v.confirm.skip=true;
  v.confirm.save(cx);
  await done;
  assert.equal(skip,true);
  assert.equal(calls[0][1].expectedRoot,"root");
  assert.equal(chat.agent,"codex");
  chat.staged_target=v.composerSetup.target;
  assert.equal(stagedAgent(chat,bot).agent,"claude");
  assert.equal(stagedAgent(chat,{...bot,revision:4}),null);
  assert.equal(stagedAgent({...chat,switch_permission:"read"},bot),null);
  failed=true;
  select("claude","unavailable");
  await done;
  assert.equal(value,"");
  assert.equal(v.composerSetup.agent,"claude");
  assert.match(v.error,/changed/);
  failed=false;
  select("codex");
  await done;
  assert.equal(v.composerSetup.target,null);
  assert.equal(switchAvailable(v),true);
  v.data.switchProtocol=0;
  assert.equal(switchAvailable(v),false);
  select("claude");
  assert.equal(calls.length,3);
});

import { readSetupReturn } from "../../mods/bots/connector-catalog.js";
import { requestRows, requestState, requestTarget, watchRequests } from "../../mods/bots/model.js";

test("an authenticated setup wait expires, discards corrupt records and leaves a replacement ticket alone",()=>{
  const origin={expectedEnvironment:"A",expectedRoot:"home"};
  const bots=[{id:"bot"}];
  const item={ticket:"one",bot:"bot",waiting:true,environment:"A",root:"home",started:100,previous:null};
  let raw=null;
  const storage={getItem:()=>raw,removeItem:()=>{raw=null;}};
  const read=(now=110)=>readSetupReturn(storage,"return",origin,bots,now);
  assert.equal(read().status,"unknown");
  for (const value of ["{",JSON.stringify({...item,root:"wrong"}),JSON.stringify({...item,done:true})]) {
    raw=value;
    assert.equal(read().status,"ended");
    assert.equal(raw,null);
  }
  raw=JSON.stringify({...item,url:"do not keep"});
  assert.equal(read(600099).item.url,undefined);
  assert.equal(read(600100).status,"ended");
  raw="{";
  const replacement=JSON.stringify({...item,ticket:"two"});
  storage.getItem=()=>{const prior=raw;raw=replacement;return prior;};
  assert.equal(read().status,"ended");
  assert.equal(raw,replacement);
  storage.getItem=()=>{throw Error("storage blocked");};
  assert.equal(read().status,"unavailable");
});

test("client request cards never open a matching local bot and fold replies only on the requesting host",async()=>{
  const data={environmentId:"S",root:"root",revision:1,bots:[{id:"b"}],chats:[{id:"home",bot:"b",kind:"home"}]};
  const a={toBotId:"b",client:{installationId:"D",computer:"Other"},messageId:"7"};
  assert.equal(requestTarget(data,a),null);
  assert.match(requestState(a),/Other/);
  assert.equal(requestState({...a,clientKnown:true,held:true}),"あなたの承認待ち");
  assert.equal(requestState({...a,clientKnown:true,delivered:true}),"配信済み");
  assert.equal(requestState({...a,outcome:"dropped"}),"辞退");
  assert.equal(requestState({...a,outcome:"unanswered"}),"未回答");
  assert.equal(requestState({...a,messageId:null}),"接続できませんでした");
  data.messages=[{id:5,chat:"c",role:"outgoing",card:{botRequest:a}},
    {id:8,chat:"c",role:"answer"},{id:8,chat:"d",role:"answer"}];
  const calls=[];
  const v={cid:"c",active:true,mode:"home",data,rpc:{session:1,async call(m,p){
    calls.push([m,p]);
    if (calls.length>1) throw Error("offline");
    return {outcome:"answered",mailIds:["8"],answer:"exact"};
  }}};
  const pending=[];
  const read=async()=>{
    watchRequests(v,{spawn:fn=>pending.push(fn({notify(){}}))},{expectedEnvironment:"S",expectedRoot:"root"});
    await Promise.all(pending);
    return requestRows(data.messages,"c",[],new Map(),Date.now(),v.requestCache.entries).rows;
  };
  assert.equal((await read()).length,2);
  assert.deepEqual(calls,[["bots.request.outcome",{expectedEnvironment:"S",expectedRoot:"root",chat:"c",messageId:"7",onClient:true}]]);
  data.revision++;
  assert.equal((await read())[0].requestReading.answer,"exact");
  v.rpc.session++;
  assert.equal((await read()).length,3);
});

test("explicit check failures retry immediately and use the last successful state only for the same binding",async()=>{
  let current=ready;
  const {a,b,calls,target}=fleet((method,p)=>{
    assert.deepEqual(p.expectedOfferRoutes,[{environmentId:"B",core:"verified",binding:"registered",runtime:{kind:"listener",id:"start-B"}}]);
    return current;
  });
  assert.equal(await agentCheck(target,"codex",null,()=>0),"ready");
  current={...ready,unavailable:{codex:"check-failed"}};
  assert.equal(await agentCheck(target,"codex","ready",()=>61000),"ready");
  assert.equal(await agentCheck(target,"codex",null,()=>61001),"failed");
  assert.equal(calls.length,3);
  a.data.offerBindings.B="replaced";
  assert.equal(valid(target),false);
  delete a.data.offerBindings.B;
  assert.equal(route(b),null);
});

test("a peer-only restart invalidates open proposals, including the gap after reservation",async()=>{
  for (const phase of ["before","bots.agentChoices","bots.offer.reserve"]) {
    const {b,source,calls,target}=fleet((method)=>{
      if (method===phase) b.rpc.offerRuntime={kind:"listener",id:"new-B"};
      return method==="bots.agentChoices" ? ready : {reservation};
    });
    if (phase==="before") b.rpc.offerRuntime={kind:"listener",id:"new-B"};
    await assert.rejects(accept(source,target,offer,values));
    assert.equal(b.rpc.session,42);
    assert.equal(valid(target),false);
    assert.deepEqual(calls.map(([,method])=>method),phase==="before" ? [] :
      phase==="bots.agentChoices" ? ["bots.agentChoices"] : ["bots.agentChoices","bots.offer.reserve"]);
  }
});

test("agent reads do not cross a peer restart even with the same local socket, core, root and registration",async()=>{
  const {b,target,calls}=fleet(method=>method==="bots.offer.checkRuntime" ? true : ready);
  const discoveries=()=>calls.filter(([,m])=>m==="bots.agentChoices").length;
  const check=route=>agentCheck(route,"codex",null,()=>100);
  assert.deepEqual(await Promise.all([check(target),check(target)]),["ready","ready"]);
  assert.equal(await check(target),"ready");
  assert.equal(discoveries(),1);
  b.rpc.offerRuntime={kind:"listener",id:"new-B"};
  assert.equal(await check(target),"failed");
  assert.equal(route(b),null); // Wait for a matching snapshot.
  b.data.offerRuntime=b.rpc.offerRuntime;
  const next=route(b);
  assert.equal(next.session,target.session);
  assert.equal(await check(next),"ready");
  assert.equal(discoveries(),2);
  b.data.offerRuntime=b.rpc.offerRuntime={kind:"direct"};
  const direct=route(b);
  assert.deepEqual(await Promise.all([check(direct),check(direct)]),["ready","ready"]);
  assert.equal(await check(direct),"ready");
  assert.equal(discoveries(),4);
});

test("a cached Agent list is fenced even if the restart happened inside a revision wait",async()=>{
  const {calls,target}=fleet(method=>{
    if (method==="bots.offer.checkRuntime") throw Error("offer_runtime_changed");
    return ready;
  });
  assert.equal(await agentCheck(target,"codex",null,()=>0),"ready");
  const check=()=>agentCheck(target,"codex","ready",()=>1);
  assert.deepEqual(await Promise.all([check(),check()]),["failed","failed"]);
  assert.deepEqual(calls.map(([,method])=>method),["bots.agentChoices","bots.offer.checkRuntime"]);
});

test("direct commands recheck every time and keep only this card's last successful Agent display",async()=>{
  let response;
  const {a,b,source,calls}=fleet((method,p)=>{
    assert.equal(method,"bots.agentChoices");
    assert.equal(p.expectedOfferRoutes[0].runtime.kind,"direct");
    if (!response) throw Object.assign(Error("lost"),{code:"remote_runtime_unavailable"});
    return response;
  });
  b.data.offerRuntime=b.rpc.offerRuntime={kind:"direct"};
  const target=route(b);
  const check=(prior="ready")=>agentCheck(target,"codex",prior,()=>123);
  assert.equal(await check("checking"),"failed");
  response=ready;
  assert.equal(await check("failed"),"ready");
  response=null;
  assert.equal(await check(),"ready");
  assert.equal(await agentCheck(target,"claude","ready"),"failed");
  assert.equal(await agentCheck(route(b),"codex","ready"),"failed");
  response={...ready,unavailable:{codex:"check-failed"}};
  assert.equal(await check(),"ready");
  response={...ready,unavailable:{codex:{reason:"check-failed"}}};
  assert.equal(await check(),"ready");
  response={...ready,offer:{...ready.offer,botsEnabled:false}};
  await assert.rejects(accept(source,target,offer,values),/Bots/);
  assert.equal(calls.length,8);
  assert.ok(calls.every(([,m])=>m==="bots.agentChoices"));
  response={...ready,unavailable:{codex:"not-installed"}};
  assert.equal(await check(),"unavailable");
  response=null;
  assert.equal(await check(),"failed");
  response=ready;
  assert.equal(await check("failed"),"ready");
  a.data.offerBindings.B="new-binding";
  response=null;
  assert.equal(await check(),"failed");
  assert.equal(await agentCheck(route(b),"codex","ready"),"failed");
  assert.equal(calls.length,12);
});
