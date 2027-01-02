import { ownerMarkup } from "./transcript-index.js";
import { activeVisual, toggleVisual, visualBody } from "./chat-visuals.js";
import { readerOverlay, markHit, earlierRow } from "./transcript-reader.js";
import { openRun } from "./automation-history.js";
import { scheduleOrigin, stillHere, resendState } from "./automation-actions.js";
import { runCard, savedJobCard } from "./automation-rows.js";
import { closeTab, splitChat, tabActions, tabStyles } from "./chat-tabs.js";
import { openTask } from "./start-task-view.js";
import { chatScope, orderedTabs, startSideChat, panelClosed, setPanelClosed, historyRequest } from "./chat-list.js";
import { transferFacts } from "./project-transfer.js";
import { offerCard } from "./offer-card.js";
import { workTopic } from "./work-intro.js";
import { profileOrigin } from "./profile.js";
import { messageActions, replyPreview, selectMessageText } from "./message-actions.js";
import { splitReply, audienceForDraft } from "./reply.js";
import { assistantActionRows, confirmForkRun, importPlanAction } from "./transcript-actions.js";
import { acceptFiles, chooseFiles, attachmentRows } from "./compose-files.js";
import { pasteClipboard, pasteField } from "./clipboard.js";
import { performQueue, queueFor } from "./queue-model.js";
import { queueView } from "./queue-view.js";
import { queueAction, readChats, selection, stopRunning } from "./compose-model.js";
import { cancelQueue, startQueue, individualButton, composerField, suggestions, goalBanner } from "./composer-input.js";
import { askLabel, remoteFace, pendingPeer, groupOrigin } from "./remote-members.js";
import { firstMessage } from "./first-message.js";
import { foldedProgress } from "./progress-rows.js";
import { askedDock } from "./asked-questions.js";
import { roomTimeline } from "./room-timeline.js";
import { groupTurnScope, groupPromptChoice } from "./group-turn-state.js";
import { workerDock, workerRetention } from "./work.js";
import { confirmChatWorkerStop, workerOrigin } from "./work-view.js";
import { groupStart, mentionMenu } from "./group-mentions.js";
import { threadTabs, tabChoices } from "./thread-tabs.js";
import { composerOptions } from "./composer-options.js";
import { appearance, appearanceMenu } from "./appearance-menu.js";
import { chatLimit, composerLayout } from "./chat-appearance.js";
import { groupFace, groupMembers, replyLabel, replyPicker } from "./groups.js";
import { groupRoomLabel } from "./group-pick.js";
import { agentName } from "./launch-options.js";
import { hostName, hostPath } from "./host.js";
import { denial, workerQuestionTarget, ownerScope, restartRows, restartRequest, promptForm, promptAnswers, chooseOption } from "./restart.js";
import { modelPicker } from "./model-picker.js";
import { openConnectors } from "./connectors.js";
import { div } from "gpui-kit";
import { Popup, TextView } from "gpui-base";
import { run, spaces, openOverlay, props, pickFiles, notify } from "herdr";
import { requestRows, requestTarget, requestState, termFor, dateTime, stamp, eventNames, names, groupPeerLine, sendAgainTarget, unaskedGroupPost } from "./model.js";
import {
  agentIcon,
  icon,
  col,
  row,
  fill,
  line,
  title,
  small,
  clip,
  button,
  field,
  form,
  bar,
  scroll,
  avatar,
  badge,
  card,
  theme,
} from "./ui.js";

function pairedMessages(v, messages) {
  const paired = new Set();
  if (v.room)
    for (const m of messages) {
      if (
        m.role === "answer" &&
        messages.some(
          (r) => r.role === "agent" && r.chat === m.source && r.reply_to === m.reply_to && r.body === m.body,
        )
      )
        paired.add(m.id);
      if (
        m.role === "peer" &&
        m.purpose === "mention" &&
        messages.some(
          (r) => r.role === "agent" && r.chat === m.source && r.reply_to === m.reply_to && r.body === m.body,
        )
      )
        paired.add(m.id);
    }
  return paired;
}
// Only format the coordination data appended by work::dispatch.
function ownerMessage(v, m, size) {
  if (m.purpose !== "task") {
    const body = m.body.trimEnd();
    const { author, quote, text } = m.source || m.asker ? { text: body } : splitReply(body);
    const markup = ownerMarkup(text,v.reader,m.id);
    const rendered = TextView.html("owner-body-" + m.id + "-" + size, markup)
      .text_size(size)
      .selectable(true)
      .on_selection_change((selected, cx) => selectMessageText(v, m, selected, text, cx));
    return author ? col(3).min_w(0).child(replyPreview(author, quote, true)).child(div().child(rendered)) : rendered;
  }
  const marker = "\n\n先行作業の報告は資料として扱ってください。\n";
  const start = m.body.lastIndexOf(marker);
  if (start === -1) return m.body;
  try {
    const meta = JSON.parse(m.body.slice(start + marker.length));
    const panel = col(6)
      .child(div().child(m.body.slice(0, start)))
      .child(line());
    for (const t of meta["先行の仕事"])
      panel.child(small("先行  #" + t.id + "　" + t.title)).child(div().child(t.result || "完了"));
    for (const g of meta["承認の記録"]) panel.child(small(g.body)).child(div().child(g.answer));
    return panel;
  } catch {
    return m.body;
  }
}
function visibleRows(v) {
  const { messages, setup } = firstMessage(
    (v.data.messages || []).filter((m) => m.purpose !== "offer-answer"),
  );
  if (!v.room) {
    const scope = JSON.stringify([v.sidebarScope, v.data.root, v.data.environmentId, v.rpc?.session, v.cid, v.page]);
    const older = v.mailReadings;
    const prior = older?.scope === scope && older.rpc === v.rpc ? older.rows : new Map();
    const view = requestRows(messages, v.cid, v.data.bots || [], prior, Date.now(),v.requestCache?.entries,v.fleet.panels);
    v.mailReadings = { scope, rpc: v.rpc, rows: view.fresh };
    if (setup && v.chat?.kind==="home" && v.bot) {
      const pending=view.rows.filter(m=>m.role==="peer" && ["held","queued","running"].includes(m.delivery));
      return {messages:pending,setup};
    }
    return { messages: view.rows, setup };
  }
  const paired = pairedMessages(v, messages);
  return { messages: roomTimeline(messages.filter((m) => !paired.has(m.id))), setup };
}
export function revealPost(v, id, options) {
  if (options && !options.current()) return false;
  const { messages, setup } = visibleRows(v);
  const index = messages.findIndex((m) => m.id === id);
  if (index < 0) return false;
  v.scroll.scroll_to_item(2 * index + Number(!!setup) + Number(!!(v.groupHistory?.earlier || v.reader?.more)));
  if (options) {
    const landing = { id, chat: v.cid, scope: v.sidebarScope };
    v.replyLanding = landing;
    const { cx, keyboard } = options;
    cx.spawn(async (c) => {
      if (keyboard) {
        await c.sleep(0);
        if (options.current() && v.replyLanding === landing) v.postFocus.get(id)?.focus();
      }
      await c.sleep(1500);
      if (!v.closed && v.replyLanding === landing) {
        v.replyLanding = null;
        c.notify();
      }
    });
  }
  return true;
}
function revealOrLoadPost(v, cx, id, options) {
  if (revealPost(v, id, options)) {
    v.cancelGroupHistorySearch();
    return;
  }
  if (v.groupHistory && !v.page) {
    if (v.groupHistory.earlier) return v.loadGroupEarlier(cx, id, options);
    if (options?.current()) v.replyTarget = { ...v.replyTarget, draft: v.drafts.key, id, available: false };
    return;
  }
  v.page = id + 1;
  v.revealQuestion = { id, chat: v.cid, page: v.page, options };
  v.toEnd = false;
  v.reload(cx);
}
function quoteButton(v, m) {
  const q = m.quote;
  const text = (q.text || "（添付）").replace(/\s+/g, " ").trim();
  return button("return-" + m.id, clip("↖  " + (q.name || "あなた") + "　" + text).text_size(12),
    (cx) => revealOrLoadPost(v, cx, q.id))
    .w_full()
    .min_w(0)
    .px(4)
    .py(2)
    .tooltip("元の質問へ　" + text.slice(0, 240));
}
function peerResponse(v, a) {
  const member = remoteFace(a),
    t = theme();
  const head = row(6)
    .child(avatar(member, 22))
    .child(clip(a.name).font_semibold())
    .child(small(a.computer))
    .child(small(askLabel(a), a.error ? t.blocked : t.muted));
  if (pendingPeer(a))
    head.child(
      button("stop-" + a.requestId, "停止", (cx) =>
        groupOrigin(v) && v.request(cx, "room.stop", { ...groupOrigin(v), room: v.room.id, revision:v.room.revision, bot: member.id }),
      ),
    );
  const response = col(5).w_full().items_start().pt(6).child(head);
  if (a.reply?.text) response.child(div().child(a.reply.text));
  return response;
}
export function lastIndex(v) {
  const d = v.data;
  const here = (event) =>
    event.chat === v.cid || (v.room && d.chats.find((c) => c.id === event.chat)?.room === v.room.id);
  const { messages, setup } = visibleRows(v);
  return 2 * messages.length + Number(!!setup) + Number(!!(v.groupHistory?.earlier || v.reader?.more)) + d.streams.filter(here).length;
}
// ACP may repeat the command in title, args and rawInput. Keep the full request accessible.
function approvalText(v, a, command) {
  const panel = col(5);
  let short = "";
  try {
    const pos = a.description.lastIndexOf("\n{");
    if (pos >= 0) {
      const r = JSON.parse(a.description.slice(pos + 1));
      if (
        r.sessionUpdate === "tool_call" &&
        r.rawInput &&
        JSON.stringify(r.args) === JSON.stringify(r.rawInput) &&
        r.title === a.description.slice(0, pos) &&
        r.title === r.args.CommandLine
      ) {
        const { CommandLine, ...other } = r.rawInput;
        short = CommandLine + "\n" + JSON.stringify(other, null, 2);
      }
    }
  } catch {}
  if (command) {
    const lines = command.split(/\r?\n/).slice(0, 3).join("\n");
    const preview = Array.from(lines).slice(0, 180).join("");
    short = preview + (preview === command ? "" : "…");
    const expanded = v.showApproval === a.id;
    const code = div().px(8).py(6).rounded(6).bg(theme().raised)
      .child(expanded ? command : short).tooltip(a.description);
    if (expanded)
      panel.id("approval-details-" + a.id).max_h(Math.max(66, Math.floor(v.height * 0.42) - 132)).overflow_y_scroll();
    return panel.child(code.flex_none());
  }
  const full = v.showApproval === a.id || !short;
  const text = full ? a.description : short;
  const fence = "~".repeat(Math.max(4, ...(text.match(/~+/g) || []).map((x) => x.length + 1)));
  // A long request must not push its own buttons out of the window.
  if (text.length > 1200 || text.split("\n").length > 16)
    panel.id("approval-details-" + a.id).max_h(Math.max(120, Math.floor(v.height * 0.42) - 132)).overflow_y_scroll();
  panel.child(
    TextView.markdown("approval-" + a.id + full, fence + "text\n" + text + "\n" + fence)
      .raw_html(false)
      .selectable(true),
  );
  if (short && !command)
    panel.child(
      button("approval-more-" + a.id, full ? "重複した情報をたたむ" : "要求の全文を表示", () => {
        v.showApproval = full ? null : a.id;
      }),
    );
  return panel;
}

