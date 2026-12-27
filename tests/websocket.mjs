import assert from "node:assert/strict";
import test from "node:test";
import { build_client, ws } from "../packages/client/dist/index.js";
import { checkFraming } from "../examples/workers/test/framing.mjs";

test("terminal lookalikes are data", async (t) => {
  const transport = ws(process.env.QUBIT_TEST_URL);
  t.after(() => transport.close());
  await checkFraming(build_client(transport));
});

async function nativeSenders(t) {
  const socket = new WebSocket(process.env.QUBIT_TEST_URL);
  t.after(() => socket.close());
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  const url = process.env.QUBIT_TEST_URL.replace(/^ws:/, "http:");
  return [
    async payload => (await fetch(url, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(payload) })).json(),
    payload => new Promise(resolve => {
      socket.addEventListener("message", event => resolve(JSON.parse(event.data)), { once: true });
      socket.send(JSON.stringify(payload));
    }),
  ];
}

test("native RPC normalizes only omitted params before running a mutation", async (t) => {
  let count = 0;
  for (const send of await nativeSenders(t)) {
    const call = { jsonrpc: "2.0", id: "count", method: "increment" };
    const invalid = await send({ ...call, params: null });
    assert.equal(invalid.error.code, -32602);
    assert.deepEqual(await send(call), { jsonrpc: "2.0", id: "count", result: ++count });
    const batch = await send([{ ...call, params: null }, { ...call, params: [] }, { ...call, params: [false] }, call]);
    assert.deepEqual(batch.map(r => r.error?.code ?? r.result), [-32602, ++count, -32602, ++count]);
  }
});

test("native batch overflow discards replies but runs every entry in order", async (t) => {
  const expected = [];
  for (const send of await nativeSenders(t)) {
    const call = (method, value, id) => ({ jsonrpc: "2.0", method, params: [value], id });
    const reply = await send([
      call("record", 1), call("large", 2, 2), call("large", 3, 3),
      call("record", 4, 4), call("large", 5, 5), call("record", 6),
    ]);
    assert.equal(reply.id, null);
    assert.equal(reply.error.code, -32011);
    expected.push(1, 2, 3, 4, 5, 6);
    assert.deepEqual(await send({ jsonrpc: "2.0", id: 7, method: "batch_log" }),
      { jsonrpc: "2.0", id: 7, result: expected });
  }
});

test("native GET dispatches only queries, even in mixed batches", async () => {
  const url = process.env.QUBIT_TEST_URL.replace(/^ws:/, "http:");
  const get = payload => fetch(`${url}?tag=a&tag=b&${new URLSearchParams({ input: encodeURIComponent(JSON.stringify(payload)) })}`);
  const read = { jsonrpc: "2.0", id: 9, method: "current_count" };
  const note = { jsonrpc: "2.0", method: "increment" };
  const write = { ...note, id: "write" };
  const response = await get(read);
  const { result: before, error } = await response.json();
  assert.equal(response.status, 200, JSON.stringify(error));
  assert.equal(typeof before, "number");
  const id = "a+b & input=שלום %2F";
  const query = { jsonrpc: "2.0", id, method: "subtract", params: [11, 4] };
  const expected = { jsonrpc: "2.0", id, result: 7 };
  assert.deepEqual(await (await get(query)).json(), expected);
  const encoded = encodeURIComponent(JSON.stringify(query));
  const single = await fetch(`${url}?tag=a&%69nput=${encoded}&tag=b`);
  assert.deepEqual(await single.json(), expected);
  const duplicate = await fetch(`${url}?input=${encoded}&tag=a&%69nput=${encodeURIComponent(JSON.stringify(read))}`);
  assert.equal(duplicate.status, 400);
  assert.equal((await duplicate.json()).error.code, -32700);
  const rejected = await (await get(write)).json();
  assert.equal(rejected.id, "write");
  assert.equal(rejected.error?.code, -32601);
  for (const input of [note, [note, note]]) {
    const response = await get(input);
    assert.equal(response.status, 204);
    assert.equal(await response.text(), "");
  }
  const batch = await (await get([note, write, read, { ...write, id: null }])).json();
  assert.deepEqual(batch, [rejected, { jsonrpc: "2.0", id: 9, result: before }, { ...rejected, id: null }]);
  assert.equal((await (await get(read)).json()).result, before);
});

