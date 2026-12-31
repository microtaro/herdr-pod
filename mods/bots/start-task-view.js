import { pickFiles, focused, shared, window } from "herdr";
import { nonce } from "./model.js";
import { profileOrigin } from "./profile.js";
import { draftKey } from "./chat-draft.js";
import { avatar, col, row, fill, field, clip, button, scroll, small, title, theme } from "./ui.js";
import { sidebarRows, arrangeRows } from "./sidebar-list.js";
import { sortRows } from "./sidebar-order.js";
import { pinsFor } from "./selection.js";
import { hostPath } from "./host.js";
import { taskChoices, submitTask } from "./start-task.js";

export function openTask(v) {
  if (v.tabs || v.busy || v.startingTask || v.offline) return;
  v.mode = "taskStart";
  v.inputs.taskQuery.set_value("");
  v.inputs.taskText.focus();
}

function orderedContacts(v) {
  const panels = v.fleet.panels;
  const rows = sidebarRows(panels).rows;
  return arrangeRows(panels,sortRows(rows,v.sort),{ ...pinsFor(v),folded:false },"",v.sort)
    .groups.flatMap((g) => g.ordered);
}

function runTask(v, cx) {
  const selected = v.taskPick;
  const { choice } = taskChoices(orderedContacts(v),selected,"");
  if (v.startingTask || !choice?.ready || v.mode !== "taskStart") return;
  const panel = choice.row.panel;
  const text = v.inputs.taskText.value(), files = v.taskFiles || [];
  const signature = JSON.stringify([selected.key,selected.revision,selected.agent,text,files]);
  if (v.taskJob?.signature !== signature) v.taskJob = { signature, text, files };
  // A reconnect can replace the RPC and panel. Keep receipts scoped to the
  // originally selected host, environment, root, recipient and revision.
  v.taskJob.contact = { ...choice,picked:selected };
  v.taskJob.rpc = panel.rpc;
  const job = v.taskJob, stamp = v.cancelSidebarOpen();
  const pane = focused()?.pane;
  const front = () => !v.closed && v.active && window()?.active && !v.confirm && v.mode === "taskStart" &&
    pane === focused()?.pane && v.navigationStamp === stamp && v.taskJob === job &&
    job.rpc === panel.rpc && !panel.closed && !panel.offline && panel.data.root === choice.row.root &&
    panel.data.environmentId === choice.row.environment;
  v.startingTask = true;
  v.error = "";
  cx.spawn(async (c) => {
    try {
      const id = await submitTask(job);
      const open = front() && v.inputs.taskText.value() === text;
      if (!v.closed && v.taskJob === job) {
        if (v.inputs.taskText.value() === text) v.inputs.taskText.set_value("");
        v.taskFiles = [];
        v.taskJob = null;
      }
      if (open) {
        v.mode = "home";
        v.fleet.activate(panel,c,id);
      }
    } catch (e) {
      if (!v.closed && v.taskJob === job) v.error = String(e);
    } finally {
      v.startingTask = false;
      c.notify();
    }
  });
}

function openDraft(v,cx,choice) {
  const text = v.inputs.taskText.value();
  const p = choice.row.panel;
  const home = p.data.chats.find((r) => r.bot === choice.picked.id && r.kind === "home" && !r.closed);
  if (!home || !text.trim() || v.startingTask || !choice.ready || !profileOrigin(p) || v.taskFiles?.length) return;
  const stamp = v.cancelSidebarOpen(), rpc = p.rpc, pane = focused()?.pane;
  const draft = { id:nonce(), bot:home.bot, chat:home.id };
  const transfer = "bots.homeDraft." + draft.id;
  const current = () => !v.closed && v.active && window()?.active && v.mode === "taskStart" && pane === focused()?.pane &&
    v.navigationStamp === stamp && v.inputs.taskText.value() === text && choice.key === v.taskPick?.key &&
    !p.offline && !p.closed && p.rpc === rpc && p.data.root === choice.row.root &&
    p.data.environmentId === choice.row.environment;
  v.startingTask = true;
  cx.spawn(async (c) => {
    try {
      if (!current()) return;
      const r = await rpc.call("bots.chat.open",{ ...profileOrigin(p), botId:home.bot, expectedChat:home.id });
      if (!current() || r.sessionId !== home.id) return;
      // Only an opaque handoff id may leave this mod's storage.
      localStorage.setItem(transfer,JSON.stringify({key:draftKey(p.host,p.data,home),text,until:Date.now()+2600}));
      if (!p.openSidebarChat(c,home.id,"home",null,null,undefined,{draft})) return;
      for (let n=0; n<30 && !v.closed && shared("bots.homeDraftReceipt") !== draft.id; n++) await c.sleep(80);
      if (!v.closed && shared("bots.homeDraftReceipt") === draft.id && v.inputs.taskText.value() === text) {
        v.inputs.taskText.set_value("");
        if (v.mode === "taskStart") v.mode = "home";
      } else if (!v.closed && shared("bots.homeDraftReceipt") !== draft.id)
        v.error = "下書きの追記を確認できません。入力を残しました。";
    } catch (e) {
      if (current()) v.error = String(e);
    } finally {
      v.startingTask = false;
      try { localStorage.removeItem(transfer); } catch { v.error = "追記用の下書きを消せませんでした。"; }
      c.notify();
    }
  });
}

