import { appHome, pickFiles, openOverlay, props, shared, setShared, closeOverlay } from "herdr";
import { InputState } from "gpui-base";
import { nonce } from "./model.js";
import { image } from "gpui-kit";
import { avatar, row, col, button, clip, field, fill, icon, small, title, theme, line } from "./ui.js";
import { groupFace } from "./groups.js";
import { hostPath } from "./host.js";

const iconList = [
  "▰",
  "◈",
  "◆",
  "●",
  "★",
  "✿",
  "⌂",
  "⚑",
  "✦",
  "☕",
  "✎",
  "☀",
  "⚙",
  "◎",
  "♡",
  "☆",
  "▷",
  "▤",
  "⌘",
  "♪",
  "✉",
  "☏",
  "⚗",
  "⌥",
  "✈",
  "⚐",
  "✚",
  "◇",
  "☁",
  "♫",
  "▣",
  "☼",
];
const emoji = [
  "😀",
  "🤖",
  "🚀",
  "🍀",
  "🐳",
  "🐱",
  "🐶",
  "🐼",
  "🐙",
  "🌍",
  "🧪",
  "🔬",
  "📚",
  "💻",
  "💡",
  "🏠",
  "🪴",
  "🍎",
  "🔧",
  "🎨",
  "📌",
  "🔥",
  "🍵",
  "🌈",
];
const hues = ["", "#e14447", "#eb7929", "#dfaa1a", "#4da966", "#1d948a", "#4480d0", "#9364de", "#cd579a"];
const labels = {
  new: "新規フォルダー",
  rename: "フォルダー名を変更",
  icon: "アイコンを変更",
  add: "ボットやグループチャットを追加",
  delete: "フォルダーを削除",
};
const photo = (id) => /^\.?[a-f0-9]{64}\.(png|jpg|webp|gif)$/i.test(id);

export function folderBadge(style, size = 20) {
  const content = style?.icon || iconList[0];
  const face = col(0)
    .size(size)
    .flex_none()
    .items_center()
    .justify_center()
    .rounded(Math.max(4, Math.round(size * 0.25)))
    .overflow_hidden()
    .when(size >= 26, (el) => el.bg(theme().raised));
  return face.child(
    photo(content)
      ? image("mods/bots/portraits/" + content).size(size)
      : small(content, style?.color || theme().muted).text_size(
          Math.floor(size * (Array.from(content).length > 1 ? 0.4 : 0.63)),
        ),
  );
}

export function openFolder(v, action, name = "", entries) {
  openOverlay({
    kind: "dialog",
    mod: "bots",
    width: 546,
    height: 562,
    props: {
      initialHost: v.host.key,
      shortcut: "folder",
      folderAction: action,
      folderName: name,
      folderEntries: entries,
    },
  });
}

export function beginFolder(v) {
  const { folderName, folderAction, folderEntries } = props();
  const item = v.data.folderStyles?.find((f) => f.name === folderName);
  if (folderName && !item) {
    v.error = "フォルダーがありません。もう一度開いてください。";
    return;
  }
  v.mode = "folder";
  v.folderEdit = {
    action: folderAction,
    old: folderName,
    icon: item?.icon || iconList[0],
    color: item?.color || "",
    tab: photo(item?.icon)
      ? "image"
      : emoji.includes(item?.icon)
        ? "emoji"
        : item && !iconList.includes(item.icon)
          ? "letter"
          : "icon",
    entries: folderEntries || [],
    token: nonce(),
    marker: "",
  };
  v.folderEdit.marker = v.folderEdit.tab === "letter" ? item.icon : "";
  v.inputs.folderMarker.set_value(v.folderEdit.marker);
  v.inputs.folderName.set_value(folderName);
  v.inputs.folderSearch.set_value("");
  if (["new", "rename"].includes(folderAction)) v.inputs.folderName.focus();
  else if (folderAction === "add") v.inputs.folderSearch.focus();
  else v.editorFocus.focus();
}

// Esc closes the top Herdr overlay. A dedicated child keeps the name and
// selected members in the parent dialog. A result belongs to one draft only.
function publishStyle(v, d) {
  if (!v.nav?.folderStyle) return;
  const { token, color, icon, tab } = d;
  setShared(v.key("folderStyle"), { token, color, icon, tab, marker: v.inputs.folderMarker.value() });
}

export function initFolderStyle(v, cx) {
  const d = (v.folderStyle = { ...v.nav.folderStyle });
  v.editorFocus = cx.focus_handle();
  v.inputs = { folderMarker: InputState.new({ placeholder: "1〜3 文字", value: d.marker }) };
  v.inputs.folderMarker.on("change", (_, c) => {
    publishStyle(v, d);
    c.notify();
  });
  v.inputs.folderMarker.on("submit", () => closeOverlay(String(props().overlay)));
}

