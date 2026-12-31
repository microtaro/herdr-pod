import { InputState, TextareaState } from "gpui-base";
import { pickFiles, readTextFile, window as appWindow } from "herdr";
import { profileOrigin, sameEditor } from "./profile.js";
import { projectWarningKey, setProjectWarning, projectInfo } from "./project-values.js";
import { canDeleteVariable, variableBlur, mergeProjectDraft, finishVariable, dotenv, undoEnvironment, variableName, mirrorProject, sharedHosts } from "./project-values.js";
import { button, card, clip, field, fill, form, row, small, theme, title } from "./ui.js";

function current(v,d,e) {
  return v.projectDraft===d && d.environment===e && sameEditor(v) && v.rpc===e.rpc &&
    v.editorOrigin===e.editor && v.mode===e.mode && v.popup===e.popup &&
    v.editorPage===e.page && (!e.admin || v.projectAdmission?.root===d.root);
}

function update(v,d,e,cx,params,done) {
  if (!current(v,d,e) || e.pending || v.busy || d.saving) return;
  const origin=profileOrigin(v);
  if (!origin) { e.error="実行先を確認してください。"; return; }
  const ticket=e.pending={};
  const sharing=params.action==="declare" || params.action==="remove";
  if (sharing) d.syncSuccess=false;
  const key=sharing && projectWarningKey(v,d);
  e.error="";
  cx.spawn(async (c)=>{
    try {
      const result=await e.rpc.call("project.environment",{...origin,root:d.root,expectedProject:d.id,revision:d.revision,...params});
      if (!current(v,d,e)) return;
      const index=v.data.projects.findIndex((p)=>p.root===d.root);
      const old=v.data.projects[index];
      if (index<0 || result.project.root!==d.root || result.project.id!==d.id ||
          result.project.id!==old.id) throw Error("設定が変更されました。読み直してください。");
      if (result.project.revision<old.revision) {
        if (!sharing) throw Error("設定が変更されました。読み直してください。");
        const peers=sharedHosts(v,result.project);
        e.warning=peers.length ? "この実行先に保存後、設定が更新されました。宣言の未送信先　"+
          peers.map(h=>h.name).join("、")+"。最新の設定で再送してください。" : "";
        setProjectWarning(v,key,"sync",e.warning);
        e.pending=false;
        done?.(c);
        return;
      }
      mergeProjectDraft(d,result.project);
      v.data.projects[index]={...result.project,tasks:old.tasks,taskCount:old.taskCount};
      e.vars=result.envVars || {};
      e.secrets=result.secrets;
      e.ready=result.ready;
      if (sharing) {
        const failed=await mirrorProject(v,result.project,c);
        const warning=failed.length ? "この実行先に保存しました。宣言を共有できなかった実行先　"+failed.join("、") : "";
        setProjectWarning(v,key,"sync",warning);
        if (!current(v,d,e)) return;
        e.warning=warning;
      }
      e.pending=false;
      done?.(c);
    } catch (error) {
      if (current(v,d,e)) { e.error=String(error); e.after=null; }
    } finally {
      if (e.pending===ticket) e.pending=false;
      if (!v.closed) {
        if (params.action!=="list" && params.action!=="check") v.reload(c);
        c.notify();
      }
    }
  });
}

