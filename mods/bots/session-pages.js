// Only this settings window owns hydrated results. Never persist snippets,
// source paths or resume commands in the shared desktop state.
// Consent is off. Use only Pod's existing chat names, never previews,
// transcripts, or the provider's session directory.
export function titlePage(snapshot,host,request,count=20) {
  if(snapshot?.environmentId!==host.id || snapshot?.root!==host.root)
    throw Error("接続先が変わりました。");
  const bots=new Map((snapshot.bots||[]).filter(b=>!b.archived && !b.shareViewer).map(b=>[b.id,b.name]));
  const query=request.query.trim().toLowerCase(), terms=query.split(/\s+/);
  const agents=request.filters?.agents;
  const rows=[];
  if(snapshot.features?.bots!==false && query) for(const c of snapshot.chats||[]) {
    if(!bots.has(c.bot) || !c.id || c.room || c.shareViewer || !["home","chat","worker"].includes(c.kind) ||
      agents && !agents.includes(c.agent)) continue;
    const title=[bots.get(c.bot),c.title].filter(Boolean).join(" · ");
    const text=title.toLowerCase();
    if(!terms.every(term=>text.includes(term)))continue;
    const date=new Date(c.latest_at||c.created);
    rows.push({executionHostId:host.id,hostName:host.name,chatId:c.id,agent:c.agent,title,
      updatedAt:Number.isFinite(date.getTime())?date.toISOString():"",score:text.includes(query)?2:1});
  }
  rows.sort((a,b)=>(request.filters?.sort==="newest"?0:b.score-a.score)||
    (a.updatedAt===b.updatedAt?0:a.updatedAt>b.updatedAt?-1:1));
  return {titleOnly:true,hits:rows.slice(0,count),more:rows.length>count,
    walks:[{id:host.id,host:{root:host.root,name:host.name},status:"searched"}]};
}

export function sessionPageKey(hosts, request) {
  return JSON.stringify([hosts.map(h => [h.id,h.root]).sort(),request]);
}

export async function sessionPage(hosts, request, prior = null, mayRestart = true) {
  const key = sessionPageKey(hosts, request);
  if (prior?.key !== key) prior = null;
  const limit = Math.max(1, Math.min(100, request.limit || 20));
  const walks = hosts.map(host => {
    const old = prior?.walks.find(w => w.id === host.id);
    return { id:host.id, host, cursor:old?.cursor, pending:old?.pending.slice() || [],
      more:old?.more ?? true, status:old?.status || "", pages:0, stopped:false,
      incomplete:old?.incomplete || false };
  }).sort((a,b)=>a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  let stale = false;
  async function load(w) {
    while (!w.pending.length && w.more && !w.stopped && w.pages < 3) {
      w.pages++;
      let result;
      try {
        result = await w.host.search({ ...request, ...(w.cursor ? {cursor:w.cursor} : {}) });
      } catch (error) {
        w.status = "unreachable";
        w.stopped = true;
        return;
      }
      if (result?.kind !== "results" || !Array.isArray(result.hits)) {
        stale ||= result?.kind === "stale-cursor";
        w.status = result?.reason || result?.kind || "no-service";
        w.more = false;
        return;
      }
      w.status = "searched";
      w.pending = result.hits.map(hit=>({ ...hit, executionHostId:w.id, hostName:w.host.name }));
      w.incomplete ||= Object.values(result.truncated || {}).some(Boolean);
      const next = result.page?.cursor;
      w.more = !!(result.page?.hasMore && next && next !== w.cursor);
      w.cursor = next;
    }
  }
  const newest = request.filters?.sort === "newest";
  const hits = [];
  let after = prior?.after;
  while (hits.length < limit) {
    await Promise.all(walks.map(load));
    if (stale && mayRestart) return { ...await sessionPage(hosts, request, null, false), restarted:true };
    const ready = walks.filter(w=>w.pending.length);
    if (!ready.length) break;
    const winner = newest ? ready.reduce((best,w)=>
      (w.pending[0].updatedAt || "") > (best.pending[0].updatedAt || "") ? w : best)
      : (ready.find(w=>w.id > (after || "")) || ready[0]);
    hits.push(winner.pending.shift());
    after = winner.id;
  }
  return {key, after, hits, walks, more:walks.some(w=>w.pending.length || w.more)};
}
