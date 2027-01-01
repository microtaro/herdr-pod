import { test } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { ChatDrafts,commentKey } from "../../mods/bots/chat-draft.js";
import { advance,allowFiles,discard,postKey,refreshPosts,pickedSkills,fileScope } from "../../mods/bots/item-outbox.js";
const hooks=registerHooks({resolve(name,ctx,next){
  const code={
    herdr:"export const exec=(...args)=>globalThis.localClipboard(...args),pickFiles=()=>[];",
    "./host.js":"export const hostPath=x=>x,executionHosts=()=>[{cli:'native.exe'}];",
    "./ui.js":"export const row=()=>{},small=()=>{},button=()=>{},clip=x=>x;",
    "./profile.js":'export const profileOrigin=v=>({expectedRoot:v.data.root,expectedEnvironment:v.data.environmentId});'
  }[name];
  return code ? {shortCircuit:true,url:"data:text/javascript,"+encodeURIComponent(code)} : next(name,ctx);
}});
const {submitComment,submitAnswers,addCommentFiles,quickTarget,pickQuickReply}=await import("../../mods/bots/item-comment.js");
const {pasteIntoItem}=await import("../../mods/bots/clipboard.js");
hooks.deregister();

function fixture(memory=new Map()){
  const x={id:3,uid:"uid3",chat:"ch",bot:"b",revision:7};
  const jobs=[],calls=[];
  const cx={spawn:fn=>jobs.push(fn(cx)),notify(){},sleep:()=>new Promise(()=>{})};
  const comments=new ChatDrafts({getItem:key=>memory.get(key)??null,setItem:(k,v)=>memory.set(k,v),removeItem:k=>memory.delete(k)});
  let value="";
  const note={value:()=>value,set_value:next=>value=next,selected_range:()=>({start:0,end:0}),set_selected_range(){}};
  const v={active:true,ready:true,bot:{id:"b"},item:x.id,comments,itemPosts:new Map(),inputs:{note},
    host:{key:"remote",machine:"ubuntu",environmentId:"target"},data:{root:"/pod",environmentId:"target",
    itemCapabilities:["item-uploads","comment-id","skills","skip"],offerRuntime:{kind:"listener",id:"one"},chatUploads:1,
    items:[x],events:[],questions:[{id:2,event_id:4,item:3}]},
    fleet:{panels:[{host:{primary:true},data:{offerBindings:{target:"pair"}}}]},
    itemDetailScroll:{scroll_to_item(){}},rpc:{async call(method,p){
      calls.push({method,p});
      if(method==="chat.sendAttachment")return {path:"/pod/agent-session-attachments/"+p.attempt+"/memo.txt",attempt:p.attempt};
      return {eventId:"e"+calls.length};
    }},reload(){}};
  comments.open(commentKey(v.host,v.data,x));
  const send=(text,files=[])=>{note.set_value(text);addCommentFiles(v,x,comments.key,files);submitComment(v,cx,x);};
  const head=()=>v.itemPosts.get(postKey(v,x));
  return {v,x,send,head,jobs,calls,cx,note};
}
test("checked upload rewrites only destination paths and serializes comments until matching event",async()=>{
  const {v,x,send,head,jobs,calls,cx,note}=fixture();
  const path="C:\\memo.txt";
  send("見て "+path,[path]);
  send("next");
  assert.equal(head().next.length,1);
  assert.equal(note.value(),"");
  await jobs[0];
  assert.deepEqual(calls.map(c=>c.method),["chat.sendAttachment","bots.items.owner.comment"]);
  assert.equal(calls[0].p.itemUid,x.uid);
  const request=calls[1].p;
  assert.equal(request.itemUploads,true);
  assert.equal(request.text,"見て "+request.files[0]);
  assert.ok(!JSON.stringify(request).includes("C:"));
  v.data.events=[{item:2,id:2}];refreshPosts(v,cx,x);assert.equal(jobs.length,1);
  v.data.events=[{item:3,id:2}];refreshPosts(v,cx,x);
  await jobs[1];assert.equal(calls[2].p.text,"next");
  v.data.events.push({item:3,id:3});refreshPosts(v,cx,x);
  assert.equal(head(),undefined);
});
test("timeout cancels the uncommitted upload, retry keeps request and timestamp",async()=>{
  const {v,x,cx,head,send,calls,jobs}=fixture(),real=v.rpc.call;
  cx.sleep=ms=>{assert.equal(ms,30000);return Promise.resolve();};
  v.rpc.call=(method,p)=>method==="chat.sendAttachment"?new Promise(()=>{}):real(method,p);
  send("look",["C:\\file"]);
  const post=head(),id=post.params.requestId,at=post.at;
  await jobs[0];
  assert.match(head().error,/30秒/);assert.deepEqual(calls.map(c=>c.method),["chat.cancelAttachment"]);
  cx.sleep=()=>new Promise(()=>{});v.rpc.call=real;
  advance(v,cx,x,post,true);await jobs[1];
  assert.equal(head().at,at);assert.equal(calls[2].p.requestId,id);
});
test("discard cancels a transfer before starting the next entry",async()=>{
  const {v,x,cx,head,send,calls,jobs}=fixture();
  send("first",["C:\\memo.txt"]);send("second");
  discard(v,cx,x,head());
  await Promise.all(jobs);
  assert.deepEqual(calls.map(c=>c.method),["chat.sendAttachment","chat.cancelAttachment","bots.items.owner.comment"]);
  assert.equal(calls[2].p.text,"second");
});
test("restored local paths cannot be read automatically or after a change of pair",async()=>{
  const memory=new Map(),a=fixture(memory);
  a.send("one",["C:\\file"]);
  const b=fixture(memory);refreshPosts(b.v,b.cx,b.x);
  assert.equal(b.head().blocked,true);
  advance(b.v,b.cx,b.x,b.head(),true);assert.equal(b.jobs.length,0);
  await a.jobs[0];
  const c=fixture();
  c.note.set_value("draft");c.v.comments.addFiles(c.v.comments.key,["C:\\file"]);
  allowFiles(c.v,c.x,["C:\\file"]);c.v.fleet.panels[0].data.offerBindings.target="changed";
  submitComment(c.v,c.cx,c.x);
  assert.equal(c.jobs.length,0);assert.equal(c.note.value(),"draft");
});
test("changed question returns answer to the composer without erasing new text",async()=>{
  const {v,x,cx,head,jobs,note}=fixture();
  v.rpc.call=async()=>{throw Error("item_changed")};
  note.set_value("new");v.comments.edit("new");
  submitAnswers(v,cx,x,{2:"old"},[],false);await jobs[0];
  assert.equal(head(),undefined);assert.equal(note.value(),"old\nnew");assert.match(v.error,/質問/);
});
test("skill references require a pick, current spelling and a valid host path",async()=>{
  const {v,x,cx,head,send,jobs,note,calls}=fixture();
  const entry={name:"check",path:"/pod/skills/check/SKILL.md"};
  v.data.itemSkills={item:x.id,bot:x.bot,entries:[entry],prefix:"/"};
  v.commentSkills=new Map([[postKey(v,x),[{...entry,prefix:"/"},{...entry,prefix:"/"}]]]);
  assert.deepEqual(pickedSkills(v,x,"dir/check /check-x"),[]);
  assert.deepEqual(pickedSkills(v,x,"/check /check"),[entry]);
  v.data.itemSkills.entries=[];send("/check");
  assert.equal(head(),undefined);assert.equal(note.value(),"/check");
  v.data.itemSkills.entries=[entry];send("/check");await jobs[0];
  assert.deepEqual(calls[0].p.skills,[entry]);
});
test("paste from native clipboard cannot follow a changed work assignment",async()=>{
  const {v,x,cx,jobs}=fixture();
  globalThis.localClipboard=async cli=>{assert.equal(cli,"native.exe");return {code:0,stdout:JSON.stringify({paths:["C:\\image.png"]})};};
  pasteIntoItem(v,cx,x,fileScope,addCommentFiles);
  v.data.items=[{...x,bot:"someone-else"}];
  await jobs[0];assert.deepEqual(v.comments.state.files,[]);
  v.data.items=[x];pasteIntoItem(v,cx,x,fileScope,addCommentFiles);
  await jobs[1];assert.deepEqual(v.comments.state.files,["C:\\image.png"]);
});
test("only explicitly included files go to the checked answer with its picked skill",async()=>{
  const {v,x,jobs,cx,calls}=fixture();
  const file="C:\\file.txt";
  addCommentFiles(v,x,v.comments.key,[file]);
  const skill={name:"look",path:"/pod/skills/look/SKILL.md"};
  v.data.itemSkills={item:x.id,bot:x.bot,prefix:"$",entries:[skill]};
  v.answerSkills=new Map([[postKey(v,x),[{...skill,prefix:"$"}]]]);
  v.attachAnswer=postKey(v,x);
  submitAnswers(v,cx,x,{2:"$look "+file},[],false);await jobs[0];
  assert.equal(calls[1].method,"item.answer");
  const p=calls[1].p;
  assert.equal(p.questionId,4);assert.equal(p.answers[2],"$look "+p.files[0]);
  assert.deepEqual(p.skills,[skill]);
  assert.ok(!JSON.stringify(p).includes("C:"));
  assert.deepEqual(v.comments.state.files,[]);
});
test("a queued answer takes the acknowledged revision only for the same question rows",async()=>{
  for(const changed of [false,true]){
    const {v,x,send,jobs,cx,calls}=fixture();
    send("first");submitAnswers(v,cx,x,{2:"answer"},[],false);
    await jobs[0];v.data.events=[{id:1,item:3}];x.revision=8;
    if(changed)v.data.questions[0].event_id=6;
    refreshPosts(v,cx,x);await jobs[1];
    assert.equal(calls[1].p.revision,changed?7:8);
    assert.equal(calls[1].p.questionId,4);
  }
});
test("a work item receives only its own converted JPEG and drops a late photo before attaching",async()=>{
  for (const late of [false,true]) {
    const {v,x,cx,jobs}=fixture();
    const actions=[];
    globalThis.localClipboard=async (cli,args,options)=>{
      assert.equal(cli,"native.exe");
      assert.equal(options.on,null);
      actions.push(args[1]);
      if(args[1]==="convert"){
        assert.equal(args[2],"C:\\photo.heic");
        if(late)v.data.items=[{...x,chat:"other"}];
        return {code:0,stdout:JSON.stringify({path:"C:\\tmp\\photo.jpg",temporary:"photo.jpg"})};
      }
      return {code:0,stdout:JSON.stringify({paths:["C:\\photo.heic"]})};
    };
    pasteIntoItem(v,cx,x,fileScope,addCommentFiles);
    await jobs[0];
    assert.deepEqual(v.comments.state.files,late?[]:["C:\\tmp\\photo.jpg"]);
    assert.deepEqual(actions,late?[undefined,"convert","discard"]:[undefined,"convert"]);
  }
});
test("a too-long comment does not suppress its clipboard photo",async()=>{
  const {v,x,cx,jobs}=fixture();
  globalThis.localClipboard=async()=>({code:0,stdout:JSON.stringify({text:"x".repeat(8001),paths:["C:\\temp\\one.png"],temporary:"one.png"})});
  pasteIntoItem(v,cx,x,fileScope,addCommentFiles);
  await jobs[0];
  assert.deepEqual(v.comments.state.files,["C:\\temp\\one.png"]);
  assert.equal(v.inputs.note.value(),"[Image #1]");
  assert.match(v.error,/8000/);
});

