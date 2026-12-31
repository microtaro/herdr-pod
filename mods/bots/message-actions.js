import { afterComposition } from "./compose-edit.js";
import { openFind } from "./transcript-reader.js";
import { requestRewind, rewindTarget } from "./chat-rewind.js";
import { Popup } from "gpui-base";
import { settings } from "herdr";
import { button, card, clip, icon, row, small, theme } from "./ui.js";
import { stamp } from "./model.js";
import { agentName } from "./launch-options.js";
import { replyActions, firstQuoteLine } from "./reply.js";
import { groupMembers } from "./groups.js";
import { groupTurnScope } from "./group-turn-state.js";
import { codeForSelection, copyResponse, quoteSelection, showMessageActions } from "./transcript-actions.js";

export function replyPreview(name, text, sent = false) {
  return row(5)
    .min_w(0)
    .child(icon("reply", 14))
    .child(small((name || "自分") + (sent ? " に返信済み" : " に返信中")))
    .child(clip(firstQuoteLine(text)).flex_1().tooltip(text));
}

export function selectMessageText(v, m, selected, body, cx) {
  if (!selected?.text) {
    if (v.messageSelection?.id === m.id) v.messageSelection = null;
  } else {
    v.messageSelection = { ...selected, body, id: m.id, chat: v.cid, scope: v.sidebarScope };
    if (selected.position && settings().copy_on_select !== false) {
      try { cx.write_to_clipboard(selected.text); } catch {}
    }
  }
  cx.notify();
}

