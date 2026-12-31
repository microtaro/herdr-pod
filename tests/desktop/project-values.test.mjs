import assert from "node:assert/strict";
import { test } from "node:test";
import { dotenv, matchesProject, selectedMembers, toggleRepository, undoEnvironment, variableName } from "../../mods/bots/project-values.js";

test("name, normalized name and project id are all searchable", () => {
  const project = {name:"Web-Engine",id:"UUID1234",folder:"/src/site"};
  for (const query of ["engine","web_engine","id123","/site"]) assert.ok(matchesProject(project,query));
  assert.equal(matchesProject(project,"other"),false);
});

test("the anchor Git and last selected Git are required, ordinary folders remain live", () => {
  const members=[{path:"group",git:false},{path:"alpha",git:true},{path:"beta",git:true}];
  const rows=members.map(()=>({selected:true,base:{value:()=>""}}));
  toggleRepository(members,rows,1);
  toggleRepository(members,rows,2);
  assert.deepEqual(selectedMembers(members,rows).map((m)=>m.path),["group","beta"]);
  assert.equal(selectedMembers(members,rows)[0].live,true);
  members[0].git=true;
  toggleRepository(members,rows,0);
  assert.equal(rows[0].selected,true);
});

test("pasted environment input preserves quotes and newlines and skips invalid keys", () => {
  const parsed=dotenv(" # hidden\nexport foo=a\nfoo=last # note\ninvalid key=not-a-name\nCOLOR=#fff\nquote='it\'s'\nlines=\"a\nb\"\nESC=\"c\\nd\"");
  assert.deepEqual(parsed,{changes:{FOO:"last",COLOR:"#fff",QUOTE:"it's",LINES:"a\nb",ESC:"c\nd"},skipped:1});
  assert.equal(variableName.test("A".repeat(128)),true);
  assert.equal(variableName.test("A".repeat(129)),false);
  assert.equal(variableName.test("1A"),false);
  assert.throws(()=>dotenv("1name=bad"));
  assert.deepEqual(undoEnvironment({A:"old",B:"kept"},{A:null,C:"created"}),
    {action:"undo",expected:{A:null,C:"created"},changes:{A:"old",C:null}});
});

import { taskBotChoices, soleTaskBot } from "../../mods/bots/project-values.js";
test("task assignments keep same-id bots on distinct hosts separate after reconnection", () => {
  const host = (key) => ({host:{key},ready:true,data:{root:"/bots",environmentId:key,
    bots:[{id:"one"},{id:"two",paused:true},{id:"gone",archived:true}] }});
  const a=host("local"), b=host("other");
  b.offline=true;
  const first=taskBotChoices([a,b]);
  assert.equal(first.length,4);
  assert.equal(soleTaskBot(first),first[0].key);
  assert.notEqual(first[0].key,first[2].key);
  b.offline=false;
  assert.equal(soleTaskBot(taskBotChoices([a,b])),"");
  a.data.environmentId="new";
  assert.ok(!taskBotChoices([a,b]).some((x)=>x.key===first[0].key));
  a.host.environmentId="local";
  assert.equal(soleTaskBot(taskBotChoices([a,b])),first[2].key);
});

import { MachineRuntime } from "../../mods/bots/fleet.js";
test("manual project operations always require a checked relay", async () => {
  const target={machine:"demo",cli:"herdr-bots"};
  const payload={expectedEnvironment:"a",expectedRoot:"/one"};
  const rpc=new MachineRuntime({ async call(method,params) {
    assert.equal(method,"machine.callChecked");
    assert.deepEqual(params.request.params,payload);
    return params.request.method;
  }},target);
  for (const op of ["project.environment","project.list","project.task","project.save","bots.update","chat.take","bots.github.send","note.save","bots.memory.save","history"])
    assert.equal(await rpc.call(op,payload),op);
  assert.equal(matchesProject({name:"Café"},"Cafe\u0301"),true);
});

import { flushFields, leaveProject, finishVariable } from "../../mods/bots/project-values.js";

