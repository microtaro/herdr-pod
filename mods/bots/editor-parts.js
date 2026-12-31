import { hostPinned, hostRows, reconnectHost, unregisteredHosts } from "./host-creation.js";
import { refreshMachines } from "./servers.js";
import { beginAdmission, admissionDialog } from "./project-admission.js";
import { matchesProject } from "./project-values.js";
import { cycleFace, templateMatches, startTemplate, sameEditor } from "./profile.js";
import { queuePicture, loadPicture, flushPicture, changeControl } from "./setting-changes.js";
import { prepareProject, projectChoices } from "./projects.js";
import { Popup } from "gpui-base";
import { div } from "gpui-kit";
import { spaces, appHome, pickFiles, pickFolder, openOverlay } from "herdr";
import { hostPath, hostName } from "./host.js";
import { outfits } from "./outfits.js";
import { templates } from "./catalog.js";
import { colors, faces, nonce } from "./model.js";
import { modelPicker } from "./model-picker.js";
import {
  icon,
  col,
  row,
  fill,
  line,
  title,
  small,
  clip,
  button,
  field,
  form,
  scroll,
  avatar,
  theme,
} from "./ui.js";

export function page(v, key = "") {
  const history = key === "memory-history";
  if (history) key = "memory";
  if (key === "repositories" || key === "task") prepareProject(v);
  const back = !key && v.mode === "edit" && v.profileRows.get(v.editorPage);
  v.editorPage = key;
  v.popup = "";
  v.openModels = null;
  v.soulEdit = key === "role" && (!!v.soulConflict || !v.inputs.role.value().trim());
  v.memoryHistory = history;
  v.memoryEdit = v.showTidyTimes = false;
  v.tidyReview = null;
  v.noteMessage = v.upkeepMessage = "";
  if (key) v.pageScroll.scroll_to_item(0);
  if (back) back.focus();
  else v.editorFocus.focus();
}

export function settingBox() {
  return col(0).flex_none().rounded(10).bg(theme().raised).overflow_hidden();
}

export function inset(id, name, value, action, arrow = true) {
  const key = id.replace(/^edit-/, "");
  const mark =
    { permission: "shield", skills: "spark", more: "gear" }[key] ||
    (["agent", "host", "role", "memory", "people", "tools", "sharing", "look", "tidy", "connectors"].includes(
      key,
    )
      ? key
      : "");
  const cell = row(9)
    .flex_1()
    .when(!!mark, (el) => el.child(icon(mark, 14)))
    .child(div().child(name).font_semibold());
  if (typeof value === "string") cell.child(clip(value).text_right().text_size(12).text_color(theme().muted));
  else cell.child(fill()).child(value);
  if (arrow) cell.child(small("›").text_size(16));
  return button(id, cell, action)
    .h(37)
    .px(11)
    .tooltip(typeof value === "string" && value ? name + "　" + value : name);
}

export function toggle(id, on, label, action) {
  const t = theme();
  const mark = row(0)
    .w(32)
    .h(18)
    .p(3)
    .rounded(10)
    .bg(on ? t.solid : t.muted)
    .when(on, (el) => el.justify_end())
    .child(
      div()
        .size(12)
        .rounded(8)
        .bg(on ? t.solid_foreground : t.surface),
    );
  return button(id, mark, action)
    .px(4)
    .py(5)
    .tooltip(label + (on ? "　オン" : "　オフ"))
    .accessibility_label(label + (on ? " オン" : " オフ"));
}

export function popup(v, key) {
  if (v.popup==="project-admission" && key!==v.popup) {
    v.projectAdmission=null;
    v.projectDraft=null;
  }
  if (v.popup === "host" && key !== "host") {
    if (v.serverTicket && typeof v.serverTicket === "object") v.error = "";
    v.hostChange = v.serverTicket = null;
  }
  if (key === "host") v.serverTicket = null;
  v.popup = key;
  v.openModels = null;
  v.inputs.projectSearch.set_value("");
  v.customColor = false;
  v.outfitOpen = false;
  v.editorFocus.focus();
}