function identity(v, d) {
  if (d.action === "new" || d.action === "rename") {
    const edit = shared(v.key("folderStyle"));
    if (edit && edit.token === d.token) Object.assign(d, edit);
  } else d.marker = v.inputs.folderMarker.value();
  return { color: d.color, icon: d.tab === "letter" ? d.marker.trim() : d.icon };
}
function invalid(v, d, name) {
  if (d.action === "add") return d.entries.length ? "" : "未選択";
  if (d.action === "delete") return "";
  if (!name) return "名前が必要です。";
  if (name.length > 150) return "フォルダー名が長すぎます。";
  const key = name.toLowerCase();
  if (
    ["フォルダーなし", "no folder"].includes(key) ||
    v.data.folders?.some((f) => f !== d.old && f.toLowerCase() === key)
  )
    return "この名前はすでに使われています。";
  const symbol = identity(v, d).icon;
  if (!symbol || (!photo(symbol) && Array.from(symbol).length > 3)) return "1〜3 文字を入力してください。";
  return "";
}
export function submitFolder(v, cx) {
  const d = v.folderEdit;
  const name = v.inputs.folderName.value().trim();
  if (v.busy || invalid(v, d, name)) return;
  const done = () => {
    setShared(v.key("selectionReset"), Date.now());
    v.dismiss();
  };
  if (d.action === "add") {
    v.request(cx, "sidebar.apply", { action: "move", entries: d.entries, folder: d.old }, done);
    return;
  }
  v.request(
    cx,
    "folder.save",
    {
      old: d.old,
      name: d.action === "delete" ? "" : name,
      ...identity(v, d),
      entries: d.action === "new" && d.entries.length ? d.entries : undefined,
    },
    done,
  );
}

export function stylePicker(v, d) {
  const box = col(6).bg(theme().surface).rounded(9).p(8).border_1().border_color(theme().border);
  const head = row(0).rounded(6).bg(theme().raised);
  for (const [key, name] of [
    ["icon", "アイコン"],
    ["emoji", "絵文字"],
    ["letter", "文字"],
    ["image", "画像"],
  ]) {
    head.child(
      button(
        "style-" + key,
        name,
        () => {
          d.tab = key;
          publishStyle(v, d);
          if (key === "letter") v.inputs.folderMarker.focus();
          else v.editorFocus.focus();
        },
        key === d.tab ? "selected" : "quiet",
      )
        .px(4)
        .flex_1()
        .justify_center()
        .text_size(12),
    );
  }
  box.child(head);
  if (d.tab === "image") {
    box.child(
      button(
        "upload",
        "画像を選択",
        (cx) =>
          cx.spawn(async (c) => {
            try {
              if (v.host.machine) throw Error("実行ホスト側で画像を指定してください。");
              const [path] = (await pickFiles({ prompt: "画像を選択" })) || [];
              if (path)
                v.request(c, "portrait", { home: appHome(), path: hostPath(path, v.host) }, (r) => {
                  d.icon = r.portrait;
                  publishStyle(v, d);
                  if (v.nav?.folderStyle) closeOverlay(String(props().overlay));
                });
            } catch (e) {
              v.error = String(e);
              c.notify();
            }
          }),
        "raised",
      ),
    );
  } else {
    box.child(
      row(3)
        .flex_wrap()
        .children(
          hues.map((x, i) =>
            button(
              "folder-color-" + i,
              small(i ? "●" : "◉", x || theme().muted).text_size(19),
              () => {
                d.color = x;
                publishStyle(v, d);
              },
              d.color === x ? "selected" : "quiet",
            )
              .px(5)
              .py(2),
          ),
        ),
    );
    if (d.tab === "letter") box.child(field(v.inputs.folderMarker));
    else {
      const symbols = d.tab === "emoji" ? emoji : iconList;
      box.child(
        row(3)
          .flex_wrap()
          .children(
            symbols.map((x, i) =>
              button(
                "folder-icon-" + i,
                small(x, d.color || theme().foreground).text_size(17),
                () => {
                  d.icon = x;
                  publishStyle(v, d);
                },
                d.icon === x ? "selected" : "quiet",
              )
                .size(32)
                .p(0)
                .justify_center(),
            ),
          ),
      );
    }
  }
  return box;
}

