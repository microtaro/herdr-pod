import { openFolder } from "./folders.js";
import { folderMoves } from "./folder-values.js";
// Row actions also work in the embedded rail, where there is no chat pane.
import { openOverlay, closeOverlay, props, shared, setShared, window as herdrWindow, settings } from "herdr";
import { icon, row, col, button, small, fill, clip, scroll, theme, line } from "./ui.js";
import { pinState, renameFolderPin, shiftFolder, folderPosition, selectedRows, moveListedPin, resolvedPinKeys, storedPinKeys } from "./pins.js";
import { setSort, sidebarView, sorts } from "./sidebar-options.js";
import { rowKey, writeRanks, serializeOrder, settleWrites, checkWriteResult,
  sameSidebarRow, retainSelection, selectionUnchanged, contextSelection, syncRowFocus, visibleSelection, folderDrop, folderDropMembers, selectionFromMenu, rootDropPlan, hasSavedRoot } from "./sidebar-order.js";
import { hostSavedRoot, savedFolderMembers, seedVisiblePlacement, sidebarRows } from "./sidebar-list.js";
import { dateTime, nonce } from "./model.js";

export function openFolderMenu(v, name) {
  const list = listState(v);
  const root = v.sort === "manual" ? v.rootRows : null;
  const placement = root ? hostSavedRoot(list.rootBeforePins, list.catalog.rows, v, true).map(positionKey) : null;
  const environments = new Map(v.fleet.panels.map((p) => [p.host.key,environmentOf(p)]));
  const key = rowKey(v.host.key,"folder",name);
  const pinned = list.pinnedKeys?.includes(key) && {
    keys: storedPinKeys(list.pinnedKeys,environments), key: storedPinKeys([key],environments)[0],
  };
  openOverlay({
    kind: "popup",
    mod: "bots",
    width: 260,
    height: 280,
    props: {
      host: v.host.key,
      binding: v.host,
      nav: { items: [{ id: name, kind: "folder", name }], folders: v.data.folders || [],
        origin: sidebarOrigin(v), root, placement, pinned,
        folderSource:v.data.folderStyles?.find((r) => r.name === name) },
    },
  });
}

const pinsKey = "bots.sidebarPins";

function environmentOf(panel) {
  return panel.nav?.origin?.expectedEnvironment || panel.data?.environmentId ||
    panel.host.environmentId || panel.savedEnvironment || null;
}

export function sidebarOrigin(panel) {
  return {
    expectedEnvironment: panel.data?.environmentId,
    expectedRoot: panel.data?.root,
  };
}

export function pinsFor(v) {
  const stored = shared(pinsKey);
  const state = pinState(stored);
  const imported = new Set(Array.isArray(stored?.imported) ? stored.imported : []);
  const environments = new Map(v.fleet.panels.map((panel) => [panel.host.key, environmentOf(panel)]));
  const saved = resolvedPinKeys(state.keys, environments);
  let migrated = false;
  for (const panel of v.fleet.panels) {
    if (!environmentOf(panel) || imported.has(panel.host.key)) continue;
    const legacy = pinState(shared(panel.key("pins")));
    if (!stored && panel.host.primary) state.folded = legacy.folded;
    for (const key of legacy.keys) {
      const separator = key.indexOf(":");
      if (separator < 0) continue;
      saved.push(rowKey(panel.host.key, key.slice(0, separator), key.slice(separator + 1)));
      migrated = true;
    }
    imported.add(panel.host.key);
  }
  return { ...state, keys: [...new Set(saved)], imported: [...imported], migrated };
}

export function setPins(v, state) {
  const environments = new Map(v.fleet.panels.map((panel) => [panel.host.key, environmentOf(panel)]));
  const keys = storedPinKeys(state.keys, environments);
  setShared(pinsKey, { keys, folded: state.folded, imported: state.imported });
}

export function migratePins(v, cx, pins) {
  const list = listState(v);
  if (!pins.migrated || list.migratingPins) return;
  list.migratingPins = true;
  cx.spawn(async (c) => {
    try {
      await c.sleep(0);
      const current = pinsFor(v);
      if (current.migrated) setPins(v, current);
    } finally {
      list.migratingPins = false;
    }
  });
}

function folderStateKey(panel) {
  const environment = environmentOf(panel);
  const root = panel.nav?.origin?.expectedRoot || panel.data?.root;
  return environment && root && "bots.sidebarFolderFold:" + JSON.stringify([panel.host.key,environment,root,panel.windowKey || null]);
}

export function readFolderFolds(panel) {
  const key = folderStateKey(panel);
  const saved = key && shared(key);
  panel.fold = Object.create(null);
  if (!Array.isArray(saved)) return;
  for (const f of panel.data?.folderStyles || [])
    if (f.folderId && saved.includes(f.folderId)) panel.fold[f.name] = true;
}

