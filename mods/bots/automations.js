import { lookRow, lookSuggestions } from "./look.js";
import { timerControl } from "./automation-clock.js";
import { noteAction } from "./note-edits.js";
import { div } from "gpui-kit";
import {
  row,
  col,
  card,
  button,
  small,
  title,
  clip,
  line,
  field,
  scroll,
  fill,
  badge,
  avatar,
  theme,
  icon,
} from "./ui.js";
import { hostName } from "./host.js";
import { dateTime, stamp } from "./model.js";
import { availableChats, openSchedule, scheduleEditor } from "./automation-editor.js";
import { scheduleText, examples } from "./automation-draft.js";
import { openConnectors } from "./connectors.js";
import { historyFor, runLabel, visibleRuns, canRerun, loadHistory, openRun } from "./automation-history.js";
import { scheduleOrigin, stillHere, pendingJob, runJob, switchJob, deleteJob, hiddenJob } from "./automation-actions.js";
import { announceJob } from "./automation-rows.js";

function suggestions(v, pane, cx) {
  if (v.bot) {
    const b = v.bot,
      bot = b.id;
    const send = noteAction(v, bot);
    const look = card().child(
      row()
        .child(avatar(b, 30))
        .child(clip(b.name + "　·　仕事の提案と記憶"))
        .child(button("history-all", "実行履歴", (cx) => v.openRecords(cx, "jobs"), "raised")),
    );
    if (v.agentOptions?.find((a) => a.agent === b.agent)?.readOnly === false)
      look.child(small("この実行環境では、この Agent の読み取り専用実行を利用できません。"));
    else {
      lookRow(v,look,false);
      look.child(button("tidy-now", "記憶の整理案を作る", (cx) => send(cx, "bots.tidyUp.now", { bot }), "raised"));
    }
    pane.child(look);
  }
  const proposals = v.fleet.settings ? [] : v.data.suggestions || [];
  if (proposals.length)
    pane.child(
      row()
        .child(title("次の候補　" + proposals.length + " 件"))
        .child(fill())
        .child(
          button("proposals", v.foldProposals ? "表示する" : "たたむ", () => {
            v.foldProposals = !v.foldProposals;
          }),
        ),
    );
  if (!v.foldProposals) {
    if (!v.fleet.settings) for (const b of v.data.bots) {
      if (!proposals.some(r=>r.bot===b.id && r.kind==="look") &&
          !v.data.lookPolicies?.some(r=>r.bot===b.id && r.state?.running)) continue;
      pane.child(title(b.name));
      lookSuggestions(v,pane,cx,b);
    }
    for (const proposal of proposals.filter(r=>r.kind==="tidy")) {
      const bot = v.data.bots.find((b) => b.id === proposal.bot);
      if (!bot) continue;
      const send = noteAction(v, proposal.bot, false);
      pane.child(
        card()
          .child(title(bot.name + (proposal.kind === "tidy" ? " · 記憶の更新案" : " · 仕事の提案")))
          .when(!!proposal.title, (e) => e.child(title(proposal.title)))
          .when(!!proposal.why, (e) => e.child(small(proposal.why)))
          .when(!!proposal.link, (e) => e.child(small(proposal.link)))
          .child(div().child(proposal.body))
          .when(!proposal.seen, (e) =>
            e.child(
              button("read-" + proposal.id, "ここまで確認済みにする", (cx) =>
                send(cx, "bots.upNext.seen", { bot: proposal.bot, kind:"tidy", through: proposal.id }),
              ),
            ),
          )
          .child(
            row()
              .child(
                button("dismiss-" + proposal.id, "見送る", (cx) =>
                  send(
                    cx,
                    proposal.kind === "tidy" ? "suggestion.dismiss" : "bots.suggestions.dismiss",
                    { id: proposal.id, bot: proposal.bot },
                  ),
                ),
              )
              .when(proposal.kind === "tidy", (actions) => actions.child(
                button(
                  "accept-" + proposal.id,
                  "採用",
                  (cx) =>
                    (v.confirm = {
                      message: "元の記憶を履歴に残し、新しい内容に更新しますか？",
                      save: (c) => send(c, "suggestion.accept", { id: proposal.id }),
                    }),
                  "raised",
                ),
              )),
          ),
      );
    }
  }
  return pane;
}
function scheduleRuntime(v, pane) {
  const { active, label } = timerControl(v);
  pane.child(
    small(
      v.data.features?.automations === false || v.data.features?.bots === false
        ? "予定の実行は停止中です。「Mods 設定」で Bots とオートメーションを有効にしてください。"
        : active
          ? "hc で実行中。タブを閉じてもオンの予定が動きます。"
          : "Bots タブが開いている間に 実行環境の時刻で実行します。作成時はオフです。",
    ),
  );
  if (label)
    pane.child(
      button(
        "timer",
        label,
        (cx) =>
          v.confirmAction(
            cx,
            "timer.set",
            { enabled: !active, ...scheduleOrigin(v)?.params },
            active
              ? "予定を確認する専用端末を停止しますか？"
              : "hc で端末を1つ起動し、オンの予定をタブを閉じた後も実行しますか？",
          ),
        "raised",
      ),
    );
  return pane;
}

