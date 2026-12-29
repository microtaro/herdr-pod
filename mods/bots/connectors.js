import { openOverlay, shared, setShared } from "herdr";
import {
  icon,
  row,
  col,
  button,
  small,
  clip,
  scroll,
  title,
  field,
  avatar,
  fill,
  card,
  line,
  theme,
} from "./ui.js";
import { nonce } from "./model.js";
import { candidates, linkRequest, providers, registry } from "./connector-catalog.js";
import { openGitHub } from "./github.js";

// A view belongs to one host's Panel and one saved bot. Replacing the view
// invalidates any outstanding list response and setup dialog.
function load(v, cx, s, op, params) {
  if (s.busy) return;
  s.busy = true;
  s.error = "";
  cx.spawn(async (c) => {
    try {
      if (op) {
        const result = await v.rpc.call(op, params);
        s.notice =
          op === "bots.connection.set"
            ? params.on
              ? "連携を有効にしました。"
              : "連携を無効にしました。"
            : result.existing
              ? "この接続は追加済みです。"
              : result.link
                ? "連携を追加しました。"
                : "このボットから連携を外しました。";
        s.remove = null;
        s.add = false;
        cancelSetup(s);
        v.reload(c);
      }
      const response = await v.rpc.call("bots.connectors.list", { botId: s.botId });
      if (v.connectors === s) s.links = response.links;
    } catch (error) {
      s.error = String(error);
    } finally {
      s.busy = false;
      c.notify();
    }
  });
}

export function openConnectors(v, cx, botId = v.bot?.id) {
  if (v.rail) return v.openPanel("connectors");
  const from = v.mode === "edit" ? "edit" : "home";
  const s = { botId, from, filter: "all" };
  v.connectors = s;
  v.mode = "connectors";
  v.panel = 1;
  v.menu = false;
  v.editorFocus.focus();
  v.inputs.connectorSearch.set_value("");
  if (botId) load(v, cx, s);
}

function cancelSetup(s) {
  if (s.setup) setShared(s.setup.reply, null);
  s.setup = null;
}

function openProvider(v, cx, s, bot, provider, link) {
  if (s.busy) return;
  s.error = s.notice = "";
  if (provider.mod === "github") {
    if (v.data.features?.github === false) {
      s.error = "GitHub はオフです。「Mods 設定」の「連携」で有効にできます。";
      return;
    }
    return openGitHub(v, cx, "connect", bot.id, {
      route: link?.route,
      back: (c) => {
        if (v.connectors !== s) return;
        v.mode = "connectors";
        v.editorFocus.focus();
        s.add = false;
        load(v, c, s);
      },
    });
  }
  const reply = "herdr-pod.setup." + nonce();
  try {
    openOverlay({
      mod: provider.mod,
      kind: "dialog",
      width: 460,
      height: 320,
      props: {
        pod: {
          version: 1,
          action: link ? "manage" : "add",
          botId: bot.id,
          botName: bot.name,
          host: { name: v.host.name, wsl: v.host.wsl, machine: v.host.machine },
          ...(link ? { link } : { reply }),
        },
      },
    });
    if (!link) s.setup = { provider, reply };
  } catch (e) {
    s.error = provider.mod + " を開けませんでした。mod の導入状況を確認してください。 " + String(e);
  }
}

// The provider registry supplies display names, never trusted image paths.
function appMark(provider) {
  const parts = provider.name.split(/\s+/);
  const initials =
    provider.mod === "github"
      ? "GH"
      : parts
          .slice(0, 2)
          .map((word) => Array.from(word)[0])
          .join("")
          .toUpperCase();
  return row(0)
    .size(32)
    .flex_none()
    .rounded(9)
    .border_1()
    .border_color(theme().border)
    .justify_center()
    .child(small(initials, theme().foreground).font_semibold().truncate())
    .tooltip(provider.name);
}

