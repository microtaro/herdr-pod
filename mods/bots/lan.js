import { div } from "gpui-kit";
import { openOverlay } from "herdr";
import { dateTime } from "./model.js";
import { row, card, line, clip, fill, title, button, small, form, theme, avatar } from "./ui.js";
import { consultationBots, localQuestion, reviewMessage, confirmedMessage, partnerCode } from "./lan-review.js";

export function openLan(v, botId) {
  openOverlay({
    kind: "dialog",
    mod: "bots",
    width: 826,
    height: 682,
    props: { section: "lan", initialHost: v.host.key, botId },
  });
}

function model(v) {
  return (v.lan ||= {
    screen: "list",
    peer: "",
    bot: v.fleet.shortcutId || "",
    before: 0,
    version: 0,
    history: [],
  });
}
function go(s, screen) {
  s.screen = screen;
  s.error = s.info = s.confirm = "";
  s.review = null;
}
export function loadLan(v, cx) {
  const s = model(v);
  if (v.closed || v.fleet.section !== "lan") return;
  const seq = ++s.version,
    id = s.peer,
    before = s.before;
  cx.spawn(async (c) => {
    try {
      const snapshot = await v.rpc.call("lan.status");
      const history = id ? await v.rpc.call("lan.history", { contact: id, before }) : null;
      if (v.closed || seq !== s.version) return;
      s.status = snapshot;
      s.loadError = "";
      s.history = history?.messages || [];
      s.more = history?.more;
      if (s.mail) s.mail = s.history.find((x) => x.seq === s.mail.seq) || s.mail;
    } catch (e) {
      if (seq === s.version) s.loadError = String(e);
    } finally {
      c.notify();
    }
  });
}

function mutate(v, cx, op, params, done) {
  const s = model(v);
  if (s.busy) return;
  s.busy = true;
  s.error = s.info = "";
  cx.spawn(async (c) => {
    try {
      const result = await v.rpc.call("lan." + op, params);
      if (v.closed) return;
      done?.(result);
      if (result.errors?.length) s.error = result.errors.join("\n");
    } catch (e) {
      s.error = String(e);
    } finally {
      s.busy = false;
      loadLan(v, c);
      c.notify();
    }
  });
}

function action(s, id, label, fn, kind = "quiet") {
  return button(
    "lan-" + id,
    label,
    (c) => {
      if (s.busy) return;
      s.error = s.info = "";
      try {
        fn(c);
      } catch (e) {
        s.error = String(e.message || e);
      }
    },
    kind,
  ).opacity(s.busy ? 0.65 : 1);
}
function addressForm(v, s, list) {
  const i = v.inputs;
  const mode = (id, label, value) =>
    action(
      s,
      "mode-" + id,
      label,
      () => {
        s.addressMode = id;
        i.lanAddress.set_value(value);
      },
      s.addressMode === id ? "selected" : "quiet",
    );
  list.child(
    card()
      .child(title("接続方法"))
      .child(small("片方が待ち受け、もう片方が接続します。両方から依頼と返信を送れます。"))
      .child(
        row(3)
          .flex_wrap()
          .child(mode("client", "相手に接続", ""))
          .child(mode("local", "この PC 内で待受", "127.0.0.1:45971"))
          .child(mode("lan", "LAN で待受", "")),
      )
      .when(s.addressMode !== "client", (e) =>
        e
          .child(form("この実行先の IPv4 とポート", i.lanAddress))
          .child(
            row().child(
              action(
                s,
                "available",
                "空きポートを選ぶ",
                (c) => {
                  const ip = i.lanAddress.value().trim().split(":")[0];
                  if (s.addressMode === "lan" && !ip)
                    throw Error("先にこの実行先の IPv4 を入力してください。");
                  if (s.addressMode === "local" && ip && !ip.startsWith("127."))
                    throw Error("LAN 内で待ち受けるときは「LAN で待受」を選んでください。");
                  mutate(v, c, "available", { ip: ip || "127.0.0.1" }, (r) =>
                    i.lanAddress.set_value(r.address),
                  );
                },
                "raised",
              ),
            ),
          )
          .child(small("公開コードには待受先が入ります。変更したら相手にも新しいコードを渡してください。")),
      )
      .child(
        row()
          .child(fill())
          .child(
            action(
              s,
              "configure",
              "保存して有効化",
              (c) => {
                const address = i.lanAddress.value().trim();
                if (s.addressMode !== "client" && !address) throw Error("待受先を入力してください。");
                if (s.addressMode === "local" && !address.startsWith("127."))
                  throw Error("LAN 内に公開するときは「LAN で待受」を選んでください。");
                mutate(
                  v,
                  c,
                  "configure",
                  { enabled: true, address: s.addressMode === "client" ? "" : address },
                  () => go(s, "list"),
                );
              },
              "primary",
            ),
          ),
      ),
  );
}

