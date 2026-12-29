import { icon, row, col, field, title, fill, small, clip, button, line, scroll, theme } from "./ui.js";
import { nonce } from "./model.js";

// All pending actions and draft inputs belong to one host panel. A response
// from another host cannot change this selection or the destination of a post.
function run(v, cx, op, params = {}, done = null) {
  const g = v.github;
  if (g.busy) return;
  g.busy = true;
  g.error = g.notice = "";
  cx.spawn(async (c) => {
    try {
      const r = await v.rpc.call("bots.github." + op, params);
      if (r.ok === false && r.error === "signed_out") {
        g.error = "実行先で gh auth login を確認してください。";
        return;
      }
      if (r.errors?.length) g.error = r.errors.join(" / ");
      if (r.problems?.length) g.error = r.problems.join(" / ");
      if (op === "sync") g.notice = "新着 " + r.received + " 件　返信 " + r.posted + " 件";
      if (done) done(r, c);
      if (g.scope) {
        if (op === "link") v.reload(c);
        return;
      }
      if (!["tasks", "users"].includes(op)) {
        if (!["state", "inbox"].includes(op)) v.reload(c);
        if (!["state", "inbox", "dispatch", "reply", "dismiss", "send"].includes(op))
          g.state = (await v.rpc.call("bots.github.state", { includeLocal: true })).value;
        if (op === "inbox") g.mail = r;
        else if (op !== "send")
          g.mail = await v.rpc.call("bots.github.inbox", { all: g.all, before: g.before });
      }
    } catch (e) {
      g.error = String(e);
      if (op === "reply") g.review = null;
    } finally {
      g.busy = false;
      c.notify();
    }
  });
}

// Read only the host's inbox on change notifications. Keep the draft and
// confirmation intact and never call gh for a repaint.
export function refreshInbox(v, cx) {
  const g = v.github;
  if (g.busy || g.review || !g.mail) return;
  if (g.updating) {
    g.pending = true;
    return;
  }
  const { all, before } = g,
    original = g.mail;
  g.updating = true;
  cx.spawn(async (c) => {
    try {
      const page = await v.rpc.call("bots.github.inbox", { all, before });
      if (g.mail === original && !g.busy && !g.review && g.all === all && g.before === before) g.mail = page;
    } catch (e) {
      if (!g.busy) g.error = String(e);
    } finally {
      g.updating = false;
      if (g.pending && v.mode === "github" && g.page === "inbox" && v.active) {
        g.pending = false;
        refreshInbox(v, c);
      }
      c.notify();
    }
  });
}

function editRoute(g, i, route) {
  i.ghRepo.set_value(route?.repo || "");
  i.ghHandle.set_value(route?.handle || "");
  i.ghUser.set_value("");
  g.person = null;
  g.people = route?.members?.slice() || [];
  g.level = route?.auto_post ? 2 : route?.auto_run ? 1 : 0;
  if (route) g.bot = route.bot;
}

export function openGitHub(v, cx, page = "tasks", bot = null, scope = null) {
  if (v.rail) return v.openPanel("github");
  if (scope || v.github?.scope) {
    v.github = {};
    editRoute(v.github, v.inputs, null);
  }
  v.mode = "github";
  v.editorFocus.focus();
  v.panel = 1;
  v.menu = false;
  const g = (v.github ||= { people: [], level: 0 });
  g.scope = scope;
  g.bot = bot || g.bot || v.bot?.id;
  g.page = page;
  g.review = null;
  if (v.data.features?.github === false) return;
  run(v, cx, "state", { includeLocal: true }, (r) => {
    g.state = r.value;
    if (scope?.route && v.github === g) {
      const row = g.state.routes.find((r) => r.bot === bot && r.id === scope.route);
      if (!row || row.owner !== g.state.current?.userId) {
        g.error = "この接続を保存した GitHub アカウントを確認してください。";
        g.state = null;
      } else editRoute(g, v.inputs, row);
    }
  });
}

function botPicker(v, g) {
  const bar = row(4).flex_wrap().child(small("担当"));
  for (const b of v.data.bots.filter((b) => !b.paused && !b.archived))
    bar.child(
      button(
        "gh-bot-" + b.id,
        b.name,
        () => {
          g.bot = b.id;
          g.last = null;
        },
        g.bot === b.id ? "selected" : "quiet",
      ),
    );
  return bar;
}