function setupStatus(v, setup) {
  const t = theme(),
    b = v.bot,
    agent = agentName(b.agent || v.chat.agent),
    scope = JSON.stringify([v.sidebarScope, b.id, v.cid, setup.detail]);
  const panel = col(12).px(14).py(14).w_full().max_w(398).rounded(12).bg(t.raised);
  const heading = col(3)
    .flex_1()
    .child(clip(b.name).font_semibold())
    .child(
      small(setup.failed ? "セットアップを完了できませんでした" : "新しいボット · " + agent + " を使用"),
    );
  panel.child(row(10).child(avatar(b, 44)).child(heading)).child(line());
  const step = (name, state) =>
    row(8)
      .child(
        small(
          { done: "✓", waiting: "○", working: "◌", error: "!" }[state],
          state === "error" ? t.blocked : state === "waiting" ? t.muted : t.accent,
        ).w(13),
      )
      .child(clip(name));
  const launched = setup.started || setup.activities.length;
  panel
    .child(step("ボットを作成", "done"))
    .child(
      step(
        agent + " を起動",
        launched ? "done" : setup.failed ? "error" : setup.pending ? "waiting" : "working",
      ),
    )
    .child(
      step(
        "最初のメッセージ",
        setup.failed && launched ? "error" : setup.failed || !launched ? "waiting" : "working",
      ),
    );
  if (setup.activities.length) {
    panel.child(line()).child(small(setup.failed ? "実行環境の確認" : "実行環境を確認しています…"));
    for (const name of setup.activities) panel.child(small("・" + name, t.foreground));
  }
  if (setup.failed) {
    if (setup.detail) {
      const expanded = v.setupDetails === scope;
      panel.child(button("setup-details", expanded ? "⌄ 詳細" : "› 詳細", () => {
        v.setupDetails = expanded ? null : scope;
      }));
      if (expanded) {
        panel.child(small(setup.detail, t.blocked)).child(
          button("copy-setup-error", v.copiedSetup === scope ? "コピー済み" : "詳細をコピー", (c) => {
            c.write_to_clipboard(setup.detail);
            v.copiedSetup = scope;
          }));
      }
    }
    if (/not installed|見つかりません|インストール|login|log in|sign in|サインイン|ログイン/i.test(setup.detail))
      panel.child(small(agent + " のインストールとログインを確認してください。"))
        .child(button("setup-agent", "Agent の設定", (c) => v.loadEditor(c, "agent")));
    if (!b.paused && !v.offline && !v.chat.running) {
      panel.child(button("retry-greeting", v.retrySpinner === scope && v.busy ? "再試行中…" : "再試行", (cx) => {
        const origin = profileOrigin(v);
        if (v.busy || !origin || v.bot?.id !== b.id || v.chat?.kind !== "home") return;
        const retry = v.retrySetup = {};
        v.retrySpinner = null;
        v.request(cx, "bots.kickoff.retry", { botId: b.id, expectedChat: v.cid, ...origin }, (r) => {
          if (!r.retried) v.error = "この会話では初回メッセージを再送できません。";
        });
        cx.spawn(async (c) => {
          await c.sleep(200);
          if (v.busy && v.retrySetup === retry && !v.closed) { v.retrySpinner = scope; c.notify(); }
        });
      }, "primary"));
    }
  }
  return row().justify_center().py(15).child(panel);
}

