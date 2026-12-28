// A control changes only its own setting. Free text, secrets and documents
// stay in their editors until explicitly saved.
export function changeControl(v, cx, changes) {
  const profile = v.profile;
  if (!profile || v.mode !== "edit") return;
  const queue = v.controlQueue;
  Object.assign(queue.pending, JSON.parse(JSON.stringify(changes)));
  if (queue.saving) return;
  queue.saving = true;
  v.error = "";
  cx.spawn(async (c) => {
    try {
      while (Object.keys(queue.pending).length) {
        const updates = queue.pending;
        queue.pending = {};
        const result = await v.rpc.call("bot.controls", {
          bot: profile.id,
          revision: profile.revision,
          updates,
        });
        if (result.bot !== profile.id) throw Error("設定の反映先を確認してください。");
        profile.revision = result.revision;
        if (v.profile !== profile) continue;
        if (updates.launch) {
          profile.model = updates.launch.model;
          profile.effort = updates.launch.options.effort;
          profile.agent = updates.agent;
        }
        if (updates.permission) profile.permission = updates.permission;
        if ("projectId" in updates) {
          profile.project = result.project;
          profile.delegate = result.delegate;
          if (v.inputs.project.value() === (updates.projectId || "")) {
            v.inputs.project.set_value(result.project);
            v.delegate = !!result.delegate;
          }
        }
        for (const [k, value] of Object.entries(updates)) {
          if (k in v.initialSchedule) v.initialSchedule[k] = value;
        }
      }
    } catch (e) {
      queue.pending = {};
      if (v.profile === profile) {
        v.error = "変更はまだ保存されていません。" + String(e);
        v.openModels = null;
      }
    } finally {
      queue.saving = false;
      v.reload(c);
      c.notify();
    }
  });
}

export function changeSwitch(v, cx, key) {
  const apply = (c) => {
    const value = v.schedule[key];
    if (typeof value === "boolean") v.schedule[key] = !value;
    else value.on = !value.on;
    changeControl(v, c, { [key]: v.schedule[key] });
  };
  if (key === "paused" && !v.schedule.paused) {
    v.confirm = {
      message: "受付を一時停止して実行中の仕事を停止しますか？",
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
    effort = v.effort;
  const apply = (c) => changeControl(v, c, { agent, launch: { model, options: { effort } } });
  if (p.agent === agent) {
    apply(cx);
    return;
  }
  v.agent = p.agent;
  v.effort = p.effort || "";
  v.inputs.model.set_value(p.model || "");
  v.openModels = null;
  if (
    (v.permission === "read" && v.agentOptions?.find((a) => a.agent === agent)?.readOnly === false) ||
    (v.permission === "ask" && !["claude", "codex"].includes(agent))
  ) {
    v.error = "現在の権限を引き継げない Agent です。権限の設定を確認してください。";
    return;
  }
  v.confirm = {
    message:
      p.name + " の Agent を " + agent + " に切り替えますか？\n新しいセッションに直近の発言を引き継ぎます。",
    yes: "切り替える",
    cancel: "戻る",
    save: (c) => {
      v.agent = agent;
      v.inputs.model.set_value(model);
      v.effort = effort;
      apply(c);
    },
  };
  v.editorFocus.focus();
}
