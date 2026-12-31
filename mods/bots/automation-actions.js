// Mutations and temporary visibility are bound to a single host and database.
// Another tab may submit a newer version before the dialog is answered.
import { draftKey } from "./chat-draft.js";
import { profileOrigin } from "./profile.js";
import { draftFor, scheduleIntent } from "./automation-draft.js";
import { syncDigits } from "./automation-time.js";
import { nonce } from "./model.js";

export function scheduleOrigin(v) {
  const params = profileOrigin(v);
  if (!params || v.closed || v.offline || v.bot?.shareViewer || !v.ready || v.data.features?.bots === false ||
      v.data.features?.automations === false) return null;
  return { rpc: v.rpc, session:v.rpc?.session, key: JSON.stringify([v.host.key,params]), params };
}
export function stillHere(v, origin) {
  const current = scheduleOrigin(v);
  return !!current && current.key === origin?.key && current.rpc === origin.rpc && current.session === origin.session;
}
export function sameJob(v, job, origin) {
  return stillHere(v, origin) && v.data.jobs.some((j) =>
    j.id === job.id && j.chat === job.chat && j.version === job.version);
}
export function openJob(v, job, bot = null, execution = null) {
  v.jobRead = v.runHistory = v.runDetail = v.selectedRun = v.jobMenu = null;
  v.scheduleCard = null;
  v.mode = "auto";
  v.panel = 1;
  v.jobFilter = bot;
  v.autoPage = execution ? "history" : "list";
  v.focusJob = job?.id ?? null;
  v.jobExecution = execution;
  v.jobStatus = "all";
  v.inputs.jobSearch.set_value("");
  v.editorFocus.focus();
}
export function appendScheduleDraft(v, cx, bot, text) {
  const home = v.data.chats.find((c) => !c.closed && c.kind === "home" && c.bot === bot);
  const origin = scheduleOrigin(v);
  if (!origin || !home || !bot || !v.active) return (v.error = "元のボットのホームを確認できません。");
  if (v.fleet.settings || v.tabs) return v.openPanel("home", home.id, 0, null, null, null, { bot, text });
  v.select(cx,home.id);
  appendHere(v,home.id,bot,text);
}
export function appendHere(v,id,bot,text) {
  if (!v.active || v.cid !== id || v.chat?.kind !== "home" || v.chat.bot !== bot || v.chat.closed ||
      v.mode !== "home" || !v.drafts?.key || v.drafts.key !== draftKey(v.host,v.data,v.chat) || !scheduleOrigin(v)) return;
  const input = v.inputs.message, before = input.value();
  input.set_value(before ? before + "\n" + text : text);
  v.saveDraft();
  input.focus();
}
const runKey = (origin,job,run) => JSON.stringify([origin?.key,job.id,run || null]);
export function pendingJob(v,job,run,now=Date.now()) {
  const origin=scheduleOrigin(v), key=runKey(origin,job,run);
  const p=v.pendingJobs?.get(key);
  if (!p || !stillHere(v,p.origin)) return false;
  if (now < p.until && (run || !p.answered || !(v.data.executions || []).some(x =>
      x.job===job.id && (p.id ? String(x.id)===p.id : x.slot===null && x.created>=p.start-5000)))) return true;
  v.pendingJobs.delete(key);
  return false;
}
export function runJob(v, cx, job, origin, announce, run) {
  if (!sameJob(v,job,origin) || job.deadline || v.busy || hiddenJob(v,job) || pendingJob(v,job,run)) return;
  const key=runKey(origin,job,run), start=Date.now();
  const ticket={origin,start,until:run ? Infinity : start+60000};
  (v.pendingJobs ??= new Map()).set(key,ticket);
  const valid=()=>stillHere(v,origin) && v.pendingJobs.get(key)===ticket;
  const release=c=>{
    if (v.pendingJobs.get(key)!==ticket || Date.now()<ticket.until) return;
    v.pendingJobs.delete(key);
    if (stillHere(v,origin)) c.notify();
  };
  if (!run) cx.timer.after(60000,release);
  const params = { id: job.id, expectedVersion: job.version, clientWriteId: nonce(),
    expectedOwner:{selector:{kind:"self"}}, ...origin.params };
  if (run) params.runId = String(run);
  cx.spawn(async c=>{
    try {
      const reply=await origin.rpc.call(run ? "automation.rerun" : "automation.runNow",params);
      if (!valid()) return;
      const now=Date.now();
      ticket.answered=true;
      ticket.id=reply.runId && String(reply.runId);
      if (!run && now<start+60000) {ticket.until=now+20000;c.timer.after(20000,release);}
      announce("実行待ちに追加しました");
    } catch(e) {
      if (valid()) {v.error=String(e); if (!run) ticket.until=0;}
    } finally {
      if (valid()) {
        if (run) {
          ticket.until=start+800;
          if (ticket.until>Date.now()) c.timer.after(ticket.until-Date.now(),release);
        }
        release(c);
        v.reload(c);
        c.notify();
      }
    }
  });
}
export function switchJob(v, cx, job, origin) {
  if (!sameJob(v,job,origin) || job.deadline || v.busy || hiddenJob(v,job)) return;
  const visit=[v.bot?.id,v.cid,v.navigationStamp,job.updated_at];
  v.request(cx,"automation.update", { id: job.id, expectedVersion: job.version,
    updates: { enabled: !job.enabled }, ...origin.params }, (r) => {
    if (!sameJob(v,job,origin)) return;
    const row = v.data.jobs.find((j) => j.id === job.id);
    if (row && r.automation && JSON.stringify(visit)===JSON.stringify([v.bot?.id,v.cid,v.navigationStamp,row.updated_at]))
      row.enabled = r.automation.enabled;
  });
}
export function hiddenJob(v, job) {
  return !!v.hiddenJobs?.has(JSON.stringify([scheduleOrigin(v)?.key, job.id]));
}
export function deleteJob(v, cx, job, origin, restoreFocus=null) {
  const slot = JSON.stringify([origin?.key,job.id]);
  const pref = "bots.skipJobDelete." + origin?.key;
  const valid = () => sameJob(v, job, origin) && v.active && !v.busy && !v.hiddenJobs?.has(slot) &&
      (!job.deadline || !v.data.jobs.find((j) => j.id === job.id)?.claimed);
  if (!valid()) return;
  const visit = [v.cid, v.mode, v.focusJob, v.jobFilter, v.navigationStamp];
  const confirm = { message: "「" + job.title + "」と実行履歴を削除しますか？ 会話は残ります。",
    yes: "削除", skip: false, restoreFocus, save(c) {
      if (!valid() || JSON.stringify(visit) !== JSON.stringify([v.cid,v.mode,v.focusJob,v.jobFilter,v.navigationStamp])) {
        v.error = "予定または実行先が変わりました。開き直してください。";
        return;
      }
      v.busy = true;
      v.deletingJob=slot;
      v.error = "";
      c.spawn(async (a) => {
        try {
          const r = await origin.rpc.call("automation.delete",{ id: job.id, expectedVersion: job.version,
            expectedOwner: { selector: { kind: "self" } }, expectedUnclaimed: !!job.deadline, ...origin.params });
          if (!stillHere(v, origin) || !r.removed) return;
          if (confirm.skip) localStorage.setItem(pref,"yes");
          (v.hiddenJobs ??= new Set()).add(slot);
          if (v.focusJob === job.id) {
            v.focusJob = v.jobExecution = null;
            v.autoPage = "list";
          }
          a.timer.after(30000, (b) => {
            v.hiddenJobs.delete(slot);
            if (stillHere(v,origin) && v.data.jobs.some((j) => j.id === job.id)) {
              v.error = "削除した予定がまだ一覧にあります。";
              v.reload(b);
              b.notify();
            }
          });
        } catch (error) {
          if (!stillHere(v, origin)) return;
          const check = {};
          v.deletionCheck = check;
          const failed = (ctx) => {
            if (v.deletionCheck === check && stillHere(v, origin)) {
              v.deletionCheck = null;
              v.error = String(error);
              ctx.notify();
            }
          };
          let timer;
          try {
            const limit = new Promise((resolve) => {
              timer = a.timer.after(15000, () => resolve(null));
            });
            const list = await Promise.race([limit,origin.rpc.call("automation.list",origin.params)]);
            if (!list?.jobs?.some || list.jobs.some((j) => j.id === job.id)) failed(a);
            else if (v.deletionCheck === check) v.deletionCheck = null;
          } catch { failed(a); }
          finally { timer?.cancel(); }
        } finally {
          v.busy = false;
          if(v.deletingJob===slot) v.deletingJob=null;
          if (!v.closed) {
            v.reload(a); a.notify();
            if (restoreFocus) { await a.sleep(0); restoreFocus(); }
          }
        }
      });
    } };
  if (job.deadline || localStorage.getItem(pref) === "yes") confirm.save(cx);
  else v.confirm = confirm;
}
export function refreshCard(v,cx,m) {
  const origin = scheduleOrigin(v);
  if (!origin || v.cid !== m.chat) return;
  const id = m.card.automationSaved.id;
  const old = v.scheduleCard;
  const state = { origin, message: m.id, id, chat: m.chat,
    data: old?.message === m.id && old.id === id && old.chat === m.chat && stillHere(v,old.origin) ? old.data : null };
  v.scheduleCard = state;
  const valid = () => v.scheduleCard === state && stillHere(v,origin) && v.cid === m.chat;
  cx.spawn(async(c) => {
    try {
      const result = await origin.rpc.call("automation.show",{ id, limit: 3, preview: true, ...origin.params });
      if (!valid() || result.job?.id !== id) return;
      state.data = result;
    } catch (error) {
      if (!valid()) return;
      if (String(error).includes("automation_not_found")) {
        state.deleted = true;
        state.data = null;
      } else state.error = true;
    } finally { if (valid()) c.notify(); }
  });
}