function entries(v, size, waiting = false) {
  const d = v.data,
    t = theme();
  const body = scroll("conversation-" + v.cid)
    .track_scroll(v.scroll)
    .px(18)
    .pt(6)
    .gap(6.5);
  const { messages, setup } = visibleRows(v);
  if (!v.room && !setup) earlierRow(v,body);
  const recent = messages.slice().reverse().find(m => m.role === "agent" || m.role === "owner");
  const latest = !v.page && !v.chat.running && recent?.role === "agent" ? recent.id : null;
  const actionRows = assistantActionRows(messages);
  const folded = foldedProgress(messages, !!v.chat.running);
  if (v.room) {
    body.on_scroll_wheel(() => v.cancelGroupHistorySearch());
    if (v.groupHistory?.earlier) body.child(v.groupEarlier
      ? small("以前のメッセージを読み込み中…").p(8)
      : button("older", "以前のメッセージを読み込む", (cx) => v.loadGroupEarlier(cx)));
  }
  if (setup && v.bot) {
    if (!messages.length) body.justify_center();
    body.child(setupStatus(v, setup));
  }
  else if (!messages.length) {
    if (v.room) {
      if (v.groupReadyChat !== v.cid && !v.offline) body.child(small("グループを読み込み中…").p(8));
      else if (!waiting && v.groupReadyChat === v.cid) groupStart(v, body);
    }
    else if (v.bot && ["home", "chat"].includes(v.chat.kind)) {
      const description = d.persona?.chat === v.cid ? d.persona.text : "";
      body.justify_center().child(
        col(10)
          .items_center()
          .child(avatar(v.bot, 56))
          .child(title(v.bot.name + " とチャットを開始する"))
          .child(
            small(
              description ||
                v.bot.name + " に何でも聞いてください。大切なことはチャットをまたいで覚えています。",
            ).max_w(449),
          ),
      );
    }
  }
  for (const m of messages) {
    const actor = d.chats.find((c) => c.id === (m.source || m.chat));
    const saved = m.at_turn;
    const b =
      saved?.name && (!m.source || m.source === m.chat)
        ? saved
        : actor?.former_name
          ? { name: actor.former_name, face: "A1", color: "#c5cfda" }
          : d.bots.find((bot) => bot.id === actor?.bot) || v.bot;
    // Plain scroll_to_item only reveals an element. Target its start even for a reply taller than the viewport.
    body.child(div().h(1).flex_none());
    const landing = v.replyLanding;
    const group = col(5).flex_none().min_w(0)
      .when(landing?.id === m.id && landing.chat === v.cid && landing.scope === v.sidebarScope,
        (el) => el.rounded(8).bg(t.hover));
    if (v.reader?.open && v.reader.match?.id===m.id) group.rounded(8).bg(t.hover);
    if (v.reader?.newRow===m.id) group.child(row(6).child(line().flex_1()).child(small("新着",t.accent))
      .child(line().flex_1()).accessibility_label("ここから新しいメッセージ"));
    if (!setup && !v.room && m===messages[0] && v.chat?.kind==="home") {
      const greeting=d.messages.slice().reverse().find(r=>r.chat===v.cid && r.role==="setup" &&
        ["greeting","greeting-retry"].includes(r.purpose));
      if (greeting) group.child(row(6).items_center().child(line().flex_1())
        .child(small(!v.bot?"Bot created":greeting.purpose==="greeting-retry" ?
          v.bot.name+" を再設定　"+stamp(greeting.created) : stamp(greeting.created)))
        .child(line().flex_1()));
    }
    if (m.role==="notice" && m.purpose==="provider-switch") {
      const side=actor?.kind==="chat" && !v.room;
      group.child(row(5).items_center().child(icon("agent",14)).child(small(m.body)).flex_wrap()
        .when(side,el=>el.child(small("この会話のみ").tooltip("ボットの既定は変わりません。変更するにはホームで Agent を選んでください。"))));
      body.child(group);
      continue;
    }
    const question = m.role === "peer" && m.purpose === "question" && actor?.kind === "worker";
    if (m.quote) group.child(quoteButton(v, m));
    if (m.peerAnswer) {
      body.child(group.child(peerResponse(v,m.peerAnswer)));
      continue;
    }
    if (m.requestReading) {
      const a = m.requestReading;
      const remote = !a.client && d.bots.find(b => b.id === a.toBotId);
      const state = requestState(a);
      const heading = !a.messageId ? "未送信" : a.purpose === "handoff" ? "引継ぎ" : "質問";
      const header = row(5).child(small(heading));
      if (remote) header.child(avatar(remote,16));
      const target = requestTarget(d,a), scope = v.sidebarScope, rpc = v.rpc;
      if (target) {
        header.child(button("request-target-" + m.id, remote.name, cx => {
          if (v.closed || !v.active || v.offline || v.sidebarScope !== scope || v.rpc !== rpc || v.cid !== m.chat) return;
          const latest = requestTarget(v.data,a);
          if (latest?.id !== target.id) {
            v.error="回答先の会話が見つかりません。"; v.reload(cx); return;
          }
          if (v.tabs) v.openPanel("home",latest.id);
          else v.select(cx,latest.id);
        }));
      } else {
        header.child(clip(remote?.name || a.toBotName || a.client?.computer || "不明なボット"));
        if (remote && a.messageId && a.chatId) header.child(small("回答先の会話を開けません。"));
      }
      if (state) header.child(small("● " + state, a.refusal ? t.blocked : t.muted));
      const box = card().gap(4).child(header);
      const refusal = a.refusal === "bot_paused" ? "一時停止中です。" : a.refusal === "bots_disabled" ? "Bots はオフです。" : "受け付けられませんでした。";
      if (!a.messageId && !a.client) box.child(small(refusal,t.blocked));
      if (a.subject && (!a.client || !a.answer)) box.child(div().text_size(size).child(a.subject));
      if (a.correction) box.child(small("先ほどの未回答の通知を訂正します。"));
      if (a.answer) {
        const key = JSON.stringify([scope,m.chat,m.id]);
        const expanded = v.expandedMail === key;
        box.child(button("request-answer-" + m.id, expanded ? "回答を閉じる" : "回答を表示", () => {
          v.expandedMail = expanded ? null : key;
        }));
        if (expanded) box.child(div().text_size(size).child(a.answer));
      }
      group.child(box);
    } else if (m.role==="outgoing" && m.card?.botRequest && m.chat===v.cid) {
      group.child(small((m.card.botRequest.messageId?"":"⚠ 送信失敗　") + (m.body || "不明なボット")));
    } else if (question) {
      const expanded = v.workerQuestion === m.id;
      const subject = m.mail_subject || "質問";
      group.child(button("worker-question-" + m.id,
        row(5).flex_1().child(avatar(b, 16)).child(small(b.name))
          .child(clip(subject)).child(small(expanded ? "⌃" : "⌄")),
        () => {
          v.workerQuestion = expanded ? null : m.id;
          if (!expanded) revealPost(v, m.id);
        },
      ).tooltip(actor.title));
      if (expanded) {
        group.child(card().gap(5).ml(20)
          .child(small(stamp(m.created) + "　" + actor.title))
          .child(div().text_size(size).child(m.body))
          .child(button("worker-source-" + m.id, "さらに表示", (cx) => v.select(cx, actor.id))));
      }
    } else if (m.roomLine) {
      group.child(
        row()
          .justify_center()
          .child(small(m.roomLine === true ? m.body : groupPeerLine(m.roomLine))),
      );
    } else if (m.purpose === "connector-offer" && m.chat === v.cid && m.card?.connectorOffer?.source==="github" &&
      m.card.connectorOffer.botId===v.bot?.id) {
      const offer=m.card.connectorOffer, rpc=v.rpc, origin=profileOrigin(v);
      const box=card().gap(5).child(title("GitHub")).child(small(m.body));
      if (offer.workspace) box.child(small("組織　"+offer.workspace));
      if (!v.room && !v.offline && origin && !v.bot.shareViewer)
        box.child(button("offer-github-"+m.id,offer.signIn?"サインインを確認":offer.addAccess?"アクセス先を追加":"接続する",(cx)=>{
          if (!v.active || v.closed || v.offline || v.cid!==m.chat || v.rpc!==rpc || v.bot?.shareViewer ||
            v.bot?.id!==offer.botId || JSON.stringify(origin)!==JSON.stringify(profileOrigin(v))) return;
          openConnectors(v,cx,offer.botId,offer);
        },"raised"));
      group.child(box);
    } else if (m.role === "system" && m.purpose === "tool-added" && m.chat === v.cid &&
      m.card?.toolAdded?.bot && m.card.toolAdded.bot === v.bot?.id) {
      const tool = m.card.toolAdded, rpc = v.rpc, origin = profileOrigin(v);
      const box = card().gap(5).child(title(tool.name + (tool.installed === false ? "　削除済み" : "　追加済み")));
      if (tool.installed !== false && tool.detail) box.child(small(tool.detail));
      if (tool.installed && origin && !v.bot.shareViewer && !v.offline) {
        const current = () => !v.closed && !v.busy && !v.offline && v.cid === m.chat && v.rpc === rpc &&
          v.bot?.id === tool.bot && !v.bot?.shareViewer && JSON.stringify(profileOrigin(v)) === JSON.stringify(origin);
        if (tool.codexLogin && !v.host.machine && !v.host.wsl)
          box.child(button("tool-login-settings-" + m.id, "サインイン設定", (cx) => {
            if (current()) v.loadEditor(cx, "tools");
          }));
        box.child(button("tool-remove-" + m.id, "削除", (cx) => {
          if (!current()) return;
          v.request(cx, "bots.tools.remove", { ...origin, botId:tool.bot, name:tool.name, revision:tool.revision });
        }));
      }
      group.child(box);
    } else if (m.role==="automation" && m.runCard?.instructionLength && m.runCard.bot===v.bot?.id && m.chat===v.cid) {
      group.child(runCard(v,m));
    } else if (m.card?.automationSaved && m.chat === v.cid) {
      group.child(savedJobCard(v,m));
    } else if (m.card?.clientRefusal && m.purpose === "client-refusal" && m.chat === v.cid) {
      const a = m.card.clientRefusal;
      group.child(card().gap(4)
        .child(title((a.purpose === "handoff" ? "引き継ぎ" : "質問") + "を送信できませんでした"))
        .child(clip(a.toBotName + "　·　" + a.installationId))
        .when(!!a.subject, (el) => el.child(small(a.subject)))
        .child(small("接続できませんでした。認証された端末の待受がありません。", t.blocked)));
    } else if (m.card?.botOffer) {
      group.child(offerCard(v,m));
    } else if (m.card?.botImportPlan) {
      const plan = m.card.botImportPlan,
        key = "import-" + m.id;
      const answered = Array.isArray(plan.selected) || messages.some(
        (next) => next.id > m.id && next.chat === m.chat && next.role === "owner",
      );
      const { skip, send } = importPlanAction(v, m);
      const box = col(6)
        .flex_none()
        .rounded(9)
        .bg(t.raised)
        .px(12)
        .py(10)
        .child(title(plan.name + "　取り込み計画"))
        .child(small(plan.app + (plan.again ? "　前回以降の変更" : "")));
      const labels = {
        comes: "そのまま取り込む",
        changed: "変更して取り込む",
        already: "取り込み済み",
        stays: "移行元に残す",
      };
      const editable = !answered && !v.page && m.chat === v.cid;
      const chosen = [];
      for (const [kind, label] of Object.entries(labels)) {
        if (!plan.items.some((item) => item.group === kind)) continue;
        box.child(small(label));
        plan.items.forEach((item, index) => {
          if (item.group !== kind) return;
          const what = item.what + (item.to ? "  →  " + item.to : "");
          if (editable && (kind === "comes" || kind === "changed")) {
            if (!skip[index]) chosen.push(item.what);
            box.child(
              button(key + "-" + index, (skip[index] ? "☐  " : "☑  ") + what, (cx) => {
                skip[index] = !skip[index];
                cx.notify();
              }),
            );
          } else {
            const mark = Array.isArray(plan.selected) && ["comes","changed"].includes(kind)
              ? plan.selected.includes(index) ? "☑  " : "☐  " : "";
            box.child(div().child(mark + what));
          }
          box.child(small(item.why));
        });
      }
      if (editable && chosen.length)
        box.child(
          button(
            key,
            chosen.length + " 項目を取り込む",
            send,
            "primary",
          ),
        );
      group.child(box);
    } else if (m.card?.botImportDone) {
      const done = m.card.botImportDone;
      const box = col(5).flex_none().rounded(9).bg(t.raised).px(12).py(10)
        .child(title("取り込み結果")).child(div().child(m.card.text));
      if (m.chat === v.cid && done.botId === v.bot?.id && !v.room) {
        for (const [index, entry] of (done.created || []).entries()) {
          const target = { soul: "role", memory: "memory", automations: "auto" }[entry.kind];
          if (!target) continue;
          box.child(button("open-import-" + m.id + "-" + index, entry.what + " を開く", (c) => {
            if (v.cid !== m.chat || v.bot?.id !== done.botId || v.room) return;
            if (target === "auto") v.openPanel("auto", v.cid);
            else v.loadEditor(c, target);
          }));
        }
      }
      group.child(box);
    } else if (m.role === "item") {
      group.child(
        button("item-" + m.id, "▤   #" + m.item + "  " + m.body, (cx) => v.detail(cx, m.item), "raised"),
      );
    } else if (m.automationResult) {
      const note = m.automationResult;
      const who = note.botName || b.name;
      const state = note.outcome === "finished" ? "完了" : "未完了";
      const caption = note.readWith
        ? who + " に発言と一緒に送りました。"
        : note.cleared
          ? "会話をクリアする前の結果です。Bot には渡しません。"
          : who + " に次の発言と一緒に送ります。";
      const origin=scheduleOrigin(v);
      const key=JSON.stringify([origin?.key,m.chat,m.id]);
      const expanded=v.openResult===key;
      const box=card().gap(5).child(small(stamp(m.created)+"　"+state+"　"+(note.trigger==="event"?"イベント":"予定")))
        .child(button("expand-result-"+m.id,(expanded?"▾　":"›　")+note.automationName,()=>{
          v.openResult=expanded?null:key;
        }));
      if (expanded) {
        box.child(div().child(m.body).selectable(true)).child(small(caption));
        if (origin && note.runId && note.automationId)
          box.child(button("note-run-"+m.id,"実行を開く",cx=>{
            if (stillHere(v,origin) && v.cid===m.chat) openRun(v,cx,Number(note.automationId),note.runId);
          }));
      }
      group.child(box);
    } else if (m.role === "tool") {
      group.child(
        small("›  " + (m.body.includes("herdr-bots") && m.body.includes(" act ") ? "Bots の操作" : m.body))
          .truncate()
          .tooltip(m.body.slice(0, 250)),
      );
    } else if (m.role === "progress") {
      const hit = v.reader?.open && v.reader.match?.id === m.id;
      const open = !folded.has(m.id) || hit || v.openProgress === m.id;
      if (folded.has(m.id) && !hit)
        group.child(button("progress-" + m.id, clip((open ? "▾　" : "›　") + m.body.trim().split("\n")[0].slice(0, 200)).text_color(t.muted), () => {
          v.openProgress = open ? null : m.id;
        }));
      if (open) {
        const text = TextView.markdown("progress-text-" + m.id + "-" + size, m.body)
          .text_size(size).raw_html(false).selectable(true);
        group.child(div().pl(1).child(markHit(v, m, text, m.body)));
      }
    } else if (m.role === "owner") {
      group.items_end();
      if (
        !v.room &&
        !queueFor(v) && m.delivery === "queued" &&
        !m.item &&
        !m.purpose &&
        ["home", "chat"].includes(v.chat.kind)
      ) {
        const apply = (cx, action, body) => queueAction(v,cx,m,action,body);
        const controls = row(4);
        if (v.editQueue?.id === m.id) {
          controls.child(small("入力欄で編集中"));
        } else if (m.nonce?.startsWith?.("goal/")) {
          controls.child(button("queue-cancel-"+m.id,"目標操作を取り消す",(c)=>apply(c,"cancel")));
        } else if (m.steer !== 2) {
          controls.child(button("queue-edit-" + m.id, "編集", (c) => startQueue(v,c,m)));
          for (const [key, label] of [
            ["up", "↑"],
            ["down", "↓"],
            ["send", "今すぐ送信"],
            ["cancel", "取り消す"],
          ])
            controls.child(button("queue-" + key + "-" + m.id, label, (c) => apply(c, key)));
        }
        group.child(controls);
      }
      if (v.room && !unaskedGroupPost(m)) {
        const audience = m.purpose === "remote" ? [] : [b.name, ...(m.copies || []).map((x) => x.name)];
        for (const a of m.remoteAsks || []) audience.push(a.name + " · " + a.computer);
        group.child(small("宛先  " + audience.join("、")));
      }
      group
        .child(
          div()
            .max_w(Math.max(170, v.chatWidth * 0.85))
            .text_size(size)

            .px(13)
            .py(9)
            .rounded(13)
            .bg(t.raised)
            .child(ownerMessage(v, m, size)),
        );
    } else {
      const sender =
        m.role === "automation" ? "オートメーション" : actor?.kind === "worker" ? actor.title : b.name;
      const detail = v.room && m.expandable && m.turnId && v.groupTurns.get(groupTurnScope(v), m);
      const expanded = detail?.body !== undefined;
      const markdown = expanded ? detail.body : visualBody(m);
      const textView = TextView.markdown(
        "message-" + m.id + "-" + size + (expanded ? "-full" : ""), markdown,
      ).text_size(size).raw_html(false).selectable(true)
        .on_selection_change((selected, cx) => selectMessageText(v, m, selected, markdown, cx));
      if (markdown?.includes("bot-settings:")) {
        const origin = profileOrigin(v), host = v.host.key;
        textView.on_link_click((url, c) => {
          const topic = workTopic(url);
          if (!topic) {
            if (/^(https?:|mailto:)/i.test(url)) c.open_url(url);
            return;
          }
          const bot = actor && d.bots.find(b => b.id === actor.bot);
          if (!bot || bot.shareViewer || v.room || v.offline || !origin || host !== v.host.key ||
              JSON.stringify(origin) !== JSON.stringify(profileOrigin(v))) return;
          openOverlay({ kind: "dialog", mod: "bots", width: 760, height: 620,
            props: { initialHost: host, requiredHost: host, origin, section: "bots",
              shortcut: "profile", botId: bot.id, workSettings: true, workTopic: topic } });
        });
      }
      group
        .child(
          row()
            .child(avatar(b, 22))
            .child(div().font_semibold().child(sender))
            .when(m.role !== "agent", el => el.child(small(dateTime(m.created)))),
        )
        .when(!!markdown, el => el.child(
          div()
            .pl(1)
            .child(
              markHit(v, m, textView, markdown),
            ),
        ));
      if (m.role === "agent" && m.chat === v.cid && !v.room && !v.bot?.shareViewer)
        for (const [index,item] of (m.visuals || []).entries()) {
          const state = activeVisual(v,m,index), id = "visual-" + m.id + "-" + index;
          const label = item.title || item.file;
          const box = card().gap(5).min_w(0);
          if (v.offline) box.child(small(label + "　再接続後に表示できます"));
          else box.child(button(id, clip((state?.failed ? "再読込　" : state ? "▾　" : "›　") + label),
            cx => toggleVisual(v,cx,m,index)).tooltip(item.file));
          if (state?.html) box.child(TextView.html(id + "-" + state.revision, state.html)
            .text_size(size).selectable(true).on_link_click(() => {}));
          else if (state) box.child(small(state.failed ? "この成果物を読み込めません。" : "読込中…"));
          group.child(box);
        }
      if (v.room && m.expandable && m.turnId)
        group.child(
          button("expand-turn-" + m.id, detail ? "折りたたむ" : "返信の全文を表示", (cx) => v.expandGroupTurn(cx, m)),
        );
    }
    if (m.card?.correction) group.child(small("先ほどの未回答の通知を訂正します。"));
    if (m.role === "notice" && m.purpose === "tidy-summary" && m.chat === v.cid && !v.room) {
      group.child(button("tidy-summary-" + m.id, "整理の内容を確認", (c) => {
        if (m.chat === v.cid) v.loadEditor(c, "review-tidy");
      }));
    } else if (!m.roomLine && !question && (m.role === "peer" || ["answer", "failure", "notice", "report"].includes(m.role))) {
      const dest = d.chats.find((c) => c.id === m.chat);
      const to = dest?.kind === "worker" ? dest.title : d.bots.find((b) => b.id === dest?.bot)?.name;
      const state =
        m.delivery === "held"
          ? "ほかの回答待ち"
          : { answered: "回答済み", failed: "失敗", stopped: "停止" }[m.outcome] ||
            (m.role === "peer" ? "依頼中" : "");
      group.child(
        small("→ " + to + "　元の依頼 #" + m.root + "　" + state, m.role === "failure" ? t.blocked : t.muted),
      );
    }
    const note=m.memoryUpdate;
    if (note && note.botId===v.bot?.id && !v.bot.shareViewer && m.chat===v.cid && !v.room) {
      const key=JSON.stringify([v.sidebarScope,m.chat,m.id]);
      const open=v.openMemoryUpdate===key;
      const labels=[["追加",note.added],["削除",note.removed],["ノート変更",note.notes]];
      const summary=labels.filter(([,rows])=>rows.length).map(([label,rows])=>label+" "+rows.length).join(" · ");
      const receipt=card().gap(4).child(button("memory-update-"+m.id,
        row(5).child(icon("memory",15)).child(clip("メモリー更新　"+summary)).child(small(open?"⌃":"⌄")),
        ()=>{v.openMemoryUpdate=open?null:key;}));
      if (open) {
        for (const [label,rows] of labels)
          for (const text of rows) receipt.child(div().text_size(size).child(label+"　"+text));
        if (note.otherChanges) receipt.child(small("メモリーの索引が変更されました。"));
        if (note.truncated) receipt.child(small("長い変更はメモリー設定で確認してください。"));
        const origin=profileOrigin(v),rpc=v.rpc;
        if (origin && !v.offline) receipt.child(button("memory-editor-"+m.id,"メモリー設定を開く",cx=>{
          if (v.active && !v.closed && !v.offline && !v.bot?.shareViewer && v.rpc===rpc && v.cid===m.chat &&
              v.bot?.id===note.botId && JSON.stringify(profileOrigin(v))===JSON.stringify(origin)) v.loadEditor(cx,"memory");
        }));
      }
      group.child(receipt);
    }
    for (const event of m.decisions || []) {
      const who = event.actor === "coordinator" ? "親のボット" : "あなた";
      const what = event.command ? "コマンドの実行" : "操作";
      const decision = event.state === "denied" ? "拒否" : event.session ? "このセッションで許可" : "許可";
      group.child(
        row(5)
          .w_full()
          .child(icon("shield", 13))
          .child(small((v.room && event.name ? event.name + "　" : "") + who + "が" + what + "を" + decision + "しました").flex_1())
          .when(!!event.at, (el) => el.child(small(stamp(event.at)))),
      );
    }
    const statusLine = (turn) => {
      const label={removed:"メンバーから除外",unknown:"配信未確認",queued:"送信待ち",starting:"開始中…",
        running:"実行中",refused:"未開始",ended:"終了",continued:"後続の投稿で継続"}[turn.state];
      if (label) group.child(small(turn.name+" · "+label,turn.state==="unknown"?t.blocked:t.muted));
    };
    for (const turn of m.roomStatus || []) statusLine(turn);
    if (m.roomAnswer) group.child(div().text_size(size).child(m.roomAnswer));
    for (const answer of m.roomAnswers || []) group.child(div().text_size(size).child(answer));
    for (const turn of m.followingTurns || []) {
      group.child(quoteButton(v, { id: m.id + "-pending-" + turn.question.id, quote: turn.question }));
      statusLine(turn);
    }
    for (const a of m.remoteAsks || []) {
      if (!a.answerAfter || !a.reply?.text) group.child(peerResponse(v,a));
    }
    for (const delivery of [m, ...(m.copies || [])]) {
      const targetName = delivery.name || (v.room && m.role === "owner" ? b.name : "");
      if (delivery.error)
        group.child(
          small(
            (targetName ? targetName + "  " : "") + delivery.error,
            delivery.manual_stop ? t.muted : t.blocked,
          ),
        );
      const wait = d.chats.find((c) => c.id === delivery.chat && c.retry_message === delivery.id);
      const ownQueue = !v.room && queueFor(v);
      const retryTarget = ownQueue ? selection(v) : profileOrigin(v);
      const currentTarget = () => v.active && retryTarget && !v.offline &&
        retryTarget.expectedEnvironment===v.data.environmentId && retryTarget.expectedRoot===v.data.root &&
        (!ownQueue || queueFor(v)===ownQueue && delivery.chat===v.cid && selection(v));
      if (wait && delivery.delivery === "failed" && m.role !== "peer" && !delivery.runCard) {
        const at = wait.resume_at || wait.retry_at;
        // A personal conversation goes on. Other requests are sent again.
        const onward = ["home", "chat"].includes(wait.kind) && !wait.room;
        const again = onward ? "続ける" : "1回だけ再送";
        group
          .child(
            small(
              wait.resume_at
                ? (onward ? "利用上限　解除後に自動で続けます　" : "再送予定　") + dateTime(at)
                : at
                  ? "利用上限　解除予定 " + dateTime(at)
                  : "利用上限　解除時刻は未通知",
              t.blocked,
            ),
          )
          .child(
            button(
              "resume-limit-" + delivery.id,
              wait.resume_at
                ? (onward ? "自動で続けるのをやめる" : "再送予約を取り消す")
                : (wait.retry_at > Date.now() ? "上限解除後に" : "15分後に") + again,
              (cx) =>
                currentTarget() && v.confirmAction(
                  cx,
                  wait.resume_at ? "limit.cancel" : "limit.schedule",
                  { ...retryTarget,chat: wait.id, id: delivery.id, minutes: 15 },
                  wait.resume_at
                    ? (onward ? "上限が解除されても続けないようにしますか？" : "再送の予約を取り消しますか？")
                    : onward ? "新しい依頼がない場合に、中断した所から1回だけ続けますか？"
                    : "作業が途中まで反映された可能性があります。新しい依頼がない場合に1回だけ再送しますか？",
                ),
            ),
          );
      }
      if (delivery.runCard) {
        const again=resendState(v,delivery,sendAgainTarget(delivery));
        if (again?.text) group.child(small(again.text));
        else if (again?.send) group.child(button("again-"+delivery.id,"同じ依頼を再送",again.send));
      } else if (delivery.delivery === "failed" && m.role !== "woken" && !queueFor(v)?.cards.some(r=>r.id===delivery.id))
        group.child(
          button("retry-" + delivery.id, (targetName ? targetName + " に" : "") + "再送する", (cx) =>
            currentTarget() && v.confirmAction(
              cx,
              "message.retry",
              { ...retryTarget,id: delivery.id, chat: delivery.chat },
              (targetName ? targetName + " に再送します。" : "") +
                "前の作業がすでに反映されている場合があります。確認のうえ再送しますか？",
            ),
          ),
        );
    }
    if (v.room && unaskedGroupPost(m))
      group.child(
        small("どのボットにも依頼していません。@名前 でボットをメンションするか、「返信」の設定を変更してください。").flex_none(),
      );
    if ((m.role === "owner" && !m.source) || actionRows.has(m.id))
      messageActions(v,group,m,actor,b.name,latest===m.id,() => revealPost(v,m.id));
    body.child(group);
  }
  if (!v.page) {
    const here = (c) => c && (c.id === v.cid || (v.room && c.room === v.room.id) ||
    (!v.room && c.kind === "worker" && c.parent === v.cid && !c.closed));
    for (const stream of d.streams || []) {
      const c = d.chats.find((c) => c.id === stream.chat);
      if (!here(c)) continue;

      const b = d.bots.find((b) => b.id === c.bot);
      body.child(
        col(4)
          .flex_none()
          .child(
            row()
              .child(avatar(b, 22))
              .child(small(b.name + "　·　応答中", t.accent)),
          )
          .child(div().text_size(size).child(stream.body)),
      );
    }
  }
  // ScrollHandle reveals a direct child, excluding the container's padding.
  // An end marker keeps the end test true when the next streamed row arrives.
  if (messages.length) body.child(div().flex_none().h(1));
  return body;
}

