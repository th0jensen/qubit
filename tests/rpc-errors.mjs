import assert from "node:assert/strict";
import { build_client, http } from "../packages/client/src/index.ts";

const api = build_client(http(process.argv[2]));
for (const [call, success] of [[api.read_page.query, { item: "book" }], [api.save_page.mutate, true]]) {
  for (const [id, code, message] of [[404, -32000, "Page not found"], [503, -32603, "Internal error"]]) {
    await assert.rejects(() => call(id), (error) => {
      assert.equal(error.code, code);
      assert.equal(error.message, message);
      assert.equal(error.data, undefined);
      return true;
    });
  }
  assert.deepEqual(await call(1), success);
}
assert.deepEqual(await api.legacy.query(false), { Err: "missing" });
assert.deepEqual(await api.legacy.query(true), { Ok: 42 });
