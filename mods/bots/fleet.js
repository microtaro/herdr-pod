import { retryDelay } from "./rpc.js";
import { sortRank } from "./sidebar-order.js";

// The executable binding is part of a host key. A reused display name must
// not reuse the previous host's selection, cached list or popup actions.
export function catalog(primary, others) {
  const result = [];
  const seen = new Set();
  for (const [i, host] of [primary, ...others].entries()) {
    const { name, cli, machine, wsl } = host;
    if (!name?.trim() || !cli?.trim() || (machine && wsl)) throw Error("hosts.js の設定を確認してください。");
    const identity = [host.core || machine || null, wsl || null, cli, host.prefix || []];
    if (host.environmentId) identity.push(host.environmentId);
    const key = JSON.stringify(identity);
    if (seen.has(key)) throw Error("hosts.js で同じ実行先を複数回指定しています。");
    seen.add(key);
    result.push({ ...host, key, primary: i === 0, windows: /\.exe$/i.test(cli) });
  }
  return result;
}

// A saved hc route owns its alias while registered (including while disabled).
export function configuredHosts(defaults, rows) {
  const extra = defaults.slice(1).filter((h) => !h.machine || !rows.some((r) => r.machine === h.machine));
  return catalog(defaults[0], [...extra, ...rows.filter((r) => r.enabled)]);
}

// Cached parents are display-only. A cached row cannot authorize an action
// or open a conversation: chat IDs, paths and message content are never saved here.
export function remember(data) {
  return JSON.stringify(sidebarCatalog(data).map(({ kind, id, name, created, rank, folder }) => ({
    name, group: kind === "room", id, created, rank, folder,
  })));
}
export function kept(text) {
  try {
    const rows = JSON.parse(text);
    if (Array.isArray(rows)) return rows.flatMap((r) => {
      if (typeof r?.name !== "string") return [];
      const row = { name: r.name, group: r.group === true };
      if (typeof r.id === "string" && r.id) row.id = r.id;
      if (Number.isFinite(r.created)) row.created = r.created;
      if (Number.isSafeInteger(r.rank) && r.rank >= 0) row.rank = r.rank;
      if (typeof r.folder === "string") row.folder = r.folder;
      return [row];
    });
  } catch {}
  return [];
}

function nextRefresh(frame) {
  const view = frame.frames?.[0] || frame.data;
  return Number.isFinite(view?.hostNow) && Number.isFinite(view.nextExpiry)
    ? Date.now() + Math.max(0, view.nextExpiry - view.hostNow) : Infinity;
}

// For a machine reached through hc, the local socket multiplexes calls and
// hc exec carries JSON over stdin. Only a revision wait runs while idle.
export class MachineRuntime {
  constructor(local, target, ownsLocal = true) {
    this.local = local;
    this.ownsLocal = ownsLocal;
    this.target = target;
    this.watches = new Map();
    this.sequence = 0;
  }
  get session() {
    return this.local.session;
  }
  call(method, params = {}, _update, read) {
    if (method === "orchestration.workerApprovalsUnsubscribe") {
      this.watches.delete(params.subscription);
      return Promise.resolve({});
    }
    // Old relays must reject a scoped send before forwarding any message to an alias.
    const connector=method.startsWith("bots.github.") || method.startsWith("bots.links.") ||
      method.startsWith("bots.connectors.") && method!=="bots.connectors.inventory" || method==="bots.connection.set";
    const checked = connector || params?.expectedEnvironment !== undefined || params?.expectedRoot !== undefined ||
      method.startsWith("automation.") || method.startsWith("job.") ||
      method.startsWith("project.") || method.startsWith("bots.memory.") || method.startsWith("bots.tidyUp.") ||
      ["note.read","note.save","history","memory.draft","memory.edit","memory.forget","memory.undo",
        "tidy.undo","local.tidy","local.look","local.policy","bots.lookAround.lookNow","bots.lookAround.set",
        "bots.suggestions.start","bots.suggestions.dismiss","bots.upNext.seen","bots.upNext.unseen","local.seen",
        "suggestion.start","suggestion.accept","suggestion.dismiss"].includes(method) ||
      ["chat.sendChecked", "chat.sendReferenced", "chat.sendGoal", "chat.useForkRun", "chat.fork", "chat.take", "bots.github.send", "bots.update"].includes(method) ||
      (method === "clientWrite.answer" && params.method === "bot.save");
    if (checked && (!params?.expectedEnvironment || !params?.expectedRoot ||
        this.target.environmentId && params.expectedEnvironment !== this.target.environmentId))
      return Promise.reject(Error("接続先と保存先を確認してから開き直してください。"));
    const selected=params?.expectedOfferRoutes;
    if (selected) {
      const own=selected.find(s=>s.environmentId===this.target.environmentId && s.core===this.target.core);
      if (!checked || !own?.runtime || this.offerRuntime!==undefined &&
          (own.runtime.kind!==this.offerRuntime?.kind || own.runtime.id!==this.offerRuntime?.id))
        return Promise.reject(Error("提案先の登録を開き直してください。"));
      params={...params};
      delete params.expectedOfferRoutes;
    }
    return this.local.call(checked ? "machine.callChecked" : "machine.call", {
      machine: this.target.machine, cli: this.target.cli,
      ...(selected ? {expectedOfferRoutes:selected} : {}),
      request: this.target.environmentId ? { method, params, destination: this.target.environmentId } : { method, params },
    }, undefined, read);
  }
  async subscribe(method, params, update) {
    const key = "machine-" + ++this.sequence;
    const view = await this.call(method, params);
    if (!this.stopped && !view.ended) this.watches.set(key, { method, params, update, due: nextRefresh(view) });
    return { ...view, subscriptionId: key };
  }
  async run(cx, changed, failed) {
    let since, delay = 700;
    while (!this.stopped) {
      try {
        const frame = await this.call("machine.watch", { since,
          ...(this.navigationWindow ? {navigationWindow:true} : {}),
          ...(this.target.environmentId ? {watchOfferRuntime:true} : {}) });
        if (this.stopped) return;
        const rev = typeof frame==="string" ? frame : frame.revision;
        const runtime = frame.offerRuntime;
        const restarted=this.offerRuntime!==undefined &&
          (this.offerRuntime?.kind!==runtime?.kind || this.offerRuntime?.id!==runtime?.id);
        this.offerRuntime=runtime;
        const reconnected = this.offline || restarted;
        this.offline = false;
        const reload = rev !== since || reconnected;
        if (reload) changed(cx, reconnected ? null : rev);
        for (const [key, w] of [...this.watches]) {
          if (this.stopped || this.watches.get(key) !== w || (!reload && Date.now() < w.due)) continue;
          const frame = await this.call(w.method, w.params);
          if (this.stopped || this.watches.get(key) !== w) continue;
          if (frame.ended) this.watches.delete(key);
          w.due = nextRefresh(frame);
          w.update(frame);
        }
        since = rev;
        delay = 700;
      } catch (error) {
        if (this.stopped) return;
        this.offline = true;
        since = undefined;
        failed(cx, error);
        await retryDelay(this, cx, delay);
        delay = Math.min(15000, delay * 2);
      }
    }
  }
  close() {
    this.stopped = true;
    this.retry?.();
    this.watches.clear();
    if (this.ownsLocal) this.local.close();
  }
}

