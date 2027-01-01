import test from "node:test";
import assert from "node:assert/strict";
import { accountGroups, candidates, connectorSummary, linkRequest, nativeGitHub, providers } from "../../mods/bots/connector-catalog.js";

const sample = { mod: "pod-signal", name: "Signal", description: "チームへの通知" };

test("settings show one account across hosts while keeping default bot choices on their own host", () => {
  const panel = (host, userId, linked, offline = false) => ({
    host, ready: true, offline,
    data: {
      accounts: [{ userId, login: "same-name" }],
      bots: [{id: "a"}, {id: "b"}],
      links: [
        { mod: "github", userId, botId: linked, total: 2 },
        { mod: "github", userId: "other", botId: "a" },
        { mod: sample.mod, botId: "b" },
      ],
    },
  });
  const hosts = [panel("one", "42", "a"), panel("two", "42", "b"), panel("three", "43", "b"),
    panel("offline", "42", "a", true), { ready: false }];
  const groups = accountGroups(hosts);
  assert.deepEqual(groups.map(g => g.map(r => [r.panel.host, r.candidates.map(b => b.id)])),
    [[["one", ["a"]], ["two", ["b"]]], [["three", ["b"]]]]);
  assert.equal(groups[0][1].panel, hosts[1]);
});

test("host connector summary keeps unused services, missing mods and detached accounts distinct", () => {
  const all = providers([sample]);
  const summary = connectorSummary(all, [
    { mod: "github", total: 2, errors: 1 }, { mod: "github", total: 1, errors: 0 },
    { mod: "gone", total: 3, errors: 0 },
  ]);
  assert.deepEqual(summary.map(p => [p.mod, p.total, p.errors, p.registered]),
    [["github", 3, 1, true], [sample.mod, 0, 0, true], ["gone", 3, 0, false]]);
  assert.deepEqual(connectorSummary(all, []).map(p => p.total), [0, 0]);
  assert.equal(all[0].total, undefined);
});

test("a provider adds one catalog entry and cannot replace the built-in connector", () => {
  for (const value of [null, {}, 1, []]) assert.deepEqual(providers(value), [nativeGitHub]);
  const entries = providers([null, ...["../bad", "github", "bots", "pod-side", "bad.mod", "Bad"]
    .map(mod => ({ ...sample, mod })), { ...sample, command: "ignored" }, sample]);
  assert.deepEqual(entries, [nativeGitHub, sample]);
  assert.deepEqual(candidates(entries, "mod", "チーム"), [sample]);
  assert.deepEqual(candidates(entries, "builtin", "gitHUB"), [nativeGitHub]);
  assert.deepEqual(candidates(entries, "all", "POD-"), [sample]);
  assert.deepEqual(candidates(entries, "mod", "github"), []);
});

test("a setup response cannot select another bot, host, provider or arbitrary command", () => {
  const offer = { externalId: "team-12", label: "確認用", mod: "github", botId: "other",
    host: "other", token: "discarded", action: "send", body: "discarded" };
  assert.deepEqual(linkRequest("first", sample.mod, offer),
    { botId: "first", mod: sample.mod, externalId: "team-12", label: "確認用" });
  for (const extra of [{ label: " " }, { label: "a\nb" }, { label: "a".repeat(65) },
    { externalId: "../app" }, { externalId: "https://example.org/private" }, { externalId: null }])
    assert.equal(linkRequest("first", sample.mod, { ...offer, ...extra }), null);
  assert.equal(linkRequest("first", sample.mod, null), null);
});

import { appAddress, groupedRepos, installationKey, loginMessage, mcpApps, retryStep, routeChange,
  setupRecord } from "../../mods/bots/connector-catalog.js";
import { peoplePicker, peopleRows, togglePerson } from "../../mods/bots/ask-people.js";

test("catalog filters use live links only and webhook is existing-only", () => {
  const hook={mod:"webhooks",name:"Hook",description:"existing"};
  const list=[nativeGitHub,hook,...mcpApps];
  assert.equal(candidates(list,"all","hook").length,0);
  assert.deepEqual(candidates(list,"added","",[{mod:"github",enabled:0},{mod:"webhooks"}]),[hook]);
  assert.deepEqual(candidates(list,"added","GIT",[{mod:"github",enabled:1}]),[nativeGitHub]);
  assert.equal(candidates(list,"monitoring","エラー")[0].tool,"sentry");
});

