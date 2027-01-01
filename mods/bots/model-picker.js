import { div } from "gpui-kit";
import { Slider, SliderIndicator, SliderState, SliderThumb, SliderTrack, Popup } from "gpui-base";
import { changeControl, changeLaunch } from "./setting-changes.js";
import { icon, agentIcon, col, row, fill, line, scroll, small, clip, button, field, theme } from "./ui.js";
import {
  agentName,
  effortName,
  effortLevels,
  effectiveModel,
  resolvedEffort,
  permissionRows,
  permissionDefault,
  modelRows,
  modelList,
  modelTarget,
  searchModels,
  botSetup,
  chooseSetup,
  chooseChatDefault,
  rememberCreation,
  chooseEffort,
  setupParts,
  saveChoice,
  switchAvailable,
} from "./launch-options.js";

// Per panel (hence per host), per agent. A late answer never selects a model
// or replaces the list the user is viewing for a different CLI.
export function discover(v, agent, cx, refresh = false) {
  const cache = (v.modelLists ??= new Map());
  const key = v.openModels;
  const scope = modelTarget(v, key);
  const prev = modelList(v, key, agent);
  if (prev?.loading || (!refresh && prev && Date.now() < prev.until)) return;
  const entry = { target: JSON.stringify(scope), loading: true, rows: prev?.rows || [], note: "", until: 0 };
  cache.set(agent, entry);
  cx.spawn(async (c) => {
    try {
      const { models, source } = await v.rpc.call("models.list", { agent, ...scope });
      entry.rows = models;
      entry.note =
        source === "cache"
          ? "CLI の保存済み一覧"
          : source === "missing"
            ? "このホストで CLI が見つかりません。"
            : !models.length
              ? "候補がありません。モデル ID を入力できます。"
              : "";
      entry.until = Date.now() + (models.length ? 300000 : 10000);
    } catch {
      entry.until = Date.now() + 30000;
      entry.note = "一覧を取得できません。モデル ID を入力できます。";
    } finally {
      entry.loading = false;
      syncSlider(v);
      c.notify();
    }
  });
}

// GPUI owns the drag. Allocate in an event, never in render, and persist
// only a released value. Separate panels can have different CLI capabilities.
function syncSlider(v) {
  const key = v.openModels;
  if (!key) return;
  const picked = botSetup(v, key);
  const agent = (key === "model" && v.mode === "edit" && v.modelBrowse) || picked.agent;
  const id = agent === picked.agent ? v.inputs[key].value().trim() : "";
  const active = effectiveModel(v, key, agent, id);
  const rows = modelList(v, key, agent)?.rows || [];
  const levels = effortLevels(agent, rows, active);
  const current = resolvedEffort(agent, rows, active,
    agent === picked.agent ? picked.effort : "");
  const value = levels.indexOf(current);
  const tag = JSON.stringify([key, agent, active, levels, value < 0]);
  if (tag === v.effortBar?.tag) {
    if (v.effortBar.value !== value) {
      v.effortBar.value = value;
      v.effortBar.state.set_value(value);
    }
    return;
  }
  const old = v.effortBar;
  v.effortBar = null;
  old?.state.release();
  if (levels.length < 2 || value < 0) return;
  const state = SliderState.new({ min: 0, max: levels.length - 1, step: 1, value });
  v.effortBar = { tag, state, value };
  state.on("change", (_, c) => c.notify());
  state.on("release", (index, c) => {
    if (key !== v.openModels || state !== v.effortBar?.state || levels[index] === undefined) return;
    if (key === "model" && v.mode === "new" && (v.agent !== agent || v.inputs.model.value().trim() !== id)) return;
    if (!chooseEffort(v, key, agent, id, levels[index], c)) return;
    if (key === "model" && v.mode === "edit") {
      v.modelBrowse = "";
      changeLaunch(v, c);
    }
    syncSlider(v);
    c.notify();
  });
}

