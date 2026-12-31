import { peoplePicker, peopleRows, togglePerson, searchPeople } from "./ask-people.js";
import { profileOrigin } from "./profile.js";
import { taskBotChoices, soleTaskBot } from "./project-values.js";
import { icon, row, col, field, title, fill, small, clip, button, line, scroll, theme } from "./ui.js";
import { nonce } from "./model.js";
import { groupedRepos, setupRecord, readSetupReturn, loginMessage, linkedAccounts, installationKey, inWorkspace } from "./connector-catalog.js";

// All pending actions and draft inputs belong to one host panel. A response
// from another host cannot change this selection or the destination of a post.
function run(v, cx, op, params = {}, done = null, review=null) {
  const g = v.github;
  if (g.busy) return;
  const rpc = v.rpc, origin = profileOrigin(v);
  const current = () => !v.closed && !v.offline && v.github===g && v.mode==="github" && v.rpc===rpc &&
    (!g.scope || v.data.bots.some((b)=>b.id===g.bot && !b.archived && !b.shareViewer)) &&
    JSON.stringify(profileOrigin(v))===JSON.stringify(origin);
  if (!origin || !current() || g.rpc!==rpc || JSON.stringify(g.origin)!==JSON.stringify(origin)) {
    g.error = "接続先を確認して設定を開き直してください。";
    return;
  }
  g.busy = true;
  g.error = g.notice = "";
  cx.spawn(async (c) => {
    try {
      if (!current()) return;
      const r = await rpc.call("bots.github." + op, {...params,...origin});
      if (!current()) return;
      if (r.ok === false && r.error === "signed_out") {
        g.error = loginMessage(v.host.name,{gh:"signed-out"});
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
          g.state = (await rpc.call("bots.github.state", { includeLocal:true,...origin })).value;
        if (!current()) return;
        if (op === "inbox") g.mail = r;
        else if (op !== "send")
          g.mail = await rpc.call("bots.github.inbox", { all:g.all,before:g.before,...origin });
      }
    } catch (e) {
      if (current()) {
        g.error = String(e);
        if (op==="link" && params.undo) {
          g.undo=g.retry=null;
          try {
            const fresh=await rpc.call("bots.github.state",{includeLocal:true,...origin});
            if (current()) {
              const route=fresh.value.routes.find(r=>r.id===g.scope.route && r.bot===g.bot && r.enabled && r.owner===params.userId);
              if (route && fresh.value.current?.userId===params.userId) {
                g.state=fresh.value;
                editRoute(g,v.inputs,route);
              } else g.state=null;
            }
          } catch {if(current()) g.state=null;}
        } else if (op==="link") g.retry=review;
        if (op==="reply") g.review=null;
      }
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
  if (g.busy || g.review || !g.mail || !g.origin || g.rpc!==v.rpc ||
    JSON.stringify(profileOrigin(v))!==JSON.stringify(g.origin)) return;
  if (g.updating) {
    g.pending = true;
    return;
  }
  const { all, before } = g,
    original = g.mail;
  g.updating = true;
  cx.spawn(async (c) => {
    try {
      const page = await g.rpc.call("bots.github.inbox", { all, before, ...g.origin });
      if (v.github!==g || g.rpc!==v.rpc || JSON.stringify(profileOrigin(v))!==JSON.stringify(g.origin)) return;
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
  g.picking = null;
  g.people = route?.members?.slice() || [];
  g.level = route?.auto_post ? 2 : route?.auto_run ? 1 : 0;
  if (route) g.bot = route.bot;
}

export function openGitHub(v, cx, page = "tasks", bot = null, scope = null) {
  if (v.rail) return v.openPanel("github");
  if (scope || v.github?.scope || v.github?.rpc!==v.rpc ||
      JSON.stringify(profileOrigin(v))!==JSON.stringify(v.github?.origin)) {
    v.github = {};
    editRoute(v.github, v.inputs, null);
  }
  v.mode = "github";
  v.editorFocus.focus();
  v.panel = 1;
  v.menu = false;
  const g = (v.github ||= { people: [], level: 0 });
  g.picking = null;
  g.scope = scope;
  g.origin = profileOrigin(v);
  g.rpc = v.rpc;
  if (scope) {
    v.connectorBackFocus.focus();
    if (scope.repo) v.inputs.ghRepo.set_value(scope.repo);
    else if (scope.workspace && !scope.route) v.inputs.ghRepo.set_value(scope.workspace+"/");
    if (!scope.route) {
      const name=v.data.bots.find((b)=>b.id===bot)?.name || "";
      if (/^[a-z0-9_-]{1,64}$/i.test(name)) v.inputs.ghHandle.set_value(name.toLowerCase());
    }
  }
  g.bot = bot || g.bot || v.bot?.id;
  g.page = page;
  g.review = null;
  if (v.data.features?.github === false) return;
  run(v, cx, "state", { includeLocal: true }, (r,c) => {
    g.state = r.value;
    if (scope?.expectedUser && scope.expectedUser!==g.state?.current?.userId) {
      g.error="サインイン中の GitHub アカウントが変わりました。もう一度選択してください。";
      g.state=null;
      return;
    }
    if (scope?.route && v.github === g) {
      const row = g.state.routes.find((r) => r.bot === bot && r.id === scope.route);
      if (!row || !row.enabled || scope.owner && row.owner!==scope.owner ||
          scope.repoId && row.repo_id!==scope.repoId || g.state.current && row.owner!==g.state.current.userId) {
        g.error = "この接続を保存した GitHub アカウントを確認してください。";
        g.state = null;
      } else if (g.state.current) {
        editRoute(g, v.inputs, row);
        if (scope.requesterOnly) beginPeople(v, g, c);
      }
    }
  });
}

function beginAssignment(v, g) {
  g.assign = true;
  g.destination = soleTaskBot(taskBotChoices(v.fleet.panels));
  v.inputs.ghBotQuery.set_value("");
}

function botPicker(v, g, choices) {
  const bar = col(4).child(small("担当")).child(field(v.inputs.ghBotQuery));
  const search = v.inputs.ghBotQuery.value().trim().toLowerCase();
  for (const panel of v.fleet.panels) {
    const rows = choices.filter((x) => x.panel === panel &&
      (panel.host.name+" "+x.bot.name).toLowerCase().includes(search));
    if (!rows.length) continue;
    const buttons = row(4).flex_wrap().child(small(panel.host.name));
    for (const x of rows)
      buttons.child(x.disabled ? small(x.bot.name+" · "+x.disabled) :
        button("gh-bot-"+panel.host.key+"-"+x.bot.id, x.bot.name,
          () => { if (!g.busy) g.destination=x.key; }, g.destination===x.key ? "selected" : "quiet"));
    bar.child(buttons);
  }
  return bar;
}

function sendTask(v, g, cx, chosen) {
  if (g.busy || g.destination !== chosen.key || !g.assign) return;
  const {panel, key, bot} = chosen;
  const origin = profileOrigin(panel);
  const valid = () => origin && JSON.stringify(origin)===JSON.stringify(profileOrigin(panel)) &&
    taskBotChoices(v.fleet.panels).some((x) =>
    x.key === key && x.panel === panel && !x.disabled);
  if (!valid()) {
    g.error = "担当の状態が変わりました。もう一度選んでください。";
    return;
  }
  const target = { botId:bot.id, url:v.inputs.ghLink.value(), note:v.inputs.ghNote.value() };
  const hash = JSON.stringify([key,target]);
  if (hash !== g.last) { g.request=nonce(); g.last=hash; }
  const rpc = panel.rpc;
  const request = g.request;
  const current = () => v.active && !v.closed && v.github===g && v.mode==="github" &&
    g.assign && g.destination===key && g.request===request &&
    v.inputs.ghLink.value()===target.url && v.inputs.ghNote.value()===target.note;
  const open = panel===v ? v.openReturnedChat({valid:()=>v.github===g}) : null;
  g.busy=true;
  g.error=g.notice="";
  cx.spawn(async (c) => {
    try {
      if (!current() || rpc!==panel.rpc || !valid()) throw Error("送信先が変わりました。");
      const result = await rpc.call("bots.github.send", { ...target, request, ...origin, ...panel.windowOrigin });
      if (!result.chat) throw Error("保存を確認できませんでした。");
      g.notice=panel.host.name+" の "+bot.name+" に依頼しました。";
      if (!current()) return;
      g.last=null;
      g.assign=false;
      v.inputs.ghNote.set_value("");
      if (result.errors?.length) v.error=result.errors.join(" / ");
      try {
        if (rpc!==panel.rpc || !valid()) return;
        if (open) open(result,c);
        else if (panel.mode==="home" && !panel.busy) v.fleet.activate(panel,c,result.chat);
      } catch { g.notice+=" 会話は一覧から開いてください。"; }
    } catch(e) {
      g.error=String(e);
    } finally {
      g.busy=false;
      c.notify();
    }
  });
}

function assignment(v, box, g, i) {
  const choices = taskBotChoices(v.fleet.panels);
  const chosen = choices.find((x) => x.key===g.destination && !x.disabled);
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
    .child(botPicker(v, g, choices))
    .child(field(i.ghNote, 3))
    .child(small("選んだボットの新しい会話に、リンクとメモを送ります。GitHub への投稿はありません。"));
  if (g.busy) card.child(small("処理中…"));
  else if (chosen)
    card.child(row().child(fill()).child(
      button("gh-send", chosen.panel.host.name+" · "+chosen.bot.name+" に送る",
        (c) => sendTask(v,g,c,chosen), "primary")));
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
  const canAssign = v.data.features?.bots !== false && taskBotChoices(v.fleet.panels).length > 0;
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
        if (g.assign) g.assign=false;
        else { beginAssignment(v,g); i.ghLink.set_value(""); }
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
            if (selected) g.assign=false;
            else beginAssignment(v,g);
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
            beginAssignment(v,g);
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

function beginPeople(v, g, cx) {
  v.inputs.ghUser.set_value("");
  const pick = g.picking = peoplePicker(g);
  pick.workspace=v.inputs.ghRepo.value().trim().split("/")[0].toLowerCase();
  cx.spawn(async (c) => {
    await c.sleep(1);
    if (v.active && v.mode === "github" && v.github === g && g.picking === pick) v.inputs.ghUser.focus();
  });
}

function expectedRoute(saved) {
  return saved ? { id: saved.id, repoId: saved.repo_id, handle: saved.handle,
    autoRun: saved.auto_run, autoPost: saved.auto_post, enabled: saved.enabled, members: saved.members } : null;
}

function pickPeople(v, box, g, i) {
  const pick = g.picking, { chosen, already, person, own, isOwner, used, workspace, total, limit, full } = peopleRows(g);
  box.child(field(i.ghUser)).child(small((pick.workspace ? "この組織　"+workspace : "この接続　"+used) + " / "+limit+"　ボット全体　" + total + " / 200"));
  const option = (u) => {
    const selected = pick.selected.some((x) => x.userId === u.userId);
    box.child(!selected && full ? small("@" + u.login + "　上限に達しました") :
      button("gh-pick-" + u.userId, (selected ? "✓ " : "＋ ") + "@" + u.login,
        () => { if (g.picking === pick) togglePerson(g, u); }, selected ? "selected" : "quiet"));
  };
  if (chosen.length) box.child(small("選択中"));
  for (const u of chosen) option(u);
  if (!pick.query) box.child(small("GitHub のユーザー名を入力してください。入力した名前で GitHub を検索します。"));
  else if (pick.loading) box.child(small("検索中…"));
  else if (pick.error) box.child(small(pick.error, theme().blocked))
    .child(button("gh-retry", "再試行", (c) => searchPeople(v,c)));
  else if (person) option(person);
  if (isOwner && !own) box.child(small("接続の所有者は追加できません。"));
  if (own || already.length) box.child(small("質問できる人"));
  if (own) box.child(small("@" + g.state.current.login + "　自分"));
  for (const u of already) box.child(small("@" + u.login));
  const actions = row().child(button("gh-close-pick", "キャンセル", (c) => {
    if (g.scope?.requesterOnly) g.scope.back(c);
    else g.picking = null;
  }));
  if (pick.selected.length && used <= limit && workspace<=limit && total <= 200)
    actions.child(button("gh-add-picked", pick.selected.length + " 人を追加", () => {
      if (g.picking !== pick || g.state.current.userId !== pick.owner) return;
      if (g.scope?.requesterOnly) {
        const saved = g.state.routes.find((r) => r.bot === g.bot && r.id === g.scope.route);
        if (!saved?.enabled || !g.origin || g.busy) return;
        g.review = { op:"link", params: { ...g.origin, requesterOnly:true, expectedRoute:expectedRoute(saved),
          expectedRevision:saved.bot_revision, userId:pick.owner, repo:saved.repo, botId:g.bot, handle:saved.handle, addMembers:pick.selected.slice() },
          text:saved.repo + " で次の人に質問を許可しますか？\n" +
            pick.selected.map(u => "@" + u.login).join("、") + "\n実行前に確認します。" };
      } else {
        g.undo=null;
        g.people.push(...pick.selected);
        g.picking = null;
      }
    }, "primary"));
  box.child(actions);
}

function grantReview(g, people, undo=false) {
  const saved=g.state.routes.find((r)=>r.id===g.scope?.route && r.bot===g.bot);
  if (!saved?.enabled || g.busy) return;
  const names=people.map((u)=>"@"+u.login).join("、");
  const before=g.people.slice();
  g.review={op:"link",params:{requesterOnly:true,expectedRoute:expectedRoute(saved),
    expectedRevision:saved.bot_revision,userId:saved.owner,repo:saved.repo,botId:g.bot,handle:saved.handle,
    ...(undo?{addMembers:people,undo:true}:{members:[]})},
    text:saved.repo+"　"+(undo?names+" に再びアクセスを許可しますか？":
      before.map((u)=>"@"+u.login).join("、")+" を外し、自分だけにしますか？"),
    saved(result){
      if (result.route!==saved.id || !Array.isArray(result.members)) return;
      saved.members=result.members;
      g.people=result.members.slice();
      g.undo=undo?null:before;
      g.retry=null;
    }};
}

function repositories(box,g) {
  const groups=groupedRepos(g.state.installations,linkedAccounts(g.state));
  if (!groups.length) return;
  box.child(small("この実行先で登録したリポジトリ"));
  for (const {name,repos,account} of groups) {
    const key=name+":"+(account?.userId || "");
    const label=name+(account?"　@"+account.login:"");
    if (repos===null) { box.child(small(label+"　全リポジトリ")); continue; }
    const open=g.openOrg===key;
    box.child(button("org-"+key,(open?"⌄ ":"› ")+label+"　"+repos.length+" 件",()=>{g.openOrg=open?"":key;}));
    if (open) for (const repo of repos) box.child(small(repo).pl(12));
  }
}

function connect(v, box, g, i) {
  const s = g.state;
  if (!s) {
    if (g.busy) box.child(small("GitHub を確認中…"));
    return;
  }
  if (g.complete) {
    box.child(title("GitHub に接続しました")).child(small(g.complete.repo))
      .child(small("Issue または PR のコメントで次のように呼びかけてください。"))
      .child(small("@herdr-pod "+g.complete.handle+" レビューしてください"))
      .child(small("コードの push には "+v.host.name+" の Git ログインを使います。"))
      .child(button("gh-done","完了",(cx)=>g.scope.back(cx),"primary"));
    return;
  }
  if (g.scope && v.githubWait?.surface===g) {
    const w=v.githubWait;
    if (w.done) {
      box.child(small("接続の確認ができました。")).child(button("gh-resume","続ける",(c)=>showWait(v,c,w)));
      return;
    }
    box.child(small((w.repo?"GitHub のアクセス権を確認しています。":"GitHub のサインインを待っています。")+"実行先　"+v.host.name))
      .child(small(w.repo?w.repo+"　"+(w.status || "確認中…"):w.previous?"実行先で gh auth switch などを使い、別のアカウントを選んでください。":
        "実行先で gh auth login を実行してください。"))
      .when(!!v.githubWait.error,(el)=>el.child(small(v.githubWait.error,theme().blocked)))
      .child(row().child(button("gh-minimize","縮小",(cx)=>g.scope.back(cx)))
        .child(button("gh-stop-wait","待機を中止",(c)=>{
          clearWait(v);
          if (w.afterUnlink) g.scope.back(c);
        })));
    return;
  }
  if (s.current) {
    if (g.scope?.requesterOnly && g.picking) {
      box.child(small(v.host.name + "  ·  " + i.ghRepo.value()));
      return pickPeople(v,box,g,i);
    }
    box
      .child(small(v.host.name+"  ·  gh で @"+s.current.login+"（ID "+s.current.userId+"）として接続中"));
    if (!g.scope?.route) {
      repositories(box,g);
      if (g.scope && !g.scope.expectedUser) {
        const accounts=linkedAccounts(s);
        if (accounts.length<=1 && accounts.some(a=>a.userId===s.current.userId)) {
          box.child(button("gh-replace","このアカウントの接続を解除して切り替える",()=>{
            if (g.busy || g.picking) return;
            const routes=s.routes.filter(r=>r.owner===s.current.userId && r.enabled && !r.archived);
            const bots=[...new Set(routes.map(r=>r.bot))];
            const names=[...new Set(routes.filter(r=>!r.paused).map(r=>r.name))];
            const revision=accounts.find(a=>a.userId===s.current.userId)?.connectionRevision;
            if (!revision) {g.error="実行先の Pod を更新して接続を確認してください。";return;}
            g.review={op:"unlink",params:{userId:s.current.userId,expectedBots:bots,connectionRevision:revision},
              text:v.host.name+" の @"+s.current.login+" の全リポジトリとの接続と受信一覧を削除して、別のアカウントに切り替えますか？"+
                (names.length?"\n稼働中のボット　"+names.join("、"):"")+
                "\n会話と投稿は残ります。途中で取り消しても接続は戻りません。",
              saved(result,c) {
                if (result.ok!==true) return;
                v.reload(c);
                startWait(v,c,g,null,true);
              }};
          }));
        }
        box.child(button("gh-other",accounts.length?"接続を残して別のアカウントを追加":"別のアカウントを使う",(cx)=>startWait(v,cx,g)));
      }
      if (g.scope?.expectedRepository) box.child(small((g.scope.newAccess?"新しい接続先　":"アクセスを確認しました　")+g.scope.repo,theme().done));
      if (g.scope?.workspace) {
        const existing=s.routes.filter((r)=>r.enabled && r.bot===g.bot && inWorkspace(r.repo,g.scope.workspace));
        box.child(small("依頼された組織　"+g.scope.workspace+
          (existing.length?"　接続済み "+existing.length+" 件":"")));
      }
    } else if (!g.scope.requesterOnly) {
      box.child(button("gh-add-repository","別のリポジトリを追加",(c)=>{
        if (g.busy || g.rpc!==v.rpc || JSON.stringify(g.origin)!==JSON.stringify(profileOrigin(v))) return;
        openGitHub(v,c,"connect",g.bot,{back:g.scope.back,expectedUser:s.current.userId});
      }));
    }
    box.child(line())
      .child(title("リポジトリと呼び名"))
      .child(
        row()
          .child(g.scope?.route ? clip(i.ghRepo.value()) : field(i.ghRepo).flex_1())
          .child(field(i.ghHandle).flex_1()),
      )
      .child(
        small("呼びかけの例　@herdr-pod " + (i.ghHandle.value().trim() || "mina") + " レビューしてください"),
      )
      .child(small("コードの push には "+v.host.name+" の Git ログインを使います。"));
    if (g.scope && !g.scope.route && !g.scope.expectedRepository) box.child(
      button("gh-access-wait","アクセス権の反映を待つ",(cx)=>{
        const repo=i.ghRepo.value().trim();
        if (!inWorkspace(repo,g.scope.workspace)) {g.error="指定した組織の owner/repo を確認してください。";return;}
        if (g.people.length || g.level || g.picking) {g.error="アクセス権の確認後に依頼者と自動実行を設定してください。";return;}
        startWait(v,cx,g,repo);
      }).tooltip("実行先の gh で指定したリポジトリを定期的に確認します。登録には別途確認が必要です。"));
    box.child(line())
      .child(title("質問できる人"))
      .child(small("依頼できる人は自分と追加した人です。追加した人の依頼は実行前に確認します。"));
    if (g.picking) return pickPeople(v, box, g, i);
    box.child(button("gh-add-people", "＋ 追加", (cx) => {
      if (g.busy || g.picking) return;
      beginPeople(v, g, cx);
    }, "raised"));
    for (const p of g.people)
      box.child(
        button("gh-member-" + p.userId, "@" + p.login + " を外す", () => {
          g.people = g.people.filter((u) => u !== p);
        }),
      );
    const saved=s.routes.find((r)=>r.bot===g.bot && r.id===g.scope?.route);
    if (g.people.length) box.child(button("gh-only-me","自分だけにする",()=>{
      if (saved && JSON.stringify(saved.members)===JSON.stringify(g.people)) grantReview(g,[]);
      else {g.undoDraft=g.people.slice();g.people=[];}
    }));
    else if (!g.busy && g.undoDraft?.length) box.child(button("gh-undo-draft","元に戻す",()=>{
      g.people=g.undoDraft;g.undoDraft=null;
    }));
    else if (!g.busy && g.undo?.length) box.child(button("gh-undo","元に戻す　"+g.undo.map((u)=>"@"+u.login).join("、"),
      ()=>grantReview(g,g.undo,true)));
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
              if (!inWorkspace(i.ghRepo.value().trim(),g.scope?.workspace)) {
                g.error = g.scope?.workspace ? g.scope.workspace+" のリポジトリを指定してください。" :
                  "リポジトリを owner/repo の形式で入力してください。";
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
              const origin = profileOrigin(v);
              if (!origin) { g.error = "接続先を開き直してください。"; return; }
              const saved = s.routes.find((r) => r.bot === b.id && r.id === g.scope?.route);
              const config = {
                ...origin,
                expectedRoute: expectedRoute(saved), expectedRevision:saved?.bot_revision,
                userId: s.current.userId,
                expectedRepository:g.scope?.repo?.toLowerCase()===i.ghRepo.value().trim().toLowerCase()
                  ? g.scope.expectedRepository:undefined,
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
  } else {
    box.child(small(loginMessage(v.host.name,s)));
    if (s.gh==="signed-out") box.child(small("接続すると GitHub のユーザー名と数値 ID をこの実行先に保存します。"))
      .child(button("gh-wait","サインインを待つ",(cx)=>startWait(v,cx,g),"primary"));
    box.child(button("gh-try-state","再試行",(cx)=>openGitHub(v,cx,g.page,g.bot,g.scope)));
  }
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
                  userId: m.owner,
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
                  (g.state?.accounts.find((a)=>a.userId===m.owner)?.login || m.owner) +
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
    : g.scope?.requesterOnly ? name + " に質問できる人"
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
        if (!g.busy && !g.review && v.githubWait?.surface!==g && g.rpc===v.rpc && JSON.stringify(profileOrigin(v))===JSON.stringify(g.origin))
          openGitHub(v,c,g.page,g.bot,g.scope);
      }).tooltip("接続状態を再取得"),
    )
    .child(
      button(
        "gh-home",
        g.scope ? "×" : v.fleet.shortcut ? "閉じる" : v.fleet.settings ? "設定に戻る" : "会話に戻る",
        (c) => {
          if (g.scope && g.busy) return;
          if (g.scope) {if (v.githubWait?.surface===g) clearWait(v);g.scope.back(c);}
          else v.dismiss();
        },
      ).tooltip(g.scope ? "連携に戻る" : "閉じる")
       .when(!!g.scope,(el)=>el.track_focus(v.connectorBackFocus).on_key_down((e,c)=>{
         if (e.keystroke==="enter" && !g.busy) {
           if (v.githubWait?.surface===g) clearWait(v);
           g.scope.back(c);c.stop_propagation();c.notify();
         }
       })),
    );
  body.child(header);
  if (v.data.features?.github === false)
    return body.child(small("GitHub 連携はオフです。「Mods 設定」の「連携」で有効にできます。"));
  if (!g.origin || g.rpc!==v.rpc || JSON.stringify(profileOrigin(v))!==JSON.stringify(g.origin) ||
      g.scope && !v.data.bots.some((b)=>b.id===g.bot && !b.archived && !b.shareViewer))
    return body.child(small("実行先とボットを確認して開き直してください。",theme().blocked));
  if (g.error) body.child(small(g.error, theme().blocked));
  if (g.retry && !g.busy && !g.review) body.child(button("gh-retry-save","保存を再試行",()=>{
    g.review=g.retry;
    g.retry=null;
  }));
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
              if (g.busy || g.review!==a || v.github!==g) return;
              g.review = null;
              g.retry=null;
              run(v,c,a.op,a.params,(result,cx)=>{
                if (!g.scope || v.github!==g || v.mode!=="github") return;
                if (a.saved) return a.saved(result,cx);
                if (a.op==="link" && !g.scope.route) g.complete=result;
                else if (a.op==="link") g.scope.back(cx,result);
              },a);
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


function waitKey(v) {
  return v.key("github-login");
}

function clearWait(v) {
  const item=v.githubWait;
  v.githubWait=null;
  if (!item) return;
  try {
    if (JSON.parse(localStorage.getItem(waitKey(v)) || "null")?.ticket===item.ticket)
      localStorage.removeItem(waitKey(v));
  } catch {}
}

function startWait(v,cx,g,repo=null,afterUnlink=false) {
  if (!g.scope || g.busy && !afterUnlink || g.rpc!==v.rpc || !g.origin || JSON.stringify(g.origin)!==JSON.stringify(profileOrigin(v))) return;
  clearWait(v);
  const item={waiting:true,ticket:nonce(),bot:g.bot,environment:g.origin.expectedEnvironment,root:g.origin.expectedRoot,
    previous:g.state.current?.userId || null,workspace:g.scope.workspace || "",started:Date.now(),
    ...(repo?{repo}:{})};
  if (g.scope.route) {
    const row=g.state.routes.find(r=>r.id===g.scope.route && r.enabled && r.bot===g.bot);
    if (!row) {g.error="接続を選び直してください。";return;}
    Object.assign(item,{route:row.id,owner:row.owner,savedRepoId:row.repo_id,requesterOnly:!!g.scope.requesterOnly});
  }
  if (afterUnlink) item.afterUnlink=true;
  if (repo) item.before=(g.state.installations || []).filter(i=>
    i.repositories?.some(r=>r.fullName.toLowerCase()===repo.toLowerCase()));
  const record=setupRecord(item,g.origin,v.data.bots);
  if (!record) {g.error="接続を選び直してください。";return;}
  try {
    localStorage.setItem(waitKey(v),JSON.stringify(record));
    item.stored=true;
  } catch {}
  item.scope=g.scope;
  item.surface=g;
  item.handle=v.inputs.ghHandle.value();
  v.githubWait=item;
  followWait(v,cx,item);
}

function showWait(v,c,item) {
  if (v.githubWait!==item || v.closed || v.offline || !v.active ||
      !setupRecord(item,profileOrigin(v),v.data.bots)) return;
  let scope=item.scope || {workspace:item.workspace,back:()=>v.dismiss(),
    ...(item.route?{route:item.route,owner:item.owner,repoId:item.savedRepoId,requesterOnly:item.requesterOnly}:{})};
  if (item.repo) scope={...scope,repo:item.repo,expectedUser:item.previous,expectedRepository:item.repoId,newAccess:item.newAccess};
  if (item.nextUser) scope={...scope,expectedUser:item.nextUser};
  if (item.done) clearWait(v);
  openGitHub(v,c,"connect",item.bot,scope);
  if (item.handle) v.inputs.ghHandle.set_value(item.handle);
  item.surface=v.github;
}

function followWait(v,cx,item) {
  const origin=profileOrigin(v), rpc=v.rpc;
  const latest=()=>{
    if (!item.stored) return true;
    try { return JSON.parse(localStorage.getItem(waitKey(v)) || "null")?.ticket===item.ticket; }
    catch {return true;}
  };
  const active=()=>v.githubWait===item && !v.closed && v.rpc===rpc && !item.done && latest() &&
    (item.repo || Date.now()-item.started<600000) &&
    !v.offline && JSON.stringify(profileOrigin(v))===JSON.stringify(origin) &&
    v.data.features?.github!==false && !!setupRecord(item,origin,v.data.bots);
  const changed=(c)=>{
    v.error="接続が変わりました。アカウントとリポジトリを選び直してください。";
    if (v.github && v.github===item.surface) v.github.error=v.error;
    clearWait(v);
    c.notify();
  };
  cx.spawn(async(c)=>{
    while (active()) {
      try {
        if (item.repo) {
          const view=await rpc.call("bots.github.access",{...origin,repo:item.repo,botId:item.bot,userId:item.previous});
          if (!active()) break;
          if (view.status==="ready" && view.installations[0]?.repositories?.[0]?.fullName.toLowerCase()===item.repo.toLowerCase()) {
            item.repoId=view.installations[0].installationId;
            item.newAccess=item.before && installationKey(item.before)!==installationKey(view.installations);
          } else item.status=view.status==="ip_blocked"?"組織の IP 許可リストで接続が拒否されました。":
            view.status==="forbidden"?"アクセス権がありません。組織の設定を確認してください。":
            "リポジトリが見つからないか、まだ閲覧できません。";
        } else {
          const result=await rpc.call("bots.github.local",origin);
          if (!active()) break;
          if (result.gh==="signed-in") {
            const status=await rpc.call("bots.github.state",{includeLocal:true,...origin});
            if (!active()) break;
            const current=status.value?.current;
            if (item.route && (!status.value?.routes?.some(r=>r.id===item.route && r.enabled &&
                r.bot===item.bot && r.owner===item.owner && r.repo_id===item.savedRepoId) ||
                current && current.userId!==item.owner)) return changed(c);
            if (current && current.userId!==item.previous) item.nextUser=current.userId;
          }
        }
        if (item.repoId || item.nextUser) {
          clearWait(v);
          item.done=true;
          v.githubWait=item;
          c.notify();
          const {mode,connectors,github}=v;
          await c.sleep(1400);
          if (item.stored) try {
            if (localStorage.getItem(waitKey(v))) {
              if (v.githubWait===item) {v.githubWait=null;v.githubWaitLoaded=false;}
              c.notify();
              return;
            }
          } catch {}
          if (mode!==v.mode || connectors!==v.connectors || github!==v.github) return;
          if (v.githubWait===item && v.rpc===rpc && (v.mode==="home" && v.bot?.id===item.bot ||
              v.mode==="connectors" && v.connectors?.botId===item.bot && (!v.connectors.busy || v.connectors.reading) &&
                !v.connectors.add && !v.connectors.remove && !v.connectors.detail ||
              v.mode==="github" && v.github===item.surface && !v.github.busy && !v.github.review))
            showWait(v,c,item);
          c.notify();
          return;
        }
        item.error="";
      } catch (e) {
        if (active() && item.repo) {
          try {
            const status=await rpc.call("bots.github.state",{includeLocal:true,...origin});
            const current=status.value?.current;
            if (active() && current && current.userId!==item.previous) return changed(c);
          } catch {}
        }
        item.error=String(e);
      }
      if (!active()) break;
      c.notify();
      await c.sleep(item.error || Date.now()-item.started>=120000?30000:item.repo?3000:15000);
    }
    if (v.githubWait===item && !item.done && !v.closed) {
      if (v.offline || v.rpc!==rpc || !latest()) {
        v.githubWait=null;
        v.githubWaitLoaded=false;
      } else {
        if (latest() && !item.repo && Date.now()-item.started>=600000) {
          v.error="サインインの時間を超えました。もう一度お試しください。";
          if (v.github && v.github===item.surface) v.github.error=v.error;
        }
        clearWait(v);
      }
      c.notify();
    }
  });
}

// Only an explicitly requested wait survives a restart. Never store a login
// URL, token, draft or callback. Restoring a wait cannot enable a connector.
export function resumeGitHub(v,cx) {
  if (v.closed || v.offline || v.rail || v.nav || !v.active || !profileOrigin(v)) return;
  if (v.githubWait && (!setupRecord(v.githubWait,profileOrigin(v),v.data.bots) || v.data.features?.github===false))
    clearWait(v);
  if (v.data.features?.github===false) {
    if (!v.githubWaitLoaded) {
      v.githubWaitLoaded=true;
      try {readSetupReturn(localStorage,waitKey(v),profileOrigin(v),[]);} catch {}
    }
    return;
  }
  if (v.githubWait || v.githubWaitLoaded) return;
  v.githubWaitLoaded=true;
  try {
    const {item,expired}=readSetupReturn(localStorage,waitKey(v),profileOrigin(v),v.data.bots);
    if (expired) v.error="サインインの時間を超えました。もう一度お試しください。";
    if (!item) return;
    item.stored=true;
    v.githubWait=item;
    followWait(v,cx,item);
  } catch {}
}

export function githubPill(v) {
  const item=v.githubWait;
  if (!item || v.offline || v.mode==="github" && v.github===item.surface || v.confirm ||
      !setupRecord(item,profileOrigin(v),v.data.bots)) return null;
  const bot=v.data.bots.find((b)=>b.id===item.bot);
  return row(4).px(8).flex_wrap()
    .child(button("gh-wait-show",bot.name+"　GitHub "+(item.done?"接続を続ける":item.error?"確認中にエラー":item.repo?"権限の反映待ち":"サインイン待ち"),
      (c)=>showWait(v,c,item),"raised"))
    .child(button("gh-wait-end","終了",()=>clearWait(v)));
}
