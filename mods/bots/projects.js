import { InputState } from "gpui-base";
import { spaces, pickFolder } from "herdr";
import { hostPath } from "./host.js";
import { changeControl } from "./setting-changes.js";
import { button, card, clip, col, field, fill, form, row, small, theme, title } from "./ui.js";

const leaf = (path) => path.split(/[\\/]/).filter(Boolean).pop() || path;
const input = (placeholder, value = "") => InputState.new({ placeholder, value });
export function projectChoices(v) {
  const choices = (v.data.projects || []).map((p) => ({ folder: p.root, id: p.root, name: p.name }));
  for (const s of spaces())
    if (v.matchesSpace(s) && s.folder && !choices.some((x) => x.folder === s.folder)) choices.push(s);
  return choices;
}
function allSources(v) {
  const paths = projectChoices(v).map((s) => s.folder);
  for (const p of v.data.projects || []) for (const m of p.members) paths.push(m.path);
  return [...new Set(paths)];
}
export function projectInfo(v, root) {
  return (
    (v.data.projects || []).find((p) => p.root === root) || {
      name: leaf(root),
      root,
      revision: 0,
      members: [{ path: root, name: leaf(root) }],
    }
  );
}
export function projectHome(v, body, b) {
  if (!b.project) return;
  const p = projectInfo(v, b.project);
  const box = col(4).mt(10).child(small("プロジェクト").font_semibold());
  box.child(
    row(3)
      .w_full()
      .child(
        button(
          "project-summary",
          row(2)
            .flex_1()
            .child(clip(p.name))
            .child(small(p.members.length + " 個のリポジトリ  ⌄")),
          () => {
            v.projectSummary = v.projectSummary === p.root ? "" : p.root;
          },
        )
          .tooltip(p.root)
          .flex_1(),
      )
      .child(
        button("quick-worktree", "＋", (cx) => v.loadEditor(cx, "task")).tooltip("ワークツリーを作成する"),
      ),
  );
  if (v.projectSummary === p.root) {
    const list = card().gap(4);
    list.child(title(p.name)).child(small("リンクされたプロジェクト")).child(small("リポジトリ"));
    const names = row(4).flex_wrap();
    for (const m of p.members) names.child(small(m.name).tooltip(m.path).px(4).bg(theme().raised).rounded(4));
    list.child(names);
    list.child(button("bot-manage-project", "ボット設定で管理", (c) => v.loadEditor(c, "project")));
    list.child(
      button("open-project-settings", "プロジェクト設定を開く", (c) => v.loadEditor(c, "repositories")),
    );
    for (const t of p.tasks || [])
      list.child(
        button("task-" + t.id, t.branch, (c) => {
          const chat = v.data.chats.find((x) => x.cwd === t.path && x.bot === b.id && x.kind === "chat");
          if (chat) v.select(c, chat.id);
          else
            v.request(c, "chat.new", { bot: b.id, title: t.branch, task: t.id }, (r, cx) =>
              v.select(cx, r.chat),
            );
        }).tooltip(t.path),
      );
    box.child(list);
  }
  body.child(box);
}
export function prepareProject(v) {
  const root = v.inputs.project.value();
  if (!root) return;
  const p = projectInfo(v, root);
  if (!v.projectDraft || v.projectDraft.root !== p.root || v.projectDraft.revision !== p.revision) {
    v.projectDraft = {
      root: p.root,
      revision: p.revision,
      name: input("プロジェクト名", p.name),
      instructions: input("例　AGENTS.md", p.instructionsPath || ""),
      path: input("実行先の絶対パス"),
      branch: input("ブランチ名"),
      rows: p.members.map((m) => ({
        selected: true,
        remote: input("origin", m.defaultRemote || ""),
        base: input("デフォルト", m.baseBranch || ""),
      })),
    };
  }
}

