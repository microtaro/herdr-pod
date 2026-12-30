export function consultationBots(data) {
  if (data.features?.bots === false) return [];
  return data.bots.filter((bot) => !bot.paused && !bot.archived);
}

// Only explicit owner input is allowed into either action. Keep these shapes
// separate from the received envelope and the private bot transcript.
export function localQuestion(contact, mail, bot, prompt) {
  if (!contact?.enabled || mail.contact !== contact.id || !mail.incoming || mail.chat || mail.recipient)
    throw Error("未依頼の受信メッセージを開き直してください。");
  if (!bot || bot.paused || bot.archived) throw Error("実行できるボットを選んでください。");
  if (!prompt.trim()) throw Error("自分のボットへの指示を入力してください。");
  return { contact: contact.id, id: mail.id, bot: bot.id, prompt };
}

function checkTarget(contact, target) {
  if (
    !target?.id ||
    !target.name ||
    !contact.targets?.some((b) => b.id === target.id && b.name === target.name)
  )
    throw Error("宛先が変わりました。送り先を選び直してください。");
}

export function reviewMessage(contact, mail, body, target) {
  if (!contact?.enabled) throw Error("接続が解除されています。");
  if (mail && (!mail.incoming || mail.contact !== contact.id)) throw Error("返信先が違います。");
  if (!body.trim()) throw Error("送信する本文を入力してください。");
  if (encodeURIComponent(body).replace(/%../g, "_").length > 8192)
    throw Error("本文は UTF-8 で 8192 バイトまでです。");
  const params = { contact: contact.id, reply: mail?.id || "", body };
  if (mail?.decision === "pending") throw Error("先に依頼を確認してください。");
  if (target) {
    if (mail) throw Error("返信は本人宛てです。");
    checkTarget(contact, target);
    params.recipient = target.id;
    params.recipientName = target.name;
  }
  return {
    name: contact.name,
    key: contact.public,
    params,
  };
}

export function confirmedMessage(review, contact) {
  if (
    !contact?.enabled ||
    review.params.contact !== contact.id ||
    review.key !== contact.public ||
    review.name !== contact.name
  )
    throw Error("相手の登録が変わりました。送信先を確認してください。");
  const { recipient, recipientName } = review.params;
  if (recipient || recipientName) checkTarget(contact, { id: recipient, name: recipientName });
  return review.params;
}

function peerReview(peer) {
  if (!peer?.enabled) throw Error("接続が解除されています。");
  return { name: peer.name, key: peer.public };
}

export function shareChange(peer, bot, enabled) {
  const review = peerReview(peer);
  const existing = peer.shares?.find((item) => item.bot === bot.id);
  if (enabled ? existing || !bot.available : !existing) throw Error("共有の状態を確認してください。");
  return { contact: peer.id, review, bot: bot.id, name: bot.name, enabled, recipient: existing?.recipient };
}

export function addressedBot(peer, mail, bots) {
  const share = peer.shares?.find((item) => item.recipient === mail.recipient);
  return share && bots?.find((b) => b.id === share.bot);
}

// Bind the action to the exact card being reviewed, even if the inbox updates.
export function decisionParams(peer, mail, bot, accept) {
  const review = peerReview(peer);
  if (
    mail.contact !== peer.id ||
    !mail.incoming ||
    !mail.recipient ||
    mail.decision !== "pending" ||
    mail.state !== "unread" ||
    mail.chat
  )
    throw Error("確認待ちの依頼を開き直してください。");
  const params = {
    contact: peer.id,
    review,
    id: mail.id,
    recipient: mail.recipient,
    body: mail.body,
    confirmed: true,
  };
  if (accept) {
    if (!bot?.available || !addressedBot(peer, mail, [bot]))
      throw Error("現在はこのボットに依頼できません。");
    params.bot = bot.id;
    params.name = bot.name;
  }
  return params;
}

export function partnerCode(input) {
  const found = /^pod-lan1\.([A-Za-z0-9_-]{43})@([0-9.:]*)$/.exec(input.trim());
  if (!found) throw Error("相手の公開コードを貼り付けてください。");
  return { key: found[1], address: found[2] };
}
