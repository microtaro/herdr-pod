export const frequencies = [
  ["hourly", "毎時"],
  ["daily", "毎日"],
  ["weekdays", "平日"],
  ["weekly", "毎週月曜"],
  ["cron", "カスタム cron"],
  ["rrule", "RRULE"],
  ["once", "1 回だけ"],
  ["event", "何かが起きたとき…"],
];
export function scheduleText(j) {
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
  const agent = setup?.agent || d.agentId || chat?.agent || bot?.agent || "";
  return {
    id: job?.id,
    version: job?.version,
    chat: job?.chat || chat?.id,
    definition: d,
    title: job?.title || "",
    prompt: job?.prompt || "",
    days: job?.days || "weekdays",
    at: job?.at || "09:00",
    timezone: job?.timezone || "",
    enabled: !!job?.enabled,
    kind: job?.kind || "normal",
    item: job?.item ?? null,
    grace: job ? (job.grace ?? (job.catchup ? 1440 : 0)) : 720,
    precheck: d.precheck?.command || "",
    timeout: String(d.precheck?.timeoutSeconds || 60),
    destination: project ? "project" : d.bot?.runsIn || (!job && chat?.kind === "home" ? "new" : "chat"),
    results: d.bot?.resultsTo || "chat",
    react: d.bot?.letBotReact === true,
    reuse: !!d.reuseSession,
    projectMode: d.workspaceMode || "existing",
    permission: d.launchPreferences?.permissionMode || "standard",
    baseBranch: d.baseBranch || "",
    args: d.agentArgs || d.extraAgentArgs || "",
    agent: agent === "antigravity" ? "agy" : agent,
    model: setup?.launch?.model || setup?.model || "",
    effort: setup?.launch?.options?.effort || setup?.effort || "",
  };
}

export function saveSchedule(d, chat, bot) {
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
    // The host replaces bot as a unit. Only send it when routing changed,
    // preserving the original target and the exact launch options.
    const prior = def.bot;
    if (
      prior?.runsIn === "new" &&
      (d.results !== (prior.resultsTo || "chat") || d.react !== (prior.letBotReact === true))
    ) {
      p.bot = { ...prior, resultsTo: d.results };
      if (d.react && d.results === "chat") p.bot.letBotReact = true;
      else delete p.bot.letBotReact;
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
  } else if (d.destination === "new") {
    p.bot = { botId: bot.id, runsIn: "new", resultsTo: d.results };
    if (d.react && d.results === "chat") p.bot.letBotReact = true;
    if (d.agent !== bot.agent || d.model || d.effort) {
      p.bot.agentSetup = { agent: d.agent, model: d.model, effort: d.effort };
    }
  } else if (d.kind === "normal" && chat.agent === bot.agent) {
    p.bot = {
      botId: bot.id,
      runsIn: "chat",
      chat: { sessionId: chat.id, title: chat.title },
      resultsTo: "chat",
    };
  }
  return { op: "automation.create", params: p };
}
