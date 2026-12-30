import { withReply, audienceForDraft } from "./reply.js";
import { ChatDrafts, draftKey } from "./chat-draft.js";
import { openComment, submitComment } from "./item-comment.js";
import { appearanceStep, chatActions, chatShortcuts } from "./chat-appearance.js";
import { resizeChat } from "./appearance-menu.js";
import { folderDialog, submitFolder, initFolderStyle, stylePicker } from "./folders.js";
import {
  activeMention,
  selectMention,
  rememberMention,
  mentionChanged,
  mentionKeyUp,
} from "./group-mentions.js";
import { notifications, lanNotice, lanContact } from "./notifications.js";
import { openLan } from "./lan.js";
import { renameFolderPin, pinState } from "./pins.js";
import { automations } from "./automations.js";
import { endSchedule, commitSchedule } from "./automation-editor.js";
import { rightFrame } from "./panel-tabs.js";
import { configuredHosts } from "./fleet.js";
import { refreshMachines } from "./servers.js";
import { remoteKey } from "./remote-members.js";
import { groupDialog, groupKey, groupMembers } from "./groups.js";
import { View } from "gpui-kit";
import { h_flex, InputState, TextareaState, ScrollHandle } from "gpui-base";
import {
  appHome,
  closeOverlay,
  openOverlay,
  checking,
  hc,
  terminals,
  machines,
  notify,
  nextCommand,
  window,
  focused,
  shared,
  setShared,
  run,
  panes,
  spaces,
  props,
} from "herdr";
import { kept, remember } from "./fleet.js";
import { executionHosts, openRuntime } from "./host.js";
import { WorkerSubscriptions } from "./rpc.js";
import { colors, faces, nonce, groupMessageId, GroupTranscripts } from "./model.js";
import { col, row, fill, small, button, theme } from "./ui.js";
import { editor, editorLayer, editorChanges, editorGuard, editorShortcut, startEditor, closeEditor } from "./editor.js";
import { page, popup, modal } from "./editor-parts.js";
import { closeModels, modelPopup, discover } from "./model-picker.js";
import { permissionRows } from "./launch-options.js";
import { menu, windowBar } from "./selection.js";
import { sidebar, embedded } from "./sidebar.js";
import { receiveNew, newMenu } from "./sidebar-menu.js";
import { hiddenHosts, initOptions, windowChats } from "./sidebar-options.js";
import { inbox, conversation, newChat, lastIndex, revealPost } from "./conversation.js";
import { answerRevision } from "./room-timeline.js";
import { work } from "./work.js";
import { github, openGitHub, refreshInbox } from "./github.js";
import { connectors, openConnectors } from "./connectors.js";
import { modSettings, loadSettings } from "./bot-settings.js";
import { migrateDisplay } from "./display.js";
import { records } from "./records.js";
import { loadDocument, renderDocument, watchNotes } from "./note-tab.js";
import { submitFact } from "./editor-memory.js";

export default class Bots extends View {
  init(_, cx) {
    migrateDisplay(cx);
    const all = executionHosts();
    const fixed = props()?.host;
    this.fixed = fixed;
    this.defaults = all.slice();
    if (fixed && props()?.binding?.key === fixed && !all.some(h => h.key === fixed)) all.push(props().binding);
    this.overlayId = props()?.overlay;
    this.settings = !!this.overlayId && !props()?.nav && !props()?.tabs;
    // The platform normally uses Tab to leave an input. Override it only
    // inside a group name with a visible suggestion, in either kind of view.
    if (!checking() && !props()?.rail && !props()?.nav && (!this.settings || props()?.shortcut === "room"))
      cx.bind_keys([{ keystroke: "tab", action: "pod_accept_group_name", context: "PodGroupName" }]);
    if (!props()?.rail && !props()?.nav && !this.settings && !props()?.document) {
      cx.bind_keys(chatShortcuts.map(([keystroke, action]) => ({ keystroke, action, context: "PodChat" })));
    }
    if (this.settings) {
      this.folded = new Set();
      this.serverMenu = !!props()?.addServer;
      this.shortcut = props()?.shortcut;
      this.shortcutId = props()?.botId;
      this.lanContact = props()?.lanContact;
      this.section =
        props()?.section ||
        { github: "github", auto: "automations", new: "bots" }[this.shortcut] ||
        "appearance";
    }
    this.panels = all.filter((h) => !fixed || h.key === fixed).map((h) => new Panel(this, h));
    const last = props()?.initialHost || localStorage.getItem("activeHost");
    this.active = this.panels.find((p) => p.host.key === last) || this.panels[0];
    this.waitingHost = last && this.active?.host.key !== last ? last : null;
    for (const p of this.panels) p.init(cx);
    const local = this.panels.find((p) => p.host.primary);
    if (local && !checking() && !props()?.nav && !props()?.document && !this.settings) {
      cx.spawn(async () => {
        while (!local.closed) {
          const peer = lanContact(await nextCommand());
          if (peer && !local.closed) {
            // If both a tab and the sidebar receive the command, open one dialog.
            const key = local.key("lanOpen");
            const previous = shared(key);
            if (previous?.peer === peer && Date.now() - previous.time < 400) continue;
            setShared(key, { peer, time: Date.now() });
            openLan(local, undefined, peer);
          }
        }
      });
    }
  }
  syncServers(rows, cx) {
    if (this.fixed || !Array.isArray(rows)) return;
    const previous = this.panels;
    const added = [];
    this.panels = configuredHosts(this.defaults, rows).map((host) => {
      const found = previous.find((p) => p.host.key === host.key);
      if (found) {
        // A renamed hc machine keeps its transport, conversation, and draft.
        Object.assign(found.host, host);
        return found;
      }
      const panel = new Panel(this, host);
      added.push(panel);
      return panel;
    });
    for (const old of previous) if (!this.panels.includes(old)) old.close();
    const requested = this.panels.find((p) => p.host.key === this.waitingHost);
    this.waitingHost = null;
    if (requested || !this.panels.includes(this.active)) this.active = requested || this.panels[0];
    for (const p of added) p.init(cx);
  }
  switchHost(panel, cx) {
    this.waitingHost = null;
    const prev = this.active;
    if (prev !== panel) {
      prev.workerUpdates?.close();
      prev.workerUpdates = null;
      panel.width = prev.width;
      panel.height = prev.height;
      panel.inputs.find.set_value(prev.inputs.find.value());
      this.active = panel;
      localStorage.setItem("activeHost", panel.host.key);
      if (panel.dock) panel.watchWorkers(cx);
    }
  }
  activate(panel, cx, id = null) {
    if (!panel || panel.offline || !panel.ready) return;
    this.switchHost(panel, cx);
    if (!this.fixed && !this.settings && !panel.rail && !panel.tabs && embedded()) {
      setShared("bots.railHost", { key: panel.host.key, change: nonce() });
    }
    if (id) panel.select(cx, id);
    else {
      panel.restoreItem();
      panel.reload(cx);
    }
    cx.notify();
  }
  async close() {
    const draft = this.panels.some((p) => p.drafts?.key || p.comments?.key);
    for (const p of this.panels) p.close();
    if (draft) await localStorage.flush();
  }
  render(cx) {
    if (!checking() && !this.fixed && this.panels[0]?.ready) {
      const key = JSON.stringify(machines().map((m) => m.name).filter(Boolean).sort());
      if (this.machineNames !== key && !this.refreshing && !this.savingServer) {
        this.machineNames = key;
        if (this.machines || this.panels[0].data.servers?.length) refreshMachines(this, cx);
      }
    }
    if (!this.active) return small("このウィンドウのホストは設定から外れました。");
    // The sidebar has its own view. Follow an explicit choice once, without
    // opening a tab or replacing a deliberately hidden host on the next repaint.
    if (this.active.rail && !this.fixed) {
      const request = shared("bots.railHost");
      if (request?.change && request.change !== this.railChange) {
        const panel = this.panels.find((p) => p.host.key === request.key);
        if (panel?.ready || !panel || panel.offline) {
          this.railChange = request.change;
          if (panel?.ready && panel !== this.active && !panel.offline && !hiddenHosts(this.active).has(request.key)) {
            this.active = panel;
          }
        }
      }
    }
    if (this.settings) return this.active.mode === "settings" ? modSettings(this) : this.active.render(cx);
    return this.active.render(cx);
  }
}

