import { row, col, button, small, clip, fill, theme } from "./ui.js";
import { composeScope, dropQueued, canBatch, checkSubmission, unconfirmed, layoutQueue, performQueue, queueFor, queueTitle, queueSendLabel, selection } from "./queue-model.js";
import { agentName } from "./launch-options.js";
import { startQueue } from "./composer-input.js";

export function refreshQueueFocus(v,cx) {
  const focus=v.queueFocus ||= new Map();
  const rows=queueFor(v)?.cards || [];
  const ids=new Set(rows.filter(m=>m.movable).map(m=>m.id));
  for (const [id,handle] of focus) if (!ids.has(id)) {
    handle.release();
    focus.delete(id);
  }
  for (const id of ids) if (!focus.has(id)) focus.set(id,cx.focus_handle());
}
function tool(id,text,action,enabled,label=text) {
  return button("queue-"+id,text,c=>{ if (enabled) action(c); })
    .py(3).px(5).tooltip(label).accessibility_label(label).opacity(enabled?1:0.42);
}

export function queueView(v,body) {
  const q=queueFor(v),s=v.compose;
  if (q && s && !v.bot.shareViewer) {
    const item=s.submission;
    if (item && !q.cards.some(m=>m.nonce===item.nonce)) body.child(row(4).items_center().px(8)
      .child(clip(item.removing?"取消を確認中…":"受付中　"+(item.body || "添付")).min_w(0).flex_1())
      .child(tool("withdraw","×",()=>item.cancel(),!item.removing,"送信を取り消す")));
    const unknown=unconfirmed(v);
    if (unknown) body.child(row(4).flex_wrap().items_center()
      .child(small(unknown.removing?"取消結果を確認するまで、同じ内容は送信しません。":
        "受付を確認できません。同じ内容の再送は同じ番号で照合します。",theme().blocked))
      .child(tool("check","再確認",c=>checkSubmission(v,c,true),!unknown.checking)));
  }
  if (!q || !s || !q.cards.length || v.bot.shareViewer) {
    if (s && !q?.cards.length) layoutQueue(v,null);
    return;
  }
  const t=theme(), focused=[...v.queueFocus?.values()||[]].some(h=>h.is_focused());
  const {expanded,cap,more,rows}=layoutQueue(v,q,focused);
  const enabled=!!selection(v) && !v.busy && !v.bot.paused && !v.rewinding && !s.pending && !v.editQueue?.saving;
  const available=enabled && !v.editQueue;
  const pane=col(2).flex_none().px(8).py(3).bg(t.surface).rounded(7);
  const header=row(3).flex_wrap().items_center();
  header.child(button("queue-fold",(expanded?"⌃  ":"⌄  ")+queueTitle(q,expanded),()=>{
    s.fold=expanded;
    s.opened=!s.fold;
  }).py(4).px(4)).child(fill());
  if (q.cards.length>=2) header.child(tool("all","すべて送信",c=>performQueue(v,c,q,"sendAll"),canBatch(v,q)));
  if ((q.pause || q.limit) && q.cards.some(m=>m.clearable))
    header.child(tool("clear","すべて削除",c=>performQueue(v,c,q,"clear"),available));
  if (q.pause && q.pause!=="split" && !q.limit) header.child(tool("resume","再開",c=>performQueue(v,c,q,"resume"),available && q.permissions!==false,
    q.permissions===false?"受付時の権限に戻してから再開してください":"保留中の発言を再開"));
  pane.child(header);
  if (expanded) {
    const list=col(1).id("queued-messages").max_h((s.all||v.editQueue?6:cap)*32).overflow_y_scrollbar();
    const moving=q.cards.filter(m=>m.movable);
    for (const m of rows) {
      const item=row(4).id("queued-"+m.id).items_center().h(31).rounded(5)
        .when(s.cardOver===m.id || v.editQueue?.id===m.id,el=>el.bg(t.selected));
      const focus=v.queueFocus?.get(m.id);
      const apply=(c,action)=>performQueue(v,c,q,action,m);
      const allowed=enabled && v.editQueue?.id!==m.id;
      if (m.movable && focus) {
        item.child(tool("handle-"+m.id,"↕",()=>focus.focus(),allowed,"上下キーまたはドラッグで移動")
          .track_focus(focus).tab_stop(true).tab_index(0)
          .when(focus.is_focused(),el=>el.bg(t.selected))
          .on_key_down((e,c)=>{
            if (e.keystroke!=="up" && e.keystroke!=="down") return;
            const i=moving.indexOf(m)+(e.keystroke==="up"?-1:1);
            if (moving[i] && allowed) performQueue(v,c,q,"move",m,moving[i].id);
            c.stop_propagation();
            c.notify();
          }).on_mouse_down("left",()=>{if (allowed) s.dragCard={version:q.version,scope:composeScope(v),id:m.id,fingerprint:m.fingerprint};}));
        item.on_mouse_move((e,c)=>{
          if (e.pressed_button!=="left") s.dragCard=s.cardOver=null;
          else if (s.dragCard && s.cardOver!==m.id) {s.cardOver=m.id;c.notify();}
        }).on_mouse_up("left",(_,c)=>{
          if (allowed) dropQueued(v,c,s.dragCard,m.id);
          s.dragCard=s.cardOver=null;
          c.notify();
        });
      }
      const label=m.role==="automation"?"自動実行":m.body || "添付 "+m.attachments.length+"件";
      if (m.agent) item.child(small(agentName(m.agent)));
      item.child(clip(label.replace(/[\r\n]+/g," ")).tooltip(label.slice(0,1000)).min_w(0).flex_1());
      if (m.steer===2) item.child(small("送信中…"));
      else if (m.id===v.editQueue?.id) item.child(small("編集中"));
      else {
        if (m.editable) item.child(tool("edit-"+m.id,"編集",c=>startQueue(v,c,m),available));
        if (m.movable && !m.returned && !m.command)
          item.child(tool("hold-"+m.id,m.held?"解除":"保留",c=>apply(c,m.held?"unhold":"hold"),allowed));
        if (m.role==="owner" && !m.goal || m.role==="automation" && m.sendable)
          item.child(tool("send-"+m.id,queueSendLabel(m),c=>apply(c,"send"),allowed && m.sendable));
        if (m.clearable) item.child(tool("cancel-"+m.id,"×",c=>apply(c,"cancel"),allowed,
          m.goal?"目標操作を取り消す":"削除"));
      }
      list.child(item);
    }
    pane.child(list);
    if (more) pane.child(tool("more",s.all?"表示を減らす":"残り "+(q.cards.length-cap)+" 件を表示",()=>{
      s.all=!s.all;
    },true));
  }
  if (v.editQueue?.warning) pane.child(small(v.editQueue.warning,t.blocked));
  body.child(pane);
}
