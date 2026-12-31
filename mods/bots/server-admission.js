import { profileOrigin } from "./profile.js";

// An SSH config selection belongs to the exact file that supplied the alias.
// Do not turn a stale selection into a manually entered destination.
function sameAlias(editor) {
  const selected = editor.chosenAlias;
  return selected && selected.revision && selected.revision === editor.revision &&
    editor.options?.includes(selected.name);
}

export function readCandidates(fleet,cx) {
  const editor=fleet.serverEditor, local=fleet.panels[0];
  if (!editor || editor.loading || fleet.savingServer) return;
  const rpc=local.rpc, origin=profileOrigin(local);
  const current=()=>fleet.serverEditor===editor && rpc===local.rpc && !local.closed && !local.offline &&
    !fleet.savingServer && local.host.primary && JSON.stringify(profileOrigin(local))===editor.origin;
  if (!origin || !current()) {
    fleet.serverError="接続先の一覧を開き直してください。";
    return;
  }
  editor.loading=true;
  editor.options=null;
  editor.revision=null;
  editor.selection=[];
  editor.confirmImport=false;
  fleet.serverError="";
  cx.spawn(async c=>{
    try {
      if (!current()) return;
      const result=await rpc.call(editor.kind==="ssh"?"servers.sshAliases":"servers.wslList",origin);
      if (!current()) return;
      editor.options=result.aliases || result.distros || [];
      editor.revision=result.revision;
      if (editor.chosenAlias && !sameAlias(editor))
        fleet.serverError="SSH 設定が変わりました。候補を選び直してください。";
      editor.selection=[];
    } catch(e) {
      if(current()) fleet.serverError=String(e);
    } finally {
      editor.loading=false;
      c.notify();
    }
  });
}

export function chooseTarget(fleet, editor, source, item) {
  if (fleet.savingServer || fleet.serverEditor !== editor || editor.loading ||
      source !== editor.options || !source?.includes(item)) return;
  const ssh = editor.kind === "ssh", fields = fleet.panels[0].inputs;
  if (!ssh && item.version !== "2") return;
  const name = ssh ? item : item.name;
  if (ssh && editor.bulk) {
    if (editor.selection.includes(name)) editor.selection = editor.selection.filter(u => u !== name);
    else if (editor.selection.length < 20) editor.selection.push(name);
    return;
  }
  if (ssh) editor.chosenAlias = { name, revision: editor.revision };
  else if (editor.startTarget !== name) editor.startTarget = null;
  (ssh ? fields.serverTarget : fields.serverDistro).set_value(name);
  const alias = name.toLowerCase();
  if (!fields.machineAlias.value() || fields.machineAlias.value() === editor.suggestedAlias) {
    editor.suggestedAlias = /^[a-z0-9][a-z0-9._-]{0,31}$/.test(alias) ? alias : "";
    fields.machineAlias.set_value(editor.suggestedAlias);
  }
  fleet.serverError = "";
}

export function toggleStart(fleet, editor, name) {
  if (fleet.savingServer || editor.kind !== "wsl" || fleet.serverEditor !== editor ||
      !name || fleet.panels[0].inputs.serverDistro.value().trim() !== name) return;
  editor.startTarget = editor.startTarget === name ? null : name;
}

export function distroChanged(editor, name) {
  if (editor?.kind === "wsl" && editor.startTarget !== name.trim()) editor.startTarget = null;
}

export function requestAdmission(fleet, editor, cx, method, mutate) {
  if (fleet.savingServer || fleet.serverEditor !== editor) return;
  if (editor.loading) {
    fleet.serverError = "候補の確認が終わってからもう一度お試しください。";
    return;
  }
  const { kind, id, previous, core, remoteRoot } = editor;
  const fields = fleet.panels[0].inputs;
  const machine = fields.machineAlias.value().trim();
  const cli = fields.serverCli.value().trim();
  if (!machine || method === "register" && !cli) {
    fleet.serverError = method === "register" ? "hc の登録名と実行ファイルを指定してください。" : "hc の接続先を指定してください。";
    return;
  }
  const target = (kind === "wsl" ? fields.serverDistro : fields.serverTarget).value().trim();
  const chosen = kind === "ssh" && editor.chosenAlias;
  if (chosen && (!sameAlias(editor) || chosen.name !== target)) {
    fleet.serverError = "SSH の候補を選び直してください。手入力する場合は追加画面を開き直してください。";
    return;
  }
  mutate(fleet, cx, method, {
    kind, machine, core, target, remoteRoot, environmentId: id, expectedServer: previous,
    startIfStopped: kind === "wsl" && !!target && editor.startTarget === target,
    name: fields.serverName.value().trim(), session: fields.serverSession.value().trim(),
    ...(chosen ? { aliasRevision: chosen.revision } : {}),
    ...(method === "register" ? { cli } : {}),
  });
}
