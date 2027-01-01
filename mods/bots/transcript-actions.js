import { afterComposition } from "./compose-edit.js";
import { individualSendOrigin, selection, pendingHomeSwitch } from "./queue-model.js";
import { selectedMode } from "./chat-mode.js";
import { agentName, stagedAgent } from "./launch-options.js";
import { changingForkAgent } from "./fork-choice.js";
export { individualSendOrigin } from "./queue-model.js";
const lineBreak = /\r\n|[\r\n\u2028\u2029]/g;
const sideToken = /^\/(?:side|btw)(?=\s|$)/i;

export function composerReceivesText(v, visible) {
  return !!(visible && v.chat && v.drafts?.key && !v.confirm && !v.chat.closed && (v.room ||
    (!v.bot?.paused && !v.data.approvals?.some((row) =>
      row.chat === v.cid && !row.questions && row.id !== v.foldedRequest))));
}

export function showMessageActions({ active, latest, owner, forking, copied }) {
  return !!(active || latest || copied || (!owner && forking));
}

export function submitChatDraft(v, cx, params, draft, state, raw, command, beforeSend) {
  const done=params.room ? undefined : v.drafts.submittingDraft(draft,state);
  v.request(cx, params.room ? "room.post" : params.goalScope ? "chat.sendGoal" : params.references?.length ? "chat.sendReferenced" : "chat.sendChecked", params, (_,c) => {
    try {
      if (!params.room) {
        const sending=v.drafts.submitting.get(draft);
        const apply=()=>{
          const input = !v.closed && draft===v.drafts.key ? v.inputs.message : null;
          if (input && input.value() !== v.drafts.state.body) v.drafts.edit(input.value());
          const caret = v.drafts.accepted(draft, state, command, sending);
          if (input && params.references?.some(ref=>ref.picked)) v.compose?.remoteMentions?.clear();
          if (input && caret !== null && input.value() !== v.drafts.state.body) {
            input.set_value(v.drafts.state.body);
            input.set_selected_range?.({start:caret,end:caret});
          }
        };
        if (draft===v.drafts.key && !v.closed) afterComposition(v,apply);
        else apply();
      } else if (v.drafts.sent(draft, state) && v.inputs.message.value() === raw) {
        for (const path of state.files || []) v.releaseClipboard?.(v,c,path);
        v.inputs.message.set_value("");
        if (command && state.reply) v.drafts.update({ reply:state.reply });
      }
    } catch {
      if (v.drafts.key===draft) v.error = "送信しましたが、この端末の下書きを削除できませんでした。";
    } finally { done?.(); }
    if (v.cid === params.chat && v.drafts.key === draft) {
      v.page = 0;
      v.toEnd = true;
    }
  },done,beforeSend);
}

export function importPlanAction(v, m) {
  const scope = v.sidebarScope, origin = individualSendOrigin(v.host, v.data);
  const mode=selectedMode(v), host=v.host.key;
  const key = JSON.stringify([scope, m.chat, m.id]);
  v.importOmissions ||= {};
  const skip = (v.importOmissions[key] ||= {});
  const current = () => !v.closed && v.sidebarScope === scope && v.cid === m.chat && !v.page &&
    v.host.key===host && origin?.expectedRoot===v.data.root && origin?.expectedEnvironment===v.data.environmentId;
  return { skip, send(cx) {
    if (!current() || !origin || !v.data.messages.some((row) => row.id === m.id && row.chat === m.chat &&
        row.card?.botImportPlan) || v.data.messages.some((row) => row.chat === m.chat && row.id > m.id && row.role === "owner")) {
      v.error = "取り込み計画と保存先を確認してから開き直してください。";
      return;
    }
    let target=origin;
    if (mode || v.data.composerMode) {
      const here=selection(v), now=selectedMode(v);
      if (!here || !mode || !now || now.version!==mode.version || now.agent!==mode.agent ||
          v.chat.pending_agent || v.chat.staged_target) {
        v.error="会話の設定を確認してから計画を開き直してください。";
        return;
      }
      if (now.mode==="plan") {
        v.error="項目を取り込む前に計画モードを解除してください。";
        return;
      }
      here.expectedChat.interactionVersion=now.version;
      target=here;
    }
    const plan = m.card.botImportPlan;
    const selected = [], dropped = [];
    plan.items.forEach((item, index) => {
      if (item.group && !["comes","changed"].includes(item.group)) return;
      if (skip[index]) dropped.push(item.what);
      else selected.push(index);
    });
    if (!selected.length || Array.isArray(plan.selected)) return;
    const body = dropped.length
      ? "選択した項目を取り込んでください。次の項目は除外してください。\n" + dropped.join("\n")
      : "計画どおりすべて取り込んでください。";
    v.request(cx, "chat.sendChecked", { ...target, chat: m.chat, body, importPlan: m.id, selected, nonce: "import-" + m.id }, () => {
      if (current()) v.toEnd = true;
      delete v.importOmissions[key];
    });
  } };
}