function begin(v,d,e,kind,key="") {
  if (e.pending || e.entry || !current(v,d,e)) return;
  const value=e.vars[key] || "";
  const multiline=kind==="paste" || (kind==="edit" && value.includes("\n"));
  const entry=e.entry={kind,key,multiline,
    name:InputState.new({placeholder:"NAME"}),
    value:(multiline ? TextareaState : InputState).new({value:kind==="edit" ? value : "",
      placeholder:kind==="paste" ? "NAME=value" : kind==="secret" || kind==="bind" ? "実行先の環境変数名" : "値"})};
  e.error=e.note="";
  if (kind==="bind") entry.value.set_value(e.secrets.find((s)=>s.name===key)?.hostEnv || "");
  const commit=(c,again=false)=>{
    if (!current(v,d,e) || e.entry!==entry || e.pending) return;
    const raw=entry.name.value().trim(), name=entry.key || raw.toUpperCase(), input=entry.value.value();
    const close=(next=c)=>finishVariable(entry,e,input,next);
    try {
      if (kind==="paste" || kind==="add" && /[=\n]/.test(raw)) {
        const {changes,skipped}=dotenv(kind==="paste" ? input : raw);
        const undo=undoEnvironment(e.vars,changes);
        update(v,d,e,c,{action:"write",changes},()=>{
          close(); e.undo=undo; e.note=Object.keys(changes).length+" 件追加、"+skipped+" 行除外";
        });
        return;
      }
      if (!variableName.test(name)) throw Error("名前は英字または _ から始め、英数字と _ で128文字以内です。");
      if (!entry.key && (Object.hasOwn(e.vars,name) || e.secrets.some((s)=>s.name===name))) throw Error("この名前は使用中です。");
      if (kind==="secret" || kind==="bind") {
        const bind=(next)=>update(v,d,e,next,{action:"bind",name,hostEnv:input.trim()},close);
        if (input && !input.trim()) throw Error("実行先の環境変数名を確認してください。");
        if (entry.key) return bind(c);
        update(v,d,e,c,{action:"declare",name},(next)=>{
          const latest=projectInfo(v,d.root);
          if (entry.value.value()!==input || entry.name.value().trim().toUpperCase()!==name ||
              input && (latest.id!==d.id || latest.revision!==d.revision)) {
            e.error="宣言を保存しました。参照は未設定です。入力を確認してからキャンセルし、最新の設定で関連付けてください。";
            return;
          }
          if (!input) return close();
          entry.key=name;
          entry.kind="bind";
          bind(next);
        });
        return;
      }
      if (kind==="edit" && (!Object.hasOwn(e.vars,name) || input===e.vars[name])) return close();
      update(v,d,e,c,{action:"write",changes:{[name]:input}},(next)=>{
        close(next);
        if (kind==="add" && again) begin(v,d,e,"add");
      });
    } catch(error) { e.error=String(error); }
  };
  entry.save=commit;
  entry.name.on("change",(_,c)=>{
    const raw=entry.name.value();
    if (!/[=\n]/.test(raw) && raw!==raw.toUpperCase()) entry.name.set_value(raw.toUpperCase());
    c.notify();
  });
  entry.name.on("submit",(_,c)=>{
    if (kind==="add" && /[=\n]/.test(entry.name.value())) commit(c); else entry.value.focus();
  });
  if (!multiline) entry.value.on("submit",(_,c)=>commit(c,true));
  if (kind==="edit") entry.value.on("blur",(_,c)=>{
    c.spawn(async (next)=>{
      await next.sleep(100);
      if (current(v,d,e)) { variableBlur(e,entry,next); next.notify(); }
    });
  });
  (key || kind==="paste" ? entry.value : entry.name).focus();
}

export function environmentKey(v,key,cx) {
  const d=v.projectDraft, e=d?.environment;
  if (!e?.entry || !current(v,d,e)) return false;
  if (key==="escape") {
    if (!e.pending) { e.entry=null; e.after=null; e.error=""; }
    return true;
  }
  if (e.entry.multiline && key===(appWindow()?.platform==="macos" ? "cmd-enter" : "ctrl-enter")) {
    e.entry.save(cx);
    return true;
  }
  return false;
}

