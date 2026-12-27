import assert from "node:assert/strict";
import { on, once } from "node:events";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { build_client, ws } from "@qubit-rs/client";
import { startWorker } from "./runtime.mjs";
import { checkFraming } from "./framing.mjs";

test("Worker acknowledges before sending and never recycles a socket's subscription IDs", async (t) => {
  const mf = startWorker();
  const url = new URL("/rpc", await mf.ready);
  url.protocol = "ws:";
  const socket = new WebSocket(url);
  const peer = ws(url.href);
  const other = build_client(peer);
  const messages = on(socket, "message", { signal: t.signal });
  t.after(() => {
    socket.close();
    peer.close();
    return mf.dispose();
  });
  await once(socket, "open");
  const next = async () => JSON.parse((await messages.next()).value[0].data);
  // Reuse the request ID deliberately. It must not determine the stream ID.
  const call = (method, ...params) => ({ jsonrpc: "2.0", id: -42, method, params });
  const send = (message) => socket.send(JSON.stringify(message));
  for (const invalid of [{ ...call("active"), method: 42 }, { ...call("active"), jsonrpc: "1.0" }]) {
    const complete = JSON.stringify(invalid);
    for (const [frame, code] of [[complete.slice(0, -1), -32700], [complete, -32600]]) {
      socket.send(frame);
      const reply = await next();
      assert.equal(reply.id, null);
      assert.equal(reply.error.code, code);
    }
  }
  send([call("watch"), { ...call("countdown", 0), id: 43 }]);
  const batch = await next();
  assert.equal(batch.id, null);
  assert.equal(batch.error.code, -32600);
  send(call("active"));
  assert.equal((await next()).result, 0);

  send(call("watch"));
  const first = await next();
  assert.equal(first.id, -42);
  assert.ok(Number.isSafeInteger(first.result));
  assert.deepEqual((await next()).params, { subscription: first.result, result: 1 });
  // Both connections may use the same number. Retiring one must leave the other live.
  const peerId = await other.watch.mutate();
  assert.equal(peerId, first.result);
  send(call("watch_unsub", first.result));
  assert.equal((await next()).result, true);

  // More than the writer's queue capacity, then an immediate single-item stream.
  let previous = first.result;
  for (const start of [80, 0]) {
    send(call("countdown", start));
    const { id, result: subscription } = await next();
    assert.equal(id, -42);
    assert.ok(Number.isSafeInteger(subscription) && subscription > previous);
    for (let result = start; result >= 0; result--) {
      assert.deepEqual((await next()).params, { subscription, result });
    }
    assert.deepEqual((await next()).params, {
      subscription, result: { close_stream: subscription, count: start + 1 },
    });
    previous = subscription;
  }
  send(call("watch"));
  const replacement = await next();
  assert.ok(Number.isSafeInteger(replacement.result) && replacement.result > previous);
  assert.deepEqual((await next()).params, { subscription: replacement.result, result: 2 });
  send(call("watch_unsub", first.result));
  assert.equal((await next()).result, false);
  assert.equal(await other.active.query(), 2);
  send(call("watch_unsub", replacement.result));
  assert.equal((await next()).result, true);
  assert.equal(await other.watch_unsub.query(peerId), true);
});

test("Worker subscriptions with the built client", { timeout: 10000 }, async (t) => {
  const mf = await startWorker();
  const url = new URL("/rpc", await mf.ready);
  url.protocol = "ws:";
  const frames = [];
  class RecordingSocket extends WebSocket {
    constructor(host) {
      super(host);
      this.addEventListener("message", ({ data }) => frames.push(JSON.parse(data)));
    }
  }
  const transport = ws(url.href, { WebSocket: RecordingSocket });
  const observer = ws(url.href);
  t.after(() => {
    transport.close();
    observer.close();
    return mf.dispose();
  });
  const api = build_client(transport);
  const other = build_client(observer);

  assert.equal(await other.increment.mutate(), 1);
  await checkFraming(api);
  assert.deepEqual(frames.slice(1, 4).map(frame => frame.method), ["qubit.item", "qubit.item", "events_notif"]);
  assert.deepEqual(frames[3].params.result, { close_stream: 1, count: 2 });
  frames.length = 0;
  const values = [];
  await new Promise((resolve, reject) => {
    api.countdown.subscribe(3, { on_data: (n) => values.push(n), on_end: resolve, on_error: reject });
  });
  assert.deepEqual(values, [3, 2, 1, 0]);
  assert.equal(frames.length, 6);
  assert.deepEqual(frames.at(-1).params.result, { close_stream: frames[0].result, count: 4 });
  assert.equal(await api.countdown_unsub.query(frames[0].result), false);

  const start = frames.length;
  const events = [];
  await new Promise((resolve) => {
    api.readings.subscribe({
      on_data: (value) => events.push(value),
      on_error: (error) => { events.push(error.cause); resolve(); },
      on_end: () => { events.push("end"); resolve(); },
    });
  });
  // The next reply fences the stream frames and confirms server-side cleanup.
  const id = frames[start].result;
  assert.equal(await api.readings_unsub.query(id), false);
  const error = { code: -32603, message: "Internal error" };
  assert.deepEqual(events, [7, error]);
  assert.deepEqual(frames.slice(start + 1, -1).map((frame) => frame.params.result), [
    7, { close_stream: id, count: 1, error },
  ]);

  await assert.rejects(new Promise((resolve, reject) => {
    api.countdown.subscribe(-1, { on_data: resolve, on_end: resolve, on_error: reject });
  }), (error) => error.cause?.code === -32602);
  assert.equal(await api.math.subtract.query(51, 9), 42);

  async function expectActive(expected) {
    for (let i = 0; i < 100; i++) {
      if ((await other.active.query()) === expected) return;
      await delay(20);
    }
    assert.equal(await other.active.query(), expected);
  }
  function watch() {
    return new Promise((resolve, reject) => {
      const stop = api.watch.subscribe({ on_data: () => resolve(stop), on_error: reject });
    });
  }
  const stop = await watch();
  const watchId = frames.at(-1).params.subscription;
  assert.equal(await other.watch_unsub.query(watchId), false);
  await watch();
  await expectActive(2);
  stop();
  await expectActive(1);
  transport.close();
  await expectActive(0);
});
