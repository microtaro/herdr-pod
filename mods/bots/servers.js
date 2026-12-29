// Only the primary panel owns the list. hc remains responsible for credentials and transport.
import { row, card, fill, button, small, title, clip, form, theme } from "./ui.js";

const kinds = { existing: "登録済みの hc", ssh: "SSH", wsl: "WSL", windows: "Windows" };

export function refreshMachines(fleet, cx) {
  const local = fleet.panels[0];
  if (!local?.host.primary || fleet.refreshing) return;
  fleet.refreshing = true;
  cx.spawn(async (c) => {
    try {
      const result = await local.rpc.call("servers.list");
      fleet.machines = result;
      local.data.servers = result.servers;
      fleet.syncServers(result.servers, c);
    } catch (e) {
      fleet.machines = { warning: String(e), machines: [], servers: local.data.servers || [] };
    } finally {
      fleet.refreshing = false;
      c.notify();
    }
  });
}

function mutate(fleet, cx, method, params) {
  if (fleet.savingServer) return;
  fleet.savingServer = true;
  fleet.serverError = "";
  const local = fleet.panels[0];
  cx.spawn(async (c) => {
    try {
      const result = await local.rpc.call("servers." + method, params);
      if (method === "installPlan") {
        fleet.serverEditor = { kind: "existing", id: params.environmentId, plan: result, name: params.name };
        local.inputs.machineAlias.set_value(result.machine);
        return;
      }
      fleet.serverEditor = null;
      fleet.removingServer = null;
      local.reload(c);
    } catch (e) {
      fleet.serverError = String(e);
    } finally {
      fleet.savingServer = false;
      refreshMachines(fleet, c);
      c.notify();
    }
  });
}

function edit(fleet, kind, server = {}) {
  if (fleet.savingServer) return;
  const inputs = fleet.panels[0].inputs;
  fleet.removingServer = null;
  fleet.serverEditor = { kind, id: server.environmentId, core: server.core };
  fleet.serverError = "";
  inputs.machineAlias.set_value(server.machine || "");
  inputs.serverName.set_value(server.name || "");
  inputs.serverCli.set_value(server.cli || (kind === "wsl" ? "herdr-bots" : ""));
  inputs.serverDistro.set_value("Ubuntu");
  inputs.serverTarget.set_value("");
  inputs.serverSession.set_value("");
}

function formView(fleet, machines) {
  const { kind, id, plan, name } = fleet.serverEditor;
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
                fleet.serverEditor = { kind, id, core: plan.core };
                fleet.serverError = "";
              }
            }),
          )
          .child(
            button(
              "server-install",
              fleet.savingServer ? "導入中…" : "導入して接続",
              (cx) => mutate(fleet, cx, "install", { confirm: true, plan, name, environmentId: id }),
              "primary",
            ),
          ),
      );
  }
  const fields = fleet.panels[0].inputs;
  const params = () => ({
    kind,
    machine: fields.machineAlias.value().trim(),
    core: fleet.serverEditor.core,
    environmentId: id,
    name: fields.serverName.value().trim(),
    session: fields.serverSession.value().trim(),
    target: (kind === "wsl" ? fields.serverDistro : fields.serverTarget).value().trim(),
  });
  const box = card().child(title(kinds[kind]));
  if (kind === "existing") {
    if (!machines.length) {
      const host = fleet.machines;
      const choice = host?.windows ? "SSH または WSL" : host?.wsl ? "SSH または Windows" : "SSH";
      if (host && !host.warning)
        box.child(small("hc に登録された接続先がありません。" + choice + " で追加できます。"));
    }
    for (const m of machines) {
      const selected = fields.machineAlias.value() === m.name;
      box.child(
        button(
          "machine-" + m.name,
          row()
            .flex_1()
            .child(clip((selected ? "✓  " : "     ") + m.name))
            .child(fill())
            .child(small((m.via ? "--via" : "SSH") + " · " + m.host)),
          (cx) => {
            if (fleet.savingServer) return;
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
    box.child(form("相手の hc セッション（任意）", fields.serverSession));
    box.child(
      small(
        "登録名とセッション名は英小文字か数字で始め、英小文字・数字・.・_・- で32文字以内。端末 ID は使えません。",
      ),
    );
    box.child(
      small(
        kind === "ssh"
          ? "鍵とホストの確認を済ませた SSH 接続を使います。"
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
            (cx) => {
              const p = params();
              if (!p.machine) {
                fleet.serverError = "hc の接続先を指定してください。";
                return;
              }
              mutate(fleet, cx, "installPlan", p);
            },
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
            (cx) => {
              const machine = fields.machineAlias.value().trim(),
                cli = fields.serverCli.value().trim();
              if (!machine || !cli) {
                fleet.serverError = "hc の登録名と実行ファイルを指定してください。";
                return;
              }
              mutate(fleet, cx, "register", { ...params(), machine, cli });
            },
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
  if (fleet.serverError || inventory?.warning)
    list.child(small(fleet.serverError || inventory.warning, theme().blocked));
  if (fleet.serverEditor) list.child(formView(fleet, inventory?.machines || []));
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
      box.child(small("Pod の一覧から外します。hc の登録や相手のデータは残ります。"));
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
            (cx) => mutate(fleet, cx, "remove", { environmentId: id }),
            "primary",
          ),
        );
    } else {
      actions
        .child(
          button("reconnect-" + id, s.enabled ? "再接続" : "有効にする", (cx) =>
            mutate(fleet, cx, "register", s),
          ),
        )
        .child(button("edit-" + id, "編集", () => edit(fleet, "existing", s)));
      if (s.enabled)
        actions.child(
          button("disable-" + id, "無効にする", (cx) => mutate(fleet, cx, "disable", { environmentId: id })),
        );
      actions.child(fill()).child(
        button("remove-" + id, "外す", () => {
          fleet.removingServer = id;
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