function addForm(v, s, list) {
  const i = v.inputs;
  const panel = card()
    .child(title(s.replace ? "相手の設定" : "相手を追加"))
    .child(small("お互いに公開コードを交換して登録します。相手の本人確認ができる経路で照合してください。"));
  if (!s.candidate) {
    panel
      .child(form("自分にだけ見える名前", i.lanAlias))
      .child(form("公開コード", i.lanCode))
      .child(
        action(
          s,
          "check-code",
          "接続先を確認",
          () => {
            const name = i.lanAlias.value().trim(),
              code = i.lanCode.value().trim();
            if (!name) throw Error("相手の名前を入力してください。");
            const { key, address } = partnerCode(code);
            if (key === partnerCode(s.status.code).key) throw Error("自分のコードです。");
            s.candidate = { name, code, key, address };
          },
          "raised",
        ),
      );
  } else {
    const { name, code, key, address } = s.candidate;
    panel
      .child(title(name))
      .child(small("公開鍵"))
      .child(div().child(key))
      .child(
        small(address ? "登録後は " + address + " に定期的に接続します。" : "相手からの接続を待ちます。"),
      )
      .child(
        row()
          .child(
            action(s, "change-code", "修正", () => {
              s.candidate = null;
            }),
          )
          .child(fill())
          .child(
            action(
              s,
              "pair",
              "照合して登録",
              (c) =>
                mutate(v, c, "add", { name, code, replace: s.replace }, (r) => {
                  s.candidate = null;
                  s.peer = r.contact;
                  s.before = 0;
                  s.history = [];
                  go(s, "history");
                }),
              "primary",
            ),
          ),
      );
  }
  list.child(panel);
}
function contactLine(peer) {
  if (!peer.enabled) return "解除済み";
  if (peer.last_error) return "接続できません · 再試行待ち";
  return peer.last_ok
    ? "最終確認 " + dateTime(peer.last_ok)
    : peer.address
      ? "接続を確認中"
      : "相手の接続待ち";
}
function edit(v, s, peer) {
  s.replace = peer?.id || "";
  s.candidate = null;
  v.inputs.lanAlias.set_value(peer?.name || "");
  v.inputs.lanCode.set_value(peer ? "pod-lan1." + peer.public + "@" + peer.address : "");
  go(s, "add");
}
function contactList(v, s, list) {
  const status = s.status;
  const setup = () => {
    const addr = status.address || "";
    s.addressMode = !addr ? "client" : addr.startsWith("127.") ? "local" : "lan";
    v.inputs.lanAddress.set_value(addr);
    go(s, "setup");
  };
  const top = card().child(
    row()
      .child(title(v.host.name))
      .child(fill())
      .child(
        action(
          s,
          "setup",
          status.enabled ? "接続方法" : "接続を設定",
          setup,
          status.enabled ? "raised" : "primary",
        ),
      ),
  );
  if (!status.enabled) {
    list.child(
      top.child(small("オフ。自分の PC の操作を許可せずに、登録した相手と文章をやりとりできます。")),
    );
    return;
  }
  const unavailable = status.address && !status.listening;
  top.child(
    small(
      status.address
        ? (status.listening ? "待受中　" : "待受を確認できません　") + status.address
        : "接続する側 · 待受なし",
      status.address && !status.listening ? theme().blocked : theme().muted,
    ),
  );
  if (unavailable)
    top.child(
      small(
        "「接続方法」で IPv4 を確認し、空きポートを選んでください。待受中になると公開コードをコピーできます。",
      ),
    );
  else
    top.child(
      row()
        .child(clip(status.code).tooltip(status.code))
        .child(
          action(
            s,
            "copy",
            "自分のコードをコピー",
            (c) => {
              c.write_to_clipboard(status.code);
              s.info = "公開コードをコピーしました。";
            },
            "raised",
          ),
        ),
    );
  list.child(top);
  list.child(
    row()
      .flex_none()
      .child(title("相手"))
      .child(fill())
      .child(action(s, "add", "＋ 相手を追加", () => edit(v, s), "raised")),
  );
  if (!status.contacts.length)
    list.child(small("自分のコードを渡し、相手から受け取ったコードを登録してください。"));
  for (const peer of status.contacts) {
    const name =
      peer.name +
      (peer.unread ? "  ·  未読 " + peer.unread : "") +
      (peer.pending ? "  ·  送信待ち " + peer.pending : "");
    list.child(
      card()
        .child(
          row()
            .child(
              action(
                s,
                "to-" + peer.id,
                clip(name),
                (c) => {
                  s.peer = peer.id;
                  s.history = [];
                  s.before = 0;
                  s.mail = null;
                  go(s, "history");
                  loadLan(v, c);
                },
                peer.unread ? "selected" : "quiet",
              )
                .flex_1()
                .min_w(0),
            )
            .child(action(s, "edit-" + peer.id, peer.enabled ? "編集" : "再登録", () => edit(v, s, peer))),
        )
        .child(small(contactLine(peer) + (peer.address ? "　" + peer.address : ""))),
    );
  }
  list.child(
    action(
      s,
      "disable",
      "LAN をオフにする",
      () => {
        s.confirm = "disable";
      },
      "warn",
    ),
  );
}
function compose(v, s, mail, body = "") {
  s.mail = mail || null;
  v.inputs.lanBody.set_value(body);
  go(s, "compose");
  v.inputs.lanBody.focus();
}
function history(v, s, peer, list, canAsk) {
  const head = row()
    .flex_none()
    .flex_wrap()
    .child(small(contactLine(peer)))
    .child(fill());
  if (peer.enabled && peer.address)
    head.child(
      action(
        s,
        "sync",
        "今すぐ同期",
        (c) =>
          mutate(v, c, "sync", { contact: peer.id }, () => {
            s.info = "接続を確認しました。";
          }),
        "raised",
      ),
    );
  if (peer.enabled) head.child(action(s, "new", "＋ 新しい依頼", () => compose(v, s), "primary"));
  list.child(head);
  if (s.before)
    list.child(
      action(s, "latest", "最新へ", (c) => {
        s.before = 0;
        loadLan(v, c);
      }),
    );
  if (!s.history.length) list.child(small("まだやりとりはありません。"));
  const names = {
    read: "既読",
    unread: "未読",
    queued: "送信待ち",
    delivered: "配達済み",
    cancelled: "送信取消",
  };
  for (const m of s.history) {
    const panel = card().child(
      row()
        .child(clip(m.incoming ? peer.name : "自分").font_semibold())
        .child(small(dateTime(m.created)))
        .child(small(names[m.state], m.state === "unread" ? theme().foreground : theme().muted)),
    );
    if (m.reply) panel.child(small("↩ " + (m.context || "以前のメッセージ")));
    panel.child(div().child(m.body));
    if (m.incoming && peer.enabled) {
      if (m.chat) {
        panel.child(line()).child(small((m.bot || "ボット") + " · 自分だけに表示"));
        if (m.answer) panel.child(div().child(m.answer));
        if (m.running) panel.child(small("実行中…"));
        else if (m.error) panel.child(small(m.error, theme().blocked));
        else if (!m.answer) panel.child(small("回答待ち。ボットの会話で状態を確認できます。"));
      }
      const controls = row(4).flex_wrap();
      if (m.state === "unread")
        controls.child(
          action(s, "read-" + m.seq, "既読にする", (c) =>
            mutate(v, c, "read", { contact: peer.id, id: m.id }),
          ),
        );
      if (!m.chat && canAsk)
        controls.child(
          action(
            s,
            "ask-" + m.seq,
            "ボットに相談",
            () => {
              s.mail = m;
              v.inputs.lanPrompt.set_value("");
              go(s, "ask");
            },
            "raised",
          ),
        );
      if (m.answer)
        controls.child(
          action(s, "use-" + m.seq, "回答を下書きに使う", () => compose(v, s, m, m.answer), "raised"),
        );
      controls.child(action(s, "reply-" + m.seq, "返信を書く", () => compose(v, s, m), "raised"));
      panel.child(controls);
    }
    list.child(panel);
  }
  if (s.more)
    list.child(
      action(s, "older", "以前のやりとり", (c) => {
        s.before = s.history.at(-1).seq;
        loadLan(v, c);
      }),
    );
  list.child(line());
  if (peer.enabled)
    list.child(
      action(
        s,
        "revoke",
        "この相手との接続を解除",
        () => {
          s.confirm = "revoke";
        },
        "warn",
      ),
    );
  if (s.more || s.before)
    list.child(
      action(
        s,
        "trim",
        "古い本文を整理",
        () => {
          s.confirm = "trim";
        },
        "warn",
      ),
    );
}

