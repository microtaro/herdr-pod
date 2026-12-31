import { shared, setShared } from "herdr";
import { groupMembers } from "./groups.js";
import {
  mentionChoices,
  mentionToken,
  groupAudience,
  completionEdit,
  recentPick,
  mentionKey,
} from "./mentions.js";
import { row, col, button, small, clip, title, theme, avatar, icon } from "./ui.js";

export function groupStart(v, body) {
  const bots = groupMembers(v),
    input = v.inputs.message;
  const titleBlock = col(14)
    .items_center()
    .pt(v.height < 435 ? 5 : 32)
    .child(title(v.parentRoom.name))
    .child(
      small("このグループとの会話を始めましょう。@名前 または @everyone でボットをメンションできます。"),
    );
  if (!input.value() && (v.scroll?.viewport_size?.().height || v.height) >= 384) {
    const candidates = row(8).justify_center().flex_wrap();
    for (const b of bots.slice(0, 4)) {
      const insert = mentionToken(b.name);
      if (groupAudience(insert, v.room.mode, bots).bot?.id !== b.id) continue;
      candidates.child(
        button(
          "mention-" + b.id,
          row(3)
            .child(avatar(b, 18))
            .child(clip("@" + b.name).max_w(176)),
          () => {
            if (!input.value()) {
              input.set_value(insert);
              v.saveDraft();
              input.set_selected_range({ start: insert.length, end: insert.length });
            }
            input.focus();
          },
        )
          .border_1()
          .border_color(theme().border),
      );
    }
    titleBlock.child(candidates);
  }
  body.child(titleBlock);
}

function recent() {
  const data = shared("bots.recentMentions");
  return Array.isArray(data) ? data.filter((k) => typeof k === "string").slice(0, 5) : [];
}

export function activeMention(v) {
  if (
    !v.room ||
    v.mode !== "home" ||
    v.openModels ||
    v.composerPermissions ||
    v.replyPopup ||
    v.threadMenu ||
    v.confirm
  )
    return null;
  const input = v.inputs.message;
  const text = input.value();
  if (!text.includes("@") || v.ignoreMention === text) return null;
  const { start, end } = input.selected_range();
  if (start !== end) return null;
  return mentionChoices(text, start, groupMembers(v), recent());
}

export function rememberMention(v, choice) {
  v.shownMention = choice && { ...choice, text: v.inputs.message.value(), index: v.mentionIndex || 0 };
}

export function mentionChanged(v, input) {
  v.pendingMention = completionEdit(v.shownMention, input.value(), input.selected_range());
  v.shownMention = null;
}

export function mentionKeyUp(v, key) {
  const input = v.inputs.message;
  const pending = v.pendingMention;
  v.pendingMention = null;
  if (
    v.mode !== "home" ||
    !v.room ||
    v.confirm ||
    v.openModels ||
    v.replyPopup ||
    v.threadMenu ||
    v.composerPermissions
  )
    return false;
  if (
    pending &&
    key === pending.key &&
    pending.next === input.value() &&
    pending.end === input.selected_range().start
  ) {
    selectMention(v, pending.index, { ...pending, at: pending.end });
    return true;
  }
  const choice = v.shownMention;
  if (!choice || choice.text !== input.value()) return false;
  if (key === "escape") v.ignoreMention = input.value();
  else if (key === "up" || key === "down") {
    const n = choice.options.length;
    input.set_selected_range({ start: choice.at, end: choice.at });
    v.mentionIndex = (choice.index + n + (key === "up" ? -1 : 1)) % n;
    const headers = choice.recentCount ? (v.mentionIndex < choice.recentCount ? 1 : 2) : 0;
    v.mentionScroll.scroll_to_item(v.mentionIndex + headers);
  } else if (key === "tab" || key === "enter") selectMention(v);
  else return false;
  return true;
}

export function selectMention(v, index = v.mentionIndex || 0, choice = activeMention(v)) {
  if (!choice) return;
  const member = choice.options[index % choice.options.length];
  if (!member || (member.id && !groupMembers(v).some((b) => b.id === member.id && b.name === member.name)))
    return;
  const input = v.inputs.message;
  v.shownMention = v.pendingMention = null;
  const value = mentionToken(member.name);
  input.set_selected_range({ start: choice.from, end: choice.at });
  input.replace(value);
  v.saveDraft();
  setShared("bots.recentMentions", recentPick(recent(), mentionKey(member)));
  input.focus();
  v.mentionIndex = 0;
}

export function mentionMenu(v, composer) {
  const pick = activeMention(v);
  if (!pick) return;
  const block = col(2)
    .p(5)
    .id("select-mention")
    .max_h(Math.max(65, Math.min(194, v.height - 240)))
    .overflow_y_scrollbar()
    .track_scroll(v.mentionScroll)
    .rounded(10)
    .bg(theme().surface)
    .border_1()
    .border_color(theme().border)
    .shadow_lg()
    .on_mouse_down_out((e, c) => {
      if (e.button === "left") {
        v.ignoreMention = v.inputs.message.value();
        c.notify();
      }
    });
  pick.options.forEach((b, i) => {
    if (pick.recentCount && (i === 0 || i === pick.recentCount))
      block.child(
        small(i === 0 ? "最近" : "BOTS")
          .px(7)
          .py(3),
      );
    const content = row(7)
      .flex_1()
      .child(b.id ? avatar(b, 18) : icon("people", 18))
      .child(clip(b.name));
    block.child(
      button(
        "at-" + (b.id || "everyone"),
        content,
        () => selectMention(v, i),
        i === (v.mentionIndex || 0) % pick.options.length ? "selected" : "quiet",
      ),
    );
  });
  composer.relative().child(col(0).absolute().left(14).right(14).bottom_full().pb(4).child(block));
}
