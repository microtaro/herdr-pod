import { repositories, taskForm } from "./projects.js";
import { memoryEditor } from "./editor-memory.js";
import { noteButton } from "./note-tab.js";
import { changeControl, changeLaunch, changeSwitch } from "./setting-changes.js";
import { div, Background, PathBuilder } from "gpui-kit";
import { window as appWindow } from "herdr";
import { openConnectors } from "./connectors.js";
import { hostName } from "./host.js";
import { toolSettings } from "./tools.js";
import { notificationChoices } from "./notifications.js";
import { dateTime } from "./model.js";
import {
  templateParts,
  templateList,
  editorPopup,
  modal,
  page,
  popup,
  settingBox,
  inset,
  toggle,
  runsOn,
  projectButton,
} from "./editor-parts.js";
import { importFields, importPreview, shareFields, skillFields } from "./editor-files.js";
import { modelPicker, permissionOptions } from "./model-picker.js";
import { setupLabel, permissionRows } from "./launch-options.js";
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
  theme,
} from "./ui.js";

const pages = {
  rename: "名前を変更",
  agent: "Agent とモデル",
  permission: "権限",
  host: "コンピュータ",
  project: "プロジェクト",
  repositories: "プロジェクト設定",
  task: "ワークツリーを作成する",
  look: "見回り",
  tidy: "メモリーのメンテナンス",
  role: "ソウル",
  memory: "メモリー",
  people: "質問できる人",
  tools: "ツール",
  skills: "スキル",
  sharing: "共有",
  remove: "ボットを削除",
  more: "その他の設定",
  import: "別のアプリからインポート",
  package: "ファイルから取り込む",
};

const scheduleNames = [
  ["every-2h", "2 時間ごと"],
  ["every-4h", "4 時間ごと"],
  ["twice-daily", "朝と午後"],
  ["mornings", "毎朝"],
];
const group = (key) => small(key).font_semibold().pl(10).pt(4).flex_none();
const textFields = ["name", "role", "memory", "project", "model", "folder", "idle"];
const flags = [
  "emoji",
  "portrait",
  "face",
  "outfit",
  "color",
  "agent",
  "effort",
  "permission",
  "follow",
  "hostMcp",
  "delegate",
  "codeWork",
  "questions",
  "greet",
  "template",
  "importFolder",
  "includeParts",
];

// Shortcuts follow the desktop, including when the bot runs on another OS.
export function editorShortcut() {
  return appWindow()?.platform === "macos"
    ? { key: "cmd-enter", label: "⌘" }
    : { key: "ctrl-enter", label: "Ctrl" };
}

export function editorChanges(v) {
  if (!v.profile) return {};
  const changes = {};
  for (const key of ["paused", "muted", "notifications", "itemsStale", "lookAround", "tidyUp"]) {
    const value = v.schedule[key];
    if (JSON.stringify(value) !== JSON.stringify(v.initialSchedule[key])) changes[key] = value;
  }
  return changes;
}
function signature(v) {
  // An acknowledged choice becomes the baseline only for that control.
  // The name, role and memory can contain other unsaved changes.
  const value = (key, raw) => {
    if (!v.profile) return raw;
    if (key === "memory" || key === "role") return raw === v.savedNotes[key] ? null : raw;
    if (key === "delegate") return raw === !!v.profile.delegate ? null : raw;
    return ["agent", "model", "effort", "permission", "project"].includes(key) &&
      raw === (v.profile[key] || "")
      ? null
      : raw;
  };
  return JSON.stringify([
    textFields.map((key) => value(key, v.inputs[key].value())),
    flags.map((key) => value(key, v[key])),
    editorChanges(v),
    v.keptSkills,
    v.inputs.lookFocus.value(),
    v.inputs.tidyAt.value(),
    v.inputs.newFact.value(),
  ]);
}
export function startEditor(v, p) {
  v.controlQueue = { saving: false, pending: {} };
  const data = p?.maintenance;
  const look = data?.look?.policy
    ? JSON.parse(data.look.policy)
    : { on: !p && ["claude", "codex"].includes(v.agent), every: "every-4h", weekdaysOnly: true, focus: "" };
  const tidy = data?.tidyUp?.setting || { on: !!p?.auto_tidy, every: "night", at: "03:00" };
  v.schedule = {
    paused: !!p?.paused,
    muted: !!p?.muted,
    notifications: notificationChoices(p),
    itemsStale: p?.stale_days ?? "never",
    lookAround: look,
    tidyUp: tidy,
  };
  v.initialSchedule = JSON.parse(JSON.stringify(v.schedule));
  v.inputs.lookFocus.set_value(look.focus || "");
  v.inputs.tidyAt.set_value(tidy.at);
  v.inputs.newFact.set_value("");
  v.factRows = p?.facts || [];
  v.factBody = v.inputs.memory.value();
  v.savedNotes = { memory: v.factBody, role: v.inputs.role.value() };
  v.noteVersions = {};
  v.selectedChange = null;
  v.topic = null;
  v.editLine = v.factChanges = null;
  v.factLimit = 20;
  v.defaultAgent = v.data?.choices?.defaultAgent || v.agent;
  v.chatDefault = !p;
  v.editorPage = v.popup = v.category = v.browsing = "";
  v.categories = v.allLooks = v.soulEdit = v.memoryHistory = v.memoryEdit = false;
  v.showStale = v.showFrequency = v.submitted = false;
  v.original = signature(v);
}

