// Only the primary panel owns the list. hc remains responsible for credentials and transport.
import { props, closeOverlay, setShared, shared } from "herdr";
import { readCandidates, chooseTarget, toggleStart, requestAdmission } from "./server-admission.js";
import { profileOrigin, sameEditor } from "./profile.js";
import { hostPinned, machineStatus, waitForAddedHost } from "./host-creation.js";
import { row, card, fill, button, small, title, clip, form, theme } from "./ui.js";

const kinds = { existing: "登録済みの hc", ssh: "SSH", wsl: "WSL", windows: "Windows" };

export function refreshMachines(fleet, cx) {
  const local = fleet.panels[0];
  if (!local?.host.primary || local.closed || fleet.savingServer) return;
  if (fleet.refreshing) {fleet.requestRefresh=true;return;}
  const generation=fleet.serverGeneration, rpc=local.rpc;
  fleet.refreshing = true;
  cx.spawn(async (c) => {
    try {
      const result = await rpc.call("servers.list");
      if (local.closed || rpc!==local.rpc || generation!==fleet.serverGeneration) return;
      fleet.machines = result;
      local.data.servers = result.servers;
      fleet.syncServers(result.servers, c);
      const requested=fleet.selectMachine;
      if(requested && !fleet.serverEditor) {
        fleet.selectMachine=null;
        const machine=result.machines.find(m=>m.id===requested.core && m.name===requested.machine);
        if (!machine) fleet.serverError="hc の登録が変わりました。最新の一覧から選び直してください。";
        else edit(fleet,"existing",result.servers.find(s=>s.core===machine.id) ||
          {machine:machine.name,core:machine.id,cli:"herdr-bots"});
      }
    } catch (e) {
      if (local.closed || rpc!==local.rpc || generation!==fleet.serverGeneration) return;
      fleet.machines = { warning: String(e), machines: [], servers: local.data.servers || [] };
    } finally {
      fleet.refreshing = false;
      if(fleet.requestRefresh){fleet.requestRefresh=false;refreshMachines(fleet,c);}
      c.notify();
    }
  });
}

export function receiveServer(v,cx) {
  if (typeof v.serverTicket!=="string" || v.mode!=="new" || !v.active || !sameEditor(v) || hostPinned(v)) return;
  const key="bots.addedServer."+v.serverTicket, added=shared(key);
  if (!added?.binding || !added.environmentId || !added.core) return;
  const ticket=v.serverTicket={};
  const editor=v.editorOrigin;
  cx.spawn(async c=>{
    setShared(key,null);
    if (v.serverTicket !== ticket || v.closed || v.editorOrigin!==editor || !v.active ||
        v.mode!=="new" || !sameEditor(v) || hostPinned(v) || v.hostChange) return;
    v.popup="host";
    v.error="接続先を確認中…";
    refreshMachines(v.fleet,c);
    c.notify();
    await waitForAddedHost(v,c,ticket,added);
  });
}

function mutate(fleet, cx, method, params) {
  if (fleet.savingServer) return;
  const local = fleet.panels[0], rpc=local.rpc, origin=profileOrigin(local);
  if (!origin || !local.host.primary || local.offline || local.closed) {
    fleet.serverError="メインの実行先を確認できません。";
    return;
  }
  const editor=fleet.serverEditor, ticket=props()?.serverTicket;
  if (editor?.origin && editor.origin!==JSON.stringify(origin)) {
    fleet.serverError="登録場所が変わりました。最新の一覧から開き直してください。";
    return;
  }
  if (params.kind==="existing" && !fleet.machines?.machines.some(m=>m.id===params.core && m.name===params.machine)) {
    fleet.serverError="最新の hc 一覧から接続先を選んでください。";
    return;
  }
  fleet.serverGeneration={};
  fleet.savingServer = true;
  fleet.serverStage=method==="install"?"Pod を導入して接続を確認しています…":
    params.kind==="wsl"?"WSL の状態を確認して hc に接続しています…":
    method==="installPlan"?"導入先とファイルを確認しています…":"接続先と登録内容を確認しています…";
  fleet.serverError = fleet.serverNotice = "";
  cx.spawn(async (c) => {
    try {
      const result = await rpc.call("servers." + method, { ...params, ...origin });
      if (local.closed || local.rpc!==rpc || JSON.stringify(profileOrigin(local))!==JSON.stringify(origin)) return;
      if (method === "installPlan") {
        fleet.serverEditor = { ...editor, kind: "existing", id: params.environmentId, plan: result, name: params.name };
        local.inputs.machineAlias.set_value(result.machine);
        return;
      }
      fleet.serverEditor = null;
      fleet.removingServer = null;
      if (method==="register" || method==="install") {
        fleet.serverNotice=result.name+(result.updated?" の登録を更新しました。":" を登録しました。");
        fleet.serverError=(result.warnings || []).join(" ");
        if (ticket && editor && editor.id===params.environmentId && !result.updated && !fleet.serverError && result.binding) {
          setShared("bots.addedServer."+ticket,{environmentId:result.environmentId,core:result.core,binding:result.binding});
          closeOverlay(String(fleet.overlayId));
          return;
        }
      }
      local.reload(c);
    } catch (e) {
      fleet.serverError = String(e);
    } finally {
      fleet.savingServer = false;
      fleet.serverStage="";
      refreshMachines(fleet, c);
      c.notify();
    }
  });
}

