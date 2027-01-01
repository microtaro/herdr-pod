import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";
import { ChatDrafts } from "../../mods/bots/chat-draft.js";

const hooks=registerHooks({
  resolve(key,ctx,next) {
    const stubs={
      "herdr":'export const exec=(...params)=>globalThis.captureLocal(...params);',
      "./host.js":'export const executionHosts=()=>[{cli:"primary.exe",prefix:["owner"]}], hostPath=(p)=>p;',
    };
    return stubs[key] ? {shortCircuit:true,url:"data:text/javascript,"+encodeURIComponent(stubs[key])} : next(key,ctx);
  }
});
const {pasteClipboard,convertChatFiles,pasteField}=await import("../../mods/bots/clipboard.js");
hooks.deregister();

function example(payload) {
  const runs=[], jobs=[], accepted=[];
  const cx={spawn:fn=>jobs.push(()=>fn(cx)),notify(){}};
  const drafts=new ChatDrafts({getItem:()=>null,setItem(){},removeItem(){}});
  drafts.open("draft");
  let text="a原b", range={start:1,end:2};
  const message={value:()=>text, selected_range:()=>range, set_value:v=>text=v,
    set_selected_range:v=>range=v};
  drafts.edit(text);
  const v={active:true, ready:true,host:{key:"other",cli:"remote",machine:"elsewhere",environmentId:"test"},
    cid:"chat",chat:{id:"chat",bot:"b",kind:"chat"},bot:{id:"b"},drafts,
    data:{root:"other-root",environmentId:"test"},inputs:{message},compose:{},
    canUseComposer:()=>true, rpc:{call(){throw Error("no RPC");}}};
  globalThis.captureLocal=async (...request)=>{
    runs.push(request);
    return {code:0,stdout:JSON.stringify(payload)};
  };
  const paste=(accept=(view,c,key,paths,options)=>{
    assert.equal(options.focus,false);
    accepted.push(paths);
    drafts.addFiles(key,paths);
  })=>pasteClipboard(v,cx,accept);
  return {v,cx,message,accepted,runs,jobs,paste};
}
const temp={paths:["C:\\temp\\paste.png"],temporary:"abcd.png"};
test("Explorer paths remain ordered and only the local executable may read",async()=>{
  const files={paths:["C:\\a.png","C:\\資料.txt"]};
  const {runs,jobs,accepted,paste,v}=example(files);
  paste();
  paste();
  assert.equal(jobs.length,1);
  await jobs.shift()();
  assert.deepEqual(runs,[["primary.exe",["owner","clipboard-paste"],{on:null,timeout:65000}]]);
  assert.deepEqual(accepted,[files.paths]);
  assert.equal(v.drafts.state.body,"a原b");
  assert.equal(v.clipboardRead,null);
});
test("mixed text uses the original selection and only generated files are disposable",async()=>{
  const {v,cx,runs,jobs,message,paste}=example({...temp,text:"画像"});
  paste();
  await jobs.shift()();
  assert.equal(message.value(),"a画像b");
  assert.deepEqual(message.selected_range(),{start:3,end:3});
  assert.deepEqual(v.drafts.state.files,temp.paths);
  v.releaseClipboard(v,cx,"C:\\image.png");
  assert.equal(jobs.length,0);
  v.releaseClipboard(v,cx,temp.paths[0]);
  await jobs.shift()();
  assert.deepEqual(runs.at(-1)[1],["owner","clipboard-paste","discard","abcd.png"]);
});
test("a changed session, room revision, editor or destination never inherits a late image",async()=>{
  for(const change of [v=>v.chat.session="other",v=>v.room.revision++,v=>v.inputs.message={},
    v=>v.host.key="new",v=>v.data.environmentId="new",v=>v.closed=true,v=>v.drafts.open("new"),
    v=>v.data.offerRuntime={id:"changed"},v=>v.fleet={panels:[{host:{primary:true},data:{offerBindings:{test:"new"}}}]}]){
    const {v,jobs,runs,accepted,paste}=example(temp);
    v.room={revision:1};
    v.compose=null;
    paste();
    change(v);
    await jobs.shift()();
    assert.deepEqual(accepted,[]);
    assert.equal(runs.length,2);
    assert.equal(runs[1][1][2],"discard");
  }
});
test("refusals keep text, free generated images and never read for a disabled input",async()=>{
  const {v,jobs,runs,message,paste}=example({...temp,text:"貼付"});
  v.offline=true;
  paste();
  assert.equal(jobs.length,0);
  v.offline=false;
  paste(()=>{throw Error("上限");});
  await jobs.shift()();
  assert.match(v.error,/上限/);
  assert.equal(message.value(),"a貼付b");
  assert.equal(runs.length,2);
  assert.equal(v.clipboardRead,null);
});
test("a group paste remains until successful delivery clears the original draft",async()=>{
  const { submitChatDraft }=await import("../../mods/bots/transcript-actions.js");
  const {v,cx,jobs,paste,runs,message}=example(temp);
  v.room={revision:1};
  paste();
  await jobs.shift()();
  let sent;
  v.request=(_,op,params,ok)=>{assert.equal(op,"room.post");sent=ok;};
  submitChatDraft(v,cx,{room:"group"},"draft",v.drafts.state,message.value(),false);
  assert.equal(jobs.length,0);
  sent({},cx);
  assert.equal(message.value(),"");
  await jobs.shift()();
  assert.equal(runs[1][1][2],"discard");
});
test("the owner converts only selected photos, falling back to original pages and failed files in order",async()=>{
  const {v,cx,jobs,runs}=example({});
  const picked=["C:\\first.tif","C:\\notes.txt","C:\\pages.tiff","C:\\failed.heif","C:\\second.HEIC"];
  globalThis.captureLocal=async (cli,args,options)=>{
    assert.equal(cli,"primary.exe");
    assert.equal(options.on,null);
    if (args[2]==="discard") {runs.push(args[3]);return {code:0,stdout:"{}"};}
    assert.equal(options.timeout,125000);
    const path=args[3];
    runs.push(path);
    const temporary=path===picked[0]?"first.jpg":"second.jpg";
    const payload=path===picked[2]?{issue:"pages"}:path===picked[3]?{issue:"failed"}:
      {temporary,path:"C:\\tmp\\"+temporary};
    return {code:0,stdout:JSON.stringify(payload)};
  };
  const key=v.drafts.key;
  assert.ok(convertChatFiles(v,cx,key,picked,{focus:false},(v,c,key,files,options)=>{
    assert.equal(options.focus,false);
    assert.equal(options.converted,true);
    v.drafts.addFiles(key,files);
  }));
  assert.equal(v.convertingFiles.get(key),1);
  await jobs.shift()();
  assert.equal(v.convertingFiles.has(key),false);
  assert.deepEqual(runs,[picked[0],...picked.slice(2)]);
  assert.deepEqual(v.drafts.state.files,["C:\\tmp\\first.jpg",...picked.slice(1,4),"C:\\tmp\\second.jpg"]);
  assert.match(v.error,/pages.tiff.*複数ページ.*failed.heif.*原本/);
  for (const path of v.drafts.state.files) v.releaseClipboard(v,cx,path);
  assert.equal(jobs.length,2);
  for (const job of jobs) await job();
  assert.deepEqual(runs.slice(-2),["first.jpg","second.jpg"]);
});

