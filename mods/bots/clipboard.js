// The paste event comes from one editor. Never ask a remote runtime for the
// clipboard, and never route its contents through shared mod state.
import { exec } from "herdr";
import { bytes } from "./chat-draft.js";
import { executionHosts, hostPath } from "./host.js";
import { composeScope, selection } from "./queue-model.js";
import { uploadScope } from "./chat-upload.js";

async function local(host, ...args) {
  const options=!args.length || args[0]==="mixed" ? {on:null,timeout:65000} : args[0]==="convert" ? {on:null,timeout:125000} : {on:null};
  const result = await exec(host.cli,[...(host.prefix || []),"clipboard-paste",...args],options);
  let value;
  try { value=JSON.parse(result.stdout); }
  catch { throw Error("クリップボードを読み取れません。もう一度貼り付けてください。"); }
  if (result.code !== 0 || value.error) throw Error(value.error || "貼り付けに失敗しました。");
  return value;
}

// One snapshot can exceed Herdr's exec output limit. Release the private
// text file even if the editor changed while waiting for an earlier chunk.
async function readText(owner,result,current) {
  const {textFile:name,textBytes:length}=result;
  if (!name) return;
  try {
    if (!Number.isSafeInteger(length) || length<1 || length>16*1024*1024)
      throw Error("貼り付けは16 MiBまでです。");
    const parts=[];
    let offset=0;
    while (current() && offset<length) {
      const page=await local(owner,"text",name,String(offset));
      if (!Number.isSafeInteger(page.next) || page.next<=offset || page.next>length ||
        typeof page.text!=="string" || !page.text || parts.length>=17)
        throw Error("貼り付ける本文を確認できませんでした。");
      parts.push(page.text);
      offset=page.next;
    }
    if (offset===length) result.text=parts.join("");
  } catch (error) {
    result.text="";
    result.notice=String(error);
  } finally {
    await local(owner,"discard",name).catch(()=>{});
  }
}

export function releaseClipboard(v,cx,path) {
  const entry=v.clipboardImages?.get(path);
  if (!entry) return;
  v.clipboardImages.delete(path);
  cx.spawn(async()=>{
    try { await local(entry.host,"discard",entry.name); }
    catch { /* The next local sweep also collects abandoned pastes. */ }
  });
}

function allowed(v) {
  return v.active && !v.closed && v.ready && !v.offline && !v.busy && !v.editQueue &&
    !v.compose?.composing && !v.compose?.paste && !v.compose?.pending && !v.rewinding &&
    v.drafts.key && v.canUseComposer() && (v.room || selection(v));
}

// Herdr emits paste_other only when the clipboard has no text. Restrict
// this binding to the three Pod editors, never a terminal or project form.
export function pasteField(v,box,child,callback,comment=false) {
  const primary=v.fleet?.panels.find(p=>p.host.primary);
  if(!primary?.data?.mixedPaste || (!comment && !allowed(v)) ||
     comment && (v.busy || v.offline || v.bot?.shareViewer || !v.comments?.key || v.confirm))
    return child;
  return box.key_context("PodClipboard").on_action("pod_paste",(_,c)=>{
    c.stop_propagation();
    const text=c.read_from_clipboard();
    callback(c,typeof text==="string" && text.length ? text:undefined);
  }).child(child);
}

async function readPaste(owner,captured) {
  if(captured===undefined) return local(owner);
  const result=await local(owner,"mixed");
  if(!result.textOnly)return result;
  if(bytes(captured)>16*1024*1024)throw Error("貼り付けは16 MiBまでです。");
  return {text:captured};
}
function checkCapture(c,captured,result) {
  if(captured===undefined)return;
  const same=c.read_from_clipboard()===captured;
  if(!same || result.text && result.text.replaceAll("\r\n","\n")!==captured.replaceAll("\r\n","\n"))
    throw Error("貼り付け中にクリップボードが変わりました。もう一度貼り付けてください。");
}

