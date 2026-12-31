import { fold } from "./mentions.js";

export const remoteKey = (m) => "remote:" + m.environmentId + ":" + m.botId;

export function groupOrigin(panel) {
  const { environmentId, root, groupBindingProtocol } = panel.data;
  if (groupBindingProtocol === 1 && environmentId && root)
    return { expectedEnvironment: environmentId, expectedRoot: root };
  return null;
}

export function applyGroupInventory(data, inventory) {
  Object.assign(data, inventory, {
    root: inventory.root ?? null,
    environmentId: inventory.environmentId ?? null,
    createProtocol: inventory.createProtocol ?? null,
    wslHost: inventory.wslHost === true,
    groupBindingProtocol: inventory.groupBindingProtocol ?? null,
  });
}

export const sameGroupOrigin = (left, right) => !!left && !!right &&
  left.expectedEnvironment === right.expectedEnvironment && left.expectedRoot === right.expectedRoot;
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
export function otherBots(v, saved = [], includeWithoutHome = false) {
  const result = new Map();
  if (v.host.primary) {
    for (const panel of v.fleet.panels) {
      if (!panel.host.environmentId) continue;
      for (const member of hostMembers(panel))
        if (member.chatSessionId || includeWithoutHome) result.set(member.id, member);
    }
  }
  // An existing member keeps its original home even after a reset on the other computer.
  for (const member of saved) {
    const key = remoteKey(member);
    const old = result.get(key);
    result.set(key, { ...old, ...remoteFace(member), offline: !old || old.chatSessionId !== member.chatSessionId });
  }
  return [...result.values()];
}

function hostMembers(panel) {
  const { environmentId, name, key } = panel.host;
  if (panel.offline || !panel.ready || panel.data.features?.bots === false) return [];
  return panel.data.bots.filter((bot) => !bot.archived).map((bot) => {
    const home = bot.homeSession ||
      panel.data.chats?.find((c) => c.kind === "home" && c.bot === bot.id && !c.closed)?.id;
    const member = remoteFace({
      environmentId, computer: name, botId: bot.id, chatSessionId: home,
      name: bot.name, agent: bot.agent, avatar: bot.face, avatarColor: bot.color,
      avatarOutfit: bot.outfit,
    });
    return { ...member, panelKey: key, origin: groupOrigin(panel),
      id: environmentId ? member.id : JSON.stringify(["host", key, bot.id]) };
  });
}

export function groupCandidates(v, editing = false, saved = [], scope = null) {
  const locals = v.data.bots.filter((b) => !b.archived && (!scope || scope.includes(b.id)));
  if (scope) return locals;
  const members = otherBots(v, saved, true);
  const environments = new Set(members.map((b) => b.environmentId));
  for (const panel of v.fleet.panels) {
    if (panel === v || (panel.host.environmentId && environments.has(panel.host.environmentId))) continue;
    if (editing || v.host.primary) members.push(...hostMembers(panel));
  }
  return locals.concat(members);
}

const pickedHost = (b) => b.environmentId || b.panelKey || null;
const nameCollision = (picked, saved) => picked.some((b, index) =>
  !saved.includes(b.id) && picked.some((other, at) =>
    at !== index && (at < index || saved.includes(other.id)) && fold(b.name) === fold(other.name)));

export function groupLocation(picked, editing, saved = []) {
  const hosts = new Set(picked.map(pickedHost));
  if (!editing && hosts.size === 1 && !hosts.has(null))
    return picked[0].environmentId ? { target: picked[0].environmentId } : { targetHost: picked[0].panelKey };
  if (hosts.size && !hosts.has(null)) return { problem: "このコンピューターのボットを1体以上選んでください" };
  if (hosts.size > 1 && nameCollision(picked, saved))
    return { problem: "同じ名前のボットがいます。名前を変更してください" };
  return {};
}

export function groupPickProblem(v, candidate, picked, editing, saved = []) {
  if (picked.some((b) => b.id === candidate.id)) return "";
  const host = pickedHost(candidate);
  if (editing && !v.host.primary && host && !saved.includes(candidate.id))
    return "グループと同じ実行先のボットを選んでください";
  if (!picked.length && !editing) return "";
  const standalone = (b) => b.panelKey && !b.environmentId;
  if ((editing && standalone(candidate)) || picked.some((b) =>
    pickedHost(b) !== host && (standalone(candidate) || standalone(b))))
    return "この実行先だけでグループを作れます。他の実行先と組むには Mods 設定で登録してください";
  return "";
}

