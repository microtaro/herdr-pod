import { row, col, field, title, fill, small, clip, button, line, scroll, theme } from "./ui.js";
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
          g.state = (await v.rpc.call("bots.github.state")).value;
        if (op === "inbox") g.mail = r;
        else if (op !== "send") g.mail = await v.rpc.call("bots.github.inbox", { all: g.all, before: g.before });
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
  const { all, before } = g, original = g.mail;
  g.updating = true;
  cx.spawn(async (c) => {
    try {
      const page = await v.rpc.call("bots.github.inbox", { all, before });
      if (g.mail === original && !g.busy && !g.review && g.all === all && g.before === before)
        g.mail = page;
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
  v.panel = 1;
  v.menu = false;
  const g = (v.github ||= { people: [], level: 0 });
  g.scope = scope;
  g.bot = bot || g.bot || v.bot?.id;
  g.page = page;
  g.review = null;
  if (v.data.features?.github === false) return;
  run(v, cx, "state", {}, (r) => {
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
    bar.child(button("gh-bot-" + b.id, b.name, () => { g.bot = b.id; g.last = null; },
      g.bot === b.id ? "selected" : "quiet"));
  return bar;
}

function tasks(v, box, g, i) {
  const load = (c, next = null) => {
    const value = i.ghRepo.value().trim();
    const match = value.match(/^([a-zA-Z0-9_-]+)\/projects\/([1-9]\d*)$/);
    const params = match ? { owner: match[1], project: Number(match[2]), after: next }
      : { repo: value, page: next || 1, all: g.closed };
    run(v, c, "tasks", params, (r) => { g.list = r; g.source = value; });
  };
  box.child(small("リポジトリは owner/repo、GitHub Projects は owner/projects/番号 を指定します。"))
    .child(row().child(field(i.ghRepo).flex_1())
      .child(button("gh-tasks", "一覧を取得", load, "raised"))
      .child(button("gh-closed", g.closed ? "すべて" : "未完了", () => {
        g.closed = !g.closed; g.list = null;
      })));
  const repos = new Set(g.state?.routes.map((r) => r.repo));
  if (repos.size) {
    const shortcuts = row().flex_wrap();
    for (const repo of repos) shortcuts.child(button("gh-repo-" + repo, repo, (c) => {
      i.ghRepo.set_value(repo); load(c);
    }));
    box.child(shortcuts);
  }
  const canAssign = v.data.features?.bots !== false && v.data.bots.some((b) => !b.archived && !b.paused);
  if (canAssign) box.child(line()).child(title("新しい会話でボットに依頼")).child(field(i.ghLink))
    .child(botPicker(v, g)).child(field(i.ghNote, 3))
    .child(row().flex_wrap().child(small("送るのはリンクとメモだけです。GitHub への投稿はありません。"))
      .child(fill()).child(button("gh-send", "ボットに送る", (c) => {
        const target = { botId: g.bot, url: i.ghLink.value(), note: i.ghNote.value() };
        const key = JSON.stringify(target);
        if (key !== g.last) { g.request = nonce(); g.last = key; }
        run(v, c, "send", { ...target, request: g.request }, (r, cx) => {
          g.last = null;
          i.ghNote.set_value("");
          if (v.mode === "github" && v.active) v.select(cx, r.chat);
          if (r.errors?.length) v.error = r.errors.join(" / ");
        });
      }, "primary")));
  else box.child(small("ボットなしで一覧を閲覧できます。依頼するには Bots と担当ボットを有効にします。"));
  if (!g.list) return;
  box.child(line()).child(title(g.source));
  if (!g.list.tasks.length) box.child(small("該当する Issue・PR がありません。"));
  for (const [n, t] of g.list.tasks.entries()) {
    box.child(row().child(small((t.pr ? "PR " : "Issue ") + "#" + t.number))
      .child(clip(t.title).tooltip(t.url)).when(canAssign, (e) => e.child(button("gh-task-" + n, "選ぶ", () => {
        i.ghLink.set_value(t.url); g.last = null;
      }, i.ghLink.value() === t.url ? "selected" : "raised"))));
    if (!canAssign) box.child(small(t.url));
  }
  if (g.list.next) box.child(button("gh-next", "次のページ", (c) => load(c, g.list.next)));
}

function connect(v, box, g, i) {
  const s = g.state;
  if (!s) return;
  if (s.current) {
    box.child(title(v.data.bots.find((b) => b.id === g.bot)?.name || ""))
      .child(row().child(g.scope?.route ? clip(i.ghRepo.value()) : field(i.ghRepo).flex_1()).child(field(i.ghHandle).flex_1()))
      .child(small("呼びかけの例　@herdr-pod mina レビューしてください"))
      .child(small("依頼できる人は自分と追加した人です。追加した人の依頼は実行前に確認します。"))
      .child(row().child(field(i.ghUser).flex_1()).child(button("gh-lookup", "検索", (c) =>
        run(v, c, "users", { query: i.ghUser.value() }, (r) => { g.person = r.value.members[0]; }), "raised")));
    if (g.person) box.child(button("gh-allow", "＋ @" + g.person.name + " を追加", () => {
      if (!g.people.some((p) => p.userId === g.person.id))
        g.people.push({ login: g.person.name, userId: g.person.id });
      g.person = null; i.ghUser.set_value("");
    }));
    for (const p of g.people)
      box.child(button("gh-member-" + p.userId, "@" + p.login + " を外す", () => {
        g.people = g.people.filter((u) => u !== p);
      }));
    const modes = row(4).flex_wrap().child(small("自分からの新しい依頼"));
    ["確認して実行", "自動実行", "自動実行と自動投稿"].forEach((label, index) =>
      modes.child(button("gh-level-" + index, label, () => { g.level = index; }, g.level === index ? "selected" : "quiet")));
    box.child(modes).child(small("保存後、約1分おきに新着を確認します。GitHub に返信すると gh のアカウント名で公開されます。"));
    box.child(button("gh-save", "接続設定を保存", () => {
      const b = v.data.bots.find((b) => b.id === g.bot);
      if (!b) { g.error = "担当を選んでください。"; return; }
      if (g.scope && !g.scope.route && s.routes.some((r) => r.bot === b.id &&
        r.repo.toLowerCase() === i.ghRepo.value().trim().toLowerCase())) {
        g.error = "この接続は追加済みです。連携の一覧から設定を開いてください。";
        return;
      }
      const config = {
        userId: s.current.userId, repo: i.ghRepo.value(), botId: b.id, handle: i.ghHandle.value(),
        members: g.people.slice(), autoRun: g.level > 0, autoPost: g.level === 2,
      };
      const mode = config.autoPost ? "自分からの依頼を自動で実行し、回答を確認なしで GitHub に投稿します。"
        : config.autoRun ? "自分からの依頼を自動で実行します。返信は投稿前に確認します。" : "実行と投稿は確認後に行います。";
      g.review = { op: "link", params: config, text: config.repo + "  ·  " + b.name + "  ·  @" + s.current.login +
        "\n呼び名と依頼者の設定を保存します。 " + mode };
    }, "primary"));
  }
}

function inbox(v, box, g, i) {
  const read = (c, before) => {
    g.before = before;
    run(v, c, "inbox", { all: g.all, before });
  };
  box.child(row().child(button("gh-fetch", "今すぐ受信", (c) => {
    g.before = null;
    run(v, c, "sync");
  }, "raised")).child(button("gh-finished", g.all ? "未処理のみ表示" : "処理済みも表示", (c) => {
    g.all = !g.all; read(c, null);
  })));
  if (!g.mail?.entries.length) box.child(small("依頼はありません。接続先で @herdr-pod と呼び名を行頭に書いてください。"));
  for (const m of g.mail?.entries || []) {
    const target = m.repo + " #" + m.number + "  ·  @" + m.author + "  →  " + m.name;
    box.child(line()).child(row().child(clip(target)).child(button("gh-copy-" + m.id, "リンクをコピー", (c) =>
      c.write_to_clipboard(m.posted_url || m.url)))).child(small(m.body));
    const actions = row().flex_wrap();
    if (m.chat) actions.child(button("gh-chat-" + m.id, "会話を開く", (c) => v.select(c, m.chat)));
    if (m.state === "pending") actions.child(button("gh-run-" + m.id, "ボットに依頼", (c) =>
      run(v, c, "dispatch", { id: m.id }), "primary"));
    if (m.deliveryError) box.child(small(m.deliveryError, theme().blocked));
    if (m.answer && ["running", "posting"].includes(m.state)) {
      const retry = m.state === "posting";
      if (retry) box.child(small("投稿結果が未確認です。GitHub で既存の返信を確認してください。", theme().blocked));
      actions.child(button("gh-preview-" + m.id, "返信を編集", () => {
        i.ghReply.set_value(m.answer);
        g.post = m.id;
      }, "raised"));
      if (g.post === m.id) {
        box.child(field(i.ghReply, 6));
        actions.child(button("gh-post-" + m.id, retry ? "再送の確認" : "投稿の確認", () => {
          const body = i.ghReply.value();
          g.review = { op: "reply", params: { id: m.id, repo: m.repo, route: m.route, number: m.number, body, confirm: true, retry },
            text: target + "\n" + m.url + "\nこの場所に @" + g.state?.current?.login + " として投稿します。\n\n" + body };
        }, "primary"));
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
  const g = v.github, i = v.inputs;
  const body = col(10).flex_1().p(14);
  const header = row().flex_wrap().child(title("GitHub")).child(small(v.host.name)).child(fill())
    .child(button("gh-refresh", g.busy ? "取得中…" : "更新", (c) => {
      if (!g.busy) openGitHub(v, c, g.page, g.bot, g.scope);
    }))
    .child(button("gh-home", g.scope ? "連携に戻る" : v.fleet.shortcut ? "閉じる" :
      v.fleet.settings ? "設定に戻る" : "会話に戻る", (c) => {
      if (g.scope) g.scope.back(c);
      else v.dismiss();
    }));
  body.child(header);
  if (v.data.features?.github === false)
    return body.child(small("GitHub 連携はオフです。「Mods 設定」の「連携」で有効にできます。"));
  if (g.error) body.child(small(g.error, theme().blocked));
  if (g.notice) body.child(small(g.notice, theme().done));
  if (g.review) {
    const a = g.review;
    return body.child(scroll("gh-confirm").child(small(a.text))).child(row().child(button("gh-cancel", "戻る", () => {
      g.review = null;
    })).child(button("gh-confirm-action", a.op === "reply" ? "GitHub に投稿" : "確定する", (c) => {
      if (g.busy) return;
      g.review = null;
      run(v, c, a.op, a.params, (_, cx) => {
        if (g.scope && v.github === g && v.mode === "github" && a.op === "link") g.scope.back(cx);
      });
    }, "primary")));
  }
  const tabs = row().flex_wrap();
  for (const [key, label] of g.scope ? [] : [["tasks","仕事"], ...(v.data.features?.bots === false ? [] : [["inbox","受信箱"]])])
    tabs.child(button("gh-tab-" + key, label, (cx) => {
      g.page = key;
      if (key === "inbox" && !g.busy) run(v, cx, "inbox", { all: g.all, before: g.before });
    }, g.page === key ? "selected" : "quiet"));
  if (g.state) tabs.child(small(g.state.current ? "@" + g.state.current.login :
    g.state.gh === "missing" ? "実行先に gh がありません" : "実行先で gh auth login を確認してください"));
  body.child(tabs);
  const box = scroll("gh-" + g.page).gap(10);
  if (g.page === "connect") connect(v, box, g, i);
  else if (g.page === "inbox" && v.data.features?.bots !== false) inbox(v, box, g, i);
  else tasks(v, box, g, i);
  return body.child(box);
}
