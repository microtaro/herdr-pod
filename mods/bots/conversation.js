import { messageActions, replyPreview } from "./message-actions.js";
import { splitReply, audienceForDraft } from "./reply.js";
import { Textarea, TextareaState } from "gpui-base";
import { askLabel, remoteFace, pendingPeer } from "./remote-members.js";
import { firstMessage } from "./first-message.js";
import { roomTimeline } from "./room-timeline.js";
import { workerDock, workerRetention } from "./work.js";
import { groupStart, mentionMenu } from "./group-mentions.js";
import { threadTabs, tabChoices } from "./thread-tabs.js";
import { composerOptions } from "./composer-options.js";
import { appearance, appearanceMenu } from "./appearance-menu.js";
import { chatLimit, composerLayout } from "./chat-appearance.js";
import { groupFace, groupMembers, replyLabel, replyPicker } from "./groups.js";
import { agentName, chooseSetup } from "./launch-options.js";
import { hostPath, hostName } from "./host.js";
import { modelPicker } from "./model-picker.js";
import { openConnectors } from "./connectors.js";
import { div } from "gpui-kit";
import { Popup, TextView } from "gpui-base";
import { run, pickFiles, spaces, openOverlay } from "herdr";
import { termFor, dateTime, stamp, eventNames, names, groupPeerLine, sendAgainTarget, unaskedGroupPost } from "./model.js";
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
function ownerMessage(m) {
  if (m.purpose !== "task") {
    const { author, quote, text } = splitReply(m.body.trimEnd());
    return quote ? col(4).child(replyPreview(author, quote)).child(div().child(text)) : text;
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
  if (!v.room) return { messages, setup };
  const paired = pairedMessages(v, messages);
  return { messages: roomTimeline(messages.filter((m) => !paired.has(m.id))), setup };
}
export function revealPost(v, id) {
  const { messages, setup } = visibleRows(v);
  const index = messages.findIndex((m) => m.id === id);
  if (index < 0) return false;
  v.scroll.scroll_to_item(2 * index + Number(!!setup));
  return true;
}
function quoteButton(v, m) {
  const q = m.quote;
  const text = (q.text || "（添付）").replace(/\s+/g, " ").trim();
  return button("return-" + m.id, clip("↖  " + (q.name || "あなた") + "　" + text).text_size(12), (cx) => {
    if (revealPost(v, q.id)) return;
    v.page = q.id + 1;
    v.revealQuestion = { id: q.id, chat: v.cid, page: v.page };
    v.toEnd = false;
    v.reload(cx);
  })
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
        v.request(cx, "room.stop", { room: v.room.id, bot: member.id }),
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
  return 2 * messages.length + Number(!!setup) + d.streams.filter(here).length;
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
    agent = agentName(v.chat.agent),
    b = v.bot;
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
      panel
        .child(small(setup.detail, t.blocked))
        .child(button("copy-setup-error", "詳細をコピー", (c) => c.write_to_clipboard(setup.detail)));
    }
    if (setup.retry && !b.paused)
      panel.child(
        button(
          "retry-greeting",
          "再試行",
          (cx) => v.request(cx, "bots.kickoff.retry", { bot: b.id }),
          "primary",
        ),
      );
  }
  return row().justify_center().py(15).child(panel);
}

