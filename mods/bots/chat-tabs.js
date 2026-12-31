import { props, run, shared, setShared, window as herdrWindow } from "herdr";
import { Popup } from "gpui-base";
import { button, row, col, small, line, theme } from "./ui.js";
import { chatScope, orderedTabs, closeVisibleTab, reopenCandidate, startSideChat, visibleElsewhere } from "./chat-list.js";
import { profileOrigin } from "./profile.js";

const tabKey = (v) => "bots.chatTabs:" + chatScope(v);

export function tabStyles(v) {
  return shared(tabKey(v)) || {};
}

function changeStyle(v, id, edits) {
  const styles = tabStyles(v);
  setShared(tabKey(v), { ...styles, [id]: { ...styles[id], ...edits } });
}

function history(v) {
  const key = chatScope(v);
  if (!v.closedTabs) v.closedTabs = new Map();
  if (!v.closedTabs.has(key)) v.closedTabs.set(key, []);
  return v.closedTabs.get(key);
}

function closeTabs(v, cx, targets) {
  const scope = chatScope(v), origin = profileOrigin(v), rpc = v.rpc;
  if (!scope || !origin || v.busy || v.offline || !targets.length) return;
  const current = () => v.active && !v.closed && !v.offline && chatScope(v) === scope && v.rpc === rpc;
  const close = (ctx) => {
    if (!current() || v.busy) return;
    const stamp = v.cancelSidebarOpen();
    const styles = tabStyles(v);
    const all = orderedTabs(v, styles);
    const home = all.find((c) => c.kind === "home");
    if (!home) return;
    const selected = all.filter((c) => targets.includes(c.id) && c.kind === "chat" && !c.closed && !styles[c.id]?.pin);
    v.busy = true;
    ctx.spawn(async (c) => {
      try {
        for (const tab of selected) {
          if (!current() || stamp !== v.navigationStamp || tabStyles(v)[tab.id]?.pin) break;
          const live = v.data.chats.find((r) => r.bot === tab.bot && r.id === tab.id);
          if (!live || live.closed || live.kind !== "chat") continue;
          const style = tabStyles(v)[tab.id] || {};
          const keep = visibleElsewhere(shared("bots.visibleChatTabs"),v.fleet.sidebarOwner,scope,tab.id);
          if (await closeVisibleTab(v,rpc,origin,tab,style,all.indexOf(tab),keep,stamp) &&
              current() && tab.id === v.cid && stamp === v.navigationStamp)
            v.select(c, home.id, null, { automatic: true });
        }
      } catch (e) {
        if (current()) v.error = String(e);
      } finally {
        v.busy = false;
        if (current()) v.reload(c);
        c.notify();
      }
    });
  };
  history(v);
  if (v.data.chats.some((t) => targets.includes(t.id) && t.bot === v.bot.id && (t.running || t.queued)))
    v.confirm = { message: "実行中のタブを閉じますか？ 作業は続きます。", yes: "閉じる", save: close };
  else close(cx);
}

export function closeTab(v, cx, id) {
  v.switchChat(cx, (c) => closeTabs(v,c,[id]));
}

export function reopenTab(v, cx) {
  const scope = chatScope(v), origin = profileOrigin(v), rpc = v.rpc;
  if (!scope || !origin || v.busy || v.offline || v.confirm) return;
  let candidate = reopenCandidate(history(v), v, orderedTabs(v, tabStyles(v)));
  if (!candidate) return;
  const stamp = v.cancelSidebarOpen(), bot = v.bot.id;
  const current = () => !v.closed && v.active && !v.offline && v.rpc === rpc &&
    scope === chatScope(v) && v.navigationStamp === stamp;
  v.busy = true;
  cx.spawn(async (c) => {
    try {
      while (candidate && current()) {
        const result = await rpc.call("chat.tab", { chat:candidate.id, bot, visible:true, ifPresent:true, ...origin });
        if (!current()) {
          // The write may have committed. Mask it in this window only,
          // preserving the original style and position for another attempt.
          if (!v.closed && !result?.missing && !(scope === chatScope(v) && v.cid === candidate.id)) {
            v.hiddenTabs ||= new Set();
            v.hiddenTabs.add(scope + candidate.id);
          }
          return;
        }
        v.closedTabs.set(scope, history(v).filter((row) => row.id !== candidate.id));
        if (result?.missing) {
          candidate = reopenCandidate(history(v), v, orderedTabs(v, tabStyles(v)));
          continue;
        }
        changeStyle(v, candidate.id, { color:candidate.color, pin:candidate.pin, index:candidate.index });
        v.select(c,candidate.id,null,{restored:true});
        return;
      }
    } catch (e) {
      if (v.rpc === rpc && scope === chatScope(v)) v.error = String(e);
    } finally {
      v.busy = false;
      if (!v.closed && v.rpc === rpc) v.reload(c);
      c.notify();
    }
  });
}

