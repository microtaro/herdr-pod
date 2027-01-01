import { profileOrigin, sameEditor, skillSelection, skillRows, skillOpener, skillSourcesForHost, scanSkills } from "./profile.js";
import { environment } from "./project-environment.js";
import { projectFieldChange, taskSelection, matchesTaskSelection, selectedMembers, toggleRepository, currentProject as current, flushFields, leaveProject, projectInfo } from "./project-values.js";
import { projectHosts, writeProjectHost, sharedHosts, mirrorProject, mergeProjectDraft, projectWarningKey, setProjectWarning } from "./project-values.js";
import { InputState } from "gpui-base";
import { spaces, pickFolder, exec } from "herdr";
import { hostPath } from "./host.js";
import { changeControl } from "./setting-changes.js";
import { button, card, clip, col, field, fill, form, row, small, theme, title } from "./ui.js";

export {leaveProject, projectInfo};
const leaf = (path) => path.split(/[\\/]/).filter(Boolean).pop() || path;
const input = (placeholder, value = "") => InputState.new({ placeholder, value });
export function projectChoices(v) {
  const projects=v.data.projects || [];
  const choices=projects.filter((p)=>!p.hiddenAt).map((p)=>({folder:p.root,id:p.id||p.root,name:p.name,icon:p.icon,badgeColor:p.badgeColor}));
  for (const s of spaces())
    if (v.matchesSpace(s) && s.folder && !projects.some((p)=>p.root===s.folder) && !choices.some((x) => x.folder === s.folder)) choices.push(s);
  return choices.sort((a,b)=>a.name.localeCompare(b.name));
}
function allSources(v) {
  const paths = projectChoices(v).map((s) => s.folder);
  for (const p of v.data.projects || []) for (const m of p.members) paths.push(m.path);
  return [...new Set(paths)];
}
export function projectHome(v, body, b) {
  if (!b.project) return;
  const p = v.data.projects?.find((x)=>x.root===b.project);
  if (!p) return;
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
    for (const m of p.members.slice(0,4)) names.child(small(m.name).tooltip(m.path).px(4).bg(theme().raised).rounded(4));
    if (p.members.length>4) names.child(small("＋"+(p.members.length-4)));
    list.child(names);
    const vars=p.config?.environmentNames || [];
    const secrets=Object.keys(p.config?.secretDeclarations || {});
    list.child(small("環境変数　"+(vars.slice(0,5).join("、")||"なし")+(vars.length>5 ? " ＋"+(vars.length-5) : "")));
    list.child(small("シークレット　"+(secrets.length ? (b.projectGrantCount||0)+" / "+secrets.length+" 許可" : "なし")));
    if (p.instructionsPath) list.child(small("指示　"+p.instructionsPath));
    list.child(button("bot-manage-project", "ボット設定で管理", (c) => v.loadEditor(c, "project")));
    list.child(
      button("open-project-settings", "プロジェクト設定を開く", (c) => v.loadEditor(c, "repositories")),
    );
    for (const t of p.tasks || [])
      list.child(
        button("task-" + t.id, t.branch, (c) => {
          const chat = v.data.chats.find((x) => x.cwd === t.path && x.bot === b.id && x.kind === "chat");
          if (chat) v.select(c, chat.id);
          else if (profileOrigin(v)) v.requestOpenChat(c, "chat.new", { ...profileOrigin(v), bot: b.id,
            title: t.branch, task: t.id, expectedProject:p.id });
        }).tooltip(t.path),
      );
    box.child(list);
  }
  body.child(box);
}
export function projectGrants(v,body) {
  const link=v.data.projects?.find((p)=>p.root===v.inputs.project.value());
  if (!link || link.root!==v.profile?.project) return;
  const grants=v.profile.projectSecretGrants || [];
  const names=Object.keys(link.config?.secretDeclarations || {});
  if (names.length) body.child(small("シークレットの許可（常駐実行には渡りません。単発実行は未対応です）"));
  names.forEach((name,n)=>{
    const on=grants.includes(name);
    body.child(button("grant-project-"+n,(on ? "☑ " : "☐ ")+name,(c)=>{
      if (v.controlQueue.saving || !sameEditor(v) || v.profile?.project!==link.root) return;
      changeControl(v,c,{projectSecretGrants:on ? grants.filter((k)=>k!==name) : [...grants,name]});
    }));
  });
}

