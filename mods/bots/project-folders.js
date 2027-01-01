// W009. Select on the owner's machine. A registration commits one root at a
// time, so closing this editor also cancels the unprocessed selection.
import { exec, notify, pickFolder } from "herdr";
import { executionHosts, hostPath } from "./host.js";

async function choose(start) {
  const owner=executionHosts()[0];
  if (start && owner.windows) {
    const result=await exec(owner.cli,[...(owner.prefix||[]),"pick-project-folders"],{on:null,timeout:600000});
    let data;
    try { data=JSON.parse(result.stdout); } catch { /* Report an invalid helper result below. */ }
    if (result.code!==0 || !Array.isArray(data?.paths)) throw Error(data?.error || "フォルダーの選択に失敗しました。");
    return data.paths;
  }
  const path=await pickFolder({prompt:start ? "プロジェクトを追加" : "親フォルダーを選択"});
  return path ? [path] : [];
}

export async function folderLocations(a,paths) {
  const rows=await a.rpc.call("project.inspect",{...a.origin,selectedFolders:paths});
  if(!Array.isArray(rows) || rows.length!==paths.length || rows.some((r,i)=>r?.path!==paths[i]))
    throw Error("選択したフォルダーの実行先を確認できません。");
  return rows;
}

export function browseFolders(v,a,cx,dropped,{current,inspect,complete}) {
  if (a.saving || v.busy || v.host.machine || !current(v,a)) return;
  const host=v.host, step=a.step, start=step==="start";
  const ticket=a.saving=a.attempt={};
  const active=()=>!v.closed && !v.offline && v.host===host && current(v,a) &&
    step===a.step && ticket===a.attempt;
  a.error="";
  cx.spawn(async (c)=>{
    let batch=false;
    try {
      const paths=dropped || await choose(start);
      if (!active() || !paths.length) return;
      let entries=paths.map(path=>({path}));
      if(start && a.folderLocations && host.windows && host.primary) {
        entries=await folderLocations(a,paths);
        if(!active())return;
        const first=entries[0];
        if(paths.length===1 && first.distro && first.target && !first.saved) {
          a.path.set_value(first.path);
          a.location=first;
          a.step="wsl";
          return;
        }
      }
      const roots=[];
      for (const row of entries) {
        if(paths.length>1 && !row.saved && row.distro && row.target?.connected===false)continue;
        const path=row.saved || row.path;
        try { roots.push(hostPath(path,host)); }
        catch (error) {
          if (paths.length===1 || !/^\\\\(?:wsl\.localhost|wsl\$)\\/i.test(path)) throw error;
        }
      }
      if (paths.length>roots.length) notify({title:"現在の実行先で使えない WSL フォルダーを除きました",
        body:(paths.length-roots.length)+" 件",level:"warning"});
      if (!roots.length) return;
      if (!start || roots.length===1) {
        a.path.set_value(roots[0]);
        a.saving=false;
        if (start) inspect(v,a,c);
        return;
      }
      batch=true;
      let first, skipped=0, failure;
      for (const [index,root] of roots.entries()) {
        const existing=v.data.projects.find((p)=>p.root===root);
        const folder={root,expectedProject:existing?.id,revision:existing?.revision || 0};
        let result;
        try {
          result=await a.rpc.call("project.addFolder",{...a.origin,index,total:roots.length,skipped,folder});
        } catch (err) {
          failure=String(err);
          break;
        }
        if (!active()) return;
        skipped=result.skipped;
        first ||= result.first;
        failure=result.failure;
        if (result.status!=="next") break;
      }
      if (!active()) return;
      const note=[skipped && "Git リポジトリでない "+skipped+" 件を除きました。",failure].filter(Boolean).join("\n");
      if (note) notify({title:"プロジェクトの追加",body:note,level:"warning"});
      if (!first) a.error=note || "登録できるフォルダーがありません。";
      else complete(v,a,first,c);
    } catch (error) {
      if (active()) a.error=String(error);
    } finally {
      if (a.saving===ticket) a.saving=false;
      if (!v.closed && v.rpc===a.rpc) {
        if (batch) v.reload(c);
        c.notify();
      }
    }
  });
  cx.notify();
}
