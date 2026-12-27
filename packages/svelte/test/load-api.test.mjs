import assert from "node:assert/strict";
import test from "node:test";
import { create_qubit_api } from "../src/lib/index.ts";

function request(identity) {
  return {
    depends() {},
    async fetch(url) {
      const { id } = JSON.parse(decodeURIComponent(new URL(url).searchParams.get("input")));
      return Response.json({ jsonrpc: "2.0", id, result: identity });
    },
  };
}

test("sequential server loads use their own fetch without changing shared options", async () => {
  const http = { fetch: request("default").fetch };
  const original = http.fetch;
  const api = create_qubit_api("https://example.test", { browser: false, http });
  assert.equal(await api.load_api(request("alice")).me.query(), "alice");
  assert.equal(await api.load_api(request("bob")).me.query(), "bob");
  assert.equal(http.fetch, original);
});

test("concurrent loads keep their identities when browser is omitted", async () => {
  const api = create_qubit_api("https://example.test");
  const alice = api.load_api(request("alice"));
  const bob = api.load_api(request("bob"));
  assert.deepEqual(await Promise.all([alice.me.query(), bob.me.query()]), ["alice", "bob"]);
});

test("browser loads reuse the client and its transport", async () => {
  const api = create_qubit_api("https://example.test", { browser: true, ws: { WebSocket: EventTarget } });
  const first = api.load_api(request("first"));
  const second = api.load_api(request("second"));
  assert.equal(second, first);
  assert.equal(await second.me.query(), "first");
});