export function setFolderFold(panel, name, folded) {
  const key = folderStateKey(panel);
  const id = panel.data?.folderStyles?.find((f) => f.name === name)?.folderId;
  if (!key || !id) return;
  const saved = new Set(shared(key) || []);
  if (folded) saved.add(id);
  else saved.delete(id);
  setShared(key, [...saved]);
  readFolderFolds(panel);
}

export function updateFolderPins(v, before, after) {
  const legacyKey = v.key("pins");
  setShared(legacyKey, renameFolderPin(pinState(shared(legacyKey)), before, after));
  const state = pinsFor(v);
  const key = rowKey(v.host.key, "folder", before);
  if (state.keys.includes(key)) {
    setPins(v, { ...state, keys: state.keys.flatMap((pin) =>
      pin !== key ? [pin] : after ? [rowKey(v.host.key, "folder", after)] : [],
    ) });
  }
  readFolderFolds(v);
  if (!after && v.fold[before]) setFolderFold(v,before,false);
}

function menuItem(row) {
  const { kind, id, name, folder, unread } = row;
  const { home, muted, paused, revision } = row.x;
  return { kind, id, chat: row.home?.id, home, unread, name, folder, muted, paused, revision };
}

export function openRowMenu(v, rows) {
  if (!rows.length || rows.some((r) => !r.writable || r.environment !== r.panel.data.environmentId ||
      r.root !== r.panel.data.root || !canWrite(v, r.panel))) return;
  const list = v.fleet.sidebarList;
  const panel = rows[0].panel;
  const mixed = rows.some((r) => r.panel !== panel);
  const ordered = visibleSelection(list.visible, rows);
  const items = ordered.map(menuItem);
  if (!items.length) return;
  const selectionReceipt = "bots.sidebarMenu:" + nonce();
  const batch = mixed ? selectionReceipt : null;
  list.openMenu = { key: selectionReceipt, rows: ordered, selectionChange: list.selectionChange };
  openOverlay({
    kind: "popup",
    mod: "bots",
    width: 248,
    height: 365,
    props: { host: panel.host.key, binding: panel.host, nav: { items, folders: panel.data.folders || [],
      folderStyles: panel.data.folderStyles, origin: sidebarOrigin(panel), batch, selectionReceipt } },
  });
}

export function runSidebarMenu(v, cx) {
  const list = v.fleet.sidebarList;
  const menu = list.openMenu;
  const action = menu && shared(menu.key);
  if (!action) return;
  list.openMenu = null;
  cx.spawn(async (c) => {
    await c.sleep(0);
    if (shared(menu.key) !== action) return;
    setShared(menu.key, null);
    if (action === "clear") {
      if (selectionFromMenu(list, menu))
        clearSelection(list);
      c.notify();
      return;
    }
    const groups = new Map();
    for (const row of menu.rows) {
      if (!groups.has(row.panel)) groups.set(row.panel, []);
      groups.get(row.panel).push(row);
    }
    if (!["pause", "resume", "read", "unread", "mute", "unmute"].includes(action)) return;
    try {
      if ([...groups.keys()].some((panel) => !canWrite(v, panel))) {
        throw Error("選択した実行先に接続できません。");
      }
      for (const [panel, rows] of groups) {
        if (rows.some((row) => {
          const current = (row.kind === "bot" ? panel.data.bots : panel.data.rooms)
            .find((item) => item.id === row.id && !item.archived);
          return !current || current.folder !== row.x.folder || current.revision !== row.x.revision ||
            row.environment !== panel.data.environmentId || row.root !== panel.data.root;
        })) throw Error("選択した行が更新されました。もう一度操作してください。");
      }
      await settleWrites([...groups].map(([panel, rows]) => async () =>
        checkWriteResult(await panel.rpc.call("sidebar.apply", {
          action, entries: rows.map(menuItem), expectedEnvironment: rows[0].environment, expectedRoot: rows[0].root,
        })),
      ));
      if (selectionFromMenu(list, menu)) clearSelection(list);
    } catch (error) {
      report(v, error);
    } finally {
      for (const panel of groups.keys()) if (canWrite(v, panel)) panel.reload(c);
      c.notify();
    }
  });
}

export function pinButton(v, item, action = button) {
  const key = rowKey(v.host.key, item.kind, item.id);
  const pinned = pinsFor(v).keys.includes(key);
  if (!environmentOf(v)) return small("この実行先の情報を確認しています。").px(6);
  return action("toggle-pin", pinned ? "ピン留めを解除" : "ピン留め", () => {
    const state = pinsFor(v);
    const keys = pinned ? state.keys.filter((k) => k !== key) : [...new Set([...state.keys, key])];
    setPins(v, { ...state, keys, folded: pinned && state.folded });
    if (v.nav) closeOverlay(String(props().overlay));
  });
}

