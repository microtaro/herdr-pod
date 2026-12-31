// Keep both authenticated routes. An installation id is not a Bot id or an hc alias.
import { profileOrigin, sameEditor } from "./profile.js";

export function route(panel) {
  if (!panel || panel.closed || panel.offline || !panel.ready || panel.data.features?.bots === false ||
      panel.data.offerProtocol !== 1 || panel.data.createProtocol !== 1) return null;
  const origin = profileOrigin(panel);
  if (!origin || !panel.fleet.panels.includes(panel)) return null;
  const h = panel.host;
  if (h.machine && (!h.environmentId || !h.core)) return null;
  const id = origin.expectedEnvironment;
  const matching = panel.fleet.panels.filter(p => !p.closed && (p.data?.environmentId || p.host.environmentId) === id);
  if (matching.length !== 1) return null;
  const binding=panel.fleet.panels.find(p=>p.host.primary)?.data?.offerBindings?.[id];
  const runtime=panel.data.offerRuntime;
  const watched=panel.rpc.offerRuntime;
  if (h.machine && (!binding || !(runtime?.kind==="direct" || runtime?.kind==="listener" && runtime.id) ||
      watched!==undefined && (watched?.kind!==runtime.kind || watched?.id!==runtime.id))) return null;
  const registration=h.machine ? {environmentId:id,core:h.core,binding,runtime} : null;
  return { panel, origin, id, rpc:panel.rpc, session:panel.rpc.session,registration,
    key:JSON.stringify([h.key,h.core,h.machine,h.cli,id,origin.expectedRoot,panel.data.offerProtocol,binding,runtime?.kind,runtime?.id]) };
}

export function valid(target) {
  const next = route(target?.panel);
  return !!next && next.key === target.key && next.rpc === target.rpc && next.session === target.session;
}

export function destination(v, offer) {
  const id = offer.remote?.reservation?.destinationInstallationId || offer.destination?.installationId;
  if (!id || !offer.remote && offer.answer?.choice==="created") return route(v);
  if (offer.destination?.installationId===id && offer.destination.revision &&
      v.data.offerBindings?.[id]!==offer.destination.revision && !offer.remote) return null;
  const target = v.fleet.panels.find(p => (p.data?.environmentId || p.host.environmentId) === id);
  if (offer.destination?.installationId === id && offer.destination.rootHash &&
      offer.destination.rootHash !== target?.data?.offerRoot) return null;
  return route(target);
}

export async function checked(target, method, values = {}, peer = null) {
  if (!valid(target) || peer && !valid(peer)) throw Error("実行先を確認してください。");
  const selected=[target.registration,peer?.registration].filter(Boolean);
  const result = await target.rpc.call(method, { ...values, ...target.origin,
    ...(selected.length ? {expectedOfferRoutes:selected} : {}) });
  if (!valid(target) || peer && !valid(peer)) throw Error("接続先が変わりました。再確認してください。");
  return result;
}

function hasAgent(value, agent) {
  const name = agent === "agy" ? "antigravity" : agent;
  return !!value?.agents?.includes(name) && !value.unavailable?.[name];
}

