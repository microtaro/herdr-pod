import { composeScope, selection, queueFor, pendingHomeSwitch } from "./queue-model.js";

// A setting belongs to the selected conversation, never to the last message.
function descriptor(row, chat) {
  return row && chat && row.chat===chat.id && row.agent===chat.agent && ["claude","codex"].includes(row.agent) &&
    ["plan","default"].includes(row.mode) && Number.isSafeInteger(row.version) && row.version>=0 &&
    typeof row.enabled==="boolean" && (row.canExit===undefined || typeof row.canExit==="boolean");
}
export function selectedMode(v) {
  const s=v.compose, ch=v.chat, row=v.data?.composerMode;
  if (!s || !descriptor(row,ch) || !["home","chat"].includes(ch.kind) || v.room || ch.room || ch.closed ||
      v.closed || !v.active || v.bot?.shareViewer || v.bot?.archived || v.bot?.id!==ch.bot || v.cid!==ch.id ||
      s.chat!==ch.id || s.key!==v.drafts.key || s.host!==v.host.key || s.root!==v.data.root ||
      s.environment!==v.data.environmentId || v.host.environmentId && v.host.environmentId!==s.environment) return;
  // A snapshot requested before a successful change may arrive during reload.
  const known=s.confirmedMode;
  return known && known.rpc===v.rpc && known.scope===composeScope(v) && known.row.version>row.version ? known.row : row;
}
export function composerMode(v) {
  const next=v.compose?.nextAgent;
  if (!pendingHomeSwitch(v.chat) && !v.chat?.staged_target && (!next || next.agent===v.chat?.agent)) return selectedMode(v);
}
export function modeCommand(v,raw) {
  if (v.room || v.drafts.state.goal || v.editQueue) return;
  const token=/^\/(plan|default)(?=\s|$)/i.exec(raw);
  if (!token) return;
  const mode=token[1].toLowerCase();
  if (mode==="default" && v.chat?.agent!=="codex") return;
  return {mode,prompt:raw.slice(token[0].length).trim()};
}
export function canChangeMode(v,row,mode,withText=false) {
  return !!row && (row.enabled || mode==="default" && !withText && row.canExit===true && row.mode==="plan") &&
    !!selection(v) && !!v.rpc && v.ready && !v.busy && !v.bot.paused && !v.editQueue && !v.rewinding &&
    !v.compose.pending && !v.compose.stopping && !v.compose.composing && !v.compose.paste &&
    !v.composerSetup?.saving && !v.controlQueue?.saving && !queueFor(v)?.stopping && v.canUseComposer();
}
export function modeError(v,cmd,row) {
  if (!cmd) return "";
  if (!cmd.prompt && v.drafts.state.files.length) return "コマンドを送る前に添付を外してください。";
  if (cmd.prompt && v.compose?.nextAgent) return "Agent の指定を解除してからコマンドを送ってください。";
  if (cmd.prompt.startsWith("/")) return "計画モードの指定と別のコマンドは分けてください。";
  if (!canChangeMode(v,row,cmd.mode,!!cmd.prompt)) return "この会話では計画モードを変更できません。実行先と設定を確認してください。";
  return "";
}

// Capture the caller before scheduling the write. A successful option change
// may be observed in a snapshot before the corresponding RPC returns.
export function prepareModeChange(v,row,mode,withText=false) {
  const s=v.compose, rpc=v.rpc, scope=composeScope(v), origin=selection(v), stamp=v.navigationStamp;
  const state=v.drafts.state, text=v.inputs.message.value();
  const here=()=>!v.closed && v.active && s===v.compose && rpc===v.rpc && scope===composeScope(v) &&
    stamp===v.navigationStamp && selection(v) && v.canUseComposer() && !v.editQueue && !v.bot.paused;
  return async ()=>{
    const before=composerMode(v);
    if (!origin || !here() || before?.version!==row.version || before.mode!==row.mode || !before.enabled &&
        !(mode==="default" && !withText && before.canExit && before.mode==="plan"))
      throw Error("会話の設定が変わりました。開き直してください。");
    origin.expectedChat.interactionVersion=row.version;
    const result=await rpc.call("chat.setInteractionMode",{...origin,mode});
    const now=composerMode(v);
    if (!here() || !now || !descriptor(result,v.chat) || result.mode!==mode || result.version!==row.version+1 ||
        now.version!==row.version && (now.version!==result.version || now.mode!==mode))
      throw Error("計画モードの変更を確認できません。会話を開き直してください。");
    s.confirmedMode={row:result,rpc,scope};
    if (withText && (!result.enabled || s.composing || s.paste || state!==v.drafts.state || text!==v.inputs.message.value()))
      throw Error("設定または下書きが変わったため本文を送信しませんでした。");
    return result.version;
  };
}

// Standalone commands, picker selections and the chip never enqueue a post.
export function changeMode(v,cx,row,mode,accepted) {
  if (row!==composerMode(v) || !canChangeMode(v,row,mode)) return;
  const s=v.compose, rpc=v.rpc, scope=composeScope(v);
  const write=prepareModeChange(v,row,mode);
  v.composerMore=false;
  s.planHovered=false;
  v.inputs.message.focus();
  v.error="";
  v.busy=true;
  cx.spawn(async c=>{
    try {
      await write();
      if (!s.composing && !s.paste) accepted?.();
    } catch(error) {
      if (!v.closed && v.active && s===v.compose && rpc===v.rpc && scope===composeScope(v)) v.error=String(error);
    } finally {
      v.busy=false;
      if (!v.closed) {
        if (rpc===v.rpc) v.reload(c);
        c.notify();
      }
    }
  });
}
