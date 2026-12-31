import { insertionRange } from "./chat-draft.js";
import { afterComposition } from "./compose-edit.js";
import { pickFiles } from "herdr";
import { groupImageProblem, discardGroupImages } from "./group-write.js";
import { hostPath } from "./host.js";
import { bytes, reordered, selection, storePaste, composeScope } from "./compose-model.js";
import { button, row, col, clip, small, theme } from "./ui.js";

const picture = (path) => /\.(png|webp|gif|jpe?g)$/i.test(path);
const title = (path) => path.split(/[\\/]/).pop();
const alive = (v,s) => v.active && !v.closed && !v.offline && v.compose === s && s.key === v.drafts.key &&
  v.cid === s.chat && v.host.key === s.host && v.data.environmentId === s.environment && v.data.root === s.root;
export function attachmentReason(v) {
  if (!v.compose || v.room) return "";
  const files = v.drafts.state.files, states = v.compose.attach;
  if (v.host.machine && files.length) return "このマシンのファイルを別ホストには添付できません。";
  if (v.compose.paste) return "貼り付けを準備中です。";
  const failed = files.filter((f) => states.get(f)?.error);
  if (failed.length) return failed.length + " 件の添付を外すか、もう一度選んでください。";
  return files.some((f) => !states.get(f)?.ready) ? "添付を準備しています。" : "";
}
export function prepare(v,cx,path) {
  const s = v.compose, origin = selection(v), scope=composeScope(v);
  if (!s || !origin || v.host.machine || !alive(v,s) || !v.drafts.state.files.includes(path)) return;
  const entry = { name: title(path) };
  s.attach.set(path,entry);
  const current = () => alive(v,s) && scope===composeScope(v) && s.attach.get(path) === entry && v.drafts.state.files.includes(path);
  cx.spawn(async (c) => {
    try {
      await c.sleep(0);
      if (!current()) return;
      const result = await Promise.race([v.rpc.call("chat.prepareAttachment",{ ...origin,path }),
        c.sleep(30000).then(() => { throw Error("保存に時間がかかっています。再試行してください。"); })]);
      if (!current()) return;
      if (!result?.path || typeof result.path !== "string") throw Error("保存先を確認できません。");
      entry.ready = true;
      if (result.path !== path) {
        s.attach.delete(path);
        s.attach.set(result.path,entry);
        if (s.undo) s.undo=s.undo.map((name)=>name===path?result.path:name);
        if (s.over===path) s.over=result.path;
        s.drag=null;
        const files = v.drafts.state.files.map((f)=>f===path ? result.path : f);
        v.drafts.update({ files:[...new Set(files)] });
      }
    } catch (error) {
      if (current()) entry.error = String(error);
    } finally {
      if (alive(v,s)) c.notify();
      if (!current() && s.attach.get(path)===entry) s.attach.delete(path);
    }
  });
}
export function acceptFiles(v,cx,key,paths) {
  if (!key || v.drafts.key !== key || !v.active || v.closed) return;
  if (!v.ready || v.offline || !v.canUseComposer() || !v.room && !selection(v) || v.editQueue) throw Error("この入力欄は添付を受け取れません。");
  const problem=groupImageProblem(v);
  if (problem) throw Error(problem);
  if (!paths?.length) return;
  if (paths.length > 256) throw Error("一度に選択できるパスは256件までです。");
  const scope=composeScope(v);
  const files = paths.map((p) => hostPath(p,v.host.machine ? null : v.host));
  if (v.room && files.some(p=>!picture(p) || p.length>4096)) throw Error("グループには画像を選んでください。");
  if (new Set([...files,...v.drafts.state.files]).size > 20) throw Error("添付は20件までです。");
  afterComposition(v,()=>{
    if (scope!==composeScope(v) || key!==v.drafts.key || !v.active || v.closed || v.offline || !v.canUseComposer() || v.editQueue) return;
    if (new Set([...files,...v.drafts.state.files]).size>20) { v.error="添付は20件までです。"; return; }
    if (v.room && v.host.machine) {
      v.groupImageSources ||= new Set();
      files.forEach(path=>v.groupImageSources.add(path));
    }
    v.drafts.addFiles(key,files);
    v.inputs.message.focus();
  });
}
export function chooseFiles(v,cx,key) {
  const scope=v.compose, stamp=v.navigationStamp, host=v.host, id=v.cid, origin=composeScope(v);
  const problem=groupImageProblem(v);
  if (problem) { v.error=problem; return; }
  if (v.offline || !key || !v.active || v.editQueue || !v.canUseComposer() || !v.room && !selection(v)) return;
  const current = () => !v.closed && v.active && v.compose === scope && v.drafts.key === key &&
    stamp === v.navigationStamp && id === v.cid && v.host === host;
  cx.spawn(async (c) => {
    try {
      const paths = await pickFiles({ multiple:true, prompt:"資料を選択" });
      if (current() && origin!==composeScope(v)) v.error="会話の実行条件が変わりました。添付を選び直してください。";
      else if (current()) acceptFiles(v,c,key,paths);
    } catch (error) {
      if (current()) v.error = String(error);
    }
    if (current()) c.notify();
  });
}

