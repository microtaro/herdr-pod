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
import { notify, openOverlay } from "herdr";
import { bindGroupHost, clearRegisteredGroupPicks, groupCandidates, groupLocation, groupOrigin, groupPickProblem, groupRoster,
  remoteFace, sameGroupOrigin } from "./remote-members.js";
import { filterGroupName, groupPortraits, missingGroup, suggestGroup, orderMembers, groupMode,
  unchangedGroup } from "./group-pick.js";
import { createGroupOnHost } from "./group-write.js";
import { manualOrder, sortRank } from "./sidebar-order.js";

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
  const extras = col().flex_none();
  if (!editing) return extras.child(form("フォルダー", v.inputs.folder));
  extras.child(small("フォルダーを変えるには、左欄のグループを右クリックして移動先を選んでください。"));
  return extras.child(
    row()
      .flex_wrap()
      .children(
        [-1, 1].map((dir) =>
          button("shift-room-" + dir, dir < 0 ? "上へ" : "下へ", (cx) => {
            if (v.roomSaving || v.bindingGroup) return;
            if (!sameGroupOrigin(v.groupDraftOrigin, groupOrigin(v))) {
              v.error = "接続先または保存先が変更されました。もう一度開いてください。";
              return;
            }
            const rooms = manualOrder(v.data.rooms.filter((r) => !r.main)
              .map((r) => ({ ...r, rank: sortRank(r) })));
            const ids = rooms.map((r) => r.id);
            const n = ids.indexOf(v.groupDraftRoom.id);
            if (n < 0 || n + dir < 0 || n + dir >= ids.length) return;
            ids.splice(n, 1);
            ids.splice(n + dir, 0, v.groupDraftRoom.id);
            const expectedRanks = Object.fromEntries(rooms.map((r) => [r.id, r.rank ?? null]));
            v.request(cx, "order", { kind: "room", ids, expectedRanks, ...v.groupDraftOrigin });
          }),
        ),
      ),
  );
}

function groupState(v) {
  const editing = v.roomAction === "room.update",
    thread = v.roomAction === "room.thread";
  const selected = orderMembers(v.savedMembers, v.members);
  const bots = groupCandidates(v, editing || thread,
    editing || thread ? v.groupDraftRoom?.remoteMembers : [], v.groupScope);
  const picked = selected.map((id) => bots.find((b) => b.id === id)).filter(Boolean);
  const name = v.inputs.groupName.value(),
    folder = v.inputs.folder.value().trim();
  const suggestion = !name && !thread ? suggestGroup(picked.map((b) => b.name)) : "";
  const location = groupLocation(picked, editing || thread, v.savedMembers);
  const target = location.target || location.targetHost;
  const isOther = (b) => b.environmentId || b.panelKey;
  const mode = groupMode(
    v.replyMode,
    picked.filter((b) => !isOther(b) || target).map((b) => (target ? b.botId : b.id)),
  );
  const unchanged = editing && unchangedGroup(v.groupDraftRoom?.name, v.savedMembers, name, selected);
  const remote = target ? [] : picked.filter((b) => b.environmentId);
  const needsChat = !thread && remote.find((b) => !b.chatSessionId && !v.savedMembers.includes(b.id));
  const problem =
    picked.length !== selected.length
      ? "メンバーの変更を確認してください"
      : location.problem || missingGroup(name, selected.length, editing || thread, remote.length, v.groupDraftRoom?.name);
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
    target,
    targetHost: location.targetHost,
    targetEnvironment: location.target,
    needsChat,
  };
}

export function groupKey(v, key, cx) {
  const s = groupState(v);
  if (v.removingGroup || v.groupSearchFocused) return false;
  if (key === "tab" && s.suggestion) {
    if (v.roomSaving || v.bindingGroup) return true;
    v.inputs.groupName.set_value(s.suggestion);
    v.inputs.groupName.focus();
  } else if (["enter", "ctrl-enter", "cmd-enter"].includes(key)) saveGroup(v, cx);
  else return false;
  return true;
}

