// GPUI's socket API returns raw byte chunks. A frame boundary can split a
// UTF-8 character; decode only once the entire line has arrived.
const limit = 8 * 1024 * 1024;

// Wake the existing reconnect loop. Never launch a second transport or replay pending calls.
export async function retryDelay(runtime, cx, delay) {
  try {
    await Promise.race([cx.sleep(delay), new Promise((wake) => (runtime.retry = wake))]);
  } finally {
    runtime.retry = null;
  }
}

export class Lines {
  constructor(socket) {
    this.socket = socket;
    this.rest = "";
  }
  async read() {
    let data = this.rest;
    this.rest = "";
    let offset = 0;
    for (;;) {
      const end = data.indexOf("\n", offset);
      if ((end < 0 ? data.length : end) > limit) throw Error("応答が8 MiBを超えました。");
      if (end >= 0) {
        this.rest = data.slice(end + 1);
        return decodeURIComponent(escape(data.slice(0, end)));
      }
      offset = data.length;
      const bytes = await this.socket.read();
      if (!bytes?.length) throw Error("Bots への接続が閉じました。");
      for (let i = 0; i < bytes.length; i += 4096)
        data += String.fromCharCode(...bytes.subarray(i, i + 4096));
    }
  }
}

export class ReadRequest {
  cancel() {
    this.cancelled = true;
    this.detach?.();
    this.detach = null;
  }
}

// Serialize writes, not requests. Responses, including cancellations, can
// arrive in any order. A failed mutation is never replayed on reconnect.
class Session {
  constructor(socket) {
    this.socket = socket;
    this.pending = new Map();
    this.subscriptions = new Map();
    this.writing = Promise.resolve();
    this.id = 0;
  }
  write(text, stillNeeded) {
    // GPUI accepts at most 1 MiB per write. Don't cut a surrogate pair.
    this.writing = this.writing.then(async () => {
      if (stillNeeded && !stillNeeded()) return;
      for (let i = 0; i < text.length; ) {
        if (this.closed) throw Error("Bots への接続が閉じました。");
        let end = Math.min(i + 131072, text.length);
        if (end < text.length && /[\uD800-\uDBFF]/.test(text[end - 1])) end--;
        await this.socket.write(text.slice(i, end));
        i = end;
      }
    });
    return this.writing;
  }
  call(method, params, update, read) {
    if (read?.cancelled) return null;
    if (this.closed) throw Error("再接続を待ってから操作してください。");
    const id = ++this.id;
    const data = JSON.stringify({ id, method, params, stream: update ? true : undefined }) + "\n";
    if (data.length > limit || (data.length > limit / 3 && unescape(encodeURIComponent(data)).length > limit))
      throw Error("依頼が8 MiBを超えました。");
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject, update, read });
      if (read) read.detach = () => {
        this.pending.delete(id);
        resolve(null);
      };
      this.write(data, read && (() => {
        if (read.cancelled) return false;
        read.beforeWrite?.();
        return true;
      })).catch(() => this.close());
    });
  }
  answer(frame) {
    const sub = this.subscriptions.get(frame.id);
    if (sub) {
      if (!frame.error && frame.subscriptionId !== sub.id) return;
      if (frame.ended || frame.error) this.subscriptions.delete(frame.id);
      sub.update(frame);
      return;
    }
    const task = this.pending.get(frame.id);
    if (!task) return;
    this.pending.delete(frame.id);
    if (task.read) task.read.detach = null;
    if (frame.error) task.reject(Object.assign(Error(frame.error), { code: frame.errorCode }));
    else {
      if (task.update && frame.result?.subscriptionId && !frame.result.ended)
        this.subscriptions.set(frame.id, { id: frame.result.subscriptionId, update: task.update });
      task.resolve(frame.result);
    }
  }
  close() {
    if (this.closed) return;
    this.closed = true;
    for (const p of this.pending.values()) {
      if (p.read) p.read.detach = null;
      p.reject(Object.assign(Error("応答を受け取る前に接続が切れました。再送前に履歴を確認してください。"),
        { code: "remote_runtime_unavailable" }));
    }
    this.pending.clear();
    this.subscriptions.clear();
    this.socket.close();
  }
}

