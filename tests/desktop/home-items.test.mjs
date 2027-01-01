import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";
import { GroupTranscripts } from "../../mods/bots/model.js";
import { itemFilter, itemQuery, itemReadTarget, visibleItems } from "../../mods/bots/item-list.js";
import { guardedTab } from "../../mods/bots/profile.js";

// Use Panel.reload, the list, its real buttons and the same filter state as the
// keyboard. Native elements record their children. No transport is opened.
async function loadHome() {
  const base = new URL("../../mods/bots/",import.meta.url);
  const native = `
    export const theme = () => ({}), Input = {new:()=>div().id("input")}, Textarea = Input;
    export const focused = () => null, window = () => null;
    export function div() {
      return new Proxy({ nodes:[], key:null, click:undefined, hint:null,
        id(key) {this.key=key;return this;},
        child(node) {this.nodes.push(node);return this;},
        tooltip(text) {this.hint=text;return this;},
        when(on,fn) {return on ? fn(this) : this;},
        on_click(fn) {this.click=cx=>fn({},cx);return this;},
      }, {get:(target,name,self)=>name in target ? target[name] : ()=>self});
    }
    export {div as image, div as svg, div as h_flex, div as v_flex};
  `;
  const stub = "data:text/javascript,"+encodeURIComponent(native);
  const files = new Map([
    ["main.js", [["./item-list.js","./sidebar-reveal.js"], `
      class View {}
      const noop=()=>{}, sidebarIntent="bots.sidebarIntent", shared=()=>null, setShared=noop, kept=noop, remember=()=>"[]", embedded=()=>true,
        panelClosed=()=>false, replacementHome=noop, syncPostFocus=noop, refreshHistory=noop,
        resumeGitHub=noop, armSchedule=noop, groupTurnScope=noop, enteredHome=noop,
        focused=()=>null, props=()=>({pane:1}), profileOrigin=()=>null,
        runScheduled=noop, receiveRows=noop, refreshQueueFocus=noop;
      export {Panel};
    `]],
    ["work.js", [["gpui-kit","herdr","./ui.js","./model.js","./item-actions.js","./item-list.js"], `
      const rightFrame=(_,body)=>body, chatList=()=>div().id("chats"),
        projectHome=(_,body)=>body.child("project"), jobRows=(_,body)=>body.child("jobs"),
        lookSuggestions=(_,body)=>body.child("suggestions");
    `]],
    ["item-actions.js", [["./ui.js","./item-list.js","./model.js","./profile.js"],""]],
  ]);
  const hooks = registerHooks({
    resolve(name,context,next) {
      if (["herdr","gpui-base","gpui-kit"].includes(name)) return {shortCircuit:true,url:stub};
      return next(name,context);
    },
    load(url,context,next) {
      const loaded=next(url,context);
      const spec=files.get(url.slice(base.href.length));
      if (!spec || !url.startsWith(base.href)) return loaded;
      const source=loaded.source.toString().replace(/^import \{[^}]*\} from "([^"]+)";$/gm,
        (line,name)=>spec[0].includes(name) ? line : "");
      return {...loaded,source:spec[1]+"\n"+source};
    },
  });
  try {
    const {Panel}=await import(new URL("main.js",base));
    const {work}=await import(new URL("work.js",base));
    const {itemListKey}=await import(new URL("item-actions.js",base));
    return {Panel,work,itemListKey};
  } finally {hooks.deregister();}
}