function saveGroup(v, cx) {
  const s = groupState(v);
  if (s.unchanged || s.problem || v.busy || v.roomSaving || v.bindingGroup || v.groupSaved) return;
  if (s.needsChat) {
    v.error = `${s.needsChat.name} と一度チャットを開いてから追加してください`;
    return;
  }
  const action = v.roomAction;
  const destination = s.target ? v.fleet.panels.find((p) =>
    s.targetHost ? p.host.key === s.targetHost : p.host.environmentId === s.targetEnvironment) : v;
  if (!destination?.ready || destination.offline || destination.busy) {
    v.error = "接続先が利用できません";
    return;
  }
  if (destination.data.groupBindingProtocol !== 1 || s.picked.some((bot) =>
      v.groupPickOrigins.has(bot.id) && !v.groupPickOrigins.get(bot.id))) {
    v.error = "保存先を確認できません。対象の実行先の Pod を更新してから開き直してください。";
    return;
  }
  const expected = s.target ? v.groupPickOrigins.get(s.picked[0]?.id) : v.groupDraftOrigin;
  if (!sameGroupOrigin(expected, groupOrigin(destination)) || s.picked.some((bot) =>
      v.groupPickOrigins.has(bot.id) && !sameGroupOrigin(v.groupPickOrigins.get(bot.id), bot.origin))) {
    v.error = "接続先または保存先が変更されました。もう一度開いてください。";
    return;
  }
  const args = {
    room: action !== "room.create" ? v.groupDraftRoom?.id : undefined,
    revision: s.editing ? v.editRevision : undefined,
    name: s.name.trim(),
    folder: s.editing ? undefined : s.folder,
    ...expected,
    ...groupRoster(s.picked, s.target, s.thread, v.groupDraftRoom?.remoteMembers, v.groupPickOrigins),
    mode: s.mode,
  };
  v.roomSaving = true;
  v.error = "";
  cx.spawn(async (c) => {
    try {
      const r = action === "room.create"
        ? await createGroupOnHost(destination, args, c)
        : await destination.rpc.call(action, args);
      v.groupSaved = true;
      v.roomSaving = false;
      if (action==="room.create") v.groupRetry={destination,expected,chat:r.chat,name:r.group?.name||s.name.trim()};
      if (v.mode !== "room" || v.closed) return;
      if (!sameGroupOrigin(expected, groupOrigin(destination)) || destination.closed || destination.offline) {
        v.error = "元の実行先に保存しました。その実行先のグループ一覧から開いてください。";
        return;
      }
      const warnings = [...(r.warnings || []), ...(r.errors || [])];
      if (v.fleet.settings) {
        if (warnings.length) notify({ title: "グループは保存済みです", body: warnings.join("\n") });
        if (action === "room.create") openOverlay({
          mod: "bots", kind: "window", width: 0.71, height: 0.78,
          props: { host: destination.host.key, binding: destination.host,
            groupOpenOrigin: { chat: r.chat, origin: expected },
            tabs: [{ chat: r.chat, name: r.group?.name || s.name.trim() }] },
        });
        v.dismiss();
      } else if (destination === v) {
        if (v.tabs && action === "room.create")
          v.tabs = [...v.tabs, { chat: r.chat, name: r.group?.name || s.name.trim() }];
        v.groupOpenOrigin = { chat: r.chat, origin: expected };
        v.select(c, r.chat);
      } else {
        v.dismiss();
        if (v.active) {
          destination.groupOpenOrigin = { chat: r.chat, origin: expected };
          v.fleet.activate(destination, c, r.chat);
        }
      }
      if (action==="room.create" && !v.fleet.settings) destination.groupRetry=v.groupRetry;
      if (warnings.length) destination.error = warnings.join("\n");
    } catch (e) {
      v.error = v.groupSaved ? "保存済みです。グループはサイドバーから開けます。" + String(e) : String(e);
      if (!v.groupSaved && ["remote_runtime_unavailable", "invalid_runtime_response", "runtime_timeout"].includes(e?.code) &&
          e?.requestSent !== false && !v.error.includes("履歴を確認"))
        v.error += "　再送する前に接続先のグループ一覧を確認してください。";
    } finally {
      v.roomSaving = false;
      if (!destination.closed) destination.reload(c);
      c.notify();
    }
  });
}

function refreshPurposes(v, cx, candidates) {
  const purposes = v.groupPurposes;
  for (const panel of v.fleet.panels) {
    if (!panel.ready || panel.offline || v.groupPurposeHosts.has(panel.host.key) ||
        !candidates.some((b) => panel.host.key === (b.panelKey || v.host.key))) continue;
    v.groupPurposeHosts.add(panel.host.key);
    cx.spawn(async (c) => {
      await c.sleep(0);
      try {
        const { bots } = await panel.rpc.call("bots.roster", { withoutChats: true });
        if (v.mode !== "room" || v.groupPurposes !== purposes) return;
        for (const bot of bots) if (typeof bot.specialty === "string")
          purposes.set(JSON.stringify([panel.host.key, bot.id]), bot.specialty);
        c.notify();
      } catch {
        // The selectable names and the saved roster are independent of purpose text.
      }
    });
  }
}