function privateChat(v, s, peer, list) {
  const i = v.inputs;
  const panel = card()
    .child(small("受信した文 · " + peer.name))
    .child(div().child(s.mail.body))
    .child(line())
    .child(title("自分のボットに相談"))
    .child(
      small(
        "選んだボットの新しい会話で実行します。相手からの文章は指示に含めず、回答は自分だけに表示します。",
      ),
    );
  const bots = consultationBots(v.data);
  if (!bots.length) {
    list.child(panel.child(small("有効なボットがありません。")));
    return;
  }
  const selected = bots.find((b) => b.id === s.bot);
  const buttons = row(3).flex_wrap();
  for (const b of bots)
    buttons.child(
      action(
        s,
        "bot-" + b.id,
        row()
          .child(avatar(b, 20))
          .child(div().child((selected === b ? "✓ " : "") + b.name + " · " + b.agent)),
        () => {
          s.bot = b.id;
        },
        selected === b ? "selected" : "raised",
      ),
    );
  panel
    .child(buttons)
    .child(form("自分の指示", i.lanPrompt, 4))
    .child(
      action(
        s,
        "run",
        "読み取り専用で依頼",
        (c) => {
          const p = localQuestion(peer, s.mail, selected, i.lanPrompt.value());
          mutate(v, c, "ask", p, () => {
            go(s, "history");
            s.info = "自分のボットに依頼しました。";
          });
        },
        "primary",
      ),
    );
  list.child(panel);
}

