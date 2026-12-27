import assert from 'node:assert/strict';
import { once } from 'node:events';
import test from 'node:test';
import { WebSocketServer } from 'ws';
import commonjs from '../dist/index.cjs';
import { ws, multi } from '../dist/index.js';

for (const factory of [ws, multi]) {
  test(`${factory.name}: losing a connection terminates only its live subscriptions`, { timeout: 5000 }, async t => {
    const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
    await once(peer, 'listening');
    const transport = factory(`http://127.0.0.1:${peer.address().port}`);
    t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
    const api = commonjs.build_client(transport);
    const methods = [];
    peer.on('connection', socket => socket.on('message', raw => {
      const { id, method, params: [label] } = JSON.parse(raw);
      methods.push(method);
      const send = frame => socket.send(JSON.stringify({ jsonrpc: '2.0', ...frame }));
      send({ id, result: method === 'watch' ? label : true });
      if (method === 'watch') send({ params: { subscription: label, result: label } });
    }));
    function watch(label, onError) {
      const ready = Promise.withResolvers(), done = Promise.withResolvers(), events = [];
      const stop = api.watch.subscribe(label, {
        on_data(value) { events.push(value); ready.resolve(); },
        on_end() { events.push('end'); done.resolve(); },
        on_error(error) { events.push(error); onError?.(); done.resolve(); },
      });
      return { ready: ready.promise, done: done.promise, events, stop };
    }
    const a = watch('a', () => b.stop()), b = watch('b'), c = watch('c');
    await Promise.all([a.ready, b.ready, c.ready]);
    c.stop(); await c.done;
    const next = once(peer, 'connection');
    for (const s of peer.clients) s.terminate();
    await Promise.all([next, a.done, b.done]);
    const fresh = watch('a'); // Same ID on the replacement socket.
    await fresh.ready;
    a.stop(); b.stop(); c.stop(); fresh.stop();
    await Promise.all([a.done, b.done, fresh.done]);
    for (const [stream, label] of [[a, 'a'], [b, 'b']]) {
      assert.equal(stream.events.length, 2);
      assert.equal(stream.events[0], label);
      assert.ok(stream.events[1] instanceof Error);
      assert.match(stream.events[1].message, /disconnect/i);
    }
    assert.deepEqual(c.events, ['c', 'end']);
    assert.deepEqual(fresh.events, ['a', 'end']);
    assert.equal(methods.filter(m => m === 'watch').length, 4);
  });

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
