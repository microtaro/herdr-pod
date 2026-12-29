import { Popup } from "gpui-base";
import { shared, setShared } from "herdr";
import { button, col, row, icon, small, clip, fill, line, theme } from "./ui.js";
import { chatAppearance } from "./chat-appearance.js";

const key = "bots.chat.appearance";

export function appearance() {
  return chatAppearance(shared(key));
}

function update(v, next) {
  try {
    setShared(key, chatAppearance(next));
  } catch {
    v.error = "この端末にチャットの表示設定を保存できません。";
  }
}

export function resizeChat(v, step) {
  const current = appearance();
  const size = step === 0 ? 13 : current.size + step;
  if (size !== current.size && size >= 12 && size <= 28) update(v, { ...current, size });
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
    .w(286)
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
  for (const [name, step, label, hint, disabled] of [
    ["up", 1, "＋  フォントサイズを大きくする", "Ctrl+=", current.size >= 28],
    ["down", -1, "−  フォントサイズを小さくする", "Ctrl+-", current.size <= 12],
    ["reset", 0, "↶  リセット", "Ctrl+0", current.size === 13],
  ]) {
    const item = row(3).flex_1().child(clip(label)).child(small(hint));
    menu.child(
      button("chat-size-" + name, item, () => resizeChat(v, step))
        .py(4)
        .opacity(disabled ? 0.4 : 1),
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
        update(v, { ...current, width });
        v.showAppearance = false;
      }).py(4),
    );
  }
  return popup.content(menu);
}
