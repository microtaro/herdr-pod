import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

const stub=registerHooks({
  resolve(key,context,next) {
    const mock={
      "herdr":'export const exec=(...a)=>globalThis.pickMany(...a),notify=(n)=>globalThis.announce(n),pickFolder=()=>globalThis.pickOne();',
      "./host.js":'export const executionHosts=()=>[globalThis.owner],hostPath=p=>{if(p.startsWith("\\\\\\\\wsl$"))throw Error("別の環境");return p};',
    };
    return mock[key] ? {shortCircuit:true,url:"data:text/javascript,"+encodeURIComponent(mock[key])} : next(key,context);
  }
});
const {browseFolders}=await import("../../mods/bots/project-folders.js");
stub.deregister();

function sample(paths,results=[]) {
  const jobs=[], runs=[], notices=[], calls=[], selected=[], inspected=[];
  const cx={spawn:fn=>jobs.push(()=>fn(cx)),notify(){}};
  const rpc={call:async(op,params)=>{
    calls.push({op,...params});
    const result=results.shift();
    return typeof result==="function" ? result() : result;
  }};
  const v={rpc,host:{},data:{projects:[{root:"A",id:"a",revision:4}]},reload(){this.reloaded=true;}};
  const a={rpc,step:"start",origin:{expectedRoot:"one",expectedEnvironment:"two"},path:{set_value(p){a.value=p;}}};
  globalThis.owner={cli:"local.exe",windows:true,prefix:["owner"]};
  globalThis.pickMany=async(...args)=>{
    runs.push(args);
    return {code:0,stdout:JSON.stringify({paths})};
  };
  globalThis.pickOne=async()=>{runs.push("one");return paths[0];};
  globalThis.announce=n=>notices.push(n);
  const start=async(dropped)=>{
    browseFolders(v,a,cx,dropped,{current:()=>!v.changed,inspect:()=>inspected.push(a.value),
      complete:(view,attempt,r)=>selected.push(r)});
    while(jobs.length) await jobs.shift()();
  };
  return {v,a,start,inspected,selected,runs,calls,notices};
}

const first={project:{root:"A"}};
test("choose multiple local folders once, inspect Git only and finish at first registered root",async()=>{
  const s=sample(["plain","A","B"],[
    {status:"next",skipped:1},{status:"next",skipped:1,first},{status:"completed",skipped:1},
  ]);
  await s.start();
  assert.deepEqual(s.runs,[["local.exe",["owner","pick-project-folders"],{on:null,timeout:600000}]]);
  assert.deepEqual(s.calls.map(x=>[x.index,x.total,x.skipped,x.folder.root]),[[0,3,0,"plain"],[1,3,1,"A"],[2,3,1,"B"]]);
  assert.deepEqual(s.calls[1],{...s.a.origin,op:"project.addFolder",index:1,total:3,skipped:1,
    folder:{root:"A",expectedProject:"a",revision:4}});
  assert.deepEqual(s.selected,[first]);
  assert.equal(s.inspected.length,0);
  assert.equal(s.v.reloaded,true);
  assert.match(s.notices[0].body,/1 件/);
});
test("closing, changing destination, or leaving the generation stops later writes and navigation",async()=>{
  for(const change of [s=>s.v.closed=true,s=>s.v.host={},s=>s.v.changed=true,s=>s.a.attempt={},s=>s.a.step="clone"]) {
    const s=sample(["A","B"],[()=>{change(s);return {status:"next",first,skipped:0};}]);
    await s.start();
    assert.equal(s.calls.length,1);
    assert.equal(s.selected.length,0);
    assert.equal(s.a.saving,false);
  }
});
test("batch failures leave previous roots registered and warn, no success keeps the dialog open",async()=>{
  for(const failure of [{status:"completed",skipped:0,failure:"失敗"},()=>{throw Error("失敗");}]) {
    const s=sample([], [{status:"next",skipped:0,first},failure]);
    await s.start(["A","B","C"]);
    assert.equal(s.runs.length,0);
    assert.equal(s.calls.length,2);
    assert.deepEqual(s.selected,[first]);
    assert.match(s.notices[0].body,/失敗/);
  }
  const s=sample(["a","b"],[{status:"next",skipped:1},{status:"unsettled",skipped:2}]);
  await s.start();
  assert.equal(s.selected.length,0);
  assert.match(s.a.error,/2 件/);
});
test("unavailable WSL selections are removed before deciding single or multiple",async()=>{
  const bad="\\\\wsl$\\other\\home";
  const s=sample([bad,"A"]);
  await s.start();
  assert.equal(s.calls.length,0);
  assert.deepEqual(s.inspected,["A"]);
  assert.equal(s.notices.length,1);
  const all=sample([bad,bad]);
  await all.start();
  assert.equal(all.calls.length+all.inspected.length+all.selected.length,0);
  assert.equal(all.notices.length,1);
});
test("cancel and remote picker are inert, create and clone keep single-parent selection",async()=>{
  const cancel=sample([]);
  await cancel.start();
  assert.equal(cancel.calls.length+cancel.selected.length+cancel.inspected.length,0);
  const remote=sample(["A"]);
  remote.v.host.machine="remote";
  await remote.start();
  assert.equal(remote.runs.length,0);
  for (const step of ["clone","create"]) {
    const s=sample(["A"]);
    s.a.step=step;
    await s.start();
    assert.deepEqual(s.runs,["one"]);
    assert.equal(s.a.value,"A");
    assert.equal(s.calls.length+s.selected.length+s.inspected.length,0);
  }
});
test("a mapped folder can be offered to a registered distro, offline batches keep saved projects",async()=>{
  const remote={path:"X",linux:"/home/project",distro:"Ubuntu",target:{connected:false}};
  const one=sample(["X"],[[remote]]);
  one.v.host={windows:true,primary:true};
  one.a.folderLocations=true;
  await one.start();
  assert.equal(one.a.step,"wsl");
  assert.deepEqual(one.inspected,[]);
  const many=sample(["X","Y"],[[remote,{path:"Y",saved:"A"}]]);
  many.v.host={windows:true,primary:true};
  many.a.folderLocations=true;
  await many.start();
  assert.deepEqual(many.inspected,["A"]);
  assert.equal(many.notices.length,1);
});