function addAliases(fleet,editor,cx) {
  const local=fleet.panels[0], rpc=local.rpc, origin=profileOrigin(local);
  if (fleet.savingServer || fleet.serverEditor!==editor || editor.loading || !editor.selection?.length ||
      !origin || editor.origin!==JSON.stringify(origin) || !local.host.primary || local.offline) return;
  const current=()=>!local.closed && !local.offline && local.rpc===rpc && fleet.serverEditor===editor &&
    editor.origin===JSON.stringify(profileOrigin(local));
  const selection=editor.selection.slice(), revision=editor.revision;
  fleet.serverGeneration={};
  fleet.savingServer=true;
  fleet.serverNotice=fleet.serverError="";
  cx.spawn(async c=>{
    const errors=[];
    let added=0, skipped=0;
    try {
      for(const [index,target] of selection.entries()) {
        if (!current()) break;
        fleet.serverStage="hc に登録中　"+(index+1)+" / "+selection.length+"　"+target;
        c.notify();
        try {
          const result=await rpc.call("servers.sshImport",{target,aliasRevision:revision,confirm:true,...origin});
          if (result.added) added++; else skipped++;
        } catch(e) { errors.push(target+"　"+String(e)); }
      }
      if (!current()) return;
      fleet.serverNotice="hc に "+added+" 件追加、登録名の重複 "+skipped+" 件、失敗 "+errors.length+
        " 件。Pod に接続するには登録済みの hc から選んでください。";
      fleet.serverError=errors.join("\n");
      if (!errors.length) editAfterImport(fleet);
      else editor.confirmImport=false;
    } finally {
      fleet.serverStage="";
      fleet.savingServer=false;
      refreshMachines(fleet,c);
      c.notify();
    }
  });
}

function editAfterImport(fleet) {
  fleet.panels[0].inputs.machineAlias.set_value("");
  fleet.serverEditor={kind:"existing",previous:null,origin:JSON.stringify(profileOrigin(fleet.panels[0]))};
}

function registeredRoot(fleet, server) {
  if (!server?.environmentId || !server.core) return;
  const panel=fleet.panels.find(p=>!p.closed && p.host.core===server.core &&
    p.host.environmentId===server.environmentId && p.host.cli===server.cli);
  return panel && profileOrigin(panel)?.expectedRoot;
}

function edit(fleet, kind, server = {}) {
  if (fleet.savingServer) return;
  const inputs = fleet.panels[0].inputs;
  fleet.removingServer = null;
  fleet.serverEditor = { kind, id: server.environmentId, core: server.core,
    previous:server.environmentId?server:null, remoteRoot:registeredRoot(fleet,server), origin:JSON.stringify(profileOrigin(fleet.panels[0])) };
  fleet.serverNotice="";
  fleet.serverError = "";
  inputs.machineAlias.set_value(server.machine || "");
  inputs.serverName.set_value(server.name || "");
  inputs.serverCli.set_value(server.cli || (kind === "wsl" ? "herdr-bots" : ""));
  inputs.serverDistro.set_value("Ubuntu");
  inputs.serverTarget.set_value("");
  inputs.serverSession.set_value("");
}