// A separate controller keeps form inputs, window actions and pending responses
// attached to the host that issued them, even across asynchronous switches.
class Panel {
  constructor(fleet, host) {
    this.fleet = fleet;
    this.host = host;
    this.cacheKey = "roster:" + host.key;
    this.savedRows = kept(localStorage.getItem(this.cacheKey));
  }
  get active() {
    return this.fleet.active === this;
  }
  key(name) {
    return "bots." + name + ":" + this.host.key;
  }
  init(cx) {
    this.nav = props()?.nav;
    if (this.nav) {
      if (this.nav.folderStyle) initFolderStyle(this, cx);
      if (!checking() && !this.nav.add) this.connect(cx);
      return;
    }
    this.tabs = props()?.tabs;
    if (this.tabs && !checking()) {
      this.windowKey = nonce();
      windowChats(this, true);
    }
    this.rail = !!props()?.rail;
    this.editorFocus = cx.focus_handle();
    this.postFocus = new Map();
    this.snoozeFocus = cx.focus_handle();
    this.healthFocus = cx.focus_handle();
    this.width = 1100;
    this.height = 720;
    this.panel = 1;
    this.mode = "home";
    this.error = "";
    this.autoPage = "list";
    this.replyMode = "";
    this.projectsFirst = localStorage.getItem("projectsFirst") === "yes";
    this.projectSize = Number(localStorage.getItem("projectSize")) || 0.29;
    this.deps = [];
    this.fold = Object.create(null);
    this.foldBots = Object.create(null);
    initOptions(this);
    this.foldItems = Object.create(null);
    this.openedItemGroups = new Set();
    this.members = [];
    this.answers = {};
    this.prompts = {};
    this.alternatives = new Map();
    const warnDraft = (message) => { this.error = message; };
    this.drafts = new ChatDrafts(localStorage, warnDraft);
    this.comments = new ChatDrafts(localStorage, warnDraft);
    this.transcripts = new GroupTranscripts();
    /** @type {Record<string, import("gpui-base").InputState | import("gpui-base").TextareaState>} */
    this.inputs = {};
    this.archive = null;
    this.seq = 0;
    this.scroll = ScrollHandle.new();
    this.mentionScroll = ScrollHandle.new();
    this.modelScroll = ScrollHandle.new();
    this.tabSearchScroll = ScrollHandle.new();
    this.navScroll = ScrollHandle.new();
    this.settingsScroll = ScrollHandle.new();
    this.pageScroll = ScrollHandle.new();
    this.data = { bots: [], chats: [], items: [], questions: [], jobs: [], rooms: [] };
    const labels = {
      name: "名前",
      role: "このボットの役割と実行内容",
      memory: "共有する長期記憶",
      model: "モデル ID を手入力",
      composerModel: "モデル ID",
      modelSearch: "すべてのモデルと Agent を検索…",
      roomModelSearch: "モデルを検索…",
      customId: "モデル ID を入力",
      projectSearch: "プロジェクトを検索…",
      activitySearch: "このページのアクティビティを検索…",
      customPath: "絶対パス",
      hex: "#b3dbf4",
      newFact: "＋ 新しく覚えておくこと…",
      lookFocus: "確認したいこと（任意）",
      tidyAt: "03:00",
      chatSearch: "チャットとワーカーを検索",
      fileSearch: "ファイルを検索",
      chatAgentSearch: "開いているチャット、履歴、Agent を検索…",
      groupSearch: "ボットを検索…",
      folder: "一覧のフォルダー名",
      project: "プロジェクトの絶対パス（任意）",
      template: "テンプレートを検索",
      message: "何でも聞いてください",
      groupMessage: "グループに送信、@ でメンション",
      peerAnswer: "Worker への回答",
      title: "名前",
      groupName: "グループに名前を付ける",
      serverName: "表示名（任意）",
      machineAlias: "hc の登録名",
      serverTarget: "user@host または SSH の別名",
      serverDistro: "Ubuntu",
      serverSession: "既定のセッション",
      serverCli: "接続先での herdr-bots のパス",
      task: "仕事の名前",
      goal: "完了の条件",
      filter: "仕事を検索",
      folderName: "フォルダー名",
      folderMarker: "1〜3 文字",
      folderSearch: "ボットとグループチャットを検索",
      source: "取り込み元の絶対パス",
      sharePurpose: "このボットの用途（200文字まで）",
      shareNote: "受け取る人への使い方（任意）",
      find: "検索",
      note: "コメントを追加",
      reason: "理由（待機中は必須）",
      worker: "Worker の名前",
      spec: "作業内容",
      jobSearch: "オートメーションを検索",
      jobTarget: "ボットとプロジェクトを検索…",
      jobModel: "モデル ID",
      jobCheck: "コマンド",
      jobTimeout: "60",
      jobBranch: "ブランチ名",
      jobArgs: "Agent の追加引数",
      job: "オートメーションの名前",
      prompt: "依頼内容",
      at: "09:00",
      idle: "30",
      tools: "MCP サーバーの設定（JSON）",
      timezone: "実行環境の時刻を使用",
      description: "仕事の詳細",
      workerDepth: "1以上",
      run: "計画名",
      gate: "承認が必要な理由",
      decision: "承認への回答",
      workerModel: "モデル ID を手入力",
      baseBranch: "開始ブランチ（空欄は HEAD）",
      branchName: "新しいブランチ名（省略可）",
      chatModel: "モデル ID を手入力",
      takeover: "引き継ぐ内容",
      rename: "新しい会話名",
      personal: "自分の仕事を追加",
      fact: "記憶を1行で入力",
      focus: "探したい仕事や重視すること",
      mail: "質問または連絡の本文",
      toolName: "接続名",
      toolSource: "コマンドまたは環境変数名",
      toolConfig: "値を入力",
      connectorSearch: "連携先を検索",
      ghRepo: "owner/repo",
      ghTaskRepo: "owner/repo",
      ghProject: "owner/projects/番号",
      ghQuery: "このページを検索",
      ghUser: "GitHub のユーザー名",
      ghHandle: "呼び名（例 mina）",
      ghLink: "https://github.com/owner/repo/issues/123",
      ghNote: "ボットへのメモ（任意）",
      ghReply: "GitHub に投稿する返信",
      linkName: "資料名",
      linkPath: "HTTPS または絶対パス",
    };
    if (this.fleet.settings && this.host.primary) Object.assign(labels,{
      lanAddress:"192.168.1.10:45971",
      lanAlias:"相手の名前",
      lanCode:"相手から受け取った公開コード",
      lanBody:"送信する本文",
      lanPrompt:"自分のボットへの指示。受信文は自動で渡されません",
    });
    for (const [k, placeholder] of Object.entries(labels)) {
      const type = [
        "role",
        "memory",
        "message",
        "groupMessage",
        "lanBody",
        "lanPrompt",
        "goal",
        "note",
        "spec",
        "mail",
        "toolConfig",
        "ghNote",
        "ghReply",
        "toolSource",
        "shareNote",
        "prompt",
        "jobCheck",
        "tools",
        "description",
      ].includes(k)
        ? TextareaState
        : InputState;
      const input = type.new({ placeholder, value: k === "at" ? "09:00" : "" });
      if (
        [
          "folderName",
          "folderMarker",
          "folderSearch",
          "template",
          "find",
          "filter",
          "jobSearch",
          "jobTarget",
          "jobModel",
          "model",
          "chatModel",
          "workerModel",
          "connectorSearch",
          "ghQuery",
          "ghHandle",
          "chatSearch",
          "fileSearch",
          "projectSearch",
          "activitySearch",
          "groupSearch",
          "groupName",
          "title",
          "name",
          "role",
          "memory",
          "newFact",
          "idle",
          "lookFocus",
          "tidyAt",
          "folder",
          "project",
        ].includes(k)
      )
        input.on("change", (_, c) => c.notify());
      if (k === "groupSearch") input.on("focus", () => { this.groupFilterUsed = true; });
      if (k === "newFact")
        input.on("submit", (event, c) => {
          if (!event.shift && !this.confirm && !this.popup) submitFact(this, c);
        });
      if (k === "modelSearch" || k === "roomModelSearch") {
        input.on("change", (_, c) => {
          this.modelCursor = null;
          this.modelScroll.scroll_to_item(0);
          c.notify();
        });
      }
      if (k === "chatAgentSearch")
        input.on("change", (_, c) => {
          this.tabSearchIndex = 0;
          this.tabSearchScroll.scroll_to_item(0);
          c.notify();
        });
      if (k === "note") {
        input.on("change", (_, cx) => {
          try {
            this.comments.edit(input.value());
          } catch {
            this.error = "この端末にコメントの下書きを保存できません。";
          }
          cx.notify();
        });
        input.on("submit", (e, c) => {
          if (!e.shift && this.mode === "home")
            submitComment(this, c, this.data.items.find((x) => x.id === this.item));
        });
      }
      if (k === "message" || k === "groupMessage") {
        input.set_auto_grow(1, 10);
        input.on("change", (_, c) => {
          if (input === this.inputs.message) this.saveDraft();
          if (k === "groupMessage" && input === this.inputs.message) mentionChanged(this, input);
          this.ignoreMention = null;
          this.mentionIndex = 0;
          c.notify();
        });
        input.on("submit", (event, c) => {
          if (input !== this.inputs.message || this.threadMenu || this.replyPopup ||
            this.composerPermissions || this.composerMore || this.showAppearance)
            return;
          if (k === "groupMessage" && this.pendingMention?.key === "enter") return;
          if (!event.shift && k === "groupMessage" && activeMention(this)) {
            selectMention(this);
            c.notify();
            return;
          }
          if (
            !event.shift &&
            ["home", "edit", "connectors"].includes(this.mode) &&
            this.chat &&
            !this.confirm &&
            !this.openModels &&
            !this.popup
          )
            this.send(c);
        });
      }
      this.inputs[k] = input;
      if (k === "message") this.singleMessage = input;
    }
    if (checking()) {
      this.edit(null);
      return;
    }
    this.document = props()?.document;
    if (this.document) {
      this.connect(cx);
      loadDocument(this, cx);
      return;
    }
    if (this.fleet.settings) {
      // A settings dialog must never claim a chat or start a second timer.
      this.mode = "settings";
      this.connect(cx);
      this.reload(cx);
      return;
    }
    this.connect(cx);
    this.showRecovery(cx);
    this.toEnd = true;
    this.cid =
      this.tabs?.[0]?.chat ||
      shared(this.key("selected")) ||
      localStorage.getItem(this.key("selected")) ||
      (this.host.primary ? localStorage.getItem("selected") : null);
    this.reload(cx);
    this.periodic = cx.timer.every(20000, (c) => {
      this.armSchedule(c);
      this.runScheduled(c);
      if (this.data.items.some((x) => x.snoozed)) c.notify();
    });
  }
  armSchedule(c) {
    if (this.rail || this.fleet.settings) return;
    const now = Date.now();
    let when = 0;
    const flags = this.data.features;
    const scheduled = flags?.bots !== false && flags?.automations !== false;
    for (const job of scheduled ? this.data.jobs : []) {
      if (!job.enabled || job.days === "event") continue;
      const at = job.deadline || job.wake_at;
      if (at > now && at <= now + 60000 && (!when || at < when)) when = at;
    }
    if (when === this.scheduledAt) return;
    this.scheduleTask?.cancel();
    this.scheduleTask = null;
    this.scheduledAt = when;
    // The ordinary periodic check also handles a sleeping PC or a moved clock.
    if (when)
      this.scheduleTask = c.timer.after(Math.max(1, when - now + 5), (a) => {
        this.scheduledAt = 0;
        this.scheduleTask = null;
        this.runScheduled(a);
      });
  }
  runScheduled(c) {
    const flags = this.data.features;
    if (flags?.bots === false) return;
    const github = flags?.github !== false && this.data.github?.connected;
    if (!github && flags?.automations === false) return;
    if (
      !this.rail &&
      (github ||
        this.data.bots.some((b) => b.auto_tidy && !b.paused && !b.archived) ||
        this.data.chats.some((c) => c.resume_at) ||
        this.data.jobs.some((j) => j.enabled && j.days !== "event") ||
        this.data.items.some((x) => x.state === "waiting" && !x.checked)) &&
      !this.ticking
    ) {
      this.ticking = true;
      c.spawn(async (a) => {
        try {
          const timer = this.data.timer;
          if (
            timer &&
            this.terms?.some(
              (t) =>
                t.address === timer.address && t.state === "live" && t.labels?.bots_timer === timer.token,
            )
          )
            return;
          const r = await this.rpc.call("tick");
          if (r.errors?.length) this.error = r.errors.join("\n");
        } catch (e) {
          this.error = String(e);
        } finally {
          this.ticking = false;
          a.notify();
        }
      });
    }
  }