test("MCP preset retry compares saved addresses and never replaces a local command", () => {
  assert.equal(new Set(mcpApps.map(a=>a.tool)).size,19);
  const app = key => mcpApps.find(a=>a.tool===key);
  for (const a of mcpApps) assert.match(appAddress(a),/^https:\/\/[^{}]+$/);
  assert.equal(appAddress(app("gitlab"),"https://GitLab.example:7443/a"),"https://gitlab.example:7443/api/v4/mcp");
  for (const invalid of ["x@host.test","bad..host","ftp://host.test","example.com:65536","host:-1","local:0"])
    assert.equal(appAddress(app("gitlab"),invalid),null);
  assert.equal(appAddress(app("intercom"),"evil.example"),null);
  assert.equal(appAddress(app("datadog"),"datadoghq.eu"),"https://mcp.datadoghq.eu/v1/mcp");
  const config={name:"stripe",remote:true,detail:appAddress(app("stripe"))};
  assert.equal(retryStep([],config.name,config.detail),"add");
  assert.equal(retryStep([config],config.name,config.detail+"/"),"existing");
  assert.equal(retryStep([config],config.name,config.detail+"/other"),"elsewhere");
  assert.equal(retryStep([{...config,remote:false}],config.name,config.detail),"elsewhere");
});

test("repository groups preserve all access and detach is scoped to a bot, owner and route", () => {
  const repo = fullName => ({fullName});
  const a={installationId:"2",accountLogin:"Acme",repositories:[repo("Acme/b"),repo("Acme/a")]};
  const b={...a,installationId:"3",accountLogin:"acme",repositories:null};
  assert.deepEqual(groupedRepos([a,a]),[{name:"Acme",repos:["Acme/b","Acme/a"]}]);
  assert.deepEqual(groupedRepos([b,a]),[{name:"acme",repos:null}]);
  assert.equal(installationKey([a]),installationKey([{...a,repositories:a.repositories.slice().reverse()}]));
  assert.notEqual(installationKey([a]),installationKey([b]));
  const link={botId:"one",mod:"github",userId:"42",installationId:"3",route:10,enabled:1};
  const links=[link,{...link,route:11,enabled:0},{...link,route:12,botId:"two"}];
  assert.deepEqual(routeChange(links,link,false),{botId:"one",source:"github",id:"3",userId:"42",
    expectedRoute:10,expectedPartial:false,on:false});
  links[1].enabled=1;
  assert.equal(routeChange(links,link,false).expectedPartial,true);
  assert.equal(routeChange(links,link,true).expectedPartial,undefined);
});

test("login wait restores only the original host and bot without credentials or callbacks", () => {
  const origin={expectedEnvironment:"original",expectedRoot:"/home/work"};
  const item={waiting:true,bot:"one",root:"/home/work",environment:"original",ticket:"ticket",
    started:20,previous:"42",workspace:"Acme"};
  const bots=[{id:"one"}];
  assert.deepEqual(setupRecord({...item,token:"discard",url:"discard",scope:"discard"},origin,bots),item);
  for(const change of [{waiting:false},{ticket:""},{root:"/other"},{environment:"foreign"},{previous:42},
    {workspace:"bad/other"},{started:1.1},{bot:"two"}])
    assert.equal(setupRecord({...item,...change},origin,bots),null);
  for(const change of [{archived:1},{shareViewer:true}])
    assert.equal(setupRecord(item,origin,[{id:"one",...change}]),null);
  for(const gh of ["missing",null,"signed-in",undefined])
    assert.doesNotMatch(loginMessage("A",{gh}),/gh auth login/);
  assert.match(loginMessage("B",{gh:"signed-out"}),/B .*gh auth login/);
});

test("requester selection excludes other owners and enforces 50 per route and 200 per bot", () => {
  const g={bot:"b",scope:{route:1},people:Array.from({length:49},(_,i)=>({userId:String(i+10),login:"u"+i})),
    state:{current:{userId:"1"},accounts:[{userId:"1"},{userId:"2"}],memberLimit:50,botMembers:{b:100},
      routes:[{bot:"b",enabled:1,id:2,members:Array(50)}]}};
  g.picking=peoplePicker(g);
  g.picking.found={userId:"2",login:"owner"};
  togglePerson(g,g.picking.found);
  assert.equal(g.picking.selected.length,0);
  g.picking.found={userId:"99",login:"next"};
  togglePerson(g,g.picking.found);
  assert.equal(peopleRows(g).total,200);
  assert(peopleRows(g).full);
  g.state.botMembers.b=0;
  assert(peopleRows(g).full);
  togglePerson(g,g.picking.found);
  assert.equal(peopleRows(g).full,false);
});

