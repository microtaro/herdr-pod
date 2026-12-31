import { groupAudience, groupReplyDraft } from "./mentions.js";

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

export function firstQuoteLine(text) {
  return text.split(/\r?\n/).find((line) => line.trim()) || "";
}

function width(spaces, from = 0) {
  return Array.from(spaces).reduce((column, char) => column + (char === "\t" ? 4 - column % 4 : 1), from) - from;
}

export function excerpt(text) {
  const lines = [];
  let fence = null;
  const list = [];
  let paragraph = false;
  for (const line of splitReply(text).text.split(/\r?\n/)) {
    const whitespace = /^[ \t]*/.exec(line)[0];
    const indent = width(whitespace);
    const blank = !line.trim();
    if (fence && !blank && indent < fence.container) fence = null;
    if (fence) {
      paragraph = false;
      const closer = /^([ \t]*)(`{3,}|~{3,})[ \t]*$/.exec(line);
      if (closer?.[2].startsWith(fence.marker) && width(closer[1]) <= fence.maxClose) {
        fence = null;
        continue;
      }
    } else {
      const rule = /^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/.test(line);
      const marker = !rule && /^[ \t]*([-*+]|\d{1,9}[.)])([ \t]+)/.exec(line);
      const content = marker && line.slice(marker[0].length).replace(/^\[[ xX]\](?:[ \t]+|$)/, "");
      const continuedItem = !!marker && (!paragraph || list.some((item) => item.indent === indent) ||
        (content.trim() && (!/^\d/.test(marker[1]) || Number.parseInt(marker[1], 10) === 1)));
      while (!blank && list.length && list.at(-1).column > indent) list.pop();
      if (continuedItem) {
        const markerEnd = indent + marker[1].length;
        const padding = width(marker[2], markerEnd);
        list.push({ indent, column: markerEnd + (padding <= 4 ? padding : 1) });
      }
      const container = list.at(-1)?.column ?? 0;
      const opener = /^([ \t]*)((?:[-*+]|\d{1,9}[.)])[ \t]+)?(`{3,}|~{3,})(.*)$/.exec(line);
      const traceback = indent >= container + 4 && /^\s*~{3,}\^[~^]*[ \t]*$/.test(line);
      if (opener && !traceback && !(opener[3][0] === "`" && opener[4].includes("`"))) {
        const column = width(opener[1] + (opener[2] || ""));
        fence = { marker: opener[3], container, maxClose: Math.max(column, container + 3) };
        paragraph = false;
        continue;
      }
      paragraph = !blank && !continuedItem && !rule && !/^ {0,3}#{1,6}(?:[ \t]|$)/.test(line);
    }
    const words = fence ? line : line.replace(/^\s{0,3}(?:#{1,6}\s+|>\s?|[-*+]\s+)/, "");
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
  const audience = groupAudience(raw, room.mode, bots, state.members, state.files.length);
  const target = state.reply?.bot;
  if (!target || state.members.length || audience.explicit || audience.invalid) return audience;
  if (!bots.some(b=>b.id===target))
    return state.reply.revision != null && room.revision != null ? audience : {invalid:true,ids:[]};
  const addressed=groupReplyDraft(target,raw,bots);
  const resolved=groupAudience(addressed,room.mode,bots,[],state.files.length);
  return resolved.explicit && resolved.ids.length===1 && resolved.ids[0]===target
    ? (audience.command ? resolved : {...resolved,addressed}) : {invalid:true,ids:[]};
}

export function groupPostFields(body, state, audience) {
  const addressed = audience.addressed ?? body;
  return audience.command
    ? { body: addressed, members: audience.ids }
    : { body: withReply(state.reply, addressed), members: state.members };
}

export function replyActions(v, m, actor, name, text, waiting, canCompose, groupMembers, agentName) {
  const actions = [];
  const owner = m.role === "owner";
  const turnReply = v.room && m.role === "agent" && m.turnId && actor?.bot;
  if (canCompose() && turnReply && !m.temporary && !m.deliveryNotice && !v.chat.closed) {
    actions.push(["mention", name + " を指名", () => {
      if (!canCompose()) return;
      const input = v.inputs.message;
      const before = input.value();
      const addressed = groupReplyDraft(actor.bot, before, groupMembers(v));
      if (addressed !== before) {
        input.set_value(addressed);
        v.drafts.update({ body: addressed, members: [], revision: null });
      }
      input.focus();
    }]);
  }
  if (canCompose() && Number.isSafeInteger(m.id) && !waiting && m.delivery !== "failed" && !m.temporary &&
      !m.deliveryNotice && !v.chat.closed && text.trim()) {
    actions.push([
      "reply",
      turnReply ? "引用して返信" : "返信",
      () => {
        if (!canCompose()) return;
        v.drafts.update({
          reply: {
            name: owner ? "" : v.room ? name : agentName(m.at_turn?.agent || actor?.agent || v.chat.agent),
            text: excerpt(text),
            id: m.id,
            sourceBot: owner ? undefined : actor?.bot || v.chat.bot,
            bot: v.room && !owner ? actor?.bot : undefined,
            revision: v.room?.revision,
          },
        });
        v.inputs.message.focus();
      },
    ]);
  }
  return actions;
}

export function addressedQuestion(approval,room,bots,text) {
  const words=text.trim();
  if (!words) throw Error("回答を入力してください。");
  const body=groupReplyDraft(approval.bot,words,bots);
  const to=groupAudience(body,room.mode,bots);
  if (!to.explicit || to.command || to.ids.length!==1 || to.ids[0]!==approval.bot)
    throw Error("質問した担当だけを指名できません。宛先を確認してください。");
  return body;
}
