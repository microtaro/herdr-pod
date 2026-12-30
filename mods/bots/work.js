import { otherBots, askLabel } from "./remote-members.js";
import { permissionChoices } from "./launch-options.js";
import { threadSwitch } from "./thread-tabs.js";
import { projectHome } from "./projects.js";
import { openSchedule } from "./automation-editor.js";
import { rightFrame, fileList, chatList } from "./panel-tabs.js";
import { groupFace, groupMembers } from "./groups.js";
import { div } from "gpui-kit";
import { modelPicker } from "./model-picker.js";
import { itemWalk, workerNote, workerSummary, workerActivity } from "./work-view.js";
import { statusControl } from "./snooze.js";
import { commentFiles, openComment, submitComment } from "./item-comment.js";

import {
  dateTime,
  names,
  sections,
  section,
  defaultFolded,
  groupItems,
  itemPreview,
  activityAt,
  states,
  eventNames,
  status,
} from "./model.js";
import {
  icon,
  col,
  row,
  fill,
  title,
  small,
  clip,
  button,
  field,
  form,
  line,
  scroll,
  avatar,
  badge,
  card,
  statusColor,
  theme,
} from "./ui.js";

function workerRepo(v, bot, project) {
  const entries =
    v.data.projects?.find((x) => x.root === project)?.members.filter((m) => m.git !== false) || [];
  const repo = entries.find(
    (m) => m.path === v.workerRepo?.path && v.workerRepo.bot === bot.id && v.workerRepo.project === project,
  );
  return { entries, repo };
}
function worktreeFields(v, i, bot, chat, project) {
  const section = col(5).child(small(project)).child(field(i.baseBranch)).child(field(i.branchName));
  if (!bot) return section;
  const { entries, repo } = workerRepo(v, bot, project);
  for (const m of entries)
    section.child(
      button("worker-repo-" + m.path, ((repo?.path || project) === m.path ? "✓ " : "") + m.name, () => {
        v.workerRepo = { bot: bot.id, project, path: m.path };
        i.baseBranch.set_value(m.startRef || m.baseBranch || "");
        v.setupReview = null;
      }).tooltip(m.path),
    );
  const target = { bot: bot.id, chat };
  const review = v.setupReview?.chat === chat ? v.setupReview.data : null;
  section.child(
    row(3)
      .flex_wrap()
      .children(
        [
          ["inherit", "既定"],
          ["run", "初期化する"],
          ["skip", "見送る"],
        ].map(([id, label]) =>
          button(
            "init-" + id,
            label,
            () => {
              v.setupMode = id;
            },
            (v.setupMode || "inherit") === id ? "selected" : "quiet",
          ),
        ),
      ),
  );
  if (v.setupMode !== "skip") {
    section.child(
      button("setup-check", "初期化の内容を確認", (cx) =>
        v.request(cx, "workspace.setup", target, (r) => {
          v.setupReview = { chat, data: r };
        }),
      ),
    );
    if (review) {
      if (!review.command) section.child(small("このプロジェクトには初期化の指定がありません。"));
      else {
        section
          .child(small(review.policy === "wait-for-setup" ? "初期化が済んでから起動" : "並行して起動"))
          .child(div().child(review.command))
          .child(small(review.approved ? "この内容を承認済みです。" : "承認していない内容は実行しません。"))
          .child(
            button(
              "trust-init",
              review.approved ? "承認を解除" : "この内容を承認",
              () => {
                v.confirm = {
                  message: review.approved
                    ? "今後の初期化を無効にしますか？"
                    : "新しい作業場所で、表示したコマンドの実行を許可しますか？ 自動実行にも適用されます。",
                  save: (cx) =>
                    v.request(
                      cx,
                      "workspace.setup",
                      { ...target, confirm: review.confirm, revoke: review.approved },
                      () => {
                        v.setupReview = null;
                        v.hint = review.approved ? "承認を解除しました" : "初期化を承認しました";
                      },
                    ),
                };
              },
              "raised",
            ),
          );
      }
    }
  }
  return section;
}

export function workerDock(v, body) {
  const parent = v.chat.parent || v.cid;
  const saved = (v.data.dispatches || []).filter((d) => d.worker && d.parent === parent);
  const updates = v.workerUpdates?.parent === parent ? v.workerUpdates : null;
  // Both the initial snapshot and the subscription include historical entries.
  const stored = new Map(saved.map((d) => [String(d.id), d]));
  const all = (
    updates ? updates.rows(saved).map((d) => ({ ...stored.get(String(d.id)), ...d })) : saved
  ).filter((d) => !["stopped", "abandoned"].includes(d.state) && d.exit_reason !== "operator_close");
  const visible = all.filter((d) => !d.acknowledged);
  if (!visible.length && !v.dock) return;
  const pending = new Set(updates?.pending);
  for (const request of v.data.approvals || []) {
    const dispatch = visible.find((d) => d.worker === request.chat);
    if (dispatch) pending.add(String(dispatch.id));
  }
  const label = visible.length ? workerSummary(visible, pending) : "過去の Worker";
  const tray = col(3).px(14).py(3).flex_none();
  if (v.dock) {
    const pane = col(6)
      .id("worker-list-" + parent)
      .max_h(Math.max(90, Math.floor(v.height * 0.34)))
      .overflow_y_scrollbar();
    workerCards(v, pane, all, updates);
    tray.child(pane);
  }
  tray.child(row(0).justify_center().child(
    button("workers", label + (v.dock ? "　▴" : "　▾"), (cx) => {
      v.dock = !v.dock;
      v.watchWorkers(cx);
    }, "raised").rounded(16).py(4),
  ));
  body.child(tray);
}

export function workerRetention(v, body) {
  const d = v.data.dispatches?.find((entry) => entry.worker === v.cid);
  if (!d || d.kept || !v.chat.address || v.chat.closed || d.state === "abandoned" ||
      v.data.workerSettings?.orchestrationWorkerAutoReleaseEnabled === false) return;
  const schedule = d.release_at ? dateTime(d.release_at) + " に閉じます" : "完了の2分後に閉じます";
  body.child(row(5).px(10).flex_wrap()
    .child(badge("ワーカー")).child(small(schedule))
    .child(button("keep-open", "開いたままにする", (cx) => v.request(cx, "worker.keep",
      { id: d.id, worker: d.worker, settled: d.settled, keep: true }))));
}

