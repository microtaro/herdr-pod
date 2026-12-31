import { window } from "herdr";
import { InputState } from "gpui-base";
import { div } from "gpui-kit";
import { row,col,card,small,button,field,theme,clip } from "./ui.js";
import { composing } from "./compose-edit.js";
import { selection, bytes } from "./compose-model.js";
import { syncPostFocus } from "./model.js";
import { ReadRequest } from "./rpc.js";
import { showLatest, followed, historyLoad, refreshReading, refreshPreview, railIndices, filterOutline, displayIndex, positionOf, stepMatch, matchRange } from "./transcript-index.js";

export function initReader(v,cx) {
  const find=v.chatFind=InputState.new({placeholder:"チャット内を検索"});
  const filter=v.railQuery=InputState.new({placeholder:"自分の発言を検索"});
  v.railFocus=cx.focus_handle();
  find.on("change",(_,c)=>{ if (v.reader?.open) query(v,c); });
  find.on("focus",()=>{ if (v.reader) v.reader.focused=true; });
  find.on("blur",()=>{ if (v.reader) v.reader.focused=false; });
  find.on("submit",(e,c)=>{ if (v.reader?.open && !composing(e)) move(v,c,e.shift?-1:1); });
  filter.on("blur",(_,c)=>{
    const r=v.reader;
    if (!r?.filtering) return;
    c.spawn(async(task)=>{
      await task.sleep(0);
      if (!current(v,r) || !r.filtering) return;
      r.preview=null; r.filtering=false;
      task.notify();
    });
  });
  filter.on("change",(_,c)=>{
    const r=v.reader;
    if (!r?.filtering) return;
    r.preview=filterOutline(r.outline,filter.value())[0]?.id ?? 0;
    c.notify();
  });
  filter.on("submit",(e,c)=>{ if (v.reader?.filtering && !composing(e)) choose(v,c); });
}

// Replace the ticket so neither an old timer nor a delayed reply can
// start a second search after this conversation becomes visible again.
function stopSearch(r,resume=false) {
  r.ticket=resume && r.open && r.pending ? {paused:true,again:r.ticket?.again} : null;
  r.pending=false;
  r.search?.cancel();
  r.search=null;
}
export function closeReader(v) {
  if (v.reader) stopSearch(v.reader);
  v.reader?.listing?.cancel();
  v.reader?.earlier?.cancel();
  v.reader=null;
}
// A side panel can hide the rail while the same conversation still receives edits.
const bound=(v,r)=>v.reader===r && !v.closed && !v.room && r.chat===v.cid &&
  v.data.root===r.root && v.data.environmentId===r.environment && v.host.key===r.host;
const current=(v,r)=>bound(v,r) && v.active && v.mode==="home";

export function receiveRows(v,data,updated) {
  const r=v.reader;
  if (!r || !updated || !bound(v,r) || data.environmentId!==r.environment || data.root!==r.root) return;
  const chat=data.chats.find((c)=>c.id===v.cid);
  if (!chat || chat.room || !Array.isArray(data.messages)) return;
  const start=firstId(data.messages);
  const same=r.page===v.page && r.launch===chat.launch && chat.latest>=r.latest && chat.session===r.session;
  const old=v.data.messages || [];
  const changedBeforePage=data.revision!==v.data.revision && (!!v.page || data.messages.length>=40);
  if (same && start && data.messages.length>=40 && old.some((m)=>m.id===start) && old.length>40)
    data.messages=[...old.filter((m)=>m.id<start),...data.messages];
  else if (!same || start!==firstId(old) || data.messages.length<40 && r.more) {
    r.more=data.messages.length>=40;
    r.auto=0; r.full=false; r.error=null;
    r.earlier?.cancel(); r.earlier=null;
  }
  refreshReading(r,old,data.messages,!same || r.latest!==chat.latest || changedBeforePage,v.railQuery.value());
  if (chat.unread && !v.page && !r.newRow && !v.opening)
    r.newRow=data.messages.find((m)=>m.id>chat.seen && ["agent","peer","report","answer","failure"].includes(m.role))?.id;
  Object.assign(r,{ page:v.page, launch:chat.launch, session:chat.session, latest:chat.latest });
}