import { linkedAccounts, validRepository } from "../../mods/bots/connector-catalog.js";

test("account fallback retains installation ids only when there are no valid linked users",()=>{
  const account={userId:"1",login:"alice"}, installations=[{installationId:"4"}];
  const other={userId:"2",login:"bob",installations:["5"],defaultBotId:null};
  const state={account,installations,defaultBotId:"main",accounts:[{},null,{...other,installations:[5]}]};
  assert.deepEqual(linkedAccounts(state),[{...account,installations:["4"],defaultBotId:"main"}]);
  assert.deepEqual(linkedAccounts({...state,accounts:[other,...state.accounts]}),[other]);
  for (const value of ["bad", "x/.", "a/..", "../a","-one/abc","one/test?data","one/x/y"]) assert(!validRepository(value));
  assert(validRepository("one_org/a.b"));
});

// Keep the actual button handlers and completion callbacks. Replace only the
// native widget primitives, localStorage and the unrelated Tools dialog.
async function connectorView() {
  const {registerHooks}=await import("node:module");
  const widgets=`
    export const buttons=new Map(), memory=new Map();
    export const storage={getItem:k=>memory.get(k),setItem:(k,v)=>memory.set(k,v),removeItem:k=>memory.delete(k)};
    export const row=()=>new Proxy({},{get:(obj,key,w)=>key==="when"?(condition,f)=>condition?f(w):w:()=>w});
    export function button(id,label,click){buttons.set(id,{label,click});return row();}
    export {row as col,row as icon,row as field,row as title,row as fill,row as small,row as clip,
      row as line,row as scroll,row as theme,row as avatar,row as card,row as form};
  `;
  const mocks=new Map([
    ["herdr","export const shared=()=>null,setShared=()=>{},openOverlay=()=>{},closeOverlay=()=>{},run=()=>{},props=()=>{},layouts={};"],
    ["gpui-kit",widgets+"export {row as div};"],
    ["./project-admission.js","export const projectSettings=()=>{};"],
    ["./servers.js","export const serversPage=()=>{},refreshMachines=()=>{};"],
    ["./lan.js","export const lanPage=()=>{},loadLan=()=>{};"],
    ["./folders.js","export const beginFolder=()=>{};"],
    ["./preferences.js","export const heights=[];"],
    ["./display.js","export const appearance=()=>({}),setAppearance=()=>{};"],
    ["./remote-members.js","export const applyGroupInventory=(data,items)=>Object.assign(data,items);"],
    ["./ui.js",widgets],
    ["gpui-base","export const InputState={};"],
    ["./editor-parts.js","export const page=()=>{};"],
  ]);
  const url=code=>"data:text/javascript,"+encodeURIComponent(code);
  const githubFile=new URL("../../mods/bots/github.js",import.meta.url);
  const hooks=registerHooks({
    resolve(name,context,next){
      if (mocks.has(name)) return {shortCircuit:true,url:url(mocks.get(name))};
      return next(name,context);
    },
    load(file,context,next){
      const result=next(file,context);
      if (file!==githubFile.href) return result;
      return {...result,source:'import {storage as localStorage} from "./ui.js";\n'+result.source};
    },
  });
  try {
    const page=await import("../../mods/bots/connectors.js");
    const gh=await import(githubFile.href);
    const {modSettings}=await import("../../mods/bots/bot-settings.js");
    const {buttons,memory}=await import(url(widgets));
    memory.clear();
    const queued=[], calls=[], waits=[];
    const cx={spawn:fn=>queued.push(fn),sleep:async ms=>{
      waits.push(ms);
      if (waits.length>10) throw Error("wait did not stop");
    },notify(){}};
    const drain=async()=>{while(queued.length) await queued.shift()(cx);};
    const field=()=>{let value="";return {value:()=>value,set_value:s=>{value=s;},focus(){this.focused=true;}};};
    const bot={id:"bot",name:"Mina"};
    const data={root:"/pod",environmentId:"host",features:{github:true},bots:[bot]};
    const state={accounts:[],routes:[],current:{userId:"8",login:"owner"},installations:[],memberLimit:50};
    const responses={
      "bots.connectors.list":()=>({links:[]}),
      "bots.tools.list":()=>({bot:"bot",revision:1,own:[]}),
      "bots.github.state":()=>({value:state}),
      "bots.github.link":p=>({route:5,repo:p.repo,handle:p.handle}),
    };
    const v={active:true,data,bot,host:{name:"host",key:"remote"},width:800,height:600,mode:"home",
      key:k=>k+"-host",reload(){},dismiss(){this.mode="home";},
      rpc:{async call(name,p){calls.push([name,p]);return responses[name](p);}},
      inputs:Object.fromEntries(["ghRepo","ghHandle","ghUser","connectorSearch","connectorHost"].map(k=>[k,field()])),
      editorFocus:field(),connectorRowFocus:field(),connectorBackFocus:field()};
    const render=()=>{
      buttons.clear();
      if (v.mode==="github") gh.github(v);
      if (v.mode==="connectors") page.connectors(v,v.connectors);
      gh.githubPill(v);
      return buttons;
    };
    const click=key=>{
      const action=render().get(key);
      assert(action,"missing control "+key+" in "+v.mode+" "+JSON.stringify([...buttons.keys()]));
      action.click(cx);
    };
    const open=async()=>{page.openConnectors(v,cx,bot.id);await drain();};
    const settings=fleet=>{buttons.clear();modSettings(fleet);return buttons;};
    return {v,open,click,render,calls,cx,drain,responses,state,waits,memory,gh,settings};
  } finally {hooks.deregister();}
}

