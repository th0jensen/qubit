import assert from "node:assert/strict";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { build_client, ws } from "@qubit-rs/client";
import { startWorker } from "./runtime.mjs";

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

  const values = [];
  await new Promise((resolve, reject) => {
    api.countdown.subscribe(3, { on_data: (n) => values.push(n), on_end: resolve, on_error: reject });
  });
  assert.deepEqual(values, [3, 2, 1, 0]);
  assert.equal(frames.length, 6);
  assert.deepEqual(frames.at(-1).params.result, { close_stream: frames[0].result, count: 4 });
  assert.equal(await api.countdown_unsub.query(frames[0].result), false);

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
  const id = frames.at(-1).params.subscription;
  assert.equal(await other.watch_unsub.query(id), false);
  await watch();
  await expectActive(2);
  stop();
  await expectActive(1);
  transport.close();
  await expectActive(0);
});
