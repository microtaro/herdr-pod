import { Popup } from "gpui-base";
import { div } from "gpui-kit";
import { shared, setShared } from "herdr";
import { col, row, clip, line, icon, small, button, theme, scroll } from "./ui.js";
import { nonce } from "./model.js";
import { sidebarHostChoices } from "./sidebar-list.js";
import { normalizedHostScope, visibleHostScope } from "./sidebar-order.js";

export const sorts = { manual: "手動", smart: "Agent のアクティビティ", recent: "最近", name: "名前" };
const workers = [
  ["projectBadge", "プロジェクトバッジ", false],
  ["projectName", "プロジェクト名", false],
  ["agentIcon", "Agent アイコン", true],
  ["timestamp", "最終アクティビティの時刻", true],
  ["status", "ステータス表示", true],
];
const filters = [
  ["hideSleeping", "スリープ中のボットを非表示", "tidy"],
  ["hidePaused", "一時停止中のボットを非表示", "pause"],
  ["hideSleepingWorkers", "スリープ中のワーカーを非表示", "agent"],
  ["hidePopped", "別ウィンドウのボットを非表示", "open"],
];

const viewKey = "bots.sidebarView";
const hostsKey = "bots.sidebarVisibleHosts";

export function initOptions(v) {
  const read = (key, fallback) => {
    const state = localStorage.getItem(v.key(key));
    return state == null ? fallback : state === "yes";
  };
  for (const [key] of filters) v[key] = read(key, false);
  for (const [key, , fallback] of workers) v[key] = read(key, fallback);
  const saved = localStorage.getItem(v.key("sort"));
  v.sort = Object.hasOwn(sorts, saved) ? saved : "manual";
  v.initialSidebarView = Object.fromEntries(
    ["sort", ...filters.map(([key]) => key), ...workers.map(([key]) => key)].map((key) => [key, v[key]]),
  );
}

export function sidebarView(v) {
  const base = v.fleet.panels[0].initialSidebarView || {};
  const saved = shared(viewKey);
  const flags = Object.fromEntries([...filters, ...workers].map(([key]) => [
    key, typeof saved?.[key] === "boolean" ? saved[key] : base[key],
  ]));
  return {
    ...flags,
    sort: Object.hasOwn(sorts, saved?.sort) ? saved.sort : base.sort || "manual",
    sortChange: typeof saved?.sortChange === "string" ? saved.sortChange : undefined,
  };
}

export function adoptSidebarView(v, cx) {
  if (shared(viewKey) || v.fleet.adoptingSidebarView) return;
  v.fleet.adoptingSidebarView = true;
  cx.spawn(async (c) => {
    try {
      await c.sleep(0);
      if (!shared(viewKey)) setShared(viewKey, sidebarView(v));
    } finally {
      v.fleet.adoptingSidebarView = false;
    }
  });
}

function writeView(v, patch) {
  const current = sidebarView(v);
  if (Object.entries(patch).every(([key, value]) => current[key] === value)) return;
  const list = v.fleet.sidebarList;
  if (patch.sort !== undefined) {
    patch.sortChange = nonce();
    if (list) list.undo = null;
  }
  const selected={...current,...patch};
  setShared(viewKey, selected);
  const host=v.fleet.panels.find(p=>p.host.primary);
  if (!host?.ready || host.closed || host.offline || !host.data.environmentId || !host.data.root) return;
  const rpc=host.rpc, session=rpc.session, expectedEnvironment=host.data.environmentId, expectedRoot=host.data.root;
  const view={sortBy:selected.sort,hidePausedBots:selected.hidePaused,hideSleepingBots:selected.hideSleeping,
    hidePoppedOutBots:selected.hidePopped,hideSleepingWorkers:selected.hideSleepingWorkers,
    workerDisplay:Object.fromEntries(workers.map(([key])=>[key,selected[key]]))};
  // Mirror changes only on this desktop's primary Pod, in selection order.
  host.sidebarSaving=(host.sidebarSaving || Promise.resolve()).then(()=>{
    if (host.closed || host.offline || host.rpc!==rpc || rpc.session!==session ||
        host.data.environmentId!==expectedEnvironment || host.data.root!==expectedRoot) return;
    return rpc.call("sidebar.saveView",{expectedRoot,expectedEnvironment,view});
  }).catch(()=>{ if (!host.closed) host.error="ボット一覧の表示設定を保存できません。"; });
}

export function setSort(v, key) {
  if (Object.hasOwn(sorts, key)) writeView(v, { sort: key });
}

function set(v, key, on) {
  writeView(v, { [key]: on });
}

export function listedHosts(v) {
  return sidebarHostChoices(v.fleet.panels);
}

function configuredScope(v) {
  return visibleHostScope(
    v.fleet.panels.map((p) => p.host.key), shared(hostsKey), shared("bots.hiddenHosts"),
  );
}