function entries(v, size) {
  const d = v.data,
    t = theme();
  const body = scroll("conversation-" + v.cid)
    .track_scroll(v.scroll)
    .px(18)
    .pt(6)
    .gap(6.5);
  const { messages, setup } = visibleRows(v);
  const recent = messages.slice().reverse().find(m => m.role === "agent" || m.role === "owner");
  const latest = !v.page && !v.chat.running && recent?.role === "agent" ? recent.id : null;
  if (setup) body.child(setupStatus(v, setup));
  else if (!messages.length) {
    if (v.room) groupStart(v, body);
    else if (["home", "chat"].includes(v.chat.kind)) {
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
    const group = col(5).flex_none().min_w(0);
    const question = m.role === "peer" && m.purpose === "question" && actor?.kind === "worker";
    if (m.quote) group.child(quoteButton(v, m));
    if (m.peerAnswer) {
      body.child(group.child(peerResponse(v,m.peerAnswer)));
      continue;
    }
    if (question) {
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
    } else if (m.card?.botOffer) {
      const o = m.card.botOffer,
        box = card().gap(5).child(title(o.name)).child(small(o.purpose));
      const actions = row(4).flex_wrap();
      const role = o.role || [o.purpose, o.watches, o.does, o.reports].filter(Boolean).join("\n");
      const create = (cx, edit) => {
        v.createFrom("new");
        v.inputs.name.set_value(o.name);
        v.inputs.role.set_value(role);
        chooseSetup(v, "model", o.agent, o.model || "", o.effort || "");
        v.offeredWorktrees = o.worktrees;
        v.fromOffer = { botId: o.botId, offerId: o.offerId, notify: true };
        if (!edit) v.commit(cx);
      };
      actions.child(
        button("offer-details-" + m.id, "詳細", () => {
          v.offerDetails = v.offerDetails === m.id ? null : m.id;
        }),
      );
      if (v.offerDetails === m.id)
        box.child(small([o.agent, o.model, o.effort, o.watches, o.does, o.reports, ...(o.automations || [])].filter(Boolean).join("\n")));
      if (o.worktrees?.length)
        box.child(small("作成後に引き継ぎを確認　" + o.worktrees.map((w) => w.name).join("、")));
      if (o.answer) {
        actions.child(small(o.answer.choice === "created" ? "作成済み" : "回答済み"));
        if (o.answer.chat)
          actions.child(button("offer-open-" + m.id, "開く", (c) => v.select(c, o.answer.chat)));
      } else
        actions
          .child(
            button("offer-dismiss-" + m.id, "今はしない", (c) =>
              v.request(
                c,
                "bots.offer.answer",
                { botId: o.botId, sessionId: m.chat, offerId: o.offerId, text: "Dismiss" },
                (r) => {
                  if (!r.sent) v.error = "ボットを再開してから回答してください。";
                },
              ),
            ),
          )
          .child(button("offer-edit-" + m.id, icon("edit"), (c) => create(c, true)).tooltip("編集"))
          .child(button("offer-create-" + m.id, "ボットを作成", (c) => create(c, false), "primary"));
      group.child(box.child(actions));
    } else if (m.card?.botImportPlan) {
      const plan = m.card.botImportPlan,
        key = "import-" + m.id;
      const answered = messages.some(
        (next) => next.id > m.id && next.chat === m.chat && next.role === "owner",
      );
      v.importOmissions ||= {};
      const skip = (v.importOmissions[key] ||= {});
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
          } else box.child(div().child(what));
          box.child(small(item.why));
        });
      }
      if (editable && chosen.length)
        box.child(
          button(
            key,
            chosen.length + " 項目を取り込む",
            (cx) => {
              const dropped = plan.items.filter((_, index) => skip[index]).map((item) => item.what);
              const body = dropped.length
                ? "選択した項目を取り込んでください。次の項目は除外してください。\n" + dropped.join("\n")
                : "計画どおりすべて取り込んでください。";
              v.request(cx, "chat.send", { chat: m.chat, body, nonce: key }, () => {
                v.toEnd = true;
                delete v.importOmissions[key];
              });
            },
            "primary",
          ),
        );
      group.child(box);
    } else if (m.card?.botImportDone) {
      group.child(
        col(5)
          .flex_none()
          .rounded(9)
          .bg(t.raised)
          .px(12)
          .py(10)
          .child(title("取り込み結果"))
          .child(div().child(m.card.text)),
      );
    } else if (m.role === "item") {
      group.child(
        button("item-" + m.id, "▤   #" + m.item + "  " + m.body, (cx) => v.detail(cx, m.item), "raised"),
      );
    } else if (m.automationResult) {
      const note = m.automationResult;
      const who = note.botName || b.name;
      const state = note.outcome === "finished" ? "完了" : "未完了";
      const caption = note.cleared
        ? "会話をクリアする前の結果です。Bot には渡しません。"
        : note.readWith
          ? who + " に発言と一緒に送りました。"
          : who + " に次の発言と一緒に送ります。";
      const box = card().gap(5)
        .child(small(stamp(m.created) + "　" + state))
        .child(title(note.automationName))
        .child(div().child(m.body).selectable(true))
        .child(small(caption));
      if (actor && !actor.closed)
        box.child(button("note-run-" + m.id, "実行を開く", (cx) => v.select(cx, actor.id), "quiet"));
      group.child(box);
    } else if (m.role === "tool") {
      group.child(
        small("›  " + (m.body.includes("herdr-bots") && m.body.includes(" act ") ? "Bots の操作" : m.body))
          .truncate()
          .tooltip(m.body.slice(0, 250)),
      );
    } else if (m.role === "owner") {
      group.items_end();
      if (
        !v.room &&
        m.delivery === "queued" &&
        !m.item &&
        !m.purpose &&
        ["home", "chat"].includes(v.chat.kind)
      ) {
        const apply = (cx, action, body) =>
          v.request(cx, "chat.queue", { chat: m.chat, id: m.id, expected: m.body, action, body }, () => {
            v.editQueue = null;
          });
        const controls = row(4);
        if (v.editQueue?.id === m.id) {
          group.child(form("送信待ち", v.editQueue.input, 3));
          controls
            .child(
              button("queue-back-" + m.id, "キャンセル", () => {
                v.editQueue = null;
              }),
            )
            .child(button("queue-save-" + m.id, "保存", (c) => apply(c, "edit", v.editQueue.input.value())));
        } else if (m.steer !== 2) {
          controls.child(
            button("queue-edit-" + m.id, "編集", () => {
              v.editQueue = { id: m.id, input: TextareaState.new({ value: m.body }) };
            }),
          );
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
            .child(ownerMessage(m)),
        );
    } else {
      const sender =
        m.role === "automation" ? "オートメーション" : actor?.kind === "worker" ? actor.title : b.name;
      const expanded = m.turnId && v.fullTurn?.operation === m.turnId;
      group
        .child(
          row()
            .child(avatar(b, 22))
            .child(div().font_semibold().child(sender))
            .when(m.role !== "agent", el => el.child(small(dateTime(m.created)))),
        )
        .child(
          div()
            .pl(1)
            .child(
              TextView.markdown(
                "message-" + m.id + "-" + size + (expanded ? "-full" : ""),
                expanded ? v.fullTurn.body : m.body,
              )
                .text_size(size)

                .raw_html(false)
                .selectable(true),
            ),
        );
      if (v.room && m.expandable && m.turnId)
        group.child(
          button("expand-turn-" + m.id, expanded ? "折りたたむ" : "返信の全文を表示", (cx) => {
            if (expanded) {
              v.fullTurn = null;
              cx.notify();
              return;
            }
            const room = v.room.id;
            v.request(
              cx,
              "bots.groups.turnRows",
              {
                groupId: v.room.main || room,
                threadId: v.room.main ? room : undefined,
                operationId: m.turnId,
              },
              (response) => {
                if (v.room?.id !== room) return;
                const item = response.items.find((row) => row.itemId === "message-" + m.id);
                const body = item?.body?.blocks?.find((block) => block.type === "text")?.text;
                if (body) v.fullTurn = { operation: m.turnId, body };
                else v.error = "この返信の詳細を取得できませんでした";
              },
            );
          }),
        );
    }
    if (!m.roomLine && !question && (m.role === "peer" || ["answer", "failure", "notice", "report"].includes(m.role))) {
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
      if (wait && delivery.delivery === "failed" && m.role !== "peer" && !delivery.runCard) {
        const at = wait.resume_at || wait.retry_at;
        group
          .child(
            small(
              wait.resume_at
                ? "再送予定　" + dateTime(at)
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
                ? "再送予約を取り消す"
                : wait.retry_at > Date.now()
                  ? "上限解除後に1回だけ再送"
                  : "15分後に1回だけ再送",
              (cx) =>
                v.confirmAction(
                  cx,
                  wait.resume_at ? "limit.cancel" : "limit.schedule",
                  { chat: wait.id, id: delivery.id, minutes: 15 },
                  wait.resume_at
                    ? "再送の予約を取り消しますか？"
                    : "作業が途中まで反映された可能性があります。新しい依頼がない場合に1回だけ再送しますか？",
                ),
            ),
          );
      }
      if (delivery.runCard) {
        const target = sendAgainTarget(delivery);
        if (delivery.runCard.resent) group.child(small("再送済み"));
        else if (target)
          group.child(
            button("again-" + target.runId, "同じ依頼を再送", (cx) =>
              v.request(cx, "bots.sendRunAgain", target),
            ),
          );
      } else if (delivery.delivery === "failed")
        group.child(
          button("retry-" + delivery.id, (targetName ? targetName + " に" : "") + "再送する", (cx) =>
            v.confirmAction(
              cx,
              "message.retry",
              { id: delivery.id, chat: delivery.chat },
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
    if (m.role === "owner" || m.role === "agent")
      messageActions(v,group,m,actor,b.name,latest===m.id,() => revealPost(v,m.id));
    body.child(group);
  }
  if (!v.page) {
    const here = (c) => c && (c.id === v.cid || (v.room && c.room === v.room.id));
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

function approvalDock(v, container) {
  const d = v.data;
  const here = (c) => c && (c.id === v.cid || (v.room && c.room === v.room.id));
  const body = col(4)
    .id("approval-dock")
    .px(14)
    .pb(5)
    .flex_none()
    .max_h(Math.max(100, Math.round(v.height * 0.42)))
    .overflow_y_scroll();
  if ((d.approvals || []).some((a) => here(d.chats.find((c) => c.id === a.chat)))) {
    for (const a of d.approvals || []) {
      const c = d.chats.find((c) => c.id === a.chat);
      if (!here(c)) continue;

      const b = d.bots.find((b) => b.id === c.bot);
      const owner = c.kind === "worker" ? b.name + "　›　" + c.title : b.name;
      if (a.questions && v.prompts[a.id]) {
        const questions = JSON.parse(a.questions),
          inputs = v.prompts[a.id];
        const form = card().child(title(owner + "　担当からの質問"));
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
                      "raised",
                    ).tooltip(opt.description || ""),
                  ),
                ),
            );
          form.child(field(inputs[index]));
        }
        body.child(
          form.child(
            row()
              .flex_wrap()
              .child(
                button("deny-" + a.id, "見送る", (cx) =>
                  v.request(cx, "approval.answer", { id: a.id, allow: false }),
                ),
              )
              .child(fill())
              .child(
                button(
                  "answer-" + a.id,
                  "回答を送る",
                  (cx) =>
                    v.request(cx, "approval.answer", {
                      id: a.id,
                      allow: true,
                      answers: inputs.map((i) => i.value()),
                    }),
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
      const answer = (cx, params) => v.request(cx, "approval.answer", { id: a.id, ...params });
      const alternative = !v.room && v.alternatives?.get(a.id);
      const actions = row(4).flex_wrap();
      if (alternative) request.child(field(alternative));
      if (!v.room) actions.child(fill());
      if (alternative && alternative.value().trim()) {
        actions.child(button("cancel-answer-" + a.id, "キャンセル", () => alternative.set_value("")));
        actions.child(button("deny-send-" + a.id, "拒否して送信", (cx) =>
          answer(cx, { chat: a.chat, allow: false, alternative: alternative.value() }), "primary"));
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
    sheet.child(line()).child(
      small(v.bot.name + " · サイドチャット")
        .px(8)
        .pt(6),
    );
    const q = v.inputs.chatAgentSearch.value().trim().toLowerCase();
    const choice = tabChoices(v, sheet, q);
    const list = col(1)
      .id("agents-for-chat")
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
    const entries = (v.agentOptions || []).filter((a) =>
      !q
        ? a.installed || a.agent === v.bot.agent
        : (agentName(a.agent) + " " + a.agent).toLowerCase().includes(q),
    );
    if (!entries.length && !matches.length)
      list.child(small(q ? "該当する会話や Agent がありません。" : "利用可能な Agent がありません。").p(8));
    for (const a of entries) {
      const name = a.agent === "claude" ? "Claude Code" : agentName(a.agent);
      const info = row().flex_1().child(agentIcon(a.agent)).child(clip(name));
      if (!a.installed) info.child(small("未検出"));
      list.child(
        choice(
          "create-chat-" + a.agent,
          info,
          (cx) => {
            if (!a.installed || v.busy) return;
            v.request(cx, "chat.new", { bot: v.bot.id, agent: a.agent, title: name + " Chat" }, (r, c) =>
              v.select(c, r.chat),
            );
          },
          !!a.installed,
        )
          .opacity(a.installed ? 1 : 0.56)
          .tooltip(a.path || "実行環境で未検出"),
      );
    }
    sheet
      .child(list)
      .child(line())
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
            v.takeSpace = v.host.machine ? sp.id.slice(v.host.machine.length + 1) : sp.id;
            v.takeFrom = v.data.workspaces?.find(
              (w) => w.folder === sp.folder || v.spaceId(w.space) === sp.id,
            );
            v.confirmTransfer = false;
          },
          v.takeSpace === sp.id && v.takeFolder === sp.folder ? "selected" : "quiet",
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
            if (v.takeFolder && v.takeFrom && !v.confirmTransfer) {
              v.error = "担当の移動を確認してください";
              return;
            }
            v.request(
              cx,
              v.takeFolder ? "chat.take" : "chat.new",
              {
                bot: v.bot?.id,
                title: v.inputs.title.value().trim() || agentName(v.nextAgent || v.bot.agent) + " Chat",
                folder: v.takeFolder,
                space: v.takeFolder ? v.takeSpace : undefined,
                from: v.takeFrom?.chat,
                fromStamp: v.takeFrom?.created,
                body: v.inputs.takeover.value(),
                home: !!v.takeHome,
                agent: v.nextAgent || undefined,
                model: v.inputs.chatModel.value().trim() || undefined,
                effort: v.chatEffortChosen ? v.chatEffort : undefined,
              },
              (r, c) => v.select(c, r.chat),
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
  const chats = v.data.chats
    .filter(
      (ch) =>
        ch.bot === v.bot.id && ["home", "chat"].includes(ch.kind) && ((!ch.closed && !ch.tab_hidden) || current.id === ch.id),
    )
    .sort((a, b) => Number(b.kind === "home") - Number(a.kind === "home") || a.created - b.created);
  const home = chats.find((c) => c.kind === "home");
  const tabs = row(3).id("bot-chat-tabs").min_w(0).overflow_x_scroll();
  for (const ch of chats) {
    const active = ch.id === current.id;
    const name = ch.kind === "home" ? "ホーム" : ch.title;
    const tab = row(0)
      .flex_none()
      .rounded(7)
      .when(active, (e) => e.bg(t.selected));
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
          if (!active) v.switchChat(cx, (c) => v.select(c, ch.id));
        },
      )
        .py(4)
        .tooltip(name),
    );
    if (ch.kind === "chat" && !ch.closed)
      tab.child(
        button("close-tab-" + ch.id, "×", (cx) =>
          v.switchChat(cx, (c) =>
            v.request(c, "chat.tab", { chat: ch.id, visible: false }, (_, a) => {
              if (ch.id === v.cid && home) v.select(a, home.id);
            }),
          ),
        )
          .px(5)
          .py(3)
          .tooltip("タブを閉じる（作業は続きます）"),
      );
    tabs.child(tab);
  }
  const add = button("add-tab", "＋", (c) => v.switchChat(c, () => v.beginChat())).tooltip("新しいチャット");
  const picker = Popup.new("add-chat-popup", add).anchor("top_left");
  if (v.mode === "chat" && !v.chatExtra) picker.content(newChat(v, true));
  head.child(tabs).child(picker).child(fill());
}

export function conversation(v) {
  const t = theme(),
    b = v.bot,
    ch = v.chat,
    i = v.inputs;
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
  const current = appearance();
  const limit = chatLimit(current);
  v.chatWidth = Math.min(v.middle, v.conversationWidth || v.middle, limit || Infinity);
  const shell = col(0).id("conversation").flex_1().min_w(0).bg(t.surface).on_size_change(({ width }, c) => {
    if (width > 0 && v.conversationWidth !== width) {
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
  if (!v.room && (term || ch.running || ch.queued))
    head.child(
      button("stop", "停止", (cx) =>
        v.confirmAction(cx, "stop", { chat: v.cid }, "この端末を停止し、保留中の依頼を取り消しますか？"),
      ),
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
  if (!v.room && ch.kind !== "home" && (ch.kind !== "chat" || ch.closed))
    head.child(
      button("close", ch.closed ? "再開" : "閉じる", (cx) => v.request(cx, "chat.close", { chat: v.cid })),
    );
  if (v.narrow && !v.room && ch.kind === "home")
    head.child(button("connectors", "連携", (cx) => openConnectors(v, cx, b.id)));
  if (v.narrow && !v.room) head.child(button("settings", "設定", (cx) => v.loadEditor(cx)));
  head.child(appearanceMenu(v, current));
  const body = col(0).w_full().flex_1().min_h(0);
  if (limit) body.max_w(limit);
  const finish = () => shell.child(head).child(col(0).flex_1().items_center().child(body));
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
            v.request(cx, "chat.rename", { chat: v.cid, title: i.rename.value() }, () => {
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
    body.child(
      row(5)
        .h(38)
        .flex_none()
        .justify_center()
        .child(groupFace(groupMembers(v), 24))
        .child(small(v.parentRoom.name, t.foreground).font_semibold().truncate()),
    );
    const seats = v.data.chats.filter(
      (c) => !c.closed && c.room === v.room.id && v.data.bots.some((b) => b.id === c.bot && !b.archived),
    );
    if (seats.some((s) => s.running || s.queued || termFor(s, v.terms)) ||
        v.data.messages?.some((m) => m.remoteAsks?.some(pendingPeer)))
      body.child(
        button("room-stop", "全員停止", (cx) =>
          v.confirmAction(
            cx,
            "room.stop",
            { room: v.room.id },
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
      if (term || seat.running || seat.queued)
        line.child(
          button("stop-" + b.id, "停止", (cx) =>
            v.confirmAction(
              cx,
              "room.stop",
              { room: v.room.id, bot: seat.bot },
              b.name + " のこの会話の実行と保留中の依頼を取り消しますか？",
            ),
          ),
        );
      if (seat.queued || (!term && seat.running))
        line.child(button("wake-" + b.id, "再開", (cx) => v.request(cx, "wake", { chat: seat.id })));
      body.child(line);
    }
  }
  if (v.page > 0)
    body.child(
      button("latest", "最新の会話へ", (cx) => {
        v.page = 0;
        v.reload(cx);
      }),
    );
  const first = v.data.messages?.[0];
  if (first?.roomPage ? first.olderThan : v.data.messages?.length >= 40)
    body.child(
      button("older", "以前のメッセージ", (cx) => {
        v.page = first.olderThan || first.id;
        v.reload(cx);
      }),
    );
  const pending = (v.data.pending || []).filter(
    (m) => m.source === v.cid || (v.room && v.data.chats.find((c) => c.id === m.source)?.room === v.room.id),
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
  body.child(entries(v, current.size));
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
  } else if (v.data.approvals?.length) {
    approvalDock(v, body);
    if (!v.room && v.data.approvals.some((a) => a.chat === v.cid && !a.questions && a.id !== v.foldedRequest))
      return finish();
  }
  if (!v.offline && !v.room && (ch.queued || (ch.running && !term && !v.data.separateCore)))
    body.child(button("wake", "保留中の依頼を確認・再開", (cx) => v.request(cx, "wake", { chat: v.cid })));
  if (ch.closed || (b.paused && !v.room)) {
    body.child(small(ch.closed ? "閉じた会話です。" : "受付を一時停止しています。").p(15));
    return finish();
  }
  const draft = v.drafts.key;
  const { files, members } = v.drafts.state;
  const box = card()
    .id("composer")
    .gap(4)
    .on_drop((e, cx) => {
      try {
        if (v.host.machine) throw Error("このマシンのファイルを別ホストには添付できません。");
        v.drafts.addFiles(draft, e.paths.map((path) => hostPath(path, v.host)));
      } catch (e) {
        v.error = String(e);
      }
      cx.notify();
    })
    .when(!!v.drafts.state.reply, el => {
      const q=v.drafts.state.reply;
      const preview = replyPreview(q.name, q.text).rounded(8).bg(t.raised).px(6);
      if (q.id) preview.child(button("reply-source","↗",cx => {
        if (revealPost(v,q.id)) return;
        v.page = q.id + 1;
        v.revealQuestion = { id:q.id, chat:v.cid, page:v.page };
        v.toEnd = false;
        v.reload(cx);
      }).tooltip("元の発言へ"));
      return el.child(preview.child(button("cancel-reply","×",()=>v.drafts.update({reply:undefined})).tooltip("返信を取り消す")));
    })
    .child(Textarea.new(i.message).px(10).text_color(t.foreground).bg(t.surface).text_size(current.size));
  for (const [ix, file] of files.entries())
    box.child(
      button("file-" + ix, clip("×   " + file.split(/[\\/]/).pop()), () =>
        v.drafts.removeFile(draft, file),
      ).tooltip(file),
    );
  const foot = row()
    .child(
      button("attach", "＋", (cx) =>
        cx.spawn(async (c) => {
          try {
            if (v.host.machine) throw Error("このマシンのファイルを別ホストには添付できません。");
            const chosen = await pickFiles({ multiple: true, prompt: "資料を選択" });
            if (draft !== v.drafts.key || v.host.machine) return;
            v.drafts.addFiles(draft, (chosen || []).map((path) => hostPath(path, v.host)));
          } catch (e) {
            v.error = String(e);
          }
          c.notify();
        }),
      ),
    )
    .gap(3);
  if (v.room) {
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
  } else {
    composerOptions(v, foot);
  }
  foot.child(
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
        v.request(cx, "bots.items.owner.mark", { items: unread.map((x) => ({ item: x.item, event: x.id })) }),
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
    const key = { item: id, event: e.id };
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
                v.request(cx, "item.seen", { item: item.id, unseen: item.seen >= item.updated }),
              ),
            ),
        ),
    );
  }
  return pane;
}
