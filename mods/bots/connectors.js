import { openOverlay, shared, setShared } from "herdr";
import {
  icon,
  row,
  col,
  button,
  small,
  clip,
  scroll,
  title,
  field,
  avatar,
  fill,
  card,
  line,
  theme,
} from "./ui.js";
import { nonce } from "./model.js";
import { candidates, linkRequest, providers, registry, routeChange, organizationChanges, mcpApps, appAddress, sites, retryStep } from "./connector-catalog.js";
import { profileOrigin } from "./profile.js";
import { openToolDraft, login } from "./tools.js";
import { page as editorPage } from "./editor-parts.js";
import { openGitHub } from "./github.js";

function current(v,s) {
  return v.mode==="connectors" && v.connectors===s && !v.closed && !v.offline && s.rpc===v.rpc &&
    s.origin && s.host===v.host.key && JSON.stringify(s.origin)===JSON.stringify(profileOrigin(v)) &&
    v.data.bots.some((b)=>b.id===s.botId && !b.archived && !b.shareViewer);
}

function load(v, cx, s, op, params, selected) {
  if (s.busy || !current(v,s)) return;
  s.busy=true;
  s.reading=!op;
  s.error="";
  const read={botId:s.botId,...s.origin};
  if (!s.links) cx.spawn(async (c)=>{
    await c.sleep(200);
    if (current(v,s) && !s.links && s.busy) {s.delayed=true;c.notify();}
  });
  cx.spawn(async (c) => {
    try {
      if (!current(v,s)) return;
      if (op) {
        if (op==="bots.connection.set" && params.source==="github" && params.on) {
          for (const r of params.expectedRoutes || [{route:params.expectedRoute,id:params.id}]) {
            const link=s.links.find((l)=>l.route===r.route && l.userId===params.userId && !l.enabled);
            if (!link || link.installationId!==r.id) throw Error("接続をもう一度確認してください。");
            const check=await s.rpc.call("bots.github.access",{...read,userId:link.userId,repo:link.label});
            if (!current(v,s)) return;
            if (check.status!=="ready" || check.installations?.[0]?.installationId!==link.installationId)
              throw Error("接続時のアカウント、リポジトリとアクセス権を確認してください。");
          }
        }
        const result=await s.rpc.call(op,{...params,...s.origin});
        if (!current(v,s)) return;
        s.notice = op==="bots.connection.set" ? params.on ? "もう一度追加しました。依頼者は自分だけです。" : "接続を外しました。"
          : result.existing ? "この接続は追加済みです。" : result.link ? "連携を追加しました。" : "このボットから連携を外しました。";
        s.remove=s.detail=null;
        s.add=false;
        cancelSetup(s);
        v.reload(c);
      }
      const response=await s.rpc.call("bots.connectors.list",read);
      if (!current(v,s)) return;
      s.links=response.links;
      try {
        const state=await s.rpc.call("bots.tools.list",read);
        if (!current(v,s) || state.bot!==s.botId) return;
        applyTools(s,state);
        s.toolError="";
      } catch(e) {
        s.toolError=String(e);
      }
      if (!current(v,s)) return;
      if (selected) {
        s.detail=s.links.find((l)=>l.tool===selected);
        if (s.detail) {
          s.restore=s.detail.mod+"-"+s.detail.id;
          v.connectorBackFocus.focus();
        }
      }
      if (s.restore && !s.detail) {
        v.connectorRowFocus.focus();
        c.notify();
      }
      if (s.offer) {
        const offer=s.offer;
        s.offer=null;
        s.busy=false;
        openProvider(v,c,s,v.data.bots.find((b)=>b.id===s.botId),providers([])[0],null,offer);
      }
    } catch (error) {
      if (!current(v,s)) return;
      s.error=String(error);
      if (s.remove && (op==="bots.connection.set" || op==="bots.github.remove")) {
        if (op==="bots.github.remove") s.remove=null;
        try {
          const fresh=await s.rpc.call("bots.connectors.list",read);
          if (!current(v,s)) return;
          s.links=fresh.links;
          // Preserve locally owned MCP rows across a GitHub reconfirmation.
          if (s.tools) applyTools(s,s.tools);
          try {
            const state=await s.rpc.call("bots.tools.list",read);
            if (!current(v,s) || state.bot!==s.botId) return;
            applyTools(s,state);
            s.toolError="";
          } catch(e) {s.toolError=String(e);}
          if (!current(v,s)) return;
          if (op==="bots.github.remove") return;
          if (params.organization) {
            s.remove=organizationChanges(s.links,params.on).find(l=>l.change.userId===params.userId &&
              l.change.organization.toLowerCase()===params.organization.toLowerCase()) || null;
            return;
          }
          const target=s.links.find((l)=>l.enabled && l.route===params.expectedRoute && l.userId===params.userId &&
            l.installationId===params.id);
          s.remove=target || null;
          if (target) s.remove.change=routeChange(s.links,target,false);
        } catch { s.remove=null; }
      }
    } finally {
      s.busy=s.reading=false;
      c.notify();
    }
  });
}

