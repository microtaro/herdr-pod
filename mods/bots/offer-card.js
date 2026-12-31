import { attachTemplate } from "./profile.js";
import { agentName, chooseSetup } from "./launch-options.js";
import { route, valid, destination, asked, agentCheck, checked, recover, readHome, keyOf } from "./offer-state.js";
import { row, button, small, title, card, icon, fill, theme } from "./ui.js";

function refresh(v, state, cx) {
  if (!state.asked || state.loading || !valid(state.target)) return;
  state.loading = true;
  cx.spawn(async c => {
    const next = await agentCheck(state.target,state.asked,state.check);
    if (v.offers?.get(state.key) !== state) return;
    state.loading = false;
    state.check = next;
    c.notify();
  });
}

function key(v,m) {
  return JSON.stringify([v.sidebarScope,v.cid,m.id,m.card?.botOffer?.offerId]);
}

export function watchOffers(v,cx) {
  const next = new Map();
  if (v.mode === "home" && !v.room && !v.rail && !v.nav && v.bot && v.active) {
    for (const m of v.data.messages || []) {
      const o=m.card?.botOffer;
      if (!o || m.chat !== v.cid || o.botId !== v.bot.id || m.purpose !== "bot-offer") continue;
      const id=key(v,m), target=destination(v,o), agent=asked(v,o,target);
      let state=v.offers?.get(id);
      if (!state || state.target?.key !== target?.key || state.target?.rpc !== target?.rpc ||
          state.target?.session !== target?.session || state.asked !== agent) {
        const focus=cx.focus_handle(), edit=cx.focus_handle(), action=cx.focus_handle();
        state={ key:id, target, asked:agent, check:agent ? "checking" : "ready", focus,edit,action,
          release(){focus.release(); edit.release(); action.release();} };
        refresh(v,state,cx);
      }
      const focused=state.focus.is_focused() || state.edit.is_focused() || state.action.is_focused();
      if (focused && !state.focused) refresh(v,state,cx);
      state.focused=focused;
      next.set(id,state);
    }
  }
  for (const [k,state] of v.offers || []) if (state !== next.get(k)) state.release();
  v.offers=next;
}

function current(v,source,m,state) {
  return valid(source) && v.active && v.mode === "home" && !v.room && v.cid === m.chat &&
    v.bot?.id === m.card.botOffer.botId && !v.bot.shareViewer && v.offers?.get(state.key) === state;
}

function start(v,cx,m,state,edit) {
  const source=route(v), target=state.target, o=m.card.botOffer;
  if (!current(v,source,m,state) || v.busy || v.confirm || state.busy || state.retry || o.answer || o.remote ||
      state.target?.key!==destination(v,o)?.key ||
      !target || !edit && state.check !== "ready") return;
  const selected=target;
  const panel=selected.panel;
  if (panel.busy || panel.confirm || panel.mode !== "home" || !valid(selected)) {
    v.error="作成先の編集を閉じてください。";return;
  }
  state.busy=true;
  cx.spawn(async c => {
    try {
      const data=await checked(selected,"snapshot",{editor:true});
      if (!current(v,source,m,state) || v.busy || v.confirm || panel.busy || panel.confirm || panel.mode !== "home") return;
      if (data.environmentId !== selected.id || data.root !== selected.origin.expectedRoot ||
          data.offerProtocol !== 1 || data.features?.bots !== true || !Array.isArray(data.choices?.agents))
        throw Error("作成先の設定を確認してください。");
      const agent=o.agent || v.bot.agent;
      panel.data.choices=data.choices;
      panel.data.projects=data.projects;
      panel.data.folders=data.folders;
      panel.agentOptions=data.choices.agents;
      if (panel !== v) v.fleet.switchHost(panel,c);
      panel.createFrom("new",c);
      panel.inputs.name.set_value(o.name);
      panel.inputs.role.set_value(o.purpose);
      for (const k of ["watches","does","reports"]) panel.inputs[k].set_value(o[k] || "");
      panel.offerSeed=o;
      attachTemplate(panel,o.templateId);
      if (o.mascot) panel.face=o.mascot;
      panel.proposalSource=source;
      panel.proposalTarget=selected;
      panel.offeredWorktrees=panel===v ? o.worktrees : null;
      panel.fromOffer={...keyOf(o),notify:true};
      if (!panel.agentOptions.some(a=>a.agent===agent && a.installed) ||
          !chooseSetup(panel,"model",agent,o.model || "",o.effort || "")) {
        edit=true;
        panel.error="提案された Agent を利用できません。実行先の Agent を選んでください。";
      }
      if (!edit) panel.commit(c);
      else panel.inputs.name.focus();
    } catch(error) {
      if (current(v,source,m,state)) v.error=String(error);
    } finally {
      state.busy=false;
      c.notify();
    }
  });
}