function runRows(v,pane,recent) {
  const h=historyFor(v);
  if (!h || h.error) return pane.child(small(h?.error || "この実行先の履歴を確認できません。",theme().blocked))
    .child(button("reload-history","再読み込み",(cx)=>loadHistory(v,cx)));
  const rows=recent ? h.rows.slice(0,8) : visibleRuns(v);
  if (!rows.length && !h.loading) pane.child(small(h.rows.length?"一致する実行がありません。":"実行履歴はまだありません。"));
  const selected=rows.some(r=>r.id===v.selectedRun) ? v.selectedRun : rows[0]?.id;
  for (const r of rows) pane.child(button("history-row-"+r.id,row(7).flex_1()
    .child(clip(r.title)).child(small(dateTime(r.createdAt))).child(badge(runLabel(r))),
    (cx)=>{if(historyFor(v)===h)openRun(v,cx,Number(r.automationId),r.id,r);},
    r.id===selected?"selected":"quiet").tooltip(r.error || r.prompt));
  if (h.loading) pane.child(small("読み込み中…"));
  else if (recent && rows.length) pane.child(button("history-all-"+h.job,"過去の実行をすべて見る",(cx)=>{
    if (historyFor(v)!==h) return;
    v.autoPage="history";
    v.inputs.jobSearch.set_value("");
    v.editorFocus.focus();
    loadHistory(v,cx);
  }));
  else if (!recent && h.next) pane.child(button("history-more","さらに読み込む",(cx)=>loadHistory(v,cx,true)));
  return pane;
}

