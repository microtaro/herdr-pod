import test from "node:test";
import assert from "node:assert/strict";
import { groupImageProblem, postGroupImages, discardGroupImages } from "../../mods/bots/group-write.js";
import { audienceForDraft, groupPostFields } from "../../mods/bots/reply.js";
import { askLabel } from "../../mods/bots/remote-members.js";
import { sidebarCatalog } from "../../mods/bots/fleet.js";

const cx={sleep:()=>new Promise(()=>{})};
const params={expectedEnvironment:"east",expectedRoot:"/store",room:"r",revision:1,body:"check /local/pic.png",
  attachments:["/local/pic.png"],nonce:"original"};
function view(call) {
  return {
    ready:true,active:true,rpc:{call},host:{environmentId:"east",machine:"hc"},
    data:{groupBindingProtocol:1,groupUploads:true,environmentId:"east",root:"/store",
      chats:[{id:"z",room:"r",seat:1},{id:"a",room:"r",seat:0},{id:"child",room:"s",seat:0}]},
    room:{id:"r"},drafts:{key:"d"},groupImageSources:new Set(params.attachments),
  };
}

test("group image retry keeps the first seat, nonce and host and replaces local paths",async()=>{
  const calls=[];
  const v=view(async(op,p)=>{
    calls.push({op,p});
    assert.equal(p.nonce,"original");
    assert.equal(p.sessionId,"a");
    if (calls.length===1) throw Error("disconnected");
    if (op==="room.sendImages") return {attachments:["/store/attachments/file.png"]};
    assert.equal(op,"room.post");
    assert.equal(p.groupUpload,true);
    assert.ok(!JSON.stringify(p).includes("/local/"));
    return {message:123};
  });
  await assert.rejects(postGroupImages(v,params,cx),/disconnected/);
  assert.equal(v.groupUpload.failed,true);
  assert.equal((await postGroupImages(v,{...params,nonce:"second"},cx)).message,123);
  assert.equal(v.groupUpload,null);
  assert.deepEqual(calls.map(c=>c.op),["room.sendImages","room.sendImages","room.post"]);
});

test("discard or room change cannot convert a late upload into a post",async()=>{
  for (const discard of [true,false]) {
    let resolve;
    const waiting=new Promise(done=>{resolve=done;});
    const calls=[];
    const v=view(async(op,p)=>{
      calls.push(op);
      if (op==="room.sendImages") return waiting;
      assert.equal(p.room,"r");
      assert.equal(p.attachments,undefined);
      return {};
    });
    const pending=postGroupImages(v,params,cx);
    if (discard) discardGroupImages(v);
    else v.room.id="s";
    resolve({attachments:["/stored.png"]});
    await assert.rejects(pending);
    assert.ok(calls.includes("room.releaseImages"));
    assert.ok(!calls.includes("room.post"));
  }
});

test("image transfer requires explicit group selection, pairing, capability and current store",async()=>{
  const v=view(()=>assert.fail("unexpected call"));
  assert.equal(groupImageProblem(v),"");
  v.groupImageSources.clear();
  await assert.rejects(postGroupImages(v,params,cx),/選び直/);
  v.data.groupUploads=false;
  assert.match(groupImageProblem(v),/更新/);
  v.host.environmentId=null;
  assert.match(groupImageProblem(v),/登録/);
  v.room=null;
  assert.match(groupImageProblem(v),/添付できません/);
});

test("reply resolves the current name, refuses ambiguity and follows defaults after departure",()=>{
  const state={members:[],files:[],reply:{bot:"a",revision:1}};
  const room={revision:2,mode:"mention"};
  const bots=[{id:"a",name:"New"},{id:"b",name:"B"}];
  assert.equal(audienceForDraft("続き",room,bots,state).addressed,"@New\t続き");
  assert.equal(audienceForDraft("続き",room,[...bots,{id:"c",name:"New"}],state).invalid,true);
  assert.deepEqual(audienceForDraft("続き",room,bots.slice(1),state).ids,[]);
  assert.equal(audienceForDraft("/compact",room,bots,state).addressed,undefined);
  assert.deepEqual(audienceForDraft("@B 続き",room,bots,state).ids,["b"]);
  assert.equal(audienceForDraft("@unknown 続き",room,bots,{...state,members:["a"]}).invalid,true);
});

test("a server-confirmed empty group remains in the catalog and a late response outranks stopped",()=>{
  const rows=sidebarCatalog({bots:[],chats:[],rooms:[{id:"r",name:"empty",empty:true}]});
  assert.equal(rows[0].id,"r");
  assert.match(askLabel({state:"unknown"}),/後で/);
  assert.match(askLabel({state:"sent",stopped:true}),/後で/);
  assert.equal(askLabel({stopped:true,reply:{kind:"answer",text:"later"}}),"回答");
});

import { groupPromptChoice } from "../../mods/bots/group-turn-state.js";
import { addressedQuestion } from "../../mods/bots/reply.js";
test("public questions follow the selected or linked seat and cannot post to an ambiguous name",()=>{
  const room={id:"r",mode:"all"};
  const data={
    chats:[{id:"z",room:"r",seat:1},{id:"a",room:"r",seat:0},{id:"old",closed:true,room:"r"}],
    approvals:[{id:"x",chat:"z"}],groupQuestions:[{id:"p",chat:"a",bot:"A",asyncQuestion:true}],
  };
  assert.equal(groupPromptChoice(data,room).current.id,"x");
  assert.equal(groupPromptChoice(data,room,null,"a").current.id,"p");
  assert.equal(groupPromptChoice(data,room,"z","a").current.id,"x");
  const q=data.groupQuestions[0];
  const roster=[{id:"A",name:"East"},{id:"B",name:"West"}];
  assert.equal(addressedQuestion(q,room,roster,"yes"),"@East\tyes");
  assert.throws(()=>addressedQuestion(q,room,roster,"@West yes"));
  assert.throws(()=>addressedQuestion(q,room,roster,"/compact"));
  assert.throws(()=>addressedQuestion(q,room,[...roster,{id:"C",name:"East"}],"yes"));
});