function workerCards(v, pane, all, updates) {
  pane.child(button("all-workers", "すべての報告を表示", (cx) => v.openRecords(cx, "workers")));
  if (all.some((d) => d.acknowledged))
    pane.child(
      button("past", v.past ? "確認済みを隠す" : "確認済みも表示", () => {
        v.past = !v.past;
      }),
    );
  for (const d of all) {
    if (d.acknowledged && !v.past) continue;
    const c = v.data.chats.find((c) => c.id === d.worker);
    if (!c) continue;
    const k = "worker-" + d.id + "-";
    const key = { id: d.id, settled: d.settled, worker: d.worker };
    const state =
      workerActivity(d) ||
      {
        running: "実行中",
        stopped: "停止",
        waiting: "回答待ち",
        reported: "報告あり",
        failed: "失敗",
        quota: "利用上限",
        canceled: "中止",
        abandoned: "委任解除",
      }[d.state] || d.state;
    const active = c.running || c.queued;
    const result = v.report?.id === d.id && v.report.settled === d.settled ? v.report : null;
    const box = card()
      .gap(5)
      .child(
        button(k + "open", clip(c.title), (cx) =>
          c.closed ? v.request(cx, "chat.close", { chat: c.id }) : v.select(cx, c.id),
        ).tooltip(c.cwd),
      )
      .child(small(c.agent + "　" + state + (c.closed ? "　閉じた会話" : "")));
    if (updates?.pending.has(String(d.id))) box.child(small("操作の承認待ち"));
    if (d.progress_note) box.child(small(d.progress_note));
    if (d.workspace_gone) box.child(small("作業場所は削除されています。", theme().blocked));
    if (d.branch)
      box.child(
        small((d.parent_workspace ? "↳ 子" : "独立") + "　Git  " + d.branch).tooltip(
          d.parent_workspace || d.worktree || d.branch,
        ),
      );
    if (d.pull_request && v.data.features?.github) {
      const pr = JSON.parse(d.pull_request);
      box.child(
        button("worker-pr-" + d.id, (pr.draft ? "Draft " : "") + "PR #" + pr.number + "  " + pr.title, (c) =>
          c.open_url(pr.url),
        ),
      );
    }
    const check = v.data.setups?.find((row) => row.chat === c.id);
    if (check) {
      const receipt = JSON.parse(check.receipt);
      const setupLabel = {
        succeeded: "完了",
        running: "実行中",
        failed: "失敗",
        spawn_failed: "起動できません",
        skipped: "見送り",
      }[receipt.state];
      if (setupLabel)
        box.child(
          small("初期化　" + setupLabel + (receipt.setupTrustMismatch ? "　承認内容と異なります" : "")),
        );
      if (["failed", "spawn_failed"].includes(receipt.state))
        box.child(
          button(k + "setup", "初期化の結果", (cx) =>
            v.request(cx, "orchestration.workerShow", { dispatch: d.id }, (r) => {
              v.setupLog = { id: d.id, result: r.setup?.result };
            }),
          ),
        );
      if (v.setupLog?.id === d.id && v.setupLog.result) {
        const log = v.setupLog.result;
        box
          .child(small("終了コード　" + (log.exitCode ?? "なし")))
          .child(div().child([log.error, log.stderr, log.stdout].filter(Boolean).join("\n")));
      }
    }
    if (c.retry_message)
      box.child(
        small(
          c.resume_at
            ? "再送予定　" + dateTime(c.resume_at)
            : c.retry_at
              ? "解除予定　" + dateTime(c.retry_at)
              : "解除時刻は未通知",
        ),
      );
    if (workerNote(d.summary)) {
      box.child(div().child(result?.summary || clip(d.summary)));
    }
    if (c.address)
      box.child(
        small(
          d.kept
            ? "端末を保持中"
            : v.data.workerSettings?.orchestrationWorkerAutoReleaseEnabled === false
              ? "自動終了はオフ"
              : d.release_at
                ? "端末の終了予定　" + dateTime(d.release_at)
                : "端末　" + c.address,
        ),
      );
    const actions = row(2).flex_wrap();
    if (d.ended && !active) {
      actions.child(
        button(k + "result", result ? "折りたたむ" : "結果", (cx) => {
          if (result) v.report = null;
          else
            v.request(cx, "worker.result", key, (r) => {
              v.report = r;
            });
        }),
      );
      actions.child(
        button(k + "seen", d.acknowledged ? "未確認に戻す" : "確認済み", (cx) =>
          v.request(cx, "worker.ack", { ...key, ack: !d.acknowledged }),
        ),
      );
    }
    if (!c.closed && d.state !== "abandoned") {
      if (["waiting", "running", "quota"].includes(d.state))
        actions.child(
          button(
            k + "abandon",
            "委任を解除",
            (cx) =>
              v.confirmAction(
                cx,
                "worker.abandon",
                key,
                "この Worker の依頼と未回答の質問を取り消し、作業場所と端末を残したまま独立した会話にしますか？",
              ),
            "warn",
          ),
        );
      actions.child(
        button(k + "keep", d.kept ? "自動で閉じる" : "端末を保持", (cx) =>
          v.request(cx, "worker.keep", { ...key, keep: !d.kept }),
        ),
      );
      if (active)
        actions.child(
          button(
            k + "stop",
            "停止",
            (cx) => v.confirmAction(cx, "stop", { chat: c.id }, c.title + " の処理を停止しますか？"),
            "warn",
          ),
        );
      else if (c.address && d.ended && !d.kept)
        actions.child(button(k + "release", "端末を閉じる", (cx) => v.request(cx, "worker.release", key)));
    }
    if (["stopped", "failed"].includes(d.state) && !active)
      actions.child(
        button(k + "retry", "同じ場所で再試行", (cx) =>
          v.request(
            cx,
            "orchestration.workerStart",
            { from: d.parent, task: String(d.item), retryOf: String(d.id) },
            (r, cx) => v.select(cx, r.chat, d.item),
          ),
        ),
      );
    pane.child(box.child(actions));
  }
  pane.child(line());
}

