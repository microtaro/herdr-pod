import { projectSettings } from "./project-admission.js";
import { sessionBrowser, loadSource, clearPage } from "./session-browser.js";
import { placeBrowser, loadPlaces } from "./place-browser.js";
import { workChoices, workRow } from "./work-intro.js";
import { profileOrigin } from "./profile.js";
import { serversPage, refreshMachines } from "./servers.js";
import { lanPage, loadLan } from "./lan.js";
import { beginFolder } from "./folders.js";
import { div } from "gpui-kit";
import { run, shared, openOverlay, closeOverlay, layouts, props } from "herdr";
import { row, col, card, fill, button, small, clip, title, scroll, avatar, line, theme } from "./ui.js";
import { registry, providers, accountGroups, connectorSummary } from "./connector-catalog.js";
import { heights } from "./preferences.js";
import { appearance, setAppearance } from "./display.js";
import { page } from "./editor-parts.js";
import { openGitHub, resumeGitHub } from "./github.js";
import { applyGroupInventory } from "./remote-members.js";

// Herdr's Settings sections are fixed. The palette and the sidebar both open
// this dialog, including when there is no space, bot or chat yet.
export function openModSettings() {
  run("mod.open", { name: "bots" });
}

// Herdr always consumes Esc in a dialog. Give the nested editor its own
// temporary window and reopen the originating settings section on return.
function settingsEditor(fleet, p, shortcut, botId) {
  if (fleet.openingProfile || p.busy || p.offline) return;
  const id = String(fleet.overlayId);
  openOverlay({
    kind: "window",
    mod: "bots",
    width: 760,
    height: 620,
    props: { initialHost: p.host.key, shortcut, botId, returnSection: fleet.section,
      profileOrigin: ["profile","new","projects","auto","github"].includes(shortcut) ? profileOrigin(p) : undefined },
  });
  closeOverlay(id);
}

export function loadSettings(panel, cx) {
  if (panel.loadingSettings) {
    panel.settingsPending = true;
    return;
  }
  panel.loadingSettings = true;
  cx.spawn(async (c) => {
    try {
      const inventory = await panel.rpc.call("bots.connectors.inventory");
      if (panel.mode === "auto") {
        const origin = profileOrigin(panel), rpc = panel.rpc;
        if (!origin || inventory.environmentId !== origin.expectedEnvironment || inventory.root !== origin.expectedRoot)
          throw Error("予定の実行先を確認して開き直してください。");
        const jobs = await rpc.call("snapshot", origin);
        if (panel.closed || panel.rpc !== rpc || panel.mode !== "auto") return;
        if (jobs.environmentId !== origin.expectedEnvironment || jobs.root !== origin.expectedRoot ||
            JSON.stringify(profileOrigin(panel)) !== JSON.stringify(origin))
          throw Error("予定の保存先が変わりました。");
        Object.assign(panel.data, jobs);
      }
      const background = panel.ready && !panel.offline && !panel.refreshPage;
      panel.refreshPage = false;
      applyGroupInventory(panel.data, inventory);
      panel.ready = true;
      panel.offline = false;
      if (panel.mode==="connectors" || panel.mode==="github") resumeGitHub(panel,c);
      panel.inventoryError = "";
      const fleet = panel.fleet;
      if (fleet.section === "history") loadSource(panel, c, background);
      if (fleet.section === "places") loadPlaces(panel, c, undefined, "", background);
      if (panel.host.primary) {
        fleet.syncServers(inventory.servers, c);
        if (fleet.section === "servers" && !fleet.machines) refreshMachines(fleet, c);
        if (fleet.section === "lan") loadLan(panel, c);
      }
      if (!panel.closed && !fleet.waitingHost && fleet.shortcut && !fleet.started && fleet.active === panel) {
        const pinned = props()?.profileOrigin || props()?.origin;
        if (["profile","new","import","templates","package","projects","auto","github"].includes(fleet.shortcut) && pinned &&
            (pinned.expectedEnvironment !== panel.data.environmentId || pinned.expectedRoot !== panel.data.root)) {
          panel.error = "実行先が変更されました。ボットを選び直してください。";
          return;
        }
        fleet.started = true;
        if (fleet.shortcut === "projects") {
          const origin=profileOrigin(panel), rpc=panel.rpc;
          if (!origin) throw Error("実行先を確認してください。");
          const rows=await rpc.call("project.list",origin);
          if (panel.closed || fleet.active!==panel || panel.rpc!==rpc ||
              JSON.stringify(profileOrigin(panel))!==JSON.stringify(origin)) return;
          panel.data.projects=rows;
          projectSettings(panel,c);
        } else if (fleet.shortcut === "github") openGitHub(panel, c);
        else if (fleet.shortcut === "profile") {
          const bot = panel.data.bots.find((b) => b.id === fleet.shortcutId);
          if (bot) openProfile(fleet, panel, bot, c);
          else panel.error = "ボットが見つかりません";
        } else if (
          ["auto", "room", "folder", "new", "templates", "import", "package"].includes(fleet.shortcut)
        )
          openEditor(fleet, panel, c, fleet.shortcut);
      }
    } catch (e) {
      panel.inventoryError = String(e);
      panel.offline = true;
    } finally {
      panel.loadingSettings = false;
      if (panel.settingsPending) {
        panel.settingsPending = false;
        loadSettings(panel, c);
      }
      c.notify();
    }
  });
}

