import { groupItems, section } from "./model.js";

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
  const waiting = open.filter((d) => d.state === "waiting").length - unknown;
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
