import test from "node:test";
import assert from "node:assert/strict";
import { sessionPage } from "../../mods/bots/session-pages.js";

const batch = (times, next=null) => ({kind:"results",hits:times.map(n=>({updatedAt:String(n),sessionId:"id"+n})),
  page:{hasMore:!!next,cursor:next}});
const leg = (id,search) => ({id,root:id,name:id,search});
const labels = r=>r.hits.map(hit=>hit.executionHostId+hit.updatedAt);

test("relevance alternates hosts, retains overflow and binds the query",async()=>{
  let calls=0;
  const hosts=[leg("b",async()=>{calls++;return batch([7,6]);}),leg("a",async p=>p.cursor?batch([3]):batch([5,4],"next"))];
  const q={query:"old",limit:3};
  const a=await sessionPage(hosts,q);
  assert.deepEqual(labels(a),["a5","b7","a4"]);
  assert.deepEqual(labels(await sessionPage(hosts,q,a)),["b6","a3"]);
  assert.equal(calls,1);
  assert.deepEqual(labels(await sessionPage(hosts,{...q,query:"new"},a)),labels(a));
});

test("newest uses host order for ties, retries a failed leg only on the next page",async()=>{
  const q={query:"work",limit:3,filters:{sort:"newest"}};
  let attempts=0;
  const hosts=[leg("a",async()=>batch([9,8])),leg("b",async()=>batch([9,7])),
    leg("c",async()=>{if(!attempts++)throw Error("offline");return batch([6]);})];
  const a=await sessionPage(hosts,q);
  assert.deepEqual(labels(a),["a9","b9","a8"]);
  assert.equal(a.walks[2].status,"unreachable");
  assert.deepEqual(labels(await sessionPage(hosts,q,a)),["b7","c6"]);
});

test("stale generation restarts once, empty pages are bounded",async()=>{
  let reads=0;
  const host=leg("a",async p=>p.cursor?{kind:"stale-cursor"}:batch([++reads],"more"));
  const q={query:"x",limit:1};
  const a=await sessionPage([host],q);
  const b=await sessionPage([host],q,a);
  assert.equal(b.restarted,true);
  assert.deepEqual(labels(b),["a2"]);
  let empty=0;
  const result=await sessionPage([leg("b",async()=>batch([],String(++empty)))],q);
  assert.equal(empty,3);
  assert.equal(result.more,true);
});

test("a legacy host with no result leaves the other host searchable",async()=>{
  const result=await sessionPage([leg("a",async()=>null),leg("b",async()=>batch([9]))],{query:"test",limit:5});
  assert.deepEqual(labels(result),["b9"]);
  assert.equal(result.walks[0].status,"no-service");
});
