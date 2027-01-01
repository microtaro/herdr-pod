// Positions in Herdr text states are UTF-16 offsets, including for Japanese text.
export function composing(event) {
  return event?.isComposing || event?.composing || event?.keyCode === 229 || event?.nativeEvent?.isComposing;
}

export function enterAction(key, setting) {
  const parts = key.split("-");
  if (parts.pop() !== "enter") return null;
  const mod = parts.includes("cmd") || parts.includes("ctrl"), alt = parts.includes("alt");
  if (parts.includes("shift")) return mod ? "head" : setting === "shift-enter" && !alt ? "send" : "newline";
  if (alt && !mod) return "newline";
  if (setting === "enter") return mod ? "alternate" : "send";
  if (!mod) return "newline";
  return setting === "shift-enter" || alt ? "alternate" : "send";
}

export function recall(rows, position, text, selection, direction) {
  const { start, end } = selection;
  if (start !== end || (direction < 0 ? text.slice(0, start) : text.slice(end)).includes("\n")) return;
  const prompts = [];
  for (const row of rows) {
    if (row.role && (row.role !== "owner" || row.source || row.asker || row.item || row.automationRun ||
        row.purpose || row.manual_stop && row.delivery==="failed" || row.orcaNotice && !row.tookOver?.goal)) continue;
    const body = (row.text ?? row.body ?? "").trim();
    if (!body) continue;
    const last=prompts.at(-1);
    if (last?.text===body && JSON.stringify(last.skills)===JSON.stringify(row.skills)) prompts.pop();
    prompts.push({ id: row.id, text: body, ...(row.skills?.length?{skills:row.skills}:{}) });
  }
  if (!text && direction < 0) return prompts.at(-1);
  if (!position || position.text !== text) return;
  let index = prompts.findIndex((r) => r.id === position.id);
  if (index < 0) index = prompts.map((r) => r.text).lastIndexOf(text);
  if (index >= 0) return prompts[index + direction] || (direction > 0 ? { text: "" } : undefined);
}

const columns = (space) => [...space].reduce((n, c) => n + (c === "\t" ? 4 - n % 4 : 1), 0);
const indent = (line) => /^[ \t]*/.exec(line)[0];
function item(line) {
  const match = /^([ \t]*)([-*+]|(\d{1,9})([.)]))[ \t]+(\[[xX ]\](?:[ \t]+|$))?/.exec(line);
  if (!match || /^\s*(?:-\s*){3,}$|^\s*(?:\*\s*){3,}$/.test(line)) return;
  const [prefix, lead, marker, number, delimiter, task] = match;
  const markerEnd=columns(lead)+marker.length;
  const padding=columns(task ? prefix.slice(0,-task.length) : prefix)-markerEnd;
  const contentColumn=markerEnd+(padding<=4 ? padding : 1);
  return { prefix, lead, width: columns(lead), marker, number, delimiter, task, contentColumn };
}
function nextMarker(m) {
  const marker = m.number ? String(+m.number + 1).padStart(m.number.length, "0") + m.delimiter : m.marker;
  return m.lead + marker + " " + (m.task ? "[ ] " : "");
}
// Re-parse the marker: a tab after a number need not move the text by
// the same amount as the digit count changed.
function rewrite(lines, at, m, lead, number) {
  const replaced=m.lead+(m.number || ""), head=lead+number;
  lines[at]=head+lines[at].slice(replaced.length);
  return item(lines[at])?.contentColumn ?? m.contentColumn+columns(head)-columns(replaced);
}
function children(lines, at, width, delta, code) {
  let n=at+1;
  for (; n<lines.length; n++) {
    if (!lines[n] || !code.has(n) && !lines[n].trim()) continue;
    const space=indent(lines[n]), depth=columns(space);
    if (!code.has(n) && depth<=width) break;
    if (delta) lines[n]=" ".repeat(Math.max(0,depth+delta))+lines[n].slice(space.length);
  }
  return n;
}
function renumber(lines, startAt, list, start, code, shift=0) {
  if (!list?.number) return;
  for (let n=startAt; n<lines.length; n++) {
    if (code.has(n) || !lines[n].trim() || columns(indent(lines[n]))>list.width) continue;
    const m=item(lines[n]);
    if (!m || m.width!==list.width || m.delimiter!==list.delimiter) return;
    const number=String(start++).padStart(m.number.length,"0");
    const lead=shift ? " ".repeat(Math.max(0,m.width+shift)) : m.lead;
    const column=rewrite(lines,n,m,lead,number);
    n=children(lines,n,m.width,column-m.contentColumn,code)-1;
  }
}

