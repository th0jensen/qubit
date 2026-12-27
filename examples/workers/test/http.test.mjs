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
  assert.equal(await api.echo.query(-(2n ** 127n)), -(2n ** 127n));
  assert.equal(await api.greet.mutate("100% + &"), "Hi, 100% + &!");

  const post = (body) => fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body });
  const note = { jsonrpc: "2.0", method: "increment" };
  const name = "A�B שלום 🦀";
  const greeting = { jsonrpc: "2.0", method: "greet", params: [name], id: 1 };
  const valid = await post(JSON.stringify(greeting));
  assert.deepEqual(await valid.json(), { jsonrpc: "2.0", id: 1, result: `Hi, ${name}!` });
  // The counter assertions below catch partial dispatch of the leading notification.
  const malformed = Buffer.from(JSON.stringify([note, greeting]));
  malformed[malformed.indexOf("�")] = 0xff;
  const invalidUtf8 = await post(malformed);
  assert.equal(invalidUtf8.status, 400);
  assert.deepEqual(await invalidUtf8.json(), { jsonrpc: "2.0", id: null, error: { code: -32700, message: "Parse error" } });
  const get = (payload, encode = true) => {
    const json = JSON.stringify(payload);
    const params = new URLSearchParams({ input: encode ? encodeURIComponent(json) : json });
    return fetch(`${url}?tag=a&tag=b&${params}`);
  };
  const write = { ...note, id: "write" };
  const read = { jsonrpc: "2.0", method: "math.subtract", params: [51, 9], id: 2 };
  const validId = encodeURIComponent(JSON.stringify({ ...read, id: "�" }));
  const badId = validId.replace("%EF%BF%BD", "%FF");
  const invalidGet = await fetch(`${url}?input=${badId}`);
  assert.equal(invalidGet.status, 400);
  assert.equal((await invalidGet.json()).error.code, -32700);
  const validGet = await fetch(`${url}?tag=%FF&%69nput=${validId}`);
  assert.equal(validGet.status, 200);
  assert.deepEqual(await validGet.json(), { jsonrpc: "2.0", id: "�", result: 42 });
  const rejected = await (await get(write)).json();
  assert.equal(rejected.id, "write");
  assert.equal(rejected.error?.code, -32601);
  for (const encode of [false, true]) {
    for (const id of [-1, "-1", "100%", "a%2Fb", "a+b & input=שלום"]) {
      const res = await get({ ...read, id }, encode);
      assert.equal(res.status, 200);
      assert.deepEqual(await res.json(), { jsonrpc: "2.0", id, result: 42 });
    }
    // Literal percent signs must reach parameter validation, not fail URL decoding.
    const invalid = await get({ ...read, params: ["100%", 9] }, encode);
    assert.equal((await invalid.json()).error.code, -32602);
    const batch = await (await get([note, write, read, { ...write, id: null }, { ...write, id: -2 }], encode)).json();
    assert.deepEqual(batch, [rejected, { jsonrpc: "2.0", id: 2, result: 42 }, { ...rejected, id: null }, { ...rejected, id: -2 }]);
  }
  const duplicate = await fetch(`${url}?input=${encodeURIComponent(JSON.stringify(read))}&%69nput=${encodeURIComponent(JSON.stringify(write))}`);
  assert.equal(duplicate.status, 400);
  assert.equal((await duplicate.json()).error.code, -32700);
  for (const input of [note, [note, note]]) {
    const response = await get(input);
    assert.equal(response.status, 204);
    assert.equal(await response.text(), "");
  }
  // The exact POST counts below also catch any GET write that ran silently.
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
  for (const id of ["-9223372036854775808", "18446744073709551615", "-0", "1.00000000000000001"]) {
    const reply = await post(`{"jsonrpc":"2.0","method":"math.subtract","params":[51,9],"id":${id}}`);
    if (id.includes(".")) assert.equal((await reply.json()).error.code, -32600);
    else assert.match(await reply.text(), new RegExp(`"id":${id === "-0" ? "0" : id}([,}])`));
  }
});
