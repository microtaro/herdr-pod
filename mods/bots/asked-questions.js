import { button, card, row, small } from "./ui.js";
import { div } from "gpui-kit";
import { profileOrigin } from "./profile.js";
import { ownerScope } from "./restart.js";

// Codex asked something and went on working. Any message of the owner answers
// it, so a choice only writes that message. It quotes the question, as the
// other clients of Codex do.
const quote = (q) => "> " + q.question.replaceAll(/[\r\n]+/g, " ") + "\n\n";
export function askedReply(questions, picks) {
  return questions.flatMap((q, i) => picks[i] ? [quote(q) + picks[i]] : []).join("\n\n");
}

// All of them share one card, as in Orca, because one message answers them all.
export function askedDock(v, body) {
  const scope = ownerScope(v), origin = profileOrigin(v);
  if (!scope || !origin || v.room || v.bot?.shareViewer) return;
  // An answer that still waits to be sent already speaks for its question.
  const waiting = v.data.messages.filter((m) => m.chat === v.cid && m.role === "owner" && ["queued", "held"].includes(m.delivery));
  const open = (v.data.askedQuestions || []).filter((a) => a.chat === v.cid &&
    !JSON.parse(a.questions).some((q) => waiting.some((m) => m.body.includes(quote(q)))));
  // When the turn ends, its questions move to one row. Choices stay with the
  // words of their question until they are sent.
  const seen = {};
  const all = open.flatMap((a) => JSON.parse(a.questions).map((q, i) => {
    seen[q.question] = (seen[q.question] || 0) + 1;
    return { id: a.id + "-" + i, key: q.question + "\n" + seen[q.question], q };
  }));
  v.askedPicks = Object.fromEntries(all.map((x) => [x.key, v.askedPicks?.[x.key]]));
  if (!open.length) return;
  const shown = v.askedPicks, last = open.at(-1);
  const current = () => scope.current() && !v.busy && v.askedPicks === shown &&
    v.data.askedQuestions?.some((q) => q.id === last.id);
  const reply = (cx) => {
    const text = askedReply(all.map((x) => x.q), all.map((x) => shown[x.key]));
    if (!current() || !text || !v.canUseComposer()) return;
    const draft = v.inputs.message.value();
    const whole = draft.trim() ? text + "\n\n" + draft : text;
    v.inputs.message.set_value(whole);
    v.drafts.edit(whole);
    // The owner was writing something else. Let them send it.
    if (!draft.trim()) v.send(cx);
    else cx.notify();
  };
  const form = card().child(small("返事を待たずに続けている質問です。下の入力欄からも答えられます。"));
  for (const { id, key, q } of all) {
    form.child(div().child(q.question));
    if (q.options?.length) form.child(row().flex_wrap().children(q.options.map((option, k) =>
      button("asked-" + id + "-" + k, option.label, (cx) => {
        if (!current()) return;
        shown[key] = shown[key] === option.label ? null : option.label;
        if (all.length === 1) reply(cx);
        else cx.notify();
      }, shown[key] === option.label ? "selected" : "raised"))));
  }
  const foot = row().child(button("asked-skip", "スキップ", (cx) => {
    // The newest one stands for all that came before it.
    if (current()) v.request(cx, "agentSession.skipAsyncQuestions",
      { ...origin, sessionId: last.chat, itemId: last.id, promptKey: last.id, message: last.message });
  }));
  if (all.length > 1) foot.child(button("asked-send", "回答を送る", reply, "primary"));
  body.child(form.child(foot));
}