export function watchReader(v,cx,reveal,lastIndex) {
  if (!v.chat || v.room || v.closed || v.rail || !v.active) { closeReader(v); return; }
  if (v.reader && !bound(v,v.reader)) closeReader(v);
  if (v.mode!=="home" || !v.groupTranscriptVisible()) {
    if (v.reader?.pending) stopSearch(v.reader,true);
    return;
  }
  const rows=v.data.messages||[];
  let r=v.reader;
  if (!r || !current(v,r)) {
    closeReader(v);
    const chat=v.chat;
    r=v.reader={chat:v.cid,root:v.data.root,environment:v.data.environmentId,host:v.host.key,
      launch:chat.launch,session:chat.session,latest:chat.latest,page:v.page,follow:!v.page,
      outline:displayIndex(rows,""),more:rows.length>=40,auto:0,reveal,lastIndex,
      newRow:chat.unread ? rows.find((m)=>m.id>chat.seen && m.role!=="owner")?.id : undefined};
  }
  const focus=v.railFocus.is_focused();
  if (focus && !r.railFocused && !r.filtering) r.preview=r.outline.at(-1)?.id;
  if (!focus && r.railFocused && !r.filtering) r.preview=null;
  r.railFocused=focus;
  const key=JSON.stringify([v.chat.latest,v.chat.launch,v.chat.session,!!v.offline]);
  const changed=r.listKey!==key;
  if (changed) {
    r.listKey=key;
    r.outline=displayIndex(rows,"");
    if (!v.offline && (v.page || rows.length>=40)) scan(v,cx,r,"");
  }
  if (r.open && (changed || r.ticket?.paused)) query(v,cx,true);
  if (!r.measuring) measureLater(v,cx,false);
}

function scan(v,cx,r,q) {
  const origin=selection(v);
  const kind=q?"search":"listing";
  r[kind]?.cancel();
  if (!origin) { if (q) r.incomplete=true; return; }
  const token=r[kind]=new ReadRequest();
  const live=()=>!token.cancelled && current(v,r) && r[kind]===token;
  cx.spawn(async(c)=>{
    const rows=[];
    let before, outlineSize=0;
    try {
      await c.sleep(0);
      if (!live()) return;
      do {
        const page=await v.rpc.call("chat.index",{...origin,query:q,before},undefined,token);
        if (!live()) return;
        if (!Array.isArray(page?.entries) || page.next && before && page.next>=before) throw Error("検索が進みません。");
        rows.push(...page.entries);
        if (!q) for (const entry of page.entries) outlineSize+=entry.text.length;
        before=page.next;
        if (q && !r.match?.count && rows.length) {
          r.entries=rows.slice().reverse();
          r.match=stepMatch(r.entries,0);
          jump(v,c,r.match.id);
          c.notify();
        }
      } while (before && rows.length < 20000 && outlineSize < 8*1024*1024);
      if (!live()) return;
      if (q) {
        const previous=r.match;
        r.entries=rows.reverse();
        r.match=stepMatch(r.entries,positionOf(r.entries,previous?.id)+(previous?.within||0));
        r.incomplete=!!before;
      } else {
        r.outline=rows.reverse();
        r.partialOutline=!!before;
        refreshPreview(r,v.railQuery.value());
      }
    } catch {
      if (live() && q) r.incomplete=true;
      else if (live()) r.partialOutline=true;
    } finally {
      if (r[kind]===token) {
        r[kind]=null;
        if (current(v,r)) {
          if (q) r.pending=false;
          c.notify();
        } else if (q) stopSearch(r,bound(v,r));
        else r.listKey=null;
      }
    }
  });
}
function query(v,cx,fromWatch=false) {
  const r=v.reader, raw=v.chatFind.value(), q=raw.trim()?raw:"";
  const again=fromWatch && r.query===q && (!r.ticket?.paused || r.ticket.again!==false);
  const ticket=r.ticket={again};
  r.search?.cancel();
  r.search=null;
  r.query=q;
  r.pending=!!q;
  r.incomplete=false;
  if (!again || !q) {
    r.entries=q ? displayIndex(v.data.messages||[],q) : [];
    r.match=stepMatch(r.entries,0);
  }
  if (!fromWatch) cx.notify();
  if (!q) return;
  if (bytes(q)>2048) { r.incomplete=true; r.pending=false; return; }
  cx.spawn(async(c)=>{
    await c.sleep(again?300:100);
    if (!r.open || r.ticket!==ticket) return;
    if (!current(v,r) || !v.groupTranscriptVisible()) {
      stopSearch(r,bound(v,r));
      return;
    }
    if (!again && r.match.id) jump(v,c,r.match.id);
    if (selection(v)) scan(v,c,r,q);
    else { r.pending=false; r.incomplete=true; }
    c.notify();
  });
}

