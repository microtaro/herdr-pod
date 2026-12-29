import { retryDelay } from "./rpc.js";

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

export function roster(data) {
  const rows = [];
  const chats = data.chats.filter((c) => !c.closed);
  const bots = new Set(data.bots.filter((b) => !b.archived).map((b) => b.id));
  for (const b of data.bots) {
    if (!bots.has(b.id)) continue;
    const own = chats.filter((c) => !c.room && c.bot === b.id);
    const home = own.find((c) => c.kind === "home");
    if (home) rows.push({ name: b.name, chat: home.id, unread: own.some((c) => c.unread), bot: b });
  }
  for (const room of data.rooms) {
    if (room.main)continue;
    const ids=new Set(data.rooms.filter(x=>x.main===room.id).map(x=>x.id));
    const seats = chats.filter((c) => (c.room === room.id || ids.has(c.room)) && bots.has(c.bot)).sort((a,b)=>Number(a.room!==room.id)-Number(b.room!==room.id));
    if (seats.length) rows.push({ name: room.name, chat: seats[0].id, unread: seats.some((c) => c.unread) });
  }
  return rows;
}

// This list is display-only, including when the machine is offline at startup.
// Never carry a chat id, message, credential or working directory over from it.
export function remember(data) {
  return JSON.stringify(roster(data).map((r) => ({ name: r.name, group: !r.bot })));
}
export function kept(text) {
  try {
    const rows = JSON.parse(text);
    if (Array.isArray(rows)) return rows.filter((r) => typeof r?.name === "string");
  } catch {}
  return [];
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
  call(method, params = {}) {
    if (method === "orchestration.workerApprovalsUnsubscribe") {
      this.watches.delete(params.subscription);
      return Promise.resolve({});
    }
    return this.local.call("machine.call", {
      machine: this.target.machine, cli: this.target.cli,
      request: this.target.environmentId ? { method, params, destination: this.target.environmentId } : { method, params },
    });
  }
  async subscribe(method, params, update) {
    const key = "machine-" + ++this.sequence;
    const view = await this.call(method, params);
    if (!view.ended) this.watches.set(key, { method, params, update });
    return { ...view, subscriptionId: key };
  }
  async run(cx, changed, failed) {
    let since, delay = 700;
    while (!this.stopped) {
      try {
        const rev = await this.call("machine.watch", { since });
        if (this.stopped) return;
        if (rev !== since) {
          changed(cx, this.offline ? null : rev);
          for (const [key, w] of [...this.watches]) {
            const frame = await this.call(w.method, w.params);
            if (this.watches.has(key)) w.update(frame);
          }
        }
        since = rev;
        this.offline = false;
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
