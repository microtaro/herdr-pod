import { div } from "gpui-kit";
import {
  row,
  col,
  card,
  button,
  small,
  title,
  clip,
  line,
  field,
  scroll,
  fill,
  badge,
  avatar,
  theme,
  icon,
} from "./ui.js";
import { hostName } from "./host.js";
import { dateTime, stamp } from "./model.js";
import { availableChats, openSchedule, scheduleEditor } from "./automation-editor.js";
import { scheduleText } from "./automation-draft.js";

function suggestions(v, pane) {
  const i = v.inputs;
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
                      v.saveDraft();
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
              .when(proposal.kind === "tidy", (actions) => actions.child(
                button(
                  "accept-" + proposal.id,
                  "採用",
                  (cx) =>
                    v.confirmAction(
                      cx,
                      "suggestion.accept",
                      { id: proposal.id },
                      "元の記憶を履歴に残し、新しい内容に更新しますか？",
                    ),
                  "raised",
                ),
              )),
          ),
      );
    }
  }
  return pane;
}
function scheduleRuntime(v, pane) {
  const timer = v.data.timer;
  const active =
    timer &&
    (v.data.separateCore ||
      v.terms.some(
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
    active ||
    v.data.github?.connected ||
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
  return pane;
}

const executionStatus = (x) =>
  ({ skipped_missed: "猶予時間を超過", skipped_precheck: "事前確認で保留" })[x.status] ||
  { sent: "終了", canceled: "取消", failed: "失敗", queued: "待機中", running: "実行中" }[x.delivery] ||
  x.status ||
  x.delivery;

function history(v, pane, q) {
  if (v.focusJob)
    pane.child(button("history-return", "‹ 予定に戻る", () => { v.autoPage = "list"; }));
  const entries = (v.data.executions || []).filter((x) => {
    if (v.focusJob && v.focusJob !== x.job) return false;
    const j = v.data.jobs.find((j) => j.id === x.job);
    return [j?.title, x.prompt, executionStatus(x)].join(" ").toLowerCase().includes(q);
  });
  if (!entries.length) return pane.child(small("実行履歴はまだありません。").p(12));
  for (const x of entries) {
    const job = v.data.jobs.find((j) => j.id === x.job);
    const chat = v.data.chats.find((c) => c.id === x.chat);
    const block = card()
      .child(
        row()
          .child(clip(job?.title || "削除した予定"))
          .child(badge(executionStatus(x))),
      )
      .child(small(dateTime(x.created)))
      .child(div().child(x.prompt));
    if (x.project_reply) block.child(div().child(x.project_reply));
    if (x.error) block.child(small(x.error, theme().blocked));
    if (chat) block.child(button("run-chat-" + x.id, "会話を開く", (cx) => v.select(cx, chat.id)));
    pane.child(block);
  }
  return pane;
}

export function automations(v) {
  if (v.autoPage === "create" && v.automation) return scheduleEditor(v);
  const i = v.inputs;
  const active = v.autoPage || "list";
  const page = col(0).flex_1().bg(theme().surface);
  const head = row(6)
    .p(10)
    .flex_none()
    .flex_wrap()
    .child(button("close-auto", "‹", () => v.dismiss()).tooltip("戻る"))
    .child(title("オートメーション"))
    .child(fill())
    .child(button("refresh-auto", icon("refresh"), (cx) => v.reload(cx)).tooltip("オートメーションを更新"))
    .child(button("new-job", "＋ 新規オートメーション", () => openSchedule(v), "primary"));
  const tabs = row(3).px(12).py(7).flex_none().flex_wrap();
  const choices = [
    ["list", "自動化"],
    ["history", "実行履歴"],
  ];
  if (!v.fleet.settings)
    choices.push(["proposals", "提案" + (v.data.unseenSuggestions ? "　" + v.data.unseenSuggestions : "")]);
  choices.push(["runtime", "実行設定"]);
  for (const [key, label] of choices)
    tabs.child(
      button(
        "show-" + key,
        label,
        () => {
          v.autoPage = key;
          v.focusJob = null;
        },
        active === key ? "selected" : "quiet",
      ),
    );
  tabs.child(fill());
  if (active === "list") {
    const statuses = { all: "フィルター", on: "オンのみ", off: "オフのみ" };
    tabs.child(
      button(
        "filter-jobs",
        row(3)
          .child(icon("filter"))
          .child(statuses[v.jobStatus] || statuses.all),
        () => {
          v.jobStatus = { all: "on", on: "off", off: "all" }[v.jobStatus || "all"];
        },
      ),
    );
  }
  if (["list", "history"].includes(active))
    tabs.child(
      field(i.jobSearch)
        .w(Math.min(246, Math.max(130, v.width * 0.27)))
        .h(32),
    );
  const pane = scroll("automation-" + active + (v.focusJob || ""))
    .p(16)
    .gap(9);
  const q = i.jobSearch.value().trim().toLowerCase();
  if (active === "runtime") scheduleRuntime(v, pane);
  else if (active === "proposals") suggestions(v, pane);
  else if (active === "history") history(v, pane, q);
  else jobs(v, pane, q);
  return page.child(head).child(line()).child(tabs).child(line()).child(pane);
}

function jobs(v, pane, q) {
  const options = availableChats(v);
  const i = v.inputs;
  const jobs = v.data.jobs.filter((j) => {
    if (j.kind === "look" && v.data.lookPolicies?.some((p) => p.job === j.id)) return false;
    const c = options.find((c) => c.id === j.chat) || v.data.chats.find((c) => c.id === j.chat);
    const b = c?.projectTarget || v.data.bots.find((b) => b.id === c?.bot);
    return (
      (!q || [j.title, j.prompt, c?.title, b?.name].join(" ").toLowerCase().includes(q)) &&
      (v.jobStatus === "on" ? !!j.enabled : v.jobStatus === "off" ? !j.enabled : true)
    );
  });
  if (!jobs.length) {
    if (q || (v.jobStatus && v.jobStatus !== "all"))
      return pane.child(small("一致するオートメーションはありません。").p(10));
    return pane.child(
      col(10)
        .pt(52)
        .items_center()
        .child(title("オートメーションはまだありません"))
        .child(small("ボットまたはプロジェクトを選んで実行を予約できます。"))
        .child(button("first-job", "＋ 新規オートメーション", () => openSchedule(v), "raised")),
    );
  }
  if (v.data.features?.bots === false || v.data.features?.automations === false)
    pane.child(small("実行はオフです。Mods 設定で有効にできます。", theme().blocked));
  const selected = jobs.some((j) => j.id === v.focusJob);
  for (const j of jobs) {
    const ch = options.find((c) => c.id === j.chat) || v.data.chats.find((c) => c.id === j.chat);
    const b = ch?.projectTarget || v.data.bots.find((b) => b.id === ch?.bot);
    if (!b) {
      pane.child(small(j.title + "　担当が見つかりません"));
      continue;
    }
    if (!selected) {
      const label = col(3)
        .flex_1()
        .child(clip(j.title).font_semibold())
        .child(small(b.name + " · " + ch.title).truncate());
      const when = col(3)
        .flex_1()
        .child(small(scheduleText(j), theme().foreground).truncate())
        .child(
          small(
            j.enabled && j.next_run ? "次回 " + dateTime(j.next_run) : j.enabled ? "有効" : "オフ",
          ).truncate(),
        );
      const desc = row(10).flex_1().child(ch.projectTarget ? icon("folder", 22) : avatar(b, 28)).child(label).child(when);
      pane
        .child(
          row(4)
            .flex_none()
            .child(
              button("job-id-" + j.id, desc, () => {
                v.focusJob = j.id;
              })
                .flex_1()
                .min_w(0)
                .tooltip(j.prompt),
            )
            .child(
              button(
                "switch-" + j.id,
                j.enabled ? "オン" : "オフ",
                (cx) => {
                  if (j.enabled) v.request(cx, "job.toggle", { job: j.id });
                  else
                    v.confirmAction(
                      cx,
                      "job.toggle",
                      { job: j.id },
                      "「" + j.title + "」の自動実行を有効にしますか？",
                    );
                },
                j.enabled ? "selected" : "raised",
              ),
            )
            .when(
              options.some((c) => c.id === j.chat),
              (el) => el.child(button("edit-" + j.id, "編集", () => openSchedule(v, j))),
            ),
        )
        .child(line());
      continue;
    }
    if (j.id !== v.focusJob) continue;
    pane.child(
      button("back-jobs", "‹ オートメーション", () => {
        v.focusJob = null;
      }),
    );
    pane.child(
      card()
        .child(
          row()
            .child(ch.projectTarget ? icon("folder", 22) : avatar(b))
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
        .child(
          button("history-" + j.id, v.chat && !v.fleet.settings ? "過去の実行をすべて見る" : "実行履歴", (cx) => {
            if (v.chat && !v.fleet.settings) v.openRecords(cx, "jobs", j.id);
            else {
              v.autoPage = "history";
              v.inputs.jobSearch.set_value("");
            }
          }),
        )
        .children(
          (v.data.executions || [])
            .filter((x) => x.job === j.id && ["sent", "failed", "canceled"].includes(x.delivery))
            .slice(0, 3)
            .map((x) =>
              button("rerun-" + x.id, "実行 #" + x.id + " を再実行", (cx) =>
                v.confirmAction(
                  cx,
                  "job.rerun",
                  { job: j.id, execution: x.id },
                  "元の対象日時を使い、現在の予定の設定で再実行しますか？　" + j.prompt.slice(0, 180),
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
            (j.timezone || hostName(v.host)) +
              (j.catchup ? " · 実行漏れを補う" : "") +
              (j.item ? " · #" + j.item : ""),
          ),
        )
        .when(
          options.some((c) => c.id === j.chat),
          (e) =>
            e.child(
              button("edit-job-" + j.id, "編集", () => {
                openSchedule(v, j);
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
            .when(!ch.projectTarget,(el) => el.child(button("view-" + j.id, "会話へ", (cx) => v.select(cx, j.chat))))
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