import { displayedAnswers } from "../../mods/bots/room-timeline.js";
test("compact recognized only after replying sends the exact addressed command without a quote",()=>{
  const bots=[{id:"a",name:"東"},{id:"b",name:"西"}], room={mode:"all"};
  const state={files:[],members:[],reply:{bot:"a",name:"旧名",text:"前の返答"}};
  const post=raw=>groupPostFields(raw.trim(),state,audienceForDraft(raw,room,bots,state));
  assert.deepEqual(post(", /compact"),{body:"@東\t, /compact",members:["a"]});
  assert.deepEqual(post("/compact"),{body:"/compact",members:["a"]});
  assert.deepEqual(post("@西 /compact"),{body:"@西 /compact",members:["b"]});
  state.members=["b"];
  assert.deepEqual(post("@東 /compact"),{body:"@東 /compact",members:["b"]});
  state.members=[];
  state.files=["picture.png"];
  assert.match(post(", /compact").body,/> 前の返答\n\n@東\t, \/compact$/);
  state.files=[];
  state.reply=null;
  assert.deepEqual(post(", /compact"),{body:", /compact",members:[]});
});

test("compact keeps the override and reply target, and image numbers must be present",()=>{
  const bots=[{id:"a",name:"A"},{id:"b",name:"B"}], room={mode:"all"};
  const state={files:[],members:["a"]};
  for (const body of ["/compact","@B /compact @A"]) {
    const target=audienceForDraft(body,room,bots,state);
    assert.ok(target.command);
    assert.deepEqual(target.ids,["a"]);
  }
  state.members=[];
  state.reply={bot:"a"};
  assert.deepEqual(audienceForDraft("/compact",room,bots,state).ids,["a"]);
  state.reply=null;
  assert.ok(!audienceForDraft(", /compact",room,bots,state).command);
  assert.ok(!audienceForDraft("@A\n    /compact",room,bots,state).command);
  state.files=["image.png"];
  assert.ok(audienceForDraft("[Image #1] @不明 本文",room,bots,state).invalid);
  assert.ok(!audienceForDraft("[Image #2] @不明 本文",room,bots,state).invalid);
});

test("unread receipts only cover replies displayed on the current page",()=>{
  const answer={requestId:"one",answeredAt:10,reply:{kind:"answer",text:"visible"}};
  const late={...answer,requestId:"two",answerAfter:60};
  const m={id:1,role:"owner",remoteAsks:[answer,late,{requestId:"waiting",state:"sending"}]};
  assert.deepEqual(displayedAnswers([m]),[{id:"one",at:10}]);
  const anchor={id:60,role:"owner",priorAnswers:[{ask:late,id:1,text:"request"}]};
  assert.deepEqual(displayedAnswers([anchor]),[{id:"two",at:10}]);
  assert.deepEqual(displayedAnswers([m,anchor]),[{id:"one",at:10},{id:"two",at:10}]);
});

test("timeout interrupts the transfer before retry and rotates the attempt without replacing the post",async()=>{
  let resolve;
  const pending=new Promise(done=>{resolve=done});
  const calls=[];
  const v=view(async(op,p)=>{
    calls.push({op,p});
    if (op==="room.sendImages") return calls.length===1 ? pending : {attachments:["/stored.png"]};
    return {};
  });
  await assert.rejects(postGroupImages(v,params,{sleep:()=>Promise.resolve()}),/時間/);
  assert.equal(calls[1].op,"room.releaseImages");
  assert.equal(calls[1].p.attempt,calls[0].p.attempt);
  await assert.rejects(postGroupImages(v,params,cx),/終了/);
  resolve({attachments:["/late.png"]});
  await pending;
  await new Promise(done=>setImmediate(done));
  await postGroupImages(v,params,cx);
  assert.equal(calls.filter(c=>c.op==="room.post").length,1);
  assert.notEqual(calls.at(-1).p.attempt,calls[0].p.attempt);
  assert.equal(calls.at(-1).p.nonce,calls[0].p.nonce);
});

import { confirmGroupOpen, createGroupOnHost, retryGroupOpen } from "../../mods/bots/group-write.js";
test("failed first read reopens the saved group without recreating it",async()=>{
  const origin={expectedRoot:"/store",expectedEnvironment:"east"};
  const calls=[];
  const v={ready:true,data:{root:"/store",environmentId:"east"},host:{primary:true,key:"host"},
    rpc:{call:async op=>{calls.push(op);return {chat:"saved",group:{name:"班",hostId:"local"}}}},
    select(_,id){this.cid=id;},reload(){calls.push("read");}};
  const result=await createGroupOnHost(v,{name:"班",...origin},{});
  const target=v.groupOpenOrigin={chat:result.chat,origin};
  retryGroupOpen(v,{},target);
  assert.equal(confirmGroupOpen(v,v.data),false);
  v.data.root="/other";
  retryGroupOpen(v,{},target);
  assert.match(v.error,/実行先/);
  v.data.root="/store";
  retryGroupOpen(v,{},target);
  Object.assign(v.data,{messages:[],chats:[{id:"saved",room:"r"}],rooms:[{id:"r"}]});
  assert.ok(confirmGroupOpen(v,v.data));
  assert.equal(v.groupOpenOrigin,null);
  assert.deepEqual(calls,["room.create","read","read"]);
});