function jump(v,c,id) {
  const r=v.reader;
  if (!id || !current(v,r)) return;
  r.follow=false;
  r.programmatic=true;
  if (!r.reveal(v,id)) {
    v.page=id+1;
    v.toEnd=false;
    v.revealQuestion={id, chat:v.cid,page:v.page};
    v.reload(c);
  }
}
function move(v,c,step) {
  const r=v.reader;
  if (!r?.match?.count) return;
  r.match=stepMatch(r.entries,r.match.index+step);
  jump(v,c,r.match.id);
  c.notify();
}

export function openFind(v,c) {
  const r=v.reader;
  if (!r || !current(v,r) || v.confirm) return;
  if (!r.open) r.returnTo=v.railFocus.is_focused() ? v.railFocus :
    [...v.postFocus.values()].find((handle)=>handle.is_focused());
  r.open=true;
  r.preview=null;
  r.filtering=false;
  v.messageMenu=null;
  v.showAppearance=false;
  query(v,c);
  c.spawn(async(cx)=>{
    await cx.sleep(0);
    if (current(v,r) && r.open) {
      v.chatFind.focus();
      v.chatFind.set_selected_range({start:0,end:v.chatFind.value().length});
    }
  });
}
function closeFind(v,c) {
  const r=v.reader;
  if (!r) return;
  r.open=false;
  stopSearch(r);
  if (r.focused) {
    if (r.returnTo && (r.returnTo===v.railFocus || [...v.postFocus.values()].includes(r.returnTo))) r.returnTo.focus();
    else if (v.canUseComposer()) (v.editQueue?.input || v.inputs.message).focus();
    else v.editorFocus.focus();
  }
  c.notify();
}
function filter(v,c) {
  const r=v.reader;
  if (!r) return;
  r.filtering=true;
  v.railQuery.set_value("");
  c.spawn(async(cx)=>{await cx.sleep(0); if (current(v,r) && r.filtering) v.railQuery.focus();});
  c.notify();
}
function choose(v,c) {
  const r=v.reader;
  if (!r?.preview) return;
  jump(v,c,r.preview);
  r.preview=null;
  r.filtering=false;
  v.editorFocus.focus();
  c.notify();
}
function stepPreview(v,c,step) {
  const r=v.reader;
  const entries=filterOutline(r.outline,r.filtering?v.railQuery.value():"");
  const index=entries.findIndex((e)=>e.id===r.preview);
  r.preview=entries[Math.max(0,Math.min(entries.length-1,index+step))]?.id??0;
  c.notify();
}
export function readerKey(v,e,c) {
  const r=v.reader;
  if (!r || !current(v,r) || composing(e) || e.defaultPrevented || v.confirm || v.popup || v.openModels ||
      v.composerPermissions || v.threadMenu || v.scheduleCard || v.dock || v.showAppearance || v.composerMore ||
      !v.groupTranscriptVisible() || v.compose?.composing) return false;
  const key=e.keystroke;
  if (key===(window()?.platform==="macos"?"cmd-f":"ctrl-f")) { if (!e.is_held) openFind(v,c); return true; }
  if (r.preview!=null || r.filtering) {
    if (key==="escape") {
      if (r.filtering && v.railQuery.value()) v.railQuery.set_value("");
      else { r.preview=null; r.filtering=false; v.editorFocus.focus(); }
      return true;
    }
    if (r.filtering || v.railFocus.is_focused()) {
      if (key==="up" || key==="down") { stepPreview(v,c,key==="up"?-1:1); return true; }
      if (key==="enter") { choose(v,c); return true; }
      if (key==="alt-down") { filter(v,c); return true; }
    }
  }
  if (key==="escape" && r.open) { closeFind(v,c); return true; }
  return false;
}

