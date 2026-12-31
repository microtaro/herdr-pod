export const frequencies = [
  ["hourly", "毎時"],
  ["daily", "毎日"],
  ["weekdays", "平日"],
  ["weekly", "毎週"],
  ["cron", "カスタム cron"],
  ["rrule", "RRULE"],
  ["once", "1 回だけ"],
  ["event", "ローカルイベント"],
];
export function scheduleText(j) {
  if (!j.deadline && j.days !== "event" && j.dtstart >= 253370764800000) return "時刻指定なし";
  if (["cron", "rrule", "event", "once"].includes(j.days)) return j.at;
  if (j.days === "hourly") return "毎時 " + j.at.slice(3) + " 分";
  return (frequencies.find(([id]) => id === j.days)?.[1] || "") + " " + j.at;
}

// A legacy local schedule may have no definition. An edit must not silently
// move it to a new chat or replace its launch parameters.
export function draftFor(job, chat, bot) {
  const d = JSON.parse(job?.definition || "{}");
  const project = !!chat?.projectTarget || (!d.bot && !!(d.workspaceMode || d.repo || d.workspace));
  const setup = d.bot?.agentSetup;
  const agent = setup?.agent || (d.bot && bot?.agent) || d.agentId || chat?.agent || bot?.agent || "";
  return {
    id: job?.id,
    version: job?.version,
    chat: job?.chat || chat?.id,
    definition: d,
    title: job?.title || "",
    prompt: job?.prompt || "",
    days: job?.days || "weekdays",
    at: job?.at || "09:00",
    day: 1,
    savedChat: d.bot?.chat || null,
    ...restoredTime(job),
    timezone: job?.timezone || "",
    enabled: !!job?.enabled,
    kind: job?.kind || "normal",
    item: job?.item ?? null,
    grace: job ? (job.grace ?? (job.catchup ? 1440 : 0)) : 720,
    precheck: d.precheck?.command || "",
    timeout: String(d.precheck?.timeoutSeconds || 60),
    destination: project ? "project" : d.bot?.chat ? "saved" : d.bot?.runsIn || (!job && chat?.kind === "home" ? "new" : "chat"),
    results: d.bot?.resultsTo?.channel !== undefined ? "channel" :
      d.bot?.resultsTo?.linearIssue !== undefined ? "linear" : d.bot?.resultsTo || "chat",
    place: d.bot?.resultsTo?.channel ?? d.bot?.resultsTo?.linearIssue ?? "",
    react: d.bot?.letBotReact === true,
    reuse: !!d.reuseSession,
    projectMode: d.workspaceMode || "existing",
    permission: d.launchPreferences?.permissionMode || "standard",
    baseBranch: d.baseBranch || "",
    args: d.agentArgs || d.extraAgentArgs || "",
    agent: agent === "antigravity" ? "agy" : agent,
    dedicated: !!setup,
    model: setup?.launch?.model ?? setup?.model ?? "",
    effort: setup?.launch?.options?.effort ?? setup?.launch?.options?.reasoningEffort ?? setup?.launch?.effort ?? setup?.effort ?? "",
  };
}

