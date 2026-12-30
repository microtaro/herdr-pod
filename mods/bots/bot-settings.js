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
import { openGitHub } from "./github.js";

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
    props: { initialHost: p.host.key, shortcut, botId, returnSection: fleet.section },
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
        const jobs = await panel.rpc.call("snapshot", {});
        if (panel.mode === "auto") Object.assign(panel.data, jobs);
      }
      Object.assign(panel.data, inventory);
      panel.ready = true;
      panel.offline = false;
      panel.inventoryError = "";
      const fleet = panel.fleet;
      if (panel.host.primary) {
        fleet.syncServers(inventory.servers, c);
        if (fleet.section === "servers" && !fleet.machines) refreshMachines(fleet, c);
        if (fleet.section === "lan") loadLan(panel, c);
      }
      if (!panel.closed && !fleet.waitingHost && fleet.shortcut && !fleet.started && fleet.active === panel) {
        fleet.started = true;
        if (fleet.shortcut === "github") openGitHub(panel, c);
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
      const section = fleet.section;
      const profile = await p.rpc.call("profile", { bot: bot.id, toolSummary: true, editor: true });
      if (fleet.section !== section || p.offline || !p.data.bots.some((b) => b.id === bot.id)) return;
      p.agentOptions = profile.choices.agents;
      p.data.folders = profile.folders;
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
  p.request(cx, "snapshot", { editor: true }, (snapshot) => {
    if (fleet.section !== section) return;
    p.agentOptions = snapshot.choices.agents;
    fleet.active = p;
    if (mode === "folder") {
      Object.assign(p.data, snapshot);
      beginFolder(p);
    } else if (mode === "room") {
      Object.assign(p.data, snapshot);
      const room = props()?.editRoom;
      if (room) {
        const seat = p.data.chats.find((c) => c.room === room && !c.closed);
        if (!seat || !p.data.rooms.some((r) => r.id === room)) {
          p.error = "グループが見つかりません。";
          return;
        }
        p.cid = seat.id;
        p.beginGroup("room.update");
        p.removingGroup = !!props().removeRoom;
        if (p.removingGroup) p.editorFocus.focus();
      } else p.beginGroup();
    } else if (mode === "auto") {
      Object.assign(p.data, snapshot);
      p.data.separateCore = !p.host.primary && !p.host.machine;
      p.mode = "auto";
      p.editorFocus.focus();
    } else {
      p.data.folders = snapshot.folders;
      p.data.choices = snapshot.choices;
      p.createFrom(mode);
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
    const userId = account.userId;
    if (i) box.child(line());
    const top = row()
      .child(clip(p.host.name))
      .child(
        button(
          "unlink-" + key,
          "接続を解除",
          () => {
            fleet.unlink = { panel: p, account };
          },
          "warn",
        ),
      );
    box.child(top);
    if (!candidates.length) {
      box.child(small("このアカウントに接続されたボットはありません。"));
      continue;
    }
    const picker = row(5)
      .flex_wrap()
      .child(small("既定の担当"))
      .child(
        button(
          "clear-" + key,
          "指定なし",
          (c) => p.request(c, "bots.github.setDefaultBot", { userId, botId: null }),
          !account.defaultBotId ? "selected" : "quiet",
        ),
      );
    for (const bot of candidates)
      picker.child(
        button(
          "default-" + key + "-" + bot.id,
          bot.name,
          (c) => p.request(c, "bots.github.setDefaultBot", { userId, botId: bot.id }),
          account.defaultBotId === bot.id ? "selected" : "quiet",
        ),
      );
    box.child(picker).child(small("既定の担当には「@herdr-pod: 依頼内容」で呼びかけられます。"));
  }
  return block.child(box);
}

function confirmUnlink(fleet, root, list, t) {
  const { panel: p, account } = fleet.unlink;
  return root.child(
    list
      .child(title("GitHub　@" + account.login + " の接続を解除しますか？"))
      .child(small(p.host.name + " のこのアカウントの全リポジトリとの接続と受信一覧を削除します。"))
      .child(small("他の実行先、会話、GitHub 上の投稿と gh のログインは残ります。"))
      .child(
        row()
          .child(
            button(
              "cancel-unlink",
              "戻る",
              () => {
                fleet.unlink = null;
              },
              "raised",
            ),
          )
          .child(
            button(
              "confirm-unlink",
              "接続を解除",
              (c) => {
                if (p.offline || p.busy) return;
                p.request(c, "bots.github.unlink", { userId: account.userId }, () => {
                  fleet.unlink = null;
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
  if (p.data.workDefaults) {
    for (const [key, label, yes, no] of [
      ["codeWork", "コード作業に Worker を使う", "workers", "self"],
      ["questions", "仕事と質問をタスクに記録する", "needs-you", "chat"],
    ]) {
      const checked = p.data.workDefaults[key] === yes;
      box.child(
        toggle("defaults-" + index + "-" + key, label, checked, (cx) =>
          p.request(cx, "mods.workDefaults", { [key]: checked ? no : yes }, (d) => {
            p.data.workDefaults = d;
          }),
        ),
      );
    }
    box.child(toggle("defaults-follow-" + index, "ボットの作業中は追加メッセージをキューに入れる", !!p.data.queueFollow, (cx) =>
      p.request(cx, "mods.follow", { queue: !p.data.queueFollow }, (d) => { p.data.queueFollow = d.queue; }),
    ));
    box.child(small("このサーバーの既定です。個別の設定が優先されます。"));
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
              p.request(c, "bots.github.state", { includeLocal: true }, (r) => {
                p.verified = r.value.current || { gh: r.value.gh };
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
                ? "この実行先の gh でサインインを確認してください。"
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
          p.verified = null;
          p.request(c, "mods.setEnabled", { feature: key, enabled: !enabled }, (r) => {
            p.data.features = r.features;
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
  if (!fleet.unlink && key !== "appearance") {
    const label = "最新の状態を再取得";
    head.child(
      button("settings-refresh", "↻", (c) => {
        if (key === "servers") refreshMachines(fleet, c);
        for (const p of fleet.panels) {
          p.verified = null;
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
    .child(head.child(button("settings-close", "閉じる", () => closeOverlay(String(fleet.overlayId)))))
    .child(line());
  const list = scroll("mods-settings-" + key)
    .gap(12)
    .pr(6);
  if (fleet.unlink) return confirmUnlink(fleet, root, list, t);
  const nav = col(5).w(158).flex_none().child(small("Herdr Pod").px(8).py(5));
  for (const [id, label] of pages)
    nav.child(
      button(
        "page-" + id,
        label,
        (cx) => {
          fleet.section = id;
          if (id === "servers") refreshMachines(fleet, cx);
          if (id === "lan") loadLan(fleet.panels[0],cx);
        },
        key === id ? "selected" : "quiet",
      ),
    );
  const display = appearance();
  if (key === "appearance") appearancePage(list, display, fleet);
  else if (key === "servers") serversPage(fleet, list);
  else if (key === "lan") lanPage(fleet.panels[0], list);
  else {
    list.child(title(names[key])).child(card().child(showControl(key, display)));
    for (const [i, p] of fleet.panels.entries()) list.child(hostPage(fleet, p, i, key));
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
