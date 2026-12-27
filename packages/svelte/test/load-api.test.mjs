import assert from "node:assert/strict";
import test from "node:test";
import { render } from "svelte/server";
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

test("SSR context uses the configured fetch between server loads", async () => {
  class HttpOptions {
    get fetch() {
      return request("fallback").fetch;
    }
  }
  const api = create_qubit_api("https://example.test", { http: new HttpOptions() });
  assert.equal(await api.load_api(request("alice")).me.query(), "alice");
  let context;
  await render(() => {
    api.init_context();
    context = api.get_api();
  });
  assert.equal(await context.me.query(), "fallback");
  assert.equal(await api.load_api(request("bob")).me.query(), "bob");
});

test("concurrent loads keep their identities when browser is omitted", async () => {
  const options = Object.freeze({ http: Object.freeze({ fetch: request("default").fetch }) });
  const api = create_qubit_api("https://example.test", options);
  const alice = api.load_api(request("alice"));
  const bob = api.load_api(request("bob"));
  assert.deepEqual(await Promise.all([alice.me.query(), bob.me.query()]), ["alice", "bob"]);
});

test("browser loads reuse the client and its configured transport", async (t) => {
  const socket = t.mock.fn(EventTarget);
  class Options {
    browser = true;
    get ws() {
      return { WebSocket: socket };
    }
  }
  const api = create_qubit_api("https://example.test", Object.freeze(new Options()));
  const first = api.load_api(request("first"));
  const second = api.load_api(request("second"));
  assert.equal(second, first);
  assert.equal(socket.mock.callCount(), 1);
  assert.equal(await second.me.query(), "first");
});
