import assert from "node:assert/strict";
import test from "node:test";
import { build_client, http, plain_http, ws } from "../packages/client/dist/index.js";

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

test("plain HTTP round-trips wide integer arguments and results through the built client", async () => {
  const api = build_client(plain_http(`${process.env.QUBIT_TEST_ORIGIN}/plain`, {
    async fetch(url, init) {
      const response = await fetch(url, init);
      assert.equal(response.headers.get("vary"), "Accept");
      return response;
    },
  }));
  assert.deepEqual(await api.collision.query(), {
    raw: [7, "7E0"], ids: [null, 7n], labels: ["i7", "rtrue", "s", ""],
  });
  assert.deepEqual(await api.widths.query(), { item: [[7, 7n, 7n], [0, 18446744073709551615n, 18446744073709551617n]] });
  const values = [0n, 7n, 9007199254740991n, 9007199254740992n, 9007199254740993n, 18446744073709551615n];
  for (const input of values) {
    assert.equal(await api.echo_u64.query(input), input);
  }
  for (const input of [...values, 18446744073709551617n, (1n << 128n) - 1n]) {
    const negative = -(1n << 126n) + 1n;
    const mixed = [input, negative, 7, 1e30];
    assert.deepEqual(await api.echo_mixed.mutate(mixed), mixed);
  }
  const raw = await fetch(`${process.env.QUBIT_TEST_ORIGIN}/plain/widths`);
  assert.equal(raw.headers.get("vary"), "Accept");
  assert.equal(await raw.text(), '{"item":[[7,7,7],[0,18446744073709551615,18446744073709551617]]}');
});

test("boxed and transparent wide integers follow their bindings", async () => {
  const api = build_client(plain_http(`${process.env.QUBIT_TEST_ORIGIN}/plain`));
  const n = 9007199254740993n;
  assert.deepEqual(await api.boxed.query(), [[7n, n], [-7n, -n], n, n]);
});

for (const mode of ["lowercase", "reserialize", "charset", "strip accept", "strip type", "replace type"]) {
  test(`plain HTTP intermediary: ${mode}`, async () => {
    const api = build_client(plain_http(`${process.env.QUBIT_TEST_ORIGIN}/plain`, {
      async fetch(url, init) {
        const headers = new Headers(init.headers);
        if (mode === "strip accept") headers.delete("accept");
        const response = await fetch(url, { ...init, headers });
        const out = new Headers(response.headers);
        let body = await response.text();
        if (mode === "lowercase") body = body.replaceAll("E0", "e0");
        if (mode === "reserialize") body = JSON.stringify(JSON.parse(body));
        if (mode === "charset") out.set("content-type", `${out.get("content-type")}; charset=utf-8`);
        if (mode === "strip type") out.delete("content-type");
        if (mode === "replace type") out.set("content-type", "application/json");
        return new Response(new TextEncoder().encode(body), { headers: out });
      },
    }));
    for (const n of [7n, 9007199254740993n]) {
      const mixed = [n, -n, 7, 1.25];
      for (const [call, expected] of [[() => api.echo_u64.query(n), n], [() => api.echo_mixed.mutate(mixed), mixed]]) {
        if (["strip accept", "strip type", "replace type"].includes(mode)) {
          await assert.rejects(call, /Content-Type/);
        } else {
          assert.deepEqual(await call(), expected);
        }
      }
    }
  });
}

test("JSON-RPC HTTP and WebSocket results remain ordinary JSON", async t => {
  const base = `${process.env.QUBIT_TEST_ORIGIN}/rpc`;
  const socket = ws(base.replace(/^http:/, "ws:"));
  t.after(() => socket.close());
  for (const transport of [http(base), socket]) {
    const api = build_client(transport);
    assert.equal(await api.echo_u64.query(7), 7);
    assert.equal(JSON.stringify((await api.widths.query()).item[0]), "[7,7,7]");
  }
});
