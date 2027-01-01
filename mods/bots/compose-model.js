import { composeScope, selection, queueFor, performQueue, pendingHomeSwitch } from "./queue-model.js";
export { composeScope, selection } from "./queue-model.js";
import { nonce } from "./model.js";
import { stagedAgent } from "./launch-options.js";
import { goalCapability, goalError } from "./chat-goal.js";
import { composerMode, modeCommand, modeError, changeMode, canChangeMode } from "./chat-mode.js";
import { confirmChatWorkerStop } from "./work-view.js";
import { composing, enterAction, markdownEdit, recall } from "./compose-edit.js";
import { individualSendOrigin, composerSwitchError } from "./transcript-actions.js";

export function supportsComposer(v) {
  const beside=v.width>=708 && (v.mode==="edit" || v.mode==="connectors" && !v.connectors?.add);
  return v.active && !v.closed && !v.fleet?.settings && (v.mode==="home" || beside) && !v.room && !v.confirm && !v.popup &&
    !v.threadMenu && !v.composerMore && !v.composerPermissions && !v.openModels && !v.showAppearance &&
    !v.replyPopup && !v.bot?.shareViewer && !v.bot?.archived && !v.chat?.closed && !v.bot?.paused && ["home", "chat"].includes(v.chat?.kind);
}
export function chatChoices(rows, tree, bot, current, query) {
  const order = new Map(tree.filter((r) => !r.run && r.bot === bot).map((r,i) => [r.chatId || r.id, i]));
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return rows.filter((r) => r.bot === bot && r.id !== current && !r.self && !r.closed && !r.room &&
    ["home", "chat"].includes(r.kind) && words.every((q) =>
      [r.title, r.preview, r.lastSaid, r.lastAsked, r.kind].join(" ").toLowerCase().includes(q)))
    .sort((a,b) => (order.get(a.id) ?? Infinity) - (order.get(b.id) ?? Infinity) ||
      Number(b.kind === "home") - Number(a.kind === "home") || b.lastActivityAt - a.lastActivityAt);
}
export function botLink(bot, row, own) {
  const id = row && (row.kind !== "home" || own === bot.id) ? "bot-chat:" + bot.id + "/" + row.id : "bot:" + bot.id;
  return "[Bot: " + bot.name.replace(/[\\[\]]/g, "\\$&") + "](" + id + ")";
}
function mentionOptions(v, query) {
  const items=[], seen=new Set();
  for (const panel of [v,...(v.fleet?.panels || []).filter(p=>p!==v)]) {
    if (panel.closed || panel.data?.features?.bots===false) continue;
    const remote=panel!==v, env=panel.data?.environmentId;
    if (remote && (env===v.data.environmentId || panel.host.environmentId && env!==panel.host.environmentId)) continue;
    const roster=panel.data?.personalMentions, binding=v.data.offerBindings?.[env];
    // Going back to the primary desktop requires two existing registrations.
    // A missing client must never turn into a regular --on selection.
    const client=remote && panel.host.primary;
    const origin=v.data.environmentId;
    const back=client && v.host.machine && v.host.environmentId===origin &&
      panel.data?.offerBindings?.[origin];
    if (remote && !client && v.data.personalMentions && !binding) continue;
    const choices=new Map((roster?.choices || []).map((choice,i)=>[choice.id,{...choice,index:i}]));
    const labels=v.compose.purposes?.get(JSON.stringify([panel.host.key,env,panel.data?.root]));
    const bots=[...(panel.data?.bots || [])];
    if (!remote && roster?.chat===v.cid) bots.sort((a,b)=>
      (choices.get(a.id)?.index??Infinity)-(choices.get(b.id)?.index??Infinity));
    for (const bot of bots) {
      if (bot.archived || bot.shareViewer || !bot.name?.toLowerCase().includes(query)) continue;
      const key=JSON.stringify([env,bot.id]);
      if (seen.has(key)) continue;
      seen.add(key);
      const choice=choices.get(bot.id);
      const pair=client && back && binding && choice?.clientChat &&
        v.data.personalMentions?.clientProtocol===1 && roster?.clientProtocol===1
        ? {client:env,clientChat:choice.clientChat,returnBinding:back} : null;
      const token=remote && binding && roster?.version===1 && v.data.personalMentions?.version===1 &&
        (client ? pair && choice.clientToken : choice?.token);
      const unavailable=bot.paused || choice?.disabled==="Paused" ? "一時停止中" :
        client && (!binding || !back) ? "両方の端末で接続を登録してください" :
        remote && (!token || choice?.disabled) ? "この実行先には指名できません" : "";
      const selectionKey=pair ? JSON.stringify([origin,v.cid,binding,pair]) : binding;
      items.push({key,bot,name:bot.name,remote,unavailable,token,server:remote?env:null,binding,pair,selectionKey,
        dimmed:remote && panel.offline,host:remote?panel.host.name:undefined,
        detail:!remote && bot.id===v.bot.id?"自分の他の会話":labels?.get(bot.id)||bot.purpose||bot.does||bot.role});
    }
  }
  return items;
}

