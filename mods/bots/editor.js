import { openConnectors } from "./connectors.js";
import { hostPath, hostName } from "./host.js";
import { div } from "gpui-kit";
import { toolSettings } from "./tools.js";
import { spaces, appHome, pickFiles } from "herdr";
import { outfits } from "./outfits.js";
import { templates } from "./catalog.js";
import { modelPicker } from "./model-picker.js";
import { colors, faces, dateTime } from "./model.js";
import {
  col,
  row,
  fill,
  title,
  small,
  clip,
  button,
  field,
  form,
  line,
  scroll,
  avatar,
  card,
  theme,
} from "./ui.js";

function templateList(v) {
  const q = v.inputs.template.value().trim().toLowerCase();
  const list = scroll("templates").gap(5).p(15);
  let group = "";
  for (const x of templates) {
    if (!(x.name + x.category + x.line).toLowerCase().includes(q)) continue;
    if (group !== x.category) {
      group = x.category;
      list.child(small(group).pt(10).font_semibold());
    }
    list.child(
      button(
        "tpl-" + x.id,
        row(10)
          .flex_1()
          .child(avatar({ face: x.face, color: colors[0] }, 38))
          .child(col(4).flex_1().child(div().font_semibold().child(x.name)).child(small(x.line))),
        () => {
          v.inputs.name.set_value(x.name);
          v.inputs.role.set_value([x.line, x.watches, x.does, x.reports].filter(Boolean).join("\n"));
          v.template = x.id;
          v.face = x.face;
          v.mode = "new";
        },
      ),
    );
  }
  return col()
    .w_full()
    .h_full()
    .child(
      row()
        .p(12)
        .child(title("ボットテンプレート"))
        .child(fill())
        .child(
          button("back", "戻る", () => {
            v.mode = "new";
          }),
        ),
    )
    .child(col().px(15).child(field(v.inputs.template)))
    .child(list);
}

function looks(v) {
  const custom = !!(v.portrait || v.emoji);
  const mark = (b, selected) =>
    b.border_1().border_color(selected && !custom ? theme().accent : theme().background);
  function mascot() {
    v.emoji = "";
    v.portrait = "";
  }
  return col(5).flex_none().bg(theme().background).p(8).rounded(9)
    .child(
      row().child(title("ボットの絵")).child(fill()).child(
      button(
        "portrait",
        "画像ファイルを選択",
        (cx) =>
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
        "raised",
      )).child(button("close-looks", "完了", () => { v.looks = false; }, "raised")),
    )
    .child(small("背景色"))
    .child(
      row(4)
        .flex_wrap()
        .children(
          colors.map((c) =>
            mark(button(
              "color-" + c,
              div().size(19).rounded(10).bg(c),
              () => {
                mascot();
                v.color = c;
              },
              v.color === c ? "selected" : "quiet",
            ).px(6), v.color === c),
          ),
        ),
    )
    .child(small("キャラクター"))
    .child(
      row(3)
        .flex_wrap()
        .children(
          faces.map((f) =>
            mark(button(
              "face-" + f,
              avatar({ face: f, color: v.color, outfit: v.outfit }, 33),
              () => {
                mascot();
                v.face = f;
              },
              v.face === f ? "selected" : "quiet",
            ).px(5), v.face === f),
          ),
        ),
    )
    .child(small("衣装"))
    .child(
      row(3)
        .flex_wrap()
        .children(
          ["", ...Object.keys(outfits)].map((outfit) =>
            mark(button(
              "wear-" + outfit,
              avatar({ face: v.face, color: v.color, outfit }, 39),
              () => {
                mascot();
                v.outfit = outfit;
              },
              v.outfit === outfit ? "selected" : "quiet",
            ).px(5), v.outfit === outfit),
          ),
        ),
    );
}

