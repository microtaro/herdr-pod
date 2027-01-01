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
  const environmentFile=new URL("./project-environment.js",file);
  const widgets=`
    export const controls=new Map();
    export const row=()=>({
      child(){return this;},flex_1(){return this;},flex_wrap(){return this;},tooltip(){return this;},
      font_semibold(){return this;},gap(){return this;},id(){return this;},max_h(){return this;},
      overflow_y_scrollbar(){return this;}
    });
    export function button(id,label,click){controls.set(id,{label,click});return row();}
    export const visible=[];
    export function small(text){visible.push(text);return row();}
    export {row as card,row as clip,row as col,row as field,row as fill,row as form,row as theme,row as title};
  `;
  const url=(text)=>"data:text/javascript,"+encodeURIComponent(text);
  const mocks=new Map([
    ["gpui-base",`export const InputState={new({value=""}){return {on(){},focus(){},value:()=>value,set_value(s){value=s;}};}},TextareaState=InputState;`],
    ["herdr","export const opened=[],spaces=()=>[],pickFolder=()=>{},pickFiles=()=>[],readTextFile=()=>'',window=()=>null,exec=async (...args)=>{opened.push(args);return {code:1}};"],
    ["./host.js","export function hostPath(){}"],
    ["./setting-changes.js","export function changeControl(){}"],
    ["./ui.js",widgets],
  ]);
  const hooks=registerHooks({resolve(name,context,next){
    if ([file.href,environmentFile.href].includes(context.parentURL) && mocks.has(name)) return {shortCircuit:true,url:url(mocks.get(name))};
    return next(name,context);
  }});
  try {
    const forms=await import(file.href);
    const {controls,row,visible}=await import(url(widgets));
    const {opened}=await import(url(mocks.get("herdr")));
    return {...forms,controls,row,opened,visible};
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
    d.environment={rpc:v.rpc,editor:v.editorOrigin,mode:v.mode,popup:v.popup,page:v.editorPage,
      vars:{FOO:"bar"},secrets:[],ready:true,undo:undoEnvironment({},{FOO:"bar"})};
    controls.clear();
    repositories(v,row(),(view,key)=>{prepareProject(view);view.editorPage=key;});
    assert.ok(controls.has("env-undo"));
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

import { mirrorProject } from "../../mods/bots/project-values.js";

function hostFixture() {
  const calls=[], fleet={panels:[]};
  let generation=0;
  function add(env,primary=false) {
    const host={key:env,name:"host-"+env,primary,...(primary?{}:{machine:env,
      environmentId:env,core:"core-"+env,cli:"pod"})};
    const root="/"+env+"-private";
    const project={id:"same",name:"test",root,revision:3,members:[{id:"member",name:"test",path:root,git:false}]};
    const panel={host,ready:true,fleet,data:{environmentId:env,root:"/db-"+env,projects:[project]},reload(){},
      rpc:{async call(method,p){
        calls.push({env,method,p});
        if (method==="servers.projectRoutes") return fleet.panels.filter(x=>x.allowed).map(x=>x.host);
        if (method==="project.list") return panel.backend || panel.data.projects;
        assert.equal(p.expectedEnvironment,env);
        assert.equal(p.expectedRoot,"/db-"+env);
        assert.equal(p.root,(panel.backend || panel.data.projects)[0].root);
        if (panel.reject) throw Error("conflict");
        const old=(panel.backend || panel.data.projects)[0];
        if (p.action==="link" && old.revision!==p.revision) throw Error("conflict");
        const result={...old,revision:old.revision+1};
        if (method==="project.environment" || p.action==="sync") {
          const declarations={...old.config?.secretDeclarations};
          const ids={...old.declarationIds};
          const retired=structuredClone(old.retiredDeclarationIds || {});
          const retire=(name,id)=>{
            const list=retired[name] ??= [];
            if (!list.includes(id)) list.push(id);
          };
          if (method==="project.environment") {
            if (p.action==="declare") {
              declarations[p.name]={stage:"runtime",required:true};
              ids[p.name]=String(++generation).padStart(32,"0");
            } else if (p.action==="remove") {
              result.removedDeclarations={...old.removedDeclarations,[p.name]:{
                id:ids[p.name],previous:declarations[p.name],targets:old.projectPeers}};
              retire(p.name,ids[p.name]);
              delete declarations[p.name];
              delete ids[p.name];
            } else if (p.action==="list") result.revision=old.revision;
            else throw Error("Unexpected action");
          } else {
            Object.assign(declarations,p.config.secretDeclarations);
            Object.assign(ids,p.declarationIds);
            for (const [key,r] of Object.entries(p.removedDeclarations || {})) {
              if (ids[key] && ids[key]!==r.id) throw Error("replaced");
              retire(key,r.id);
              delete ids[key];
              delete declarations[key];
            }
          }
          result.config={...old.config,secretDeclarations:declarations};
          result.declarationIds=ids;
          result.retiredDeclarationIds=retired;
          panel.backend=[result];
          if (method==="project.environment" && p.action!=="list") panel.beforeResponse?.(result,old);
          if (method==="project.environment") return {project:result,envVars:{},ready:false,
            secrets:Object.keys(declarations).map(name=>({name,...declarations[name]}))};
        }
        assert.equal(method,"project.host");
        if (p.action==="link") Object.assign(result,{sharedProjectId:p.sharedProjectId,
          projectPeers:{...old.projectPeers,[p.peerEnvironment]:p.peerProject}});
        if (p.action==="unlink") {
          result.projectPeers={...old.projectPeers};
          delete result.projectPeers[p.peerEnvironment];
          if (!Object.keys(result.projectPeers).length) delete result.sharedProjectId;
          result.removedDeclarations=structuredClone(old.removedDeclarations || {});
          for (const [key,r] of Object.entries(result.removedDeclarations)) {
            delete r.targets[p.peerEnvironment];
            if (!Object.keys(r.targets).length) delete result.removedDeclarations[key];
          }
        }
        if (p.action==="memberKind") result.members=old.members.map(m=>m.id===p.memberId && m.path===p.memberPath ?
          {...m,git:p.kind==="git",baseBranch:"",defaultRemote:""} : m);
        if (p.action==="setup") Object.assign(result,{root:p.path,worktreeBasePath:p.worktreeBasePath,
          members:[{...old.members[0],path:p.path,git:p.kind==="git"}]});
        panel.backend=[result];
        panel.beforeResponse?.(result,old);
        return result;
      }}};
    panel.request=(_cx,method,p,done)=>{
      assert.equal(method,"project.save");
      calls.push({env,method,p});
      const previous=(panel.backend || panel.data.projects)[0];
      assert.equal(previous.revision,p.revision);
      assert.equal(previous.id,p.expectedProject);
      panel.finishSave=()=>{
        const saved={...previous,revision:p.revision+1,name:p.name,members:p.members,
          icon:p.icon,badgeColor:p.badgeColor,instructionsPath:p.instructionsPath};
        panel.backend=[saved];
        done(saved);
      };
      if (!panel.holdSave) panel.finishSave();
    };
    fleet.panels.push(panel);
    return panel;
  }
  const v=add("local",true), peer=add("right"), ssh=add("ssh"), mismatch=add("other"), failed=add("busy");
  mismatch.allowed=peer.allowed=failed.allowed=true;
  failed.reject=true;
  return {v,peer,ssh,mismatch,failed,calls};
}

test("project settings confirm the exact host, root, kind and base and require reciprocal project IDs",async()=>{
  const {prepareProject,repositories,controls,row}=await projectForms();
  const {v,calls,peer}=hostFixture();
  const cx={spawn(fn){this.job=fn(this);},notify(){}};
  Object.assign(v,{mode:"projects",popup:"project-admission",projectAdmission:{root:v.data.projects[0].root},
    editorOrigin:{host:v.host.key,rpc:v.rpc,destination:JSON.stringify({expectedRoot:v.data.root,expectedEnvironment:"local"})}});
  prepareProject(v,v.projectAdmission.root);
  const render=()=>{controls.clear();repositories(v,row(),null,v.projectAdmission.root);};
  const click=async id=>{
    render();
    assert.ok(controls.has(id),id);
    controls.get(id).click(cx);
    await cx.job;
  };
  await click("project-host");
  v.projectDraft.hostSetup.path.set_value("/local-next");
  v.projectDraft.hostSetup.base.set_value("/task-base");
  await click("host-git");
  await click("host-save");
  assert.ok(!calls.some(c=>c.method==="project.host"));
  await click("host-confirm");
  assert.equal(v.projectAdmission.root,"/local-next");
  assert.equal(v.projectDraft.baseline.worktreeBasePath,"/task-base");
  assert.equal(v.projectDraft.baseline.members[0].git,true);
  await click("project-host");
  await click("host-link-0");
  await click("host-confirm");
  assert.deepEqual(calls.filter(c=>c.method==="project.host").map(c=>[c.env,c.p.action]),
    [["local","setup"],["right","link"],["local","link"],["right","sync"]]);
  assert.ok(!calls.some(c=>c.env==="ssh"));
  assert.deepEqual(peer.backend[0].projectPeers,{local:"same"});
  await click("project-host");
  await click("host-sync");
  const count=calls.length;
  v.data.root="/different";
  await click("host-confirm");
  assert.equal(calls.length,count);
});

test("declaration mirroring reports individual failures, ignores same IDs without a pairing and sends no private config",async()=>{
  const {v,calls,peer,failed,mismatch}=hostFixture();
  const p=v.data.projects[0];
  Object.assign(p,{sharedProjectId:"common",projectPeers:{right:"same",other:"same",busy:"same",ssh:"same"},
    config:{bindings:{TOKEN:"LOCAL_ONLY"},envVars:{COLOR:"red"},disabledSkills:{"/local-private":true},
      secretDeclarations:{TOKEN:{stage:"runtime",required:true,extra:"not-shared"}}}});
  for (const h of [peer,failed,mismatch]) Object.assign(h.data.projects[0],{
    sharedProjectId:h===mismatch?"different":"common",projectPeers:{local:"same"}});
  assert.deepEqual(await mirrorProject(v,p,{}),["host-other","host-busy","host-ssh"]);
  const sent=calls.filter(c=>c.method==="project.host");
  assert.deepEqual(sent.map(c=>c.env),["right","busy"]);
  assert.deepEqual(sent[0].p,{root:"/right-private",expectedProject:"same",revision:3,expectedRoot:"/db-right",
    expectedEnvironment:"right",peerEnvironment:"local",peerProject:"same",sharedProjectId:"common",action:"sync",
    config:{secretDeclarations:{TOKEN:{required:true,stage:"runtime"}}}});
  assert.equal(p.config.bindings.TOKEN,"LOCAL_ONLY");
  assert.ok(!calls.some(c=>c.env==="ssh"));
  // Keep the desktop snapshot stale. The checked read must use the actual registration.
  peer.backend[0].projectPeers={};
  calls.length=0;
  assert.ok((await mirrorProject(v,p,{})).includes("host-right"));
  assert.ok(!calls.some(c=>c.method==="project.host" && c.env==="right"));
});

async function settingsFixture(v) {
  const {prepareProject,repositories,controls,row,visible}=await projectForms();
  const cx={async sleep(){},spawn(fn){this.job=fn(this);},notify(){}};
  const open=()=>{
    v.projectDraft=null;
    if (v.backend) v.data.projects=structuredClone(v.backend);
    Object.assign(v,{mode:"projects",popup:"project-admission",projectAdmission:{root:v.data.projects[0].root},
      editorOrigin:{host:v.host.key,rpc:v.rpc,destination:JSON.stringify({expectedRoot:v.data.root,expectedEnvironment:v.data.environmentId})}});
    prepareProject(v,v.projectAdmission.root);
  };
  open();
  const render=()=>{
    controls.clear();
    visible.length=0;
    repositories(v,row(),null,v.projectAdmission.root);
    return visible.join("\n");
  };
  const click=async id=>{
    render();
    assert.ok(controls.has(id),id);
    controls.get(id).click(cx);
    await cx.job;
  };
  const declare=async name=>{
    await click("env-declare");
    v.projectDraft.environment.entry.name.set_value(name);
    await click("env-commit");
  };
  return {open,click,declare,render};
}

test("folder refresh reports unique additions after saving and skips duplicates on refresh",async()=>{
  const {v,calls}=hostFixture();
  const {click,render}=await settingsFixture(v);
  const save=v.request;
  const root=v.data.projects[0].root;
  v.request=(cx,method,p,done)=>{
    if(method!=="project.inspect")return save(cx,method,p,done);
    assert.equal(p.root,root);
    done({root,nested:[root,root+"/new",root+"/new"],truncated:true},cx);
  };
  await click("member-add");
  await click("member-scan");
  assert.match(render(),/1件のリポジトリを追加しました。.*100件/);
  assert.deepEqual(v.data.projects[0].members.map(x=>x.path),[root,root+"/new"]);
  await click("member-add");
  await click("member-scan");
  assert.match(render(),/新しい追加先はありません。.*100件/);
  assert.equal(calls.filter(c=>c.method==="project.save").length,1);
});

test("project host response adopts an earlier snapshot, preserving newer settings and a reused root",async()=>{
  for (const newer of [false,true]) {
    const {v,calls}=hostFixture();
    const {click}=await settingsFixture(v);
    const old=v.data.projects[0], nextRoot="/moved";
    await click("project-host");
    v.projectDraft.hostSetup.path.set_value(nextRoot);
    await click("host-save");
    v.beforeResponse=(saved,before)=>{
      assert.equal(saved.root,nextRoot);
      const latest=newer ? {...saved,name:"later",revision:saved.revision+1} : saved;
      v.data.projects=[latest];
      v.backend=[latest];
      if (newer) v.data.projects.push({...before,id:"unrelated"});
    };
    await click("host-confirm");
    assert.equal(v.projectAdmission.root,nextRoot);
    assert.equal(v.projectDraft.root,nextRoot);
    assert.equal(v.projectDraft.name.value(),newer?"later":old.name);
    assert.deepEqual(v.data.projects.filter(x=>x.root===old.root).map(x=>x.id),newer?["unrelated"]:[]);
    v.beforeResponse=null;
    await click("project-host");
    await click("host-save");
    await click("host-confirm");
    const saved=calls.filter(x=>x.method==="project.host");
    assert.equal(saved.length,2);
    assert.equal(saved[1].p.root,nextRoot);
    assert.equal(saved[1].p.revision,old.revision+(newer?2:1));
  }
});

test("environment delete while disconnected blocks reverse replication and resends only the confirmed deletion after reopen",async()=>{
  const {v,peer,calls}=hostFixture();
  const first=await settingsFixture(v);
  await first.click("project-host");
  await first.click("host-link-0");
  await first.click("host-confirm");
  await first.click("project-env");
  await first.declare("X");
  const original=peer.backend[0].declarationIds.X;
  assert.match(original,/^[0-9a-f]{32}$/);
  peer.offline=true;
  await first.click("env-forget-0");
  await first.click("env-confirm");
  assert.match(v.projectDraft.environment.warning,/host-right/);
  assert.equal(v.backend[0].config.secretDeclarations.X,undefined);
  assert.equal(peer.backend[0].declarationIds.X,original);
  peer.offline=false;
  const second=await settingsFixture(peer);
  await second.click("project-env");
  await second.declare("Y");
  assert.match(peer.projectDraft.environment.warning,/host-local.*X.*競合/);
  assert.equal(v.backend[0].config.secretDeclarations.X,undefined);
  assert.ok(peer.backend[0].config.secretDeclarations.Y);
  first.open();
  await first.click("project-host");
  await first.click("host-sync");
  await first.click("host-confirm");
  assert.equal(peer.backend[0].config.secretDeclarations.X,undefined);
  assert.ok(peer.backend[0].config.secretDeclarations.Y);
  const retry=calls.filter(x=>x.p.action==="sync").at(-1);
  assert.equal(retry.env,"right");
  assert.deepEqual(retry.p.removedDeclarations,{X:{id:original,previous:{stage:"runtime",required:true}}});
  assert.ok(!retry.p.removedDeclarations.X.targets);
  second.open();
  await second.click("project-host");
  await second.click("host-sync");
  await second.click("host-confirm");
  assert.deepEqual(Object.keys(v.backend[0].config.secretDeclarations),["Y"]);
});

test("an uncolored save opens host settings and a color picked during save remains a draft", async()=>{
  const {v}=hostFixture();
  const {click}=await settingsFixture(v);
  assert.equal(v.data.projects[0].badgeColor,undefined);
  await click("save-project");
  assert.equal(v.data.projects[0].badgeColor,null);
  await click("project-host");
  assert.ok(v.projectDraft.hostSetup?.hosts);
  await click("host-back");
  v.holdSave=true;
  await click("save-project");
  await click("badge-1");
  v.finishSave();
  await click("project-host");
  assert.equal(v.projectDraft.hostSetup,null);
  assert.match(v.projectDraft.note,/先に変更/);
  assert.equal(v.projectDraft.color,"#e06a8a");
  assert.equal(v.data.projects[0].badgeColor,null);
  v.holdSave=false;
  await click("save-project");
  await click("project-host");
  assert.ok(v.projectDraft.hostSetup?.hosts);
  assert.equal(v.data.projects[0].badgeColor,"#e06a8a");
});

test("host settings confirm a secondary member kind with its own ID and preserve other Git choices", async()=>{
  const {v,calls}=hostFixture();
  const p=v.data.projects[0];
  Object.assign(p.members[0],{git:true,baseBranch:"stable",defaultRemote:"origin"});
  p.members.push({id:"linked",name:"linked",path:"/second",git:false});
  const initial=structuredClone(p.members[0]);
  const {click,open}=await settingsFixture(v);
  await click("project-host");
  await click("host-member-1");
  assert.equal(calls.filter(x=>x.method==="project.host").length,0);
  await click("host-confirm");
  assert.deepEqual(calls.find(x=>x.method==="project.host").p,{
    expectedEnvironment:"local",expectedRoot:"/db-local",expectedProject:p.id,root:p.root,revision:p.revision,
    action:"memberKind",memberId:"linked",memberPath:"/second",kind:"git"
  });
  v.projectDraft.name.set_value("renamed");
  await click("save-project");
  open();
  assert.equal(v.projectDraft.name.value(),"renamed");
  assert.equal(v.projectDraft.baseline.members[1].id,"linked");
  assert.equal(v.projectDraft.baseline.members[1].git,true);
  assert.deepEqual(v.projectDraft.baseline.members[0],initial);
});

test("a newer project snapshot retains both partial sync and unpair warnings", async()=>{
  const {v,peer,failed}=hostFixture();
  Object.assign(v.data.projects[0],{sharedProjectId:"common",projectPeers:{right:"same",busy:"same"},
    config:{secretDeclarations:{PORTABLE:{stage:"runtime",required:true}}}});
  for (const other of [peer,failed]) Object.assign(other.data.projects[0],
    {sharedProjectId:"common",projectPeers:{local:"same"}});
  const {click,render}=await settingsFixture(v);
  const notify=(row,name)=>{
    const current={...row,name,revision:row.revision+1};
    v.backend=[current];
    v.data.projects=[current];
  };
  peer.beforeResponse=()=>notify(v.data.projects[0],"updated during sync");
  await click("project-host");
  await click("host-sync");
  await click("host-confirm");
  assert.equal(v.projectDraft.name.value(),"updated during sync");
  assert.ok(peer.backend[0].config.secretDeclarations.PORTABLE);
  assert.match(render(),/宣言を共有できなかった実行先　host-busy/);
  assert.match(render(),/最新/);
  assert.match(v.projectDraft.note,/最新/);
  v.beforeResponse=record=>notify(record,"updated during unlink");
  await click("project-host");
  await click("host-unlink-1");
  await click("host-confirm");
  assert.equal(v.projectDraft.name.value(),"updated during unlink");
  assert.match(v.projectDraft.note,/相手側/);
  assert.match(v.projectDraft.note,/最新/);
  assert.deepEqual(v.projectDraft.baseline.projectPeers,{right:"same"});
});

test("three paired hosts refuse a deleted generation on the origin and recipient without extending delete rights",async()=>{
  const {v,peer,mismatch:third,calls}=hostFixture();
  v.fleet.panels=[v,peer,third];
  const a=await settingsFixture(v), b=await settingsFixture(peer), c=await settingsFixture(third);
  const perform=async (form,action)=>{
    form.open();
    await form.click("project-host");
    await form.click(action);
    await form.click("host-confirm");
  };
  await perform(a,"host-link-0"); // A with B
  await perform(a,"host-link-0"); // A with C
  await perform(b,"host-link-0"); // B with C
  assert.deepEqual(peer.backend[0].projectPeers,{local:"same",other:"same"});
  assert.deepEqual(third.backend[0].projectPeers,{local:"same",right:"same"});
  a.open();
  await a.click("project-env");
  await a.declare("X");
  const original=v.backend[0].declarationIds.X;
  assert.equal(peer.backend[0].declarationIds.X,original);
  assert.equal(third.backend[0].declarationIds.X,original);
  third.offline=true;
  await a.click("env-forget-0");
  await a.click("env-confirm");
  assert.match(v.projectDraft.environment.warning,/host-other/);
  assert.deepEqual(peer.backend[0].retiredDeclarationIds.X,[original]);
  assert.equal(peer.backend[0].removedDeclarations?.X,undefined);
  third.offline=false;
  calls.length=0;
  c.open();
  await c.click("project-env");
  await c.declare("Y");
  assert.match(third.projectDraft.environment.warning,/host-local.*競合/);
  assert.match(third.projectDraft.environment.warning,/host-right.*競合/);
  assert.equal(calls.filter(x=>x.p.action==="sync").length,0);
  await perform(b,"host-sync");
  assert.ok(calls.filter(x=>x.p.action==="sync").every(x=>!x.p.removedDeclarations));
  assert.equal(third.backend[0].declarationIds.X,original);
  for (const host of [v,peer]) assert.equal(host.backend[0].config.secretDeclarations.X,undefined);
  await perform(a,"host-sync");
  assert.equal(third.backend[0].config.secretDeclarations.X,undefined);
  assert.ok(third.backend[0].config.secretDeclarations.Y);
  await perform(a,"host-unlink-0");
  await perform(a,"host-unlink-0");
  await perform(b,"host-unlink-0");
  for (const host of [v,peer,third]) assert.equal(host.backend[0].sharedProjectId,undefined);
  c.open();
  await c.click("project-env");
  await c.declare("X");
  const fresh=third.backend[0].declarationIds.X;
  assert.notEqual(fresh,original);
  await perform(c,"host-link-0");
  assert.equal(v.backend[0].declarationIds.X,fresh);
  assert.deepEqual(v.backend[0].retiredDeclarationIds.X,[original]);
});

function newerProject(panel,row) {
  const latest={...row,revision:row.revision+1,name:"newer from another window"};
  panel.backend=[latest];
  panel.data.projects=[latest];
}

for (const remove of [false,true]) for (const beforeLocal of [false,true]) {
  test("render automatic "+(remove?"removal":"declaration")+" warnings through reload when notified during "+
    (beforeLocal?"local save":"peer write"),async()=>{
    const {v,peer,failed,calls}=hostFixture();
    const id="1".repeat(32);
    for (const panel of [v,peer,failed]) Object.assign(panel.data.projects[0],{
      sharedProjectId:"common",projectPeers:panel===v?{right:"same",busy:"same"}:{local:"same"},
      config:{secretDeclarations:remove?{X:{stage:"runtime",required:true}}:{}},declarationIds:remove?{X:id}:{}});
    const unchanged=structuredClone(failed.data.projects[0]);
    const {click,declare,render,open}=await settingsFixture(v);
    await click("project-env");
    if (beforeLocal) v.beforeResponse=saved=>newerProject(v,saved);
    else peer.beforeResponse=()=>newerProject(v,v.backend[0]);
    v.projectDraft.instructions.set_value("LOCAL.md");
    if (remove) {
      await click("env-forget-0");
      await click("env-confirm");
    } else await declare("X");
    const warning=beforeLocal?/未送信先.*host-right.*host-busy/:/共有できなかった実行先.*host-busy/;
    assert.match(render(),warning);
    assert.doesNotMatch(render(),beforeLocal?/共有できなかった実行先/:/host-right/);
    assert.equal(v.data.projects[0].name,"newer from another window");
    assert.equal(!!v.backend[0].config.secretDeclarations.X,!remove);
    assert.deepEqual(calls.filter(c=>c.p.action==="sync").map(c=>c.env),beforeLocal?[]:["right","busy"]);
    assert.equal(!!(peer.backend || peer.data.projects)[0].config.secretDeclarations.X,beforeLocal?remove:!remove);
    assert.deepEqual((failed.backend || failed.data.projects)[0],unchanged);
    await click("reload-project");
    assert.match(render(),warning);
    assert.equal(v.projectDraft.name.value(),"newer from another window");
    assert.equal(v.projectDraft.instructions.value(),"LOCAL.md");
    open();
    assert.match(render(),warning);
    v.backend=[{...v.backend[0],id:"replacement"}];
    open();
    assert.doesNotMatch(render(),warning);
  });
}

test("render an incomplete link only on the matching host, storage and project after a newer notification",async()=>{
  const {v,peer,calls}=hostFixture();
  const {click,render,open}=await settingsFixture(v);
  await click("project-host");
  await click("host-link-0");
  peer.beforeResponse=()=>newerProject(v,v.data.projects[0]);
  await click("host-confirm");
  const warning=/host-right にだけ登録.*両方/;
  assert.deepEqual(peer.backend[0].projectPeers,{local:"same"});
  assert.equal(v.backend[0].projectPeers,undefined);
  assert.deepEqual(calls.filter(c=>c.method==="project.host").map(c=>[c.env,c.p.action]),
    [["right","link"],["local","link"]]);
  assert.match(render(),warning);
  await click("reload-project");
  assert.match(render(),warning);
  assert.equal(v.projectDraft.name.value(),"newer from another window");
  for (const [object,key] of [[v.host,"key"],[v.data,"root"],[v.data,"environmentId"],[v.backend[0],"id"]]) {
    const original=object[key];
    object[key]="different";
    open();
    assert.doesNotMatch(render(),warning);
    object[key]=original;
    open();
    assert.match(render(),warning);
  }
  await click("project-warning-dismiss");
  assert.doesNotMatch(render(),warning);
});

for (const remove of [false,true]) {
  test("manual retry replaces failed hosts after automatic "+(remove?"removal":"declaration")+" and survives reopening",async()=>{
    const {v,peer,failed}=hostFixture();
    for (const panel of [v,peer,failed]) Object.assign(panel.data.projects[0],{
      sharedProjectId:"common",projectPeers:panel===v?{right:"same",busy:"same"}:{local:"same"},
      config:{secretDeclarations:remove?{X:{stage:"runtime",required:true}}:{}},
      declarationIds:remove?{X:"1".repeat(32)}:{}});
    const {click,declare,render,open}=await settingsFixture(v);
    const retry=async()=>{
      await click("project-host");
      await click("host-sync");
      await click("host-confirm");
    };
    const warnings=()=>render().split("\n").filter(line=>line.includes("共有できなかった実行先"));
    await click("project-env");
    if (remove) {
      await click("env-forget-0");
      await click("env-confirm");
    } else await declare("X");
    assert.deepEqual(warnings(),["この実行先に保存しました。宣言を共有できなかった実行先　host-busy"]);
    assert.equal(!!peer.backend[0].config.secretDeclarations.X,!remove);
    assert.equal(!!failed.data.projects[0].config.secretDeclarations.X,remove);
    peer.reject=true;
    failed.reject=false;
    await retry();
    assert.equal(!!failed.backend[0].config.secretDeclarations.X,!remove);
    assert.deepEqual(warnings(),["宣言を共有できなかった実行先　host-right"]);
    assert.doesNotMatch(render(),/host-busy|宣言を共有しました/);
    open();
    assert.deepEqual(warnings(),["宣言を共有できなかった実行先　host-right"]);
    peer.reject=false;
    await retry();
    assert.deepEqual(warnings(),[]);
    assert.match(render(),/宣言を共有しました/);
    failed.reject=true;
    await click("project-env");
    await declare("Y");
    assert.doesNotMatch(render(),/宣言を共有しました/);
    assert.deepEqual(warnings(),["この実行先に保存しました。宣言を共有できなかった実行先　host-busy"]);
    failed.reject=false;
    await retry();
    open();
    assert.deepEqual(warnings(),[]);
    for (const host of [v,peer,failed]) assert.ok(host.backend[0].config.secretDeclarations.Y);
  });
}
