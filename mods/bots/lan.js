import { div } from "gpui-kit";
import { openOverlay } from "herdr";
import { dateTime } from "./model.js";
import { row, card, line, clip, fill, title, button, small, form, theme, avatar } from "./ui.js";
import {
  consultationBots,
  localQuestion,
  reviewMessage,
  confirmedMessage,
  partnerCode,
  addressedBot,
  decisionParams,
  shareChange,
} from "./lan-review.js";

export function openLan(v, botId, lanContact) {
  openOverlay({
    kind: "dialog",
    mod: "bots",
    width: 826,
    height: 682,
    props: { section: "lan", initialHost: v.host.key, botId, lanContact },
  });
}

function model(v) {
  return (v.lan ||= {
    screen: v.fleet.lanContact ? "history" : "list",
    peer: v.fleet.lanContact || "",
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
  for (const peer of [...status.contacts].sort((a, b) => Number(!!b.unread) - Number(!!a.unread))) {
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
  s.target = null;
  v.inputs.lanBody.set_value(body);
  go(s, "compose");
  v.inputs.lanBody.focus();
}
function shareList(s, peer, list) {
  list
    .child(title("ボットの共有"))
    .child(small(peer.name + " に、選んだボットの名前だけを表示します。依頼は毎回あなたが確認します。"));
  if (!peer.addressing) list.child(small("相手も指名対応版を使うと、次の接続時に共有が反映されます。"));
  const bots = [...(s.status.localBots || [])].sort(
    (a, b) => Number(b.id === s.bot) - Number(a.id === s.bot),
  );
  if (!bots.length) list.child(small("この実行先にボットがありません。"));
  for (const b of bots) {
    const shared = peer.shares?.some((item) => item.bot === b.id);
    if (b.archived && !shared) continue;
    const item = row(6)
      .child(clip(b.name).font_semibold())
      .child(small(b.agent))
      .child(small(shared ? "共有中" : "非公開"));
    if (!b.available) item.child(small("受付停止中"));
    if (shared || b.available)
      item.child(
        action(
          s,
          "share-" + b.id,
          shared ? "共有を解除" : "共有する",
          () => {
            s.change = shareChange(peer, b, !shared);
            go(s, "share-review");
          },
          shared ? "warn" : "raised",
        ),
      );
    list.child(card().child(item));
  }
}

function confirmShare(v, s, list) {
  const p = s.change;
  const label = p.enabled ? "この相手に共有" : "共有を解除";
  list.child(
    card()
      .child(title(p.name + "　→　" + p.review.name))
      .child(
        small(
          p.enabled
            ? "この相手だけが、このボットを指名できます。会話やファイルは共有されません。"
            : "この相手からの新しい指名と、確認待ちの依頼を取り消します。すでに許可した作業は続きます。",
        ),
      )
      .child(
        action(
          s,
          "save-share",
          label,
          (c) =>
            mutate(v, c, "share", p, () => {
              go(s, "share");
              s.info = p.enabled ? "次の接続で相手の宛先に表示されます。" : "共有を解除しました。";
            }),
          p.enabled ? "primary" : "warn",
        ),
      ),
  );
}

function targetList(s, peer, list) {
  const targets = peer.targets || [];
  const choices = row(4).flex_wrap();
  const option = (b) => {
    const selected = b ? s.target?.id === b.id && s.target?.name === b.name : !s.target;
    const name = b ? "Bot · " + b.name : "本人";
    choices.child(
      action(
        s,
        "target-" + (b?.id || "person"),
        (selected ? "✓ " : "") + name,
        () => {
          s.target = b && { id: b.id, name: b.name };
        },
        selected ? "selected" : "raised",
      ),
    );
  };
  option(null);
  for (const b of targets) option(b);
  list.child(title("宛先")).child(choices);
  if (s.target && !targets.some((t) => t.id === s.target.id && t.name === s.target.name))
    list.child(small("選んだ宛先は現在使えません。選び直してください。", theme().blocked));
  else if (!targets.length)
    list.child(
      small(
        peer.addressing
          ? "相手が共有中のボットはありません。"
          : "相手のボットはまだ確認できません。本人宛てに送れます。",
      ),
    );
  else if (s.target) list.child(small("相手が本文を確認して許可すると、指定したボットに届きます。"));
}

function reviewRequest(v, s, peer, list) {
  const m = s.mail;
  const b = addressedBot(peer, m, s.status.localBots);
  const box = card()
    .child(title(peer.name + "　→　" + m.recipient_name))
    .child(div().child(m.body))
    .child(line());
  if (m.decision !== "pending") {
    list.child(box.child(small("この依頼の確認は完了しています。")));
    return;
  }
  if (b?.available) {
    if (b.name !== m.recipient_name) box.child(small("このボットの現在の名前は " + b.name + " です。"));
    box.child(small("許可すると、上の本文を " + b.name + " の新しい会話で読み取り専用で実行します。"));
  } else {
    box.child(small("指定されたボットは現在使えません。", theme().blocked));
  }
  box.child(
    small("許可または見送りだけを相手に知らせます。回答は自分だけに表示され、返信は別に確認します。"),
  );
  const decide = (accept) =>
    action(
      s,
      accept ? "accept" : "decline",
      accept ? "今回だけ許可" : "見送る",
      (c) => {
        const p = decisionParams(peer, m, b, accept);
        mutate(v, c, accept ? "accept" : "decline", p, () => {
          go(s, "history");
          s.info = accept ? b.name + " に依頼しました。" : "今回は見送りました。";
        });
      },
      accept ? "primary" : "quiet",
    );
  const actions = row().child(fill()).child(decide(false));
  if (b?.available) actions.child(decide(true));
  list.child(box.child(actions));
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
  if (peer.enabled && s.status.localBots)
    head.child(action(s, "shares", "ボットの共有", () => go(s, "share"), "raised"));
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
    if (m.recipient) {
      const label = {
        pending: "確認待ち",
        accepted: "今回のみ許可",
        declined: "見送り",
        unavailable: "宛先無効",
      };
      const state = label[m.decision] || (m.state === "delivered" ? "相手の確認待ち" : "");
      panel.child(small("宛先　" + m.recipient_name + (state ? "　·　" + state : "")));
    }
    if (m.reply) panel.child(small("↩ " + (m.context || "以前のメッセージ")));
    panel.child(div().child(m.body));
    if (m.incoming && peer.enabled) {
      if (m.decision === "pending") {
        panel.child(
          action(
            s,
            "review-" + m.seq,
            "依頼を確認",
            () => {
              s.mail = m;
              go(s, "decision");
            },
            "primary",
          ),
        );
        list.child(panel);
        continue;
      }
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
      if (!m.chat && !m.recipient && canAsk)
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
        if (s.screen === "share-review") return go(s, "share");
        if (["compose", "ask", "share", "decision"].includes(s.screen)) return go(s, "history");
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
  list
    .child(header)
    .child(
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
              : "ボットの共有を解除し、確認待ちの指名と送信待ちを取り消します。すでに相手に届いた文は回収できません。",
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
  if (s.screen === "share") return shareList(s, peer, list);
  if (s.screen === "share-review") return confirmShare(v, s, list);
  if (s.screen === "decision") return reviewRequest(v, s, peer, list);
  if (s.screen === "ask") return privateChat(v, s, peer, list);
  if (s.screen === "compose") {
    if (s.mail) list.child(card().child(small("返信元")).child(div().child(s.mail.body)));
    else targetList(s, peer, list);
    list.child(form("送信する本文 · " + peer.name, v.inputs.lanBody, 6)).child(
      action(
        s,
        "preview",
        "送信内容を確認",
        () => {
          const review = reviewMessage(peer, s.mail, v.inputs.lanBody.value(), s.target);
          go(s, "preview");
          s.review = review;
        },
        "primary",
      ),
    );
  } else if (s.screen === "preview") {
    list.child(
      card()
        .child(
          title(
            "送信先　" +
              s.review.name +
              "　→　" +
              (s.review.params.recipientName ? "Bot · " + s.review.params.recipientName : "本人"),
          ),
        )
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