function openProfile(fleet, p, bot, cx) {
  if (fleet.openingProfile || p.busy || p.offline) return;
  fleet.openingProfile = true;
  p.error = "";
  cx.spawn(async (c) => {
    try {
      const section = fleet.section, rpc = p.rpc, origin = profileOrigin(p);
      if (!origin) throw Error("接続先を確認してから開き直してください。");
      const profile = await rpc.call("profile", { ...origin, bot: bot.id, toolSummary: true, requesterRoutes: true, editor: true });
      if (rpc !== p.rpc || JSON.stringify(profileOrigin(p)) !== JSON.stringify(origin) || profile.id !== bot.id) return;
      if (fleet.section !== section || p.offline || !p.data.bots.some((b) => b.id === bot.id)) return;
      const topic = props()?.workTopic;
      if (topic && workChoices.some(([key]) => key === topic) && props()?.botId === bot.id &&
          props()?.initialHost === p.host.key) {
        if (!workRow(topic, profile, profile.workDefaults).own) return;
        p.workTopic = topic;
      } else p.workTopic = null;
      p.agentOptions = profile.choices.agents;
      p.data.folders = profile.folders;
      p.data.projects = profile.projects || [];
      fleet.active = p;
      p.edit(profile);
      if (["rename", "remove"].includes(props()?.initialPage)) page(p, props().initialPage);
      p.editorFocus.focus();
    } catch (e) {
      p.error = String(e);
    } finally {
      fleet.openingProfile = false;
      c.notify();
    }
  });
}

function openEditor(fleet, p, cx, mode) {
  const section = fleet.section;
  const creates = ["new", "templates", "import", "package", "auto"].includes(mode);
  const origin = mode === "room" || mode === "folder" ? props()?.origin : creates ? profileOrigin(p) : null;
  if (creates && !origin) {
    p.error = "実行先を確認してから開き直してください。";
    return;
  }
  p.request(cx, "snapshot", { editor: true, ...origin }, (snapshot, c) => {
    if (fleet.section !== section) return;
    if (creates && (snapshot.environmentId !== origin.expectedEnvironment || snapshot.root !== origin.expectedRoot ||
        JSON.stringify(profileOrigin(p)) !== JSON.stringify(origin))) {
      p.error = "接続先が変更されました。";
      return;
    }
    p.agentOptions = snapshot.choices.agents;
    fleet.active = p;
    if (mode === "folder") {
      Object.assign(p.data, snapshot);
      beginFolder(p,c);
    } else if (mode === "room") {
      Object.assign(p.data, snapshot);
      const room = props()?.editRoom;
      if (room) {
        const seat = p.data.chats.find((c) => c.room === room && !c.closed);
        const existing=p.data.rooms.find(r=>r.id===room && !r.main && !r.archived);
        if (!existing || !seat && !existing.empty) {
          p.error = "グループが見つかりません。";
          return;
        }
        p.cid = seat?.id;
        p.beginGroup("room.update", null, existing);
        p.removingGroup = !!props().removeRoom;
        if (p.removingGroup) p.editorFocus.focus();
      } else p.beginGroup();
    } else if (mode === "auto") {
      Object.assign(p.data, snapshot);
      p.data.separateCore = !p.host.primary && !p.host.machine;
      p.mode = "auto";
      p.editorFocus.focus();
    } else {
      p.data.createProtocol = snapshot.createProtocol;
      p.data.wslHost = snapshot.wslHost === true;
      p.data.folders = snapshot.folders;
      p.data.projects = snapshot.projects;
      p.data.choices = snapshot.choices;
      p.createFrom(mode, c, props()?.templateId);
      if (mode === "new" && props()?.folderName) p.inputs.folder.set_value(props().folderName);
      p.agent = snapshot.choices.defaultAgent || p.agent;
    }
  });
}

