// The catalog is bundled. Reading or filtering it never starts a host request.
import { templates } from "./catalog.js";
import { colors, faces, groupMessageId } from "./model.js";
import { commentKey, draftKey } from "./chat-draft.js";

export function spareName(name, taken) {
  const names = new Set(taken.map((b) => b.name.trim().toLowerCase()));
  for (let i = 1; ; i++) {
    const suffix = i === 1 ? "" : " " + i;
    const candidate = name.slice(0, 64 - suffix.length).replace(/[\ud800-\udbff]$/, "") + suffix;
    if (!names.has(candidate.toLowerCase())) return candidate;
  }
}

export function paletteTemplate(command) {
  return templates.find((item) => "template-" + item.id === command)?.id;
}

export function openTemplates(v, cx, id) {
  v.mode = "templates";
  if (!id) {
    try { id = localStorage.getItem(v.key("lastTemplate")); } catch {}
  }
  const rows = templateMatches(v.inputs.template.value(), v.category);
  const selected = rows.find((row) => row.entry.id === id) || rows[0];
  v.browsing = selected?.entry.id || "";
  v.inputs.template.focus();
  if (selected && cx) cx.spawn(async (c) => {
    await c.sleep(0);
    if (!v.closed && v.mode === "templates" && v.browsing === selected.entry.id) {
      v.templateScroll.scroll_to_item(selected.index);
      c.notify();
    }
  });
}

export function templateMatches(query, category) {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const rows = [];
  let previous = "", offset = 0;
  for (const entry of templates) {
    if (category && category !== entry.category) continue;
    const { name, line, english, skills, apps } = entry;
    const categoryKey = { "コーディング": "coding", "リリースと CI": "releases", "サポートとトリアージ": "support",
      "計画とドキュメント": "planning", "運用": "ops", "パーソナルアシスタント": "personal" }[entry.category];
    const text = [name, line, english.name, english.line, entry.category, categoryKey, ...skills, ...apps].join(" ").toLowerCase();
    const remaining = words.filter((word) => !text.includes(word));
    const time = remaining.length && entry.times.find((item) => {
      const label = [item.original, item.when, item.what].join(" ").toLowerCase();
      return remaining.every((word) => label.includes(word));
    });
    if (remaining.length && !time) continue;
    const showApps = words.some((w) => w.length >= 3 && apps.some((app) => app.includes(w)));
    const header = previous !== entry.category;
    if (header) offset++;
    previous = entry.category;
    rows.push({ entry, showApps, time, header, index: offset++ });
  }
  return rows;
}

export function templateIdentity(x) {
  return ["監視対象: " + x.watches, x.does, "報告: " + x.reports]
    .map((s) => /[。！？]$/.test(s) ? s : s + "。").join("");
}

export function startTemplate(v, x, purpose = "") {
  const query = v.inputs.template.value();
  const back = { query, category: v.category, id: x?.id || v.browsing, entry: v.creationEntry,
    detail: v.templateDetail };
  const folder = v.inputs.folder.value();
  v.edit(null);
  v.templateBack = back;
  v.inputs.folder.set_value(folder);
  if (x) {
    attachTemplate(v, x.id);
    try { localStorage.setItem(v.key("lastTemplate"), x.id); } catch {}
    v.inputs.name.set_value(spareName(x.name, v.data.bots || []));
    v.inputs.role.set_value(templateIdentity(x));
    v.editorFocus.focus();
  } else v.inputs.role.set_value(purpose);
}

export function attachTemplate(v, id) {
  const x = templates.find((entry) => entry.id === id);
  if (!x) return;
  v.template = x.id;
  if (faces.includes(x.face)) v.face = x.face;
  v.templateParts = { skills: x.skills, jobs: x.times.map((t) => ({ at: t.when, prompt: t.what })),
    events: x.events, apps: x.apps };
  v.keptSkills = x.skills.slice();
  v.partKind = "";
}

export function backToTemplates(v) {
  const back = v.templateBack;
  const folder = v.inputs.folder.value();
  v.edit(null);
  v.inputs.folder.set_value(folder);
  v.creationEntry = back.entry;
  v.mode = "templates";
  v.category = back.category;
  v.browsing = back.id;
  v.templateDetail = back.detail;
  v.inputs.template.set_value(back.query);
  if (v.templateDetail) v.editorFocus.focus();
  else v.inputs.template.focus();
}

