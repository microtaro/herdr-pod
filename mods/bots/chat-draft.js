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

// Keep explicit choices through edits and reloads. A newly typed token
// alone never creates a path. The receiving host checks all paths again.
export function retainedSkills(body, rows) {
  const picks=[], seen=new Set();
  if (!Array.isArray(rows)) return picks;
  for (const item of rows) {
    const {name,path}=item || {};
    if (typeof name!=="string" || !name || typeof path!=="string" || !path || seen.has(path)) continue;
    for (const prefix of ["$","/"]) {
      const token=prefix+name;
      let at=body.indexOf(token);
      while (at>=0 && ((prefix==="/" && at && !/\s/.test(body[at-1])) ||
          /[\w:-]/.test(body[at+token.length] || ""))) at=body.indexOf(token,at+1);
      if (at<0) continue;
      seen.add(path);
      picks.push({name,path});
      break;
    }
  }
  return picks;
}

function decode(raw) {
  if (!raw) return empty();
  const { body, files, members, revision, reply, goal, chips, responding, skills } = JSON.parse(raw);
  if (
    typeof body !== "string" ||
    (goal !== undefined && (typeof goal !== "string" || !goal || goal.length>128)) ||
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
  const refs=Array.isArray(chips)?chips.filter(r=>r && files.includes(r.path) &&
    Number.isSafeInteger(r.start) && r.start>=0 && typeof r.label==="string" &&
    /^\[(?:Image|貼り付けたテキスト) #\d+\]$/.test(r.label) && body.startsWith(r.label,r.start)).slice(0,20):[];
  const target=responding?.hidden===true || Number.isSafeInteger(responding?.event) && Number.isSafeInteger(responding?.line);
  const picks=retainedSkills(body,skills);
  return { body, files, members, revision, ...(picks.length?{skills:picks}:{}), ...(target?{responding}:{}), ...(refs.length?{chips:refs}:{}), ...(reply ? { reply } : {}), ...(goal ? {goal} : {}) };
}

// A newly inserted emoji may share its first or last UTF-16 unit with an old one.
export function insertionRange(previous, current) {
  let start=0, right=0;
  while (start<previous.length && previous[start]===current[start]) start++;
  if (previous.codePointAt(start-1)>65535) start--;
  while (right<previous.length-start && right<current.length-start &&
    previous.at(-1-right)===current.at(-1-right)) right++;
  if (right && previous.codePointAt(previous.length-right-1)>65535) right--;
  return { start, right };
}

export class ChatDrafts {
  constructor(storage, warn, publish) {
    this.storage = storage;
    this.publish = publish;
    this.unsaved = new Map();
    this.submitting = new Map();
    this.warn = warn;
    this.key = null;
    this.state = empty();
  }
  read(key) {
    return decode(key && this.storage.getItem(key)).body;
  }
  open(key) {
    this.flush();
    this.key = key;
    this.state = empty();
    this.base = null;
    this.loadFailed = false;
    this.conflict = false;
    this.dirty = false;
    const previous = this.unsaved.get(key);
    if (previous) {
      Object.assign(this, previous, { dirty: true });
      return this.state.body;
    }
    try {
      this.base = key ? this.storage.getItem(key) ?? null : null;
      this.state = decode(this.base);
      const sending=this.submitting.get(key);
      if (sending && this.base!==sending.saved) sending.detached=true;
    } catch (error) {
      this.loadFailed = true;
      throw error;
    }
    return this.state.body;
  }
  refresh(key, body) {
    if (!key || key !== this.key || this.dirty || body !== this.state.body) return false;
    const raw = this.storage.getItem(key) ?? null;
    if (raw === this.base && !this.loadFailed) return false;
    const next = decode(raw);
    if (key !== this.key || this.dirty || body !== this.state.body) return false;
    const sending=this.submitting.get(key);
    if (sending && raw!==sending.saved) sending.detached=true;
    this.base = raw;
    this.state = next;
    this.loadFailed = false;
    return true;
  }
  edit(body, cx) {
    if (body !== this.state.body) this.update({ body }, cx);
    else if (!cx) this.flush();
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
      (members.length > 0 &&
        (revision !== room?.revision || members.some((id) => !bots.some((bot) => bot.id === id))))
    );
  }
  update(change, cx) {
    if (!this.key) return;
    // Only a continuously attached path still represents the submitted image.
    const sending=this.submitting.get(this.key);
    if (sending && change.files) for (const path of sending.kept)
      if (!change.files.includes(path)) sending.kept.delete(path);
    this.state = { ...this.state, ...change };
    if (this.state.skills) {
      const picks=retainedSkills(this.state.body,this.state.skills);
      if (picks.length) this.state.skills=picks;
      else delete this.state.skills;
    }
    this.dirty = true;
    if (!cx || !this.publish) return this.flush();
    if (this.pending) return;
    const ticket = this.pending = {};
    ticket.task=cx.spawn(async (c) => {
      await c.sleep(250);
      if (ticket !== this.pending) return;
      this.pending=null;
      this.flush();
      c.notify();
    });
  }
  flush() {
    this.pending?.task?.cancel?.();
    this.pending = null;
    if (!this.key || !this.dirty) return;
    const key = this.key, current = this.state;
    try {
      if (this.publish && (this.loadFailed || (this.storage.getItem(key) ?? null) !== this.base)) {
        this.conflict = true;
        throw Error("別の窓で変更された下書きがあります。");
      }
      const content = current.goal || current.reply || current.body || current.files.length || current.members.length
        ? JSON.stringify(current) : null;
      if (content) this.storage.setItem(key, content);
      else if (this.base !== null && this.storage.getItem(key) === this.base) this.storage.removeItem(key);
      this.base = content;
      const sending=this.submitting.get(key);
      if (sending) Object.assign(sending,{local:current,saved:content});
      this.unsaved.delete(key);
      this.conflict = this.dirty = false;
      this.publish?.(key);
    } catch (error) {
      this.unsaved.set(key, { base:this.base, state:current, conflict:this.conflict, loadFailed:this.loadFailed });
      if (!this.warn) throw error;
      this.warn(this.conflict ? "他の窓の下書きは変更せず、この入力を画面に残しました。" :
        "下書きはこの画面だけに残っています。この端末に保存できませんでした。");
    }
  }
  // The confirmed target belongs to its draft even after the pane moves.
  returnMessage(key, body, files, restore) {
    const add=(state)=>restore ? restore(state,body,files) : ({
      ...state, body:[body,state.body].filter(Boolean).join("\n"),
      files:[...new Set([...files,...state.files])],
    });
    if (!key) return;
    if (this.key===key) return this.update(add(this.state));
    const pending=this.unsaved.get(key);
    if (pending) { pending.state=add(pending.state); return; }
    const saved=this.storage.getItem(key)??null;
    const next=add(decode(saved));
    if ((this.storage.getItem(key)??null)!==saved) throw Error("別の窓で変更された下書きがあります。");
    this.storage.setItem(key, JSON.stringify(next));
    this.publish?.(key);
  }
  clearSaved(key, state) {
    if (key && this.storage.getItem(key) === JSON.stringify(state)) {
      this.storage.removeItem(key);
      if (this.key === key) this.base = null;
      this.publish?.(key);
    }
  }
  submittingDraft(key, state) {
    const ticket = { local:state, saved:this.base, kept:new Set(state.files) };
    this.submitting.set(key,ticket);
    return () => { if (this.submitting.get(key)===ticket) this.submitting.delete(key); };
  }
  // One continuous insertion survives the submission. Replacements keep all files.
  accepted(key, state, command, sending=this.submitting.get(key)) {
    if (sending?.detached) return null;
    const removed = (current) => {
      const sameReply=current.reply && state.reply && (current.reply===state.reply ||
        current.reply.id!=null && current.reply.id===state.reply.id);
      const reply=!command && sameReply ? undefined : current.reply;
      const {start,right}=insertionRange(state.body,current.body);
      if (start+right!==state.body.length) return {reply};
      const kept=sending?.kept || new Set(state.files);
      const body=current.body.slice(start,current.body.length-right);
      return {
        body,
        ...(current.skills ? {skills:retainedSkills(body,current.skills)} : {}),
        files:current.files.filter((path)=>!kept.has(path)),
        reply,
        ...(current.goal ? {goal:current.goal===state.goal && current.body===state.body ? undefined : current.goal} : {}),
      };
    };
    if (key !== this.key) {
      const local=sending?.local || state;
      const unsaved=this.unsaved.get(key);
      if (unsaved) unsaved.state={...unsaved.state,...removed(unsaved.state)};
      const previous=JSON.stringify(local);
      if (key && (!unsaved || unsaved.base===previous) && this.storage.getItem(key)===previous) {
        const next={...local,...removed(local)};
        const saved=next.body || next.goal || next.reply || next.files.length ? JSON.stringify(next) : null;
        if (saved) this.storage.setItem(key,saved);
        else this.storage.removeItem(key);
        // A failed edit kept in memory still refers to the value we just replaced.
        if (unsaved) unsaved.base=saved;
        this.publish?.(key);
      }
      return null;
    }
    const next=removed(this.state);
    this.update(next);
    return next.body?.length ?? null;
  }
  // Sending an older snapshot must not erase new text, targets or attachments.
  sent(key, state) {
    const same =
      key === this.key && (this.state === state || JSON.stringify(this.state) === JSON.stringify(state));
    if (same) {
      this.state = empty();
      this.pending = null;
      this.dirty = false;
      this.unsaved.delete(key);
    }
    this.clearSaved(key, state);
    return same;
  }
  commandSent(key, state) {
    const submitted = JSON.stringify(state);
    const current = key === this.key;
    if ((current && JSON.stringify(this.state) !== submitted) || this.storage.getItem(key) !== submitted)
      return false;
    const next = { ...state, body: "" };
    if (next.reply || next.files.length || next.members.length)
      this.storage.setItem(key, JSON.stringify(next));
    else this.storage.removeItem(key);
    if (current) {
      this.state = next;
      this.base = this.storage.getItem(key) ?? null;
    }
    this.publish?.(key);
    return current;
  }
}

export function bytes(text) {
  let count = 0;
  for (const char of text) {
    const n = char.codePointAt(0);
    count += n < 128 ? 1 : n < 2048 ? 2 : n < 65536 ? 3 : 4;
  }
  return count;
}

// UTF-16 slices retain complete characters. Even if each code unit needs six
// bytes in JSON, each request stays below the transport's 8 MiB frame ceiling.
export async function storePaste(rpc,origin,text,current,progress) {
  const total=bytes(text);
  if (!total || total>16*1024*1024) throw Error("貼り付けは16 MiBまでです。");
  let ticket, offset=0;
  for (let at=0; at<text.length;) {
    if (!current()) return;
    let end=Math.min(at+1024*1024,text.length);
    if (end<text.length && /[\ud800-\udbff]/.test(text[end-1])) end--;
    const part=text.slice(at,end);
    const result=await rpc.call("chat.prepareAttachment",{...origin,text:part,total,ticket,offset});
    if (!current()) return;
    offset+=bytes(part);
    if (offset===total && typeof result?.path==="string" && result.path) return result;
    if (!result?.ticket || ticket && ticket!==result.ticket || result.offset!==offset)
      throw Error("貼り付けの受付位置を確認できません。");
    ticket=result.ticket;
    progress(Math.floor(offset*100/total));
    at=end;
  }
  throw Error("貼り付けたテキストの保存先を確認できません。");
}
