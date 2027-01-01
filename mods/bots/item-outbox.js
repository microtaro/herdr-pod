// Keep a queue per host and immutable item. Nothing loaded from disk starts a
// network request, or authorizes the desktop to read a file, on its own.
import { route, stored, uploadProblem } from "./chat-upload.js";
import { groupMessageId } from "./model.js";
import { postingResult } from "./item-list.js";
import { commentKey } from "./chat-draft.js";

export function postKey(v,x) {
  return JSON.stringify([commentKey(v.host,v.data,x),x.uid]);
}
const slot = key => "bots.itemPosts.v1."+key;
const listed = (v,key) => {
  const head=v.itemPosts.get(key);
  return head ? [head,...head.next] : [];
};
const seen = (v,x,post) => (v.data.events||[]).some(e=>e.item===x.id && (
  post.eventId && "e"+e.id===post.eventId ||
  post.params.requestId && e.request_key===post.params.requestId && e.actor==="owner"));
const same = (v,x,post) => !v.closed && post.key===postKey(v,x) && post.bot===x.bot && post.chat===x.chat &&
  post.params.expectedRoot===v.data.root && post.params.expectedEnvironment===v.data.environmentId &&
  (post.params.item===x.id || post.params.item===x.uid) && (!post.answer || post.params.uid===x.uid);

