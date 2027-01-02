import { test } from "node:test";
import assert from "node:assert/strict";
import { armSchedule, runScheduled, timerControl } from "../../mods/bots/automation-clock.js";
import { draftFor, saveSchedule, cronFor, upcoming, scheduleIntent } from "../../mods/bots/automation-draft.js";
import { scheduleOrigin, sameJob, deleteJob, hiddenJob, appendHere, refreshCard, sendSchedule, assignSchedule, takeSchedule } from "../../mods/bots/automation-actions.js";

const bot = { id: "a", agent: "codex" };
const chat = { id: "home-a", bot: "a", kind: "home", agent: "codex" };
const job = { chat: chat.id, id: 1, version: 4, title: "朝の予定", prompt: "通常の依頼", enabled: true, created_at: 1,
  days: "rrule", at: "FREQ=WEEKLY;BYDAY=TH;BYHOUR=14;BYMINUTE=5", timezone: "Asia/Tokyo",
  definition: JSON.stringify({ bot: { botId: "a", runsIn: "new", resultsTo: "chat" } }) };
const panel = () => ({ host: { key: "primary" }, ready: true, active: true, rpc: {}, mode: "home",
  data: { root: "db", environmentId: "a", jobs: [job], chats: [chat] }, cid: chat.id, chat });

test("Automation editor restores weekly time and emits only the changed fields", () => {
  const empty = draftFor(null);
  assert.deepEqual([empty.title, empty.prompt, empty.chat, empty.days, empty.day, empty.at, empty.grace],
    ["", "", undefined, "weekdays", 1, "09:00", 720]);
  const d = draftFor(job, chat, bot);
  assert.deepEqual([d.day,d.days,d.at,cronFor(d)], [4,"weekly","14:05","5 14 * * 4"]);
  assert.deepEqual(saveSchedule({...d,title:"別名"},chat,bot,d).params,
    { id:1, expectedVersion:4, updates:{title:"別名"} });
  const selected = { ...draftFor(null,chat,bot),title:"週次",prompt:"原文\nのまま", creationKey:"k" };
  const create = saveSchedule(selected,chat,bot,empty).params;
  assert.equal(create.rrule,"FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;BYHOUR=9;BYMINUTE=0");
  assert.equal(create.creationKey,"k");
  assert.equal(create.prompt,selected.prompt);
  assert.deepEqual(create.bot, { botId:"a", runsIn:"new", resultsTo:"chat" });
  assert.equal(create.workspaceMode,"existing");
  for (const key of ["chat","workspaceId","projectId","repo"]) assert.equal(key in create,false);
});

test("Activity prioritizes at most five ordinary jobs, hides claimed waits and keeps paused history unlinked", () => {
  const data = panel().data;
  data.jobs = [
    {...job,id:1,next_run:200000}, {...job,id:2,enabled:false,latestStatus:"failed",latestId:6,latestAt:78},
    {...job,id:3,deadline:100}, {...job,id:4,deadline:100,claimed:1}, {...job,id:5,kind:"look"},
    {...job,id:6,latestStatus:"dispatch_failed",latestId:9}, {...job,id:7,latestStatus:"queued"},
    {...job,id:8}, {...job,id:9,next_run:150000}, {...job,id:10,chat:"other"},
  ];
  const {rows,count,waits,paused} = upcoming(data,bot.id,155000);
  assert.deepEqual([count,paused,waits.map(j=>j.id)], [6,1,[3]]);
  assert.deepEqual(rows.map(r=>r.job.id), [6,7,9,1,8]);
  assert.equal(rows[2].next,155000);
  const off = upcoming(data,bot.id,155000,(j)=>j.id!==2).rows[0];
  assert.deepEqual([off.failed,off.auth,off.lastAt,off.linked], [false,false,78,null]);
});

test("Stale host, database, RPC and version cannot authorize a schedule deletion", () => {
  globalThis.localStorage={getItem:()=>null};
  for (const change of [v=>v.host.key="other",v=>v.data.root="copy",v=>v.rpc={},v=>v.data.jobs=[{...job,version:5}]]) {
    const v=panel(), origin=scheduleOrigin(v);
    deleteJob(v,{},job,origin);
    assert.ok(v.confirm);
    change(v);
    assert.equal(sameJob(v,job,origin),false);
    v.confirm.save({spawn:()=>assert.fail("stale delete")});
    assert.equal(hiddenJob(v,job),false);
    assert.ok(v.error);
  }
});

