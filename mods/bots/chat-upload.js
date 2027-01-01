// Pending sources stay on the desktop. Only a fresh picker, drop or paste
// may authorize a read. Never upload paths recovered from draft storage.
import { groupMessageId } from "./model.js";
import { composeScope, selection } from "./queue-model.js";

const pair = v => v.fleet?.panels.find(p=>p.host.primary)?.data?.offerBindings?.[v.host.environmentId];
export function uploadProblem(v) {
  if (!v.host.machine || v.room) return "";
  if (v.offline) return "接続が切れています。再接続してから添付してください。";
  if (!v.host.environmentId || v.host.environmentId !== v.data.environmentId)
    return "登録済みの実行先を選んでください。";
  if (!pair(v) || v.data.chatUploads !== 1)
    return "添付を送るには両方の Pod を更新してください。";
  if (!v.ready || !v.data.offerRuntime || !v.data.root) return "添付の送信先を確認中です。";
  const expected=v.data.offerRuntime, live=v.rpc?.offerRuntime;
  if (live!==undefined && (live?.kind!==expected.kind || live?.id!==expected.id))
    return "添付先が再起動しました。会話を開き直してください。";
  return "";
}
export const route = (v) => ({
  attachmentRuntime:v.data.offerRuntime, attachmentBinding:pair(v),
});
export const uploadScope = v => JSON.stringify([composeScope(v),route(v)]);
const title = path => path.split(/[\\/]/).pop();
export function stored(v,path) {
  const norm = value => value.replaceAll("\\","/");
  const root=norm(v.data.root).replace(/\/$/,"")+"/";
  const file=norm(path);
  if (!file.startsWith(root)) return false;
  return /^(?:attachments\/[a-f0-9]{64}\.(?:png|webp|gif|jpg)|agent-session-attachments\/[a-f0-9-]{36}\/[^/]+)$/i.test(file.slice(root.length));
}

export function cancelTransfers(s) {
  if (!s) return;
  s.transferWait=null;
  for (const entry of s.attach?.values() || []) entry.cancel?.();
}

// Bulk retry is restricted to the same live selection. Do not promote
// restored disk paths, renamed peers, or a new session to a fresh choice.
export function retryable(v) {
  const s=v.compose;
  if(!s || !v.host.machine || v.room || !v.active || v.closed || s.key!==v.drafts.key ||
      v.busy || s.transferWait || s.pending || s.composing || v.editQueue || uploadProblem(v))return [];
  const scope=uploadScope(v);
  return v.drafts.state.files.filter(path=>{
    const entry=s.attach.get(path);
    return entry?.error && entry.selected && !entry.reselect && !entry.cancel && entry.scope===scope;
  });
}

// Queue before the first yield, so a slow distro at the head of a drop
// doesn't occupy every slot when local files or other distros are waiting.
const lanes = new Map();
export function intakeSlot(composer,path,remote) {
  const key=JSON.stringify([remote,composer.environment]);
  const lane=lanes.get(key) || {limit:remote?6:8,active:0,waiting:[],sources:new Map()};
  lanes.set(key,lane);
  const distro=/^\\\\(?:(?:[?.]\\UNC\\)?(?:wsl\.localhost|wsl\$))\\([^\\]+)/i.exec(path)?.[1].toLowerCase() || "";
  const batch=composer.intake ||= {active:0,shared:0};
  const ticket={batch,distro};
  lane.waiting.push(ticket);
  function admit() {
    while (lane.active<lane.limit) {
      let next;
      for (const item of lane.waiting) {
        const {batch,distro}=item;
        if (batch.active >= (remote?3:4)) continue;
        const used=lane.sources.get(distro)||0;
        if (distro && (remote ? used>=3 || lane.active-(lane.sources.get("")||0)>=5 : batch.shared>=3)) continue;
        next ||= item;
        if (!used) { next=item; break; }
      }
      if (!next) return;
      lane.waiting.splice(lane.waiting.indexOf(next),1);
      lane.active++;
      lane.sources.set(next.distro,(lane.sources.get(next.distro)||0)+1);
      next.batch.active++;
      if (next.distro) next.batch.shared++;
      next.running=true;
      next.resume?.();
    }
  }
  return {
    take() {
      admit();
      if (!ticket.running) return new Promise(resolve=>{ticket.resume=resolve;});
    },
    release() {
      if (ticket.running) {
        lane.active--;
        batch.active--;
        if (distro) batch.shared--;
        const left=lane.sources.get(distro)-1;
        if (left) lane.sources.set(distro,left);
        else lane.sources.delete(distro);
      } else lane.waiting.splice(lane.waiting.indexOf(ticket),1);
      admit();
      if (!lane.active && !lane.waiting.length) lanes.delete(key);
    },
  };
}

