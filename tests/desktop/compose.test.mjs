import {test} from "node:test";
import assert from "node:assert/strict";
import { ChatDrafts, insertionRange } from "../../mods/bots/chat-draft.js";
import { enterAction, composing, markdownEdit, recall, afterComposition, releaseEdits } from "../../mods/bots/compose-edit.js";
import { contextUsage, goalCapability, goalObjective, goalError, visibleGoal, changeGoal } from "../../mods/bots/chat-goal.js";
import { dispatchInput, submitChord, composeScope, references, bytes, pick, readSkills, botLink, chatChoices, readChats, primary, reordered, promptChoices, queueAction, keyAction, queuedHead, selection, readPurposes, storePaste } from "../../mods/bots/compose-model.js";
import { requestRewind, rewindTarget, restorePrompt } from "../../mods/bots/chat-rewind.js";
import { showLatest, refreshReading, followed, railIndices, displayIndex, filterOutline, stepMatch, matchRange, ownerMarkup, historyLoad } from "../../mods/bots/transcript-index.js";
import { submitChatDraft } from "../../mods/bots/transcript-actions.js";
import { chatSizeKey, appearanceStep, toolbarLayout } from "../../mods/bots/chat-appearance.js";

const memory=()=> {
  const map=new Map();
  return {setItem:(k,v)=>map.set(k,v), removeItem:k=>map.delete(k), getItem:k=>map.get(k)??null};
};
const cursor=(start)=>({start,end:start});
function panel() {
  const sender={id:"self",name:"A"}, other={id:"b",name:"B"};
  const chat={id:"h",bot:"self",kind:"home",agent:"codex",latest:4};
  const drafts=new ChatDrafts(memory());
  drafts.open("here");
  return { active:true, mode:"home", ready:true, cid:"h", chat, drafts, bot:sender, host:{key:"a"},
    data:{environmentId:"wsl",root:"/pod",bots:[sender,other],chats:[chat],messages:[]},
    inputs:{message:{value:()=>drafts.state.body,selected_range:()=>cursor(drafts.state.body.length)}},
    compose:{key:"here",reads:new Map(),focus:true},canUseComposer:()=>true};
}

test("three submit settings, alternate and head chords, IME and zoom",()=>{
  for(const [mode,actions] of [
    ["enter",["send","alternate","newline","alternate"]],
    ["mod-enter",["newline","send","newline","alternate"]],
    ["shift-enter",["newline","alternate","send","alternate"]]
  ]) {
    assert.deepEqual(["enter","ctrl-enter","shift-enter","cmd-alt-enter"].map((key)=>enterAction(key,mode)),actions);
    assert.equal(enterAction("ctrl-shift-enter",mode),"head");
    assert.equal(enterAction("alt-enter",mode),"newline");
  }
  for(const e of [{isComposing:true},{keyCode:229},{nativeEvent:{isComposing:true}}]) assert.ok(composing(e));
  assert.deepEqual(["cmd-0","ctrl-numpadadd","cmd-shift-+","ctrl-numpadsubtract"].map(appearanceStep),[0,1,1,-1]);
});
test("ordered siblings, nested children and fenced text",()=>{
  const newline=(t,at=t.length)=>markdownEdit(t,cursor(at),"enter",true)?.body;
  assert.equal(newline("01. A\n02. B",5),"01. A\n02. \n03. B");
  assert.equal(newline("- [x] a"),"- [x] a\n- [ ] ");
  assert.equal(newline("- x\n  - "),"- x\n- ");
  assert.equal(newline("- "),"");
  assert.equal(markdownEdit("- A\n- B\n  - C",cursor(7),"tab").body,"- A\n  - B\n    - C");
  assert.equal(markdownEdit("- A\n  - B\n    - C",cursor(9),"shift-tab").body,"- A\n- B\n  - C");
  assert.equal(markdownEdit("~~~\nA\nB\n~~~",{start:4,end:8},"tab").body,"~~~\n  A\n  B\n~~~");
  assert.equal(newline("~~~\n  x"),"~~~\n  x\n  ");
  assert.equal(newline("~~~\nA\n\n"),"~~~\nA\n~~~\n");
  assert.equal(markdownEdit("~~~\nA\n~~~",cursor(9),"right").body,"~~~\nA\n~~~\n");
  assert.equal(markdownEdit("~~~\nA\n~~~",cursor(7),"right"),undefined);
  assert.equal(markdownEdit("- A",{start:0,end:2},"enter",true),undefined);
});
test("history excludes foreign senders and merges adjacent identical text",()=>{
  const rows=[" a ","a"," /compact ","user","ignored"].map((body,i)=>({role:"owner",body,id:i+1}));
  rows[3].source="bot";
  rows[4].automationRun=true;
  const next=recall(rows,null,"",cursor(0),-1);
  assert.deepEqual(next,{id:3,text:"/compact"});
  assert.deepEqual(recall(rows,next,next.text,cursor(8),-1),{id:2,text:"a"});
  assert.equal(recall(rows,next,next.text,cursor(8),1).text,"");
  assert.equal(recall(rows,next,"edited",cursor(6),-1),undefined);
  assert.equal(recall(rows,next,next.text,cursor(0),1).text,"");
});
test("host-qualified mention choices and stale responses",async()=>{
  const v=panel(), other=v.data.bots[1];
  v.fleet={panels:[v,{host:{name:"別"},data:{bots:[other]}}]};
  v.drafts.edit("@");
  const menu=promptChoices(v);
  assert.equal(menu.options.length,3);
  assert.ok(menu.options[2].unavailable);
  const rows=[{id:"1",bot:"b",kind:"home",title:"home"},{id:"2",bot:"b",kind:"chat",title:"A",preview:"abc"},
    {id:"3",bot:"b",kind:"chat",closed:true},{id:"4",bot:"b",kind:"worker"}];
  assert.deepEqual(chatChoices(rows,[rows[1]],"b","h","").map((r)=>r.id),["2","1"]);
  assert.equal(chatChoices(rows,[],"b","h","A abc").length,1);
  assert.equal(botLink(other,rows[0],"self"),"[Bot: B](bot:b)");
  assert.equal(botLink(other,rows[0],"b"),"[Bot: B](bot-chat:b/1)");
  const token=botLink(other,rows[1],"self");
  assert.throws(()=>references(token,v),/確認/);
  const jobs=[], cx={spawn:(fn)=>jobs.push(fn(cx)),notify(){},sleep:async()=>{}};
  const calls=[];
  v.rpc={async call(method,params){calls.push({method,params});return {chats:rows};}};
  readChats(v,cx,"b");
  readChats(v,cx,"b",true);
  readChats(v,cx,"b",true);
  await jobs[0]; await jobs[1];
  assert.equal(calls.length,2);
  assert.equal(calls[0].method,"bots.chats");
  assert.equal(calls[0].params.expectedEnvironment,"wsl");
  assert.deepEqual(references(token,v),[{bot:"b",host:"wsl",chat:"2"}]);
  assert.throws(()=>references("[Bot: B](bot:b@elsewhere)",v));
  rows[1].closed=true;
  assert.throws(()=>references(token,v),/終了/);
  readChats(v,cx,"b",true);
  v.compose={reads:new Map()};
  await jobs[2];
  assert.equal(v.compose.reads.size,0);
});
test("a conflicting window does not overwrite the editor, accepted text is subtracted only once",async()=>{
  const store=memory(), broadcasts=[], warnings=[];
  const make=()=>new ChatDrafts(store,(m)=>warnings.push(m),(k)=>broadcasts.push(k));
  const a=make(), b=make(), jobs=[];
  const cx={spawn:(fn)=>jobs.push(fn(cx)),sleep:async(ms)=>assert.equal(ms,250), notify(){}};
  a.open("k"); b.open("k");
  a.edit("first",cx); a.edit("first!",cx);
  assert.equal(jobs.length,1);
  assert.equal(a.read("k"),"");
  await Promise.all(jobs);
  assert.deepEqual(broadcasts,["k"]);
  assert.equal(b.refresh("k",""),true);
  b.edit("second");
  a.edit("my work");
  assert.equal(a.conflict,true);
  assert.equal(a.refresh("k","my work"),false);
  assert.equal(a.read("k"),"second");
  a.open("other"); assert.equal(a.open("k"),"my work");
  assert.ok(warnings.length);
  b.update({files:["a.png"],reply:{name:"B",text:"quote"}});
  const state=b.state;
  let accepted, text="second", range;
  const v={drafts:b,cid:"h",request:(_,op,args,ok)=>{accepted=ok;},
    inputs:{message:{value:()=>text,set_value:(value)=>{text=value;},
      selected_range:()=>cursor(text.length),set_selected_range:(r)=>{range=r;}}}};
  submitChatDraft(v,{}, {chat:"h"},"k",state,text,false);
  text+="追記";
  b.update({body:text,files:["a.png","b.png"]});
  accepted();
  assert.equal(text,"追記");
  assert.deepEqual(range,cursor(2));
  assert.deepEqual(b.state.files,["b.png"]);
  assert.equal(b.state.reply,undefined);
  const copy=b.state;
  b.edit("編集済みの本文");
  b.accepted("k",copy,false);
  assert.equal(b.state.body,"編集済みの本文");
});
test("queue and attachment changes are bounded and preserve new paths",()=>{
  const v=panel();
  v.chat.running=true;
  assert.equal(primary(v).stop,true);
  v.drafts.edit("reply");
  v.bot.follow="queue";
  assert.equal(primary(v,true).steer,true);
  assert.equal(primary(v).steer,false);
  v.drafts.addFiles("here",["f.png"]);
  assert.equal(primary(v,true).steer,false);
  assert.deepEqual(reordered(["a","new","c"],["c","old","a"]),["c","new","a"]);
  assert.deepEqual(reordered(["a","b"],["b","a","a"]),["a","b"]);
  assert.equal(bytes("鯨🐋"),7);
  let request;
  v.request=(_,op,p)=>{request=p;};
  v.data.messages=[{chat:"h",body:"first",id:1,role:"owner",delivery:"queued"}];
  queueAction(v,{}, queuedHead(v),"send",undefined,true);
  v.drafts.removeFile("here","f.png");
  v.drafts.edit("");
  assert.equal(primary(v,true).head.id,1);
  assert.ok(!primary(v,true).stop);
  v.compose.spent=true;
  assert.equal(primary(v,true).head,null);
  assert.equal(request.head,true);
  assert.equal(request.expectedEnvironment,"wsl");
  v.host.environmentId="replacement";
  request=null;
  queueAction(v,{}, queuedHead(v),"send",undefined,true);
  assert.equal(request,null);
});
test("literal whitespace, repeated occurrences, rail filtering and near-bottom intent",()=>{
  const entries=displayIndex([{id:2,body:" x  X "},{id:3,body:"X x "}]," x ");
  assert.deepEqual(entries,[{id:2,count:2},{id:3,count:1}]);
  assert.deepEqual(stepMatch(entries,-1),{index:2,id:3,count:3,within:0});
  assert.equal(stepMatch(entries,3).id,2);
  assert.deepEqual(matchRange(" x  X "," x ",1),{start:3,end:6});
  assert.equal(displayIndex([{body:"   ",role:"owner"}],"   ").length,0);
  assert.equal(railIndices(100,1).length,3);
  assert.equal(railIndices(100,1000).length,20);
  assert.deepEqual(filterOutline([{text:"猫"},{text:"A"}]," a "),[{text:"A"}]);
  const edge={height:700,viewport:500,y:200,remaining:0};
  const away={...edge,y:190,remaining:10};
  assert.equal(followed(edge,away,true,false),false);
  assert.equal(followed(edge,away,true,true),true);
  assert.equal(followed(edge,{...away,height:740},true,false),true);
  assert.equal(followed(away,{...edge,remaining:4},false,false),true);
});
test("rewind checks the turn and current store before confirmation and again at acceptance",async()=>{
  const v=panel(), jobs=[], m={id:2,role:"owner",delivery:"sent",body:"text"};
  v.data.messages=[m,{id:4,role:"agent",delivery:"saved",body:"OK"}];
  assert.equal(rewindTarget(v,{...m,reply_to:1}),undefined);
  // What followed by itself goes back with the request. Other work does not.
  const more=v.data.messages;
  for (const [row,allowed] of [[{role:"progress"},true],[{role:"woken",purpose:"woken"},true],[{role:"agent",purpose:"asked"},true],
    [{role:"owner",purpose:"continuation",nonce:"limit/1/2"},true],[{role:"owner",purpose:"continuation",nonce:"continue/a"},false],
    [{role:"peer"},false],[{role:"agent",source:"x"},false]]) {
    v.data.messages=[...more,{id:5,delivery:"saved",body:"続き",...row}];
    assert.equal(rewindTarget(v,m),allowed?"":"別の仕事に関係する発言は巻き戻せません。",JSON.stringify(row));
  }
  v.data.messages=more;
  const cx={spawn:fn=>jobs.push(fn(cx)),notify(){}};
  v.rpc={async call(method,p){assert.equal(method,"chat.rewindCheck");assert.equal(p.last,4);return {epoch:"e"};}};
  requestRewind(v,cx,m);
  await jobs[0];
  assert.equal(v.confirm.cancelFirst,true);
  v.chat.latest=5;
  v.confirm.save(cx);
  assert.equal(jobs.length,1);
  assert.match(v.error,/変わり/);
  v.confirm=null;
  v.chat.latest=4;
  requestRewind(v,cx,m);
  v.data.root="/elsewhere";
  await jobs[1];
  assert.equal(v.confirm,null);
});

