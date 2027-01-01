import { shared, setShared, window } from "herdr";
import { Textarea, TextareaState } from "gpui-base";
import { div } from "gpui-kit";
import { button, row, col, small, clip, avatar, theme } from "./ui.js";
import { nonce } from "./model.js";
import { closeEdit, lease, saveEdit, queueFor, checkSubmission } from "./queue-model.js";
import { changeGoal, visibleGoal } from "./chat-goal.js";
import { composing, enterAction, markdownEdit, releaseEdits } from "./compose-edit.js";
import { primary, references, selection, composeScope, queueAction, readChats, readPurposes, readSkills, promptChoices, supportsComposer, dispatchInput, submitChord, keyAction, assign, pick, stopRunning } from "./compose-model.js";
import { cancelTransfers } from "./chat-upload.js";
import { attachmentReason, longInsertion, prepare } from "./compose-files.js";

const draftNotice = "bots.draftChange";
export function publishDraft() {
  // All mods can read shared state. Keep the draft, paths and host key local.
  setShared(draftNotice,nonce());
}
export function shortcut() {
  const choice = shared("bots.sendShortcut");
  return ["mod-enter","shift-enter"].includes(choice) ? choice : "enter";
}
export function shortcutLabel(choice) {
  const mod = window()?.platform === "macos" ? "⌘" : "Ctrl+";
  return choice === "shift-enter" ? "Shift+Enter" : choice === "mod-enter" ? mod+"Enter" : "Enter";
}
export function newCompose(v,key) {
  cancelTransfers(v.compose);
  if (v.editQueue) closeEdit(v,true);
  v.compose = !v.room && key ? { key, host:v.host.key, root:v.data.root, environment:v.data.environmentId,
    chat:v.cid, attach:new Map(), reads:new Map(), focus:v.singleFocused, notice:shared(draftNotice) } : null;
}
export function watchComposer(v,cx) {
  const s=v.compose;
  if (!s || !v.drafts?.key || s.key!==v.drafts.key || v.room || v.closed) return;
  if (!v.active || !v.groupTranscriptVisible()) {
    if (v.drafts.pending) cx.spawn(async(c)=>{
      await c.sleep(0);
      if (!v.closed && s===v.compose && v.drafts.pending) v.drafts.flush();
    });
    return;
  }
  const notice=shared(draftNotice);
  if (notice && notice!==s.notice && !s.composing && !v.drafts.dirty && !v.busy) {
    s.notice=notice;
    cx.spawn(async(c)=>{
      await c.sleep(0);
      if (!v.closed && v.compose===s && !v.drafts.dirty && !s.composing && !v.busy) {
        try {
          if (v.drafts.refresh(s.key,v.inputs.message.value())) {
            assign(v,v.drafts.state.body);
            cancelTransfers(s);
            s.remoteMentions?.clear();
            s.attach.clear();
            s.retries=s.gaveUp=false;
            c.notify();
          }
        } catch { v.drafts.loadFailed=true; c.notify(); }
      }
    });
  }
  if (v.drafts.loadFailed && !s.retries) {
    s.retries=true;
    cx.spawn(async(c)=>{
      for (const ms of [1000,5000,30000]) {
        await c.sleep(ms);
        if (v.closed || v.compose!==s || !v.drafts.loadFailed || v.drafts.dirty) return;
        try {
          if (v.drafts.refresh(s.key,v.inputs.message.value())) {
            assign(v,v.drafts.state.body);
            s.retries=s.gaveUp=false;
            cancelTransfers(s);
            s.remoteMentions?.clear();
            s.attach.clear();
            v.error="";
            c.notify();
            return;
          }
        } catch {}
      }
      if (!v.closed && v.compose===s) { s.gaveUp=true; c.notify(); }
    });
  }
  const origin=selection(v);
  if (!origin || !v.ready) return;
  checkSubmission(v,cx);
  const scope=composeScope(v);
  if (v.editQueue?.scope && v.editQueue.scope!==scope) closeEdit(v,true);
  if (s.reopen && !v.editQueue && !v.busy && supportsComposer(v)) {
    const request=s.reopen;
    const m=queueFor(v)?.cards.find(row=>row.id===request.id);
    if (request.scope!==scope || !m) s.reopen=null;
    else if (m.editable && m.fingerprint!==request.old) {
      s.reopen=null;
      cx.spawn(async c=>{
        await c.sleep(0);
        if (!v.closed && !v.editQueue && v.compose===s && composeScope(v)===scope) startQueue(v,c,m);
      });
    }
  }
  if (s.scope && s.scope!==scope) {
    s.files=null;
    s.drill=null;
    s.reads.clear();
    s.remoteMentions?.clear();
    cancelTransfers(s);
    s.attach.clear();
    s.drag=s.over=null;
  }
  s.scope=scope;
  if (v.chat.running && !s.goalStarted) s.goalStarted=Date.now();
  if (!v.chat.running) s.goalStarted=null;
  for (const path of v.drafts.state.files) if (!s.attach.has(path)) prepare(v,cx,path);
  if (!supportsComposer(v)) return;
  const text=v.inputs.message.value();
  readSkills(v,cx);
  if (s.drill) readChats(v,cx,s.drill.bot.id);
  for (const link of text.matchAll(/\]\(bot-chat:([^/()\s]+)\//g))
    if (v.data.bots.some((b)=>b.id===link[1])) readChats(v,cx,link[1]);
  if (s.files && s.files.cwd!==v.chat.cwd) s.files=null;
  const mentioning=s.focus && /(?:^|\s)@[^\s@/]*$/.test(text.slice(0,v.inputs.message.selected_range().start));
  if (mentioning) readPurposes(v,cx);
  if (mentioning && !s.files) {
    const cwd=v.chat.cwd;
    const task=s.files={loading:true,cwd};
    cx.spawn(async(c)=>{
      await c.sleep(0);
      if (v.closed || v.compose!==s || s.files!==task) return;
      let result;
      try { result=await v.rpc.call("chat.completions",origin); } catch {}
      if (!v.closed && v.compose===s && s.files===task && v.chat?.cwd===cwd) {
        s.files=result?.cwd===v.chat?.cwd ? result : {cwd};
        c.notify();
      }
    });
  }
}

export function changeCompose(v,event,cx) {
  const s=v.compose;
  if (!s || v.room) return;
  const body=v.inputs.message.value();
  for (const token of s.remoteMentions?.keys() || [])
    if (!body.includes(token)) s.remoteMentions.delete(token);
  s.composing=!!composing(event);
  if (s.composing) return;
  if (!s.setting) {
    if (longInsertion(v,cx,body)) return;
    s.index=0;
    s.hidden=null;
    if (s.recall?.text!==body) s.recall=null;
    if (v.reader && body!==v.drafts.state.body) v.reader.newRow=null;
  }
  v.drafts.edit(body,cx);
  releaseEdits(v);
}
export function cancelQueue(v) {
  if (!v.busy) closeEdit(v);
}
export function startQueue(v,cx,message) {
  if (!supportsComposer(v) || !selection(v) || v.editQueue || v.busy || v.compose?.pending || message.chat!==v.cid ||
      message.fingerprint && (!message.editable || !queueFor(v)?.cards.includes(message))) return;
  v.compose.fold=false;
  const input=TextareaState.new({ value:message.body });
  input.set_auto_grow(1,10);
  const edit = v.editQueue={ input, id:message.id, key:v.drafts.key, message };
  lease(v,cx,edit);
  input.on("change",(_,c)=>c.notify());
  input.on("submit",(e,c)=>{
    if (v.editQueue===edit) nativeSubmit(v,e,c);
  });
  cx.spawn(async(c)=>{ await c.sleep(0); if (!v.closed && edit===v.editQueue) input.focus(); });
}
function submitQueue(v,cx) {
  const edit=v.editQueue;
  if (!edit || edit.key!==v.drafts.key) return;
  if (edit.rpc) return saveEdit(v,cx,edit);
  if (!edit.input.value().trim()) return;
  queueAction(v,cx,edit.message,"edit",edit.input.value());
}

export function suggestions(v,box) {
  const menu=promptChoices(v);
  if (!menu) return;
  const s=v.compose;
  const list=col(2).id("prompt-options").max_h(Math.min(205,Math.max(85,v.height/3)))
    .overflow_y_scrollbar().track_scroll(v.mentionScroll).bg(theme().raised).rounded(6).p(4);
  if (s.drill) list.child(button("prompt-back","‹  "+s.drill.bot.name,()=>{
    s.drill=null; s.index=0; v.inputs.message.focus();
  }));
  if (menu.loading) list.child(small("読み込み中…"));
  else if (menu.error) list.child(button("prompt-retry","取得できませんでした　再試行",(c)=>s.drill?readChats(v,c,s.drill.bot.id,true):readSkills(v,c,true),"warn"));
  else if (!menu.options.length) list.child(small("一致する会話はありません。"));
  for (const [i,item] of menu.options.entries()) {
    const canOpen=item.bot && !item.remote && !item.chat && !item.unavailable;
    const name=row(6).flex_1();
    if (item.bot) name.child(avatar(item.bot,20));
    name.child(clip(item.name+"　"+(item.unavailable || item.detail || "")));
    if (item.host) name.child(small(item.host).max_w(110).truncate());
    const choice=button("choice-"+i,name,(c)=>pick(v,c,menu,i),i===menu.index?"selected":"quiet");
    if (item.skill) choice.tooltip(item.detail);
    list.child(row(1).child(choice.flex_1().min_w(0).py(4).opacity(item.unavailable || item.dimmed?0.5:1))
      .when(!!canOpen,(el)=>el.child(button("drill-"+i,"›",(c)=>pick(v,c,menu,i,true)).tooltip("会話を選ぶ"))));
  }
  box.child(list);
}
// Bind only to the actual text state, and only where an edit is available.
// Pane-level bindings must not redirect a terminal or a search/edit field.
const enterKeys=["enter","shift-enter","alt-enter","ctrl-enter","ctrl-alt-enter","ctrl-shift-enter",
  "cmd-enter","cmd-alt-enter","cmd-shift-enter"];
const editingKeys=["up","down","right","left","backspace","tab","shift-tab"];
const actionName = (key) => "pod_input_"+key.replaceAll("-","_");
const contextName = (key) => "PodInput"+key.replaceAll("-","");
export function bindComposer(cx) {
  const mod=window()?.platform==="macos"?"cmd":"ctrl";
  cx.bind_keys([
    {keystroke:"up",action:"pod_outline_prev",context:"PodOutline"},
    {keystroke:"down",action:"pod_outline_next",context:"PodOutline"},
    ...enterKeys.filter((key)=>!key.includes(mod==="cmd"?"ctrl":"cmd")).map((keystroke)=>({
    keystroke,action:actionName(keystroke),context:"PodInput",
  })),...editingKeys.map((keystroke)=>({keystroke,action:actionName(keystroke),context:contextName(keystroke)}))]);
}
function press(v,key,c,event={},source="action") {
  const s=v.compose;
  if (!s || !supportsComposer(v) || !v.canUseComposer()) return;
  if (v.editQueue && key.endsWith("enter")) {
    if (s.held) event={...event,is_held:true};
    s.held=true;
    c.stop_propagation();
    if (event.is_held || composing(event)) return;
    const action=enterAction(key,shortcut());
    if (action==="send" || action==="alternate") submitQueue(v,c);
    if (action==="newline") {
      const input=v.editQueue.input, {start,end}=input.selected_range(), text=input.value();
      input.set_value(text.slice(0,start)+"\n"+text.slice(end));
      input.set_selected_range({start:start+1,end:start+1});
    }
    c.notify();
    return;
  }
  if (dispatchInput(v,key,event,c,shortcut(),source)) {
    c.stop_propagation();
    c.notify();
  }
}
export function nativeSubmit(v,event,c) {
  press(v,submitChord(event,window()?.platform==="macos"),c,event,"native");
}
export function composerField(v,size) {
  const input=v.editQueue?.input || v.inputs.message;
  const field=Textarea.new(input).px(10).text_color(theme().foreground).bg(theme().surface).text_size(size);
  if (v.room || !supportsComposer(v) || !v.compose) return field;
  const s=v.compose, menu=promptChoices(v);
  const range=input.selected_range(), text=input.value();
  let area=div().id("individual-input").key_context("PodInput").track_focus(v.composeFocus)
    .on_key_down((e,c)=>{
      if (e.keystroke==="escape" && v.editQueue) { cancelQueue(v); c.stop_propagation(); c.notify(); return; }
      if (e.keystroke==="escape" && keyAction(v,"escape",e,c,shortcut())) { c.stop_propagation(); c.notify(); }
    }).on_key_up((e)=>{ if (e.key==="enter") s.held=false; })
    .on_modifiers_changed(({modifiers:m},c)=>{
      const mod=window()?.platform==="macos"?m.platform:m.control;
      const alternate=mod && !m.shift && (shortcut()!=="mod-enter" || m.alt);
      if (!mod) s.spent=false;
      if (s.alternate!==alternate) { s.alternate=alternate; c.notify(); }
    }).child(field);
  for (const key of enterKeys) area.on_action(actionName(key),(_,c)=>press(v,key,c));
  if (v.editQueue) return area;
  if (s.paste || s.composing) return area;
  for (const key of editingKeys) {
    const inMenu=menu && (["up","down","tab"].includes(key) ||
      key==="right" && menu.options[menu.index]?.bot && !menu.options[menu.index].remote && !s.drill && (!text[range.start] || /\s/.test(text[range.start])) ||
      ["left","backspace"].includes(key) && s.drill?.start===range.start);
    const history=!menu && !v.drafts.state.files.length && ["up","down"].includes(key) &&
      (!text && key==="up" || s.recall?.text===text) &&
      !(key==="up"?text.slice(0,range.start):text.slice(range.end)).includes("\n");
    if (inMenu || history || !menu && markdownEdit(text,range,key))
      area=div().key_context(contextName(key)).on_action(actionName(key),(_,c)=>press(v,key,c)).child(area);
  }
  return area;
}
export function individualButton(v) {
  const s=v.compose, alt=!!s?.alternate && !v.editQueue, state=primary(v,alt), other=primary(v,!alt), setting=shortcut();
  if (s?.transferWait) return button("send","■",c=>{cancelTransfers(s);c.notify();},"raised",true)
    .accessibility_label("転送と送信を中止").tooltip("転送と送信を中止").size(32).rounded(16);
  let reason=state.reason;
  if (!reason && !v.editQueue && !state.stop) {
    try { references(v.inputs.message.value(),v); }
    catch (e) { reason=e.message; }
    reason ||= attachmentReason(v);
  }
  const mod=window()?.platform==="macos"?"⌘":"Ctrl+";
  const alternate=mod+(setting==="mod-enter"?"Alt+":"")+"Enter";
  const hint=reason || (state.stop || v.editQueue ? state.action :
    state.action+"　"+(alt?alternate:shortcutLabel(setting))+(state.head || !v.chat.running || state.steer===other.steer?"":"　"+(alt?shortcutLabel(setting):alternate)+" で"+(other.steer?"実行中に追記":"順番待ちに追加")));
  return button("send",v.busy?"…":state.stop?"■":v.editQueue?"保存":v.chat.running?(state.steer?"↗":"⇡"):"↑",(c,event)=>{
    if (event.click_count>1 || reason || !s || v.compose!==s || !v.canUseComposer()) return;
    if (v.editQueue) submitQueue(v,c);
    else if (state.head) {
      if (primary(v,true).head===state.head) queueAction(v,c,state.head,"send",undefined,true);
    } else if (state.stop) {
      if (primary(v).stop) stopRunning(v,c);
    } else v.send(c,alt);
  },state.stop?"raised":"primary",true).accessibility_label(state.action).tooltip(hint)
    .when(!v.editQueue,(el)=>el.size(32).rounded(16).p(0).justify_center().text_size(17)).opacity(reason?0.44:1);
}

export function goalBanner(v,body) {
  const status=visibleGoal(v);
  if (!status) return;
  const {goal,label,elapsed,canChange,resume,clear}=status;
  const s=v.compose;
  const fmt=Math.floor(elapsed/60)+":"+String(elapsed%60).padStart(2,"0");
  const header=row(4).child(small("目標　"+label)).child(clip(goal.objective).flex_1()).child(small(fmt));
  if (goal.checks) header.child(small(goal.checks+"回"));
  header.child(small(s.goalOpen?"⌃":"⌄"));
  const area=col(4).px(14).py(3).child(button("goal-expand",header.flex_1(),()=>{s.goalOpen=!s.goalOpen;},"raised"));
  if (s.goalOpen) {
    const details=col(4).max_h(Math.max(80,v.height/5)).id("goal-details").overflow_y_scrollbar().child(small(goal.objective));
    if (goal.lastCheck) details.child(small("最後の確認　"+goal.lastCheck));
    area.child(details);
    const controls=row(4);
    for (const [action,text,shown] of [["resume","目標を再開",resume],["clear","目標を解除",clear]]) {
      if (shown) controls.child(button("goal-"+action,text,(c,e)=>{
        if (e.click_count<=1 && v.compose===s) changeGoal(v,c,status,action,selection(v),nonce());
      },"raised",true).opacity(canChange?1:0.4));
    }
    if (clear || resume) area.child(controls);
  }
  body.child(area);
}
