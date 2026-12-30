const defaults = { needsPermission: true, taskComplete: true, couldNotFinish: true };
export function notificationChoices(bot) {
  let current;
  try {
    current = bot?.notification_prefs
      ? JSON.parse(bot.notification_prefs)
      : bot?.preferences
        ? JSON.parse(bot.preferences).notifications
        : bot?.notifications;
  } catch {}
  const choices = { ...defaults };
  for (const key of Object.keys(defaults))
    if (typeof current?.[key] === "boolean") choices[key] = current[key];
  return choices;
}

// Compare consecutive host snapshots. A saved transcript, an unmute, or a
// change in unread count is not a new completion.
export function notifications(before, data) {
  const calls = [];
  const muted = new Set(data.rooms.filter((r) => r.muted).map((r) => r.id));
  const bots = new Map(data.bots.filter((b) => !b.muted && !b.archived).map((b) => [b.id, b]));
  const chats = new Map(data.chats.map((c) => [c.id, c]));
  const old = new Map(before.chats.map((c) => [c.id, c]));
  const send = (chat, key, label, body) => {
    const bot = bots.get(chat?.bot);
    if (!bot || muted.has(chat.room) || !notificationChoices(bot)[key]) return;
    calls.push({ title: bot.name + "  ·  " + label, body: body || chat.title, level: "info" });
  };
  for (const a of data.approvals)
    if (!before.approvals?.some((r) => r.id === a.id))
      send(chats.get(a.chat), "needsPermission", "操作の許可");
  const seen = new Set();
  for (const q of data.questions) {
    if (seen.has(q.item) || before.questions.some((r) => r.id === q.id)) continue;
    seen.add(q.item);
    const item = data.items.find((x) => x.id === q.item);
    if (item)
      send(chats.get(item.chat) || { bot: item.bot }, "needsPermission", "対応が必要", q.label || q.prompt);
  }
  for (const c of data.chats) {
    const prev = old.get(c.id);
    if (
      !c.result_key ||
      c.running ||
      c.queued ||
      !prev ||
      (prev.result_key === c.result_key &&
        prev.last_delivery === c.last_delivery &&
        !prev.running &&
        !prev.queued)
    )
      continue;
    const type = c.result_key.split(":")[1];
    if (c.last_delivery === "sent") send(c, "taskComplete", "タスク完了");
    if (c.last_delivery === "failed" && ["worker", "automation", "auto"].includes(type))
      send(c, "couldNotFinish", "完了できませんでした");
  }
  return calls;
}

// The action only carries the locally generated contact ID. Do not put
// message content, a public key or a remote-supplied command in a toast.
export function lanNotice(lan, seen) {
  const m = lan?.latest;
  if (!m || !lan.unread || !(m.seq > (seen || 0)) || !/^[a-f0-9]{32}$/.test(m.contact)) return null;
  return {
    title: "LAN の依頼　" + m.sender + " から",
    body: (m.recipient ? m.recipient + " 宛て" : "あなた宛て") + "　·　未読 " + lan.unread + " 件を確認",
    level: "info",
    timeout: 12000,
    action: { name: "bots.lanInbox-" + m.contact },
  };
}

export function lanContact(command) {
  return /^lanInbox-([a-f0-9]{32})$/.exec(command)?.[1];
}
