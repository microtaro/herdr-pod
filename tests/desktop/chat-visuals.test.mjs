import { test } from "node:test";
import assert from "node:assert/strict";
import { visualBody, toggleVisual, activeVisual } from "../../mods/bots/chat-visuals.js";

function fixture(){
  const m = {chat:"h",id:9,role:"agent",delivery:"saved",
    body:'比較表\n::orca-visual{file="表.html"}\n補足',
    visuals:[{line:1,file:"表.html",title:null}]};
  const v = {host:{key:"here"},cid:"h",chat:{id:"h",bot:"b",kind:"home",agent:"codex"},
    bot:{id:"b"},reader:{},data:{root:"/pod",environmentId:"host",messages:[m]}};
  const cx = {notify(){},spawn(task){this.done=task(this);}};
  const result = {chat:"h",id:9,file:"表.html",html:"<p>静的表示</p>",revision:"a".repeat(32)};
  v.rpc = {call:async(method,p)=>{ v.called={method,p}; return result; }};
  return {m,v,cx,result};
}

test("visuals appear only on an explicit request bound to this chat",async()=>{
  const {m,v,cx,result}=fixture();
  assert.equal(visualBody(m),"比較表\n補足");
  assert.equal(visualBody({...m,role:"owner"}),m.body);
  assert.equal(v.called,undefined);
  toggleVisual(v,cx,m,0);
  await cx.done;
  assert.equal(v.called.method,"chat.visual");
  assert.equal(v.called.p.expectedEnvironment,"host");
  assert.equal(v.called.p.id,m.id);
  assert.equal(v.called.p.body,undefined);
  assert.equal(activeVisual(v,m,0).html,result.html);
  toggleVisual(v,cx,m,0);
  assert.equal(activeVisual(v,m,0),undefined);
});

test("visuals ignore delayed replies after changing host, chat, or selection",async()=>{
  for (const change of [v=>v.host.key="other",v=>v.cid="other",v=>v.reader={},v=>v.data.messages=[],
    v=>v.chat.session="changed",v=>v.data.root="/other",v=>v.bot.shareViewer=true]){
    const {m,v,cx}=fixture();
    toggleVisual(v,cx,m,0);
    change(v);
    await cx.done;
    assert.equal(activeVisual(v,m,0),undefined);
  }
});

test("visuals reject unsafe content and mismatched responses and allow a retry",async()=>{
  for (const bad of [{html:'<img src="file:///etc/passwd">'},{html:'<p onclick="bad()">unsafe</p>'},
    {file:"else.html"},{chat:"other"},{id:11}]) {
    const {m,v,cx,result}=fixture(), clean={...result};
    Object.assign(result,bad);
    toggleVisual(v,cx,m,0);
    await cx.done;
    assert.equal(activeVisual(v,m,0).failed,true);
    assert.equal(activeVisual(v,m,0).html,undefined);
    Object.assign(result,clean);
    toggleVisual(v,cx,m,0);
    await cx.done;
    assert.equal(activeVisual(v,m,0).html,clean.html);
  }
});
