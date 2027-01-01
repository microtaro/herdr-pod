import { answerText } from "./item-list.js";
import { profileOrigin } from "./profile.js";
import { groupMessageId } from "./model.js";
import { row,small } from "./ui.js";
import { pickFiles } from "herdr";
import { hostPath } from "./host.js";
import { commentKey } from "./chat-draft.js";
import { button, clip } from "./ui.js";

import { advance, discard, enqueue, filesToReselect, reselect, fileScope, pickedSkills, postKey, allowFiles } from "./item-outbox.js";
import { editNote,insertFiles,filesOnly,removeReference,saveNotePaste,submittedText } from "./item-references.js";
import { releaseClipboard,pasteIntoItem, convertSelection } from "./clipboard.js";
import { replyBox, heldFor, gatherAnswers, writeHeld, restoreHeld } from "./item-reply.js";
export { postKey };

export function openComment(v, id) {
  if (v.rail || v.fleet.settings || !v.comments) return;
  const drafts = v.comments;
  const key =
    id &&
    commentKey(
      v.host,
      v.data,
      v.data.items.find((x) => x.id === id),
    );
  if (drafts.key === key) return;
  const input = v.inputs.note;
  try {
    editNote(v,input.value());
    input.set_value(drafts.open(key));
    if(key)restoreHeld(v,v.data.items.find(x=>x.id===id));
  } catch {
    drafts.key = null;
    input.set_value("");
    v.error = "この仕事のコメントを復元できません。";
  }
}

export function commentReady(v,x) {
  const key=commentKey(v.host,v.data,x);
  const input=v.inputs.note.value();
  return !!(key && v.comments.key===key && v.active && !v.itemPicking && !v.confirm && !v.itemSaving && !v.offline &&
    !v.busy && !v.bot.shareViewer && !v.itemPaste && !v.noteSaving && input.length<=8000 &&
    (input.trim() || v.comments.state.files.length));
}

export function pendingComment(v,x,footer) {
  const key=postKey(v,x), post=v.itemPosts.get(key);
  if (!post) return;
  footer.child(small((post.busy?"送信中　":post.saved?"記録済み　":post.error?"送信できませんでした　":"送信待ち　")+String(post.body||"添付ファイル").slice(0,160)));
  if(post.next?.length) footer.child(small("この後に "+post.next.length+" 件"));
  if(post.cancel) footer.child(button("cancel-item-file","転送を取り消す",cx=>discard(v,cx,x,post)));
  if (post.error) {
    footer.child(small(post.error));
    const controls=row(3);
    const missing=filesToReselect(v,x,post);
    if(missing.length && !v.offline && !v.bot.shareViewer)controls.child(
      button("item-post-pick","未転送の "+missing.length+" 件を選び直す",cx=>{
        const stamp=v.navigationStamp,scope=fileScope(v,x);
        cx.spawn(async c=>{
          try {
            const files=await pickFiles({multiple:true,prompt:"未転送の添付を選択"});
            if(stamp===v.navigationStamp && scope===fileScope(v,x))
              reselect(v,c,x,post,files?.map(f=>hostPath(f,v.host.machine?null:v.host)));
          } catch(e){if(v.item===x.id)v.error=String(e);}
          if(!v.closed)c.notify();
        });
      }).tooltip(missing.join("\n")));
    if (!(post.blocked || v.offline || v.bot.shareViewer)) controls.child(button("item-post-retry","再試行",cx=>advance(v,cx,x,post,true)));
    if (post.answer && post.body)
      controls.child(button("item-post-copy","回答全文をコピー",cx=>cx.write_to_clipboard(post.body)));
    if (!post.saved && !post.answer && !v.inputs.note.value() && !v.comments.state.files.length)
      controls.child(button("item-post-draft","下書きに戻す",cx=>{
        if (key!==postKey(v,x) || v.inputs.note.value() || v.comments.state.files.length) return;
        v.comments.update({body:post.original??post.body,files:post.params.files||[],chips:post.chips||[],responding:{hidden:true}});
        v.inputs.note.set_value(v.comments.state.body);
        discard(v,cx,x,post);
      }));
    controls.child(button("discard-post","破棄",cx=>discard(v,cx,x,post)));
    footer.child(controls);
  }
}

