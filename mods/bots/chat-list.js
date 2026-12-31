import { profileOrigin } from "./profile.js";

export function chatScope(v) {
  const origin = profileOrigin(v);
  if (!origin || !v.bot || v.room || v.bot.archived || v.chat?.bot !== v.bot.id) return null;
  return JSON.stringify([v.host.key, origin.expectedEnvironment, origin.expectedRoot, v.bot.id]);
}

export function pageSize(total, shown) {
  return total - shown <= 1 ? total : shown;
}

export function replacementHome(old, data, id) {
  if (!id || !old.environmentId || !old.root || old.environmentId !== data.environmentId || old.root !== data.root) return;
  const before = old.chats.find((r) => r.id === id && r.kind === "home" && !r.closed);
  if (!before || !data.chats.some((c) => c.id === id && c.bot === before.bot && c.tab_hidden && c.kind === "chat")) return;
  return data.chats.find((r) => r.kind === "home" && r.bot === before.bot && !r.closed && !r.room);
}

export function foldRuns(rows, held) {
  const groups = [];
  for (const chat of rows) {
    const job = chat.foldableRunOf && !held(chat) ? chat.foldableRunOf : null;
    const previous = groups[groups.length-1];
    if (job && previous?.job === job && previous.chat.closed === chat.closed) previous.older.push(chat);
    else groups.push({ chat, job, older:[] });
  }
  return groups.flatMap((g) => g.older.length !== 1 ? [g] :
    [{ chat:g.chat, older:[] },{ chat:g.older[0], older:[] }]);
}

function priority(chat) {
  if (chat.closed) return 4;
  if (chat.kind === "home") return 0;
  if (chat.live === "needs-you" || chat.running?.some?.((w) => w.state === "needs-you")) return 1;
  return chat.live === "replying" || chat.runningTotal > 0 ? 2 : 3;
}

export function orderChats(rows, bot) {
  const visible = rows.filter((c) => c.bot === bot && !c.room && c.kind !== "worker");
  const groups = rows.filter((c) => c.bot === bot && c.room && c.kind === "group");
  if (groups.length) {
    const index = visible.findIndex((c) => c.kind === "home" && !c.closed);
    if (index >= 0) {
      const home = { ...visible[index] };
      for (const key of ["running", "finished"]) {
        home[key] = [home, ...groups].flatMap((c) => c[key] || []);
        home[key + "Total"] = [visible[index], ...groups].reduce((n, c) => n + (c[key + "Total"] || 0), 0);
      }
      home.sources = [visible[index], ...groups];
      visible[index] = home;
    }
  }
  return visible.sort((a, b) => priority(a) - priority(b) || b.lastActiveAt - a.lastActiveAt);
}

export function chatWorkers(chat) {
  const workers = [...(chat.running || []), ...(chat.finished || [])];
  const rank = (w) => w.ended ? 2 : w.state === "needs-you" ? 0 : 1;
  const used = new Set();
  return workers.filter((w) => !used.has(w.key) && used.add(w.key))
    .sort((a,b) => rank(a) - rank(b) || (b.ended || b.created) - (a.ended || a.created) || b.id - a.id);
}

export function chatHits(data, bot) {
  const chats = [], workers = [], found = new Set();
  const byId = new Map((data?.chats || []).filter((c) => c.bot === bot && !c.room).map((c) => [c.id,c]));
  const matches = new Map();
  for (const match of data?.matches || []) {
    if (!byId.has(match.chatId) || matches.get(match.chatId) === null) continue;
    if (match.workerKeys == null) matches.set(match.chatId,null);
    else {
      const keys = matches.get(match.chatId) || new Set();
      for (const key of match.workerKeys) keys.add(key);
      matches.set(match.chatId,keys);
    }
  }
  for (const [id,keys] of matches) {
    const row = byId.get(id);
    if (!keys) chats.push(row);
    else for (const worker of row.workers || []) {
      const key = worker.dispatchKey ?? worker.key ?? worker.id;
      if (worker.bot !== bot || worker.kind !== "worker" || !keys.has(key) || found.has(key)) continue;
      found.add(key);
      workers.push(worker);
    }
  }
  return { chats, workers };
}

export function clearChatSearch(v) {
  v.inputs.chatSearch.set_value("");
  v.inputs.chatSearch.focus();
  if (v.chatList) v.chatList.key = null;
}

function active(v, state) {
  return !v.closed && !v.offline && v.active && v.rpc === state.rpc && v.chatList === state &&
    v.sideTab === "chats" && v.mode === "home" && chatScope(v) === state.scope;
}