export function taskView(v) {
  const { choice,top,extra,searchable } = taskChoices(orderedContacts(v),v.taskPick,v.inputs.taskQuery.value());
  const box = col().flex_1().w_full().max_w(546).p(16)
    .child(title("タスクから開始")).child(field(v.inputs.taskText,4)).child(small("Agent"));
  const choose = (next) => {
    if (v.startingTask) return;
    v.taskPick = next;
    v.taskFiles = [];
    v.taskJob = null;
    v.inputs.taskQuery.set_value("");
    v.inputs.taskText.focus();
  };
  const entry = (item) => {
    const { picked:p, row:r } = item;
    const selected = item.key === v.taskPick?.key;
    return button("contact-" + p.key,row()
      .child(p.kind === "bot" && r.x ? avatar(r.x,24) : small("◎"))
      .child(clip(p.name)).child(small(p.kind === "bot" ? r.x?.agent || "Bot" : "グループ"))
      .child(small(r.panel.host.name)).child(small(selected ? "✓" : "")),
      () => choose(selected ? null : p),selected ? "selected" : "quiet");
  };
  for (const item of top) box.child(entry(item));
  if (v.taskPick && !choice?.ready)
    box.child(button("clear-choice",v.taskPick.name + " は利用できません。選択解除",() => choose(null),"warn"));
  if (!top.length && !v.taskPick) box.child(small("利用できるボットとグループがありません。"));
  if (searchable) box.child(field(v.inputs.taskQuery));
  const list = scroll("more-contacts").gap(2);
  for (const item of extra) list.child(entry(item));
  box.child(list);
  if (choice?.ready && choice.row.panel.host.primary && choice.picked.kind === "bot") {
    const p = choice.row.panel;
    box.child(button("task-files","＋　画像を添付",(cx) => {
      if (v.startingTask) return;
      cx.spawn(async (c) => {
        try {
          const paths = await pickFiles({ multiple:true, prompt:"画像を選択" });
          if (paths?.some((path) => !/\.(png|jpe?g|gif|webp)$/i.test(path))) throw Error("PNG、JPEG、GIF、WebP の画像を選んでください。");
          if (v.mode === "taskStart" && !v.startingTask && v.taskPick?.key === choice.key)
            v.taskFiles = [...new Set([...(v.taskFiles || []),...(paths || []).map((path) => hostPath(path,p.host))])];
        } catch (e) { v.error=String(e); }
        c.notify();
      });
    }));
    for (const path of v.taskFiles || []) box.child(button("remove-" + path,clip("×　" + path),() => {
      if (!v.startingTask) v.taskFiles=v.taskFiles.filter((s) => s !== path);
    }));
  }
  if (choice?.ready && choice.picked.kind === "bot" && v.inputs.taskText.value().trim() && !v.taskFiles?.length)
    box.child(button("task-draft","ホームの下書きに追記して開く",(c) => openDraft(v,c,choice)));
  box.child(row().child(button("return-task","戻る",() => v.dismiss())).child(fill())
    .child(button("submit-task",v.startingTask ? "開始中…" : "開始",(c) => runTask(v,c),"primary")
      .opacity(choice?.ready && !v.startingTask ? 1 : 0.4)));
  return col().flex_1().items_center().bg(theme().surface).child(box);
}