export function chatTabCommand(v, command, cx) {
  if (!v || !v.active || v.mode !== "home" || !v.chat || !chatScope(v) || v.confirm ||
      v.busy || v.offline || !["home","chat"].includes(v.chat.kind)) return false;
  if (command === "reopen-chat") reopenTab(v,cx);
  else if (command === "new-agent" || command.startsWith("new-agent-")) {
    const agent = command === "new-agent" ? v.bot.agent : command.slice("new-agent-".length);
    if (v.agentOptions) startSideChat(v,cx,agent);
    else {
      const rpc = v.rpc, scope = chatScope(v), origin = profileOrigin(v), id = v.cid, stamp = v.cancelSidebarOpen();
      const current = () => !v.closed && v.active && !v.offline && v.mode === "home" && !v.confirm &&
        v.rpc === rpc && v.cid === id && v.navigationStamp === stamp && chatScope(v) === scope;
      cx.spawn(async (c) => {
        try {
          const result = await rpc.call("snapshot",{editor:true,...origin});
          if (!current() || result.environmentId !== origin.expectedEnvironment || result.root !== origin.expectedRoot) return;
          v.agentOptions = result.choices?.agents;
          startSideChat(v,c,agent);
        } catch (e) {
          if (current()) v.error = String(e);
        }
        c.notify();
      });
    }
  } else if (command === "close-chat") closeTab(v,cx,v.cid);
  else if (command.startsWith("select-chat-")) {
    const tabs = orderedTabs(v, tabStyles(v));
    const n = Number(command.slice(12));
    const tab = tabs[n === 9 ? tabs.length - 1 : n-1];
    if (!tab) return false;
    v.switchChat(cx, (c) => v.select(c,tab.id));
  } else return false;
  cx.notify();
  return true;
}

export function chatTabKey(v, e, cx) {
  if (e.is_held) return false;
  const mod = herdrWindow()?.platform === "macos" ? "cmd-" : "ctrl-";
  if (!e.keystroke.startsWith(mod)) return false;
  const key = e.keystroke.slice(mod.length);
  if (/^[1-9]$/.test(key)) return chatTabCommand(v,"select-chat-" + key,cx);
  if (key === "shift-t") return chatTabCommand(v,"reopen-chat",cx);
  if (key === "w") return chatTabCommand(v,"close-chat",cx);
  if (mod === "cmd-" && key === "alt-t") return chatTabCommand(v,"new-agent",cx);
  return false;
}

export function tabActions(v, el, tab, tabs, style) {
  const id = tab.id;
  const popup = Popup.new("tab-actions-" + id, el.on_mouse_down("right", (_,c) => {
    v.chatTabMenu = id;
    c.stop_propagation();
    c.notify();
  })).anchor("top_left");
  if (v.chatTabMenu !== id) return popup;
  const menu = col(1).w(224).p(6).bg(theme().surface).rounded(9).shadow_lg()
    .id("chat-tab-menu").on_mouse_down_out((_,c) => { v.chatTabMenu = ""; c.notify(); });
  const choice = (key, label, action, enabled = true) =>
    menu.child(button(key,label,(c) => {
      if (!enabled) return;
      v.chatTabMenu = "";
      action(c);
    }).opacity(enabled ? 1 : 0.4));
  if (tab.kind === "chat" && !tab.closed) {
    choice("rename-tab", "名前を変更", (cx) => v.switchChat(cx,(c) => {
      if (v.cid !== id) v.select(c,id);
      v.renaming = true;
      v.inputs.rename.set_value(tab.title);
      v.inputs.rename.focus();
    }));
    choice("pin-chat", style.pin ? "ピン留めを解除" : "ピン留め",
      () => changeStyle(v,id,{ pin:!style.pin }), style.pin || (!v.bot.shareViewer && !v.host.machine));
  }
  const colors = row(1);
  for (const color of ["","#e14447","#eb7929","#4da966","#4480d0","#9364de"])
    colors.child(button("tab-color-" + color,small(color ? "●" : "◉",color || theme().muted),() => {
      changeStyle(v,id,{color});
      v.chatTabMenu = "";
    }).px(6).tooltip(color || "色なし"));
  menu.child(colors).child(line());
  choice("close-chat-tab", "タブを閉じる", (c) => closeTab(v,c,id), tab.kind === "chat" && !tab.closed && !style.pin);
  const others = tabs.filter((t) => t.id !== id && t.kind === "chat" && !t.closed && !tabStyles(v)[t.id]?.pin);
  choice("close-other-chats","ほかのタブを閉じる",(c) => v.switchChat(c,(ctx) => closeTabs(v,ctx,others.map((t) => t.id))), !!others.length);
  choice("reopen-closed-chat","閉じたタブを再度開く",(c) => reopenTab(v,c), !!history(v).length);
  return popup.content(menu);
}

export function splitChat(v, direction) {
  const origin = profileOrigin(v);
  if (!props()?.pane || !origin || !v.bot || !v.chat || v.chat.closed || v.room) return;
  run("pane.split", { pane: props().pane, direction, mod:"bots",
    props:{ host:v.host.key, binding:v.host, initialHost:v.host.key, requiredHost:v.host.key, origin, chatPane:true,
      sizeScope:props().sizeScope || props().overlay,
      tabs:[{ kind:"bot", id:v.bot.id, chat:v.cid, name:v.bot.name }] } });
}
