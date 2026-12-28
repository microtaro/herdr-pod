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
    v.toolEdit = false;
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
      label.child(
        button("details-" + name, "編集", (cx) =>
          v.request(cx, "bots.tools.details", { ...params, name }, (r) => {
            if (profile !== v.profile || profile.revision !== r.revision) return;
            reset();
            v.toolDetails = { version: r.version, name };
            v.toolEdit = true;
            fields.toolName.set_value(r.server.command);
            fields.toolConfig.set_value(JSON.stringify(r.server.args || []));
            fields.toolSource.set_value((r.server.env || []).map((e) => e.key).join("\n"));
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
        .child(form("接続名（省略可）", fields.toolName))
        .child(form("起動コマンド", fields.toolSource, 2))
        .child(small("実行ファイルと引数、または codex mcp add や claude mcp add の1行を貼り付けます。"));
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
              if (!edit) payload = { ...params, name: input || undefined, source };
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
                message:
                  "このボットが次のコマンドを起動できるようにします。実行元と引数を確認しましたか？\n" +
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
