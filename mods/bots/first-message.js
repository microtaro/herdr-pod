// The setup prompt and any retry are instructions, never assistant replies.
// Keep the source transcript intact. The desktop only needs status and tool
// categories, not the prompt, the import payload, or command arguments.
export function firstMessage(messages) {
  const requests = messages.filter(
    (m) => m.role === "setup" && ["greeting", "greeting-retry"].includes(m.purpose),
  );
  if (!requests.length) return { messages };
  const ids = new Set(requests.map((m) => m.id));
  const events = messages.filter((m) => m.role === "tool" && ids.has(m.reply_to));
  const rest = messages.filter((m) => !ids.has(m.id) && !(["tool", "progress"].includes(m.role) && ids.has(m.reply_to)));
  const current = requests.at(-1);
  if (rest.some((m) => m.chat === current.chat && (m.role === "agent" ||
      m.role === "owner" && !(m.delivery === "failed" && ["refused","transport"].includes(m.dispatchFailure)))))
    return { messages: rest };
  const activities = new Set();
  for (const event of events) {
    const text = event.body || "";
    if (/\bgh\s|github/i.test(text)) activities.add("GitHub");
    else if (/mcp|tools?.list/i.test(text)) activities.add("ツール");
    else if (/memory|soul\.md/i.test(text)) activities.add("役割とメモリー");
    else if (/workspace|project|space\.list/i.test(text)) activities.add("プロジェクト");
    else activities.add("実行環境");
  }
  return {
    messages: rest,
    setup: {
      pending: current.delivery === "queued",
      started: !!current.started || activities.size > 0,
      failed: ["failed", "sent"].includes(current.delivery),
      detail: current.error || "",
      retry: current.purpose === "greeting",
      activities: [...activities],
    },
  };
}