  providers(selected) {
    return (
      this.agentOptions
        ?.filter((o) => o.installed || o.agent === selected || this.showAllAgents)
        .map((o) => o.agent) || ["codex", "claude", "agy"]
    );
  }
  matchesSpace(space) {
    return this.host.primary ? !space.machine : !!this.host.machine && space.machine === this.host.machine;
  }
  spaceId(id) {
    return this.host.machine ? this.host.machine + "/" + id : id;
  }
  get chat() {
    return this.data.chats.find((c) => c.id === this.cid);
  }
  get bot() {
    return this.data.bots.find((b) => b.id === this.chat?.bot);
  }
  get parentRoom() {
    const room = this.room;
    return room?.main ? this.data.rooms.find((r) => r.id === room.main) || room : room;
  }
  showThread(room) {
    const key = this.key("closed-threads"),
      hidden = shared(key);
    if (Array.isArray(hidden) && hidden.includes(room))
      setShared(
        key,
        hidden.filter((id) => id !== room),
      );
  }
  get room() {
    return this.data.rooms.find((r) => r.id === this.chat?.room);
  }

  showRecovery(cx) {
    if (this.tabs || (embedded() && !this.rail)) return;
    cx.spawn(async (c) => {
      try {
        const { errors } = await this.rpc.call("runtime.recovery");
        if (errors?.length) this.error = errors.join("\n");
      } catch (e) {
        this.error = String(e);
      }
      c.notify();
    });
  }

  connect(cx) {
    this.rpc = openRuntime(
      cx,
      (c, revision) => {
        if (this.nav || this.document || (revision !== null && revision === this.data.revision && !this.offline)) return;
        if (this.error === this.disconnectError) this.error = "";
        if (revision === null) {
          if (!this.fleet.settings) this.showRecovery(c);
          if (this.dock) this.watchWorkers(c);
        }
        this.reload(c, revision !== null);
      },
      (c, error) => {
        this.workerUpdates?.close();
        this.workerUpdates = null;
        this.offline = true;
        this.disconnectError = "Bots に再接続します。" + String(error);
        this.error = this.disconnectError;
        c.notify();
      },
      this.host,
      this.host.machine && this.fleet.panels[0]?.host.primary ? this.fleet.panels[0].rpc : null,
    );
  }

  watchWorkers(cx) {
    this.workerUpdates?.close();
    this.workerUpdates = null;
    if (!this.dock || !this.chat || !this.rpc) return;
    const parent = this.chat.parent || this.cid;
    cx.spawn(async (c) => {
      if (!this.dock || !this.chat || (this.chat.parent || this.cid) !== parent || this.workerUpdates) return;
      const updates = new WorkerSubscriptions(
        this.rpc,
        parent,
        () => c.notify(),
        (e) => {
          this.error = String(e);
          c.notify();
        },
      );
      this.workerUpdates = updates;
      await updates.start();
    });
  }

  close() {
    if (this.drafts?.key) this.saveDraft();
    if (this.comments?.key) openComment(this, null);
    this.snoozeCalendar?.release();
    this.closed = true;
    this.seq++;
    this.scheduleTask?.cancel();
    this.periodic?.cancel();
    this.workerUpdates?.close();
    this.rpc?.close();
    windowChats(this, false);
  }

