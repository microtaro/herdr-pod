// Row actions also work in the embedded rail, where there is no chat pane.
import { openOverlay, closeOverlay, props, shared, setShared } from "herdr";
import { row, col, button, small, fill, clip, scroll, theme, line } from "./ui.js";
import { dateTime } from "./model.js";

const icons = ["▰", "◆", "●", "★", "✿", "⌂", "⚑", "✦", "☕", "✎", "☀", "⚙"];
/** @type {Array<"" | `#${string}`>} */
const hues = ["", "#4480d0", "#1d948a", "#aa70db", "#d6862c", "#bf536e", "#789c3d"];
export function stylePicker(v) {
  const icon = v.folderIcon || icons[0];
  return col(3)
    .flex_none()
    .child(
      row(2)
        .flex_wrap()
        .children(
          icons.map((x, i) =>
            button(
              "icon" + i,
              x,
              () => {
                v.folderIcon = x;
              },
              x === icon ? "selected" : "quiet",
            ),
          ),
        ),
    )
    .child(
      row(1)
        .flex_wrap()
        .children(
          hues.map((x, i) =>
            button(
              "hue" + i,
              small(x ? "●" : "自", x || theme().foreground),
              () => {
                v.folderColor = x;
              },
              x === v.folderColor ? "selected" : "quiet",
            ),
          ),
        ),
    );
}
export function openRowMenu(v, items) {
  if (!items.length) return;
  openOverlay({
    kind: "popup",
    mod: "bots",
    width: 248,
    height: 354,
    props: { host: v.host.key, nav: { items, folders: v.data.folders || [] } },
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
  box.child(small(items.length === 1 ? items[0].name : items.length + " 件を選択").truncate()).child(line());
  if (v.movePicker) {
    box.child(
      button("back", "‹ 戻る", () => {
        v.movePicker = false;
      }),
    );
    for (const f of ["", ...folders])
      box.child(button("move-" + f, clip(f || "フォルダーなし"), act("move", f)));
    return box;
  }
  box.child(
    button("window", "別ウィンドウで開く", () => {
      const tabs = items.map((x) => ({ chat: x.chat, name: x.name }));
      exit();
      openOverlay({
        mod: "bots",
        kind: "window",
        width: 0.71,
        height: 0.78,
        key: "bots-" + v.host.key + tabs.map((t) => t.chat).join("-"),
        props: { host: v.host.key, tabs },
        keep: true,
      });
    }),
  );
  box.child(
    button("move", "フォルダーへ移動　›", () => {
      v.movePicker = true;
    }),
  );
  if (bots.some((b) => !b.paused)) box.child(button("pause", "受付を一時停止", act("pause")));
  if (bots.some((b) => b.paused)) box.child(button("resume", "受付を再開", act("resume")));
  if (items.some((x) => !x.muted)) box.child(button("mute", "通知をオフ", act("mute")));
  if (items.some((x) => x.muted)) box.child(button("unmute", "通知をオン", act("unmute")));
  box.child(button("read", "既読にする", act("read"))).child(button("unread", "未読に戻す", act("unread")));
  box.child(line()).child(
    button("dismiss", "選択を解除", () => {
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
        v.multi = false;
      }),
    );
}
function toggle(v, e, shift) {
  const sel = v.selectedRows;
  if (shift && sel.length) {
    const first = v.orderedRows.findIndex((r) => r.id === sel[sel.length - 1].id);
    const last = v.orderedRows.findIndex((r) => r.id === e.id);
    if (first >= 0 && last >= 0) {
      for (const r of v.orderedRows.slice(Math.min(first, last), Math.max(first, last) + 1))
        if (!sel.some((x) => x.id === r.id)) sel.push(r);
      return;
    }
  }
  v.selectedRows = sel.some((x) => x.id === e.id) ? sel.filter((x) => x.id !== e.id) : [...sel, e];
}
export function target(v, el, folder, before = "", isFolder = false) {
  return el
    .on_mouse_move((e, c) => {
      const drag = v.dragRows;
      if (!drag || e.pressed_button !== "left") return;
      if (Math.abs(e.position.y - drag.y) + Math.abs(e.position.x - drag.x) < 5) return;
      const key = folder + "\n" + before;
      const next =
        drag.isFolder && !isFolder ? null : { folder, before: drag.isFolder ? folder : before, key };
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
  const moved = drag.entries.map(({ kind, id, folder }) => ({ kind, id, folder }));
  v.noClick = Date.now() + 120;
  if (drag.entries.some((x) => x.id === before)) return;
  v.sort = false;
  v.request(
    c,
    "sidebar.apply",
    { action: drag.isFolder ? "order" : "move", entries: moved, folder, before },
    () => {
      v.selectedRows = [];
      v.multi = false;
      v.fold[folder] = false;
    },
  );
}
export function entry(v, b, home, kind, body, active, state, actionButton = button) {
  const item = {
    kind,
    id: b.id,
    chat: home.id,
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
      if (v.addingRow || v.multi || v.selectedRows.length) {
        toggle(v, item, v.selectRange);
        v.addingRow = false;
        return;
      }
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
