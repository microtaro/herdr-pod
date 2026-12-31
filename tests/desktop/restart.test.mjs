import {test} from "node:test";
import assert from "node:assert/strict";
import { ownerScope, restartRows, restartRequest, promptForm, promptAnswers, chooseOption } from "../../mods/bots/restart.js";

function panel() {
  const bot={id:"bot"}, chat={kind:"home",id:"same",bot:bot.id};
  const data={environmentId:"os",root:"dir",bots:[bot],chats:[chat],restart:{sessions:[
    {marker:"current",sessionId:chat.id,botId:bot.id,executionHostId:"os"},
    {marker:"other",sessionId:chat.id,botId:bot.id,executionHostId:"other"}
  ]}};
  return {host:{environmentId:"os"},rpc:{},data,bot,cid:"same",active:true};
}
test("a stale restart button cannot reach a replacement or another host",()=>{
  const v=panel(), scope=ownerScope(v), rows=restartRows(v);
  assert.equal(rows.length,1);
  assert.deepEqual(restartRequest(v,scope,rows),{expectedEnvironment:"os",expectedRoot:"dir",sessionIds:["same"],markers:{same:"current"}});
  v.data.restart.sessions=[{...rows[0],marker:"next"}];
  assert.equal(restartRequest(v,scope,rows),null);
  const fresh=restartRows(v);
  v.data.root="different";
  assert.equal(restartRequest(v,scope,fresh,true),null);
  v.data.root="dir"; v.rpc={};
  assert.equal(restartRequest(v,scope,fresh),null);
  v.bot.shareViewer=true;
  assert.deepEqual(restartRows(v),[]);
});
test("a delivery with no receipt can be dismissed but cannot be sent again",()=>{
  const v=panel(),scope=ownerScope(v);
  v.data.restart.sessions[0].retryable=false;
  const rows=restartRows(v);
  assert.equal(restartRequest(v,scope,rows),null);
  assert.ok(restartRequest(v,scope,rows,true));
});
test("prompt choices keep IDs and files in their own conversation",()=>{
  const v=panel(), a={id:"x",chat:"same",message:1,created:2};
  const q=[{id:"first",freeTextQuestionId:"first"},{id:"second",multiSelect:true}];
  const inputs=q.map(()=>({text:"",value(){return this.text},set_value(t){this.text=t}}));
  const state=promptForm(v,a,q,inputs);
  chooseOption(state[0],q[0],{id:"one"});
  state[0].attachments.push("/file");
  chooseOption(state[1],q[1],{id:"a"});
  chooseOption(state[1],q[1],{id:"b"});
  assert.deepEqual(promptAnswers(state,q,inputs),[
    {questionId:"first",optionIds:["one"],attachments:["/file"]},
    {questionId:"second",optionIds:["a","b"],attachments:[]}
  ]);
  inputs[0].text="new";
  v.data.environmentId="peer";
  const fresh=promptForm(v,a,q,inputs);
  assert.equal(inputs[0].text,"");
  assert.deepEqual(fresh[0].attachments,[]);
  assert.deepEqual(fresh[1].optionIds,[]);
});

import {denial,workerQuestionTarget} from "../../mods/bots/restart.js";
test("a worker question opens only the current assignment on the rendered host",()=>{
  const v=panel(), c={kind:"worker",id:"w",bot:"bot",item:1,parent:v.cid};
  const d={id:12,item:1,worker:c.id,parent:v.cid,state:"running"};
  const a={id:"q",chat:c.id,created:1,message:2};
  v.data.approvals=[a];v.data.chats.push(c);v.data.dispatches=[d];
  const target=workerQuestionTarget(v,a,c,d);
  assert.equal(target(),true);
  d.ended=1;
  assert.equal(target(),false);
  d.ended=null;v.host={};
  assert.equal(target(),false);
  assert.deepEqual(denial({agent:"claude"},a,"理由"),{allow:false,feedback:"理由"});
});
test("an empty answer never overrides a selection or attachment",()=>{
  const q=[{id:"1",freeTextQuestionId:"1",freeTextInput:{allowEmpty:true}}],inputs=[{value:()=>""}];
  const item={optionIds:[],attachments:[],questionId:"1"};
  assert.equal(promptAnswers([item],q,inputs)[0].other,"");
  item.optionIds=["o"];
  assert.equal(promptAnswers([item],q,inputs)[0].other,undefined);
  item.attachments=["/file"];
  assert.equal(promptAnswers([item],q,inputs)[0].other,undefined);
});