test("Delete hides only on the originating host and a missing row reconciles a lost reply", async () => {
  globalThis.localStorage={getItem:()=>null};
  for (const failed of [false,true]) {
    const v=panel(), calls=[];
    v.rpc.call=async(method,params)=>{
      calls.push(method);
      assert.deepEqual([params.expectedRoot,params.expectedEnvironment],["db","a"]);
      if (method==="automation.list") return {jobs:[]};
      if (failed) throw Error("timeout");
      return {removed:true};
    };
    let task,expire;
    const cx={spawn:async f=>task=f(cx),notify(){},timer:{after(ms,f){expire=f;return {cancel(){}};}}};
    v.reload=()=>{};
    deleteJob(v,cx,job,scheduleOrigin(v));
    v.confirm.save(cx);
    await task;
    assert.equal(v.busy,false);
    assert.equal(v.error,"");
    assert.deepEqual(calls,failed?["automation.delete","automation.list"]:["automation.delete"]);
    assert.equal(hiddenJob(v,job),!failed);
    v.host.key="other";
    assert.equal(hiddenJob(v,job),false);
    v.host.key="primary";
    expire(cx);
    assert.equal(hiddenJob(v,job),false);
    assert.equal(!!v.error,!failed);
  }
});

test("An automation prompt stays in the originating unsent Home draft", () => {
  const v=panel();
  let value="既存", saves=0;
  v.drafts={key:'bots.draft.["primary","a","db","chat","home-a"]'};
  v.saveDraft=()=>saves++;
  v.inputs={message:{value:()=>value,set_value:s=>value=s,focus(){}}};
  appendHere(v,chat.id,"foreign","誤り");
  appendHere(v,chat.id,bot.id,"Set up an automation that ");
  assert.deepEqual([value,saves],["既存\nSet up an automation that ",1]);
});

test("A saved card retains the last successful preview only for that source", async () => {
  const v=panel(), m={id:25,chat:chat.id,card:{automationSaved:{id:1}}};
  let task;
  const cx={spawn:f=>task=f(cx),notify(){}};
  v.rpc.call=async(op,p)=>{assert.equal(op,"automation.show"); assert.equal(p.limit,3); return {job};};
  refreshCard(v,cx,m);
  await task;
  assert.equal(v.scheduleCard.data.job,job);
  v.rpc.call=async()=>{throw Error("offline");};
  refreshCard(v,cx,m);
  await task;
  assert.equal(v.scheduleCard.data.job,job);
  v.host.key="other";
  refreshCard(v,cx,m);
  await task;
  assert.equal(v.scheduleCard.data,null);
  v.rpc.call=async()=>({job});
  refreshCard(v,cx,m);
  await task;
  assert.equal(v.scheduleCard.data.job,job);
  v.rpc.session={};
  v.rpc.call=async()=>{throw Error("offline");};
  refreshCard(v,cx,m);
  await task;
  assert.equal(v.scheduleCard.data,null);
  v.rpc.call=async()=>{throw Error("automation_not_found");};
  refreshCard(v,cx,m);
  await task;
  assert.equal(v.scheduleCard.deleted,true);
});

test("Unedited agent setup and thread survive unrelated changes", () => {
  for (const setup of [{agent:"codex"}, {agent:"codex",launch:{options:{reasoningEffort:"high",extra:true}},future:"keep"}]) {
    const target={botId:bot.id,runsIn:"new",resultsTo:"thread",agentSetup:setup};
    const initial=draftFor({...job,definition:JSON.stringify({bot:target})},chat,bot);
    assert.equal(initial.effort,setup.launch?"high":"");
    assert.deepEqual(saveSchedule({...initial,title:"改名"},chat,bot,initial).params.updates,{title:"改名"});
    assert.equal(saveSchedule({...initial,at:"13:00"},chat,bot,initial).params.updates.bot,undefined);
    assert.deepEqual(saveSchedule({...initial,results:"none"},chat,bot,initial).params.updates.bot.agentSetup,setup);
  }
  const auto=draftFor(job,chat,bot);
  const pinned=saveSchedule({...auto,dedicated:true},chat,bot,auto).params.updates.bot;
  assert.equal(pinned.agentSetup.agent,"codex");
  const reopen=draftFor({...job,definition:JSON.stringify({bot:pinned})},chat,bot);
  assert.equal(reopen.dedicated,true);
  assert.equal(saveSchedule({...reopen,dedicated:false},chat,bot,reopen).params.updates.bot.agentSetup,undefined);
  const stale=JSON.stringify({agentId:"claude",bot:{botId:bot.id,runsIn:"new",resultsTo:"chat"}});
  const follow=draftFor({...job,definition:stale},chat,bot);
  assert.equal(follow.agent,"codex");
  assert.deepEqual(saveSchedule({...follow,enabled:false},chat,bot,follow).params.updates,{enabled:false});
});

