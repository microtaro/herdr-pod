// The list and chat tree share a read-only snapshot in Pod. Reserve separate
// retry slots for compact list reads and active chat reads. Foreground reads
// never wait behind a retry.
const delays = [2000, 4000, 8000, 16000, 30000];
const lists = { active: 0, waiting: [] }, trees = { active: 0, waiting: [] };
function pump(pool) {
  while (pool.active < 2 && pool.waiting.length) {
    const job = pool.waiting.shift();
    if (!job.ready()) continue;
    pool.active++;
    job.run(() => {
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
  if (old?.pool) old.pool.waiting = old.pool.waiting.filter(job => job !== old);
}

// A hidden view holds no timer, socket or slot. Its next visible render
// calls resume(). Recheck the binding once more just before the actual RPC.
export function scheduleSnapshot(panel, cx, target, error, attempt = 0) {
  if (!target || !target.current() || target.seq !== panel.seq || !temporary(error) ||
      attempt >= delays.length || panel.snapshotRetry || panel.reloadPending) return;
  const { pool } = target;
  const job = {
    pool, target, attempt: attempt + 1, hidden: false,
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
        pool.waiting.push(job);
        pump(pool);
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
      } finally {
        if (panel.seq === target.seq) release();
      }
    },
  };
  panel.snapshotRetry = job;
  job.arm(cx, delays[attempt]);
}
