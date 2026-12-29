import { pickFiles } from "herdr";
import { hostPath } from "./host.js";
import { commentKey } from "./chat-draft.js";
import { button, clip } from "./ui.js";

export function openComment(v, id) {
  if (v.rail || v.fleet.settings || !v.comments) return;
  const drafts = v.comments;
  const key =
    id &&
    commentKey(
      v.host,
      v.data,
      v.data.items.find((x) => x.id === id),
    );
  if (drafts.key === key) return;
  const input = v.inputs.note;
  try {
    drafts.edit(input.value());
    input.set_value(drafts.open(key));
  } catch {
    drafts.key = null;
    input.set_value("");
    v.error = "この仕事のコメントを復元できません。";
  }
}

export function submitComment(v, cx, item, toChat = false) {
  if (!item || item.id !== v.item || v.offline || v.busy || v.confirm) return;
  const key = commentKey(v.host, v.data, item);
  const input = v.inputs.note;
  const body = input.value();
  if (!key || v.comments.key !== key) return;
  v.comments.edit(body);
  const state = v.comments.state;
  const { files } = state;
  if (!body.trim() && !files.length) return;
  if (files.length && v.host.machine) {
    v.error = "このマシンのファイルを別ホストには添付できません。";
    cx.notify();
    return;
  }
  const params = { item: item.id, revision: item.revision };
  // Keep recording and forwarding distinct. Only the labelled action may send to a bot.
  const rich = toChat || files.length > 0;
  if (rich) Object.assign(params, { files, plain: true });
  params[toChat ? "text" : "body"] = body;
  v.request(cx, rich ? "bots.items.owner.comment" : "item.comment", params, () => {
    try {
      if (v.comments.sent(key, state) && input.value() === body) input.set_value("");
    } catch {
      v.error = "記録しましたが、コメントの下書きを削除できませんでした。";
    }
  });
}

export function commentFiles(v, item, footer, controls) {
  const key = commentKey(v.host, v.data, item);
  const files = v.comments.key === key ? v.comments.state.files : [];
  for (const [n, path] of files.entries()) {
    footer.child(
      button("comment-file-" + n, clip("×  " + path.split(/[\\/]/).pop()), () => {
        v.comments.removeFile(key, path);
      })
        .tooltip(path)
        .py(2),
    );
  }
  if (!v.host.machine)
    controls.child(
      button("note-attach", "＋", (cx) => {
        if (v.busy || v.offline) return;
        cx.spawn(async (c) => {
          try {
            const chosen = await pickFiles({ multiple: true, prompt: "コメントに添付" });
            if (v.comments.key !== key || v.busy || v.host.machine) return;
            v.comments.addFiles(
              key,
              (chosen || []).map((file) => hostPath(file, v.host)),
            );
          } catch (e) {
            v.error = String(e);
          }
          c.notify();
        });
      })
        .px(5)
        .tooltip("コメントに添付"),
    );
}