export function openConnectors(v, cx, botId = v.bot?.id, offer=null) {
  if (v.rail) return v.openPanel("connectors");
  const from=v.mode==="edit"?"edit":"home";
  const s={botId,from,filter:"all",rpc:v.rpc,origin:profileOrigin(v),host:v.host.key,offer};
  v.connectors=s;
  v.mode="connectors";
  v.panel=1;
  v.menu=false;
  v.editorFocus.focus();
  v.inputs.connectorSearch.set_value("");
  if (botId && current(v,s)) return load(v,cx,s);
  const sharedView=()=>v.mode==="connectors" && v.connectors===s && !v.closed && !v.offline &&
    s.rpc===v.rpc && s.origin && s.host===v.host.key && v.data.features?.github!==false &&
    JSON.stringify(s.origin)===JSON.stringify(profileOrigin(v)) &&
    v.data.bots.some((b)=>b.id===botId && b.shareViewer && !b.archived);
  if (sharedView()) cx.spawn(async(c)=>{
    try {
      if (!sharedView()) return;
      const state=await s.rpc.call("bots.github.state",{sharedBotId:botId,...s.origin});
      if (!sharedView()) return;
      s.preview=state.value.installations.map((i)=>i.repositories===null ? i.accountLogin :
        i.repositories.map((r)=>r.fullName).join("、"));
    } catch { if (sharedView()) s.previewError="GitHub の接続を確認できません。"; }
    c.notify();
  });
}

function applyTools(s,state) {
  s.tools=state;
  s.links=s.links.filter((l)=>!l.tool);
  for (const tool of state.own.filter((t)=>t.remote && !t.managed))
    s.links.push({mod:"mcp:"+tool.name,tool:tool.name,id:tool.name,label:tool.name,
      externalId:tool.detail,codexLogin:tool.codexLogin,revision:state.revision});
}

function editTool(v,cx,s,link) {
  if (!current(v,s) || s.busy || v.busy || v.toolLogin) return;
  s.busy=true;
  s.error="";
  cx.spawn(async (c)=>{
    try {
      const profile=await s.rpc.call("profile",{...s.origin,bot:s.botId,toolSummary:true,requesterRoutes:true});
      if (!current(v,s) || profile.id!==s.botId) return;
      const item=link && profile.toolState?.own.find((r)=>r.name===link.tool && r.remote && !r.managed);
      if (link && (!item || link.revision!==profile.revision)) throw Error("設定が変わりました。もう一度開いてください。");
      const data=await s.rpc.call("bots.tools."+(item?"details":"context"),
        {...s.origin,botId:s.botId,revision:profile.revision,...(item?{name:item.name}:{})});
      if (!current(v,s) || data.bot!==s.botId) return;
      if (data.revision!==profile.revision) throw Error("ツールの設定が変わりました。");
      v.edit(profile);
      editorPage(v,"tools");
      v.connectorTool={profile,back(next,tool){
        if (v.profile!==profile) return;
        v.connectorTool=null;
        editorPage(v);
        v.mode="connectors";
        v.connectors=s;
        s.detail=null;
        s.add=false;
        s.preset=null;
        load(v,next,s,null,null,tool?.name || link?.tool);
      }};
      openToolDraft(v,data,item);
    } catch(e){ s.error=String(e); }
    finally {s.busy=false;c.notify();}
  });
}

