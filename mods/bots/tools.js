import { InputState } from "gpui-base";
import { profileOrigin, sameEditor, toolStateMatches } from "./profile.js";
import { connectionConfig, connectionName } from "./tool-input.js";
import { button, card, clip, field, fill, form, row, small, title, theme } from "./ui.js";

function box(placeholder, value = "", masked = false) {
  const input = InputState.new({ placeholder, value });
  if (masked) input.set_masked(true);
  input.on("change", (_, cx) => cx.notify());
  return input;
}
function secret(entry = {}) {
  return { key: box("名前",entry.key), value: box(entry.configured ? "保存済み" : "値",entry.value,true),
    configured:entry.configured, visible:false };
}
function fields(config = {}) {
  return { name:box("サーバー名",config.name), http:!config.command, url:box("https://",config.url),
    command:box("実行ファイル",config.command), args:(config.args || []).map((arg)=>box("引数",arg)),
    headers:(config.headers || []).map(secret), env:(config.env || []).map(secret) };
}
function release(rows) {
  for (const r of rows) { r.key.release(); r.value.set_value(""); r.value.release(); }
}
function resetFields(d) {
  for (const input of [d.name,d.url,d.command,...d.args]) input.release();
  release(d.headers);
  release(d.env);
}
export function closeTool(v) {
  const d = v.toolDraft;
  if (!d) return;
  resetFields(d);
  v.toolDraft = null;
  v.inputs.toolSource.set_value("");
}

