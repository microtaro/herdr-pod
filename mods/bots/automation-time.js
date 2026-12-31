const pad = x => String(x).padStart(2,"0");
const usesDigits = d => ["daily","weekly","weekdays","hourly"].includes(d?.days);
function split(at) {
  const [h,m] = at.split(":").map(Number);
  return [Number.isInteger(h) && h>=0 && h<24 ? h:9, Number.isInteger(m) && m>=0 && m<60 ? m:0];
}
export function commitDigit(at,key,raw,step=0,period=null) {
  const [h,m]=split(at);
  const hour=key==="jobHour", low=hour ? 1 : 0, high=hour ? 12 : 59;
  const digits=raw.replace(/\D/g,"").slice(0,2);
  let value=digits ? Number(digits) : step ? (hour ? h%12 || 12 : m) : low;
  if (!step && hour && digits && (value===0 || value>12 && value<24)) return pad(value)+":"+pad(m);
  value=Math.min(high,Math.max(low,value));
  if (step) value=value+step>high ? low : value+step<low ? high : value+step;
  const pm=period ?? (h>=12);
  return hour ? pad(value%12+(pm?12:0))+":"+pad(m) : pad(h)+":"+pad(value);
}
export function syncDigits(v) {
  v.timeEdit=null;
  const i=v.inputs;
  if (!usesDigits(v.automation) || !i.jobHour) return;
  const [h,m]=split(i.at.value());
  i.jobHour.set_value(String(h%12 || 12));
  i.jobMinute.set_value(pad(m));
}
export function flipPeriod(v) {
  const i=v.inputs, [h,m]=split(i.at.value());
  i.at.set_value(pad((h+12)%24)+":"+pad(m));
  syncDigits(v);
}
export function wireTime(v,key,input) {
  const valid=()=>v.timeEdit?.key===key && v.timeEdit.draft===v.automation && usesDigits(v.automation);
  input.on("focus",()=>{
    if (!usesDigits(v.automation)) return;
    v.timeEdit={key,draft:v.automation,period:split(v.inputs.at.value())[0]>=12};
    input.set_selected_range({ start:0, end:input.value().length });
  });
  input.on("change",(_,c)=>{
    if (!valid()) return;
    const text=input.value().replace(/\D/g,"").slice(0,2);
    if (text!==input.value()) input.set_value(text);
    if (text.length===2 || key==="jobHour" && text==="0")
      v.inputs.at.set_value(commitDigit(v.inputs.at.value(),key,text,0,v.timeEdit.period));
    c.notify();
  });
  input.on("blur",(_,c)=>{
    if (!valid()) return;
    const i=v.inputs;
    i.at.set_value(commitDigit(i.at.value(),key,input.value(),0,input.value() ? v.timeEdit.period : null));
    syncDigits(v);
    c.notify();
  });
  input.on("submit",()=>{ if(valid()) v.editorFocus.focus(); });
}
export function timeKey(v,event) {
  const edit=v.timeEdit, key=event.keystroke;
  if (!edit || edit.draft!==v.automation || !usesDigits(v.automation) || v.mode!=="auto" ||
      v.confirm || v.popup || !["up","down"].includes(key) || Object.values(event.modifiers||{}).some(Boolean)) return false;
  const i=v.inputs, input=i[edit.key];
  i.at.set_value(commitDigit(i.at.value(),edit.key,input.value(),key==="up"?1:-1,edit.period));
  syncDigits(v);
  v.timeEdit=edit;
  input.set_selected_range({ start:0,end:input.value().length });
  return true;
}

const months="JAN FEB MAR APR MAY JUN JUL AUG SEP OCT NOV DEC".split(" ");
const days="SUN MON TUE WED THU FRI SAT".split(" ");
function parseField(field,i) {
  const low=[0,0,1,1,0][i], high=[59,23,31,12,7][i];
  const n=x=>/^\d+$/.test(x) ? Number(x) : i===3 ? months.indexOf(x)+1 :
    i===4 ? days.findIndex(d=>d===x || d.slice(0,2)===x) : -1;
  const values=new Set();
  const valid=field.toUpperCase().split(",").every(part=>{
    const [range,step="1",...tail]=part.split("/");
    if (tail.length || !/^\d+$/.test(step) || Number(step)<1 || Number(step)>[60,24,31,12,7][i]) return false;
    const [a,b,...rest]=range.split("-");
    const start=range==="*" ? low : n(a);
    const end=range==="*" || b===undefined && part.includes("/") ? high :
      b===undefined ? start : i===4 && start>0 && ["SUN","SU"].includes(b) ? 7 : n(b);
    if (rest.length || start<low || start>end || end>high) return false;
    for (let v=start;v<=end;v+=Number(step)) values.add(i===4 && v===7 ? 0 : v);
    return true;
  });
  return valid ? values : null;
}
function possibleDate(parts,fields) {
  const restricted=i=>!parts[i].split(",").some(p=>p.startsWith("*"));
  const either=restricted(2) && restricted(4);
  const today=new Date();
  const date=new Date(Date.UTC(today.getFullYear(),today.getMonth(),today.getDate()));
  for (let i=0;i<9*366;i++,date.setUTCDate(date.getUTCDate()+1)) {
    if (!fields[3].has(date.getUTCMonth()+1)) continue;
    const day=fields[2].has(date.getUTCDate()), weekday=fields[4].has(date.getUTCDay());
    if (either ? day || weekday : day && weekday) return true;
  }
  return false;
}
export function cronPreview(raw) {
  const parts=raw.trim() ? raw.trim().split(/\s+/):[];
  const labels=["分","時","日","月","曜日"].map((x,i)=>x+" "+(parts[i] || "...")).join("　");
  const [m,h,d,month,w]=parts;
  const fields=parts.length===5 && raw.trim().length<=2048 ? parts.map(parseField) : null;
  const ok=!!fields && fields.every(Boolean) && possibleDate(parts,fields);
  let text=!parts.length ? "式を入力してください" : ok ? "有効な形式" : "式を確認してください";
  if (ok && d==="*" && month==="*" && (w==="*" || w==="1-5" || w.toUpperCase()==="MON-FRI") && /^\d+$/.test(m)) {
    const day=w==="*"?"毎日":"平日";
    if (/^\d+$/.test(h)) text=day+" "+pad(Number(h))+":"+pad(Number(m));
    else if (h==="*") text=day+" 毎時 "+m+" 分";
  }
  return { ok,labels,text };
}
