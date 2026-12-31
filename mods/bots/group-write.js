import { groupMessageId } from "./model.js";

const device = groupMessageId();
const replyLost = (error) => ["remote_runtime_unavailable", "invalid_runtime_response", "runtime_timeout"]
  .includes(error?.code);

export async function createGroupOnHost(panel, args, cx, timing = {}) {
  const { rpc, host } = panel;
  const hostId = host.key;
  const call = (method, params) => rpc.call(method, params);

  const identity = { clientDeviceId: device, clientWriteId: groupMessageId() };
  const interpret = (response) => {
    if (response?.writeStatus === "refused")
      throw Object.assign(Error(response.message), { writeRefused: true });
    const result = response?.writeStatus === "accepted" ? response.result : response;
    if (typeof result?.chat === "string" && result.group && typeof result.group === "object")
      return { ...result, group: { ...result.group, hostId } };
    throw Object.assign(Error("作成結果を読み取れませんでした。再送前に履歴を確認してください。"), {
      code: "invalid_runtime_response",
    });
  };
  if (host.primary) return interpret(await call("room.create", args));
  try {
    return interpret(await call("room.create", { ...args, ...identity }));
  } catch (lost) {
    if (lost && "requestSent" in Object(lost) || !replyLost(lost)) throw lost;
    const sleep = timing.sleep || ((ms) => cx.sleep(ms));
    const deadline = Date.now() + 10_000;
    let expired = false;
    const budget = (timing.budget || sleep)(10_000).then(() => { expired = true; throw lost; });
    const withinBudget = async (operation) => {
      if (expired || Date.now() >= deadline) throw lost;
      const result = await Promise.race([budget, operation()]);
      if (expired || Date.now() >= deadline) throw lost;
      return result;
    };
    const origin = args.expectedEnvironment && args.expectedRoot
      ? { expectedEnvironment: args.expectedEnvironment, expectedRoot: args.expectedRoot } : {};
    const answerForWrite = () => call("clientWrite.answer", { method: "room.create", ...identity, ...origin });
    for (const delay of [0, 1000, 3000]) {
      try {
        await withinBudget(() => sleep(delay));
        let answer = await withinBudget(answerForWrite);
        for (let polls = 0; answer?.writeStatus === "pending" && polls < 50; polls++) {
          await withinBudget(() => sleep(200));
          answer = await withinBudget(answerForWrite);
        }
        if (!answer || ["unknown", "pending"].includes(answer.writeStatus)) break;
        return interpret(answer);
      } catch (failure) {
        if (failure.writeRefused) throw failure;
        if (expired || Date.now() >= deadline || !replyLost(failure) || failure.code === "runtime_timeout") break;
      }
    }
    throw lost;
  }
}

// The local relay handles file reads. A peer in a mixed group still receives
// only masked text. Never forward a draft to an unregistered machine.
export function groupImageProblem(v) {
  if (!v.host.machine) return "";
  if (!v.room) return "このマシンのファイルを別ホストには添付できません。";
  if (v.offline) return "接続が切れています。再接続してから画像を送ってください。";
  if (!v.ready || !v.data.environmentId || v.data.groupBindingProtocol !== 1)
    return "接続先の添付機能を確認しています。";
  if (!v.host.environmentId || v.host.environmentId !== v.data.environmentId)
    return "画像の送信には登録済みの実行先を選んでください。";
  if (!v.data.groupUploads) return "画像を送るには接続先の Pod を更新してください。";
  return "";
}

function release(task) {
  return task.rpc.call("room.releaseImages",task.origin).catch(()=>{});
}

export function discardGroupImages(v) {
  const task=v.groupUpload;
  if (!task || task.posting) return;
  v.groupUpload=null;
  task.cancelled=true;
  void release(task);
}

