import {
  row,
  col,
  fill,
  line,
  field,
  form,
  title,
  small,
  clip,
  button,
  avatar,
  scroll,
  theme,
  icon,
} from "./ui.js";
import { draftFor, frequencies, saveSchedule } from "./automation-draft.js";
import { agentName, permissionChoices } from "./launch-options.js";
import { modelPicker } from "./model-picker.js";
import { hostName } from "./host.js";
import { toggle } from "./editor-parts.js";
import { projectChoices } from "./projects.js";

const fields = {
  job: "title",
  prompt: "prompt",
  at: "at",
  timezone: "timezone",
  jobModel: "model",
  jobCheck: "precheck",
  jobTimeout: "timeout",
  jobBranch: "baseBranch",
  jobArgs: "args",
};

function take(v) {
  const d = { ...v.automation };
  for (const [key, prop] of Object.entries(fields)) d[prop] = v.inputs[key].value();
  return d;
}
export function projectTargets(v) {
  const choices = projectChoices(v);
  const rows = [];
  const add = (id, root, name, agent) =>
    rows.push({
      id,
      kind: "project",
      agent,
      model: "",
      title: "プロジェクト",
      projectTarget: { name, agent, permission: "standard", project: root, model: "" },
    });
  for (const r of v.data.projectJobs || [])
    add(r.id, r.root, choices.find((s) => s.folder === r.root)?.name || r.root, r.agent);
  for (const s of choices)
    if (!rows.some((r) => r.projectTarget.project === s.folder))
      add(
        "project:" + s.folder,
        s.folder,
        s.name,
        v.agentOptions?.find((a) => a.installed)?.agent || "codex",
      );
  return rows;
}
function targetBot(v, c) {
  return c?.projectTarget || v.data.bots.find((b) => b.id === c?.bot);
}
export function availableChats(v) {
  return v.data.chats
    .filter(
      (c) =>
        !c.closed &&
        ["home", "chat", "group"].includes(c.kind) &&
        v.data.bots.some((b) => b.id === c.bot && !b.archived),
    )
    .concat(projectTargets(v));
}
function selectTarget(v, chat, job) {
  const b = targetBot(v, chat);
  const d = draftFor(job, chat, b);
  if (!job && v.automation) {
    const prior = take(v);
    for (const k of ["title", "prompt", "days", "at", "timezone", "grace"]) d[k] = prior[k];
    if (chat.kind === "home" && prior.destination !== "project") {
      d.destination = prior.destination;
      d.results = prior.results;
      d.react = prior.react;
    }
  }
  v.automation = d;
  for (const [key, prop] of Object.entries(fields)) v.inputs[key].set_value(d[prop]);
  v.pickJobChat = v.jobSelect = false;
}

export function openSchedule(v, job = null) {
  const chats = availableChats(v);
  const target =
    chats.find((c) => c.id === (job?.chat || v.cid)) ||
    chats.find((c) => c.id === v.chat?.parent) ||
    chats.find((c) => c.kind === "home" && c.bot === v.bot?.id) ||
    chats[0];
  v.mode = "auto";
  v.autoPage = "create";
  v.panel = 1;
  v.automation = null;
  v.error = "";
  selectTarget(v, target, job);
  v.jobOriginal = JSON.stringify(take(v));
  v.editorFocus.focus();
}

export function endSchedule(v) {
  if (v.busy) return;
  if (v.jobSelect || v.pickJobChat) {
    v.jobSelect = v.pickJobChat = false;
    return;
  }
  const close = () => {
    v.autoPage = "list";
    v.error = "";
    v.automation = null;
  };
  if (!v.automation || JSON.stringify(take(v)) === v.jobOriginal) return close();
  v.confirm = {
    message: "オートメーションの変更を破棄しますか？",
    yes: "破棄",
    cancel: "編集を続ける",
    save: close,
  };
}

