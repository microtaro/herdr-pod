import { lookSettings } from "./look-actions.js";
// A settings draft belongs to one panel, execution host and bot. Preserve the
// input while a refresh or save is in flight, even if the owner changes pages.
import { sameEditor, profileOrigin } from "./profile.js";
import { changeControl, replaceNote } from "./setting-changes.js";

export const noteNames = { role: "SOUL.md", memory: "MEMORY.md" };
// Whitespace delimits ordinary words. In mixed text, count each Japanese
// or Chinese letter and each run of other letters/digits as one unit.
export function roleWordCount(text) {
  const single = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}ー]/u;
  let count = 0;
  for (const part of text.split(/\s+/)) {
    if (!part) continue;
    if (!single.test(part)) {
      count++;
      continue;
    }
    let inWord = false;
    for (const ch of part) {
      if (single.test(ch)) {
        count++;
        inWord = false;
      } else if (/[\p{L}\p{N}]/u.test(ch)) {
        if (!inWord) count++;
        inWord = true;
      } else if (!/\p{M}/u.test(ch)) inWord = false;
    }
  }
  return count;
}
export const hasWords = (s) => !!s.trim().replace(/^[\s*\-:：–—]+$/, "");
export const findFact = (rows, target) => {
  if (!target) return null;
  const same = (f) => f.text === target.text && f.date === target.date;
  return rows.find((f) => f.line === target.line && same(f)) || rows.find(same);
};