export function modal(v, body, close, alignRight = false) {
  const layer = col(0)
    .id("picker-shield")
    .absolute()
    .inset_0()
    .p(12)
    .justify_center()
    .bg("#00000030")
    .on_mouse_down("left", (_, c) => c.stop_propagation());
  if (alignRight) layer.items_end();
  else layer.items_center();
  // The backdrop owns the outside click. It must not also press Save below it.
  return layer.child(
    body.id("picker-popover").on_mouse_down_out((event, cx) => {
      if (event.button !== "left") return;
      close(cx);
      cx.stop_propagation();
      cx.notify();
    }),
  );
}

export function templateList(v) {
  const query = v.inputs.template.value().trim();
  const matches = templateMatches(query, v.category);
  const selected = matches.find(({ entry }) => entry.id === v.browsing)?.entry || matches[0]?.entry;
  const split = v.width - 24 >= 896;
  const list = scroll("templates").gap(4).track_scroll(v.templateScroll);
  const select = (x) => {
    v.browsing = x.id;
    v.templateDetail = !split;
    v.editorFocus.focus();
  };
  for (const { entry: x, showApps, time, header } of matches) {
    if (header) list.child(small(x.category).pt(8).flex_none().font_semibold());
    const label = col(3).flex_1().child(clip(x.name).font_semibold()).child(small(x.line).truncate());
    if (showApps) label.child(small(x.apps.join(" · ")));
    if (time) label.child(small(time.when + "　" + time.what));
    const entry = button("tpl-" + x.id, row(8).flex_1()
      .child(avatar({ face: x.face, color: colors[0] }, 32)).child(label),
      (_, event) => {
        if (split && event.click_count === 2) startTemplate(v, x);
        else select(x);
      }, "quiet", true).flex_1().min_w(0);
    const item = row(3).flex_none().rounded(8)
      .bg(x === selected ? theme().selected : theme().surface).child(entry);
    if (split && x === selected)
      item.child(button("use-tpl-" + x.id, "使用", () => startTemplate(v, x), "raised"));
    list.child(item);
  }
  if (!matches.length) {
    list.child(small("一致するテンプレートがありません。"));
    if (query) list.child(button("blank-with-purpose", "検索した内容でボットを作成",
      () => startTemplate(v, null, query), "raised"))
      .child(button("clear-templates", "検索をクリア", () => {
        v.inputs.template.set_value("");
        v.inputs.template.focus();
      }));
  }
  const left = col()
    .flex_1()
    .p(14)
    .child(
      row()
        .flex_none()
        .child(field(v.inputs.template).flex_1().min_w(0))
        .child(
          button(
            "category",
            (v.category || "すべて") + " ⌄",
            () => {
              v.categories = !v.categories;
            },
            "raised",
          ),
        ),
    );
  if (v.categories)
    left.child(
      row(3)
        .flex_wrap()
        .flex_none()
        .children(
          ["", ...new Set(templates.map((x) => x.category))].map((name) =>
            button("cat-" + name, name || "すべて", () => {
              v.category = name;
              v.categories = false;
              v.browsing = "";
              v.templateDetail = false;
              v.templateScroll.scroll_to_item(0);
              v.inputs.template.focus();
            }),
          ),
        ),
    );
  left.child(list);
  const body = row(0).items_stretch().flex_1().min_h(0);
  if (split || !selected || !v.templateDetail) body.child(left);
  if (selected && (split || v.templateDetail)) {
    const x = selected;
    const detail = scroll("detail-" + x.id)
      .child(row(10).flex_none().child(avatar({ face: x.face, color: colors[0] }, 43))
        .child(col(3).flex_1().child(title(x.name)).child(small(x.category + " · 標準テンプレート"))))
      .child(div().child(x.line));
    if (x.needsSetup) detail.child(small("必要な設定")).child(div().child(x.needsSetup));
    detail.child(settingBox().p(10).gap(6).child(small("チャットの例"))
      .child(div().child(x.example1)).child(div().child(x.example2)))
      .child(small("最初にすること")).child(div().child(x.firstChat));
    if (x.skills.length || x.apps.length || x.times.length || x.events.length)
      detail.child(line()).child(small("含まれるもの"));
    for (const skill of x.skills) detail.child(div().child("スキル　" + skill));
    for (const job of x.times) detail.child(div().child("オフ　" + job.when + "　" + job.what));
    for (const event of x.events) detail.child(div().child("最初のチャット　" + event.trigger + "　" + (event.action || "")));
    if (x.apps.length) detail.child(small("連携先の候補　" + x.apps.join(" · ")));
    body.child(col().flex_1().p(14).bg(theme().background).child(detail)
      .child(button("use-template", "テンプレートを使う…", () => startTemplate(v, x), "primary").justify_center()));
  }
  const head = row().p(12).flex_none();
  if (!split && v.templateDetail)
    head.child(button("template-back", "‹ 一覧", () => {
      v.templateDetail = false;
      v.inputs.template.focus();
    }));
  else head.child(title("ボットテンプレート"));
  head.child(fill()).child(button("blank", "＋ 空のボット", () => startTemplate(v, null)))
    .child(button("back", "×", () => {
      if (v.creationEntry === "templates") return v.dismiss();
      v.mode = "new";
      page(v);
    }));
  return col(0).size_full().child(head).child(line()).child(body);
}

