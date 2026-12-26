import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';
import test from 'node:test';
import { build_client, plain_http, with_signal } from '../dist/index.js';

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
    otherRes.end('{"result":"ordinary data"}');
    assert.deepEqual(await keep, { result: 'ordinary data' });
  }
});