function editor() {
  const v=panel(), sent=[], calls=[], list=[];
  let text="", range=cursor(0);
  const field=v.inputs.message={
    value:()=>text, selected_range:()=>range,
    set_value:(t)=>{text=t;}, set_selected_range:(r)=>{range=r;}, focus(){}
  };
  const write=(t,at=t.length)=>{
    field.set_value(t);
    field.set_selected_range(cursor(at));
    v.drafts.edit(t);
    v.compose.hidden=v.compose.drill=null;
    v.compose.index=0;
  };
  v.mentionScroll={scroll_to_item:(i)=>list.push(i)};
  v.send=(_,alt)=>sent.push([text,alt]);
  v.request=(_,op,p)=>calls.push([op,p]);
  const key=(k,mode="enter",event={})=>keyAction(v,k,event,{notify(){}},mode);
  return {v,field,write,key,sent,calls,list};
}
test("editor actions honor command precedence, head hold, approval and alternate",()=>{
  const {v,field,write,key,sent,calls}=editor();
  v.chat.running=true;
  v.bot.follow="queue";
  v.data.messages=[{id:3,chat:"h",body:"first",delivery:"queued",role:"owner"}];
  write("/com");
  key("ctrl-shift-enter","enter",{is_held:true});
  assert.deepEqual(calls,[]);
  key("ctrl-shift-enter");
  assert.equal(calls[0][1].head,true);
  assert.equal(field.value(),"/com");
  key("ctrl-enter","enter",{is_held:true});
  assert.deepEqual(sent,[["/compact",undefined]]);
  write("本文");
  key("ctrl-enter","enter",{is_held:true});
  key("ctrl-enter","enter",{keyCode:229});
  key("enter","enter",{nativeEvent:{isComposing:true}});
  assert.equal(sent.length,1);
  key("ctrl-enter");
  assert.deepEqual(sent.at(-1),["本文",true]);
  write("");
  key("ctrl-enter");
  assert.equal(calls.length,2);
  v.canUseComposer=()=>false;
  assert.equal(key("ctrl-shift-enter"),false);
  assert.equal(calls.length,2);
  v.canUseComposer=()=>true;
  v.bot.shareViewer=true;
  assert.equal(selection(v),undefined);
  assert.equal(key("enter"),false);
});
test("editor choices cycle, omit blocked targets and handle empty results and Escape before reply",()=>{
  const {v,field,write,key,sent,list}=editor();
  write("@");
  v.drafts.update({reply:{name:"A",text:"old"}});
  assert.ok(key("up")); assert.deepEqual(list,[1]);
  assert.ok(key("down")); assert.deepEqual(list,[1,0]);
  key("escape");
  assert.ok(v.drafts.state.reply);
  key("escape");
  assert.equal(v.drafts.state.reply,undefined);
  write("@");
  const other={bot:"self",id:"else",kind:"chat",title:"A"};
  v.compose.reads.set("self",{rows:[other]});
  key("tab");
  assert.ok(v.compose.drill);
  key("left");
  assert.ok(!v.compose.drill);
  key("right");
  assert.ok(v.compose.drill);
  key("enter");
  assert.ok(field.value().includes("bot-chat:self/else"));
  write("@B");
  key("ctrl-enter","mod-enter");
  assert.deepEqual(sent,[["@B",false]]);
  key("alt-enter");
  assert.equal(field.value(),"@B\n");
  write("@absent");
  v.compose.files={loading:true};
  assert.equal(key("enter"),true);
  assert.equal(sent.length,1);
  assert.equal(key("enter","mod-enter"),true);
  assert.equal(field.value(),"@absent\n");
  write("/com");
  v.drafts.addFiles("here",["x"]);
  key("enter");
  assert.match(v.error,/添付/);
  assert.equal(field.value(),"/com");
  assert.equal(sent.length,1);
});
test("editor navigates history, inserts list items and suppresses a held stop",()=>{
  const {v,field,write,key}=editor();
  v.data.messages=[{id:1,chat:"h",role:"owner",body:"first"},
    {id:2,chat:"h",role:"owner",body:"next",delivery:"running"}];
  key("up");
  assert.equal(field.value(),"next");
  assert.deepEqual(field.selected_range(),cursor(4));
  key("up"); assert.equal(field.value(),"first");
  key("down"); key("down");
  assert.equal(field.value(),"");
  write("1. 次");
  key("enter","mod-enter");
  assert.equal(field.value(),"1. 次\n2. ");
  v.chat.running=true;
  assert.equal(key("escape","enter",{is_held:true}),false);
  assert.ok(!v.confirm);
  assert.equal(key("escape"),true);
  assert.ok(v.confirm);
});
test("external additions wait for composition, stay ordered and respect the draft identity",()=>{
  const {v}=editor();
  const edits=[];
  v.compose.composing=true;
  afterComposition(v,()=>edits.push("text"));
  afterComposition(v,()=>edits.push("files"));
  releaseEdits(v);
  assert.deepEqual(edits,[]);
  v.compose.composing=false;
  releaseEdits(v); releaseEdits(v);
  assert.deepEqual(edits,["text","files"]);
  v.compose.composing=true;
  afterComposition(v,()=>edits.push("old"));
  v.drafts.open("other");
  v.compose.composing=false;
  releaseEdits(v);
  assert.deepEqual(edits,["text","files"]);
});
test("a host rejecting referenced sends never receives a plain retry, switched drafts keep later edits",()=>{
  const {v,write,calls,field}=editor();
  write("本文");
  let done;
  v.request=(_,op,p,after)=>{calls.push(op);done=after;};
  submitChatDraft(v,{}, {chat:"h",references:[{bot:"b",host:"wsl"}]},"here",v.drafts.state,field.value(),false);
  assert.deepEqual(calls,["chat.sendReferenced"]);
  write("本文追記");
  v.drafts.open("other");
  write("別の会話");
  done();
  assert.equal(field.value(),"別の会話");
  assert.equal(v.drafts.read("here"),"追記");
  assert.equal(v.drafts.submitting.size,0);
});