export function submitAnswers(v,cx,x,answers,skipIds,skipRest,addition) {
  const origin=profileOrigin(v);
  if (!origin || v.noteSaving || v.itemPaste || v.itemPicking || answerPending(v,x)) return;
  const caps=v.data.itemCapabilities||[];
  const params={...origin,item:x.id,uid:x.uid,revision:x.revision,answers,skipRest};
  const group=v.data.questions.filter(q=>q.item===x.id);
  const event=group[0]?.event_id;
  if (!group.length || addition && group.some(q=>q.event_id!==addition.event)) return;
  if (event && group.every(q=>q.event_id===event) && caps.includes("comment-id")) {
    params.requestId=groupMessageId();
    params.questionId=event;
    if (caps.includes("skip")) params.skipIds=skipIds;
  }
  let body;
  try {
    const collected=gatherAnswers(v,x,group,answers,addition,submittedText);
    params.answers=collected.answers;
    body=answerText(group,params.answers);
    if(event && body.length>8000)throw Error("回答は見出しを含めて8000文字までです。");
    if(collected.files.length) {
      params.files=collected.files;
      params.botId=x.bot;
    }
    const refs=pickedSkills(v,x,body,"answer");
    for(const skill of collected.skills)if(!refs.some(r=>r.path===skill.path))refs.push(skill);
    if(refs.length>16)throw Error("スキルは16件までです。");
    if(refs.length)params.skills=refs;
  } catch(error){v.error=String(error);cx.notify();return;}
  const submit=c=>{
    const state=v.comments.state;
    const attach=!addition && v.attachAnswer===postKey(v,x) && state.files.length && filesOnly(v) && v.comments.key===commentKey(v.host,v.data,x) && event &&
       caps.includes("item-uploads");
    if(attach) {
      params.files=[...new Set([...(params.files||[]),...state.files])];
      params.botId=x.bot;
    }
    if(enqueue(v,c,x,{key:postKey(v,x),params,op:"item.answer",answer:true,body})) {
      v.answerSkills?.delete(postKey(v,x));
      try {writeHeld(v,x,new Map());}catch{v.error="保留した回答の保存記録を消去できません。";}
      v.attachAnswer=null;
      if(attach && v.comments.sent(v.comments.key,state))v.inputs.note.set_value("");
      return true;
    }
  };
  if (skipRest && Object.values(answers).some(s=>!s))
    v.confirm={message:"空欄の質問は見送り、入力した回答を送りますか？",yes:"送信",save:submit};
  else return submit(cx);
}

function answerFromBox(v,cx,item,reply,body,files,skills) {
  const group=reply.lines;
  const text=body || files.map(path=>'@"'+path.replaceAll('"','\\"')+'"').join(" ");
  const addition={event:reply.event,line:reply.line,text,files,skills,scope:fileScope(v,item),
    original:v.comments.state.body||text,chips:v.comments.state.chips||[]};
  const values=Object.fromEntries(group.map(q=>[q.id,q.id===reply.line?text:v.answers?.[q.id]?.value().trim()||""]));
  const skipped=group.filter(q=>!values[q.id] && v.itemSkipped?.has(q.id)).map(q=>q.id);
  if(group.every(q=>values[q.id] || skipped.includes(q.id)))
    return submitAnswers(v,cx,item,values,skipped,false,addition);
  const answers=gatherAnswers(v,item,group,values,addition,submittedText);
  if(answerText(group,answers.answers).length>8000)throw Error("回答は見出しを含めて8000文字までです。");
  const input=v.answers?.[reply.line];
  if(!input) throw Error("質問を開き直してください。");
  const held=new Map(heldFor(v,item));
  held.set(reply.line,addition);
  writeHeld(v,item,held);
  input.set_value(text);
  v.itemSkipped?.delete(reply.line);
  cx.notify();
  return true;
}