export function editorGuard(v, cx, next) {
  const editing =
    ["edit", "new", "templates"].includes(v.mode) ||
    (["connectors", "github"].includes(v.mode) && v.connectors?.from === "edit");
  if (editing && signature(v) !== v.original) {
    v.confirm = {
      message: "保存されていない変更を破棄しますか？",
      yes: "破棄",
      cancel: "キャンセル",
      save: next,
    };
  } else next(cx);
}

export function closeEditor(v) {
  if (v.busy || v.controlQueue?.saving) return;
  if (v.popup) return popup(v, "");
  if (v.mode === "templates" && v.creationEntry === "templates") return v.dismiss();
  if (v.mode === "new" && v.editorPage && v.editorPage === v.creationEntry) return v.dismiss();
  if (v.mode === "templates") {
    v.mode = "new";
    page(v);
    return;
  }
  if (v.editorPage === "memory" && v.topic) {
    v.topic = null;
    return;
  }
  if (v.editorPage) {
    page(v);
    return;
  }
  // Escape or × explicitly closes a new bot. Navigation away from a draft
  // and changes to an existing bot still have separate discard guards.
  if (v.mode === "new") return v.dismiss();
  if (signature(v) !== v.original) {
    v.confirm = {
      message: "保存されていない変更を破棄しますか？",
      yes: "破棄",
      cancel: "キャンセル",
      save: () => v.dismiss(),
    };
  } else v.dismiss();
}

function face(v, size) {
  const tile = col(0).relative().size(size).child(avatar(v, size));
  if (size > 40)
    tile.child(
      row(0)
        .absolute()
        .right(-3)
        .bottom(-3)
        .size(22)
        .justify_center()
        .rounded(12)
        .bg(theme().surface)
        .border_1()
        .border_color(theme().border)
        .child(icon("edit", 12)),
    );
  return button("face", tile, () => popup(v, "looks"))
    .p(1)
    .tooltip("画像を変更")
    .accessibility_label("画像を変更");
}

function extra(v, panel) {
  const i = v.inputs;
  if (v.mode === "new")
    panel.child(
      button("greet", (v.greet ? "☑ " : "☐ ") + "作成したら役割を相談する", () => {
        v.greet = !v.greet;
      }),
    );
  panel.child(form("フォルダー", i.folder));
  if (v.data.folders?.length)
    panel.child(
      row()
        .flex_wrap()
        .flex_none()
        .children(v.data.folders.map((f) => button("folder-" + f, f, () => i.folder.set_value(f), "raised"))),
    );
  if (v.mode === "new") {
    panel.child(form("メモリー", i.memory, 4));
    if (i.project.value()) delegate(v, panel);
  }
  panel.child(form("接続を保持する時間（分）　0 で無期限", i.idle));
  if (["codex", "claude"].includes(v.agent))
    panel.child(group("実行中の追記")).child(
      row(4)
        .flex_none()
        .flex_wrap()
        .children(
          [
            ["inherit", "既定"],
            ["queue", "次の順番に入れる"],
            ["steer", "実行中に伝える"],
          ].map(([id, label]) =>
            button(
              "follow-" + id,
              label,
              () => {
                v.follow = id;
              },
              v.follow === id ? "selected" : "quiet",
            ),
          ),
        ),
    );
}