export function pasteClipboard(v,cx,acceptFiles,captured) {
  if (!allowed(v) || v.clipboardRead?.key === v.drafts.key) return;
  const destination=v.host.machine ? uploadScope : composeScope;
  const scope=destination(v), rpc=v.rpc, host=v.host, key=v.drafts.key;
  const editor=v.inputs.message, body=editor.value(), range=editor.selected_range();
  const composer=v.compose, stamp=v.navigationStamp, revision=v.room?.revision;
  const ticket=v.clipboardRead={key};
  const current=()=>v.clipboardRead===ticket && key===v.drafts.key && v.rpc===rpc &&
    host===v.host && stamp===v.navigationStamp && composer===v.compose &&
    editor===v.inputs.message && revision===v.room?.revision && scope===destination(v) && allowed(v);
  v.releaseClipboard=releaseClipboard;
  v.error="";
  cx.spawn(async(c)=>{
    let owner, temporary;
    try {
      owner=executionHosts()[0];
      const result=await readPaste(owner,captured);
      temporary=result.temporary;
      await readText(owner,result,current);
      if (!current()) return;
      checkCapture(c,captured,result);
      if (result.text) {
        if (editor.value()!==body) throw Error("入力中の文が変わりました。もう一度貼り付けてください。");
        const {start,end}=range, caret=start+result.text.length;
        const next=body.slice(0,start)+result.text+body.slice(end);
        editor.set_value(next);
        editor.set_selected_range({start:caret,end:caret});
        if (!v.handleLongPaste?.(c,next)) v.drafts.edit(next);
      }
      if (result.notice) v.error=result.notice;
      if (!result.paths?.length) return;
      const path=temporary && hostPath(result.paths[0],host.machine?null:host);
      acceptFiles(v,c,key,result.paths,{focus:false});
      if (path && v.drafts.state.files.includes(path)) {
        (v.clipboardImages ||= new Map()).set(path,{host:owner,name:temporary});
        temporary=null;
      }
    } catch (error) {
      if (current()) v.error=String(error);
    } finally {
      if (v.clipboardRead===ticket) v.clipboardRead=null;
      if (!v.closed && v.active) c.notify();
      if (temporary) await local(owner,"discard",temporary).catch(()=>{});
    }
  });
  cx.notify();
}

// The work-item editor is independent of the selected chat and may be open
// while the latter points at another host. Snapshot the actual receiving item.
export function pasteIntoItem(v,cx,item,scope,addFiles,saveText,captured,edit) {
  const editor=v.inputs.note,key=v.comments.key;
  if(!key || !item || v.itemPaste || v.itemPicking || !v.active || v.busy || v.offline || v.bot.shareViewer || v.confirm) return;
  const rpc=v.rpc, stamp=v.navigationStamp, before=editor.value(), range=editor.selected_range();
  const token=v.itemPaste={key,scope:scope(v,item)};
  const valid=()=>v.itemPaste===token && rpc===v.rpc && !v.closed && v.active && !v.offline && !v.busy &&
    stamp===v.navigationStamp && v.comments.key===key && v.item===item.id && scope(v,item)===token.scope &&
    v.data.items.some(i=>i.id===item.id && i.uid===item.uid && i.bot===item.bot && i.chat===item.chat);
  v.releaseClipboard=releaseClipboard;
  cx.spawn(async c=>{
    let owner,temporary;
    try{
      owner=executionHosts()[0];
      const r=await readPaste(owner,captured);
      temporary=r.temporary;
      await readText(owner,r,valid);
      if(!valid())return;
      checkCapture(c,captured,r);
      if(r.text) {
        if(editor.value()!==before)throw Error("入力中の文が変わりました。もう一度貼り付けてください。");
        const text=before.slice(0,range.start)+r.text+before.slice(range.end);
        if(saveText && r.text.length>=2667 && bytes(r.text)>=8000) {
          try {await saveText(v,c,item,before,range,r.text,()=>valid() && editor.value()===before);}
          catch(e){r.notice=String(e);}
          if(!valid())return;
        } else if(text.length>8000)r.notice="コメントは8000文字以内です。";
        else {
          const at=range.start+r.text.length;
          editor.set_value(text);
          editor.set_selected_range({start:at,end:at});
          if(edit) edit(v,text);
          else v.comments.edit(text);
        }
      }
      if(r.notice)v.error=r.notice;
      if(!r.paths?.length)return;
      if(v.host.machine && (!item.chat || item.personal || !v.data.itemCapabilities?.includes("item-uploads")))
        throw Error("この仕事に別の端末から添付できません。");
      await convertSelection(v,r.paths,valid,list=>addFiles(v,item,key,list),()=>v.comments.state.files);
      if(temporary) {
        const path=hostPath(r.paths[0],v.host.machine?null:v.host);
        (v.clipboardImages ||= new Map()).set(path,{host:owner,name:temporary});
        temporary=null;
      }
    }catch(error){if(valid())v.error=String(error);}
    finally{
      if(v.itemPaste===token)v.itemPaste=null;
      if(temporary)await local(owner,"discard",temporary).catch(()=>{});
      if(v.active && !v.closed)c.notify();
    }
  });
  cx.notify();
}

