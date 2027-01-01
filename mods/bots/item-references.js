// Keep offsets in the same UTF-16 units as TextState. Only inserted chips
// participate in expansion. Typing a marker in an example stays literal.
import { bytes, insertionRange, storePaste } from "./chat-draft.js";
import { allowFiles, fileScope } from "./item-outbox.js";
import { bindNote } from "./item-reply.js";

const image = path => /\.(?:png|jpe?g|webp|gif)$/i.test(path);
const span = r => r.start+r.label.length;
const live = (state) => (state.chips||[]).filter(r=>state.files.includes(r.path) &&
  state.body.startsWith(r.label,r.start)).sort((a,b)=>a.start-b.start);
const label=(files,path)=>image(path)
  ? "[Image #"+(files.filter(image).indexOf(path)+1)+"]"
  : "[貼り付けたテキスト #"+(files.filter(f=>/-paste\.txt$/.test(f)).indexOf(path)+1)+"]";

function shifted(state,start,end,length) {
  return live(state).flatMap(r=>span(r)<=start?[r]:r.start>=end?
    [{...r,start:r.start+length-(end-start)}]:[]);
}
function change(state,body) {
  const {start,right}=insertionRange(state.body,body);
  return {body,chips:shifted(state,start,state.body.length-right,body.length-start-right)};
}

export function editNote(v,body) {
  const d=v.comments;
  if(d.state.body===body) return;
  if(body) bindNote(v,v.data.items?.find(x=>x.id===v.item));
  else if(!d.state.files.length && d.state.responding)d.update({responding:undefined});
  if(!d.state.chips?.length) d.edit(body);
  else d.update(change(d.state,body));
}

function project(state,replace) {
  let text="",offset=0;
  for(const chip of live(state)){
    if(chip.start<offset)continue;
    text+=state.body.slice(offset,chip.start)+replace(chip);
    offset=span(chip);
  }
  return text+state.body.slice(offset);
}
export function submittedText(state,files=state.files) {
  return project(state,r=>{
    if(image(r.path))return label(files,r.path);
    const left=r.start && !/\s/.test(state.body[r.start-1])?" ":"";
    const right=span(r)<state.body.length && !/\s/.test(state.body[span(r)])?" ":"";
    return left+'@"'+r.path.replaceAll('"','\\"')+'"'+right;
  }).trim();
}
export function filesOnly(v) {
  const state=v.comments.state;
  return !v.inputs.note.value().trim() || (v.inputs.note.value()===state.body && !project(state,()=>"").trim());
}

export function removeReference(v,path) {
  const d=v.comments,editor=v.inputs.note;
  editNote(v,editor.value());
  const state=d.state,files=state.files.filter(f=>f!==path),chips=[];
  let offset=0,body="";
  for(const r of live(state)){
    body+=state.body.slice(offset,r.start);
    if(r.path!==path){
      const value=label(files,r.path);
      chips.push({...r,start:body.length,label:value});
      body+=value;
    }
    offset=span(r);
  }
  body+=state.body.slice(offset);
  d.update({body,files,chips});
  if(body!==editor.value()) editor.set_value(body);
}

function insert(v,paths,range,old,body) {
  const {start,end}=range,editor=v.inputs.note;
  const state=old.body===body?old:{...old,...change(old,body)};
  const files=[...new Set([...state.files,...paths])];
  if(files.length>20)throw Error("添付は20件までです。");
  const tokens=paths.filter(path=>!state.files.includes(path) && (image(path)||/-paste\.txt$/.test(path)));
  if(!tokens.length){ v.comments.update({files}); return; }
  const placed=[];
  let text="";
  for(const path of tokens) {
    const value=label(files,path);
    placed.push({path,start:start+text.length,label:value});
    text+=value;
  }
  const chips=[...shifted(state,start,end,text.length),...placed];
  const next=body.slice(0,start)+text+body.slice(end);
  v.comments.update({files,chips,body:next});
  editor.set_value(next);
  editor.set_selected_range({start:start+text.length,end:start+text.length});
}

export function insertFiles(v,item,paths) {
  const editor=v.inputs.note;
  bindNote(v,item);
  allowFiles(v,item,paths);
  insert(v,[...new Set(paths)],editor.selected_range(),v.comments.state,editor.value());
}

// BotItemCommentBox uses the item's lower 8,000-byte long paste threshold.
// The primary runtime stores fragments locally. The checked item queue alone
// transfers the result, and only after the user submits this particular draft.
export async function saveNotePaste(v,c,item,body,range,added,valid) {
  bindNote(v,item);
  const owner=v.host.machine?v.fleet?.panels.find(p=>p.host.primary):v;
  const key=v.comments.key, scope=fileScope(v,item), rpc=owner?.rpc;
  if(!owner?.data?.root || !owner.data.environmentId || !rpc || !key ||
    (v.host.machine && (!item.chat || item.personal || !v.data.itemCapabilities?.includes("item-uploads"))))
    throw Error("長文を保存できません。接続先を確認してください。");
  const current=()=>valid() && key===v.comments.key && scope===fileScope(v,item) && owner.rpc===rpc &&
    v.comments.state.files.length<20;
  const origin={expectedRoot:owner.data.root,expectedEnvironment:owner.data.environmentId,draftScope:scope};
  const saved=await storePaste(rpc,origin,added,current,()=>c.notify());
  if (!current())return;
  if(!saved?.path || !/-paste\.txt$/.test(saved.path))throw Error("貼り付けた内容を保存できません。");
  allowFiles(v,item,[saved.path]);
  insert(v,[saved.path],range,v.comments.state,body);
}

export function changeNote(v,cx) {
  const editor=v.inputs.note, body=editor.value(), old=v.comments.state.body;
  if(body===old)return;
  if(body.length<2667 || v.itemPaste || !v.comments.key || !v.active || v.closed || v.offline) return editNote(v,body);
  const {start,right}=insertionRange(old,body);
  const added=body.slice(start,body.length-right);
  const item=v.data.items?.find(i=>i.id===v.item);
  if(!item || bytes(added)<8000 || v.itemPicking) return editNote(v,body);
  const stamp=v.navigationStamp,key=v.comments.key;
  const job=v.noteSaving={key};
  const valid=()=>v.noteSaving===job && v.active && !v.closed && !v.offline && v.item===item.id &&
    stamp===v.navigationStamp && v.comments.key===key && editor.value()===body &&
    v.data.items.some(i=>i.id===item.id && i.uid===item.uid && i.chat===item.chat && i.bot===item.bot);
  cx.spawn(async c=>{
    try { await saveNotePaste(v,c,item,old,{start,end:old.length-right},added,valid); }
    catch(e) { if(valid()){v.error=String(e);editNote(v,body);} }
    finally { if(v.noteSaving===job)v.noteSaving=null; if(!v.closed)c.notify(); }
  });
}
