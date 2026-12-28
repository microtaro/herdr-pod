import { View } from "gpui-kit";
import { h_flex, InputState, TextareaState, ScrollHandle } from "gpui-base";
import {
  appHome,
  closeOverlay,
  openOverlay,
  checking,
  hc,
  terminals,
  notify,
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
import { colors, nonce, groupMessageId, GroupTranscripts } from "./model.js";
import { col, row, fill, small, button, theme } from "./ui.js";
import { editor } from "./editor.js";
import { menu, windowBar } from "./selection.js";
import { sidebar, embedded } from "./sidebar.js";
import { inbox, automations, conversation, newChat, lastIndex } from "./conversation.js";
import { work } from "./work.js";
import { github, openGitHub, refreshInbox } from "./github.js";
import { connectors, openConnectors } from "./connectors.js";
import { modSettings, loadSettings } from "./bot-settings.js";
import { migrateDisplay } from "./display.js";
import { records } from "./records.js";

export default class Bots extends View {
  init(_, cx) {
    migrateDisplay(cx);
    const all = executionHosts();
    const fixed = props()?.host;
    this.settings = !!props()?.overlay && !props()?.nav && !props()?.tabs;
    if (this.settings) {
      this.folded = new Set();
      this.shortcut = props()?.shortcut;
      this.section = {github:"github",auto:"automations",new:"bots"}[this.shortcut] || "appearance";
    }
    this.panels = all.filter((h) => !fixed || h.key === fixed).map((h) => new Panel(this, h));
    const last = localStorage.getItem("activeHost");
    this.active = this.panels.find((p) => p.host.key === last) || this.panels[0];
    for (const p of this.panels) p.init(cx);
  }
  switchHost(panel, cx) {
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
    if (id) panel.select(cx, id);
    else {
      panel.restoreItem();
      panel.reload(cx);
    }
    cx.notify();
  }
  close() {
    for (const p of this.panels) p.close();
  }
  render(cx) {
    if (!this.active) return small("このウィンドウのホストは設定から外れました。");
    if (this.settings) return this.active.mode === "settings" ? modSettings(this) : this.active.render(cx);
    const req = shared("bots.open");
    const dest = req?.host && this.panels.find((p) => p.host.key === req.host);
    if (dest && dest.ready && !dest.offline && !this.active.rail && !this.active.nav &&
        !this.active.tabs && req.at + 20000 > Date.now() && req.space === focused()?.space &&
        (!req.pane || req.pane === props()?.pane) && props()?.pane === focused()?.pane) {
      this.switchHost(dest, cx);
    }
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
  get active() { return this.fleet.active === this; }
  key(name) { return "bots." + name + ":" + this.host.key; }
  init(cx) {
    this.nav = props()?.nav;
    if (this.nav) {
      if (!checking()) this.connect(cx);
      return;
    }
    this.tabs = props()?.tabs;
    this.rail = !!props()?.rail;
    this.editorFocus = cx.focus_handle();
    this.healthFocus = cx.focus_handle();
    this.width = 1100;
    this.height = 720;
    this.panel = 1;
    this.mode = "home";
    this.error = "";
    this.days = "weekdays";
    this.jobKind = "normal";
    this.replyMode = "";
    this.projectsFirst = localStorage.getItem("projectsFirst") === "yes";
    this.projectSize = Number(localStorage.getItem("projectSize")) || 0.29;
    this.deps = [];
    this.fold = Object.create(null);
    this.foldItems = Object.create(null);
    this.files = [];
    this.members = [];
    this.answers = {};
    this.prompts = {};
    this.drafts = {};
    this.transcripts = new GroupTranscripts();
    /** @type {Record<string, import("gpui-base").InputState | import("gpui-base").TextareaState>} */
    this.inputs = {};
    this.archive = null;
    this.seq = 0;
    this.scroll = ScrollHandle.new();
    this.navScroll = ScrollHandle.new();
    this.settingsScroll = ScrollHandle.new();
    this.data = { bots: [], chats: [], items: [], questions: [], jobs: [], rooms: [] };
    const labels = {
      name: "名前",
      role: "このボットの役割と実行内容",
      memory: "共有する長期記憶",
      model: "モデル ID を手入力",
      folder: "一覧のフォルダー名",
      project: "プロジェクトの絶対パス（任意）",
      template: "テンプレートを検索",
      message: "メッセージを送信",
      title: "名前",
      task: "仕事の名前",
      goal: "完了の条件",
      filter: "仕事を検索",
      folderName: "フォルダー名",
      source: "取り込み元の絶対パス",
      sharePurpose: "このボットの用途（200文字まで）",
      shareNote: "受け取る人への使い方（任意）",
      find: "検索",
      note: "コメントを追加",
      reason: "理由（待機中は必須）",
      worker: "Worker の名前",
      spec: "作業内容",
      job: "オートメーションの名前",
      prompt: "ボットへの依頼",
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
      toolConfig: "接続の設定（JSON）",
      connectorSearch: "連携先を検索",
      ghRepo: "owner/repo",
      ghUser: "GitHub のユーザー名",
      ghHandle: "呼び名（例 mina）",
      ghLink: "https://github.com/owner/repo/issues/123",
      ghNote: "ボットへのメモ（任意）",
      ghReply: "GitHub に投稿する返信",
      linkName: "資料名",
      linkPath: "HTTPS または絶対パス",
    };
    for (const [k, placeholder] of Object.entries(labels)) {
      const type = [
        "role",
        "memory",
        "message",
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
        "tools",
        "description",
      ].includes(k)
        ? TextareaState
        : InputState;
      const input = type.new({ placeholder, value: k === "at" ? "09:00" : "" });
      if (["template", "find", "filter", "model", "chatModel", "workerModel", "connectorSearch"].includes(k))
        input.on("change", (_, c) => c.notify());
      if (k === "message")
        input.on("submit", (event, c) => {
          if (!event.shift && this.mode === "home" && this.chat && !this.confirm) this.send(c);
        });
      this.inputs[k] = input;
    }
    if (checking()) {
      this.edit(null);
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
    this.cid = this.tabs?.[0]?.chat || shared(this.key("selected")) || localStorage.getItem(this.key("selected")) || (this.host.primary && localStorage.getItem("selected"));
    this.reload(cx);
    cx.timer.every(20000, (c) => {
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
      (github || this.data.bots.some((b) => b.auto_tidy && !b.paused && !b.archived) ||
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
    this.rpc = openRuntime(cx, (c, revision) => {
      if (this.nav || (revision !== null && revision === this.data.revision && !this.offline)) return;
      if (this.error === this.disconnectError) this.error = "";
      if (revision === null) {
        if (!this.fleet.settings) this.showRecovery(c);
        if (this.dock) this.watchWorkers(c);
      }
      this.reload(c, revision !== null);
    }, (c, error) => {
      this.workerUpdates?.close();
      this.workerUpdates = null;
      this.offline = true;
      this.disconnectError = "Bots に再接続します。" + String(error);
      this.error = this.disconnectError;
      c.notify();
    }, this.host);
  }

  watchWorkers(cx) {
    this.workerUpdates?.close();
    this.workerUpdates = null;
    if (!this.dock || !this.chat || !this.rpc) return;
    const parent = this.chat.parent || this.cid;
    cx.spawn(async (c) => {
      if (!this.dock || !this.chat || (this.chat.parent || this.cid) !== parent || this.workerUpdates) return;
      const updates = new WorkerSubscriptions(this.rpc, parent, () => c.notify(), (e) => {
        this.error = String(e);
        c.notify();
      });
      this.workerUpdates = updates;
      await updates.start();
    });
  }

  close() {
    this.workerUpdates?.close();
    this.rpc?.close();
  }

  reload(cx, changed = false) {
    if (this.fleet.settings) return loadSettings(this, cx);
    // Render the first result during a stream, then fetch the latest revision once.
    // A change of chat, item or page must still bypass the previous request.
    const compact = this.rail || !this.active;
    const key = JSON.stringify([compact, this.cid, this.item, this.page, this.mode, this.book, this.activityPage]);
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
        const since = changed && this.loadedKey === key && (this.rail || this.mode === "home")
          ? this.data.revision : undefined;
        const update = await this.rpc.call("snapshot", {
          since,
          chat: compact ? undefined : this.cid,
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
        data.separateCore = !this.host.primary && !this.host.machine;
        this.offline = false;
        if (this.fleet.panels.length > 1) {
          const cache = remember(data);
          if (cache !== this.lastCache) {
            this.lastCache = cache;
            this.savedRows = kept(cache);
            try { localStorage.setItem(this.cacheKey, cache); } catch {}
          }
        }
        if (!this.active) {
          this.ready = true;
          c.notify();
          return;
        }
        if (data.features?.github !== false && this.mode === "github" && this.github?.page === "inbox") refreshInbox(this, c);
        if (update.changedRooms && !update.messages) {
          // The rail still needs to repaint unread counts for other rooms.
          c.notify();
          return;
        }
        if (!this.rail && !this.chat?.closed && !this.reloadPending)
          this.transcripts.remember(data, this.room, this.page);
        this.armSchedule(c);
        if (data.choices) this.agentOptions = data.choices.agents;
        if (this.mode === "new" && this.chooseDefault && data.choices) {
          this.agent = data.choices.defaultAgent || this.agent;
          this.chooseDefault = false;
        }
        for (const id of Object.keys(this.prompts))
          if (!data.approvals.some((a) => a.id === id)) {
            for (const input of this.prompts[id]) input.release();
            delete this.prompts[id];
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
            if (this.rail) {
              this.cid = home.id;
              this.ready = true;
              c.notify();
              return;
            }
            this.select(c, home.id);
            return;
          }
          this.cid = null;
          if (!this.ready && !data.bots.length && !this.rail) this.edit(null);
        }
        if (!this.ready && this.restoreItem()) {
          this.reload(c);
          return;
        }
        if (!this.tabs && this.ready && (this.rail || !embedded())) {
          for (const req of data.approvals.filter((a) => !old.approvals?.some((r) => r.id === a.id))) {
            const chat = data.chats.find((c) => c.id === req.chat);
            const bot = data.bots.find((b) => b.id === chat?.bot);
            if (bot && !bot.muted && !data.rooms.some((r) => r.id === chat?.room && r.muted))
              notify({ title: bot.name + "  ·  操作の許可", body: chat.title, level: "info" });
          }
          const notified = new Set();
          for (const q of data.questions.filter((q) => !old.questions.some((prev) => prev.id === q.id))) {
            if (notified.has(q.item)) continue;
            notified.add(q.item);
            const x = data.items.find((item) => item.id === q.item);
            const bot = data.bots.find((b) => b.id === x?.bot);
            if (
              bot &&
              !bot.muted &&
              !data.rooms.some((r) => r.id === data.chats.find((c) => c.id === x.chat)?.room && r.muted)
            )
              notify({ title: bot.name + "  ·  対応が必要", body: q.label || q.prompt, level: "info" });
          }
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
              ch.seen < last.id,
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
        if (
          data.messages?.length &&
          (!was ||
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
    if (this.busy) return;
    this.busy = true;
    this.error = "";
    cx.spawn(async (c) => {
      try {
        const r = await this.rpc.call(op, params);
        if (r.errors?.length) this.error = "記録済み・配送を確認してください。" + r.errors.join("\n");
        if (after) after(r, c);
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
            this.mode = "home";
            this.item = null;
            this.options = false;
            this.page = 0;
            if (result.backup) this.savedBackup = result.backup;
          }),
      };
    });
  }
  confirmAction(cx, op, params, message) {
    this.confirm = { op, params, message };
  }

  openPanel(mode, id = this.cid, before = 0) {
    const space = spaces().find((s) => s.active);
    if (!space) {
      if (this.rail && ["github", "auto", "new"].includes(mode)) {
        openOverlay({ kind:"dialog", mod:"bots", width:760, height:620,
          props:{host:this.host.key, shortcut:mode} });
        return;
      }
      this.error = "先に Herdr のプロジェクトを開いてください。";
      return;
    }
    const target = panes().find((p) => p.mod === "bots" && space.tabs.some((t) => t.id === p.tab));
    this.health = null;
    this.menu = false;
    if (id) this.cid = id;
    setShared("bots.open", { host: this.host.key, mode, id, before, at: Date.now(), space: space.id, pane: target?.pane });
    if (target) run("tab.select", { id: target.tab });
    else run("tab.new", { name: "Bots", mod: "bots" });
    if (this.fleet.settings) closeOverlay(String(props().overlay));
  }
  receive(cx) {
    const req =
      /** @type {{at:number,mode:string,host?:string,id?:string,pane?:string,space:string,before?:number}|null} */ (
        shared("bots.open")
      );
    if (!this.ready || !req || (req.host && req.host !== this.host.key) || req.at === this.handled || Date.now() - req.at > 20000) return;
    const focus = focused();
    if (!focus || focus.space !== req.space || (req.pane && req.pane !== focus.pane)) return;
    if (props()?.pane && focus.pane !== props().pane) return;
    if (!panes().some((p) => p.pane === focus.pane && p.mod === "bots")) return;
    this.handled = req.at;
    localStorage.setItem("activeHost", this.host.key);
    const c = cx;
    setShared("bots.open", null);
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
    } else if (req.mode === "new") {
      this.edit(null);
      this.reload(c);
    } else if (req.mode === "records" && req.id) this.openRecords(c, "memory");
    else if (req.mode !== "home") {
      this.mode = req.mode;
      this.panel = 1;
      this.roomAction = "";
      this.replyMode = "";
      this.members = [];
      this.inputs.title.set_value("");
      this.inputs.folder.set_value("");
    }
    c.notify();
  }
  select(cx, id, item = null) {
    if (this.rail || this.fleet.settings) return this.openPanel("home", id);
    this.confirm = null;
    this.book = null;
    this.activityPage = null;
    this.setRecipients([]);
    this.manualReply = false;
    if (shared(this.key("unread")) === id) setShared(this.key("unread"), null);
    if (!this.tabs && shared(this.key("selected")) !== id) setShared(this.key("selected"), id);
    const i = this.inputs;
    if (this.cid) this.drafts[this.cid] = { body: i.message.value(), files: this.files };
    this.cid = id;
    this.roomAction = "";
    this.moveRoom = false;
    this.renaming = false;
    this.nextAgent = "";
    this.openModels = null;
    this.takeFolder = "";
    this.takeSpace = "";
    this.takeFrom = null;
    this.confirmTransfer = false;
    this.takeHome = false;
    this.lookBot = null;
    this.inputs.takeover.set_value("");
    this.inputs.chatModel.set_value("");
    this.editJob = null;
    this.jobChat = null;
    this.pickJobChat = false;
    this.jobKind = "normal";
    this.jobItem = null;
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
    this.picker = "";
    this.moveRoom = false;
    this.mode = "home";
    if (item) this.rememberItem(item);
    else this.restoreItem();
    this.panel = 1;
    this.page = 0;
    this.members = [];
    this.targetRevision = null;
    this.files = this.drafts[id]?.files || [];
    i.message.set_value(this.drafts[id]?.body || "");
    for (const key of ["filter", "note", "task", "goal", "spec", "worker", "reason"]) i[key].set_value("");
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
    const belongs = target && (this.room
      ? this.data.chats.some((c) => c.room === this.room.id && c.id === target.chat)
      : target.bot === this.bot.id);
    if (!belongs) {
      this.rememberItem(null);
      return false;
    }
    this.item = id;
    return true;
  }

  detail(cx, id) {
    this.rememberItem(id);
    this.item = id;
    this.workerAgent = "";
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
    for (const key of ["note", "spec", "worker", "reason"]) this.inputs[key].set_value("");
    this.reload(cx);
  }

  edit(profile) {
    this.settingsScroll.scroll_to_item(0);
    this.template = null;
    this.profile = profile;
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
    this.face = profile?.face || "A1";
    this.outfit = profile?.outfit || "";
    this.color = profile?.color || colors[0];
    this.agent = profile?.agent || this.data?.choices?.defaultAgent || "codex";
    this.chooseDefault = !profile;
    this.showAllAgents = false;
    this.delegate = !!profile?.delegate;
    this.effort = profile?.effort || "";
    this.permission = profile?.permission || "standard";
    this.follow = profile?.follow || "queue";
    this.inputs.idle.set_value(String(profile?.idle ?? 30));
    this.inputs.tools.set_value(profile?.tools || "{}");
    this.mode = profile ? "edit" : "new";
    this.more = !!profile;
    this.looks = false;
    this.menu = false;
    this.panel = 1;
    for (const k of ["name", "role", "memory", "project", "model", "folder", "template"])
      this.inputs[k].set_value(profile?.[k] || "");
  }

  loadEditor(cx) {
    const cid = this.cid;
    this.request(cx, "profile", { bot: this.bot.id, toolSummary: true }, (p) => {
      if (this.cid === cid) this.edit(p);
    });
  }
  dismiss() {
    if (this.fleet.settings && this.fleet.shortcut) {
      closeOverlay(String(props().overlay));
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
    const p = this.profile;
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
      model: this.inputs.model.value().trim(),
      emoji: this.emoji,
      face: this.face,
      outfit: this.outfit,
      portrait: this.portrait,
      greet: !p && this.greet,
      color: this.color,
      agent: this.agent,
      delegate: this.delegate,
      effort: ["codex", "claude"].includes(this.agent) ? this.effort : "",
      permission: this.permission === "ask" && this.agent !== "codex" ? "standard" : this.permission,
      follow: this.follow,
      idle: Number(this.inputs.idle.value()),
      tools: p ? undefined : this.inputs.tools.value() || "{}",
    };
    for (const k of ["name", "role", "memory", "project", "folder"]) data[k] = this.inputs[k].value();
    if (!Number.isInteger(data.idle) || data.idle < 0 || data.idle > 1440) {
      this.error = "接続の保持時間は0～1440分で入力してください。";
      return;
    }
    const save = (c) => this.request(c, "bot.save", data, (r, a) => {
      if (this.fleet.settings) this.dismiss();
      else this.select(a, p ? this.cid : r.chat);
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
    } else if (p && (p.agent !== data.agent || p.model !== data.model)) {
      this.confirm = {
        message:
          "ホームの Agent と新規会話の既定値を変更します。新しいセッションに直近の発言を引き継ぎますか？",
        save,
      };
    } else save(cx);
  }

  send(cx) {
    const room = this.room,
      id = this.cid,
      raw = this.inputs.message.value();
    const body = [raw, ...this.files.map((f) => "添付ファイル  " + f)].filter(Boolean).join("\n");
    if (!body.trim()) return;
    const p = {
      body,
      nonce: room ? groupMessageId() : nonce(),
      chat: id,
      room: room?.id,
      revision: room ? (this.targetRevision ?? room.revision) : undefined,
      members: this.members,
      attachments: this.files,
      steer: this.bot?.follow === "steer",
    };
    this.request(cx, room ? "room.post" : "chat.send", p, () => {
      if (this.cid === id) {
        if (this.inputs.message.value() === raw) this.inputs.message.set_value("");
        this.page = 0;
        this.toEnd = true;
        this.files = [];
        this.members = [];
        this.targetRevision = null;
      } else if (this.drafts[id]?.body === raw) delete this.drafts[id];
    });
  }

  render(cx) {
    const t = theme();
    this.terms = this.host.primary ? terminals().filter((t) => !t.address?.includes("/")) :
      this.host.machine ? terminals().filter((t) => t.address?.startsWith(this.host.machine + "/"))
        .map((t) => ({ ...t, address: t.address.slice(this.host.machine.length + 1), remote: t.address })) : [];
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
    if (!this.fleet.settings && !this.nav && !this.rail && !this.tabs && this.ready && shared("bots.open") && !this.receiving) {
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
    if (this.error && this.rail)
      root.child(
        button("reload-error", small(this.error, t.blocked).truncate().tooltip(this.error), (c) => {
          this.error = "";
          this.reload(c);
        }),
      );
    else if (this.error)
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
    if (this.nav) return root.child(menu(this, (op, p) => this.rpc.call(op, p)));
    if (this.tabs) root.child(windowBar(this));
    if (this.fleet.panels.length > 1 && !this.rail && !this.fleet.settings) {
      const hosts = row(3).px(8).flex_wrap().child(small("実行先"));
      for (const [n, p] of this.fleet.panels.entries()) {
        if (p.offline || !p.ready) hosts.child(small(p.host.name + (p.offline ? " · 切断" : " · 接続中")));
        else hosts.child(button("host-" + n, p.host.name, (c) => this.fleet.activate(p, c),
          p === this ? "selected" : "quiet"));
      }
      root.child(hosts);
    }
    if (this.rail && !this.confirm) {
      const selected = shared(this.key("selected"));
      if (this.data.chats.some((c) => c.id === selected)) this.cid = selected;
      return root.child(sidebar(this));
    }
    const integrated = !!this.tabs || embedded();

    if (this.confirm) {
      const q = this.confirm;
      return root.child(
        col(18)
          .flex_1()
          .items_center()
          .justify_center()
          .child(q.message)
          .child(
            row()
              .child(
                button("cancel", "戻る", () => {
                  this.confirm = null;
                }),
              )
              .child(
                button(
                  "yes",
                  "実行",
                  (cx) => {
                    this.confirm = null;
                    if (q.save) q.save(cx);
                    else this.request(cx, q.op, q.params);
                  },
                  "primary",
                ),
              ),
          ),
      );
    }
    if (this.fleet.settings && this.offline)
      return root.child(button("settings-back", "Mods 設定に戻る", () => this.dismiss()));
    if (this.mode === "connectors" && !this.offline) return root.child(connectors(this, this.connectors));
    if (this.mode === "github" && !this.offline) return root.child(github(this));
    if (this.fleet.settings && this.mode === "auto") return root.child(automations(this));
    if (this.offline && this.fleet.panels.length > 1) return root.child(sidebar(this));
    if (["edit", "new", "templates"].includes(this.mode)) return root.child(editor(this));
    if (this.data.features?.bots === false && this.mode !== "auto")
      root.child(small("Bots はオフです。新しい依頼は「Mods 設定」で有効にしてから送信してください。", t.blocked).p(8));
    const narrow = this.width < (integrated ? 610 : 780);
    this.right = narrow ? this.width : this.width >= 1120 ? 340 : 280;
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
    if ((!integrated && !narrow) || (narrow && this.panel === 0)) body.child(sidebar(this));
    if (!narrow || this.panel === 1)
      body.child(
        this.mode === "records" && this.chat
          ? records(this)
          : this.mode === "inbox" || this.mode === "activity"
            ? inbox(this)
            : this.mode === "auto"
              ? automations(this)
              : ["chat", "room"].includes(this.mode)
                ? newChat(this)
                : conversation(this),
      );
    if ((!narrow || this.panel === 2) && this.bot && this.mode === "home") body.child(work(this));
    return root.child(
      this.tabs ? body.id("floating-content").on_mouse_down("left", (_, c) => c.stop_propagation()) : body,
    );
  }
}
