import { profileOrigin, sameEditor } from "./profile.js";

// Picker and draft rules are independent of the currently selected Bot.
export function matchesProject(choice, query) {
  const raw = [choice.name, choice.id, choice.folder].join(" ").toLowerCase();
  const normalize = (s) => s.normalize("NFC").replace(/[\s_.-]+/g, "");
  const lower = query.trim().toLowerCase();
  return raw.includes(lower) || (!!normalize(lower) && normalize(raw).includes(normalize(lower)));
}

// A blur only commits the edited key. Other displayed fields may still be drafts.
export function projectFieldChange(project, field) {
  const data = {root:project.root,revision:project.revision,expectedProject:project.id,
    name:project.name,members:project.members};
  const value = field.state.value().trim();
  if (field.key==="name") {
    if (value===project.name) return null;
    data.name=value;
  } else {
    const index=project.members.findIndex((m)=>m.path===field.path && m.id===field.id);
    if (index<0) throw Error("作業先が変更されました。設定を開き直してください。");
    if (value===(project.members[index][field.key] || "")) return null;
    data.members=project.members.map((m,i)=>i===index ? {...m,[field.key]:value} : m);
  }
  return data;
}

export function toggleRepository(members, rows, index) {
  if (!members[index]?.git || (index === 0 && rows[index].selected)) return;
  if (rows[index].selected && members.filter((m, i) => m.git && rows[i].selected).length <= 1) return;
  rows[index].selected = !rows[index].selected;
}

// Task overrides must never become project settings. Reuse only the same
// registered member, even when a replacement uses the same path.
export function taskSelection(project, input, previous) {
  const {root,id,revision,members}=project;
  const rows=members.map((m)=>{
    const old=previous?.rows.find((row)=>row.id && row.id===m.id && row.path===m.path && row.git===m.git);
    const initial=m.baseBranch || "";
    const value=old && old.base.value()!==old.initial ? old.base.value() : initial;
    return {id:m.id,path:m.path,git:m.git,initial,base:input(value),
      selected:previous ? !!old?.selected : true};
  });
  return {root,id,revision,rows};
}

export function matchesTaskSelection(task,project) {
  return task.root===project.root && task.id===project.id && task.revision===project.revision &&
    task.rows.length===project.members.length && task.rows.every((row,i)=>{
      const m=project.members[i];
      return m.id===row.id && m.path===row.path && m.git===row.git;
    });
}

export function selectedMembers(members, rows) {
  return members.flatMap((m, i) => m.git && !rows[i].selected ? [] :
    [{ path:m.path, id:m.id, baseBranch:rows[i].base.value(), live:m.git === false }]);
}

export const variableName = /^[A-Z_][A-Z0-9_]{0,127}$/;