// A text state reports the resulting value, not clipboard data. Treat only a single
// large insertion as a paste and retain the text until the local write succeeds.
export function longInsertion(v, cx, body) {
  const s = v.compose, old = v.drafts.state.body;
  if (!s || s.paste || s.setting || body.length < 10000 || body === old) return;
  const {start,right}=insertionRange(old,body);
  const added=body.slice(start,body.length-right), size=bytes(added);
  if (size < 32768 && bytes(body) <= 32000) return;
  if (size < 1024) return;
  const origin=selection(v);
  if (size>16*1024*1024) {
    v.error="貼り付けは16 MiBまでです。";
    s.setting=true;
    try {
      v.inputs.message.set_value(old);
      v.inputs.message.set_selected_range({start,end:start});
    } finally { s.setting=false; }
    return true;
  }
  if (!origin || v.host.machine || v.drafts.state.goal || v.drafts.state.files.length>=20 || /^\s*\/(side|btw|compact|goal)\b/i.test(body)) {
    v.error = "この入力欄に貼り付けられる本文は32,000バイトまでです。";
    return;
  }
  const ticket=s.paste={percent:0};
  const rpc=v.rpc, scope=composeScope(v);
  const current=()=>alive(v,s) && scope===composeScope(v) && v.rpc===rpc && s.paste===ticket && v.inputs.message.value()===body &&
    v.drafts.state.files.length<20;
  cx.spawn(async(c)=>{
    try {
      const result=await storePaste(rpc,origin,added,current,(percent)=>{ticket.percent=percent;c.notify();});
      if (!current()) return;
      if (!result?.path) throw Error("貼り付けた内容を保存できません。");
      const text=body.slice(0,start)+body.slice(body.length-right);
      s.attach.set(result.path,{ready:true,name:"貼り付けたテキスト.txt"});
      v.drafts.update({ body:text, files:[...v.drafts.state.files,result.path] });
      v.inputs.message.set_value(text);
      v.inputs.message.set_selected_range({start,end:start});
    } catch(error){ if (alive(v,s)) v.error=String(error); }
    finally {
      if (ticket===s.paste) s.paste=null;
      if (alive(v,s)) c.notify();
    }
  });
}

