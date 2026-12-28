import { Popup } from "gpui-base";
import { shared, setShared } from "herdr";
import { threadRows } from "./group-pick.js";
import { groupFace, groupMembers } from "./groups.js";
import { button, clip, col, field, fill, icon, line, row, small, theme } from "./ui.js";

// The search input keeps keyboard focus. Only enabled rows are navigable.
export function tabChoices(v, sheet, query) {
  const choices = [];
  let rowIndex = 0;
  sheet.on_key_down((event, c) => {
    if (v.confirm || v.openModels || !choices.length) return;
    const next = Math.min(v.tabSearchIndex || 0, choices.length - 1);
    if (event.keystroke === "enter") choices[next].run(c);
    else if (event.keystroke === "down" || event.keystroke === "up") {
      v.tabSearchIndex = Math.max(
        0,
        Math.min(choices.length - 1, next + (event.keystroke === "down" ? 1 : -1)),
      );
      v.tabSearchScroll.scroll_to_item(choices[v.tabSearchIndex].rowIndex);
    } else return;
    c.stop_propagation();
    c.notify();
  });
  return (id, content, run, enabled = true) => {
    const active = enabled && (query || v.tabSearchIndex) && choices.length === (v.tabSearchIndex || 0);
    if (enabled) choices.push({ rowIndex, run });
    rowIndex++;
    return button(id, content, run, active ? "selected" : "quiet");
  };
}

function menu(v, threads, create) {
  const t = theme();
  const parent = v.parentRoom;
  const sheet = col(3)
    .w(Math.min(create ? 316 : 260, Math.max(216, v.width - 28)))
    .max_h(Math.max(165, v.height - 40))
    .bg(t.surface)
    .rounded(10)
    .p(7)
    .id(create ? "thread-menu" : "group-chats")
    .shadow_lg()
    .border_1()
    .border_color(t.border)
    .on_mouse_down_out((e, c) => {
      if (e.button === "left") {
        v.threadMenu = "";
        c.stop_propagation();
        c.notify();
      }
    });
  const q = create ? v.inputs.chatAgentSearch.value().trim().toLowerCase() : "";
  const choice = create ? tabChoices(v, sheet, q) : button;
  let newThread;
  if (create) {
    sheet.child(field(v.inputs.chatAgentSearch)).child(line());
    newThread = () => {
      const add = row(7)
        .flex_1()
        .child(groupFace(groupMembers(v), 21, true))
        .child(clip(parent.name + " の新規スレッド"))
        .child(small("新しく始まります"));
      return choice("new-group-thread", add, (cx) => {
        if (v.busy) return;
        const origin = v.cid;
        v.threadMenu = "";
        v.request(cx, "bots.groups.newThread", { groupId: parent.id }, (r, c) => {
          if (v.cid === origin && v.mode === "home") v.select(c, r.chat);
        });
      })
        .py(8)
        .tooltip(parent.name + " の新規スレッド");
    };
    if (!q) return sheet.child(newThread());
  } else sheet.child(small("チャット").font_semibold().px(6).py(3));
  const items = col(1)
    .id("thread-rows")
    .when(create, (el) => el.track_scroll(v.tabSearchScroll))
    .max_h(Math.min(332, v.height - 118))
    .overflow_y_scrollbar();
  const matches = threads.filter((r) => !q || r.name.toLowerCase().includes(q));
  for (const r of matches) {
    const active = v.room.id === r.room.id;
    const label = row()
      .flex_1()
      .child(small(active ? "✓" : "", t.foreground).w(10))
      .child(icon(r.room.main ? "chats" : "people", 15))
      .child(clip(r.name));
    if (!active && r.unread) label.child(small("●", t.accent));
    items.child(
      choice("thread-to-" + r.room.id, label, (c) => {
        v.threadMenu = "";
        v.showThread(r.room.id);
        if (!active) v.select(c, r.chat.id);
      }).tooltip(r.name),
    );
  }
  if (!matches.length) items.child(small("該当するチャットがありません。").p(7));
  if (newThread) items.child(newThread());
  return sheet.child(items);
}

function popup(v, trigger, create, threads) {
  const key = create ? "add" : "switch";
  const picker = Popup.new("thread-" + key, trigger).anchor("top_left");
  if (v.threadMenu === key) picker.content(menu(v, threads, create));
  return picker;
}

export function threadSwitch(v) {
  const label = row(3).child(clip(v.parentRoom.name).font_semibold()).child(small("⌄"));
  const trigger = button("group-chat-picker", label, () => {
    v.threadMenu = "switch";
    v.editorFocus.focus();
  })
    .px(0)
    .py(0)
    .tooltip("チャットを切り替える");
  return popup(v, trigger, false, threadRows(v.data, v.parentRoom.id, v.cid))
    .min_w(0)
    .w_full();
}

export function threadTabs(v, head) {
  const t = theme();
  const threads = threadRows(v.data, v.parentRoom.id, v.cid);
  const key = v.key("closed-threads");
  const closed = shared(key) || [];
  const home = threads.find((r) => !r.room.main);
  const tabs = row(2).id("group-tabs").min_w(0).overflow_x_scroll();
  for (const r of threads) {
    const active = v.room.id === r.room.id;
    if (r.room.main && !active && closed.includes(r.room.id)) continue;
    const tile = row(0)
      .rounded(7)
      .flex_none()
      .when(active, (e) => e.bg(t.selected));
    const label = row(5)
      .child(groupFace(groupMembers(v), 18, true))
      .child(
        clip(r.name)
          .max_w(130)
          .when(active, (e) => e.font_semibold()),
      );
    if (!active && r.unread) label.child(small("●", t.accent));
    tile.child(
      button("group-to-" + r.room.id, label, (c) => {
        if (!active) v.select(c, r.chat.id);
      })
        .py(3)
        .tooltip(r.name),
    );
    if (r.room.main && home)
      tile.child(
        button("hide-thread-" + r.room.id, "×", (c) => {
          const next = closed.filter((id) => v.data.rooms.some((room) => room.id === id) && id !== r.room.id);
          setShared(key, [...next, r.room.id]);
          if (active) v.select(c, home.chat.id);
        })
          .px(4)
          .py(3)
          .tooltip("タブを閉じる"),
      );
    tabs.child(tile);
  }
  const add = button("thread-add", "＋", () => {
    v.threadMenu = "add";
    v.tabSearchIndex = 0;
    v.inputs.chatAgentSearch.set_value("");
    v.inputs.chatAgentSearch.focus();
  }).tooltip("新規タブ");
  head
    .child(tabs)
    .child(popup(v, add, true, threads))
    .child(fill());
}