test("paste fragments respect the frame limit, Unicode boundaries, origin and sequence", async()=>{
  const origin=selection(panel()), text="a".repeat(1024*1024-1)+"🐋猫", calls=[], progress=[];
  const rpc={async call(op,p){
    assert.equal(op,"chat.prepareAttachment");
    assert.equal(p.expectedEnvironment,origin.expectedEnvironment);
    assert.equal(p.expectedRoot,origin.expectedRoot);
    assert.equal(p.total,bytes(text));
    calls.push(p);
    return !p.ticket ? {ticket:"one",offset:bytes(p.text)} : {path:"/pod/attachments/test.txt"};
  }};
  assert.equal((await storePaste(rpc,origin,text,()=>true,n=>progress.push(n))).path,"/pod/attachments/test.txt");
  assert.equal(calls.length,2);
  assert.equal(calls[1].text,"🐋猫");
  assert.equal(calls[1].offset,1024*1024-1);
  assert.equal(progress.length,1);
  await assert.rejects(storePaste({call:async()=>({ticket:"bad",offset:1})},origin,text,()=>true,()=>{}),/位置/);
  let alive=true;
  const gone=await storePaste(rpc,origin,text,()=>alive,()=>{alive=false;});
  assert.equal(gone,undefined);
  assert.equal(calls.length,3);
});
test("purposes use the correct environment even when different hosts reuse a bot id",async()=>{
  const v=panel(), other=panel(), jobs=[], seen=[];
  other.host={key:"b"}; other.data.environmentId="ubuntu";
  v.fleet={panels:[v,other]};
  v.drafts.edit("@B");
  for (const host of [v,other]) host.rpc={async call(method,p) {
    assert.equal(method,"bots.list");
    assert.equal(p.expectedEnvironment,host.data.environmentId);
    assert.equal(p.expectedRoot,host.data.root);
    assert.equal(p.withoutChats,true);
    seen.push(host.host.key);
    return {bots:[{id:"b",specialty:host.data.environmentId}]};
  }};
  const cx={spawn:fn=>jobs.push(fn(cx)),sleep:async()=>{},notify(){}};
  readPurposes(v,cx); readPurposes(v,cx);
  await Promise.all(jobs);
  assert.deepEqual(seen,["a","b"]);
  const choices=promptChoices(v);
  assert.deepEqual(choices.options.map((item)=>item.detail),["wsl","ubuntu"]);
  assert.ok(choices.options[1].unavailable);
});