test("connector menu opens GitHub, waits for access, confirms once and returns to the same host",async()=>{
  const {v,open,click,drain,responses,calls,memory,waits}=await connectorView();
  await open();
  click("connect-add");
  assert(v.inputs.connectorSearch.focused);
  click("add-github");
  await drain();
  assert.equal(v.mode,"github");
  assert(v.connectorBackFocus.focused);
  v.inputs.ghRepo.set_value("acme/repo");
  let access=0;
  responses["bots.github.access"]=()=>++access===1?{status:"not_visible"}:
    {status:"ready",installations:[{installationId:"54",repositories:[{fullName:"acme/repo"}]}]};
  click("gh-access-wait");
  assert.equal(memory.size,1);
  click("gh-minimize");
  assert.equal(v.mode,"connectors");
  await drain();
  assert(waits.includes(3000) && waits.includes(1400));
  assert.equal(memory.size,0);
  assert.equal(v.mode,"github");
  assert.equal(v.inputs.ghRepo.value(),"acme/repo");
  assert(!calls.some(([op])=>op==="bots.github.link"));
  click("gh-save");
  click("gh-confirm-action");
  await drain();
  const sent=calls.filter(([op])=>op==="bots.github.link");
  assert.equal(sent.length,1);
  assert.equal(sent[0][1].expectedRepository,"54");
  for (const [,p] of calls) {
    assert.equal(p.expectedRoot,"/pod");
    assert.equal(p.expectedEnvironment,"host");
  }
  click("gh-done");
  await drain();
  assert.equal(v.mode,"connectors");
});

test("inactive login attempts, a foreign root and a shared view cannot mutate the original host",async()=>{
  const {v,open,click,drain,responses,calls,memory,state,render,gh,cx}=await connectorView();
  state.current=null;state.gh="signed-out";
  await open();click("connect-add");click("add-github");await drain();
  click("gh-wait");
  const saved=memory.get("github-login-host");
  assert(saved);
  click("gh-home");
  await drain();
  assert.equal(memory.size,0);
  assert(!calls.some(([op])=>op==="bots.github.local"));
  memory.set("github-login-host",saved);
  v.mode="home";
  gh.resumeGitHub(v,cx);
  assert(render().has("gh-wait-show"));
  v.data.root="/other";
  await drain();
  assert(!render().has("gh-wait-show"));
  v.data.root="/pod";v.bot.shareViewer=true;
  calls.length=0;
  responses["bots.github.state"]=p=>({value:{installations:[]}});
  await open();
  assert(!render().has("connect-add"));
  assert.equal(calls.length,1);
  assert.equal(calls[0][1].sharedBotId,"bot");
});

test("a preset whose add response was lost can be retried without duplicating the server",async()=>{
  const {open,click,drain,responses,calls,render}=await connectorView();
  await open();click("connect-add");
  const config=mcpApps.find(a=>a.tool==="notion");
  responses["bots.tools.add"]=()=>{
    responses["bots.tools.list"]=()=>({bot:"bot",revision:2,own:[{name:config.tool,detail:config.url,remote:true}]});
    responses["bots.tools.details"]=()=>({bot:"bot",revision:2,server:{url:config.url}});
    throw Error("lost response");
  };
  click("add-mcp:notion");await drain();
  click("preset-add");await drain();
  assert.equal(calls.filter(([op])=>op==="bots.tools.add").length,1);
  assert(render().has("connector-edit-tool"));
  click("connector-remove-tool");
  click("connector-detail-back");
  assert(render().has("connector-remove-tool"));
  assert(!calls.some(([op])=>op==="bots.tools.remove"));
});