export function markdownEdit(text, { start, end }, key, addsLine = false) {
  if (!["enter", "tab", "shift-tab", "down", "right"].includes(key)) return;
  const lines = text.split("\n"), at = text.slice(0, start).split("\n").length - 1;
  const offset = text.slice(0, start).lastIndexOf("\n") + 1;
  const result = (body, from, to = from) => ({ body, start: from, end: to });
  const insert = (value) => result(text.slice(0, start) + value + text.slice(end), start + value.length);
  let fence, closing, paragraph=false;
  const code = new Set(), stack=[];
  const closes=(line,block)=>{
    const end=/^([ \t]*)([\x60]{3,}|~{3,})[ \t]*$/.exec(line);
    return end && end[2][0]===block.marker[0] && end[2].length>=block.marker.length &&
      columns(end[1])<=Math.max(block.column,block.container+3);
  };
  let caretFence, caretClosing;
  const lastRow=item(lines[at]) && !["down","right"].includes(key) ? lines.length-1 : at;
  for (let n=0; n<=lastRow; n++) {
    const source=lines[n], space=columns(indent(source)), blank=!source.trim();
    if (fence && !blank && space<fence.container) fence=null;
    if (fence) {
      code.add(n);
      if (closes(source,fence)) { closing=n; fence=null; }
      if (n===at) { caretFence=fence; caretClosing=closing; }
      paragraph=false;
      continue;
    }
    let entry=item(source);
    if (entry && paragraph && !stack.some((parent)=>parent.width===entry.width) &&
        (entry.number && +entry.number!==1 || !source.slice(entry.prefix.length).trim())) entry=null;
    while (stack.length && !blank && stack.at(-1).contentColumn>space) stack.pop();
    if (entry) stack.push(entry);
    const container=stack.at(-1)?.contentColumn || 0;
    const open=/^([ \t]*(?:(?:[-+*]|\d{1,9}[.)])[ \t]+)?)([\x60]{3,}|~{3,})(.*)$/.exec(source);
    if (open && !(open[2][0]==="\x60" && open[3].includes("\x60")) &&
        !(space>=container+4 && /^[ \t]*~{3,}\^[~^]*[ \t]*$/.test(source))) {
      // The opening marker may itself be the parent list item.
      const column=columns(open[1]);
      fence={at:n,marker:open[2],column,container,indent:" ".repeat(column)};
    }
    if (n===at) caretFence=fence;
    paragraph=!blank && !entry && !fence && !/^ {0,3}#{1,6}(?:[ \t]|$)/.test(source);
  }
  fence=caretFence;
  closing=caretClosing;
  if (key === "down" || key === "right") {
    if (start === end && at === lines.length - 1 && closing === at && (key === "down" || start === text.length))
      return result(text + "\n", text.length + 1);
    return;
  }
  const out = key === "shift-tab";
  if (fence) {
    if (key === "enter") {
      if (start === end && at > fence.at + 1 && !lines[at - 1].trim() && !text.slice(offset).trim()) {
        const body = [...lines.slice(0, at - 1), fence.indent + fence.marker, ""].join("\n");
        return result(body, body.length);
      }
      return insert("\n" + (at === fence.at ? fence.indent : indent(text.slice(offset, start))));
    }
    if (at === fence.at) return;
    if (start === end && !out) return insert("  ");
    const stop = end > start && text[end - 1] === "\n" ? end - 1 : end;
    const last = text.slice(0, stop).split("\n").length - 1;
    let from = start, to = end, lineOffset=offset;
    for (let n = at; n <= last; n++) {
      if (closes(lines[n],fence) || lines[n].trim() && columns(indent(lines[n]))<fence.container) return;
      let kept=0;
      const lead=indent(lines[n]);
      while (out && kept<lead.length && columns(lead.slice(0,kept))<fence.container) kept++;
      const cut=out ? /^(?: {1,2}|\t)/.exec(lines[n].slice(kept))?.[0].length || 0 : 0;
      const added=out || !lines[n] ? "" : "  ";
      const map=pos=>pos<lineOffset+kept ? pos : Math.max(lineOffset+kept,pos-cut)+added.length;
      if (n===at) from=map(from);
      to=map(to);
      lines[n]=lines[n].slice(0,kept)+added+lines[n].slice(kept+cut);
      lineOffset+=lines[n].length+1;
    }
    const body=lines.join("\n");
    if (body!==text) return result(body,from,Math.max(from,to));
    return;
  }
  const m = item(lines[at]);
  if (!m || start !== end || key === "enter" && (!addsLine || start < offset + m.prefix.length)) return;
  let sibling, parent, child;
  for (let n = at - 1; n >= 0; n--) {
    if (code.has(n) || !lines[n].trim()) continue;
    const prev = item(lines[n]);
    if (!prev) {
      if (!indent(lines[n])) break;
    } else if (prev.width < m.width) { parent = prev; break; }
    else if (prev.width === m.width) sibling ||= prev;
    else if (!sibling && (!child || prev.width < child.width)) child = prev;
  }
  if (key === "enter") {
    if (!lines[at].slice(m.prefix.length).trim()) {
      lines[at] = parent ? nextMarker(parent) : "";
      if (parent) renumber(lines, at+1, parent, +parent.number + 2, code);
      return result(lines.join("\n"), offset + lines[at].length);
    }
    renumber(lines, at+1, m, +m.number + 2, code);
    const prefix = "\n" + nextMarker(m);
    lines[at] = lines[at].slice(0, start-offset) + prefix + lines[at].slice(start-offset);
    return result(lines.join("\n"), start + prefix.length);
  }
  if (out ? !m.width : !sibling) return;
  const lead = out ? parent?.lead ?? m.lead.replace(/^(?: {1,2}|\t)/, "") :
    child?.lead ?? sibling.lead+" ".repeat(sibling.contentColumn-sibling.width);
  const prev = out ? parent : child;
  const num = !m.number ? "" : prev?.delimiter === m.delimiter ? String(+prev.number + 1) : out ? m.number : "1";
  const old = m.lead.length + (m.number?.length || 0), delta = lead.length + num.length - old;
  const column=rewrite(lines,at,m,lead,num);
  const next=children(lines,at,m.width,column-m.contentColumn,code);
  if (out && parent?.number && m.delimiter===parent.delimiter)
    renumber(lines,next,parent,+parent.number+2,code);
  renumber(lines,next,m,out ? 1 : +m.number,code,out ? column-m.width : 0);
  const replacedDigits=out && parent?.delimiter!==m.delimiter ? 0 : num.length;
  return result(lines.join("\n"),Math.max(offset+lead.length+replacedDigits,start+delta));
}

// Edits from another control wait until native text composition has finished.
// The queue belongs to the current editor instance and cannot follow navigation.
export function afterComposition(v, edit) {
  const s=v.compose;
  if (s?.composing) (s.waiting ||= []).push(edit);
  else edit();
}
export function releaseEdits(v) {
  const s=v.compose;
  if (!s || s.composing || !s.waiting?.length) return;
  const queue=s.waiting;
  s.waiting=null;
  for (const edit of queue) {
    if (v.compose!==s || s.key!==v.drafts.key || v.closed) return;
    edit();
  }
}
