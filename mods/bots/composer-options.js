import { chooseQueueAgent, pendingHomeSwitch, queueFor, selection } from "./queue-model.js";
import { Popup } from "gpui-base";
import { composerLayout, toolbarLayout } from "./chat-appearance.js";
import { contextUsage } from "./chat-goal.js";
import { canChangeMode, changeMode, composerMode } from "./chat-mode.js";
import { openModels, modelPopup, closeModels } from "./model-picker.js";
import {
  composerPermission,
  composerDefault,
  composerState,
  stagedAgent,
  switchAvailable,
  resolvedEffort,
  nextEffort,
  chooseEffort,
  effortName,
  modelList,
  agentName,
  permissionChoices,
  saveChoice,
} from "./launch-options.js";
import { button, small, agentIcon, icon, row, col, clip, fill, theme } from "./ui.js";

function planChip(v,s) {
  const mode=composerMode(v);
  if (mode?.mode!=="plan") return;
  const enabled=canChangeMode(v,mode,"default"), focus=v.composerPlanFocus;
  const exit=c=>{
    if (enabled && v.compose===s) changeMode(v,c,mode,"default");
  };
  const label=(s.planHovered || focus.is_focused() ? "×" : "✎")+" Plan";
  return button("cancel-plan",label,exit,"selected")
    .accessibility_label("計画モードを解除").tooltip(enabled?"計画モードを解除":"現在は計画モードを解除できません")
    .opacity(enabled?1:0.55).track_focus(focus).tab_stop(enabled).tab_index(0)
    .on_hover((over,c)=>{ if (s===v.compose) { s.planHovered=over; c.notify(); } })
    .on_key_down((e,c)=>{
      if (e.keystroke!=="enter" && e.keystroke!=="space") return;
      if (!e.is_held) exit(c);
      c.stop_propagation();
      c.notify();
    });
}

