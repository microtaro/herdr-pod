import { answerText, postingResult } from "./item-list.js";
import { profileOrigin } from "./profile.js";
import { groupMessageId } from "./model.js";
import { row,small } from "./ui.js";
import { pickFiles } from "herdr";
import { hostPath } from "./host.js";
import { commentKey } from "./chat-draft.js";
import { button, clip } from "./ui.js";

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
    drafts.edit(input.value());
    input.set_value(drafts.open(key));
  } catch {
    drafts.key = null;
    input.set_value("");
    v.error = "この仕事のコメントを復元できません。";
  }
}

export function postKey(v,x) {
  return JSON.stringify([commentKey(v.host,v.data,x),x.uid]);
}

export function commentReady(v,x) {
  const key=commentKey(v.host,v.data,x);
  const input=v.inputs.note.value();
  return !!(key && v.comments.key===key && v.active && !v.itemPicking && !v.confirm && !v.itemSaving && !v.offline &&
    !v.busy && !v.bot.shareViewer && !v.itemPosts.has(postKey(v,x)) && input.length<=8000 &&
    (input.trim() || v.comments.state.files.length));
}

function send(v,cx,x,post) {
  const {key,params,op}=post;
  const rpc=v.rpc, session=rpc.session;
  if (post.busy || !v.active || v.offline || v.busy || v.bot.shareViewer || v.item!==x.id ||
      postKey(v,x)!==key || !profileOrigin(v) || params.expectedRoot!==v.data.root ||
      params.expectedEnvironment!==v.data.environmentId || post.blocked) return;
  post.bot=x.bot;
  post.busy=true;
  post.error=null;
  v.itemPosts.set(key,post);
  v.itemDetailScroll.scroll_to_item(v.itemDetailBottom||0);
  cx.spawn(async c=>{
    try {
      const result=await rpc.call(op,params);
      if (!postingResult(post,result) && v.itemPosts.get(key)===post) v.itemPosts.delete(key);
    } catch (e) {
      postingResult(post,null,String(e));
    } finally {
      post.busy=false;
      if (!v.closed && v.rpc===rpc && rpc.session===session) {v.reload(c);c.notify();}
    }
  });
  return true;
}

export function pendingComment(v,x,footer) {
  const key=postKey(v,x), post=v.itemPosts.get(key);
  if (!post) return;
  footer.child(small((post.busy?"送信中　":post.saved?"記録済み　":"送信できませんでした　")+String(post.body||"添付ファイル").slice(0,160)));
  if (post.error) {
    footer.child(small(post.error));
    const controls=row(3);
    if (!(post.blocked || v.offline || v.bot.shareViewer)) controls.child(button("item-post-retry","再試行",cx=>send(v,cx,x,post)));
    if (post.answer && post.body)
      controls.child(button("item-post-copy","回答全文をコピー",cx=>cx.write_to_clipboard(post.body)));
    if (!post.saved && !post.answer && !v.inputs.note.value() && !v.comments.state.files.length)
      controls.child(button("item-post-draft","下書きに戻す",()=>{
        if (key!==postKey(v,x) || v.inputs.note.value() || v.comments.state.files.length) return;
        v.comments.edit(post.body);
        v.inputs.note.set_value(post.body);
        v.comments.addFiles(v.comments.key,post.params.files);
        v.itemPosts.delete(key);
      }));
    controls.child(button("discard-post","閉じる",()=>v.itemPosts.delete(key)));
    footer.child(controls);
  }
}

export function submitAnswers(v,cx,x,answers,skipIds,skipRest) {
  const origin=profileOrigin(v);
  if (!origin || v.itemPosts.has(postKey(v,x))) return;
  const caps=v.data.itemCapabilities||[];
  const params={...origin,item:x.id,uid:x.uid,revision:x.revision,answers,skipRest};
  const group=v.data.questions.filter(q=>q.item===x.id);
  const event=group[0]?.event_id;
  if (!group.length || event && answerText(group,answers).length>8000) return;
  if (event && group.every(q=>q.event_id===event) && caps.includes("comment-id")) {
    params.requestId=groupMessageId();
    params.questionId=event;
    if (caps.includes("skip")) params.skipIds=skipIds;
  }
  const submit=c=>send(v,c,x,{key:postKey(v,x),params,op:"item.answer",answer:true,body:group.map(q=>answers[q.id]).join("\n")});
  if (skipRest && Object.values(answers).some(s=>!s))
    v.confirm={message:"空欄の質問は見送り、入力した回答を送りますか？",yes:"送信",save:submit};
  else submit(cx);
}

export function submitComment(v,cx,item,toChat=false) {
  if (!item || item.id!==v.item || !commentReady(v,item)) return;
  const origin=profileOrigin(v);
  if (!origin) return;
  const input=v.inputs.note, body=input.value();
  v.comments.edit(body);
  const state=v.comments.state, files=[...state.files];
  if (files.length && v.host.machine) {
    v.error="このマシンのファイルを別ホストには添付できません。";
    cx.notify();
    return;
  }
  const params={...origin,item:item.uid||item.id,botId:item.bot,files,plain:true};
  if (v.data.itemCapabilities?.includes("comment-id")) params.requestId=groupMessageId();
  // The record-only action must not forward text to a conversation.
  params[toChat?"text":"body"]=body;
  if (!send(v,cx,item,{key:postKey(v,item),params,op:"bots.items.owner.comment",body})) return;
  try {
    if (v.comments.sent(v.comments.key,state) && input.value()===body) input.set_value("");
  } catch {v.error="送信中の下書きを消せませんでした。";}
}

export function commentFiles(v, item, footer, controls) {
  const key = commentKey(v.host, v.data, item);
  const files = v.comments.key === key ? v.comments.state.files : [];
  for (const [n, path] of files.entries()) {
    footer.child(
      button("comment-file-" + n, clip("×  " + path.split(/[\\/]/).pop()), () => {
        v.comments.removeFile(key, path);
      })
        .tooltip(path)
        .py(2),
    );
  }
  if (!v.host.machine)
    controls.child(
      button("note-attach", "＋", (cx) => {
        if (v.busy || v.offline || v.itemPicking) return;
        v.itemPicking=key;
        cx.spawn(async (c) => {
          try {
            const chosen = await pickFiles({ multiple: true, prompt: "コメントに添付" });
            if (v.comments.key !== key || v.busy || v.host.machine) return;
            v.comments.addFiles(
              key,
              (chosen || []).map((file) => hostPath(file, v.host)),
            );
          } catch (e) {
            v.error = String(e);
          }
          finally { if (v.itemPicking===key) v.itemPicking=null; }
          c.notify();
        });
      })
        .px(5)
        .tooltip("コメントに添付"),
    );
}