export function references(body, v) {
  let choices;
  const refs = [];
  for (const match of body.matchAll(/\[Bot: (?:\\.|[^\]\\\n])+\]\((bot|bot-chat):([^()\s]+)\)/g)) {
    const [bot, chat, extra] = match[2].split("/");
    if (bot.includes("@")) {
      choices ||= mentionOptions(v,"");
      const item=choices.find(row=>row.remote && row.token===match[0]);
      if (!item || item.unavailable) throw Error(item?.unavailable || "指名した実行先を確認してください。");
      if (refs.length>=128) throw Error("ボットの指名は128件までです。");
      const picked=v.compose.remoteMentions?.get(item.token);
      if (picked && picked!==item.selectionKey) throw Error("実行先の登録が変わりました。指名し直してください。");
      refs.push({host:item.server,server:item.server,bot:item.bot.id,binding:item.binding,...item.pair,picked:!!picked});
      continue;
    }
    if (extra || (match[1] === "bot-chat") !== !!chat)
      throw Error("指名した会話を確認してください。");
    const target = v.data.bots.find((b) => b.id === bot);
    if (!target || target.archived || target.shareViewer || target.paused) throw Error("指名したボットが見つからないか、停止中です。");
    if (chat === v.cid || !chat && bot === v.bot.id) throw Error("自分の別の会話を選んでください。");
    if (chat) {
      const read = v.compose?.reads.get(bot);
      if (read && (read.host && read.host!==v.host.key || read.rpc && read.rpc!==v.rpc))
        throw Error("指名した会話の実行先が変わりました。");
      if (!read || read.loading) throw Error("指名した会話を確認しています。");
      if (read.error) throw Error("会話の確認に失敗しました。再試行してください。");
      const row = read.rows.find((r) => r.id === chat && r.bot === bot);
      if (!row || row.room || !["home","chat"].includes(row.kind)) throw Error("指名した会話の担当が異なります。");
      if (row.closed) throw Error("指名した会話が終了しました。");
    }
    if (refs.length>=128) throw Error("ボットの指名は128件までです。");
    refs.push({ host:v.data.environmentId, bot, chat });
  }
  return refs;
}
export function readChats(v, cx, bot, retry = false) {
  const state = v.compose, origin = selection(v), scope = composeScope(v), entry = state.reads.get(bot);
  if (!origin || !v.rpc) return;
  const revision=JSON.stringify(v.data.chats.filter((r)=>r.bot===bot)
    .map((r)=>[r.id,r.closed,r.title,r.kind,r.latest,r.preview,r.room]));
  if (entry && entry.rpc===v.rpc && entry.scope===scope) {
    if (!retry && entry.revision===revision) return;
    if (entry.loading) { entry.again=true; entry.revision=revision; return; }
  }
  const request = { loading: true, host:v.host.key, rpc:v.rpc, scope, revision };
  state.reads.set(bot, request);
  const rpc = v.rpc;
  const current = () => v.compose === state && state.reads.get(bot)===request && composeScope(v)===scope && !v.closed && v.rpc === rpc && v.cid === origin.chat &&
    v.host.key === request.host && v.drafts.key === state.key && v.data.environmentId === origin.expectedEnvironment && v.data.root === origin.expectedRoot;
  cx.spawn(async (c) => {
    try {
      await c.sleep(0);
      if (!current()) return;
      const { chats } = await rpc.call("bots.chats", { botId:bot, all:true, expectedEnvironment:origin.expectedEnvironment,
        expectedRoot:origin.expectedRoot, ...(v.host.machine || bot !== origin.botId ? {} : { callerSessionId:origin.chat }) });
      if (current() && !request.again) {
        if (!Array.isArray(chats)) throw Error("会話の一覧を確認できません。");
        request.rows = chats;
      }
    } catch (err) {
      if (current()) request.error = String(err);
    } finally {
      request.loading = false;
      if (current()) {
        if (request.again) readChats(v,c,bot,true);
        c.notify();
      }
    }
  });
}

