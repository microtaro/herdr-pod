// Kept separate from GPUI so the launch choices can be tested without a window.
import { queueForkChoice, acceptForkChoice } from "./fork-choice.js";
const agyLevels = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
const levels = [...agyLevels, "ultra", "persistent"];
const agyLevelSuffix = new RegExp(`^(.+[-:])(${agyLevels.join("|")})$`);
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
  return agyLevelSuffix.exec(id || "");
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
    return agyLevels.filter((e) => rows.some((r) => r.id === match[1] + e));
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

// Keyboard changes require an advertised model and current effort. The
// fallback levels used in the picker do not establish shortcut support.
export function nextEffort(agent, rows, model, level, direction) {
  const row = rows.find((r) => model ? r.id === model : r.isDefault);
  if (!row || (agent !== "agy" && !Array.isArray(row.efforts))) return null;
  const stops = effortLevels(agent, rows, model);
  const index = stops.indexOf(level);
  if (index < 0 || stops.length < 2 || Math.abs(direction) !== 1) return null;
  return stops[index + direction] || null;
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

export function modelTarget(v, key) {
  if (key === "composerModel" || !key) {
    const chat = key ? v.composerSetup?.chat : v.chat?.id;
    if (chat) return { chat };
  }
  if (key === "model" && v.mode === "new") return {};
  if (key === "jobModel") {
    const bot=v.data.chats.find((chat)=>chat.id===v.automation?.chat)?.bot;
    return bot ? {bot} : {};
  }
  const bot = (key === "model" ? v.profile?.id : null) || v.bot?.id;
  return bot ? { bot } : {};
}

export function modelList(v, key, agent) {
  const entry = v.modelLists?.get(agent);
  const target = JSON.stringify(modelTarget(v, key));
  return entry && (entry.target == null || entry.target === target) ? entry : undefined;
}

export function searchModels(agent, rows, query) {
  const q = query.trim().toLowerCase();
  return q
    ? rows.filter((r) => [agent, agentName(agent), r.label, r.id].some((x) => x?.toLowerCase().includes(q)))
    : rows;
}

export function effectiveModel(v, key, agent, id) {
  return id || (key === "chatModel" && !v.chatProviderDefault && agent === v.bot?.agent && v.bot.model) || "";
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

function applySetup(v, key, agent, model, effort) {
  const previous = botSetup(v, key);
  const input = v.inputs[key];
  const changed = previous.agent !== agent;
  let next = model ?? (changed ? "" : input.value().trim());
  const rows = modelList(v, key, agent)?.rows || [];
  if (agent === "agy" && effort) {
    next = effectiveModel(v, key, agent, next);
    if (!effortLevels(agent, rows, next).includes(effort)) return false;
    next = agyLevel(next)[1] + effort;
  }
  const resetSpeed = changed || next !== input.value().trim();
  const choices = effortLevels(agent, rows, next);
  const prior = previous.effort;
  const selectedModelChanged = next !== input.value().trim();
  const value =
    agent === "agy"
      ? ""
      : effort ?? (!changed && (!selectedModelChanged || (next && choices.includes(prior))) ? prior : "");
  if (key === "model") {
    if (resetSpeed) v.serviceTier = null;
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
    if (changed || next) v.chatProviderDefault = false;
    v.nextAgent = agent;
    v.chatEffort = value;
    v.chatEffortChosen = !!value || effort === "";
  } else {
    v.workerAgent = agent;
    v.workerEffort = value;
    v.workerEffortChosen = !!value || effort === "";
  }
  if (next !== input.value()) input.set_value(next);
  return true;
}

// A check beside Chat default describes what is shown. Only an explicit
// click on that row suppresses the original offer on every computer.
function defaultShown(v) {
  return v.agent === v.defaultAgent && !v.inputs.model?.value().trim() && !v.effort &&
    !v.serviceTier && v.permission === "standard";
}

export function rememberCreation(v) {
  if (v.mode !== "new") return;
  v.hostPick = {
    key: v.host.key, origin: v.editorOrigin.destination, agent: v.agent,
    model: v.inputs.model.value(), effort: v.effort, tier: v.serviceTier, permission: v.permission,
  };
  v.chooseDefault = true;
  v.chatDefault = defaultShown(v);
}

export function chooseSetup(v, key, agent, model, effort) {
  if (!applySetup(v, key, agent, model, effort)) return false;
  if (key === "model") rememberCreation(v);
  return true;
}

export function chooseChatDefault(v) {
  v.hostPick = "chat-default";
  v.chooseDefault = true;
  v.permission = "standard";
  followCreation(v, v.data.choices);
}

export function moveCreation(v, target) {
  target.hostPick = v.hostPick;
  target.offerSetup = v.offerSetup;
  // Never silently make a read-only or approval-only draft writable.
  if (v.permission === "ask" || v.permission === "read") target.permission = v.permission;
  followCreation(target, target.data.choices);
}

// Resolve from the original offer and the one latest pick, never from a
// transient fallback. Import and project takeover can pin their own agent.
export function followCreation(v, choices, cx) {
  if (v.mode !== "new" || v.chooseDefault === false) return false;
  const previous = v.agent;
  const model = v.inputs.model?.value();
  const available = choices?.agents?.filter(a => a.installed) || [];
  const runnable = agent => available.some(a => a.agent === agent);
  v.defaultAgent = (runnable(choices?.defaultAgent) && choices.defaultAgent) ||
    available[0]?.agent || choices?.defaultAgent || v.defaultAgent || v.agent;
  const pick = v.hostPick;
  const own = pick && pick.key === v.host.key && pick.origin === v.editorOrigin?.destination;
  const seed = !own && pick !== "chat-default" && v.offerSetup;
  const saved = own ? pick : seed;
  const useSaved = saved && runnable(saved.agent) &&
    applySetup(v, "model", saved.agent, saved.model, saved.effort);
  if (!useSaved) {
    if (v.inputs.model) applySetup(v, "model", v.defaultAgent, "", "");
    else v.agent = v.defaultAgent;
  }
  v.serviceTier = own && useSaved ? pick.tier : null;
  if (own && useSaved) v.permission = pick.permission;
  else if (!["ask", "read"].includes(v.permission)) v.permission = "standard";
  v.chatDefault = !(seed && useSaved) && defaultShown(v);
  if (cx && v.openModels === "model" && (previous !== v.agent || model !== v.inputs.model?.value()))
    v.creationPickerChanged?.(v, cx);
  return !!useSaved;
}

export function chooseEffort(v, key, agent, model, effort, cx) {
  if (!chooseSetup(v, key, agent, model, effort)) return false;
  if (key === "composerModel") {
    // Antigravity encodes this explicit choice as a model ID.
    saveChoice(v, cx, undefined, agent === "agy" && !!effort);
  }
  return true;
}

export function permissionDefault(v, agent = v.agent) {
  if (agent !== "codex" && agent !== "claude") return "standard";
  const defaults = v.data?.permissionDefaults;
  const mode = defaults?.agentPermissionDefault
    ? defaults.agentPermissionOverrides?.[agent] || defaults.agentPermissionDefault
    : defaults?.nativeChatPermissionMode;
  return mode === "ask" ? "ask" : "standard";
}

export function composerDefault(v, seat, b) {
  const follows = b.permission === "standard" && (seat.kind === "home" || seat.kind === "group");
  const mode = follows ? permissionDefault(v, seat.agent) : b.permission;
  const restore = seat.permission_choice != null &&
    (!follows || seat.permission_follow !== mode || seat.permission_choice !== mode);
  return { mode, restore };
}

export function permissionRows(v, agent = v.agent) {
  const readable = v.agentOptions?.find((a) => a.agent === agent)?.readOnly;
  // Only Codex and Claude guarantee this on every host (agents::readable).
  return permissionChoices(agent, readable ?? (agent === "codex" || agent === "claude"));
}

export function composerState(ch, b) {
  const inherit = ch.agent === b.agent && ch.model === b.model;
  const follows = ch.kind === "group" && ch.agent_effort == null;
  return {
    chat: ch.id,
    target: ch.staged_target ?? null,
    agent: ch.agent,
    effort: ch.agent_effort ?? (inherit ? b.effort || "" : ""),
    serviceTier: follows ? (inherit && b.service_tier) || null
      : ch.service_tier || (ch.kind === "home" && inherit && b.service_tier) || null,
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
  const mode = b.permission === "read" || ch.permission_choice === "read" ? "read"
    : b.permission === "ask" || ch.permission_choice === "ask" ? "ask"
    : (b.permission === "full-access" && ch.permission_choice) || b.permission || "standard";
  if (ch.agent === b.agent || !ch.switch_permission) return mode;
  const rank = ["read", "ask", "standard", "accept-edits", "auto", "full-access"];
  const cap = rank.indexOf(ch.switch_permission);
  return cap >= 0 && cap < rank.indexOf(mode) ? ch.switch_permission : mode;
}

// A host pick is still a draft. Its original agent, folder and revision must
// match the chat before a send can apply it.
export function stagedAgent(ch, b) {
  if (!ch?.staged_target || ch.switch_permission || ch.pending_agent || !b) return null;
  try {
    const pick = JSON.parse(ch.staged_target);
    const expected = composerState(ch,b).expected;
    return pick.chat === ch.id && pick.agent && pick.agent !== ch.agent &&
      pick.cwd === ch.cwd && pick.launch === ch.launch &&
      Object.keys(expected).every(k=>pick.expected[k]===expected[k]) &&
      pick.expected.serviceTier===expected.serviceTier ? pick : null;
  } catch { return null; }
}

function scope(v,setup) {
  if (!v.data) return {};
  const { root, environmentId } = v.data;
  if (v.closed || v.offline || !root || !environmentId || v.bot?.shareViewer ||
      v.host?.environmentId && v.host.environmentId!==environmentId ||
      !setup.room && (v.chat?.id!==setup.chat || v.chat?.bot!==setup.expected.bot ||
        v.bot?.id!==setup.expected.bot)) return null;
  return {expectedRoot:root, expectedEnvironment:environmentId};
}

export function switchAvailable(v) {
  return !v.data || !v.offline && !v.bot?.shareViewer && v.data.switchProtocol===1;
}

function resetPick(v,setup) {
  const b = v.bot || v.profile;
  if (!v.chat || !b || setup.room || setup.chat!==v.chat.id) return;
  const pick=stagedAgent({...v.chat,staged_target:setup.target},b);
  const shown=pick || composerState(v.chat,b);
  setup.agent=shown.agent;
  setup.effort=shown.effort;
  setup.serviceTier=shown.serviceTier;
  v.inputs.composerModel.set_value?.(pick ? pick.model : v.chat.model || "");
}

// A model and an effort pick often arrive in quick succession. Serialize
// them against the last acknowledged revision of this specific chat.
export function saveChoice(v, cx, permission, modelPick = false) {
  const setup = v.composerSetup;
  if (!setup || v.cid !== (setup.origin || setup.chat)) return;
  const update = permission !== undefined
    ? { permission }
    : {
        agent: setup.agent,
        model: v.inputs.composerModel.value().trim(),
        effort: setup.effort,
        serviceTier: setup.serviceTier || null,
        adoptModel: modelPick,
      };
  const origin=scope(v,setup);
  const switching=update.agent && !setup.room && update.agent!==setup.expected.agent;
  if (!origin || switching && !switchAvailable(v)) {
    resetPick(v,setup);
    v.error=!origin || v.data?.switchProtocol==null ?
      "Agent の切替先を確認できません。" : "このホストでは Agent を切り替えられません。";
    return;
  }
  const staged=stagedAgent({...v.chat,staged_target:setup.target},v.bot);
  if (switching && v.chat?.kind==="home" && update.agent!==staged?.agent &&
      update.agent!==setup.confirmed && !v.skipAgentConfirm?.()) {
    resetPick(v,setup);
    v.openModels = null;
    const rpc=v.rpc, session=rpc.session;
    const confirm = {
      message: (v.bot?.name || v.profile?.name || "ボット") + " の Agent を " +
        agentName(update.agent) + " に切り替えますか？ " +
        "ホーム、新規の会話、自動実行、グループに反映します。他の会話や Slack スレッドは変わりません。",
      yes: "切り替える",
      cancel: "戻る", skip:false,
      save: (c) => {
        if (v.composerSetup !== setup || v.cid !== setup.chat || rpc!==v.rpc || session!==rpc.session ||
            JSON.stringify(scope(v,setup))!==JSON.stringify(origin)) return;
        if (confirm.skip) v.skipAgentConfirm?.(true);
        setup.confirmed=update.agent;
        enqueueChoice(v, c, setup, update);
      },
    };
    v.confirm=confirm;
    v.editorFocus.focus();
    return;
  }
  enqueueChoice(v, cx, setup, update);
}

function enqueueChoice(v, cx, setup, update) {
  const pending = (setup.pending ??= []);
  const last = pending.at(-1);
  if (JSON.stringify(last || setup.inFlight)===JSON.stringify(update)) return;
  if (last && ("permission" in last) === ("permission" in update)) {
    if (last.adoptModel && last.agent === update.agent && last.model === update.model)
      update.adoptModel = true;
    pending.pop();
  }
  pending.push(update);
  if (!setup.room && v.data?.switchProtocol===1 && (update.agent!==setup.expected.agent || setup.target))
    queueForkChoice(v,setup,setup.expected.bot,setup.chat,update.agent);
  if (setup.saving) return;
  setup.saving = true;
  const rpc=v.rpc, session=rpc.session, origin=scope(v,setup);
  const live=()=>v.rpc===rpc && rpc.session===session && !!origin &&
    JSON.stringify(scope(v,setup))===JSON.stringify(origin);
  v.error = "";
  cx.spawn(async (c) => {
    try {
      while (pending.length) {
        const update = pending.shift();
        const target = setup.room ? { room: setup.room, groupRevision: setup.groupRevision } : {};
        if (!live()) throw Error("会話の実行先が変わりました。");
        setup.inFlight=update;
        const stage=!!(v.data?.switchProtocol===1 && !setup.room && update.agent &&
          (update.agent!==setup.expected.agent || setup.target));
        let result;
        try {
          result = await rpc.call(stage?"chat.stageAgent":"chat.configure", {
            ...origin,
            expectedTarget:setup.target,
            chat: setup.chat,
            expected: setup.expected,
            ...target,
            ...update,
          });
        } catch (error) {
          if (stage && pending.length && live()) continue;
          throw error;
        }
        if (stage && result.chat===setup.chat && (result.staged===null || typeof result.staged==="string"))
          acceptForkChoice(v,setup,update.agent);
        if (!live()) throw Error("会話の実行先が変わりました。");
        if (stage) {
          if (result.chat!==setup.chat || result.staged!==null && typeof result.staged!=="string")
            throw Error("切替先を確認してください。");
          setup.target=result.staged;
          if (!result.staged) setup.confirmed=null;
          if (!pending.length && v.composerSetup===setup) resetPick(v,setup);
          continue;
        }
        const { chat, botLaunch, ...expected } = result;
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
            agent: botLaunch ? botLaunch.agent : update.agent,
            model: botLaunch ? botLaunch.model : update.model,
            effort: botLaunch ? botLaunch.effort : update.effort,
            service_tier: botLaunch ? botLaunch.serviceTier : expected.serviceTier || null,
          });
          v.inputs.model.set_value(profile.model);
          v.agent = profile.agent;
          v.effort = profile.effort;
          v.serviceTier = profile.service_tier;
          v.modelBrowse = "";
        }
      }
    } catch (e) {
      pending.length = 0;
      if (v.composerSetup === setup) {
        setup.confirmed=null;
        resetPick(v,setup);
        v.error = String(e);
        v.openModels = null;
        v.composerPermissions = false;
      }
    } finally {
      v.forkChoices?.delete(setup);
      setup.saving = false;
      setup.inFlight = null;
      if (!v.closed) v.reload(c);
      c.notify();
    }
  });
}

export function setupParts(v, key) {
  const { agent, effort } = botSetup(v, key);
  const id = v.inputs[key].value().trim();
  if (key === "model" && v.chatDefault && !id && !effort && !v.serviceTier && v.permission === "standard") {
    const label = "●  チャット既定";
    return { agent: "", name: label, level: "", label };
  }
  const rows = modelList(v, key, agent)?.rows || [];
  const active = effectiveModel(v,key,agent,id);
  const model = rows.find(r => active ? r.id===active : r.isDefault)?.label || active;
  const shown = resolvedEffort(agent, rows, active, effort);
  const level = shown ? effortName(shown) : "";
  const label = [agentName(agent), model, level].filter(Boolean).join(" · ");
  return { agent, name: model || agentName(agent), level, label };
}

export const setupLabel = (v, key) => setupParts(v, key).label;
