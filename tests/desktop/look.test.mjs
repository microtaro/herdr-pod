import test from "node:test";
import assert from "node:assert/strict";
import { changeLook, looked, lookPanel, lookSettings, markLookSeen } from "../../mods/bots/look-actions.js";
import { ChatDrafts, draftKey } from "../../mods/bots/chat-draft.js";

function panel() {
  let text="先に入力した文";
  const work=[], calls=[], saved=[];
  const cx={spawn(fn){work.push(fn(cx));},notify(){},async sleep(){}};
  const bot={id:"A",agent:"codex"};
  const chat={id:"home",bot:"A",kind:"home"};
  const v={mode:"home",host:{key:"one"},bot,chat,cid:chat.id,active:true,ready:true,
    rpc:{session:"one",async call(method,params){calls.push({method,params});return {started:true,ask:"原文"};}},
    data:{environmentId:"env",root:"root",bots:[bot],chats:[chat],lookPolicies:[{bot:"A",policy:"{}",state:{seenAt:4}}],
      suggestions:[{id:3,bot:"B",kind:"look",created:7},{id:2,bot:"A",kind:"look",created:6,source:20},
        {id:1,bot:"A",kind:"look",created:2,seen:true,source:4}]},
    fleet:{},inputs:{message:{value:()=>text,set_value(value){text=value;},focus(){}}},
    select(c,id){assert.equal(id,chat.id);}, saveDraft(){saved.push(text);}, reload(){}};
  const disk=new Map();
  v.drafts=new ChatDrafts({getItem:k=>disk.get(k),setItem:(k,s)=>disk.set(k,s),removeItem:k=>disk.delete(k)});
  v.drafts.open(draftKey(v.host,v.data,chat));
  return {v,cx,calls,saved,drain:()=>Promise.all(work)};
}

test("Look settings fall back to weekday mornings through evenings and the last duration rounds up to at least one minute",()=>{
  const expected={on:true,weekdaysOnly:true,every:"every-4h",focus:""};
  assert.deepEqual(lookSettings(),expected);
  assert.deepEqual(lookSettings({policy:'{"every":"unknown"}'}),expected);
  assert.deepEqual(lookSettings({policy:'{"on":false}'}),{...expected,on:false});
  assert.match(looked({lastLookedAt:100,tookMs:100,count:4}),/1 分.*4 件/);
  assert.match(looked({lastLookedAt:200,tookMs:90000,count:3,error:"中断"}),/2 分.*3 件.*中断/);
  const {v}=panel();
  assert.equal(lookPanel(v,{...v.bot,agent:"agy"}),null);
  assert.equal(lookPanel(v,{...v.bot,shareViewer:true}),null);
});

test("Look seen follows expansion and visible host, preserving marks for the current visit",async()=>{
  const {v,cx,calls,drain}=panel(), p=lookPanel(v);
  assert.deepEqual(p.rows.map(r=>r.id),[1,2]);
  assert.deepEqual(p.rows.map(p.fresh),[false,true]);
  p.local.fold=true;
  markLookSeen(v,cx,p,()=>true);
  p.local.fold=false;
  markLookSeen(v,cx,p,()=>false);
  await drain();
  assert.equal(calls.length,0);
  markLookSeen(v,cx,p,()=>true);
  markLookSeen(v,cx,p,()=>true);
  await drain();
  assert.deepEqual(calls,[{method:"bots.upNext.seen",params:{
    expectedEnvironment:"env",expectedRoot:"root",botId:"A",through:2}}]);
  p.rows[1].seen=true;
  v.data.lookPolicies[0].state.seenAt=6;
  assert.equal(lookPanel(v).fresh(p.rows[1]),true);
  v.navigationStamp="reopen";
  assert.equal(lookPanel(v).fresh(p.rows[1]),false);
});

test("Look rejects stale remote targets and forbids a canceled visit from editing another draft",async()=>{
  for (const move of [v=>v.host.key="two",v=>v.data.root="copy",v=>v.rpc.session="other",
      v=>v.offline=true,v=>v.bot.shareViewer=true,v=>v.active=false,v=>v.cid="other",v=>v.navigationStamp=2]) {
    const {v,cx,calls,saved,drain}=panel(), p=lookPanel(v);
    markLookSeen(v,cx,p,()=>true);
    move(v);
    changeLook(v,cx,p,"start",p.rows[1]);
    await drain();
    assert.equal(calls.length,0);
    assert.equal(saved.length,0);
    const other=panel(), current=lookPanel(other.v);
    const key=other.v.drafts.key;
    other.v.inputs.message.set_value("入力中");
    other.v.drafts.edit("入力中");
    changeLook(other.v,other.cx,current,"start",current.rows[1]);
    move(other.v);
    await other.drain();
    assert.equal(other.saved.length,0);
    assert.equal(other.v.drafts.read(key),"原文\n入力中");
    assert.equal(other.calls.length,1);
  }
});

