const foldName = (name) => name.trim().normalize("NFKC").toLowerCase();

export function folderError(name, folders, old) {
  const key = foldName(name);
  if (!key) return "名前が必要です。";
  if (name.trim().length > 55 && name !== old) return "フォルダー名は55文字以内です。";
  if (["フォルダーなし","no folder"].includes(key) || folders.some((f) => f !== old && foldName(f) === key))
    return "この名前はすでに使われています。";
  return "";
}

export function folderMembers(data, name) {
  return [
    ...data.rooms.filter((r) => !r.main && !r.archived && r.folder === name).map((r) => "room:" + r.id),
    ...data.bots.filter((r) => !r.archived && r.folder === name).map((r) => "bot:" + r.id),
  ];
}

export function folderMoves(items, folders) {
  return [...(items.some((i) => i.folder) ? [""] : []),...folders]
    .map((name) => ({ name, current:items.every((i) => i.folder === name) }));
}

export function chosenMembers(data, selected) {
  const rows = new Map(selected.map((r) => [r.kind + ":" + r.id,r]));
  return [
    ...data.rooms.map((r) => rows.get("room:" + r.id)),
    ...data.bots.map((b) => rows.get("bot:" + b.id)),
  ].filter(Boolean);
}