function group(fleet, id, name, detail) {
  const closed = fleet.folded.has(id);
  const heading = button(
    "heading-" + id,
    row()
      .flex_1()
      .child(
        clip((closed ? "▸  " : "▾  ") + name)
          .font_semibold()
          .tooltip(name),
      )
      .child(small(detail).truncate()),
    () => {
      if (closed) fleet.folded.delete(id);
      else fleet.folded.add(id);
    },
  );
  return { block: col(6).flex_none().child(heading), closed };
}

function accountGroup(fleet, rows, index) {
  const first = rows[0].account;
  const { block, closed } = group(
    fleet,
    "account-" + first.userId,
    "GitHub　@" + first.login,
    rows.map((r) => r.panel.host.name).join("、"),
  );
  if (closed) return block;
  const box = card().gap(9);
  for (const [i, { panel: p, account, candidates }] of rows.entries()) {
    const key = index + "-" + i;
    const userId = account.userId, origin=profileOrigin(p), rpc=p.rpc;
    const same=()=>origin && !p.closed && !p.offline && p.rpc===rpc &&
      JSON.stringify(origin)===JSON.stringify(profileOrigin(p));
    const revision=p.data.connectionRevisions?.[userId];
    const confirm=()=>{
      if (same() && !p.busy && !fleet.reconnect) fleet.unlink={panel:p,account,origin,rpc,revision,
        bots:candidates.map((b)=>b.id),names:candidates.filter((b)=>!b.paused).map((b)=>b.name)};
    };
    if (i) box.child(line());
    const top = row()
      .child(clip(p.host.name))
      .child(
        button(
          "unlink-" + key,
          "接続を解除",
          confirm,
          "warn",
        ),
      );
    if (p.data.features?.github!==false && !p.busy && same())
      top.child(button("reconnect-"+key,"再接続",c=>{
        if (!same() || p.busy || fleet.unlink) return;
        fleet.reconnect={panel:p,account,origin,rpc};
        checkGitHubLogin(fleet,c);
      }));
    box.child(top);
    if (!candidates.length) {
      box.child(small("このアカウントに接続されたボットはありません。"));
      const bots=p.data.bots.filter((b)=>!b.archived && !b.shareViewer);
      if (bots.length && p.data.features?.github!==false) {
        const finish=row(4).flex_wrap().child(small("リポジトリを追加するボット"));
        for (const b of bots) finish.child(button("finish-github-"+key+"-"+b.id,b.name,(c)=>{
          if (!same() || p.busy || !p.data.bots.some((x)=>x.id===b.id && !x.archived && !x.shareViewer)) return;
          fleet.active=p;
          openGitHub(p,c,"connect",b.id,{expectedUser:userId,back:()=>p.dismiss()});
        }));
        box.child(finish);
      }
      continue;
    }
    if (account.defaultBotId && !candidates.some(b=>b.id===account.defaultBotId))
      box.child(small("この実行先で既定の担当を利用できません。担当を選び直してください。"));
    const picker = row(5)
      .flex_wrap()
      .child(small("既定の担当"))
      .child(
        button(
          "clear-" + key,
          "毎回選択",
          (c) => {if (same()) p.request(c, "bots.github.setDefaultBot", { userId, botId:null,expectedDefaultBotId:account.defaultBotId,...origin });},
          !account.defaultBotId ? "selected" : "quiet",
        ),
      );
    for (const bot of candidates)
      picker.child(
        button(
          "default-" + key + "-" + bot.id,
          bot.name,
          (c) => {if (same()) p.request(c,"bots.github.setDefaultBot",{userId,botId:bot.id,expectedDefaultBotId:account.defaultBotId,...origin});},
          account.defaultBotId === bot.id ? "selected" : "quiet",
        ),
      );
    box.child(picker).child(small("既定の担当には「@herdr-pod: 依頼内容」で呼びかけられます。"));
  }
  return block.child(box);
}

