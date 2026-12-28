// Only public display metadata crosses mod boundaries. The selected host and
// bot are fixed by the Pod view, never by a provider's reply.
export const registry = "herdr-pod.connectors.v1";
export const nativeGitHub = {
  mod: "github", name: "GitHub", description: "リポジトリの Issue・PR やコメントをボットに渡します。",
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

export function candidates(all, filter, text) {
  const q = text.trim().toLowerCase();
  return all.filter((p) => (filter === "all" || (p.mod === "github") === (filter === "builtin")) &&
    [p.name, p.mod, p.description].some((s) => s.toLowerCase().includes(q)));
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