function effortSlider(bar, levels) {
  const t = theme(),
    { state } = bar;
  const name = effortName(levels[state.value()]);
  const marks = row(0).absolute().inset_0().justify_between();
  levels.forEach(() => marks.child(div().size(4).rounded(2).bg(t.surface)));
  const groove = SliderIndicator.new(state)
    .relative()
    .w_full()
    .h(13)
    .rounded(7)
    .bg(t.muted)
    .range_style((f) => f.rounded(7).bg(t.accent))
    .child(marks)
    .child(
      SliderThumb.new(state).size(20).rounded(10).bg(t.foreground).border_1().border_color(t.border).ml(-10),
    );
  const slider = Slider.new(state)
    .flex_1()
    .min_w(0)
    .max_w(200)
    .mx(10)
    .child(SliderTrack.new(state).flex().items_center().h(29).w_full().child(groove));
  return row(5)
    .flex_none()
    .child(small(name, t.foreground).w(54))
    .child(slider)
    .id("effort-slider")
    .tooltip("推論レベル　" + levels.map(effortName).join(" · "))
    .accessibility_label("推論レベル " + name);
}

function creationPickerChanged(v, cx) {
  v.modelCursor = null;
  v.manualModel = v.permissionMenu = false;
  syncSlider(v);
  discover(v, v.agent, cx);
}

export function openModels(v, key, cx) {
  v.openModels = key;
  if (key === "model" && v.mode === "new") v.creationPickerChanged = creationPickerChanged;
  v.modelBrowse = "";
  v.permissionMenu = v.allModels = v.manualModel = false;
  v.popup = "";
  v.inputs.modelSearch.set_value("");
  v.inputs.roomModelSearch.set_value("");
  v.inputs.customId.set_value("");
  v.modelCursor = null;
  v.modelScroll.scroll_to_item(0);
  syncSlider(v);
  discover(v, botSetup(v, key).agent, cx);
  (key === "composerModel" && v.composerSetup?.room
    ? v.inputs.roomModelSearch
    : v.inputs.modelSearch
  ).focus();
}

export function modelPicker(v, key, fallback = "") {
  const { agent, name, level, label: summary } = setupParts(v, key);
  const state = key !== "chatModel" && fallback && !v.inputs[key].value() ? " · " + fallback : "";
  const label = summary + state;
  const trigger = button(
    key + "-picker",
    row()
      .flex_1()
      .when(!!agent, (r) => r.child(agentIcon(agent)))
      .child(clip(name + state))
      .when(!!level, (r) => r.child(small(level, theme().foreground).flex_none()))
      .child(small("⌄")),
    (cx) => openModels(v, key, cx),
    "raised",
  )
    .border_1()
    .border_color(theme().border)
    .h(36)
    .accessibility_label(label)
    .tooltip(label + "  /  Agent とモデルを選択");
  if (key !== "model" || !["new", "edit"].includes(v.mode)) return trigger;
  const popup = Popup.new("launch-options", trigger)
    .anchor(v.mode === "edit" ? "top_left" : "bottom_left")
    .w_full();
  if (v.openModels === key)
    popup.content(
      modelPopup(v)
        .id("launch-picker")
        .on_mouse_down_out((e, c) => {
          if (e.button !== "left") return;
          closeModels(v);
          c.stop_propagation();
          c.notify();
        }),
    );
  return popup;
}

export function closeModels(v) {
  if (v.permissionMenu) v.permissionMenu = false;
  else if (v.manualModel) v.manualModel = false;
  else if (v.openModels==="composerModel") {
    v.openModels=null;
    v.composerModelFocus.focus();
    return;
  } else v.openModels = null;
  v.editorFocus.focus();
}