function addPreset(v,cx,s,preset) {
  if (!current(v,s) || s.busy || s.preset!==preset || preset.done) return;
  const {app}=preset;
  const url=preset.url || appAddress(app,app.tool==="gitlab"?v.inputs.connectorHost.value():preset.site);
  if (!url) {s.error="ホストとポートを確認してください。";return;}
  preset.url=url;
  s.error="";
  s.busy=true;
  cx.spawn(async(c)=>{
    try {
      const target={...s.origin,botId:s.botId};
      let state=await s.rpc.call("bots.tools.list",target);
      if (!current(v,s) || s.preset!==preset || state.bot!==s.botId) return;
      const step=retryStep(state.own,app.tool,url);
      if (step==="add") {
        state=await s.rpc.call("bots.tools.add",{...target,revision:state.revision,
          config:{name:app.tool,url,transport:"http",headers:[]}});
        if (!current(v,s) || s.preset!==preset || state.bot!==s.botId) return;
        v.reload(c);
      } else if (step==="existing") {
        // The list value is scrubbed. Compare the complete URL before offering authentication.
        const full=await s.rpc.call("bots.tools.details",{...target,name:app.tool,revision:state.revision});
        if (!current(v,s) || s.preset!==preset || full.bot!==s.botId) return;
        if (full.revision!==state.revision || full.server?.url?.replace(/\/$/,"")!==url.replace(/\/$/,""))
          preset.conflict=true;
      } else preset.conflict=true;
      applyTools(s,state);
      preset.done=true;
      s.add=false;
      s.preset=null;
      s.detail=preset.conflict?null:s.links.find((l)=>l.tool===app.tool);
      s.notice=preset.conflict?"同名の接続があります。設定から接続先を確認してください。":
        app.signIn?"接続を保存しました。サインインを確認してください。":"接続を保存しました。";
      if (s.detail) {
        s.restore=s.detail.mod+"-"+s.detail.id;
        v.connectorBackFocus.focus();
      }
    } catch(e) { s.error=String(e); }
    finally {s.busy=false;c.notify();}
  });
}

function toolDetail(v,s,box) {
  const link=s.detail;
  box.child(title(link.label)).child(small(link.externalId));
  const actions=row(4).flex_wrap()
    .child(button("connector-edit-tool","編集",(c)=>editTool(v,c,s,link)))
    .child(button("connector-remove-tool","削除",()=>{
      if (s.busy || v.toolLogin) return;
      s.remove=link;
    },"warn"));
  const app=mcpApps.find((a)=>a.tool===link.tool);
  if (link.codexLogin && !v.host.machine && !v.host.wsl && app?.signIn!==false) {
    const pending=v.toolLogin;
    if (!pending) actions.child(button("connector-auth","サインイン",(c)=>{
      const profile={id:s.botId,revision:link.revision,connector:link};
      const active=()=>current(v,s) && s.detail===link && !s.remove && !s.busy;
      if (!active() || v.toolLogin || v.busy) return;
      link.authResult="";
      login(v,c,profile,link.tool,active,(text)=>{if(active())link.authResult=text;});
    },"primary"));
    else if (pending.profile.connector===link && pending.name===link.tool && pending.profile.id===s.botId) {
      if (pending.url) actions.child(button("connector-auth-open","認可ページを開く　"+pending.url.split("/")[2],(c)=>{
        if (current(v,s) && s.detail===link && v.toolLogin===pending && pending.url) c.open_url(pending.url);
      }));
      actions.child(button("connector-auth-cancel","取り消す",()=>{if (v.toolLogin===pending) v.toolLogin=null;}));
    }
  } else if (app?.signIn) box.child(small("実行先の Agent でサインインを確認してください。"));
  if (link.authResult) box.child(small(link.authResult));
  return box.child(actions);
}

function cancelSetup(s) {
  if (s.setup) setShared(s.setup.reply, null);
  s.setup = null;
}

