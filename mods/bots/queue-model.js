import { composerPermission } from "./launch-options.js";
import { nonce } from "./model.js";

export function individualSendOrigin(host, data) {
  if (!data.root || !data.environmentId || (host.environmentId && host.environmentId !== data.environmentId)) return null;
  return { expectedRoot: data.root, expectedEnvironment: data.environmentId };
}

export function composeScope(v) {
  const c=v.chat;
  return JSON.stringify([v.host?.key,v.data.environmentId,v.data.root,v.drafts.key,v.cid,
    c?.bot,c?.session,c?.launch,c?.cwd,c?.agent,c?.model,c?.agent_effort,c?.service_tier,c?.permission_choice,c?.switch_permission,c?.pending_agent,
    v.bot?.revision,v.bot?.permission,v.bot?.agent]);
}
export function selection(v) {
  const origin = individualSendOrigin(v.host, v.data);
  if (!origin || v.offline || v.bot?.shareViewer || v.bot?.archived || !v.cid || v.chat?.id !== v.cid || v.bot?.id !== v.chat.bot || v.room) return;
  return { ...origin, chat: v.cid, botId: v.bot.id,
    expectedChat:{...Object.fromEntries(["session","launch","cwd","agent","model","agent_effort","service_tier","permission_choice"]
      .map(key=>[key,v.chat[key]??null])),
      ...(["home","chat"].includes(v.chat.kind) ? {botRevision:v.bot.revision,
        effectivePermission:composerPermission(v.chat,v.bot)} : {})} };
}

