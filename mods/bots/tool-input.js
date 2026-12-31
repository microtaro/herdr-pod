// Only user-entered values cross back to the host. A masked saved row is a
// reference, never a pre-filled password or an empty replacement.
export function connectionName(state, name, before) {
  const taken = new Set([...(state.own || []).filter((entry) => entry.name !== before),
    ...(state.inherited || []).filter((entry) => !entry.plugin && !entry.shared)].map((s) => s.name));
  for (const key of state.reservedNames || []) taken.add(key);
  if (!taken.has(name)) return;
  for (let i = 2; ; i++) {
    const suffix = "-" + i, alternative = name.slice(0,64-suffix.length) + suffix;
    if (!taken.has(alternative)) return alternative;
  }
}

export function connectionConfig(draft) {
  const name = draft.name.value(), http = draft.http, url = draft.url.value(), command = draft.command.value();
  if (!/^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/.test(name)) throw Error("名前は英数字で始まる64文字以内の英数字と - _ を使ってください。");
  if (http && (!/^https?:\/\/[^/\s?#]+/i.test(url) || url.length > 2048 || /[\s\\\0]/.test(url)))
    throw Error("HTTP または HTTPS の URL を指定してください。");
  if (!http && (!command || command.trim() !== command || command.length > 1024 || /[\0\r\n]/.test(command)))
    throw Error("実行ファイルを1つ指定してください。");
  const seen = new Set();
  const fields = http ? draft.headers : draft.env;
  if (fields.length > 64) throw Error("秘密値は64件までです。");
  const rows = fields.map((row) => {
    const key = row.key.value(), value = row.value.value();
    const check = http || draft.platform === "win32" ? key.toLowerCase() : key;
    const valid = http ? /^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/ : /^[A-Za-z_][A-Za-z0-9_]*$/;
    if (!valid.test(key) || key.length > 256 || seen.has(check)) throw Error("名前の形式または重複を確認してください。");
    seen.add(check);
    if (!value && row.configured && !draft.needsHeaders) return { key, keep:true };
    if (!value || value.length>4096 || value.includes("\0") || (http && /[\r\n]/.test(value)))
      throw Error("秘密値を入力してください。ヘッダーでは改行できません。");
    return { key, value };
  });
  if (http) return { name, url, transport:"http", headers:rows };
  const args = draft.args.map((arg) => arg.value());
  if (args.length > 64 || args.some((s) => s.includes("\0") || s.length>4096)) throw Error("引数は各4096文字、64件までです。");
  return { name, command, args, env:rows };
}