function assignment(v, box, g, i) {
  const b = v.data.bots.find((b) => b.id === g.bot && !b.paused && !b.archived);
  const card = col(10)
    .flex_none()
    .p(14)
    .rounded(10)
    .bg(theme().raised)
    .child(
      row()
        .child(title("ボットに依頼"))
        .child(fill())
        .child(
          button("gh-dismiss", "×", () => {
            g.assign = false;
          }),
        ),
    )
    .child(field(i.ghLink))
    .child(botPicker(v, g))
    .child(field(i.ghNote, 3))
    .child(small("選んだボットの新しい会話に、リンクとメモを送ります。GitHub への投稿はありません。"));
  if (b)
    card.child(
      row()
        .child(fill())
        .child(
          button(
            "gh-send",
            b.name + " に送る",
            (c) => {
              const target = { botId: b.id, url: i.ghLink.value(), note: i.ghNote.value() };
              const key = JSON.stringify(target);
              if (key !== g.last) {
                g.request = nonce();
                g.last = key;
              }
              run(v, c, "send", { ...target, request: g.request }, (r, cx) => {
                g.last = null;
                g.assign = false;
                i.ghNote.set_value("");
                if (v.github === g && v.mode === "github" && v.active) v.select(cx, r.chat);
                if (r.errors?.length) v.error = r.errors.join(" / ");
              });
            },
            "primary",
          ),
        ),
    );
  else card.child(small("担当を選んでください。"));
  box.child(card);
}

function tasks(v, box, g, i) {
  const kind = g.kind || "pr",
    project = kind === "project";
  const input = project ? i.ghProject : i.ghTaskRepo;
  const results = project ? g.project : g.repo;
  const load = (c, next = null) => {
    const value = input.value().trim();
    const match = project && value.match(/^([a-zA-Z0-9_-]+)\/projects\/([1-9]\d*)$/);
    if (project && !match) {
      g.error = "owner/projects/番号 を指定してください。";
      return;
    }
    const params = match
      ? { owner: match[1], project: Number(match[2]), after: next }
      : { repo: value, page: next || 1, all: g.closed };
    run(v, c, "tasks", params, (r) => {
      g[project ? "project" : "repo"] = { ...r, source: value };
      g.pick = false;
      g.assign = false;
      if (!next) i.ghQuery.set_value("");
    });
  };
  const repos = [...new Set(g.state?.routes.map((r) => r.repo))];
  const canAssign = v.data.features?.bots !== false && v.data.bots.some((b) => !b.archived && !b.paused);
  const tools = row(3)
    .flex_wrap()
    .child(title("タスク"))
    .child(
      button(
        "gh-source",
        (results?.source || (project ? "プロジェクトを選択" : "リポジトリを選択")) + "　⌄",
        () => {
          g.pick = !g.pick;
        },
        "raised",
      ),
    );
  if (results)
    tools.child(
      button("gh-reload", icon("refresh"), (c) => {
        input.set_value(results.source);
        load(c);
      }).tooltip("一覧を再取得"),
    );
  if (canAssign)
    tools.child(fill()).child(
      button("gh-assign", "リンクから依頼", () => {
        g.assign = !g.assign;
        if (g.assign) i.ghLink.set_value("");
      }),
    );
  box.child(tools);
  const tabs = row(4).flex_wrap();
  for (const [key, label] of [
    ["pr", "PR"],
    ["issue", "Issue"],
    ["project", "プロジェクト"],
  ])
    tabs.child(
      button(
        "gh-" + key,
        label,
        () => {
          g.kind = key;
          g.assign = g.pick = false;
          g.error = "";
          i.ghQuery.set_value("");
        },
        kind === key ? "selected" : "quiet",
      ),
    );
  if (results)
    tabs
      .child(fill())
      .when(!project, (e) =>
        e.child(
          button(
            "gh-closed",
            row(5)
              .child(icon("filter"))
              .child(small(g.closed ? "すべて" : "未完了")),
            (c) => {
              if (g.busy) return;
              g.closed = !g.closed;
              input.set_value(results.source);
              load(c);
            },
          ),
        ),
      )
      .child(field(i.ghQuery).w(182));
  box.child(tabs).child(line());
  if (g.pick || !results) {
    const selector = col(6)
      .flex_none()
      .rounded(9)
      .p(10)
      .bg(theme().raised)
      .child(small(project ? "GitHub Projects の所有者と番号" : "GitHub のリポジトリ"));
    if (!project && repos.length) {
      const bar = row(4).flex_wrap();
      for (const repo of repos)
        bar.child(
          button(
            "gh-repo-" + repo,
            repo,
            (c) => {
              input.set_value(repo);
              load(c);
            },
            "selected",
          ),
        );
      selector.child(bar);
    }
    box.child(
      selector.child(
        row()
          .child(field(input).flex_1().min_w(0))
          .child(button("gh-tasks", "一覧を取得", (c) => load(c), "primary")),
      ),
    );
  }
  if (g.assign && canAssign) assignment(v, box, g, i);
  if (!canAssign) box.child(small("閲覧のみ。依頼するには Bots と担当ボットを有効にします。"));
  box.child(row().px(6).child(small("ID").w(76)).child(small("タイトル / コンテキスト"))).child(line());
  if (!results) return;
  const q = i.ghQuery.value().trim().toLowerCase();
  const filtered = results.tasks.filter(
    (t) =>
      (project || t.pr === (kind === "pr")) &&
      (!q || ("#" + t.number + " " + t.title + " " + t.repo).toLowerCase().includes(q)),
  );
  if (!filtered.length) box.child(small("このページに該当するタスクはありません。").p(8));
  for (const [n, t] of filtered.entries()) {
    const selected = g.assign && i.ghLink.value() === t.url;
    const content = row(5)
      .flex_1()
      .child(small((t.pr ? "PR " : "") + "#" + t.number, theme().accent).w(76))
      .child(clip(t.title))
      .when(project, (el) => el.child(small(t.repo)));
    const actions = row(3)
      .child(
        button(
          "gh-task-" + n,
          content,
          (c) => {
            if (!canAssign) {
              c.write_to_clipboard(t.url);
              g.notice = "リンクをコピーしました。";
              return;
            }
            g.assign = !selected;
            i.ghLink.set_value(t.url);
          },
          selected ? "selected" : "quiet",
        )
          .flex_1()
          .min_w(0)
          .tooltip(t.url),
      )
      .child(
        button("gh-copy-task-" + n, "コピー", (c) => {
          c.write_to_clipboard(t.url);
          g.notice = "リンクをコピーしました。";
        }),
      );
    if (canAssign)
      actions.child(
        button(
          "gh-request-" + n,
          "依頼",
          () => {
            g.assign = true;
            i.ghLink.set_value(t.url);
          },
          "raised",
        ),
      );
    box.child(actions);
  }
  if (results.next)
    box.child(
      button("gh-next", "次のページ", (c) => {
        input.set_value(results.source);
        load(c, results.next);
      }),
    );
}