function delegate(v, panel) {
  panel
    .child(
      button(
        "delegate",
        (v.delegate ? "☑ " : "☐ ") + "Worker の自動起動を許可",
        () => {
          v.delegate = !v.delegate;
        },
        "raised",
      ),
    )
    .child(
      small("オンにすると、リンクしたプロジェクトに専用ブランチと worktree を作って仕事を依頼できます。"),
    );
}

function createForm(v, box) {
  const i = v.inputs,
    t = theme();
  const importing = ["import", "package"].includes(v.editorPage);
  const extended = v.editorPage === "more";
  const invalid = v.submitted && !i.name.value().trim();
  const rect = PathBuilder.fill()
    .move_to(0, 0)
    .line_to("100%", 0)
    .line_to("100%", "100%")
    .line_to(0, "100%")
    .close()
    .build();
  box.relative().child(
    globalThis.window
      .paint_path(
        rect,
        Background.linear_gradient(180, v.color.slice(0, 7) + "44", v.color.slice(0, 7) + "00"),
      )
      .absolute()
      .top(0)
      .left(0)
      .w_full()
      .h(122),
  );
  box.child(div().h(5).flex_none());
  const head = row().px(17).pt(11).flex_none();
  if (v.editorPage && v.editorPage !== v.creationEntry)
    head.child(button("creation-back", "‹", () => page(v)).tooltip("戻る"));
  head
    .child(title(pages[v.editorPage] || "新規ボット"))
    .child(fill())
    .when(!v.editorPage, (el) =>
      el.child(button("more", "•••", () => page(v, "more")).tooltip("その他の設定")),
    )
    .child(button("dismiss", "×", () => closeEditor(v)).tooltip("閉じる"));
  const panel = scroll("creation-" + v.editorPage)
    .gap(12)
    .px(18)
    .py(9)
    .track_scroll(v.editorPage ? v.pageScroll : v.settingsScroll);
  box.child(head);
  if (extended) extra(v, panel);
  else {
    if (v.editorPage !== "package")
      panel.child(
        row(10)
          .flex_none()
          .child(face(v, 62))
          .child(
            col(2)
              .flex_1()
              .child(
                field(i.name)
                  .h(40)
                  .px(4)
                  .bg("#00000000")
                  .border_color(invalid ? t.blocked : "#00000000")
                  .font_semibold()
                  .text_size(20),
              )
              .when(invalid, (el) => el.child(small("名前を入力", t.blocked))),
          ),
      );
    if (!importing) panel.child(field(i.role, 5).flex_none());
    if (v.editorPage !== "package") panel.child(runsOn(v));
    else panel.child(small("実行先　" + hostName(v.host)));
    const choice = v.agentOptions?.find((a) => a.agent === v.agent);
    if (choice && !choice.installed) panel.child(small("このホストで Agent が見つかりません。", t.blocked));
    if (importing) {
      panel.child(line());
      importFields(v, panel);
    } else {
      panel.child(row().flex_none().child(projectButton(v)));
      if (v.template) templateParts(v, panel);
      importPreview(v, panel);
    }
  }
  const foot = row(6).flex_none().px(15).pb(14).pt(4);
  if (extended || importing)
    foot
      .child(fill())
      .child(button("creation-return", importing ? "キャンセル" : "完了", () => closeEditor(v), "raised"));
  else {
    foot.child(fill());
    if (v.template || (!v.importFolder && !i.name.value() && !i.role.value())) {
      foot.child(
        button("templates", v.template ? "‹ テンプレート" : "▦  テンプレート", () => {
          const open = () => {
            v.mode = "templates";
          };
          if (v.original !== signature(v) && !v.template)
            v.confirm = {
              message: "新規ボットの入力を破棄してテンプレートを開きますか？",
              yes: "破棄",
              cancel: "キャンセル",
              save: () => {
                v.edit(null);
                open();
              },
            };
          else open();
        }),
      );
    }
    foot.child(button("save", v.busy ? "作成中…" : "作成　" + editorShortcut().label + " ↵", (cx) => v.commit(cx), "primary"));
  }
  box.child(panel).child(foot);
}