export function attachmentRows(v,box) {
  const s=v.compose, key=v.drafts.key, files=v.drafts.state.files;
  if (s?.paste) box.child(small("貼り付けたテキストを保存中　"+s.paste.percent+"%"));
  if (v.room && v.groupUpload && !v.groupUpload.posting) {
    const retry=row(5).child(small(v.groupUpload.failed?"画像を送信できませんでした":"画像を転送中…"));
    if (v.groupUpload.failed) retry.child(button("retry-group-images","再試行",cx=>v.send(cx)));
    box.child(retry.child(button("discard-group-images","破棄",()=>{
      discardGroupImages(v);
      v.drafts.update({files:[]});
      v.error="";
    })));
  }
  if (!files.length) return;
  const t=theme(), list=col(2).id("chat-files").max_h(Math.max(64,Math.min(150,v.height/4))).overflow_y_scrollbar();
  if (!v.room && files.some(path=>s?.attach.get(path)?.error)) list.child(small(attachmentReason(v),t.blocked));
  const images = files.filter((path)=>picture(path) && !s?.attach.get(path)?.error);
  const canMove = () => !v.room && s && alive(v,s) && !s.composing && !v.editQueue && v.canUseComposer() &&
    v.drafts.state.files===files;
  const move = (from,to,keyboard) => {
    if (!canMove() || from===to || from<0 || to<0 || to>=images.length) return;
    const order=images.slice();
    order.splice(to,0,order.splice(from,1)[0]);
    s.undo=images;
    v.drafts.update({ files:reordered(files,order) });
    s.position = (to+1)+" / "+order.length;
    if (keyboard) v.attachmentFocus[files.indexOf(images[to])]?.focus();
  };
  for (const [index,path] of files.entries()) {
    const state=s?.attach.get(path), ix=images.indexOf(path), movable=ix>=0 && images.length>1 && s;
    const status = !v.room && v.host.machine ? "再選択が必要" : state?.error ? "再試行" : !v.room && !state?.ready ? "保存中…" : "";
    const line=row(4).id("file-row-"+index).flex_none().px(4).rounded(5).bg(s?.over===path?t.selected:t.raised);
    const name=state?.name || title(path);
    const item=button("file-"+index,clip((movable?"↕  ":"")+name), (c) => {
      if (state?.error) prepare(v,c,path);
      else v.attachmentFocus[index]?.focus();
    }).flex_1().min_w(0).tooltip(state?.error || path)
      .accessibility_label(name+(movable?"　Shift と左右キーで移動":""));
    const focus=v.attachmentFocus[index];
    if (focus) item.track_focus(focus).tab_index(0).when(focus.is_focused(),el=>el.bg(t.selected));
    if (movable) item
      .on_key_down((e,c)=>{
        if (e.keystroke==="shift-left" || e.keystroke==="shift-right") {
          move(ix,ix+(e.keystroke==="shift-left"?-1:1),true);
          c.stop_propagation(); c.notify();
        }
      })
      .on_mouse_down("left",()=>{ if (canMove()) s.drag={ix,body:v.inputs.message.value(),files}; })
      .on_mouse_move((e,c)=>{
        if (s.drag && e.pressed_button==="left" && s.over!==path) { s.over=path; c.notify(); }
        else if (e.pressed_button!=="left") s.drag=s.over=null;
      })
      .on_mouse_up("left",(_,c)=>{
        if (s.drag?.body===v.inputs.message.value() && s.drag.files===files) move(s.drag.ix,ix,false);
        s.drag=s.over=null;
        c.notify();
      });
    line.child(item);
    if (status) line.child(button("retry-file-"+index,status,(c)=>{ if (state?.error) prepare(v,c,path); },
      state?.error ? "warn":"quiet").tooltip(state?.error || status));
    list.child(line.child(button("remove-file-"+index,"×",()=>{
      if (v.drafts.key!==key || s?.composing) return;
      if (v.room) discardGroupImages(v);
      s?.attach.delete(path);
      v.drafts.removeFile(key,path);
    }).accessibility_label("添付を外す")));
  }
  if (s?.undo) list.child(row().child(small(s.position).accessibility_label("画像の位置 "+s.position)).child(button("undo-order","並べ替えを戻す",()=>{
    if (!canMove()) return;
    v.drafts.update({files:reordered(files,s.undo)});
    s.undo=null;
  })));
  box.child(list);
}
