import { fold } from "./mentions.js";

export const remoteKey = (m) => "remote:" + m.environmentId + ":" + m.botId;
export function remoteFace(m) {
  return {
    ...m,
    id: remoteKey(m),
    face: m.avatar || "A1",
    color: m.avatarColor || "#b3dbf4",
    outfit: m.avatarOutfit || "",
  };
}

// Capture the home, never a selected workspace or a Worker's chat.
export function otherBots(v, saved = []) {
  const result = new Map();
  if (v.host.primary) {
    for (const panel of v.fleet.panels) {
      const { environmentId, name } = panel.host;
      if (!environmentId || panel.offline || !panel.ready || panel.data.features?.bots === false) continue;
      for (const bot of panel.data.bots) {
        if (bot.archived) continue;
        const home =
          bot.homeSession ||
          panel.data.chats?.find((c) => c.kind === "home" && c.bot === bot.id && !c.closed)?.id;
        if (!home) continue;
        const m = remoteFace({
          environmentId,
          computer: name,
          botId: bot.id,
          chatSessionId: home,
          name: bot.name,
          agent: bot.agent,
          avatar: bot.face,
          avatarColor: bot.color,
          avatarOutfit: bot.outfit,
        });
        result.set(m.id, m);
      }
    }
  }
  // An existing member keeps its original home even after a reset on the other computer.
  for (const member of saved) {
    const key = remoteKey(member);
    const old = result.get(key);
    result.set(key, { ...remoteFace(member), offline: !old || old.chatSessionId !== member.chatSessionId });
  }
  return [...result.values()];
}

export function groupLocation(picked, editing) {
  const hosts = new Set(picked.map((b) => b.environmentId || null));
  if (!editing && hosts.size === 1 && !hosts.has(null)) return { target: picked[0].environmentId };
  if (hosts.size && !hosts.has(null)) return { problem: "このコンピューターのボットを1体以上選んでください" };
  if (hosts.size > 1 && new Set(picked.map((b) => fold(b.name))).size !== picked.length)
    return { problem: "同じ名前のボットがいます。名前を変更してください" };
  return {};
}

export const pendingPeer = (a) => !a.stopped && a.state !== "failed" && !a.error && !a.reply;
export const askLabel = (a) =>
  a.reply?.kind === "notice"
    ? a.error || "通知"
    : a.reply
      ? a.reply.truncated
        ? "回答（一部省略）"
        : "回答"
      : a.stopped
        ? "停止"
        : a.error ||
          { sending: "送信中", sent: "回答待ち", unknown: "到着を確認中", failed: "送信できませんでした" }[
            a.state
          ] ||
          "";
