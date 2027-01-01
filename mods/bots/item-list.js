// The same number, chat or bot may also exist in a different host's database.
import { groupItems, sections, defaultFolded, itemPreview, section } from "./model.js";
const storeName = "bots.openItem.v1";
function scope(key) {
  try {
    const parts=JSON.parse(key);
    return Array.isArray(parts) && parts.length===5 && parts.every(s=>typeof s==="string" && !!s) &&
      ["bot","group"].includes(parts[3]);
  } catch {return false;}
}
function stored(storage) {
  const raw = storage.getItem(storeName);
  if (!raw || raw.length > 65536) return new Map();
  try {
    return new Map(Object.entries(JSON.parse(raw)).slice(0,256)
      .filter(([key,uid]) => scope(key) && typeof uid === "string" && /^i_[a-f0-9]{32}$/.test(uid)));
  } catch { return new Map(); }
}
export function remembered(storage, key) {
  return stored(storage).get(key);
}
export function remember(storage, key, uid, expected) {
  const last = stored(storage);
  if (!scope(key) || (expected !== undefined && last.get(key) !== expected)) return;
  if (uid && !/^i_[a-f0-9]{32}$/.test(uid)) return;
  if (uid && last.get(key)===uid) return;
  last.delete(key);
  if (uid) last.set(key, uid);
  while (last.size > 64) last.delete(last.keys().next().value);
  if (!last.size) storage.removeItem(storeName);
  else storage.setItem(storeName, JSON.stringify(Object.fromEntries(last)));
}
export function panelKey(v) {
  const { environmentId, root } = v.data;
  if (!v.bot || !environmentId || !root) return "";
  return JSON.stringify([v.host.key, environmentId,root, v.room ? "group" : "bot",v.room?.id || v.bot.id]);
}
export function itemFilter(v) {
  const key = panelKey(v);
  if (!v.itemFilters.has(key)) v.itemFilters.set(key, { bots: new Set(), chats:new Set() });
  return v.itemFilters.get(key);
}
// One snapshot supplies the whole list. The chat selection changes which
// read the panel describes, while Needs you and text search only hide rows.
export function itemReadTarget(v) {
  if (v.closed || !v.active || v.rail || v.room || v.item || v.mode !== "home" ||
      (v.sideTab || "home") !== "home" || !v.bot || !v.rpc) return null;
  const panel = panelKey(v);
  const { environmentId, root } = v.data;
  if (!panel || (v.host.environmentId && v.host.environmentId !== environmentId) ||
      (v.tabs && (v.windowOrigin?.expectedRoot !== root ||
        v.windowOrigin.expectedEnvironment && v.windowOrigin.expectedEnvironment !== environmentId))) return null;
  return {
    key: JSON.stringify([panel, [...itemFilter(v).chats].sort()]),
    rpc: v.rpc, session: v.rpc.session, chat: v.cid, visit: v.navigationStamp,
    origin: { expectedRoot: root, expectedEnvironment: environmentId },
  };
}
export function sameItemRead(v, target) {
  return !!target && target.rpc === v.rpc && target.session === v.rpc.session &&
    target.chat === v.cid && target.visit === v.navigationStamp && target.key === itemReadTarget(v)?.key;
}
function normalized(text) {
  return text.normalize("NFD").replace(/[\u0300-\u036f]/g, "").normalize("NFC").toLowerCase();
}
export function itemQuery(v) {
  return v.searchItems ? normalized(v.inputs.filter.value().trim()) : "";
}
function matchesChat(x, chats, selected) {
  return !selected.size || selected.has(x.chat) ||
    (chats.get(x.chat)?.kind === "home" && x.made_by && selected.has(x.made_by));
}
export function hasItemRows(v) {
  if (!v.ready) return false;
  const selected = itemFilter(v).chats;
  const chats = selected.size && new Map(v.data.chats.map(c => [c.id,c]));
  return v.data.items.some(x => x.bot === v.bot.id && !x.retired_bot && matchesChat(x, chats, selected));
}
export function matchItem(x, query) {
  const text = normalized(query.trim());
  if (!text) return true;
  const words=text.split(/\s+/);
  return [normalized(x.title),"#"+x.id].some(field=>words.every(w=>field.includes(w)));
}
// The mixed room keeps a reference to the original home. A new home or a
// new database at the same transport address does not inherit that reference.
export function sourceForMember(v,m) {
  if (!v.host.primary || !v.room || v.tabs || !m?.environmentId || !m.botId || !m.chatSessionId ||
      v.bot?.shareViewer || v.data.groupBindingProtocol!==1) return;
  const peers=(v.fleet?.panels||[]).filter(p=>p!==v && p.host.environmentId===m.environmentId);
  if (peers.length!==1) return;
  const p=peers[0];
  if (!p.ready || p.offline || p.closed || !p.data.root || p.data.environmentId!==m.environmentId ||
      p.data.groupBindingProtocol!==1 || p.data.features?.bots===false ||
      !p.data.bots.some(b=>b.id===m.botId && !b.archived && !b.shareViewer) ||
      !p.data.chats.some(c=>c.id===m.chatSessionId && c.bot===m.botId && c.kind==="home" && !c.closed)) return;
  return p;
}
export function memberKey(m) {
  return JSON.stringify([m.environmentId,m.botId,m.chatSessionId]);
}
export function rowKey(x) {
  return x.remoteScope?JSON.stringify([x.remoteScope,x.uid]):x.uid;
}
function remoteScope(m,p) {
  return [memberKey(m),p.host.key,p.data.root];
}
export function sourceForRow(v,x) {
  if (!x.remoteScope) return v;
  const member=v.room?.remoteMembers?.find(m=>memberKey(m)===x.remoteScope[0]);
  const p=sourceForMember(v,member);
  if (!p || member.botId!==x.bot || JSON.stringify(remoteScope(member,p))!==JSON.stringify(x.remoteScope)) return;
  return p;
}
export function itemBatches(v,rows,change) {
  const groups=new Map();
  for (const row of rows) {
    const p=sourceForRow(v,row);
    if (!p || p.closed || p.offline || !p.ready || !p.rpc?.session ||
        p.host.environmentId && p.data.environmentId!==p.host.environmentId ||
        !p.data.items.some(x=>x.id===row.id && x.uid===row.uid && x.bot===row.bot)) {
      throw Error("元のホストで仕事の担当と保存先を確認してください。");
    }
    if (change.status==="waiting" && !p.data.itemCapabilities?.includes("bots.item-waiting.v1"))
      throw Error("待機中にするには実行先の更新が必要です。");
    if (!groups.has(p)) groups.set(p,[]);
    groups.get(p).push(row);
  }
  return [...groups].map(([panel,items])=>{
    const {environmentId:expectedEnvironment,root:expectedRoot}=panel.data;
    return {panel,rpc:panel.rpc,session:panel.rpc.session,requests:itemRequests(items,change,{expectedEnvironment,expectedRoot})};
  }).filter(b=>b.requests.length);
}
export function visibleItems(v) {
  const { room, bot, data } = v;
  const f = itemFilter(v);
  const query = itemQuery(v);
  const chats = new Map(data.chats.map(c => [c.id,c]));
  const members = room && new Set(data.chats.filter(c=>c.room===room.id && !c.closed).map(c=>c.bot));
  const rows=data.items.filter(x => {
    const c = chats.get(x.chat);
    const via = c?.kind==="home" && x.made_by;
    if (room ? !(c?.room===room.id || (via && chats.get(via)?.room===room.id) || (f.all && members.has(x.bot))) : x.bot!==bot.id) return false;
    return !x.retired_bot && (!f.needs || x.state==="needs_you") && (!f.bots.size || f.bots.has(x.bot))
      && matchesChat(x,chats,f.chats) && matchItem(x,query);
  });
  if (f.all && room) {
    for (const m of room.remoteMembers||[]) {
      if (f.bots.size && !f.bots.has(memberKey(m))) continue;
      const p=sourceForMember(v,m);
      if (!p) continue;
      for (const x of p.data.items||[]) {
        if (x.bot!==m.botId || !x.uid || x.retired_bot || x.personal || (f.needs && x.state!=="needs_you") ||
            !matchItem(x,query)) continue;
        rows.push({...x,remoteScope:remoteScope(m,p),sourceName:p.host.name+" · "+m.name});
      }
    }
  }
  return rows;
}
export function itemRows(v, tasks, now = Date.now()) {
  const search = itemQuery(v);
  const groups = groupItems(tasks,now);
  const rows=[];
  for (const group of sections) {
    const key = panelKey(v) + "/" + group;
    if (!search && (v.foldItems[key] ?? defaultFolded.includes(group))) continue;
    const items=groups[group];
    const preview=itemPreview(items.length,v.openedItemGroups.has(key),search);
    rows.push(...items.slice(0,preview.shown));
  }
  return rows;
}
export function toggleItem(v, uid, shift) {
  const rows=itemRows(v,visibleItems(v)).map(rowKey);
  const here=rows.indexOf(uid), anchor=rows.indexOf(v.itemAnchor);
  if (here===-1) return;
  const slice=shift && anchor!==-1 ? rows.slice(Math.min(anchor,here),Math.max(anchor,here)+1) : [uid];
  const remove=v.itemSelection.has(uid);
  for (const id of slice) remove ? v.itemSelection.delete(id) : v.itemSelection.add(id);
  v.itemAnchor=uid;
}
export function backToItem(v,x) {
  const key=panelKey(v)+"/"+section(x);
  v.foldItems[key]=false;
  const rows=groupItems(visibleItems(v))[section(x)];
  if (rows.findIndex(r=>rowKey(r)===rowKey(x))>=5) v.openedItemGroups.add(key);
  v.itemReveal=v.itemCursor=rowKey(x);
  v.itemWalk=null;
  v.itemOpening=v.itemHistoryFailed=v.restoreItemLater=false;
  v.item=null;
  v.picker="";
  v.rememberItem(null);
}
export function itemRequests(items, change, origin) {
  const byBot = new Map();
  const snooze="until" in change;
  for (const x of items) {
    if (snooze && section(x)==="closed") continue;
    if (!x.bot || !x.uid || x.retired_bot || !origin?.expectedRoot || !origin.expectedEnvironment)
      throw Error("仕事の担当と保存先を確認してください。");
    if (!byBot.has(x.bot)) byBot.set(x.bot,[]);
    byBot.get(x.bot).push(snooze ? {item:x.uid,othersLastEventId:"e"+x.others_event} : {item:x.uid,revision:x.revision});
  }
  return [...byBot].map(([botId, items]) => ({...origin, botId, items,...change}));
}
export async function submitItems(rpc, requests) {
  const results=await Promise.all(requests.map(async request => {
    try {
      const op = "until" in request ? "snooze" : "status";
      const r=await rpc.call("bots.items.owner."+op,request);
      if (r.errors?.length) return r.errors.join("\n");
      return "";
    } catch (error) {return String(error);}
  }));
  return results.filter(Boolean);
}
export function waitingNote(value) {
  const text=value.trim();
  if (!text || text.length>200 || /[\r\n]/.test(text)) throw Error("待つ理由を1行200文字以内で入力してください。");
  return text;
}

