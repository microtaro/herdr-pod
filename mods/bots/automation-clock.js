import { profileOrigin } from "./profile.js";

// Keep the tab, the dedicated terminal control and schedule::needed in sync.
// A legacy event row may still have a one-time deadline.
function usesClock(job) {
  return job.enabled && (job.days !== "event" || job.deadline != null);
}

function needsTimer(data, github) {
  return github ||
    data.bots.some((b) => b.auto_tidy && !b.paused && !b.archived) ||
    data.chats.some((c) => c.resume_at) ||
    data.jobs.some(usesClock) ||
    data.items.some((x) => x.state === "waiting" && !x.checked);
}

export function timerControl(v) {
  const timer = v.data.timer;
  const active =
    timer &&
    (v.data.separateCore ||
      v.terms.some(
        (t) => t.address === timer.address && t.state === "live" && t.labels?.bots_timer === timer.token,
      ));
  const label = active ? "タブを開いている間だけに戻す"
    : needsTimer(v.data, v.data.github?.connected) ? "タブを閉じても実行する" : null;
  return { active, label };
}

export function armSchedule(v, c) {
  if (v.rail || v.fleet.settings) return;
  const now = Date.now();
  let when = 0;
  const flags = v.data.features;
  const scheduled = flags?.bots !== false && flags?.automations !== false;
  for (const job of scheduled ? v.data.jobs : []) {
    if (!usesClock(job)) continue;
    const at = job.deadline ?? job.wake_at;
    if (at > now && at <= now + 60000 && (!when || at < when)) when = at;
  }
  if (when === v.scheduledAt) return;
  v.scheduleTask?.cancel();
  v.scheduleTask = null;
  v.scheduledAt = when;
  // The ordinary periodic check also handles a sleeping PC or a moved clock.
  if (when)
    v.scheduleTask = c.timer.after(Math.max(1, when - now + 5), (a) => {
      v.scheduledAt = 0;
      v.scheduleTask = null;
      runScheduled(v, a, true);
    });
}

export function runScheduled(v, c, due = false) {
  const flags = v.data.features;
  if (flags?.bots === false) return;
  const github = flags?.github !== false && v.data.github?.connected;
  // A request that hit a usage limit goes on without automations too.
  const limited = v.data.chats.some((chat) => chat.resume_at);
  if (!github && !limited && flags?.automations === false) return;
  const origin=profileOrigin(v), rpc=v.rpc;
  if (!origin || v.offline || v.closed || !v.ready) return;
  const clock=Date.now();
  if (!due && !github && !limited &&
      v.lastScheduleCheck <= clock && clock-v.lastScheduleCheck < 59000) return;
  if (
    !v.rail &&
    needsTimer(v.data, github) &&
    !v.ticking
  ) {
    v.ticking = true;
    v.lastScheduleCheck = clock;
    const valid = () => !v.closed && !v.offline && v.rpc === rpc &&
      JSON.stringify(profileOrigin(v)) === JSON.stringify(origin);
    c.spawn(async (a) => {
      try {
        const timer = v.data.timer;
        if (
          timer &&
          v.terms?.some(
            (t) =>
              t.address === timer.address && t.state === "live" && t.labels?.bots_timer === timer.token,
          )
        )
          return;
        if (!valid()) return;
        const r = await rpc.call("tick",origin);
        if (valid() && r.errors?.length) v.error = r.errors.join("\n");
      } catch (e) {
        if (valid()) v.error = String(e);
      } finally {
        v.ticking = false;
        a.notify();
      }
    });
  }
}
