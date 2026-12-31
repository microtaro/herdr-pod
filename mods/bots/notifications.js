import { nonce } from "./model.js";

// A notification can outlive the panel. Only a local token goes to the OS.
// Missing or expired mappings fail closed, including after an app restart.
const localRoutes={};
const day=86400000;
const questionMove=x=>"question_move" in x ? x.question_move : x.question_event;
function register(routes,host,data,item) {
  const now=Date.now();
  const saved=Object.keys(routes).sort((a,b)=>routes[a].at-routes[b].at);
  for (let i=0;i<saved.length;i++)
    if (saved.length-i>=128 || now-routes[saved[i]].at>=day) delete routes[saved[i]];
  const token="question-"+nonce();
  routes[token]={at:now,host,root:data.root,env:data.environmentId,bot:item.bot,chat:item.chat,uid:item.uid,move:questionMove(item)};
  return "bots."+token;
}
const defaults = { needsPermission: true, taskComplete: true, couldNotFinish: true };
export function notificationChoices(bot) {
  let current;
  try {
    current = bot?.notification_prefs
      ? JSON.parse(bot.notification_prefs)
      : bot?.preferences
        ? JSON.parse(bot.preferences).notifications
        : bot?.notifications;
  } catch {}
  const choices = { ...defaults };
  for (const key of Object.keys(defaults))
    if (typeof current?.[key] === "boolean") choices[key] = current[key];
  return choices;
}

// Compare consecutive host snapshots. A saved transcript, an unmute, or a
// change in unread count is not a new completion.
export function notifications(before, data, host="", routes=localRoutes) {
  const calls = [];
  const muted = new Set(data.rooms.filter((r) => r.muted).map((r) => r.id));
  const bots = new Map(data.bots.filter((b) => !b.muted && !b.archived).map((b) => [b.id, b]));
  const chats = new Map(data.chats.map((c) => [c.id, c]));
  const old = new Map(before.chats.map((c) => [c.id, c]));
  const send = (chat, key, label, body) => {
    const bot = bots.get(chat?.bot);
    if (!bot || muted.has(chat.room) || !notificationChoices(bot)[key]) return;
    calls.push({ title: bot.name + "  ·  " + label, body: body || chat.title, level: "info" });
  };
  for (const a of data.approvals)
    if (!before.approvals?.some((r) => r.id === a.id))
      send(chats.get(a.chat), "needsPermission", "操作の許可");
  for (const item of data.items) {
    if (item.state!=="needs_you" || !questionMove(item) || item.personal || bots.get(item.bot)?.paused ||
        item.superseded || !/^i_[a-f0-9]{32}$/.test(item.uid)) continue;
    if (before.items.some(old=>old.uid===item.uid && questionMove(old)===questionMove(item))) continue;
    const chat=chats.get(item.chat);
    if (!chat || chat.closed || chat.bot!==item.bot || !data.root || !data.environmentId) continue;
    const q=data.questions.find(q=>q.item===item.id && (!q.event_id || q.event_id===item.question_event));
    const count=calls.length;
    send(chat,"needsPermission","対応が必要",q?.label||q?.prompt||item.title);
    if (calls.length>count) calls[count].action={name:register(routes,host,data,item)};
  }
  for (const c of data.chats) {
    const prev = old.get(c.id);
    if (
      !c.result_key ||
      c.running ||
      c.queued ||
      !prev ||
      (prev.result_key === c.result_key &&
        prev.last_delivery === c.last_delivery &&
        !prev.running &&
        !prev.queued)
    )
      continue;
    const type = c.result_key.split(":")[1];
    if (c.last_delivery === "sent") send(c, "taskComplete", "タスク完了");
    if (c.last_delivery === "failed" && ["worker", "automation", "auto"].includes(type))
      send(c, "couldNotFinish", "完了できませんでした");
  }
  return calls;
}

// The action only carries the locally generated contact ID. Do not put
// message content, a public key or a remote-supplied command in a toast.
export function lanNotice(lan, seen) {
  const m = lan?.latest;
  if (!m || !lan.unread || !(m.seq > (seen || 0)) || !/^[a-f0-9]{32}$/.test(m.contact)) return null;
  return {
    title: "LAN の依頼　" + m.sender + " から",
    body: (m.recipient ? m.recipient + " 宛て" : "あなた宛て") + "　·　未読 " + lan.unread + " 件を確認",
    level: "info",
    timeout: 12000,
    action: { name: "bots.lanInbox-" + m.contact },
  };
}

export function lanContact(command) {
  return /^lanInbox-([a-f0-9]{32})$/.exec(command)?.[1];
}

// Old actions may remain in the system notification center. They must never
// select an item on a different host, or an answer for a replacement question.
export function questionTarget(data,command,host="",routes=localRoutes) {
  if (!/^question-[a-z0-9]+$/.test(command)) return;
  const route=routes[command];
  if (!route || route.host!==host || route.root!==data.root || route.env!==data.environmentId ||
      !(Date.now()>=route.at && Date.now()-route.at<day)) return;
  const item=data.items.find(x=>x.uid===route.uid && x.bot===route.bot && x.chat===route.chat && questionMove(x)===route.move &&
    x.state==="needs_you" && !x.superseded && !x.personal);
  if (!item || !data.bots.some(b=>b.id===item.bot && !b.archived && !b.paused && !b.muted && notificationChoices(b).needsPermission)) return;
  const chat=data.chats.find(c=>c.id===item.chat && c.bot===item.bot && !c.closed);
  if (chat && !data.rooms.some(r=>r.id===chat.room && r.muted)) return {item,chat};
}
