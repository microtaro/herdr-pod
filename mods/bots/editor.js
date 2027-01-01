import { lookChoices as scheduleNames, looked, lookSettings } from "./look-actions.js";
import { retryAgents } from "./host-creation.js";
import { endSchedule } from "./automation-editor.js";
import { sameEditor, spareName, openTemplates, backToTemplates, pictureKeys, canCreate, profileOrigin } from "./profile.js";
import { flushPicture, memberChange, queuePicture } from "./setting-changes.js";
import { loadSkills, leaveProject, projectGrants, repositories, taskForm } from "./projects.js";
import { memoryEditor } from "./editor-memory.js";
import { noteButton, saveSoul, leaveNotes, reloadNote } from "./note-tab.js";
import { useTheirSoul, refreshUpkeep, runUpkeep, tidyTimes, roleWordCount } from "./note-edits.js";
import { TextView } from "gpui-base";
import { workChoices, workRow } from "./work-intro.js";
import { changeControl, changeLaunch, changeSwitch } from "./setting-changes.js";
import { div, Background, PathBuilder } from "gpui-kit";
import { window as appWindow } from "herdr";
import { openConnectors } from "./connectors.js";
import { openGitHub } from "./github.js";
import { hostName } from "./host.js";
import { toolSettings, closeTool } from "./tools.js";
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
import { setupLabel, permissionRows, permissionDefault } from "./launch-options.js";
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
    if (!v.profile) return key === "agent" && !v.hostPick && !v.offerSetup && v.chooseDefault ? null : raw;
    if (key === "name" || pictureKeys.includes(key)) return raw === (v.profile[key] || "") ? null : raw;
    if (key === "memory" || key === "role") return raw === v.savedNotes[key] ? null : raw;
    if (key === "codeWork" || key === "questions") return raw === (v.profile[key] ?? null) ? null : raw;
    if (key === "hostMcp") return raw === !!v.profile.host_mcp ? null : raw;
    if (key === "delegate") return raw === !!v.profile.delegate ? null : raw;
    return ["agent", "model", "effort", "permission", "project"].includes(key) &&
      raw === (v.profile[key] || "")
      ? null
      : raw;
  };
  return JSON.stringify([
    textFields.map((key) => value(key, v.inputs[key].value())),
    flags.map((key) => value(key, v[key])),
    !v.profile && !!v.hostPick,
    editorChanges(v),
    v.keptSkills,
    v.profile && v.inputs.lookFocus.value().trim() === (v.initialSchedule.lookAround.focus || "") ? null : v.inputs.lookFocus.value(),
    v.profile && v.inputs.tidyAt.value() === v.initialSchedule.tidyUp.at ? null : v.inputs.tidyAt.value(),
    v.editLine && v.inputs.editMemory.value() !== v.editLine.text ? v.inputs.editMemory.value() : null,
    v.inputs.newFact.value(),
    v.inputs.oldReply.value(),
    ...["watches", "does", "reports"].map((k) => v.inputs[k].value()),
    v.inputs.source.value(),
    v.importPaths,
    v.serviceTier === (v.profile?.service_tier || null) ? null : v.serviceTier,
  ]);
}
export function startEditor(v, p) {
  closeTool(v);
  v.connectorTool=null;
  for (const item of v.skillScan?.rows?.values() || []) item.query?.release();
  v.skillScan = null;
  v.showHostServers = false;
  v.skillScan = null;
  v.showHostServers = false;
  v.projectChoice=null;
  v.projectAdmission=null;
  v.controlQueue = { saving: false, pending: {} };
  v.editorOrigin = { host: v.host.key, rpc: v.rpc, destination: JSON.stringify(profileOrigin(v)) };
  v.templateBack = v.pictureDelay = v.pictureLoading = v.undoPicture = null;
  v.renamingProfile = v.undoMembers = v.retryMembers = v.takenName = null;
  v.importRequest = v.importChoice = v.importFrom = null;
  v.importPaths = [];
  v.importSorting = null;
  v.typedImportName = false;
  v.inputs.oldReply.set_value("");
  v.loadingSources = v.importAgain = v.templateDetail = v.templateTyping = false;
  v.sourceName = v.sourceError = "";
  const data = p?.maintenance;
  const look = lookSettings(data?.look);
  if (!["claude", "codex"].includes(v.agent)) look.on=false;
  const tidy = data?.tidyUp?.setting || { on: !!p?.auto_tidy, every: "night", at: "03:00" };
  v.schedule = {
    paused: !!p?.paused,
    muted: !!p?.muted,
    notifications: notificationChoices(p),
    itemsStale: p?.stale_days ?? "never",
    lookAround: look,
    tidyUp: { on: tidy.on, every: tidy.every, at: tidy.at },
  };
  v.initialSchedule = JSON.parse(JSON.stringify(v.schedule));
  v.inputs.lookFocus.set_value(look.focus || "");
  v.inputs.tidyAt.set_value(tidy.at);
  v.inputs.newFact.set_value("");
  v.factRows = p?.facts || [];
  v.factBody = v.inputs.memory.value();
  v.savedNotes = { memory: v.factBody, role: v.inputs.role.value() };
  v.noteVersions = {};
  v.inputs.editMemory.set_value("");
  v.savingNote = v.soulConflict = v.maintenanceRequest = v.tidyReview = null;
  v.notesActive = v.runningUpkeep = v.showTidyTimes = false;
  v.noteErrors = { ...p?.noteErrors };
  v.readingNote = {};
  v.noteFocus = v.maintenanceError = v.noteMessage = v.upkeepMessage = "";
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
  if (v.mode === "auto" && v.automation)
    return endSchedule(v, (c) => next(c || cx));
  const editing =
    ["edit", "new", "templates"].includes(v.mode) ||
    (["connectors", "github"].includes(v.mode) && v.connectors?.from === "edit");
  if (editing && (v.busy || v.controlQueue?.saving || v.pictureDelay || v.pictureLoading)) {
    if (v.pictureDelay) flushPicture(v, cx);
    v.error = "保存の完了後にもう一度操作してください。";
    return;
  }
  if (editing && leaveProject(v,cx,(c)=>editorGuard(v,c,next))) return;
  if (editing && leaveNotes(v, cx, (c) => editorGuard(v, c, next))) return;
  if (editing && signature(v) !== v.original) {
    v.confirm = {
      message: "保存されていない変更を破棄しますか？",
      yes: "破棄",
      cancel: "キャンセル",
      save: next,
    };
  } else next(cx);
}