function save(v,key) {
  const storage=v.comments.storage, rows=listed(v,key);
  try {
    if (rows.length) storage.setItem(slot(key),JSON.stringify(rows.map(({next,busy,cancel,...post})=>post)));
    else storage.removeItem(slot(key));
  } catch {v.error="送信待ちの情報をこの端末に保存できません。";}
}
function replace(v,key,rows) {
  const [first,...rest]=rows;
  if (first) {first.next=rest;v.itemPosts.set(key,first);}
  else v.itemPosts.delete(key);
  save(v,key);
}
export function pickedSkills(v,x,body,kind) {
  const options=v.data.itemSkills;
  const picks=(kind==="answer"?v.answerSkills:v.commentSkills)?.get(postKey(v,x))||[];
  const skills=[];
  for (const {name,path,prefix} of picks) {
    const token=prefix+name;
    let present=false;
    for(let i=body.indexOf(token);i>=0;i=body.indexOf(token,i+1)) {
      if ((prefix!=="/" || !i || /\s/u.test(body[i-1])) && !/[\w:-]/.test(body[i+token.length]||"")) {
        present=true;
        break;
      }
    }
    if(!present || skills.some(s=>s.path===path)) continue;
    if(options?.item!==x.id || options.bot!==x.bot || options.prefix!==prefix ||
      !options.entries.some(s=>s.name===name && s.path===path)) throw Error("スキルを選び直してください。");
    skills.push({name,path});
  }
  if(skills.length>16) throw Error("スキルは16件までです。");
  return skills;
}
export function fileScope(v,x) {
  return JSON.stringify([postKey(v,x),x.chat,route(v)]);
}
export function allowFiles(v,x,paths) {
  const picked=(v.itemFiles ||= new Map());
  for (const path of paths) picked.set(path,fileScope(v,x));
}
function selectionProblem(v,x,files) {
  if(!v.host.machine || !files?.length) return "";
  if(!v.data.itemCapabilities?.includes("item-uploads") || !x.chat || !x.uid)
    return "添付先の会話と接続先の Pod を確認してください。";
  return uploadProblem(v) || (files.every(f=>v.itemFiles?.get(f)===fileScope(v,x)) ? "" : "この端末のファイルを選び直してください。");
}
// The local runtime may change across a restart. A retained attachment
// belongs to the registered remote store and immutable item, not to a socket.
// The receiver independently verifies every submitted path and file digest.
function retained(v,x,post) {
  if(!v.host.machine || !same(v,x,post) || !post.binding ||
      post.binding!==route(v).attachmentBinding || !Array.isArray(post.params.files))return [];
  const files=post.transferred;
  return Array.isArray(files) && files.length<=post.params.files.length &&
    files.every(f=>typeof f==="string" && stored(v,f)) ? files : [];
}
export function filesToReselect(v,x,post) {
  if(!post.returned || !post.params.requestId || !Array.isArray(post.params.files) || post.saved ||
      !same(v,x,post) || v.host.machine && post.binding!==route(v).attachmentBinding) return [];
  return post.params.files.slice(retained(v,x,post).length);
}
export function reselect(v,cx,x,post,chosen) {
  const remaining=filesToReselect(v,x,post);
  if (!chosen?.length || v.closed || !v.active || v.item!==x.id ||
      v.itemPosts.get(post.key)!==post || post.busy || !remaining.length) return;
  if(chosen.length!==remaining.length || remaining.some(path=>!chosen.includes(path))){
    v.error="転送が終わっていない元のファイルを選択してください。";cx.notify();return;
  }
  allowFiles(v,x,chosen);
  post.returned=false;
  post.blocked=false;
  post.error="ファイルを確認しました。再試行できます。";
  post.scope=fileScope(v,x);
  save(v,post.key);
  cx.notify();
}
async function wireParams(v,c,x,post,rpc,valid) {
  const p=post.params;
  if (!v.host.machine || !p.files?.length) return p;
  const completed=retained(v,x,post);
  if(completed.length!==p.files.length && (post.returned || post.scope!==fileScope(v,x)) ||
     uploadProblem(v) || post.binding!==route(v).attachmentBinding)
    throw Error("添付先が変わりました。ファイルを選び直してください。");
  if(post.wire && !post.returned) return post.wire;
  post.scope=fileScope(v,x);
  const out={...p,files:[],itemUploads:true,botId:x.bot,expectedItemChat:x.chat};
  out.files.push(...completed);
  for (const path of p.files.slice(completed.length)) {
    if(!valid()) throw Error("転送を中止しました。");
    const origin={expectedRoot:p.expectedRoot,expectedEnvironment:p.expectedEnvironment,
      botId:x.bot,chat:x.chat,itemUid:x.uid,...route(v),attempt:groupMessageId()};
    let active=true;
    post.cancel=()=>{
      if(!active)return;
      active=false;
      void rpc.call("chat.cancelAttachment",origin).catch(()=>{});
    };
    try {
      const r=await Promise.race([
        rpc.call("chat.sendAttachment",{...origin,path}),
        c.sleep(30000).then(()=>{throw Error("転送が30秒以内に完了しませんでした。");})
      ]);
      if(!active || !valid() || post.scope!==fileScope(v,x) || r?.attempt!==origin.attempt ||
        typeof r.path!=="string" || !stored(v,r.path)) throw Error("添付先のファイルを確認できません。");
      active=false;
      out.files.push(r.path);
      post.transferred=[...out.files];
      save(v,post.key);
    } finally {post.cancel();post.cancel=null;}
  }
  // A retry uses the exact same body, request id and committed remote paths.
  function rewrite(value) {
    const replacements=new Map(p.files.map((path,i)=>[path,out.files[i]]));
    const keys=[...replacements.keys()].sort((a,b)=>b.length-a.length);
    let text=value, result="";
    while(text){
      let at=-1,first;
      for(const path of keys) {
        const pos=text.indexOf(path);
        if(pos>=0 && (at<0||pos<at)){at=pos;first=path;}
      }
      if(at<0){result+=text;break;}
      result+=text.slice(0,at)+replacements.get(first);
      text=text.slice(at+first.length);
    }
    return result;
  }
  for(const name of ["text","body"]) if(typeof out[name]==="string")out[name]=rewrite(out[name]);
  if(out.answers)out.answers=Object.fromEntries(Object.entries(out.answers).map(([id,text])=>[id,rewrite(text)]));
  post.wire=out;
  post.returned=false;
  save(v,post.key);
  return out;
}
export function advance(v,cx,x,post,retry=false) {
  if (!post || post.busy || post.blocked || post.saved || post.error && !retry ||
      !v.active || v.offline || v.busy || v.bot?.shareViewer || v.item!==x.id ||
      v.itemPosts.get(post.key)!==post || !same(v,x,post)) return;
  const rpc=v.rpc, session=rpc.session;
  const valid=()=>v.itemPosts.get(post.key)===post && rpc===v.rpc && rpc.session===session &&
    !v.offline && !v.closed && same(v,x,post) && v.data.items.some(i=>i.id===x.id && i.uid===x.uid && i.chat===x.chat && i.bot===x.bot);
  // The previous comment may have bumped the work revision. Only rebase
  // an unsent form when its entire set of questions is still current.
  if(post.queuedAnswer && post.params.questionId && !post.wire) {
    const live=v.data.questions.filter(q=>q.item===x.id);
    if(live.length===Object.keys(post.params.answers).length &&
       live.every(q=>q.event_id===post.params.questionId && Object.hasOwn(post.params.answers,String(q.id))))
      post.params.revision=x.revision;
    post.queuedAnswer=false;
  }
  post.busy=true;
  post.error=null;
  cx.spawn(async c=>{
    try {
      const params=await wireParams(v,c,x,post,rpc,valid);
      if(!valid()) throw Error("仕事の担当か接続先が変わりました。");
      const result=await rpc.call(post.op,params);
      if(v.itemPosts.get(post.key)!==post) return;
      if(!postingResult(post,result)) {
        if(result?.eventId) {post.saved=true;post.eventId=result.eventId;}
        else replace(v,post.key,post.next);
      }
    } catch(error) {
      if(v.itemPosts.get(post.key)!==post) return;
      postingResult(post,null,String(error));
      if(post.params.questionId && /item_changed/.test(String(error)) &&
          v.item===x.id && same(v,x,post) && v.comments.key===commentKey(v.host,v.data,x)) {
        const state=v.comments.state;
        const original=post.original??post.body;
        const shift=original.length+(original && state.body?1:0);
        v.comments.update({body:[original,state.body].filter(Boolean).join("\n"),
          files:[...new Set([...(post.params.files||[]),...state.files])],
          chips:[...(post.chips||[]),...(state.chips||[]).map(chip=>({...chip,start:chip.start+shift}))],
          responding:{hidden:true}});
        v.inputs.note.set_value(v.comments.state.body);
        replace(v,post.key,post.next);
        v.error="質問が変更されたため、回答を入力欄に戻しました。";
      }
    } finally {
      post.busy=false;
      save(v,post.key);
      if(!v.closed && v.rpc===rpc && rpc.session===session) {v.reload(c);c.notify();}
    }
  });
}