function save(v,cx,d,members,options={},all=false,notice="") {
  if (!current(v,d) || v.busy || d.environment?.pending || d.mcp?.pending || d.conflicts?.length) return;
  if (d.saving) {
    d.afterSave=(c)=>save(v,c,d,members.map((m)=>projectInfo(v,d.root).members.find((x)=>x.path===m.path)||m),options,all,notice);
    return;
  }
  const origin=profileOrigin(v);
  if (!origin) {v.error="接続先を確認してください。"; return;}
  const p=projectInfo(v,d.root);
  if (p.revision!==d.revision || p.id!==d.id) {v.error="設定を読み直してください。"; return;}
  const rows=members.map((m)=>{
    const n=p.members.findIndex((x)=>x.path===m.path);
    return n<0 ? m : {...m,defaultRemote:d.rows[n].remote.value().trim(),baseBranch:d.rows[n].base.value().trim()};
  });
  const data={...origin,root:d.root,expectedProject:d.id,revision:d.revision,name:p.name,members,...options};
  if (all) Object.assign(data,{name:d.name.value().trim(),instructionsPath:d.instructions.value().trim(),
    icon:d.icon.value().trim()||null,badgeColor:d.color||null,members:rows});
  v.request(cx,"project.save",data,(result)=>{
    if (!current(v,d)) return;
    const latest=projectInfo(v,d.root);
    if (latest.revision>result.revision || result.root!==d.root && latest.revision) return;
    v.data.projects=[...(v.data.projects || []).filter((x)=>x.root!==d.root && x.root!==result.root),
      {...result,tasks:p.tasks,taskCount:p.taskCount}];
    if (v.popup==="project-admission") v.projectAdmission.root=result.root;
    else if (result.root!==d.root) v.inputs.project.set_value(result.root);
    const sameRows=result.members.length===d.rows.length && result.members.every((m,n)=>m.path===p.members[n]?.path);
    if (sameRows) {
      d.revision=result.revision;
      d.id=result.id;
      d.baseline=result;
      for (const field of d.fields) {
        if (field.key!=="name") field.id=result.members.find((m)=>m.path===field.path)?.id;
      }
      d.add=false;
      if (options.hiddenAt) d.undoHide=options.hiddenAt;
    } else {
      v.projectDraft=null;
      prepareProject(v,result.root);
    }
    if (notice && v.projectDraft?.root===result.root) v.projectDraft.note=notice;
  });
}

export function prepareProject(v, root=v.inputs.project.value()) {
  if (!root) return;
  const p=projectInfo(v,root);
  const prev=v.projectDraft;
  if (prev && prev.root===root && prev.id===p.id && prev.revision===p.revision && prev.editor===v.editorOrigin) return;
  const d=v.projectDraft={
    root:p.root, id:p.id, revision:p.revision, editor:v.editorOrigin, mode:v.mode,
    name:input("プロジェクト名",p.name), instructions:input("例　AGENTS.md",p.instructionsPath || ""),
    icon:input("文字または絵文字",p.icon||""),color:p.badgeColor ?? null,
    path:input("実行先の絶対パス"), branch:input("ブランチ名"),
    baseline:p, fields:[], pending:new Set(), conflicts:[],
    task:prev?.root===root && prev.id===p.id && prev.editor===v.editorOrigin ? prev.task : null,
    createRow:(m)=>({selected:true,remote:input("origin",m.defaultRemote||""),
      base:input("デフォルト",m.baseBranch||"")}),
  };
  const bind=(field)=>{
    d.fields.push(field);
    const autosave=(_,cx)=>{
      if (!current(v,d) || !d.fields.includes(field) || d.conflicts.length) return;
      const latest=projectInfo(v,d.root);
      if (!d.saving && latest.revision===d.revision && latest.id===d.id && !projectFieldChange(latest,field)) return;
      d.pending.add(field);
      flushFields(v,d,cx);
    };
    field.state.on("submit",autosave);
    field.state.on("blur",autosave);
  };
  d.bindRow=({path,id},row)=>{
    bind({path,id,key:"defaultRemote",state:row.remote});
    bind({path,id,key:"baseBranch",state:row.base});
  };
  bind({key:"name",state:d.name});
  d.rows=p.members.map(d.createRow);
  d.rows.forEach((row,i)=>d.bindRow(p.members[i],row));
}

function draft(v,p,body) {
  const d=v.projectDraft;
  if (d?.hostSetup?.pending && current(v,d)) {
    body.child(small("処理中…"));
    return null;
  }
  const key=projectWarningKey(v,p), warnings=v.projectWarnings?.get(key);
  if (warnings) {
    for (const message of warnings.values()) body.child(small(message,theme().blocked));
    body.child(button("project-warning-dismiss","案内を閉じる",()=>{
      if (v.projectWarnings.get(key)===warnings) v.projectWarnings.delete(key);
    }));
  }
  if (d?.root===p.root && d.id===p.id && d.editor===v.editorOrigin &&
      (d.revision===p.revision || d.environment?.undo || d.environment?.entry || d.environment?.pending || d.saving)) return d;
  body.child(button("reload-project","設定が変更されました。読み直す",()=>{
    const latest=projectInfo(v,p.root);
    if (d && current(v,d) && latest.id && latest.id===d.id && latest.revision>d.revision &&
        (d.environment || d.hostSetup) && !d.conflicts.length) {
      if (d.environment?.pending || d.environment?.entry || d.hostSetup?.pending || d.saving) return;
      mergeProjectDraft(d,latest);
      d.environment=d.hostSetup=null;
      return;
    }
    prepareProject(v,p.root);
  }));
  return null;
}