// Quick picks settle one open line. Keep an unfinished text draft and
// in-progress multi-choice selections out of an automatic send.
export function quickTarget(v,item) {
  if(v.busy || v.offline || v.bot?.shareViewer || v.confirm || v.itemSaving || v.itemPicking ||
     v.itemPaste || v.noteSaving || v.inputs.note.value() || v.comments.state.files.length ||
     answerPending(v,item) || v.item!==item.id) return null;
  const reply=replyBox(v,item).reply;
  if(!reply?.line)return null;
  const held=heldFor(v,item);
  const open=reply.lines.filter(q=>!v.itemSkipped?.has(q.id));
  for(const q of open) {
    const text=v.answers?.[q.id]?.value().trim();
    if(text && held.get(q.id)?.text!==text)return null;
  }
  return {...reply,last:open.every(q=>q.id===reply.line || v.answers[q.id]?.value().trim())};
}
export function pickQuickReply(v,cx,item,q,ix,last) {
  const live=quickTarget(v,item), label=q.options[ix];
  if(!live || live.last!==last || live.line!==q.id || live.event!==q.event_id || !label || q.multi ||
     !live.lines.some(row=>row.id===q.id && row.options[ix]===label))return;
  try {
    if(answerFromBox(v,cx,item,live,label,[],[])) {
      const next=quickTarget(v,item);
      if(next && next.line!==q.id)v.questionFocus?.get(next.line)?.focus();
    }
  } catch(error) {v.error=String(error);}
  cx.notify();
}

export function submitComment(v,cx,item) {
  if (!item || item.id!==v.item || !commentReady(v,item)) return;
  const origin=profileOrigin(v);
  if (!origin) return;
  const input=v.inputs.note, original=input.value();
  editNote(v,original);
  const body=submittedText(v.comments.state);
  if(body.length>8000){v.error="添付の参照を含めて8000文字以内にしてください。";cx.notify();return;}
  const state=v.comments.state, files=[...state.files];
  const {reply,changed}=replyBox(v,item);
  if(changed){v.error="返信先が変わりました。送り先を確認してください。";cx.notify();return;}
  const params={...origin,item:item.uid||item.id,botId:item.bot,files};
  if(reply)params.questionId=reply.event;
  else params.plain=true;
  try {
    const refs=pickedSkills(v,item,body);
    if(refs.length) params.skills=refs;
    if(reply?.lines.length>1 || reply?.lines[0]?.groupSize>1) {
      if(!answerFromBox(v,cx,item,reply,body,files,refs))return;
    } else {
      if (v.data.itemCapabilities?.includes("comment-id")) params.requestId=groupMessageId();
      // Plain means this is not an answer. It still goes to the assigned
      // bot. Personal items have no recipient and retain the note locally.
      params[item.personal?"body":"text"]=body;
      if (!enqueue(v,cx,item,{key:postKey(v,item),params,op:"bots.items.owner.comment",body,original,chips:state.chips})) return;
    }
  } catch(error) {v.error=String(error);cx.notify();return;}
  v.commentSkills?.delete(postKey(v,item));
  try {
    if (v.comments.sent(v.comments.key,state) && input.value()===original) input.set_value("");
  } catch {v.error="送信中の下書きを消せませんでした。";}
}

export function commentFiles(v, item, footer, controls) {
  const key = commentKey(v.host, v.data, item);
  const files = v.comments.key === key ? v.comments.state.files : [];
  for (const [n, path] of files.entries()) {
    footer.child(
      button("comment-file-" + n, clip("×  " + path.split(/[\\/]/).pop()), cx => {
        if(key!==v.comments.key)return;
        removeReference(v,path);
        v.itemFiles?.delete(path);
        releaseClipboard(v,cx,path);
      })
        .tooltip(path)
        .py(2),
    );
  }
  if(v.noteSaving)footer.child(small("貼り付けたテキストを保存中…"));
  if(!v.host.machine || v.data.itemCapabilities?.includes("item-uploads") && item.chat && !item.personal)
    footer.on_drop((e,cx)=>pickCommentFiles(v,cx,item,key,e.paths));
  skillMenu(v,item,footer,controls);
  if (!v.host.machine || v.data.itemCapabilities?.includes("item-uploads") && item.chat && !item.personal)
    controls.child(
      button("note-attach","＋",cx=>pickCommentFiles(v,cx,item,key))
        .px(5).tooltip("コメントに添付　右クリックで貼り付け")
        .on_mouse_down("right",(_,cx)=>{cx.stop_propagation();pasteItem(v,cx,item);}),
    );
}

