import assert from 'node:assert/strict';
import { getEventListeners, once } from 'node:events';
import test from 'node:test';
import { WebSocket, WebSocketServer } from 'ws';
import commonjs from '../dist/index.cjs';
import { ws, multi } from '../dist/index.js';

test('injected ws handles errors during connecting close and after open', { timeout: 5000 }, async t => {
  const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(peer, 'listening');
  const url = `ws://127.0.0.1:${peer.address().port}`, sockets = [];
  const options = { WebSocket: class extends WebSocket { constructor(host) { super(host); sockets.push(this); } } };
  t.after(() => { for (const s of peer.clients) s.terminate(); peer.close(); });
  const connecting = ws(url, options);
  const closed = new Promise(resolve => sockets[0].addEventListener('close', resolve));
  connecting.close(); await closed;
  const transport = ws(url, options), api = commonjs.build_client(transport);
  t.after(() => transport.close());
  const [first] = await once(peer, 'connection');
  const sent = once(first, 'message');
  const pending = assert.rejects(api.save.mutate(), /disconnected/i); await sent;
  const reconnect = once(peer, 'connection');
  sockets[1].emit('error', new Error('broken socket'));
  await pending;
  const fresh = api.fresh.query();
  const [next] = await reconnect;
  next.on('message', raw => { const { id, method } = JSON.parse(raw); next.send(JSON.stringify({ jsonrpc: '2.0', id, result: method })); });
  assert.equal(await fresh, 'fresh');
  assert.equal(sockets.length, 3);
});

for (const mode of ['setup throws', 'stop during setup', 'registration throws']) {
  test(`acknowledged subscription releases its producer and buffer when ${mode}`, { timeout: 5000 }, async t => {
    const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
    await once(peer, 'listening');
    const transport = ws(`ws://127.0.0.1:${peer.address().port}`), control = commonjs.build_client(transport);
    t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
    const [socket] = await once(peer, 'connection');
    const send = frame => socket.send(JSON.stringify({ jsonrpc: '2.0', ...frame }));
    const item = result => send({ method: 'watch_notif', params: { subscription: 8, result } });
    const cleanups = [], events = [], acknowledged = Promise.withResolvers(), resume = Promise.withResolvers();
    socket.on('message', raw => {
      const { id, method, params } = JSON.parse(raw);
      if (method === 'watch_unsub') cleanups.push(params);
      send({ id, result: method === 'watch' ? 8 : true });
      if (method === 'watch') item('buffered');
    });
    const failure = new Error('decorator failed');
    const api = commonjs.build_client({ ...transport,
      async mutate(...args) {
        const result = await transport.mutate(...args);
        await control.barrier.query(); acknowledged.resolve(); await resume.promise;
        if (mode !== 'registration throws') throw failure;
        return result;
      },
      subscribe(...args) { transport.subscribe(...args); throw failure; },
    });
    const terminal = Promise.withResolvers();
    const stop = api.watch.subscribe({ on_data: x => events.push(x), on_end() { events.push('end'); terminal.resolve(); },
      on_error(e) { events.push(e); terminal.resolve(); } });
    await acknowledged.promise;
    if (mode === 'stop during setup') stop(); else resume.resolve();
    await terminal.promise; stop(); stop(); await control.barrier.query();
    assert.deepEqual(cleanups, [[8]]);
    resume.resolve(); item('after cleanup'); await control.barrier.query();
    const probe = [], remove = transport.subscribe(8, x => probe.push(x));
    item('fresh'); await control.barrier.query(); remove();
    assert.deepEqual(probe, ['fresh']);
    assert.deepEqual(events, mode === 'registration throws' ? ['buffered', failure] : [mode === 'stop during setup' ? 'end' : failure]);
    assert.deepEqual(cleanups, [[8]]);
  });
}