function looks(v) {
  const t = theme(),
    custom = !!(v.portrait || v.emoji);
  const pick = (face, cx, changes = {}) => {
    if (!sameEditor(v)) return;
    v.emoji = v.portrait = "";
    Object.assign(v, { face }, changes);
    queuePicture(v, cx);
  };
  const at = (n) => cycleFace(v, n);
  const card = col(7)
    .p(10)
    .rounded(12)
    .border_1()
    .border_color(t.border)
    .bg(t.surface)
    .shadow_lg()
    .w_full()
    .on_drop((event, c) => {
      const path = event.paths.find((p) => /\.(png|jpg|jpeg|gif|webp|icns)$/i.test(p));
      if (path) loadPicture(v, c, () => [path], appHome(), hostPath);
      else v.error = "画像ファイルを選んでください。";
      c.notify();
    })
    .max_w(336)
    .max_h(Math.max(185, v.height - 48));
  const content = col(7)
    .flex_none()
    .id("appearance-choices")
    .max_h(Math.max(105, v.height - 118))
    .overflow_y_scrollbar();
  const switchTo = (n) =>
    button("face-" + n, avatar({ face: at(n), color: v.color, outfit: v.outfit }, 44), (c) => pick(at(n), c))
      .opacity(0.6)
      .p(2);
  content
    .child(
      row(2)
        .justify_center()
        .flex_none()
        .child(button("previous", "‹", (c) => pick(at(-1), c)))
        .child(switchTo(-1))
        .child(
          button("outfit", avatar(v, v.width < 365 ? 72 : 100), (c) => {
            flushPicture(v, c);
            popup(v, "");
          })
            .p(3)
            .tooltip("この画像を使う"),
        )
        .child(switchTo(1))
        .child(button("next", "›", (c) => pick(at(1), c))),
    )
    .child(
      row(3)
        .justify_center()
        .flex_none()
        .child(
          button("all-looks", small("画像一覧"), () => {
            v.allLooks = !v.allLooks;
          }),
        )
        .child(
          button("costume", small("衣装　⌄"), () => {
            v.outfitOpen = !v.outfitOpen;
          }),
        ),
    );
  if (v.allLooks)
    content.child(
      row(3)
        .flex_wrap()
        .flex_none()
        .children(
          faces.map((face) =>
            button(
              "picture-" + face,
              avatar({ face, color: v.color, outfit: v.outfit }, 34),
              (c) => {
                pick(face, c);
                v.allLooks = false;
              },
              v.face === face && !custom ? "selected" : "quiet",
            ).p(3),
          ),
        ),
    );
  if (v.outfitOpen)
    content.child(
      row(3)
        .flex_wrap()
        .flex_none()
        .children(
          ["", ...Object.keys(outfits)].map((outfit) =>
            button(
              "wear-" + outfit,
              avatar({ face: v.face, color: v.color, outfit }, 34),
              (c) => {
                pick(v.face, c, { outfit });
                v.outfitOpen = false;
              },
              v.outfit === outfit && !custom ? "selected" : "quiet",
            ).p(3),
          ),
        ),
    );
  content.child(
    row(1)
      .flex_none()
      .flex_wrap()
      .justify_center()
      .children(
        colors.map((c) =>
          button("color-" + c, div().size(17).rounded(9).bg(c), (cx) => {
            pick(v.face, cx, { color: c });
          })
            .p(2)
            .rounded(12)
            .border_1()
            .border_color(v.color === c && !custom ? t.accent : t.surface),
        ),
      )
      .child(
        button("custom-tint", "＋", () => {
          v.customColor = !v.customColor;
          v.inputs.hex.set_value(v.color);
        })
          .px(2)
          .tooltip("カスタムカラー"),
      ),
  );
  if (v.customColor)
    content.child(
      row()
        .child(field(v.inputs.hex).flex_1())
        .child(
          button("apply-color", "適用", (cx) => {
            const color = v.inputs.hex.value().trim();
            if (/^#[0-9a-f]{6}$/i.test(color)) {
              pick(v.face, cx, { color: color.toLowerCase() });
              v.customColor = false;
            } else v.error = "背景色は # と6桁の16進数で入力してください。";
          }),
        ),
    );
  return card
    .child(content)
    .child(line())
    .child(
      row()
        .flex_none()
        .child(
          button("portrait", v.pictureLoading ? "読込中…" : "アップロード", (cx) =>
            loadPicture(v, cx, () => pickFiles({ prompt: "画像を選択" }), appHome(), hostPath)),
        )
        .child(fill())
        .child(button("close-looks", "完了", (c) => { flushPicture(v, c); popup(v, ""); }, "raised")),
    );
}

