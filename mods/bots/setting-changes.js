import { sameEditor, profileOrigin, pictureKeys, currentPicture } from "./profile.js";
import { queueForkChoice, acceptForkChoice } from "./fork-choice.js";
import { lookSettings } from "./look-actions.js";
import { permissionRows } from "./launch-options.js";

export function finishName(v, cx, cancel = false) {
  const p = v.profile;
  if (!p || v.renamingProfile !== p) return;
  v.renamingProfile = null;
  const input = v.inputs.name, value = input.value().trim();
  if (!cancel && value && value !== p.name && sameEditor(v) && value.length <= 64) {
    input.set_value(value);
    changeControl(v, cx, { name: value });
  } else {
    if (!cancel && value !== p.name && value.length > 64) v.error = "名前は64文字以内で入力してください。";
    input.set_value(p.name);
  }
  cx.notify();
}

export function flushPicture(v, cx) {
  if (!v.pictureDelay) return false;
  v.pictureDelay = null;
  if (!v.profile || !sameEditor(v)) return false;
  changeControl(v, cx, currentPicture(v));
  return true;
}

export function queuePicture(v, cx) {
  v.pictureLoading = null;
  v.undoPicture = null;
  if (v.mode !== "edit" || !v.profile || !sameEditor(v)) return;
  const pending = v.pictureDelay = {};
  cx.spawn(async (c) => {
    await c.sleep(500);
    if (v.pictureDelay === pending && v.mode === "edit") {
      flushPicture(v, c);
      c.notify();
    }
  });
}

export function loadPicture(v, cx, pick, home, toHost) {
  if (!sameEditor(v) || v.busy) return;
  if (v.host.machine) {
    v.error = "別のマシンでは付属の画像を選んでください。";
    return;
  }
  const request = v.pictureLoading = {};
  const current = () => request === v.pictureLoading && sameEditor(v) && ["edit","new"].includes(v.mode);
  cx.spawn(async (c) => {
    try {
      const [path] = (await pick()) || [];
      if (!path || !current()) return;
      const result = await v.rpc.call("portrait", { home, path: toHost(path, v.host), profile: true, ...profileOrigin(v) });
      if (!current()) return;
      const previous = currentPicture(v);
      v.portrait = result.portrait;
      if (result.width && result.height) {
        try { localStorage.setItem("bots.portraitAspect." + result.portrait, String(result.width / result.height)); }
        catch {}
      }
      v.emoji = "";
      queuePicture(v, c);
      v.undoPicture = previous;
    } catch (e) {
      if (current()) v.error = String(e);
    } finally {
      if (v.pictureLoading === request) v.pictureLoading = null;
      if (!v.closed) c.notify();
    }
  });
}

export function memberChange(v, cx, updates) {
  if (!sameEditor(v) || v.controlQueue.saving) return;
  const p = v.profile;
  if (updates.addMembers?.length && p) {
    const members = [...(p.members || [])];
    for (const next of updates.addMembers) {
      if (!members.some(row => ["source","workspaceId","id"].every(key => (row[key] ?? null) === (next[key] ?? null))))
        members.push(next);
    }
    const other = (p.requesterRoutes || []).reduce((count,r) => count + r.members.length,0);
    if (members.length > (p.members || []).length && members.length + other > 200) {
      v.error = "質問できる人はボット全体で200人までです。登録を確認してから元に戻してください。";
      cx.notify();
      return;
    }
  }
  v.retryMembers = null;
  changeControl(v, cx, updates);
}

