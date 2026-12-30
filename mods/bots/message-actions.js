import { Popup } from "gpui-base";
import { button, card, clip, icon, row, small, theme } from "./ui.js";
import { stamp } from "./model.js";
import { agentName } from "./launch-options.js";
import { excerpt } from "./reply.js";

export function replyPreview(name, text) {
  return row(5)
    .min_w(0)
    .child(icon("reply", 14))
    .child(small((name || "自分") + " に返信中"))
    .child(clip(text.replace(/\s+/g, " ")).flex_1());
}

export function messageActions(v, group, m, actor, name, latest, top) {
  const owner = m.role === "owner";
  const focus = v.postFocus.get(m.id);
  const active = focus?.is_focused() || v.messageHover === m.id || v.messageMenu === m.id;
  const waiting = ["queued", "running"].includes(m.delivery);
  const text = owner ? m.body.trimEnd() :
    m.turnId && v.fullTurn?.operation === m.turnId ? v.fullTurn.body : m.body;
  const actions = [];
  const chat = v.cid;
  const draft = v.drafts.key;
  const valid = () => v.cid === chat && v.drafts.key === draft;
  const canChange =
    !v.room &&
    !v.chat.closed &&
    !v.chat.running &&
    !v.chat.queued &&
    !v.page &&
    ["home", "chat"].includes(v.chat.kind) &&
    !m.item &&
    !m.purpose &&
    !waiting &&
    m.delivery !== "failed";
  if (text) actions.push(["copy", "メッセージをコピー", (c) => c.write_to_clipboard(text)]);
  if (draft && !waiting && !v.chat.closed && text.trim()) {
    actions.push([
      "reply",
      "返信",
      () => {
        if (!valid()) return;
        v.drafts.update({
          reply: {
            name: owner ? "" : v.room ? name : agentName(m.at_turn?.agent || actor?.agent || v.chat.agent),
            text: excerpt(text),
            id: m.id,
            bot: v.room && !owner ? actor?.bot : undefined,
            revision: v.room?.revision,
          },
        });
        v.inputs.message.focus();
      },
    ]);
  }
  if (canChange && !owner)
    actions.push([
      "fork",
      "ここから分岐",
      (c) =>
        v.request(c, "chat.fork", { chat, id: m.id }, (r, cx) => {
          if (valid()) v.select(cx, r.chat);
        }),
    ]);
  if (!owner) actions.push(["up", "メッセージの先頭へ", top]);
  if (canChange && owner && (!m.attachments || m.attachments === "[]" || !m.attachments.length)) {
    actions.push([
      "rewind",
      "ここに巻き戻す",
      () => {
        const last = v.data.messages.at(-1)?.id;
        v.confirm = {
          message: "この発言以降を閉じた会話に移し、発言を入力欄に戻します。ファイルの変更は残ります。",
          yes: "ここに巻き戻す",
          save: (c) => {
            if (!valid()) return;
            v.request(c, "chat.rewind", { chat, id: m.id, last }, (r) => {
              if (!valid()) return;
              const input = v.inputs.message;
              input.set_value([r.draft.trimEnd(), input.value()].filter(Boolean).join("\n"));
              v.saveDraft();
              input.focus();
            });
          },
        };
      },
    ]);
  }
  group
    .id("actions-" + m.id)
    .when(!!focus, (el) =>
      el
        .track_focus(focus)
        .tab_index(0)
        .on_key_down((e, c) => {
          if (!["enter", "space", "up", "down"].includes(e.keystroke)) return;
          if (e.keystroke === "enter" || e.keystroke === "space") {
            if (v.messageMenu === m.id) {
              v.messageMenu = null;
              actions[v.postAction || 0]?.[2](c);
            } else {
              v.messageMenu = m.id;
              v.postAction = 0;
            }
          } else {
            if (v.messageMenu !== m.id) return;
            v.postAction =
              ((v.postAction || 0) + (e.keystroke === "up" ? -1 : 1) + actions.length) % actions.length;
          }
          c.stop_propagation();
          c.notify();
        }),
    )
    .on_hover((hover, c) => {
      if (hover) v.messageHover = m.id;
      else if (v.messageHover === m.id) v.messageHover = null;
      c.notify();
    })
    .on_mouse_down("right", (_, c) => {
      v.messageMenu = m.id;
      v.postAction = null;
      focus?.focus();
      c.stop_propagation();
      c.notify();
    });
  const line = row(2).h(24).flex_none();
  const menu = card()
    .id("menu-" + m.id)
    .p(5)
    .gap(1)
    .w(213)
    .on_mouse_down_out((_, c) => {
      v.messageMenu = null;
      c.notify();
    });
  const time = () => line.child(small(stamp(m.created)).px(4));
  for (const [key, label, action] of actions) {
    if (key === "rewind" && active) time();
    const run = (c) => {
      v.messageMenu = null;
      action(c);
    };
    if (active || latest)
      line.child(
        button(key + "-" + m.id, icon(key, 15), run)
          .p(4)
          .text_color(theme().muted)
          .tooltip(label),
      );
    if (v.messageMenu === m.id)
      menu.child(
        button(
          "menu-" + key + "-" + m.id,
          row().child(icon(key)).child(label),
          run,
          actions[v.postAction]?.[0] === key ? "selected" : "quiet",
        ),
      );
  }
  if (active && actions.at(-1)?.[0] !== "rewind") time();
  if (owner && (waiting || m.delivery === "failed"))
    line.child(
      small({ running: "実行中", queued: "送信待ち", failed: m.manual_stop ? "停止" : "失敗" }[m.delivery]),
    );
  const popup = Popup.new("post-menu-" + m.id, line).anchor(owner ? "bottom_right" : "bottom_left");
  group.child(v.messageMenu === m.id ? popup.content(menu) : popup);
}