test('subscription close counts must be valid and consistent with delivered items', { timeout: 5000 }, async t => {
  const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(peer, 'listening');
  const transport = ws(`http://127.0.0.1:${peer.address().port}`);
  t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
  const [socket] = await once(peer, 'connection');
  const api = commonjs.build_client(transport), cleanups = [];
  const item = result => socket.send(JSON.stringify({ jsonrpc: '2.0', method: 'watch_notif', params: { subscription: 8, result } }));
  socket.on('message', raw => {
    const { id, method, params } = JSON.parse(raw);
    if (method === 'watch_unsub') cleanups.push(params);
    socket.send(JSON.stringify({ jsonrpc: '2.0', id, result: method === 'watch' ? 8 : true }));
    if (method === 'watch') item('first');
  });
  for (const counts of [[0], [-1], [1.5], ['2'], [null], [undefined], [2 ** 53], [3, 2], [2]]) {
    const ready = Promise.withResolvers(), events = [];
    const stop = api.watch.subscribe({
      on_data(x) { events.push(x); ready.resolve(); },
      on_end() { events.push('end'); },
      on_error(e) { events.push(e.message); },
    });
    await ready.promise;
    for (const count of counts) item({ close_stream: 8, count });
    item('second'); item('extra');
    await api.barrier.query();
    stop(); stop(); await api.barrier.query();
    const valid = counts.length === 1 && counts[0] === 2;
    assert.deepEqual(events, valid ? ['first', 'second', 'end'] : ['first', 'Invalid subscription close count']);
    assert.deepEqual(cleanups.splice(0), valid ? [] : [[8]]);
  }
});

for (const mode of ['buffered', 'live', 'completing', 'disconnect']) {
  test(`throwing on_data releases its subscription once (${mode})`, { timeout: 5000 }, async t => {
    const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
    await once(peer, 'listening');
    const transport = ws(`http://127.0.0.1:${peer.address().port}`);
    t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
    const [socket] = await once(peer, 'connection');
    const ready = Promise.withResolvers(), failed = Promise.withResolvers(), release = Promise.withResolvers();
    const frames = [], events = [], error = new Error('consumer failed');
    let cleanups = 0, removeProbe;
    const probe = Promise.withResolvers();
    function serve(s) {
      const send = msg => s.send(JSON.stringify({ jsonrpc: '2.0', ...msg }));
      const item = result => send({ method: 'watch_notif', params: { subscription: 7, result } });
      s.on('message', raw => {
        const { id, method, params } = JSON.parse(raw); frames.push([method, ...params]);
        send({ id, result: method === 'watch' ? 7 : true });
        if (method === 'watch' && mode === 'completing') item({ close_stream: 7, count: 2 });
        if (method === 'watch' && mode !== 'live') { item('first'); item('second'); }
      });
      return item;
    }
    const item = serve(socket);
    const api = commonjs.build_client({ ...transport,
      async mutate(...args) {
        const result = await transport.mutate(...args);
        // The barrier reply follows both items on this socket, before registration.
        if (mode !== 'live') await commonjs.build_client(transport).barrier.query();
        return result;
      },
      subscribe(...args) { const remove = transport.subscribe(...args); ready.resolve(); return remove; },
      async query(...args) {
        if (args[1].method === 'watch_unsub') {
          cleanups++;
          if (mode === 'disconnect') await release.promise;
        }
        return transport.query(...args);
      },
    });
    const stop = api.watch.subscribe({
      on_data(value) { events.push(value); throw error; },
      on_error(e) {
        events.push(e); stop();
        // Claim the ID inside the terminal callback, before any further microtask.
        removeProbe = transport.subscribe(7, value => { if (value === 'probe') probe.resolve(); });
        failed.resolve();
      },
      on_end() { events.push('end'); },
    });
    if (mode === 'live') { await ready.promise; item('first'); item('second'); }
    await failed.promise; stop(); stop();
    const control = commonjs.build_client(transport);
    await control.barrier.query();
    item('probe'); await probe.promise; removeProbe();
    if (mode === 'disconnect') {
      const next = once(peer, 'connection'); socket.terminate();
      const [replacement] = await next; serve(replacement);
      release.resolve(); await control.barrier.query();
    }
    assert.deepEqual(events, ['first', error]);
    assert.equal(cleanups, mode === 'completing' ? 0 : 1);
    assert.deepEqual(frames.filter(([m]) => m === 'watch_unsub'),
      mode === 'disconnect' || mode === 'completing' ? [] : [['watch_unsub', 7]]);
  });
}