export function environment(v,body,d) {
  if (d.environment && !current(v,d,d.environment)) d.environment=null;
  const e=d.environment;
  const open=(cx)=>{
    const next=d.environment={rpc:v.rpc,editor:v.editorOrigin,mode:v.mode,popup:v.popup,page:v.editorPage,
      admin:v.popup==="project-admission"};
    update(v,d,next,cx,{action:"list"});
  };
  body.child(button("project-env",e ? "シークレットと環境  ⌄" : "シークレットと環境  ›",(cx)=>{
    if (e?.entry?.kind==="edit") {
      e.after=()=>{d.environment=null;};
      if (!e.pending) e.entry.save(cx);
    } else if (e && !e.pending && !e.entry) d.environment=null;
    else if (!e) open(cx);
  }));
  if (!e) return;
  const box=card().child(title("環境変数")).child(small("通常の値は平文で保存します。秘密情報は下の欄で関連付けてください。"));
  if (!e.vars) {
    if (!e.pending) box.child(button("env-retry","再読み込み",open));
  } else {
    const choose=(cx,kind,key)=>{
      if (!e.entry) return begin(v,d,e,kind,key);
      if (e.entry.kind!=="edit" || e.entry.key===key) return;
      e.after=()=>begin(v,d,e,kind,key);
      if (!e.pending) e.entry.save(cx);
    };
    const variables=Object.entries(e.vars);
    variables.forEach(([key,value],i)=>{
      const line=row().child(small(key)).child(button("env-edit-"+i,clip(value || "空の値"),(c)=>choose(c,"edit",key)).flex_1());
      if (canDeleteVariable(e,key)) line.child(button("env-del-"+i,"削除",(cx)=>{
        if (!canDeleteVariable(e,key)) return;
        const changes={[key]:null}, undo=undoEnvironment(e.vars,changes);
        update(v,d,e,cx,{action:"write",changes},()=>{ e.undo=undo; });
      }));
      box.child(line);
    });
    if (!e.entry) {
      const add=row().flex_wrap().child(button("env-add","＋ 変数",()=>begin(v,d,e,"add")))
        .child(button("env-paste","まとめて追加",()=>begin(v,d,e,"paste")));
      if (!v.host.machine) add.child(button("env-import",".env を開く",(cx)=>{
        cx.spawn(async (c)=>{
          try {
            const [path]=(await pickFiles({prompt:".env を選択"})) || [];
            if (!path || !current(v,d,e)) return;
            const text=await readTextFile(path,{on:null});
            if (!current(v,d,e)) return;
            if (!text || text.length>131072) throw Error("ファイルの長さを確認してください。");
            if (e.pending || e.entry) return;
            begin(v,d,e,"paste");
            e.entry.value.set_value(text);
          } catch (error) { e.error=String(error); }
          c.notify();
        });
      }));
      box.child(add);
    }
    if (e.undo && !e.entry && !e.pending) box.child(button("env-undo","元に戻す",(cx)=>update(v,d,e,cx,e.undo,()=>{e.undo=null;})));
    box.child(title("シークレット")).child(small("登録先　"+v.host.name+"　·　"+(e.ready?"準備完了":"未設定の必須項目があります")));
    const peers=sharedHosts(v,d.baseline);
    if (peers.length) box.child(small("宣言の追加・削除だけを共有します。共有先　"+peers.map(h=>h.name).join("、")));
    e.secrets.forEach((s,i)=>{
      const item=card().child(small(s.name+"　"+(s.hostEnv||"未設定")+"　"+s.status));
      const actions=row().flex_wrap().child(button("env-bind-"+i,"関連付け",(c)=>choose(c,"bind",s.name)));
      if (s.hostEnv) actions.child(button("env-unbind-"+i,"参照を解除",(cx)=>update(v,d,e,cx,{action:"unbind",name:s.name})));
      actions.child(button("env-forget-"+i,"宣言を削除",()=>{e.confirm=s.name;}));
      if (e.confirm===s.name) item.child(small("この名前のボットの許可も取り消します。"))
        .child(row().child(button("env-return","戻る",()=>{e.confirm=null;}))
          .child(button("env-confirm","削除",(cx)=>update(v,d,e,cx,{action:"remove",name:s.name},()=>{
            e.confirm=null;
            if (v.profile?.project===d.root) {
              v.profile.projectSecretGrants=(v.profile.projectSecretGrants||[]).filter((name)=>name!==s.name);
              v.error="ボットの許可を更新しました。ボット設定を開き直してください。";
            }
          }),"warn")));
      else item.child(actions);
      box.child(item);
    });
    if (!e.entry) box.child(row().child(button("env-declare","＋ シークレット",()=>begin(v,d,e,"secret")))
      .child(button("env-check","準備を確認",(cx)=>update(v,d,e,cx,{action:"check"}))));
    const entry=e.entry;
    if (entry) {
      if (!entry.key && entry.kind!=="paste") box.child(form("名前",entry.name));
      else if (entry.key) box.child(small(entry.key));
      if (["secret","bind"].includes(entry.kind)) box.child(small("秘密の値は入力しないでください。新規では空欄のまま必須宣言だけ登録できます。"));
      box.child(field(entry.value,entry.multiline ? 5 : 1));
      box.child(row().child(button("env-cancel","キャンセル",()=>{ if (!e.pending) {e.entry=null; e.after=null; e.error="";} }))
        .child(fill()).child(button("env-commit","保存",(cx)=>entry.save(cx),"primary")));
    }
    if (e.note) box.child(small(e.note));
  }
  if (e.error) box.child(small(e.error,theme().blocked));
  if (e.pending) box.child(small("処理中…"));
  body.child(box);
}