test("goal capability, explicit selection and completion are distinct from a normal slash prompt",()=>{
  const v=panel(), input=v.inputs.message;
  const s=v.compose;
  Object.assign(s,{host:v.host.key,environment:v.data.environmentId,root:v.data.root,chat:v.cid});
  v.drafts.edit("/goal");
  let sends=0;
  v.send=()=>sends++;
  keyAction(v,"enter",{},{},"enter");
  assert.equal(sends,1);
  assert.ok(!v.drafts.state.goal);
  v.data.composerGoal={chat:v.cid,agent:"codex",live:"session",builtin:false,goal:{objective:"内容",status:"usageLimited"}};
  assert.equal(visibleGoal(v).label,"上限に到達");
  assert.ok(!visibleGoal(v).canChange);
  assert.ok(!goalCapability(v));
  v.chat.agent=v.data.composerGoal.agent="agy";
  v.data.composerGoal.builtin=true;
  const text="本文 /go 続き";
  v.drafts.edit(text);
  let point=cursor(6);
  Object.assign(input,{focus(){},selected_range:()=>point,set_value:(text)=>v.drafts.edit(text),set_selected_range:(range)=>point=range});
  const menu=promptChoices(v);
  pick(v,{},menu,0);
  assert.equal(sends,1);
  assert.equal(input.value(),"本文  続き");
  assert.equal(point.start,3);
  assert.equal(v.drafts.state.goal,"session");
  v.drafts.open("here");
  assert.equal(v.drafts.state.goal,"session");
  v.drafts.addFiles("here",["image"]);
  assert.match(goalError(v,"  "),/目標を入力/);
  assert.match(goalError(v,"/goal "),/目標を入力/);
  assert.equal(goalObjective("/Goal  内容\n2行目  "),"内容\n2行目");
  assert.equal(goalObjective("文中の /goal は残す"),"文中の /goal は残す");
  assert.match(goalError(v,"内容"),/添付/);
  v.drafts.removeFile("here","image");
  assert.equal(goalError(v,"内容"),"");
  v.data.composerGoal.live="elsewhere";
  assert.match(goalError(v,"内容"),/入力先/);
  v.data.composerGoal.live="session";
  const submitted=v.drafts.state;
  v.drafts.edit(submitted.body+"追記");
  v.drafts.accepted("here",submitted,true);
  assert.equal(input.value(),"追記");
  assert.equal(v.drafts.state.goal,"session");
  v.drafts.accepted("here",v.drafts.state,true);
  assert.ok(!v.drafts.state.goal);
  assert.equal(input.value(),"");
});
test("agent controls compare the currently reported goal and do not submit a draft",()=>{
  const v=panel();
  Object.assign(v.compose,{host:v.host.key,environment:v.data.environmentId,root:v.data.root,chat:v.cid});
  v.chat.agent="grok";
  const report=v.data.composerGoal={chat:v.cid,agent:"grok",live:"session",builtin:true,goal:{objective:"確認",status:"paused",seconds:12}};
  v.drafts.edit("別の文");
  const calls=[];
  v.request=(_,method,params)=>calls.push({method,params});
  const state=visibleGoal(v);
  assert.equal(state.elapsed,12);
  assert.ok(state.resume);
  changeGoal(v,{},state,"resume",selection(v),"once");
  assert.equal(calls[0].method,"chat.sendGoal");
  assert.equal(calls[0].params.body,"/goal resume");
  assert.equal(v.drafts.state.body,"別の文");
  report.goal={...report.goal,status:"budgetLimited"};
  changeGoal(v,{},state,"clear",selection(v),"stale");
  assert.ok(!visibleGoal(v).resume);
  assert.equal(calls.length,1);
  v.busy=true;
  assert.ok(!visibleGoal(v).canChange);
  v.busy=false;
  changeGoal(v,{},visibleGoal(v),"clear",selection(v),"current");
  assert.equal(calls[1].params.body,"/goal clear");
  report.goal.status="complete";
  assert.ok(!visibleGoal(v));
  report.goal.status="active";
  v.data.environmentId="elsewhere";
  assert.ok(!visibleGoal(v));
});
test("measured toolbar widths compact first, then move lower priority controls unless open",()=>{
  const full=["goal","context","draft"];
  const fit=toolbarLayout(600,{model:190},full);
  assert.ok(!fit.compact);
  assert.equal(fit.hidden.size,0);
  const compact=toolbarLayout(275,{model:190},full);
  assert.ok(compact.compact);
  assert.equal(compact.hidden.size,0);
  const menu=toolbarLayout(206,{model:190},full);
  assert.deepEqual([...menu.hidden],["context","draft","goal"]);
  const open=toolbarLayout(600,{model:190},full,[...menu.hidden]);
  assert.deepEqual([...open.hidden],[...menu.hidden]);
  const tiny=toolbarLayout(80,{model:190},full,null,"permission");
  assert.ok(!tiny.hidden.has("permission"));
  assert.ok(tiny.wrap);
  const v=panel();
  Object.assign(v.compose,{host:v.host.key,environment:v.data.environmentId,root:v.data.root,chat:v.cid});
  v.data.composerGoal={chat:v.cid,agent:"codex",usage:{used:1000,window:4000}};
  assert.equal(contextUsage(v).percent,25);
  v.data.composerGoal.usage.window=0;
  assert.ok(!contextUsage(v));
});

test("an accepted rewind after navigation restores text and files only to the issuing draft",async()=>{
  const {v,field,write}=editor(), jobs=[];
  const m={id:2,role:"owner",delivery:"sent",body:"以前の文",attachments:'["/image.png"]'};
  v.data.messages=[m,{id:4,role:"agent",delivery:"saved",body:"OK"}];
  write("下書き");
  let reply, unblock;
  const cx={spawn:fn=>jobs.push(fn(cx)),notify(){},
    sleep:ms=>new Promise((resolve)=>{if(ms===120000)unblock=resolve;})};
  v.rpc={async call(method,p){
    assert.equal(p.returnAttachments,true);
    if (method==="chat.rewindCheck") return {epoch:"stamp",draft:m.body,draftFiles:["/image.png"]};
    assert.equal(method,"chat.rewind");
    assert.equal(p.expectedEpoch,"stamp");
    return new Promise(resolve=>reply=resolve);
  }};
  requestRewind(v,cx,m);
  await jobs[0];
  v.confirm.save(cx);
  v.confirm=null;
  v.cid="different";
  v.drafts.open("other");
  v.rewinding=null;
  write("別の会話");
  reply({chat:"h",draft:m.body,draftFiles:["/image.png"]});
  for(let i=0;i<10 && !unblock;i++) await Promise.resolve();
  assert.equal(field.value(),"別の会話");
  assert.equal(v.drafts.read("here"),"下書き\n\n以前の文");
  assert.equal(v.rewindStates.get("here").awaiting,true);
  unblock();
  await jobs[1];
  assert.ok(!v.rewindStates.has("here"));
  v.drafts.open("here");
  assert.deepEqual(v.drafts.state.files,["/image.png"]);
});

test("rewind appends after current input, restores a free reply strip and preserves a different quote",()=>{
  const body="> Replying to the earlier message from A:\n> one\n\nanswer";
  const old={body:"typing ",files:["one"]};
  const next=restorePrompt(old,body,["two"]);
  assert.deepEqual(next,{body:"typing\n\nanswer",files:["one","two"],reply:{name:"A",text:"one"}});
  const other=restorePrompt({...old,reply:{name:"B",text:"two"}},body,[]);
  assert.equal(other.body,"typing\n\n"+body);
  assert.equal(other.reply.name,"B");
  assert.equal(restorePrompt(old,"typing",[]).body,old.body);
  assert.equal(restorePrompt({...old,body:"/compact"},"answer",[]).body,"answer");
});

test("attachments and pending references bind session, launch, cwd, agent, root, pane and host",()=>{
  const v=panel();
  const first=composeScope(v);
  assert.deepEqual(selection(v).expectedChat,{botRevision:undefined,effectivePermission:"standard",session:null, launch:null, cwd:null, agent:"codex",
    model:null,agent_effort:null,service_tier:null,permission_choice:null});
  for (const field of ["session","launch","cwd","agent","bot"]) {
    const old=v.chat[field];
    v.chat[field]="changed";
    assert.notEqual(composeScope(v),first);
    v.chat[field]=old;
  }
  for (const [target,field] of [[v.bot,"revision"],[v.bot,"permission"],[v.bot,"agent"],[v.host,"key"],[v.data,"root"],[v.data,"environmentId"],[v,"cid"],[v.drafts,"key"]]) {
    const old=target[field];
    target[field]="changed";
    assert.notEqual(composeScope(v),first);
    target[field]=old;
  }
});
test("owner matches preserve escaped text and normalized grapheme boundaries",()=>{
  const text="<a>İ I\u0307&";
  const reader={open:true,query:"i",match:{id:2,within:1}};
  assert.equal(ownerMarkup(text,reader,2),"&lt;a&gt;İ <strong>I\u0307</strong>&amp;");
  assert.equal(ownerMarkup(text,reader,3),"&lt;a&gt;İ I\u0307&amp;");
  assert.deepEqual(displayIndex([{body:"‘İ’ ı ‘I’",id:8}],"'i'"),[{id:8,count:2}]);
});
test("earlier loads stop on no progress and after four fills, and start near the top",()=>{
  const page={viewport:400,height:404,y:0};
  assert.equal(historyLoad(page,null,0),"fill");
  assert.equal(historyLoad(page,404,1),"manual");
  assert.equal(historyLoad(page,390,4),"manual");
  assert.equal(historyLoad({...page,height:1200,y:600},null,0),"near");
  assert.equal(historyLoad({...page,height:1200,y:601},null,0),"wait");
  assert.equal(historyLoad({...page,viewport:0},null,0),"wait");
});

test("inheritance and permission ceilings travel with the selected chat",()=>{
  const v=panel();
  Object.assign(v.bot,{permission:"read",revision:8});
  assert.equal(selection(v).expectedChat.effectivePermission,"read");
  const scope=composeScope(v);
  Object.assign(v.bot,{permission:"full-access",revision:9});
  assert.notEqual(composeScope(v),scope);
  v.chat.switch_permission="ask";
  v.bot.agent="claude";
  assert.equal(selection(v).expectedChat.effectivePermission,"ask");
  v.chat.permission_choice="read";
  assert.equal(selection(v).expectedChat.effectivePermission,"read");
});