const fields = {
  job: "title",
  prompt: "prompt",
  at: "at",
  timezone: "timezone",
  jobModel: "model",
  jobCheck: "precheck",
  jobTimeout: "timeout",
  jobBranch: "baseBranch",
  jobArgs: "args",
  jobPlace: "place",
};

export function takeSchedule(v) {
  const d = { ...v.automation };
  for (const [key, prop] of Object.entries(fields)) d[prop] = v.inputs[key].value();
  return d;
}
export function assignSchedule(v, d) {
  v.automation = d;
  for (const [key, prop] of Object.entries(fields)) v.inputs[key].set_value(d[prop]);
  syncDigits(v);
  v.pickJobChat = v.jobSelect = false;
}
// Only text inputs can commit after the save frame took focus. Resolve
// their edits against the actual persisted row, including the assigned
// project chat, instead of copying identifiers from the outgoing draft.
async function readSaved(v, pending, take, valid) {
  const {origin,id,version,submitted} = pending;
  const reply = await origin.rpc.call("automation.show",{id,limit:1,...origin.params});
  if (!valid() || v.savedSchedule !== pending) return;
  const saved = reply.job;
  if (saved?.id !== id || saved.version !== version || !saved.chat)
    throw Error("保存後に予定が変更されました。追加入力を保持しています。");
  const chat = v.data.chats.find(c => c.id === saved.chat);
  const bot = v.data.bots?.find(b => b.id === chat?.bot);
  const base = draftFor(saved,chat,bot);
  const current = take(v), next = {...base};
  for (const key of Object.values(fields))
    if (current[key] !== submitted[key]) next[key] = current[key];
  v.jobOriginal = scheduleIntent(base);
  v.jobAttempt = v.savedSchedule = null;
  assignSchedule(v,next);
  v.error = "保存後に追加入力がありました。変更を確認してください。";
}