export function menu(v, call) {
  const { items, folders, batch, selectionReceipt } = v.nav;
  const box = scroll("context-actions").gap(2).p(9).size_full();
  const id = String(props().overlay);
  const exit = () => closeOverlay(id);
  const bots = items.filter((x) => x.kind === "bot");
  const act =
    (action, folder = "") =>
    (cx) => {
      if (batch) {
        setShared(batch, action);
        exit();
        return;
      }
      if (v.busy) return;
      v.busy = true;
      cx.spawn(async (c) => {
        try {
          const expectedFolderId = v.nav.folderStyles?.find((f) => f.name === folder)?.folderId;
          const r = await call("sidebar.apply", { entries: items, action, folder, expectedFolderId, layoutOnly: action === "move", ...v.nav.origin });
          if (r.errors?.length) throw Error(r.errors.join("\n"));
          if (action === "move" && folder) setFolderFold(v,folder,false);
          if (selectionReceipt) setShared(selectionReceipt, "clear");
          exit();
        } catch (e) {
          v.error = String(e);
          v.busy = false;
          c.notify();
        }
      });
    };
  const one = items.length === 1 ? items[0] : null;
  const markers = {
    window: "open",
    rename: "edit",
    "toggle-pin": "pin",
    move: "folder",
    profile: "gear",
    pause: "pause",
    resume: "resume",
    path: "copy",
    read: "read",
    unread: "bell",
    mute: "bell",
    unmute: "bell",
    remove: "trash",
    members: "people",
    dismiss: "read",
  };
  const pick = (id, label, action, kind = "quiet") =>
    button(id, row(8).flex_1().child(icon(markers[id], 14)).child(clip(label)), action, kind).py(4);
  const group =
    (remove = false) =>
    () => {
      exit();
      openOverlay({
        kind: "window",
        mod: "bots",
        width: 665,
        height: 634,
        props: { requiredHost: v.host.key, initialHost: v.host.key, origin: v.nav.origin, shortcut: "room", editRoom: one.id, removeRoom: remove },
      });
    };
  const profile =
    (initialPage = "") =>
    () => {
      exit();
      openOverlay({
        kind: "window",
        mod: "bots",
        width: 740,
        height: 640,
        props: { host: v.host.key, binding: v.host, initialHost: v.host.key, origin: v.nav.origin, shortcut: "profile", botId: one.id, initialPage },
      });
    };
  if (one?.kind === "folder") {
    const name = one.name;
    const open = (action) => () => {
      exit();
      openFolder(v, action, name);
    };
    box
      .child(pinButton(v, one, pick))
      .child(
        button("add-new", row(7).child(icon("agent")).child("新規ボット"), () => {
          exit();
          openOverlay({
            kind: "window",
            mod: "bots",
            width: 760,
            height: 620,
            props: { host: v.host.key, binding: v.host, initialHost: v.host.key, origin: v.nav.origin, shortcut: "new", folderName: name },
          });
        }).py(4),
      )
      .child(pick("members", "ボットやグループチャットを追加", open("add")))
      .child(pick("profile", "アイコンを変更", open("icon")))
      .child(pick("rename", "フォルダー名を変更", open("rename")))
      .child(line());
    const order = v.nav.root || folders.map((f) => "folder:" + f);
    for (const dir of [-1, 1]) {
      const pin = v.nav.pinned;
      const available = pin ? pin.keys[pin.keys.indexOf(pin.key)+dir] : shiftFolder(order, name, dir, v.nav.placement || order);
      box.child(
        button("folder-shift" + dir, dir < 0 ? "↑　上へ移動" : "↓　下へ移動", (cx) => {
          if (!available || v.busy) return;
          v.busy = true;
          cx.spawn(async (c) => {
            try {
              if (pin) {
                const saved = shared(pinsKey);
                const keys = pinState(saved).keys.filter((k) => pin.keys.includes(k));
                if (JSON.stringify(keys) !== JSON.stringify(pin.keys)) throw Error("ピン留めの順番が変わりました。");
                setShared(pinsKey,moveListedPin(saved,keys,pin.key,available,dir > 0));
                exit();
                return;
              }
              await call("sidebar.apply", {
                action: "order", layoutOnly: true,
                expectedFolderId:v.nav.folderSource?.folderId,
                entries: [one],
                before: available.before,
                rootRelative: v.nav.root ? available.relative : undefined,
                folderTarget: available.relative.kind === "folder" ? available.relative : undefined,
                ...v.nav.origin,
              });
              exit();
            } catch (e) {
              v.error = String(e);
              v.busy = false;
              c.notify();
            }
          });
        })
          .opacity(available ? 1 : 0.42)
          .py(4),
      );
    }
    return box.child(line()).child(pick("remove", "フォルダーを削除", open("delete"), "warn"));
  }
  if (!one || v.movePicker)
    box.child(small(one ? one.name : items.length + " 件を選択").truncate()).child(line());
  if (v.movePicker) {
    box.child(
      button("back", "‹ 戻る", () => {
        v.movePicker = false;
      }),
    );
    box.child(
      button("new-subfolder", "＋ 新規フォルダー", () => {
        exit();
        openFolder(
          v,
          "new",
          "",
          items.map(({ kind, id, folder, revision }) => ({ kind, id, folder, revision })),
        );
      }),
    );
    for (const { name, current } of folderMoves(items,folders))
      box.child(button("move-" + name, clip((current ? "✓　" : "") + (name || "フォルダーなし")),
        current ? () => {} : act("move", name)).opacity(current ? 0.5 : 1));
    return box;
  }
  if (!batch) box.child(
    pick("window", "新規ウィンドウで開く", () => {
      const tabs = items.filter((x) => x.chat).map(({ chat, name, kind, id }) => ({ chat, name, kind, id }));
      if (!tabs.length) return;
      exit();
      openOverlay({
        mod: "bots",
        kind: "window",
        width: 0.71,
        height: 0.78,
        key: "bots-" + v.host.key + tabs.map((t) => t.chat).join("-"),
        props: { host: v.host.key, binding: v.host, origin: v.nav.origin, tabs },
        keep: true,
      });
    }),
  );
  box.child(line());
  if (one && bots.length) box.child(pick("rename", "名前を変更", profile("rename")));
  if (one?.kind === "room") box.child(pick("rename", "名前を変更", group()));
  if (one) box.child(pinButton(v, one, pick));
  if (!batch) box.child(
    pick("move", "フォルダーに移動　›", () => {
      v.movePicker = true;
    }),
  );
  if (one?.kind === "room") box.child(pick("members", "メンバーを管理…", group()));
  if (one && bots.length) box.child(pick("profile", "ボットの設定…", profile()));
  if (bots.some((b) => !b.paused)) box.child(pick("pause", "ボットを一時停止", act("pause")));
  if (bots.some((b) => b.paused)) box.child(pick("resume", "ボットを再開", act("resume")));
  box.child(line());
  if (one?.home && bots.length)
    box.child(
      pick("path", "パスをコピー", (cx) => {
        cx.write_to_clipboard(one.home);
        exit();
      }),
    );
  if (!one || one.unread) box.child(pick("read", "既読にする", act("read")));
  if (!one || !one.unread) box.child(pick("unread", "未読にする", act("unread")));
  if (items.some((x) => !x.muted)) box.child(pick("mute", "通知をミュート", act("mute")));
  if (items.some((x) => x.muted)) box.child(pick("unmute", "通知のミュートを解除", act("unmute")));
  if (one && bots.length) box.child(line()).child(pick("remove", "ボットを削除", profile("remove"), "warn"));
  if (one?.kind === "room") box.child(line()).child(pick("remove", "グループを削除…", group(true), "warn"));
  if (!one)
    box.child(line()).child(
      pick("dismiss", "選択を解除", () => {
        if (selectionReceipt) setShared(selectionReceipt, "clear");
        exit();
      }),
    );
  return box;
}
export function windowBar(v) {
  const tabs = v.tabs.filter((t) => v.data.chats.some((c) => c.id === t.chat));
  return row()
    .px(9)
    .py(5)
    .flex_none()
    .bg(theme().chrome)
    .child(small("⠿  Bots"))
    .child(
      row(3)
        .id("open-chats")
        .flex_1()
        .min_w(0)
        .overflow_x_scroll()
        .children(
          tabs.map((t) =>
            button(
              "pop" + t.chat,
              clip(
                v.data.chats.find((c) => c.id === t.chat && c.kind === "group")?.title ||
                  v.data.bots.find((b) => b.id === v.data.chats.find((c) => c.id === t.chat)?.bot)?.name ||
                  t.name,
              ),
              (cx) => { if (!v.roomSaving && !v.bindingGroup) v.select(cx, t.chat); },
              v.cid === t.chat ? "selected" : "quiet",
            ).on_mouse_down("left", (_, c) => c.stop_propagation()),
          ),
        ),
    )
    .child(fill().w(8))
    .child(
      button("return", "元のタブへ", () => {
        if (v.roomSaving || v.bindingGroup) return;
        v.openPanel("home", v.cid);
        closeOverlay(String(props().overlay));
      }).on_mouse_down("left", (_, c) => c.stop_propagation()),
    )
    .child(
      button("close", "✕", () => {
        if (!v.roomSaving && !v.bindingGroup) closeOverlay(String(props().overlay));
      }).on_mouse_down("left", (_, c) =>
        c.stop_propagation(),
      ),
    );
}
export function clearSelection(list) {
  list.selected = [];
  list.anchorRow = null;
  list.selectionChange = (list.selectionChange || 0) + 1;
  list.plain = false;
  list.multi = false;
}