function editTools(v, panel, state, d, request) {
  const buttons = row().child(title(d.before ? "接続を編集" : "ツールを追加")).child(fill());
  if (!v.busy) buttons.child(button("tool-close","キャンセル",()=>closeTool(v)));
  const formBox = card().child(buttons).child(small(d.agent+"　"+d.platform+"　"+d.folder));
  const source = v.inputs.toolSource;
  function apply(config) {
    resetFields(d);
    Object.assign(d, fields(config));
    d.expanded = true;
    d.pending = null;
    source.set_value("");
    d.warning = config.command ? "実行元と引数を確認してから、もう一度保存してください。" : "";
    d.name.focus();
  }
  function parse(cx) {
    const text = source.value();
    if (!text.trim() || v.busy) return;
    request(cx,"context",{source:text},(r) => {
      if (v.toolDraft !== d || source.value() !== text) return;
      if (!r.draft) { v.error="この実行先では貼り付け内容を確認できません。"; return; }
      if ((d.name.value() || d.url.value() || d.command.value() || d.headers.length || d.env.length || d.args.length))
        d.pending = r.draft;
      else apply(r.draft);
    });
  }
  if (!d.before) {
    formBox.child(form("サーバー URL またはコマンド",source,2));
    formBox.child(row().child(button("tool-parse","内容を確認",parse))
      .child(button("tool-advanced", d.expanded ? "詳細を閉じる" : "詳細を入力",()=>{d.expanded=!d.expanded;})));
    if (d.pending) formBox.child(small("編集中の詳細を貼り付けた内容に置き換えますか？"))
      .child(row().child(button("tool-paste-use","置き換える",()=>apply(d.pending)))
        .child(button("tool-paste-ignore","詳細を維持",()=>{d.pending=null;source.set_value("");})));
  }
  const conflict = connectionName(state,d.name.value(),d.before);
  if (d.expanded) {
    formBox.child(form("名前",d.name));
    if (conflict) formBox.child(small("同じ名前の接続があります。",theme().blocked))
      .child(button("tool-alternative",conflict+" を使う",()=>d.name.set_value(conflict)));
    if (!d.needsHeaders) formBox.child(row()
      .child(button("tool-url","URL",()=>{d.http=true;}, d.http ? "selected" : "quiet"))
      .child(button("tool-command","コマンド",()=>{d.http=false;}, d.http ? "quiet" : "selected")));
    if (d.http) {
      if (d.needsHeaders) formBox.child(small(d.url.value())).child(small("すべてのヘッダーの値を再入力してください。"));
      else formBox.child(form("URL",d.url));
    } else {
      formBox.child(form("実行ファイル",d.command));
      d.args.forEach((a,n)=>formBox.child(row().child(field(a).flex_1())
        .child(button("tool-arg-drop-"+n,"削除",()=>{d.args.splice(n,1); a.release();}))));
      if (d.args.length < 64) formBox.child(button("tool-arg-add","＋ 引数",()=>{
        const arg = box("引数"); d.args.push(arg); arg.focus();
      }));
    }
    const rows = d.http ? d.headers : d.env;
    formBox.child(small(d.http ? "ヘッダー" : "環境変数"));
    rows.forEach((r,n)=>{
      const line = row(4).child(d.needsHeaders ? clip(r.key.value()) : field(r.key).flex_1())
        .child(field(r.value).flex_1())
        .child(button("tool-visibility-"+n,r.visible ? "隠す" : "表示",()=>{
          r.visible=!r.visible; r.value.set_masked(!r.visible);
        }));
      if (!d.needsHeaders) line.child(button("tool-row-drop-"+n,"削除",()=>release(rows.splice(n,1))));
      formBox.child(line);
    });
    if (rows.length<64 && !d.needsHeaders) formBox.child(button("tool-row-add",d.http?"＋ ヘッダー":"＋ 環境変数",()=>{
      const r=secret(); rows.push(r); r.key.focus();
    }));
  }
  if (d.warning) formBox.child(small(d.warning,theme().blocked));
  if (v.busy) formBox.child(small("処理中…"));
  else if (!d.pending && (!d.needsHeaders || d.headers.every((r)=>r.value.value())))
    formBox.child(button("tool-save","保存",(cx)=>{
      if (!d.before && source.value().trim()) return parse(cx);
      if (!d.expanded) { d.expanded=true; d.name.focus(); return; }
      if (conflict) { d.name.focus(); return; }
      let config;
      try { config=connectionConfig(d); } catch(e) { v.error=String(e); return; }
      const save = (c) => {
        if (v.toolDraft !== d || v.busy || d.revision !== v.profile?.revision) return;
        request(c,d.before?"update":"add",d.before ? {name:d.before,version:d.version,config} : {config});
      };
      if (!config.command) return save(cx);
      v.confirm={message:"このコマンドをボットが起動できるようにします。実行元と引数を確認しましたか？\n"+config.command,save};
    },"primary"));
  panel.child(formBox);
}

export function openToolDraft(v, r, item) {
  closeTool(v);
  v.inputs.toolSource.set_value("");
  v.toolDraft={...fields(r.server),before:item?.name,version:r.version,expanded:!!item,
    agent:r.agent,folder:r.folder,platform:r.platform,revision:r.revision,needsHeaders:!!item?.needsHeaders};
  (item ? v.toolDraft.name : v.inputs.toolSource).focus();
}