  reload(cx, changed = false) {
    if (this.nav || this.closed) return;
    if (this.fleet.settings) return loadSettings(this, cx);
    // Render the first result during a stream, then fetch the latest revision once.
    // A change of chat, item or page must still bypass the previous request.
    const compact = this.rail || !this.active;
    const key = JSON.stringify([
      compact,
      this.cid,
      this.item,
      this.page,
      this.mode,
      this.book,
      this.activityPage,
    ]);
    if (this.loadingKey === key) {
      this.pendingChange = this.reloadPending ? this.pendingChange && changed : changed;
      this.reloadPending = true;
      return;
    }
    this.loadingKey = key;
    this.reloadPending = false;
    const seq = ++this.seq;
    cx.spawn(async (c) => {
      try {
        const since =
          changed && this.loadedKey === key && (this.rail || this.mode === "home")
            ? this.data.revision
            : undefined;
        const update = await this.rpc.call("snapshot", {
          since,
          chat: compact ? undefined : this.cid,
          persona: !compact,
          rail: compact,
          activity:
            this.mode === "activity" ? { latest: true, before: this.activityPage, limit: 24 } : undefined,
          item: this.item,
          roomPage: true,
          before: this.page,
          book: this.mode === "records" ? this.book : undefined,
          editor: !compact && (!this.agentOptions || this.mode === "edit" || this.mode === "new"),
        });
        if (this.seq !== seq) return;
        const was = this.chat,
          old = this.data;
        this.loadedKey = key;
        const data = this.transcripts.merge(old, update);
        this.data = data;
        const posts = new Set((data.messages || []).filter(m => m.role === "owner" || m.role === "agent").map(m => m.id));
        for (const [id, handle] of this.postFocus) {
          if (!posts.has(id)) {
            handle.release();
            this.postFocus.delete(id);
          }
        }
        for (const id of posts) if (!this.postFocus.has(id)) this.postFocus.set(id, c.focus_handle());
        if (!posts.has(this.messageMenu)) this.messageMenu = null;
        if (!posts.has(this.messageHover)) this.messageHover = null;
        if (this.host.primary) this.fleet.syncServers(update.servers, c);
        // Restored tabs can receive their first group snapshot without select().
        if (!this.rail && !this.fleet.settings && this.chat) this.restoreDraft();
        if (this.item) openComment(this, this.item);
        data.separateCore = !this.host.primary && !this.host.machine;
        this.offline = false;
        if (this.fleet.panels.length > 1) {
          const cache = remember(data);
          if (cache !== this.lastCache) {
            this.lastCache = cache;
            this.savedRows = kept(cache);
            try {
              localStorage.setItem(this.cacheKey, cache);
            } catch {}
          }
        }
        if (this.host.primary && !this.nav && !this.fleet.settings && data.lan?.latest) {
          const key = this.key("lanSeen");
          const notice = lanNotice(data.lan, shared(key));
          if (notice) {
            notify(notice);
            setShared(key, data.lan.latest.seq);
          }
        }
        if (!this.tabs && !this.fleet.settings && this.ready && (this.rail || !embedded()))
          for (const n of notifications(old, data)) notify(n);
        if (!this.active) {
          this.ready = true;
          c.notify();
          return;
        }
        if (data.features?.github !== false && this.mode === "github" && this.github?.page === "inbox")
          refreshInbox(this, c);
        if (update.changedRooms && !update.messages) {
          // The rail still needs to repaint unread counts for other rooms.
          c.notify();
          return;
        }
        if (!this.rail && !this.chat?.closed && !this.reloadPending)
          this.transcripts.remember(data, this.room, this.page);
        this.armSchedule(c);
        if (data.choices) this.agentOptions = data.choices.agents;
        if (!compact && !this.fleet.settings && this.chat && !this.modelLists?.has(this.chat.agent) &&
            ["codex", "claude"].includes(this.chat.agent)) discover(this, this.chat.agent, c);
        if (this.mode === "new" && this.chooseDefault && data.choices) {
          this.agent = this.defaultAgent = data.choices.defaultAgent || this.agent;
          this.chooseDefault = false;
        }
        for (const id of Object.keys(this.prompts))
          if (!data.approvals.some((a) => a.id === id)) {
            for (const input of this.prompts[id]) input.release();
            delete this.prompts[id];
          }
        for (const [id, input] of this.alternatives) {
          if (data.approvals.some((a) => a.id === id)) continue;
          input.release();
          this.alternatives.delete(id);
        }
        if (!this.rail && !this.fleet.settings)
          for (const a of data.approvals) {
            if (a.questions || a.chat !== this.cid || this.room || this.alternatives.has(a.id)) continue;
            const input = InputState.new({ placeholder: "または別の指示を入力…" });
            input.on("focus", () => { this.activeAlternative = a.id; });
            input.on("blur", () => {
              if (this.activeAlternative === a.id) this.activeAlternative = null;
            });
            input.on("change", (_, cx) => cx.notify());
            input.on("submit", (_, cx) => {
              if (input.value().trim() && this.cid === a.chat && this.alternatives.get(a.id) === input)
                this.request(cx, "approval.answer", {
                  id: a.id, chat: a.chat, allow: false, alternative: input.value(),
                });
            });
            this.alternatives.set(a.id, input);
          }
        if (!this.rail)
          for (const a of data.approvals)
            if (a.questions && !this.prompts[a.id]) {
              this.prompts[a.id] = JSON.parse(a.questions).map(() =>
                InputState.new({ placeholder: "回答を入力" }),
              );
            }
        if (!this.ready && !this.rail)
          this.runId = data.runs.find((r) => r.chat === this.cid && r.selected)?.id || null;
        if (
          data.open &&
          !this.tabs &&
          (this.rail || !embedded()) &&
          !this.confirm &&
          !["new", "edit"].includes(this.mode) &&
          this.claimKey !== data.open.key &&
          data.chats.some((a) => a.id === data.open.chat && !a.closed)
        ) {
          this.claimKey = data.open.key;
          const result = await this.rpc.call("focus.claim", data.open);
          if (result.claimed) {
            if (this.rail) this.openPanel("home", data.open.chat);
            else this.select(c, data.open.chat);
            return;
          }
        }
        if (!this.chat || this.bot?.archived || (this.chat.room && (!this.room || this.chat.closed))) {
          const b = data.bots.find((b) => !b.archived);
          const home = data.chats.find((ch) => ch.bot === b?.id && ch.kind === "home");
          if (home) {
            // A newly activated host may have no selected chat yet. Selecting
            // its first chat normally also dismisses an open creation form.
            if (
              this.rail ||
              this.fleet.settings ||
              ["new", "templates", "auto", "github", "connectors"].includes(this.mode)
            ) {
              this.cid = home.id;
              this.ready = true;
              if (!this.rail && !this.fleet.settings) this.reload(c);
              c.notify();
              return;
            }
            this.select(c, home.id);
            return;
          }
          this.cid = null;
          if (!this.rail && !this.fleet.settings) this.restoreDraft();
        }
        if (!this.ready && this.restoreItem()) {
          this.reload(c);
          return;
        }
        this.ready = true;
        if (
          !this.rail &&
          !this.tabs &&
          focused()?.pane === props()?.pane &&
          this.cid &&
          this.cid !== shared(this.key("selected"))
        )
          setShared(this.key("selected"), this.cid);
        const last = data.messages?.at(-1);
        const visible = !this.rail && this.mode === "home" && (this.width >= 780 || this.panel === 1);
        if (
          last &&
          shared(this.key("unread")) !== this.cid &&
          !this.page &&
          visible &&
          (this.opening || (window()?.active && props()?.pane && props()?.pane === focused()?.pane)) &&
          data.chats.some(
            (ch) =>
              (ch.id === this.cid || (this.room && ch.room === this.room.id)) &&
              ch.unread &&
              (ch.seen < last.id || this.room),
          )
        ) {
          try {
            await this.rpc.call("chat.seen", { chat: this.cid, seen: last.id });
          } catch (e) {
            this.error = String(e);
          }
          if (this.seq !== seq) return;
        }
        this.opening = false;
        for (const q of data.questions)
          if (!this.answers[q.id]) this.answers[q.id] = InputState.new({ placeholder: "自分の言葉で回答" });
        for (const key of Object.keys(this.answers))
          if (!data.questions.some((q) => String(q.id) === key)) {
            this.answers[key].release();
            delete this.answers[key];
          }
        if (this.revealQuestion) {
          const q = this.revealQuestion;
          this.revealQuestion = null;
          if (this.cid === q.chat && this.page === q.page) revealPost(this, q.id);
        }
        if (
          data.messages?.length &&
          (!was ||
            (this.room && answerRevision(old.messages) !== answerRevision(data.messages)) ||
            this.toEnd ||
            old.messages?.at(-1)?.id !== last?.id ||
            old.approvals?.length !== data.approvals.length ||
            data.streams.length)
        ) {
          if (
            this.toEnd ||
            this.scroll.offset().y + this.scroll.viewport_size().height >=
              this.scroll.content_size().height - 2
          ) {
            if (!this.page) this.scroll.scroll_to_item(lastIndex(this));
          }
          this.toEnd = false;
        }
      } catch (e) {
        if (seq === this.seq) this.error = String(e);
      } finally {
        if (seq === this.seq) {
          this.loadingKey = null;
          if (this.reloadPending) this.reload(c, this.pendingChange);
        }
      }
      c.notify();
    });
  }

  request(cx, op, params, after) {
    if (this.offline) {
      this.error = "オフラインです。接続が戻ってから操作してください。";
      return;
    }
    if (this.busy) return;
    this.busy = true;
    this.error = "";
    cx.spawn(async (c) => {
      try {
        const r = await this.rpc.call(op, params);
        if (r.errors?.length) this.error = "記録済み・配送を確認してください。" + r.errors.join("\n");
        if (op === "folder.save" && params.old && params.old !== params.name)
          setShared(
            this.key("pins"),
            renameFolderPin(pinState(shared(this.key("pins"))), params.old, params.name),
          );
        if (after) after(r, c);
        if (this.removingGroup && (op === "room.delete" || (op === "bots.groups.delete" && params.confirm)))
          this.dismiss();
      } catch (e) {
        this.error = String(e);
      } finally {
        this.busy = false;
        this.reload(c);
        c.notify();
      }
    });
  }

  checkTool(cx, profile, name) {
    const active = {
      botId: profile.id,
      revision: profile.revision,
      ...(name ? { name } : {}),
      request: nonce(),
    };
    this.checkingTool = active;
    this.checkResult = null;
    cx.spawn(async (c) => {
      try {
        const r = await this.rpc.call(name ? "bots.tools.connect" : "bots.tools.problems", active);
        if (this.profile !== profile) return;
        if (!name) {
          const problems = Object.entries(r.problems || {});
          this.checkResult =
            (r.checked || 0) +
            "件を診断　" +
            (problems.length ? problems.map(([name, p]) => name + "　" + p.detail).join("\n") : "問題なし");
          profile.toolState.problems = problems.map(([name, p]) => ({ name, problem: p.detail }));
          return;
        }
        profile.toolState.problems = profile.toolState.problems.filter((p) => p.name !== name);
        this.checkResult =
          name +
          "　接続済み " +
          r.ms +
          " ms　" +
          r.protocol +
          "　" +
          (r.tools.join("、") || "公開ツールなし") +
          (r.more ? " …" : "");
      } catch (e) {
        this.checkResult = String(e);
      } finally {
        this.checkingTool = null;
        c.notify();
      }
    });
  }
  cancelTool(cx) {
    const current = this.checkingTool;
    if (current)
      cx.spawn(async (c) => {
        try {
          await this.rpc.call("bots.tools.cancelProblems", current);
        } catch (e) {
          this.error = String(e);
        }
        c.notify();
      });
  }
  diagnose(cx) {
    if (this.health) {
      this.health = null;
      return;
    }
    // Closing the panel detaches the request, even if the host is still responding.
    const check = {};
    this.health = check;
    this.healthFocus.focus();
    cx.spawn(async (c) => {
      try {
        const info = await this.rpc.call("doctor");
        if (this.health !== check) return;
        let same = null;
        if (this.host.primary) {
          const result = await hc(["server", "status", "--json"]);
          same = JSON.parse(result.stdout).pid === info.pid;
        }
        check.info = { ...info, same };
      } catch (e) {
        check.error = String(e);
      }
      if (this.health === check) c.notify();
    });
  }