test("whole organization detach is re-confirmed after another window removes the last unrelated link",async()=>{
  const {v,open,click,render,drain,responses,calls,cx}=await connectorView();
  const row=(id,repo)=>({botId:"bot",route:id,mod:"github",label:repo,installationId:String(100+id),
    enabled:1,login:"owner",userId:"8"});
  responses["bots.tools.list"]=()=>({bot:"bot",revision:1,own:[{name:"notion",remote:true,detail:"https://example.org"}]});
  const rows=[row(1,"Acme/r1"),row(2,"acme/r2"),row(3,"other/r")];
  responses["bots.connectors.list"]=()=>({links:rows.slice()});
  let rounds=0;
  responses["bots.connection.set"]=()=>{
    if (++rounds===1) {rows.pop();throw Error("changed");}
    for(const row of rows) row.enabled=0;
    return {bot:{id:"bot"}};
  };
  await open();click("remove-org-0");
  const before=render().get("detach-confirm");
  assert(v.connectors.remove.change.expectedPartial);
  before.click(cx);await drain();
  assert.equal(v.connectors.remove.change.expectedPartial,false);
  assert(v.connectors.links.some(l=>l.tool==="notion"));
  before.click(cx);await drain();
  assert.equal(rounds,1);
  click("detach-confirm");await drain();
  assert.equal(rounds,2);
  const requests=calls.filter(([op])=>op==="bots.connection.set").map(([,p])=>p);
  assert.deepEqual(requests.map(p=>p.expectedPartial),[true,false]);
  assert.deepEqual(requests[0].expectedRoutes,[{route:1,id:"101"},{route:2,id:"102"}]);
  responses["bots.github.access"]=p=>p.repo==="Acme/r1" ?
    {status:"ready",installations:[{installationId:"101"}]}:{status:"not_visible"};
  click("restore-org-0");click("detach-confirm");await drain();
  assert.equal(rounds,2);
  assert.match(v.connectors.error,/アクセス権/);
});

test("Only me and Undo require a separate confirmed save on the original route",async()=>{
  const {v,open,click,drain,responses,state,calls,render}=await connectorView();
  const member={userId:"9",login:"taro"};
  state.routes=[{id:1,repo:"org/repo",repo_id:"10",enabled:1,owner:"8",bot:"bot",bot_revision:3,handle:"mina",
    auto_run:0,auto_post:0,members:[member]}];
  responses["bots.connectors.list"]=()=>({links:[{botId:"bot",route:1,mod:"github",label:"org/repo",
    installationId:"10",enabled:1,login:"owner",userId:"8"}]});
  responses["bots.github.link"]=p=>({route:1,members:p.addMembers || p.members});
  await open();click("open-github-1");await drain();
  click("gh-only-me");click("gh-confirm-action");await drain();
  assert.match(render().get("gh-undo").label,/@taro/);
  click("gh-undo");click("gh-cancel");
  assert.deepEqual(v.github.people,[]);
  click("gh-undo");click("gh-confirm-action");await drain();
  assert.deepEqual(v.github.people,[member]);
  const writes=calls.filter(([op])=>op==="bots.github.link").map(([,p])=>p);
  assert.equal(writes.length,2);
  assert.deepEqual(writes[0].members,[]);
  assert.deepEqual(writes[1].expectedRoute.members,[]);
  assert.equal(writes[1].expectedRevision,3);
  assert.deepEqual(writes[1].addMembers,[member]);
  assert.equal(writes[1].undo,true);
  click("gh-only-me");click("gh-confirm-action");await drain();
  click("gh-undo");
  const added={userId:"21",login:"added"};
  responses["bots.github.link"]=()=>{state.routes[0].members=[added];throw Error("changed");};
  click("gh-confirm-action");await drain();
  assert.deepEqual(v.github.people,[added]);
  assert(!render().has("gh-undo"));
  click("gh-home");await drain();
  assert(v.connectorRowFocus.focused);
});

test("workspace capacity shares the same numerical IDs across repositories without granting access",()=>{
  const g={bot:"one",scope:{route:2},people:[],state:{memberLimit:50,current:{userId:"1"},
    routes:[{repo:"org/first",bot:"one",enabled:1,id:1,
      members:Array.from({length:50},(_,i)=>({userId:String(i+20)}))}]}};
  g.picking={...peoplePicker(g),workspace:"org",found:{userId:"100",login:"other"}};
  togglePerson(g,g.picking.found);
  assert.deepEqual(g.picking.selected,[]);
  g.picking.found={userId:"25",login:"same"};
  togglePerson(g,g.picking.found);
  assert.equal(peopleRows(g).workspace,50);
  assert.equal(g.picking.selected.length,1);
  assert.deepEqual(g.people,[]);
});


