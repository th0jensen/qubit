import assert from 'node:assert/strict';
import { once } from 'node:events';
import test from 'node:test';
import { WebSocketServer } from 'ws';
import commonjs from '../dist/index.cjs';
import { ws, multi } from '../dist/index.js';

for (const factory of [ws, multi]) {
  test(`${factory.name}: decorated calls, early items and ID reuse on one connection`, { timeout: 5000 }, async t => {
    const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
    await once(peer, 'listening');
    const transport = factory(`http://127.0.0.1:${peer.address().port}`);
    t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
    const [socket] = await once(peer, 'connection');
    const send = msg => socket.send(JSON.stringify({ jsonrpc: '2.0', ...msg }));
    const item = result => send({ params: { subscription: 7, result } });
    const decorated = [], frames = [];
    const retired = Promise.withResolvers();
    socket.on('message', raw => {
      const { id, method, params } = JSON.parse(raw);
      frames.push([method, ...params]);
      if (method === 'watch_unsub') {
        item('late');
        send({ id, result: true });
        retired.resolve();
      } else {
        if (params[0] === 'first') item('early');
        if (params[0] === 'second') item('still retired');
        send({ id, result: 7 });
        item(params[0]);
      }
    });
    const api = commonjs.build_client({ ...transport,
      async mutate(id, payload, ...rest) {
        decorated.push(payload.method);
        const reply = await transport.mutate(id, { ...payload, params: [payload.params[0], 'decorated'] }, ...rest);
        await new Promise(setImmediate); // The first item may arrive before registration.
        return reply;
      },
      query(id, payload, ...rest) {
        decorated.push(payload.method);
        return transport.query(id, { ...payload }, ...rest);
      },
    });
    for (const label of ['first', 'second']) {
      const ready = Promise.withResolvers(), seen = [];
      const stop = api.watch.subscribe(label, {
        on_error: ready.reject,
        on_data(value) { seen.push(value); if (value === label) ready.resolve(); },
      });
      await ready.promise;
      assert.deepEqual(seen, label === 'first' ? ['early', label] : [label]);
      if (label === 'first') { stop(); await retired.promise; }
    }
    assert.deepEqual(decorated, ['watch', 'watch_unsub', 'watch']);
    assert.deepEqual(frames, [['watch', 'first', 'decorated'], ['watch_unsub', 7], ['watch', 'second', 'decorated']]);
  });
}
