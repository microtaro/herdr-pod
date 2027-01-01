// Keep the snapshot intact. Each completed answer is placed once, at the
// last public post observed by the sender's store when it received the answer.
export function roomTimeline(messages) {
  const questions = new Map(),
    anchors = new Map(),
    after = new Map();
  for (const [index, m] of messages.entries()) {
    anchors.set(m.id, index);
    if (m.role === "owner" || m.roomLine) {
      questions.set(m.id, m);
      for (const copy of m.copies || []) questions.set(copy.id, m);
    }
  }
  const placed = new Set();
  function place(a, question) {
    if (!a.reply?.text || !a.answerAfter || placed.has(a.requestId)) return;
    placed.add(a.requestId);
    let index = anchors.get(a.answerAfter);
    // The answer belongs to a newer page, so this page shows the question only.
    if (index === undefined) return;
    while (
      index + 1 < messages.length &&
      messages[index + 1].role === "agent" &&
      (a.lastLocal!=null ? messages[index+1].id<=a.lastLocal : messages[index + 1].created <= (a.placedAt ?? a.answeredAt))
    )
      index++;
    if (!after.has(index)) after.set(index, []);
    after.get(index).push({
      id: "reply-" + a.requestId,
      role: "remote",
      peerAnswer: a,
      question,
      created: a.answeredAt,
    });
  }
  for (const m of messages) {
    for (const a of m.remoteAsks || []) place(a, { id: m.id, text: m.body });
    for (const prior of m.priorAnswers || []) place(prior.ask, { id: prior.id, text: prior.text });
  }
  const result = [];
  function add(m, question) {
    const last = result.at(-1);
    const quote = question && last?.id !== question.id && last?.answers !== question.id;
    result.push(question ? { ...m, answers: question.id, quote: quote ? question : null } : m);
  }
  for (const [i, m] of messages.entries()) {
    let quote;
    if (m.role === "agent") {
      const original = questions.get(m.reply_to) || questions.get(m.root);
      const botSource = m.serves?.from?.operationId && m.sourceQuote !== undefined;
      quote = !botSource && original
        ? { id: original.id, text: original.body, name: original.roomLine?.author?.name }
        : m.sourceQuote;
    }
    add(m, quote);
    const extra = after.get(i);
    if (extra) for (const r of extra.sort((a,b) => a.peerAnswer.mailOrder && b.peerAnswer.mailOrder ? a.peerAnswer.mailOrder-b.peerAnswer.mailOrder : a.created-b.created)) add(r, r.question);
  }
  return placePending(result);
}

// A late report belongs to an earlier request. The same seat's next
// answer will follow that report when it is saved. Leave other seats,
// posted replies and the pagination cursor at their original positions.
function placePending(rows) {
  const latest = new Map();
  for (const [i, row] of rows.entries()) {
    if (row.role === "agent" && row.roomReportFor != null && row.chat)
      latest.set(row.chat, i);
  }
  if (!latest.size) return rows;
  for (const [i, row] of rows.entries()) {
    if (row.role !== "owner" || !row.roomQuestion || !row.roomStatus) continue;
    const keep = [];
    for (const status of row.roomStatus) {
      const at = latest.get(status.sessionId);
      if (!status.pending || at === undefined || at <= i ||
          String(rows[at].roomReportFor) === String(row.roomQuestion.post)) {
        keep.push(status);
        continue;
      }
      const target = rows[at];
      const entry = { ...status, question: row.roomQuestion };
      rows[at] = { ...target, followingTurns: [...(target.followingTurns || []), entry] };
    }
    if (keep.length !== row.roomStatus.length) rows[i] = { ...row, roomStatus: keep };
  }
  return rows;
}

export function answerRevision(messages) {
  let revision = "";
  for (const m of messages || []) {
    for (const a of m.remoteAsks || []) if (a.reply) revision += a.requestId + ";";
    for (const p of m.priorAnswers || []) revision += p.ask.requestId + ";";
  }
  return revision;
}

// Only acknowledge replies rendered on this page. An older question may
// receive a new answer after the snapshot has already been read.
export function displayedAnswers(messages) {
  const receipts=new Map();
  const seen=(ask)=>{
    if (ask?.requestId && ask.answeredAt && (ask.reply?.kind==="notice" || ask.reply?.text))
      receipts.set(ask.requestId,{id:ask.requestId,at:ask.answeredAt});
  };
  for (const row of roomTimeline(messages || [])) {
    if (row.peerAnswer) seen(row.peerAnswer);
    for (const ask of row.remoteAsks || []) if (!ask.answerAfter) seen(ask);
  }
  return [...receipts.values()];
}