  setRecipients(ids) {
    this.mailTarget = ids;
    if (!this.recipientNotes) this.recipientNotes = {};
    for (const id of Object.keys(this.recipientNotes)) {
      if (!ids.includes(id)) {
        this.recipientNotes[id].release();
        delete this.recipientNotes[id];
      }
    }
    if (!ids.length) this.splitMail = false;
    if (this.splitMail)
      for (const id of ids) {
        if (!this.recipientNotes[id])
          this.recipientNotes[id] = TextareaState.new({ placeholder: "この担当に送る依頼文" });
      }
  }
  openRecords(cx, tab, job = null, before = null) {
    this.mode = "records";
    this.editorFocus.focus();
    this.panel = 1;
    this.book = { tab, job, before };
    this.memoryHistory = false;
    this.memoryHistoryPage = 0;
    this.editFact = null;
    this.setRecipients([]);
    this.replyTo = null;
    this.inputs.fact.set_value("");
    this.inputs.mail.set_value("");
    this.reload(cx);
  }
  removeRecords(cx, op, params) {
    this.request(cx, op, params, (r) => {
      const heading = {
        bot: r.name + " を削除",
        group: r.name + " を削除",
        all: "すべての計画と連絡を削除",
        messages: "担当間の連絡を削除",
        tasks: "計画内の仕事と委任を削除",
      }[r.scope];
      const note =
        r.scope === "bot"
          ? (r.deleteFolder
              ? "専用ホームは trash に退避します。"
              : "専用ホームとファイルは元の場所に残ります。") + " グループの過去の発言は残ります。"
          : r.scope === "group"
            ? "配下のスレッドも対象です。"
            : "ボット、通常の会話、記憶は残ります。";
      this.confirm = {
        message:
          heading +
          "\n\n計画 " +
          r.runs +
          " 件　仕事 " +
          r.items +
          " 件　会話 " +
          r.chats +
          " 件　発言 " +
          r.messages +
          " 件\n委任 " +
          r.dispatches +
          " 件　予定 " +
          r.schedules +
          " 件　グループ " +
          r.groups +
          " 件\n\n" +
          note +
          " 作業フォルダーは残ります。削除を実行しますか？",
        save: (c) =>
          this.request(c, op, { ...params, confirm: r.confirm }, (result) => {
            this.book = null;
            this.mode = this.fleet.settings ? "settings" : "home";
            this.item = null;
            this.options = false;
            this.page = 0;
            if (result.backup) this.savedBackup = result.backup;
          }),
      };
    });
  }
  confirmAction(cx, op, params, message) {
    this.confirm = { op, params, message, yes: op === "approval.answer" ? "許可する" : undefined };
    this.editorFocus.focus();
  }

  openPanel(mode, id = this.cid, before = 0) {
    const space = spaces().find((s) => s.active);
    if (!space) {
      if (this.rail && ["github", "auto", "room", "new", "templates", "import", "package"].includes(mode)) {
        // Native dialog Esc closes even when a nested picker owns focus.
        // A temporary window lets the editor handle back and dirty drafts.
        openOverlay({
          kind: "window",
          mod: "bots",
          width: 760,
          height: 620,
          props: { initialHost: this.host.key, shortcut: mode },
        });
        return;
      }
      this.error = "先に Herdr のプロジェクトを開いてください。";
      return;
    }
    const target = panes().find((p) => p.mod === "bots" && space.tabs.some((t) => t.id === p.tab));
    this.health = null;
    this.menu = false;
    if (id) this.cid = id;
    setShared("bots.open", {
      host: this.host.key,
      mode,
      id,
      before,
      at: Date.now(),
      space: space.id,
      pane: target?.pane,
    });
    if (target) run("tab.select", { id: target.tab });
    else run("tab.new", { name: "Bots", mod: "bots" });
    if (this.fleet.settings) closeOverlay(String(this.fleet.overlayId));
  }
  receive(cx) {
    const req =
      /** @type {{at:number,mode:string,host?:string,id?:string,pane?:string,space:string,before?:number}|null} */ (
        shared("bots.open")
      );
    if (!this.active || !req || Date.now() - req.at > 20000) return;
    const focus = focused();
    if (!focus || focus.space !== req.space || (req.pane && req.pane !== focus.pane)) return;
    if (props()?.pane && focus.pane !== props().pane) return;
    if (!panes().some((p) => p.pane === focus.pane && p.mod === "bots")) return;
    // Only the focused tab consumes the sidebar request. Switch here, after
    // rendering, so the destination doesn't drop the pending open action.
    const dest = req.host ? this.fleet.panels.find((p) => p.host.key === req.host) : this;
    if (!dest?.ready || dest.offline || req.at === dest.handled) return;
    this.fleet.switchHost(dest, cx);
    dest.handled = req.at;
    localStorage.setItem("activeHost", dest.host.key);
    setShared("bots.open", null);
    editorGuard(dest, cx, (ctx) => dest.openRequest(ctx, req));
    cx.notify();
  }
  openRequest(c, req) {
    if (req.id) {
      this.select(c, req.id);
      if (req.before) {
        this.page = req.before;
        this.reload(c);
      }
    }
    if (req.mode === "connectors") {
      openConnectors(this, c);
    } else if (req.mode === "github") {
      openGitHub(this, c);
    } else if (["new", "templates", "import", "package"].includes(req.mode)) {
      this.createFrom(req.mode);
      this.reload(c);
    } else if (req.mode === "room") this.beginGroup();
    else if (req.mode === "chat") this.beginChat();
    else if (req.mode === "records" && req.id) this.openRecords(c, "memory");
    else if (req.mode !== "home") {
      this.mode = req.mode;
      if (["auto", "inbox", "activity"].includes(this.mode)) this.editorFocus.focus();
      if (this.mode === "activity") {
        this.activityPage = null;
        this.reload(c);
      }
      this.panel = 1;
      this.roomAction = "";
      this.replyMode = "";
      this.members = [];
      this.inputs.title.set_value("");
      this.inputs.folder.set_value("");
    }
    c.notify();
  }
  saveDraft() {
    try {
      this.drafts.edit(this.inputs.message.value());
    } catch {
      this.error = "下書きをこの端末に保存できません。";
    }
  }
  restoreDraft() {
    const key = draftKey(this.host, this.data, this.chat);
    const input = this.chat?.room ? this.inputs.groupMessage : this.singleMessage;
    if (this.drafts.key === key && input === this.inputs.message) return;
    this.inputs.message = input;
    try {
      input.set_value(this.drafts.open(key));
    } catch {
      input.set_value("");
      this.error = "下書きを復元できません。";
    }
  }
  select(cx, id, item = null) {
    if (this.rail || this.fleet.settings) return this.openPanel("home", id);
    const row = this.data?.chats?.find((ch) => ch.id === id);
    if (row?.tab_hidden && !row.closed && !this.offline && !this.tabs) {
      const rpc = this.rpc;
      cx.spawn(async (c) => {
        try {
          await rpc.call("chat.tab", { chat: id, visible: true });
          if (this.rpc === rpc) this.reload(c);
        } catch (e) {
          if (this.rpc === rpc) this.error = String(e);
        }
        c.notify();
      });
    }
    this.composerMore = this.showAppearance = false;
    this.composerPermissions = false;
    if (id !== this.cid) {
      this.composerSetup = null;
      this.foldedRequest = this.showApproval = this.workerQuestion = null;
    }
    this.confirm = null;
    this.book = null;
    this.activityPage = null;
    this.setRecipients([]);
    this.manualReply = false;
    if (shared(this.key("unread")) === id) setShared(this.key("unread"), null);
    if (!this.tabs && shared(this.key("selected")) !== id) setShared(this.key("selected"), id);
    const i = this.inputs;
    this.saveDraft();
    this.cid = id;
    this.itemWalk = null;
    this.threadMenu = "";
    if (this.room?.main) this.showThread(this.room.id);
    this.roomAction = "";
    this.moveRoom = false;
    this.renaming = false;
    this.nextAgent = "";
    this.replyPopup = "";
    this.chatEffort = "";
    this.chatEffortChosen = false;
    this.inputs.groupSearch.set_value("");
    this.popup = "";
    this.openModels = null;
    this.takeFolder = "";
    this.takeSpace = "";
    this.takeFrom = null;
    this.confirmTransfer = false;
    this.takeHome = false;
    this.lookBot = null;
    this.inputs.takeover.set_value("");
    this.inputs.chatModel.set_value("");
    this.autoPage = "list";
    this.jobStatus = "all";
    this.focusJob = this.automation = null;
    this.inputs.jobSearch.set_value("");
    this.runId = this.data.runs?.find((r) => r.chat === id && r.selected)?.id || null;
    this.planChat = null;
    this.fullTurn = null;
    this.dock = false;
    this.watchWorkers(cx);
    this.past = false;
    this.report = null;
    this.deps = [];
    this.inputs.description.set_value("");
    this.setupReview = null;
    this.setupMode = "inherit";
    this.setupLog = null;
    this.opening = true;
    this.adding = false;
    this.item = item;
    this.options = false;
    this.sideTab = "home";
    this.searchItems = this.groupAll = false;
    this.browse = this.connectors = null;
    this.inputs.chatSearch.set_value("");
    this.picker = "";
    this.moveRoom = false;
    this.mode = "home";
    if (item) this.rememberItem(item);
    else this.restoreItem();
    this.panel = 1;
    this.page = 0;
    this.members = [];
    this.shownMention = this.pendingMention = null;
    this.ignoreMention = null;
    this.mentionIndex = 0;
    this.restoreDraft();
    openComment(this, this.item);
    for (const key of ["filter", "task", "goal", "spec", "worker", "reason"]) i[key].set_value("");
    this.data.messages = this.chat?.closed ? [] : this.transcripts.read(this.data, this.room);
    this.data.events = [];
    this.data.links = [];
    this.toEnd = true;
    if (this.data.messages.length) {
      this.scroll.scroll_to_item(lastIndex(this));
      cx.notify();
    }
    if (!this.tabs) localStorage.setItem(this.key("selected"), id);
    this.reload(cx);
  }

  get itemKey() {
    const scope = this.room ? "group/" + this.room.id : "bot/" + this.bot?.id;
    return this.key("lastItem/" + scope);
  }

  rememberItem(id) {
    if (!this.bot || this.rail) return;
    if (id) localStorage.setItem(this.itemKey, String(id));
    else localStorage.removeItem(this.itemKey);
  }

