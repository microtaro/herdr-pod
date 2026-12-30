// Kept separate from GPUI so the launch choices can be tested without a window.
const levels = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"];
export const effortName = (id) =>
  ({
    "": "既定",
    minimal: "最小",
    low: "低",
    medium: "中",
    high: "高",
    xhigh: "超高",
    max: "最大",
    ultra: "ウルトラ",
    persistent: "持続",
  })[id] || id;

export const agentName = (id) =>
  ({
    codex: "Codex",
    claude: "Claude",
    agy: "Antigravity",
    pi: "Pi",
    opencode: "OpenCode",
    grok: "Grok",
    hermes: "Hermes",
    copilot: "Copilot",
    cursor: "Cursor",
    kimi: "Kimi",
  })[id] || id;

export function effortLevels(agent, rows, model) {
  if (!["codex", "claude"].includes(agent)) return [];
  const picked = model && rows.find((r) => r.id === model);
  const known = rows.filter((r) => Array.isArray(r.efforts));
  const choices =
    picked && Array.isArray(picked.efforts)
      ? picked.efforts
      : !model && known.length
        ? known.flatMap((r) => r.efforts)
        : agent === "claude"
          ? ["low", "medium", "high", "xhigh", "max"]
          : ["low", "medium", "high", "xhigh"];
  const available = levels.filter((k) => choices.includes(k));
  return available.length ? ["", ...available] : [];
}

export function permissionChoices(agent, readOnly = true) {
  const codex = agent === "codex",
    claude = agent === "claude";
  const choices = [
    [
      "standard",
      "通常",
      codex
        ? "作業領域への書き込みを許可し、必要なときに承認を求めます。"
        : "Agent の通常の権限設定を使用します。",
    ],
  ];
  if (codex || claude)
    choices.push([
      "ask",
      "承認を求める",
      codex
        ? "読み取り専用で開始し、書き込みには本人の承認を求めます。"
        : "Claude の標準の確認モードで実行します。",
    ]);
  if (claude) choices.push(["accept-edits", "編集を許可", "Claude がファイルの編集を承認します。"]);
  if (codex || claude)
    choices.push(
      ["auto", "代わりに承認", "Agent による自動審査を使います。"],
      [
        "full-access",
        "フルアクセス",
        "確認なしで作業領域外のファイルやネットワークにもアクセスできます。Worker にも適用します。",
      ],
    );
  if (readOnly)
    choices.push([
      "read",
      claude || agent === "pi" ? "ツールなし" : "読み取り専用",
      claude || agent === "pi"
        ? "ツールを使わずに応答します。"
        : "読み取り専用で実行し、MCP サーバーを渡しません。",
    ]);
  return choices;
}

export function modelRows(cache, used = [], current = "") {
  const out = (cache?.rows || []).slice();
  for (const id of [current, ...used]) {
    if (id && !out.some((row) => row.id === id)) out.push({ id, label: id });
  }
  return out;
}

export function searchModels(agent, rows, query) {
  const q = query.trim().toLowerCase();
  return q
    ? rows.filter((r) => [agent, agentName(agent), r.label, r.id].some((x) => x?.toLowerCase().includes(q)))
    : rows;
}

export function botSetup(v, key) {
  if (key === "composerModel") return v.composerSetup;
  if (key === "jobModel") return { agent: v.automation.agent, effort: v.automation.effort };
  if (key === "chatModel") return { agent: v.nextAgent || v.bot.agent, effort: v.chatEffort || "" };
  if (key === "workerModel")
    return { agent: v.workerAgent || v.workerDefault || v.bot.agent, effort: v.workerEffort || "" };
  return { agent: v.agent, effort: v.effort };
}