// Reconnecting only reads the identity on this execution host. Keep every
// saved route until the owner explicitly chooses to remove an account.
function sameLoginPage(fleet, a) {
  const p=a.panel;
  return fleet.reconnect===a && fleet.panels.includes(p) && !p.closed && !p.offline &&
    p.rpc===a.rpc && p.data.features?.github!==false &&
    JSON.stringify(profileOrigin(p))===JSON.stringify(a.origin);
}

function checkGitHubLogin(fleet,cx) {
  const a=fleet.reconnect;
  if (!a || !sameLoginPage(fleet,a)) return;
  const ticket={};
  a.reading=ticket;
  a.error="";
  a.user=null;
  const active=()=>sameLoginPage(fleet,a) && a.reading===ticket;
  cx.spawn(async c=>{
    try {
      if (!active()) return;
      const state=await a.rpc.call("bots.github.state",{...a.origin,includeLocal:true});
      if (!active()) return;
      const current=state.value?.current;
      if (!current?.userId || !current.login || state.ok===false)
        throw Error(state.value?.localSignIn==="signed-out"
          ? "実行先で GitHub にサインインしてからもう一度確認してください。"
          : "実行先で GitHub の接続とサインイン状態を確認してください。");
      const inventory=await a.rpc.call("bots.connectors.inventory");
      if (!active()) return;
      if (inventory.environmentId!==a.origin.expectedEnvironment || inventory.root!==a.origin.expectedRoot ||
          !Array.isArray(inventory.accounts) || inventory.features?.github===false)
        throw Error("実行先の接続を確認し、設定を開き直してください。");
      applyGroupInventory(a.panel.data,inventory);
      a.user=current;
      a.known=inventory.accounts.some(u=>u.userId===current.userId);
    } catch(error) {
      if (active()) a.error=String(error);
    } finally {
      if (a.reading===ticket) a.reading=null;
      c.notify();
    }
  });
}

function reconnectGitHub(fleet,root,list,t) {
  const a=fleet.reconnect, p=a.panel;
  const active=sameLoginPage(fleet,a);
  const leave=()=>{ if (fleet.reconnect===a) fleet.reconnect=null; };
  list.child(title(p.host.name+" の GitHub を再接続"))
    .child(small("@"+a.account.login+" のリポジトリと受信一覧は保持されます。"))
    .child(small("アカウントを変える場合はこの実行先で gh auth switch または gh auth login を実行し、もう一度確認してください。"))
    .child(row().child(button("reconnect-cancel","戻る",leave))
      .when(active,el=>el.child(button("reconnect-verify",a.reading?"確認をやり直す":"接続を確認",c=>{
        if (fleet.reconnect===a) checkGitHubLogin(fleet,c);
      },"raised"))));
  if (!active) list.child(small("実行先が変わりました。接続を確認し、設定を開き直してください。",t.blocked));
  else if (a.reading) list.child(small("サインイン中のアカウントを確認中…"));
  else if (a.error) list.child(small(a.error,t.blocked));
  else if (a.user) {
    const user=a.user;
    list.child(small("@"+user.login+" で接続を確認しました。"));
    if (a.known) list.child(button("reconnect-done","完了",leave,"primary"));
    const bots=p.data.bots.filter(b=>!b.archived && !b.shareViewer);
    list.child(small(!bots.length?"リポジトリを追加するには、先に Bot を作成してください。":
      a.known?"リポジトリを追加する Bot":"新しいアカウントでリポジトリを追加する Bot を選んでください。"));
    for (const bot of bots) list.child(button("reconnect-bot-"+bot.id,bot.name,c=>{
      if (!sameLoginPage(fleet,a) || a.user!==user || p.busy ||
          !p.data.bots.some(b=>b.id===bot.id && !b.archived && !b.shareViewer)) return;
      fleet.active=p;
      leave();
      openGitHub(p,c,"connect",bot.id,{expectedUser:user.userId,back:()=>p.dismiss()});
    }));
  }
  return root.child(list);
}