function addPage(v, s, bot, all, box) {
  const input = v.inputs.connectorSearch;
  if (s.setup) {
    const { provider, reply } = s.setup;
    const raw = shared(reply);
    const request = linkRequest(bot.id, provider.mod, raw);
    box.child(title(provider.name + "  ·  " + provider.mod));
    if (raw == null) box.child(small("連携先を選択しなかった場合は、一覧に戻ってください。"));
    else if (!request) box.child(small("接続先の識別子または表示名を確認してください。", theme().blocked));
    else if (!all.some((p) => p.mod === provider.mod))
      box.child(small("この連携 mod は登録から外れました。", theme().blocked));
    else {
      box
        .child(small("接続先　" + request.label + "  ·  " + request.externalId))
        .child(small("このボットに追加すると、連携先からのイベントを予定の実行条件に使えます。"))
        .child(
          button(
            "connect-save",
            bot.name + " に追加",
            (c) => {
              if (providers(shared(registry)).some((p) => p.mod === provider.mod))
                load(v, c, s, "bots.connectors.link", request);
            },
            "primary",
          ),
        );
    }
    return box.child(button("connect-cancel", "一覧に戻る", () => cancelSetup(s)));
  }
  box.child(field(input));
  const chips = row(4).flex_wrap().flex_none();
  for (const [key, label] of [
    ["all", "すべて"],
    ["builtin", "コーディング"],
    ["mod", "カスタム"],
  ])
    chips.child(
      button(
        "filter-" + key,
        label,
        () => {
          s.filter = key;
        },
        s.filter === key ? "selected" : "quiet",
      ),
    );
  box.child(chips);
  const rows = candidates(all, s.filter, input.value());
  if (!rows.length) box.child(small("該当する連携先がありません。"));
  if (rows.length) box.child(small("アプリ　" + rows.length));
  const wide = v.width >= 724;
  let cells;
  for (const [index, p] of rows.entries()) {
    if (!wide || !(index % 2)) {
      cells = row(10).flex_none();
    }
    const count = s.links.filter((x) => x.mod === p.mod).length;
    const info = col(2).flex_1().child(clip(p.name).font_semibold());
    if (p.description) info.child(small(p.description));
    const cell = row(8)
      .flex_1()
      .py(9)
      .child(appMark(p))
      .child(info)
      .child(
        button("add-" + p.mod, count ? "さらに追加" : "追加", (c) => openProvider(v, c, s, bot, p), "raised"),
      );
    cells.child(cell);
    if (wide && index === rows.length - 1 && !(index % 2)) cells.child(fill());
    if (!wide || index % 2 || index === rows.length - 1) box.child(cells);
  }
  return box.child(small("追加の連携は、信頼できる mod を Herdr で開いて登録してください。"));
}

