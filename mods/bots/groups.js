import {
  row,
  col,
  avatar,
  button,
  fill,
  line,
  clip,
  field,
  form,
  theme,
  small,
  title,
  scroll,
} from "./ui.js";
import { otherBots, groupLocation, remoteFace } from "./remote-members.js";
import { fold } from "./mentions.js";
import { groupPortraits, missingGroup, suggestGroup, orderMembers, groupMode } from "./group-pick.js";

export function groupMembers(v) {
  return v.data.chats
    .filter((c) => c.room === v.room.id && !c.closed)
    .sort((a, b) => a.seat - b.seat)
    .map((c) => v.data.bots.find((b) => b.id === c.bot && !b.archived))
    .filter(Boolean)
    .concat((v.room.remoteMembers || []).map(remoteFace));
}

export function groupFace(bots, size = 36, tab = false) {
  const scale = tab ? 1 : size / 28;
  const box = col(0)
    .relative()
    .flex_none()
    .items_center()
    .justify_center()
    .w(tab ? (bots.length > 1 ? 20 : 12) : size)
    .h(tab ? 12 : size);
  if (!bots.length) return box.child(small("◎"));
  for (const [index, x, y, diameter] of groupPortraits(bots.length, tab)) {
    const d = diameter * scale;
    const face =
      index === null
        ? col(0)
            .size(d)
            .items_center()
            .justify_center()
            .rounded(d / 2)
            .bg(theme().raised)
            .child(
              small("+" + (bots.length - 2), theme().foreground).text_size(
                d * (bots.length > 11 ? 0.36 : 0.48),
              ),
            )
        : avatar(bots[index], d).rounded(d / 2);
    box.child(
      col(0)
        .absolute()
        .left(x * scale)
        .top(y * scale)
        .child(face),
    );
  }
  return box;
}

function more(v, editing) {
  const extras = col().flex_none().child(form("フォルダー", v.inputs.folder));
  if (!editing) return extras;
  return extras.child(
    row()
      .flex_wrap()
      .children(
        [-1, 1].map((dir) =>
          button("shift-room-" + dir, dir < 0 ? "上へ" : "下へ", (cx) => {
            const ids = v.data.rooms.map((r) => r.id);
            const n = ids.indexOf(v.parentRoom.id);
            if (n < 0 || n + dir < 0 || n + dir >= ids.length) return;
            ids.splice(n, 1);
            ids.splice(n + dir, 0, v.parentRoom.id);
            v.request(cx, "order", { kind: "room", ids });
          }),
        ),
      ),
  );
}

function state(v) {
  const editing = v.roomAction === "room.update",
    thread = v.roomAction === "room.thread";
  const selected = orderMembers(v.savedMembers, v.members);
  const bots = v.data.bots
    .filter((b) => !b.archived)
    .concat(otherBots(v, editing || thread ? v.parentRoom?.remoteMembers : []));
  const picked = selected.map((id) => bots.find((b) => b.id === id)).filter(Boolean);
  const name = v.inputs.groupName.value(),
    folder = v.inputs.folder.value().trim();
  const suggestion = !name && !thread ? suggestGroup(picked.map((b) => b.name)) : "";
  const location = groupLocation(picked, editing || thread);
  const mode = groupMode(
    v.replyMode,
    picked.filter((b) => !b.environmentId || location.target).map((b) => (location.target ? b.botId : b.id)),
  );
  const unchanged =
    editing &&
    name.trim() === v.parentRoom?.name &&
    folder === (v.parentRoom?.folder || "") &&
    selected.join() === v.savedMembers.join();
  const problem =
    picked.length !== selected.length
      ? "メンバーの変更を確認してください"
      : location.problem || missingGroup(name, selected.length, editing || thread);
  return {
    editing,
    thread,
    name,
    folder,
    bots,
    picked,
    selected,
    mode,
    suggestion,
    problem,
    unchanged,
    target: location.target,
  };
}

export function groupKey(v, key, cx) {
  const s = state(v);
  if (v.removingGroup) return false;
  if (key === "tab" && s.suggestion) {
    v.inputs.groupName.set_value(s.suggestion);
    v.inputs.groupName.focus();
  } else if (["enter", "ctrl-enter", "cmd-enter"].includes(key)) save(v, s, cx);
  else return false;
  return true;
}

