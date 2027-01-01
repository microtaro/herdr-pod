import { test } from "node:test";
import assert from "node:assert/strict";
import { cancelTransfers, stageFile, uploadProblem, waitForTransfers } from "../../mods/bots/chat-upload.js";

function fixture(files=["C:\\one.txt","C:\\two.png"]) {
  const tasks=[], posted=[], requested=[];
  const cx={ notify(){}, sleep(ms){return ms?new Promise(()=>{}):Promise.resolve()},spawn(f){tasks.push(f(cx))} };
  const primary={host:{primary:true},data:{offerBindings:{env:"pair-1"}}};
  const v={
    active:true, ready:true, host:{machine:"ubuntu",key:"u",environmentId:"env"},
    data:{root:"/home/db",environmentId:"env",chatUploads:1,offerRuntime:{kind:"listener",id:"abc"}},
    fleet:{panels:[primary]},cid:"chat",bot:{id:"b",agent:"codex",revision:7},
    chat:{id:"chat",kind:"home",bot:"b",session:"1",cwd:"/project",agent:"codex"},
    drafts:{key:"d",state:{files,body:"test"},update(change){Object.assign(this.state,change)}},
    inputs:{message:{value(){return v.drafts.state.body}}},
    compose:{key:"d",attach:new Map()},
    rpc:{call(method,params){
      if (method==="chat.cancelAttachment"){
        requested.push({method,params});return Promise.resolve();
      }
      const reply=Promise.withResolvers();
      requested.push({method,params,...reply});
      return reply.promise;
    }},
    send(_,alternate){posted.push({files:this.drafts.state.files,alternate})}
  };
  const finish=(i)=>{
    const {params,resolve}=requested[i];
    const name=params.path.split("\\").pop();
    const path=name.endsWith(".png")?"/home/db/attachments/"+"a".repeat(64)+".png"
      :"/home/db/agent-session-attachments/"+params.attempt+"/"+name;
    resolve({attempt:params.attempt,name,path});
    return path;
  };
  return {v,cx,primary,tasks,posted,requested,finish};
}

test("checks registration, capability and listener before starting",()=>{
  const {v,primary}=fixture();
  assert.equal(uploadProblem(v),"");
  v.offline=true;assert.match(uploadProblem(v),/切れ/);
  v.offline=false;v.host.environmentId="other";assert.match(uploadProblem(v),/登録/);
  v.host.environmentId="env";v.data.chatUploads=0;assert.match(uploadProblem(v),/更新/);
  v.data.chatUploads=1;v.rpc.offerRuntime={kind:"direct"};assert.match(uploadProblem(v),/再起動/);
  delete v.rpc.offerRuntime;delete primary.data.offerBindings.env;
  assert.match(uploadProblem(v),/更新/);
});

test("waits for all staged files in input order, once, without sending desktop paths",async()=>{
  const {v,cx,requested,tasks,finish,posted}=fixture();
  for(const path of v.drafts.state.files) stageFile(v,cx,path,true);
  stageFile(v,cx,v.drafts.state.files[0],true);
  assert.equal(waitForTransfers(v,cx,true),true);
  await Promise.resolve();
  assert.equal(requested.length,2);
  assert.equal(requested[0].params.attachmentBinding,"pair-1");
  assert.equal(requested[0].params.expectedChat.session,"1");
  const second=finish(1);await tasks[1];assert.equal(posted.length,0);
  const first=finish(0);await tasks[0];
  assert.deepEqual(posted,[{files:[first,second],alternate:true}]);
  assert.equal(v.compose.transferWait,null);
});

test("late replies cannot send after a stop, target transition or edit",async()=>{
  for(const change of [
    ({v})=>cancelTransfers(v.compose),({v})=>v.chat.session="new",
    ({v})=>v.drafts.state.body="edited",({v})=>v.data.root="/elsewhere",
    ({v})=>v.drafts.state.files=[],({v})=>v.compose=null,
    ({primary})=>primary.data.offerBindings.env="other",
    ({v})=>v.data.offerRuntime.id="replacement",
  ]) {
    const ctx=fixture(["C:\\one.txt"]),{v,cx,tasks,finish,posted}=ctx;
    stageFile(v,cx,v.drafts.state.files[0],true);
    waitForTransfers(v,cx,false);await Promise.resolve();
    change(ctx);finish(0);await tasks[0];assert.deepEqual(posted,[]);
  }
});