export function connectors(v, s, inline = false) {
  const bot = v.data.bots.find((b) => b.id === s.botId && !b.archived);
  const all = providers(shared(registry));
  const page = col(10)
    .flex_1()
    .min_h(0)
    .p(inline ? 12 : 16);
  const header = row(4)
    .flex_none()
    .flex_wrap()
    .child(title(s.add ? (bot?.name || "") + " にアプリを追加" : "コネクター"))
    .child(fill());
  const add = () => {
    if (!s.links) return;
    s.add = true;
    s.filter = "all";
    s.notice = s.error = "";
    v.inputs.connectorSearch.set_value("");
    v.inputs.connectorSearch.focus();
  };
  if (bot && !s.add && !s.remove) {
    header.child(
      button("connect-refresh", s.busy ? "…" : icon("refresh"), (c) => load(v, c, s)).tooltip("再読み込み"),
    );
    if (s.links?.length) header.child(button("connect-add", "＋", add).tooltip("コネクターを追加"));
  }
  function back() {
    if (s.busy) return;
    if (s.add || s.remove) {
      cancelSetup(s);
      s.remove = null;
      s.add = false;
      s.error = "";
      v.editorFocus.focus();
    } else {
      v.mode = s.from;
      v.connectors = null;
    }
  }
  page.track_focus(v.editorFocus).on_key_down((event, cx) => {
    if (event.keystroke !== "escape") return;
    back();
    cx.stop_propagation();
    cx.notify();
  });
  if (s.add || s.remove || !inline || s.from === "edit")
    header.child(
      button(
        "connect-back",
        s.add ? "×" : s.remove ? "戻る" : s.from === "edit" ? "設定に戻る" : "会話に戻る",
        back,
      ),
    );
  if (!inline || s.from === "edit" || s.add || s.remove || s.error || s.links?.length || !s.links)
    page.child(header);
  if (!bot) return page.child(small("ボットを選び直してください。"));
  if (!inline && !s.add)
    page.child(row().child(avatar(bot, 28)).child(clip(bot.name).font_semibold()).child(small(v.host.name)));
  if (s.error) page.child(small(s.error, theme().blocked));
  if (s.notice) page.child(small(s.notice, theme().done));
  if (!s.links)
    return page.child(small(s.busy ? "接続先を確認中…" : "実行先の Herdr Pod の版を確認してください。"));
  const box = scroll(s.add ? "available-apps" : "connected-apps").gap(10);
  if (s.add) {
    page
      .bg(theme().surface)
      .h_full()
      .w_full()
      .max_w(920)
      .max_h(642)
      .rounded(11)
      .border_1()
      .border_color(theme().border);
    return col()
      .flex_1()
      .items_center()
      .justify_center()
      .p(14)
      .bg(theme().background)
      .child(page.child(addPage(v, s, bot, all, box)));
  }
  if (s.remove) {
    const link = s.remove,
      gh = link.mod === "github";
    box
      .child(title(link.label + "  ·  " + link.mod))
      .child(
        small(
          gh
            ? "このボットとリポジトリの接続と受信一覧を外します。会話と GitHub 上の投稿は残ります。"
            : "このボットへの新しいイベントの受付を停止します。サービス側の認証と過去の記録は残ります。",
        ),
      )
      .child(
        button(
          "detach-confirm",
          bot.name + " から外す",
          (c) =>
            gh
              ? load(v, c, s, "bots.github.remove", { botId: bot.id, userId: link.userId, route: link.route })
              : load(v, c, s, "bots.connectors.remove", { botId: bot.id, mod: link.mod, id: link.id }),
          "warn",
        ),
      );
    return page.child(box);
  }
  if (!s.links.length) {
    const marks = row(8).justify_center().flex_wrap();
    for (const app of all.slice(0, 7)) marks.child(appMark(app));
    const apps = all
      .slice(0, 4)
      .map((p) => p.name)
      .join("、");
    box.child(
      col(12)
        .pt(32)
        .items_center()
        .child(marks)
        .child(
          small(
            bot.name +
              " が使うアプリを接続してください。" +
              apps +
              (all.length > 4 ? " など" : "") +
              " を追加できます。",
          )
            .max_w(256)
            .text_center(),
        )
        .child(button("connect-add", "＋ コネクターを追加", add, "primary")),
    );
  }
  const group = card().p(8).gap(6);
  for (const [index, link] of s.links.entries()) {
    const p = all.find((p) => p.mod === link.mod);
    const k = link.mod + "-" + (link.id || link.route);
    const detail =
      link.mod === "github" ? "@" + link.login + "  ·  " + link.handle : link.mod + "  ·  " + link.externalId;
    const text = (p?.name || link.mod) + "  ·  " + link.label;
    const info = col(3)
      .flex_1()
      .min_w(0)
      .child(small(text, theme().foreground).font_semibold().truncate().tooltip(text))
      .child(small(detail).truncate().tooltip(detail));
    const top = row().flex_none().p(4).child(info);
    if (link.mod === "github" && link.installationId)
      top.child(
        button("enable-" + k, link.enabled ? "無効にする" : "有効にする", (c) =>
          load(v, c, s, "bots.connection.set", {
            botId: bot.id,
            source: "github",
            id: link.installationId,
            on: !link.enabled,
          }),
        ),
      );
    if (p) top.child(button("open-" + k, "設定", (c) => openProvider(v, c, s, bot, p, link), "raised"));
    top.child(
      button("remove-" + k, "外す", () => {
        s.notice = s.error = "";
        s.remove = link;
      }),
    );
    if (index) group.child(line());
    group.child(top);
    if (!p) group.child(small("この画面に連携 mod が登録されていません。", theme().blocked));
    if (link.error) group.child(small(link.error, theme().blocked));
  }
  if (s.links.length) box.child(group);
  return page.child(box);
}
