import { retainedSkills } from "./chat-draft.js";
import { afterComposition } from "./compose-edit.js";
import { assign, selection } from "./compose-model.js";
import { splitReply, withReply } from "./reply.js";

// The existing draft keeps its own reply. Only strip a quote when the reply
// strip can reproduce exactly the same text on resend.
export function restorePrompt(state, body, files, skills) {
  const parsed=splitReply(body);
  let reply=state.reply;
  if (!reply && parsed.quote) {
    const name=body.startsWith("> Replying to my earlier message:") ? "" : parsed.author;
    const target={name,text:parsed.quote};
    if (withReply(target,parsed.text)===body) {
      reply=target;
      body=parsed.text;
    }
  }
  const kept=state.body.trimEnd(), returned=body.trimEnd();
  let text=state.body;
  if (returned.trim()) {
    if (!kept || /^\/(?:new|clear|compact)$/i.test(kept.trim())) text=body;
    else if (kept!==returned && !kept.endsWith("\n\n"+returned)) text=kept+"\n\n"+body;
  }
  const picks=retainedSkills(text,[...(state.skills || []),...(skills || [])]);
  return {...state,body:text,...(picks.length?{skills:picks}:{}),files:[...new Set([...state.files,...files])],...(reply?{reply}:{})};
}

export function rewindTarget(v,m) {
  if (v.room || v.page || !["home","chat"].includes(v.chat?.kind) || m.role!=="owner" ||
      m.source || m.asker || m.automationRun || m.item || m.purpose || m.question || m.reply_to ||
      !["saved","sent"].includes(m.delivery) || m.id<=(v.chat.launch||0)) return;
  if (m.attachments && m.attachments!=="[]" && m.attachments.length && v.host.machine && v.data.chatUploads!==1)
    return "この実行先の添付は入力欄に戻せません。";
  if (v.drafts?.state?.goal) return "目標の入力を解除してください。";
  if (v.busy || v.rewinding || v.chat.queued || v.chat.running || v.editQueue) return "作業が終わってから巻き戻してください。";
  if (!v.ready || v.chat.closed || v.bot.paused || !selection(v)) return "会話の準備ができていません。";
  const own=(r)=>!r.purpose || ["woken","asked"].includes(r.purpose) || r.purpose==="continuation" && r.nonce?.startsWith("limit/");
  if (v.data.messages.some((r)=>r.id>=m.id && (r.source || r.item || r.question || !own(r) ||
      !["owner","agent","progress","tool","woken"].includes(r.role)))) return "別の仕事に関係する発言は巻き戻せません。";
  return "";
}