function confirmUnlink(fleet, root, list, t) {
  const attempt=fleet.unlink;
  const { panel:p,account,origin,rpc,names,bots }=attempt;
  const same=()=>fleet.unlink===attempt && p.rpc===rpc && !p.closed && !p.offline &&
    JSON.stringify(profileOrigin(p))===JSON.stringify(origin);
  return root.child(
    list
      .child(title("GitHub　@" + account.login + " の接続を解除しますか？"))
      .child(small(p.host.name + " のこのアカウントの全リポジトリとの接続と受信一覧を削除します。"))
      .child(small("他の実行先、会話、GitHub 上の投稿と gh のログインは残ります。"))
      .when(!!names.length,(el)=>el.child(small("影響するボット　"+names.join("、"))))
      .child(
        row()
          .child(
            button(
              "cancel-unlink",
              "戻る",
              () => {
                if (!p.busy) fleet.unlink = null;
              },
              "raised",
            ),
          )
          .child(
            button(
              "confirm-unlink",
              "接続を解除",
              (c) => {
                if (!same() || p.busy) return;
                if (!attempt.revision) {p.error="実行先の Pod を更新して接続を確認してください。";return;}
                p.request(c,"bots.links.unlink",{source:"github",workspaceId:"github.com",
                  userId:account.userId,expectedBots:bots,connectionRevision:attempt.revision,...origin},r=>{
                  if (!same() || !r.ok) return;
                  fleet.unlink=null;
                });
              },
              "warn",
            ),
          ),
      )
      .child(small(p.offline ? "実行先に接続できません。" : p.error || "", t.blocked)),
  );
}

const pages = [
  ["appearance", "表示"],
  ["servers", "サーバー"],
  ["lan", "LAN の依頼"],
  ["bots", "Bots"],
  ["history", "過去の作業"],
  ["places", "作業場所"],
  ["automations", "オートメーション"],
  ["github", "連携"],
];
const names = { bots: "Bots", automations: "オートメーション", github: "GitHub" };

function toggle(id, label, checked, act, detail = "") {
  const t = theme();
  const track = row(0)
    .w(36)
    .h(20)
    .px(3)
    .rounded(10)
    .bg(checked ? t.accent : t.border)
    .when(checked, (r) => r.justify_end())
    .child(
      div()
        .size(14)
        .rounded(7)
        .bg(checked ? t.background : t.foreground),
    );
  const control = button(
    id,
    row(9)
      .child(small(checked ? "オン" : "オフ"))
      .child(track),
    act,
  );
  const text = col(4).flex_1().child(label);
  if (detail) text.child(small(detail));
  return row(10).flex_none().child(text).child(control);
}

function showControl(key, display) {
  return toggle(
    "display-" + key,
    "サイドバーに表示",
    display[key],
    () => setAppearance(key, !display[key]),
    "この画面の表示だけを変更します。",
  );
}

function appearancePage(list, display, fleet) {
  const hasCompact = shared("layout") === "bots-compact";
  const box = card()
    .gap(11)
    .child(
      toggle(
        "compact",
        "コンパクトモード",
        display.compact,
        () => setAppearance("compact", !display.compact),
        hasCompact ? "Spaces・Agents・Bots の行を揃えます。" : "Bots の行の高さを変更します。",
      ),
    );
  if (display.compact) {
    const sizes = row(3);
    for (const px of heights)
      sizes.child(
        button(
          "row-size-" + px,
          px + " px",
          () => setAppearance("height", px),
          display.height === px ? "selected" : "quiet",
        ),
      );
    box.child(line()).child(row().child(clip("行の高さ")).child(sizes));
    if (hasCompact)
      box
        .child(line())
        .child(
          toggle(
            "git-colors",
            "Git の差分を色分け",
            display.colors,
            () => setAppearance("colors", !display.colors),
            "手元が先なら緑、追跡先が先なら赤で表示します。",
          ),
        );
  }
  list.child(title("サイドバー")).child(box);
  if (!hasCompact) {
    const available = layouts().includes("bots-compact");
    list.child(
      small(
        available
          ? "Spaces と Agents も変更するには Bots Compact を選択します。"
          : "Spaces と Agents の行間と Git の色分けには Bots Compact が必要です。",
      ),
    );
    if (available)
      list.child(
        button(
          "use-compact",
          "Bots Compact に切り替える",
          () => {
            closeOverlay(String(fleet.overlayId));
            run("layout.switch", { name: "bots-compact" });
          },
          "raised",
        ),
      );
  }
  list.child(small("追加した欄全体の表示は、Herdr の「Look」で「Show Mods」を切り替えます。"));
}

