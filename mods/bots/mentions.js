// Preview locally so an incomplete message is not sent to the execution
// host. The Rust router resolves the original text again at posting time.
// Match complete blocks first. A sample may contain shorter fences, or
// quote the closing marker in its own source. Incomplete examples also
// allow a closing marker directly after the last line of pasted code.
function blockEnds(text) {
  const spans = new Map();
  let open = null, offset = 0;
  for (const line of text.split("\n")) {
    const run = /^( {0,3})(\x60{3,}|~{3,})(.*)$/.exec(line.replace(/\r$/, ""));
    if (!open && !run && /\x60{3}/.test(line)) return new Map();
    if (run) {
      const start = offset + run[1].length;
      if (!open) {
        if (run[2][0] !== "\x60" || !run[3].includes("\x60")) open = { start, marker:run[2] };
      } else if (run[2].startsWith(open.marker) && !run[3].trim()) {
        spans.set(open.start, start + run[2].length);
        open = null;
      } else if (run[2][0] === "\x60" && /^\S/.test(run[3])) return new Map();
    }
    offset += line.length + 1;
  }
  return open ? new Map() : spans;
}

function codeExamples(text) {
  const complete = blockEnds(text);
  const marker = /\x60{3,}|~{3,}/g;
  const chunks = [];
  let copied = 0, lineStart = 0;
  for (let match; (match = marker.exec(text)); ) {
    const at = match.index, token = match[0];
    const ticks = token[0] === "\x60";
    const next = text.indexOf("\n", at);
    const stop = next < 0 ? text.length : next;
    lineStart = text.lastIndexOf("\n", at - 1) + 1;
    const lineHead = /^[ \t]*(?:(?:[-+*]|\d+[.)])[ \t]+)*$/.test(text.slice(lineStart, at));
    if (!ticks && !lineHead) continue;
    let end = complete.get(at);
    if (!end && !ticks) {
      const inline = text.indexOf("~~~", marker.lastIndex);
      if (inline >= 0 && inline < stop) end = inline + 3;
      else {
        const closer = /^[ \t]*(~{3,})/gm;
        closer.lastIndex = stop;
        let found;
        while ((found = closer.exec(text))) {
          if (found[1].length >= token.length) {
            end = closer.lastIndex;
            break;
          }
        }
      }
    } else if (!end) {
      const plain = token.slice(0, 3);
      const headed = lineHead && !text.slice(marker.lastIndex, stop).includes("\x60");
      const width = headed ? Math.min(token.length, 20) : 3;
      const equal = text.indexOf(token.slice(0, width), at + width);
      const found = equal >= 0 ? equal : text.indexOf(plain, at + 3);
      if (found >= 0) {
        end = found + (equal >= 0 ? width : 3);
        if (headed) while (text[end] === "\x60") end++;
      }
    }
    end ??= text.length;
    chunks.push(text.slice(copied, at), " ".repeat(end - at));
    copied = marker.lastIndex = end;
  }
  return chunks.join("") + text.slice(copied);
}

