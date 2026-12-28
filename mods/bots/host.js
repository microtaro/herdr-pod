import { exec, settings } from "herdr";
import { connect } from "net";
import { Runtime } from "./rpc.js";
import { cli, prefix } from "./config.js";

export const nativeWindows = /\.exe$/i.test(cli);
export function hostName() {
  if (nativeWindows) return "Windows";
  const distro = settings().wsl;
  return distro ? distro + " · WSL" : "Linux";
}

export function hostPath(file) {
  const drive = file.match(/^([a-z]):[\\/]/i);
  if (nativeWindows) {
    if (drive || /^\\\\[^\\]+\\[^\\]+/.test(file)) return file;
    throw Error("Windows の絶対パスを指定してください。");
  }
  if (drive) return "/mnt/" + drive[1].toLowerCase() + file.slice(2).replaceAll("\\", "/");
  if (file.startsWith("/")) return file;
  throw Error("実行環境から読めるファイルを指定してください。");
}

async function launch() {
  if (nativeWindows && settings().wsl)
    throw Error("Windows 版の Bots です。Machines の This computer を Windows に切り替えて再起動してください。");
  const r = await exec(cli, [...prefix, "runtime"], { on: null });
  let value;
  try {
    value = JSON.parse(r.stdout);
  } catch {
    throw Error(r.stderr || "Bots の起動通知を読めません。付属 CLI を確認してください。");
  }
  if (r.code !== 0 || value.error) throw Error(value.error || r.stderr);
  return value;
}

export function openRuntime(cx, changed, failed) {
  const runtime = new Runtime(launch, connect);
  cx.spawn((c) => runtime.run(c, (rev) => changed(c, rev), (e) => failed(c, e)));
  return runtime;
}