export function permissionOptions(v, detailed) {
  const block = col(0).flex_none().bg(theme().raised).rounded(9);
  const fallback = permissionDefault(v);
  const options = permissionRows(v).filter(([key]) => key !== "standard" || fallback === key);
  for (const [key, label, detail] of options) {
    const chosen = key === (v.permission === "standard" ? fallback : v.permission);
    if (detailed && key !== options[0][0]) block.child(line());
    const text = col(3).flex_1().child(clip(label).font_semibold());
    if (detailed) text.child(small(detail));
    const cell = row(8)
      .flex_1()
      .child(icon(key === "ask" ? "ask" : key === "read" ? "look" : "shield", 14))
      .child(text);
    if (key === fallback) cell.child(small("デフォルト").px(5).rounded(4).bg(theme().surface));
    cell.child(small(chosen ? "✓" : "", theme().accent).w(13));
    block.child(
      button(
        "permission-" + key,
        cell,
        (c) => {
          v.permission = key;
          if (v.mode === "new") rememberCreation(v);
          else if (detailed && v.mode === "edit") changeControl(v, c, { permission: key });
          v.permissionMenu = false;
        },
        chosen && !detailed ? "selected" : "quiet",
      )
        .when(detailed && chosen, (el) => el.track_focus(v.profilePermissionFocus))
        .tooltip(detail)
        .py(detailed ? 10 : 7),
    );
  }
  if (!detailed && fallback !== "standard" && v.permission !== "standard") {
    block.child(button("reset-permission", "デフォルトに戻す", () => {
      v.permission = "standard";
      rememberCreation(v);
      v.permissionMenu = false;
    }));
  }
  return block;
}

