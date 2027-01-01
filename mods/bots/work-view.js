import { groupMessageId, groupItems, section } from "./model.js";

// Freeze the section and its order at open, including entries hidden under "more".
export function itemWalk(rows, item) {
  const list = groupItems(rows)[section(item)] || [];
  return list.includes(item) ? list.map((x) => x.id) : [item.id];
}

export function workerActivity(row) {
  if ((row.state === "waiting" || row.state === "running") && row.start_issue === "unconfirmed") return "受領不明";
  if (row.state === "running") {
    if (row.idle) return "待機中";
    if (row.deadline && !row.ready) return "起動中";
  }
  return "";
}

export function workerSummary(rows, pending = new Set()) {
  const open = rows.filter((d) => !d.ended && ["running", "waiting", "quota"].includes(d.state));
  const failed = open.length ? 0 : rows.filter((d) => d.state === "failed").length;
  const approval = open.filter((d) => pending.has(String(d.id))).length;
  const unknown = open.filter((d) => workerActivity(d) === "受領不明").length;
  const idle = open.filter((d) => workerActivity(d) === "待機中").length;
  const waiting = open.filter((d) => d.state === "waiting" && d.start_issue !== "unconfirmed").length;
  const active = open.length;
  const done = rows.filter((d) => d.state === "reported").length;
  return (
    [
      ...(approval ? ["承認待ち " + approval] : []),
      ...(unknown ? ["受領不明 " + unknown] : []),
      ...(idle ? ["待機中 " + idle] : []),
      ...(waiting ? ["回答待ち " + waiting] : []),
      ...(active ? (active === waiting + unknown + idle ? [] : ["Worker " + active]) : done ? ["完了 " + done] : []),
      ...(failed ? ["失敗 " + failed] : []),
    ].join(" · ") || "終了 " + rows.length
  );
}

export function workerQuestion(row, origin) {
  if (!row || row.finished || row.stopped || !row.member?.environmentId) return null;
  const status=row.observation;
  const question=status?.question || status?.answeredQuestion;
  if (!Number.isSafeInteger(question?.message)) return null;
  const { message, body, generation, afterAnswer }=question;
  const later=!status.question;
  if (later && (!Number.isSafeInteger(generation) || !Number.isSafeInteger(afterAnswer))) return null;
  const params={...origin,workerEnvironment:row.member.environmentId,requestId:row.requestId,message};
  if (later) Object.assign(params,{generation,afterAnswer});
  return { key:JSON.stringify(params),params,body,later };
}

export function workerOrigin(v) {
  return { expectedEnvironment: v.data.environmentId, expectedRoot: v.data.root };
}

function canStop(v, args) {
  return v.active && !v.closed && !v.offline && !!v.rpc?.session &&
    !!args.expectedEnvironment && !!args.expectedRoot &&
    args.expectedEnvironment === v.data.environmentId && args.expectedRoot === v.data.root &&
    args.expectedParent === (v.chat?.parent || v.cid);
}

function submitStop(v, context, attempt, current) {
  v.workerStopAttempt = attempt;
  v.request(context, "orchestration.workerDockStop", attempt.args, (r) => {
    if (!current() || v.workerStopAttempt !== attempt) return;
    const children = r.children || [];
    const kept = children.filter((child) => child.state === "terminal_kept_open").length;
    const unknown = children.filter((child) => !child.stopped && child.state !== "terminal_kept_open");
    const errors = [];
    if (!r.stopped && !r.alreadySettled)
      errors.push("Worker #" + attempt.args.dispatch + " の停止を確認できません。" + (r.lastError || r.errors?.[0] || ""));
    for (const child of unknown)
      errors.push("補助 Worker #" + child.dispatchId + " の停止を確認できません。" + (child.lastError || ""));
    if (errors.length) {
      if (kept) errors.push("本人が保持している補助 Worker " + kept + "件は停止しませんでした。");
      v.error = errors.join("\n");
    } else {
      v.workerStopAttempt = null;
      if (r.alreadySettled) v.hint = "この委任は終了しています";
      else v.hint = kept ? "補助 Worker " + kept + "件を開いたままにしました" : "停止しました";
    }
  });
}

// A child can still be pending after its parent's row has moved to history.
// A retry preserves the whole original operation, including its request ID.
export function retryWorkerStop(v, parent, cx) {
  const attempt = v.workerStopAttempt;
  if (!attempt?.args || attempt.args.party !== parent || !canStop(v, attempt.args) || v.busy) return false;
  if (!cx) return true;
  const rpc = v.rpc, session = rpc.session;
  const current = () => canStop(v, attempt.args) && v.rpc === rpc && rpc.session === session;
  v.confirm = { message: "同じ依頼で Worker の停止を再試行しますか？", yes: "再試行", save(context) {
    if (current() && !v.busy && v.workerStopAttempt === attempt) submitStop(v, context, attempt, current);
  } };
  return true;
}