function connect(v, box, g, i) {
  const s = g.state;
  if (!s) {
    if (g.busy) box.child(small("GitHub を確認中…"));
    return;
  }
  if (s.current) {
    box
      .child(small(v.host.name + "  ·  gh で @" + s.current.login + " として接続中"))
      .child(line())
      .child(title("リポジトリと呼び名"))
      .child(
        row()
          .child(g.scope?.route ? clip(i.ghRepo.value()) : field(i.ghRepo).flex_1())
          .child(field(i.ghHandle).flex_1()),
      )
      .child(
        small("呼びかけの例　@herdr-pod " + (i.ghHandle.value().trim() || "mina") + " レビューしてください"),
      )
      .child(line())
      .child(title("質問できる人"))
      .child(small("依頼できる人は自分と追加した人です。追加した人の依頼は実行前に確認します。"))
      .child(
        row()
          .child(field(i.ghUser).flex_1())
          .child(
            button(
              "gh-lookup",
              "検索",
              (c) =>
                run(v, c, "users", { query: i.ghUser.value() }, (r) => {
                  g.person = r.value.members[0];
                }),
              "raised",
            ),
          ),
      );
    if (g.person)
      box.child(
        button("gh-allow", "＋ @" + g.person.name + " を追加", () => {
          if (!g.people.some((p) => p.userId === g.person.id))
            g.people.push({ login: g.person.name, userId: g.person.id });
          g.person = null;
          i.ghUser.set_value("");
        }),
      );
    for (const p of g.people)
      box.child(
        button("gh-member-" + p.userId, "@" + p.login + " を外す", () => {
          g.people = g.people.filter((u) => u !== p);
        }),
      );
    const modes = row(4).flex_wrap();
    ["確認して実行", "自動実行", "自動実行と自動投稿"].forEach((label, index) =>
      modes.child(
        button(
          "gh-level-" + index,
          label,
          () => {
            g.level = index;
          },
          g.level === index ? "selected" : "quiet",
        ),
      ),
    );
    box
      .child(line())
      .child(small("自分からの新しい依頼"))
      .child(modes)
      .child(
        small("保存後、約1分おきに新着を確認します。GitHub に返信すると gh のアカウント名で公開されます。"),
      );
    box.child(
      row()
        .child(fill())
        .child(
          button(
            "gh-save",
            g.scope?.route ? "設定を保存" : "追加",
            () => {
              const b = v.data.bots.find((b) => b.id === g.bot);
              if (!b) {
                g.error = "担当を選んでください。";
                return;
              }
              g.error = "";
              if (!/^[^/\s]+\/[^/\s]+$/.test(i.ghRepo.value().trim())) {
                g.error = "リポジトリを owner/repo の形式で入力してください。";
                return;
              }
              if (!/^[A-Za-z0-9_-]{1,64}$/.test(i.ghHandle.value().trim())) {
                g.error = "呼び名には英数字、-、_ を使ってください。";
                return;
              }
              if (
                g.scope &&
                !g.scope.route &&
                s.routes.some(
                  (r) => r.bot === b.id && r.repo.toLowerCase() === i.ghRepo.value().trim().toLowerCase(),
                )
              ) {
                g.error = "この接続は追加済みです。連携の一覧から設定を開いてください。";
                return;
              }
              const config = {
                userId: s.current.userId,
                repo: i.ghRepo.value().trim(),
                botId: b.id,
                handle: i.ghHandle.value().trim(),
                members: g.people.slice(),
                autoRun: g.level > 0,
                autoPost: g.level === 2,
              };
              const mode = config.autoPost
                ? "自分からの依頼を自動で実行し、回答を確認なしで GitHub に投稿します。"
                : config.autoRun
                  ? "自分からの依頼を自動で実行します。返信は投稿前に確認します。"
                  : "実行と投稿は確認後に行います。";
              g.review = {
                op: "link",
                params: config,
                text:
                  config.repo +
                  "  ·  " +
                  b.name +
                  "  ·  @" +
                  s.current.login +
                  "\n呼び名　" +
                  config.handle +
                  "\n質問できる人　" +
                  ["自分", ...config.members.map((p) => "@" + p.login)].join("、") +
                  "\n\n" +
                  mode,
              };
            },
            "primary",
          ),
        ),
    );
  } else box.child(small("実行先で GitHub CLI のログインを済ませてから再取得してください。"));
}