function plans(v, pane) {
  const i = v.inputs,
    d = v.data;
  const cid = v.chat.parent || v.cid;
  const plans = d.runs.filter(
    (r) => r.chat === cid || (v.room && d.chats.find((c) => c.id === r.chat)?.room === v.room.id),
  );

  const pending = d.gates.filter((g) => plans.some((r) => r.id === g.run));
  pane.child(
    button(
      "plans",
      "計画と承認　" +
        plans.filter((r) => !["done", "canceled"].includes(r.state)).length +
        (pending.length ? "　判断待ち " + pending.length : "") +
        (v.plans ? "  ▴" : "  ▾"),
      () => {
        v.plans = !v.plans;
      },
    ),
  );
  if (!v.plans) return;
  const depth = d.workerSettings?.nestedWorkerMaxDepth ?? 4;
  const auto = d.workerSettings?.orchestrationWorkerAutoReleaseEnabled !== false;
  pane.child(
    row()
      .flex_wrap()
      .child(small("Workerの階層上限　" + depth))
      .child(field(i.workerDepth).flex_1())
      .child(
        button("worker-depth", "変更", (cx) =>
          v.request(cx, "worker.settings", { nestedWorkerMaxDepth: Number(i.workerDepth.value()) }, () =>
            i.workerDepth.set_value(""),
          ),
        ),
      ),
  );
  pane.child(
    button("worker-release", "完了したWorkerの自動終了　" + (auto ? "オン" : "オフ"), (cx) =>
      v.request(cx, "worker.settings", { orchestrationWorkerAutoReleaseEnabled: !auto }),
    ),
  );
  pane.child(
    row()
      .flex_wrap()
      .child(small("新規計画の同時実行数"))
      .children(
        [1, 2, 4, 8].map((n) =>
          button(
            "slots-" + n,
            String(n),
            () => {
              v.parallel = n;
            },
            (v.parallel || 4) === n ? "selected" : "quiet",
          ),
        ),
      ),
  );
  pane.child(
    row()
      .child(field(i.run).flex_1())
      .child(
        button("run-create", "作成", (cx) =>
          v.request(
            cx,
            "run.create",
            { chat: cid, title: i.run.value(), maxConcurrent: v.parallel || 4 },
            (r) => {
              v.runId = r.run;
              v.deps = [];
              i.run.set_value("");
            },
          ),
        ),
      ),
  );
  for (const r of plans) {
    const tasks = d.items.filter((x) => x.run === r.id);
    const active = v.runId === r.id;
    const gates = pending.filter((g) => g.run === r.id);
    const cardView = card()
      .child(
        button(
          "plan-" + r.id,
          clip((gates.length ? "判断待ち　" : "") + "#" + r.id + " " + r.title),
          (cx) => {
            v.runId = active ? null : r.id;
            if (r.chat === cid) v.request(cx, "run.use", { chat: cid, run: v.runId });
            v.planChat = null;
            v.deps = [];
            i.gate.set_value("");
            i.decision.set_value("");
          },
          active ? "selected" : "quiet",
        ),
      )
      .child(
        small(
          { draft: "下書き", active: "実行中", paused: "一時停止", done: "終了", canceled: "中止" }[r.state] +
            "  ·  " +
            tasks.filter((t) => t.state === "done").length +
            "/" +
            tasks.length,
        ),
      );
    if (active) {
      for (const t of tasks)
        cardView.child(
          button(
            "plan-task-" + t.id,
            clip(
              "#" +
                t.id +
                "　" +
                t.title +
                "　" +
                (gates.some((g) => !g.task || g.task === t.id) && !["done", "canceled"].includes(t.state)
                  ? "判断待ち"
                  : names[t.state]),
            ),
            (cx) => v.detail(cx, t.id),
          ),
        );
      if (!["done", "canceled"].includes(r.state)) {
        cardView.child(
          button(
            "cancel-run",
            "計画全体を中止",
            (cx) =>
              v.confirmAction(
                cx,
                "run.cancel",
                { run: r.id },
                "この計画の未完了の仕事と進行中の依頼を中止しますか？ 既に行った変更は戻りません。",
              ),
            "warn",
          ),
        );
        if (!r.coordinator && r.selected && r.state !== "active" && tasks.length > 0)
          cardView
            .child(
              button(
                "run-workers",
                "Worker に分けて実行　最大 " + r.concurrency + " 件",
                (cx) =>
                  v.request(cx, "orchestration.coordinatorStart", {
                    from: r.chat,
                    expectedRun: r.id,
                    spec: r.title,
                    maxConcurrent: r.concurrency,
                  }),
                "raised",
              ),
            )
            .child(small("各担当の作業場所で実行し、報告がそろうと次へ進みます。"));
        if (r.coordinator) cardView.child(small("Worker に分けて実行　最大 " + r.concurrency + " 件"));
        cardView.child(
          button(
            "run-resume",
            r.state === "active"
              ? "次の依頼を一時停止"
              : r.coordinator
                ? "Worker への依頼を再開"
                : "担当の会話へ直接依頼",
            (cx) => v.request(cx, r.state === "active" ? "run.stop" : "run.resume", { run: r.id }),
            "raised",
          ),
        );
        cardView
          .child(field(i.gate))
          .child(
            button("gate-add", "承認待ちにする", (cx) =>
              v.request(cx, "gate.create", { run: r.id, body: i.gate.value() }, () => i.gate.set_value("")),
            ),
          );
        for (const g of gates) {
          cardView.child(small((g.task ? "#" + g.task + "  " : "") + g.body, theme().blocked));
          if (v.gate === g.id) {
            for (const [index, option] of (g.options || []).entries())
              cardView.child(
                button(
                  "decision-" + g.id + "-" + index,
                  option,
                  () => i.decision.set_value(option),
                  i.decision.value() === option ? "selected" : "quiet",
                ),
              );
            cardView.child(field(i.decision)).child(
              row()
                .flex_wrap()
                .children(
                  [false, true].map((hold) =>
                    button(
                      "gate-" + g.id + "-" + hold,
                      hold ? "保留して停止" : "承認",
                      (cx) =>
                        v.request(
                          cx,
                          "gate.resolve",
                          { gate: g.id, answer: i.decision.value(), hold },
                          () => {
                            v.gate = null;
                          },
                        ),
                      "raised",
                    ),
                  ),
                ),
            );
          } else
            cardView.child(
              button("open-gate-" + g.id, "回答", () => {
                i.decision.set_value("");
                v.gate = g.id;
              }),
            );
        }
      }
    }
    pane.child(cardView);
  }
}

function visibleItems(v) {
  const { data, room, bot } = v;
  const query = v.inputs.filter.value().trim().toLowerCase();
  const members = room && v.groupAll ? groupMembers(v) : [];
  return data.items.filter((x) => {
    const visible = room
      ? members.some((b) => b.id === x.bot) || data.chats.some((c) => c.room === room.id && c.id === x.chat)
      : x.bot === bot.id;
    return visible && [x.title, x.goal, "#" + x.id].join(" ").toLowerCase().includes(query);
  });
}

