// Only copied to a disposable HERDR_APP_HOME by the Windows verification.
import { View, div } from "gpui-kit";
import { exec, checking, writeTextFile } from "herdr";
import { runner, inbox } from "./test-config.js";

async function send(action, data) {
  const response = await exec(runner, [action, inbox, data], { on: null, timeout: 30000 });
  if (response.code !== 0) throw Error(response.stderr || response.stdout);
  return JSON.parse(response.stdout);
}
export default class DesktopVerification extends View {
  init(_, cx) {
    this.completed = 0;
    this.seen = new Set();
    this.extras = new Set();
    this.current = [];
    this.errors = [];
    if (checking()) return;
    for (let i = 0; i < 4; i++) {
      cx.spawn(async (c) => {
        let last = "";
        try {
          while (true) {
            const task = await send("--app-next", last);
            last = "";
            if (task.stop) {
              this.current[i] = "終了";
              break;
            }
            if (!task.key) continue;
            this.current[i] = task.op;
            c.notify();
            const result = await send("--app-go", JSON.stringify(task));
            if (result.key !== task.key || result.op !== task.op) throw Error("呼び出し先が一致しません");
            if (result.ok)
              (task.op === "orchestration.workerApprovals" ? this.extras : this.seen).add(task.op);
            this.completed++;
            last = JSON.stringify(result);
            this.current[i] = "待機";
            c.notify();
          }
        } catch (e) {
          this.errors.push(String(e).slice(0, 240));
        }
        c.notify();
        // A caught exception is only visible inside this view. Report every
        // consumer's exit to the native PowerShell runner as well.
        if (/^[a-z]:/i.test(inbox))
          await writeTextFile(inbox + "\\reader-" + i + ".json",
            JSON.stringify({ stopped: this.current[i] === "終了", errors: this.errors }), null);
      });
    }
  }
  render() {
    const pane = div()
      .flex()
      .flex_col()
      .p(18)
      .gap(10)
      .child("Bots  |  Windows 動作試験")
      .child(
        "対象操作の成功数  " +
          this.seen.size +
          " / 143　別名  " +
          this.extras.size +
          "　呼び出し総数  " +
          this.completed,
      );
    for (const message of this.current) pane.child(message || "待機");
    for (const e of this.errors) pane.child(e);
    return pane;
  }
}