export function pasteItem(v,cx,item,captured) {
  if(v.noteSaving || !item)return;
  pasteIntoItem(v,cx,item,fileScope,addCommentFiles,saveNotePaste,captured,editNote);
}

function pickCommentFiles(v,cx,item,key,paths) {
        if (v.busy || v.offline || v.itemPicking || v.itemPaste || v.noteSaving) return;
        v.itemPicking=key;
        const scope=fileScope(v,item), stamp=v.navigationStamp, rpc=v.rpc;
        const current=()=>v.itemPicking===key && v.comments.key===key && v.active && !v.closed &&
          !v.busy && !v.offline && !v.bot.shareViewer && stamp===v.navigationStamp && rpc===v.rpc &&
          scope===fileScope(v,item) && v.item===item.id &&
          v.data.items.some(i=>i.id===item.id && i.uid===item.uid && i.bot===item.bot && i.chat===item.chat);
        cx.spawn(async (c) => {
          try {
            const chosen = paths??await pickFiles({ multiple: true, prompt: "コメントに添付" });
            await convertSelection(v,chosen,current,list=>addCommentFiles(v,item,key,list),()=>v.comments.state.files);
          } catch (e) {
            if (current()) v.error = String(e);
          }
          finally { if (v.itemPicking===key) v.itemPicking=null; }
          c.notify();
        });
}

export function addCommentFiles(v,item,key,chosen) {
  const paths=chosen.map(f=>hostPath(f,v.host.machine?null:v.host));
  if(new Set([...v.comments.state.files,...paths]).size>20)throw Error("添付は20件までです。");
  if (key===v.comments.key)insertFiles(v,item,paths);
}
export function answerPending(v,x) {
  const first=v.itemPosts.get(postKey(v,x));
  return first?.answer || !!first?.params.questionId || first?.next?.some(p=>p.answer || p.params.questionId);
}

export function heldAnswer(v,x,q,part) {
  const held=heldFor(v,x).get(q.id);
  if(!held || held.event!==q.event_id || v.answers[q.id]?.value().trim()!==held.text)return;
  const actions=row(4);
  part.child(clip(q.label||q.prompt).flex_none().tooltip(q.prompt))
    .child(clip(held.text).flex_none().tooltip(held.text));
  const scope=fileScope(v,x), active=()=>!v.closed && !v.offline && v.active && !v.busy && !v.bot.shareViewer &&
    v.item===x.id && scope===fileScope(v,x) && v.comments.key===commentKey(v.host,v.data,x) &&
    !answerPending(v,x) && heldFor(v,x).get(q.id)===held && v.answers[q.id]?.value().trim()===held.text;
  if(held.files.length)part.child(clip(held.files.map(p=>p.split(/[\\/]/).pop()).join("、")).flex_none());
  if(held.files.length && scope!==held.scope)actions.child(button("reselect-held-"+q.id,"添付を選び直す",cx=>{
    if(!active() || v.itemPicking)return;
    v.itemPicking=held;
    cx.spawn(async c=>{
      try {
        const files=await pickFiles({multiple:true,prompt:"保留した回答のファイルを選択"});
        if(!files?.length || !active())return;
        const paths=files.map(path=>hostPath(path,v.host.machine?null:v.host));
        if(paths.length!==held.files.length || !held.files.every(p=>paths.includes(p)))
          throw Error("保留した回答と同じファイルを選んでください。");
        allowFiles(v,x,paths);
        held.scope=scope;
      } catch(error){ if(active())v.error=String(error); }
      finally { if(v.itemPicking===held)v.itemPicking=null; if(!v.closed)c.notify(); }
    });
  }));
  else actions.child(button("edit-held-"+q.id,"入力欄で編集",c=>{
    if(!active() || v.itemPicking || v.itemPaste || v.noteSaving)return;
    if(v.inputs.note.value() || v.comments.state.files.length) {
      v.error="入力中のコメントを送信するか、空にしてから編集してください。";
      c.notify();return;
    }
    const body=held.original??held.text;
    v.comments.update({body,files:held.files,chips:held.chips,
      responding:{event:held.event,line:held.line}});
    const key=postKey(v,x);
    (v.commentSkills ||= new Map()).set(key,held.skills.map(skill=>({...skill,prefix:v.data.itemSkills?.prefix})));
    const rows=new Map(heldFor(v,x));
    rows.delete(q.id);
    writeHeld(v,x,rows);
    v.answers[q.id].set_value("");
    v.inputs.note.set_value(body);
    v.inputs.note.focus();
    c.notify();
  }));
  actions.child(button("remove-held-"+q.id,"回答を外す",c=>{
    if(!active() || v.itemPicking)return;
    const rows=new Map(heldFor(v,x));
    rows.delete(q.id);
    writeHeld(v,x,rows);
    v.answers[q.id].set_value("");
    v.inputs.note.focus();
    c.notify();
  }));
  part.child(actions);
  return true;
}