export function markHit(v,m,node,text) {
  const r=v.reader;
  if (!r?.open || r.match?.id!==m.id || !r.query) return node;
  const range=matchRange(text,r.query,r.match.within);
  return range ? node.highlight_range(range.start,range.end,theme().selected) : node;
}
function latest(v,c) {
  const r=v.reader;
  r.follow=true;
  r.programmatic=true;
  v.revealQuestion=null;
  r.away=false;
  if (v.page) {
    v.page=0; v.toEnd=true;
    v.reload(c);
  } else v.scroll.scroll_to_item(r.lastIndex(v));
}
export function readerOverlay(v,entries) {
  const r=v.reader;
  if (!r || !current(v,r)) return entries;
  const pane=col(0).flex_1().relative().child(entries);
  if (r.open) {
    const n=r.match?.count || 0;
    const bar=row(3).absolute().right(14).top(4).w(Math.min(415,Math.max(210,v.chatWidth-20))).bg(theme().surface)
      .shadow_md().p(4).rounded(8).child(field(v.chatFind).min_w(0).flex_1())
      .child(small(r.incomplete?"一部のみ":r.pending&&!n?"検索中…":(n?r.match.index+1:0)+" / "+n));
    for(const [id,label,step] of [["prev","↑",-1],["next","↓",1]])
      bar.child(button("find-"+id,label,(c)=>move(v,c,step)).opacity(n?1:0.4).accessibility_label(step>0?"次の一致":"前の一致"));
    pane.child(bar.child(button("close-find","×",(c)=>closeFind(v,c)).accessibility_label("検索を閉じる")));
  }
  if (v.chatWidth>=512 && r.outline.length) {
    const height=r.geometry?.viewport||v.height/2;
    const indices=railIndices(r.outline.length,height);
    const rail=col(1).id("owner-rail").absolute().right(6).top(Math.max(10,(height-indices.length*11)/2))
      .track_focus(v.railFocus).tab_index(0).accessibility_label("自分の発言")
      .on_scroll_wheel((e,c)=>{ if (r.preview!=null) { stepPreview(v,c,e.delta.y<0?1:-1); c.stop_propagation(); } })
      .on_key_down((e,c)=>{
        if (r.preview==null) r.preview=r.outline.at(-1)?.id;
        if (readerKey(v,e,c)) { c.stop_propagation(); c.notify(); }
      });
    for (const index of indices) {
      const item=r.outline[index];
      rail.child(button("rail-"+index,div().w(11).h(2).bg(r.preview===item.id?theme().accent:theme().muted),
        (c)=>{r.preview=item.id;choose(v,c);}).px(4).py(4)
        .on_hover((hover,c)=>{if (hover && !r.filtering) { r.preview=item.id; c.notify(); }}));
    }
    pane.child(rail);
    if (r.preview!=null || r.filtering) {
      const shown=r.outline.find((row)=>row.id===r.preview);
      const box=card().id("owner-preview").absolute().right(30).top(Math.max(50,height/2-68)).w(310).shadow_lg()
        .on_mouse_down_out((_,c)=>{r.preview=null;r.filtering=false;c.notify();});
      if (r.partialOutline) box.child(small("一部の発言のみ表示しています"));
      if (r.filtering) box.child(div().key_context("PodOutline")
        .on_action("pod_outline_prev",(_,c)=>{ stepPreview(v,c,-1); c.stop_propagation(); })
        .on_action("pod_outline_next",(_,c)=>{ stepPreview(v,c,1); c.stop_propagation(); })
        .child(field(v.railQuery)));
      else box.child(button("outline-filter","自分の発言を検索",(c)=>filter(v,c)));
      if (shown) box.child(button("outline-jump",clip(shown.text.replace(/\s+/g," ")),(c)=>choose(v,c)).tooltip(shown.text.slice(0,280)));
      else box.child(small("一致する発言はありません。"));
      pane.child(box);
    }
  }
  if (showLatest(v.page,r.follow,r.geometry?.remaining))
    pane.child(button("jump-latest","↓",(c)=>latest(v,c),"raised").absolute().bottom(8)
      .left(Math.max(0,v.chatWidth/2-16)).size(32).p(0).rounded(16).justify_center().shadow_md()
      .tooltip("最新の会話へ").accessibility_label("最新の会話へ"));
  return pane;
}

