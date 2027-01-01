import { row, field, card, fill, small, title, clip, button, theme } from "./ui.js";
import { profileOrigin } from "./profile.js";

const reasons = {
  "not-dedicated":"専用と確認できません", "bot-workspace-shared":"他の作業と共用", "open-pr":"レビュー中",
  pinned:"保持指定", "bot-work-active":"進行中", "exit-unverified":"終了を確認できません",
  unanswered:"回答待ち", unsaved:"未保存", "activity-unverified":"活動時刻が不明", "recent-activity":"最近の活動",
  "git-status-error":"Git の状態が不明", "dirty-files":"未コミットの変更", "unknown-base":"既定ブランチが不明",
  unsettled:"未統合の作業", "ignored-files":"Git 管理外のファイルあり"
};
const operations = {list:"worktree.ps",cleanup:"workspace.cleanup.preview",report:"workspace.cleanup.report"};
function matches(p,state) {
  const bound=profileOrigin(p);
  return p.placeView===state && !p.closed && !p.offline && p.fleet.panels.includes(p) &&
    p.rpc===state.rpc && bound && bound.expectedEnvironment===state.origin.expectedEnvironment &&
    bound.expectedRoot===state.origin.expectedRoot;
}

export function loadPlaces(p,cx,view=p.placeView?.view||"list",notice="",background=false) {
  if (background && p.placeView && matches(p,p.placeView)) return;
  const origin=profileOrigin(p);
  if (p.fleet.section!=="places" || p.offline || !p.ready || !origin || p.placeView?.writing) return;
  const state=p.placeView={rpc:p.rpc,origin,view,notice};
  cx.spawn(async c=>{
    try {
      const reply=await state.rpc.call(operations[view],origin);
      if(!matches(p,state))return;
      state.rows=reply.worktrees||reply.reports||[];
    } catch(e){state.error=String(e);}
    c.notify();
  });
}

function perform(p,state,cx,op,args) {
  if(!matches(p,state) || state.writing)return;
  state.writing=true;
  state.confirm=null;
  cx.spawn(async c=>{
    try {
      const r=await state.rpc.call(op,{...state.origin,...args});
      if(!matches(p,state))return;
      if(op==="worktree.rm") {
        if(!r.removed || !r.branchPreserved)throw Error("削除結果を確認できません。削除記録を確認してください。");
        state.writing=false;
        state.rows=[];
        loadPlaces(p,c,state.view,"作業場所を削除しました。ブランチ "+r.branch+" は残っています。");
      }else{
        state.notice=({requested:"会話の表示を依頼しました。",none:"表示先の Bots ウィンドウがありません。"})[r.hostWindow]||"画面への依頼を確認できません。";
      }
    } catch(e){
      state.error=String(e);
      // A lost reply is not proof that the checkout is still present.
      if(op==="worktree.rm")state.rows=null;
    } finally {state.writing=false;c.notify();}
  });
}

function cleanup(p,s,w,id,box) {
  const git=w.git||{};
  box.child(small("委任 "+w.dispatchId+"　·　"+(w.eligible?"整理候補":(w.blockers||[]).map(k=>reasons[k]||k).join("、"))));
  if(git.dirtyFiles?.length)box.child(small(git.dirtyFiles.slice(0,10).join("、")));
  if(git.unpushed)box.child(small("未 push のコミットがあります。ブランチは残ります。",theme().blocked));
  if(!w.eligible || !w.confirm || !w.address || s.writing)return;
  if(s.confirm!==w)return box.child(button(id+"-review","削除対象を確認…",()=>{s.confirm=w;},"raised"));
  box.child(small("上記の作業場所を削除します。ブランチと会話の記録は残ります。",theme().blocked))
    .child(row().child(button(id+"-cancel","キャンセル",()=>{s.confirm=null;}))
      .child(button(id+"-remove","この作業場所を削除",c=>{
        if(s.confirm===w) perform(p,s,c,"worktree.rm",{worktree:w.address,confirm:w.confirm});
      },"warn")));
}
export function placeBrowser(f,list) {
  list.child(title("作業場所")).child(small("整理の対象は Worker の専用作業場所です。選択した1件を削除する直前に、変更と使用状況を再確認します。"));
  for(const [i,p] of f.panels.entries()){
    const s=p.placeView;
    const top=row().flex_wrap().child(clip(p.host.name));
    for(const [view,name] of [["list","一覧"],["cleanup","整理候補"],["report","削除記録"]])
      top.child(button("place-"+i+"-"+view,name,c=>loadPlaces(p,c,view),s?.view===view?"selected":"quiet"));
    list.child(top);
    if(!s || !matches(p,s)){list.child(small(p.offline?"未接続":"接続先を確認中…"));continue;}
    if(s.error)list.child(small(s.error,theme().blocked));
    if(s.notice)list.child(small(s.notice));
    if(!s.rows){if(!s.error)list.child(small("確認中…"));continue;}
    if(s.writing)list.child(small("処理中…"));
    if(!s.rows.length)list.child(small("該当する記録はありません。"));
    const query=p.inputs.placeFilter.value().trim().toLowerCase();
    if(s.rows.length>8)list.child(field(p.inputs.placeFilter));
    const rows=query && s.rows.length>8 ? s.rows.filter(t=>[t.displayName,t.path,t.branch].some(v=>v?.toLowerCase().includes(query))) : s.rows;
    for(const [j,w] of rows.slice(0,s.count||30).entries()){
      const id="place-"+i+"-"+j;
      const box=card().gap(5);
      box.child(row().child(clip(w.displayName||w.branch||w.path)).child(fill()).child(button(id+"-copy","パスをコピー",c=>c.write_to_clipboard(w.path))));
      box.child(small(w.path));
      if(s.view==="report")box.child(small(new Date(w.removedAt).toISOString().slice(0,16).replace("T"," ")+" UTC　·　ブランチを保持"));
      else if(s.view==="cleanup")cleanup(p,s,w,id,box);
      else {
        if(w.branch) box.child(small(w.branch));
        for(const [k,a] of (w.agents||[]).entries()) {
          const bot=p.data.bots?.find(b=>b.id===a.botId);
          const label=[bot?.name,a.agentType,a.chatId].filter(Boolean).join("　");
          const action=row().child(clip(label).tooltip(label));
          if(w.address && a.chatId)action.child(button(id+"-open-"+k,"会話を開く",c=>
            perform(p,s,c,"worktree.activate",{worktree:w.address,chat:a.chatId}),"raised"));
          box.child(action);
        }
      }
      list.child(box);
    }
    if(rows.length>(s.count||30))list.child(button("places-more-"+i,"さらに表示",()=>{s.count=(s.count||30)+30;}));
  }
}