test("Only schedule values mark the draft as edited, all new job forms keep a resend key", () => {
  const initial=draftFor(job,chat,bot);
  assert.equal(scheduleIntent({...initial,checkOpen:true,eventName:"old",custom:"backup"}),scheduleIntent(initial));
  assert.notEqual(scheduleIntent({...initial,prompt:"追記"}),scheduleIntent(initial));
  for (const days of ["event","once","daily"]) {
    const selected={...draftFor(null,chat,bot),title:"確認",prompt:"依頼",days,creationKey:"key",startAt:44,
      at:days==="once"?"2032-01-02 18:00":days==="event"?"check.done":"09:00"};
    const save=()=>saveSchedule(selected,chat,bot,draftFor(null)).params;
    assert.equal(save().creationKey,"key");
    assert.deepEqual(save(),save());
  }
});

test("An in-flight launch keeps its Activity rank even if the newest row skipped", () => {
  const data=panel().data;
  data.jobs=Array.from({length:7},(_,i)=>({...job,id:i+1,next_run:1000+i}));
  data.jobs[6].running=1;
  data.jobs[6].latestStatus="skipped_unavailable";
  data.jobs[0].dtstart=253370764800000;
  const selected=upcoming(data,bot.id,1000);
  assert.deepEqual(selected.rows.map(r=>r.job.id),[7,2,3,4,5]);
  assert.equal(selected.rows[0].running,true);
  assert.equal(upcoming(data,bot.id,1000,j=>j.id!==1).rows[0].next,null);
});

function inputsForSchedule() {
  const inputs={};
  for (const key of ["job","prompt","at","timezone","jobModel","jobCheck","jobTimeout","jobBranch","jobArgs","jobPlace","jobSearch"]) {
    let value="";
    inputs[key]={value:()=>value,set_value(next){value=next;}};
  }
  return inputs;
}

test("A late draft edit, failed reply or changed host cannot be cleared by save", async () => {
  for (const outcome of ["append","fail","host","saved"]) {
    const v=panel();
    const d={...draftFor(null,chat,bot),title:"点検",prompt:"確認"};
    let resolve,reject,task,sent=0,cleared=0;
    v.mode="auto"; v.automation={...d}; v.editorFocus={focus(){}};
    v.rpc.call=(op)=>{
      if(op==="automation.show") return Promise.resolve({job:{...job,id:12,version:2,title:"点検",prompt:"確認"}});
      sent++;return new Promise((ok,no)=>{resolve=ok;reject=no;});
    };
    v.inputs=inputsForSchedule();
    for (const k of ["job","prompt","jobSearch"]) v.inputs[k].set_value=(value)=>{if (value==="") cleared++;};
    v.reload=()=>{};
    const cx={spawn:f=>task=f(cx),notify(){}};
    const save=()=>sendSchedule(v,cx,scheduleOrigin(v),v.automation,d,saveSchedule(d,chat,bot,draftFor(null)),v=>v.automation,()=>{});
    save(); save();
    assert.equal(sent,1);
    assert.equal(v.busy,true);
    assert.equal(v.savingSchedule,v.automation);
    if (outcome==="append") v.automation.prompt+="追記";
    if (outcome==="host") v.host.key="changed";
    if (outcome==="fail") reject(Error("offline")); else resolve({job:12,version:2});
    await task;
    assert.equal(v.busy,false);
    assert.equal(cleared,outcome==="saved"?3:0);
    if (outcome==="append") {
      assert.equal(v.automation.prompt,"確認追記");
      assert.equal(v.automation.id,12);
      assert.equal(v.automation.version,2);
      assert.deepEqual(saveSchedule(v.automation,chat,bot,JSON.parse(v.jobOriginal)).params.updates,{prompt:"確認追記"});
    }
    if (outcome==="fail") assert.match(v.error,/offline/);
    if (outcome==="host") assert.equal(v.automation.id,undefined);
  }
});

