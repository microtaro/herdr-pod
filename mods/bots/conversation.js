import { hostPath, hostName } from "./host.js";
import { modelPicker } from "./model-picker.js";
import { openConnectors } from "./connectors.js";
import { div } from "gpui-kit";
import { TextView } from "gpui-base";
import { run, pickFiles, spaces } from "herdr";
import { termFor, dateTime, stamp, eventNames, names, groupPeerLine } from "./model.js";
import {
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
  if (m.purpose !== "task") return m.body;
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
export function lastIndex(v) {
  const d = v.data;
  const here = (event) =>
    event.chat === v.cid || (v.room && d.chats.find((c) => c.id === event.chat)?.room === v.room.id);
  return Math.max(
    0,
    d.messages.length -
      pairedMessages(v, d.messages).size +
      d.streams.filter(here).length +
      d.approvals.filter(here).length,
  );
}
// ACP may repeat the command in title, args and rawInput. Keep the full request accessible.
function approvalText(v, a) {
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
  const full = v.showApproval === a.id || !short;
  const text = full ? a.description : short;
  const fence = "~".repeat(Math.max(4, ...(text.match(/~+/g) || []).map((x) => x.length + 1)));
  panel.child(
    TextView.markdown("approval-" + a.id + full, fence + "text\n" + text + "\n" + fence)
      .raw_html(false)
      .selectable(true),
  );
  if (short)
    panel.child(
      button("approval-more-" + a.id, full ? "重複した情報をたたむ" : "要求の全文を表示", () => {
        v.showApproval = full ? null : a.id;
      }),
    );
  return panel;
}

function entries(v) {
  const d = v.data,
    t = theme();
  const body = scroll("conversation-" + v.cid)
    .track_scroll(v.scroll)
    .px(18)
    .pt(12)
    .gap(14);
  const messages = d.messages || [];

  if (!messages.length) {
    body.child(
      col(10)
        .pt(38)
        .items_center()
        .child(avatar(v.bot, 62))
        .child(title(v.room?.name || v.bot.name))
        .child(
          small(
            v.room?.mode === "mention"
              ? "宛先を選択するか @ で呼びかけてください。"
              : "最初のメッセージで会話を始めます。",
          ),
        ),
    );
  }
  const paired = pairedMessages(v, messages);
  for (const m of messages) {
    if (paired.has(m.id)) continue;
    const actor = d.chats.find((c) => c.id === (m.source || m.chat));
    const saved = m.at_turn;
    const b =
      saved?.name && (!m.source || m.source === m.chat)
        ? saved
        : actor?.former_name
          ? { name: actor.former_name, face: "A1", color: "#c5cfda" }
          : d.bots.find((bot) => bot.id === actor?.bot) || v.bot;
    const group = col(5).flex_none();
    if (m.roomLine) {
      group.child(row().justify_center().child(small(m.roomLine === true ? m.body : groupPeerLine(m.roomLine))));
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
    } else if (m.role === "tool") {
      group.child(
        small("›  " + (m.body.includes("herdr-bots") && m.body.includes(" act ") ? "Bots の操作" : m.body))
          .truncate()
          .tooltip(m.body.slice(0, 250)),
      );
    } else if (m.role === "owner") {
      group.items_end();
      if (v.room) group.child(small("宛先  " + [b.name, ...(m.copies || []).map((x) => x.name)].join("、")));
      group
        .child(
          div()
            .max_w(Math.max(170, v.middle * 0.85))
            .px(13)
            .py(9)
            .rounded(13)
            .bg(t.raised)
            .child(ownerMessage(m)),
        )
        .child(
          small(
            stamp(m.created) +
              ({
                running: "  ·  実行中",
                queued: "  ·  送信待ち",
                failed: m.manual_stop ? "  ·  停止" : "  ·  失敗",
              }[m.delivery] || ""),
          ),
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
            .child(small(dateTime(m.created))),
        )
        .child(
          div()
            .pl(1)
            .child(
              TextView.markdown("message-" + m.id + (expanded ? "-full" : ""), expanded ? v.fullTurn.body : m.body)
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
            v.request(cx, "bots.groups.turnRows", {
              groupId: v.room.main || room,
              threadId: v.room.main ? room : undefined,
              operationId: m.turnId,
            }, (response) => {
              if (v.room?.id !== room) return;
              const item = response.items.find((row) => row.itemId === "message-" + m.id);
              const body = item?.body?.blocks?.find((block) => block.type === "text")?.text;
              if (body) v.fullTurn = { operation: m.turnId, body };
              else v.error = "この返信の詳細を取得できませんでした";
            });
          }),
        );
    }
    if (!m.roomLine && (m.role === "peer" || ["answer", "failure", "notice", "report"].includes(m.role))) {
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
      if (wait && delivery.delivery === "failed" && m.role !== "peer") {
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
      if (delivery.delivery === "failed")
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
          .child(div().child(stream.body)),
      );
    }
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
      body.child(
        card()
          .child(title(owner + "　操作の許可"))
          .child(approvalText(v, a))
          .child(
            row()
              .child(
                button("deny-" + a.id, "拒否", (cx) =>
                  v.request(cx, "approval.answer", { id: a.id, allow: false }),
                ),
              )
              .when(!!a.session_option, (el) =>
                el.child(
                  button("permit-session-" + a.id, "このセッション中許可", (cx) =>
                    v.confirmAction(
                      cx,
                      "approval.answer",
                      { id: a.id, allow: true, forSession: true },
                      "提示された許可をこのセッション中に限り適用しますか？",
                    ),
                  ),
                ),
              )
              .child(
                button(
                  "allow-" + a.id,
                  "今回だけ許可",
                  (cx) => v.request(cx, "approval.answer", { id: a.id, allow: true }),
                  "primary",
                ),
              ),
          ),
      );
    }
  }
  // ScrollHandle reveals a direct child, excluding the container's padding.
  // An end marker keeps the end test true when the next streamed row arrives.
  if (messages.length) body.child(div().flex_none().h(1));
  return body;
}

