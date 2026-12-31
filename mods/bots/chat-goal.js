// An agent-reported goal does not imply a host-controlled goal API.
export function goalReport(v) {
  const status=v.data.composerGoal, s=v.compose;
  if (!s || v.room || v.closed || v.bot?.shareViewer || v.chat?.id!==v.cid || v.bot?.id!==v.chat.bot ||
      s.key!==v.drafts.key || s.host!==v.host.key || s.environment!==v.data.environmentId ||
      s.root!==v.data.root || status?.chat!==v.cid || status.agent!==v.chat.agent) return;
  return status;
}
export function goalCapability(v) {
  if (v.chat?.kind==="home" && (v.chat.pending_agent!=null || v.chat.switch_permission!=null)) return null;
  const report=goalReport(v);
  return !v.offline && report?.builtin===true && ["agy","grok"].includes(report.agent) &&
    typeof report.live==="string" && report.live ? report.live : null;
}
export function goalObjective(raw) {
  const prefix=/^\/goal(?:\s+([\s\S]*))?$/i.exec(raw.trimEnd());
  return prefix ? (prefix[1] || "").trim() : raw.trim();
}
export function goalError(v,raw) {
  const mode=v.drafts.state.goal;
  if (!mode || v.room) return "";
  if (!goalObjective(raw)) return "目標を入力してください。";
  if (v.drafts.state.files.length) return "目標を設定する前に添付を外してください。";
  if (mode!==goalCapability(v)) return "目標の入力先が変わりました。目標を解除し、選び直してください。";
  return "";
}
const goalLabels = {
  active:"進行中", paused:"一時停止", blocked:"中断", usageLimited:"上限に到達", budgetLimited:"上限に到達",
};
export function visibleGoal(v) {
  const report=goalReport(v), goal=report?.goal;
  const label=goalLabels[goal?.status];
  if (!goal?.objective || typeof label!=="string") return;
  const available=!!goalCapability(v);
  const canChange=available && !v.busy && !v.editQueue && !v.rewinding && !v.compose?.composing &&
    !v.bot.paused && !v.chat.closed && v.canUseComposer();
  const resume=report.agent==="grok" && ["paused","blocked","usageLimited"].includes(goal.status);
  const elapsed=Math.max(0,goal.seconds||0)+(v.chat.running && goal.status==="active" ?
    Math.max(0,Math.floor((Date.now()-Math.max(goal.reported,v.compose.goalStarted || goal.reported))/1000)) : 0);
  return {goal, label, scope:report.live, elapsed, canChange, resume:available && resume, clear:available};
}

export function changeGoal(v,cx,status,action,origin,nonce) {
  const current=visibleGoal(v);
  if (!origin || !v.active || !current?.canChange || current.goal!==status.goal ||
      current.scope!==status.scope || (action!=="clear" && !(action==="resume" && current.resume))) return;
  v.request(cx,"chat.sendGoal",{...origin,goalScope:status.scope,goalAction:action,expectedGoal:status.goal,
    body:"/goal "+action,steer:false,nonce,attachments:[]});
}

export function contextUsage(v) {
  const usage=goalReport(v)?.usage;
  if (!Number.isSafeInteger(usage?.used) || usage.used<=0 || !Number.isSafeInteger(usage.window) || usage.window<=0) return;
  return { percent:Math.round(usage.used*100/usage.window), detail:"コンテキスト　"+usage.used+" / "+usage.window+" トークン" };
}
