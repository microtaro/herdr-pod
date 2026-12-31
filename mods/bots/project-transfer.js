import { InputState, TextareaState } from "gpui-base";
import { spaces } from "herdr";
import { profileOrigin, spareName } from "./profile.js";
import { manualOrder, sortRank } from "./sidebar-order.js";
import { button, clip, col, field, fill, form, row, scroll, small, theme, title } from "./ui.js";

function space(v, id, folder) {
  return spaces().find((s) => v.matchesSpace(s) && v.spaceId(id)===s.id && s.folder===folder);
}

export function transferFacts(v,id,folder) {
  const s=space(v,id,folder);
  if (!s) return null;
  const project=v.data.projects?.find((p)=>p.root===folder || p.members.some((m)=>m.path===folder));
  const agents=(v.terms || []).filter((t)=>!t.parent && !t.parent_address && t.agent &&
    t.agent!=="herdr-bots" && (t.labels?.["herdr.space"]===id || t.space===s.id))
    .map((t)=>t.agent).filter((name)=>typeof name==="string" && name.trim()).slice(0,50);
  return {workspace:{id,name:s.name,project:project?.name}, agents};
}

function current(v, draft) {
  return !v.closed && v.active && v.ready && !v.offline && v.mode==="transfer" &&
    v.projectTransfer===draft && draft.rpc===v.rpc && v.data.features?.bots!==false &&
    JSON.stringify(profileOrigin(v))===JSON.stringify(draft.origin) &&
    !!space(v,draft.id,draft.folder);
}

export function beginTransfer(v,cx,s) {
  const origin=profileOrigin(v);
  if (v.busy || v.mode!=="home" || !origin || !v.matchesSpace(s)) return;
  if (!v.active) v.fleet.activate(v,cx);
  if (!v.active) return;
  const id=v.host.machine ? s.id.slice(v.host.machine.length+1) : s.id;
  const previous=v.data.workspaces?.find((w)=>w.folder===s.folder || w.space===id);
  v.projectTransfer={ id, folder:s.folder, name:s.name, origin, previous, rpc:v.rpc,
    search:InputState.new({placeholder:"ボット名で検索"}),
    goal:TextareaState.new({placeholder:"目標や引き継ぎ事項（任意）"}) };
  v.projectTransfer.search.on("change",(_,c)=>c.notify());
  v.mode="transfer";
  v.error="";
  v.panel=1;
  v.projectTransfer.search.focus();
}

function take(v,draft,cx,created=false) {
  if (v.busy || !current(v,draft)) return;
  const recipient=v.data.bots.find((b)=>b.id===draft.bot);
  if (!created && (!recipient || recipient.paused || recipient.archived || recipient.id===draft.previous?.bot)) {
    v.error="担当をもう一度選んでください。";
    return;
  }
  const facts=transferFacts(v,draft.id,draft.folder);
  if (!facts) return;
  v.requestOpenChat(cx,"chat.take",{
    ...draft.origin, bot:draft.bot, space:draft.id, folder:draft.folder, title:facts.workspace.name,
    from:draft.previous?.chat, fromStamp:draft.previous?.created,
    body:draft.goal.value(), home:draft.bot===draft.madeBot, takeOver:facts,
  },{ valid:()=>current(v,draft) });
}

function newBot(v,draft) {
  if (v.busy || !current(v,draft)) return;
  const facts=transferFacts(v,draft.id,draft.folder);
  if (!facts) return;
  v.edit(null);
  draft.editor=v.editorOrigin;
  v.pendingTransfer=draft;
  v.inputs.name.set_value(spareName(facts.workspace.name,v.data.bots));
  v.inputs.role.set_value(draft.goal.value().trim() || facts.workspace.name+" の作業を担当する");
  v.greet=false;
  const agent=facts.agents.find((name)=>v.agentOptions?.some((a)=>a.installed && a.agent===name));
  if (agent) {v.chooseDefault=false; v.agent=agent;}
}

export function resumeTransfer(v,result,cx) {
  const draft=v.pendingTransfer;
  if (!draft || v.editorOrigin!==draft.editor || v.mode!=="new") return false;
  v.pendingTransfer=null;
  v.projectTransfer=draft;
  v.mode="transfer";
  if (result?.bot) {
    draft.bot=draft.madeBot=result.bot;
    cx.spawn(async (c)=>{
      await c.sleep(0);
      if (draft.bot===result.bot) take(v,draft,c,true);
    });
  }
  return true;
}

export function transferDialog(v) {
  const draft=v.projectTransfer;
  const box=col(8).flex_1().p(18);
  box.child(row().child(title("作業を引き継ぐ")).child(fill())
    .child(button("transfer-back","戻る",()=>{if(!v.busy) v.dismiss();})));
  if (!draft || !current(v,draft)) return box.child(small("接続先または作業場所が変わりました。開き直してください。"));
  const {previous}=draft;
  const existing=v.data.workspaces?.find((w)=>w.space===draft.id || w.folder===draft.folder);
  box.child(clip(draft.name+"　·　"+v.host.name)).child(clip(draft.folder).tooltip(draft.folder));
  if (existing?.chat!==previous?.chat || existing?.created!==previous?.created)
    return box.child(small("現在の担当が変わりました。開き直してください。"));
  if (previous) box.child(small((v.data.bots.find((b)=>b.id===previous.bot)?.name || "前の担当")+
    " から移します。会話の履歴と端末は残ります。"));
  box.child(field(draft.search));
  const rows=scroll("transfer-list");
  const search=draft.search.value().trim().toLowerCase();
  const choices=manualOrder(v.data.bots.filter((b)=>!b.archived && b.name.toLowerCase().includes(search))
    .map((b)=>({...b,rank:sortRank(b)})));
  for (const b of choices) {
    const disabled=previous?.bot===b.id ? "現在の担当" : b.paused ? "一時停止" : "";
    rows.child(disabled ? small(b.name+"　·　"+disabled).p(6) :
      button("transfer-"+b.id,clip(b.name),()=>{if (!v.busy) draft.bot=b.id;},
        b.id===draft.bot ? "selected" : "quiet"));
  }
  box.child(rows).child(form("目標",draft.goal,3));
  if (v.error) box.child(small(v.error,theme().blocked));
  if (v.busy) return box.child(small("引き継ぎ中…"));
  const actions=row().child(button("transfer-create","新しいボット…",()=>newBot(v,draft))).child(fill());
  const target=v.data.bots.find((b)=>b.id===draft.bot && !b.paused && !b.archived);
  if (target && target.id!==previous?.bot)
    actions.child(button("transfer-send",target.name+(previous?" に移す":" に引き継ぐ"),
      (c)=>take(v,draft,c),"primary"));
  return box.child(small("新規作成すると、そのボットのホームで引き継ぎます。")).child(actions);
}