export function listState(v) {
  return v.fleet.sidebarList ??= { selected: [], visible: [], focus: new Map() };
}

export function beginRows(v, cx, visible, folders) {
  const list = listState(v);
  const panel = v.fleet.active;
  const key = panel.parentRoom ? rowKey(panel.host.key, "room", panel.parentRoom.id) :
    panel.bot ? rowKey(panel.host.key, "bot", panel.bot.id) : null;
  const active = key ? { key, environment: panel.data.environmentId, root: panel.data.root } : null;
  if (!sameSidebarRow(list.active, active) && list.selected.length === 1 &&
      sameSidebarRow(list.selected[0], list.active)) clearSelection(list);
  list.active = active;
  const retained = retainSelection(visible, list.selected, list.anchorRow);
  if (!selectionUnchanged(list.selected, retained.rows) ||
      (list.anchorRow !== null && !sameSidebarRow(list.anchorRow, retained.anchor))) {
    list.selectionChange = (list.selectionChange || 0) + 1;
  }
  list.selected = retained.rows;
  list.anchorRow = retained.anchor;
  list.visible = visible;
  list.focusKeys = new Set([...visible.map((r) => r.key), ...folders.map((g) => g.key)]);
  syncRowFocus(list, cx);
  return list;
}

export function selectionBar(v, actionButton = button) {
  const list = listState(v);
  return row(3)
    .child(small(list.selected.length + " 件"))
    .child(fill())
    .child(actionButton("all", "全選択", () => {
      list.selected = list.visible.slice();
      list.selectionChange = (list.selectionChange || 0) + 1;
      list.plain = false;
    }))
    .child(actionButton("batch", "操作", () => openRowMenu(v, list.selected), "raised"))
    .child(actionButton("clear", "×", () => clearSelection(list)));
}