test("Late input rebases on the persisted Home or project and the next save only updates that row", async () => {
  for (const project of [false,true]) for (const mode of ["ok","retry","host"]) {
    const v=panel(), calls=[];
    v.mode="auto"; v.inputs=inputsForSchedule(); v.data.bots=[bot];
    v.editorFocus={focus(){}}; v.reload=()=>{};
    const before={...chat,id:"side",kind:"chat"};
    const temporary={id:"project:/src",kind:"project",projectTarget:{name:"開発",project:"/src",agent:"codex"}};
    const owner=project ? temporary.projectTarget : bot;
    const old={...job,chat:before.id,definition:JSON.stringify({bot:{botId:bot.id,runsIn:"chat",chat:{sessionId:before.id},resultsTo:"chat"}})};
    const initial=project ? draftFor(null) : draftFor(old,before,bot);
    const d=project ? {...draftFor(null,temporary,owner),title:"開発",prompt:"確認",creationKey:"new-project"} :
      {...initial,destination:"chat",savedChat:null};
    const saved={...job,id:project?22:old.id,version:project?2:old.version+1,chat:project?"persisted-project-chat":chat.id,
      title:d.title,prompt:d.prompt,enabled:d.enabled,definition:JSON.stringify(project?
        {projectOnly:true,agentId:"codex",workspaceMode:"existing",workspace:"/src"}:
        {bot:{botId:bot.id,runsIn:"chat",resultsTo:"chat"},agentId:"codex"})};
    const target=project?{...temporary,id:saved.chat}:chat;
    assignSchedule(v,d);
    v.jobOriginal=scheduleIntent(initial);
    let written=0, retried=false, task;
    const origin=scheduleOrigin(v);
    const cx={spawn:f=>task=f(cx),notify(){}};
    v.rpc.call=async(op,p)=>{
      calls.push(op);
      assert.equal(p.expectedRoot,"db");
      if(op==="automation.show") {
        assert.equal(p.id,saved.id);
        if (!written) return {job:old};
        if(mode==="retry" && !retried){retried=true;throw Error("temporary failure");}
        if(mode==="host") v.host.key="elsewhere";
        return {job:saved};
      }
      if(!written) {
        assert.equal(op,project?"automation.create":"automation.update");
        v.inputs.prompt.set_value(d.prompt+"追記");
      } else {
        assert.equal(op,"automation.update");
        assert.equal(p.id,saved.id);
        assert.equal(p.expectedVersion,saved.version);
        assert.deepEqual(p.updates,{prompt:d.prompt+"追記"});
      }
      written++;
      return {job:saved.id,version:saved.version+written-1};
    };
    const send=async(request)=>{
      sendSchedule(v,cx,origin,v.automation,takeSchedule(v),request,takeSchedule,()=>{});
      await task;
    };
    await send(saveSchedule(d,project?temporary:before,owner,initial));
    if(mode==="host") {
      assert.equal(v.automation.chat,d.chat);
      assert.equal(v.inputs.prompt.value(),d.prompt+"追記");
      assert.equal(written,1);
      continue;
    }
    if(mode==="retry") {
      assert.equal(written,1);
      assert.match(v.error,/temporary failure/);
      await send(null);
    }
    const rebased=takeSchedule(v);
    assert.equal(rebased.chat,saved.chat);
    assert.equal(rebased.version,saved.version);
    assert.deepEqual(rebased.definition,JSON.parse(saved.definition));
    assert.equal(rebased.prompt,d.prompt+"追記");
    assert.equal(rebased.savedChat,null);
    await send(saveSchedule(rebased,target,owner,JSON.parse(v.jobOriginal)));
    assert.equal(written,2);
    assert.equal(calls.filter(op=>op==="automation.create").length,project?1:0);
    assert.deepEqual(calls.slice(-2),["automation.show","automation.update"]);
    assert.equal(v.automation,null);
    assert.equal(v.autoPage,"list");
  }
});

