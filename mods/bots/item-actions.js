import { button, row, small, field, card, fill } from "./ui.js";
import { names, section } from "./model.js";
import { finishMove, backFromSnooze, showDone, backToItem, itemBatches, sourceForRow, sourceForMember, memberKey, rowKey, submitItems, waitingNote, itemFilter, panelKey, visibleItems, itemRows, toggleItem } from "./item-list.js";
import { profileOrigin } from "./profile.js";
import { snoozeMenu } from "./snooze.js";
import { itemWalk } from "./work-view.js";
import { openComment } from "./item-comment.js";

export function resetItems(v) {
  v.itemSelection = new Set();
  v.itemAnchor=v.itemHover=v.itemCursor=v.itemMenu=v.itemReveal=null;
  v.showItemFilters=false;
}
export function moveItems(v,cx,items,change) {
  if (v.busy || v.itemSaving || v.offline || !v.active || v.bot?.shareViewer || !items.length) return;
  const key=panelKey(v), rpc=v.rpc, session=rpc.session, selection=v.itemSelection;
  let requests;
  try { requests=itemBatches(v,items,change); }
  catch (e) { v.error=String(e); return; }
  const current=()=>!v.closed && v.active && rpc===v.rpc && rpc.session===session && panelKey(v)===key && v.itemSelection===selection;
  if (!current() || !requests.length) return;
  v.itemSaving=true;
  v.error="";
  cx.spawn(async c=>{
    try {
      if (!current()) return;
      const errors=(await Promise.all(requests.map(async batch=>{
        const dest=batch.panel;
        if (dest.closed || dest.offline || batch.rpc!==dest.rpc || batch.session!==dest.rpc.session ||
            !profileOrigin(dest) || ![v,...v.fleet.panels].includes(dest)) return ["実行先が変更されました。"];
        const result=await submitItems(batch.rpc,batch.requests);
        if (dest!==v && !dest.closed) dest.reload(c);
        return result.map(message=>dest.host.name+"　"+message);
      }))).flat();
      if (!current()) return;
      finishMove(v,selection,errors);
    } finally {
      v.itemSaving=false;
      if (!v.closed) {v.reload(c); c.notify();}
    }
  });
}
export function chooseMove(v,items,mode,preserveReason=false) {
  if (v.itemSaving || v.busy || v.offline || v.bot?.shareViewer || !items.length) return;
  const fromSelection=v.itemMenu?.mode==="move" && v.itemMenu.items===items;
  v.itemMenu={mode,items,key:panelKey(v),fromSelection};
  if (mode==="waiting") {
    if (!preserveReason || !v.inputs.reason.value()) v.inputs.reason.set_value(items.length===1 && items[0].state==="waiting" ? items[0].reason : "");
    v.inputs.reason.focus();
  } else if (mode==="snooze") {
    v.picker="later";
    v.snoozeIndex=0;
    v.snoozeOpened=Date.now();
    v.snoozeFocus.focus();
  }
}
export function moveMenu(v,box) {
  const menu=v.itemMenu;
  if (!menu || menu.key!==panelKey(v)) return;
  const {items,mode}=menu;
  const close=()=>{v.itemMenu=null;v.picker="";};
  const pane=card().gap(4);
  if (mode==="snooze") {
    pane.child(snoozeMenu(v,(cx,until)=>moveItems(v,cx,items,{until})));
  } else if (mode==="waiting") {
    pane.child(small("待つ理由")).child(field(v.inputs.reason))
      .child(button("confirm-wait","待機中にする",cx=>{
        try { moveItems(v,cx,items,{status:"waiting",note:waitingNote(v.inputs.reason.value())}); }
        catch (e) {v.error=String(e);v.inputs.reason.focus();}
      },"primary"));
  } else {
    for (const status of ["planned","working","waiting","needs_you","done","canceled"]) {
      if (status==="waiting" && !items.every(x=>sourceForRow(v,x)?.data.itemCapabilities?.includes("bots.item-waiting.v1"))) continue;
      pane.child(button("move-"+status,names[status],cx=>status==="waiting" ? chooseMove(v,items,status) : moveItems(v,cx,items,{status})));
    }
    if (items.some(x=>section(x)!=="closed")) pane.child(button("snooze-selection","スヌーズ",()=>chooseMove(v,items,"snooze")));
  }
  box.child(pane.child(button("cancel-item-menu","戻る",close)));
}
export function selectionBar(v,box) {
  if (v.bot.shareViewer) return;
  const selected=visibleItems(v).filter(x=>x.uid && v.itemSelection.has(rowKey(x)));
  if (selected.length) box.child(row(3).flex_wrap().p(6)
    .child(small(selected.length+" 件選択　"+[...new Set(selected.map(x=>names[x.state]))].join("・")))
    .child(button("move-selection","移動先  ▾",()=>chooseMove(v,selected,"move"),"raised"))
    .child(button("clear-selection","選択解除",()=>resetItems(v))));
  moveMenu(v,box);
}
export function cancelStale(v,items) {
  if (v.busy || v.offline || v.inputs.filter.value().trim() || v.bot.shareViewer) return;
  const key=panelKey(v), session=v.rpc.session;
  const days=[...new Set(items.map(x=>x.stale_days))].sort((a,b)=>a-b).join("・");
  const reason=days+"日間更新なし";
  v.confirm={message:"更新がない "+items.length+" 件を中止しますか？　"+reason,yes:"中止する", cancel:"残す",
    save(cx) {
      if (key!==panelKey(v) || session!==v.rpc.session || v.inputs.filter.value().trim()) return;
      const current=visibleItems(v).filter(x=>section(x)==="stale");
      if (items.length!==current.length || items.some(x=>!current.some(y=>rowKey(x)===rowKey(y) && y.revision===x.revision))) {
        v.error="仕事の一覧が変わりました。対象をもう一度確認してください。";return;
      }
      moveItems(v,cx,items,{status:"canceled",reason,staleOnly:true});
    }};
}
export function showFilters(v,pane) {
  const f=itemFilter(v);
  const box=card().gap(2);
  const choose=(text,id,on,action)=>box.child(button("filter-"+id,(on?"✓  ":"     ")+text,()=>{resetItems(v);v.showItemFilters=true;action();},on?"selected":"quiet"));
  const toggle=(set,key)=>set.has(key)?set.delete(key):set.add(key);
  if (v.room) {
    choose(v.room.name,"room",!f.all,()=>{f.all=false;});
    choose("すべての場所","all",!!f.all,()=>{f.all=true;});
    box.child(small("ボット"));
    const members=new Set(v.data.chats.filter(c=>c.room===v.room.id&&!c.closed).map(c=>c.bot));
    for (const b of v.data.bots.filter(b=>members.has(b.id))) choose(b.name,b.id,f.bots.has(b.id),()=>toggle(f.bots,b.id));
    for (const m of v.room.remoteMembers||[]) {
      const key=memberKey(m), p=sourceForMember(v,m);
      if (p) choose(p.host.name+" · "+m.name,key,f.bots.has(key),()=>{f.all=true;toggle(f.bots,key);});
      else box.child(small(m.name+"　接続先を確認してください"));
    }
  } else {
    box.child(small("チャット"));
    for (const c of v.data.chats.filter(c=>c.bot===v.bot.id && c.kind!=="worker"))
      choose(c.title,c.id,f.chats.has(c.id),()=>toggle(f.chats,c.id));
  }
  choose("対応が必要なもののみ","needs",!!f.needs,()=>{f.needs=!f.needs;});
  box.child(button("clear-item-filters","絞り込みを解除",()=>{v.itemFilters.delete(panelKey(v));resetItems(v);}));
  pane.child(box);
}
export function openItem(v,cx,x) {
  if (v.offline || v.itemSaving || !x || v.busy || !profileOrigin(v)) return;
  if (x.remoteScope) {
    const dest=sourceForRow(v,x), key=panelKey(v);
    const current=dest?.data.items.find(r=>r.uid===x.uid && r.id===x.id && r.bot===x.bot);
    if (!current || dest.busy || dest.confirm || !profileOrigin(dest) || v.roomSaving || v.bindingGroup) {
      v.error="元のホストの仕事を確認できません。";
      return;
    }
    const chat=dest.data.chats.find(c=>c.id===current.chat && c.bot===current.bot && !c.closed);
    if (!chat) {v.error="担当の会話を確認できません。";return;}
    v.fleet.activate(dest,cx);
    if (v.fleet.active!==dest) return;
    dest.select(cx,chat.id,current.id);
    dest.itemReturn={source:v,key,row:x,uid:x.uid,origin:panelKey(dest)};
    dest.itemListFocus.focus();
    return;
  }
  const walk=itemWalk(visibleItems(v).filter(r=>!r.remoteScope),x);
  v.itemMenu=null;
  if (section(x)==="needs_you" && !v.bot.shareViewer && !v.room && !v.tabs && !v.narrow &&
      v.groupTranscriptVisible() && x.chat!==v.cid && v.data.chats.some(c=>c.id===x.chat&&!c.closed&&c.bot===x.bot&&!c.room)) {
    v.select(cx,x.chat,x.id);
    v.itemWalk=walk;
    v.itemWalkUids=new Map(v.data.items.map(x=>[x.id,x.uid]));
  } else v.detail(cx,x.id,walk);
  v.itemListFocus.focus();
}
export function itemListKey(v,e,cx) {
  if (v.confirm || v.item || v.offline || e.is_composing || e.composing) return;
  const key=e.keystroke;
  if (key==="escape") {
    if (v.itemMenu?.mode==="snooze") backFromSnooze(v,v.picker==="customTime");
    else if (v.itemMenu) {v.itemMenu=null; v.picker="";v.itemListFocus.focus();}
    else if (v.itemSelection.size) resetItems(v);
    else if (v.showItemFilters) v.showItemFilters=false;
    else if (v.searchItems) { v.searchItems=false; v.inputs.filter.set_value(""); v.itemSearchFocus.focus(); }
    else return;
  } else if (key==="down" || (v.itemListFocus.is_focused() && ["up","enter","space"].includes(key))) {
    if (!v.itemSearchEditing && !v.itemListFocus.is_focused()) return;
    const rows=itemRows(v,visibleItems(v));
    const at=v.itemSearchEditing?-1:rows.findIndex(x=>rowKey(x)===v.itemCursor);
    if (!rows.length) return;
    if (key==="enter") openItem(v,cx,rows[Math.max(0,at)]);
    else if (key==="space" && at>=0) toggleItem(v,rowKey(rows[at]),e.modifiers.shift);
    else {
      v.itemReveal=v.itemCursor=rowKey(rows[Math.min(rows.length-1,Math.max(0,at+(key==="up"?-1:1)))]);
      v.itemListFocus.focus();
    }
  } else return;
  cx.stop_propagation();
  cx.notify();
}
export function itemLine(v,x,entry,question) {
  const writable=x.uid && x.bot && !v.bot.shareViewer && !v.offline && !v.itemSaving;
  const id=rowKey(x)||x.id;
  const active=writable && (v.itemHover===id || v.itemCursor===id || v.itemSelection.has(id));
  const line=row(2).id("item-row-"+id).w_full().on_hover((on,c)=>{
    if (on) v.itemHover=id;
    else if (v.itemHover===id) v.itemHover=null;
    c.notify();
  });
  if (writable && (active || v.itemSelection.size)) line.child(button("select-"+id,v.itemSelection.has(id)?"☑":"☐",
    (_,event)=>{toggleItem(v,id,event.modifiers.shift);v.itemListFocus.focus();},"quiet",true).px(2).tooltip("選択"));
  line.child(button("task-"+id,entry,cx=>openItem(v,cx,x),id && v.itemCursor===id?"selected":"quiet")
    .flex_1().min_w(0).px(3).tooltip(x.goal || x.title));
  if (active && section(x)!=="closed") {
    if (showDone({state:x.state,decision:question}))
      line.child(button("done-"+id,"✓",cx=>moveItems(v,cx,[x],{status:"done"})).px(4).tooltip("完了"));
    line.child(button("later-"+id,"◷",()=>chooseMove(v,[x],"snooze")).px(4).tooltip("スヌーズ"))
      .child(button("cancel-"+id,"×",cx=>moveItems(v,cx,[x],{status:"canceled"})).px(4).tooltip("中止"));
  }
  return line;
}
export function back(v,x,cx) {
  openComment(v,null);
  v.picker="";
  v.itemMenu=null;
  const goal=v.itemReturn;
  v.itemReturn=null;
  backToItem(v,x);
  if (cx) v.reload(cx);
  if (goal && goal.uid===x.uid && goal.origin===panelKey(v) && v.fleet.panels.includes(goal.source) &&
      goal.key===panelKey(goal.source) && !goal.source.offline && !goal.source.closed &&
      sourceForRow(goal.source,goal.row)===v && cx) {
    v.fleet.activate(goal.source,cx);
    if (v.fleet.active===goal.source) {
      backToItem(goal.source,{...goal.row,...x});
      goal.source.itemListFocus.focus();
      return;
    }
  }
  v.itemListFocus.focus();
}
