import { test } from "node:test";
import assert from "node:assert/strict";
import { sidebarChatContent, sidebarChatLabel, sidebarChatLine, sidebarRowAction, sidebarRowBody, sidebarRowDot,
  sidebarRowSlot } from "../../mods/bots/sidebar-row.js";

class Box {
  constructor({ name, width = 0, gap = 0 } = {}) {
    this.name = name;
    this.natural = width;
    this.spacing = gap;
    this.children = [];
    this.leftPadding = 0;
    this.rightPadding = 0;
  }

  child(element) { this.children.push(element); return this; }
  w(width) { this.width = width; return this; }
  size(width) { return this.w(width); }
  px(width) { this.leftPadding = this.rightPadding = width; return this; }
  pl(width) { this.leftPadding = width; return this; }
  gap(width) { this.spacing = width; return this; }
  w_full() { return this; }
  flex_1() { this.grows = true; return this; }
  flex_none() { this.grows = false; return this; }
  min_w(width) { this.minimum = width; return this; }
  max_w(width) { this.maximum = width; return this; }
  truncate() { this.truncated = true; return this; }
  overflow_hidden() { this.clipped = true; return this; }
  justify_center() { this.centered = true; return this; }
  rounded_full() { return this; }
  border_1() { this.hollow = true; return this; }
  border_color(color) { this.color = color; return this; }
  bg(color) { this.color = color; return this; }
}

function naturalWidth(box) {
  const width = box.width ?? (box.natural + box.leftPadding + box.rightPadding +
    Math.max(0, box.children.length - 1) * box.spacing + box.children.reduce((sum, child) => sum + naturalWidth(child), 0));
  return Math.min(width, box.maximum ?? Infinity);
}

function bounds(box, left, width, result = {}) {
  if (box.name) result[box.name] = { center: left + width / 2, left, right: left + width, width };
  if (!box.children.length) return result;
  const inner = width - box.spacing * (box.children.length - 1) - box.leftPadding - box.rightPadding;
  const spans = box.children.map((child) => child.grows ? child.minimum ?? 0 : naturalWidth(child));
  const reserved = spans.reduce((total, span) => total + span, 0);
  const shrinkable = box.children.reduce((total, child, i) => total +
    (child.grows === undefined ? spans[i] - (child.minimum ?? spans[i]) : 0), 0);
  const growCount = box.children.filter((child) => child.grows).length;
  const growBy = Math.max(0, inner - reserved) / Math.max(1, growCount);
  const shrinkBy = shrinkable ? Math.min(1, Math.max(0, reserved - inner) / shrinkable) : 0;
  let offset = left + box.leftPadding;
  if (box.centered && !growCount) offset += (inner - reserved) / 2;
  box.children.forEach((child, index) => {
    let span = spans[index];
    if (child.grows) span += growBy;
    if (child.grows === undefined) span -= shrinkBy * (span - (child.minimum ?? span));
    bounds(child, offset, span, result);
    offset += span + box.spacing;
  });
  return result;
}

const box = (name, width, gap) => new Box({ name, width, gap });
const textWidth = (text) => Array.from(text).reduce((total, char) => total + (char.codePointAt(0) > 127 ? 14 : 7), 0);

test("Bot status, fold, and new-chat columns stay aligned across names, states and layouts", () => {
  const rows = [
    { name: "A", state: "", color: "idle", fold: "›" },
    { name: "A much longer ASCII bot name for regression", state: "作業中", color: "working", fold: "⌄" },
    { name: "長い日本語のボット名にも状態欄が必要です", state: "要対応", color: "blocked", muted: true, fold: "›" },
    { name: "🌻受付🤖絵文字付きの長い名前", state: "接続を確認", color: "offline", muted: true, fold: "⌄" },
    { name: "Short 🐬", state: "実行失敗", color: "failed", fold: "⌄" },
  ];
  for (const [width, compact] of [[160, true], [210, true], [210, false], [260, false]]) {
    const padding = compact ? 5 : 8;
    for (const [index, { name, state, color, muted, fold }] of rows.entries()) {
      const home = index < rows.length - 1;
      const natural = compact ? textWidth(name + state) : Math.max(textWidth(name), textWidth(state));
      const title = box("title", natural + (compact ? 26 : 34));
      const status = sidebarRowDot(box("status"), color, muted);
      const header = sidebarRowBody(box(null, 0, compact ? 5 : 8), title)
        .child(sidebarRowSlot(box(), "status", status));
      const row = box(null, 0, 1)
        .child(home ? box().px(padding).flex_1().min_w(0).child(header) : header.px(padding))
        .child(sidebarRowAction(box().px(8).child(box("fold", textWidth(fold)))))
        .child(home ? sidebarRowAction(box().px(8).child(box("new-chat", textWidth("＋"))))
          : sidebarRowSlot(box(), "action"));
      const marks = bounds(row, 0, width);
      assert.equal(marks.status.center, width - 46 - padding - 7);
      assert.equal(marks.fold.center, width - 34);
      assert.equal(marks["new-chat"]?.center, home ? width - 11 : undefined);
      assert.equal(title.minimum, 0);
      assert.equal(title.clipped, true);
      assert.equal(status.hollow ?? false, muted ?? false);
      assert.equal(status.color, color);
    }
  }
});