function botsPage(fleet, p, index, box) {
  if (p.data.features?.bots !== false && profileOrigin(p))
    box.child(button("projects-"+index,"プロジェクトを管理…",()=>settingsEditor(fleet,p,"projects"),"raised"));
  const origin = profileOrigin(p);
  if (origin && p.data.features?.bots !== false && p.data.workDefaults) {
    for (const [key, label, yes, no, detail] of workChoices) {
      const checked = p.data.workDefaults[key] === yes;
      box.child(
        toggle("defaults-" + index + "-" + key, label, checked, cx => {
          if (p.busy || p.offline || JSON.stringify(origin) !== JSON.stringify(profileOrigin(p))) return;
          p.request(cx, "mods.workDefaults", { ...origin, [key]: checked ? no : yes }, d => {
            if (JSON.stringify(origin) === JSON.stringify(profileOrigin(p))) p.data.workDefaults = d;
          });
        }, detail).when(props()?.initialHost === p.host.key && props()?.workTopic === key,
          el => el.bg(theme().selected).rounded(6)),
      );
    }
    const defaults = p.data.permissionDefaults;
    if (defaults) {
      box.child(line()).child(title("ホームとグループの既定の権限"));
      box.child(small("個別に権限を選んだ会話やボットには適用しません。"));
      const global = defaults.agentPermissionDefault || defaults.nativeChatPermissionMode || "own";
      for (const [key, label] of [["", "全体"], ["codex", "Codex"], ["claude", "Claude"]]) {
        const bar = row(5).child(clip(label).flex_1());
        const selected = key ? defaults.agentPermissionOverrides?.[key] || "" : global;
        for (const [mode, name] of [["", "全体に従う"], ["own", "通常"], ["ask", "承認を求める"]]) {
          if (!key && !mode) continue;
          bar.child(button("permission-default-" + index + "-" + key + "-" + mode, name, cx => {
            if (p.busy || p.offline || mode === selected || JSON.stringify(origin) !== JSON.stringify(profileOrigin(p))) return;
            const overrides = { ...defaults.agentPermissionOverrides };
            if (key && mode) overrides[key] = mode;
            else if (key) delete overrides[key];
            p.request(cx, "mods.permissionDefaults", {
              ...origin, expected: defaults, agentPermissionDefault: key ? global : mode,
              agentPermissionOverrides: overrides,
            }, result => {
              if (JSON.stringify(origin) === JSON.stringify(profileOrigin(p))) p.data.permissionDefaults = result;
            });
          }, mode === selected ? "selected" : "quiet").px(5));
        }
        box.child(bar);
      }
    }
    if (typeof p.data.resumeWorkOnRestart === "boolean") {
      const enabled = p.data.resumeWorkOnRestart;
      box.child(toggle("restart-" + index, "再起動後に中断した作業を自動で続行する", enabled, (cx) => {
        if (JSON.stringify(origin)!==JSON.stringify(profileOrigin(p))) return;
        p.request(cx,"agentSession.resumeWorkOnRestart",{ ...origin,enabled:!enabled },result=>{
          if (JSON.stringify(origin)===JSON.stringify(profileOrigin(p))) p.data.resumeWorkOnRestart=result.enabled;
        });
      }));
    }
    if (typeof p.data.continueAfterUsageLimit === "boolean") {
      const enabled = p.data.continueAfterUsageLimit;
      box.child(toggle("limit-continue-" + index, "使用上限の解除後に会話を自動で続ける", enabled, (cx) => {
        if (JSON.stringify(origin)!==JSON.stringify(profileOrigin(p))) return;
        p.request(cx,"agentSession.continueAfterUsageLimit",{ ...origin,enabled:!enabled },result=>{
          if (JSON.stringify(origin)===JSON.stringify(profileOrigin(p))) p.data.continueAfterUsageLimit=result.enabled;
        });
      }));
    }
    box.child(toggle("defaults-follow-" + index, "ボットの作業中は追加メッセージをキューに入れる", !!p.data.queueFollow, (cx) =>
      p.request(cx, "mods.follow", { ...origin, queue: !p.data.queueFollow }, (d) => {
        if (JSON.stringify(origin) === JSON.stringify(profileOrigin(p))) p.data.queueFollow = d.queue;
      }),
    ));
    box.child(small(p.data.queueFollow ? "作業が終わるまで追加の依頼を待機します。" :
      "対応する Agent には作業中の次のステップで追加の依頼を渡します。"));
    for (const [key, label] of [["skipAgentConfirm","Agent を切り替える前に確認する"],
      ["skipAccessConfirm","個人のアクセスを削除する前に確認する"]]) {
      const name = p.key(key);
      const ask = localStorage.getItem(name) !== "1";
      box.child(toggle("ask-" + key + index, label, ask, () => localStorage.setItem(name, ask ? "1" : "0")));
    }
    box.child(small("この実行先の既定です。確認の有無はこの端末に保存します。"));
  }
  if (p.data.bots.length) {
    box.child(line()).child(small("ボット名を選ぶと、個別設定と連携を変更できます。"));
    for (const b of p.data.bots) {
      box.child(
        button(
          "settings-" + index + "-" + b.id,
          row()
            .flex_1()
            .child(avatar(b, 24))
            .child(clip(b.name).tooltip(b.name))
            .child(
              small(
                b.agent +
                  "  ·  " +
                  (b.paused ? "一時停止中" : p.data.features?.bots === false ? "Bots 停止中" : "有効") +
                  "    ›",
              ),
            ),
          () => settingsEditor(fleet, p, "profile", b.id),
        ),
      );
    }
  } else box.child(small("ボットはまだありません。"));
  if (p.data.features?.bots !== false)
    box.child(button("add-bot-" + index, "＋ 新規ボット", () => settingsEditor(fleet, p, "new"), "raised"));
}