// Called only while the question or its input has focus. Plain arrows and
// typing in the text field always belong to the editor.
export function questionKey(e,count,current,text="",range=null) {
  const editing=range!==null;
  if (e.is_held || e.is_composing || e.composing || !count) return;
  if (!editing && /^[1-9]$/.test(e.keystroke)) {
    const at=Number(e.keystroke)-1;
    if (at<count) return {pick:at};
    if (at===count) return {focus:count};
  }
  if (!/^(cmd|ctrl)-(up|down)$/.test(e.keystroke)) return;
  const dir=e.keystroke.endsWith("up")?-1:1;
  if (editing && text && e.keystroke.startsWith("cmd-")) {
    const end=dir<0?0:text.length;
    if (range.start!==end || range.end!==end) return;
  }
  if (editing) current=count;
  return {focus:current<0 ? (dir>0?0:count) : (current+dir+count+1)%(count+1)};
}

export function linkTarget(link) {
  const t=link.target;
  if (link.kind==="pr") {
    const m=/^pr:([a-zA-Z0-9_.-]+\/[a-zA-Z0-9_.-]+)#([1-9][0-9]*)$/.exec(t);
    if (m) return {web:"https://github.com/"+m[1]+"/pull/"+m[2]};
  }
  if (link.kind==="dispatch") return {dispatch:link.latest_dispatch};
  if (link.kind==="automation" && /^automation:[1-9][0-9]*$/.test(t)) return {job:Number(t.slice(11))};
  if (link.kind==="file") return {file:link.id};
  if (/^https?:\/\/[^\s/]+(?:\/[^\s]*)?$/i.test(t)) return {web:t};
  return {};
}