test("acceptance subtracts only submitted text surrounding a contiguous Unicode insertion",()=>{
  for(const [before,after,left] of [["AB","XAB","X"],["AB","AXB","X"],["AB","ABX","X"],
    ["🐋A","🐈🐋A","🐈"],["A🐈B","A🐋🐈B","🐋"],["AB","AC",null],["AB","A",null]]) {
    const {v,field,write}=editor();
    write(before);
    v.drafts.addFiles("here",["p"]);
    v.drafts.update({reply:{id:1,name:"A",text:"reply"}});
    let done;
    v.request=(_,op,p,ok)=>{done=ok;};
    submitChatDraft(v,{}, {chat:v.cid},"here",v.drafts.state,before,false);
    write(after,0);
    if (after==="XAB") {
      v.drafts.removeFile("here","p");
      v.drafts.addFiles("here",["p"]);
    }
    if (after==="AXB") v.drafts.update({reply:{id:2,name:"A",text:"reply"}});
    if (after==="ABX") { v.drafts.open("other"); v.drafts.open("here"); }
    done();
    assert.equal(field.value(),left??after);
    if (left!==null) assert.deepEqual(field.selected_range(),cursor(left.length));
    assert.deepEqual(v.drafts.state.files,after==="XAB" || left===null ? ["p"] : []);
    assert.equal(v.drafts.state.reply?.id,after==="AXB"?2:undefined);
  }
  const added="🐈"+"x".repeat(33000);
  assert.deepEqual(insertionRange("🐋",added+"🐋"),{start:0,right:2});
});

test("a failed write followed by clearing does not remove an absent or foreign value",()=>{
  let removed=0, raw=null;
  const store={getItem:()=>raw,setItem:()=>{throw Error("full");},removeItem:()=>{removed++;}};
  const drafts=new ChatDrafts(store,()=>{},()=>{});
  drafts.open("k"); drafts.edit("text"); drafts.edit("");
  assert.equal(removed,0);
  drafts.edit("local");
  raw=JSON.stringify({body:"peer",files:[],members:[],revision:null});
  drafts.edit("");
  assert.equal(removed,0);
  assert.equal(drafts.read("k"),"peer");
});

test("different props have independent storage even with a shared change notification",()=>{
  let notice=0;
  const a=new ChatDrafts(memory(),()=>{},()=>notice++);
  const b=new ChatDrafts(memory(),()=>{},()=>notice++);
  a.open("k"); b.open("k");
  a.edit("local");
  a.addFiles("k",["/path"]);
  assert.equal(notice,2);
  assert.equal(b.refresh("k",""),false);
  assert.deepEqual(b.state.files,[]);
  assert.equal(b.state.body,"");
  b.edit("peer");
  assert.equal(a.read("k"),"local");
  const peer=new ChatDrafts(a.storage,()=>{},()=>notice++);
  const submitted=a.state;
  a.submittingDraft("k",submitted);
  a.open("other");
  peer.open("k"); peer.edit("local peer");
  a.open("k");
  a.accepted("k",submitted,false);
  assert.equal(a.state.body,"local peer");
  assert.deepEqual(a.state.files,["/path"]);
});

test("native and bound Enter share settings in home, edit and connectors, never another input",()=>{
  for (const view of ["home","edit","connectors"]) for (const setting of ["enter","shift-enter","mod-enter"]) {
    for (const source of ["native","action"]) for(const event of [{},{shift:true},{secondary:true}]) {
      const {v,field,write,sent}=editor();
      Object.assign(v,{mode:view,width:1000});
      write("a");
      const key=submitChord(event,false);
      const action=enterAction(key,setting);
      assert.ok(dispatchInput(v,key,event,{},setting,source));
      dispatchInput(v,key,event,{},setting,source==="native"?"action":"native");
      if (action==="newline") assert.equal(field.value(),"a\n");
      else {
        dispatchInput(v,key,{...event,is_held:true},{},setting,source);
        assert.equal(sent.length,1);
        assert.equal(sent[0][1],action==="alternate");
      }
    }
  }
  for(const flags of [{room:{}},{fleet:{settings:true}},{mode:"edit",width:500},{mode:"connectors",width:1000,connectors:{add:true}}]) {
    const {v,write,sent}=editor();
    write("x");
    Object.assign(v,flags);
    assert.equal(dispatchInput(v,"enter",{},{},"enter","native"),false);
    assert.equal(sent.length,0);
  }
});

test("opening the conversation submenu refetches and coalesces changes, discarding stale transports",async()=>{
  const {v,write}=editor(), jobs=[], waiting=[];
  const cx={spawn:fn=>jobs.push(fn(cx)),sleep:async()=>{},notify(){}};
  const sender=()=>({call:()=>new Promise((resolve)=>waiting.push(resolve))});
  v.rpc=sender();
  const enter=()=>{write("@B"); pick(v,cx,promptChoices(v),0,true);};
  const row={id:"first",bot:"b",kind:"chat"};
  enter(); await Promise.resolve();
  waiting.shift()({chats:[row]}); await jobs[0];
  assert.equal(promptChoices(v).options[0].chat.id,"first");
  enter(); await Promise.resolve();
  v.data.chats.push({...row,closed:true});
  for(let i=0;i<4;i++) readChats(v,cx,"b");
  waiting.shift()({chats:[row]}); await jobs[1];
  assert.equal(jobs.length,3);
  assert.equal(promptChoices(v).options.length,0);
  const old=waiting.shift();
  v.rpc=sender();
  readChats(v,cx,"b"); await Promise.resolve();
  waiting.shift()({chats:[{...row,id:"second"}]}); await jobs[3];
  old({chats:[row]}); await jobs[2];
  assert.equal(promptChoices(v).options[0].chat.id,"second");
});

test("changes at the same latest id invalidate the rail, recall and outstanding searches",()=>{
  const old=Array.from({length:41},(_,i)=>({id:i+1,role:"owner",body:i===39?"target":"row"+i}));
  const rows=old.map((r)=>({...r}));
  let canceled=0;
  const token=()=>({cancel(){canceled++;this.cancelled=true;}});
  const late=token(), reader={outline:displayIndex(old,""),query:"target",open:true,
    search:late,listing:token(),earlier:token(),preview:40,filtering:true};
  assert.equal(refreshReading(reader,old,rows,false,"target"),false);
  rows[39].body="edited";
  assert.equal(refreshReading(reader,old,rows,false,"target"),true);
  assert.equal(canceled,3);
  assert.ok(late.cancelled);
  assert.equal(reader.match.count,0);
  assert.equal(reader.preview,0);
  assert.equal(filterOutline(reader.outline,"target").length,0);
  const last=recall(reader.outline,null,"",cursor(0),-1);
  assert.equal(recall(reader.outline,last,last.text,cursor(last.text.length),-1).text,"edited");
  const short=rows.slice(-39);
  short[37]={...short[37],delivery:"failed",manual_stop:true};
  refreshReading(reader,rows,short,false);
  assert.equal(reader.outline.length,38);
  assert.equal(filterOutline(reader.outline,"edited").length,0);
});

test("empty tasks exit lists, container spaces survive and only actual closing fences exit",()=>{
  for(const task of ["- [x]","- [ ]","- [X]"]) assert.equal(markdownEdit(task,cursor(task.length),"enter",true).body,"");
  const text="- ~~~\n  x\n  ~~~";
  const unchanged=markdownEdit(text,cursor(text.indexOf("x")),"shift-tab");
  assert.equal(unchanged?.body??text,text);
  assert.equal(unchanged,undefined);
  const nested="- item\n  ~~~\n    x\n  ~~~";
  assert.equal(markdownEdit(nested,cursor(nested.indexOf("x")),"shift-tab").body,nested.replace("    x","  x"));
  for(const inline of ["~~~\n    ~~~","\x60\x60\x60abc\x60\x60\x60\n\x60\x60\x60"]) assert.equal(markdownEdit(inline,cursor(inline.length),"right"),undefined);
  const closer="~~~\n   ~~~";
  assert.equal(markdownEdit(closer,cursor(closer.length),"right").body,closer+"\n");
});

test("chat size follows the host window across split and recreated panes",()=>{
  const main=chatSizeKey({pane:"one"});
  assert.equal(chatSizeKey({pane:"two",tabs:[{}],chatPane:true}),main);
  const key=chatSizeKey({overlay:"a",tabs:[{}]});
  assert.notEqual(key,main);
  assert.equal(chatSizeKey({overlay:"a",tabs:[{}]}),key);
  assert.equal(chatSizeKey({pane:"two",sizeScope:"a"}),key);
  assert.notEqual(chatSizeKey({overlay:"b"}),key);
});

