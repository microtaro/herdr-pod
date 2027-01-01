import { profileOrigin, sameEditor } from "./profile.js";
import { followCreation } from "./launch-options.js";

export function hostPinned(panel) {
  return !!((panel.fromOffer && !panel.proposalSource) || panel.pendingTransfer || panel.tabs || panel.fleet.fixed || panel.importFolder || panel.pictureLoading ||
    panel.parts || panel.portrait || panel.importFrom || panel.inputs.oldReply?.value() ||
    panel.importPaths?.length || panel.inputs.source?.value() && panel.inputs.source.value() !== panel.importChoice?.path);
}

export function machineStatus(machine) {
  return { connected: "接続済み", needs_update: "hc の更新が必要", needs_login: "hc のログインが必要",
    connecting: "接続中", unreachable: "切断中" }[machine?.state] || "";
}

export function hostRows(source) {
  const fleet = source.fleet, pinned = hostPinned(source);
  const rows = [];
  for (const panel of fleet.panels) {
    if (pinned && panel !== source) continue;
    const machine = fleet.machines?.machines.find((m) =>
      panel.host.machine && m.name === panel.host.machine && (!panel.host.core || m.id === panel.host.core));
    const incompatible = machine?.state === "needs_update" || machine?.state === "needs_login";
    const blocked = incompatible ? machineStatus(machine)
      : panel.closed || panel.offline
      ? (machine?.state !== "connected" && machineStatus(machine)) || "切断中"
      : !panel.ready ? "接続中"
      : panel.data.features?.bots === false ? "Bots はオフ"
      : source.fromOffer && panel.host.machine && (!panel.host.environmentId || !panel.host.core) ? "Pod は未登録"
      : !profileOrigin(panel) || panel.host.machine && panel.data.createProtocol !== 1 ||
        source.fromOffer && panel.data.offerProtocol !== 1 ? "Pod の更新が必要"
      : "";
    const update = !pinned && panel.host.machine && panel.host.core && blocked === "Pod の更新が必要"
      ? { machine: panel.host.machine, core: panel.host.core } : null;
    rows.push({ panel, blocked, update, reconnect: !!panel.offline && !panel.closed && !pinned && !incompatible });
  }
  return rows.sort((a,b) => Number(!!a.blocked) - Number(!!b.blocked));
}

// Plain hc entries are useful destinations for registration only. They do
// not create usable host panels until the owner confirms the Pod executable.
export function unregisteredHosts(source) {
  if (hostPinned(source)) return [];
  const { panels, machines } = source.fleet;
  return (machines?.machines || []).filter((m) => m.id && !m.temporary && !panels.some((p) =>
    p.host.core === m.id || !p.host.core && p.host.machine === m.name)).map((m) => ({
      machine: m.name, core: m.id,
      reason: machines.servers?.some((r) => r.core === m.id && !r.enabled) ? "無効" : "Pod は未登録",
    }));
}

// Keep the selected owner, route, editor and generation together while a
// remote snapshot is loading. A late result cannot overwrite a newer pick.
export function loadHostChoices(source, target, cx, apply, deadline = null) {
  const editor = source.editorOrigin, rpc = target.rpc, origin = profileOrigin(target);
  if (!origin || target.closed || target.offline || !target.ready || !sameEditor(source)) return;
  const change = { target };
  source.serverTicket = null;
  source.hostChange = change;
  if (source === target) {
    if (source.agentSearchError?.editor === editor && source.error === source.agentSearchError?.message)
      source.error = "";
    source.agentSearchError = null;
  } else source.error = "";
  const current = () => source.hostChange === change && source.active && source.mode === "new" &&
    source.editorOrigin === editor && sameEditor(source) && !source.busy &&
    source.fleet.panels.includes(target) && !target.closed && rpc === target.rpc &&
    JSON.stringify(profileOrigin(target)) === JSON.stringify(origin) &&
    (source === target || source.popup === "host" && !hostPinned(source));
  cx.spawn(async (c) => {
    try {
      const timeout = deadline == null ? 30000 : Math.min(30000,deadline - Date.now());
      if (timeout <= 0) throw Error("接続の確認に時間がかかっています。再試行してください。");
      const snapshot = await Promise.race([
        rpc.call("snapshot", { editor: true, ...origin }),
        c.sleep(timeout).then(() => { throw Error("Agent の検索に時間がかかっています。再試行してください。"); }),
      ]);
      if (!current()) return;
      if (target.offline || snapshot.environmentId !== origin.expectedEnvironment ||
          snapshot.root !== origin.expectedRoot || target.data.features?.bots === false ||
          snapshot.features?.bots !== true || target.host.machine && snapshot.createProtocol !== 1 ||
          !Array.isArray(snapshot.choices?.agents))
        throw Error("ホストが変更されたか、ボットを作成できません。接続と Pod の版を確認してください。");
      apply(snapshot,c);
    } catch (e) {
      if (current() && (source !== target || !source.error)) {
        source.error = String(e);
        if (source === target) source.agentSearchError = { editor, message: source.error };
      }
    } finally {
      if (source.hostChange === change) source.hostChange = null;
      c.notify();
    }
  });
}