// Preserve the punctuation around examples so a real adjacent address
// retains its original boundary. An apostrophe in a word opens no quote.
function quotedExamples(text) {
  const pair = { "'":"'", "‘":"’", "「":"」", "『":"』", "«":"»", "„":"“" };
  const letter = /[\p{Script=Latin}\p{Script=Greek}\p{Script=Cyrillic}\p{Script=Hebrew}\p{Script=Armenian}]/u;
  const word = c => letter.test(c || "") || /[\p{N}_]/u.test(c || "");
  const chars = text.split("");
  for (let i = 0; i < chars.length; i++) {
    const open = chars[i], close = pair[open];
    if (!close) continue;
    const prior = chars[i-1];
    if (open === "'" && (word(prior) || (prior && !/[\s([{]/.test(prior) &&
      chars[i+1] === "s" && !letter.test(chars[i+2] || "")))) continue;
    if (open === "«" && prior && !/[\s([{]/.test(prior)) continue;
    for (let j = i+1; j < chars.length; j++) {
      const c = chars[j];
      if (c !== close && c === open) break;
      if ((c === "\n" || c === "\r") && open !== "「" && open !== "『") break;
      if (c !== close && !(open === "„" && c === "”")) continue;
      if ((open === "'" || open === "‘") && letter.test(chars[j-1]) && letter.test(chars[j+1] || "")) continue;
      if (open === "'" && (word(chars[j+1]) || /[\s([{]/.test(chars[j-1]))) break;
      for (let k = i+1; k < j; k++) if (chars[k] === "@") chars[k] = " ";
      i = j;
      break;
    }
  }
  return chars.join("");
}

function visibleText(raw) {
  let seen = false,
    gap = false,
    indented = false;
  const text = raw
    .split("\n")
    .map((line) => {
      if (!line.trim()) {
        gap = seen;
        return line;
      }
      seen = true;
      indented = /^(?:    | *\t)/.test(line) && (indented || gap);
      gap = false;
      return indented ? line.replace(/@/g, " ") : line;
    })
    .join("\n");
  const masked = codeExamples(text).replace(
    /@"[^"\n]*"|@(?:[\\/~]|[a-zA-Z]:[\\/])\S*|\x60\x60[^\n]*?\x60\x60|\x60[^\x60\n]*\x60|^[ \t]*>[^\n]*|"(?:[^"\\\n]|\\[^\n])*"|"[^"\n]*"|“[^”]*”/gm,
    (s) => {
      // A trailing backslash in a quoted Windows directory is not the
      // first half of a pair of escaped quotes in a JSON string.
      if (s[0] === '"' && (s.match(/\\"/g)?.length || 0) % 2 === 1) {
        const close = s.indexOf('"', 1) + 1;
        return " ".repeat(close) + s.slice(close);
      }
      return " ".repeat(s.length);
    },
  );
  return quotedExamples(masked);
}

// Each address is visited at most once as the draft is scanned.
function mentionStarts(text) {
  const urls = /https?:\/\/(?:[^\s<>()\u3000-\u303f\uff00-\uff0f\uff1a-\uff20]|\([^\s<>()\u3000-\u303f\uff00-\uff0f\uff1a-\uff20]*(?:\)|(?=[\u3000-\u303f\uff00-\uff0f\uff1a-\uff20])))*/giu;
  const links = /[/?#&]\S*/gu;
  let url = urls.exec(text), link = links.exec(text);
  return (i, prior = -1) => {
    if (!i) return true;
    const previous = text.slice(Math.max(0, i - 2), i);
    const cjk = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}ー]$/u.test(previous);
    if (!cjk && /[\p{L}\p{N}_.@]$/u.test(previous)) return false;
    if (i - 1 <= prior) return true;
    while (url && urls.lastIndex <= i - 1) url = urls.exec(text);
    while (link && links.lastIndex <= i - 1) link = links.exec(text);
    if (url && url.index < i && (cjk || /[?&+,]$/.test(previous))) return false;
    return !(link && link.index < i && /[/=#]$/.test(previous));
  };
}
const glued = (s) => /^[，、。：；！？）\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u.test(s);
function markupOpen(prefix) {
  const last = prefix.slice(-2);
  return /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]$/u.test(last) ||
    !/[\p{L}\p{N}/)\]]$/u.test(last);
}
function boundary(prefix, tail, first, all) {
  if (all) {
    const stop = (s) => /^[.…]*(?:$|[\s,:;!?)])/u.test(s);
    if (stop(tail)) return true;
    const stars = /\*+$/.exec(prefix)?.[0];
    if (!stars || !tail.startsWith(stars) || !markupOpen(prefix.slice(0, -stars.length))) return false;
    const end = tail.slice(stars.length);
    return stop(end) || glued(end);
  }
  if (prefix.endsWith("[") && /^\](?!:)/.test(tail) && markupOpen(prefix.slice(0, -1))) return true;
  const s = first ? tail.replace(/^['’][sS]/, "") : tail;
  if (/^[.…]*(?:$|[\s,:;!?)–—])/u.test(s)) return true;
  const format = /^[.…]*[*_]+[.…]*/u.exec(s);
  if (!format) return false;
  const end = s.slice(format[0].length);
  return !end || /^[\s,:;!?)–—]/u.test(end) || glued(end);
}
export const fold = (s) =>
  s
    .replace(/[İı]/g, "i")
    .replace(/([iI])\u0307/g, "$1")
    .replace(/[‘’‚‛′‵‹›＇]/g, "'")
    .replace(/[“”„‟″‶«»＂]/g, '"')
    .toLowerCase()
    .replace(/ς/g, "σ");
const words = (s) => fold(s).match(/[\p{L}\p{N}\p{M}]+/gu) || [];
export const mentionKey = (member) => member.id || "everyone";
export function recentPick(recent, key) {
  return [key, ...recent.filter((k) => k !== key)].slice(0, 5);
}

// A compact single word can span successive prefixes ("engn" -> Eng Neil).
function joinedStarts(name, word) {
  if (word.length > 64) return -1;
  for (let first = 0; first < name.length; first++) {
    let offsets = new Set([0]);
    for (let n = first; n < name.length && offsets.size; n++) {
      const next = new Set();
      for (const offset of offsets) {
        for (let i = 0; i < name[n].length && name[n][i] === word[offset + i]; i++) {
          if (offset + i + 1 === word.length) return first;
          next.add(offset + i + 1);
        }
      }
      offsets = next;
    }
  }
  return -1;
}

function matchMember(name, query, parts) {
  if (!query) return 0;
  if (fold(name) === query) return 1;
  const tokens = words(name);
  if (!parts.length) return -1;
  let first = -1,
    pos = 0;
  for (const part of parts) {
    while (pos < tokens.length && !tokens[pos].startsWith(part)) pos++;
    if (pos === tokens.length) {
      first = -1;
      break;
    }
    if (first < 0) first = pos;
    pos++;
  }
  if (first < 0 && parts.length === 1) first = joinedStarts(tokens, parts[0]);
  if (first >= 0 && tokens.join("") === parts.join("")) return 2;
  if (first < 0 && /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]/u.test(query))
    first = fold(name).indexOf(query);
  return first < 0 ? -1 : first === 0 ? 3 : 4;
}

export function mentionChoices(text, at, bots, recent = []) {
  const prefix = text.slice(0, at);
  const from = prefix.lastIndexOf("@");
  if (from < 0 || !mentionStarts(prefix)(from) || visibleText(text)[from] !== "@") return null;
  const word = prefix.slice(from + 1);
  if (word.length > 64 || /[\r\n\t]|\s\s$/.test(word)) return null;
  const raw = fold(word.trim()),
    parts = words(raw);
  const all = [...bots, { id: null, name: "everyone" }];
  if (/\s$/.test(word) && (!raw || all.some((b) => fold(b.name) === raw))) return null;
  const ranked = all
    .map((member) => {
      const rank = recent.indexOf(mentionKey(member));
      return {
        member,
        rank: rank < 0 ? Infinity : rank,
        tier: matchMember(member.name, raw, parts),
        sort: words(member.name).join(" "),
      };
    })
    .filter((x) => x.tier >= 0);
  if (!ranked.length) return null;
  const compare = (a, b) => a.sort.localeCompare(b.sort);
  ranked.sort((a, b) => a.tier - b.tier || a.rank - b.rank || compare(a, b));
  const recentCount = raw ? 0 : Math.min(3, ranked.filter((x) => Number.isFinite(x.rank)).length);
  const rows = raw ? ranked : ranked.slice(0, recentCount).concat(ranked.slice(recentCount).sort(compare));
  return { from, at, recentCount, options: rows.map((x) => x.member) };
}

// An ordinary space could extend "QA" to a different member named "QA bot".
export const mentionToken = (name) => "@" + name + "\t";

export function groupReplyDraft(botId, draft, members) {
  const name = members.find((member) => member.id === botId)?.name;
  if (!name) return draft;
  const words = draft.trimStart();
  const first = words.split(/[\r\n]/, 1)[0];
  const block = /^(?:>|#{1,6}(?:\s|$)|(?:-[ \t]*){3,}$|(?:_[ \t]*){3,}$|(?:\*[ \t]*){3,}$|~{3,}|`{3,}[^`]*$)/;
  if (block.test(first)) return "@" + name + "\n\n" + words;
  const names = members.map((member) => fold(member.name));
  if ([" ", ","].every((separator) => names.some((other) => other.startsWith(fold(name + separator)))))
    return "@" + name + "\n" + draft;
  return mentionToken(name) + draft;
}

export function groupAudience(raw, mode, bots, manual = [], hasFiles = false) {
  const text = visibleText(raw).replace(/\[Image #(\d+)\]/g,(token,index)=>
    Number(index)>0 && Number(index)<=Number(hasFiles) ? " ".repeat(token.length) : token);
  const members = bots.map((b) => b.id);
  const defaults = mode === "all" ? members : mode === "mention" ? [] : [mode];
  const explicit = new Set();
  const isCommand = (from) => {
    if (hasFiles) return false;
    const match = /^([\s,:!?，、：！？]*)\/compact(?:\s|$)/i.exec(raw.slice(from));
    return !!match && (from!==0 || !match[1].trim()) && !/\n(?: {4}| *\t)/.test(match[1]);
  };
  let leading = 0, prior = -1;
  let command = isCommand(0);
  if (!command) {
    const roster = [...bots, { id: null, name: "everyone" }];
    const beforeName = mentionStarts(text);
    for (let i = text.indexOf("@"); i >= 0; i = text.indexOf("@", i + 1)) {
      if (!beforeName(i, prior)) continue;
      const first = leading !== null && /^[\s,:!?，、：！？]*$/.test(text.slice(leading, i));
      const source = text.slice(i + 1, i + 180);
      const part = fold(source);
      const spelled = roster
        .map((b) => ({ ...b, normalized: fold(b.name) }))
        .filter((b) => b.name && part.startsWith(b.normalized))
        .sort((a, b) => b.normalized.length - a.normalized.length);
      const longest = spelled.find((b) => b.id !== null)?.normalized.length || 0;
      const found = spelled.filter((b) => {
        const tail = part.slice(b.normalized.length);
        return (b.normalized.length >= longest && glued(tail)) ||
          boundary(text.slice(0, i), tail, first, b.id === null);
      });
      const match = found[0];
      if (!match) {
        if (first && /\s/.test(part)) return { invalid: true, ids: [] };
        leading = null;
        continue;
      }
      if (found[1]?.normalized === match.normalized) return { invalid: true, ids: [] };
      if (match.id === null) members.forEach((id) => explicit.add(id));
      else explicit.add(match.id);
      let width = match.normalized.length;
      while (
        width < source.length &&
        (fold(source.slice(0, width)).length < match.normalized.length ||
          (source[width] === "\u0307" && /[iIİı]/.test(source[width - 1])))
      )
        width++;
      i += width;
      prior = i + 1;
      leading = first ? i + 1 : null;
      if (first && isCommand(i + 1)) {
        command = true;
        break;
      }
    }
  }
  const ids = manual.length ? manual : explicit.size ? [...explicit] : defaults;
  if (ids.some((id) => !members.includes(id))) return { invalid: true, ids: [] };
  return {
    ids,
    explicit: explicit.size !== 0,
    ...(command ? { command: true } : {}),
    bot: ids.length === 1 ? bots.find((b) => b.id === ids[0]) : null,
  };
}

// Herdr's native multi-line editor may consume Tab or Enter before the
// parent gets key_down. Only complete the exact edit under the open menu.
export function completionEdit(previous, next, selection) {
  if (!previous || selection.start !== selection.end) return null;
  const { text, at } = previous;
  const inserted = next.slice(at, selection.start);
  const key = inserted === "\n" ? "enter" : inserted === "\t" || inserted === "  " ? "tab" : null;
  if (!key || text.slice(0, at) + inserted + text.slice(at) !== next) return null;
  return { ...previous, key, next, end: selection.start };
}
