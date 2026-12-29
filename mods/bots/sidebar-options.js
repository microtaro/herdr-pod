import { Popup } from "gpui-base";
import { div } from "gpui-kit";
import { shared, setShared } from "herdr";
import { col, row, clip, line, icon, small, button, theme, scroll } from "./ui.js";

const sorts = { manual: "手動", smart: "Agent のアクティビティ", recent: "最近", name: "名前" };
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

export function initOptions(v) {
  const read = (key, fallback) => {
    const state = localStorage.getItem(v.key(key));
    return state == null ? fallback : state === "yes";
  };
  for (const [key] of filters) v[key] = read(key, false);
  for (const [key, , fallback] of workers) v[key] = read(key, fallback);
  const saved = localStorage.getItem(v.key("sort"));
  v.sort = Object.hasOwn(sorts, saved) ? saved : "manual";
}
export function setSort(v, key) {
  v.sort = key;
  localStorage.setItem(v.key("sort"), key);
}

function set(v, key, on) {
  v[key] = on;
  localStorage.setItem(v.key(key), on ? "yes" : "no");
}
export function hiddenHosts(v) {
  const keys = shared("bots.hiddenHosts");
  const hidden = new Set(Array.isArray(keys) ? keys : []);
  return new Set(v.fleet.panels.filter((p) => p !== v && hidden.has(p.host.key)).map((p) => p.host.key));
}

// Only a pop-out owns these chat ids. Use a per-instance key so replacing
// a floating view cannot unregister the replacement during cleanup.
export function windowChats(v, opening) {
  if (!v.tabs || !v.windowKey) return;
  const key = v.key("floating");
  const windows = { ...shared(key) };
  if (opening) windows[v.windowKey] = v.tabs.map((t) => t.chat);
  else delete windows[v.windowKey];
  setShared(key, windows);
}
export function popped(v) {
  return new Set(v.hidePopped ? Object.values(shared(v.key("floating")) || {}).flat() : []);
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
  const add = (key, label, fn) =>
    menu.child(
      button(key, clip(label), (c) => {
        close(v);
        fn(c);
      }).py(5),
    );
  add("select-rows", v.multi ? "選択を終了" : "複数選択", () => {
    v.multi = !v.multi;
    v.selectedRows = [];
    v.selectionAnchor = null;
    v.plainRow = false;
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
    choice("all", "すべてのホスト", !hidden.size, () => setShared("bots.hiddenHosts", []));
    result.child(line().my(3));
    for (const p of v.fleet.panels) {
      const key = p.host.key;
      choice(key, p.host.name, !hidden.has(key), (cx) => {
        if (hidden.has(key)) hidden.delete(key);
        else {
          if (p === v) {
            const next = v.fleet.panels.find(
              (other) => other !== v && other.ready && !other.offline && !hidden.has(other.host.key),
            );
            if (!next) return;
            close(v);
            v.fleet.activate(next, cx);
          }
          hidden.add(key);
        }
        setShared("bots.hiddenHosts", [...hidden]);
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
  if (v.fleet.panels.length > 1) {
    pick("hosts", "表示するホスト", hidden.size ? "一部" : "すべて");
    panel.child(line().my(3));
  }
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
        for (const [key] of filters) set(v, key, false);
        setShared("bots.hiddenHosts", []);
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