export function login(v, cx, profile, name, current, report=(text)=>{v.checkResult=text;}) {
  if (!current() || v.toolLogin || v.busy) return;
  const rpc = v.rpc, target = { ...profileOrigin(v), botId:profile.id, name, revision:profile.revision };
  const attempt = v.toolLogin = { name, profile };
  const active = () => current() && v.toolLogin === attempt && v.rpc === rpc && !v.offline && !v.closed;
  report(null);
  cx.spawn(async (c) => {
    let request;
    try {
      if (!active()) return;
      const result = await rpc.call("bots.tools.connect", { ...target, login:true });
      if (!result.attemptId || result.bot !== profile.id) throw Error("サインインを開始できません。");
      request = { ...target, attemptId:result.attemptId };
      if (!active()) return;
      if (result.revision !== profile.revision || !/^https:\/\/[a-z0-9.-]+(?::[0-9]+)?(?:[/?]|$)/i.test(result.authorizationUrl))
        throw Error("認可ページの宛先を確認できません。");
      attempt.url = result.authorizationUrl;
      c.notify();
      for (let i=0; i<300 && active(); i++) {
        await c.sleep(2000);
        if (!active()) return;
        const row = await rpc.call("bots.tools.loginStatus", request);
        if (!active() || row.attemptId !== request.attemptId || row.bot !== profile.id) return;
        if (row.status !== "pending") {
          request = null;
          report(name + (row.status === "done" ? "　接続済み" : "　接続を確認できませんでした。"));
          return;
        }
      }
      if (active()) report("サインインの時間を超えました。");
    } catch (error) {
      if (active()) report(String(error));
    } finally {
      attempt.url = "";
      if (request) try { await rpc.call("bots.tools.cancelLogin",request); } catch (_) {}
      if (v.toolLogin === attempt) v.toolLogin = null;
      c.notify();
    }
  });
}