function restartDock(v, body) {
  const rows=restartRows(v), scope=ownerScope(v);
  if (!rows.length || !scope) return;
  const send=(cx,selected,dismiss=false)=>{
    const p=restartRequest(v,scope,selected,dismiss);
    if (!p) return;
    v.request(cx,dismiss?"agentSession.restartResumableDismiss":"agentSession.restartContinue",p,result=>{
      if (!scope.current()) return;
      if (result.skipped?.length) v.error="再開する会話が変わりました。最新の状態を確認してください。";
      else if (result.continued?.some(o=>o.outcome==="unconfirmed"))
        v.error="続行の受領を確認できません。最新の応答を確認してください。";
    });
  };
  const ready=rows.filter(r=>!r.outcome && !r.exitUnproven && !r.waitingForUser);
  const header=row(4).flex_wrap().child(button("restart-open","中断した会話　"+rows.length+"件",()=>{
    v.restartOpen=!v.restartOpen;
    v.restartPage=0;
  },"raised"));
  if (ready.length>1) header.child(button("restart-all","続行できる "+ready.length+"件を再開",cx=>send(cx,ready)));
  body.child(header);
  const here=rows.find(r=>r.sessionId===v.cid);
  const page=Math.min(v.restartPage||0,Math.floor((rows.length-1)/3));
  const visible=v.restartOpen?rows.slice(page*3,page*3+3):here?[here]:[];
  for (const r of visible) {
    const bot=v.data.bots.find(b=>b.id===r.botId);
    const line=row(4).child(button("restart-view-"+r.marker,bot.name+" · "+r.title,cx=>{
      if (scope.current()) v.select(cx,r.sessionId);
    }).tooltip(r.latestPrompt||r.title));
    if (r.retryable!==false) line.child(button("restart-continue-"+r.marker,r.outcome?"再試行":"続行",cx=>send(cx,[r]),"primary"));
    line.child(button("restart-dismiss-"+r.marker,"候補から外す",cx=>send(cx,[r],true)));
    body.child(line);
    if (r.exitUnproven) body.child(small("前の処理の終了は未確認です。作業結果を確認してから続行してください。",theme().blocked));
    if (r.waitingForUser) body.child(small("中断時に回答待ちでした。"));
    if (r.background) body.child(small("返事の後に裏で続けていた作業が、終わる前に止まりました。"));
    if (r.reason) body.child(small(r.reason,theme().blocked).truncate());
  }
  if (v.restartOpen && rows.length>3)
    body.child(button("restart-page","次の候補",(cx)=>{v.restartPage=(page+1)%Math.ceil(rows.length/3);}));
}