function formView(fleet, machines) {
  const editor = fleet.serverEditor;
  const { kind, id, plan, name, previous } = editor;
  if (plan) {
    const size = (plan.bytes / 1048576).toFixed(1) + " MiB";
    return card()
      .child(title(plan.machine + " に Pod を導入"))
      .child(small("Herdr Pod " + plan.version + " · " + plan.target + " · " + size))
      .child(
        small(
          plan.build
            ? "ソースと素材を送り、接続先の Cargo でビルドします。依存ライブラリの取得が必要な場合があります。"
            : "実行ファイルと素材を送ります。導入済みなら内容を確認し、再利用します。",
        ),
      )
      .child(small("保存先は接続先のホーム内の .herdr-pod です。設定・会話・認証情報は送りません。"))
      .child(small("SHA-256  " + plan.sha256.slice(0, 16) + "…").tooltip(plan.sha256))
      .child(
        row()
          .child(fill())
          .child(
            button("server-back", "戻る", () => {
              if (!fleet.savingServer) {
                fleet.serverEditor = { ...editor, plan:null, core: plan.core };
                fleet.serverError = "";
              }
            }),
          )
          .child(
            button(
              "server-install",
              fleet.savingServer ? "導入中…" : "導入して接続",
              (cx) => mutate(fleet, cx, "install", { confirm: true, plan, name, environmentId: id, expectedServer:previous, remoteRoot:editor.remoteRoot }),
              "primary",
            ),
          ),
      );
  }
  const fields = fleet.panels[0].inputs;
  const box = card().child(title(kinds[kind]));
  if (editor.confirmImport) {
    box.child(small("選択した SSH の接続先を hc に登録します。Pod への登録と導入は別の操作です。"));
    for(const target of editor.selection) box.child(clip(target+" → "+target.toLowerCase()));
    return box.child(row()
      .child(button("server-import-back","戻る",()=>{if(!fleet.savingServer) editor.confirmImport=false;}))
      .child(button("server-import-confirm","hc に登録",c=>addAliases(fleet,editor,c),"primary")));
  }
  if (kind === "existing") {
    if (!machines.length) {
      const host = fleet.machines;
      const choice = host?.windows ? "SSH または WSL" : host?.wsl ? "SSH または Windows" : "SSH";
      if (host && !host.warning)
        box.child(small("hc に登録された接続先がありません。" + choice + " で追加できます。"));
    }
    for (const m of machines) {
      if (id && m.id!==editor.core) continue;
      const selected = fields.machineAlias.value() === m.name && editor.core===m.id;
      box.child(
        button(
          "machine-" + m.name,
          row()
            .flex_1()
            .child(clip((selected ? "✓  " : "     ") + m.name))
            .child(fill())
            .child(small((m.distro || (m.via ? "--via" : "SSH")) + " · " + (m.host || m.name)+" · "+machineStatus(m))),
          (cx) => {
            if (fleet.savingServer || fleet.serverEditor!==editor) return;
            const registered=fleet.machines.servers.find(s=>s.core===m.id);
            if (registered && !id) return edit(fleet,"existing",registered);
            fields.machineAlias.set_value(m.name);
            fleet.serverEditor.core = m.id;
            const saved = fleet.defaults.find((h) => h.machine === m.name);
            if (saved) fields.serverCli.set_value(saved.cli);
            cx.notify();
          },
          selected ? "raised" : "quiet",
        ),
      );
    }
  } else {
    box.child(
      row(10)
        .child(form("hc の登録名", fields.machineAlias).flex_1())
        .child(
          form(
            kind === "windows"
              ? "Windows 版 hc.exe のパス"
              : kind === "ssh"
                ? "SSH 接続先"
                : "ディストリビューション",
            kind === "wsl" ? fields.serverDistro : fields.serverTarget,
          ).flex_1(),
        ),
    );
    if (kind==="ssh" || kind==="wsl") {
      const ssh=kind==="ssh", input=ssh?fields.serverTarget:fields.serverDistro;
      box.child(button("server-candidates",editor.loading?"確認中…":ssh?"SSH 設定から別名を探す":"WSL 一覧を確認",
        c=>readCandidates(fleet,c),"raised"));
      if (editor.options) {
        const options=row(4).flex_wrap();
        const query=ssh ? input.value().trim().toLowerCase() : "";
        const source=editor.options;
        const list=source.filter(item=>!ssh || item.toLowerCase().includes(query));
        for (const item of list.slice(0,20)) {
          const name=ssh?item:item.name;
          const detail=ssh?"":" · WSL "+item.version+(item.running?" · 実行中":" · 停止中または状態不明");
          if (!ssh && item.version!=="2") options.child(small(name+detail));
          else options.child(button("server-select-"+name,
            (ssh && editor.bulk ? (editor.selection.includes(name)?"☑ ":"☐ ") : "")+name+detail,()=>{
            chooseTarget(fleet,editor,source,item);
          }));
        }
        if(!list.length) options.child(small("候補がありません。"));
        if(list.length>20) options.child(small(ssh?"先頭20件を表示しています。接続先を入力して絞り込めます。":"先頭20件を表示しています。他の名前は直接入力してください。"));
        box.child(options);
        if (ssh && editor.options.length) {
          box.child(button("ssh-select",editor.bulk?"一括登録をやめる":"複数の別名を選ぶ",()=>{
            if (!fleet.savingServer) { editor.bulk=!editor.bulk; editor.selection=[]; }
          }));
          if (editor.bulk) {
            box.child(small("選択中　"+editor.selection.length+" / 20　登録名には別名の英小文字を使います。"));
            if (editor.selection.length) box.child(button("ssh-import","選んだ接続先を確認…",()=>{
              if(!fleet.savingServer) editor.confirmImport=true;
            },"raised"));
            return box;
          }
        }
      }
      if (!ssh) {
        const distro=input.value().trim();
        const on=distro && editor.startTarget===distro;
        box.child(button("server-wsl-start",(on?"☑":"☐")+" 停止中または状態不明でも WSL を起動する",
          () => toggleStart(fleet,editor,distro)));
      }
    }
    box.child(form("相手の hc セッション（任意）", fields.serverSession));
    box.child(
      small(
        "登録名とセッション名は英小文字か数字で始め、英小文字・数字・.・_・- で32文字以内。端末 ID は使えません。",
      ),
    );
    box.child(
      small(
        kind === "ssh"
          ? "ホスト名、user@host:ポート、ssh -p 2222 user@host を指定できます。鍵と中継は SSH 設定で指定してください。"
          : kind === "windows"
            ? "hc.exe は /mnt/c/…、Pod は Windows のパスで指定します。"
            : "hc の --via で wsl.exe から起動します。",
      ),
    );
  }
  box
    .child(form("表示名（任意）", fields.serverName))
    .child(form("接続先の herdr-bots または herdr-bots.exe", fields.serverCli))
    .child(small("信頼できる接続先だけを選んでください。導入済みならパスを指定して接続できます。"))
    .child(
      row()
        .flex_wrap()
        .child(
          button(
            "server-plan",
            kind === "existing" ? "接続先に Pod を導入…" : "hc に登録して Pod の導入方法を確認…",
            (cx) => requestAdmission(fleet,editor,cx,"installPlan",mutate),
            "raised",
          ),
        ),
    )
    .child(
      row()
        .child(fill())
        .child(
          button("server-back", "キャンセル", () => {
            if (!fleet.savingServer) {
              fleet.serverEditor = null;
              fleet.serverError = "";
            }
          }),
        )
        .child(
          button(
            "server-save",
            fleet.savingServer ? "確認中…" : "接続",
            (cx) => requestAdmission(fleet,editor,cx,"register",mutate),
            "primary",
          ),
        ),
    );
  return box;
}