function notificationSettings(v, s) {
  const box = settingBox();
  for (const [key, label, hint] of [
    ["muted", "通知をミュート", "通知を停止します。未読の表示は残ります。"],
    ["needsPermission", "許可が必要", "ボットや Worker に承認が必要なとき。"],
    ["taskComplete", "タスク完了", "会話、自動化、Worker が完了したとき。"],
    ["couldNotFinish", "完了できなかった場合", "自動化または Worker が失敗したとき。"],
  ]) {
    const target = key === "muted" ? s : s.notifications;
    if (target !== s) box.child(line());
    box.child(
      row(6)
        .px(10)
        .py(8)
        .child(col(2).flex_1().child(clip(label).font_semibold()).child(small(hint)))
        .child(
          toggle("notify-" + key, target[key], label, (c) => {
            if (key === "muted") return changeSwitch(v, c, key);
            target[key] = !target[key];
            changeControl(v, c, { notifications: target });
          }),
        ),
    );
  }
  return box;
}

function rootSettings(v, panel) {
  const rows = [];
  const body = { child(el) { rows.push(el); return this; } };
  const p = v.profile,
    s = v.schedule,
    i = v.inputs;
  const allowed = v.agentOptions?.find((a) => a.agent === v.agent)?.readOnly !== false;
  const nav = (key, value = "") => inset("edit-" + key, pages[key], value, () => page(v, key));
  const pin = permissionRows(v).find(([key]) => key === v.permission)?.[1];
  const switchRow = (id, label, key, invert) =>
    row(4)
      .px(10)
      .h(37)
      .flex_none()
      .child(icon("active", 14))
      .child(clip(label).font_semibold())
      .child(toggle(id, invert ? !s[key] : s[key], label, (c) => changeSwitch(v, c, key)));
  body
    .child(
      settingBox().child(
        row(7)
          .p(9)
          .child(face(v, 32))
          .child(
            field(i.name).flex_1().min_w(0).bg(theme().raised).border_0().px(4).font_semibold().text_size(15),
          )
          .child(
            button("share-bot", icon("sharing"), () => page(v, "sharing"))
              .tooltip("共有")
              .accessibility_label("共有"),
          ),
      ),
    )
    .child(group("Agent"))
    .child(
      settingBox()
        .child(nav("agent", setupLabel(v, "model")))
        .child(line())
        .child(nav("permission", !pin ? "要確認" : (v.permission === "standard" ? "デフォルト　" : "") + pin))
        .child(line())
        .child(nav("host", hostName(v.host)))
        .child(line())
        .child(switchRow("active", "アクティブ", "paused", true)),
    );
  for (const [key, name, options] of [
    ["codeWork","コード作業",[["workers","Worker に依頼"],["self","自分で作業"]]],
    ["questions","仕事と質問",[["needs-you","タスクに記録"],["chat","チャットで確認"]]],
  ]) {
    const choices = row(4).flex_wrap();
    for (const [id,label] of [[null,"既定"],...options]) {
      choices.child(button("choice-" + key + "-" + id, label, () => {v[key]=id;}, v[key] === id ? "selected" : "quiet"));
    }
    const def = (v.profile?.workDefaults || v.data.workDefaults)?.[key] || options[0][0];
    const blurb = options.find(([id])=>id===def)?.[1];
    body.child(group(name + "　既定は「" + blurb + "」")).child(settingBox().child(choices));
  }
  const project = settingBox()
    .p(10)
    .gap(6)
    .child(
      row()
        .child(icon("folder", 14))
        .child(clip("プロジェクト").font_semibold())
        .when(!!i.project.value(), (el) =>
          el.child(button("project-settings", "設定  ›", () => page(v, "project")).py(1)),
        ),
    );
  body.child(project.child(row().child(projectButton(v))));
  if (p.maintenance && allowed) {
    const entry = (key, tab, label) =>
      row(3)
        .h(37)
        .child(
          inset("edit-" + tab, pages[tab], label, () => page(v, tab), false)
            .flex_1()
            .min_w(0),
        )
        .child(toggle("enable-" + tab, s[key].on, pages[tab], (c) => changeSwitch(v, c, key)))
        .pr(6);
    body.child(group("スケジュール")).child(
      settingBox()
        .child(
          entry("lookAround", "look", scheduleNames.find(([id]) => id === s.lookAround.every)?.[1] || ""),
        )
        .child(line())
        .child(entry("tidyUp", "tidy", s.tidyUp.every === "week" ? "毎週" : "毎日")),
    );
  }
  const stale = (n) => (n === "never" ? "なし" : n + " 日");
  if (p.maintenance)
    body.child(
      settingBox()
        .gap(5)
        .p(10)
        .child(
          row(7)
            .child(icon("stale", 14))
            .child(div().flex_1().font_semibold().child("項目を停滞とみなすまでの期間")),
        )
        .child(
          row().child(
            button(
              "stale-choose",
              stale(s.itemsStale) + "  ⌄",
              () => {
                v.showStale = !v.showStale;
              },
              "selected",
            ),
          ),
        )
        .when(v.showStale, (el) =>
          el.child(
            row(1)
              .flex_wrap()
              .children(
                [3, 5, 7, 14, "never"].map((n) =>
                  button(
                    "stale-" + n,
                    stale(n),
                    (c) => {
                      s.itemsStale = n;
                      v.showStale = false;
                      changeControl(v, c, { itemsStale: n });
                    },
                    n === s.itemsStale ? "selected" : "quiet",
                  ),
                ),
              ),
          ),
        ),
    );
  body
    .child(group("ソウルとメモリー"))
    .child(
      settingBox()
        .child(nav("role"))
        .child(line())
        .child(
          nav(
            "memory",
            p.topicFiles
              ? p.topicFiles.filter((n) => n !== "archive.md").length + 1 + " ファイル"
              : "MEMORY.md",
          ),
        ),
    )
    .child(group("アクセス"))
    .child(
      settingBox()
        .child(inset("connectors", "コネクター（連携）", "", (c) => openConnectors(v, c, p.id)))
        .child(line())
        .child(nav("people"))
        .child(line())
        .child(nav("tools", p.toolState?.servers.length ? p.toolState.servers.length + " 件" : "なし"))
        .child(line())
        .child(nav("skills", p.skills.length ? p.skills.length + " 件" : "なし")),
    )
    .child(settingBox().child(nav("sharing")))
    .child(group("通知"))
    .child(notificationSettings(v, s))
    .child(settingBox().child(nav("more", i.folder.value())))
    .child(button("delete-options", "ボットを削除…", () => page(v, "remove"), "warn"));
  v.lastSetting = rows.length - 1;
  panel.children(rows);
}