function signature(v) {
  const { reply, goal, members }=v.drafts.state;
  return JSON.stringify([uploadScope(v),v.inputs.message.value(),reply,goal,members]);
}

// A second click cancels the queued send, not a running assistant turn.
export function waitForTransfers(v,cx,alternate) {
  const s=v.compose;
  if (!v.host.machine || v.room || !s) return false;
  if (s.transferWait) {
    cancelTransfers(s);
    cx.notify();
    return true;
  }
  const entries=v.drafts.state.files.map(path=>s.attach.get(path));
  if (!entries.some(e=>e?.cancel) || entries.some(e=>!e || e.error)) return false;
  s.transferWait={alternate,signature:signature(v),entries};
  cx.notify();
  return true;
}
function resume(v,s,c) {
  const wait=s.transferWait;
  if (!wait) return;
  const files=v.drafts.state.files;
  if (wait.signature!==signature(v) || wait.entries.some(e=>e.error) ||
      files.length!==wait.entries.length || !files.every((file,i)=>s.attach.get(file)===wait.entries[i])) {
    s.transferWait=null;
    return;
  }
  if (wait.entries.every(e=>e.ready)) {
    s.transferWait=null;
    v.send(c,wait.alternate);
  }
}

export function stageFile(v,cx,path,chosen=false) {
  const s=v.compose, rpc=v.rpc, origin=selection(v), scope=uploadScope(v);
  if (!s || !origin || !v.drafts.state.files.includes(path)) return;
  const prev=s.attach.get(path);
  if (prev?.cancel || prev?.ready) return;
  if (!chosen && (!prev?.selected || prev.scope!==scope)) {
    s.attach.set(path,stored(v,path) ? {ready:true,name:title(path),scope} :
      {error:"転送するファイルをこの端末で選び直してください。",reselect:true});
    return;
  }
  const problem=uploadProblem(v);
  if (problem) throw Error(problem);
  const entry={name:title(path),scope,selected:true};
  s.attach.set(path,entry);
  const params={...origin,...route(v),attempt:groupMessageId()};
  const current=()=>v.compose===s && rpc===v.rpc && !v.closed && v.active && !v.offline &&
    s.key===v.drafts.key && s.attach.get(path)===entry && v.drafts.state.files.includes(path) && uploadScope(v)===scope;
  let pending=false;
  entry.cancel=()=>{
    if (!entry.cancel) return;
    entry.cancel=null;
    entry.error="転送を中止しました。再試行できます。";
    s.transferWait=null;
    if (pending) void rpc.call("chat.cancelAttachment",params).catch(()=>{});
  };
  cx.spawn(async c=>{
    const slot=intakeSlot(s,path,true);
    try {
      await c.sleep(0);
      const waiting=slot.take();
      if (waiting) await waiting;
      if (!current() || !entry.cancel) return;
      pending=true;
      const sent=await Promise.race([
        rpc.call("chat.sendAttachment",{...params,path}),
        c.sleep(120000).then(()=>{throw Error("転送に時間がかかっています。再試行してください。");})
      ]);
      pending=false;
      if (!current() || !entry.cancel) return;
      if (sent?.attempt!==params.attempt || typeof sent?.path!=="string" || !stored(v,sent.path))
        throw Error("転送先の添付を確認できません。");
      const wait=s.transferWait,existing=s.attach.get(sent.path);
      if(wait && existing?.ready && existing!==entry && v.drafts.state.files.includes(sent.path)) {
        const order=v.drafts.state.files.map(file=>s.attach.get(file));
        if(order.length===wait.entries.length && order.every((e,i)=>e===wait.entries[i]))
          wait.entries=[...new Set(order.map(e=>e===existing?entry:e))];
      }
      entry.ready=true;
      entry.cancel=null;
      entry.name=sent.name || entry.name;
      s.attach.delete(path);
      s.attach.set(sent.path,entry);
      if (s.undo) s.undo=s.undo.map(file=>file===path?sent.path:file);
      if (s.over===path) s.over=sent.path;
      s.drag=null;
      const files=v.drafts.state.files.map(file=>file===path?sent.path:file);
      v.drafts.update({files:[...new Set(files)]});
      v.releaseClipboard?.(v,c,path);
      resume(v,s,c);
    } catch(error) {
      if (current() && entry.cancel) {
        entry.cancel();
        entry.error=String(error);
      }
    } finally {
      slot.release();
      entry.cancel?.();
      if (v.compose===s && !v.closed) c.notify();
    }
  });
}
