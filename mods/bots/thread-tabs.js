import { Popup } from "gpui-base";
import { shared, setShared } from "herdr";
import { groupMemberHome, groupRoomLabel, groupRoomRename, threadRows } from "./group-pick.js";
import { groupFace, groupMembers } from "./groups.js";
import { groupOrigin, sameGroupOrigin } from "./remote-members.js";
import { names, status } from "./model.js";
import { avatar, button, clip, col, field, fill, icon, line, row, small, statusColor, theme } from "./ui.js";

// The search input keeps keyboard focus. Only enabled rows are navigable.
export function tabChoices(v, sheet, query) {
  const choices = [];
  let rowIndex = 0;
  sheet.on_key_down((event, c) => {
    if (v.confirm || v.openModels || v.threadRename || !choices.length) return;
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
        if (v.busy || v.offline) return;
        const origin = groupOrigin(v);
        if (!origin) {
          v.error = "保存先を確認できません。対象の実行先の Pod を更新してから開き直してください。";
          return;
        }
        v.threadMenu = "";
        v.requestOpenChat(cx, "bots.groups.newThread", { groupId: parent.id, ...origin });
      }, !v.offline)
        .py(8)
        .tooltip(parent.name + " の新規スレッド");
    };
    if (!q) return sheet.child(newThread());
  } else sheet.child(
    row().px(6).py(3).child(small("チャット").font_semibold()).child(fill())
      .when(!!v.offline, (e) => e.child(small("オフライン"))),
  );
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
    const pick = (c) => {
        v.threadMenu = "";
        switchRoom(v, c, r);
    };
    items.child(v.offline ? label.px(8).py(6) : choice("thread-to-" + r.room.id, label, pick).tooltip(r.name));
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
  const threads = threadRows(v.data, v.parentRoom.id, v.cid);
  if (!threads.some((entry) => entry.room.main)) return clip(v.parentRoom.name).font_semibold();
  const label = row(3).child(clip(v.parentRoom.name).font_semibold()).child(small("⌄"));
  const trigger = button("group-chat-picker", label, () => {
    v.threadMenu = "switch";
    v.editorFocus.focus();
  })
    .px(0)
    .py(0)
    .tooltip("チャットを切り替える");
  return popup(v, trigger, false, threads)
    .min_w(0)
    .w_full();
}

function switchRoom(v, cx, entry) {
  if (v.offline) return;
  if (entry.room.id === v.room.id) return v.cancelSidebarOpen();
  if (!v.openSidebarChat(cx, entry.chat.id, "home", null, null, undefined, undefined, { allowMain: true }))
    v.error = "このチャットを開けませんでした。";
}

export function threadMembers(v, people) {
  const trigger = button("profile-picture", groupFace(people, 36), () => {
    v.threadMenu = v.threadMenu === "members" ? "" : "members";
    if (v.threadMenu) v.editorFocus.focus();
  }).p(0).tooltip("メンバー");
  const popup = Popup.new("thread-members", trigger).anchor("top_left");
  if (v.threadMenu !== "members") return popup;
  const t = theme();
  const list = col(2).id("thread-member-list").max_h(264).overflow_y_scrollbar();
  for (const member of people) {
    const home = groupMemberHome(v, member);
    const state = home && status(home.bot, home.target.data, home.target.terms || []);
    const activity = names[state] || { paused: "一時停止中", missing: "接続を確認", queued: "送信待ち",
      quota: "利用上限", failed: "実行失敗" }[state];
    const name = col(2).flex_1().child(clip(member.name));
    if (activity) name.child(small(activity, statusColor(state)));
    const label = row(8).child(avatar(member, 28)).child(name);
    const open = (c) => {
      v.threadMenu = "";
      const destination = groupMemberHome(v, member);
      if (!destination?.target.openSidebarChat(c, destination.chat.id, "home", null, null, undefined, undefined,
          { allowMain: true, groupHome: { bot: destination.bot.id, chat: destination.chat.id } }))
        v.error = "このボットのホームを開けませんでした。";
    };
    list.child(home ? button("thread-member-" + member.id, label, open) : label.px(8).py(6).opacity(0.6));
  }
  return popup.content(col(4).id("thread-member-menu").w(246).p(6).rounded(8).bg(t.surface)
    .border_1().border_color(t.border).shadow_lg()
    .on_mouse_down_out((event, c) => {
      if (event.button === "left") {
        v.threadMenu = "";
        c.notify();
      }
    })
    .child(small("メンバー " + people.length).px(6).py(4))
    .child(list));
}

function startRename(v, cx, entry) {
  const origin = groupOrigin(v);
  if (!origin || v.offline || v.busy || v.confirm || v.threadRename) return;
  const edit = { room: entry.room.id, group: v.parentRoom.id, initial: entry.name, origin, chat: v.cid };
  v.threadRename = edit;
  v.inputs.threadName.set_value(edit.initial);
  cx.spawn(async (c) => {
    await c.sleep(0);
    if (v.threadRename !== edit || v.closed || !v.active || v.mode !== "home" || v.cid !== edit.chat) return;
    v.inputs.threadName.focus();
    v.inputs.threadName.set_selected_range({ start: 0, end: edit.initial.length });
    c.notify();
  });
}

export function finishThreadRename(v, cx, save, restoreFocus = false) {
  const edit = v.threadRename;
  if (!edit) return false;
  v.threadRename = null;
  if (save && sameGroupOrigin(edit.origin, groupOrigin(v))) {
    const group = v.data.rooms.find((r) => !r.main && !r.archived && r.id === edit.group);
    const room = v.data.rooms.find((r) => r.id === edit.room);
    const value = v.inputs.threadName.value();
    // The same display label may have changed while editing. Keep the initial
    // no-op check and avoid sending the newly current label as a second write.
    const cmd = room && value.trim() !== groupRoomLabel(room) && groupRoomRename(group, room, edit.origin, edit.initial, value);
    if (cmd) v.request(cx, cmd.op, { ...cmd.args, ...v.windowOrigin });
  }
  if (restoreFocus && v.active && v.mode === "home" && v.cid === edit.chat) v.inputs.message.focus();
  cx.notify();
  return true;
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
    const tab = v.threadRename?.room === r.room.id
      ? row(4).px(3).child(groupFace(groupMembers(v), 18, true))
        .child(field(v.inputs.threadName).w(145).h(26).on_key_down((event, c) => {
          if (event.keystroke === "escape" && finishThreadRename(v, c, false, true)) c.stop_propagation();
        }))
      : button("group-to-" + r.room.id, label, (c, event) => {
        if (v.offline) return;
        if (event.click_count === 2) startRename(v, c, r);
        else if (active) v.cancelSidebarOpen();
        else v.select(c, r.chat.id);
      }, "quiet", true)
        .py(3)
        .tooltip(r.name);
    tile.child(tab);
    if (r.room.main && home)
      tile.child(
        button("hide-thread-" + r.room.id, "×", (c) => {
          const next = closed.filter((id) => v.data.rooms.some((room) => room.id === id) && id !== r.room.id);
          setShared(key, [...next, r.room.id]);
          if (active) switchRoom(v, c, home);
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