function panelHeader(v, pane) {
  const { data, room, bot: b } = v;
  const people = room ? groupMembers(v) : [];
  const state = !room
    ? status(b, data, v.terms)
    : data.approvals.some((a) => data.chats.some((c) => c.id === a.chat && c.room === room.id))
      ? "needs_you"
      : people.some((actor) => status(actor, data, v.terms) === "working")
        ? "working"
        : "idle";
  const stateText =
    {
      working: names.working,
      needs_you: names.needs_you,
      failed: "実行失敗",
      quota: "利用上限",
      paused: "一時停止中",
      missing: "接続を確認",
      queued: "送信待ち",
      idle: "アイドル",
    }[state] ||
    names[state] ||
    "";
  const subjects = people.map((actor) => actor.name).join("、");
  const picture = room ? groupFace(people, 36) : avatar(b, 36);
  const face = button("profile-picture", picture, (cx) =>
    room ? v.beginGroup("room.update") : v.loadEditor(cx, "looks"),
  )
    .p(0)
    .tooltip(room ? "メンバー　" + subjects : "画像を変更");
  const head = row(3)
    .w_full()
    .flex_none()
    .child(face)
    .child(
      col(1)
        .flex_1()
        .w(0)
        .pl(4)
        .child(room ? threadSwitch(v) : clip(b.name).font_semibold())
        .child(small(stateText + (room ? " · " + subjects : ""), statusColor(state)).truncate()),
    )
    .child(
      button("filter-items", icon("filter"), () => {
        v.searchItems = !v.searchItems;
        if (!v.searchItems) v.inputs.filter.set_value("");
      })
        .px(5)
        .tooltip("項目をフィルター"),
    )
    .child(
      button("open-settings", icon("gear"), (cx) => {
        if (room) v.beginGroup("room.update");
        else v.loadEditor(cx);
      })
        .px(5)
        .text_size(16)
        .tooltip(room ? "グループ設定…" : "ボット設定…"),
    )
    .child(
      button("options", "…", () => {
        v.options = !v.options;
      })
        .px(5)
        .tooltip("その他"),
    );
  pane.child(head);
  if (v.searchItems)
    pane.child(
      row(3)
        .child(field(v.inputs.filter).flex_1().h(30))
        .child(
          button("clear-filter", "×", () => {
            v.searchItems = false;
            v.inputs.filter.set_value("");
          }),
        ),
    );
  if (room && v.searchItems)
    pane.child(
      button("group-scope", v.groupAll ? "このグループのみ" : "すべての場所から表示", () => {
        v.groupAll = !v.groupAll;
      }),
    );
  if (!v.options) return;
  pane.child(line());
  pane.child(
    button("new-item", v.adding ? "追加を閉じる" : "＋ 項目を追加", () => {
      v.adding = !v.adding;
      v.options = false;
    }),
  );
  pane.child(
    button("plans-open", v.plans ? "計画を閉じる" : "計画と承認", () => {
      v.plans = !v.plans;
      v.options = false;
    }),
  );
  if (room) {
    pane.child(button("edit-members", "メンバーを編集", () => v.beginGroup("room.update")));
  } else {
    pane
      .child(button("share-bot", "共有…", (cx) => v.loadEditor(cx, "sharing")))
      .child(button("memory", "メモリーと履歴", (cx) => v.openRecords(cx, "memory")))
      .child(button("mail", "担当間の連絡", (cx) => v.openRecords(cx, "mail")))
      .child(button("manage", "管理", (cx) => v.openRecords(cx, "manage")));
    {
      pane
        .when(v.chat.kind === "home", (e) =>
          e.child(
            button("reset", "新しいホームで始める", () => {
              v.confirm = {
                message: "今の会話を残して、新しいホームを作りますか？ 記憶と設定は引き継ぎます。",
                save: (cx) =>
                  v.request(cx, "bots.chat.reset", { botId: b.id, callerSessionId: v.cid }, (r, c) =>
                    v.select(c, r.sessionId),
                  ),
              };
            }),
          ),
        )
        .child(
          row(4)
            .flex_wrap()
            .children(
              [-1, 1].map((dir) =>
                button("move-bot-" + dir, dir < 0 ? "上へ" : "下へ", (cx) => {
                  const ids = data.bots.map((b) => b.id);
                  const i = ids.indexOf(b.id);
                  if (i + dir < 0 || i + dir >= ids.length) return;
                  ids.splice(i, 1);
                  ids.splice(i + dir, 0, b.id);
                  v.sort = false;
                  v.request(cx, "order", { ids, kind: "bot" });
                }),
              ),
            ),
        )
        .child(button("pause", b.paused ? "受付を再開" : "受付を一時停止", (cx) => v.toggle(cx, b, "paused")))
        .child(
          button("mute", b.muted ? "質問通知をオン" : "質問通知をオフ", (cx) => v.toggle(cx, b, "muted")),
        )
        .child(
          button(
            "archive",
            "一覧から取り除く",
            (cx) =>
              v.confirmAction(
                cx,
                "bot.toggle",
                { bot: b.id, field: "archived" },
                "一覧から取り除きますか？ ホームと履歴は残ります。",
              ),
            "warn",
          ),
        );
    }
  }
  pane.child(line());
}

function jobRows(v, pane) {
  if (v.room || v.data.features?.automations === false) return;
  const b = v.bot;
  const jobs = v.data.jobs.filter(
    (j) => j.kind !== "look" && v.data.chats.some((c) => c.bot === b.id && c.id === j.chat),
  );
  pane.child(
    row()
      .mt(12)
      .child(
        button("automation-list", small("オートメーション").font_semibold(), () => {
          v.mode = "auto";
          v.panel = 1;
          v.autoPage = "list";
          v.focusJob = null;
        }).px(3),
      )
      .child(fill())
      .child(button("new-job", "＋", () => openSchedule(v)).tooltip("オートメーションを作成")),
  );
  pane
    .child(button("tidy", "☾　メモリーを整理", (cx) => v.loadEditor(cx, "tidy")).h(28))
    .child(button("look", "◎　見回り", (cx) => v.loadEditor(cx, "look")).h(28));
  for (const job of jobs) {
    pane.child(
      button(
        "job-" + job.id,
        row()
          .flex_1()
          .child(clip("◷　" + job.title))
          .child(small(job.enabled ? (job.next_run ? dateTime(job.next_run) : job.at || "有効") : "オフ")),
        () => {
          v.mode = "auto";
          v.panel = 1;
          v.autoPage = "list";
          v.focusJob = job.id;
          v.jobStatus = "all";
          v.inputs.jobSearch.set_value("");
        },
      ).tooltip(job.enabled && job.next_run ? "次回　" + dateTime(job.next_run) : job.title),
    );
  }
  if (!jobs.length)
    pane.child(
      small(
        "チャットで " + b.name + " に、スケジュールやイベント発生時に何かを実行するよう頼んでください。",
      ).px(10),
    );
}

