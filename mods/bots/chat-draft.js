// Unsent text and file paths belong to this desktop. No file is read or uploaded here.
// Room seats can change, so the room/thread, not the selected seat, owns the draft.
export function draftKey(host, data, chat) {
  if (!data.root || !chat || chat.closed) return null;
  return (
    "bots.draft." +
    JSON.stringify([
      host.key,
      data.environmentId || "",
      data.root,
      chat.room ? "room" : "chat",
      chat.room || chat.id,
    ])
  );
}

export function commentKey(host, data, item) {
  if (!data.root || !item) return null;
  return (
    "bots.draft." + JSON.stringify([host.key, data.environmentId || "", data.root, "item", item.bot, item.id])
  );
}

function empty() {
  return { body: "", files: [], members: [], revision: null };
}

function strings(value) {
  return Array.isArray(value) && value.every((s) => typeof s === "string" && s.length > 0);
}

function decode(raw) {
  if (!raw) return empty();
  const { body, files, members, revision, reply } = JSON.parse(raw);
  if (
    typeof body !== "string" ||
    (reply !== undefined &&
      (!reply ||
        typeof reply.name !== "string" ||
        typeof reply.text !== "string" ||
        (reply.bot !== undefined && typeof reply.bot !== "string"))) ||
    !strings(files) ||
    !strings(members) ||
    (members.length ? !Number.isSafeInteger(revision) : revision !== null)
  )
    throw Error("下書きの形式を確認できません。");
  return { body, files, members, revision, ...(reply ? { reply } : {}) };
}

export class ChatDrafts {
  constructor(storage, warn) {
    this.storage = storage;
    this.warn = warn;
    this.key = null;
    this.state = empty();
  }
  read(key) {
    return decode(key && this.storage.getItem(key)).body;
  }
  open(key) {
    this.key = key;
    this.state = empty();
    this.state = decode(key && this.storage.getItem(key));
    return this.state.body;
  }
  edit(body) {
    if (body !== this.state.body) this.update({ body });
  }
  addFiles(key, files) {
    if (!key || key !== this.key || !files.length) return;
    this.update({ files: [...new Set([...this.state.files, ...files])] });
  }
  removeFile(key, path) {
    if (key && key === this.key) this.update({ files: this.state.files.filter((f) => f !== path) });
  }
  target(members, revision) {
    this.update({ members, revision: members.length ? revision : null });
  }
  stale(room, bots) {
    const { members, revision } = this.state;
    return (
      (this.state.reply?.bot &&
        (this.state.reply.revision !== room?.revision || !bots.some((b) => b.id === this.state.reply.bot))) ||
      (members.length > 0 &&
        (revision !== room?.revision || members.some((id) => !bots.some((bot) => bot.id === id))))
    );
  }
  update(change) {
    if (!this.key) return;
    const previous = this.state;
    const current = { ...previous, ...change };
    this.state = current;
    try {
      if (current.reply || current.body || current.files.length || current.members.length)
        this.storage.setItem(this.key, JSON.stringify(current));
      else this.clearSaved(this.key, previous);
    } catch (error) {
      if (!this.warn) throw error;
      this.warn("下書きはこの画面だけに残っています。この端末に保存できませんでした。");
    }
  }
  clearSaved(key, state) {
    if (key && this.storage.getItem(key) === JSON.stringify(state)) this.storage.removeItem(key);
  }
  // Sending an older snapshot must not erase new text, targets or attachments.
  sent(key, state) {
    const same =
      key === this.key && (this.state === state || JSON.stringify(this.state) === JSON.stringify(state));
    if (same) this.state = empty();
    this.clearSaved(key, state);
    return same;
  }
}