// Only a change in the list (or a different search term) invalidates the read.
// Keep the last good answer while a replacement is on the wire.
export function loadChatList(v, cx) {
  const scope = chatScope(v);
  if (!scope || !v.active || v.offline || v.mode !== "home") {
    if (v.chatList) v.chatList.key = null;
    return null;
  }
  const bot = v.bot.id, rpc = v.rpc;
  if (v.chatList?.scope !== scope || v.chatList.rpc !== rpc) {
    v.chatList = { scope, rpc, bot, limit: 8, expanded: new Map(), pages: new Map(), runs:new Set() };
    v.chatTreeScroll?.scroll_to_item(0);
  }
  const state = v.chatList;
  const q = v.inputs.chatSearch.value().trim();
  const rows = v.data.chats.filter((c) => c.bot === bot);
  const key = JSON.stringify([q, v.data.revision, rows.map((c) =>
    [c.id,c.latest,c.closed,c.title,c.running,c.unread,c.sidebarWorkerPending,c.sidebarWorkerEnded,
      c.queued,c.resume_at,c.last_delivery,c.preview,c.seen,c.agent]),
    q ? null : v.data.approvals?.map((a) => a.id)]);
  if (key === state.key) return state;
  if (q && q !== state.query) v.chatHitScroll?.scroll_to_item(0);
  const ticket = {};
  Object.assign(state, { key, query: q, ticket, loading: true, error: "", pages: new Map() });
  const current = () => active(v, state) && ticket === state.ticket && key === state.key &&
    q === v.inputs.chatSearch.value().trim();
  const params = { botId: bot, ...profileOrigin(v) };
  cx.spawn(async (c) => {
    try {
      await c.sleep(q ? 175 : 0);
      if (!current()) return;
      const result = q ? await rpc.call("bots.chats.search", { ...params, query: q }) :
        await rpc.call("bots.chatTree", { ...params, all: true, limit: Math.min(100,Math.max(6,...Array.from(state.expanded.values(),n => n+1))) });
      if (!current()) return;
      if (q) state.hits = { ...chatHits(result, bot), more: result.more };
      else state.rows = result.chats.filter((r) => r.bot === bot);
    } catch (e) {
      if (current()) state.error = String(e);
    } finally {
      if (state.ticket === ticket) {
        state.loading = false;
        if (!current()) state.key = null;
        c.notify();
      }
    }
  });
  return state;
}

export function expandWorkers(v, cx, state, chat, count) {
  if (!active(v,state) || state.query || state.loading || state.pages.has(chat.id)) return;
  state.expanded.set(chat.id, count);
  const pages = state.pages;
  const { bot, rpc } = state;
  const sources = (chat.sources || [chat]).filter((c) => c.hasMoreFinished && c.finishedAfter);
  if (!sources.length || (sources.length === 1 && chatWorkers(chat).length >= count + 1)) return;
  pages.set(chat.id, true);
  const current = () => active(v,state) && state.pages === pages && !state.query;
  cx.spawn(async (c) => {
    try {
      for (const source of sources) {
        if (!current()) return;
        const args = { botId: bot, ...profileOrigin(v), all: true, chatId: source.id,
          limit: Math.min(100,Math.max(8,count + 1 - (source.finished?.length || 0))), finishedAfter: source.finishedAfter };
        const data = await rpc.call("bots.chatTree", args);
        if (!current()) return;
        const next = data.chats.find((r) => r.id === source.id && r.bot === bot);
        if (!next) throw Error("会話が変更されました。");
        const all = new Map([...source.finished, ...next.finished].map((r) => [r.key,r]));
        source.finished = [...all.values()];
        source.hasMoreFinished = next.hasMoreFinished;
        source.finishedAfter = next.finishedAfter;
        source.finishedTotal = next.finishedTotal;
      }
    } catch (e) {
      if (current()) state.error = String(e);
    } finally {
      pages.delete(chat.id);
      c.notify();
    }
  });
}

export function adoptionRequest(v,home) {
  const origin = profileOrigin(v), b = v.bot, target = v.chat;
  if (!home || !origin || v.offline || !b || b.paused || b.archived || b.shareViewer || b.revision == null ||
      home.kind !== "home" || home.closed || home.bot !== b.id || !target?.agent || target.id !== v.cid ||
      target.bot !== b.id || target.kind !== "chat" || target.room || target.cwd !== b.home || target.closed || target.tab_hidden) return;
  return { botId:b.id, chat:home.id, next:target.id, expectedRevision:b.revision, expectedAgent:target.agent, ...origin };
}