test("a malformed rewind response restores only the checked draft and never the returned foreign text",async()=>{
  for (const bad of [{chat:"foreign",draft:"foreign",draftFiles:["unknown"]},{chat:"h"},
    {chat:"h",draft:"foreign"},{chat:"h",draft:"original",draftFiles:["unknown"]}]) {
    const {v,field}=editor(), jobs=[];
    const m={id:2,role:"owner",delivery:"sent",body:"original"};
    v.data.messages=[m,{id:4,role:"agent",delivery:"saved",body:"answer"}];
    v.reload=()=>{};
    const cx={spawn:fn=>jobs.push(fn(cx)),notify(){},sleep:()=>new Promise(()=>{})};
    v.rpc={async call(method){return method==="chat.rewindCheck"?{epoch:"saved",draft:"original"}:bad;}};
    requestRewind(v,cx,m); await jobs[0];
    v.confirm.save(cx);
    v.confirm=null;
    await jobs[1];
    assert.match(v.error,/不明/);
    assert.equal(field.value(),"original");
    assert.deepEqual(v.drafts.state.files,[]);
  }
});

test("latest arrow ignores height changes while following but always exits a past page",()=>{
  assert.equal(showLatest(0,true,100),false);
  assert.equal(showLatest(0,false,48),false);
  assert.equal(showLatest(0,false,49),true);
  assert.equal(showLatest(1,true,0),true);
});

test("composition defers acceptance without discarding a reattached image",()=>{
  const {v,field,write}=editor();
  write("AB");
  v.drafts.addFiles("here",["photo"]);
  let done;
  v.request=(_,op,p,ok)=>{done=ok;};
  submitChatDraft(v,{}, {chat:v.cid},"here",v.drafts.state,"AB",false);
  v.drafts.removeFile("here","photo");
  v.drafts.addFiles("here",["photo"]);
  v.compose.composing=true;
  done();
  write("A漢B");
  v.compose.composing=false;
  releaseEdits(v);
  assert.equal(field.value(),"漢");
  assert.deepEqual(v.drafts.state.files,["photo"]);
});

test("an accepted old draft never subtracts the text of a refreshed peer",()=>{
  const map=memory(), a=new ChatDrafts(map), b=new ChatDrafts(map);
  a.open("one"); a.edit("AB");
  const sent=a.state, done=a.submittingDraft("one",sent);
  b.open("one"); b.edit("AXB");
  assert.ok(a.refresh("one","AB"));
  a.accepted("one",sent,false);
  done();
  assert.equal(a.state.body,"AXB");
  assert.equal(a.read("one"),"AXB");
});

test("a pending home switch removes goal controls without intercepting a normal slash prompt",()=>{
  const {v,write,key,sent,calls}=editor();
  Object.assign(v.compose,{host:v.host.key,environment:v.data.environmentId,root:v.data.root,chat:v.cid});
  v.bot.agent="codex";
  v.chat.agent="grok";
  v.data.composerGoal={chat:v.cid,agent:"grok",live:"session",builtin:true,goal:{objective:"確認",status:"paused"}};
  const before=visibleGoal(v);
  write("/go");
  const menu=promptChoices(v);
  assert.equal(menu.options[0].goal,"session");
  for(const prop of ["pending_agent","switch_permission"]) {
    v.chat[prop]=prop==="pending_agent"?"codex":"standard";
    assert.equal(goalCapability(v),null);
    const status=visibleGoal(v);
    assert.ok(!status.canChange && !status.resume && !status.clear);
    assert.ok(!promptChoices(v)?.options.some(item=>item.goal));
    changeGoal(v,{},before,"clear",selection(v),"stale");
    pick(v,{},menu,0);
    assert.ok(!v.drafts.state.goal);
    assert.equal(calls.length,0);
    v.drafts.update({goal:"session"});
    assert.match(goalError(v,"作業"),/変わり/);
    v.drafts.update({goal:undefined});
    delete v.chat[prop];
  }
  v.chat.pending_agent="codex";
  write("/goal clear"); key("enter");
  assert.deepEqual(sent,[["/goal clear",false]]);
  v.chat.kind="chat";
  assert.equal(goalCapability(v),"session");
});

test("offscreen acceptance advances only its own successful write after storage recovers",()=>{
  for (const outcome of ["remove","replace","failure","peer"]) {
    const {v,write,field}=editor(), store=memory();
    const put=store.setItem;
    let full=false,done;
    store.setItem=(k,value)=>{ if(full) throw Error("full"); put(k,value); };
    v.drafts=new ChatDrafts(store,()=>{},()=>{});
    v.drafts.open("here");
    write("AB");
    v.request=(_,op,p,ok)=>{done=ok;};
    submitChatDraft(v,{}, {chat:v.cid},"here",v.drafts.state,"AB",false);
    if (["replace","failure"].includes(outcome)) write("AXB");
    full=true;
    write(outcome==="remove"?"AXB":"AXYB");
    v.drafts.open("other");
    write("別の入力");
    full=outcome==="failure" || outcome==="remove";
    if (outcome==="peer") {
      const peer=new ChatDrafts(store);
      peer.open("here");
      peer.edit("別の窓");
    }
    done();
    assert.equal(field.value(),"別の入力");
    assert.equal(v.drafts.state.body,"別の入力");
    full=false;
    assert.equal(v.drafts.open("here"),outcome==="remove"?"X":"XY");
    write("XYZ");
    const fresh=new ChatDrafts(store);
    if (outcome==="peer") {
      assert.equal(fresh.open("here"),"別の窓");
      assert.ok(v.drafts.conflict);
      assert.equal(v.drafts.state.body,"XYZ");
    } else {
      assert.equal(fresh.open("here"),"XYZ");
      assert.ok(!v.drafts.conflict);
      assert.ok(!v.drafts.unsaved.has("here"));
    }
  }
});

async function nativeReader() {
  const {registerHooks}=await import("node:module");
  const file=new URL("../../mods/bots/transcript-reader.js",import.meta.url);
  const stubs=new Map([
    ["herdr","export const window=()=>null;"],
    ["gpui-base",`export const InputState={new(){
      const handlers=new Map();
      let value="";
      return { on:(name,fn)=>handlers.set(name,fn),focus(){},set_selected_range(){},
        value:()=>value,edit(text,cx){value=text;handlers.get("change")({},cx);} };
    }};`],
    ["gpui-kit","export const div=()=>{};"],
    ["./ui.js","export const row=0,col=0,card=0,small=0,button=0,field=0,theme=0,clip=0;"],
  ]);
  const hooks=registerHooks({resolve(name,context,next){
    if (context.parentURL===file.href && stubs.has(name))
      return {shortCircuit:true,url:"data:text/javascript,"+encodeURIComponent(stubs.get(name))};
    return next(name,context);
  }});
  try { return await import(file.href); }
  finally { hooks.deregister(); }
}

