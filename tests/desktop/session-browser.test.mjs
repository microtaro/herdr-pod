import test from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";

// Run the real settings callbacks with native drawing replaced by button capture.
const ui = "data:text/javascript,"+encodeURIComponent(`
  export const actions=new Map();
  const attached=new WeakSet();
  export const row=()=>new Proxy({},{get:(_,key,w)=>(child)=>{
    if(attached.has(w))throw Error("Cannot modify an attached Herdr element");
    if(key==="child" && child && typeof child==="object"){
      if(attached.has(child))throw Error("Cannot attach a Herdr element twice");
      attached.add(child);
    }
    return w;
  }});
  export function button(id,label,click){actions.set(id,click);return row();}
  export {row as col,row as card,row as small,row as fill,row as title,row as clip,row as field,row as theme};
`);
const hooks=registerHooks({resolve(id,ctx,next){
  return id==="./ui.js"?{shortCircuit:true,url:ui}:next(id,ctx);
}});
const {sessionBrowser,loadSource,clearPage}=await import("../../mods/bots/session-browser.js");
const {placeBrowser,loadPlaces}=await import("../../mods/bots/place-browser.js");
const {actions,row}=await import(ui);
hooks.deregister();

function fixture(fn) {
  const f={section:"history",panels:[]}, calls=[], pending=[];
  const cx={spawn:task=>pending.push(task(cx)),notify(){},timer:{after(){}}};
  const add=(id,primary=false)=>{
    const p={ready:true,host:{name:id,primary,wsl:!primary},data:{environmentId:id,root:"/"+id},fleet:f,
      inputs:{vaultDays:{set_value(){},value:()=>"7"},vaultQuery:{value:()=>"題名"},placeFilter:{value:()=>""}},
      rpc:{async call(method,args) {
        calls.push({method,args});
        assert.equal(args.expectedRoot,p.data.root);
        assert.equal(args.expectedEnvironment,p.data.environmentId);
        if(method==="servers.projectRoutes")return [];
        return fn(method,args,p);
      }}};
    f.panels.push(p);
    return p;
  };
  const render=()=>{
    actions.clear();
    (f.section==="history"?sessionBrowser:placeBrowser)(f,row());
  };
  const finish=async()=>{while(pending.length)await pending.shift();render();};
  const press=async key=>{assert.ok(actions.has(key),key);actions.get(key)(cx);await finish();};
  return {f,add,cx,calls,render,finish,press};
}

test("disabled search reads Pod titles only, and enabling or clearing requires explicit action",async()=>{
  const x=fixture((op,p)=>{
    if(op==="aiVault.searchStatus")return {enabled:false,phase:"idle"};
    if(op==="snapshot")return {environmentId:"a",root:"/a",bots:[{id:"b",name:"Bot"}],chats:[
      {id:"one",agent:"codex",kind:"chat",bot:"b",title:"題名",preview:"secret"},
      {id:"two",agent:"codex",kind:"chat",bot:"b",title:"not a match",preview:"題名"},
      {id:"three",agent:"codex",kind:"home",bot:"b",title:"題名",room:"private"}]};
    if(op==="aiVault.setSearchEnabled")return {enabled:p.enabled,phase:"current",historyDays:p.historyDays};
    if(op==="aiVault.clearSearchIndex")return {enabled:true,phase:"current"};
    throw Error(op);
  });
  const panel=x.add("a",true);
  loadSource(panel,x.cx);
  await x.finish();
  await x.press("history-search");
  assert.deepEqual(x.f.sessionView.page.hits.map(h=>h.chatId),["one"]);
  assert.ok(!JSON.stringify(x.f.sessionView.page).includes("secret"));
  assert.deepEqual(x.calls.map(c=>c.method),["aiVault.searchStatus","snapshot"]);
  await x.press("history-0-details");
  loadSource(panel,x.cx,true);
  await x.finish();
  assert.equal(panel.sessionSource.edit,"edit");
  assert.equal(x.f.sessionView.page.hits.length,1);
  await x.press("history-0-save");
  assert.equal(x.calls.at(-1).args.historyDays,7);
  assert.equal(x.f.sessionView.page,null);
  await x.press("history-0-details");
  await x.press("history-0-erase");
  assert.equal(x.calls.at(-1).method,"aiVault.setSearchEnabled");
  await x.press("history-0-confirm");
  assert.equal(x.calls.at(-1).method,"aiVault.clearSearchIndex");
});

test("the same environment is queried once and a change discards its pending answer",async()=>{
  let reply;
  const x=fixture(op=>op==="aiVault.searchStatus"?{enabled:true,phase:"current"}:new Promise(r=>{reply=r;}));
  for(const p of [x.add("a",true),x.add("a")]) loadSource(p,x.cx);
  await x.finish();
  actions.get("history-search")(x.cx);
  assert.equal(x.calls.filter(c=>c.method==="aiVault.searchSessions").length,1);
  clearPage(x.f);
  reply({kind:"results",hits:[{title:"old"}]});
  await x.finish();
  assert.equal(x.f.sessionView.page,null);
});

test("a direct connection to an older Pod offers names only, while a permission error stays visible",async()=>{
  for(const legacy of [true,false]) {
    const x=fixture(op=>{
      if(op==="aiVault.searchStatus")throw Error(legacy?"操作を確認してください aiVault.searchStatus":"permission denied");
      if(op==="snapshot")return {environmentId:"a",root:"/a",bots:[{id:"b",name:"Bot"}],
        chats:[{id:"one",agent:"codex",kind:"home",bot:"b",title:"題名"}]};
      throw Error(op);
    });
    const panel=x.add("a",true);
    loadSource(panel,x.cx);
    await x.finish();
    if(legacy) {
      await x.press("history-search");
      assert.equal(x.f.sessionView.page.hits[0].chatId,"one");
      assert.ok(!actions.has("history-0-details"));
    } else {
      assert.match(panel.sessionSource.error,/permission denied/);
      assert.ok(!actions.has("history-search"));
    }
  }
});

test("a worktree action stays bound to the listed host, chat and removal review",async()=>{
  const w={address:"id:test",path:"/a/task",agents:[{chatId:"target"}],eligible:true,confirm:"review"};
  const x=fixture(op=>op==="worktree.activate"?{hostWindow:"requested"}:{worktrees:[w]});
  const p=x.add("a",true);
  x.f.section="places";
  loadPlaces(p,x.cx);
  await x.finish();
  await x.press("place-0-0-open-0");
  assert.deepEqual(x.calls.at(-1),{method:"worktree.activate",args:{expectedRoot:"/a",expectedEnvironment:"a",chat:"target",worktree:"id:test"}});
  await x.press("place-0-cleanup");
  assert.ok(!actions.has("place-0-0-remove"));
  await x.press("place-0-0-review");
  loadPlaces(p,x.cx,undefined,"",true);
  await x.finish();
  assert.ok(actions.has("place-0-0-remove"));
  p.data.root="/changed";
  await x.press("place-0-0-remove");
  assert.ok(x.calls.every(c=>c.method!=="worktree.rm"));
});