const {Panel,work,itemListKey}=await loadHome();
const flatten=node=>typeof node==="string" ? [node] : [node,...node.nodes.flatMap(flatten)];
const at=(rows,key)=>rows.find(n=>n.key===key);
const tail=rows=>rows.filter(n=>["project","jobs","suggestions"].includes(n));
const ordinary=["project","jobs","suggestions"];
function home() {
  const calls=[], jobs=[];
  const cx={spawn:fn=>jobs.push(()=>fn(cx)),notify(){},stop_propagation(){}};
  const filter={text:"",value(){return this.text;},set_value(s){this.text=s;},focus(){this.focused=true;}};
  const item={bot:"b",id:1,uid:"i1",chat:"c",title:"Café",state:"working",updated:1};
  const data={environmentId:"one",root:"/pod",revision:"r1",bots:[{id:"b",name:"Rin",emoji:"🌱"}],
    chats:[{id:"c",bot:"b",kind:"home",title:"Main"},{id:"other",bot:"b",kind:"chat",title:"Other"}],
    items:[item],rooms:[],jobs:[],approvals:[],runs:[],questions:[],messages:[]};
  const noop=()=>{};
  const v=Object.assign(Object.create(Panel.prototype),{
    host:{key:"ubuntu",name:"Ubuntu"},fleet:{},cid:"c",mode:"home",ready:true,data,
    seq:0,error:"",panel:2,right:300,width:920,height:650,terms:[],inputs:{filter},
    itemFilters:new Map(),itemSelection:new Set(),foldItems:{},openedItemGroups:new Set(),
    itemSearchFocus:{focus:()=>{filter.focused=false;}},sidebarChatFocus:new Map(),
    transcripts:new GroupTranscripts(),readGroupReplies:async s=>s,readSidebarFolds:noop,
    publishSidebarWindow:noop,restoreDraft:noop,restoreItem:()=>false,armWorkerClock:noop,itemsShown:noop,
    answers:{},itemSkipped:new Set(),questionFocus:new Map(),alternatives:new Map(),prompts:{},
    groupAnswers:{prune:noop},rememberSidebarVisit:noop,
    rpc:{session:{},async call(method,p){calls.push({method,p});return v.reply();}},
    reply:()=>{throw Error("読込失敗");},
  });
  v.fleet.active=v;
  const render=()=>flatten(work(v,cx));
  const click=key=>at(render(),key).click(cx);
  const fail=async()=>{v.reload(cx);await jobs.shift()();};
  return {v,cx,jobs,calls,filter,render,click,fail};
}

test("an open blank search keeps the Home sections, clearing and returning from Chats restore the rows",()=>{
  const {v,cx,filter,render,click}=home();
  assert.deepEqual(tail(render()),ordinary);
  click("search-items");
  assert.equal(filter.focused,true);
  assert.ok(at(render(),"input"));
  assert.equal(at(render(),"clear-filter"),undefined);
  for (const input of ["","   ","\u0301"]) {
    filter.set_value(input);
    assert.deepEqual(tail(render()),ordinary);
    assert.ok(at(render(),"item-row-i1"));
  }
  filter.set_value("cafe");
  assert.deepEqual(tail(render()),[]);
  assert.ok(at(render(),"item-row-i1"));
  filter.set_value("missing");
  assert.equal(at(render(),"item-row-i1"),undefined);
  assert.deepEqual(tail(render()),[]);
  click("clear-item-search");
  assert.deepEqual(tail(render()),ordinary);
  assert.ok(v.searchItems && filter.focused);
  filter.set_value("missing");
  click("clear-filter");
  assert.deepEqual(tail(render()),ordinary);
  filter.set_value("x");
  itemListKey(v,{keystroke:"escape"},cx);
  assert.equal(filter.focused,false);
  assert.equal(filter.value(),"");
  click("search-items");
  filter.set_value("missing");
  for (const tab of ["chats","home"]) guardedTab(v,cx,tab,(_,c,accept)=>accept(c));
  assert.equal(v.searchItems,false);
  assert.equal(filter.value(),"");
  filter.set_value("hidden");
  assert.equal(itemQuery(v),"");
  assert.equal(visibleItems(v).length,1);
  assert.deepEqual(tail(render()),ordinary);
});

test("the active chat scopes search, removable filters precede the warning and survive zero matches",async()=>{
  const {v,click,filter,fail,render}=home();
  click("filter-items");
  click("filter-needs");
  click("filter-items");
  assert.ok(at(render(),"search-items"));
  click("search-items");
  filter.set_value("missing");
  await fail();
  const rows=render();
  const ids=rows.map(r=>r.key || r);
  const expected=["input","remove-filter-needs","items-read-failed","一致する項目はありません。"];
  const indices=expected.map(id=>ids.indexOf(id));
  assert.ok(indices.every((n,i)=>n>=0 && (!i || n>indices[i-1])));
  click("remove-filter-needs");
  assert.ok(at(render(),"retry-items"));
  click("filter-items");
  click("filter-other");
  assert.equal(at(render(),"retry-items"),undefined);
  assert.equal(at(render(),"filter-items"),undefined);
  click("search-items");
  assert.equal(at(render(),"search-items"),undefined);
  click("remove-filter-chat-other");
  assert.ok(at(render(),"filter-items"));
  assert.ok(at(render(),"retry-items"));
});

