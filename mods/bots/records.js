import { adoptionRequest } from "./chat-list.js";
import { profileOrigin } from "./profile.js";
import { confirmWorkerStop, retryWorkerStop, workerOrigin } from "./work-view.js";
import { noteAction } from "./note-edits.js";
import { run, spaces } from "herdr";
import { div } from "gpui-kit";
import {
  row,
  col,
  fill,
  title,
  small,
  clip,
  field,
  form,
  scroll,
  button,
  theme,
  card,
  avatar,
  badge,
} from "./ui.js";
import { canRerun, openRun } from "./automation-history.js";
import { announceJob } from "./automation-rows.js";
import { resendState, pendingJob, runJob, scheduleOrigin, sameJob } from "./automation-actions.js";
import { dateTime, sendAgainTarget, sameMailView } from "./model.js";

function memory(v, pane, d) {
  const bot = v.bot.id,
    i = v.inputs,
    sel = v.editFact;
  const send = v.recordNotes || noteAction(v, bot);
  const changes = d.changes || [];
  const show = () => {
    v.memoryHistory = !v.memoryHistory;
    v.memoryHistoryPage = 0;
  };
  if (v.memoryHistory) {
    const index = v.memoryHistoryPage || 0;
    pane.child(
      row()
        .child(title("記憶の変更履歴"))
        .child(fill())
        .child(button("back-to-facts", "記憶に戻る", show, "raised")),
    );
    pane.child(button("settings-history", "設定で履歴を開く", (c) => v.loadEditor(c,"memory-history")));
    if (!changes.length) pane.child(small("変更はまだありません。"));
    for (const entry of changes.slice(index, index + 10)) {
      const names = {
        owner: "自分",
        bot: "Bot",
        chat: "会話",
        undo: "取り消し",
        kept: "元の内容を維持",
        tidy: "整理",
      };
      const heading = row()
        .child(small(dateTime(entry.at) + "　" + (entry.chat || names[entry.by.kind] || "変更")))
        .child(fill());
      if (entry.undoable)
        heading.child(
          button(
            "undo-change-" + entry.id,
            "この変更を取り消す",
            (cx) => {
              v.confirm = {
                message: "指定した変更だけを取り消します。後から編集した記憶は残ります。",
                save: (c) =>
                  send(
                    c,
                    "bots.memory.undo",
                    { botId: bot, id: entry.id, memoryHash: d.memoryHash },
                    (r) => {
                      if (!r.undone) v.error = "後から変更済みのため、戻せる記憶がありません。";
                    },
                  ),
              };
            },
            "raised",
          ),
        );
      const box = card().gap(4).child(heading);
      for (const [key, label] of [
        ["added", "追加"],
        ["removed", "削除"],
      ]) {
        for (const line of entry.change[key])
          box.child(
            row()
              .child(badge(label, key === "added" ? theme().done : theme().blocked))
              .child(div().flex_1().child(line.line)),
          );
      }
      if (!entry.undoable) box.child(small("非表示の内容があるため取り消せません。"));
      pane.child(box);
    }
    const nav = row().child(small("直近90日間の変更"));
    if (index > 0)
      nav.child(
        button("newer-history", "新しい変更", () => {
          v.memoryHistoryPage -= 10;
        }),
      );
    if (index + 10 < changes.length)
      nav.child(
        button("older-history", "以前の変更", () => {
          v.memoryHistoryPage += 10;
        }),
      );
    pane.child(nav);
    return;
  }
  const edit = (cx, op, extra) =>
    send(cx, op, { bot, memoryHash: d.memoryHash, ...extra }, (r) => {
      if (r.alreadyInMemory) v.error = "すでに記憶されています。";
      v.editFact = null;
      i.fact.set_value("");
    });
  const controls = card()
    .child(title(sel ? "記憶を編集" : "記憶を追加"))
    .child(
      row()
        .child(field(i.fact).flex_1())
        .child(
          button(
            "save-fact",
            sel ? "変更を保存" : "追加",
            (cx) => edit(cx, "bots.memory.edit", { line: sel?.line, fact: sel?.text, text: i.fact.value() }),
            "primary",
          ),
        ),
    );
  if (sel)
    controls.child(
      button("cancel-fact", "編集をやめる", () => {
        v.editFact = null;
        i.fact.set_value("");
      }),
    );
  const rev = d.history.find((r) => r.file === "MEMORY.md");
  if (rev?.after_hash === d.memoryHash && rev?.after_hash) {
    const tidy = d.tidy?.revision === rev.id && d.tidy.state === "accepted";
    controls.child(
      button(
        "undo-fact",
        (tidy ? "直前の整理" : "直前の編集") + "を取り消す　" + dateTime(rev.created),
        (cx) =>
          (v.confirm = {
            message: "直前の状態へ記憶を戻しますか？",
            save: (c) => send(c, tidy ? "bots.tidyUp.undo" : "bots.memory.undo",
              { bot, id: rev.id, memoryHash: d.memoryHash }),
          }),
      ),
    );
  }
  pane.child(controls.child(button("memory-changes", "変更履歴　" + changes.length, show, "raised")));
  const t = d.tidyUp;
  if (t?.setting && v.agentOptions?.find((a) => a.agent === v.bot.agent)?.readOnly !== false) {
    const s = t.setting;
    const change = (cx, patch) =>
      send(cx, "bots.update", { botId: bot, updates: { tidyUp: patch } });
    const adjust = (cx, n) => {
      const [h, m] = s.at.split(":").map(Number),
        min = (h * 60 + m + n + 1440) % 1440;
      change(cx, {
        at: String(Math.floor(min / 60)).padStart(2, "0") + ":" + String(min % 60).padStart(2, "0"),
      });
    };
    const row1 = row()
      .flex_wrap()
      .child(title("自動整理"))
      .child(
        button(
          "auto-tidy",
          s.on ? "有効" : "停止中",
          (cx) => change(cx, { on: !s.on }),
          s.on ? "primary" : "raised",
        ),
      );
    if (s.on)
      row1
        .child(
          button(
            "tidy-frequency",
            s.every === "week" ? "週に1回" : "毎晩",
            (cx) => change(cx, { every: s.every === "week" ? "night" : "week" }),
            "raised",
          ),
        )
        .child(button("tidy-before", "−30分", (cx) => adjust(cx, -30)))
        .child(div().child(s.at))
        .child(button("tidy-after", "＋30分", (cx) => adjust(cx, 30)));
    const details = card().child(row1);
    if (s.on)
      details.child(
        small(
          t.running
            ? "整理中"
            : v.data.timer?.address
              ? "前回以降の会話があれば、指定時刻から1時間以内に整理を始めます。"
              : "タブを開いている間、前回以降の会話を対象に整理します。",
        ),
      );
    if (t.error) details.child(small(t.error));
    pane.child(details);
  }
  pane.child(
    row()
      .child(title("長期記憶　" + d.facts.length + " 件"))
      .child(fill())
      .child(button("open-profile", "全文と編集履歴", (cx) => v.loadEditor(cx,"memory"), "raised"))
      .when(!!t?.setting?.on && !t.running && !v.bot.paused && v.agentOptions?.find((a) => a.agent === v.bot.agent)?.readOnly !== false, (e) =>
        e.child(
          button(
            "tidy",
            "整理案を作る",
            (cx) =>
              send(cx, "bots.tidyUp.now", { bot }, () => {
                v.mode = "auto";
              }),
            "raised",
          ),
        ),
      ),
  );
  for (const f of d.facts) {
    const k = String(f.line);
    pane.child(
      card()
        .gap(4)
        .child(div().child(f.text))
        .child(
          row()
            .child(small([f.date, f.source].filter(Boolean).join("　")))
            .child(fill())
            .child(
              button("edit-" + k, "編集", () => {
                v.editFact = f;
                i.fact.set_value(f.text);
              }),
            )
            .child(
              button(
                "forget-" + k,
                "忘れる",
                (cx) => {
                  v.confirm = {
                    message: "この記憶を削除しますか？\n" + f.text.slice(0, 240),
                    save: (c) => edit(c, "bots.memory.forget", { fact: f.text, line: f.line }),
                  };
                },
                "warn",
              ),
            ),
        ),
    );
  }
}
function mail(v, pane, d) {
  const chat = v.cid,
    i = v.inputs, origin = v.mailOrigin;
  const current = () => sameMailView(v, origin, profileOrigin(v));
  const stale = "接続先または会話が変わりました。「担当間の連絡」を開き直してください。";
  if (!current()) return pane.child(small(stale));
  const who = (id) => {
    const c = v.data.chats.find((c) => c.id === id);
    return v.data.bots.find((b) => b.id === c?.bot)?.name + " · " + c?.title;
  };
  const reply = v.replyTo;
  const box = card().child(title(reply ? "質問に回答" : "担当に連絡"));
  if (reply)
    box
      .child(small(who(reply.source)))
      .child(div().child(reply.body))
      .child(
        button("cancel-reply", "返信をやめる", () => {
          if (current()) v.replyTo = null;
        }),
      );
  else
    box.child(
      row()
        .flex_wrap()
        .children(
          d.roster.map((c) =>
            button(
              "to-" + c.chat,
              c.kind === "worker" ? c.title : c.name,
              () => {
                if (!current()) return;
                v.setRecipients(
                  v.mailTarget?.includes(c.chat)
                    ? v.mailTarget.filter((id) => id !== c.chat)
                    : [...(v.mailTarget || []), c.chat],
                );
              },
              v.mailTarget?.includes(c.chat) ? "selected" : "raised",
            ),
          ),
        ),
    );
  if (reply || v.mailTarget?.length) {
    const split = !reply && v.splitMail;
    if (!reply && (v.mailTarget.length > 1 || split)) {
      box.child(
        row()
          .child(small(split ? "回答をまとめる担当への指示" : "全員に送る本文"))
          .child(fill())
          .child(
            button(
              "split-mail",
              split ? "共通の本文に戻す" : "担当ごとに依頼を分ける",
              () => {
                v.splitMail = !v.splitMail;
                v.setRecipients(v.mailTarget);
              },
              "raised",
            ),
          ),
      );
    }
    box.child(field(i.mail, 2));
    if (split)
      for (const id of v.mailTarget) {
        box.child(small(who(id))).child(field(v.recipientNotes[id], 2));
      }
    if (!reply)
      box.child(
        button(
          "manual-reply",
          v.manualReply ? "☑ 手動での回答を待つ" : "☐ 手動での回答を待つ",
          () => {
            v.manualReply = !v.manualReply;
          },
          v.manualReply ? "selected" : "quiet",
        ).tooltip(
          "相手のAIを起動せず、相手側の「担当間の連絡」で人が回答します。回答がそろうと依頼元のAIに渡します。",
        ),
      );
    const post = (cx, cmd) => {
      if (!current()) { v.error = stale; return; }
      v.request(
        cx,
        "orchestration." + cmd,
        {
          ...origin.destination,
          chat,
          message: reply?.id,
          manual: cmd === "ask" && !!v.manualReply,
          targets: split
            ? v.mailTarget.map((id) => ({ chat: id, body: v.recipientNotes[id].value() }))
            : v.mailTarget,
          body: i.mail.value(),
        },
        () => {
          if (!current()) return;
          i.mail.set_value("");
          v.manualReply = false;
          v.setRecipients([]);
          v.replyTo = null;
        },
      );
    };
    box.child(
      reply
        ? button("answer", "回答を送信", (cx) => post(cx, "reply"), "primary")
        : row()
            .child(
              small("選択した " + (v.mailTarget?.length || 0) + " 人に質問し、回答をまとめて受け取ります。"),
            )
            .child(fill())
            .when(!split, (el) => el.child(button("send", "知らせる", (cx) => post(cx, "send"), "raised")))
            .child(button("ask", "質問する", (cx) => post(cx, "ask"), "primary")),
    );
  } else box.child(small(d.roster.length ? "宛先を選択してください。" : "連絡できる担当がいません。"));
  pane.child(box).child(title("連絡の履歴"));
  for (const m of d.messages) {
    const incoming = m.chat === chat;
    const state =
      m.purpose === "superseded" ? "回答済みの通知" :
      { answered: "回答済み", stopped: "停止", failed: "失敗", dropped: "打ち切り", unanswered: "回答なし" }[m.outcome] ||
      (m.role === "peer" && m.delivery === "saved"
        ? "手動回答待ち"
        : m.role === "notice"
          ? "通知"
          : m.role === "report"
            ? "報告"
            : "回答待ち");
    const line = card()
      .child(
        row()
          .child(badge(state, theme().accent))
          .child(clip((incoming ? "受信　" : "送信　") + who(incoming ? m.source : m.chat)))
          .child(small("依頼 #" + m.root + "　" + dateTime(m.created))),
      )
      .child(div().child(m.body));
    if (m.answer) line.child(small("返答")).child(div().child(m.answer));
    if (incoming && m.role === "peer" && !m.outcome && ["sent", "saved"].includes(m.delivery))
      line.child(
        button("reply-" + m.id, "回答する", () => {
          if (current()) v.replyTo = m;
        }),
      );
    pane.child(line);
  }
}
function jobs(v, pane, d) {
  const active = v.data.jobs.find((j) => j.id === v.book.job);
  pane.child(
    row()
      .child(title(active?.title || "すべての実行"))
      .child(fill())
      .child(
        button("back-auto", "オートメーションへ", () => {
          v.mode = "auto";
        }),
      ),
  );
  if (!d.executions.length) pane.child(small("実行記録がありません。"));
  for (const x of d.executions) {
    const origin = scheduleOrigin(v);
    const ch = v.data.chats.find((c) => c.id === x.chat);
    const job = v.data.jobs.find((j) => j.id === x.job);
    const manage = (cx,method,prompt) => {
      if (job && sameJob(v,job,origin))
        v.confirmAction(cx,method,{job:x.job,execution:x.id,expectedVersion:job.version,
          ...origin.params},prompt);
    };
    const project = v.data.projectJobs?.find((p) => p.id === x.chat || p.id === job?.chat);
    const label =
      { pending: "待機中", dispatching: "起動中", dispatched: "実行中" }[x.runStatus] ||
      { skipped_missed: "猶予時間を超過", skipped_precheck: "事前確認で保留" }[x.status] ||
      { sent: "完了", running: "実行中", queued: "待機中", canceled: "中止", failed: "失敗" }[x.delivery] ||
      x.delivery;
    const line = card()
      .child(
        row()
          .child(badge(label, theme().accent))
          .child(
            clip(
              "#" +
                x.id +
                "　" +
                (job?.title || "削除した予定") +
                " · " +
                (ch?.title || (project ? "プロジェクト" : "会話なし")),
            ),
          )
          .child(small(dateTime(x.created))),
      )
      .child(div().child(x.prompt));
    if (x.result) line.child(small("結果")).child(div().child(x.result));
    if (x.error) line.child(small(x.error, theme().blocked));
    const actions = row();
    if (ch)
      actions.child(
        button("chat-" + x.id, "会話へ", (cx) => {
          v.select(cx, x.chat);
          v.page = (x.result_id || x.message) + 1;
          v.reload(cx);
        }),
      );
    actions.child(fill());
    if (job) actions.child(button("record-run-"+x.id,"実行を開く",cx=>{
      if(sameJob(v,job,origin)) openRun(v,cx,x.job,x.id);
    }));
    if (x.runStatus === "dispatched")
      actions.child(
        button(
          "cancel-" + x.id,
          "中止",
          (cx) => manage(cx, "automation.cancelRun", "実行の記録を中止しますか？ 会話での作業は続きます。"),
          "warn",
        ),
      );
    else if (!["queued", "running", "held"].includes(x.delivery)) {
      const again=resendState(v,x,sendAgainTarget(x));
      if (again?.text) actions.child(small(again.text));
      else if (again?.send) actions.child(button("again-"+x.id,"同じ依頼を再送",again.send));
      if (canRerun(job,x)) actions.child(button("rerun-"+x.id,
        pendingJob(v,job,String(x.id))?"再実行中…":"再実行",()=>{
          if(!sameJob(v,job,origin) || pendingJob(v,job,String(x.id))) return;
          v.confirm={message:"現在の設定で再実行しますか？",yes:"再実行",
            save:c=>runJob(v,c,job,origin,announceJob,String(x.id))};
        },"raised"));
    }
    pane.child(line.child(actions));
  }
}
function workers(v, pane, d) {
  const book = v.book, parent = v.chat?.parent || v.cid;
  if (retryWorkerStop(v, parent))
    pane.child(button("retry-worker-stop", "停止結果を再確認", (cx) => retryWorkerStop(v, parent, cx), "warn"));
  if (!d.dispatches.length) pane.child(small("この会話には Worker の委任記録がありません。"));
  for (const x of d.dispatches) {
    const key = { ...workerOrigin(v), expectedParent: x.parent, id: x.id, worker: x.worker, settled: x.settled };
    const actions = row()
      .child(button("worker-" + x.id, "会話へ", (cx) => v.select(cx, x.worker)))
      .child(fill());
    if (x.ended)
      actions.child(
        button(
          "ack-" + x.id,
          x.acknowledged ? "未確認に戻す" : "確認済みにする",
          (cx) => v.request(cx, "worker.ack", { ...key, ack: !x.acknowledged }),
          "raised",
        ),
      );
    else
      actions.child(
        button(
          "stop-" + x.id,
          "停止",
          () => confirmWorkerStop(v, x, x.title, key,
            () => v.mode === "records" && v.book === book && v.data.book?.tab === "workers" &&
              v.data.book?.before === book.before, () => v.data.book?.dispatches || []),
          "warn",
        ),
      );
    pane.child(
      card()
        .child(
          row()
            .child(title("#" + x.id + "　" + x.title))
            .child(fill())
            .child(small(dateTime(x.created))),
        )
        .child(div().child(x.summary || "報告待ち"))
        .child(actions),
    );
  }
}
function manage(v, pane, d) {
  const b = v.bot;
  const home = v.data.chats.find((c) => c.bot === b.id && c.kind === "home");
  pane.child(title("利用できる Agent")).child(
    row()
      .flex_wrap()
      .children(
        d.agents.map((a) =>
          badge(
            a.agent + "　" + (a.installed ? "検出" : "未検出"),
            a.installed ? theme().accent : theme().muted,
          ).tooltip(a.path || ""),
        ),
      ),
  );
  const request = adoptionRequest(v,home);
  if (request) {
    pane.child(
      button(
        "adopt",
        "今の会話をホームにする",
        (cx) =>
          v.confirmAction(
            cx,
            "bots.chats.adoptContinuedHome",
            request,
            request.expectedAgent === b.agent ? "この会話をホームに切り替えますか？ 元のホームは通常の会話として残ります。" :
              "この会話をホームにし、Bot の Agent を " + request.expectedAgent + " に変更しますか？ モデル・推論量・速度の既定は解除されます。",
          ),
        "raised",
      ),
    );
  }
  if (d.kickoff)
    pane.child(
      button(
        "greet",
        "初回の紹介を再試行",
        (cx) => {
          if (!v.busy && profileOrigin(v) && v.chat?.kind === "home" && b.id === v.bot?.id)
            v.request(cx, "bots.kickoff.retry", { bot: b.id, expectedChat: v.cid, ...profileOrigin(v) },
              (r) => { if (!r.retried) v.error = "初回メッセージを再送できません。"; });
        },
        "raised",
      ),
    );
  if (d.work.workspaces.length) pane.child(title("引き継いだ作業場所"));
  for (const w of d.work.workspaces) {
    const space = spaces().find((s) => v.matchesSpace(s) && s.id === v.spaceId(w.space));
    pane.child(
      card()
        .child(title(w.title))
        .child(small(w.folder))
        .when(!!w.space && !!space, (el) =>
          el.child(button("go-space-" + w.chat, "Herdr で開く", () => run("space.select", { id: space.id }))),
        )
        .child(div().child(w.goal))
        .child(
          button("forget-" + w.chat, "引継ぎの解除", (cx) =>
            v.confirmAction(
              cx,
              "bots.work.forget",
              { chat: w.chat, bot: b.id, expectedWork: { space: w.space, folder: w.folder, created: w.created, handoff: w.handoff }, ...profileOrigin(v) },
              "作業一覧から外しますか？ 会話とファイルは残ります。",
            ),
          ),
        ),
    );
  }
  pane.child(title("ボットと記録の管理"));
  pane.child(
    card()
      .child(small("ボットと個人の会話を削除します。グループに投稿した発言は残ります。"))
      .child(
        button(
          "bot-delete",
          b.name + " を削除して専用ホームを残す",
          (cx) => v.removeRecords(cx, "bots.delete", { botId: b.id, deleteFolder: false }),
          "raised",
        ),
      )
      .child(
        button(
          "bot-delete-folder",
          "専用ホームも退避して削除",
          (cx) => v.removeRecords(cx, "bots.delete", { botId: b.id, deleteFolder: true }),
          "warn",
        ),
      ),
  );
  pane.child(
    card()
      .child(title("全ボットの計画と連絡"))
      .child(small("通常の会話、記憶、計画に属さない仕事と作業フォルダーは残ります。"))
      .child(
        row()
          .flex_wrap()
          .children(
            [
              ["tasks", "計画内の仕事と委任"],
              ["messages", "担当間の連絡"],
              ["all", "両方と計画本体"],
            ].map(([scope, label]) =>
              button(
                "reset-" + scope,
                label + "を削除",
                (cx) => v.removeRecords(cx, "orchestration.reset", { scope }),
                "warn",
              ),
            ),
          ),
      ),
  );
}
export function records(v) {
  const tab = v.book.tab,
    d = v.data.book;
  const pane = scroll("records-" + tab + "-" + v.book.before)
    .p(18)
    .gap(12)
    .child(
      row()
        .child(avatar(v.bot, 32))
        .child(title(v.bot.name))
        .child(clip(v.chat.title))
        .child(
          button(
            "back",
            "会話に戻る",
            (cx) => {
              v.dismiss();
              if (!v.page) v.toEnd = true;
              v.reload(cx);
            },
            "raised",
          ),
        ),
    )
    .child(
      row()
        .flex_wrap()
        .children(
          [
            ["memory", "記憶"],
            ["mail", "担当間の連絡"],
            ["workers", "Worker の報告"],
            ["jobs", "実行履歴"],
            ["manage", "管理"],
          ].map(([id, label]) =>
            button("log-" + id, label, (cx) => v.openRecords(cx, id), id === tab ? "selected" : "quiet"),
          ),
        ),
    );
  if (!d || d.tab !== tab || d.before !== v.book.before) return pane.child(small("読み込み中"));
  ({ memory, mail, jobs, workers, manage })[tab](v, pane, d);
  const nav = row().child(fill());
  if (v.book.before)
    nav.child(button("latest", "最新へ", (cx) => v.openRecords(cx, tab, v.book.job), "raised"));
  if (d.next)
    nav.child(
      button("older", "さらに前の記録", (cx) => v.openRecords(cx, tab, v.book.job, d.next), "raised"),
    );
  return pane.child(nav);
}
