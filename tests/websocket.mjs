import assert from "node:assert/strict";
import test from "node:test";
import { build_client, ws } from "../packages/client/dist/index.js";

test("native RPC normalizes only omitted params before running a mutation", async (t) => {
  const socket = new WebSocket(process.env.QUBIT_TEST_URL);
  t.after(() => socket.close());
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  const url = process.env.QUBIT_TEST_URL.replace(/^ws:/, "http:");
  let count = 0;
  for (const send of [
    async payload => (await fetch(url, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(payload) })).json(),
    async payload => (await fetch(`${url}?${new URLSearchParams({ input: encodeURIComponent(JSON.stringify(payload)) })}`)).json(),
    payload => new Promise(resolve => {
      socket.addEventListener("message", event => resolve(JSON.parse(event.data)), { once: true });
      socket.send(JSON.stringify(payload));
    }),
  ]) {
    const call = { jsonrpc: "2.0", id: "count", method: "increment" };
    const invalid = await send({ ...call, params: null });
    assert.equal(invalid.error.code, -32602);
    assert.deepEqual(await send(call), { jsonrpc: "2.0", id: "count", result: ++count });
    const batch = await send([{ ...call, params: null }, { ...call, params: [] }, { ...call, params: [false] }, call]);
    assert.deepEqual(batch.map(r => r.error?.code ?? r.result), [-32602, ++count, -32602, ++count]);
  }
});

test("subscription rejection and serialization failure each report one error and keep the socket usable", async (t) => {
  let connections = 0;
  const replies = [];
  class ObservedSocket extends WebSocket {
    constructor(url) {
      super(url);
      connections++;
      this.addEventListener("message", ({ data }) => replies.push(JSON.parse(data)));
    }
  }
  const transport = ws(process.env.QUBIT_TEST_URL, { WebSocket: ObservedSocket });
  t.after(() => transport.close());
  const api = build_client(transport);

  const rejected = Promise.withResolvers();
  const errors = [];
  const cancel = api.sequence.subscribe("wrong type", {
    on_error(error) {
      errors.push(error);
      rejected.resolve(error);
    },
    on_data: () => assert.fail("rejected subscription delivered data"),
    on_end: () => assert.fail("rejected subscription was accepted"),
  });
  const error = await rejected.promise;
  assert.ok(error instanceof Error);
  assert.equal(error.message, "Invalid params");
  assert.equal(error.cause.code, -32602);
  assert.deepEqual(error.cause, replies.at(-1).error);
  cancel();

  const start = replies.length;
  const events = [];
  await new Promise((resolve) => {
    api.readings.subscribe({
      on_data: (item) => events.push(item),
      on_error: (err) => { events.push(err.cause); resolve(); },
      on_end: () => { events.push("end"); resolve(); },
    });
  });
  const id = replies[start].result;
  // Fence the stream frames and confirm the failed subscription was removed.
  assert.equal(await api.readings_unsub.query(id), false);
  const failure = { code: -32603, message: "Internal error" };
  assert.deepEqual(events, [7, failure]);
  assert.deepEqual(replies.slice(start + 1, -1).map((frame) => frame.params.result), [
    7, { close_stream: id, count: 1, error: failure },
  ]);

  const items = [];
  const completed = Promise.withResolvers();
  api.sequence.subscribe(7, {
    on_data: (item) => items.push(item),
    on_end: completed.resolve,
    on_error: completed.reject,
  });
  await completed.promise;
  assert.deepEqual(items, [7, 6]);
  assert.equal(await api.subtract.query(2, 9), -7);
  assert.equal(errors.length, 1);
  assert.equal(connections, 1);
});