export function sourceLink(source) {
  const link = /^(.*?)\s*<(https:\/\/[^\s<>]+)>$/.exec(source || "");
  const target = link && /^https:\/\/([a-z0-9.-]+)(?::([0-9]{1,5}))?(?:[/?#]|$)/i.exec(link[2]);
  if (!target || target[1].split(".").some((part) => !part || /^-|-$/.test(part)) ||
      Number(target[2]) > 65535 || /[\\\u0000-\u001f]/.test(link[2])) return { text: source };
  return { text: link[1] || link[2], url: link[2] };
}

export function dayName(ms, now = Date.now()) {
  const day = new Date(ms), today = new Date(now);
  if (day.toDateString() === today.toDateString()) return "今日";
  today.setDate(today.getDate() - 1);
  if (day.toDateString() === today.toDateString()) return "昨日";
  return day.getFullYear() + "/" + (day.getMonth() + 1) + "/" + day.getDate();
}

// Capture the target before the UI can display a confirmation.
export function noteAction(v, bot, selected = true) {
  const origin = profileOrigin(v), rpc = v.rpc, host = v.host.key;
  const valid = () => origin && bot && !v.closed && !v.offline && v.rpc === rpc && v.host.key === host &&
    JSON.stringify(origin) === JSON.stringify(profileOrigin(v)) &&
    (selected ? v.bot?.id === bot : v.data.bots.some((b) => b.id === bot));
  return (cx, op, params, done) => {
    if (!valid() || (params.botId && params.botId !== bot) || (params.bot && params.bot !== bot)) {
      v.error = "保存先が変わりました。画面を開き直してください。";
      cx.notify();
      return;
    }
    v.request(cx, op, { ...params, ...origin, bot }, (r, c) => {
      if (valid()) done?.(r, c);
    });
  };
}

function scope(v) {
  const profile = v.profile, rpc = v.rpc, origin = profileOrigin(v), editor = v.editorOrigin;
  const current = () => !!profile && !!origin && editor === v.editorOrigin && v.mode === "edit" &&
    profile === v.profile && rpc === v.rpc && sameEditor(v);
  return { profile, current, call: async (op, args = {}) => {
    if (!current()) throw Error("保存先を確認できません。設定を開き直してください。");
    const result = await rpc.call(op, { ...args, ...origin, bot: profile.id });
    if (!current()) throw Error("保存先が変わりました。");
    return result;
  }};
}

export async function refreshNotes(v, key, history = false) {
  const { profile, call, current } = scope(v);
  if (!current()) return;
  const token = v.readingNote[key] = {};
  const valid = () => current() && v.readingNote[key] === token;
  try {
    const r = await call("note.read", { file: noteNames[key], topics: key === "memory" });
    if (!valid()) return;
    if (r.id !== profile.id || typeof r.body !== "string" || !r.hash) throw Error("文書を確認できません。");
    const dirty = v.inputs[key].value() !== v.savedNotes[key];
    if (key === "role") {
      profile.history = [...(r.history || []), ...profile.history.filter((h) => h.file !== "SOUL.md")];
      if (dirty && r.hash !== profile.roleHash && r.body !== v.inputs.role.value()) {
        v.soulConflict = r;
        v.soulEdit = true;
      } else if (r.hash === profile.roleHash) v.soulConflict = null;
    } else {
      profile.topicFiles = r.topicFiles;
      profile.topicCounts = r.topicCounts;
    }
    if ((!dirty || r.body === v.inputs[key].value()) && r.hash !== profile[key + "Hash"]) {
      replaceNote(v, key, r.body, r.hash, r.facts);
      if (key === "role") v.soulConflict = null;
    }
    v.noteErrors[key] = "";
    if (history && valid()) {
      const result = await call("bots.memory.history");
      if (valid()) v.factChanges = result.rows;
    }
  } catch (e) {
    if (valid()) v.noteErrors[key] = String(e);
  } finally {
    if (valid()) v.readingNote[key] = null;
  }
}

export function useTheirSoul(v) {
  const disk = v.soulConflict;
  if (!disk || v.savingNote) return;
  replaceNote(v, "role", disk.body, disk.hash);
  v.soulConflict = null;
  v.noteErrors.role = v.error = "";
}

export function draftFact(v, editing) {
  const original = editing ? v.editLine : null;
  const input = editing ? v.inputs.editMemory : v.inputs.newFact;
  const value = input.value();
  if (!hasWords(value) || (editing && (!original || value === original.text))) return null;
  const found = findFact(v.factRows, original);
  return { op: "bots.memory.edit", params: { ...(found ? { fact: found.text } : {}), text: value.trim() },
    input, value, editing };
}

async function write(v, request, changed, closing = false) {
  const { profile, current, call } = scope(v);
  if (!current()) return false;
  const { op, params, input, value, editing } = request;
  const key = op === "note.save" ? "role" : "memory";
  v.readingNote[key] = null;
  v.error = v.noteMessage = "";
  try {
    const result = await call(op, params);
    if (key === "role") {
      if (result.body !== params.body || !result.hash) throw Error("保存した本文を確認できません。");
      profile.role = params.body;
      profile.roleHash = result.hash;
      v.savedNotes.role = params.body;
      v.soulConflict = null;
      changed?.(v, profile.id, key, result.hash);
    } else {
      if (result.alreadyInMemory) v.noteMessage = "すでに記憶されています。";
      if (op === "bots.memory.undo" && !result.undone) v.noteMessage = "元に戻せる変更はありません。";
      if (result.memoryHash) changed?.(v, profile.id, key, result.memoryHash);
    }
    if (!closing) await refreshNotes(v, key, key === "memory" && v.memoryHistory);
    if (!current()) return false;
    if (input && input.value() === value) {
      input.set_value("");
      if (editing) v.editLine = null;
    }
    return !v.soulConflict;
  } catch (e) {
    if (current()) {
      v.error = String(e);
      if (key === "role") v.soulEdit = true;
      if (!closing) await refreshNotes(v, key, key === "memory" && v.memoryHistory);
    }
    return false;
  }
}

export function soulRequest(v, keep = false) {
  if (v.soulConflict && !keep) return null;
  const body = v.inputs.role.value();
  if (body === v.savedNotes.role && !keep) return null;
  return { op: "note.save", params: { file: "SOUL.md", action: "replace", body,
    expected: keep ? v.soulConflict.hash : v.profile.roleHash } };
}

// Serialize requests. A second blur/Back must build on the completed write,
// not on a stale hash captured while the previous RPC was pending.
export function saveNotes(v, cx, changed, choose, done) {
  const { current } = scope(v);
  if (!current() || v.busy) {
    v.error = "保存先と処理中の操作を確認してください。";
    return;
  }
  const first = v.savingNote;
  const work = (async () => {
    if (first && !await first) return false;
    if (!current()) return false;
    const request = choose();
    if (request && !await write(v, request, changed)) return false;
    return current();
  })();
  v.savingNote = work;
  cx.spawn(async (c) => {
    try {
      const ok = await work;
      if (current() && v.savingNote === work) {
        v.savingNote = null;
        if (ok) done?.(c);
      }
    } finally {
      if (v.savingNote === work) v.savingNote = null;
      if (!v.closed) c.notify();
    }
  });
}

export function showHistory(v, cx, changed) {
  if (v.mode !== "edit" || v.editorPage !== "memory" || v.memoryHistory) return;
  const draft = () => draftFact(v, true) || draftFact(v, false);
  if (v.savingNote || draft()) {
    saveNotes(v, cx, changed, draft, (c) => showHistory(v, c, changed));
    return;
  }
  v.memoryHistory = true;
  cx.spawn(async (c) => {
    await refreshNotes(v, "memory", true);
    if (!v.closed) c.notify();
  });
}

export function nextDraft(v) {
  return soulRequest(v) || draftFact(v, true) || draftFact(v, false);
}

export async function saveOnClose(v, changed) {
  if (v.mode !== "edit" || !v.profile || !sameEditor(v) || v.busy) return;
  // Await outstanding RPCs only. A spawned UI task can be canceled on close.
  const queue = v.controlQueue, profile = v.profile, origin = scope(v);
  while (queue?.inflight) {
    const pending = queue.inflight;
    await pending;
    if (!origin.current() || v.profile !== profile || queue !== v.controlQueue || pending === queue.inflight) return;
  }
  if (v.savingNote) return;
  for (let i = 0; i < 3 && !v.soulConflict; i++) {
    const request = nextDraft(v);
    if (!request || !await write(v, request, changed, true)) break;
  }
  if (!sameEditor(v) || v.controlQueue?.saving) return;
  const focus = v.inputs.lookFocus.value().trim();
  if (focus !== (v.initialSchedule.lookAround.focus || "") && focus.length <= 500)
    await scope(v).call("bot.controls", { revision: v.profile.revision, updates: { lookAround: { focus } } });
}

export function saveFocus(v, cx, done) {
  if (v.mode !== "edit" || v.editorPage !== "look" || !sameEditor(v)) return false;
  const input = v.inputs.lookFocus, focus = input.value().trim();
  if (focus.length > 500) {
    v.error = "確認する内容は500文字までです。";
    cx.notify();
    return true;
  }
  if (input.value() !== focus) input.set_value(focus);
  if ((v.schedule.lookAround.focus || "") === focus) return false;
  v.schedule.lookAround.focus = focus;
  changeControl(v, cx, { lookAround: { focus } }, done);
  return true;
}

export function tidyTimes(at) {
  const times = Array.from({ length: 48 }, (_, i) =>
    String(Math.floor(i / 2)).padStart(2, "0") + (i % 2 ? ":30" : ":00"));
  if (/^(?:[01][0-9]|2[0-3]):[0-5][0-9]$/.test(at) && !times.includes(at)) times.push(at);
  return times.sort();
}

export function refreshUpkeep(v, cx) {
  const { current, profile, call } = scope(v);
  if (!current()) return;
  const generation = v.maintenanceRequest = {};
  const valid = () => current() && generation === v.maintenanceRequest;
  cx.spawn(async (c) => {
    for (const delay of [0, 2000, 4000, 8000]) {
      if (delay) await c.sleep(delay);
      if (!valid()) return;
      try {
        const r = await call("bots.tidyUp.get");
        if (!valid()) return;
        if (r.look?.policy && !v.controlQueue.saving) {
          const data = lookSettings(r.look);
          const previous = v.initialSchedule.lookAround.focus || "";
          if (v.inputs.lookFocus.value().trim() === previous) v.inputs.lookFocus.set_value(data.focus || "");
          v.initialSchedule.lookAround = { ...data };
          v.schedule.lookAround = data;
        }
        if (r.tidyUp?.setting && !v.controlQueue.saving) {
          const { on, every, at } = r.tidyUp.setting;
          v.initialSchedule.tidyUp = { on, every, at };
          v.schedule.tidyUp = { on, every, at };
          v.inputs.tidyAt.set_value(r.tidyUp.setting.at);
        }
        profile.maintenance = r;
        v.maintenanceError = "";
        c.notify();
        return;
      } catch (e) {
        if (!valid()) return;
        v.maintenanceError = String(e);
        c.notify();
      }
    }
  });
}

export function runUpkeep(v, cx, look, undoId = null) {
  const { current, call } = scope(v);
  if (!current() || v.runningUpkeep || v.controlQueue.saving || v.busy) return;
  const op = undoId ? "bots.tidyUp.undo" : look ? "bots.lookAround.lookNow" : "bots.tidyUp.now";
  v.runningUpkeep = true;
  v.upkeepMessage = "";
  cx.spawn(async (c) => {
    try {
      const r = await call(op, undoId ? { rowId: String(undoId) } : {});
      if (look && (!r.started || r.errors?.length)) throw Error(r.errors?.join(" / ") || "見回りを開始できませんでした。");
      v.upkeepMessage = undoId ? (r.undone ? "整理を元に戻しました。" : "元に戻せる変更はありません。")
        : look ? "見回りを開始しました。" : "整理を開始しました。";
      if (undoId) await refreshNotes(v, "memory");
    } catch (e) {
      const reason = String(e);
      if (current()) v.upkeepMessage = reason.includes("tidy_up_stale") ? "新しい整理があります。内容を確認してください。"
        : /停止|paused/.test(reason) ? "ボットは一時停止中です。"
        : /実行中|応答が終わる|busy/.test(reason) ? "処理中です。終了後にもう一度お試しください。" : reason;
    } finally {
      if (current()) {
        v.runningUpkeep = false;
        refreshUpkeep(v, c);
        c.notify();
      }
    }
  });
}
