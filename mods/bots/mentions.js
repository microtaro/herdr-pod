// Preview locally so an incomplete message is not sent to the execution
// host. The Rust router resolves the original text again at posting time.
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
  return text.replace(
    /@"[^"\n]*"|@(?:[\\/~]|[a-zA-Z]:[\\/])\S*|\x60{3}[\s\S]*?(?:\x60{3}|(?![\s\S]))|^[ \t]*(?:[-*+] )?~~~[\s\S]*?(?:~~~|(?![\s\S]))|\x60\x60[^\n]*?\x60\x60|\x60[^\x60\n]*\x60|^[ \t]*>[^\n]*|"[^"\n]*"|“[^”]*”/gm,
    (s) => " ".repeat(s.length),
  );
}
// Scan addresses once in text order. CJK punctuation ends a URL, so the
// next Japanese sentence can address a bot without an intervening space.
function mentionStarts(text) {
  const urls = /https?:\/\/[^\s\u3000-\u303f\uff00-\uff0f\uff1a-\uff20]*/giu;
  let url = urls.exec(text);
  return (i) => {
    if (!i) return true;
    const previous = text.slice(Math.max(0, i - 2), i);
    if (/[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}ー]$/u.test(previous)) {
      while (url && urls.lastIndex <= i - 1) url = urls.exec(text);
      return !url || url.index >= i;
    }
    return (
      !/[\p{L}\p{N}_.@]$/u.test(previous) && !/[/=?#&]\S*[/=#]$/.test(text.slice(Math.max(0, i - 256), i))
    );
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
  let leading = 0;
  let command = isCommand(0);
  if (!command) {
    const roster = [...bots, { id: null, name: "everyone" }];
    const beforeName = mentionStarts(text);
    for (let i = text.indexOf("@"); i >= 0; i = text.indexOf("@", i + 1)) {
      if (!beforeName(i)) continue;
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
