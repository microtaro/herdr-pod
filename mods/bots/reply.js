import { groupAudience } from "./mentions.js";

export function splitReply(text) {
  if (!text.startsWith("> Replying to ")) return { text };
  const header = /^> Replying to (my earlier message|the earlier message from [^\r\n]+):\r?\n/.exec(text);
  if (!header) return { text };
  const lines = [];
  let offset = header[0].length;
  while (text[offset] === ">") {
    const next = text.indexOf("\n", offset);
    const end = next < 0 ? text.length : next;
    lines.push(
      text
        .slice(offset + 1, end)
        .replace(/^\s?/, "")
        .replace(/\r$/, ""),
    );
    offset = next < 0 ? end : next + 1;
  }
  if (!lines.length) return { text };
  return {
    author: header[1] === "my earlier message" ? "自分" : header[1].slice("the earlier message from ".length),
    quote: lines
      .join("\n")
      .replace(/^(?:[^\S\n]*\n)+/, "")
      .trimEnd(),
    text: text.slice(offset).replace(/^\r?\n/, ""),
  };
}

export function excerpt(text) {
  const lines = [];
  let fence = "";
  for (const line of splitReply(text).text.split(/\r?\n/)) {
    const marker = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
    if (marker && !fence && !(marker[1][0] === "`" && marker[2].includes("`"))) {
      fence = marker[1];
      continue;
    }
    if (marker && fence && marker[1].startsWith(fence) && !marker[2].trim()) {
      fence = "";
      continue;
    }
    const words = fence ? line : line.replace(/^ {0,3}(?:#{1,6}\s+|>\s?|[-*+]\s+)/, "");
    if (lines.length || words.trim()) lines.push(lines.length || fence ? words : words.trimStart());
  }
  const chars = Array.from(lines.join("\n").trimEnd());
  return chars.length > 500 ? chars.slice(0, 499).join("").trimEnd() + "…" : chars.join("");
}

export function withReply(reply, text) {
  if (!reply) return text;
  const who = reply.name
    ? "the earlier message from " + reply.name.replace(/[\r\n]/g, " ")
    : "my earlier message";
  const quote = (reply.id ? reply.text : excerpt(reply.text))
    .split(/\r?\n/)
    .map((line) => (line.trim() ? "> " + line : ">"))
    .join("\n");
  return "> Replying to " + who + ":\n" + quote + (text.trim() ? "\n\n" + text : "");
}

export function audienceForDraft(raw, room, bots, state) {
  const audience = groupAudience(raw, room.mode, bots, state.members, !!state.files.length);
  const target = state.reply?.bot;
  if (!target || state.members.length || audience.explicit || audience.invalid) return audience;
  return groupAudience(raw, room.mode, bots, [target], !!state.files.length);
}