export function confirmForkRun(v, cx, fork, target, id) {
  const origin = individualSendOrigin(v.host, v.data);
  const current = () => !v.closed && !v.offline && v.active && v.cid === target && v.sidebarScope === fork.scope &&
    v.branchNotices?.get(target) === fork && fork.runs.includes(id);
  if (!origin || !current() || v.busy || v.confirm) return;
  v.confirm = {
    message: "Run #" + id + " をこの会話で引き継ぎますか？ Worker の質問と報告がこの会話に届き、現在の Run の選択が切り替わります。",
    yes: "引き継ぐ",
    save(c) {
      if (!current()) return;
      v.request(c, "chat.useForkRun", { ...origin, source: fork.source, chat: target, id }, () => {
        if (v.branchNotices.get(target) !== fork) return;
        fork.runs = fork.runs.filter((run) => run !== id);
        if (!fork.runs.length) v.branchNotices.delete(target);
      });
    },
  };
  v.editorFocus.focus();
  cx.notify();
}

export function composerSwitchError(v,raw) {
  const chat=v.chat, home=pendingHomeSwitch(chat), next=v.compose?.nextAgent;
  const changing=changingForkAgent(v);
  if (!home && !next && !chat?.staged_target && !changing) return "";
  if (home && next) return "ホームの切替待ちです。次の発言の Agent 指定を解除してください。";
  const question=!v.drafts.state.goal && ["home","chat"].includes(chat?.kind) ? sideQuestion(raw) : null;
  if (question!==null) {
    // An empty fork does not send a message. A quoted passage alone is a question.
    if (!question) return "";
    const pending=home && (chat.pending_agent || v.bot.agent);
    if (changing || [pending, next?.agent, stagedAgent(chat,v.bot)?.agent].some(target=>target && target!==chat.agent)) {
      const label=agentName(chat.agent)+(chat.model?"（"+chat.model+"）":"");
      return "分岐先は "+label+" を使います。Agent の指定を戻すか、通常の発言で切り替えてから質問してください。";
    }
    return "";
  }
  if (!home) return "";
  if (selectedMode(v)?.mode==="plan" && raw.trimStart().startsWith("/"))
    return "ホームの切替先にはコマンドを付けずに本文を送信してください。";
  return "";
}

export function sideQuestion(raw) {
  const trimmed = raw.trimStart();
  const direct = sideToken.exec(trimmed);
  if (direct) return trimmed.slice(direct[0].length).trim();
  const lines = raw.replace(lineBreak, "\n").split("\n");
  const first = lines.findIndex((line) => line.trim());
  if (first === -1 || !/^ {0,3}>/.test(lines[first])) return null;
  let last = first;
  for (const [index, line] of lines.slice(first + 1).entries()) {
    const position = index + first + 1;
    if (/^ {0,3}>/.test(line)) {
      last = position;
    } else if (line.trim()) {
      const command = last < position - 1 && /^ {0,3}\/(?:side|btw)(?=\s|$)/i.exec(line);
      if (!command) return null;
      const question = [line.slice(command[0].length), ...lines.slice(position + 1)]
        .join("\n").trim();
      return [lines.slice(first, last + 1).join("\n").trimEnd(), question].filter(Boolean).join("\n\n");
    }
  }
  return null;
}