function quoted(lines, start, first) {
  const quote = first[0];
  const escape = { n:"\n", r:"\r", t:"\t", '"':'"', "\\":"\\" };
  let body = "";
  for (let i = start; i < lines.length; i++) {
    const text = i === start ? first.slice(1) : lines[i];
    let inner = false;
    for (let j = 0; j < text.length; j++) {
      const c = text[j];
      if (c === quote) {
        if (/^\s*(#.*)?$/.test(text.slice(j + 1))) return { body, end:i };
        if (i !== start) return null;
        inner = true;
      }
      if (quote === '"' && c === "\\" && j + 1 < text.length &&
          !(text[j+1] === '"' && !text.slice(j+2).trim())) {
        const next = text[++j];
        body += escape[next] ?? ("\\" + next);
      } else body += c;
    }
    if (inner) return null;
    body += "\n";
  }
  return null;
}

export function dotenv(text) {
  const lines = text.split(/\r?\n/), entries = new Map();
  let skipped = 0;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i].trimStart();
    if (!line || line.startsWith("#")) continue;
    const entry = line.replace(/^export[ \t]+/, "");
    const equal = entry.indexOf("=");
    const name = entry.slice(0, equal).trim().toUpperCase();
    if (equal < 1 || !variableName.test(name)) { skipped++; continue; }
    const raw = entry.slice(equal+1);
    const value = raw.trimStart();
    const pair = ['"', "'", String.fromCharCode(96)].includes(value[0]) && quoted(lines,i,value);
    entries.set(name, pair ? pair.body : raw.replace(/\s#.*$/, "").trim());
    if (pair) i = pair.end;
  }
  if (!entries.size) throw Error("読み込める変数がありません。");
  return { changes:Object.fromEntries(entries), skipped };
}

export function undoEnvironment(before, changes) {
  return { action:"undo", expected:changes,
    changes:Object.fromEntries(Object.keys(changes).map((key) => [key, before[key] ?? null])) };
}

// Bot IDs are scoped to a registered environment. Choosing a different host
// always requires a fresh selection if the previous destination disappeared.
export function taskBotChoices(panels) {
  return panels.flatMap((panel) => {
    const {root,environmentId,bots,features} = panel.data || {};
    const available = panel.ready && !panel.offline && !panel.closed && root && environmentId &&
      (!panel.host.environmentId || panel.host.environmentId === environmentId) &&
      features?.bots !== false && features?.github !== false;
    return (bots || []).filter((b) => !b.archived).map((bot) => ({
      panel,bot,key:JSON.stringify([panel.host.key,environmentId,root,bot.id]),
      disabled:!available ? "利用不可" : bot.paused ? "一時停止" : ""
    }));
  });
}

export function soleTaskBot(choices) {
  const active = choices.filter((choice) => !choice.disabled);
  return active.length === 1 ? active[0].key : "";
}

export function projectInfo(v, root) {
  const leaf = (path) => path.split(/[\\/]/).filter(Boolean).pop() || path;
  return (
    (v.data.projects || []).find((p) => p.root === root) || {
      name: leaf(root),
      root,
      revision: 0,
      members: [{ path: root, name: leaf(root) }],
    }
  );
}
export function currentProject(v,d) {
  return sameEditor(v) && v.projectDraft===d && v.editorOrigin===d.editor && v.mode===d.mode &&
    (v.popup==="project-admission" ? v.projectAdmission?.root===d.root :
      v.inputs.project.value()===d.root && v.editorPage==="repositories");
}

// Merge a refreshed project with its live inputs after a key-only environment
// write. The draft's baseline predates any intervening snapshot from another window.
export function mergeProjectDraft(d,p) {
  const old=d.baseline;
  if (!old || p.root!==d.root || p.id!==d.id || p.revision<d.revision)
    throw Error("登録が変更されました。設定を開き直してください。");
  const conflicts=d.conflicts || [];
  const sync=(state,was="",now="",label,removed=false)=>{
    const local=state.value().trim();
    if (local===(was || "")) {
      if (!removed && local!==(now || "")) state.set_value(now || "");
    } else if (removed || was!==now && local!==(now || "")) {
      conflicts.push({state,label,removed,latest:now || ""});
    }
  };
  sync(d.name,old.name,p.name,"名前");
  sync(d.instructions,old.instructionsPath,p.instructionsPath,"指示ファイル");
  sync(d.icon,old.icon,p.icon,"アイコン");
  if (d.color===old.badgeColor) d.color=p.badgeColor;
  else if (old.badgeColor!==p.badgeColor && d.color!==p.badgeColor)
    conflicts.push({label:"色",latest:p.badgeColor});
  const indices=p.members.map((m)=>old.members.findIndex((x)=>x.id===m.id && x.path===m.path));
  old.members.forEach((member,n)=>{
    const fresh=p.members[indices.indexOf(n)];
    const row=d.rows[n];
    sync(row.remote,member.defaultRemote,fresh?.defaultRemote,member.name+" のリモート",!fresh);
    sync(row.base,member.baseBranch,fresh?.baseBranch,member.name+" のベースブランチ",!fresh);
  });
  d.rows=indices.map((index,i)=>index<0 ? d.createRow(p.members[i]) : d.rows[index]);
  const kept=d.fields.filter((x)=>x.key==="name" || p.members.some((m)=>x.id===m.id && x.path===m.path));
  for (const field of d.pending) if (!kept.includes(field)) d.pending.delete(field);
  d.fields=kept;
  indices.forEach((index,i)=>{
    if (index<0) d.bindRow(p.members[i],d.rows[i]);
  });
  d.conflicts=conflicts;
  d.revision=p.revision;
  d.baseline=p;
}

export function canDeleteVariable(e,key) {
  return !e.entry && !e.pending && Object.hasOwn(e.vars,key);
}

export function variableBlur(e,entry,cx) {
  if (e.entry===entry && !e.pending && Object.hasOwn(e.vars,entry.key)) entry.save(cx);
}

export function flushFields(v,d,cx) {
  if (!currentProject(v,d) || d.saving || !d.pending.size || d.conflicts?.length) return;
  if (v.busy || d.mcp?.pending || d.environment?.pending) {
    d.note="ほかの操作が終わったら設定を保存してください。";
    return;
  }
  const origin=profileOrigin(v), rpc=v.rpc;
  if (!origin) return;
  d.saving=true;
  v.error="";
  cx.spawn(async (c)=>{
    try {
      while (d.pending.size) {
        if (!currentProject(v,d) || v.rpc!==rpc) return;
        const p=projectInfo(v,d.root);
        if (p.revision!==d.revision || p.id!==d.id) throw Error("設定が変更されました。読み直してください。");
        const field=d.pending.values().next().value;
        const data=projectFieldChange(p,field);
        if (!data) {d.pending.delete(field);continue;}
        const result=await rpc.call("project.save",{...origin,...data});
        if (!currentProject(v,d) || v.rpc!==rpc) return;
        const latest=projectInfo(v,d.root);
        if (result.root!==d.root || d.id && result.id!==d.id || latest.revision>result.revision ||
            latest.id && latest.id!==result.id) throw Error("保存先が変更されました。設定を読み直してください。");
        d.revision=result.revision;
        d.id=result.id;
        d.baseline=result;
        v.data.projects=[...(v.data.projects || []).filter((x)=>x.root!==d.root),{...result,tasks:p.tasks,taskCount:p.taskCount}];
        // Retain the field in the queue if the user edited it again during the write.
        for (const item of d.fields) {
          if (item.key!=="name" && !item.id) item.id=result.members.find((m)=>m.path===item.path)?.id;
        }
        if (!projectFieldChange(result,field)) d.pending.delete(field);
      }
      const after=d.afterSave;
      d.afterSave=null;
      d.saving=false;
      if (after && currentProject(v,d)) after(c);
    } catch (error) {
      d.afterSave=null;
      if (currentProject(v,d)) v.error=String(error);
    } finally {
      d.saving=false;
      if (!v.closed && v.rpc===rpc) { v.reload(c); c.notify(); }
    }
  });
}

// Leave only after a successful commit or explicit cancellation.
export function leaveProject(v,cx,after) {
  const d=v.projectDraft;
  if (!d || !currentProject(v,d)) return false;
  if (d.conflicts?.length) {
    v.error="別の画面で変わった項目の入力を確認してください。";
    return true;
  }
  const e=d.environment;
  if (e?.entry || e?.pending) {
    if (e.entry?.kind==="edit") {
      e.after=after;
      if (!e.pending) e.entry.save(cx);
    } else if (!e.pending) e.error="保存またはキャンセルしてから戻ってください。";
    return true;
  }
  const p=projectInfo(v,d.root);
  if (p.revision===d.revision && p.id===d.id) {
    for (const field of d.fields) {
      if (projectFieldChange(p,field)) d.pending.add(field);
    }
  }
  if (!d.pending.size && !d.saving) return false;
  d.afterSave=after;
  flushFields(v,d,cx);
  return true;
}

export function finishVariable(entry, e, sent, cx) {
  if (e.entry!==entry) return;
  if (entry.kind==="edit" && entry.value.value()!==sent) {
    entry.save(cx);
    return;
  }
  e.entry=null;
  const after=e.after;
  e.after=null;
  if (after) after(cx);
}