function history(v,pane) {
  const state=v.runDetail;
  if (!v.jobExecution) {
    if (v.focusJob) pane.child(button("history-return","‹ 予定に戻る",()=>{v.autoPage="list";}));
    return runRows(v,pane,false);
  }
  pane.child(button("history-return","‹ 実行履歴",()=>{v.jobExecution=v.runDetail=null;}));
  if (!state || !stillHere(v,state.origin)) return pane.child(small("実行先に再接続してください。"));
  const r=state.run;
  if (state.error) pane.child(small(state.error,theme().blocked))
    .child(button("retry-run","再読み込み",cx=>openRun(v,cx,state.job,v.jobExecution,r)));
  if (state.loading) pane.child(small("読み込み中…"));
  if (!r) return pane;
  const job=v.data.jobs.find(j=>j.id===state.job);
  const chat=v.data.chats.find(c=>c.id===r.sessionId && !c.closed);
  const current=()=>v.runDetail===state && v.jobExecution===Number(r.id) && stillHere(v,state.origin);
  const begin=r.startedAt || r.createdAt;
  const block=card().child(row().child(clip(r.title)).child(badge(runLabel(r))))
    .child(small([hostName(v.host),r.agentId,({event:"イベント",manual:"手動",scheduled:"予定"})[r.trigger]].filter(Boolean).join(" · ")))
    .child(small((r.startedAt?"開始 ":"作成 ")+dateTime(begin)));
  if (Math.abs(r.scheduledFor-begin)>=60000)
    block.child(small("予定 "+dateTime(r.scheduledFor)+" "+(r.scheduledTimezone || "")));
  if (r.usage?.totalTokens!=null) block.child(small([r.usage.model,r.usage.totalTokens+" トークン",
    r.usage.estimatedCostUsd!=null?"$"+r.usage.estimatedCostUsd:""].filter(Boolean).join("　")));
  if (r.error) block.child(small(r.error,theme().blocked));
  if (r.prompt) block.child(div().child(r.prompt).selectable(true));
  if (r.outputSnapshot?.content) block.child(small("保存済みの出力")).child(div().child(r.outputSnapshot.content).selectable(true));
  else if (r.outputUnavailableReason==="shared") block.child(small("ほかの入力とまとめて実行したため、個別の出力はありません。"));
  if (r.workspacePath) block.child(small("作業場所　"+r.workspacePath));
  if (r.workspaceAvailable===false) block.child(small("作業場所が見つかりません。",theme().blocked));
  else if (r.notStarted) block.child(small("実行を開始できませんでした。"));
  else if (chat && r.workspaceAvailable===true && r.sessionId===r.chat)
    block.child(button("view-run","会話を開く",cx=>{
      if (!current() || !v.data.chats.some(c=>c.id===r.sessionId && c.bot===chat.bot && !c.closed)) return;
      if ((v.tabs || v.fleet.settings) && !chat.room) v.openPanel("home",r.sessionId);
      else v.select(cx,r.sessionId);
    }));
  else if (!state.loading) block.child(small("元の会話を開けません。"+(r.outputSnapshot?.content?"保存済みの出力を確認してください。":"")));
  if (job && r.status==="dispatched")
    block.child(button("cancel-run","中止",cx=>current() && v.confirmAction(cx,"automation.cancelRun",
      { job:job.id,execution:Number(r.id),expectedVersion:job.version,...state.origin.params },
      "実行の記録を中止しますか？ 会話での作業は続きます。"),"warn"));
  if (canRerun(job,r)) block.child(button("retry-execution",pendingJob(v,job,r.id)?"再実行中…":"再実行",cx=>{
    if (!current() || pendingJob(v,job,r.id)) return;
    v.confirm={message:"元の対象日時を使い、現在の設定で実行しますか？　"+job.prompt.slice(0,180),
      yes:"再実行",save:c=>current() && runJob(v,c,job,state.origin,announceJob,r.id)};
  },"raised"));
  return pane.child(block);
}