  restoreItem() {
    if (this.rail || !this.bot || this.item || this.mode !== "home") return false;
    const id = Number(localStorage.getItem(this.itemKey));
    if (!id) return false;
    const target = this.data.items.find((x) => x.id === id);
    const belongs =
      target &&
      (this.room
        ? this.data.chats.some((c) => c.room === this.room.id && c.id === target.chat)
        : target.bot === this.bot.id);
    if (!belongs) {
      this.rememberItem(null);
      return false;
    }
    this.item = id;
    openComment(this, id);
    return true;
  }

  detail(cx, id, walk = null) {
    this.itemWalk = walk;
    this.rememberItem(id);
    this.item = id;
    this.workerAgent = "";
    this.workerDefault = "";
    this.workerEffortChosen = false;
    this.openModels = null;
    this.inputs.workerModel.set_value("");
    this.inputs.branchName.set_value("");
    this.inputs.baseBranch.set_value("");
    this.workerPlacement = "current";
    this.workerEffort = "";
    this.picker = "";
    this.panel = 2;
    this.data.events = [];
    this.data.links = [];
    openComment(this, id);
    for (const key of ["spec", "worker", "reason"]) this.inputs[key].set_value("");
    this.reload(cx);
  }

  beginChat() {
    this.nextAgent = "";
    this.chatEffort = "";
    this.chatEffortChosen = this.chatExtra = this.confirmTransfer = false;
    this.takeFolder = this.takeSpace = "";
    this.takeFrom = null;
    this.takeHome = false;
    this.openModels = null;
    for (const key of ["takeover", "chatModel", "title", "chatAgentSearch"]) this.inputs[key].set_value("");
    this.mode = "chat";
    this.panel = 1;
    this.tabSearchIndex = 0;
    this.inputs.chatAgentSearch.focus();
  }
  switchChat(cx, next) {
    editorGuard(this, cx, (c) => {
      if (this.mode === "edit" || this.mode === "connectors") this.dismiss();
      next(c);
    });
  }
  beginGroup(action = "room.create") {
    const room = action === "room.create" ? null : this.parentRoom;
    this.roomAction = action;
    this.editRevision = room?.revision;
    this.replyMode = room?.mode || "";
    this.members = room
      ? this.data.chats
          .filter(
            (c) =>
              c.room === room.id && !c.closed && this.data.bots.some((b) => b.id === c.bot && !b.archived),
          )
          .sort((a, b) => a.seat - b.seat)
          .map((c) => c.bot)
      : [];
    for (const member of room?.remoteMembers || []) this.members.push(remoteKey(member));
    this.savedMembers = this.members.slice();
    const name = this.inputs.groupName;
    name.set_value(action === "room.update" ? room.name : "");
    this.inputs.folder.set_value(room?.folder || "");
    this.inputs.groupSearch.set_value("");
    this.groupFilterUsed = false;
    this.editingRemoval = this.removingGroup = this.roomExtras = this.menu = false;
    this.replyPopup = "";
    this.mode = "room";
    this.panel = 1;
    name.focus();
    name.set_selected_range({ start: 0, end: name.value().length });
  }
  edit(profile) {
    this.creationEntry = "";
    this.transferPreview = this.transferCopied = false;
    this.settingsScroll.scroll_to_item(0);
    this.template = null;
    this.keptSkills = this.templateParts = null;
    this.profile = profile;
    this.projectDraft = this.skillLinks = this.skillSources = this.fromOffer = this.offeredWorktrees = null;
    this.toolEdit = false;
    this.toolDetails = null;
    this.inputs.toolSource.set_value("");
    this.hostMcp = !!profile?.host_mcp;
    this.skills = null;
    this.greet = true;
    this.emoji = profile?.emoji || "";
    this.openModels = null;
    this.portrait = profile?.portrait || "";
    this.importing = false;
    this.importFolder = "";
    this.importHash = "";
    this.parts = null;
    this.includeParts = false;
    this.inputs.toolName.set_value("");
    this.inputs.toolConfig.set_value("");
    this.sources = null;
    this.checkResult = null;
    this.shareDraft = null;
    this.shareSession = nonce();
    this.shareView = null;
    this.inputs.sharePurpose.set_value("");
    this.inputs.shareNote.set_value("");
    this.savedFolder = "";
    this.inputs.source.set_value("");
    this.face = profile ? profile.face || "A1" : faces[Math.floor(Math.random() * faces.length)];
    this.outfit = profile?.outfit || "";
    this.color = profile?.color || colors[0];
    this.agent = profile?.agent || this.data?.choices?.defaultAgent || "codex";
    this.chooseDefault = !profile;
    this.hostPick = null;
    this.showAllAgents = false;
    this.delegate = !!profile?.delegate;
    this.codeWork = profile?.codeWork || null;
    this.questions = profile?.questions || null;
    this.effort = profile?.effort || "";
    this.serviceTier = profile?.service_tier || null;
    this.permission = profile?.permission || "standard";
    this.follow = profile?.follow || "inherit";
    this.inputs.idle.set_value(String(profile?.idle ?? 30));
    this.inputs.tools.set_value(profile?.tools || "{}");
    this.mode = profile ? "edit" : "new";
    this.menu = false;
    this.panel = 1;
    for (const k of ["name", "role", "memory", "project", "model", "folder", "template"])
      this.inputs[k].set_value(profile?.[k] || "");
    startEditor(this, profile);
    if (!profile && !checking()) this.inputs.name.focus();
  }
  createFrom(mode) {
    this.edit(null);
    this.creationEntry = mode;
    if (mode !== "new") this.editorFocus.focus();
    if (mode === "templates") this.mode = mode;
    if (mode === "import" || mode === "package") page(this, mode);
  }
  moveDraft(target, cx) {
    if (this === target) return popup(this, "");
    if (this.fromOffer) {
      this.error = "作成提案には提案元のホストで回答してください。";
      return popup(this, "");
    }
    if (this.importFolder || this.parts || this.portrait) {
      this.error = "取り込んだ資料や画像は元のホストでのみ使えます。";
      return popup(this, "");
    }
    if (["edit", "new", "templates"].includes(target.mode)) {
      this.error = "移動先の編集中の設定を閉じてください。";
      return popup(this, "");
    }
    const source = this;
    target.request(cx, "snapshot", { editor: true }, (snapshot, c) => {
      if (source.mode !== "new" || !source.active || source.popup !== "host") return;
      target.data.choices = snapshot.choices;
      target.data.folders = snapshot.folders;
      target.agentOptions = snapshot.choices.agents;
      target.createFrom(source.editorPage || "new");
      for (const k of ["name", "role", "memory", "idle"])
        target.inputs[k].set_value(source.inputs[k].value());
      for (const k of [
        "face",
        "emoji",
        "outfit",
        "color",
        "template",
        "templateParts",
        "keptSkills",
        "greet",
        "follow",
      ])
        target[k] = source[k];
      // The launch pick belongs to the computer where it was made. A round
      // trip can restore it until the owner makes another explicit choice.
      const picked = source.chatDefault ? source.hostPick : {
        key: source.host.key, agent: source.agent, model: source.inputs.model.value(),
        effort: source.effort, tier: source.serviceTier, permission: source.permission,
      };
      target.hostPick = picked;
      if (picked?.key === target.host.key &&
          target.agentOptions.some((a) => a.agent === picked.agent && a.installed)) {
        target.agent = picked.agent;
        target.inputs.model.set_value(picked.model);
        target.effort = picked.effort;
        target.serviceTier = picked.tier;
        target.permission = picked.permission;
        target.chatDefault = target.chooseDefault = false;
      } else if (source.permission === "ask" || source.permission === "read") {
        // A change of host must never silently lift an explicit restriction.
        target.permission = source.permission;
      }
      source.popup = "";
      source.mode = source.fleet.settings ? "settings" : "home";
      source.fleet.switchHost(target, c);
      target.editorFocus.focus();
    });
  }