function inspect(v,cx,m,state,open) {
  const source=route(v), target=state.target, o=m.card.botOffer;
  if (state.busy || v.busy || v.confirm || target?.panel.busy || target?.panel.confirm ||
      target?.panel.mode!=="home" || !current(v,source,m,state) || !valid(target)) return;
  state.busy=true;
  cx.spawn(async c=>{
    try {
      if (open) {
        const bot=o.remote?.result?.botId || o.answer?.target;
        let chat;
        try { chat=bot && await readHome(target,bot); }
        catch(error) { if (!o.remote || !valid(source)) throw error; }
        if (!current(v,source,m,state) || v.confirm || target.panel.confirm || target.panel.busy || target.panel.mode!=="home") return;
        if (chat && valid(target)) {
          if (v.tabs || target.panel.tabs) {
            target.panel.error="";
            target.panel.openPanel("home",chat);
            if (target.panel.error) {
              v.error=target.panel.error;
              state.retry=true;
              v.reload(c);
            }
          } else v.fleet.activate(target.panel,c,chat);
          return;
        }
      }
      if (o.remote || o.answer?.choice==="reserved" || o.destination && !o.answer) {
        await recover(source,target,o);
      }
      if (current(v,source,m,state)) {state.retry=false;v.reload(c);}
    } catch(error) {
      if (current(v,source,m,state)) {v.error=String(error);state.retry=true;}
    } finally {state.busy=false;c.notify();}
  });
}

