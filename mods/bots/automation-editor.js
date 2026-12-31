import {
  row,
  col,
  fill,
  line,
  field,
  form,
  title,
  small,
  clip,
  button,
  avatar,
  scroll,
  theme,
  icon,
} from "./ui.js";
import { syncDigits, flipPeriod, cronPreview } from "./automation-time.js";
import { notify } from "herdr";
import { nonce } from "./model.js";
import { scheduleOrigin, stillHere, appendScheduleDraft, sendSchedule, takeSchedule as take, assignSchedule as assign } from "./automation-actions.js";
import { draftFor, frequencies, saveSchedule, cronFor, examples, scheduleIntent, clientZone } from "./automation-draft.js";
import { agentName, permissionChoices } from "./launch-options.js";
import { modelPicker } from "./model-picker.js";
import { hostName } from "./host.js";
import { toggle } from "./editor-parts.js";
import { projectChoices } from "./projects.js";

export function projectTargets(v) {
  const choices = projectChoices(v);
  const rows = [];
  const add = (id, root, name, agent) =>
    rows.push({
      id,
      kind: "project",
      agent,
      model: "",
      title: "プロジェクト",
      projectTarget: { name, agent, permission: "standard", project: root, model: "" },
    });
  for (const r of v.data.projectJobs || [])
    add(r.id, r.root, choices.find((s) => s.folder === r.root)?.name || r.root, r.agent);
  for (const s of choices)
    if (!rows.some((r) => r.projectTarget.project === s.folder))
      add(
        "project:" + s.folder,
        s.folder,
        s.name,
        v.agentOptions?.find((a) => a.installed)?.agent || "codex",
      );
  return rows;
}
function targetBot(v, c) {
  return c?.projectTarget || v.data.bots.find((b) => b.id === c?.bot);
}
export function availableChats(v) {
  return v.data.chats
    .filter(
      (c) =>
        !c.closed &&
        ["home", "chat", "group"].includes(c.kind) &&
        v.data.bots.some((b) => b.id === c.bot && !b.archived),
    )
    .concat(projectTargets(v));
}
function choicesFor(panel) {
  const targets = availableChats(panel).filter((c) => c.projectTarget || c.kind === "home");
  // The settings inventory of an inactive panel only lists the bot's Home id.
  for (const b of panel.data.bots) {
    if (!b.archived && b.homeSession && !targets.some((c) => c.bot === b.id))
      targets.push({id:b.homeSession,kind:"home",bot:b.id,agent:b.agent});
  }
  return targets;
}
function selectTarget(v, target, chat, cx, origin, loaded = false) {
  if (!v.active || !v.automation || v.automation.id || v.busy || !stillHere(v,v.jobOrigin) ||
      !stillHere(target,origin) || target.busy) return;
  const prior = take(v);
  if (target !== v && !loaded) {
    const ticket = {};
    v.jobRead = ticket;
    const valid = () => v.jobRead === ticket && v.active && v.pickJobChat && v.automation &&
      scheduleIntent(take(v)) === scheduleIntent(prior) && stillHere(v,v.jobOrigin) && stillHere(target,origin);
    cx.spawn(async (ctx) => {
      try {
        const snapshot = await origin.rpc.call("snapshot",{ editor:true,...origin.params });
        if (!valid() || target.busy || target.confirm || target.automation) return;
        if (snapshot.root !== origin.params.expectedRoot || snapshot.environmentId !== origin.params.expectedEnvironment ||
            snapshot.features?.bots === false || snapshot.features?.automations === false ||
            !chat.projectTarget && !snapshot.chats.some((c)=>c.kind==="home" && c.id===chat.id && c.bot===chat.bot && !c.closed))
          throw Error("実行先が変わりました。選び直してください。");
        Object.assign(target.data,snapshot);
        target.agentOptions = snapshot.choices.agents;
        const current = availableChats(target).find((c) => c.id === chat.id && c.bot === chat.bot);
        if (!current) throw Error("予定の対象を確認できません。");
        selectTarget(v,target,current,ctx,origin,true);
      } catch (e) {
        if (valid()) {
          v.error=hostName(target.host)+" を確認できません。"+String(e);
          v.scheduleRecovery=origin;
        }
      }
      finally { ctx.notify(); }
    });
    return;
  }
  if (!availableChats(target).some((c) => c.id === chat.id && c.bot === chat.bot)) return;
  if (target === v && prior.chat === chat.id) { v.pickJobChat=false; return; }
  const d = draftFor(null, chat, targetBot(target,chat));
  for (const key of ["title","prompt","days","at","day","timezone","grace","creationKey","enabled"]) d[key] = prior[key];
  if (target !== v) {
    if (target.automation || target.confirm || !["home","auto","settings"].includes(target.mode)) return;
    v.fleet.activate(target,cx);
    if (!target.active) return;
    target.jobOriginal = v.jobOriginal;
    target.jobOrigin = origin;
    target.mode = "auto";
    target.panel = 1;
    target.autoPage = "create";
    target.focusJob = target.jobFilter = null;
    v.automation = null;
    v.autoPage = "list";
    v.inputs.job.set_value("");
    v.inputs.prompt.set_value("");
  }
  assign(target,d);
  target.editorFocus.focus();
}
export function openSchedule(v, job = null, cx, template) {
  const origin = scheduleOrigin(v);
  if (!origin || v.busy) return;
  const ticket = {};
  const visit = [v.cid,v.mode,v.focusJob,v.autoPage,v.navigationStamp];
  v.jobRead = ticket;
  const current = () => v.active && v.jobRead === ticket && stillHere(v,origin) &&
    JSON.stringify(visit) === JSON.stringify([v.cid,v.mode,v.focusJob,v.autoPage,v.navigationStamp]);
  const open = (saved) => {
    if (!current()) return;
    const target = saved && availableChats(v).find((c) => c.id === saved.chat);
    if (saved && (!target || saved.id !== job.id)) return (v.error = "予定の対象を確認できません。");
    v.mode = "auto";
    v.autoPage = "create";
    v.panel = 1;
    v.jobOrigin = origin;
    v.error = "";
    const draft = draftFor(saved,target,targetBot(v,target));
    v.scheduleScroll.scroll_to_item(0);
    draft.creationKey = nonce();
    v.jobAttempt = v.savedSchedule = v.scheduleRecovery = null;
    assign(v,draft);
    v.jobOriginal = scheduleIntent(take(v));
    if (template) assign(v,{...draft,...template});
    v.editorFocus.focus();
  };
  if (!job) return open(null);
  cx.spawn(async(c) => {
    try {
      const result = await origin.rpc.call("automation.show",{id:job.id,limit:1,preview:true,...origin.params});
      if (!result.job) throw Error("予定が見つかりません。");
      open(result.job);
    } catch (e) { if (current()) v.error = String(e); }
    finally { c.notify(); }
  });
}