export function closeEditor(v, cx) {
  if (cx && leaveProject(v,cx,(c)=>closeEditor(v,c))) return;
  if (v.popup) {
    if (cx && v.popup === "looks") flushPicture(v, cx);
    popup(v, "");
    return;
  }
  if (v.busy || v.controlQueue?.saving || v.pictureLoading) return;
  if (v.pictureDelay && cx) return flushPicture(v, cx);
  if (v.mode === "new" && !v.editorPage && v.templateBack) return backToTemplates(v);
  if (v.mode === "templates" && v.creationEntry === "templates") return v.dismiss();
  if (v.mode === "new" && v.editorPage && v.editorPage === v.creationEntry) return v.dismiss();
  if (v.mode === "templates") {
    v.mode = "new";
    page(v);
    return;
  }
  if (v.tidyReview) { v.tidyReview = null; return; }
  if (cx && leaveNotes(v, cx, (c) => closeEditor(v, c))) return;
  if (cx && v.editorPage==="tools" && v.connectorTool?.profile===v.profile) {
    closeTool(v);
    return v.connectorTool.back(cx);
  }
  if (v.editorPage === "tools" && v.toolDraft) {
    closeTool(v);
    return;
  }
  if (v.editorPage === "skills" && v.skillScan?.picking) {
    v.skillScan.picking = false;
    v.inputs.projectSearch.set_value("");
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
  const name = i.name.value().trim();
  const taken = v.takenName && v.takenName === name;
  const invalid = v.submitted && (!name || name.length > 64 || taken);
  const purpose = i.role.value();
  const capped = !v.importFolder;
  const duplicate = taken && spareName(name, [{ name }, ...v.data.bots]);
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
    .child(button("dismiss", "×", (c) => closeEditor(v, c)).tooltip("閉じる"));
  const panel = scroll("creation-" + v.editorPage)
    .gap(12)
    .px(18)
    .py(9)
    .track_scroll(v.editorPage ? v.pageScroll : v.settingsScroll);
  box.child(head);
  if (extended) extra(v, panel);
  else {
    if (!v.editorPage && !v.fromOffer && !v.template && !v.importFolder && !v.nudgeDismissed &&
      v.fleet.panels.every((p) => p.ready && !p.data.bots.length)) {
      const source = v.sources?.find((s) => s.app === "OpenClaw") || v.sources?.find((s) => s.app === "Hermes");
      if (source) panel.child(row().flex_none().child(button("import-hint", source.app + " から取り込む…",
        (cx) => editorGuard(v, cx, (c) => v.createFrom("import", c)), "raised"))
        .child(fill()).child(button("dismiss-import", "×", () => {
          v.nudgeDismissed = true;
          try { localStorage.setItem("bots.importHintDismissed", "1"); } catch {}
        }).tooltip("今後は表示しない")));
    }
    if (v.importAgain && v.importChoice) {
      const earlier = v.importChoice.imported[0];
      const bot = v.data.bots.find((b) => b.id === earlier.bot);
      const identity = row().flex_none();
      if (bot) identity.child(avatar(bot, 38));
      panel.child(identity.child(clip(earlier.name + " に取り込み済み")));
    }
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
              .when(invalid, (el) => el.child(small(taken ? "この名前は使用中です" :
                name ? "名前は64文字以内です" : "名前を入力", t.blocked)))
              .when(!!duplicate, (el) => el.child(button("spare-name", duplicate + " を使う", () => {
                i.name.set_value(duplicate);
                i.name.focus();
              }))),
          ),
      );
    if (!importing) {
      panel.child(field(i.role, v.template ? 6 : 5).flex_none());
      if (capped && purpose.length >= 800)
        panel.child(small(purpose.length + " / 1000", v.submitted && purpose.length > 1000 ? t.blocked : t.muted));
      if (v.fromOffer) {
        for (const [k, title] of [["watches","監視対象"],["does","担当すること"],["reports","報告先"]])
          panel.child(small(title)).child(field(i[k]));
        for (const place of v.offeredWorktrees || [])
          panel.child(small("作成後に引き継ぎを相談　" + place.name));
      }
      if (v.importFrom) panel.child(small("取り込み元　" + v.importFrom.path));
    }
    if (v.editorPage !== "package" && !v.importAgain) panel.child(runsOn(v));
    else panel.child(small("実行先　" + hostName(v.host)));
    const reason = canCreate(v);
    if (reason && !v.importAgain && v.editorPage !== "package") panel.child(small(reason, t.blocked));
    if (!v.importAgain && sameEditor(v) && (!Array.isArray(v.agentOptions) || !v.agentOptions.some(a=>a.installed))) {
      if (Array.isArray(v.agentOptions) && (v.host.wsl || v.data.wslHost)) {
        const command = "curl -fsSL https://claude.ai/install.sh | bash";
        const copied = v.copiedClaude === v.editorOrigin;
        panel.child(small(hostName(v.host) + " の Linux 端末で実行してから、もう一度確認してください。"))
          .child(small(command))
          .child(button("copy-claude", copied ? "コピーしました" : "Claude の導入コマンドをコピー", c => {
            c.write_to_clipboard(command);
            v.copiedClaude = v.editorOrigin;
          }));
      }
      panel.child(button("retry-agents",v.hostChange ? "Agent を検索中…" : "もう一度確認",c => retryAgents(v,c)));
    }
    if (importing) {
      panel.child(line());
      importFields(v, panel);
    } else {
      if (sameEditor(v) && Array.isArray(v.data.projects)) panel.child(row().flex_none().child(projectButton(v,editorGuard)));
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
    if (v.templateBack || (!v.fromOffer && !v.importFolder && !v.importFrom && !i.name.value() && !i.role.value())) {
      foot.child(
        button("templates", v.templateBack ? "‹ テンプレート" : "▦  テンプレート", (cx) => {
          if (v.busy) return;
          if (v.templateBack) return backToTemplates(v);
          const open = (c) => openTemplates(v, c);
          if (v.original !== signature(v) && !v.template)
            v.confirm = {
              message: "新規ボットの入力を破棄してテンプレートを開きますか？",
              yes: "破棄",
              cancel: "キャンセル",
              save: (c) => {
                v.edit(null);
                open(c);
              },
            };
          else open(cx);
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
  const nav = (key, value = "") => inset("edit-" + key, pages[key], value, (cx) => {
    page(v, key);
    if (key === "skills") loadSkills(v, cx);
  })
    .when(v.profileRows.has(key), (el) => el.track_focus(v.profileRows.get(key)));
  const selected = v.permission === "standard" ? permissionDefault(v) : v.permission;
  const pin = permissionRows(v).find(([key]) => key === selected)?.[1];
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
  const defaults = v.profile?.workDefaults || v.data.workDefaults;
  if (defaults) {
    const rows = settingBox();
    for (const [key] of workChoices) {
      const { label, own, checked, next } = workRow(key, v, defaults);
      const set = (c, value) => {
        if (v.controlQueue.saving || !sameEditor(v)) return;
        if (v.profile) changeControl(v, c, { [key]: value });
        else v[key] = value;
      };
      const details = col(2).flex_1().child(clip(label).font_semibold());
      if (own) details.child(row(4).flex_wrap()
        .child(small("この Bot のみ"))
        .child(button("reset-" + key, "既定に戻す", c => set(c, null)).px(3).py(2).text_size(12)
          .accessibility_label(label + "を既定に戻す")));
      if (key === "questions") rows.child(line());
      rows.child(row(5).flex_none().px(10).py(5)
        .when(v.workTopic === key, el => el.bg(theme().selected))
        .child(details)
        .when(!own, el => el.child(small("既定")))
        .child(toggle("choice-" + key, checked, label, c => set(c, next))));
    }
    body.child(rows);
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
  projectGrants(v,project);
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
    const options = settingBox();
    if (["claude","codex"].includes(v.agent))
      options.child(entry("lookAround", "look", scheduleNames.find(([id]) => id === s.lookAround.every)?.[1] || "")).child(line());
    body.child(group("スケジュール")).child(
      options.child(entry("tidyUp", "tidy", s.tidyUp.every === "week" ? "7日ごと" : "毎日")),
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
              : "",
          ),
        ),
    )
    .child(group("アクセス"))
    .child(
      settingBox()
        .child(inset("connectors", "コネクター（連携）", "", (c) => editorGuard(v, c, (next) => openConnectors(v, next, p.id))))
        .child(line())
        .child(nav("people", p.requesterRoutes?.length ? "GitHub など" : p.members?.length ? p.members.length + " 人" : "登録なし"))
        .child(line())
        .child(nav("tools", p.toolState?.servers.length ? p.toolState.servers.length + " 件" : "なし"))
        .child(line())
        .child(nav("skills", p.skills.length ? p.skills.length + " 件" : "なし")),
    )
    .child(settingBox().child(nav("sharing")))
    .child(group("通知"))
    .child(notificationSettings(v, s))
    .child(settingBox().child(nav("more", i.folder.value())))
    .child(button("delete-options", "ボットを削除…", (c) => deleteProfile(v, c), "warn"));
  v.lastSetting = rows.length - 1;
  panel.children(rows);
}

function soulPage(v, panel) {
  const p = v.profile,
    state = v.inputs.role;
  const box = settingBox().p(10).gap(9);
  if (v.soulConflict) {
    panel.child(small("SOUL.md がほかで変更されました。", theme().blocked))
      .child(row().child(button("their-soul", "ファイルの内容を使う", () => useTheirSoul(v)))
        .child(button("my-soul", "自分の編集を保存", (c) => {
          if (!v.savingNote) saveSoul(v, c, true);
        }, "primary")));
  }
  box
    .child(
      row(2)
        .child(clip("SOUL.md"))
        .child(small(v.savingNote ? "保存中…" : state.value() === v.savedNotes.role ? "✓ 保存済み" : "未保存"))
        .children(
          ["閲覧", "編集"].map((x, n) =>
            !n && v.soulConflict ? small(x).px(8) : button(
              "soul-" + n,
              x,
              (c) => {
                if (!n && v.soulConflict) return;
                v.soulEdit = !!n;
                if (n) reloadNote(v, c, "role", true);
                else saveSoul(v, c);
              },
              v.soulEdit === !!n ? "selected" : "quiet",
            ),
          ),
        )
        .child(noteButton(v, "role")),
    )
    .child(line());
  const text = state.value();
  if (v.soulEdit) box.child(field(state, 10));
  else box.child(div().id("soul-preview").on_click((e, c) => {
    if (e.click_count === 2) { v.soulEdit = true; reloadNote(v, c, "role", true); c.notify(); }
  }).child(text ? TextView.markdown("soul-" + p.id + "-" + p.roleHash, text).raw_html(false).selectable(true)
    : small("人物像はまだありません。")));
  box.child(small((text ? text.split("\n").length : 0) + " 行　" +
    roleWordCount(text) + " 語"));
  panel.child(box);
  const revisions = p.history.filter((h) => h.file === "SOUL.md");
  if (revisions.length) panel.child(group("変更履歴"));
  for (const h of revisions)
    panel.child(
      button("rev-" + h.id, clip(dateTime(h.created) + " を下書きに戻す"), (cx) =>
        v.request(cx, "history", { ...profileOrigin(v), bot: p.id, id: h.id }, (r) => {
          if (v.profile === p) {
            state.set_value(r.body);
            v.soulEdit = true;
          }
        }),
      ),
    );
}

function schedulePage(v, panel, look) {
  if (look && !["claude","codex"].includes(v.agent)) {
    panel.child(small("この Agent では見回りを利用できません。"));
    return;
  }
  const data = look ? v.schedule.lookAround : v.schedule.tidyUp;
  const name = pages[v.editorPage];
  const key = look ? "lookAround" : "tidyUp";
  const report = v.profile.maintenance?.tidyUp;
  if (!look && v.tidyReview) return tidyReview(v, panel, report?.last);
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
  if (v.maintenanceError) panel.child(small(v.maintenanceError, theme().blocked))
    .child(button("retry-upkeep", "再試行", (cx) => refreshUpkeep(v, cx)));
  if (v.upkeepMessage) panel.child(small(v.upkeepMessage));
  if (!look && report?.turnedOff) panel.child(small("整理が10回連続で失敗したためオフになりました。" + report.turnedOff));
  if (!data.on) return;
  {
    const choices = look
      ? scheduleNames
      : [
          ["night", "毎日"],
          ["week", "7日ごと"],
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
              changeControl(v, c, { [key]: { every: id } });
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
                changeControl(v, c, { [key]: { weekdaysOnly: data.weekdaysOnly } });
              }),
            ),
        )
        .child(form("確認する内容", v.inputs.lookFocus));
    else {
      const supported = report?.supportsTime === true;
      panel.child(small("実行先の時計で次の時刻以降に整理します。"));
      if (!supported) panel.child(small(data.at + "　この実行先では時刻を変更できません。"));
      else {
        panel.child(inset("tidy-time", data.at, "⌄", () => { v.showTidyTimes = !v.showTidyTimes; }, false));
        if (v.showTidyTimes) {
          const times = row(4).flex_wrap();
          for (const at of tidyTimes(data.at)) times.child(button("tidy-at-" + at, at, (c) => {
            v.showTidyTimes = false;
            if (at === data.at) return;
            data.at = at;
            v.inputs.tidyAt.set_value(at);
            changeControl(v, c, { tidyUp: { at } });
          }, at === data.at ? "selected" : "quiet"));
          panel.child(times);
        }
      }
    }
  }
  if (!look) {
    const at = report?.last?.at;
    panel.child(line()).child(group("前回の整理"));
    panel.child(small(report?.running ? "整理中…" : report?.error ? "整理できませんでした。" + report.error :
      at ? dateTime(at) + (report.last.undone ? "（元に戻しました）" : "") :
        "まだ実行されていません。新しいチャットがあるときに実行されます。"));
    if (at) panel.child(button("review-tidy", "内容を確認", (c) => openTidyReview(v, c)));
  }
  const state = v.data.lookPolicies?.find(r=>r.bot === v.profile.id)?.state || v.profile.maintenance?.look?.state;
  if (look) panel.child(line()).child(group("前回の見回り")).child(small(looked(state)));
  const running = look ? state?.running || v.profile.maintenance?.running?.some((r) => r.purpose === "look") : report?.running;
  const label = look ? "今すぐ見回り" : "今すぐ整理";
  const disabled = v.offline || v.schedule.paused || v.runningUpkeep || running || v.controlQueue.saving;
  panel.child(line()).child(disabled ? small(label + (v.schedule.paused ? "　停止中" : "　処理中…"))
    : button("run-now", label, (cx) => runUpkeep(v, cx, look), "raised"));
}

export function openTidyReview(v, cx) {
  const review = v.tidyReview = { learned: true, details: true };
  v.pageScroll.scroll_to_item(0);
  cx.spawn(async (c) => {
    await c.sleep(0);
    if (!v.closed && v.tidyReview === review && v.editorPage === "tidy") v.tidyDone.focus();
  });
}

function tidyReview(v, panel, last) {
  const state = v.tidyReview;
  panel.child(row().child(clip("前回の整理").font_semibold())
    .child(button("tidy-done", "完了", () => { v.tidyReview = null; }, "primary").track_focus(v.tidyDone)
      .on_key_down((e,c) => {
        if (["enter","space"].includes(e.keystroke)) { v.tidyReview = null; c.stop_propagation(); c.notify(); }
      })));
  if (v.upkeepMessage || v.maintenanceError) panel.child(small(v.upkeepMessage || v.maintenanceError));
  if (!last) return panel.child(small("整理の結果はありません。"));
  panel.child(small(dateTime(last.at) + "　チャット " + last.chats + " 件"));
  const details = [
    ...(last.replaced || []).map((s) => "置き換え　" + s),
    ...(last.filed || []).map((r) => "memory/" + r.topic + ".md　" + r.count + " 件"),
    ...(last.moved ? ["退避　" + last.moved + " 件"] : []),
    ...(last.merged ? ["統合　" + last.merged + " 件"] : []),
  ];
  for (const [id, title, list] of [["learned","新しく覚えたこと",last.learned || []], ["details","整理の内訳",details]]) {
    panel.child(button("summary-" + id, (state[id] ? "⌄ " : "› ") + title + "　" + list.length,
      () => { state[id] = !state[id]; }));
    if (!state[id]) continue;
    const all = state[id + "All"];
    for (const text of list.slice(0, all ? list.length : 5)) panel.child(div().child("・" + text));
    if (list.length > 5) panel.child(button("show-all-" + id, all ? "折りたたむ" : "すべて表示",
      () => { state[id + "All"] = !all; }));
  }
  if (last.undone) panel.child(small("元に戻しました。"));
  else if (last.rowId && !v.runningUpkeep) panel.child(button("undo-tidy", "元に戻す", () => {
    v.confirm = { message: "MEMORY.md の変更を元に戻しますか？ トピックとアーカイブは残ります。",
      yes: "元に戻す", cancel: "キャンセル", save: (c) => runUpkeep(v, c, false, last.rowId) };
  }, "raised"));
}

function deleteProfile(v, cx) {
  if (signature(v) !== v.original || v.controlQueue.saving || v.pictureDelay) {
    v.error = "未保存の設定があります。保存するか、変更を取り消してください。";
    return;
  }
  v.removeRecords(cx, "bots.delete", { botId: v.profile.id, ...profileOrigin(v) });
}

function peoplePage(v, body, p) {
  const members = p.members || [];
  body.child(small("ボットの登録を解除しても、GitHub などの接続先で許可した人は引き続き質問できます。"));
  if (members.length) {
    body.child(small("質問できる人　" + members.length + " / 200"));
    for (const [index, m] of members.entries()) {
      body.child(row().flex_none().child(clip([m.source, m.workspaceId, m.name || m.id].filter(Boolean).join(" · ")))
        .child(button("remove-member-" + index, "×", (cx) => {
          const save = (c) => memberChange(v, c, { removeMember: m });
          if (v.skipAccessConfirm()) save(cx);
          else v.confirm = { message: (m.name || m.id) + " のアクセスを削除しますか？", yes: "削除", save };
        }).tooltip("アクセスを削除")));
    }
    body.child(button("only-me", "この一覧の登録をすべて解除", (cx) => {
      const save = (c) => memberChange(v, c, { removeMembers: members });
      if (members.length === 1) save(cx);
      else v.confirm = { message: members.length + " 人の登録を解除しますか？ GitHub などの接続先の許可は残ります。",
        yes: "全員削除", cancel: "キャンセル", save };
    }, "raised"));
  } else body.child(small("この一覧に登録された人はいません。"));
  if (v.undoMembers?.length) body.child(button("undo-members", "アクセスの削除を元に戻す", () => {
    const restore = v.undoMembers;
    v.confirm = { message: restore.length + " 人に再びアクセスを許可しますか？", yes: "許可",
      save: (c) => memberChange(v, c, { addMembers: restore }) };
  }));
  if (v.retryMembers) body.child(button("retry-members", "保存を再試行",
    (c) => memberChange(v, c, v.retryMembers)));
  if (v.data.features?.github !== false) for (const route of p.requesterRoutes || []) {
    const current = () => sameEditor(v) && v.profile === p && v.editorPage === "people";
    const users = ["@" + route.login + "（接続者）", ...route.members.map(m => "@" + m.login)];
    body.child(line()).child(row().child(clip("GitHub　" + route.repo).flex_1())
      .child(button("people-add-" + route.id, "＋ 追加", (cx) => {
        if (!current() || v.busy || v.controlQueue.saving || v.pictureDelay) return;
        openGitHub(v, cx, "connect", p.id, {
          route: route.id, requesterOnly: true, repoId: route.repoId, owner: route.owner,
          back(c, result) {
            if (v.closed || v.profile !== p || v.editorPage !== "people") return;
            if (current() && result?.route === route.id && Array.isArray(result.members)) route.members = result.members;
            v.mode = "edit";
            v.editorFocus.focus();
            c.notify();
          },
        });
      },"raised"))).child(small(users.join("、")));
  }
  body.child(small("GitHub からの依頼を許可した人はリポジトリごとの接続設定で変更できます。"))
    .child(button("permissions-links", "コネクターを見る", (c) => editorGuard(v, c, (next) => openConnectors(v, next, p.id)), "raised"));
}

function settingsContent(v, body) {
  const p = v.profile;
  if (["role","memory"].includes(v.editorPage)) {
    if (!p.home) return body.child(small("ボットのホームフォルダーを確認してください。"));
    const key = v.editorPage;
    if (v.noteErrors[key]) body.child(small(v.noteErrors[key], theme().blocked))
      .child(button("retry-reading", "再試行", (c) => reloadNote(v, c, key)));
    if (!p[key + "Hash"]) return body.child(small(v.readingNote[key] ? "読み込み中…" : "文書を取得できません。"));
  }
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
          .when(!!(v.inputs.model.value() || v.effort || v.serviceTier), (el) =>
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
            changeControl(v, c, { permission: null });
          }),
        );
      body.child(
        small("ホームとグループの次の入力から反映します。見回りと自動整理は読み取り専用です。"),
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
      projectGrants(v,body);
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
      peoplePage(v, body, p);
      break;
    case "tools":
      toolSettings(v, body, p, toggle);
      break;
    case "skills":
      skillFields(v, body);
      break;
    case "sharing":
      shareFields(v, body);
      break;
    case "remove":
      body.child(title(p.name + " を削除"))
        .child(small("SOUL.md と MEMORY.md は専用ホームに残ります。"))
        .child(small(p.home))
        .child(button("remove-records", "ボットを削除…", (c) => deleteProfile(v, c), "warn"));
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
        button("back-page", "‹", (c) => closeEditor(v, c))
          .tooltip(v.editorPage ? "設定に戻る" : "戻る")
          .text_size(17),
      )
      .child(
        button("root-page", small(v.profile.name).truncate(), (c) => { if (v.editorPage) closeEditor(v, c); })
          .max_w(110)
          .px(3),
      )
      .child(small("/"))
      .child(button("edit-root", "設定", (c) => { if (v.editorPage) closeEditor(v, c); }).px(2));
    if (v.editorPage) head.child(small("/")).child(clip(pages[v.editorPage]).font_semibold());
    else head.child(fill());
    const dirty = signature(v) !== v.original;
    if (v.controlQueue.saving || v.savingNote) head.child(small("保存中…"));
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
    if (!sameEditor(v)) {
      body.child(small(hostName(v.host) + " に接続できません。再接続してから設定を開き直してください。", t.blocked))
        .child(small(v.profile.name + "　" + v.profile.agent)).child(small(v.profile.home));
      for (const key of ["agent","permission","host","role","memory","skills","people"]) {
        body.child(button("offline-" + key, pages[key], () => page(v, key)));
        if (key === v.editorPage) {
          const saved = key === "people" ? (v.profile.members || []).map((m) => m.name || m.id).join("、")
            : key === "host" ? v.profile.home : v.profile[key];
          body.child(small(Array.isArray(saved) ? saved.join("、") : saved || "変更できません"));
        }
      }
    } else {
      if (v.undoPicture) body.child(button("undo-picture", "画像を元に戻す", (c) => {
        Object.assign(v, v.undoPicture);
        queuePicture(v, c);
      }));
      settingsContent(v, body);
    }
    box.child(head).child(line()).child(body);
  }
  return shell.child(box);
}

export function editorLayer(v, root) {
  if (v.popup) {
    const layer = editorPopup(v);
    if (layer) root.child(modal(v, layer, (c) => closeEditor(v, c)));
  }
  return root;
}
