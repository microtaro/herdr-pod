import { openFolder } from "./folders.js";
// Row actions also work in the embedded rail, where there is no chat pane.
import { openOverlay, closeOverlay, props, shared, setShared } from "herdr";
import { icon, row, col, button, small, fill, clip, scroll, theme, line } from "./ui.js";
import { pinKey, pinState, movePin, shiftFolder, selectedRows } from "./pins.js";
import { setSort } from "./sidebar-options.js";
import { dateTime } from "./model.js";

export function openFolderMenu(v, name) {
  openOverlay({
    kind: "popup",
    mod: "bots",
    width: 260,
    height: 280,
    props: {
      host: v.host.key,
      nav: { items: [{ id: name, kind: "folder", name }], folders: v.data.folders || [],
        root: v.sort === "manual" ? v.rootRows : null },
    },
  });
}

export function openRowMenu(v, items) {
  if (!items.length) return;
  openOverlay({
    kind: "popup",
    mod: "bots",
    width: 248,
    height: 365,
    props: { host: v.host.key, binding: v.host, nav: { items, folders: v.data.folders || [] } },
  });
}
export function pinsFor(v) {
  return pinState(shared(v.key("pins")));
}
export function pinButton(v, item, action = button) {
  const key = pinKey(item);
  const pinned = pinsFor(v).keys.includes(key);
  return action("toggle-pin", pinned ? "ピン留めを解除" : "ピン留め", () => {
    const state = pinsFor(v);
    const keys = pinned ? state.keys.filter((k) => k !== key) : [...new Set([...state.keys, key])];
    setShared(v.key("pins"), { ...state, keys, folded: pinned && state.folded });
    if (v.nav) closeOverlay(String(props().overlay));
  });
}
export function menu(v, call) {
  const { items, folders } = v.nav;
  const box = scroll("context-actions").gap(2).p(9).size_full();
  const id = String(props().overlay);
  const exit = () => closeOverlay(id);
  const bots = items.filter((x) => x.kind === "bot");
  const act =
    (action, folder = "") =>
    (cx) => {
      if (v.busy) return;
      v.busy = true;
      cx.spawn(async (c) => {
        try {
          const r = await call("sidebar.apply", { entries: items, action, folder });
          if (r.errors?.length) throw Error(r.errors.join("\n"));
          setShared(v.key("selectionReset"), Date.now());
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
        props: { initialHost: v.host.key, shortcut: "room", editRoom: one.id, removeRoom: remove },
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
        props: { initialHost: v.host.key, shortcut: "profile", botId: one.id, initialPage },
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
            props: { initialHost: v.host.key, shortcut: "new", folderName: name },
          });
        }).py(4),
      )
      .child(pick("members", "ボットやグループチャットを追加", open("add")))
      .child(pick("profile", "アイコンを変更", open("icon")))
      .child(pick("rename", "フォルダー名を変更", open("rename")))
      .child(line());
    const order = v.nav.root || folders.map((f) => "folder:" + f);
    for (const dir of [-1, 1]) {
      const available = shiftFolder(order, name, dir);
      box.child(
        button("folder-shift" + dir, dir < 0 ? "↑　上へ移動" : "↓　下へ移動", (cx) => {
          if (!available || v.busy) return;
          v.busy = true;
          cx.spawn(async (c) => {
            try {
              await call("sidebar.apply", {
                action: "order",
                entries: [one],
                before: available.before,
                rootBefore: v.nav.root ? available.rootBefore : undefined,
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
    for (const f of ["", ...folders])
      box.child(button("move-" + f, clip(f || "フォルダーなし"), act("move", f)));
    return box;
  }
  box.child(
    pick("window", "新規ウィンドウで開く", () => {
      const tabs = items.map((x) => ({ chat: x.chat, name: x.name }));
      exit();
      openOverlay({
        mod: "bots",
        kind: "window",
        width: 0.71,
        height: 0.78,
        key: "bots-" + v.host.key + tabs.map((t) => t.chat).join("-"),
        props: { host: v.host.key, binding: v.host, tabs },
        keep: true,
      });
    }),
  );
  box.child(line());
  if (one && bots.length) box.child(pick("rename", "名前を変更", profile("rename")));
  if (one?.kind === "room") box.child(pick("rename", "名前を変更", group()));
  if (one) box.child(pinButton(v, one, pick));
  box.child(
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
        setShared(v.key("selectionReset"), Date.now());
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
              (cx) => v.select(cx, t.chat),
              v.cid === t.chat ? "selected" : "quiet",
            ).on_mouse_down("left", (_, c) => c.stop_propagation()),
          ),
        ),
    )
    .child(fill().w(8))
    .child(
      button("return", "元のタブへ", () => {
        v.openPanel("home", v.cid);
        closeOverlay(String(props().overlay));
      }).on_mouse_down("left", (_, c) => c.stop_propagation()),
    )
    .child(
      button("close", "✕", () => closeOverlay(String(props().overlay))).on_mouse_down("left", (_, c) =>
        c.stop_propagation(),
      ),
    );
}
export function beginRows(v) {
  const reset = shared(v.key("selectionReset"));
  if (reset !== v.lastReset) {
    v.selectedRows = [];
    v.selectionAnchor = null;
    v.plainRow = false;
    v.lastReset = reset;
    v.multi = false;
  }
  v.selectedRows = (v.selectedRows || []).filter((e) =>
    (e.kind === "bot" ? v.data.bots : v.data.rooms).some((x) => x.id === e.id && !x.archived),
  );
  v.orderedRows = [];
}
export function selectionBar(v, actionButton = button) {
  const chosen = v.selectedRows;
  return row(3)
    .child(small(chosen.length + " 件"))
    .child(fill())
    .child(
      actionButton("all", "全選択", () => {
        v.selectedRows = v.orderedRows.slice();
      }),
    )
    .child(actionButton("batch", "操作", () => openRowMenu(v, chosen), "raised"))
    .child(
      actionButton("clear", "×", () => {
        v.selectedRows = [];
        v.selectionAnchor = null;
        v.plainRow = false;
        v.multi = false;
      }),
    );
}
export function target(v, el, folder, before = "", isFolder = false) {
  return el
    .on_mouse_move((e, c) => {
      const drag = v.dragRows;
      if (!drag || e.pressed_button !== "left") return;
      if (Math.abs(e.position.y - drag.y) + Math.abs(e.position.x - drag.x) < 5) return;
      const key = folder + "\n" + before;
      const rootBefore = drag.isFolder && !isFolder && !folder && before
        ? v.rootRows?.find((k) => k === "room:" + before || k === "bot:" + before) : null;
      const next = drag.isFolder && !isFolder && !rootBefore ? null : {
        folder, before: drag.isFolder ? folder : before, key, rootBefore,
      };
      if (drag.dest?.key !== next?.key) {
        drag.dest = next;
        c.notify();
      }
    })
    .when(v.dragRows?.dest?.key === folder + "\n" + before, (e) =>
      e.border_t_2().border_color(theme().accent),
    );
}
export function dragFolder(v, el, id) {
  return target(
    v,
    el.on_mouse_down("left", (e) => {
      v.dragRows = { entries: [{ id, kind: "folder" }], x: e.position.x, y: e.position.y, isFolder: true };
    }),
    id,
    "",
    true,
  );
}
export function finishDrop(v, c) {
  const drag = v.dragRows;
  v.dragRows = null;
  if (drag) c.notify();
  if (!drag?.dest) return;
  const { before, folder } = drag.dest;
  // A change to the mute state need not invalidate an independent drag.
  const state = pinsFor(v);
  const pinned = drag.entries.map(pinKey).filter((k) => state.keys.includes(k));
  if (pinned.length) {
    v.noClick = Date.now() + 120;
    const to = before
      ? state.keys.find((k) => k === "room:" + before || k === "bot:" + before)
      : "folder:" + folder;
    if (pinned.length === drag.entries.length && to) setShared(v.key("pins"), movePin(state, pinned, to));
    return;
  }
  const moved = drag.entries.map(({ kind, id, folder }) => ({ kind, id, folder }));
  v.noClick = Date.now() + 120;
  if (drag.entries.some((x) => x.id === before)) return;
  setSort(v, "manual");
  v.request(
    c,
    "sidebar.apply",
    { action: drag.isFolder ? "order" : "move", entries: moved, folder,
      before: drag.dest.rootBefore ? shiftTargetFolder(v.rootRows, drag.dest.rootBefore, moved[0].id) : before,
      rootBefore: drag.dest.rootBefore || undefined },
    () => {
      v.selectedRows = [];
      v.multi = false;
      v.fold[folder] = false;
    },
  );
}
function shiftTargetFolder(rows, target, self) {
  return rows.slice(rows.indexOf(target)).find((k) => k.startsWith("folder:") && k !== "folder:" + self)?.slice(7) || "";
}
export function entry(v, b, home, kind, body, active, state, actionButton = button) {
  const item = {
    kind,
    id: b.id,
    chat: home.id,
    home: b.home,
    unread: 0,
    name: b.name,
    folder: b.folder,
    muted: b.muted,
    paused: b.paused,
    revision: b.revision,
  };
  v.orderedRows.push(item);
  const checked = v.selectedRows.some((r) => r.id === item.id);
  const header = row(4)
    .flex_1()
    .when(!!(v.multi || v.selectedRows.length), (x) => x.child(small(checked ? "☑" : "☐", theme().accent)))
    .child(body);
  const related = v.data.chats.filter((c) => (kind === "room" ? c.room === b.id : !c.room && c.bot === b.id));
  const unread = related.reduce((n, c) => n + c.unread, 0);
  item.unread = unread;
  const detail = [
    b.name + "　" + (state || "受付中"),
    (b.agent || "グループ") + "　" + (b.model || ""),
    related.length + " 会話　未読 " + unread + " 件",
    b.project || b.home || "",
    home.retry_at ? "再開予定 " + dateTime(home.retry_at) : "",
    "Ctrl で複数選択　Shift で範囲選択",
  ]
    .filter(Boolean)
    .join("\n");
  const select = () => (checked ? v.selectedRows : [item]);
  const el = actionButton(
    kind + b.id,
    header,
    (c) => {
      if (Date.now() < (v.noClick || 0)) return;
      if (v.addingRow || v.multi) {
        const next = selectedRows(v.orderedRows, v.selectedRows,
          v.selectionAnchor, item, v.selectRange, !v.multi && v.plainRow);
        v.selectedRows = next.rows;
        v.selectionAnchor = next.anchor;
        v.plainRow = false;
        v.addingRow = false;
        return;
      }
      v.selectedRows = [];
      v.selectionAnchor = item.id;
      v.plainRow = true;
      v.select(c, home.id);
    },
    checked ? "selected" : active ? "raised" : "quiet",
  )
    .tooltip(detail)
    .on_mouse_down("right", (_, c) => {
      c.stop_propagation();
      openRowMenu(v, select());
    })
    .on_mouse_down("left", (e) => {
      const m = e.modifiers;
      v.addingRow = m.control || m.platform || m.shift;
      v.selectRange = m.shift;
      v.dragRows = { entries: select(), x: e.position.x, y: e.position.y };
    });
  return target(v, el, b.folder, b.id);
}
