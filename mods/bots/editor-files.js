import { div } from "gpui-kit";
import { appHome, pickFiles, pickFolder } from "herdr";
import { openLan } from "./lan.js";
import { hostName, hostPath } from "./host.js";
import { colors } from "./model.js";
import { page, projectButton } from "./editor-parts.js";
import { col, row, title, small, button, card, field, clip, line, theme } from "./ui.js";

export function importFields(v, panel) {
  const i = v.inputs;
  const sharedFile = v.editorPage === "package";
  if (!sharedFile) {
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
    const message =
      "移行用の新しいフォルダーに、役割を SOUL.md、引き継ぐ記憶を MEMORY.md として UTF-8 で保存し、場所を教えてください。秘密情報、認証情報、個人情報を除き、元のファイルは変更せず、外部送信もしないでください。";
    panel.child(small("① 移行元のボットにこのメッセージを渡してください。")).child(
      row(6)
        .flex_none()
        .child(
          button(
            "transfer-copy",
            v.transferCopied ? "コピー済み" : "メッセージをコピー",
            (cx) => {
              cx.write_to_clipboard(message);
              v.transferCopied = true;
            },
            "raised",
          ),
        )
        .child(
          button("transfer-preview", (v.transferPreview ? "⌄" : "›") + " プレビュー", () => {
            v.transferPreview = !v.transferPreview;
          }),
        ),
    );
    if (v.transferPreview) panel.child(small(message));
    panel.child(small("② 作成されたフォルダーを指定してください。"));
    if (!v.host.machine)
      panel.child(
        button(
          "choose-profile",
          "フォルダーを選択…",
          (cx) => {
            const input = i.source;
            cx.spawn(async (c) => {
              try {
                const path = await pickFolder({ prompt: "取り込み元のフォルダーを選択" });
                if (path && v.mode === "new" && v.editorPage === "import" && v.inputs.source === input)
                  input.set_value(hostPath(path, v.host));
              } catch (e) {
                v.error = String(e);
              }
              c.notify();
            });
          },
          "raised",
        ),
      );
  } else {
    panel
      .child(title("共有ファイルを確認"))
      .child(small("Herdr Pod で書き出した .tar.gz または展開したフォルダーを指定してください。"));
    if (!v.host.machine)
      panel.child(
        button(
          "choose-package",
          "ファイルを選択…",
          (cx) =>
            cx.spawn(async (c) => {
              try {
                const [path] = (await pickFiles({ prompt: "共有ファイルを選択" })) || [];
                if (path && v.editorPage === "package") i.source.set_value(hostPath(path, v.host));
              } catch (e) {
                v.error = String(e);
              }
              c.notify();
            }),
          "raised",
        ),
      );
  }
  panel.child(field(i.source)).child(
    button(
      "read-profile",
      "内容を確認して下書きに取り込む",
      (cx) => {
        const source = i.source.value().trim();
        let folder;
        if (!source) {
          v.error = "取り込み元を指定してください。";
          return;
        }
        try {
          folder = hostPath(source, v.host);
        } catch (e) {
          v.error = String(e);
          return;
        }
        v.request(cx, "bots.share.review", { folder, shared: true }, (r) => {
          if (i.source.value().trim() !== source || v.mode !== "new") return;
          if (sharedFile && !r.package) {
            v.error = "このフォルダーは共有ファイルではありません。別のアプリから取り込んでください。";
            return;
          }
          v.importFolder = folder;
          v.importHash = r.importHash;
          v.parts = r.package ? r : null;
          v.includeParts = false;
          v.greet = false;
          if (!i.name.value().trim())
            i.name.set_value(r.name || folder.split(/[\\/]/).filter(Boolean).at(-1) || "");
          if (r.package) {
            const hint = r.agentHint === "antigravity" ? "agy" : r.agentHint;
            if (v.agentOptions?.some((a) => a.agent === hint && a.installed)) {
              v.chooseDefault = false;
              if (v.agent !== hint) {
                i.model.set_value("");
                v.effort = "";
              }
              v.chatDefault = false;
              v.openModels = null;
              v.agent = hint;
            }
            v.face = r.face || "A1";
            v.color = r.color || colors[0];
            v.outfit = r.outfit || "";
            v.portrait = "";
            v.template = null;
            v.emoji = "";
          }
          if (r.role !== undefined) i.role.set_value(r.role);
          if (r.memory !== undefined) i.memory.set_value(r.memory);
          v.importing = false;
          v.creationEntry = "";
          page(v);
          v.sources = null;
        });
      },
      "raised",
    ),
  );
}

export function importPreview(v, panel) {
  if (v.parts) {
    const parts = v.parts;
    panel.child(
      card()
        .child(clip("共有ファイル　" + parts.name).font_semibold())
        .child(small(parts.manifest?.purpose || parts.purpose || "内容を確認してから作成してください。"))
        .child(button("review-import", "別のファイルを確認", () => page(v, "package"))),
    );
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
}

export function shareFields(v, panel) {
  const profile = v.profile;
  if (v.host.primary)
    panel.child(
      card()
        .child(title("LAN の依頼"))
        .child(small("登録した相手と文章を交換します。依頼は自分で確認し、返信を選んで送れます。"))
        .child(button("shared-lan", "依頼を開く…", () => openLan(v, profile.id), "raised")),
    );
  sharing(v, panel, profile);
  if (v.savedFolder)
    panel
      .when(!!v.archive, (el) =>
        el
          .child(small(v.archive))
          .child(
            button("copy-archive", "圧縮ファイルのパスをコピー", (cx) => cx.write_to_clipboard(v.archive)),
          ),
      )
      .when(!!v.archiveWarning, (el) => el.child(small("フォルダーのみ保存しました　" + v.archiveWarning)))
      .child(small(v.savedFolder))
      .child(button("copy-export", "保存先をコピー", (cx) => cx.write_to_clipboard(v.savedFolder)));
}

export function skillFields(v, panel) {
  const profile = v.profile;
  panel.child(title("スキル")).child(small(profile.skills.length + " 件"));
  const list = card().child(clip(profile.name + " 自身のスキル").font_semibold());
  for (const name of profile.skills) list.child(small(name));
  if (!profile.skills.length) list.child(small("このボットにはまだスキルがありません。"));
  panel.child(list);
  if (!profile.project) {
    panel.child(projectButton(v));
    if (v.inputs.project.value())
      panel.child(small("プロジェクトを保存すると、リンクできるスキルを確認できます。"));
    return;
  }
  function refresh(cx) {
    v.request(cx, "skills", { bot: profile.id }, (p) => {
      v.skills = p.skills;
    });
  }
  panel.child(button("project-skills", "プロジェクトのスキルを選択", refresh));
  if (v.skills) {
    panel.child(small("リンク先の変更は次回の起動時に反映されます。信頼できる内容だけを選択してください。"));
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
}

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