export function requestRewind(v,cx,m) {
  if (rewindTarget(v,m)!=="" || v.confirm || !v.canUseComposer()) return;
  const origin=selection(v), key=v.drafts.key, rpc=v.rpc, stamp=v.navigationStamp;
  const params={...origin,id:m.id,returnAttachments:!v.host.machine || v.data.chatUploads===1,last:v.chat.latest || v.data.messages.at(-1)?.id};
  const same=()=>!v.closed && v.active && v.rpc===rpc && v.mode==="home" && v.navigationStamp===stamp &&
    v.drafts.key===key && v.cid===params.chat && v.data.root===params.expectedRoot &&
    v.data.environmentId===params.expectedEnvironment && !v.page;
  const unchanged=()=>same() && v.data.messages.some((r)=>r.id===m.id && r.body===m.body) &&
    (v.chat.latest || v.data.messages.at(-1)?.id)===params.last;
  const pending=v.rewinding={key};
  cx.spawn(async(c)=>{
    let result;
    try {
      result=await rpc.call("chat.rewindCheck",params);
      if (!unchanged() || !result?.epoch) throw Error("会話が変わりました。確認し直してください。");
    } catch (error) {
      if (same()) v.error=String(error);
      return;
    } finally {
      if (v.rewinding===pending) v.rewinding=null;
      if (!v.closed) c.notify();
    }
    if (!same() || v.confirm || rewindTarget(v,m)!=="") return;
    const canRestore=result.restoreFiles===true && !!result.fileCheckpoint;
    const dialog=v.confirm={
      ...(canRestore?{restoreFiles:true}:{}),
      cancel:"キャンセル", yes:"ここに巻き戻す", cancelFirst:true,
      message:"この発言以降を閉じた会話に移し、元の文を入力欄に戻します。"+
        (canRestore?"作業ファイルを戻すと、この発言後に手動で加えた変更も失われます。":"ファイルの変更は残ります。"),
      save(ctx) {
        if (!unchanged() || rewindTarget(v,m)!=="") {
          if (same()) v.error="確認中に会話が変わりました。確認し直してください。";
          return;
        }
        if (new Set([...(result.draftFiles||[]),...v.drafts.state.files]).size>20) {
          v.error="現在の添付と合わせて20件を超えます。添付を減らしてください。";
          return;
        }
        const restore=canRestore && dialog.restoreFiles===true;
        const request={...params,expectedEpoch:result.epoch,...(restore?{restoreFiles:true,fileCheckpoint:result.fileCheckpoint}:{})};
        const supportsReceipt=v.data.rewindFiles===1;
        const token=v.rewinding={key,id:m.id};
        (v.rewindStates ||= new Map()).set(key,token);
        v.error="";
        ctx.spawn(async(task)=>{
          let answer, unknown=false;
          try {
            const deadline=task.sleep(200000).then(()=>{ throw Object.assign(Error("結果不明"),{timeout:true}); });
            answer=await Promise.race([rpc.call("chat.rewind",request),deadline]);
            if (restore && answer?.filesRestored!==true || answer?.chat!==params.chat || typeof answer.draft!=="string" ||
                answer.draft!==(result.draft??m.body) ||
                JSON.stringify(answer.draftSkills??[])!==JSON.stringify(result.draftSkills??[]) ||
                JSON.stringify(answer.draftFiles??[])!==JSON.stringify(result.draftFiles??[]))
              throw Object.assign(Error("巻き戻し結果を確認できません。"),{code:"invalid_runtime_response"});
          } catch (error) {
            answer=undefined;
            unknown=error.timeout || error.requestSent!==false &&
              ["runtime_timeout","invalid_runtime_response","remote_runtime_unavailable"].includes(error.code);
            if (unknown && supportsReceipt && !v.closed) {
              try {
                const receipt=await Promise.race([rpc.call("chat.rewindResult",request),task.sleep(12000).then(()=>null)]);
                if (receipt?.committed===true && receipt.chat===params.chat && receipt.expectedEpoch===result.epoch &&
                    receipt.filesRestored===restore && typeof receipt.epoch==="string" && receipt.epoch!==result.epoch) {
                  answer={...result,epoch:receipt.epoch,keptFilesOfUnknownAge:receipt.keptFilesOfUnknownAge===true};
                  unknown=false;
                }
              } catch { /* The original outcome remains unknown. */ }
            }
            if (same() && !answer) v.error=unknown?"巻き戻しの結果は不明です。履歴を確認してください。":String(error);
          }
          if (v.rewindStates.get(key)!==token) return;
          const here=()=>!v.closed && v.drafts.key===key && v.cid===params.chat &&
            v.data.root===params.expectedRoot && v.data.environmentId===params.expectedEnvironment;
          if (answer || unknown) {
            if (answer?.keptFilesOfUnknownAge && here()) v.error="変更時期を確認できないファイルは残しました。";
            const restored=answer || result;
            const apply=()=>{
              const files=restored.draftFiles || [];
              try {
                if (here()) v.drafts.edit(v.inputs.message.value());
                v.drafts.returnMessage(key,restored.draft??m.body,files,(state,body,paths)=>restorePrompt(state,body,paths,restored.draftSkills));
                if (here()) {
                  assign(v,v.drafts.state.body);
                  if (same()) v.inputs.message.focus();
                }
              } catch {
                if (here()) v.error="巻き戻し前の会話を開き、元のメッセージを確認してください。";
              }
            };
            if (here()) afterComposition(v,apply);
            else apply();
          }
          if (answer && !v.closed) {
            token.awaiting=true;
            token.hidden=!same();
            if (here()) v.reload(task);
            task.notify();
            await task.sleep(120000);
            if (v.rewindStates.get(key)!==token) return;
            if (same() && !token.hidden && v.groupTranscriptVisible()) v.error="巻き戻し後の履歴を確認できません。会話を開き直してください。";
          }
          v.rewindStates.delete(key);
          if (v.rewinding===token) v.rewinding=null;
          if (here()) v.reload(task);
          if (!v.closed) task.notify();
        });
      },
    };
    c.notify();
  });
}