export function hiddenHosts(v) {
  const scope = configuredScope(v);
  return scope.size ? new Set(v.fleet.panels.filter((p) => !scope.has(p.host.key)).map((p) => p.host.key)) : new Set();
}

function setScope(v, selected) {
  const listed = listedHosts(v);
  setShared(hostsKey, {
    visible: selected.size && listed.some((p) => !selected.has(p.host.key)) ? [...selected] : null,
  });
}

export function pruneHostScope(v, cx) {
  if (v.fleet.fixed || !v.fleet.panels[0]?.ready) return;
  const saved = shared(hostsKey);
  if (saved && !Array.isArray(saved.visible)) return;
  const scope = configuredScope(v);
  if (saved && scope.size === saved.visible.length) return;
  const current = JSON.stringify(saved ?? null);
  if (v.fleet.pruningHostScope === current) return;
  v.fleet.pruningHostScope = current;
  cx.spawn(async (c) => {
    try {
      await c.sleep(0);
      if (JSON.stringify(shared(hostsKey) ?? null) !== current) return;
      const hosts = v.fleet.panels.map((p) => p.host.key);
      setShared(hostsKey, normalizedHostScope(hosts, shared(hostsKey), shared("bots.hiddenHosts")));
    } finally {
      v.fleet.pruningHostScope = null;
    }
  });
}

export function popped(v, cx) {
  if (!v.hidePopped && !v.hideSleeping) {
    if (!(Date.now() < v.sidebarRevealOwnerUntil)) v.sidebarProbeSignature = null;
    return new Set();
  }
  return new Set(v.liveSidebarWindowChats(cx));
}

function close(v) {
  v.menu = false;
  v.health = null;
  v.submenu = "";
}

function menuCard() {
  const t = theme();
  return col(1).flex_none().p(5).rounded(9).bg(t.surface).border_1().border_color(t.border).shadow_lg();
}

function switchMark(on) {
  const t = theme();
  return row(0)
    .w(25)
    .h(14)
    .p(2)
    .rounded(9)
    .bg(on ? t.solid : t.muted)
    .when(on, (el) => el.justify_end())
    .child(
      div()
        .size(10)
        .rounded(6)
        .bg(on ? t.solid_foreground : t.surface),
    );
}

function tools(v, finished) {
  const menu = menuCard().w(267);
  const list = v.fleet.sidebarList;
  const add = (key, label, fn) =>
    menu.child(
      button(key, clip(label), (c) => {
        close(v);
        fn(c);
      }).py(5),
    );
  add("select-rows", list.multi ? "選択を終了" : "複数選択", () => {
    list.multi = !list.multi;
    list.selected = [];
    list.anchorRow = null;
    list.selectionChange = (list.selectionChange || 0) + 1;
  });
  if (v.cid)
    add("records", "記憶・連絡・履歴", (c) => (v.rail ? v.openPanel("records") : v.openRecords(c, "memory")));
  add("inbox", "要対応・自分の仕事", () => {
    if (v.rail) return v.openPanel("inbox");
    v.mode = "inbox";
    v.editorFocus.focus();
    v.panel = 1;
  });
  if (v.cid)
    add("mark-unread", "この会話を未読にする", (c) => {
      setShared(v.key("unread"), v.cid);
      v.request(c, "chat.unseen", { chat: v.cid });
    });
  const check = v.health,
    h = check?.info;
  menu
    .child(line().my(3))
    .child(button("doctor", check ? "確認結果を閉じる" : "実行環境を確認", (c) => v.diagnose(c)));
  if (check?.error) menu.child(small(check.error, theme().blocked).truncate().tooltip(check.error));
  if (check && !h && !check.error) menu.child(small("確認中…"));
  if (h) {
    menu.child(
      small(
        "hc " +
          h.version +
          " · " +
          (h.same === null ? v.host.name : h.same ? "接続先が一致" : "接続先が違います"),
        h.same === false ? theme().blocked : theme().done,
      ),
    );
    const paths = scroll("doctor-details").flex_none().h(146);
    for (const [name, path] of Object.entries(h.paths))
      paths.child(
        small(name + "  " + (path || "見つかりません"))
          .flex_none()
          .truncate()
          .tooltip(path || name),
      );
    menu.child(paths).child(small(h.root).truncate().tooltip(h.root));
  }
  const archived = v.data.bots.filter((b) => b.archived);
  if (archived.length)
    menu.child(
      scroll("archived")
        .h(Math.min(128, 34 * archived.length))
        .flex_none()
        .children(
          archived.map((b) =>
            button("restore-" + b.id, clip(b.name + " を戻す"), (c) => {
              finished();
              v.toggle(c, b, "archived");
            }),
          ),
        ),
    );
  return menu;
}