export function replyStrip(v,x,footer) {
  const {target,changed,reply}=replyBox(v,x);
  if(!target && !changed)return null;
  const key=v.comments.key;
  const choose=(on,c)=>{
    if(v.item!==x.id || key!==v.comments.key || v.noteSaving || v.itemPaste || v.busy)return;
    const live=replyBox(v,x).target;
    if(on && (!live || live.event!==target?.event || live.line!==target.line))return;
    v.comments.update({responding:on?{event:live.event,line:live.line}:{hidden:true}});
    v.inputs.note.focus();
    c.notify();
  };
  const strip=row(4);
  if(changed) strip.child(small("返信先が変わりました。"));
  if(reply)strip.child(clip("返信先　"+reply.prompt.split("\n")[0]).tooltip(reply.prompt));
  else if(target)strip.child(button("reply-to-question",clip("質問に返信　"+target.prompt.split("\n")[0]),c=>choose(true,c)));
  if(reply || changed)strip.child(button("clear-item-reply",changed?"コメントにする":"×",c=>choose(false,c)).tooltip("返信先を外す"));
  footer.child(strip);
  return reply;
}

export function answerAttachment(v,item,block) {
  if(!v.comments.state.files.length || !filesOnly(v) || !v.data.itemCapabilities?.includes("item-uploads")) return;
  const key=postKey(v,item),enabled=v.attachAnswer===key;
  block.child(button("attach-answer",(enabled?"☑":"☐")+" 入力欄の添付 "+v.comments.state.files.length+" 件を回答にも使う",
    ()=>{v.attachAnswer=enabled?null:key;}));
}

export function skillMenu(v,item,footer,controls,input=v.inputs.note,qid) {
  const catalog=v.data.itemSkills;
  if(!catalog || catalog.item!==item.id || catalog.bot!==item.bot || !catalog.entries?.length) return;
  const key=postKey(v,item);
  const body=input.value();
  const caret=input.selected_range().start, before=body.slice(0,caret);
  const term=(catalog.prefix==="$" && before.match(/(\$)([^\s$/]*)$/u)) || before.match(/(?:^|\s)(\/)([^\s$/]*)$/u);
  const active=term && ["/",catalog.prefix].includes(term[1]);
  if(controls) controls.child(button("comment-skills","/",cx=>{
    const prefix=before && !/\s$/.test(before)?" /":"/";
    const end=caret+prefix.length;
    input.set_value(before+prefix+body.slice(caret));
    input.set_selected_range({start:end,end});
    editNote(v,input.value());
    input.focus();
    cx.notify();
  }).tooltip("スキルを選択"));
  if(!active) return;
  const matches=catalog.entries.filter(s=>s.name.toLowerCase().includes(term[2].toLowerCase())).slice(0,6);
  for(const [n,skill] of matches.entries()) {
    footer.child(button("item-skill-"+(qid||"note")+"-"+n,catalog.prefix+skill.name,cx=>{
      if(input.value()!==body || v.item!==item.id || postKey(v,item)!==key) return;
      const text=before.slice(0,-term[2].length-1)+catalog.prefix+skill.name+" ";
      const selected=qid?(v.answerSkills ||= new Map()):(v.commentSkills ||= new Map());
      const rows=(selected.get(key)||[]).filter(r=>r.name!==skill.name);
      rows.push({...skill,prefix:catalog.prefix});
      selected.set(key,rows);
      input.set_value(text+body.slice(caret));
      input.set_selected_range({start:text.length,end:text.length});
      if(!qid)editNote(v,input.value());
      input.focus();
      cx.notify();
    }).tooltip(skill.path));
  }
}
