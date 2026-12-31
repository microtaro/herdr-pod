import { profileOrigin } from "./profile.js";

export function peoplePicker(g) {
  return { selected: [], owner: g.state.current.userId, route: g.scope?.route };
}

export function peopleRows(g) {
  const { selected, found, owner, query } = g.picking;
  const used = g.people.length + selected.length;
  const other = g.state.routes
    .filter((r) => r.bot === g.bot && r.enabled && r.id !== g.scope?.route)
    .reduce((n, r) => n + r.members.length, 0);
  const total = (g.state.botMembers?.[g.bot] || 0) + other + used;
  // Older hosts accepted 20 and did not advertise a limit.
  const limit = g.state.memberLimit === 50 ? 50 : 20;
  const org=g.picking.workspace;
  const ids=new Set([...g.people,...selected].map((u)=>u.userId));
  if (org) {
    for (const r of g.state.routes)
      if (r.bot===g.bot && r.enabled && r.id!==g.scope?.route && r.repo?.split("/")[0].toLowerCase()===org)
        for (const u of r.members) ids.add(u.userId);
  }
  const workspace=ids.size;
  const full = used >= limit || total >= 200 || workspace>=limit && !ids.has(found?.userId);
  const matches = (u) => u.login.toLowerCase().includes((query || "").toLowerCase());
  const chosen = selected.filter((u) => u.userId !== found?.userId);
  const already = g.people.filter((u) => matches(u) || u.userId === found?.userId);
  const own = !query || found?.userId === owner;
  const isOwner = (g.state.accounts || []).some((a)=>a.userId===found?.userId);
  const person = found && !isOwner && found.userId !== owner && !already.some((u) => u.userId === found.userId) ? found : null;
  return { chosen, already, person, own, isOwner, used, workspace, total, limit, full };
}

export function togglePerson(g, u) {
  const pick = g.picking;
  const index = pick.selected.findIndex((x) => x.userId === u.userId);
  if (index >= 0) pick.selected.splice(index, 1);
  else {
    const { full, person } = peopleRows(g);
    if (!full && person === u) pick.selected.push(u);
  }
}

// The live field looks up a single GitHub login. A refresh, account change,
// new search or return to the connector picker invalidates the pending result.
export function searchPeople(v, cx) {
  const g = v.github, pick = g?.picking;
  if (!pick || v.mode !== "github" || g.page !== "connect") return;
  const read = () => v.inputs.ghUser.value().trim().replace(/^@/, "");
  const query = read(), rpc = v.rpc, origin = profileOrigin(v), bot = g.bot;
  const ticket = {};
  Object.assign(pick, { query, ticket, loading: false, found: null, error: "" });
  if (!query) return cx.notify();
  if (!/^[a-z0-9][a-z0-9_-]{0,38}$/i.test(query)) {
    pick.error = "GitHub のユーザー名を確認してください。";
    return cx.notify();
  }
  const current = () => pick.ticket === ticket && v.github === g && g.picking === pick &&
    v.active && !v.closed && !v.offline && v.mode === "github" && g.page === "connect" &&
    !g.review && g.bot === bot && pick.route === g.scope?.route && g.state?.current?.userId === pick.owner &&
    rpc === v.rpc && read() === query && JSON.stringify(origin) === JSON.stringify(profileOrigin(v));
  pick.loading = true;
  cx.spawn(async (c) => {
    try {
      await c.sleep(250);
      if (!current()) return;
      if (!origin) throw Error("実行先の接続を確認してください。");
      const r = await rpc.call("bots.github.users", { query, userId: pick.owner, ...origin });
      if (!current()) return;
      if (r.error === "signed_out") throw Error("実行先の GitHub にサインインしてください。");
      const u = r.value?.members?.[0];
      if (!u?.id || u.name?.toLowerCase() !== query.toLowerCase())
        throw Error("ユーザー名が一致しません。");
      pick.found = { login: u.name, userId: u.id };
    } catch (error) {
      if (current()) pick.error = String(error);
    } finally {
      if (pick.ticket === ticket) pick.loading = false;
      c.notify();
    }
  });
  cx.notify();
}