function firstId(rows) {
  return (rows || []).reduce((id,m)=>id==null || m.id<id ? m.id : id,undefined);
}
function earlier(v,cx,manual=false) {
  const r=v.reader, origin=selection(v), before=firstId(v.data.messages);
  if (!r || !origin || !before || !r.more || r.earlier || !current(v,r)) return;
  if (manual) { r.auto=0; r.full=false; r.error=null; }
  const token=r.earlier=new ReadRequest(), page=v.page;
  const live=()=>current(v,r) && r.earlier===token && !token.cancelled && page===v.page && firstId(v.data.messages)===before;
  r.label=manual;
  cx.spawn(async(c)=>{await c.sleep(200); if (live()) { r.label=true; c.notify(); }});
  cx.spawn(async(c)=>{
    try {
      const result=await v.rpc.call("chat.earlier",{...origin,before,limit:40},undefined,token);
      if (!live()) return;
      if (!Array.isArray(result?.messages) || result.messages.some((m)=>m.chat!==origin.chat || m.id>=before))
        throw Error("以前のメッセージを確認できません。");
      const added=result.messages;
      r.more=added.length>=40;
      if (!added.length) return;
      const anchor=v.data.messages[0];
      v.data.messages=added.concat(v.data.messages);
      syncPostFocus(v,c);
      if (!manual && r.geometry && r.geometry.height<=r.geometry.viewport+4) r.auto++;
      r.beforeHeight=r.geometry?.height;
      r.programmatic=true;
      if (r.follow) v.scroll.scroll_to_item(r.lastIndex(v));
      else r.reveal(v,anchor.id);
    } catch (err) {
      if (live()) r.error=String(err);
    } finally {
      if (r.earlier===token) { r.earlier=null; if (!v.closed) c.notify(); }
    }
  });
}
function measureLater(v,cx,user) {
  const r=v.reader;
  if (!r || r.measuring || !current(v,r)) return;
  r.measuring=true;
  cx.spawn(async(c)=>{
    await c.sleep(25);
    r.measuring=false;
    if (!current(v,r) || !v.groupTranscriptVisible()) return;
    const viewport=v.scroll.viewport_size().height, height=v.scroll.content_size().height, y=v.scroll.offset().y;
    if (!viewport) return;
    const geometry={ viewport,height,y,remaining:Math.max(0,height-viewport-y) };
    r.follow=followed(r.geometry,geometry,r.follow,!user&&r.programmatic);
    const away=showLatest(v.page,r.follow,geometry.remaining);
    const changed=!!r.away!==away || viewport!==r.geometry?.viewport;
    r.geometry=geometry;
    r.away=away;
    r.programmatic=false;
    if (changed) c.notify();
    if (!r.more || r.earlier || r.error || r.full || v.offline || v.loadingKey || !v.ready) return;
    const mode=historyLoad(geometry,r.beforeHeight,r.auto);
    r.beforeHeight=null;
    if (mode==="manual") { r.full=true; c.notify(); }
    else if (mode==="fill" || mode==="near") earlier(v,c);
  });
}
export function earlierRow(v,body) {
  const r=v.reader;
  if (!r || !current(v,r)) return;
  body.on_scroll_wheel((_,c)=>measureLater(v,c,true))
    .on_mouse_up("left",(_,c)=>measureLater(v,c,true));
  if (!r.more || !v.ready || v.offline) return;
  if (r.earlier) body.child(small(r.label?"以前のメッセージを読み込み中…":"").p(5));
  else body.child(button("load-earlier",r.error?"読込失敗　再試行":"以前のメッセージを読み込む",
    (c)=>earlier(v,c,true)).tooltip(r.error || "以前のメッセージ"));
}