export function confirmWorkerStop(v, d, title, key, valid, rows) {
  const rpc = v.rpc, session = rpc?.session;
  const current = () => valid() && canStop(v, key) && v.rpc === rpc && rpc.session === session;
  if (!current() || v.busy) return;
  const token = JSON.stringify([key.expectedEnvironment, key.expectedRoot, d.parent, d.worker, d.id, d.settled]);
  const requestId = v.workerStopAttempt?.token === token ? v.workerStopAttempt.args.requestId : groupMessageId();
  const args = { ...key, party: d.parent, dispatch: d.id, requestId };
  v.confirm = { message: title + " と補助 Worker を停止しますか？ 開いたままにした担当は停止しません。",
    yes: "停止", save(context) {
      if (!current() || v.busy) return;
      const latest = rows().find((r) => r.id === d.id);
      if (!latest || latest.ended) {
        v.hint = "この委任は終了しています";
        return;
      }
      if (latest.worker !== d.worker || latest.parent !== d.parent || latest.settled !== d.settled ||
          latest.kept !== d.kept || latest.ownerActionsAvailable === false) {
        v.error = "担当の状態が変わりました。一覧を確認してください。";
        return;
      }
      submitStop(v, context, { token, args }, current);
    } };
}

// A retained chat can be answering a new message after the assignment
// ended. Cancel just that turn, leaving the receipt and terminal alone.
export function confirmChatWorkerStop(v, cx, runningMessage) {
  const rows = () => v.data.dispatches || [];
  const d = rows().find((entry) => entry.worker === v.cid);
  if (!d || v.chat?.kind !== "worker" || v.chat.parent !== d.parent) {
    v.error = "担当が変わりました。会話を開き直してください。";
    return;
  }
  const key = { ...workerOrigin(v), expectedParent: d.parent, id: d.id, worker: d.worker,
    settled: d.settled, ...(runningMessage ? { runningMessage } : {}) };
  const rpc = v.rpc, session = rpc?.session;
  const valid = () => canStop(v, key) && v.rpc === rpc && rpc.session === session &&
    v.cid === d.worker && v.chat?.kind === "worker" &&
    (!runningMessage || v.data.messages?.some((m) => m.chat === d.worker && m.id === runningMessage && m.delivery === "running"));
  if (d.ended && (runningMessage || v.chat.running || v.data.workerTurn?.chat === d.worker)) {
    const turn = { ...v.data.workerTurn }, botId = v.chat.bot;
    const current = () => {
      const latest = rows().find((entry) => entry.worker === d.worker);
      const visible = v.data.messages?.find((m) => m.chat === key.worker && m.id === turn.message);
      return valid() && !v.busy && !v.room && !v.bot?.shareViewer && !v.bot?.archived &&
        v.chat.id === d.worker && v.chat.bot === botId && v.bot?.id === botId && !!v.chat.running &&
        (!v.host?.environmentId || v.host.environmentId === key.expectedEnvironment) &&
        latest?.id === key.id && latest.parent === key.expectedParent && latest.settled === key.settled &&
        latest.ended === d.ended && latest.ownerActionsAvailable !== false &&
        turn.chat === d.worker && !!turn.generation && !!turn.message &&
        (!visible || visible.delivery === "running") &&
        !v.data.messages?.some((m) => m.chat === key.worker && m.delivery === "running" && m.id !== turn.message) &&
        (!runningMessage || runningMessage === turn.message) &&
        v.data.workerTurn?.chat === d.worker && v.data.workerTurn.message === turn.message &&
        v.data.workerTurn.generation === turn.generation;
    };
    if (!current()) {
      v.error = "実行中の応答が変わりました。会話を確認してください。";
      return;
    }
    v.confirm = { message: "この応答だけを停止しますか？ 報告と端末の保持設定は変わりません。",
      yes: "停止", save(context) {
        if (!current()) return;
        v.request(context, "stop", { ...key, chat: key.worker, botId, dispatch: key.id,
          runningMessage: turn.message, workerTurn: turn });
      } };
  } else if (d.ended) {
    v.confirm = { message: "終了した Worker の端末を解放しますか？", yes: "解放", save(context) {
      const latest = rows().find((entry) => entry.worker === d.worker);
      if (valid() && !v.busy && latest?.id === d.id && latest.settled === d.settled &&
          latest.parent === d.parent && latest.ended && latest.kept === d.kept)
        v.request(context, "orchestration.workerRelease", { ...key, dispatch: d.id });
    } };
  } else {
    confirmWorkerStop(v, d, v.chat.title, key, valid, rows);
  }
  cx.notify();
}

export function workerChip(rows, approvals, elsewhere) {
  const count = elsewhere.reduce((n, row) => n + row.running, 0);
  if (!rows.length) return count ? "他の会話で実行中 " + count : "過去の Worker";
  const failures = rows.filter((d) => ["failed", "abandoned"].includes(d.state) || (d.state === "quota" && d.ended));
  const others = rows.filter((d) => !failures.includes(d));
  const labels = [];
  if (others.length) labels.push(workerSummary(others, approvals));
  if (failures.length) labels.push("失敗 " + failures.length, "全 " + rows.length);
  if (count) labels.push("+" + count);
  return labels.join(" · ");
}

