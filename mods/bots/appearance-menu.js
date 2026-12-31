import { shortcut, shortcutLabel } from "./composer-input.js";
import { openFind } from "./transcript-reader.js";
import { Popup } from "gpui-base";
import { shared, setShared, settings, props, run, panes } from "herdr";
import { button, col, row, icon, small, clip, fill, line, theme } from "./ui.js";
import { splitChat, closeTab, tabStyles } from "./chat-tabs.js";
import { orderedTabs } from "./chat-list.js";
import { chatAppearance, chatSizeKey } from "./chat-appearance.js";

const key = "bots.chat.appearance";

function sizeKey(v) {
  return chatSizeKey(props());
}

export function appearance(v) {
  const stored = chatAppearance(shared(key));
  const linked = shared("bots.chatMirrorTerminal") === true;
  const size = linked ? Math.round(Number(settings().font_size) || 13) :
    shared(sizeKey(v)) ?? shared("bots.chatSize") ?? stored.size;
  return { ...chatAppearance({ ...stored, size }), linked };
}

function update(v, name, value) {
  try {
    if (name === key && JSON.stringify(shared(key))===JSON.stringify(value)) return;
    if (shared(name) !== value) setShared(name,value);
  } catch {
    v.error = "この端末にチャットの表示設定を保存できません。";
  }
}

export function resizeChat(v, step) {
  const current = appearance(v);
  const size = step === 0 ? 13 : current.size + step;
  if (current.linked || size<12 || size>28) return;
  if (step===0 && sizeKey(v)==="bots.chatSize") {
    const { size:_, ...rest } = shared(key) || {};
    update(v,key,rest);
    update(v,sizeKey(v),null);
  } else update(v,sizeKey(v),size);
}

export function appearanceMenu(v, current) {
  const toggle = button("chat-appearance", icon("gear", 15), () => {
    v.showAppearance = !v.showAppearance;
    if (v.showAppearance) v.editorFocus.focus();
  })
    .tooltip("チャットの表示設定")
    .accessibility_label("チャットの表示設定")
    .px(5);
  const popup = Popup.new("chat-appearance-menu", toggle).anchor("top_right");
  if (!v.showAppearance) return popup;
  const t = theme();
  const menu = col(0)
    .id("chat-appearance-options")
    .w(286).max_h(Math.max(144, v.height - 65)).overflow_y_scrollbar()
    .p(6)
    .bg(t.surface)
    .rounded(10)
    .shadow_lg()
    .border_1()
    .border_color(t.border)
    .on_mouse_down_out((e, c) => {
      if (e.button === "left") {
        v.showAppearance = false;
        c.notify();
      }
    })
    .child(
      row()
        .px(9)
        .py(5)
        .child(small("テキストサイズ").font_semibold())
        .child(fill())
        .child(small(current.size + " px")),
    );
  menu.child(button("chat-terminal-size", (current.linked ? "☑ " : "☐ ") + "端末の文字サイズに合わせる",
    () => update(v, "bots.chatMirrorTerminal", !current.linked)));
  for (const [name, step, label, hint, disabled] of [
    ["up", 1, "＋  フォントサイズを大きくする", "Ctrl+=", current.size >= 28],
    ["down", -1, "−  フォントサイズを小さくする", "Ctrl+-", current.size <= 12],
    ["reset", 0, "↶  リセット", "Ctrl+0", current.size === 13],
  ]) {
    const item = row(3).flex_1().child(clip(label)).child(small(hint));
    menu.child(
      button("chat-size-" + name, item, () => resizeChat(v, step))
        .py(4)
        .opacity(disabled || current.linked ? 0.4 : 1),
    );
  }
  menu.child(line().my(6)).child(small("幅").px(9).py(4).font_semibold());
  for (const [width, name] of [
    ["standard", "標準"],
    ["wide", "広い"],
    ["full", "全幅"],
  ]) {
    const item = row(3)
      .child(small(current.width === width ? "●" : "", t.foreground).w(15))
      .child(name);
    menu.child(
      button("chat-width-" + width, item, () => {
        update(v, key, { ...(shared(key)||{}), width });
        v.showAppearance = false;
      }).py(4),
    );
  }
  if (v.chat && !v.room) {
    const chat = v.chat;
    menu.child(line());
    if (v.reader) menu.child(button("find-in-chat","チャット内を検索",(c)=>openFind(v,c)));
    if (["home","chat"].includes(chat.kind)) {
      menu.child(small("送信キー").px(8));
      for (const choice of ["enter","mod-enter","shift-enter"])
        menu.child(button("submit-"+choice,(shortcut()===choice?"●  ":"○  ")+shortcutLabel(choice),()=>{
          update(v,"bots.sendShortcut",choice);
          v.showAppearance=false;
          v.inputs.message.focus();
        }));
    }
    if (props()?.pane && !chat.closed) {
      for (const [dir,label] of [["right","右に分割"],["down","下に分割"]])
        menu.child(button("split-" + dir,label,() => { v.showAppearance = false; splitChat(v,dir); }));
    }
    for (const [label,id] of [["会話 ID",chat.id],["プロバイダーの ID",chat.session]]) {
      if (id) menu.child(button("copy-" + label,label + " をコピー",(cx) => {
        cx.write_to_clipboard(id);
        v.showAppearance = false;
      }));
    }
    const pane = props()?.chatPane && panes().find((p) => p.pane === props().pane);
    const canClosePane = () => pane && v.cid === chat.id && v.chat?.kind === "chat" &&
      !v.chat.closed && !tabStyles(v)[chat.id]?.pin && orderedTabs(v).length === 1 &&
      panes().some((p) => p.tab === pane.tab && p.pane !== pane.pane);
    if (canClosePane())
      menu.child(button("close-chat-pane","ペインを閉じる",() => {
        if (canClosePane()) run("pane.close",{pane:pane.pane});
      }));
    else if (chat.kind === "chat" && !chat.closed && !tabStyles(v)[chat.id]?.pin)
      menu.child(button("close-pane-tab","タブを閉じる",(cx) => { v.showAppearance = false; closeTab(v,cx,chat.id); }));
  }
  return popup.content(menu);
}
