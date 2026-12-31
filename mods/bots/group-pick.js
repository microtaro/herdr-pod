// Group editing keeps existing seats stable, even after deselecting and reselecting.
export function orderMembers(saved, picked) {
  return saved.filter((id) => picked.includes(id)).concat(picked.filter((id) => !saved.includes(id)));
}
export function suggestGroup(names) {
  if (names.length < 2) return "";
  const name =
    names.length <= 3
      ? names.join("、")
      : names.slice(0, 2).join("、") + " ほか " + (names.length - 2) + " 件";
  return name.slice(0, 64).replace(/[\uD800-\uDBFF]$/, "");
}
export function missingGroup(name, count, editing, remote = 0, previousName = null) {
  if (count < (editing ? 1 : 2))
    return editing ? "ボットを選択してください" : "ボットを 2 つ以上選択してください";
  if (count - remote > 32) return "同じ実行先から選べるボットは32体までです";
  if (remote > 31) return "ほかの実行先から選べるボットは31体までです";
  const trimmed = name.trim();
  if (editing && trimmed === previousName) return "";
  if (!trimmed) return "グループに名前を付けてください";
  if (trimmed.length > 64) return "名前は 64 文字以内です";
  return /\p{Cc}/u.test(trimmed) ? "名前に制御文字は使用できません" : "";
}

export const filterGroupName = (value) => value.trim().normalize("NFC").toLowerCase();

export function unchangedGroup(savedName, saved, name, selected) {
  return name.trim() === savedName && saved.length === selected.length &&
    saved.every((id, index) => selected[index] === id);
}
export function groupMode(mode, ids) {
  if (!mode) return ids[0];
  return ids.includes(mode) || mode === "all" || mode === "mention" ? mode : "mention";
}

export function groupRoomLabel(room) {
  return room.main && room.untitled ? "新規スレッド" : room.name;
}

export function groupRoomRename(group, room, origin, initial, value) {
  const name = value.trim();
  if (!origin || !group || !room || room.archived || !name || name === initial.trim()) return null;
  if (room.main === group.id)
    return { op: "bots.groups.renameThread", args: { ...origin, groupId: group.id, threadId: room.id, title: name } };
  if (room.id === group.id && !room.main)
    return { op: "bots.groups.update", args: { ...origin, groupId: group.id, revision: group.revision,
      name: name.slice(0, 64).replace(/[\uD800-\uDBFF]$/, "").trimEnd() } };
  return null;
}

export function groupMemberHome(panel, member) {
  const remote = !!member.environmentId;
  const target = remote ? panel.fleet.panels.find((p) => p.host.environmentId === member.environmentId &&
    p.data.environmentId === member.environmentId) : panel;
  if (!target || target.offline || !target.ready || target.data.features?.bots === false) return null;
  const botId = remote ? member.botId : member.id;
  const bot = target.data.bots.find((entry) => entry.id === botId && !entry.archived);
  const chat = bot && groupHomeChat(target.data, { bot: botId, chat: remote ? member.chatSessionId : undefined });
  if (remote && !member.chatSessionId) return null;
  return chat ? { target, bot, chat } : null;
}

export function groupHomeChat(data, expected) {
  if (data.features?.bots === false || !data.bots.some((bot) => bot.id === expected.bot && !bot.archived)) return null;
  return data.chats.find((chat) => chat.bot === expected.bot && chat.kind === "home" && !chat.closed &&
    (expected.chat === undefined || chat.id === expected.chat)) || null;
}

// A group has one sidebar row. Its rooms each have a different chat per
// member, but only one tab and one draft per conversation in this view.
export function threadRows(data, groupId, hostChat) {
  const rows = new Map();
  for (const room of data.rooms) {
    if ((room.main || room.id) !== groupId || room.archived) continue;
    rows.set(room.id, { room, name: groupRoomLabel(room), unread: false });
  }
  const bots = new Map(data.bots.map((b) => [b.id, b]));
  for (const c of data.chats) {
    const entry = rows.get(c.room),
      b = bots.get(c.bot);
    if (!entry || c.closed || !b || b.archived) continue;
    const old = entry.chat;
    if (
      !old ||
      c.id === hostChat ||
      (old.id !== hostChat &&
        (Number(!!b.paused) - Number(!!bots.get(old.bot).paused) || c.seat - old.seat) < 0)
    )
      entry.chat = c;
    if (c.unread) entry.unread = true;
  }
  return [...rows.values()]
    .filter((r) => r.chat)
    .sort((a, b) => Number(!!a.room.main) - Number(!!b.room.main) ||
      (a.room.threadOrder ?? a.room.created) - (b.room.threadOrder ?? b.room.created));
}

// Positions in the desktop's 28-unit group picture, back to front.
// For a longer roster the last circle counts everyone outside the first pair.
export function groupPortraits(count, tab = false) {
  if (!count) return [];
  if (tab)
    return count === 1
      ? [[0, 0, 0, 12]]
      : [
          [1, 8, 0, 12],
          [0, 0, 0, 12],
        ];
  if (count === 1) return [[0, 4, 4, 20]];
  if (count === 2)
    return [
      [1, 11, 0, 17],
      [0, 0, 10, 18],
    ];
  return [
    [1, 14, 0, 14],
    [0, 0, 3, 15],
    [count === 3 ? 2 : null, 5, 15, 13],
  ];
}
