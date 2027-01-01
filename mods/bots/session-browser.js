import { row, col, card, small, fill, title, clip, button, field, theme } from "./ui.js";
import { profileOrigin } from "./profile.js";
import { sessionPage, titlePage } from "./session-pages.js";

const names = {codex:"Codex",claude:"Claude",agy:"Antigravity"};
const phases = {idle:"無効",indexing:"索引を作成中",current:"最新",degraded:"一部を読み込めません",closed:"利用不可"};
const reason = {disabled:"無効",unreachable:"接続できません", "scope-unknown":"対象が見つかりません",
  "unsupported-agent":"この Agent は未対応", "not-ready":"準備中", "no-service":"未対応",
  "stale-cursor":"索引が変わりました", "malformed-cursor":"先頭から検索してください"};

function state(f) {
  return f.sessionView ||= {agents:Object.keys(names),sort:"relevance",host:"",text:"",selection:null};
}
function reset(s) {
  s.ticket = s.page = s.warning = null;
}
function binding(p) {
  if (p.offline || !p.ready || p.closed) return null;
  const origin=profileOrigin(p);
  if (!origin) return null;
  const rpc=p.rpc;
  return {panel:p,origin,id:origin.expectedEnvironment,root:origin.expectedRoot,name:p.host.name,
    current:()=> !p.offline && !p.closed && p.rpc===rpc && p.fleet.panels.includes(p) &&
      origin.expectedEnvironment===profileOrigin(p)?.expectedEnvironment && origin.expectedRoot===profileOrigin(p)?.expectedRoot,
    call:(op,params={})=>rpc.call(op,{...params,...origin})};
}
function allowed(b,routes) {
  const h=b.panel.host;
  return h.primary || h.wsl && !h.machine || (h.environmentId===b.id && h.machine && h.core &&
    routes.some(r=>r.environmentId===b.id && r.machine===h.machine && r.core===h.core && r.cli===h.cli));
}
function sources(f) {
  const seen=new Set();
  return f.panels.map(p=>p.sessionSource).filter(b=>{
    if(!b?.current() || !b.status || seen.has(b.id)) return false;
    seen.add(b.id);
    return true;
  });
}

function selectedHost(s,hosts) {
  return s.host || (hosts.some(b=>b.status.enabled)?"":hosts[0]?.id);
}

export function loadSource(p,cx,background=false) {
  if (p.fleet.section!=="history") return;
  // Ordinary inventory notifications must not close the editor or discard results.
  if (background && p.sessionSource?.current() && p.sessionSource.status) return;
  const b=binding(p);
  if(!b || p.sessionSource?.saving) return;
  p.sessionSource=b;
  const f=p.fleet;
  reset(state(f));
  cx.spawn(async c=>{
    try {
      if(!p.host.primary) {
        const local=binding(f.panels[0]);
        const routes=local ? await local.call("servers.projectRoutes") : [];
        if(!allowed(b,routes) || !local?.current()) throw Error("登録済みの Windows・WSL 直接接続で利用できます。");
      }
      if(!b.current() || p.sessionSource!==b) return;
      try {
        b.status=await b.call("aiVault.searchStatus");
      } catch(e) {
        if(!/未対応の操作|unknown method|no-service|操作を確認してください\s+aiVault\.searchStatus\b/i.test(String(e)))throw e;
      }
      b.status ||= {enabled:false,phase:"closed",reason:"no-service"};
      if(!b.current() || p.sessionSource!==b) return;
      p.inputs.vaultDays.set_value(b.status.historyDays==null?"":String(b.status.historyDays));
      followIndex(b,c);
    } catch(e) {b.error=String(e);}
    c.notify();
  });
}
function followIndex(b,cx) {
  const p=b.panel;
  if(b.status?.phase!=="indexing" || p.fleet.section!=="history" || p.sessionSource!==b || !b.current())return;
  cx.timer.after(3000,c=>{
    if(p.fleet.section!=="history" || p.sessionSource!==b || !b.current() || b.saving) return;
    const seq=b.refresh={};
    c.spawn(async a=>{
      try{
        const status=await b.call("aiVault.searchStatus");
        if(seq!==b.refresh || !b.current())return;
        b.status=status;
        followIndex(b,a);
      } catch(e){if(seq===b.refresh)b.error=String(e);}
      a.notify();
    });
  });
}
function save(b,action,cx) {
  const p=b.panel;
  if(p.sessionSource!==b || b.saving || !b.current())return;
  const s=state(p.fleet), clear=action==="clear", enabled=action==="enable";
  const input=p.inputs.vaultDays.value().trim();
  if(enabled && input && (!/^[0-9]+$/.test(input) || +input<1 || +input>3650)) {
    b.error="期間は1〜3650日です。全期間は空欄にしてください。";return;
  }
  reset(s);
  b.saving=true;
  b.error=b.edit=b.refresh=null;
  cx.spawn(async c=>{
    try {
      b.status=await (clear ? b.call("aiVault.clearSearchIndex") :
        b.call("aiVault.setSearchEnabled",{enabled,historyDays:enabled ? +input||null : b.status.historyDays}));
      if(!b.current())return;
      b.notice=clear?(b.status.enabled?"索引を作り直しています。":"索引を消去しました。"):"";
      b.saving=false;
      followIndex(b,c);
    } catch(e){b.error=String(e);}
    finally{b.saving=false;c.notify();}
  });
}