  loadEditor(cx, section = "") {
    if (this.mode === "edit" && this.profile?.id === this.bot?.id) {
      if (section === "looks") popup(this, section);
      else page(this, section);
      return;
    }
    const cid = this.cid;
    this.request(cx, "profile", { bot: this.bot.id, toolSummary: true }, (p) => {
      if (this.cid !== cid) return;
      this.edit(p);
      this.editorFocus.focus();
      if (section === "looks") popup(this, section);
      else if (section) page(this, section);
    });
  }
  dismiss() {
    this.threadMenu = "";
    this.composerMore = this.showAppearance = false;
    this.composerPermissions = false;
    if (this.mode === "room") {
      this.members = [];
      this.roomAction = "";
    }
    this.popup = "";
    this.openModels = null;
    if (this.fleet.settings && this.fleet.shortcut) {
      const { returnSection, overlay } = props();
      if (returnSection)
        openOverlay({
          kind: "dialog",
          mod: "bots",
          width: 760,
          height: 620,
          props: { initialHost: this.host.key, section: returnSection },
        });
      closeOverlay(String(overlay));
      return;
    }
    this.setRecipients([]);
    this.mode = this.fleet.settings ? "settings" : "home";
    this.error = "";
    this.panel = 1;
  }
  toggle(cx, b, field) {
    this.request(cx, "bot.toggle", { bot: b.id, field });
  }
  commit(cx) {
    if (this.busy || this.controlQueue?.saving) return;
    const p = this.profile;
    if (p && this.inputs.newFact.value().trim()) {
      if (this.editorPage !== "memory") page(this, "memory");
      this.memoryHistory = false;
      this.topic = null;
      submitFact(this, cx);
      return;
    }
    this.submitted = true;
    if (!this.inputs.name.value().trim()) {
      page(this);
      this.error = p ? "名前を入力してください。" : "";
      cx.notify();
      return;
    }
    if (!permissionRows(this).some(([id]) => id === this.permission)) {
      this.error = "Agent が変わりました。対応する権限を選び直してください。";
      if (p) page(this, "permission");
      cx.notify();
      return;
    }
    if ((this.initialSchedule.lookAround.focus || "") !== this.inputs.lookFocus.value())
      this.schedule.lookAround.focus = this.inputs.lookFocus.value();
    this.schedule.tidyUp.at = this.inputs.tidyAt.value().trim();
    const updates = editorChanges(this);
    const data = {
      home: this.importFolder ? appHome() : undefined,
      importFolder: this.importFolder,
      importHash: this.importHash,
      includeParts: this.includeParts,
      shared: !!this.importFolder,
      host_mcp: this.hostMcp,
      bot: p?.id,
      revision: p?.revision,
      roleHash: p?.roleHash,
      memoryHash: p?.memoryHash,
      template: this.template,
      fromOffer: !p && this.fromOffer || undefined,
      handOff: !p && this.fromOffer && this.offeredWorktrees || undefined,
      fromTemplate: this.template && this.keptSkills ? { skills: this.keptSkills } : undefined,
      model: this.inputs.model.value().trim(),
      emoji: this.emoji,
      face: this.face,
      outfit: this.outfit,
      portrait: this.portrait,
      greet: !p && this.greet,
      color: this.color,
      agent: this.agent,
      delegate: this.delegate,
      codeWork: this.codeWork,
      questions: this.questions,
      effort: ["codex", "claude"].includes(this.agent) ? this.effort : "",
      serviceTier: this.agent === "codex" ? this.serviceTier : null,
      permission: this.permission,
      editorUpdates: Object.keys(updates).length ? updates : undefined,
      follow: this.follow,
      idle: Number(this.inputs.idle.value()),
      tools: p ? undefined : this.inputs.tools.value() || "{}",
    };
    for (const k of ["name", "role", "memory", "project", "folder"]) data[k] = this.inputs[k].value();
    if (!Number.isInteger(data.idle) || data.idle < 0 || data.idle > 1440) {
      this.error = "接続の保持時間は0～1440分で入力してください。";
      return;
    }
    const save = (c) =>
      this.request(c, "bot.save", data, (r, a) => {
        if (this.fleet.settings) this.dismiss();
        else this.select(a, p || data.fromOffer ? this.cid : r.chat);
      });
    if (data.importFolder && !data.importHash) {
      this.error = "取り込み元を再確認してください";
      return;
    }
    if (data.includeParts) {
      this.confirm = {
        message:
          "確認したスキルと資料を専用ホームにコピーし、予定はオフで追加します。信頼できる内容ですか？" +
          (data.tools !== "{}" ? " MCP サーバーの設定も有効になります。" : ""),
        save,
      };
    } else if (
      (data.host_mcp && !p?.host_mcp) ||
      (data.tools && data.tools !== (p?.tools || "{}") && data.tools !== "{}")
    ) {
      this.confirm = {
        message:
          "追加した MCP サーバーをこのボットから利用できるようにします。設定内容と実行先を確認しましたか？",
        save,
      };
    } else if (updates.paused) {
      this.confirm = { message: "受付を一時停止して実行中の仕事を停止しますか？", yes: "一時停止", save };
    } else if (p && (p.agent !== data.agent || p.model !== data.model)) {
      this.confirm = {
        message:
          "ホームの Agent と新規会話の既定値を変更します。新しいセッションに直近の発言を引き継ぎますか？",
        save,
      };
    } else save(cx);
  }

  send(cx) {
    if (this.offline || this.composerPermissions || this.composerMore || this.composerSetup?.saving) return;
    this.saveDraft();
    const draft = this.drafts.key;
    const room = this.room,
      id = this.cid,
      raw = this.inputs.message.value();
    if (!draft || draft !== draftKey(this.host, this.data, this.chat) || (this.chat?.room && !room)) return;
    const state = this.drafts.state;
    if (this.drafts.stale(room, room ? groupMembers(this) : [])) {
      this.error = "グループが変更されました。返信先から宛先を選び直してください。";
      cx.notify();
      return;
    }
    if (state.files.length && this.host.machine) {
      this.error = "このマシンのファイルを別ホストには添付できません。";
      cx.notify();
      return;
    }
    const body = [raw.trimEnd(), ...state.files.map((f) => "添付ファイル  " + f)].filter(Boolean).join("\n");
    if (!body.trim()) return;
    const command = !state.files.length && /^\s*\/compact(?:\s|$)/i.test(raw);
    const audience = room && state.reply && !command ? audienceForDraft(raw, room, groupMembers(this), state) : null;
    if (audience?.invalid) {
      this.error = "返信先を確認してください。";
      cx.notify();
      return;
    }
    const p = {
      body: command ? body : withReply(state.reply, body),
      nonce: room ? groupMessageId() : nonce(),
      chat: id,
      room: room?.id,
      revision: room?.revision,
      members: audience?.ids ?? state.members,
      attachments: state.files,
      steer: this.bot?.follow === "steer" || (this.bot?.follow !== "queue" && !this.data.queueFollow),
    };
    this.request(cx, room ? "room.post" : "chat.send", p, () => {
      try {
        if (this.drafts.sent(draft, state) && this.inputs.message.value() === raw) {
          this.inputs.message.set_value("");
          if (command && state.reply) this.drafts.update({ reply:state.reply });
        }
      } catch {
        this.error = "送信しましたが、この端末の下書きを削除できませんでした。";
      }
      if (this.cid === id && this.drafts.key === draft) {
        this.page = 0;
        this.toEnd = true;
      }
    });
  }

  render(cx) {
    if (this.document) return renderDocument(this);
    watchNotes(this, cx);
    const root = this.content(cx);
    if (this.fleet.settings && this.fleet.shortcut && this.mode !== "folder")
      root.on_mouse_down("left", (_, c) => c.stop_propagation());
    if (this.nav || (this.rail && !this.confirm)) return root;
    root.relative();
    const editing = ["edit", "new", "templates"].includes(this.mode);
    const mentions = activeMention(this);
    const groupInput = this.room && this.mode === "home";
    rememberMention(this, mentions);
    if (this.mode === "room")
      root.on_key_up((event, c) => {
        // The native single-line field may consume Tab before key_down bubbles.
        if (event.keystroke === "tab" && !this.confirm && groupKey(this, "tab", c)) {
          c.stop_propagation();
          c.notify();
        }
      });
    else if (groupInput)
      root.on_key_up((event, c) => {
        if (mentionKeyUp(this, event.keystroke)) {
          c.stop_propagation();
          c.notify();
        }
      });
    if (
      (editing ||
        this.mode === "home" ||
        this.threadMenu ||
        this.openModels ||
        this.composerPermissions ||
        this.confirm ||
        ["folder", "room", "chat", "auto", "github", "records", "inbox", "activity"].includes(this.mode) ||
        this.replyPopup) &&
      this.mode !== "connectors"
    ) {
      // A raw key-down is too late if Herdr already handled the window zoom.
      if (this.mode === "home" && this.chat && !this.confirm) {
        root.key_context("PodChat");
        for (const [action, step] of chatActions) {
          root.on_action(action, (_, c) => {
            resizeChat(this, step);
            c.stop_propagation();
            c.notify();
          });
        }
      }
      root.track_focus(this.editorFocus).on_key_down((event, c) => {
        const step = appearanceStep(event.keystroke);
        if (this.mode === "home" && this.chat && !this.confirm && typeof step === "number") {
          resizeChat(this, step);
          c.stop_propagation();
          c.notify();
          return;
        }
        if (mentions && ["tab", "up", "down", "escape", "enter"].includes(event.keystroke)) {
          c.stop_propagation();
          return;
        }
        if (event.keystroke === "escape") {
          if (this.messageMenu) this.messageMenu = null;
          else if (this.confirm) this.confirm = null;
          else if (this.showAppearance) this.showAppearance = false;
          else if (this.alternatives.get(this.activeAlternative)?.value())
            this.alternatives.get(this.activeAlternative).set_value("");
          else if (this.composerMore) this.composerMore = false;
          else if (this.mode === "home" && this.item && ["calendar", "customTime", "later", "state"].includes(this.picker)) {
            if (this.picker === "calendar" && this.snoozeSlots) this.snoozeSlots = false;
            else this.picker = { calendar: "customTime", customTime: "later", later: "state", state: "" }[this.picker];
          }
          else if (this.threadMenu) this.threadMenu = "";
          else if (this.composerPermissions) this.composerPermissions = false;
          else if (this.openModels) closeModels(this);
          else if (this.mode === "folder") this.dismiss();
          else if (this.mode === "activity") this.mode = "inbox";
          else if (["records", "inbox"].includes(this.mode)) this.dismiss();
          else if (this.mode === "github") {
            const g = this.github;
            if (g.review) g.review = null;
            else if (g.assign || g.pick) g.assign = g.pick = false;
            else if (g.scope) g.scope.back(c);
            else this.dismiss();
          } else if (this.mode === "auto") {
            if (this.autoPage === "create") endSchedule(this);
            else if (this.focusJob || this.autoPage !== "list") {
              this.focusJob = null;
              this.autoPage = "list";
            } else this.dismiss();
          } else if (this.mode === "chat" && this.chatExtra) {
            this.chatExtra = false;
            this.inputs.chatAgentSearch.focus();
          } else if (this.mode === "room" && this.editingRemoval)
            this.removingGroup = this.editingRemoval = false;
          else if (["room", "chat"].includes(this.mode)) this.dismiss();
          else if (this.replyPopup) this.replyPopup = "";
          else if (editing) closeEditor(this);
          else return;
        } else if (
          this.mode === "auto" &&
          this.autoPage === "create" &&
          !this.confirm &&
          !this.openModels &&
          ["ctrl-enter", "cmd-enter"].includes(event.keystroke)
        ) {
          commitSchedule(this, c);
        } else if (
          this.mode === "edit" && !this.editorPage && !this.popup && !this.confirm && !this.openModels &&
          ["home", "end"].includes(event.keystroke) && this.editorFocus.is_focused()
        ) {
          this.settingsScroll.scroll_to_item(event.keystroke === "home" ? 0 : this.lastSetting);
        } else if (this.mode === "folder" && !this.confirm && event.keystroke === "enter") {
          submitFolder(this, c);
          c.stop_propagation();
          c.notify();
        } else if (this.mode === "room" && !this.confirm && groupKey(this, event.keystroke, c)) {
          // The group dialog handled this keystroke.
        } else if (
          editing &&
          event.key === "enter" &&
          event.keystroke === editorShortcut().key &&
          !this.confirm &&
          !this.popup &&
          !this.openModels &&
          this.mode !== "templates" &&
          !["import", "package"].includes(this.editorPage)
        ) {
          if (!event.is_held) this.commit(c);
        } else return;
        c.stop_propagation();
        c.notify();
      });
    }
    if (this.confirm) return root;
    if (
      this.threadMenu ||
      this.popup === "project" ||
      (this.openModels === "model" && ["new", "edit"].includes(this.mode)) ||
      this.openModels === "composerModel" ||
      this.showAppearance ||
      this.composerMore ||
      this.composerPermissions ||
      (this.mode === "chat" && !this.chatExtra && ["home", "chat"].includes(this.chat?.kind))
    ) {
      root.child(
        col(0)
          .id("launch-shield")
          .absolute()
          .inset_0()
          .on_mouse_down("left", (_, c) => c.stop_propagation()),
      );
    } else if (this.openModels)
      root.child(
        modal(this, modelPopup(this), () => closeModels(this), this.mode === "edit" && !this.fleet.settings),
      );
    else if (editing) editorLayer(this, root);
    return root;
  }