// UI-only state never changes the write identity or enables Save.
export function scheduleIntent(d) {
  const fields = { ...d };
  for (const key of ["custom","eventName","checkOpen","customWarning","savedChat"]) delete fields[key];
  if (fields.days !== "weekly") fields.day = 1;
  if (!fields.precheck?.trim()) fields.timeout = "60";
  if (!["channel","linear"].includes(fields.results)) fields.place = "";
  return JSON.stringify(fields);
}
export function saveSchedule(d, chat, bot, initial = null) {
  if (!chat || !bot || !d.title.trim() || !d.prompt.trim())
    throw Error("対象の会話、名前、実行内容を入力してください。");
  const def = d.definition;
  const p = {
    title: d.title.trim(),
    prompt: d.prompt,
    at: d.at.trim(),
    days: d.days,
    timezone: d.timezone.trim(),
    timezoneExplicit: !!d.timezone.trim(),
    enabled: d.enabled,
    item: d.item,
    catchup: false,
    missedRunGraceMinutes: d.grace || null,
  };
  if (d.precheck.trim()) {
    const limit = Number(d.timeout);
    if (!Number.isInteger(limit) || limit < 1 || limit > 600)
      throw Error("事前チェックの上限は 1 から 600 秒で指定してください。");
    p.precheck = { command: d.precheck, timeoutSeconds: limit };
  } else if (def.precheck) p.precheck = null;
  if (d.id) {
    const prior = def.bot;
    const changed = (keys) => !initial || keys.some(k => initial[k] !== d[k]);
    if (prior && changed(["destination","results","place","react","agent","model","effort","dedicated"])) {
      const updated = resultTarget(d, bot, initial);
      if (JSON.stringify(updated) !== JSON.stringify(prior)) p.bot = updated;
    }
    if (initial) {
      for (const key of ["title", "prompt", "enabled", "item"])
        if (d[key] === initial[key]) delete p[key];
      if (d.grace === initial.grace) delete p.missedRunGraceMinutes;
      if (d.precheck === initial.precheck && d.timeout === initial.timeout) delete p.precheck;
      if (d.timezone === initial.timezone) {
        delete p.timezone;
        delete p.timezoneExplicit;
      }
      delete p.catchup;
      delete p.at;
      delete p.days;
      if (initial.days !== d.days || initial.at !== d.at || (d.days === "weekly" && initial.day !== d.day)) {
        setRule(p, d);
        if (initial.days === "event" && d.days === "once") throw Error("イベントと単発の時刻は併用できません。");
        if ((initial.days === "event" || initial.days === "never") && !d.timezone.trim()) p.timezone = clientZone();
      }
    }
    if (chat?.projectTarget && d.permission !== (def.launchPreferences?.permissionMode || "standard"))
      p.launchSetupPatch = { choices: { permissionMode: d.permission } };
    return { op: "automation.update", params: { id: d.id, expectedVersion: d.version, updates: p } };
  }
  if (!chat.projectTarget) p.chat = chat.id;
  p.kind = d.kind;
  if (d.destination === "project") {
    if (!bot.project) throw Error("設定でプロジェクトをリンクしてください。");
    p.repo = bot.project;
    p.workspaceMode = d.projectMode;
    p.agentId = d.agent;
    if (d.projectMode === "existing") {
      p.workspace = bot.project;
      p.reuseSession = d.reuse;
    } else if (d.baseBranch.trim()) p.baseBranch = d.baseBranch.trim();
    if (chat.projectTarget && d.permission !== "standard") {
      p.launchSetupPatch = { choices: { permissionMode: d.permission } };
      if (d.args.trim()) p.launchSetupPatch.arguments = { kind: "value", value: d.args.trim() };
    } else if (d.args.trim()) p.extraAgentArgs = d.args.trim();
  } else if (d.kind === "normal") {
    p.bot = resultTarget(d, bot);
    p.agentId = d.agent;
    p.workspaceMode = "existing";
  }
  if (initial && d.kind === "normal" && !["once", "event"].includes(d.days)) {
    setRule(p, d);
    p.name = p.title;
    delete p.title;
    delete p.at;
    delete p.days;
    if (p.bot) delete p.chat;
    if (!p.timezone) p.timezone = clientZone();
  }
  if (d.creationKey) p.creationKey = d.creationKey;
  return { op: "automation.create", params: p };
}