function selectProject(v, folder, cx) {
  if (!sameEditor(v)) { v.error="実行先を確認してください。"; return; }
  v.projectChoice = v.data.projects?.find((x)=>x.root===folder)?.id || null;
  v.projectDraft = null;
  const input = v.inputs.project;
  popup(v, "");
  if (folder === input.value()) return;
  v.delegate = false;
  input.set_value(folder);
  if (v.mode === "edit") changeControl(v, cx, { projectId: folder || null });
}

function projectPicker(v, guard) {
  const i = v.inputs,
    q = i.projectSearch.value().trim().toLowerCase();
  const width = Math.min(v.width - 30, 347);
  const list = col(1)
    .id("available-spaces")
    .max_h(Math.max(72, Math.min(235, v.height - 260)))
    .overflow_y_scrollbar();
  const choices = projectChoices(v);
  const picked = i.project.value();
  if (picked && v.mode==="edit" && !choices.some((s) => s.folder === picked))
    choices.unshift({
      id: "linked",
      folder: picked,
      name: picked.split(/[\\/]/).filter(Boolean).pop() || picked,
    });
  const add = (id, name, path) =>
    list.child(
      button(
        "link-" + id,
        row(6)
          .flex_1()
          .when(!!path, (el) => el.child(icon("folder", 14)))
          .child(clip(name))
          .child(small(picked === path ? "✓" : "", theme().foreground)),
        (c) => selectProject(v, path, c),
      ).tooltip(path || name),
    );
  add("none", "なし（スタンドアロン）", "");
  let hits = 0;
  for (const s of choices) {
    if (!matchesProject(s,q)) continue;
    hits++;
    add(s.id, s.name, s.folder);
  }
  if (!hits)
    list.child(
      small(
        !choices.length ? "この実行先で追加するか、単独で使えます。" : "該当するプロジェクトがありません。",
      ).p(8),
    );
  const box = col(5)
    .p(6)
    .w(Math.max(208, width))
    .bg(theme().surface)
    .rounded(10)
    .shadow_lg()
    .border_1()
    .border_color(theme().border)
    .id("project-menu")
    .on_mouse_down_out((e, c) => {
      if (e.button !== "left") return;
      popup(v, "");
      c.stop_propagation();
      c.notify();
    });
  if (choices.length && (v.mode === "new" || v.editorPage === "skills" || choices.length > 6)) box.child(field(i.projectSearch));
  box.child(list).child(line());
  box.child(button("add-project","＋ プロジェクトを追加…",(cx)=>{
    popup(v,"");
    beginAdmission(v,cx,selectProject);
  }));
  box.child(button("manage-projects","プロジェクトを管理…",(cx)=>{
    const editor=v.editorOrigin;
    popup(v,"");
    const manage=(c)=>{
      if (editor!==v.editorOrigin || !sameEditor(v)) return;
      if (v.mode==="new") v.edit(null);
      beginAdmission(v,c,null,true,picked);
    };
    if (v.mode==="new" && guard) guard(v,cx,manage); else manage(cx);
  }));
  box.child(button("custom-path", "実行先のパスを入力…", () => popup(v, "project-path")));
  return box;
}