export function automations(v, cx) {
  if (v.autoPage === "create" && v.automation) return scheduleEditor(v);
  const i = v.inputs;
  const active = v.autoPage || "list";
  const page = col(0).flex_1().bg(theme().surface);
  const head = row(6)
    .p(10)
    .flex_none()
    .flex_wrap()
    .child(button("close-auto", "‹", () => v.dismiss()).tooltip("戻る"))
    .child(title("オートメーション"))
    .child(fill())
    .child(button("refresh-auto", icon("refresh"), (cx) => {
      v.reload(cx);
      if (v.jobExecution && v.runDetail && stillHere(v,v.runDetail.origin)) openRun(v,cx,v.runDetail.job,v.jobExecution,v.runDetail.run);
      else if (active==="history" || active==="list" && v.focusJob) loadHistory(v,cx);
    }).tooltip("オートメーションを更新"))
    .child(button("new-job", "＋ 新規オートメーション", () => openSchedule(v), "primary"));
  const tabs = row(3).px(12).py(7).flex_none().flex_wrap();
  const choices = [
    ["list", "自動化"],
    ["history", "実行履歴"],
  ];
  if (!v.fleet.settings)
    choices.push(["proposals", "提案" + (v.data.unseenSuggestions ? "　" + v.data.unseenSuggestions : "")]);
  choices.push(["runtime", "実行設定"]);
  for (const [key, label] of choices)
    tabs.child(
      button(
        "show-" + key,
        label,
        (cx) => {
          v.autoPage = key;
          v.jobRead = v.jobExecution = v.jobFilter = v.focusJob = null;
          v.runHistory = v.selectedRun = v.runDetail = null;
          if (key==="history") {v.editorFocus.focus();loadHistory(v,cx);}
        },
        active === key ? "selected" : "quiet",
      ),
    );
  tabs.child(fill());
  if (active === "list") {
    const statuses = { all: "フィルター", on: "オンのみ", off: "オフのみ" };
    tabs.child(
      button(
        "filter-jobs",
        row(3)
          .child(icon("filter"))
          .child(statuses[v.jobStatus] || statuses.all),
        () => {
          v.jobStatus = { all: "on", on: "off", off: "all" }[v.jobStatus || "all"];
        },
      ),
    );
  }
  if (["list", "history"].includes(active))
    tabs.child(
      field(i.jobSearch)
        .w(Math.min(246, Math.max(130, v.width * 0.27)))
        .h(32),
    );
  const pane = scroll("automation-" + active + (v.focusJob || ""))
    .p(16)
    .gap(9);
  const q = i.jobSearch.value().trim().toLowerCase();
  if (active === "runtime") scheduleRuntime(v, pane);
  else if (active === "proposals") suggestions(v, pane, cx);
  else if (active === "history") history(v, pane);
  else jobs(v, pane, q);
  if (v.error) page.child(small(v.error,theme().blocked).px(12));
  return page.child(head).child(line()).child(tabs).child(line()).child(pane);
}

