// Only public display metadata crosses mod boundaries. The selected host and
// bot are fixed by the Pod view, never by a provider's reply.
export const registry = "herdr-pod.connectors.v1";
export const nativeGitHub = {
  mod: "github", name: "GitHub", description: "Issue と PR でのメンションとイベント",
};

const validText = (s, limit) => typeof s === "string" && s.trim() && s.length <= limit &&
  !/[\u0000-\u001f\u007f]/.test(s);

export function providers(entries) {
  const result = [nativeGitHub];
  const seen = new Set(["github", "bots", "pod-side"]);
  if (!Array.isArray(entries)) return result;
  for (const item of entries) {
    const mod = item?.mod;
    if (typeof mod !== "string" || !/^[a-z][a-z0-9_-]{0,63}$/.test(mod) || seen.has(mod)) continue;
    if (!validText(item.name, 64)) continue;
    seen.add(mod);
    result.push({ mod, name: item.name.trim(),
      description: validText(item.description, 160) ? item.description.trim() : "" });
  }
  return result;
}

export function candidates(all, filter, text, links = []) {
  const q = text.trim().toLowerCase();
  return all.filter((p) => {
    const added = links.some((l) => l.mod === p.mod && l.enabled !== 0);
    if (["webhook","webhooks"].includes(p.mod) && !added) return false;
    const category = p.category || (p.mod === "github" ? "builtin" : "mod");
    return (filter === "all" || category === filter || filter === "added" && added) &&
      [p.name,p.mod,p.description].some((s) => s.toLowerCase().includes(q));
  });
}

export function linkRequest(botId, mod, offer) {
  if (typeof offer?.externalId !== "string" || !/^[a-zA-Z0-9_.:@-]{1,160}$/.test(offer.externalId) ||
      !validText(offer.label, 64)) return null;
  return { botId, mod, externalId: offer.externalId, label: offer.label.trim() };
}

// An account can appear on several hosts. Keep the actual targets separate:
// picking a default or unlinking always applies to one execution host.
export function accountGroups(panels) {
  const groups = new Map();
  for (const panel of panels) {
    if (panel.offline || !panel.ready) continue;
    const { bots, accounts, links } = panel.data;
    for (const account of accounts) {
      const ids = new Set(links.filter((r) => r.mod === "github" && r.userId === account.userId)
        .map((r) => r.botId));
      if (!groups.has(account.userId)) groups.set(account.userId, []);
      groups.get(account.userId).push({ panel, account, candidates: bots.filter((b) => ids.has(b.id)) });
    }
  }
  return [...groups.values()];
}

export function connectorSummary(all, links) {
  const services = new Map(all.map((p) => [p.mod, { ...p, total: 0, errors: 0, registered: true }]));
  for (const { mod, total, errors } of links) {
    if (!services.has(mod)) services.set(mod, { mod, name: mod, total: 0, errors: 0, registered: false });
    const entry = services.get(mod);
    entry.total += total;
    entry.errors += errors;
  }
  return [...services.values()];
}


// The host validates each URL again before saving it. Catalog rows carry
// display data and addresses only, never commands, headers or user secrets.
export const mcpApps = [
  ["vercel","Vercel","デプロイとログの確認","mcp.vercel.com"],
  ["cloudflare","Cloudflare","Workers と DNS の管理","mcp.cloudflare.com/mcp"],
  ["supabase","Supabase","データベースの照会と管理","mcp.supabase.com/mcp"],
  ["neon","Neon","SQL の実行とブランチの管理","mcp.neon.tech/mcp"],
  ["netlify","Netlify","サイトの配信とビルドの確認","mcp.netlify.com/mcp"],
  ["gitlab","GitLab","Issue とマージリクエストの確認・更新","{host}/api/v4/mcp"],
  ["context7","Context7","ライブラリの資料と使用例","mcp.context7.com/mcp"],
  ["sentry","Sentry","エラーと原因の調査","mcp.sentry.dev/mcp","monitoring"],
  ["datadog","Datadog","ログ・メトリクス・監視項目の検索","mcp.{site}/v1/mcp","monitoring"],
  ["posthog","PostHog","利用状況と機能フラグの確認","mcp.posthog.com/mcp","monitoring"],
  ["atlassian","Atlassian","Jira と Confluence の参照","mcp.atlassian.com/v2/mcp","docs"],
  ["notion","Notion","ページの検索と編集","mcp.notion.com/mcp","docs"],
  ["clickup","ClickUp","タスクと文書の管理","mcp.clickup.com/mcp","docs"],
  ["airtable","Airtable","テーブルの照会と編集","mcp.airtable.com/mcp","docs"],
  ["todoist","Todoist","タスクの整理","ai.todoist.net/mcp","docs"],
  ["zapier","Zapier","登録済みの操作を実行","mcp.zapier.com/api/v1/connect","docs"],
  ["granola","Granola","会議のメモと記録の検索","mcp.granola.ai/mcp","mail"],
  ["stripe","Stripe","支払いと顧客の確認","mcp.stripe.com","sales"],
  ["intercom","Intercom","会話・連絡先・記事の検索","mcp.{site}/mcp","sales"],
].map(([tool,name,description,path,category="builtin"]) => ({
  mod:"mcp:"+tool,tool,name,description,category,url:"https://"+path,signIn:tool!=="context7",
}));

