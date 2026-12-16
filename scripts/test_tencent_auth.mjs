import assert from "node:assert/strict";
import { test } from "node:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createDocumentSettings } from "../cloud/vendor/settings.js";

function fixture(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "forge-tx-"));
  const file = path.join(dir, "private/documents.json");
  const servers = new Map();
  const settings = createDocumentSettings({ fs, file, servers });
  t.after(() => {
    settings.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  const op = (operation, attemptId) =>
    settings.configure({ name: "tx", operation: "tencent-" + operation, attemptId });
  return { file, servers, settings, op };
}

test("restore and reopen the original Tencent authorization without exposing its code", async (t) => {
  const { settings, op, file, servers } = fixture(t);
  const { authorization: a } = await op("start");
  const code = new URL(a.url).searchParams.get("code");
  assert.ok(code);
  assert.deepEqual(settings.view().pendingTencent, { name: "tx", id: a.id });
  assert.ok(!JSON.stringify(settings.view()).includes(code));
  assert.equal((await op("start", a.id)).authorization.url, a.url);
  let calls = 0;
  t.mock.method(globalThis, "fetch", async (url, init) => {
    assert.equal(url, "https://docs.qq.com/oauth/v2/mcp/token/get?code=" + code);
    assert.equal(init.redirect, "error");
    calls++;
    return Response.json(calls === 1 ? { ret: 11510 } : { ret: 0, data: { token: "test-private" } });
  });
  await assert.rejects(op("finish", "other"), /失效/);
  assert.equal(calls, 0);
  const saved = await op("finish", a.id);
  assert.equal(calls, 2);
  assert.equal(saved.pendingTencent, undefined);
  assert.doesNotMatch(JSON.stringify(saved), /test-private|open-claw/);
  assert.equal(servers.get("tx").url.href, "https://docs.qq.com/openapi/mcp");
  assert.equal(JSON.parse(fs.readFileSync(file))[0].token, "test-private");
  await assert.rejects(op("finish", a.id), /失效/);
});

test("expired or cancelled attempts can be dismissed without losing a newer attempt", async t => {
  const { settings, op, file } = fixture(t);
  let clock = Date.now();
  t.mock.method(Date, "now", () => clock);
  const { authorization: a } = await op("start");
  clock += 601000;
  assert.equal(settings.view().pendingTencent, undefined);
  await assert.rejects(op("finish", a.id), /失效/);
  await op("cancel", a.id);
  const { authorization: b } = await op("start");
  await op("cancel", a.id);
  assert.equal(settings.view().pendingTencent.id,b.id);
  await op("cancel", b.id);
  assert.equal(settings.view().pendingTencent, undefined);
  assert.ok(!fs.existsSync(file));
});

test("pending confirmation keeps the same attempt and never writes credentials", async t => {
  const { settings, op, file } = fixture(t);
  const { authorization: a } = await op("start");
  let count=0;
  t.mock.method(globalThis, "fetch", async () => {count++;return Response.json({ret:11510});});
  await assert.rejects(op("finish",a.id), /尚未确认/);
  assert.ok(count>1 && count<=5);
  assert.equal(settings.view().pendingTencent.id,a.id);
  assert.ok(!fs.existsSync(file));
});

test("retry a local save without redeeming the code twice", async t => {
  const { op, settings, file } = fixture(t);
  const { authorization: a } = await op("start");
  let calls = 0;
  t.mock.method(globalThis, "fetch", async () => {
    calls++;
    return Response.json({ ret: 0, data: { token: "test-private" } });
  });
  fs.writeFileSync(path.dirname(file), "blocked");
  await assert.rejects(op("finish",a.id), /无法写入/);
  assert.equal(settings.view().pendingTencent.id, a.id);
  assert.ok(!JSON.stringify(settings.view()).includes("test-private"));
  fs.unlinkSync(path.dirname(file));
  await op("finish",a.id);
  assert.equal(calls, 1);
  assert.equal(settings.view().pendingTencent, undefined);
});

test("personal token verifies only the official endpoint and clears the pending attempt", async t => {
  const { op, settings, file } = fixture(t);
  const { authorization: a } = await op("start");
  const config = { operation:"tencent-token", name:"tx", attemptId:a.id,
    token:"test-private", url:"https://example.org", provider:"mcp" };
  let reject = true;
  const methods = [];
  t.mock.method(globalThis,"fetch",async (url,init)=>{
    assert.equal(url.href,"https://docs.qq.com/openapi/mcp");
    assert.equal(init.redirect,"error");
    if(reject) return new Response("",{status:401});
    assert.equal(init.headers.authorization,"test-private");
    const {method, id}=JSON.parse(init.body);
    methods.push(method);
    const result = method==="initialize"
      ? { protocolVersion:"2025-06-18", capabilities:{tools:{}} }
      : { tools:[{name:"get_content"},{name:"manage.folder_list"},{name:"manage.query_folder_meta"}] };
    return Response.json({jsonrpc:"2.0",id,result});
  });
  await assert.rejects(settings.configure(config),/400006/);
  assert.ok(!fs.existsSync(file));
  assert.equal(settings.view().pendingTencent.id,a.id);
  reject=false;
  const result=await settings.configure(config);
  assert.deepEqual(methods,["initialize","notifications/initialized","tools/list"]);
  assert.equal(result.pendingTencent,undefined);
  assert.doesNotMatch(JSON.stringify(result),/test-private/);
  assert.equal(JSON.parse(fs.readFileSync(file))[0].provider,"tencent");
});

test("one nonblocking status check per poll, save only once after browser consent", async t => {
  const { op, file, settings } = fixture(t);
  const { authorization: a } = await op("start");
  let n = 0;
  t.mock.method(globalThis,"fetch",async () =>
    Response.json(++n===1 ? {ret:11510} : {ret:0,data:{token:"probe-private"}}));
  assert.deepEqual(await op("poll",a.id), {waiting:true});
  assert.equal(n,1);
  assert.ok(!fs.existsSync(file));
  const saved=await op("poll",a.id);
  assert.equal(saved.services[0].name,"tx");
  assert.equal(settings.view().pendingTencent,undefined);
  assert.ok(!JSON.stringify(saved).includes("probe-private"));
  await assert.rejects(op("poll",a.id),/失效/);
  assert.equal(n,2);
});