function projectServers(v, body, d) {
  const fetch = (cx, change) => {
    const origin=profileOrigin(v);
    if (!current(v,d) || !origin || v.busy || d.mcp?.pending) return;
    const state=d.mcp={pending:true, rpc:v.rpc};
    const params={ ...origin, root:d.root, expectedProject:d.id, revision:d.revision, action:"list", ...change };
    cx.spawn(async (c)=>{
      try {
        const response=await state.rpc.call("project.mcp",params);
        if (!current(v,d) || d.mcp!==state || state.rpc!==v.rpc) return;
        state.result=response;
        if (change) {
          state.notice=change.name+(change.enabled ? " をオンにしました。" : " をオフにしました。");
          v.reload(c);
        }
      } catch(error) {
        if (current(v,d) && d.mcp===state) state.error=String(error);
      } finally {
        state.pending=false;
        if (!v.closed) c.notify();
      }
    });
  };
  const state=d.mcp;
  body.child(button("project-mcp", "MCP サーバー"+(state ? "  ⌄" : "  ›"), (cx)=>{
    if (!state) fetch(cx);
    else if (!state.pending) d.mcp=null;
  }));
  if (!state) return;
  const panel=card().child(small(v.host.name+"　·　このプロジェクトの接続"));
  body.child(panel);
  if (state.pending) {panel.child(small("更新中…"));return;}
  panel.child(button("mcp-refresh",state.error?"再試行":"再読み込み",(cx)=>fetch(cx)));
  if (state.error) panel.child(small(state.error,theme().blocked));
  if (state.notice) panel.child(small(state.notice));
  if (!state.result) return;
  const {servers,version,affected}=state.result;
  if (!servers.length) panel.child(small("プロジェクト用の接続は未登録です。ボット別の接続は「ツール」で確認できます。"));
  else panel.child(small("共通の接続を許可したボットに反映します。個別の設定が優先されます。"));
  for (const [i,server] of servers.entries()) {
    const {name,detail,enabled}=server;
    panel.child(row().child(clip(name+"　"+detail)).child(fill()).child(
      button("project-server-"+i,enabled?"オン":"オフ",()=>{
        state.confirm=server;
      },enabled?"selected":"quiet")));
    if (state.confirm===server) {
      const who=affected.map((b)=>b.name).join("、") || "現在なし";
      panel.child(small(name+(enabled?" をオフ":" をオン")+"にしますか？　対象　"+who))
        .child(row().child(button("project-server-back","戻る",()=>{state.confirm=null;}))
          .child(button("project-server-save","変更する",(c)=>{
            if (d.mcp===state) fetch(c,{action:"switch",version,name,enabled:!enabled});
          },"primary")));
    }
  }
}

