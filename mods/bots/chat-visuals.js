// The host lists only directives from saved assistant replies. Leave the stored
// text untouched for history, selection and search.
import { selection } from "./queue-model.js";

export function visualBody(m) {
  if (m.role !== "agent" || !m.visuals?.length) return m.body;
  const lines = new Set(m.visuals.map(item => item.line));
  return m.body.split("\n").filter((line, i) => !lines.has(i)).join("\n").trimEnd();
}

function target(v, m, index) {
  const origin = selection(v), item = m.visuals?.[index];
  if (!origin || !item || !v.reader || v.closed || m.chat !== origin.chat || m.role !== "agent" ||
      m.delivery !== "saved" || !v.data.messages.some(row => row.chat === m.chat && row.id === m.id &&
        row.role === "agent" && row.body === m.body && row.visuals?.[index]?.file === item.file)) return;
  const request = {...origin, id:m.id, index, file:item.file};
  return {request, key:JSON.stringify([v.host.key, request])};
}

export function activeVisual(v, m, index) {
  const state = v.reader?.visual;
  if (state && state.rpc === v.rpc && state.key === target(v,m,index)?.key) return state;
}

export function toggleVisual(v, cx, m, index) {
  const reader = v.reader, goal = target(v,m,index);
  if (!goal) return;
  const active = activeVisual(v,m,index);
  if (active && !active.failed) { reader.visual = null; return; }
  const state = reader.visual = {key:goal.key, rpc:v.rpc};
  const current = () => reader === v.reader && activeVisual(v,m,index) === state;
  cx.spawn(async c => {
    try {
      if (!current()) return;
      const result = await state.rpc.call("chat.visual", goal.request);
      if (!current()) return;
      // Recheck the remote renderer's input at the desktop boundary too.
      if (result?.chat !== m.chat || result.id !== m.id || result.file !== goal.request.file ||
          !/^[a-f0-9]{32}$/.test(result.revision) || typeof result.html !== "string" ||
          result.html.length > 525000 ||
          result.html.replace(/<\/?(?:h[1-6]|p|br|ul|ol|li|table|thead|tbody|tr|th|td|strong|em|pre|code)>/g, "").includes("<"))
        throw Error("成果物の形式を確認できません。");
      state.html = result.html;
      state.revision = result.revision;
    } catch {
      if (current()) state.failed = true;
    } finally {
      if (current()) c.notify();
      else if (reader.visual === state) reader.visual = null;
    }
  });
}
