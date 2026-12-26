import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { text } from 'node:stream/consumers';
import test from 'node:test';
import { build_client, http, multi, with_signal } from '../dist/index.js';

for (const factory of [http, multi]) {
  test(`${factory.name}: cancel a GET or POST independently over a real HTTP connection`, { timeout: 5000 }, async t => {
    const server = createServer();
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    t.after(() => { server.close(); server.closeAllConnections(); });
    const url = `http://127.0.0.1:${server.address().port}`;
    const transport = factory(url, { ws: { WebSocket: class extends EventTarget { close() {} } } });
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