function soulPage(v, panel) {
  const p = v.profile,
    state = v.inputs.role;
  const box = settingBox().p(10).gap(9);
  box
    .child(
      row(2)
        .child(clip("SOUL.md"))
        .child(small(state.value() === v.savedNotes.role ? "✓ 保存済み" : "未保存"))
        .children(
          ["閲覧", "編集"].map((x, n) =>
            button(
              "soul-" + n,
              x,
              () => {
                v.soulEdit = !!n;
              },
              v.soulEdit === !!n ? "selected" : "quiet",
            ),
          ),
        )
        .child(noteButton(v, "role")),
    )
    .child(line());
  if (v.soulEdit) box.child(field(state, 10));
  else box.child(state.value() ? div().child(state.value()) : small("人物像はまだありません。"));
  panel.child(box);
  const revisions = p.history.filter((h) => h.file === "SOUL.md");
  if (revisions.length) panel.child(group("変更履歴"));
  for (const h of revisions)
    panel.child(
      button("rev-" + h.id, clip(dateTime(h.created) + " を下書きに戻す"), (cx) =>
        v.request(cx, "history", { bot: p.id, id: h.id }, (r) => {
          if (v.profile === p) {
            state.set_value(r.body);
            v.soulEdit = true;
          }
        }),
      ),
    );
}