function workerRow({ title, width, compact, depth, marks = false, fold = false, project = false, status = true }) {
  const outer = box().px(compact ? 8 : 10);
  outer.rightPadding++;
  const text = box("title", textWidth(title)).flex_1().min_w(0).truncate();
  const leading = [box("arrow", 14).flex_none(), box("agent", 13).flex_none()];
  if (project) leading.push(box("badge", 20).min_w(0), box("project", 84).min_w(0).max_w(42));
  const time = box("time", textWidth("1234d"));
  const label = sidebarChatLabel(box(), depth, text, leading, time);
  const content = sidebarChatContent(box(), label,
    status ? sidebarRowDot(box("status"), "working") : null,
    marks ? sidebarRowDot(box("unread"), "accent", false, 6) : null,
    marks ? box("delivery", 2, 2).child(box("failed", 7)).child(box("closed", 14)) : null);
  const body = box().px(compact ? 5 : 8).flex_1().min_w(0).child(content);
  const line = sidebarChatLine(box(null, 0, 8).flex_1().min_w(0), body,
    fold ? box().px(8).child(box("fold", 14)) : null);
  return { layout: bounds(outer.child(line), 0, width), text, time };
}

test("a four-level Worker on a narrow sidebar gives empty marks and controls to its title", () => {
  for (const compact of [false, true]) {
    for (const width of [160, 192, 210]) {
      const options = { title: "A", width, compact, depth: 4 };
      const { layout, text, time } = workerRow(options);
      assert(layout.title.width >= 18);
      assert.equal(text.truncated, true);
      assert.equal(time.maximum, 28);
      assert.equal(layout.agent.width, 13);
      assert.equal(layout.arrow.left - workerRow({ ...options, depth: 1 }).layout.arrow.left, 18);
      assert.equal(layout.arrow.left, workerRow({ ...options, depth: 8 }).layout.arrow.left);
      assert.equal(layout.title.width + 10, workerRow({ ...options, status: false }).layout.title.width);
      assert.equal(layout.unread, undefined);
      assert.equal(layout.delivery, undefined);
      assert.equal(layout.fold, undefined);
    }
  }
});

test("visible child marks and the fold stay clear of short and long Worker titles", () => {
  for (const compact of [false, true]) {
    for (const width of [192, 210, 260]) {
      for (const depth of [1, 4]) {
        const options = { width, compact, depth, marks: true, fold: true, project: true };
        const { layout: short } = workerRow({ ...options, title: "日" });
        const { layout: long } = workerRow({ ...options, title: "🤖🐬長い仕事の名前と a long title" });
        assert(short.title.width >= textWidth("日"));
        assert(long.title.width < textWidth("🤖🐬長い仕事の名前と a long title"));
        assert(long.title.right <= long.time.left);
        assert(long.time.right <= long.status.left);
        assert(long.status.right < long.unread.left);
        assert(long.unread.right < long.delivery.left);
        assert(long.delivery.right < long.fold.left);
        for (const mark of ["status", "unread", "delivery", "fold"])
          assert.equal(short[mark].center, long[mark].center);
        assert.equal(short.fold.center, width - (compact ? 9 : 11) - 11);
        const { layout: unfolded } = workerRow({ ...options, title: "日", fold: false });
        assert.equal(unfolded.fold, undefined);
        assert(unfolded.title.width > short.title.width || unfolded.time.width > short.time.width);
      }
    }
  }
});
