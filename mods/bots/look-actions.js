import { appendScheduleDraft, scheduleOrigin, stillHere } from "./automation-actions.js";
import { dateTime } from "./model.js";
import { draftKey } from "./chat-draft.js";

export const lookChoices = [
  ["every-4h","8:00〜20:00 の 4 時間ごと"],
  ["every-2h","8:00〜20:00 の 2 時間ごと"],
  ["twice-daily","8:00 と 13:00"],
  ["mornings","毎朝 8:00"],
];
export function lookSettings(saved) {
  let policy;
  try { policy = JSON.parse(saved?.policy || "{}"); } catch { policy = {}; }
  return { on: policy?.on !== false, weekdaysOnly: policy?.weekdaysOnly !== false,
    focus: typeof policy?.focus === "string" ? policy.focus : "",
    every: lookChoices.some(([k])=>k===policy?.every) ? policy.every : "every-4h" };
}
export function looked(state = {}) {
  if (state.running) return "見回り中…";
  if (!state.lastLookedAt) return state.nextAt ? "初回予定　"+dateTime(state.nextAt)
    : "最初のチャットの後に見回りを始めます。";
  return dateTime(state.lastLookedAt)+"　"+Math.max(1,Math.round((state.tookMs || 0)/60000))+
    " 分　提案 "+(state.count || 0)+" 件"+(state.error ? "　"+state.error : "");
}

const matches = (v,ctx)=>v.active && stillHere(v,ctx.origin) && v.cid===ctx.chat &&
  v.bot?.id===ctx.viewer && v.navigationStamp===ctx.visit && v.mode===ctx.mode &&
  v.data.bots.some(b=>b.id===ctx.bot && !b.archived && !b.shareViewer);

export function lookPanel(v,b=v.bot) {
  if (!b || b.archived || b.shareViewer || !["claude","codex"].includes(b.agent)) return null;
  const origin=scheduleOrigin(v), saved=v.data.lookPolicies?.find(r=>r.bot===b.id);
  const state=saved?.state || {}, settings=lookSettings(saved);
  const key=JSON.stringify([v.host.key,v.data.environmentId,v.data.root,b.id]);
  const panels=v.lookPanels ??= new Map();
  let local=panels.get(key);
  if (!local || local.rpc!==v.rpc || local.session!==v.rpc?.session || local.visit!==v.navigationStamp || local.mode!==v.mode) {
    const initial=new Set((v.data.suggestions || []).filter(r=>r.bot===b.id && r.kind==="look" && !r.seen).map(r=>r.id));
    local={rpc:v.rpc,session:v.rpc?.session,visit:v.navigationStamp,mode:v.mode,initial,seenAt:state.seenAt ?? saved?.seen_at ?? 0};
    panels.set(key,local);
  }
  const running=!!(state.running || local.pending==="now");
  const rows=settings.on ? (v.data.suggestions || []).filter(r=>r.kind==="look" && r.bot===b.id).sort((a,b)=>a.id-b.id) : [];
  const fresh=r=>local.initial.has(r.id) || r.created>local.seenAt;
  return {origin,key,local,rows,state,settings,running,fresh,bot:b.id,viewer:v.bot?.id,chat:v.cid,
    visit:v.navigationStamp,mode:v.mode,disabled:!origin || !v.active,paused:!!b.paused,
    canRun:!!origin && v.active && !b.paused && !running && settings.on};
}

export function markLookSeen(v,cx,p,visible) {
  const unread=p.rows.filter(r=>!r.seen);
  const through=unread[unread.length-1]?.id;
  if (!through || !cx || p.disabled || p.local.reading===through || Date.now()<p.local.retryAt || p.local.fold || !visible()) return;
  p.local.reading=through;
  cx.spawn(async c=>{
    await c.sleep(0);
    if (!matches(v,p) || p.local.fold || !visible()) {p.local.reading=null;return;}
    try {
      await p.origin.rpc.call("bots.upNext.seen",{...p.origin.params,botId:p.bot,through});
    } catch(e) {
      if (p.local.reading===through) {
        p.local.reading=null;
        p.local.retryAt=Date.now()+5000;
      }
      if (matches(v,p)) {v.error=String(e);c.notify();}
    }
  });
}

export function changeLook(v,cx,p,action,item) {
  if (!matches(v,p) || p.local.pending || action==="now" && !p.canRun) return;
  const card=item && v.data.suggestions?.find(r=>r.bot===p.bot && r.id===item.id && r.kind==="look");
  if (item && (!card || item.body!==card.body || card.source!==item.source)) {
    v.error="提案が変わりました。もう一度確認してください。";
    return;
  }
  const home=()=>v.data.chats.find(h=>h.kind==="home" && h.bot===p.bot && !h.closed);
  const target=home()?.id;
  if (action==="start" && !target) {v.error="元のボットのホームを開けません。";return;}
  const method=action==="now" ? "bots.lookAround.lookNow" :
    action==="toggle" ? "bots.lookAround.set" : "bots.suggestions."+action;
  const params={...p.origin.params,botId:p.bot};
  const drafts=v.drafts;
  const key=action==="start" && draftKey(v.host,v.data,home());
  if (action==="start") params.expectedHome=target;
  if (action==="toggle") params.on=!p.settings.on;
  if (item) {params.suggestionId=String(item.id);params.expectedSource=item.source;}
  p.local.pending=action;
  p.local.menu=false;
  cx.spawn(async c=>{
    try {
      const result=await p.origin.rpc.call(method,params);
      if (action==="start" && result.ask && (!matches(v,p) || target!==home()?.id)) {
        // The original pane can stay open while another host is selected.
        // Its close handler saves the input again, so keep it in sync with the draft.
        const input=v.inputs.message;
        const ownsInput=()=>key && v.drafts===drafts && drafts.key===key && v.inputs.message===input &&
          v.cid===target && v.chat?.bot===p.bot && draftKey(v.host,v.data,v.chat)===key;
        if (ownsInput()) drafts.edit(input.value());
        drafts.returnMessage(key,result.ask,[]);
        if (ownsInput()) input.set_value(drafts.state.body);
        return;
      }
      if (!matches(v,p)) return;
      if (action==="start") {
        if (!result.ask) throw Error("元のボットのホームを開けません。");
        appendScheduleDraft(v,c,p.bot,result.ask);
      }
      if (action==="now" && (!result.started || result.errors?.length))
        throw Error(result.errors?.join(" / ") || "見回りを開始できませんでした。");
    } catch(e) {
      if (matches(v,p)) v.error=String(e);
    } finally {
      p.local.pending=null;
      if (stillHere(v,p.origin)) {v.reload(c);c.notify();}
    }
  });
}
