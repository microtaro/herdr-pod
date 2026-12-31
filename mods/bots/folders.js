import { appHome, pickFiles, openOverlay, props, shared, setShared, closeOverlay } from "herdr";
import { InputState } from "gpui-base";
import { nonce } from "./model.js";
import { image } from "gpui-kit";
import { avatar, row, col, button, clip, field, fill, icon, small, title, theme, line } from "./ui.js";
import { groupFace } from "./groups.js";
import { folderError, folderMembers, chosenMembers } from "./folder-values.js";
import { hostPath } from "./host.js";

const iconList = [
  "⧉",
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
  if (content === "⧉") return face.child(icon("layers",size * 0.76).text_color(style?.color || theme().muted));
  const aspect = photo(content) ? Number(localStorage.getItem("bots.folderAspect." + content)) || 1 : 1;
  return face.child(
    photo(content)
      ? image("mods/bots/portraits/" + content).w(Math.min(size,size*aspect)).h(Math.min(size,size/aspect))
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
      host: v.host.key,
      binding: v.host,
      initialHost: v.host.key,
      origin: v.nav?.origin || { expectedEnvironment: v.data?.environmentId, expectedRoot: v.data?.root },
      shortcut: "folder",
      folderAction: action,
      folderSource: v.nav?.folderSource || v.data?.folderStyles?.find((r) => r.name === name),
      folderName: name,
      folderEntries: entries,
      selectionReceipt: v.nav?.selectionReceipt,
    },
  });
}

