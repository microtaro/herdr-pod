import { afterComposition } from "./compose-edit.js";
import { assign, selection } from "./compose-model.js";

export function rewindTarget(v,m) {
  if (v.room || v.page || !["home","chat"].includes(v.chat?.kind) || m.role!=="owner" ||
      m.source || m.asker || m.automationRun || m.item || m.purpose || m.question || m.reply_to ||
      !["saved","sent"].includes(m.delivery) || m.id<=(v.chat.launch||0)) return;
  if (m.attachments && m.attachments!=="[]" && m.attachments.length && v.host.machine)
    return "この実行先の添付は入力欄に戻せません。";
  if (v.drafts?.state?.goal) return "目標の入力を解除してください。";
  if (v.busy || v.rewinding || v.chat.queued || v.chat.running || v.editQueue) return "作業が終わってから巻き戻してください。";
  if (!v.ready || v.chat.closed || v.bot.paused || !selection(v)) return "会話の準備ができていません。";
  if (v.data.messages.some((r)=>r.id>=m.id && (r.source || r.item || r.question || r.purpose ||
      !["owner","agent","tool"].includes(r.role)))) return "別の仕事に関係する発言は巻き戻せません。";
  return "";
}

export function requestRewind(v,cx,m) {
  if (rewindTarget(v,m)!=="" || v.confirm || !v.canUseComposer()) return;
  const origin=selection(v), key=v.drafts.key, rpc=v.rpc, stamp=v.navigationStamp;
  const params={...origin,id:m.id,returnAttachments:!v.host.machine,last:v.chat.latest || v.data.messages.at(-1)?.id};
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
    v.confirm={
      cancel:"キャンセル", yes:"ここに巻き戻す", cancelFirst:true,
      message:"この発言以降を閉じた会話に移し、元の文を入力欄に戻して編集・再送できるようにします。ファイルの変更は残ります。",
      save(ctx) {
        if (!unchanged() || rewindTarget(v,m)!=="") {
          if (same()) v.error="確認中に会話が変わりました。確認し直してください。";
          return;
        }
        if (new Set([...(result.draftFiles||[]),...v.drafts.state.files]).size>20) {
          v.error="現在の添付と合わせて20件を超えます。添付を減らしてください。";
          return;
        }
        const token=v.rewinding={key,id:m.id};
        (v.rewindStates ||= new Map()).set(key,token);
        v.error="";
        ctx.spawn(async(task)=>{
          let answer, unknown=false;
          try {
            const deadline=task.sleep(200000).then(()=>{ throw Object.assign(Error("結果不明"),{timeout:true}); });
            answer=await Promise.race([rpc.call("chat.rewind",{...params, expectedEpoch:result.epoch}),deadline]);
            if (answer?.chat!==params.chat || typeof answer.draft!=="string" ||
                answer.draft!==(result.draft??m.body) ||
                JSON.stringify(answer.draftFiles??[])!==JSON.stringify(result.draftFiles??[]))
              throw Object.assign(Error("巻き戻し結果を確認できません。"),{code:"invalid_runtime_response"});
          } catch (error) {
            answer=undefined;
            unknown=error.timeout || error.requestSent!==false &&
              ["runtime_timeout","invalid_runtime_response","remote_runtime_unavailable"].includes(error.code);
            if (same()) v.error=unknown?"巻き戻しの結果は不明です。履歴を確認してください。":String(error);
          }
          if (v.rewindStates.get(key)!==token) return;
          const here=()=>!v.closed && v.drafts.key===key && v.cid===params.chat &&
            v.data.root===params.expectedRoot && v.data.environmentId===params.expectedEnvironment;
          if (answer || unknown) {
            const restored=answer || result;
            const apply=()=>{
              const files=restored.draftFiles || [];
              try {
                if (here()) v.drafts.edit(v.inputs.message.value());
                v.drafts.returnMessage(key,restored.draft??m.body,files);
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
