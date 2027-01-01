// The list and chat tree share a read-only snapshot in Pod. Reserve separate
// retry slots for compact list reads and active chat reads. Foreground reads
// never wait behind a retry.
const delays = [2000, 4000, 8000, 16000, 30000];
const lists = { active: 0, waiting: [] }, trees = { active: 0, waiting: [] };
// Only the first two jobs of each host may enter the shared tree queue.
// Release on cancellation as well as completion, including hidden panels.
const treesByHost = new Map();
function enqueue(job) {
  if (job.pool === trees) {
    const queue = treesByHost.get(job.host) || [];
    treesByHost.set(job.host, queue);
    if (queue.push(job) > 2) return;
  }
  job.pool.waiting.push(job);
  pump(job.pool);
}

function leaveHost(job) {
  if (job.pool !== trees) return;
  const queue = treesByHost.get(job.host);
  const index = queue?.indexOf(job) ?? -1;
  if (index < 0) return;
  queue.splice(index, 1);
  if (!queue.length) treesByHost.delete(job.host);
  else if (index < 2 && queue.length >= 2) trees.waiting.push(queue[1]);
}

function pump(pool) {
  while (pool.active < 2 && pool.waiting.length) {
    const job = pool.waiting.shift();
    if (!job.ready()) {
      leaveHost(job);
      continue;
    }
    pool.active++;
    let released = false;
    job.run(() => {
      if (released) return;
      released = true;
      leaveHost(job);
      pool.active--;
      pump(pool);
    });
  }
}

function temporary(e) {
  if (["forbidden", "method_not_found", "runtime_environment_changed", "bot_not_found",
    "pairing_refused", "permission_denied", "unauthorized"].includes(e?.code)) return false;
  // The hc bridge can wrap remote failures in a generic RPC error.
  return !/forbidden|method_not_found|runtime_environment_changed|bot_not_found|pairing_refused|permission denied|unauthorized|拒否|未対応|認証|許可|権限|見つかりません|存在しません|保存先|接続先が変|実行先を確認|8 MiB/i.test(String(e));
}

export function snapshotTarget(panel, compact, visible) {
  if (panel.host?.primary !== false || panel.fleet.settings) return null;
  const { rpc, host, navigationStamp, cid, item, page, mode, seq } = panel;
  const { session } = rpc;
  const { root, environmentId } = panel.data;
  // The panel stays read-only until its first successful snapshot, even
  // though machine.watch or the direct socket has already reconnected.
  const live = () => !rpc.stopped && !rpc.closed && !rpc.offline && !rpc.reconnecting &&
    (!panel.offline || (host.machine ? rpc.offline === false : session && rpc.reconnecting === false));
  if (!live() || (environmentId && host.environmentId && environmentId !== host.environmentId)) return null;
  // Before discovery, the runtime itself binds the read to its registered
  // destination. The checked route needs both the root and environment.
  const origin = root && environmentId ? { expectedRoot: root, expectedEnvironment: environmentId } : {};
  const current = () => !panel.closed && !panel.nav && !panel.document && live() &&
    !panel.fleet.settings && panel.host === host &&
    panel.rpc === rpc && rpc.session === session && panel.navigationStamp === navigationStamp &&
    panel.cid === cid && panel.item === item && panel.page === page && panel.mode === mode &&
    panel.data.root === root && panel.data.environmentId === environmentId &&
    compact === (panel.rail || !panel.active);
  return { seq, current, visible, origin, pool: compact ? lists : trees };
}

export function clearSnapshotRetry(panel) {
  const old = panel.snapshotRetry;
  panel.snapshotRetry = null;
  old?.timer?.cancel();
  if (old?.pool) {
    old.pool.waiting = old.pool.waiting.filter(job => job !== old);
    leaveHost(old);
  }
}

// A hidden view holds no timer, socket or slot. Its next visible render
// calls resume(). Recheck the binding once more just before the actual RPC.
export function scheduleSnapshot(panel, cx, target, error, attempt = 0) {
  if (!target || !target.current() || target.seq !== panel.seq || !temporary(error) ||
      attempt >= delays.length || panel.snapshotRetry || panel.reloadPending) return;
  const { pool } = target;
  const job = {
    pool, host: panel.host.key, target, attempt: attempt + 1, hidden: false,
    ready() {
      if (panel.snapshotRetry !== job) return false;
      if (!target.current() || target.seq !== panel.seq || panel.loadingKey) {
        clearSnapshotRetry(panel);
        return false;
      }
      job.hidden = !target.visible();
      return !job.hidden;
    },
    arm(c, delay) {
      job.timer = c.timer.after(delay, ctx => {
        job.timer = null;
        job.context = ctx;
        enqueue(job);
      });
    },
    resume(c) {
      if (!job.hidden || !target.visible()) return;
      job.hidden = false;
      job.arm(c, 0);
    },
    run(release) {
      panel.snapshotRetry = null;
      job.release = release;
      try {
        panel.reload(job.context, false, null, job);
      } catch (e) {
        release();
        throw e;
      } finally {
        if (panel.seq === target.seq) release();
      }
    },
  };
  panel.snapshotRetry = job;
  job.arm(cx, delays[attempt]);
}
