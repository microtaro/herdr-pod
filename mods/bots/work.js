import { div } from "gpui-kit";
import { modelPicker } from "./model-picker.js";

import {
  dateTime,
  names,
  sections,
  section,
  defaultFolded,
  groupItems,
  activityAt,
  states,
  eventNames,
  status,
} from "./model.js";
import {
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

function worktreeFields(v, i, bot, chat, project) {
  const section = col(5).child(small(project)).child(field(i.baseBranch)).child(field(i.branchName));
  if (!bot) return section;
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

function workers(v, pane) {
  const parent = v.chat.parent || v.cid;
  const saved = (v.data.dispatches || []).filter((d) => d.worker && d.parent === parent);
  const updates = v.workerUpdates?.parent === parent ? v.workerUpdates : null;
  // Both the initial snapshot and the subscription include historical entries.
  const all = (updates ? updates.rows(saved) : saved).filter(
    (d) => d.state !== "stopped" && d.exit_reason !== "operator_close",
  );
  if (!all.length) {
    if (v.data.chats.some((c) => c.parent === parent))
      pane.child(button("all-workers", "過去の Worker を表示", (cx) => v.openRecords(cx, "workers")));
    return;
  }
  const count = all.filter((d) => !d.acknowledged).length;
  pane.child(
    button("workers", "Worker　" + count + " / " + all.length + (v.dock ? "　▴" : "　▾"), (cx) => {
      v.dock = !v.dock;
      v.watchWorkers(cx);
    }),
  );
  if (!v.dock) return;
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
    if (d.branch) box.child(small("Git  " + d.branch));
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
    if (d.summary) {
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
                  v.request(cx, "orchestration.run", {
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

function list(v, pane) {
  const b = v.bot,
    i = v.inputs;
  const data = v.data,
    room = v.room;
  if (!room) {
    const state = status(b, data, v.terms);
    pane.child(
      row(9)
        .child(avatar(b, 40))
        .child(
          col(2)
            .flex_1()
            .child(title(b.name))
            .child(
              small(
                {
                  working: names.working,
                  needs_you: names.needs_you,
                  failed: "実行失敗",
                  quota: "利用上限",
                  paused: "一時停止中",
                  missing: "接続を確認",
                  queued: "送信待ち",
                  idle: "受付中",
                }[state] || names[state],
                statusColor(state),
              ),
            ),
        )
        .child(
          button("options", "•••", () => {
            v.options = !v.options;
          }),
        ),
    );
    pane.child(
      row(3)
        .child(button("memory", "記憶", (cx) => v.openRecords(cx, "memory")))
        .child(button("mail", "担当間の連絡", (cx) => v.openRecords(cx, "mail")))
        .child(button("manage", "管理", (cx) => v.openRecords(cx, "manage"))),
    );
    if (v.options) {
      pane
        .child(button("edit", "ボット設定", (cx) => v.loadEditor(cx)))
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
    pane.child(line());
  }
  pane.child(
    row()
      .child(title("仕事"))
      .child(fill())
      .child(
        button("new-item", v.adding ? "閉じる" : "＋ 追加", () => {
          v.adding = !v.adding;
        }),
      ),
  );
  workers(v, pane);
  plans(v, pane);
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
  if (!room) {
    const choices = row(1).child(small("停滞"));
    for (const days of [3, 5, 7, 14, null])
      choices.child(
        button(
          "stale-" + days,
          days == null ? "なし" : days + "日",
          (cx) => v.request(cx, "bots.update", { botId: b.id, updates: { itemsStale: days ?? "never" } }),
          b.stale_days === days ? "primary" : "quiet",
        ),
      );
    pane.child(choices);
  }
  pane.child(field(i.filter).h(30));
  const search = i.filter.value().trim().toLowerCase();
  const tasks = data.items.filter(
    (x) =>
      (room ? data.chats.some((c) => c.room === room.id && c.id === x.chat) : x.bot === b.id) &&
      (x.title + " " + x.goal + " #" + x.id).toLowerCase().includes(search),
  );
  const now = Date.now();
  const groups = groupItems(tasks, now);
  for (const group of sections) {
    const matches = groups[group];
    if (!matches.length && (search || group === "snoozed" || group === "stale")) continue;
    const key = (room?.id || b.id) + "/" + group;
    const folded = !search && (v.foldItems[key] ?? defaultFolded.includes(group));
    pane.child(
      button(
        "section-" + group,
        small(
          (folded ? "▸  " : "▾  ") + names[group] + "   " + matches.length,
          group === "needs_you" && matches.length ? theme().blocked : theme().muted,
        ).font_semibold(),
        () => {
          v.foldItems[key] = !folded;
        },
      ),
    );
    if (folded) continue;
    for (const x of matches) {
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
      pane.child(button("task-" + x.id, entry, (cx) => v.detail(cx, x.id)).tooltip(x.goal || x.title));
    }
  }
  pane.child(line()).child(
    button("automation-list", "◷  オートメーション", () => {
      v.mode = "auto";
      v.panel = 1;
    }),
  );
  for (const job of data.jobs.filter((j) => data.chats.some((c) => c.bot === b.id && c.id === j.chat)))
    pane.child(
      row()
        .child(clip(job.title))
        .child(small(job.enabled ? job.at : "オフ")),
    );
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
  const targets = data.items.filter((y) => y.bot === x.bot);
  const index = targets.indexOf(x);
  const navigate = (offset, cx) =>
    v.detail(cx, targets[(index + targets.length + offset) % targets.length].id);
  const qs = data.questions.filter((q) => q.item === x.id);
  const closed = section(x) === "closed";
  const doItem = (cx, action, extra = {}, after) =>
    v.request(cx, "item." + action, { item: x.id, revision: x.revision, ...extra }, after);
  pane
    .child(
      row()
        .child(
          button("home", "‹ ホーム", () => {
            v.item = null;
            v.rememberItem(null);
          }),
        )
        .child(fill())
        .child(small(index + 1 + " / " + targets.length))
        .child(button("prev", "‹", (c) => navigate(-1, c)))
        .child(button("next", "›", (c) => navigate(1, c))),
    )
    .child(title("#" + x.id + "   " + x.title))
    .child(
      row()
        .flex_wrap()
        .child(
          button(
            "change",
            names[x.state] + "  ▾",
            () => {
              v.picker = v.picker === "state" ? "" : "state";
            },
            "raised",
          ),
        )
        .when(!closed, (e) =>
          e.child(
            button("snooze", "◷", () => {
              v.picker = v.picker === "later" ? "" : "later";
            }),
          ),
        )
        .child(
          button("owner", (x.personal ? "自分" : bot.name) + "  ▾", () => {
            v.picker = v.picker === "owner" ? "" : "owner";
          }),
        ),
    );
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
  if (v.picker === "state")
    for (const state of states)
      pane.child(
        button(
          "status-" + state,
          names[state],
          (cx) => {
            v.picker = "";
            const reason = i.reason.value();
            if (x.run || (x.personal && !x.bot)) return doItem(cx, "set", { state, reason });
            v.request(
              cx,
              "bots.items.owner.status",
              {
                items: [{ item: x.id, revision: x.revision }],
                botId: x.bot,
                status: state,
                ...(state === "waiting" ? { note: reason } : { reason }),
              },
              () => i.reason.set_value(""),
            );
          },
          state === x.state ? "selected" : "quiet",
        ),
      );
  if (v.picker === "state") pane.child(field(i.reason));
  if (v.picker === "later")
    for (const [m, name] of [
      [60, "1時間後"],
      [1440, "明日"],
      [10080, "1週間後"],
      [0, "解除"],
    ])
      pane.child(
        button("later-" + m, name, (cx) => {
          v.picker = "";
          doItem(cx, "snooze", { minutes: m });
        }),
      );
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
  if (qs.length) pane.child(ask(v, x, qs));
  for (const req of data.requests?.filter((r) => r.item === x.id) || []) {
    const by = data.chats.find((c) => c.id === req.chat);
    const choice = JSON.parse(req.placement_args || "{}");
    const place = choice.worktree || (req.project ? "new-child" : "current");
    const folder =
      place === "current"
        ? "同じ作業場所を使います。\n" + (by?.cwd || req.project)
        : place === "new-child" || place === "new-top-level"
          ? req.project + " の " + (choice.baseBranch || "HEAD") + " から作業用ブランチを作成します。"
          : "指定の作業場所を使います。\n" + place;
    pane.child(
      card()
        .child(small((by?.kind === "worker" ? by.title + " からの" : "") + "Worker の提案", theme().blocked))
        .child(title(req.title))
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
  const related = data.chats.filter((c) => c.id === x.chat || c.item === x.id);
  for (const c of related)
    pane.child(button("thread-" + c.id, clip("↳  " + c.title), (cx) => v.select(cx, c.id, x.id), "raised"));
  if (!x.personal && x.state === "planned")
    pane.child(button("send-task", "この仕事を依頼する", (cx) => doItem(cx, "send"), "primary"));
  const project = v.data.workspaces?.find((w) => w.chat === x.chat)?.folder || bot.project;
  if (!x.personal && !closed) {
    pane.child(
      button("worker", "＋ Worker を起動", () => {
        v.picker = v.picker === "worker" ? "" : "worker";
      }),
    );
    if (v.picker === "worker") {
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
          .child(
            row(3)
              .flex_wrap()
              .children(
                v.providers(v.workerAgent || bot.agent).map((a) =>
                  button(
                    "worker-" + a,
                    a,
                    () => {
                      if (a !== (v.workerAgent || bot.agent)) {
                        i.workerModel.set_value("");
                        v.openModels = null;
                        v.workerEffort = "";
                      }
                      v.workerAgent = a;
                    },
                    a === (v.workerAgent || bot.agent) ? "selected" : "quiet",
                  ),
                ),
              ),
          )
          .child(modelPicker(v, "workerModel", v.workerAgent || bot.agent))
          .child(
            row(3)
              .flex_wrap()
              .children(
                ["", "low", "medium", "high", "xhigh", "max"].map((e) =>
                  button(
                    "effort-" + e,
                    e || "既定",
                    () => {
                      v.workerEffort = e;
                    },
                    e === v.workerEffort ? "selected" : "quiet",
                  ),
                ),
              ),
          )
          .child(field(i.spec, 4))
          .child(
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
                    setup: project && v.workerPlacement !== "current" ? v.setupMode || "inherit" : undefined,
                    baseBranch:
                      project && v.workerPlacement !== "current"
                        ? i.baseBranch.value() || undefined
                        : undefined,
                    name:
                      project && v.workerPlacement !== "current"
                        ? i.branchName.value() || undefined
                        : undefined,
                    effort: v.workerEffort || undefined,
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
    const who = data.chats.find((c) => c.id === e.actor);
    pane.child(
      col(3)
        .flex_none()
        .child(
          small(
            dateTime(e.created) +
              "  " +
              (who?.title || "あなた") +
              "  ·  " +
              (eventNames[e.kind] || { edit: "編集", failure: "失敗", decline: "見送り" }[e.kind] || e.kind),
          ),
        )
        .child(div().child(e.kind === "state" ? names[e.body] : e.body)),
    );
  }
  if (!closed)
    pane.child(field(i.note, 2)).child(
      row()
        .child(
          button(
            "note",
            "コメント",
            (cx) => doItem(cx, "comment", { body: i.note.value() }, () => i.note.set_value("")),
            "raised",
          ),
        )
        .when(!x.personal, (e) =>
          e.child(
            button("note-send", "会話にも送る", (cx) =>
              v.request(
                cx,
                "bots.items.owner.comment",
                { item: x.id, revision: x.revision, text: i.note.value(), plain: true },
                () => i.note.set_value(""),
              ),
            ),
          ),
        ),
    );
  return pane;
}

export function work(v) {
  const t = theme();
  const pane = scroll("work-" + (v.item || "home"))
    .flex_none()
    .w(v.right)
    .p(13)
    .bg(t.chrome)
    .border_l_1()
    .border_color(t.border);
  const x = v.data.items.find((x) => x.id === v.item);
  return x ? detail(v, pane, x) : list(v, pane);
}
