import { lookSuggestions } from "./look.js";
import { answerText, itemFilter, visibleItems, panelKey, questionKey, sourceForRow, rowKey,
  itemQuery, hasItemRows, itemReadTarget, sameItemRead } from "./item-list.js";
import { chooseMove, moveItems, cancelStale, showFilters, resetItems, selectionBar, moveMenu, itemListKey, itemLine, back } from "./item-actions.js";
import { itemLinks } from "./item-links.js";
import { chatScope } from "./chat-list.js";
import { profileOrigin } from "./profile.js";
import { moveWorkBot, sortRank } from "./sidebar-order.js";
import { setSort } from "./sidebar-options.js";
import { otherBots, askLabel } from "./remote-members.js";
import { permissionChoices } from "./launch-options.js";
import { threadMembers, threadSwitch } from "./thread-tabs.js";
import { projectHome } from "./projects.js";
import { jobRows } from "./automation-rows.js";
import { waitActivity } from "./automation-actions.js";
import { rightFrame, fileList, chatList } from "./panel-tabs.js";
import { groupMembers } from "./groups.js";
import { div } from "gpui-kit";
import { focused, window } from "herdr";
import { modelPicker } from "./model-picker.js";
import { confirmWorkerStop, retryWorkerStop, itemWalk, workerNote, workerActivity, workerOrigin, workerQuestion, workerChip, workerCurrent,
  workerCanClear, holdWorkers, acknowledgeWorkers, workerRemaining } from "./work-view.js";
import { statusControl } from "./snooze.js";
import { pasteField } from "./clipboard.js";
import { pasteItem, answerPending, answerAttachment, skillMenu, commentFiles, openComment, submitComment, pendingComment, commentReady, submitAnswers, replyStrip, heldAnswer, quickTarget, pickQuickReply } from "./item-comment.js";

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

function stillHere(v, updates, origin) {
  return !!updates && !updates.closed && !updates.loading && !updates.disconnected && v.workerUpdates === updates &&
    v.dock && !v.offline && v.active && v.rpc === updates.runtime && v.rpc.session === updates.session &&
    updates.parent === (v.chat?.parent || v.cid) && !!origin.expectedEnvironment && !!origin.expectedRoot &&
    origin.expectedEnvironment === v.data.environmentId && origin.expectedRoot === v.data.root;
}

function clearWorkers(v, cx, rows, updates, origin, acknowledged = true) {
  const valid = () => stillHere(v, updates, origin);
  if (!valid() || v.busy) return;
  const save = (c) => {
    if (!valid() || v.busy) return;
    v.busy = true;
    c.spawn(async (ctx) => {
      try {
        await acknowledgeWorkers(updates.runtime, origin, updates.parent, rows, valid, acknowledged);
      } catch (error) {
        if (valid()) v.error = String(error);
      } finally {
        v.busy = false;
        if (!v.closed) v.reload(ctx);
        ctx.notify();
      }
    });
  };
  if (rows.length === 1) return save(cx);
  v.confirm = { message: "失敗した Worker " + rows.length + "件を一覧から外しますか？ 報告は履歴に残ります。",
    yes: "確認済みにする", save };
}

export function workerDock(v, body) {
  if (v.workerPress && (!window.is_window_active() || !v.dock ||
      v.workerPress.updates !== v.workerUpdates || v.workerUpdates?.disconnected)) v.workerPress.invalid = true;
  const parent = v.chat.parent || v.cid;
  const saved = (v.data.dispatches || []).filter((d) => d.worker && d.parent === parent);
  const updates = v.workerUpdates?.parent === parent ? v.workerUpdates : null;
  const origin = workerOrigin(v);
  const now = Date.now() + (updates?.offset || 0);
  const byId = new Map(saved.map((d) => [d.id, d]));
  const live = updates?.latest ? updates.rows(saved).map((d) => ({ ...byId.get(d.id), ...d })) :
    workerCurrent(saved, v.data.chats, now);
  const others = updates?.latest?.elsewhere || (v.cid === parent ? v.data.workerElsewhere : null) || [];
  if (!live.length && !others.length && !v.dock) return;
  const pending = new Set(updates?.pending);
  for (const request of v.data.approvals || []) {
    const dispatch = live.find((d) => d.worker === request.chat);
    if (dispatch) pending.add(String(dispatch.id));
  }
  const label = workerChip(live, pending, others);
  const tray = col(3).px(14).py(3).flex_none();
  if (v.dock) {
    const all = [...live];
    if (v.past) all.push(...saved.filter((d) => !live.some((row) => row.id === d.id)));
    if (v.workerHover || v.workerDockFocus.is_focused()) v.workerHeld ||= all.map((d) => d.id);
    else v.workerHeld = null;
    const pane = col(6).id("worker-list-" + parent).track_focus(v.workerDockFocus).tab_stop(true).tab_index(0)
      .on_hover((hover, cx) => { v.workerHover = hover; cx.notify(); })
      .max_h(Math.max(90, Math.floor(v.height * 0.34))).overflow_y_scrollbar();
    if (updates?.disconnected) pane.child(button("worker-reconnect", "接続を再開", (cx) => v.watchWorkers(cx)));
    const failures = live.filter(workerCanClear);
    if (failures.length > 1 && stillHere(v, updates, origin))
      pane.child(button("worker-clear", "失敗をまとめて確認済みにする　" + failures.length,
        (cx) => clearWorkers(v, cx, failures, updates, origin)));
    workerCards(v, pane, holdWorkers(all, v.workerHeld), updates, origin);
    for (const r of others) {
      const target = v.data.chats.find((c) => c.id === r.sessionId && c.bot === r.botId && !c.closed &&
        r.workspaceId && c.cwd === r.workspaceId);
      const name = r.botName && v.chat.bot !== r.botId ? r.botName + "　" : "";
      const text = name + (r.title?.trim() || "Untitled chat") + "　実行中 " + r.running;
      pane.child(target ? button("other-worker-" + r.sessionId, text,
        (cx) => { if (stillHere(v, updates, origin)) v.select(cx, target.id); }) : small(text));
    }
    tray.child(pane);
  }
  tray.child(row(0).justify_center().child(
    button("workers", label + (v.dock ? "　▴" : "　▾"), (cx) => {
      v.dock = !v.dock;
      v.workerHeld = v.workerDetail = v.workerHover = null;
      v.past = false;
      v.watchWorkers(cx);
    }, "raised").rounded(16).py(4),
  ));
  body.child(tray);
}