export const examples = [
  { title: "平日のリポジトリ監査", days: "weekdays", at: "09:00", day: 1, grace: 720,
    prompt: "リポジトリの依存関係、テストの失敗、静的検査の結果、未完了の変更を確認し、リスクと次の対処をまとめてください。" },
  { title: "リリース準備状況", days: "weekly", at: "14:00", day: 4, grace: 1440,
    prompt: "リリースを妨げる問題、未統合の変更、検証漏れ、資料の不足を確認し、リリース可否を簡潔に報告してください。" },
  { title: "毎日の変更レビュー", days: "daily", at: "16:30", day: 1, grace: 180,
    prompt: "最近の変更を調べ、正しさ、操作性の退行、テスト漏れを確認し、必要な対応を短くまとめてください。" },
  { title: "毎時キューチェック", days: "hourly", at: "00:15", day: 1, grace: 30,
    prompt: "滞った仕事、古い生成物、検証の失敗を調べ、人が対応する必要のある問題だけを報告してください。" },
];
const week = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];
export function clientZone() {
  try { return Intl.DateTimeFormat().resolvedOptions().timeZone || ""; } catch { return ""; }
}
function restoredTime(job) {
  if (!job) return {};
  if (job.days !== "event" && !job.deadline && job.dtstart >= 253370764800000) return { days: "never", at: "" };
  if (job.days !== "rrule") return {};
  const parts = job.at.toUpperCase().split(";").filter(Boolean);
  const r = Object.fromEntries(parts.map((x) => x.split("=")));
  const days = r.BYDAY?.split(",");
  const preset = r.FREQ === "WEEKLY"
    ? days?.length === 5 && week.slice(1,6).every((d) => days.includes(d)) ? "weekdays"
      : days?.length === 1 && week.includes(days[0]) ? "weekly" : null
    : ["DAILY", "HOURLY"].includes(r.FREQ) ? r.FREQ.toLowerCase() : null;
  if (!preset || parts.length !== Object.keys(r).length ||
      Object.keys(r).some((k) => !["FREQ","BYDAY","BYHOUR","BYMINUTE"].includes(k)))
    return { customWarning: true };
  return { days: preset, at: String(r.BYHOUR ?? 9).padStart(2, "0") + ":" + String(r.BYMINUTE ?? 0).padStart(2, "0"),
    day: preset === "weekly" ? week.indexOf(days[0]) : 1 };
}
export function cronFor(d) {
  if (d.days === "cron") return d.at;
  const [h,m] = d.at.split(":").map(Number);
  if (!Number.isInteger(h) || !Number.isInteger(m)) return "0 9 * * 1-5";
  return [m, d.days === "hourly" ? "*" : h, "*", "*",
    d.days === "weekly" ? d.day : d.days === "weekdays" ? "1-5" : "*"].join(" ");
}
function setRule(p, d) {
  p.dtstart = d.startAt ?? Date.now();
  if (d.days === "once" || d.days === "event") {
    p.days = d.days;
    p.at = d.at.trim();
  } else if (d.days === "never") {
    p.rrule = "FREQ=DAILY;BYHOUR=0;BYMINUTE=0";
    p.dtstart = 253370764800000;
  } else if (d.days === "rrule" || d.days === "cron") {
    if (!d.at.trim()) throw Error("時刻の規則を入力してください。");
    p.rrule = d.at.trim();
  } else {
    const [h,m] = d.at.split(":").map(Number);
    if (!/^([01]?\d|2[0-3]):[0-5]\d$/.test(d.at) || !week[d.day])
      throw Error("時刻と曜日を確認してください。");
    const day = d.days === "weekly" ? week[d.day] : "MO,TU,WE,TH,FR";
    p.rrule = d.days === "hourly" ? "FREQ=HOURLY;BYMINUTE=" + m :
      (d.days === "daily" ? "FREQ=DAILY" : "FREQ=WEEKLY;BYDAY=" + day) + ";BYHOUR=" + h + ";BYMINUTE=" + m;
  }
}

function resultTarget(d, bot, initial) {
  const prior = d.definition.bot;
  let resultsTo = d.results;
  if (["channel","linear"].includes(d.results)) {
    const key = d.results === "channel" ? "channel" : "linearIssue";
    const place = d.place.trim();
    if (!place) throw Error("結果の送信先を指定してください。");
    resultsTo = prior?.resultsTo?.[key] === place ? prior.resultsTo : { [key]: place };
  }
  const target = { ...prior, botId: bot.id, runsIn: d.destination === "new" ? "new" : "chat", resultsTo };
  if (d.destination !== "saved") delete target.chat;
  if (d.destination === "new" && d.react && d.results === "chat") target.letBotReact = true;
  else delete target.letBotReact;
  if (d.destination !== "new") delete target.agentSetup;
  else if (!initial || ["agent","model","effort","dedicated"].some(key => d[key] !== initial[key])) {
    if (d.dedicated || d.agent !== bot.agent || d.model || d.effort) {
      const old = prior?.agentSetup;
      const same = old && d.agent === (old.agent === "antigravity" ? "agy" : old.agent);
      if (same && old.launch) {
        const options = { ...old.launch.options, effort: d.effort };
        delete options.reasoningEffort;
        target.agentSetup = { ...old, launch: { ...old.launch, model: d.model, options } };
      } else target.agentSetup = { ...(same ? old : {}), agent: d.agent, model: d.model, effort: d.effort };
    } else delete target.agentSetup;
  }
  return target;
}