function hostOptions(f,b,i) {
  const status=b.status;
  if(status.reason==="no-service")return small(b.name+"　本文検索には実行先の更新が必要です。");
  const key="history-"+i;
  const range=status.historyDays==null?"全期間":status.historyDays+"日間";
  const m=card().gap(6).child(row().child(clip(b.name)).child(small(phases[status.phase]||status.phase))
    .child(button(key+"-details",b.edit?"閉じる":status.enabled?"設定":"有効にする…",()=>{
      if(!b.saving){b.edit=b.edit?null:"edit";b.error=b.notice="";}
    },"raised")));
  if(status.enabled) m.child(small(range+"　"+status.filesIndexed+" 件を索引済み"+
    (status.messagesIndexed!=null?"　"+status.messagesIndexed+" 発言":"")+
    (status.filesDue?"　残り "+status.filesDue+" 件":"")+
    (status.filesFailed?"　失敗 "+status.filesFailed+" 件":"")));
  if(b.error) m.child(small(b.error,theme().blocked));
  if(b.notice) m.child(small(b.notice));
  if(b.saving) return m.child(small("更新中…"));
  if(b.edit==="clear") return m.child(small("このホストの索引を消去します。元の履歴は残ります。有効な場合は再構築します。"))
    .child(row().child(button(key+"-cancel","戻る",()=>{b.edit="edit";}))
      .child(button(key+"-confirm","索引を消去",c=>save(b,"clear",c),"warn")));
  if(b.edit) {
    m.child(small("このホストの Codex・Claude・Antigravity の会話本文を、このホストの索引に保存します。個別に依頼した Bot も検索できます。"))
      .child(small("無効化だけでは索引は残ります。消す場合は無効にしてから「索引を消去」を選びます。"))
      .child(row().child(small("直近の日数")).child(field(b.panel.inputs.vaultDays).flex_1().min_w(0))
        .child(button(key+"-save",status.enabled?"期間を保存":"有効にする",c=>save(b,"enable",c),"primary")));
    const r=row().child(button(key+"-erase","索引を消去…",()=>{b.edit="clear";}));
    if(status.enabled) r.child(button(key+"-disable","無効にする",c=>save(b,"disable",c),"raised"));
    m.child(r);
  }
  return m;
}