export class Runtime {
  constructor(launch, connect) {
    this.launch = launch;
    this.connect = connect;
    this.waiting = [];
  }
  subscribe(method, params, update) {
    return this.call(method, params, update);
  }
  async call(method, params = {}, update, read) {
    if (read?.cancelled) return null;
    if (this.stopped) throw Error("Bots を終了しました。");
    if (!this.session && this.reconnecting) throw Object.assign(Error("再接続を待ってから操作してください。"),
      { code: "remote_runtime_unavailable", requestSent: false });
    const session = this.session || await new Promise((resolve, reject) => this.waiting.push({ resolve, reject }));
    return session.call(method, params, update, read);
  }
  close() {
    this.stopped = true;
    this.retry?.();
    this.session?.close();
    for (const p of this.waiting.splice(0)) p.reject(Error("Bots を終了しました。"));
  }
  async run(cx, changed, failed) {
    let delay = 500;
    while (!this.stopped) {
      let socket;
      try {
        const info = await this.launch();
        // WSL's localhost forwarding can appear a little after bind().
        for (let i = 0; !this.stopped; i++) {
          try {
            socket = await this.connect("127.0.0.1", info.port);
            break;
          } catch (e) {
            if (i === 4) throw e;
            await cx.sleep(100 * (i + 1));
          }
        }
        if (this.stopped) return;
        const reader = new Lines(socket);
        if (await reader.read() !== info.identity) throw Error("Bots の接続先を確認できません。");
        await socket.write(info.token + "\n");
        const hello = JSON.parse(await reader.read());
        if (!hello.ready || hello.pid !== info.pid) throw Error("Bots の接続に失敗しました。");
        if (this.stopped) return;
        this.pid = hello.pid;
        this.session = new Session(socket);
        delay = 500;
        for (const p of this.waiting.splice(0)) p.resolve(this.session);
        if (this.reconnecting) {
          this.reconnecting = false;
          changed(null);
        }
        while (!this.stopped) {
          const frame = JSON.parse(await reader.read());
          if (frame.event === "ping") await this.session.write("pong\n");
          if (frame.event && frame.event !== "subscription") changed(frame.revision, frame.rooms);
          else this.session.answer(frame);
        }
      } catch (error) {
        if (!this.stopped) {
          for (const p of this.waiting.splice(0)) p.reject(error);
          this.reconnecting = true;
          failed(error);
        }
      } finally {
        if (this.session) this.session.close();
        else socket?.close();
        this.session = null;
      }
      if (!this.stopped) await retryDelay(this, cx, delay);
      delay = Math.min(delay * 2, 15000);
    }
  }
}