test("A lone legacy event with a deadline ticks on time and on resume and offers a dedicated timer", async () => {
  const realNow = Date.now;
  let now = 1800000000000;
  Date.now = () => now;
  try {
    const deadline = now + 15000;
    for (const mode of ["deadline", "resume", "eventOnly", "disabled"]) {
      now = deadline - 15000;
      const v = panel(), calls = [], alarms = [];
      v.fleet = {};
      v.terms = [];
      Object.assign(v.data, {
        bots: [bot], items: [], features: { bots: true, automations: true }, github: { connected: false },
        jobs: [{ id: 1, days: "event", at: "event.x", enabled: mode !== "disabled",
          deadline: mode === "eventOnly" ? null : deadline }],
      });
      v.rpc.call = async (...args) => { calls.push(args); return {}; };
      let task;
      const cx = {
        notify() {},
        spawn(f) { task = f(cx); },
        timer: { after(ms, fire) { alarms.push({ ms, fire }); return { cancel() {} }; } },
      };
      const timed = mode === "deadline" || mode === "resume";
      assert.equal(timerControl(v).label, timed ? "タブを閉じても実行する" : null);
      v.lastScheduleCheck = now;
      armSchedule(v, cx);
      assert.deepEqual(alarms.map((a) => a.ms), timed ? [15005] : []);
      if (mode === "deadline") {
        now += alarms[0].ms;
        alarms[0].fire(cx);
      } else {
        // The PC slept through the alarm. Only the periodic check runs.
        now += 60000;
        armSchedule(v, cx);
        runScheduled(v, cx);
      }
      await task;
      runScheduled(v, cx);
      await task;
      assert.deepEqual(calls, timed ? [["tick", { expectedRoot: "db", expectedEnvironment: "a" }]] : []);
    }
  } finally {
    Date.now = realNow;
  }
});

test("A request that waits for its usage limit keeps the clock, even without automations", async () => {
  for (const [resume_at, features, expected] of [[5, {automations:false}, 1], [null, {automations:false}, 0], [5, {bots:false}, 0]]) {
    const calls = [], v = panel();
    v.data = {...v.data, features, bots:[], items:[], jobs:[], chats:[{...chat, resume_at}]};
    v.terms = [];
    v.rpc = { call: async (...args) => { calls.push(args[0]); return {}; } };
    let task;
    runScheduled(v, { spawn: (fn) => { task = fn({ timer:{}, notify(){} }); } });
    await task;
    assert.equal(calls.filter((name) => name === "tick").length, expected);
    assert.equal(timerControl(v).label, resume_at ? "タブを閉じても実行する" : null);
  }
});

import { pendingJob, runJob, runInstruction, waitStatus, waitActivity, resendState } from "../../mods/bots/automation-actions.js";
import { refreshHistory, moveRun, historyKey, openRun, canRerun, historyFor, loadHistory } from "../../mods/bots/automation-history.js";
import { commitDigit, cronPreview, wireTime, timeKey, flipPeriod } from "../../mods/bots/automation-time.js";

test("Automation clock keeps the typed period through corrections and validates the five cron fields",()=>{
  assert.equal(commitDigit("10:11","jobHour","14"),"14:11");
  assert.equal(commitDigit("14:11","jobHour","0"),"00:11");
  assert.equal(commitDigit("23:11","jobHour",""),"13:11");
  assert.equal(commitDigit("09:59","jobMinute","",1),"09:00");
  assert.equal(commitDigit("13:11","jobHour","1",-1),"12:11");
  assert.equal(commitDigit("14:11","jobMinute","9x91"),"14:59");
  const listeners={}, input=(text="")=>({on:(k,cb)=>listeners[k]=cb,value:()=>text,
    set_value:x=>{text=x;},set_selected_range:({start,end})=>assert.deepEqual([start,end],[0,text.length])});
  const v={mode:"auto",automation:{days:"weekly"},inputs:{at:input("09:55"),jobMinute:input("55"),jobHour:input("9")}};
  wireTime(v,"jobHour",v.inputs.jobHour);
  listeners.focus();
  const c={notify(){}};
  v.inputs.jobHour.set_value("14");
  listeners.change({},c);
  assert.equal(v.inputs.at.value(),"14:55");
  v.inputs.jobHour.set_value("9");
  listeners.blur({},c);
  assert.equal(v.inputs.at.value(),"09:55");
  flipPeriod(v);
  listeners.focus();
  assert.equal(timeKey(v,{keystroke:"up"}),true);
  assert.equal(v.inputs.at.value(),"22:55");
  assert.equal(cronPreview("0 9 * * MON-SUN").ok,true);
  assert.equal(cronPreview("0 9 31 APR *").ok,false);
  assert.equal(cronPreview("0 9 31 APR MON").ok,true);
  assert.equal(cronPreview("0 9 31 APR */2").ok,false);
  assert.equal(cronPreview("0 9 29 FEB *").ok,true);
  assert.equal(cronPreview("0 9 30-31 FEB,APR *").ok,true);
  assert.equal(cronPreview("45/5 9 * * MON-0").ok,false);
  assert.match(cronPreview("45/5 9").labels,/曜日 \.\.\./);
  assert.match(cronPreview("0 9 * * MON-FRI").text,/平日 09:00/);
});