function projectPath(v) {
  const i = v.inputs;
  return col(10)
    .p(14)
    .w_full()
    .max_w(363)
    .bg(theme().surface)
    .rounded(11)
    .shadow_lg()
    .child(form("実行先のフォルダーを指定", i.customPath))
    .child(
      row()
        .child(button("cancel-project", "キャンセル", () => popup(v, "project")))
        .child(fill())
        .child(
          button(
            "use-path",
            "リンク",
            (cx) => {
              if (!i.customPath.value().trim()) return;
              try {
                selectProject(v, hostPath(i.customPath.value().trim(), v.host), cx);
              } catch (e) {
                v.error = String(e);
                popup(v, "");
              }
            },
            "raised",
          ),
        ),
    );
}

export function projectButton(v,guard) {
  const folder = v.inputs.project.value();
  const label =
    v.data.projects?.find((p) => p.root === folder)?.name ||
    spaces().find((s) => v.matchesSpace(s) && s.folder === folder)?.name ||
    folder.split(/[\\/]/).filter(Boolean).pop() ||
    folder;
  const trigger = button(
    "link-project",
    folder
      ? "▤  " + label + "  ⌄"
      : v.editorPage === "skills"
        ? "＋ プロジェクトをリンク"
        : v.mode === "new"
        ? "＋ プロジェクトにリンク"
        : "なし（スタンドアロン）  ⌄",
    () => {
      v.inputs.customPath.set_value(folder);
      popup(v, "project");
    },
    "quiet",
  )
    .rounded(v.mode === "new" ? 15 : 7)
    .py(5)
    .border_1()
    .border_color(theme().border)
    .tooltip(folder || "プロジェクトにリンク")
    .max_w(Math.max(143, Math.min(336, v.width - 90)));
  const picker = Popup.new("project-trigger", trigger)
    .anchor(v.mode === "new" ? "bottom_left" : "top_left")
    .min_w(0);
  if (v.popup === "project") picker.content(projectPicker(v,guard));
  if (folder && v.mode==="new") return row(2).child(picker)
    .child(button("unlink-project","×",(c)=>selectProject(v,"",c)).tooltip("プロジェクトの選択を解除"));
  return picker;
}

