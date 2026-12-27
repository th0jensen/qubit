import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';
import test from 'node:test';
import { build_client, http, multi, with_signal } from '../dist/index.js';

test('HTTP queries put input before fragments and preserve relative paths and base parameters', async () => {
  for (const root of ['https://example.test/rpc', '/rpc', '../rpc']) {
    for (const suffix of ['#test', '?tenant=2', '?tenant=2&tag=a%2Bb&tag=c&input=old#test?ignored']) {
      const base = new URL(root + suffix, 'https://example.test/app/');
      const api = build_client(http(root + suffix, { fetch: async url => {
        assert.ok(url.startsWith(`${root}?`));
        const actual = new URL(url, base.origin);
        assert.equal(actual.hash, base.hash);
        const [input, ...extra] = actual.searchParams.getAll('input');
        assert.equal(extra.length, 0);
        actual.searchParams.delete('input');
        base.searchParams.delete('input');
        assert.deepEqual([...actual.searchParams], [...base.searchParams]);
        const request = JSON.parse(decodeURIComponent(input));
        return Response.json({ jsonrpc: '2.0', id: request.id, result: request.params });
      }}));
      assert.deepEqual(await api.lookup.query('a#b?c&d'), ['a#b?c&d']);
    }
  }
});

for (const factory of [http, multi]) {
  for (const verb of ['mutate', 'query']) {
    test(`${factory.name}: ${verb} only accepts replies for its own HTTP request`, async t => {
      const error = { code: -32000, message: 'rejected', data: { reason: 'busy' } };
      let reply;
      const fetch = async (url, init) => {
        const request = JSON.parse(init.body ?? decodeURIComponent(new URL(url).searchParams.get('input')));
        return Response.json({ jsonrpc: '2.0', ...reply(request.id) });
      };
      const transport = factory('http://example.test', {
        fetch, http: { fetch }, ws: { WebSocket: class extends EventTarget { close() {} } },
      });
      t.after(() => transport.close?.());
      const call = build_client(transport).save[verb];
      reply = () => ({ id: 999, result: true });
      await assert.rejects(call(), /response|correlate/i);
      reply = id => ({ id: String(id), result: true });
      await assert.rejects(call(), /response|correlate/i);
      reply = id => ({ method: 'save_notif', params: { subscription: id, result: true } });
      await assert.rejects(call(), /response|correlate/i);
      for (const wrong of [999, null]) {
        reply = () => ({ id: wrong, error });
        await assert.rejects(call(), { name: 'Error', cause: error });
      }
      reply = id => ({ id, error });
      await assert.rejects(call(), error);
      reply = id => ({ id, result: null });
      assert.equal(await call(), null);
    });
  }

  test(`${factory.name}: cancel a GET or POST independently over a real HTTP connection`, { timeout: 5000 }, async t => {
    const server = createServer();
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    t.after(() => { server.close(); server.closeAllConnections(); });
    const url = `http://127.0.0.1:${server.address().port}`;
    const transport = factory(factory === http ? `${url}/rpc#test` : url, { ws: { WebSocket: class extends EventTarget { close() {} } } });
    const api = build_client(transport);
    let received = 0;
    server.on('request', () => received++);

    for (const verb of ['query', 'mutate']) {
      await assert.rejects(api.search[verb](with_signal(AbortSignal.abort())), { name: 'AbortError' });
      const controller = new AbortController();
      const arrival = once(server, 'request');
      const drop = api.search[verb]({ signal: 'amber' }, with_signal(controller.signal));
      const [req, res] = await arrival;
      const params = verb === 'query' ? decodeURIComponent(new URL(req.url, url).searchParams.get('input')) : await text(req);
      assert.equal(req.method, verb === 'query' ? 'GET' : 'POST');
      assert.deepEqual(JSON.parse(params).params, [{ signal: 'amber' }]);
      const disconnected = once(res, 'close');

      const next = once(server, 'request');
      const keep = api.other.query({ signal: 'green' });
      const [otherReq, otherRes] = await next;
      controller.abort();
      await assert.rejects(drop, { name: 'AbortError' });
      await disconnected;
      const other = JSON.parse(decodeURIComponent(new URL(otherReq.url, url).searchParams.get('input')));
      assert.deepEqual(other.params, [{ signal: 'green' }]);
      otherRes.end(JSON.stringify({ jsonrpc: '2.0', id: other.id, result: 42 }));
      assert.equal(await keep, 42);
    }
    assert.equal(received, 4);
    if (factory === multi) {
      const arrival = once(server, 'request');
      const live = new AbortController();
      const pending = api.search.query(with_signal(live.signal));
      await arrival;
      transport.close();
      await assert.rejects(pending, /closed/i);
      assert.equal(live.signal.aborted, false);
    }
  });
}