export function readPurposes(v,cx) {
  const s=v.compose;
  if (!s || v.offline || !supportsComposer(v)) return;
  s.purposes ||= new Map();
  for (const panel of v.fleet?.panels || [v]) {
    if (!panel.ready || panel.offline || panel.closed || !panel.rpc) continue;
    const {host,data,rpc}=panel, origin=individualSendOrigin(host,data);
    if (!origin) continue;
    const key=JSON.stringify([host.key,origin.expectedEnvironment,origin.expectedRoot]);
    if (s.purposes.has(key)) continue;
    const labels=new Map();
    s.purposes.set(key,labels);
    cx.spawn(async(c)=>{
      await c.sleep(0);
      const live=()=>v.compose===s && !v.closed && !panel.closed && !panel.offline && panel.rpc===rpc &&
        panel.host.key===host.key && panel.data.environmentId===origin.expectedEnvironment && panel.data.root===origin.expectedRoot;
      if (!live()) return;
      try {
        const {bots}=await rpc.call("bots.list",{...origin,withoutChats:true});
        if (!live() || !Array.isArray(bots)) return;
        for (const b of bots) if (!b.archived && typeof b.specialty==="string") labels.set(b.id,b.specialty);
        c.notify();
      } catch { /* The bot name remains usable without optional purpose text. */ }
    });
  }
}

function skillTarget(v) {
  return v.compose.nextAgent?.agent || stagedAgent(v.chat,v.bot)?.agent || v.chat.pending_agent || v.chat.agent;
}

