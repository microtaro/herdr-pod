import { discoverImports, profileOrigin, rememberSource, sameEditor, sourceName, spareName } from "./profile.js";
import { ChatDrafts, draftKey } from "./chat-draft.js";
import { div } from "gpui-kit";
import { appHome, pickFiles, pickFolder } from "herdr";
import { openLan } from "./lan.js";
import { hostName, hostPath } from "./host.js";
import { colors } from "./model.js";
import { skillSources } from "./projects.js";
import { page } from "./editor-parts.js";
import { col, row, title, small, button, card, field, clip, line, theme } from "./ui.js";

function droppedExport(v, paths, cx) {
  if (v.host.machine || !sameEditor(v)) {
    v.error = "この実行先にローカルのファイルを持ち込むことはできません。";
    return;
  }
  try {
    const unique = [...new Set([...v.importPaths, ...paths.map((path) => hostPath(path, v.host))])];
    if (unique.length > 51) throw Error("フォルダーのほかに追加できる資料は50件までです。");
    v.importPaths = unique;
    v.inputs.source.set_value(unique[0] || "");
    v.importSorting = null;
    if (unique.length < 2) return;
    const editor = v.editorOrigin;
    const origin = profileOrigin(v);
    if (!origin) return;
    v.importSorting = unique;
    cx.spawn(async (c) => {
      const current = () => sameEditor(v) && v.editorOrigin === editor && !v.importChoice &&
        v.importSorting === unique && v.editorPage === "import" && v.mode === "new";
      try {
        const sorted = await v.rpc.call("import.selection", { ...origin, path: unique[0], files: unique.slice(1) });
        if (current() && v.inputs.source.value() === unique[0]) {
          v.importPaths = [sorted.path, ...sorted.files];
          v.inputs.source.set_value(sorted.path);
        }
      } catch (e) { if (current()) v.error = String(e); }
      finally { if (v.importSorting === unique) v.importSorting = null; if (!v.closed) c.notify(); }
    });
  } catch (e) { v.error = String(e); }
}

export function prepareImport(v, cx) {
  if (!sameEditor(v) || v.busy || v.importSorting || v.pictureLoading || v.importAgain || v.editorPage !== "import") return;
  const choice = v.importChoice;
  const name = v.inputs.name.value().trim();
  if (!name || name.length > 64) {
    v.submitted = true;
    v.inputs.name.focus();
    cx.notify();
    return;
  }
  try {
    const reply = v.inputs.oldReply.value();
    if (reply.length > 200000) throw Error("返信は20万文字以内で入力してください。");
    if (choice) {
      if (!v.sources?.includes(choice)) throw Error("候補を選び直してください。");
      v.importFrom = { app: choice.app.toLowerCase(), path: choice.path, agent: choice.agent, name: choice.name };
    } else {
      const typed = v.inputs.source.value().trim();
      if (!typed) throw Error("取り込み元を指定してください。");
      const path = hostPath(typed, v.host);
      if (v.host.machine) throw Error("書き出したファイルは自分のコンピュータで取り込んでください。");
      const files = v.importPaths.filter((item) => item !== path);
      v.importFrom = { app: "export", path, name, files, ...(reply.trim() ? { reply } : {}) };
    }
    v.commit(cx);
  } catch (e) { v.error = String(e); }
  cx.notify();
}

function updateImport(v, cx, source, bot) {
  const origin = profileOrigin(v), editor = v.editorOrigin;
  if (!sameEditor(v) || !origin || !bot || v.busy) return;
  v.request(cx, "snapshot", { rail: true, ...origin }, (data, c) => {
    if (!sameEditor(v) || v.editorOrigin !== editor || v.importChoice !== source ||
      data.environmentId !== origin.expectedEnvironment || data.root !== origin.expectedRoot) return;
    const chat = data.chats.find((x) => x.bot === bot.id && x.kind === "home" && !x.closed);
    if (!chat || v.tabs) {
      v.error = "元のボットのホームを開いてください。";
      return;
    }
    const key = draftKey(v.host, data, chat);
    const draft = source.app + " の " + source.name + " から新しい内容を取り込んでください。";
    if (!key || v.drafts.storage.getItem(key) || (v.drafts.key === key &&
        (v.drafts.state.body || v.drafts.state.reply || v.drafts.state.files.length))) {
      v.error = "元のホームに下書きがあります。送信または取り消してからやり直してください。";
      return;
    }
    if (v.drafts.key === key) {
      v.drafts.edit(draft);
      v.inputs.message.set_value(draft);
    } else {
      const drafts = new ChatDrafts(v.drafts.storage);
      drafts.open(key);
      drafts.edit(draft);
    }
    v.select(c, chat.id);
  });
}