test("restored paths do not authorize a desktop read, failed transfers can retry",async()=>{
  const source="C:\\one.txt";
  const {v,cx,requested,tasks,finish,posted}=fixture([source]);
  stageFile(v,cx,source);
  assert.equal(requested.length,0);
  assert.equal(v.compose.attach.get(source).reselect,true);
  stageFile(v,cx,source,true);await Promise.resolve();
  requested[0].reject(Error("offline"));await tasks[0];
  assert.match(v.compose.attach.get(source).error,/offline/);
  stageFile(v,cx,source);await Promise.resolve();
  const next=requested.length-1;
  assert.notEqual(requested[next].params.attempt,requested[0].params.attempt);
  const path=finish(next);await tasks[1];
  v.compose.attach.clear();stageFile(v,cx,path);
  assert.equal(v.compose.attach.get(path).ready,true);
  assert.equal(tasks.length,2);
  assert.deepEqual(posted,[]);
});

test("upload cancellation leaves composition edits alone", async()=>{
  const {v,cx,tasks}=fixture(["C:\\one.txt"]);
  const edits=v.compose.waiting=[()=>{}];
  stageFile(v,cx,v.drafts.state.files[0],true);
  waitForTransfers(v,cx,false);
  assert.equal(v.compose.waiting,edits);
  cancelTransfers(v.compose);
  await tasks[0];
  assert.equal(v.compose.waiting,edits);
  assert.equal(v.compose.transferWait,null);
});

test("changing the paired route while the file dialog or composition is pending never starts a read",async()=>{
  const {registerHooks}=await import("node:module");
  const hooks=registerHooks({resolve(id,context,next){
    const code={
      herdr:"export const pickFiles=async()=>['C:/one.txt'];",
      "./host.js":"export const hostPath=x=>x;",
      "./ui.js":"export const button=null,row=null,col=null,clip=null,small=null,theme=null;",
      "./compose-model.js":'export {composeScope,selection} from "' + new URL("../../mods/bots/queue-model.js",import.meta.url).href + '";export const bytes=null,reordered=null,storePaste=null;'
    }[id];
    return code?{shortCircuit:true,url:"data:text/javascript,"+encodeURIComponent(code)}:next(id,context);
  }});
  const {chooseFiles,acceptFiles}=await import("../../mods/bots/compose-files.js");
  hooks.deregister();
  for(const composition of [true,false]) {
    const {v,cx,tasks,requested,primary}=fixture([]);
    v.canUseComposer=()=>true;
    v.drafts.addFiles=()=>assert.fail("a new route cannot inherit an earlier file selection");
    if(composition) {
      v.compose.composing=true;
      acceptFiles(v,cx,"d",["C:/one.txt"]);
      primary.data.offerBindings.env="new";
      v.compose.waiting[0]();
    } else {
      chooseFiles(v,cx,"d");
      v.data.offerRuntime={kind:"listener",id:"replacement"};
      await tasks[0];
      assert.match(v.error,/選び直して/);
    }
    assert.equal(requested.length,0);
  }
});

test("a send waiting for identical images survives path deduplication in either order",async()=>{
  for (const order of [[0,1],[1,0]]){
    const {v,cx,tasks,finish,posted}=fixture(["C:\\one.png","C:\\two.png"]);
    for(const path of v.drafts.state.files)stageFile(v,cx,path,true);
    assert.equal(waitForTransfers(v,cx,false),true);
    await Promise.resolve();
    const image=finish(order[0]);await tasks[order[0]];
    assert.equal(posted.length,0);
    assert.equal(finish(order[1]),image);await tasks[order[1]];
    assert.deepEqual(posted,[{files:[image],alternate:false}]);
  }
});

test("one drop uses three slots and a busy WSL source leaves room for another drive",async()=>{
  const files=["a","b","c","d"].map(x=>"\\\\wsl.localhost\\Ubuntu\\home\\"+x+".txt");
  files.push("C:\\local.txt");
  const {v,cx,requested,tasks,finish,posted}=fixture(files);
  for (const file of files) stageFile(v,cx,file,true);
  assert.equal(waitForTransfers(v,cx,false),true);
  await Promise.resolve();
  assert.equal(requested.length,3);
  assert.ok(requested.some(call=>call.params.path===files[4]));
  for (let i=0;i<files.length;i++) {
    const path=requested[i].params.path;
    finish(i);
    await tasks[files.indexOf(path)];
  }
  assert.deepEqual(posted[0].files.map(p=>p.split("/").pop()),["a.txt","b.txt","c.txt","d.txt","local.txt"]);
});
