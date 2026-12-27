import assert from "node:assert/strict";
import test from "node:test";
import { build_client, http } from "@qubit-rs/client";
import { startWorker } from "./runtime.mjs";

test("Worker HTTP executes notifications once and replies only to calls and invalid requests", async (t) => {
  const worker = await startWorker();
  t.after(() => worker.dispose());
  const url = new URL("/rpc", await worker.ready);
  const api = build_client(http(url.href));
  assert.equal(await api.math.subtract.query(51, 9), 42);
  assert.equal(await api.greet.mutate("100% + &"), "Hi, 100% + &!");

  const post = (body) => fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body });
  const note = { jsonrpc: "2.0", method: "increment" };
  for (const msg of [note, [note, note, { ...note, params: null }, { ...note, method: "unknown" }]]) {
    const res = await post(JSON.stringify(msg));
    assert.equal(res.status, 204);
    assert.equal(await res.text(), "");
  }
  const mixed = [note, { ...note, id: null }, 7, { ...note, id: "bad", params: null },
    { ...note, id: 6, method: "unknown" }, { ...note, id: false }, { ...note, id: "ok" }];
  const response = await post(JSON.stringify(mixed));
  assert.equal(response.status, 200);
  const replies = await response.json();
  assert.deepEqual(replies.map(r => [r.id, r.result ?? r.error.code]), [
    [null, 5], [null, -32600], ["bad", -32602], [6, -32601], [null, -32600], ["ok", 6],
  ]);
  for (const [body, code] of [[`[${JSON.stringify(note)},`, -32700], ["[]", -32600]]) {
    const reply = await (await post(body)).json();
    assert.equal(reply.id, null);
    assert.equal(reply.error.code, code);
  }
  assert.equal(await api.increment.mutate(), 7);
  const streams = await post(JSON.stringify([{ ...note, method: "watch", id: 8 }, { ...note, method: "active", id: 9 }]));
  const [rejected, active] = await streams.json();
  assert.equal(rejected.error.code, -32601);
  assert.equal(active.result, 0);
});