test("long note paste stays local until submitted, image numbers follow the remaining files",async()=>{
  const {changeNote,removeReference,submittedText}=await import("../../mods/bots/item-references.js");
  const {v,x,cx,jobs,note,calls}=fixture(),owner=v.fleet.panels[0];
  owner.data.root="C:\\Pod"; owner.data.environmentId="local";
  owner.rpc={async call(method,p){
    assert.equal(method,"chat.prepareAttachment");
    assert.equal(p.expectedEnvironment,"local");assert.equal(p.total,9000);
    return {path:"C:\\Pod\\input-paste.txt"};
  }};
  note.set_value("あ".repeat(3000));
  changeNote(v,cx);await jobs[0];
  assert.equal(calls.length,0);
  assert.equal(submittedText(v.comments.state),'@"C:\\Pod\\input-paste.txt"');
  addCommentFiles(v,x,v.comments.key,["C:\\1.png","C:\\2.png"]);
  assert.ok(note.value().includes("[Image #2]"));
  removeReference(v,"C:\\1.png");
  assert.equal(submittedText(v.comments.state),'[Image #1] @"C:\\Pod\\input-paste.txt"');
  submitComment(v,cx,x);await jobs[1];
  assert.ok(calls.at(-1).p.text.includes("[Image #1]"));
  assert.ok(!calls.at(-1).p.text.includes("C:"));
});
test("after restart a manual retry uses the completed remote file without reading the desktop",async()=>{
  const memory=new Map(),a=fixture(memory);
  a.send("one",["C:\\file"]);
  await a.jobs[0];
  const b=fixture(memory);
  b.v.data.offerRuntime={kind:"listener",id:"after"};
  refreshPosts(b.v,b.cx,b.x);
  assert.equal(b.jobs.length,0);
  assert.equal(b.head().blocked,false);
  advance(b.v,b.cx,b.x,b.head(),true);
  await b.jobs[0];
  assert.equal(b.calls.length,1);
  assert.equal(b.calls[0].method,"bots.items.owner.comment");
  assert.deepEqual(b.calls[0].p,a.calls[1].p);
});

