import { fold } from "./mentions.js";
import { firstMessage } from "./first-message.js";

export function showLatest(page, follow, remaining) {
  return !!page || !follow && remaining>48;
}
export function followed(previous, current, follow, programmatic) {
  if (!previous || programmatic) return follow;
  if (follow) return !(previous.viewport===current.viewport && previous.height===current.height &&
    current.y < previous.y && current.remaining > 4);
  return current.remaining <= 4 && current.remaining <= previous.remaining;
}
export function railIndices(count,height) {
  const limit=Math.min(count,Math.max(3,Math.min(20,Math.floor(height*0.7/11))));
  return Array.from({length:limit},(_,i)=>Math.round(i*(count-1)/Math.max(1,limit-1)));
}
export function filterOutline(rows, query) {
  const q=query.trim().toLowerCase();
  return q ? rows.filter((r)=>r.text.toLowerCase().includes(q)) : rows;
}
export function displayIndex(rows, query) {
  const q=query.trim() ? fold(query) : "";
  if (!q) return rows.filter((r)=>r.role==="owner" && !r.source && !r.item && !r.purpose &&
    !r.asker && !r.automationRun && !r.orcaNotice && !(r.manual_stop && r.delivery==="failed") && r.body?.trim())
    .map((r)=>({id:r.id,text:r.body,...(r.skills?.length?{skills:r.skills}:{})}));
  return firstMessage(rows.filter((m)=>m.purpose!=="offer-answer" && m.role!=="copy")).messages.flatMap((row)=>{
    const count=fold(row.body || "").split(q).length-1;
    return count ? [{id:row.id,count}] : [];
  });
}
export function stepMatch(entries, index) {
  const count=entries.reduce((sum,row)=>sum+row.count,0);
  if (!count) return { count, index:0 };
  index=((index%count)+count)%count;
  let within=index;
  for (const row of entries) {
    if (within < row.count) return {id:row.id,count,index,within};
    within-=row.count;
  }
}
export function positionOf(entries,id) {
  let offset=0;
  for (const entry of entries) {
    if (entry.id===id) return offset;
    offset+=entry.count;
  }
  return 0;
}
export function matchRange(text, query, number) {
  if (!query.trim()) return;
  const value=fold(text), needle=fold(query);
  let start=-needle.length;
  for (let i=0; i<=number; i++) {
    start=value.indexOf(needle,start+needle.length);
    if (start<0) return;
  }
  let end=start+needle.length;
  if (value.length!==text.length) {
    for (const hit of text.matchAll(/[Iiİı]\u0307/g)) {
      if (hit.index<start) start++;
      if (hit.index<end) end++;
    }
  }
  return {start,end};
}

export function ownerMarkup(text,reader,id) {
  const escape=(value)=>value.replace(/&/g,"&amp;").replace(/</g,"&lt;").replace(/>/g,"&gt;").replace(/\r?\n/g,"<br>");
  const hit=reader?.open && reader.match?.id===id && reader.query && matchRange(text,reader.query,reader.match.within);
  if (!hit) return escape(text);
  return escape(text.slice(0,hit.start))+"<strong>"+escape(text.slice(hit.start,hit.end))+"</strong>"+escape(text.slice(hit.end));
}

export function historyLoad({viewport,height,y},previous,auto) {
  if (!(viewport>0)) return "wait";
  if (previous && height<=previous || auto>=4) return "manual";
  if (height<=viewport+4) return "fill";
  return y<=600 ? "near" : "wait";
}

// Edits to a queued post need not change the highest message id.
export function refreshReading(reader,old,rows,force,filter="") {
  if (!force && old.length===rows.length && rows.every((row,i)=>
    ["id","body","delivery","purpose","role","item","source","manual_stop","asker","automationRun","orcaNotice"]
      .every((field)=>row[field]===old[i][field]))) return false;
  reader.search?.cancel();
  reader.listing?.cancel();
  reader.earlier?.cancel();
  reader.earlier=reader.search=reader.listing=reader.ticket=reader.listKey=null;
  reader.partialOutline=false;
  reader.outline=displayIndex(rows,"");
  refreshPreview(reader,filter);
  if (reader.open && reader.query) {
    const match=reader.match;
    reader.entries=displayIndex(rows,reader.query);
    reader.match=stepMatch(reader.entries,positionOf(reader.entries,match?.id));
    reader.pending=true;
  }
  return true;
}

export function refreshPreview(reader,query) {
  if (reader.preview==null && !reader.filtering) return;
  const results=filterOutline(reader.outline,reader.filtering?query:"");
  if (!results.some((r)=>r.id===reader.preview))
    reader.preview=results[0]?.id ?? (reader.filtering ? 0 : null);
}