export const sites = {
  datadog: [["US1","datadoghq.com"],["US3","us3.datadoghq.com"],["US5","us5.datadoghq.com"],
    ["EU","datadoghq.eu"],["AP1 日本","ap1.datadoghq.com"],["AP2","ap2.datadoghq.com"],["UK1","uk1.datadoghq.com"]],
  intercom: [["US","intercom.com"],["EU","eu.intercom.com"]],
};

export function appAddress(app, input = "") {
  if (app.tool === "gitlab") {
    const authority = input.trim().replace(/^https?:\/\//i, "").split(/[/?#]/)[0] || (!input.trim() && "gitlab.com");
    if (!authority || /^\w+:(?![0-9]+$)/.test(authority)) return null;
    const [host,port,...rest] = authority.split(":");
    if (rest.length || host.length > 253 || !host.split(".").every((s)=>/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/i.test(s)) ||
        port !== undefined && (!/^\d{1,5}$/.test(port) || Number(port)<1 || Number(port)>65535)) return null;
    return app.url.replace("{host}",authority.toLowerCase());
  }
  const choices = sites[app.tool];
  if (!choices) return app.url;
  const choice = input ? choices.find(([,value]) => value===input) : choices[0];
  return choice ? app.url.replace("{site}",choice[1]) : null;
}

export function retryStep(own, name, url) {
  const existing = own.find((entry)=>entry.name===name);
  if (!existing) return "add";
  return existing.remote && existing.detail.replace(/\/$/,"")===url.replace(/\/$/,"") ? "existing" : "elsewhere";
}

export function groupedRepos(installations,accounts=[]) {
  const groups = new Map();
  for (const entry of installations || []) {
    const account=accounts.find(a=>a.installations.includes(entry.installationId));
    const key = entry.accountLogin.toLowerCase()+":"+(account?.userId || "");
    if (!groups.has(key)) groups.set(key, { name:entry.accountLogin, repos:[], ...(account?{account}:{}) });
    const group = groups.get(key);
    if (entry.repositories===null) group.repos=null;
    else if (group.repos) for (const repo of entry.repositories) {
      if (!group.repos.includes(repo.fullName)) group.repos.push(repo.fullName);
    }
  }
  return [...groups.values()];
}

export function installationKey(installations) {
  return JSON.stringify(installations.map((i)=>[i.installationId,i.repositories?.map(r=>r.fullName).sort() ?? null]));
}

export function organizationChanges(links,on) {
  const groups=new Map();
  for (const link of links) {
    if (link.mod!=="github" || !!link.enabled===on || !validRepository(link.label)) continue;
    const name=link.label.split("/")[0];
    const key=JSON.stringify([link.botId,link.userId,name.toLowerCase()]);
    if (!groups.has(key)) groups.set(key, {name,rows:[]});
    groups.get(key).rows.push(link);
  }
  return [...groups.values()].filter(g=>g.rows.length>1).map(({name,rows})=>{
    const {botId,userId,login}=rows[0];
    const expectedRoutes=rows.map(r=>({route:r.route,id:r.installationId}));
    const change={botId,userId,source:"github",organization:name,expectedRoutes,on};
    if (!on) change.expectedPartial=links.some(r=>r.botId===botId && r.mod==="github" && r.enabled && !rows.includes(r));
    return {mod:"github",label:name+"　@"+login+"　"+rows.length+" 件",names:rows.map(r=>r.label),change};
  });
}

export function routeChange(links,link,on) {
  const active=links.filter((r)=>r.mod==="github" && r.botId===link.botId && r.enabled && r.route!==link.route);
  return { botId:link.botId, source:"github", id:link.installationId, userId:link.userId,
    expectedRoute:link.route, ...(on ? {} : { expectedPartial:active.length>0 }), on };
}


export function validRepository(value) {
  return typeof value==="string" && /^[a-z0-9][a-z0-9_-]{0,38}\/[a-z0-9._-]{1,100}$/i.test(value) &&
    ![".",".."].includes(value.split("/")[1]);
}

export function inWorkspace(repo,workspace) {
  return validRepository(repo) && (!workspace || typeof workspace==="string" && repo.split("/")[0].toLowerCase()===workspace.toLowerCase());
}

export function linkedAccounts(state) {
  const validId=s=>typeof s==="string" && /^[1-9][0-9]{0,19}$/.test(s);
  const valid=a=>a && validId(a.userId) && typeof a.login==="string" && /^[a-z0-9][a-z0-9_-]{0,38}$/i.test(a.login);
  const rows=(Array.isArray(state.accounts)?state.accounts:[]).filter(a=>valid(a) &&
    Array.isArray(a.installations) && a.installations.every(validId) &&
    (a.defaultBotId===null || typeof a.defaultBotId==="string" && a.defaultBotId));
  if (rows.length || !valid(state.account)) return rows;
  return [{...state.account,installations:(state.installations || []).map(i=>i.installationId).filter(validId),
    defaultBotId:state.defaultBotId || null}];
}

export function setupRecord(value,origin,bots) {
  if (!value || !origin || value.waiting!==true || typeof value.ticket!=="string" || !value.ticket ||
      typeof value.bot!=="string" || !value.bot || value.environment!==origin.expectedEnvironment ||
      value.root!==origin.expectedRoot || !Number.isSafeInteger(value.started) || value.started<0 ||
      !bots.some((b)=>b.id===value.bot && !b.archived && !b.shareViewer) ||
      value.repo!==undefined && (!value.previous || !inWorkspace(value.repo,value.workspace)) ||
      value.previous!==null && (typeof value.previous!=="string" || !/^[1-9][0-9]{0,19}$/.test(value.previous)) ||
      value.workspace && (typeof value.workspace!=="string" || !/^[A-Za-z0-9][A-Za-z0-9_-]{0,38}$/.test(value.workspace))) return null;
  const validId=id=>typeof id==="string" && /^[1-9][0-9]{0,19}$/.test(id);
  const extra={};
  if (value.route!==undefined) {
    if (!Number.isSafeInteger(value.route) || value.route<1 || !validId(value.owner) ||
        !validId(value.savedRepoId) || value.repo || value.afterUnlink) return null;
    Object.assign(extra,{route:value.route,owner:value.owner,savedRepoId:value.savedRepoId,
      requesterOnly:value.requesterOnly===true});
  }
  if (value.afterUnlink===true) extra.afterUnlink=true;
  if (value.repo && value.before!==undefined) {
    if (!Array.isArray(value.before) || value.before.some(i=>!validId(i?.installationId) ||
        !Array.isArray(i.repositories) || i.repositories.length!==1 ||
        !validRepository(i.repositories[0]?.fullName) || i.repositories[0].fullName.toLowerCase()!==value.repo.toLowerCase())) return null;
    extra.before=value.before.map(i=>({installationId:i.installationId,repositories:[{fullName:i.repositories[0].fullName}]}));
  }
  return {...extra,waiting:true,bot:value.bot,ticket:value.ticket,environment:value.environment,root:value.root,
    started:value.started,previous:value.previous,workspace:value.workspace || "",...(value.repo?{repo:value.repo}:{})};
}

// The return can resume a status check only. The account still requires the
// owner's explicit review. A stale tab must not remove a replacement ticket.
export function readSetupReturn(storage,key,origin,bots,now=Date.now()) {
  let raw;
  try {raw=storage.getItem(key);} catch {return {status:"unavailable"};}
  if (raw==null) return {status:"unknown"};
  let value;
  try {value=JSON.parse(raw);} catch {}
  const item=setupRecord(value,origin,bots);
  if (item && !value.done && !value.ended && item.started<=now && (item.repo || now-item.started<600000))
    return {status:"waiting",item};
  try {if (storage.getItem(key)===raw) storage.removeItem(key);} catch {}
  return {status:"ended",...(item && !item.repo && !value.done && !value.ended &&
    now-item.started>=600000 ? {expired:true} : {})};
}

export function loginMessage(host,state) {
  if (state.gh==="signed-out") return host+" で gh auth login を実行してください。";
  if (state.gh==="missing") return host+" に GitHub CLI（gh）がありません。";
  return host+" の GitHub 接続を確認できません。実行先と通信状態を確認して再試行してください。";
}
