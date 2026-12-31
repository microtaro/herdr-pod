import { div, image, svg } from "gpui-kit";
import { h_flex, v_flex, Input, Textarea } from "gpui-base";
import { outfits } from "./outfits.js";
import { theme as appTheme } from "herdr";

// Herdr supplies hex colors to gpui-kit, whose declarations require the leading #.
export const theme = () => /** @type {Record<string, `#${string}`>} */ (appTheme());

export const col = (gap = 8) => v_flex().min_w(0).min_h(0).gap(gap);
export const row = (gap = 6) => h_flex().min_w(0).items_center().gap(gap);
export const fill = () => div().flex_1();
export const icon = (name, size = 15) =>
  svg("mods/bots/icons/" + name + ".svg")
    .size(size)
    .flex_none();
// Program icons live in the desktop application's home, outside the mod.
export function agentIcon(agent, size = 16) {
  const key =
    { agy: "antigravity", opencode2: "opencode", dsh: "dsh-tui", "qoder-cn": "qoder" }[agent] || agent;
  const color = ["claude", "codex", "antigravity", "kimi", "kiro"].includes(key);
  if (
    !color &&
    ![
      "pi",
      "copilot",
      "hermes",
      "opencode",
      "grok",
      "cursor",
      "dsh-tui",
      "qoder",
      "gemini",
      "muse",
      "goose",
      "omp",
    ].includes(key)
  )
    return icon("agent", size);
  const path = "icons/" + key + ".svg";
  return color ? image(path).w(size).h(size).flex_none() : svg(path).size(size).flex_none();
}
export const line = () => div().h(1).flex_none().bg(theme().border);
export const title = (s) => div().font_semibold().text_size(15).child(s);
export const clip = (s) => div().flex_1().min_w(0).truncate().child(s);
export const small = (s, color = theme().muted) => div().text_size(12).text_color(color).child(String(s));
export const scroll = (id) => col().id(id).flex_1().overflow_y_scrollbar();
export function avatar(bot, sz = 26) {
  const tile = div()
    .size(sz)
    .flex_none()
    .rounded(Math.round(sz * 0.28))
    .bg(bot.color)
    .overflow_hidden();
  if (bot.emoji) return tile.flex().items_center().justify_center().child(bot.emoji);
  if (bot.portrait) {
    let ratio = 1;
    try {
      const stored = Number(localStorage.getItem("bots.portraitAspect." + bot.portrait));
      if (Number.isFinite(stored) && stored > 0 && stored <= 4096 && stored >= 1 / 4096) ratio = stored;
    } catch {}
    const width = Math.max(sz, sz * ratio), height = Math.max(sz, sz / ratio);
    return tile.relative().child(image("mods/bots/portraits/" + bot.portrait)
      .absolute().left((sz - width) / 2).top((sz - height) / 2).w(width).h(height));
  }
  const sheet = outfits[bot.outfit],
    layer = sheet?.layers?.[bot.face];
  function sprite([x, y, w, h], at) {
    const [left, top, width, height] = at.map((n) => (sz * n) / 128);
    const sx = width / w,
      sy = height / h;
    return div()
      .absolute()
      .left(left)
      .top(top)
      .w(width)
      .h(height)
      .overflow_hidden()
      .child(
        image("mods/bots/outfits/" + bot.outfit + ".webp")
          .absolute()
          .left(-x * sx)
          .top(-y * sy)
          .w(sheet.sheet[0] * sx)
          .h(sheet.sheet[1] * sy),
      );
  }
  tile.child(
    layer?.faceRect
      ? sprite(layer.faceRect, [0, 0, 128, 128])
      : image("mods/bots/faces/" + bot.face + ".webp")
          .w(sz)
          .h(sz),
  );
  if (layer) tile.child(sprite(layer.rect, layer.at));
  return tile;
}
export const field = (state, count = 1) =>
  (count > 1 ? Textarea : Input)
    .new(state)
    .h(count * 21 + 14)
    .px(10)
    .rounded(8)
    .border_1()
    .border_color(theme().input)
    .bg(theme().background)
    .text_color(theme().foreground)
    .text_size(13);
export const form = (name, input, count = 1) =>
  col(4).flex_none().child(small(name)).child(field(input, count));
export function button(id, content, action, kind = "quiet", receiveClickEvent = false) {
  const t = theme();
  const strong = kind === "primary";
  return row()
    .id(id)
    .px(8)
    .py(6)
    .rounded(7)
    .cursor_pointer()
    .flex_none()
    .text_color(strong ? t.solid_foreground : kind === "warn" ? t.blocked : t.foreground)
    .when(kind !== "quiet", (el) => el.bg(strong ? t.solid : kind === "selected" ? t.selected : t.raised))
    .hover((s) => (strong ? s.opacity(0.86) : s.bg(t.hover)))
    .on_click((event, cx) => {
      if (receiveClickEvent) action(cx, event);
      else action(cx);
      cx.notify();
    })
    .child(content);
}
export const card = () =>
  col().flex_none().p(12).bg(theme().surface).rounded(10).border_1().border_color(theme().border);
export const badge = (s, color) => small(s, color).px(6).py(2).rounded(5).bg(theme().raised);
export const bar = () => row().h(42).px(12).flex_none().border_b_1().border_color(theme().border);
export function statusColor(state) {
  const t = theme();
  return (
    {
      working: t.working,
      needs_you: t.blocked,
      done: t.done,
      idle: t.done,
      quota: t.blocked,
      failed: t.blocked,
      missing: t.blocked,
    }[state] || t.dim
  );
}
