import { groupOwner, groupAvailable, groupWindowScope } from "./remote-members.js";
import { openFolder } from "./folders.js";
import { closeOverlay, openOverlay, props, setShared, shared } from "herdr";
import { nonce } from "./model.js";
import { row, col, button, line, small, clip, avatar, theme } from "./ui.js";

function skipIntro(v, cx) {
  // The empty-card action belongs to this host. The appearance switch is
  // for every host and must remain independent of the runtime's enable flag.
  if (v.offline || v.busy || !v.ready) return;
  v.request(cx, "mods.setEnabled", { feature: "bots", enabled: false, emptyOnly: true }, (result) => {
    v.data.features = result.features;
  });
}

export function firstBot(v, cx, create) {
  const t = theme();
  const width = v.rail || v.narrow ? v.width : v.width >= 1120 ? 260 : 210;
  if (v.ready && !v.offline && !v.botsFolded && v.skipIntro === undefined) {
    const seen = v.key("teammateSeen");
    v.skipIntro = localStorage.getItem(seen) === "yes" && sessionStorage.getItem(seen) !== "yes";
    if (!v.skipIntro)
      cx.spawn(async (c) => {
        await c.sleep(0);
        sessionStorage.setItem(seen, "yes");
        localStorage.setItem(seen, "yes");
      });
  }
  if (v.skipIntro || !v.ready || v.offline) return col(0).h(0);
  const intro = col(5)
    .flex_none()
    .id("bot-introduction")
    .on_mouse_down("right", (_, c) => {
      c.stop_propagation();
      v.addToken = nonce();
      openOverlay({
        kind: "popup",
        mod: "bots",
        width: 155,
        height: 45,
        props: { host: v.host.key, binding: v.host, nav: { add: v.addToken, hide: true } },
      });
    });
  const head = row(0).child(clip("あなたの AI チームメイト").font_semibold().text_size(13));
  if (width >= 248) {
    for (const [face, color] of [
      ["A1", "#b1dbfc"],
      ["E1", "#ffdac3"],
      ["M1", "#dcc2ee"],
    ])
      head.child(avatar({ face, color }, 20).ml(-3).border_1().border_color(t.raised));
  }
  const actions = row(3)
    .flex_wrap()
    .child(button("first-bot", "新規ボット", create, "primary").justify_center().py(4).px(8))
    .child(
      button("skip-intro", "スキップ", (c) => skipIntro(v, c))
        .text_size(12)
        .px(4)
        .py(4)
        .tooltip("この実行先の Bots をオフにする。Mods 設定の Bots で再開できます。"),
    );
  return intro
    .rounded(10)
    .p(9)
    .bg(t.raised)
    .child(head)
    .when(width >= 192 && (!v.rail || v.height >= 400 || v.fleet.panels.length <= 1),
      (el) => el.child(small("タスクの割り当てや作業のスケジュール設定ができます。")))
    .child(actions);
}

export function openNewMenu(v) {
  const id = nonce();
  v.addToken = id;
  v.menu = false;
  v.health = null;
  openOverlay({
    kind: "popup",
    mod: "bots",
    width: 254,
    height: 218,
    props: {
      host: v.host.key,
      binding: v.host,
      nav: {
        add: id,
        group: groupAvailable(v),
        scoped: groupWindowScope(v) !== null,
        bots: v.data.features?.bots !== false,
      },
    },
  });
}

export function newMenu(v) {
  const menu = col(1).p(6).size_full();
  if (v.nav.hide)
    return menu.child(
      button("hide-empty", "非表示", () => {
        setShared(v.key("newMenu"), { token: v.nav.add, key: "hide" });
        closeOverlay(String(props().overlay));
      }),
    );
  const action = (key, name, enabled = true, reason = "") => {
    if (!enabled) return menu.child(col(0).h(32).px(8).justify_center()
      .child(small(name).truncate()).when(!!reason, (el) => el.child(small(reason).truncate().text_size(10))));
    return menu.child(
      button("add-" + key, clip(name), () => {
        setShared(v.key("newMenu"), { token: v.nav.add, key });
        closeOverlay(String(props().overlay));
      }).h(32),
    );
  };
  action("new", "◉　新規ボット", v.nav.bots);
  if (!v.nav.scoped || v.nav.group)
    action("room", v.nav.scoped ? "◎　新規グループ" : "◎　新規グループチャット", v.nav.bots && v.nav.group,
      v.nav.bots ? "一緒に組めるボットが2体必要です" : "この実行先の Bots はオフです");
  if (!v.nav.scoped) action("folder", "▱　新規フォルダー");
  menu.child(line().my(3));
  action("templates", "▦　テンプレートを見る", v.nav.bots);
  action("package", "↗　共有ファイルから…", v.nav.bots);
  action("import", "⇩　別のアプリからインポート…", v.nav.bots);
  return menu;
}

// Herdr popups run as separate views. Only the panel that opened the menu
// can accept its result, once. Reloaded views ignore stale selections.
export function receiveNew(v, cx) {
  const msg = v.addToken && shared(v.key("newMenu"));
  if (!msg || v.addToken !== msg.token) return;
  v.addToken = null;
  cx.spawn(async (c) => {
    await c.sleep(0);
    if (!v.active || v.offline || shared(v.key("newMenu"))?.token !== msg.token) return;
    setShared(v.key("newMenu"), null);
    if (v.roomSaving || v.bindingGroup) return;
    if (msg.key === "hide") skipIntro(v, c);
    else if (msg.key === "folder") openFolder(v, "new");
    else if (msg.key === "room") {
      if (!groupAvailable(v)) {
        v.error = "一緒に組めるボットが2体必要です";
        c.notify();
        return;
      }
      const owner = groupOwner(v);
      const scope = groupWindowScope(v);
      if (v.rail) owner.openPanel("room", null, 0, scope);
      else v.switchChat(c, (ctx) => {
        v.fleet.switchHost(owner, ctx);
        owner.beginGroup("room.create", scope);
      });
    } else if (v.rail) v.openPanel(msg.key);
    else v.switchChat(c, (ctx) => v.createFrom(msg.key, ctx));
    c.notify();
  });
}