export function sendSchedule(v,ctx,origin,draft,d,request,take,notify) {
  const valid = () => v.automation === draft && v.active && v.mode === "auto" && stillHere(v,origin);
  if (!valid() || v.busy || scheduleIntent(d) !== scheduleIntent(take(v))) return;
  v.busy = true;
  v.savingSchedule = draft;
  v.editorFocus.focus();
  v.error = "";
  ctx.spawn(async(a) => {
    try {
      const pending = v.savedSchedule;
      if (pending?.draft === draft) {
        if (stillHere(v,pending.origin)) await readSaved(v,pending,take,valid);
        return;
      }
      const {op,params} = request;
      if (d.id) {
        const updated = await origin.rpc.call("automation.show",{id:d.id,limit:1,preview:true,...origin.params});
        if (!valid()) return;
        if (updated.job?.id !== d.id || updated.job.version !== d.version || updated.job.chat !== d.chat)
          throw Error("予定が変更されました。開き直してください。");
      }
      if (!valid() || scheduleIntent(d) !== scheduleIntent(take(v))) return;
      const result = await origin.rpc.call(op,{...params,...origin.params});
      if (!valid() || !result.job) return;
      if (scheduleIntent(d) !== scheduleIntent(take(v))) {
        // Once the write succeeds, retry only the read. A transient
        // disconnect must not turn the next press into another create.
        v.savedSchedule = {draft,origin,id:result.job,version:result.version,submitted:d};
        await readSaved(v,v.savedSchedule,take,valid);
        return;
      }
      v.focusJob = d.id || null;
      v.jobExecution = v.jobFilter = null;
      v.autoPage = "list";
      v.automation = v.jobRead = v.jobAttempt = null;
      for (const k of ["job","prompt","jobSearch"]) v.inputs[k].set_value("");
      v.jobStatus = "all";
      notify({title:d.id ? "予定を保存しました" : "予定を作成しました",body:d.title});
    } catch(e) { if (valid()) {v.scheduleRecovery=origin; v.error=String(e);} }
    finally { v.savingSchedule = null; v.busy = false; if (!v.closed) { v.reload(a); a.notify(); } }
  });
}

