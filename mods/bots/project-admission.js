import { InputState } from "gpui-base";
import { pickFolder } from "herdr";
import { hostPath } from "./host.js";
import { profileOrigin, sameEditor } from "./profile.js";
import { matchesProject } from "./project-values.js";
import { leaveProject, prepareProject, repositories } from "./projects.js";
import { button, card, clip, col, field, fill, form, row, scroll, small, theme, title } from "./ui.js";

const input = (placeholder) => InputState.new({ placeholder });

export function projectSettings(v,cx) {
  const origin=profileOrigin(v);
  if (!origin || v.busy || v.offline || !Array.isArray(v.data.projects)) {
    v.error="実行先の登録を読み直してください。";
    return;
  }
  v.editorOrigin={host:v.host.key,rpc:v.rpc,destination:JSON.stringify(origin)};
  v.editorPage="";
  v.projectDraft=null;
  v.mode="projects";
  beginAdmission(v,cx,null,true);
}

export function beginAdmission(v, cx, done, manage = false, selected = "") {
  const origin = profileOrigin(v);
  if (!origin || !sameEditor(v)) { v.error = "実行先を確認してください。"; return; }
  const a = v.projectAdmission = {
    origin, done, manage, rpc:v.rpc, editor:v.editorOrigin, step:manage ? "manage" : "start",
    path:input("実行先の絶対パス"), name:input("名前"), url:input("https://…"), search:input("検索"),
    git:true, kind:"git",
  };
  v.popup = "project-admission";
  v.error = "";
  v.editorFocus.focus();
  if (manage && v.mode!=="projects") {
    const first = v.data.projects.find((p) => p.root === selected) || v.data.projects[0];
    if (first) select(v, a, first.root);
  }
  a.name.on("submit", (event,c) => { if (!event.secondary && current(v,a)) submit(v,a,c); });
  a.path.on("submit", (_,c) => { if (current(v,a) && a.step==="start") inspect(v,a,c); });
  a.search.on("change", (_,c) => c.notify());
  if (!manage) checkGit(v,a,cx);
}

function current(v,a) {
  return v.popup === "project-admission" && v.projectAdmission === a && v.editorOrigin === a.editor &&
    sameEditor(v) && v.rpc === a.rpc && a.origin.expectedRoot === v.data.root &&
    a.origin.expectedEnvironment === v.data.environmentId;
}

function select(v, a, root) {
  a.root = root;
  v.projectDraft = null;
  prepareProject(v,root);
}

function run(v,a,cx,op,data,after) {
  if (!current(v,a) || a.saving || v.busy) return;
  const ticket = a.saving = {};
  a.error = "";
  cx.spawn(async (c) => {
    try {
      const result = await a.rpc.call(op,{ ...a.origin,...data });
      if (current(v,a)) {
        a.saving = false;
        after(result,c);
      }
    } catch (e) {
      if (current(v,a)) a.error = String(e);
    } finally {
      if (a.saving === ticket) a.saving = false;
      if (!v.closed && v.rpc===a.rpc) {
        if (op!=="project.inspect") v.reload(c);
        c.notify();
      }
    }
  });
}

function checkGit(v,a,cx) {
  run(v,a,cx,"project.inspect",{ capabilities:true },(r) => {
    a.git = !!r.git;
    a.kind = r.git ? "git" : "folder";
  });
}

function complete(v,a,result,c) {
  const p = result.project;
  if (!p?.root) throw Error("登録先を確認できません。");
  const other = v.data.projects.find((x) => x.root===p.root);
  if (other && (other.revision>p.revision || other.id && other.id!==p.id)) throw Error("登録が更新されました。もう一度選んでください。");
  v.data.projects = [...v.data.projects.filter((x) => x.root!==p.root),{...p,tasks:other?.tasks||[],taskCount:other?.taskCount}];
  if (a.manage) {
    a.step = "manage";
    a.search.set_value("");
    a.note = result.existing ? "登録済みのプロジェクトを開きました。" : "プロジェクトを追加しました。";
    select(v,a,p.root);
  } else {
    a.done(v,p.root,c);
    if (v.mode==="new") v.inputs.name.focus();
  }
}

function register(v,a,cx) {
  const root = a.scan.root;
  const existing = v.data.projects.find((p) => p.root===root);
  const request = { root, expectedProject:existing?.id, revision:existing?.revision || 0 };
  if (a.scan.nested?.length) request.nested = a.scan.nested.filter((x) => a.selected.has(x));
  run(v,a,cx,"project.register",request,(result,c) => complete(v,a,result,c));
}

function inspect(v,a,cx) {
  try {
    const root = hostPath(a.path.value().trim(),v.host);
    run(v,a,cx,"project.inspect",{root},(scan,c) => {
      a.scan = scan;
      a.selected = new Set(scan.nested);
      if (scan.git) register(v,a,c);
      else a.step = "review";
    });
  } catch (e) { a.error=String(e); }
}