test('manual cleanup uses the subscribed method after accessing a sibling on the saved namespace', { timeout: 5000 }, async t => {
  const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(peer, 'listening');
  const transport = ws(`http://127.0.0.1:${peer.address().port}`);
  t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
  const [socket] = await once(peer, 'connection');
  const catalog = commonjs.build_client(transport).catalog;
  const setup = once(socket, 'message');
  const stop = catalog.watch.subscribe(() => {});
  const [raw] = await setup;
  const { method, id } = JSON.parse(raw);
  assert.equal(method, 'catalog.watch');
  const sibling = catalog.save.mutate;
  socket.send(JSON.stringify({ jsonrpc: '2.0', id, result: 7 }));
  const cleanup = once(socket, 'message');
  stop();
  const [last] = await cleanup;
  const request = JSON.parse(last);
  assert.deepEqual([request.method, request.params], ['catalog.watch_unsub', [7]]);
  const saved = once(socket, 'message');
  const result = sibling('x');
  const [mutation] = await saved;
  const call = JSON.parse(mutation);
  socket.send(JSON.stringify({ jsonrpc: '2.0', id: call.id, result: true }));
  assert.equal(await result, true);
  assert.equal(call.method, 'catalog.save');
});

test('an error for a previous socket resets the replacement without replaying its mutation', { timeout: 5000 }, async t => {
  const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(peer, 'listening');
  const transport = ws(`http://127.0.0.1:${peer.address().port}`);
  t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
  const api = commonjs.build_client(transport), frames = [];
  const failure = { code: -32007, message: 'Server is busy' };
  const [first] = await once(peer, 'connection');
  first.on('message', raw => {
    const { id, method } = JSON.parse(raw); frames.push([id, method]);
    first.send(JSON.stringify({ jsonrpc: '2.0', id, result: true }));
  });
  assert.equal(await api.ready.query(), true);
  const next = once(peer, 'connection'); first.terminate();
  const [second] = await next;
  second.on('message', raw => {
    const { id, method } = JSON.parse(raw); frames.push([id, method]);
    second.send(JSON.stringify({ jsonrpc: '2.0', id: frames[0][0], error: failure }));
  });
  const reconnect = once(peer, 'connection');
  await assert.rejects(api.save.mutate(), e => {
    assert.match(e.message, /disconnected/i); assert.deepEqual(e.cause, failure); return true;
  });
  const fresh = api.fresh.query();
  const [third] = await reconnect;
  third.on('message', raw => {
    const { id, method } = JSON.parse(raw); frames.push([id, method]);
    third.send(JSON.stringify({ jsonrpc: '2.0', id, result: method }));
  });
  assert.equal(await fresh, 'fresh');
  assert.deepEqual(frames, [[0, 'ready'], [1, 'save'], [2, 'fresh']]);
});