// The worker panel belongs to one parent chat. Closing it while a subscribe
// request is in flight must also release the server's eventual subscription.
export class WorkerSubscriptions {
  constructor(runtime, parent, notify, failed, origin = {}) {
    this.origin = origin;
    this.session = runtime.session;
    this.parent = parent;
    this.runtime = runtime;
    this.notify = notify;
    this.failed = failed;
    this.ids = [];
    this.pending = new Set();
  }
  async start() {
    await Promise.all(["workerDock", "workerApprovals"].map((channel) => this.listen(channel)));
  }
  async listen(channel) {
    const dock = channel === "workerDock";
    let pushed = false;
    let revision = 0;
    const apply = (frame) => {
      if (this.closed || this.disconnected) return;
      const serial = ++revision;
      if (frame.ended) {
        this.disconnected = true;
        this.notify();
        return;
      }
      if (frame.error) {
        this.disconnected = true;
        this.failed(Error(frame.error));
        return;
      }
      if (!frame.frames?.length) return;
      if (dock) {
        const view = frame.frames[0];
        const current = () => serial === revision && !this.closed && !this.disconnected &&
          (!this.session || this.session === this.runtime.session);
        if (!current()) return;
        if (view.identities?.length > 50 && view.dispatches?.length < view.identities.length) {
          this.loading = true;
          return this.pages(view, current).then((snapshot) => {
            if (!current() || !snapshot) return;
            this.latest = snapshot;
            this.offset = (snapshot.hostNow || Date.now()) - Date.now();
            this.loading = false;
            this.notify();
          }).catch((error) => {
            if (current()) {
              this.disconnected = true;
              this.failed(error);
            }
          });
        }
        this.loading = false;
        this.latest = view;
        this.offset = (view.hostNow || Date.now()) - Date.now();
      } else {
        const list = frame.frames;
        if (list[0].type !== "begin" || list[list.length - 1].type !== "complete") return;
        const pending = new Set();
        for (const { entry } of list) {
          const approval = entry?.approval;
          if (approval?.state === "open") pending.add(approval.worker.dispatchId);
        }
        this.pending = pending;
      }
      this.notify();
    };
    try {
      const initial = await this.runtime.subscribe("orchestration." + channel + "Subscribe",
        { ...this.origin, chat: this.parent, ...(dock ? { currentOnly: true } : {}) },
        (frame) => { pushed = true; apply(frame); });
      if (this.closed) return this.release(initial.subscriptionId);
      this.session ||= this.runtime.session;
      if (this.session !== this.runtime.session) {
        this.disconnected = true;
        this.notify();
        return;
      }
      this.ids.push(initial.subscriptionId);
      if (!pushed) await apply(initial);
    } catch (error) {
      this.disconnected = true;
      if (!this.closed) this.failed(error);
    }
  }
  async pages(first, current) {
    const read = (extra) => this.runtime.call("orchestration.workerDockRead",
      { ...this.origin, party: this.parent, chat: this.parent, currentOnly: true, ...extra });
    let view = first;
    for (let attempt = 0; attempt < 3 && current(); attempt++) {
      const rows = new Map(view.dispatches.map((d) => [String(d.id), d]));
      const matches = (page) => !page.expired && page.revision === view.revision &&
        page.identities?.length === view.identities.length &&
        page.identities.every((item, i) => item.id === view.identities[i].id);
      let latest = view;
      for (const identity of view.identities) {
        if (rows.has(identity.dispatchId)) continue;
        const page = await read({ revision: view.revision, direction: "after", anchor: identity.id });
        if (!current()) return;
        if (!matches(page)) break;
        for (const d of page.dispatches) {
          if (d.parent !== this.parent) throw Error("Worker の起点が変わりました。");
          rows.set(String(d.id), d);
        }
        if (!rows.has(identity.dispatchId)) throw Error("Worker の続きが見つかりません。");
        latest = page;
      }
      if (view.identities.every((id) => rows.has(id.dispatchId)))
        return { ...view, hostNow: latest.hostNow, dispatches: view.identities.map((id) => rows.get(id.dispatchId)) };
      view = await read({});
    }
    if (current()) throw Error("Worker の一覧が変更されました。接続を再開してください。");
  }
  rows(existing) {
    if (!this.latest) return existing;
    const byId = new Map(existing.map((row) => [String(row.id), row]));
    for (const row of this.latest.dispatches) byId.set(String(row.id), row);
    return this.latest.identities.map((item) => byId.get(item.dispatchId)).filter((row) => row?.worker);
  }
  release(id) {
    if (!id || !this.runtime.session || this.session && this.session !== this.runtime.session) return;
    // The host uses one unsubscribe operation for both channels.
    this.runtime.call("orchestration.workerApprovalsUnsubscribe", { subscription: id }).catch(() => {});
  }
  close() {
    this.closed = true;
    for (const id of this.ids.splice(0)) this.release(id);
  }
}