function schedulePage(v, panel, look) {
  const data = look ? v.schedule.lookAround : v.schedule.tidyUp;
  const name = pages[v.editorPage];
  const key = look ? "lookAround" : "tidyUp";
  panel
    .child(
      row()
        .flex_none()
        .child(clip(name).font_semibold())
        .child(toggle("enabled", data.on, name, (c) => changeSwitch(v, c, key))),
    )
    .child(
      small(
        look
          ? "実行先で、選択した間隔ごとに仕事の候補を探します。"
          : "新しいチャットがあるときにメモリーを整理します。",
      ),
    );
  if (data.on) {
    const choices = look
      ? scheduleNames
      : [
          ["night", "毎日"],
          ["week", "毎週"],
        ];
    panel.child(group(look ? "頻度" : "スケジュール")).child(
      inset(
        "frequency",
        choices.find(([id]) => id === data.every)?.[1] || data.every,
        "⌄",
        () => {
          v.showFrequency = !v.showFrequency;
        },
        false,
      ).bg(theme().raised),
    );
    if (v.showFrequency)
      for (const [id, label] of choices)
        panel.child(
          button(
            "schedule-" + id,
            label,
            (c) => {
              data.every = id;
              v.showFrequency = false;
              changeControl(v, c, { [key]: data });
            },
            data.every === id ? "selected" : "quiet",
          ),
        );
    if (look)
      panel
        .child(
          row()
            .child(clip("平日のみ"))
            .child(
              toggle("weekdays", data.weekdaysOnly, "平日のみ", (c) => {
                data.weekdaysOnly = !data.weekdaysOnly;
                changeControl(v, c, { [key]: data });
              }),
            ),
        )
        .child(form("確認する内容", v.inputs.lookFocus));
    else panel.child(form("実行先の時刻", v.inputs.tidyAt));
  }
  if (!look) {
    const report = v.profile.maintenance?.tidyUp;
    const at = report?.last?.at;
    panel.child(line()).child(group("前回の整理"));
    panel.child(small(report?.running ? "整理中…" : report?.error ? "整理できませんでした。" + report.error :
      at ? dateTime(at) + (report.last.undone ? "（元に戻しました）" : "") :
        "まだ実行されていません。新しいチャットがあるときに実行されます。"));
  }
  panel.child(line()).child(
    button(
      "run-now",
      look ? "今すぐ見回り" : "今すぐ整理",
      (cx) => {
        v.confirmAction(
          cx,
          look ? "bots.lookAround.lookNow" : "bots.tidyUp.now",
          { bot: v.profile.id },
          "保存済みの設定で " + name + " を実行しますか？",
        );
      },
      "raised",
    ),
  );
}

function settingsContent(v, body) {
  const p = v.profile;
  switch (v.editorPage) {
    case "rename":
      body.child(form("ボット名", v.inputs.name));
      break;
    case "agent":
      body.child(
        settingBox()
          .p(12)
          .gap(7)
          .child(title("Agent"))
          .child(
            small(
              "ボットのチャットと自動実行に適用します。ホームとグループでは次のメッセージから反映されます。",
            ),
          )
          .child(modelPicker(v, "model"))
          .when(!!(v.inputs.model.value() || v.effort), (el) =>
            el.child(
              button("reset-launch", "チャットのデフォルトを使用", (cx) => {
                v.inputs.model.set_value("");
                v.effort = "";
                v.serviceTier = null;
                changeLaunch(v, cx);
              }).py(1),
            ),
          )
          .child(small("同じ Agent の別チャットにも反映します。Worker の設定は維持されます。")),
      );
      break;
    case "permission":
      body.child(permissionOptions(v, true));
      if (v.permission !== "standard")
        body.child(
          button("reset-permission", "デフォルトに戻す", (c) => {
            v.permission = "standard";
            changeControl(v, c, { permission: v.permission });
          }),
        );
      body.child(
        small("新しい会話と既存のホーム、グループに適用します。見回りと自動整理は読み取り専用です。"),
      );
      break;
    case "host": {
      const info = v.agentOptions?.find((a) => a.agent === v.agent);
      body
        .child(
          settingBox()
            .p(11)
            .gap(7)
            .child(title(hostName(v.host)))
            .child(small("このボットの実行先"))
            .child(line())
            .child(small("Agent"))
            .child(div().child(info?.path || info?.command || v.agent))
            .child(line())
            .child(
              row()
                .child(clip("フォルダー"))
                .child(button("copy-home", "コピー", (cx) => cx.write_to_clipboard(p.home))),
            )
            .child(small(p.home)),
        )
        .child(small("コネクター、ツール、ファイルはこのコンピュータにあります。"));
      break;
    }
    case "repositories":
      repositories(v, body, page);
      break;
    case "task":
      taskForm(v, body);
      break;
    case "project":
      body.child(projectButton(v)).child(small(v.inputs.project.value()));
      if (v.inputs.project.value()) {
        body.child(button("manage-repositories", "リポジトリとフォルダー  ›", () => page(v, "repositories")));
        body.child(button("create-task", "＋ ワークツリーを作成する", () => page(v, "task")));
        delegate(v, body);
      }
      break;
    case "look":
    case "tidy":
      schedulePage(v, body, v.editorPage === "look");
      break;
    case "role":
      soulPage(v, body);
      break;
    case "memory":
      memoryEditor(v, body);
      break;
    case "people":
      body
        .child(small("GitHub から質問できる人は、リポジトリごとの接続設定で確認できます。"))
        .child(button("permissions-links", "コネクターを見る", (c) => openConnectors(v, c, p.id), "raised"));
      break;
    case "tools":
      toolSettings(v, body, p);
      body.child(
        settingBox()
          .p(10)
          .child(
            row()
              .child(clip("自分の MCP サーバー"))
              .child(
                toggle("host-mcp", v.hostMcp, "Bots 共通の MCP サーバー", () => {
                  v.hostMcp = !v.hostMcp;
                }),
              ),
          )
          .child(small("共通設定　" + (p.sharedNames?.join("、") || "なし"))),
      );
      break;
    case "skills":
      skillFields(v, body);
      break;
    case "sharing":
      shareFields(v, body);
      break;
    case "remove":
      body
        .child(title(p.name + " を削除"))
        .child(small("ボットと個人の会話を削除します。グループに投稿した発言は残ります。"))
        .child(
          button(
            "remove-records",
            "専用ホームを残す…",
            (cx) => v.removeRecords(cx, "bots.delete", { botId: p.id, deleteFolder: false }),
            "warn",
          ),
        )
        .child(
          button(
            "remove-bot",
            "専用ホームも退避する…",
            (cx) => v.removeRecords(cx, "bots.delete", { botId: p.id, deleteFolder: true }),
            "warn",
          ),
        );
      break;
    case "more":
      extra(v, body);
      break;
    default:
      rootSettings(v, body);
  }
}