test('a string ID cannot acknowledge a numeric mutation, but a canceled call can receive its late success', { timeout: 5000 }, async t => {
  const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(peer, 'listening');
  const transport = ws(`http://127.0.0.1:${peer.address().port}`);
  t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
  const api = commonjs.build_client(transport), frames = [];
  const [first] = await once(peer, 'connection');
  const canceled = Promise.withResolvers();
  first.on('message', raw => {
    const { id, method } = JSON.parse(raw); frames.push([method, id]);
    if (method === 'slow') canceled.resolve(id);
    if (method === 'barrier') first.send(JSON.stringify({ jsonrpc: '2.0', id, result: 'still connected' }));
  });
  const save = assert.rejects(api.save.mutate(), /cannot correlate RPC reply/);
  const controller = new AbortController();
  const slow = assert.rejects(api.slow.query(commonjs.with_signal(controller.signal)), { name: 'AbortError' });
  const slowID = await canceled.promise;
  controller.abort(); await slow;
  first.send(JSON.stringify({ jsonrpc: '2.0', id: slowID, result: 'late' }));
  assert.equal(await api.barrier.query(), 'still connected');
  const reconnect = once(peer, 'connection');
  first.send(JSON.stringify({ jsonrpc: '2.0', id: '0', result: 'wrong type' }));
  await save;
  const fresh = api.fresh.query();
  const [next] = await reconnect;
  next.on('message', raw => {
    const { id, method } = JSON.parse(raw); frames.push([method, id]);
    next.send(JSON.stringify({ jsonrpc: '2.0', id, result: method }));
  });
  assert.equal(await fresh, 'fresh');
  assert.deepEqual(frames, [['save', 0], ['slow', 1], ['barrier', 2], ['fresh', 3]]);
});

test('invalid notification envelopes cannot deliver items or close a live subscription', { timeout: 5000 }, async t => {
  const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(peer, 'listening');
  const transport = ws(`ws://127.0.0.1:${peer.address().port}`);
  t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
  const [socket] = await once(peer, 'connection');
  const send = frame => socket.send(JSON.stringify({ jsonrpc: '2.0', ...frame }));
  socket.on('message', raw => {
    const { id, method } = JSON.parse(raw);
    send({ id, result: method === 'watch' ? 7 : true });
  });
  const api = commonjs.build_client(transport), events = [];
  api.watch.subscribe({ on_data: x => events.push(x), on_end: () => events.push('end'), on_error: e => events.push(e) });
  await api.barrier.query();
  const params = { subscription: 7, result: 'invalid item' };
  send({ params });
  send({ method: 42, params: { ...params, result: { close_stream: 7, count: 0 } } });
  send({ method: 'unrelated', params });
  send({ method: 'watch_notif', params: null });
  send({ method: 'qubit.item', params: { subscription: 7 } });
  send({ method: 'qubit.item', params: { ...params, subscription: false } });
  send({ jsonrpc: '1.0', method: 'qubit.item', params });
  await api.barrier.query();
  assert.deepEqual(events, []);
  const marker = { close_stream: 7, count: 0 };
  send({ method: 'qubit.item', params: { ...params, result: marker } });
  send({ method: 'watch_notif', params: { ...params, result: null } });
  send({ method: 'watch_notif', params: { ...params, result: { close_stream: 7, count: 2 } } });
  await api.barrier.query();
  assert.deepEqual(events, [marker, null, 'end']);
});