export function repositories(v,body,page,root=v.inputs.project.value()) {
  if (!root) return;
  const latest=projectInfo(v,root),d=draft(v,latest,body);
  if (!d) return;
  // While Undo is available a newer snapshot can contain different rows.
  const p=d.revision===latest.revision ? latest : d.baseline;
  if (d.hostSetup) return hostSettings(v,body,d,p);
  if (d.conflicts.length) {
    body.child(small("別の画面で同じ項目が変更されました。入力を確認してください。",theme().blocked));
    for (const [i,conflict] of d.conflicts.entries()) {
      const {label,state,removed,latest:value}=conflict;
      const notice=card().child(small(label+(removed ? "（解除済み）" : "　保存済み　"+(value || "既定"))));
      if (removed) notice.child(field(state));
      const accept=()=>{d.conflicts=d.conflicts.filter((x)=>x!==conflict); v.error="";};
      const actions=row().child(button("project-restore-"+i,removed ? "入力を破棄" : "保存済みに戻す",()=>{
        if (!removed && state) state.set_value(value);
        else if (!removed) d.color=value;
        accept();
      }));
      if (!removed) actions.child(button("project-keep-"+i,"入力を残す",accept));
      body.child(notice.child(actions));
    }
  }
  const append=(c,paths,scan=null)=>{
    if (!current(v,d)) return;
    const seen=new Set(p.members.map((m)=>m.path));
    const additions=[];
    for (const path of paths) {
      if (!path || seen.has(path)) continue;
      seen.add(path);
      const linked=v.data.projects.find((x)=>x.root===path);
      const name=linked?.name;
      const collision=name && [...p.members,...additions].some((x)=>x.name?.toLowerCase()===name.toLowerCase());
      additions.push({path,...(!collision && name && !/[\\/:*?"<>|]/.test(name) ? {name} : {})});
    }
    const limit=scan?.truncated ? "　検索は100件で止まりました。" : "";
    if (additions.length) save(v,c,d,[...p.members,...additions],{},false,
      scan ? additions.length+"件のリポジトリを追加しました。"+limit : "");
    else d.note="新しい追加先はありません。"+limit;
  };
  const header=row().child(title("リポジトリとフォルダー")).child(small(String(p.members.length))).child(fill());
  body.child(header.child(button("member-add","＋ 追加",()=>{if (!v.busy) d.add=!d.add;},"raised")));
  body.child(small("次の作業で使う場所を選べます。作成済みの作業フォルダーは維持されます。"));
  if (d.add) {
    const menu=card();
    if (!v.host.machine) {
      menu.child(button("member-disk","ディスクからリポジトリまたはフォルダーを追加",(cx)=>{
        const ticket=d.ticket={};
        cx.spawn(async (c)=>{
          try {
            const dir=await pickFolder({prompt:"リポジトリまたはフォルダーを追加"});
            if (dir && d.ticket===ticket && d.add && current(v,d)) append(c,[hostPath(dir,v.host)]);
          } catch (e) {if (current(v,d)) v.error=String(e);}
          c.notify();
        });
      }));
      if (p.members[0].git===false) menu.child(button("member-scan","フォルダー内を検索",(cx)=>{
        if (!current(v,d) || !profileOrigin(v)) return;
        v.request(cx,"project.inspect",{root,...profileOrigin(v)},(r,c)=>{
          if (!current(v,d) || !d.add || r.root!==root) return;
          c.spawn(async (next)=>{await next.sleep(0);if (d.add) append(next,r.nested,r);next.notify();});
        });
      }));
    }
    menu.child(small("GitHub リポジトリを接続（未対応）"));
    const paths=allSources(v).filter((path)=>!p.members.some((m)=>m.path===path));
    if (paths.length) menu.child(button("member-existing","既存のリポジトリをリンク  ›",()=>{d.existing=!d.existing;}));
    if (d.existing) paths.forEach((path,n)=>menu.child(
      button("member-link-"+n,projectInfo(v,path).name,(cx)=>append(cx,[path])).tooltip(path)));
    menu.child(row().child(field(d.path).flex_1())
      .child(button("member-by-path","追加",(cx)=>append(cx,[d.path.value().trim()]))));
    body.child(menu);
  }
  if (d.syncSuccess) body.child(small("宣言を共有しました。"));
  if (d.note) body.child(small(d.note));
  if (d.saving) body.child(small("保存中…"));
  else if (d.pending.size) body.child(row()
    .child(button("retry-project","保存を再試行",(c)=>flushFields(v,d,c)))
    .child(button("cancel-field","編集を取り消す",()=>{
      for (const field of d.pending) {
        const m=p.members.find((x)=>x.path===field.path);
        field.state.set_value(field.key==="name" ? p.name : m?.[field.key]||"");
      }
      d.pending.clear(); d.afterSave=null; v.error="";
    })));
  const cards=col().id("project-cards").max_h(330).overflow_y_scrollbar();
  p.members.forEach((m,n)=>{
    const r=row(5).child(clip(m.name).font_semibold()).child(small(m.git===false?"フォルダー":m.git?"Git":"")).child(fill());
    if (!n) r.child(small("初期",theme().accent));
    else r.child(button("unlink-"+n,"解除",(cx)=>save(v,cx,d,p.members.filter((x)=>m.id ? x.id!==m.id : x.path!==m.path)))
      .tooltip("このプロジェクトから外す"));
    const el=card().gap(4).child(r).child(clip(m.path).tooltip(m.path));
    if (m.git!==false) el.child(row(6).child(small("リモート")).child(field(d.rows[n].remote).flex_1())
      .child(small("ベースブランチ")).child(field(d.rows[n].base).flex_1()));
    cards.child(el);
  });
  body.child(cards);
  body.child(form("プロジェクト名",d.name)).child(form("指示ファイル（初期リポジトリ内の相対パス、任意）",d.instructions));
  const colors=row(4).flex_wrap();
  ["#3b82f6","#e06a8a","#54b594","#9c83dc","#dc8a49"].forEach((color,n)=>{
    colors.child(button("badge-"+n,small(d.color===color?"◉":"●",color),()=>{d.color=color;}));
  });
  body.child(row().child(field(d.icon).flex_1()).child(button("clear-icon","リセット",()=>d.icon.set_value("")))).child(colors);
  const actions=row().flex_wrap().child(button("save-project","設定を保存",(cx)=>save(v,cx,d,p.members,{},true),"primary"));
  if (page) actions.child(button("open-task","ワークツリーを作成する",(c)=>{if (!leaveProject(v,c,()=>page(v,"task"))) page(v,"task");}));
  body.child(actions);
  if (p.revision) {
    if (v.mode==="projects" && !d.conflicts.length) {
      body.child(button("project-host","ホストと作業場所　›",(cx)=>{
        if (!current(v,d) || d.saving || d.pending.size || d.environment?.entry || d.environment?.pending ||
            d.mcp?.pending || v.busy || d.revision!==p.revision || projectInfo(v,d.root).revision!==p.revision) return;
        if (d.instructions.value().trim()!==(p.instructionsPath||"") || d.icon.value().trim()!==(p.icon||"") ||
            (d.color ?? null)!==(p.badgeColor ?? null) || d.fields.some(f=>projectFieldChange(p,f))) {
          d.note="先に変更した設定を保存してください。";
          return;
        }
        const state=d.hostSetup={path:input("実行先の絶対パス",p.root),
          base:input("空欄で既定の場所",p.worktreeBasePath||""),kind:p.members[0].git ? "git":"folder",pending:true};
        cx.spawn(async c=>{
          try { state.hosts=await projectHosts(v); }
          catch(error) { state.error=String(error); }
          finally { state.pending=false; c.notify(); }
        });
      }));
    }
    if (!d.conflicts.length) environment(v,body,d);
    projectServers(v,body,d);
    body.child(button("project-hidden",p.hiddenAt ? (d.undoHide===p.hiddenAt ? "元に戻す" : "候補に表示") : "候補から隠す",
      (cx)=>save(v,cx,d,p.members,{hiddenAt:p.hiddenAt ? null : Date.now()})));
    if (d.removing) {
      body.child(small(v.host.name+" の登録だけを削除します。ファイルと作業場所（"+(p.taskCount ?? p.tasks?.length ?? 0)+" 件）は残ります。"));
      body.child(row().child(button("project-cancel-remove","戻る",()=>{d.removing=false;}))
        .child(button("project-confirm-remove","登録を削除",(cx)=>{
          if (!current(v,d) || !profileOrigin(v) || d.environment?.pending || d.mcp?.pending || d.saving ||
              d.revision!==latest.revision || d.id!==latest.id || d.conflicts.length) return;
          v.request(cx,"project.remove",{root,expectedProject:p.id,revision:p.revision,expectedTaskCount:p.taskCount,...profileOrigin(v)},()=>{
            if (!current(v,d)) return;
            v.data.projects=v.data.projects.filter((x)=>x.root!==root);
            v.projectDraft=null;
            if (v.popup==="project-admission") v.projectAdmission.root="";
            if (v.mode==="new" && v.inputs.project.value()===root) {
              v.inputs.project.set_value(""); v.projectChoice=null;
            }
          });
        },"warn")));
    } else body.child(button("project-remove","プロジェクトを削除…",()=>{d.removing=true;},"warn"));
  }
}
export function taskForm(v, body) {
  const root = v.inputs.project.value();
  if (!root) return;
  const p=projectInfo(v,root), d=v.projectDraft;
  if (!d || d.root!==root || d.id!==p.id || d.editor!==v.editorOrigin) {
    body.child(small("登録が変更されました。プロジェクトを選び直してください。"));
    return;
  }
  const base=(value)=>input("デフォルト",value);
  const task=d.task ??= taskSelection(d.baseline,base);
  const active=()=>sameEditor(v) && v.projectDraft===d && v.editorOrigin===d.editor &&
    v.mode===d.mode && v.editorPage==="task" && v.inputs.project.value()===root && d.task===task;
  const currentTask=()=>active() && matchesTaskSelection(task,projectInfo(v,root));
  // Environment Undo may keep the settings draft alive across revisions.
  // Neither stale controls nor a pending live-folder confirmation can submit it.
  if (!matchesTaskSelection(task,p)) {
    body.child(small("設定が変わりました。追加された Git は選択されません。"));
    body.child(button("reload-task-members","作業先を選び直す",()=>{
      if (!active()) return;
      const latest=projectInfo(v,root);
      if (latest.id!==d.id) return;
      d.task=taskSelection(latest,base,task);
      d.collapsed=false;
    }));
    return;
  }
  const {rows}=task;
  body.child(
    row(10)
      .child(col(4).flex_1().child(small("プロジェクト")).child(clip(p.name)))
      .child(col(4).flex_1().child(small("実行先")).child(clip(v.host.name))),
  );
  body.child(form("名前", d.branch));
  if (p.worktreeBasePath) body.child(clip("作業場所の基点　"+p.worktreeBasePath).tooltip(p.worktreeBasePath));
  const git=p.members.filter((m)=>m.git);
  const count=p.members.filter((m,n)=>m.git && rows[n].selected).length;
  const overrides=p.members.filter((m,n)=>m.git && rows[n].selected && rows[n].base.value().trim()!==(m.baseBranch||"")).length;
  if (git.length && (p.members.length>1 || !count)) {
    const label=git.length>1 ? "リポジトリ　"+count+" / "+git.length : "ベースブランチ　"+count;
    body.child(button("task-members",label+(overrides ? "　変更 "+overrides : git.length===1 ? "　既定" : "")+(d.collapsed?" ›":" ⌄"),
      ()=>{d.collapsed=!d.collapsed;}));
    if (!d.collapsed) p.members.forEach((m,n)=>{
      if (!m.git) return;
      const state=rows[n];
      const r=row(5).child(button("task-select-"+n,(state.selected?"☑ ":"☐ ")+m.name+(n?"":"　初期"),
        ()=>{if (currentTask()) toggleRepository(p.members,rows,n);}));
      if (state.selected) r.child(field(state.base).flex_1());
      else r.child(small("対象外"));
      body.child(r);
    });
  }
  if (p.members.some((m)=>m.git===false)) body.child(small("通常フォルダーの共有ファイルは元の場所に反映されます。"));
  if (git.length && (!count || p.members[0].git && !rows[0].selected)) {
    body.child(small(p.members[0].git ? "初期リポジトリを選んでください。" : "Git を1件以上選んでください。"));
    return;
  }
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
        if (!currentTask() || !profileOrigin(v)) return;
        const members=selectedMembers(p.members,rows);
        const origin=profileOrigin(v);
        const run = (c) => currentTask() &&
          v.requestOpenChat(
            c,
            "project.task",
            {
              root,
              revision: p.revision,
              expectedProject: p.id,
              branch: d.branch.value().trim(),
              previewLive: true,
              ...origin,
              members,
              agent: d.agent,
              bot: v.profile.id,
            },
            {
              onResult(r) {
                if (!currentTask()) return;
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
              },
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
export function loadSkills(v, cx) {
  v.inputs.projectSearch.set_value("");
  const chosen = v.skillLinks || v.profile.skillProjects || [];
  scanSkills(v, cx, skillSourcesForHost(v.data.projects || [], projectChoices(v), chosen));
}

const unavailable = {
  missing: "プロジェクトが見つかりません", remote: "別のホスト", ssh: "SSH 接続先",
  wsl: "WSL の状態を確認できません", drive: "ドライブに接続できません", unread: "読み取れません",
};

function skillGroup(v, panel, scan, source, name, index, unlink) {
  const id = "skill-group-" + index;
  if (!scan.rows.has(id)) scan.rows.set(id, { open: false, all: false });
  const item = scan.rows.get(id);
  const { shown, search, toggle, total } = skillRows(source, item.query?.value(), item.all);
  const reason = unavailable[source.status];
  const label = name + "　" + (reason || (total ? total + " 件" : "スキルなし"));
  if (unlink && (!total || !source.skillsDir)) {
    panel.child(row().child(clip(label).tooltip(label)).child(button(id+"-unlink","解除",unlink)));
    return;
  }
  const head = row().child(button(id, clip(label), () => { item.open = !item.open; }).flex_1().tooltip(label));
  panel.child(head);
  if (!item.open) return;
  const box = card();
  if (search) {
    if (!item.query) {
      item.query = input("スキルを検索");
      item.query.on("change", (_, cx) => cx.notify());
    }
    box.child(field(item.query));
  }
  if (!shown.length) box.child(small(reason || (total ? "一致するスキルはありません。" : "スキルはありません。")));
  for (const skill of shown) {
    box.child(row().child(clip(skill.name)).child(small(skill.label || "")));
    box.child(small(skill.description || ""));
  }
  if (toggle) box.child(button(id+"-more", item.all ? "一部を表示" : "残り " + (total-5) + " 件を表示", () => {
    item.all = !item.all;
  }));
  if (source.skillsDir) {
    const line = row().child(clip(small(source.skillsDir)).tooltip(source.skillsDir));
    const folder = skillOpener(v, scan, source);
    if (folder) line.child(button(id+"-open", "フォルダーを開く", (cx) => cx.spawn(async (c) => {
      const current = skillOpener(v, scan, source);
      if (current?.path !== folder.path || current.command !== folder.command) return;
      try {
        const own = source === scan.own;
        const selectedKey = () => (v.skillLinks ?? scan.profile.skillProjects ?? [])
          .find(key => key === source.repoId || source.repoIds?.includes(key));
        const key = own ? null : selectedKey();
        if (!own && !key) return;
        const fresh = await v.rpc.call("bots.skillProjects.scan", {
          ...profileOrigin(v), botId: scan.profile.id, repoIds: own ? [] : [key],
          ...(own ? { ownOnly:true } : { projectsOnly:true }),
        });
        const entry = own ? fresh.own : fresh.projects?.find(p => p.folder === source.folder && p.skills?.length &&
          (p.repoId === key || p.repoIds?.includes(key)));
        if (skillOpener(v, scan, source)?.path !== current.path || (!own && selectedKey() !== key)) return;
        if (!entry || entry.skillsDirMissing || entry.skillsDir !== current.path || (!own && entry.status !== "local"))
          throw Error("スキルの場所が変わりました。再読み込みしてください。");
        const result = await exec(current.command, current.args, { on: null });
        if (result.code !== 0 && !(current.command === "explorer.exe" && result.code === 1))
          throw Error("スキルのフォルダーを開けませんでした。");
      } catch (error) {
        if (scan.current()) { v.error = String(error); c.notify(); }
      }
    })));
    if (unlink) line.child(button(id+"-unlink","解除",unlink));
    box.child(line);
  }
  panel.child(box);
}
export function skillSources(v, panel, profile) {
  const chosen = v.skillLinks || profile.skillProjects || [];
  const scan = v.skillScan;
  const query = v.inputs.projectSearch;
  if (!scan || scan.profile !== profile || scan.agent !== v.agent) {
    panel.child(small("読み込み中…").id("skills-loading").on_size_change((_, cx) => loadSkills(v, cx)));
    return;
  }
  const save = (c, source) => {
    if (v.profile !== profile || !sameEditor(v) || v.skillScan !== scan || v.editorPage !== "skills") return;
    const {next} = skillSelection(source, v.skillLinks || profile.skillProjects || [], v.host.machine);
    if (!next) return;
    v.skillLinks = next;
    changeControl(v, c, { skillProjects: next });
  };
  if (scan.own === undefined) panel.child(small("自身のスキルを読み込み中…"));
  else if (scan.own) skillGroup(v, panel, scan, scan.own, profile.name + " 自身のスキル", "own");
  if (scan.error) panel.child(small(scan.error, theme().blocked));
  if (!scan.projects) panel.child(small("プロジェクトを読み込み中…"));
  else {
    const seen = new Set();
    for (const key of chosen) {
      const source = scan.projects.find((s) => s.repoId === key || s.repoIds?.includes(key))
        || {repoId:key,name:leaf(key),status:"missing"};
      if (seen.has(source)) continue;
      seen.add(source);
      skillGroup(v,panel,scan,source,source.name,source.repoId,(cx)=>save(cx,source));
    }
  }
  panel.child(row().child(button("skill-sources", "＋ プロジェクトをリンク", () => {
    scan.picking = !scan.picking;
    query.set_value("");
    if (scan.picking) query.focus();
    else query.blur();
  })).child(fill()).child(small(chosen.length+" / 20"))
    .child(button("skill-refresh","↻",(cx)=>loadSkills(v,cx)).tooltip("再読み込み")));
  if (!scan.picking) return;
  const box = card().child(field(query));
  const q = query.value().trim().toLowerCase();
  let count = 0;
  for (const [n,m] of (scan.projects || []).entries()) {
    if (![m.name,m.repoId,m.folder,...(m.repoIds || [])].join(" ").toLowerCase().includes(q)) continue;
    count++;
    const { active, next } = skillSelection(m, chosen, v.host.machine);
    const description = unavailable[m.status] || (m.skills.length ? m.skills.length+" 件" : "スキルなし");
    const text = (active ? "☑ " : "☐ ")+m.name+"　"+description+(!next ? "　選択不可" : "");
    box.child(button("skill-source-"+n,text,(c)=>save(c,m)).tooltip(m.repoId));
  }
  if (!count) box.child(small(!scan.projects ? "読み込み中…" : !scan.projects.length ?
    "候補がありません。" : "検索に一致するプロジェクトはありません。"));
  panel.child(box);
}

function hostSettings(v,body,d,p) {
  const state=d.hostSetup;
  const active=()=>current(v,d) && d.hostSetup===state && d.revision===p.revision &&
    d.id===p.id && !v.busy && !d.saving;
  body.child(row().child(button("host-back","‹ 戻る",()=>{
    if (active() && !state.pending) d.hostSetup=null;
  })).child(title("ホストと作業場所")).child(clip(v.host.name)));
  if (state.error) body.child(small(state.error,theme().blocked));
  if (state.pending) return body.child(small("処理中…"));
  if (!state.hosts) return;
  const {source,others}=state.hosts;
  const propose=(label,change,peer)=>()=>{
    if (change.action!=="setup" && (state.path.value().trim()!==p.root ||
        state.base.value().trim()!==(p.worktreeBasePath||"") || state.kind!==(p.members[0].git ? "git":"folder"))) {
      state.error="先にホスト設定を保存してください。";
      return;
    }
    if (active() && !state.pending) state.confirm={label,change,peer};
  };
  if (state.confirm) {
    const confirm=state.confirm, {label,change,peer}=confirm;
    body.child(small(label)).child(row()
      .child(button("host-cancel","戻る",()=>{if(!state.pending)state.confirm=null;}))
      .child(button("host-confirm","確定",(cx)=>{
        const fresh=projectInfo(v,p.root);
        if (!active() || state.pending || state.confirm!==confirm || fresh.id!==p.id ||
            fresh.revision!==p.revision || !source.current()) return;
        state.pending=true;
        state.error="";
        const key=projectWarningKey(v,p), pairing="link-"+change.peerEnvironment;
        cx.spawn(async c=>{
          try {
            const otherChange={action:change.action,sharedProjectId:change.sharedProjectId,
              peerEnvironment:source.env,peerProject:p.id};
            if (change.action==="link") {
              await writeProjectHost(peer.host,peer.project,otherChange);
              setProjectWarning(v,key,pairing,peer.host.name+" にだけ登録しました。両方の設定を確認してください。");
              peer.host.panel.reload(c);
            }
            if (!active()) return;
            const saved=change.action==="sync" ? p : await writeProjectHost(source,p,change);
            if (change.action==="link") setProjectWarning(v,key,pairing,"");
            let note="ホスト設定を保存しました。", syncSuccess=false;
            if (change.action==="unlink") {
              note="この実行先で共有を解除しました。";
              try {
                if (!peer?.project) throw Error();
                await writeProjectHost(peer.host,peer.project,otherChange);
                peer.host.panel.reload(c);
              } catch { note+=" 相手側の登録を確認してください。"; }
            } else if (change.action==="link" || change.action==="sync") {
              const failed=await mirrorProject(v,saved,c);
              // Replace the previous attempt, including an automatic sync.
              setProjectWarning(v,key,"sync",failed.length ? "宣言を共有できなかった実行先　"+failed.join("、") : "");
              syncSuccess=!failed.length;
              note="";
            }
            if (!active() || !source.current()) return;
            // A change notification may have already moved this registration,
            // or a new project may have taken the old root in the meantime.
            const target=v.data.projects.find(x=>x.root===saved.root);
            const before=v.data.projects.find(x=>x.root===p.root);
            if (target?.id===saved.id && target.revision>=saved.revision) {
              if (target.revision>saved.revision) note+=(note?"　":"")+"別の画面で更新された最新の設定を表示しています。";
            } else if (before?.id===p.id && before.revision===p.revision &&
                (!target || target===before)) {
              v.data.projects=v.data.projects.map(x=>x===before ? saved : x);
            } else throw Error("設定を読み直してください。");
            v.projectAdmission.root=saved.root;
            v.projectDraft=null;
            prepareProject(v,saved.root);
            v.projectDraft.syncSuccess=syncSuccess;
            v.projectDraft.note=note;
            v.reload(c);
          } catch(error) {
            state.error=String(error);
            state.confirm=null;
          } finally { state.pending=false; if (!v.closed) c.notify(); }
        });
      },"primary")));
    return;
  }
  const kinds=row();
  for (const [value,label] of [["git","Git"],["folder","フォルダー"]])
    kinds.child(button("host-"+value,label,()=>{state.kind=value;},state.kind===value ? "selected":"quiet"));
  body.child(kinds).child(form("初期リポジトリまたはフォルダー",state.path))
    .child(form("新しい作業場所の基点（既存のフォルダー）",state.base))
    .child(button("host-save","ホスト設定を保存…",()=>{
      const path=state.path.value().trim(),worktreeBasePath=state.base.value().trim();
      const label=v.host.name+" の "+(state.kind==="git"?"Git":"フォルダー")+"　"+path+
        "　基点　"+(worktreeBasePath||"既定")+"。ファイルは移動しません。"+
        (path!==p.root || p.members[0].git!==(state.kind==="git") ? "初期リポジトリのリモートとブランチの指定を解除します。":"");
      propose(label,{action:"setup",kind:state.kind,path,worktreeBasePath})();
    },"primary"));
  if (p.members.length>1) body.child(title("他のメンバーの種類"));
  p.members.slice(1).forEach((member,index)=>{
    const kind=member.git ? "folder":"git", label=member.git ? "フォルダー":"Git";
    const change={action:"memberKind",memberId:member.id,memberPath:member.path,kind};
    const prompt=v.host.name+" の "+member.name+"（"+member.path+"）を "+label+" として登録し直します。"+
      "このメンバーのリモートとブランチの指定を解除します。ファイルは変更しません。";
    body.child(row().child(clip(member.name+"　"+(member.git ? "Git":"フォルダー")).tooltip(member.path))
      .child(fill()).child(button("host-member-"+(index+1),label+" に変更…",propose(prompt,change))));
  });
  body.child(title("別の実行先と宣言を共有"))
    .child(small("同じプロジェクトを選んでください。値・参照先・許可は各実行先で設定します。"));
  const peers=sharedHosts(v,p);
  if (peers.length) {
    body.child(clip("共通 ID　"+p.sharedProjectId).tooltip(p.sharedProjectId));
    peers.forEach(({env,id,name},i)=>{
      const host=others.find(h=>h.env===env),project=host?.projects?.find(x=>x.id===id);
      const paired=project?.sharedProjectId===p.sharedProjectId && project?.projectPeers?.[source.env]===p.id;
      body.child(row().child(clip(name+"　"+(project?.name||id)+(paired?"":"　未接続"))).child(fill())
        .child(button("host-unlink-"+i,"解除…",propose(name+" との宣言の共有を解除します。",
          {action:"unlink",sharedProjectId:p.sharedProjectId,peerEnvironment:env,peerProject:id},
          paired ? {host,project} : null))));
    });
    const removals=Object.entries(p.removedDeclarations || {}).flatMap(([key,r])=>{
      const targets=peers.filter(h=>r.targets?.[h.env]===h.id).map(h=>h.name);
      return targets.length ? [key+" → "+targets.join("、")] : [];
    });
    const retry=removals.length ? "　削除済みの宣言も照合します。"+removals.join("、") : "";
    body.child(button("host-sync","宣言を再送…",propose("現在の宣言を送ります。送信先　"+peers.map(h=>h.name).join("、")+retry,{action:"sync"})));
  }
  let n=0;
  for (const host of others) {
    if (p.projectPeers?.[host.env]) continue;
    for (const project of host.projects || []) {
      if (project.sharedProjectId && p.sharedProjectId && project.sharedProjectId!==p.sharedProjectId ||
          project.projectPeers?.[source.env] && project.projectPeers[source.env]!==p.id) continue;
      const sharedProjectId=p.sharedProjectId || project.sharedProjectId || p.id;
      const target=host.name+"　"+project.name;
      const names=[...peers.map(h=>h.name),host.name].join("、");
      body.child(button("host-link-"+n++,clip(target),propose(
        v.host.name+" の "+p.name+" と "+target+"（"+project.root+"）を結び付けます。共通 ID　"+
        sharedProjectId+"。宣言名・必須の有無・利用段階を共有します。送信先　"+names,
        {action:"link",sharedProjectId,peerEnvironment:host.env,peerProject:project.id},{host,project})).tooltip(project.root));
    }
  }
  if (!n) body.child(small("登録済みの Windows・WSL に追加できるプロジェクトがありません。"));
}