function draft(v, p, body) {
  const d = v.projectDraft;
  if (d?.root === p.root && d.revision === p.revision) return d;
  body.child(button("reload-project", "設定が変更されました。読み直す", () => prepareProject(v)));
  return null;
}
export function repositories(v, body, page) {
  const root = v.inputs.project.value();
  if (!root) return;
  const p = projectInfo(v, root),
    d = draft(v, p, body);
  if (!d) return;
  function save(cx, members) {
    members = members.map((m) => {
      const n = p.members.indexOf(m);
      return n < 0
        ? m
        : { ...m, defaultRemote: d.rows[n].remote.value().trim(), baseBranch: d.rows[n].base.value().trim() };
    });
    v.request(
      cx,
      "project.save",
      {
        root,
        revision: p.revision,
        name: d.name.value().trim(),
        instructionsPath: d.instructions.value().trim(),
        members,
      },
      (result) => {
        v.data.projects = [
          ...(v.data.projects || []).filter((x) => x.root !== root),
          { ...result, tasks: p.tasks },
        ];
        prepareProject(v);
      },
    );
  }
  const add = (c, path) => save(c, [...p.members, { path }]);
  const header = row(4)
    .child(title("リポジトリとフォルダー"))
    .child(small(String(p.members.length)))
    .child(fill());
  body.child(
    header.child(
      button(
        "member-add",
        "＋ 追加",
        () => {
          d.add = !d.add;
        },
        "raised",
      ),
    ),
  );
  body.child(small("次の作業で使う場所を選べます。作成済みの作業フォルダーは維持されます。"));
  if (d.add) {
    const menu = card();
    if (!v.host.machine)
      menu.child(
        button("member-disk", "ディスクからリポジトリまたはフォルダーを追加", (cx) => {
          cx.spawn(async (c) => {
            try {
              const dir = await pickFolder({ prompt: "リポジトリまたはフォルダーを追加" });
              if (dir && v.projectDraft === d) add(c, hostPath(dir, v.host));
            } catch (e) {
              v.error = String(e);
            }
            c.notify();
          });
        }),
      );
    menu.child(
      button("member-existing", "既存のリポジトリをリンク  ›", () => {
        d.existing = !d.existing;
      }),
    );
    if (d.existing) {
      const paths = allSources(v).filter((path) => !p.members.some((m) => m.path === path));
      if (!paths.length) menu.child(small("ほかの登録済みリポジトリはありません。"));
      paths.forEach((path, n) =>
        menu.child(button("member-link-" + n, leaf(path), (cx) => add(cx, path)).tooltip(path)),
      );
    }
    menu.child(
      row(4)
        .child(field(d.path).flex_1())
        .child(button("member-by-path", "追加", (cx) => add(cx, d.path.value().trim()))),
    );
    body.child(menu);
  }
  p.members.forEach((m, n) => {
    const r = row(5)
      .child(clip(m.name).font_semibold())
      .child(small(m.git === false ? "フォルダー" : m.git ? "Git" : ""))
      .child(fill());
    if (n === 0) r.child(small("初期", theme().accent));
    else
      r.child(
        button("unlink-" + n, "解除", (cx) =>
          save(
            cx,
            p.members.filter((x) => x !== m),
          ),
        ).tooltip("このプロジェクトから外す"),
      );
    const el = card().gap(4).child(r).child(clip(m.path).tooltip(m.path));
    if (m.git !== false)
      el.child(
        row(6)
          .child(small("リモート"))
          .child(field(d.rows[n].remote).flex_1())
          .child(small("ベースブランチ"))
          .child(field(d.rows[n].base).flex_1()),
      );
    body.child(el);
  });
  body
    .child(form("プロジェクト名", d.name))
    .child(form("指示ファイル（初期リポジトリ内の相対パス、任意）", d.instructions));
  body.child(
    row()
      .child(button("save-project", "設定を保存", (cx) => save(cx, p.members)))
      .child(fill())
      .child(button("open-task", "ワークツリーを作成する", () => page(v, "task"), "primary")),
  );
}
export function taskForm(v, body) {
  const root = v.inputs.project.value();
  if (!root) return;
  const p = projectInfo(v, root),
    d = draft(v, p, body);
  if (!d) return;
  body.child(
    row(10)
      .child(col(4).flex_1().child(small("プロジェクト")).child(clip(p.name)))
      .child(col(4).flex_1().child(small("実行先")).child(clip(v.host.name))),
  );
  body.child(form("名前", d.branch));
  const selected = d.rows.filter((r) => r.selected).length;
  body.child(
    button(
      "task-members",
      "リポジトリ　" + selected + " / " + p.members.length + (d.collapsed ? "  ›" : "  ⌄"),
      () => {
        d.collapsed = !d.collapsed;
      },
    ),
  );
  if (!d.collapsed)
    p.members.forEach((m, n) => {
      const state = d.rows[n];
      const r = row(5).child(
        button("task-select-" + n, (state.selected ? "☑ " : "☐ ") + m.name + (n ? "" : "　初期"), () => {
          if (n) state.selected = !state.selected;
        }),
      );
      if (state.selected && m.git !== false) r.child(field(state.base).flex_1());
      body.child(r);
      if (m.git === false) body.child(small("元のフォルダーを直接編集します。"));
    });
  body.child(small("Agent（任意）"));
  const agents = row(4).flex_wrap();
  for (const { agent, installed } of v.agentOptions || []) {
    if (installed || agent === v.profile.agent)
      agents.child(
        button(
          "task-agent-" + agent,
          agent,
          () => {
            d.agent = agent;
          },
          (d.agent || v.profile.agent) === agent ? "selected" : "quiet",
        ),
      );
  }
  body.child(agents);
  body.child(small("作業フォルダーのチャットを開きます。依頼を送るまで Agent は起動しません。"));
  body.child(
    button(
      "make-task",
      "作成",
      (cx) => {
        const members = p.members.flatMap((m, n) =>
          d.rows[n].selected
            ? [{ path: m.path, baseBranch: d.rows[n].base.value(), live: m.git === false }]
            : [],
        );
        const run = (c) =>
          v.request(
            c,
            "project.task",
            {
              root,
              revision: p.revision,
              branch: d.branch.value().trim(),
              previewLive: true,
              members,
              agent: d.agent,
              bot: v.profile.id,
            },
            (r, a) => {
              if (r.confirmLive) {
                v.confirm = {
                  message: "通常フォルダーへの変更は元の場所にも反映されます。作成しますか？\n" + r.path,
                  save: (next) => {
                    members.find((m) => m.path === r.path).live = true;
                    run(next);
                  },
                };
                return;
              }
              v.projectDraft = null;
              v.select(a, r.chat);
            },
          );
        if (members.some((m) => m.live))
          v.confirm = {
            message: "通常フォルダーへの変更は元の場所にも反映されます。作成しますか？",
            save: run,
          };
        else run(cx);
      },
      "primary",
    ),
  );
}
export function skillSources(v, panel, profile) {
  const chosen = v.skillLinks || profile.skillProjects || [];
  const query = v.inputs.projectSearch;
  const scan = (cx) => {
    const paths = [...new Set([...chosen, ...allSources(v)])].slice(0, 100);
    v.request(cx, "bots.skillProjects.scan", { botId: profile.id, repoIds: paths }, (r) => {
      if (v.profile === profile) v.skillSources = r.projects;
    });
  };
  const label = row()
    .child(
      button("skill-sources", "＋ プロジェクトをリンク", (cx) => {
        if (v.skillSources) v.skillSources = null;
        else {
          query.set_value("");
          scan(cx);
        }
      }),
    )
    .child(fill())
    .child(button("skill-refresh", "↻", scan).tooltip("再読み込み"));
  panel.child(label);
  if (v.skillSources) {
    const box = card().child(field(query));
    const q = query.value().trim().toLowerCase();
    for (const [n, m] of v.skillSources.entries()) {
      const key = m.repoId,
        active = chosen.includes(key);
      if (!(m.name + " " + key).toLowerCase().includes(q)) continue;
      const text =
        (active ? "☑ " : "☐ ") +
        m.name +
        "　" +
        (m.status === "missing" ? "接続できません" : m.skills.length + " 件");
      box.child(
        button("skill-source-" + n, text, (c) => {
          if (!active && m.status === "missing") return;
          v.skillLinks = active ? chosen.filter((s) => s !== key) : [...chosen, key];
          changeControl(v, c, { skillProjects: v.skillLinks });
        }).tooltip(key),
      );
    }
    panel.child(box);
  }
  for (const path of chosen) panel.child(clip("✓  " + leaf(path)).tooltip(path));
}
