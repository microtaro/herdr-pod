export function consultationBots(data) {
  if (data.features?.bots === false) return [];
  return data.bots.filter((bot) => !bot.paused && !bot.archived);
}

// Only explicit owner input is allowed into either action. Keep these shapes
// separate from the received envelope and the private bot transcript.
export function localQuestion(contact, mail, bot, prompt) {
  if (!contact?.enabled || mail.contact !== contact.id || !mail.incoming || mail.chat)
    throw Error("未依頼の受信メッセージを開き直してください。");
  if (!bot || bot.paused || bot.archived) throw Error("実行できるボットを選んでください。");
  if (!prompt.trim()) throw Error("自分のボットへの指示を入力してください。");
  return { contact: contact.id, id: mail.id, bot: bot.id, prompt };
}

export function reviewMessage(contact, mail, body) {
  if (!contact?.enabled) throw Error("接続が解除されています。");
  if (mail && (!mail.incoming || mail.contact !== contact.id)) throw Error("返信先が違います。");
  if (!body.trim()) throw Error("送信する本文を入力してください。");
  if (encodeURIComponent(body).replace(/%../g, "_").length > 8192)
    throw Error("本文は UTF-8 で 8192 バイトまでです。");
  return {
    name: contact.name,
    key: contact.public,
    params: { contact: contact.id, reply: mail?.id || "", body },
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
  return review.params;
}

export function partnerCode(input) {
  const found = /^pod-lan1\.([A-Za-z0-9_-]{43})@([0-9.:]*)$/.exec(input.trim());
  if (!found) throw Error("相手の公開コードを貼り付けてください。");
  return { key: found[1], address: found[2] };
}