export function retryAgents(panel,cx) {
  if (panel.hostChange || panel.busy) return;
  loadHostChoices(panel,panel,cx,(snapshot,c) => {
    panel.data.choices = snapshot.choices;
    panel.data.createProtocol = snapshot.createProtocol;
    panel.data.wslHost = snapshot.wslHost;
    panel.agentOptions = snapshot.choices.agents;
    followCreation(panel, snapshot.choices, c);
  });
}

export function refreshOnReturn(panel,cx,active) {
  const eligible = panel.active && panel.mode === "new" && panel.editorOrigin &&
    (panel.host.wsl || panel.data.wslHost) && !panel.importAgain && !panel.popup &&
    sameEditor(panel) && Array.isArray(panel.agentOptions) && !panel.agentOptions.some(a=>a.installed);
  const left = panel.awayFromAgents;
  panel.awayFromAgents = eligible && active === false ? panel.editorOrigin : null;
  if (eligible && active === true && left === panel.editorOrigin) retryAgents(panel,cx);
}

export function reconnectHost(source, panel, cx) {
  if (panel.connectAttempt || !panel.offline || panel.closed || !source.fleet.panels.includes(panel) || hostPinned(source)) return;
  const attempt = {}, rpc = panel.rpc;
  panel.connectAttempt = attempt;
  panel.connectError = "";
  rpc.retry?.();
  cx.spawn(async (c) => {
    try {
      const env = panel.host.environmentId || panel.data.environmentId;
      const root = panel.data.root;
      const snapshot = await Promise.race([
        rpc.call("bots.connectors.inventory"),
        c.sleep(90000).then(() => { throw Error("接続に時間がかかっています。再接続してください。"); }),
      ]);
      if (rpc !== panel.rpc || panel.closed || panel.connectAttempt !== attempt) return;
      if (!snapshot.environmentId || !snapshot.root || env && snapshot.environmentId !== env ||
          root && snapshot.root !== root) throw Error("保存先が変わりました。管理画面から確認してください。");
      panel.reload(c);
    } catch (error) {
      if (!panel.closed && panel.connectAttempt === attempt) panel.connectError = String(error);
    } finally {
      if (panel.connectAttempt === attempt) panel.connectAttempt = null;
      c.notify();
    }
  });
}

// A settings window may announce one new registration. A name or an
// environment id alone cannot bind a draft after a concurrent edit.
export async function waitForAddedHost(v, cx, ticket, added) {
  const editor = v.editorOrigin, deadline = Date.now() + 30000;
  for (let i = 0; i < 120; i++) {
    await cx.sleep(250);
    if (v.serverTicket !== ticket || !sameEditor(v) || v.editorOrigin !== editor || !v.active ||
        v.mode !== "new" || v.popup !== "host" || hostPinned(v) || v.hostChange) return;
    if (Date.now() >= deadline) break;
    const hosts = v.fleet.machines;
    const saved = hosts?.servers?.find(s => s.environmentId === added.environmentId && s.core === added.core && s.enabled);
    if (!saved || hosts.bindings?.[added.environmentId] !== added.binding) continue;
    const p = v.fleet.panels.find(p => !p.closed && p.host.environmentId === saved.environmentId &&
      p.host.core === saved.core && p.host.cli === saved.cli && p.host.machine === saved.machine);
    if (!p || !p.ready || p.busy || p.offline) continue;
    v.serverTicket = null;
    v.error = "";
    v.moveDraft(p,cx,deadline);
    cx.notify();
    return;
  }
  v.serverTicket = null;
  v.error = "接続を確認できません。ホストを選び直してください。";
  cx.notify();
}