export function templateKey(v, key, held) {
  if (v.mode !== "templates") return false;
  const narrow = v.width - 24 < 896;
  const input = v.inputs.template;
  if (key === "escape") {
    if (v.categories) v.categories = false;
    else if (narrow && v.templateDetail) v.templateDetail = false;
    else if (input.value()) input.set_value("");
    else return false;
    input.focus();
    return true;
  }
  if (narrow && v.templateDetail) return false;
  if (!v.templateTyping && !v.editorFocus.is_focused()) return false;
  if (key === "/" && !v.templateTyping) {
    input.focus();
    return true;
  }
  if (!["up","down","enter","space"].includes(key) || key === "space" && v.templateTyping) return false;
  const rows = templateMatches(input.value(), v.category);
  if (!rows.length) return false;
  let index = Math.max(0, rows.findIndex(({ entry }) => entry.id === v.browsing));
  if (key === "up" || key === "down") {
    index = Math.min(rows.length - 1, Math.max(0, index + (key === "down" ? 1 : -1)));
    v.browsing = rows[index].entry.id;
    v.templateScroll.scroll_to_item(rows[index].index);
  } else if (!held) {
    v.browsing = rows[index].entry.id;
    if (narrow) {
      v.templateDetail = true;
      v.editorFocus.focus();
    } else startTemplate(v, rows[index].entry);
  }
  return true;
}

export function creationFields(v, data) {
  const x = templates.find((row) => row.id === v.template);
  if (x) data.fromTemplate = { id: x.id, skills: v.keptSkills };
  if (x && !v.fromOffer) {
    const role = data.role.trim();
    const own = x.english;
    const seed = role === templateIdentity(x)
      ? { purpose: own.line, watches: own.watches, does: own.does, reports: own.reports }
      : { purpose: role || own.line };
    data.seed = { ...seed, templateId: x.id };
    data.templateNameShown = x.name;
  } else if (v.fromOffer && v.offerSeed) {
    const o = v.offerSeed;
    data.seed = { purpose: data.role.trim() || o.purpose };
    for (const key of ["watches", "does", "reports"]) {
      const value = v.inputs[key].value().trim();
      if (value) data.seed[key] = value;
    }
    for (const key of ["automations", "templateId"]) if (o[key]) data.seed[key] = o[key];
  } else if (!v.importFolder && !v.fromOffer && data.role.trim()) {
    data.seed = { purpose: data.role.trim() };
  }
  if (data.model || data.effort || data.serviceTier) {
    const options = {};
    if (data.effort) options.effort = data.effort;
    if (data.serviceTier) options.serviceTier = data.serviceTier;
    data.launch = { model: data.model || "", options };
  }
  if (data.permission && !["standard", "read"].includes(data.permission))
    data.permissionMode = data.permission;
  if (v.portrait) {
    delete data.color;
    delete data.outfit;
  }
  if (v.importFrom) data.importFrom = v.importFrom;
  return data;
}

export function profileOrigin(v) {
  const { environmentId, root } = v.data || {};
  if (!environmentId || !root || (v.host?.environmentId && v.host.environmentId !== environmentId)) return null;
  return { expectedRoot: root, expectedEnvironment: environmentId };
}

export function sameEditor(v) {
  if (v.offline || v.closed) return false;
  const origin = v.editorOrigin;
  return !origin || (origin.destination !== "null" && v.rpc === origin.rpc && v.host.key === origin.host &&
    JSON.stringify(profileOrigin(v)) === origin.destination);
}

export function canCreate(v) {
  if (!sameEditor(v)) return "接続先が変わりました。設定を開き直してください。";
  if (v.data.features?.bots === false) return "このホストでは Bots がオフです。";
  if (v.hostChange) return "ホストの Agent を探しています。";
  if (v.host?.machine && v.data.createProtocol !== 1) return "接続先の Pod を更新してください。";
  if (v.pictureLoading) return "画像を読み込んでいます。";
  if (!Array.isArray(v.agentOptions)) return "Agent を探しています。";
  if (!v.agentOptions.some((a) => a.installed)) return "このホストには利用できる Agent がありません。";
  if (!v.agentOptions.some((a) => a.installed && a.agent === v.agent)) return "利用できる Agent を選んでください。";
  return "";
}

export function sourceName(path) {
  const id = path.split(/[\\/]/).filter(Boolean).pop()?.replace(/[-_ ]export$/i, "") || "";
  const words = id.replace(/[-_]+/g, " ").trim();
  return words.slice(0, 1).toUpperCase() + words.slice(1);
}

export function rememberSource(v, source) {
  v.importChoice = source;
  v.inputs.source.set_value(source.path);
  v.importAgain = !!source.imported?.length;
  v.sourceName = v.importAgain ? "" : spareName(source.name, v.data.bots || []);
  v.inputs.name.set_value(v.sourceName);
}

