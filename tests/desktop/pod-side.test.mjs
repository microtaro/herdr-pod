import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { counts, rowHeight, spaceLabel } from "../../mods/pod-side/rows.js";

const options = JSON.parse(readFileSync(new URL("../../mods/pod-side/layout-options.json", import.meta.url)));

test("the row height follows Look, including its default", () => {
  assert.equal(rowHeight({}), Number(options.pod_row_height.default));
  for (const { value } of options.pod_row_height.choices)
    assert.equal(rowHeight({ pod_row_height: value }), Number(value));
  for (const invalid of [null, "dense", "0", "240"]) assert.equal(rowHeight({ pod_row_height: invalid }), 23);
});

test("only nonzero upstream differences get arrows, with local first", () => {
  for (const value of [null, {}, { ahead: 0, behind: 0 }, { dirty: true }])
    assert.deepEqual(counts(value, true), []);
  const both = counts({ ahead: 22, behind: 3 }, true);
  assert.deepEqual(both.map(({direction, count, ink}) => [direction, count, ink]),
    [["up", 22, "ansi2"], ["down", 3, "ansi1"]]);
  assert.deepEqual(counts({ ahead: 22, behind: 0 }, true), [both[0]]);
  assert.deepEqual(counts({ behind: 3 }, true), [both[1]]);
  assert.deepEqual(counts({ ahead: 22, behind: 3 }, false), both.map(c => ({ ...c, ink: "foreground" })));
  assert.match(both[0].hint, /22/);
  assert.match(both[1].hint, /3/);
});

test("a leading emoji gets one mark without losing part of the name", () => {
  for (const emoji of ["👩🏽‍💻", "🇯🇵", "🔧", "1️⃣"])
    assert.deepEqual(spaceLabel(emoji + " 資料"), { emoji, label: "資料" });
  for (const label of ["42", "A📁", "プロジェクト", "~", ""])
    assert.deepEqual(spaceLabel(label), { emoji: undefined, label });
});