// Share an in-flight read and a short-lived success only on the same live connection.
const cache = new Map();
// A direct hc command has no persistent runtime. Retain only a display hint
// on this card's selected route, never the Agent list or permission to create.
const directReady = new WeakMap();
export async function agentCheck(target, agent, prior, clock = Date.now) {
  if (!agent) return "ready";
  if (!valid(target)) {
    directReady.delete(target);
    return "failed";
  }
  let entry = cache.get(target.key);
  const direct=target.registration?.runtime.kind==="direct";
  const keep=prior==="ready" && (!direct || directReady.get(target)?.has(agent));
  if (!entry || entry.session !== target.session || entry.rpc !== target.rpc ||
      (!entry.loading && (direct || clock() - entry.finished >= 60000))) {
    entry = { loading:true, session:target.session, rpc:target.rpc };
    entry.read = checked(target,"bots.agentChoices").then(value => {
      if (!Array.isArray(value?.agents)) throw Error("Agent 一覧を取得できません。");
      if (direct && cache.get(target.key)===entry) cache.delete(target.key);
      entry.finished = clock();
      entry.loading = false;
      return value;
    });
    cache.set(target.key,entry);
    if (cache.size > 32) cache.delete(cache.keys().next().value);
  } else if (!entry.loading && target.registration) {
    // A watch can be inside its five-second wait when the peer restarts.
    // Share the identity check as well, without re-reading the Agent list.
    entry.probe ??= checked(target,"bots.offer.checkRuntime").finally(()=>{entry.probe=null;});
    try {
      if (await entry.probe !== true) throw Error("提案の接続先を確認してください。");
    } catch {
      if (cache.get(target.key)===entry) cache.delete(target.key);
      return "failed";
    }
  }
  try {
    const value = await entry.read;
    if (!valid(target) || value.environmentId && value.environmentId!==target.id) {
      directReady.delete(target);
      if (cache.get(target.key)===entry) cache.delete(target.key);
      return "failed";
    }
    const reason=value.unavailable?.[agent==="agy"?"antigravity":agent];
    if (reason==="check-failed" || reason?.reason==="check-failed") {
      if (cache.get(target.key)===entry) cache.delete(target.key);
      return keep ? "ready" : "failed";
    }
    const ready=hasAgent(value,agent);
    if (direct) {
      if (ready) {
        if (!directReady.has(target)) directReady.set(target,new Set());
        directReady.get(target).add(agent);
      } else directReady.get(target)?.delete(agent);
    }
    return ready ? "ready" : "unavailable";
  } catch (error) {
    if (cache.get(target.key) === entry) cache.delete(target.key);
    if (!valid(target) || String(error).includes("offer_runtime_changed")) {
      directReady.delete(target);
      return "failed";
    }
    return keep ? "ready" : "failed";
  }
}

export function keyOf(o) {
  return { botId:o.botId, offerId:o.offerId };
}

export function asked(v,o,target) {
  return !target || v.bot?.shareViewer || o.remote || o.answer || !route(v) ? null :
    o.agent || (o.destination ? v.bot?.agent : null);
}

export function remoteCreate(values) {
  // Copy editor fields from the destination only. No local worktree or import paths.
  if (values.portrait || values.importFolder || values.importFrom || values.fromShare ||
      values.host_mcp || values.tools && values.tools !== "{}") throw Error("元のホスト専用の項目を外してください。");
  const create = {};
  for (const key of ["name","role","seed","agent","model","effort","serviceTier","launch","emoji","face","outfit",
    "color","permission","permissionMode","delegate","codeWork","questions","greet","follow","folder","memory","idle",
    "template","fromTemplate","templateNameShown","project","projectId","expectedProject"])
    if (values[key] !== undefined) create[key] = values[key];
  return create;
}

export async function accept(source, target, offer, values, active = () => true) {
  if (source.id === target.id || !valid(source) || !active()) throw Error("提案元と作成先を確認してください。");
  const create = remoteCreate(values);
  const choices = await checked(target,"bots.agentChoices",{ proposedName:create.name,podOffer:true });
  if (choices?.environmentId !== target.id || choices.offer?.podProtocol !== 1 ||
      !choices.offer.botsEnabled || choices.offer.nameTaken !== false || !hasAgent(choices,create.agent))
    throw Error(choices?.offer?.nameTaken ? "bot_name_taken この名前は使用中です。" : "作成先の Bots と Agent を確認してください。");
  if (!active() || !valid(target)) throw Error("作成先を確認してください。");
  const state = await checked(source,"bots.offer.reserve",{ offer:keyOf(offer), destinationInstallationId:target.id,create },target);
  if (!matches(state,source,target,offer)) throw Error("提案の予約が異なります。");
  if (state.result) return state;
  if (!active() || !valid(source)) throw Error("予約を確認してください。");
  const receipt = await checked(target,"bots.offer.create",{reservation:state.reservation,create},source);
  return settle(source,target,state,receipt);
}

