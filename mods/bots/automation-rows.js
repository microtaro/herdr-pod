import { lookRow } from "./look.js";
import { div } from "gpui-kit";
import { openRun, loadHistory } from "./automation-history.js";
import { notify } from "herdr";
import { row, col, card, button, clip, small, fill, title, theme } from "./ui.js";
import { upcoming, scheduleText } from "./automation-draft.js";
import { runInstruction, waitStatus, pendingJob, scheduleOrigin, stillHere, hiddenJob, deleteJob, switchJob, runJob, openJob, refreshCard, appendScheduleDraft } from "./automation-actions.js";
import { dateTime } from "./model.js";
import { itemQuery } from "./item-list.js";

export const announceJob = (title) => notify({ title, body: "オートメーション" });

export function jobRows(v, pane, connector=false) {
  if (v.room || !v.bot || v.data.features?.automations === false) return;
  const b = v.bot, origin = scheduleOrigin(v);
  const folded = v.foldJobs === b.id;
  const previous=v.jobOrder;
  const prior=previous?.bot===b.id && stillHere(v,previous.origin) ? previous.order : null;
  const held=prior && previous.issues?.find(r=>v.deletingJob===JSON.stringify([origin?.key,r.id]));
  const {rows,waits,count,paused,order} = upcoming(v.data,b.id,Date.now(),(job)=>hiddenJob(v,job),prior,connector,held);
  const visible=[],issues=[];
  v.jobOrder={origin,bot:b.id,order,visible,issues};
  const visit=[v.mode,v.cid,v.navigationStamp];
  const restore=(id,index)=>()=>{
    if (!v.active || v.closed || v.confirm || v.bot?.id!==b.id || v.jobOrder?.bot!==b.id ||
        JSON.stringify(visit)!==JSON.stringify([v.mode,v.cid,v.navigationStamp]) || itemQuery(v) || v.itemSearchEditing ||
        v.popup || v.openModels || v.composeFocus?.is_focused()) return;
    if (!stillHere(v,origin)) {
      if (v.offline && origin && v.rpc===origin.rpc && v.host.key===JSON.parse(origin.key)[0])
        v.jobRowFocus[6].focus();
      return;
    }
    const ids=v.jobOrder.visible;
    const i=ids.includes(id)?ids.indexOf(id):Math.min(index,ids.length-1);
    v.jobMenu=null;
    v.jobRowFocus[i<0?(v.foldJobs===b.id?6:5):i===5?7:i].focus();
  };
  pane.child(row().mt(12)
    .child(button("automation-list", small((folded?"›　":"▾　")+"オートメーション").font_semibold(),
      () => { v.foldJobs = folded ? null : b.id; }).track_focus(v.jobRowFocus[6]).px(3))
    .child(fill()).child(button("new-job","＋",(cx)=>{
      if (stillHere(v,origin) && v.bot?.id===b.id) appendScheduleDraft(v,cx,b.id,"Set up an automation that ");
    }).track_focus(v.jobRowFocus[5]).tooltip("オートメーションを作成")));
  if (!folded) pane
    .child(button("tidy", "☾　メモリーを整理", (cx) => v.loadEditor(cx, "tidy")).h(28));
  lookRow(v,pane,folded);
  for (const { job:j, next, failed, auth, running, lastAt, linked, issue:problem } of rows) {
    const deleting=v.deletingJob===JSON.stringify([origin?.key,j.id]);
    const issue=problem || deleting && held?.id===j.id;
    if (folded && !issue) continue;
    const index=visible.push(j.id)-1;
    if (issue) issues.push({id:j.id,version:j.version,index});
    const mark = !j.enabled && !running && !failed ? "" : failed ? "失敗" : running ? "実行中" : j.wontFire ? "イベント未接続" : auth ? "要認証" : lastAt ? "前回 "+dateTime(lastAt) : "";
    const caption = deleting ? "" : [scheduleText(j),!j.enabled && !running && !failed ? "停止中" : next ? "次回 "+ dateTime(next) : "",mark].filter(Boolean).join(" · ");
    const show = (execution,cx) => {
      if (!stillHere(v,origin) || v.bot?.id !== b.id) return;
      openJob(v,j);
      if (execution) openRun(v,cx,j.id,execution);
      else loadHistory(v,cx);
    };
    pane.child(row(2).child(button("job-"+j.id,col(2).min_w(0).flex_1()
      .child(clip("◷　"+j.title)).child(small(caption,failed||auth?theme().blocked:theme().dim).truncate()),
      (cx)=>show(linked,cx)).track_focus(v.jobRowFocus[index===5?7:index]).flex_1().min_w(0).opacity(j.enabled?1:0.56).tooltip(caption))
      .child(button("job-run-"+j.id,pendingJob(v,j)?"…":"▷",(cx)=>runJob(v,cx,j,origin,announceJob)).tooltip("今すぐ実行"))
      .child(button("job-more-"+j.id,"…",()=>{ v.jobMenu=v.jobMenu===j.id?null:j.id; })));
    if (v.jobMenu===j.id) pane.child(row(2).flex_wrap()
      .child(button("details-"+j.id,"詳細",(cx)=>show(null,cx)))
      .child(button("switch-job-"+j.id,j.enabled?"一時停止":"再開",(cx)=>switchJob(v,cx,j,origin)))
      .child(button("delete-job-"+j.id,"削除",(cx)=>deleteJob(v,cx,j,origin,restore(j.id,index)),"warn")));
  }
  if (folded) return;
  for (const j of waits) pane.child(row().child(clip("待機　"+j.title))
    .child(small(JSON.parse(j.definition || "{}").once?.by ? dateTime(j.deadline) : "期限なし"))
    .child(button("cancel-wait-"+j.id,"取消",(cx)=>deleteJob(v,cx,j,origin))));
  if (count>5) pane.child(button("all-automations","すべて "+count+" 件"+(paused?" · 停止中 "+paused+" 件":"")+"　›",
    ()=>{if(stillHere(v,origin) && v.bot?.id===b.id)openJob(v,null,b.id);}));
  if (!count && !waits.length) pane.child(small("チャットで "+b.name+
    " に、スケジュールやイベント発生時に何かを実行するよう頼んでください。").px(10));
}