// Decode one image at a time across the window's editors. A file must come
// from a new user selection, never from draft storage or a remote snapshot.
let converting = Promise.resolve();
const convertible = name => /\.(heic|heif|tiff?)$/i.test(name);
const display = path => path.split(/[\\/]/).pop();

export async function convertSelection(v,paths,current,accept,files) {
  if (!paths?.length || !current()) return;
  if (paths.length>256) throw Error("一度に選択できるパスは256件までです。");
  const picks=[...new Set(paths)];
  if (picks.length>20) throw Error("添付は20件までです。");
  if (!picks.some(convertible)) { accept(picks); return; }
  const owner=executionHosts()[0], output=[], copies=[];
  const pages=[],failed=[];
  try {
    for (const original of picks) {
      if (!current()) return;
      if (!convertible(original)) { output.push(original); continue; }
      const run=converting.then(()=>current() ? local(owner,"convert",hostPath(original)) : null);
      converting=run.catch(()=>{});
      const result=await run.catch(()=>null);
      if (result?.temporary && result.path) {
        copies.push(result);
        output.push(result.path);
      } else {
        (result?.issue==="pages"?pages:failed).push(display(original));
        output.push(original);
      }
    }
    if (!current()) return;
    const before=v.error;
    accept(output);
    v.releaseClipboard=releaseClipboard;
    for (const copy of copies) {
      const path=hostPath(copy.path,v.host.machine?null:v.host);
      if (files().includes(path)) {
        (v.clipboardImages ||= new Map()).set(path,{host:owner,name:copy.temporary});
        copy.temporary=null;
      }
    }
    if (current() && v.error===before && (pages.length || failed.length)) {
      v.error=[pages.length && pages.join("、")+" は複数ページのため原本を添付しました。",
        failed.length && failed.join("、")+" は JPEG に変換できなかったため原本を添付しました。"].filter(Boolean).join(" ");
    }
  } finally {
    for (const copy of copies) if (copy.temporary)
      await local(owner,"discard",copy.temporary).catch(()=>{});
  }
}

export function convertChatFiles(v,cx,key,paths,options,acceptFiles) {
  if (!paths.some(convertible)) return false;
  const draft=v.drafts, composer=v.compose, stamp=v.navigationStamp, revision=v.room?.revision;
  const host=v.host, rpc=v.rpc, origin=uploadScope(v);
  const current=()=>draft===v.drafts && key===draft.key && host===v.host && rpc===v.rpc &&
    composer===v.compose && stamp===v.navigationStamp && revision===v.room?.revision &&
    origin===uploadScope(v) && allowed(v);
  if (!current()) throw Error("入力欄が使える状態で添付し直してください。");
  const pending=v.convertingFiles ||= new Map();
  pending.set(key,1+(pending.get(key)||0));
  cx.spawn(async c=>{
    try {
      await convertSelection(v,paths,current,list=>acceptFiles(v,c,key,list,{...options,converted:true}),
        ()=>draft.state.files);
    } catch(error) {
      if (current()) v.error=String(error);
    } finally {
      const left=pending.get(key)-1;
      if (left) pending.set(key,left);
      else pending.delete(key);
      if (v.active && !v.closed) c.notify();
    }
  });
  cx.notify();
  return true;
}