export function commitSchedule(v, cx) {
  if (v.busy || !v.automation) return;
  const d = take(v);
  const c = availableChats(v).find((c) => c.id === d.chat);
  const b = targetBot(v, c);
  let op, params;
  try {
    ({ op, params } = saveSchedule(d, c, b));
  } catch (e) {
    v.error = String(e.message || e);
    return;
  }
  const save = (ctx) =>
    v.request(ctx, op, params, (r) => {
      if (v.mode !== "auto") return;
      v.focusJob = null;
      v.autoPage = "list";
      v.automation = null;
      v.inputs.jobSearch.set_value("");
      v.jobStatus = "all";
    });
  if (d.precheck.trim() && d.precheck !== d.definition.precheck?.command)
    v.confirm = {
      message: "実行前に " + hostName(v.host) + " でこのコマンドを実行します。保存しますか？　" + d.precheck,
      yes: "保存",
      cancel: "戻る",
      save,
    };
  else if (d.enabled && !JSON.parse(v.jobOriginal).enabled)
    v.confirm = {
      message: "予定を有効にし、自動実行を開始しますか？",
      yes: "有効にして保存",
      cancel: "戻る",
      save,
    };
  else save(cx);
}

function choice(v, d, key, entries, after) {
  const picked = entries.find(([id]) => id === d[key]);
  const open = v.jobSelect === key;
  const box = col(4)
    .flex_none()
    .child(
      button(
        "schedule-" + key,
        row()
          .flex_1()
          .child(clip(picked?.[1] || String(d[key])))
          .child(small(open ? "▴" : "⌄")),
        () => {
          v.jobSelect = open ? false : key;
          v.pickJobChat = false;
        },
        "raised",
      ),
    );
  if (open) {
    const list = col(2)
      .id("options-" + key)
      .max_h(200)
      .overflow_y_scrollbar();
    for (const [id, name] of entries)
      list.child(
        button(
          "opt-" + key + "-" + id,
          clip((id === d[key] ? "✓  " : "    ") + name),
          () => {
            d[key] = id;
            v.jobSelect = false;
            after?.(id);
          },
          id === d[key] ? "selected" : "quiet",
        ),
      );
    box.child(list);
  }
  return box;
}
function scheduleFields(v, pane, d, c, b, options) {
  const i = v.inputs;
  const ownChat = d.destination === "chat";
  const project = d.destination === "project";
  const agent = d.agent;
  const canCheck = v.agentOptions?.find((a) => a.agent === c.agent)?.readOnly !== false;
  const permissions = permissionChoices(agent).find(
    ([k]) => k === (d.kind === "normal" ? b.permission : "read"),
  );
  function agentField() {
    pane.child(small("AGENT"));
    if (!d.id && !ownChat && !project)
      pane.child(modelPicker(v, "jobModel", agent === b.agent && !d.effort ? b.name + " と同じ" : ""));
    else if (project && !d.id)
      pane.child(
        choice(
          v,
          d,
          "agent",
          v.agentOptions.filter((a) => a.installed).map((a) => [a.agent, agentName(a.agent)]),
          () => { d.permission = "standard"; },
        ),
      );
    else
      pane.child(
        row()
          .h(34)
          .px(8)
          .rounded(7)
          .bg(theme().raised)
          .child(c.projectTarget ? icon("folder", 17) : avatar(b, 21))
          .child(
            clip([agentName(agent), d.model || (ownChat ? c.model : b.model)].filter(Boolean).join(" · ")),
          ),
      );
    if (c.projectTarget) {
      const modes = permissionChoices(agent, v.agentOptions?.find((o) => o.agent === agent)?.readOnly !== false);
      pane.child(small("権限")).child(choice(v, d, "permission", modes));
      const selected = modes.find(([k]) => k === d.permission);
      if (selected && d.permission !== "standard") pane.child(small(selected[2]));
    } else if (project)
      pane.child(
        row()
          .child(small("権限"))
          .child(fill())
          .child(icon("shield", 13))
          .child(small(permissions?.[1] || "ボットに従う")),
      );
    if (project) {
      if (!d.id && !d.reuse) pane.child(form("追加の引数", i.jobArgs));
      else if (d.args) pane.child(small("引数　" + d.args));
    }
    if (project)
      pane
        .child(line())
        .child(small("ホスト"))
        .child(small(hostName(v.host)))
        .child(small("このホストが保存して実行します。"));
  }
  function timing() {
    pane
      .child(line())
      .child(small(project ? "スケジュール" : "タイミング"))
      .child(
        choice(v, d, "days", frequencies, (k) => {
          if (k !== "event" && d.results === "thread") d.results = "chat";
          if (!["once", "event", "cron", "rrule"].includes(k) && !/^\d{1,2}:\d{2}$/.test(i.at.value()))
            i.at.set_value("09:00");
        }),
      );
    const label =
      { cron: "分 時 日 月 曜日", rrule: "RRULE", once: "実行日時　YYYY-MM-DD HH:MM", event: "イベント名" }[
        d.days
      ] || "時刻";
    pane.child(form(label, i.at));
  }
  if (project) agentField();
  pane.child(small("ボットまたはプロジェクト"));
  if (!d.id) {
    pane.child(
      button(
        "target-chat",
        row()
          .flex_1()
          .child(c.projectTarget ? icon("folder", 17) : avatar(b, 20))
          .child(
            clip(
              c.projectTarget
                ? "プロジェクト · " + b.name
                : c.kind === "home"
                  ? "ボット · " + b.name
                  : b.name + "  ·  " + c.title,
            ),
          )
          .child(small("⌄")),
        () => {
          v.pickJobChat = !v.pickJobChat;
          if (v.pickJobChat) {
            i.jobTarget.set_value("");
            i.jobTarget.focus();
          }
          v.jobSelect = false;
        },
        "raised",
      ),
    );
    if (v.pickJobChat) {
      const list = col(2).id("pick-job-target").max_h(206).overflow_y_scrollbar();
      const query = i.jobTarget.value().trim().toLowerCase();
      pane.child(field(i.jobTarget).flex_none());
      let found = false;
      for (const target of options) {
        const actor = targetBot(v, target);
        if (query && ![actor.name, target.title, actor.project].some((s) => s?.toLowerCase().includes(query)))
          continue;
        found = true;
        list.child(
          button(
            "target-" + target.id,
            clip(
              target.projectTarget
                ? "プロジェクト · " + actor.name
                : target.kind === "home"
                  ? "ボット · " + actor.name
                  : actor.name + "  ·  " + target.title,
            ),
            () => selectTarget(v, target, null),
            c.id === target.id ? "selected" : "quiet",
          ),
        );
      }
      pane.child(found ? list : small("一致するボットやプロジェクトがありません。"));
    }
    if (!project) timing();
    if (d.kind === "normal" && !c.projectTarget)
      pane.child(small("実行場所")).child(
        choice(
          v,
          d,
          "destination",
          [
            ...(c.kind === "home" ? [["new", "毎回新規の会話"]] : []),
            ["chat", c.kind === "home" ? b.name + " のチャット" : "選択したチャット"],
            ...(b.project && c.kind === "home" ? [["project", "プロジェクト"]] : []),
          ],
          (dest) => {
            d.agent = dest === "chat" ? c.agent : b.agent;
            d.item = null;
            d.effort = "";
            d.reuse = false;
            i.jobModel.set_value("");
          },
        ),
      );
    if (project) {
      pane
        .child(small(b.project))
        .child(small("ワークスペース"))
        .child(
          choice(
            v,
            d,
            "projectMode",
            [
              ["existing", "既存の作業場所"],
              ["new_per_run", "実行ごとに新しい作業ツリー"],
            ],
            () => {
              d.reuse = false;
            },
          ),
        );
      if (d.projectMode === "existing")
        pane.child(small("セッション")).child(
          choice(v, d, "reuse", [
            [false, "新規"],
            [true, "再利用"],
          ]),
        );
      else pane.child(form("ベースブランチ（任意）", i.jobBranch));
    } else if (!ownChat) {
      agentField();
    }
  } else {
    pane
      .child(small(b.name + " · " + c.title))
      .child(
        small(
          project ? d.definition.repo || "プロジェクト" : ownChat ? "選択したチャット" : "新しいチャット",
        ),
      );
  }
  if (project || d.id) timing();
  if (d.id && !project && !ownChat) agentField();
  if (!project && !ownChat && (!d.id || d.definition.bot?.runsIn === "new")) {
    pane
      .child(small("結果の送信先"))
      .child(
        choice(v, d, "results", [
          ["chat", b.name + " のチャット"],
          ...(d.days === "event" ? [["thread", "イベントのスレッド"]] : []),
          ["none", "送らない"],
        ]),
      );
    if (d.results === "chat")
      pane
        .child(
          row()
            .child(clip(b.name + " に反応させる"))
            .child(
              toggle("job-react", d.react, b.name + " に反応させる", () => {
                d.react = !d.react;
              }),
            ),
        )
        .child(small("結果を受け取るたびに、このボットが応答を生成します。"));
  }
  if (d.days !== "event") {
    pane.child(form("タイムゾーン（空欄で実行先に従う）", i.timezone));
    const grace = [
      [0, "なし"],
      [15, "15 分"],
      [60, "1 時間"],
      [360, "6 時間"],
      [720, "12 時間"],
      [1440, "24 時間"],
    ];
    if (!grace.some(([n]) => n === d.grace)) grace.push([d.grace, d.grace + " 分"]);
    pane.child(small("実行漏れの猶予時間")).child(choice(v, d, "grace", grace));
  }
  const check = d.checkOpen ?? !!d.precheck;
  pane.child(
    button("show-check", (check ? "▾" : "›") + "　事前チェック", () => {
      d.checkOpen = !check;
    }),
  );
  if (check)
    pane
      .child(form("実行前のコマンド（空欄で無効）", i.jobCheck, 2))
      .child(form("制限時間（秒）", i.jobTimeout));
  if (ownChat && !d.id && c.kind === "home" && canCheck)
    pane
      .child(line())
      .child(small("実行内容の種類"))
      .child(
        choice(
          v,
          d,
          "kind",
          [
            ["normal", "定期実行"],
            ["look", "仕事の提案"],
            ["tidy", "記憶の整理"],
          ],
          () => {
            d.item = null;
          },
        ),
      );
  if (d.kind !== "normal") pane.child(small("提案は確認して採用するまで反映されません。"));
  const tasks = v.data.items.filter(
    (x) => x.chat === c.id && !x.personal && !["done", "canceled"].includes(x.state),
  );
  if (ownChat && d.kind === "normal" && (tasks.length || d.item))
    pane
      .child(small("関連する項目"))
      .child(choice(v, d, "item", [[null, "なし"], ...tasks.map((x) => [x.id, "#" + x.id + " " + x.title])]));
}