function list(v, pane) {
  const b = v.bot,
    i = v.inputs;
  const data = v.data,
    room = v.room;
  panelHeader(v, pane);
  if (v.adding) {
    const current = data.runs.find((r) => r.id === v.runId && !["done", "canceled"].includes(r.state));
    const seats = data.chats.filter(
      (c) =>
        !c.closed &&
        (v.room ? c.room === v.room.id : c.kind === "home") &&
        data.bots.some((b) => b.id === c.bot && !b.archived && !b.paused),
    );
    const assigned = current && seats.find((c) => c.id === v.planChat);
    const choices = current ? data.items.filter((x) => x.run === current.id) : [];
    pane.child(
      card()
        .child(field(i.task))
        .child(field(i.description, 2))
        .child(field(i.goal, 2))
        .when(!!current, (e) =>
          e.child(small("計画　" + current.title + "　·　先に完了する仕事を選択")).children(
            choices.map((x) =>
              button(
                "dep-" + x.id,
                clip((v.deps.includes(x.id) ? "☑ " : "☐ ") + "#" + x.id + " " + x.title),
                () => {
                  v.deps = v.deps.includes(x.id) ? v.deps.filter((k) => k !== x.id) : v.deps.concat(x.id);
                },
              ),
            ),
          ),
        )
        .when(!!current, (e) =>
          e.child(small("担当")).child(
            row(3)
              .flex_wrap()
              .children(
                seats.map((c) =>
                  button(
                    "plan-user-" + c.id,
                    data.bots.find((b) => b.id === c.bot).name,
                    () => {
                      v.planChat = c.id;
                    },
                    (assigned?.id || v.chat.parent || v.cid) === c.id ? "selected" : "quiet",
                  ),
                ),
              ),
          ),
        )
        .when(!current, (e) => e.child(small("担当  ·  " + b.name + (v.chat.parent ? "（親の会話）" : ""))))
        .child(
          button(
            "plan",
            "予定に追加",
            (cx) =>
              v.request(
                cx,
                "item.add",
                {
                  chat: assigned?.id || v.chat.parent || v.cid,
                  title: i.task.value(),
                  goal: i.goal.value(),
                  description: i.description.value(),
                  run: current?.id,
                  deps: current ? v.deps : [],
                },
                (r, c) => {
                  v.adding = false;
                  i.description.set_value("");
                  v.deps = [];
                  i.task.set_value("");
                  i.goal.set_value("");
                  v.detail(c, r.item);
                },
              ),
            "primary",
          ),
        ),
    );
  }
  const search = i.filter.value().trim().toLowerCase();
  const tasks = visibleItems(v);
  const approvals = data.approvals.flatMap((a) => {
    const chat = data.chats.find((c) => c.id === a.chat);
    if (!chat || (room ? chat.room !== room.id : chat.bot !== b.id)) return [];
    const detail = a.questions ? "回答待ち" : "操作の許可";
    if (search && ![chat.title, detail, a.description].join(" ").toLowerCase().includes(search)) return [];
    return [{ a, chat, detail }];
  });
  if (!tasks.length && !approvals.length) {
    if (search) pane.child(small("一致する項目はありません。").py(12));
    else if (room) {
      const empty = col(7)
        .pt(42)
        .items_center()
        .child(small("☷").text_size(18))
        .child(small("このグループの項目はまだありません", theme().foreground).font_semibold())
        .child(
          button(
            "show-all",
            v.groupAll ? "このグループのみ" : "すべての場所から表示",
            () => {
              v.groupAll = !v.groupAll;
            },
            "raised",
          ),
        );
      pane.child(empty);
    } else
      pane.child(
        col(7)
          .pt(17)
          .px(4)
          .child(small("☷  項目はまだありません", theme().foreground).font_semibold())
          .child(
            small(
              b.name +
                " があなたのために何かを引き受けると、ここに表示されます。ボットが何をしているか、あなたに何をしてほしいかがわかります。",
            ),
          ),
      );
  } else if (room && v.groupAll)
    pane.child(
      button("this-group", "このグループのみ", () => {
        v.groupAll = false;
      }),
    );
  const now = Date.now();
  const groups = groupItems(tasks, now);
  for (const group of sections) {
    const matches = groups[group];
    const prompts = group === "needs_you" ? approvals : [];
    const count = matches.length + prompts.length;
    if (!count) continue;
    const key = (room?.id || b.id) + "/" + group;
    const folded = !search && (v.foldItems[key] ?? defaultFolded.includes(group));
    pane.child(
      button(
        "section-" + group,
        small(
          (folded ? "▸  " : "▾  ") + names[group] + "   " + count,
          group === "needs_you" ? theme().blocked : theme().muted,
        ).font_semibold(),
        () => {
          v.foldItems[key] = !folded;
          if (!folded) v.openedItemGroups.delete(key);
        },
      ),
    );
    if (folded) continue;
    for (const { a, chat, detail } of prompts)
      pane.child(
        button(
          "approval-" + a.id,
          row(5)
            .flex_1()
            .child(icon("shield"))
            .child(
              col(3).flex_1().child(clip(chat.title).font_semibold()).child(small(detail, theme().blocked)),
            )
            .child(small("開く")),
          (cx) => v.select(cx, chat.id),
          "raised",
        ).tooltip(a.description || detail),
      );
    const preview = itemPreview(matches.length, v.openedItemGroups.has(key), search);
    for (const x of matches.slice(0, preview.shown)) {
      const question = data.questions.find((q) => q.item === x.id);
      const proposal = data.requests?.find((r) => r.item === x.id);
      if (proposal)
        pane.child(
          button("proposal-" + x.id, small("Worker の提案　" + proposal.title, theme().blocked), (cx) =>
            v.detail(cx, x.id),
          ),
        );
      const entry = col(3)
        .flex_1()
        .child(
          row()
            .child(small("●", statusColor(x.state)))
            .child(small("#" + x.id))
            .child(clip((x.personal ? "自分  ·  " : "") + x.title)),
        );
      if (question || x.reason)
        entry.child(
          small(question?.label || question?.prompt || x.reason)
            .pl(12)
            .truncate(),
        );
      if (group === "stale")
        entry.child(small(Math.floor((now - activityAt(x, now)) / 86400000) + "日間更新なし"));
      if (group === "snoozed") entry.child(small(dateTime(x.snoozed)));
      pane.child(button("task-" + x.id, entry, (cx) =>
        v.detail(cx, x.id, itemWalk(visibleItems(v), x))).tooltip(x.goal || x.title));
    }
    if (preview.more || preview.fewer)
      pane.child(
        button(
          "item-preview-" + group,
          preview.more ? "さらに " + preview.more + " 件を表示" : "表示を減らす",
          () => {
            if (preview.more) v.openedItemGroups.add(key);
            else v.openedItemGroups.delete(key);
          },
        ),
      );
  }
  if (v.data.chats.some((c) => c.parent === (v.chat.parent || v.cid)))
    pane.child(button("all-worker-reports", "Worker の報告", (cx) => v.openRecords(cx, "workers")));
  if (
    v.plans ||
    data.runs.some(
      (r) =>
        r.chat === (v.chat.parent || v.cid) ||
        (room && data.chats.some((c) => c.id === r.chat && c.room === room.id)),
    )
  )
    plans(v, pane);
  jobRows(v, pane);
  if (!v.room && !v.offline) projectHome(v, pane, b);
  return pane;
}