export function importNameChanged(v, value) {
  if (v.profileNameFocus && value !== v.sourceName) v.typedImportName = true;
  v.importAgain = !!v.importChoice?.imported?.length && !value.trim();
}

export function discoverImports(v, cx, nudge = false) {
  if (!cx || !sameEditor(v)) return;
  const marker = v.importRequest = {};
  const current = () => sameEditor(v) && v.mode === "new" && marker === v.importRequest &&
    v.editorPage === (nudge ? "" : "import");
  v.loadingSources = true;
  cx.spawn(async (c) => {
    try {
      const result = await v.rpc.call("import.sources", { ...profileOrigin(v) });
      if (!current()) return;
      if (!Array.isArray(result.sources)) throw Error("実行先の更新が必要です。");
      v.sources = result.sources;
      v.sourceError = "";
      if (v.importChoice) {
        const old = v.importChoice;
        v.importChoice = v.sources.find((row) => row.path === old.path && row.app === old.app && row.agent === old.agent);
        if (!v.importChoice) {
          v.importAgain = false;
          v.inputs.source.set_value("");
        } else importNameChanged(v, v.inputs.name.value());
      }
      if (!nudge && v.sources.length && !v.inputs.source.value() && !v.inputs.name.value()) {
        rememberSource(v, v.sources[0]);
      }
    } catch (e) {
      if (current() && !nudge) v.sourceError = String(e);
    } finally {
      if (marker === v.importRequest) v.loadingSources = false;
      if (current()) c.notify();
    }
  });
}

// A registered ID and a project or member path can denote the same source.
// Keep the exact selection keys until the owner removes that row.
export function skillSelection(source, chosen, remote) {
  const keys = new Set([source.repoId, ...(source.repoIds || [])]);
  const active = chosen.some((key) => keys.has(key));
  const disabled = !active && ((remote || source.status) && source.status !== "local" || chosen.length >= 20);
  const next = disabled ? null : active ? chosen.filter((key) => !keys.has(key)) : [...chosen, source.repoId];
  return { active, next };
}

function hasLocalDraft(editor, key) {
  const state=key===editor?.key ? editor.state : editor?.unsaved?.get(key)?.state;
  return !!(state?.body || state?.files?.length || state?.reply || state?.goal);
}

export function unsentBotDraft(v, botId, chats, items = []) {
  for (const item of items) {
    if (item.bot !== botId) continue;
    const key = commentKey(v.host, v.data, item);
    if (key && (v.drafts.storage.getItem(key) ||
      hasLocalDraft(v.comments,key))) return true;
  }
  for (const chat of chats) {
    if (chat.bot !== botId || chat.room) continue;
    const key = draftKey(v.host, v.data, { ...chat, closed: false });
    if (key && (v.drafts.storage.getItem(key) ||
      hasLocalDraft(v.drafts,key))) return true;
  }
  return false;
}

export const pictureKeys = ["face", "color", "outfit", "portrait", "emoji"];
export function currentPicture(v) {
  return { face: v.face || "A1", color: v.color || colors[0], outfit: v.outfit || "",
    portrait: v.portrait || "", emoji: v.emoji || "" };
}
export function cycleFace(v, step) {
  const i = Math.max(faces.indexOf(v.face), 0);
  return faces[(i + step + faces.length) % faces.length];
}

const device = groupMessageId();
export async function createProfile(rpc, args, cx) {
  const identity = { clientDeviceId: device, clientWriteId: groupMessageId() };
  try {
    return await rpc.call("bot.save", { ...args, ...identity });
  } catch (lost) {
    if (!["remote_runtime_unavailable","invalid_runtime_response","runtime_timeout"].includes(lost?.code)) throw lost;
    for (const delay of [0, 250, 1000, 2000]) {
      if (delay) await cx.sleep(delay);
      const answer = await rpc.call("clientWrite.answer", { method: "bot.save", ...identity,
        expectedEnvironment: args.expectedEnvironment, expectedRoot: args.expectedRoot,
        ...(args.expectedOfferRoutes ? {expectedOfferRoutes:args.expectedOfferRoutes} : {}) });
      if (answer?.writeStatus === "accepted") return answer.result;
      if (answer?.writeStatus === "refused") throw Error(answer.message);
      if (answer?.writeStatus !== "pending") break;
    }
    throw lost;
  }
}