function inbox(v, box, g, i) {
  const read = (c, before) => {
    g.before = before;
    run(v, c, "inbox", { all: g.all, before });
  };
  box.child(
    row()
      .child(
        button(
          "gh-fetch",
          "今すぐ受信",
          (c) => {
            g.before = null;
            run(v, c, "sync");
          },
          "raised",
        ),
      )
      .child(
        button("gh-finished", g.all ? "未処理のみ表示" : "処理済みも表示", (c) => {
          g.all = !g.all;
          read(c, null);
        }),
      ),
  );
  if (!g.mail?.entries.length)
    box.child(small("依頼はありません。接続先で @herdr-pod と呼び名を行頭に書いてください。"));
  for (const m of g.mail?.entries || []) {
    const target = m.repo + " #" + m.number + "  ·  @" + m.author + "  →  " + m.name;
    box
      .child(line())
      .child(
        row()
          .child(clip(target))
          .child(
            button("gh-copy-" + m.id, "リンクをコピー", (c) => c.write_to_clipboard(m.posted_url || m.url)),
          ),
      )
      .child(small(m.body));
    const actions = row().flex_wrap();
    if (m.chat) actions.child(button("gh-chat-" + m.id, "会話を開く", (c) => v.select(c, m.chat)));
    if (m.state === "pending")
      actions.child(
        button("gh-run-" + m.id, "ボットに依頼", (c) => run(v, c, "dispatch", { id: m.id }), "primary"),
      );
    if (m.deliveryError) box.child(small(m.deliveryError, theme().blocked));
    if (m.answer && ["running", "posting"].includes(m.state)) {
      const retry = m.state === "posting";
      if (retry)
        box.child(small("投稿結果が未確認です。GitHub で既存の返信を確認してください。", theme().blocked));
      actions.child(
        button(
          "gh-preview-" + m.id,
          "返信を編集",
          () => {
            i.ghReply.set_value(m.answer);
            g.post = m.id;
          },
          "raised",
        ),
      );
      if (g.post === m.id) {
        box.child(field(i.ghReply, 6));
        actions.child(
          button(
            "gh-post-" + m.id,
            retry ? "再送の確認" : "投稿の確認",
            () => {
              const body = i.ghReply.value();
              g.review = {
                op: "reply",
                params: {
                  id: m.id,
                  repo: m.repo,
                  route: m.route,
                  number: m.number,
                  body,
                  confirm: true,
                  retry,
                },
                text:
                  target +
                  "\n" +
                  m.url +
                  "\nこの場所に @" +
                  g.state?.current?.login +
                  " として投稿します。\n\n" +
                  body,
              };
            },
            "primary",
          ),
        );
      } else box.child(small(m.answer));
    } else if (m.state === "running") actions.child(small("回答待ち"));
    if (!["posted", "dismissed"].includes(m.state))
      actions.child(button("gh-skip-" + m.id, "受信箱から外す", (c) => run(v, c, "dismiss", { id: m.id })));
    else actions.child(small(m.state === "posted" ? "投稿済み" : "処理済み"));
    box.child(actions);
  }
  if (g.before) box.child(button("gh-top", "最新に戻る", (c) => read(c, null)));
  if (g.mail?.next) box.child(button("gh-more", "それ以前の依頼", (c) => read(c, g.mail.next)));
}