const waitEventNames = {
  issue_opened:"Issue の作成", issue_closed:"Issue の終了", pr_opened:"PR の作成",
  pr_closed:"PR の終了", pr_merged:"PR のマージ", comment:"コメント", review_comment:"レビューコメント",
  mentioned:"メンション", ci_failed:"CI の失敗", ci_passed:"CI の成功", ci_finished:"CI の終了",
  workflow_finished:"ワークフローの終了",
};

// A deleted wait is described by its item receipt. A new job with the same
// number, or the item's current Home, must never stand in for the woken chat.
export function waitActivity(v, item, entry) {
  if (entry.kind!=="wait_ended" || entry.item!==item.id) return null;
  let detail;
  try { detail=entry.data ?? JSON.parse(entry.detail); } catch { return null; }
  const ending=detail?.ending;
  if (!detail?.name || !Number.isFinite(ending?.at)) return null;
  const event=ending.event?.event;
  const why=ending.kind==="cancelled" ? "待機を取り消しました" :
    ending.kind==="deadline" ? "期限が来ました" :
    ending.kind==="expired" ? "起動せずに期限を過ぎました" :
    ending.kind==="event" ? (waitEventNames[event] || "イベントの発生")+"で待機が終了しました" : null;
  if (!why) return null;
  const origin=scheduleOrigin(v), stamp=v.navigationStamp;
  const canOpen=()=>!!origin && !!detail.chatId && !!detail.runId && !!item.bot &&
    stillHere(v,origin) && v.active && v.navigationStamp===stamp && v.item===item.id &&
    v.bot?.id===item.bot && v.data.items.some(i=>i.id===item.id && i.uid===item.uid && i.bot===item.bot) &&
    v.data.chats.some(c=>c.id===detail.chatId && c.bot===item.bot && !c.closed);
  return {text:detail.name+"　"+why,at:ending.at,
    open:canOpen() ? cx=>{ if (canOpen()) v.select(cx,detail.chatId); } : null};
}

export function waitStatus(v, wait, id, now=Date.now(), origin=scheduleOrigin(v)) {
  const current=v.bot?.id===wait.bot && stillHere(v,origin);
  const job=current && v.data.jobs.find(j=>j.id===id && j.deadline && !j.claimed &&
    v.data.chats.some(c=>c.id===j.chat && c.bot===wait.bot));
  const ended=wait.ending==="ended", canceled=wait.ending==="cancelled";
  const expired=!!wait.by && wait.by<=now;
  const missing=current && !job && Number.isFinite(wait.madeAt) && wait.madeAt<v.data.jobsReadAt;
  const text=ended?"終了":canceled?"取消済み":expired?"期限到来":missing?"終了":"待機中";
  return {text,job:ended||canceled||!job ? null : job};
}
export function runInstruction(body,card,expanded,query="") {
  if (!card || !Number.isInteger(card.instructionLength) || card.instructionLength<=0 ||
      card.instructionLength>body.length) return null;
  const text=body.slice(0,card.instructionLength), extra=body.slice(text.length).trim();
  const lines=text.split("\n");
  const matched=!!query && text.toLowerCase().includes(query.toLowerCase());
  const more=lines.length>4;
  return { text, extra, more:more && !matched,
    shown:more && !expanded && !matched ? lines.slice(0,4).join("\n")+"…" : text };
}
export function resendState(v,x,target) {
  const origin=scheduleOrigin(v), card=x.runCard;
  if (!origin || !card?.bot || (!card.wait && !card.notStarted && !card.resent) || !v.data.chats.some(c=>c.id===x.chat && c.bot===card.bot && !c.closed)) return null;
  const key=JSON.stringify([origin.key,x.chat,card.execution]);
  if (card.resent || v.resentRuns?.has(key)) return {text:"再送済み"};
  if (!target) return null;
  if (v.resending?.has(key)) return {text:"再送中…"};
  const visit=[v.cid,v.mode,v.navigationStamp];
  return {send(cx) {
    if (!stillHere(v,origin) || v.busy || v.resending?.has(key) || v.resentRuns?.has(key) ||
        JSON.stringify(visit)!==JSON.stringify([v.cid,v.mode,v.navigationStamp])) return;
    (v.resending ??= new Set()).add(key);
    cx.spawn(async c=>{
      try {
        await origin.rpc.call("bots.sendRunAgain",{...target,botId:card.bot,...origin.params});
        (v.resentRuns ??= new Set()).add(key);
      } catch(e) {
        if (stillHere(v,origin)) {
          if (String(e).includes("再送済み")) (v.resentRuns ??= new Set()).add(key);
          else v.error=String(e);
        }
      } finally {
        v.resending.delete(key);
        if (stillHere(v,origin)) { v.reload(c); c.notify(); }
      }
    });
  }};
}