test("project save commits only the field being edited, drains the latest text and keeps failed drafts", async () => {
  const create=(key,path,id,value)=>({key,path,id,state:{value:()=>value,set:(s)=>{value=s;}}});
  const p={root:"/a",id:"project",name:"A",revision:3,instructionsPath:"original",icon:"x",
    members:[{path:"/a",id:"a",defaultRemote:"origin"},{path:"/b",id:"b",defaultRemote:"origin"}]};
  const first=create("defaultRemote","/a","a","  primary  ");
  const second=create("defaultRemote","/b","b","draft");
  const pending=new Set([first]);
  const draft={root:p.root,id:p.id,revision:p.revision,fields:[first,second],pending,mode:"projects"};
  const calls=[];
  let failed=false, left=0;
  const rpc={async call(method,data){
    assert.equal(method,"project.save");
    calls.push(data);
    if (failed) throw Error("offline");
    if (calls.length===1) first.state.set("re-edited");
    return {...p,...data,revision:data.revision+1};
  }};
  const v={rpc,host:{key:"a"},data:{projects:[p],environmentId:"a",root:"/pod"},mode:"projects",
    projectDraft:draft,popup:"project-admission",projectAdmission:{root:p.root},reload(){}};
  v.editorOrigin=draft.editor={host:"a",rpc,destination:JSON.stringify({expectedRoot:"/pod",expectedEnvironment:"a"})};
  let running;
  const cx={spawn(f){running=f(cx);},notify(){}};
  flushFields(v,draft,cx);
  await running;
  assert.equal(calls.length,2);
  assert.deepEqual(calls.map((d)=>d.members[0].defaultRemote),["primary","re-edited"]);
  assert.deepEqual(calls.map((d)=>d.members[1].defaultRemote),["origin","origin"]);
  assert.equal(calls[0].instructionsPath,undefined);
  assert.equal(calls[0].icon,undefined);
  failed=true;
  assert.equal(leaveProject(v,cx,()=>left++),true);
  await running;
  assert.equal(pending.has(second),true);
  assert.equal(left,0);
  assert.match(v.error,/offline/);
  failed=false;
  v.data.environmentId="b";
  flushFields(v,draft,cx);
  assert.equal(calls.length,3);
  v.data.environmentId="a";
  leaveProject(v,cx,()=>left++);
  await running;
  assert.equal(left,1);
  assert.equal(draft.revision,6);
  assert.equal(calls[3].members[1].defaultRemote,"draft");
});

test("one environment edit finishes before the next key opens", () => {
  const actions=[];
  const entry={kind:"edit",key:"A",value:{value:()=>"again"},save(){actions.push("save A again");}};
  const e={entry,after(){actions.push("open B");}};
  finishVariable(entry,e,"initial",{});
  assert.equal(e.entry,entry);
  assert.deepEqual(actions,["save A again"]);
  finishVariable(entry,e,"again",{});
  assert.equal(e.entry,null);
  assert.deepEqual(actions,["save A again","open B"]);
  finishVariable(entry,e,"again",{});
  assert.equal(actions.length,2);
});

import { canDeleteVariable, mergeProjectDraft, variableBlur } from "../../mods/bots/project-values.js";

function concurrentUndo() {
  const old={root:"/a",id:"p",name:"before",revision:3,members:[
    {id:"a",name:"first",path:"/a",defaultRemote:"origin",baseBranch:"main"},
    {id:"b",name:"removed",path:"/b"}]};
  const next={...old,name:"new",revision:5,members:[
    {...old.members[0],defaultRemote:"upstream"},{id:"c",name:"added",path:"/c",baseBranch:"base"}]};
  const input=(value="")=>({value:()=>value,set_value(s){value=s;}});
  const d={root:old.root,id:old.id,revision:old.revision,mode:"projects",baseline:old,
    name:input(old.name),icon:input(),instructions:input(),pending:new Set(),
    createRow:m=>({remote:input(m.defaultRemote),base:input(m.baseBranch)}),
    bindRow(m,row){
      this.fields.push({key:"defaultRemote",state:row.remote,id:m.id,path:m.path},
        {key:"baseBranch",state:row.base,id:m.id,path:m.path});
    }};
  d.fields=[{key:"name",state:d.name}];
  d.rows=old.members.map(d.createRow);
  d.rows.forEach((row,i)=>d.bindRow(old.members[i],row));
  const calls=[];
  const rpc={async call(method,data){
    assert.equal(method,"project.save");
    calls.push(data);
    return {...next,...data,revision:data.revision+1};
  }};
  const v={rpc,host:{key:"a"},data:{projects:[next],environmentId:"a",root:"/pod"},mode:"projects",
    projectDraft:d,popup:"project-admission",projectAdmission:{root:old.root},reload(){}};
  v.editorOrigin=d.editor={host:"a",rpc,destination:JSON.stringify({expectedRoot:"/pod",expectedEnvironment:"a"})};
  const cx={spawn(f){this.running=f(this);},notify(){}};
  return {v,d,next,cx,calls};
}