const notification = { method: 'watch_notif', params: { subscription: 7, result: 'unrelated' } };
for (const [malformed, frame] of Object.entries({
  'missing error message': id => ({ id, error: { code: -32000 } }),
  'invalid JSON': () => null,
  'error with notification': id => ({ id, error: { code: -32000, message: 'failed' }, ...notification }),
  'result with notification': () => ({ result: true, ...notification }),
  'notification with ID': id => ({ id, ...notification }),
  'reply with method': id => ({ id, result: true, method: 'watch_notif' }),
})) {
  test(`malformed WebSocket reply (${malformed}) cleans up sent work and recovers`, { timeout: 5000 }, async t => {
    const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
    await once(peer, 'listening');
    const transport = ws(`http://127.0.0.1:${peer.address().port}`);
    t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
    const api = commonjs.build_client(transport), frames = [], items = [];
    const { signal } = new AbortController();
    const [first] = await once(peer, 'connection');
    const ready = Promise.withResolvers(), terminal = Promise.withResolvers();
    first.on('message', raw => {
      const { id, method } = JSON.parse(raw); frames.push(method);
      if (method === 'watch') {
        first.send(JSON.stringify({ jsonrpc: '2.0', id, result: 7 }));
        first.send(JSON.stringify({ jsonrpc: '2.0', method: 'watch_notif', params: { subscription: 7, result: 'ready' } }));
      } else if (method === 'save') {
        const fields = frame(id);
        first.send(fields === null ? '{' : JSON.stringify({ jsonrpc: '2.0', ...fields }));
        first.send(JSON.stringify({ jsonrpc: '2.0', method: 'watch_notif', params: { subscription: 7, result: 'stale' } }));
      }
    });
    const stop = api.watch.subscribe({ on_data: x => { items.push(x); ready.resolve(); }, on_error: terminal.resolve });
    await ready.promise;
    const reconnect = once(peer, 'connection');
    const options = commonjs.with_signal(signal);
    await Promise.all([
      assert.rejects(api.read.query(options), /malformed WebSocket response/i),
      assert.rejects(api.save.mutate(options), /malformed WebSocket response/i),
    ]);
    assert.match((await terminal.promise).message, /malformed WebSocket response/i);
    assert.equal(getEventListeners(signal, 'abort').length, 0);
    stop();
    const fresh = api.fresh.query();
    const [next] = await reconnect;
    next.on('message', raw => {
      const { id, method } = JSON.parse(raw); frames.push(method);
      next.send(JSON.stringify({ jsonrpc: '2.0', id, result: method }));
    });
    assert.equal(await fresh, 'fresh');
    assert.deepEqual(items, ['ready']);
    assert.deepEqual(frames, ['watch', 'read', 'save', 'fresh']);
  });
}