export function groupRoster(picked, target, thread, savedRemote = [], origins = new Map()) {
  if (target) return { members: picked.map((b) => b.botId) };
  const members = picked.filter((b) => !pickedHost(b)).map((b) => b.id);
  if (thread) return { members };
  const remoteBots = picked.filter((b) => b.environmentId).map((b) => ({
    environmentId: b.environmentId, botId: b.botId, chatSessionId: b.chatSessionId, ...origins.get(b.id),
  }));
  return remoteBots.length || savedRemote.length ? { members, remoteBots } : { members };
}

export const pendingPeer = (a) => !a.stopped && a.state !== "failed" && !a.error && !a.reply;
export const askLabel = (a) =>
  a.reply?.kind === "notice"
    ? a.error || "通知"
    : a.reply
      ? a.reply.truncated
        ? "回答（一部省略）"
        : "回答"
      : a.state==="failed" && (!a.stopped || a.error) ? a.error || "送信できませんでした"
        : a.state==="unknown" ? "配信不明 · 後で返信が届く場合があります"
        : a.stopped ? "停止 · 後で返信が届く場合があります"
        : a.error || {sending:"送信中",sent:"回答待ち"}[a.state] || "";

// A mixed room is owned by the primary Pod. A single-host selection
// is still saved by that host (see groupLocation).
export function groupOwner(v) {
  if (v.tabs || v.fleet.fixed) return v;
  const local = v.fleet.panels.find((p) => p.host.primary);
  if (!local?.ready || local.offline || local.data.features?.bots === false) return v;
  return v.host.environmentId || v.host.machine ? local : v;
}

export function groupAvailable(v) {
  const owner = groupOwner(v);
  const candidates = groupCandidates(owner, false, [], groupWindowScope(owner));
  const counts = new Map();
  for (const candidate of candidates) {
    const host = pickedHost(candidate);
    if (counts.has(host)) return true;
    counts.set(host, 1);
  }
  return counts.has(null) && candidates.some((b) => b.environmentId);
}

// Each popped-out conversation window is bound to one host. Its tabs define
// the scope, including the current local seats when a group tab is present.
export function groupWindowScope(v) {
  if (!v.tabs) return null;
  const chats = v.data.chats || [];
  const bots = new Set();
  for (const tab of v.tabs) {
    const chat = chats.find((row) => row.id === tab.chat && !row.closed);
    if (!chat) continue;
    if (chat.room) {
      for (const seat of chats) if (seat.room === chat.room && !seat.closed) bots.add(seat.bot);
    } else bots.add(chat.bot);
  }
  return [...bots];
}

export async function bindGroupHost(local, host, remoteOrigin = null, ownerOrigin = null) {
  if (!local.host.primary || !host.machine || host.environmentId || host.prefix?.length)
    throw Error("Mods 設定で接続先を確認してください");
  const { machines, servers } = await local.rpc.call("servers.list");
  const m = machines.find((m) => m.name === host.machine);
  if (!m?.id || (host.core && host.core !== m.id) || servers.some((s) => s.machine === host.machine))
    throw Error("接続先が変わりました。Mods 設定で確認してください");
  return local.rpc.call("servers.register", {
    kind: "existing", machine: host.machine, core: m.id, name: host.name, cli: host.cli,
    ...ownerOrigin,
    ...(remoteOrigin ? { environmentId: remoteOrigin.expectedEnvironment, remoteRoot: remoteOrigin.expectedRoot } : {}),
  });
}

export function clearRegisteredGroupPicks(members, origins, candidates, hostKey) {
  const obsolete = new Set(candidates.filter((row) => row.panelKey === hostKey && !row.environmentId)
    .map((row) => row.id));
  for (const id of obsolete) origins.delete(id);
  return members.filter((id) => !obsolete.has(id));
}

export function reconcileRegisteredGroupPicks(members, origins, previous, bindings) {
  const replaced = new Map();
  for (const host of previous) {
    if (host.environmentId || !host.machine) continue;
    const bound = bindings.find((entry) => entry.enabled && entry.machine === host.machine &&
      entry.cli === host.cli && (!host.core || entry.core === host.core));
    if (bound) replaced.set(JSON.stringify(["host", host.key]).slice(0, -1) + ",", bound.environmentId);
  }
  return members.filter((id) => {
    for (const [prefix, environment] of replaced) {
      if (id.startsWith(prefix) && origins.get(id)?.expectedEnvironment === environment) {
        origins.delete(id);
        return false;
      }
    }
    return true;
  });
}