test("environment Undo refreshes untouched fields and commits only local edits when leaving", async () => {
  for (const edited of [false,true]) {
    const {v,d,next,cx,calls}=concurrentUndo();
    if (edited) d.rows[0].base.set_value("local");
    mergeProjectDraft(d,next);
    assert.equal(d.name.value(),"new");
    assert.equal(d.rows[0].remote.value(),"upstream");
    assert.equal(d.rows[1].base.value(),"base");
    assert.deepEqual(d.fields.slice(1).map(f=>f.id),["a","a","c","c"]);
    assert.equal(leaveProject(v,cx,()=>{}),edited);
    await cx.running;
    assert.equal(calls.length,edited ? 1 : 0);
    if (edited) {
      assert.equal(calls[0].name,"new");
      assert.deepEqual(calls[0].members,[{...next.members[0],baseBranch:"local"},next.members[1]]);
    }
    const reloaded=v.data.projects[0];
    assert.equal(reloaded.name,"new");
    assert.equal(reloaded.members[0].defaultRemote,"upstream");
    assert.equal(reloaded.members[0].baseBranch,edited ? "local" : "main");
    assert.equal(reloaded.members[1].id,"c");
    assert.equal(leaveProject(v,cx,()=>{}),false);
    assert.equal(calls.length,edited ? 1 : 0);
  }
});

test("environment Undo keeps conflicting drafts and removed member inputs without saving implicitly", () => {
  const {v,d,next,cx,calls}=concurrentUndo();
  d.name.set_value("mine");
  d.rows[1].base.set_value("uncommitted");
  d.pending.add(d.fields[4]);
  mergeProjectDraft(d,next);
  assert.equal(d.pending.size,0);
  assert.deepEqual(d.conflicts.map(x=>[x.state.value(),x.removed]),[["mine",false],["uncommitted",true]]);
  assert.equal(leaveProject(v,cx,()=>{}),true);
  assert.match(v.error,/入力/);
  assert.equal(calls.length,0);
});

test("a delayed blur cannot recreate a deleted variable or interrupt another edit", () => {
  for (const blurFirst of [false,true]) {
    const e={vars:{A:"old",B:"kept"}};
    let writes=0;
    const entry=e.entry={key:"A",save(){writes++;e.pending=true;}};
    assert.equal(canDeleteVariable(e,"A"),false);
    assert.equal(canDeleteVariable(e,"B"),false);
    if (blurFirst) {
      variableBlur(e,entry,{});
      assert.equal(canDeleteVariable(e,"A"),false);
      e.pending=false;
      e.vars.A="updated";
    }
    e.entry=null;
    assert.equal(canDeleteVariable(e,"A"),true);
    const undo=undoEnvironment(e.vars,{A:null});
    e.pending=true;
    variableBlur(e,entry,{});
    delete e.vars.A;
    e.pending=false;
    assert.equal(canDeleteVariable(e,"A"),false);
    variableBlur(e,entry,{});
    e.entry={key:"B"};
    variableBlur(e,entry,{});
    assert.equal(writes,blurFirst ? 1 : 0);
    assert.deepEqual(e.vars,{B:"kept"});
    assert.deepEqual(undo.changes,{A:blurFirst ? "updated" : "old"});
    const {v,d,cx,calls}=concurrentUndo();
    d.environment=e;
    e.entry=null;
    mergeProjectDraft(d,v.data.projects[0]);
    assert.equal(leaveProject(v,cx,()=>{}),false);
    assert.equal(calls.length,0);
    e.vars={...e.vars};
    variableBlur(e,entry,{});
    assert.equal(Object.hasOwn(e.vars,"A"),false);
    Object.assign(e.vars,undo.changes);
    assert.equal(e.vars.A,blurFirst ? "updated" : "old");
  }
});