  content(cx) {
    const t = theme();
    this.terms = this.host.primary
      ? terminals().filter((t) => !t.address?.includes("/"))
      : this.host.machine
        ? terminals()
            .filter((t) => t.address?.startsWith(this.host.machine + "/"))
            .map((t) => ({ ...t, address: t.address.slice(this.host.machine.length + 1), remote: t.address }))
        : [];
    const root = col(0)
      .id(this.key("root"))
      .size_full()
      .text_size(13)
      .bg(t.surface)
      .text_color(t.foreground)
      .on_size_change((size, c) => {
        this.width = size.width;
        this.height = size.height;
        c.notify();
      });
    // spawn starts synchronously. Leave the render phase before consuming
    // a request from the rail or notifying the target pane.
    if (
      !this.fleet.settings &&
      !this.nav &&
      !this.rail &&
      !this.tabs &&
      shared("bots.open") &&
      !this.receiving
    ) {
      this.receiving = true;
      cx.spawn(async (c) => {
        try {
          await c.sleep(0);
          this.receive(c);
        } catch (e) {
          this.error = "画面を開けませんでした。" + String(e);
          c.notify();
        } finally {
          this.receiving = false;
        }
      });
    }
    if (!this.nav && this.ready && this.sidebarReset !== shared(this.key("selectionReset"))) {
      this.sidebarReset = shared(this.key("selectionReset"));
      if (this.sidebarReset) cx.spawn(async (c) => this.reload(c));
    }
    const disconnectedChat = this.offline && this.mode === "home" && !!this.chat;
    if (this.error && this.rail && !disconnectedChat)
      root.child(
        button("reload-error", small(this.error, t.blocked).truncate().tooltip(this.error), (c) => {
          this.error = "";
          this.reload(c);
        }),
      );
    else if (this.error && !disconnectedChat)
      root.child(
        row()
          .p(8)
          .child(small(this.error, t.blocked).flex_1())
          .child(
            button("retry", "再読込", (c) => {
              this.error = "";
              this.reload(c);
            }),
          )
          .child(
            button("clear", "×", () => {
              this.error = "";
            }),
          ),
      );
    if (this.nav?.folderStyle)
      return root.child(
        stylePicker(this, this.folderStyle).flex_1().id("folder-appearance").overflow_y_scrollbar(),
      );
    if (this.nav)
      return root.child(this.nav.add ? newMenu(this) : menu(this, (op, p) => this.rpc.call(op, p)));
    if (this.addToken) receiveNew(this, cx);
    if (this.tabs) root.child(windowBar(this));
    if (this.fleet.panels.length > 1 && !this.rail && !this.fleet.settings) {
      const hosts = row(3).px(8).flex_wrap().child(small("実行先"));
      for (const [n, p] of this.fleet.panels.entries()) {
        if (p.offline || !p.ready) hosts.child(small(p.host.name + (p.offline ? " · 切断" : " · 接続中")));
        else
          hosts.child(
            button(
              "host-" + n,
              p.host.name,
              (c) => this.fleet.activate(p, c),
              p === this ? "selected" : "quiet",
            ),
          );
      }
      root.child(hosts);
    }
    if (this.rail && !this.confirm) {
      const selected = shared(this.key("selected"));
      if (this.data.chats.some((c) => c.id === selected)) this.cid = selected;
      return root.child(sidebar(this, cx));
    }
    const integrated = !!this.tabs || embedded();

    if (this.confirm) {
      const q = this.confirm;
      return root.child(
        col(0)
          .flex_1()
          .bg("#00000065")
          .items_center()
          .justify_center()
          .p(12)
          .child(
            col(18)
              .p(19)
              .rounded(12)
              .bg(t.surface)
              .border_1()
              .border_color(t.border)
              .shadow_lg()
              .w_full()
              .max_w(430)
              .items_center()
              .child(q.renderMessage ? q.renderMessage() : q.message)
              .child(
                row()
                  .child(
                    button("cancel", q.cancel || "戻る", () => {
                      this.confirm = null;
                    }),
                  )
                  .child(
                    button(
                      "yes",
                      q.yes || "実行",
                      (cx) => {
                        this.confirm = null;
                        if (q.save) q.save(cx);
                        else this.request(cx, q.op, q.params);
                      },
                      "primary",
                    ),
                  ),
              ),
          ),
      );
    }
    if (this.fleet.settings && this.offline)
      return root.child(button("settings-back", "Mods 設定に戻る", () => this.dismiss()));
    if (this.mode === "folder") return root.child(folderDialog(this));
    if (this.mode === "room") return root.child(groupDialog(this));
    if (
      this.mode === "chat" &&
      this.chat &&
      (this.chatExtra || this.room || this.chat.kind === "worker" || this.chat.kind === "auto")
    )
      return root.child(newChat(this));
    const connecting = this.mode === "connectors" && !this.offline;
    if (connecting && (this.fleet.settings || this.width < 708 || !this.chat || this.connectors.add))
      return root.child(connectors(this, this.connectors));
    if (this.mode === "github" && !this.offline) return root.child(github(this));
    if (this.mode === "auto") return root.child(automations(this));
    if (this.offline && !this.chat && this.fleet.panels.length > 1 && !integrated)
      return root.child(sidebar(this, cx));
    if (
      ["new", "templates"].includes(this.mode) ||
      (this.mode === "edit" && (this.fleet.settings || !this.chat || this.width < 708))
    )
      return root.child(editor(this));
    if (this.data.features?.bots === false && this.mode !== "auto")
      root.child(
        small("Bots はオフです。新しい依頼は「Mods 設定」で有効にしてから送信してください。", t.blocked).p(8),
      );
    const narrow = this.width < (integrated ? 610 : 780);
    this.narrow = narrow;
    this.right = narrow ? this.width : this.width >= 910 ? 342 : 278;
    if (this.mode === "edit" || connecting) this.right = Math.min(380, Math.floor(this.width * 0.46));
    this.middle = narrow
      ? this.width
      : this.width - (integrated ? 0 : this.width >= 1120 ? 260 : 210) - this.right;
    if (narrow)
      root.child(
        row()
          .p(5)
          .children(
            ["Bots", "会話", "仕事"].map((s, n) =>
              button(
                "tab-" + n,
                s,
                () => {
                  this.panel = n;
                  if (n === 2) this.mode = "home";
                },
                this.panel === n ? "selected" : "quiet",
              ),
            ),
          ),
      );
    const body = h_flex().items_stretch().flex_1().min_h(0);
    if ((!integrated && !narrow) || (narrow && this.panel === 0)) body.child(sidebar(this, cx));
    if (!narrow || this.panel === 1)
      body.child(
        this.mode === "records" && this.chat
          ? records(this)
          : this.mode === "inbox" || this.mode === "activity"
            ? inbox(this)
            : conversation(this),
      );
    if ((!narrow || this.panel === 2) && this.bot && ["home", "chat"].includes(this.mode))
      body.child(work(this));
    if (this.mode === "edit") body.child(rightFrame(this, editor(this, true)));
    if (connecting) body.child(rightFrame(this, connectors(this, this.connectors, true)));
    return root.child(
      this.tabs ? body.id("floating-content").on_mouse_down("left", (_, c) => c.stop_propagation()) : body,
    );
  }
}