export function toolSettings(v, panel, profile, toggle) {
  const state = profile.toolState, revision=profile.revision, origin=profileOrigin(v);
  const editor = v.editorOrigin, rpc = v.rpc, agent=profile.agent, project=profile.project;
  const current = () => origin && sameEditor(v) && v.rpc === rpc && v.editorOrigin===editor && v.profile===profile &&
    v.editorPage==="tools" && profile.revision===revision && agent===profile.agent && project===profile.project &&
    JSON.stringify(origin)===JSON.stringify(profileOrigin(v)) && !v.controlQueue?.saving;
  function request(cx,op,params={},after) {
    if (!current() || v.busy) return;
    v.busy = true;
    v.error = "";
    cx.spawn(async (c) => {
      try {
        if (!current()) return;
        const r = await rpc.call("bots.tools."+op,{...origin,botId:profile.id,revision,...params});
        if (!current() || r.bot!==profile.id) return;
        if (r.revision !== revision && ["context","details","list"].includes(op)) {
          v.error="設定が変わりました。ボットの設定を開き直してください。";
          return;
        }
        if (op==="list" && !toolStateMatches(profile,r)) {
          v.error="所属または Agent が変わりました。設定を開き直してください。";
          return;
        }
        if (after) return after(r);
        closeTool(v);
        profile.revision=r.revision;
        profile.toolState=r;
        profile.toolError=null;
        profile.host_mcp=v.hostMcp=!!r.hostMcpServers;
        v.shareDraft=v.checkResult=null;
        if (v.connectorTool?.profile===profile && r.tool && ["add","update"].includes(op))
          v.connectorTool.back(c,r.tool);
      } catch (error) {
        if (current()) v.error = String(error);
      } finally {
        v.busy = false;
        if (v.rpc===rpc && !v.closed) v.reload(c);
        c.notify();
      }
    });
  }
  if (profile.toolError) panel.child(small(profile.toolError,theme().blocked));
  if (!toolStateMatches(profile,state)) {
    if (v.busy || v.controlQueue?.saving) panel.child(small("設定を確認中…"));
    else {
      const reload=(cx)=>request(cx,"list");
      panel.child(button("tool-reload","再読み込み",reload).on_size_change((_,cx)=>{
        if (current() && (v.toolRefresh?.profile!==profile || v.toolRefresh?.revision!==revision)) {
          v.toolRefresh={profile,revision};
          reload(cx);
        }
      }));
    }
    return;
  }
  if (v.toolDraft) return editTools(v,panel,state,v.toolDraft,request);
  function start(cx,item) {
    request(cx,item?"details":"context",item ? {name:item.name} : {},(r)=>{
      openToolDraft(v,r,item);
    });
  }
  if (typeof state.hostMcpServers === "boolean") {
    const host=card(), list=state.hostServers || [], enabled=list.filter((s)=>s.enabled);
    const control=row().child(clip("自分の MCP サーバー"));
    if (v.busy || v.controlQueue?.saving) control.child(small("処理中…"));
    else control.child(toggle("host-mcp",v.hostMcp,"共通の MCP サーバー",(cx)=>
      request(cx,"setHostMcpServers",{enabled:!v.hostMcp})));
    host.child(control).child(small(state.hostError || (list.length ? enabled.map((s)=>s.name).join("、") || "すべて無効" :
      "このホストにはまだ登録がありません。")));
    {
      host.child(button("manage-host-tools","管理",()=>{ v.showHostServers=!v.showHostServers; }));
      if (v.showHostServers) {
        host.child(small(v.host.name+"　"+state.agent+"　共通設定"));
        for (const s of list) host.child(small(s.name+(s.enabled?"":"　無効")));
        host.child(small("この実行先の共通設定は host.tools で変更できます。"));
      }
    }
    panel.child(host);
  }
  const own=state.own.filter((s)=>!s.managed);
  const list=card().child(row().child(title("MCP サーバー")).child(fill())
    .child(button("tool-reload","↻",(cx)=>request(cx,"list")).tooltip("再読み込み")));
  if (state.ownerError) list.child(small("Agent の MCP 設定を読み取れません。",theme().blocked));
  if (!own.length) list.child(small("このボット専用の接続はありません。"));
  function check(name) {
    if (!current() || v.checkingTool || v.busy) return;
    v.confirm={message:name ? name+" を起動してツールを確認しますか？" : "専用のローカルサーバーを起動して応答を確認しますか？",
      save:(c)=>{ if (current()) v.checkTool(c,profile,name); }};
  }
  for (const item of own) {
    const name=item.name, problem=state.problems.find((p)=>p.name===name);
    const label=row().child(clip(name));
    if (!item.remote && item.enabled) label.child(button("connect-"+name,problem?"再確認":"診断",()=>check(name)));
    label.child(button("details-"+name,item.needsHeaders?"再入力":"編集",(cx)=>start(cx,item)))
      .child(button("remove-"+name,"削除",(cx)=>request(cx,"remove",{name}),"warn"));
    list.child(label).child(small(item.detail));
    if (item.codexLogin && !v.host.machine && !v.host.wsl) {
      const attempt = v.toolLogin;
      if (!attempt) list.child(button("tool-login-"+name,"サインイン",()=>{
        v.confirm={ message:"この接続の認証をローカルの Codex で開始しますか？\n"+item.detail,
          save:(c)=>login(v,c,profile,name,current) };
      }));
      else if (attempt.profile === profile && attempt.name === name) {
        if (attempt.url) list.child(button("tool-login-open","認可ページを開く　"+attempt.url.split("/")[2],(cx)=>{
          if (current() && v.toolLogin === attempt && attempt.url) cx.open_url(attempt.url);
        }));
        else list.child(small("認可ページを取得しています…"));
        list.child(button("tool-login-cancel","サインインを中止",()=>{
          if (v.toolLogin === attempt) { v.toolLogin=null; attempt.url=""; }
        }));
      }
    }
    if (problem) list.child(small(problem.problem,theme().blocked));
    else if (!item.enabled) list.child(small("無効"));
    else if (item.remote && !v.checkResult?.startsWith(name+"　接続済み")) list.child(small("接続は未確認です。"));
  }
  for (const item of state.inherited) list.child(small(item.name+"　継承（読み取り専用）"));
  list.child(button("new-connection","＋ ツールを追加",(cx)=>start(cx),"raised"));
  if (v.checkingTool) list.child(button("cancel-check","診断を取り消す",(cx)=>v.cancelTool(cx)));
  else if (own.some((s)=>s.enabled && !s.remote)) list.child(button("check-all","ローカルの接続をまとめて診断",()=>check(null)));
  if (v.checkResult) list.child(small(v.checkResult));
  panel.child(list);
}