// Load the actual forms and callbacks, replacing only native widgets and unrelated panels.
async function projectForms() {
  const {registerHooks}=await import("node:module");
  const file=new URL("../../mods/bots/projects.js",import.meta.url);
  const widgets=`
    export const controls=new Map();
    export const row=()=>({
      child(){return this;},flex_1(){return this;},flex_wrap(){return this;},tooltip(){return this;},
      font_semibold(){return this;},gap(){return this;},id(){return this;},max_h(){return this;},
      overflow_y_scrollbar(){return this;}
    });
    export function button(id,label,click){controls.set(id,{label,click});return row();}
    export {row as card,row as clip,row as col,row as field,row as fill,row as form,row as small,row as theme,row as title};
  `;
  const url=(text)=>"data:text/javascript,"+encodeURIComponent(text);
  const mocks=new Map([
    ["gpui-base",`export const InputState={new({value=""}){return {on(){},value:()=>value,set_value(s){value=s;}};}};`],
    ["herdr","export const opened=[],spaces=()=>[],pickFolder=()=>{},exec=async (...args)=>{opened.push(args);return {code:1}};"],
    ["./host.js","export function hostPath(){}"],
    ["./setting-changes.js","export function changeControl(){}"],
    ["./project-environment.js","export function environment(){}"],
    ["./ui.js",widgets],
  ]);
  const hooks=registerHooks({resolve(name,context,next){
    if (context.parentURL===file.href && mocks.has(name)) return {shortCircuit:true,url:url(mocks.get(name))};
    return next(name,context);
  }});
  try {
    const forms=await import(file.href);
    const {controls,row}=await import(url(widgets));
    const {opened}=await import(url(mocks.get("herdr")));
    return {...forms,controls,row,opened};
  } finally {
    hooks.deregister();
  }
}

test("expanded skill folders only open for a current, local scan", async ()=>{
  const {skillSources,controls,row,opened}=await projectForms();
  const profile={id:"b",name:"Bot",skillProjects:["P"]};
  const v={host:{primary:true,windows:true},inputs:{},agent:"claude",data:{root:"C:\\Pod",environmentId:"win"}};
  const own={skillsDir:"C:\\Bot 1\\.claude\\skills",skills:[]};
  const project={repoId:"P",folder:"C:\\Other",name:"P",status:"local",skillsDir:"C:\\Other\\.agents\\skills",skills:[{name:"edit"}]};
  v.rpc={call:async (op,p)=>{
    assert.equal(op,"bots.skillProjects.scan");
    assert.equal(p.expectedEnvironment,"win");
    return p.ownOnly ? {own} : {projects:[project]};
  }};
  const scan=v.skillScan={profile,agent:v.agent,own,projects:[project],rows:new Map(),current:()=>v.skillScan===scan};
  const render=()=>{controls.clear();skillSources(v,row(),profile);};
  const cx={spawn:fn=>fn({notify(){}})};
  render();
  const key="skill-group-own-open";
  assert.ok(!controls.has(key));
  controls.get("skill-group-own").click();
  controls.get("skill-group-P").click();
  render();
  const open=controls.get(key).click;
  await open(cx);
  const showProject=controls.get("skill-group-P-open").click;
  await showProject(cx);
  assert.deepEqual(opened, [own,project].map(s=>["explorer.exe",["/select,",s.skillsDir],{on:null}]));
  assert.equal(v.error,undefined);
  v.skillLinks=[];
  await showProject(cx);
  project.repoIds=["P","alias"];
  v.skillLinks=["alias"];
  let scanned;
  v.rpc.call=async (_op,p)=>{
    scanned=p.repoIds;
    v.skillLinks=["P"];
    return {projects:[project]};
  };
  await showProject(cx);
  assert.deepEqual(scanned,["alias"]);
  assert.equal(opened.length,2);
  v.skillLinks=["P"];
  project.skills=[];
  render();
  assert.ok(!controls.has("skill-group-P-open") && controls.has("skill-group-P-unlink"));
  v.data.wslHost=true;
  render();
  assert.ok(!controls.has(key));
  await open(cx);
  v.data.wslHost=false;
  for(const host of [{primary:false,windows:true},{primary:true,machine:"win",windows:true},{primary:true,wsl:"Ubuntu"}]){
    v.host=host;
    render();
    assert.ok(!controls.has(key));
    await open(cx);
  }
  v.host={primary:true,windows:true};
  own.skillsDirMissing=true;
  project.status="remote";
  render();
  assert.ok(!controls.has(key)&&!controls.has("skill-group-P-open"));
  own.skillsDirMissing=false;
  const saved=own.skillsDir;
  for (own.skillsDir of ["\\\\server\\share\\skills","https://example.invalid/skills","C:\\tmp\\skills.exe","/tmp/skills"]){
    render();
    assert.ok(!controls.has(key));
  }
  own.skillsDir=saved;
  v.rpc.call=async()=>({own:{...own,skillsDirMissing:true}});
  await open(cx);
  assert.match(v.error,/再読み込み/);
  v.skillScan=null;
  await open(cx);
  assert.equal(opened.length,2);
});