export function offerCard(v,m) {
  const o=m.card.botOffer, state=v.offers?.get(key(v,m));
  if (!state || v.bot?.id!==o.botId) return small(m.body);
  const target=state.target, result=o.remote?.result, shared=!!v.bot.shareViewer;
  const pending=o.answer?.choice==="reserved" && !result || state.retry;
  const created=result?.state==="created" || o.answer?.choice==="created" && !!o.answer.chat;
  const deleted=result?.state==="deleted" || o.answer?.choice==="created" && !o.answer.chat;
  const unavailable=!valid(target) || !route(v);
  const enabled=!state.busy && !v.busy && !target?.panel.busy && !target?.panel.confirm &&
    target?.panel.mode==="home" && !v.confirm;
  const canOpen=created && !shared && !unavailable && enabled;
  const agent=o.agent || v.bot.agent;
  const taken=!o.answer && target?.panel.data.bots.some(b=>b.name.trim().toLowerCase()===o.name.trim().toLowerCase());
  const host=target?.panel.host.name || o.destination?.label || "作成先";
  const label=[host,agentName(agent),o.model,o.effort].filter(Boolean).join(" · ");
  const box=card().gap(5).id("proposal-"+m.id)
    .on_hover((on,c)=>{state.hover=on;if (on) refresh(v,state,c);c.notify();});
  const control=(el,edit)=>el.track_focus(edit?state.edit:state.action).tab_stop(true).tab_index(0)
    .on_key_down((e,c)=>{
      if (e.keystroke==="escape" && state.expanded) {
        state.expanded=false;state.focus.focus();
      } else if (["enter","space"].includes(e.keystroke)) start(v,c,m,state,edit);
      else return;
      c.stop_propagation(); c.notify();
    });
  const top=row().child(small("新規ボット")).child(fill());
  if (!shared && !pending && !o.answer && !taken && !unavailable && (state.hover || state.focused))
    top.child(control(button("offer-edit-"+m.id,icon("edit"),c=>start(v,c,m,state,true)).tooltip("編集").opacity(enabled?1:0.5),true));
  box.child(top);
  const createdBot=created && target?.panel.data.bots.find(b=>b.id===(result?.botId || o.answer.target));
  const name=createdBot?.name || o.name;
  box.child(canOpen ? button("offer-title-"+m.id,title(name),c=>inspect(v,c,m,state,true)) : title(name));
  box.child(small(label));
  if (!shared && !o.answer) {
    if (unavailable) box.child(small("実行先に接続できません。",theme().blocked));
    else if (state.check!=="ready") box.child(small(state.check==="checking" ? "Agent を確認中…" :
      state.check==="failed" ? "Agent を確認できません。" : "Agent を利用できません。",theme().blocked));
  }
  if (created || deleted) box.child(small(deleted?"削除済み":"作成済み"));
  else if (taken) box.child(small("この名前は使用中です。",theme().blocked));
  const details=[o.watches && "対象　"+o.watches,o.does && "担当　"+o.does,o.reports && "報告　"+o.reports,
    ...(o.automations||[]),...(target?.panel===v ? o.worktrees||[] : []).map(w=>"引継ぎ候補　"+w.name)].filter(Boolean);
  const toggle=()=>{state.expanded=!state.expanded;state.focus.focus();};
  box.child(small(o.purpose).when(!state.expanded && details.length>0,el=>el.max_h(36).overflow_hidden()));
  const actions=row(4).flex_wrap();
  if (details.length) {
    actions.child(button("offer-details-"+m.id,state.expanded?"詳細を閉じる":"詳細",toggle)
      .track_focus(state.focus).tab_stop(true).tab_index(0).on_key_down((e,c)=>{
        if (e.keystroke==="escape" && state.expanded || ["enter","space"].includes(e.keystroke)) {
          toggle();c.stop_propagation();c.notify();
        }
      }));
    if (state.expanded) box.child(small(details.join("\n")));
  } else box.track_focus(state.focus).tab_stop(true).tab_index(0);
  actions.child(fill());
  if (shared) {
    if (!o.answer && !o.dismissed) actions.child(button("offer-dismiss-"+m.id,"今はしない",c=>{
      const source=route(v);
      if (!source || !v.active || v.busy || v.cid!==m.chat || v.bot?.id!==o.botId || !v.bot.shareViewer) return;
      v.request(c,"bots.offer.answer",{...source.origin,...keyOf(o),sessionId:m.chat,text:"Dismiss",dismissOnly:true},
        r=>{if (!r.sent) v.error="ボットを再開してから回答してください。";});
    }));
  } else if (unavailable && v.tabs && (pending || created || !o.answer)) {
    actions.child(button("offer-reopen-"+m.id,"主画面で再確認",c=>{
      if (v.active && !v.closed && v.cid===m.chat && v.bot?.id===o.botId && !v.bot.shareViewer) {
        v.openPanel("home",m.chat);
        c.notify();
      }
    }).tooltip("この窓から作成先を確認できません。主画面で提案を開き直します。"));
  } else if (pending || created) {
    actions.child(button("offer-open-"+m.id,pending?"作成状況を確認":"開く",c=>inspect(v,c,m,state,!pending))
      .opacity(unavailable || !enabled ? 0.4 : 1));
  } else if (!o.answer) {
    if (taken) actions.child(control(button("offer-rename-"+m.id,"名前を変更",c=>start(v,c,m,state,true)),true));
    else actions.child(control(button("offer-create-"+m.id,"ボットを作成",c=>start(v,c,m,state,false),"primary")
      .opacity(enabled && !unavailable && state.check==="ready"?1:0.4),false));
  } else if (!deleted) actions.child(small("回答済み"));
  return box.child(actions);
}