export function workerRetention(v, body) {
  const d = v.data.dispatches?.find((entry) => entry.worker === v.cid);
  if (!d || d.kept || !v.chat.address || v.chat.closed || d.state === "abandoned" ||
      v.data.workerSettings?.orchestrationWorkerAutoReleaseEnabled === false) return;
  const origin = workerOrigin(v);
  const schedule = d.release_at ? "あと " + workerRemaining(d.release_at, Date.now() + (v.workerClockOffset || 0)) + " で閉じます" : "完了の2分後に閉じます";
  body.child(row(5).px(10).flex_wrap()
    .child(badge("ワーカー")).child(small(schedule))
    .child(button("keep-open", "開いたままにする", (cx) => v.request(cx, "worker.keep",
      { ...origin, expectedParent: d.parent, id: d.id, worker: d.worker, settled: d.settled, keep: true }))));
}

function workerCards(v, pane, all, updates, origin) {
  if (retryWorkerStop(v, updates?.parent))
    pane.child(button("retry-worker-stop", "停止結果を再確認", (cx) => retryWorkerStop(v, updates?.parent, cx), "warn"));
  pane.child(button("all-workers", "すべての報告を表示", (cx) => v.openRecords(cx, "workers")));
  pane.child(button("past", v.past ? "過去の担当を隠す" : "過去の担当も表示", () => { v.past = !v.past; }));
  if (!all.some((r) => r.id === v.workerDetail?.id && r.settled === v.workerDetail.settled))
    v.workerDetail = null;
  for (const d of all) {
    const chat = v.data.chats.find((c) => c.id === d.worker);
    const c = chat || { id: d.worker, title: d.title || d.label || "Worker", closed: true,
      cwd: d.worktree || "", agent: d.agent || "" };
    const k = "worker-" + d.id + "-";
    const key = { ...origin, expectedParent: d.parent, id: d.id, settled: d.settled, worker: d.worker };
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
    const result = v.workerDetail?.id === d.id && v.workerDetail.settled === d.settled ? v.workerDetail : null;
    const toggle = (cx) => {
      if (!stillHere(v, updates, origin)) return;
      if (result) { v.workerDetail = null; return; }
      const detail = { id: d.id, settled: d.settled, loading: true };
      v.workerDetail = detail;
      cx.spawn(async (ctx) => {
        try {
          const response = await updates.runtime.call("orchestration.workerDockResult",
            { ...key, party: d.parent, dispatch: d.id });
          if (!stillHere(v, updates, origin) || v.workerDetail !== detail) return;
          detail.text = response?.body || (d.state === "failed" ? "失敗の詳細はありません" :
            d.state === "reported" ? "開ける会話がありません" : "結果を確認できません");
        } catch (error) {
          if (stillHere(v, updates, origin) && v.workerDetail === detail) detail.text = String(error);
        } finally {
          detail.loading = false;
          ctx.notify();
        }
      });
    };
    const box = card()
      .gap(5)
      .child(
        button(k + "open", clip(c.title), (cx) => {
          if (!stillHere(v, updates, origin)) return;
          if (c.closed || c.kind !== "worker" || c.parent !== d.parent || c.item !== d.item) return toggle(cx);
          v.select(cx, c.id);
        }).tooltip(c.cwd),
      )
      .child(small(c.agent + "　" + state + (c.closed ? "　閉じた会話" : "")));
    if (updates?.pending.has(String(d.id))) box.child(small("操作の承認待ち"));
    if (d.created && (d.ended || d.state === "running")) {
      const seconds = Math.max(0,Math.floor(((d.ended || Date.now()) - d.created) / 1000));
      box.child(small((d.ended ? "所要 " : "経過 ") + Math.floor(seconds/60)+"分"+seconds%60+"秒")
        .tooltip([d.summary || c.title,c.agent,dateTime(d.created)].join("　")));
    }
    if (d.progress_note && active) box.child(small(d.progress_note + (d.progress_updated ?
      "　"+Math.max(0,Math.floor((Date.now()-d.progress_updated)/60000))+"分前" : "")));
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
            v.request(cx, "orchestration.workerShow", { ...origin, dispatch: d.id, party: d.parent }, (r) => {
              if (!stillHere(v, updates, origin)) return;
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
    if (result) {
      const text = result.text || (result.loading ? "読み込み中…" : "結果はありません");
      const long = Array.from(text).length > 360;
      box.child(div().child(long && !result.more ? Array.from(text).slice(0, 360).join("") + "…" : text));
      if (long) box.child(button(k + "more", result.more ? "表示を減らす" : "さらに表示",
        () => { result.more = !result.more; }));
    } else if (workerNote(d.summary)) box.child(clip(d.summary));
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
      actions.child(button(k + "result", result ? "折りたたむ" : "結果", toggle));
      if (workerCanClear(d) || (d.acknowledged && d.settlement && d.state !== "reported"))
        actions.child(button(k + "seen", d.acknowledged ? "未確認に戻す" : "確認済み", (cx) =>
          clearWorkers(v, cx, [d], updates, origin, !d.acknowledged)));
      else if (d.state === "reported") actions.child(button(k + "read", d.acknowledged ? "未確認に戻す" : "確認済み",
        (cx) => v.request(cx, "worker.ack", { ...key, ack: !d.acknowledged })));
    }
    if (!c.closed && c.kind === "worker" && c.parent === d.parent && c.item === d.item && d.state !== "abandoned") {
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
      if (!d.ended && !v.busy && stillHere(v, updates, origin) && updates.latest && d.ownerActionsAvailable !== false) {
        const attempt = v.workerStopAttempt;
        const retry = attempt?.token === JSON.stringify([origin.expectedEnvironment, origin.expectedRoot, d.parent, d.worker, d.id, d.settled]);
        const identity = JSON.stringify([d.parent, d.worker, d.id, d.settled, d.kept]);
        actions.child(button(k + "stop", retry ? "停止を再試行" : "停止", (cx) => {
          const press = v.workerPress;
          v.workerPress = null;
          if (!window.is_window_active() || (press && (press.invalid ||
              press.updates !== updates || press.identity !== identity))) return;
          confirmWorkerStop(v, d, c.title, key, () => stillHere(v, updates, key),
            () => updates.rows(v.data.dispatches || []));
        }, "warn")
          .on_mouse_down("left", () => {
            v.workerPress = { updates, identity, invalid: !window.is_window_active() ||
              !stillHere(v, updates, origin) };
          })
          .on_hover((over) => {
            if (!over && v.workerPress?.identity === identity) v.workerPress.invalid = true;
          }));
      }
      else if (c.address && d.ended && !d.kept)
        actions.child(button(k + "release", "端末を閉じる", (cx) => v.request(cx, "worker.release", key)));
    }
    if (["stopped", "failed"].includes(d.state) && !active)
      actions.child(
        button(k + "retry", "同じ場所で再試行", (cx) =>
          v.requestOpenChat(
            cx,
            "orchestration.workerStart",
            { ...origin, from: d.parent, task: String(d.item), retryOf: String(d.id) },
            { item: d.item },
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
  const origin = workerOrigin(v);
  const depth = d.workerSettings?.nestedWorkerMaxDepth ?? 4;
  const approvals = d.workerSettings?.orchestrationCoordinatorApprovalsEnabled;
  const auto = d.workerSettings?.orchestrationWorkerAutoReleaseEnabled !== false;
  if (!d.workerSettings || v.offline || !origin.expectedEnvironment || !origin.expectedRoot) {
    pane.child(small("実行先に接続して Worker の設定を読み込んでください"));
  } else {
  pane.child(
    row()
      .flex_wrap()
      .child(small("Workerの階層上限　" + depth))
      .child(field(i.workerDepth).flex_1())
      .child(
        button("worker-depth", "変更", (cx) =>
          v.request(cx, "worker.settings", { ...origin, nestedWorkerMaxDepth: Number(i.workerDepth.value()) }, () =>
            i.workerDepth.set_value(""),
          ),
        ),
      ),
  );
  pane.child(
    button("worker-release", "完了したWorkerの自動終了　" + (auto ? "オン" : "オフ"), (cx) =>
      v.request(cx, "worker.settings", { ...origin, orchestrationWorkerAutoReleaseEnabled: !auto }),
    ),
  );
  if (typeof approvals === "boolean")
    pane.child(button("worker-approval", "調整役による1回限りの許可　" + (approvals ? "オン" : "オフ"), (cx) => {
      const settings = { ...origin, orchestrationCoordinatorApprovalsEnabled: !approvals };
      if (approvals) v.request(cx, "worker.settings", settings);
      else v.confirmAction(cx, "worker.settings", settings,
        "この実行先の調整役が、担当の Worker から届いた操作を理由付きで1回ずつ許可できるようにしますか？");
    }));
  else pane.child(small("この実行先は調整役による許可に対応していません"));
  }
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

function clearItemSearch(v) {
  v.inputs.filter.set_value("");
  v.inputs.filter.focus();
}

function panelHeader(v, pane) {
  const { data, room, bot: b } = v;
  const canSearch = !!room || hasItemRows(v);
  // Offline chips are read-only. Keep the header menu available to clear
  // a local filter even when the selected chat has no items.
  const canFilter = canSearch || (v.offline && v.ready && (itemFilter(v).needs || itemFilter(v).chats.size > 0));
  const people = room ? groupMembers(v) : [];
  const state = !room
    ? status(b, data, v.terms)
    : data.approvals.some((a) => data.chats.some((c) => c.id === a.chat && c.room === room.id))
      ? "needs_you"
      : people.some((actor) => status(actor, data, v.terms) === "working")
        ? "working"
        : "idle";
  const job = !room && state === "idle" && data.jobs.filter((j) =>
    j.enabled && j.next_run && data.chats.some((c) => c.bot === b.id && c.id === j.chat))
    .sort((a,b) => a.next_run-b.next_run)[0];
  const stateText = v.offline ? "オフライン" : job ? dateTime(job.next_run) + "　" + job.title :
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
  const face = room ? threadMembers(v, people) : b.shareViewer ? avatar(b,36) :
    button("profile-picture", avatar(b, 36), (cx) => v.loadEditor(cx, "looks")).p(0).tooltip("画像を変更");
  if (!room && !b.paused && !v.offline && state !== "working")
    face.relative().child(col(0).absolute().right(0).bottom(0).size(9).rounded(5).bg(statusColor(state)));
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
        .child(small(stateText + (room ? " · " + subjects : " · " + v.host.name), statusColor(state)).truncate()),
    )
    .when(canSearch || !!v.searchItems, (el) => el.child(
      button("search-items", icon("search"), () => {
        v.searchItems = !v.searchItems;
        if (v.searchItems) clearItemSearch(v);
        else {
          v.inputs.filter.set_value("");
          v.itemSearchFocus.focus();
        }
      })
        .track_focus(v.itemSearchFocus).px(4).tooltip("仕事を検索"),
    )).when(canFilter, el => el.child(button("filter-items",icon("filter"),()=>{v.showItemFilters=!v.showItemFilters;},
          v.showItemFilters ? "selected" : "quiet").px(4).tooltip("項目をフィルター")))
    .when(!!room || !b.shareViewer, (el) => el.child(
      button("open-settings", icon("gear"), (cx) => {
        if (room) v.beginGroup("room.update");
        else {
          v.panelSettingsBot = chatScope(v);
          if (v.offline) v.offlineSettings = !v.offlineSettings;
          else v.loadEditor(cx);
        }
      }).track_focus(v.panelSettingsFocus)
        .px(5)
        .text_size(16)
        .tooltip(room ? "グループ設定…" : "ボット設定…"),
    ))
    .when(!!room || !b.shareViewer, (el) => el.child(
      button("options", "…", () => {
        if (!v.offline) v.options = !v.options;
      }).opacity(v.offline ? 0.4 : 1)
        .px(5)
        .tooltip("その他"),
    ));
  pane.child(head);
  if (v.offline && v.offlineSettings && !room && !b.shareViewer) {
    pane.child(small("設定（読み取り専用）")).child(clip(b.agent + " · " + (b.model || "既定")))
      .child(clip(b.permission)).child(clip(b.home));
  }
  if (v.searchItems)
    pane.child(
      row(3)
        .child(field(v.inputs.filter).flex_1().h(30))
        .when(!!v.inputs.filter.value(), el => el.child(
          button("clear-filter", "×", () => clearItemSearch(v)).tooltip("検索をクリア"),
        )),
    );
  if (canFilter && v.showItemFilters) showFilters(v,pane);
  if (!v.options || v.offline || (!room && b.shareViewer)) return;
  pane.child(line());
  if (!room) {
    pane.child(button("pause", b.paused ? "受付を再開" : "受付を一時停止", (cx) => {
      if (!v.busy && profileOrigin(v)) v.request(cx,"bot.controls",{
        bot:b.id,revision:b.revision,updates:{paused:!b.paused},...profileOrigin(v),
      }, () => { v.options = false; });
    })).child(button("share-bot", "共有…", (cx) => v.loadEditor(cx, "sharing")));
    if (b.home) pane.child(line()).child(button("copy-home-path","パスをコピー",(c) => {
      c.write_to_clipboard(b.home);
      v.options = false;
    }));
    pane.child(line());
  }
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
    pane.child(button("delete-members-room", "グループを削除…", () => {
      v.options=false;
      v.beginGroup("room.update");
      if (v.mode==="room") {v.removingGroup=true;v.editorFocus.focus();}
    }, "warn"));
  } else {
    pane
      .child(button("memory", "メモリーと履歴", (cx) => v.openRecords(cx, "memory")))
      .child(button("mail", "担当間の連絡", (cx) => v.openRecords(cx, "mail")))
      .child(button("manage", "管理", (cx) => v.openRecords(cx, "manage")));
    {
      pane
        .when(v.chat.kind === "home", (e) =>
          e.child(
            button("reset", "新しいホームで始める", () => {
              const origin = profileOrigin(v), cid = v.cid;
              if (!origin) return;
              v.confirm = {
                message: "今の会話を残して、新しいホームを作りますか？ 記憶と設定は引き継ぎます。",
                save: (cx) =>
                  v.requestOpenChat(cx, "bots.chat.reset", { botId: b.id, chat: cid, ...origin }, { resultKey: "sessionId" }),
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
                  const ids = moveWorkBot(data.bots, b.id, dir, data.sidebarLoose);
                  if (!ids) return;
                  const expectedRanks = Object.fromEntries(data.bots.filter((bot) => !bot.archived)
                    .map((bot) => [bot.id, sortRank(bot) ?? null]));
                  v.request(cx, "order", {
                    ids, kind: "bot", expectedRanks, expectedEnvironment: data.environmentId, expectedRoot: data.root,
                  }, () => setSort(v, "manual"));
                }),
              ),
            ),
        )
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

function itemListNotices(v, append) {
  const target = itemReadTarget(v);
  if (!target) return;
  const filter = itemFilter(v);
  if (v.ready && (filter.needs || filter.chats.size)) {
    const chips = row(3).flex_wrap();
    const chip = (id, name, remove) => chips.child(v.offline ? small(name) :
      button("remove-filter-"+id, clip(name+"　×"), () => {
        if (v.offline || !sameItemRead(v,target) || filter !== itemFilter(v)) return;
        resetItems(v);
        remove();
      }, "raised").max_w(v.right-36).tooltip(name+" の絞り込みを解除"));
    for (const id of filter.chats) {
      const chat = v.data.chats.find(c => c.id===id && c.bot===v.bot.id);
      chip("chat-"+id, chat?.title || "チャット", () => filter.chats.delete(id));
    }
    if (filter.needs) chip("needs", names.needs_you, () => { filter.needs=false; });
    append(chips);
  }
  const failure = v.itemReadFailures?.get(target.key);
  if (!failure) return;
  const message = v.ready ? "項目を更新できませんでした。最後に読み込んだ内容を表示しています。" :
    "項目を読み込めませんでした。";
  const disabled = v.offline || v.loadingKey || !target.session;
  append(row(4).id("items-read-failed")
    .child(small(message).flex_1().min_w(0).tooltip(failure.message))
    .child(disabled ? small("再試行").opacity(0.5) :
      button("retry-items", "再試行", c => {
        if (v.itemReadFailures?.get(target.key) === failure && !v.offline && !v.loadingKey && sameItemRead(v,target))
          v.reload(c,false,target);
      }, "raised")));
  return true;
}

function list(v, pane, cx) {
  let index=0;
  const append=el=>{index++;pane.child(el);};
  const b = v.bot,
    i = v.inputs;
  const data = v.data,
    room = v.room;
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
    append(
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
  const failed = !room && itemListNotices(v, append);
  const search = itemQuery(v);
  const tasks = visibleItems(v);
  const approvals = data.approvals.flatMap((a) => {
    const chat = data.chats.find((c) => c.id === a.chat);
    if (!chat || (room ? chat.room !== room.id : chat.bot !== b.id)) return [];
    const detail = a.questions ? "回答待ち" : "操作の許可";
    const f=itemFilter(v);
    if (search || (f.bots.size&&!f.bots.has(chat.bot)) || (f.chats.size&&!f.chats.has(chat.id))) return [];
    return [{ a, chat, detail }];
  });
  if (!search) {
    const f=itemFilter(v);
    for (const c of data.chats.filter(c=>c.loginRequired && !c.closed &&
        (room ? c.room===room.id : c.bot===b.id) && (!f.bots.size||f.bots.has(c.bot)) && (!f.chats.size||f.chats.has(c.id))))
      append(button("item-auth-"+c.id,"サインインを確認　"+c.title,cx=>v.select(cx,c.id),"raised"));
  }
  if (!tasks.length && !approvals.length) {
    if (!v.ready) {
      if (!failed) append(small("仕事を読み込んでいます…"));
    } else if (room && v.offline) append(button("retry-items","仕事を再読込",cx=>v.reload(cx)));
    else if (search) {
      append(small("一致する項目はありません。").py(12));
      if (!v.offline) append(button("clear-item-search","検索をクリア",()=>clearItemSearch(v),"raised"));
    }
    else if (itemFilter(v).needs || itemFilter(v).bots.size || itemFilter(v).chats.size)
      append(small("選択した条件に合う仕事はありません。").py(12));
    else if (room) {
      const empty = col(7)
        .pt(42)
        .items_center()
        .child(small("☷").text_size(18))
        .child(small("このグループの項目はまだありません", theme().foreground).font_semibold())
        .child(
          button(
            "show-all",
            itemFilter(v).all ? "このグループのみ" : "すべての場所から表示",
            () => {
              itemFilter(v).all = !itemFilter(v).all;
            },
            "raised",
          ),
        );
      append(empty);
    } else
      append(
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
  } else if (room && itemFilter(v).all)
    append(
      button("this-group", "このグループのみ", () => {
        itemFilter(v).all = false;
      }),
    );
  const now = Date.now();
  const groups = groupItems(tasks, now);
  for (const group of sections) {
    const matches = groups[group];
    const prompts = group === "needs_you" ? approvals : [];
    const count = matches.length + prompts.length;
    if (!count) continue;
    const key = panelKey(v) + "/" + group;
    const folded = !search && (v.foldItems[key] ?? defaultFolded.includes(group));
    append(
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
    if (group==="stale" && !search && !v.bot.shareViewer && !v.offline)
      append(button("cancel-stale","すべて中止",()=>cancelStale(v,matches),"warn"));
    for (const { a, chat, detail } of prompts)
      append(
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
      const source=sourceForRow(v,x);
      const question=source?.data.questions?.find(q=>q.item===x.id);
      const proposal=!x.remoteScope && data.requests?.find(r=>r.item===x.id);
      if (proposal)
        append(
          button("proposal-" + x.id, small("Worker の提案　" + proposal.title, theme().blocked), (cx) =>
            v.detail(cx, x.id),
          ),
        );
      const entry = col(3)
        .flex_1()
        .child(
          row()
            .child(small("●", statusColor(x.state)))
            .child(small("#" + x.id,search && ("#"+x.id).includes(search)?theme().accent:theme().muted))
            .child(clip((x.personal ? "自分  ·  " : "") + x.title)
              .when(!!search && !("#"+x.id).includes(search),el=>el.text_color(theme().accent).font_semibold())),
        );
      if (x.sourceName) entry.child(small(x.sourceName).pl(12));
      if (question || x.reason)
        entry.child(
          small(question?.label || question?.prompt || x.reason)
            .pl(12)
            .truncate(),
        );
      if (group === "stale")
        entry.child(small(Math.floor((now - activityAt(x, now)) / 86400000) + "日間更新なし"));
      if (group === "snoozed") entry.child(small(dateTime(x.snoozed)));
      if (v.itemReveal && rowKey(x)===v.itemReveal) {
        v.itemScroll.scroll_to_item(index);
        v.itemReveal=null;
      }
      append(itemLine(v,x,entry,question));
    }
    if (preview.more || preview.fewer)
      append(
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
    append(button("all-worker-reports", "Worker の報告", (cx) => v.openRecords(cx, "workers")));
  if (
    v.plans ||
    data.runs.some(
      (r) =>
        r.chat === (v.chat.parent || v.cid) ||
        (room && data.chats.some((c) => c.id === r.chat && c.room === room.id)),
    )
  )
    plans(v, pane);
  if (!search && !room) {
    if (!v.offline) projectHome(v, pane, b);
    jobRows(v, pane,groups.needs_you.some(r=>r.kind==="connector"));
    if (data.features?.automations !== false) lookSuggestions(v,pane,cx);
  }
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

function ask(v,x,qs) {
  const partial=qs.length>1 && !!qs[0].event_id;
  const answers=Object.fromEntries(qs.map(q=>[q.id,v.answers[q.id]?.value().trim()||""]));
  const skipIds=qs.filter(q=>v.itemSkipped.has(q.id) && !answers[q.id]).map(q=>q.id);
  const count=Object.values(answers).filter(Boolean).length;
  const block=card().child(small("回答を待っています　"+count+" / "+qs.length+"　見送り "+skipIds.length+" 件",theme().blocked));
  if (qs[0].context) block.child(div().child(qs[0].context));
  const enabled=!answerPending(v,x) && !v.offline && !v.busy && !v.itemSaving && !v.itemPicking && !v.bot.shareViewer && !v.itemOpening;
  const quick=enabled && quickTarget(v,x);
  for (const q of qs) {
    const state=v.answers[q.id], focus=v.questionFocus.get(q.id);
    if (!state || !focus) continue;
    const folded=col(3).flex_none();
    if(!v.bot.shareViewer && heldAnswer(v,x,q,folded)){
      block.child(folded);
      continue;
    }
    const quickPick=quick?.line===q.id && !q.multi;
    const choose=(ix,c)=>{
      if (!enabled || !q.options[ix]) return;
      if(quickPick)return pickQuickReply(v,c,x,q,ix,quick.last);
      v.itemSkipped.delete(q.id);
      focus.focus();
      v.answerChoice={id:q.id,ix};
      const s=q.options[ix];
      if (!q.multi) return state.set_value(s);
      const {checked,other}=picks(q.options,state.value());
      if (checked.has(s)) checked.delete(s);
      else checked.add(s);
      const words=q.options.filter(o=>checked.has(o));
      if (other) words.push(other);
      state.set_value(words.join(", "));
    };
    const part=col(4).track_focus(focus).on_key_down((e,c)=>{
      if (!enabled || v.confirm || v.answerEditing && v.answerEditing!==q.id) return;
      const at=v.answerChoice?.id===q.id ? v.answerChoice.ix : -1;
      const editing=v.answerEditing===q.id;
      const action=questionKey(e,q.options.length,at,state.value(),editing?state.selected_range():null);
      if (!editing && !e.is_held && !e.is_composing && !e.composing && at>=0 && ["enter","space"].includes(e.keystroke)) choose(at,c);
      else if (!action) return;
      else if ("pick" in action) choose(action.pick,c);
      else if (action.focus===q.options.length) {
        v.answerChoice=null;
        state.focus();
        const end=state.value().length;
        state.set_selected_range({start:end,end});
      } else {
        v.answerChoice={id:q.id,ix:action.focus};
        focus.focus();
      }
      c.stop_propagation();
      c.notify();
    });
    part.child(button("focus-question-"+q.id,q.label||q.prompt,()=>focus.focus(),focus.is_focused()?"selected":"quiet"));
    if (q.multi) part.child(small("複数選択できます"));
    else if(quickPick && q.options.length)part.child(small(quick.last?"選ぶと回答を送信します。":"選ぶと次の質問に進みます。"));
    const {checked}=picks(q.options,state.value());
    q.options.forEach((s,ix)=>{
      const cursor=focus.is_focused() && v.answerChoice?.id===q.id && v.answerChoice.ix===ix;
      part.child(button("reply-"+q.id+"-"+ix,(cursor?"› ":"")+(ix+1)+"　"+s+(q.recommended===ix+1?"   推奨":""),
        c=>choose(ix,c),(q.multi ? checked.has(s) : state.value()===s)?"selected":"raised"));
      if (q.details?.[ix]) part.child(small(q.details[ix]));
    });
    if (!v.bot.shareViewer) {
      if (q.options.length) part.child(small((q.options.length+1)+"　自由記述"));
      part.child(field(state));
      if(v.answerEditing===q.id)skillMenu(v,x,part,null,state,q.id);
    }
    if (partial && !v.bot.shareViewer && v.data.itemCapabilities?.includes("skip")) part.child(button("skip-question-"+q.id,
      skipIds.includes(q.id)?"見送りを解除":"この質問を見送る",()=>{
        if (!enabled) return;
        if (v.itemSkipped.has(q.id)) v.itemSkipped.delete(q.id);
        else {state.set_value("");v.itemSkipped.add(q.id);}
      }));
    block.child(part);
  }
  if (!v.bot.shareViewer) {
    if(qs[0].event_id)answerAttachment(v,x,block);
    const size=qs[0].event_id ? answerText(qs,answers).length : 0;
    if (size>8000) block.child(small("回答は見出しを含めて8000文字までです（現在 "+size+" 文字）",theme().blocked));
    const ready=enabled && count && size<=8000 && (partial || count===qs.length);
    const submit=(cx,rest)=>{if (ready) submitAnswers(v,cx,x,answers,skipIds,rest);};
    block.child(button("submit",partial?"入力した回答を送る":"回答を送信",cx=>submit(cx,false),"primary").opacity(ready?1:0.4));
    if (partial && count+skipIds.length<qs.length) block.child(button("submit-skip","残りを見送って送る",cx=>submit(cx,true)).opacity(ready?1:0.4));
  }
  return block;
}

function openLinkedChat(v,x,saved,cx) {
  const origin=profileOrigin(v), rpc=v.rpc, session=rpc.session, key=panelKey(v), stamp=v.navigationStamp;
  const from=focused();
  if (!origin || v.offline || v.busy) return;
  cx.spawn(async c=>{
    let id;
    try { id=(await rpc.call("bots.items.chatOpenTarget",{...origin,item:x.uid||x.id})).sessionId; } catch {}
    const now=focused();
    if (v.closed || !v.active || window()?.active===false || from?.tab!==now?.tab || from?.space!==now?.space ||
        from?.pane!==now?.pane || v.rpc!==rpc || rpc.session!==session || key!==panelKey(v) ||
        stamp!==v.navigationStamp || v.item!==x.id || v.offline || v.mode!=="home" ||
        !v.data.items.some(i=>i.id===x.id&&i.uid===x.uid&&i.bot===x.bot&&i.chat===x.chat)) return;
    const chat=v.data.chats.find(t=>t.id===(id||saved.id) && t.bot===x.bot && !t.closed);
    if (chat) v.select(c,chat.id,x.id);
    else v.error="担当の会話を開けません。";
    c.notify();
  });
}

function detail(v, scrollArea, x) {
  const pane=col(6).flex_none().w_full();
  const data = v.data,
    i = v.inputs;
  const bot = data.bots.find((b) => b.id === x.bot);
  const walk = v.itemWalk?.includes(x.id) ? v.itemWalk : itemWalk(visibleItems(v).filter(r=>!r.remoteScope), x);
  const ids = new Set(data.items.filter(entry=>!v.itemWalk || !v.itemWalkUids ||
    v.itemWalkUids.get(entry.id)===entry.uid).map(entry=>entry.id));
  const targets = walk.filter((id) => ids.has(id));
  const index = targets.indexOf(x.id);
  const navigate = (offset, cx) => {
    if (v.busy || v.itemSaving || v.offline || v.itemOpening || v.item!==x.id) return;
    const next = targets[index + offset];
    if (next) v.detail(cx, next, targets);
    else v.hint=offset<0?"先頭の仕事です":"最後の仕事です";
  };
  const footer = col(5).flex_none().p(9);
  const qs = data.questions.filter((q) => q.item === x.id);
  const closed = section(x) === "closed";
  const doItem = (cx, action, extra = {}, after) =>
    v.request(cx, "item." + action, { item: x.id, uid:x.uid, revision: x.revision, ...extra }, after);
  const change = (cx, state) => {
    const reason = i.reason.value();
    if (state === "waiting" && x.uid && x.bot) {
      v.picker="";
      return chooseMove(v,[x],"waiting",true);
    }
    if (state==="waiting" && !reason.trim()) {v.picker="state"; i.reason.focus();return;}
    v.picker = "";
    if (x.run || (x.personal && !x.bot)) return doItem(cx, "set", {
      state, reason:x.state==="waiting" && state!=="waiting" && x.reason===reason ? "" : reason,
    });
    v.request(cx, "bots.items.owner.status", {
      items: [{ item: x.uid || x.id, revision: x.revision }], botId: x.bot,
      status: state, ...(state === "waiting" ? { note: reason.trim() } : x.state==="waiting" ? {} : { reason }),
    }, () => i.reason.set_value(""));
  };
  const status = statusControl(v, x, closed, change, snooze);
  pane
    .child(
      row()
        .child(
          button("home", "‹ ホーム", cx => back(v,x,cx)),
        )
        .child(fill())
    )
    .child(title("#" + x.id + "   " + x.title))
    .child(row().flex_wrap()
        .child(v.offline || v.bot.shareViewer ? small(names[x.state]) : status.trigger)
        .child(small(dateTime(x.createdAt || x.updated))));
  const snoozed = x.snoozed > Date.now();
  function snooze(cx, until) {
    v.picker = "";
    if (x.uid && x.bot) moveItems(v,cx,[x],{until});
    else doItem(cx, "snooze", { until });
  }
  if (snoozed && (v.offline || v.bot.shareViewer)) pane.child(small(dateTime(x.snoozed)+" までスヌーズ中"));
  else if (snoozed) pane.child(row(4).flex_wrap()
    .child(small(dateTime(x.snoozed) + " までスヌーズ中"))
    .child(button("wake-item", "スヌーズを解除", (cx) => snooze(cx, null))));
  if (status.panel && !v.offline && !v.bot.shareViewer) pane.child(status.panel);
  moveMenu(v,pane);
  itemLinks(v,pane,x,closed,doItem);
  if (x.run) {
    const plan = data.runs.find((r) => r.id === x.run);
    const required = data.deps.filter((d) => d.item === x.id).map((d) => "#" + d.requires);
    pane.child(small("計画　" + plan?.title + (required.length ? "　先行 " + required.join("、") : "")));
  }
  if (x.description) pane.child(div().child(x.description));
  if (x.reason) pane.child(small(x.reason));
  pane.child(row().child(small("担当者")).child(
    closed || v.offline || v.bot.shareViewer || !v.data.itemCapabilities?.includes("bots.item-reassign.v1") ? small(x.personal ? "自分" : bot?.name || "削除済み") :
    button("owner",(x.personal?"自分":bot?.name||"未設定")+"  ▾",()=>{v.picker=v.picker==="owner"?"":"owner";})));
  if (v.picker==="owner" && !closed && !v.offline && !v.bot.shareViewer && v.data.itemCapabilities?.includes("bots.item-reassign.v1")) {
    for (const target of [null,...data.bots.filter(b=>!b.archived)]) {
      const current=target?!x.personal&&x.bot===target.id:!!x.personal;
      const label=(target?.name || "自分")+(target?.paused?"（一時停止中）":"")+(current?"  ✓":"");
      pane.child(button("assign-"+(target?.id || "me"),label,cx=>{
        if (current || v.item!==x.id || !profileOrigin(v)) return;
        v.request(cx,"bots.items.owner.reassign",{...profileOrigin(v),item:x.uid||x.id,botId:x.bot,
          expectedVersion:x.revision,assignee:target?{kind:"bot",botId:target.id}:{kind:"owner"}},
          ()=>{if (v.item===x.id) v.picker="";});
      }).opacity(current?0.55:1));
    }
  }
  if (!closed && !v.offline && !v.bot.shareViewer) {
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
  const assigned=data.chats.find(c=>c.id===x.chat && c.bot===x.bot);
  if (assigned) pane.child(row().child(small("チャット")).child(button("go-item-chat",clip(assigned.title+"  ↗"),
    cx=>openLinkedChat(v,x,assigned,cx)).flex_1()));
  pane.child(small("完了の条件")).child(div().child(x.goal || "未設定"));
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
  const workerHost = workerOrigin(v);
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
                v.request(cx, "worker.decline", { ...workerHost, expectedParent: req.chat,
                  request: req.id, item: x.id, revision: x.revision }),
              ),
            )
            .child(
              button(
                "approve-" + req.id,
                "起動",
                (cx) =>
                  v.requestOpenChat(
                    cx,
                    "worker.start",
                    { ...workerHost, expectedParent: req.chat, item: x.id, request: req.id, revision: x.revision },
                    { item: x.id },
                  ),
                "primary",
              ),
            ),
        ),
    );
  }
  const related = data.chats.filter((c) => !c.closed && (c.id === x.chat || c.item === x.id));
  for (const c of related)
    pane.child(button("thread-" + c.id, clip("↳  " + c.title), (cx) => v.select(cx, c.id, x.id), "raised"));
  if (!v.offline && !v.bot.shareViewer && !x.personal && x.state === "planned")
    pane.child(button("send-task", "この仕事を依頼する", (cx) => doItem(cx, "send"), "primary"));
  const project = v.data.workspaces?.find((w) => w.chat === x.chat)?.folder || bot?.project;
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
    const destination = { ...workerHost, workerEnvironment: q.member.environmentId };
    if (status?.keepOpen) box.child(small("実行先で開いたままにしています", theme().blocked));
    else if (q.responseError === "stop_unknown") box.child(small("実行先で保持状態を確認できないため停止しませんでした", theme().blocked));
    const target = v.fleet.panels.find((p) => p.host.environmentId === q.member.environmentId &&
      p.data?.environmentId === q.member.environmentId);
    const question=workerQuestion(q,workerHost);
    if (question) {
      const { key, body, later, params } = question;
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
            later ? "回答を追加" : "回答を送信",
            (cx) => {
              const current=v.data.peerWorkers?.find((row)=>row.requestId===q.requestId && row.item===x.id);
              if (v.closed || v.offline || v.item!==x.id || v.bot.shareViewer || v.peerQuestion!==key || current?.responding ||
                workerQuestion(current,workerOrigin(v))?.key!==key) return;
              const text = i.peerAnswer.value().trim();
              if (text) v.request(cx, "peer.respond", { ...params, body: text });
            },
            "primary",
          ),
        );
    }
    if (
      status?.worker &&
      target?.ready &&
      !target.offline &&
      target.data.chats?.some((c) => c.id === status.worker && c.bot === q.member.botId && c.kind === "worker")
    )
      box.child(
        button("peer-open", "実行先で Worker を開く", (c) => v.fleet.activate(target, c, status.worker)),
      );
    if (!q.stopped && !status?.keepOpen)
      box.child(
        button("peer-stop", "Worker を停止", (cx) =>
          v.confirmAction(
            cx,
            "peer.stopWorker",
            { ...destination, requestId: q.requestId },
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
                  ...workerHost, item: x.id,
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
                v.requestOpenChat(
                  cx,
                  "worker.start",
                  {
                    item: x.id,
                    revision: x.revision,
                    ...workerHost, expectedParent: x.chat,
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
                  { item: x.id },
                ),
              "primary",
            ),
          ),
      );
    }
  }
  pane.child(line()).child(title("アクティビティ"));
  if (v.itemOpening) pane.child(small("読み込んでいます…"));
  if (data.earlierItemEvents && v.itemHistoryLimit>=10000) pane.child(small("直近 10000 件を表示しています。"));
  if (v.offline || v.itemHistoryFailed) pane.child(button("retry-activities","再読込",cx=>v.reload(cx)));
  if (data.earlierItemEvents && (v.itemHistoryLimit||50)<10000) pane.child(button("earlier-activities","以前の履歴を表示",cx=>{
    if (!v.offline && !v.itemOpening && v.item===x.id) {
      v.itemHistoryLimit=(v.itemHistoryLimit||50)+50;
      v.itemOpening=true;
      v.reload(cx);
    }
  }));
  scrollArea.child(pane);
  v.itemDetailBottom=0;
  for (const e of data.events || []) {
    if (e.kind === "report" && !workerNote(e.body)) continue;
    const who = data.chats.find((c) => c.id === e.actor);
    const wait = waitActivity(v, x, e);
    v.itemDetailBottom++;
    scrollArea.child(
      col(3)
        .flex_none()
        .child(
          small(
            dateTime(wait?.at ?? e.created) +
              "  " +
              (who?.title || (e.actor==="owner"?"あなた":e.kind.startsWith("peer.")?e.actor:"システム")) +
              "  ·  " +
              (eventNames[e.kind] ||
                {
                  edit: "編集",
                  wait_ended: "自動化が終了",
                  report: "Worker の報告",
                  dispatch: "Worker に委任",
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
            e.kind === "unsnooze" ? "再表示しました" : wait?.text ?? e.body)),
        )
        .when(!!wait?.open, (line) => line.child(button("wait-chat-"+e.id,"会話を開く",wait.open))),
    );
  }
  if (v.picker !== "worker") {
    pendingComment(v,x,footer);
    const controls = row(3);
    const ready=commentReady(v,x);
    const reply=!v.bot.shareViewer && replyStrip(v,x,footer);
    if (!v.bot.shareViewer) {
      footer.child(pasteField(v,div(),field(i.note,2),(c,text)=>pasteItem(v,c,x,text),true));
      commentFiles(v, x, footer, controls);
    }
    controls.child(fill());
    if (targets.length > 1)
      controls.child(small(index + 1 + " / " + targets.length))
        .child(button("prev", "⌃", (cx) => navigate(-1, cx)).tooltip("前の仕事").opacity(index ? 1 : 0.35))
        .child(button("next", "⌄", (cx) => navigate(1, cx)).tooltip("次の仕事").opacity(index + 1 < targets.length ? 1 : 0.35));
    if (!v.bot.shareViewer) {
      const action=reply?"質問に返信":x.personal?"コメントを記録":"担当 Bot にコメントを送信";
      controls.child(button("note", "↑", (cx) => submitComment(v, cx, x), "raised").opacity(ready?1:0.4)
        .tooltip(action).accessibility_label(action));
    }
    footer.child(controls);
  }
  return col(0).flex_1().track_focus(v.itemListFocus).on_key_down((e,c)=>{
    if (e.is_held || v.confirm || v.offline || v.picker || v.itemMenu) return;
    if (e.keystroke==="alt-left" || e.keystroke==="cmd-[") back(v,x,c);
    else if (/^(ctrl-alt|alt-cmd|cmd-alt)-(up|down)$/.test(e.keystroke)) navigate(e.key==="up"?-1:1,c);
    else return;
    c.stop_propagation();c.notify();
  }).child(scrollArea.min_h(0)).child(line()).child(footer);
}

export function work(v, cx) {
  const key = v.room ? "home" : v.sideTab || "home";
  const pane = scroll("work-" + key + "-" + (v.item || v.room?.id || v.bot.id)).p(13);
  if (key === "files") return rightFrame(v, fileList(v, pane));
  if (key === "chats") return rightFrame(v, chatList(v, cx));
  const x = v.data.items.find((x) => x.id === v.item);
  if (x) v.workerDefault = v.data.bots.find((b) => b.id === x.bot)?.agent || v.bot.agent;
  if (x) return rightFrame(v, detail(v, pane.track_scroll(v.itemDetailScroll), x));
  v.itemsShown(cx);
  const fixed = col(6).px(13).pt(12).flex_none();
  panelHeader(v, fixed);
  if (v.options || v.showItemFilters) fixed.id("work-options").max_h(Math.max(96, v.height * 0.65)).overflow_y_scrollbar();
  const body=col(0).flex_1().min_h(0).track_focus(v.itemListFocus)
    .on_key_down((e,c)=>itemListKey(v,e,c)).child(fixed).child(list(v,pane.track_scroll(v.itemScroll),cx));
  selectionBar(v,body);
  return rightFrame(v,body);
}