export function beginFolder(v, cx) {
  const { folderName, folderAction, folderEntries } = props();
  const item = v.data.folderStyles?.find((f) => f.name === folderName);
  if (folderName && (!item || props()?.folderSource?.folderId && props().folderSource.folderId !== item.folderId)) {
    v.error = "フォルダーがありません。もう一度開いてください。";
    return;
  }
  v.mode = "folder";
  v.folderEdit = {
    action: folderAction,
    knownFolders:[...(v.data.folders || [])],
    old: folderName,
    original: item && { ...item },
    members: folderMembers(v.data,folderName),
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
  v.inputs.folderColor.set_value(item?.color || "");
  v.inputs.folderSearch.set_value("");
  if (["new", "rename"].includes(folderAction)) v.inputs.folderName.focus();
  else if (folderAction === "add") {
    if (v.data.bots.some((b) => !b.archived && b.folder !== folderName) ||
        v.data.rooms.some((r) => !r.main && !r.archived && r.folder !== folderName))
      v.inputs.folderSearch.focus();
    const draft = v.folderEdit;
    const origin = props()?.origin;
    if (origin?.expectedEnvironment && origin.expectedRoot) cx.spawn(async (c) => {
      try {
        const result = await v.rpc.call("bots.list", { withoutChats:true,...origin });
        if (v.folderEdit === draft && !v.closed)
          draft.purposes = new Map(result.bots.map((b) => [b.id,b.specialty]));
      } catch (error) {
        if (!v.closed && v.folderEdit === draft) v.error = String(error);
      }
      c.notify();
    });
  }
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
  v.inputs = { folderMarker: InputState.new({ placeholder: "1〜2 文字", value: d.marker }),
    folderColor: InputState.new({ placeholder: "#RRGGBB", value: d.color }) };
  v.inputs.folderColor.on("change", (_,c) => folderColor(v,c));
  v.inputs.folderMarker.on("change", (_, c) => {
    publishStyle(v, d);
    c.notify();
  });
  v.inputs.folderMarker.on("submit", () => closeOverlay(String(props().overlay)));
}

export function folderColor(v, cx) {
  const d = v.folderStyle || v.folderEdit;
  const value = v.inputs.folderColor.value().trim();
  if (!d) return;
  d.badColor = value !== "" && !/^#[0-9a-f]{6}$/i.test(value);
  if (!d.badColor) {
    d.color = value;
    publishStyle(v,d);
  }
  cx.notify();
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
  const problem = folderError(name,d.knownFolders,d.old);
  if (problem) return problem;
  if (d.loading) return "画像を読み込み中…";
  if (d.badColor) return "色は #RRGGBB で指定してください。";
  const symbol = identity(v, d).icon;
  if (!symbol || (d.tab === "letter" && Array.from(symbol).length > 2))
    return "1〜2 文字を入力してください。";
  return "";
}
export function submitFolder(v, cx) {
  const d = v.folderEdit;
  const name = v.inputs.folderName.value().trim();
  if (v.busy || invalid(v, d, name)) return;
  const done = () => {
    const receipt = props()?.selectionReceipt;
    if (receipt) setShared(receipt, "clear");
    if (["new","add"].includes(d.action)) {
      setShared(v.key("folderReveal"), { name, ...origin, at:Date.now() });
    }
    v.dismiss();
  };
  const origin = props()?.origin || { expectedEnvironment: v.data.environmentId, expectedRoot: v.data.root };
  if (d.action === "add") {
    const entries = chosenMembers(v.data,d.entries);
    if (entries.length !== d.entries.length) { v.error = "メンバーが変更されました。"; return; }
    v.request(cx, "sidebar.apply", {
      action: "move", layoutOnly: true, entries, folder: d.old, expectedFolderId:d.original?.folderId, ...origin,
    }, done);
    return;
  }
  v.request(
    cx,
    "folder.save",
    {
      old: d.old,
      name: d.action === "delete" ? "" : name,
      folderDialog:true,
      expectedFolders:["new","rename"].includes(d.action) ? d.knownFolders : undefined,
      expectedFolderId: d.original?.folderId,
      expectedMembers: d.action === "delete" ? d.members : undefined,
      expectedStyle: d.action === "icon" || d.action === "rename" ? d.original : undefined,
      ...identity(v, d),
      entries: d.action === "new" && d.entries.length ? d.entries : undefined,
      layoutOnly: true,
      ...origin,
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
    const load = (cx, paths) => {
      if (d.loading || v.busy) return;
      d.loading = true;
      d.imageError = "";
      cx.spawn(async (c) => {
        try {
          if (v.host.machine) throw Error("実行ホスト側で画像を指定してください。");
          const [path] = paths || (await pickFiles({prompt:"画像を選択"})) || [];
          if (!path || v.closed) return;
          const result = await v.rpc.call("portrait", { home:appHome(), path:hostPath(path,v.host), folderIcon:true });
          if (v.closed || d.tab !== "image") return;
          d.icon = result.portrait;
          localStorage.setItem("bots.folderAspect." + d.icon,String(result.width/result.height));
          publishStyle(v,d);
          if (v.nav?.folderStyle) closeOverlay(String(props().overlay));
        } catch (error) {
          d.imageError = String(error);
        } finally {
          d.loading = false;
          c.notify();
        }
      });
    };
    box.child(button("upload",d.loading ? "読み込み中…" : "画像を選択またはドロップ",(cx) => load(cx),"raised")
      .h(64).on_drop((e,c) => load(c,e.paths)));
    if (d.imageError) box.child(small(d.imageError,theme().blocked));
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
                d.badColor = false;
                v.inputs.folderColor.set_value(x);
                publishStyle(v, d);
              },
              d.color === x ? "selected" : "quiet",
            )
              .px(5)
              .py(2),
          ),
        ),
    );
    box.child(row(4).child(small("カスタム色")).child(field(v.inputs.folderColor).flex_1().h(28)));
    if (d.badColor) box.child(small("色は #RRGGBB で指定してください。",theme().blocked));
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
                x === "⧉" ? icon("layers",17).text_color(d.color || theme().foreground) :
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
    if (![name,detail,v.host.name,kind === "bot" && d.purposes?.get(id)].filter(Boolean)
      .some((s) => s.toLowerCase().includes(search))) continue;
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