export function quoteSelection(selected) {
  const text = selected.trim();
  return text ? text.replace(lineBreak, "\n").split("\n").map((line) => line.trim() ? "> " + line : ">").join("\n") + "\n\n" : "";
}

export function assistantActionRows(messages) {
  const active = new Set(messages.filter((row) => row.delivery === "running").map((row) => row.id));
  const last = new Map();
  const rows = new Set();
  for (const message of messages) {
    if (message.role !== "agent" || message.card || message.purpose || message.delivery === "running" ||
        active.has(message.reply_to)) continue;
    if (message.reply_to == null) {
      if (message.body?.length || (message.attachments?.length && message.attachments !== "[]"))
        rows.add(message.id);
    } else {
      const key = JSON.stringify([message.chat, message.reply_to]);
      if (!last.has(key) || last.get(key).id < message.id) last.set(key, message);
    }
  }
  for (const message of last.values())
    if (message.body?.length || (message.attachments?.length && message.attachments !== "[]"))
      rows.add(message.id);
  return rows;
}

function visualDirective(line) {
  if (line.length > 512) return false;
  const match = /^ {0,3}::orca-(visual|webhook)\{[ \t]*(.*?)[ \t]*\}[ \t]*$/.exec(line);
  if (!match) return false;
  const attributes = new Map();
  let remaining = match[2];
  while (remaining) {
    const pair = /^([a-z]+)="([^"\\\x00-\x1f\x7f]*)"(?:[ \t]+|$)/.exec(remaining);
    if (!pair || attributes.has(pair[1])) return false;
    attributes.set(pair[1], pair[2]);
    remaining = remaining.slice(pair[0].length);
  }
  if (match[1] === "webhook") return /^wh_[A-Za-z0-9]{16}$/.test(attributes.get("hook") || "");
  const file = attributes.get("file") || "";
  return file.length <= 128 && !file.includes("..") &&
    /^[\p{L}\p{N}][\p{L}\p{M}\p{N}._-]*\.html$/u.test(file) &&
    !/^(?:con|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³]|conin\$|conout\$)\./i.test(file) &&
    (attributes.get("title")?.trim().length || 0) <= 120;
}

export function copyResponse(body) {
  if (!body.includes("::orca-visual{") && !body.includes("::orca-webhook{")) return body;
  const kept = [];
  let fence = null;
  let skipBlank = false;
  for (const line of body.split("\n")) {
    const bare = line.replace(/\r$/, "");
    if (skipBlank && !bare.trim()) {
      skipBlank = false;
      continue;
    }
    skipBlank = false;
    if (fence) {
      const closer = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(bare)?.[1];
      if (closer?.[0] === fence[0] && closer.length >= fence.length) fence = null;
    } else {
      fence = /^ {0,3}(`{3,}(?=[^`]*$)|~{3,})/.exec(bare)?.[1];
      if (!fence && visualDirective(bare)) {
        skipBlank = !kept.at(-1)?.trim();
        continue;
      }
    }
    kept.push(line);
  }
  return kept.join("\n").replace(/^(?:[ \t]*\r?\n)+|(?:\r?\n[ \t]*)+$/g, "").replace(/\r$/, "");
}

export function codeForSelection(body, range) {
  if (!range) return "";
  const source = /^( {0,3})(`{3,}|~{3,})[^\n]*\r?\n/gm;
  let open;
  while ((open = source.exec(body))) {
    const start = source.lastIndex;
    const close = new RegExp("^ {0,3}" + open[2][0] + "{" + open[2].length + ",}[ \\t]*\\r?$", "gm");
    close.lastIndex = start;
    const end = close.exec(body)?.index ?? body.length;
    if (range.start >= start && range.end <= end)
      return body.slice(start, end).replace(/\r?\n$/, "");
    source.lastIndex = Math.max(start, close.lastIndex || body.length);
  }
  return "";
}
