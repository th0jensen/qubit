import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';
import test from 'node:test';
import { build_client, http, plain_http, with_signal } from '../dist/index.js';

test('reserved plugin names fail before any operation can dispatch', async () => {
  const calls = [];
  const transport = http('/rpc', { fetch: async (_, init) => {
    const { id, method } = JSON.parse(init.body); calls.push(method);
    return Response.json({ jsonrpc: '2.0', id, result: true });
  } });
  for (const name of ['query', 'mutate', 'subscribe', 'bind', 'call', 'apply', 'then']) {
    assert.throws(() => build_client(transport, { [name]: () => 'plugin key' }), new RegExp(`reserved.*${name}`, 'i'));
  }
  const api = build_client(transport, { key: path => path.join('/') });
  const { catalog } = api;
  assert.equal(await Promise.resolve(catalog), catalog);
  assert.equal(api.catalog.mutate.key(), 'catalog/mutate');
  assert.deepEqual(calls, []);
  const write = api.catalog.mutate.mutate;
  assert.equal(await write.bind(null)(), true);
  assert.equal(await write.call(null), true);
  assert.equal(await write.apply(null, []), true);
  assert.equal(await api.catalog.mutate.bind.mutate(), true);
  assert.equal(await catalog.then.mutate(), true);
  assert.deepEqual(calls, ['catalog.mutate', 'catalog.mutate', 'catalog.mutate', 'catalog.mutate.bind', 'catalog.then']);
});

for (const factory of [plain_http, http]) {
  test(`${factory.name}: a saved namespace keeps repeated, sibling and concurrent calls independent`, async t => {
    const writes = [];
    const handlers = {
      'GET catalog.lookup': value => value + 10,
      'POST catalog.save': value => { writes.push(['save', value]); return value; },
      'POST catalog.lookup.save': value => { writes.push(['decoy', value]); return value; },
    };
    const server = createServer(async (req, res) => {
      const url = new URL(req.url, 'http://localhost');
      const plain = url.pathname !== '/rpc';
      const payload = plain ? {
        method: url.pathname.slice(1).split('/').join('.'),
        params: JSON.parse(req.method === 'GET' ? url.searchParams.get('args') : await text(req)),
      } : JSON.parse(req.method === 'GET' ? decodeURIComponent(url.searchParams.get('input')) : await text(req));
      const result = handlers[`${req.method} ${payload.method}`]?.(...payload.params) ?? -1;
      res.setHeader('Content-Type', plain ? req.headers.accept : 'application/json');
      res.end(JSON.stringify(plain ? result : { jsonrpc: '2.0', id: payload.id, result }));
    }).listen(0, '127.0.0.1');
    await once(server, 'listening');
    t.after(() => { server.close(); server.closeAllConnections(); });
    const base = `http://127.0.0.1:${server.address().port}`;
    const catalog = build_client(factory(factory === http ? `${base}/rpc` : base), { leaf: path => path.pop() }).catalog;
    assert.equal(await catalog.lookup.query(1), 11);
    assert.equal(await catalog.save.mutate(2), 2);
    assert.deepEqual(writes, [['save', 2]]); // The decoy returns the same result but writes elsewhere.
    const procedure = catalog.lookup;
    assert.equal(procedure.leaf(), 'lookup'); // Plugins may modify their own path argument.
    const lookup = procedure.query;
    const save = catalog.save.mutate;
    assert.deepEqual(await Promise.all([lookup(3), save(4), lookup(5), catalog.lookup.query(6)]), [13, 4, 15, 16]);
    assert.deepEqual(writes, [['save', 2], ['save', 4]]);
  });
}

test('plain HTTP rejects empty method components before fetch and keeps dotted names under the mount', async () => {
  for (const base of ['/', '/plain/', '../plain/', 'https://api.example.test/tenant/plain/']) {
    const calls = [];
    const api = build_client(plain_http(base, { fetch: async (url, init) => {
      calls.push([init.method, url]);
      return Response.json(true, { headers: { 'Content-Type': init.headers.accept } });
    }}));
    for (const name of ['.catalog.save', 'catalog..save', 'catalog.save.', '']) {
      await assert.rejects(api[name].mutate(1), /empty method component/i);
      await assert.rejects(api[name].query(2), /empty method component/i);
    }
    assert.deepEqual(calls, []);
    await api['catalog.lookup'].query();
    await api.catalog.save.mutate(3);
    assert.deepEqual(calls, [['GET', `${base}catalog/lookup`], ['POST', `${base}catalog/save`]]);
  }
});

