import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';
import test from 'node:test';
import { build_client, plain_http, with_signal } from '../dist/index.js';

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
