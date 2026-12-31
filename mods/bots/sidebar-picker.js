import { InputState, ScrollHandle } from "gpui-base";
import { closeOverlay, setShared } from "herdr";
import { sidebarPaletteResult } from "./sidebar.js";
import { button, clip, col, field, row, scroll, small, theme } from "./ui.js";

export class SidebarPicker {
  constructor({ rows, owner, ref }, overlay, cx) {
    this.rows = rows;
    this.ticket = { owner, ref };
    this.overlay = overlay;
    this.index = 0;
    this.input = InputState.new({ placeholder: "ボットまたはグループを検索…" });
    this.scroll = ScrollHandle.new();
    this.input.on("change", (_, c) => {
      this.index = 0;
      this.scroll.scroll_to_item(0);
      c.notify();
    });
    this.input.on("submit", (_, c) => this.choose(this.matches()[this.index], c));
    cx.spawn(async (c) => {
      await c.sleep(0);
      if (!this.closed) this.input.focus();
    });
  }

  matches() {
    const words = this.input.value().trim().toLocaleLowerCase().split(/\s+/);
    return this.rows.filter((item) => words.every((word) =>
      (item.name + " " + item.host).toLocaleLowerCase().includes(word)));
  }

  choose(item) {
    if (!item || this.closed || this.chosen) return;
    this.chosen = true;
    setShared(sidebarPaletteResult, { ...this.ticket, key: item.key, source: item.source, at: Date.now() });
    closeOverlay(this.overlay);
  }

  close() {
    this.closed = true;
    this.input.release();
    this.scroll.release();
  }

  render() {
    const matches = this.matches();
    const t = theme();
    return col(6).size_full().p(12).bg(t.surface)
      .on_key_down((e, c) => {
        if (!matches.length || !["up", "down"].includes(e.keystroke)) return;
        c.stop_propagation();
        this.index = (this.index + (e.keystroke === "up" ? -1 : 1) + matches.length) % matches.length;
        this.scroll.scroll_to_item(this.index);
        c.notify();
      })
      .child(field(this.input).flex_none())
      .child(scroll("sidebar-picker").track_scroll(this.scroll)
        .children(matches.map((item, i) => button(item.key, row(5).flex_1()
          .child(clip(item.name).flex_1())
          .child(small((item.kind === "room" ? "グループ · " : "") + item.host)),
        () => this.choose(item), i === this.index ? "selected" : "quiet")))
        .when(!matches.length, (list) => list.child(small("一致する項目がありません。"))));
  }
}