function picks(options, input) {
  let other = input.trim();
  const checked = new Set();
  let first = 0;
  while (other && first < options.length) {
    let best = -1;
    for (let i = first; i < options.length; i++) {
      const word = options[i];
      if (
        (other === word || other.startsWith(word + ", ")) &&
        (best === -1 || word.length > options[best].length)
      )
        best = i;
    }
    if (best < 0) break;
    checked.add(options[best]);
    other = other.slice(options[best].length + 2);
    first = best + 1;
  }
  return { checked, other };
}

function ask(v, rowData, qs) {
  const block = card().child(small("回答を待っています", theme().blocked));
  if (qs[0].context) block.child(div().child(qs[0].context));
  for (const q of qs) {
    const state = v.answers[q.id];
    if (!state) continue;
    block.child(
      div()
        .font_semibold()
        .child(q.label || q.prompt),
    );
    if (q.multi) block.child(small("複数選択できます"));
    const choices = () => picks(q.options, state.value());
    q.options.forEach((s, ix) => {
      block.child(
        button(
          "reply-" + q.id + "-" + ix,
          s + (q.recommended === ix + 1 ? "   推奨" : ""),
          () => {
            if (!q.multi) return state.set_value(s);
            const { checked, other } = choices();
            if (checked.has(s)) checked.delete(s);
            else checked.add(s);
            const words = q.options.filter((o) => checked.has(o));
            if (other) words.push(other);
            state.set_value(words.join(", "));
          },
          (q.multi ? choices().checked.has(s) : state.value() === s) ? "selected" : "raised",
        ),
      );
      if (q.details?.[ix]) block.child(small(q.details[ix]));
    });
    block.child(field(state));
  }
  const partial = qs.length > 1 && !!qs[0].event_id;
  const submit = (cx, skipRest) => {
    const answers = {};
    for (const q of qs) answers[q.id] = v.answers[q.id]?.value().trim() || "";
    const params = { item: rowData.id, revision: rowData.revision, answers, skipRest };
    if (skipRest && Object.values(answers).some((s) => !s)) {
      return v.confirmAction(cx, "item.answer", params, "空欄の質問は見送り、入力した回答を送りますか？");
    }
    v.request(cx, "item.answer", params);
  };
  block.child(
    button("submit", partial ? "入力した回答を送る" : "回答を送信", (cx) => submit(cx, false), "primary"),
  );
  if (partial) block.child(button("submit-skip", "残りを見送って送る", (cx) => submit(cx, true)));
  return block;
}