function historyPanel() {
  const v=panel(), jobs=[];
  Object.assign(v,{mode:"auto",autoPage:"history",focusJob:1,inputs:{jobSearch:{value:()=>""}},
    editorFocus:{focus(){},is_focused:()=>true},reload:()=>{}});
  const delay=[];
  const c={notify(){},spawn:f=>jobs.push(f(c)),timer:{after:(ms,cb)=>delay.push({ms,cb})}};
  const rows=["12","11","10"].map(id=>({id,automationId:"1",status:"dispatch_failed",outputSnapshot:{content:id,truncated:true}}));
  return {v,c,jobs,delay,rows};
}
test("Run history keeps preview on failure, ignores stale hosts and restricts key handling to its own surface",async()=>{
  const {v,c,jobs,rows}=historyPanel();
  assert.equal(moveRun(rows,"99",1),"12");
  assert.equal(moveRun(rows,"99",-1),"10");
  assert.equal(moveRun(rows,null,1),"11");
  const requests=[];
  v.rpc.call=async (op,p)=>{
    requests.push(p);
    assert.equal(op,"automation.runs");
    assert.equal(p.expectedRoot,"db");
    assert.equal(p.expectedEnvironment,"a");
    if (!p.execution) return {runs:rows};
    if (!p.preview) throw Error("read failed");
    return {run:rows.find(r=>Number(r.id)===p.execution)};
  };
  loadHistory(v,c);
  await jobs.shift();
  v.selectedRun="gone";
  assert.equal(historyKey(v,{keystroke:"down"},c),true);
  assert.equal(v.selectedRun,"11");
  v.confirm={};
  assert.equal(historyKey(v,{keystroke:"enter"},c),false);
  v.confirm=null;
  assert.equal(historyKey(v,{keystroke:"enter"},c),true);
  await jobs.shift();
  assert.equal(v.runDetail.run.outputSnapshot.content,"11");
  assert.match(v.runDetail.error,/read failed/);
  assert.equal(historyKey(v,{keystroke:"k"},c),true);
  await jobs.shift();
  assert.equal(v.jobExecution,12);
  assert.equal(historyKey(v,{keystroke:"escape"},c),true);
  assert.equal(v.jobExecution,null);
  openRun(v,c,1,10);
  v.data.root="new";
  await jobs.shift();
  assert.equal(historyFor(v),null);
  assert.equal(requests.filter(x=>x.execution===10).length,1);
  for (const state of ["completed","skipped_missed","skipped_precheck","dispatching"])
    assert.equal(canRerun(job,{automationId:"1",status:state}),false);
  assert.equal(canRerun(job,rows[0]),true);
  assert.equal(canRerun({...job,id:42},rows[0]),false);
});

test("Run now waits for its own manual receipt, scopes timeouts and keeps rerun busy after errors",async()=>{
  const {v,c,jobs,delay}=historyPanel();
  const origin=scheduleOrigin(v);
  v.rpc.call=async()=>({runId:"15"});
  const send=(id)=>runJob(v,c,job,origin,()=>{},id);
  send();send();
  assert.equal(jobs.length,1);
  const ticket=[...v.pendingJobs.values()][0];
  await jobs.shift();
  assert.deepEqual(delay.map(x=>x.ms),[60000,20000]);
  v.data.executions=[{id:14,job:1,slot:"at-10",created:ticket.start}];
  assert.equal(pendingJob(v,job),true);
  assert.equal(pendingJob(v,job,null,ticket.until),false);
  send();await jobs.shift();
  v.data.executions=[{id:15,job:1,slot:null,created:ticket.start}];
  assert.equal(pendingJob(v,job),false);
  v.rpc.call=async()=>({});
  send();await jobs.shift();
  const empty=[...v.pendingJobs.values()][0];
  v.data.executions=[{id:16,job:1,slot:null,created:empty.start-5001}];
  assert.equal(pendingJob(v,job),true);
  v.data.executions[0].created++;
  assert.equal(pendingJob(v,job),false);
  v.rpc.call=async()=>{throw Error("failure");};
  send("14");send("14");
  assert.equal(jobs.length,1);
  await jobs.shift();
  const retry=[...v.pendingJobs.values()][0];
  assert.equal(retry.until-retry.start,800);
  assert.equal(pendingJob(v,job,"14",retry.start+800),false);
});