// Native pickers can return a WSL UNC path for a Linux project. Only map
// shares belonging to the selected distribution.
export function distributionPath(path, distro) {
  const match=/^\\\\(?:wsl\.localhost|wsl\$)\\([^\\]+)(\\.*)?$/i.exec(path);
  if(!match || !distro)return null;
  if(match[1].toLowerCase()!==distro.toLowerCase())throw Error("選択中の WSL 環境のフォルダーを指定してください。");
  return (match[2] || "\\").replaceAll("\\","/");
}

// Only metadata needed to show a disconnected parent survives a restart.
export function sidebarCatalog(data) {
  const bots = new Map(data.bots.filter((b) => !b.archived).map((b) => [b.id, b]));
  const own = new Map();
  const seats = new Map();
  const threads = new Map();
  for (const r of data.rooms) {
    if (!r.main || r.archived) continue;
    if (!threads.has(r.main)) threads.set(r.main, []);
    threads.get(r.main).push(r);
  }
  for (const c of data.chats) {
    const index = c.room ? seats : own;
    const key = c.room || c.bot;
    if (!index.has(key)) index.set(key, []);
    index.get(key).push(c);
  }
  function entry(kind, x, home, related) {
    return { kind, id: x.id, name: x.name, created: x.created, rank: sortRank(x), folder: x.folder || "", x,
      home, related, unread: related.reduce((count, c) => count + Number(!c.closed && c.unread || 0), 0) };
  }
  const rows = [];
  for (const b of bots.values()) {
    const related = own.get(b.id) || [];
    const home = related.find((c) => c.kind === "home" && !c.closed && c.id);
    if (home) rows.push(entry("bot", b, home, related));
  }
  for (const r of data.rooms) {
    if (r.main || r.archived) continue;
    const primary = (seats.get(r.id) || []).filter((c) => !c.closed && bots.has(c.bot));
    const roomThreads = threads.get(r.id) || [];
    const related = primary.concat(roomThreads.flatMap((thread) =>
      (seats.get(thread.id) || []).filter((c) => !c.closed),
    ));
    const seat = primary.find((c) => !bots.get(c.bot).paused) || primary[0];
    if (seat || r.empty) rows.push(entry("room", r, seat, related.concat(roomThreads.map(({ name }) => ({ title: name })))));
  }
  return rows;
}

export function keptCatalog(savedRows = []) {
  return savedRows.map((r, i) => {
    const kind = r.group ? "room" : "bot";
    const id = r.id || "cached:" + i;
    return { kind, id, name: r.name, created: r.created, rank: r.rank, folder: r.folder || "",
      x: { ...r, id }, related: [], unread: 0 };
  });
}
