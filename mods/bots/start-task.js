import { groupMessageId } from "./model.js";
import { profileOrigin } from "./profile.js";

export function taskContact(row) {
  const p = row.panel;
  const key = JSON.stringify([row.host,row.environment,row.root,row.kind,row.id]);
  const picked = { key, kind:row.kind, host:row.host, id:row.id, name:row.name, revision:row.x.revision, agent:row.x.agent };
  const ready = row.writable && !!profileOrigin(p) && p.data.root === row.root &&
    p.data.environmentId === row.environment && p.host.key === row.host &&
    !row.x?.paused && !row.x?.archived && !row.x?.shareViewer && p.data.features?.bots !== false;
  return { key, picked, ready, row };
}

export function taskChoices(rows, picked, query) {
  const contacts = rows.map(taskContact).filter((r) => r.ready || r.key === picked?.key);
  const choice = contacts.find((r) => r.key === picked?.key);
  const top = contacts.slice(0,2);
  if (choice && !top.includes(choice)) top.push(choice);
  const q = query.trim().toLowerCase();
  const extra = contacts.filter((r) => !top.includes(r) &&
    (r.picked.name + " " + r.row.panel.host.name).toLowerCase().includes(q));
  return { choice, top, extra, searchable:contacts.length > top.length || !!q };
}

// Keep the same destination, thread and message id when a write loses its reply.
export async function submitTask(job) {
  const { contact, text, files, rpc } = job;
  const { row, picked } = contact;
  const panel = row.panel, group = picked.kind === "room";
  const origin = profileOrigin(panel);
  const current = () => panel.rpc === rpc && !panel.offline && !panel.closed && panel.ready &&
    taskContact(row).ready && row.host === picked.host && row.id === picked.id &&
    row.kind === picked.kind && taskContact(row).key === picked.key;
  if (!current() || !contact.ready || !origin || (files.length && (group || !panel.host.primary)))
    throw Error(picked.name + " の実行先を確認してください。");
  if (!job.created) {
    if (picked.revision == null || picked.revision !== row.x.revision || !group && picked.agent !== row.x.agent)
      throw Error(picked.name + " の設定が変わりました。選び直してください。");
    job.created = group
      ? await rpc.call("bots.groups.newThread",{ ...origin, groupId:picked.id, revision:picked.revision, openTab:false })
      : await rpc.call("bots.session.start",{ ...origin, botId:picked.id, agent:picked.agent, expectedRevision:picked.revision, firstMessage:true });
  }
  if (group ? job.created?.group?.revision !== picked.revision :
    job.created?.startRevision !== picked.revision || job.created?.startAgent !== picked.agent || !job.created?.startPermission)
    throw Error(picked.name + " の設定が変わりました。選び直してください。");
  const chat = group ? job.created?.chat : job.created?.sessionId;
  if (!current() || !chat || group && !job.created.threadId) throw Error(picked.name + " の会話を確認できません。");
  if (text.trim() || files.length) {
    job.nonce ||= groupMessageId();
    const result = group
      ? await rpc.call("bots.groups.send",{ ...origin, groupId:picked.id, threadId:job.created.threadId,
          revision:picked.revision, text, messageId:job.nonce })
      : await rpc.call("chat.sendChecked",{ ...origin, chat, botId:picked.id, firstMessage:true,
          expectedRevision:picked.revision, expectedAgent:picked.agent, expectedPermission:job.created.startPermission,
          body:text.trim() ? text : "", attachments:files, nonce:job.nonce });
    if (!result || result.outcome && !["recorded","unconfirmed"].includes(result.outcome))
      throw Error(picked.name + " に送信できませんでした。");
  }
  return chat;
}