export function endSchedule(v, after) {
  if (v.busy) return;
  if (!after && (v.jobSelect || v.pickJobChat)) {
    v.jobSelect = v.pickJobChat = false;
    v.editorFocus.focus();
    return;
  }
  const origin = v.jobOrigin;
  const close = (c) => {
    if (after && !stillHere(v,origin)) return;
    v.autoPage = "list";
    v.error = "";
    v.automation = v.jobRead = v.jobAttempt = v.savedSchedule = null;
    v.inputs.job.set_value("");
    v.inputs.prompt.set_value("");
    after?.(c);
  };
  const baseline = v.savedSchedule?.draft === v.automation && v.savedSchedule
    ? scheduleIntent(v.savedSchedule.submitted) : v.jobOriginal;
  if (!v.automation || scheduleIntent(take(v)) === baseline) return close();
  v.confirm = { message: "オートメーションの変更を破棄しますか？", yes: "破棄", cancel: "編集を続ける", save: close };
}

export function commitSchedule(v,cx) {
  const origin = v.jobOrigin, draft = v.automation;
  if (v.busy || !draft) return;
  if (!stillHere(v,origin)) {
    v.scheduleRecovery=origin;
    v.error=hostName(v.host)+" の接続とボットの状態を確認してください。";
    return;
  }
  if (v.savedSchedule?.draft === draft)
    return sendSchedule(v,cx,origin,draft,take(v),null,take,notify);
  const d = take(v), initial = JSON.parse(v.jobOriginal);
  if (d.id && scheduleIntent(d) === v.jobOriginal) return;
  const c = availableChats(v).find((row) => row.id === d.chat);
  const b = targetBot(v,c);
  const fail = (input,text) => {
    v.error = text;
    if (input === v.inputs.prompt || input === v.inputs.job)
      v.scheduleScroll.scroll_to_item(input === v.inputs.job ? 0 : 2);
    input.focus();
  };
  if (["chat","saved"].includes(d.destination) && v.data.scheduleChatSupported !== true)
    return fail(v.inputs.jobTarget,"この実行先でチャット実行を確認できません。");
  if (!d.prompt.trim()) return fail(v.inputs.prompt,"実行内容を入力してください。");
  if (!c || !b) {
    v.pickJobChat = true;
    return fail(v.inputs.jobTarget,"ボットまたはプロジェクトを選択してください。");
  }
  if (!d.title.trim()) return fail(v.inputs.job,"名前を入力してください。");
  if (["channel","linear"].includes(d.results) && !d.place.trim())
    return fail(v.inputs.jobPlace,"結果の送信先を指定してください。");
  let request;
  try {
    const identity=JSON.stringify([origin.key,scheduleIntent(d)]);
    if (v.jobAttempt?.identity !== identity)
      v.jobAttempt={identity,creationKey:nonce(),startAt:Date.now()};
    request = saveSchedule({...d,startAt:v.jobAttempt.startAt,creationKey:v.jobAttempt.creationKey},c,b,initial);
  }
  catch (e) { return fail(v.inputs.at,String(e.message || e)); }
  const save = (ctx) => sendSchedule(v,ctx,origin,draft,d,request,take,notify);
  if (d.precheck.trim() && d.precheck !== d.definition.precheck?.command)
    v.confirm = { message: "実行前に " + hostName(v.host) + " でこのコマンドを実行します。保存しますか？　" + d.precheck,
      yes: "保存", cancel: "戻る", save };
  else if (d.enabled && !initial.enabled)
    v.confirm = { message: "予定を有効にし、自動実行を開始しますか？", yes: "有効にして保存", cancel: "戻る", save };
  else save(cx);
}