// A control changes only its own setting. Free text, secrets and documents
// stay in their editors until explicitly saved.
export function changeControl(v, cx, changes, onSaved) {
  const profile = v.profile;
  if (!profile || v.mode !== "edit") return;
  if (!sameEditor(v)) {
    v.error = "接続が戻ってから設定を開き直してください。";
    return;
  }
  const queue = v.controlQueue;
  const rpc = v.rpc;
  const origin = profileOrigin(v);
  const patch = JSON.parse(JSON.stringify(changes));
  for (const key of ["lookAround", "tidyUp"]) {
    if (key in patch) patch[key] = { ...queue.pending[key], ...patch[key] };
  }
  Object.assign(queue.pending, patch);
  if (patch.agent) queueForkChoice(v,queue,profile.id,null,patch.agent);
  if (onSaved) queue.onSaved = onSaved;
  if (queue.saving) return;
  queue.saving = true;
  v.error = "";
  cx.spawn(async (c) => {
    let updates = {};
    let completed = false;
    try {
      while (Object.keys(queue.pending).length) {
        updates = queue.pending;
        queue.pending = {};
        if (!sameEditor(v) || v.profile !== profile || v.controlQueue !== queue || v.rpc !== rpc)
          throw Error("設定の反映先が変わりました。");
        queue.inflight = rpc.call("bot.controls", {
          ...origin, bot: profile.id,
          expectedProject: updates.projectId ? v.projectChoice || undefined : undefined,
          revision: profile.revision,
          updates,
        });
        const result = await queue.inflight;
        queue.inflight = null;
        if (result.bot !== profile.id) throw Error("設定の反映先を確認してください。");
        if (updates.agent) acceptForkChoice(v,queue,result.agent ?? updates.agent,result.revision);
        profile.revision = result.revision;
        if (v.profile !== profile || v.controlQueue !== queue || !sameEditor(v)) break;
        if (result.warnings?.length || result.errors?.length)
          v.error = [...(result.warnings || []), ...(result.errors || [])].join("\n");
        if ("name" in updates) {
          profile.name = result.name ?? updates.name;
          if (!v.renamingProfile && !queue.pending.name) v.inputs.name.set_value(profile.name);
        }
        if ("portrait" in updates) {
          for (const key of pictureKeys) profile[key] = updates[key];
          profile.avatar_revision = result.avatarRevision;
        }
        if (updates.removeMembers || updates.removeMember || updates.addMembers) {
          profile.members = result.members || [];
          v.undoMembers = updates.removeMembers || null;
          v.retryMembers = null;
        }
        if ("launch" in updates) {
          profile.model = result.model ?? updates.launch?.model ?? "";
          profile.effort = result.effort ?? updates.launch?.options.effort ?? "";
          profile.service_tier = result.serviceTier ?? updates.launch?.options.serviceTier ?? null;
          profile.agent = result.agent ?? updates.agent;
        }
        if (updates.agent && result.look?.policy && !queue.pending.agent) {
          const saved = lookSettings(result.look);
          const focus = v.inputs.lookFocus;
          if (focus.value().trim() === (v.initialSchedule.lookAround.focus || "") && !queue.pending.lookAround?.focus)
            focus.set_value(saved.focus);
          v.initialSchedule.lookAround = saved;
          v.schedule.lookAround = { ...saved, ...queue.pending.lookAround };
          profile.maintenance = { ...profile.maintenance, look: result.look };
        }
        for (const key of ["codeWork", "questions"])
          if (key in updates) v[key] = profile[key] = updates[key];
        if ("permission" in updates) profile.permission = result.permission ?? updates.permission ?? "standard";
        if (updates.skillProjects) {
          profile.skillProjects = updates.skillProjects;
          v.skills = null;
          try {
            const current = await rpc.call("profile", { ...origin, bot: profile.id, toolSummary: true });
            if (v.profile === profile) profile.skills = current.skills;
          } catch (e) {
            if (v.profile === profile) v.error = "保存済みです。スキル一覧を再取得できません。" + String(e);
          }
          if (v.profile !== profile) continue;
        }
        if ("projectId" in updates || "projectSecretGrants" in updates)
          profile.projectSecretGrants=result.projectSecretGrants || [];
        if ("projectId" in updates) {
          v.skills = null;
          profile.project = result.project;
          profile.delegate = result.delegate;
          if (v.inputs.project.value() === (updates.projectId || "")) {
            v.inputs.project.set_value(result.project);
            v.delegate = !!result.delegate;
          }
        }
        for (const [k, value] of Object.entries(updates)) {
          if (k in v.initialSchedule)
            v.initialSchedule[k] = ["lookAround","tidyUp"].includes(k)
              ? { ...v.initialSchedule[k], ...value } : value;
        }
      }
      completed = v.profile === profile && v.controlQueue === queue && sameEditor(v);
    } catch (e) {
      const restoreLaunch = "launch" in updates || "launch" in queue.pending;
      const failed = { ...updates, ...queue.pending };
      queue.pending = {};
      if (v.profile === profile && v.controlQueue === queue) {
        if ("permission" in failed) v.permission = profile.permission || "standard";
        if ("portrait" in failed && !v.pictureDelay) {
          Object.assign(v, currentPicture(profile));
          v.undoPicture = null;
        }
        if ("name" in failed && !v.renamingProfile) v.inputs.name.set_value(profile.name);
        for (const key of ["paused","muted","notifications","itemsStale","lookAround","tidyUp"])
          if (key in failed) {
            v.schedule[key] = JSON.parse(JSON.stringify(v.initialSchedule[key]));
            if (key === "tidyUp") v.inputs.tidyAt.set_value(v.schedule[key].at);
          }
        for (const key of ["addMembers","removeMember","removeMembers"])
          if (key in failed) v.retryMembers = { [key]: failed[key] };
        v.skillLinks = null;
        if (restoreLaunch) {
          v.agent = profile.agent;
          v.effort = profile.effort || "";
          v.serviceTier = profile.service_tier || null;
          v.inputs.model.set_value(profile.model || "");
          v.modelBrowse = "";
        }
        if (v.inputs.project && v.inputs.project.value() !== profile.project) {
          v.inputs.project.set_value(profile.project || "");
          v.delegate = !!profile.delegate;
          v.projectDraft = null;
        }
        v.error = "変更はまだ保存されていません。" + String(e);
        v.openModels = null;
      }
    } finally {
      v.forkChoices?.delete(queue);
      queue.inflight = null;
      queue.saving = false;
      const after = queue.onSaved;
      queue.onSaved = null;
      v.reload(c);
      if (completed) after?.(c);
      c.notify();
    }
  });
}

