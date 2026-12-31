// The originating RPC and database must survive every read, including lazy output.
import { scheduleOrigin, stillHere, openJob } from "./automation-actions.js";

export const runLabel = x =>
  x.errorCode === "runCancelled" || x.delivery === "canceled" ? "取消" :
  ({ skipped_missed:"猶予時間を超過", skipped_precheck:"事前確認で保留",
    skipped_unavailable:"実行先を利用できません", skipped_needs_interactive_auth:"要認証",
    dispatch_failed:"失敗", completed:"終了", dispatching:"起動中", dispatched:"実行中",
    pending:"待機中" })[x.status] || x.status;

export function canRerun(job, run) {
  return !!job && !job.deadline && String(job.id) === String(run.automationId ?? run.job) &&
    ["dispatch_failed","skipped_unavailable","skipped_needs_interactive_auth"].includes(run.runStatus || run.status);
}

export function moveRun(rows, id, step) {
  if (!rows.length) return null;
  const pos = id == null ? 0 : rows.findIndex(r => r.id === id);
  return rows[pos < 0 ? (step < 0 ? rows.length - 1 : 0) : Math.max(0,Math.min(rows.length-1,pos+step))].id;
}

export function historyFor(v) {
  const h = v.runHistory;
  return h && h.job === (v.focusJob || null) && stillHere(v,h.origin) ? h : null;
}
export function visibleRuns(v) {
  const q = v.inputs.jobSearch.value().trim().toLowerCase();
  return (historyFor(v)?.rows || []).filter(r =>
    !q || [r.title,r.prompt,runLabel(r)].join(" ").toLowerCase().includes(q));
}
const owner = { selector: {kind:"self"} };
function activity(v, job) {
  return JSON.stringify((v.data.executions || []).filter(r=>!job || r.job===job)
    .map(r=>[r.id,r.status,r.delivery,r.finished,r.runStatus,r.waiting,r.result_id]));
}
export function refreshHistory(v,cx) {
  if (v.mode!=="auto" || v.automation || (v.autoPage!=="history" && !v.focusJob)) return;
  const h=historyFor(v);
  if (!h) { if (!v.jobExecution) loadHistory(v,cx); return; }
  if (h.error || h.loading || h.activity===activity(v,h.job)) return;
  const state=v.runDetail;
  if (v.jobExecution && state?.loading) return;
  loadHistory(v,cx,false,true);
  if (v.jobExecution && state?.run && !state.error && stillHere(v,state.origin) &&
      ["pending","dispatching","dispatched"].includes(state.run.status))
    openRun(v,cx,state.job,v.jobExecution,state.run);
}
export function loadHistory(v, cx, more = false, updating = false) {
  const origin = scheduleOrigin(v);
  const prior = historyFor(v);
  if (!origin || (more && (!prior?.next || prior.loading))) return;
  const job = v.focusJob || null;
  const keep = updating && prior?.rows.length;
  const h = v.runHistory = { origin, job, rows: (more || keep) ? prior.rows : [], loading:true,
    activity:more ? prior.activity : activity(v,job) };
  const valid = () => v.mode === "auto" && historyFor(v) === h;
  cx.spawn(async c => {
    try {
      const reply = await origin.rpc.call("automation.runs",{
        ...(job ? {job} : {}), ...(more ? {before:prior.next} : {}),
        limit:Math.max(keep || 0,v.autoPage === "history" ? 25 : 8), preview:true, expectedOwner:owner, ...origin.params });
      if (!valid()) return;
      if (!reply.runs.every(r => !job || r.automationId === String(job))) throw Error("別の予定の履歴です。");
      h.rows = more ? h.rows.concat(reply.runs) : reply.runs;
      h.next = reply.next;
    } catch(e) { if (valid()) h.error=String(e); }
    finally { h.loading=false; if (valid()) c.notify(); }
  });
}

export function openRun(v,cx,job,id,preview=null) {
  const origin = scheduleOrigin(v);
  if (!origin || !job || !id) return;
  if (v.mode !== "auto") openJob(v,{ id:job });
  v.autoPage = "history";
  v.editorFocus.focus();
  v.jobExecution = Number(id);
  v.selectedRun = String(id);
  const state = v.runDetail = { origin,job,run:preview,loading:true };
  if (!historyFor(v)) loadHistory(v,cx);
  const valid = () => v.mode === "auto" && v.autoPage === "history" && v.jobExecution === Number(id) &&
    v.runDetail === state && stillHere(v,origin) && (!v.focusJob || v.focusJob === job);
  cx.spawn(async c => {
    const read = async preview => {
      const reply = await origin.rpc.call("automation.runs",{
        job,execution:Number(id),preview,expectedOwner:owner,...origin.params });
      if (!valid()) return;
      if (reply.run?.automationId !== String(job) || reply.run.id !== String(id)) throw Error("実行記録を確認できません。");
      state.run=reply.run;
    };
    try {
      await read(true);
      if (valid() && state.run.outputSnapshot?.truncated) await read(false);
    } catch(e) { if(valid()) state.error=String(e); }
    finally { state.loading=false; if (valid()) c.notify(); }
  });
}

export function historyKey(v,event,cx) {
  if (v.mode !== "auto" || v.automation || v.popup || v.openModels || v.confirm || v.jobMenu ||
      v.busy || !v.active || !v.editorFocus.is_focused() || Object.values(event.modifiers || {}).some(Boolean)) return false;
  const h = historyFor(v), key = event.keystroke;
  if (v.autoPage === "history" && v.jobExecution && key === "escape") {
    v.runDetail = v.jobExecution = null;
    return true;
  }
  if (!h || h.error || !["list","history"].includes(v.autoPage)) return false;
  const rows = v.autoPage === "history" ? visibleRuns(v) : h.rows.slice(0,8);
  if (!rows.length) return false;
  const selected = rows.find(r => r.id === v.selectedRun) || rows[0];
  if (v.jobExecution) {
    if (!["j","k"].includes(key)) return false;
    const id = moveRun(rows, selected.id, key === "j" ? 1 : -1);
    if (id !== selected.id) openRun(v,cx,Number(rows.find(r => r.id === id).automationId),id,rows.find(r => r.id === id));
  } else if (key === "enter") openRun(v,cx,Number(selected.automationId),selected.id,selected);
  else if (["up","down"].includes(key)) v.selectedRun=moveRun(rows,selected.id,key === "down"?1:-1);
  else return false;
  return true;
}