test("a late conversion is discarded and an attachment error takes precedence over conversion notices",async()=>{
  for (const stale of [true,false]) {
    const {v,cx,jobs,runs}=example({});
    globalThis.captureLocal=async (_,args)=>{
      const op=args[2];
      runs.push(op);
      if (stale) v.navigationStamp="another";
      return {code:0,stdout:JSON.stringify(args[3].endsWith("page.tif") ? {issue:"pages"}:
        {path:"C:\\a.jpg",temporary:"a.jpg"})};
    };
    convertChatFiles(v,cx,v.drafts.key,["C:\\a.heic","C:\\page.tif"],{},()=>{
      throw Error("添付上限");
    });
    await jobs.shift()();
    assert.deepEqual(runs,stale ? ["convert","discard"] : ["convert","convert","discard"]);
    assert.equal(v.drafts.state.files.length,0);
    if (stale) assert.equal(v.error,undefined);
    else assert.match(v.error,/添付上限/);
  }
});

test("long UTF-8 and the accompanying image share a snapshot and are both discarded on navigation",async()=>{
  for (const abandon of [false,true]) {
    const {v,jobs,runs,paste,message}=example({});
    globalThis.captureLocal=async (_,args,options)=>{
      const action=args[2],offset=args[4];
      assert.equal(options.on,null);
      runs.push([action,args[3]]);
      const result=!action ? {...temp,textFile:"blob.part",textBytes:6} :
        action==="text" ? offset==="0" ? {text:"写",next:3}:{text:"真",next:6} : {};
      if (abandon && offset==="0") v.navigationStamp="changed";
      return {code:0,stdout:JSON.stringify(result)};
    };
    paste();
    await jobs.shift()();
    assert.deepEqual(runs.filter(([op])=>op==="discard"),abandon ?
      [["discard","blob.part"],["discard","abcd.png"]] : [["discard","blob.part"]]);
    assert.equal(message.value(),abandon?"a原b":"a写真b");
    assert.deepEqual(v.drafts.state.files,abandon?[]:temp.paths);
  }
});

test("only the Windows Pod editor requests mixed paste when GPUI also finds text",async()=>{
  for(const mixed of [true,false]) {
    const {v,cx,message,runs,jobs}=example(mixed?{...temp,text:"文"}:{textOnly:true});
    v.fleet={panels:[{host:{primary:true},data:{mixedPaste:true}}]};
    let press;
    const box={key_context(key){assert.equal(key,"PodClipboard");return box;},on_action(id,f){press=f;return box;},child(){return box;}};
    pasteField(v,box,{},(c,raw)=>pasteClipboard(v,c,(_,__,key,paths)=>v.drafts.addFiles(key,paths),raw));
    cx.stop_propagation=()=>{};cx.read_from_clipboard=()=>"文";
    press({},cx);await jobs[0]();
    assert.equal(message.value(),"a文b");
    assert.equal(runs[0][1].at(-1),"mixed");
    assert.equal(v.drafts.state.files.length,mixed?1:0);
  }
});