function detail(v, pane, x) {
  const data = v.data,
    i = v.inputs;
  const bot = data.bots.find((b) => b.id === x.bot);
  const walk = v.itemWalk?.includes(x.id) ? v.itemWalk : itemWalk(visibleItems(v), x);
  const ids = new Set(data.items.map((entry) => entry.id));
  const targets = walk.filter((id) => ids.has(id));
  const index = targets.indexOf(x.id);
  const navigate = (offset, cx) => {
    const next = targets[index + offset];
    if (next) v.detail(cx, next, targets);
  };
  const footer = col(5).flex_none().p(9);
  const qs = data.questions.filter((q) => q.item === x.id);
  const closed = section(x) === "closed";
  const doItem = (cx, action, extra = {}, after) =>
    v.request(cx, "item." + action, { item: x.id, revision: x.revision, ...extra }, after);
  const change = (cx, state) => {
    const reason = i.reason.value();
    if (state === "waiting" && !reason.trim()) {
      v.picker = "state";
      i.reason.focus();
      return;
    }
    v.picker = "";
    if (x.run || (x.personal && !x.bot)) return doItem(cx, "set", { state, reason });
    v.request(cx, "bots.items.owner.status", {
      items: [{ item: x.id, revision: x.revision }], botId: x.bot,
      status: state, ...(state === "waiting" ? { note: reason } : { reason }),
    }, () => i.reason.set_value(""));
  };
  const status = statusControl(v, x, closed, change, snooze);
  pane
    .child(
      row()
        .child(
          button("home", "‹ ホーム", () => {
            openComment(v, null);
            v.item = null;
            v.rememberItem(null);
          }),
        )
        .child(fill())
    )
    .child(title("#" + x.id + "   " + x.title))
    .child(
      row()
        .flex_wrap()
        .child(status.trigger)
        .child(
          button("owner", (x.personal ? "自分" : bot.name) + "  ▾", () => {
            v.picker = v.picker === "owner" ? "" : "owner";
          }),
        ),
    );
  const snoozed = x.snoozed > Date.now();
  function snooze(cx, until) {
    v.picker = "";
    doItem(cx, "snooze", { until });
  }
  if (snoozed) pane.child(row(4).flex_wrap()
    .child(small(dateTime(x.snoozed) + " までスヌーズ中"))
    .child(button("wake-item", "スヌーズを解除", (cx) => snooze(cx, null))));
  if (status.panel) pane.child(status.panel);
  if (x.run) {
    const plan = data.runs.find((r) => r.id === x.run);
    const required = data.deps.filter((d) => d.item === x.id).map((d) => "#" + d.requires);
    pane.child(small("計画　" + plan?.title + (required.length ? "　先行 " + required.join("、") : "")));
  }
  if (x.description) pane.child(div().child(x.description));
  if (!closed) {
    pane.child(
      row()
        .flex_wrap()
        .child(
          button("edit-item", "内容を編集", () => {
            v.picker = v.picker === "editItem" ? "" : "editItem";
            i.task.set_value(x.title);
            i.goal.set_value(x.goal);
            i.description.set_value(x.description);
          }),
        )
        .child(
          button("add-link", "資料を追加", () => {
            v.picker = v.picker === "addLink" ? "" : "addLink";
            i.linkName.set_value("");
            i.linkPath.set_value("");
          }),
        ),
    );
    if (v.picker === "editItem")
      pane
        .child(field(i.task))
        .child(field(i.description, 3))
        .child(field(i.goal, 2))
        .child(
          button(
            "save-item",
            "保存",
            (cx) =>
              doItem(
                cx,
                "edit",
                { title: i.task.value(), goal: i.goal.value(), description: i.description.value() },
                () => {
                  v.picker = "";
                },
              ),
            "primary",
          ),
        );
    if (v.picker === "addLink")
      pane
        .child(field(i.linkName))
        .child(field(i.linkPath))
        .child(
          button(
            "save-link",
            "登録",
            (cx) =>
              doItem(cx, "link", { name: i.linkName.value(), target: i.linkPath.value() }, () => {
                v.picker = "";
              }),
            "primary",
          ),
        );
  }
  if (v.picker === "owner" && !closed && !x.personal)
    pane.child(
      button("assign-me", "自分が引き取る", (cx) =>
        doItem(cx, "assign", { bot: null }, () => {
          v.picker = "";
        }),
      ),
    );
  if (v.picker === "owner" && !closed)
    for (const b of data.bots.filter((b) => (x.personal || b.id !== x.bot) && !b.archived))
      pane.child(
        button("assign-" + b.id, b.name + " に引き継ぐ", (cx) =>
          v.confirmAction(
            cx,
            "item.assign",
            { item: x.id, revision: x.revision, bot: b.id },
            b.name + " に仕事を移して依頼を送りますか？",
          ),
        ),
      );
  pane.child(small("完了の条件")).child(div().child(x.goal || "未設定"));
  if (x.reason) pane.child(small(x.reason));
  const remoteResult =
    x.state === "needs_you" &&
    [...(data.events || [])].reverse().find((e) => e.item === x.id && e.kind.startsWith("peer."));
  if (remoteResult && ["peer.report", "peer.failed"].includes(remoteResult.kind)) {
    const failed = remoteResult.kind === "peer.failed";
    pane.child(
      card()
        .child(title(failed ? "Worker の停止理由" : "Worker の報告"))
        .child(small(remoteResult.actor + "  ·  " + dateTime(remoteResult.created)))
        .child(div().child(remoteResult.body)),
    );
  }
  if (qs.length) pane.child(ask(v, x, qs));
  for (const req of data.requests?.filter((r) => r.item === x.id) || []) {
    const by = data.chats.find((c) => c.id === req.chat);
    const choice = JSON.parse(req.placement_args || "{}");
    const access = permissionChoices(req.agent).find(([key]) => key === choice.permission);
    const place = choice.worktree || (req.project ? "new-child" : "current");
    const folder =
      place === "current"
        ? "同じ作業場所を使います。\n" + (by?.cwd || req.project)
        : place === "new-child" || place === "new-top-level"
          ? (choice.outside ? "プロジェクト外のリポジトリです。\n" : "") +
            (choice.repo || req.project) +
            " の " +
            (choice.baseBranch || "HEAD") +
            " から作業用ブランチを作成します。"
          : "指定の作業場所を使います。\n" + place;
    pane.child(
      card()
        .child(small((by?.kind === "worker" ? by.title + " からの" : "") + "Worker の提案", theme().blocked))
        .child(title(req.title))
        .when(!!choice.permission, (el) => el.child(small("権限　" + (access?.[1] || choice.permission))))
        .when(place === "new-child" || place === "new-top-level", (el) =>
          el.child(small(place === "new-child" ? "子ワークツリー" : "独立したワークツリー")),
        )
        .child(div().child(req.body))
        .child(small([req.agent, req.model, choice.effort].filter(Boolean).join("　")))
        .child(small(folder))
        .child(
          row()
            .child(
              button("decline-" + req.id, "取り下げる", (cx) =>
                v.request(cx, "worker.decline", { request: req.id, item: x.id }),
              ),
            )
            .child(
              button(
                "approve-" + req.id,
                "起動",
                (cx) =>
                  v.request(
                    cx,
                    "worker.start",
                    { item: x.id, request: req.id, revision: x.revision },
                    (r, c) => v.select(c, r.chat, x.id),
                  ),
                "primary",
              ),
            ),
        ),
    );
  }
  for (const link of data.links || []) {
    const web = link.target.startsWith("https://");
    if (link.state && !closed)
      pane.child(
        button(
          "linkState-" + link.id,
          link.state === "open" ? "PR を終了済みにする" : "PR を未完了に戻す",
          (cx) =>
            doItem(cx, "linkState", { link: link.id, state: link.state === "open" ? "closed" : "open" }),
        ),
      );
    pane.child(
      button(
        "link-" + link.id,
        clip((web ? "↗  " : "コピー  ") + link.name),
        (cx) => {
          if (web) cx.open_url(link.target);
          else cx.write_to_clipboard(link.target);
        },
        "raised",
      ).tooltip(link.target),
    );
  }
  pane.child(
    button("go-item-chat", "チャットを開く", (cx) =>
      v.request(cx, "bots.items.chatOpenTarget", { item: x.id }, (r, c) => {
        if (r.sessionId) v.select(c, r.sessionId, x.id);
      }),
    ),
  );
  const related = data.chats.filter((c) => !c.closed && (c.id === x.chat || c.item === x.id));
  for (const c of related)
    pane.child(button("thread-" + c.id, clip("↳  " + c.title), (cx) => v.select(cx, c.id, x.id), "raised"));
  if (!x.personal && x.state === "planned")
    pane.child(button("send-task", "この仕事を依頼する", (cx) => doItem(cx, "send"), "primary"));
  const project = v.data.workspaces?.find((w) => w.chat === x.chat)?.folder || bot.project;
  const remoteWork = data.peerWorkers?.find((q) => q.item === x.id && !q.finished);
  if (remoteWork) {
    const q = remoteWork,
      status = q.observation,
      box = card()
        .child(
          title(
            q.member.name === q.member.computer
              ? "Worker · " + q.member.name
              : q.member.name + " · " + q.member.computer,
          ),
        )
        .child(
          small(
            q.stopped
              ? "停止を確認中"
              : q.reachable === 0
                ? "切断中"
                : status?.question
                  ? "回答待ち"
                  : status?.approval
                    ? "操作の許可待ち"
                    : status
                      ? "実行中"
                      : askLabel(q),
          ),
        );
    if (q.observed) box.child(small("最終確認  " + dateTime(q.observed)));
    if (status?.progress) box.child(small(status.progress));
    const target = v.fleet.panels.find((p) => p.host.environmentId === q.member.environmentId);
    if (status?.question && !q.stopped) {
      const { message, body } = status.question;
      const key = q.requestId + "/" + message;
      if (v.peerQuestion !== key) {
        v.peerQuestion = key;
        i.peerAnswer.set_value("");
      }
      box.child(small(body));
      if (q.responseError) box.child(small(q.responseError, theme().blocked));
      if (q.responding) box.child(small("回答を送信中…"));
      else
        box.child(field(i.peerAnswer)).child(
          button(
            "peer-answer",
            "回答を送信",
            (cx) => {
              const text = i.peerAnswer.value().trim();
              if (text) v.request(cx, "peer.respond", { requestId: q.requestId, message, body: text });
            },
            "primary",
          ),
        );
    }
    if (
      status?.worker &&
      target?.ready &&
      !target.offline &&
      target.data.chats?.some((c) => c.id === status.worker)
    )
      box.child(
        button("peer-open", "実行先で Worker を開く", (c) => v.fleet.activate(target, c, status.worker)),
      );
    if (!q.stopped)
      box.child(
        button("peer-stop", "Worker を停止", (cx) =>
          v.confirmAction(
            cx,
            "peer.stopWorker",
            { requestId: q.requestId },
            "相手の Worker を停止しますか？",
          ),
        ),
      );
    pane.child(box);
  }
  if (!x.personal && !closed && !remoteWork) {
    pane.child(
      button("worker", "＋ Worker を起動", () => {
        v.picker = v.picker === "worker" ? "" : "worker";
      }),
    );
    if (v.picker === "worker") {
      const remote = otherBots(v);
      if (remote.length) {
        const box = card().child(small("別のサーバーで実行"));
        for (const b of remote)
          box.child(
            button("delegate-" + b.id, b.name + " · " + b.computer, (cx) => {
              v.picker = "";
              v.confirmAction(
                cx,
                "peer.delegate",
                {
                  item: x.id,
                  revision: x.revision,
                  name: b.name,
                  botId: b.botId,
                  environmentId: b.environmentId,
                  chatSessionId: b.chatSessionId,
                  body: i.spec.value().trim() || x.goal || x.description || x.title,
                },
                b.computer +
                  " の " +
                  b.name +
                  " に仕事名と依頼文を送り、相手の作業場所で Worker を起動しますか？",
              );
            }),
          );
        pane.child(box);
      }
      v.workerPlacement ||= "current";
      pane.child(
        card()
          .child(small("作業場所"))
          .child(
            row(3)
              .flex_wrap()
              .children(
                (project
                  ? [
                      ["current", "現在の場所"],
                      ["new-child", "子 worktree"],
                      ["new-top-level", "独立 worktree"],
                    ]
                  : [["current", "現在の場所"]]
                ).map(([id, label]) =>
                  button(
                    "place-" + id,
                    label,
                    () => {
                      v.workerPlacement = id;
                    },
                    v.workerPlacement === id ? "selected" : "quiet",
                  ),
                ),
              ),
          )
          .child(
            !project || v.workerPlacement === "current"
              ? small(v.data.chats.find((c) => c.id === x.chat)?.cwd || bot.home)
              : worktreeFields(v, i, bot, x.chat, project),
          )
          .child(field(i.worker))
          .child(small("Agent"))
          .child(modelPicker(v, "workerModel"))
          .child(field(i.spec, 4)),
      );
      footer.child(row().justify_end().child(
            button(
              "worker-go",
              "作業を依頼する",
              (cx) =>
                v.request(
                  cx,
                  "worker.start",
                  {
                    item: x.id,
                    revision: x.revision,
                    title: i.worker.value(),
                    body: i.spec.value(),
                    agent: v.workerAgent || bot.agent,
                    model: i.workerModel.value().trim() || undefined,
                    worktree: project ? v.workerPlacement || "current" : "current",
                    repo:
                      project && v.workerPlacement !== "current"
                        ? workerRepo(v, bot, project).repo?.path
                        : undefined,
                    setup: project && v.workerPlacement !== "current" ? v.setupMode || "inherit" : undefined,
                    baseBranch:
                      project && v.workerPlacement !== "current"
                        ? i.baseBranch.value() || undefined
                        : undefined,
                    name:
                      project && v.workerPlacement !== "current"
                        ? i.branchName.value() || undefined
                        : undefined,
                    effort: v.workerEffortChosen ? v.workerEffort : undefined,
                  },
                  (r, c) => v.select(c, r.chat, x.id),
                ),
              "primary",
            ),
          ),
      );
    }
  }
  pane.child(line()).child(title("アクティビティ"));
  for (const e of data.events || []) {
    if (e.kind === "report" && !workerNote(e.body)) continue;
    const who = data.chats.find((c) => c.id === e.actor);
    pane.child(
      col(3)
        .flex_none()
        .child(
          small(
            dateTime(e.created) +
              "  " +
              (who?.title || (e.kind.startsWith("peer.") && e.actor !== "owner" ? e.actor : "あなた")) +
              "  ·  " +
              (eventNames[e.kind] ||
                {
                  edit: "編集",
                  failure: "失敗",
                  decline: "見送り",
                  "peer.delegated": "別のサーバーへ依頼",
                  "peer.failed": "作業停止",
                  "peer.report": "Worker の報告",
                  "peer.reply": "Worker への回答",
                }[e.kind] ||
                e.kind),
          ),
        )
        .when(e !== remoteResult || !["peer.report", "peer.failed"].includes(e.kind), (row) =>
          row.child(div().child(e.kind === "state" ? names[e.body] :
            e.kind === "snooze" ? dateTime(Number(e.body)) + " まで" :
            e.kind === "unsnooze" ? "再表示しました" : e.body)),
        ),
    );
  }
  if (v.picker !== "worker") {
    const controls = row(3);
    if (!closed) {
      footer.child(field(i.note, 2));
      commentFiles(v, x, footer, controls);
      if (!x.personal) controls.child(
        button("note-send", "会話にも送る", (cx) => submitComment(v, cx, x, true)).px(4)
          .tooltip("コメントを会話にも送る").accessibility_label("会話にも送る"));
    }
    controls.child(fill());
    if (targets.length > 1)
      controls.child(small(index + 1 + " / " + targets.length))
        .child(button("prev", "⌃", (cx) => navigate(-1, cx)).tooltip("前の仕事").opacity(index ? 1 : 0.35))
        .child(button("next", "⌄", (cx) => navigate(1, cx)).tooltip("次の仕事").opacity(index + 1 < targets.length ? 1 : 0.35));
    if (!closed)
      controls.child(button("note", "↑", (cx) => submitComment(v, cx, x), "raised")
        .tooltip("コメントを追加").accessibility_label("コメントを追加"));
    footer.child(controls);
  }
  return col(0).flex_1().child(pane.min_h(0)).child(line()).child(footer);
}

export function work(v) {
  const key = v.room ? "home" : v.sideTab || "home";
  const pane = scroll("work-" + key + "-" + (v.item || v.room?.id || v.bot.id)).p(13);
  if (key === "files") return rightFrame(v, fileList(v, pane));
  if (key === "chats") return rightFrame(v, chatList(v, pane));
  const x = v.data.items.find((x) => x.id === v.item);
  if (x) v.workerDefault = v.data.bots.find((b) => b.id === x.bot)?.agent || v.bot.agent;
  return rightFrame(v, x ? detail(v, pane, x) : list(v, pane));
}