export function savedJobCard(v,m) {
  const id=m.card.automationSaved.id;
  const state=v.scheduleCard;
  const active=state?.message===m.id && state.chat===v.cid && stillHere(v,state.origin);
  const trigger=button("saved-job-"+m.id,(active?"▾　":"›　")+m.body,(cx)=>{
    v.scheduleTrigger = m.id;
    if (active) v.scheduleCard=null;
    else refreshCard(v,cx,m);
  });
  const box=card().child(trigger);
  if (v.scheduleTrigger === m.id) trigger.track_focus(v.scheduleFocus);
  if (!active) return box;
  const wait=m.card.automationSaved.wait;
  if (wait) {
    const {text,job}=waitStatus(v,wait,id,Date.now(),state.origin);
    box.child(small(text+(wait.by?"　"+dateTime(wait.by):"")));
    if (job && !hiddenJob(v,job) && !v.busy)
      box.child(button("card-wait-"+m.id,"待機を取り消す",(cx)=>deleteJob(v,cx,job,state.origin)));
    if (state.deleted) return box;
  }
  if (state.deleted) return box.child(small("この予定は削除されました。"));
  const result=state.data;
  if (!result && !state.error) return box.child(small("読み込み中…"));
  const job=result?.job, a=result?.automation;
  if (job && a) {
    const target=a.bot, to=target?.resultsTo;
    const where=target?.runsIn==="new"?"毎回新規の会話":target?.chat?.title || "チャット";
    const destination=({chat:"チャット",owner:"所有者",none:"送信なし",thread:"イベントのスレッド"})[to] || to?.channel || to?.linearIssue;
    box.child(title(a.name)).child(small([target?where:a.projectId,destination,a.agentId].filter(Boolean).join(" · ")))
      .child(small(a.prompt));
    for (const run of result.runs.slice(0,3))
      box.child(small(dateTime(run.createdAt)+"　"+run.status));
    if (!job.deadline) box.child(row(3).flex_wrap()
      .child(button("card-run-"+m.id,pendingJob(v,job)?"実行を依頼中…":"今すぐ実行",(cx)=>runJob(v,cx,job,state.origin,announceJob)))
      .child(button("card-toggle-"+m.id,job.enabled?"一時停止":"再開",(cx)=>switchJob(v,cx,job,state.origin)))
      .child(button("card-chat-"+m.id,"チャットで編集",()=>{
        if (!stillHere(v,state.origin) || v.cid!==m.chat || v.room || v.chat?.closed) return;
        const i=v.inputs.message;
        i.set_value((i.value()?i.value()+"\n":"")+"Change the automation “"+a.name+"”: ");
        v.saveDraft();
        v.scheduleCard=null;
        i.focus();
      })));
  } else box.child(small("予定を読み込めませんでした。"));
  return box.child(row().child(button("card-view-"+m.id,"オートメーションを開く",(cx)=>{
    if (stillHere(v,state.origin)) {openJob(v,job||{id});loadHistory(v,cx);}
  })).child(button("card-reload-"+m.id,"更新",(cx)=>refreshCard(v,cx,m))));
}

export function runCard(v,m) {
  const r=m.runCard, origin=scheduleOrigin(v);
  const key=JSON.stringify([origin?.key,m.chat,m.id]);
  const query=v.reader?.open ? v.reader.query || "" : "";
  const opened=v.openRunCard===key || !!query && m.body.toLowerCase().includes(query.toLowerCase());
  const full=v.fullRunInstruction===key;
  const instruction=runInstruction(m.body,r,full,query);
  if (!instruction) return div().child(m.body).selectable(true);
  const box=card().gap(5).child(button("run-card-"+m.id,(opened?"▾　":"›　")+(r.title || "オートメーション"),
    ()=>{v.openRunCard=opened?null:key;}));
  box.child(small([({event:"イベント",manual:"手動",scheduled:"予定"})[r.trigger],r.replayed?"再生":"",
    r.wait?"待機終了"+(r.wait.at?"　"+dateTime(r.wait.at):""):"",r.event?.textTruncated?"イベント本文を短縮":""].filter(Boolean).join(" · ")));
  if (!opened) return box;
  box.child(div().child(instruction.shown).selectable(true));
  if (instruction.more) box.child(button("show-instruction-"+m.id,full?"短く表示":"全文を表示",()=>{
    v.fullRunInstruction=full?null:key;
  }));
  if (instruction.extra) box.child(div().child(instruction.extra).selectable(true));
  const actions=row(3).flex_wrap()
    .child(button("copy-instruction-"+m.id,"指示をコピー",cx=>cx.write_to_clipboard(instruction.text)));
  if (r.event?.text) actions.child(button("copy-event-"+m.id,"イベントをコピー",cx=>cx.write_to_clipboard(r.event.text)));
  if (origin) actions.child(button("open-run-"+m.id,"実行を開く",cx=>{
    if (stillHere(v,origin) && v.cid===m.chat) openRun(v,cx,r.job,r.execution);
  }));
  return box.child(actions);
}
