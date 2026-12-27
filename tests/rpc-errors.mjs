import assert from "node:assert/strict";
import test from "node:test";
import { build_client, http, multi, plain_http, ws } from "../packages/client/dist/index.js";

for (const factory of [http, ws, plain_http]) {
  test(`${factory.name}: f32 results replay without rounding integer arguments`, async t => {
    const path = factory === plain_http ? "plain" : "rpc";
    const transport = factory(`${process.env.QUBIT_TEST_ORIGIN}/${path}`);
    t.after(() => transport.close?.());
    const echo = build_client(transport).echo_f32.mutate;
    for (const n of [0.1, 16777216, 16777218, 10000000000, 10000001024, 10000002048, -10000001024, Math.fround(1e30)]) {
      const result = await echo(n);
      assert.equal(result, n);
      assert.equal(await echo(result), n);
    }
    for (const n of [16777217, 10000001000, 10000001023, 10000001025, -10000001025, 1e50, -1e50]) {
      await assert.rejects(echo(n), { code: -32602 });
    }
  });
}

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

test("plain HTTP preserves nested integers in ordinary JSON errors", async () => {
  const api = build_client(plain_http(`${process.env.QUBIT_TEST_ORIGIN}/plain`, {
    async fetch(url, init) {
      const response = await fetch(url, init);
      assert.equal(response.status, 500);
      assert.equal(response.headers.get("content-type"), "application/json");
      assert.match(await response.clone().text(), /"id":9007199254740993\b/);
      return response;
    },
  }));
  await assert.rejects(api.restricted.query(), error => {
    assert.deepEqual(error, {
      code: -32001, message: "Access denied",
      data: { id: 9007199254740993n, rows: [{ id: -9007199254740993n, count: 7, label: "i42" }] },
    });
    return true;
  });
});

test("plain HTTP accepts base query parameters alongside positional arguments", async () => {
  const base = `${process.env.QUBIT_TEST_ORIGIN}/plain?tenant=2`;
  const api = build_client(plain_http(base));
  assert.deepEqual(await api.read_page.query(1), { item: "book" });
  assert.equal(await api.save_page.mutate(1), true);
  assert.equal(await api["api.ping"].query(), true);
});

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

test("a sibling cannot turn a number override into a bigint", async () => {
  const base = `${process.env.QUBIT_TEST_ORIGIN}/plain`;
  const api = build_client(plain_http(base));
  await assert.rejects(api.override_row.query(), { code: -32603 });
  assert.deepEqual(await (await fetch(`${base}/override_row`)).json(), { ordinary: 8, id: 7 });
});

test("named rows keep their widths in tagged and untagged unions", async () => {
  const api = build_client(plain_http(`${process.env.QUBIT_TEST_ORIGIN}/plain`));
  for (const id of [7n, 9007199254740993n, 18446744073709551615n]) {
    const row = { id, size: 7 };
    assert.deepEqual(await api.named_rows.query(id), [row, ["a", row], [{ kind: "Local", id: 7 }, { kind: "Row", ...row }]]);
  }
});

test("boxed and transparent wide integers follow their bindings", async () => {
  const api = build_client(plain_http(`${process.env.QUBIT_TEST_ORIGIN}/plain`));
  const n = 9007199254740993n;
  assert.deepEqual(await api.boxed.query(), [[7n, n], [-7n, -n], n, n]);
  for (const value of [7n, n, 18446744073709551615n]) {
    assert.deepEqual(await api.aliases.query(value), [value, value, [value, "abc"]]);
  }
});

test("omitted TS dependencies cannot turn a wide integer into a number", async () => {
  const api = build_client(plain_http(`${process.env.QUBIT_TEST_ORIGIN}/plain`));
  for (const value of [9007199254740993n, 7n, 18446744073709551615n]) {
    await assert.rejects(api.inlined.query(value), { code: -32603 });
    await assert.rejects(api.overridden.query(value), { code: -32603 });
  }
  assert.deepEqual(await api.inlined.query(null), { size: 7 });
  await assert.rejects(api.overridden.query(null), { code: -32603 });
});