function templatePicker(v,pane) {
  for (const [index,example] of examples.entries()) {
    pane.child(button("example-"+index,example.title,() => {
      const d=take(v);
      const save = () => assign(v,{...d,...example});
      if (d.title || d.prompt || scheduleIntent(d)!==v.jobOriginal)
        v.confirm={message:"名前、指示、時刻をテンプレートで置き換えますか？",yes:"置き換える",cancel:"編集を続ける",save};
      else save();
    }));
  }
}
function targetPicker(v,pane,c,b) {
  pane.child(small("ボットまたはプロジェクト"));
  pane.child(button("target-chat",row().flex_1()
    .child(clip(!c ? "実行先を選択" : (c.projectTarget ? "プロジェクト · " : "ボット · ") + b.name + " · " + hostName(v.host)))
    .child(small("⌄")),() => {
      v.pickJobChat = !v.pickJobChat;
      if (v.pickJobChat) { v.inputs.jobTarget.set_value(""); v.inputs.jobTarget.focus(); }
      v.jobSelect = false;
    },"raised"));
  if (!v.pickJobChat) return;
  const list = col(2).id("pick-job-target").max_h(206).overflow_y_scrollbar();
  const query = v.inputs.jobTarget.value().trim().toLowerCase();
  pane.child(field(v.inputs.jobTarget).flex_none());
  let found = false;
  for (const panel of v.fleet.panels) {
    const origin=scheduleOrigin(panel);
    if (!origin) {
      if (panel!==v && (!query || hostName(panel.host).toLowerCase().includes(query))) {
        found=true;
        list.child(button("retry-target-"+panel.host.key,hostName(panel.host)+" に再接続",cx=>panel.reload(cx)));
      }
      continue;
    }
    if (panel!==v && (panel.automation || panel.confirm || panel.busy || !["home","auto","settings"].includes(panel.mode))) continue;
    for (const target of choicesFor(panel)) {
      if (!target.projectTarget && target.kind !== "home") continue;
      const actor = targetBot(panel,target);
      const label = (target.projectTarget ? "プロジェクト · " : "ボット · ") + actor.name + " · " + hostName(panel.host);
      if (query && ![label,actor.project].some((s) => s?.toLowerCase().includes(query))) continue;
      found=true;
      list.child(button("target-"+panel.host.key+"-"+target.id,clip(label),
        (cx)=>selectTarget(v,panel,target,cx,origin),panel===v && c?.id===target.id ? "selected":"quiet"));
    }
  }
  pane.child(found ? list : small("一致するボットやプロジェクトがありません。"));
}