export function chooseSetup(v, key, agent, model, effort) {
  const previous = botSetup(v, key);
  const input = v.inputs[key];
  const changed = previous.agent !== agent;
  const next = model ?? (changed ? "" : input.value().trim());
  const resetSpeed = changed || next !== input.value().trim();
  const choices = effortLevels(agent, v.modelLists?.get(agent)?.rows || [], next);
  const value = effort ?? (changed || !choices.includes(previous.effort) ? "" : previous.effort);
  if (key === "model") {
    if (resetSpeed) v.serviceTier = null;
    v.hostPick = null;
    v.chooseDefault = v.chatDefault = false;
    v.agent = agent;
    v.effort = value;
    if (changed) v.permissionMenu = false;
  } else if (key === "composerModel") {
    if (resetSpeed) v.composerSetup.serviceTier = null;
    v.composerSetup.agent = agent;
    v.composerSetup.effort = value;
  } else if (key === "jobModel") {
    v.automation.agent = agent;
    v.automation.effort = value;
  } else if (key === "chatModel") {
    v.nextAgent = agent;
    v.chatEffort = value;
    v.chatEffortChosen = !!value || effort === "";
  } else {
    v.workerAgent = agent;
    v.workerEffort = value;
    v.workerEffortChosen = !!value || effort === "";
  }
  if (next !== input.value()) input.set_value(next);
}

export function permissionRows(v) {
  const agent = v.agent;
  return permissionChoices(agent, v.agentOptions?.find((a) => a.agent === agent)?.readOnly !== false);
}

export function composerState(ch, b) {
  const inherit = ch.agent === b.agent && ch.model === b.model;
  const follows = ch.kind === "home" || (ch.kind === "group" && ch.agent_effort == null);
  return {
    chat: ch.id,
    agent: ch.agent,
    effort: ch.agent_effort ?? (inherit ? b.effort || "" : ""),
    serviceTier: follows ? (inherit && b.service_tier) || null : ch.service_tier || null,
    expected: {
      bot: b.id,
      revision: b.revision,
      agent: ch.agent,
      model: ch.model,
      effort: ch.agent_effort ?? null,
      permission: ch.permission_choice ?? null,
      ...(ch.service_tier && { serviceTier: ch.service_tier }),
    },
  };
}

export function composerPermission(ch, b) {
  if (b.permission === "read" || ch.permission_choice === "read") return "read";
  if (b.permission === "ask" || ch.permission_choice === "ask") return "ask";
  return (b.permission === "full-access" && ch.permission_choice) || b.permission || "standard";
}

// A model and an effort pick often arrive in quick succession. Serialize
// them against the last acknowledged revision of this specific chat.
export function saveChoice(v, cx, permission) {
  const setup = v.composerSetup;
  if (!setup || v.cid !== (setup.origin || setup.chat)) return;
  setup.next = permission
    ? { permission }
    : {
        agent: setup.agent,
        model: v.inputs.composerModel.value().trim(),
        effort: setup.effort,
        ...(setup.serviceTier && { serviceTier: setup.serviceTier }),
      };
  if (setup.saving) return;
  setup.saving = true;
  v.error = "";
  cx.spawn(async (c) => {
    try {
      while (setup.next) {
        const update = setup.next;
        setup.next = null;
        const target = setup.room ? { room: setup.room, groupRevision: setup.groupRevision } : {};
        const result = await v.rpc.call("chat.configure", {
          chat: setup.chat,
          expected: setup.expected,
          ...target,
          ...update,
        });
        const { chat, ...expected } = result;
        if (chat !== setup.chat) throw Error("会話の更新結果を確認してください。");
        setup.expected = expected;
      }
    } catch (e) {
      if (v.composerSetup === setup) {
        v.error = String(e);
        v.openModels = null;
        v.composerPermissions = false;
      }
    } finally {
      setup.saving = false;
      v.reload(c);
      c.notify();
    }
  });
}

export function setupParts(v, key) {
  const { agent, effort } = botSetup(v, key);
  const id = v.inputs[key].value().trim();
  if (key === "model" && v.chatDefault && !id && !effort) {
    const label = "●  チャット既定";
    return { agent: "", name: label, level: "", label };
  }
  const model = v.modelLists?.get(agent)?.rows.find((r) => r.id === id)?.label || id;
  const level = effort ? effortName(effort) : "";
  const label = [agentName(agent), model, level].filter(Boolean).join(" · ");
  return { agent, name: model || agentName(agent), level, label };
}

export const setupLabel = (v, key) => setupParts(v, key).label;
