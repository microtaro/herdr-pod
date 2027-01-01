import assert from "node:assert/strict";
import { test } from "node:test";
import { workerQuestion } from "../../mods/bots/work-view.js";

test("only the current question or an acknowledged answer has a usable reply target",()=>{
  const origin={expectedRoot:"folder",expectedEnvironment:"sender"};
  const row={requestId:"request",member:{environmentId:"peer"},observation:{}};
  const pending={message:9,body:"質問"};
  const answered={...pending,generation:0,afterAnswer:11};
  assert.equal(workerQuestion(row,origin),null);
  row.observation.question=pending;
  const first=workerQuestion(row,origin);
  assert.equal(first.later,false);
  assert.deepEqual(first.params,{...origin,workerEnvironment:"peer",requestId:"request",message:9});
  row.observation.answeredQuestion=answered;
  assert.equal(workerQuestion(row,origin).key,first.key);
  delete row.observation.question;
  const next=workerQuestion(row,origin);
  assert.equal(next.later,true);
  assert.deepEqual(next.params,{...first.params,generation:0,afterAnswer:11});
  assert.notEqual(next.key,first.key);
  assert.notEqual(next.key,workerQuestion(row,{...origin,expectedEnvironment:"other"}).key);
  answered.afterAnswer=12;
  assert.notEqual(workerQuestion(row,origin).key,next.key);
  assert.equal(workerQuestion({...row,stopped:1},origin),null);
  assert.equal(workerQuestion({...row,finished:100},origin),null);
  delete answered.generation;
  assert.equal(workerQuestion(row,origin),null);
});