export function messageActions(v, group, m, actor, name, latest, top) {
  const owner = m.role === "owner";
  const focus = v.postFocus.get(m.id);
  const active = focus?.is_focused() || v.messageHover === m.id || v.messageMenu === m.id;
  const waiting = ["queued", "running", "held"].includes(m.delivery);
  const text = owner ? m.body.trimEnd() :
    copyResponse((v.room && m.expandable && m.turnId ? v.groupTurns.get(groupTurnScope(v), m)?.body : undefined) ?? m.body);
  const actions = [];
  const chat = v.cid;
  const draft = v.drafts.key;
  const scope = v.sidebarScope;
  const origin = { expectedRoot: v.data.root, expectedEnvironment: v.data.environmentId };
  const current = () => !v.closed && v.active && v.cid === chat && v.sidebarScope === scope;
  const valid = () => current() && v.drafts.key === draft;
  const canCompose = () => valid() && v.canUseComposer();
  const textSelected = v.messageSelection?.id === m.id &&
    v.messageSelection.chat === chat && v.messageSelection.scope === scope ? v.messageSelection : null;
  const canChange =
    !v.room &&
    !v.offline &&
    !v.bot?.paused &&
    !v.chat.closed &&
    !v.chat.running &&
    !v.chat.queued &&
    ["home", "chat"].includes(v.chat.kind) &&
    !m.item &&
    !m.purpose &&
    !m.source &&
    !waiting &&
    m.delivery !== "failed" &&
    m.id > (v.chat.launch || 0);
  const copy = (c, value) => {
    try { c.write_to_clipboard(value); } catch { return; }
    const flash = { scope, chat, id: m.id };
    v.copiedMessage = flash;
    c.spawn(async (cx) => {
      await cx.sleep(1500);
      if (!v.closed && v.copiedMessage === flash) {
        v.copiedMessage = null;
        cx.notify();
      }
    });
  };
  const copied = v.copiedMessage?.id === m.id && v.copiedMessage.chat === chat && v.copiedMessage.scope === scope;
  if (text) actions.push(["copy", copied ? "コピーしました" : "メッセージをコピー", (c) => copy(c, text)]);
  actions.push(...replyActions(v, m, actor, name, text, waiting, canCompose, groupMembers, agentName));
  const offer = v.data.forkAvailability;
  const offerCurrent = offer?.chat === chat;
  const forkReady = offerCurrent && offer.allowed === true && offer.workingDirectory;
  if (canChange && !owner && !!v.chat.cwd &&
      (!offerCurrent || (offer.allowed !== false && offer.workingDirectory)))
    actions.push([
      "fork",
      forkReady ? "この返答のターン末尾まで含めて分岐" : "分岐の可否を確認できません",
      (c) => {
        if (forkReady && valid()) v.requestOpenChat(c, "chat.fork", { chat, id: m.id, ...origin }, {
          valid,
          onResult: (result) => {
            if (result.activeRuns?.length) {
              v.branchNotices ??= new Map();
              v.branchNotices.set(result.chat, { scope, source: chat, runs: result.activeRuns });
            }
          },
        });
      },
      !forkReady,
    ]);
  if (!owner) actions.push(["up", "メッセージの先頭へ", top]);
  const disabledReason = rewindTarget(v,m);
  if (disabledReason !== undefined && !(offerCurrent && offer.allowed===false))
    actions.push(["rewind", disabledReason || "ここに巻き戻す", (c)=>requestRewind(v,c,m), !!disabledReason]);
  const menuActions = textSelected ? [
    ["selection-copy", "選択範囲をコピー", (c) => copy(c, textSelected.text)],
  ] : [];
  if (textSelected && canCompose()) menuActions.push(["quote-selection", "チャットに追加", () => afterComposition(v,()=>{
    if (!canCompose()) return;
    const input = v.inputs.message;
    const before = input.value().trimEnd();
    input.set_value((before ? before + "\n\n" : "") + quoteSelection(textSelected.text));
    const end = input.value().length;
    input.set_selected_range({ start: end, end });
    v.saveDraft();
    input.focus();
  })]);
  const code = textSelected && codeForSelection(textSelected.body, textSelected.range);
  if (code) menuActions.push(["copy-code", "コードをコピー", (c) => copy(c, code)]);
  if (textSelected && /^https?:\/\/[^\s]+$/i.test(textSelected.text)) {
    menuActions.push(["link-external", "リンクを開く", (c) => c.open_url(textSelected.text)]);
    menuActions.push(["copy-url", "URLをコピー", (c) => copy(c, textSelected.text)]);
  }
  menuActions.push(...actions.filter((entry) => !entry[3]));
  if (v.reader) menuActions.push(["search","チャット内を検索",(c)=>openFind(v,c)]);
  group
    .id("actions-" + m.id)
    .when(!!focus, (el) =>
      el
        .track_focus(focus)
        .tab_index(0)
        .on_key_down((e, c) => {
          if (!menuActions.length || !["enter", "space", "up", "down"].includes(e.keystroke)) return;
          if (e.keystroke === "enter" || e.keystroke === "space") {
            if (v.messageMenu === m.id) {
              v.messageMenu = null;
              menuActions[v.postAction || 0]?.[2](c);
            } else {
              v.messageMenu = m.id;
              v.postAction = 0;
            }
          } else {
            if (v.messageMenu !== m.id) return;
            v.postAction =
              ((v.postAction || 0) + (e.keystroke === "up" ? -1 : 1) + menuActions.length) % menuActions.length;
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
      if (!menuActions.length) return;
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
  const run = (action) => (c) => {
    v.messageMenu = null;
    action(c);
  };
  for (const [key, label, action, disabled] of actions) {
    if (key === "rewind" && active) time();
    const fork = v.forkingPost;
    const forking = fork?.chat === chat && fork?.scope === scope && fork?.id === m.id;
    if (showMessageActions({ active, latest, owner, forking, copied: key === "copy" && copied }))
      line.child(
        button(key + "-" + m.id, key === "copy" && copied ? "✓" : key === "mention" ? "@" : icon(key, 15), run(action))
          .p(4)
          .text_color(theme().muted)
          .when(!!disabled, (el) => el.opacity(0.5).cursor_default())
          .tooltip(label),
      );
  }
  if (v.messageMenu === m.id)
    for (const [key, label, action] of menuActions)
      menu.child(
        button(
          "menu-" + key + "-" + m.id,
          row().child(key === "mention" ? "@" : icon(key.includes("copy") ? "copy" :
            key === "quote-selection" ? "reply" : key === "link-external" ? "open" : key)).child(label),
          run(action),
          menuActions[v.postAction]?.[0] === key ? "selected" : "quiet",
        ),
      );
  if (active && actions.at(-1)?.[0] !== "rewind") time();
  if (owner && (waiting || m.delivery === "failed"))
    line.child(
      small({ running: "実行中", queued: "送信待ち", held: "送信保留", failed: m.manual_stop ? "停止" : "失敗" }[m.delivery]),
    );
  const popup = Popup.new("post-menu-" + m.id, line).anchor(owner ? "bottom_right" : "bottom_left");
  group.child(v.messageMenu === m.id ? popup.content(menu) : popup);
}