export function editor(v) {
  const i = v.inputs,
    isNew = v.mode === "new";
  const t = theme();
  const shell = col().flex_1().items_center().justify_center().p(12).bg("#00000052");
  const box = col(0)
    .w_full()
    .max_w(480)
    .shadow_lg()
    .track_focus(v.editorFocus)
    .on_key_down((event, cx) => {
      if (event.keystroke === "escape") {
        v.dismiss();
        cx.stop_propagation();
        cx.notify();
      }
      if (["cmd-enter", "ctrl-enter"].includes(event.keystroke) && ["edit", "new"].includes(v.mode)) {
        cx.stop_propagation();
        v.commit(cx);
      }
    })
    .max_h(Math.max(220, v.height - 30))
    .bg(t.surface)
    .rounded(14)
    .overflow_hidden()
    .border_1()
    .border_color(t.border);
  if (v.mode === "templates") return shell.child(box.h_full().child(templateList(v)));
  const panel = scroll("bot-settings").track_scroll(v.settingsScroll).gap(9).p(18);
  panel
    .child(
      row()
        .child(title(isNew ? "新規ボット" : "ボット設定"))
        .child(fill())
        .child(button("dismiss", "✕", () => v.dismiss())),
    )
    .child(
      row(10)
        .child(
          button("face", col(3).items_center().child(avatar(v, 60))
            .child(small(v.looks ? "閉じる ▲" : "絵を変更 ▼", t.foreground)), () => {
            v.openModels = null;
            v.looks = !v.looks;
          }, "raised").tooltip("絵・背景色・衣装を選択"),
        )
        .child(col(4).flex_1()
          .child(field(i.name).border_color(t.surface).text_size(20).font_semibold())
          .when(isNew, (e) => e.child(small("作成後はホーム右上の「連携」から設定できます。")))),
    );
  if (!isNew && v.profile)
    panel.child(button("connectors", row().flex_1().child(clip("連携")).child(small("接続先の追加・管理  ›")),
      (c) => openConnectors(v, c, v.profile.id), "raised"));
  if (v.looks) panel.child(looks(v));
  panel.child(field(i.role, 5)).child(
    col(6)
      .flex_none()
      .child(
        row(8)
          .child(small("ホスト"))
          .child(badgeHost(v))
          .child(fill())
          .child(
            button("all-agents", v.showAllAgents ? "利用できるものだけ" : "全 Agent を表示", () => {
              v.showAllAgents = !v.showAllAgents;
            }),
          ),
      )
      .child(
        row(3)
          .flex_wrap()
          .children(
            v.providers(v.agent).map((a) => {
              const opt = v.agentOptions?.find((o) => o.agent === a);
              const label = (v.agent === a ? "✓ " : "") +
                ({ codex: "Codex", claude: "Claude Code", agy: "agy" }[a] || a);
              return button(
                "agent-" + a,
                opt && !opt.installed ? small(label + "  未検出") : label,
                () => {
                  v.chooseDefault = false;
                  if (v.agent !== a) {
                    i.model.set_value("");
                    v.openModels = null;
                    v.effort = "";
                  }
                  v.agent = a;
                },
                v.agent === a ? "selected" : "raised",
              ).tooltip(opt?.path || opt?.command || a);
            }),
          ),
      ),
  );
  // Direct children above the picker: header, name, optional connectors, role, agent.
  panel.child(modelPicker(v, "model", v.agent, "", () =>
    v.settingsScroll.scroll_to_item(isNew ? 4 : 5)));
  panel.child(
    button("more", v.more ? "設定を折りたたむ" : "＋ プロジェクトにリンク・詳細設定", () => {
      v.more = !v.more;
    }),
  );
  if (v.template)
    panel
      .child(small("付属スキルと予定があれば追加します。予定はオフで、外部サービスには接続しません。"))
      .child(
        button("unseed", "役割だけを使う", () => {
          v.template = null;
        }),
      );
  if (isNew && v.more) {
    panel.child(
      button("import", v.importing ? "取り込みを閉じる" : "別のボットから取り込む", () => {
        v.importing = !v.importing;
        v.more = true;
      }),
    );
    if (v.importing) {
      panel.child(
        button("find-profiles", "OpenClaw・Hermes・OpenBot を探す", (cx) =>
          v.request(cx, "import.sources", {}, (r) => {
            v.sources = r.sources;
          }),
        ),
      );
      if (v.sources?.length === 0) panel.child(small("候補がありません。下にパスを指定できます。"));
      for (const src of v.sources || []) {
        panel.child(
          button(
            "source-" + src.path,
            src.app + "   " + src.name + (src.imported?.length ? " ・取込済み" : ""),
            () => {
              i.source.set_value(src.path);
              if (!i.name.value().trim()) i.name.set_value(src.name);
            },
            i.source.value() === src.path ? "selected" : "quiet",
          ),
        );
      }
      panel
        .child(
          small(
            "ホーム、展開したパッケージ、または .tar.gz のパスを入力し、取り込む内容を確認してください。",
          ),
        )
        .child(field(i.source))
        .child(
          button(
            "read-profile",
            "役割と記憶の下書きを置き換える",
            (cx) =>
              v.request(cx, "bots.share.review", { folder: hostPath(i.source.value(), v.host), shared: true }, (r) => {
                v.importFolder = hostPath(i.source.value(), v.host);
                v.importHash = r.importHash;
                v.parts = r.package ? r : null;
                v.includeParts = false;
                if (r.package) {
                  i.name.set_value(r.name);
                  const hint = r.agentHint === "antigravity" ? "agy" : r.agentHint;
                  if (v.agentOptions?.some((a) => a.agent === hint && a.installed)) {
                    v.chooseDefault = false;
                    if (v.agent !== hint) i.model.set_value("");
                    v.openModels = null;
                    v.agent = hint;
                  }
                  v.face = r.face || "A1";
                  v.color = r.color || colors[0];
                  v.outfit = r.outfit || "";
                  v.portrait = "";
                  v.template = null;
                  v.greet = false;
                }
                if (r.role !== undefined) i.role.set_value(r.role);
                if (r.memory !== undefined) i.memory.set_value(r.memory);
                v.importing = false;
                v.sources = null;
              }),
            "raised",
          ),
        );
    }
  }
  if (isNew && v.parts) {
    const parts = v.parts;
    for (const omitted of parts.notIncluded || []) panel.child(small("除外　" + omitted));
    if (parts.setupNote) panel.child(small("配布元の説明")).child(div().child(parts.setupNote));
    if (parts.avatarPng) panel.child(small("付属ファイルにアイコン画像があります。"));
    if (parts.avatarPng || Object.keys(parts.contents).length || parts.jobs.length) {
      const box = card().child(title("付属ファイルと予定の確認"));
      for (const [path, body] of Object.entries(parts.contents))
        box.child(small(path)).child(div().child(previewFile(body)));
      for (const job of parts.jobs)
        box.child(small(job.title + "　" + job.at)).child(div().child(job.prompt));
      panel.child(
        box.child(
          button(
            "include-parts",
            (v.includeParts ? "☑ " : "☐ ") + "この内容も取り込む。予定はオフで追加",
            () => {
              v.includeParts = !v.includeParts;
            },
            "raised",
          ),
        ),
      );
    }
  }
  if (isNew && v.more)
    panel.child(
      button("greet", (v.greet ? "☑ " : "☐ ") + "作成したらボットと役割を相談する", () => {
        v.greet = !v.greet;
      }),
    );
  if (v.more) {
    const choice = v.agentOptions?.find((a) => a.agent === v.agent);
    if (choice)
      panel.child(small(choice.installed ? "検出　" + choice.path : "実行環境の PATH に見つかりません。"));
    panel.child(form("プロジェクト", i.project));
    for (const s of spaces().filter((s) => v.matchesSpace(s) && s.folder))
      panel.child(
        button("link-" + s.id, clip(s.name + "  ·  " + s.folder), () => i.project.set_value(s.folder)),
      );
    panel
      .child(
        button(
          "delegate",
          v.delegate ? "☑ リンク先で Worker の自動起動を許可" : "☐ Worker の提案ごとに確認",
          () => {
            v.delegate = !v.delegate;
          },
          "raised",
        ),
      )
      .child(small("自動起動を許可すると、ボットが専用のブランチと worktree を作り、作業を依頼できます。"));
    panel
      .child(form("フォルダー", i.folder))
      .child(form("メモリー", i.memory, 5));
    function options(key, name, choices) {
      panel.child(small(name)).child(
        row(3)
          .flex_wrap()
          .children(
            choices.map(([id, label]) =>
              button(
                key + "-" + id,
                label,
                () => {
                  v[key] = id;
                },
                v[key] === id ? "selected" : "quiet",
              ),
            ),
          ),
      );
    }
    panel.child(form("接続を保持する時間（分）　0 で無期限", i.idle));
    if (["codex", "claude"].includes(v.agent)) {
      options("effort", "推論量", [
        ["", "既定"],
        ["low", "低"],
        ["medium", "中"],
        ["high", "高"],
        ["xhigh", "特に高い"],
        ...(v.agent === "claude" ? [["max", "最大"]] : []),
      ]);
    }
    if (choice?.readOnly !== false) {
      options("permission", "権限", [
        ["standard", "通常"],
        ...(v.agent === "codex" ? [["ask", "未信頼のコマンドを確認"]] : []),
        ["read", v.agent === "claude" ? "ツールなし" : "読み取り専用"],
      ]);
    }
    if (v.agent === "codex")
      options("follow", "実行中の追記", [
        ["queue", "次の順番に入れる"],
        ["steer", "実行中に伝える"],
      ]);
    if (isNew) {
      panel.child(small("ボット作成後に設定画面で MCP サーバーを追加・診断できます。"));
    } else if (v.profile) toolSettings(v, panel, v.profile);
    if (v.data.folders?.length)
      panel.child(
        row()
          .flex_wrap()
          .children(
            v.data.folders.map((f) => button("folder-" + f, f, () => i.folder.set_value(f), "raised")),
          ),
      );
    if (!isNew && v.profile) {
      panel
        .child(small(v.profile.home))
        .child(small("スキル  ·  " + (v.profile.skills.join("、") || "なし")));
      const profile = v.profile;
      panel
        .child(
          button(
            "host-mcp",
            (v.hostMcp ? "☑ " : "☐ ") + "Bots 共通の MCP サーバーも使う",
            () => {
              v.hostMcp = !v.hostMcp;
            },
            "raised",
          ),
        )
        .child(
          small(
            "共通設定　" +
              (profile.sharedNames?.join("、") || "なし") +
              "　変更は保存後の次の応答から反映されます。",
          ),
        );
      sharing(v, panel, profile);
      if (v.savedFolder)
        panel
          .when(!!v.archive, (el) =>
            el
              .child(small(v.archive))
              .child(
                button("copy-archive", "圧縮ファイルのパスをコピー", (cx) =>
                  cx.write_to_clipboard(v.archive),
                ),
              ),
          )
          .when(!!v.archiveWarning, (el) =>
            el.child(small("フォルダーのみ保存しました　" + v.archiveWarning)),
          )
          .child(small(v.savedFolder))
          .child(button("copy-export", "保存先をコピー", (cx) => cx.write_to_clipboard(v.savedFolder)));
      function refresh(cx) {
        v.request(cx, "skills", { bot: profile.id }, (p) => {
          v.skills = p.skills;
        });
      }
      panel.child(button("project-skills", "プロジェクトのスキルを選択", refresh));
      if (v.skills) {
        panel.child(
          small("リンク先の変更は次回の起動時に反映されます。信頼できる内容だけを選択してください。"),
        );
        if (!v.skills.length) panel.child(small("リンクできるスキルがありません。"));
        for (const entry of v.skills)
          panel.child(
            button(
              "skill-" + entry.name,
              clip((entry.linked ? "リンクを解除　" : "リンクする　") + entry.name),
              (cx) => {
                v.confirm = {
                  message: entry.source + " のリンクを" + (entry.linked ? "解除" : "作成") + "しますか？",
                  save: (c) => {
                    v.request(
                      c,
                      "skill.link",
                      {
                        bot: profile.id,
                        revision: profile.revision,
                        link: !entry.linked,
                        name: entry.name,
                        source: entry.source,
                      },
                      (r) => {
                        profile.revision++;
                        v.skills = r.skills;
                        profile.skills = entry.linked
                          ? profile.skills.filter((n) => n !== entry.name)
                          : profile.skills.concat(entry.name);
                      },
                    );
                  },
                };
              },
              "raised",
            ).tooltip(entry.source),
          );
      }
      for (const h of v.profile.history) {
        panel.child(
          button("rev-" + h.id, h.file + "  " + dateTime(h.created) + " を下書きに戻す", (cx) =>
            v.request(cx, "history", { bot: v.profile.id, id: h.id }, (r) => {
              i[h.file === "SOUL.md" ? "role" : "memory"].set_value(r.body);
            }),
          ),
        );
      }
    }
  }
  const footer = row().px(15).py(12);
  if (isNew)
    footer.child(
      button("import-toggle", "取り込む", () => {
        v.more = true;
        v.importing = true;
      }),
    );
  footer.child(fill());
  if (isNew)
    footer.child(
      button("templates", "▦  テンプレート", () => {
        v.mode = "templates";
      }),
    );
  footer.child(button("save", v.busy ? "保存中…" : isNew ? "作成" : "保存", (cx) => v.commit(cx), "primary"));
  const wanted =
    v.more || v.looks || v.openModels || v.template || v.showAllAgents || v.importing || v.parts ? v.height - 30 : 548;
  return shell.child(
    box
      .h(Math.max(220, Math.min(v.height - 30, wanted)))
      .child(panel)
      .child(line())
      .child(footer),
  );
}