function approvalDock(v, container) {
  const d = v.data;
  const here = (c) => c && (c.id === v.cid || (v.room && c.room === v.room.id) ||
    (!v.room && c.kind === "worker" && c.parent === v.cid && !c.closed &&
      d.dispatches?.some((r) => r.worker === c.id && r.parent === v.cid && r.item === c.item && !r.ended)));
  const body = col(4)
    .id("approval-dock")
    .px(14)
    .pb(5)
    .flex_none()
    .max_h(Math.max(100, Math.round(v.height * 0.42)))
    .overflow_y_scroll();
  let requests=d.approvals || [];
  if (v.room) {
    const scope=groupTurnScope(v);
    if (v.promptScope!==scope || v.promptLinked!==v.cid) {
      v.promptScope=scope;
      v.promptLinked=v.cid;
      v.promptSeat=null;
    }
    const {waiting,current}=groupPromptChoice(d,v.room,v.promptSeat,v.promptLinked);
    requests=current ? [current] : [];
    if (waiting.length>1) {
      const chooser=row(4).flex_wrap();
      for (const request of waiting) {
        const chat=d.chats.find(c=>c.id===request.chat);
        const bot=d.bots.find(b=>b.id===chat.bot);
        chooser.child(button("choose-prompt-"+request.id,(bot?.name||"担当")+" · 対応待ち",()=>{
          v.promptSeat=request.chat;
        },request===current?"selected":"quiet"));
      }
      body.child(chooser);
    }
  }
  if (requests.some((a) => here(d.chats.find((c) => c.id === a.chat)))) {
    for (const a of requests) {
      const c = d.chats.find((c) => c.id === a.chat);
      if (!here(c)) continue;

      const b = d.bots.find((b) => b.id === c.bot);
      const owner = c.kind === "worker" ? b.name + "　›　" + c.title : b.name;
      const assignment = c.kind === "worker" && d.dispatches?.find((row) =>
        row.worker === c.id && row.parent === c.parent && row.item === c.item && !row.ended);
      const expected = c.kind === "worker" ? { ...workerOrigin(v), expectedChat: a.chat,
        expectedParent: c.parent, expectedCreated: a.created, expectedMessage: a.message,
        dispatch: assignment?.id } : v.room ? {...groupOrigin(v), groupApproval:{
          room:v.room.id,revision:v.room.revision,chat:c.id,message:a.message,created:a.created}} :
          { ...profileOrigin(v), expectedChat:a.chat, expectedMessage:a.message, expectedCreated:a.created };
      if (c.kind === "worker" && c.id !== v.cid && !a.questions)
        body.child(row(4).child(button("view-worker-" + a.id, "Worker を開く", (cx) => v.select(cx, c.id))));
      if (a.questions && c.kind==="worker" && c.id!==v.cid) {
        const target=workerQuestionTarget(v,a,c,assignment);
        body.child(card().child(title(owner+"　担当からの質問")).child(button("view-worker-"+a.id,"Worker を開いて回答",cx=>{
          if (target()) v.select(cx,c.id);
        })));
        continue;
      }
      if (a.questions && v.prompts[a.id]) {
        const questions = JSON.parse(a.questions),
          inputs = v.prompts[a.id];
        const held = v.room && v.groupAnswers.holds(groupTurnScope(v), a);
        const scope=ownerScope(v);
        const structured=!v.room && scope && questions.every(q=>q.id && (!q.options || q.options.every(o=>o.id)));
        const choices=structured && promptForm(v,a,questions,inputs);
        const current=()=>scope?.current() && inputs===v.prompts[a.id] && v.cid===a.chat && !v.busy;
        const answer = (cx, allow) => {
          if (!v.room && (v.bot?.shareViewer || v.prompts[a.id]!==inputs || v.cid!==a.chat ||
              !expected.expectedEnvironment || v.offline || !v.active)) return;
          if (!v.room && !current()) return;
          const answers = allow ? structured ? promptAnswers(choices,questions,inputs) : inputs.map((i) => i.value()) : undefined;
          if (v.room) v.answerGroupQuestion(cx, a, allow, answers);
          else v.request(cx, "approval.answer", { ...expected, expectedRevision:1, kind:"question", id: a.id, allow, answers });
        };
        const form = card().child(title(owner + "　担当からの質問"));
        if (a.asyncQuestion) form.child(small("回答はこのグループの全員に表示されます。"));
        for (const [index, q] of questions.entries()) {
          form.child(div().child(q.question));
          if (q.options)
            form.child(
              row()
                .flex_wrap()
                .children(
                  q.options.map((opt, k) =>
                    button(
                      "answer-" + a.id + "-" + index + "-" + k,
                      opt.label,
                      () => {
                        if (structured) {
                          if (current()) chooseOption(choices[index],q,opt);
                          return;
                        }
                        const input = inputs[index];
                        if (q.multiSelect) {
                          const prior = input.value().split(", ").filter(Boolean);
                          input.set_value(
                            (prior.includes(opt.label)
                              ? prior.filter((x) => x !== opt.label)
                              : prior.concat(opt.label)
                            ).join(", "),
                          );
                        } else input.set_value(opt.label);
                      },
                      structured && choices[index].optionIds.includes(opt.id) ? "selected" : "raised",
                    ).tooltip(opt.description || ""),
                  ),
                ),
            );
          if (!structured || q.freeTextQuestionId) form.child(field(inputs[index]));
          if (structured && q.freeTextQuestionId && !q.freeTextInput?.typedValue && !v.host.machine) {
            const item=choices[index];
            if (item.attachments.length<10) form.child(button("prompt-file-"+a.id+"-"+index,"＋ 添付",cx=>{
              if (!current()) return;
              cx.spawn(async c=>{
                try {
                  const files=await pickFiles({multiple:true,prompt:"質問に添付"});
                  if (!files || !current()) return;
                  const paths=[...new Set([...item.attachments,...files.map(f=>hostPath(f,v.host))])];
                  if (paths.length>10) throw Error("1問に添付できるファイルは10件までです。");
                  item.attachments=paths;
                } catch(error) {if (current()) v.error=String(error);}
                if (current()) c.notify();
              });
            }));
            for (const [k,path] of item.attachments.entries())
              form.child(button("prompt-remove-"+a.id+"-"+index+"-"+k,"× "+path,()=>{
                if (current()) item.attachments=item.attachments.filter(f=>f!==path);
              }).tooltip("添付を取り消す"));
          }
        }
        body.child(
          form.child(
            held ? small("回答を送信中") : row()
              .flex_wrap()
              .when(!!a.asyncQuestion,el=>el.child(
                button("skip-"+a.id,"スキップ",cx=>{
                  if (!v.room || !v.active || v.offline || !v.data.groupQuestions?.includes(a) ||
                      !expected.expectedRoot || !expected.expectedEnvironment) return;
                  v.request(cx,"agentSession.skipAsyncQuestions",{...expected,sessionId:a.chat,itemId:a.id,promptKey:a.id,message:a.message});
                }),
              ))
              .when(!a.asyncQuestion,el=>el.child(
                button("deny-" + a.id, "見送る", (cx) => answer(cx, false)),
              ))
              .child(fill())
              .child(
                button(
                  "answer-" + a.id,
                  "回答を送る",
                  (cx) => answer(cx, true),
                  "primary",
                ),
              ),
          ),
        );
        continue;
      }
      let command = "", permissionDetail = "";
      const prefix = "item/commandExecution/requestApproval\n";
      if (a.description.startsWith(prefix)) {
        try {
          const data = JSON.parse(a.description.slice(prefix.length));
          if (typeof data.command === "string" && data.command.trim()) command = data.command;
          if (data.additionalPermissions || data.networkApprovalContext) {
            permissionDetail = JSON.stringify({
              additionalPermissions: data.additionalPermissions,
              networkApprovalContext: data.networkApprovalContext,
            }, null, 2);
          }
        } catch {}
      }
      if (!v.room && v.foldedRequest === a.id) {
        body.child(button("expand-request-" + a.id, "操作の許可　" + owner + "　▴", () => {
          v.foldedRequest = null;
        }, "raised"));
        continue;
      }
      const heading = row(4).child(icon("shield", 14))
        .child(clip(owner + (command ? "　コマンドを実行しますか？" : "　操作の許可")).font_semibold());
      if (!v.room)
        heading.child(button("fold-request-" + a.id, "⌄", () => {
          v.foldedRequest = a.id;
        }).py(1).tooltip("承認を保留して入力欄に戻る"));
      const request = card().child(heading);
      if (permissionDetail) request.child(small("追加権限の要求", theme().blocked)).child(div().child(permissionDetail));
      request.child(approvalText(v, a, command));
      const long = command && (command.split(/\r?\n/).length > 3 || Array.from(command).length > 180);
      const scope=ownerScope(v);
      const answer = (cx, params) => {
        if (!v.room && (!scope?.current() || !v.data.approvals.includes(a))) return;
        v.request(cx,"approval.answer",{...expected,...(!v.room?{expectedRevision:1,kind:"approval"}:{}),id:a.id,...params});
      };
      const alternative = !v.room && v.cid === a.chat && v.alternatives?.get(a.id);
      const actions = row(4).flex_wrap();
      if (alternative) request.child(field(alternative));
      if (!v.room) actions.child(fill());
      if (a.personOnly) {
        request.child(small("操作の全文を安全に表示できません。拒否して依頼を見直してください。", theme().blocked));
        actions.child(button("deny-" + a.id, "拒否", (cx) => answer(cx, { allow: false })));
      } else if (alternative && alternative.value().trim()) {
        actions.child(button("cancel-answer-" + a.id, "キャンセル", () => alternative.set_value("")));
        actions.child(button("deny-send-" + a.id, "拒否して送信", (cx) =>
          answer(cx, denial(c,a,alternative.value())), "primary"));
      } else {
        const allow = button("allow-" + a.id, "許可する", (cx) => answer(cx, { allow: true }), "primary");
        const deny = button("deny-" + a.id, "拒否", (cx) => answer(cx, { allow: false }));
        const more = () => button("approval-more-" + a.id, v.showApproval === a.id ? "詳細 ▴" : "詳細 ▾", () => {
          v.showApproval = v.showApproval === a.id ? null : a.id;
        });
        if (long && !v.room) actions.child(more());
        actions.child(v.room ? allow : deny);
        if (a.session_option) {
          actions.child(button("permit-session-" + a.id, "このセッションで許可", (cx) =>
            answer(cx, { allow: true, forSession: true }), "raised")
            .tooltip("このセッション中に限り、提示された操作を許可します"));
        }
        actions.child(v.room ? deny : allow);
        if (long && v.room) actions.child(more());
      }
      body.child(request.child(actions));
    }
    container.child(body);
  }
}

export function newChat(v, anchored = false) {
  const t = theme();
  const frame = col().flex_1().items_center().justify_center().p(10).bg(t.background);
  if (!v.chatExtra) {
    const sheet = col(4)
      .when(anchored, (el) => el.w(Math.min(316, Math.max(232, v.width - 16))))
      .when(!anchored, (el) => el.w_full().max_w(325))
      .max_h(Math.max(166, v.height - 24))
      .bg(t.surface)
      .rounded(12)
      .p(9)
      .border_1()
      .border_color(t.border)
      .shadow_lg();
    sheet.child(
      row(3)
        .child(field(v.inputs.chatAgentSearch).flex_1())
        .child(button("abort", "×", () => v.dismiss())),
    );
    const q = v.inputs.chatAgentSearch.value().trim().toLowerCase();
    if (!q) sheet.child(line()).child(small(v.bot.name + " · サイドチャット").px(8).pt(6));
    const choice = tabChoices(v, sheet, q);
    const list = col(1)
      .id("agents-for-chat")
      .track_focus(v.agentListFocus).tab_stop(true).tab_index(0)
      .on_key_down((e,c) => {
        if (e.is_held || e.modifiers.control || e.modifiers.platform || e.modifiers.alt || e.modifiers.shift ||
            !e.key_char?.trim() || Array.from(e.key_char).length !== 1) return;
        v.inputs.chatAgentSearch.set_value(v.inputs.chatAgentSearch.value()+e.key_char);
        v.inputs.chatAgentSearch.focus();
        c.stop_propagation();
        c.notify();
      })
      .overflow_y_scrollbar()
      .max_h(286)
      .track_scroll(v.tabSearchScroll);
    const matches = q
      ? v.data.chats.filter((c) => c.bot === v.bot.id && !c.room && c.title.toLowerCase().includes(q))
      : [];
    for (const chat of matches)
      list.child(
        choice(
          "find-" + chat.id,
          row()
            .flex_1()
            .child(icon("chats", 14))
            .child(clip(chat.title))
            .child(small(chat.closed ? "履歴" : "開く")),
          (c) => v.select(c, chat.id),
        ),
      );
    const choices = v.agentOptions || [];
    const own = choices.find((a) => a.agent === v.bot.agent);
    const runnable = choices.filter((a) => a.installed);
    const available = own?.installed
      ? [own, ...runnable.filter((a) => a !== own)]
      : runnable.length ? runnable : own ? [own] : [];
    const entries = q ? available.filter((a) =>
      (agentName(a.agent) + " " + a.agent).toLowerCase().includes(q)
    ) : available;
    if (!v.agentOptions) list.child(small("Agent を確認中…").p(8));
    else if (!entries.length && !matches.length)
      list.child(small(q ? "該当する会話や Agent がありません。" : "利用可能な Agent がありません。実行先に導入し、Agent 設定を確認してください。").p(8));
    for (const a of entries) {
      const name = a.agent === "claude" ? "Claude Code" : agentName(a.agent);
      const info = row().flex_1().child(agentIcon(a.agent)).child(clip(q ? name + " · " + v.bot.name : name));
      if (!a.installed) info.child(small("未検出"));
      list.child(
        choice(
          "create-chat-" + a.agent,
          info,
          (cx) => {
            if (!a.installed || v.busy) return;
            startSideChat(v, cx, a.agent);
          },
          !!a.installed,
        )
          .opacity(a.installed ? 1 : 0.56)
          .tooltip(a.path || "実行環境で未検出"),
      );
    }
    const home = v.chat, origin = profileOrigin(v);
    if (!q && home?.kind === "home" && home.latest && origin && !v.bot.paused && !v.bot.shareViewer && !v.offline) {
      const params = { chat:home.id, botId:v.bot.id, continueHome:true,
        expectedLast:home.latest, expectedRevision:v.bot.revision, ...origin };
      list.child(choice("continue-home", "新しいタブで継続", () => {
        if (v.cid !== home.id || v.busy || v.offline) return;
        v.confirm = {
          message:"直近の返答までの履歴を引き継ぎ、新しいタブをホームにしますか？ 元のホームは履歴に残ります。",
          yes:"継続する",
          save:(cx) => {
            if (v.cid === home.id && !v.offline) v.requestOpenChat(cx,"bots.chats.adoptContinuedHome",params);
          },
        };
      }));
    }
    sheet
      .child(list)
      .child(line())
      .when(!v.tabs && !q, (el) => el.child(button("start-task","タスクから開始…",() => openTask(v))))
      .child(
        button("extended", "モデル・名前・作業場所を指定…", () => {
          v.chatExtra = true;
          v.editorFocus.focus();
        }),
      )
      .child(
        button("settings-chat", row().child(icon("gear")).child("Agent 設定…"), (cx) =>
          v.loadEditor(cx, "agent"),
        ),
      );
    return anchored
      ? sheet.id("chat-picker").on_mouse_down_out((e, c) => {
          if (e.button === "left") {
            v.dismiss();
            c.stop_propagation();
            c.notify();
          }
        })
      : frame.child(sheet);
  }
  const wrapper = col()
    .w_full()
    .max_w(500)
    .max_h(Math.max(220, v.height - 32))
    .h(532)
    .bg(t.surface)
    .rounded(12)
    .border_1()
    .border_color(t.border)
    .overflow_hidden();
  const body = scroll("new-chat")
    .p(16)
    .child(title("新しい会話"))
    .child(form("名前（任意）", v.inputs.title));
  if (v.bot) {
    const chosen = v.nextAgent || v.bot.agent;
    body.child(small("Agent")).child(modelPicker(v, "chatModel", chosen === v.bot.agent ? v.bot.model : ""));
    body.child(small("作業場所"));
    body.child(
      button(
        "own-home",
        "専用ホーム",
        () => {
          v.takeFolder = "";
          v.takeFrom = null;
          v.takeSpace = "";
          v.takeHome = false;
        },
        v.takeFolder ? "quiet" : "selected",
      ),
    );
    for (const sp of spaces().filter((s) => v.matchesSpace(s) && s.folder))
      body.child(
        button(
          "take-" + sp.id,
          clip(sp.name + "　·　" + sp.folder),
          () => {
            v.takeFolder = sp.folder;
            v.takeOrigin=profileOrigin(v);
            v.takeSpace = v.host.machine ? sp.id.slice(v.host.machine.length + 1) : sp.id;
            v.takeFrom = v.data.workspaces?.find(
              (w) => w.folder === sp.folder || v.spaceId(w.space) === sp.id,
            );
            v.confirmTransfer = false;
          },
          v.spaceId(v.takeSpace) === sp.id && v.takeFolder === sp.folder ? "selected" : "quiet",
        ),
      );
    if (v.takeFolder)
      body
        .child(small("このスペースの担当になります。元の端末やファイルはそのまま使えます。"))
        .when(!!v.takeFrom, (el) =>
          el
            .child(
              button(
                "take-transfer",
                (v.confirmTransfer ? "☑ " : "☐ ") +
                  (v.data.bots.find((b) => b.id === v.takeFrom?.bot)?.name || "前の担当") +
                  " から担当を移す",
                () => {
                  v.confirmTransfer = !v.confirmTransfer;
                },
              ),
            )
            .child(small("前の担当の会話は履歴に残ります。未完了の仕事がある間は移せません。")),
        )
        .child(form("引き継ぐ内容", v.inputs.takeover))
        .child(
          button("take-home", v.takeHome ? "☑ ホームで引き継ぐ" : "☐ ホームで引き継ぐ", () => {
            v.takeHome = !v.takeHome;
          }),
        )
        .child(small(v.takeHome ? "ホームに作業場所と依頼文を送ります。" : "新しい会話で作業を開始します。"));
  }
  body.child(
    row()
      .child(
        button("return", "戻る", () => {
          v.chatExtra = false;
        }),
      )
      .child(fill())
      .child(
        button(
          "start",
          v.takeFolder ? "作業を引き継ぐ" : "作成",
          (cx) => {
            const facts=v.takeFolder ? transferFacts(v,v.takeSpace,v.takeFolder) : null;
            if (v.takeFolder && (!facts || !v.takeOrigin ||
                JSON.stringify(v.takeOrigin)!==JSON.stringify(profileOrigin(v)))) {
              v.error="実行先または作業場所が変わりました。選び直してください。";
              return;
            }
            if (v.takeFolder && v.takeFrom?.bot===v.bot?.id) {
              v.error="すでに担当しています。";
              return;
            }
            if (v.takeFolder && v.takeFrom && !v.confirmTransfer) {
              v.error = "担当の移動を確認してください";
              return;
            }
            v.requestOpenChat(
              cx,
              v.takeFolder ? "chat.take" : "chat.new",
              {
                bot: v.bot?.id,
                title: v.inputs.title.value().trim() || agentName(v.nextAgent || v.bot.agent) + " Chat",
                ...(facts ? {...v.takeOrigin,takeOver:facts} : {}),
                folder: v.takeFolder,
                space: v.takeFolder ? v.takeSpace : undefined,
                from: v.takeFrom?.chat,
                fromStamp: v.takeFrom?.created,
                body: v.inputs.takeover.value(),
                home: !!v.takeHome,
                agent: v.nextAgent || undefined,
                model: v.inputs.chatModel.value().trim() || (v.chatProviderDefault ? "" : undefined),
                effort: v.chatEffortChosen ? v.chatEffort : undefined,
                inheritLaunch: !v.chatProviderDefault,
              },
            );
          },
          "primary",
        ),
      ),
  );
  return frame.child(wrapper.child(body));
}

