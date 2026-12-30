import { Popup } from "gpui-base";
import { composerLayout } from "./chat-appearance.js";
import { openModels, modelPopup, closeModels } from "./model-picker.js";
import {
  composerPermission,
  composerState,
  resolvedEffort,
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
  const canEdit = (member || ch.kind === "chat" || ch.kind === "home") &&
    (v.mode === "home" || (v.mode === "edit" && v.profile?.id === b.id && !v.fleet.settings));
  const state = composerState(ch, b);
  if (member) {
    state.expected = composerState(seat, b).expected;
    state.room = v.room.id;
    state.groupRevision = v.room.revision;
    state.origin = v.cid;
  }
  const name =
    v.modelLists?.get(ch.agent)?.rows.find((r) => ch.model ? r.id === ch.model : r.isDefault)?.label || ch.model || "モデル";
  const level = resolvedEffort(ch.agent, v.modelLists?.get(ch.agent)?.rows || [], ch.model, state.effort);
  const model = [name, level && effortName(level)].filter(Boolean).join(" · ");
  const mode = composerPermission(ch, b);
  const options = permissionChoices(
    ch.agent,
    v.agentOptions?.find((a) => a.agent === ch.agent)?.readOnly !== false,
  );
  const label = options.find(([key]) => key === mode)?.[1] || "ボットの設定";
  const glyph = mode === "ask" ? "ask" : mode === "read" ? "look" : "shield";
  const rights = icon(glyph, 15);
  const summary =
    agentName(ch.agent) + " · " + model + (["priority", "fast"].includes(state.serviceTier) ? " · Fast" : "");
  if (!canEdit) {
    foot
      .child(rights.tooltip("権限　" + label))
      .child(fill())
      .child(clip(summary).tooltip(summary));
    return;
  }
  const allowed = () => {
    if (ch.running || ch.queued || v.composerSetup?.saving || v.controlQueue?.saving) {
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
  const { compact, more } = composerLayout(v.chatWidth, !!member, false);
  const perm = button("composer-access", rights, () => {
    v.composerMore = false;
    if (!allowed()) return;
    v.composerPermissions = !v.composerPermissions;
    v.editorFocus.focus();
  })
    .tooltip("この会話の権限　" + label)
    .accessibility_label("権限 " + label);
  const triggerAccess = more
    ? button("composer-more", "···", () => {
        v.composerMore = !v.composerMore;
        v.editorFocus.focus();
      }).px(6).tooltip("その他の操作").accessibility_label("その他の操作")
    : perm;
  const picker = Popup.new("permission-choice", triggerAccess).anchor("bottom_left");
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
        key === b.permission || key === "read" || b.permission === "full-access" || (key === "ask" && b.permission !== "read");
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
  } else if (more && v.composerMore) {
    picker.content(
      col(0).id("composer-more-options").p(3).bg(t.surface).rounded(9).shadow_lg()
        .border_1().border_color(t.border).child(perm)
        .on_mouse_down_out((e, c) => {
          if (e.button === "left") {
            v.composerMore = false;
            c.notify();
          }
        }),
    );
  }
  const trigger = button(
    "composer-model",
    compact
      ? agentIcon(ch.agent, 15)
      : row(5)
          .min_w(0)
          .child(agentIcon(ch.agent, 14))
          .child(clip(name))
          .when(!!level, (el) => el.child(small(effortName(level), t.foreground).flex_none()))
          .child(small("⌄")),
    (c) => {
      if (!allowed()) return;
      v.inputs.composerModel.set_value(ch.model || "");
      openModels(v, "composerModel", c);
    },
  )
    .py(4)
    .min_w(0)
    .accessibility_label(summary)
    .tooltip(summary + "　" + (ch.kind === "home" ? "ボットの既定にも反映" : "この会話のみ"));
  const modelMenu = Popup.new("composer-choice", trigger)
    .anchor("bottom_right")
    .max_w(compact ? 35 : Math.max(68, Math.min(315, v.chatWidth - (member ? 304 : 172))))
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