test("failed bot and chat reads keep independent retry buttons until their own successful response",async()=>{
  const {v,cx,click,render,fail,jobs}=home();
  await fail();
  const whole=at(render(),"retry-items").click;
  click("filter-items");
  click("filter-other");
  assert.equal(at(render(),"items-read-failed"),undefined);
  v.reply=()=>{throw Error("会話の更新に失敗");};
  await fail();
  const reason=()=>flatten(at(render(),"items-read-failed")).find(n=>n.hint)?.hint;
  assert.equal(reason(),"Error: 会話の更新に失敗");
  const scoped=at(render(),"retry-items").click;
  whole(cx);
  assert.equal(jobs.length,0);
  click("remove-filter-chat-other");
  assert.ok(at(render(),"items-read-failed"));
  assert.equal(reason(),"Error: 読込失敗");
  scoped(cx);
  assert.equal(jobs.length,0);
  v.reply=()=>{throw Error("全体の更新に失敗");};
  click("retry-items");
  await jobs.shift()();
  assert.ok(at(render(),"retry-items"));
  assert.equal(reason(),"Error: 全体の更新に失敗");
  whole(cx);
  assert.equal(jobs.length,0);
  v.reply=()=>({...v.data});
  click("retry-items");
  await jobs.shift()();
  assert.equal(v.error,"");
  assert.equal(at(render(),"items-read-failed"),undefined);
  click("filter-items");
  click("filter-other");
  assert.ok(at(render(),"items-read-failed"));
  assert.equal(reason(),"Error: 会話の更新に失敗");
  click("retry-items");
  await jobs.shift()();
  assert.equal(v.error,"");
  assert.equal(at(render(),"items-read-failed"),undefined);
  click("remove-filter-chat-other");
  assert.equal(at(render(),"items-read-failed"),undefined);
});

test("an empty chat filter can be cleared locally while disconnected without enabling search or retry",async()=>{
  for (const before of [true,false]) {
    const {v,click,render,fail,calls,jobs}=home();
    await fail();
    const disconnect=()=>{v.offline=true;v.rpc.session=null;};
    if (before) disconnect();
    click("filter-items");
    click("filter-other");
    if (!before) {
      assert.equal(at(render(),"filter-items"),undefined);
      disconnect();
    }
    assert.equal(at(render(),"item-row-i1"),undefined);
    assert.equal(at(render(),"search-items"),undefined);
    assert.equal(at(render(),"remove-filter-chat-other"),undefined);
    click("filter-items");
    assert.equal(at(render(),"clear-item-filters"),undefined);
    click("filter-items");
    click("clear-item-filters");
    assert.ok(at(render(),"item-row-i1"));
    assert.ok(at(render(),"items-read-failed"));
    assert.equal(at(render(),"retry-items"),undefined);
    assert.equal(calls.length,1);
    assert.equal(jobs.length,0);
  }
});