test("hidden usize cannot borrow the bigint binding of a sibling field", async () => {
  const api = build_client(plain_http(`${process.env.QUBIT_TEST_ORIGIN}/plain`));
  for (const query of [api.mirror.query, api.mirror_override.query, api.wrapped.query]) {
    await assert.rejects(query(null), { code: -32603 });
    for (const id of [7n, 9007199254740993n, 18446744073709551615n]) {
      assert.deepEqual(await query(id), { id });
    }
  }
});

test("nested inline aliases reject mixed scalar kinds but keep signed and unsigned fields", async () => {
  const base = `${process.env.QUBIT_TEST_ORIGIN}/plain`;
  const api = build_client(plain_http(base));
  for (const [signed, unsigned] of [[-7n, 7n], [-9007199254740993n, 9007199254740993n], [-(1n << 63n), (1n << 64n) - 1n]]) {
    for (const variant of [0, 1, 2, 3]) {
      await assert.rejects(api.mixed_sign.query(variant, signed, unsigned), { code: -32603 });
    }
    assert.deepEqual(await api.mixed_sign.query(4, signed, unsigned), { signed, unsigned, offset: -7, size: 7 });
  }
  assert.equal(await (await fetch(`${base}/wrapped?args=[null]`)).text(), "7");
  assert.deepEqual(await api.sizes.query(7, -7), [[7], [-7]]);
  if (process.arch === "x64" || process.arch === "arm64") {
    const max = Number.MAX_SAFE_INTEGER;
    assert.deepEqual(await api.sizes.query(max, -max), [[max], [-max]]);
    assert.equal(await api.store_sizes.mutate([max]), String(max));
    await assert.rejects(api.store_sizes.mutate([max + 1]), { code: -32602 });
    await assert.rejects(api.sizes.query(max + 1, 0), { code: -32602 });
    await assert.rejects(api.sizes.query(0, -max - 1), { code: -32602 });
  }
});

test("plain HTTP rejects ambiguous untagged integers without changing raw JSON", async () => {
  const base = `${process.env.QUBIT_TEST_ORIGIN}/plain`;
  const api = build_client(plain_http(base));
  for (const wide of [true, false]) {
    await assert.rejects(api.ambiguous.query(wide), { code: -32603 });
    assert.equal(await (await fetch(`${base}/ambiguous?args=[${wide}]`)).json(), 7);
  }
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

for (const factory of [http, ws, multi]) {
  test(`${factory.name}: JSON-RPC preserves integer digits and safe-number consumers`, async t => {
    const transport = factory(`${process.env.QUBIT_TEST_ORIGIN}/rpc`);
    t.after(() => transport.close?.());
    const api = build_client(transport);
    assert.equal(await api.echo_u64.query(7), 7);
    await assert.rejects(api.echo_u64.query(2 ** 53), { code: -32602 });
    await assert.rejects(api.echo_mixed.mutate([7n, -(2 ** 53), 7, 1.25]), { code: -32602 });
    assert.deepEqual(await api.aliases.query(7), [7, 7, [7, "abc"]]);
    assert.equal(await api.ambiguous.query(true), 7);
    const { item } = await api.widths.query();
    assert.equal(JSON.stringify(item[0]), "[7,7,7]");
    assert.deepEqual(item[1], [0, 18446744073709551615n, 18446744073709551617n]);
    const n = 9007199254740993n;
    assert.deepEqual(await api.boxed.query(), [[7, n], [-7, -n], n, n]);
    for (const float of [1.25, 1e30, 1e-20]) {
      assert.deepEqual(await api.echo_mixed.mutate([9007199254740992n, -9007199254740992n, 7, float]),
        [9007199254740992n, -9007199254740992n, 7, float]);
    }
    if (transport.subscribe) {
      const items = [];
      await new Promise((resolve, reject) => api.integers.subscribe({
        on_data: value => items.push(value), on_end: resolve, on_error: reject,
      }));
      assert.deepEqual(items, [7, Number.MAX_SAFE_INTEGER, 9007199254740992n, n]);
    }
  });
}
