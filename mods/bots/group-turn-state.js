import { ReadRequest } from "./rpc.js";

export function groupTurnScope(v) {
  const room = v.room;
  return room && v.data.root && JSON.stringify([
    v.host.key, v.data.environmentId, v.data.root, room.main || room.id, room.id,
  ]);
}

export class GroupTurnDetails {
  constructor() {
    this.open = new Map();
  }
  key(scope, row) {
    return JSON.stringify([scope, row.turnId, row.id]);
  }
  get(scope, row) {
    const entry = this.open.get(this.key(scope, row));
    return entry?.collapsed ? undefined : entry;
  }
  cancel(key, entry) {
    entry.read?.cancel();
    this.open.delete(key);
  }
  cancelPending() {
    for (const [key, entry] of this.open)
      if (entry.read) this.cancel(key, entry);
  }
  async toggle(scope, row, fetch, current, changed, onError) {
    if (!current()) return;
    const key = this.key(scope, row);
    const prior = this.open.get(key);
    if (prior) {
      if (prior.read) this.cancel(key, prior);
      else prior.collapsed = !prior.collapsed;
      changed();
      return;
    }
    if (!scope || !row.turnId || !row.expandable) return;
    const entry = { read: new ReadRequest() };
    this.open.set(key, entry);
    if (this.open.size > 32) {
      const [oldest, value] = this.open.entries().next().value;
      this.cancel(oldest, value);
    }
    changed();
    const applies = () => this.open.get(key) === entry && current();
    try {
      const response = await fetch(entry.read);
      if (!applies()) return;
      const item = response?.items?.find((item) => item.itemId === "message-" + row.id &&
        item.turnScope?.kind === "turn" && item.turnScope.turnItemId === row.turnId &&
        item.body?.kind === "message" && item.body.role === "assistant");
      const body = item?.body?.blocks?.find((block) => block.type === "text")?.text;
      if (typeof body !== "string") throw Error("この返信の詳細を取得できませんでした");
      entry.body = body;
    } catch (error) {
      if (applies()) onError(error);
    } finally {
      if (this.open.get(key) === entry) {
        entry.read = null;
        if (entry.body === undefined) this.open.delete(key);
        if (current()) changed();
      }
    }
  }
}

export class GroupAnswers {
  constructor() {
    this.pending = new Map();
  }
  key(scope, approval) {
    return JSON.stringify([scope, approval.chat]);
  }
  holds(scope, approval) {
    const current = this.pending.get(this.key(scope, approval));
    return current?.id === approval.id && current.message === approval.message;
  }
  begin(scope, approval) {
    const answer = { scope, chat: approval.chat, id: approval.id, message: approval.message };
    this.pending.set(this.key(scope, approval), answer);
    return answer;
  }
  settle(answer, result) {
    const key = this.key(answer.scope, answer);
    if (this.pending.get(key) !== answer) return null;
    const turn = result?.groupAnswer;
    if (turn?.chat === answer.chat && turn.message === answer.message &&
        result.approvalId === answer.id && !!turn.operationId) return true;
    this.pending.delete(key);
    return false;
  }
  prune(scope, approvals) {
    for (const [key, entry] of this.pending)
      if (entry.scope === scope && !approvals.some((a) => a.chat === entry.chat &&
          a.id === entry.id && a.message === entry.message)) this.pending.delete(key);
  }
}

// Native prompts precede public questions when both are open in one seat.
export function groupPromptChoice(data, room, selected, linked) {
  const candidates=[...(data.approvals || []), ...(data.groupQuestions || [])];
  const seats=data.chats.filter(c=>!c.closed && c.room===room.id).sort((a,b)=>a.seat-b.seat);
  const waiting=seats.map(c=>candidates.find(a=>a.chat===c.id)).filter(Boolean);
  const current=waiting.find(a=>a.chat===selected) || waiting.find(a=>a.chat===linked)
    || waiting.find(a=>!a.asyncQuestion) || waiting[0];
  return {waiting,current};
}