// The first desktop snapshot can precede the live host subscription.
export function workerCurrent(rows, chats, now) {
  const seen = new Set();
  let failures = 0;
  return rows.filter((row) => {
    const superseded = seen.has(row.item) || seen.has(row.worker);
    seen.add(row.item);
    seen.add(row.worker);
    if (row.acknowledged || row.exit_reason === "operator_close") return false;
    const age = now - (row.changedAt || row.ended || row.created);
    if (row.ended && row.state === "reported") return age < 120000 &&
      chats.some((c) => c.id === row.worker && c.address && !c.closed);
    if (row.ended) return ["failed", "abandoned", "quota"].includes(row.state) &&
      !superseded && age < 14400000 && ++failures <= 4;
    if (row.start_issue === "unconfirmed" || row.state === "stop_unknown") return age < 3600000;
    if (row.state === "running" && row.deadline && !row.ready) return true;
    const chat = chats.find((c) => c.id === row.worker);
    return !!(chat?.address && !chat.closed) || age < 86400000;
  });
}

export function holdWorkers(rows, held) {
  if (!held) return rows;
  const byId = new Map(rows.map((row) => [row.id, row]));
  const sorted = [];
  for (const id of held) {
    if (byId.has(id)) sorted.push(byId.get(id));
    byId.delete(id);
  }
  return [...sorted, ...byId.values()];
}

export function workerCanClear(row) {
  return !!row.ended && !row.acknowledged && !row.retired && row.ownerActionsAvailable !== false &&
    !row.remote && !!row.worker && !!row.settlement && ["failed", "abandoned", "quota"].includes(row.state);
}

export async function acknowledgeWorkers(runtime, origin, parent, rows, valid, acknowledged = true) {
  let sent = 0;
  while (sent < rows.length && valid()) {
    const settlements = rows.slice(sent, sent + 1000).map((row) =>
      ({ dispatchId: String(row.id), settlement: row.settlement }));
    await runtime.call("orchestration.workerDockAcknowledge", { ...origin, party: parent, acknowledged, settlements });
    sent += settlements.length;
  }
  return sent;
}

export function workerRemaining(at, now) {
  const seconds = Math.max(0, Math.ceil((at - now) / 1000));
  return Math.floor(seconds / 60) + "分" + seconds % 60 + "秒";
}

// The agent may finish a turn silently while the parent is answering.
// Preserve the original report and comments in storage.
export function workerNote(text) {
  return text?.trim() === "NO_REPLY" ? "" : text;
}

// Presets are local wall clock times on the desktop. Send only the instant to the host.
export function snoozeOptions(now = new Date(), picker = false) {
  const at = (days, hours) => {
    const d = new Date(now);
    d.setDate(d.getDate() + days);
    return d.setHours(hours, 0, 0, 0);
  };
  const late = now.getHours() >= 17;
  const monday = (8 - now.getDay()) % 7 || 7;
  const next = late ? now.getHours() + 3 + Number(now.getMinutes() > 0) : 18;
  return [
    [late ? "3時間後" : "今日の夕方", at(0, next)],
    ["明日", at(1, 9)],
    ...(monday > 1 && !(picker && monday === 7) ? [["月曜日", at(monday, 9)]] : []),
    ...(picker ? [["1週間後", at(7, 9)]] : []),
  ];
}

const two = (n) => String(n).padStart(2, "0");
export function localTime(at) {
  const d = new Date(at);
  return (
    d.getFullYear() +
    "-" +
    two(d.getMonth() + 1) +
    "-" +
    two(d.getDate()) +
    " " +
    two(d.getHours()) +
    ":" +
    two(d.getMinutes())
  );
}

export function snoozeTime(input, now = Date.now()) {
  const value = input.trim();
  const parts = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})$/.exec(value);
  if (!parts) return null;
  const [, y, m, d, h, min] = parts.map(Number);
  const at = new Date(y, m - 1, d, h, min).getTime();
  return localTime(at) === value && at > now && at - now <= 366 * 86400000 ? at : null;
}

export function timeSlots(day, now = Date.now()) {
  const available = [];
  const [year, month, date] = day.split("-").map(Number);
  for (let minute = 0; minute < 1440; minute += 15) {
    const d = new Date(year, month - 1, date, 0, minute);
    if (d <= now || d > now + 366 * 86400000 || d.getHours() * 60 + d.getMinutes() !== minute) continue;
    if (d.getFullYear() === year && d.getMonth() === month - 1 && d.getDate() === date)
      available.push(two(d.getHours()) + ":" + two(d.getMinutes()));
  }
  return available;
}

export function nearestSlot(available, selected) {
  return available.find((time) => time >= selected) ?? available[available.length - 1] ?? null;
}

export function snoozeRange(now) {
  const today = localTime(now).slice(0, 10);
  const first = timeSlots(today, now).length
    ? today
    : localTime(snoozeOptions(new Date(now))[1][1]).slice(0, 10);
  return { first, last: localTime(now + 366 * 86400000).slice(0, 10) };
}

// Leave space for both menus to the left of the right-hand panel.
export function adjacentMenu({ width, right, height }) {
  return width - right >= 446 && height >= 430;
}