test("Start appends one unsent verbatim draft and a rejected immediate look clears its pending state",async()=>{
  const {v,cx,calls,saved,drain}=panel(), p=lookPanel(v);
  changeLook(v,cx,p,"start",p.rows[1]);
  changeLook(v,cx,p,"dismiss",p.rows[1]);
  await drain();
  assert.deepEqual(calls,[{method:"bots.suggestions.start",params:{expectedEnvironment:"env",
    expectedRoot:"root",botId:"A",suggestionId:"2",expectedSource:20,expectedHome:"home"}}]);
  assert.deepEqual(saved,["先に入力した文\n原文"]);
  v.rpc.call=async()=>{throw Error("running");};
  changeLook(v,cx,p,"now");
  assert.equal(lookPanel(v).running,true);
  await drain();
  assert.equal(lookPanel(v).running,false);
  assert.match(v.error,/running/);
  v.data.lookPolicies[0].policy='{"on":false}';
  assert.equal(lookPanel(v).canRun,false);
  assert.equal(lookPanel(v).rows.length,0);
});

test("Only a visible look is retried after a failed mark, even with another Bot running",async()=>{
  const {v,cx,drain}=panel();
  const other={id:"B",agent:"claude"};
  v.data.bots.push(other);
  v.data.lookPolicies.push({bot:other.id,policy:"{}",state:{running:true,runSessionId:"b",steps:["資料を確認"]}});
  v.data.suggestions=v.data.suggestions.filter(r=>r.bot!==other.id);
  const otherPanel=lookPanel(v,other);
  assert.deepEqual([otherPanel.canRun,otherPanel.running,otherPanel.rows.length],[false,true,0]);
  assert.deepEqual(otherPanel.state.steps,["資料を確認"]);
  let failed=true, attempts=0;
  v.rpc.call=async()=>{attempts++;if(failed)throw Error("通信失敗");};
  const p=lookPanel(v);
  markLookSeen(v,cx,p,()=>true);
  await drain();
  assert.equal(p.local.reading,null);
  failed=false;
  p.local.retryAt=0;
  markLookSeen(v,cx,p,()=>true);
  await drain();
  assert.equal(attempts,2);
  assert.equal(p.local.reading,2);
});

test("Immediate look reports a failed launch even if the enqueue was acknowledged",async()=>{
  const {v,cx,drain}=panel();
  v.rpc.call=async()=>({started:true,errors:["起動不能"]});
  const p=lookPanel(v);
  changeLook(v,cx,p,"now");
  await drain();
  assert.match(v.error,/起動不能/);
  assert.equal(lookPanel(v).running,false);
});

test("Start on an inactive host survives close and reopen without sending or changing another pane",async()=>{
  for (const prior of ["","入力中"]) {
    const a=panel(), b=panel(), p=lookPanel(a.v);
    const key=a.v.drafts.key;
    b.v.host={key:"two"};
    b.v.drafts=new ChatDrafts(a.v.drafts.storage);
    const other=draftKey(b.v.host,b.v.data,b.v.chat);
    b.v.drafts.open(other);
    b.v.drafts.edit(b.v.inputs.message.value());
    a.v.inputs.message.set_value(prior);
    a.v.drafts.edit(prior);
    changeLook(a.v,a.cx,p,"start",p.rows[1]);
    a.v.drafts.flush();
    a.v.active=false;
    await a.drain();
    const expected=prior ? "原文\n入力中" : "原文";
    assert.equal(a.v.inputs.message.value(),expected);
    assert.equal(a.v.drafts.state.body,expected);
    for (const {v} of [a,b]) v.drafts.edit(v.inputs.message.value());
    const reopen=new ChatDrafts(a.v.drafts.storage);
    assert.equal(reopen.open(key),expected);
    assert.equal(b.v.inputs.message.value(),"先に入力した文");
    assert.equal(reopen.open(other),"先に入力した文");
    assert.deepEqual([...a.calls,...b.calls].map(r=>r.method),["bots.suggestions.start"]);
  }
});