function matches(state,source,target,o) {
  const r = state?.reservation;
  return r?.sourceInstallationId === source.id && r.destinationInstallationId === target.id &&
    r.offer?.botId === o.botId && r.offer.offerId === o.offerId && !!r.attemptId && !!r.digest;
}

async function settle(source,target,state,receipt) {
  const r = state.reservation;
  if (!valid(target) || !matches(receipt,source,target,r.offer) ||
      r.attemptId !== receipt.reservation.attemptId || r.digest !== receipt.reservation.digest)
    throw Error("作成先の受領記録が予約と一致しません。");
  return checked(source,"bots.offer.settle",receipt,target);
}

export async function recover(source,target,o) {
  const state = await checked(source,"bots.offer.reservation",keyOf(o));
  if (!state) return null;
  if (!target || !matches(state,source,target,o) ||
      o.remote?.reservation && o.remote.reservation.attemptId !== state.reservation.attemptId)
    throw Error("提案の予約を再度確認してください。");
  let receipt = await checked(target,"bots.offer.lookup",state.reservation,source);
  if (!receipt && !state.result) {
    if (!valid(source)) throw Error("提案元を確認してください。");
    receipt = await checked(target,"bots.offer.abandon",state.reservation,source);
  }
  return receipt ? settle(source,target,state,receipt) : state;
}

export async function readHome(target, bot) {
  const data = await checked(target,"snapshot");
  if (data.environmentId !== target.id || data.root !== target.origin.expectedRoot ||
      !data.bots?.some(b => b.id === bot && !b.archived)) return null;
  return data.chats?.find(c => c.kind === "home" && c.bot === bot && !c.closed)?.id || null;
}

export function transferOffer(v,target) {
  if (!v.fromOffer) return;
  if (!valid(v.proposalSource) || !route(target)) throw Error("作成提案のホストを確認してください。");
  target.proposalSource = v.proposalSource;
  target.proposalTarget = route(target);
  target.fromOffer = v.fromOffer;
  target.offerSeed = v.offerSeed;
  target.offeredWorktrees = target === v.proposalSource.panel ? v.offerSeed.worktrees : null;
  for (const key of ["watches","does","reports"]) target.inputs[key].set_value(v.inputs[key].value());
}

export function saveOffer(v,cx,data) {
  const {proposalSource:source,proposalTarget:target,editorOrigin:editor,offerSeed:o} = v;
  const current = () => sameEditor(v) && v.active && v.editorOrigin === editor && v.mode === "new" &&
    v.proposalSource === source && v.proposalTarget === target && valid(source) && valid(target) &&
    source.panel.data.bots.some(b => b.id === o.botId && !b.shareViewer && !b.archived);
  if (!current() || target.panel !== v) {v.error="提案元と作成先を開き直してください。";return true;}
  if (source.panel === target.panel) {
    if (source.registration) data.expectedOfferRoutes=[source.registration];
    return false;
  }
  if (v.busy) return true;
  v.busy = true;
  v.error = "";
  cx.spawn(async c => {
    let answered = false;
    try {
      const state = await accept(source,target,o,data,current);
      answered = !!state;
      if (!state?.result || state.result.state !== "created") throw Error("作成結果を再確認してください。");
      const chat = await readHome(target,state.result.botId);
      if (!chat) throw Error("作成先のホームが見つかりません。");
    } catch (error) {
      if (current()) v.error = String(error);
      try { answered = !!(await checked(source,"bots.offer.reservation",keyOf(o))); }
      catch { answered=true; }
    } finally {
      if (v.editorOrigin === editor && answered && !v.closed) {
        v.mode = "home";
        if (v.active && valid(source)) {
          v.fleet.switchHost(source.panel,c);
          if (v.error) source.panel.error = v.error;
        }
      }
      v.busy = false;
      if (!v.closed) v.reload(c);
      if (valid(source)) source.panel.reload(c);
      c.notify();
    }
  });
  return true;
}