test("an organization is split by repository owner before rendering",()=>{
  const row=(id,owner="Org")=>({accountLogin:owner,installationId:id,repositories:[{fullName:owner+"/r"+id}]});
  const accounts=linkedAccounts({accounts:[{userId:"1",login:"a",installations:["8","9"],defaultBotId:null},
    {userId:"-9",login:"bad",installations:["10"],defaultBotId:null},
    {userId:"2",login:"b",installations:["10"],defaultBotId:null}]});
  for (const list of [[row("8"),row("10"),row("9","org")],[row("10"),row("8"),row("9","org")]]) {
    const result=groupedRepos(list,accounts);
    assert.equal(result.length,2);
    assert.deepEqual(result.find(g=>g.account.login==="a").repos,["Org/r8","org/r9"]);
    assert.deepEqual(result.find(g=>g.account.login==="b").repos,["Org/r10"]);
    list[0].repositories=null;
    assert.equal(groupedRepos(list,accounts)[0].repos,null);
  }
});

test("an access wait survives ten minutes, keeps its comparison and respects navigation",async()=>{
  for (const move of [false,true]) {
    const {v,cx,gh,drain,responses,memory,waits}=await connectorView();
    const ticket={waiting:true,bot:"bot",root:"/pod",environment:"host",ticket:"t",
      started:Date.now()-660000,previous:"8",workspace:"Org",repo:"Org/r",before:[]};
    memory.set("github-login-host",JSON.stringify(ticket));
    let n=0;
    responses["bots.github.access"]=()=>++n===1?{status:"not_visible"}:
      {status:"ready",installations:[{installationId:"123",repositories:[{fullName:"Org/r"}]}]};
    const sleep=cx.sleep;
    cx.sleep=async ms=>{if (move && ms===1400) v.mode="edit";await sleep(ms);};
    gh.resumeGitHub(v,cx);await drain();
    assert(waits.includes(30000) && waits.includes(1400));
    assert.equal(v.mode,move?"edit":"github");
    if (!move) assert.equal(v.github.scope.newAccess,true);
  }
});

test("restored login reopens the original requester list only for the same account and route",async()=>{
  for (const stale of [false,true]) {
    const {v,cx,gh,drain,responses,state,memory,calls,click}=await connectorView();
    const route={id:1,repo:"Org/r",repo_id:"10",enabled:1,owner:"8",bot:"bot",bot_revision:3,
      handle:"mina",auto_run:0,auto_post:0,members:[]};
    state.routes=[route];state.current=null;state.gh="signed-out";
    gh.openGitHub(v,cx,"connect","bot",{route:1,owner:"8",repoId:"10",requesterOnly:true,back:()=>{}});
    await drain();
    click("gh-wait");
    const stored=JSON.parse(memory.get("github-login-host"));
    assert.equal(stored.route,1);
    assert.equal(stored.savedRepoId,"10");
    assert.equal(stored.owner,"8");
    assert.equal(stored.requesterOnly,true);
    assert(!stored.scope && !stored.handle && !stored.members);
    v.githubWait=null;
    v.mode="home";v.github=null;
    state.current={userId:"8",login:"owner"};
    const notices=[];
    if(stale) {
      route.repo_id="11";
      cx.notify=()=>notices.push([gh.githubPill(v),v.error]);
    }
    responses["bots.github.local"]=()=>({gh:"signed-in"});
    gh.resumeGitHub(v,cx);await drain();
    if(stale) {
      assert.equal(v.mode,"home");
      assert.match(v.error,/選び直し/);
      assert.deepEqual(notices,[[null,v.error]]);
      assert.equal(memory.size,0);
    } else {
      assert.equal(v.github.scope.route,1);
      assert(v.github.picking);
      assert.equal(v.inputs.ghRepo.value(),"Org/r");
    }
    assert(!calls.some(([op])=>op==="bots.github.link"));
  }
});