function save(v, s, cx) {
  if (s.unchanged || s.problem || v.busy) return;
  const action = v.roomAction;
  const destination = s.target ? v.fleet.panels.find((p) => p.host.environmentId === s.target) : v;
  if (!destination || destination.offline || destination.busy) {
    v.error = "接続先が利用できません";
    return;
  }
  const remote = s.picked.filter((b) => b.environmentId);
  const args = {
    room: action !== "room.create" ? v.parentRoom?.id : undefined,
    revision: s.editing ? v.editRevision : undefined,
    name: s.name.trim(),
    folder: s.folder,
    members: s.target
      ? s.picked.map((b) => b.botId)
      : s.picked.filter((b) => !b.environmentId).map((b) => b.id),
    remoteBots:
      s.target || s.thread || (!remote.length && !v.parentRoom?.remoteMembers)
        ? undefined
        : remote.map(({ environmentId, botId, chatSessionId }) => ({ environmentId, botId, chatSessionId })),
    mode: s.mode,
  };
  if (destination !== v) {
    v.busy = true;
    cx.spawn(async (c) => {
      try {
        const r = await destination.rpc.call(action, args);
        if (v.mode === "room") {
          v.dismiss();
          if (!v.fleet.settings) v.fleet.activate(destination, c, r.chat);
        }
      } catch (e) {
        v.error = String(e);
      } finally {
        v.busy = false;
        c.notify();
      }
    });
    return;
  }
  v.request(cx, action, args, (r, c) => {
    if (v.mode !== "room") return;
    if (v.fleet.settings) v.dismiss();
    else v.select(c, r.chat);
  });
}