test("native unary notifications run once without HTTP bodies or socket frames", async (t) => {
  const url = process.env.QUBIT_TEST_URL.replace(/^ws:/, "http:");
  const post = payload => fetch(url, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(payload) });
  const notice = { jsonrpc: "2.0", method: "increment" };
  const read = { jsonrpc: "2.0", method: "current_count", id: 9 };
  const count = async () => (await (await post(read)).json()).result;
  let expected = await count();
  const mixed = [notice, { ...notice, id: 5 }];
  expected += 2;
  assert.deepEqual(await (await post(mixed)).json(), [{ jsonrpc: "2.0", id: 5, result: expected }]);
  for (const payload of [notice, [notice, notice]]) {
    const response = await post(payload);
    assert.equal(response.status, 204);
    assert.equal(await response.text(), "");
    expected += Array.isArray(payload) ? 2 : 1;
    assert.equal(await count(), expected);
  }

  const socket = new WebSocket(process.env.QUBIT_TEST_URL);
  t.after(() => socket.close());
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  const frames = [];
  const done = Promise.withResolvers();
  socket.onmessage = ({ data }) => {
    const frame = JSON.parse(data);
    frames.push(frame);
    if (Array.isArray(frame)) done.resolve();
  };
  for (const payload of [notice, [notice, notice]]) {
    socket.send(JSON.stringify(payload));
    expected += Array.isArray(payload) ? 2 : 1;
    // Socket messages run concurrently. Observe completion before sending the next one.
    const deadline = Date.now() + 2000;
    while (await count() < expected && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 10));
    assert.equal(await count(), expected);
  }
  socket.send(JSON.stringify([...mixed, { ...notice, id: false }, { ...notice, id: null }, { ...notice, params: null }]));
  await done.promise;
  assert.deepEqual(frames, [[
    { jsonrpc: "2.0", id: 5, result: expected + 2 },
    { jsonrpc: "2.0", id: null, error: { code: -32600, message: "Invalid request" } },
    { jsonrpc: "2.0", id: null, result: expected + 3 },
  ]]);
  assert.equal(await count(), expected + 3);
});

test("immediate subscriptions acknowledge once before items, including in a batch", async (t) => {
  const socket = new WebSocket(process.env.QUBIT_TEST_URL);
  t.after(() => socket.close());
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  const frames = [];
  const call = { jsonrpc: "2.0", id: -1, method: "sequence", params: [7] };
  const fence = { jsonrpc: "2.0", id: 3, method: "subtract", params: [9, 2] };
  let lastId = 0;
  for (const batch of [false, true, false]) {
    frames.length = 0;
    const done = Promise.withResolvers();
    socket.onmessage = ({ data }) => {
      const frame = JSON.parse(data);
      if (frame.id === fence.id) return done.resolve();
      frames.push(frame);
      if (frame.params?.result?.close_stream !== undefined) socket.send(JSON.stringify(fence));
    };
    socket.send(JSON.stringify(batch ? [call, { ...call, id: -2, params: ["bad"] }] : call));
    await done.promise;
    const [ack, ...items] = frames;
    assert.equal(Array.isArray(ack), batch, JSON.stringify(frames));
    const accepted = batch ? ack[0] : ack;
    assert.equal(accepted.id, call.id);
    if (batch) {
      assert.equal(ack.length, 2);
      assert.equal(ack[1].id, -2);
      assert.equal(ack[1].error.code, -32602);
    }
    const id = accepted.result;
    assert.ok(Number.isSafeInteger(id) && id > lastId);
    lastId = id;
    assert.deepEqual(items.map(frame => frame.method), Array(3).fill("sequence_notif"));
    assert.deepEqual(items.map((frame) => frame.params), [
      { subscription: id, result: 7 },
      { subscription: id, result: 6 },
      { subscription: id, result: { close_stream: id, count: 2 } },
    ]);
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

  const measurements = [];
  await new Promise((resolve, reject) => {
    api.measurements.subscribe({
      on_data: (item) => measurements.push(item),
      on_error: (err) => { measurements.push(err.cause); resolve(); },
      on_end: () => reject(new Error("non-finite item ended normally")),
    });
  });
  assert.deepEqual(measurements, [
    [null, 3.5], { code: -32603, message: "Cannot serialize a non-finite number as JSON" },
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
