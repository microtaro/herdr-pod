import { denial, ownerScope } from "./restart.js";
import { watchOffers } from "./offer-card.js";
import { route as offerRoute, valid as offerValid, transferOffer, saveOffer } from "./offer-state.js";
import { afterComposition, composing } from "./compose-edit.js";
import { goalError, goalObjective } from "./chat-goal.js";
import { selectedMode, composerMode, modeCommand, modeError, changeMode, prepareModeChange } from "./chat-mode.js";
import { initReader, watchReader, closeReader, receiveRows, readerKey, openFind } from "./transcript-reader.js";
import { refreshQueueFocus } from "./queue-view.js";
import { closeEdit, finishQueue, beginSubmission, queueAgent, queueFor } from "./queue-model.js";
import { changeCompose, newCompose, publishDraft, watchComposer, nativeSubmit, bindComposer, cancelQueue } from "./composer-input.js";
import { references, bytes, primary, selection } from "./compose-model.js";
import { cancelTransfers, route as uploadRoute, waitForTransfers } from "./chat-upload.js";
import { acceptFiles, attachmentReason, longInsertion } from "./compose-files.js";
import { pasteClipboard, convertChatFiles } from "./clipboard.js";
import { wireTime, timeKey } from "./automation-time.js";
import { historyKey, refreshHistory } from "./automation-history.js";
import { armSchedule, runScheduled } from "./automation-clock.js";
import { appendHere, refreshCard, stillHere } from "./automation-actions.js";
import { folderColor } from "./folders.js";
import { taskView, openTask } from "./start-task-view.js";
import { admissionDialog } from "./project-admission.js";
import { leaveProject } from "./projects.js";
import { transferDialog, resumeTransfer } from "./project-transfer.js";
import { environmentKey } from "./project-environment.js";
import { canCreate, createProfile, creationFields, cycleFace, discoverImports, enteredHome, importNameChanged, openTemplates, paletteTemplate, profileOrigin,
  sameEditor, sourceName, templateKey, unsentBotDraft } from "./profile.js";
import { changeControl, finishName, flushPicture, queuePicture, pausePrompt } from "./setting-changes.js";
import { refreshForkChoices } from "./fork-choice.js";
import { prepareImport } from "./editor-files.js";
import { withReply, audienceForDraft, groupPostFields, addressedQuestion } from "./reply.js";
import { cancelConfirmation, confirmationKey } from "./confirmation.js";
import { ChatDrafts, draftKey } from "./chat-draft.js";
import { composerReceivesText, individualSendOrigin, composerSwitchError, sideQuestion, submitChatDraft } from "./transcript-actions.js";
import { openedRange, remember as saveOpenItem, remembered, panelKey, itemRows, visibleItems,
  itemQuery, itemReadTarget, sameItemRead } from "./item-list.js";
import { resetItems, openItem } from "./item-actions.js";
import { refreshPosts } from "./item-outbox.js";
import { restoreHeld } from "./item-reply.js";
import { changeNote } from "./item-references.js";
import { openComment, submitComment, pasteItem } from "./item-comment.js";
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
import { notifications, lanNotice, lanContact, questionTarget } from "./notifications.js";
import { openLan } from "./lan.js";
import { automations } from "./automations.js";
import { endSchedule, commitSchedule } from "./automation-editor.js";
import { rightFrame } from "./panel-tabs.js";
import { chatTabKey, chatTabCommand } from "./chat-tabs.js";
import { clearChatSearch, panelClosed, chatScope, replacementHome, orderedTabs } from "./chat-list.js";
import { configuredHosts } from "./fleet.js";
import { loadHostChoices, hostPinned, refreshOnReturn } from "./host-creation.js";
import { distroChanged } from "./server-admission.js";
import { refreshMachines, receiveServer } from "./servers.js";
import { groupAvailable, groupOrigin, groupWindowScope, reconcileRegisteredGroupPicks, remoteKey } from "./remote-members.js";
import { groupDialog, groupKey, groupMembers } from "./groups.js";
import { discardGroupImages, postGroupImages, groupImageProblem, confirmGroupOpen, retryGroupOpen } from "./group-write.js";
import { finishThreadRename } from "./thread-tabs.js";
import { groupHomeChat } from "./group-pick.js";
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
import { clearSnapshotRetry, scheduleSnapshot, snapshotTarget } from "./snapshot-retry.js";
import { WorkerSubscriptions } from "./rpc.js";
import { colors, faces, nonce, groupMessageId, GroupTranscripts, readBoundGroupReplies, groupTranscriptPage,
  joinGroupTranscript, warningText, watchRequests, sameMailView, showConversationPanel, syncPostFocus } from "./model.js";
import { col, row, fill, small, button, theme } from "./ui.js";
import { editor, editorLayer, editorChanges, editorGuard, editorShortcut, startEditor, closeEditor, openTidyReview } from "./editor.js";
import { page, popup, modal } from "./editor-parts.js";
import { closeModels, modelPopup, discover } from "./model-picker.js";
import { permissionRows, followCreation, moveCreation } from "./launch-options.js";
import { updateFolderPins, menu, windowBar } from "./selection.js";
import { syncWorkIntro } from "./work-intro.js";
import { sidebar, embedded, receiveSidebarEffects, sidebarCommand, sidebarFrontKey, sidebarIntent, sidebarOpenEffect, sidebarOpened } from "./sidebar.js";
import { SidebarPicker } from "./sidebar-picker.js";
import { pendingWindowChat, revealWindowState, windowChatScope, windowCreatedChat, windowOriginMatches, windowViewAvailable } from "./sidebar-reveal.js";
import { openNewMenu, receiveNew, newMenu } from "./sidebar-menu.js";
import { hiddenHosts, initOptions } from "./sidebar-options.js";
import { inbox, conversation, newChat, lastIndex, revealPost } from "./conversation.js";
import { answerRevision, displayedAnswers } from "./room-timeline.js";
import { GroupAnswers, GroupTurnDetails, groupTurnScope } from "./group-turn-state.js";
import { work } from "./work.js";
import { searchPeople } from "./ask-people.js";
import { github, openGitHub, refreshInbox, resumeGitHub, githubPill } from "./github.js";
import { connectors, openConnectors } from "./connectors.js";
import { modSettings, loadSettings } from "./bot-settings.js";
import { runSearch, clearPage } from "./session-browser.js";
import { migrateDisplay } from "./display.js";
import { records } from "./records.js";
import { loadDocument, renderDocument, watchNotes, saveSoul, noteChanged, leaveNotes } from "./note-tab.js";
import { submitFact, memoryEscape } from "./editor-memory.js";
import { noteAction, saveFocus, saveOnClose } from "./note-edits.js";
import {
  acknowledgeSidebarWindow, botDestination, setSidebarChatFold, sidebarFloatTarget, sidebarFoldEntries,
  sidebarFrontChat, sidebarHeldChat, sidebarKey, sidebarParentDestination, sidebarRequestCurrent,
  sidebarScope, sidebarVisitAllowed, sidebarVisitKey, sidebarWindowProbe, sidebarWindowProbeCurrent,
  sidebarWindowsInProbe, windowDestinations,
} from "./sidebar-nav.js";

const sidebarFloat = "bots.sidebarFloat";
const sidebarHeld = "bots.sidebarHeld";
const sidebarChatFolds = "bots.sidebarChatFolds";

