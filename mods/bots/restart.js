// Pin the operation to the exact host, store, conversation and saved marker.
// The user can switch tabs or reconnect while a file picker is still open.
import { profileOrigin } from "./profile.js";

export function ownerScope(v) {
  const where = profileOrigin(v), rpc = v.rpc, host = v.host, cid = v.cid, bot = v.bot?.id;
  if (!where || !cid || !bot || !rpc || v.bot.shareViewer) return null;
  return {
    where,
    current: () => !v.closed && !v.offline && v.active && v.rpc === rpc && v.host === host &&
      v.cid === cid && v.bot?.id === bot && !v.bot.shareViewer &&
      JSON.stringify(profileOrigin(v)) === JSON.stringify(where),
  };
}

export function restartRows(v) {
  const data = v.data?.restart;
  if (v.room || !data || v.offline || !ownerScope(v)) return [];
  return [...(data.sessions || []), ...(data.failed || [])].filter(r =>
    r.executionHostId === v.data.environmentId && r.marker &&
    v.data.chats.some(c => !c.closed && c.id === r.sessionId && c.bot === r.botId &&
      ["home","chat"].includes(c.kind)) &&
    v.data.bots.some(b => b.id === r.botId && !b.shareViewer));
}

export function restartRequest(v, scope, rows, dismiss = false) {
  if (!scope?.current() || v.busy || !rows.length) return null;
  const current = restartRows(v);
  if (!rows.every(row => (dismiss || row.retryable !== false) &&
    current.some(now => now.marker === row.marker && now.sessionId === row.sessionId &&
      now.botId === row.botId && now.outcome === row.outcome && now.retryable === row.retryable))) return null;
  return { ...scope.where, sessionIds:rows.map(r => r.sessionId),
    markers:Object.fromEntries(rows.map(r => [r.sessionId,r.marker])) };
}

const forms = new WeakMap();
export function promptForm(v, a, questions, inputs) {
  const key = JSON.stringify([v.data.environmentId,v.data.root,a.chat,a.id,a.message,a.created,a.questions]);
  if (forms.get(inputs)?.key !== key) {
    if (forms.has(inputs)) for (const input of inputs) input.set_value("");
    forms.set(inputs,{ key, answers:questions.map(q => ({questionId:q.id,optionIds:[],attachments:[]})) });
  }
  return forms.get(inputs).answers;
}

export function promptAnswers(form, questions, inputs) {
  return form.map((r,i) => {
    const entry={...r,optionIds:r.optionIds.slice(),attachments:r.attachments.slice()};
    if (questions[i].freeTextQuestionId && (inputs[i].value().trim() || questions[i].freeTextInput?.allowEmpty && !entry.optionIds.length && !entry.attachments.length))
      entry.other=inputs[i].value();
    return entry;
  });
}

export function chooseOption(item, question, option) {
  if (!question.multiSelect) item.optionIds = item.optionIds.includes(option.id) ? [] : [option.id];
  else item.optionIds = item.optionIds.includes(option.id) ?
    item.optionIds.filter(id => id !== option.id) : item.optionIds.concat(option.id);
}

export function denial(c,a,text) {
  return c.agent==="claude" ? {allow:false,feedback:text} :
    {chat:a.chat,dispatch:undefined,allow:false,alternative:text};
}

export function workerQuestionTarget(v,a,c,assignment) {
  const scope=ownerScope(v), dispatch=assignment?.id;
  return () => !!(scope?.current() && !v.busy && dispatch && v.cid===c.parent &&
    v.data.chats.some(row=>row.id===a.chat && !row.closed && row.bot===v.bot.id &&
      row.kind==="worker" && row.parent===v.cid && row.item===c.item) &&
    v.data.dispatches?.some(row=>row.id===dispatch && row.worker===a.chat && !row.ended &&
      row.parent===v.cid && row.item===c.item && row.state==="running") &&
    v.data.approvals?.some(row=>row.id===a.id && row.chat===a.chat &&
      row.message===a.message && row.created===a.created));
}