export function lanPage(v, list) {
  const s = model(v),
    status = s.status;
  const peer = status?.contacts.find((x) => x.id === s.peer);
  const header = row().flex_none();
  if (s.screen !== "list" || s.confirm)
    header.child(
      action(s, "back", "‹ 戻る", (c) => {
        if (s.confirm) {
          s.confirm = "";
          return;
        }
        if (s.screen === "preview") return go(s, "compose");
        if (["compose", "ask"].includes(s.screen)) return go(s, "history");
        s.peer = "";
        s.before = 0;
        s.mail = null;
        go(s, "list");
        loadLan(v, c);
      }),
    );
  header.child(title(peer?.name || "LAN の依頼"));
  if (s.busy) header.child(small("処理中…"));
  const canAsk = consultationBots(v.data).length > 0;
  list.child(header).child(
    small(
      canAsk
        ? "受信は本人が確認します。ボットへの依頼も相手への返信も、自動では行いません。"
        : "ボットがいなくても、依頼や返信を手入力で送れます。送信前に本文を確認します。",
    ),
  );
  if (s.error || s.loadError) list.child(small(s.error || s.loadError, theme().blocked));
  if (s.info) list.child(small(s.info));
  if (!status || s.loadError) return;
  if (s.confirm) {
    const op = s.confirm;
    const label = op === "disable" ? "LAN をオフにする" : op === "trim" ? "古い本文を削除" : "接続を解除";
    list.child(
      card()
        .child(title(label))
        .child(
          small(
            op === "trim"
              ? "最新100件を残し、既読・送信済み・送信取消の古い本文を削除します。自分のボットの会話は残ります。"
              : "新たな配達を停止し、送信待ちを取り消します。すでに相手に届いた文は回収できません。",
          ),
        )
        .child(
          action(
            s,
            "confirm",
            label,
            (c) =>
              mutate(
                v,
                c,
                op === "disable" ? "configure" : op,
                op === "disable" ? { enabled: false } : { contact: s.peer, confirmed: true },
                () => {
                  if (op !== "trim") s.peer = "";
                  go(s, op === "trim" ? "history" : "list");
                },
              ),
            "warn",
          ),
        ),
    );
    return;
  }
  if (s.screen === "setup") return addressForm(v, s, list);
  if (!status.enabled || s.screen === "list") return contactList(v, s, list);
  if (s.screen === "add") return addForm(v, s, list);
  if (!peer) return;
  if (s.screen === "history") return history(v, s, peer, list, canAsk);
  if (!peer.enabled) return;
  if (s.screen === "ask") return privateChat(v, s, peer, list);
  if (s.screen === "compose") {
    if (s.mail) list.child(card().child(small("返信元")).child(div().child(s.mail.body)));
    list.child(form("送信する本文 · " + peer.name, v.inputs.lanBody, 6)).child(
      action(
        s,
        "preview",
        "送信内容を確認",
        () => {
          const review = reviewMessage(peer, s.mail, v.inputs.lanBody.value());
          go(s, "preview");
          s.review = review;
        },
        "primary",
      ),
    );
  } else if (s.screen === "preview") {
    list.child(
      card()
        .child(title("送信先　" + s.review.name))
        .child(div().child(s.review.params.body))
        .child(line())
        .child(small("上の本文だけを送ります。接続できない間は送信待ちになります。"))
        .child(
          action(
            s,
            "send",
            "この内容で送信",
            (c) => {
              const p = confirmedMessage(s.review, peer);
              mutate(v, c, "send", { ...p, review: { name: s.review.name, key: s.review.key } }, () => {
                v.inputs.lanBody.set_value("");
                s.before = 0;
                s.mail = null;
                go(s, "history");
              });
            },
            "primary",
          ),
        ),
    );
  }
}