function chatTabs(v, head) {
  const t = theme(),
    current = v.chat;
  const styles = tabStyles(v);
  const chats = orderedTabs(v, styles);
  const tabs = row(3).id("bot-chat-tabs").min_w(0).overflow_x_scroll();
  for (const ch of chats) {
    const active = ch.id === current.id;
    const style = styles[ch.id] || {};
    const name = ch.kind === "home" ? "ホーム" : (style.pin ? "⚑ " : "") + ch.title;
    const tab = row(0)
      .flex_none()
      .rounded(7)
      .when(active, (e) => e.bg(t.selected));
    if (style.color) tab.border_b_2().border_color(style.color);
    tab.child(
      button(
        "to-chat-" + ch.id,
        row(5)
          .child(avatar(v.bot, 16))
          .child(
            clip(name)
              .max_w(128)
              .when(active, (e) => e.font_semibold()),
          )
          .when(!active && !!ch.unread, (e) => e.child(small("●", t.accent))),
        (cx) => {
          if (active) {
            v.cancelSidebarOpen();
            if (ch.kind === "home") v.revisitHome(cx);
          } else v.switchChat(cx, (c) => v.select(c, ch.id));
        },
      )
        .py(4)
        .tooltip(ch.kind === "home" ? v.bot.name + " のホームチャット" : name),
    );
    if (ch.kind === "chat" && !ch.closed && !style.pin)
      tab.child(button("close-tab-" + ch.id, "×", (cx) => closeTab(v,cx,ch.id))
        .px(5).py(3).tooltip("タブを閉じる（作業は続きます）"));
    tabs.child(tabActions(v,tab,ch,chats,style));
  }
  const add = button("add-tab", "＋", (c) => v.switchChat(c, () => v.beginChat())).tooltip("新しいチャット");
  const picker = Popup.new("add-chat-popup", add).anchor("top_left");
  if (v.mode === "chat" && !v.chatExtra) picker.content(newChat(v, true));
  head.child(tabs).child(picker).child(fill());
}

function botBanners(v, shell, body) {
  const { bot, chat, rpc } = v;
  if (v.room || chat.room || chat.id !== v.cid || chat.bot !== bot.id || bot.archived) return;
  const scope = chatScope(v), cid = chat.id;
  const samePage = () => scope && !v.closed && v.active && v.rpc === rpc && v.cid === cid &&
    v.chat?.id === cid && !v.chat.room && !v.bot?.shareViewer && chatScope(v) === scope;

  // The pause belongs to the bot, including when the selected history is closed.
  if (bot.paused) {
    const t = theme(), owner = ownerScope(v), { id, revision, name } = bot;
    const current = () => samePage() && owner?.current() && v.bot.paused &&
      revision != null && v.bot.revision === revision && !v.controlQueue?.saving;
    const banner = row(10).id("bot-paused-banner").flex_none().px(12).py(6)
      .bg(t.raised).border_b_1().border_color(t.blocked)
      .child(icon("pause", 16).text_color(t.blocked))
      .child(small("一時停止中です。再開するまで実行しません。", t.foreground).flex_1().min_w(0));
    if (!bot.shareViewer) {
      const resume = (cx) => {
        if (v.busy || !current()) return;
        const target = hostName(v.host) + " · " + name;
        v.busy = true;
        cx.spawn(async (c) => {
          try {
            if (!current()) return;
            const result = await rpc.call("bot.controls", {
              ...owner.where, bot:id, revision, updates:{ paused:false },
            });
            if (result?.bot !== id) throw Error("再開したボットを確認できません。");
            // These are delivery and publication failures after the setting was committed.
            const details = [];
            if (result.errors?.length) details.push("保留中の依頼を配信できませんでした。", ...result.errors);
            if (result.warnings?.length) details.push(...result.warnings);
            if (details.length) notify({
              title:target + " の再開設定を保存しました", body:details.join("\n"), level:"warning",
            });
          } catch (error) {
            notify({ title:target + " を再開できませんでした", body:String(error), level:"error" });
          } finally {
            v.busy = false;
            if (!v.closed && v.rpc === rpc && chatScope(v) === scope) v.reload(c);
            c.notify();
          }
        });
      };
      const control = !v.busy && current() ? button("resume-home", "再開", resume)
        : row().id("resume-home").px(8).rounded(7).flex_none().opacity(0.4).cursor_not_allowed().child("再開");
      banner.child(control.py(4).border_1().border_color(t.border));
    }
    shell.child(banner);
  }
  if (!scope || chat.kind !== "home" || chat.closed || v.chatWidth <= 264) return;
  const text = row(5).child(avatar(bot,20)).child(clip(bot.name).max_w(200));
  const home = () => samePage() && v.chat.kind === "home" && !v.chat.closed;
  const banner = bot.shareViewer ? text : button("home-banner", text, (cx) => {
    if (!home()) return;
    v.switchChat(cx, () => {
      if (!home()) return;
      setPanelClosed(v,false);
      v.sideTab = "home";
      v.panel = 2;
      v.item = null;
      v.rememberItem(null);
    });
  }, "raised");
  body.child(row(0).flex_none().h(40).pt(8).justify_center().child(banner.h(32)));
}