function chooseScope(f,b,kind,cx) {
  const s=state(f);
  reset(s);
  s.choices=null;
  s.selection=null;
  const ticket=s.loading={};
  cx.spawn(async c=>{
    try {
      const projects=kind==="project";
      const result=await b.call(projects?"project.list":"worktree.list");
      if(ticket!==s.loading || !b.current() || b.id!==s.host) return;
      s.choices=(projects?result:result.worktrees).map(t=>({
        name:t.name||t.displayName||t.root||t.path,path:t.root||t.path,
        within:projects?{kind,projectKey:t.id||t.root}:{kind,worktreeId:t.worktreeId}}));
    }catch(e){if(ticket===s.loading)s.warning=String(e);}
    finally{if(ticket===s.loading)s.loading=null;c.notify();}
  });
}

export function runSearch(f,cx,more=false) {
  if(f.section!=="history")return;
  const s=state(f), q=f.panels[0].inputs.vaultQuery.value().trim();
  const hosts=sources(f), selected=selectedHost(s,hosts);
  const available=hosts.filter(b=>selected?b.id===selected:b.status.enabled);
  if (!q || !s.agents.length || !available.length || s.loading || s.choices) {
    reset(s);
    s.warning=!available.length?"有効なホストを選択してください。":!s.agents.length?"Agent を選択してください。":!q?"検索語を入力してください。":"検索対象を選択してください。";
    return;
  }
  const request={query:q,limit:20,filters:{sort:s.sort}};
  if(s.agents.length!==Object.keys(names).length)request.filters.agents=s.agents.slice();
  if(s.selection)request.within=s.selection.within;
  const ticket=s.ticket={};
  const previous=more?s.page:null;
  s.page=s.warning=null;
  const same=()=>ticket===s.ticket && f.section==="history" && available.every(b=>b.current() && b.panel.sessionSource===b && !b.saving);
  const legs=available.map(b=>({id:b.id,root:b.root,name:b.name,search:async params=>{
    if(!same())throw Error("接続先が変更されました");
    return b.call("aiVault.searchSessions",params);
  }}));
  cx.spawn(async c=>{
    try {
      const single=selected && available[0];
      let page=single && !single.status.enabled ? null : await sessionPage(legs,request,previous?.titleOnly?null:previous);
      if(!same())return;
      if(single && (!page || ["disabled","no-service"].includes(page.walks[0].status))) {
        if(request.within) throw Error("本文検索が無効です。対象を「すべて」に戻すと会話名を検索できます。");
        const data=await single.call("snapshot",{rail:true});
        page=titlePage(data,single,request,(previous?.titleOnly?previous.hits.length:0)+request.limit);
      }
      if(!same())return;
      s.page=page;
    }catch(e){if(same())s.warning=String(e);}
    finally{if(ticket===s.ticket)s.ticket=null;c.notify();}
  });
}
export function clearPage(f) {
  if(f.sessionView) reset(f.sessionView);
}
export function sessionBrowser(f,list) {
  const s=state(f), hosts=sources(f);
  list.child(title("過去の作業")).child(small("Agent セッション検索　·　有効にした実行先のユーザーと Agent の発言を検索します。"));
  if(hosts.length){
    const panel=card().gap(6);
    const select=id=>{reset(s);s.host=id;s.selection=s.choices=s.loading=null;};
    const selected=selectedHost(s,hosts);
    const buttons=row(3).flex_wrap();
    if(hosts.some(b=>b.status.enabled))buttons.child(button("history-all","有効な全ホスト",()=>select(""),!selected?"selected":"quiet"));
    for(const [i,b] of hosts.entries()) buttons.child(button("history-host-"+i,b.name,()=>select(b.id),selected===b.id?"selected":"quiet"));
    panel.child(buttons);
    const chosen=hosts.find(b=>b.id===selected);
    if(chosen && !chosen.status.enabled)panel.child(small("本文検索が無効なため、このホストの Pod の会話名だけを検索します。"));
    if(chosen && (chosen.status.enabled || s.selection || s.choices)){
      panel.child(row(3).child(button("scope-everything","すべて",()=>select(s.host),s.selection?"quiet":"selected"))
        .child(button("scope-project","プロジェクト…",c=>chooseScope(f,chosen,"project",c),s.selection?.within.kind==="project"?"selected":"quiet"))
        .child(button("scope-workspace","作業場所…",c=>chooseScope(f,chosen,"workspace",c),s.selection?.within.kind==="workspace"?"selected":"quiet")));
      if(s.loading)panel.child(small("確認中…"));
      if(s.selection)panel.child(small(s.selection.name+"  ·  "+s.selection.path));
      if(s.choices && !s.choices.length)panel.child(small("登録済みの対象はありません。"));
      for(const [i,t] of (s.choices||[]).entries())panel.child(button("scope-option-"+i,clip(t.name+"  ·  "+t.path),()=>{
        s.selection=t;s.choices=null;reset(s);
      },"raised").tooltip(t.path));
    }
    const agents=row(3).flex_wrap();
    for(const [id,name] of Object.entries(names)){
      const selected=s.agents.includes(id);
      agents.child(button("history-agent-"+id,name,()=>{
        reset(s);s.agents=selected?s.agents.filter(a=>a!==id):s.agents.concat(id);
      },selected?"selected":"quiet"));
    }
    agents.child(fill());
    for(const [sort,label] of [["relevance","関連度"],["newest","新着順"]])
      agents.child(button("history-"+sort,label,()=>{s.sort=sort;reset(s);},s.sort===sort?"selected":"quiet"));
    panel.child(agents).child(row().child(field(f.panels[0].inputs.vaultQuery).flex_1().min_w(0))
      .child(button("history-search",s.ticket?"検索中…":"検索",c=>{if(!s.ticket)runSearch(f,c);},"primary")));
    if(s.warning)panel.child(small(s.warning,theme().blocked));
    list.child(panel);
    const page=s.page;
    if(page && page.walks.every(w=>hosts.some(b=>b.id===w.id && b.root===w.host.root))){
      if(page.titleOnly && chosen?.status.enabled)list.child(small("本文検索を利用できないため、Pod の会話名だけで検索しました。"));
      if(page.restarted)list.child(small("索引が更新されたため先頭から表示しています。"));
      for(const w of page.walks){
        if(w.status!=="searched")list.child(small(w.host.name+"　"+(reason[w.status]||w.status),theme().blocked));
        else if(w.incomplete)list.child(small(w.host.name+"　検索結果の一部を省略しました。条件を絞ってください。"));
      }
      if(!page.hits.length)list.child(small("該当する記録はありません。"));
      for(const [i,h] of page.hits.entries()){
        const hit=card().gap(6).child(row().child(clip(h.title||h.sessionId)).child(small(h.hostName+" · "+(names[h.agent]||h.agent))));
        hit.child(small([h.updatedAt?.slice(0,10),h.cwd,h.branch].filter(Boolean).join("　")));
        if(h.evidence?.snippet)hit.child(small((h.evidence.role==="user"?"ユーザー　":"Agent　")+h.evidence.snippet,theme().foreground));
        const actions=row().child(button("copy-session-"+i,h.chatId?"会話 ID をコピー":"ID をコピー",c=>c.write_to_clipboard(h.chatId||h.sessionId)));
        if(h.resumeCommand && h.source?.presence==="present")
          actions.child(button("copy-resume-"+i,"再開コマンドをコピー",c=>c.write_to_clipboard(h.resumeCommand)).tooltip(h.resumeCommand));
        list.child(hit.child(actions));
      }
      if(page.more)list.child(button("history-next","次のページ",c=>runSearch(f,c,true),"raised"));
    }
  }
  list.child(title("ホストごとの索引"));
  for(const [i,p] of f.panels.entries()){
    const b=p.sessionSource;
    if(!b?.current() || !b.status)list.child(small(p.host.name+"　"+(p.offline?"未接続":b?.error||"確認中…")));
    else list.child(hostOptions(f,b,i));
  }
}