test("a changed owner during an access wait clears the pill before repaint",async()=>{
  const {v,cx,gh,drain,responses,state,memory,calls}=await connectorView();
  const ticket={waiting:true,bot:"bot",root:"/pod",environment:"host",ticket:"t",
    started:Date.now(),previous:"8",workspace:"Org",repo:"Org/r",before:[]};
  memory.set("github-login-host",JSON.stringify(ticket));
  state.current={userId:"9",login:"other"};
  responses["bots.github.access"]=()=>{throw Error("changed");};
  const notices=[];
  cx.notify=()=>notices.push([gh.githubPill(v),v.error]);
  gh.resumeGitHub(v,cx);
  assert(gh.githubPill(v));
  await drain();
  assert.match(v.error,/選び直し/);
  assert.deepEqual(notices,[[null,v.error]]);
  assert.equal(memory.size,0);
  assert.deepEqual(calls.map(([op])=>op),["bots.github.access","bots.github.state"]);
});

test("forget requires fresh confirmation after a repository is restored then disabled again",async()=>{
  const {open,click,drain,responses,calls,render,cx}=await connectorView();
  let revision=2;
  responses["bots.connectors.list"]=()=>({links:[{botId:"bot",mod:"github",route:7,userId:"8",
    installationId:"12",label:"org/r",enabled:0,disabledRevision:revision}]});
  responses["bots.github.remove"]=(p)=>{
    if (p.disabledRevision!==revision) throw Error("changed");
    return {ok:true};
  };
  await open();click("forget-7");click("connect-back");await drain();
  assert(!calls.some(([op])=>op==="bots.github.remove"));
  click("forget-7");
  const old=render().get("detach-confirm");
  revision=4;
  old.click(cx);await drain();
  assert(!render().has("detach-confirm"));
  old.click(cx);await drain();
  click("forget-7");click("detach-confirm");await drain();
  assert.deepEqual(calls.filter(([op])=>op==="bots.github.remove").map(([,p])=>p),
    [2,4].map(disabledRevision=>({botId:"bot",userId:"8",route:7,repoId:"12",
      disabledOnly:true,disabledRevision,expectedRoot:"/pod",expectedEnvironment:"host"})));
});

test("MCP URL mismatch requires reopening, showing login failure, timeout and retry on that link",async()=>{
  const {v,open,click,render,drain,responses,cx}=await connectorView();
  const own=[{name:"notion",remote:true,detail:"https://other.example",codexLogin:true}];
  await open();click("connect-add");
  responses["bots.tools.list"]=()=>({bot:"bot",revision:1,own});
  responses["bots.tools.details"]=()=>({bot:"bot",revision:1,server:{url:own[0].detail}});
  click("add-mcp:notion");await drain();
  if (render().has("preset-add")) {click("preset-add");await drain();}
  assert(!render().has("connector-auth"));
  assert.match(v.connectors.notice,/同名/);
  click("open-mcp:notion-notion");
  responses["bots.tools.connect"]=()=>{throw Error("failed login");};
  click("connector-auth");await drain();
  assert.match(v.connectors.detail.authResult,/failed login/);
  const attempt={bot:"bot",revision:1,attemptId:"a",authorizationUrl:"https://other.example/login"};
  responses["bots.tools.connect"]=()=>attempt;
  responses["bots.tools.cancelLogin"]=()=>({});
  responses["bots.tools.loginStatus"]=()=>({...attempt,status:"pending"});
  cx.sleep=async()=>{};
  click("connector-auth");await drain();
  assert.match(v.connectors.detail.authResult,/時間/);
  responses["bots.tools.loginStatus"]=()=>({...attempt,status:"done"});
  click("connector-auth");await drain();
  assert.match(v.connectors.detail.authResult,/接続済み/);
  assert.equal(v.checkResult,undefined);
});


async function accountView() {
  const view=await connectorView();
  const {v,responses}=view;
  v.ready=true;
  v.data.accounts=[{userId:"8",login:"owner",defaultBotId:"bot"}];
  v.data.links=[{mod:"github",userId:"8",botId:"bot",total:1,errors:0}];
  v.data.connectionRevisions={"8":"snapshot"};
  const fleet={panels:[v],section:"github",folded:new Set(["github-host-0"])};
  const requests=[];
  v.request=(c,op,p,cb)=>{requests.push([op,p]);cb({ok:true},c);};
  responses["bots.connectors.inventory"]=()=>({...v.data,connectionRevisions:{"8":"fresh"}});
  return {...view,requests,fleet};
}