export default class Bots extends View {
  init(_, cx) {
    if (props()?.sidebarPicker) {
      this.sidebarPicker = new SidebarPicker(props().sidebarPicker, props().overlay, cx);
      return;
    }
    this.sidebarOwner = nonce();
    this.pane = props()?.pane;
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
      if (!checking()) {
        bindComposer(cx);
        if(all[0]?.windows)cx.bind_keys([{keystroke:"ctrl-v",action:"pod_paste",context:"PodClipboard"}]);
      }
      cx.bind_keys(chatShortcuts.map(([chord, action]) => ({
        keystroke:window()?.platform==="macos"?chord.replace("ctrl-","cmd-"):chord, action, context:"PodChat"
      })));
    }
    if (this.settings) {
      this.folded = new Set();
      this.selectMachine = props()?.selectMachine;
      this.serverMenu = !!props()?.addServer && !this.selectMachine;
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
      cx.spawn(async (c) => {
        while (!local.closed) {
          const command = await nextCommand();
          if (command === "find-chat" && !local.closed && this.pane && focused()?.pane===this.pane &&
              this.active?.ready && !this.active.rail && !this.active.confirm && !this.active.room &&
              this.active.mode==="home" && this.active.groupTranscriptVisible()) {
            openFind(this.active,c);
            continue;
          }
          if (command === "start-task" && !local.closed && !this.active?.rail && this.pane &&
              focused()?.pane === this.pane && this.active?.ready && this.active.mode === "home" &&
              !this.active.confirm && !this.active.tabs && this.active.data.features?.bots !== false) {
            this.active.switchChat(c, () => openTask(this.active));
            c.notify();
            continue;
          }
          if (!local.closed && !this.active?.rail && this.pane && focused()?.pane === this.pane &&
              chatTabCommand(this.active, command, c)) continue;
          if (!local.closed && command.startsWith("sidebar-")) sidebarCommand(this.active, command, c);
          if (command.startsWith("template-")) {
            const v = this.active, templateId = paletteTemplate(command);
            if (!templateId || !v || v.closed || v.offline || !v.ready || v.tabs || v.confirm ||
                v.data.features?.bots === false || !profileOrigin(v) ||
                !v.rail && (embedded() || focused()?.pane !== this.pane)) continue;
            if (v.rail) v.openPanel("templates", null, 0, null, null, templateId);
            else v.switchChat(c, (ctx) => v.createFrom("templates", ctx, templateId));
            c.notify();
            continue;
          }
          if (!local.closed && command.startsWith("question-") && !this.settings && !this.active?.tabs) {
            const targets=this.panels.filter(v=>!v.closed && v.ready && !v.offline && profileOrigin(v) &&
              questionTarget(v.data,command,v.host.key,shared("bots.questionRoutes")||{}));
            if (targets.length!==1) continue;
            const v=targets[0], {chat}=questionTarget(v.data,command,v.host.key,shared("bots.questionRoutes")||{});
            const prev=shared("bots.questionOpen");
            if (prev?.command===command && Date.now()-prev.at<500) continue;
            setShared("bots.questionOpen",{command,at:Date.now()});
            v.openPanel("home",chat.id,0,null,null,null,null,command);
            c.notify();
            continue;
          }
          const peer = lanContact(command);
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
    const previousHostBindings = previous.map((panel) => ({ ...panel.host }));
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
    for (const old of previous) {
      if (!this.panels.includes(old)) old.close();
      else if (old.mode === "room" && old.groupPickOrigins)
        old.members = reconcileRegisteredGroupPicks(old.members, old.groupPickOrigins, previousHostBindings, rows);
    }
    const requested = this.panels.find((p) => p.host.key === this.waitingHost);
    this.waitingHost = null;
    if (requested || !this.panels.includes(this.active)) this.active = requested || this.panels[0];
    for (const p of added) p.init(cx);
  }
  switchHost(panel, cx) {
    this.waitingHost = null;
    const prev = this.active;
    if (prev !== panel) {
      if (prev.editQueue) closeEdit(prev,true);
      cancelTransfers(prev.compose);
      prev.drafts?.flush();
      prev.groupEarlier = null;
      prev.groupTurns.cancelPending();
      prev.workerUpdates?.close();
      prev.workerUpdates = null;
      panel.width = prev.width;
      panel.height = prev.height;
      panel.inputs.find.set_value(prev.inputs.find.value());
      panel.findOpen = prev.findOpen;
      panel.botsFolded = prev.botsFolded;
      panel.projectsFolded = prev.projectsFolded;
      this.active = panel;
      localStorage.setItem("activeHost", panel.host.key);
      if (panel.dock) panel.watchWorkers(cx);
    }
  }
  activate(panel, cx, id = null) {
    if (!panel || panel.offline || !panel.ready) return;
    if (this.active.roomSaving || this.active.bindingGroup) return;
    this.active.cancelSidebarOpen();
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
    if (this.sidebarPicker) return this.sidebarPicker.close();
    this.chatTabsSignature = null;
    const visible = { ...shared("bots.visibleChatTabs") };
    delete visible[this.sidebarOwner];
    setShared("bots.visibleChatTabs",visible);
    if (this.pane && shared(sidebarFrontKey(this.pane))?.owner === this.sidebarOwner)
      setShared(sidebarFrontKey(this.pane), null);
    const draft = this.panels.some((p) => p.drafts?.key || p.comments?.key);
    await Promise.all(this.panels.filter((p) => p.mode === "edit")
      .map((p) => saveOnClose(p, noteChanged).catch(() => {})));
    await Promise.all(this.panels.map(finishQueue));
    for (const p of this.panels) p.close();
    if (draft) await localStorage.flush();
  }
  render(cx) {
    if (this.sidebarPicker) return this.sidebarPicker.render();
    for (const panel of this.panels) panel.snapshotRetry?.resume(cx);
    if (!checking() && !this.fixed && this.panels[0]?.ready) {
      const key = JSON.stringify(machines().map((m) => m.name).filter(Boolean).sort());
      if (this.machineNames !== key && !this.refreshing && !this.savingServer) {
        this.machineNames = key;
        if (this.machines || this.panels[0].data.servers?.length) refreshMachines(this, cx);
      }
    }
    if (!this.active) return small("このウィンドウのホストは設定から外れました。");
    const requiredHost = props()?.requiredHost;
    if (requiredHost && this.active.host.key !== requiredHost)
      return small(this.waitingHost ? "実行先に接続しています。" : "このウィンドウのホストは設定から外れました。");
    const origin = props()?.origin;
    if (origin && this.active.ready &&
        (origin.expectedEnvironment && origin.expectedEnvironment !== this.active.data.environmentId ||
         origin.expectedRoot && origin.expectedRoot !== this.active.data.root))
      return small("保存先が変更されました。もう一度開いてください。");
    // The sidebar has its own view. Follow an explicit choice once, without
    // opening a tab or replacing a deliberately hidden host on the next repaint.
    if (this.active.rail && !this.fixed) {
      const request = shared("bots.railHost");
      if (request?.change && request.change !== this.railChange) {
        const panel = this.panels.find((p) => p.host.key === request.key);
        if (panel?.ready || !panel || panel.offline) {
          this.railChange = request.change;
          if (panel?.ready && panel !== this.active && !panel.offline && !hiddenHosts(this.active).has(request.key)) {
            panel.inputs.find.set_value(this.active.inputs.find.value());
            panel.findOpen = this.active.findOpen;
            panel.botsFolded = this.active.botsFolded;
            this.active = panel;
          }
        }
      }
    }
    if (this.settings) return this.active.mode === "settings" ? modSettings(this) : this.active.render(cx);
    if (this.pane && !this.active.rail && !this.active.nav && !this.active.document && !checking()) {
      const key = sidebarFrontKey(this.pane);
      const pane = panes().find((entry) => entry.pane === this.pane);
      const focus = focused();
      if (pane && pane.tab === focus?.tab) {
        const next = { owner: this.sidebarOwner, tab: pane.tab, space: focus.space, chat: this.active.sidebarFront() };
        const signature = JSON.stringify(next);
        if (signature !== this.sidebarFrontSignature) {
          this.sidebarFrontSignature = signature;
          cx.spawn(async (c) => {
            await c.sleep(0);
            if (!this.active?.closed && this.sidebarFrontSignature === signature && focused()?.tab === next.tab)
              setShared(key, next);
          });
        }
      }
    }
    if (this.sidebarList) this.sidebarList.viewport = null;
    const panel = this.active;
    if (!checking() && !panel.rail && !panel.nav && !panel.document) {
      const scope = panel.mode === "home" && !panel.offline && chatScope(panel);
      const record = scope ? { scope, tabs:orderedTabs(panel).map((t) => t.id) } : null;
      const signature = JSON.stringify(record);
      if (this.chatTabsSignature !== signature) {
        this.chatTabsSignature = signature;
        cx.spawn(async (c) => {
          await c.sleep(0);
          if (this.chatTabsSignature !== signature || panel.closed) return;
          const windows = { ...shared("bots.visibleChatTabs") };
          if (record) windows[this.sidebarOwner] = record;
          else delete windows[this.sidebarOwner];
          setShared("bots.visibleChatTabs",windows);
        });
      }
    }
    if (!this.fixed && !this.active.tabs && !this.active.nav && !this.active.document &&
        (this.active.rail || !embedded())) syncWorkIntro(this, cx);
    const content = this.active.render(cx);
    if (!this.active.document) receiveSidebarEffects(this.active, cx);
    return content;
  }
}

// A separate controller keeps form inputs, window actions and pending responses
// attached to the host that issued them, even across asynchronous switches.
class Panel {
  constructor(fleet, host) {
    this.fleet = fleet;
    this.host = host;
    this.cacheKey = this.key("sidebarRoster");
    this.savedRows = kept(localStorage.getItem("roster:" + host.key));
    this.savedEnvironment = host.environmentId;
    this.readSidebarRoster();
  }
  readSidebarRoster() {
    const saved = shared(this.cacheKey);
    if (saved && (!this.host.environmentId || saved.environmentId === this.host.environmentId)) {
      this.savedRows = kept(saved.rows);
      this.savedEnvironment = saved.environmentId;
    }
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
    this.sideFocus = this.tabs ? props()?.sideFocus : null;
    this.groupOpenOrigin = this.tabs ? props()?.groupOpenOrigin : null;
    if (this.tabs && !checking()) {
      this.windowKey = nonce();
      this.windowOrigin = props()?.origin || this.groupOpenOrigin?.origin || this.legacyWindowOrigin(props()?.binding);
    }
    this.rail = !!props()?.rail;
    this.editorFocus = cx.focus_handle();
    this.connectorBackFocus = cx.focus_handle();
    this.connectorRowFocus = cx.focus_handle();
    this.confirmFocus = cx.focus_handle();
    this.scheduleFocus = cx.focus_handle();
    this.jobRowFocus = Array.from({length:8},()=>cx.focus_handle());
    this.scheduleScroll = ScrollHandle.new();
    this.workerDockFocus = cx.focus_handle();
    this.replySourceFocus = cx.focus_handle();
    this.postFocus = new Map();
    this.snoozeFocus = cx.focus_handle();
    this.itemListFocus = cx.focus_handle();
    this.itemSearchFocus = cx.focus_handle();
    this.itemScroll = ScrollHandle.new();
    this.itemDetailScroll=ScrollHandle.new();
    this.itemFilters = new Map();
    this.itemMemory = new Map();
    this.itemSkipped = new Set();
    this.itemPosts = new Map();
    this.questionFocus = new Map();
    resetItems(this);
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
    this.sidebarLine = new Map();
    this.sidebarFoldChanges = new Map();
    this.sidebarFoldAllChange = 0;
    this.sidebarOlder = new Map();
    this.sidebarPages = new Map();
    this.sidebarHolds = new Map();
    this.sidebarChatFocus = new Map();
    this.sidebarTreeFocus = cx.focus_handle();
    this.sidebarFindFocus = cx.focus_handle();
    initOptions(this);
    this.foldItems = Object.create(null);
    this.openedItemGroups = new Set();
    this.members = [];
    this.answers = {};
    this.prompts = {};
    this.groupTurns = new GroupTurnDetails();
    this.groupAnswers = new GroupAnswers();
    this.alternatives = new Map();
    const warnDraft = (message) => { this.error = message; };
    this.drafts = new ChatDrafts(localStorage, warnDraft, publishDraft);
    initReader(this,cx);
    this.confirmCancelFocus=cx.focus_handle();
    this.composeFocus = cx.focus_handle();
    this.composerModelFocus = cx.focus_handle();
    this.composerPlanFocus = cx.focus_handle();
    this.attachmentFocus = Array.from({length:20}, () => cx.focus_handle());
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
    this.chatTreeScroll = ScrollHandle.new();
    this.chatHitScroll = ScrollHandle.new();
    this.panelSettingsFocus = cx.focus_handle();
    this.agentListFocus = cx.focus_handle();
    this.navScroll = ScrollHandle.new();
    this.projectScroll = ScrollHandle.new();
    this.faceScroll = ScrollHandle.new();
    this.settingsScroll = ScrollHandle.new();
    this.tidyDone = cx.focus_handle();
    this.templateScroll = ScrollHandle.new();
    this.profilePermissionFocus = cx.focus_handle();
    this.profileRows = new Map(["agent","permission","host","role","memory","people","skills","tools","sharing"]
      .map((key) => [key, cx.focus_handle()]));
    this.skipAgentConfirm = (skip) => {
      if (skip !== undefined) localStorage.setItem(this.key("skipAgentConfirm"), skip ? "1" : "0");
      return localStorage.getItem(this.key("skipAgentConfirm")) === "1";
    };
    this.skipAccessConfirm = () => localStorage.getItem(this.key("skipAccessConfirm")) === "1";
    this.pageScroll = ScrollHandle.new();
    this.data = { bots: [], chats: [], items: [], questions: [], jobs: [], rooms: [] };
    const labels = {
      name: "名前",
      role: "このボットの役割と実行内容",
      watches: "監視対象",
      does: "担当すること",
      reports: "報告先",
      memory: "共有する長期記憶",
      model: "モデル ID を手入力",
      composerModel: "モデル ID",
      modelSearch: "すべてのモデルと Agent を検索…",
      roomModelSearch: "モデルを検索…",
      customId: "モデル ID を入力",
      projectSearch: "プロジェクトを検索…",
      vaultQuery: "過去の会話を検索…",
      placeFilter: "作業場所やブランチを絞り込み…",
      vaultDays: "すべての期間",
      activitySearch: "このページのアクティビティを検索…",
      customPath: "絶対パス",
      hex: "#b3dbf4",
      newFact: "＋ 新しく覚えておくこと…",
      editMemory: "覚えておくこと",
      lookFocus: "確認したいこと（任意）",
      tidyAt: "03:00",
      chatSearch: "チャットとワーカーを検索",
      fileSearch: "ファイルを検索",
      chatAgentSearch: "開いているチャット、履歴、Agent を検索…",
      groupSearch: "ボットを検索…",
      folder: "一覧のフォルダー名",
      project: "プロジェクトの絶対パス（任意）",
      template: "テンプレートを検索",
      message: "何でも聞いてください（@ または /）",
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
      taskText: "最初のメッセージを入力…",
      taskQuery: "ボットとグループを検索…",
      goal: "完了の条件",
      filter: "仕事を検索",
      folderName: "フォルダー名",
      folderMarker: "1〜2 文字",
      folderColor: "#RRGGBB",
      folderSearch: "ボットとグループチャットを検索",
      source: "取り込み元の絶対パス",
      oldReply: "移行元のボットの返信（任意）",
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
      jobPlace: "送信先",
      jobCheck: "コマンド",
      jobTimeout: "60",
      jobBranch: "ブランチ名",
      jobArgs: "Agent の追加引数",
      job: "オートメーションの名前",
      prompt: "依頼内容",
      at: "09:00",
      jobHour: "時",
      jobMinute: "分",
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
      threadName: "新しい会話名",
      personal: "自分の仕事を追加",
      fact: "記憶を1行で入力",
      focus: "探したい仕事や重視すること",
      mail: "質問または連絡の本文",
      toolName: "接続名",
      toolSource: "コマンドまたは環境変数名",
      toolConfig: "値を入力",
      connectorSearch: "アプリを検索",
      connectorHost: "gitlab.com",
      ghRepo: "owner/repo",
      ghTaskRepo: "owner/repo",
      ghProject: "owner/projects/番号",
      ghQuery: "このページを検索",
      ghUser: "GitHub のユーザー名",
      ghHandle: "呼び名（例 mina）",
      ghLink: "https://github.com/owner/repo/issues/123",
      ghBotQuery: "ホスト・ボット名で検索",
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
        "editMemory",
        "oldReply",
        "message",
        "groupMessage",
        "taskText",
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
          "source",
          "oldReply",
          "folderName",
          "folderMarker",
          "folderSearch",
          "taskQuery",
          "taskText",
          "template",
          "find",
          "filter",
          "jobSearch", "job", "prompt", "at", "timezone", "jobPlace", "jobCheck", "jobTimeout", "jobArgs", "jobBranch",
          "jobTarget",
          "jobModel",
          "model",
          "chatModel",
          "workerModel",
          "connectorSearch",
          "ghQuery",
          "ghHandle",
          "serverTarget",
          "serverDistro",
          "chatSearch",
          "fileSearch",
          "projectSearch",
          "vaultQuery",
          "placeFilter",
          "vaultDays",
          "activitySearch",
          "groupSearch",
          "groupName",
          "title",
          "name",
          "role",
          "watches",
          "does",
          "reports",
          "memory",
          "newFact",
          "editMemory",
          "idle",
          "lookFocus",
          "tidyAt",
          "folder",
          "project",
        ].includes(k)
      )
        input.on("change", (_, c) => {
          if (k === "serverDistro") distroChanged(this.fleet.serverEditor, input.value());
          if (k === "name" && this.mode === "new") {
            if (this.editorPage === "import") importNameChanged(this, input.value());
            if (this.takenName !== input.value().trim()) this.takenName = null;
          }
          c.notify();
        });
      if (k === "ghUser") input.on("change", (_, c) => searchPeople(this, c));
      if (k === "vaultQuery") {
        input.on("change", () => clearPage(this.fleet));
        input.on("submit", (e,c) => {if (!composing(e)) runSearch(this.fleet,c);});
      }
      if (k === "folderColor") input.on("change", (_, c) => folderColor(this,c));
      if (k==="jobHour" || k==="jobMinute") wireTime(this,k,input);
      if (k === "job") {
        input.on("focus", () => { this.scheduleTitleFocused = true; });
        input.on("blur", () => { this.scheduleTitleFocused = false; });
      }
      if (k === "chatSearch") {
        input.on("focus", () => { this.chatSearchFocused = true; });
        input.on("blur", () => { this.chatSearchFocused = false; });
      }
      if (k === "template") {
        input.on("focus", () => { this.templateTyping = true; });
        input.on("blur", () => { this.templateTyping = false; });
        input.on("submit", (event, c) => {
          if (!event.shift && !this.confirm && this.mode === "templates") {
            templateKey(this, "enter", false);
            c.notify();
          }
        });
      }
      if (k === "name") {
        input.on("focus", () => {
          this.profileNameFocus = true;
          if (this.mode === "edit" && this.profile && this.renamingProfile !== this.profile) {
            this.renamingProfile = this.profile;
            input.set_selected_range({ start: 0, end: input.value().length });
          }
        });
        input.on("blur", (_, c) => {
          this.profileNameFocus = false;
          if (this.mode === "edit") finishName(this, c);
        });
        input.on("submit", (event, c) => {
          if (event.shift || this.confirm || this.popup || this.openModels) return;
          if (this.mode === "edit" && this.renamingProfile) {
            finishName(this, c);
            this.editorFocus.focus();
          } else if (this.mode === "new" && this.editorPage === "import" && !this.importAgain)
            prepareImport(this, c);
        });
      }
      if (k === "groupSearch") {
        input.on("focus", () => { this.groupFilterUsed = this.groupSearchFocused = true; });
        input.on("blur", () => { this.groupSearchFocused = false; });
      }
      if (k === "find") {
        input.on("focus", () => { this.findFocused = true; });
        input.on("blur", () => { this.findFocused = false; });
      }
      if (k === "threadName") {
        input.on("submit", (_, c) => finishThreadRename(this, c, true, true));
        input.on("blur", (_, c) => finishThreadRename(this, c, true));
      }
      if (k === "groupName") input.on("submit", (event, c) => {
        if (!event.shift && this.mode === "room" && !this.confirm) groupKey(this, "enter", c);
      });
      if (k === "newFact" || k === "editMemory") {
        input.on("focus", () => { this.noteFocus = k; });
        input.on("blur", () => { if (this.noteFocus === k) this.noteFocus = ""; });
        input.on("submit", (event, c) => {
          if (!event.shift && !this.confirm && !this.popup) submitFact(this, c, k === "editMemory");
        });
      }
      if (k === "role") {
        input.on("focus", () => { this.noteFocus = k; });
        input.on("blur", (_, c) => {
          if (this.noteFocus === k) this.noteFocus = "";
          if (!this.soulConflict && !this.confirm && !this.popup) saveSoul(this, c);
        });
      }
      if (k === "lookFocus") {
        input.on("submit", (event) => { if (!event.shift && !composing(event)) input.blur(); });
        input.on("blur", (_, c) => saveFocus(this, c));
      }
      if (k === "composerModel") {
        input.on("focus",()=>{this.composerModelEditing=true;});
        input.on("blur",()=>{this.composerModelEditing=false;});
      }
      if (k === "modelSearch" || k === "roomModelSearch") {
        input.on("focus",()=>{this.modelSearchEditing=k;});
        input.on("blur",()=>{if(this.modelSearchEditing===k)this.modelSearchEditing=null;});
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
      if (k === "filter") {
        input.on("focus",()=>{this.itemSearchEditing=true;});
        input.on("blur",()=>{this.itemSearchEditing=false;});
        input.on("submit",(_,c)=>{
          if (!this.item && itemQuery(this)) openItem(this,c,itemRows(this,visibleItems(this))[0]);
        });
      }
      if (k === "note") {
        input.on("paste_other",(_,c)=>pasteItem(this,c,this.data.items?.find(i=>i.id===this.item)));
        input.on("change", (_, cx) => {
          try {
            changeNote(this,cx);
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
        if (k === "message") {
          input.on("focus", (_,c) => {
            this.singleFocused=true;
            if (this.compose) this.compose.focus=true;
            c.notify();
          });
          input.on("blur", () => {
            this.singleFocused=false;
            if (this.compose) this.compose.focus=this.compose.held=this.compose.spent=this.compose.alternate=false;
            this.drafts.flush();
          });
        }
        input.on("paste_other", (_,c)=>{
          if (input === this.inputs.message) pasteClipboard(this,c,acceptFiles);
        });
        input.on("change", (event, c) => {
          if (input === this.inputs.message && k === "message") changeCompose(this,event,c);
          else if (input === this.inputs.message) this.saveDraft();
          if (k === "groupMessage" && input === this.inputs.message) mentionChanged(this, input);
          this.ignoreMention = null;
          this.mentionIndex = 0;
          c.notify();
        });
        input.on("submit", (event, c) => {
          if (input !== this.inputs.message || this.threadMenu || this.replyPopup ||
            this.composerPermissions || this.composerMore || this.showAppearance)
            return;
          if (k === "message" && ["home","chat"].includes(this.chat?.kind))
            return nativeSubmit(this,event,c);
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
    if (this.tabs && !this.windowOrigin?.expectedRoot) {
      this.windowUnavailable = "元の保存先を確認できません。主画面から開き直してください。";
      return;
    }
    this.connect(cx);
    this.showRecovery(cx);
    this.toEnd = true;
    this.cid = this.tabs ? null :
      shared(this.key("selected")) ||
      localStorage.getItem(this.key("selected")) ||
      (this.host.primary ? localStorage.getItem("selected") : null);
    this.reload(cx);
    this.periodic = cx.timer.every(20000, (c) => {
      armSchedule(this, c);
      runScheduled(this, c);
      if (this.sidebarProbeSignature || this.data.items.some((x) => x.snoozed)) c.notify();
    });
  }
  legacyWindowOrigin(binding) {
    if (!binding?.environmentId || binding.key !== this.host.key || binding.environmentId !== this.host.environmentId)
      return null;
    const raw = shared(this.key("sidebarScope")) || localStorage.getItem(this.key("sidebarScope"));
    try {
      const [key, root, environment] = JSON.parse(raw);
      if (key === binding.key && root && environment === binding.environmentId)
        return { expectedRoot: root, expectedEnvironment: environment };
    } catch {}
    return null;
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
        clearSnapshotRetry(this);
        this.groupTurns.cancelPending();
        this.workerUpdates?.close();
        this.workerUpdates = null;
        this.offline = true;
        this.itemLinkExpanded=false;
        this.itemWorkerHover=this.itemPreviewFile=null;
        this.disconnectError = "Bots に再接続します。" + String(error);
        this.error = this.disconnectError;
        c.notify();
      },
      this.host,
      this.host.machine && this.fleet.panels[0]?.host.primary ? this.fleet.panels[0].rpc : null,
    );
    if (this.host.machine) this.rpc.navigationWindow = this.canReceiveNavigation();
  }

  canReceiveNavigation() {
    return !this.fleet.settings && !this.tabs && !this.nav && !this.document && (this.rail || !embedded());
  }

  async openWorktreeOnInactiveHost(data, seq, cx) {
    const request = data.open, previous = this.fleet.active;
    if (!request?.worktree || !this.canReceiveNavigation() || !previous || previous === this ||
        this.claimKey === request.key || !data.chats.some(c => c.id === request.chat && !c.closed)) return;
    const intent = shared(sidebarIntent);
    const available = p => !p.closed && !p.confirm && !p.roomSaving && !p.bindingGroup && !p.editQueue &&
      !["new","edit","room"].includes(p.mode) && !p.sidebarRequestedChat &&
      !sidebarRequestCurrent(p.pendingSidebar, intent, p.sidebarScope, Date.now());
    if (!available(previous) || !available(this)) return;
    this.claimKey = request.key;
    const result = await this.rpc.call("focus.claim", request);
    if (!result.claimed || this.seq !== seq || this.fleet.active !== previous || intent !== shared(sidebarIntent) ||
        !available(previous) || !available(this) || !this.fleet.panels.includes(this)) return;
    this.fleet.switchHost(this, cx);
    if (this.rail) this.openPanel("home", request.chat);
    else this.select(cx, request.chat);
  }

  armWorkerClock(cx) {
    if (this.workerClock || this.closed || this.rail || this.offline || !this.active || !this.chat) return;
    const now = Date.now();
    const ticking = this.dock || this.active && this.mode==="home" && this.chat?.running &&
      this.data.composerGoal?.chat===this.cid && this.data.composerGoal.goal?.status==="active" ||
      this.data.dispatches?.some((d) => d.worker === this.cid && d.release_at > now) ||
      this.data.approvals?.some((a) => a.expiresAt > now && (a.chat === this.cid ||
        this.data.chats?.some((c) => c.id === a.chat && c.parent === this.cid)));
    if (!ticking) return;
    this.workerClock = cx.timer.after(1000, (ctx) => {
      this.workerClock = null;
      if (!this.active || this.closed) return;
      ctx.notify();
      this.armWorkerClock(ctx);
    });
  }

  watchWorkers(cx) {
    this.armWorkerClock(cx);
    this.workerUpdates?.close();
    this.workerUpdates = null;
    if (this.workerPress) this.workerPress.invalid = true;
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
        { expectedEnvironment: this.data.environmentId, expectedRoot: this.data.root },
      );
      this.workerUpdates = updates;
      await updates.start();
    });
  }

  close() {
    cancelTransfers(this.compose);
    if (this.drafts?.key) this.saveDraft();
    if (this.comments?.key) openComment(this, null);
    closeReader(this);
    this.chatFind?.release();
    this.railQuery?.release();
    this.railFocus?.release();
    this.confirmCancelFocus?.release();
    this.composeFocus?.release();
    this.composerModelFocus?.release();
    this.composerPlanFocus?.release();
    if (this.editQueue) closeEdit(this,true);
    for (const handle of this.queueFocus?.values() || []) handle.release();
    for (const state of this.offers?.values() || []) state.release();
    this.offers?.clear();
    for (const handle of this.attachmentFocus || []) handle.release();
    this.snoozeCalendar?.release();
    this.itemListFocus?.release();
    this.itemSearchFocus?.release();
    this.itemScroll?.release();
    this.itemDetailScroll?.release();
    for (const answer of Object.values(this.answers||{})) answer.release();
    for (const focus of this.questionFocus?.values()||[]) focus.release();
    this.confirmFocus?.release();
    this.scheduleFocus?.release();
    for (const handle of this.jobRowFocus || []) handle.release();
    this.scheduleScroll?.release();
    this.workerDockFocus?.release();
    this.replySourceFocus?.release();
    for (const handle of this.sidebarChatFocus?.values() || []) handle?.release();
    this.sidebarChatFocus?.clear();
    this.sidebarFindFocus?.release();
    this.projectScroll?.release();
    this.templateScroll?.release();
    this.chatTreeScroll?.release();
    this.chatHitScroll?.release();
    this.panelSettingsFocus?.release();
    this.agentListFocus?.release();
    this.profilePermissionFocus?.release();
    this.noteEditor?.release();
    this.tidyDone?.release();
    for (const handle of this.profileRows?.values() || []) handle.release();
    this.faceScroll?.release();
    discardGroupImages(this);
    this.closed = true;
    clearSnapshotRetry(this);
    this.groupTurns.cancelPending();
    this.seq++;
    this.scheduleTask?.cancel();
    this.periodic?.cancel();
    this.workerClock?.cancel();
    this.workerUpdates?.close();
    if (this.queueReleases?.size) finishQueue(this).then(()=>this.rpc?.close());
    else this.rpc?.close();
    if (this.windowSizeKey && shared(this.windowSizeKey)!=null) setShared(this.windowSizeKey,null);
    if (this.windowKey && this.sidebarPublished) {
      const windows = { ...shared(this.key("sidebarWindows")) };
      delete windows[this.windowKey];
      setShared(this.key("sidebarWindows"), windows);
    }
  }

  reload(cx, changed = false, retryItems = null, retry = null) {
    if (this.nav || this.closed) return;
    clearSnapshotRetry(this);
    if (retryItems && (this.offline || this.loadingKey || !sameItemRead(this,retryItems))) return;
    if (this.fleet.settings) return loadSettings(this, cx);
    if (this.tabs && !this.windowOrigin?.expectedRoot) {
      this.windowUnavailable = "元の保存先を確認できません。主画面から開き直してください。";
      cx.notify();
      return;
    }
    // Render the first result during a stream, then fetch the latest revision once.
    // A change of chat, item or page must still bypass the previous request.
    const compact = this.rail || !this.active;
    const deferHistory = !compact && !!this.room && !this.groupTranscriptVisible();
    const key = JSON.stringify([
      compact,
      deferHistory,
      this.cid,
      this.item,
      this.itemHistoryLimit,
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
    const target = snapshotTarget(this, compact, () => window()?.visible !== false);
    const navigation = this.navigationStamp;
    const items = retryItems || itemReadTarget(this);
    const retryCurrent = () => (!retryItems || (!this.offline && sameItemRead(this,retryItems))) &&
      (!retry || retry.target.current());
    cx.spawn(async (c) => {
      let reading = false;
      try {
        if (this.seq !== seq || !retryCurrent()) return;
        if (retry && !retry.target.visible()) {
          retry.hidden = true;
          retry.target.seq = seq;
          this.snapshotRetry = retry;
          return;
        }
        const since =
          changed && this.loadedKey === key && (this.rail || this.mode === "home")
            ? this.data.revision
            : undefined;
        const history = this.groupHistory;
        const roomReplies = !compact && !this.page && this.room && history?.start ? {
          room: this.room.id, root: this.data.root, environment: this.data.environmentId,
          revision: history.revision, start: history.start, last: history.messages.at(-1)?.roomSequence,
          after: history.replyCursor,
        } : undefined;
        reading = true;
        const snapshot = await this.rpc.call("snapshot", {
          navigationWindow: this.canReceiveNavigation() || undefined,
          ...retry?.target.origin,
          ...(this.groupOpenOrigin && this.groupOpenOrigin.chat === this.cid ? this.groupOpenOrigin.origin : {}),
          ...this.windowOrigin,
          ...retryItems?.origin,
          since,
          chat: compact || deferHistory ? undefined : this.cid,
          persona: !compact,
          rail: compact,
          activity:
            this.mode === "activity" ? { latest: true, before: this.activityPage, limit: 24 } : undefined,
          item: this.item,
          itemHistoryLimit: this.itemHistoryLimit || 50,
          roomPage: true,
          roomReplies,
          before: this.page,
          book: this.mode === "records" ? this.book : undefined,
          editor: !compact && (!this.agentOptions || this.mode === "edit" || this.mode === "new"),
        });
        reading = false;
        if (this.seq !== seq || !retryCurrent()) return;
        if (this.snapshotError && this.error === this.snapshotError) this.error = "";
        this.snapshotError = null;
        if (retryItems && (!windowOriginMatches(retryItems.origin, snapshot) || !Array.isArray(snapshot.items))) {
          this.error = "仕事を読み直せません。元の接続先と保存先を確認してください。";
          return;
        }
        const update = await this.readGroupReplies(snapshot, this.cid, () => this.seq === seq &&
          !this.closed && this.groupTranscriptVisible());
        if (this.seq !== seq || !retryCurrent()) return;
        if (!update) {
          if (this.groupTranscriptVisible()) this.error = "返信の読込中に会話が変わりました。もう一度読み込んでください。";
          else this.groupHistoryDeferred = true;
          return;
        }
        const was = this.chat,
          old = this.data;
        this.loadedKey = key;
        const data = this.transcripts.merge(old, update);
        if (this.tabs) {
          if (!windowOriginMatches(this.windowOrigin, data)) {
            this.pendingWindowOpen = null;
            this.windowUnavailable = "元の保存先を確認できません。主画面から開き直してください。";
            c.notify();
            return;
          }
          // Only discard tabs for rooms that existed on this binding before
          // the refresh. Never close unrelated or newly restored claims.
          if (!compact && !update.changedRooms && Array.isArray(update.rooms) && old?.rooms?.length) {
            const gone=new Set(old.rooms.filter(r=>!r.archived && !data.rooms.some(n=>n.id===r.id && !n.archived)).map(r=>r.id));
            if (gone.size) {
              const previous=this.tabs;
              this.tabs=previous.filter(tab=>!gone.has(old.chats.find(ch=>ch.id===tab.chat)?.room));
              if (previous.length && !this.tabs.length && this.fleet.overlayId) {
                closeOverlay(String(this.fleet.overlayId));
                return;
              }
            }
          }
          const owned = windowChatScope(data, this.tabs);
          const pending = this.pendingWindowOpen;
          if (pending && seq >= pending.seq) {
            this.pendingWindowOpen = null;
            const target = !this.confirm && this.active && (!pending.valid || pending.valid()) && pendingWindowChat(pending, {
              mode: this.mode, scope: sidebarScope(this.host, data), id: this.cid, stamp: this.navigationStamp, now: Date.now(),
            }, data, this.tabs, owned);
            if (target) {
              this.data = data;
              this.windowUnavailable = null;
              this.offline = false;
              this.select(c, target.chat, target.item);
              return;
            }
          }
          if (!owned.history.has(this.cid)) this.windowHistoryChat = null;
          if (!windowViewAvailable(owned, this.cid, this.windowHistoryChat)) {
            const next = owned.initial[0];
            this.data = { ...data, messages: [], events: [], links: [] };
            this.ready = true;
            this.offline = false;
            this.cid = next || null;
            this.groupEarlier = null;
            this.groupHistoryDeferred = false;
            this.groupReadyChat = this.groupHistory = null;
            syncPostFocus(this, c);
            this.restoreDraft();
            this.item = null;
            this.itemOpening=this.itemHistoryFailed=this.restoreItemLater=false;
            this.itemWalk = null;
            openComment(this, null);
            this.publishSidebarWindow();
            this.windowUnavailable = next ? null : "このウィンドウの会話を開けません。";
            if (next) this.reload(c);
            c.notify();
            return;
          }
          this.windowUnavailable = null;
        }
        if (!compact) {
          const selected = data.chats.find((chat) => chat.id === this.cid);
          const room = selected && !selected.closed && data.rooms.find((entry) => entry.id === selected.room);
          if (room && (deferHistory || !this.groupTranscriptVisible())) {
            this.groupHistoryDeferred = deferHistory || !this.groupTranscriptVisible();
            const previous = groupTranscriptPage({ ...data, messages: [] }, room);
            const retained = previous?.scope === this.groupHistory?.scope &&
              previous?.members === this.groupHistory?.members && previous?.revision === this.groupHistory?.revision;
            data.messages = retained ? this.groupHistory?.messages ?? [] : [];
            if (!retained) this.groupReadyChat = this.groupHistory = null;
          } else if (room && Array.isArray(update.messages)) {
            this.groupHistoryDeferred = false;
            this.groupReadyChat = this.cid;
            this.groupHistory = this.transcripts.accept(data, room, this.page, this.groupHistory);
            confirmGroupOpen(this,data);
          } else if (!room) {
            this.groupHistoryDeferred = false;
            this.groupReadyChat = this.groupHistory = null;
          }
        }
        if (update.workerHostNow) this.workerClockOffset = update.workerHostNow - Date.now();
        if (!compact && Array.isArray(update.messages)) {
          receiveRows(this,data,true);
          if (this.rewinding?.awaiting && !this.page && this.rewinding.key===this.drafts.key &&
              data.environmentId===this.data.environmentId && data.root===this.data.root &&
              data.chats.some((row)=>row.id===this.cid) && !data.messages.some((m)=>m.id===this.rewinding.id)) {
            this.rewindStates?.delete(this.rewinding.key);
            this.rewinding=null;
          }
        }
        this.data = data;
        refreshForkChoices(this,seq,update);
        // A room delta inherits the previous items during merge. Only a read
        // of the requested list settles its failure, not another chat's.
        if (Array.isArray(update.items) && this.itemReadFailures?.size && sameItemRead(this,items))
          this.itemReadFailures.delete(items.key);
        if (!compact && Array.isArray(update.messages)) refreshQueueFocus(this,c);
        if (this.item && !compact && (!data.items.some(x=>x.id===this.item && (!this.openedItemUid || x.uid===this.openedItemUid)) ||
            old.environmentId && (old.environmentId!==data.environmentId || old.root!==data.root))) {
          openComment(this,null);
          this.item=null;
          this.itemOpening=this.itemHistoryFailed=false;
          this.itemWalk=this.openedItemUid=null;
          data.events=[];
          data.links=[];
          this.restoreItemLater=true;
        }
        this.readSidebarFolds();
        this.publishSidebarWindow();
        const replacement = !compact && this.mode === "home" && !this.confirm && !this.item && !this.pendingSidebar &&
          this.navigationStamp === navigation && replacementHome(old,data,this.cid);
        if (replacement) {
          this.offline = false;
          this.select(c,replacement.id,null,{automatic:true,chats:true});
          return;
        }
        if (this.sidebarChatFocus.size) {
          const known = new Set(data.chats.flatMap((chat) => [chat.id, JSON.stringify(["chatList",chat.id])]));
          for (const [id, handle] of this.sidebarChatFocus) {
            if (!known.has(id)) {
              handle?.release();
              this.sidebarChatFocus.delete(id);
            }
          }
        }
        syncPostFocus(this, c);
        if (this.host.primary) this.fleet.syncServers(update.servers, c);
        // Restored tabs can receive their first group snapshot without select().
        if (!this.rail && !this.fleet.settings && this.chat) this.restoreDraft();
        if (this.item) openComment(this, this.item);
        data.separateCore = !this.host.primary && !this.host.machine;
        this.offline = false;
        if (!compact && this.item) refreshPosts(this,c,data.items.find(x=>x.id===this.item));
        if (!compact) refreshHistory(this,c);
        if (this.pendingSidebar) {
          const pending = this.pendingSidebar;
          c.spawn(async (ctx) => {
            await ctx.sleep(0);
            if (this.pendingSidebar === pending) this.resumeSidebarOpen(ctx, pending);
          });
        }
        const cache = remember(data);
        const saved = shared(this.cacheKey);
        if (cache !== this.lastCache || this.savedEnvironment !== data.environmentId) {
          this.lastCache = cache;
          this.savedRows = kept(cache);
          this.savedEnvironment = data.environmentId;
          if (data.environmentId && (saved?.rows !== cache || saved.environmentId !== data.environmentId))
            setShared(this.cacheKey, { rows: cache, environmentId: data.environmentId });
        }
        if (this.host.primary && !this.nav && !this.fleet.settings && data.lan?.latest) {
          const key = this.key("lanSeen");
          const notice = lanNotice(data.lan, shared(key));
          if (notice) {
            notify(notice);
            setShared(key, data.lan.latest.seq);
          }
        }
        if (!this.tabs && !this.fleet.settings && this.ready && (this.rail || !embedded())) {
          const routes={...shared("bots.questionRoutes")};
          const notices=notifications(old,data,this.host.key,routes);
          if (notices.some(n=>n.action)) setShared("bots.questionRoutes",routes);
          for (const n of notices) notify(n);
        }
        if (!this.active) {
          this.ready = true;
          if (data.open?.worktree) await this.openWorktreeOnInactiveHost(data,seq,c);
          c.notify();
          return;
        }
        resumeGitHub(this,c);
        if (data.features?.github !== false && this.mode === "github" && this.github?.page === "inbox")
          refreshInbox(this, c);
        if (update.changedRooms && !update.messages) {
          // The rail still needs to repaint unread counts for other rooms.
          c.notify();
          return;
        }
        armSchedule(this, c);
        if (data.choices) {
          this.agentOptions = data.choices.agents;
          if (this.awaitingName && this.awaitingName === this.editorOrigin) {
            this.awaitingName = null;
            if (this.mode === "new" && !this.template && !this.fromOffer && !this.editorPage && !this.popup &&
                this.editorFocus.is_focused() && sameEditor(this)) {
              this.inputs.name.focus();
              this.inputs.name.set_selected_range({ start: 0, end: this.inputs.name.value().length });
            }
          }
        }
        if (!compact && !this.fleet.settings && this.chat && !this.modelLists?.has(this.chat.agent) &&
            ["codex", "claude"].includes(this.chat.agent)) discover(this, this.chat.agent, c);
        if (this.mode === "new" && data.choices && sameEditor(this)) followCreation(this, data.choices, c);
        const prompts=[...data.approvals,...(data.groupQuestions||[])];
        for (const id of Object.keys(this.prompts))
          if (!prompts.some((a) => a.id === id)) {
            for (const input of this.prompts[id]) input.release();
            delete this.prompts[id];
          }
        this.groupAnswers.prune(groupTurnScope(this), prompts);
        for (const [id, input] of this.alternatives) {
          if (data.approvals.some((a) => a.id === id)) continue;
          input.release();
          this.alternatives.delete(id);
        }
        if (!this.rail && !this.fleet.settings)
          for (const a of data.approvals) {
            if (a.questions || a.personOnly || a.chat !== this.cid || this.room || this.alternatives.has(a.id)) continue;
            const origin=ownerScope(this), seat=data.chats.find(c=>c.id===a.chat);
            const input = InputState.new({ placeholder: "または別の指示を入力…" });
            input.on("focus", () => { this.activeAlternative = a.id; });
            input.on("blur", () => {
              if (this.activeAlternative === a.id) this.activeAlternative = null;
            });
            input.on("change", (_, cx) => cx.notify());
            input.on("submit", (_, cx) => {
              if (origin?.current() && !this.busy && seat && input.value().trim() && this.cid === a.chat && this.alternatives.get(a.id) === input)
                this.request(cx, "approval.answer", {
                  id:a.id,expectedRevision:1,kind:"approval",
                  ...(seat.kind==="worker"?{expectedParent:seat.parent,dispatch:data.dispatches?.find(d=>
                    d.worker===seat.id && d.parent===seat.parent && d.item===seat.item && !d.ended)?.id}:{}),
                  ...denial(seat,a,input.value()),
                  expectedChat: a.chat, expectedCreated: a.created, expectedMessage: a.message,
                  expectedEnvironment: data.environmentId, expectedRoot: data.root,
                });
            });
            this.alternatives.set(a.id, input);
          }
        if (!this.rail)
          for (const a of prompts)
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
          !["new", "edit", "room"].includes(this.mode) && !this.roomSaving && !this.bindingGroup &&
          this.claimKey !== data.open.key &&
          !this.sidebarRequestedChat &&
          !sidebarRequestCurrent(this.pendingSidebar, shared(sidebarIntent), this.sidebarScope, Date.now()) &&
          data.chats.some((a) => a.id === data.open.chat && !a.closed)
        ) {
          this.claimKey = data.open.key;
          const intent = shared(sidebarIntent);
          const result = await this.rpc.call("focus.claim", data.open);
          if (this.seq !== seq) return;
          if (result.claimed && this.active && intent === shared(sidebarIntent) &&
              this.mode !== "room" && !this.roomSaving && !this.bindingGroup) {
            if (this.rail) this.openPanel("home", data.open.chat);
            else this.select(c, data.open.chat);
            return;
          }
        }
        if (!this.chat && this.pendingSidebarVisit?.id === this.cid) {
          // Never pick another bot while a just-created conversation is being read.
          if (!sidebarVisitAllowed(this.pendingSidebarVisit, this.sidebarScope, this.cid, this.navigationStamp))
            this.pendingSidebarVisit = null;
          this.ready = true;
          c.notify();
          return;
        }
        if (!this.chat || this.bot?.archived || (this.chat.room && (!this.room || this.chat.closed))) {
          if (this.mode === "room" || this.roomSaving || this.bindingGroup) {
            this.ready = true;
            c.notify();
            return;
          }
          const b = data.bots.find((b) => !b.archived);
          const home = data.chats.find((ch) => ch.bot === b?.id && ch.kind === "home");
          if (home) {
            // A newly activated host may have no selected chat yet. Selecting
            // its first chat normally also dismisses an open creation form.
            if (
              this.rail ||
              this.fleet.settings ||
              ["new", "templates", "auto", "github", "connectors", "taskStart"].includes(this.mode)
            ) {
              this.cid = home.id;
              this.ready = true;
              if (!this.rail && !this.fleet.settings) this.reload(c);
              c.notify();
              return;
            }
            this.select(c, home.id, null, { automatic: true });
            return;
          }
          this.cid = null;
          if (!this.rail && !this.fleet.settings) this.restoreDraft();
        }
        if ((!this.ready || this.restoreItemLater) && !compact && this.restoreItem()) {
          this.reload(c);
          return;
        }
        const firstView = !this.ready;
        this.ready = true;
        if (firstView && !this.rail && !this.tabs && !this.fleet.settings) runScheduled(this, c);
        if (this.scheduleCard && stillHere(this,this.scheduleCard.origin)) {
          const message=data.messages?.find((m)=>m.id===this.scheduleCard.message && m.card?.automationSaved);
          if (message) refreshCard(this,c,message);
          else this.scheduleCard=null;
        }
        enteredHome(this, c);
        const pendingVisit = this.pendingSidebarVisit;
        this.pendingSidebarVisit = null;
        if (pendingVisit ? sidebarVisitAllowed(pendingVisit, this.sidebarScope, this.cid, shared(sidebarIntent)) :
            firstView && !this.rail && !this.fleet.settings) this.rememberSidebarVisit();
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
          (!this.page || this.room) &&
          (!this.room || (groupOrigin(this) && this.groupTranscriptVisible() && !this.groupHistoryDeferred)) &&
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
            const read=this.room ? {...groupOrigin(this),room:this.room.id,answersSeen:displayedAnswers(data.messages),
              answersOnly:!!this.page} : {};
            if (!read.answersOnly || read.answersSeen.length)
              await this.rpc.call("chat.seen", { chat: this.cid, seen: last.id, ...profileOrigin(this), ...this.windowOrigin,...read });
          } catch (e) {
            if (this.room) this.error = String(e);
          }
          if (this.seq !== seq) return;
        }
        this.opening = false;
        this.armWorkerClock(c);
        if (this.item && !compact) {
          this.itemOpening=false;
          this.itemHistoryFailed=false;
          if (!this.openedItemUid) this.rememberItem(this.item);
        }
        const answerScope=JSON.stringify([this.host.key,data.environmentId,data.root]);
        if (this.answerScope!==answerScope) {
          for (const answer of Object.values(this.answers)) answer.release();
          for (const focus of this.questionFocus.values()) focus.release();
          this.questionFocus.clear();
          this.itemSkipped.clear();
          this.answerEditing=this.answerChoice=null;
          this.answers={};
          this.answerScope=answerScope;
        }
        for (const q of data.questions)
          if (!this.answers[q.id]) {
            const text = this.answers[q.id] = InputState.new({ placeholder: "自分の言葉で回答" });
            text.on("change",(_,ctx)=>{if(text.value().trim()) this.itemSkipped.delete(q.id);ctx.notify();});
            text.on("focus",()=>{this.answerEditing=q.id;});
            text.on("blur",()=>{if(this.answerEditing===q.id)this.answerEditing=null;});
            this.questionFocus.set(q.id,c.focus_handle());
          }
        if (!compact && this.item) restoreHeld(this,data.items.find(x=>x.id===this.item));
        for (const key of Object.keys(this.answers))
          if (!data.questions.some((q) => String(q.id) === key)) {
            this.itemSkipped.delete(Number(key));
            this.questionFocus.get(Number(key))?.release();
            this.questionFocus.delete(Number(key));
            this.answers[key].release();
            delete this.answers[key];
          }
        if (this.revealQuestion) {
          const q = this.revealQuestion;
          this.revealQuestion = null;
          if (this.cid === q.chat && this.page === q.page &&
              !revealPost(this, q.id, q.options && { ...q.options, cx: c }) && q.options?.current())
            this.replyTarget = { ...this.replyTarget, draft: this.drafts.key, id: q.id, available: false };
        }
        const question = !this.room && !compact && this.active && visible && profileOrigin(this) &&
          !this.bot?.shareViewer && !this.confirm && !this.popup && !this.openModels &&
          data.approvals.find(a=>a.chat===this.cid && a.questions && this.prompts[a.id]?.length);
        if (question && this.focusedApproval!==this.prompts[question.id]) {
          const inputs=this.prompts[question.id], rpc=this.rpc;
          this.focusedApproval=inputs;
          c.spawn(async ctx=>{
            await ctx.sleep(0);
            if (!this.closed && this.active && this.rpc===rpc && this.cid===question.chat &&
                this.mode==="home" && !this.confirm && !this.popup && !this.openModels &&
                this.prompts[question.id]===inputs && this.groupTranscriptVisible()) inputs[0].focus();
          });
        } else if (!question) this.focusedApproval=null;
        if (!question && this.sideFocus && !compact && data.messages) {
          const goal = this.sideFocus;
          this.sideFocus = null;
          c.spawn(async (ctx) => {
            await ctx.sleep(0);
            const at = focused();
            if (!this.closed && this.active && this.cid === goal.chat && this.mode === "home" &&
                this.navigationStamp === goal.stamp && Date.now() <= goal.until &&
                at?.space === goal.space && at?.tab === goal.tab &&
                (!props()?.pane || props().pane === at.pane)) this.inputs.message.focus();
          });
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
            this.toEnd || (this.reader ? this.reader.follow :
              this.scroll.offset().y + this.scroll.viewport_size().height >= this.scroll.content_size().height - 2)
          ) {
            if (!this.page) {
              if (this.reader) this.reader.follow=this.reader.programmatic=true;
              this.scroll.scroll_to_item(lastIndex(this));
            }
          }
          this.toEnd = false;
        }
      } catch (e) {
        if (seq === this.seq) {
          if (!retryCurrent()) return;
          if (reading && sameItemRead(this,items) && !this.offline) {
            (this.itemReadFailures ??= new Map()).set(items.key, { message:String(e) });
            if (this.narrow ? this.panel !== 2 : panelClosed(this)) this.error = String(e);
          } else this.error = String(e);
          if (reading && target) {
            this.snapshotError = String(e);
            if (!retryItems) scheduleSnapshot(this, c, target, e, retry?.attempt);
          }
          if (this.itemOpening) {
            this.itemOpening=false;
            this.itemHistoryFailed=true;
          }
        }
      } finally {
        retry?.release();
        if (seq === this.seq) {
          this.loadingKey = null;
          if (this.reloadPending) this.reload(c, this.pendingChange);
          c.notify();
        }
      }
    });
  }

  groupTranscriptVisible() {
    const sideEditor = this.width >= 708 && !this.fleet.settings &&
      (this.mode === "edit" || (this.mode === "connectors" && !this.connectors?.add));
    const narrow = this.width < (this.tabs || embedded() ? 610 : 780);
    if (!this.active || this.rail || this.confirm || (this.mode !== "home" && !sideEditor) ||
        window()?.visible === false || (narrow && this.panel !== 1)) return false;
    if (this.tabs || !props()?.pane) return true;
    const pane = panes().find((entry) => entry.pane === props().pane);
    return !pane || spaces().some((space) => space.active && space.tabs.some((tab) => tab.active && tab.id === pane.tab));
  }

  handleLongPaste(cx,text) {
    if (!this.room && this.compose && !this.compose.paste)
      return longInsertion(this,cx,text);
  }

  convertImages(cx,key,paths,options) {
    return convertChatFiles(this,cx,key,paths,options,acceptFiles);
  }

  canUseComposer() {
    return composerReceivesText(this, this.groupTranscriptVisible());
  }

  readGroupReplies(snapshot, chat, current) {
    return readBoundGroupReplies(snapshot, chat, this.data,
      (request) => this.rpc.call("snapshot", request), current);
  }

  loadGroupEarlier(cx, target = null, revealOptions) {
    if (this.groupEarlier) {
      if (target !== null) {
        this.groupEarlier.target = target;
        this.groupEarlier.revealOptions = revealOptions;
        this.groupEarlier.automatic = true;
      }
      return;
    }
    const origin = groupOrigin(this);
    if (!origin || this.offline || !this.room || !this.groupHistory?.earlier || this.page) return;
    const task = { target, revealOptions, automatic: target !== null, chat: this.cid, room: this.room.id };
    const current = () => this.groupEarlier === task && !this.closed && !this.offline &&
      this.groupTranscriptVisible() && this.cid === task.chat &&
      this.room?.id === task.room && !this.page && this.data.root === origin.expectedRoot &&
      this.data.environmentId === origin.expectedEnvironment;
    this.groupEarlier = task;
    this.toEnd = false;
    cx.spawn(async (c) => {
      try {
        while (current() && this.groupHistory?.earlier) {
          const before = this.groupHistory.earlier;
          const offset = this.scroll.offset().y;
          const snapshot = await this.rpc.call("snapshot", { ...origin, ...this.windowOrigin,
            chat: task.chat, room: task.room, before, roomEarlier: true });
          if (!current() || snapshot.before !== before) return;
          const data = await this.readGroupReplies(snapshot, task.chat, current);
          if (!data || !current()) return;
          if (this.scroll.offset().y !== offset) this.cancelGroupHistorySearch();
          const previous = this.groupHistory;
          const page = groupTranscriptPage(data, data.rooms.find((entry) => entry.id === task.room));
          const merged = joinGroupTranscript(previous, page, before);
          if (!merged || merged === previous) return;
          this.groupHistory = merged;
          this.data.messages = merged.messages;
          syncPostFocus(this, c);
          this.transcripts.remember(this.data, this.room, 0, merged);
          if (task.target === null) {
            if (!task.automatic) {
              const anchor = previous.messages.find((row) => row.role !== "agent") || previous.messages[0];
              if (anchor) revealPost(this, anchor.id);
            }
            return;
          }
          if (revealPost(this, task.target, task.revealOptions && { ...task.revealOptions, cx: c })) return;
          c.notify();
          await c.sleep(0);
          if (task.target === null) return;
        }
        if (current() && task.target !== null && task.revealOptions?.current())
          this.replyTarget = { ...this.replyTarget, draft: this.drafts.key, id: task.target, available: false };
      } catch (error) {
        if (current()) this.error = String(error);
      } finally {
        if (this.groupEarlier === task) this.groupEarlier = null;
        c.notify();
      }
    });
  }

  cancelGroupHistorySearch() {
    if (this.groupEarlier) this.groupEarlier.target = null;
  }

  request(cx, op, params, after, finish, beforeSend) {
    if (this.offline) {
      finish?.();
      this.error = "オフラインです。接続が戻ってから操作してください。";
      return;
    }
    if (this.busy) { finish?.(); return; }
    if (op.startsWith("item.") || op.startsWith("bots.items.")) {
      const origin=profileOrigin(this);
      if (!origin || this.bot?.shareViewer || params.expectedRoot && params.expectedRoot!==origin.expectedRoot ||
          params.expectedEnvironment && params.expectedEnvironment!==origin.expectedEnvironment) {
        this.error="仕事の操作先を確認してください。"; return;
      }
      params={...origin,...params};
    }
    const sending = op==="chat.sendChecked" || op==="chat.sendReferenced" || op==="chat.sendGoal" || op==="chat.queue" ? this.drafts.key : null;
    const mailOrigin = this.mode === "records" && ["orchestration.ask", "orchestration.send", "orchestration.reply"].includes(op)
      ? this.mailOrigin : null;
    const mailCurrent = () => !mailOrigin || sameMailView(this, mailOrigin, profileOrigin(this));
    const submission=beginSubmission(this,op,params,beforeSend);
    this.busy = true;
    const posting = op === "room.post" ? params.room : null;
    const fork = op === "chat.fork" && Number.isSafeInteger(params.id) ?
      { chat: params.chat, id: params.id, scope: this.sidebarScope } : null;
    if (fork) this.forkingPost = fork;
    if (posting) this.pendingGroupPost = posting;
    this.error = "";
    cx.spawn(async (c) => {
      try {
        if (!mailCurrent()) return;
        const r = posting && this.host.machine && params.attachments?.length
          ? await postGroupImages(this,params,c)
          : submission ? await submission.send() : op === "bot.save" && params.profileCreate
          ? await createProfile(this.rpc, params, c) : await this.rpc.call(op, params);
        if (!mailCurrent() || submission && !r) return;
        const closedGroup = op === "room.delete" || (op === "bots.groups.delete" && params.confirm);
        if (closedGroup && (r.warnings?.length || r.errors?.length)) {
          const notes = [...(r.warnings || []), ...(r.errors || []).map((error) => "停止・後処理を確認してください。" + error)];
          notify({ title: op === "room.delete" ? "グループを閉じました" : "グループを削除しました",
            body: notes.join("\n"), level: "warning" });
        }
        const current = !sending || this.drafts.key===sending && this.active && !this.closed;
        if (current && r.errors?.length) this.error = "記録済み・配送を確認してください。" + r.errors.join("\n");
        if (op === "folder.save" && params.old && params.old !== params.name)
          updateFolderPins(this, params.old, params.name);
        if (op==="room.stop" && r.results?.some(item=>item.ok===false || item.stopped===false))
          this.error="停止できなかった担当があります。グループの状態を確認してください。";
        if (after) after(r, c);
        if (current && r.warnings?.length) {
          const stopping = op === "orchestration.workerDockStop" && (!r.stopped ||
            r.children?.some((child) => !child.stopped && child.state !== "terminal_kept_open"));
          this.error = (stopping && this.error ? this.error + "\n" : "") + r.warnings.map(warningText).join("\n");
        }
        if (this.removingGroup && (op === "room.delete" || (op === "bots.groups.delete" && params.confirm)))
          this.dismiss();
      } catch (e) {
        if (!mailCurrent()) return;
        if (op === "bot.save" && this.mode === "new" && String(e).includes("bot_name_taken") &&
            params.name === this.inputs.name.value().trim()) {
          this.takenName = params.name;
          this.inputs.name.focus();
        } else if (!sending || this.drafts.key===sending && this.active) this.error = String(e);
      } finally {
        finish?.();
        if (op === "bots.kickoff.retry") this.retrySpinner = this.retrySetup = null;
        if (posting) this.pendingGroupPost = null;
        if (fork && this.forkingPost === fork) this.forkingPost = null;
        this.busy = false;
        this.reload(c);
        c.notify();
      }
    });
  }

  expandGroupTurn(cx, row) {
    const scope = groupTurnScope(this);
    const room = this.room;
    const rpc = this.rpc;
    const origin = groupOrigin(this);
    if (!scope || !origin || !room || this.offline) return;
    const params = { ...origin, groupId: room.main || room.id,
      threadId: room.main ? room.id : undefined, operationId: row.turnId };
    const current = () => !this.closed && this.active && this.rpc === rpc && groupTurnScope(this) === scope;
    cx.spawn((c) => this.groupTurns.toggle(scope, row,
      (read) => rpc.call("bots.groups.turnRows", params, undefined, read), current,
      () => c.notify(), (error) => { this.error = String(error); }));
  }

  answerGroupQuestion(cx, approval, allow, answers) {
    const room = this.room;
    const scope = groupTurnScope(this);
    const origin = groupOrigin(this);
    if (this.offline || !scope || !origin || !this.active || !(approval.asyncQuestion ? this.data.groupQuestions : this.data.approvals)?.includes(approval) ||
        this.groupAnswers.holds(scope, approval)) return;
    const rpc = this.rpc;
    const answer = this.groupAnswers.begin(scope, approval);
    const current = () => !this.closed && this.active && this.rpc === rpc && groupTurnScope(this) === scope;
    cx.spawn(async (c) => {
      try {
        let result;
        if (approval.asyncQuestion) {
          if (!current() || !allow) throw Error("グループを開き直してください。");
          const body=addressedQuestion(approval,room,groupMembers(this),answers[0]);
          const posted=await rpc.call("room.post",{...origin,room:room.id,groupId:room.main||room.id,
            threadId:room.main ? room.id : undefined,revision:room.revision,nonce:groupMessageId(),body,
            answerQuestion:{sessionId:answer.chat,promptKey:approval.promptKey}});
          const turn=posted.turns?.find(t=>t.sessionId===answer.chat && t.operationId);
          if (turn) result={approvalId:approval.id,
            groupAnswer:{chat:answer.chat,message:answer.message,operationId:turn.operationId}};
        } else result = await rpc.call("approval.answer", { ...origin, id: approval.id, allow, answers,
          groupAnswer: { room: room.id, chat: answer.chat, message: answer.message } });
        if (this.groupAnswers.settle(answer, result) === false && current())
          this.error = "対象の応答への回答を確認できませんでした。";
      } catch (error) {
        if (this.groupAnswers.settle(answer, null) === false && current()) this.error = String(error);
      } finally {
        if (current()) this.reload(c);
        c.notify();
      }
    });
    cx.notify();
  }

  checkTool(cx, profile, name) {
    const origin = profileOrigin(this);
    if (!origin || this.checkingTool || !sameEditor(this) || this.profile !== profile) return;
    const editor = this.editorOrigin, rpc = this.rpc;
    const active = {
      ...origin,
      botId: profile.id,
      revision: profile.revision,
      ...(name ? { name } : {}),
      request: nonce(),
    };
    this.checkingTool = active;
    this.checkResult = null;
    const current = () => this.checkingTool === active && this.profile === profile &&
      this.editorOrigin === editor && this.editorPage === "tools" && sameEditor(this) && active.revision === profile.revision;
    cx.spawn(async (c) => {
      try {
        const r = await rpc.call(name ? "bots.tools.connect" : "bots.tools.problems", active);
        if (!current() || r.revision != null && r.revision !== profile.revision) return;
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
        if (current()) this.checkResult = String(e);
      } finally {
        if (this.checkingTool === active) this.checkingTool = null;
        c.notify();
      }
    });
  }
  cancelTool(cx) {
    const current = this.checkingTool;
    const rpc = this.rpc;
    if (current && sameEditor(this) && current.expectedEnvironment === profileOrigin(this)?.expectedEnvironment)
      cx.spawn(async (c) => {
        try {
          await rpc.call("bots.tools.cancelProblems", current);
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
    this.mailOrigin = tab === "mail" ? {
      book: this.book, chat: this.cid, rpc: this.rpc, session: this.rpc.session,
      host: this.host?.key, destination: profileOrigin(this),
    } : null;
    this.recordNotes = tab === "memory" ? noteAction(this, this.bot?.id) : null;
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
    const deleting = op === "bots.delete", mode = this.mode, rpc = this.rpc;
    const profile = mode === "edit" ? this.profile : this.bot;
    const origin = profileOrigin(this);
    const current = () => !!profile && this.mode === mode && profile.id === params.botId &&
      (mode === "edit" ? this.profile === profile && sameEditor(this) : this.bot?.id === params.botId) &&
      this.rpc === rpc && origin && JSON.stringify(profileOrigin(this)) === JSON.stringify(origin);
    if (deleting) {
      if (!current()) { this.error = "削除先を確認してください。"; return; }
      params = { ...params, ...origin };
    }
    this.request(cx, op, params, (r) => {
      const protectedDraft = () => {
        if (!deleting) return false;
        if (!current()) return true;
        try {
          if (!Array.isArray(r.draftChats) || !Array.isArray(r.draftItems)) {
            this.error = "実行先を更新してから下書きを確認してください。";
            return true;
          }
          const pending=[...this.itemPosts.values()].some(post=>post.bot===profile.id &&
            post.params.expectedRoot===this.data.root && post.params.expectedEnvironment===this.data.environmentId);
          if (!pending && !unsentBotDraft(this, profile.id, r.draftChats, r.draftItems)) return false;
          this.error = "未送信の下書きがあります。送信または取り消してから削除してください。";
        } catch { this.error = "下書きを確認できないため削除を中止しました。"; }
        return true;
      };
      if (protectedDraft()) return;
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
              : "SOUL.md と MEMORY.md を含む専用ホームは " + (r.home || profile.home) + " に残ります。") + " グループの過去の発言と仕事の履歴は残り、未終了の仕事は中止します。"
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
        save: (c) => !protectedDraft() &&
          this.request(c, op, { ...params, confirm: r.confirm }, (result) => {
            if (deleting && !current()) return;
            if (deleting && mode === "edit") this.dismiss();
            this.book = null;
            this.mode = this.fleet.settings ? "settings" : "home";
            this.item = null;
            this.itemOpening=this.itemHistoryFailed=this.restoreItemLater=false;
            this.options = false;
            this.page = 0;
            if (result.backup) this.savedBackup = result.backup;
            const warnings = [...(result.warnings || []), ...(result.errors || [])];
            if (warnings.length) this.error = warnings.join("\n");
          }),
      };
    });
  }
  cancelConfirmation(cx) {
    const restore=this.confirm?.restoreFocus;
    if (!cancelConfirmation(this) || this.rail) return;
    const mode = this.mode;
    cx.spawn(async (c) => {
      await c.sleep(0);
      if (!this.closed && !this.confirm && this.active && this.mode === mode) {
        if (restore) restore();
        else this.editorFocus.focus();
      }
    });
  }
  confirmAction(cx, op, params, message) {
    this.confirm = { op, params, message, yes: op === "approval.answer" ? "許可する" : undefined };
    this.editorFocus.focus();
  }

  get sidebarScope() {
    return sidebarScope(this.host, this.data);
  }
  readSidebarFolds() {
    const scope = this.sidebarScope || shared(this.key("sidebarScope")) || localStorage.getItem(this.key("sidebarScope"));
    if (!scope) return;
    this.readSidebarChatFolds();
    const key = this.key("botFolds:" + scope);
    const raw = shared(key);
    if (this.sidebarFoldScope !== scope) {
      this.sidebarFoldScope = scope;
      this.sidebarFoldRaw = undefined;
      if (this.sidebarScope && shared(this.key("sidebarScope")) !== scope)
        setShared(this.key("sidebarScope"), scope);
      this.sidebarLine.clear();
      this.sidebarFoldChanges.clear();
      this.sidebarOlder.clear();
      this.sidebarPages.clear();
      this.sidebarHolds.clear();
      for (const handle of this.sidebarChatFocus.values()) handle?.release();
      this.sidebarChatFocus.clear();
    }
    if (raw !== this.sidebarFoldRaw) {
      this.sidebarFoldRaw = raw;
      this.foldBots = Object.assign(Object.create(null), raw || this.readLegacySidebarValue(key));
    }
  }
  rememberSidebarLine(id, line, onlyUnderBot) {
    this.sidebarLine.set(id, { line, onlyUnderBot });
  }
  setSidebarBotFold(id, folded) {
    const scope = this.sidebarScope;
    if (!scope) return;
    const key = this.key("botFolds:" + scope);
    const previous = Object.assign(Object.create(null), shared(key) || this.readLegacySidebarValue(key));
    if (folded) previous[id] = this.foldBots[id] = true;
    else {
      delete previous[id];
      delete this.foldBots[id];
    }
    this.sidebarFoldChanges.set(id, (this.sidebarFoldChanges.get(id) || 0) + 1);
    setShared(key, previous);
  }
  expandSidebarBots() {
    const scope = this.sidebarScope || shared(this.key("sidebarScope")) || localStorage.getItem(this.key("sidebarScope"));
    if (scope) setShared(this.key("botFolds:" + scope), {});
    this.sidebarFoldAllChange++;
    this.foldBots = Object.create(null);
  }
  observeSidebarLine(cx, bot, line, onlyUnderBot) {
    const observed = this.sidebarLine.get(bot);
    if (observed?.line === line && observed.onlyUnderBot === onlyUnderBot) return;
    const next = { line, onlyUnderBot };
    this.sidebarLine.set(bot, next);
    if (!cx || !onlyUnderBot || !line || !this.foldBots[bot]) return;
    const scope = this.sidebarScope;
    const change = this.sidebarFoldChanges.get(bot);
    const bulk = this.sidebarFoldAllChange;
    cx.spawn(async (c) => {
      await c.sleep(0);
      if (this.closed || scope !== this.sidebarScope || this.sidebarLine.get(bot) !== next ||
          change !== this.sidebarFoldChanges.get(bot) || bulk !== this.sidebarFoldAllChange || !this.foldBots[bot]) return;
      this.setSidebarBotFold(bot, false);
      c.notify();
    });
  }
  readLegacySidebarValue(key) {
    try {
      return JSON.parse(localStorage.getItem(key));
    } catch {}
    return null;
  }
  sidebarFocusFor(cx, id) {
    if (!this.sidebarChatFocus.has(id)) this.sidebarChatFocus.set(id, null);
    if (this.sidebarChatFocus.get(id) || this.sidebarFocusing) return this.sidebarChatFocus.get(id);
    this.sidebarFocusing = true;
    cx.spawn(async (c) => {
      await c.sleep(0);
      this.sidebarFocusing = false;
      if (this.closed) return;
      for (const [chat, handle] of this.sidebarChatFocus)
        if (!handle) this.sidebarChatFocus.set(chat, c.focus_handle());
      c.notify();
    });
    return null;
  }
  readSidebarChatFolds() {
    const entries = shared(sidebarChatFolds);
    if (!this.sidebarChatFolds || entries !== this.sidebarChatFoldsRaw) {
      this.sidebarChatFoldsRaw = entries;
      this.sidebarChatFolds = new Map(sidebarFoldEntries(entries ?? this.readLegacySidebarValue(sidebarChatFolds)));
    }
  }
  sidebarChatOpen(bot, chat) {
    return this.sidebarChatFolds?.get(sidebarKey(this.sidebarScope, bot, chat)) === true;
  }
  toggleSidebarChat(bot, chat) {
    this.setSidebarChatOpen(bot, chat, !this.sidebarChatOpen(bot, chat));
  }
  setSidebarChatOpen(bot, chat, open) {
    const scope = this.sidebarScope;
    if (!scope) return;
    this.readSidebarChatFolds();
    if (open === this.sidebarChatOpen(bot, chat)) return;
    const key = sidebarKey(scope, bot, chat);
    setShared(sidebarChatFolds, setSidebarChatFold([...this.sidebarChatFolds], key, open));
  }
  sidebarVisit(kind, id) {
    const key = sidebarVisitKey(this.sidebarScope, kind, id);
    return key && (shared(key) ?? localStorage.getItem("sidebarVisit:" + sidebarKey(this.sidebarScope, kind, id)));
  }
  rememberSidebarVisit() {
    const chat = this.chat;
    if (!chat || chat.closed || this.bot?.archived) return;
    const room = this.room;
    const kind = room ? "room" : "bot";
    const key = sidebarVisitKey(this.sidebarScope, kind, room ? room.main || room.id : chat.bot);
    if (key && !this.tabs) {
      const value = room?.id || chat.id;
      if (shared(key) !== value) setShared(key, value);
    }
    const focusKey = sidebarVisitKey(this.sidebarScope, "focus", chat.id);
    if (focusKey) setShared(focusKey, Date.now());
    this.publishSidebarWindow();
  }
  sidebarFront() {
    const chat = this.chat;
    if (!chat || !this.bot || this.bot.archived || this.mode !== "home" || !this.sidebarScope) return null;
    const room = this.parentRoom;
    return { host: this.host.key, scope: this.sidebarScope, kind: room ? "room" : "bot",
      id: room?.id || chat.bot, chat: chat.id, closed: !!chat.closed };
  }
  observeSidebarFocus(cx) {
    const pane = props()?.pane;
    const front = pane && !this.rail && !this.tabs && !this.nav && !this.fleet.settings &&
      this.mode === "home" && window()?.active && focused()?.pane === pane && this.chat ? this.chat.id : null;
    const observed = front ? sidebarKey(this.sidebarScope, front) : null;
    if (observed === this.sidebarFocused) return;
    this.sidebarFocused = observed;
    if (!observed) return;
    cx.spawn(async (c) => {
      await c.sleep(0);
      if (!this.closed && this.active && this.sidebarFocused === observed && this.cid === front &&
          window()?.active && focused()?.pane === pane) {
        this.rememberSidebarVisit();
        c.notify();
      }
    });
  }
  liveSidebarWindowChats(cx) {
    const scope = this.sidebarScope;
    const windows = shared(this.key("sidebarWindows")) || {};
    const probe = sidebarWindowProbe(windows, scope, this.windowKey);
    this.sidebarProbeSignature = probe.windows.length ? probe.signature : null;
    if (!this.sidebarProbeSignature) return [];
    this.sidebarProbeReader ||= nonce();
    const key = this.key("sidebarWindowProbes");
    const current = shared(key)?.[this.sidebarProbeReader];
    const now = Date.now();
    if (!this.sidebarProbing && (current?.signature !== probe.signature || !sidebarWindowProbeCurrent(current, now, 25000))) {
      this.sidebarProbing = true;
      cx.spawn(async (c) => {
        await c.sleep(0);
        this.sidebarProbing = false;
        if (this.closed || probe.signature !== this.sidebarProbeSignature) return;
        const at = Date.now();
        const active = Object.fromEntries(Object.entries(shared(key) || {}).filter(([, entry]) =>
          sidebarWindowProbeCurrent(entry, at),
        ));
        const previous = active[this.sidebarProbeReader];
        const live = previous?.signature === probe.signature ? previous.live : {};
        setShared(key, { ...active, [this.sidebarProbeReader]: { ...probe, at, live } });
        c.notify();
      });
    }
    return sidebarWindowsInProbe(windows, probe, current, now);
  }
  sidebarRevealOwnership(cx, owns, until) {
    this.sidebarRevealOwnerUntil = until;
    const live = this.liveSidebarWindowChats(cx);
    const registered = Object.entries(shared(this.key("sidebarWindows")) || {}).flatMap(([id, entry]) =>
      id !== this.windowKey && entry.scope === this.sidebarScope && Array.isArray(entry.tabs) ? entry.tabs : []);
    return revealWindowState(live, registered, owns, Date.now(), until);
  }
  acknowledgeSidebarWindowProbe(cx) {
    if (!this.windowKey || !this.sidebarPublished || this.offline || this.sidebarAcknowledging) return;
    const key = this.key("sidebarWindowProbes");
    const update = () => {
      const probes = { ...shared(key) };
      let changed = false;
      const now = Date.now();
      for (const [id, probe] of Object.entries(probes)) {
        const next = acknowledgeSidebarWindow(probe, this.windowKey, this.sidebarScope, now);
        if (probe !== next) {
          changed = true;
          probes[id] = next;
        }
      }
      return changed ? probes : null;
    };
    if (!update()) return;
    this.sidebarAcknowledging = true;
    cx.spawn(async (c) => {
      await c.sleep(0);
      this.sidebarAcknowledging = false;
      if (this.closed || this.offline) return;
      const probes = update();
      if (probes) setShared(key, probes);
    });
  }
  publishSidebarWindow() {
    if (!this.windowKey || !this.sidebarScope) return;
    const key = this.key("sidebarWindows");
    const tabs = [...windowChatScope(this.data, this.tabs).allowed];
    const value = { scope: this.sidebarScope, tabs, front: tabs.includes(this.cid) ? this.cid : null };
    const state = JSON.stringify(value);
    if (state === this.sidebarPublished) return;
    this.sidebarPublished = state;
    setShared(key, { ...shared(key), [this.windowKey]: value });
  }
  get navigationStamp() {
    return shared(sidebarIntent);
  }
  cancelSidebarOpen() {
    // Keep each completed choice distinguishable from all earlier choices.
    const stamp = nonce();
    setShared(sidebarIntent, stamp);
    if (shared(sidebarHeld)) setShared(sidebarHeld, null);
    return stamp;
  }
  revisitHome(cx) {
    if (this.chat?.kind !== "home" || this.homeOpening === this.homeVisit && this.homeVisit) return;
    this.homeVisit = null;
    enteredHome(this,cx);
  }
  requestOpenChat(cx, op, params, options) {
    if (this.busy || this.offline || (op === "chat.fork" && this.sidePlacement)) return;
    const pending = this.pendingWindowOpen;
    if (pending && Date.now() - pending.at <= 20000 && pending.mode === this.mode &&
        sidebarVisitAllowed(pending, this.sidebarScope, this.cid, this.navigationStamp)) return;
    this.request(cx, op, { ...params, ...this.windowOrigin }, this.openReturnedChat(options));
  }
  openReturnedChat({ item = null, resultKey = "chat", onResult, valid } = {}) {
    const scope = this.sidebarScope;
    const origin = this.cid;
    const mode = this.mode;
    const stamp = this.cancelSidebarOpen();
    return (r, c) => {
      if (this.closed || !this.active || this.confirm || this.mode !== mode || (valid && !valid()) ||
          this.sidebarScope !== scope || this.cid !== origin || this.navigationStamp !== stamp) return;
      onResult?.(r, c);
      const target = r[resultKey];
      if (typeof target !== "string" || this.confirm) return;
      if (!this.tabs || windowCreatedChat(this.data, this.tabs, origin, target, item))
        this.select(c, target, item);
      else {
        this.pendingWindowOpen = { scope, id: origin, stamp, target, item, valid, mode, seq: this.seq + 1, at: Date.now() };
        this.reload(c);
      }
    };
  }
  openSidebarRow(cx, kind, row, _home, effect = sidebarOpenEffect(this, kind, row.id)) {
    const scope = this.sidebarScope || shared(this.key("sidebarScope")) || localStorage.getItem(this.key("sidebarScope"));
    if (!scope || row.id.startsWith("cached:")) return;
    const parent = { kind, id: row.id };
    if (this.ready && !this.offline) {
      if (kind==="room" && row.empty && groupOrigin(this)) {
        return openOverlay({kind:"window",mod:"bots",width:665,height:634,
          props:{requiredHost:this.host.key,initialHost:this.host.key,origin:groupOrigin(this),shortcut:"room",editRoom:row.id}});
      }
      const focusedPane = focused();
      const pane = panes().find((item) => item.pane === focusedPane?.pane && item.mod === "bots");
      const front = this.tabs ? this.cid :
        sidebarFrontChat(focusedPane, pane, this.active && this.mode === "home", this.cid);
      const chat = this.sidebarParentChat(parent, this.data, front);
      if (chat) return this.openSidebarChat(cx, chat.id, "home", parent, null, focusedPane, effect);
      if (kind === "room" || this.tabs) return this.cancelSidebarOpen();
    }
    if (kind !== "bot") return;
    const token = this.cancelSidebarOpen();
    this.pendingSidebar = { token, scope, at: Date.now(), bot: row.id, space: focused()?.space, effect };
    if (this.ready && !this.offline) this.reload(cx);
  }
  sidebarParentChat(parent, data, front = this.active && this.mode === "home" ? this.cid : null,
                    tabs = this.tabs && windowChatScope(data, this.tabs).allowed,
                    floating = false) {
    const remembered = this.sidebarVisit(parent.kind, parent.id);
    const closed = parent.kind === "room" && shared(this.key("closed-threads"));
    const last = Array.isArray(closed) && closed.includes(remembered) ? null : remembered;
    return sidebarParentDestination(data, parent, last, front, tabs, floating);
  }
  resumeSidebarOpen(cx, request) {
    if (!sidebarRequestCurrent(request, shared(sidebarIntent), this.sidebarScope, Date.now()) ||
        request.space !== focused()?.space) {
      this.pendingSidebar = null;
      return;
    }
    if (!this.ready || this.offline) return;
    const row = this.data.bots.find((bot) => bot.id === request.bot && !bot.archived);
    const chat = row && botDestination(this.data, row.id, this.sidebarVisit("bot", row.id));
    if (!chat) return;
    this.pendingSidebar = null;
    this.openSidebarChat(cx, chat.id, "home", { kind: "bot", id: row.id }, request);
  }
  get sidebarRequestedChat() {
    return sidebarHeldChat([shared(sidebarHeld), shared("bots.open")?.navigation, shared(sidebarFloat)],
      this.sidebarScope, this.navigationStamp, Date.now());
  }
  openSidebarChat(cx, id, mode = "home", parent = null, pending = null, front = focused(), effect = pending?.effect,
                  { allowMain = false, groupHome = null } = {}) {
    const chat = this.data.chats.find((row) => row.id === id);
    const scope = this.sidebarScope;
    if (!this.ready || this.offline || !chat || !scope) return false;
    const token = pending?.token || this.cancelSidebarOpen();
    const req = { token, scope, id, parent, mode, effect, front: front && { pane: front.pane, tab: front.tab },
      closed: !!chat.closed, at: pending?.at ?? Date.now(), allowMain, groupHome };
    const destinations = mode === "home" && windowDestinations(shared(this.key("sidebarWindows")), scope,
      (front, tabs) => parent ? this.sidebarParentChat(parent, this.data, front, tabs, true) :
        tabs.has(id) ? chat : null,
      this.windowKey);
    if (!destinations || !Object.keys(destinations).length) {
      this.routeSidebarOpen(cx, req);
      return true;
    }
    const space = focused()?.space;
    setShared(sidebarFloat, { ...req, destinations });
    cx.spawn(async (c) => {
      await c.sleep(600);
      if (shared(sidebarFloat)?.token !== token) return;
      setShared(sidebarFloat, null);
      if (!this.closed && focused()?.space === space &&
          sidebarRequestCurrent(req, shared(sidebarIntent), this.sidebarScope, Date.now()))
        this.routeSidebarOpen(c, req);
      c.notify();
    });
    return true;
  }
  routeSidebarOpen(cx, request) {
    if (this.rail || (request.allowMain && this.tabs && !windowChatScope(this.data, this.tabs).allowed.has(request.id)))
      return this.openPanel(request.mode, request.id, 0, null, request);
    const target = panes().find((pane) => pane.pane === props()?.pane);
    this.finishSidebarOpen(cx, { ...request, target });
  }
  finishSidebarOpen(cx, req) {
    const previous = this.fleet.active;
    const current = () => !this.offline && !this.closed && this.fleet.active === previous &&
      sidebarRequestCurrent(req, shared(sidebarIntent), this.sidebarScope, Date.now());
    const front = this.tabs || req.floating ? this.cid :
      sidebarFrontChat(req.front, req.target, previous === this && this.mode === "home", this.cid);
    const resolve = (data) => {
      if (req.groupHome) return groupHomeChat(data, req.groupHome);
      const row = req.parent ? this.sidebarParentChat(req.parent, data, front, undefined, !!req.floating) :
        data.chats.find((chat) => chat.id === req.id);
      return row && (!row.closed || req.closed) && !data.bots.find((bot) => bot.id === row.bot)?.archived
        ? row : null;
    };
    const initial = current() && resolve(this.data);
    if (!initial && req.allowMain && current()) this.error = "このチャットを開けませんでした。";
    if (!initial || previous.roomSaving || previous.bindingGroup) return;
    const release = () => {
      if (shared(sidebarHeld)?.token === req.token) setShared(sidebarHeld, null);
    };
    const apply = (c, data) => {
      if (!current() || previous.roomSaving || previous.bindingGroup ||
          sidebarScope(this.host, data) !== req.scope) return;
      const next = resolve(data);
      if (!next || (req.groupHome && !groupHomeChat(this.data, req.groupHome)) ||
          (req.allowMain && this.tabs && !windowChatScope(data, this.tabs).allowed.has(next.id))) {
        if (req.allowMain) this.error = "このチャットを開けませんでした。";
        return;
      }
      const same = previous === this && this.mode === "home" && this.cid === next.id;
      this.fleet.switchHost(this, c);
      if (embedded() && !this.tabs) setShared("bots.railHost", { key: this.host.key, change: nonce() });
      if (!same || req.mode === "chat") this.select(c, next.id, null, { restored: !!req.parent, chats: !!req.effect?.chats });
      else {
        this.panel = 1;
        this.toEnd = true;
        this.rememberSidebarVisit();
        if (next.kind === "home") this.revisitHome(c);
        this.sidebarFlash = req.token;
        c.spawn(async (ctx) => {
          await ctx.sleep(350);
          if (this.sidebarFlash === req.token) this.sidebarFlash = null;
          ctx.notify();
        });
        if (this.page) {
          this.page = 0;
          this.reload(c);
        } else this.scroll.scroll_to_item(lastIndex(this));
      }
      const draft = req.effect?.draft;
      if (draft && draft.bot === next.bot && draft.chat === next.id && next.kind === "home" &&
          !next.closed && this.cid === next.id && this.drafts.key === draftKey(this.host,this.data,next) &&
          typeof draft.id === "string" && this.lastHomeDraft !== draft.id) {
        try {
          const key = "bots.homeDraft." + draft.id;
          const source = JSON.parse(localStorage.getItem(key) || "null");
          if (source?.key === this.drafts.key && typeof source.text === "string" && source.text &&
              Date.now() < source.until) {
            this.lastHomeDraft = draft.id;
            afterComposition(this,()=>{
              if (this.drafts.key!==source.key || this.closed || this.lastHomeDraft!==draft.id) return;
              const previousText = this.inputs.message.value();
              const text = previousText ? previousText + "\n" + source.text : source.text;
              this.drafts.edit(text);
              this.inputs.message.set_value(text);
              if (!this.drafts.dirty) {
                localStorage.removeItem(key);
                setShared("bots.homeDraftReceipt",draft.id);
              }
            });
          }
        } catch { this.error = "下書きをこの端末に保存できません。"; }
      }
      if (req.effect?.before) {
        this.page = req.effect.before;
        this.reload(c);
      }
      if (req.effect) {
        const pane = req.target?.pane && req.target.tab ? req.target : focused();
        const space = pane?.space || spaces().find((item) => item.tabs.some((tab) => tab.id === pane?.tab))?.id;
        setShared(sidebarOpened, { ...req.effect, draft:undefined, scope: req.scope, stamp: shared(sidebarIntent), at: Date.now(),
          floating: !!req.floating, pane: pane?.pane && space && sidebarKey(space, pane.tab, pane.pane) });
      }
      if (req.mode === "chat") this.beginChat();
      else if (!next.closed && !req.effect?.search) {
        const stamp = shared(sidebarIntent);
        c.spawn(async (ctx) => {
          await ctx.sleep(0);
          if (this.active && this.cid === next.id && this.mode === "home" && !this.confirm &&
              stamp === shared(sidebarIntent))
            this.inputs.message.focus();
        });
      }
      c.notify();
    };
    let immediate = true;
    const finish = (c) => {
      if ((immediate || !req.parent) && !req.effect?.before && !req.allowMain) {
        try { apply(c, this.data); } finally { release(); }
        return;
      }
      if (!current()) return release();
      c.spawn(async (ctx) => {
        try {
          const data = await this.rpc.call("snapshot", { rail: true, expectedEnvironment: this.data.environmentId,
            expectedRoot: this.data.root, chat: req.effect?.searchHit ? req.id : undefined, searchHit: req.effect?.searchHit });
          if (req.effect?.searchHit && data.verifiedSearchHit !== req.effect.searchHit.id) {
            if (current()) this.error = "検索結果の発言は開けません。";
            return;
          }
          apply(ctx, data);
        } catch (e) {
          if (current()) this.error = String(e);
        } finally {
          release();
        }
        ctx.notify();
      });
    };
    editorGuard(previous, cx, finish);
    if (previous.confirm?.save === finish) {
      previous.confirm.onCancel = release;
      setShared(sidebarHeld, { id: initial.id, scope: req.scope, token: req.token, at: req.at });
      cx.spawn(async (c) => {
        await c.sleep(Math.max(0, req.at + 20001 - Date.now()));
        release();
        c.notify();
      });
    }
    immediate = false;
    cx.notify();
  }
  openPanel(mode, id = this.cid, before = 0, groupScope = null, navigation = null, templateId = null, scheduleDraft = null, question = null) {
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
          props: { initialHost: this.host.key, shortcut: mode, groupScope, templateId,
            ...(["new","templates","import","package","auto"].includes(mode) ? { profileOrigin: profileOrigin(this) } : {}),
            ...(mode === "room" ? { requiredHost: this.host.key, origin: groupOrigin(this) } : {}) },
        });
        return;
      }
      this.error = "先に Herdr のプロジェクトを開いてください。";
      return;
    }
    const location = focused();
    const candidates = panes().filter((p) => p.mod === "bots" && space.tabs.some((t) => t.id === p.tab));
    const target = candidates.find((p) => p.pane === location?.pane) || candidates[0];
    this.health = null;
    this.menu = false;
    if (!navigation && id && !scheduleDraft && !this.tabs) this.cid = id;
    const stamp = navigation?.token || this.cancelSidebarOpen();
    setShared("bots.open", {
      host: this.host.key,
      mode,
      id,
      before,
      templateId,
      scheduleDraft,
      question,
      profileOrigin: !navigation && ["new","templates","import","package","home","auto"].includes(mode)
        ? profileOrigin(this) : undefined,
      groupScope,
      navigation,
      stamp,
      at: Date.now(),
      space: space.id,
      pane: target?.pane,
    });
    if (target) {
      run("tab.select", { id: target.tab });
      if (navigation) run("pane.focus", { pane: target.pane });
    } else run("tab.new", { name: "Bots", mod: "bots" });
    if (this.fleet.settings) closeOverlay(String(this.fleet.overlayId));
  }
  receive(cx) {
    if (this.tabs) {
      const request = shared(sidebarFloat);
      const tabs = [...windowChatScope(this.data, this.tabs).allowed].map((chat) => ({ chat }));
      const id = sidebarFloatTarget(request, this.windowKey, tabs, this.cid,
        this.sidebarScope, this.navigationStamp, Date.now());
      if (!id || !this.ready || this.offline) return;
      setShared(sidebarFloat, null);
      this.finishSidebarOpen(cx, { ...request, id, floating: true });
      return;
    }
    const req = shared("bots.open");
    if (!this.active || !req) return;
    if (Date.now() - req.at > 20000 || req.stamp !== shared(sidebarIntent)) {
      setShared("bots.open", null);
      return;
    }
    const focus = focused();
    if (!focus || focus.space !== req.space || (req.pane && req.pane !== focus.pane)) return;
    if (props()?.pane && focus.pane !== props().pane) return;
    if (!panes().some((p) => p.pane === focus.pane && p.mod === "bots")) return;
    // Only the focused tab consumes the sidebar request. Switch here, after
    // rendering, so the destination doesn't drop the pending open action.
    const dest = req.host ? this.fleet.panels.find((p) => p.host.key === req.host) : this;
    const requestKey = req.navigation?.token || req.at;
    if (!dest?.ready || dest.offline || requestKey === dest.handled) return;
    dest.handled = requestKey;
    setShared("bots.open", null);
    if (this.roomSaving || this.bindingGroup) return;
    if (req.profileOrigin && JSON.stringify(profileOrigin(dest)) !== JSON.stringify(req.profileOrigin)) {
      this.error = "実行先が変更されました。もう一度開いてください。";
      cx.notify();
      return;
    }
    if (req.navigation) dest.finishSidebarOpen(cx, { ...req.navigation, mode: req.mode,
      target: { pane: focus.pane, tab: focus.tab } });
    else {
      this.fleet.switchHost(dest, cx);
      localStorage.setItem("activeHost", dest.host.key);
      editorGuard(dest, cx, (ctx) => {
        if (req.stamp === shared(sidebarIntent)) dest.openRequest(ctx, req);
      });
    }
    cx.notify();
  }
  openRequest(c, req) {
    if (req.question) {
      const target=questionTarget(this.data,req.question,this.host.key,shared("bots.questionRoutes")||{});
      if (target?.chat.id===req.id) this.select(c,req.id,target.item.id);
      else this.error="質問が変更されています。最新の仕事を確認してください。";
      c.notify();
      return;
    }
    if (req.id) {
      this.select(c, req.id);
      if (req.before) {
        this.page = req.before;
        this.reload(c);
      }
    }
    if (req.scheduleDraft && req.profileOrigin && req.mode === "home") appendHere(this,req.id,req.scheduleDraft.bot,req.scheduleDraft.text);
    if (req.mode === "connectors") {
      openConnectors(this, c);
    } else if (req.mode === "github") {
      openGitHub(this, c);
    } else if (["new", "templates", "import", "package"].includes(req.mode)) {
      this.createFrom(req.mode, c, req.templateId);
      this.reload(c);
    } else if (req.mode === "room") this.beginGroup("room.create", req.groupScope);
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
    discardGroupImages(this);
    this.groupImageSources=null;
    this.clipboardMenu=null;
    this.inputs.message = input;
    if (this.rewinding) this.rewinding.hidden=true;
    this.rewinding=this.rewindStates?.get(key) || null;
    newCompose(this,key);
    try {
      input.set_value(this.drafts.open(key));
    } catch {
      input.set_value("");
      this.error = "下書きを復元できません。";
    }
  }
  select(cx, id, item = null, { automatic = false, restored = false, chats = false } = {}) {
    if (this.rail || this.fleet.settings) return this.openPanel("home", id);
    if (this.tabs) {
      const owned = windowChatScope(this.data, this.tabs);
      const history = !automatic && !restored && owned.history.has(id) ? id : null;
      if (!windowViewAvailable(owned, id, history) &&
          !(this.groupOpenOrigin?.chat === id && this.tabs.some((tab) => tab.chat === id))) return;
      this.windowHistoryChat = history;
    }
    if (this.threadRename) finishThreadRename(this, cx, !automatic);
    if (this.groupOpenOrigin && this.groupOpenOrigin.chat !== id) this.groupOpenOrigin = null;
    const stamp = !automatic && this.active ? this.cancelSidebarOpen() : shared(sidebarIntent);
    const row = this.data?.chats?.find((ch) => ch.id === id);
    const keepChats = chats && !this.room && this.bot?.id === row?.bot && this.sideTab === "chats";
    this.chatActions = this.chatTabMenu = "";
    this.pendingSidebarVisit = !row && !automatic && this.active ? { id, scope: this.sidebarScope, stamp } : null;
    if (this.pendingSidebarVisit) {
      const pending = this.pendingSidebarVisit;
      cx.spawn(async (c) => {
        await c.sleep(20000);
        if (this.closed || this.pendingSidebarVisit !== pending) return;
        this.pendingSidebarVisit = null;
        if (sidebarVisitAllowed(pending, this.sidebarScope, this.cid, this.navigationStamp))
          this.error = "開く会話を取得できませんでした。";
        c.notify();
      });
    }
    if (!restored && row?.tab_hidden && !row.closed && !this.offline && !this.tabs) {
      const rpc = this.rpc, origin = profileOrigin(this);
      cx.spawn(async (c) => {
        try {
          if (!origin || rpc !== this.rpc || this.closed) return;
          await rpc.call("chat.tab", { chat: id, bot: row.bot, visible: true, ...origin });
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
      this.sidebarFlash = null;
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
    closeReader(this);
    this.groupEarlier = null;
    this.groupHistoryDeferred = false;
    this.homeVisit = null;
    this.cid = id;
    this.hiddenTabs?.delete(chatScope(this) + id);
    if (this.tabs && row?.kind === "chat" && !row.closed && chatScope(this)) {
      this.localTabs ||= new Set();
      this.localTabs.add(chatScope(this)+id);
    }
    this.itemWalk = null;
    this.threadMenu = "";
    if (this.room?.main) this.showThread(this.room.id);
    this.roomAction = "";
    this.moveRoom = false;
    this.renaming = false;
    this.nextAgent = "";
    this.replyPopup = "";
    this.chatEffort = "";
    this.chatProviderDefault = false;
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
    this.focusJob = this.automation = this.jobFilter = this.jobExecution = this.jobRead = this.scheduleCard = null;
    this.runHistory=this.runDetail=this.selectedRun=this.jobOrder=this.jobMenu=this.orphanRename=null;
    this.inputs.jobSearch.set_value("");
    this.runId = this.data.runs?.find((r) => r.chat === id && r.selected)?.id || null;
    this.planChat = null;
    this.groupTurns.cancelPending();
    this.dock = false;
    this.workerHeld = this.workerHover = this.workerDetail = this.workerStopAttempt = null;
    this.past = false;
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
    this.itemReturn=null;
    this.openedItemUid=null;
    this.itemOpening=!!item;
    this.itemHistoryFailed=false;
    this.itemWorkerHover=this.itemPreviewFile=null;
    this.itemLinkExpanded=false;
    this.options = false;
    this.sideTab = keepChats ? "chats" : "home";
    this.searchItems = false;
    this.itemHistoryLimit = 50;
    this.openedItemPanel = null;
    resetItems(this);
    this.browse = this.connectors = null;
    if (!keepChats) {
      this.chatList = null;
      this.inputs.chatSearch.set_value("");
    }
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
    const history = this.chat?.closed ? null : this.transcripts.lookup(this.data, this.room);
    this.groupReadyChat = history ? id : null;
    this.groupHistory = Array.isArray(history) ? null : history;
    this.data.messages = history?.messages ?? history ?? [];
    this.data.events = [];
    this.data.links = [];
    this.toEnd = true;
    if (this.data.messages.length) {
      this.scroll.scroll_to_item(lastIndex(this));
      cx.notify();
    }
    if (!this.tabs) localStorage.setItem(this.key("selected"), id);
    if (this.active) this.rememberSidebarVisit();
    this.reload(cx);
  }

  get itemKey() { return panelKey(this); }

  itemsShown(cx) {
    // Mark only through the rendered snapshot, once per visible Bot list.
    const key=this.itemKey, origin=profileOrigin(this), rpc=this.rpc, session=rpc.session;
    const visible=()=>!this.closed && this.active && this.ready && !this.rail && !this.fleet.settings && !this.tabs &&
      !this.room && !this.item && this.mode==="home" && (this.sideTab||"home")==="home" && !this.offline &&
      window()?.active && props()?.pane && focused()?.pane===props().pane && this.itemKey===key &&
      rpc===this.rpc && session===rpc.session && !this.bot?.shareViewer;
    if (!key || !origin || !visible()) return;
    const botId=this.bot?.id, through=openedRange(this,key,botId);
    if (!through) return;
    cx.spawn(async c=>{
      await c.sleep(0);
      if (!visible() || this.openedItemPanel!==key) {
        if (this.openedItemPanel===key) this.openedItemPanel=null;
        return;
      }
      try { await rpc.call("bots.items.owner.opened",{...origin,botId,seenEventId:"e"+through}); }
      catch (err) {if (visible()) {this.error=String(err);c.notify();}}
    });
  }

  rememberItem(id) {
    const key=this.itemKey;
    if (!key || this.rail) return;
    const x=id && this.data.items.find(x=>x.id===id);
    if (id ? !x?.uid : !this.openedItemUid) return;
    this.itemMemory.delete(key);
    if (x?.uid) this.itemMemory.set(key,x.uid);
    if (this.itemMemory.size>64) this.itemMemory.delete(this.itemMemory.keys().next().value);
    try { saveOpenItem(localStorage,key,x?.uid || null,id ? undefined : this.openedItemUid); }
    catch { this.error="開いた仕事を保存できません。"; }
    this.openedItemUid=x?.uid;
    this.restoreItemLater=false;
  }

  restoreItem() {
    if (this.rail || !this.bot || this.item || this.mode !== "home") return false;
    if (this.offline || !this.itemKey || !this.data.items) {this.restoreItemLater=true;return false;}
    const key=this.itemKey;
    let uid=this.itemMemory.get(key);
    if (!uid) try { uid=remembered(localStorage,key); } catch {this.restoreItemLater=true;return false;}
    this.restoreItemLater=false;
    if (!uid) return false;
    const target=this.data.items.find(x=>x.uid===uid);
    if (!target || target.retired_bot || !this.data.bots.some(b=>b.id===target.bot && !b.archived)) {
      if (this.ready && !this.opening) {
        if (this.itemMemory.get(key)===uid) this.itemMemory.delete(key);
        try { saveOpenItem(localStorage,key,null,uid); } catch {}
      } else this.restoreItemLater=true;
      return false;
    }
    this.item=target.id;
    this.itemMemory.set(key,uid);
    if (this.itemMemory.size>64) this.itemMemory.delete(this.itemMemory.keys().next().value);
    this.openedItemUid=uid;
    this.itemOpening=true;
    openComment(this,target.id);
    return true;
  }

  detail(cx, id, walk = null) {
    this.itemWalk = walk;
    this.itemWalkUids=walk && new Map(this.data.items.map(x=>[x.id,x.uid]));
    this.itemHistoryFailed=false;
    this.itemReturn=null;
    this.itemOpening=true;
    this.itemMenu=null;
    this.itemHistoryLimit=50;
    this.itemPreviewFile=null;
    this.itemDetailScroll.scroll_to_item(0);
    this.itemLinkExpanded=false;
    this.itemWorkerHover=null;
    this.openedItemUid=null;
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
    const row=this.data.items.find(x=>x.id===id);
    if (row?.state==="waiting") this.inputs.reason.set_value(row.reason);
    this.reload(cx);
  }

  beginChat() {
    this.nextAgent = "";
    this.chatEffort = "";
    this.chatProviderDefault = false;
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
    const stamp = this.cancelSidebarOpen();
    editorGuard(this, cx, (c) => {
      if (stamp !== shared(sidebarIntent)) return;
      if (this.mode === "edit" || this.mode === "connectors") this.dismiss();
      next(c);
    });
  }
  beginGroup(action = "room.create", scope = props()?.groupScope, existing = this.parentRoom) {
    if (this.roomSaving || this.bindingGroup) return;
    const room = action === "room.create" ? null : existing;
    this.groupRetry=null;
    if (action !== "room.create" && !room) return;
    this.roomAction = action;
    this.groupDraftRoom = room;
    this.groupDraftOrigin = groupOrigin(this);
    this.groupPickOrigins = new Map();
    this.groupScope = action === "room.create" ? (scope ?? groupWindowScope(this)) : null;
    this.groupPurposes = new Map();
    this.groupPurposeHosts = new Set();
    this.groupSaved = false;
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
    this.groupFilterUsed = this.groupSearchFocused = false;
    this.error = "";
    this.editingRemoval = this.removingGroup = this.roomExtras = this.menu = false;
    this.replyPopup = "";
    this.mode = "room";
    this.panel = 1;
    this.groupFocusPending = this.editorFocus.is_focused() || !this.fleet.settings;
    if (this.fleet.settings) {
      name.focus();
      name.set_selected_range({ start: 0, end: name.value().length });
    } else this.editorFocus.focus();
  }
  edit(profile) {
    this.projectTransfer=this.pendingTransfer=null;
    this.creationEntry = "";
    this.transferPreview = this.transferCopied = false;
    this.settingsScroll.scroll_to_item(0);
    this.template = this.offerSeed = this.proposalTarget = this.proposalSource = null;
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
    if (!profile) this.agentOptions = this.data?.choices?.agents;
    this.agent = profile?.agent || this.data?.choices?.defaultAgent || "codex";
    this.chooseDefault = !profile;
    this.hostChange = this.serverTicket = null;
    this.hostPick = this.offerSetup = null;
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
    for (const k of ["name", "role", "memory", "project", "model", "folder", "template", "watches", "does", "reports"])
      this.inputs[k].set_value(profile?.[k] || "");
    startEditor(this, profile);
    if (!profile && !checking()) {
      if (this.agentOptions) this.inputs.name.focus();
      else { this.awaitingName = this.editorOrigin; this.editorFocus.focus(); }
    }
  }
  createFrom(mode, cx, templateId = null) {
    this.fleet.waitingHost = null;
    this.edit(null);
    this.creationEntry = mode;
    if (!this.agentOptions) this.reload(cx);
    try { this.nudgeDismissed = localStorage.getItem("bots.importHintDismissed") === "1"; }
    catch { this.nudgeDismissed = false; }
    if (mode === "templates") openTemplates(this, cx, templateId);
    if (mode === "import" || mode === "package") page(this, mode);
    if (mode === "import") {
      this.inputs.name.focus();
      discoverImports(this, cx);
    }
    if (mode === "new" && !this.nudgeDismissed && this.fleet.panels.every((p) => p.ready && !p.data.bots.length))
      discoverImports(this, cx, true);
  }
  moveDraft(target, cx, deadline = null) {
    if (this === target) return popup(this, "");
    if (this.pendingTransfer) {
      this.error = "この作業場所のホストで作成してください。";
      return popup(this, "");
    }
    if (this.fromOffer && (!offerValid(this.proposalSource) || !offerValid(this.proposalTarget) || !offerRoute(target))) {
      this.error = "作成提案のホストを確認してください。";
      return popup(this, "");
    }
    if (this.busy || this.pictureLoading || !sameEditor(this)) return;
    if (this.importFolder || this.parts || this.portrait || this.importFrom || this.inputs.oldReply.value() ||
      this.importPaths.length || (this.inputs.source.value() && this.inputs.source.value() !== this.importChoice?.path)) {
      this.error = "取り込んだ資料や画像は元のホストでのみ使えます。";
      return popup(this, "");
    }
    if (["edit", "new", "templates"].includes(target.mode)) {
      this.error = "移動先の編集中の設定を閉じてください。";
      return popup(this, "");
    }
    if (hostPinned(this) || !this.fleet.panels.includes(target) || target.offline || !target.ready || target.busy) return;
    const source = this;
    const origin = profileOrigin(target);
    if (!origin) { this.error = "移動先を確認できません。"; return; }
    loadHostChoices(source,target,cx,(snapshot,c) => {
      if (target.busy || !["home","settings"].includes(target.mode) || source.pictureLoading) {
        source.error = "移動先を開いているため切り替えられません。処理が終わってからもう一度選択してください。";
        return;
      }
      target.data.createProtocol = snapshot.createProtocol;
      target.data.wslHost = snapshot.wslHost;
      target.data.choices = snapshot.choices;
      target.data.folders = snapshot.folders;
      target.data.projects = snapshot.projects;
      target.agentOptions = snapshot.choices.agents;
      if (source.fromOffer && (snapshot.offerProtocol !== 1 || !offerValid(source.proposalSource) ||
          !offerValid(source.proposalTarget) || !offerRoute(target))) {
        source.error = "提案の作成先を確認してください。";
        return;
      }
      target.createFrom(source.editorPage || "new", c);
      transferOffer(source,target);
      for (const k of ["name", "role", "memory", "idle"]) {
        if (k === "name" && source.importChoice && source.inputs.name.value() === source.sourceName) continue;
        target.inputs[k].set_value(source.inputs[k].value());
      }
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
      moveCreation(source, target);
      source.popup = "";
      source.mode = source.fleet.settings ? "settings" : "home";
      source.fleet.switchHost(target, c);
      target.editorFocus.focus();
    },deadline);
  }

  loadEditor(cx, section = "") {
    if (this.mode === "edit" && this.profile?.id === this.bot?.id) {
      if (leaveNotes(this, cx, (c) => this.loadEditor(c, section))) return;
      if (section === "looks") popup(this, section);
      else if (section === "review-tidy") { page(this, "tidy"); openTidyReview(this, cx); }
      else page(this, section);
      return;
    }
    const cid = this.cid;
    const origin = profileOrigin(this), botId = this.bot.id;
    if (!origin) { this.error = "実行先を確認できません。"; return; }
    this.request(cx, "profile", { bot: botId, toolSummary: true, requesterRoutes: true, ...origin }, (p, c) => {
      if (this.cid !== cid || this.bot?.id !== botId || p.id !== botId ||
        JSON.stringify(profileOrigin(this)) !== JSON.stringify(origin)) return;
      this.edit(p);
      this.editorFocus.focus();
      if (section === "looks") popup(this, section);
      else if (section === "review-tidy") { page(this, "tidy"); openTidyReview(this, c); }
      else if (section) page(this, section);
    });
  }
  dismiss() {
    if (this.mode==="auto") this.jobFilter=this.jobExecution=this.jobRead=this.focusJob=null;
    if (this.mode==="transfer") this.projectTransfer=null;
    if (this.mode==="projects") this.projectAdmission=this.projectDraft=null;
    if (this.pendingTransfer && resumeTransfer(this)) {
      this.popup="";
      this.error="";
      return;
    }
    if (this.mode === "room" && (this.roomSaving || this.bindingGroup)) return;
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
    const gear = this.mode === "edit" && this.panelSettingsBot === chatScope(this);
    this.panelSettingsBot = null;
    this.mode = this.fleet.settings ? "settings" : "home";
    this.error = "";
    this.panel = gear ? 2 : 1;
    if (gear) this.panelSettingsFocus.focus();
  }
  toggle(cx, b, field) {
    this.request(cx, "bot.toggle", { bot: b.id, field, ...profileOrigin(this) });
  }
  commit(cx) {
    if (this.busy || this.hostChange || this.controlQueue?.saving || this.pictureDelay || this.pictureLoading) return;
    const p = this.profile;
    const origin = profileOrigin(this);
    if (!sameEditor(this) || !origin) {
      this.error = "接続先が変わりました。設定を開き直してください。";
      return;
    }
    if (p && leaveNotes(this, cx, (c) => { c.notify(); })) return;
    if (p && this.inputs.newFact.value().trim()) {
      if (this.editorPage !== "memory") page(this, "memory");
      this.memoryHistory = false;
      this.topic = null;
      submitFact(this, cx);
      return;
    }
    this.submitted = true;
    const name = this.inputs.name.value().trim();
    const conflict = name && this.data.bots.some((b) => b.id !== p?.id && b.name.trim().toLowerCase() === name.toLowerCase());
    this.takenName = conflict ? name : null;
    if (!name || (name.length > 64 && name !== p?.name) || conflict && !this.fromOffer) {
      if (this.editorPage !== "import") page(this);
      this.inputs.name.focus();
      this.error = p ? (conflict ? "この名前は使用中です。" : "名前を64文字以内で入力してください。") : "";
      cx.notify();
      return;
    }
    if (!p && !this.importFolder && this.inputs.role.value().length > 1000) {
      page(this);
      this.inputs.role.focus();
      this.error = "役割は1000文字以内で入力してください。";
      return;
    }
    if (!p && this.fromOffer) {
      for (const [key, max] of [["watches", 300], ["does", 500], ["reports", 200]]) {
        if (this.inputs[key].value().trim().length > max) {
          this.error = "提案の追加項目は" + max + "文字以内で入力してください。";
          this.inputs[key].focus();
          return;
        }
      }
    }
    if (!p && canCreate(this)) { this.error = canCreate(this); return; }
    if (!permissionRows(this).some(([id]) => id === this.permission)) {
      this.error = "Agent が変わりました。対応する権限を選び直してください。";
      if (p) page(this, "permission");
      cx.notify();
      return;
    }
    if ((this.initialSchedule.lookAround.focus || "") !== this.inputs.lookFocus.value().trim())
      this.schedule.lookAround.focus = this.inputs.lookFocus.value().trim();
    this.schedule.tidyUp.at = this.inputs.tidyAt.value().trim();
    const updates = editorChanges(this);
    const data = {
      ...origin,
      profileCreate: !p,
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
    data.name = name;
    if (!p) creationFields(this, data);
    if (!p && this.projectChoice) {
      if (!this.data.projects?.some((x)=>x.id===this.projectChoice && x.root===data.project)) {
        this.error="プロジェクトが変更されました。もう一度選んでください。";
        return;
      }
      data.expectedProject = data.projectId = this.projectChoice;
    }
    if (!Number.isInteger(data.idle) || data.idle < 0 || data.idle > 1440) {
      this.error = "接続の保持時間は0～1440分で入力してください。";
      return;
    }
    const editor = this.editorOrigin;
    const save = (c) => {
      if (!sameEditor(this) || this.editorOrigin !== editor) return;
      if (!p && this.fromOffer && saveOffer(this,c,data)) return;
      this.request(c, "bot.save", data, (r, a) => {
        if (!sameEditor(this) || this.editorOrigin !== editor) return;
        if (!p && resumeTransfer(this,r,a)) return;
        if (!p && (this.fleet.settings || this.tabs) && !data.fromOffer) {
          if (r.chat && spaces().some((s) => s.active)) {
            if (this.tabs) this.dismiss();
            this.openPanel("home", r.chat);
          } else {
            notify({ title: name + " を作成しました", body: "サイドバーからホームを開けます。" });
            this.dismiss();
          }
        } else if (this.fleet.settings) this.dismiss();
        else this.select(a, p || data.fromOffer ? this.cid : r.chat);
      });
    };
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
      this.confirm = { message: pausePrompt, yes: "一時停止", save };
    } else if (p && (p.agent !== data.agent || p.model !== data.model)) {
      this.confirm = {
        message:
          "ホームの Agent と新規会話の既定値を変更します。新しいセッションに直近の発言を引き継ぎますか？",
        save,
      };
    } else save(cx);
  }

  sendSide(cx, question, raw, draft, state) {
    if (this.busy || this.sidePlacement) {
      this.error = "分岐または送信の処理が終わってから操作してください。";
      cx.notify();
      return;
    }
    if (state.files.length || this.inputs.message.tokens().length ||
        /\]\(orca-(?:paste|attachment|agent):[^)]+\)/i.test(raw)) {
      this.error = "分岐の質問はテキストだけ送れます。添付と参照を外してください。";
      cx.notify();
      return;
    }
    const source = this.chat;
    const origin = groupOrigin(this);
    if (!origin || !source) {
      this.error = "分岐元の保存先を確認できません。";
      cx.notify();
      return;
    }
    if (this.data.forkAvailability?.chat === source.id && this.data.forkAvailability.allowed === false) {
      this.error = "GitHub 専用の会話は分岐できません。";
      cx.notify();
      return;
    }
    const expectedSource = this.data.forkAvailability?.source;
    const previous = this.sideSubmission;
    const retry = previous?.draft === draft && previous.question === question &&
      previous.chat === source.id && previous.root === origin.expectedRoot &&
      previous.environment === origin.expectedEnvironment;
    // If the last reply was rewound, only an existing nonce can still succeed.
    if (this.data.forkSourceProtocol && (expectedSource?.chat !== source.id ||
        expectedSource.agent !== source.agent || !(Number.isSafeInteger(expectedSource.throughItemId) ||
          retry && expectedSource.throughItemId === null))) {
      this.error = "分岐元の返答を確認できません。会話を読み込んでから再度お試しください。";
      cx.notify();
      return;
    }
    const at = focused();
    const stamp = this.navigationStamp;
    const scope = this.sidebarScope;
    const rpc = this.rpc;
    const current = () => !this.closed && this.active && this.rpc === rpc && this.cid === source.id &&
      this.mode === "home" && !this.confirm && this.sidebarScope === scope && this.navigationStamp === stamp;
    const inPlace = () => {
      const here = focused();
      return current() && !!at && here?.space === at.space && here?.tab === at.tab && here?.pane === at.pane;
    };
    const placement = { current: inPlace, moved: !inPlace() };
    this.sidePlacement = placement;
    const nonceKey = retry ? previous.nonce : nonce();
    this.sideSubmission = { draft, question, nonce: nonceKey, chat:source.id,
      root:origin.expectedRoot, environment:origin.expectedEnvironment };
    this.error = "";
    cx.spawn(async (c) => {
      try {
        const result = await rpc.call("chat.fork", { ...origin, chat: source.id, question, nonce: nonceKey,
          ...(expectedSource ? { expectedSource } : {}) });
        if (typeof result.chat !== "string" || (question && !Number.isSafeInteger(result.message)))
          throw Error("分岐の受付を確認できません。");
        if (result.errors?.length) throw Error(result.errors.join("\n"));
        if (this.closed) return;
        if (question) {
          const deadline = Date.now() + 60000;
          const request = { ...origin, chat: source.id, destination: result.chat, id: result.message, nonce: nonceKey };
          let status;
          let delay = 100;
          do {
            if (!inPlace()) placement.moved = true;
            status = await rpc.call("chat.sideStatus", request);
            if (status.status !== "pending") break;
            await c.sleep(delay);
            delay = Math.min(delay * 2, 1500);
          } while (Date.now() < deadline && !this.closed && this.rpc === rpc);
          if (status.status !== "delivered")
            throw Error((status.error || "分岐した会話への質問の送達を確認できません。") +
              (status.status === "failed" ? " 再送は分岐した会話から行ってください。" : ""));
        }
        this.sideSubmission = null;
        if (this.closed) return;
        try {
          const input = this.inputs.message;
          if ((this.drafts.key !== draft || input.value() === raw) && this.drafts.commandSent(draft, state)) {
            this.inputs.message.set_value("");
            this.inputs.message.set_selected_range({ start: 0, end: 0 });
          }
        } catch {
          if (current()) this.error = "分岐を送信しましたが、この端末の下書きを削除できませんでした。";
        }
        if (placement.moved || !inPlace()) return;
        const panel = { host: this.host.key, binding: this.host, origin, tabs: [{
          chat: result.chat, kind: "bot", id: source.bot, name: this.bot?.name || source.title,
        }] };
        const committed = Date.now();
        await c.sleep(0);
        if (placement.moved || !inPlace() || Date.now() - committed >= 5000) return;
        const sideFocus = { chat: result.chat, space: at.space, tab: at.tab, stamp, until: committed + 60000 };
        if (this.tabs) {
          openOverlay({ mod: "bots", kind: "window", width: 0.54, height: 0.76, props: { ...panel, sideFocus } });
        } else if (at.pane && at.pane === props()?.pane) {
          run("pane.split", { direction: "right", pane: at.pane, mod: "bots", props: { ...panel, sideFocus, sizeScope:props()?.sizeScope || props()?.overlay } });
        }
      } catch (error) {
        if (current()) this.error = String(error);
      } finally {
        if (this.sidePlacement === placement) this.sidePlacement = null;
        if (!this.closed && this.rpc === rpc) this.reload(c);
        c.notify();
      }
    });
  }

  send(cx, alternate = false) {
    if (this.convertingFiles?.has(this.drafts.key)) return;
    if (this.clipboardRead?.key && this.clipboardRead.key === this.drafts.key) return;
    if (this.busy || this.editQueue || this.compose?.pending || this.compose?.stopping || queueFor(this)?.stopping || this.rewinding || !this.room && this.bot?.shareViewer || this.compose?.composing || this.compose?.paste || !this.canUseComposer()) return;
    if (this.offline || this.composerPermissions || this.composerMore) return;
    this.saveDraft();
    const draft = this.drafts.key;
    const room = this.room,
      id = this.cid,
      raw = this.inputs.message.value();
    if (!draft || draft !== draftKey(this.host, this.data, this.chat) || (this.chat?.room && !room)) return;
    const state = this.drafts.state;
    const goalScope=!room && state.goal;
    const question = !room && !goalScope && ["home", "chat"].includes(this.chat.kind) ? sideQuestion(raw) : null;
    if (!room && state.skills?.length && (question!==null || goalScope ||
        /^\s*\/(?:compact|goal)(?=\s|$)/i.test(raw) ||
        state.skills.some(row=>/^(?:plan|default)$/i.test(row.name) && raw.split(/\s/,1)[0]==="/"+row.name))) {
      this.error="この操作にはスキルを付けられません。通常の会話で送ってください。";
      cx.notify();
      return;
    }
    if (this.composerSetup?.saving && (question===null || !this.forkChoices?.has(this.composerSetup))) return;
    const switchError=!room && composerSwitchError(this,raw);
    if (switchError) { this.error=switchError; cx.notify(); return; }
    const mode=!room && composerMode(this), cmd=!room && modeCommand(this,raw);
    if (cmd) {
      const problem=modeError(this,cmd,mode);
      if (problem) { this.error=problem; cx.notify(); return; }
      if (!cmd.prompt) return changeMode(this,cx,mode,cmd.mode,()=>{
        if (this.inputs.message.value()===raw) {
          this.inputs.message.set_value("");
          this.drafts.edit("");
        }
      });
    }
    if (goalScope && !goalObjective(raw)) return;
    let refs;
    if (!room) {
      const error = goalError(this,raw) || attachmentReason(this);
      if (!goalScope && state.files.length && /^\s*\/(?:compact|goal|side|btw)(?:\s|$)/i.test(raw)) {
        this.error = "コマンドを送る前に添付を外してください。";
        cx.notify();
        return;
      }
      try {
        refs = references(raw, this);
        if (error) throw Error(error);
      } catch (e) { this.error=String(e); cx.notify(); return; }
    }
    if (question !== null) {
      if (refs.length) { this.error="分岐の質問を送る前にボットの指名を外してください。"; cx.notify(); return; }
      return this.sendSide(cx, question, raw, draft, state);
    }
    if (this.drafts.stale(room, room ? groupMembers(this) : [])) {
      this.error = "グループが変更されました。返信先から宛先を選び直してください。";
      cx.notify();
      return;
    }
    if (!room && waitForTransfers(this,cx,alternate)) return;
    if (room && state.files.length && groupImageProblem(this)) {
      this.error = groupImageProblem(this);
      cx.notify();
      return;
    }
    const body = room ? raw.trim() : goalScope ? "/goal "+goalObjective(raw) : [raw.trimEnd(), ...state.files.map((f) => "添付ファイル  " + f)].filter(Boolean).join("\n");
    if (!body.trim() && !(room && state.files.length)) return;
    const plainCommand = !state.files.length && /^\s*\/compact(?:\s|$)/i.test(raw);
    const audience = room ? audienceForDraft(raw, room, groupMembers(this), state) : null;
    const command = room ? !!audience?.command : !!goalScope || plainCommand;
    if (room && !state.files.length && !command && /^\/[^\s/]*(?:\s|$)/.test(body)) {
      this.error="このコマンドは各ボットのネイティブセッションで実行してください。";
      cx.notify();
      return;
    }
    if (command && room && !this.host.primary && !this.data.groupCompact) {
      this.error="この接続先は /compact に対応していません。各ボットのネイティブセッションで実行してください。";
      cx.notify();
      return;
    }
    if (audience?.invalid || room && command && !audience?.ids.length) {
      this.error = "返信先を確認してください。";
      cx.notify();
      return;
    }
    const destination = room ? groupOrigin(this) : individualSendOrigin(this.host, this.data);
    if (!destination) {
      this.error = "保存先を確認できません。対象の実行先の Pod を更新してから開き直してください。";
      cx.notify();
      return;
    }
    const p = {
      ...destination,
      ...(room ? groupPostFields(body, state, audience)
        : { body: command ? body : withReply(state.reply, body), members: state.members }),
      nonce: room ? groupMessageId() : nonce(),
      chat: id,
      room: room?.id,
      revision: room?.revision,
      groupId: room?.main || room?.id,
      threadId: room?.main ? room.id : undefined,
      attachments: state.files,
      ...(!room && this.host.machine && state.files.length ? uploadRoute(this) : {}),
      steer: this.bot?.follow === "steer" || (this.bot?.follow !== "queue" && !this.data.queueFollow),
    };
    if (room && p.body.length>100000) {
      this.error="本文と引用は合わせて10万文字以内にしてください。";
      cx.notify();
      return;
    }
    if (!room) {
      p.botId=this.chat.bot;
      if (goalScope) p.goalScope=goalScope;
      if (refs.length) p.references=refs;
      if (!command && state.skills?.length) {
        if (this.data.chatSkills!==1) {
          this.error="この実行先ではスキルの選択を送れません。";
          cx.notify();
          return;
        }
        p.skills=state.skills;
      }
      if (["home","chat"].includes(this.chat.kind)) {
        const here=selection(this);
        if (!here) { this.error="送信先の会話を選び直してください。"; cx.notify(); return; }
        p.expectedChat=here.expectedChat;
        const selected=selectedMode(this);
        if (selected && !goalScope) p.expectedChat.interactionVersion=selected.version;
        if (this.composerSetup?.saving && this.composerSetup.chat===id) {
          this.error="Agent の設定を保存中です。";cx.notify();return;
        }
        if (this.data.switchProtocol===1) p.stagedTarget=this.chat.staged_target ?? null;
        const problem=queueAgent(this,p);
        if (problem) {this.error=problem;cx.notify();return;}
        p.steer=primary(this,alternate).steer;
        if (!p.steer) p.delivery="queue-if-active";
        if (alternate && this.chat.running && p.steer && !goalScope) p.forceSteer=true;
      }
      if (bytes(p.body)>32000) {
        this.error="本文と引用・添付先を合わせて32,000バイト以内にしてください。";
        cx.notify();
        return;
      }
    }
    if (alternate && !p.steer && this.compose) this.compose.spent=true;
    submitChatDraft(this, cx, p, draft, state, raw, command,
      cmd ? prepareModeChange(this,mode,cmd.mode,true) : undefined);
  }

  checkReplyTarget(cx) {
    const id = this.drafts?.state.reply?.id;
    const draft = this.drafts?.key;
    if (!Number.isSafeInteger(id) || !draft || this.offline || !this.canUseComposer() ||
        this.data.messages?.some((message) => message.id === id)) return;
    const origin = individualSendOrigin(this.host, this.data);
    if (!origin || !this.rpc) return;
    const chat = this.cid;
    const revision = this.data.revision;
    const previous = this.replyTarget;
    if (previous?.draft === draft && previous.id === id && previous.revision === revision) return;
    const target = { draft, id, revision };
    this.replyTarget = target;
    cx.spawn(async (c) => {
      let available = false;
      try {
        available = (await this.rpc.call("chat.replyTarget", { ...origin, chat, id })).available === true;
      } catch {}
      if (!this.closed && this.replyTarget === target && this.cid === chat && this.drafts.key === draft) {
        target.available = available;
        c.notify();
      }
    });
  }

  render(cx) {
    if (this.document) return renderDocument(this, cx);
    receiveServer(this,cx);
    if (this.mode === "new") refreshOnReturn(this,cx,window()?.active);
    if (this.rewinding?.awaiting && !this.groupTranscriptVisible()) this.rewinding.hidden=true;
    if (!this.nav && !this.rail) watchReader(this,cx,revealPost,lastIndex);
    watchComposer(this,cx);
    watchOffers(this,cx);
    if (!this.nav && !this.rail && this.ready && this.rpc) watchRequests(this,cx,profileOrigin(this));
    this.checkReplyTarget(cx);
    if (this.sidePlacement && !this.sidePlacement.current()) this.sidePlacement.moved = true;
    if (this.groupHistoryDeferred && this.groupTranscriptVisible()) {
      this.groupHistoryDeferred = false;
      cx.spawn(async (c) => {
        await c.sleep(0);
        if (!this.closed && this.groupTranscriptVisible()) this.reload(c);
      });
    }
    watchNotes(this, cx);
    const root = this.content(cx);
    if (this.mode === "auto" && this.automation || this.fleet.settings && this.fleet.shortcut && this.mode !== "folder")
      root.on_mouse_down("left", (_, c) => c.stop_propagation());
    if (this.nav || (this.rail && !this.confirm)) return root;
    root.relative();
    if (this.confirm) {
      const confirmation = this.confirm;
      root.track_focus(this.confirmFocus).on_key_down((event, c) => confirmationKey(this, event, c));
      if (this.focusedConfirmation !== confirmation) {
        this.focusedConfirmation = confirmation;
        cx.spawn(async (c) => {
          await c.sleep(0);
          if (!this.closed && this.confirm === confirmation)
            (confirmation.cancelFirst?this.confirmCancelFocus:this.confirmFocus).focus();
        });
      }
      return root;
    }
    this.focusedConfirmation = null;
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
        ["folder", "room", "chat", "taskStart", "auto", "github", "records", "inbox", "activity", "transfer", "projects"].includes(this.mode) ||
        this.replyPopup) &&
      this.mode !== "connectors"
    ) {
      // A raw key-down is too late if Herdr already handled the window zoom.
      if (this.mode === "home" && this.chat && !this.confirm && shared("bots.chatMirrorTerminal")!==true) {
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
        const key = event.keystroke;
        if (timeKey(this,event) || historyKey(this,event,c)) {
          c.stop_propagation();
          c.notify();
          return;
        }
        if (this.mode==="auto" && this.automation && this.scheduleTitleFocused && key==="enter") {
          c.stop_propagation();
          return;
        }
        if (editing && !this.openModels && !this.confirm) {
          let handled = false;
          if (key === "escape" && this.mode === "edit" && !this.popup && memoryEscape(this)) handled = true;
          else if (key === "escape" && this.mode === "edit" && !this.popup && this.noteFocus === "role" &&
              this.editorPage === "role" && this.soulEdit) {
            if (!this.soulConflict) { this.soulEdit = false; saveSoul(this, c); this.editorFocus.focus(); }
            handled = true;
          } else if (this.popup === "looks" && this.editorFocus.is_focused() && sameEditor(this)) {
            if (key === "left" || key === "right") {
              this.face = cycleFace(this, key === "left" ? -1 : 1);
              this.emoji = this.portrait = "";
              queuePicture(this, c);
              handled = true;
            } else if (key === "enter" || key === "space") {
              closeEditor(this, c);
              handled = true;
            }
          } else if (!this.popup && this.mode === "templates") handled = templateKey(this, key, event.is_held);
          else if (!this.popup && this.mode === "edit" && this.renamingProfile && key === "escape") {
            finishName(this, c, true);
            this.editorFocus.focus();
            handled = true;
          } else if (!this.popup && this.mode === "edit" && this.editorPage === "permission" &&
            sameEditor(this) && ["left","right","up","down"].includes(key)) {
            const choices = permissionRows(this);
            const index = choices.findIndex(([id]) => id === this.permission);
            const next = (index + (["right","down"].includes(key) ? 1 : -1) + choices.length) % choices.length;
            if (choices[next]) {
              this.permission = choices[next][0];
              this.profilePermissionFocus.focus();
              changeControl(this, c, { permission: this.permission === "standard" ? null : this.permission });
            }
            handled = true;
          } else if (this.editorPage === "import" && this.profileNameFocus && key === "tab" &&
              !this.inputs.name.value() && !this.importSorting && !this.typedImportName) {
            const suggested = sourceName(this.inputs.source.value());
            if (suggested) { this.inputs.name.set_value(suggested); handled = true; }
          }
          if (handled) { c.stop_propagation(); c.notify(); return; }
        }
        if (readerKey(this,event,c)) { c.stop_propagation(); c.notify(); return; }
        if (chatTabKey(this,event,c)) { c.stop_propagation(); return; }
        const step = appearanceStep(event.keystroke);
        if (this.mode === "home" && this.chat && !this.confirm && shared("bots.chatMirrorTerminal")!==true && typeof step === "number") {
          resizeChat(this, step);
          c.stop_propagation();
          c.notify();
          return;
        }
        if (mentions && ["tab", "up", "down", "escape", "enter"].includes(event.keystroke)) {
          c.stop_propagation();
          return;
        }
        if ((editing || this.mode==="projects") && !this.confirm && environmentKey(this,event.keystroke,c)) {
          c.stop_propagation();
          c.notify();
          return;
        }
        if (event.keystroke === "escape") {
          if (this.mode === "home" && this.scheduleCard) {
            this.scheduleFocus.focus();
            this.scheduleCard=null;
            c.stop_propagation();
          }
          else if (this.mode === "home" && this.sideTab === "chats" && this.chatSearchFocused && this.inputs.chatSearch.value()) {
            clearChatSearch(this);
            c.stop_propagation();
          }
          else if (this.chatTabMenu) this.chatTabMenu = "";
          else if (this.chatActions) this.chatActions = "";
          else if (finishThreadRename(this, c, false, true)) c.stop_propagation();
          else if (this.messageMenu) this.messageMenu = null;
          else if (this.showAppearance) this.showAppearance = false;
          else if (this.mode==="home" && this.editQueue) { cancelQueue(this); c.stop_propagation(); }
          else if (this.alternatives.get(this.activeAlternative)?.value())
            this.alternatives.get(this.activeAlternative).set_value("");
          else if (this.composerMore) this.composerMore = false;
          else if (this.mode === "home" && this.item && ["calendar", "customTime", "later", "state"].includes(this.picker)) {
            if (this.picker === "calendar" && this.snoozeSlots) this.snoozeSlots = false;
            else this.picker = { calendar: "customTime", customTime: "later", later: "state", state: "" }[this.picker];
          }
          else if (this.threadMenu) this.threadMenu = "";
          else if (this.composerPermissions) this.composerPermissions = false;
          else if (this.openModels==="composerModel" && (this.composerModelEditing || this.modelSearchEditing && !this.permissionMenu && !this.manualModel)) return;
          else if (this.openModels) closeModels(this);
          else if (this.dock) {
            this.dock = this.past = false;
            this.workerHeld = this.workerHover = this.workerDetail = null;
            this.watchWorkers(c);
            c.stop_propagation();
          }
          else if (this.mode === "projects") { if (!this.busy && !leaveProject(this,c,()=>this.dismiss())) this.dismiss(); }
          else if (this.mode === "folder") this.dismiss();
          else if (this.mode === "activity") this.mode = "inbox";
          else if (["records", "inbox"].includes(this.mode)) this.dismiss();
          else if (this.mode === "github") {
            const g = this.github;
            if (g.scope && g.busy) return;
            if (g.review) g.review = null;
            else if (g.picking && !g.scope?.requesterOnly) g.picking = null;
            else if (g.assign || g.pick) g.assign = g.pick = false;
            else if (g.scope) g.scope.back(c);
            else this.dismiss();
          } else if (this.mode === "auto") {
            if (this.autoPage === "create") endSchedule(this);
            else if (this.focusJob || this.autoPage !== "list") {
              this.jobRead = this.jobExecution = this.focusJob = null;
              this.autoPage = "list";
            } else this.dismiss();
          } else if (this.mode === "chat" && this.chatExtra) {
            this.chatExtra = false;
            this.inputs.chatAgentSearch.focus();
          } else if (this.mode === "room" && this.editingRemoval)
            this.removingGroup = this.editingRemoval = false;
          else if (["room", "chat", "transfer"].includes(this.mode) && !this.busy) this.dismiss();
          else if (this.replyPopup) this.replyPopup = "";
          else if (editing) closeEditor(this, c);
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

  updateTerms() {
    this.terms = this.host.primary
      ? terminals().filter((t) => !t.address?.includes("/"))
      : this.host.machine
        ? terminals()
            .filter((t) => t.address?.startsWith(this.host.machine + "/"))
            .map((t) => ({ ...t, address: t.address.slice(this.host.machine.length + 1), remote: t.address }))
        : [];
  }

  content(cx) {
    const t = theme();
    this.updateTerms();
    this.acknowledgeSidebarWindowProbe(cx);
    this.observeSidebarFocus(cx);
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
      (this.tabs ? shared(sidebarFloat)?.destinations?.[this.windowKey] : shared("bots.open")) &&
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
    if (this.groupOpenOrigin && this.mode==="home" && (this.error || this.windowUnavailable || this.offline)) {
      const target=this.groupOpenOrigin;
      root.child(button("retry-saved-group","作成したグループを開くのを再試行",(c)=>retryGroupOpen(this,c,target)));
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
    if (this.tabs) {
      const tabs = windowBar(this);
      if (this.mode === "home" && (this.width >= 610 || this.panel !== 0) && this.ready &&
          !this.offline && this.data.features?.bots !== false && groupAvailable(this))
        tabs.child(button("window-new-group", "＋", () => openNewMenu(this)).tooltip("新規グループ"));
      root.child(tabs);
      if (this.windowUnavailable) return root.child(small(this.windowUnavailable).p(8));
    }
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
    const githubWaitPill=githubPill(this);
    if (githubWaitPill) root.child(githubWaitPill);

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
              .when(typeof q.restoreFiles==="boolean", el=>el.child(
                button("rewind-workspace",(q.restoreFiles?"☑ ":"☐ ")+"作業ファイルも巻き戻す",c=>{
                  q.restoreFiles=!q.restoreFiles;
                  c.notify();
                })))
              .when(typeof q.skip === "boolean", (el) => el.child(
                button("skip-confirm", (q.skip ? "☑ " : "☐ ") + "今後は確認しない", () => {
                  q.skip = !q.skip;
                })))
              .child(
                row()
                  .child(
                    button("cancel", q.cancel || "戻る", (c) => this.cancelConfirmation(c))
                      .when(!!q.cancelFirst,(el)=>el.track_focus(this.confirmCancelFocus).tab_index(0)
                        .when(this.confirmCancelFocus.is_focused(),(item)=>item.bg(t.selected))
                        .on_key_down((event,ctx)=>{
                          if (event.keystroke!=="enter" && event.keystroke!=="space") return;
                          ctx.stop_propagation();
                          if (!event.is_held) this.cancelConfirmation(ctx);
                          ctx.notify();
                        })),
                  )
                  .when(!!q.other, (el) => el.child(button("alternate", q.alternate, (c) => {
                    this.confirm = null;
                    q.other(c);
                  })))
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
    if (this.mode === "projects") return root.child(col().flex_1().items_center().justify_center()
      .child(admissionDialog(this,()=>{ if (!this.busy) this.dismiss(); })));
    if (this.mode === "transfer") return root.child(transferDialog(this));
    if (this.mode === "folder") return root.child(folderDialog(this));
    if (this.mode === "taskStart") return root.child(taskView(this));
    if (this.mode === "room") return root.child(groupDialog(this, cx));
    if (
      this.mode === "chat" &&
      this.chat &&
      (this.chatExtra || this.room || this.chat.kind === "worker" || this.chat.kind === "auto")
    )
      return root.child(newChat(this));
    const connecting = this.mode === "connectors" && !!this.connectors;
    if (connecting && (this.fleet.settings || this.width < 708 || !this.chat || this.connectors.add))
      return root.child(connectors(this, this.connectors));
    if (this.mode === "github" && !this.offline) return root.child(github(this));
    if (this.mode === "auto") return root.child(automations(this,cx));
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
    const hideRight = !narrow && this.mode === "home" && !this.item && panelClosed(this);
    if (hideRight) this.right = 0;
    this.middle = narrow
      ? this.width
      : this.width - (integrated && !this.tabs ? 0 : this.width >= 1120 ? 260 : 210) - this.right;
    if (narrow)
      root.child(
        row()
          .p(5)
          .children(
            ["Bots", "会話", "仕事"].map((s, n) =>
              button(
                "tab-" + n,
                s,
                () => showConversationPanel(this, n),
                this.panel === n ? "selected" : "quiet",
              ),
            ),
          ),
      );
    const body = h_flex().items_stretch().flex_1().min_h(0);
    if (((!integrated || this.tabs) && !narrow) || (narrow && this.panel === 0)) body.child(sidebar(this, cx));
    if (!narrow || this.panel === 1)
      body.child(
        this.mode === "records" && this.chat
          ? records(this)
          : this.mode === "inbox" || this.mode === "activity"
            ? inbox(this)
            : conversation(this).when(!!this.sidebarFlash, (el) => el.border_1().border_color(t.accent)),
      );
    if (!hideRight && (!narrow || this.panel === 2) && this.bot && ["home", "chat"].includes(this.mode))
      body.child(work(this, cx));
    if (this.mode === "edit") body.child(rightFrame(this, editor(this, true)));
    if (connecting) body.child(rightFrame(this, connectors(this, this.connectors, true)));
    return root.child(
      this.tabs ? body.id("floating-content").on_mouse_down("left", (_, c) => c.stop_propagation()) : body,
    );
  }
}