function choice(v, d, key, entries, after) {
  const picked = entries.find(([id]) => id === d[key]);
  const open = v.jobSelect === key;
  const box = col(4)
    .flex_none()
    .child(
      button(
        "schedule-" + key,
        row()
          .flex_1()
          .child(clip(picked?.[1] || String(d[key])))
          .child(small(open ? "▴" : "⌄")),
        () => {
          v.jobSelect = open ? false : key;
          v.pickJobChat = false;
        },
        "raised",
      ),
    );
  if (open) {
    const list = col(2)
      .id("options-" + key)
      .max_h(200)
      .overflow_y_scrollbar();
    for (const [id, name, disabled] of entries)
      list.child(typeof disabled === "boolean" && disabled ? small(name).px(8).py(6) :
        button(
          "opt-" + key + "-" + id,
          clip((id === d[key] ? "✓  " : "    ") + name),
          () => {
            const before = d[key];
            d[key] = id;
            v.jobSelect = false;
            after?.(id,before);
          },
          id === d[key] ? "selected" : "quiet",
        ),
      );
    box.child(list);
  }
  return box;
}
function scheduleFields(v, pane, d, c, b, options) {
  const i = v.inputs;
  const ownChat = ["chat","saved"].includes(d.destination);
  const project = d.destination === "project";
  const agent = d.agent;
  const canCheck = v.agentOptions?.find((a) => a.agent === c.agent)?.readOnly !== false;
  const permissions = permissionChoices(agent).find(
    ([k]) => k === (d.kind === "normal" ? b.permission : "read"),
  );
  function agentField() {
    pane.child(small("AGENT"));
    if (!ownChat && !project) {
      pane.child(choice(v,d,"dedicated",[[false,b.name+" と同じ"],[true,"この予定専用"]],(dedicated)=>{
        if (!dedicated) {
          d.agent = b.agent;
          d.effort = "";
          i.jobModel.set_value("");
        }
      }));
      if (d.dedicated) pane.child(modelPicker(v, "jobModel", ""));
    } else if (project && !d.id)
      pane.child(
        choice(
          v,
          d,
          "agent",
          v.agentOptions.filter((a) => a.installed).map((a) => [a.agent, agentName(a.agent)]),
          () => { d.permission = "standard"; },
        ),
      );
    else
      pane.child(
        row()
          .h(34)
          .px(8)
          .rounded(7)
          .bg(theme().raised)
          .child(c.projectTarget ? icon("folder", 17) : avatar(b, 21))
          .child(
            clip([agentName(agent), d.model || (ownChat ? c.model : b.model)].filter(Boolean).join(" · ")),
          ),
      );
    if (c.projectTarget) {
      const modes = permissionChoices(agent, v.agentOptions?.find((o) => o.agent === agent)?.readOnly !== false);
      pane.child(small("権限")).child(choice(v, d, "permission", modes));
      const selected = modes.find(([k]) => k === d.permission);
      if (selected && d.permission !== "standard") pane.child(small(selected[2]));
    } else if (project)
      pane.child(
        row()
          .child(small("権限"))
          .child(fill())
          .child(icon("shield", 13))
          .child(small(permissions?.[1] || "ボットに従う")),
      );
    if (project) {
      if (!d.id && !d.reuse) pane.child(form("追加の引数", i.jobArgs));
      else if (d.args) pane.child(small("引数　" + d.args));
    }
    if (project)
      pane
        .child(line())
        .child(small("ホスト"))
        .child(small(hostName(v.host)))
        .child(small("このホストが保存して実行します。"));
  }
  function timing() {
    const entries = [...frequencies];
    const event = d.definition.localEvent || d.eventName;
    if (d.id && d.days !== "event" && event)
      pane.child(small("保存済みイベント　"+event));
    if (d.days === "never") entries.push(["never","実行しない"]);
    pane.child(line()).child(small(project ? "スケジュール" : "タイミング"))
      .child(choice(v,d,"days",entries,(k,before)=>{
        if (before === k) return;
        if (before === "event") d.eventName = i.at.value();
        if (before === "cron") d.custom = i.at.value();
        if (k === "cron") i.at.set_value(d.custom || cronFor({...take(v),days:before}));
        else if (k === "event") i.at.set_value(d.definition.localEvent || d.eventName || "");
        else if (!["once","rrule"].includes(k) && !/^\d{1,2}:\d{2}$/.test(i.at.value())) i.at.set_value("09:00");
        syncDigits(v);
      }));
    if (d.days === "weekly") pane.child(choice(v,d,"day",Array.from("日月火水木金土",(name,i)=>[i,name+"曜日"])));
    const original = JSON.parse(v.jobOriginal);
    if (d.days === "event" && d.id && (original.days === "event" || d.definition.localEvent))
      pane.child(small("イベント　" + i.at.value()));
    else if (["daily","weekly","weekdays","hourly"].includes(d.days)) {
      const clock=row(5).child(small(d.days==="hourly"?"毎時":"時刻"));
      if (d.days!=="hourly") clock.child(field(i.jobHour).w(56)).child(small("："));
      clock.child(field(i.jobMinute).w(56));
      if (d.days==="hourly") clock.child(small("分"));
      else clock.child(button("period",Number(i.at.value().split(":")[0])>=12?"PM":"AM",()=>flipPeriod(v),"raised"));
      pane.child(clock);
    }
    else if (d.days !== "never") pane.child(form(({cron:"分 時 日 月 曜日",rrule:"RRULE",once:"実行日時　YYYY-MM-DD HH:MM",event:"イベント名"})[d.days] || "時刻",i.at));
    if (d.days==="cron") {
      const preview=cronPreview(i.at.value());
      pane.child(small(preview.labels)).child(small(preview.text,preview.ok || !i.at.value().trim()?theme().dim:theme().blocked));
    }
    if (d.customWarning) pane.child(small("現在の規則を変更しなければ、そのまま保存します。"));
    if (!project && !d.definition.once) {
      const owner = d.id ? d.definition.bot?.botId : b.id;
      if (!owner) return;
      const action = (cx,text) => endSchedule(v,(ctx)=>appendScheduleDraft(v,ctx||cx,owner,text));
      pane.child(button("job-event-draft","何かが起きたとき…",(cx)=>action(cx,d.id ?
        "Change the automation “"+d.title+"” so it also runs when " : "Set up an automation that runs when ")));
      if (d.id) pane.child(button("edit-in-chat","チャットで編集",(cx)=>action(cx,"Change the automation “"+d.title+"”: ")));
    }
  }
  if (project) agentField();
  if (!d.id) targetPicker(v,pane,c,b);
  else pane.child(small(b.name+" · "+c.title+" · "+hostName(v.host)));
  if (!project) timing();
  if (!project && d.kind === "normal" && (!d.id || d.definition.bot))
    pane.child(small("実行場所")).child(choice(v,d,"destination",[
      ["new","毎回新規の会話"],["chat",b.name+" のチャット"],
      ...(d.savedChat ? [["saved",d.savedChat.title || c.title]] : []),
    ],(dest,prior)=>{
      if (prior===dest) return;
      d.agent = b.agent;
      d.dedicated = false;
      d.item = null;
      d.effort = "";
      d.reuse = false;
      if (dest !== "saved") d.savedChat = null;
      if (dest !== "new") {
        d.react = false;
        if (d.results === "thread") d.results="chat";
      }
      i.jobModel.set_value("");
    }));
  if (!d.id) {
    if (project) {
      pane
        .child(small(b.project))
        .child(small("ワークスペース"))
        .child(
          choice(
            v,
            d,
            "projectMode",
            [
              ["existing", "既存の作業場所"],
              ["new_per_run", "実行ごとに新しい作業ツリー"],
            ],
            () => {
              d.reuse = false;
            },
          ),
        );
      if (d.projectMode === "existing")
        pane.child(small("セッション")).child(
          choice(v, d, "reuse", [
            [false, "新規"],
            [true, "再利用"],
          ]),
        );
      else pane.child(form("ベースブランチ（任意）", i.jobBranch));
    } else if (!ownChat) {
      agentField();
    }
  }
  if (project) timing();
  if (d.id && !project && !ownChat) agentField();
  if (!project && (!d.id || d.definition.bot)) {
    pane
      .child(small("結果の送信先"))
      .child(
        choice(v, d, "results", [
          ["chat", b.name + " のチャット"],
          ["thread","イベントのスレッド（ホスト未対応）",d.results !== "thread"],
          ["channel","チャンネル（先に Slack を接続）",d.results !== "channel"],
          ["linear","Linear Issue（先に Linear を接続）",d.results !== "linear"],
          ...(d.definition.bot?.resultsTo === "owner" ? [["owner","所有者"]] : []),
          ["none", "送らない"],
        ]),
      );
    if (["channel","linear"].includes(d.results)) pane.child(form("送信先",i.jobPlace));
    if (!ownChat && d.results === "chat")
      pane
        .child(
          row()
            .child(clip(b.name + " に反応させる"))
            .child(
              toggle("job-react", d.react, b.name + " に反応させる", () => {
                d.react = !d.react;
              }),
            ),
        )
        .child(small("結果を受け取るたびに、このボットが応答を生成します。"));
  }
  if (d.days !== "event" && d.days !== "never") {
    const fallback = d.id && d.definition.timezoneExplicit ? JSON.parse(v.jobOriginal).timezone :
      (!d.id && d.days !== "once" || ["event","never"].includes(JSON.parse(v.jobOriginal).days)) && clientZone() || "実行先の設定";
    pane.child(form("タイムゾーン（空欄なら " + fallback + "）", i.timezone));
    if (project) {
    const grace = [
      [0, "なし"],
      [15, "15 分"],
      [60, "1 時間"],
      [360, "6 時間"],
      [720, "12 時間"],
      [1440, "24 時間"],
    ];
    if (!grace.some(([n]) => n === d.grace)) grace.push([d.grace, d.grace + " 分"]);
    pane.child(small("実行漏れの猶予時間")).child(choice(v, d, "grace", grace));
  }
  }
  if (project) {
  const check = d.checkOpen ?? !!d.precheck;
  pane.child(
    button("show-check", (check ? "▾" : "›") + "　事前チェック", () => {
      d.checkOpen = !check;
    }),
  );
  if (check)
    pane
      .child(form("実行前のコマンド（空欄で無効）", i.jobCheck, 2))
      .child(form("制限時間（秒）", i.jobTimeout));
  }
  if (ownChat && !d.id && c.kind === "home" && canCheck)
    pane
      .child(line())
      .child(small("実行内容の種類"))
      .child(
        choice(
          v,
          d,
          "kind",
          [
            ["normal", "定期実行"],
            ["look", "仕事の提案"],
            ["tidy", "記憶の整理"],
          ],
          () => {
            d.item = null;
          },
        ),
      );
  if (d.kind !== "normal") pane.child(small("提案は確認して採用するまで反映されません。"));
  const tasks = v.data.items.filter(
    (x) => x.chat === c.id && !x.personal && !["done", "canceled"].includes(x.state),
  );
  if (ownChat && d.kind === "normal" && (tasks.length || d.item))
    pane
      .child(small("関連する項目"))
      .child(choice(v, d, "item", [[null, "なし"], ...tasks.map((x) => [x.id, "#" + x.id + " " + x.title])]));
}