for (const factory of [ws, multi]) {
  test(`${factory.name}: a null-ID error fails the connection without replaying sent work`, { timeout: 5000 }, async t => {
    const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
    await once(peer, 'listening');
    const transport = factory(`http://127.0.0.1:${peer.address().port}`);
    t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
    const api = commonjs.build_client(transport), requests = [];
    const failure = { code: -32007, message: 'Server is busy' };
    const [first] = await once(peer, 'connection');
    first.on('message', raw => {
      const { id, method } = JSON.parse(raw); requests.push(method);
      if (requests.length === 2) {
        first.send(JSON.stringify({ jsonrpc: '2.0', id: null, error: failure }));
        first.send(JSON.stringify({ jsonrpc: '2.0', id, result: 'stale reply' }));
      }
    });
    const streamError = method => new Promise(resolve => api[method].subscribe({ on_error: resolve }));
    const reconnect = once(peer, 'connection');
    const errors = await Promise.all([streamError('first'), factory === ws
      ? api.save.mutate().then(() => assert.fail('unexpected reply'), e => e) : streamError('second')]);
    for (const error of errors) {
      assert.ok(error instanceof Error);
      assert.match(error.message, /disconnected/i);
      assert.deepEqual(error.cause, failure);
    }
    const fresh = new Promise((resolve, reject) => api.fresh.subscribe({ on_data: resolve, on_error: reject }));
    const [next] = await reconnect;
    next.on('message', raw => {
      const { id, method } = JSON.parse(raw); requests.push(method);
      next.send(JSON.stringify({ jsonrpc: '2.0', id, result: 4 }));
      next.send(JSON.stringify({ jsonrpc: '2.0', method: 'fresh_notif', params: { subscription: 4, result: 'fresh item' } }));
    });
    assert.equal(await fresh, 'fresh item');
    assert.deepEqual(requests, ['first', factory === ws ? 'save' : 'second', 'fresh']);
  });

  test(`${factory.name}: stop drops queued setup and cleans up only accepted sent setup`, { timeout: 5000 }, async t => {
    const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
    await once(peer, 'listening');
    const transport = factory(`http://127.0.0.1:${peer.address().port}`);
    t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
    const api = commonjs.build_client(transport), frames = [], events = [];
    function watch(label) {
      return api.watch.subscribe(label, { on_data: x => events.push(x), on_error: e => events.push(e), on_end: () => events.push(label) });
    }
    const queued = watch('queued'); queued(); queued();
    const accepted = watch('accepted'), rejected = watch('rejected');
    const [socket] = await once(peer, 'connection');
    const cleanup = Promise.withResolvers(), sent = {};
    const send = frame => socket.send(JSON.stringify({ jsonrpc: '2.0', ...frame }));
    socket.on('message', raw => {
      const { id, method, params: [label] } = JSON.parse(raw); frames.push([method, label]);
      if (method === 'watch_unsub') { send({ id, result: true }); cleanup.resolve(); return; }
      sent[label] = id;
      if (label === 'rejected') {
        accepted(); rejected();
        send({ id: sent.rejected, error: { code: -32000, message: 'rejected' } });
        send({ id: sent.accepted, result: 8 });
        send({ method: 'watch_notif', params: { subscription: 8, result: 'late' } });
      }
    });
    await cleanup.promise;
    assert.deepEqual(frames, [['watch', 'accepted'], ['watch', 'rejected'], ['watch_unsub', 8]]);
    assert.deepEqual(events, ['queued', 'accepted', 'rejected']);
  });

  test(`${factory.name}: buffered items and legacy terminals survive delayed setup`, { timeout: 5000 }, async t => {
    const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
    await once(peer, 'listening');
    const transport = factory(`http://127.0.0.1:${peer.address().port}`);
    t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
    const [socket] = await once(peer, 'connection');
    const send = frame => socket.send(JSON.stringify({ jsonrpc: '2.0', ...frame }));
    const failure = { code: -32603, message: 'Internal error' };
    socket.on('message', raw => {
      const request = JSON.parse(raw);
      assert.equal(request['x-qubit-stream'], 2);
      const [legacy] = request.params;
      const subscription = legacy ? 1 : 2;
      send({ id: request.id, result: subscription });
      send({ method: legacy ? 'watch_notif' : 'qubit.item', params: {
        subscription, result: legacy ? null : { close_stream: subscription, count: 0 },
      } });
      send({ method: 'watch_notif', params: { subscription, result: { close_stream: subscription, count: 1, error: failure } } });
    });
    const api = commonjs.build_client({ ...transport, async mutate(...args) {
      const reply = await transport.mutate(...args);
      await new Promise(setImmediate);
      return reply;
    } });
    for (const legacy of [true, false]) {
      const seen = [];
      await new Promise(resolve => api.watch.subscribe(legacy, {
        on_data: data => seen.push(data),
        on_end: () => { seen.push('end'); resolve(); },
        on_error: error => { seen.push(error.cause); resolve(); },
      }));
      assert.deepEqual(seen, [legacy ? null : { close_stream: 2, count: 0 }, failure]);
    }
  });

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
      if (method === 'watch') send({ method: 'watch_notif', params: { subscription: label, result: label } });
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

  test(`${factory.name}: decorated calls discard out-of-order pre-ack items and buffer post-ack items on ID reuse`, { timeout: 5000 }, async t => {
    const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
    await once(peer, 'listening');
    const transport = factory(`http://127.0.0.1:${peer.address().port}`);
    t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
    const [socket] = await once(peer, 'connection');
    const send = msg => socket.send(JSON.stringify({ jsonrpc: '2.0', ...msg }));
    const item = result => send({ method: 'watch_notif', params: { subscription: 7, result } });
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
        if (params[0] === 'first') item('out of order');
        if (params[0] === 'second') item('still retired');
        send({ id, result: 7 });
        item('early');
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
      assert.deepEqual(seen, ['early', label]);
      if (label === 'first') { stop(); await retired.promise; }
    }
    assert.deepEqual(decorated, ['watch', 'watch_unsub', 'watch']);
    assert.deepEqual(frames, [['watch', 'first', 'decorated'], ['watch_unsub', 7], ['watch', 'second', 'decorated']]);
  });
}