function openProvider(v, cx, s, bot, provider, link, offer=null) {
  if (s.busy || !current(v,s)) return;
  s.restore=link && link.mod+"-"+(link.id || link.route);
  if (link && provider.mod!=="github" && s.detail!==link) {
    s.add=false;
    s.detail=link;
    v.connectorBackFocus.focus();
    return;
  }
  if (provider.tool) {
    v.inputs.connectorHost.set_value("");
    s.preset={app:provider};
    if (!provider.url.includes("{")) addPreset(v,cx,s,s.preset);
    return;
  }
  s.error = s.notice = "";
  if (provider.mod === "github") {
    if (v.data.features?.github === false) {
      s.error = "GitHub はオフです。「Mods 設定」の「連携」で有効にできます。";
      return;
    }
    return openGitHub(v, cx, "connect", bot.id, {
      route: link?.route, workspace:offer?.workspace, owner:link?.userId, repoId:link?.installationId,
      back: (c) => {
        if (v.connectors !== s) return v.dismiss();
        v.mode = "connectors";
        (s.restore?v.connectorRowFocus:v.editorFocus).focus();
        s.add = false;
        load(v, c, s);
      },
    });
  }
  const reply = "herdr-pod.setup." + nonce();
  try {
    openOverlay({
      mod: provider.mod,
      kind: "dialog",
      width: 460,
      height: 320,
      props: {
        pod: {
          version: 1,
          action: link ? "manage" : "add",
          botId: bot.id,
          botName: bot.name,
          host: { name: v.host.name, wsl: v.host.wsl, machine: v.host.machine },
          ...(link ? { link } : { reply }),
        },
      },
    });
    if (!link) s.setup = { provider, reply };
  } catch (e) {
    s.error = provider.mod + " を開けませんでした。mod の導入状況を確認してください。 " + String(e);
  }
}

// The provider registry supplies display names, never trusted image paths.
function appMark(provider) {
  const parts = provider.name.split(/\s+/);
  const initials =
    provider.mod === "github"
      ? "GH"
      : parts
          .slice(0, 2)
          .map((word) => Array.from(word)[0])
          .join("")
          .toUpperCase();
  return row(0)
    .size(32)
    .flex_none()
    .rounded(9)
    .border_1()
    .border_color(theme().border)
    .justify_center()
    .child(small(initials, theme().foreground).font_semibold().truncate())
    .tooltip(provider.name);
}

function addPage(v, s, bot, all, box) {
  const input = v.inputs.connectorSearch;
  if (s.preset) {
    const preset=s.preset, app=preset.app;
    box.child(title(app.name));
    if (s.busy) return box.child(small("接続を確認中…"));
    if (preset.url) box.child(small(preset.url));
    else if (sites[app.tool]) {
      const choices=row(4).flex_wrap();
      for (const [label,site] of sites[app.tool])
        choices.child(button("mcp-site-"+site,label,()=>{preset.site=site;},
          (preset.site || sites[app.tool][0][1])===site ? "selected":"quiet"));
      box.child(choices);
    } else box.child(small("GitLab のホストを指定してください。空欄の場合は gitlab.com を使います。"))
      .child(field(v.inputs.connectorHost));
    return box.child(row().child(button("preset-back","戻る",()=>{s.preset=null;s.error="";}))
      .child(button("preset-add",preset.url?"再試行":"追加",(c)=>addPreset(v,c,s,preset),"primary")));
  }
  if (s.setup) {
    const { provider, reply } = s.setup;
    const raw = shared(reply);
    const request = linkRequest(bot.id, provider.mod, raw);
    box.child(title(provider.name + "  ·  " + provider.mod));
    if (raw == null) box.child(small("連携先を選択しなかった場合は、一覧に戻ってください。"));
    else if (!request) box.child(small("接続先の識別子または表示名を確認してください。", theme().blocked));
    else if (!all.some((p) => p.mod === provider.mod))
      box.child(small("この連携 mod は登録から外れました。", theme().blocked));
    else {
      box
        .child(small("接続先　" + request.label + "  ·  " + request.externalId))
        .child(small("このボットに追加すると、連携先からのイベントを予定の実行条件に使えます。"))
        .child(
          button(
            "connect-save",
            bot.name + " に追加",
            (c) => {
              if (providers(shared(registry)).some((p) => p.mod === provider.mod))
                load(v, c, s, "bots.connectors.link", request);
            },
            "primary",
          ),
        );
    }
    return box.child(button("connect-cancel", "一覧に戻る", () => cancelSetup(s)));
  }
  box.child(row(6).child(field(input).flex_1()).child(button("connector-url","＋ URL で追加",(c)=>editTool(v,c,s))));
  const chips = row(4).flex_wrap().flex_none();
  for (const [key, label] of [
    ["all", "すべて"],
    ["added", "追加済み"],
    ["builtin", "コーディング"],
    ["monitoring","監視"], ["docs","ドキュメントとプロジェクト"], ["mail","メールと会議"], ["sales","営業とサポート"],
    ["mod", "カスタム"],
  ])
    chips.child(
      button(
        "filter-" + key,
        label,
        () => {
          s.filter = key;
          s.page=(s.page || 0)+1;
        },
        s.filter === key ? "selected" : "quiet",
      ),
    );
  box.child(chips);
  const rows = candidates(all, s.filter, input.value(),s.links);
  if (!rows.length) box.child(small("該当する連携先がありません。"))
    .child(row().flex_wrap()
      .child(button("connector-clear","検索を解除",()=>{input.set_value(""); input.focus();}))
      .child(button("connector-all","すべてから検索",()=>{s.filter="all";input.focus();})));
  if (rows.length) box.child(small("アプリ　" + rows.length));
  const wide = v.width >= 724;
  let cells;
  for (const [index, p] of rows.entries()) {
    if (!wide || !(index % 2)) {
      cells = row(10).flex_none();
    }
    const connected = s.links.filter((x) => x.mod===p.mod && x.enabled!==0);
    const count=connected.length;
    const info = col(2).flex_1().child(clip(p.name).font_semibold());
    if (p.description) info.child(small(p.description));
    const cell = row(8)
      .flex_1()
      .py(9)
      .child(appMark(p))
      .child(info);
    if (count) cell.child(button("manage-"+p.mod,"管理",(c)=>{
      if (count===1) openProvider(v,c,s,bot,p,connected[0]);
      else {s.add=false;v.editorFocus.focus();}
    }));
    if (!p.tool || !count) cell.child(p.mod==="github" && v.data.features?.github===false ? small("オフ") :
      button("add-" + p.mod,count ? (p.mod==="github"?"別の接続を追加":"さらに追加"):"追加",
        (c)=>openProvider(v,c,s,bot,p),"raised"));
    cells.child(cell);
    if (wide && index === rows.length - 1 && !(index % 2)) cells.child(fill());
    if (!wide || index % 2 || index === rows.length - 1) box.child(cells);
  }
  if (rows.some((p)=>p.mod==="github")) removedRows(v,s,box);
  return box.child(small("追加の連携は、信頼できる mod を Herdr で開いて登録してください。"));
}

