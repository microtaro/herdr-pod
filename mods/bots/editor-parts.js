import { prepareProject, projectChoices } from "./projects.js";
import { Popup } from "gpui-base";
import { changeControl } from "./setting-changes.js";
import { div } from "gpui-kit";
import { spaces, appHome, pickFiles, pickFolder, openOverlay } from "herdr";
import { hostPath, hostName } from "./host.js";
import { outfits } from "./outfits.js";
import { templates } from "./catalog.js";
import { colors, faces } from "./model.js";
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
  if (key === "repositories" || key === "task") prepareProject(v);
  v.editorPage = key;
  v.popup = "";
  v.openModels = null;
  v.soulEdit = v.memoryHistory = v.memoryEdit = false;
  if (key) v.pageScroll.scroll_to_item(0);
  v.editorFocus.focus();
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
  const q = v.inputs.template.value().trim().toLowerCase();
  const list = scroll("templates").gap(4);
  const matches = templates.filter(
    (x) =>
      (!v.category || x.category === v.category) && (x.name + x.category + x.line).toLowerCase().includes(q),
  );
  const selected = matches.find((x) => x.id === v.browsing) || matches[0];
  const use = (x, cx) => {
    if (v.busy) return;
    v.creationEntry = "";
    v.templateParts = null;
    v.keptSkills = null;
    v.partKind = "";
    v.inputs.name.set_value(x.name);
    const draftRole = [x.line, x.watches, x.does, x.reports].filter(Boolean).join("\n");
    v.inputs.role.set_value(draftRole);
    v.template = v.browsing = x.id;
    v.face = x.face;
    v.portrait = v.emoji = "";
    v.mode = "new";
    page(v);
    v.request(cx, "template.parts", { id: x.id }, (parts) => {
      if (v.mode !== "new" || v.template !== x.id) return;
      if (parts.role && v.inputs.role.value() === draftRole) v.inputs.role.set_value(parts.role);
      v.templateParts = parts;
      v.keptSkills = parts.skills.slice();
    });
  };
  let group = "";
  for (const x of matches) {
    if (group !== x.category) {
      group = x.category;
      list.child(small(group).pt(8).flex_none().font_semibold());
    }
    list.child(
      row(3)
        .flex_none()
        .rounded(8)
        .bg(x === selected ? theme().selected : theme().surface)
        .child(
          button(
            "tpl-" + x.id,
            row(8)
              .flex_1()
              .child(avatar({ face: x.face, color: colors[0] }, 32))
              .child(col(3).flex_1().child(clip(x.name).font_semibold()).child(small(x.line).truncate())),
            () => {
              v.browsing = x.id;
            },
          )
            .flex_1()
            .min_w(0),
        )
        .child(button("use-tpl-" + x.id, "使用", (cx) => use(x, cx), "raised")),
    );
  }
  if (!matches.length) list.child(small("一致するテンプレートがありません。"));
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
            }),
          ),
        ),
    );
  left.child(list);
  const split = v.width >= 620;
  const body = (split ? row(0).items_stretch() : col(0)).flex_1().min_h(0).child(left);
  if (selected) {
    const x = selected;
    body.child(
      col()
        .flex_1()
        .p(14)
        .bg(theme().background)
        .child(
          scroll("detail-" + x.id)
            .child(
              row(10)
                .flex_none()
                .child(avatar({ face: x.face, color: colors[0] }, 43))
                .child(col(3).flex_1().child(title(x.name)).child(small(x.category))),
            )
            .child(div().child(x.line))
            .child(line())
            .child(small("確認すること"))
            .child(div().child(x.watches))
            .child(small("最初にすること"))
            .child(div().child(x.does))
            .child(small("報告"))
            .child(div().child(x.reports)),
        )
        .child(button("use-template", "テンプレートを使う…", (cx) => use(x, cx), "primary").justify_center()),
    );
  }
  return col(0)
    .size_full()
    .child(
      row()
        .p(12)
        .flex_none()
        .child(title("ボットテンプレート"))
        .child(fill())
        .child(button("blank", "＋ 空のボット", () => v.edit(null)))
        .child(
          button("back", "×", () => {
            if (v.creationEntry === "templates") return v.dismiss();
            v.mode = "new";
            page(v);
          }),
        ),
    )
    .child(line())
    .child(body);
}

