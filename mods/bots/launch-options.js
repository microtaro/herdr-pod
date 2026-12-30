// Kept separate from GPUI so the launch choices can be tested without a window.
const levels = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"];
export const effortName = (id) =>
  ({
    "": "既定",
    none: "なし",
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

// Antigravity advertises exact ACP model IDs. Never invent a variant or mix
// a level-specific ID with an independent effort override.
function agyLevel(id) {
  return /^(.+[-:])(none|low|medium|high|xhigh|max)$/.exec(id || "");
}

export function resolvedEffort(agent, rows, model, effort) {
  if (agent === "agy") return agyLevel(model)?.[2] || "";
  if (effort) return effort;
  const row = rows.find((r) => (model ? r.id === model : r.isDefault));
  return row?.efforts?.includes(row.defaultEffort) ? row.defaultEffort : "";
}

export function effortLevels(agent, rows, model) {
  if (agent === "agy") {
    const match = agyLevel(model);
    if (!match || !rows.some((r) => r.id === model)) return [];
    return ["none", ...levels].filter((e) => rows.some((r) => r.id === match[1] + e));
  }
  if (!["codex", "claude"].includes(agent)) return [];
  const picked = rows.find((r) => (model ? r.id === model : r.isDefault));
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
  return available;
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

export function effectiveModel(v, key, agent, id) {
  return id || (key === "chatModel" && agent === v.bot?.agent && v.bot.model) || "";
}

export function botSetup(v, key) {
  if (key === "composerModel") return v.composerSetup;
  if (key === "jobModel") return { agent: v.automation.agent, effort: v.automation.effort };
  if (key === "chatModel") {
    const agent = v.nextAgent || v.bot.agent;
    const follows = agent === v.bot.agent && !v.inputs.chatModel.value().trim() && !v.chatEffortChosen;
    return {agent, effort: (follows ? v.bot.effort : v.chatEffort) || ""};
  }
  if (key === "workerModel")
    return { agent: v.workerAgent || v.workerDefault || v.bot.agent, effort: v.workerEffort || "" };
  return { agent: v.agent, effort: v.effort };
}

export function chooseSetup(v, key, agent, model, effort) {
  const previous = botSetup(v, key);
  const input = v.inputs[key];
  const changed = previous.agent !== agent;
  let next = model ?? (changed ? "" : input.value().trim());
  const rows = v.modelLists?.get(agent)?.rows || [];
  if (agent === "agy" && effort) {
    next = effectiveModel(v, key, agent, next);
    if (!effortLevels(agent, rows, next).includes(effort)) return;
    next = agyLevel(next)[1] + effort;
  }
  const resetSpeed = changed || next !== input.value().trim();
  const choices = effortLevels(agent, rows, next);
  const prior = resolvedEffort(agent, rows, effectiveModel(v, key, agent, input.value()), previous.effort);
  const value =
    agent === "agy"
      ? ""
      : (effort ??
        (!changed && next && choices.includes(prior)
          ? prior
          : next
            ? resolvedEffort(agent, rows, next, "")
            : ""));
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
        // The settings panel stays mounted beside Home. Preserve unsaved text.
        const profile = v.profile;
        if (
          v.mode === "edit" &&
          profile &&
          profile.id === expected.bot &&
          v.chat?.kind === "home" &&
          v.chat.id === chat &&
          update.agent
        ) {
          Object.assign(profile, {
            revision: expected.revision,
            agent: update.agent,
            model: update.model,
            effort: update.effort,
            service_tier: expected.serviceTier || null,
          });
          v.inputs.model.set_value(update.model);
          v.agent = profile.agent;
          v.effort = profile.effort;
          v.serviceTier = profile.service_tier;
          v.modelBrowse = "";
        }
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
  const rows = v.modelLists?.get(agent)?.rows || [];
  const active = effectiveModel(v,key,agent,id);
  const model = rows.find(r => active ? r.id===active : r.isDefault)?.label || active;
  const shown = resolvedEffort(agent, rows, active, effort);
  const level = shown ? effortName(shown) : "";
  const label = [agentName(agent), model, level].filter(Boolean).join(" · ");
  return { agent, name: model || agentName(agent), level, label };
}

export const setupLabel = (v, key) => setupParts(v, key).label;