export function groupDialog(v, cx) {
  const t = theme(),
    s = groupState(v);
  if (v.groupFocusPending) {
    const purposeRoster = v.groupPurposes;
    v.groupFocusPending = false;
    cx.spawn(async (c) => {
      await c.sleep(0);
      if (v.mode !== "room" || v.groupPurposes !== purposeRoster || v.removingGroup ||
          !v.editorFocus.is_focused()) return;
      v.inputs.groupName.focus();
      v.inputs.groupName.set_selected_range({ start: 0, end: v.inputs.groupName.value().length });
      c.notify();
    });
  }
  if (!s.thread && !v.removingGroup) refreshPurposes(v, cx, s.bots);
  const locked = !!(v.busy || v.roomSaving || v.bindingGroup);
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
    const originalRoom = () => {
      if (!locked && sameGroupOrigin(v.groupDraftOrigin, groupOrigin(v)))
        return { room: v.groupDraftRoom.id, ...v.groupDraftOrigin };
      if (!locked) v.error = "接続先または保存先が変更されました。もう一度開いてください。";
      return null;
    };
    dialog
      .child(title(v.groupDraftRoom.name + " を削除"))
      .child(small("メンバーのボットは残ります。グループの履歴を残すか選んでください。"))
      .child(
        button(
          "archive-group",
          "閉じて履歴を残す",
          (cx) => {
            const params = originalRoom();
            if (params) v.confirmAction(
              cx,
              "room.delete",
              params,
              "実行を止めてグループを一覧から取り除きますか？",
            );
          },
          "raised",
        ),
      )
      .child(
        button(
          "delete-group",
          "履歴ごと削除…",
          (cx) => {
            const params = originalRoom();
            if (params) v.removeRecords(cx, "bots.groups.delete", params);
          },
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
        if (!locked) v.roomExtras = !v.roomExtras;
      }),
    )
    .child(button("group-close", "×", () => { if (!locked) v.dismiss(); }).opacity(locked ? 0.45 : 1));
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
          if (locked) return;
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
    if (v.host.primary && !v.groupScope) {
      for (const p of v.fleet.panels) {
        if (p.host.primary || !p.host.machine || p.host.environmentId) continue;
        if (p.offline || !p.ready) {
          body.child(small(p.host.name + (p.offline ? " · 切断" : " · 接続中")));
          continue;
        }
        body.child(button("bind-group-" + p.host.machine,
          v.bindingGroup ? "接続先を確認中…" : p.host.name + " をグループで使う", (cx) => {
            if (locked || v.fleet.savingServer) return;
            const remoteOrigin = groupOrigin(p);
            if (!remoteOrigin || !sameGroupOrigin(v.groupDraftOrigin, groupOrigin(v))) {
              v.error = "接続先の保存先を確認できません。Pod を更新して開き直してください。";
              return;
            }
            v.bindingGroup = true;
            v.error = "";
            cx.spawn(async (c) => {
              try {
                const bound = await bindGroupHost(v, p.host, remoteOrigin, v.groupDraftOrigin);
                v.members = clearRegisteredGroupPicks(v.members, v.groupPickOrigins, s.bots, p.host.key);
                if (bound.warnings?.length) v.error = bound.warnings.join("\n");
              } catch (e) {
                v.error = String(e);
              } finally {
                v.bindingGroup = false;
                v.reload(c);
                c.notify();
              }
            });
          }, "raised").tooltip("登録済みの hc 接続先を Pod に登録して、メンバー候補に追加します"));
      }
    }
    const q = filterGroupName(v.inputs.groupSearch.value());
    if (s.bots.length > 10 || q || (!s.editing && v.groupFilterUsed)) body.child(field(v.inputs.groupSearch));
    if (s.selected.length !== s.picked.length) {
      body.child(button("remove-unavailable-group-picks", "候補にいないボットを選択から外す", () => {
        if (locked) return;
        const shown = new Set(s.picked.map((bot) => bot.id));
        for (const id of v.members) if (!shown.has(id)) v.groupPickOrigins.delete(id);
        v.members = v.members.filter((id) => shown.has(id));
      }));
    }
    const rows = s.bots.filter((b) => filterGroupName(b.name).includes(q));
    const list = col(2)
      .p(4)
      .id("member-list")
      .max_h(286)
      .overflow_y_scrollbar()
      .rounded(9)
      .border_1()
      .border_color(t.border);
    if (!rows.length && q)
      list.child(button("reset-search", "該当なし　検索を解除", () => {
        v.inputs.groupSearch.set_value("");
        v.inputs.groupSearch.focus();
      }));
    else if (!rows.length) list.child(small("選べるボットがいません").px(8));
    let previousHost;
    const showHosts = s.bots.some((b) => b.environmentId || b.panelKey);
    for (const b of rows) {
      const host = b.computer || v.host.name;
      const hostId = b.environmentId || b.panelKey || v.host.key;
      if (showHosts && !s.editing && previousHost !== hostId)
        list.child(small(host).font_semibold().px(8).py(3));
      previousHost = hostId;
      const on = v.members.includes(b.id);
      const blocked = groupPickProblem(v, b, s.picked, s.editing, v.savedMembers);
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
      const purposeHost = b.panelKey || (b.environmentId ? null : v.host.key);
      const purpose = purposeHost && v.groupPurposes.get(JSON.stringify([purposeHost, b.botId || b.id]));
      const description = col(2).flex_1().min_w(0).child(clip(b.name));
      if (blocked || purpose) description.child(small(blocked || purpose).truncate());
      const item = row(10).flex_1().child(picture).child(description);
      if (b.offline) item.child(small("切断"));
      if (showHosts && s.editing) item.child(small(host).truncate());
      if (!s.editing) item.child(small(on ? "☑" : "☐", on ? t.foreground : t.muted).text_size(17));
      list.child(
        button(
          "pick-" + b.id,
          item,
          () => {
            if (locked || blocked) return;
            if (on) {
              v.members = v.members.filter((id) => id !== b.id);
              v.groupPickOrigins.delete(b.id);
            } else {
              v.members.push(b.id);
              if (b.panelKey && !v.savedMembers.includes(b.id)) v.groupPickOrigins.set(b.id, b.origin);
            }
          },
          on ? "raised" : "quiet",
        ).h(42).opacity(blocked ? 0.55 : 1).accessibility_label([b.name, purpose, host, blocked].filter(Boolean).join(" ")),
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
  const disabled = !!s.problem || s.unchanged || locked || v.groupSaved;
  const foot = row(5).flex_none().flex_wrap();
  if (v.groupRetry) foot.child(button("reopen-saved-group", "開くのを再試行", () => {
    const {destination,expected,chat,name}=v.groupRetry;
    if (destination.closed || destination.offline || !sameGroupOrigin(expected,groupOrigin(destination))) {
      v.error="作成した実行先に再接続してから開いてください。";
      return;
    }
    try {
      openOverlay({mod:"bots",kind:"window",width:0.71,height:0.78,
        props:{host:destination.host.key,binding:destination.host,groupOpenOrigin:{chat,origin:expected},tabs:[{chat,name}]}});
      v.dismiss();
    } catch (e) {v.error="保存済みのグループを開けませんでした。"+String(e);}
  }));
  if (s.editing)
    foot.child(
      button("remove-room", small("グループを削除", t.blocked), () => {
        if (locked) return;
        v.editingRemoval = v.removingGroup = true;
        v.editorFocus.focus();
      }).px(3),
    );
  if (s.problem && !narrow && !s.editing) foot.child(small(s.problem).flex_1());
  else foot.child(fill());
  if (s.problem && (narrow || s.editing)) dialog.child(small(s.problem));
  dialog.child(
    foot
      .child(button("cancel-group", "キャンセル", () => { if (!locked) v.dismiss(); }).opacity(locked ? 0.45 : 1))
      .child(
        button("save-group", v.roomSaving ? "保存中…" : s.editing ? "保存" : "作成", (cx) => saveGroup(v, cx), "primary").opacity(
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
    if (v.busy || v.roomSaving || key === room.mode) return;
    const origin = groupOrigin(v);
    if (!origin) {
      v.error = "保存先を確認できません。対象の実行先の Pod を更新してから開き直してください。";
      return;
    }
    v.request(cx, "bots.groups.update", {
      groupId: room.main || room.id,
      revision: (v.parentRoom || room).revision,
      ...origin,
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