function jobs(v, pane, q) {
  const options = availableChats(v);
  const i = v.inputs;
  const origin=scheduleOrigin(v);
  if (v.jobFilter) pane.child(button("all-bots","‹ 絞り込みを解除",()=>{v.jobFilter=v.focusJob=null;}));
  const jobs = v.data.jobs.filter((j) => {
    if (hiddenJob(v,j) || j.deadline) return false;
    if (v.jobFilter && (j.kind !== "normal" || !v.data.chats.some((c)=>c.id===j.chat && c.bot===v.jobFilter) ||
        JSON.parse(j.definition || "{}").workspaceId)) return false;
    if (j.kind === "look" && v.data.lookPolicies?.some((p) => p.job === j.id)) return false;
    const c = options.find((c) => c.id === j.chat) || v.data.chats.find((c) => c.id === j.chat);
    const b = c?.projectTarget || v.data.bots.find((b) => b.id === c?.bot);
    return (
      (!q || [j.title, j.prompt, c?.title, b?.name].join(" ").toLowerCase().includes(q)) &&
      (v.jobStatus === "on" ? !!j.enabled : v.jobStatus === "off" ? !j.enabled : true)
    );
  }).sort((a,b)=>a.title.localeCompare(b.title) || a.id-b.id);
  if (!jobs.length) {
    if (q || (v.jobStatus && v.jobStatus !== "all"))
      return pane.child(small("一致するオートメーションはありません。").p(10));
    return pane.child(
      col(10)
        .pt(52)
        .items_center()
        .child(title("オートメーションはまだありません"))
        .child(small("ボットまたはプロジェクトを選んで実行を予約できます。"))
        .child(title("テンプレートから始める"))
        .children(examples.map((item,index)=>button("first-example-"+index,
          col(2).child(clip(item.title).font_semibold()).child(small(item.prompt)),(cx)=>openSchedule(v,null,cx,item),"raised")))
        .child(button("first-job", "＋ 新規オートメーション", () => openSchedule(v), "raised")),
    );
  }
  if (v.data.features?.bots === false || v.data.features?.automations === false)
    pane.child(small("実行はオフです。Mods 設定で有効にできます。", theme().blocked));
  const selected = jobs.some((j) => j.id === v.focusJob);
  for (const j of jobs) {
    const ch = options.find((c) => c.id === j.chat) || v.data.chats.find((c) => c.id === j.chat);
    const b = ch?.projectTarget || v.data.bots.find((b) => b.id === ch?.bot);
    if (!b) {
      pane.child(small(j.title + "　担当が見つかりません"));
      const rename=v.orphanRename;
      if (rename?.id===j.id && rename.version===j.version && stillHere(v,rename.origin))
        pane.child(row().child(field(i.job)).child(button("rename-missing-"+j.id,"名前を保存",cx=>{
          if (v.orphanRename!==rename || !stillHere(v,rename.origin) || !i.job.value().trim()) return;
          v.request(cx,"automation.update",{id:j.id,expectedVersion:j.version,updates:{name:i.job.value().trim()},
            ...rename.origin.params},()=>{if(v.orphanRename===rename)v.orphanRename=null;});
        })));
      else if(origin) pane.child(button("edit-missing-"+j.id,"名前を変更",()=>{
        if (!stillHere(v,origin)) return;
        v.orphanRename={id:j.id,version:j.version,origin};
        i.job.set_value(j.title); i.job.focus();
      }));
      continue;
    }
    if (!selected) {
      const label = col(3)
        .flex_1()
        .child(clip(j.title).font_semibold())
        .child(small(b.name + " · " + ch.title).truncate());
      const when = col(3)
        .flex_1()
        .child(small(scheduleText(j), theme().foreground).truncate())
        .child(
          small(
            j.enabled && j.next_run ? "次回 " + dateTime(j.next_run) : j.enabled ? "有効" : "オフ",
          ).truncate(),
        );
      if (j.wontFire) when.child(small(j.wontFire.partial?"⚠ 一部イベントを受信できません":"⚠ イベントを受信できません",theme().blocked)
        .tooltip(j.wontFire.connected?"未対応のイベントがあります。":"GitHub の連携を確認してください。"));
      const desc = row(10).flex_1().child(ch.projectTarget ? icon("folder", 22) : avatar(b, 28)).child(label).child(when);
      pane
        .child(
          row(4)
            .flex_none()
            .child(
              button("job-id-" + j.id, desc, (cx) => {
                if(!stillHere(v,origin))return;
                v.focusJob = j.id;
                v.selectedRun = v.runDetail = null;
                v.editorFocus.focus();
                loadHistory(v,cx);
              })
                .flex_1()
                .min_w(0)
                .tooltip(j.prompt),
            )
            .child(
              button(
                "switch-" + j.id,
                j.enabled ? "オン" : "オフ",
                (cx) => {
                  if (j.enabled) switchJob(v,cx,j,origin);
                  else v.confirm = {message:"「"+j.title+"」の自動実行を有効にしますか？",yes:"再開",save:(c)=>switchJob(v,c,j,origin)};
                },
                j.enabled ? "selected" : "raised",
              ),
            )
            .when(
              options.some((c) => c.id === j.chat),
              (el) => el.child(button("edit-" + j.id, "編集", (cx) => openSchedule(v,j,cx))),
            ),
        )
        .child(line());
      continue;
    }
    if (j.id !== v.focusJob) continue;
    pane.child(
      button("back-jobs", "‹ オートメーション", () => {
        v.focusJob = null;
      }),
    );
    const def=JSON.parse(j.definition || "{}"), target=def.bot;
    const creator=def.createdBy;
    const session=target?.runsIn==="chat"?"チャット継続":def.reuseSession?"既存セッションを再利用":"毎回新規";
    if (creator?.name) pane.child(small("作成者　"+creator.name+"　"+creator.pluginKey+
      (creator.endedAt?"　停止または削除済みです。変更には確認が必要です。":"")));
    if (j.wontFire) {
      const part=j.days!=="event" && !(j.dtstart>=253370764800000);
      pane.child(small((j.wontFire.partial?"一部のイベントは実行できません。":part?"予定時刻のみ実行。":"イベントで実行できません。")+
        (j.wontFire.connected?"未対応のイベントがあります。":"GitHub を連携してください。"),theme().blocked));
      if (!j.wontFire.connected && b.id===target?.botId) pane.child(button("job-connect","連携を開く",
        (cx)=>{if(stillHere(v,origin))openConnectors(v,cx,b.id);}));
    }
    pane.child(
      card()
        .child(
          row()
            .child(ch.projectTarget ? icon("folder", 22) : avatar(b))
            .child(clip(b.name + " / " + j.title))
            .child(
              badge(
                ["cron", "rrule", "event", "once"].includes(j.days)
                  ? j.at
                  : j.days === "hourly"
                    ? "毎時 " + j.at.slice(3) + " 分"
                    : j.at + " " + { daily: "毎日", weekdays: "平日", weekly: "毎週月曜" }[j.days],
              ),
            ),
        )
        .child(div().child(j.prompt))
        .child(small([j.enabled?"有効":"一時停止",hostName(v.host),ch.title,session,
          j.grace!=null?"猶予 "+j.grace+" 分":""].filter(Boolean).join(" · ")))
        .when(!!def.precheck,(e)=>e.child(small("事前確認　"+def.precheck.command)))
        .when(!!def.on?.length,(e)=>e.child(small("イベント　"+def.on.map(x=>x.event).join("、"))))
        .child(
          small(
            (j.timezone || hostName(v.host)) +
              (j.catchup ? " · 実行漏れを補う" : "") +
              (j.item ? " · #" + j.item : ""),
          ),
        )
        .when(
          options.some((c) => c.id === j.chat),
          (e) =>
            e.child(
              button("edit-job-" + j.id, "編集", (cx) => {
                openSchedule(v,j,cx);
              }),
            ),
        )
        .child(title("最近の実行"))
        .child(runRows(v,col(3),true))
        .child(
          small(
            j.last_run
              ? "前回の予定  " +
                  (j.last_run.startsWith("at-") ? dateTime(Number(j.last_run.slice(3).split("-")[0])) : j.last_run)
              : "定時実行なし",
          ),
        )
        .when(!!j.enabled && !!j.next_run, (e) =>
          e.child(
            small(
              "次回の予定　" +
                dateTime(j.next_run) +
                (j.wake_at > j.next_run
                  ? "　開始予定　" +
                    stamp(j.wake_at) +
                    ":" +
                    String(new Date(j.wake_at).getSeconds()).padStart(2, "0")
                  : ""),
            ),
          ),
        )
        .child(
          row()
            .flex_wrap()
            .child(
              button(
                "toggle-" + j.id,
                j.enabled ? "オン" : "オフ",
                (cx) => switchJob(v,cx,j,origin),
                j.enabled ? "selected" : "raised",
              ),
            )
            .child(button("run-" + j.id, pendingJob(v,j)?"実行を依頼中…":"今すぐ実行", (cx) => runJob(v,cx,j,origin,announceJob)))
            .when(!ch.projectTarget,(el) => el.child(button("view-" + j.id, "会話へ", (cx) => v.select(cx, j.chat))))
            .child(
              button(
                "remove-" + j.id,
                "削除",
                (cx) => deleteJob(v,cx,j,origin),
                "warn",
              ),
            ),
        ),
    );
  }
  return pane;
}