function members(v, d, body) {
  const search = v.inputs.folderSearch.value().trim().toLowerCase();
  const candidates = [];
  for (const r of v.data.rooms) {
    if (r.archived || r.main || r.folder === d.old) continue;
    const people = v.data.chats
      .filter((c) => c.room === r.id && !c.closed)
      .sort((a, b) => a.seat - b.seat)
      .map((c) => v.data.bots.find((x) => x.id === c.bot && !x.archived))
      .filter(Boolean);
    candidates.push([r, "room", people]);
  }
  for (const b of v.data.bots) if (!b.archived && b.folder !== d.old) candidates.push([b, "bot"]);
  body.child(field(v.inputs.folderSearch));
  const list = col(1)
    .p(4)
    .max_h(Math.max(100, Math.min(258, v.height - 249)))
    .border_1()
    .border_color(theme().border)
    .rounded(9)
    .id("folder-list")
    .overflow_y_scrollbar();
  let hits = 0;
  for (const [entry, kind, people] of candidates) {
    const { folder, revision, name, id } = entry;
    const detail = [people?.map((b) => b.name).join("、"), folder].filter(Boolean).join(" · ");
    if (!(name + " " + detail).toLowerCase().includes(search)) continue;
    hits++;
    const picked = d.entries.some((e) => e.id === id && e.kind === kind);
    const face = people ? groupFace(people, 28) : avatar(entry, 28);
    const info = col(1)
      .flex_1()
      .child(clip(name))
      .when(!!detail, (el) => el.child(small(detail).truncate()));
    list.child(
      button(
        "choose-" + id,
        row(8)
          .flex_1()
          .child(face)
          .child(info)
          .child(small(picked ? "☑" : "☐", picked ? theme().foreground : theme().muted).text_size(18)),
        () => {
          d.entries = picked
            ? d.entries.filter((e) => e.kind !== kind || e.id !== id)
            : [...d.entries, { kind, id, folder, revision }];
        },
        picked ? "raised" : "quiet",
      ).h(43),
    );
  }
  if (!hits) list.child(small("追加できるボットやグループがありません。").p(9));
  body.child(list);
}

export function folderDialog(v) {
  const t = theme(),
    d = v.folderEdit,
    action = d.action;
  const naming = action === "new" || action === "rename";
  const adding = action === "add",
    deleting = action === "delete";
  const name = v.inputs.folderName.value().trim();
  const problem = invalid(v, d, name);
  const panel = col(14)
    .p(18)
    .w(Math.min(420, Math.max(232, v.width - 20)))
    .max_h(Math.max(220, v.height - 12))
    .border_1()
    .border_color(t.border)
    .rounded(13)
    .bg(t.surface)
    .child(title(labels[action]));
  const body = col(10).id("folder-fields").overflow_y_scrollbar();
  if (action === "new")
    body.child(
      small(
        d.entries.length
          ? d.entries.length + " 件を新しいフォルダーに移動します。"
          : "関連するボットとグループチャットをサイドバーでまとめます。",
      ),
    );
  if (deleting) body.child(small("フォルダーを削除しても、中のボットやグループチャットは残ります。"));
  const badge = folderBadge(identity(v, d), adding || deleting ? 40 : 60);
  const first = row(10);
  if (naming) {
    badge
      .relative()
      .child(
        col(0).absolute().right(0).bottom(0).size(20).p(3).rounded(10).bg(t.surface).child(icon("edit", 13)),
      );
    const trigger = button("pick-style", badge, () => {
      const { token, color, icon, tab, marker } = d;
      openOverlay({
        kind: "popup",
        mod: "bots",
        width: 358,
        height: 268,
        props: {
          host: v.host.key,
          binding: v.host,
          nav: { folderStyle: { token, color, icon, tab, marker } },
        },
      });
    })
      .p(0)
      .tooltip("アイコンを変更");
    first
      .child(trigger)
      .child(field(v.inputs.folderName).flex_1().min_w(0).border_0().bg(t.surface).text_size(18).h(44));
  } else
    first.child(badge).child(
      col(1)
        .flex_1()
        .when(adding, (el) => el.child(small("移動先")))
        .child(clip(name).font_semibold()),
    );
  body.child(first);
  if (adding) members(v, d, body);
  if (action === "icon") body.child(stylePicker(v, d));
  if (problem && !adding && name) body.child(small(problem, t.blocked));
  const label = adding
    ? "移動" + (d.entries.length ? " (" + d.entries.length + ")" : "")
    : deleting
      ? "削除"
      : action === "new"
        ? "フォルダーを作成"
        : "保存";
  panel.child(body).child(
    row()
      .flex_none()
      .child(fill())
      .child(button("cancel-folder", "キャンセル", () => v.dismiss()))
      .child(
        button("commit-folder", label, (c) => submitFolder(v, c), deleting ? "warn" : "primary").opacity(
          problem || v.busy ? 0.48 : 1,
        ),
      ),
  );
  return col(0).flex_1().items_center().justify_center().child(panel);
}