function automationPage(fleet, p, index, box) {
  const jobs = p.data.schedules || [];
  box.child(line()).child(
    row()
      .child(clip("予定　" + jobs.length + " 件"))
      .child(button("manage-" + index, "予定を管理", () => settingsEditor(fleet, p, "auto"), "raised")),
  );
  if (p.data.features?.bots === false)
    box.child(small("Bots がオフのため、ボットに依頼する予定は実行されません。", theme().blocked));
  for (const j of jobs)
    box.child(
      row()
        .child(clip(j.botName + "　·　" + j.title).tooltip(j.title))
        .child(small(j.enabled ? j.at : "オフ")),
    );
}

function githubPage(fleet, p, index, box) {
  if (p.data.features?.github !== false) {
    box.child(
      row()
        .flex_wrap()
        .child(
          button(
            "verify-" + index,
            "接続を確認",
            (c) => {
              p.verified = null;
              const origin=profileOrigin(p),rpc=p.rpc;
              if (!origin) return;
              p.request(c,"bots.github.state",{includeLocal:true,...origin},(r)=>{
                if (rpc===p.rpc && JSON.stringify(origin)===JSON.stringify(profileOrigin(p)))
                  p.verified=r.value.current || { gh:r.value.gh };
              });
            },
            "raised",
          ),
        )
        .child(
          button("browse-" + index, "Issue・PR を開く", () => settingsEditor(fleet, p, "github"), "raised"),
        ),
    );
    if (p.verified)
      box.child(
        small(
          p.verified.login
            ? "gh で @" + p.verified.login + " としてログイン中"
            : p.verified.gh === "missing"
              ? "実行先に gh がありません。"
              : p.verified.gh === "signed-out"
                ? p.host.name+" で gh auth login を実行してください。"
                : "GitHub への接続を確認できませんでした。",
          p.verified.login ? theme().done : theme().blocked,
        ),
      );
  }
  if (!p.data.accounts.length)
    box.child(small("ボットに接続するには「Bots」でボット名を選び、「連携」から GitHub を追加します。"));
  const services = connectorSummary(providers(shared(registry)), p.data.links);
  for (const service of services) {
    const status = !service.registered
      ? "mod 未登録"
      : service.errors
        ? "接続を確認"
        : service.total
          ? "接続済み"
          : "未接続";
    box.child(
      row()
        .child(clip(service.name + " とボットの接続"))
        .child(
          small(
            status + (service.total ? "  ·  " + service.total + " 件" : ""),
            !service.registered || service.errors
              ? theme().blocked
              : service.total
                ? theme().done
                : theme().muted,
          ),
        ),
    );
  }
}

const details = {
  bots: "オフにすると新しい依頼を停止します。実行中の仕事は続きます。",
  automations: "オフにすると定期実行、イベント実行、GitHub の自動返信を停止します。",
  github: "停止しても登録済みの接続と gh のログインは残ります。",
};