// Keep the models and effort controls mounted together. Selecting one does
// not close the picker, and the permission menu only belongs to new bots.
export function modelPopup(v) {
  const t = theme(),
    key = v.openModels,
    i = v.inputs;
  const picked = botSetup(v, key);
  const editing = key === "model" && v.mode === "edit";
  const agent = (editing && v.modelBrowse) || picked.agent;
  const browsing = agent !== picked.agent;
  const requested = browsing ? "" : picked.effort;
  const launch = key === "model" && v.mode === "new";
  const composer = key === "composerModel";
  const fixed = composer && v.composerSetup?.room;
  const wide = launch && v.width >= 430;
  const entry = modelList(v, key, agent);
  const id = browsing ? "" : i[key].value().trim();
  const used = v.agentOptions?.find((a) => a.agent === agent)?.models;
  const rows = modelRows(entry, used, id);
  const activeModel = effectiveModel(v, key, agent, id);
  const levels = effortLevels(agent, rows, activeModel);
  const effort = resolvedEffort(agent, rows, activeModel, requested);
  const target = composer ? v.composerSetup : v;
  const speed = agent === "codex" && id && (composer || key === "model");
  const tier = speed && rows.find((r) => r.id === id)?.fastTier;
  const fast = speed && ["priority", "fast"].includes(target.serviceTier);
  const search = fixed ? i.roomModelSearch : i.modelSearch;
  const query = search.value().trim();
  const selected = (on) => (on ? "selected" : "quiet");
  const close = () => {
    v.openModels = null;
    v.permissionMenu = false;
    v.editorFocus.focus();
  };
  const height = Math.min(v.height - 42, launch ? (wide ? 440 : 404) : composer ? 344 : 386);
  const dialog = col(6)
    .relative()
    .p(9)
    .when(launch, (el) => el.w(Math.min(548, Math.max(275, v.width - 28))))
    .when(composer || editing, (el) => el.w(Math.min(436, Math.max(271, v.width - 19))))
    .when(!launch && !composer && !editing, (el) => el.w_full().max_w(436))
    .h(Math.max(205, height))
    .rounded(12)
    .shadow_lg()
    .bg(t.surface)
    .border_1()
    .border_color(t.border)
    .overflow_hidden();
  const choose = (a, cx) => {
    v.modelCursor = null;
    v.modelScroll.scroll_to_item(0);
    if (editing) v.modelBrowse = a;
    else {
      const changed = picked.agent !== a;
      chooseSetup(v, key, a);
      if (composer && (changed || picked.target && a===picked.expected.agent)) saveChoice(v,cx,undefined,true);
    }
    v.allModels = v.manualModel = false;
    syncSlider(v);
    discover(v, a, cx);
  };
  if (launch)
    dialog
      .child(
        button(
          "chat-default",
          row()
            .flex_1()
            .child(clip("●  チャット既定"))
            .child(small(v.chatDefault ? "✓" : "", t.accent)),
          (cx) => {
            chooseChatDefault(v);
            discover(v, v.agent, cx);
            close();
          },
        ).h(29),
      )
      .child(line());
  dialog.child(
    row(4)
      .flex_none()
      .child(field(search).flex_1().min_w(0).h(33))
      .child(
        query
          ? button("models-clear", "×", () => {
              search.set_value("");
              search.focus();
            }).tooltip("検索をクリア")
          : button("models-refresh", "↻", (cx) => discover(v, agent, cx, true))
              .tooltip("モデルを更新")
              .text_size(17),
      )
      .child(button("models-close", "完了", close).tooltip("選択を閉じる")),
  );
  const left = scroll("agent-rail").gap(1).flex_none().w(34);
  const options = fixed || composer && !switchAvailable(v) ? [agent] : v.providers(agent);
  for (const a of options) {
    const info = v.agentOptions?.find((x) => x.agent === a);
    const name = agentName(a);
    const unavailable = info?.installed === false;
    left.child(
      button("pick-agent-" + a, agentIcon(a, 18), (cx) => choose(a, cx), selected(a === agent))
        .p(0)
        .size(30)
        .justify_center()
        .opacity(unavailable ? 0.52 : 1)
        .accessibility_label(name)
        .tooltip(name + (unavailable ? "  未検出" : "  " + (info?.path || ""))),
    );
  }
  if (v.agentOptions?.some((a) => !a.installed)) {
    const label = v.showAllAgents ? "検出した Agent だけを表示" : "未検出の Agent も表示";
    left.child(
      button("all-agents", v.showAllAgents ? "−" : "…", () => {
        v.showAllAgents = !v.showAllAgents;
      })
        .p(0)
        .size(30)
        .justify_center()
        .tooltip(label)
        .accessibility_label(label),
    );
  }
  const list = scroll("model-list-" + agent + (query ? "-filtered" : ""))
    .track_scroll(v.modelScroll)
    .gap(1)
    .p(4)
    .rounded(8)
    .bg(t.background);
  // Use the actual displayed order for both mouse and keyboard. A highlighted
  // result is only a preview until Enter, including for the live chat picker.
  const items = [];
  let current = 0;
  const add = (name, content, action, active = false, modelItem = false) => {
    const index = items.push({ action, modelItem }) - 1;
    if (active) current = index;
    const highlight = v.modelCursor === index || (v.modelCursor == null && (query ? !index : active));
    return button(name, content, action, selected(highlight));
  };
  const model = (a, r) => {
    const providerDefault = !!r.providerDefault;
    const active = !browsing && a === agent && r.id === id &&
      (r.id || key !== "chatModel" || providerDefault === !!v.chatProviderDefault);
    const cell = row(3)
      .flex_1()
      .when(!!query && !fixed, (el) => el.child(agentIcon(a, 15)))
      .child(clip((agent === a ? "" : agentName(a) + " · ") + r.label));
    if (active) cell.child(small("✓", t.accent));
    list.child(
      add(
        "pick-" + a + "-" + (providerDefault ? "provider-default" : r.id),
        cell,
        (cx) => {
          v.modelCursor = null;
          if (query) search.set_value("");
          if (key === "chatModel" && !providerDefault) v.chatProviderDefault = false;
          chooseSetup(v, key, a, r.id, r.id ? undefined : "");
          if (providerDefault) v.chatProviderDefault = true;
          else if (key === "chatModel" && !r.id) v.chatEffortChosen = false;
          if (composer) saveChoice(v, cx, undefined, true);
          if (editing) {
            v.modelBrowse = "";
            changeLaunch(v, cx);
          }
          syncSlider(v);
          if (agent !== a) discover(v, a, cx);
          v.manualModel = false;
        },
        active,
        true,
      )
        .tooltip(r.id || r.label)
        .h(31),
    );
  };
  const filtered = searchModels(fixed ? "" : agent, rows, query);
  if (!query)
    model(agent, {
      id: "",
      label: !composer && key !== "model" && agent === v.bot?.agent ? "ボットの既定" : "既定のモデル",
    });
  if (!query && key === "chatModel" && agent === v.bot?.agent &&
      (v.bot.model || v.bot.effort || v.bot.service_tier)) {
    model(agent, { id: "", label: "Agent の既定", providerDefault: true });
  }
  for (const r of filtered.slice(0, query || v.allModels ? undefined : 6)) model(agent, r);
  if (!query && filtered.length > 6 && !v.allModels)
    list.child(
      add("more-models", clip("その他のモデル (" + (filtered.length - 6) + ")  ›"), () => {
        v.allModels = true;
      }),
    );
  if (query) {
    let found = filtered.length;
    for (const a of options) {
      if (a === agent) continue;
      const group = searchModels(a, modelList(v, key, a)?.rows || [], query);
      for (const r of group) model(a, r);
      found += group.length;
      if (!group.length && searchModels(a, [{ id: a }], query).length) {
        list.child(
          add("show-agent-" + a, clip(agentName(a) + "  ›"), (cx) => {
            search.set_value("");
            choose(a, cx);
          }),
        );
        found++;
      }
    }
    if (!found) list.child(small("該当するモデルがありません。").p(6));
  }
  if (entry?.loading || entry?.note) list.child(small(entry?.loading ? "取得中…" : entry.note).p(4));
  dialog.on_key_down((event, c) => {
    if (v.openModels !== key || v.manualModel || v.permissionMenu || !items.length) return;
    const pos = Math.min(items.length - 1, v.modelCursor ?? (query ? 0 : current));
    if (event.keystroke === "enter") {
      const item = items[pos];
      item.action(c);
      if (item.modelItem && !v.confirm) close();
    } else if (event.keystroke === "up" || event.keystroke === "down") {
      v.modelCursor = Math.max(0, Math.min(items.length - 1, pos + (event.keystroke === "up" ? -1 : 1)));
      v.modelScroll.scroll_to_item(v.modelCursor);
    } else return;
    c.stop_propagation();
    c.notify();
  });
  list.child(
    button("model-manual", small("＋ モデル ID を入力"), () => {
      i.customId.set_value(query || id);
      v.manualModel = true;
      i.customId.focus();
    }),
  );
  const group = row(4)
    .items_stretch()
    .flex_1()
    .min_h(0)
    .when(!fixed && !query, (el) => el.child(left))
    .child(list);
  const setLevel = (level, cx) => {
    if (!chooseEffort(v, key, agent, id, level, cx)) return;
    if (editing) {
      v.modelBrowse = "";
      changeLaunch(v, cx);
    }
    syncSlider(v);
  };
  const toggle =
    (!query || !launch) &&
    (tier || fast) &&
    button(
      "model-fast",
      wide
        ? row(4)
            .flex_1()
            .child(clip("Fast"))
            .child(
              row(0)
                .w(26)
                .h(14)
                .p(2)
                .rounded(8)
                .bg(fast ? t.solid : t.muted)
                .when(fast, (el) => el.justify_end())
                .child(
                  div()
                    .size(10)
                    .rounded(6)
                    .bg(fast ? t.solid_foreground : t.surface),
                ),
            )
        : (fast ? "✓ " : "") + "Fast",
      (cx) => {
        target.serviceTier = fast ? "default" : tier;
        if (composer) saveChoice(v, cx);
        else {
          rememberCreation(v);
          if (editing) changeLaunch(v, cx);
        }
      },
      selected(fast),
    )
      .accessibility_label(fast ? "Fast をオフ" : "Fast をオン")
      .tooltip("Codex の高速モード。オンにすると利用枠の消費が増えます。");
  if ((levels.length || toggle) && wide && !query) {
    const side = scroll("effort-column-" + agent)
      .gap(0)
      .flex_none()
      .w(v.width < 505 ? 95 : 134)
      .bg(t.background)
      .rounded(8)
      .p(4);
    if (levels.length) side.child(small("推論レベル").px(5).py(3).flex_none());
    for (const e of levels)
      side.child(
        button(
          "effort-" + e,
          row(2)
            .flex_1()
            .child(clip(effortName(e)))
            .child(small(effort === e ? "✓" : "", t.accent)),
          (cx) => setLevel(e, cx),
          selected(e === effort),
        )
          .h(26)
          .px(5)
          .tooltip(effortName(e) + (e ? " · " + e : "")),
      );
    if (requested && agent !== "agy")
      side.child(button("effort-default", "既定に戻す", (cx) => setLevel("", cx)).h(26).px(5));
    if (toggle) side.child(line()).child(toggle.h(27).px(5));
    group.child(side);
  }
  dialog.child(group);
  if (!wide && (!launch || !query) && (levels.length || toggle)) {
    const bar = levels.length && v.effortBar ? effortSlider(v.effortBar, levels) : row(2).flex_1();
    if (!v.effortBar && levels.length) {
      for (const e of levels)
        bar.child(button("choose-level-" + e, effortName(e), (cx) => setLevel(e, cx), selected(e === effort)).min_w(0));
    }
    if (requested && agent !== "agy")
      bar.child(button("effort-default", "既定に戻す", (cx) => setLevel("", cx)).tooltip("推論レベルを Agent の既定に戻す"));
    if (toggle) bar.child(toggle);
    dialog.child(line()).child(bar);
  }
  if (v.manualModel)
    dialog.child(
      row()
        .flex_none()
        .child(field(i.customId).flex_1().min_w(0))
        .child(
          button(
            "model-apply",
            "適用",
            (cx) => {
              chooseSetup(v, key, agent, i.customId.value().trim());
              if (composer) saveChoice(v, cx, undefined, true);
              if (editing) {
                v.modelBrowse = "";
                changeLaunch(v, cx);
              }
              syncSlider(v);
              v.manualModel = false;
              search.set_value("");
            },
            "raised",
          ),
        ),
    );
  if (launch && !query) {
    const permission = v.permission === "standard" ? permissionDefault(v) : v.permission;
    const name = permissionRows(v).find(([k]) => k === permission)?.[1];
    dialog.child(line()).child(
      row()
        .flex_none()
        .child(small("権限"))
        .child(fill())
        .child(
          button(
            "permission-menu",
            row(6)
              .when(v.permission === "standard", (el) => el.child(small("デフォルト")))
              .child(icon(permission === "ask" ? "ask" : permission === "read" ? "look" : "shield", 14))
              .child((name || "選び直してください") + "  ⌄"),
            () => {
              v.permissionMenu = !v.permissionMenu;
            },
            "raised",
          ),
        ),
    );
    if (v.permissionMenu)
      dialog.child(
        col(3)
          .id("permission-popover")
          .absolute()
          .right(8)
          .bottom(49)
          .w(Math.min(249, v.width - 42))
          .rounded(10)
          .bg(t.raised)
          .shadow_lg()
          .border_1()
          .border_color(t.border)
          .p(4)
          .child(permissionOptions(v, false))
          .on_mouse_down("left", (_, cx) => cx.stop_propagation()),
      );
  }
  return dialog;
}