test("reconnect refreshes both views without unlinking, including after a failed check",async()=>{
  const {v,calls,requests,cx,settings,drain,responses,fleet}=await accountView();
  const inventory=responses["bots.connectors.inventory"];
  responses["bots.connectors.inventory"]=()=>{throw Error("failed inventory");};
  settings(fleet).get("reconnect-0-0").click(cx);
  assert(!settings(fleet).has("confirm-unlink"));
  await drain();
  assert.match(fleet.reconnect.error,/failed inventory/);
  assert.equal(v.data.connectionRevisions["8"],"snapshot");
  responses["bots.connectors.inventory"]=inventory;
  settings(fleet).get("reconnect-verify").click(cx);
  await drain();
  assert.equal(v.data.connectionRevisions["8"],"fresh");
  assert.equal(v.data.accounts[0].defaultBotId,"bot");
  assert.equal(fleet.reconnect.user.userId,"8");
  assert.deepEqual(calls.map(([op])=>op),["bots.github.state","bots.connectors.inventory",
    "bots.github.state","bots.connectors.inventory"]);
  assert.equal(calls[0][1].expectedEnvironment,"host");
  settings(fleet).get("reconnect-done").click(cx);
  assert(!fleet.reconnect);
  assert.deepEqual(requests,[]);
});

test("a different login may add a repository, no old route is deleted or transferred",async()=>{
  const {v,calls,requests,cx,settings,drain,state,fleet}=await accountView();
  state.current={userId:"9",login:"other"};
  settings(fleet).get("reconnect-0-0").click(cx);
  await drain();
  assert(!settings(fleet).has("reconnect-done"));
  const stale=settings(fleet).get("reconnect-bot-bot");
  settings(fleet).get("reconnect-cancel").click(cx);
  stale.click(cx);
  assert.equal(v.mode,"home");
  settings(fleet).get("reconnect-0-0").click(cx);
  await drain();
  settings(fleet).get("reconnect-bot-bot").click(cx);
  state.current={userId:"10",login:"third"};
  await drain();
  assert.match(v.github.error,/アカウントが変わりました/);
  assert(!v.github.state);
  assert.equal(v.data.links[0].userId,"8");
  assert(!calls.some(([op])=>op.includes("unlink") || op.endsWith(".link")));
  assert.deepEqual(requests,[]);
});

test("a retry or host switch rejects stale sign-in and inventory results",async()=>{
  const {v,calls,requests,cx,settings,drain,responses,fleet}=await accountView();
  settings(fleet).get("reconnect-0-0").click(cx);
  settings(fleet).get("reconnect-verify").click(cx);
  responses["bots.github.state"]=()=>({value:{current:null}});
  await drain();
  assert.equal(calls.length,1);
  assert(!settings(fleet).has("reconnect-bot-bot"));
  responses["bots.github.state"]=()=>({value:{current:{userId:"8",login:"owner"}}});
  responses["bots.connectors.inventory"]=()=>({...v.data,root:"/other"});
  settings(fleet).get("reconnect-verify").click(cx);
  await drain();
  assert.match(fleet.reconnect.error,/実行先/);
  assert.equal(v.data.root,"/pod");
  settings(fleet).get("reconnect-verify").click(cx);
  v.rpc={};
  await drain();
  assert(!settings(fleet).has("reconnect-bot-bot"));
  assert.deepEqual(requests,[]);
});

test("only explicitly confirmed unlink sends the captured account revision once",async()=>{
  const {v,requests,cx,settings,fleet}=await accountView();
  settings(fleet).get("unlink-0-0").click(cx);
  const old=settings(fleet).get("confirm-unlink");
  v.data.connectionRevisions["8"]="changed";
  old.click(cx);old.click(cx);
  assert.equal(requests.length,1);
  assert.equal(requests[0][0],"bots.links.unlink");
  assert.equal(requests[0][1].userId,"8");
  assert.equal(requests[0][1].connectionRevision,"snapshot");
  assert.equal(requests[0][1].expectedEnvironment,"host");
  assert.equal(fleet.unlink,null);
});

test("superseded or expired sign-in waits cannot complete or delete a newer ticket",async()=>{
  const {v,cx,gh,drain,responses,memory}=await connectorView();
  const key="github-login-host";
  const ticket={waiting:true,bot:"bot",root:"/pod",environment:"host",ticket:"old",
    started:Date.now(),previous:null,workspace:""};
  const newer=JSON.stringify({...ticket,ticket:"new"});
  memory.set(key,JSON.stringify(ticket));
  responses["bots.github.local"]=()=>{memory.set(key,newer);return {gh:"signed-in"};};
  gh.resumeGitHub(v,cx);await drain();
  assert.equal(v.mode,"home");
  assert.equal(memory.get(key),newer);
  assert(!v.githubWait);
  memory.set(key,JSON.stringify({...ticket,started:Date.now()-600001}));
  gh.resumeGitHub(v,cx);await drain();
  assert(!memory.has(key));
  assert.match(v.error,/時間/);
});