export function importFields(v, panel) {
  const i = v.inputs;
  const sharedFile = v.editorPage === "package";
  if (!sharedFile) {
    panel.child(button("find-profiles", v.loadingSources ? "取り込み元を検索中…" : "取り込み元を再検索",
      (c) => { if (!v.loadingSources) discoverImports(v, c); }));
    if (v.sourceError) panel.child(small("検索できませんでした。書き出した資料から取り込めます。" + v.sourceError));
    else if (v.sources?.length === 0) panel.child(small("OpenClaw、Hermes、OpenBot にボットが見つかりませんでした。"));
    const select = (src) => {
      if (v.importChoice === src || v.busy) return;
      const change = () => {
        v.importSorting = null;
        v.importPaths = [];
        v.inputs.oldReply.set_value("");
        v.typedImportName = false;
        v.importFrom = null;
        if (src) rememberSource(v, src);
        else {
          v.sourceName = "";
          v.inputs.source.set_value("");
          v.inputs.name.set_value("");
          v.importChoice = null;
          v.importAgain = false;
        }
      };
      if (i.name.value() !== v.sourceName || i.oldReply.value() || v.importPaths.length ||
          !v.importChoice && i.source.value()) v.confirm = {
        message: "入力した名前や取り込み元を破棄して切り替えますか？", yes: "破棄", save: change,
      };
      else change();
    };
    for (const [index, src] of (v.sources || []).entries()) {
      panel.child(button("source-" + index, clip(src.app + "　" + src.name + (src.imported?.length ? " ・取込済み" : "")),
        () => select(src), v.importChoice === src ? "selected" : "quiet").tooltip(src.path));
    }
    if (v.importChoice) {
      const src = v.importChoice;
      panel.child(small(src.path));
      if (v.importAgain) {
        const bot = v.data.bots.find((b) => b.id === src.imported[0].bot);
        if (bot) panel.child(button("update-import", "更新の下書きをホームで開く",
          (c) => updateImport(v, c, src, bot), "primary"));
        else panel.child(small("既存のボットが見つからないため更新できません。"));
        panel.child(button("duplicate-import", "別の名前で新規作成", () => {
          i.name.set_value(v.sourceName = spareName(src.name, v.data.bots || []));
          v.importAgain = false;
          i.name.focus();
        }));
      } else panel.child(button("create-import", "取り込んで作成", (c) => prepareImport(v, c), "primary"));
      panel.child(button("export-import", "書き出したファイルから取り込む", () => select(null)));
      return;
    }
    if (v.host.machine) {
      panel.child(small("書き出したファイルは自分のコンピュータで取り込んでください。"));
      return;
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
    panel.child(card().id("drop-import").child(small("② 作成されたフォルダーと追加の資料をドロップしてください。"))
      .on_drop((event, c) => { droppedExport(v, event.paths, c); c.notify(); }));
    for (const [index, path] of v.importPaths.entries())
      panel.child(row().flex_none().child(clip(path).tooltip(path))
        .child(button("omit-path-" + index, "×", (cx) => {
          v.importPaths.splice(index, 1);
          droppedExport(v, [], cx);
        })));
    if (!v.host.machine)
      panel.child(
        button(
          "choose-profile",
          "フォルダーを選択…",
          (cx) => {
            const editor = v.editorOrigin;
            cx.spawn(async (c) => {
              try {
                const path = await pickFolder({ prompt: "取り込み元のフォルダーを選択" });
                if (path && v.mode === "new" && v.editorPage === "import" &&
                    !v.importChoice && v.editorOrigin === editor) droppedExport(v, [path], c);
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
  panel.child(field(i.source));
  if (!sharedFile && i.source.value().trim()) {
    const suggestion = sourceName(i.source.value());
    if (suggestion && !v.importSorting && !v.typedImportName && !i.name.value())
      panel.child(button("suggest-import-name", suggestion + " を名前に使用　Tab", () => i.name.set_value(suggestion)));
    panel.child(field(i.oldReply, 4)).child(small("返信は専用ホーム内に保管します。認証情報は含めないでください。"))
      .child(button("create-export", "取り込み計画を依頼して作成", (c) => prepareImport(v, c), "primary"));
    if (v.importPaths.length > 1 || i.oldReply.value().trim()) return;
  }
  panel.child(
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
        const session = v.editorOrigin, origin = profileOrigin(v);
        if (!origin || !sameEditor(v)) return;
        v.request(cx, "bots.share.review", { folder, shared: true, ...origin }, (r) => {
          if (v.editorOrigin !== session || !sameEditor(v) || i.source.value().trim() !== source || v.mode !== "new") return;
          if (sharedFile && !r.package) {
            v.error = "このフォルダーは共有ファイルではありません。別のアプリから取り込んでください。";
            return;
          }
          v.importFrom = null;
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
        .child(small("相手の名前から「ボットの共有」を開き、指名を受ける相手を選べます。依頼のたびに本人が許可します。"))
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
  panel.child(title("スキル"));
  skillSources(v, panel, profile);
  if (!profile.project) return;
  function refresh(cx) {
    if (!sameEditor(v) || !profileOrigin(v)) return;
    v.request(cx, "skills", { bot: profile.id, ...profileOrigin(v) }, (p) => {
      if (v.profile === profile && sameEditor(v)) v.skills = p.skills;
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
            if (!sameEditor(v) || v.host.machine && !entry.linked) {
              v.error = "この実行先のスキルはリンクできません。";
              return;
            }
            v.confirm = {
              message: entry.source + " のリンクを" + (entry.linked ? "解除" : "作成") + "しますか？",
              save: (c) => {
                v.request(
                  c,
                  "skill.link",
                  {
                    ...profileOrigin(v),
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
        purpose: draft ? fields.sharePurpose.value() : undefined,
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
