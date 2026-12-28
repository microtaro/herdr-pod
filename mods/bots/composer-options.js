import { Popup } from "gpui-base";
import { openModels, modelPopup, closeModels } from "./model-picker.js";
import {
  composerPermission,
  composerState,
  effortName,
  agentName,
  permissionChoices,
  saveChoice,
} from "./launch-options.js";
import { button, small, agentIcon, icon, row, col, clip, fill, theme } from "./ui.js";

export function composerOptions(v, foot, member = null) {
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
  const canEdit = (member || ch.kind === "chat" || ch.kind === "home") && v.mode === "home";
  const state = composerState(ch, b);
  if (member) {
    state.expected = composerState(seat, b).expected;
    state.room = v.room.id;
    state.groupRevision = v.room.revision;
    state.origin = v.cid;
  }
  const name =
    v.modelLists?.get(ch.agent)?.rows.find((r) => r.id === ch.model)?.label || ch.model || "モデル";
  const model = [name, state.effort && effortName(state.effort)].filter(Boolean).join(" · ");
  const mode = composerPermission(ch, b);
  const options = permissionChoices(
    ch.agent,
    v.agentOptions?.find((a) => a.agent === ch.agent)?.readOnly !== false,
  );
  const label = options.find(([key]) => key === mode)?.[1] || "ボットの設定";
  const glyph = mode === "ask" ? "ask" : mode === "read" ? "look" : "shield";
  const rights = icon(glyph, 15);
  const summary = agentName(ch.agent) + " · " + model;
  if (!canEdit) {
    foot
      .child(rights.tooltip("権限　" + label))
      .child(fill())
      .child(clip(summary).tooltip(summary));
    return;
  }
  const allowed = () => {
    if (ch.running || ch.queued || v.composerSetup?.saving) {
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
  const perm = button("composer-access", rights, () => {
    if (!allowed()) return;
    v.composerPermissions = !v.composerPermissions;
    v.editorFocus.focus();
  })
    .tooltip("この会話の権限　" + label)
    .accessibility_label("権限 " + label);
  const picker = Popup.new("permission-choice", perm).anchor("bottom_left");
  if (v.composerPermissions) {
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
    for (const [key, name, description] of options) {
      const enabled =
        key === b.permission || key === "read" || (key === "ask" && b.permission === "standard");
      const choice = row(7)
        .flex_1()
        .child(small(mode === key ? "●" : "", t.foreground).w(12))
        .child(icon(key === "ask" ? "ask" : key === "read" ? "look" : "shield", 14))
        .child(clip(name));
      if (b.permission === key) choice.child(small("既定"));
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
    picker.content(menu);
  }
  const trigger = button(
    "composer-model",
    row(5)
      .min_w(0)
      .child(agentIcon(ch.agent, 14))
      .child(clip(name))
      .when(!!state.effort, (el) => el.child(small(effortName(state.effort), t.foreground).flex_none()))
      .child(small("⌄")),
    (c) => {
      if (!allowed()) return;
      v.inputs.composerModel.set_value(ch.model || "");
      openModels(v, "composerModel", c);
    },
  )
    .py(4)
    .min_w(0)
    .tooltip(summary + "　" + (ch.kind === "home" ? "ボットの既定にも反映" : "この会話のみ"));
  const modelMenu = Popup.new("composer-choice", trigger)
    .anchor("bottom_right")
    .max_w(Math.max(68, Math.min(315, v.middle - (member && v.middle >= 455 ? 304 : 172))))
    .min_w(0);
  if (v.openModels === "composerModel")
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
  foot.child(picker).child(fill()).child(modelMenu);
}