function canWrite(v, panel) {
  return v.fleet.panels.includes(panel) && panel.ready && !panel.offline && !panel.closed && panel.rpc;
}

function report(v, error) {
  (v.fleet.active || v).error = String(error);
}

function passedThreshold(event, drag) {
  const zoom = settings()?.zoom || 1;
  return Math.hypot(event.position.x - drag.x, event.position.y - drag.y) >= 4 * zoom;
}

export function dragMove(v, event, cx) {
  const list = listState(v);
  const drag = list.drag;
  if (!drag) return;
  if (event.pressed_button !== "left") {
    list.drag = null;
    cx.notify();
  } else if (!drag.started && passedThreshold(event, drag)) {
    drag.started = true;
    cx.notify();
  }
}

export function target(v, el, item) {
  const list = listState(v);
  return el.on_mouse_move((e, c) => {
    const drag = list.drag;
    if (!drag || e.pressed_button !== "left" || !passedThreshold(e, drag)) return;
    const height = e.bounds?.height;
    const fraction = height ? e.local_position.y / height : 0;
    const place = item.kind === "folder" && !drag.folder && fraction >= 0.25 && fraction <= 0.75
      ? "inside" : fraction < 0.5 ? "before" : "after";
    if (drag.dest?.item.key === item.key && drag.dest?.place === place) return;
    drag.started = true;
    drag.dest = { item, place, origin: item.panel ? sidebarOrigin(item.panel) : null };
    c.notify();
  }).on_hover((hover, c) => {
    if (!hover && list.drag?.dest?.item.key === item.key) {
      list.drag.dest = null;
      c.notify();
    }
  }).when(list.drag?.dest?.item.key === item.key, (e) => {
    const place = list.drag.dest.place;
    if (place === "inside") return e.bg(theme().selected);
    return (place === "after" ? e.border_b_2() : e.border_t_2()).border_color(theme().accent);
  });
}

function startDrag(v, item, e, folder = false) {
  const list = listState(v);
  if (!list.query && !list.preview && !list.folderSaving?.has(item.panel) && item.writable) {
    list.drag = { item, folder, origin: sidebarOrigin(item.panel), x: e.position.x, y: e.position.y };
  }
}

function keyboardPin(v, key, direction) {
  const list = listState(v);
  if (list.query) return false;
  const current = pinsFor(v);
  const visible = list.pinnedKeys;
  const index = visible.indexOf(key);
  const other = visible[index + direction];
  if (index < 0 || !other) return false;
  setPins(v, moveListedPin(current, visible, key, other, direction > 0));
  return true;
}

function rowFocus(v, el, item, open) {
  const focus = listState(v).focus.get(item.key);
  if (!focus) return el;
  return el.track_focus(focus).tab_index(0).on_key_down((event, cx) => {
    const activate = event.keystroke === "enter" || event.keystroke === "space";
    if (activate && event.is_held) {
      cx.stop_propagation();
      return;
    }
    if (event.keystroke === "alt-up" || event.keystroke === "alt-down") {
      if (!keyboardPin(v, item.key, event.key === "up" ? -1 : 1)) return;
    } else {
      if (!activate) return;
      open(cx);
    }
    cx.stop_propagation();
    cx.notify();
  });
}