test("the pending, failed, disconnected and fresh list states stay distinct for empty and populated reads",async()=>{
  for (const count of [0,1]) {
    const {v,cx,click,filter,fail,render,calls,jobs}=home();
    v.data.items.length=count;
    v.offline=true;
    assert.equal(at(render(),"items-read-failed"),undefined);
    v.offline=false;
    if (count) {click("search-items");filter.set_value("cafe");}
    await fail();
    assert.equal(v.error,"");
    assert.ok(render().includes("項目を更新できませんでした。最後に読み込んだ内容を表示しています。"));
    assert.equal(!!at(render(),"item-row-i1"),!!count);
    const retry=at(render(),"retry-items").click;
    v.offline=true;
    retry(cx);
    assert.equal(jobs.length,0);
    assert.equal(at(render(),"retry-items"),undefined);
    v.offline=false;
    retry(cx);retry(cx);
    assert.equal(jobs.length,1);
    assert.ok(at(render(),"items-read-failed"));
    await jobs.shift()();
    assert.equal(calls.length,2);
    assert.ok(at(render(),"retry-items"));
    v.reply=()=>({changedRooms:[],rooms:[],chats:[],revision:"r2"});
    v.reload(cx,true);
    await jobs.shift()();
    assert.equal(v.error,"");
    assert.ok(at(render(),"retry-items"));
    v.reply=()=>({...v.data,items:[]});
    click("retry-items");
    await jobs.shift()();
    assert.equal(v.error,"");
    assert.equal(at(render(),"items-read-failed"),undefined);
    assert.equal(calls.at(-1).method,"snapshot");
    assert.equal(calls.at(-1).p.since,undefined);
    assert.equal(calls.at(-1).p.expectedRoot,"/pod");
    assert.equal(calls.at(-1).p.expectedEnvironment,"one");
    if (count) {
      assert.equal(filter.value(),"cafe");
      assert.ok(at(render(),"search-items"));
      assert.equal(at(render(),"filter-items"),undefined);
    }
  }
});

test("a first read with a known Bot has no stale warning and an item history error stays separate",async()=>{
  const {v,fail,render}=home();
  v.ready=false;
  v.data.items=[];
  assert.ok(render().includes("仕事を読み込んでいます…"));
  await fail();
  assert.ok(render().includes("項目を読み込めませんでした。"));
  assert.ok(!render().includes("仕事を読み込んでいます…"));
  const key=itemReadTarget(v).key, original=v.itemReadFailures.get(key);
  assert.ok(original);
  v.ready=true;
  v.item=1;
  v.itemOpening=true;
  await fail();
  assert.equal(v.itemReadFailures.get(key),original);
  assert.equal(v.itemHistoryFailed,true);
  assert.match(v.error,/読込失敗/);
});

test("a narrow split retries its own origin, never a replaced host, session, chat, view or scope",async()=>{
  const split=()=>{
    const fixture=home();
    Object.assign(fixture.v,{narrow:true,tabs:[{kind:"bot",id:"b",chat:"c"}],
      windowOrigin:{expectedEnvironment:"one",expectedRoot:"/pod"}});
    return fixture;
  };
  const {v,click,fail,render,jobs}=split();
  await fail();
  v.reply=()=>({...v.data,environmentId:"two",items:[]});
  click("retry-items");
  await jobs.shift()();
  assert.equal(v.data.environmentId,"one");
  assert.ok(at(render(),"retry-items"));
  v.error="";
  v.reply=()=>({...v.data});
  click("retry-items");
  await jobs.shift()();
  assert.equal(v.error,"");
  assert.equal(at(render(),"retry-items"),undefined);

  for (const change of [
    p=>p.host.key="windows",p=>p.data.environmentId="other",p=>p.data.root="/other",
    p=>p.rpc.session={},p=>p.cid="other",p=>Object.defineProperty(p,"navigationStamp",{value:"next"}),p=>p.sideTab="chats",
    p=>p.data.bots[0].id="another",p=>p.item=1,p=>p.fleet.active=null,
    p=>p.windowOrigin.expectedRoot="/other",p=>itemFilter(p).chats.add("other"),
  ]) {
    for (const phase of ["before-click","before-send","in-flight"]) {
      const f=split();
      await f.fail();
      const key=itemReadTarget(f.v).key, failure=f.v.itemReadFailures.get(key);
      let finish;
      f.v.reply=()=>new Promise(resolve=>{finish=resolve;});
      const retry=at(f.render(),"retry-items").click;
      if (phase==="before-click") change(f.v);
      retry(f.cx);
      if (phase==="before-send") change(f.v);
      if (phase==="in-flight") {
        const pending=f.jobs.shift()();
        change(f.v);
        finish({...f.v.data,items:[]});
        await pending;
      } else {
        if (f.jobs.length) await f.jobs.shift()();
        assert.equal(f.calls.length,1);
      }
      assert.equal(f.v.data.items.length,1);
      assert.ok(failure);
      assert.equal(f.v.itemReadFailures.get(key),failure);
    }
  }
});