export const pausePrompt = "このボットの会話とグループでの応答を停止しますか？ 送信待ちは再開まで保留し、独立した Worker は続行します。";

export function changeSwitch(v, cx, key) {
  const apply = (c) => {
    const value = v.schedule[key];
    if (typeof value === "boolean") v.schedule[key] = !value;
    else value.on = !value.on;
    changeControl(v, c, { [key]: ["lookAround","tidyUp"].includes(key) ? { on: value.on } : v.schedule[key] });
  };
  if (key === "paused" && !v.schedule.paused) {
    v.confirm = {
      message: pausePrompt,
      yes: "一時停止",
      cancel: "戻る",
      save: apply,
    };
    v.editorFocus.focus();
  } else apply(cx);
}

export function changeLaunch(v, cx) {
  const p = v.profile;
  if (v.mode !== "edit" || !p) return;
  const agent = v.agent,
    model = v.inputs.model.value().trim(),
    effort = v.effort,
    serviceTier = v.serviceTier;
  const options = { effort };
  if (serviceTier || p.service_tier) options.serviceTier = serviceTier || null;
  const launch = model || effort || serviceTier ? { model, options } : null;
  const apply = (c) => changeControl(v, c, { agent, launch });
  if (p.agent === agent) {
    if (!v.controlQueue?.saving && (p.model || "") === model && (p.effort || "") === (effort || "") &&
        (p.service_tier || null) === (serviceTier || null)) return;
    apply(cx);
    return;
  }
  v.agent = p.agent;
  v.effort = p.effort || "";
  v.serviceTier = p.service_tier || null;
  v.inputs.model.set_value(p.model || "");
  v.openModels = null;
  const canSwitch = () => {
    const mode = v.permission ?? p.permission ?? "standard";
    // Like provider::permits_switch, don't drop approvals on a move to Pi or Aug.
    const noApprovals = ["pi", "aug"];
    if (permissionRows(v, agent).some(([id]) => id === mode) &&
        (mode === "read" || !noApprovals.includes(agent) || noApprovals.includes(p.agent))) return true;
    v.error = "現在の権限を引き継げない Agent です。権限の設定を確認してください。";
    return false;
  };
  if (!canSwitch()) return;
  const confirm = {
    message: p.name + " の Agent を " + agent + (model ? " · " + model : "") +
      " に切り替えますか？\nホームとグループは次の送信から切り替わり、直近の発言を引き継ぎます。Worker は変更しません。",
    skip: false,
    yes: "切り替える",
    cancel: "戻る",
    save: (c) => {
      if (!sameEditor(v) || v.profile !== p || !canSwitch()) return;
      if (confirm.skip) v.skipAgentConfirm?.(true);
      v.agent = agent;
      v.inputs.model.set_value(model);
      v.effort = effort;
      v.serviceTier = serviceTier;
      apply(c);
    },
  };
  if (v.skipAgentConfirm?.()) return confirm.save(cx);
  v.confirm = confirm;
  v.editorFocus.focus();
}

// A newly typed fact must not disappear if the previous request returns late.
export function memoryLines(text) {
  const trimmed = text.trimEnd();
  return trimmed ? trimmed.split("\n").length : 0;
}

export function replaceNote(v, key, body, hash, facts) {
  const p = v.profile;
  p[key] = body;
  p[key + "Hash"] = hash;
  v.inputs[key].set_value(body);
  v.savedNotes[key] = v.inputs[key].value();
  if (key === "memory") {
    v.factBody = v.savedNotes.memory;
    v.factRows = p.facts = facts;
    v.factChanges = null;
    // Keep row identity and draft until the matching edit is acknowledged.
  }
}

export function saveFact(v, cx, action, params, after) {
  const p = v.profile,
    input = v.inputs.newFact,
    typed = input.value();
  if (v.busy || !p || v.mode !== "edit" || v.editorPage !== "memory") return;
  if (v.inputs.memory.value() !== v.savedNotes.memory) {
    v.error = "先に MEMORY.md の編集を保存してください。";
    cx.notify();
    return;
  }
  v.request(
    cx,
    "note.save",
    {
      bot: p.id,
      file: "MEMORY.md",
      expected: p.memoryHash,
      action,
      ...params,
    },
    (result, c) => {
      if (v.profile !== p) return;
      if (v.inputs.memory.value() !== v.savedNotes.memory) {
        v.error = "保存しました。編集中の文書を確認してから開き直してください。";
        return;
      }
      replaceNote(v, "memory", result.body, result.hash, result.facts);
      if (["add", "edit"].includes(action) && typed === input.value()) input.set_value("");
      after?.(c, result.hash);
    },
  );
}
