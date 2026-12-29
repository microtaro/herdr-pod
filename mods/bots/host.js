import { appHome, exec, settings } from "herdr";
import { connect } from "net";
import { Runtime } from "./rpc.js";
import { cli, prefix } from "./config.js";
import { hosts } from "./hosts.js";
import { catalog, MachineRuntime, distributionPath } from "./fleet.js";

export const nativeWindows = /\.exe$/i.test(cli);
export function hostName(target = null) {
  if (target) return target.name;
  if (nativeWindows) return "Windows";
  const distro = settings().wsl;
  return distro ? distro + " · WSL" : "Linux";
}
function primaryHost() {
  // Resolve the bundled executable during view initialization, before catalog builds the host key.
  const file = cli === "herdr-bots.exe" ? appHome() + "\\mods\\bots\\" + cli : cli;
  return { primary: true, cli: file, prefix, name: hostName(), wsl: nativeWindows ? null : settings().wsl };
}
export function executionHosts() {
  return catalog(primaryHost(), hosts);
}
export function hostPath(file, target = null) {
  const drive = file.match(/^([a-z]):[\\/]/i);
  if (target?.machine && (target.windows ? !drive : !file.startsWith("/")))
    throw Error("別のマシンでは実行先の絶対パスを指定してください。");
  if (target ? target.windows : nativeWindows) {
    if (drive || /^\\\\[^\\]+\\[^\\]+/.test(file)) return file;
    throw Error("Windows の絶対パスを指定してください。");
  }
  const inside=distributionPath(file,target?.wsl || (!target && settings().wsl));
  if(inside)return inside;
  if (drive) return "/mnt/" + drive[1].toLowerCase() + file.slice(2).replaceAll("\\", "/");
  if (file.startsWith("/")) return file;
  throw Error("実行環境から読めるファイルを指定してください。");
}

async function launch(target) {
  const primary = target.primary;
  if (primary && nativeWindows && settings().wsl)
    throw Error("Windows 版の Bots です。Machines の This computer を Windows に切り替えて再起動してください。");
  const file = target.cli;
  const args = [...(target.prefix || []), "runtime"];
  const distro = !primary && target.wsl;
  const r = distro
    ? await exec(settings().wsl ? "/mnt/c/Windows/System32/wsl.exe" : "wsl.exe",
        ["--distribution", distro, "--exec", file, ...args], { on: null })
    : await exec(file, args, { on: null });
  let value;
  try {
    value = JSON.parse(r.stdout);
  } catch {
    throw Error(r.stderr || "Bots の起動通知を読めません。付属 CLI を確認してください。");
  }
  if (r.code !== 0 || value.error) throw Error(value.error || r.stderr);
  return value;
}

function localRuntime(target) {
  const host = target && !target.machine ? target : primaryHost();
  return new Runtime(() => launch(host), connect);
}

export function openRuntime(cx, changed, failed, target = null, shared = null) {
  const local = shared || localRuntime(target);
  if (target?.machine) {
    const remote = new MachineRuntime(local, target, !shared);
    if (!shared) cx.spawn((c) => local.run(c, () => {}, () => {}));
    cx.spawn((c) => remote.run(c, changed, failed));
    return remote;
  }
  cx.spawn((c) => local.run(c, (rev) => changed(c, rev), (e) => failed(c, e)));
  return local;
}