export function answerText(group,answers) {
  const lines=[];
  for (const q of group) {
    const value=String(answers[q.id]||"").trim().replace(/\s+/gu," ");
    if (!value) continue;
    const head=String(q.label??q.prompt).split("\n").find(Boolean)||"";
    lines.push(q.event_id && (q.groupSize||group.length)>1 ? head+" → "+value : value);
  }
  return lines.join("\n");
}
export function postingResult(post,result,error) {
  if (result?.errors?.length) {
    post.saved=post.blocked=true;
    post.error="記録済みです。会話への配送を確認してください。"+result.errors.join("\n");
  } else if (error!==undefined) {
    post.error=String(error);
    const replaced=post.answer && !!post.params.questionId && /item_changed/.test(post.error);
    post.blocked=replaced || !post.params.requestId || /item_closed|8000文字/.test(post.error);
    if (replaced) post.error="質問が変更されました。新しい質問を確認してください。";
  }
  return !!post.error;
}
export function backFromSnooze(v,custom) {
  if (v.picker==="calendar") {
    if (v.snoozeSlots) v.snoozeSlots=false;
    else {v.picker="customTime";v.snoozeFocus.focus();}
    return;
  }
  v.snoozeIndex=0;
  if (custom) { v.picker="later"; return; }
  const menu=v.itemMenu;
  if (menu?.mode==="snooze") {
    v.itemMenu=menu.fromSelection ? {...menu,mode:"move"} : null;
    v.picker="";
    v.itemListFocus.focus();
  } else {
    v.picker="state";
    v.editorFocus.focus();
  }
}
export const showDone=x=>x.state!=="needs_you" || !x.decision;

// Consume the first usable render, including a list with nothing to mark.
// The asynchronous sender still re-checks host, session and visible panel.
export function openedRange(v,key,botId) {
  if (!key || !botId || v.item || v.opening || v.itemOpening || v.restoreItemLater ||
      v.openedItemPanel===key) return 0;
  const rows=v.data.items.filter(x=>x.bot===botId && !x.personal);
  v.openedItemPanel=key;
  return rows.some(x=>x.unseen) ? rows.reduce((n,x)=>Math.max(n,x.last_event||0),0) : 0;
}
export function finishMove(v,selection,errors) {
  v.itemMenu=null;
  v.picker="";
  if (errors.length) {
    v.error=errors.join("\n");
    return;
  }
  v.itemAnchor=null;
  selection.clear();
  v.inputs.reason.set_value("");
}