test("Wait, instruction and send again require original conversation, bot and host",async()=>{
  const {v,c,jobs}=historyPanel();
  v.bot=bot;
  const wait={bot:bot.id,by:99,madeAt:50};
  const origin=scheduleOrigin(v);
  v.data.jobs=[];
  for (const jobsReadAt of [49,50,51]) {
    v.data.jobsReadAt=jobsReadAt;
    assert.equal(waitStatus(v,wait,1,98).text,jobsReadAt>50?"終了":"待機中");
  }
  v.data.jobs=[{...job,deadline:99,claimed:true}];
  assert.deepEqual(waitStatus(v,wait,1,98),{text:"終了",job:null});
  assert.equal(waitStatus(v,{...wait,bot:"other"},1,98).text,"待機中");
  v.host.key="another";
  v.data.jobs=[{...job,deadline:99}];
  assert.deepEqual(waitStatus(v,wait,1,98,origin),{text:"待機中",job:null});
  v.host.key="primary";
  v.data.jobs=[{...job,deadline:99}];
  assert.equal(waitStatus(v,wait,1,98).job.id,1);
  assert.equal(waitStatus(v,wait,1,99).text,"期限到来");
  assert.equal(waitStatus(v,wait,1,99).job.id,1);
  assert.equal(waitStatus(v,{...wait,ending:"cancelled"},1,100).text,"取消済み");
  assert.equal(waitStatus(v,{...wait,bot:"other"},1,98).job,null);
  const text="依頼😀\nb\nc\nd\ne";
  const card={instructionLength:text.length};
  assert.equal(runInstruction(text+"\nextra",card,false).shown,"依頼😀\nb\nc\nd…");
  assert.equal(runInstruction(text+"\nextra",card,false,"e").shown,text);
  const row={chat:chat.id,runCard:{bot:bot.id,wait,execution:2}}, target={sessionId:chat.id,runId:"2"};
  assert.equal(resendState(v,{...row,runCard:{...row.runCard,wait:null}},target),null);
  assert.equal(typeof resendState(v,{...row,runCard:{...row.runCard,wait:null,notStarted:true}},target).send,"function");
  const stale=resendState(v,row,target);
  v.data.root="new";
  stale.send(c);
  assert.equal(jobs.length,0);
  v.rpc.call=async(op,p)=>{
    assert.equal(op,"bots.sendRunAgain");assert.equal(p.botId,bot.id);assert.equal(p.expectedRoot,"new");
  };
  const current=resendState(v,row,target);
  current.send(c); current.send(c);
  assert.equal(jobs.length,1);
  await jobs.shift();
  assert.equal(resendState(v,row,target).text,"再送済み");
});

test("Activity keeps surviving positions, uses actual deadlines and suppresses a duplicate connector request",()=>{
  const data=panel().data;
  const wait=(id,by)=>({...job,id,deadline:12,definition:JSON.stringify({once:{by}})});
  data.jobs=[{...job,id:1,latestStatus:"skipped_needs_interactive_auth",next_run:60},
    {...job,id:2,next_run:90},{...job,id:3,next_run:80},wait(4),wait(5,100),wait(6,25)];
  const first=upcoming(data,bot.id,10);
  assert.deepEqual(first.waits.map(w=>w.id),[6,5,4]);
  assert.equal(first.rows[0].auth,true);
  const second=upcoming(data,bot.id,10,()=>false,first.order,true);
  assert.equal(second.rows[0].auth,false);
  data.jobs[0].enabled=false;
  assert.deepEqual(upcoming(data,bot.id,10,j=>j.id===3,first.order).rows.map(r=>r.job.id),[1,2]);
  data.jobs[1].latestStatus="failed";
  assert.deepEqual(upcoming(data,bot.id,10,j=>j.id===3,first.order).rows.map(r=>r.job.id),[2,1]);
});

test("Open history refreshes on completion and ignores a reconnected host with identical IDs",async()=>{
  const {v,c,jobs,rows}=historyPanel();
  v.data.executions=[{id:12,job:1,delivery:"queued"}];
  let status="pending";
  v.rpc.session="old";
  v.rpc.call=async()=>({runs:[{...rows[0],status}]});
  loadHistory(v,c);
  await jobs.shift();
  assert.equal(historyFor(v).rows[0].status,"pending");
  refreshHistory(v,c);
  assert.equal(jobs.length,0);
  status="completed";
  v.data.executions[0].delivery="sent";
  refreshHistory(v,c);
  await jobs.shift();
  assert.equal(historyFor(v).rows[0].status,"completed");
  v.rpc.session="new";
  assert.equal(historyFor(v),null);
  v.bot={...bot,shareViewer:true};
  assert.equal(scheduleOrigin(v),null);
});