export function enqueue(v,cx,x,post) {
  if(!v.active || v.offline || v.busy || v.bot?.shareViewer || v.item!==x.id) return false;
  const problem=selectionProblem(v,x,post.params.files);
  if(problem) {v.error=problem;cx.notify();return false;}
  Object.assign(post,{bot:x.bot,chat:x.chat,at:Date.now(),scope:fileScope(v,x),binding:v.host.machine?route(v).attachmentBinding:null,next:[]});
  if(!same(v,x,post)) return false;
  const head=v.itemPosts.get(post.key);
  if(head) {post.queuedAnswer=!!post.answer;head.next.push(post);}
  else v.itemPosts.set(post.key,post);
  save(v,post.key);
  v.itemDetailScroll.scroll_to_item(v.itemDetailBottom||0);
  advance(v,cx,x,post);
  return true;
}

export function discard(v,cx,x,post) {
  if (v.itemPosts.get(post.key)!==post || post.busy && !post.cancel) return;
  post.cancel?.();
  replace(v,post.key,post.next);
  advance(v,cx,x,v.itemPosts.get(post.key));
  cx.notify();
}

export function refreshPosts(v,cx,x) {
  if(!x || !v.comments || !x.uid || v.bot?.shareViewer) return;
  const key=postKey(v,x);
  if(!v.itemPosts.has(key)) {
    try {
      const rows=JSON.parse(v.comments.storage.getItem(slot(key))||"[]");
      if(!Array.isArray(rows))throw Error();
      const restored=rows.filter(p=>p.key===key && same(v,x,p) &&
        p.op===(p.answer?"item.answer":"bots.items.owner.comment") && !seen(v,x,p))
        .map(p=>{
          const missing=(p.params.files?.length||0)-retained(v,x,p).length;
          return {...p,wire:null,next:[],busy:false,cancel:null,saved:false,returned:true,
            blocked:!p.params.requestId || !!missing,
            error:missing?"未転送の添付を選び直してください。":"前回の投稿が届いたか確認してください。"};
        });
      if(restored.length) replace(v,key,restored);
      else if(rows.length) v.comments.storage.removeItem(slot(key));
    } catch {v.error="送信待ちのコメントを復元できません。";}
  }
  const rows=listed(v,key);
  if(!rows.length) return;
  const pending=rows.filter(post=>post.busy || !seen(v,x,post));
  for(const post of rows) if(!pending.includes(post)) for(const path of post.params.files||[]) {
    if(!v.comments.state.files.includes(path) && !pending.some(p=>p.params.files?.includes(path))) {
      v.itemFiles?.delete(path);
      v.releaseClipboard?.(v,cx,path);
    }
  }
  if(pending.length!==rows.length) replace(v,key,pending);
  advance(v,cx,x,v.itemPosts.get(key));
}