export function dragFolder(v, el, folder, open) {
  const item = { ...folder, kind: "folder", id: folder.folder, writable: canWrite(v, folder.panel) };
  return target(v, rowFocus(v, el, item, open).on_mouse_down("left", (e) => {
    listState(v).focus.get(item.key)?.focus();
    startDrag(v, item, e, true);
  }), item);
}

function saveFolderDrop(v, c, panel, payload, after) {
  const saving = listState(v).folderSaving ??= new Set();
  if (saving.has(panel)) return;
  saving.add(panel);
  c.spawn(async (ctx) => {
    try {
      if (!canWrite(v, panel)) throw Error("選択した実行先に接続できません。");
      const result = checkWriteResult(await panel.rpc.call("sidebar.apply", payload));
      const origin = sidebarOrigin(panel);
      if (origin.expectedRoot !== payload.expectedRoot || origin.expectedEnvironment !== payload.expectedEnvironment)
        throw Error("一覧の保存先が変更されました。");
      after(result, ctx);
    } catch (error) {
      report(v, error);
    } finally {
      saving.delete(panel);
      if (canWrite(v, panel)) panel.reload(ctx);
      ctx.notify();
    }
  });
}

function switchAfterPosition(v, c, options) {
  const current = sidebarView(v);
  if (options.sort !== "manual" && current.sortChange === options.sortChange && current.sort === options.sort)
    switchToManual(v, c, options.sort);
}

const positionKey = (row) => row.kind + ":" + row.id;

function moveInFolder(v, c, drag, dest, pins, rootPlacement) {
  const list = listState(v);
  const panel = drag.item.panel;
  const { item, place } = dest;
  const selected = list.selected.some((r) => r.key === drag.item.key)
    ? visibleSelection(list.visible, list.selected) : [drag.item];
  const chosen = folderDropMembers(selected, item, place, pins.keys);
  const options = sidebarView(v);
  const manual = options.sort === "manual";
  const placementIn = (folder) => folder
    ? savedFolderMembers(list.folders, list.catalog.rows, panel, folder, manual)
    : hostSavedRoot(list.rootBeforePins, list.catalog.rows, panel, manual);
  const { folder, positional, moving } = folderDrop(chosen, item, place, manual, placementIn);
  if (!canWrite(v, panel) || chosen.some((r) => r.panel !== panel ||
      r.environment !== panel.data.environmentId || r.root !== panel.data.root) ||
      (item.panel && item.panel !== panel)) {
    report(v, Error("フォルダーと移動する行は同じ実行先から選んでください。"));
    return;
  }
  if (positional && chosen.some((r) => r.key === item.key)) return;
  if (!moving.length) return;
  const group = list.folders.find((g) => g.panel === panel && g.folder === folder);
  const members = group?.ordered || [];
  const relative = positional ? { kind: item.kind, id: item.id, after: place === "after" } : undefined;
  const seed = positional && options.sort !== "manual";
  const started = list.selected.slice();
  const change = list.selectionChange;
  saveFolderDrop(v, c, panel, {
    action: "move", layoutOnly: true, folder, ...sidebarOrigin(panel),
    expectedFolderId:panel.data.folderStyles?.find((r) => r.name === folder)?.folderId,
    entries: moving.map(({ kind, id, folder }) => ({ kind, id, folder })),
    relative: folder ? relative : undefined,
    rootRelative: folder ? undefined : rootPlacement?.rootRelative || relative,
    visible: seed && folder ? members.map(positionKey) : undefined,
    ...(seed ? seedVisiblePlacement(list.rootBeforePins, list.folders, panel) : {}),
  }, (_, ctx) => {
    if (list.selectionChange === change && selectionUnchanged(list.selected, started)) clearSelection(list);
    if (folder) setFolderFold(panel, folder, false);
    if (positional) switchAfterPosition(v, ctx, options);
  });
}

function moveFolder(v, c, drag, dest) {
  const panel = drag.item.panel;
  const list = listState(v);
  const target = dest.item;
  if (!canWrite(v, panel) || target.panel !== panel || target.folder && target.kind !== "folder") return;
  const options = sidebarView(v);
  const manual = options.sort === "manual";
  const root = hostSavedRoot(list.rootBeforePins, list.catalog.rows, panel, manual);
  const placement = folderPosition(root.map(positionKey), positionKey(drag.item), positionKey(target), dest.place === "after");
  if (!placement) return;
  const seed = !manual && target.kind !== "folder";
  saveFolderDrop(v, c, panel, {
    action: "order", layoutOnly: true, entries: [{ kind: "folder", id: drag.item.id }], ...sidebarOrigin(panel),
    expectedFolderId:panel.data.folderStyles?.find((r) => r.name === drag.item.id)?.folderId,
    before: placement.before,
    rootRelative: manual || seed ? placement.relative : undefined,
    folderTarget: target.kind === "folder" ? placement.relative : undefined,
    ...(seed ? seedVisiblePlacement(list.rootBeforePins, list.folders, panel) : {}),
  }, (_, ctx) => { if (seed) switchAfterPosition(v, ctx, options); });
}

