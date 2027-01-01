// A profile write affects only the bot's home. A composer pick affects one chat.
// Keep both the outstanding writes and the last accepted choice until a read
// started after the acknowledgement supplies fresh rows for this binding.
function sameHost(v, choice, data) {
  return v.rpc===choice.rpc && v.rpc?.session===choice.session && v.host?.key===choice.host &&
    data?.environmentId===choice.environment && data?.root===choice.root;
}

export function queueForkChoice(v,owner,bot,chat,agent) {
  if (!agent || !bot || !v.data?.root || !v.data.environmentId) return;
  const choices=v.forkChoices ??= new Map();
  const waiting=choices.get(owner);
  if (waiting) {
    waiting.agents.add(agent);
    return;
  }
  const {root,environmentId:environment}=v.data, host=v.host?.key;
  choices.set(owner,{host,root,environment,rpc:v.rpc,session:v.rpc?.session,bot,chat,
    key:JSON.stringify([host,environment,root,bot,chat]),agents:new Set([agent])});
}

export function acceptForkChoice(v,owner,agent,revision) {
  const choice=v.forkChoices?.get(owner);
  if (!choice || !agent || choice.rpc!==v.rpc || choice.session!==v.rpc?.session) return;
  v.forkChoices.set(choice.key,{...choice,agents:new Set([agent]),after:v.seq ?? 0,revision});
}

export function refreshForkChoices(v,seq,update) {
  if (!v.forkChoices?.size || !Array.isArray(update.chats) || !Array.isArray(update.bots)) return;
  for (const [key,choice] of v.forkChoices) {
    if (choice.after==null || seq<=choice.after || !sameHost(v,choice,update)) continue;
    const bot=update.bots.find(b=>b.id===choice.bot);
    if (!bot || choice.revision!=null && !(bot.revision>=choice.revision)) continue;
    if (!update.chats.some(c=>c.bot===choice.bot && (choice.chat==null ? c.kind==="home" : c.id===choice.chat))) continue;
    v.forkChoices.delete(key);
  }
}

export function changingForkAgent(v) {
  if (!v.forkChoices?.size) return false;
  const chat=v.chat;
  for (const choice of v.forkChoices.values()) {
    if (!sameHost(v,choice,v.data) || chat?.bot!==choice.bot || chat.id!==v.cid ||
        (choice.chat==null ? chat.kind!=="home" : choice.chat!==chat.id)) continue;
    for (const agent of choice.agents) if (agent!==chat.agent) return true;
  }
  return false;
}