export function editor(v, inline = false) {
  const t = theme();
  const isNew = v.mode === "new",
    browse = v.mode === "templates";
  const shell = col(0).flex_1().min_h(0);
  if (inline) shell.bg(t.chrome);
  else shell.items_center().justify_center().p(12).bg("#00000052");
  const box = col(0).w_full().h_full().bg(t.surface).overflow_hidden();
  if (!inline) {
    box
      .max_w(browse ? 954 : isNew ? 480 : 510)
      .max_h(
        Math.max(175, Math.min(v.height - 28, !isNew || v.editorPage || v.template || v.parts ? 820 : 452)),
      )
      .shadow_lg()
      .rounded(13)
      .border_1()
      .border_color(t.border);
  }
  if (browse) return shell.child(box.child(templateList(v)));
  if (isNew) createForm(v, box);
  else {
    const head = row(4)
      .flex_none()
      .px(7)
      .h(43)
      .child(
        button("back-page", "‹", () => closeEditor(v))
          .tooltip(v.editorPage ? "設定に戻る" : "戻る")
          .text_size(17),
      )
      .child(
        button("root-page", small(v.profile.name).truncate(), () => page(v))
          .max_w(110)
          .px(3),
      )
      .child(small("/"))
      .child(button("edit-root", "設定", () => page(v)).px(2));
    if (v.editorPage) head.child(small("/")).child(clip(pages[v.editorPage]).font_semibold());
    else head.child(fill());
    const dirty = signature(v) !== v.original;
    if (v.controlQueue.saving) head.child(small("保存中…"));
    else if (dirty)
      head.child(
        button("save", v.busy ? "保存中" : "保存", (cx) => v.commit(cx), "primary").tooltip(
          "変更を保存  " + editorShortcut().label + "+Enter",
        ),
      );
    const body = scroll("settings-" + v.editorPage)
      .gap(11)
      .p(12)
      .track_scroll(v.editorPage ? v.pageScroll : v.settingsScroll);
    settingsContent(v, body);
    box.child(head).child(line()).child(body);
  }
  return shell.child(box);
}

export function editorLayer(v, root) {
  if (v.popup) {
    const layer = editorPopup(v);
    if (layer) root.child(modal(v, layer, () => popup(v, "")));
  }
  return root;
}