export function scheduleEditor(v) {
  const d = v.automation,
    t = theme(),
    i = v.inputs;
  if (v.savingSchedule === d) return col(8).p(16).child(title("保存中…")).child(small(i.job.value()));
  if (v.savedSchedule?.draft === d) return col(8).p(16)
    .child(title("予定は保存済みです"))
    .child(small(v.error || "保存した予定を再読込して追加入力を反映します。"))
    .child(small("追加入力はまだ保存されていません。再読込できない場合は下の入力欄からコピーできます。"))
    .child(field(i.job))
    .child(field(i.prompt,5))
    .child(button("schedule-read-saved","再読込",(cx)=>commitSchedule(v,cx)))
    .child(button("schedule-cancel-saved","閉じる",()=>endSchedule(v)));
  const options = availableChats(v),
    target = options.find((c) => c.id === d.chat);
  const bot = targetBot(v, target);
  const narrow = v.width < 680;
  const frame = col(0)
    .flex_1()
    .items_center()
    .justify_center()
    .p(narrow ? 6 : 12)
    .bg(t.background);
  const sheet = col(0)
    .w_full()
    .h_full()
    .max_w(1080)
    .max_h(816)
    .border_1()
    .border_color(t.border)
    .bg(t.surface)
    .rounded(11)
    .overflow_hidden();
  sheet
    .child(
      row()
        .flex_none()
        .px(14)
        .h(48)
        .child(title(d.id ? "オートメーションを編集" : "新規オートメーション"))
        .child(fill())
        .child(button("job-templates","テンプレートを使用",()=>{
          v.pickJobChat=false;
          v.jobSelect=v.jobSelect==="templates"?false:"templates";
        }))
        .child(button("cancel", "×", () => endSchedule(v))),
    )
    .child(line());
  if (v.jobSelect === "templates") templatePicker(v,sheet);
  if (v.error) sheet.child(small(v.error,t.blocked).px(14));
  const failed=v.scheduleRecovery;
  const retry=failed && v.fleet.panels.find(panel=>panel.rpc===failed.rpc);
  if (v.error && retry) sheet.child(button("retry-job-host",hostName(retry.host)+" を再読み込み",cx=>{
    if (v.scheduleRecovery===failed && retry.rpc===failed.rpc) retry.reload(cx);
  }));
  const main = scroll("job-left").track_scroll(v.scheduleScroll).gap(12).p(16);
  main
    .child(row().child(field(i.job).flex_1()).child(button("edit-title","✎",()=>i.job.focus())))
    .child(small(target && !target.projectTarget ? "何を実行しますか？" : "プロンプト"))
    .child(
      field(i.prompt, narrow ? 5 : Math.max(6, Math.min(19, Math.floor((v.height - 275) / 21)))).flex_none(),
    );
  const right = narrow
    ? main
    : scroll("job-right").flex_none().w(312).p(16).border_l_1().border_color(t.border);
  if (target && bot) scheduleFields(v,right,d,target,bot,options);
  else if (d.id) right.child(small("実行先を確認できません。"));
  else targetPicker(v,right,null,null);
  const chatSupported = !["chat","saved"].includes(d.destination) || v.data.scheduleChatSupported === true;
  if (target && !chatSupported) right.child(small("この実行先のチャット実行を確認できません。",t.blocked));
  const available = target && bot && chatSupported && stillHere(v,v.jobOrigin) && !v.busy &&
    (!d.id || scheduleIntent(take(v)) !== v.jobOriginal);
  if (narrow) sheet.child(main);
  else sheet.child(row(0).items_stretch().flex_1().min_h(0).child(main).child(right));
  const foot = row(5)
    .flex_none()
    .flex_wrap()
    .p(10)
    .child(
      button("initial-enabled", (d.enabled ? "☑ " : "☐ ") + "有効", () => {
        d.enabled = !d.enabled;
      }),
    )
    .child(fill())
    .child(button("cancel-edit", "キャンセル", () => endSchedule(v)))
    .child(available ? button("job-create", d.id ? "保存" : "作成", (cx) => commitSchedule(v, cx), "primary") : small(v.busy?"保存中…":d.id?"保存":"作成").px(8));
  sheet.child(line()).child(foot);
  return frame.child(sheet);
}
