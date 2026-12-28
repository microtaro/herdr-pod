// ./base is supplied by the local Herdr installation. Each list has one
// owner for its repository watches, machine state, menus and ordering.
import SheetSide from "./base/main.js";
import { SpaceList } from "./base/spaces.js";
import { AgentList } from "./base/agents.js";
import { div, svg } from "gpui-kit";
import { h_flex, ScrollHandle } from "gpui-base";
import { checking, layoutOptions, props, run, spaces } from "herdr";
import { counts, spaceLabel } from "./rows.js";
import { appearance } from "./display.js";

function mark(space, emoji, fill, letters) {
  const icon = h_flex().flex_none().items_center().justify_center();
  if (emoji) return icon.w(15).child(emoji);
  if (!letters) return icon.w(15).child(div().size(9).rounded(3).bg(fill));
  return icon.size(18).bg(fill).rounded(5).text_color("#ffffff").font_bold().text_size(11)
    .child([...space.name][0]?.toUpperCase() || "?");
}

function counter(t, { direction, count, ink, hint }) {
  return h_flex().flex_none().items_center().text_color(t[ink]).font_semibold().text_size(12)
    .tooltip(hint)
    .child(svg(`mods/pod-side/${direction}.svg`).size(12).flex_none())
    .child(String(count));
}

class PodSpaces extends SpaceList {
  rows(...args) {
    const options = appearance();
    this.height = options.compact ? options.height : 0;
    this.colors = options.colors;
    this.letters = layoutOptions().space_marks === "letter";
    return super.rows(...args);
  }

  row(data, t, fill, fromIndex, all) {
    if (!this.height) return super.row(data, t, fill, fromIndex, all);
    const { w: space, g: git, tree, i } = data;
    const { emoji, label } = spaceLabel(space.name);
    const row = h_flex().id("space-" + space.id).relative().items_center().flex_none()
      .h(tree ? Math.min(this.height, 28) : this.height).px(8).gap(8).rounded(6)
      .cursor_pointer().text_color(space.active ? t.foreground : t.muted);
    if (space.active) row.bg(t.selected);
    else row.hover(style => style.bg(t.hover));

    if (tree) row.pl(30).child(svg("mods/workspace-chrome/branch.svg").size(13).flex_none().text_color(t.dim));
    if (tree || space.name !== "~") row.child(mark(space, emoji, fill, this.letters));
    else row.child(div().w(15).flex_none());

    // Let long names and branch labels shrink. Counts stay next to the name.
    const text = h_flex().flex_1().min_w(0).items_center().gap(5);
    text.child(div().flex_initial().min_w(0).truncate().tooltip(space.name).child(label));
    for (const count of counts(git, this.colors)) text.child(counter(t, count));
    if (git) text.child(super.gitTail({ ...git, ahead: 0, behind: 0 }, tree, space.name, t)
      .justify_start().min_w(0));
    row.child(text);
    this.bindRow(row, space, t, i, fromIndex, all);
    return row;
  }

  bindRow(row, space, t, index, from, all) {
    const id = space.id;
    if (from >= 0 && this.over === id && from !== index) {
      const line = div().absolute().left(0).right(0).h(2).bg(t.accent);
      row.child(from < index ? line.bottom(0) : line.top(0));
    }
    if (this.pressed === id && this.over !== id) row.opacity(0.5);
    row.on_mouse_down("right", () => this.menu(space))
      .on_mouse_down("left", () => { this.pressed = this.over = id; })
      .on_mouse_move((_, cx) => {
        if (!this.pressed) return;
        const source = all.find(s => s.id === this.pressed);
        const target = source && source.machine === space.machine ? id : null;
        if (this.over === target) return;
        this.over = target;
        cx.notify();
      })
      .on_mouse_up("left", (_, cx) => {
        const moving = this.pressed;
        this.pressed = this.over = null;
        if (moving === id) run("space.select", { id });
        else if (moving) {
          const current = spaces();
          const source = current.find(s => s.id === moving);
          const position = current.findIndex(s => s.id === id);
          if (source && position >= 0 && source.machine === current[position].machine)
            run("space.move", { id: moving, index: position + 1 });
        }
        cx.notify();
      });
  }
}

class PodAgents extends AgentList {
  rows(...args) {
    const display = appearance();
    this.height = display.compact ? display.height : 0;
    return super.rows(...args);
  }

  row(...args) {
    const r = super.row(...args);
    return this.height ? r.h(this.height) : r;
  }

  subRow(...args) {
    const r = super.subRow(...args);
    return this.height ? r.h(Math.min(26, this.height)) : r;
  }
}

export default class PodSide extends SheetSide {
  init(options, cx) {
    if (checking()) {
      for (const [type, methods] of [
        [SheetSide, ["spaceList", "agentList"]],
        [SpaceList, ["rows", "gitTail", "menu"]],
        [AgentList, ["rows", "row", "subRow"]],
      ]) {
        if (methods.some(key => typeof type.prototype[key] !== "function"))
          throw new Error("This version of Herdr's sheet-side is incompatible with pod-side.");
      }
    }
    const part = props()?.part;
    if (part !== "spaces" && part !== "agents") return super.init(options, cx);
    this.part = part;
    if (part === "spaces") {
      this.spaces = new PodSpaces(cx, !checking());
      this.scroll = ScrollHandle.new();
    } else {
      this.agents = new PodAgents(cx, !checking());
    }
  }
}
