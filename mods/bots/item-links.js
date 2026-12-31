import { button, small, clip, card, row, col } from "./ui.js";
import { profileOrigin } from "./profile.js";
import { confirmWorkerStop, workerActivity, workerOrigin } from "./work-view.js";
import { loadHistory } from "./automation-history.js";
import { openJob, scheduleOrigin, stillHere } from "./automation-actions.js";
import { linkTarget } from "./item-list.js";

function preview(v,x,link,cx) {
  const origin=profileOrigin(v), rpc=v.rpc, session=rpc.session, stamp=v.navigationStamp;
  if (!origin || !x.uid || v.offline || v.bot.shareViewer) return;
  const state={link:link.id,item:x.uid};
  v.itemPreviewFile=state;
  const current=()=>!v.closed && v.active && v.rpc===rpc && rpc.session===session && v.item===x.id &&
    JSON.stringify(profileOrigin(v))===JSON.stringify(origin) && v.navigationStamp===stamp &&
    v.itemPreviewFile===state && !v.offline && v.data.items.some(y=>y.uid===x.uid && y.bot===x.bot);
  cx.spawn(async c=>{
    try {
      const data=await rpc.call("item.file",{...origin,link:link.id,uid:x.uid,bot:x.bot});
      if (current()) state.text=data.text;
    } catch (err) {if(current()) state.error=String(err);}
    if (current()) c.notify();
  });
}

function hover(v,x,d,on,cx) {
  if (!on) {
    if (v.itemWorkerHover?.id===d.id) v.itemWorkerHover=null;
    cx.notify();
    return;
  }
  const waiting=v.itemWorkerHover={id:d.id,item:x.uid};
  cx.spawn(async c=>{
    await c.sleep(400);
    if (v.closed || v.offline || !v.active || v.itemWorkerHover!==waiting || v.item!==x.id) return;
    waiting.shown=true;
    c.notify();
  });
}

export function itemLinks(v,pane,x,closed,doItem) {
  const links=v.data.links?.filter(l=>l.item===x.id) || [];
  if (!links.length) return;
  if (!closed && x.uid && !v.offline && !v.bot.shareViewer && v.data.features?.github && v.data.github?.connected &&
      links.some(l=>l.kind==="pr" || l.kind==="dispatch"))
    pane.child(button("item-refresh-pr","GitHub で PR の状態を再確認",cx=>{
      if (!profileOrigin(v) || v.busy || v.itemSaving || v.item!==x.id) return;
      v.request(cx,"item.refreshPrs",{uid:x.uid,item:x.id,revision:x.revision,bot:x.bot},r=>{
        if (v.item===x.id) v.hint=r.checked+" / "+r.requested+" 件を確認しました。";
      });
    }));
  const visible=v.itemLinkExpanded && !v.offline?links:links.slice(0,3);
  for (const l of visible) {
    const box=col(3).id("item-link-"+l.id);
    const target=linkTarget(l);
    const rows=()=>v.data.dispatches || [];
    const worker=target.dispatch && rows().find(d=>d.id===target.dispatch);
    const chat=worker && v.data.chats.find(c=>c.id===worker.worker && !c.closed);
    const job=target.job && v.data.jobs.find(j=>j.id===target.job);
    const original=job && scheduleOrigin(v);
    const label=worker?"Worker  ·  "+(chat?.title||worker.title||l.name):job?"自動化  ·  "+job.title:l.name;
    const current=()=>!v.offline && v.active && !v.closed && v.item===x.id && !!profileOrigin(v) &&
      v.data.items.some(y=>y.uid===x.uid && y.bot===x.bot);
    const open=cx=>{
      if (!current()) return;
      if (target.web) cx.open_url(target.web);
      else if (chat) v.select(cx,chat.id,x.id);
      else if (job && v.data.features?.automations!==false) {
        if (stillHere(v,original)) {openJob(v,job,job.ownerBot);loadHistory(v,cx);}
      }
      else if (target.file) preview(v,x,l,cx);
      else cx.write_to_clipboard(l.target);
    };
    const actions=row(2);
    actions.child(button("link-"+l.id,clip((target.web||chat||job||target.file?"↗  ":"コピー  ")+label),open,"raised")
      .flex_1().min_w(0).tooltip(l.target).opacity(v.offline?0.5:1));
    if (l.state && !closed && !v.offline && !v.bot.shareViewer)
      actions.child(button("linkState-"+l.id,l.state==="open"?"PR を終了済みにする":"未完了に戻す",
        cx=>doItem(cx,"linkState",{link:l.id,state:l.state==="open"?"closed":"open"})));
    box.child(actions);
    if (worker && !v.offline) {
      box.on_hover((over,cx)=>hover(v,x,worker,over,cx));
      const shown=v.itemWorkerHover;
      if (shown?.shown && shown.id===worker.id && shown.item===x.uid) {
        const detail=card().child(small(label)).child(small(workerActivity(worker) ||
          ({running:"実行中",waiting:"回答待ち",quota:"利用上限",reported:"完了",done:"完了",failed:"失敗",stopped:"停止"})[worker.state] || "状態不明"));
        if (worker.summary) detail.child(small(worker.summary));
        if (chat) detail.child(button("view-worker-"+l.id,"会話を開く",open));
        if (worker.worker && !worker.ended && !v.bot.shareViewer && worker.ownerActionsAvailable!==false && worker.parent===(v.chat?.parent||v.cid)) {
          const args={...workerOrigin(v),expectedParent:worker.parent,id:worker.id,settled:worker.settled,worker:worker.worker};
          detail.child(button("stop-linked-"+l.id,"停止",()=>{
            if (!v.busy && !v.itemSaving && current()) confirmWorkerStop(v,worker,label,args,current,rows);
          },"warn").opacity(v.busy||v.itemSaving?0.4:1));
        }
        box.child(detail);
      }
    }
    const view=v.itemPreviewFile;
    if (!v.offline && view?.link===l.id && view.item===x.uid)
      box.child(card().child(small(view.error??view.text??"読み込んでいます…"))
        .child(button("close-link-"+l.id,"閉じる",()=>{v.itemPreviewFile=null;})));
    pane.child(box);
  }
  if (links.length>3 && !v.offline)
    pane.child(button("expand-item-links",v.itemLinkExpanded?"折りたたむ":"ほか "+(links.length-3)+" 件",()=>{
      v.itemLinkExpanded=!v.itemLinkExpanded;
    }));
}