// One attempt per visit. The host rechecks the conversation, prompt and delivery state.
export function enteredHome(v, cx) {
  const origin = profileOrigin(v), chat = v.chat, rpc = v.rpc;
  if (!origin || v.rail || v.fleet.settings || !v.active || v.mode !== "home" || v.offline ||
      chat?.kind !== "home" || chat.closed || v.room || !v.bot || v.bot.shareViewer || v.bot.paused || v.bot.archived ||
      chat.bot !== v.bot.id || chat.id !== v.cid || v.data.features?.bots === false) return;
  const visit = JSON.stringify([v.host.key, origin, chat.id, chat.bot]);
  if (v.homeVisit === visit) return;
  v.homeVisit = visit;
  v.homeOpening = visit;
  // Only the host has the full history. Tool events can fill the entire visible page.
  const current = () => !v.closed && v.active && v.homeVisit === visit && v.cid === chat.id &&
    v.rpc === rpc && v.mode === "home" && JSON.stringify(profileOrigin(v)) === JSON.stringify(origin);
  cx.spawn(async (c) => {
    try {
      if (!current()) return;
      const result = await rpc.call("bots.chat.open", { botId: chat.bot, expectedChat: chat.id, ...origin });
      if (current() && result.retried) v.reload(c);
    } catch (e) {
      if (current()) { v.error = String(e); c.notify(); }
    } finally {
      if (v.homeOpening === visit) v.homeOpening = null;
    }
  });
}

export function guardedTab(v, cx, key, editorGuard, openConnectors, loadPath) {
  if (v.mode === "connectors" && v.connectors?.busy) return;
  v.moreProfileTabs = false;
  const bot = v.bot?.id, rpc = v.rpc, destination = JSON.stringify(profileOrigin(v));
  editorGuard(v, cx, (c) => {
    if (v.closed || v.bot?.id !== bot || v.rpc !== rpc || destination !== JSON.stringify(profileOrigin(v))) return;
    if (key === "people") {
      if (v.bot && !v.room) v.loadEditor(c, "people");
      return;
    }
    if (key === "connectors") {
      if (v.mode !== "connectors") openConnectors(v, c);
      return;
    }
    v.mode = "home";
    v.connectors = null;
    v.sideTab = key;
    if (v.searchItems) v.inputs.filter.set_value("");
    v.options = v.searchItems = false;
    v.popup = "";
    v.openModels = null;
    v.panel = 2;
    if (key === "files" && (v.browse?.bot !== v.bot.id || v.browse?.destination !== destination)) loadPath(v, c, []);
    if (key === "home" && v.item) {
      v.item = null;
      v.rememberItem(null);
    }
  });
}

export const botTabs = {
  home: "ホーム", connectors: "コネクター", chats: "チャット", people: "質問できる人", files: "ファイル",
};

export function profileTabs(saved, selected, width, people) {
  const all = Object.keys(botTabs);
  const order = [...new Set([...(Array.isArray(saved) ? saved.filter((key) => all.includes(key)) : []), ...all])];
  const shown = order.filter((key) => key !== "people" || people);
  const labels = new Set(shown);
  const available = width - 16;
  const extra = (key) => 8 + botTabs[key].length * 14;
  let size = shown.length * 32 + shown.reduce((sum, key) => sum + extra(key), 0);
  for (const key of [...shown].reverse()) {
    if (size <= available) break;
    if (key === selected) continue;
    labels.delete(key);
    size -= extra(key);
  }
  let count = shown.length;
  if (size > available) {
    // Reserve the menu and the selected label before fitting the other icons.
    if (labels.has(selected) && available < 64 + extra(selected)) labels.delete(selected);
    const selectedWidth = labels.has(selected) ? extra(selected) : 0;
    count = Math.max(1, Math.floor((available - selectedWidth) / 32) - 1);
    if (!selectedWidth && shown.length * 32 <= available) count = shown.length;
  }
  const visible = shown.slice(0, count);
  if (shown.includes(selected) && !visible.includes(selected)) visible[visible.length - 1] = selected;
  return { order, labels, visible, more: shown.filter((key) => !visible.includes(key)) };
}

export function reorderProfileTabs({ order, visible }, from, to) {
  if (from === to || !visible.includes(from) || !visible.includes(to)) return order;
  const moving = visible.slice();
  moving.splice(visible.indexOf(from), 1);
  moving.splice(visible.indexOf(to), 0, from);
  let index = 0;
  return order.map((key) => visible.includes(key) ? moving[index++] : key);
}