function submenu(v, hidden) {
  const result = menuCard().w(226);
  const choice = (key, label, on, fn) =>
    result.child(
      button(
        "side-" + key,
        row()
          .flex_1()
          .child(small(on ? "✓" : "", theme().foreground).w(14))
          .child(clip(label)),
        fn,
      ).py(5),
    );
  if (v.submenu === "sort") {
    for (const [id, label] of Object.entries(sorts))
      choice(id, label, v.sort === id, () => {
        setSort(v, id);
        close(v);
      });
  } else if (v.submenu === "workers") {
    for (const [key, label] of workers) choice(key, label, v[key], () => set(v, key, !v[key]));
  } else if (v.submenu === "hosts") {
    const panels = listedHosts(v);
    const current = configuredScope(v);
    choice("all", "すべてのホスト", !hidden.size, () => {
      setScope(v, hidden.size || !panels.length ? new Set() : new Set([panels[0].host.key]));
    });
    result.child(line().my(3));
    for (const p of panels) {
      const key = p.host.key;
      choice(key, p.host.name, !hidden.has(key), () => {
        const selected = new Set(current);
        if (!hidden.size) {
          setScope(v, new Set([key]));
        } else if (!selected.has(key)) {
          selected.add(key);
          setScope(v, selected);
        } else if (panels.some((p) => p.host.key !== key && selected.has(p.host.key))) {
          selected.delete(key);
          setScope(v, selected);
        }
      });
    }
  } else if (v.submenu === "target") {
    for (const p of v.fleet.panels) {
      const suffix = p.offline ? " · 切断" : !p.ready ? " · 接続中" : "";
      choice(p.host.key, p.host.name + suffix, p.active, (cx) => {
        if (!p.ready || p.offline) return;
        close(v);
        v.fleet.activate(p, cx);
      });
    }
  } else return tools(v, () => close(v));
  return result;
}

export function optionButton(v, headButton, settings) {
  const hidden = hiddenHosts(v);
  const active = filters.filter(([key]) => v[key]).length + Number(hidden.size > 0);
  const trigger = headButton(
    "bot-options",
    "⋯",
    () => {
      if (v.menu) return close(v);
      v.menu = true;
      v.submenu = "";
      v.botsFolded = false;
      v.healthFocus.focus();
    },
    active ? "selected" : "quiet",
  ).tooltip("ボットのオプション" + (active ? "　フィルター " + active : ""));
  const popup = Popup.new("sidebar-popup", trigger).anchor("bottom_left");
  if (!v.menu) return popup;
  const panel = menuCard().w(295);
  const pick = (id, label, hint = "") => {
    const enter = () => {
      v.submenu = id;
      if (id !== "tools") v.health = null;
    };
    panel.child(
      button(
        "sub-" + id,
        row(4).flex_1().child(clip(label)).child(small(hint)).child(small("›")),
        enter,
        v.submenu === id ? "selected" : "quiet",
      )
        .py(5)
        .on_hover((hover, c) => {
          if (hover && v.submenu !== id) {
            enter();
            c.notify();
          }
        }),
    );
  };
  if (listedHosts(v).length > 1 || hidden.size)
    pick("hosts", "表示するホスト", hidden.size ? "一部" : "すべて");
  if (v.fleet.panels.length > 1) pick("target", "実行先を切り替え", v.host.name);
  pick("sort", "並べ替え", sorts[v.sort]);
  pick("workers", "ワーカーの表示設定");
  panel.child(line().my(3)).child(small("フィルター").px(9).py(3).font_semibold());
  for (const [key, label, art] of filters) {
    panel.child(
      button(key, row(7).flex_1().child(icon(art, 13)).child(clip(label)).child(switchMark(v[key])), () => {
        v.submenu = "";
        set(v, key, !v[key]);
      }).py(6),
    );
  }
  if (active)
    panel.child(
      button("clear-filters", "フィルターをクリア", () => {
        writeView(v, Object.fromEntries(filters.map(([key]) => [key, false])));
        setScope(v, new Set());
        close(v);
      }),
    );
  panel.child(line().my(3)).child(
    button(
      "customize-sidebar",
      row().flex_1().child(icon("gear", 13)).child(clip("サイドバーの設定")).child(small("›")),
      () => {
        close(v);
        settings();
      },
    ).py(5),
  );
  pick("tools", "その他");
  const content = row(0)
    .id("options")
    .items_start()
    .child(panel)
    .track_focus(v.healthFocus)
    .on_key_down((e, c) => {
      if (e.keystroke !== "escape") return;
      if (v.health) v.health = null;
      else if (v.submenu) v.submenu = "";
      else close(v);
      c.stop_propagation();
      c.notify();
    })
    .on_mouse_down_out((e, c) => {
      if (e.button === "left") {
        close(v);
        c.notify();
      }
    });
  if (v.submenu) content.child(submenu(v, hidden));
  return popup.content(content);
}