test("Activity only retains an out-of-range issue during deletion of that same version",()=>{
  const data=panel().data;
  data.jobs=Array.from({length:6},(_,i)=>({...job,id:i+1,latestStatus:"failed"}));
  const first=upcoming(data,bot.id,1);
  assert.deepEqual(first.rows.map(r=>r.job.id),[1,2,3,4,5]);
  data.jobs[0].latestStatus="sent";
  const rows=version=>upcoming(data,bot.id,1,()=>false,first.order,false,{id:1,index:0,version}).rows.map(r=>r.job.id);
  assert.deepEqual(rows(4),[1,2,3,4,5,6]);
  assert.deepEqual(rows(5),[2,3,4,5,6]);
});

test("Activity uses current bot facts even when the former owner's run is in the latest 100",()=>{
  const data=panel().data;
  const old={id:"home-old",bot:"old"};
  data.chats.push(old);
  const ordinary={...job,ownerBot:bot.id,latestStatus:null,latestAt:null,latestId:null,running:0};
  const next={...ordinary,id:3,next_run:1500};
  const skipped={...ordinary,id:2,running:1,latestId:50,latestStatus:"skipped_unavailable",latestAt:100};
  const error={...ordinary,id:4,latestStatus:"failed",latestId:52,latestAt:101};
  const former=(delivery)=>({id:54,job:1,chat:old.id,created:120,delivery,status:null});
  for (const enabled of [true,false]) {
    for (const latest of [{},{latestStatus:"sent",latestId:51,latestAt:99}]) {
      data.jobs=[{...ordinary,enabled,...latest},next,skipped,error];
      const before=upcoming(data,bot.id,1000);
      for (const delivery of ["running","failed"]) {
        data.executions=[former(delivery),...Array.from({length:99},(_,i)=>({id:i,job:99,chat:old.id,delivery}))];
        const current=upcoming(data,bot.id,1000,()=>false,before.order);
        assert.deepEqual(current.rows.map(r=>r.job.id),[4,2,3,1]);
        assert.deepEqual(current.rows.filter(r=>r.issue).map(r=>r.linked),[52]);
        const row=current.rows[3];
        assert.equal(row.running,false);
        assert.equal(row.failed,false);
        assert.equal(row.linked,null);
        assert.equal(row.lastAt,latest.latestAt??null);
        assert.equal(current.paused,enabled?0:1);
        assert.equal(current.rows[1].running,true);
        data.executions.shift();
        assert.deepEqual(upcoming(data,bot.id,1000,()=>false,current.order),before);
      }
    }
  }
  data.executions=[former("running"),{id:51,job:1,chat:chat.id,created:99,delivery:"failed"}];
  data.jobs=[ordinary];
  assert.equal(upcoming(data,bot.id).rows[0].linked,null);
  data.jobs=[job];
  const fallback=upcoming(data,bot.id).rows[0];
  assert.equal(fallback.linked,51);
  assert.equal(fallback.lastAt,99);
  assert.equal(data.executions.length,2);
});

test("Item wait activity opens only its recorded chat in the same bot and connection",()=>{
  const v=panel(), item={id:3,uid:"i_123",bot:bot.id};
  v.bot=bot;
  v.item=item.id;
  v.data.items=[item];
  v.data.chats.push({...chat,id:"triggered",kind:"chat"});
  const entry=(ending,ids={})=>({item:3,kind:"wait_ended",detail:JSON.stringify({id:"1",name:"確認",ending,...ids})});
  assert.equal(waitActivity(v,item,entry({kind:"cancelled",at:12})).open,null);
  assert.match(waitActivity(v,item,entry({kind:"deadline",at:12})).text,/期限/);
  const ev=entry({kind:"event",at:16,event:{source:"github",event:"comment"}},{chatId:"triggered",runId:"12"});
  const action=waitActivity(v,item,ev);
  assert.match(action.text,/コメント/);
  assert.equal(action.at,16);
  const visits=[];
  v.select=(_,id)=>visits.push(id);
  action.open({});
  v.host.key="other";
  action.open({});
  v.host.key="primary";
  v.data.chats[1].bot="old";
  action.open({});
  assert.equal(waitActivity(v,item,ev).open,null);
  v.data.chats[1].bot=bot.id;
  v.rpc.session={};
  action.open({});
  assert.deepEqual(visits,["triggered"]);
});