export function scheduleEditor(v) {
  const d = v.automation,
    t = theme(),
    i = v.inputs;
  const options = availableChats(v),
    target = options.find((c) => c.id === d.chat);
  const bot = targetBot(v, target);
  const narrow = v.width < 680;
  const frame = col(0)
    .flex_1()
    .items_center()
    .justify_center()
    .p(narrow ? 6 : 12)
    .bg(t.background);
  const sheet = col(0)
    .w_full()
    .h_full()
    .max_w(1080)
    .max_h(816)
    .border_1()
    .border_color(t.border)
    .bg(t.surface)
    .rounded(11)
    .overflow_hidden();
  sheet
    .child(
      row()
        .flex_none()
        .px(14)
        .h(48)
        .child(title(d.id ? "オートメーションを編集" : "新規オートメーション"))
        .child(fill())
        .child(button("cancel", "×", () => endSchedule(v))),
    )
    .child(line());
  if (!target || !bot) {
    sheet.child(
      scroll("no-target")
        .p(18)
        .child(small("実行するボットまたはプロジェクトを追加してください。"))
        .child(button("auto-new-bot", "＋ 新規ボット", () => v.edit(null), "raised")),
    );
    return frame.child(sheet);
  }
  const main = scroll("job-left").gap(12).p(16);
  main
    .child(field(i.job).flex_none())
    .child(
      field(i.prompt, narrow ? 5 : Math.max(6, Math.min(19, Math.floor((v.height - 275) / 21)))).flex_none(),
    );
  const right = narrow
    ? main
    : scroll("job-right").flex_none().w(312).p(16).border_l_1().border_color(t.border);
  scheduleFields(v, right, d, target, bot, options);
  if (narrow) sheet.child(main);
  else sheet.child(row(0).items_stretch().flex_1().min_h(0).child(main).child(right));
  const foot = row(5)
    .flex_none()
    .flex_wrap()
    .p(10)
    .child(
      button("initial-enabled", (d.enabled ? "☑ " : "☐ ") + "有効", () => {
        d.enabled = !d.enabled;
      }),
    )
    .child(fill())
    .child(button("cancel-edit", "キャンセル", () => endSchedule(v)))
    .child(button("job-create", d.id ? "保存" : "作成", (cx) => commitSchedule(v, cx), "primary"));
  sheet.child(line()).child(foot);
  return frame.child(sheet);
}