test("side panel edits invalidate live search, rail and recall before returning to the conversation",async()=>{
  const {receiveRows,watchReader}=await nativeReader();
  for(const mode of ["edit","connectors"]) {
    const {v,key,field,write}=editor(), jobs=[], replies=[];
    const cx={spawn:fn=>jobs.push(fn(cx)),notify(){},sleep:async()=>{}};
    Object.assign(v,{width:1000,page:0,groupTranscriptVisible:()=>true,railFocus:{is_focused:()=>false},
      chatFind:{value:()=>"old"},railQuery:{value:()=>"old"},scroll:{viewport_size:()=>({height:0}),content_size:()=>({height:0}),offset:()=>({y:0})},
      rpc:{call:()=>new Promise(resolve=>replies.push(resolve))}});
    const first={id:3,body:"old",role:"owner",delivery:"queued"};
    const last={...first,id:4,body:"end"};
    v.data.messages=[first,last];
    watchReader(v,cx);
    const r=v.reader;
    Object.assign(r,{open:true,query:"old",preview:3,filtering:true,listKey:null});
    watchReader(v,cx);
    await jobs[1]; await Promise.resolve();
    assert.equal(replies.length,1);
    const old=r.search;
    v.mode=mode;
    function update(messages) {
      const next={...v.data,messages};
      receiveRows(v,next,true);
      v.data=next;
      watchReader(v,cx);
    }
    update([{...first,body:"edited"},last]);
    assert.ok(old.cancelled);
    assert.equal(r.preview,0);
    assert.equal(r.match.count,0);
    assert.deepEqual(r.outline.map(row=>row.text),["edited","end"]);
    key("up"); key("up");
    assert.equal(field.value(),"edited");
    write("");
    update([last]);
    assert.deepEqual(r.outline.map(row=>row.text),["end"]);
    v.mode="home";
    watchReader(v,cx);
    await jobs[3]; await Promise.resolve();
    assert.equal(replies.length,2);
    replies[1]({entries:[]});
    replies[0]({entries:[{id:3,count:1}]});
    await Promise.all(jobs);
    assert.equal(r.match.count,0);
    assert.equal(r.preview,0);
    assert.deepEqual(r.outline.map(row=>row.text),["end"]);
    key("up"); key("up");
    assert.equal(field.value(),"end");
    write("");
    v.mode=mode;
    update([{...last,manual_stop:true,delivery:"failed"}]);
    assert.deepEqual(r.outline,[]);
    key("up");
    assert.equal(field.value(),"");
  }
});

test("fence openers remain list parents and outdented numbered siblings move with their children",()=>{
  const block="- ~~~\n  x\n  ~~~";
  const empty=block+"\n  - ";
  assert.equal(markdownEdit(empty,cursor(empty.length),"enter",true).body,block+"\n- ");
  const next=block+"\n- B";
  assert.equal(markdownEdit(next,cursor(next.length),"tab").body,block+"\n  - B");
  const {key,write,field}=editor();
  write(block,block.indexOf("x"));
  assert.equal(key("shift-tab"),false);
  assert.equal(field.value(),block);
  const text="- A\n  1. B\n  2. C\n     - D\n  3. E";
  assert.equal(markdownEdit(text,cursor(text.indexOf("B")),"shift-tab").body,
    "- A\n1. B\n   1. C\n      - D\n   2. E");
  const last="~~~\n  a\n  b\n~~~";
  const selection=markdownEdit(last,{start:4,end:9},"shift-tab");
  assert.deepEqual(selection,{body:"~~~\na\nb\n~~~",start:4,end:6});
  const wide="9. A\n   1. B\n   2. C\n      - D\n10. E";
  assert.equal(markdownEdit(wide,cursor(wide.indexOf("1. B")),"shift-tab").start,"9. A\n10".length);
  assert.equal(markdownEdit(wide,cursor(wide.indexOf("B")),"shift-tab").body,
    "9. A\n10. B\n    1. C\n       - D\n11. E");
});

async function delayedSearch() {
  const {initReader,watchReader,receiveRows,readerKey}=await nativeReader();
  const v=panel(), jobs=[], waits=[], calls=[], loads=[];
  const cx={notify(){},focus_handle:()=>({is_focused:()=>false}),spawn(fn){ jobs.push(fn(cx)); },
    sleep(ms) {
      if(ms===100 || ms===300) return new Promise(resolve=>waits.push({ms,resolve}));
      return Promise.resolve();
    }};
  Object.assign(v,{page:0,width:1000,postFocus:new Map(),groupTranscriptVisible:()=>true,
    scroll:{viewport_size:()=>({height:0}),content_size:()=>({height:0}),offset:()=>({y:0})},
    reload:()=>loads.push(v.revealQuestion),
    rpc:{async call(method,p) {
      assert.equal(method,"chat.index");
      calls.push([p.chat,p.query]);
      return {entries:v.matches || []};
    }}});
  v.data.messages=[{id:4,role:"owner",body:"visible"}];
  initReader(v,cx);
  const show=(mode=v.mode)=>{v.mode=mode; watchReader(v,cx,()=>false);};
  const press=keystroke=>readerKey(v,{keystroke},cx);
  const edit=q=>v.chatFind.edit(q,cx);
  const update=()=>{
    const data={...v.data,messages:[{...v.data.messages[0],body:"still visible"}]};
    receiveRows(v,data,true);
    v.data=data;
    show();
  };
  const release=async ms=>{
    assert.deepEqual(waits.map(item=>item.ms),[ms]);
    waits.shift().resolve();
    // A timer may have scheduled a second job that actually starts the RPC.
    while(jobs.length) await jobs.shift();
  };
  show("home");
  assert.ok(press("ctrl-f"));
  edit("earlier");
  return {v,show,edit,update,press,release,waits,calls,loads};
}

test("paused find restarts once after the 100ms or 300ms wait expires behind a side panel",async()=>{
  for(const delay of [100,300]) for (const hits of [0,2]) for (const watchHidden of [true,false]) {
    const {v,show,update,release,waits,calls,loads}=await delayedSearch();
    const r=v.reader;
    if (delay===300) {
      await release(100);
      assert.equal(r.match.count,0);
      assert.equal(calls.length,1);
      calls.length=0;
      update();
    }
    assert.equal(r.pending,true);
    v.matches=hits?[{id:2,count:hits}]:[];
    v.mode=watchHidden?"connectors":"edit";
    if(watchHidden) show();
    await release(delay);
    show(); show();
    assert.deepEqual(calls,[]);
    assert.equal(r.pending,false);
    show("home"); show();
    assert.equal(r.pending,true);
    await release(delay);
    show();
    assert.deepEqual(calls,[["h","earlier"]]);
    assert.deepEqual(waits,[]);
    assert.equal(r.pending,false);
    assert.equal(r.incomplete,false);
    assert.equal(r.match.count,hits);
    assert.deepEqual(loads,hits?[{chat:"h",id:2,page:3}]:[]);
  }
});

test("a paused search cannot follow the pane, survive Escape, or replace a newer term",async()=>{
  for (const action of ["host","environment","root","chat","escape","replace","clear"]) {
    const {v,show,press,edit,release,waits,calls}=await delayedSearch();
    const previous=v.reader;
    show("connectors");
    await release(100);
    if(action==="host") v.host.key="other";
    if(action==="environment") v.data.environmentId="elsewhere";
    if(action==="root") v.data.root="/elsewhere";
    if(action==="chat") v.cid=v.chat.id="elsewhere";
    if(action==="escape") {
      v.mode="home";
      assert.ok(press("escape"));
    }
    if(action==="replace" || action==="clear") edit(action==="replace"?"new term":"  ");
    show("home"); show();
    if(action==="replace") {
      await release(100);
      assert.deepEqual(calls,[["h","new term"]]);
    } else {
      assert.deepEqual(waits,[]);
      assert.deepEqual(calls,[]);
    }
    assert.equal(previous.pending,false);
  }
});

test("same-name bot picks retain the selected server, never the menu position",()=>{
  const {v,write,field}=editor(), other=panel();
  const token="[Bot: A](bot:self@remote)";
  v.data.personalMentions={version:1,chat:"h",choices:[{id:"self"},{id:"b"}]};
  v.data.bots.reverse();
  v.data.offerBindings={remote:"pair1"};
  other.data.environmentId="remote";
  other.data.personalMentions={version:1,choices:[{id:"self",token}]};
  other.host={key:"west",name:"West",environmentId:"remote"};
  other.offline=true;
  v.fleet={panels:[v,other]};
  write("@");
  const menu=promptChoices(v);
  const item=menu.options[2];
  assert.equal(menu.options[0].bot.id,"self");
  assert.notEqual(menu.options[0].key,item.key);
  assert.equal(item.host,"West");
  assert.ok(item.dimmed && !item.unavailable);
  const bot=other.data.bots.shift();
  pick(v,{},menu,2);
  assert.equal(field.value(),"@");
  other.data.bots.push(bot);
  bot.paused=true;
  pick(v,{},menu,2);
  assert.equal(field.value(),"@");
  bot.paused=false;
  v.data.offerBindings.remote="pair2";
  pick(v,{},menu,2);
  assert.equal(field.value(),"@");
  const fresh=promptChoices(v);
  pick(v,{},fresh,fresh.options.findIndex(row=>row.key===item.key));
  assert.equal(field.value(),token+" ");
  assert.ok(!v.compose.drill);
  assert.deepEqual(references(field.value(),v),[{host:"remote",server:"remote",bot:"self",binding:"pair2",picked:true}]);
  assert.throws(()=>references("[Bot: A](bot:self@client:remote)",v));
  v.data.offerBindings.remote="new";
  assert.throws(()=>references(token,v),/登録/);
  v.compose.remoteMentions.clear();
  assert.equal(references(token,v)[0].picked,false);
  v.data.offerBindings={};
  assert.throws(()=>references(token,v));
});

