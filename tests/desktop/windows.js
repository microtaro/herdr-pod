// Exercise the same call and path conversion as the installed mod.
import { View, div } from "gpui-kit";
import { appHome, checking, writeTextFile } from "herdr";
import { executionHosts, openRuntime, hostName, hostPath } from "./host.js";

export default class WindowsVerification extends View {
  init(_, cx) {
    this.result = "";
    if (checking()) return;
    const runtime = openRuntime(cx, () => {}, () => {});
    this.rpc = runtime;
    cx.spawn(async (c) => {
      try {
        const home = appHome();
        if (hostName() !== "Windows" || hostPath(home) !== home) throw Error("Windows path mismatch");
        const [host] = executionHosts();
        const file = home + "\\mods\\bots\\herdr-bots.exe";
        if (host.cli !== file || host.key !== JSON.stringify([null, null, file, []]))
          throw Error("Windows executable or saved host key changed");
        const role = "日本語 " + 'a"b\\'.repeat(5750);
        const created = await runtime.call("bot.save", { name: "長い入力", role });
        const profile = await runtime.call("profile", { bot: created.bot });
        if (profile.role !== role) throw Error("Profile mismatch");
        const recovered = await runtime.call("runtime.recovery");
        if (recovered.errors.length !== 0) throw Error("Startup recovery failed");
        const frames = [];
        const dock = await runtime.subscribe("orchestration.workerDockSubscribe", { chat: created.chat },
          (frame) => frames.push(frame));
        const settings = await runtime.call("worker.settings", {
          nestedWorkerMaxDepth: 6,
          orchestrationWorkerAutoReleaseEnabled: false,
        });
        if (settings.nestedWorkerMaxDepth !== 6 || settings.orchestrationWorkerAutoReleaseEnabled !== false)
          throw Error("Worker settings mismatch");
        for (let i = 0; i < 80 && frames.length === 0; i++) await c.sleep(50);
        if (!frames[0]?.frames?.length || frames[0].cursor === dock.cursor)
          throw Error("Dock subscription missed a change");
        await runtime.call("orchestration.workerApprovalsUnsubscribe", { subscription: dock.subscriptionId });
        for (let i = 0; i < 80 && !frames.some((f) => f.ended); i++) await c.sleep(50);
        if (!frames.some((f) => f.ended)) throw Error("Subscription did not end");
        const doctor = await runtime.call("doctor");
        if (!/hc\.exe$/i.test(doctor.paths.hc) || !/^[a-z]:/i.test(doctor.root)) throw Error("Wrong host");
        this.result = "Windows · 長文、保存先、Workerの設定と購読を確認";
        await writeTextFile(home + "\\native.json", JSON.stringify({ ok: true, length: role.length, doctor }), null);
      } catch (error) {
        this.result = String(error);
        await writeTextFile(appHome() + "\\native.json", JSON.stringify({ ok: false, error: this.result }), null);
      }
      c.notify();
    });
  }
  close() {
    this.rpc?.close();
  }
  render() {
    return div().child(this.result);
  }
}