export function historyRequest(v, chat) {
  const origin = profileOrigin(v);
  if (!origin || v.offline || v.room || chat.room || chat.bot !== v.bot?.id || v.bot?.shareViewer ||
      !["worker","auto","chat"].includes(chat.kind) || (!chat.closed && (chat.kind === "chat" || v.host.machine))) return;
  if (chat.closed && (v.bot.paused || v.bot.archived || chat.created == null)) return;
  return { host:v.host.key, rpc:v.rpc, method:chat.closed ? "chat.reopen" : "chat.close",
    params:{ chat:chat.id, bot:chat.bot, ...origin,
      ...(chat.closed ? {expectedKind:chat.kind, expectedCreated:chat.created} : {expectedClosed:false}) } };
}

export function orderedTabs(v, saved = {}) {
  const candidates = v.data.chats.filter((c) => c.bot === v.bot.id && !c.room &&
    ["home", "chat"].includes(c.kind) && !c.previewTab &&
    (c.kind === "home" || c.id === v.cid || (!c.closed && (!c.tab_hidden || v.localTabs?.has(chatScope(v)+c.id))
      && !v.hiddenTabs?.has(chatScope(v) + c.id))));
  const earlier = (a,b) => a.created - b.created || a.id.localeCompare(b.id);
  const first = candidates.filter((c) => c.kind === "home" && !c.closed).sort(earlier)[0];
  const rows = candidates.filter((c) => c.kind === "chat").sort(earlier);
  for (const c of rows.slice().filter((c) => Number.isInteger(saved[c.id]?.index))
    .sort((a,b) => saved[a.id].index - saved[b.id].index)) {
    rows.splice(rows.indexOf(c),1);
    rows.splice(Math.max(0,saved[c.id].index-1),0,c);
  }
  rows.sort((a,b) => +!!saved[b.id]?.pin - +!!saved[a.id]?.pin);
  return first ? [first,...rows] : rows;
}

export function visibleElsewhere(windows, owner, scope, id) {
  return Object.entries(windows || {}).some(([key,row]) =>
    key !== owner && row?.scope === scope && row.tabs?.includes(id));
}

// A local override should survive a failed write. A successful close belongs
// to the original scope even if another Bot is now selected.
export async function closeVisibleTab(v, rpc, origin, tab, style, index, keep, stamp) {
  const scope = chatScope(v);
  if (!scope || tab.bot !== v.bot.id || tab.kind !== "chat" || tab.closed || style.pin) return false;
  if (!keep) await rpc.call("chat.tab", { chat:tab.id, bot:tab.bot, visible:false, ...origin });
  if (v.closed) return false;
  const same = v.active && !v.offline && v.rpc === rpc && scope === chatScope(v);
  if (same && v.cid === tab.id && v.navigationStamp !== stamp) return false;
  v.localTabs?.delete(scope + tab.id);
  v.hiddenTabs ||= new Set();
  v.hiddenTabs.add(scope + tab.id);
  if (!keep) {
    v.closedTabs ||= new Map();
    v.closedTabs.set(scope, rememberClosed(v.closedTabs.get(scope) || [], {
      ...style, id:tab.id, index, agent:tab.agent, scope,
    }));
  }
  return same && v.cid === tab.id && v.navigationStamp === stamp;
}

export function rememberClosed(stack, tab) {
  return [tab,...stack.filter((row) => row.id !== tab.id)].slice(0,30);
}

export function reopenCandidate(stack, v, visible) {
  const existing = new Set(v.data.chats.filter((c) => !c.room && c.bot === v.bot.id &&
    c.kind === "chat" && !c.closed).map((c) => c.id));
  const open = new Set(visible.map((c) => c.id));
  return stack.find((r) => (!r.scope || r.scope === chatScope(v)) && existing.has(r.id) && !open.has(r.id)) || null;
}

export function preferredAgent(v, agent) {
  return v.agentOptions?.find((a) => a.agent === (agent || v.bot.agent) && a.installed);
}

export function startSideChat(v, cx, agent) {
  const origin = profileOrigin(v);
  if (!origin || !chatScope(v) || !v.active || v.busy || v.offline || v.bot.paused || v.bot.shareViewer) return;
  if (!preferredAgent(v,agent)) {
    v.error = "実行先に利用できる Agent がありません。Agent 設定を確認してください。";
    return;
  }
  v.requestOpenChat(cx, "bots.session.start", { botId: v.bot.id, agent,
    ...(v.bot.revision == null ? {} : { expectedRevision:v.bot.revision }), ...origin }, { resultKey: "sessionId" });
}

export function panelClosed(v) {
  const scope = chatScope(v);
  return !v.tabs && scope && localStorage.getItem("bots.panelClosed:" + scope) === "yes";
}

export function setPanelClosed(v, closed) {
  if (v.tabs || !chatScope(v)) return;
  const key = "bots.panelClosed:" + chatScope(v);
  try {
    if (closed) localStorage.setItem(key, "yes");
    else localStorage.removeItem(key);
  } catch {
    v.error = "パネルの表示設定を保存できません。";
  }
}