export function serversPage(fleet, list) {
  const local = fleet.panels[0];
  const inventory = fleet.machines;
  list.child(
    row()
      .child(title("サーバー"))
      .child(fill())
      .child(
        button(
          "add-server",
          "＋ サーバーを追加",
          (cx) => {
            if (fleet.savingServer) return;
            fleet.serverMenu = !fleet.serverMenu;
            if (fleet.serverMenu) refreshMachines(fleet, cx);
          },
          "primary",
        ),
      ),
  );
  if (fleet.serverMenu) {
    const choices = row(6).flex_wrap();
    for (const kind of Object.keys(kinds)) {
      if (kind === "wsl" && !inventory?.windows) continue;
      if (kind === "windows" && !inventory?.wsl) continue;
      choices.child(
        button(
          "add-" + kind,
          kinds[kind],
          () => {
            fleet.serverMenu = false;
            edit(fleet, kind);
          },
          "raised",
        ),
      );
    }
    list.child(choices);
  }
  if (fleet.serverStage) list.child(small(fleet.serverStage));
  if (fleet.serverNotice) list.child(small(fleet.serverNotice));
  if (fleet.serverError || inventory?.warning)
    list.child(small(fleet.serverError || inventory.warning, theme().blocked));
  if (fleet.serverEditor) {
    if (fleet.serverError && !fleet.savingServer) {
      list.child(button("choose-another-host","別のホストを選ぶ",()=>{
        fleet.serverEditor=null;
        fleet.serverError="";
        fleet.serverMenu=true;
      }));
    }
    list.child(formView(fleet, inventory?.machines || []));
  }
  list.child(
    card()
      .child(
        row()
          .child(clip(local.host.name).font_semibold())
          .child(fill())
          .child(small(local.offline ? "切断" : "メインの実行先")),
      )
      .child(small(local.host.cli).truncate().tooltip(local.host.cli)),
  );
  if (!inventory) list.child(small("接続先を確認中…"));
  const saved = local.data.servers || inventory?.servers || [];
  for (const s of saved) {
    const id = s.environmentId;
    const panel = fleet.panels.find((p) => p.host.environmentId === id);
    const machine = inventory?.machines.find((m) => m.name === s.machine);
    const state = !s.enabled ? "無効" : panel?.offline ? "切断" : panel?.ready ? "接続済み" : "接続中";
    const box = card()
      .child(row().child(clip(s.name).font_semibold()).child(fill()).child(small(state)))
      .child(
        small(s.machine + (machine ? (machine.via ? " · --via" : " · SSH") : "") + "　" + s.cli)
          .truncate()
          .tooltip(s.cli),
      );
    if (panel?.offline)
      box.child(
        small(
          panel.inventoryError || panel.disconnectError || "相手の接続を確認してください",
          theme().blocked,
        ),
      );
    const actions = row(4).flex_wrap();
    if (fleet.removingServer === id) {
      box.child(small("Pod の一覧から外し、個別の連絡の送信待ちと返信確認を終了します。hc の登録や相手のデータは残ります。"));
      actions
        .child(
          button("keep-" + id, "キャンセル", () => {
            fleet.removingServer = null;
          }),
        )
        .child(
          button(
            "forget-" + id,
            "一覧から外す",
            (cx) => mutate(fleet, cx, "remove", { environmentId: id, expectedServer:fleet.removeExpected }),
            "primary",
          ),
        );
    } else {
      actions
        .child(
          button("reconnect-" + id, s.enabled ? "再接続" : "有効にする", (cx) =>
            mutate(fleet, cx, "register", { ...s, expectedServer:s, remoteRoot:registeredRoot(fleet,s) }),
          ),
        )
        .child(button("edit-" + id, "編集", () => edit(fleet, "existing", s)));
      if (s.enabled)
        actions.child(
          button("disable-" + id, "無効にする", (cx) => mutate(fleet, cx, "disable", { environmentId: id, expectedServer:s })),
        );
      actions.child(fill()).child(
        button("remove-" + id, "外す", () => {
          if (fleet.savingServer) return;
          fleet.removingServer = id;
          fleet.removeExpected = s;
        }),
      );
    }
    list.child(box.child(actions));
  }
  for (const h of fleet.defaults.slice(1))
    if (!h.machine || !saved.some((s) => s.machine === h.machine))
      list.child(
        card().child(
          row()
            .child(clip(h.name))
            .child(fill())
            .child(small("hosts.js"))
            .when(!!h.machine, (r) =>
              r.child(button("bind-" + h.machine, "グループで使う", () => edit(fleet, "existing", h))),
            ),
        ),
      );
  if (!saved.length && !fleet.serverEditor)
    list.child(small("別のコンピューターを追加すると、その Bot もグループに招待できます。"));
}