export function upcoming(data, bot, now = Date.now(), hidden = () => false, prior=null, connector=false, deleting=null) {
  const all = [], waits = [];
  const chats = new Set(data.chats.filter(c => c.bot === bot).map(c => c.id));
  const jobs = data.jobs.filter((j) => (j.kind || "normal") === "normal" && !hidden(j) &&
    chats.has(j.chat)).sort((a,b) => a.created_at - b.created_at || a.id - b.id);
  for (const job of jobs) {
    const def = JSON.parse(job.definition || "{}");
    if (def.bot && def.bot.botId !== bot || def.workspaceId || def.projectOnly) continue;
    if (job.deadline) {
      if (!job.claimed) waits.push(job);
      continue;
    }
    // A null latest status means the current bot has no runs. The owner's
    // recent history may contain another bot's runs under the same job id.
    const runs = job.latestStatus === undefined || job.running === undefined
      ? (data.executions || []).filter(e => e.job === job.id && chats.has(e.chat)) : [];
    const last = job.latestStatus === undefined ? runs[0] : null;
    const status = last ? last.status || last.delivery : job.latestStatus;
    const lastAt = last ? last.created : job.latestAt;
    const latestId = last ? last.id : job.latestId;
    const active = status => ["running","queued","held","pending","dispatching","dispatched"].includes(status);
    const inFlight = active(status) || (job.running === undefined
      ? runs.some(e => active(e.status || e.delivery)) : !!job.running);
    const failed = (!!job.enabled || inFlight) && ["dispatch_failed","failed"].includes(status);
    const running = !failed && inFlight;
    const auth = !!job.enabled && !connector && !running && !job.wontFire && status === "skipped_needs_interactive_auth";
    const at = job.next_run || def.pausedAt;
    const next = at >= now - 240000 && job.days !== "event" && !(job.dtstart >= 253370764800000) ? Math.max(now, at) : null;
    const rank = failed ? 0 : running ? 1 : !job.enabled ? 4 : next ? 2 : 3;
    const facts=JSON.stringify([status,inFlight,at,latestId,lastAt]);
    const issue=failed || auth || !!(job.enabled && job.wontFire);
    all.push({ job, failed, running, auth, next, rank, facts, lastAt, issue,
      linked: failed || auth ? latestId : null });
  }
  all.sort((a,b) => a.rank - b.rank || (a.next ?? Infinity) - (b.next ?? Infinity));
  // Toggling a schedule and removing another row do not move the surviving
  // buttons. A new result, changed occurrence or newly created job can.
  const known=new Map(prior?.map((r,i)=>[r.id,{...r,i}]));
  if (prior && all.every(r=>known.get(r.job.id)?.facts===r.facts))
    all.sort((a,b)=>known.get(a.job.id).i-known.get(b.job.id).i);
  const order=all.map(r=>({id:r.job.id,facts:r.facts}));
  const due=j=>JSON.parse(j.definition || "{}").once?.by ?? Infinity;
  waits.sort((a,b)=>due(a)-due(b) || a.id-b.id);
  const rows=all.slice(0,5);
  if (deleting && !rows.some(r=>r.job.id===deleting.id)) {
    const retained=all.find(r=>r.job.id===deleting.id && r.job.version===deleting.version);
    if (retained) rows.splice(Math.min(rows.length,deleting.index),0,retained);
  }
  return { rows, order, waits, count: all.length, paused: all.filter((r) => !r.job.enabled).length };
}