function browse(v,a,cx) {
  if (a.saving || v.host.machine || !current(v,a)) return;
  const step=a.step;
  const attempt = a.attempt = {};
  cx.spawn(async (c) => {
    try {
      const dir = await pickFolder({ prompt:step==="start" ? "プロジェクトを追加" : "親フォルダーを選択" });
      if (dir && current(v,a) && step===a.step && attempt===a.attempt) {
        a.path.set_value(hostPath(dir,v.host));
        if (step==="start") inspect(v,a,c);
      }
    } catch (e) {
      if (current(v,a)) a.error=String(e);
    }
    c.notify();
  });
}

function submit(v,a,cx) {
  if (!["clone","create"].includes(a.step)) return;
  try {
    const parent = hostPath(a.path.value().trim(),v.host);
    const name = a.name.value().trim();
    if (!name) throw Error("名前を入力してください。");
    const kind = a.step==="clone" ? "clone" : a.kind;
    run(v,a,cx,"project.create",{ parent,name,kind,url:kind==="clone" ? a.url.value().trim() : undefined },
      (r,c) => complete(v,a,r,c));
  } catch (e) { a.error=String(e); }
}

export function admissionDialog(v, close) {
  const a=v.projectAdmission;
  if (!a || !current(v,a)) return card().child(small("実行先が変わりました。設定を開き直してください。"))
    .child(button("project-return","戻る",close));
  const leave=(c)=>{ if (!leaveProject(v,c,close)) close(); };
  const back = (c) => {
    if (a.saving || v.busy || leaveProject(v,c,back)) return;
    a.error = "";
    a.attempt = null;
    if (a.step==="manage" && a.root) a.root="";
    else if (a.step==="start" && a.manage) a.step="manage";
    else if (["start","manage"].includes(a.step)) close();
    else a.step="start";
    v.editorFocus.focus();
  };
  const head=row().child(button("project-back","‹ 戻る",back))
    .child(title(a.step==="manage" ? "プロジェクト設定" : "プロジェクトを追加")).child(fill())
    .child(small(v.host.name)).child(button("close-admission","×",leave));
  const body=scroll("project-admission");
  const panel=col().w_full().max_w(570).h(Math.max(200,Math.min(580,v.height-48)))
    .bg(theme().surface).rounded(12).p(14).shadow_lg().child(head).child(body);
  if (a.step==="manage") {
    if (a.root) {
      body.child(clip(a.root).flex_none().tooltip(a.root));
      repositories(v,body,null,a.root);
    } else {
      body.child(row().child(field(a.search).flex_1()).child(button("manage-add","＋ 追加",(cx)=>{
        a.step="start"; a.name.set_value(""); a.path.set_value(""); a.url.set_value(""); checkGit(v,a,cx);
      },"raised")));
      v.data.projects.forEach((p,n) => {
        if (matchesProject({...p,folder:p.root},a.search.value()))
          body.child(button("manage-"+n,(p.icon||"▤")+"  "+p.name+(p.hiddenAt ? "　非表示" : ""),()=>{
            select(v,a,p.root);
          }).tooltip(p.root));
      });
    }
    if (a.note) panel.child(small(a.note));
  } else if (a.step==="start") {
    if (!v.host.machine) body.child(button("browse-folder","フォルダーを選択…",(cx)=>browse(v,a,cx),"primary"));
    body.child(row().child(field(a.path).flex_1()).child(button("check-folder","開く",(cx)=>inspect(v,a,cx))));
    if (a.git) body.child(button("project-clone","URL から複製",()=>{
      if (a.saving) return;
      a.step="clone"; a.url.focus();
    }));
    body.child(button("project-create","プロジェクトを新規作成",()=>{
      if (a.saving) return;
      a.step="create"; a.name.focus();
    }));
  } else if (a.step==="review") {
    body.child(small(a.scan.root)).child(small("通常のフォルダーです。配下の Git を選び、まとめて登録できます。"));
    if (a.scan.truncated) body.child(small("近い階層から100件を表示しています。ほかの場所はフォルダーを絞って検索してください。"));
    a.scan.nested.forEach((path,i)=>body.child(button("nested-"+i,(a.selected.has(path)?"☑ ":"☐ ")+path,()=>{
      if (a.selected.has(path)) a.selected.delete(path); else a.selected.add(path);
    })));
    panel.child(button("register-project","プロジェクトを追加",(cx)=>register(v,a,cx),"primary"));
  } else {
    if (a.step==="clone") body.child(form("リポジトリの HTTPS URL",a.url));
    body.child(form("名前",a.name));
    if (a.step==="create" && a.git) {
      const types=row();
      for (const type of ["git","folder"])
        types.child(button("kind-"+type,type==="git" ? "Git リポジトリ" : "フォルダー",()=>{a.kind=type;},
          type===a.kind ? "selected" : "quiet"));
      body.child(types);
    }
    body.child(form("親フォルダー",a.path));
    if (!v.host.machine) body.child(button("choose-parent","親フォルダーを選択…",(cx)=>browse(v,a,cx)));
    panel.child(button("submit-project",a.step==="clone" ? "複製して追加" : "プロジェクトを作成",(cx)=>submit(v,a,cx),"primary"));
  }
  if (a.saving || v.busy) panel.child(small("処理中…"));
  if (a.error || v.error) panel.child(small(a.error || v.error,theme().blocked));
  return panel;
}