test("the bottom composer answers its question, while dismissing the reply keeps the comment plain",async()=>{
  for(const hidden of [false,true]) {
    const {v,x,jobs,cx,note,calls}=fixture();
    v.data.questions[0].prompt="進めますか";
    if(hidden)v.comments.update({responding:{hidden:true}});
    note.set_value("進めます");
    submitComment(v,cx,x);
    await jobs[0];
    assert.equal(calls[0].p.questionId,hidden?undefined:4);
    assert.equal(calls[0].p.plain,hidden?true:undefined);
    assert.equal(calls[0].p.text,"進めます");
  }
});

test("hold each bottom-composer answer until the final line and keep the first line's attachment",async()=>{
  const {v,x,jobs,cx,note,calls}=fixture();
  v.data.questions[0].prompt="分類";
  v.data.questions.push({id:3,event_id:4,item:3,prompt:"期限"});
  const field=()=>{let value="";return {value:()=>value,set_value:text=>value=text}};
  v.answers={2:field(),3:field()};
  const file="C:\\memo.txt";
  note.set_value("原案");
  addCommentFiles(v,x,v.comments.key,[file]);
  submitComment(v,cx,x);
  assert.equal(v.answers[2].value(),"原案");
  assert.equal(jobs.length,0);
  assert.equal(note.value(),"");
  note.set_value("明日");
  submitComment(v,cx,x);
  await jobs[0];
  assert.equal(calls[0].method,"chat.sendAttachment");
  assert.equal(calls[1].method,"item.answer");
  assert.deepEqual(calls[1].p.answers,{2:"原案",3:"明日"});
  assert.equal(calls[1].p.files.length,1);
});
test("a held answer reopens only on its own ask and saved paths do not authorize file reads",async()=>{
  const {restoreHeld}=await import("../../mods/bots/item-reply.js");
  const storage=new Map();
  const reopen=(event=4)=>{
    const f=fixture(storage);
    f.v.data.questions=[{id:2,prompt:"分類",event_id:event,item:3},{id:3,prompt:"期限",event_id:event,item:3}];
    const field=()=>{let value="";return {value:()=>value,set_value:text=>value=text}};
    f.v.answers={2:field(),3:field()};
    restoreHeld(f.v,f.x);
    return f;
  };
  const initial=reopen();
  initial.send("先行",["C:\\memo.txt"]);
  const other=reopen(9);
  assert.equal(other.v.answers[2].value(),"");
  const next=reopen();
  assert.equal(next.v.answers[2].value(),"先行");
  next.send("明日");
  assert.equal(next.jobs.length,0);
  assert.match(next.v.error,/選び直し/);
  assert.equal(next.note.value(),"明日");
});
test("quick picks wait for the last open question and never absorb unrelated input",async()=>{
  const {v,x,cx,note,calls,jobs}=fixture();
  const field=()=>{let value="";return {value:()=>value,set_value:text=>value=text}};
  v.answers={2:field(),3:field()};
  const qs=v.data.questions=[{id:2,prompt:"種類",options:["案"],event_id:4,item:3},
    {id:3,prompt:"日程",options:["明日"],event_id:4,item:3}];
  assert.equal(quickTarget(v,x).last,false);
  pickQuickReply(v,cx,x,qs[0],0,false);
  assert.equal(jobs.length,0);
  note.set_value("別の下書き");
  assert.equal(quickTarget(v,x),null);
  note.set_value("");
  assert.equal(quickTarget(v,x).last,true);
  pickQuickReply(v,cx,x,qs[1],0,false);
  assert.equal(jobs.length,0);
  pickQuickReply(v,cx,x,qs[1],0,true);
  await jobs[0];
  assert.deepEqual(calls[0].p.answers,{2:"案",3:"明日"});
});
