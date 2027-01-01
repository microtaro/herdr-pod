import { focused, window, props } from "herdr";
import { button, clip, col, fill, row, small, theme } from "./ui.js";
import { dateTime } from "./model.js";
import { itemQuery } from "./item-list.js";
import { changeLook, looked, lookPanel, markLookSeen } from "./look-actions.js";
import { stillHere } from "./automation-actions.js";

export function lookRow(v,pane,folded) {
  const p=lookPanel(v);
  if (!p) return;
  const {local,state,settings,disabled,running}=p;
  const trouble=settings.on && !running && state.error;
  if (folded && !trouble) return;
  const caption=!settings.on ? "一時停止中" : running ? "見回り中…" :
    state.dueNow ? "実行時刻になりました" : trouble ||
    (state.nextAt ? "次回 "+dateTime(state.nextAt) : "最初のチャットの後");
  const more=()=>{local.menu=!local.menu;};
  const open=c=>{
    if (stillHere(v,p.origin) && v.bot?.id===p.bot) v.loadEditor(c,"look");
  };
  const controls=row(2).child(button("look",col(2).min_w(0).flex_1()
    .child(clip("◎　見回り")).child(small(caption,trouble?theme().blocked:theme().dim).truncate()),
    open).min_w(0).flex_1().tooltip(looked(state)));
  if (!disabled) {
    if (p.canRun) controls.child(button("look-now","↻",c=>changeLook(v,c,p,"now")).tooltip("今すぐ見回り"));
    else if (!settings.on) controls.child(button("look-resume","再開",c=>changeLook(v,c,p,"toggle")));
    controls.child(button("look-menu","…",more));
  }
  pane.child(controls);
  if (!disabled && local.menu) {
    const menu=row(2).flex_wrap();
    if (p.canRun) menu.child(button("look-run","今すぐ見回り",c=>changeLook(v,c,p,"now")));
    pane.child(menu.child(button("look-toggle",settings.on?"一時停止":"再開",c=>changeLook(v,c,p,"toggle")))
      .child(button("look-options","見回りの設定",open)));
  }
}

export function lookSuggestions(v,pane,cx,bot=v.bot) {
  const p=lookPanel(v,bot);
  if (!p || !p.settings.on || (!p.rows.length && !p.running)) return;
  const {local,state,rows}=p;
  const prefix="look-"+bot.id+"-";
  const visible=()=>window()?.active && props()?.pane && focused()?.pane===props().pane &&
    (p.mode==="auto" ? v.autoPage==="proposals" && !v.foldProposals :
      v.mode==="home" && !v.rail && !v.tabs && !v.fleet.settings && !v.item && !itemQuery(v) && !v.room && (v.sideTab || "home")==="home");
  markLookSeen(v,cx,p,visible);
  const count=rows.filter(p.fresh).length;
  const label=(local.fold?"›　":"▾　")+"提案"+(local.fold?"　"+rows.length+" 件"+(count?" · 新着 "+count+" 件":""):"");
  const head=row().mt(10).child(button(prefix+"list",small(label).font_semibold(),()=>{
    local.fold=!local.fold;
    if (local.fold) {local.reading=null;local.retryAt=0;}
  })).child(fill());
  if (p.running && state.runSessionId) head.child(button(prefix+"steps",local.steps && !local.fold?"手順を隠す":"手順を表示",()=>{
    local.steps=local.fold || !local.steps;
    local.fold=false;
  }));
  else if (p.canRun) head.child(button(prefix+"now","↻",c=>changeLook(v,c,p,"now")).tooltip("今すぐ見回り"));
  pane.child(head);
  if (local.fold) return;
  if (p.running && local.steps && state.runSessionId) {
    for (const [i,step] of (state.steps || []).entries()) pane.child(small((i+1)+"　"+step));
    pane.child(small(state.step || "見回り中…"));
  } else if (p.running) pane.child(small("見回り中…"));
  for (const item of rows) {
    const key=prefix+item.id, link=/^https?:\/\/[^\s\\]+$/i.test(item.link || "");
    const text=(p.fresh(item)?"●　":"")+item.title;
    const line=row(3).child(link ? button(key,clip(text),c=>c.open_url(item.link)).min_w(0).flex_1().tooltip(item.link)
      : clip(text).flex_1());
    if (p.disabled || local.pending) line.child(small("開始　見送る").opacity(0.6));
    else line.child(button(key+"-start","開始",c=>changeLook(v,c,p,"start",item),"raised"))
      .child(button(key+"-dismiss","×",c=>changeLook(v,c,p,"dismiss",item)).tooltip("見送る"));
    pane.child(line).child(small(item.why).px(8));
    if (v.mode==="auto") pane.child(small(item.body).px(8));
  }
}