function looks(v) {
  const t = theme(),
    custom = !!(v.portrait || v.emoji);
  const mascot = () => {
    v.emoji = v.portrait = "";
  };
  const pick = (face) => {
    mascot();
    v.face = face;
  };
  const at = (n) => faces[(Math.max(0, faces.indexOf(v.face)) + n + faces.length) % faces.length];
  const card = col(7)
    .p(10)
    .rounded(12)
    .border_1()
    .border_color(t.border)
    .bg(t.surface)
    .shadow_lg()
    .w_full()
    .max_w(336)
    .max_h(Math.max(185, v.height - 48));
  const content = col(7)
    .flex_none()
    .id("appearance-choices")
    .max_h(Math.max(105, v.height - 118))
    .overflow_y_scrollbar();
  const switchTo = (n) =>
    button("face-" + n, avatar({ face: at(n), color: v.color, outfit: v.outfit }, 44), () => pick(at(n)))
      .opacity(0.6)
      .p(2);
  content
    .child(
      row(2)
        .justify_center()
        .flex_none()
        .child(button("previous", "‹", () => pick(at(-1))))
        .child(switchTo(-1))
        .child(
          button("outfit", avatar(v, v.width < 365 ? 72 : 100), () => {
            v.outfitOpen = !v.outfitOpen;
          })
            .p(3)
            .tooltip("衣装を変更"),
        )
        .child(switchTo(1))
        .child(button("next", "›", () => pick(at(1)))),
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
              () => {
                pick(face);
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
              () => {
                mascot();
                v.outfit = outfit;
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
          button("color-" + c, div().size(17).rounded(9).bg(c), () => {
            mascot();
            v.color = c;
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
          button("apply-color", "適用", () => {
            const color = v.inputs.hex.value().trim();
            if (/^#[0-9a-f]{6}$/i.test(color)) {
              mascot();
              v.color = color;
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
          button("portrait", "アップロード", (cx) =>
            cx.spawn(async (c) => {
              try {
                if (v.host.machine) throw Error("別のマシンでは付属の画像を選んでください。");
                const [path] = (await pickFiles({ prompt: "画像を選択" })) || [];
                if (path)
                  v.request(c, "portrait", { home: appHome(), path: hostPath(path, v.host) }, (r) => {
                    v.portrait = r.portrait;
                    v.emoji = "";
                  });
              } catch (e) {
                v.error = String(e);
                c.notify();
              }
            }),
          ),
        )
        .child(fill())
        .child(button("close-looks", "完了", () => popup(v, ""), "raised")),
    );
}

function selectProject(v, folder, cx) {
  const input = v.inputs.project;
  popup(v, "");
  if (folder === input.value()) return;
  v.delegate = false;
  input.set_value(folder);
  if (v.mode === "edit") changeControl(v, cx, { projectId: folder || null });
}

function projectPicker(v) {
  const i = v.inputs,
    q = i.projectSearch.value().trim().toLowerCase();
  const width = Math.min(v.width - 30, 347);
  const list = col(1)
    .id("available-spaces")
    .max_h(Math.max(72, Math.min(235, v.height - 260)))
    .overflow_y_scrollbar();
  const choices = projectChoices(v);
  const picked = i.project.value();
  if (picked && !choices.some((s) => s.folder === picked))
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
    if (!(s.name + " " + s.folder).toLowerCase().includes(q)) continue;
    hits++;
    add(s.id, s.name, s.folder);
  }
  if (!hits)
    list.child(
      small(
        !choices.length ? "この実行先にプロジェクトがありません。" : "該当するプロジェクトがありません。",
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
  if (v.mode === "new" || v.editorPage === "skills" || choices.length > 6) box.child(field(i.projectSearch));
  box.child(list).child(line());
  if (!v.host.machine)
    box.child(
      button("add-project", "＋ プロジェクトにリンク…", (cx) => {
        const profile = v.profile,
          mode = v.mode;
        popup(v, "");
        cx.spawn(async (c) => {
          try {
            const selected = await pickFolder({ prompt: "プロジェクトのフォルダーを選択" });
            if (selected && v.mode === mode && v.profile === profile)
              selectProject(v, hostPath(selected, v.host), c);
          } catch (e) {
            v.error = String(e);
          }
          c.notify();
        });
      }),
    );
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

export function projectButton(v) {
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
  if (v.popup === "project") picker.content(projectPicker(v));
  return picker;
}

function hostPicker(v) {
  const servers = (addServer) => {
    popup(v, "");
    openOverlay({
      kind: "dialog", mod: "bots", width: 760, height: 620,
      props: { section: "servers", addServer },
    });
  };
  const list = scroll("host-list").gap(2);
  for (const p of v.fleet.panels) {
    const why = p.offline
      ? "切断中"
      : !p.ready
        ? "接続中"
        : p.data.features?.bots === false
          ? "Bots はオフ"
          : "";
    if (why) list.child(small(hostName(p.host) + "　" + why).p(8));
    else
      list.child(
        button(
          "host-to-" + p.host.key,
          row()
            .flex_1()
            .child(clip(hostName(p.host)))
            .child(small(v === p ? "✓" : "")),
          (c) => v.moveDraft(p, c),
        ),
      );
  }
  return col()
    .p(10)
    .w_full()
    .max_w(338)
    .h(Math.min(266, Math.max(142, v.height - 44)))
    .rounded(12)
    .bg(theme().surface)
    .shadow_lg()
    .child(title("ホスト"))
    .child(list)
    .child(line())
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
            () => popup(v, "host"),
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
