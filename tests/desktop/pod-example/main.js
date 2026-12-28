// A standalone Herdr mod. No imports from Bots, network access or credentials.
import { View, div } from "gpui-kit";
import { v_flex } from "gpui-base";
import { shared, setShared, closeOverlay, props, theme } from "herdr";

const key = "herdr-pod.connectors.v1";
const provider = { mod: "pod-example", name: "Pod Example", description: "外部通信なしで連携の追加と解除を試せます。" };

function action(id, text, fn) {
  return div().id(id).rounded(6).p(8).cursor_pointer().bg(theme().raised)
    .hover((el) => el.bg(theme().hover)).on_click(fn).child(text);
}

export default class Example extends View {
  render() {
    const { pod, overlay } = props() || {};
    const close = () => closeOverlay(overlay);
    const box = v_flex().size_full().p(16).gap(12).bg(theme().surface).text_color(theme().foreground)
      .child(div().font_semibold().child(provider.name));
    if (!pod) {
      const entries = () => Array.isArray(shared(key)) ? shared(key) : [];
      const active = entries().some((p) => p?.mod === provider.mod);
      box.child("登録すると、ボットの「連携を追加」に候補が表示されます。")
        .child(action("register", active ? "候補から外す" : "候補に登録", () => {
          const others = entries().filter((p) => p?.mod !== provider.mod);
          setShared(key, active ? others : [...others, provider]);
          close();
        }));
    } else if (pod.version === 1) {
      box.child(pod.host.name + "  ·  " + pod.botName);
      if (pod.action === "add") {
        for (const name of ["A", "B"]) box.child(action(name, "サンプル " + name + " を選ぶ", () => {
          setShared(pod.reply, { externalId: "demo-" + name, label: "サンプル " + name });
          close();
        }));
      } else if (pod.action === "manage") {
        box.child(pod.link.label).child("イベント名　pod-example.ready")
          .child("接続 ID　" + pod.link.id);
      }
    }
    return box.child(action("close", "閉じる", close));
  }
}
