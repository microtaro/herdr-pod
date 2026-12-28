import { col, row, small, clip, button, field, theme } from "./ui.js";

// Per panel (hence per host), per agent. A late answer never selects a model
// or replaces the list the user is viewing for a different CLI.
function discover(v, agent, cx, refresh = false) {
  const cache = (v.modelLists ??= new Map());
  const prev = cache.get(agent);
  if (prev?.loading || (!refresh && prev && Date.now() < prev.until)) return;
  const entry = { loading: true, rows: prev?.rows || [], note: "", until: 0 };
  cache.set(agent, entry);
  cx.spawn(async (c) => {
    try {
      const { models, source } = await v.rpc.call("models.list", { agent });
      entry.rows = models;
      entry.note =
        source === "cache" ? "CLI の保存済み一覧" :
        source === "missing" ? "このホストで CLI が見つかりません。" :
        !models.length ? "候補がありません。モデル ID を入力できます。" : "";
      entry.until = Date.now() + (models.length ? 300000 : 10000);
    } catch {
      entry.note = "一覧を取得できません。モデル ID を入力できます。";
    } finally {
      entry.loading = false;
      c.notify();
    }
  });
}

export function modelPicker(v, key, agent, inherited = "", reveal = null) {
  const state = v.inputs[key], current = state.value().trim();
  const opened = v.openModels === key;
  const entry = v.modelLists?.get(agent);
  const rows = entry?.rows?.slice() || [];
  const used = v.agentOptions?.find((a) => a.agent === agent)?.models || [];
  for (const id of [current, ...used]) {
    if (id && !rows.some((row) => row.id === id)) rows.push({ id, label: id });
  }
  const blank = inherited ? "ボットの既定　" + inherited : "既定のモデル";
  const selected = rows.find((r) => r.id === current)?.label || current || blank;
  const wrap = col(5).flex_none();
  wrap.child(row(8).flex_none().child(small("モデル")).child(
    button(key + "-picker", row().flex_1().child(clip(selected)).child(small(opened ? "▲" : "▼")), (cx) => {
      v.openModels = opened ? null : key;
      if (!opened) {
        v.looks = false;
        discover(v, agent, cx);
        reveal?.();
      }
    }, "raised").flex_1().min_w(0).tooltip(current || blank),
  ));
  if (!opened) return wrap;
  const items = col(2).flex_none().id(key + "-options-" + agent)
    .h(entry?.loading ? 178 : Math.min(178, (rows.length + 1) * 36)).overflow_y_scrollbar();
  for (const { id, label } of [{ id: "", label: blank }, ...rows]) {
    const active = id === current;
    const content = row().flex_1().child(clip(label));
    if (active) content.child(small("✓", theme().accent));
    items.child(button(key + "-value-" + id, content, () => {
      state.set_value(id);
      v.openModels = null;
    }, active ? "selected" : "quiet").tooltip(id || blank));
  }
  return wrap.child(
    col(5).flex_none().bg(theme().background).rounded(8).p(7)
      .child(row().flex_none()
        .child(small(entry?.loading ? "取得中…" : (entry?.note || agent + " のモデル　" + rows.length + " 件")).flex_1())
        .child(button(key + "-refresh", "再取得", (cx) => discover(v, agent, cx, true))))
      .child(items)
      .child(row(5).flex_none().child(field(state).flex_1().min_w(0))
        .child(button(key + "-apply", "決定", () => { v.openModels = null; }, "raised"))),
  );
}
