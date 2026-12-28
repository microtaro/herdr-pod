import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { counts, spaceLabel } from "../../mods/pod-side/rows.js";
import { displayValues, heights } from "../../mods/bots/preferences.js";

const options = JSON.parse(readFileSync(new URL("../../mods/bots/sidebar-options.json", import.meta.url)));

test("Show Mods only hides the Pod rail and is the only Pod layout option", () => {
  assert.deepEqual(Object.keys(options), ["pod_show_mods"]);
  assert.deepEqual(options.pod_show_mods.set.off, {"bots-list":{hidden:true}});
  assert.deepEqual(options.pod_show_mods.set.on, {"bots-list":{hidden:false}});
});

test("compact rows and shortcuts migrate without touching the execution switches", () => {
  const previous = {pod_row_height:"26",pod_show_github:false,pod_git_colors:false};
  const d = displayValues(null, previous, true);
  assert.deepEqual(d, {compact:true,height:26,colors:false,bots:true,automations:true,github:false});
  assert.equal(displayValues(null, {}, false).compact, false);
  assert.equal(displayValues({github:true}, previous, false).github, true);
  assert.equal(displayValues({compact:false}, previous, true).compact, false);
  for (const height of heights) assert.equal(displayValues({height}).height, height);
  for (const height of [null, "dense", "0", "240"]) assert.equal(displayValues({height}).height, 23);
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