function switchToManual(v, c, previous) {
  const list = listState(v);
  setSort(v, "manual");
  if (previous === "manual") return;
  const undo = { sort: previous, expires: Date.now() + 8000 };
  list.undo = undo;
  c.spawn(async (cx) => {
    await cx.sleep(8000);
    if (list.undo === undo) {
      list.undo = null;
      cx.notify();
    }
  });
}

export function manualUndo(v, actionButton) {
  const list = listState(v);
  if (!list.undo || list.undo.expires <= Date.now() || sidebarView(v).sort !== "manual") return null;
  const { sort } = list.undo;
  return row()
    .child(small("手動で並べ替え").flex_1())
    .child(actionButton("undo-sort", sorts[sort] + "に戻す", () => setSort(v, sort)));
}

function saveRoot(v, c, drag, dest, { visible, order }) {
  const list = listState(v);
  if (order === visible) return;
  const { sort, sortChange } = sidebarView(v);
  const preview = { keys: order, sort };
  const rankedHosts = new Set(v.fleet.panels.filter((panel) => !hasSavedRoot(panel)));
  const catalog = { ...list.catalog, rows: list.catalog.rows.filter((entry) => rankedHosts.has(entry.panel)) };
  const original = new Map(catalog.rows.map((row) => [row.panel, row]));
  const keep = list.hasPins ? null : new Set(list.visible.map((r) => r.key));
  const moved = sort === "manual" ? drag.item.key : undefined;
  list.preview = preview;
  v.error = "";
  c.spawn(async (ctx) => {
    const touched = new Set();
    try {
      await serializeOrder(async () => {
        const primary = v.fleet.panels[0];
        let chosen = catalog;
        if (rankedHosts.has(primary) && canWrite(v, primary)) {
          const fresh = await Promise.race([
            primary.rpc.call("snapshot", { rail: true }).catch(() => null),
            ctx.sleep(1500).then(() => null),
          ]);
          if (fresh) {
            const latest = sidebarOrigin(primary);
            const initial = original.get(primary);
            if (fresh.environmentId !== latest.expectedEnvironment || fresh.root !== latest.expectedRoot ||
                initial && (fresh.environmentId !== initial.environment || fresh.root !== initial.root))
              throw Error("一覧の保存先が変更されました。もう一度操作してください。");
            if (fresh.sidebarLoose?.length && (drag.item.panel === primary || dest.item.panel === primary))
              throw Error("フォルダーの配置が変わりました。もう一度操作してください。");
            const current = fresh.sidebarLoose?.length ? { rows: [], complete: true } : sidebarRows([primary], primary, fresh);
            const bots = catalog.rows.filter((r) => r.panel !== primary && r.kind === "bot");
            const rooms = catalog.rows.filter((r) => r.panel !== primary && r.kind === "room");
            chosen = { complete: catalog.complete && current.complete, rows: [
              ...current.rows.filter((r) => r.kind === "bot"), ...bots,
              ...current.rows.filter((r) => r.kind === "room"), ...rooms,
            ] };
          }
        }
        if (!canWrite(v, drag.item.panel) || drag.item.environment !== drag.item.panel.data.environmentId ||
            drag.item.root !== drag.item.panel.data.root) throw Error("移動する行の実行先を確認してください。");
        const target = dest.item;
        if (target.environment !== target.panel.data.environmentId || target.root !== target.panel.data.root)
          throw Error("移動先の保存先が変更されました。もう一度操作してください。");
        if (hasSavedRoot(drag.item.panel) || hasSavedRoot(target.panel))
          throw Error("フォルダーの配置が変わりました。もう一度操作してください。");
        const rows = chosen.rows.filter((r) => !hasSavedRoot(r.panel) && (!keep || keep.has(r.key)) &&
          (r.writable || v.fleet.panels.includes(r.panel))).map((r) => ({ ...r, writable: Boolean(r.writable && canWrite(v, r.panel)) }));
        await writeRanks(rows, order, moved, chosen.complete, async (r, payload) => {
          touched.add(r.panel);
          await r.panel.rpc.call("sidebar.apply", { ...payload, expectedEnvironment: r.environment, expectedRoot: r.root });
          if (r.environment !== r.panel.data.environmentId || r.root !== r.panel.data.root) return;
          const [entry] = payload.entries;
          const data = r.kind === "bot" ? r.panel.data.bots : r.panel.data.rooms;
          const live = data.find((row) => row.id === r.id);
          if (live) live.sidebarRank = entry.rank;
        });
      });
      const current = sidebarView(v);
      if (current.sortChange === sortChange && current.sort === sort) switchToManual(v, ctx, sort);
    } catch (error) {
      report(v, error);
    } finally {
      if (list.preview === preview) list.preview = null;
      for (const panel of touched) if (canWrite(v, panel)) panel.reload(ctx);
      ctx.notify();
    }
  });
}

