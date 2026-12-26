import assert from "node:assert/strict";
import test from "node:test";
import { build_client, ws } from "../packages/client/dist/index.js";

test("rejecting a subscription preserves its RPC error and keeps the socket usable", async (t) => {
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