for (const mode of ['registration', 'cancellation', 'setup failure']) test(`delayed ${mode} cannot claim a later acknowledgement of the same ID`, { timeout: 5000 }, async t => {
  const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(peer, 'listening');
  const transport = ws(`http://127.0.0.1:${peer.address().port}`);
  t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
  const [socket] = await once(peer, 'connection');
  const send = frame => socket.send(JSON.stringify({ jsonrpc: '2.0', ...frame }));
  const item = result => send({ method: 'watch_notif', params: { subscription: 7, result } });
  const methods = [];
  socket.on('message', raw => {
    const { id, method, params: [label] } = JSON.parse(raw);
    methods.push(method);
    if (method !== 'watch') return send({ id, result: true });
    send({ id, result: 7 }); item(label);
    if (label === 'old') item({ close_stream: 7, count: 1 });
  });
  const resume = Promise.withResolvers(), acknowledged = Promise.withResolvers();
  const api = commonjs.build_client({ ...transport, async mutate(id, payload) {
    const reply = await transport.mutate(id, payload);
    if (payload.params[0] === 'old') { acknowledged.resolve(); await resume.promise; }
    return reply;
  } });
  const old = [], fresh = [], ended = Promise.withResolvers(), ready = Promise.withResolvers();
  const stop = api.watch.subscribe('old', { on_data: x => old.push(x), on_end: ended.resolve, on_error: ended.reject });
  await acknowledged.promise;
  const next = Promise.withResolvers();
  api.watch.subscribe('fresh', x => { fresh.push(x); (x === 'fresh' ? ready : next).resolve(); });
  await ready.promise;
  if (mode === 'cancellation') stop();
  if (mode === 'setup failure') {
    resume.reject(new Error('setup failed')); await assert.rejects(ended.promise, /setup failed/);
  } else {
    resume.resolve(); await ended.promise;
  }
  item('still live'); await next.promise;
  await api.barrier.query();
  assert.deepEqual(methods, ['watch', 'watch', 'barrier']);
  assert.deepEqual(old, mode === 'registration' ? ['old'] : []);
  assert.deepEqual(fresh, ['fresh', 'still live']);
});

test('10,000 completed subscriptions release their IDs on one open connection', { timeout: 30000 }, async t => {
  const peer = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(peer, 'listening');
  // Inspect retained keys without adding a diagnostic API to the transport. Limit the
  // instrumentation to maps allocated synchronously during construction, not the peer or test.
  const maps = [], MapImpl = globalThis.Map;
  let transport;
  try {
    globalThis.Map = class extends MapImpl { constructor(...args) { super(...args); maps.push(this); } };
    transport = ws(`http://127.0.0.1:${peer.address().port}`);
  } finally { globalThis.Map = MapImpl; }
  t.after(() => { transport.close(); for (const s of peer.clients) s.terminate(); peer.close(); });
  const [socket] = await once(peer, 'connection');
  const send = frame => socket.send(JSON.stringify({ jsonrpc: '2.0', ...frame }));
  socket.on('message', raw => {
    const { id, params: [key] } = JSON.parse(raw);
    send({ id, result: key });
    send({ method: 'watch_notif', params: { subscription: key, result: { close_stream: key, count: 0 } } });
  });
  const api = commonjs.build_client(transport);
  for (let start = 0; start < 10000; start += 100) {
    await Promise.all(Array.from({ length: 100 }, (_, i) => new Promise((on_end, on_error) => {
      api.watch.subscribe(`churn-${start + i}`, { on_end, on_error });
    })));
  }
  assert.equal(socket.readyState, socket.OPEN);
  const retained = maps.flatMap(map => [...map.keys()].filter(k => String(k).startsWith('churn-')));
  assert.equal(retained.length, 0);
});