test('plain HTTP adds the method before base query parameters on absolute and relative URLs', async () => {
  for (const root of ['https://example.test/rpc', '/rpc', '../rpc']) {
    const calls = [];
    const api = build_client(plain_http(`${root}/?tenant=2&tag=a%2Bb&tag=c`, { fetch: async (url, init) => {
      calls.push([init.method, url, init.body]);
      return Response.json(true, { headers: { 'Content-Type': init.headers.accept } });
    }}));
    await api.foo.query('bar');
    await api.catalog.save.mutate('bar');
    await api.ready.query();
    assert.deepEqual(calls, [
      ['GET', `${root}/foo?tenant=2&tag=a%2Bb&tag=c&args=%5B%22bar%22%5D`, undefined],
      ['POST', `${root}/catalog/save?tenant=2&tag=a%2Bb&tag=c`, '["bar"]'],
      ['GET', `${root}/ready?tenant=2&tag=a%2Bb&tag=c`, undefined],
    ]);
  }
});

test('plain HTTP sends positional arguments and aborts only the selected call', { timeout: 5000 }, async t => {
  const server = createServer().listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => { server.close(); server.closeAllConnections(); });
  const base = `http://127.0.0.1:${server.address().port}/rpc/`;
  const api = build_client(plain_http(base));
  for (const [call, verb] of [['query', 'GET'], ['mutate', 'POST']]) {
    const ctrl = new AbortController();
    const arrival = once(server, 'request');
    const pending = api.catalog.lookup[call]({ signal: 'a + %26' }, with_signal(ctrl.signal));
    const [req, res] = await arrival;
    const url = new URL(req.url, base);
    assert.equal(url.pathname, '/rpc/catalog/lookup');
    assert.equal(req.method, verb);
    const args = verb === 'GET' ? url.searchParams.get('args') : await text(req);
    assert.deepEqual(JSON.parse(args), [{ signal: 'a + %26' }]);
    const disconnected = once(res, 'close');
    const next = once(server, 'request');
    const keep = api.other.query();
    const [otherReq, otherRes] = await next;
    ctrl.abort();
    await assert.rejects(pending, { name: 'AbortError' });
    await disconnected;
    assert.equal(otherReq.url, '/rpc/other');
    otherRes.setHeader('Content-Type', otherReq.headers.accept);
    otherRes.end('{"result":"sordinary data"}');
    assert.deepEqual(await keep, { result: 'ordinary data' });
  }
});

test('plain HTTP errors preserve integer tokens without applying success tags', async () => {
  const body = '{"code":-32602,"message":"invalid","data":[9007199254740991,9007199254740992,-9007199254740993,1.25,1e20,"i7","snote"]}';
  const api = build_client(plain_http('/plain', { fetch: async () => new Response(body, {
    status: 400, headers: { 'Content-Type': 'application/json; charset=utf-8' },
  }) }));
  await assert.rejects(api.save.mutate(), error => {
    assert.deepEqual(error, {
      code: -32602, message: 'invalid', data: [9007199254740991, 9007199254740992n, -9007199254740993n, 1.25, 1e20, 'i7', 'snote'],
    });
    return true;
  });
});

test('plain HTTP only decodes RPC errors for an exact JSON media type', async () => {
  const error = { code: -32000, message: 'failed', data: { reason: 'busy' } };
  for (const [type, expected] of [
    ['application/json', error],
    ['Application/JSON; charset=utf-8', error],
    ['application/jsonp', /Plain HTTP request failed: 500/],
  ]) {
    const api = build_client(plain_http('/plain', { fetch: async () => Response.json(error, {
      status: 500, headers: { 'Content-Type': type },
    }) }));
    await assert.rejects(api.lookup.query(), expected);
  }
});

test('plain HTTP keeps malformed error responses separate from RPC errors', async () => {
  const statusError = /Plain HTTP request failed: 502/;
  for (const [type, body, expected] of [
    ['application/json', '{', SyntaxError],
    ['application/json', 'null', statusError],
    ['application/json', '{"code":"-32000","message":"bad"}', statusError],
    ['application/json', '{"code":-32000,"data":9007199254740993}', statusError],
    ['text/plain', '{"code":-32000,"message":"bad"}', statusError],
  ]) {
    const api = build_client(plain_http('/plain', { fetch: async () => new Response(body, {
      status: 502, headers: { 'Content-Type': type },
    }) }));
    await assert.rejects(api.lookup.query(), expected);
  }
});

test('plain GET and POST preserve bigint argument tokens inside mixed objects', async () => {
  const wire = [];
  const api = build_client(plain_http('/plain', { fetch: async (url, init) => {
    wire.push(init.method === 'POST' ? init.body : new URL(url, 'http://local').searchParams.get('args'));
    return Response.json(true, { headers: { 'Content-Type': init.headers.accept } });
  }}));
  const input = { wide: 18446744073709551617n, small: 7n, count: 7, note: '18446744073709551617' };
  await api.echo.query(input);
  await api.echo.mutate(input);
  const expected = '[{"wide":18446744073709551617,"small":7,"count":7,"note":"18446744073709551617"}]';
  assert.deepEqual(wire, [expected, expected]);
});