export function github(v) {
  if (v.github.scope) {
    const t = theme();
    return col()
      .flex_1()
      .p(10)
      .items_center()
      .justify_center()
      .bg("#00000060")
      .child(
        col(0)
          .w_full()
          .max_w(440)
          .h(Math.min(v.github.review ? 340 : 600, Math.max(180, v.height - 32)))
          .rounded(12)
          .shadow_lg()
          .border_1()
          .border_color(t.border)
          .bg(t.surface)
          .child(githubPage(v)),
      );
  }
  return githubPage(v);
}

function githubPage(v) {
  const g = v.github,
    i = v.inputs;
  const body = col(10).flex_1().p(14);
  const name = v.data.bots.find((b) => b.id === g.bot)?.name || "ボット";
  const heading = g.review
    ? "連携の確認"
    : g.scope?.route
      ? name + " の GitHub 連携"
      : name + " に GitHub を追加";
  const header = row()
    .flex_none()
    .when(!!g.scope, (el) => el.child(icon("connectors", 17)))
    .child(g.scope ? clip(heading).font_semibold().tooltip(heading) : title("GitHub"))
    .when(!g.scope, (el) => el.child(small(v.host.name)).child(fill()))
    .child(
      button("gh-refresh", g.busy ? "取得中…" : icon("refresh"), (c) => {
        if (!g.busy) openGitHub(v, c, g.page, g.bot, g.scope);
      }).tooltip("接続状態を再取得"),
    )
    .child(
      button(
        "gh-home",
        g.scope ? "×" : v.fleet.shortcut ? "閉じる" : v.fleet.settings ? "設定に戻る" : "会話に戻る",
        (c) => {
          if (g.scope) g.scope.back(c);
          else v.dismiss();
        },
      ).tooltip(g.scope ? "連携に戻る" : "閉じる"),
    );
  body.child(header);
  if (v.data.features?.github === false)
    return body.child(small("GitHub 連携はオフです。「Mods 設定」の「連携」で有効にできます。"));
  if (g.error) body.child(small(g.error, theme().blocked));
  if (g.notice) body.child(small(g.notice, theme().done));
  if (g.review) {
    const a = g.review;
    return body.child(scroll("gh-confirm").child(small(a.text))).child(
      row()
        .child(fill())
        .child(
          button("gh-cancel", "戻る", () => {
            g.review = null;
          }),
        )
        .child(
          button(
            "gh-confirm-action",
            a.op === "reply" ? "GitHub に投稿" : "確定する",
            (c) => {
              if (g.busy) return;
              g.review = null;
              run(v, c, a.op, a.params, (_, cx) => {
                if (g.scope && v.github === g && v.mode === "github" && a.op === "link") g.scope.back(cx);
              });
            },
            "primary",
          ),
        ),
    );
  }
  const tabs = row().flex_wrap();
  for (const [key, label] of g.scope
    ? []
    : [["tasks", "仕事"], ...(v.data.features?.bots === false ? [] : [["inbox", "受信箱"]])])
    tabs.child(
      button(
        "gh-tab-" + key,
        label,
        (cx) => {
          g.page = key;
          if (key === "inbox" && !g.busy) run(v, cx, "inbox", { all: g.all, before: g.before });
        },
        g.page === key ? "selected" : "quiet",
      ),
    );
  if (g.state)
    tabs.child(
      small(
        g.state.current
          ? "@" + g.state.current.login
          : g.state.gh === "missing"
            ? "実行先に gh がありません"
            : g.state.gh === "signed-out"
              ? "実行先で gh auth login を確認してください"
              : "GitHub に接続できません。保存済みの設定を表示しています。",
      ),
    );
  if (!g.scope) body.child(tabs);
  const box = scroll("gh-" + g.page).gap(10);
  if (g.page === "connect") connect(v, box, g, i);
  else if (g.page === "inbox" && v.data.features?.bots !== false) inbox(v, box, g, i);
  else tasks(v, box, g, i);
  return body.child(box);
}