export async function postGroupImages(v, p, cx) {
  const problem=groupImageProblem(v);
  if (problem) throw Error(problem);
  const first=v.data.chats.filter(c=>!c.closed && c.room===p.room).sort((a,b)=>a.seat-b.seat)[0];
  if (!first || v.room?.id!==p.room || p.expectedRoot!==v.data.root || p.expectedEnvironment!==v.data.environmentId)
    throw Error("送信先のグループを開き直してください。");
  const rpc=v.rpc, draft=v.drafts.key;
  const {room,expectedEnvironment,expectedRoot,revision,attachments}=p;
  if (!attachments.every(path=>v.groupImageSources?.has(path))) throw Error("送信する画像をこの端末で選び直してください。");
  const signature=JSON.stringify({...p,nonce:null});
  let task=v.groupUpload;
  if (!task || task.rpc!==rpc || task.signature!==signature) {
    if (task) throw Error("前の送信を破棄してから、変更した内容を送信してください。");
    const origin={room,expectedEnvironment,expectedRoot,revision,sessionId:first.id,nonce:p.nonce,attempt:groupMessageId()};
    task=v.groupUpload={rpc,signature,origin};
  }
  if (task.preparing || task.posting) throw Error("前の画像送信が終了するまでお待ちください。");
  if (task.expired) {
    task.origin={...task.origin,attempt:groupMessageId()};
    task.expired=false;
  }
  const current=()=>v.groupUpload===task && rpc===v.rpc && v.active && !v.closed && !v.offline &&
    v.room?.id===room && draft===v.drafts.key && v.data.environmentId===expectedEnvironment &&
    v.data.root===expectedRoot && first.id===task.origin.sessionId;
  task.failed=false;
  try {
    const preparing=rpc.call("room.sendImages",{...task.origin,attachments});
    task.preparing=preparing;
    preparing.finally(()=>{
      if (task.preparing===preparing) task.preparing=null;
      if (task.cancelled) void release(task);
    }).catch(()=>{});
    const result=await Promise.race([preparing, cx.sleep(120000).then(()=>{
      if (task.preparing===preparing && !task.cancelled) {
        task.expired=true;
        void release(task);
      }
      throw Error("画像の転送に時間がかかっています。転送終了後に再試行するか破棄してください。");
    })]);
    if (!current()) {
      if (v.groupUpload===task) discardGroupImages(v);
      throw Error("送信先が変わったため画像送信を中止しました。");
    }
    if (!Array.isArray(result?.attachments) || result.attachments.length!==attachments.length ||
      !result.attachments.every(path=>typeof path==="string" && path.length>0 && path.length<=4096))
      throw Error("画像の保管先を確認できません。");
    let body=p.body;
    attachments.forEach((path,i)=>{body=body.replaceAll(path,()=>result.attachments[i]);});
    task.posting=true;
    const posted=await rpc.call("room.post",{...p,...task.origin,groupUpload:true,body,attachments:result.attachments});
    if (v.groupUpload===task) v.groupUpload=null;
    return posted;
  } catch(error) {
    task.failed=true;
    throw error;
  } finally {
    task.posting=false;
    if (!current() && v.groupUpload===task) discardGroupImages(v);
  }
}

// A posted group remains a retry of its original chat until that bound room
// has actually supplied its transcript. Retrying must never create a group.
export function confirmGroupOpen(v,data) {
  const pending=v.groupOpenOrigin;
  if (!pending || pending.chat!==v.cid || !Array.isArray(data.messages) ||
      data.environmentId!==pending.origin.expectedEnvironment || data.root!==pending.origin.expectedRoot) return false;
  const seat=data.chats?.find(c=>c.id===pending.chat && !c.closed);
  if (!seat?.room || !data.rooms?.some(r=>r.id===seat.room && !r.archived)) return false;
  v.groupOpenOrigin=null;
  v.groupRetry=null;
  return true;
}

export function retryGroupOpen(v,cx,target) {
  if (!target || v.groupOpenOrigin!==target || (v.ready &&
      (v.data.environmentId!==target.origin.expectedEnvironment || v.data.root!==target.origin.expectedRoot))) {
    v.error="作成したグループの実行先を確認してください。";
    return;
  }
  v.error="";
  v.select(cx,target.chat);
  v.reload(cx);
}