export function composerOptions(v, foot, member = null, attach = null, send = null) {
  const b = member || v.bot,
    t = theme();
  const seat = member
    ? v.data.chats.find((c) => c.room === v.room.id && c.bot === b.id && !c.closed)
    : v.chat;
  if (!seat) {
    foot.child(fill());
    return;
  }
  const inherit = member && (seat.agent_effort == null || seat.agent !== b.agent);
  const ch = inherit ? { ...seat, agent: b.agent, model: b.model, agent_effort: null } : seat;
  const canEdit = !b.shareViewer && !v.offline && (member || ch.kind === "chat" || ch.kind === "home") &&
    (v.mode === "home" || (v.mode === "edit" && v.profile?.id === b.id && !v.fleet.settings));
  const state = composerState(ch, b);
  if (member) {
    state.expected = composerState(seat, b).expected;
    state.room = v.room.id;
    state.groupRevision = v.room.revision;
    state.origin = v.cid;
  }
  const pick = !member && stagedAgent(ch,b);
  if (pick) Object.assign(state,{ agent:pick.agent,effort:pick.effort,serviceTier:pick.serviceTier });
  const shown=pick || ch;
  const rows = modelList(v, v.composerSetup?.chat === ch.id ? "composerModel" : null, shown.agent)?.rows || [];
  const name = rows.find((r) => shown.model ? r.id === shown.model : r.isDefault)?.label || shown.model || "モデル";
  const level = resolvedEffort(shown.agent, rows, shown.model, state.effort);
  const model = [name, level && effortName(level)].filter(Boolean).join(" · ");
  const mode = composerPermission(ch, b);
  const choices = agent=>{
    const info=v.agentOptions?.find(a=>a.agent===agent);
    return info && info.installed!==false ? permissionChoices(agent,info.readOnly!==false) : [];
  };
  const switching=!member && pendingHomeSwitch(ch);
  const future = !member && (switching ? ch.pending_agent || b.agent : v.compose?.nextAgent?.agent || pick?.agent);
  const options = choices(ch.agent).filter(([key])=>!future || choices(future).some(([next])=>next===key));
  const label = options.find(([key]) => key === mode)?.[1] || "ボットの設定";
  const glyph = mode === "ask" ? "ask" : mode === "read" ? "look" : "shield";
  const rights = icon(glyph, 15);
  const summary =
    (pick?"次の送信から ":"") + agentName(shown.agent) + " · " + model + (["priority", "fast"].includes(state.serviceTier) ? " · Fast" : "");
  const staged = switching ? "次の送信から " + agentName(future) : "";
  const beside=!member && !v.offline && v.active && v.width>=708 && v.mode==="connectors" &&
    !v.connectors?.add && !v.fleet?.settings && v.canUseComposer();
  if (!canEdit && !beside) {
    if (attach) foot.child(attach);
    foot
      .when(!!options.length,el=>el.child(rights.tooltip("権限　" + label).opacity(0.55)))
      .child(fill())
      .child(clip(summary).tooltip(summary));
    if (send) foot.child(send);
    return;
  }
  const allowed = (permissionOnly = false) => {
    if ((!permissionOnly && (ch.running || ch.queued)) || v.offline || b.shareViewer || v.composerSetup?.saving || v.controlQueue?.saving) {
      v.error = "処理が終わってから変更してください。";
      return false;
    }
    if (b.paused) {
      v.error = "このボットは一時停止中です。";
      return false;
    }
    v.composerSetup = state;
    return true;
  };
  const layout = composerLayout(v.chatWidth, !!member, false);
  const s=!member && v.compose, key=v.drafts.key;
  const sizes=s ? (s.sizes ||= {}) : {};
  const measure=(name,el)=>!s ? el : el.on_size_change(({width},c)=>{
    if (s===v.compose && width>0 && sizes[name]!==width) { sizes[name]=width; c.notify(); }
  });
  const usage=s && contextUsage(v);
  const plan=s && planChip(v,s);
  const goal=s && v.drafts.state.goal && button("cancel-goal","目標 ×",()=>{
    if (v.drafts.key!==key) return;
    v.drafts.update({goal:undefined});
    v.composerMore=false;
    v.inputs.message.focus();
  },"selected").tooltip("目標入力を解除");
  const notice=s && (v.drafts.unsaved.has(key) || v.drafts.loadFailed) &&
    small("⚠",t.blocked).id("composer-draft-warning").tooltip("この画面だけに下書きが残っています。").accessibility_label("下書き未保存");
  const context=usage && small(usage.percent+"%").id("composer-context-usage").tooltip(usage.detail).accessibility_label(usage.detail);
  const optional=[plan && "plan",goal && "goal",context && "context",notice && "draft"].filter(Boolean);
  const { compact, hidden, wrap }=member ? {...layout,hidden:new Set(layout.more?["permission"]:[])} :
    toolbarLayout(sizes.bar || Math.max(1,v.chatWidth-54),sizes,optional,
      v.composerMore && s?.menuControls,v.composerPermissions ? "permission" : null);
  if (!options.length) hidden.delete("permission");
  const more=!!hidden.size || v.composerMore;
  if (s) measure("bar",foot.id("composer-toolbar"));
  if (wrap) foot.flex_wrap().justify_end();
  if (attach && !hidden.has("attach")) foot.child(measure("attach",attach));
  const accessLocked=!canEdit || b.paused || v.busy || v.composerSetup?.saving || v.controlQueue?.saving;
  const locked=accessLocked || ch.running || ch.queued;
  const perm = !options.length ? null : accessLocked ? rights.opacity(0.55).tooltip("権限　"+label) :
    button("composer-access", rights, () => {
    v.composerMore = false;
    if (!allowed(true)) return;
    v.composerPermissions = !v.composerPermissions;
    v.editorFocus.focus();
  })
    .tooltip("この会話の権限　" + label)
    .accessibility_label("権限 " + label);
  const accessHidden=hidden.has("permission");
  const triggerMore = more && measure("more",button("composer-more", "···", () => {
    if (s) s.menuControls=[...hidden];
    v.composerMore = !v.composerMore;
    v.editorFocus.focus();
  }).px(6).tooltip("その他の操作").accessibility_label("その他の操作"));
  const picker = perm && Popup.new("permission-choice", accessHidden ? triggerMore : measure("permission",perm)).anchor("bottom_left");
  const overflow=more && !accessHidden ? Popup.new("composer-overflow",triggerMore).anchor("bottom_left") : picker;
  if (picker && !accessLocked && v.composerPermissions) {
    const menu = col(1)
      .id("access-options")
      .p(5)
      .w(260)
      .bg(t.surface)
      .rounded(9)
      .shadow_lg()
      .border_1()
      .border_color(t.border)
      .on_mouse_down_out((e, c) => {
        if (e.button === "left") {
          v.composerPermissions = false;
          c.notify();
        }
      });
    const fallback = composerDefault(v, seat, b);
    for (const [key, name, description] of options) {
      const enabled =
        key === b.permission || key === "read" || b.permission === "full-access" || (key === "ask" && b.permission !== "read");
      const choice = row(7)
        .flex_1()
        .child(small(mode === key ? "●" : "", t.foreground).w(12))
        .child(icon(key === "ask" ? "ask" : key === "read" ? "look" : "shield", 14))
        .child(clip(name));
      if (fallback.mode === key) choice.child(small("既定"));
      if (!enabled) choice.child(small("制限中"));
      menu.child(
        button("access-" + key, choice, (c) => {
          if (!enabled) return;
          v.composerPermissions = false;
          saveChoice(v, c, key);
        })
          .py(5)
          .opacity(enabled ? 1 : 0.55)
          .tooltip(enabled ? description : "ボットの権限設定に従います。"),
      );
    }
    if (fallback.restore)
      menu.child(button("access-default", "デフォルトに戻す", (c) => {
        v.composerPermissions = false;
        saveChoice(v, c, null);
      }).py(5));
    picker.content(menu);
  } else if (more && v.composerMore) {
    const menu=col(3).id("composer-more-options").p(4).bg(t.surface).rounded(9).shadow_lg()
      .border_1().border_color(t.border);
    for (const [id,el] of [["attach",attach],["permission",perm],["plan",plan],["goal",goal],["context",context],["draft",notice]])
      if (el && hidden.has(id)) menu.child(el);
    overflow.content(
      menu.on_mouse_down_out((e, c) => {
          if (e.button === "left") {
            v.composerMore = false;
            c.notify();
          }
        }),
    );
  }
  const pickTarget=canEdit && s && !switching && !ch.staged_target && queueFor(v) && (ch.running || ch.queued || s.nextAgent || queueFor(v).cards.length);
  const agent=s?.nextAgent?.agent || shown.agent;
  const open = c => {
    if (!member && pendingHomeSwitch(v.chat)) return;
    if (pickTarget) {
      if (selection(v) && !b.paused && !v.busy) s.agentMenu=!s.agentMenu;
      return;
    }
    if (!allowed()) return;
    v.inputs.composerModel.set_value(shown.model || "");
    openModels(v, "composerModel", c);
  };
  const previous=s?.nextAgent;
  const trigger = switching ? (previous
    ? button("queue-agent-clear",compact?"×":"指定を解除",()=>{
        if (s===v.compose && s.nextAgent===previous) chooseQueueAgent(v,null);
      }).tooltip("次の発言の Agent 指定を解除　"+staged).accessibility_label("次の発言の Agent 指定を解除")
    : agentIcon(future,15).tooltip(staged).accessibility_label(staged))
    : !canEdit ? (compact ? agentIcon(agent,15) : clip(summary)).tooltip(summary) : button(
    "composer-model",
    compact
      ? agentIcon(agent, 15)
      : row(5)
          .id("composer-model-size")
          .min_w(0)
          .child(agentIcon(agent, 14))
          .child(clip(s?.nextAgent ? "次は "+agentName(agent) : (pick?"次は ":"") + name))
          .when(!s?.nextAgent && !!level, (el) => el.child(small(effortName(level), t.foreground).flex_none()))
          .child(small("⌄")),
    open,
  )
    .track_focus(v.composerModelFocus).tab_stop(true).tab_index(0)
    .on_key_down((e,c)=>{
      if (["down","enter","space"].includes(e.keystroke)) { open(c); c.stop_propagation(); c.notify(); return; }
      // Keep Herdr's text selection in the input. Only handle the shortcut
      // with focus on the model button and no popup or switch in progress.
      if (!["shift-up","shift-down"].includes(e.keystroke) || !v.composerModelFocus.is_focused() ||
          v.openModels || v.permissionMenu || v.composerMore || v.confirm || v.busy || member ||
          ch.pending_agent || ch.staged_target || pickTarget || s?.agentMenu || ch.running || ch.queued ||
          v.composerSetup?.saving || v.controlQueue?.saving || b.paused || v.cid !== ch.id) return;
      const effort = nextEffort(agent,rows,shown.model,level,e.keystroke==="shift-up" ? 1 : -1);
      if (!effort || !allowed()) return;
      v.inputs.composerModel.set_value(shown.model || "");
      if (chooseEffort(v,"composerModel",agent,shown.model || "",effort,c)) {
        c.stop_propagation(); c.notify();
      }
    })
    .py(4)
    .min_w(0)
    .accessibility_label(pickTarget?"次の発言の Agent "+agentName(agent):summary)
    .tooltip(pickTarget ? "次の発言の Agent を指定" : [summary, staged || (ch.kind === "home" ? "ボットの既定にも反映" : "この会話のみ")].join("　"));
  const modelMenu = Popup.new("composer-choice", measure(compact?"modelIcon":"model",trigger))
    .anchor("bottom_right")
    .max_w(compact ? 35 : Math.max(68, Math.min(315, v.chatWidth - (member ? 304 : 172))))
    .min_w(0);
  if (pickTarget && s.agentMenu) {
    const menu=col(3).id("queue-agent-options").p(6).w(244).bg(t.surface).rounded(9)
      .shadow_lg().border_1().border_color(t.border)
      .on_mouse_down_out((e,c)=>{if(e.button==="left"){s.agentMenu=false;c.notify();}});
    menu.child(small("次の発言でこの会話の Agent を切替"))
      .child(small("権限とボットの既定は維持します"))
      .child(button("queue-agent-clear","指定しない",()=>chooseQueueAgent(v,null)));
    const list=col(2).id("queue-agent-scroll").max_h(230).overflow_y_scrollbar();
    for (const a of v.agentOptions||[]) if (a.installed && (a.agent===ch.agent || switchAvailable(v)))
      list.child(button("queue-agent-"+a.agent,row(5).items_center()
        .child(agentIcon(a.agent,14)).child(clip(agentName(a.agent))),
        ()=>chooseQueueAgent(v,a.agent),s.nextAgent?.agent===a.agent?"selected":"raised"));
    modelMenu.content(menu.child(list));
  } else if (canEdit && !switching && v.openModels === "composerModel")
    modelMenu.content(
      modelPopup(v)
        .id("composer-models")
        .on_mouse_down_out((e, c) => {
          if (e.button === "left") {
            closeModels(v);
            c.stop_propagation();
            c.notify();
          }
        }),
    );
  if (picker) foot.child(picker);
  if (canEdit && !member && ch.staged_target && !pick && v.data.switchProtocol===1)
    foot.child(button("clear-stale-agent","古い仮選択を解除",c=>{
      if (locked || !v.active || v.cid!==ch.id || v.chat?.staged_target!==state.target || !allowed()) return;
      v.inputs.composerModel.set_value(ch.model || "");
      saveChoice(v,c);
    }).opacity(locked ? 0.55 : 1).tooltip("この会話の保存済みの仮選択だけを解除します。"));
  if (plan && !hidden.has("plan")) foot.child(measure("plan",plan));
  if (goal && !hidden.has("goal")) foot.child(measure("goal",goal));
  if (overflow!==picker) foot.child(overflow);
  foot.when(!!staged && !compact, (el) => el.child(clip(staged))).child(fill()).child(modelMenu);
  if (context && !hidden.has("context")) foot.child(measure("context",context));
  if (notice && !hidden.has("draft")) foot.child(measure("draft",notice));
  if (send) foot.child(measure("send",send));
}