test("taskForm with Undo pending binds exclusions and bases to members across removal, addition and replacement", async ()=>{
  const {prepareProject,repositories,taskForm,controls,row}=await projectForms();
  const member=(id)=>({id,name:id,path:"/"+id,git:true,baseBranch:"base-"+id});
  const [a,b,c,x]=["a","b","c","x"].map(member);
  const cases=[
    [[a,c],["a"]],
    [[a,x,b,c],["a","b"]],
    [[a,c,{...x,path:b.path}],["a"]],
    [[a,c,{...b,path:x.path}],["a"]],
    [[a,c,b],["a","b"]],
    [[a,c,{...x,git:false}],["a","x"]],
  ];
  for (const [members,expected] of cases) {
    const p={id:"p",root:a.path,name:"one",revision:1,members:[a,b,c]};
    const calls=[];
    const v={inputs:{project:{value:()=>a.path}},profile:{id:"actor"},editorPage:"repositories",mode:"edit",
      data:{projects:[p],environmentId:"host",root:"/pod"},host:{key:"local",name:"here"},rpc:{},
      requestOpenChat(cx,op,data){assert.equal(op,"project.task");calls.push(data);}};
    v.editorOrigin={host:v.host.key,rpc:v.rpc,destination:JSON.stringify({expectedRoot:"/pod",expectedEnvironment:"host"})};
    prepareProject(v);
    const d=v.projectDraft;
    const saved={...p,revision:2};
    mergeProjectDraft(d,saved);
    v.data.projects=[saved];
    d.environment={undo:undoEnvironment({},{FOO:"bar"})};
    controls.clear();
    repositories(v,row(),(view,key)=>{prepareProject(view);view.editorPage=key;});
    controls.get("open-task").click({});
    assert.equal(v.editorPage,"task");
    const render=()=>{controls.clear();taskForm(v,row());};
    render();
    d.branch.set_value("topic");
    d.task.rows[1].base.set_value("only-b");
    controls.get("task-select-2").click();
    render();
    const stale=controls.get("make-task");
    const changed={...saved,revision:3,members};
    v.data.projects=[changed];
    stale.click({});
    assert.equal(calls.length,0);
    render();
    assert.equal(controls.has("make-task"),false);
    controls.get("reload-task-members").click();
    render();
    stale.click({});
    assert.equal(calls.length,0);
    assert.equal(d.environment.undo.action,"undo");
    assert.equal(d.rows[1].base.value(),"base-b");
    const index=members.findIndex(m=>m.id==="c");
    assert.match(controls.get("task-select-"+index).label,/^☐/);
    assert.equal(d.task.rows[index].base.value(),"base-c");
    controls.get("make-task").click({});
    if (v.confirm) {
      const oldConfirm=v.confirm;
      v.data.projects=[{...changed,revision:4}];
      oldConfirm.save({});
      assert.equal(calls.length,0);
      v.data.projects=[changed];
      controls.get("make-task").click({});
      v.confirm.save({});
    }
    assert.equal(calls.length,1);
    assert.equal(calls[0].revision,3);
    assert.equal(calls[0].branch,"topic");
    assert.deepEqual(calls[0].members.map(m=>m.id),expected);
    assert.deepEqual(calls[0].members.map(m=>m.baseBranch),expected.map(id=>id==="b" ? "only-b" : "base-"+id));
    controls.get("task-select-"+index).click();
    render();
    controls.get("make-task").click({});
    if (v.confirm) v.confirm.save({});
    assert.equal(calls[1].members.find(m=>m.id==="c").baseBranch,"base-c");
  }
});