function recipient(v, bot) {
  return button(
    "member-" + bot.id,
    row().child(avatar(bot, 20)).child(bot.name),
    () => {
      if (v.mode === "home" && !v.members.length) v.targetRevision = v.room?.revision;
      if (v.members.includes(bot.id)) v.members = v.members.filter((id) => id !== bot.id);
      else v.members.push(bot.id);
      if (!v.members.length) v.targetRevision = null;
      if (
        v.mode === "room" &&
        v.roomAction !== "room.update" &&
        (!v.replyMode || (!["all", "mention"].includes(v.replyMode) && !v.members.includes(v.replyMode)))
      )
        v.replyMode = v.members[0] || "";
    },
    v.members.includes(bot.id) ? "selected" : "quiet",
  );
}

export function newChat(v) {
  const group = v.mode === "room";
  const body = scroll("new-chat")
    .p(20)
    .child(
      title(
        !group
          ? "新しい会話"
          : v.roomAction === "room.update"
            ? "グループ設定"
            : v.roomAction === "room.thread"
              ? "新しいスレッド"
              : "グループチャット",
      ),
    )
    .child(form("名前", v.inputs.title));
  if (!group && v.bot) {
    const chosen = v.nextAgent || v.bot.agent;
    body
      .child(
        row()
          .flex_wrap()
          .children(
            v.providers(chosen).map((agent) =>
              button(
                "ag-" + agent,
                agent,
                () => {
                  if (agent !== chosen) {
                    v.inputs.chatModel.set_value("");
                    v.openModels = null;
                  }
                  v.nextAgent = agent;
                },
                chosen === agent ? "selected" : "quiet",
              ),
            ),
          ),
      )
      .child(modelPicker(v, "chatModel", chosen, chosen === v.bot.agent ? v.bot.model : ""));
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
            v.takeFrom = v.data.workspaces?.find((w) => w.folder === sp.folder || v.spaceId(w.space) === sp.id);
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
  if (group) {
    body.child(form("フォルダー", v.inputs.folder)).child(small("メンバーを1〜32人選択"));
    const bots = v.data.bots.filter((b) => !b.archived);
    body.child(
      row()
        .flex_wrap()
        .children(bots.map((b) => recipient(v, b))),
    );
    body.child(small("宛先の指定がないときに応答する人"));
    const modes = [
      ["mention", "@ 指定のみ"],
      ["all", "全員"],
      ...bots.filter((b) => v.members.includes(b.id)).map((b) => [b.id, b.name]),
    ];
    body.child(
      row()
        .flex_wrap()
        .children(
          modes.map(([id, label]) =>
            button(
              "default-" + id,
              label,
              () => {
                v.replyMode = id;
              },
              v.replyMode === id ? "selected" : "quiet",
            ),
          ),
        ),
    );
    if (v.roomAction === "room.update") {
      body.child(
        row().children(
          [-1, 1].map((dir) =>
            button("shift-room-" + dir, dir < 0 ? "上へ" : "下へ", (cx) => {
              const ids = v.data.rooms.map((r) => r.id);
              const i = ids.indexOf(v.room.id);
              if (i + dir < 0 || i + dir >= ids.length) return;
              ids.splice(i, 1);
              ids.splice(i + dir, 0, v.room.id);
              v.request(cx, "order", { kind: "room", ids });
            }),
          ),
        ),
      );
      body.child(
        button(
          "delete-room",
          "グループを閉じる",
          (cx) =>
            v.confirmAction(
              cx,
              "room.delete",
              { room: v.room.id },
              "グループの実行を止めて一覧から取り除きますか？ 履歴は残ります。",
            ),
          "warn",
        ),
      );
      body.child(
        button(
          "purge-room",
          "グループと履歴を削除",
          (cx) => v.removeRecords(cx, "bots.groups.delete", { room: v.room.id }),
          "warn",
        ),
      );
    }
  }
  return body.child(
    row()
      .child(button("return", "戻る", () => v.dismiss()))
      .child(fill())
      .child(
        button(
          "start",
          group && v.roomAction === "room.update"
            ? "保存"
            : !group && v.takeFolder
              ? "作業を引き継ぐ"
              : "作成",
          (cx) => {
            if (!group && v.takeFolder && v.takeFrom && !v.confirmTransfer) {
              v.error = "担当の移動を確認してください";
              return;
            }
            v.request(
              cx,
              group ? v.roomAction || "room.create" : v.takeFolder ? "chat.take" : "chat.new",
              {
                bot: v.bot?.id,
                room: v.room?.id,
                revision: group && v.roomAction === "room.update" ? v.editRevision : undefined,
                mode: v.replyMode,
                name: v.inputs.title.value(),
                title: v.inputs.title.value(),
                members: v.members,
                folder: group ? v.inputs.folder.value() : v.takeFolder,
                space: !group && v.takeFolder ? v.takeSpace : undefined,
                from: v.takeFrom?.chat,
                fromStamp: v.takeFrom?.created,
                body: v.inputs.takeover.value(),
                home: !!v.takeHome,
                agent: v.nextAgent || undefined,
                model: v.inputs.chatModel.value().trim() || undefined,
              },
              (r, c) => v.select(c, r.chat),
            );
          },
          "primary",
        ),
      ),
  );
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
      .child(button("start-first", "＋ 新規ボット", () => v.edit(null), "primary"));
  const term = termFor(ch, v.terms);
  const body = col(0).flex_1().bg(t.surface);
  const head = bar().child(clip(v.room?.name || ch.title).font_semibold());
  if (term && !v.room)
    head.child(button("peek", "端末", () => run("terminal.peek", { terminal: term.remote || term.address })));
  if (!v.room && (term || ch.running || ch.queued))
    head.child(
        button("stop", "停止", (cx) =>
          v.confirmAction(cx, "stop", { chat: v.cid }, "この端末を停止し、保留中の依頼を取り消しますか？"),
        ),
      );
  if (v.room) {
    const edit = (action) => {
      v.roomAction = action;
      v.editRevision = v.room.revision;
      v.replyMode = v.room.mode;
      v.members = v.data.chats
        .filter(
          (c) => c.room === v.room.id && !c.closed && v.data.bots.some((b) => b.id === c.bot && !b.archived),
        )
        .map((c) => c.bot);
      i.folder.set_value(v.room.folder);
      i.title.set_value(action === "room.update" ? v.room.name : "");
      v.mode = "room";
    };
    head
      .child(button("room-edit", "設定", () => edit("room.update")))
      .child(button("room-thread", "＋ スレッド", () => edit("room.thread")))
      .child(
        button("room-stop", "全員停止", (cx) =>
          v.confirmAction(
            cx,
            "room.stop",
            { room: v.room.id },
            "このグループの全員の処理と保留中の依頼を停止しますか？",
          ),
        ),
      );
  }
  if (!v.room && ch.kind !== "home")
    head.child(
      button("rename", "名前", () => {
        i.rename.set_value(ch.title);
        v.renaming = !v.renaming;
      }),
    );
  if (!v.room && ch.kind !== "home")
    head.child(
      button("close", ch.closed ? "再開" : "閉じる", (cx) => v.request(cx, "chat.close", { chat: v.cid })),
    );
  if (!v.room && ch.kind === "home")
    head.child(button("connectors", "連携", (cx) => openConnectors(v, cx, b.id)));
  if (!v.room) head.child(button("settings", "設定", (cx) => v.loadEditor(cx)));
  body.child(head);
  if (ch.kind === "chat" && ch.cwd !== b.home)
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
  if (ch.kind === "worker") {
    const space = spaces().find((s) => v.matchesSpace(s) && s.folder === ch.cwd);
    body.child(
      row()
        .px(10)
        .child(button("parent", "親の会話", (cx) => v.select(cx, ch.parent, ch.item)))
        .child(
          button(
            "worktree",
            "作業場所を開く",
            () =>
              !v.host.primary && !v.host.machine ? v.error = "この作業場所は " + v.host.name + " で開いてください。" : space
                ? run("space.select", { id: space.id })
                : run("space.new", { name: ch.title, folder: ch.cwd, machine: v.host.machine || "" }),
            "raised",
          ).tooltip(ch.cwd),
        )
        .child(button("copy-path", "コピー", (cx) => cx.write_to_clipboard(ch.cwd))),
    );
  }
  if (v.room) {
    const main = v.room.main;
    if (main) {
      const parent = v.data.chats.find((c) => c.room === main && !c.closed);
      if (parent) body.child(button("room-main", "‹ 元のグループ", (cx) => v.select(cx, parent.id)));
    }
    const seats = v.data.chats.filter(
      (c) => !c.closed && c.room === v.room.id && !v.data.bots.find((b) => b.id === c.bot).archived,
    );
    body.child(
      row()
        .flex_wrap()
        .px(10)
        .children(
          seats.map((c) =>
            recipient(
              v,
              v.data.bots.find((b) => b.id === c.bot),
            ),
          ),
        ),
    );
    const audience =
      v.room.mode === "all" ? "全員" : v.data.bots.find((b) => b.id === v.room.mode)?.name || "@名前で指定";
    body.child(small("既定の宛先　" + audience).px(13));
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
        line.child(button("peek-" + b.id, "端末", () => run("terminal.peek", { terminal: term.remote || term.address })));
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
  body.child(entries(v));
  if (!v.room && (ch.queued || (ch.running && !term && !v.data.separateCore)))
    body.child(button("wake", "保留中の依頼を確認・再開", (cx) => v.request(cx, "wake", { chat: v.cid })));
  if (ch.closed || (b.paused && !v.room))
    return body.child(small(ch.closed ? "閉じた会話です。" : "受付を一時停止しています。").p(15));
  const box = card()
    .id("composer")
    .gap(4)
    .on_drop((e, cx) => {
      try {
        if (v.host.machine) throw Error("このマシンのファイルを別ホストには添付できません。");
        for (const path of e.paths) {
          const file = hostPath(path, v.host);
          if (!v.files.includes(file)) v.files.push(file);
        }
      } catch (e) {
        v.error = String(e);
      }
      cx.notify();
    })
    .child(field(i.message, 3).border_0().bg(t.surface));
  for (const [ix, file] of v.files.entries())
    box.child(button("file-" + ix, clip("×   " + file), () => v.files.splice(ix, 1)));
  const foot = row()
    .child(
      button("attach", "＋", (cx) =>
        cx.spawn(async (c) => {
          try {
            if (v.host.machine) throw Error("このマシンのファイルを別ホストには添付できません。");
            const files = await pickFiles({ multiple: true, prompt: "資料を選択" });
            for (const f of files || []) {
              const file = hostPath(f, v.host);
              if (v.files.includes(file)) continue;
              v.files.push(file);
            }
          } catch (e) {
            v.error = String(e);
          }
          c.notify();
        }),
      ),
    )
    .child(clip(v.room ? "グループ" : ch.agent + (ch.model ? " · " + ch.model : "")))
    .child(
      button(
        "send",
        v.busy
          ? "処理中…"
          : ch.running
            ? ch.agent === "codex" && b.follow === "steer"
              ? "実行中に追記"
              : "順番待ちに追加"
            : "送信 ↑",
        (cx) => v.send(cx),
        "primary",
      ),
    );
  return body.child(col().px(14).pb(12).child(box.child(foot)));
}

export function automations(v) {
  const i = v.inputs;
  const pane = scroll("automations")
    .p(18)
    .gap(13)
    .child(
      row()
        .child(title("オートメーション"))
        .child(fill())
        .child(button("back", "戻る", () => v.dismiss())),
    );
  if (v.bot) {
    const b = v.bot,
      bot = b.id;
    const saved = v.data.lookPolicies?.find((r) => r.bot === bot);
    const policy = saved
      ? JSON.parse(saved.policy)
      : { every: "every-4h", weekdaysOnly: true, on: false, focus: "" };
    const look = card().child(
      row()
        .child(avatar(b, 30))
        .child(clip(b.name + "　·　仕事の提案と記憶"))
        .child(button("history-all", "実行履歴", (cx) => v.openRecords(cx, "jobs"), "raised")),
    );
    if (v.agentOptions?.find((a) => a.agent === b.agent)?.readOnly === false)
      look.child(small("この実行環境では、この Agent の読み取り専用実行を利用できません。"));
    else {
      look.child(
        row()
          .flex_wrap()
          .child(
            button(
              "look-now",
              "仕事を探す",
              (cx) => v.request(cx, "bots.lookAround.lookNow", { bot }),
              "raised",
            ),
          )
          .child(
            button(
              "tidy-now",
              "記憶の整理案を作る",
              (cx) => v.request(cx, "bots.tidyUp.now", { bot }),
              "raised",
            ),
          )
          .child(
            button("look-config", saved?.enabled ? "自動提案　オン" : "自動提案　オフ", () => {
              v.lookBot = v.lookBot === bot ? null : bot;
              v.lookEvery = policy.every;
              v.lookWeekdays = policy.weekdaysOnly;
              i.focus.set_value(policy.focus);
            }),
          ),
      );
      if (v.lookBot === bot) {
        look
          .child(field(i.focus))
          .child(
            row()
              .flex_wrap()
              .children(
                [
                  ["every-2h", "2時間おき"],
                  ["every-4h", "4時間おき"],
                  ["twice-daily", "朝と午後"],
                  ["mornings", "毎朝"],
                ].map(([key, label]) =>
                  button(
                    "look-" + key,
                    label,
                    () => {
                      v.lookEvery = key;
                    },
                    v.lookEvery === key ? "selected" : "quiet",
                  ),
                ),
              ),
          )
          .child(
            row()
              .child(
                button("weekday", (v.lookWeekdays ? "☑ " : "☐ ") + "平日だけ", () => {
                  v.lookWeekdays = !v.lookWeekdays;
                }),
              )
              .child(fill())
              .children(
                [false, true].map((on) =>
                  button(
                    "policy-" + on,
                    on ? "有効にする" : "オフにする",
                    (cx) =>
                      v.request(
                        cx,
                        "bots.lookAround.set",
                        { bot, on, every: v.lookEvery, weekdaysOnly: v.lookWeekdays, focus: i.focus.value() },
                        () => {
                          v.lookBot = null;
                        },
                      ),
                    on ? "primary" : "quiet",
                  ),
                ),
              ),
          );
      }
    }
    pane.child(look);
  }
  const proposals = v.fleet.settings ? [] : v.data.suggestions || [];
  if (proposals.length)
    pane.child(
      row()
        .child(title("次の候補　" + proposals.length + " 件"))
        .child(fill())
        .child(
          button("proposals", v.foldProposals ? "表示する" : "たたむ", () => {
            v.foldProposals = !v.foldProposals;
          }),
        ),
    );
  if (!v.foldProposals) {
    for (const proposal of proposals) {
      const bot = v.data.bots.find((b) => b.id === proposal.bot);
      pane.child(
        card()
          .child(title(bot.name + (proposal.kind === "tidy" ? " · 記憶の更新案" : " · 仕事の提案")))
          .when(!!proposal.title, (e) => e.child(title(proposal.title)))
          .when(!!proposal.why, (e) => e.child(small(proposal.why)))
          .when(!!proposal.link, (e) => e.child(small(proposal.link)))
          .child(div().child(proposal.body))
          .when(!proposal.seen, (e) =>
            e.child(
              button("read-" + proposal.id, "ここまで確認済みにする", (cx) =>
                v.request(cx, "bots.upNext.seen", { bot: proposal.bot, through: proposal.id }),
              ),
            ),
          )
          .when(proposal.kind !== "tidy", (e) =>
            e.child(
              button(
                "start-" + proposal.id,
                "開始",
                (cx) => {
                  const home = v.data.chats.find((c) => c.kind === "home" && c.bot === proposal.bot);
                  if (!home) return;
                  v.request(
                    cx,
                    "bots.suggestions.start",
                    { botId: bot.id, suggestionId: String(proposal.id) },
                    (r, c) => {
                      v.select(c, home.id);
                      const prev = i.message.value();
                      i.message.set_value(prev ? prev + "\n" + r.ask : r.ask);
                    },
                  );
                },
                "primary",
              ),
            ),
          )
          .child(
            row()
              .child(
                button("dismiss-" + proposal.id, "見送る", (cx) =>
                  v.request(
                    cx,
                    proposal.kind === "tidy" ? "suggestion.dismiss" : "bots.suggestions.dismiss",
                    { id: proposal.id, bot: proposal.bot },
                  ),
                ),
              )
              .child(
                button(
                  "accept-" + proposal.id,
                  "採用",
                  (cx) =>
                    v.confirmAction(
                      cx,
                      "suggestion.accept",
                      { id: proposal.id },
                      proposal.kind === "tidy"
                        ? "元の記憶を履歴に残し、新しい内容に更新しますか？"
                        : "予定の仕事として登録しますか？",
                    ),
                  "raised",
                ),
              ),
          ),
      );
    }
  }
  const timer = v.data.timer;
  const active =
    timer &&
    (v.data.separateCore || v.terms.some(
      (t) => t.address === timer.address && t.state === "live" && t.labels?.bots_timer === timer.token,
    ));
  pane.child(
    small(
      v.data.features?.automations === false || v.data.features?.bots === false
        ? "予定の実行は停止中です。「Mods 設定」で Bots とオートメーションを有効にしてください。"
        : active
        ? "hc で実行中。タブを閉じてもオンの予定が動きます。"
        : "Bots タブが開いている間に 実行環境の時刻で実行します。作成時はオフです。",
    ),
  );
  if (
    active || v.data.github?.connected ||
    v.data.chats.some((c) => c.resume_at) ||
    v.data.bots.some((b) => b.auto_tidy && !b.paused && !b.archived) ||
    v.data.jobs.some((j) => j.enabled && j.days !== "event") ||
    v.data.items.some((x) => x.state === "waiting" && !x.checked)
  )
    pane.child(
      button(
        "timer",
        active ? "タブを開いている間だけに戻す" : "タブを閉じても実行する",
        (cx) =>
          v.confirmAction(
            cx,
            "timer.set",
            { enabled: !active },
            active
              ? "予定を確認する専用端末を停止しますか？"
              : "hc で端末を1つ起動し、オンの予定をタブを閉じた後も実行しますか？",
          ),
        "raised",
      ),
    );
  const options = v.data.chats.filter(
    (c) =>
      !c.closed &&
      ["home", "chat", "group"].includes(c.kind) &&
      v.data.bots.some((b) => b.id === c.bot && !b.archived),
  );
  const target =
    options.find((c) => c.id === (v.jobChat || v.cid)) ||
    options.find((c) => c.id === v.chat?.parent) ||
    options.find((c) => c.kind === "home" && c.bot === v.bot?.id) ||
    options[0];
  const agent = v.data.bots.find((b) => b.id === target?.bot);
  if (!target || !agent) {
    pane.child(small("予定を追加するには、実行するボットと会話が必要です。"))
      .child(button("auto-new-bot", "＋ 新規ボット", () => v.edit(null), "raised"));
  } else {
    if (!v.editJob) {
      pane.child(
        button(
          "change-job-chat",
          "実行する会話　" + agent.name + "  ·  " + target.title + (v.pickJobChat ? "  ▴" : "  ▾"),
          () => {
            v.pickJobChat = !v.pickJobChat;
          },
        ),
      );
      if (v.pickJobChat)
        pane.child(
          row(3)
            .flex_wrap()
            .children(
              options.map((c) =>
                button(
                  "target-" + c.id,
                  v.data.bots.find((b) => b.id === c.bot).name + "  ·  " + c.title,
                  () => {
                    v.jobChat = c.id;
                    v.jobKind = "normal";
                    v.jobItem = null;
                    v.pickJobChat = false;
                  },
                  target.id === c.id ? "selected" : "quiet",
                ),
              ),
            ),
        );
    } else
      pane.child(
        button("cancel-job-edit", "編集を取り消す", () => {
          v.editJob = null;
          v.jobKind = "normal";
          v.jobItem = null;
          i.job.set_value("");
          i.prompt.set_value("");
        }),
      );
    pane.child(
      card()
        .child(title(agent.name + "  ·  " + target.title))
        .child(
          row(4)
            .flex_wrap()
            .children(
              [
                ["normal", "定期実行"],
                ...(target.kind === "home" &&
                v.agentOptions?.find((a) => a.agent === target.agent)?.readOnly !== false
                  ? [
                      ["look", "仕事の提案"],
                      ["tidy", "記憶の整理"],
                    ]
                  : []),
              ].map(([k, label]) =>
                button(
                  "kind-" + k,
                  label,
                  () => {
                    v.jobKind = k;
                    v.jobItem = null;
                  },
                  v.jobKind === k ? "selected" : "quiet",
                ),
              ),
            ),
        )
        .when(v.jobKind !== "normal", (e) => e.child(small("提案は確認して採用するまで反映されません。")))
        .child(form("名前", i.job))
        .child(form("実行内容", i.prompt, 3))
        .child(
          form(
            {
              cron: "分 時 日 月 曜日（例 0 9 * * 1-5）",
              rrule: "RRULE（例 FREQ=WEEKLY;BYDAY=MO,WE;BYHOUR=9）",
              once: "実行日時　YYYY-MM-DD HH:MM",
              event: "イベント名（例 github.workflow_finished）",
            }[v.days] || "時刻",
            i.at,
          ),
        )
        .child(
          row()
            .flex_wrap()
            .children(
              [
                ["hourly", "毎時（分のみ使用）"],
                ["daily", "毎日"],
                ["weekdays", "平日"],
                ["weekly", "月曜"],
                ["cron", "cron"],
                ["rrule", "RRULE"],
                ["once", "1回だけ"],
                ["event", "イベント"],
              ].map(([id, name]) =>
                button(
                  id,
                  name,
                  () => {
                    v.days = id;
                  },
                  v.days === id ? "selected" : "quiet",
                ),
              ),
            ),
        )
        .child(form("タイムゾーン（例 Asia/Tokyo）", i.timezone))
        .child(
          button(
            "catchup",
            v.catchup ? "☑ 過去24時間の実行漏れを1回補う" : "☐ 過去24時間の実行漏れを1回補う",
            () => {
              v.catchup = !v.catchup;
            },
          ),
        )
        .when(v.jobKind === "normal", (e) =>
          e.child(
            row()
              .flex_wrap()
              .children(
                v.data.items
                  .filter(
                    (x) => x.chat === target.id && !x.personal && !["done", "canceled"].includes(x.state),
                  )
                  .map((x) =>
                    button(
                      "jobitem-" + x.id,
                      clip("#" + x.id + " " + x.title),
                      () => {
                        v.jobItem = v.jobItem === x.id ? null : x.id;
                      },
                      x.id === v.jobItem ? "selected" : "quiet",
                    ),
                  ),
              ),
          ),
        )
        .child(
          button(
            "job-create",
            v.editJob ? "変更を保存" : "追加",
            (cx) =>
              v.request(
                cx,
                v.editJob ? "job.edit" : "job.add",
                {
                  chat: target.id,
                  title: i.job.value(),
                  prompt: i.prompt.value(),
                  at: i.at.value(),
                  days: v.days,
                  timezone: i.timezone.value().trim(),
                  timezoneExplicit: !!i.timezone.value().trim(),
                  catchup: !!v.catchup,
                  job: v.editJob,
                  kind: v.jobKind,
                  item: v.jobItem,
                },
                () => {
                  v.editJob = null;
                  v.jobItem = null;
                  i.job.set_value("");
                  i.prompt.set_value("");
                },
              ),
            "primary",
          ),
        ),
    );
  }
  for (const j of v.data.jobs) {
    const ch = v.data.chats.find((c) => c.id === j.chat);
    const b = v.data.bots.find((b) => b.id === ch.bot);
    pane.child(
      card()
        .child(
          row()
            .child(avatar(b))
            .child(clip(b.name + " / " + j.title))
            .child(
              badge(
                ["cron", "rrule", "event", "once"].includes(j.days)
                  ? j.at
                  : j.days === "hourly"
                    ? "毎時 " + j.at.slice(3) + " 分"
                    : j.at + " " + { daily: "毎日", weekdays: "平日", weekly: "毎週月曜" }[j.days],
              ),
            ),
        )
        .child(div().child(j.prompt))
        .child(button("history-" + j.id, "過去の実行をすべて見る", (cx) => v.openRecords(cx, "jobs", j.id)))
        .children(
          (v.data.executions || [])
            .filter((x) => x.job === j.id && ["sent", "failed", "canceled"].includes(x.delivery))
            .slice(0, 3)
            .map((x) =>
              button("rerun-" + x.id, "実行 #" + x.id + " の依頼文で再実行", (cx) =>
                v.confirmAction(
                  cx,
                  "job.rerun",
                  { job: j.id, execution: x.id },
                  "次の依頼を同じ会話で再実行しますか？　" + x.prompt.slice(0, 180),
                ),
              ),
            ),
        )
        .children(
          (v.data.executions || [])
            .filter((x) => x.job === j.id && ["running", "queued"].includes(x.delivery))
            .map((x) =>
              button(
                "job-cancel-" + x.id,
                "実行 #" + x.id + " を取り消す",
                (cx) =>
                  v.confirmAction(
                    cx,
                    "job.cancel",
                    { job: j.id, execution: x.id },
                    "実行を取り消しますか？ 反映された操作は元に戻りません。",
                  ),
                "warn",
              ),
            ),
        )
        .child(
          small(
            (j.timezone || hostName(v.host)) + (j.catchup ? " · 実行漏れを補う" : "") + (j.item ? " · #" + j.item : ""),
          ),
        )
        .when(
          options.some((c) => c.id === j.chat),
          (e) =>
            e.child(
              button("edit-job-" + j.id, "編集", () => {
                v.jobChat = j.chat;
                v.pickJobChat = false;
                v.editJob = j.id;
                i.job.set_value(j.title);
                i.prompt.set_value(j.prompt);
                i.at.set_value(j.at);
                v.days = j.days;
                i.timezone.set_value(j.timezone);
                v.catchup = !!j.catchup;
                v.jobKind = j.kind;
                v.jobItem = j.item;
              }),
            ),
        )
        .children(
          (v.data.executions || [])
            .filter((x) => x.job === j.id)
            .slice(0, 4)
            .map((x) =>
              small(
                dateTime(x.created) +
                  "　" +
                  ({ skipped_missed: "猶予時間を超過", skipped_precheck: "事前確認で保留" }[x.status] ||
                    { sent: "終了", canceled: "取消", failed: "失敗", queued: "待機中", running: "実行中" }[
                      x.delivery
                    ] ||
                    x.delivery) +
                  (x.error ? "　" + x.error : ""),
              ),
            ),
        )
        .child(
          small(
            j.last_run
              ? "前回の予定  " +
                  (j.last_run.startsWith("at-") ? dateTime(Number(j.last_run.slice(3))) : j.last_run)
              : "定時実行なし",
          ),
        )
        .when(!!j.enabled && !!j.next_run, (e) =>
          e.child(
            small(
              "次回の予定　" +
                dateTime(j.next_run) +
                (j.wake_at > j.next_run
                  ? "　開始予定　" +
                    stamp(j.wake_at) +
                    ":" +
                    String(new Date(j.wake_at).getSeconds()).padStart(2, "0")
                  : ""),
            ),
          ),
        )
        .child(
          row()
            .flex_wrap()
            .child(
              button(
                "toggle-" + j.id,
                j.enabled ? "オン" : "オフ",
                (cx) => v.request(cx, "job.toggle", { job: j.id }),
                j.enabled ? "selected" : "raised",
              ),
            )
            .child(button("run-" + j.id, "今すぐ実行", (cx) => v.request(cx, "job.run", { job: j.id })))
            .child(button("view-" + j.id, "会話へ", (cx) => v.select(cx, j.chat)))
            .child(
              button(
                "remove-" + j.id,
                "削除",
                (cx) =>
                  v.confirmAction(
                    cx,
                    "job.remove",
                    { job: j.id },
                    "この予定を削除しますか？ 会話は残ります。",
                  ),
                "warn",
              ),
            ),
        ),
    );
  }
  return pane;
}

function openActivity(v, cx, before = null) {
  v.mode = "activity";
  v.activityPage = before;
  v.reload(cx);
}

function activity(v) {
  const result = v.data.activity;
  const pane = scroll("activity").p(20).gap(10);
  const rows = result?.events || [];
  const unread = rows.filter((x) => x.seen < x.updated);
  const bar = row()
    .child(title("仕事の履歴"))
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
  pane.child(bar);
  if (!rows.length) pane.child(small(result ? "表示する履歴がありません。" : "読み込み中…"));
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
        .child(div().child((e.kind === "state" ? names[e.body] || e.body : e.body).slice(0, 250)))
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
        .child(title("対応が必要な仕事"))
        .child(button("activity-view", "仕事の履歴", (cx) => openActivity(v, cx), "raised"))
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
