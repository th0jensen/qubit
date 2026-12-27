import assert from "node:assert/strict";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { build_client, ws } from "@qubit-rs/client";
import { startWorker } from "./runtime.mjs";

test("Worker streams end once and release idle producers", { timeout: 10000 }, async (t) => {
  const worker = startWorker();
  const url = new URL("/rpc", await worker.ready);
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
    return worker.dispose();
  });
  const api = build_client(transport);
  const other = build_client(observer);
  const max = 2n ** 128n - 1n;
  const samples = [];
  await new Promise((resolve, reject) => {
    other.samples.subscribe(max, { on_data: (pair) => samples.push(pair), on_end: resolve, on_error: reject });
  });
  assert.deepEqual(samples, [[max, 0.25]]);
  const values = [];
  await new Promise((resolve, reject) => {
    api.countdown.subscribe(2, { on_data: (n) => values.push(n), on_end: resolve, on_error: reject });
  });
  assert.deepEqual(values, [2, 1, 0, null]);
  const id = frames[0].result;
  assert.equal(await api.countdown_unsub.query(id), false);
  assert.deepEqual(frames.slice(1, -1).map((frame) => frame.method), [
    ...values.map(() => "qubit.item"), "countdown_notif",
  ]);
  assert.deepEqual(frames.at(-2).params, { subscription: id, result: { close_stream: id, count: 4 } });
  await assert.rejects(new Promise((resolve, reject) => {
    api.countdown.subscribe(-1, { on_data: resolve, on_end: resolve, on_error: reject });
  }), (error) => error.cause?.code === -32602);

  frames.length = 0;
  const readings = [];
  const failure = { code: -32603, message: "Internal error" };
  await assert.rejects(new Promise((resolve, reject) => {
    api.readings.subscribe({ on_data: (n) => readings.push(n), on_end: resolve, on_error: reject });
  }), { cause: failure });
  assert.deepEqual(readings, [7]);
  const failed = frames[0].result;
  assert.equal(await api.readings_unsub.query(failed), false);
  assert.deepEqual(frames.slice(1, -1).map((frame) => frame.params.result), [
    7, { close_stream: failed, count: 1, error: failure },
  ]);

  async function watch() {
    const first = Promise.withResolvers();
    const stop = api.watch.subscribe({ on_data: first.resolve, on_error: first.reject });
    assert.equal(await first.promise, 1);
    assert.equal(await other.active.query(), 1);
    return stop;
  }
  async function expectReleased() {
    for (let i = 0; i < 100; i++) {
      if (await other.active.query() === 0) return;
      await delay(10);
    }
    assert.fail("idle stream still alive");
  }
  const stop = await watch();
  assert.equal(await other.watch_unsub.query(frames.at(-1).params.subscription), false);
  stop();
  await expectReleased();
  await watch();
  transport.close();
  await expectReleased();
});
