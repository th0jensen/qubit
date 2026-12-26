import assert from "node:assert/strict";
import test from "node:test";
import { build_client, http, plain_http } from "../packages/client/dist/index.js";

for (const [path, transport] of [["rpc", http], ["plain", plain_http]]) {
  test(`${path}: opt-in errors reject and ordinary Result remains data`, async () => {
    const statuses = [];
    const api = build_client(transport(`${process.env.QUBIT_TEST_ORIGIN}/${path}`, {
      async fetch(url, init) {
        const response = await fetch(url, init);
        statuses.push(response.status);
        assert.ok(!(await response.clone().text()).includes("private database diagnostic"));
        return response;
      },
    }));
    for (const [call, success] of [[api.read_page.query, { item: "book" }], [api.save_page.mutate, true]]) {
      for (const [id, code, message] of [[404, -32000, "Page not found"], [503, -32603, "Internal error"]]) {
        await assert.rejects(() => call(id), (error) => {
          assert.deepEqual(error, { code, message });
          return true;
        });
        if (path === "plain") assert.equal(statuses.at(-1), 500);
      }
      assert.deepEqual(await call(1), success);
      assert.equal(statuses.at(-1), 200);
    }
    for (const [arg, value] of [[false, { Err: "missing" }], [true, { Ok: 42 }]]) {
      assert.deepEqual(await api.legacy.query(arg), value);
      assert.equal(statuses.at(-1), 200);
    }
  });
}

test("plain HTTP resolves dotted RPC names and keeps the original literal route", async () => {
  const base = `${process.env.QUBIT_TEST_ORIGIN}/plain`;
  const api = build_client(plain_http(base));
  assert.equal(await api["api.ping"].query(), true);
  assert.equal(await (await fetch(`${base}/api.ping`)).json(), true);
});