// The settings view may outlive the selected host, editor, or agent.
// Keep the two reads independent so a broken project never hides personal skills.
export function scanSkills(v, cx, paths) {
  const origin = profileOrigin(v), profile = v.profile, rpc = v.rpc;
  if (!origin || !profile || !sameEditor(v) || v.editorPage !== "skills") return;
  for (const item of v.skillScan?.rows?.values() || []) item.query?.release();
  const scan = v.skillScan = { profile, agent: v.agent, own: undefined, projects: undefined, rows: new Map() };
  const current = () => v.skillScan === scan && v.editorPage === "skills" && v.profile === profile &&
    v.agent === scan.agent && sameEditor(v) && v.rpc === rpc && JSON.stringify(profileOrigin(v)) === JSON.stringify(origin);
  scan.current = current;
  for (const own of [true, false]) cx.spawn(async (c) => {
    try {
      const rows = [];
      for (let start = 0; start === 0 || start < paths.length; start += 100) {
        if (!current()) return;
        const result = await rpc.call("bots.skillProjects.scan", {
          ...origin, botId: profile.id, repoIds: own ? [] : paths.slice(start, start+100),
          ...(own ? { ownOnly: true } : { projectsOnly: true }),
        });
        if (!current()) return;
        if (own) { scan.own = result.own || null; return; }
        for (const project of result.projects || []) {
          const seen = rows.find((row) => project.folder ? row.folder === project.folder : row.repoId === project.repoId);
          if (!seen) rows.push(project);
          else seen.repoIds = [...new Set([seen.repoId,...(seen.repoIds || []),project.repoId,...(project.repoIds || [])])];
        }
      }
      scan.projects = rows;
    } catch (error) {
      if (!current()) return;
      if (own) scan.own = null;
      else { scan.projects = []; scan.error = String(error); }
    } finally { if (current()) c.notify(); }
  });
}

export function skillRows(source, query = "", expanded = false) {
  const skills = [...source.skills || [], ...source.agentOnly || []].map((skill) => {
    const by = skill.loadedBy;
    const label = !by || by.length > 1 ? "" : by.length === 0 ? "未読込" :
      by[0] === "claude" ? "Claude のみ" : "Claude 以外";
    return { ...skill, label };
  });
  const search = skills.length >= 10, filter = search && query.trim().toLowerCase();
  const shown = filter ? skills.filter((s) =>
    [s.name,s.description,s.label].some((text) => text?.toLowerCase().includes(filter)))
    : expanded ? skills : skills.slice(0,5);
  return { shown, search, toggle: !filter && skills.length > 5, total: skills.length };
}

export function skillFolder(row) {
  if (row.skillsDirMissing || !row.skillsDir || row.status && row.status !== "local") return;
  return row.skillsDir;
}

// A project can be local to a different Pod. Never interpret that path on this desktop.
export function skillOpener(v, scan, source) {
  const host = v.host, path = skillFolder(source);
  if (!host?.primary || host.machine || host.wsl || v.data?.wslHost || !scan.current() ||
      (source !== scan.own && (!scan.projects?.includes(source) || !source.skills?.length ||
       !skillSelection(source, v.skillLinks ?? scan.profile.skillProjects ?? [], host.machine).active)) ||
      typeof path !== "string" || /[\0\r\n]/.test(path)) return;
  if (host.windows) {
    if (!/^[a-z]:[\\/]/i.test(path) || !/[\\/]skills$/i.test(path) || /[:*"<>?|]/.test(path.slice(2))) return;
    return { command: "explorer.exe", args: ["/select,", path], path };
  }
  if (path.startsWith("/") && !path.startsWith("//") && path.endsWith("/skills"))
    return { command: "/usr/bin/gdbus", args: ["call", "--session", "--dest", "org.freedesktop.FileManager1",
      "--object-path", "/org/freedesktop/FileManager1", "--method", "org.freedesktop.FileManager1.ShowItems",
      JSON.stringify(["file://" + path.split("/").map(encodeURIComponent).join("/")]), ""], path };
}

export function skillSourcesForHost(projects, choices, chosen = []) {
  const keys = new Map();
  for (const p of projects) {
    if (!p.hiddenAt && p.root && p.id) keys.set(p.root, p.id);
    for (const member of p.members || [])
      if (member.path && !keys.has(member.path)) keys.set(member.path,member.id || member.path);
  }
  for (const s of choices) if (s.folder && !keys.has(s.folder)) keys.set(s.folder,s.folder);
  // The scanner retains the first ID when several entries resolve to one folder.
  // Keep aliases for removal without using an old path when adding it again.
  return [...new Set([...keys.values(), ...chosen])];
}

export function toolStateMatches(profile,state) {
  return !!state && state.bot === profile.id && state.revision === profile.revision &&
    state.agent === profile.agent && (profile.project || "") === (state.project || "");
}