function hostPicker(v) {
  const servers = (addServer, selectMachine = null) => {
    if (hostPinned(v) || v.hostChange) return;
    popup(v, "");
    v.serverTicket = addServer ? nonce() : null;
    openOverlay({
      kind: "window", mod: "bots", width: 760, height: 620,
      props: { section: "servers", addServer, selectMachine, serverTicket: v.serverTicket },
    });
  };
  const list = scroll("host-list").gap(2);
  for (const {panel:p,blocked,reconnect,update} of hostRows(v)) {
    if (blocked) {
      const entry = row().child(clip(hostName(p.host)).flex_1()).child(small(blocked));
      if (update) entry.child(button("host-update-"+p.host.key,"更新…",()=>servers(true,update),"raised"));
      if (reconnect) entry.child(button("host-reconnect-"+p.host.key,p.connectAttempt?"接続中…":"再接続",
        (c)=>reconnectHost(v,p,c),"raised"));
      list.child(entry);
      if (p.connectError) list.child(small(p.connectError,theme().blocked));
    } else list.child(
      button("host-to-" + p.host.key,
        row().flex_1().child(clip(hostName(p.host)))
          .child(small(v.hostChange?.target === p ? "Agent を検索中…" : v === p ? "✓" : "")),
        (c) => v.moveDraft(p, c)));
  }
  for (const entry of unregisteredHosts(v)) {
    list.child(button("hc-"+entry.core, row().flex_1().child(clip(entry.machine)).child(fill())
      .child(small(entry.reason+"　›")),()=>servers(true,entry)));
  }
  if (v.error) list.child(small(v.error,theme().blocked));
  const box=col().p(10).w_full().max_w(338)
    .h(Math.min(310, Math.max(142, v.height - 44)))
    .rounded(12).bg(theme().surface).shadow_lg().child(title("ホスト")).child(list);
  if (v.hostChange || typeof v.serverTicket==="object" && v.serverTicket)
    return box.child(button("host-cancel","キャンセル",()=>popup(v,""),"raised"));
  if (hostPinned(v)) return box.child(small("この内容は元のホストでのみ作成できます。"));
  return box.child(line())
    .child(button("host-add", "＋ ホストを追加", () => servers(true)))
    .child(button("host-manage", "ホストを管理", () => servers(false)));
}

export function runsOn(v) {
  return (v.width < 396 ? col(8) : row(8))
    .flex_none()
    .child(
      col(4)
        .flex_1()
        .child(small("ホスト"))
        .child(
          button(
            "host",
            row()
              .flex_1()
              .child(icon("host", 14))
              .child(clip(hostName(v.host)))
              .child(small("⌄")),
            (c) => {
              popup(v,"host");
              if (!hostPinned(v)) refreshMachines(v.fleet,c);
            },
            "raised",
          )
            .h(36)
            .border_1()
            .border_color(theme().border),
        ),
    )
    .child(col(4).flex_1().child(small("Agent")).child(modelPicker(v, "model")));
}

export function editorPopup(v) {
  if (v.popup === "looks") return looks(v);
  if (v.popup === "project-path") return projectPath(v);
  if (v.popup === "project-admission") return admissionDialog(v,()=>popup(v,""));
  if (v.popup === "host") return hostPicker(v);
}

export function templateParts(v, panel) {
  const parts = v.templateParts;
  const bar = row(3).flex_wrap().flex_none();
  const choose = (kind) => () => {
    v.partKind = v.partKind === kind ? "" : kind;
  };
  if (parts?.skills.length)
    bar.child(
      button(
        "pick-skills",
        "スキル " + v.keptSkills.length + "/" + parts.skills.length,
        choose("skills"),
        v.partKind === "skills" ? "selected" : "raised",
      ),
    );
  if (parts?.jobs.length)
    bar.child(
      button(
        "pick-jobs",
        "オートメーション " + parts.jobs.length,
        choose("jobs"),
        v.partKind === "jobs" ? "selected" : "raised",
      ),
    );
  panel.child(
    bar.child(
      button("unseed", "役割だけを使う", () => {
        v.template = null;
        v.keptSkills = v.templateParts = null;
      }),
    ),
  );
  if (parts?.apps?.length) panel.child(small("初回に接続先を確認　" + parts.apps.join(" · ")));
  for (const event of parts?.events || []) panel.child(small("初回に相談　" + event.trigger));
  if (v.partKind === "skills") {
    const list = settingBox().p(6);
    for (const name of parts.skills) {
      const kept = v.keptSkills.includes(name);
      list.child(
        button("skill-" + name, (kept ? "☑  " : "☐  ") + name, () => {
          v.keptSkills = kept ? v.keptSkills.filter((x) => x !== name) : [...v.keptSkills, name];
        }),
      );
    }
    panel.child(list);
  } else if (v.partKind === "jobs") {
    for (const job of parts.jobs)
      panel.child(
        settingBox()
          .gap(4)
          .p(10)
          .child(clip("オフ　" + job.at).font_semibold())
          .child(small(job.prompt)),
      );
  }
}