export function groupDialog(v) {
  const t = theme(),
    s = state(v);
  const narrow = v.width < 475;
  const dialog = col(12)
    .w(Math.min(448, Math.max(v.width - 16, 230)))
    .max_h(Math.max(180, v.height - 24))
    .rounded(12)
    .bg(t.surface)
    .p(16)
    .border_1()
    .border_color(t.border);
  if (v.removingGroup && s.editing) {
    dialog
      .child(title(v.parentRoom.name + " を削除"))
      .child(small("メンバーのボットは残ります。グループの履歴を残すか選んでください。"))
      .child(
        button(
          "archive-group",
          "閉じて履歴を残す",
          (cx) =>
            v.confirmAction(
              cx,
              "room.delete",
              { room: v.parentRoom.id },
              "実行を止めてグループを一覧から取り除きますか？",
            ),
          "raised",
        ),
      )
      .child(
        button(
          "delete-group",
          "履歴ごと削除…",
          (cx) => v.removeRecords(cx, "bots.groups.delete", { room: v.parentRoom.id }),
          "warn",
        ),
      )
      .child(
        row()
          .child(fill())
          .child(
            button("cancel-delete", "キャンセル", () => {
              if (v.editingRemoval) {
                v.removingGroup = v.editingRemoval = false;
              } else v.dismiss();
            }),
          ),
      );
    return col(0).flex_1().bg(t.background).items_center().justify_center().child(dialog);
  }
  const header = row()
    .flex_none()
    .child(title(s.editing ? "メンバーを管理" : s.thread ? "新規スレッド" : "新規グループ"))
    .child(fill())
    .child(
      button("group-more", "…", () => {
        v.roomExtras = !v.roomExtras;
      }),
    )
    .child(button("group-close", "×", () => v.dismiss()));
  dialog.child(header);
  const body = col(8).id("group-body").overflow_y_scrollbar();
  if (s.editing)
    body.child(small("グループ内のボットは1つのルームを共有します。")).child(
      row()
        .flex_none()
        .h(v.height < 550 ? 84 : 128)
        .justify_center()
        .child(groupFace(s.picked, v.height < 550 ? 74 : 112)),
    );
  const label = row(8);
  if (s.suggestion)
    label
      .id("group-name-suggestion")
      .key_context("PodGroupName")
      .on_action("pod_accept_group_name", (_, c) => {
        if (groupKey(v, "tab", c)) {
          c.notify();
          c.stop_propagation();
        }
      });
  if (!s.editing)
    label.child(
      col(0)
        .size(38)
        .items_center()
        .justify_center()
        .rounded(6)
        .border_1()
        .border_color(t.border)
        .child(groupFace(s.picked, 28)),
    );
  const name = field(v.inputs.groupName);
  if (s.editing) {
    // GPUI's native editor always lays out text from the left. Let the
    // surrounding row measure the same glyphs, including Japanese and emoji.
    const heading = (el) => el.font_semibold().text_size(21);
    label
      .flex_none()
      .h(48)
      .justify_center()
      .child(
        col(0)
          .relative()
          .h(48)
          .child(
            heading(title(s.name || "グループに名前を付ける"))
              .px(13)
              .truncate()
              .opacity(0),
          )
          .child(heading(name).absolute().inset_0().w_full().h(48).border_0().bg(t.surface)),
      );
  } else label.child(name.flex_1());
  body.child(label);
  if (s.editing) body.child(line());
  const suggestion = row(0)
    .flex_none()
    .h(16)
    .when(s.editing, (el) => el.justify_center());
  if (s.suggestion)
    suggestion.child(
      button(
        "accept-group",
        row(5)
          .child(
            small("「" + s.suggestion + "」を使用")
              .truncate()
              .min_w(0),
          )
          .child(small("Tab").px(4).rounded(3).bg(t.raised)),
        () => {
          v.inputs.groupName.set_value(s.suggestion);
          v.inputs.groupName.focus();
        },
      )
        .h(16)
        .py(0)
        .px(0)
        .min_w(0),
    );
  if (!s.thread) body.child(suggestion);
  if (v.roomExtras) body.child(more(v, s.editing));
  if (!s.thread) {
    body.child(
      row()
        .child("メンバー")
        .child(fill())
        .when(s.selected.length > 0, (el) => el.child(small(s.selected.length + " 件選択"))),
    );
    const q = fold(v.inputs.groupSearch.value().trim());
    if (s.bots.length > 10 || q || (!s.editing && v.groupFilterUsed)) body.child(field(v.inputs.groupSearch));
    const rows = s.bots.filter((b) => fold(b.name).includes(q));
    const list = col(2)
      .p(4)
      .id("member-list")
      .max_h(286)
      .overflow_y_scrollbar()
      .rounded(9)
      .border_1()
      .border_color(t.border);
    if (!rows.length)
      list.child(button("reset-search", "該当なし　検索を解除", () => v.inputs.groupSearch.set_value("")));
    let previousHost;
    const showHosts = s.bots.some((b) => b.environmentId);
    for (const b of rows) {
      const host = b.computer || v.host.name;
      if (showHosts && previousHost !== host) list.child(small(host).font_semibold().px(8).py(3));
      previousHost = host;
      const on = v.members.includes(b.id);
      const picture = col(0).relative().size(24).flex_none().child(avatar(b, 24));
      if (s.editing && on)
        picture.child(
          col(0)
            .absolute()
            .right(-5)
            .bottom(-5)
            .size(15)
            .rounded(8)
            .items_center()
            .justify_center()
            .bg(t.solid)
            .child(small("✓", t.solid_foreground).text_size(10)),
        );
      const item = row(10).flex_1().child(picture).child(clip(b.name));
      if (b.offline) item.child(small("切断"));
      if (!s.editing) item.child(small(on ? "☑" : "☐", on ? t.foreground : t.muted).text_size(17));
      list.child(
        button(
          "pick-" + b.id,
          item,
          () => {
            if (on) v.members = v.members.filter((id) => id !== b.id);
            else v.members.push(b.id);
            if (!v.roomExtras && !q && !s.editing) v.inputs.groupName.focus();
          },
          on ? "raised" : "quiet",
        ).h(42),
      );
    }
    body.child(list);
    if (v.fleet.panels.length > 1)
      body.child(small("このグループの実行先　" + (s.target ? s.picked[0].computer : v.host.name)));
    if (s.editing && s.mode !== v.replyMode) {
      const gone = s.bots.find((b) => b.id === v.replyMode);
      body.child(small((gone?.name || "既定のボット") + " を外すと、メンション時のみ返信します。"));
    }
  }
  dialog.child(body);
  const disabled = !!s.problem || s.unchanged || v.busy;
  const foot = row(5).flex_none().flex_wrap();
  if (s.editing)
    foot.child(
      button("remove-room", small("グループを削除", t.blocked), () => {
        v.editingRemoval = v.removingGroup = true;
        v.editorFocus.focus();
      }).px(3),
    );
  if (s.problem && !narrow && !s.editing) foot.child(small(s.problem).flex_1());
  else foot.child(fill());
  if (s.problem && (narrow || s.editing)) dialog.child(small(s.problem));
  dialog.child(
    foot
      .child(button("cancel-group", "キャンセル", () => v.dismiss()))
      .child(
        button("save-group", s.editing ? "保存" : "作成", (cx) => save(v, s, cx), "primary").opacity(
          disabled ? 0.45 : 1,
        ),
      ),
  );
  return col(0).flex_1().bg(t.background).items_center().justify_center().child(dialog);
}