export function readSkills(v,cx,retry=false) {
  const s=v.compose, origin=selection(v), input=v.inputs.message;
  if (!s || !origin || v.data.chatSkills!==1) return;
  const agent=skillTarget(v), prefix=agent==="codex"?"$":"/", scope=composeScope(v);
  const match=/(?:^|\s)([$/])([^\s@/$]*)$/.exec(input.value().slice(0,input.selected_range().start));
  if (!s.focus || v.editQueue || s.composing || s.hidden===input.value() ||
      v.drafts.state.goal || !match || match[1]!=="/" && match[1]!==prefix ||
      match[1]==="$" && /^(?:[-0-9(?]|_(?:$|[^\w:-])|(?:PATH|HOME|USER|SHELL|PWD|TMPDIR|TEMP|TMP|LANG|TERM|XDG_CONFIG_HOME)(?![\w:-]))/.test(match[2])) {
    s.skills=null;
    return;
  }
  if (!retry && s.skills?.scope===scope && s.skills.agent===agent) return;
  const task=s.skills={scope,agent,prefix,loading:true}, rpc=v.rpc;
  const current=()=>!v.closed && v.compose===s && s.skills===task && v.rpc===rpc &&
    composeScope(v)===scope && agent===skillTarget(v);
  cx.spawn(async c=>{
    await c.sleep(0);
    if (!current()) return;
    try {
      const result=await rpc.call("chat.skills",{...origin,skillsAgent:agent});
      if (!current()) return;
      if (result?.chat!==origin.chat || result.bot!==origin.botId || result.agent!==agent ||
          result.prefix!==prefix || !Array.isArray(result.entries)) throw Error();
      task.entries=result.entries;
    } catch { task.error=true; }
    if (current()) { task.loading=false; c.notify(); }
  });
}

export function promptChoices(v) {
  if (!supportsComposer(v) || !v.compose || v.editQueue || !v.compose.focus || v.compose.paste) return;
  const s = v.compose, input = v.inputs.message, text = input.value();
  if (s.hidden === text) return;
  const { start, end } = input.selected_range();
  if (start !== end) return;
  const head = text.slice(0, start);
  const match = /(?:^|\s)([@/$])([^\s@/$]*)$/.exec(head);
  const at = match && start - 1 - match[2].length;
  if (s.drill && (start < s.drill.start || !head.startsWith(s.drill.head) || head.slice(s.drill.start).includes("\n")))
    s.drill = null;
  let options, loading, from = at, error, dispatch = false;
  if (s.drill) {
    const picked = s.drill.bot;
    const read = s.reads.get(picked.id);
    from = s.drill.from;
    loading = !read || read.loading;
    error = read?.error;
    options = chatChoices(read?.rows || [], v.chatList?.rows || v.data.chats, picked.id, v.cid,
      head.slice(s.drill.start)).map((chat) => ({
        bot:picked, chat, name:chat.title || "新しい会話", detail:chat.preview || chat.lastSaid || chat.lastAsked,
      }));
  } else if (!match) return;
  else if (match[1] === "/") {
    dispatch = !text.slice(0,from).trim() && !text.slice(start).trim();
    if (v.drafts.state.goal) return;
    const goal=goalCapability(v), mode=composerMode(v);
    const modes=[];
    if (canChangeMode(v,mode,"plan")) modes.push(["plan","計画モードにする",mode]);
    if (mode?.agent==="codex" && canChangeMode(v,mode,"default")) modes.push(["default","計画モードを解除",mode]);
    const offer=v.data.forkAvailability;
    const unavailable=from!==0 ? "" : v.sidePlacement ? "分岐の処理中です" :
      !offer || offer.chat!==v.cid ? "" : offer.allowed===false ? "GitHub 専用の会話は分岐できません。" :
      offer.workingDirectory===false ? "分岐元の作業場所がありません" : "";
    options = [...modes,...(goal?[["goal","目標を設定"]]:[]),["compact","会話を圧縮"],["side","別の会話で質問"],["btw","別の会話で質問"]]
      .filter(([cmd]) => cmd.startsWith(match[2].toLowerCase()) && !composerSwitchError(v,"/"+cmd))
      .map(([cmd,detail,row]) => ({ cmd, name:"/" + cmd, detail, goal:cmd==="goal"?goal:null,
        ...(["side","btw"].includes(cmd) ? {completeOnly:true, unavailable} : {}),
        ...(row ? {row,composer:s,scope:composeScope(v)} : {}) }));
  } else if (match[1]==="$") {
    options=[];
  } else {
    const q = match[2].toLowerCase();
    options = mentionOptions(v,q);
    loading = s.files?.loading;
    for (const name of s.files?.names || []) {
      if (name.toLowerCase().includes(q)) options.push({ file:name, name, detail:s.files.cwd });
    }
  }
  const skills=s.skills;
  if (!s.drill && skills && (skills.prefix===match[1] || match[1]==="/") && skills.scope===composeScope(v) &&
      skills.agent===skillTarget(v) && v.data.chatSkills===1 && !v.drafts.state.goal) {
    const q=match[2].toLowerCase();
    for (const row of skills.entries || []) {
      if (!row.name.toLowerCase().includes(q)) continue;
      const token=skills.prefix+row.name;
      if (!text.slice(0,from).trim() && /^\/(?:plan|default|goal|side|btw|compact)$/i.test(token)) continue;
      options.push({name:token,token,detail:row.path,skill:row,source:skills});
    }
    loading=skills.loading;
    error=skills.error;
  }
  if (!options.length && !loading && !error && !s.drill) return;
  return { from, at:start, options, index:Math.min(s.index || 0,Math.max(0,options.length - 1)), text, loading, dispatch, error };
}

export { bytes, storePaste } from "./chat-draft.js";
export function reordered(files, order) {
  if (new Set(order).size !== order.length || new Set(files).size !== files.length) return files;
  const present = new Set(files), moving = order.filter((f) => present.has(f));
  if (moving.length < 2) return files;
  const included = new Set(moving);
  let next = 0;
  return files.map((f) => included.has(f) ? moving[next++] : f);
}
export function queuedHead(v) {
  if (v.page || v.editQueue || v.compose?.stopping || v.compose?.pending || v.busy || v.confirm) return;
  const q=queueFor(v);
  if (q) {
    const m=q.cards[0];
    if (!m || m.id!==q.leading || m.another || m.interrupt || q.stopping || m.paused || q.limit || q.asking || !m.sendable || m.editing || m.command ||
        m.held || m.returned || m.role!=="owner" && !(m.role==="automation" && !q.turn && !v.chat.running) ||
        v.chat.running && !m.steerable) return;
    return m;
  }
  return !v.page && v.data.messages?.find((m) => m.chat === v.cid && m.delivery === "queued" &&
    m.role === "owner" && !m.item && !m.purpose && !m.nonce?.startsWith?.("goal/") && m.steer !== 2);
}
export function queueAction(v, cx, m, action, body, head = false) {
  const origin = selection(v);
  if (!m || !origin || v.busy || v.rewinding || v.bot.paused || v.chat.closed || m.chat !== v.cid) return;
  if (head && (v.chat.running && !["claude","codex"].includes(v.chat.agent) || !v.chat.running && !m.fingerprint || m!==queuedHead(v))) return;
  if (m.fingerprint) return performQueue(v,cx,queueFor(v),action,m,undefined,head);
  const edit = v.editQueue;
  v.request(cx, "chat.queue", { ...origin, id:m.id, expected:m.body, action, body, head }, () => {
    if (edit && edit === v.editQueue && edit.id === m.id) {
      edit.input.release();
      v.editQueue = null;
      if (v.drafts.key === edit.key) v.inputs.message.focus();
    }
  });
}
export function primary(v, alternate = false) {
  const state = v.drafts.state;
  const raw=v.inputs.message.value(), mode=composerMode(v), cmd=modeCommand(v,raw);
  const content = !!(raw.trim() || state.files.length);
  const queue=queueFor(v);
  const flip=!!(alternate && v.chat.running && !v.compose?.stopping && !queue?.stopping);
  const command=queue?.cards.some(m=>m.command && !m.held && !m.returned);
  // An exit (including approval) changes future sends only. A running
  // turn admitted with an explicit mode cannot take a follow-up.
  const fixedTurn=Number.isSafeInteger(queue?.turn) && queue.turn>0 && queue.turnInteractionMode!=null;
  const steer = !fixedTurn && !pendingHomeSwitch(v.chat) && !cmd && mode?.mode!=="plan" && !command &&
    (!v.compose?.nextAgent || v.compose.nextAgent.agent===v.chat.agent) && ["codex","claude"].includes(v.chat.agent) && !state.files.length &&
    flip !== (v.bot.follow === "steer" || (v.bot.follow !== "queue" && !v.data.queueFollow));
  const emptyRunning = !v.editQueue && !state.goal && v.chat.running && !content;
  const head = (emptyRunning && alternate && steer && !v.compose?.spent && queuedHead(v)) || null;
  const stop = emptyRunning && !head;
  const action = v.editQueue ? "保存" : head ? "順番待ちの先頭を実行中に追記" : stop ? "停止" :
    cmd && !cmd.prompt ? cmd.mode==="plan" ? "計画モードにする" : "計画モードを解除" :
    v.chat.running ? steer ? "実行中に追記" : "順番待ちに追加" : "送信";
  const reason = v.offline ? "再接続後に送信できます" : v.bot.shareViewer || v.bot.archived ? "このボットの入力欄は使用できません" :
    v.busy || v.rewinding || queueFor(v)?.stopping || v.compose?.pending || v.compose?.stopping || v.editQueue?.saving ? "処理中です" :
    v.editQueue?.acquiring ? "編集中の保留を確認しています" :
    v.editQueue ? !v.editQueue.input.value().trim() && !v.editQueue.message.attachments?.length ? "本文を入力してください" : "" :
    v.compose?.paste ? "貼り付けを準備中です" : content && composerSwitchError(v,raw) || modeError(v,cmd,mode) ||
    goalError(v,raw) || (!content && !stop && !head ? "本文か添付が必要です" : "");
  return { stop, action, reason, steer, head };
}

export function assign(v, body, start = body.length, end = start) {
  const input=v.inputs.message;
  v.compose.setting=true;
  try {
    input.set_value(body);
    input.set_selected_range({ start, end });
    v.drafts.edit(body);
  } finally { v.compose.setting=false; }
}

// Built-in command names are ASCII. Keep following prose and line breaks,
// replacing a matching continuation of the typed name and one space.
function commandEnd(menu,cmd) {
  const query=menu.text.slice(menu.from+1,menu.at);
  const rest=/^[\w:-]*/.exec(menu.text.slice(menu.at))[0];
  let end=menu.at;
  if (query && cmd.startsWith((query+rest).toLowerCase())) end+=rest.length;
  return menu.text[end]===" " ? end+1 : end;
}

export function pick(v,cx,menu,index,drill=false,run=false) {
  const s=v.compose, item=menu.options[index], input=v.inputs.message;
  if (!item || !s || input.value()!==menu.text || s.key!==v.drafts.key || !supportsComposer(v)) return;
  if (item.skill) {
    if (s.skills!==item.source || item.source.scope!==composeScope(v) || s.composing ||
        item.source.agent!==skillTarget(v) || v.editQueue || v.drafts.state.goal) return;
    const skills=v.drafts.state.skills || [];
    if (skills.length>=16 && !skills.some(r=>r.path===item.skill.path)) {
      v.error="スキルは16件までです。";
      return;
    }
  }
  if (item.key) {
    const current=mentionOptions(v,"").find(row=>row.key===item.key);
    if (!current || item.token!==current.token || item.selectionKey!==current.selectionKey || current.unavailable) {
      v.error=current?.unavailable || "指名先が変わりました。もう一度選んでください。";
      return;
    }
  }
  if (item.unavailable) { v.error=item.unavailable; return; }
  if (item.row) {
    if (s!==item.composer || composeScope(v)!==item.scope || s.composing || v.editQueue || v.drafts.state.goal) return;
    if (run && (s.paste || v.drafts.state.files.length)) {
      v.error="コマンドを送る前に添付を外してください。";
      return;
    }
    const body=menu.text.slice(0,menu.from)+menu.text.slice(commandEnd(menu,item.cmd));
    changeMode(v,cx,item.row,item.cmd,()=>{
      if (input.value()!==menu.text) return;
      assign(v,body,menu.from);
      s.hidden=body;
    });
    return;
  }
  if (item.bot && !item.remote && !item.chat && (drill || item.bot.id===v.bot.id)) {
    s.drill={ bot:item.bot, from:menu.from, start:menu.at, head:menu.text.slice(0,menu.at) };
    s.index=0;
    readChats(v,cx,item.bot.id,true);
    input.focus();
    return;
  }
  if (item.goal) {
    if (goalCapability(v)!==item.goal || s.paste) return;
    const body=menu.text.slice(0,menu.from)+menu.text.slice(menu.at);
    v.drafts.update({goal:item.goal,body});
    assign(v,body,menu.from);
    s.hidden=body;
    input.focus();
    return;
  }
  if (item.cmd && run && (s.paste || v.drafts.state.files.length)) {
    v.error="コマンドを送る前に添付を外してください。";
    return;
  }
  const token=item.cmd ? item.name : item.file ? "@"+item.file : item.token || botLink(item.bot,item.chat,v.bot.id);
  const value=menu.text.slice(0,menu.from)+token+(run?"":" ");
  const end=item.skill ? commandEnd(menu,item.skill.name.toLowerCase()) : item.completeOnly ? commandEnd(menu,item.cmd) : menu.at;
  assign(v,value+menu.text.slice(end),value.length);
  if (item.skill) {
    v.drafts.update({skills:[...(v.drafts.state.skills || []),item.skill]});
    s.skills=null;
  }
  if (item.remote) (s.remoteMentions ||= new Map()).set(token,item.selectionKey);
  s.index=0;
  s.hidden=input.value();
  s.drill=null;
  input.focus();
  if (run && item.cmd && menu.dispatch) v.send(cx);
}

export function stopRunning(v,cx) {
  const origin=selection(v), key=v.drafts.key;
  const queue=queueFor(v);
  const message=queue?.turn?{id:queue.turn}:v.data.messages?.find((m)=>m.chat===v.cid && m.delivery==="running");
  // A long reply can push the initiating post out of the loaded history.
  const retained = v.chat?.kind === "worker" && v.data.workerTurn?.chat === v.cid &&
    v.data.dispatches?.find((d) => d.worker === v.cid)?.ended;
  if (!origin || (!message && !retained && !queue?.stopFence) || v.busy || v.confirm || v.compose?.stopping) {
    v.error="実行中の依頼を確認できません。最新の会話を開いてください。"; return;
  }
  if (v.chat.kind === "worker") return confirmChatWorkerStop(v,cx,message?.id);
  const scope=composeScope(v), s=v.compose;
  const params={...origin,runningMessage:message?.id,...(queue?{stopFence:queue.stopFence,operationId:nonce()}:{})};
  v.confirm={ message:queue?"この端末を停止し、送信待ちの発言を保留しますか？":"この端末を停止し、保留中の依頼を取り消しますか？", yes:"停止", save(c){
    if (v.drafts.key===key && v.active && v.cid===origin.chat && !v.busy && composeScope(v)===scope && selection(v)) {
      if (s) s.stopping=true;
      v.request(c,"stop",params,undefined,()=>{if (s) s.stopping=false;});
    }
  }};
  cx.notify();
}

// Bound actions and native submit can describe the same press.
export function dispatchInput(v,key,event,cx,mode,source) {
  const s=v.compose;
  if (!s || !supportsComposer(v) || !v.canUseComposer()) return false;
  if (key.endsWith("enter")) {
    if (s.held && s.channel!==source) return true;
    if (s.held) event={...event,is_held:true};
    s.held=true;
    s.channel=source;
  }
  return keyAction(v,key,event,cx,mode);
}
export function submitChord(event,mac) {
  const mod=mac?"cmd-":"ctrl-";
  return (event.secondary?mod:"")+(event.shift?"shift-":"")+"enter";
}
export function keyAction(v,key,event,cx,mode) {
  const s=v.compose;
  if (!s || !supportsComposer(v) || v.editQueue || !v.canUseComposer()) return false;
  if (composing(event) || s.composing) return key.endsWith("enter");
  if (s.key!==v.drafts.key || s.chat && s.chat!==v.cid || s.host && s.host!==v.host.key) return false;
  const input=v.inputs.message, text=input.value(), range=input.selected_range();
  const enter=enterAction(key,mode), menu=promptChoices(v);
  const send=enter==="send" || enter==="alternate";
  const skip=mode!=="enter" && send || enter==="newline" && key.includes("alt");
  if (menu && enter!=="head") {
    const n=menu.options.length;
    if (key==="up" || key==="down") {
      if (n) {
        s.index=(menu.index+n+(key==="up"?-1:1))%n;
        v.mentionScroll.scroll_to_item(s.index+Number(!!s.drill)+Number(!!menu.loading));
      }
      return true;
    }
    if (s.drill && (key==="escape" || (range.start===s.drill.start && ["left","backspace"].includes(key)))) {
      s.drill=null; s.index=0; return true;
    }
    if (key==="escape") { s.hidden=text; return true; }
    const option=menu.options[menu.index];
    if (option?.cmd && send && (option.completeOnly ? menu.from===0 : menu.dispatch)) {
      // Completing a fork command leaves the question for a separate submit.
      pick(v,cx,menu,menu.index,false,!option.completeOnly);
      return true;
    }
    if (key==="right" && option?.bot && !option.remote && !option.chat && !option.unavailable && (!text[range.start] || /\s/.test(text[range.start]))) {
      pick(v,cx,menu,menu.index,true); return true;
    }
    if (!skip && !key.includes("shift") && (key==="tab" || enter)) {
      if (n) { pick(v,cx,menu,menu.index); return true; }
      if ((s.drill || menu.loading) && enter!=="newline") return true;
    }
  }
  if (key==="escape") {
    if (v.reader?.open || v.reader?.preview!=null || event.defaultPrevented || v.messageMenu || v.threadRename || v.chatTabMenu || v.chatActions || v.scheduleCard) return false;
    if (v.drafts.state.reply) v.drafts.update({reply:undefined});
    else if (v.chat.running && !event.is_held && !queueFor(v)?.setup) stopRunning(v,cx);
    else return false;
    return true;
  }
  if (enter==="head") {
    if (!event.is_held) queueAction(v,cx,queuedHead(v),"send",undefined,true);
    return true;
  }
  if (!menu && ["up","down"].includes(key) && !v.drafts.state.files.length) {
    const prompts = v.reader?.outline ?? v.data.messages;
    const next=recall(prompts,s.recall,text,range,key==="up"?-1:1);
    if (next) {
      assign(v,next.text);
      if (next.skills || v.drafts.state.skills) v.drafts.update({skills:next.skills || []});
      s.recall=next;
      s.hidden=next.text;
      return true;
    }
  }
  if (!menu && !(send && mode!=="enter") && !key.includes("ctrl") && !key.includes("cmd")) {
    const edit=markdownEdit(text,range,enter?"enter":key,enter==="newline");
    if (edit) { assign(v,edit.body,edit.start,edit.end); return true; }
  }
  if (send) {
    if (event.is_held) return true;
    const alt=enter==="alternate";
    if (alt && !text.trim() && !v.drafts.state.files.length && !v.drafts.state.goal) {
      const {head}=primary(v,true);
      if (head) queueAction(v,cx,head,"send",undefined,true);
    } else v.send(cx,alt);
    return true;
  }
  if (enter==="newline") {
    assign(v,text.slice(0,range.start)+"\n"+text.slice(range.end),range.start+1);
    return true;
  }
  return false;
}