export function finishDrop(v, c) {
  const list = listState(v);
  const drag = list.drag;
  list.drag = null;
  if (!drag?.started) return;
  list.noClick = Date.now() + 160;
  c.notify();
  const dest = drag.dest;
  if (!dest || drag.item.key === dest.item.key || list.query) return;
  const origin = sidebarOrigin(drag.item.panel);
  if (origin.expectedRoot !== drag.origin.expectedRoot || origin.expectedEnvironment !== drag.origin.expectedEnvironment) {
    report(v, Error("一覧の保存先が変更されました。もう一度操作してください。"));
    return;
  }
  if (dest.origin) {
    const current = sidebarOrigin(dest.item.panel);
    if (current.expectedRoot !== dest.origin.expectedRoot || current.expectedEnvironment !== dest.origin.expectedEnvironment) {
      report(v, Error("移動先の保存先が変更されました。もう一度操作してください。"));
      return;
    }
  }
  const pins = pinsFor(v);
  if (pins.keys.includes(drag.item.key)) {
    if (pins.keys.includes(dest.item.key))
      setPins(v, moveListedPin(pins, list.pinnedKeys, drag.item.key, dest.item.key, dest.place === "after"));
    return;
  }
  if (pins.keys.includes(dest.item.key) && dest.place !== "inside") return;
  if (drag.folder) return moveFolder(v, c, drag, dest);
  if (drag.item.folder || dest.item.folder || dest.item.kind === "unfiled") return moveInFolder(v, c, drag, dest, pins);
  const plan = rootDropPlan(list.loose, drag.item, dest.item, dest.place === "after");
  if (plan.mode === "placement") moveInFolder(v, c, drag, dest, pins, plan);
  else if (plan.mode === "rank") saveRoot(v, c, drag, dest, plan);
  else report(v, Error("フォルダーの配置を持つ実行先では、同じ実行先の行の間に移動できます。"));
}

export function entry(v, b, home, kind, body, active, state, actionButton = button, suppressPlainHighlight = false) {
  const list = listState(v);
  const key = rowKey(v.host.key, kind, b.id);
  const item = list.visible.find((r) => r.key === key);
  if (!item) return body;
  const checked = list.selected.some((r) => r.key === key);
  const batching = list.multi || !list.plain && list.selected.length > 0;
  const header = row(4)
    .flex_1()
    .when(batching, (x) => x.child(small(checked ? "☑" : "☐", theme().accent)))
    .child(body);
  const detail = [
    b.name + "　" + (state || "受付中"),
    v.host.name + (item.writable ? "" : " · 切断"),
    (b.agent || "グループ") + "　" + (b.model || ""),
    item.related.length + " 会話　未読 " + item.unread + " 件",
    b.project || b.home || "",
    home?.retry_at ? "再開予定 " + dateTime(home.retry_at) : "",
    "Ctrl で複数選択　Shift で範囲選択",
  ].filter(Boolean).join("\n");
  const open = (c) => {
    if (item.writable && (item.environment !== v.data.environmentId || item.root !== v.data.root)) return;
    v.openSidebarRow(c, kind, b, home);
  };
  const click = (c, event) => {
    if (Date.now() < (list.noClick || 0) || event?.click_count > 1) return;
    const m = event?.modifiers || {};
    const toggle = herdrWindow()?.platform === "macos" ? m.platform : m.control;
    list.selectionChange = (list.selectionChange || 0) + 1;
    if (m.shift || toggle || list.multi) {
      const next = selectedRows(list.visible, list.selected, list.anchorRow?.key, item, m.shift, false);
      list.selected = next.rows;
      list.anchorRow = list.visible.find((row) => row.key === next.anchor) || null;
      list.plain = false;
      return;
    }
    list.selected = [item];
    list.anchorRow = item;
    list.plain = true;
    open(c);
  };
  const el = actionButton(
    kind + b.id, header, click, checked && (batching || !suppressPlainHighlight) ? "selected" : active ? "raised" : "quiet", true,
  )
    .tooltip(detail)
    .when(!item.writable, (e) => e.opacity(0.55))
    .on_mouse_down("right", (_, c) => {
      c.stop_propagation();
      openRowMenu(v, contextSelection(list, item));
      c.notify();
    })
    .on_mouse_down("left", (e) => {
      list.focus.get(key)?.focus();
      startDrag(v, item, e);
    });
  return target(v, rowFocus(v, el, item, open), item);
}