export function replyLabel(v, bots, audience) {
  if (v.drafts.stale(v.room, bots)) return "宛先を再確認";
  if (audience.invalid) return "メンションを修正";
  if (v.drafts.state.members.length) return "今回のみ　" + v.drafts.state.members.length + " 件";
  if (audience.explicit)
    return (
      "返信: " +
      (audience.bot?.name ||
        (audience.ids.length === bots.length
          ? "すべてのボット · " + bots.length
          : audience.ids.length + " 件のメンション"))
    );
  return (
    "返信: " +
    (v.room.mode === "mention"
      ? "メンションのみ"
      : v.room.mode === "all"
        ? "全員"
        : bots.find((b) => b.id === v.room.mode)?.name || "メンションのみ")
  );
}

export function replyPicker(v) {
  const room = v.room,
    bots = groupMembers(v);
  const multi = v.replyPopup === "custom";
  const members = v.drafts.stale(room, bots) ? [] : v.drafts.state.members;
  const menu = col(2)
    .p(6)
    .rounded(10)
    .bg(theme().surface)
    .border_1()
    .border_color(theme().border)
    .w_full()
    .h(Math.min((multi ? 80 : 150) + bots.length * 37, Math.max(126, v.height - 110)))
    .id("reply-choices")
    .on_mouse_down("left", (_, cx) => cx.stop_propagation())
    .on_click((_, cx) => cx.stop_propagation())
    .overflow_y_scrollbar();
  const choose = (cx, key) => {
    v.drafts.target([]);
    v.replyPopup = "";
    if (key === room.mode) return;
    v.request(cx, "bots.groups.update", {
      groupId: room.main || room.id,
      revision: room.revision,
      replyMode:
        key === "all"
          ? { kind: "all" }
          : key === "mention"
            ? { kind: "mentions" }
            : { kind: "bot", botId: key },
    });
  };
  const option = (key, name, bot) => {
    const on = multi ? members.includes(key) : room.mode === key;
    const r = row()
      .flex_1()
      .child(small(on ? "✓" : "　", theme().foreground));
    if (bot) r.child(avatar(bot, 20));
    return button("audience-" + key, r.child(clip(name)), (cx) => {
      if (!multi) return choose(cx, key);
      v.drafts.target(on ? members.filter((id) => id !== key) : [...members, key], room.revision);
    });
  };
  menu.child(
    small(multi ? "今回だけ送る宛先" : "既定で返信するボット")
      .px(8)
      .py(4),
  );
  if (!multi)
    menu
      .child(option("all", "◎　すべてのボット"))
      .child(option("mention", "＠　メンションされたときのみ"))
      .child(line());
  for (const b of bots)
    if (multi || !b.environmentId)
      menu.child(option(b.id, b.computer ? b.name + " · " + b.computer : b.name, b));
  menu.child(line()).child(
    button("custom-targets", multi ? "完了" : "今回だけ複数選択…", () => {
      v.replyPopup = multi ? "" : "custom";
    }),
  );
  return menu.on_mouse_down_out((e, cx) => {
    if (e.button === "left") {
      v.replyPopup = "";
      cx.stop_propagation();
      cx.notify();
    }
  });
}