function removedRows(v,s,box) {
  const removed=s.links.filter((l)=>l.mod==="github" && !l.enabled);
  if (!removed.length) return;
  box.child(small("外した GitHub の接続"));
  for (const [n,org] of organizationChanges(s.links,true).entries())
    box.child(button("restore-org-"+n,org.label+" をまとめて追加",()=>{
      if (!s.busy && current(v,s)) {s.add=false;s.remove=org;}
    }));
  for (const link of removed)
    box.child(row().child(clip(link.label)).child(button("restore-"+link.route,"もう一度追加",(c)=>
      load(v,c,s,"bots.connection.set",routeChange(s.links,link,true))))
      .child(button("forget-"+link.route,"削除",()=>{
        if (!current(v,s) || s.busy || !s.links.includes(link)) return;
        if (!Number.isSafeInteger(link.disabledRevision)) {
          s.error="実行先の Pod を更新し、接続を読み直してください。";
          return;
        }
        s.add=false;
        s.remove={...link,forget:true};
      },"warn")));
}

export function connectors(v, s, inline = false) {
  const bot = v.data.bots.find((b) => b.id === s.botId && !b.archived);
  const [gh,...others] = providers(shared(registry));
  const all=[gh,...mcpApps,...others];
  for (const link of s.links || []) if (link.tool && !all.some((p)=>p.mod===link.mod))
    all.push({mod:link.mod,tool:link.tool,name:link.label,description:link.externalId,category:"mod"});
  const writable=current(v,s);
  const page = col(10)
    .flex_1()
    .min_h(0)
    .p(inline ? 12 : 16);
  const header = row(4)
    .flex_none()
    .flex_wrap()
    .child(title(s.add ? (bot?.name || "") + " にアプリを追加" : "コネクター"))
    .child(fill());
  const add = () => {
    if (!s.links) return;
    s.add = true;
    s.filter = "all";
    s.page=(s.page || 0)+1;
    s.notice = s.error = "";
    v.inputs.connectorSearch.set_value("");
    v.inputs.connectorSearch.focus();
  };
  if (bot && writable && !s.add && !s.remove && !s.detail) {
    header.child(
      button("connect-refresh", s.busy ? "…" : icon("refresh"), (c) => load(v, c, s)).tooltip("再読み込み"),
    );
    if (s.links?.some(l=>l.mod!=="github" || l.enabled)) header.child(button("connect-add", "＋", add).tooltip("コネクターを追加"));
  }
  function back() {
    if (s.busy) return;
    if (s.preset) {s.preset=null;s.error="";return;}
    if (s.remove && s.detail){s.remove=null;return;}
    if (s.detail) {
      s.detail=null;
      s.notice=s.error="";
      v.connectorRowFocus.focus();
      return;
    }
    if (s.add || s.remove) {
      cancelSetup(s);
      s.remove = null;
      s.add = false;
      s.error = "";
      v.editorFocus.focus();
    } else {
      v.mode = s.from;
      v.connectors = null;
    }
  }
  page.track_focus(v.editorFocus).on_key_down((event, cx) => {
    if (event.keystroke !== "escape") return;
    back();
    cx.stop_propagation();
    cx.notify();
  });
  if (s.detail) header.child(button("connector-detail-back","戻る",back).track_focus(v.connectorBackFocus)
    .on_key_down((e,c)=>{if (e.keystroke==="enter"){back();c.stop_propagation();c.notify();}}));
  else if (s.add || s.remove || !inline || s.from === "edit")
    header.child(
      button(
        "connect-back",
        s.add ? "×" : s.remove ? "戻る" : s.from === "edit" ? "設定に戻る" : "会話に戻る",
        back,
      ),
    );
  if (!inline || s.from === "edit" || s.add || s.remove || s.error || s.links?.length || !s.links)
    page.child(header);
  if (!bot) return page.child(small("ボットを選び直してください。"));
  if (!writable) {
    page.child(small(v.offline?"実行先に接続できません。":"読み取り専用です。"));
    if (s.host===v.host.key && (v.offline || JSON.stringify(s.origin)===JSON.stringify(profileOrigin(v)))) {
      if (bot.shareViewer) {
        if (s.previewError) page.child(small(s.previewError));
        for (const label of s.preview || []) page.child(small("GitHub　"+label));
      } else for (const link of s.links || []) if (link.enabled!==0) page.child(small(link.label));
    }
    return page;
  }
  if (!inline && !s.add)
    page.child(row().child(avatar(bot, 28)).child(clip(bot.name).font_semibold()).child(small(v.host.name)));
  if (s.error) page.child(small(s.error, theme().blocked));
  if (s.notice) page.child(small(s.notice, theme().done));
  if (s.toolError) page.child(small(s.toolError,theme().blocked));
  if (!s.links && s.busy && !s.delayed) return page;
  if (!s.links)
    return page.child(small(s.busy ? "接続先を確認中…" : "実行先の Herdr Pod の版を確認してください。"));
  const box = scroll(s.add ? "available-apps-"+s.filter+"-"+s.page : "connected-apps").gap(10);
  if (s.detail && !s.remove) {
    const link=s.detail;
    if (link.tool) return page.child(toolDetail(v,s,box));
    const provider=others.find((p)=>p.mod===link.mod);
    box.child(title(link.label)).child(small(link.externalId));
    if (provider) box.child(button("connector-provider-open","設定を開く",(c)=>{
      if (s.detail===link && !s.remove) openProvider(v,c,s,bot,provider,link);
    }));
    return page.child(box.child(button("connector-provider-remove","連携を外す",()=>{
      if (s.detail===link && !s.busy) s.remove=link;
    },"warn")));
  }
  if (s.add) {
    page
      .bg(theme().surface)
      .h_full()
      .w_full()
      .max_w(920)
      .max_h(642)
      .rounded(11)
      .border_1()
      .border_color(theme().border);
    return col()
      .flex_1()
      .items_center()
      .justify_center()
      .p(14)
      .bg(theme().background)
      .child(page.child(addPage(v, s, bot, all, box)));
  }
  if (s.remove) {
    const link = s.remove,
      gh = link.mod === "github";
    box
      .child(title(link.label + "  ·  " + link.mod))
      .when(!!link.names,el=>el.child(small(link.names.join("、"))))
      .child(
        small(
          gh
            ? link.forget ? "この接続とこの接続だけの受信履歴を完全に削除します。会話と GitHub の投稿は残ります。元に戻せません。"
              : link.change.on ? "過去の依頼者は復元しません。接続時のアカウントで各リポジトリのアクセス権を確認します。"
              : link.change.expectedPartial ? "対象のリポジトリの依頼者を全員外します。ほかの接続と GitHub の投稿は残ります。"
                : "最後の接続です。このボットの GitHub の依頼者を全員外します。アカウントと GitHub の投稿は残ります。"
            : link.tool ? "このボットの MCP サーバーを削除します。元に戻すには再登録が必要です。"
            : "このボットへの新しいイベントの受付を停止します。サービス側の認証と過去の記録は残ります。",
        ),
      )
      .child(
        button(
          "detach-confirm",
          link.forget?"この接続と受信履歴を削除":bot.name + (link.change?.on?" に追加する":" から外す"),
          (c) => s.remove===link && (link.forget
              ? load(v,c,s,"bots.github.remove",{botId:bot.id,userId:link.userId,route:link.route,
                  repoId:link.installationId,disabledOnly:true,disabledRevision:link.disabledRevision})
              : gh
              ? load(v,c,s,"bots.connection.set",link.change)
              : link.tool ? load(v,c,s,"bots.tools.remove",{botId:bot.id,name:link.tool,revision:link.revision})
              : ["linear","discord"].includes(link.mod)
                ? load(v,c,s,"bots.connection.set",{botId:bot.id,source:link.mod,id:link.externalId,expectedLink:link.id,on:false})
                : load(v, c, s, "bots.connectors.remove", { botId: bot.id, mod: link.mod, id: link.id })),
          "warn",
        ),
      );
    return page.child(box);
  }
  const visible=s.links.filter((l)=>l.mod!=="github" || l.enabled);
  if (!visible.length) {
    const marks = row(8).justify_center().flex_wrap();
    for (const app of all.slice(0, 7)) marks.child(appMark(app));
    const apps = all
      .slice(0, 4)
      .map((p) => p.name)
      .join("、");
    box.child(
      col(12)
        .pt(32)
        .items_center()
        .child(marks)
        .child(
          small(
            bot.name +
              " が使うアプリを接続してください。" +
              apps +
              (all.length > 4 ? " など" : "") +
              " を追加できます。",
          )
            .max_w(256)
            .text_center(),
        )
        .child(button("connect-add", "＋ コネクターを追加", add, "primary")),
    );
  }
  const group = card().p(8).gap(6);
  for (const [index, link] of visible.entries()) {
    const p = all.find((p) => p.mod === link.mod);
    const k = link.mod + "-" + (link.id || link.route);
    const detail =
      link.mod === "github" ? "@" + link.login + "  ·  " + link.handle : link.mod + "  ·  " + link.externalId;
    const text = (p?.name || link.mod) + "  ·  " + link.label;
    const info = col(3)
      .flex_1()
      .min_w(0)
      .child(small(text, theme().foreground).font_semibold().truncate().tooltip(text))
      .child(small(detail).truncate().tooltip(detail));
    const top = row().flex_none().p(4).child(info);
    if (p) {
      const open=(c)=>openProvider(v,c,s,bot,p,link);
      const action=button("open-"+k,"設定",open,"raised");
      if (s.restore===k) action.track_focus(v.connectorRowFocus).on_key_down((e,c)=>{
        if (e.keystroke==="enter") {open(c);c.stop_propagation();c.notify();}
      });
      top.child(action);
    }
    top.child(
      button("remove-" + k, "外す", () => {
        s.notice = s.error = "";
        s.remove = link.mod==="github"?{...link,change:routeChange(s.links,link,false)}:link;
      }),
    );
    if (index) group.child(line());
    group.child(top);
    if (!p) group.child(small("この画面に連携 mod が登録されていません。", theme().blocked));
    if (link.error) group.child(small(link.error, theme().blocked));
  }
  if (visible.length) box.child(group);
  for (const [n,org] of organizationChanges(s.links,false).entries())
    box.child(button("remove-org-"+n,org.label+" をまとめて外す",()=>{
      if (!s.busy && current(v,s)) {s.error=s.notice="";s.remove=org;}
    }));
  removedRows(v,s,box);
  return page.child(box);
}