export function conversation(v) {
  const t = theme(),
    b = v.bot,
    ch = v.chat,
    i = v.inputs;
  if (!ch && v.cid && v.pendingSidebarVisit?.id === v.cid)
    return col(0).flex_1().items_center().justify_center().child(small("会話を読み込み中…"));
  if (!b || !ch)
    return col(14)
      .flex_1()
      .items_center()
      .justify_center()
      .child(title("Bots"))
      .child(
        v.data?.features?.bots === false
          ? button("open-bots-settings", "Bots 設定を開く", () => {
              openOverlay({ kind: "dialog", mod: "bots", width: 760, height: 620,
                props: { initialHost: v.host.key, section: "bots" } });
            }, "raised")
          : button("start-first", "＋ 新規ボット", () => v.edit(null), "primary"),
      );
  const term = termFor(ch, v.terms);
  const current = appearance(v);
  const limit = chatLimit(current);
  v.chatWidth = Math.min(v.middle, v.conversationWidth || v.middle, limit || Infinity);
  const shell = col(0).id("conversation").flex_1().min_w(0).bg(t.surface).on_size_change(({ width, height }, c) => {
    if (width > 0 && (v.conversationWidth !== width || v.conversationHeight !== height)) {
      v.conversationHeight = height;
      v.conversationWidth = width;
      c.notify();
    }
  });
  const head = bar();
  if (!v.room && ["home", "chat"].includes(ch.kind)) chatTabs(v, head);
  else if (v.room) threadTabs(v, head);
  else head.child(clip(ch.title).font_semibold());
  if (term && !v.room)
    head.child(button("peek", "端末", () => run("terminal.peek", { terminal: term.remote || term.address })));
  const deliveryQueue=queueFor(v);
  if (deliveryQueue?.stopping) head.child(small("中断を確認中…"));
  else if (deliveryQueue?.interruptState==="rejected") head.child(small("中断が拒否されました",t.blocked).tooltip(deliveryQueue.interruptRefusal?.detail || "応答を続けます"));
  else if (deliveryQueue?.interruptible && selection(v) && !v.editQueue && !v.busy && !v.compose?.pending)
    head.child(button("interrupt-turn","応答だけ中断",c=>performQueue(v,c,deliveryQueue,"interrupt"))
      .tooltip("現在の応答だけを中断し、端末と送信待ちは残します"));
  if (!v.room && (term || ch.running || ch.queued))
    head.child(
      button("stop", "停止", (cx) => {
        if (ch.id!==v.cid) return;
        if (ch.kind==="worker") return confirmChatWorkerStop(v,cx);
        if (queueFor(v)) return stopRunning(v,cx);
        const origin=selection(v);
        if (!origin) { v.error="実行先と会話を確認してください。"; return; }
        const runningMessage=v.data.messages?.find((m)=>m.chat===v.cid && m.delivery==="running")?.id;
        v.confirmAction(cx,"stop",{...origin,runningMessage},"この端末を停止し、保留中の依頼を取り消しますか？");
      }),
    );
  if (v.room && v.narrow)
    head.child(button("room-edit", icon("edit"), () => v.beginGroup("room.update")).tooltip("グループ設定…"));
  if (!v.room && ch.kind !== "home")
    head.child(
      button("rename", "名前", () => {
        i.rename.set_value(ch.title);
        v.renaming = !v.renaming;
      }),
    );
  const historyAction = historyRequest(v,ch);
  if (historyAction)
    head.child(button("close", ch.closed ? "再開" : "閉じる", (cx) => {
      if (v.offline || v.busy || v.cid !== ch.id || v.chat?.closed !== ch.closed ||
          v.host.key !== historyAction.host || v.rpc !== historyAction.rpc) return;
      v.request(cx,historyAction.method,historyAction.params);
    }));
  if (v.narrow && !v.room && ch.kind === "home")
    head.child(button("connectors", "連携", (cx) => openConnectors(v, cx, b.id)));
  if (v.narrow && !v.room) head.child(button("settings", "設定", (cx) => v.loadEditor(cx)));
  if (!v.room && !v.narrow && !v.tabs)
    head.child(button("toggle-home-panel", panelClosed(v) ? "◧" : "◨", () => setPanelClosed(v,!panelClosed(v)))
      .px(4).tooltip("右パネルを開閉"));
  if (!v.room && props()?.pane && !ch.closed) {
    const direction = v.conversationWidth >= v.conversationHeight ? "right" : "down";
    head.child(button("split-chat", direction === "right" ? "◫" : "⊟", () => splitChat(v,direction))
      .px(4).tooltip(direction === "right" ? "右に分割" : "下に分割"));
  }
  head.child(appearanceMenu(v, current));
  const body = col(0).w_full().flex_1().min_h(0);
  const pending = (v.data.pending || []).filter(
    (m) => m.source === v.cid || (v.room && v.data.chats.find((c) => c.id === m.source)?.room === v.room.id),
  );
  const posting = !!v.room && v.pendingGroupPost === v.room.id;
  if (limit) body.max_w(limit);
  shell.child(head);
  botBanners(v, shell, body);
  const finish = () => shell.child(col(0).flex_1().items_center().child(body));
  const fork = v.branchNotices?.get(v.cid);
  if (fork && fork.scope === v.sidebarScope) {
    const target = v.cid;
    body.child(row(5).px(14)
      .child(small("次の Run の質問と報告は元の会話に届きます。").flex_1().min_w(0))
      .child(button("fork-source", "元の会話を開く", (cx) => v.select(cx, fork.source)))
      .child(button("fork-notice-close", "×", () => v.branchNotices.delete(target)).tooltip("案内を閉じる")));
    const choices = row(4).id("fork-runs").px(14).flex_none().overflow_x_scroll();
    for (const id of fork.runs)
      choices.child(button("fork-run-" + id, "Run #" + id + " を引き継ぐ",
        (cx) => confirmForkRun(v, cx, fork, target, id)));
    body.child(choices);
  }
  if (ch.kind === "worker" && !v.offline) workerRetention(v, body);
  const task = ch.kind === "chat" && ch.cwd !== b.home
    ? v.data.projects?.find((p) => p.tasks?.some((t) => t.path === ch.cwd))
    : null;
  const branch = task?.tasks.find((t) => t.path === ch.cwd)?.branch;
  if (ch.kind === "chat" && ch.cwd !== b.home && (!task || ch.closed))
    body.child(
      row()
        .px(10)
        .child(clip(ch.cwd).tooltip(ch.cwd))
        .when(!!ch.closed, (e) =>
          e.child(
            button("forget-work", "引継ぎを解除", (cx) =>
              v.confirmAction(
                cx,
                "chat.forget",
                { chat: ch.id },
                "作業場所との関連を解除しますか？ ファイルと履歴は残ります。",
              ),
            ),
          ),
        ),
    );
  if (v.renaming)
    body.child(
      row()
        .child(field(i.rename).flex_1())
        .child(
          button("save-name", "保存", (cx) =>
            v.request(cx, "chat.rename", { chat: ch.id, bot:b.id, ...profileOrigin(v), title: i.rename.value() }, () => {
              v.renaming = false;
            }),
          ),
        ),
    );
  if (ch.kind === "worker" || (task && !ch.closed)) {
    const space = spaces().find((s) => v.matchesSpace(s) && s.folder === ch.cwd);
    body.child(
      row()
        .px(10)
        .child(
          task
            ? clip(task.name + " / " + branch).tooltip(ch.cwd)
            : button("parent", "親の会話", (cx) => v.select(cx, ch.parent, ch.item)),
        )
        .child(
          button(
            "worktree",
            "作業場所を開く",
            () =>
              !v.host.primary && !v.host.machine
                ? (v.error = "この作業場所は " + v.host.name + " で開いてください。")
                : space
                  ? run("space.select", { id: space.id })
                  : run("space.new", { name: ch.title, folder: ch.cwd, machine: v.host.machine || "" }),
            "raised",
          ).tooltip(ch.cwd),
        )
        .child(button("copy-path", "コピー", (cx) => cx.write_to_clipboard(ch.cwd))),
    );
  }
  if (v.room) {
    if (v.data.messages?.length || pending.length || posting) body.child(
      row(5)
        .h(38)
        .flex_none()
        .justify_center()
        .child(groupFace(groupMembers(v), 24))
        .child(small(groupRoomLabel(v.room), t.foreground).font_semibold().truncate()),
    );
    const seats = v.data.chats.filter(
      (c) => !c.closed && c.room === v.room.id && v.data.bots.some((b) => b.id === c.bot && !b.archived),
    );
    const scope=groupOrigin(v);
    const stop=scope && {...scope,room:v.room.id,revision:v.room.revision};
    if (stop && (seats.some((s) => s.running || s.queued || termFor(s, v.terms)) ||
        v.data.messages?.some((m) => m.remoteAsks?.some(pendingPeer))))
      body.child(
        button("room-stop", "全員停止", (cx) =>
          v.confirmAction(
            cx,
            "room.stop",
            stop,
            "このグループの実行と保留中の依頼を停止しますか？",
          ),
        ),
      );
    for (const seat of seats) {
      const b = v.data.bots.find((b) => b.id === seat.bot),
        term = termFor(seat, v.terms);
      if (!seat.queued && !seat.running && !b.paused && !term) continue;
      const line = row()
        .px(12)
        .child(
          small(
            b.name +
              "  ·  " +
              (b.paused ? "一時停止中" : seat.running ? "実行中" : seat.queued ? "送信待ち" : "受付中"),
          ),
        );
      if (term)
        line.child(
          button("peek-" + b.id, "端末", () =>
            run("terminal.peek", { terminal: term.remote || term.address }),
          ),
        );
      if (stop && (term || seat.running || seat.queued))
        line.child(
          button("stop-" + b.id, "停止", (cx) =>
            v.confirmAction(
              cx,
              "room.stop",
              { ...stop, bot: seat.bot, sessionId:seat.id },
              b.name + " のこの会話の実行と保留中の依頼を取り消しますか？",
            ),
          ),
        );
      if (stop && seat.resumeMessage && (seat.queued || (!term && seat.running)))
        line.child(button("wake-" + b.id, "再開", (cx) => v.request(cx, "wake",
          { ...stop, chat:seat.id,bot:seat.bot,message:seat.resumeMessage })));
      body.child(line);
    }
  }
  if (!v.reader && v.page > 0)
    body.child(
      button("latest", "最新の会話へ", (cx) => {
        v.page = 0;
        v.reload(cx);
      }),
    );
  const first = v.data.messages?.[0];
  if (!v.reader && !v.groupHistory && (first?.roomPage ? first.olderThan : v.data.messages?.length >= 40))
    body.child(
      button("older", "以前のメッセージ", (cx) => {
        v.page = first.olderThan || first.id;
        v.reload(cx);
      }),
    );
  if (pending.length)
    body.child(
      small(
        "回答待ち　" +
          pending
            .map(
              (m) =>
                "#" +
                m.root +
                " → " +
                v.data.bots.find((b) => b.id === v.data.chats.find((c) => c.id === m.chat)?.bot)?.name,
            )
            .join("、"),
        t.accent,
      )
        .px(14)
        .truncate(),
    );
  if (!v.room && !Array.isArray(v.data.messages)) {
    body.child(small(v.offline || v.error ? "会話の履歴を取得できません。" : "会話の履歴を読み込んでいます…").p(12));
    if (!v.offline) return finish();
  } else body.child(readerOverlay(v,entries(v, current.size, !!pending.length || posting)));
  if (!v.offline && !v.data.approvals?.some((a) => a.chat === ch.id))
    workerDock(v, body);
  if (v.offline) {
    body.child(
      row(6)
        .px(14)
        .py(4)
        .child(small(hostName(v.host) + " はオフラインです", t.blocked).flex_1().tooltip(v.error || ""))
        .child(button("reconnect", "再接続", (cx) => {
          if (v.rpc.retry) v.rpc.retry();
          else if (v.rpc.session) v.reload(cx);
        }, "raised")),
    );
    if (!Array.isArray(v.data.messages) && !v.room) return finish();
  } else if (v.data.approvals?.length || v.room && v.data.groupQuestions?.length) {
    approvalDock(v, body);
    if (!v.room && !v.bot?.shareViewer && v.data.approvals.some((a) => a.chat === v.cid &&
        (a.questions ? profileOrigin(v) && v.prompts[a.id]?.length : a.id !== v.foldedRequest)))
      return finish();
  }
  if (!v.room) {
    askedDock(v,body);
    restartDock(v,body);
    queueView(v,body);
  }
  if (!v.offline && !v.room && !queueFor(v)?.pause && !queueFor(v)?.limit && (ch.queued && !term || (ch.running && !term && !v.data.separateCore)))
    body.child(button("wake", "保留中の依頼を確認・再開", (cx) => v.request(cx, "wake", { chat: v.cid })));
  if (ch.closed || (b.paused && !v.room)) {
    if (ch.closed) body.child(small("閉じた会話です。").p(12));
    return finish();
  }
  const draft = v.drafts.key;
  const { files, members } = v.drafts.state;
  if (!v.room) goalBanner(v,body);
  const box = card()
    .id("composer")
    .gap(4)
    .on_drop((e, cx) => {
      try {
        acceptFiles(v,cx,draft,e.paths);
      } catch (e) {
        v.error = String(e);
      }
      cx.notify();
    })
    .when(!v.editQueue && !!v.drafts.state.reply, el => {
      const q=v.drafts.state.reply;
      const preview = replyPreview(q.name, q.text).rounded(8).bg(t.raised).px(6);
      if (q.id) {
        const open = (cx, keyboard) => {
          const chat = v.cid, scope = v.sidebarScope, stamp = v.navigationStamp;
          const current = () => !v.closed && v.active && v.cid === chat && v.sidebarScope === scope &&
            v.navigationStamp === stamp && v.drafts.key === draft && v.drafts.state.reply === q;
          revealOrLoadPost(v, cx, q.id, { cx, keyboard, current });
        };
        const status = v.replyTarget?.draft === draft && v.replyTarget.id === q.id ? v.replyTarget.available : undefined;
        const visible = visibleRows(v).messages.some((m) => m.id === q.id);
        if (visible || status === true) preview.child(
          button("reply-source", "↗", (cx) => open(cx, false))
            .track_focus(v.replySourceFocus).tab_index(0).tooltip("元の発言へ")
            .on_key_down((e, c) => {
              if (e.keystroke !== "enter" && e.keystroke !== "space") return;
              open(c, true);
              c.stop_propagation();
              c.notify();
            }),
        );
        else if (status === false) preview.child(small("元の発言を表示できません"));
      }
      return el.child(preview.child(button("cancel-reply","×",()=>v.drafts.update({reply:undefined})).tooltip("返信を取り消す")));
    })
    .when(!!v.editQueue, el => el.child(small("送信待ちを編集")))
    .child(pasteField(v,div(),composerField(v,current.size),(c,text)=>pasteClipboard(v,c,acceptFiles,text)));
  if (!v.editQueue) {
    attachmentRows(v,box);
    for (const [bot,read] of v.compose?.reads || []) if (read.error)
      box.child(button("retry-target-"+bot,"宛先を確認できません　再試行",(c)=>readChats(v,c,bot,true),"warn"));
    suggestions(v,box);
  }
  const foot = row(3);
  let attach;
  if (!v.editQueue) {
    const trigger=button("attach","＋",(c)=>{
      v.composerMore=false;
      v.clipboardMenu=null;
      chooseFiles(v,c,draft);
    }).accessibility_label("ファイルを添付").tooltip("ファイルを添付　右クリックで貼り付けメニュー")
      .on_mouse_down("right",(_,c)=>{
        v.clipboardMenu={draft,stamp:v.navigationStamp};
        c.stop_propagation();
        c.notify();
      });
    const popup=Popup.new("composer-attach",trigger).anchor("bottom_left");
    const menu=v.clipboardMenu;
    if (menu && menu.draft===draft && menu.stamp===v.navigationStamp) {
      popup.content(col(2).id("clipboard-menu").p(5).bg(t.surface).rounded(8).shadow_lg()
        .border_1().border_color(t.border)
        .on_mouse_down_out((_,c)=>{v.clipboardMenu=null;c.notify();})
        .child(button("paste-clipboard","貼り付け",c=>{
          if (menu!==v.clipboardMenu || menu.draft!==v.drafts.key || menu.stamp!==v.navigationStamp) return;
          v.clipboardMenu=null;
          v.composerMore=false;
          pasteClipboard(v,c,acceptFiles);
          c.notify();
        })));
    }
    attach=row(0).child(popup);
  }
  if (v.room) {
    foot.child(attach);
    const bots = groupMembers(v);
    const audience = v.drafts.stale(v.room, bots)
      ? { invalid: true, ids: [] }
      : audienceForDraft(i.message.value(), v.room, bots, v.drafts.state);
    const target = replyLabel(v, bots, audience);
    const width = v.chatWidth;
    const { moveTarget, reserve } = composerLayout(width, !!audience.bot, ch.running || v.busy);
    const targetRow = moveTarget ? row(0) : foot;
    targetRow.child(
      button("reply-to", clip(target + (v.replyPopup ? "  ﹀" : "  ▾")), () => {
        v.replyPopup = v.replyPopup ? "" : "target";
        if (v.replyPopup) v.editorFocus.focus();
      })
        .tooltip(target)
        .px(width < 455 ? 4 : 8)
        .max_w(Math.min(240, Math.max(75, width - reserve))),
    );
    if (moveTarget) box.child(targetRow);
    if (audience.bot) composerOptions(v, foot, audience.bot);
    else foot.child(fill());
  } else if (v.editQueue) {
    foot.child(fill()).child(button("queue-cancel","キャンセル",()=>cancelQueue(v))).child(individualButton(v));
  } else composerOptions(v, foot, null, attach, individualButton(v));
  if (v.room) foot.child(
    button(
      "send",
      v.busy
        ? "処理中…"
        : ch.running
          ? ["codex", "claude"].includes(ch.agent) &&
            (b.follow === "steer" || (b.follow !== "queue" && !v.data.queueFollow))
            ? "実行中に追記"
            : "順番待ちに追加"
          : "↑",
      (cx) => v.send(cx),
      "primary",
    )
      .tooltip(v.offline ? "再接続後に送信できます" : "送信")
      .accessibility_label("送信")
      .when(!ch.running && !v.busy, (el) =>
        el
          .size(32)
          .rounded(16)
          .p(0)
          .justify_center()
          .text_size(17)
          .opacity(!v.offline && (i.message.value().trim() || files.length) ? 1 : 0.44),
      ),
  );
  const composer = col(3).px(14).pb(12).child(box.child(foot));
  if (v.room) {
    composer.child(
      row(4)
        .px(6)
        .flex_none()
        .child(icon("host", 12))
        .child(small(hostName(v.host)))
        .child(icon("folder", 12))
        .child(
          small(v.parentRoom.name)
            .truncate()
            .tooltip(v.parentRoom.home || v.parentRoom.name),
        ),
    );
    mentionMenu(v, composer);
  } else {
    const folder = branch || (ch.cwd === b.home ? b.name : ch.cwd?.split(/[\\/]/).filter(Boolean).pop());
    composer.child(
      row(4)
        .px(6)
        .flex_none()
        .child(icon("host", 12))
        .child(small(hostName(v.host)))
        .child(icon("folder", 12))
        .child(
          small(folder || b.name)
            .truncate()
            .tooltip(ch.cwd || b.home),
        ),
    );
  }
  body.child(composer);
  if (v.room && v.replyPopup)
    body.relative().child(
      col(0)
        .absolute()
        .left(14)
        .right(14)
        .max_w(274)
        .bottom(v.chatWidth < 282 ? 119 : 80)
        .shadow_lg()
        .child(replyPicker(v)),
    );
  return finish();
}