const badgeHost = (v) => row().h(32).px(9).bg(theme().raised).rounded(7).child(hostName(v.host));
function previewFile(body) {
  if (typeof body === "string") return body;
  return (body.executable ? "実行可能ファイル　" : "") + (body.text ?? "バイナリ " + body.bytes + " バイト");
}

function sharing(v, panel, profile) {
  const draft = v.shareDraft;
  const fields = v.inputs;
  const choices = draft?.choices || [];
  function selection(keys) {
    const chosen = choices.filter((opt) => keys.includes(opt.key));
    return {
      skills: chosen.filter((s) => s.kind === "skill").map((s) => s.name),
      memory: chosen.filter((s) => s.kind === "memory").map((s) => s.name),
      schedules: chosen.filter((s) => s.kind === "job").map((s) => s.automationId),
      outsideSkills: chosen.filter((s) => s.optInKey).map((s) => ({ name: s.name, key: s.optInKey })),
    };
  }
  function prepare(cx, keys, last = false) {
    v.request(
      cx,
      "bots.share.prepare",
      {
        home: appHome(),
        botId: profile.id,
        skillsSession: v.shareSession,
        reuseSkills: !!draft,
        localOnly: true,
        purpose: fields.sharePurpose.value(),
        setupNote: fields.shareNote.value(),
        ...(keys ? selection(keys) : {}),
        last,
      },
      (out) => {
        v.shareDraft = out;
        v.shareView = null;
        v.savedFolder = "";
        fields.sharePurpose.set_value(out.manifest.purpose);
        fields.shareNote.set_value(out.manifest.setupNote || "");
      },
    );
  }
  if (!draft) {
    panel.child(button("share", "保存済みのボットを書き出す", (cx) => prepare(cx, null)));
    return;
  }
  const d = draft,
    review = d.candidate,
    m = d.manifest;
  const box = card()
    .gap(7)
    .child(title(m.name + "　" + m.agentHint))
    .child(small("保存する資料を選び、内容を確認してください。外部への送信はありません。"))
    .child(field(fields.sharePurpose))
    .child(field(fields.shareNote, 2))
    .child(
      row()
        .flex_wrap()
        .child(button("share-refresh", "説明を反映", (cx) => prepare(cx, d.include)))
        .child(button("share-last", "前回の選択", (cx) => prepare(cx, null, true))),
    )
    .child(small("役割　SOUL.md"))
    .child(div().child(d.role || "役割なし"));
  for (const opt of choices) {
    const on = d.include.includes(opt.key);
    const kind = { job: "予定", memory: "資料", skill: "スキル" }[opt.kind];
    const part = opt.kind === "job" ? "schedule:" + opt.automationId : opt.kind + ":" + opt.name;
    box.child(
      row()
        .flex_wrap()
        .child(
          button(
            "export-" + opt.key,
            (on ? "☑ " : "☐ ") + kind + "　" + opt.name,
            (cx) => prepare(cx, on ? d.include.filter((x) => x !== opt.key) : d.include.concat(opt.key)),
            on ? "selected" : "quiet",
          ),
        )
        .child(
          button("preview-" + opt.key, "内容", (cx) =>
            v.request(
              cx,
              "bots.share.view",
              { botId: profile.id, candidateId: d.candidateId, part },
              (out) => {
                v.shareView = { part, files: out.files };
              },
            ),
          ),
        ),
    );
    if (opt.optInFrom) box.child(small("ホーム外のスキル　" + opt.optInFrom, theme().blocked));
    if (v.shareView?.part === part) {
      for (const file of v.shareView.files)
        box.child(small(file.path)).child(div().child(file.text ?? "対象外"));
      if (!v.shareView.files.length) box.child(small("パッケージに含められる文書がありません。"));
      box.child(
        button("close-part", "内容を閉じる", () => {
          v.shareView = null;
        }),
      );
    }
  }
  box
    .child(line())
    .child(small("保存対象　" + review.fileCount + " ファイル　" + review.totalBytes + " バイト"));
  for (const f of review.files) box.child(small(f.path + "　" + f.size + " B"));
  for (const entry of m.schedules)
    box.child(small(entry.name + "　" + entry.rrule)).child(div().child(entry.prompt));
  for (const entry of review.leftOut) box.child(small("除外　" + entry.name + "　" + entry.why));
  for (const entry of review.notIncluded) box.child(small("除外　" + entry));
  for (const file of review.rewritten) box.child(small("書き出し用に整形　" + file));
  const risks = {
    secret: "秘密情報の可能性",
    sudo: "管理者権限",
    "sends-file": "ファイルの送信",
    "pipe-to-shell": "コマンドの実行",
    runnable: "実行可能ファイル",
  };
  for (const f of review.flags)
    box.child(
      small(
        (risks[f.kind] || f.kind) + "　" + f.where + (f.line ? "　" + f.line + "行目" : ""),
        theme().blocked,
      ),
    );
  if (review.blocked)
    box.child(small("秘密情報の可能性がある行を確認し、除外してから再表示してください。", theme().blocked));
  else
    box.child(
      button(
        "export",
        "確認した内容を " + hostName(v.host) + " に保存",
        (cx) => {
          if (fields.sharePurpose.value() !== m.purpose || fields.shareNote.value() !== (m.setupNote || "")) {
            v.error = "説明を反映してから保存してください";
            return;
          }
          v.request(
            cx,
            "share.export",
            {
              bot: profile.id,
              home: appHome(),
              candidateId: d.candidateId,
              check: d.check,
              include: d.include,
              purpose: m.purpose,
              setupNote: m.setupNote,
              outsideSkills: selection(d.include).outsideSkills,
            },
            (r) => {
              v.savedFolder = r.folder;
              v.archive = r.archive;
              v.archiveWarning = r.archiveWarning;
              v.shareDraft = null;
            },
          );
        },
        "raised",
      ),
    );
  panel.child(
    box.child(
      button("hide-export", "閉じる", () => {
        v.shareDraft = null;
      }),
    ),
  );
}