export function pendingHomeSwitch(chat) {
  return chat?.kind==="home" && (chat.pending_agent!=null || chat.switch_permission!=null);
}
export function chooseQueueAgent(v,agent) {
  const s=v.compose;
  if (!s || !selection(v) || v.busy || v.editQueue || s.pending) return;
  if (agent && (pendingHomeSwitch(v.chat) || !queueFor(v) || !v.agentOptions?.some(a=>a.agent===agent && a.installed))) return;
  s.nextAgent=agent ? {agent,scope:composeScope(v)} : null;
  s.agentMenu=false;
}
export function queueAgent(v,p) {
  const target=v.compose?.nextAgent;
  if (!target) return;
  if (pendingHomeSwitch(v.chat)) return "ホームの切替待ちです。次の発言の Agent 指定を解除してください。";
  if (!selection(v) || target.scope!==composeScope(v) ||
      !v.agentOptions?.some(a=>a.agent===target.agent && a.installed))
    return "会話または実行条件が変わりました。次の Agent を選び直してください。";
  if (p.goalScope || p.body.trimStart().startsWith("/")) return "Agent の指定を解除してからコマンドを送ってください。";
  p.targetSelection={agent:target.agent};
}
export function queueFor(v) {
  const q=v.data.queue;
  return !v.room && q?.chat===v.cid && Array.isArray(q.cards) && q.version ? q : null;
}
function current(v,scope,rpc) {
  return !v.closed && v.rpc===rpc && composeScope(v)===scope;
}
export function layoutQueue(v,q,focused) {
  const s=v.compose;
  const n=q?.cards.length || 0;
  if (!n) {
    s.fold=s.opened=s.all=false;
    return {expanded:false};
  }
  const available=(v.conversationHeight || v.height || 720)-(q.asking?490:360);
  const cap=Math.max(1,Math.min(6,Math.floor(available/32)));
  if (cap===6) s.all=false;
  const expanded=!s.fold && (available>=32 || !!(s.opened || v.editQueue || focused));
  const more=cap<6 && n>cap && !v.editQueue;
  const rows=s.move?.version===q.version ? s.move.rows : q.cards;
  return {expanded,cap,more,rows:more && !s.all?rows.slice(0,cap):rows};
}
export function queueTitle(q,expanded) {
  const reason=q.limit ? (q.scheduled?"自動再開予定":"上限の解除待ち") : ({split:"前の組の受付待ち",stopped:"停止",failed:"送信失敗",permission:"権限の変更",agent:"Agent を確認してください",lost:"端末の終了",restart:"再起動",clear:"履歴のクリア"})[q.pause]
    || "";
  const count=q.cards.length;
  return [q.pause?"一時停止中":"送信待ち",reason,(!q.pause && count>1 || q.pause && !expanded) && count+"件"].filter(Boolean).join(" ・ ");
}
export function queueSendLabel(m) {
  if (m.interrupt) return "中断して送信";
  return m.retry && !m.steerable ? "再試行" : m.steerable ? "実行中に追記" : "送信";
}
export function planMove(rows,id,to) {
  const moving=rows.filter(r=>r.movable);
  const first=moving.findIndex(r=>r.id===id);
  const last=moving.findIndex(r=>r.id===to);
  if (first<0 || last<0 || first===last) return;
  moving.splice(last,0,moving.splice(first,1)[0]);
  let index=0;
  return {anchor:last<first ? {beforeMessageId:to} : {afterMessageId:to},
    rows:rows.map(r=>r.movable?moving[index++]:r)};
}
// Use one receipt per unresolved post. A lost response is never permission to
// resend automatically, and changing hosts must not erase the original nonce.
export function dropQueued(v,cx,drag,to) {
  const q=queueFor(v);
  if (!q || !drag || drag.scope!==composeScope(v)) return;
  const from=q.cards.find(r=>r.id===drag.id && r.fingerprint===drag.fingerprint);
  if (!from || q.version!==drag.version || !q.cards.some(r=>r.id===to)) {
    v.error="順番が変更されました。確認し直してください。";
    v.reload(cx);
    return;
  }
  performQueue(v,cx,q,"move",from,to);
}
function submissionKey(v) {
  return JSON.stringify([v.host?.key,v.data.environmentId,v.data.root,v.drafts.key,v.cid,v.chat?.bot]);
}
function forgetReceipt(v,key,id) {
  const pending=v.queueReceipts?.get(key);
  if (!pending || !id) return;
  for (const [signature,item] of pending) if (item.nonce===id) pending.delete(signature);
  if (!pending.size) v.queueReceipts.delete(key);
}
function withdrawn(r) {
  return r.deleted || r.disposition==="withdrawn" || r.status==="withdrawn" || r.outcome==="withdrawn";
}
export function unconfirmed(v) {
  const pending=v.queueReceipts?.get(submissionKey(v));
  if (!pending?.size) return;
  const seen=new Set([...(v.data.messages || []),...(queueFor(v)?.cards || [])]
    .filter(m=>m.chat===v.cid).map(m=>m.nonce));
  const waiting=[...pending.values()].filter(item=>!item.resolved && (item.removing || !seen.has(item.nonce)));
  return waiting.find(item=>!item.exhausted) || waiting[0];
}
export function checkSubmission(v,cx,again=false) {
  const item=unconfirmed(v);
  const key=submissionKey(v),s=v.compose,rpc=v.rpc;
  if (!item || item.checking || item.exhausted && !again || !selection(v) || v.busy) return;
  const sameReceipt=()=>v.queueReceipts?.get(key)?.get(item.signature)===item;
  item.exhausted=false;
  item.checking=true;
  cx.spawn(async c=>{
    try {
      // Only read the original receipt. Never resend on a timeout.
      for (const wait of [0,1000,2000,4000,8000,15000,30000]) {
        await c.sleep(wait);
        const here=()=>!v.closed && v.active && v.rpc===rpc && v.compose===s && submissionKey(v)===key && selection(v);
        if (!here() || item!==unconfirmed(v)) return;
        let r;
        try {r=await rpc.call("chat.queue",{...selection(v),action:"status",nonce:item.nonce});}
        catch {continue;}
        if (!sameReceipt()) return;
        if (withdrawn(r)) forgetReceipt(v,key,item.nonce);
        if (!here()) return;
        if (r.status==="missing" || r.status==="pending") continue;
        let refusal;
        if (item.removing && (r.status==="queued" || r.status==="returned") &&
            r.message && r.fingerprint && r.destination===v.cid) {
          try {
            const removed=await rpc.call("chat.queue",{...selection(v),id:r.message,fingerprint:r.fingerprint,
              action:"cancel",operationId:item.cancelId});
            if (!sameReceipt()) return;
            if (withdrawn(removed)) {
              forgetReceipt(v,key,item.nonce);
              r.status="withdrawn";
            } else if (removed.disposition==="dispatched") r.status="sent";
            else refusal="取り消せませんでした。送信状況を確認してください。";
          } catch (e) {
            if (!sameReceipt()) return;
            if (["agent_session_operation_unknown","remote_runtime_unavailable"].includes(e.code)) continue;
            refusal="取り消せませんでした。"+String(e);
          }
          if (!here()) return;
        }
        item.resolved=true;
        v.error=refusal || ({accepted:"担当が受け取りました。",sent:"送信済みです。",queued:"送信待ちに登録されています。",
          returned:"停止のため保留されています。",withdrawn:"取り消されています。",failed:"送信に失敗しました。"
        })[r.status] || "担当への到達を確認できません。再送する前に実行結果を確認してください。";
        v.reload(c);
        return;
      }
      item.exhausted=true;
    } finally {
      item.checking=false;
      if (!v.closed && v.compose===s) c.notify();
    }
  });
}
export function beginSubmission(v,op,params,beforeSend) {
  if (!params.nonce || !params.expectedChat || params.importPlan!=null ||
      !["chat.sendChecked","chat.sendReferenced"].includes(op)) return;
  const key=submissionKey(v), s=v.compose;
  const signature=JSON.stringify([op,params.body,params.attachments,params.references,params.targetSelection,params.stagedTarget,params.skills]);
  const prior=v.queueReceipts?.get(key)?.get(signature);
  // A replay would acknowledge the very row that cancellation can still delete.
  // Only the next explicit submission after withdrawal may use a new number.
  if (prior?.removing && !prior.resolved) {
    prior.exhausted=false;
    return {async send(){
      if (s===v.compose && submissionKey(v)===key && !v.closed && v.active &&
          v.queueReceipts?.get(key)?.get(signature)===prior && !prior.resolved)
        v.error="取消結果を確認してから、もう一度送信してください。";
      return null;
    }};
  }
  if (!s || !queueFor(v) && !beforeSend && !prior) return;
  const receipts=(v.queueReceipts ||= new Map());
  if (prior) {
    params.nonce=prior.nonce;
    if (prior.interactionVersion!=null) params.expectedChat.interactionVersion=prior.interactionVersion;
  }
  const item={nonce:params.nonce,key,body:params.body,scope:composeScope(v),origin:selection(v),rpc:v.rpc,
    cancel() {
      item.removing=true;
      item.cancelId ||= nonce();
      if (!item.started) {item.cancelled=true;item.detach?.();}
    },
    beforeWrite() {item.started=true;},
    async send() {
      let posting=false;
      try {
        if (item.cancelled || !item.origin || !current(v,item.scope,item.rpc) || s!==v.compose || !v.active ||
            !selection(v) || params.chat!==item.origin.chat || params.botId!==item.origin.botId ||
            params.expectedRoot!==item.origin.expectedRoot || params.expectedEnvironment!==item.origin.expectedEnvironment)
          return null;
        // A lost receipt reuses the admitted version. Repeating the setting
        // write would undo a later change from another window.
        if (beforeSend && !prior) {
          params.expectedChat.interactionVersion=await beforeSend();
          if (item.cancelled || s!==v.compose || !current(v,item.scope,item.rpc) || !v.active || !selection(v)) return null;
        }
        posting=true;
        const r=await item.rpc.call(op,params,undefined,item);
        if (item.cancelled && !r) return null;
        const canceled=()=>{
          forgetReceipt(v,key,item.nonce);
          if (s===v.compose && current(v,item.scope,item.rpc)) v.error="取り消されています。";
          return null;
        };
        if (withdrawn(r)) return canceled();
        forgetReceipt(v,key,item.nonce);
        if (item.removing && r?.message && r.fingerprint) {
          try {
            const result=await item.rpc.call("chat.queue",{...item.origin,id:r.message,fingerprint:r.fingerprint,
              action:"cancel",operationId:item.cancelId});
            if (withdrawn(result)) return canceled();
            const warning=notice(result);
            if (warning) r.warnings=[...(r.warnings||[]),warning];
          } catch (error) {
            if (error.requestSent!==false && ["agent_session_operation_unknown","remote_runtime_unavailable"].includes(error.code)) {
              throw error;
            }
            r.warnings=[...(r.warnings||[]),"取り消せませんでした。送信状況を確認してください。"+String(error)];
          }
        }
        if (params.targetSelection?.agent===s.nextAgent?.agent) s.nextAgent=null;
        return r;
      } catch (error) {
        if (posting && error.requestSent!==false && ["agent_session_operation_unknown","remote_runtime_unavailable"].includes(error.code)) {
          const pending=receipts.get(key) || new Map();
          pending.set(signature,{signature,nonce:item.nonce,removing:item.removing,cancelId:item.cancelId,
            interactionVersion:params.expectedChat.interactionVersion});
          receipts.set(key,pending);
        } else if (posting && prior?.interactionVersion!=null && error.requestSent!==false &&
            error.message?.startsWith("interactionVersionChanged:")) {
          // The host checks for an existing post before returning this refusal.
          // Release the number, but only a new user action may submit again.
          forgetReceipt(v,key,item.nonce);
          throw Error("前の送信は未受付です。計画モードを確認し、もう一度送信してください。");
        }
        throw error;
      } finally {
        if (s.submission===item) s.submission=null;
      }
    }
  };
  s.submission=item;
  return item;
}
export function canBatch(v,q) {
  return !!(q && q.batch && q.cards.length>=2 && q.version && q===queueFor(v) && v.active &&
    !v.loadingKey && !v.reloadPending && !v.page && !v.busy && !v.rewinding && !v.editQueue &&
    !v.compose?.move && !v.compose?.pending && !unconfirmed(v) && !v.compose?.submission && !v.compose?.stopping &&
    !v.confirm && !v.bot.paused && !v.chat.closed && selection(v) &&
    !q.stopping && (!q.limit || q.cards[0]?.another) && !q.asking && !q.scheduled && q.cards.every(m=>m.role==="owner" && m.movable &&
      m.fingerprint && !m.command && !m.held && !m.editing && m.steer!==2 && (!q.turn || m.steerable)));
}
function notice(r) {
  if (r?.errors?.length) return "記録しました。配送を確認してください。"+r.errors.join("、");
  if (r?.status==="gone") return r.disposition==="dispatched"?"すでに送信されました。":"待ち行列にありません。";
  if (r?.status==="stale") return "順番が変更されました。確認し直してください。";
  if (r?.resumed===false) return "再開する発言がありません。";
}
export function batchRequest(s,q) {
  const payload={version:q.version,ids:q.cards.map(m=>m.id),turn:q.turn};
  if (q.liveTurnId) Object.assign(payload,{liveTurnId:q.liveTurnId,generation:q.generation});
  const key=JSON.stringify(payload);
  if (s.batch?.key!==key) s.batch={key,id:nonce()};
  return {...payload,operationId:s.batch.id};
}
export async function clearQueue(q,rpc,origin,onWithdraw) {
  const cards=q.cards.filter(m=>m.clearable && m.steer!==2 && ["owner","automation"].includes(m.role));
  let sent=0, failed=0, next=0;
  async function remove() {
    while (next<cards.length) {
      const m=cards[next++];
      try {
        const result=await rpc.call("chat.queue",{...origin,id:m.id,action:"cancel",fingerprint:m.fingerprint,operationId:nonce()});
        if (result.disposition==="dispatched") sent++;
        else if (withdrawn(result)) onWithdraw?.(m);
        else failed++;
      } catch {failed++;}
    }
  }
  await Promise.all(Array.from({length:Math.min(cards.length,8)},remove));
  return [sent && sent+"件は送信済みです。",failed && failed+"件を削除できませんでした。"].filter(Boolean).join(" ");
}
export function performQueue(v,cx,q,action,m,to,head=false) {
  const origin=selection(v), s=v.compose;
  if (!origin || !s || !v.active || v.closed || v.busy || v.rewinding || v.bot.paused || v.chat.closed ||
      !q || queueFor(v)!==q || s.pending || s.stopping || v.editQueue?.saving ||
      m && (!q.cards.includes(m) || m.chat!==v.cid || m.id===v.editQueue?.id)) return;
  const rpc=v.rpc,scope=composeScope(v),key=submissionKey(v);
  const payload={...origin,action,operationId:nonce()};
  if (m) Object.assign(payload,{id:m.id,fingerprint:m.fingerprint});
  if (action==="interrupt") {
    if (!q.interruptible || q.stopping || !q.liveTurnId || !q.generation || !q.turn || v.editQueue) return;
    Object.assign(payload,{turn:q.turn,generation:q.generation,liveTurnId:q.liveTurnId});
  } else if (action==="move") {
    const move=planMove(q.cards,m.id,to);
    if (!move) return;
    Object.assign(payload,move.anchor,{version:q.version});
    s.move={...move,version:q.version};
  } else if (action==="sendAll") {
    if (!canBatch(v,q)) return;
    Object.assign(payload,batchRequest(s,q));
  } else if (action==="resume") {
    if (q.limit || q.permissions===false || v.editQueue) return;
    payload.version=q.version;
  } else if (action==="clear") {
    if (v.editQueue || !q.limit && !q.pause) return;
  } else if (action==="send") {
    if (!m.sendable || q.asking || q.limit && !m.another || head && m.interrupt) return;
    Object.assign(payload,{head,turn:q.turn,version:q.version});
    if (m.interrupt) Object.assign(payload,{generation:q.generation,liveTurnId:q.liveTurnId});
  }
  const live=()=>current(v,scope,rpc) && v.compose===s && v.active;
  v.error="";
  s.pending=action;
  cx.spawn(async c=>{
    try {
      const forget=card=>forgetReceipt(v,key,card.nonce);
      const result=action==="clear"?null:await rpc.call("chat.queue",payload);
      if (action==="cancel" && withdrawn(result)) forget(m);
      const warning=action==="clear"?await clearQueue(q,rpc,origin,forget):notice(result);
      if (live() && warning) v.error=warning;
    } catch (e) {
      if (action==="sendAll" && !["agent_session_operation_unknown","remote_runtime_unavailable"].includes(e.code)) s.batch=null;
      if (live()) v.error=String(e);
    } finally {
      s.pending=null;
      s.move=null;
      if (live()) {v.reload(c); c.notify();}
    }
  });
}

