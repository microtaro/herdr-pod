import { profileOrigin } from "./profile.js";

export const workChoices = [
  ["codeWork", "コード作業に Worker を使う", "workers", "self",
    "コード作業を別の Agent に任せて並行して進めます。オフにすると Bot 自身が作業します。"],
  ["questions", "仕事と質問をタスクに記録する", "needs-you", "chat",
    "確認が必要なことを一覧で追えます。オフにするとチャットで確認します。"],
];
const topics = workChoices.map(([key]) => key);
export function workTopic(url) {
  if (url === "bot-settings:code-work") return "codeWork";
  if (url === "bot-settings:questions") return "questions";
  return null;
}

export function workRow(topic, profile, defaults) {
  const [, label, on, off] = workChoices.find(([key]) => key === topic);
  const own = [on, off].includes(profile?.[topic]);
  const checked = (own ? profile[topic] : defaults?.[topic] ?? on) === on;
  return { label, own, checked, next: checked ? off : on };
}

function hostState(p) {
  if (!p.ready || !p.rpc || p.closed || p.offline || p.data?.features?.bots === false) return;
  const origin = profileOrigin(p);
  const state = p.data.workIntro;
  if (!origin || !(state === "card" || Array.isArray(state) && state.every(t => topics.includes(t)))) return;
  const id = JSON.stringify([p.host.key, origin]);
  return { p, rpc: p.rpc, origin, id, state };
}

// Keep the first source of the card while other computers take it over.
// A card is a request to wait. It never supersedes an actual acknowledgement.
export function introPlan(fleet) {
  const hosts = fleet.panels.map(hostState).filter(Boolean);
  const told = topics.filter(t => hosts.some(h => h.state !== "card" && h.state.includes(t)));
  const card = !told.length && hosts.some(h => h.state === "card");
  const source = hosts.find(h => h.id === fleet.workCardSource && h.p.data.bots?.some(b => !b.shareViewer)) ||
    hosts.find(h => h.state === "card" && h.p.data.bots?.some(b => !b.shareViewer));
  const target = card ? "card" : told;
  const owed = hosts.filter(({state}) => card ? state !== "card" :
    state === "card" || told.some(t => !state.includes(t)));
  return { hosts, source, card, target, owed };
}

// Run writes consecutively. If another host joins, or the person closes
// the card during a write, recalculate from the current host bindings.
export function syncWorkIntro(fleet, cx, close = false) {
  const state = fleet.introSync ??= { failed: new Map() };
  if (close) fleet.workCardClosed = true;
  if (state.active) return;
  const current = introPlan(fleet);
  if (current.source) fleet.workCardSource = current.source.id;
  if (!close && !current.owed.length) return;
  const tried = new Set();
  const next = () => {
    const { hosts, owed, target } = introPlan(fleet);
    const value = fleet.workCardClosed ? topics : target;
    const pending = fleet.workCardClosed ? hosts.filter(h =>
      h.state === "card" || topics.some(t => !h.state.includes(t))) : owed;
    const signature = JSON.stringify(value);
    const host = pending.find(h => state.failed.get(h.id) !== signature && !tried.has(h.id + signature));
    return host && { host, value, signature };
  };
  if (!next()) return;
  state.active = true;
  cx.spawn(async c => {
    try {
      for (let job; (job = next());) {
        const { host: { p, rpc, origin, id, state: before }, value, signature } = job;
        tried.add(id + signature);
        const valid = () => p.rpc === rpc && fleet.panels.includes(p) && hostState(p)?.id === id;
        try {
          const result = await rpc.call("mods.workIntro", { ...origin, workIntro: value });
          if (!valid()) continue;
          const saved = result?.workIntro;
          if (!(saved === "card" || Array.isArray(saved) && saved.every(t => topics.includes(t))) ||
              JSON.stringify(saved) === JSON.stringify(before)) {
            state.failed.set(id, signature);
            continue;
          }
          // An intervening snapshot may already include another topic.
          if (p.data.workIntro === before) p.data.workIntro = saved;
          state.failed.delete(id);
        } catch {
          state.failed.set(id, signature);
        }
      }
    } finally {
      state.active = false;
      c.notify();
    }
  });
}