function openActivity(v, cx, before = null) {
  v.mode = "activity";
  v.editorFocus.focus();
  v.activityPage = before;
  v.reload(cx);
}

function activity(v) {
  const result = v.data.activity;
  const pane = scroll("activity").p(16).gap(9);
  const term = v.inputs.activitySearch.value().trim().toLowerCase();
  const matches = (...parts) => !term || parts.join(" ").toLowerCase().includes(term);
  const all = result?.events || [];
  const rows = all.filter((e) =>
    (!v.activityUnread || e.seen < e.updated || e.state === "needs_you") &&
    (!v.activityNeeds || e.state === "needs_you") &&
    matches(e.title, e.body, v.data.bots.find((b) => b.id === e.bot)?.name));
  const pending = [];
  if (!v.activityPage)
    for (const a of v.data.approvals || []) {
      const chat = v.data.chats.find((c) => c.id === a.chat);
      const bot = v.data.bots.find((b) => b.id === chat?.bot);
      if (!bot || !chat || !matches(bot.name, chat.title)) continue;
      pending.push(button("pending-" + a.id,
        row(6).flex_1().child(avatar(bot, 22))
          .child(col(3).flex_1().child(clip(bot.name).font_semibold())
            .child(small((a.questions ? "質問に回答" : "操作の許可") + " · " + chat.title, theme().blocked)))
          .child(small("要対応")), (cx) => v.select(cx, a.chat), "raised"));
    }
  const unread = rows.filter((x) => x.seen < x.updated);
  const bar = row()
    .flex_wrap()
    .child(title("アクティビティ"))
    .child(small(String(pending.length + rows.length)))
    .child(fill())
    .child(
      button("activity-back", "要対応・自分の仕事", () => {
        v.mode = "inbox";
      }),
    )
    .child(button("activity-dismiss", "戻る", () => v.dismiss()));
  if (unread.length)
    bar.child(
      button("read-page", "このページを既読にする", (cx) =>
        v.request(cx, "bots.items.owner.mark", { items: unread.map((x) => ({ item: x.item, event: x.id, expectedBot:x.bot })) }),
      ),
    );
  pane.child(bar).child(row()
    .child(button("activity-unread", "未読", () => { v.activityUnread = !v.activityUnread; },
      v.activityUnread ? "selected" : "quiet"))
    .child(button("activity-needs", "要対応", () => { v.activityNeeds = !v.activityNeeds; },
      v.activityNeeds ? "selected" : "quiet"))
    .child(fill()).child(button("activity-search", icon("search", 13), () => {
      v.searchActivity = !v.searchActivity;
      if (v.searchActivity) v.inputs.activitySearch.focus();
      else v.inputs.activitySearch.set_value("");
    }).tooltip("アクティビティを検索")));
  if (v.searchActivity) pane.child(field(v.inputs.activitySearch));
  for (const entry of pending) pane.child(entry);
  if (!rows.length && !pending.length)
    pane.child(small(!result ? "読み込み中…" : term || v.activityUnread || v.activityNeeds
      ? "該当するアクティビティはありません。" : "すべて確認済みです。表示する履歴はありません。"));
  if (v.activityPage) pane.child(button("latest", "最新の履歴", (cx) => openActivity(v, cx)));
  for (const e of rows) {
    const who = e.personal ? "自分" : v.data.bots.find((b) => b.id === e.bot)?.name;
    const id = e.item;
    const key = { item: id, event: e.id, expectedBot:e.bot };
    const controls = row().flex_wrap();
    if (e.chat && !e.personal)
      controls.child(button("open-event-" + id, "仕事を開く", (cx) => v.select(cx, e.chat, id), "primary"));
    controls.child(
      button("event-seen-" + id, e.seen < e.updated ? "既読にする" : "未読に戻す", (cx) =>
        v.request(cx, "bots.items.owner.mark", { ...key, unread: e.seen >= e.updated }),
      ),
    );
    if (!["done", "canceled"].includes(e.state))
      controls.child(
        button("event-later-" + id, "1時間後に表示", (cx) =>
          v.request(cx, "bots.items.owner.snooze", { ...key, minutes: 60 }),
        ),
      );
    controls.child(
      button("event-clear-" + id, "履歴の一覧から隠す", (cx) =>
        v.request(cx, "bots.items.owner.mark", { ...key, cleared: true }),
      ),
    );
    pane.child(
      card()
        .child(title((e.seen < e.updated ? "●  " : "") + (who || "") + "  #" + id + "　" + e.title))
        .child(
          small(
            dateTime(e.created) +
              "　" +
              (eventNames[e.kind] || { edit: "編集", failure: "失敗", decline: "見送り" }[e.kind] || e.kind) +
              "　" +
              names[e.state],
          ),
        )
        .child(div().child((e.kind === "state" ? names[e.body] || e.body :
          e.kind === "snooze" ? dateTime(Number(e.body)) + " まで" : e.kind === "unsnooze" ? "再表示しました" : e.body || "").slice(0, 250)))
        .child(controls),
    );
  }
  if (result?.next)
    pane.child(button("activity-more", "以前の履歴", (cx) => openActivity(v, cx, result.next)));
  return pane;
}

export function inbox(v) {
  if (v.mode === "activity") return activity(v);
  const d = v.data;
  const pane = scroll("inbox")
    .p(20)
    .gap(10)
    .child(
      row()
        .flex_wrap()
        .child(title("対応が必要な仕事"))
        .child(button("activity-view", "アクティビティ", (cx) => openActivity(v, cx), "raised"))
        .child(fill())
        .child(button("leave", "戻る", () => v.dismiss())),
    );
  pane.child(
    row()
      .child(field(v.inputs.personal).flex_1())
      .child(
        button(
          "my-task",
          "自分の仕事に追加",
          (cx) =>
            v.request(cx, "bots.items.add", { personal: true, title: v.inputs.personal.value() }, () =>
              v.inputs.personal.set_value(""),
            ),
          "primary",
        ),
      ),
  );
  const rows = d.items.filter(
    (x) =>
      !["done", "canceled"].includes(x.state) &&
      (x.state === "needs_you" || x.personal || d.requests.some((r) => r.item === x.id)),
  );
  if (!rows.length && !d.approvals.length) pane.child(small("現在、対応待ちの仕事はありません。"));
  for (const a of d.approvals) {
    const chat = d.chats.find((c) => c.id === a.chat);
    pane.child(
      button(
        "request-" + a.id,
        clip("操作の許可　" + chat.title + "　" + a.description.slice(0, 70)),
        (cx) => v.select(cx, a.chat),
        "warn",
      ),
    );
  }
  for (const item of rows) {
    const b = d.bots.find((b) => b.id === item.bot);
    const q = d.questions.find((q) => q.item === item.id);
    if (item.personal) {
      const key = { item: item.id, revision: item.revision };
      const box = card()
        .child(
          row()
            .child(title("自分　#" + item.id + "　" + item.title))
            .child(fill())
            .child(
              button("self-mark-" + item.id, item.seen >= item.updated ? "未読に戻す" : "確認済み", (cx) =>
                v.request(cx, "item.seen", { ...key, unseen: item.seen >= item.updated }),
              ),
            )
            .child(
              button(
                "self-done-" + item.id,
                "完了",
                (cx) => v.request(cx, "bots.items.done", key),
                "primary",
              ),
            ),
        )
        .child(div().child(item.description || item.goal || item.reason || ""));
      const destinations = d.bots.filter((b) => !b.paused && !b.archived);
      if (destinations.length)
        box.child(
          row()
            .flex_wrap()
            .child(small("引き継ぐ"))
            .children(
              destinations.map((b) =>
                button(
                  "assign-" + item.id + "-" + b.id,
                  b.name,
                  (cx) =>
                    v.confirmAction(
                      cx,
                      "item.assign",
                      { ...key, bot: b.id },
                      "この仕事を " + b.name + " に送りますか？",
                    ),
                  "raised",
                ),
              ),
            ),
        );
      pane.child(box);
      continue;
    }
    pane.child(
      card()
        .child(
          row()
            .child(avatar(b))
            .child(title((item.personal ? "自分" : b.name) + "　#" + item.id + "　" + item.title)),
        )
        .child(div().child(q?.prompt || item.reason || item.goal))
        .child(
          row()
            .child(
              button("open-" + item.id, "仕事を開く", (cx) => v.select(cx, item.chat, item.id), "primary"),
            )
            .child(
              button("read-" + item.id, item.seen >= item.updated ? "未読に戻す" : "確認済みにする", (cx) =>
                v.request(cx, "item.seen", { item: item.id, uid:item.uid, expectedBot:item.bot, event:item.last_event, unseen: item.seen >= item.updated }),
              ),
            ),
        ),
    );
  }
  return pane;
}