// Each editor owns a private id. Release follows any request already in flight,
// including a hold that reached the server but lost its response.
function release(edit) {
  if (edit.releasing) return edit.releaseTask;
  edit.releasing=true;
  const send=()=>edit.rpc.call("chat.queue",{...edit.origin,action:"releaseEdit"});
  edit.releaseTask=Promise.resolve(edit.inflight).catch(()=>{}).then(send).catch(error=>console.warn("編集保留を解除できません",String(error)));
  return edit.releaseTask;
}
export async function finishQueue(v) {
  if (v.editQueue) closeEdit(v,true);
  await Promise.all(v.queueReleases || []);
}
function recover(v,edit) {
  if (edit.recovered || edit.text===(edit.saved??edit.message.body) || !edit.text.trim()) return;
  edit.recovered=true;
  try {
    v.drafts.returnMessage(edit.key,edit.text,[]);
    if (!v.closed && edit.key===v.drafts.key && edit.input!==v.inputs.message)
      v.inputs.message.set_value(v.drafts.state.body);
  } catch { v.error="編集中の本文を保存できませんでした。"; }
}
export function closeEdit(v,keep=false) {
  const edit=v.editQueue;
  if (!edit) return;
  edit.text=edit.input.value();
  if (edit.saving && !keep) { edit.closeRequested=true; return; }
  v.editQueue=null;
  edit.detached=true;
  edit.wake?.();
  if (keep && (!edit.saving || !edit.writing)) recover(v,edit);
  if (edit.rpc) {
    const pending=v.queueReleases ||= new Set();
    const task=release(edit);
    pending.add(task);
    task.finally(()=>pending.delete(task));
  }
  edit.input.release();
  if (!keep && v.drafts.key===edit.key && v.active) v.inputs.message.focus();
}
function lost(v,edit,status,c) {
  if (v.editQueue!==edit) return;
  if (status==="changed" && !edit.closeRequested && v.compose) {
    v.compose.reopen={id:edit.id,scope:edit.scope,old:edit.message.fingerprint};
  }
  closeEdit(v,true);
  v.error=status==="changed"?"別の画面で変更されました。元の会話に入力を戻しました。":
    status==="gone"?"送信または削除されました。":"編集できなくなりました。";
  v.reload(c);
}
export function lease(v,cx,edit) {
  if (!edit.message.fingerprint) return;
  Object.assign(edit,{scope:composeScope(v),rpc:v.rpc,acquiring:true,
    origin:{...selection(v),editor:v.queueEditor ||= nonce(),editId:nonce(),id:edit.id,fingerprint:edit.message.fingerprint}});
  cx.spawn(async c=>{
    while (!edit.detached) {
      if (!current(v,edit.scope,edit.rpc)) {
        if (v.editQueue===edit) closeEdit(v,true);
        break;
      }
      if (!edit.saving) {
        try {
          const r=await (edit.inflight=edit.rpc.call("chat.queue",{...edit.origin,action:edit.held?"renewEdit":"holdEdit"}));
          if (edit.detached) return;
          if (r.status==="expired"){edit.held=false;edit.acquiring=true;continue;}
          if (r.status!=="held"){lost(v,edit,r.status,c);return;}
          edit.held=true;
          edit.acquiring=false;
          edit.warning="";
        } catch {
          if (edit.detached) return;
          edit.warning="編集中の保留を確認できません。30秒後に再接続します。";
        }
        c.notify();
      }
      await Promise.race([c.sleep(30000),new Promise(resolve=>{edit.wake=resolve;})]);
      edit.wake=null;
    }
  });
}
export function saveEdit(v,cx,edit) {
  if (!edit.rpc || v.editQueue!==edit || edit.detached || edit.saving || edit.acquiring ||
      !edit.held || v.busy || v.compose?.pending || v.bot.paused || v.chat.closed ||
      !selection(v) || !current(v,edit.scope,edit.rpc)) return;
  edit.text=edit.input.value();
  if (!edit.text.trim() && !edit.message.attachments.length) return;
  if (edit.text===edit.message.body && !edit.unknown) return closeEdit(v);
  const submitted=edit.text;
  if (edit.message.agent && submitted.trimStart().startsWith("/")) {
    edit.warning="Agent を指定した発言はコマンドに変更できません。";
    return;
  }
  if (unescape(encodeURIComponent(submitted)).length>32000) {
    edit.warning="本文を32,000バイト以内にしてください。";
    return;
  }
  edit.saving=true;
  cx.spawn(async c=>{
    if (edit.detached) return;
    let ok=false;
    edit.writing=true;
    try {
      const r=await (edit.inflight=edit.rpc.call("chat.queue",{...edit.origin,action:"edit",body:submitted}));
      edit.saving=false;
      ok=["updated","unchanged"].includes(r.status);
      if (ok) edit.saved=submitted;
      if (edit.detached) return;
      if (ok) closeEdit(v,edit.input.value()!==submitted);
      else if (r.status==="expired") {edit.held=false;edit.acquiring=true;edit.wake?.();}
      else lost(v,edit,r.status,c);
    } catch (error) {
      edit.unknown ||= error.requestSent!==false && ["agent_session_operation_unknown","remote_runtime_unavailable"].includes(error.code);
      if (!edit.detached) edit.warning=String(error);
    } finally {
      edit.writing=false;
      edit.saving=false;
      if (edit.detached) {
        if (!ok || edit.text!==submitted) recover(v,edit);
        release(edit);
      } else if (edit.closeRequested) closeEdit(v,true);
      if (!v.closed && edit.key===v.drafts.key) { v.reload(c); c.notify(); }
    }
  });
}