function hostPage(fleet, p, index, key) {
  const { block, closed } = group(
    fleet,
    key + "-host-" + index,
    p.host.name,
    p.offline ? "接続を確認" : !p.ready ? "接続中…" : p.host.primary ? "このコンピューター" : "別の実行先",
  );
  if (closed) return block;
  if (p.offline)
    return block
      .child(small(p.inventoryError || p.disconnectError, theme().blocked))
      .child(button("retry-" + index, "再試行", (c) => loadSettings(p, c), "raised"));
  if (!p.ready) return block;
  const box = card().gap(10);
  const enabled = p.data.features?.[key];
  const origin = key === "bots" ? profileOrigin(p) : null;
  if (typeof enabled !== "boolean")
    box.child(small("実行先の Herdr Pod を更新すると、有効・無効を切り替えられます。", theme().blocked));
  else
    box.child(
      toggle(
        "feature-" + key + "-" + index,
        (key === "github" ? "GitHub 連携" : names[key]) + "を有効にする",
        enabled,
        (c) => {
          if (p.busy) return;
          if (key === "bots" && !origin) return;
          p.verified = null;
          p.request(c, "mods.setEnabled", { ...origin, feature: key, enabled: !enabled }, (r) => {
            if (!origin || JSON.stringify(origin) === JSON.stringify(profileOrigin(p))) p.data.features = r.features;
          });
        },
        details[key],
      ),
    );
  if (key === "bots") botsPage(fleet, p, index, box);
  if (key === "automations") automationPage(fleet, p, index, box);
  if (key === "github") githubPage(fleet, p, index, box);
  if (p.busy) box.child(small("処理中…"));
  if (p.error) box.child(small(p.error, theme().blocked));
  return block.child(box);
}

export function modSettings(fleet) {
  const t = theme(),
    key = fleet.section;
  const root = col(12).size_full().p(16).text_size(13).bg(t.surface).text_color(t.foreground);
  const head = row().flex_none().child(title("Mods 設定")).child(fill());
  if (!fleet.unlink && !fleet.reconnect && key !== "appearance") {
    const label = "最新の状態を再取得";
    head.child(
      button("settings-refresh", "↻", (c) => {
        if (fleet.savingServer) return;
        if (key === "servers") refreshMachines(fleet, c);
        for (const p of fleet.panels) {
          p.verified = null;
          p.refreshPage = key === "history" || key === "places";
          loadSettings(p, c);
        }
      })
        .size(30)
        .p(0)
        .justify_center()
        .text_size(18)
        .tooltip(label)
        .accessibility_label(label),
    );
  }
  root
    .child(head.child(button("settings-close", fleet.savingServer?"保存中…":"閉じる", () => {if (!fleet.savingServer) closeOverlay(String(fleet.overlayId));})))
    .child(line());
  const list = scroll("mods-settings-" + key)
    .gap(12)
    .pr(6);
  if (fleet.reconnect) return reconnectGitHub(fleet, root, list, t);
  if (fleet.unlink) return confirmUnlink(fleet, root, list, t);
  const nav = col(5).w(158).flex_none().child(small("Herdr Pod").px(8).py(5));
  for (const [id, label] of pages)
    nav.child(
      button(
        "page-" + id,
        label,
        (cx) => {
          if (fleet.savingServer) return;
          fleet.section = id;
          clearPage(fleet);
          if (id === "history") for (const p of fleet.panels) loadSource(p,cx);
          if (id === "places") for (const p of fleet.panels) loadPlaces(p,cx);
          if (id === "servers") refreshMachines(fleet, cx);
          if (id === "lan") loadLan(fleet.panels[0],cx);
        },
        key === id ? "selected" : "quiet",
      ),
    );
  const display = appearance();
  if (key === "appearance") appearancePage(list, display, fleet);
  else if (key === "history") sessionBrowser(fleet,list);
  else if (key === "places") placeBrowser(fleet,list);
  else if (key === "servers") serversPage(fleet, list);
  else if (key === "lan") lanPage(fleet.panels[0], list);
  else {
    list.child(title(names[key])).child(card().child(showControl(key, display)));
    const panels = [...fleet.panels.entries()];
    if (key === "bots" && props()?.workSettings) {
      const host = props().initialHost;
      panels.sort(([, a], [, b]) => Number(b.host.key === host) - Number(a.host.key === host));
    }
    for (const [i, p] of panels) list.child(hostPage(fleet, p, i, key));
    if (key === "github")
      for (const [i, rows] of accountGroups(fleet.panels).entries()) list.child(accountGroup(fleet, rows, i));
  }
  return root.child(
    row(16)
      .flex_1()
      .min_h(0)
      .items_start()
      .child(nav)
      .child(div().w(1).h_full().bg(t.border))
      .child(list.h_full()),
  );
}
