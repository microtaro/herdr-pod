import { button, card, clip, fill, form, row, small, title, theme } from "./ui.js";

// Keep the launch configuration in Rust. Reading a saved tool never
// returns environment variable values in the editor's state.
export function toolSettings(v, panel, profile) {
  const fields = v.inputs;
  const state = profile.toolState;
  if (!state) return;
  const active = v.checkingTool;
  const params = { botId: profile.id, revision: profile.revision };
  function reset() {
    fields.toolName.set_value("");
    fields.toolConfig.set_value("");
    fields.toolSource.set_value("");
    v.toolEdit = v.toolAdvanced = false;
    v.toolDetails = null;
  }
  function done(response) {
    if (profile !== v.profile) return;
    profile.toolState = response;
    profile.revision = response.revision;
    v.checkResult = null;
    v.shareDraft = null;
    reset();
  }
  const list = card().gap(7);
  const line = row().child(title("MCP サーバー")).child(fill());
  if (!v.toolEdit)
    line.child(
      button(
        "new-connection",
        "＋ 追加",
        () => {
          reset();
          v.toolEdit = true;
        },
        "raised",
      ),
    );
  list.child(line);
  if (!state.own.length) list.child(small("このボット専用の接続はありません。"));
  for (const item of state.own) {
    const name = item.name;
    const label = row().child(clip(name)).child(fill());
    if (item.kind === "stdio") {
      label.child(
        button("connect-" + name, "診断", (cx) => {
          if (active) return;
          v.confirm = {
            message: "保存済みの " + item.program + " を専用ホームで起動してツールを確認しますか？",
            save: (c) => v.checkTool(c, profile, name),
          };
        }),
      );
    }
    {
      label.child(
        button("details-" + name, "編集", (cx) =>
          v.request(cx, "bots.tools.details", { ...params, name }, (r) => {
            if (profile !== v.profile || profile.revision !== r.revision) return;
            reset();
            v.toolDetails = { version: r.version, name, remote: !!r.server.url };
            v.toolEdit = true;
            fields.toolName.set_value(r.server.url || r.server.command);
            fields.toolConfig.set_value(JSON.stringify(r.server.args || []));
            fields.toolSource.set_value(
              (r.server.headers || r.server.env || []).map((e) => e.key).join("\n"),
            );
          }),
        ),
      );
    }
    label.child(
      button(
        "remove-" + name,
        "削除",
        () => {
          v.confirm = {
            message: "このボットの接続 " + name + " を削除しますか？",
            save: (c) => v.request(c, "bots.tools.remove", { ...params, name }, done),
          };
        },
        "warn",
      ),
    );
    list.child(label).child(small(item.program || item.kind));
    for (const problem of state.problems || [])
      if (problem.name === name) list.child(small(problem.problem, theme().blocked));
  }
  for (const item of state.inherited) list.child(small("共通　" + item.name));
  if (v.toolEdit) {
    const edit = v.toolDetails;
    if (!edit)
      list
        .child(form("サーバー URL またはコマンド", fields.toolSource, 2))
        .child(
          button("tool-advanced", "詳細を編集", () => {
            v.toolAdvanced = !v.toolAdvanced;
          }),
        )
        .when(!!v.toolAdvanced, (el) => el.child(form("サーバー名（省略可）", fields.toolName)))
        .when(/^https?:/.test(fields.toolSource.value().trim()), (el) =>
          el.child(form("ヘッダー　1行に名前と値を入力（名前=値）", fields.toolConfig, 2)),
        );
    else if (edit.remote)
      list
        .child(title(edit.name + " を編集"))
        .child(form("URL", fields.toolName))
        .child(form("ヘッダー　名前のみで保存済みの値を維持", fields.toolSource, 2));
    else
      list
        .child(title(edit.name + " を編集"))
        .child(form("実行ファイル", fields.toolName))
        .child(form("引数の配列", fields.toolConfig, 2))
        .child(form("環境変数名を1行に1つ。保存済みの値を維持します。", fields.toolSource, 2));
    list.child(small("接続の変更はすぐ保存されます。パスワードや鍵を直接入力しないでください。"));
    list.child(
      row()
        .child(button("cancel-server", "やめる", reset))
        .child(fill())
        .child(
          button(
            "write-server",
            edit ? "変更を保存" : "接続を追加",
            () => {
              const input = fields.toolName.value().trim(),
                source = fields.toolSource.value().trim();
              let payload;
              const url = edit ? input : source;
              if (edit?.remote || (!edit && /^https?:\/\//.test(url))) {
                const rows = (edit ? source : fields.toolConfig.value())
                  .split("\n")
                  .map((s) => s.trim())
                  .filter(Boolean);
                const headers = rows.map((k) => {
                  const pos = k.indexOf("=");
                  return pos < 0
                    ? { key: k, keep: true }
                    : { key: k.slice(0, pos).trim(), value: k.slice(pos + 1).trim() };
                });
                const name = edit?.name || input || (url.split("/")[2] || "").replace(/[^A-Za-z0-9_-]/g, "-");
                payload = {
                  ...params,
                  name,
                  version: edit?.version,
                  config: { name, url, transport: "http", headers },
                };
              } else if (!edit) payload = { ...params, name: input || undefined, source };
              else {
                try {
                  const args = JSON.parse(fields.toolConfig.value() || "[]");
                  if (!Array.isArray(args) || args.some((arg) => typeof arg !== "string")) throw Error();
                  const env = source
                    .split("\n")
                    .map((k) => k.trim())
                    .filter(Boolean)
                    .map((key) => ({ key, keep: true }));
                  payload = {
                    ...params,
                    name: edit.name,
                    version: edit.version,
                    config: { name: edit.name, command: input, args, env },
                  };
                } catch {
                  v.error = "引数は文字列の配列で指定してください。";
                  return;
                }
              }
              v.confirm = {
                message: payload.config?.url
                  ? "このボットにサーバーへの接続を許可しますか？\n" + payload.config.url.split("?")[0]
                  : "このボットが次のコマンドを起動できるようにします。実行元と引数を確認しましたか？\n" +
                    (edit ? input : source.split(" ")[0]),
                save: (c) => v.request(c, edit ? "bots.tools.update" : "bots.tools.add", payload, done),
              };
            },
            "primary",
          ),
        ),
    );
  }
  if (active) list.child(button("cancel-check", "診断を取り消す", (cx) => v.cancelTool(cx)));
  else if (state.own.some((s) => s.kind === "stdio"))
    list.child(
      button(
        "check-all",
        "専用の接続をまとめて診断",
        () => {
          v.confirm = {
            message: "保存済みのローカルサーバーを一時的に起動し、応答を確認しますか？",
            save: (c) => v.checkTool(c, profile, null),
          };
        },
        "raised",
      ),
    );
  if (v.checkResult) list.child(small(v.checkResult));
  panel.child(list);
}
