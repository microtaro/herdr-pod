// Words an agent said on the way to its answer. While the turn runs they all
// show. Once it ends they fold, except the words that stand as an answer: the
// last ones when no answer followed, and those next to a follow-up message.
export function foldedProgress(messages, running = false) {
  const turns = new Map(), openers = new Map();
  for (const m of messages) {
    if (["progress", "agent", "tool"].includes(m.role) && m.reply_to != null) {
      const key = m.chat + "/" + m.reply_to;
      if (!turns.has(key)) turns.set(key, []);
      turns.get(key).push(m);
    } else openers.set(m.chat + "/" + m.id, m);
  }
  const folded = new Set(), last = [...turns.keys()].at(-1);
  for (const [key, rows] of turns) {
    const opener = openers.get(key);
    // A turn that Claude began by itself has no visible opener.
    if (opener ? opener.delivery === "running" : running && key === last && rows.at(-1).role !== "agent") continue;
    const shown = new Set(), words = rows.filter((m) => m.role !== "tool");
    if (words.length) shown.add(words.at(-1));
    for (const s of messages) {
      if (s.steer !== 1 || !s.finished || s.chat + "/" + s.reply_to !== key) continue;
      const after = words.findIndex((m) => m.created > s.finished);
      const before = after < 0 ? words.at(-1) : words[after - 1];
      if (before) shown.add(before);
      if (after >= 0) shown.add(words[after]);
    }
    // Pieces with no work between them show or fold together.
    for (let i = rows.length - 2; i >= 0; i--)
      if (rows[i].role !== "tool" && rows[i + 1].role !== "tool" && shown.has(rows[i + 1])) shown.add(rows[i]);
    // A plan, or a question asked without waiting, is never on the way.
    for (const m of words) if (m.role === "progress" && m.purpose !== "asked" && !shown.has(m)) folded.add(m.id);
  }
  return folded;
}
