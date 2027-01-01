// The active item draft owns its question. Never retarget words already
// typed for one waiting event to a newer event that happens to have a line.
import { commentKey } from "./chat-draft.js";
import { postKey, fileScope } from "./item-outbox.js";

export function waitingReply(v,x) {
  if(!x || x.personal || v.comments.key!==commentKey(v.host,v.data,x) ||
     !v.data.itemCapabilities?.includes("comment-id")) return null;
  const pending=v.itemPosts?.get(postKey(v,x));
  const busy=id=>pending && [pending,...(pending.next||[])].some(p=>p.params.questionId===id);
  const questions=(v.data.questions||[]).filter(q=>q.item===x.id);
  const event=questions[0]?.event_id;
  if(event && !busy(event)) {
    const lines=questions.filter(q=>q.event_id===event);
    const open=lines.filter(q=>!v.itemSkipped?.has(q.id) && !v.answers?.[q.id]?.value().trim());
    const bound=v.comments.state.responding;
    const line=open.find(q=>bound?.event===event && q.id===bound.line) || open[0];
    if(line?.prompt) return {event,line:line.id,prompt:line.prompt,lines};
  }
  if(questions.length || x.state!=="needs_you") return null;
  const id=x.question_event || Number(String(x.questionId||"").replace(/^e/,""));
  const ask=v.data.events?.find(e=>e.item===x.id && e.id===id && e.actor!=="owner" && e.kind==="comment");
  return ask?.body && !busy(id) ? {event:id,line:0,prompt:ask.body,lines:[]} : null;
}

export function replyBox(v,x) {
  const target=waitingReply(v,x), selected=v.comments.state.responding;
  const changed=!!selected && !selected.hidden && (!target || target.event!==selected.event || target.line!==selected.line);
  return {target,changed,reply:target && !selected?.hidden && !changed ? target : null};
}

export function bindNote(v,x) {
  if(v.comments.state.responding || !x || v.comments.key!==commentKey(v.host,v.data,x))return;
  const target=waitingReply(v,x);
  const responding=target?{event:target.event,line:target.line}:{hidden:true};
  v.comments.update({responding});
}

// Until the last line is answered these are still local edits, not posts.
// A changed or removed answer must never carry its previous files or skills.
export function heldFor(v,x) {
  return (v.heldItemReplies ||= new Map()).get(postKey(v,x)) || new Map();
}

const storageKey=(v,x)=>"bots.heldReplies.v1."+postKey(v,x);
export function writeHeld(v,x,rows) {
  const storage=v.comments.storage;
  if(rows.size)storage.setItem(storageKey(v,x),JSON.stringify({chat:x.chat,answers:[...rows.values()]}));
  else storage.removeItem(storageKey(v,x));
  (v.heldItemReplies ||= new Map()).set(postKey(v,x),rows);
}

// Attachments in a recovered answer require a fresh selection. A saved
// desktop path cannot serve as permission to read the file on next launch.
export function restoreHeld(v,x) {
  if(!x?.uid || v.bot?.shareViewer || !v.comments || v.comments.key!==commentKey(v.host,v.data,x))return;
  const key=postKey(v,x);
  if(v.heldItemReplies?.has(key))return;
  const questions=v.data.questions?.filter(q=>q.item===x.id && q.event_id)||[];
  if(!questions.length || questions.some(q=>!v.answers?.[q.id]))return;
  try {
    const saved=JSON.parse(v.comments.storage.getItem(storageKey(v,x))||"null");
    if(!saved || saved.chat!==x.chat || !Array.isArray(saved.answers))return;
    const rows=new Map();
    for(const part of saved.answers) {
      const q=questions.find(q=>q.id===part?.line && q.event_id===part.event);
      if(!q || typeof part.text!=="string" || part.text.length>8000 ||
        !Array.isArray(part.files) || part.files.length>20 || part.files.some(p=>typeof p!=="string") ||
        !Array.isArray(part.skills) || part.skills.length>16 ||
        part.skills.some(s=>typeof s?.path!=="string" || typeof s?.name!=="string"))continue;
      const input=v.answers[q.id];
      if(input.value() && input.value()!==part.text)continue;
      const original=typeof part.original==="string"?part.original:part.text;
      const chips=Array.isArray(part.chips)?part.chips.filter(r=>part.files.includes(r?.path) &&
        typeof r.label==="string" && /^\[(?:Image|貼り付けたテキスト) #\d+\]$/.test(r.label) &&
        Number.isSafeInteger(r.start) && r.start>=0 && original.startsWith(r.label,r.start)).slice(0,20):[];
      rows.set(q.id,{...part,original,chips,scope:null});
      input.set_value(part.text);
    }
    (v.heldItemReplies ||= new Map()).set(key,rows);
  } catch {v.error="保留した回答をこの端末から復元できません。";}
}

export function gatherAnswers(v,x,group,answers,addition,project) {
  const held=heldFor(v,x), files=[], skills=[], values={...answers};
  for(const q of group) {
    const part=addition?.line===q.id?addition:held.get(q.id);
    if(!part || part.event!==q.event_id || answers[q.id]!==part.text) continue;
    if(part.files.length && part.scope!==fileScope(v,x))throw Error("保留した回答の添付を選び直してください。");
    for(const file of part.files) if(!files.includes(file)) files.push(file);
    // Re-number selected images only. A user can type the very same
    // marker in a code example without attaching anything at that offset.
    if(part.chips?.length) {
      const state={body:part.original,files:part.files,chips:part.chips};
      if(project(state)===part.text)values[q.id]=project(state,files);
    }
    for(const skill of part.skills)if(!skills.some(s=>s.path===skill.path))skills.push(skill);
  }
  if(files.length>20 || skills.length>16)throw Error("回答全体で添付20件、スキル16件までです。");
  return {files,skills,answers:values};
}