test("workspace rewind defaults on only with a confirmed checkpoint and can be turned off",async()=>{
  for(const option of [true,false,null]) {
    const v=panel(),jobs=[],m={id:2,role:"owner",delivery:"sent",body:"test"};
    v.data.messages=[m]; v.reload=()=>{};
    const cx={spawn:fn=>jobs.push(fn(cx)),notify(){},sleep:()=>new Promise(()=>{})};
    let received;
    v.rpc={async call(method,p){
      if(method==="chat.rewindCheck")return {epoch:"e",restoreFiles:option!==null,fileCheckpoint:option===null?null:"files"};
      received=p;
      throw Object.assign(Error("refused"),{requestSent:false});
    }};
    requestRewind(v,cx,m);
    await jobs[0];
    assert.equal(v.confirm.cancelFirst,true);
    assert.equal(v.confirm.restoreFiles,option===null?undefined:true);
    if(option===false)v.confirm.restoreFiles=false;
    v.confirm.save(cx);
    await jobs[1];
    assert.equal(received.expectedEpoch,"e");
    assert.equal(received.restoreFiles,option?true:undefined);
    assert.equal(received.fileCheckpoint,option?"files":undefined);
  }
});

test("a lost rewind reply consults only the matching receipt and never replays the restore",async()=>{
  for(const match of [true,false]){
    const {v,field}=editor(),jobs=[],calls=[];
    const m={id:2,role:"owner",delivery:"sent",body:"original"};
    v.data.messages=[m]; v.data.rewindFiles=1; v.reload=()=>{};
    const cx={spawn:fn=>jobs.push(fn(cx)),notify(){},sleep:ms=>ms===120000?Promise.resolve():new Promise(()=>{})};
    v.rpc={async call(method,p){
      calls.push(method);
      if(method==="chat.rewindCheck")return {epoch:"prior",draft:m.body,restoreFiles:true,fileCheckpoint:"sha"};
      assert.equal(p.fileCheckpoint,"sha");
      if(method==="chat.rewind")throw Object.assign(Error("dropped"),{code:"runtime_timeout"});
      return {chat:p.chat,committed:true,expectedEpoch:match?"prior":"foreign",epoch:"after",filesRestored:true,
        draft:"foreign",draftFiles:["foreign"],keptFilesOfUnknownAge:true};
    }};
    requestRewind(v,cx,m); await jobs[0];
    v.confirm.save(cx); v.confirm=null;
    v.groupTranscriptVisible=()=>false;
    await jobs[1];
    assert.deepEqual(calls,["chat.rewindCheck","chat.rewind","chat.rewindResult"]);
    assert.match(v.error,match?/変更時期/:/不明/);
    assert.equal(field.value(),"original");
    assert.deepEqual(v.drafts.state.files,[]);
  }
});

test("a client pick keeps the original Home and both registrations",()=>{
  const {v,write,field}=editor(), desktop=panel();
  v.host={key:"west",machine:"hc-west",environmentId:"wsl"};
  desktop.host={key:"primary",name:"Main",primary:true};
  desktop.data.environmentId="main";
  v.data.personalMentions={version:1,clientProtocol:1,chat:"h",choices:[{id:"self"}]};
  const choice={id:"self",token:"[Bot: A](bot:self@main)",clientToken:"[Bot: A](bot:self@client:main)",clientChat:"home-1"};
  desktop.data.personalMentions={version:1,clientProtocol:1,choices:[choice]};
  v.data.offerBindings={main:"out"};
  desktop.data.offerBindings={wsl:"back"};
  v.fleet={panels:[v,desktop]};
  write("@A");
  const open=()=>{
    const menu=promptChoices(v);
    const index=menu.options.findIndex(item=>item.remote && item.bot.id==="self");
    assert.ok(index>=0);
    return {menu,index,item:menu.options[index]};
  };
  for(const [row,key] of [[v.data.offerBindings,"main"],[desktop.data.offerBindings,"wsl"],
      [choice,"clientChat"],[desktop.data.personalMentions,"clientProtocol"],
      [v.data.personalMentions,"clientProtocol"],[v.host,"environmentId"]]) {
    const before=row[key];
    delete row[key];
    const {menu,index,item}=open();
    assert.ok(item.unavailable);
    pick(v,{},menu,index);
    assert.equal(field.value(),"@A");
    assert.throws(()=>references(choice.token,v));
    row[key]=before;
  }
  const stale=open();
  desktop.data.offerBindings.wsl="changed";
  pick(v,{},stale.menu,stale.index);
  assert.equal(field.value(),"@A");
  const {menu,index,item}=open();
  assert.equal(item.host,"Main");
  pick(v,{},menu,index);
  assert.equal(field.value(),choice.clientToken+" ");
  const selected=()=>references(field.value(),v);
  assert.deepEqual(selected(),[{host:"main",server:"main",client:"main",clientChat:"home-1",
    bot:"self",binding:"out",returnBinding:"changed",picked:true}]);
  assert.throws(()=>references(choice.token,v));
  for(const [row,key] of [[v.data.offerBindings,"main"],[desktop.data.offerBindings,"wsl"],
      [choice,"clientChat"],[v,"cid"]]) {
    const before=row[key];
    row[key]="other";
    assert.throws(selected);
    row[key]=before;
  }
  v.compose.remoteMentions.clear();
  assert.equal(selected()[0].picked,false);
});

test("chat skill picks follow the host, text, draft and recall",async()=>{
  const v=panel(), jobs=[], cx={spawn:fn=>jobs.push(fn(cx)),sleep:async()=>{},notify(){}};
  Object.assign(v.inputs.message,{focus(){},set_value:t=>v.drafts.edit(t),set_selected_range(){}});
  v.data.chatSkills=1;
  const first={name:"check",path:"/a/SKILL.md"}, second={name:"check",path:"/b/SKILL.md"};
  v.rpc={async call(method,p) {
    assert.equal(method,"chat.skills");
    assert.equal(p.expectedEnvironment,"wsl");
    return {agent:p.skillsAgent,chat:p.chat,bot:p.botId,prefix:p.skillsAgent==="codex"?"$":"/",entries:[first,second]};
  }};
  v.drafts.edit("/ch");
  readSkills(v,cx);
  await Promise.all(jobs);
  assert.equal(promptChoices(v).options[0].name,"$check");
  v.drafts.edit("$ch");
  readSkills(v,cx);
  await Promise.all(jobs);
  const menu=promptChoices(v);
  assert.deepEqual(menu.options.map(row=>row.detail),[first.path,second.path]);
  v.host.key="other";
  pick(v,cx,menu,0);
  assert.equal(v.drafts.state.skills,undefined);
  v.host.key="a";
  pick(v,cx,menu,1);
  assert.equal(v.drafts.open("here"),"$check ");
  assert.deepEqual(v.drafts.state.skills,[second]);
  v.drafts.edit("$check-more");
  v.drafts.edit("$check");
  assert.equal(v.drafts.state.skills,undefined);
  v.drafts.edit("");
  v.data.messages=[{id:1,role:"owner",body:"$check",skills:[second]}];
  keyAction(v,"up",{},cx,"enter");
  assert.deepEqual(v.drafts.state.skills,[second]);
  v.chat.agent="claude";
  v.drafts.edit("/ch");
  readSkills(v,cx);
  await Promise.all(jobs);
  assert.equal(promptChoices(v).options[0].name,"/check");
  keyAction(v,"tab",{},cx,"enter");
  assert.equal(v.drafts.state.body,"/check ");
  assert.deepEqual(v.drafts.state.skills,[first]);
});
